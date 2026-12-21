'use strict';
const { spawn } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

async function launch({ dark = false, port = 9333 } = {}) {
  const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'csb-ff-'));
  fs.writeFileSync(path.join(profile, 'user.js'), [
    `user_pref("layout.css.prefers-color-scheme.content-override", ${dark ? 0 : 1});`,
    'user_pref("browser.shell.checkDefaultBrowser", false);',
    'user_pref("security.fileuri.strict_origin_policy", true);',
    'user_pref("datareporting.policy.dataSubmissionEnabled", false);',
    'user_pref("toolkit.telemetry.reportingpolicy.firstRun", false);',
  ].join('\n'));
  const proc = spawn('firefox', ['--headless', '--no-remote', '--profile', profile,
    `--remote-debugging-port=${port}`], { stdio: ['ignore', 'ignore', 'pipe'] });
  let ws;
  for (let i = 0; i < 100 && !ws; i++) {
    await new Promise((r) => setTimeout(r, 200));
    try {
      ws = await new Promise((resolve, reject) => {
        const s = new WebSocket(`ws://127.0.0.1:${port}/session`);
        s.onopen = () => resolve(s);
        s.onerror = () => reject(new Error('ws'));
      });
    } catch { ws = undefined; }
  }
  if (!ws) { proc.kill(); throw new Error('Firefox BiDi did not start'); }
  let seq = 0;
  const pending = new Map();
  ws.onmessage = (m) => {
    const msg = JSON.parse(m.data);
    if (msg.id && pending.has(msg.id)) {
      const { resolve, reject, method } = pending.get(msg.id);
      pending.delete(msg.id);
      msg.type === 'error' ? reject(new Error(`${msg.error}: ${msg.message} [${method}]`)) : resolve(msg.result);
    }
  };
  const send = (method, params = {}) => new Promise((resolve, reject) => {
    const id = ++seq;
    pending.set(id, { resolve, reject, method });
    ws.send(JSON.stringify({ id, method, params }));
  });
  let context;
  try {
    await send('session.new', { capabilities: {} });
    ({ context } = await send('browsingContext.create', { type: 'tab' }));
    await send('browsingContext.setViewport', { context, viewport: { width: 1400, height: 900 } });
  } catch (e) {
    proc.kill();
    throw e;
  }
  const api = {
    navigate: (url) => send('browsingContext.navigate', { context, url, wait: 'complete' }),
    async eval(expression) {
      const r = await send('script.evaluate', {
        expression, target: { context }, awaitPromise: true, resultOwnership: 'none',
        serializationOptions: { maxObjectDepth: 5 },
      });
      if (r.type === 'exception') throw new Error(`page exception: ${r.exceptionDetails.text}`);
      return deserialize(r.result);
    },
    async screenshot(file) {
      const r = await send('browsingContext.captureScreenshot', { context, origin: 'document' });
      fs.writeFileSync(file, Buffer.from(r.data, 'base64'));
    },
    viewport: (width, height) => send('browsingContext.setViewport', { context, viewport: { width, height } }),
    async close() {
      try { await send('browser.close', {}); } catch { /* closing */ }
      proc.kill();
      fs.rmSync(profile, { recursive: true, force: true });
    },
  };
  return api;
}

function deserialize(v) {
  if (!v) return v;
  switch (v.type) {
    case 'undefined': return undefined;
    case 'null': return null;
    case 'string': case 'number': case 'boolean': return v.value;
    case 'array': return v.value.map(deserialize);
    case 'object': return Object.fromEntries(v.value.map(([k, x]) => [typeof k === 'string' ? k : deserialize(k), deserialize(x)]));
    default: return `<${v.type}>`;
  }
}

module.exports = { launch };

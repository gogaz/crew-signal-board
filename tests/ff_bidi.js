'use strict';
const { spawn } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

// The page refreshes its data every 5 s and its info every 15 s. The checks wait for these refreshes,
// so the timers of the page run faster. The code of the page stays the same. A tick waits for the end
// of the requests in flight: at the real pace, a refresh does not overlap an action.
// `__quiet()` resolves when no request is in flight and Alpine has drawn: Alpine shows an `x-show`
// element one frame after the change of the DOM. A request without an answer holds it for 1 s at most.
const FAST_TIMERS = `() => {
  let flying = 0;
  const fetch = window.fetch.bind(window);
  window.fetch = (...args) => {
    flying += 1;
    const end = () => setTimeout(() => { flying -= 1; }, 0);
    const answer = fetch(...args);
    answer.then((r) => r.clone().arrayBuffer()).then(end, end);
    return answer;
  };
  const interval = window.setInterval.bind(window);
  window.setInterval = (f, ms, ...args) => (ms < 1000 ? interval(f, ms, ...args)
    : interval(() => { if (!flying) f(...args); }, 250));
  window.__quiet = async () => {
    for (let i = 0; i < 200 && flying; i++) await new Promise((r) => setTimeout(r, 5));
    await new Promise((r) => requestAnimationFrame(() => setTimeout(r, 0)));
  };
}`;

// Firefox chooses a free port and prints it on stderr: two runs at the same time do not collide.
// The first start on a cold CI runner can take more than 20 s. The errors carry what Firefox wrote.
function listeningPort(proc, ms = 60000) {
  return new Promise((resolve, reject) => {
    let text = '';
    const said = () => (text && text.trim() ? `:\n${text.trim().slice(-2000)}` : ', stderr is empty');
    const timer = setTimeout(() => reject(new Error(`Firefox BiDi did not start in ${ms / 1000} s${said()}`)), ms);
    const fail = (e) => { clearTimeout(timer); reject(e); };
    proc.once('error', fail);
    proc.once('exit', (code) => fail(new Error(`Firefox exited (${code}) before BiDi started${said()}`)));
    // The listener stays: it drains stderr for the whole run.
    proc.stderr.on('data', (d) => {
      if (text === null) return;
      text += d;
      const m = text.match(/WebDriver BiDi listening on ws:\/\/[^\s:]+:(\d+)\s/);
      if (m) { text = null; clearTimeout(timer); resolve(Number(m[1])); }
    });
  });
}

async function launch({ dark = false } = {}) {
  const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'csb-ff-'));
  fs.writeFileSync(path.join(profile, 'user.js'), [
    `user_pref("layout.css.prefers-color-scheme.content-override", ${dark ? 0 : 1});`,
    'user_pref("browser.shell.checkDefaultBrowser", false);',
    'user_pref("security.fileuri.strict_origin_policy", true);',
    'user_pref("datareporting.policy.dataSubmissionEnabled", false);',
    'user_pref("toolkit.telemetry.reportingpolicy.firstRun", false);',
  ].join('\n'));
  const proc = spawn('firefox', ['--headless', '--no-remote', '--profile', profile,
    '--remote-debugging-port=0'], { stdio: ['ignore', 'ignore', 'pipe'] });
  let ws;
  try {
    const port = await listeningPort(proc);
    ws = await new Promise((resolve, reject) => {
      const s = new WebSocket(`ws://127.0.0.1:${port}/session`);
      s.onopen = () => resolve(s);
      s.onerror = () => reject(new Error('Firefox BiDi refused the connection'));
    });
  } catch (e) {
    proc.kill();
    throw e;
  }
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
    await send('script.addPreloadScript', { functionDeclaration: FAST_TIMERS });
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

'use strict';
// Checks the real page in headless Firefox (WebDriver BiDi, no npm dependency).
// Usage: node tests/firefox_check.js <path to csb> [screenshot-dir]
const { launch } = require('./ff_bidi.js');
const { execFileSync, spawn } = require('node:child_process');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const http = require('node:http');
const os = require('node:os');
const path = require('node:path');
const { DatabaseSync } = require('node:sqlite');

const ROOT = path.dirname(__dirname);
const CSB = path.resolve(process.argv[2] || path.join(ROOT, 'target', 'release', 'csb'));
const OUT = path.resolve(process.argv[3] || fs.mkdtempSync(path.join(os.tmpdir(), 'csb-shots-')));
fs.mkdirSync(OUT, { recursive: true });

// Throwaway root: database, prompts, test config (detach by spawn), declaration of the test
// harness (fake claude).
const APP = fs.mkdtempSync(path.join(os.tmpdir(), 'csb-app-'));
fs.cpSync(path.join(ROOT, 'prompts'), path.join(APP, 'prompts'), { recursive: true });
const FAKE_OUT = fs.mkdtempSync(path.join(os.tmpdir(), 'csb-fake-'));
const fake = path.join(ROOT, 'tests', 'fake-claude.sh');
fs.mkdirSync(path.join(APP, 'local'), { recursive: true });
const HARNESS = {
  bin: fake,
  args: ['-p'],
  options: { session_id: '--session-id', name: '--name', worktree: '--worktree' },
  permissions: {
    default: ['--allowedTools', 'Bash({board} *)'],
    skipper: ['--allowedTools', 'Bash({board} *)', 'Edit(/{epic_dir}/**)'],
    'read-only': ['--allowedTools', 'Read'],
  },
  cloud: { args: ['--cloud'], link_prefix: 'https://claude.ai/code/' },
  sessions_dir: path.join(APP, 'desktop'),
  login: { check: ['auth', 'status'], command: ['auth', 'login'] },
};
const setHarness = (h) => fs.writeFileSync(path.join(APP, 'local', 'harness.json'), JSON.stringify(h));
setHarness(HARNESS);
fs.writeFileSync(path.join(APP, 'config.json'), JSON.stringify({
  default_repo_dir: APP, detach: 'spawn',
  repos: {
    web: { path: APP, github: 'acme/app', status: 'home', base: 'develop' },
    data: { path: path.join(APP, 'data'), github: 'o/data', status: 'guest', base: 'main', conventions: ['AGENTS.md'] },
  },
  authors: ['firefox-check'],
  // No test reaches the real `gh`: the defaults of both keys call it.
  pr_watch: [path.join(ROOT, 'tests', 'fake-pr-watch.sh'), '{github}'],
  pr_ready: [path.join(ROOT, 'tests', 'fake-pr-ready.sh'), '{pr}'],
  jobs: { sweep: { argv: ['true'] } },
}));
const desk = path.join(APP, 'desktop', 'acct', 'org');
fs.mkdirSync(desk, { recursive: true });
fs.writeFileSync(path.join(desk, 'scheduled-tasks.json'), JSON.stringify({ scheduledTasks: [
  { id: 'sentinel-watch', displayName: 'Crew — 🚨 sentinel', cronExpression: '0 8,12 * * 1-5', enabled: true,
    lastRunAt: new Date(Date.now() - 3600e3).toISOString() },
  { id: 'captain-watch', displayName: 'Captain — 👑', cronExpression: '0 10 * * 1-5', enabled: true,
    lastRunAt: new Date(Date.now() - 7200e3).toISOString() },
  { id: 'other-task', displayName: 'Not a resident', cronExpression: '0 9 * * *', enabled: true }] }));
fs.writeFileSync(path.join(desk, 'local_abc-123.json'), JSON.stringify({ sessionId: 'local_abc-123',
  scheduledTaskId: 'sentinel-watch', createdAt: Date.now() - 3600e3,
  postTurnSummary: { status_category: 'completed', status_detail: 'nothing to report' },
  turnWrapUp: { description: 'Sentinel created <b>two</b> issues.' } }));
fs.writeFileSync(path.join(desk, 'local_old-1.json'), JSON.stringify({ sessionId: 'local_old-1',
  scheduledTaskId: 'sentinel-watch', createdAt: Date.now() - 9 * 86400e3,
  postTurnSummary: { status_category: 'completed', status_detail: 'old pass' } }));
fs.writeFileSync(path.join(desk, 'local_captain-1.json'), JSON.stringify({ sessionId: 'local_captain-1',
  scheduledTaskId: 'captain-watch', createdAt: Date.now() - 7200e3,
  postTurnSummary: { status_category: 'blocked', status_detail: 'answer Q1 expected' },
  turnWrapUp: { description: 'The captain ranked 3 proposals.' } }));

const CLI_ENV = { ...process.env };
for (const k of ['CSB_SESSION', 'CLAUDE_CODE_HOST_SESSION_ID', 'CLAUDE_CODE_SESSION_ID']) delete CLI_ENV[k];
const cliAs = (author, args, input) => execFileSync(CSB, ['--root', APP, '--author', author, ...args],
  { encoding: 'utf8', input, env: CLI_ENV });
const cli = (args, input) => cliAs('firefox-check', args, input);
// An epic made by hand is manual; the checks of the managed epics set it automatic.
const autoEpic = (title, emoji) => {
  const id = cliAs('cli', ['epic', 'add', '--title', title, '--emoji', emoji]).trim();
  cliAs('cli', ['epic', 'skipper-mode', id, 'auto']);
  return id;
};
const routines = path.join(APP, 'routines');
fs.mkdirSync(routines, { recursive: true });
// Test registry, plus a resident added without a rebuild: the page shows it.
const registry = JSON.parse(fs.readFileSync(path.join(ROOT, 'tests', 'fixtures', 'residents.json'), 'utf8'));
registry.residents.push({ id: 'owl', icon: '🦉', skill: 'sentinel', routine: 'owl-watch', notes_signals: true, creates_tasks: true });
fs.cpSync(path.join(ROOT, 'tests', 'fixtures', 'skills'), path.join(APP, 'skills'), { recursive: true });
fs.writeFileSync(path.join(APP, 'residents.json'), JSON.stringify(registry));
fs.writeFileSync(path.join(routines, 'sentinel-watch.md'), 'Test pass.\n');
fs.writeFileSync(path.join(routines, 'captain-watch.md'), 'Test pass of the captain.\n');
fs.writeFileSync(path.join(routines, 'unblocker-watch.md'), 'Test pass of the unblocker.\n');
fs.writeFileSync(path.join(routines, 'reviewer-watch.md'), 'Test pass of the reviewer.\n');
fs.writeFileSync(path.join(APP, 'prompts', 'skipper.md'), 'Skipper of the epic {id}, reason: {reason}.\n');
const UUID = '123e4567-e89b-42d3-a456-426614174000';
cli(['pass', 'sweeper-watch', '--summary', 'Sweeper <b>publishes</b> by hand', '--session', UUID]);
cli(['pass', 'sentinel-watch', '--summary', 'Sentinel publishes its summary', '--session', 'local_abc-123']);

const hostile = [
  '**Bold** and `code <b>x</b>` and <script>window.__pwned = 1</script>',
  '<img src=x onerror="window.__pwned = 2">',
  '<div x-data="{a: window.__pwned = 8}" @click="window.__pwned = 9">alpine</div>',
  '- [safe link](https://example.com/a?b=1&c=2)',
  '- [trap](javascript:window.__pwned=3)',
  '  - sub-point with https://example.com/x.',
  '',
  '```',
  '<script>window.__pwned = 4</script>',
  '```',
  'x'.repeat(3000),
].join('\n');
cli(['add', '--fingerprint', 'test:hostile', '--title', 'fix(x): <script>window.__pwned=5</script>', '--agent', 'lookout',
  '--complexity', 'forbidden', '--icon', '⛔', '--reason', 'writes in production <b>no</b>',
  '--summary', 'Very long '.repeat(80), '--status', '<i>not</i> <script>window.__pwned=6</script>', '--facts', '@-'], hostile);
cli(['add', '--fingerprint', 'test:closed', '--title', 'chore: closed', '--agent', 'reviewer', '--complexity', 'easy',
  '--state', 'merged', '--summary', 'Closed task']);
cli(['add', '--fingerprint', 'test:pr', '--title', 'perf: pr', '--agent', 'listener', '--complexity', 'easy',
  '--state', 'in-review', '--pr', 'https://github.com/acme/app/pull/1', '--summary', 'With PR']);
cli(['event', 'test:hostile', '--kind', 'diagnosis', '--body', '## Diagnostic\n<script>window.__pwned=7</script> **cause**']);

// The condition must still hold once the page is quiet (`__quiet` of `ff_bidi.js`): the check that
// follows reads a page that no late answer changes.
async function waitFor(b, expr, what, ms = 20000) {
  if (process.env.CSB_DEBUG) console.log('waiting:', what);
  const end = Date.now() + ms;
  for (;;) {
    if (await b.eval(expr)) {
      await b.eval('window.__quiet()');
      if (await b.eval(expr)) return;
    }
    if (Date.now() > end) throw new Error(`timeout: ${what}`);
    await new Promise((r) => setTimeout(r, 25));
  }
}

const D = 'Alpine.$data(document.body)';
// Opens a tab of the page from any view: the button of its view, then its own. The checks start and
// end on the filter "Active" of the view "Tasks".
const TASK_FILTERS = ['active', 'paused', 'closed'];
const TASK_COUNTS = `[...document.querySelectorAll('[data-filter="task-state"] option')].map((o) => o.textContent)`;
const taskCount = (key) => `document.querySelector('[data-filter="task-state"] option[value="${key}"]').textContent`;
async function tabTo(b, tab) {
  await b.eval(`document.getElementById('view-${TASK_FILTERS.includes(tab) ? 'tasks' : 'agents'}').click()`);
  if (TASK_FILTERS.includes(tab)) {
    const select = `document.querySelector('[data-filter="task-state"]')`;
    await waitFor(b, `${select} && ${select}.options.length === ${TASK_FILTERS.length}`, 'filter of the task table');
    await b.eval(`(() => { const s = ${select}; s.value = '${tab}'; s.dispatchEvent(new Event('change')); })()`);
    await waitFor(b, `${D}.taskFilter === '${tab}'`, `filter "${tab}"`);
    return;
  }
  await waitFor(b, `document.getElementById('tab-${tab}')`, `button of the tab "${tab}"`);
  await b.eval(`document.getElementById('tab-${tab}').click()`);
  await waitFor(b, `document.getElementById('tab-${tab}').getAttribute('aria-selected') === 'true'`, `tab "${tab}"`);
}
// Rejected tasks of the week and of the previous one, as the "Results" tab shows them.
const WEEK_REJECTED = `(() => { const m = ${D}.weekCards.find((x) => x.key === 'rejected'); return 'Rejected ' + m.value + ' (' + m.prev + ')'; })()`;
// The history of the modal is folded (one line per event). UNFOLD clicks the folded events;
// HISTORY unfolds them and reads the text: a poll of `waitFor` reads the full bodies on its next pass.
const UNFOLD = `document.querySelectorAll('.modal [data-event-toggle][aria-expanded="false"]').forEach((x) => x.click())`;
const HISTORY = `(${UNFOLD}, [...document.querySelectorAll('.modal .events > li')].map((li) => li.textContent).join(' | '))`;
// Text of the history, every event unfolded and rendered.
async function historyText(b) {
  await b.eval(UNFOLD);
  return b.eval(`new Promise((r) => setTimeout(r, 50)).then(() => ${HISTORY})`);
}
const calls = () => fs.readdirSync(FAKE_OUT).filter((f) => f.endsWith('.json'))
  .map((f) => ({ ...JSON.parse(fs.readFileSync(path.join(FAKE_OUT, f), 'utf8')),
    stdin: fs.readFileSync(path.join(FAKE_OUT, f + '.stdin'), 'utf8') }));

async function startServer() {
  const srv = spawn(CSB, ['--root', APP, 'serve', '--port', '0', '--idle-minutes', '0'],
    { env: { ...process.env, FAKE_CLAUDE_OUT: FAKE_OUT }, stdio: ['ignore', 'pipe', 'inherit'] });
  const line = await new Promise((resolve, reject) => {
    srv.stdout.once('data', (d) => resolve(String(d)));
    srv.once('exit', (c) => reject(new Error(`csb serve exited (${c})`)));
  });
  const url = line.trim().split('\n')[0];
  assert.match(url, /^http:\/\/127\.0\.0\.1:\d+\/$/);
  return { srv, url };
}

const TABS_TEXT = `[...document.querySelectorAll('[role=tablist] [role=tab]')].map((t) => [t.textContent, t.getAttribute('aria-selected'), t.tabIndex].join('|'))`;
async function tableChecks(b, url) {
  await b.navigate(url);
  await waitFor(b, `window.Alpine && ${D}.loadedAt && document.querySelectorAll('tbody tr').length > 0`, 'rows');
  assert.equal(await b.eval(`document.querySelectorAll('tbody tr').length`), 2, 'closed tasks hidden by default');
  const tabs = await b.eval(TABS_TEXT);
  assert.deepEqual(tabs, ['Tasks|true|0', 'PRs (0)|false|-1', 'Agents|false|-1'], 'views, no tab in "Tasks"');
  assert.deepEqual(await b.eval(TASK_COUNTS), ['Active (2)', 'Paused (0)', 'Closed (1)'], 'choices of the filter');
  assert.equal(await b.eval(`document.querySelector('[data-filter="task-state"]').value`), 'active');
  await tabTo(b, 'activity');
  assert.deepEqual(await b.eval(TABS_TEXT), ['Tasks|false|-1', 'PRs (0)|false|-1', 'Agents|true|0', 'Activity & events (0)|true|0', 'Signals (0)|false|-1', 'Results|false|-1', 'Memory (0)|false|-1', 'Schedules|false|-1'], 'views, then tabs of "Agents"');
  await tabTo(b, 'closed');
  await waitFor(b, `document.querySelectorAll('tbody tr').length === 1 && document.querySelector('tbody tr .badge').textContent === 'Merged'`, 'filter "Closed"');
  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt && ${D}.taskFilter === 'closed' && document.querySelector('[data-filter="task-state"]').value === 'closed' && document.querySelectorAll('tbody tr').length === 1`, 'filter kept on reload');
  await tabTo(b, 'active');
  await waitFor(b, `document.querySelectorAll('tbody tr').length === 2`, 'back to "Active"');
  const rowH = await b.eval(`document.querySelector('tbody tr[data-id="1"]').getBoundingClientRect().height`);
  assert.ok(rowH < 90, `long row limited to 3 lines (height ${rowH})`);
  assert.equal(await b.eval(`document.querySelector('tbody tr[data-id="1"] td:nth-child(5)').textContent.includes('<script>')`), true);
  await b.screenshot(path.join(OUT, 'table.png'));
  await tabTo(b, 'activity');
  // One row per agent with a pass in the last 7 days: the 9-day-old run of the sentinel is out.
  await waitFor(b, `document.querySelectorAll('.feed-list li').length === 3`, 'activity feed');
  const feed = await b.eval(`[...document.querySelectorAll('.feed-list li')].map((li) => ({
    agent: li.dataset.agent, text: li.textContent.replace(/\\s+/g, ' ').trim(),
    href: li.querySelector('a.feed-sum') ? li.querySelector('a.feed-sum').getAttribute('href') : null,
    button: !!li.querySelector('button.feed-sum'), bold: li.querySelectorAll('b').length,
    bars: li.querySelectorAll('[data-bars] .bar').length, today: li.querySelector('[data-today]').textContent }))`);
  assert.deepEqual(feed.map((e) => e.agent), ['sweeper-watch', 'sentinel-watch', 'captain-watch'],
    'newest to oldest, one row per agent');
  assert.ok(/🪣 sweeper/.test(feed[0].text) && feed[0].text.includes('Sweeper <b>publishes</b> by hand') && feed[0].button, feed[0].text);
  assert.ok(feed.every((e) => e.bold === 0), 'summaries shown as text');
  assert.ok(feed.every((e) => e.bars === 7 && /^\d+ today$/.test(e.today)), 'seven bars and the passes of today on each row: ' + JSON.stringify(feed));
  assert.ok(feed[1].text.includes('Sentinel publishes its summary') && !feed[1].text.includes('two'), 'the published pass replaces the summary of the app');
  assert.equal(feed[1].href, 'claude://code/continue?session=local_abc-123');
  assert.ok(feed[2].text.includes('The captain ranked 3 proposals'), feed[2].text);
  assert.ok(feed.every((e) => !/your turn/.test(e.text)), 'no "your turn" pill');
  assert.ok(/^👑 captain /.test(feed[2].text) && !/brain,/.test(feed[2].text), 'captain name in the feed: ' + feed[2].text);
  assert.deepEqual(await b.eval(`[...document.querySelectorAll('[data-filter="agent"] option')].map((o) => o.textContent)`),
    ['All agents', '👑 captain', '🚨 sentinel', '📻 listener', '🧹 unblocker', '🪣 sweeper', '🔭 lookout', '🔍 reviewer', '🗺️ cartographer', '🎧 support', '📊 usage', '🦉 owl', '⚓ admiral', '⛵ skipper'],
    'one name per agent in the filter, including the resident added to residents.json');
  assert.equal(await b.eval(`!!document.querySelector('.feed-more, [data-act="feed-more"]')`), false, 'no accordion of earlier passes');
  assert.deepEqual(await b.eval(`[...document.querySelectorAll('.feed-cards [data-metric]')].map((c) => c.dataset.metric + ':' + c.querySelectorAll('.bar').length)`),
    ['created:14', 'open:0', 'signals:0', 'merged-daily:0', 'merged-weekly:0'], 'five metric cards, 14 bars on the first one');
  assert.equal(await b.eval(`!!document.querySelector('.cards, [data-act="view"], [data-act="runs"]')`), false, 'no more cards or card buttons');
  await b.eval(`document.querySelector('.feed-list li button.feed-sum').click()`);
  await waitFor(b, `(() => { const i = document.querySelector('.feed-list .cmd input'); return i && i.value.endsWith(' --resume ${UUID}'); })()`, 'resume command of the pass');
  assert.deepEqual(await b.eval(`[...document.querySelectorAll('[data-act="run-agent"]')].map((x) => x.dataset.agent)`),
    ['captain'], 'only the captain launches from the feed, even with an enabled routine for another resident');
  assert.deepEqual(await b.eval(`[...document.querySelectorAll('.feed-head button[data-act^="run-"]')].map((x) => x.dataset.act + ':' + x.textContent)`),
    ['run-agent:👑', 'run-admiral:⚓'], '⚓ right after 👑');
  // The registry comes with /api/board, sometimes after /api/info: the "Launch" line follows it without
  // waiting for the next /api/info.
  await b.eval(`(() => { const d = ${D}; d.setResidents(JSON.parse(d.residentsKey).map((a) => a.id === 'captain' ? { ...a, launchable: false } : a)); })()`);
  await waitFor(b, `document.querySelectorAll('[data-act="run-agent"]').length === 0`, '"Launch" line that follows the registry');
  await b.eval(`(() => { const d = ${D}; d.setResidents(JSON.parse(d.residentsKey).map((a) => a.id === 'captain' ? { ...a, launchable: true } : a)); })()`);
  await waitFor(b, `document.querySelectorAll('[data-act="run-agent"]').length === 1`, 'captain button rendered from the registry');
  assert.ok(await b.eval(`document.querySelector('[data-act="run-admiral"]').title.includes('admiral round')`), 'admiral tooltip');

  // Picking an agent filters the board and the feed; "All agents" removes the filter.
  const pick = (v) => b.eval(`(() => { const s = document.querySelector('[data-filter="agent"]'); s.value = '${v}';
    s.dispatchEvent(new Event('change')); })()`);
  await pick('lookout');
  await waitFor(b, `document.querySelector('.feed') && document.querySelectorAll('.feed-list li').length === 0`, 'filter by agent, feed');
  await tabTo(b, 'active');
  await waitFor(b, `document.querySelectorAll('tbody tr').length === 1`, 'filter by agent, board');
  assert.equal(await b.eval(`document.querySelector('tbody tr').dataset.id`), '1');
  await pick('sentinel');
  await tabTo(b, 'activity');
  await waitFor(b, `document.querySelectorAll('.feed-list li').length === 1`, 'filtered feed');
  await pick('');
  await waitFor(b, `document.querySelectorAll('.feed-list li').length === 3`, 'filter removed, feed');
  assert.equal(await b.eval(`!!document.querySelector('.metrics, [data-metric="runs"], [data-week]')`), false, 'no "This week" strip outside the "Results" tab');
  await b.screenshot(path.join(OUT, 'activity.png'));
  await tabTo(b, 'active');
  await waitFor(b, `document.querySelectorAll('tbody tr').length === 2`, 'filter removed, board');

  await b.navigate(url + '#task=1');
  await waitFor(b, `document.querySelector('.modal')`, 'dialog');
  // The diagnosis of an agent is outside the default filter of the history: "All", then unfold.
  // The filter stays for the tab: the next checks read every event.
  await b.eval(`document.querySelector('.modal [data-history-filter="all"]').click()`);
  await waitFor(b, `(${UNFOLD}, document.querySelectorAll('.modal .events > li .md').length === document.querySelectorAll('.modal .events > li').length
    && document.querySelectorAll('.modal .events > li').length > 1)`, 'history unfolded');
  const m = await b.eval(`(() => {
    const md = document.querySelector('.modal');
    return {
      pwned: window.__pwned === undefined ? null : window.__pwned,
      scripts: md.querySelectorAll(['script', 'img', 'iframe', '[onerror]', '[x-data]', '[\\\\@click]'].map((x) => '.md ' + x).join(', ')).length,
      hrefs: [...md.querySelectorAll('.md a')].map((a) => a.getAttribute('href')),
      rels: [...md.querySelectorAll('.md a')].map((a) => a.rel),
      strong: md.querySelectorAll('.md strong').length,
      code: md.querySelectorAll('.md code').length,
      pre: md.querySelector('.md pre') ? md.querySelector('.md pre').textContent : '',
      nested: md.querySelectorAll('.md ul ul li').length,
      text: md.textContent,
    };
  })()`);
  assert.equal(m.pwned, null, 'no script from the database runs');
  assert.equal(m.scripts, 0, 'no active tag or directive in the dialog');
  assert.ok(m.hrefs.every((h) => /^https?:\/\//.test(h)), `http(s) links only: ${m.hrefs}`);
  assert.ok(m.rels.length >= 2 && m.rels.every((r) => r === 'noopener noreferrer'), `rel: ${m.rels}`);
  assert.ok(m.strong >= 2 && m.code >= 2 && m.nested === 1, JSON.stringify({ s: m.strong, c: m.code, n: m.nested }));
  assert.ok(m.pre.includes('<script>window.__pwned = 4</script>'));
  assert.ok(m.text.includes('<img src=x onerror=') && m.text.includes('javascript:window.__pwned=3'));
  assert.ok(m.hrefs.includes('https://example.com/x'), 'final punctuation outside the link');
  await b.screenshot(path.join(OUT, 'modal.png'));
  await b.eval(`document.querySelector('.modal .close').click()`);
  await waitFor(b, `!document.querySelector('.modal') && location.hash === ''`, 'close');

  // A write by the CLI shows up without a click.
  cli(['update', 'test:pr', '--status', 'Reloaded without a click', '--state', 'merged']);
  cli(['add', '--fingerprint', 'test:new', '--title', 'feat: new', '--agent', 'sentinel', '--complexity', 'easy',
    '--summary', 'Arrived after opening']);
  await waitFor(b, `[...document.querySelectorAll('tbody td')].some((td) => td.textContent.includes('Arrived after opening'))`, 'refresh', 15000);
  assert.equal(await b.eval(`document.querySelectorAll('tbody tr').length`), 2, 'the merged task leaves the view');

  // A lock on the id of a task, or on its PR in any spelling, shows on its row.
  const newId = cli(['find', 'test:new']).split('\t')[0];
  cliAs('unblocker', ['lock', newId, '--note', '<b>pawn</b> launched']);
  await waitFor(b, `document.querySelector('tbody tr[data-id="${newId}"] [data-lock]')`, 'lock shown', 15000);
  const lock = await b.eval(`(() => { const el = document.querySelector('tbody tr[data-id="${newId}"] [data-lock]');
    return { text: el.textContent, title: el.title, bold: el.querySelectorAll('b').length,
      others: document.querySelectorAll('[data-lock]').length }; })()`);
  assert.ok(/^🔒 unblocker · \d\d:\d\d$/.test(lock.text), lock.text);
  assert.ok(lock.title.includes('taken by 🧹 unblocker'), lock.title);
  assert.ok(lock.title.includes('<b>pawn</b> launched') && lock.bold === 0 && lock.others === 1, JSON.stringify(lock));
  cli(['unlock', newId]);
  await waitFor(b, `!document.querySelector('[data-lock]')`, 'lock removed', 15000);
  cli(['update', newId, '--pr', 'https://github.com/acme/app/pull/4040/files']);
  cliAs('unblocker', ['lock', 'https://github.com/ACME/App/pull/4040']);
  await waitFor(b, `document.querySelector('tbody tr[data-id="${newId}"] [data-lock]')`, 'PR lock on the row of its task', 15000);
  cli(['unlock', 'https://github.com/acme/app/pull/4040']);
  cli(['update', newId, '--pr', '']);
  await waitFor(b, `!document.querySelector('[data-lock]')`, 'PR lock removed', 15000);
}

// The captain launches by hand from the feed; the lock prevents a double launch.
async function feedChecks(b, url) {
  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt`, 'page loaded');
  await tabTo(b, 'activity');
  const brain = `document.querySelector('[data-act="run-agent"][data-agent="captain"]')`;
  await waitFor(b, brain, 'captain button');
  assert.equal(await b.eval(`!!document.querySelector('[data-act="run-agent"][data-agent="sentinel"]')`), false, 'no button for a resident that is not launchable');
  cli(['lock', 'pass:captain-watch', '--note', 'scheduled pass']);
  await waitFor(b, `(() => { const x = ${brain};
    return x.disabled && x.textContent === '🔒' && x.title.includes('captain is already running'); })()`, 'captain locked', 15000);
  cli(['unlock', 'pass:captain-watch']);
  await waitFor(b, `!${brain}.disabled && ${brain}.textContent === '👑'`, 'captain unlocked', 15000);
  const before = calls().length;
  await b.eval(`${brain}.click()`);
  // The fake claude publishes no pass and exits with 0: a silent pass, a muted mark and no pill.
  // The row keeps the summary of the last pass with work.
  const captainRow = `document.querySelector('.feed-list li[data-agent="captain-watch"]')`;
  await waitFor(b, `${D}.passes.some((p) => p.agent === 'captain-watch' && p.outcome === 'silent'
    && p.summary === 'Session ended, exit code 0, no pass published.')`, 'end of the pass', 15000);
  await waitFor(b, `(() => { const li = ${captainRow}; const mark = li.querySelector('[data-silent]');
    return mark.offsetParent !== null && mark.title === 'no pass published' && li.querySelector('[data-failed]').offsetParent === null
      && li.querySelector('.feed-sum').textContent === 'The captain ranked 3 proposals.'; })()`, 'muted mark of the silent pass', 15000);
  for (let i = 0; i < 50 && calls().length === before; i++) await new Promise((r) => setTimeout(r, 100));
  const c = calls().filter((x) => x.agent === 'captain-watch');
  assert.equal(c.length, 1, 'one session for the captain');
  assert.ok(c[0].stdin.includes('/out/routines/captain-watch.md') && /^[0-9a-f-]{36}$/.test(c[0].session), JSON.stringify(c[0]));
  await waitFor(b, `!${brain}.disabled`, 'captain lock removed', 15000);
  await b.screenshot(path.join(OUT, 'feed.png'));
  await tabTo(b, 'active');
}

async function actionChecks(b, url) {
  const id = Number(cli(['find', 'test:new']).split('\t')[0]);
  await b.navigate(url + '#task=' + id);
  await waitFor(b, `document.querySelector('.modal .actions')`, 'dialog with actions');
  const badge = `document.querySelector('.modal .line .badge').textContent`;
  const click = (act) => b.eval(`document.querySelector('.modal [data-act="${act}"]').click()`);
  const type = (sel, text) => b.eval(`(() => { const el = document.querySelector('${sel}'); el.value = ${JSON.stringify(text)};
    el.dispatchEvent(new Event('input')); })()`);
  const history = HISTORY;

  await type('.modal .actions textarea', 'Reason: out of scope <b>x</b>');
  await click('ignored');
  // 🚫 asks for the reason first; the note of the dialog goes with it.
  await waitFor(b, `document.querySelectorAll('[data-reject] [data-reason]').length === 7`, 'choice of the refusal reason');
  assert.deepEqual(await b.eval(`[...document.querySelectorAll('[data-reject] [data-reason]')].map((x) => x.dataset.reason)`),
    ['duplicate', 'too-complex', 'too-big', 'out-of-scope', 'wrong', 'no-value', 'other'], 'the seven reasons');
  assert.equal(await b.eval(`${badge}`), 'Proposed', 'nothing written before the reason');
  await b.screenshot(path.join(OUT, 'refusal-reason.png'));
  await b.eval(`document.querySelector('[data-reject] [data-reason="out-of-scope"]').click()`);
  await waitFor(b, `${badge} === 'Ignored'`, 'rejection without a reload');
  assert.equal(await b.eval(`${D}.tasks.find((t) => t.id === ${id}).closed_reason`), 'out-of-scope', 'reason saved');
  assert.equal(await b.eval(`!!document.querySelector('[data-reject]')`), false, 'reason choice closed');
  assert.ok((await historyText(b)).includes('Reason: out of scope <b>x</b>'));
  assert.ok((await historyText(b)).includes('Refusal reason: out-of-scope.'), 'reason in the history');
  assert.deepEqual(await b.eval(`[...document.querySelectorAll('.modal section.actions .acts button')].map((x) => x.dataset.act)`), ['proposed', 'paused'], 'dialog of a rejected task: ♻️ and ⏸');
  await click('proposed');
  await waitFor(b, `${badge} === 'Proposed'`, 'task proposed again without a reload');
  await click('ready');
  await waitFor(b, `${badge} === 'Ready'`, 'go-ahead without a reload');
  assert.match(await b.eval(WEEK_REJECTED), /Rejected 1 \(0 at the same point/);
  await type('.modal .actions textarea', 'Note from the page');
  await click('note');
  await waitFor(b, `(${history}).includes('Note from the page')`, 'note');
  assert.equal(await b.eval(`document.querySelector('.modal .actions textarea').value`), '', 'note cleared');
  assert.ok((await historyText(b)).includes('· board'), 'page author shown as is');

  // Only the note of the operator has ✏️; editing it keeps the text as data.
  cliAs('reviewer', ['event', String(id), '--body', 'Reviewer note']);
  await waitFor(b, `(${history}).includes('Reviewer note')`, 'note of an agent');
  assert.ok((await historyText(b)).includes('· 🔍 reviewer'), 'author name in the history');
  assert.equal(await b.eval(`document.querySelectorAll('.modal [data-act="edit-note"]').length`), 1, '✏️ on the only note of the operator');
  await click('edit-note');
  await waitFor(b, `document.querySelector('.modal .ev-editor textarea') && document.querySelector('.modal .ev-editor textarea').value === 'Note from the page'`, 'note editor');
  await type('.modal .ev-editor textarea', 'Note fixed <img src=x onerror="window.__pwned=30">');
  await b.eval(`document.querySelector('.modal .ev-editor textarea').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', ctrlKey: true, bubbles: true }))`);
  await waitFor(b, `!document.querySelector('.modal .ev-editor') && (${history}).includes('Note fixed <img src=x')`, 'note edited');
  assert.ok(!(await historyText(b)).includes('Note from the page'), 'old text replaced');
  assert.equal(await b.eval(`document.querySelectorAll('.modal .events img').length`), 0, 'edited note shown as text');
  const edited = JSON.parse(cli(['show', String(id), '--json'])).events.find((e) => e.body.startsWith('Note fixed'));
  assert.ok(edited && edited.kind === 'note' && edited.author === 'board', JSON.stringify(edited));

  // Ready task: 🚫 ⏸ ♟️; ♟️ launches a cloud pawn. No ☁ and no "Interact" on the page.
  const acts = (scope) => b.eval(`[...document.querySelectorAll('${scope}')].map((x) => x.dataset.act)`);
  assert.deepEqual(await acts('.modal section.actions .acts button'), ['ignored', 'paused', 'pawn'], 'buttons of a ready task in the dialog');
  await click('pawn');
  await waitFor(b, `(${history}).includes('Agent launched from the board, mode cloud')`, 'cloud pawn from the dialog');
  await waitFor(b, `[...document.querySelectorAll('.modal .line a')].some((a) => a.href === 'https://claude.ai/code/session_01FAKE' && a.textContent === 'cloud session')`, 'cloud session link', 30000);
  // A local session launched by the CLI keeps its resume command. The cloud pawn keeps its lock:
  // a second pawn is refused until the operator ends it.
  assert.ok(JSON.parse(cli(['locks', '--json'])).some((l) => l.key === String(id)), 'the cloud pawn keeps its lock');
  cli(['unlock', String(id)]);
  execFileSync(CSB, ['--root', APP, '--author', 'cli', 'launch', String(id), '--mode', 'local'],
    { encoding: 'utf8', env: { ...CLI_ENV, FAKE_CLAUDE_OUT: FAKE_OUT } });
  await waitFor(b, `(${history}).includes('Agent launched from the board, mode local')`, 'local launch by the CLI', 15000);
  await waitFor(b, `[...document.querySelectorAll('.modal .cmd input')].some((i) => i.value.startsWith(${JSON.stringify(fake)} + ' --resume ') && /--resume [0-9a-f-]{36}$/.test(i.value))`, 'resume command', 15000);
  await b.screenshot(path.join(OUT, 'modal-actions.png'));
  // Without the option `session_id`, the session gets no id: the page shows no command for it.
  const resumes = `[...document.querySelectorAll('.modal .cmd input')].filter((i) => i.value.includes(' --resume ')).length`;
  const before = await b.eval(resumes);
  for (let i = 0; i < 100 && JSON.parse(cli(['locks', '--json'])).some((l) => l.key === String(id)); i++) await new Promise((ok) => setTimeout(ok, 100));
  setHarness({ ...HARNESS, options: { name: '--name' } });
  execFileSync(CSB, ['--root', APP, '--author', 'cli', 'launch', String(id), '--mode', 'local'],
    { encoding: 'utf8', env: { ...CLI_ENV, FAKE_CLAUDE_OUT: FAKE_OUT } });
  setHarness(HARNESS);
  // Counts the events, not the text: an unfolded event holds its text twice.
  await waitFor(b, `[...document.querySelectorAll('.modal .events [data-event]')].filter((x) => x.textContent.includes('Agent launched from the board, mode local')).length === 2`,
    'local launch without a session id', 15000);
  assert.equal(await b.eval(resumes), before, 'no resume command for a session without a session id');

  await b.eval(`document.querySelector('.modal .close').click()`);
  await waitFor(b, `!document.querySelector('.modal')`, 'close');
  // The row actions: same rules as the dialog, without opening the dialog.
  const rowBtn = (act) => `document.querySelector('tbody tr[data-id="${id}"] [data-row-acts] [data-act="${act}"]')`;
  const rowActs = (tid) => b.eval(`[...document.querySelectorAll('tbody tr[data-id="${tid}"] [data-row-acts] button')].map((x) => x.dataset.act + ':' + x.disabled + ':' + x.getAttribute('aria-label') + ':' + x.textContent)`);
  assert.deepEqual(await rowActs(id), ['ignored:false:Reject:🚫', 'paused:false:Pause:⏸', 'pawn:false:Cloud pawn:♟️'], 'row buttons of a ready task');
  await b.eval(`${rowBtn('ignored')}.click()`);
  await waitFor(b, `document.querySelector('[data-reject] [data-reason]')`, 'reason choice from the row');
  await b.eval(`document.querySelector('[data-reject] .close').click()`);
  await waitFor(b, `!document.querySelector('[data-reject]')`, 'reason choice canceled');
  assert.equal(await b.eval(`${D}.tasks.find((t) => t.id === ${id}).state`), 'ready', 'cancel writes nothing');
  await b.eval(`${rowBtn('ignored')}.click()`);
  await waitFor(b, `document.querySelector('[data-reject] [data-reason]')`, 'reason choice from the row');
  await b.eval(`document.querySelector('[data-reject] [data-reason="duplicate"]').click()`);
  await waitFor(b, `${D}.tasks.find((t) => t.id === ${id}).state === 'ignored' && !${rowBtn('ignored')}`, 'rejection from the row');
  assert.equal(await b.eval(`${D}.tasks.find((t) => t.id === ${id}).closed_reason`), 'duplicate', 'reason from the row');
  assert.equal(await b.eval(`!!document.querySelector('.overlay')`), false, 'the row button does not open the dialog');
  await tabTo(b, 'closed');
  await waitFor(b, `${rowBtn('proposed')} && !${rowBtn('proposed')}.disabled`, 'rejected task in "Closed"');
  assert.deepEqual(await rowActs(id), ['proposed:false:Propose again:♻️', 'paused:false:Pause:⏸'], 'buttons of a rejected task: ♻️ then ⏸, no ✅');
  assert.match(await b.eval(`${rowBtn('proposed')}.parentElement.title`), /^Propose again: moves the rejected task back to proposed/, '♻️ tooltip');
  assert.equal(await b.eval(`[...document.querySelectorAll('[data-act]')].filter((x) => x.textContent.trim() === '♻️' && x.dataset.act !== 'proposed').length`), 0, '♻️ only on this button');
  await b.eval(`${rowBtn('proposed')}.focus(); document.activeElement.click()`);
  await waitFor(b, `${D}.tasks.find((t) => t.id === ${id}).state === 'proposed'`, 'back to proposed from the row with the keyboard');
  await tabTo(b, 'active');
  await waitFor(b, `${rowBtn('ready')}`, 'back to "Open"');
  assert.deepEqual(await rowActs(id), ['ready:false:Ready:✅', 'ignored:false:Reject:🚫'], 'task proposed again');
  await b.eval(`${rowBtn('ready')}.click()`);
  await waitFor(b, `${rowBtn('pawn')}`, 'go-ahead from the row');

  // One state, its buttons, in order.
  const prUrl = 'https://github.com/acme/app/pull/7777';
  const mk = (emp, extra) => Number(cli(['add', '--fingerprint', emp, '--title', `fix: ${emp}`, '--agent', 'sentinel', '--complexity', 'easy', ...extra]).trim());
  const proposed = mk('state:proposed', []);
  const inquiry = mk('state:inquiry', ['--investigation']);
  const running = mk('state:in-progress', ['--state', 'in-progress']);
  const withPr = mk('state:pr', ['--state', 'in-review', '--pr', prUrl]);
  await waitFor(b, `[${proposed}, ${inquiry}, ${running}, ${withPr}].every((x) => document.querySelector('tbody tr[data-id="' + x + '"] [data-row-acts]'))`, 'tasks of each state', 15000);
  assert.deepEqual(await rowActs(proposed), ['ready:false:Ready:✅', 'ignored:false:Reject:🚫'], 'proposed');
  assert.deepEqual(await rowActs(inquiry), ['ready:false:Ready:✅', 'ignored:false:Reject:🚫'], 'proposed investigation: no 🫆');
  assert.deepEqual(await rowActs(running), ['back-to-proposed:false:Back to proposed:↩', 'ignored:false:Reject:🚫', 'paused:false:Pause:⏸'], 'in progress: ↩, 🚫, ⏸');
  assert.match(await b.eval(`document.querySelector('tbody tr[data-id="${running}"] [data-act="back-to-proposed"]').parentElement.title`), /^Back to proposed: /, '↩ tooltip');
  assert.deepEqual(await rowActs(withPr), ['ignored:false:Reject:🚫', 'paused:false:Pause:⏸', 'unblock:false:Unblock:🧹', 'review:false:Reassess:👅'], 'in review');
  const tips = await b.eval(`[...document.querySelectorAll('tbody [data-row-acts] button')].map((x) => !!x.getAttribute('aria-label') && !!x.parentElement.title)`);
  assert.ok(tips.length > 0 && tips.every(Boolean), 'each icon button has a title and an aria-label');
  const tip = (tid, act) => b.eval(`document.querySelector('tbody tr[data-id="${tid}"] [data-act="${act}"]').parentElement.title`);
  assert.match(await tip(withPr, 'unblock'), /^Unblock: /);
  assert.match(await tip(withPr, 'review'), /^Reassess: /);
  assert.equal(await b.eval(`document.querySelectorAll('[data-act="local"], [data-act="cloud"], [data-act="interact"], [aria-label="Interact"]').length`), 0, 'no ▶, no ☁, no Interact');
  assert.ok(!(await b.eval(`document.body.textContent`)).includes('Interact'), 'no "Interact" text');

  // ↩: a pawn that will open no PR. The task goes back to proposed and its pawn lock ends.
  cli(['lock', String(running), '--ttl-min', '780', '--note', 'pawn, session fake-cloud']);
  await waitFor(b, `${D}.locks.some((l) => l.key === '${running}')`, 'pawn lock shown', 15000);
  await b.eval(`document.querySelector('tbody tr[data-id="${running}"] [data-act="back-to-proposed"]').click()`);
  await waitFor(b, `document.querySelector('tbody tr[data-id="${running}"] [data-act="ready"]')`, 'back to proposed', 15000);
  assert.deepEqual(await rowActs(running), ['ready:false:Ready:✅', 'ignored:false:Reject:🚫'], 'pawn that will open no PR: ✅ and 🚫');
  assert.equal(JSON.parse(cli(['show', String(running), '--json'])).state, 'proposed');
  assert.ok(!JSON.parse(cli(['locks', '--json'])).some((l) => l.key === String(running)), 'pawn lock removed by ↩');

  // 👊 queues a pass for the next tick, without opening the dialog and without a session. 👅 is
  // refused here (the repo has no review profile). Spec `board-page`, "Task in review".
  const n0 = calls().length;
  await b.eval(`document.querySelector('tbody tr[data-id="${withPr}"] [data-act="unblock"]').click()`);
  await waitFor(b, `document.querySelector('tbody tr[data-id="${withPr}"] [data-act="unblock"][data-queued]')`, '👊 queued', 15000);
  assert.equal(await b.eval(`!!document.querySelector('.overlay')`), false, '👊 does not open the dialog');
  assert.match(await b.eval(`document.querySelector('[data-flash]').textContent`), /^Queued/);
  await waitFor(b, `(${D}.events['${withPr}'] || []).some((e) => e.kind === 'unblock')`, 'unblock trace on the task', 15000);
  await b.eval(`document.querySelector('tbody tr[data-id="${withPr}"] [data-act="review"]').click()`);
  await new Promise((r) => setTimeout(r, 500));
  assert.ok(!calls().some((x) => /^review-|^reviewer|^unblocker-watch/.test(x.agent)), 'no session at the click');
  assert.equal(await b.eval(`!!document.querySelector('.overlay')`), false, '👅 does not open the dialog');

  // No investigation from the page: the route is gone and launches nothing.
  const gone = await b.eval(`fetch('api/tasks/${inquiry}/investigate', { method: 'POST', headers: { 'Content-Type': 'application/json',
    'X-Board-Token': document.querySelector('meta[name="board-token"]').content }, body: '{}' }).then((r) => r.status)`);
  assert.equal(gone, 404, 'no investigate route');
  assert.equal(await b.eval(`document.querySelectorAll('[data-act="investigate"]').length`), 0, 'no 🫆 button');
  await new Promise((r) => setTimeout(r, 500));
  assert.equal(calls().length, n0, 'no session at the clicks');
  await b.screenshot(path.join(OUT, 'row-actions.png'));

  // Closed: a merged task has no button.
  cli(['update', String(running), '--state', 'merged']);
  await tabTo(b, 'closed');
  await waitFor(b, `document.querySelector('tbody tr[data-id="${running}"]')`, 'merged task in "Closed"', 15000);
  assert.deepEqual(await rowActs(running), [], 'no button on a merged task');
  await tabTo(b, 'active');
  for (const x of [proposed, inquiry, withPr]) cli(['update', String(x), '--state', 'merged']);
  const c = calls();
  const local = c.find((x) => x.agent === `pawn-${id}` && x.argv.includes('-p'));
  assert.ok(local.argv.some((a) => a.startsWith('Bash(') && a.includes('--root')), 'board access given to the agent');
  assert.equal(c.filter((x) => x.agent.startsWith('session')).length, 0, 'no "interact" session');
  assert.equal(await b.eval(`window.__pwned === undefined`), true);
}

// An outage reported by the CLI shows up as a banner without a click; "Fixed" clears it.
async function outageChecks(b, url) {
  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt`, 'page loaded');
  assert.equal(await b.eval(`!!document.querySelector('.outages:not([style*="none"]) .outage')`), false, 'no banner without an outage');
  cli(['outage', 'report', 'mcp:sentry', '--problem', '401 <img src=x onerror="window.__pwned=10">',
    '--action', '`/mcp` then Sentry <script>window.__pwned=11</script>']);
  await waitFor(b, `document.querySelector('.outage[data-outage="mcp:sentry"]')`, 'outage banner', 15000);
  const o = await b.eval(`(() => {
    const el = document.querySelector('.outage[data-outage="mcp:sentry"]');
    const r = el.getBoundingClientRect();
    return { text: el.textContent.replace(/\\s+/g, ' '), active: el.querySelectorAll('img, script').length,
      code: el.querySelectorAll('code').length, top: r.top, title: document.title };
  })()`);
  assert.ok(o.text.includes('mcp:sentry outage') && o.text.includes('<img src=x'), o.text);
  assert.ok(o.text.includes('<script>window.__pwned=11</script>') && /Reported .* by firefox-check/.test(o.text), o.text);
  assert.equal(o.active, 0, 'outage text shown as text');
  assert.equal(o.code, 1, 'mini-markdown in the action');
  assert.equal(o.top, 0, 'banner at the very top');
  assert.equal(o.title, '⚠ Crew Signal Board');
  await b.eval(`window.scrollTo(0, 2000)`);
  assert.equal(await b.eval(`document.querySelector('.outage').getBoundingClientRect().top`), 0, 'banner stuck at the top on scroll');
  await b.eval(`window.scrollTo(0, 0)`);
  assert.equal(await b.eval(`[...document.querySelectorAll('.outage[data-outage="mcp:sentry"] > button')].map((x) => x.dataset.act).join()`),
    'resolve-outage', 'one button, no "Explain"');
  assert.equal(await b.eval(`window.__pwned === undefined`), true);
  await b.screenshot(path.join(OUT, 'outage.png'));
  await b.eval(`document.querySelector('[data-act="resolve-outage"]').click()`);
  await waitFor(b, `!document.querySelector('.outage[data-outage="mcp:sentry"]') && document.title === 'Crew Signal Board'`, 'outage cleared');
  assert.match(cli(['outage', 'list', '--all']), /mcp:sentry\t20/);
  assert.equal(await b.eval(`window.__pwned === undefined`), true);
  cli(['outage', 'report', 'gh', '--problem', 'token expired', '--action', '`gh auth login`']);
  // The outage of `login` carries the login command of the harness, shown with a Copy button.
  cli(['outage', 'report', 'login', '--problem', 'The login check of the harness failed: exit code 1: Not logged in',
    '--action', 'Run the login command in a terminal.']);
  const login = `document.querySelector('.outage[data-outage="login"] [data-outage-login]')`;
  await waitFor(b, `${login} && ${login}.offsetParent !== null`, 'login command in the banner', 15000);
  assert.equal(await b.eval(`${login}.querySelector('input').value`), `${fake} auth login`, 'login command with the bin');
  assert.equal(await b.eval(`!!document.querySelector('.outage[data-outage="gh"] [data-outage-login]').offsetParent`), false,
    'no login row on another outage');
  await b.eval(FAKE_CLIPBOARD(false));
  await b.eval(`${login}.querySelector('button').click()`);
  await waitFor(b, `window.__copied.length === 1 && ${login}.querySelector('button').textContent === 'Copied'`, 'login command copied');
  assert.equal(await b.eval(`window.__copied[0]`), `${fake} auth login`);
  cli(['outage', 'resolve', 'login']);
  await waitFor(b, `!document.querySelector('.outage[data-outage="login"]')`, 'login outage lifted');
}

// The favicon as drawn: its kind, its number, the shape and the color of its background.
const ICON = `(() => { const href = document.querySelector('link[rel="icon"]').getAttribute('href');
  if (!href.startsWith('data:image/svg+xml')) return { kind: null };
  const svg = new DOMParser().parseFromString(decodeURIComponent(href.slice(href.indexOf(',') + 1)), 'image/svg+xml').documentElement;
  const text = svg.querySelector('text'), back = svg.querySelector('circle, rect');
  return { kind: svg.dataset.icon, text: text ? text.textContent : '', shape: back.tagName, fill: back.getAttribute('fill') }; })()`;
const iconIs = (b, kind, text, label) =>
  waitFor(b, `(() => { const i = ${ICON}; return i.kind === '${kind}' && i.text === '${text}'; })()`, label, 15000);

async function faviconChecks(b, url) {
  const ask = (n) => cli(['ask', '--ref', 'https://example.com/pull/5', '--question', `Favicon question ${n}?`]).trim();
  await b.navigate(url);
  // spec: board-page / Logo in the favicon / Nothing waits
  await iconIs(b, 'calm', '', 'level horizon');
  assert.equal(await b.eval(`(async () => { const i = new Image(); i.src = document.querySelector('link[rel="icon"]').href;
    await i.decode(); return i.naturalWidth > 0; })()`), true, 'the browser draws the icon');

  // spec: board-page / Number in the favicon / To-dos only
  const todo = cli(['todo', 'add', '--no-task', '--kind', 'do', '--title', 'Favicon to-do', '--body', 'git status']).trim();
  await iconIs(b, 'todos', '1', 'number of to-dos');
  assert.deepEqual(await b.eval(ICON), { kind: 'todos', text: '1', shape: 'rect', fill: '#2f63d8' });

  // spec: board-page / Number in the favicon / Questions and to-dos
  const asked = [ask(1), ask(2)];
  await iconIs(b, 'questions', '2', 'questions before to-dos');
  assert.deepEqual(await b.eval(ICON), { kind: 'questions', text: '2', shape: 'circle', fill: '#c93232' });

  // spec: board-page / Number in the favicon / More than nine
  for (let n = 3; n <= 10; n += 1) asked.push(ask(n));
  await iconIs(b, 'questions', '9+', 'more than nine questions');

  while (asked.length > 1) cli(['unask', asked.pop()]);
  await iconIs(b, 'questions', '1', 'one question left');
  // spec: board-page / Logo in the favicon / Server unreachable
  await b.eval(`(() => { window.__fetch = window.fetch; window.fetch = () => Promise.reject(new TypeError('down')); })()`);
  await iconIs(b, 'offline', '', 'tilted horizon');
  // spec: board-page / Logo in the favicon / Server back
  await b.eval(`(() => { window.fetch = window.__fetch; })()`);
  await iconIs(b, 'questions', '1', 'number back with the server');

  cli(['unask', asked.pop()]);
  cli(['todo', 'drop', todo]);
  await iconIs(b, 'calm', '', 'level horizon again');
}

// The tab is hidden by a fake `document.hidden`; the minute passes by a shift of `Date.now`.
async function hiddenTabChecks(b, url) {
  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt`, 'page loaded');
  await b.eval(`(() => {
    const real = window.fetch, now = Date.now;
    window.__shift = 0; window.__hidden = true; window.__urls = [];
    Date.now = () => now.call(Date) + window.__shift;
    window.fetch = function (u) { window.__urls.push(String(u && u.url || u)); return real.apply(window, arguments); };
    Object.defineProperty(document, 'hidden', { configurable: true, get: () => window.__hidden });
  })()`);
  await b.eval(`${D}.load()`);
  await waitFor(b, `window.__urls.length > 0`, 'poll that starts the minute');
  await new Promise((r) => setTimeout(r, 500));
  await b.eval(`window.__urls = []`);
  const q = cli(['ask', '--ref', 'https://example.com/pull/5', '--question', 'Asked while hidden?']).trim();
  await new Promise((r) => setTimeout(r, 7000));
  assert.deepEqual(await b.eval(`window.__urls`), [], 'no request before the minute');

  // spec: on-demand-server / Polling of a hidden tab / Minute in a hidden tab
  // spec: on-demand-server / Stop on inactivity / Hidden tab
  // spec: on-demand-server / Polling of a hidden tab / Question while the tab is hidden
  await b.eval(`window.__shift = 61000`);
  await iconIs(b, 'questions', '1', 'question counted while hidden');
  await new Promise((r) => setTimeout(r, 7000));
  const urls = await b.eval(`window.__urls`);
  assert.ok(urls.length === 1 && urls[0].includes('api/board'), 'one poll, nothing else: ' + JSON.stringify(urls));

  // spec: on-demand-server / Polling of a hidden tab / Return to the tab
  await b.eval(`(() => { window.__urls = []; window.__hidden = false; document.dispatchEvent(new Event('visibilitychange')); })()`);
  assert.ok((await b.eval(`window.__urls`)).some((u) => u.includes('api/board')), 'poll at the return');
  cli(['unask', q]);
  await b.navigate(url);
  await iconIs(b, 'calm', '', 'nothing left');
}

// The questions of the agents: "Decisions to make" column, answer by option or free text, withdrawal in the dialog.
const ZONES = `(() => { const on = (sel) => { const el = document.querySelector(sel); return el && el.offsetParent !== null ? el : null; };
  const none = on('[data-needs-none]'); const count = ['questions', 'todos'].map((k) => on('header [data-count-' + k + ']')).filter(Boolean).map((x) => x.textContent).join(' | ');
  return { none: none && none.textContent, decisions: !!on('.zone .decisions'), todos: !!on('[data-todos]'), count: count }; })()`;
async function questionChecks(b, url) {
  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt`, 'page loaded');
  assert.deepEqual(await b.eval(ZONES), { none: 'Nothing needs you', decisions: false, todos: false, count: '' },
    'one line in place of the two zones');
  const q1 = cliAs('unblocker', ['ask', '1', '--question', 'Review question: <img src=x onerror="window.__pwned=12"> nil → 500, what to do?',
    '--option', '🐛 Bug to fix', '--option', '🤷 Accept the risk', '--option', '🙅 Refuse', '--recommended', '1']).trim();
  const q2 = cliAs('sentinel', ['ask', '--ref', 'https://example.com/pull/5', '--question', 'No task?']).trim();
  const q3 = cliAs('captain', ['ask', '1', '--question', 'To withdraw?', '--option', 'a']).trim();
  await waitFor(b, `document.querySelectorAll('.decisions .q').length === 3`, 'questions shown', 15000);
  const q = await b.eval(`(() => {
    const el = document.querySelector('.decisions .q[data-question="${q1}"]');
    const line = el.querySelector('.q-line').getBoundingClientRect();
    const acts = el.querySelector('.q-acts').getBoundingClientRect();
    return { text: el.querySelector('.q-text').textContent, ico: el.querySelector('.q-ico').textContent,
      active: el.querySelectorAll('img, script').length, two: acts.top >= line.bottom,
      buttons: [...el.querySelectorAll('.q-acts button')].map((x) => ({ t: x.textContent, rec: x.classList.contains('rec'), c: getComputedStyle(x).borderColor })),
      calm: !!document.querySelector('.zone.calm'), title: document.title };
  })()`);
  assert.ok(q.text.includes('<img src=x onerror=') && q.active === 0, 'question shown as text');
  assert.equal(q.ico, '🧹');
  assert.deepEqual(await b.eval(`(() => { const el = document.querySelector('.decisions .q[data-question="${q3}"]');
    return [el.querySelector('.q-ico').textContent, el.querySelector('.q-ico').title, el.querySelector('.q-text').title.split('\\n')[0].replace(/ on .*/, '')]; })()`),
    ['👑', 'captain', 'Asked by 👑 captain'], 'captain name in a question');
  assert.ok(q.two, 'question and buttons on two lines');
  assert.deepEqual(q.buttons.map((x) => x.t), ['🐛 Bug to fix (recommended)', '🤷 Accept the risk', '🙅 Refuse', '…']);
  assert.deepEqual(q.buttons.map((x) => x.rec), [true, false, false, false]);
  assert.equal(new Set(q.buttons.slice(0, 3).map((x) => x.c)).size, 3, 'one color per option');
  assert.deepEqual(await b.eval(ZONES), { none: null, decisions: true, todos: false, count: '❓ 3 questions' });
  assert.ok(!q.calm && q.title === '⚠ (3) Crew Signal Board', JSON.stringify(q));
  assert.equal(await b.eval(`(() => { const a = document.querySelector('.q[data-question="${q2}"] a.q-text');
    return a && a.getAttribute('href') === 'https://example.com/pull/5' && a.target === '_blank'; })()`), true, 'question without a task: link to the PR');
  assert.equal(await b.eval(`document.querySelectorAll('.q[data-question="${q2}"] .q-acts button').length`), 1, '0 options: only …');
  await b.screenshot(path.join(OUT, 'questions.png'));

  await b.eval(`document.querySelector('.decisions .q[data-question="${q1}"] [data-option="2"]').click()`);
  await waitFor(b, `!document.querySelector('.decisions .q[data-question="${q1}"]')`, 'answered question removed from the column');
  await b.eval(`document.querySelector('.decisions .q[data-question="${q2}"] [data-act="question-free"]').click()`);
  await waitFor(b, `document.querySelector('.q-pop textarea')`, 'free answer pop-over');
  await b.eval(`(() => { const t = document.querySelector('.q-pop textarea'); t.value = 'Free <b>answer</b>\\non two lines';
    t.dispatchEvent(new Event('input')); })()`);
  await b.eval(`document.querySelector('[data-act="question-send"]').click()`);
  await waitFor(b, `!document.querySelector('.decisions .q[data-question="${q2}"]')`, 'free answer sent');
  const answered = JSON.parse(cli(['questions', '--json']));
  assert.equal(answered.find((x) => String(x.id) === q1).answer, '🤷 Accept the risk');
  assert.equal(answered.find((x) => String(x.id) === q2).answer, 'Free <b>answer</b>\non two lines');

  await b.eval(`document.querySelector('.decisions .q[data-question="${q3}"] [data-act="question-open"]').click()`);
  await waitFor(b, `location.hash === '#task=1' && document.querySelector('.modal .q[data-question="${q3}"]')`, 'dialog of the task of the question');
  const hist = HISTORY;
  assert.ok((await historyText(b)).includes('Answer: 🤷 Accept the risk'), 'the answer is in the history');
  assert.equal(await b.eval(`document.querySelectorAll('.decisions [data-act="question-withdraw"]').length`), 0, '✕ in the dialog only');
  await b.screenshot(path.join(OUT, 'question-modal.png'));
  await b.eval(`document.querySelector('.modal [data-act="question-withdraw"]').click()`);
  await waitFor(b, `!document.querySelector('.q[data-question="${q3}"]') && (${hist}).includes('withdrawn without an answer: To withdraw?')`, 'question withdrawn');
  await waitFor(b, `!!document.querySelector('.zone.calm') && document.title === '⚠ Crew Signal Board'`, 'nothing left to decide');
  assert.equal((await b.eval(ZONES)).none, 'Nothing needs you');
  assert.equal(await b.eval(`window.__pwned === undefined`), true);
  await b.eval(`document.querySelector('.modal .close').click()`);
  await waitFor(b, `!document.querySelector('.modal')`, 'dialog closed');

  // A question of 480 characters with an option of 110: the card wraps the full text.
  const long = 'Q ' + 'word '.repeat(95) + 'end';
  assert.equal(long.length, 480);
  const q4 = cliAs('sentinel', ['ask', '1', '--question', long, '--option', 'o'.repeat(110)]).trim();
  const card = `document.querySelector('.decisions .q[data-question="${q4}"] .q-text')`;
  await waitFor(b, card, 'long question shown', 15000);
  const w = await b.eval(`(() => { const el = ${card}; const r = el.getBoundingClientRect();
    return { text: el.textContent,
      full: el.scrollHeight <= el.clientHeight + 1 && el.scrollWidth <= el.clientWidth + 1, h: r.height }; })()`);
  assert.ok(w.text === long && w.full && w.h > 40, 'long question fully visible on several lines: ' + JSON.stringify(w));
  assert.equal(await b.eval(`document.querySelectorAll('.decisions .q[data-question="${q4}"] [data-act="question-details"]').length`), 0,
    'no detail: no "Details" control');
  cli(['unask', q4]);
  await waitFor(b, `!${card}`, 'long question withdrawn', 15000);
  await questionDetailChecks(b);
}

// A question with a detail: the card keeps its line and its options and gains "Details", which
// opens a dialog with the detail as data, the options and the free answer.
async function questionDetailChecks(b) {
  const short = 'S ' + 'word '.repeat(59) + 'end';
  assert.equal(short.length, 300);
  const q5 = cliAs('sentinel', ['ask', '1', '--question', short, '--option', 'Go']).trim();
  const detail = ['## Context', '<img src=x onerror="window.__pwned=31">', '<script>window.__pwned=32</script>',
    '<div x-data="{a: window.__pwned = 33}" @click="window.__pwned = 34">alpine</div>', '[trap](javascript:window.__pwned=35)',
    '**Two** callers break.'].join('\n');
  const q6 = cliAs('reviewer', ['ask', '1', '--question', 'Merge the fix?', '--detail', detail,
    '--option', 'Merge', '--option', 'Fix the callers first', '--recommended', '2']).trim();
  const q7 = cliAs('unblocker', ['ask', '--ref', 'https://example.com/pull/6', '--question', 'Rebase now?', '--detail', 'Line 1\nLine 2']).trim();
  const cardOf = (q) => `document.querySelector('.decisions .q[data-question="${q}"]')`;
  await waitFor(b, `${cardOf(q5)} && ${cardOf(q6)} && ${cardOf(q7)}`, 'questions with and without a detail', 15000);
  const c5 = await b.eval(`(() => { const el = ${cardOf(q5)};
    return { text: el.querySelector('.q-text').textContent, acts: [...el.querySelectorAll('.q-acts button')].map((x) => x.textContent) }; })()`);
  assert.deepEqual(c5, { text: short, acts: ['Go', '…'] }, 'short question: the card of before, no "Details"');
  const c6 = await b.eval(`(() => { const el = ${cardOf(q6)};
    return { text: el.querySelector('.q-text').textContent, acts: [...el.querySelectorAll('.q-acts button')].map((x) => x.textContent) }; })()`);
  assert.deepEqual(c6, { text: 'Merge the fix?', acts: ['Merge', 'Fix the callers first (recommended)', '…', 'Details'] },
    'question with a detail: line, options, free answer and "Details"');
  assert.equal(await b.eval(`!document.querySelector('[data-question-modal]')`), true, 'no dialog before the click');

  await b.eval(`${cardOf(q6)}.querySelector('[data-act="question-details"]').click()`);
  const modal = `document.querySelector('[data-question-modal="${q6}"]')`;
  await waitFor(b, `${modal} && ${modal}.querySelector('[data-question-detail]')`, 'dialog of the question');
  const m = await b.eval(`(() => { const el = ${modal}; const d = el.querySelector('[data-question-detail]');
    return { line: el.querySelector('[data-question-line]').textContent, detail: d.textContent,
      active: el.querySelectorAll('img, script, iframe').length + d.querySelectorAll('img, script, iframe, [onerror], [x-data], [\\\\@click], a[href^="javascript"]').length,
      bold: [...d.querySelectorAll('strong')].map((x) => x.textContent),
      options: [...el.querySelectorAll('[data-option]')].map((x) => x.textContent),
      rec: el.querySelector('[data-option="2"]').classList.contains('rec'),
      free: !!el.querySelector('textarea') && el.querySelector('textarea').offsetParent !== null,
      task: el.querySelector('[data-act="question-task"]').textContent,
      pwned: window.__pwned === undefined }; })()`);
  assert.equal(m.line, 'Merge the fix?');
  assert.ok(m.detail.includes('<img src=x onerror="window.__pwned=31">') && m.detail.includes('<script>window.__pwned=32</script>'),
    'hostile detail shown as text: ' + m.detail);
  assert.equal(m.active, 0, 'the detail builds no active element');
  assert.deepEqual(m.bold, ['Two'], 'the detail goes through fmt()');
  assert.deepEqual(m.options, ['Merge', 'Fix the callers first (recommended)']);
  assert.ok(m.rec && m.free && m.pwned, JSON.stringify(m));
  assert.ok(m.task.length > 0, 'link to the task of the question');
  await b.screenshot(path.join(OUT, 'question-detail.png'));
  await b.eval(`document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
  await waitFor(b, `!document.querySelector('[data-question-modal]')`, 'dialog closed by Escape');
  assert.ok(await b.eval(`!!${cardOf(q6)}`), 'Escape answers nothing');
  await b.eval(`${cardOf(q6)}.querySelector('[data-act="question-details"]').click()`);
  await waitFor(b, modal, 'dialog opened again');
  await b.eval(`${modal}.querySelector('[data-option="2"]').click()`);
  await waitFor(b, `!document.querySelector('[data-question-modal]') && !${cardOf(q6)}`, 'answer by option closes the dialog');

  await b.eval(`${cardOf(q7)}.querySelector('[data-act="question-details"]').click()`);
  const modal7 = `document.querySelector('[data-question-modal="${q7}"]')`;
  await waitFor(b, modal7, 'dialog of a question without a task');
  const m7 = await b.eval(`(() => { const el = ${modal7}; const a = el.querySelector('[data-question-ref]');
    return { href: a.getAttribute('href'), target: a.target, rel: a.rel, detail: el.querySelector('[data-question-detail]').textContent,
      send: el.querySelector('[data-act="question-send"]').disabled, options: el.querySelectorAll('[data-option]').length }; })()`);
  assert.deepEqual([m7.href, m7.target, m7.rel], ['https://example.com/pull/6', '_blank', 'noopener noreferrer']);
  assert.ok(m7.detail.includes('Line 1') && m7.detail.includes('Line 2') && m7.send && m7.options === 0, JSON.stringify(m7));
  await b.eval(`(() => { const t = ${modal7}.querySelector('textarea'); t.value = 'Wait for <b>the CI</b>';
    t.dispatchEvent(new Event('input')); })()`);
  await waitFor(b, `!${modal7}.querySelector('[data-act="question-send"]').disabled`, 'free answer ready');
  await b.eval(`${modal7}.querySelector('[data-act="question-send"]').click()`);
  await waitFor(b, `!document.querySelector('[data-question-modal]') && !${cardOf(q7)}`, 'free answer closes the dialog');
  const done = JSON.parse(cli(['questions', '--json']));
  const of = (q) => done.find((x) => String(x.id) === q);
  assert.deepEqual([of(q6).state, of(q6).answer, of(q6).answer_option], ['answered', 'Fix the callers first', 2]);
  assert.deepEqual([of(q7).state, of(q7).answer], ['answered', 'Wait for <b>the CI</b>']);
  assert.equal(await b.eval(`window.__pwned === undefined`), true, 'the hostile detail ran nothing');
  cli(['unask', q5]);
  await waitFor(b, `!${cardOf(q5)}`, 'short question withdrawn', 15000);
}

const PNG_B64 = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==';

// Pastes (`paste`) or drops (`drop`) a file into the textarea `sel`, at the cursor `at`. Firefox
// empties the clipboardData of a constructed ClipboardEvent: the paste goes through an Event that carries
// the DataTransfer.
function pasteExpr(sel, b64, type, at, how = 'paste') {
  return `(() => {
    const bytes = Uint8Array.from(atob('${b64}'), (c) => c.charCodeAt(0));
    const dt = new DataTransfer();
    dt.items.add(new File([bytes], 'capture', { type: '${type}' }));
    const ta = document.querySelector('${sel}');
    ta.focus();
    ta.setSelectionRange(${at}, ${at});
    let ev;
    if ('${how}' === 'drop') {
      ev = new DragEvent('drop', { dataTransfer: dt, bubbles: true, cancelable: true });
    } else {
      ev = new Event('paste', { bubbles: true, cancelable: true });
      Object.defineProperty(ev, 'clipboardData', { value: dt });
    }
    ta.dispatchEvent(ev);
  })()`;
}

// Textareas: pasted image sent and inserted at the cursor, thumbnail served as image/png,
// Ctrl+Enter and Cmd+Enter send the form of the textarea.
async function textareaChecks(b, url) {
  const id = cli(['add', '--fingerprint', 'test:img', '--title', 'chore: images', '--agent', 'reviewer', '--complexity', 'easy']).trim();
  await b.navigate(url + '#task=' + id);
  const note = '.modal section.actions textarea';
  await waitFor(b, `document.querySelector('${note}')`, 'dialog with a note');
  await b.eval(`(() => { const ta = document.querySelector('${note}'); ta.value = 'Start  after'; ta.dispatchEvent(new Event('input')); })()`);
  await b.eval(pasteExpr(note, PNG_B64, 'image/png', 6));
  await waitFor(b, `/^Start !\\[image\\]\\(uploads\\/[0-9a-f]{32}\\.png\\) after$/.test(document.querySelector('${note}').value)`, 'reference inserted at the cursor');
  await b.eval(pasteExpr(note, PNG_B64, 'image/png', 0, 'drop'));
  await waitFor(b, `/^!\\[image\\]\\(uploads\\/[0-9a-f]{32}\\.png\\)Start !\\[image\\]/.test(document.querySelector('${note}').value)`, 'image dropped');
  await b.eval(`document.querySelector('${note}').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', ctrlKey: true, bubbles: true, cancelable: true }))`);
  const img = `[...document.querySelectorAll('.modal .events .md a.thumb img')].find((i) => i.complete && i.naturalWidth === 1)`;
  await waitFor(b, `(${UNFOLD}, ${img})`, 'thumbnail in the history', 15000);
  assert.equal(await b.eval(`${img}.closest('a').target`), '_blank', 'clickable thumbnail');
  assert.equal(await b.eval(`document.querySelector('${note}').value`), '', 'note sent by Ctrl+Enter');
  const head = await b.eval(`fetch(${img}.getAttribute('src')).then((r) => r.headers.get('content-type') + '|' + r.headers.get('x-content-type-options'))`);
  assert.equal(head, 'image/png|nosniff');
  await b.eval(pasteExpr(note, btoa('<svg onload="window.__pwned=40">'), 'image/png', 0));
  await waitFor(b, `getComputedStyle(document.querySelector('[data-upload-status]')).display !== 'none' && document.querySelector('[data-upload-status]').textContent.includes('Image not sent')`, 'image refused', 15000);
  assert.equal(await b.eval(`document.querySelector('${note}').value`), '', 'nothing inserted');
  await b.eval(`document.querySelector('[data-upload-status]').click()`);
  await b.eval(`document.querySelector('.modal .close').click()`);

  await b.navigate(url + '#task=' + id);
  await waitFor(b, `document.querySelector('${note}')`, 'dialog opened again');
  await b.eval(`(() => { const ta = document.querySelector('${note}'); ta.value = 'Look at the screenshot'; ta.dispatchEvent(new Event('input')); })()`);
  await b.eval(`document.querySelector('${note}').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', metaKey: true, bubbles: true, cancelable: true }))`);
  await waitFor(b, `(${D}.events['${id}'] || []).some((e) => e.kind === 'note' && e.body === 'Look at the screenshot')`, 'note sent by Cmd+Enter', 15000);
  await b.eval(`document.querySelector('.modal .close').click()`);
  assert.equal(await b.eval(`window.__pwned === undefined`), true);
}

// Replaces the Notification API of the page with a recorder, permission granted.
const FAKE_NOTIFICATION = `(() => {
  window.__notes = [];
  window.Notification = function (title, opts) {
    this.title = title; this.body = opts.body; this.tag = opts.tag; this.close = () => {};
    window.__notes.push(this);
  };
  window.Notification.permission = 'default';
  window.Notification.requestPermission = () => { window.Notification.permission = 'granted'; return Promise.resolve('granted'); };
})()`;

// Notifications: quiet button, one notification per new question or outage, click that
// opens the task, nothing repeated after a reload.
async function notificationChecks(b, url) {
  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt`, 'page loaded');
  await b.eval(FAKE_NOTIFICATION);
  await b.eval(`${D}.notifyState = 'default'`);
  const bell = `document.querySelector('[data-act="notify"]')`;
  await waitFor(b, `${bell} && ${bell}.offsetParent !== null`, '🔔 button');
  await b.eval(`${bell}.click()`);
  await waitFor(b, `${bell}.offsetParent === null && window.Notification.permission === 'granted'`, 'permission granted');
  assert.equal(await b.eval(`window.__notes.length`), 0, 'nothing notified for what already exists');
  const id = cli(['find', 'test:img']).split('\t')[0];
  const q = cliAs('unblocker', ['ask', id, '--question', 'New <b>decision</b>?', '--option', 'Yes']).trim();
  cliAs('sentinel', ['outage', 'report', 'mcp:notif', '--problem', 'token <i>expired</i>', '--action', 'redo']);
  const td = cliAs('captain', ['todo', 'add', id, '--kind', 'send', '--title', 'Send <i>it</i>', '--body', 'Hello']).trim();
  await waitFor(b, `window.__notes.length === 3`, 'three notifications', 15000);
  const notes = await b.eval(`window.__notes.map((n) => ({ title: n.title, body: n.body, tag: n.tag }))`);
  const nt = notes.find((n) => n.tag === `csb-t${td}`);
  assert.ok(nt && nt.body === 'Send <i>it</i>' && nt.title === '📨 To do · captain', JSON.stringify(notes));
  const nq = notes.find((n) => n.tag === `csb-q${q}`);
  assert.ok(nq && nq.body === 'New <b>decision</b>?' && nq.title.includes('Decision to make'), JSON.stringify(notes));
  assert.ok(notes.some((n) => n.title === '⚠ Outage: mcp:notif' && n.body === 'token <i>expired</i>'), JSON.stringify(notes));
  await b.eval(`window.__notes.find((n) => n.tag === 'csb-q${q}').onclick()`);
  await waitFor(b, `location.hash === '#task=${id}' && document.querySelector('.modal')`, 'click: task opened');
  await b.eval(`window.__notes.find((n) => n.tag === 'csb-t${td}').onclick()`);
  await waitFor(b, `!!document.querySelector('[data-todo-modal="${td}"]')`, 'click: to-do opened');
  await b.eval(`document.querySelector('[data-todo-modal] .close').click()`);
  await b.eval(`${D}.load(true)`);
  await new Promise((r) => setTimeout(r, 500));
  assert.equal(await b.eval(`window.__notes.length`), 3, 'no repeat on refresh');
  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt`, 'page reloaded');
  await b.eval(FAKE_NOTIFICATION);
  await b.eval(`window.Notification.permission = 'granted'`);
  await b.eval(`${D}.load(true)`);
  await new Promise((r) => setTimeout(r, 500));
  assert.equal(await b.eval(`window.__notes.length`), 0, 'no repeat on reload');
  cli(['unask', q]);
  cliAs('cli', ['todo', 'drop', td]);
  cli(['outage', 'resolve', 'mcp:notif']);
  await waitFor(b, `!document.querySelector('[data-outage="mcp:notif"]')`, 'outage cleared', 15000);
}

// Records the texts that the page copies; `refuse` makes the clipboard refuse them.
const FAKE_CLIPBOARD = (refuse) => `(() => {
  window.__copied = window.__copied || [];
  Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: (t) =>
    ${refuse ? "Promise.reject(new Error('denied'))" : '(window.__copied.push(t), Promise.resolve())'} } });
})()`;

// To-dos of the operator: one line per to-do under "Decisions to make", the dialog with its Copy
// buttons, the result box, Done and Drop, the counts, and the question that names a to-do.
async function todoChecks(b, url) {
  const id = cli(['add', '--fingerprint', 'test:todo', '--title', 'chore: to-dos', '--agent', 'reviewer', '--complexity', 'easy']).trim();
  const long = 'Hello team,\n' + 'long message '.repeat(230) + '\n<script>window.__pwned = 50</script> <b>bold</b>';
  const send = cliAs('captain', ['todo', 'add', id, '--kind', 'send', '--title', 'Review request <b>PR 17</b>', '--to', '#reviews',
    '--body', '@-'], long).trim();
  const steps = ['Run these two commands:', '', '```', 'make bench <script>window.__pwned = 51</script>', '```', '', 'Then:', '',
    '```sh', 'make report', '```', '<img src=x onerror="window.__pwned = 52">'].join('\n');
  const run = cliAs('captain', ['todo', 'add', id, '--kind', 'do', '--title', 'Run the evaluation', '--body', '@-', '--result'], steps).trim();
  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt && document.querySelectorAll('[data-todos] [data-todo]').length === 2`, 'to-dos shown', 15000);
  const line = await b.eval(`(() => { const el = document.querySelector('[data-todo="${send}"]');
    const zone = document.querySelector('[data-todos]'), dec = document.querySelector('.decisions');
    return { text: el.textContent, h: el.getBoundingClientRect().height, title: el.querySelector('.todo-title').textContent,
      done: !!el.querySelector('[data-act="todo-done"]'), runDone: !!document.querySelector('[data-todo="${run}"] [data-act="todo-done"]'),
      under: zone.getBoundingClientRect().top >= dec.getBoundingClientRect().bottom,
      count: document.querySelector('tbody tr[data-id="${id}"] [data-todo-count]').textContent }; })()`);
  assert.ok(!line.text.includes('long message') && line.h < 60, 'one line without the body: ' + JSON.stringify(line));
  assert.equal(line.title, 'Review request <b>PR 17</b>');
  assert.ok(line.done && !line.runDone, '✓ Done on the line only without an expected result');
  assert.ok(line.under, '"To do" under "Decisions to make"');
  assert.equal(line.count, '📨 2', 'count on the row of the task');
  await b.screenshot(path.join(OUT, 'todos.png'));

  await b.eval(`document.querySelector('[data-todo="${send}"] [data-act="todo-task"]').click()`);
  await waitFor(b, `location.hash === '#task=${id}' && document.querySelector('.modal')`, 'task title: task opened');
  await b.eval(`document.querySelector('.modal .close').click()`);

  // Text of the line: the dialog of the to-do, not the task.
  await b.eval(`document.querySelector('[data-todos] [data-todo="${send}"] [data-act="todo-title"]').click()`);
  await waitFor(b, `document.querySelector('[data-todo-modal="${send}"]') && ${D}.openId === null`, 'text of a to-do: its dialog');
  await b.eval(`${D}.todoId = null`);
  await waitFor(b, `!document.querySelector('[data-todo-modal]')`, 'dialog closed');

  // Text to send: the stored body as text, in a scrolled box, one Copy button that copies it as is.
  await b.eval(FAKE_CLIPBOARD(false));
  await b.eval(`document.querySelector('[data-todo="${send}"] [data-act="todo-open"]').click()`);
  const modal = `document.querySelector('[data-todo-modal="${send}"]')`;
  await waitFor(b, modal, 'dialog of the to-do');
  const m = await b.eval(`(() => { const box = ${modal}.querySelector('[data-todo-body]');
    return { text: box.querySelector('.todo-text').textContent, active: ${modal}.querySelectorAll('script, img, b').length,
      scrolled: box.scrollHeight > box.clientHeight, target: ${modal}.querySelector('[data-todo-target]').textContent,
      copy: [...${modal}.querySelectorAll('[data-act="todo-copy"]')].map((x) => x.textContent) }; })()`);
  assert.ok(m.text === long && m.active === 0, 'body shown as text: ' + JSON.stringify(m).slice(0, 200));
  assert.ok(m.scrolled && m.target === '#reviews', JSON.stringify({ ...m, text: '' }));
  assert.deepEqual(m.copy, ['Copy the message']);
  await b.eval(`${modal}.querySelector('[data-act="todo-copy"]').click()`);
  await waitFor(b, `window.__copied.length === 1 && ${modal}.querySelector('[data-act="todo-copy"]').textContent === 'Copied'`, 'message copied');
  assert.equal(await b.eval(`window.__copied[0]`), long, 'stored body copied as is');
  await b.eval(FAKE_CLIPBOARD(true));
  await b.eval(`${modal}.querySelector('[data-act="todo-copy"]').click()`);
  const copyError = `${modal}.querySelector('[data-copy-error]')`;
  await waitFor(b, `${copyError}.textContent === 'Copy failed: select the text' && ${copyError}.offsetParent !== null`, 'copy refused');
  assert.ok((await b.eval(`String(window.getSelection())`)).startsWith('Hello team'), 'text selected for a manual copy');
  await b.screenshot(path.join(OUT, 'todo-send.png'));
  await b.eval(`document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
  await waitFor(b, `!document.querySelector('[data-todo-modal]')`, 'dialog closed by Escape');

  // Several commands: one Copy per code block, each copies the raw text of its block; nothing runs.
  await b.eval(FAKE_CLIPBOARD(false));
  await b.eval(`window.__copied = []`);
  await b.eval(`document.querySelector('[data-todo="${run}"] [data-act="todo-open"]').click()`);
  const rm = `document.querySelector('[data-todo-modal="${run}"]')`;
  await waitFor(b, rm, 'dialog of the action');
  assert.equal(await b.eval(`${rm}.querySelectorAll('[data-act="todo-copy"]').length`), 2, 'two Copy buttons');
  assert.equal(await b.eval(`${rm}.querySelectorAll('script, img').length`), 0, 'nothing active in the body');
  assert.ok((await b.eval(`${rm}.querySelector('[data-todo-body]').textContent`)).includes('Run these two commands:'), 'text rendered');
  await b.eval(`${rm}.querySelectorAll('[data-act="todo-copy"]')[1].click()`);
  await b.eval(`${rm}.querySelectorAll('[data-act="todo-copy"]')[0].click()`);
  await waitFor(b, `window.__copied.length === 2`, 'two blocks copied');
  assert.deepEqual(await b.eval(`window.__copied`), ['make report', 'make bench <script>window.__pwned = 51</script>']);

  // Result expected: pasted output and image, Ctrl+Enter marks it done, the task carries the result.
  const res = '#todo-result';
  await b.eval(`(() => { const t = document.querySelector('${res}'); t.value = 'bench: 71 → 74 '; t.dispatchEvent(new Event('input')); })()`);
  await b.eval(pasteExpr(res, PNG_B64, 'image/png', 18));
  await waitFor(b, `/^bench: 71 → 74 !\\[image\\]\\(uploads\\/[0-9a-f]{32}\\.png\\)$/.test(document.querySelector('${res}').value)`, 'image in the result');
  await b.eval(`document.querySelector('${res}').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', ctrlKey: true, bubbles: true, cancelable: true }))`);
  await waitFor(b, `!document.querySelector('[data-todo-modal]') && !document.querySelector('[data-todo="${run}"]')`, 'to-do done', 15000);
  const done = JSON.parse(cli(['todo', 'show', run, '--json']));
  assert.ok(done.state === 'done' && done.closed_by === 'board' && /^bench: 71 → 74 !\[image\]/.test(done.result), JSON.stringify(done));
  const evs = JSON.parse(cli(['show', id, '--json'])).events.filter((e) => e.kind === 'todo');
  assert.ok(evs.length === 1 && evs[0].body.startsWith(`To do ${run} done: Run the evaluation\n\nResult:\nbench: 71`), JSON.stringify(evs));

  // A question that names a to-do opens it; Drop with a note from the dialog.
  const third = cliAs('captain', ['todo', 'add', id, '--kind', 'send', '--title', 'Message to the team', '--body', 'Hi all']).trim();
  const q = cliAs('captain', ['ask', id, '--question', 'Send the message?', '--option', 'Sent', '--todo', third]).trim();
  const qBtn = `document.querySelector('.decisions .q[data-question="${q}"] [data-act="question-todo"]')`;
  await waitFor(b, qBtn, 'question with its to-do', 15000);
  assert.equal(await b.eval(`${qBtn}.textContent`), '📨 Open the to-do');
  await b.eval(`${qBtn}.click()`);
  const tm = `document.querySelector('[data-todo-modal="${third}"]')`;
  await waitFor(b, `${tm} && ${tm}.querySelector('[data-act="todo-copy"]').textContent === 'Copy the message'`, 'to-do of the question');
  await b.eval(`(() => { const i = ${tm}.querySelector('.todo-drop input'); i.value = 'sent by another team'; i.dispatchEvent(new Event('input')); })()`);
  await b.eval(`${tm}.querySelector('[data-act="todo-drop"]').click()`);
  await waitFor(b, `!document.querySelector('[data-todo-modal]') && !document.querySelector('[data-todo="${third}"]')`, 'to-do dropped', 15000);
  const dropped = JSON.parse(cli(['todo', 'show', third, '--json']));
  assert.ok(dropped.state === 'dropped' && dropped.result === 'sent by another team', JSON.stringify(dropped));
  await waitFor(b, `!${qBtn}`, 'no button once the to-do is closed');
  cli(['unask', q]);

  // A to-do on no task (`--no-task`): a line without a task link, its dialog opens, ✓ Done closes it.
  const alone = cliAs('cli', ['todo', 'add', '--no-task', '--kind', 'do', '--title', 'Clean <b>the worktree</b>', '--body', 'git status']).trim();
  const al = `document.querySelector('[data-todos] [data-todo="${alone}"]')`;
  await waitFor(b, al, 'standalone to-do shown', 15000);
  const a1 = await b.eval(`({ title: ${al}.querySelector('.todo-title').textContent, task: !!${al}.querySelector('[data-act="todo-task"], a'),
    alone: ${al}.querySelector('[data-todo-alone]').textContent })`);
  assert.deepEqual(a1, { title: 'Clean <b>the worktree</b>', task: false, alone: 'no task' });
  await b.eval(`${al}.querySelector('[data-act="todo-open"]').click()`);
  const am = `document.querySelector('[data-todo-modal="${alone}"]')`;
  await waitFor(b, `${am} && ${am}.querySelector('[data-todo-alone]') && !${am}.querySelector('[data-act="todo-task"]')`, 'dialog of the standalone to-do');
  await b.eval(`${am}.querySelector('[data-act="todo-done"]').click()`);
  await waitFor(b, `!document.querySelector('[data-todo-modal]') && !${al}`, 'standalone to-do done', 15000);
  assert.equal(JSON.parse(cli(['todo', 'show', alone, '--json'])).state, 'done');

  // ✓ Done on the line; the zone hides when empty.
  // On the home list, the first click only arms the button ("Confirm?"); the second marks it done.
  const sendDone = `document.querySelector('[data-todo="${send}"] [data-act="todo-done"]')`;
  await b.eval(`${sendDone}.click()`);
  await waitFor(b, `${sendDone}.textContent.trim() === 'Confirm?'`, 'Done armed');
  assert.equal(JSON.parse(cli(['todo', 'show', send, '--json'])).state, 'open');
  await b.eval(`${sendDone}.click()`);
  await waitFor(b, `getComputedStyle(document.querySelector('[data-todos]')).display === 'none' && !document.querySelector('tbody tr[data-id="${id}"] [data-todo-count]')`, 'zone hidden', 15000);
  assert.equal(JSON.parse(cli(['todo', 'show', send, '--json'])).state, 'done');

  // Count on the row of an epic and on the card of its kanban.
  const sub = cliAs(`skipper-${kanbanEpic}`, ['add', '--parent', String(kanbanEpic), '--fingerprint', 'kanban:todo', '--title', 'feat: to-do',
    '--complexity', 'easy']).trim();
  const td = cliAs(`skipper-${kanbanEpic}`, ['todo', 'add', sub, '--kind', 'do', '--title', 'Check the flag', '--body', 'Flip it']).trim();
  const epicCount = `document.querySelector('.epic-row[data-epic="${kanbanEpic}"] [data-todo-count]')`;
  await waitFor(b, `${epicCount} && ${epicCount}.textContent === '📨 1 to-do' && ${epicCount}.offsetParent !== null`, 'count on the epic', 15000);
  await b.navigate(url + '#task=' + kanbanEpic);
  await waitFor(b, `document.querySelector('.modal [data-card="${sub}"] [data-todo-count]') && document.querySelector('.modal [data-card="${sub}"] [data-todo-count]').textContent === '📨 1'`, 'count on the card');
  cliAs(`skipper-${kanbanEpic}`, ['todo', 'drop', td]);
  await b.eval(`document.querySelector('.modal .close').click()`);
  assert.equal(await b.eval(`window.__pwned === undefined`), true);
}

// Verdict of the review of a PR: mark on the row and in the dialog, "stale" after a new commit, a
// hostile reason and answer as text; an old `health` event keeps its "Detail".
async function verdictChecks(b, url) {
  const pr = 'https://github.com/acme/app/pull/1';
  const id = Number(cli(['find', 'test:pr']).split('\t')[0]);
  const db = new DatabaseSync(path.join(APP, 'board.db'));
  const snap = db.prepare(`INSERT INTO prs (pr_key, repo, branch, sha, state, draft, checks, conflict, comments, reviews,
    threads, thread_comments, seen_at, sha_at) VALUES (?, '', 'fix/x', ?, 'open', 0, 'passed', 0, 0, 0, 0, 0, ?, ?)
    ON CONFLICT (pr_key) DO UPDATE SET sha = excluded.sha`);
  const now = new Date().toISOString().replace(/\.\d+Z$/, 'Z');
  snap.run(pr, 'aaa1111cafe', now, now);
  const answer = 'Gaps:\n- export.rs: <script>window.__pwned=32</script> **missing**\nverdict: gaps\nreason: x';
  db.prepare(`INSERT INTO reviews (pr_key, sha, task_id, session, launched_at, ended_at, verdict, reason, detail)
    VALUES (?, 'aaa1111cafe', ?, 's1', ?, ?, 'gaps', ?, ?)`)
    .run(pr, id, now, now, 'the empty export is missing <img src=x onerror="window.__pwned=30">', answer);
  db.prepare(`INSERT INTO events (task_id, at, author, kind, body) VALUES (?, ?, ?, 'verdict', ?)`)
    .run(id, now, `review-${id}`, 'Review gaps · sha aaa1111 · the empty export is missing\n\n' + answer);
  db.prepare(`INSERT INTO health (pr_url, sha, score, reason, detail, author, at) VALUES (?, 'abcdef0123', 4, 'Clean', ?, 'reviewer', ?)`)
    .run(pr, '## Long review\n<script>window.__pwned=33</script> **sure**', '2026-12-01T08:00:00Z');
  const hid = db.prepare('SELECT max(id) AS id FROM health').get().id;
  db.prepare(`INSERT INTO events (task_id, at, author, kind, body, source_ref) VALUES (?, '2026-12-01T08:00:00Z', 'reviewer', 'health', ?, ?)`)
    .run(id, 'Health 4/5 · sha abcdef0 · Clean', `health:${hid}`);
  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt`, 'page loaded');
  await tabTo(b, 'closed');
  const mark = `document.querySelector('tbody tr[data-id="${id}"] .verdict')`;
  await waitFor(b, `${mark} && ${mark}.textContent === '⚠️'`, 'gaps on the row', 15000);
  const p = await b.eval(`({ state: ${mark}.dataset.verdict, stale: ${mark}.dataset.stale || null, title: ${mark}.title,
    label: ${mark}.getAttribute('aria-label'), imgs: ${mark}.querySelectorAll('img').length, size: parseFloat(getComputedStyle(${mark}).fontSize) })`);
  assert.ok(p.state === 'gaps' && p.stale === null && p.imgs === 0 && p.label === p.title && p.size > 13
    && p.title.includes('aaa1111') && p.title.includes('the empty export is missing <img src=x onerror='), JSON.stringify(p));
  assert.equal(await b.eval(`!!document.querySelector('[data-health-list], .health')`), false, 'no health score, no "Scored PRs"');
  // New commit after a verdict: the mark carries "stale".
  snap.run(pr, 'bbb2222beef', now, now);
  await waitFor(b, `${mark} && ${mark}.dataset.stale === 'stale' && ${mark}.textContent.includes('stale')`, 'stale mark', 15000);
  assert.ok((await b.eval(`${mark}.title`)).includes('stale: the head sha is now bbb2222'));
  await b.navigate(url + '#task=' + id);
  await waitFor(b, `document.querySelector('.modal [data-verdict-line]')`, 'verdict in the dialog');
  const line = await b.eval(`document.querySelector('.modal [data-verdict-line]').textContent`);
  assert.ok(['⚠️', 'gaps', 'the empty export is missing <img', 'aaa1111'].every((x) => line.includes(x)), line);
  // The `verdict` event: its answer as text, no script run.
  await b.eval(`document.querySelector('[data-history-filter="all"]') && document.querySelector('[data-history-filter="all"]').click()`);
  await waitFor(b, `[...document.querySelectorAll('.modal .events > li')].some((li) => li.textContent.includes('Review gaps · sha aaa1111'))`, 'verdict in the history', 15000);
  const vl = `[...document.querySelectorAll('.modal .events > li')].find((li) => li.textContent.includes('Review gaps · sha aaa1111'))`;
  await b.eval(`${vl}.querySelector('[data-event-toggle]').click()`);
  await waitFor(b, `${vl}.textContent.includes('<script>window.__pwned=32</script>')`, 'answer of the review as text', 15000);
  assert.equal(await b.eval(`${vl}.querySelectorAll('script, img').length`), 0, 'answer escaped');
  // Old event: the detail of an old health score still opens.
  const hl = `[...document.querySelectorAll('.modal .events > li')].find((li) => li.textContent.includes('Health 4/5'))`;
  await waitFor(b, `!!(${hl})`, 'old health event in the history', 15000);
  await b.eval(`${hl}.querySelector('[data-act="health-detail"]').click()`);
  await waitFor(b, `${hl}.querySelector('[data-health-detail] .md') && ${hl}.querySelector('[data-health-detail] .md').textContent.includes('Long review')`, 'detail of the old score', 15000);
  const det = await b.eval(`(() => { const d = ${hl}.querySelector('[data-health-detail]');
    return { active: d.querySelectorAll('script, img').length, text: d.textContent }; })()`);
  assert.ok(det.active === 0 && det.text.includes('<script>window.__pwned=33</script>'), 'detail escaped: ' + JSON.stringify(det));
  await b.eval(`document.querySelector('[data-history-filter="decisions"]').click()`);
  db.close();
  await b.eval(`document.querySelector('.modal .close').click()`);
  await tabTo(b, 'active');
  assert.equal(await b.eval(`window.__pwned === undefined`), true);
}

// An epic: form, first skipper pass, "Epics" area, subtasks, skipper button,
// skipper question with no relaunch on answer, plan approval, admiral round,
// author icons, closed epic still viewable.
async function epicChecks(b, url) {
  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt`, 'page loaded');
  assert.equal(await b.eval(`!!document.querySelector('.epics[style*="none"]') || !document.querySelector('.epics')`), true, 'no area without an epic');
  const before = calls().length;
  await b.eval(`document.querySelector('[data-act="new-epic"]').click()`);
  await waitFor(b, `document.querySelector('[data-form="epic"]')`, 'epic form');
  const type = (sel, text) => b.eval(`(() => { const el = document.querySelector('${sel}'); el.value = ${JSON.stringify(text)};
    el.dispatchEvent(new Event('input')); })()`);
  await type('#epic-title', 'Dark mode <img src=x onerror="window.__pwned=20">');
  assert.equal(await b.eval(`!!document.querySelector('#epic-emoji')`), false, 'no emoji field');
  await type('#epic-source', 'https://docs.example.com/dark-mode');
  await type('#epic-notes', 'X+Y, but Z is enough <script>window.__pwned=21</script>');
  await b.screenshot(path.join(OUT, 'epic-form.png'));
  await b.eval(`document.querySelector('[data-act="create-epic"]').click()`);
  await waitFor(b, `/^#task=\\d+$/.test(location.hash) && document.querySelector('.modal [data-act="run-skipper"]')`, 'epic dialog', 15000);
  const epic = Number(await b.eval(`location.hash.slice(6)`));
  for (let i = 0; i < 50 && calls().length === before; i++) await new Promise((r) => setTimeout(r, 100));
  const first = calls().find((x) => x.agent === `skipper-${epic}`);
  assert.ok(first && first.stdin.includes("epic created: preliminary study"), JSON.stringify(first));
  // An epic made from the form is manual: its row is in the "🛠️ Manual epics" area.
  await waitFor(b, `document.querySelector('.epics[data-zone="manual"] .epic-row[data-epic="${epic}"]')`, 'new epic in "Manual epics"', 15000);
  assert.equal(await b.eval(`!!document.querySelector('.epics[data-zone="auto"] .epic-row[data-epic="${epic}"]')`), false, 'not in "Managed epics"');
  cliAs('cli', ['epic', 'skipper-mode', String(epic), 'auto']);
  assert.ok(first.argv.includes(path.join(APP, 'runs', 'epics', String(epic))), 'skipper work folder');
  await waitFor(b, `document.querySelector('.modal [data-act="validate-plan"]')`, 'epic in preparation: "Approve the plan"', 15000);
  const hist = HISTORY;
  await waitFor(b, `(${hist}).includes('X+Y, but Z is enough <script>')`, 'raw notes in the history');
  assert.equal(await b.eval(`document.querySelectorAll('.modal [data-act="edit-note"]').length`), 1, 'raw notes can be edited');

  await waitFor(b, `document.querySelector('.epic-row[data-epic="${epic}"] .epic-ico') && document.querySelector('.epic-row[data-epic="${epic}"] .epic-ico').textContent === '🎖️'`, 'neutral icon without an emoji', 15000);
  cliAs(`skipper-${epic}`, ['update', String(epic), '--emoji', '🚀']);
  const subAdd = (emp, extra) => cliAs(`skipper-${epic}`, ['add', '--parent', String(epic), '--fingerprint', emp, '--title', `feat: ${emp}`,
    '--complexity', 'easy', ...extra]).trim();
  const open = subAdd('dark-mode:api', ['--state', 'in-review', '--pr', 'https://github.com/acme/app/pull/9']);
  const done = subAdd('dark-mode:model', ['--state', 'merged']);
  await waitFor(b, `document.querySelector('.modal [data-col="in-review"] [data-card="${open}"]') && document.querySelector('.modal [data-col="merged"] [data-card="${done}"]')`, 'subtasks in the kanban', 15000);
  assert.equal(await b.eval(`!!document.querySelector('.modal section.actions [data-act="local"]')`), false, 'no pawn on an epic');
  await b.screenshot(path.join(OUT, 'epic-modal.png'));
  await b.eval(`document.querySelector('.modal .close').click()`);
  await waitFor(b, `!document.querySelector('.modal')`, 'close');

  const row = await b.eval(`(() => { const el = document.querySelector('.epic-row[data-epic="${epic}"]');
    return el && { text: el.textContent.replace(/\\s+/g, ' '), imgs: el.querySelectorAll('img').length,
      prs: el.querySelector('[data-prs]').textContent, pr: el.querySelector('[data-count="in-review"]').textContent,
      merged: el.querySelector('[data-count="merged"]').textContent }; })()`);
  assert.ok(row && row.text.includes('🚀') && row.text.includes('<img src=x') && row.imgs === 0, JSON.stringify(row));
  assert.deepEqual([row.prs, row.pr, row.merged], ['1 open PR', '1 In review', '1 Merged']);
  assert.equal(await b.eval(`!!document.querySelector('tbody tr[data-id="${epic}"]')`), false, 'the epic outside the board');
  assert.equal(await b.eval(`!!document.querySelector('tbody tr[data-id="${open}"]')`), false, 'subtask outside the board');
  const launcher = `document.querySelector('[data-act="run-skipper"][data-epic="${epic}"]')`;
  await tabTo(b, 'activity');
  await waitFor(b, `${launcher} && ${launcher}.textContent === '🚀' && !${launcher}.disabled`, 'skipper button', 15000);
  await waitFor(b, `[...document.querySelectorAll('.feed-list li')].some((li) => li.dataset.agent === 'skipper-${epic}' && li.querySelector('.feed-ico').textContent === '⛵'
    && li.querySelector('.feed-name').textContent === 'skipper 🚀')`, 'skipper pass in the feed', 15000);
  cliAs('cli', ['lock', String(epic), '--note', 'pass in progress']);
  await waitFor(b, `${launcher}.disabled && ${launcher}.textContent === '🔒'`, 'skipper locked', 15000);
  cliAs('cli', ['unlock', String(epic)]);
  await waitFor(b, `!${launcher}.disabled`, 'skipper unlocked', 15000);

  const q = cliAs(`skipper-${epic}`, ['ask', String(epic), '--question', 'Approach Z rather than X+Y?', '--option', 'Yes', '--option', 'No']).trim();
  await waitFor(b, `document.querySelector('.decisions .q[data-question="${q}"] .q-ico') && document.querySelector('.decisions .q[data-question="${q}"] .q-ico').textContent === '⛵🚀'`, 'skipper question with its emoji', 15000);
  const n = calls().length;
  await b.eval(`document.querySelector('.decisions .q[data-question="${q}"] [data-option="1"]').click()`);
  await waitFor(b, `!document.querySelector('.decisions .q[data-question="${q}"]')`, 'answer sent');
  await new Promise((r) => setTimeout(r, 1500));
  assert.equal(calls().length, n, 'an answer launches no skipper');

  await tabTo(b, 'active');
  // Actions of the epic row: launch a skipper and approve the plan without opening the dialog.
  const epicBtn = (act) => `document.querySelector('.epic-row[data-epic="${epic}"] [data-row-acts] [data-act="${act}"]')`;
  assert.deepEqual(await b.eval(`[...document.querySelectorAll('.epic-row[data-epic="${epic}"] [data-row-acts] button')].map((x) => x.dataset.act)`),
    ['run-skipper', 'validate-plan', 'skipper-mode', 'epic-close', 'ignored', 'paused'], 'row buttons of an epic in preparation');
  assert.equal(await b.eval(`${epicBtn('run-skipper')}.textContent`), '⛵🚀');
  await b.eval(`${epicBtn('validate-plan')}.click()`);
  await waitFor(b, `!${epicBtn('validate-plan')}`, 'plan approved from the row');
  assert.equal(await b.eval(`!!document.querySelector('.overlay')`), false, 'the epic row does not open the dialog');
  assert.equal(JSON.parse(cli(['show', String(epic), '--json'])).state, 'ready');
  const ready = subAdd('dark-mode:retry', ['--state', 'ready']);
  const m = calls().length;
  await tabTo(b, 'activity');
  await b.eval(`document.querySelector('[data-act="run-admiral"]').click()`);
  await waitFor(b, `[...document.querySelectorAll('.feed-list li')].some((li) => li.dataset.agent === 'admiral' && li.querySelector('.feed-ico').textContent === '⚓'
    && li.textContent.includes('skippers launched: 1, pawns launched: 1'))`, 'admiral round in the feed', 15000);
  for (let i = 0; i < 50 && calls().length < m + 2; i++) await new Promise((r) => setTimeout(r, 100));
  assert.ok(calls().some((x) => x.agent === `pawn-${ready}` && x.argv.includes('--cloud')), 'pawn launched by the admiral');
  assert.equal(JSON.parse(cli(['show', ready, '--json'])).state, 'in-progress');
  cli(['pass', 'reviewer-watch', '--summary', 'The reviewer scored 2 PRs']);
  await waitFor(b, `(() => { const li = document.querySelector('.feed-list li[data-agent="reviewer-watch"]');
    return li && li.querySelector('.feed-ico').textContent === '🔍'; })()`, 'reviewer icon in the feed', 15000);

  cliAs('cli', ['update', String(epic), '--state', 'merged']);
  await waitFor(b, `document.querySelector('.feed') && !${launcher}`, 'no launch button of a finished epic', 15000);
  await waitFor(b, `![...document.querySelectorAll('.feed-list li')].some((li) => li.dataset.agent === 'skipper-${epic}')`,
    'skipper of a closed epic outside the feed', 15000);
  await tabTo(b, 'active');
  assert.equal(await b.eval(`!!document.querySelector('.epic-row[data-epic="${epic}"]')`), false, 'finished epic outside the area');
  await tabTo(b, 'closed');
  await waitFor(b, `document.querySelector('tbody tr').dataset.id === '${epic}' && !document.querySelector('tbody tr[data-id="${done}"]')`, 'finished epic in "Closed", newest first, without its subtask');
  await b.eval(`document.querySelector('tbody tr[data-id="${epic}"]').click()`);
  await waitFor(b, `document.querySelectorAll('.modal [data-col="merged"] [data-card]').length === 1 && document.querySelectorAll('.modal [data-kanban] [data-card]').length === 3`, 'kanban of the finished epic');
  await b.eval(`document.querySelector('.modal [data-col="merged"] [data-card="${done}"]').click()`);
  await waitFor(b, `location.hash === '#task=${done}' && document.querySelector('.modal [data-act="open-epic"]')`, 'finished subtask and link to the epic');
  await b.eval(`document.querySelector('.modal .close').click()`);
  await tabTo(b, 'active');
  assert.equal(await b.eval(`window.__pwned === undefined`), true);
}

// "Signals" tab: timeline, state, hostile text inert, filter by agent, family collapsed and muted,
// task created and linked.
async function signalChecks(b, url) {
  const day = (n) => new Date(Date.now() - n * 86400e3).toISOString().slice(0, 10);
  for (const n of [0, 2, 5]) {
    cliAs('sentinel', ['signal', 'note', 'sentry:FF1', '--title', '403 <img src=x onerror="window.__pwned=40">',
      '--ref', 'https://example.com/ff1', '--count', '2', '--day', day(n)]);
  }
  cliAs('listener', ['signal', 'note', 'slack:ff2', '--title', 'Request <script>window.__pwned=41</script>']);
  for (const e of ['pr:ff3', 'pr:ff4']) {
    cliAs('reviewer', ['signal', 'note', e, '--title', `Default ${e}`, '--family', 'reviewer:nil-default']);
  }
  for (const n of [0, 1, 2]) {
    cliAs('sweeper', ['signal', 'note', 'debt:ff5', '--title', 'Debt of the module', '--count', '40', '--backlog', '--day', day(n)]);
  }
  for (const n of [0, 1]) cliAs('sentinel', ['signal', 'note', 'sentry:ff6', '--title', 'Almost due', '--day', day(n)]);
  // fam9: a family that is not due (2 members, 5 needed), with one due member and one weak member.
  for (const n of [0, 1, 2]) cliAs('sentinel', ['signal', 'note', 'sentry:fam9-due', '--title', 'Due in a weak family', '--family', 'sentry:fam9', '--day', day(n)]);
  cliAs('sentinel', ['signal', 'note', 'sentry:fam9-weak', '--title', 'Weak in a weak family', '--family', 'sentry:fam9']);
  // ff8: a due signal with a title far longer than its column in the zone.
  const longTitle = 'IntegrityError: ForeignKeyViolation: ERROR: insert or update on table '
    + '"orders" violates foreign key constraint "fk_orders_0123456789" DETAIL: Key (customer_id)=(42) is not present in table "customers"';
  for (const n of [0, 1, 3]) cliAs('sentinel', ['signal', 'note', 'sentry:ff8', '--title', longTitle, '--day', day(n)]);
  cliAs('sentinel', ['signal', 'annotate', 'sentry:ff8', '--body', 'A long annotation that the zone cuts with an ellipsis. '.repeat(6)]);
  // ff7 is seen on 5 of the last 7 days and has a task: "Signals (1)" in its modal.
  for (const n of [0, 1, 2, 4, 6]) cliAs('sentinel', ['signal', 'note', 'sentry:ff7', '--title', 'Five days <img src=x onerror="window.__pwned=44">', '--day', day(n)]);
  const born = cli(['add', '--fingerprint', 'sentry:ff7', '--title', 'fix: five days', '--agent', 'sentinel', '--complexity', 'easy', '--state', 'ready']).trim();
  const lonely = cli(['add', '--fingerprint', 'test:no-signal', '--title', 'fix: no signal', '--agent', 'sentinel', '--complexity', 'easy']).trim();
  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt`, 'page loaded');
  await tabTo(b, 'active');
  await waitFor(b, `document.getElementById('tasks-panel')`, 'task table');
  assert.equal(await b.eval(`!!document.getElementById('signals-panel') || !!document.getElementById('results-panel')`), false,
    'panels of hidden tabs absent from the DOM');
  await tabTo(b, 'active');
  // "Strongest signals": due only, no open task, no backlog, the strongest first, hostile title as text.
  const zone = `document.querySelector('[data-strongest]')`;
  const zrow = (k) => `[...document.querySelectorAll('[data-strongest] [data-strong]')].find((el) => el.dataset.strong === '${k}')`;
  await waitFor(b, `${zone} && ${zrow('sentry:FF1')}`, 'strongest signals zone');
  const z = await b.eval(`(() => ({ keys: [...document.querySelectorAll('[data-strongest] [data-strong]')].map((el) => el.dataset.strong),
    strengths: [...document.querySelectorAll('[data-strongest] [data-strong] [data-strength]')].map((el) => Number(el.textContent)),
    imgs: ${zone}.querySelectorAll('img, script').length, ff1: ${zrow('sentry:FF1')}.textContent }))()`);
  assert.ok(!z.keys.includes('debt:ff5') && !z.keys.includes('sentry:ff7') && !z.keys.includes('slack:ff2')
    && !z.keys.includes('sentry:ff6') && !z.keys.includes('reviewer:nil-default') && z.keys.includes('sentry:ff8'), 'due rows only: ' + JSON.stringify(z));
  // A family that is not due hides none of its due members.
  assert.ok(z.keys.includes('sentry:fam9-due') && !z.keys.includes('sentry:fam9-weak') && !z.keys.includes('sentry:fam9'),
    'due member of a weak family: ' + JSON.stringify(z));
  // One grid: the badges of two rows at the same x, every row on one line, the long title cut.
  const grid = await b.eval(`(() => { const rows = [...document.querySelectorAll('[data-strongest] [data-strong]')];
    const t = ${zrow('sentry:ff8')}.querySelector('[data-strong-title]');
    return { xs: rows.map((r) => Math.round(r.querySelector('[data-state]').getBoundingClientRect().left)),
      hs: rows.map((r) => Math.round(r.getBoundingClientRect().height)),
      cut: t.scrollWidth > t.clientWidth, tip: t.title, n: rows.length }; })()`);
  assert.ok(grid.n >= 2 && grid.xs.every((x) => x === grid.xs[0]), 'badges aligned: ' + JSON.stringify(grid));
  assert.ok(Math.max(...grid.hs) - Math.min(...grid.hs) <= 1 && Math.max(...grid.hs) < 40, 'one line per row: ' + JSON.stringify(grid));
  assert.ok(grid.cut && grid.tip === longTitle, 'long title cut, full text in the tooltip: ' + JSON.stringify(grid));
  assert.ok(z.strengths.every((n, i) => i === 0 || n <= z.strengths[i - 1]), 'the strongest first: ' + JSON.stringify(z));
  assert.ok(z.imgs === 0 && z.ff1.includes('<img src=x') && z.ff1.includes('3/7'), JSON.stringify(z));
  assert.equal(await b.eval(`window.__pwned === undefined`), true, 'hostile title in the zone');
  await b.eval(`${zone}.scrollIntoView()`);
  await b.screenshot(path.join(OUT, 'strongest.png'));
  // Click on a row: the "Signals" tab, on the state of the signal, with its row in view.
  await b.viewport(1000, 900);
  await b.eval(`${zrow('sentry:ff8')}.click()`);
  const row = (e) => `document.querySelector('#signals-panel [data-signal="${e}"]')`;
  await waitFor(b, `${row('sentry:ff8')} && ${row('sentry:ff8')}.offsetParent !== null && !document.getElementById('tasks-panel')`, 'zone row opens the tab', 15000);
  assert.equal(await b.eval(`document.querySelector('[data-filter="signal-state"]').value`), 'due');
  assert.equal(await b.eval(`document.getElementById('tab-signals').getAttribute('aria-selected')`), 'true');
  // The long annotation of the row is cut: it does not make the table wider than the page.
  await new Promise((r) => setTimeout(r, 100));
  const wide = await b.eval(`(() => { const line = ${row('sentry:ff8')}.querySelector('.sig-note-line');
    const main = document.querySelector('main');
    return { x: main.scrollLeft, table: main.scrollWidth, win: main.clientWidth, cut: line.scrollWidth > line.clientWidth }; })()`);
  assert.ok(wide.x === 0 && wide.table <= wide.win && wide.cut, 'signals table in the width of the page: ' + JSON.stringify(wide));
  await b.viewport(1400, 900);
  // Click on the due member of a weak family: its family opens on this member.
  await tabTo(b, 'active');
  await waitFor(b, zrow('sentry:fam9-due'), 'zone row of a family member');
  await b.eval(`${zrow('sentry:fam9-due')}.click()`);
  await waitFor(b, `${row('sentry:fam9-due')} && ${row('sentry:fam9-due')}.offsetParent !== null`, 'the family of the member opens', 15000);
  assert.equal(await b.eval(`${row('sentry:fam9-due')}.closest('tbody').classList.contains('focus')`), true, 'family outlined');

  const pick = (name, v) => b.eval(`(() => { const s = document.querySelector('[data-filter="${name}"]'); s.value = '${v}';
    s.dispatchEvent(new Event('change')); })()`);
  const shown = `[...document.querySelectorAll('#signals-panel [data-signal]')].map((el) => el.dataset.signal)`;
  // Opening the tab: the due signals only, the filter reads "due".
  await tabTo(b, 'active');
  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt`, 'page reloaded');
  await tabTo(b, 'signals');
  await waitFor(b, `${row('sentry:FF1')} && ${row('sentry:FF1')}.offsetParent !== null && !document.getElementById('tasks-panel')`, 'signal row', 15000);
  assert.equal(await b.eval(`document.querySelector('[data-filter="signal-state"]').value`), 'due');
  const def = await b.eval(shown);
  assert.ok(def.includes('sentry:FF1') && !def.includes('sentry:ff6') && !def.includes('slack:ff2') && !def.includes('debt:ff5')
    && !def.includes('pr:ff3'), JSON.stringify(def));
  const dueCount = await b.eval(`document.querySelectorAll('#signals-panel tbody').length`);
  // The count of the tab is the total (filter "all", a family as one row); the panel says how many pass.
  const allRows = await b.eval(`${D}.signalGroupsOf(${D}.signals.signals).length`);
  assert.ok(allRows > dueCount, `total ${allRows} above the due rows ${dueCount}`);
  assert.equal(await b.eval(`document.getElementById('tab-signals').textContent`), `Signals (${allRows})`, 'tab count: the total');
  assert.equal(await b.eval(`document.querySelector('[data-signal-shown]').textContent`), `${dueCount} of ${allRows}`, 'rows that pass');
  const windowLine = await b.eval(`document.querySelector('[data-signal-window]').textContent`);
  assert.ok(windowLine.includes('last 14 days'), windowLine);
  // Backlog: never in "due", alone in "backlog".
  await pick('signal-state', 'backlog');
  await waitFor(b, `${row('debt:ff5')} && !${row('sentry:FF1')}`, 'backlog');
  const stock = await b.eval(`(() => { const s = ${row('debt:ff5')}.querySelector('[data-state]'); return s.dataset.state + '|' + s.textContent; })()`);
  assert.equal(stock, 'backlog|backlog', 'a backlog seen 3 days is not due');
  // Declined: the date and the text of the decline.
  cliAs('captain', ['signal', 'decline', 'sentry:ff6', '--body', 'Not now <b>weak</b>.']);
  await pick('signal-state', 'declined');
  await waitFor(b, `${row('sentry:ff6')} && ${row('sentry:ff6')}.querySelector('[data-declined]')`, 'declined signal', 15000);
  const dec = await b.eval(`(() => ({ keys: ${shown}, text: ${row('sentry:ff6')}.textContent, b: ${row('sentry:ff6')}.querySelectorAll('b').length }))()`);
  assert.ok(dec.keys.length === 1 && dec.text.includes('declined') && dec.text.includes('Not now <b>weak</b>.') && dec.b === 0, JSON.stringify(dec));
  // Declined once: the date alone. Declined twice: "declined 2×" before the date.
  const mark = `${row('sentry:ff6')}.querySelector('[data-declined]').textContent`;
  const once = await b.eval(mark);
  assert.ok(once.startsWith('declined ') && !once.includes('×'), 'declined once, no number: ' + once);
  cliAs('captain', ['signal', 'decline', 'sentry:ff6', '--body', 'Still weak.']);
  await waitFor(b, `${row('sentry:ff6')} && ${mark}.startsWith('declined 2× ')`, 'declined twice', 15000);
  // All the signals, by falling strength; then the oldest first.
  await pick('signal-state', 'all');
  const total = await b.eval(`${D}.signalGroups.length`);
  assert.equal(await b.eval(`document.querySelector('[data-signal-shown]').textContent`), `${total} of ${total}`, 'all rows pass');
  assert.equal(await b.eval(`document.getElementById('tab-signals').textContent`), `Signals (${total})`, 'same total');
  await waitFor(b, `document.querySelectorAll('#signals-panel tbody').length === ${Math.min(total, 50)}`, 'all signals');
  const groupKeys = `[...document.querySelectorAll('#signals-panel tbody')].map((g) => { const r = g.querySelector('[data-family], [data-signal]');
    return r.dataset.family ? 'f:' + r.dataset.family : r.dataset.signal; })`;
  const strengths = await b.eval(`[...document.querySelectorAll('#signals-panel tbody')].map((g) => Number(g.querySelector('[data-strength]').textContent))`);
  assert.ok(strengths.every((n, i) => i === 0 || n <= strengths[i - 1]), 'default order: ' + JSON.stringify(strengths));
  await pick('signal-order', 'first');
  await waitFor(b, `${D}.signalOrder === 'first'`, 'order: first seen');
  const firsts = await b.eval(`(() => { const sig = ${D}.signals.signals; return ${groupKeys}.map((k) => {
    const m = k.startsWith('f:') ? sig.filter((v) => v.family === k.slice(2)) : sig.filter((v) => v.fingerprint === k);
    return m.map((v) => v.first_day).sort()[0]; }); })()`);
  assert.ok(firsts.every((d, i) => i === 0 || d >= firsts[i - 1]), 'oldest first: ' + JSON.stringify(firsts));
  const order = await b.eval(shown);
  assert.ok(order.indexOf('sentry:FF1') < order.indexOf('slack:ff2'), JSON.stringify(order));
  await pick('signal-order', 'strength');
  const r = await b.eval(`(() => { const el = ${row('sentry:FF1')};
    return { state: el.querySelector('[data-state]').dataset.state, label: el.querySelector('[data-state]').textContent,
      cells: el.querySelectorAll('.strip span').length, on: el.querySelectorAll('.strip span.on').length,
      seen: el.querySelector('[data-seen]').textContent, text: el.textContent, imgs: el.querySelectorAll('img').length,
      icon: el.querySelector('.c-ico').textContent, link: el.querySelector('a[target="_blank"]').getAttribute('href'),
      strength: el.querySelector('[data-strength]').textContent }; })()`);
  assert.ok(r.state === 'due' && r.label === 'due' && r.cells === 14 && r.on === 3 && r.seen === '3/7 · 3/14', JSON.stringify(r));
  assert.ok(r.text.includes('<img src=x') && r.imgs === 0 && r.icon === '🚨' && r.link === 'https://example.com/ff1', JSON.stringify(r));
  assert.ok(Number(r.strength) > 0, JSON.stringify(r));
  assert.equal(await b.eval(`${row('slack:ff2')}.querySelector('[data-state]').dataset.state`), 'weak');
  await b.screenshot(path.join(OUT, 'signals.png'));

  const fam = `document.querySelector('#signals-panel [data-family="reviewer:nil-default"]')`;
  assert.equal(await b.eval(`${row('pr:ff3')}.offsetParent === null`), true, 'members collapsed');
  await b.eval(`${fam}.querySelector('[data-act="family-toggle"]').click()`);
  await waitFor(b, `${row('pr:ff3')}.offsetParent !== null && ${row('pr:ff4')}.offsetParent !== null`, 'family expanded');
  // "Ignore" takes two clicks: the first arms the button ("Confirm?") and writes nothing.
  await b.eval(`${fam}.querySelector('[data-act="mute-family"]').click()`);
  await waitFor(b, `${fam}.querySelector('[data-act="mute-family"]').textContent === 'Confirm?'
    && ${fam}.querySelector('[data-act="mute-family"]').hasAttribute('data-armed')`, 'Ignore armed');
  assert.equal(JSON.parse(cli(['signal', 'list', '--all', '--json'])).find((v) => v.fingerprint === 'pr:ff3').muted_at, null,
    'the first click mutes nothing');
  await b.eval(`${fam}.querySelector('[data-act="mute-family"]').click()`);
  await waitFor(b, `${fam}.querySelector('[data-state]').dataset.state === 'muted'
    && ${fam}.querySelector('[data-act="unmute-family"]').textContent === 'Unignore'
    && ${row('pr:ff3')}.querySelector('[data-state]').dataset.state === 'muted'`, 'family muted', 15000);

  await b.eval(`(() => { const s = document.querySelector('[data-filter="agent"]'); s.value = 'listener'; s.dispatchEvent(new Event('change')); })()`);
  await waitFor(b, `document.querySelectorAll('#signals-panel [data-signal]').length === 1 && ${row('slack:ff2')}`, 'filter by agent');
  await b.eval(`(() => { const s = document.querySelector('[data-filter="agent"]'); s.value = ''; s.dispatchEvent(new Event('change')); })()`);
  await waitFor(b, `${row('sentry:FF1')}`, 'filter removed');

  await b.eval(`${row('sentry:FF1')}.querySelector('[data-act="mute-signal"]').click()`);
  await waitFor(b, `${row('sentry:FF1')}.querySelector('[data-act="mute-signal"]').textContent === 'Confirm?'`, 'Ignore armed');
  await b.eval(`${row('sentry:FF1')}.querySelector('[data-act="mute-signal"]').click()`);
  await waitFor(b, `${row('sentry:FF1')}.querySelector('[data-state]').dataset.state === 'muted'`, 'signal muted', 15000);
  // "Unignore": one click.
  await b.eval(`${row('sentry:FF1')}.querySelector('[data-act="unmute-signal"]').click()`);
  await waitFor(b, `${row('sentry:FF1')}.querySelector('[data-state]').dataset.state === 'due'`, 'signal unmuted', 15000);
  // Annotation: first line under the title, unfolded with its history, corrected by the operator.
  cliAs('sentinel', ['signal', 'annotate', 'sentry:FF1', '--body', 'Known since the release.']);
  cliAs('lookout', ['signal', 'annotate', 'sentry:FF1', '--body',
    '## <img src=x onerror="window.__pwned=42"> Out of scope\nThe <script>window.__pwned=43</script> second line.']);
  const note = (e) => `${row(e)}.querySelector('[data-annotation]')`;
  await waitFor(b, `${note('sentry:FF1')} && ${note('sentry:FF1')}.textContent.includes('Out of scope')`, 'first line of the annotation', 15000);
  const line = await b.eval(`(() => { const n = ${note('sentry:FF1')}; return { text: n.textContent, imgs: n.querySelectorAll('img').length,
    expanded: n.getAttribute('aria-expanded'), body: !!${row('sentry:FF1')}.querySelector('[data-annotation-body]') }; })()`);
  assert.ok(line.text.includes('<img src=x') && !line.text.includes('second line') && line.imgs === 0 && line.expanded === 'false'
    && !line.body, JSON.stringify(line));
  await b.eval(`${note('sentry:FF1')}.click()`);
  await waitFor(b, `${row('sentry:FF1')}.querySelector('[data-annotation-body]')`, 'annotation unfolded');
  const full = await b.eval(`(() => { const d = ${row('sentry:FF1')}.querySelector('[data-annotation-body]');
    return { text: d.textContent, versions: d.querySelectorAll('[data-annotation-version]').length, imgs: d.querySelectorAll('img').length,
      scripts: d.querySelectorAll('script').length }; })()`);
  assert.ok(full.text.includes('second line') && full.text.includes('Known since the release.') && full.text.includes('lookout')
    && full.versions === 1 && full.imgs === 0 && full.scripts === 0, JSON.stringify(full));
  await b.eval(`${row('sentry:FF1')}.querySelector('[data-act="annotate"]').click()`);
  const editor = `${row('sentry:FF1')}.querySelector('.ev-editor textarea')`;
  await waitFor(b, `${editor} && ${editor}.value.startsWith('## <img')`, 'annotation editor with the current text');
  await b.eval(`(() => { const el = ${editor}; el.value = 'Corrected by the operator <b>x</b>'; el.dispatchEvent(new Event('input')); })()`);
  await b.eval(`${editor}.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', ctrlKey: true, bubbles: true, cancelable: true }))`);
  await waitFor(b, `!${row('sentry:FF1')}.querySelector('.ev-editor') && ${note('sentry:FF1')}
    && ${note('sentry:FF1')}.textContent.includes('Corrected by the operator <b>x</b>')`, 'annotation corrected', 15000);
  const shownAnn = JSON.parse(cli(['signal', 'show', 'sentry:FF1', '--json', '--history']));
  assert.ok(shownAnn.annotation.author === 'board' && shownAnn.annotation_versions === 3, JSON.stringify(shownAnn.annotation));
  assert.equal(await b.eval(`${row('sentry:FF1')}.querySelectorAll('b, img').length`), 0, 'annotation as text');

  await b.eval(`${row('sentry:FF1')}.querySelector('[data-act="signal-task"]').click()`);
  await waitFor(b, `${row('sentry:FF1')}.querySelector('[data-state]').dataset.state === 'task'
    && ${row('sentry:FF1')}.querySelector('[data-act="signal-task"]').disabled`, 'linked task', 15000);
  const task = JSON.parse(cli(['find', 'sentry:FF1', '--json']));
  assert.ok(task.state === 'ready' && task.agent === 'sentinel' && task.facts.includes(`- ${day(5)}: 2`), JSON.stringify(task));
  // The click is the go-ahead: the cloud pawn of the task starts at once.
  await waitFor(b, `document.querySelector('[data-flash]').textContent === 'Pawn started'`, 'pawn started note');
  assert.ok(JSON.parse(cli(['locks', '--json'])).some((l) => l.key === String(task.id)), 'the pawn holds the lock of the task');
  assert.equal(await b.eval(`!!document.querySelector('.overlay')`), false, 'no dialog');
  await tabTo(b, 'active');
  await waitFor(b, `document.querySelector('tbody tr[data-id="${task.id}"]')`, 'task in "Open"');
  // Signal with an open task: out of the zone.
  await tabTo(b, 'active');
  await waitFor(b, `${zone} && !${zrow('sentry:FF1')}`, 'a signal with a ready task leaves the zone');
  assert.equal(await b.eval(`window.__pwned === undefined`), true);
  await signalPageChecks(b, url, row);
  await tabTo(b, 'active');
  await taskSignalChecks(b, url, born, lonely);
}

// A question about a signal: its text opens the signal, its dialog names it. Called after
// `signalChecks`, which notes `sentry:FF1`.
async function questionSignalChecks(b) {
  const old = new Date(Date.now() - 30 * 86400e3).toISOString().slice(0, 10);
  cliAs('sentinel', ['signal', 'note', 'sentry:<b>old', '--title', 'Seen long ago', '--day', old]);
  const q1 = cliAs('sentinel', ['ask', '--signal', 'sentry:FF1', '--question', 'Is <i>FF1</i> known?', '--option', 'Yes']).trim();
  const q2 = cliAs('sentinel', ['ask', '--signal', 'sentry:<b>old', '--question', 'And the old one?', '--option', 'Yes', '--detail', 'Context']).trim();
  const cardOf = (q) => `document.querySelector('.decisions .q[data-question="${q}"]')`;
  await waitFor(b, `${cardOf(q1)} && ${cardOf(q2)}`, 'questions about a signal', 15000);

  // spec: questions / Card of a question about a signal / Signal that the page does not list
  const c2 = await b.eval(`(() => { const t = ${cardOf(q2)}.querySelector('.q-text');
    return { text: t.textContent, tag: t.tagName, acts: [...${cardOf(q2)}.querySelectorAll('.q-acts button')].map((x) => x.textContent) }; })()`);
  assert.deepEqual(c2, { text: 'And the old one?', tag: 'SPAN', acts: ['Yes', '…', 'Details'] });

  // spec: questions / Card of a question about a signal / Dialog with a signal
  await b.eval(`${cardOf(q2)}.querySelector('[data-act="question-details"]').click()`);
  await waitFor(b, `document.querySelector('[data-question-modal="${q2}"] [data-question-signal]')`, 'dialog with the signal');
  assert.equal(await b.eval(`document.querySelector('[data-question-modal] [data-question-signal]').textContent`), 'sentry:<b>old');
  await b.eval(`document.querySelector('[data-question-modal] .close').click()`);

  // spec: questions / Card of a question about a signal / Click on the question
  assert.equal(await b.eval(`${cardOf(q1)}.querySelector('.q-text').textContent`), 'Is <i>FF1</i> known?');
  await b.eval(`${cardOf(q1)}.querySelector('.q-text').click()`);
  await waitFor(b, `[...document.querySelectorAll('#signals-panel tbody.focus [data-signal]')].some((el) => el.dataset.signal === 'sentry:FF1')`, 'row of the signal in the tab');
  cli(['unask', q1]);
  cli(['unask', q2]);
  await tabTo(b, 'active');
  await waitFor(b, `!${cardOf(q1)} && !${cardOf(q2)}`, 'questions withdrawn', 15000);
}

// Pages of 50 rows of the "Signals" tab, with 120 signals created by the test; then the zone at 10
// rows without `open_prs_max`, with 16 due signals.
// "Ignore" in the zone "Strongest signals" (two clicks, the row stays on the home), "Unignore" in
// the "Signals" tab (one click), and "Create an epic" on a signal.
async function signalIgnoreEpicChecks(b, url) {
  const day = (n) => new Date(Date.now() - n * 86400e3).toISOString().slice(0, 10);
  // Seen every day of the window: among the strongest rows of the zone.
  for (const n of [0, 1, 2, 3, 4, 5, 6]) {
    cliAs('sentinel', ['signal', 'note', 'sentry:ig1', '--title', 'Ignore me <b>now</b>', '--count', '50', '--day', day(n)]);
    cliAs('sentinel', ['signal', 'note', 'sentry:ep1', '--title', 'Checkout <img src=x onerror="window.__pwned=46"> fails', '--day', day(n)]);
  }
  cliAs('sentinel', ['signal', 'annotate', 'sentry:ep1', '--body', 'Three services are involved.']);
  const muted = (k) => JSON.parse(cli(['signal', 'show', k, '--json'])).state === 'muted';
  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt`, 'page loaded');
  await tabTo(b, 'active');
  const zrow = (k) => `[...document.querySelectorAll('[data-strongest] [data-strong]')].find((el) => el.dataset.strong === '${k}')`;
  const ign = `${zrow('sentry:ig1')}.querySelector('[data-act="mute-signal"]')`;
  await waitFor(b, `${zrow('sentry:ig1')} && ${ign}.textContent === 'Ignore'`, 'Ignore in the zone', 15000);
  await b.eval(`${ign}.click()`);
  await waitFor(b, `${ign}.textContent === 'Confirm?'`, 'Ignore armed in the zone');
  assert.equal(await b.eval(`!!document.getElementById('tasks-panel') && !document.getElementById('signals-panel')`), true,
    'the button does not open the Signals tab');
  assert.equal(muted('sentry:ig1'), false, 'the first click mutes nothing');
  await new Promise((r) => setTimeout(r, 3300));
  assert.equal(await b.eval(`${ign}.textContent`), 'Ignore', 'disarmed after 3 seconds');
  await b.eval(`${ign}.click()`);
  await waitFor(b, `${ign}.textContent === 'Confirm?'`, 'Ignore armed again');
  await b.eval(`${ign}.click()`);
  await waitFor(b, `!${zrow('sentry:ig1')}`, 'an ignored signal leaves the zone', 15000);
  assert.equal(muted('sentry:ig1'), true, 'muted by the second click');
  await tabTo(b, 'signals');
  await b.eval(`(() => { const s = document.querySelector('[data-filter="signal-state"]'); s.value = 'muted'; s.dispatchEvent(new Event('change')); })()`);
  const row = (e) => `document.querySelector('#signals-panel [data-signal="${e}"]')`;
  await waitFor(b, `${row('sentry:ig1')} && ${row('sentry:ig1')}.querySelector('[data-act="unmute-signal"]').textContent === 'Unignore'`, 'Unignore', 15000);
  await b.eval(`${row('sentry:ig1')}.querySelector('[data-act="unmute-signal"]').click()`);
  await waitFor(b, `!${row('sentry:ig1')}`, 'unignored with one click', 15000);
  assert.equal(muted('sentry:ig1'), false);
  // "Create an epic": a manual epic of the operator, its first skipper pass, the signal linked.
  await b.eval(`(() => { const s = document.querySelector('[data-filter="signal-state"]'); s.value = 'due'; s.dispatchEvent(new Event('change')); })()`);
  await waitFor(b, `${row('sentry:ep1')} && ${row('sentry:ep1')}.querySelector('[data-act="signal-epic"]')`, 'epic button', 15000);
  const before = calls().length;
  await b.eval(`${row('sentry:ep1')}.querySelector('[data-act="signal-epic"]').click()`);
  await waitFor(b, `/^Epic \\d+ created: its skipper starts$/.test(document.querySelector('[data-flash]').textContent)`, 'epic created note', 15000);
  const epic = JSON.parse(cli(['find', 'epic:sentry:ep1', '--json']));
  assert.ok(epic.agent === 'skipper' && epic.state === 'proposed' && epic.origin === 'operator' && epic.skipper_mode === 'manual'
    && epic.title.includes('<img src=x'), JSON.stringify(epic));
  for (let i = 0; i < 50 && !calls().some((c) => c.agent === `skipper-${epic.id}`); i++) await new Promise((r) => setTimeout(r, 100));
  assert.ok(calls().length > before && calls().some((c) => c.agent === `skipper-${epic.id}`), 'first skipper pass');
  const shown = JSON.parse(cli(['signal', 'show', 'sentry:ep1', '--json']));
  assert.ok(shown.linked_task === epic.id && shown.state === 'task', JSON.stringify(shown));
  assert.equal(await b.eval(`window.__pwned === undefined`), true);
  await tabTo(b, 'active');
  // The checks of the manual epics start without a manual epic.
  cliAs('cli', ['update', String(epic.id), '--state', 'ignored']);
}

async function signalPageChecks(b, url, row) {
  const day = (n) => new Date(Date.now() - n * 86400e3).toISOString().slice(0, 10);
  // 16 due signals: 10 rows here, and 15 in the check of the slots ("Fifteen slots").
  for (let i = 0; i < 16; i++) {
    for (const n of [0, 1, 2]) cliAs('sentinel', ['signal', 'note', `zone:ff${i}`, '--title', `Zone row ${i}`, '--day', day(n)]);
  }
  for (let i = 0; i < 120; i++) {
    const n = String(i).padStart(3, '0');
    cliAs('sentinel', ['signal', 'note', `bulk:ff${n}`, '--title', `Bulk ${i < 12 ? 'dozen' : 'row'} ${n}`, '--count', String(i + 1)]);
  }
  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt && ${D}.signals.signals.length > 120`, 'bulk signals loaded');
  await tabTo(b, 'active');
  await waitFor(b, `document.querySelectorAll('[data-strongest] [data-strong]').length === 10`, 'zone of 10 rows without open_prs_max');
  await tabTo(b, 'signals');
  await waitFor(b, `document.getElementById('signals-panel')`, '"Signals" tab');
  const pick = (name, v) => b.eval(`(() => { const s = document.querySelector('[data-filter="${name}"]'); s.value = '${v}';
    s.dispatchEvent(new Event('change')); })()`);
  await pick('signal-state', 'weak');
  await b.eval(`${D}.query = 'bulk:ff'`);
  const page = `document.querySelector('#signals-panel [data-signal-page]')`;
  const bulkRows = `[...document.querySelectorAll('#signals-panel [data-signal]')].map((el) => el.dataset.signal)`;
  await waitFor(b, `${page} && ${page}.offsetParent !== null && ${page}.textContent === 'page 1 of 3'
    && document.querySelectorAll('#signals-panel [data-signal]').length === 50`, '120 rows: page 1 of 3');
  const all = await b.eval(`${D}.signalGroups.map((g) => g.id)`);
  assert.equal(all.length, 120);
  await b.eval(`document.querySelector('#signals-panel [data-act="signal-next"]').click()`);
  await waitFor(b, `${page}.textContent === 'page 2 of 3'`, 'second page');
  assert.deepEqual(await b.eval(bulkRows), all.slice(50, 100), 'rows 51 to 100');
  await b.eval(`document.querySelector('#signals-panel [data-act="signal-next"]').click()`);
  await waitFor(b, `${page}.textContent === 'page 3 of 3' && document.querySelectorAll('#signals-panel [data-signal]').length === 20`, 'third page');
  assert.equal(await b.eval(`document.querySelector('#signals-panel [data-act="signal-next"]').disabled`), true);
  await pick('signal-state', 'all');
  await waitFor(b, `${page}.textContent === 'page 1 of 3'`, 'a change of the filter returns to the first page');
  await b.eval(`${D}.query = 'dozen'`);
  await waitFor(b, `document.querySelectorAll('#signals-panel [data-signal]').length === 12 && ${page}.offsetParent === null`, 'few rows: no page control');
  await b.eval(`${D}.query = ''`);
  await pick('signal-state', 'due');
  await tabTo(b, 'active');
}

// Tab "Signals (N)" of the modal of a task, next to its history.
async function taskSignalChecks(b, url, born, lonely) {
  await b.navigate(url + '#task=' + born);
  const tab = (t) => `document.querySelector('.modal [data-modal-tab="${t}"]')`;
  await waitFor(b, `${tab('signals')} && ${tab('signals')}.textContent === 'Signals (1)'`, 'tab of the signals of the task');
  assert.equal(await b.eval(`${tab('history')}.getAttribute('aria-selected')`), 'true', 'the history first');
  await b.eval(`${tab('signals')}.click()`);
  const sig = `document.querySelector('.modal [data-task-signals] [data-task-signal="sentry:ff7"]')`;
  await waitFor(b, `${sig}`, 'row of the signal in the modal');
  const m = await b.eval(`(() => ({ on: ${sig}.querySelectorAll('.strip span.on').length, strength: ${sig}.querySelector('[data-strength]').textContent,
    want: String(${D}.signals.signals.find((v) => v.fingerprint === 'sentry:ff7').strength), text: ${sig}.textContent,
    imgs: document.querySelectorAll('.modal [data-task-signals] img').length, history: !!document.querySelector('.modal [data-history-filter]') }))()`);
  assert.ok(m.on === 5 && m.strength === m.want && Number(m.strength) > 0 && m.text.includes('<img src=x') && m.imgs === 0 && !m.history,
    JSON.stringify(m));
  await b.screenshot(path.join(OUT, 'task-signals.png'));
  await b.eval(`${tab('history')}.click()`);
  await waitFor(b, `document.querySelector('.modal [data-history-filter]') && document.querySelector('.modal [data-history-count]')
    && !document.querySelector('.modal [data-task-signals]')`, 'back to the history');
  await b.navigate(url + '#task=' + lonely);
  await waitFor(b, `${tab('signals')} && ${tab('signals')}.textContent === 'Signals (0)'`, 'task without a signal');
  await b.eval(`${tab('signals')}.click()`);
  await waitFor(b, `document.querySelector('.modal [data-task-signals]') && document.querySelector('.modal [data-task-signals]').textContent.includes('No linked signal.')`,
    'no linked signal');
  await b.eval(`document.querySelector('.modal .close').click()`);
  assert.equal(await b.eval(`window.__pwned === undefined`), true);
}

const KINDS = `[...document.querySelectorAll('[data-schedule-kind] option')].map((o) => o.value)`;
// Change `edit-schedule`: the modal of a schedule, opened by its row or by its target.
async function scheduleEditChecks(b, { list, row, three, seven }) {
  const modal = `document.querySelector('[data-schedule-modal]')`;
  const field = (name) => `${modal}.querySelector('[data-schedule-edit-${name}]')`;
  const type = (name, v) => b.eval(`(() => { const x = ${field(name)}; x.value = ${JSON.stringify(v)}; x.dispatchEvent(new Event('input')); })()`);
  const save = () => b.eval(`${modal}.querySelector('[data-act="schedule-save"]').click()`);
  const of = (n) => list().find((x) => x.id === n);
  const openRow = async (n) => {
    await b.eval(`${row(n)}.querySelector('[data-schedule-reason]').click()`);
    await waitFor(b, `${modal} && ${modal}.dataset.scheduleModal === '${n}'`, 'modal of the schedule');
  };
  const closed = (what) => waitFor(b, `!${modal}`, what, 15000);
  const was = of(three);

  // The switch of the row opened no modal; a click beside a button, in the same cell, neither.
  assert.equal(await b.eval(`!!${modal}`), false, 'the switch opens no modal');
  await b.eval(`${row(three)}.querySelector('.c-act').click()`);
  await b.eval('window.__quiet()');
  assert.equal(await b.eval(`!!${modal}`), false, 'the actions cell opens no modal');

  // By the keyboard: the target is a button. Its text is no field; the cron has the focus.
  assert.equal(await b.eval(`(() => { const x = ${row(three)}.querySelector('[data-act="schedule-open"]'); x.focus();
    return document.activeElement === x && x.tagName; })()`), 'BUTTON');
  await b.eval(`document.activeElement.click()`);
  await waitFor(b, modal, 'modal by the target');
  const m = await b.eval(`({ target: ${modal}.querySelector('[data-schedule-edit-target]').textContent, cron: ${field('cron')}.value,
    reason: ${field('reason')}.value, inputs: ${modal}.querySelectorAll('input, select, textarea').length,
    focus: document.activeElement === ${field('cron')} })`);
  assert.deepEqual(m, { target: 'resident captain', cron: '0 9-17/2 * * 1-5', reason: 'rhythm of the captain', inputs: 4, focus: true });

  // "Refusal": the message of the engine, the typed values stay.
  await type('cron', '0 9 * * mon');
  await type('reason', 'typed');
  await save();
  await waitFor(b, `${field('error')}.textContent.includes('day of week')`, 'refusal in the modal', 15000);
  // "Refresh while the modal is open": the row changes, the fields do not.
  cliAs('cli', ['schedule', 'disable', String(three)]);
  await b.eval(`${D}.loadSchedules()`);
  await waitFor(b, `${row(three)}.dataset.enabled === 'false'`, 'row refreshed', 15000);
  assert.deepEqual(await b.eval(`[${field('cron')}.value, ${field('reason')}.value]`), ['0 9 * * mon', 'typed']);
  await b.screenshot(path.join(OUT, 'schedule-modal.png'));
  cliAs('cli', ['schedule', 'enable', String(three)]);

  // Escape, "✕" and a click outside write nothing.
  await b.eval(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))`);
  await closed('closed by Escape');
  for (const sel of [`${modal}.querySelector('.close')`, `${modal}.parentElement`]) {
    await openRow(three);
    await type('reason', 'lost');
    await b.eval(`${sel}.click()`);
    await closed('closed without a write');
  }
  assert.deepEqual(of(three), was);

  // "Cron changed": the row shows the cron, its words and its next run.
  await openRow(three);
  assert.equal(await b.eval(`${field('error')}.textContent`), '', 'no refusal left');
  await type('cron', '0 10 * * 1-5');
  await save();
  await closed('saved');
  await waitFor(b, `${row(three)}.querySelector('[data-schedule-rule] code').textContent === '0 10 * * 1-5'`, 'new cron in the row', 15000);
  assert.equal(await b.eval(`${row(three)}.querySelector('[data-schedule-words]').textContent`), 'Monday to Friday, at 10:00');
  assert.match(await b.eval(`${row(three)}.querySelector('[data-schedule-next]').textContent`), /10:00$/);
  assert.deepEqual([of(three).author, of(three).reason], [was.author, was.reason]);

  // A one-shot schedule whose date is past and has seconds: only the reason leaves.
  const board = new DatabaseSync(path.join(APP, 'board.db'));
  const at = of(seven).at;
  board.prepare('UPDATE schedules SET at = ?, enabled = 0 WHERE id = ?').run('2026-01-05T09:00:42Z', seven);
  await b.eval(`${D}.loadSchedules()`);
  await waitFor(b, `${row(seven)}.dataset.enabled === 'false'`, 'date past', 15000);
  await openRow(seven);
  assert.match(await b.eval(`${field('at')}.value`), /^2026-01-05T\d\d:00/);
  await type('reason', 'measure again');
  await save();
  await closed('reason saved');
  assert.deepEqual([of(seven).reason, of(seven).at], ['measure again', '2026-01-05T09:00:42Z']);
  board.prepare(`UPDATE schedules SET at = ?, enabled = 1, reason = 'measure of the collect' WHERE id = ?`).run(at, seven);
  board.close();

  // Another date, then the switch from "Once" to "Cron" and back keeps the typed date.
  await b.eval(`${D}.loadSchedules()`);
  await waitFor(b, `${row(seven)}.dataset.enabled === 'true'`, 'date to come', 15000);
  await openRow(seven);
  const next = (await b.eval(`${field('at')}.value`)).slice(0, 11) + '09:30';
  await type('at', next);
  const rule = (v) => b.eval(`${modal}.querySelector('input[type=radio][value=${v}]').click()`);
  await rule('cron');
  await waitFor(b, `${field('cron')}.value === ''`, 'field of the cron');
  await rule('at');
  await waitFor(b, `${field('at')}`, 'field of the date');
  await save();
  await closed('date saved');
  assert.equal(of(seven).at, new Date(next).toISOString().slice(0, 19) + 'Z');
  assert.equal(of(seven).cron, null);
}

// Change `model-choice`: the model of a schedule in the form, in the modal and in the row.
async function scheduleModelChecks(b, { list, row, three, five }) {
  const modal = `document.querySelector('[data-schedule-modal]')`;
  const field = `${modal}.querySelector('[data-schedule-edit-model]')`;
  const form = `document.querySelector('[data-form="schedule"]')`;
  const input = `${form}.querySelector('[data-schedule-model-input]')`;
  const names = (sel) => b.eval(`[...${sel}.options].map((o) => o.value)`);
  const pick = (sel, v) => b.eval(`(() => { const x = ${sel}; x.value = ${JSON.stringify(v)}; x.dispatchEvent(new Event('change')); })()`);
  const of = (n) => list().find((x) => x.id === n);
  const openRow = async (n) => {
    await b.eval(`${row(n)}.querySelector('[data-schedule-reason]').click()`);
    await waitFor(b, `${modal} && ${modal}.dataset.scheduleModal === '${n}'`, 'modal of the schedule');
  };
  const save = async () => {
    await b.eval(`${modal}.querySelector('[data-act="schedule-save"]').click()`);
    await waitFor(b, `!${modal}`, 'saved', 15000);
  };
  const shown = `${row(three)}.querySelector('[data-schedule-model]')`;

  // Without `models`: no choice.
  assert.equal(await b.eval(`!!${input}`), false, 'no model declared: no choice in the form');
  setHarness({ ...HARNESS, models: { default: ['--model', 'm-1'], strong: ['--model', 'm-2'] } });
  await b.eval(`${D}.loadSchedules()`);
  await waitFor(b, input, 'choice in the form', 15000);
  assert.deepEqual(await names(input), ['', 'default', 'strong']);

  // "Model chosen in the modal", the choice of the agent first; the rule does not leave.
  await openRow(three);
  assert.deepEqual([await names(field), await b.eval(`${field}.value`)], [['', 'default', 'strong'], '']);
  await pick(field, 'strong');
  await b.screenshot(path.join(OUT, 'schedule-model-modal.png'));
  const cron = of(three).cron;
  await save();
  await waitFor(b, `${shown} && ${shown}.textContent === 'strong'`, 'model in the row', 15000);
  assert.deepEqual([of(three).model, of(three).cron], ['strong', cron]);

  // A name that left the harness stays chosen, and the first choice clears it.
  setHarness({ ...HARNESS, models: { default: ['--model', 'm-1'] } });
  await b.eval(`${D}.loadSchedules()`);
  await waitFor(b, `${input}.options.length === 2`, 'one name left', 15000);
  await openRow(three);
  assert.deepEqual([await names(field), await b.eval(`${field}.value`)], [['', 'default', 'strong'], 'strong']);
  await pick(field, '');
  await save();
  await waitFor(b, `!${shown}`, 'no model in the row', 15000);
  assert.equal(of(three).model, null);

  // A job has no choice, in the modal and in the form.
  await openRow(five);
  assert.equal(await b.eval(`!!${field}`), false, 'no model for a job');
  await b.eval(`${modal}.querySelector('.close').click()`);
  await waitFor(b, `!${modal}`, 'closed');
  await pick(`${form}.querySelector('[data-schedule-kind]')`, 'job');
  await waitFor(b, `!${input}`, 'no choice for a job in the form');
  // "Collector": its kind enters the form when a source is declared.
  const collectors = path.join(APP, 'collectors');
  const had = fs.existsSync(collectors);
  const source = path.join(collectors, 'zz-model.json');
  fs.mkdirSync(collectors, { recursive: true });
  fs.writeFileSync(source, JSON.stringify({ argv: ['true'], author: 'sentinel' }));
  await b.eval(`${D}.loadSchedules()`);
  await waitFor(b, `${KINDS}.includes('collector')`, 'kind collector', 15000);
  await pick(`${form}.querySelector('[data-schedule-kind]')`, 'collector');
  await waitFor(b, `${D}.scheduleForm.kind === 'collector'`, 'collector chosen');
  await b.eval('window.__quiet()');
  assert.equal(await b.eval(`!!${input}`), false, 'no choice for a collector');
  if (had) fs.unlinkSync(source); else fs.rmSync(collectors, { recursive: true });

  // The form creates a schedule with a model.
  await b.eval(`${D}.loadSchedules()`);
  await waitFor(b, `!${KINDS}.includes('collector')`, 'no source left', 15000);
  await pick(`${form}.querySelector('[data-schedule-kind]')`, 'resident');
  await waitFor(b, `${input} && [...${form}.querySelector('[data-schedule-name]').options].some((o) => o.value === 'captain')`, 'residents');
  await pick(`${form}.querySelector('[data-schedule-name]')`, 'captain');
  await pick(input, 'default');
  await b.eval(`(() => { const x = ${form}.querySelector('[data-schedule-cron]'); x.value = '15 6 * * *'; x.dispatchEvent(new Event('input')); })()`);
  await b.eval(`${form}.scrollIntoView()`);
  await b.screenshot(path.join(OUT, 'schedule-model-form.png'));
  await b.eval(`${form}.querySelector('[data-act="schedule-add"]').click()`);
  await waitFor(b, `[...document.querySelectorAll('#schedules-panel [data-schedule-model]')].some((x) => x.textContent === 'default')`, 'created with its model', 15000);
  const made = list().find((x) => x.cron === '15 6 * * *');
  assert.equal(made.model, 'default');
  assert.equal(await b.eval(`${input}.value`), '', 'the form forgets the model');
  cliAs('cli', ['schedule', 'rm', String(made.id)]);
  setHarness(HARNESS);
  await b.eval(`${D}.loadSchedules()`);
  await waitFor(b, `!${input} && !${row(made.id)}`, 'harness without a model', 15000);
}

// Change `schedules`: the "Schedules" tab (rows, words of a cron, last result, switch, "Run now",
// "Remove" in two clicks, the form and its refusal, text as data), and the planned wakes of the
// "Activity & events" tab.
async function scheduleChecks(b, url) {
  const db = new DatabaseSync(path.join(APP, 'board.db'));
  const list = () => JSON.parse(cliAs('cli', ['schedule', 'list', '--all', '--json']));
  const three = Number(cliAs('cli', ['schedule', 'add', '--resident', 'captain', '--cron', '0 9-17/2 * * 1-5',
    '--reason', 'rhythm of the captain']).trim());
  const five = Number(cliAs('cli', ['schedule', 'add', '--job', 'sweep', '--cron', '0 8 * * *',
    '--reason', '<img src=x onerror="window.__pwned=50">']).trim());
  db.prepare(`UPDATE schedules SET last_fired_at = ?, last_result = 'failed', last_detail = 'exit code 1' WHERE id = ?`)
    .run(new Date().toISOString().slice(0, 19) + 'Z', five);
  const epic = autoEpic('Come back later', '⏰');
  const tomorrow = new Date(Date.now() + 86400e3);
  tomorrow.setHours(9, 0, 0, 0);
  const pad = (n) => String(n).padStart(2, '0');
  const local = `${tomorrow.getFullYear()}-${pad(tomorrow.getMonth() + 1)}-${pad(tomorrow.getDate())}T09:00`;
  // "Former result": a `skipped` of a former version.
  db.prepare(`UPDATE schedules SET last_fired_at = ?, last_result = 'skipped', last_detail = 'missed run' WHERE id = ?`)
    .run(new Date().toISOString().slice(0, 19) + 'Z', three);
  const seven = Number(cliAs(`skipper-${epic}`, ['schedule', 'add', '--skipper', epic, '--at', local, '--reason', 'measure of the collect']).trim());
  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt`, 'page loaded');
  await tabTo(b, 'activity');
  assert.equal(await b.eval(`!!document.getElementById('schedules-panel')`), false, 'panel absent from the DOM');
  await tabTo(b, 'schedules');
  const row = (n) => `document.querySelector('#schedules-panel tr[data-schedule="${n}"]')`;
  await waitFor(b, `${row(three)} && ${row(five)} && ${row(seven)}`, 'rows of the schedules');

  // "Recurring schedule of a resident": the icon of the captain, the cron, its words, the next run.
  const r3 = await b.eval(`(() => { const x = ${row(three)}; return { target: x.querySelector('[data-schedule-target]').textContent,
    rule: x.querySelector('[data-schedule-rule] code').textContent, words: x.querySelector('[data-schedule-words]').textContent,
    next: x.querySelector('[data-schedule-next]').textContent, enabled: x.dataset.enabled }; })()`);
  assert.ok(r3.target.includes('👑') && r3.target.includes('resident captain'), JSON.stringify(r3));
  assert.equal(r3.rule, '0 9-17/2 * * 1-5');
  assert.equal(r3.words, 'Monday to Friday, at 09:00, 11:00, 13:00, 15:00, 17:00');
  assert.ok(/\d\d:00/.test(r3.next) && r3.enabled === 'true', JSON.stringify(r3));

  // "Last run failed": the failure and its detail. "Reason with markup": text only.
  const r5 = await b.eval(`(() => { const x = ${row(five)}; return { result: x.querySelector('[data-result]').dataset.result,
    detail: x.querySelector('[data-schedule-detail]').textContent, reason: x.querySelector('[data-schedule-reason]').textContent,
    target: x.querySelector('[data-schedule-target]').textContent }; })()`);
  assert.deepEqual([r5.result, r5.detail], ['failed', 'exit code 1']);
  assert.deepEqual(await b.eval(`[...${row(three)}.querySelectorAll('[data-result], [data-schedule-detail]')].map((x) => x.textContent)`),
    ['skipped', 'missed run']);
  assert.equal(r5.reason, '<img src=x onerror="window.__pwned=50">');
  assert.ok(r5.target.includes('job sweep'), r5.target);
  assert.equal(await b.eval(`window.__pwned === undefined && document.querySelectorAll('#schedules-panel img').length === 0`), true);
  // The one-shot schedule of the skipper: its date, no cron.
  const r7 = await b.eval(`${row(seven)}.querySelector('[data-schedule-target]').textContent`);
  assert.ok(r7.includes('skipper ' + epic) && r7.includes('Come back later'), r7);
  await b.screenshot(path.join(OUT, 'schedules-tab.png'));

  // The switch disables, then enables.
  await b.eval(`${row(three)}.querySelector('[data-act="schedule-toggle"]').click()`);
  await waitFor(b, `${row(three)} && ${row(three)}.dataset.enabled === 'false'`, 'disabled', 15000);
  assert.equal(list().find((x) => x.id === three).enabled, false);
  assert.equal(await b.eval(`${row(three)}.querySelector('[data-schedule-next]').textContent`), 'disabled');
  await b.eval(`${row(three)}.querySelector('[data-act="schedule-toggle"]').click()`);
  await waitFor(b, `${row(three)} && ${row(three)}.dataset.enabled === 'true'`, 'enabled', 15000);

  await scheduleEditChecks(b, { list, row, three, seven });
  await scheduleModelChecks(b, { list, row, three, five });

  // "Run now" on the job: it starts, the rule stays.
  await b.eval(`${row(five)}.querySelector('[data-act="schedule-run"]').click()`);
  await waitFor(b, `${row(five)}.querySelector('[data-result]').dataset.result === 'fired'`, 'run now', 15000);
  assert.equal(list().find((x) => x.id === five).cron, '0 8 * * *');

  // "Remove in two clicks".
  const rm = `${row(five)}.querySelector('[data-act="schedule-remove"]')`;
  await b.eval(`${rm}.click()`);
  await waitFor(b, `${rm}.textContent === 'Confirm?' && ${rm}.hasAttribute('data-armed')`, 'armed');
  assert.ok(list().some((x) => x.id === five), 'the schedule 5 still exists');
  await b.eval(`${rm}.click()`);
  await waitFor(b, `!${row(five)}`, 'removed', 15000);
  assert.ok(!list().some((x) => x.id === five));

  // "Job declared": the kind has a name. "Job chosen in the list": the names of the config, no field
  // for a command.
  assert.deepEqual(await b.eval(KINDS), ['resident', 'skipper', 'job'], 'no collector declared');
  const set = (sel, v, ev) => b.eval(`(() => { const x = document.querySelector('[data-form="schedule"] ${sel}'); x.value = ${JSON.stringify(v)};
    x.dispatchEvent(new Event('${ev}')); })()`);
  await set('[data-schedule-kind]', 'job', 'change');
  await waitFor(b, `[...document.querySelectorAll('[data-form="schedule"] [data-schedule-name] option')].map((o) => o.value).join(',') === ',sweep'`, 'job names');
  assert.equal(await b.eval(`document.querySelectorAll('[data-form="schedule"] textarea, [data-form="schedule"] [name="argv"]').length`), 0, 'no command');
  // "Cron that does not parse": the message of the engine, nothing created.
  await set('[data-schedule-kind]', 'resident', 'change');
  await waitFor(b, `[...document.querySelectorAll('[data-form="schedule"] [data-schedule-name] option')].some((o) => o.value === 'captain')`, 'residents');
  await set('[data-schedule-name]', 'captain', 'change');
  await set('[data-schedule-cron]', '0 9 * * mon', 'input');
  const before = list().length;
  await b.eval(`document.querySelector('[data-act="schedule-add"]').click()`);
  await waitFor(b, `document.querySelector('[data-schedule-error]').textContent.includes('day of week')`, 'refusal shown', 15000);
  assert.equal(list().length, before, 'nothing created');
  await set('[data-schedule-cron]', '30 7 * * *', 'input');
  await b.eval(`document.querySelector('[data-act="schedule-add"]').click()`);
  await waitFor(b, `[...document.querySelectorAll('#schedules-panel [data-schedule-words]')].some((x) => x.textContent === 'every day, at 07:30')`, 'created', 15000);
  const made = list().find((x) => x.cron === '30 7 * * *');
  assert.ok(made && made.author === 'board', JSON.stringify(made));

  // "Skipper that asked to come back": the "Waiting" block of the "Activity & events" tab.
  await tabTo(b, 'activity');
  const planned = `document.querySelector('#wakes-panel [data-wakes-waiting] [data-planned="${seven}"]')`;
  await waitFor(b, planned, 'planned wake', 15000);
  const p7 = await b.eval(`(() => { const x = ${planned}; return { agent: x.dataset.agent, hold: x.querySelector('[data-hold]').textContent,
    reason: x.querySelector('[data-planned-reason]').textContent, text: x.textContent,
    at: x.querySelector('.wake-at').textContent, title: x.querySelector('.wake-at').title }; })()`);
  assert.match(p7.at, /^\d\d\/\d\d$/, 'another day shows its date, not its hour');
  assert.ok(p7.title.includes('09:30'), p7.title);
  const clocks = await b.eval(`(() => { const d = document.querySelector('[x-data]')._x_dataStack[0]; const now = new Date();
    const noon = (n) => new Date(now.getFullYear(), now.getMonth(), now.getDate() + n, 12, 30).toISOString();
    return [d.clockOrDay(noon(0)), d.clockOrDay(noon(-1)), d.clockOrDay('')]; })()`);
  assert.equal(clocks[0], '12:30', 'today shows the hour');
  assert.match(clocks[1], /^\d\d\/\d\d$/, 'yesterday shows its date');
  assert.equal(clocks[2], '');
  assert.equal(p7.agent, 'skipper-' + epic);
  assert.ok(p7.hold.startsWith('planned for ') && p7.hold.includes('09:30'), p7.hold);
  assert.equal(p7.reason, 'measure of the collect');
  assert.ok(p7.text.includes('#' + epic), p7.text);
  assert.equal(await b.eval(`document.querySelectorAll('#wakes-panel [data-planned]').length`), 1, 'a recurring schedule is not listed');

  for (const x of list()) cliAs('cli', ['schedule', 'rm', String(x.id)]);

  // "No job declared": a server whose config has no key `jobs`.
  const cfgPath = path.join(APP, 'config.json');
  const cfg = fs.readFileSync(cfgPath, 'utf8');
  fs.writeFileSync(cfgPath, JSON.stringify({ ...JSON.parse(cfg), jobs: undefined }));
  const second = await startServer();
  try {
    await b.navigate(second.url);
    await waitFor(b, `${D}.loadedAt`, 'page without a job');
    await tabTo(b, 'schedules');
    await waitFor(b, `${KINDS}.length`, 'target kinds');
    assert.deepEqual(await b.eval(KINDS), ['resident', 'skipper'], 'no job declared');
  } finally {
    second.srv.kill();
    fs.writeFileSync(cfgPath, cfg);
  }
  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt`, 'page of the first server');
  cliAs('cli', ['update', epic, '--state', 'ignored']);
  await tabTo(b, 'active');
}

// "Memory" tab: built only when active, one row per current entry, stale mark, filters, unfold
// with history, edit and remove by the operator, hostile text inert.
async function memoryChecks(b, url) {
  cliAs('lookout', ['memory', 'set', 'note-issues', '--body', 'One issue per module.']);
  cliAs('lookout', ['memory', 'set', 'note-issues', '--body',
    '<img src=x onerror="window.__pwned=50"> One issue per repo.\n<script>window.__pwned=51</script> details']);
  cliAs('lookout', ['memory', 'set', 'old-rule', '--body', 'Written long ago.', '--now', '2020-01-01T00:00:00Z']);
  cliAs('reviewer', ['memory', 'set', 'review-hours', '--body', 'Reviews after 14:00.', '--expires', '30d']);
  cliAs('reviewer', ['memory', 'set', 'gone', '--body', 'removed']);
  cliAs('reviewer', ['memory', 'rm', 'gone']);
  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt && ${D}.memory.length === 3`, 'memory loaded');
  await tabTo(b, 'active');
  await waitFor(b, `document.getElementById('tasks-panel')`, 'task table');
  assert.equal(await b.eval(`!!document.getElementById('memory-panel')`), false, 'memory panel absent from the DOM');
  await tabTo(b, 'activity');
  assert.equal(await b.eval(`!!document.getElementById('memory-panel')`), false, 'memory panel absent from another tab');
  assert.equal(await b.eval(`document.getElementById('tab-memory').textContent`), 'Memory (3)', 'tab count');
  await tabTo(b, 'memory');
  const mrow = (k) => `document.querySelector('#memory-panel [data-memory="${k}"]')`;
  await waitFor(b, `${mrow('lookout/note-issues')} && !document.getElementById('tasks-panel') && !document.getElementById('signals-panel')`, 'memory rows');
  const keys = await b.eval(`[...document.querySelectorAll('#memory-panel [data-memory]')].map((r) => r.dataset.memory)`);
  assert.deepEqual(keys, ['lookout/old-rule', 'lookout/note-issues', 'reviewer/review-hours'], 'stale first in its agent, removed entry absent');
  const r = await b.eval(`(() => { const el = ${mrow('lookout/note-issues')};
    return { text: el.textContent, imgs: el.querySelectorAll('img').length, icon: el.querySelector('.c-ico').textContent,
      body: !!el.querySelector('[data-memory-body]') }; })()`);
  assert.ok(r.text.includes('<img src=x') && !r.text.includes('details') && r.imgs === 0 && r.icon === '🔭' && !r.body, JSON.stringify(r));
  assert.ok(await b.eval(`!!${mrow('lookout/old-rule')}.querySelector('[data-stale]')`), 'stale mark');
  assert.ok((await b.eval(`${mrow('reviewer/review-hours')}.querySelector('[data-memory-mark]').textContent`)).includes('expires'), 'expiry');
  await b.screenshot(path.join(OUT, 'memory.png'));

  await b.eval(`(() => { const s = document.querySelector('[data-filter="agent"]'); s.value = 'reviewer'; s.dispatchEvent(new Event('change')); })()`);
  await waitFor(b, `document.querySelectorAll('#memory-panel [data-memory]').length === 1 && ${mrow('reviewer/review-hours')}`, 'filter by agent');
  await b.eval(`(() => { const s = document.querySelector('[data-filter="agent"]'); s.value = ''; s.dispatchEvent(new Event('change')); })()`);
  await b.eval(`${D}.query = 'long ago'`);
  await waitFor(b, `document.querySelectorAll('#memory-panel [data-memory]').length === 1 && ${mrow('lookout/old-rule')}`, 'text filter');
  await b.eval(`${D}.query = ''`);
  await waitFor(b, `document.querySelectorAll('#memory-panel [data-memory]').length === 3`, 'filters removed');

  await b.eval(`${mrow('lookout/note-issues')}.querySelector('[data-act="memory-toggle"]').click()`);
  await waitFor(b, `${mrow('lookout/note-issues')}.querySelector('[data-memory-body]')`, 'entry unfolded');
  const full = await b.eval(`(() => { const d = ${mrow('lookout/note-issues')}.querySelector('[data-memory-body]');
    return { text: d.textContent, versions: d.querySelectorAll('[data-memory-version]').length, imgs: d.querySelectorAll('img').length,
      scripts: d.querySelectorAll('script').length }; })()`);
  assert.ok(full.text.includes('details') && full.text.includes('One issue per module.') && full.versions === 1
    && full.imgs === 0 && full.scripts === 0, JSON.stringify(full));

  await b.eval(`${mrow('lookout/note-issues')}.querySelector('[data-act="memory-edit"]').click()`);
  const editor = `${mrow('lookout/note-issues')}.querySelector('.ev-editor textarea')`;
  await waitFor(b, `${editor} && ${editor}.value.includes('One issue per repo.')`, 'memory editor');
  await b.eval(`(() => { const el = ${editor}; el.value = 'Operator: one issue per team <b>x</b>'; el.dispatchEvent(new Event('input')); })()`);
  await b.eval(`${editor}.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', ctrlKey: true, bubbles: true, cancelable: true }))`);
  await waitFor(b, `!${mrow('lookout/note-issues')}.querySelector('.ev-editor')
    && ${mrow('lookout/note-issues')}.textContent.includes('Operator: one issue per team <b>x</b>')`, 'memory corrected', 15000);
  assert.equal(cliAs('reviewer', ['memory', 'get', 'note-issues', '--agent', 'lookout']).trim(), 'Operator: one issue per team <b>x</b>');
  const got = JSON.parse(cli(['memory', 'get', 'note-issues', '--agent', 'lookout', '--json']));
  assert.equal(got.author, 'board');
  assert.equal(await b.eval(`${mrow('lookout/note-issues')}.querySelectorAll('b, img').length`), 0, 'memory as text');

  await b.eval(`${mrow('lookout/old-rule')}.querySelector('[data-act="memory-remove"]').click()`);
  await waitFor(b, `!${mrow('lookout/old-rule')} && document.getElementById('tab-memory').textContent === 'Memory (2)'`, 'entry removed', 15000);
  assert.ok(cli(['memory', 'history', 'old-rule', '--agent', 'lookout']).includes('(removed)'));
  await tabTo(b, 'active');
  assert.equal(await b.eval(`window.__pwned === undefined`), true);
}

// A third-party site (other origin) tries to read the board and launch an agent.
// Change `queued-wakes-tab`: 👊 and 👅 queue a wake; the "Activity & events" tab shows the queue and the past
// ticks, without a time of the future.
async function wakesChecks(b, url) {
  const db = new DatabaseSync(path.join(APP, 'board.db'));
  // The request of the action checks waits on a merged task: the tick would drop it.
  db.prepare(`DELETE FROM wakes WHERE kind IN ('unblock-asked', 'review-asked')`).run();
  const mk = (fp, title, pr) => Number(cli(['add', '--fingerprint', fp, '--title', title, '--agent', 'sentinel',
    '--complexity', 'easy', '--state', 'in-review', '--pr', pr]).trim());
  const t40 = mk('wakes:40', 'fix: export of task 40', 'https://github.com/acme/app/pull/8840');
  const hostile = mk('wakes:hostile', '<img src=x onerror="window.__pwned=40">', 'https://github.com/acme/app/pull/8841');
  const pending = () => JSON.parse(cli(['wakes', '--json'])).length;
  const tabText = `document.getElementById('tab-activity').textContent`;
  const btn = (act) => `document.querySelector('tbody tr[data-id="${t40}"] [data-row-acts] [data-act="${act}"]')`;
  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt`, 'page loaded');
  await tabTo(b, 'active');
  await waitFor(b, `${btn('unblock')}`, 'task 40 in review');
  // "Another tab active": no panel, no read of the route, the count on the tab.
  await b.eval(`(() => { window.__wakeReads = 0; const f = window.fetch; window.fetch = (...a) => {
    if (String(a[0]).includes('api/wakes')) window.__wakeReads++; return f(...a); }; })()`);
  await b.eval(`${D}.load(true)`);
  assert.equal(await b.eval(`!!document.getElementById('wakes-panel')`), false, 'panel absent from the DOM');
  await tabTo(b, 'results');
  await b.eval(`${D}.load(true)`);
  assert.equal(await b.eval(`!!document.getElementById('wakes-panel')`), false, 'panel absent from "Results"');
  assert.equal(await b.eval(`window.__wakeReads`), 0, 'no read of /api/wakes');
  const n = pending();
  assert.equal(await b.eval(tabText), `Activity & events (${n})`, 'tab count');
  await tabTo(b, 'active');

  // "Timer stopped", "Request waiting": no tick ran in this root.
  await b.eval(`${btn('unblock')}.click()`);
  await waitFor(b, `${btn('unblock')}.dataset.queued !== undefined && ${btn('unblock')}.disabled`, '👊 queued');
  const flash = await b.eval(`document.querySelector('[data-flash]').textContent`);
  assert.ok(flash.startsWith('Queued') && flash.includes('timer is stopped') && flash.includes('csb-tick.timer') && flash.includes('csb tick'), flash);
  assert.equal(await b.eval(`${btn('review')}.disabled || ${btn('review')}.dataset.queued !== undefined`), false, '👅 stays active');
  const tip = await b.eval(`${btn('unblock')}.parentElement.title + ' ' + ${btn('unblock')}.textContent`);
  assert.ok(tip.includes('Queued') && !/\d\d:\d\d/.test(tip), tip);
  await tabTo(b, 'activity');
  await waitFor(b, `${tabText} === 'Activity & events (${n + 1})'`, 'count + 1');
  assert.equal(calls().filter((x) => x.agent === 'unblocker-watch').length, 0, 'no session at the click');

  // The tab: the "Waiting" block, the warning of the stopped timer.
  await tabTo(b, 'activity');
  await waitFor(b, `document.querySelector('#wakes-panel [data-wakes-waiting]') && ${D}.wakesData`, 'tab open');
  assert.ok(await b.eval(`window.__wakeReads > 0`), 'read at the opening');
  const row = (sel) => `document.querySelector('#wakes-panel [data-wakes-waiting] ${sel}')`;
  const asked = `[data-kind="unblock-asked"][data-agent="unblocker"]`;
  await waitFor(b, `${row(asked)}`, 'row of the request');
  assert.ok(await b.eval(`${row(asked)}.hasAttribute('data-asked') && !!${row(asked)}.querySelector('[data-wake-cancel]')`), 'asked row with a cancel');
  assert.ok(await b.eval(`${row(asked)}.textContent.includes('#${t40} fix: export of task 40')`), 'task id and title');
  const late = await b.eval(`document.querySelector('[data-tick-late]').textContent`);
  assert.ok(late.includes('stopped') && late.includes('No tick ran yet') && late.includes('csb-tick.timer') && late.includes('csb tick'), late);
  assert.equal(await b.eval(`!!document.querySelector('[data-next-tick]')`), false);
  // "Timer running": a tick wrote its start time a minute ago.
  fs.mkdirSync(path.join(APP, 'runs'), { recursive: true });
  fs.writeFileSync(path.join(APP, 'runs', 'tick.lock'), new Date(Date.now() - 60e3).toISOString().slice(0, 19) + 'Z\n');
  await waitFor(b, `document.querySelector('[data-next-tick]') && document.querySelector('[data-next-tick]').textContent === 'Next tick: within 2 min'`, 'next tick', 15000);
  assert.equal(await b.eval(`!!document.querySelector('[data-tick-late]')`), false);

  // "Click held by the interval", "Agent running", "No time of the future".
  cli(['pass', 'unblocker-watch', '--summary', 'Scheduled pass', '--session', '223e4567-e89b-42d3-a456-426614174000']);
  await waitFor(b, `${row(asked)}.querySelector('[data-hold="interval"]')`, 'hold interval', 15000);
  assert.equal(await b.eval(`${row(asked)}.querySelector('[data-hold]').textContent`), 'held: interval');
  const times = (await b.eval(`${row(asked)}.textContent`)).match(/\d\d:\d\d/g);
  assert.equal(times.length, 1, 'the time of the event only: ' + times);
  assert.equal(await b.eval(`document.querySelectorAll('#wakes-panel progress, #wakes-panel [data-countdown]').length`), 0, 'no countdown');
  // "Request held by the interval", "Click on ▶": one click lifts the interval of every row of the
  // agent (the request and the answers of the former checks), launches nothing, keeps the request.
  const ofUnblocker = `[...document.querySelectorAll('[data-wakes-waiting] [data-wake][data-agent="unblocker"]')]`;
  const rows = await b.eval(`${ofUnblocker}.map((x) => ({ asked: 'asked' in x.dataset, hold: !!x.querySelector('[data-hold="interval"]'),
    skip: !!x.querySelector('[data-wake-skip]'), cancel: !!x.querySelector('[data-wake-cancel]') }))`);
  assert.ok(rows.length >= 2 && rows.every((x) => x.hold && x.skip && x.cancel === x.asked), '▶ on each held row, ✕ on the request only: ' + JSON.stringify(rows));
  assert.ok((await b.eval(`${row(asked)}.querySelector('[data-wake-skip]').parentElement.title`)).includes('next tick'), 'title of ▶');
  await b.eval(`${row(asked)}.querySelector('[data-wake-skip]').click()`);
  await waitFor(b, `${ofUnblocker}.length === ${rows.length} && ${ofUnblocker}.every((x) => !x.querySelector('[data-hold]') && !x.querySelector('[data-wake-skip]'))`,
    'interval lifted for the agent', 15000);
  assert.ok(await b.eval(`!!${row(asked)}.querySelector('[data-wake-cancel]')`), 'the request stays, with ✕');
  assert.equal(calls().filter((x) => x.agent === 'unblocker-watch').length, 0, 'no session at the click on ▶');
  cliAs('unblocker', ['lock', 'pass:unblocker-watch', '--note', 'scheduled pass']);
  await waitFor(b, `${row(asked)}.querySelector('[data-hold="running"]')`, 'hold running', 15000);
  assert.equal(await b.eval(`!!${row(asked)}.querySelector('[data-wake-skip]')`), false, 'no ▶ on another hold');
  assert.equal(await b.eval(`${row(asked)}.querySelector('[data-hold]').textContent`), 'held: the agent is running');
  cliAs('unblocker', ['unlock', 'pass:unblocker-watch']);

  // "Review held by the cap", "Fact without a cancel", "Nothing holds", "Failed launch", "Hostile
  // title": rows written as the engine writes them.
  const now = new Date().toISOString().slice(0, 19) + 'Z';
  db.prepare(`INSERT INTO wakes (agent, kind, task_id, ref_url, at) VALUES ('review', 'review-asked', ?, 'https://github.com/acme/app/pull/8841', ?)`).run(hostile, now);
  db.prepare(`INSERT INTO wakes (agent, kind, task_id, at, reason) VALUES ('listener', 'pr-merged', ?, ?, 'launch failed: <b>boom</b>')`).run(t40, now);
  for (const k of [1, 2]) {
    db.prepare(`INSERT INTO reviews (pr_key, sha, session, launched_at) VALUES (?, ?, ?, ?)`).run(`https://github.com/acme/app/pull/89${k}0`, `sha${k}`, `s${k}`, now);
  }
  const review = `[data-kind="review-asked"][data-agent="review"]`;
  await waitFor(b, `${row(review)} && ${row('[data-agent="listener"]')}`, 'rows written by SQL', 15000);
  const r = await b.eval(`(() => { const x = ${row(review)}; return { text: x.textContent, hold: x.querySelector('[data-hold]') ? x.querySelector('[data-hold]').dataset.hold : null }; })()`);
  assert.ok(r.text.includes('👅 review') && r.text.includes('held: reviews running') && r.hold === 'reviews', JSON.stringify(r));
  assert.ok(r.text.includes('<img src=x onerror='), 'hostile title as text');
  const fact = await b.eval(`(() => { const x = ${row('[data-agent="listener"]')}; return { asked: x.hasAttribute('data-asked'),
    cancel: !!x.querySelector('[data-wake-cancel]'), hold: !!x.querySelector('[data-hold]'), reason: x.querySelector('[data-wake-reason]').textContent }; })()`);
  assert.deepEqual(fact, { asked: false, cancel: false, hold: false, reason: 'launch failed: <b>boom</b>' });
  assert.equal(await b.eval(`window.__pwned === undefined && document.querySelectorAll('#wakes-panel img, #wakes-panel b').length === 0`), true);
  const head = await b.eval(`document.querySelector('[data-wakes-waiting] .feed-head').textContent`);
  assert.ok(head.includes(`${n + 3} events waiting`), head);
  db.prepare(`DELETE FROM reviews WHERE session IN ('s1', 's2')`).run();
  // "Hold of the checks in words", "Click on ▶ of the checks": a crafted read gives the hold; the
  // click of the same step reaches the route of the checks, and lifts no interval.
  db.prepare(`INSERT INTO prs (pr_key, repo, branch, sha, state, draft, checks, conflict, comments, reviews, threads, thread_comments, seen_at)
    VALUES ('https://github.com/acme/app/pull/8840', 'app', 'b', 's', 'open', 0, 'pending', 0, 0, 0, 0, 0, 'x')`).run();
  // Alpine draws in microtasks. The loop waits in microtasks only, so no refresh of the page can
  // replace the crafted read before the click.
  const checks = await b.eval(`(async () => { const d = ${D}; const w = d.wakesData.pending.find((x) => x.agent === 'listener');
    d.wakesData = { ...d.wakesData, pending: [{ ...w, hold: 'checks', reason: '' }] };
    const drawn = () => document.querySelector('[data-wakes-waiting] [data-hold="checks"]');
    for (let i = 0; i < 1000 && !drawn(); i++) await null;
    const x = drawn(); const s = x && x.closest('[data-wake]').querySelector('[data-wake-skip]');
    if (!s) return null;
    const seen = { text: x.dataset.hold + ':' + x.textContent, title: s.parentElement.title };
    s.click(); return seen; })()`);
  assert.equal(checks && checks.text, 'checks:held: checks running');
  assert.ok(checks.title.includes('checks') && !checks.title.includes('interval'), checks.title);
  await waitFor(b, `${row('[data-agent="listener"]')} && !${row('[data-agent="listener"]')}.querySelector('[data-hold], [data-wake-skip]')`, 'read after ▶ of the checks', 15000);
  const flags = db.prepare(`SELECT skip_checks, skip_interval FROM wakes WHERE agent = 'listener' AND kind = 'pr-merged' AND task_id = ?`).get(t40);
  assert.deepEqual({ ...flags }, { skip_checks: 1, skip_interval: 0 }, 'the wait for the checks alone is lifted');
  assert.equal(await b.eval(`!!${row(review)}.querySelector('[data-wake-skip]')`), false, 'no ▶ on a review');
  db.prepare(`DELETE FROM prs WHERE pr_key LIKE '%/8840'`).run();
  await b.eval(`${D}.loadWakes()`);

  // "Agent filter": the rows of the unblocker only.
  const pick = (v) => b.eval(`(() => { const s = document.querySelector('[data-filter="agent"]'); s.value = '${v}';
    s.dispatchEvent(new Event('change')); })()`);
  await pick('unblocker');
  await waitFor(b, `[...document.querySelectorAll('[data-wakes-waiting] [data-wake]')].every((x) => x.dataset.agent === 'unblocker')
    && document.querySelectorAll('[data-wakes-waiting] [data-wake]').length >= 1`, 'filter of the tab');
  await pick('');

  // "Cancel from the tab".
  await b.eval(`${row(asked)}.querySelector('[data-wake-cancel]').click()`);
  await waitFor(b, `!${row(asked)} && ${tabText} === 'Activity & events (${n + 2})'`, 'request cancelled', 15000);
  await tabTo(b, 'active');
  await waitFor(b, `${btn('unblock')} && !${btn('unblock')}.disabled && ${btn('unblock')}.dataset.queued === undefined`, '👊 active again');

  // "Request delivered": the tick delivers it; the next refresh frees the button.
  await b.eval(`${btn('unblock')}.click()`);
  await waitFor(b, `${btn('unblock')}.dataset.queued !== undefined`, '👊 queued again');
  db.prepare(`UPDATE wakes SET state = 'delivered', session = 'sess-del', delivered_at = ?1, tick_at = ?1 WHERE kind = 'unblock-asked' AND task_id = ?2 AND state = 'pending'`).run(now, t40);
  await waitFor(b, `!${btn('unblock')}.disabled && ${btn('unblock')}.dataset.queued === undefined`, '👊 free after the delivery', 15000);

  // "Past bulk", "Order of the timeline", "Outcome of the session", "Quiet ticks".
  // Yesterday: the bulk of the request delivered above is more recent than both.
  const day = new Date(Date.now() - 86400e3);
  const at = (h, m) => { const d = new Date(day); d.setHours(h, m, 0, 0); return d.toISOString().slice(0, 19) + 'Z'; };
  const ins = db.prepare(`INSERT INTO wakes (agent, kind, task_id, at, state, session, delivered_at, tick_at, reason) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)`);
  for (const k of ['pr-merged', 'note', 'answer']) ins.run('captain', k, t40, at(10, 0), 'delivered', 'sess0001-cafe', at(10, 2), at(10, 2), '');
  ins.run('skipper-12', 'state', null, at(10, 1), 'dropped', null, null, at(10, 2), 'its epic is closed, paused or gone');
  ins.run('captain', 'pr-pushed', t40, at(10, 5), 'delivered', 'sess0002-beef', at(10, 6), at(10, 6), '');
  db.prepare(`INSERT INTO passes (agent, at, summary, session, outcome) VALUES ('captain-watch', ?, 'Ranked.', 'sess0001-cafe', 'work')`).run(at(10, 2));
  await tabTo(b, 'activity');
  const bulk = (t) => `document.querySelector('#wakes-panel [data-bulk="${t}"]')`;
  await waitFor(b, `${bulk(at(10, 2))} && ${bulk(at(10, 6))}`, 'past bulks', 15000);
  const order = await b.eval(`[...document.querySelectorAll('#wakes-panel [data-wakes-waiting], #wakes-panel [data-bulk]')].map((x) => x.dataset.bulk || 'waiting')`);
  assert.deepEqual(order.slice(0, 4), ['waiting', now, at(10, 6), at(10, 2)], 'timeline order');
  const b2 = await b.eval(`(() => { const x = ${bulk(at(10, 2))}; return { at: x.querySelector('[data-bulk-at]').textContent,
    summary: x.querySelector('[data-bulk-summary]').textContent,
    delivered: [...x.querySelectorAll('[data-result="delivered"]')].map((r) => r.textContent),
    dropped: [...x.querySelectorAll('[data-result="dropped"]')].map((r) => r.textContent),
    outcome: x.querySelector('[data-outcome]') ? x.querySelector('[data-outcome]').textContent : null }; })()`);
  assert.ok(b2.at.includes('10:02'), b2.at);
  assert.equal(b2.summary, 'woke 1 agent with 3 events · dropped 1 event');
  assert.equal(b2.delivered.length, 3);
  assert.ok(b2.delivered.every((t) => t.includes('woke captain') && t.includes('sess0001')), JSON.stringify(b2.delivered));
  assert.equal(b2.outcome, 'work');
  assert.ok(b2.dropped.length === 1 && b2.dropped[0].includes('dropped: its epic is closed, paused or gone'), JSON.stringify(b2.dropped));
  assert.ok((await b.eval(`document.querySelector('[data-quiet-ticks]').textContent`)).includes('not listed. History: 7 days.'));
  await b.screenshot(path.join(OUT, 'events-tab.png'));

  // "Request held for the night", "Evening": a server whose active hours exclude today.
  const cfgPath = path.join(APP, 'config.json');
  const cfg = fs.readFileSync(cfgPath, 'utf8');
  const days = ['sun', 'mon', 'tue', 'wed', 'thu', 'fri', 'sat'].filter((d, i) => i !== new Date().getDay());
  fs.writeFileSync(cfgPath, JSON.stringify({ ...JSON.parse(cfg), wake: { days } }));
  const second = await startServer();
  try {
    await b.navigate(second.url);
    await waitFor(b, `${D}.loadedAt`, 'page of the second server');
    await tabTo(b, 'active');
    await waitFor(b, `${btn('unblock')} && !${btn('unblock')}.disabled`, 'second server');
    await b.eval(`${btn('unblock')}.click()`);
    await waitFor(b, `${btn('unblock')}.dataset.queued !== undefined`, '👊 queued for the night');
    const night = await b.eval(`${btn('unblock')}.parentElement.title + ' ' + ${btn('unblock')}.textContent`);
    assert.ok(!/\d\d:\d\d/.test(night), night);
    await tabTo(b, 'activity');
    await waitFor(b, `document.querySelector('[data-next-tick]') && ${row(asked)}`, 'evening tab', 15000);
    assert.ok((await b.eval(`document.querySelector('[data-next-tick]').textContent`)).includes('outside the active hours: the wakes wait'));
    assert.equal(await b.eval(`${row(asked)}.querySelector('[data-hold]').dataset.hold + ':' + ${row(asked)}.querySelector('[data-hold]').textContent`),
      'hours:held: outside the active hours');
  } finally {
    second.srv.kill();
    fs.writeFileSync(cfgPath, cfg);
  }
  db.prepare(`DELETE FROM wakes WHERE task_id IN (?, ?)`).run(t40, hostile);
  db.close();
  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt`, 'back to the first server');
  await tabTo(b, 'active');
  await waitFor(b, `${D}.view === 'tasks' && ${D}.taskFilter === 'active'`, 'filter "Active"');
  cli(['update', String(t40), '--state', 'merged']);
  cli(['update', String(hostile), '--state', 'merged']);
}

async function thirdPartyChecks(b, url) {
  const target = url.replace(/\/$/, '');
  const evil = http.createServer((req, res) => {
    res.setHeader('Content-Type', 'text/html; charset=utf-8');
    res.end(`<!doctype html><meta charset="utf-8"><body>
<form id="f" method="POST" action="${target}/api/tasks/1/launch" enctype="text/plain" target="sink"><input name='{"mode":"local","x":"' value='"}'></form>
<iframe name="sink"></iframe>
<script>
window.results = {};
(async () => {
  try { await (await fetch('${target}/api/board')).text(); results.read = 'read'; } catch (e) { results.read = 'blocked'; }
  try { await fetch('${target}/api/tasks/1/launch', { method: 'POST', mode: 'no-cors', headers: { 'Content-Type': 'text/plain' }, body: '{"mode":"local"}' }); results.simple = 'sent'; } catch (e) { results.simple = 'blocked'; }
  try { await fetch('${target}/api/tasks/1/launch', { method: 'POST', headers: { 'Content-Type': 'application/json', 'X-Board-Token': 'x' }, body: '{"mode":"local"}' }); results.preflight = 'passed'; } catch (e) { results.preflight = 'blocked'; }
  try { await fetch('${target}/api/uploads', { method: 'POST', mode: 'no-cors', headers: { 'Content-Type': 'text/plain' }, body: atob('${PNG_B64}') }); } catch (e) { /* refused */ }
  try { await fetch('${target}/api/signals/1/task', { method: 'POST', mode: 'no-cors', headers: { 'Content-Type': 'text/plain' }, body: '{}' }); } catch (e) { /* refused */ }
  try { await fetch('${target}/api/signals/family/mute', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: '{"family":"reviewer:nil-default"}' }); results.signal = 'passed'; } catch (e) { results.signal = 'blocked'; }
  try { await fetch('${target}/api/signals/annotate', { method: 'POST', mode: 'no-cors', headers: { 'Content-Type': 'text/plain' }, body: '{"key":"slack:ff2","body":"x"}' }); } catch (e) { /* refused */ }
  try { await fetch('${target}/api/memory', { method: 'POST', mode: 'no-cors', headers: { 'Content-Type': 'text/plain' }, body: '{"agent":"lookout","key":"evil","body":"x"}' }); } catch (e) { /* refused */ }
  try { await fetch('${target}/api/memory/remove', { method: 'POST', mode: 'no-cors', headers: { 'Content-Type': 'text/plain' }, body: '{"agent":"reviewer","key":"review-hours"}' }); } catch (e) { /* refused */ }
  try { await fetch('${target}/api/memory', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: '{"agent":"lookout","key":"evil","body":"x"}' }); results.memory = 'passed'; } catch (e) { results.memory = 'blocked'; }
  try { await fetch('${target}/api/uploads', { method: 'POST', headers: { 'Content-Type': 'image/png' }, body: atob('${PNG_B64}') }); results.upload = 'passed'; } catch (e) { results.upload = 'blocked'; }
  document.getElementById('f').submit();
  setTimeout(() => { results.done = true; }, 1500);
})();
</script>`);
  });
  await new Promise((r) => evil.listen(0, '127.0.0.2', r));
  const before = calls().length;
  const eventsBefore = cli(['show', '1', '--json']);
  const tasksBefore = cli(['list', '--all', '--json']);
  const signalsBefore = cli(['signal', 'list', '--all', '--json']);
  const memoryBefore = cli(['memory', 'list', '--json']);
  const uploadsDir = path.join(APP, 'uploads');
  const uploaded = () => (fs.existsSync(uploadsDir) ? fs.readdirSync(uploadsDir).length : 0);
  const uploadsBefore = uploaded();
  try {
    await b.navigate(`http://127.0.0.2:${evil.address().port}/`);
    await waitFor(b, `window.results && window.results.done`, 'third-party page');
    const r = await b.eval('window.results');
    assert.equal(r.read, 'blocked', 'cross-origin read blocked');
    assert.equal(r.preflight, 'blocked', 'preflight refused');
    assert.equal(r.upload, 'blocked', 'cross-origin image upload refused');
    await new Promise((res) => setTimeout(res, 1500));
    assert.equal(calls().length, before, 'no agent launched by a third-party site');
    assert.equal(cli(['show', '1', '--json']), eventsBefore, 'no write by a third-party site');
    assert.equal(uploaded(), uploadsBefore, 'no image written by a third-party site');
    assert.equal(r.signal, 'blocked', 'cross-origin signal action refused');
    assert.equal(cli(['list', '--all', '--json']), tasksBefore, 'no task created by a third-party site');
    assert.equal(cli(['signal', 'list', '--all', '--json']), signalsBefore, 'no signal or annotation changed by a third-party site');
    assert.equal(r.memory, 'blocked', 'cross-origin memory write refused');
    assert.equal(cli(['memory', 'list', '--json']), memoryBefore, 'no memory changed by a third-party site');
  } finally {
    evil.close();
  }
}

// Pause then resume: a task with a PR, a rejected task, an epic; filter "Paused".
async function pauseChecks(b, url) {
  const add = (e, extra) => Number(cliAs('cli', ['add', '--fingerprint', e, '--title', 'fix: ' + e, '--agent', 'sentinel',
    '--complexity', 'easy', ...extra]).trim());
  const withPr = add('pause:pr', ['--state', 'in-review', '--pr', 'https://github.com/acme/app/pull/77']);
  const rejected = add('pause:rejected', ['--state', 'ignored']);
  const epic = Number(autoEpic('Epic to pause', '🧊'));
  cliAs('cli', ['epic', 'validate', String(epic)]);
  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt`, 'page loaded');
  await tabTo(b, 'active');
  await waitFor(b, `document.querySelector('tbody tr[data-id="${withPr}"]')`, 'task with a PR');
  const stateOf = (id) => `${D}.tasks.find((t) => t.id === ${id}).state`;
  const rowBtn = (id, act) => `document.querySelector('tbody tr[data-id="${id}"] [data-row-acts] [data-act="${act}"]')`;
  const metric = WEEK_REJECTED;
  const rejectedBefore = await b.eval(metric);
  assert.match(await b.eval(`${rowBtn(withPr, 'paused')}.parentElement.title`), /close it yourself on GitHub/, 'PR tooltip');
  await b.eval(`${rowBtn(withPr, 'paused')}.click()`);
  await waitFor(b, `${stateOf(withPr)} === 'paused' && !document.querySelector('tbody tr[data-id="${withPr}"]')`, 'paused task outside "Open"');
  assert.equal(await b.eval(`!!document.querySelector('.overlay')`), false, 'the row button does not open the dialog');
  assert.equal(await b.eval(metric), rejectedBefore, 'a pause is not a rejection');
  await tabTo(b, 'closed');
  await waitFor(b, `${rowBtn(rejected, 'paused')} && !${rowBtn(withPr, 'paused')}`, 'rejected task in "Closed"');
  await b.eval(`${rowBtn(rejected, 'paused')}.click()`);
  await waitFor(b, `${stateOf(rejected)} === 'paused' && !document.querySelector('tbody tr[data-id="${rejected}"]')`, 'rejected task paused');
  const epicBtn = (act) => `document.querySelector('.epic-row[data-epic="${epic}"] [data-row-acts] [data-act="${act}"]')`;
  const launcher = `document.querySelector('[data-act="run-skipper"][data-epic="${epic}"]')`;
  await waitFor(b, `${epicBtn('paused')}`, 'epic in the "Epics" area');
  await tabTo(b, 'activity');
  await waitFor(b, launcher, 'epic on the "Launch" line');
  await tabTo(b, 'active');
  await b.eval(`${epicBtn('paused')}.click()`);
  await waitFor(b, `${stateOf(epic)} === 'paused' && !document.querySelector('.epic-row[data-epic="${epic}"]')`, 'paused epic outside the area');
  await tabTo(b, 'activity');
  assert.equal(await b.eval(`!!document.querySelector('.feed') && !${launcher}`), true, 'paused epic outside "Launch"');
  await tabTo(b, 'paused');
  await waitFor(b, `${taskCount('paused')} === 'Paused (3)'
    && [${withPr}, ${rejected}, ${epic}].every((id) => document.querySelector('tbody tr[data-id="' + id + '"] [data-paused]'))`, 'filter "Paused" with the pause date');
  assert.equal(await b.eval(`document.querySelector('thead .c-at').textContent`), 'Paused since');
  assert.equal(await b.eval(`document.querySelector('tbody tr[data-id="${withPr}"] .badge').textContent`), 'Paused');
  assert.deepEqual(await b.eval(`[...document.querySelectorAll('tbody tr[data-id="${withPr}"] [data-row-acts] button')].map((x) => x.dataset.act + ':' + x.getAttribute('aria-label') + ':' + x.textContent)`),
    ['resume:Resume:▶', 'ignored:Reject:🚫'], '▶ Resume and 🚫 Reject on a paused task');
  assert.equal(await b.eval(`${rowBtn(epic, 'resume')}.textContent`), '▶', '▶ on a paused epic');
  assert.equal(await b.eval(`document.querySelectorAll('[data-row-acts] button[data-act="ready"], [data-row-acts] button[data-act="pawn"]').length`), 0, 'no ✅ and no ♟️ in "Paused"');
  await b.screenshot(path.join(OUT, 'paused.png'));
  await b.eval(`${rowBtn(withPr, 'resume')}.click()`);
  await waitFor(b, `${stateOf(withPr)} === 'in-review' && !document.querySelector('tbody tr[data-id="${withPr}"]')`, 'task resumed in its state');
  await b.eval(`${rowBtn(rejected, 'resume')}.click()`);
  await waitFor(b, `${stateOf(rejected)} === 'proposed'`, 'rejected task resumed as proposed');
  await b.eval(`${rowBtn(epic, 'resume')}.click()`);
  await waitFor(b, `${stateOf(epic)} === 'ready' && ${taskCount('paused')} === 'Paused (0)'`, 'epic resumed with an approved plan');
  await tabTo(b, 'active');
  await waitFor(b, `document.querySelector('.epic-row[data-epic="${epic}"]') && document.querySelector('tbody tr[data-id="${withPr}"]')`, 'back in "Open" and the "Epics" area');
  assert.equal(await b.eval(metric), rejectedBefore, 'metric unchanged');
  await tabTo(b, 'active');
  cliAs('cli', ['update', String(epic), '--state', 'merged']);
}

// Manual epic: "Epic set manual", "No manual epic", "Click on \"Manual\"", "Closed epic",
// "Manual epic paused", "One pass asked from the page", "Pawn asked from a card".
async function manualEpicChecks(b, url) {
  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt`, 'page loaded');
  const zone = (key) => `document.querySelector('.epics[data-zone="${key}"]')`;
  const shown = (key) => `(${zone(key)} && ${zone(key)}.style.display !== 'none')`;
  assert.equal(await b.eval(shown('manual')), false, 'no "Manual epics" area without a manual epic');
  const epic = Number(autoEpic('Manual <img src=x onerror="window.__pwned=40">', '🖐️'));
  const id = String(epic);
  cliAs('cli', ['epic', 'validate', id]);
  const kid = cliAs(`skipper-${epic}`, ['add', '--parent', id, '--fingerprint', 'manual:1', '--title', 'feat: manual step',
    '--complexity', 'easy', '--state', 'ready']).trim();
  const row = (key) => `${zone(key)} && ${zone(key)}.querySelector('.epic-row[data-epic="${epic}"]')`;
  const count = (key) => `${zone(key)}.querySelector('[data-zone-count]').textContent`;
  await waitFor(b, `${row('auto')}`, 'automatic epic in the "Managed epics" area', 15000);
  const autoCount = Number(await b.eval(count('auto')));
  const btn = `document.querySelector('.epic-row[data-epic="${epic}"] [data-row-acts] [data-act="skipper-mode"]')`;
  const b1 = await b.eval(`({ icon: ${btn}.textContent, label: ${btn}.getAttribute('aria-label'), title: ${btn}.parentElement.title })`);
  assert.equal(b1.icon, '🖐');
  assert.equal(b1.label, 'Manual');
  assert.match(b1.title, /^Manual: the engine stops waking its skipper/, 'title that says the effect');
  const before = calls().length;
  await b.eval(`${btn}.click()`);
  await waitFor(b, `${shown('manual')} && ${row('manual')} && !(${row('auto')})`, 'epic moved to "Manual epics"', 15000);
  assert.equal(await b.eval(`!!document.querySelector('.overlay')`), false, 'the mode button does not open the dialog');
  assert.equal(await b.eval(count('manual')), '1');
  if (autoCount > 1) assert.equal(Number(await b.eval(count('auto'))), autoCount - 1, 'both counts change');
  else assert.equal(await b.eval(shown('auto')), false, 'empty "Managed epics" area hidden');
  // Both areas shown: "🛠️ Manual epics" above "⛵ Managed epics", each with its label.
  const other = Number(autoEpic('Managed neighbor', '🧭'));
  await waitFor(b, `${shown('auto')} && ${zone('auto')}.querySelector('.epic-row[data-epic="${other}"]')`, 'both areas shown', 15000);
  const zones = await b.eval(`[...document.querySelectorAll('.epics[data-zone]')].filter((z) => z.style.display !== 'none')
    .map((z) => z.dataset.zone + ':' + z.getAttribute('aria-label') + ':' + z.querySelector('.feed-head strong').textContent)`);
  assert.deepEqual(zones, ['manual:Manual epics:🛠️ Manual epics', 'auto:Managed epics:⛵ Managed epics'], 'manual area above the managed one');
  assert.equal(await b.eval(`!!(${zone('manual')}.compareDocumentPosition(${zone('auto')}) & Node.DOCUMENT_POSITION_FOLLOWING)`), true);
  cliAs('cli', ['update', String(other), '--state', 'merged']);
  assert.equal(await b.eval(`${btn}.textContent + ':' + ${btn}.getAttribute('aria-label')`), '🤖:Automatic');
  assert.equal(JSON.parse(cli(['show', id, '--json'])).skipper_mode, 'manual');
  const hist = JSON.parse(cli(['show', id, '--json'])).events.filter((e) => e.body === 'Skipper mode: manual.');
  assert.deepEqual(hist.map((e) => e.kind + ':' + e.author), ['state:board'], 'state event of the page');
  await new Promise((r) => setTimeout(r, 500));
  assert.equal(calls().length, before, 'no session starts');
  assert.equal(await b.eval(`document.querySelectorAll('.epics img').length`), 0, 'hostile title as text');

  // One pass asked from the page: the skipper button of the manual row and of "Launch".
  const launcher = `document.querySelector('[data-act="run-skipper"][data-epic="${epic}"]')`;
  await tabTo(b, 'activity');
  await waitFor(b, `${launcher} && !${launcher}.disabled`, 'skipper of a manual epic in "Launch"', 15000);
  await tabTo(b, 'active');
  const rowSkipper = `document.querySelector('.epic-row[data-epic="${epic}"] [data-row-acts] [data-act="run-skipper"]')`;
  assert.equal(await b.eval(`${rowSkipper}.disabled`), false);
  await b.eval(`${rowSkipper}.click()`);
  for (let i = 0; i < 50 && !calls().some((x) => x.agent === `skipper-${epic}`); i++) await new Promise((r) => setTimeout(r, 100));
  assert.ok(calls().some((x) => x.agent === `skipper-${epic}`), 'one skipper pass');
  assert.equal(JSON.parse(cli(['show', id, '--json'])).skipper_mode, 'manual', 'stays manual');

  // Pawn asked from a card.
  await b.eval(`document.querySelector('.epic-row[data-epic="${epic}"]').click()`);
  const card = `document.querySelector('.modal [data-card="${kid}"]')`;
  await waitFor(b, `${card} && ${card}.querySelector('[data-act="pawn"]') && !${card}.querySelector('[data-act="pawn"]').disabled`, 'pawn button of a ready subtask', 15000);
  assert.equal(await b.eval(`document.querySelector('.modal section.actions [data-act="skipper-mode"]').textContent.trim()`), '🤖 Automatic', 'mode button in the dialog');
  await b.eval(`${card}.querySelector('[data-act="pawn"]').click()`);
  for (let i = 0; i < 50 && !calls().some((x) => x.agent === `pawn-${kid}`); i++) await new Promise((r) => setTimeout(r, 100));
  assert.ok(calls().some((x) => x.agent === `pawn-${kid}`), 'pawn launched from the card');
  await waitFor(b, `document.querySelector('.modal [data-col="in-progress"] [data-card="${kid}"]')`, 'card in "In progress"', 15000);
  await b.eval(`document.querySelector('.modal .close').click()`);
  await waitFor(b, `!document.querySelector('.modal')`, 'close');

  // Manual epic paused: it leaves the area, the filter "Paused" shows it.
  const pause = `document.querySelector('.epic-row[data-epic="${epic}"] [data-row-acts] [data-act="paused"]')`;
  await b.eval(`${pause}.click()`);
  await waitFor(b, `!(${row('manual')}) && !${shown('manual')}`, 'paused manual epic outside the area', 15000);
  await tabTo(b, 'paused');
  await waitFor(b, `document.querySelector('tbody tr[data-id="${epic}"] [data-paused]')`, 'manual epic in "Paused"');
  await b.eval(`document.querySelector('tbody tr[data-id="${epic}"] [data-row-acts] [data-act="resume"]').click()`);
  await waitFor(b, `${row('manual')}`, 'resumed, still manual', 15000);
  assert.equal(JSON.parse(cli(['show', id, '--json'])).skipper_mode, 'manual');
  await tabTo(b, 'active');

  // Back to automatic, then a closed epic carries no mode button.
  await b.eval(`${btn}.click()`);
  await waitFor(b, `${row('auto')} && !${shown('manual')}`, 'back in the "Managed epics" area', 15000);
  cliAs('cli', ['update', id, '--state', 'merged']);
  await b.navigate(url + '#task=' + epic);
  await waitFor(b, `document.querySelector('.modal [data-act="reopen"]')`, 'dialog of the merged epic', 15000);
  assert.equal(await b.eval(`!!document.querySelector('.modal [data-act="skipper-mode"]')`), false, 'no mode button on a closed epic');
  await b.eval(`document.querySelector('.modal .close').click()`);
  assert.equal(await b.eval(`window.__pwned === undefined`), true);
}

// Change `epic-closing`: "🏁 Close the epic" asks for a reason and sends nothing without one; a closing
// epic stays in its area with its mark, carries "↩ Keep open" and no 🏁, and still ⛵. The reason is
// text in the history. No click starts a session.
async function closingChecks(b, url) {
  const epic = autoEpic('Epic to close', '🏳️');
  cliAs('cli', ['epic', 'validate', epic]);
  const n = calls().length;
  await b.navigate(url);
  const rowSel = `.epics[data-zone="auto"] .epic-row[data-epic="${epic}"]`;
  await waitFor(b, `${D}.loadedAt && document.querySelector('${rowSel}')`, 'epic row', 15000);
  const btn = (act) => `document.querySelector('${rowSel} [data-row-acts] [data-act="${act}"]')`;
  const mark = `(() => { const m = document.querySelector('${rowSel} [data-closing]'); return !!m && m.style.display !== 'none'; })()`;
  const closingAt = () => JSON.parse(cli(['show', epic, '--json'])).closing_at;
  assert.equal(await b.eval(mark), false, 'no mark outside the closing phase');
  assert.equal(await b.eval(`!!${btn('keep-open')}`), false, 'no "Keep open" outside the closing phase');

  await b.eval(`${btn('epic-close')}.click()`);
  await waitFor(b, `document.querySelector('[data-closing-box] textarea')`, 'reason box');
  await b.eval(`document.querySelector('[data-act="cancel-close"]').click()`);
  await waitFor(b, `!document.querySelector('[data-closing-box]')`, 'cancel');
  assert.equal(closingAt(), null, 'cancel changes nothing');

  await b.eval(`${btn('epic-close')}.click()`);
  await waitFor(b, `document.querySelector('[data-closing-box] textarea')`, 'reason box again');
  await b.eval(`document.querySelector('[data-act="send-close"]').click()`);
  await waitFor(b, `document.querySelector('[data-closing-error]').textContent.includes('A reason is needed')`, 'reason needed');
  assert.equal(closingAt(), null, 'an empty reason sends nothing');
  const hostile = 'Stop here <img src=x onerror="window.__pwned=40">';
  await b.eval(`(() => { const el = document.querySelector('[data-closing-box] textarea'); el.value = ${JSON.stringify(hostile)};
    el.dispatchEvent(new Event('input')); })()`);
  await b.screenshot(path.join(OUT, 'epic-closing-box.png'));
  await b.eval(`document.querySelector('[data-act="send-close"]').click()`);
  await waitFor(b, `!document.querySelector('[data-closing-box]') && ${mark}`, 'closing mark on the row', 15000);
  assert.ok(closingAt(), 'closing date');
  assert.deepEqual(await b.eval(`[...document.querySelectorAll('${rowSel} [data-row-acts] button')].map((x) => x.dataset.act)`),
    ['run-skipper', 'skipper-mode', 'keep-open', 'ignored', 'paused'], 'row buttons of a closing epic');
  assert.equal(await b.eval(`${btn('keep-open')}.textContent`), '↩');
  assert.ok((await b.eval(`document.querySelector('${rowSel} [data-closing]').textContent`)).startsWith('🏁 closing since '));

  await b.navigate(url + '#task=' + epic);
  await waitFor(b, `document.querySelector('.modal [data-closing]') && document.querySelector('.modal [data-act="keep-open"]')`, 'dialog of a closing epic', 15000);
  await waitFor(b, `(${HISTORY}).includes('Closing asked: Stop here <img src=x')`, 'reason as text in the history');
  assert.equal(await b.eval(`document.querySelectorAll('.modal .events img').length`), 0, 'no image from the reason');
  assert.equal(await b.eval(`!!document.querySelector('.modal [data-act="epic-close"]')`), false, 'no 🏁 in the dialog');
  await b.eval(`document.querySelector('.modal .close').click()`);
  await waitFor(b, `!document.querySelector('.modal')`, 'close');

  await b.eval(`${btn('keep-open')}.click()`);
  await waitFor(b, `${btn('epic-close')} && !${mark}`, 'kept open from the row', 15000);
  assert.equal(closingAt(), null, 'no closing date');
  assert.equal(calls().length, n, 'no session starts');
  cliAs('cli', ['update', epic, '--state', 'merged']);
  assert.equal(await b.eval(`window.__pwned === undefined`), true);
}

// Paused work hides its open questions and to-dos: from "Decisions to make", "To do", their
// counts and the pills of an epic row. A subtask of a paused epic counts as paused. The database
// keeps them open; the dialog of the paused task still shows its question; resume brings them back.
// spec: board-page / Number in the favicon / Paused task
async function pausedIconCheck(b, before) {
  const read = () => b.eval(`({ icon: ${ICON}, header: parseInt(document.querySelector('[data-count-questions]').textContent.replace(/\\D+/, ''), 10),
    shown: ${D}.questions.length })`);
  const now = await read();
  assert.equal(now.icon.kind, 'questions');
  assert.equal(now.header, now.shown);
  assert.equal(now.icon.text, now.shown > 9 ? '9+' : String(now.shown), 'favicon like the header');
  if (before) assert.equal(now.shown, before.shown - 1, 'one question less');
  return now;
}

async function pausedHidingChecks(b, url) {
  const task = cli(['add', '--fingerprint', 'hide:task', '--title', 'fix: hidden while paused', '--agent', 'sentinel', '--complexity', 'easy',
    '--state', 'ready']).trim();
  const epic = autoEpic('Epic that hides', '🫥');
  cliAs('cli', ['epic', 'validate', epic]);
  const sub = (fp) => cliAs(`skipper-${epic}`, ['add', '--parent', epic, '--fingerprint', fp, '--title', 'feat: ' + fp,
    '--complexity', 'easy', '--state', 'ready']).trim();
  const s1 = sub('hide:s1');
  const s2 = sub('hide:s2');
  const ask = (who, id, text) => cliAs(who, ['ask', id, '--question', text, '--option', 'Yes', '--option', 'No']).trim();
  const qTask = ask('captain', task, 'Ship the hidden fix?');
  const qS1 = ask(`skipper-${epic}`, s1, 'First step?');
  const qS2 = ask(`skipper-${epic}`, s2, 'Second step?');
  const tdTask = cliAs('captain', ['todo', 'add', task, '--kind', 'do', '--title', 'Flip the hidden flag', '--body', 'Flip it']).trim();
  const tdEpic = cliAs(`skipper-${epic}`, ['todo', 'add', epic, '--kind', 'do', '--title', 'Tell the team', '--body', 'Tell them']).trim();

  await b.navigate(url);
  const q = (id) => `!!document.querySelector('.decisions [data-question="${id}"]')`;
  const td = (id) => `!!document.querySelector('[data-todos] [data-todo="${id}"]')`;
  const shown = async () => b.eval(`({
    q: [${qTask}, ${qS1}, ${qS2}].filter((id) => document.querySelector('.decisions [data-question="' + id + '"]')),
    t: [${tdTask}, ${tdEpic}].filter((id) => document.querySelector('[data-todos] [data-todo="' + id + '"]')),
    qCount: Number(document.querySelector('.decisions .feed-head .pill').textContent),
    tCount: Number(document.querySelector('[data-todos] .feed-head .pill').textContent),
    title: document.title,
    pills: [...document.querySelectorAll('.epic-row[data-epic="${epic}"] .epic-counts .pill.warn')].filter((p) => p.style.display !== 'none').map((p) => p.textContent),
    rowTodo: (document.querySelector('tbody tr[data-id="${task}"] [data-todo-count]') || {}).textContent || null })`);
  await waitFor(b, `${D}.loadedAt && ${q(qTask)} && ${q(qS1)} && ${q(qS2)} && ${td(tdTask)} && ${td(tdEpic)}`, 'questions and to-dos shown', 15000);
  const all = await shown();
  assert.deepEqual(all.pills, ['2 questions', '📨 1 to-do'], 'pills of the epic row');
  assert.equal(all.rowTodo, '📨 1');

  // A paused subtask: its question leaves the list, the count and the pill of its epic.
  cliAs('cli', ['pause', s2]);
  await waitFor(b, `!${q(qS2)} && ${q(qS1)}`, 'question of a paused subtask hidden', 15000);
  let now = await shown();
  assert.equal(now.qCount, all.qCount - 1, 'question count without the paused subtask');
  assert.deepEqual(now.pills, ['1 question', '📨 1 to-do']);

  // A paused task, from its row: question and to-do hidden, counts and title follow.
  await waitFor(b, `document.querySelector('tbody tr[data-id="${task}"] [data-row-acts] [data-act="paused"]')`, '⏸ on the row of the ready task', 15000);
  const iconBefore = await pausedIconCheck(b);
  await b.eval(`document.querySelector('tbody tr[data-id="${task}"] [data-row-acts] [data-act="paused"]').click()`);
  await waitFor(b, `!${q(qTask)} && !${td(tdTask)} && ${td(tdEpic)}`, 'question and to-do of a paused task hidden', 15000);
  await pausedIconCheck(b, iconBefore);
  now = await shown();
  assert.equal(now.qCount, all.qCount - 2);
  assert.equal(now.tCount, all.tCount - 1);
  assert.match(now.title, new RegExp('^(⚠ )?\\(' + (all.qCount - 2) + '\\) '), 'title count: ' + now.title);
  // Nothing is closed: the CLI still lists them open.
  const openQ = JSON.parse(cli(['questions', '--json'])).map((x) => String(x.id));
  assert.ok([qTask, qS2].every((id) => openQ.includes(id)), 'questions still open in the database');
  const openT = JSON.parse(cli(['todo', 'list', '--json'])).map((x) => String(x.id));
  assert.ok(openT.includes(tdTask), 'to-do still open in the database');
  // The dialog of the paused task still shows its own question.
  await b.navigate(url + '#task=' + task);
  await waitFor(b, `document.querySelector('.modal .decisions-task [data-question="${qTask}"]')`, 'question in the dialog of the paused task', 15000);
  await waitFor(b, `document.querySelector('.modal [data-task-todos] [data-todo="${tdTask}"]')`, 'to-do in the dialog of the paused task', 15000);
  assert.equal(await b.eval(q(qTask)), false, 'still hidden from "Decisions to make"');
  assert.equal(await b.eval(td(tdTask)), false, 'still hidden from "To do"');
  await b.eval(`document.querySelector('.modal .close').click()`);

  // A paused epic: the question of its subtask and its to-do are hidden too.
  cliAs('cli', ['pause', epic]);
  await waitFor(b, `!${q(qS1)} && !${td(tdEpic)}`, 'question of a subtask of a paused epic hidden', 15000);
  now = await shown();
  assert.deepEqual([now.q, now.t], [[], []]);

  // Resume: everything comes back.
  cliAs('cli', ['resume', epic]);
  cliAs('cli', ['resume', s2]);
  cliAs('cli', ['resume', task]);
  await tabTo(b, 'active');
  await waitFor(b, `${q(qTask)} && ${q(qS1)} && ${q(qS2)} && ${td(tdTask)} && ${td(tdEpic)}`, 'back after the resume', 15000);
  await waitFor(b, `document.querySelector('.epic-row[data-epic="${epic}"]')`, 'epic row back', 15000);
  now = await shown();
  assert.deepEqual([now.qCount, now.tCount, now.pills, now.rowTodo], [all.qCount, all.tCount, all.pills, all.rowTodo], 'counts back');

  // To-dos in the dialog of a task: same line and actions as in "To do", questions above them.
  const tdHostile = cliAs('captain', ['todo', 'add', task, '--kind', 'send', '--title', 'Say <img src=x onerror="window.__pwned=70">',
    '--to', '#team', '--body', 'Hi']).trim();
  await b.navigate(url + '#task=' + task);
  const mTodo = (id) => `document.querySelector('.modal [data-task-todos] [data-todo="${id}"]')`;
  await waitFor(b, `${mTodo(tdTask)} && ${mTodo(tdHostile)} && document.querySelector('.modal .decisions-task [data-question="${qTask}"]')`, 'questions and to-dos in the dialog', 15000);
  const mt = await b.eval(`({ title: ${mTodo(tdHostile)}.querySelector('.todo-title').textContent,
    imgs: document.querySelectorAll('.modal [data-task-todos] img').length,
    acts: [...${mTodo(tdHostile)}.querySelectorAll('button')].map((x) => x.dataset.act),
    order: !!(document.querySelector('.modal .decisions-task [data-question="${qTask}"]').compareDocumentPosition(${mTodo(tdTask)}) & Node.DOCUMENT_POSITION_FOLLOWING),
    noLink: !document.querySelector('.modal [data-act="open-epic"]') })`);
  assert.deepEqual(mt, { title: 'Say <img src=x onerror="window.__pwned=70">', imgs: 0, acts: ['todo-title', 'todo-open', 'todo-done'], order: true, noLink: true });
  await b.eval(`${mTodo(tdHostile)}.querySelector('[data-act="todo-open"]').click()`);
  await waitFor(b, `document.querySelector('[data-todo-modal="${tdHostile}"]')`, 'to-do dialog from the task dialog');
  await b.eval(`document.querySelector('[data-todo-modal="${tdHostile}"] .close').click()`);
  await waitFor(b, `!document.querySelector('[data-todo-modal]') && document.querySelector('.modal')`, 'back to the task dialog');
  await b.eval(`${mTodo(tdHostile)}.querySelector('[data-act="todo-done"]').click()`);
  await waitFor(b, `!${mTodo(tdHostile)} && ${mTodo(tdTask)}`, '✓ Done from the task dialog', 15000);
  assert.equal(JSON.parse(cli(['todo', 'show', tdHostile, '--json'])).state, 'done');
  assert.equal(await b.eval(`window.__pwned === undefined`), true);

  // The epic line of a subtask is a link to the epic; the dialog of the epic shows its to-do and no link.
  await b.navigate(url + '#task=' + s1);
  const link = `document.querySelector('.modal [data-act="open-epic"]')`;
  await waitFor(b, link, 'epic line of a subtask', 15000);
  const l = await b.eval(`(() => { const a = ${link}; a.focus();
    return { text: a.textContent, title: a.title, label: a.getAttribute('aria-label'), focused: document.activeElement === a, tag: a.tagName }; })()`);
  assert.deepEqual(l, { text: 'Epic 🫥 Epic that hides', title: 'Open the epic: Epic that hides', label: 'Open the epic Epic that hides', focused: true, tag: 'A' });
  await b.eval(`document.activeElement.click()`);
  await waitFor(b, `location.hash === '#task=${epic}' && ${mTodo(tdEpic)}`, 'dialog of the epic with its to-do', 15000);
  assert.equal(await b.eval(`!${link}`), true, 'no link to itself on the epic');
  await b.eval(`document.querySelector('.modal .close').click()`);

  [qTask, qS1, qS2].forEach((id) => cli(['unask', id]));
  cliAs('captain', ['todo', 'drop', tdTask]);
  cliAs(`skipper-${epic}`, ['todo', 'drop', tdEpic]);
  cliAs('cli', ['update', task, '--state', 'ignored']);
  cliAs('cli', ['update', epic, '--state', 'merged']);
}

// "New task" form: "Nothing filled", "Task from a PR link", "PR already tracked", "Hostile notes".
async function operatorTaskChecks(b, url) {
  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt`, 'page loaded');
  await tabTo(b, 'active');
  await b.eval(`(${D}.selected = '', ${D}.query = '')`);
  const before = calls().length;
  const form = `document.querySelector('[data-form="task"]')`;
  const send = `document.querySelector('[data-act="create-task"]')`;
  const openForm = async () => {
    await b.eval(`document.querySelector('[data-act="new-task"]').click()`);
    await waitFor(b, form, 'task form');
  };
  const type = (sel, text) => b.eval(`(() => { const el = document.querySelector('${sel}'); el.value = ${JSON.stringify(text)};
    el.dispatchEvent(new Event('input')); })()`);
  assert.equal(await b.eval(`document.querySelector('[data-act="new-epic"]').nextElementSibling.dataset.act`), 'new-task', '"New task" next to "New epic"');
  await openForm();
  assert.equal(await b.eval(`${send}.disabled`), true, 'nothing filled: send disabled');
  assert.deepEqual(await b.eval(`[...document.querySelectorAll('#task-repo option')].map((o) => o.value)`), ['', 'data'], 'repos of the board');
  await type('#task-title', '   ');
  await type('#task-notes', ' \n ');
  assert.equal(await b.eval(`${send}.disabled`), true, 'spaces only: send disabled');
  const pr = 'https://example.test/acme/app/pull/4242';
  await type('#task-title', '');
  await type('#task-notes', '');
  await type('#task-pr', pr);
  await waitFor(b, `!${send}.disabled`, 'send enabled with a PR link');
  await b.screenshot(path.join(OUT, 'task-form.png'));
  await b.eval(`${send}.click()`);
  await waitFor(b, `!${form} && /^#task=\\d+$/.test(location.hash) && document.querySelector('.modal')`, 'form closed, task dialog open', 15000);
  const id = Number(await b.eval(`location.hash.slice(6)`));
  await tabTo(b, 'active');
  await waitFor(b, `document.querySelector('tbody tr[data-id="${id}"] .badge')`, 'row of the new task');
  assert.equal(await b.eval(`document.querySelector('tbody tr[data-id="${id}"] .badge').textContent`), 'In review');
  const t = JSON.parse(cli(['show', String(id), '--json']));
  assert.deepEqual([t.state, t.origin, t.agent, t.pr_url, t.title], ['in-review', 'operator', 'captain', pr, 'acme/app#4242']);
  await b.eval(`document.querySelector('.modal .close').click()`);
  await waitFor(b, `!document.querySelector('.modal')`, 'close');

  await openForm();
  await type('#task-pr', pr);
  await type('#task-notes', 'Again.');
  await b.eval(`${send}.click()`);
  const dup = `document.querySelector('[data-form="task"] [data-act="open-duplicate"]')`;
  await waitFor(b, `${form} && ${dup} && ${dup}.offsetParent !== null`, 'refusal with the offer', 15000);
  assert.equal(await b.eval(`${dup}.textContent`), `Open task ${id}`);
  assert.match(await b.eval(`document.querySelector('[data-form="task"] .act-error').textContent`), new RegExp(`task ${id} already carries this PR`));
  assert.equal(await b.eval(`${D}.tasks.filter((x) => x.pr_url === '${pr}').length`), 1, 'no second task for the PR');
  await b.eval(`${dup}.click()`);
  await waitFor(b, `!${form} && location.hash === '#task=${id}' && document.querySelector('.modal')`, 'existing task open');
  await b.eval(`document.querySelector('.modal .close').click()`);
  await waitFor(b, `!document.querySelector('.modal')`, 'close');

  const hostile = '<img src=x onerror="window.__pwned=40"> <script>window.__pwned=41</script>';
  await openForm();
  assert.equal(await b.eval(`!${dup} || ${dup}.offsetParent === null`), true, 'a new form has no offer');
  await type('#task-notes', hostile);
  await b.eval(`${send}.click()`);
  await waitFor(b, `!${form} && /^#task=\\d+$/.test(location.hash) && location.hash !== '#task=${id}' && document.querySelector('.modal')`, 'task of the notes open', 15000);
  const noted = Number(await b.eval(`location.hash.slice(6)`));
  await waitFor(b, `(${HISTORY}).includes('<img src=x onerror=')`, 'notes in the history');
  const m = await b.eval(`({ imgs: document.querySelectorAll('.modal img').length, scripts: document.querySelectorAll('.modal script').length,
    pwned: window.__pwned === undefined, state: ${D}.tasks.find((x) => x.id === ${noted}).state })`);
  assert.deepEqual(m, { imgs: 0, scripts: 0, pwned: true, state: 'proposed' });
  await b.eval(`document.querySelector('.modal .close').click()`);
  await waitFor(b, `!document.querySelector('.modal')`, 'close');
  await new Promise((r) => setTimeout(r, 500));
  assert.equal(calls().length, before, 'the creation launches no agent');
}

// Kanban of an epic: subtasks outside the main table, columns, cards, card buttons,
// collapsed area of rejected and paused tasks, question of a subtask, opening a card.
let kanbanEpic = null;
// A task of a guest repo has "🧳 guest · <slug>" on its row, in its dialog and on its
// kanban card; a task of the default repo has nothing.
async function depotChecks(b, url) {
  const add = (author, args) => Number(cliAs(author, ['add', '--title', 'feat: export', '--complexity', 'easy', ...args]).trim());
  const row = add('cli', ['--fingerprint', 'repo:row', '--agent', 'sentinel', '--repo', 'data']);
  const epic = Number(autoEpic('Export data', '📤'));
  const card = add(`skipper-${epic}`, ['--fingerprint', 'repo:card', '--parent', String(epic), '--repo', 'data']);
  const badge = (sel) => `(() => { const el = document.querySelector('${sel} [data-repo]');
    return el ? { text: el.textContent, guest: el.hasAttribute('data-guest'), title: el.title } : null; })()`;
  await b.navigate(url);
  await waitFor(b, `document.querySelector('tbody tr[data-id="${row}"] [data-repo]')`, 'repo on the row', 15000);
  const r = await b.eval(badge(`tbody tr[data-id="${row}"]`));
  assert.ok(r.text === '🧳 guest · o/data' && r.guest && r.title.includes('requested change'), JSON.stringify(r));
  assert.equal(await b.eval(`document.querySelectorAll('tbody [data-repo]').length`), 1, 'nothing on the tasks of the default repo');
  await b.navigate(url + '#task=' + row);
  await waitFor(b, `document.querySelector('.modal [data-repo]')`, 'repo in the dialog');
  assert.equal((await b.eval(badge('.modal'))).text, '🧳 guest · o/data');
  await b.navigate(url + '#task=' + epic);
  await waitFor(b, `document.querySelector('.modal [data-card="${card}"] [data-repo]')`, 'repo on the card');
  assert.ok((await b.eval(badge(`.modal [data-card="${card}"]`))).guest);
  await b.screenshot(path.join(OUT, 'repo-invite.png'));
  await b.eval(`document.querySelector('.modal .close').click()`);
}

async function kanbanChecks(b, url) {
  const epic = Number(autoEpic('Kanban', '🧭'));
  cliAs('cli', ['epic', 'validate', String(epic)]);
  kanbanEpic = epic;
  const sub = (emp, title, extra) => Number(cliAs(`skipper-${epic}`, ['add', '--parent', String(epic), '--fingerprint', emp,
    '--title', title, '--complexity', 'easy', ...extra]).trim());
  const prUrl = 'https://github.com/acme/app/pull/88';
  const p = sub('kanban:prop', 'feat: <img src=x onerror="window.__pwned=50">', []);
  const pr = sub('kanban:pr', 'feat: with PR', ['--state', 'in-review', '--pr', prUrl]);
  {
    const kdb = new DatabaseSync(path.join(APP, 'board.db'));
    const at = new Date().toISOString().replace(/\.\d+Z$/, 'Z');
    kdb.prepare(`INSERT INTO reviews (pr_key, sha, task_id, session, launched_at, ended_at, verdict, reason)
      VALUES (?, 'feedbee', ?, 's', ?, ?, 'ok', 'meets the expected result')`).run(prUrl, pr, at, at);
    kdb.prepare(`INSERT INTO prs (pr_key, repo, branch, sha, state, draft, checks, conflict, comments, reviews,
      threads, thread_comments, seen_at, sha_at) VALUES (?, '', 'feat/x', 'feedbee', 'open', 0, 'passed', 0, 0, 0, 0, 0, ?, ?)`).run(prUrl, at, at);
    kdb.close();
  }
  // Another agent locks the PR URL of a subtask, never its task id (guard of the epics).
  cliAs('unblocker', ['lock', prUrl, '--note', 'pawn']);
  const q = cliAs(`skipper-${epic}`, ['ask', String(p), '--question', 'Subtask to decide?', '--option', 'Yes']).trim();

  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt && document.querySelector('.epic-row[data-epic="${epic}"]')`, 'kanban epic');
  const tabsText = `${TASK_COUNTS}.join('|')`;
  for (const tab of TASK_FILTERS) {
    await tabTo(b, tab);
    assert.equal(await b.eval(`!!document.querySelector('tbody tr[data-id="${p}"], tbody tr[data-id="${pr}"]')`), false, `subtasks outside "${tab}"`);
  }
  await tabTo(b, 'active');
  assert.equal(await b.eval(`${D}.filterTasks('active').some((t) => t.parent_id === ${epic})`), false, '"Active" count without the subtasks');
  assert.equal(await b.eval(`document.querySelector('.epic-row[data-epic="${epic}"] .pill.warn').textContent`), '1 question', 'subtask question counted on the epic');

  await b.eval(`document.querySelector('.decisions .q[data-question="${q}"] [data-act="question-open"]').click()`);
  await waitFor(b, `location.hash === '#task=${p}' && document.querySelector('.modal [data-act="open-epic"]')`, 'question: subtask opened');
  await b.eval(`document.querySelector('.modal [data-act="open-epic"]').click()`);
  const card = (id) => `document.querySelector('.modal [data-card="${id}"]')`;
  const colOf = (id) => `(${card(id)} ? ${card(id)}.closest('[data-col]').dataset.col : null)`;
  await waitFor(b, `location.hash === '#task=${epic}' && ${card(p)}`, 'kanban of the epic');
  const cols = await b.eval(`[...document.querySelectorAll('.modal [data-kanban] .kb-col')].map((s) => {
    const h = document.getElementById(s.getAttribute('aria-labelledby'));
    return s.dataset.col + ':' + (h ? h.querySelector('.badge').textContent : '?'); })`);
  assert.deepEqual(cols, ['proposed:Proposed', 'ready:Ready', 'in-progress:In progress', 'in-review:In review', 'merged:Merged'], 'columns in flow order, with titles');
  assert.equal(await b.eval(colOf(p)), 'proposed');
  assert.equal(await b.eval(colOf(pr)), 'in-review');
  const c = await b.eval(`(() => { const el = ${card(pr)}; return { link: el.querySelector('a[target="_blank"]').getAttribute('href'),
    verdict: el.querySelector('.verdict').textContent, lock: el.querySelector('[data-lock]').textContent }; })()`);
  assert.ok(c.link === prUrl && c.verdict === '✅' && /^🔒 unblocker · /.test(c.lock), JSON.stringify(c));
  const cp = await b.eval(`(() => { const el = ${card(p)}; return { title: el.querySelector('.kb-title').textContent, imgs: el.querySelectorAll('img').length,
    q: el.querySelector('[data-card-questions]').textContent, cx: el.querySelector('.kb-meta span').textContent }; })()`);
  assert.ok(cp.title.includes('<img src=x') && cp.imgs === 0 && cp.q === '❓ 1' && cp.cx === '🟢', JSON.stringify(cp));
  assert.deepEqual(await b.eval(`[...${card(p)}.querySelectorAll('[data-row-acts] button')].map((x) => x.dataset.act + ':' + x.disabled + ':' + x.getAttribute('aria-label'))`),
    ['ready:false:Ready', 'ignored:false:Reject'], 'card buttons: the row buttons');
  await b.screenshot(path.join(OUT, 'kanban.png'));

  await b.eval(`${card(p)}.querySelector('[data-act="ready"]').click()`);
  await waitFor(b, `${colOf(p)} === 'ready' && !${card(p)}.querySelector('[data-act="ready"]') && ${card(p)}.querySelector('[data-act="pawn"]')`, 'card moved to "Ready"');
  assert.equal(await b.eval(`location.hash`), `#task=${epic}`, 'the card button does not open the subtask');
  assert.equal(await b.eval(`document.querySelector('.modal details.kb-rest').offsetParent === null`), true, 'collapsed area hidden without a rejected or paused task');
  await b.eval(`${card(p)}.querySelector('[data-act="ignored"]').click()`);
  await waitFor(b, `document.querySelector('[data-reject] [data-reason]')`, 'reason choice from a card');
  await b.eval(`document.querySelector('[data-reject] [data-reason="too-big"]').click()`);
  await waitFor(b, `${colOf(p)} === 'rest' && !${D}.busy`, 'rejected card in the collapsed area');
  assert.equal(await b.eval(`location.hash`), `#task=${epic}`, 'the reason does not leave the epic');
  await b.eval(`${card(pr)}.querySelector('[data-act="paused"]').click()`);
  await waitFor(b, `${colOf(p)} === 'rest' && ${colOf(pr)} === 'rest' && document.querySelector('.modal [data-act="kanban-rest"]').textContent === 'Rejected or paused (2)'`, 'rejected and paused in the collapsed area');
  assert.equal(await b.eval(`document.querySelector('.modal details.kb-rest').open`), false, 'area collapsed by default');
  await b.eval(`document.querySelector('.modal [data-act="kanban-rest"]').click()`);
  await waitFor(b, `document.querySelector('.modal details.kb-rest').open && ${card(pr)}.offsetParent !== null`, 'area expanded');
  assert.equal(await b.eval(`${D}.filterTasks('paused').some((t) => t.id === ${pr})`), false, 'paused subtask outside "Paused"');
  assert.ok((await b.eval(tabsText)).includes('Paused (0)'), '"Paused" count without the subtask');

  await b.eval(`${card(pr)}.querySelector('[data-act="resume"]').click()`);
  await waitFor(b, `${colOf(pr)} === 'in-review'`, 'card resumed in its column');
  await b.eval(`${card(pr)}.querySelector('.kb-title').focus(); document.activeElement.click()`);
  await waitFor(b, `location.hash === '#task=${pr}' && document.querySelector('.modal [data-act="open-epic"]')`, 'card opened with the keyboard');
  await b.eval(`document.querySelector('.modal [data-act="open-epic"]').click()`);
  await waitFor(b, `${card(p)}`, 'back to the kanban');
  await b.eval(`${card(p)}.click()`);
  await waitFor(b, `location.hash === '#task=${p}' && document.querySelector('.modal h2').textContent.includes('<img src=x')`, 'card opened with a click');
  await b.eval(`document.querySelector('.modal .close').click()`);
  cli(['unask', q]);
  cli(['unlock', prUrl]);
  assert.equal(await b.eval(`window.__pwned === undefined`), true);
}

let server = null;
// Activity: the metric cards and the agent rows of the feed, then the activity blocks of the
// "Results" tab, on rows written by SQL for agents that the other checks do not use.
async function activityChecks(b, url) {
  const day = (n) => new Date(Date.now() - n * 86400e3).toISOString().slice(0, 10);
  const today = day(0);
  const hostile = 'Removed 2 routes <img src=x onerror="window.__pwned=60">';
  const longTitle = 'Restyle in dark mode '.repeat(4).trim().padEnd(90, '!');
  assert.equal(longTitle.length, 90);
  const epic = Number(autoEpic(longTitle, '🖨️'));
  const db = new DatabaseSync(path.join(APP, 'board.db'));
  const task = db.prepare(`INSERT INTO tasks (fingerprint, title, agent, state, created_at, updated_at)
    VALUES (?, 'activity', 'usage', ?, ?, ?) RETURNING id`);
  const ids = [];
  [[today, 'proposed'], [today, 'proposed'], [today, 'in-review'], [day(3), 'merged'], [day(3), 'proposed'],
    [day(10), 'merged'], [day(10), 'merged']].forEach(([d, state], i) => {
    ids.push(task.get('activity:' + i, state, d + 'T00:00:01Z', d + 'T00:00:01Z').id);
  });
  const merge = db.prepare("INSERT INTO events (task_id, at, author, kind, body) VALUES (?, ?, 'cli', 'state', 'in-review → merged')");
  merge.run(ids[3], today + 'T00:00:02Z');
  merge.run(ids[5], day(7) + 'T00:00:01Z');
  merge.run(ids[6], day(7) + 'T00:00:01Z');
  const signal = db.prepare(`INSERT INTO signals (fingerprint, agent, title, first_day, last_day) VALUES (?, 'usage', 'route', ?, ?) RETURNING id`);
  const seen = db.prepare('INSERT INTO signal_days (signal_id, day, count) VALUES (?, ?, 1)');
  [today, today, day(5)].forEach((first, i) => seen.run(signal.get('activity:s' + i, first, today).id, today));
  const pass = db.prepare('INSERT INTO passes (agent, at, summary, outcome) VALUES (?, ?, ?, ?)');
  for (let i = 0; i < 4; i++) pass.run('usage', day(7) + 'T00:00:01Z', 'Last week', 'work');
  for (let i = 0; i < 2; i++) pass.run('usage', day(1) + 'T12:00:00Z', 'Yesterday', 'work');
  pass.run('usage-watch', today + 'T00:00:01Z', hostile, 'work');
  for (let i = 2; i < 10; i++) pass.run('usage-watch', today + 'T00:00:0' + i + 'Z', '', 'quiet');
  pass.run('support', today + 'T00:00:01Z', 'Support answered 1 ticket', 'work');
  pass.run('support', today + 'T00:00:02Z', 'Session ended, exit code 1, no pass published.', 'failed');
  pass.run('cartographer', today + 'T00:00:01Z', 'Map drawn', 'work');
  pass.run('cartographer', today + 'T00:00:02Z', 'Session ended, exit code 0, no pass published.', 'silent');
  pass.run('quiet-bot', today + 'T00:00:01Z', '', 'quiet');
  pass.run('quiet-bot', today + 'T00:00:02Z', '', 'quiet');
  pass.run('skipper-' + epic, today + 'T00:00:03Z', 'Plan written for the printer', 'work');
  const ask = db.prepare(`INSERT INTO questions (task_id, author, question, state, asked_at) VALUES (?, 'usage', ?, 'handled', ?)`);
  for (let i = 0; i < 5; i++) ask.run(ids[0], 'Q' + i + '?', today + 'T00:00:01Z');
  db.prepare(`INSERT INTO todos (task_id, author, kind, title, body, state, created_at) VALUES (?, 'usage', 'send', 'T', 'b', 'done', ?)`)
    .run(ids[0], today + 'T00:00:01Z');
  db.close();

  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt`, 'page loaded');
  await tabTo(b, 'activity');
  const pick = (v) => b.eval(`(() => { const s = document.querySelector('[data-filter="agent"]'); s.value = '${v}';
    s.dispatchEvent(new Event('change')); })()`);
  const row = (agent) => `document.querySelector('.feed-list li[data-agent="${agent}"]')`;
  const shown = (sel) => `(${sel} && ${sel}.offsetParent !== null)`;

  // "Cards of a day", "Day without activity": the cards follow the agent filter.
  await pick('usage');
  await waitFor(b, `document.querySelector('[data-metric="created"] strong').textContent === '3'`, 'cards of the agent', 15000);
  const cards = await b.eval(`Object.fromEntries([...document.querySelectorAll('.feed-cards [data-metric]')].map((c) => [c.dataset.metric, {
    value: c.querySelector('strong').textContent, sub: c.querySelector('[data-sub]') ? c.querySelector('[data-sub]').textContent : null,
    bars: [...c.querySelectorAll('.bar')].map((x) => x.style.height + (x.classList.contains('today') ? '!' : '')) }]))`);
  assert.deepEqual([cards.created.value, cards.open.value, cards.signals.value], ['3', '4', '3'], JSON.stringify(cards));
  assert.equal(cards.open.sub, '3 proposed · 1 in review');
  assert.equal(cards.signals.sub, '2 new');
  assert.equal(cards.created.bars.length, 14);
  assert.equal(cards.created.bars[13], '100%!', 'the bar of today is marked and the tallest');
  assert.deepEqual([cards.created.bars[12], cards.created.bars[10], cards.created.bars[3]], ['0%', '67%', '67%'],
    'a day without a task has a bar without height, at its place');

  // "Quiet passes after a work pass", "Passes of the week", hostile summary as text.
  assert.equal(await b.eval(`document.querySelectorAll('.feed-list li').length`), 1, 'the feed follows the filter');
  const usage = await b.eval(`(() => { const li = ${row('usage-watch')}; return { sum: li.querySelector('.feed-sum').textContent,
    since: li.querySelector('[data-since]').textContent, today: li.querySelector('[data-today]').textContent,
    bars: [...li.querySelectorAll('[data-bars] .bar')].map((x) => x.style.height + (x.classList.contains('today') ? '!' : '')),
    active: li.querySelectorAll('img, script').length, name: li.querySelector('.feed-name').textContent }; })()`);
  assert.equal(usage.sum, hostile);
  assert.equal(usage.active, 0, 'summary shown as text');
  assert.match(usage.since, /^· .+ · 8 quiet since$/);
  assert.equal(usage.today, '9 today');
  assert.equal(usage.name, 'usage');
  assert.deepEqual([usage.bars.length, usage.bars[6], usage.bars[5], usage.bars[4]], [7, '100%!', '22%', '0%'], 'the bar of today is the tallest');

  // "Failed session", "Silent session", "Agent with quiet passes only".
  await pick('');
  await waitFor(b, `${row('support')} && ${row('cartographer')} && ${row('quiet-bot')}`, 'rows of the agents');
  const state = (agent) => b.eval(`(() => { const li = ${row(agent)}; return { failed: li.querySelector('[data-failed]').offsetParent !== null,
    silent: li.querySelector('[data-silent]').offsetParent !== null, title: li.querySelector('[data-silent]').title,
    sum: li.querySelector('.feed-sum').textContent, since: li.querySelector('[data-since]').textContent }; })()`);
  assert.deepEqual(await state('support'), { failed: true, silent: false, title: 'no pass published', sum: 'Support answered 1 ticket',
    since: await b.eval(`'· ' + ${D}.when('${today}T00:00:01Z')`) });
  const carto = await state('cartographer');
  assert.deepEqual([carto.failed, carto.silent, carto.sum], [false, true, 'Map drawn']);
  const bot = await state('quiet-bot');
  assert.deepEqual([bot.failed, bot.silent, bot.sum, bot.since], [false, false, 'no work pass in 7 days', '· 2 quiet']);
  assert.equal(await b.eval(`[...document.querySelectorAll('.feed .pill')].some((x) => /your turn/.test(x.textContent))`), false);

  // "Long epic title", "Narrow window".
  const sk = await b.eval(`(() => { const li = ${row('skipper-' + epic)}; const n = li.querySelector('.feed-name');
    return { name: n.textContent, title: n.title, ico: li.querySelector('.feed-ico').textContent, h: li.getBoundingClientRect().height,
      sumTop: li.querySelector('.feed-sum').getBoundingClientRect().top - n.getBoundingClientRect().top }; })()`);
  assert.deepEqual([sk.name, sk.title, sk.ico], ['skipper 🖨️', longTitle, '⛵']);
  assert.ok(sk.h < 40 && Math.abs(sk.sumTop) < 8, 'the summary stays on the line of the name: ' + JSON.stringify(sk));
  await b.viewport(700, 900);
  const narrow = await b.eval(`({ rows: document.querySelectorAll('.feed-list li').length, page: document.documentElement.scrollWidth, win: innerWidth,
    tall: [...document.querySelectorAll('.feed-list li')].filter((li) => li.getBoundingClientRect().height >= 40).length })`);
  assert.ok(narrow.rows >= 10 && narrow.page <= narrow.win && narrow.tall === 0, 'no horizontal scroll at 700 pixels: ' + JSON.stringify(narrow));
  await b.screenshot(path.join(OUT, 'feed-narrow.png'));
  await b.viewport(1400, 900);
  await b.screenshot(path.join(OUT, 'feed-metrics.png'));

  assert.equal(await b.eval(`!!document.querySelector('.week-cards, [data-week]')`), false, 'no card of the week outside "Results"');
  await pick('usage');
  await passListChecks(b, hostile);
  assert.equal(await b.eval(`window.__pwned === undefined`), true);
  await pick('');
  // Change agent-unit-limits, "Unit killed by the OOM killer": a pass in progress, then the stop
  // hook `agent-end` of its killed unit. The page shows it failed, no longer in progress.
  const killDb = new DatabaseSync(path.join(APP, 'board.db'));
  killDb.prepare('INSERT INTO passes (agent, at, summary, session) VALUES (?, ?, ?, ?)')
    .run('unblocker-watch', today + 'T23:59:59Z', 'Woken by the tick: 6 event(s), in progress.', 'sess-oom');
  killDb.close();
  const reload = () => b.eval(`(${D}.load(), ${D}.loadInfo(), true)`);
  await reload();
  const killed = `document.querySelector('[data-pass="unblocker-watch"]')`;
  await waitFor(b, `${killed} && ${killed}.dataset.outcome === 'running'`, 'pass in progress');
  assert.ok((await b.eval(`${killed}.textContent`)).includes('in progress'));
  const runs = path.join(APP, 'runs');
  fs.mkdirSync(runs, { recursive: true });
  const runFile = path.join(runs, 'oom-unblocker-watch.json');
  fs.writeFileSync(runFile, JSON.stringify({ routine: 'unblocker-watch', kind: 'wake-events', mode: 'local', session_id: 'sess-oom',
    argv: [], cwd: APP, stdin: null, log: path.join(runs, 'oom-unblocker-watch.log'), author: 'timer', agent_env: 'unblocker' }));
  execFileSync(CSB, ['--root', APP, 'agent-end', runFile], { encoding: 'utf8', env: { ...CLI_ENV, SERVICE_RESULT: 'oom-kill' } });
  await reload();
  await waitFor(b, `${killed}.dataset.outcome === 'failed'`, 'pass closed by agent-end');
  const closed = await b.eval(`${killed}.textContent.replace(/\\s+/g, ' ')`);
  assert.ok(closed.includes('Unit stopped (oom-kill) before the end, no pass published.') && !closed.includes('in progress'), closed);
  assert.equal(await b.eval(`${killed}.querySelectorAll('img, script').length`), 0);
  await b.screenshot(path.join(OUT, 'passes.png'));
  await tabTo(b, 'active');
  cliAs('cli', ['update', String(epic), '--state', 'merged']);
}

async function passListChecks(b, hostile) {
  await tabTo(b, 'activity');
  await waitFor(b, `document.querySelectorAll('[data-pass]').length === 3`, 'work passes of the agent');
  const passes = () => b.eval(`[...document.querySelectorAll('[data-pass]')].map((li) => ({ outcome: li.dataset.outcome,
    text: li.textContent.replace(/\\s+/g, ' ').trim(), active: li.querySelectorAll('img, script').length }))`);
  const toggle = `document.querySelector('[data-act="show-quiet"]')`;
  let list = await passes();
  // spec: board-page / Passes in the "Activity & events" tab / List under the events
  assert.ok(await b.eval(`!!(document.querySelector('#wakes-panel').compareDocumentPosition(document.querySelector('[data-pass]'))
    & Node.DOCUMENT_POSITION_FOLLOWING)`), 'the list stands under the events');
  assert.deepEqual(list.map((p) => p.outcome), ['work', 'work', 'work'], 'quiet passes hidden');
  assert.equal(await b.eval(`${toggle}.textContent`), 'Show 8 quiet passes');
  // spec: board-page / Passes in the "Activity & events" tab / Hostile summary in the list
  assert.ok(list[0].text.includes(hostile) && list[0].active === 0, list[0].text);
  assert.equal(await b.eval(`window.__pwned === undefined`), true);
  await b.eval(`${toggle}.click()`);
  await waitFor(b, `document.querySelectorAll('[data-pass]').length === 11`, 'quiet passes shown');
  list = await passes();
  assert.equal(list[0].outcome, 'quiet', 'newest first');
  await b.eval(`${toggle}.click()`);
  await waitFor(b, `document.querySelectorAll('[data-pass]').length === 3`, 'quiet passes hidden again');
}

// "Results" tab: cards of the week, comparison, table of the agents. Every date is the first second
// of a week, or the last one of the previous week: the checks hold on any day.
async function weekChecks(b, url) {
  const iso = (t) => new Date(t).toISOString().slice(0, 19) + 'Z';
  const now = new Date();
  const monday = Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate() - ((now.getUTCDay() + 6) % 7)) + 1000;
  const HOUR = 3600e3;
  const lastMonday = monday - 7 * 24 * HOUR;
  const lastSunday = monday - 2000;
  const old = monday - 40 * 24 * HOUR;
  const day = (t) => iso(t).slice(0, 10);
  const one = Number(autoEpic('Week one', '🥇'));
  const two = Number(autoEpic('Week two', '🥈'));
  const db = new DatabaseSync(path.join(APP, 'board.db'));
  const add = db.prepare(`INSERT INTO tasks (fingerprint, title, agent, parent_id, state, created_at, updated_at)
    VALUES (?, 'week', ?, ?, 'merged', ?, ?) RETURNING id`);
  const event = db.prepare("INSERT INTO events (task_id, at, author, kind, body) VALUES (?, ?, 'timer', 'state', ?)");
  let n = 0;
  const merged = (agent, parent, at, hours) => {
    const id = add.get('week:' + n++, agent, parent, iso(old), iso(old)).id;
    if (hours) event.run(id, iso(at - hours * HOUR), 'ready → in-review');
    event.run(id, iso(at), 'in-review → merged');
    return id;
  };
  const ids = [1, 2, 4, 9].map((h) => merged('cartographer', null, monday, h));
  ids.push(merged('cartographer', null, lastMonday, 1), merged('cartographer', null, lastSunday, 1));
  const outcome = db.prepare("INSERT INTO outcomes (task_id, merged_at, rule, result, result_at) VALUES (?, ?, 'r', ?, ?)");
  ['confirmed', 'confirmed', 'confirmed', 'persistent', 'no-proof', 'no-proof']
    .forEach((r, i) => outcome.run(ids[i], iso(old), r, iso(monday)));
  const ask = db.prepare("INSERT INTO questions (task_id, author, question, state, asked_at) VALUES (?, 'cartographer', ?, 'handled', ?)");
  for (let i = 0; i < 5; i++) ask.run(ids[0], 'Q' + i + '?', iso(monday));
  db.prepare("INSERT INTO todos (task_id, author, kind, title, body, state, created_at) VALUES (?, 'cartographer', 'send', 'T', 'b', 'done', ?)")
    .run(ids[0], iso(monday));
  const signal = db.prepare("INSERT INTO signals (fingerprint, agent, title, first_day, last_day, backlog) VALUES (?, ?, 's', ?, ?, ?) RETURNING id");
  const seen = db.prepare('INSERT INTO signal_days (signal_id, day, count) VALUES (?, ?, 1)');
  [[old, 0], [monday, 0], [old, 1]].forEach(([first, backlog], i) =>
    seen.run(signal.get('week:s' + i, 'cartographer', day(first), day(monday), backlog).id, day(monday)));
  seen.run(signal.get('week:asleep', 'asleep-bot', day(old), day(old), 0).id, day(old));
  const pass = db.prepare('INSERT INTO passes (agent, at, summary, outcome) VALUES (?, ?, ?, ?)');
  // `activityChecks` already gave two passes of today to this agent: 11 in all.
  for (let i = 0; i < 8; i++) pass.run('cartographer', iso(monday), 'p', 'work');
  pass.run('cartographer', iso(monday), 'p', 'failed');
  pass.run('runner-bot', iso(monday), 'p', 'work');
  merged('skipper', one, monday, 1);
  merged('skipper', two, monday, 1);
  merged('skipper', two, monday, 1);
  db.prepare("INSERT INTO collect_runs (source, at, seen_count) VALUES ('week-source', ?, 1)").run(iso(monday));
  db.close();

  const pick = (v) => b.eval(`(() => { const s = document.querySelector('[data-filter="agent"]'); s.value = '${v}';
    s.dispatchEvent(new Event('change')); })()`);
  const open = async () => {
    await b.navigate(url);
    await waitFor(b, `${D}.loadedAt`, 'page loaded');
    await tabTo(b, 'results');
    await pick('cartographer');
    await waitFor(b, `document.querySelectorAll('[data-week-agent]').length === 1`, 'table of the agent', 15000);
  };
  const cards = () => b.eval(`Object.fromEntries([...document.querySelectorAll('[data-week]')].map((c) => {
    const text = (s) => { const x = c.querySelector(s); return x ? x.textContent.replace(/\\s+/g, ' ').trim() : null; };
    return [c.dataset.week, { value: text('strong'), sub: text('[data-sub]'), proof: text('[data-proof]'), prev: text('[data-prev]') }]; }))`);
  const cells = (agent) => b.eval(`Object.fromEntries([...document.querySelectorAll('[data-week-agent="${agent}"] [data-stat]')]
    .map((td) => [td.dataset.stat, td.textContent.replace(/\\s+/g, ' ').trim()]))`);
  await open();

  let c = await cards();
  // spec: board-page / Cards of the week / Cards of an agent
  assert.deepEqual([c.merged.value, c.delay.value, c.unasked.value, c.unasked.sub], ['4', '3 h', '75%', '3 of 4'], JSON.stringify(c));
  // spec: board-page / Cards of the week / Problem gone, with the merges without proof
  assert.deepEqual([c.gone.value, c.gone.sub, c.gone.proof], ['75%', '3 of 4', '2 without proof']);
  // spec: board-page / Cards of the week / Card without a case
  assert.equal(c.review.value, '—');
  // spec: board-page / Comparison with the previous week / Default comparison
  assert.equal(c.merged.prev, '1 at the same point last week');
  assert.equal(await b.eval(`document.querySelector('[data-compare="same"]').getAttribute('aria-pressed')`), 'true');

  // spec: board-page / Table of the agents / Row of a resident
  assert.deepEqual(await cells('cartographer'), { merged: '4 (1)', gone: '3 / 1', signals: '3 (0) 1 new · 1 backlog', requests: '6 (0)',
    failed: '1 / 11' });

  // spec: board-page / Comparison with the previous week / Full previous week
  await b.eval(`document.querySelector('[data-compare="full"]').click()`);
  await waitFor(b, `document.querySelector('[data-week="merged"] [data-prev]').textContent.trim() === '2 last week'`, 'full previous week');
  await open();
  c = await cards();
  assert.equal(c.merged.prev, '2 last week', 'the choice survives a reload');
  assert.equal((await cells('cartographer')).merged, '4 (2)');
  assert.equal(await b.eval(`document.querySelector('[data-compare="full"]').getAttribute('aria-pressed')`), 'true');
  await b.eval(`document.querySelector('[data-compare="same"]').click()`);

  await pick('');
  await waitFor(b, `document.querySelector('[data-week-agent="runner-bot"]')`, 'every agent');
  // spec: board-page / Content of the "Results" tab / Order of the "Results" tab
  assert.deepEqual(await b.eval(`(() => { const p = document.getElementById('results-panel');
    const before = (x, y) => !!(p.querySelector(x).compareDocumentPosition(p.querySelector(y)) & Node.DOCUMENT_POSITION_FOLLOWING);
    return [before('[data-week]', 'table'), before('table', '[data-epics]'), before('[data-epics]', '[data-collect-result]'), p.querySelectorAll('table.week-agents').length,
      p.querySelectorAll('[data-pass]').length]; })()`), [true, true, true, 1, 0]);
  // spec: board-page / Table of the agents / Row of an agent without a task
  const runner = await cells('runner-bot');
  assert.deepEqual([runner.merged, runner.gone, runner.failed], ['—', '—', '0 / 1']);
  // spec: board-page / Table of the agents / Agent with nothing to show
  assert.equal(await b.eval(`!!document.querySelector('[data-week-agent="asleep-bot"]')`), false);

  // spec: board-page / Skippers in one row / Unfold the skippers
  await pick('skipper');
  await waitFor(b, `document.querySelector('[data-week-agent="skippers"]')`, 'one row for the skippers');
  assert.equal(await b.eval(`document.querySelectorAll('[data-week-agent^="skipper-"]').length`), 0, 'folded by default');
  await b.eval(`document.querySelector('[data-act="skippers"]').click()`);
  await waitFor(b, `document.querySelector('[data-week-agent="skipper-${two}"]')`, 'one row per skipper');
  const count = (agent) => b.eval(`parseInt(document.querySelector('[data-week-agent="${agent}"] [data-stat="merged"]').textContent, 10)`);
  assert.deepEqual([await count('skipper-' + one), await count('skipper-' + two)], [1, 2]);
  // The other checks also merge subtasks: the group is the sum of every skipper on the page.
  assert.equal(await count('skippers'), await b.eval(`[...document.querySelectorAll('[data-week-agent^="skipper-"] [data-stat="merged"]')]
    .reduce((sum, td) => sum + (parseInt(td.textContent, 10) || 0), 0)`));
  assert.equal(await b.eval(`document.querySelector('[data-week-agent="skipper-${two}"]').textContent.includes('🥈')`), true);

  await pick('');
  await b.screenshot(path.join(OUT, 'results.png'));
  await tabTo(b, 'active');
  cliAs('cli', ['update', String(one), '--state', 'merged']);
  cliAs('cli', ['update', String(two), '--state', 'merged']);
}

// Automatic epics of the "Results" tab: who acts next, the late mark, the filter.
async function epicStatsChecks(b, url) {
  const old = new Date(Date.now() - 7 * 86400e3).toISOString().slice(0, 19) + 'Z';
  const later = new Date(Date.now() + 7 * 86400e3).toISOString().slice(0, 19) + 'Z';
  const [yours, planned, alone] = [['Waits for you', '🥝'], ['Waits for a date', '🍋'], ['Forgotten', '🍇']]
    .map(([title, emoji]) => Number(autoEpic(title, emoji)));
  const all = [yours, planned, alone];
  const db = new DatabaseSync(path.join(APP, 'board.db'));
  const add = db.prepare(`INSERT INTO tasks (fingerprint, title, agent, parent_id, state, pr_url, created_at, updated_at)
    VALUES (?, 'part', 'skipper', ?, ?, ?, ?, ?) RETURNING id`);
  const event = db.prepare("INSERT INTO events (task_id, at, author, kind, body) VALUES (?, ?, 'timer', 'state', 'in-review → merged')");
  for (const epic of all) {
    db.prepare("UPDATE tasks SET state = 'in-progress', skipper_mode = 'auto', created_at = ? WHERE id = ?").run(old, epic);
    // No event of the creation left: only the rows of this check say who acts next.
    db.prepare("DELETE FROM wakes WHERE agent = ?").run('skipper-' + epic);
    event.run(add.get('epic-stats:' + epic, epic, 'merged', null, old, old).id, old);
  }
  for (const n of [9701, 9702]) {
    const pr = 'https://github.com/acme/app/pull/' + n;
    const id = add.get('epic-stats:' + n, yours, 'in-review', pr, old, old).id;
    db.prepare(`INSERT INTO prs (pr_key, repo, branch, sha, state, draft, checks, conflict, comments, reviews, threads, thread_comments, seen_at)
      VALUES (?, 'acme/app', 'b', 's', 'open', 1, 'passed', 0, 0, 0, 0, 0, 'x')`).run(pr);
    db.prepare("INSERT INTO reviews (pr_key, sha, task_id, launched_at, ended_at, verdict) VALUES (?, 's', ?, ?, ?, 'ok')").run(pr, id, old, old);
  }
  db.prepare("INSERT INTO schedules (target_kind, target, at, author, created_at) VALUES ('skipper', ?, ?, 'cli', ?)").run(String(planned), later, old);
  db.close();

  const pick = (v) => b.eval(`(() => { const s = document.querySelector('[data-filter="agent"]'); s.value = '${v}';
    s.dispatchEvent(new Event('change')); })()`);
  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt`, 'page loaded');
  await pick('');
  await tabTo(b, 'results');
  const at = (epic) => `document.querySelector('[data-epic-row="${epic}"]')`;
  await waitFor(b, all.map(at).join(' && '), 'one row per automatic epic', 15000);
  const read = (epic) => b.eval(`(() => { const r = ${at(epic)}; const cell = (k) => r.querySelector('[data-stat="' + k + '"]').textContent.replace(/\\s+/g, ' ').trim();
    return { late: r.hasAttribute('data-late'), next: cell('next'), progress: cell('progress') }; })()`);
  // spec: board-page / Automatic epics in the "Results" tab / Two epics that stopped merging
  assert.deepEqual(await read(yours), { late: true, next: 'You · 2 PRs', progress: '1 / 3' });
  const wait = await read(planned);
  assert.equal(wait.late, false, 'a scheduled pass is no delay');
  assert.ok(wait.next.startsWith('Skipper') && wait.next.includes(await b.eval(`${D}.date('${later}')`)), wait.next);
  // spec: board-page / Automatic epics in the "Results" tab / Epic with nobody
  const lost = await read(alone);
  assert.ok(lost.late && lost.next.startsWith('Nobody') && lost.next.includes('no open subtask'), JSON.stringify(lost));
  assert.equal(await b.eval(`['days', 'passes', 'questions', 'rejected'].every((k) => document.querySelector('[data-epic-sum="' + k + '"]'))`), true);
  // spec: board-page / Automatic epics in the "Results" tab / Filter on a resident
  await pick('cartographer');
  await waitFor(b, `!document.querySelector('[data-epics]')`, 'no epic for a resident');
  await pick('skipper');
  await waitFor(b, at(yours), 'epics with the filter of the skippers');
  await b.screenshot(path.join(OUT, 'results-epics.png'));
  await b.eval(`${at(yours)}.click()`);
  await waitFor(b, `location.hash === '#task=${yours}'`, 'the row opens the epic');
  await b.eval(`document.querySelector('.modal .close').click()`);
  await pick('');
  await tabTo(b, 'active');
  // The later checks count the PRs and the schedules.
  const clean = new DatabaseSync(path.join(APP, 'board.db'));
  clean.exec(`DELETE FROM prs WHERE pr_key LIKE '%/970_'; DELETE FROM reviews WHERE pr_key LIKE '%/970_';
    DELETE FROM schedules WHERE target = '${planned}'; UPDATE tasks SET state = 'ignored' WHERE fingerprint IN ('epic-stats:9701', 'epic-stats:9702')`);
  clean.close();
  for (const epic of all) cliAs('cli', ['update', String(epic), '--state', 'merged']);
}

// Collects: a row in the feed for a failed source only, one row per source in the "Results" tab,
// failure and hostile error as text, collector pass in the feed.
async function collectChecks(b, url) {
  const dir = path.join(APP, 'collectors');
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, 'clean.sh'), '#!/bin/sh\necho \'{"fingerprint":"clean:1","title":"clean"}\'\necho \'not json\'\n', { mode: 0o755 });
  fs.writeFileSync(path.join(dir, 'crash.sh'), '#!/bin/sh\necho \'<img src=x onerror="window.__pwned=40">\' >&2\nexit 5\n', { mode: 0o755 });
  fs.writeFileSync(path.join(dir, 'clean.json'), JSON.stringify({ argv: ['./clean.sh'], author: 'owl' }));
  fs.writeFileSync(path.join(dir, 'crash.json'), JSON.stringify({ argv: ['./crash.sh'], author: 'owl' }));
  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt`, 'page loaded');
  await tabTo(b, 'activity');
  assert.equal(await b.eval(`document.querySelectorAll('[data-collect]').length`), 0, 'no row without a collect');
  cli(['collect', 'clean']);
  assert.throws(() => cli(['collect', 'crash']), 'collect failed: code 2');
  await waitFor(b, `document.querySelectorAll('[data-collect]').length === 1 && ${D}.collects.length === 2`, 'one row for the failed source', 15000);
  const rows = await b.eval(`[...document.querySelectorAll('[data-collect]')].map((li) => ({ source: li.dataset.collect,
    text: li.textContent.replace(/\\s+/g, ' '), failed: li.querySelector('[data-collect-failed]').offsetParent !== null,
    active: li.querySelectorAll('img, script').length }))`);
  assert.deepEqual(rows.map((r) => r.source), ['crash'], 'a collect that succeeds has no row in the feed');
  assert.ok(rows[0].failed && rows[0].text.includes('exit code 5: <img src=x onerror="window.__pwned=40">'), rows[0].text);
  assert.equal(rows[0].active, 0, 'error shown as text');
  await tabTo(b, 'results');
  await waitFor(b, `document.querySelectorAll('[data-collect-result]').length === 2`, 'one row per source in "Results"');
  const all = await b.eval(`[...document.querySelectorAll('[data-collect-result]')].map((li) => ({ source: li.dataset.collectResult,
    text: li.textContent.replace(/\\s+/g, ' '), active: li.querySelectorAll('img, script').length }))`);
  assert.deepEqual(all.map((r) => r.source), ['clean', 'crash']);
  assert.ok(all[0].text.includes('2 seen · 1 new · 0 due · 1 refused'), all[0].text);
  assert.ok(all[1].text.includes('<img src=x onerror="window.__pwned=40">') && all[1].active === 0, all[1].text);
  await tabTo(b, 'activity');
  await waitFor(b, `[...document.querySelectorAll('.feed-list li')].some((li) => li.dataset.agent === 'collector'
    && li.querySelector('.feed-ico').textContent === '📥' && li.querySelector('.feed-name').textContent === 'collector')`, 'collector pass in the feed');
  await waitFor(b, `document.querySelector('.outage[data-outage="collect:crash"]')`, 'collect outage');
  assert.equal(await b.eval(`window.__pwned === undefined`), true);
  await b.screenshot(path.join(OUT, 'collects.png'));
  cli(['outage', 'resolve', 'collect:crash']);
  await tabTo(b, 'active');
}

// Results: `csb outcome` on two tasks merged 20 days ago (signal seen again 10 days ago,
// signal seen only before the merge), results of the agent in the tab, question and pass of the auditor
// role under the name and icon of residents.json.
async function resultsChecks(b, url) {
  const day = (n) => new Date(Date.now() - n * 86400e3).toISOString().slice(0, 10);
  const ids = ['res:back', 'res:gone'].map((e) => cli(['add', '--fingerprint', e, '--title', 'fix: ' + e, '--agent', 'owl',
    '--complexity', 'easy', '--state', 'merged']).trim());
  // `csb event` refuses the kinds of the engine: the merge 20 days ago goes in by SQL.
  const db = new DatabaseSync(path.join(APP, 'board.db'));
  const merge = db.prepare("INSERT INTO events (task_id, at, author, kind, body) VALUES (?, ?, 'cli', 'state', 'in-review → merged')");
  for (const id of ids) merge.run(Number(id), day(20) + 'T10:00:00Z');
  db.close();
  cli(['add', '--fingerprint', 'res:refusal', '--title', 'refusal', '--agent', 'owl', '--complexity', 'easy']);
  cli(['update', 'res:refusal', '--state', 'ignored', '--closed-reason', 'too-big']);
  cliAs('owl', ['signal', 'note', 'res:back', '--title', 'Error that comes back', '--day', day(10)]);
  cliAs('owl', ['signal', 'note', 'res:gone', '--title', 'Error gone', '--day', day(25)]);
  cli(['outcome']);
  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt`, 'page loaded');
  await tabTo(b, 'results');
  // x-show applies the tab change after the render: wait for the state, not for a delay.
  await waitFor(b, `!document.getElementById('tasks-panel') && !document.getElementById('signals-panel')
    && document.getElementById('results-panel').offsetParent !== null`, 'only the active panel is built');
  const cells = await b.eval(`[...document.querySelectorAll('[data-week-agent="owl"] [data-stat="gone"]')].map((td) => td.textContent)`);
  assert.deepEqual(cells, ['1 / 1'], 'one problem gone, one back');
  await tabTo(b, 'activity');
  await waitFor(b, `[...document.querySelectorAll('.feed-list li')].some((li) => li.dataset.agent === 'auditor'
    && li.querySelector('.feed-ico').textContent === '🔬' && li.querySelector('.feed-name').textContent === 'auditor')`, 'auditor pass in the feed');
  // A persistent outcome asks nothing: the signal goes back to the due list.
  assert.deepEqual(JSON.parse(cli(['questions', '--by', 'auditor', '--json'])), [], 'no question of the auditor');
  await tabTo(b, 'active');
}

// History of the modal: one line per event, the most recent first, unfolded by a click and kept at
// reload, filter "Operator and decisions" by default and kept by the tab; rough cost of the render.
// A pawn report is data: the answer of the pawn shows as text in the history, and no script runs.
async function reportChecks(b, url) {
  const id = Number(cli(['add', '--fingerprint', 'test:report', '--title', 'fix: report', '--agent', 'sentinel',
    '--complexity', 'easy']).trim());
  const out = path.join(FAKE_OUT, 'stdout');
  fs.writeFileSync(out, 'Done: <script>window.__pwned = 40</script>\n<img src=x onerror="window.__pwned = 41">\n'
    + 'outcome: drop\nreason: <img src=x onerror=alert(1)> already fixed <b>elsewhere</b>\n');
  try {
    execFileSync(CSB, ['--root', APP, '--author', 'cli', 'launch', String(id), '--mode', 'local'],
      { encoding: 'utf8', env: { ...CLI_ENV, FAKE_CLAUDE_OUT: FAKE_OUT } });
    const reported = () => JSON.parse(cli(['show', String(id), '--json'])).events.some((e) => e.kind === 'report');
    for (let i = 0; i < 200 && !reported(); i++) await new Promise((r) => setTimeout(r, 100));
    assert.ok(reported(), 'report of the local pawn recorded');
  } finally { fs.unlinkSync(out); }
  await b.navigate(url + '#task=' + id);
  await waitFor(b, `document.querySelector('.modal')`, 'dialog of the reported task');
  await b.eval(`document.querySelector('.modal [data-history-filter="all"]').click()`);
  await waitFor(b, `(${UNFOLD}, [...document.querySelectorAll('.modal .events > li .md')].some((x) => x.textContent.includes('Pawn report: outcome')))`,
    'report unfolded', 15000);
  const r = await b.eval(`(() => {
    const md = [...document.querySelectorAll('.modal .events > li .md')].find((x) => x.textContent.includes('Pawn report: outcome'));
    return { text: md.textContent, active: md.querySelectorAll('script, img, [onerror]').length,
      pwned: window.__pwned === undefined ? null : window.__pwned };
  })()`);
  assert.ok(r.text.includes('<script>window.__pwned = 40</script>') && r.text.includes('<img src=x onerror='), r.text);
  assert.ok(r.text.includes('Reason: <img src=x onerror=alert(1)> already fixed <b>elsewhere</b>'), 'hostile reason as text: ' + r.text);
  assert.equal(r.active, 0, 'no script and no image from the report');
  assert.equal(r.pwned, null, 'no script of the report runs');
  assert.equal(JSON.parse(cli(['show', String(id), '--json'])).state, 'proposed', 'drop: back to proposed');
  await b.eval(`document.querySelector('.modal .close').click()`);
  await waitFor(b, `!document.querySelector('.modal')`, 'close');

  // The verdict of a pawn that stops: a reason of 1,500 characters, whole in the history, cut on the
  // folded line, and the page keeps its width.
  const long = Number(cli(['add', '--fingerprint', 'test:long-reason', '--title', 'fix: long reason', '--agent', 'sentinel',
    '--complexity', 'easy']).trim());
  const verdict = 'Found the cause in the importer. ' + 'w'.repeat(1500 - 33);
  fs.writeFileSync(out, `Nothing pushed.\noutcome: replan\nreason: ${verdict}\n`);
  try {
    execFileSync(CSB, ['--root', APP, '--author', 'cli', 'launch', String(long), '--mode', 'local'],
      { encoding: 'utf8', env: { ...CLI_ENV, FAKE_CLAUDE_OUT: FAKE_OUT } });
    const reported = () => JSON.parse(cli(['show', String(long), '--json'])).events.some((e) => e.kind === 'report');
    for (let i = 0; i < 200 && !reported(); i++) await new Promise((r) => setTimeout(r, 100));
    assert.ok(reported(), 'report with a long reason recorded');
  } finally { fs.unlinkSync(out); }
  await b.navigate(url);
  await waitFor(b, `document.querySelector('tbody tr[data-id="${long}"]')`, 'row of the task with a long reason');
  const width = await b.eval(`document.documentElement.scrollWidth <= innerWidth + 1`);
  assert.ok(width, 'a long reason does not widen the page');
  await b.navigate(url + '#task=' + long);
  await waitFor(b, `document.querySelector('.modal [data-history-filter="all"]')`, 'dialog of the long reason');
  await b.eval(`document.querySelector('.modal [data-history-filter="all"]').click()`);
  const firsts = await b.eval(`[...document.querySelectorAll('.modal .events .ev-first')].map((x) => x.textContent.length)`);
  assert.ok(firsts.every((n) => n <= 160), 'folded lines cut: ' + firsts);
  await waitFor(b, `(${UNFOLD}, [...document.querySelectorAll('.modal .events > li .md')].some((x) => x.textContent.includes(${JSON.stringify(verdict)})))`,
    'the reason in full in the history', 15000);
  await b.eval(`document.querySelector('.modal .close').click()`);
  await waitFor(b, `!document.querySelector('.modal')`, 'close');
}

// PR slots in the header ("No limit", then "Slots full" on a second server whose config has
// `open_prs_max`), and the links of a follow-up task to its earlier try.
async function slotChecks(b, url) {
  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt && ${D}.slots`, 'slots loaded');
  assert.equal(await b.eval(`${D}.slots.max`), null);
  assert.equal(await b.eval(`!!document.querySelector('[data-slots]')`), false, 'no limit: no slot count');
  const cfgPath = path.join(APP, 'config.json');
  const cfg = fs.readFileSync(cfgPath, 'utf8');
  fs.writeFileSync(cfgPath, JSON.stringify({ ...JSON.parse(cfg), open_prs_max: 15 }));
  const db = new DatabaseSync(path.join(APP, 'board.db'));
  const ins = db.prepare(`INSERT INTO prs (pr_key, repo, branch, sha, state, draft, checks, conflict, comments,
    reviews, threads, thread_comments, seen_at) VALUES (?, 'acme/app', 'b', 's', 'open', 0, 'none', 0, 0, 0, 0, 0, 'x')`);
  for (let i = 0; i < 15; i++) ins.run(`https://github.com/acme/app/pull/${800 + i}`);
  const second = await startServer();
  try {
    await b.navigate(second.url);
    await waitFor(b, `document.querySelector('[data-slots]')`, 'slot count in the header');
    const h = await b.eval(`(() => { const s = document.querySelector('[data-slots]');
      return { text: s.textContent.trim(), full: s.dataset.slotsFull, title: s.title }; })()`);
    // Earlier checks leave other open PRs and pawns without a PR: 15 or more slots are used.
    // spec: board-page / PR slots in the header / Slots full
    const s = await b.eval(`({ ...${D}.slots })`);
    assert.ok(s.used >= 15, JSON.stringify(h));
    assert.equal(h.text, `⛔ ${s.open} open PRs${s.starting ? ` + ${s.starting} starting` : ''} / 15`, JSON.stringify(h));
    assert.equal(h.full, 'full');
    assert.match(h.title, /no free slot/);
    // spec: board-page / PR slots in the header / Pawns without a PR yet
    // spec: board-page / PR slots in the header / No pawn on its way
    const label = (open, starting) => b.eval(`(async () => { const d = ${D}; const old = d.slots;
      d.slots = { open: ${open}, starting: ${starting}, used: ${open + starting}, max: 15, free: ${Math.max(0, 15 - open - starting)} };
      await new Promise((r) => setTimeout(r, 50));
      const t = document.querySelector('[data-slots] [data-slots-text]').textContent; d.slots = old; return t; })()`);
    assert.equal(await label(16, 6), '16 open PRs + 6 starting / 15');
    assert.equal(await label(13, 0), '13 open PRs / 15');
    assert.equal(await label(1, 0), '1 open PR / 15');
    await tabTo(b, 'active');
    // "Fifteen slots": the zone of the strongest signals takes 15 rows, the strongest first.
    await waitFor(b, `document.querySelectorAll('[data-strongest] [data-strong]').length === 15`, 'zone of 15 rows');
    const z = await b.eval(`[...document.querySelectorAll('[data-strongest] [data-strong] [data-strength]')].map((el) => Number(el.textContent))`);
    assert.ok(z.every((n, i) => i === 0 || n <= z[i - 1]), JSON.stringify(z));
    await b.screenshot(path.join(OUT, 'slots-full.png'));
  } finally {
    second.srv.kill();
    fs.writeFileSync(cfgPath, cfg);
    const del = db.prepare('DELETE FROM prs WHERE pr_key = ?');
    for (let i = 0; i < 15; i++) del.run(`https://github.com/acme/app/pull/${800 + i}`);
    db.close();
  }

  const first = cli(['add', '--fingerprint', 'test:first-try', '--title', 'fix: first try', '--agent', 'sentinel',
    '--complexity', 'easy', '--state', 'in-review', '--pr', 'https://github.com/acme/app/pull/77']).trim();
  cliAs('cli', ['update', first, '--state', 'merged']);
  const next = cliAs('captain', ['add', '--follows', first, '--title', 'fix: second try', '--complexity', 'easy']).trim();
  await b.navigate(url + '#task=' + next);
  await waitFor(b, `document.querySelector('.modal [data-act="open-earlier"]')`, 'link to the earlier try');
  assert.equal(await b.eval(`document.querySelector('.modal [data-act="open-earlier"]').textContent`),
    `Follows task ${first} (merged)`);
  await b.eval(`document.querySelector('.modal [data-act="open-earlier"]').click()`);
  await waitFor(b, `${D}.openId === ${first} && document.querySelector('.modal [data-act="open-next"]')`, 'the earlier try opened');
  assert.equal(await b.eval(`document.querySelector('.modal [data-act="open-next"]').textContent`), `Followed by task ${next}`);
  await b.eval(`document.querySelector('.modal .close').click()`);
  await waitFor(b, `!document.querySelector('.modal')`, 'close');
}

async function historyChecks(b, url) {
  const add = (fp) => Number(cli(['add', '--fingerprint', fp, '--title', 'feat: ' + fp, '--agent', 'sentinel', '--complexity', 'easy']).trim());
  const id = add('hist:filter');
  const big = add('hist:big');
  // 40 `spec` and `progress` events of a skipper, 5 notes of the operator, 3 decisions; then 60 notes
  // of 1 KB. `csb event` refuses the kinds of the engine: the fixture goes in by SQL.
  const db = new DatabaseSync(path.join(APP, 'board.db'));
  db.prepare('DELETE FROM events WHERE task_id IN (?, ?)').run(id, big);
  const ins = db.prepare('INSERT INTO events (task_id, at, author, kind, body) VALUES (?, ?, ?, ?, ?)');
  const at = (i) => new Date(Date.UTC(2026, 0, 1, 0, i)).toISOString();
  const fixture = [];
  for (let i = 0; i < 40; i++) fixture.push(['skipper-7', i % 2 ? 'spec' : 'progress', `Step ${i}\nmore`]);
  for (let i = 0; i < 5; i++) fixture.push(['board', 'note', i === 0 ? 'n'.repeat(300) : `Operator note ${i}`]);
  fixture.push(['skipper-7', 'decision', '## Decision <b>one</b>\n\n' + 'Long decision. '.repeat(100)]);
  fixture.push(['skipper-7', 'decision', '> <script>window.__pwned=50</script> quoted']);
  fixture.push(['skipper-7', 'decision', '']);
  fixture.forEach(([author, kind, body], i) => ins.run(id, at(i), author, kind, body));
  for (let i = 0; i < 60; i++) ins.run(big, at(i), 'board', 'note', `Note ${i}\n` + 'x'.repeat(1024));
  db.close();

  // A fresh load of the page without a kept filter.
  await b.navigate(url);
  await b.eval(`sessionStorage.removeItem('csb-history')`);
  await b.navigate('about:blank');
  await b.navigate(url + '#task=' + id);
  const lis = `[...document.querySelectorAll('.modal .events > li')]`;
  const count = `document.querySelector('.modal [data-history-count]').textContent`;
  await waitFor(b, `${lis}.length === 8`, 'default filter: operator and decisions');
  const h = await b.eval(`(() => ({
    count: ${count},
    pressed: document.querySelector('.modal [data-history-filter][aria-pressed="true"]').dataset.historyFilter,
    ids: ${lis}.map((li) => Number(li.dataset.event)),
    bodies: document.querySelectorAll('.modal .events .md').length,
    first: ${lis}.map((li) => li.querySelector('.ev-first').textContent),
    kinds: ${lis}.map((li) => li.querySelector('strong').textContent),
  }))()`);
  assert.equal(h.count, '8 of 48');
  assert.equal(h.pressed, 'decisions');
  assert.deepEqual(h.ids, [...h.ids].sort((x, y) => y - x), 'most recent first');
  assert.equal(h.bodies, 0, 'folded: no rendered body');
  assert.deepEqual(h.kinds, ['decision', 'decision', 'decision', 'note', 'note', 'note', 'note', 'note']);
  assert.equal(h.first[0], '', 'empty body: the kind alone');
  assert.equal(h.first[1], '<script>window.__pwned=50</script> quoted', 'quote mark removed, text inert');
  assert.equal(h.first[2], 'Decision <b>one</b>', 'heading mark removed');
  assert.ok(h.first[7].length === 160 && h.first[7].endsWith('…'), 'first line cut at 160: ' + h.first[7].length);
  assert.equal(await b.eval(`document.querySelectorAll('.modal .events script, .modal .events b').length`), 0, 'first lines as text');

  const longLi = `document.querySelector('.modal .events > li[data-event="${h.ids[2]}"]')`;
  await b.eval(`${longLi}.querySelector('[data-event-toggle]').click()`);
  await waitFor(b, `${longLi}.querySelector('.md') && ${longLi}.querySelector('.md').textContent.length > 1500`, 'long decision unfolded');
  assert.equal(await b.eval(`document.querySelectorAll('.modal .events .md').length`), 1, 'only the clicked event unfolded');
  // The data reloads (new event of an agent, outside the filter): the event stays unfolded.
  cli(['event', String(id), '--body', 'Note of an agent after the opening']);
  await waitFor(b, `${count} === '8 of 49'`, 'reload with a new event', 15000);
  assert.equal(await b.eval(`!!${longLi}.querySelector('.md') && ${longLi}.querySelector('[data-event-toggle]').getAttribute('aria-expanded')`), 'true', 'still unfolded after the reload');
  await b.screenshot(path.join(OUT, 'history.png'));
  await b.eval(`${longLi}.querySelector('[data-event-toggle]').click()`);
  await waitFor(b, `!${longLi}.querySelector('.md')`, 'second click folds');

  await b.eval(`document.querySelector('.modal [data-history-filter="all"]').click()`);
  await waitFor(b, `${lis}.length === 49 && ${count} === '49 of 49'`, 'all events');
  assert.equal(await b.eval(`sessionStorage.getItem('csb-history')`), 'all');
  await b.eval(`location.hash = '#task=1'`);
  await waitFor(b, `(() => { const n = (${D}.events['1'] || []).length; const c = document.querySelector('.modal [data-history-count]');
    return n > 1 && c && c.textContent === n + ' of ' + n && ${lis}.length === n; })()`, 'next task of the tab: all its events');
  await b.navigate(url);
  await b.navigate(url + '#task=' + id);
  await waitFor(b, `${lis}.length === 49`, 'filter kept at reload');
  assert.equal(await b.eval(`window.__pwned === undefined`), true);

  // Rough cost: modal of 60 events of 1 KB, folded, then every event unfolded (the render of before).
  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt`, 'page loaded');
  const cost = await b.eval(`(async () => {
    const tick = () => new Promise((r) => setTimeout(r, 0));
    const until = async (f) => { while (!f()) await tick(); };
    let t = performance.now();
    location.hash = '#task=${big}';
    await until(() => document.querySelectorAll('.modal .events > li').length === 60);
    const folded = performance.now() - t;
    t = performance.now();
    document.querySelectorAll('.modal [data-event-toggle]').forEach((x) => x.click());
    await until(() => document.querySelectorAll('.modal .events .md').length === 60);
    return { folded: Math.round(folded), unfolded: Math.round(performance.now() - t) };
  })()`);
  console.log(`history of 60 events of 1 KB: ${cost.folded} ms to open the modal folded, ${cost.unfolded} ms to unfold every event`);
  await b.eval(`document.querySelector('.modal .close').click()`);
}

// `edit` events: a click unfolds a line diff of each changed field, against the old value of the next
// `edit` of the field or the current value; an old value in HTML stays text.
async function editDiffChecks(b, url) {
  const id = cli(['add', '--fingerprint', 'hist:edit', '--title', 'feat: edit', '--agent', 'sentinel', '--complexity', 'easy']).trim();
  const lines = Array.from({ length: 10 }, (_, i) => `L${i + 1}`);
  const v2 = lines.map((l) => (l === 'L4' || l === 'L7' ? l + ' changed' : l));
  const hostileLine = '<img src=x onerror="window.__pwned = 60">';
  const v3 = v2.map((l) => (l === 'L5' ? hostileLine : l));
  const v4 = v2.map((l) => (l === 'L5' ? 'L5 back' : l));
  for (const v of [lines, v2, v3, v4]) cliAs('sentinel', ['update', id, '--follow-up', '@-'], v.join('\n'));
  const edits = JSON.parse(cli(['show', id, '--json'])).events.filter((e) => e.kind === 'edit');
  assert.equal(edits.length, 4, 'one edit event per update');
  assert.equal(edits[1].before.follow_up, lines.join('\n'));
  await b.navigate(url);
  await b.navigate(url + '#task=' + id);
  await waitFor(b, `document.querySelector('.modal [data-history-filter="all"]')`, 'modal of the edited task');
  await b.eval(`document.querySelector('.modal [data-history-filter="all"]').click()`);
  const li = (e) => `document.querySelector('.modal .events > li[data-event="${e.id}"]')`;
  await waitFor(b, `${li(edits[1])}`, 'edit event shown');
  assert.equal(await b.eval(`${li(edits[1])}.querySelector('.ev-first').textContent`), 'Follow-up changed');
  assert.equal(await b.eval(`!!${li(edits[1])}.querySelector('[data-diff]')`), false, 'folded: no diff');
  await b.eval(`${li(edits[1])}.querySelector('[data-event-toggle]').click()`);
  await waitFor(b, `${li(edits[1])}.querySelector('[data-diff="follow_up"]')`, 'diff unfolded');
  const d = await b.eval(`(() => { const ops = (op) => [...${li(edits[1])}.querySelectorAll('[data-diff="follow_up"] [data-op="' + op + '"]')].map((x) => x.textContent);
    return { del: ops('del'), add: ops('add'), same: ops('same'), fold: ops('fold') }; })()`);
  assert.deepEqual(d.del, ['- L4', '- L7'], 'two removed lines');
  assert.deepEqual(d.add, ['+ L4 changed', '+ L7 changed'], 'their new form, from the old value of the next edit');
  assert.deepEqual(d.same, ['  L2', '  L3', '  L5', '  L6', '  L8', '  L9'], 'two lines of context');
  assert.deepEqual(d.fold, ['  ⋯ 1 unchanged line', '  ⋯ 1 unchanged line'], 'the other unchanged lines folded');
  // The last edit diffs against the current value; its old value holds HTML, shown as text.
  await b.eval(`${li(edits[3])}.querySelector('[data-event-toggle]').click()`);
  await waitFor(b, `${li(edits[3])}.querySelector('[data-diff="follow_up"] [data-op="del"]')`, 'diff of the last edit');
  const last = await b.eval(`(() => ({ del: [...${li(edits[3])}.querySelectorAll('[data-op="del"]')].map((x) => x.textContent),
    add: [...${li(edits[3])}.querySelectorAll('[data-op="add"]')].map((x) => x.textContent) }))()`);
  assert.deepEqual(last.del, ['- ' + hostileLine]);
  assert.deepEqual(last.add, ['+ L5 back']);
  assert.equal(await b.eval(`document.querySelectorAll('.modal .events img').length`), 0, 'old value as text');
  assert.equal(await b.eval(`window.__pwned === undefined`), true);
  await b.screenshot(path.join(OUT, 'edit-diff.png'));
  await b.eval(`document.querySelector('.modal .close').click()`);
}

// Contrast of the text of each pill of the view "PRs", in the theme of the browser: 4.5 or more.
async function pillContrast(b) {
  const low = await b.eval(`(() => {
    const lum = (c) => c.match(/[\\d.]+/g).slice(0, 3).map((v) => v / 255).map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4))
      .reduce((sum, v, i) => sum + v * [0.2126, 0.7152, 0.0722][i], 0);
    const box = document.body.appendChild(Object.assign(document.createElement('div'), { className: 'pr-group' }));
    const out = ['', 'fail', 'ask', 'run', 'warn'].map((tone) => {
      const s = getComputedStyle(box.appendChild(Object.assign(document.createElement('span'), { className: 'pill ' + tone })));
      const [x, y] = [lum(s.color), lum(s.backgroundColor)].sort((p, q) => q - p);
      return [tone, (x + 0.05) / (y + 0.05)];
    }).filter(([, ratio]) => !(ratio >= 4.5));
    box.remove();
    return out; })()`);
  assert.deepEqual(low, [], 'contrast of the pills');
}

// Change `three-view-page`, spec `pr-view`: the next step of each open PR, the groups, the rows, 👊, the
// filters, and the counts of merged PRs. The steps themselves are tested in `src/prs.rs`.
async function prChecks(b, url) {
  const db = new DatabaseSync(path.join(APP, 'board.db'));
  db.exec('DELETE FROM prs');
  const link = (n) => `https://github.com/acme/app/pull/${n}`;
  const put = (n, title, o = {}) => db.prepare(`INSERT OR REPLACE INTO prs (pr_key, repo, branch, sha, state, draft, checks, conflict,
    comments, reviews, threads, thread_comments, seen_at, sha_at, title, review, open_threads, merged_at)
    VALUES (?, 'web', 'b', ?, ?, ?, ?, ?, 0, 0, 0, 0, 'x', ?, ?, ?, ?, ?)`)
    .run(link(n), 'sha' + n, o.state || 'open', o.draft ? 1 : 0, o.checks || 'passed', o.conflict ? 1 : 0, `2026-12-01T08:${String(n % 60).padStart(2, '0')}:00Z`,
      title, o.review || 'none', o.threads || 0, o.merged || null);
  const add = (fp, n, extra) => Number(cli(['add', '--fingerprint', fp, '--title', 'fix: ' + fp, '--complexity', 'easy', '--state', 'in-review', '--pr', link(n), ...extra]).trim());
  const epic = Number(autoEpic('Epic of the PRs', '🧵'));
  const sub = Number(cliAs(`skipper-${epic}`, ['add', '--fingerprint', 'prs:sub', '--title', 'fix: sub', '--parent', String(epic), '--complexity', 'easy', '--state', 'in-review', '--pr', link(9103)]).trim());
  const simple = add('prs:gaps', 9104, ['--agent', 'sentinel']);
  const untitled = add('prs:untitled', 9105, ['--agent', 'captain']);
  put(9101, '<img src=x onerror="window.__pwned=91">');
  put(9102, 'feat: a draft', { draft: true });
  put(9103, 'fix: the subtask');
  put(9104, 'fix: the export', { conflict: true, checks: 'pending', threads: 2, review: 'changes_requested' });
  put(9105, '', { checks: 'failed' });
  put(9106, 'fix: checks at work', { checks: 'pending' });
  put(9107, 'feat: a blocked draft', { draft: true, threads: 2, review: 'changes_requested' });
  db.exec(`DELETE FROM wakes WHERE agent = 'unblocker'; DELETE FROM passes WHERE agent IN ('unblocker', 'unblocker-watch')`);
  const iso = (ms) => new Date(ms).toISOString().slice(0, 19) + 'Z';
  const wake = (agent, kind, task, pr) => Number(db.prepare(`INSERT INTO wakes (agent, kind, task_id, ref_url, at) VALUES (?, ?, ?, ?, ?)`)
    .run(agent, kind, task, pr, iso(Date.now())).lastInsertRowid);
  const answer = wake('unblocker', 'answer', null, link(9105));
  wake('skipper-' + epic, 'scheduled', epic, null);
  db.prepare(`INSERT INTO reviews (pr_key, sha, task_id, session, launched_at, ended_at, verdict, reason) VALUES (?, 'sha9104', ?, 's', 'x', 'x', 'gaps', 'the empty export is missing')`).run(link(9104), simple);
  // Merged PRs, on the local days of the machine.
  const noon = (back) => { const d = new Date(); d.setHours(12, 0, 0, 0); d.setDate(d.getDate() - back); return d.toISOString(); };
  const weekday = (new Date().getDay() + 6) % 7;
  [0, 0, 1, weekday + 1, weekday + 7].forEach((back, i) => put(9200 + i, 'merged', { state: 'merged', merged: noon(back) }));

  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt && ${D}.prs.length === 7`, 'open PRs read');
  const label = `document.getElementById('view-prs').textContent`;
  // spec: pr-view / Count of the view / PRs that wait for an agent
  assert.equal(await b.eval(label), 'PRs (5)', 'PRs to merge, blocked or to read');
  await b.eval(`document.getElementById('view-prs').click()`);
  await waitFor(b, `document.getElementById('prs-panel') && !document.getElementById('tasks-view')`, 'view "PRs"');
  const groups = `[...document.querySelectorAll('[data-pr-group]')].map((g) => g.dataset.prGroup + ':' + [...g.querySelectorAll('[data-pr]')].map((r) => r.dataset.pr.slice(-4)).join(','))`;
  const row = (n) => `document.querySelector('[data-pr="${link(n)}"]')`;
  // Pills of a row, as `tone:words`.
  const pillsOf = (n) => `[...${row(n)}.querySelectorAll('[data-pr-pill]')].map((x) => x.className.replace('pill', '').trim() + ':' + x.textContent)`;
  const pills = (n) => b.eval(pillsOf(n));
  const agentPill = (n, agent) => `(${row(n)}.querySelector('[data-pr-pill="agent-${agent}"]') || { textContent: '', title: '' })`;
  // spec: pr-view / Groups by next step / PRs with nothing to do
  // spec: pr-view / Groups by next step / Order of the groups
  const folded = ['merge:9101,9103', 'blocked:9104,9107', 'read:9102', 'waiting:'];
  assert.deepEqual(await b.eval(groups), folded, 'only "In the pipeline" is folded, oldest sha first');
  // spec: pr-view / Colors of the reasons / Counts of the folded zone
  assert.deepEqual(await b.eval(`[...document.querySelectorAll('[data-pr-group-count]')].map((x) => x.className + ':' + x.textContent)`), ['pill:2', 'pill:2', 'pill:1', 'pill:2']);
  assert.equal(await b.eval(`document.querySelector('[data-act="fold-prs"]').innerText.replace(/\\s+/g, ' ').trim()`),
    '▸ ⏳ In the pipeline 2 an agent, a review or the checks must finish first', 'the line says what must finish first');
  await pillContrast(b);

  // spec: pr-view / Age of the last commit / PR left aside
  // spec: pr-view / Age of the last commit / Under the threshold
  // spec: pr-view / Age of the last commit / Unknown date
  const age = (n) => b.eval(`(() => { const a = ${row(n)}.querySelector('[data-pr-age]');
    return a && { text: a.textContent, pill: a.className, title: a.title }; })()`);
  const shaDates = db.prepare('SELECT pr_key, sha_at FROM prs').all();
  const commitAt = (n, hours) => { const at = hours === null ? '' : iso(Date.now() - hours * 3600e3);
    db.prepare('UPDATE prs SET sha_at = ? WHERE pr_key = ?').run(at, link(n)); return at; };
  const shaAt = commitAt(9101, 9 * 24 + 1);
  commitAt(9103, 6 * 24 + 23);
  commitAt(9102, null);
  await b.eval(`${D}.load(true)`);
  const old = await age(9101);
  assert.deepEqual([old.text, old.pill], ['9 d', 'pill warn'], 'PR left aside');
  assert.ok(old.title.includes(await b.eval(`${D}.date('${shaAt}')`)), 'the tooltip gives the date: ' + old.title);
  const under = await age(9103);
  assert.deepEqual([under.text, under.pill], ['6 d', 'muted'], 'under the threshold');
  assert.equal(await age(9102), null, 'no date, no age');
  assert.deepEqual(await b.eval(groups), folded, 'the age changes no step');

  // spec: pr-view / Age of the last commit / Age on a narrow window
  await b.viewport(390, 800);
  const line = await b.eval(`(() => { const r = ${row(9101)}; const box = (s) => r.querySelector(s).getBoundingClientRect();
    return { age: box('[data-pr-age]').top, end: box('.pr-link').bottom, scroll: document.documentElement.scrollWidth > document.documentElement.clientWidth }; })()`);
  assert.ok(line.age < line.end, 'the age stays on the line of the title');
  assert.equal(line.scroll, false, 'no horizontal scroll');
  await b.viewport(1400, 900);

  // spec: pr-view / Age of the last commit / Commit of the day
  // spec: pr-view / Age of the last commit / Commit of the hour
  for (const [hours, text] of [[23.5, '23 h'], [24, '1 d'], [59.5 / 60, '59 min'], [1, '1 h']]) {
    commitAt(9103, hours);
    await b.eval(`${D}.load(true)`);
    const day = await age(9103);
    assert.deepEqual([day.text, day.pill], [text, 'muted'], 'commit of the day or of the hour');
  }

  // spec: pr-view / Age of the last commit / New commit on an old PR
  commitAt(9101, 0);
  await b.eval(`${D}.load(true)`);
  assert.deepEqual([(await age(9101)).text, (await age(9101)).pill], ['<1 min', 'muted'], 'new commit');
  shaDates.forEach((p) => db.prepare('UPDATE prs SET sha_at = ? WHERE pr_key = ?').run(p.sha_at, p.pr_key));
  await b.eval(`${D}.load(true)`);

  // spec: pr-view / Row of a PR / Hostile title
  // spec: pr-view / Row of a PR / Link to the forge
  // The link is read, not clicked: no test opens the forge.
  const hostile = await b.eval(`(() => { const r = ${row(9101)}; return { title: r.querySelector('[data-pr-title]').textContent, imgs: r.querySelectorAll('img').length,
    links: [...r.querySelectorAll('a')].map((a) => [a.textContent, a.href, a.target, a.rel].join(' ')) }; })()`);
  assert.deepEqual(hostile, { title: '<img src=x onerror="window.__pwned=91">', imgs: 0,
    links: [`#9101 <img src=x onerror="window.__pwned=91"> ${link(9101)} _blank noopener noreferrer`] });
  assert.equal(await b.eval(`window.__pwned === undefined`), true);
  assert.deepEqual(await pills(9101), [], '"No linked task" replaces "no crew review"');

  // spec: pr-view / Row of a PR / PR without an epic or a task
  const places = await b.eval(`[${row(9101)}, ${row(9103)}].map((r) => ({ epic: r.querySelector('.pr-epic').textContent.trim(), task: r.querySelector('.pr-task').textContent.trim(),
    x: r.querySelector('.pr-num').getBoundingClientRect().left, end: r.querySelector('.pr-side').getBoundingClientRect().right }))`);
  assert.deepEqual([places[0].epic, places[0].task, places[1].epic, places[1].task], ['', 'No linked task', '🧵', '#' + sub]);
  assert.equal(places[0].x, places[1].x, 'the numbers line up');

  // spec: pr-view / Row of a PR / Emoji of the epic
  assert.equal(await b.eval(`${row(9103)}.querySelector('[data-act="pr-epic"]').title`), 'Epic of the PRs');
  await b.eval(`${row(9103)}.querySelector('[data-act="pr-epic"]').click()`);
  await waitFor(b, `document.querySelector('.modal') && location.hash === '#task=${epic}'`, 'modal of the epic');
  await b.eval(`document.querySelector('.modal .close').click()`);
  await waitFor(b, `!document.querySelector('.modal')`, 'modal of the epic closed');

  // spec: pr-view / Agent expected on a PR / Scheduled pass of a skipper
  assert.deepEqual(await pills(9103), [':no crew review'], '"No review expected"; a scheduled pass gives no pill');

  // spec: pr-view / Row of a PR / Task code
  await b.eval(`${row(9103)}.querySelector('[data-act="pr-task"]').click()`);
  await waitFor(b, `document.querySelector('.modal') && location.hash === '#task=${sub}' && document.getElementById('prs-view')`, 'modal of the task');
  await b.eval(`document.querySelector('.modal .close').click()`);
  await waitFor(b, `!document.querySelector('.modal') && document.getElementById('prs-view')`, 'back to "PRs"');

  // It stays unfolded after a refresh and a reload.
  // spec: pr-view / Groups by next step / Unfolded zone
  await b.eval(`document.querySelector('[data-act="fold-prs"]').click()`);
  const all = ['merge:9101,9103', 'blocked:9104,9107', 'read:9102', 'waiting:9105,9106'];
  await waitFor(b, `document.querySelector('[data-pr-group="waiting"] [data-pr]')`, 'unfolded');
  await b.eval(`${D}.load(true)`);
  assert.deepEqual(await b.eval(groups), all, 'unfolded after a refresh');
  assert.deepEqual(await b.eval(`[...document.querySelectorAll('[data-pr-group] :is(h2, strong)')].map((x) => x.textContent.trim())`),
    ['🚀 Ready to merge', '🚧 Blocked', '📖 Drafts to read', '⏳ In the pipeline'], 'an icon before each title');
  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt && document.querySelector('[data-pr-group="waiting"] [data-pr]')`, 'view and zone kept on reload');
  assert.deepEqual(await b.eval(groups), all);
  // spec: pr-view / Next step of a PR / Head commit without checks
  const checksOf = (n, v) => db.prepare('UPDATE prs SET checks = ? WHERE pr_key = ?').run(v, link(n));
  checksOf(9103, 'none');
  await b.eval(`${D}.load(true)`);
  assert.deepEqual(await b.eval(groups), ['merge:9101', 'blocked:9103,9104,9107', 'read:9102', 'waiting:9105,9106']);
  assert.ok((await pills(9103)).includes('fail:no checks on the last commit'));
  checksOf(9103, 'passed');
  await b.eval(`${D}.load(true)`);
  assert.deepEqual(await b.eval(groups), all);
  // spec: pr-view / A PR waits for its expected agent / Agent expected on a green PR
  // spec: pr-view / A PR waits for its expected agent / Agent expected on a green draft
  const expectedWakes = [9101, 9102].map((n) => wake('unblocker', 'answer', null, link(n)));
  await b.eval(`${D}.load(true)`);
  assert.deepEqual(await b.eval(groups), ['merge:9103', 'blocked:9104,9107', 'waiting:9101,9102,9105,9106']);
  assert.deepEqual([await pills(9101), await pills(9102)], [['run:🧹 queued'], ['run:🧹 queued']], 'the pill of the agent alone says why');
  assert.equal(await b.eval(label), 'PRs (3)', 'the label counts neither the green PR nor the draft');
  expectedWakes.forEach((id) => db.prepare('DELETE FROM wakes WHERE id = ?').run(id));
  await b.eval(`${D}.load(true)`);
  assert.deepEqual(await b.eval(groups), all, 'to merge and to read again');
  // spec: pr-view / Row of a PR / Gaps
  assert.deepEqual(await pills(9104), ['fail:conflict with the base branch', 'fail:changes requested', 'ask:2 unresolved threads', 'ask:gaps: the empty export is missing', 'run:checks running']);
  // spec: pr-view / Colors of the reasons / Two reasons
  assert.deepEqual(await pills(9107), ['fail:changes requested', 'ask:2 unresolved threads']);
  // A queued review says more than "review to come".
  assert.deepEqual(await b.eval(`${D}.prPills({ reasons: ['review-due'], verdict: 'due', agents: [{ agent: 'review', state: 'queued', hold: 'reviews' }] }).map((x) => x.text + ' ' + x.title)`),
    ['👅 queued review · held: reviews running']);
  assert.equal(await b.eval(`${row(9105)}.querySelector('[data-pr-title]').textContent`), 'fix: prs:untitled', 'title of the task before the first watch');

  // spec: pr-view / Unblock from the row / Agent already expected
  // spec: pr-view / Ready for review from the row / Other steps
  const buttons = `[...document.querySelectorAll('[data-pr] .pr-side button')].map((x) => x.closest('[data-pr]').dataset.pr.slice(-4) + ':' + x.dataset.act)`;
  assert.deepEqual(await b.eval(buttons), ['9104:unblock', '9102:pr-ready'], 'one action per row at most');
  assert.equal(await b.eval(`${row(9105)}.dataset.step`), 'waiting', 'an agent is on the failed checks');
  assert.deepEqual(await pills(9105), ['fail:checks failed', ':no crew review', 'run:🧹 queued'], 'the problem stays on the row');

  // spec: pr-view / Unblock from the row / Request on a blocked PR
  const n = calls().length;
  await b.eval(`${row(9104)}.querySelector('[data-act="unblock"]').click()`);
  await waitFor(b, `${agentPill(9104, 'unblocker')}.textContent === '🧹 queued' && !${row(9104)}.querySelector('[data-act="unblock"]')`, '👊 queued', 15000);
  assert.equal(db.prepare(`SELECT COUNT(*) AS n FROM wakes WHERE kind = 'unblock-asked' AND state = 'pending' AND task_id = ?`).get(simple).n, 1);
  await waitFor(b, `${row(9104)}.dataset.step === 'waiting'`, 'the request moves the PR to "In the pipeline"');
  assert.equal(calls().length, n, 'no session at the click');

  // spec: pr-view / Agent expected on a PR / Pending event
  const free = `${agentPill(9105, 'unblocker')}.title === 'unblocker · queued for the next tick'`;
  await waitFor(b, free, 'nothing holds the event');
  const INTERVAL = 600e3; // `wake.interval_min` by default.
  db.prepare(`INSERT INTO passes (agent, at, summary, outcome) VALUES ('unblocker-watch', ?, 'A pass', 'work')`).run(iso(Date.now()));
  const held = `${agentPill(9105, 'unblocker')}.title === 'unblocker · held: interval'`;
  await waitFor(b, `${held} && ${agentPill(9105, 'unblocker')}.textContent === '🧹 queued'`, 'event held by the interval');
  await b.screenshot(path.join(OUT, 'prs.png'));

  // spec: pr-view / Agent expected on a PR / Hold that changes with the clock
  // The interval ends in 8 s: the hold changes without a write. The hours are in `src/server.rs`.
  db.prepare(`UPDATE passes SET at = ? WHERE agent = 'unblocker-watch'`).run(iso(Date.now() - INTERVAL + 8e3));
  await b.eval(`${D}.load(true)`);
  await waitFor(b, held, 'still held after the last write');
  await waitFor(b, free, 'the end of the interval reaches the page');

  // spec: pr-view / Agent expected on a PR / Agent at work
  db.prepare(`INSERT INTO passes (agent, at, summary, session) VALUES ('unblocker-watch', ?, 'Started', 'local_pr-1')`).run(iso(Date.now()));
  db.prepare(`INSERT INTO locks (key, author, at, expires_at, note) VALUES ('pass:unblocker-watch', 'timer', ?, ?, 'manual launch, session local_pr-1')`)
    .run(iso(Date.now()), iso(Date.now() + 3600e3));
  db.prepare(`UPDATE wakes SET state = 'delivered', session = 'local_pr-1', delivered_at = at, tick_at = at WHERE id = ?`).run(answer);
  await waitFor(b, `${agentPill(9105, 'unblocker')}.textContent === '🧹 running'`, 'agent at work');
  assert.equal(await b.eval(`!!${row(9105)}.querySelector('[data-act="unblock"]')`), false, 'its pill replaces 👊');

  // spec: pr-view / Agent expected on a PR / End of the session
  cli(['pass', 'unblocker-watch', '--summary', 'One PR done', '--session', 'local_pr-1']);
  await waitFor(b, `${agentPill(9105, 'unblocker')}.textContent === '' && ${row(9105)}.querySelector('[data-act="unblock"]')`, 'no agent any more');
  db.exec(`DELETE FROM locks WHERE key = 'pass:unblocker-watch'; DELETE FROM passes WHERE agent = 'unblocker-watch'`);
  db.prepare(`INSERT INTO locks (key, author, at, expires_at, note) VALUES (?, 'board', ?, ?, 'pawn, session s')`)
    .run(String(sub), iso(Date.now()), iso(Date.now() + 3600e3));
  await waitFor(b, `${agentPill(9103, 'pawn')}.textContent === '♟️ running' && ${agentPill(9103, 'pawn')}.title === 'pawn · running'`, 'pawn at work');
  db.prepare('DELETE FROM locks WHERE key = ?').run(String(sub));

  // spec: pr-view / Ready for review from the row / One click
  const ready = `${row(9102)}.querySelector('[data-act="pr-ready"]')`;
  const readyCalls = () => { try { return fs.readFileSync(path.join(FAKE_OUT, 'ready-calls'), 'utf8').trim().split('\n'); } catch { return []; } };
  await b.eval(`${ready}.click()`);
  await waitFor(b, `${ready}.textContent === 'Confirm?'`, 'first click', 2500);
  await waitFor(b, `${ready}.textContent === 'Ready for review'`, 'button armed for 3 s');
  assert.deepEqual(readyCalls(), [], 'one click runs nothing');

  // spec: pr-view / Ready for review from the row / Command that fails
  fs.writeFileSync(path.join(FAKE_OUT, 'ready-fail'), '');
  await b.eval(`(${ready}.click(), ${ready}.click())`);
  await waitFor(b, `document.querySelector('[data-pr-error]').textContent && ${ready}.textContent === 'Ready for review' && !${ready}.disabled`, 'button offered again');
  assert.equal(await b.eval(`document.querySelector('[data-pr-error]').textContent`),
    `Failed: exit code 1: not logged in <img src=x onerror='window.__pwned = 92'>`, 'last line of the error, as text');
  fs.rmSync(path.join(FAKE_OUT, 'ready-fail'));

  // spec: pr-view / Ready for review from the row / Confirmed click
  const before = readyCalls().length;
  await b.eval(`(${ready}.click(), ${ready}.click())`);
  await waitFor(b, `${ready}.textContent === 'Asked' && ${ready}.disabled`, 'asked');
  assert.deepEqual(readyCalls().slice(before).map((l) => l.split(' ').pop()), [link(9102)], 'one run for this PR');
  assert.equal(await b.eval(`document.querySelector('[data-pr-error]').textContent`), '');
  await b.eval(`${D}.load(true)`);
  assert.equal(await b.eval(`${ready}.textContent`), 'Asked', 'after a refresh');

  // spec: pr-view / Ready for review from the row / Watch after the click
  // The event is in `src/watch.rs`.
  put(9102, 'feat: a draft');
  await waitFor(b, `${row(9102)}.dataset.step === 'merge' && !${ready}`, 'the watch read the change');
  put(9102, 'feat: a draft', { draft: true });
  await waitFor(b, `${ready} && ${ready}.textContent === 'Ready for review'`, 'back to draft: asked is forgotten');

  // "PRs of an epic": every row unfolded, its step in words, "No epic" last.
  const group = (v) => b.eval(`(() => { const s = document.querySelector('[data-filter="pr-grouping"]'); s.value = '${v}'; s.dispatchEvent(new Event('change')); })()`);
  await group('epic');
  await waitFor(b, `document.querySelector('[data-pr-group="no-epic"]')`, 'groups by epic');
  assert.deepEqual(await b.eval(groups), [`epic-${epic}:9103`, 'no-epic:9101,9102,9104,9105,9106,9107']);
  assert.equal(await b.eval(`${row(9107)}.querySelector('.pr-side > :not(template)').textContent`), 'Blocked', 'the step comes first');
  assert.equal(await b.eval(`${row(9106)}.querySelector('[data-pr-step]').textContent`), 'In the pipeline', 'the words of the group');
  await b.screenshot(path.join(OUT, 'prs-epic.png'));
  await group('step');

  // "Agent chosen", text filter: the label does not move.
  const pick = (v) => b.eval(`(() => { const s = document.querySelector('[data-filter="agent"]'); s.value = '${v}'; s.dispatchEvent(new Event('change')); })()`);
  await pick('captain');
  // spec: pr-view / Groups by next step / No PR that waits
  await waitFor(b, `JSON.stringify(${groups}) === '["blocked:9105"]'`, 'PRs of the captain, no line "In the pipeline"');
  assert.equal(await b.eval(`document.querySelector('[data-prs-empty]').textContent`), '', 'a blocked PR is something to do');
  assert.equal(await b.eval(label), 'PRs (5)', 'the label ignores the filter');
  const merged = `['merged-daily', 'merged-weekly'].map((k) => document.querySelector('[data-metric="' + k + '"]')?.innerText.replace(/\\s+/g, ' ').trim())`;
  const yesterday = weekday === 0 ? 0 : 1;
  const week = 2 + yesterday;
  const want = ['Merged daily 2 today - 1 yesterday', `Merged weekly ${week} this week - ${2 + 1 - yesterday} last week`];
  assert.equal(await b.eval(`!!document.querySelector('[data-metric]')`), false, 'no count of merged PRs outside the feed');
  await tabTo(b, 'activity');
  assert.deepEqual(await b.eval(merged), want, 'merged PRs, whatever the agent');
  await b.viewport(390, 800);
  assert.ok(await b.eval(`[...document.querySelectorAll('.feed-card')].every((c) => c.scrollWidth <= c.clientWidth + 1)`), 'cards in their width at 390 pixels');
  await b.screenshot(path.join(OUT, 'cards-narrow.png'));
  await b.viewport(1400, 900);
  await b.screenshot(path.join(OUT, 'cards.png'));
  await b.eval(`document.getElementById('view-prs').click()`);
  await pick('');
  await b.eval(`${D}.query = 'export'`);
  await waitFor(b, `JSON.stringify(${groups}) === '["waiting:9104"]'`, 'text filter');
  await b.eval(`${D}.query = ''`);

  // The words of the pills are whole on a wide window, in both groupings: only a long text is cut.
  const whole = `[...document.querySelectorAll('.pr-side .pill:not([data-pr-pill="gaps"])')].every((x) => x.scrollWidth <= x.clientWidth + 1)`;

  // spec: pr-view / Row on a wide and on a narrow window / Long reason
  const long = 'the export drops the last line of a file '.repeat(5).slice(0, 179) + '.';
  db.prepare(`UPDATE reviews SET reason = ? WHERE pr_key = ?`).run(long, link(9104));
  put(9103, 'fix: the subtask with a title that says too much '.repeat(6).trim());
  const cut = (el) => `(() => { const e = ${el}; return e.scrollWidth > e.clientWidth && getComputedStyle(e).textOverflow === 'ellipsis' && e.title; })()`;
  const gaps = `${row(9104)}.querySelector('[data-pr-pill="gaps"]')`;
  await waitFor(b, `${gaps} && ${gaps}.title.length > 180 && ${row(9103)}.textContent.includes('too much')`, 'long texts');
  assert.equal(await b.eval(cut(gaps)), 'gaps: ' + long, 'cut, with the full reason in the tooltip');
  assert.equal(await b.eval(cut(`${row(9103)}.querySelector('[data-pr-link]')`)), 'fix: the subtask with a title that says too much '.repeat(6).trim());
  const noScroll = `['html', 'main', '#prs-panel', '.pr-row'].every((s) => [...document.querySelectorAll(s)].every((x) => x.scrollWidth <= x.clientWidth + 1))`;
  for (const width of [1400, 720]) {
    await b.viewport(width, 900);
    const tall = await b.eval(`[...document.querySelectorAll('.pr-row')].map((r) => Math.round(r.getBoundingClientRect().height))`);
    assert.ok(tall.length === 7 && Math.max(...tall) < 40, `rows of one line at ${width} pixels: ${tall}`);
    assert.ok(await b.eval(noScroll), `no horizontal scroll at ${width} pixels`);
  }
  await b.viewport(1400, 900);
  assert.ok(await b.eval(whole), 'only the reason is cut');
  await group('epic');
  await waitFor(b, `document.querySelector('[data-pr-group="no-epic"]')`, 'long texts by epic');
  assert.ok(await b.eval(whole), 'only the reason is cut, by epic');
  await group('step');

  // spec: pr-view / Row on a wide and on a narrow window / Narrow window
  await b.viewport(390, 800);
  await waitFor(b, `${row(9104)}`, 'narrow rows');
  assert.ok(await b.eval(noScroll), 'no horizontal scroll at 390 pixels');
  assert.ok(await b.eval(`[...document.querySelectorAll('.pr-row')].every((r) => r.querySelector('.pr-side').getBoundingClientRect().top >= r.querySelector('.pr-link').getBoundingClientRect().bottom)`), 'pills and buttons under the title');
  await b.screenshot(path.join(OUT, 'prs-narrow.png'));
  await b.viewport(1400, 900);

  // "Merged PR" leaves the view; the metrics follow the merges.
  for (const x of [9101, 9102, 9103]) put(x, 'done', { state: 'merged', merged: noon(0) });
  // spec: pr-view / Groups by next step / Nothing to read or merge
  await waitFor(b, `${label} === 'PRs (2)'`, 'two blocked PRs left', 15000);
  assert.equal(await b.eval(`document.querySelector('[data-prs-empty]').textContent`), '', 'a blocked PR waits for the operator');
  assert.deepEqual(await b.eval(groups), ['blocked:9105,9107', 'waiting:9104,9106']);
  [9105, 9107].forEach((n) => wake('unblocker', 'answer', null, link(n)));
  await b.eval(`${D}.load(true)`);
  await waitFor(b, `document.querySelector('[data-prs-empty]').textContent === 'No PR waits for you.' && ${label} === 'PRs (0)'`, 'every PR waits', 15000);
  assert.deepEqual(await b.eval(groups), ['waiting:9104,9105,9106,9107']);
  await tabTo(b, 'activity');
  await waitFor(b, `document.querySelector('[data-metric="merged-daily"] strong').textContent === '5'`, 'merged PRs of the day');
  assert.equal(await b.eval(`window.__pwned === undefined`), true);
  db.exec(`DELETE FROM prs; DELETE FROM wakes WHERE agent = 'unblocker' OR kind = 'scheduled'`);
  db.close();
  cliAs('cli', ['update', String(epic), '--state', 'ignored']);
  for (const x of [simple, untitled]) cli(['update', String(x), '--state', 'ignored']);
}

// Change `three-view-page`, "Three views" and "Zones in every view": default view, keyboard, reload,
// `csb-tab` of an older page, one view in the DOM, questions and to-dos above any view.
async function viewChecks(b, url) {
  const store = (o) => b.eval(`(() => { sessionStorage.clear(); for (const [k, v] of Object.entries(${JSON.stringify(o)})) sessionStorage.setItem(k, v); })()`);
  const key = (k) => b.eval(`document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: '${k}', bubbles: true }))`);
  const active = (view) => `${D}.loadedAt && document.activeElement.id === 'view-${view}' && document.getElementById('view-${view}').getAttribute('aria-selected') === 'true'`;
  const built = `['tasks-view', 'tasks-panel', 'prs-view', 'prs-panel', 'agents-view', 'activity-panel', 'wakes-panel', 'signals-panel', 'results-panel', 'memory-panel', 'schedules-panel'].filter((x) => document.getElementById(x))`;
  const epic = autoEpic('Epic of the views', '🔀');
  const task = cli(['add', '--fingerprint', 'view:task', '--title', 'fix: views', '--agent', 'sentinel', '--complexity', 'easy']).trim();

  // "First load": the view "Tasks", the epics above the table, no row of the feed.
  await store({});
  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt && document.querySelector('.epic-row[data-epic="${epic}"]') && document.querySelector('tbody tr[data-id="${task}"]')`, 'first load');
  assert.deepEqual(await b.eval(built), ['tasks-view', 'tasks-panel'], 'only the view "Tasks" is built');
  assert.equal(await b.eval(`!!(document.querySelector('.epics').compareDocumentPosition(document.getElementById('tasks-panel')) & Node.DOCUMENT_POSITION_FOLLOWING)`), true, 'epics above the table');
  assert.equal(await b.eval(`!!document.querySelector('.feed, .feed-list') || !document.querySelector('header [data-act="crew"]')`), false, 'the crew line stands for the feed');

  // An epic created while its skipper does not start: the error shows in its modal, without the feed.
  await b.eval(`(() => { const d = ${D}; window.__post = d.post; d.post = () => Promise.resolve({ id: ${epic}, skipper_error: 'no harness' }); d.newEpic(); d.createEpic(); })()`);
  await waitFor(b, `document.querySelector('.modal') && [...document.querySelectorAll('.modal .act-error')].some((x) => x.offsetParent && x.textContent === 'Epic created, skipper not launched: no harness')`, 'skipper error in the modal of the epic');
  await b.eval(`(() => { const d = ${D}; d.post = window.__post; d.actionError = ''; d.close(); })()`);
  assert.equal(await b.eval(`document.getElementById('view-agents').getAttribute('aria-controls')`), 'agents-view');

  // "Keyboard": arrows in a loop, Home, End.
  await b.eval(`document.getElementById('view-tasks').focus()`);
  await key('ArrowRight');
  await waitFor(b, active('prs'), 'right arrow: "PRs"');
  assert.deepEqual(await b.eval(built), ['prs-view', 'prs-panel'], 'only the view "PRs" is built');
  await key('ArrowRight');
  await waitFor(b, active('agents'), 'right arrow: "Agents"');
  await waitFor(b, `document.getElementById('activity-panel')`, '"Activity" by default');
  assert.deepEqual(await b.eval(built), ['agents-view', 'activity-panel', 'wakes-panel'], 'only the view "Agents" and its active tab are built');
  assert.equal(await b.eval(`!!(document.querySelector('#activity-panel .feed').compareDocumentPosition(document.getElementById('wakes-panel')) & Node.DOCUMENT_POSITION_FOLLOWING)`), true, 'the feed, then the events');
  await waitFor(b, `${D}.wakesData`, 'events read at the opening of the view');
  await key('ArrowRight');
  await waitFor(b, active('tasks'), 'back to the first view');
  await key('End');
  await waitFor(b, active('agents'), 'End');
  await key('Home');
  await waitFor(b, active('tasks'), 'Home');

  // "Reload": the view and its tab stay. "Link to a task": the modal above the active view.
  await tabTo(b, 'memory');
  await b.navigate(url);
  await waitFor(b, `${D}.loadedAt && document.getElementById('memory-panel')`, 'view and tab kept on reload');
  assert.deepEqual(await b.eval(built), ['agents-view', 'memory-panel']);
  await b.navigate(url + '#task=' + task);
  await waitFor(b, `document.querySelector('.modal') && document.getElementById('memory-panel')`, 'modal above the active view');
  await b.eval(`document.querySelector('.modal .close').click()`);

  // The `csb-tab` of an older page.
  for (const [old, want] of [['open', 'tasks/active'], ['closed', 'tasks/closed'], ['paused', 'tasks/paused'], ['results', 'agents/results'], ['wakes', 'agents/activity'], ['nonsense', 'tasks/active']]) {
    await store({ 'csb-tab': old });
    await b.navigate(url);
    await waitFor(b, `${D}.loadedAt`, 'page loaded');
    assert.equal(await b.eval(`${D}.view + '/' + (${D}.view === 'tasks' ? ${D}.taskFilter : ${D}.tab)`), want, `old csb-tab "${old}"`);
  }

  // "Question while "Agents" is active": the count of the header, the zones in "Tasks" only. Then "Scrolled page" with a to-do in addition.
  for (const q of JSON.parse(cli(['questions', '--json'])).filter((x) => x.state === 'open')) cli(['unask', String(q.id)]);
  await tabTo(b, 'signals');
  const before = await b.eval(`${D}.todos.length`);
  const q = cliAs('sentinel', ['ask', task, '--question', 'Seen from the agents?', '--option', 'Yes']).trim();
  const card = `document.querySelector('.zone .decisions .q[data-question="${q}"]')`;
  await waitFor(b, `document.querySelector('header [data-count-questions]').offsetParent !== null`, 'question counted in the view "Agents"', 15000);
  const hidden = await b.eval(ZONES);
  assert.deepEqual([await b.eval(`${D}.view`), hidden.none, hidden.decisions, hidden.todos], ['agents', null, false, false], 'no zone in the view "Agents"');
  await tabTo(b, 'active');
  await waitFor(b, `${card} && ${card}.offsetParent !== null`, 'question in the view "Tasks"');
  assert.equal(await b.eval(`!!(${card}.compareDocumentPosition(document.getElementById('tasks-view')) & Node.DOCUMENT_POSITION_FOLLOWING)`), true, 'above the epics');
  const todo = cliAs('captain', ['todo', 'add', task, '--kind', 'send', '--title', 'Tell them', '--body', 'Hi']).trim();
  const count = `document.querySelector('header [data-count-todos]')`;
  const counts = `❓ 1 question | ☑️ ${before + 1} ${before ? 'actions' : 'action'} to do`;
  await waitFor(b, `${ZONES}.count === '${counts}'`, 'counts of the header', 15000);
  await b.viewport(1400, 500);
  await b.eval(`window.scrollTo(0, document.documentElement.scrollHeight)`);
  const far = await b.eval(`(() => { const r = ${count}.getBoundingClientRect(); return { y: scrollY, top: r.top, bottom: r.bottom, zone: ${card}.getBoundingClientRect().bottom }; })()`);
  assert.ok(far.y > 200 && far.top >= 0 && far.bottom <= 500 && far.zone < 0, 'count visible on a scrolled page: ' + JSON.stringify(far));
  await b.eval(`window.scrollTo(0, 0)`);
  await waitFor(b, `(() => { const r = ${card}.getBoundingClientRect(); return r.top >= document.querySelector('.top').getBoundingClientRect().bottom && r.top < innerHeight; })()`, 'zones under the header at the top of the page');
  await b.viewport(1400, 900);
  await b.eval(`${card}.querySelector('[data-option="1"]').click()`);
  await waitFor(b, `!${card}`, 'answered question', 15000);
  cliAs('cli', ['todo', 'done', todo]);
  cliAs('cli', ['update', epic, '--state', 'ignored']);
  cli(['update', task, '--state', 'ignored']);
  await tabTo(b, 'active');
}

// Spec `crew-state`, "Crew line": the five states in words, the reason, the last work, the click.
async function crewChecks(b, url) {
  const db = new DatabaseSync(path.join(APP, 'board.db'));
  const iso = (ms) => new Date(Date.now() - ms).toISOString().slice(0, 19) + 'Z';
  const tick = (min) => { fs.mkdirSync(path.join(APP, 'runs'), { recursive: true }); fs.writeFileSync(path.join(APP, 'runs', 'tick.lock'), iso(min * 60e3) + '\n'); };
  const line = `document.querySelector('header [data-act="crew"]')`;
  const read = () => b.eval(`(() => { const l = ${line}; const t = (k) => { const x = l.querySelector(k); return x.offsetParent !== null ? x.textContent : ''; };
    return { state: l.dataset.crew, mark: t('.crew-mark'), label: t('[data-crew-label]'), text: t('[data-crew-text]'), last: t('[data-crew-last]'),
      h: l.getBoundingClientRect().height, imgs: l.querySelectorAll('img').length }; })()`);
  const seen = [];
  const reach = async (state, text) => {
    await waitFor(b, `${line} && ${line}.dataset.crew === '${state}'`, `crew ${state}`, 15000);
    if (text) await waitFor(b, `${line}.textContent.includes('${text}')`, `crew ${state}: ${text}`, 15000);
    const l = await read();
    seen.push(l);
    await b.screenshot(path.join(OUT, `crew-${state}.png`));
    return l;
  };
  // Earlier checks leave locks, wakes and passes.
  db.exec("DELETE FROM locks; DELETE FROM wakes; DELETE FROM passes WHERE outcome = 'work'");
  db.prepare("INSERT INTO passes (agent, at, summary, outcome) VALUES ('sentinel-watch', ?, 'Two signals noted', 'work')").run(iso(38 * 60e3));
  tick(1);
  await b.navigate(url);
  await tabTo(b, 'active');
  const idle = await reach('idle');
  assert.deepEqual([idle.label, idle.text, idle.last], ['Idle', '', 'last work 38 min ago'], '"Idle crew"');

  // "Timer that stops": nothing writes on the board.
  tick(10);
  const asleep = await reach('asleep');
  assert.ok(asleep.label === 'Asleep' && asleep.text.includes('csb-tick.timer'), '"Stopped crew": ' + JSON.stringify(asleep));
  tick(0);

  const task = cli(['add', '--fingerprint', 'crew:task', '--title', 'fix: crew', '--agent', 'sentinel', '--complexity', 'easy']).trim();
  cliAs('captain', ['lock', 'pass:captain-watch', '--note', 'pass']);
  cliAs('captain', ['lock', task, '--note', 'pawn']);
  const awake = await reach('awake', 'pawn #' + task);
  // Two locks of the same second come by key: the order is not checked.
  assert.deepEqual([awake.label, ...awake.text.split(', ').sort()], ['Awake', `pawn #${task}`, '👑 captain']);
  cliAs('captain', ['unlock', 'pass:captain-watch']);
  cliAs('captain', ['unlock', task]);

  // Held: every pending wake waits (interval), then the login outage, which comes first.
  db.prepare("INSERT INTO passes (agent, at, summary, outcome) VALUES ('captain-watch', ?, '', 'quiet')").run(iso(0));
  db.prepare("INSERT INTO wakes (agent, kind, at) VALUES ('captain', 'pr-merged', ?)").run(iso(0));
  tick(0);
  assert.equal((await reach('held', 'every pending event waits')).text, 'every pending event waits: interval');
  cli(['outage', 'report', 'login', '--problem', 'logged out', '--action', 'log in']);
  const held = await reach('held', 'login outage');
  assert.deepEqual([held.label, held.text], ['Held', 'login outage: no session starts']);
  cli(['outage', 'resolve', 'login']);
  db.exec('DELETE FROM wakes');

  // "Click": the view "Agents" on "Activity".
  await tabTo(b, 'memory');
  await tabTo(b, 'active');
  await b.eval(`${line}.click()`);
  await waitFor(b, `${D}.view === 'agents' && document.querySelector('#activity-panel .feed') && !document.getElementById('tasks-view')`, 'click: the feed');
  assert.ok(await b.eval(`${line}.offsetParent !== null`), 'the line in the view "Agents" too');
  await tabTo(b, 'active');

  // Off hours and full slots: servers with another config.
  const cfgPath = path.join(APP, 'config.json');
  const cfg = fs.readFileSync(cfgPath, 'utf8');
  const other = async (extra, check) => {
    fs.writeFileSync(cfgPath, JSON.stringify({ ...JSON.parse(cfg), ...extra }));
    const second = await startServer();
    try { tick(0); await b.navigate(second.url); await check(); } finally { second.srv.kill(); fs.writeFileSync(cfgPath, cfg); }
  };
  await other({ wake: { days: ['sun', 'mon', 'tue', 'wed', 'thu', 'fri', 'sat'].filter((d, i) => i !== new Date().getDay()) } }, async () => {
    const off = await reach('off');
    assert.deepEqual([off.label, off.text], ['Off hours', 'outside the active hours']);
  });
  cliAs('cli', ['update', task, '--state', 'ready']);
  db.exec('DELETE FROM locks');
  db.prepare(`INSERT INTO prs (pr_key, repo, branch, sha, state, draft, checks, conflict, comments, reviews, threads, thread_comments, seen_at)
    VALUES ('https://github.com/acme/app/pull/899', 'acme/app', 'b', 's', 'open', 0, 'none', 0, 0, 0, 0, 0, 'x')`).run();
  await other({ open_prs_max: 1 }, async () => {
    assert.match((await reach('held', 'no free PR slot')).text, /^no free PR slot \(\d+ open PRs?( \+ \d+ starting)? \/ 1\)$/);
  });
  db.prepare("DELETE FROM prs WHERE pr_key LIKE '%/899'").run();
  cliAs('cli', ['update', task, '--state', 'ignored']);
  db.close();

  // No state relies on color alone: five marks and five visible words, one line each.
  for (const k of ['mark', 'label']) assert.equal(new Set(seen.map((l) => l[k])).size, 5, `${k} per state: ` + JSON.stringify(seen));
  assert.ok(seen.every((l) => l.mark && l.label && l.h < 40 && l.imgs === 0), JSON.stringify(seen));
}

(async () => {
  const { srv, url } = await startServer();
  server = srv;
  let b = await launch();
  try {
    await tableChecks(b, url);
    console.log('board: OK');
    await actionChecks(b, url);
    console.log('actions: OK');
    await outageChecks(b, url);
    console.log('outages: OK');
    await faviconChecks(b, url);
    console.log('favicon: OK');
    await hiddenTabChecks(b, url);
    console.log('hidden tab: OK');
    await questionChecks(b, url);
    console.log('questions: OK');
    await feedChecks(b, url);
    console.log('feed: OK');
    await epicChecks(b, url);
    console.log('epics: OK');
    await verdictChecks(b, url);
    console.log('verdict: OK');
    await textareaChecks(b, url);
    console.log('textareas: OK');
    await notificationChecks(b, url);
    console.log('notifications: OK');
    await signalChecks(b, url);
    console.log('signals: OK');
    await questionSignalChecks(b);
    console.log('questions about a signal: OK');
    await signalIgnoreEpicChecks(b, url);
    console.log('ignore and epic from a signal: OK');
    await memoryChecks(b, url);
    console.log('memory: OK');
    await wakesChecks(b, url);
    console.log('events: OK');
    await scheduleChecks(b, url);
    console.log('schedules: OK');
    await pauseChecks(b, url);
    console.log('pause: OK');
    await manualEpicChecks(b, url);
    console.log('manual epics: OK');
    await closingChecks(b, url);
    console.log('epic closing: OK');
    await pausedHidingChecks(b, url);
    console.log('paused hiding: OK');
    await kanbanChecks(b, url);
    console.log('kanban: OK');
    await todoChecks(b, url);
    console.log('to-dos: OK');
    await depotChecks(b, url);
    console.log('repos: OK');
    await collectChecks(b, url);
    console.log('collects: OK');
    await resultsChecks(b, url);
    console.log('results: OK');
    await thirdPartyChecks(b, url);
    console.log('third-party site: OK');
    await historyChecks(b, url);
    console.log('history: OK');
    await reportChecks(b, url);
    console.log('pawn report: OK');
    await slotChecks(b, url);
    console.log('slots and follow-ups: OK');
    await editDiffChecks(b, url);
    console.log('edit diff: OK');
    await activityChecks(b, url);
    console.log('activity: OK');
    await weekChecks(b, url);
    console.log('week: OK');
    await epicStatsChecks(b, url);
    console.log('automatic epics: OK');
    await operatorTaskChecks(b, url);
    console.log('operator task: OK');
    await viewChecks(b, url);
    console.log('views: OK');
    await prChecks(b, url);
    console.log('PRs: OK');
    await crewChecks(b, url);
    console.log('crew line: OK');
  } finally { await b.close(); }
  b = await launch({ dark: true });
  try {
    await b.navigate(url + '#task=1');
    await waitFor(b, `document.querySelector('.modal')`, 'dark dialog');
    await pillContrast(b);
    await b.screenshot(path.join(OUT, 'modal-dark.png'));
    await b.viewport(390, 800);
    await b.navigate(url);
    await waitFor(b, `document.querySelectorAll('tbody tr').length > 0`, 'mobile rows');
    await b.screenshot(path.join(OUT, 'table-narrow-dark.png'));
    await tabTo(b, 'activity');
    await b.screenshot(path.join(OUT, 'activity-narrow-dark.png'));
    const top = await b.eval(`(() => { const h = document.querySelector('header'); const l = h.querySelector('[data-act="crew"]').getBoundingClientRect();
      return { w: h.scrollWidth, win: innerWidth, left: l.left, right: l.right, h: l.height }; })()`);
    assert.ok(top.w <= top.win && top.left >= 0 && top.right <= top.win && top.h < 40, 'header at 390 pixels: ' + JSON.stringify(top));
    const pageWidth = await b.eval(`document.documentElement.scrollWidth`);
    // The zone of the strongest signals at 390 pixels: one line per row, no annotation, no scroll.
    await tabTo(b, 'active');
    const zn = await b.eval(`(() => { const rows = [...document.querySelectorAll('[data-strongest] [data-strong]')];
      return { n: rows.length, hs: rows.map((r) => Math.round(r.getBoundingClientRect().height)),
        notes: rows.filter((r) => r.querySelector('[data-strong-note]').offsetParent !== null).length,
        page: [...document.querySelectorAll('[data-strongest] [data-strong]')].every((r) => r.scrollWidth <= r.clientWidth + 1) }; })()`);
    assert.ok(zn.n > 0 && Math.max(...zn.hs) < 40 && zn.notes === 0 && zn.page, 'narrow zone: ' + JSON.stringify(zn));
    await b.navigate(url + '#task=' + kanbanEpic);
    await waitFor(b, `document.querySelector('.modal [data-kanban] [data-card]')`, 'dark and narrow kanban');
    const k = await b.eval(`(() => { const kb = document.querySelector('.modal [data-kanban]'); const before = kb.scrollWidth > kb.clientWidth;
      kb.scrollLeft = 2000; const m = document.querySelector('.modal').getBoundingClientRect();
      return { overflow: before, scrolled: kb.scrollLeft > 0, fits: m.right <= innerWidth + 1, page: document.documentElement.scrollWidth <= ${pageWidth},
        bg: getComputedStyle(document.querySelector('.modal .kb-card')).backgroundColor }; })()`);
    assert.ok(k.overflow && k.scrolled && k.fits && k.page, 'kanban that scrolls horizontally: ' + JSON.stringify(k));
    assert.notEqual(k.bg, 'rgb(255, 255, 255)', 'card in dark theme');
    await b.screenshot(path.join(OUT, 'kanban-narrow-dark.png'));
    console.log('dark and narrow: OK');
  } finally {
    await b.close();
    srv.kill();
  }
  fs.rmSync(APP, { recursive: true, force: true });
  fs.rmSync(FAKE_OUT, { recursive: true, force: true });
  console.log(`OK, screenshots in ${OUT}`);
})().catch((e) => { console.error(e); if (server) server.kill(); process.exit(1); });

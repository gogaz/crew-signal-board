'use strict';

// Single table of agents: identifier (resident id in the database, author, and display name) → name,
// icon, `routine` (id of its routine in the desktop app, also the agent of its passes in the
// feed; null: on demand), `launchable` ("Launch" button), `pr_pass` (`unblock`: the Unblock button). Filled by `setResidents` from the registry (`residents` of `/api/board`), then
// the engine roles (`ENGINE_AGENTS`). The order is the order of the filter. Every view that shows an
// author goes through `agentMeta`.
var AGENTS = {};
// Engine roles, outside the registry.
var ENGINE_AGENTS = {
  admiral: { icon: '⚓', name: 'admiral', routine: 'admiral' },
  skipper: { icon: '⛵', name: 'skipper', routine: null },
};
// Refusal reasons of a task (`closed_reason`, same list as `db::CLOSED_REASONS`).
var CLOSED_REASONS = [
  ['duplicate', 'Duplicate', 'another task already carries this work'],
  ['too-complex', 'Too complex', 'the value does not pay for the attention it needs'],
  ['too-big', 'Too big', 'good idea, but several PRs'],
  ['out-of-scope', 'Out of scope', 'outside the scope of the team'],
  ['wrong', 'Wrong', 'the finding is wrong'],
  ['no-value', 'No value', 'no real benefit'],
  ['other', 'Other', 'another reason, to give in the note'],
];
// Authors that are not agents (the page, the operator, the CLI without an agent): no icon.
var PEOPLE = ['board', 'operator', 'cli'];
// Notes of the operator, the only events that can be edited (same rule as `db::edit_note`).
var OPERATOR_NOTES = [['note', 'board'], ['notes', 'operator']];
// Session id that the harness knows. A session that csb started without a session id carries an id
// without hyphens: nothing resumes it.
var UUID = /^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/;
var EPIC_ICON = '🎖️';
// Skipper modes of an epic (same list as `db::SKIPPER_MODES`): the engine launches the skipper and
// the pawns of an automatic epic, nothing for a manual one.
var SKIPPER_MODES = ['auto', 'manual'];
var MODE_MANUAL = 'manual';
// Fields of the "New task" form (same keys as the body of `POST /api/tasks`).
var TASK_FORM_FIELDS = ['title', 'pr_url', 'source', 'repo', 'notes'];
var SKIPPER_AGENT = /^skipper-(\d+)$/;
var STATES = {
  'in-review': { label: 'In review', order: 0 },
  'in-progress': { label: 'In progress', order: 1 },
  ready: { label: 'Ready', order: 2 },
  proposed: { label: 'Proposed', order: 3 },
  merged: { label: 'Merged', order: 4 },
  ignored: { label: 'Ignored', order: 5 },
  paused: { label: 'Paused', order: 6 },
};
// Kanban columns of an epic, in flow order. The other states go to the collapsed area.
var KANBAN = [
  ['proposed', 'Proposed'], ['ready', 'Ready'], ['in-progress', 'In progress'], ['in-review', 'In review'], ['merged', 'Merged'],
];
var EVENT_ICONS = {
  created: '✳️', import: '📥', state: '🔀', 'go-ahead': '🟢', pawn: '♟️', diagnosis: '🩺',
  gate: '🚪', comment: '💬', note: '📝', session: '🗣️', answer: '🗳️', question: '❓',
  notes: '🗒️', health: '💯', outcome: '🔎', todo: '☑️', edit: '✍️',
  verdict: '👅', review: '👅',
};
// Kinds of a to-do (same list as `db::TODO_KINDS`): a text to send as is, or an action outside the
// board whose code blocks each get a Copy button.
var TODO_KINDS = {
  send: { icon: '📨', label: 'Text to send' },
  do: { icon: '🛠️', label: 'Action to do' },
};
// Mark of the last review of a PR, by its state (`state` of `reviews` in `/api/board`): a verdict
// (`ok`, `gaps`, `failed`), a review that runs, or one that waits for its next attempt.
var VERDICT_MARK = {
  ok: { icon: '✅', label: 'ok' },
  gaps: { icon: '⚠️', label: 'gaps' },
  running: { icon: '⏳', label: 'running' },
  waiting: { icon: '⏳', label: 'waiting for a new attempt' },
  failed: { icon: '❔', label: 'failed' },
};
// `source_ref` of an old `health` event (a score from before the review pawns) that points to its
// score: the detail is read on demand (`GET /api/health/<id>`).
var HEALTH_REF = /^health:(\d+)$/;
// Filters of the history of a task, kept by the tab (`sessionStorage`). "Operator and decisions"
// keeps the events of `PEOPLE` and the kinds of `DECISION_KINDS`.
var HISTORY_FILTERS = [['decisions', 'Operator and decisions'], ['all', 'All']];
var HISTORY_KEY = 'csb-history';
var DECISION_KINDS = ['decision', 'answer', 'question', 'state'];
// Length of the first line of a folded event.
var FIRST_LINE_MAX = 160;
// Text fields traced by an `edit` event (same list as `db::TRACED`): column, label. The event keeps
// the old value of each changed field in `before`.
var EDIT_FIELDS = [
  ['title', 'Title'], ['summary', 'Summary'], ['status', 'Status'], ['source', 'Source'], ['facts', 'Facts'],
  ['expected', 'Expected'], ['limits', 'Limits'], ['out_of_scope', 'Out of scope'], ['ranking', 'Ranking'],
  ['follow_up', 'Follow-up'], ['complexity_reason', 'Complexity reason'], ['pr_url', 'PR'], ['emoji', 'Emoji'],
];
// Above this number of lines, a field is not diffed: the page shows its two values.
var DIFF_MAX_LINES = 2000;
// Unchanged lines kept around a change in a diff.
var DIFF_CONTEXT = 2;
// Views of the page, in keyboard order: id, label, tooltip. The first one is the default. The panel
// of a view is `#<id>-view`, built only while the view is active.
var VIEWS = [
  ['tasks', 'Tasks', 'What needs you, then where the work stands: the epics, the tasks, the strongest signals'],
  ['prs', 'PRs', 'The open PRs by next step. The number counts the ones that wait for you: to merge, blocked or to read'],
  ['agents', 'Agents', 'What the agents see and do: activity and events, signals, results, memory, schedules'],
];
// Filter of the task table: id, label, states. Each state is in one choice. The first one is the default.
var TASK_FILTERS = [
  ['active', 'Active', ['proposed', 'ready', 'in-progress', 'in-review']],
  ['paused', 'Paused', ['paused']],
  ['closed', 'Closed', ['merged', 'ignored']],
];
// Next steps of an open PR (same list as `prs::step`), in the order of the groups: id, title of the
// group, words on a row, icon of the title. The last one is not the turn of the operator: it folds.
var PR_STEPS = [
  ['merge', 'Ready to merge', 'Ready to merge', '🚀'],
  ['blocked', 'Blocked', 'Blocked', '🚧'],
  ['read', 'Drafts to read', 'Draft to read', '📖'],
  ['waiting', 'In the pipeline', 'In the pipeline', '⏳'],
];
var PR_TURN = ['merge', 'blocked', 'read'];
// Tone (class of the pill) and words of each reason of `/api/board` that holds a PR, then of the
// verdicts that give a pill. `fail`: the PR cannot go on. `ask`: something to answer. `run`: a
// machine is at work or comes. `open-threads` and `gaps` carry more: see `prPills`.
var PR_REASONS = {
  conflict: ['fail', 'conflict with the base branch'],
  'checks-failed': ['fail', 'checks failed'],
  'no-checks': ['fail', 'no checks on the last commit'],
  'changes-requested': ['fail', 'changes requested'],
  'open-threads': ['ask', 'unresolved thread'],
  gaps: ['ask', 'gaps'],
  'checks-running': ['run', 'checks running'],
  'review-running': ['run', 'review running'],
  'review-due': ['run', 'review to come'],
  none: ['', 'no crew review'],
  failed: ['ask', 'review failed'],
};
// Full days without a commit from which the age of a PR is orange.
var PR_OLD_DAYS = 7;
// Groups of the view "PRs": id, label.
var PR_GROUPINGS = [['step', 'Next step'], ['epic', 'Epic']];
// Tabs of the view "Agents", in keyboard order. The first one is the default.
var TABS = ['activity', 'signals', 'results', 'memory', 'schedules'];
// Targets of a schedule (same list as `schedules::TARGET_KINDS`), with their label in the form.
var SCHEDULE_KINDS = [['resident', 'resident'], ['skipper', 'skipper of an epic'], ['collector', 'collector'], ['job', 'job']];
// Icon of a job in the "Schedules" tab: a command of the operator, not an agent.
var JOB_ICON = '⚙️';
// Kinds of a request of the operator (same list as `wakes::ASKED`): the button that queues it, its
// event kind on the task. Only these wakes can be cancelled.
var ASKED_KINDS = { 'unblock-asked': 'unblock', 'review-asked': 'review' };
// Engine role of a review asked (same name as `residents::REVIEW_ROLE`), shown with the fixed icon.
var REVIEW_ROLE = 'review';
// Words of the hold of a pending wake (`hold` of `GET /api/wakes`): never a time.
var HOLDS = {
  hours: 'held: outside the active hours',
  running: 'held: the agent is running',
  interval: 'held: interval',
  lock: 'held: lock on the PR',
  reviews: 'held: reviews running',
  checks: 'held: checks running',
  login: 'held: login outage',
};
// Holds that ▶ lifts, one at a time (`POST api/wakes/<id>/skip-<hold>`), with the title of the button.
var SKIPS = {
  interval: 'Skip the interval: the agent runs at the next tick, with all its events',
  checks: 'Skip the wait for the checks: the next tick delivers the events of this PR while its checks run',
};
// States of the crew (same list as `wakes::Crew`): the mark and the words of the line of the header.
var CREW = {
  asleep: { mark: '⚠', label: 'Asleep' },
  off: { mark: '☾', label: 'Off hours' },
  awake: { mark: '▶', label: 'Awake' },
  held: { mark: '⏸', label: 'Held' },
  idle: { mark: '○', label: 'Idle' },
};
// Agents named on the line of the crew; the others are counted.
var CREW_NAMES = 3;
var QUEUED_TITLE = 'Queued: see the Activity & events tab';
var TICK_LATE_NOTE = 'The tick timer is stopped: enable csb-tick.timer or run csb tick';
// How long the note of a click stays on screen.
var NOTE_MS = 6000;
// Time for which a first click arms a button of two clicks ("Confirm?").
var CONFIRM_MS = 3000;
// States of a signal or a family, computed by the server (`csb signal`).
var SIGNAL_STATES = {
  due: { label: 'due', order: 0 },
  weak: { label: 'weak', order: 1 },
  backlog: { label: 'backlog', order: 2 },
  task: { label: 'linked task', order: 3 },
  muted: { label: 'muted', order: 4 },
};
// Days in the timeline of a signal.
var SIGNAL_DAYS = 14;
// Filter by state of the "Signals" tab. "declined": declined and not due again (a page view of
// the state `weak` with a decline date).
var SIGNAL_FILTERS = [['due', 'due'], ['weak', 'weak'], ['declined', 'declined'], ['task', 'task linked'],
  ['muted', 'muted'], ['backlog', 'backlog'], ['all', 'all']];
// Order of the "Signals" tab: falling strength by default.
var SIGNAL_ORDERS = [['strength', 'strength'], ['last', 'last seen'], ['first', 'first seen'], ['days', 'days seen']];
// Rows per page of the "Signals" tab, a family counting as one row.
var SIGNAL_PAGE = 50;
// Rows of the "Strongest signals" zone without `open_prs_max`.
var STRONGEST_DEFAULT = 10;
var SECTIONS = [
  ['fingerprint', 'Fingerprint'], ['source', 'Source'], ['facts', 'Facts'], ['expected', 'Expected'],
  ['limits', 'Limits'], ['out_of_scope', 'Out of scope'], ['ranking', 'Ranking'], ['follow_up', 'Follow-up'],
];
// Days of passes in the feed, and days of the bars of an agent row.
var FEED_DAYS = 7;
// Outcome of a pass (same list as `db::PassOutcome`). A pass without an outcome is in progress.
var OUTCOMES = { work: 'work', quiet: 'quiet', silent: 'no pass published', failed: 'failed' };
var OUTCOME_NAMES = Object.keys(OUTCOMES);
var RELOAD_MS = 5000;
// The same poll while the tab is hidden: it keeps the number of the favicon fresh.
var HIDDEN_RELOAD_MS = 60000;
var INFO_MS = 15000;
var DAY_MS = 86400000;
// The favicon. An image cannot read the CSS variables of the page: its colors stand here, readable
// on a light and on a dark tab bar.
var ICON_BACK = {
  questions: '<circle cx="16" cy="16" r="16" fill="#c93232"/>',
  todos: '<rect width="32" height="32" rx="5" fill="#2f63d8"/>',
};
var ICON_HORIZON = {
  calm: { sky: '#3f9be0', ground: '#8a4f24', wings: '#ffd23f', outline: '#1b2230', turn: 0 },
  offline: { sky: '#b9bec7', ground: '#737a86', wings: '#f2f3f5', outline: '#3d434d', turn: -28 },
};

// SVG of the favicon: a number on its background, or the logo, an artificial horizon.
function faviconSvg(kind, count) {
  var body;
  if (ICON_BACK[kind]) {
    var many = count > 9;
    body = ICON_BACK[kind] + '<text x="16" y="' + (many ? 23 : 25) + '" text-anchor="middle" font-family="sans-serif"' +
      ' font-weight="700" font-size="' + (many ? 20 : 25) + '" fill="#fff">' + (many ? '9+' : count) + '</text>';
  } else {
    var h = ICON_HORIZON[kind];
    var wings = '<path d="M4 16H11L16 22L21 16H28" fill="none" stroke-linejoin="round" stroke-linecap="round" stroke="';
    body = '<clipPath id="c"><circle cx="16" cy="16" r="16"/></clipPath><g clip-path="url(#c)">' +
      '<g transform="rotate(' + h.turn + ' 16 16)"><rect x="-8" y="-8" width="48" height="24" fill="' + h.sky + '"/>' +
      '<rect x="-8" y="16" width="48" height="24" fill="' + h.ground + '"/><rect x="-8" y="15" width="48" height="2" fill="#fff"/></g></g>' +
      wings + h.outline + '" stroke-width="6"/>' + wings + h.wings + '" stroke-width="3.5"/>';
  }
  return '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32" data-icon="' + kind + '">' + body + '</svg>';
}
// An open epic without a merge for this long, and without a scheduled pass, is late.
var EPIC_LATE_MS = 5 * DAY_MS;
// "Results" tab: the comparisons, with the index of the previous week in each count of `week`.
var COMPARISONS = [
  ['same', 'Same point last week', 1, ' at the same point last week'],
  ['full', 'Full last week', 2, ' last week'],
];
var COMPARE_KEY = 'csb-week-compare';
// Row of the skippers in the table of the agents.
var SKIPPERS = 'skippers';
var CLOSED = ['merged', 'ignored'];
// Paused state: neither open nor closed (filter "Paused").
var PAUSED = 'paused';
// Images pasted or dropped into a text: types and size the server accepts.
var UPLOAD_TYPES = ['image/png', 'image/jpeg', 'image/webp', 'image/gif'];
var UPLOAD_MAX = 10 * 1024 * 1024;
// Keys (`q<id>`, `t<id>`, `o<id>`) of the questions, to-dos and outages already notified, shared
// between tabs.
var NOTIFIED_KEY = 'csb-notified';
// Above this, a single notification sums up what is new.
var NOTIFY_MAX = 3;
var IMAGE_REF = /!\[([^\]\n]*)\]\((uploads\/[0-9a-f]{32}\.(?:png|jpg|webp|gif))\)/g;

// Keeps a choice for the session of the browser tab.
function keep(key, value) {
  try { sessionStorage.setItem(key, value); } catch (e) { /* storage blocked */ }
}
// An epic: a task of the skipper agent with no parent. Its subtasks carry its id in parent_id.
function isEpic(t) { return !!t && t.agent === 'skipper' && !t.parent_id; }
// A manual epic: the only place that compares the mode with a value (same rule as `Task::is_manual`).
function isManual(t) { return isEpic(t) && t.skipper_mode === MODE_MANUAL; }

// Emoji of an epic, or the neutral icon until its skipper picks one.
function epicIcon(e) { return (e && e.emoji) || EPIC_ICON; }

function esc(s) {
  return String(s).replace(/[&<>"']/g, function (c) {
    return { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c];
  });
}

function safeUrl(u) {
  return typeof u === 'string' && /^https?:\/\/[^\s]+$/i.test(u) ? u : null;
}

// Value of a `datetime-local` field: the local minute of a UTC date.
function localInput(iso) {
  if (!iso) return '';
  var d = new Date(iso);
  return new Date(d.getTime() - d.getTimezoneOffset() * 60e3).toISOString().slice(0, 16);
}

// Middle value of a list of numbers, or null for an empty one.
function median(list) {
  if (!list.length) return null;
  var v = list.slice().sort(function (a, b) { return a - b; });
  var i = Math.floor(v.length / 2);
  return v.length % 2 ? v[i] : (v[i - 1] + v[i]) / 2;
}

// A number with one decimal at most.
function decimal(n) { return String(Math.round(n * 10) / 10); }

// A time in minutes, in words: minutes, then hours, then days from two days on.
function duration(min) {
  if (min === null) return '—';
  if (min < 60) return Math.round(min) + ' min';
  return min < 2880 ? decimal(min / 60) + ' h' : decimal(min / 1440) + ' d';
}

// First non-empty line of a body, without its leading Markdown marks (`#`, `>`, `-`, `*`), cut at
// FIRST_LINE_MAX characters with `…`. An empty body gives ''.
function firstLine(body) {
  var lines = String(body == null ? '' : body).split(/\r\n?|\n/);
  for (var i = 0; i < lines.length; i++) {
    var line = lines[i].replace(/^(?:\s*(?:#+|>+|[-*](?=\s)))+/, '').trim();
    if (!line) continue;
    var chars = Array.from(line);
    return chars.length > FIRST_LINE_MAX ? chars.slice(0, FIRST_LINE_MAX - 1).join('') + '…' : line;
  }
  return '';
}

function splitLines(s) {
  var text = String(s == null ? '' : s);
  return text === '' ? [] : text.split(/\r\n?|\n/);
}

// Line diff of two texts (longest common subsequence on the lines, after the common head and tail):
// [{ op: 'same' | 'del' | 'add', text }].
function lineDiff(a, b) {
  var x = splitLines(a), y = splitLines(b);
  var head = 0, tail = 0;
  while (head < x.length && head < y.length && x[head] === y[head]) head++;
  while (tail < x.length - head && tail < y.length - head && x[x.length - 1 - tail] === y[y.length - 1 - tail]) tail++;
  var xs = x.slice(head, x.length - tail), ys = y.slice(head, y.length - tail);
  var n = xs.length, m = ys.length, w = m + 1;
  var lcs = new Uint32Array((n + 1) * w);
  for (var i = n - 1; i >= 0; i--) {
    for (var j = m - 1; j >= 0; j--) {
      lcs[i * w + j] = xs[i] === ys[j] ? lcs[(i + 1) * w + j + 1] + 1 : Math.max(lcs[(i + 1) * w + j], lcs[i * w + j + 1]);
    }
  }
  var line = function (op) { return function (text) { return { op: op, text: text }; }; };
  var out = x.slice(0, head).map(line('same'));
  i = 0; j = 0;
  while (i < n && j < m) {
    if (xs[i] === ys[j]) { out.push({ op: 'same', text: xs[i] }); i++; j++; }
    else if (lcs[(i + 1) * w + j] >= lcs[i * w + j + 1]) out.push({ op: 'del', text: xs[i++] });
    else out.push({ op: 'add', text: ys[j++] });
  }
  return out.concat(xs.slice(i).map(line('del')), ys.slice(j).map(line('add')), x.slice(x.length - tail).map(line('same')));
}

// Folds the unchanged lines of a diff, except DIFF_CONTEXT lines around each change: a folded run
// becomes one line { op: 'fold', text: '⋯ n unchanged lines' }.
function foldDiff(lines) {
  var keep = lines.map(function () { return false; });
  lines.forEach(function (l, i) {
    if (l.op === 'same') return;
    for (var k = Math.max(0, i - DIFF_CONTEXT); k <= Math.min(lines.length - 1, i + DIFF_CONTEXT); k++) keep[k] = true;
  });
  var out = [], run = 0;
  var flush = function () {
    if (run) out.push({ op: 'fold', text: '⋯ ' + run + (run === 1 ? ' unchanged line' : ' unchanged lines') });
    run = 0;
  };
  lines.forEach(function (l, i) {
    if (keep[i]) { flush(); out.push(l); } else run++;
  });
  flush();
  return out;
}

// Event kept by the "Operator and decisions" filter of the history.
function isDecision(e) {
  return PEOPLE.indexOf(e.author) >= 0 || DECISION_KINDS.indexOf(e.kind) >= 0;
}

function quoteArg(s) {
  return /^[A-Za-z0-9_\/.:=@+-]+$/.test(s) ? s : "'" + s.replace(/'/g, "'\\''") + "'";
}

// Escapes first, then applies a tiny formatter: code spans and blocks, bold, headings, lists, links, line breaks.
function fmt(text) {
  var src = String(text == null ? '' : text).replace(/\u0000/g, '').replace(/\r\n?/g, '\n');
  var parts = src.split(/^```[^\n]*\n?/m);
  return parts.map(function (part, i) {
    if (i % 2 === 1) return '<pre><code>' + esc(part.replace(/\n$/, '')) + '</code></pre>';
    return blocks(part);
  }).join('');
}

function inline(s) {
  var codes = [];
  var out = esc(s).replace(/`([^`\n]+)`/g, function (_, c) {
    codes.push('<code>' + c + '</code>');
    return '\u0000' + (codes.length - 1) + '\u0000';
  });
  out = out.replace(IMAGE_REF, function (_, alt, src) {
    codes.push('<a class="thumb" href="' + src + '" target="_blank" rel="noopener noreferrer"><img src="' + src +
      '" alt="' + alt + '" loading="lazy"></a>');
    return '\u0000' + (codes.length - 1) + '\u0000';
  });
  out = out.replace(/\*\*([^*\n]+)\*\*/g, '<strong>$1</strong>');
  out = out.replace(/\[([^\]\n]+)\]\((https?:\/\/[^\s)<>\u0000]+)\)|(https?:\/\/[^\s<>\u0000]+)/g, function (m, label, url, bare) {
    var href = url || bare;
    var trail = '';
    if (bare) {
      var t = href.match(/[.,;:!?)\]]+$/);
      if (t) { trail = t[0]; href = href.slice(0, -trail.length); }
    }
    return '<a href="' + href + '" target="_blank" rel="noopener noreferrer">' + (label || href) + '</a>' + trail;
  });
  return out.replace(/\u0000(\d+)\u0000/g, function (_, n) { return codes[+n]; });
}

function blocks(text) {
  var html = '';
  var para = [];
  var stack = [];
  function flushPara() {
    if (para.length) html += '<p>' + para.map(inline).join('<br>') + '</p>';
    para = [];
  }
  function closeLists(depth) {
    while (stack.length > depth) html += '</li></' + stack.pop().tag + '>';
  }
  text.split('\n').forEach(function (line) {
    var li = line.match(/^(\s*)([-*]|\d+[.)])\s+(.*)$/);
    var h = line.match(/^#{1,6}\s+(.*)$/);
    if (li) {
      flushPara();
      var depth = Math.floor(li[1].replace(/\t/g, '  ').length / 2) + 1;
      var tag = /\d/.test(li[2]) ? 'ol' : 'ul';
      if (depth > stack.length + 1) depth = stack.length + 1;
      if (depth > stack.length) {
        html += '<' + tag + '><li>';
        stack.push({ tag: tag });
      } else {
        closeLists(depth);
        html += '</li><li>';
      }
      html += inline(li[3]);
    } else if (!line.trim()) {
      flushPara();
      closeLists(0);
    } else if (h) {
      flushPara();
      closeLists(0);
      html += '<h4>' + inline(h[1]) + '</h4>';
    } else if (stack.length && /^\s+/.test(line)) {
      html += '<br>' + inline(line.trim());
    } else {
      closeLists(0);
      para.push(line);
    }
  });
  flushPara();
  closeLists(0);
  return html;
}

// Paths of the images cited in a text (thumbnails of a question).
function images(text) {
  var out = [];
  String(text || '').replace(IMAGE_REF, function (_, alt, src) { out.push(src); return _; });
  return out;
}

function isImage(f) { return !!f && UPLOAD_TYPES.indexOf(f.type) >= 0; }

// Images of a DataTransfer (paste or drop): its files, otherwise its items of kind file.
function imageFiles(dt) {
  if (!dt) return [];
  var files = [].slice.call(dt.files || []);
  if (!files.length) {
    files = [].slice.call(dt.items || []).filter(function (it) { return it.kind === 'file'; })
      .map(function (it) { return it.getAsFile(); });
  }
  return files.filter(isImage);
}

function board() {
  return {
    // "Code" roles of the engine (`collector`, `auditor`): icon from `roles` of
    // `/api/board`, read from the registry. Outside the residents and the filter.
    ROLES: {},
    AGENTS: AGENTS, CLOSED_REASONS: CLOSED_REASONS, STATES: STATES, SECTIONS: SECTIONS, EVENT_ICONS: EVENT_ICONS, VERDICT_MARK: VERDICT_MARK,
    SIGNAL_STATES: SIGNAL_STATES, SIGNAL_FILTERS: SIGNAL_FILTERS, SIGNAL_ORDERS: SIGNAL_ORDERS, HISTORY_FILTERS: HISTORY_FILTERS, TODO_KINDS: TODO_KINDS,
    fmt: fmt, safeUrl: safeUrl, images: images, firstLine: firstLine,
    tasks: [],
    events: {},
    outages: [],
    locks: [],
    passes: [],
    // Open questions (`questions` of `/api/board`), paused tasks included: see `questions`.
    allQuestions: [],
    // Open to-dos of the operator (`todos` of `/api/board`), the oldest first, paused tasks
    // included: see `todos`.
    allTodos: [],
    // Last review of each open PR (`reviews` of `/api/board`).
    reviews: [],
    // Registry of the repos (`repos` of `/api/board`): key, GitHub slug, status, default.
    repos: [],
    signals: { today: '', history_days: 0, signals: [], families: [], annotations: {} },
    collects: [],
    // Measures per agent of this week and of the previous one (`week` of `/api/board`).
    week: { start: '', proof: {}, agents: [] },
    // Automatic epics (`epics` of `/api/board`): the open ones, and the summary of the finished ones.
    epicStats: { open: [], closed: {} },
    COMPARISONS: COMPARISONS,
    comparison: COMPARISONS[0][0],
    // True when the row of the skippers is unfolded.
    skippersOpen: false,
    // Daily counts (`activity` of `/api/board`): the page only draws them.
    activity: null,
    // PR slots of `/api/board` (`csb slots --json`): open, starting, used, max, free.
    slots: null,
    // Open PRs of the PR watch with their next step (`prs`), and the counts of merged PRs (`merged_prs`).
    prs: [],
    mergedPrs: null,
    PR_GROUPINGS: PR_GROUPINGS,
    prGrouping: PR_GROUPINGS[0][0],
    // True when the group "In the pipeline" is unfolded.
    prsUnfolded: false,
    // "Activity & events" tab: quiet passes shown in the list of passes.
    quietShown: false,
    signalError: '',
    familyOpen: {},
    // "Signals" tab: filter by state, order and page (from 0). Signal or family key in view
    // after a click in the "Strongest signals" zone.
    signalState: 'due',
    signalOrder: 'strength',
    signalPage: 0,
    signalFocus: null,
    // Tab of the modal of a task: `history` or `signals`.
    modalTab: 'history',
    // Annotations of the "Signals" tab: unfolded keys, the key being edited and its text.
    annotationOpen: {},
    annotating: null,
    annotationText: '',
    // Memory of the agents (`memory` of `/api/board`): current entries, each with its `history`.
    memory: [],
    memoryError: '',
    memoryOpen: {},
    memoryEdit: null,
    memoryText: '',
    memoryExpires: '',
    questionError: '',
    // To-do shown in its dialog, its result, its drop note, the copied block (key) and the errors.
    todoId: null,
    todoResult: '',
    todoNote: '',
    todoCopied: '',
    // Drafts that the operator marked "Ready for review" (PR key → true), until the watch reads the
    // change; and the error of the last try.
    prAsked: {},
    prError: '',
    // Key of the button armed by a first click (`confirmTwice`), and its timer.
    confirmKey: null,
    confirmTimer: null,
    todoCopyError: '',
    todoError: '',
    freeKey: null,
    // Id of the question whose dialog is open ("Details" of a question with a detail).
    questionId: null,
    freeText: '',
    feedError: '',
    openCmd: null,
    outageError: '',
    version: '',
    loadedAt: null,
    error: '',
    offline: '',
    VIEWS: VIEWS,
    // Active view, filter of the task table, tab of the view "Agents".
    view: VIEWS[0][0],
    TASK_FILTERS: TASK_FILTERS,
    taskFilter: TASK_FILTERS[0][0],
    tab: TABS[0],
    // State of the crew (`crew` of `/api/board`): { state, reason, running, holds }.
    crew: null,
    query: '',
    openId: null,
    copied: '',
    now: Date.now(),
    token: '',
    info: null,
    busy: false,
    actionError: '',
    note: '',
    editId: null,
    editText: '',
    // History of the modal: filter of the tab, ids of the unfolded events, details of the
    // scores read on demand (event id → { loading, detail, error }). Kept across the reloads.
    historyFilter: 'decisions',
    unfolded: {},
    healthDetails: {},
    selected: '',
    // Filter agent kept by the tab, applied to the first registry received.
    pendingAgent: null,
    residentsKey: '',
    // Task for which the operator picks the refusal reason: { id, note }.
    rejecting: null,
    // Epic whose closing reason is asked: { id, reason, error }.
    closingEpic: null,
    epicForm: null,
    epicError: '',
    // "New task" form: { title, pr_url, source, repo, notes }. `taskDuplicate`: id of the task
    // that a 409 names.
    taskForm: null,
    taskError: '',
    taskDuplicate: null,
    uploading: 0,
    uploadError: '',
    // Wakes of `/api/board`: the count of the "Activity & events" tab and the requests that wait.
    wakes: { pending: 0, asked: [] },
    // `GET /api/wakes`, read while the "Activity & events" tab is open: { tick, pending, bulks }.
    wakesData: null,
    wakesError: '',
    // `GET /api/schedules`, read while the "Schedules" tab is open: { schedules, targets, models }.
    schedulesData: null,
    schedulesError: '',
    // Form of a new schedule; a refusal of the engine shows in `scheduleError`.
    scheduleForm: { kind: 'resident', target: '', rule: 'cron', cron: '', at: '', model: '', reason: '' },
    scheduleError: '',
    // Modal of a schedule: null (closed), or a copy of its values made at the opening, that the
    // refresh never replaces. `was`: the time rule at the opening.
    scheduleEdit: null,
    scheduleEditError: '',
    // Short note at the bottom of the page (the answer of Unblock and Reassess).
    flash: '',
    flashTimer: null,
    notifyState: window.Notification ? window.Notification.permission : 'absent',
    notifiedMem: null,
    // Time of the last poll of the board.
    polledAt: 0,

    init: function () {
      var self = this;
      var meta = document.querySelector('meta[name="board-token"]');
      self.token = meta ? meta.content : '';
      // The registry comes with `/api/board`, sometimes after `/api/info`. Every read of `AGENTS`
      // goes through the reactive object: a view computed before the registry is computed again when it comes.
      AGENTS = self.AGENTS;
      if (!self.token) {
        self.error = 'Page without a token: open the board at http://127.0.0.1:8737/.';
        return;
      }
      try { self.pendingAgent = sessionStorage.getItem('csb-agent') || ''; } catch (e) { self.pendingAgent = ''; }
      self.readView();
      try { self.comparison = sessionStorage.getItem(COMPARE_KEY) === 'full' ? 'full' : 'same'; } catch (e) { self.comparison = 'same'; }
      try { self.historyFilter = sessionStorage.getItem(HISTORY_KEY) === 'all' ? 'all' : 'decisions'; } catch (e) { self.historyFilter = 'decisions'; }
      self.load();
      self.loadInfo();
      self.readHash();
      // Refresh by polling: a request of a few bytes (304) every 5 s,
      // or every minute while the tab is hidden. The server stops once no tab is open.
      setInterval(function () {
        if (!document.hidden || Date.now() - self.polledAt >= HIDDEN_RELOAD_MS) self.load();
      }, RELOAD_MS);
      setInterval(function () { if (!document.hidden) self.loadInfo(); }, INFO_MS);
      setInterval(function () { self.now = Date.now(); }, 15000);
      document.addEventListener('visibilitychange', function () {
        if (document.hidden) return;
        self.now = Date.now();
        self.load();
        self.loadInfo();
      });
      window.addEventListener('hashchange', function () { self.readHash(); });
      self.listenTextareas();
      self.$watch('favicon', function (href) { document.querySelector('link[rel="icon"]').href = href; });
      // A change of the agent or text filter brings the "Signals" tab back to its first page.
      self.$watch('query', function () { self.signalPage = 0; });
      self.$watch('selected', function () { self.signalPage = 0; });
      window.addEventListener('keydown', function (e) {
        if (e.key !== 'Escape') return;
        if (self.closingEpic !== null) self.closingEpic = null;
        else if (self.rejecting !== null) self.rejecting = null;
        else if (self.todoId !== null) self.closeTodo();
        else if (self.questionId !== null) self.closeQuestion();
        else if (self.freeKey !== null) self.freeKey = null;
        else if (self.editId !== null) self.editId = null;
        else if (self.annotating !== null) self.annotating = null;
        else if (self.memoryEdit !== null) self.memoryEdit = null;
        else if (self.epicForm !== null) self.epicForm = null;
        else if (self.taskForm !== null) self.taskForm = null;
        else if (self.scheduleEdit !== null) self.scheduleEdit = null;
        else self.close();
      });
    },

    // In all textareas: Ctrl+Enter (Cmd+Enter) clicks the `data-send` button of the
    // `data-send-scope` block; a pasted or dropped image goes to the server and its reference is inserted at the
    // cursor.
    listenTextareas: function () {
      var self = this;
      function textarea(e) { return e.target && e.target.tagName === 'TEXTAREA' ? e.target : null; }
      document.addEventListener('keydown', function (e) {
        var ta = textarea(e);
        if (!ta || e.key !== 'Enter' || !(e.ctrlKey || e.metaKey)) return;
        var scope = ta.closest('[data-send-scope]');
        var btn = scope && scope.querySelector('[data-send]');
        e.preventDefault();
        if (btn && !btn.disabled) btn.click();
      });
      document.addEventListener('paste', function (e) {
        var ta = textarea(e);
        var files = ta ? imageFiles(e.clipboardData) : [];
        if (!files.length) return;
        e.preventDefault();
        self.uploadInto(ta, files);
      });
      document.addEventListener('dragover', function (e) {
        if (textarea(e) && e.dataTransfer && [].indexOf.call(e.dataTransfer.types || [], 'Files') >= 0) e.preventDefault();
      });
      document.addEventListener('drop', function (e) {
        var ta = textarea(e);
        var files = ta ? imageFiles(e.dataTransfer) : [];
        if (!files.length) return;
        e.preventDefault();
        self.uploadInto(ta, files);
      });
    },

    // Sends the images one by one (raw body, image type, token) and inserts
    // `![image](uploads/<name>)` at the cursor position.
    uploadInto: function (ta, files) {
      var self = this;
      self.uploadError = '';
      return files.reduce(function (done, f) {
        return done.then(function () {
          if (f.size > UPLOAD_MAX) throw new Error('image larger than 10 MB');
          self.uploading++;
          return fetch('api/uploads', {
            method: 'POST',
            headers: { 'Content-Type': f.type, 'X-Board-Token': self.token },
            body: f,
          }).then(function (r) {
            return r.json().catch(function () { return {}; }).then(function (j) {
              if (!r.ok) throw new Error(j.error || ('HTTP ' + r.status));
              return j;
            });
          }).then(function (j) {
            ta.setRangeText(j.markdown, ta.selectionStart, ta.selectionEnd, 'end');
            ta.dispatchEvent(new Event('input', { bubbles: true }));
          }).finally(function () { self.uploading--; });
        });
      }, Promise.resolve()).catch(function (e) {
        self.uploadError = 'Image not sent: ' + (e && e.message ? e.message : e);
      });
    },

    // GET with the token. A 403 means that the server restarted with another token: the page
    // reloads once to take the new one.
    getJson: function (path, headers) {
      var h = { 'X-Board-Token': this.token };
      Object.keys(headers || {}).forEach(function (k) { h[k] = headers[k]; });
      return fetch(path, { headers: h, cache: 'no-store' }).then(function (r) {
        if (r.status === 403) {
          var key = 'csb-reloaded';
          var last = 0;
          try { last = +sessionStorage.getItem(key) || 0; } catch (e) { last = 0; }
          if (Date.now() - last > 60000) {
            try { sessionStorage.setItem(key, String(Date.now())); } catch (e) { /* storage blocked */ }
            location.reload();
          }
          throw new Error('token refused: reload the page');
        }
        return r;
      });
    },

    load: function (force) {
      var self = this;
      self.polledAt = Date.now();
      return self.getJson('api/board', force || !self.version ? {} : { 'If-None-Match': '"' + self.version + '"' })
        .then(function (r) {
          if (r.status === 304) return null;
          if (!r.ok) throw new Error('HTTP ' + r.status);
          return r.json();
        })
        .then(function (j) {
          self.offline = '';
          self.loadedAt = new Date().toISOString();
          self.now = Date.now();
          // The holds change with the clock, not with a write: read the tab at each refresh.
          if (!document.hidden) self.loadTab();
          if (!j) return;
          self.setResidents(j.residents || []);
          self.tasks = j.tasks;
          self.events = j.events;
          self.outages = j.outages || [];
          self.locks = j.locks || [];
          self.passes = j.passes || [];
          self.allQuestions = j.questions || [];
          self.allTodos = j.todos || [];
          self.reviews = j.reviews || [];
          self.repos = j.repos || [];
          self.signals = j.signals || { today: '', history_days: 0, signals: [], families: [], annotations: {} };
          self.memory = j.memory || [];
          self.collects = j.collects || [];
          self.week = j.week || { start: '', proof: {}, agents: [] };
          self.epicStats = j.epics || { open: [], closed: {} };
          self.activity = j.activity || null;
          self.slots = j.slots || null;
          self.prs = j.prs || [];
          Object.keys(self.prAsked).forEach(function (key) {
            if (!self.prs.some(function (p) { return p.pr === key && p.draft; })) delete self.prAsked[key];
          });
          self.mergedPrs = j.merged_prs || null;
          self.wakes = j.wakes || { pending: 0, asked: [] };
          self.crew = j.crew || null;
          self.setRoles(j.roles || {});
          self.notifyNew();
          document.title = (self.outages.length ? '⚠ ' : '') +
            (self.questions.length ? '(' + self.questions.length + ') ' : '') + 'Crew Signal Board';
          self.version = j.version;
          self.error = '';
        }, function (e) {
          self.offline = 'Server unreachable: ' + (e && e.message ? e.message : e);
          if (!self.loadedAt) self.error = self.offline;
        });
    },

    // Fills `AGENTS` with the registry of the residents, then the engine roles. The filter kept
    // by the tab applies to the first registry received.
    setResidents: function (residents) {
      var self = this;
      var key = JSON.stringify(residents);
      if (key !== self.residentsKey) {
        self.residentsKey = key;
        Object.keys(self.AGENTS).forEach(function (k) { delete self.AGENTS[k]; });
        residents.forEach(function (a) {
          self.AGENTS[a.id] = { icon: a.icon, name: a.id, routine: a.routine || null,
            launchable: !!a.launchable, arbiter: !!a.arbiter, pr_pass: a.pr_pass || null };
        });
        Object.keys(ENGINE_AGENTS).forEach(function (k) { self.AGENTS[k] = ENGINE_AGENTS[k]; });
      }
      if (self.pendingAgent !== null) {
        self.selected = AGENTS[self.pendingAgent] ? self.pendingAgent : '';
        self.pendingAgent = null;
      }
    },

    // Replaces the engine roles in the reactive object, without creating it again.
    setRoles: function (roles) {
      var self = this;
      Object.keys(self.ROLES).forEach(function (k) { if (!roles[k]) delete self.ROLES[k]; });
      Object.keys(roles).forEach(function (k) {
        var r = self.ROLES[k];
        if (!r || r.icon !== roles[k].icon) self.ROLES[k] = { name: k, icon: roles[k].icon };
      });
    },

    // Name of the arbiter of the residents (the captain), who reads the notes and proposes to resume tasks.
    get arbiterName() {
      var key = Object.keys(this.AGENTS).find(function (k) { return AGENTS[k].arbiter; });
      return key ? AGENTS[key].name : 'the captain';
    },

    // Registry agent that carries the pass limited to one PR (`unblock`), or null.
    prAgent: function (pass) {
      var key = Object.keys(AGENTS).find(function (k) { return AGENTS[k].pr_pass === pass; });
      return key ? AGENTS[key] : null;
    },

    // Icon of an event: its kind, otherwise the resident whose `pr_pass` has this name (pass
    // limited to one PR), otherwise the agent whose id is the kind.
    eventIcon: function (kind) {
      var pr = this.prAgent(kind);
      return EVENT_ICONS[kind] || (pr && pr.icon) || (AGENTS[kind] && AGENTS[kind].icon) || '•';
    },

    // Browser notification for each question, to-do or outage that appeared since the last
    // load, in this tab or another one (localStorage). The first pass, with no kept
    // list, notifies nothing: it keeps what is already there.
    notifyNew: function () {
      var self = this;
      var items = self.outages.map(function (o) {
        return { key: 'o' + o.id, title: '⚠ Outage: ' + o.tool, body: o.problem };
      }).concat(self.allQuestions.map(function (q) {
        var m = self.agentMeta(q.author);
        return { key: 'q' + q.id, title: (m.icon ? m.icon + ' ' : '') + 'Decision to make · ' + m.name, body: q.question, task: q.task_id,
          held: self.isHeld(q.task_id) };
      })).concat(self.allTodos.map(function (t) {
        return { key: 't' + t.id, title: self.todoIcon(t) + ' To do · ' + self.agentMeta(t.author).name, body: t.title, todo: t.id,
          held: self.isHeld(t.task_id) };
      }));
      var seen = null;
      try { seen = JSON.parse(localStorage.getItem(NOTIFIED_KEY)); } catch (e) { seen = null; }
      if (!Array.isArray(seen)) seen = self.notifiedMem;
      // Every open item counts as seen, a hidden one too: a resumed task notifies nothing again.
      var keys = items.map(function (it) { return it.key; });
      items = items.filter(function (it) { return !it.held; });
      self.notifiedMem = keys;
      try { localStorage.setItem(NOTIFIED_KEY, JSON.stringify(keys)); } catch (e) { /* storage blocked */ }
      var N = window.Notification;
      if (!seen || !N || N.permission !== 'granted') return;
      var fresh = items.filter(function (it) { return seen.indexOf(it.key) < 0; });
      if (fresh.length > NOTIFY_MAX) {
        self.notify({ key: 'lot', title: 'Crew Signal Board', body: fresh.length + ' new decisions, to-dos or outages' });
      } else {
        fresh.forEach(function (it) { self.notify(it); });
      }
    },

    // The click brings the tab to the front and opens the to-do, or the task of the question.
    notify: function (it) {
      var self = this;
      try {
        var n = new window.Notification(it.title, { body: it.body, tag: 'csb-' + it.key });
        n.onclick = function () {
          window.focus();
          if (it.todo) self.openTodo(it.todo);
          else if (it.task) self.open(it.task);
          else { self.setView('tasks'); window.scrollTo(0, 0); }
          n.close();
        };
      } catch (e) { /* notifications unavailable */ }
    },

    askNotify: function () {
      var self = this;
      var N = window.Notification;
      if (!N) return;
      Promise.resolve(N.requestPermission()).then(function (p) { self.notifyState = p; });
    },

    readHash: function () {
      var m = location.hash.match(/^#task=(\d+)$/);
      var id = m ? +m[1] : null;
      if (id !== this.openId) this.modalTab = 'history';
      this.openId = id;
    },

    open: function (id) {
      this.note = '';
      this.editId = null;
      this.actionError = '';
      location.hash = 'task=' + id;
    },

    close: function () {
      if (this.openId === null) return;
      history.replaceState(null, '', location.pathname + location.search);
      this.openId = null;
    },

    get visible() {
      var q = this.query.trim().toLowerCase();
      var want = this.taskFilter;
      return this.filterTasks(want).filter(function (t) {
        if (!q) return true;
        return [t.title, t.summary, t.status, t.fingerprint, t.agent, t.state].join(' ').toLowerCase().indexOf(q) >= 0;
      }).sort(function (a, b) {
        if (want === 'paused') return a.paused_at < b.paused_at ? 1 : -1;
        return (want === 'closed' ? 0 : STATES[a.state].order - STATES[b.state].order) || (a.updated_at < b.updated_at ? 1 : -1);
      });
    },

    // Tasks of a choice of the filter. An open epic is in its zone, not in the table. A subtask of a
    // known epic is in no choice: it lives in the kanban of its epic.
    filterTasks: function (key) {
      var self = this;
      var sel = this.selected;
      var states = TASK_FILTERS.filter(function (f) { return f[0] === key; })[0][2];
      return this.tasks.filter(function (t) {
        if (states.indexOf(t.state) < 0 || self.epicOf(t)) return false;
        if (isEpic(t) && t.state !== PAUSED && CLOSED.indexOf(t.state) < 0) return false;
        return !sel || t.agent === sel;
      });
    },

    // The view and the tabs kept by the browser tab. Without a view, the `csb-tab` of an older page
    // gives it: a tab of the tasks opens "Tasks", another one opens "Agents".
    readView: function () {
      var kept = function (key) { try { return sessionStorage.getItem(key); } catch (e) { return null; } };
      var view = kept('csb-view');
      var tab = kept('csb-tab');
      var filter = kept('csb-task-filter') || tab;
      if (tab === 'wakes') tab = 'activity'; // The events had their own tab.
      if (TABS.indexOf(tab) >= 0) this.tab = tab;
      if (TASK_FILTERS.some(function (f) { return f[0] === filter; })) this.taskFilter = filter;
      this.prsUnfolded = kept('csb-prs-unfolded') === 'yes';
      if (kept('csb-prs-grouping') === 'epic') this.prGrouping = 'epic';
      if (VIEWS.some(function (v) { return v[0] === view; })) this.view = view;
      else if (TABS.indexOf(tab) >= 0) this.view = 'agents';
    },

    // Item `step` places after `current` in `list`, in a loop (arrows of the keyboard).
    nextOf: function (list, current, step) {
      return list[(list.indexOf(current) + step + list.length) % list.length];
    },

    moveView: function (step) {
      this.setView(this.nextOf(VIEWS.map(function (v) { return v[0]; }), this.view, step), true);
    },

    setView: function (view, focus) {
      this.view = view;
      this.loadTab();
      keep('csb-view', view);
      if (focus) document.getElementById('view-' + view).focus();
    },

    setTaskFilter: function (key) {
      this.taskFilter = key;
      keep('csb-task-filter', key);
    },

    viewLabel: function (v) { return v[0] === 'prs' ? v[1] + ' (' + this.prsForMe + ')' : v[1]; },

    // PRs that wait for the operator, whatever the filters.
    get prsForMe() {
      return this.prs.filter(function (p) { return PR_TURN.indexOf(p.step) >= 0; }).length;
    },

    // Why a PR stands where it is, then the agents expected on it: one pill each. A normal state has
    // no pill. A queued review says more than "review to come". The board reviews no PR without a task:
    // its row says "No linked task" instead of "no crew review".
    prPills: function (p) {
      var self = this;
      var asked = p.agents.some(function (a) { return a.agent === REVIEW_ROLE; });
      var out = p.reasons.concat(p.verdict).filter(function (r) {
        return PR_REASONS[r] && !(r === 'review-due' && asked) && !(r === 'none' && !p.task);
      }).filter(function (r, i, all) { return all.indexOf(r) === i; }).map(function (r) {
        var text = PR_REASONS[r][1];
        if (r === 'open-threads') text = p.open_threads + ' ' + text + (p.open_threads > 1 ? 's' : '');
        if (r === 'gaps' && p.verdict_reason) text += ': ' + p.verdict_reason;
        return { key: r, tone: PR_REASONS[r][0], text: text, title: text };
      });
      return out.concat(p.agents.map(function (a) {
        var m = self.wakeAgent(a.agent);
        var why = a.state === 'running' ? 'running' : self.holdWords(a.hold) || 'queued for the next tick';
        return { key: 'agent-' + a.agent, tone: 'run', text: m.icon + ' ' + a.state, title: m.name + ' · ' + why };
      }));
    },

    // "Ready for review" marks the draft as ready on the forge, with two clicks. The row then says
    // "Asked": the watch reads the change, the page does not guess it.
    prReady: function (key) {
      var self = this;
      return self.confirmTwice('pr-ready:' + key, function () {
        return self.post('api/prs/ready', { pr: key }, 'prError').then(function (j) {
          if (j) self.prAsked[key] = true;
        });
      });
    },

    // Age of the last commit of a PR, or null without a date. Full days, hours or minutes,
    // rounded down: `ago` rounds to the nearest one, so it would say 7 days before the row turns orange.
    prAge: function (at) {
      var ms = this.now - Date.parse(at);
      if (isNaN(ms)) return null;
      var minutes = Math.max(0, Math.floor(ms / 60000));
      var hours = Math.floor(minutes / 60);
      var days = Math.floor(hours / 24);
      var text = days ? days + ' d' : hours ? hours + ' h' : minutes ? minutes + ' min' : '<1 min';
      return { text: text, tone: days >= PR_OLD_DAYS ? 'pill warn' : 'muted',
        title: 'Last commit seen on ' + this.date(at) };
    },

    // Rows of the view "PRs", with the agent and text filters, the oldest head sha first.
    get prRows() {
      var self = this;
      var q = self.query.trim().toLowerCase();
      return self.prs.map(function (p) {
        var task = p.task ? self.task(p.task) : null;
        var epic = self.epicOf(task) || null;
        var number = p.pr.match(/\/pull\/(\d+)$/);
        return { key: p.pr, step: p.step, task: task, unlinked: !p.task, epic: epic, ref: number ? '#' + number[1] : p.pr,
          title: p.title || (task && task.title) || '', pills: self.prPills(p), age: self.prAge(p.sha_at),
          stepWords: PR_STEPS.filter(function (s) { return s[0] === p.step; })[0][2],
          // No agent is expected on a blocked PR: the pill of the agent of 👊 replaces its button.
          unblock: p.step === 'blocked' && task ? self.actions(task).filter(function (a) { return a.act === 'unblock'; }) : [] };
      }).filter(function (r) {
        if (self.selected && !(r.task && r.task.agent === self.selected)) return false;
        return !q || [r.title, r.key, r.pills.map(function (x) { return x.text; }).join(' '), r.task ? r.task.title : '', r.epic ? r.epic.title : ''].join(' ').toLowerCase().indexOf(q) >= 0;
      });
    },

    // Blocks of the view "PRs". By step: the turn of the operator, then "In the pipeline"
    // (`fold`), without its rows until it is unfolded. By epic: every row, the PRs without an epic last.
    get prGroups() {
      var self = this;
      var rows = self.prRows;
      if (self.prGrouping === 'epic') {
        var groups = [];
        rows.filter(function (r) { return r.epic; }).forEach(function (r) {
          var key = 'epic-' + r.epic.id;
          var g = groups.find(function (x) { return x.key === key; });
          if (!g) groups.push(g = { key: key, title: epicIcon(r.epic) + ' ' + r.epic.title, count: 0, rows: [] });
          g.count = g.rows.push(r);
        });
        var alone = rows.filter(function (r) { return !r.epic; });
        return alone.length ? groups.concat({ key: 'no-epic', title: 'No epic', count: alone.length, rows: alone }) : groups;
      }
      return PR_STEPS.map(function (s) {
        var own = rows.filter(function (r) { return r.step === s[0]; });
        var fold = PR_TURN.indexOf(s[0]) < 0;
        return { key: s[0], title: s[1], icon: s[3], fold: fold, count: own.length, rows: fold && !self.prsUnfolded ? [] : own };
      }).filter(function (g) { return g.count; });
    },

    // The line of the view "PRs" when it has nothing to show for the operator, or ''.
    get prsEmpty() {
      var rows = this.prRows;
      if (this.prGrouping === 'epic' ? rows.length : rows.some(function (r) { return PR_TURN.indexOf(r.step) >= 0; })) return '';
      var hidden = this.prGrouping === 'epic' ? this.prs.length : this.prsForMe;
      return hidden ? 'No PR with these filters.' : this.prGrouping === 'epic' ? 'No open PR.' : 'No PR waits for you.';
    },

    setPrGrouping: function (key) {
      this.prGrouping = key;
      keep('csb-prs-grouping', key);
    },

    foldPrs: function () {
      this.prsUnfolded = !this.prsUnfolded;
      keep('csb-prs-unfolded', this.prsUnfolded ? 'yes' : 'no');
    },

    moveTab: function (step) { this.setTab(this.nextOf(TABS, this.tab, step), true); },

    // A tab of the view "Agents".
    setTab: function (tab, focus) {
      this.tab = tab;
      this.loadTab();
      keep('csb-tab', tab);
      if (focus) document.getElementById('tab-' + tab).focus();
    },

    // Reads the route of the tab on screen, for the tabs that have their own.
    loadTab: function () {
      if (this.view !== 'agents') return;
      if (this.tab === 'activity') this.loadWakes();
      if (this.tab === 'schedules') this.loadSchedules();
    },

    // The feed: the tab "Activity & events" of the view "Agents".
    openFeed: function () {
      this.setView('agents');
      this.setTab('activity');
    },

    // Open questions and to-dos: what waits for the operator, whatever the filters.
    get needs() { return this.questions.length + this.todos.length; },

    // The favicon: the questions first, because an agent may wait for the answer, then the to-dos.
    // It claims nothing before the first answer of the server.
    get favicon() {
      var kind = this.offline ? 'offline' : this.questions.length ? 'questions' : this.todos.length ? 'todos' : 'calm';
      if (kind !== 'offline' && !this.loadedAt) return 'data:,';
      var count = kind === 'questions' ? this.questions.length : this.todos.length;
      return 'data:image/svg+xml,' + encodeURIComponent(faviconSvg(kind, count));
    },

    // Who holds a lock, from its key: an agent for a pass or an epic, a pawn for a task or a PR.
    runnerName: function (key) {
      if (key.indexOf('pass:') === 0) return this.who(key.slice(5));
      var epic = /^\d+$/.test(key) ? this.task(+key) : null;
      if (isEpic(epic)) return this.agentMeta('skipper-' + key).short;
      var pr = key.match(/\/pull\/(\d+)$/);
      return pr ? 'pawn on PR #' + pr[1] : 'pawn #' + key;
    },

    // PR slots in words: the pawns without a PR yet stay apart from the open PRs, so that the
    // count of PRs is the one of the view "PRs".
    get slotsText() {
      var s = this.slots;
      if (!s) return '';
      return s.open + (s.open === 1 ? ' open PR' : ' open PRs') + (s.starting ? ' + ' + s.starting + ' starting' : '') + ' / ' + s.max;
    },

    // Line of the header on the crew: its state in words, why or who runs, the age of the last
    // work. The mark never stands alone.
    get crewLine() {
      var self = this;
      var c = self.crew;
      if (!c || !CREW[c.state]) return null;
      var text = '';
      if (c.reason === 'tick') text = 'the tick is late: enable csb-tick.timer or run csb tick';
      else if (c.reason === 'hours') text = 'outside the active hours';
      else if (c.reason === 'login') text = 'login outage: no session starts';
      else if (c.reason === 'slots') text = 'no free PR slot' + (self.slots ? ' (' + self.slotsText + ')' : '');
      else if (c.reason === 'wakes') {
        text = 'every pending event waits: ' + c.holds.map(function (h) { return self.holdWords(h).replace(/^held: /, ''); }).join(', ');
      } else if (c.reason === 'running') {
        var names = c.running.map(function (k) { return self.runnerName(k); });
        text = names.slice(0, CREW_NAMES).join(', ') + (names.length > CREW_NAMES ? ' and ' + (names.length - CREW_NAMES) + ' more' : '');
      }
      var at = self.passes.reduce(function (max, p) { return p.outcome === 'work' && p.at > max ? p.at : max; }, '');
      var last = at ? 'last work ' + self.ago(at) : 'no work in ' + FEED_DAYS + ' days';
      return { state: c.state, mark: CREW[c.state].mark, label: CREW[c.state].label, text: text, last: last,
        title: [CREW[c.state].label + (text ? ': ' + text : ''), last, 'Click: the activity feed'].join('\n') };
    },

    isEpic: isEpic,
    epicIcon: epicIcon,

    // Signals that pass the agent filter and the text filter.
    get signalMatches() {
      var q = this.query.trim().toLowerCase();
      var sel = this.selected;
      return this.signals.signals.filter(function (v) {
        if (sel && v.agent !== sel) return false;
        return !q || [v.title, v.fingerprint, v.family, v.agent, v.state].join(' ').toLowerCase().indexOf(q) >= 0;
      });
    },

    // Filter class of a signal or a family: its state, or `declined` for a declined one that is
    // not due again.
    signalClass: function (x) {
      return x.state === 'weak' && x.declined_at ? 'declined' : x.state;
    },

    // Groups of signals: one per family of the page view (its members below, those that pass the
    // agent and text filters), then one per single signal. `all`: every signal of the page.
    signalGroupsOf: function (list) {
      var groups = this.signals.families.map(function (f) {
        var members = list.filter(function (v) { return v.family === f.family; });
        return members.length ? { key: 'f:' + f.family, id: f.family, family: f, x: f, members: members } : null;
      }).filter(Boolean);
      var grouped = {};
      groups.forEach(function (g) { g.members.forEach(function (v) { grouped[v.id] = true; }); });
      list.filter(function (v) { return !grouped[v.id]; }).forEach(function (v) {
        groups.push({ key: 's:' + v.id, id: v.fingerprint, family: null, x: v, members: [v] });
      });
      groups.forEach(function (g) {
        g.strength = g.x.strength || 0;
        g.last_day = g.members.reduce(function (m, v) { return v.last_day > m ? v.last_day : m; }, '');
        g.first_day = g.members.reduce(function (m, v) { return !m || v.first_day < m ? v.first_day : m; }, '');
        g.seen = g.members.reduce(function (m, v) { return Math.max(m, v.seen); }, 0);
        g.window = g.members.length ? g.members[0].thresholds.window_days : 7;
      });
      return groups;
    },

    // Order of the groups and of the members of a family: the value of the chosen order, then the
    // strength, then the most recent day seen.
    signalSort: function (a, b) {
      var o = this.signalOrder;
      var d = 0;
      if (o === 'last') d = a.last_day < b.last_day ? 1 : a.last_day > b.last_day ? -1 : 0;
      else if (o === 'first') d = a.first_day < b.first_day ? -1 : a.first_day > b.first_day ? 1 : 0;
      else if (o === 'days') d = b.seen - a.seen;
      return d || ((b.strength || 0) - (a.strength || 0)) || (a.last_day < b.last_day ? 1 : a.last_day > b.last_day ? -1 : 0)
        || (a.key < b.key ? -1 : a.key > b.key ? 1 : 0);
    },

    // "Signals" tab: the groups that pass the filter by state, in the chosen order. A family
    // passes by its own state or by a member; when the family passes, all its members show.
    get signalGroups() {
      var self = this;
      var want = self.signalState;
      var keep = function (x) { return want === 'all' || self.signalClass(x) === want; };
      var sortOf = function (v) {
        return { key: v.fingerprint, strength: v.strength, last_day: v.last_day, first_day: v.first_day, seen: v.seen, v: v };
      };
      return self.signalGroupsOf(self.signalMatches).filter(function (g) {
        if (g.family && !keep(g.family)) g.members = g.members.filter(keep);
        return g.members.length && (g.family ? true : keep(g.x));
      }).map(function (g) {
        g.members = g.members.map(sortOf).sort(self.signalSort.bind(self)).map(function (m) { return m.v; });
        return g;
      }).sort(self.signalSort.bind(self));
    },

    get signalPages() {
      return Math.max(1, Math.ceil(this.signalGroups.length / SIGNAL_PAGE));
    },

    // Current page, within the pages that exist.
    get signalPageNow() {
      return Math.min(this.signalPage, this.signalPages - 1);
    },

    // Rows of the current page.
    get signalRows() {
      var from = this.signalPageNow * SIGNAL_PAGE;
      return this.signalGroups.slice(from, from + SIGNAL_PAGE);
    },

    setSignalState: function (v) { this.signalState = v; this.signalPage = 0; this.signalFocus = null; },
    setSignalOrder: function (v) { this.signalOrder = v; this.signalPage = 0; this.signalFocus = null; },
    signalPageBy: function (n) {
      this.signalPage = Math.max(0, Math.min(this.signalPageNow + n, this.signalPages - 1));
      this.signalFocus = null;
    },

    // "Strongest signals" zone: the strongest due signals and families that no open task answers:
    // what the arbiter may draw. Same rule as `csb signal due`: a due family is one row, and the
    // due members of a family that is not due are one row each. As many as `open_prs_max` (10
    // without it).
    get strongest() {
      var self = this;
      var sel = self.selected;
      var max = (self.slots && self.slots.max) || STRONGEST_DEFAULT;
      var list = self.signals.signals.filter(function (v) { return !sel || v.agent === sel; });
      var rows = [];
      self.signalGroupsOf(list).forEach(function (g) {
        if (!g.family || g.x.state === 'due') { rows.push(g); return; }
        g.members.forEach(function (v) {
          rows.push({ key: 's:' + v.id, id: v.fingerprint, family: null, x: v, members: [v], strength: v.strength || 0, last_day: v.last_day, inFamily: g.id });
        });
      });
      return rows.filter(function (g) {
        var x = g.x;
        return x.state === 'due' && !self.openTaskOf(x) && g.strength > 0;
      }).sort(function (a, b) {
        return (b.strength - a.strength) || (a.last_day < b.last_day ? 1 : a.last_day > b.last_day ? -1 : 0) || (a.key < b.key ? -1 : 1);
      }).slice(0, max).map(function (g) {
        var top = g.members.slice().sort(function (a, b) { return (b.strength || 0) - (a.strength || 0); })[0];
        return {
          key: g.key, id: g.id, family: !!g.family, inFamily: g.inFamily || '', strength: g.strength, agent: g.x.agent, state: g.x.state,
          cls: self.signalClass(g.x), x: g.x,
          title: g.family ? 'Family ' + g.family.family + ' · ' + top.title : g.x.title,
          seen: top.seen + '/' + top.thresholds.window_days,
          note: g.x.annotation ? firstLine(g.x.annotation.body) : '',
          noteFull: g.x.annotation ? g.x.annotation.body : '',
        };
      });
    },

    // Click on a row of the zone: the "Signals" tab, on the state, the page and the row of it. A
    // member shows in its family, which opens.
    focusSignal: function (s) {
      var self = this;
      self.query = '';
      self.signalState = s.cls;
      var key = s.inFamily ? 'f:' + s.inFamily : s.key;
      if (s.inFamily) {
        var open = Object.assign({}, self.familyOpen);
        open[s.inFamily] = true;
        self.familyOpen = open;
      }
      var i = self.signalGroups.map(function (g) { return g.key; }).indexOf(key);
      self.signalPage = i < 0 ? 0 : Math.floor(i / SIGNAL_PAGE);
      self.signalFocus = key;
      self.setView('agents');
      self.setTab('signals');
      setTimeout(function () {
        var attr = s.family ? 'family' : 'signal';
        var el = Array.prototype.find.call(document.querySelectorAll('#signals-panel [data-' + attr + ']'),
          function (e) { return e.dataset[attr] === s.id; });
        if (el) el.scrollIntoView({ block: 'center' });
      }, 0);
    },

    // Signals linked to a task: by `--task`, by the registry rule, by its fingerprint or by its
    // family key. The strongest first.
    taskSignals: function (t) {
      if (!t) return [];
      var fp = t.fingerprint || '';
      return this.signals.signals.filter(function (v) {
        return v.task_id === t.id || v.linked_task === t.id || (fp && (v.fingerprint === fp || v.family === fp));
      }).sort(function (a, b) { return (b.strength - a.strength) || (a.last_day < b.last_day ? 1 : -1); });
    },

    // Reasons of rejections (`reasons`: count by reason), from the most frequent to the rarest, on one line.
    reasonsLine: function (reasons) {
      var labels = {};
      CLOSED_REASONS.forEach(function (r) { labels[r[0]] = r[1]; });
      labels['no-reason'] = 'No reason';
      return Object.keys(reasons).sort(function (a, b) { return reasons[b] - reasons[a] || (a < b ? -1 : 1); })
        .map(function (k) { return (labels[k] || k) + ' ' + reasons[k]; }).join(' · ');
    },

    // Count of the "Signals" tab: every row that the page holds, with the filter "all" and no
    // agent or text filter, a family counting as one row.
    get signalCount() {
      return this.signalGroupsOf(this.signals.signals).length;
    },

    // Timeline of the last 14 UTC days, from the oldest to the newest.
    strip: function (v) {
      var today = Date.parse((this.signals.today || new Date().toISOString().slice(0, 10)) + 'T00:00:00Z');
      var counts = {};
      (v.days || []).forEach(function (d) { counts[d.day] = d.count; });
      var out = [];
      for (var i = SIGNAL_DAYS - 1; i >= 0; i--) {
        var day = new Date(today - i * DAY_MS).toISOString().slice(0, 10);
        out.push({ day: day, count: counts[day] || 0, title: day + ': ' + (counts[day] ? counts[day] + ' seen' : 'nothing') });
      }
      return out;
    },

    signalTitle: function (v) {
      var t = v.thresholds;
      return v.fingerprint + '\nSeen ' + v.seen + ' day(s) out of ' + t.window_days + ' (threshold ' + t.min_days + '), ' + v.seen14 +
        ' out of 14\nFrom ' + v.first_day + ' to ' + v.last_day + (v.muted_at ? '\nMuted since ' + this.date(v.muted_at) : '');
    },

    familyTitle: function (f) {
      return 'Family ' + f.family + '\n' + f.active + ' active fingerprints over ' + f.thresholds.window_days +
        ' days (threshold ' + f.thresholds.family_min + ')';
    },

    toggleFamily: function (f) {
      var o = Object.assign({}, this.familyOpen);
      o[f.family] = !o[f.family];
      this.familyOpen = o;
    },

    // Mute or unmute: a signal by its id, a family by its key in the body.
    muteSignal: function (v, on) {
      return this.post('api/signals/' + v.id + '/' + (on ? 'mute' : 'unmute'), {}, 'signalError');
    },

    muteFamily: function (f, on) {
      return this.post('api/signals/family/' + (on ? 'mute' : 'unmute'), { family: f.family }, 'signalError');
    },

    // A signal or a family whose linked task is open (or paused): no new task. A closed linked
    // task gets a follow-up.
    openTaskOf: function (x) {
      return !!x.linked_task && CLOSED.indexOf(x.task_state) < 0;
    },

    // Tooltip of ➕: the follow-up of a closed task, or the creation.
    taskTitle: function (x, create) {
      if (this.openTaskOf(x)) return 'A task is open on it: #' + x.linked_task;
      if (x.linked_task) return 'Create the follow-up of the closed task #' + x.linked_task + ' (ready: a second try)';
      return create;
    },

    // "Ignore" mutes with two clicks (`confirmTwice`); "Unignore" unmutes with one.
    ignoreKey: function (family, x) {
      return family ? 'mute:f:' + x.family : 'mute:s:' + x.id;
    },

    ignore: function (family, x) {
      var self = this;
      return self.confirmTwice(self.ignoreKey(family, x), function () {
        return family ? self.muteFamily(x, true) : self.muteSignal(x, true);
      });
    },

    ignoreTitle: function (family, x) {
      if (this.armed(this.ignoreKey(family, x))) return 'Click again within 3 seconds to ignore it';
      return 'Ignore: mute the ' + (family ? 'family' : 'signal') + '. It stays counted, is never due, '
        + 'and its sensor is told to exclude it at the source';
    },

    // "Create task": a ready task whose pawn starts at once. The page says whether it started.
    signalTask: function (v) {
      var self = this;
      return self.post('api/signals/' + v.id + '/task', {}, 'signalError').then(function (j) { self.sayPawn(j); });
    },

    familyTask: function (f) {
      var self = this;
      return self.post('api/signals/family/task', { family: f.family }, 'signalError').then(function (j) { self.sayPawn(j); });
    },

    // "Create an epic": a manual epic of the operator, with the first pass of its skipper.
    signalEpic: function (v) {
      var self = this;
      return self.post('api/signals/' + v.id + '/epic', {}, 'signalError').then(function (j) { self.sayEpic(j); });
    },

    familyEpic: function (f) {
      var self = this;
      return self.post('api/signals/family/epic', { family: f.family }, 'signalError').then(function (j) { self.sayEpic(j); });
    },

    sayEpic: function (j) {
      if (!j) return;
      this.say(j.skipper_error ? 'Epic ' + j.id + ' created, its skipper did not start: ' + j.skipper_error
        : 'Epic ' + j.id + ' created: its skipper starts');
    },

    // The answer of a go-ahead: the pawn started, or why the task waits without one.
    sayPawn: function (j) {
      if (!j || !j.pawn) return;
      this.say(j.pawn.started ? 'Pawn started' : 'Ready, no pawn: ' + j.pawn.reason);
    },

    // Annotation of a signal or a family: its earlier versions, the most recent first.
    annotationHistory: function (key) {
      var all = this.signals.annotations || {};
      return Object.prototype.hasOwnProperty.call(all, key) ? all[key] : [];
    },

    annotationMeta: function (a) {
      return a ? this.date(a.at) + ' · ' + this.agentMeta(a.author).name : '';
    },

    toggleAnnotation: function (key) {
      var o = Object.assign({}, this.annotationOpen);
      o[key] = !o[key];
      this.annotationOpen = o;
    },

    startAnnotation: function (key, current) {
      this.annotating = key;
      this.annotationText = current ? current.body : '';
      this.signalError = '';
    },

    // New version of author `board`; an empty text clears the annotation.
    saveAnnotation: function () {
      var self = this;
      return self.post('api/signals/annotate', { key: self.annotating, body: self.annotationText }, 'signalError')
        .then(function (j) { if (j) self.annotating = null; });
    },

    // "Memory" tab: the current entries that pass the agent filter and the text filter. The server
    // sorts them by agent, the stale ones first.
    get memoryRows() {
      var q = this.query.trim().toLowerCase();
      var sel = this.selected;
      return this.memory.filter(function (m) {
        if (sel && m.agent !== sel) return false;
        return !q || [m.agent, m.key, m.body].join(' ').toLowerCase().indexOf(q) >= 0;
      });
    },

    memoryKey: function (m) { return m.agent + '/' + m.key; },

    memoryMeta: function (m) {
      var exp = m.expires_at ? ' · expires ' + this.date(m.expires_at) : '';
      return this.date(m.at) + ' · ' + this.agentMeta(m.author).name + exp;
    },

    toggleMemory: function (m) {
      var o = Object.assign({}, this.memoryOpen);
      var k = this.memoryKey(m);
      o[k] = !o[k];
      this.memoryOpen = o;
    },

    startMemory: function (m) {
      this.memoryEdit = this.memoryKey(m);
      this.memoryText = m.body;
      this.memoryExpires = m.expires_at || '';
      this.memoryError = '';
    },

    // New version of author `board`, with the expiry of the field (empty: none).
    saveMemory: function (m) {
      var self = this;
      var body = { agent: m.agent, key: m.key, body: self.memoryText, expires: self.memoryExpires.trim() };
      return self.post('api/memory', body, 'memoryError').then(function (j) { if (j) self.memoryEdit = null; });
    },

    removeMemory: function (m) {
      return this.post('api/memory/remove', { agent: m.agent, key: m.key }, 'memoryError');
    },

    task: function (id) {
      return this.tasks.find(function (t) { return t.id === id; }) || null;
    },

    epicOf: function (t) { return t && t.parent_id ? this.task(t.parent_id) : null; },

    // True when the task of this id is paused, or is a subtask of a paused epic: the page hides
    // its open questions and to-dos until the resume. The database keeps them open.
    isHeld: function (id) {
      if (!id) return false;
      var t = this.task(id);
      if (!t) return false;
      if (t.state === PAUSED) return true;
      var e = this.epicOf(t);
      return !!e && e.state === PAUSED;
    },

    // Open questions shown by the page: none of a paused task (see `isHeld`).
    get questions() {
      var self = this;
      return self.allQuestions.filter(function (q) { return !self.isHeld(q.task_id); });
    },

    // Open to-dos shown by the page: none of a paused task (see `isHeld`).
    get todos() {
      var self = this;
      return self.allTodos.filter(function (t) { return !self.isHeld(t.task_id); });
    },

    children: function (e) {
      return this.tasks.filter(function (t) { return t.parent_id === e.id; }).sort(function (a, b) {
        return (STATES[a.state].order - STATES[b.state].order) || (a.updated_at < b.updated_at ? 1 : -1);
      });
    },

    // Kanban of an epic: one column per state of `KANBAN` (the newest first), then `rest`
    // (rejected and paused) for the collapsed area.
    kanban: function (e) {
      var kids = this.tasks.filter(function (t) { return t.parent_id === e.id; }).sort(function (a, b) {
        return a.updated_at < b.updated_at ? 1 : -1;
      });
      var states = KANBAN.map(function (c) { return c[0]; });
      return {
        columns: KANBAN.map(function (c) {
          return { state: c[0], label: c[1], cards: kids.filter(function (t) { return t.state === c[0]; }) };
        }),
        rest: kids.filter(function (t) { return states.indexOf(t.state) < 0; }),
      };
    },

    // "⛵ Managed epics" area: the open automatic epics, with the count of subtasks per state, of
    // open PRs and of the shown open questions and to-dos of the epic and its subtasks.
    get epicList() { return this.epicRows(false); },

    // "🛠️ Manual epics" area: the open manual epics, with the same row.
    get manualEpicList() { return this.epicRows(true); },

    // The two areas of the epics, in the order of the page (manual first); an empty area is hidden.
    get epicZones() {
      return [
        { key: 'manual', label: '🛠️ Manual epics', aria: 'Manual epics', rows: this.manualEpicList },
        { key: 'auto', label: '⛵ Managed epics', aria: 'Managed epics', rows: this.epicList },
      ];
    },

    // Rows of the open epics that are not paused, manual ones or automatic ones.
    epicRows: function (manual) {
      var self = this;
      return self.tasks.filter(function (t) {
        return isEpic(t) && CLOSED.indexOf(t.state) < 0 && t.state !== PAUSED && isManual(t) === manual;
      }).sort(function (a, b) {
        return a.updated_at < b.updated_at ? 1 : -1;
      }).map(function (e) {
        var kids = self.children(e);
        var counts = Object.keys(STATES).map(function (st) {
          var n = kids.filter(function (k) { return k.state === st; }).length;
          return n ? { state: st, n: n, label: STATES[st].label } : null;
        }).filter(Boolean);
        var prs = kids.filter(function (k) { return k.pr_url && CLOSED.indexOf(k.state) < 0; }).length;
        var ids = [e.id].concat(kids.map(function (k) { return k.id; }));
        return { task: e, counts: counts, prs: prs,
          questions: self.questions.filter(function (q) { return ids.indexOf(q.task_id) >= 0; }).length,
          todos: self.todos.filter(function (t) { return ids.indexOf(t.task_id) >= 0; }).length };
      });
    },

    newEpic: function () {
      this.epicError = '';
      this.epicForm = { title: '', source: '', notes: '' };
    },

    // Creates the epic in preparation, then the server launches the first pass of its skipper.
    createEpic: function () {
      var self = this;
      return self.post('api/epics', self.epicForm, 'epicError').then(function (j) {
        if (!j) return;
        self.epicForm = null;
        self.open(j.id);
        // After `open`, which clears it. Shown in the modal of the epic, whatever the view.
        if (j.skipper_error) self.actionError = 'Epic created, skipper not launched: ' + j.skipper_error;
      });
    },

    newTask: function () {
      this.taskError = '';
      this.taskDuplicate = null;
      this.taskForm = { title: '', pr_url: '', source: '', repo: '', notes: '' };
    },

    // True while the five fields of the "New task" form are empty after trimming.
    get taskFormEmpty() {
      var f = this.taskForm;
      return !f || !TASK_FORM_FIELDS.some(function (k) { return f[k].trim(); });
    },

    // Creates the task of the operator. The server launches no agent. A 409 names the task that
    // already carries the PR or the source: the form stays and offers to open it.
    createTask: function () {
      var self = this;
      self.taskDuplicate = null;
      return self.post('api/tasks', self.taskForm, 'taskError', function (status, j) {
        if (status === 409 && typeof j.id === 'number') self.taskDuplicate = j.id;
      }).then(function (j) {
        if (!j) return;
        self.taskForm = null;
        self.open(j.id);
      });
    },

    openDuplicate: function () {
      var id = this.taskDuplicate;
      this.taskForm = null;
      this.taskDuplicate = null;
      this.open(id);
    },

    launchSkipper: function (e) {
      return this.post('api/epics/' + e.id + '/launch', {}, 'actionError');
    },

    // Epic whose closing reason is asked (`closingEpic`), or null.
    get closingTask() {
      var c = this.closingEpic;
      return c ? this.task(c.id) : null;
    },

    // "🏁 Close the epic": sends the typed reason; an empty reason sends nothing.
    sendClose: function () {
      var self = this;
      var c = self.closingEpic;
      if (!c) return null;
      var reason = String(c.reason || '').trim();
      if (!reason) {
        c.error = 'A reason is needed: the skipper reads it before it closes the epic.';
        return null;
      }
      return self.post('api/epics/' + c.id + '/close', { reason: reason }, 'actionError').then(function (j) {
        if (j) self.closingEpic = null;
        return j;
      });
    },

    // "↩ Keep open": the epic leaves the closing phase. No session starts.
    keepEpic: function (e) {
      return this.post('api/epics/' + e.id + '/keep', {}, 'actionError');
    },

    // Sets the skipper mode of an epic (`SKIPPER_MODES`). No session starts.
    setSkipperMode: function (e, mode) {
      return this.post('api/epics/' + e.id + '/skipper-mode', { skipper_mode: mode }, 'actionError');
    },

    get current() {
      var id = this.openId;
      return this.tasks.find(function (t) { return t.id === id; }) || null;
    },

    agent: function (t) {
      var e = isEpic(t) ? t : this.epicOf(t);
      if (e) return { icon: epicIcon(e), name: 'Epic: ' + e.title };
      return AGENTS[t.agent] || { icon: '❔', name: t.agent };
    },

    cxIcon: function (t) {
      if (t.complexity === 'easy') return '🟢';
      return t.complexity_icon || (t.complexity === 'forbidden' ? '⛔' : '❔');
    },

    cxTitle: function (t) {
      return t.complexity + (t.complexity_reason ? ' — ' + t.complexity_reason : '');
    },

    // Lock not expired that covers the task (`task_ids`): a lock on its id, or on its PR whatever
    // the spelling of its `pr_url`.
    lockOf: function (t) {
      var now = this.now;
      return this.locks.find(function (l) {
        return (l.task_ids || []).indexOf(t.id) >= 0 && Date.parse(l.expires_at) > now;
      }) || null;
    },

    lockLabel: function (l) {
      return '🔒 ' + this.agentMeta(l.author).name + ' · ' + new Date(l.at).toLocaleTimeString('en-GB', { hour: '2-digit', minute: '2-digit' });
    },

    lockTitle: function (l) {
      return 'Lock ' + l.key + ' taken by ' + this.who(l.author) + ' on ' + this.date(l.at) + ', expires on ' + this.date(l.expires_at) +
        (l.note ? '\n' + l.note : '');
    },

    // Repo of a task outside the default repo: label, tooltip and status. null for the
    // default repo. A guest repo (`guest`) is off limits: only the requested change.
    repoOf: function (t) {
      if (!t || !t.repo) return null;
      var d = this.repos.find(function (x) { return x.key === t.repo; });
      if (!d) return { label: '❔ ' + t.repo, title: 'Repo unknown to the registry: ' + t.repo, guest: false, key: t.repo };
      if (d.default) return null;
      var guest = d.status === 'guest';
      return {
        key: d.key,
        guest: guest,
        label: guest ? '🧳 guest · ' + d.github : '📦 ' + d.github,
        title: guest
          ? 'Guest repo ' + d.github + ' (base ' + d.base + '): off limits. The pawn makes the requested change, and nothing else.'
          : 'Repo ' + d.github + ' (base ' + d.base + ')',
      };
    },

    // Last review of the PR of the task: the review of its task, else of its PR URL.
    reviewOf: function (t) {
      if (!t || !t.pr_url) return null;
      var url = t.pr_url.trim().toLowerCase().replace(/[#?].*$/, '').replace(/\/+$/, '');
      return this.reviews.find(function (r) { return r.task_id === t.id; }) ||
        this.reviews.find(function (r) { return r.pr.toLowerCase() === url; }) || null;
    },

    // True when the watch reads another head sha than the reviewed one.
    reviewStale: function (r) {
      return !!(r && r.head_sha && r.head_sha !== r.sha);
    },

    reviewMark: function (r) {
      return (VERDICT_MARK[r.state] || VERDICT_MARK.failed).icon;
    },

    // Tooltip of a review: its verdict, its short sha, "stale" and its reason, as text.
    reviewTitle: function (r) {
      var mark = VERDICT_MARK[r.state] || VERDICT_MARK.failed;
      var stale = this.reviewStale(r) ? ' · stale: the head sha is now ' + r.head_sha.slice(0, 7) : '';
      return 'Review ' + mark.label + ' · sha ' + r.sha.slice(0, 7) + stale + (r.reason ? ' — ' + r.reason : '');
    },

    prNumber: function (t) {
      var m = (t.pr_url || '').match(/\/pull\/(\d+)/);
      return m ? '#' + m[1] : 'PR';
    },

    ago: function (iso) {
      if (!iso) return '';
      var s = Math.max(0, (this.now - Date.parse(iso)) / 1000);
      if (s < 90) return 'just now';
      if (s < 3600) return Math.round(s / 60) + ' min ago';
      if (s < 86400 * 2) return Math.round(s / 3600) + ' h ago';
      return Math.round(s / 86400) + ' d ago';
    },

    date: function (iso) {
      if (!iso) return '';
      return new Date(iso).toLocaleString('en-GB', { dateStyle: 'short', timeStyle: 'short' });
    },

    // Mark of the last decline of a signal or a family: the number from the second decline on.
    declinedLabel: function (x) {
      var n = x.declines || 0;
      return 'declined ' + (n >= 2 ? n + '× ' : '') + this.date(x.declined_at);
    },

    // "claude --resume" commands of the local sessions launched from the board. A session that got
    // no session id has no such source.
    commands: function (t) {
      var claude = this.info && this.info.claude ? quoteArg(this.info.claude) : 'claude';
      return (this.events[t.id] || []).filter(function (e) {
        var ref = e.source_ref || '';
        return ref.startsWith('claude-session:') && UUID.test(ref.slice('claude-session:'.length));
      }).map(function (e) {
        return { label: 'Session', cmd: claude + ' --resume ' + e.source_ref.slice(15) };
      });
    },

    cloudLinks: function (t) {
      return (this.events[t.id] || []).map(function (e) { return e.source_ref; }).filter(function (u) {
        return /^https:\/\/claude\.ai\/code\/[A-Za-z0-9_-]+$/.test(u || '');
      });
    },

    when: function (iso) {
      return new Date(iso).toLocaleString('en-GB', { weekday: 'short', hour: '2-digit', minute: '2-digit' });
    },

    scheduled: function (key) {
      var routine = AGENTS[key].routine;
      var list = this.info ? this.info.routines : [];
      return routine ? list.find(function (s) { return s.id === routine; }) || null : null;
    },

    // Name and icon of an agent, whatever the identifier read: resident id (`captain`), id of its
    // routine or skipper of an epic (`skipper-12`).
    // An unknown identifier stays as is.
    agentMeta: function (agent) {
      var m = SKIPPER_AGENT.exec(agent || '');
      if (m) {
        var e = this.task(+m[1]);
        return { key: 'skipper', icon: AGENTS.skipper.icon + epicIcon(e), name: e ? AGENTS.skipper.name + ' · ' + e.title : agent,
          short: e ? AGENTS.skipper.name + ' ' + epicIcon(e) : agent, title: e ? e.title : agent };
      }
      var role = Object.prototype.hasOwnProperty.call(this.ROLES, agent) ? this.ROLES[agent] : null;
      if (role) return { key: null, icon: role.icon, name: role.name };
      var key = Object.prototype.hasOwnProperty.call(AGENTS, agent) ? agent
        : Object.keys(AGENTS).find(function (k) { return AGENTS[k].routine === agent; });
      if (key) return { key: key, icon: AGENTS[key].icon, name: AGENTS[key].name };
      return { key: null, icon: PEOPLE.indexOf(agent) >= 0 ? '' : '🤖', name: agent };
    },

    // Last collect of a source (`collects` of `/api/board`), on one line.
    collectLine: function (c) {
      return c.seen + ' seen · ' + c.new + ' new · ' + c.due + ' due' +
        (c.rejected ? ' · ' + c.rejected + ' refused' : '') +
        (c.agent ? ' · wake: ' + this.agentMeta(c.agent).name : '') +
        (c.error ? ' · ' + c.error : '');
    },

    // Icon and name of an author, on one line.
    who: function (agent) {
      var m = this.agentMeta(agent);
      return (m.icon ? m.icon + ' ' : '') + m.name;
    },

    // Agent as the feed and the "Results" tab name it: icon, short name on one line, tooltip. A
    // skipper is "skipper" and the emoji of its epic; the title of the epic goes to the tooltip.
    feedAgent: function (agent) {
      var m = this.agentMeta(agent);
      if (m.key === 'skipper' && m.short) return { icon: AGENTS.skipper.icon, name: m.short, title: m.title };
      return { icon: m.icon, name: m.name, title: m.name };
    },

    // True when `agent` (a resident id, a routine, `skipper-<id>`, a role) passes the agent filter.
    agentMatch: function (agent) {
      var sel = this.selected;
      if (!sel) return true;
      if (sel === 'skipper') return SKIPPER_AGENT.test(agent) || agent === 'skipper' || agent === AGENTS.admiral.routine;
      return this.agentMeta(agent).key === sel;
    },

    // Name of an agent in `activity`: the id of a resident for its id and its routine, the name as
    // is otherwise (`skipper-12`, `admiral`, `collector`). Same rule as `activity::key`.
    activityKey: function (agent) {
      if (SKIPPER_AGENT.test(agent || '')) return agent;
      return this.agentMeta(agent).key || agent;
    },

    // Bars of a daily series: one per day, the height as a share of the tallest day, the last one
    // (today) marked.
    bars: function (counts, days) {
      var max = Math.max.apply(null, counts.concat([1]));
      return counts.map(function (n, i) {
        return { key: i, n: n, pct: Math.round(100 * n / max), today: i === counts.length - 1,
          title: (days[i] || '') + ': ' + n };
      });
    },

    // The metric cards of the feed, for the chosen agent or for all. The two cards of the merged PRs
    // ignore the agent: a PR may have no task.
    get feedCards() {
      var self = this;
      var a = self.activity;
      if (!a) return [];
      var days = a.days;
      var last = days.length - 1;
      function series(name) {
        var out = days.map(function () { return 0; });
        a.tasks.forEach(function (t) {
          if (self.agentMatch(t.agent)) t[name].forEach(function (n, i) { out[i] += n; });
        });
        return out;
      }
      var created = series('created');
      var open = { total: 0, proposed: 0, 'in-review': 0 };
      a.open.forEach(function (o) {
        if (!self.agentMatch(o.agent)) return;
        open.total += o.count;
        if (o.state in open) open[o.state] += o.count;
      });
      var seen = 0;
      var fresh = 0;
      a.signals.forEach(function (x) {
        if (!self.agentMatch(x.agent)) return;
        seen += x.seen;
        fresh += x.new;
      });
      var m = self.mergedPrs;
      var tip = 'PRs merged on the forge, with or without a task, on the day of their merge in local time. The agent filter does not apply.';
      return [
        { key: 'created', label: 'Created today', value: created[last], bars: self.bars(created, days),
          title: 'Tasks created today (an epic does not count, its subtasks do)' },
        { key: 'open', label: 'Open tasks', value: open.total, bars: [],
          sub: open.proposed + ' proposed · ' + open['in-review'] + ' in review',
          title: 'Tasks proposed, ready, in progress or in review' },
        { key: 'signals', label: 'Signals today', value: seen, bars: [], sub: fresh + ' new',
          title: 'Signals seen today, and the ones first seen today' },
      ].concat(m ? [
        { key: 'merged-daily', label: 'Merged daily', value: m.today, bars: [],
          sub: 'today - ' + m.yesterday + ' yesterday', title: tip },
        { key: 'merged-weekly', label: 'Merged weekly', value: m.week, bars: [],
          sub: 'this week - ' + m.last_week + ' last week', title: tip + ' A week runs from Monday to Sunday.' },
      ] : []);
    },

    // Activity feed: the passes of the routines (desktop app) and the ones published by
    // `csb pass`, merged by session, from the newest to the oldest, over the last FEED_DAYS days.
    // A run of the desktop app without a published pass counts as `work`.
    get feed() {
      var self = this;
      var bySession = {};
      var list = [];
      (self.info ? self.info.routines : []).forEach(function (s) {
        s.runs.forEach(function (r) {
          var e = { agent: s.id, at: r.at, session: r.id, summary: r.summary || r.detail || '',
            detail: r.summary ? r.detail : null, outcome: 'work', running: !r.status, app: true };
          bySession[r.id] = e;
          list.push(e);
        });
      });
      self.passes.forEach(function (p) {
        var e = p.session && bySession[p.session];
        if (e) {
          e.summary = p.summary || e.summary;
          e.outcome = p.outcome || e.outcome;
          e.app = false;
          return;
        }
        list.push({ id: p.id, agent: p.agent, at: p.at, session: p.session, summary: p.summary, detail: null,
          outcome: p.outcome, running: false, app: false });
      });
      var since = self.now - FEED_DAYS * DAY_MS;
      var claude = self.info && self.info.claude ? quoteArg(self.info.claude) : 'claude';
      return list.filter(function (e) { return Date.parse(e.at) >= since && self.agentMatch(e.agent); })
        .sort(function (a, b) { return (Date.parse(b.at) - Date.parse(a.at)) || ((b.id || 0) - (a.id || 0)); })
        .map(function (e) {
          var s = e.session || '';
          return Object.assign(e, {
            key: s || e.agent + e.at + (e.id || ''),
            link: /^local_[A-Za-z0-9-]{1,64}$/.test(s) ? 'claude://code/continue?session=' + s : null,
            cmd: UUID.test(s) ? claude + ' --resume ' + s : null,
          });
        });
    },

    // Passes of an agent per day over the last FEED_DAYS days, today last: the counts of
    // `activity`, plus the runs of the desktop app that published no pass.
    passCounts: function (agent, entries) {
      var a = this.activity;
      var counts = [];
      var days = [];
      for (var i = 0; i < FEED_DAYS; i++) { counts.push(0); days.push(''); }
      if (!a) return { counts: counts, days: days };
      days = a.days.slice(-FEED_DAYS);
      var key = this.activityKey(agent);
      a.passes.forEach(function (p) {
        if (p.agent !== key) return;
        OUTCOME_NAMES.forEach(function (o) {
          p[o].slice(-FEED_DAYS).forEach(function (n, d) { counts[d] += n; });
        });
      });
      entries.forEach(function (e) {
        var d = e.app ? days.indexOf(new Date(e.at).toISOString().slice(0, 10)) : -1;
        if (d >= 0) counts[d] += 1;
      });
      return { counts: counts, days: days };
    },

    // One row per agent of the feed, the most recent pass first: the date of its last pass, the
    // summary of its last `work` pass, the `quiet` passes since, its passes of today and per day.
    get feedRows() {
      var self = this;
      var by = {};
      var order = [];
      self.feed.forEach(function (e) {
        var k = self.activityKey(e.agent);
        if (!by[k]) { by[k] = []; order.push(k); }
        by[k].push(e);
      });
      // The skipper of a closed epic has no row: its passes stay in the list under the events.
      return order.filter(function (k) {
        var m = SKIPPER_AGENT.exec(by[k][0].agent || '');
        if (!m) return true;
        var epic = self.tasks.find(function (t) { return t.id === Number(m[1]); });
        return !epic || CLOSED.indexOf(epic.state) < 0;
      }).map(function (k) {
        var entries = by[k];
        var last = entries[0];
        // A resident that publishes under its id and under its routine has one row.
        var agent = last.agent;
        var w = entries.findIndex(function (e) { return e.outcome === 'work'; });
        var work = w >= 0 ? entries[w] : null;
        var quiet = entries.slice(0, w >= 0 ? w : entries.length).filter(function (e) { return e.outcome === 'quiet'; }).length;
        var meta = self.feedAgent(agent);
        var c = self.passCounts(agent, entries);
        var since = [];
        if (work && work !== last) since.push(self.when(work.at));
        if (quiet) since.push(quiet + ' quiet' + (work ? ' since' : ''));
        return {
          agent: agent, key: k, icon: meta.icon, name: meta.name, title: meta.title, at: last.at,
          failed: last.outcome === 'failed', silent: last.outcome === 'silent', running: last.running,
          last: last, work: work, summary: work ? (work.summary || '—') : 'no work pass in ' + FEED_DAYS + ' days',
          since: since.length ? '· ' + since.join(' · ') : '',
          today: c.counts[c.counts.length - 1], bars: self.bars(c.counts, c.days),
          link: work ? work.link : null, cmd: work ? work.cmd : null,
        };
      });
    },

    // Collects of the feed: the sources whose last collect failed.
    get failedCollects() {
      return this.collects.filter(function (c) { return c.error || (c.exit_code !== null && c.exit_code !== 0); });
    },

    // "Activity & events" tab: the passes of the last FEED_DAYS days, newest first. The quiet ones stay
    // hidden until the operator asks for them.
    get passList() {
      var self = this;
      return self.feed.filter(function (e) { return self.quietShown || e.outcome !== 'quiet'; }).map(function (e) {
        var meta = self.feedAgent(e.agent);
        return { key: e.key, agent: e.agent, icon: meta.icon, name: meta.name, title: meta.title, at: e.at,
          outcome: e.outcome || 'running', label: e.outcome ? OUTCOMES[e.outcome] || e.outcome : 'in progress',
          summary: e.summary };
      });
    },

    get quietCount() {
      return this.feed.filter(function (e) { return e.outcome === 'quiet'; }).length;
    },

    // Comparison chosen in the "Results" tab: index of the previous week in a count, and its words.
    get compared() {
      var c = COMPARISONS[this.comparison === 'full' ? 1 : 0];
      return { at: c[2], words: c[3] };
    },

    setComparison: function (key) {
      this.comparison = key;
      keep(COMPARE_KEY, key);
    },

    // Sum of the measures of several agents of `week`.
    weekSum: function (agents) {
      var out = { has_tasks: false, delays: [[], [], []], reasons: {}, gone: 0, back: 0, new_signals: 0, backlog: 0 };
      ['merged', 'unasked', 'reviewed', 'review_ok', 'confirmed', 'persistent', 'no_proof', 'rejected', 'stalled',
        'questions', 'todos', 'passes', 'failed', 'signals'].forEach(function (k) {
        out[k] = [0, 1, 2].map(function (i) { return agents.reduce(function (n, a) { return n + a[k][i]; }, 0); });
      });
      agents.forEach(function (a) {
        out.has_tasks = out.has_tasks || a.has_tasks;
        ['gone', 'back', 'new_signals', 'backlog'].forEach(function (k) { out[k] += a[k]; });
        a.delays.forEach(function (list, i) { out.delays[i] = out.delays[i].concat(list); });
        Object.keys(a.reasons).forEach(function (k) { out.reasons[k] = (out.reasons[k] || 0) + a.reasons[k]; });
      });
      return out;
    },

    // "Results" tab: the cards of the week, for the chosen agent or for all. A card without a case
    // shows "—", never 0%.
    get weekCards() {
      var self = this;
      var c = self.compared;
      var w = self.weekSum(self.week.agents.filter(function (a) { return self.agentMatch(a.agent); }));
      function card(key, label, title, value, more) {
        return Object.assign({ key: key, label: label, title: title, value: value(0), prev: value(c.at) + c.words, sub: '', proof: '' }, more);
      }
      function count(k) { return function (i) { return String(w[k][i]); }; }
      function share(key, label, title, part, total, more) {
        return card(key, label, title, function (i) { return total[i] ? Math.round(100 * part[i] / total[i]) + '%' : '—'; },
          Object.assign({ sub: total[0] ? part[0] + ' of ' + total[0] : '' }, more));
      }
      var proof = self.week.proof;
      var judged = w.confirmed.map(function (n, i) { return n + w.persistent[i]; });
      var reasons = self.reasonsLine(w.reasons);
      return [
        card('merged', 'Merged', 'Tasks merged this week (an epic does not count, its subtasks do)', count('merged')),
        card('delay', 'PR to merge', 'Median time from the moment the board saw the PR to its merge',
          function (i) { return duration(median(w.delays[i])); }),
        share('unasked', 'No question asked', 'Merged tasks without a question to you, neither on the task nor on its PR', w.unasked, w.merged),
        share('review', 'First review OK', 'PRs whose first review by the board passed', w.review_ok, w.reviewed),
        share('gone', 'Problem gone', 'Checked after the merge: ' + proof.grace_days + ' day(s) of grace, then ' + proof.calm_days +
          ' day(s) without the signal. Without proof: no signal is linked to the task.', w.confirmed, judged,
        { proof: w.no_proof[0] ? w.no_proof[0] + ' without proof' : '' }),
        card('rejected', 'Rejected', 'Tasks moved to ignored this week' + (reasons ? ': ' + reasons : ''), count('rejected'), { small: true }),
        card('stalled', 'Stalled', 'Ready, in-progress or in-review tasks with no event for 3 days', count('stalled'), { small: true }),
      ];
    },

    // "Results" tab: one row per agent with something to show in either week, the most merged tasks
    // first. The skippers share one row, which unfolds.
    get weekRows() {
      var self = this;
      var at = self.compared.at;
      var shown = self.week.agents.filter(function (a) {
        return self.agentMatch(a.agent) && ['merged', 'signals', 'questions', 'todos', 'passes'].some(function (k) { return a[k][0] || a[k][2]; });
      });
      function cell(n) { return n[0] + ' (' + n[at] + ')'; }
      function row(agent, meta, a, more) {
        var asks = a.questions.map(function (n, i) { return n + a.todos[i]; });
        return Object.assign({
          agent: agent, icon: meta.icon, name: meta.name, title: meta.title, group: false, member: false, order: [a.merged[0], a.signals[0]],
          merged: a.has_tasks ? cell(a.merged) : '—', gone: a.has_tasks ? a.gone + ' / ' + a.back : '—', signals: cell(a.signals),
          signalsSub: [a.new_signals ? a.new_signals + ' new' : '', a.backlog ? a.backlog + ' backlog' : ''].filter(Boolean).join(' · '),
          requests: cell(asks), requestsTitle: a.questions[0] + ' question(s), ' + a.todos[0] + ' to-do(s) this week',
          failed: a.failed[0] + ' / ' + a.passes[0], bad: a.failed[0] > 0,
        }, more);
      }
      function sorted(rows) {
        return rows.sort(function (x, y) { return (y.order[0] - x.order[0]) || (y.order[1] - x.order[1]) || (x.agent < y.agent ? -1 : 1); });
      }
      function isSkipper(a) { return SKIPPER_AGENT.test(a.agent) || a.agent === 'skipper'; }
      var skippers = shown.filter(isSkipper);
      var rows = shown.filter(function (a) { return !isSkipper(a); }).map(function (a) { return row(a.agent, self.feedAgent(a.agent), a); });
      if (skippers.length) {
        rows.push(row(SKIPPERS, { icon: AGENTS.skipper.icon, name: 'skippers (' + skippers.length + ')', title: 'One row per epic' },
          self.weekSum(skippers), { group: true }));
      }
      var members = self.skippersOpen
        ? sorted(skippers.map(function (a) { return row(a.agent, self.feedAgent(a.agent), a, { member: true }); })) : [];
      return sorted(rows).reduce(function (out, r) { return out.concat([r], r.group ? members : []); }, []);
    },

    // The automatic epics show without an agent filter, or with the one of the skippers.
    get epicsShown() { return !this.selected || this.selected === 'skipper'; },

    // "Results" tab: the numbers of the finished automatic epics.
    get epicSums() {
      var c = this.epicStats.closed;
      function sum(key, label, unit, title) {
        var x = c[key];
        return { key: key, label: label, title: title, value: x ? decimal(x.value) + unit : '—',
          sub: x ? decimal(x.min) + ' to ' + decimal(x.max) : '' };
      }
      return [
        sum('days', 'Time', ' d', 'Median time from the creation to the closing, then the shortest and the longest'),
        sum('passes', 'Passes per merged subtask', '', 'Over all the finished epics, then the lowest and the highest epic'),
        sum('questions', 'Questions per merged subtask', '', 'Over all the finished epics, then the lowest and the highest epic'),
        { key: 'rejected', label: 'Rejected', title: 'Automatic epics closed without being finished, left out of the other numbers', value: String(c.rejected || 0), sub: '' },
      ];
    },

    // "Results" tab: the open automatic epics, the one without a merge for the longest time first.
    get epicStatRows() {
      var self = this;
      return self.epicStats.open.map(function (e) {
        var task = self.task(e.id);
        return { id: e.id, icon: epicIcon(task), title: task ? task.title : 'epic ' + e.id, last: e.last_merge, merged: e.merged,
          progress: e.merged + ' / ' + e.total, next: self.epicNext(e, task), you: e.next === 'you',
          late: e.next !== 'scheduled' && self.now - Date.parse(e.last_merge) > EPIC_LATE_MS,
          cost: e.merged ? decimal(e.passes / e.merged) : '—', passes: e.passes, questions: e.questions };
      }).sort(function (a, b) { return Date.parse(a.last) - Date.parse(b.last) || a.id - b.id; });
    },

    // Who acts next on an open epic, in words.
    epicNext: function (e, task) {
      function some(n, one) { return n ? n + ' ' + one + (n > 1 ? 's' : '') : ''; }
      if (e.next === 'you') {
        return ['You', task && task.state === 'proposed' ? 'plan to approve' : '', some(e.prs, 'PR'), some(e.asked, 'question'),
          some(e.todos, 'to-do')].filter(Boolean).join(' · ');
      }
      if (e.next === 'scheduled') return 'Skipper · ' + this.date(e.at);
      if (e.next === 'nobody') return 'Nobody' + (e.merged === e.total ? ' · no open subtask' : '');
      return e.next === 'crew' ? 'Crew' : 'Skipper';
    },

    // Shown open to-dos of a task: none while it is paused; with `all`, those of a paused task
    // too (its own dialog).
    taskTodos: function (t, all) {
      return (all ? this.allTodos : this.todos).filter(function (x) { return x.task_id === t.id; });
    },

    todoIcon: function (t) { return (TODO_KINDS[t.kind] || { icon: '☑️' }).icon; },

    // Open to-do by id, or null (done or dropped meanwhile). A to-do of a paused task too: its
    // question in the dialog of the task still opens it.
    todo: function (id) {
      return this.allTodos.find(function (t) { return t.id === id; }) || null;
    },

    get currentTodo() { return this.todoId === null ? null : this.todo(this.todoId); },

    todoTitle: function (t) {
      var k = TODO_KINDS[t.kind];
      return (k ? k.label : t.kind) + ' · by ' + this.who(t.author) + ' on ' + this.date(t.created_at) +
        (t.target ? '\nTo: ' + t.target : '') + (t.wants_result ? '\nExpects a result' : '');
    },

    // Task of a to-do, as the page names it: the emoji of an epic, then the title.
    todoTaskLabel: function (t) {
      var task = this.task(t.task_id);
      if (!task) return 'task ' + t.task_id;
      return (isEpic(task) ? epicIcon(task) + ' ' : '') + task.title;
    },

    openTodo: function (id) {
      this.todoId = id;
      this.todoResult = '';
      this.todoNote = '';
      this.todoError = '';
      this.todoCopied = '';
      this.todoCopyError = '';
    },

    closeTodo: function () { this.todoId = null; },

    // Opens the task of a to-do: its dialog replaces the dialog of the to-do.
    openTodoTask: function (t) {
      this.closeTodo();
      this.open(t.task_id);
    },

    // Body of a `do` to-do cut into its text parts (rendered by `fmt()`) and its code blocks (raw
    // text, each with its Copy button). Same cut as `fmt()`.
    todoParts: function (body) {
      var src = String(body == null ? '' : body).replace(/\r\n?/g, '\n');
      return src.split(/^```[^\n]*\n?/m).map(function (part, i) {
        return { code: i % 2 === 1, text: i % 2 === 1 ? part.replace(/\n$/, '') : part, key: i };
      }).filter(function (p) { return p.code || p.text.trim(); });
    },

    // Copies the stored text as is. A refused clipboard selects the text of `target` for a manual copy.
    copyText: function (text, key, target) {
      var self = this;
      self.todoCopied = '';
      self.todoCopyError = '';
      function failed() {
        self.todoCopyError = 'Copy failed: select the text';
        if (!target) return;
        var range = document.createRange();
        range.selectNodeContents(target);
        var sel = window.getSelection();
        sel.removeAllRanges();
        sel.addRange(range);
      }
      if (!navigator.clipboard || !navigator.clipboard.writeText) return failed();
      return navigator.clipboard.writeText(text).then(function () { self.todoCopied = key; }, failed);
    },

    // ✓ Done, with the result of the dialog when the to-do expects one.
    todoDone: function (t) {
      var self = this;
      var body = t.wants_result ? { result: self.todoResult } : {};
      return self.post('api/todos/' + t.id + '/done', body, 'todoError').then(function (j) {
        if (j && self.todoId === t.id) self.closeTodo();
      });
    },

    // A button of two clicks: the first arms `key` for 3 s ("Confirm?"), the second runs `run`.
    confirmTwice: function (key, run) {
      var self = this;
      clearTimeout(self.confirmTimer);
      if (self.confirmKey === key) {
        self.confirmKey = null;
        return run();
      }
      self.confirmKey = key;
      self.confirmTimer = setTimeout(function () { self.confirmKey = null; }, CONFIRM_MS);
    },

    armed: function (key) {
      return this.confirmKey === key;
    },

    // ✓ Done on the home list: the first click arms the button for 3 s ("Confirm?"), the second marks it done.
    todoDoneConfirm: function (t) {
      var self = this;
      return self.confirmTwice('todo:' + t.id, function () { return self.todoDone(t); });
    },

    todoDrop: function (t) {
      var self = this;
      return self.post('api/todos/' + t.id + '/drop', { note: self.todoNote }, 'todoError').then(function (j) {
        if (j && self.todoId === t.id) self.closeTodo();
      });
    },

    // Shown open questions of a task; with `all`, those of a paused task too (its own dialog).
    taskQuestions: function (t, all) {
      return (all ? this.allQuestions : this.questions).filter(function (q) { return q.task_id === t.id; });
    },

    questionTitle: function (q) {
      var t = q.task_id ? this.tasks.find(function (x) { return x.id === q.task_id; }) : null;
      return 'Asked by ' + this.who(q.author) + ' on ' + this.date(q.asked_at) +
        (t ? '\nTask ' + t.id + ': ' + t.title : '') + (q.ref ? '\n' + q.ref : '') + (q.signal ? '\nSignal ' + q.signal : '');
    },

    // The signal or the family of a question, as `focusSignal` takes it; null when the page does not
    // list it (not seen in the last days).
    questionSignal: function (q) {
      var self = this;
      if (!q.signal) return null;
      var found = null;
      self.signalGroupsOf(self.signals.signals).forEach(function (g) {
        if (g.id === q.signal) found = { key: g.key, id: g.id, family: !!g.family, inFamily: '', agent: g.x.agent, cls: self.signalClass(g.x) };
        else if (g.family) g.members.forEach(function (v) {
          if (v.fingerprint === q.signal) found = { key: 's:' + v.id, id: v.fingerprint, family: false, inFamily: g.id, agent: v.agent, cls: self.signalClass(v) };
        });
      });
      return found;
    },

    // Opens the signal of a question in the "Signals" tab, out of an agent filter that hides it.
    openQuestionSignal: function (q) {
      var s = this.questionSignal(q);
      if (!s) return;
      this.closeQuestion();
      if (this.selected && this.selected !== s.agent) this.selected = '';
      // After the watch of the filter, which goes back to the first page.
      var self = this;
      this.$nextTick(function () { self.focusSignal(s); });
    },

    // The question of the open dialog; null once it is answered or withdrawn.
    get currentQuestion() {
      var id = this.questionId;
      if (id === null) return null;
      return this.allQuestions.find(function (q) { return q.id === id; }) || null;
    },

    // Dialog of a question with a detail: its line, its detail, its options and the free answer.
    openQuestion: function (q) {
      this.questionId = q.id;
      this.freeKey = null;
      this.freeText = '';
      this.questionError = '';
    },

    closeQuestion: function () {
      this.questionId = null;
      this.freeText = '';
    },

    // Opens the task of a question: its dialog replaces the dialog of the question.
    openQuestionTask: function (q) {
      this.closeQuestion();
      this.open(q.task_id);
    },

    // Free answer pop-over; `where` tells the column from the dialog.
    toggleFree: function (q, where) {
      var key = where + q.id;
      this.freeKey = this.freeKey === key ? null : key;
      this.freeText = '';
      this.questionError = '';
    },

    answer: function (q, body) {
      var self = this;
      return self.post('api/questions/' + q.id + '/answer', body, 'questionError').then(function (j) {
        if (!j) return;
        self.freeKey = null;
        self.freeText = '';
        if (self.questionId === q.id) self.closeQuestion();
      });
    },

    withdraw: function (q) {
      return this.post('api/questions/' + q.id + '/withdraw', {}, 'questionError');
    },

    // "Launch" buttons of the feed: the captain (if its routine is enabled), then the skipper of
    // each open epic. The lock `pass:<routine>` or the lock on the id of the epic disables its button.
    get launchers() {
      var self = this;
      var list = self.info ? self.info.routines : [];
      return Object.keys(AGENTS).filter(function (k) { return AGENTS[k].launchable; }).map(function (key) {
        var s = list.find(function (x) { return x.id === AGENTS[key].routine; });
        if (!s || !s.enabled) return null;
        var lock = self.locks.find(function (l) { return l.key === 'pass:' + s.id && Date.parse(l.expires_at) > self.now; });
        var title = lock
          ? AGENTS[key].name + ' is already running: ' + self.lockTitle(lock)
          : 'Launch ' + AGENTS[key].name + ' now (local agent session that follows routines/' + s.id + '.md)';
        if (s.next_run) title += '\nNext scheduled pass: ' + self.date(s.next_run);
        return { key: key, id: s.id, icon: AGENTS[key].icon, locked: !!lock, title: title };
      }).filter(Boolean).concat([{ key: 'admiral', id: 'admiral', admiral: true, icon: AGENTS.admiral.icon, locked: false,
        title: 'Launch an admiral round now: one skipper per open automatic epic, then the pawns of the ready subtasks of the automatic epics with an approved plan' }],
      self.skipperLaunchers);
    },

    // One button per open epic, to launch its skipper; a lock on the id of the epic disables it.
    get skipperLaunchers() {
      var self = this;
      return self.tasks.filter(function (t) { return isEpic(t) && CLOSED.indexOf(t.state) < 0 && t.state !== PAUSED; }).map(function (e) {
        var lock = self.locks.find(function (l) { return (l.task_ids || []).indexOf(e.id) >= 0 && Date.parse(l.expires_at) > self.now; });
        var title = lock ? AGENTS.skipper.name + ' of "' + e.title + '" is already running: ' + self.lockTitle(lock)
          : 'Launch a skipper on the epic "' + e.title + '" now (local agent session)';
        return { key: 'skipper', id: 'skipper-' + e.id, epic: e.id, icon: epicIcon(e), locked: !!lock, title: title };
      });
    },

    launchAgent: function (l) {
      var self = this;
      if (l.admiral) return self.post('api/admiral', {}, 'feedError');
      if (l.epic) return self.post('api/epics/' + l.epic + '/launch', {}, 'feedError');
      return self.post('api/residents/' + l.key + '/launch', {}, 'feedError');
    },

    toggleCmd: function (key) { this.openCmd = this.openCmd === key ? null : key; },

    saveAgent: function () {
      try { sessionStorage.setItem('csb-agent', this.selected || ''); } catch (e) { /* storage blocked */ }
    },

    loadInfo: function () {
      var self = this;
      self.getJson('api/info')
        .then(function (r) { return r.ok ? r.json() : null; })
        .then(function (j) { if (j) self.info = j; }, function () {});
    },

    // POST with the token; reloads the board after a success. An error goes to `errorKey`.
    // `refused(status, body)`: called on an HTTP refusal, with the JSON body of the answer.
    post: function (path, body, errorKey, refused) {
      var self = this;
      self.busy = true;
      self[errorKey] = '';
      return fetch(path, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json', 'X-Board-Token': self.token },
        body: JSON.stringify(body),
      }).then(function (r) {
        return r.json().catch(function () { return {}; }).then(function (j) {
          if (!r.ok) {
            if (refused) refused(r.status, j);
            throw new Error(j.error || ('HTTP ' + r.status));
          }
          return j;
        });
      }).then(function (j) {
        self.load(true);
        return j;
      }, function (e) {
        self[errorKey] = 'Failed: ' + (e && e.message ? e.message : e);
        return null;
      }).finally(function () { self.busy = false; });
    },

    api: function (t, action, body) {
      return this.post('api/tasks/' + t.id + '/' + action, body, 'actionError');
    },

    resolveOutage: function (o) {
      return this.post('api/outages/' + o.id + '/resolve', {}, 'outageError');
    },

    outageMeta: function (o) {
      var self = this;
      var n = o.reports > 1 ? ' · ' + o.reports + ' reports, last ' + self.ago(o.last_seen) : '';
      var by = String(o.reporters || '').split(', ').map(function (a) { return self.agentMeta(a).name; }).join(', ');
      return 'Reported ' + self.ago(o.first_seen) + ' by ' + by + n;
    },

    // `note`: reason typed in the dialog; a board row sends none. `reason`: refusal
    // reason, with `ignored` only.
    setState: function (t, state, note, reason) {
      var self = this;
      var body = { state: state, note: note || '' };
      if (reason) body.closed_reason = reason;
      return self.api(t, 'state', body).then(function (j) {
        if (j && note) self.note = '';
        self.sayPawn(j);
      });
    },

    // Task whose refusal reason is asked (`rejecting`), or null.
    get rejectingTask() {
      var r = this.rejecting;
      return r ? this.task(r.id) : null;
    },

    // Reason chosen: the task moves to `ignored` with this reason and the note of the dialog.
    chooseReason: function (reason) {
      var self = this;
      var r = self.rejecting;
      var t = r && self.task(r.id);
      self.rejecting = null;
      if (!t) return null;
      return self.setState(t, 'ignored', r.note, reason);
    },

    // Actions of a task, shared by its row (icon only), its kanban card and the dialog
    // (icon and label), with the same enable rules. `run(note)`: the dialog passes its note,
    // the row nothing. A simple task has its buttons by state; an epic keeps its own.
    actions: function (t) {
      var self = this;
      var closed = CLOSED.indexOf(t.state) >= 0;
      var paused = t.state === PAUSED;
      function to(state) { return function (note) { return self.setState(t, state, note); }; }
      // Pause: no reason asked; the board does not close the PR.
      var pause = paused
        ? { act: 'resume', icon: '▶', label: 'Resume', run: function () { return self.api(t, 'resume', {}); },
          title: 'goes back to its state before the pause (proposed if it was rejected)' }
        : { act: 'paused', icon: '⏸', label: 'Pause', disabled: t.state === 'merged', run: to(PAUSED),
          title: 'pauses ' + (isEpic(t) ? 'the epic' : 'the task') + ', with no time limit and no reason to give'
            + (t.pr_url ? '. The board does not close the PR: close it yourself on GitHub' : '') };
      var list = isEpic(t) ? [
        { act: 'run-skipper', icon: AGENTS.skipper.icon + epicIcon(t), label: 'Launch a skipper', disabled: closed || paused,
          title: 'a skipper pass on the epic (local agent session)', run: function () { return self.launchSkipper(t); } },
        t.state === 'proposed' && { act: 'validate-plan', icon: '✅', label: 'Approve the plan', run: to('ready'),
          title: isManual(t) ? 'its ready subtasks then wait for a pawn that you ask'
            : 'the admiral then launches the pawns of its ready subtasks' },
        !closed && (isManual(t)
          ? { act: 'skipper-mode', icon: '🤖', label: 'Automatic',
            title: 'the engine wakes its skipper again and launches the pawns of its ready subtasks. Starts no session now',
            run: function () { return self.setSkipperMode(t, SKIPPER_MODES[0]); } }
          : { act: 'skipper-mode', icon: '🖐', label: 'Manual',
            title: 'the engine stops waking its skipper and launching its pawns: you ask each pass and each pawn. Starts no session now',
            run: function () { return self.setSkipperMode(t, MODE_MANUAL); } }),
        !closed && (t.closing_at
          ? { act: 'keep-open', icon: '↩', label: 'Keep open',
            title: 'the epic leaves the closing phase and goes on. Starts no session now',
            run: function () { return self.keepEpic(t); } }
          : { act: 'epic-close', icon: '🏁', label: 'Close the epic',
            title: 'asks for a reason; its skipper ends its closing work, then closes the epic. Starts no session now',
            run: function () { self.closingEpic = { id: t.id, reason: '', error: '' }; } }),
        { act: 'ignored', icon: '🚫', label: 'Abandon', disabled: t.state === 'ignored', run: to('ignored') },
        pause,
        closed && { act: 'reopen', icon: '↩', label: 'Reopen', run: to('in-progress') },
      ] : self.taskActions(t, to, pause);
      return list.filter(Boolean).map(function (a) {
        a.title = a.title ? a.label + ': ' + a.title : a.label;
        a.disabled = !!a.disabled;
        return a;
      });
    },

    // Buttons of a simple task, by state (table in `docs/ARCHITECTURE.md`, section Page).
    taskActions: function (t, to, pause) {
      var self = this;
      var noCloud = !(self.info && self.info.cloud.enabled);
      var cloudTitle = self.info ? self.info.cloud.reason : '';
      // Reject: the operator first picks the refusal reason (`chooseReason`).
      var reject = { act: 'ignored', icon: '🚫', label: 'Reject',
        run: function (note) { self.rejecting = { id: t.id, note: note || '' }; } };
      var noPr = !t.pr_url;
      var unblocker = self.prAgent('unblock');
      switch (t.state) {
        case 'proposed':
          return [{ act: 'ready', icon: '✅', label: 'Ready', run: to('ready'), title: 'go-ahead: the board starts its cloud pawn at once' },
            reject];
        case 'ready':
          return [reject, pause, { act: 'pawn', icon: '♟️', label: 'Cloud pawn', disabled: noCloud,
            run: function () { return self.launch(t, 'cloud'); }, title: 'launches a cloud pawn on the task. ' + cloudTitle }];
        case 'in-progress':
          return [{ act: 'back-to-proposed', icon: '↩', label: 'Back to proposed', run: to('proposed'),
            title: 'the pawn will open no PR: the task goes back to proposed and its pawn lock ends. The board does not stop a cloud session' },
            reject, pause];
        case 'in-review':
          return [reject, pause,
            unblocker && self.askAction(t, 'unblock-asked', { act: 'unblock', icon: unblocker.icon, label: 'Unblock', disabled: noPr,
              title: 'queues a pass of ' + unblocker.name + ' on this PR for the next tick (red CI, conflict with the base branch, review comments…). It waits for the interval of the agent and the active hours' }),
            self.askAction(t, 'review-asked', { act: 'review', icon: '👅', label: 'Reassess', disabled: noPr,
              title: 'queues a review pawn on the head sha of the PR for the next tick of an active hour with a free review slot. Its verdict replaces the one of this sha' })];
        case PAUSED:
          return [pause, reject];
        case 'ignored':
          return [{ act: 'proposed', icon: '♻️', label: 'Propose again', run: to('proposed'),
            title: 'moves the rejected task back to proposed: you decide on it again' }, pause];
        default:
          return [];
      }
    },

    // A button that queues a request: its run, and its queued state while a wake of `kind` waits for
    // the task (disabled, `data-queued`, a tooltip without a time).
    askAction: function (t, kind, a) {
      var self = this;
      a.run = function () { return self.ask(t, ASKED_KINDS[kind]); };
      if (self.askedOf(t, kind)) {
        a.queued = true;
        a.disabled = true;
        a.title = QUEUED_TITLE;
      }
      return a;
    },

    // The pending request of `kind` on the task, or null (`wakes.asked` of `/api/board`).
    askedOf: function (t, kind) {
      return (this.wakes.asked || []).find(function (w) { return w.task_id === t.id && w.kind === kind; }) || null;
    },

    // Unblock and Reassess: the request is queued; the page says so, and says when the tick timer is stopped.
    ask: function (t, pass) {
      var self = this;
      return self.api(t, pass, {}).then(function (j) {
        if (j) self.say(j.tick_late ? 'Queued. ' + TICK_LATE_NOTE : 'Queued');
        return j;
      });
    },

    say: function (text) {
      var self = this;
      self.flash = text;
      if (self.flashTimer) clearTimeout(self.flashTimer);
      self.flashTimer = setTimeout(function () { self.flash = ''; }, NOTE_MS);
    },

    loadWakes: function () {
      var self = this;
      return self.getJson('api/wakes')
        .then(function (r) {
          if (!r.ok) throw new Error('HTTP ' + r.status);
          return r.json();
        })
        .then(function (j) { self.wakesData = j; self.wakesError = ''; }, function (e) {
          self.wakesError = 'Events not loaded: ' + (e && e.message ? e.message : e);
        });
    },

    // The one-shot schedules of a resident or a skipper that are not due yet (`planned` of
    // `GET /api/wakes`), after the agent filter.
    get plannedRows() {
      var self = this;
      return ((self.wakesData && self.wakesData.planned) || []).filter(function (p) { return self.wakeShown(p.agent); });
    },

    loadSchedules: function () {
      var self = this;
      return self.getJson('api/schedules')
        .then(function (r) {
          if (!r.ok) throw new Error('HTTP ' + r.status);
          return r.json();
        })
        .then(function (j) {
          self.schedulesData = j;
          self.schedulesError = '';
          // The chosen kind may have lost its last name: the form goes to the first kind.
          var kinds = self.scheduleKinds;
          if (kinds.length && !kinds.some(function (k) { return k[0] === self.scheduleForm.kind; })) {
            self.scheduleForm.kind = kinds[0][0];
            self.scheduleForm.target = '';
            self.scheduleForm.model = '';
          }
        }, function (e) {
          self.schedulesError = 'Schedules not loaded: ' + (e && e.message ? e.message : e);
        });
    },

    // Schedules after the agent filter, in the order of the server (enabled first, next run
    // first). A collector or a job has no agent: it shows without a filter only.
    get scheduleRows() {
      var self = this;
      return ((self.schedulesData && self.schedulesData.schedules) || []).filter(function (sc) {
        return sc.agent ? self.wakeShown(sc.agent) : !self.selected;
      });
    },

    scheduleIcon: function (sc) {
      if (sc.agent) return this.agentMeta(sc.agent).icon;
      if (sc.target_kind === 'collector') return (this.ROLES.collector && this.ROLES.collector.icon) || '🤖';
      return JOB_ICON;
    },

    // "resident captain", "skipper 12 · <title>", "collector patterns", "job sweep".
    scheduleLabel: function (sc) {
      if (sc.target_kind === 'skipper') {
        var e = this.task(+sc.target);
        return 'skipper ' + sc.target + (e ? ' · ' + e.title : '');
      }
      return sc.target_kind + ' ' + sc.target;
    },

    // Target kinds that have at least one name to choose.
    get scheduleKinds() {
      var t = (this.schedulesData && this.schedulesData.targets) || {};
      return SCHEDULE_KINDS.filter(function (k) { return (t[k[0]] || []).length; });
    },

    // Names that the form offers for the chosen kind: the residents, the open epics, the sources,
    // the jobs of the config. Never a command.
    get scheduleTargets() {
      var t = (this.schedulesData && this.schedulesData.targets) || {};
      var list = t[this.scheduleForm.kind] || [];
      if (this.scheduleForm.kind === 'skipper') {
        return list.map(function (e) { return { value: String(e.id), label: '#' + e.id + ' ' + (e.emoji ? e.emoji + ' ' : '') + e.title }; });
      }
      return list.map(function (n) { return { value: n, label: n }; });
    },

    // Names of the models that a schedule of this kind may carry; `carried` stays in the list when
    // the harness no longer declares it. Never an argument.
    scheduleModels: function (kind, carried) {
      if (kind !== 'resident' && kind !== 'skipper') return [];
      var names = (this.schedulesData && this.schedulesData.models) || [];
      return names.length && carried && names.indexOf(carried) < 0 ? names.concat(carried) : names;
    },

    addSchedule: function () {
      var self = this;
      var f = self.scheduleForm;
      var body = { target_kind: f.kind, target: f.target, reason: f.reason };
      if (f.rule === 'at') body.at = f.at; else body.cron = f.cron;
      if (f.model) body.model = f.model;
      return self.post('api/schedules', body, 'scheduleError').then(function (j) {
        if (!j) return j;
        self.scheduleForm = { kind: f.kind, target: '', rule: f.rule, cron: '', at: '', model: '', reason: '' };
        self.loadSchedules();
        return j;
      });
    },

    openSchedule: function (sc) {
      var rule = sc.cron ? 'cron' : 'at';
      var at = localInput(sc.at);
      this.scheduleEditError = '';
      this.scheduleEdit = {
        id: sc.id, kind: sc.target_kind, icon: this.scheduleIcon(sc), label: this.scheduleLabel(sc),
        rule: rule, cron: sc.cron || '', at: at, model: sc.model || '', reason: sc.reason,
        was: { rule: rule, value: sc.cron || at, model: sc.model || '' },
      };
    },

    // The rule and the model leave only when they changed: a date field has no seconds, and a past
    // date would refuse a new reason. An empty model gives back the one of the agent.
    saveSchedule: function () {
      var self = this;
      var f = self.scheduleEdit;
      var value = f.rule === 'at' ? f.at : f.cron;
      var body = { reason: f.reason };
      if (f.rule !== f.was.rule || value !== f.was.value) body[f.rule] = value;
      if (f.model !== f.was.model) body.model = f.model;
      return self.post('api/schedules/' + f.id + '/edit', body, 'scheduleEditError').then(function (j) {
        if (!j) return j;
        if (self.scheduleEdit && self.scheduleEdit.id === f.id) self.scheduleEdit = null;
        self.loadSchedules();
        return j;
      });
    },

    toggleSchedule: function (sc) {
      var self = this;
      return self.post('api/schedules/' + sc.id + '/' + (sc.enabled ? 'disable' : 'enable'), {}, 'schedulesError')
        .then(function (j) { self.loadSchedules(); return j; });
    },

    runSchedule: function (sc) {
      var self = this;
      return self.post('api/schedules/' + sc.id + '/run', {}, 'schedulesError').then(function (j) {
        if (j) self.say('Schedule ' + sc.id + ': ' + j.result + (j.detail ? ' (' + j.detail + ')' : ''));
        self.loadSchedules();
        return j;
      });
    },

    // "Remove" needs two clicks: the first arms it for 3 s ("Confirm?").
    removeSchedule: function (sc) {
      var self = this;
      return self.confirmTwice('schedule:' + sc.id, function () {
        return self.post('api/schedules/' + sc.id + '/delete', {}, 'schedulesError')
          .then(function (j) { self.loadSchedules(); return j; });
      });
    },

    // True when the agent filter keeps the agent of a wake: its id, or `skipper` for a skipper.
    wakeShown: function (agent) {
      var sel = this.selected;
      if (!sel) return true;
      if (sel === 'skipper') return SKIPPER_AGENT.test(agent);
      return agent === sel;
    },

    // Pending wakes after the agent filter, grouped by agent in the order of the server.
    get waitingGroups() {
      var self = this;
      var out = [];
      ((self.wakesData && self.wakesData.pending) || []).forEach(function (w) {
        if (!self.wakeShown(w.agent)) return;
        var g = out.find(function (x) { return x.agent === w.agent; });
        if (!g) { g = { agent: w.agent, wakes: [] }; out.push(g); }
        g.wakes.push(w);
      });
      return out;
    },

    get waitingCount() {
      return this.waitingGroups.reduce(function (n, g) { return n + g.wakes.length; }, 0);
    },

    // Head of the "Waiting" block: the counts of events and of agents.
    get waitingHead() {
      var n = this.waitingCount;
      var a = this.waitingGroups.length;
      return n + (n === 1 ? ' event' : ' events') + ' waiting · ' + a + (a === 1 ? ' agent' : ' agents');
    },

    // The "next tick" mention, built from the period alone: no time of the future.
    get nextTick() {
      var t = this.wakesData && this.wakesData.tick;
      if (!t) return '';
      return 'Next tick: within ' + t.period_min + ' min' + (t.active ? '' : ', outside the active hours: the wakes wait');
    },

    // The warning of a stopped tick timer: the time of the last tick, or no tick yet.
    get tickLate() {
      var t = this.wakesData && this.wakesData.tick;
      if (!t || !t.late) return '';
      return 'The tick timer is stopped. ' + (t.last_at ? 'Last tick: ' + this.date(t.last_at) + '.' : 'No tick ran yet.') +
        ' Enable csb-tick.timer or run csb tick.';
    },

    // Past bulks after the agent filter: a block keeps the rows of the filter, a block without a
    // row leaves. One row per wake.
    get pastBulks() {
      var self = this;
      return ((self.wakesData && self.wakesData.bulks) || []).map(function (b) {
        var rows = [];
        b.agents.forEach(function (a) {
          if (!self.wakeShown(a.agent)) return;
          a.wakes.forEach(function (w) { rows.push({ wake: w, entry: a }); });
        });
        return { tick_at: b.tick_at, rows: rows, summary: self.bulkSummary(b) };
      }).filter(function (b) { return b.rows.length; });
    },

    // "woke 2 agents with 3 events", "dropped 1 event", or both.
    bulkSummary: function (b) {
      var woke = b.agents.filter(function (a) { return a.result === 'delivered'; });
      var agents = [];
      woke.forEach(function (a) { if (agents.indexOf(a.agent) < 0) agents.push(a.agent); });
      var events = woke.reduce(function (n, a) { return n + a.wakes.length; }, 0);
      var dropped = b.agents.filter(function (a) { return a.result === 'dropped'; })
        .reduce(function (n, a) { return n + a.wakes.length; }, 0);
      var parts = [];
      if (agents.length) parts.push('woke ' + agents.length + (agents.length === 1 ? ' agent' : ' agents') + ' with ' + events + (events === 1 ? ' event' : ' events'));
      if (dropped) parts.push('dropped ' + dropped + (dropped === 1 ? ' event' : ' events'));
      return parts.join(' · ');
    },

    // Icon and name of the agent of a wake or of a row of the view "PRs": the role `review` and a
    // pawn take a fixed icon.
    wakeAgent: function (agent) {
      if (agent === REVIEW_ROLE) return { icon: '👅', name: REVIEW_ROLE };
      if (agent === 'pawn') return { icon: EVENT_ICONS.pawn, name: agent };
      return this.agentMeta(agent);
    },

    holdWords: function (hold) { return HOLDS[hold] || ''; },

    isAsked: function (kind) { return Object.prototype.hasOwnProperty.call(ASKED_KINDS, kind); },

    // Time of a past fact (an event, a tick): hours and minutes.
    clock: function (iso) {
      if (!iso) return '';
      return new Date(iso).toLocaleTimeString('en-GB', { hour: '2-digit', minute: '2-digit' });
    },

    // The time of a waiting row: the hour today, the day and the month on another day.
    clockOrDay: function (iso) {
      if (!iso) return '';
      var d = new Date(iso);
      if (d.toDateString() === new Date().toDateString()) return this.clock(iso);
      return d.toLocaleDateString('en-GB', { day: '2-digit', month: '2-digit' });
    },

    // The task of a wake (`#id title`), or null when the board does not know it.
    wakeTask: function (w) {
      var t = w.task_id ? this.task(w.task_id) : null;
      return t ? { id: t.id, label: '#' + t.id + ' ' + t.title } : null;
    },

    cancelWake: function (w) {
      var self = this;
      return self.post('api/wakes/' + w.id + '/cancel', {}, 'wakesError').then(function (j) {
        if (j) self.loadWakes();
        return j;
      });
    },

    skipTitle: function (hold) { return SKIPS[hold] || ''; },

    // Lifts the hold that the row of `w` shows, and no other: the next tick delivers.
    skipHold: function (w) {
      var self = this;
      return self.post('api/wakes/' + w.id + '/skip-' + w.hold, {}, 'wakesError').then(function (j) {
        if (j) self.loadWakes();
        return j;
      });
    },

    // History of a task after the filter of the tab, the most recent first.
    historyOf: function (t) {
      var all = this.events[t.id] || [];
      return (this.historyFilter === 'all' ? all : all.filter(isDecision)).slice().reverse();
    },

    // "n of N": shown events and total.
    historyCount: function (t) {
      return this.historyOf(t).length + ' of ' + (this.events[t.id] || []).length;
    },

    setHistoryFilter: function (f) {
      this.historyFilter = f === 'all' ? 'all' : 'decisions';
      try { sessionStorage.setItem(HISTORY_KEY, this.historyFilter); } catch (e) { /* storage blocked */ }
    },

    // Diff of each field of an `edit` event, in the order of EDIT_FIELDS: { field, label, before,
    // after, tooLong, lines }. The new value is the old value of the next `edit` event of the same
    // field, otherwise the current value of the task.
    editDiff: function (t, e) {
      if (!t || e.kind !== 'edit' || !e.before || typeof e.before !== 'object') return [];
      var all = this.events[t.id] || [];
      var at = all.findIndex(function (x) { return x.id === e.id; });
      var later = all.slice(at + 1).filter(function (x) { return x.kind === 'edit' && x.before && typeof x.before === 'object'; });
      var has = function (o, k) { return Object.prototype.hasOwnProperty.call(o, k); };
      return EDIT_FIELDS.filter(function (f) { return has(e.before, f[0]); }).map(function (f) {
        var next = later.find(function (x) { return has(x.before, f[0]); });
        var before = String(e.before[f[0]] == null ? '' : e.before[f[0]]);
        var after = String((next ? next.before[f[0]] : t[f[0]]) == null ? '' : (next ? next.before[f[0]] : t[f[0]]));
        var tooLong = splitLines(before).length > DIFF_MAX_LINES || splitLines(after).length > DIFF_MAX_LINES;
        return { field: f[0], label: f[1], before: before, after: after, tooLong: tooLong,
          lines: tooLong ? [] : foldDiff(lineDiff(before, after)) };
      });
    },

    // Mark of a diff line: `-` removed, `+` added, nothing for the context and the folds.
    diffMark: function (l) { return l.op === 'del' ? '- ' : l.op === 'add' ? '+ ' : '  '; },

    // Unfolds or folds the full body of an event.
    toggleEvent: function (e) {
      if (this.unfolded[e.id]) delete this.unfolded[e.id];
      else this.unfolded[e.id] = true;
    },

    // Id of the old score a `health` event points to, or null (old events carry their detail).
    healthId: function (e) {
      var m = e.kind === 'health' && HEALTH_REF.exec(e.source_ref || '');
      return m ? m[1] : null;
    },

    // Shows the detail of the score under the event (read on demand), or hides it.
    toggleHealth: function (e) {
      var self = this;
      var id = self.healthId(e);
      if (!id) return null;
      if (self.healthDetails[e.id]) {
        delete self.healthDetails[e.id];
        return null;
      }
      self.healthDetails[e.id] = { loading: true, detail: '', error: '' };
      return self.getJson('api/health/' + id).then(function (r) {
        return r.json().catch(function () { return {}; }).then(function (j) {
          if (!r.ok) throw new Error(j.error || ('HTTP ' + r.status));
          return j;
        });
      }).then(function (j) {
        self.healthDetails[e.id] = { loading: false, detail: String(j.detail || ''), error: '' };
      }, function (err) {
        self.healthDetails[e.id] = { loading: false, detail: '', error: 'Detail not loaded: ' + (err && err.message ? err.message : err) };
      });
    },

    // A note of the operator can be edited; no other event can.
    editable: function (e) {
      return OPERATOR_NOTES.some(function (p) { return p[0] === e.kind && p[1] === e.author; });
    },

    startEdit: function (e) {
      this.editId = e.id;
      this.editText = e.body;
      this.actionError = '';
    },

    saveEdit: function (e) {
      var self = this;
      return self.post('api/events/' + e.id + '/edit', { body: self.editText }, 'actionError').then(function (j) {
        if (j) self.editId = null;
      });
    },

    addNote: function (t) {
      var self = this;
      self.api(t, 'note', { body: self.note }).then(function (j) { if (j) self.note = ''; });
    },

    launch: function (t, mode) { return this.api(t, 'launch', { mode: mode }); },

    copy: function (cmd, ev) {
      var self = this;
      var input = ev.target.closest('.cmd').querySelector('input');
      function fallback() {
        input.select();
        try { document.execCommand('copy'); self.copied = cmd; } catch (e) { self.copied = ''; }
      }
      if (navigator.clipboard && navigator.clipboard.writeText) {
        navigator.clipboard.writeText(cmd).then(function () { self.copied = cmd; }, fallback);
      } else {
        fallback();
      }
    },
  };
}

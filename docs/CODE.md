# Code rules

## Rust

- Edition 2021, `cargo fmt`, `cargo clippy --all-targets -- -D warnings` without exception.
- No `unwrap()` or `expect()` outside the tests and the invariants proved locally (a comment is
  required). Errors go up as `Result<_, AppError>` (`src/main.rs`), with a message in English for
  the operator and an exit code.
- SQL: always bound parameters (`?1`). Never `format!` with a value that comes from outside in a
  query. Column names come from a fixed list in the code.
- Every write: `db::write(|tx| …)`, which opens `BEGIN IMMEDIATE`.
- Processes: `std::process::Command` with argv. Never `sh -c`.
- No thread that must outlive a request: the server handles the requests one by one and detaches
  the agents in their own unit.
- Short functions, modules by responsibility (see `docs/ARCHITECTURE.md`). A module does not read
  the global environment, except `config.rs` and `main.rs`.
- The texts and the schema shared with the front (states, sections, states of a signal, refusal
  reasons) have one source on each side: `db.rs` (and `signals.rs` for the states of a signal) on
  the Rust side, the constants at the top of `web/app.js` on the front side. A change touches both.
- The residents (ids, icons, routines, rights) have one source: `residents.json`, read by
  `src/residents.rs` and served to the page by `/api/board` (`residents`). The engine (`src/`,
  `web/`) names no persona: a new right is a field of the registry, not a name in the code.
  The displayed name of an agent is its id, taken from `AGENTS` by `agentMeta`: never a second
  name. The icon of each author comes from `AGENTS` (the id of the resident, or its `routine`: the
  agent of its passes); a skipper takes ⛵ and the emoji of its epic.
- An input whose set of valid values the engine knows is closed: a value outside the set exits
  with code 2 (HTTP 400) through `one_of` or `refused` (`src/main.rs`), and the message names the
  input, quotes the value and lists the valid values, or the valid forms with one example each. The
  valid names come from the registry (`residents.json`) or the config (`authors`, `repos`), never
  from the code, except the names of the engine (`residents::RESERVED`, the launch forms). An input
  that stays open needs its reason in the spec `openspec/specs/closed-values/spec.md`.
- The subcommands of a batch live in their module (`collect.rs`, `outcome.rs`, `report.rs`):
  arguments (`Args`) and `run`. `main.rs` only wires them.
- The engine knows no collect source: no source name in `src/` or `web/`. A source is a file of
  `collectors/`.
- The engine uses the English glossary of the project (`task`, `pawn`, `skipper`, `admiral`,
  `outage`, `pass`, `wake`, `wake event`, `tick`, `PR watch`, `pawn report`, `review pawn`,
  `verdict`, `review profile`, `collector`, `fingerprint`, `family`, `strength`, `intensity`,
  `declines`, `manual epic`, `schedule`, `job`,
  `automatic epic`, `request`, `hold`, `bulk`, `closing phase`, `aftercare`…). The closing phase
  of an epic runs from the ask of the operator (`tasks.closing_at`) to the close by its skipper;
  the aftercare is the watch after the last merge that a skipper plans in text, with no rule of
  the engine. A request is a wake of an asked kind
  (`unblock-asked`, `review-asked`): the operator or the owner of a task asks a pass on its PR. The
  hold of a pending wake is why the next tick would keep it. A schedule is a row of `schedules`: a
  target (a resident, the skipper of an epic, a collector, a job) that the tick fires at a cron or
  at one date; a resident or a skipper gets a wake of kind `scheduled`. A job is a command of the
  operator declared in the config key `jobs` (an argv, never a shell), that a schedule names. A bulk is the set of the wakes that one
  tick delivered or dropped. The strength of a signal is its number from 0 to 100 (`signals::strength_of`):
  the days seen in the window and the rank of its intensity in its source, divided by one plus its
  declines. The intensity of a signal is its count per day that counts; its declines are the
  declines of its fingerprint and of its family key that lower its strength; the strength of a
  family is the highest of its members. A manual epic is an epic of skipper mode `manual`: the engine launches neither its
  skipper nor its pawns, the operator asks each launch; an automatic epic (mode `auto`, the
  default) is driven by the engine. The column and the JSON key are `skipper_mode`. A review pawn is a session
  that the engine launches on one PR and one head sha; a verdict is `ok` or `gaps`; a review
  profile is the template that a repo gives to its review pawns. The
  docs and the page do not say "health score" for a review. The text that the program shows, and the docs, are in English: `tests/language.rs`
  fails on a French accented letter.

## Front (`web/`)

- Alpine.js 3, vendored. No front build, no CDN, no other library.
- Every text that comes from the database goes through `x-text`. The only `x-html` allowed calls
  `fmt()`, which escapes everything and then applies a mini-markdown. Never bypass `fmt()`.
- Link that comes from the database: `safeUrl()` (http/https only), `target="_blank"`,
  `rel="noopener noreferrer"`.
- Network calls go through `api()` and `getJson()` of `app.js`, which add the token. Only
  exception: `uploadInto()` sends the bytes of an image to `/api/uploads`, with the token.
- A textarea lives in a `data-send-scope` block whose send button carries `data-send`: Ctrl+Enter
  (Cmd+Enter) clicks it, and a pasted or dropped image is inserted there. A new textarea follows the
  same rule.
- An image quoted `![…](uploads/<32 hex>.<ext>)` becomes a clickable thumbnail in `fmt()`
  (`a.thumb`); the path is checked by `IMAGE_REF`, never taken as is from another format.
- No inline script: the CSP forbids it.
- Look: keep the style of the board (CSS variables at the top of `index.html`, light and dark
  theme). Every new color goes through a variable of both themes. One exception: the favicon. An
  image cannot read the variables, so its colors are constants of `app.js` (`ICON_BACK`,
  `ICON_HORIZON`), readable on a light and on a dark tab bar.
- Stable selectors for the tests: `data-id` on the rows, `data-act` on the action buttons,
  `data-agent` (id of the agent) on the "Launch" buttons (`data-act="run-agent"`), `data-agent` on
  the rows of the feed (`data-bars`, `data-today`, `data-failed`, `data-silent` and `data-since` inside),
  `data-filter="agent"` on the agent filter, `data-metric` on the metric cards of the feed,
  `data-week` on the week cards, `data-week-agent` on the rows of the agents (`skippers` for the group,
  unfolded by `data-act="skippers"`) with `data-stat` (column) on their cells, `data-compare` on the
  toggle of the comparison, `data-epic-sum` and `data-epic-row` (id, with `data-late`) on the automatic
  epics, `data-pass` on the list of passes,
  `data-outage` (tool) on the outages of the banner, `data-outage-login` on the login
  command of the outage `login`, `data-question` (id) on a question, `data-option` (number) on its answer
  buttons, `data-act="run-skipper"` and `data-epic` (id) on the button of a skipper in the feed,
  `data-act="run-admiral"` on ⚓, `data-act="pawn"`, `"unblock"` and `"review"` on ♟️, 👊 and 👅, `data-row-acts` on the buttons of a row (board, epics areas, card of the kanban),
  `data-event` (id) on an event of the history, `data-event-toggle` (`aria-expanded`) on its line
  that unfolds the body, `data-history-filter` (`decisions` or `all`) on the filter of the history
  and `data-history-count` on its count, `data-diff` (column) on the diff of a field of an
  unfolded `edit` event and `data-op` (`del`, `add`, `same`, `fold`) on its lines,
  `data-act="health-detail"` on "Detail" of a `health` event
  and `data-health-detail` on the detail shown, `data-act="edit-note"` and `data-act="save-note"` on
  the edit of a note, `data-reject` on the choice of the refusal reason and `data-reason` (reason)
  on its buttons, `data-act="paused"` and `"resume"` on ⏸ Pause and ▶ Resume, `data-act="proposed"`
  on ♻️ Propose again, `data-act="back-to-proposed"` on ↩ Back to proposed of an `in-progress` task,
  `data-filter="task-state"` on the filter of the task table and `data-paused` on a pause date,
  `data-act="validate-plan"` on "Approve the plan" of an epic, `data-act="skipper-mode"` on 🖐
  Manual and 🤖 Automatic, `data-act="epic-close"` on 🏁 Close the epic and `data-act="keep-open"`
  on ↩ Keep open, `data-closing-box` on the box of the closing reason with `data-act="send-close"`,
  `data-act="cancel-close"` and `data-closing-error`, `data-closing` on the mark of a closing epic, `data-zone` (`auto` or `manual`) on the "⛵ Managed epics" and "🛠️ Manual
  epics" areas and `data-zone-count` on their count, `data-epic` on a row of an epics area, `data-count` (state) and `data-prs` on its counts, `data-kanban` on the kanban of an epic,
  `data-col` (state, or `rest` for the folded area) on its columns, `data-card` (id) on a card,
  `data-act="open-card"` on its title, `data-card-questions` on its questions,
  `data-act="kanban-rest"` on the summary of the folded area, `#tab-results` on the "Results" tab,
  `data-form="epic"` on the "New epic" form, `data-act="new-task"` on the "New task" button,
  `data-form="task"` on its form, `data-act="create-task"` on its send button and
  `data-act="open-duplicate"` on "Open task <id>", `data-act="notify"` on the 🔔 button of the
  notifications, `#tab-signals` and `#signals-panel` on the "Signals" tab, `data-signal`
  (fingerprint) on a signal row, `data-family` (key) on a family row, `data-state` (state) on its
  badge, `data-seen` on its days seen, `.strip` and `data-day` on the cells of the strip,
  `data-act="mute-signal"`, `"unmute-signal"`, `"signal-task"`, `"signal-epic"`, `"mute-family"`,
  `"unmute-family"`, `"family-task"`, `"family-epic"`, `"family-toggle"` and `"signal-open-task"` on
  its buttons ("Ignore" is `mute-*`, "Unignore" is `unmute-*`, ⛵ is `*-epic`), `data-act="mute-signal"`
  and `"mute-family"` on "Ignore" of a row of the "Strongest signals" zone, `data-armed` on a button
  of two clicks armed by its first click ("Confirm?": "Ignore", "✓ Done" of the to-do list),
  `data-filter="signal-state"` and `data-filter="signal-order"` on the filter by state and the
  order of the "Signals" tab, `data-act="signal-prev"` and `"signal-next"` on its page buttons and
  `data-signal-page` on "page N of M", `data-signal-shown` on "N of M" (rows that pass, total),
  `data-signal-window` on the line about the days of the page view, `data-strength` on the strength of a row, `data-declined` on
  the decline date of a row, `data-strongest` on the "Strongest signals" zone, `data-strongest-count`
  on its count, `data-strong` (fingerprint or family key) on its rows, `data-strong-title` on their title and
  `data-strong-note` on their annotation line, `data-modal-tab` (`history` or `signals`) on the tabs of the modal of a
  task, `data-task-signals` on its "Signals" tab and `data-task-signal` (fingerprint) on a row of
  it, `data-annotation` (key) and
  `data-act="annotation-toggle"` on the first line of an annotation, `data-annotation-body` on its
  unfolded text, `data-annotation-version` on an earlier version, `data-act="annotate"` and
  `"annotation-save"` on its edit, `#tab-memory` and `#memory-panel` on the "Memory" tab,
  `data-memory` (`<agent>/<key>`) on a memory row, `data-act="memory-toggle"`, `"memory-edit"`,
  `"memory-save"` and `"memory-remove"` on its buttons, `data-memory-body` and
  `data-memory-version` on its unfolded text and its earlier versions, `data-memory-mark` on its
  mark, `data-stale` on a stale badge, `data-memory-expires` on the expiry field of its edit,
  `data-collect` (source) on the row of a collect in
  the feed and `data-collect-failed` on its "⚠ failure", `data-upload-status` on the message of the
  image upload, `.verdict` and `data-verdict` (state) on the mark of the last review of a PR,
  `data-stale` on a stale mark, `data-verdict-line` on the verdict line of the modal,
  `data-todos` on the "To do" zone, `data-todo` (id) on a to-do line, `data-act="todo-open"`, `"todo-title"`,
  `"todo-done"`, `"todo-drop"`, `"todo-copy"` and `"todo-task"` on its buttons and its task link,
  `data-todo-modal` (id) on the modal of a to-do, `data-todo-body` on its body box,
  `data-todo-target` on its target, `data-copy-error` on the message of a refused copy,
  `data-todo-count` on the count of open to-dos (row of a task, card, row of an epic),
  `data-task-todos` on the to-dos of the modal of a task, `data-act="open-epic"` on the link of a
  subtask to its epic, `data-act="open-earlier"` and `"open-next"` on the links of a follow-up task
  to its earlier try and of a followed task to its next try, `data-slots` on the PR slots of the
  header and `data-slots-full` on it when no slot is free,
  `data-queued` on 👊 and 👅 while their request waits, `data-flash` on the note of a click,
  `#view-tasks` and `#view-agents` on the views, `#tasks-view` and `#agents-view` on their panels,
  `#tab-activity` and `#activity-panel` on the "Activity & events" tab, `data-needs-none` on "Nothing needs
  you", `data-count-questions` and `data-count-todos` on the counts of the header, `data-act="crew"` and `data-crew` (state) on
  the crew line, with `data-crew-label`, `data-crew-text` and `data-crew-last` inside,
  `#wakes-panel` on the events of this tab, `data-wakes-waiting` on their "Waiting" block,
  `data-next-tick` and `data-tick-late` on its head, `data-wake` (id) on a pending wake with
  `data-kind`, `data-agent`, `data-asked`, `data-hold` (hold), `data-wake-reason` and
  `data-wake-cancel` and `data-wake-skip` (▶) inside, `data-bulk` (tick time) on a past bulk with `data-bulk-at`,
  `data-bulk-summary`, `data-bulk-wake` (id) with `data-result` and `data-outcome`, and
  `data-quiet-ticks` on the line about the quiet ticks, `data-planned` (schedule id) on a planned
  wake of the "Waiting" block with `data-hold="planned"` and `data-planned-reason` inside,
  `#tab-schedules` and `#schedules-panel` on the "Schedules" tab, `data-schedule` (id) and
  `data-enabled` on a schedule row with `data-schedule-target`, `data-schedule-model`, `data-schedule-rule`,
  `data-schedule-words`, `data-schedule-next`, `data-schedule-last`, `data-result` (result),
  `data-schedule-detail` and `data-schedule-reason` inside, `data-act="schedule-toggle"`,
  `"schedule-run"` and `"schedule-remove"` (with `data-armed` once armed) on its actions,
  `data-form="schedule"` on its form with `data-schedule-kind`, `data-schedule-name`,
  `data-schedule-cron`, `data-schedule-at`, `data-schedule-model-input`, `data-act="schedule-add"` and `data-schedule-error`,
  `data-act="schedule-open"` on the target of a row, `data-schedule-modal` (id) on the modal of a
  schedule with `data-schedule-edit-target`, `data-schedule-edit-cron`, `data-schedule-edit-at`,
  `data-schedule-edit-model`, `data-schedule-edit-reason`, `data-act="schedule-save"` and `data-schedule-edit-error` inside, and
  `data-act="question-todo"` on "📨 Open the to-do" of a question, `data-act="question-details"`
  on "Details" of a question with a detail, `data-question-modal` (id) on its dialog,
  `data-question-line`, `data-question-detail` and `data-question-ref` on its line, its detail and
  its PR link, `data-act="question-task"` on its task link. Do not rename them without
  adapting `tests/firefox_check.js`.

## Prompts (`prompts/`)

- The content of the task goes in a `<task>…</task>` block,
  preceded by the sentence that says it is data. Never put text from the database outside this
  block, except the id.
- A new data block goes in `DATA_BLOCKS` of `src/agents.rs`, so that its value cannot close it.
- No secret, no path to a secret file.

## Documentation

- A change of the CLI updates `.claude/skills/csb/SKILL.md` and `--help`.
- A change of the API, the schema or the startup updates `docs/ARCHITECTURE.md`.
- A change that the operator can see updates `README.md`.

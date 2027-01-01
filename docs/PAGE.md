# The page

The reference of the web page at `http://127.0.0.1:8737/`. Start with the [README](../README.md).
The words resident, pawn, skipper, admiral and arbiter are defined in the
[glossary](CONFIGURATION.md#glossary).

The page has three views: "Tasks" (the default: where does the work stand?), "PRs" (what must I read
or merge?) and "Agents" (what do the agents see and do?). Click a view, or use the arrows, Home and End. The view and its tab stay the
same during the session of the browser tab. The header and the outages show in every view.

| View | Content |
|---|---|
| Tasks | "Decisions to make", "To do", "🛠️ Manual epics", "⛵ Managed epics", then the board with its filter ("Active" by default), then "Strongest signals". |
| PRs (n) | Every open PR by next step. The number counts the PRs that wait for you: to merge, blocked or to read. |
| Agents | The tabs "Activity & events" (default: the activity feed, the wake events, then the list of passes), "Signals", "Results", "Memory" and "Schedules". |

- **Crew line**, in the header, in every view: do the agents work? A mark, the state in words, the
  reason or who runs, and the age of the last pass with work. A click opens the activity feed. The
  first state that applies:

  | State | Meaning |
  |---|---|
  | ⚠ Asleep | No tick started in the last 6 minutes: nothing starts by itself. Enable `csb-tick.timer` or run `csb tick`. The line turns red. |
  | ☾ Off hours | The tick runs, outside the active hours (`wake`). |
  | ▶ Awake | An agent or a pawn runs: the line names it. "Runs" means that it holds a lock, so a lock that nobody released keeps this state until it expires (120 minutes by default). |
  | ⏸ Held | Work waits and cannot start: the harness is logged out, or a ready task finds no free PR slot, or every pending event is held. The line says which one. |
  | ○ Idle | Nothing waits, or the next tick starts it. |
- **❓ N questions** and **☑️ N actions to do**, in the header after the PR slots: the open questions
  and to-dos, each hidden at zero, in every view. The header stays on screen when the page scrolls.
- **Favicon**: one number, so that a pinned or narrow tab still tells you what waits. A red disc
  counts the open questions. Without a question, a blue square counts the open to-dos. Above 9 it
  says "9+". When nothing needs you, it shows the logo of csb, a level artificial horizon. Tilted and
  grey, the horizon says that the server does not answer. While the tab is hidden, the number is
  about one minute late at most, unless the browser suspends the tab.
- **Outage banner**, in red at the very top: a tool of the agents is down and waits for an action
  from you (expired token, OAuth to redo). It says what to do. "✓ Fixed" removes it; an agent that sees the outage
  again puts it back. An outage shows at its first report, except `watch:<repo>`: a failed PR watch
  shows at the third failure in a row, about 5 minutes. A network cut that ends alone, as when you
  close the laptop during a tick, shows nothing. The tab title then starts with "⚠". The outage `login` (the harness is logged
  out) shows the login command with a Copy button; run it in a terminal, and the next tick lifts
  the outage and starts what waited.
- **Decisions to make**, on top of "Tasks": the open questions of the agents (`csb ask`). A
  question takes two lines: the text, with the icon of the agent, then one button per proposed
  answer (the recommended one is filled and marked "(recommended)") and `…`, which opens a field
  for a free answer. A click on the text opens the task, or the PR of a question without a task, or the
  signal of a question about a signal (an old signal that the page does not list opens nothing).
  Your answer closes the question and enters the history of the task. Without a question, the zone
  says "Nothing to decide."; without a question and a to-do, one line "Nothing needs you" replaces
  both zones. The tab title starts with "(n)". A question about a
  to-do shows "📨 Open the to-do". An agent may add a detail to its question, the context behind
  the decision: the card then keeps its line and its buttons and gains "Details", which opens a
  dialog with the detail, the link of the task, of the PR or of the signal, the options and the free answer. An
  answer given there closes the dialog. A question about a PR ends with its PR: the board
  withdraws it when the PR is merged or closed, and wakes its author when the PR receives a
  commit. To wait, do not answer: no option postpones a question. A paused task or epic hides
  its questions and its to-dos, and those of its subtasks, from these lists and their counts: they
  come back when you resume it. Its dialog still shows its own questions.
- **To do**, under "Decisions to make": the actions that only you can do outside the board, left by
  the agents (`csb todo add`): 📨 a text to send, 🛠️ commands to run. One line per to-do: title,
  where to send it, the task (a click opens it), age, "Open" and "✓ Done" (when no result is
  expected; on this list the first click turns the button into "Confirm?" for 3 s, the second marks it done). "Open", or a click on the title, shows the text in a box: "Copy the message" copies the exact text; for an action,
  each code block has its own "Copy". When the agent expects a result, paste it (an image too) and
  click "✓ Done" (or Ctrl+Enter); "Drop" closes a to-do that is no longer needed. The task keeps a
  record and the agent reads the result. The row of a task, a kanban card and the row of an epic show
  📨 and the number of open to-dos. The zone hides when there is nothing to do. No secret in a
  result.
- **Activity feed** ("Activity & events" tab of "Agents"): five cards on top: tasks created today (with one
  bar per day over 14 days), open tasks, signals seen today, "Merged daily" (PRs merged today, then
  yesterday) and "Merged weekly" (this week, then last week). A PR counts on the day of its merge on
  GitHub, in local time, with or without a task, whatever the agent filter; a week runs from Monday
  to Sunday. Then one row per agent that
  ran a pass in the last 7 days, the most recent on top: the agent, the time of its last pass, one bar
  per day over 7 days with "N today", the summary of its last pass with work, then the time of that
  pass and "N quiet since". An agent ends each pass with `csb pass --summary` (it did work) or
  `csb pass --quiet` (nothing to do). A session that ends without it shows a muted mark (exit code
  0) or a "failed" pill (another code). A collect has a row only while its last run failed. A
  skipper is "skipper" and the emoji of its epic. No pill asks for you: questions and to-dos do. The
  list under the events shows every pass of the last 7 days ("Show N quiet passes" unfolds the
  quiet ones). A click on the summary opens
  the session in the Claude app, or shows the command `claude --resume <session>` for a session
  launched outside the app. "Launch" holds three kinds of buttons: one for each resident with the
  `launchable` right whose routine is also an enabled scheduled task of the harness (`sessions_dir`
  of `local/harness.json`), for example the captain: it launches a pass at once, a local session
  that reads the prompt of its routine; ⚓ launches an admiral round; each open epic has its own, with its
  emoji, which launches a pass of a skipper. 🔒: the agent already runs, the button waits for its
  end. The other residents start from their routines. The row of the admiral sums up its last
  round: skippers and pawns launched, what is blocked and why. A pass of a skipper carries ⛵ and the
  emoji of its epic.
- **Collects**: the "Results" tab shows one 🤖 row for each source collected by `csb collect` (last
  collect, signals seen, new, due, rejected lines, agent woken). A source whose last collect failed
  also has a row at the top of the feed, with "failed" and the error; the outage
  `collect:<source>` is then also in the banner. Each collect also
  publishes a pass of the `collector` role in the feed. The icon of this role, and the one of the
  `auditor` role (the check after a merge), come from `roles` in `residents.json`.
- **"Results" tab**: what the week delivers, against the same point of last week or the full last
  week (two buttons, one choice for the cards and the table).
  - Cards: tasks merged, median time from the PR to the merge, share merged without a question to
    you, share of the PRs whose first review passed, share of the problems gone after the merge;
    then, smaller, the rejected tasks (reasons in the tooltip) and the stalled ones (no event for 3
    days). "—" means no case.
  - Agents: one row each, for the week and in brackets the compared one: tasks merged, signals seen
    (new and backlog beside), requests to you (questions and to-dos). "Gone / back" counts since the
    start, "Failed passes" only this week. Many signals for few merges: the resident may need a
    smaller scope. The skippers share one row that unfolds.
  - Automatic epics: for the finished ones, the time, and the passes and questions per merged
    subtask, with the lowest and the highest epic. For each open one, its progress, its last merge
    (red after 5 days without a merge and without a scheduled pass), who acts next, its passes per
    merged subtask and its questions. A click opens the epic. The manual epics are not there.
- **Agent filter** ("All agents", at the top): filters the feed, the board and the metrics. "Skipper"
  keeps the passes of the skippers and those of the admiral.
- **⛵ Managed epics** (view "Tasks", under "🛠️ Manual epics"): one row per open automatic epic (the finished ones are in the filter "Closed"
  of the board): its emoji, its title, where it stands, the number of subtasks by state, of open PRs and of
  questions (those of the epic and of its subtasks). A click opens the epic. Neither the open epics
  nor their subtasks are in the board: the subtasks live in the kanban of their epic, with no filter. The
  metrics always count them. A question of a subtask arrives in "Decisions to make" and opens the
  subtask.
- **🛠️ Manual epics** (top of the view "Tasks", right above "⛵ Managed epics", hidden when empty):
  the open epics that move only when you ask, with the same row. 🖐 "Manual" on the row of an epic moves it there; 🤖 "Automatic"
  moves it back. Neither button starts a session. A paused manual epic is in the filter "Paused" only.
- **＋ New task** (at the top, next to "New epic"): title, PR link, source link, repo and notes.
  Every field is optional, one is enough. "Create the task" creates a task of origin `operator`,
  assigned to the arbiter of the registry: in review at once with a PR link, proposed without one.
  The notes go into its history. No agent starts: the arbiter completes the task (summary, facts,
  expected result, limits, complexity) at its next pass. The task then behaves as any other: you
  can pause it, approve it or reject it. A PR that a task already carries is refused, and the form
  offers "Open task <id>".
- **＋ New epic** (at the top): title, a link to a document (optional) and raw notes (what you
  do not want to write in the document). "Create and launch a skipper" creates the epic manual and in
  preparation (`proposed`), keeps the notes in its history and launches a skipper at once: a
  preliminary study. After it, the engine launches nothing for the epic (see Manual epic).
  The skipper picks the emoji of the epic; until then, the epic carries the neutral icon 🎖️. The
  board refuses its questions on a manual epic: it writes what it needs in the history of the
  epic. The questions of the skipper of an automatic epic arrive in "Decisions to make", with ⛵
  and the emoji of the epic. Your answer launches nothing: the next skipper reads it.
- **Board**: state, agent, complexity (the tooltip says why), description, progress, PR. Next to the
  PR, a mark gives the verdict of the last review of the PR (see Review of a PR): ✅ ok, ⚠️ gaps,
  ⏳ running, ❔ failed; the tooltip gives the verdict, the short sha and the reason, and "stale"
  when the PR has a newer commit than the reviewed one. The modal repeats the mark, the verdict, the
  reason and the sha, and the verdict enters the history with the full answer. 🔒 marks a task locked by an agent (`csb lock`), with its author and its
  time: a lock on its id, or on its PR whatever the spelling. The filter "State" above
  the board has three choices, each with its count: "Active" (default: proposed, ready, in
  progress, in review), "Paused" and "Closed". "Closed" shows the merged and ignored tasks, epics
  included, the most recently updated first. "Paused" shows the paused tasks and epics, with the
  pause date. No choice shows a subtask of an epic: it is in the kanban of its epic. The choice
  stays the same during the session of the browser tab. The page updates by
  itself.
- **PRs** (view "PRs"): every open PR that the PR watch reads, once, in an epic or not, with a task or
  not. "Ready to merge" comes first, then "Blocked" (conflict, failed
  checks, changes requested by a person, unresolved thread, or a review with gaps, and no agent expected
  on the PR: it moves only if you act), then "Drafts to read"; in a group, the PR that waits for the
  longest comes first. The number of the view counts these three groups. An icon starts each title. "In the pipeline"
  comes last and is folded, with its count: a click on its line shows its rows (checks or review at work, a review to come on the last commit, or any agent expected on the PR,
  whatever its problems, a draft included). A row takes one line: the emoji of
  the epic (a click opens it), the number and the title of the PR (a link to GitHub), why the PR stands
  there, its button, the age of its last commit, and the code of the task (a click opens it), or "No linked task" for a PR made
  outside the board. A long title or reason ends with "…":
  its tooltip gives it in full. On a narrow window, the reasons go under the title. A normal
  state shows nothing: no "checks passed". "no crew review" means that no review of the board covers the
  PR of a task. "Group by: Epic" shows every PR under its epic, with its step in words.
  - **Colors**: red, the PR cannot go on (conflict, checks failed, no checks on the last commit, changes requested). Orange, something
    to answer (unresolved threads, gaps, review failed). Blue, a machine is at work or comes (checks,
    review, agent). Gray, no crew review.
  - **Age**: the full days since the PR watch first saw the last commit, in hours under one day
    ("5 h"), in minutes under one hour ("20 min"). Orange from 7 days: a PR left aside is riskier to merge.
    A push or a rebase makes it start again. The tooltip gives the date. The age changes neither the group nor the count.
  - **Agent expected**: a blue pill with the icon of the agent says "running" (its session handles an
    event of this PR or of its task, or a pawn holds the lock of the task) or "queued" (such an event
    waits). The tooltip names the agent and what holds the event, never a time. A scheduled pass gives no
    pill: it names no PR.
  - **👊**: on a blocked PR when its task has it. A click moves the PR to "In the pipeline", where the pill of
    the agent replaces the button.
  - **Ready for review**: on a draft to read. The first click asks "Confirm?", the second marks the
    draft as ready on GitHub. The row says "Asked" until the PR watch reads the change (2 minutes or so).
    When the command fails, the view shows the last line of its error and gives the button back. This is
    the only write of the page on GitHub: you merge there.
- **Strongest signals** (under the table, with the filter "Active": a preview of the next tasks): the strongest due signals and
  families (a family when it is due as a family) that no open task answers: what the arbiter may
  pick next. Weak, muted and backlog signals stay out. As many rows as `open_prs_max` (10 when it
  is not set), hidden when empty. A row, in columns that line up: strength, agent, title, days seen
  out of 7, state and the start of the last annotation, each on one line (a long text ends with
  "…", the tooltip gives it in full; the annotation hides on a narrow screen). "Ignore" at the end of
  a row mutes the signal or the family: the first click turns it into "Confirm?" for 3 s, the
  second mutes it, and the row leaves the zone. A click elsewhere on the row opens the "Signals" tab
  on this signal. The strength goes from 0 to 100: 40 for the days seen in the window, 60 for the
  rank of its intensity (its count per day seen) among the signals of its own source (the
  fingerprint up to its first `:`), so a source that counts by the thousand cannot take every
  place. A tie counts for half, and a signal alone in its source takes half of the rank. Each
  decline divides it: by 2 after one decline, by 3 after two. A signal back after the merge of its
  task (`persistent`) keeps its full strength.
- **Signals** (tab of "Agents"): what the agents saw in the last 14 days (`csb signal`). One row per
  signal: state, strength, agent, title and fingerprint, link, days seen out of 7 and out of 14,
  and a strip of the last 14 days (one filled cell per day seen, the tooltip gives the count). States: "due"
  (seen on 3 of the last 7 days, or a family of 5 fingerprints over 7 days: the rule comes from
  `config.json`, key `signals`), "weak", "backlog" (a debt count seen every day: never due, and its
  family neither), "task" (a linked task, with the `#id` link), "muted". A family of two signals or
  more makes one foldable row. "Ignore" mutes a signal or a family, with two clicks ("Confirm?"
  for 3 s): it stays counted, never due, and the sensor that notes it again is told to exclude it at
  its source; "Unignore" restores it in one click. ➕ creates the task (ready, with the
  investigation mark and the days seen in `Facts`), links it to the signal and starts its cloud
  pawn; a note says "Pawn started", or why no pawn started. When the linked task is closed (a fix
  that did not hold, a task sent back after a decline), it creates the follow-up task of that try.
  ⛵ creates an epic instead: a manual epic, proposed, as with "New epic", with the title of the
  signal, its key and its annotation in your notes, the signal linked to it, and the first pass of
  its skipper. Both are greyed when an open task or epic is linked. The header of the page shows the PR slots
  (`11 open PRs + 2 starting / 15`: "starting" counts the pawns without a PR yet, ⛔ when no slot is free) when `open_prs_max` is set. The modal of a follow-up task links its earlier try. A filter
  by state (due, weak, declined, task linked, muted, backlog, all) opens on "due"; "declined" shows
  the signals that the arbiter declined, with the date and the text of the decline ("declined 2×"
  from the second decline). A choice of
  order: strength (the default), last seen, first seen, days seen. 50 rows per page, a family
  counting as one, with "Previous", "page N of M" and "Next". The agent filter and the "Filter…"
  field apply too. The count of the tab is the total, as with the filter "all"; next to the filter,
  "37 of 412" gives the rows that pass. The page receives only the signals seen in the last 14
  days, and the tab says so: an older signal is listed by `csb signal list --all`.
  A signal or a family can carry an annotation (`csb signal annotate`): what the crew knows about
  it ("no public equivalent: do not check again", the workaround of a tool problem). Its first
  line shows under the title; a click unfolds the full text and its earlier versions. ✏️ edits it
  (a new version of author `board`; an empty text clears it).
- **Memory** (tab of "Agents"): what each agent knows that is tied to no task and no signal
  (`csb memory`). One row per entry: agent, key, first line, date, and "stale" (not written for 60
  days: the agent renews or removes it) or the expiry date. The agent filter and the "Filter…"
  field apply. A click on the first line unfolds the text and its earlier versions. ✏️ edits the
  entry (text and expiry), 🗑️ removes it (it stays in the history). Every edit is a new version of
  author `board`.
- **Events** (under the feed, in the "Activity & events" tab, whose count is the pending wake events): a timeline. On top, "Waiting": the
  events that wait for the tick, grouped by agent, with the time of the event (its date when it is
  not today), its kind, the agent
  (👅 "review" for a review that you asked), the task or the PR, and why the next tick would keep
  it, in words: "held: outside the active hours", "held: the agent is running", "held: interval",
  "held: lock on the PR", "held: reviews running", "held: checks running". A failed launch or a
  failed session shows its reason. A request of 👊 or 👅 carries ✕ to cancel it. An event
  "held: interval" carries ▶: the agent skips the interval once and runs at the next tick with all
  its events. An event "held: checks running" carries ▶ too: the next tick delivers the events of
  this PR without the end of its checks. ▶ launches nothing at the click and lifts only the hold
  that its row shows. The head says
  "Next tick: within 2 min", or that the tick timer is stopped (with the time of the last tick, and
  `csb-tick.timer` and `csb tick`). Below, one block per past tick that delivered or dropped an
  event, the newest first: what it woke (the session and the outcome of its pass) or dropped (the
  reason). Ticks that delivered and dropped nothing are not listed; the tab shows the 50 most recent past
  events (the oldest tick may be cut), within 7 days. The
  tab shows no countdown and no time of the future, except the date of a planned wake: a skipper
  that asked to come back shows in "Waiting" with "planned for <date>" and its reason. The agent
  filter applies.
- **Schedules** (tab of "Agents"): when each agent and each script runs (see Schedules). One row per
  schedule, the enabled ones first, the next run first: the target with its icon and the model that it names, the rule as cron
  and in words ("Monday to Friday, at 09:55, 11:55, …"), the next run, the last run with its result
  (`fired`, `kept`, `failed`; `skipped` on a run of a former version) and its detail, the reason. A switch enables or disables
  it, "Run now" fires it at once without changing its rule, "Remove" needs two clicks. A click on the
  row, or Enter on its target, opens a modal: change the cron, the date, the model or the reason, then "Save".
  The target is fixed: another target is another schedule. A new rule counts from the save, and a
  schedule from its enabling: a cron time that passed before fires nothing. A refusal shows in the modal,
  which keeps what you typed; Escape, "✕" and a click outside write nothing. The form at
  the bottom adds one: the kind (only a kind that has a name to choose), a name from the list (a job is a name of your config: the page
  never sends a command), a cron or a date, a model, a reason. A refusal of the board shows under the form.
  The choice of the model shows for a resident or a skipper, when `local/harness.json` has `models`. Its
  first value, "the one of the agent", keeps the model of the agent. The page sends a name, never an argument.
- **Modal** (click on a row): all the sections, the history, and the actions. Two tabs above the
  history: "History" (the default) and "Signals (N)", the signals linked to the task (strength,
  agent, title, link, days seen, strip of 14 days, state and annotation), or "No linked signal.":
  - "Ready" and "Reject" change the state; the note serves as the reason. ✅ Ready on a proposed
    task is the go-ahead, and you alone give it. The board then starts its cloud pawn at once, above
    the PR slots too; no pawn starts for a forbidden task, a task that already has a PR, a task
    under a lock, or when the launch fails (the note says why, and the task stays ready).
    `csb update <id> --state ready` does the same; `csb add --state ready` launches nothing. An agent that moves a proposed task to `ready`,
    `in-progress` or `in-review`, or launches its pawn, gets code 2. The captain draws `ready` tasks
    from the due signals and refuses proposed tasks; it asks you for a go-ahead with a question. 🚫 Reject asks for the
    reason first, in one click: duplicate, too complex (the value does not pay for the attention
    asked), too big (good idea, but several PRs), out of scope, wrong, no value, other. ✕ or Escape
    cancels. The reason enters the history and is used to measure refusals.
  - "⏸ Pause" puts the task (or the epic) on hold, with no time limit and no reason asked: "not
    now", not "no". No agent touches it; the board does not close its PR. "▶ Resume" puts it back in
    its previous state (proposed if it was rejected). When its signal comes back, 7 days or more
    after the pause, the captain asks whether to resume it.
  - "Add note" writes in the history. This is how you talk about a task: the captain reads your
    notes at each pass and acts (answer in the task, field, approval, relay to the skipper of an
    epic, question).
  - "Decisions to make": the open questions of the task, with the same buttons, and ✕ which
    withdraws a question without an answer (recorded in the history).
  - "To do": the open to-dos of the task, with the same line and buttons as in the "To do" zone
    ("Open", "✓ Done"). A paused task still shows its own questions and to-dos here.
  - Buttons by state of a task (not an epic):

    | State | Buttons |
    |---|---|
    | Proposed | ✅ Ready, 🚫 Reject (choice of the reason) |
    | Ready (approved) | 🚫 Reject, ⏸ Pause, ♟️ Cloud pawn |
    | In progress | ↩ Back to proposed (the pawn will open no PR: its lock ends), 🚫 Reject, ⏸ Pause |
    | In review | 🚫 Reject, ⏸ Pause, 👊 Unblock (queues a pass of the unblocker on this PR for the next tick), 👅 Reassess (queues a review pawn on the head sha of this PR for the next tick) |
    | Paused | ▶ Resume, 🚫 Reject |
    | Ignored (rejected) | ♻️ Propose again (back to proposed), ⏸ Pause |
    | Merged | none |

    👊 and 👅 start no session: they queue a request, the page says "Queued" (and says when the
    tick timer is stopped), and the button stays greyed with the tooltip "Queued: see the Activity & events
    tab" until the tick delivers it. 👊 waits for the interval of the unblocker and the active
    hours; its session receives the request with the other pending events of the unblocker, and
    limits itself to the PRs of the requests when it has nothing else. 👅 waits for the next tick of
    an active hour with a free review slot, then reviews the head sha, even when it has a verdict. A
    pawn on the PR, a running unblocker or a running review makes the request wait, never refuses
    it. ✕ in the "Activity & events" tab cancels a request.
  - History: one line per event, the most recent first; a click on the line shows the full text, a
    second click folds it. The filter "Operator and decisions" (default) keeps your notes and the
    decisions, answers, questions and state changes; "All" shows every event. The heading gives
    "shown of total", and the filter stays for the tab. "Detail" on an old health score (from before
    the review pawns) reads its full text. ✏️ edits a note that you wrote from the page (or the raw notes of an
    epic). The events of the agents and the state changes cannot be edited. Each `csb update` that
    changes a text field (plan, status, facts…) leaves an `edit` event ✍️ ("Status, Follow-up
    changed", under "All"): a click shows, for each field, the removed lines in red (`-`) and the
    added lines in green (`+`), with two lines of context.
- **Actions on the row**: each row of the board, and each epic of the two epics areas, carries the same
  buttons as the modal, as icons (those of its state; ⛵ ✅ 🖐 or 🤖 🏁 🚫 ⏸ ▶ ↩ for an epic: 🖐 sets
  an open epic manual, 🤖 sets it automatic again, 🏁 asks for a reason and requests the closing of the epic, ↩
  keeps a closing epic open, ▶ resumes a paused epic, ↩ reopens a closed epic), with the same
  rules. A closing epic shows the mark "🏁 closing since <date>". Hover a button for its name. A click on
  a button does not open the task.
- **Notifications**: 🔔, at the top, asks the browser for the permission to notify (never at load;
  the button disappears once the answer is given). After that, each new question, each new to-do
  and each new outage gives one notification, only once, even after a reload or in another tab; with more than three new items at once,
  one single notification sums them up. A click brings the page to the front and opens the
  task of the question. A tab of the board must stay open: there is no service worker and no push
  from the server.
- **Texts**: in all the text areas (note, free answer, notes of an epic), Ctrl+Enter (Cmd+Enter)
  sends. An image that you paste (screenshot) or drop goes to `uploads/` and its reference
  `![image](uploads/<name>)` is inserted at the cursor: png, jpeg, webp or gif, 10 MB at most. The
  page shows it as a clickable thumbnail. The local agents read it; a cloud pawn does not see it.
- **Modal of an epic**: its fields (source, expected, limits, follow-up), its questions, and the
  kanban of its subtasks: one column per state (Proposed, Ready, In progress, In review, Merged),
  then, folded, the rejected or paused subtasks. A card shows the title, the complexity, the PR and
  its verdict, the lock and the open questions, with the buttons of the row of a task. A click on the
  card opens the subtask; a button of the card changes its state and the card changes column. No
  drag and drop. On a narrow screen, the columns scroll horizontally. Actions: "Launch a skipper",
  "✅ Approve the plan" (epic in preparation), "🏁 Close the epic" or "↩ Keep open", abandon it,
  reopen it. The modal of a
  subtask shows "Epic <emoji> <title>": a click (or Enter) opens the modal of the epic; the approval and "Local agent" work as for any task.

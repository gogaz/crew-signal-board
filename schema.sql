-- Schema v20 of board.db: the full schema of a new database. Any change: a new migration in src/db.rs
-- (MIGRATIONS), SCHEMA_VERSION + 1, and this file brought to the same end state.

CREATE TABLE IF NOT EXISTS tasks (
  id                INTEGER PRIMARY KEY,
  fingerprint       TEXT NOT NULL UNIQUE,
  title             TEXT NOT NULL,
  state             TEXT NOT NULL DEFAULT 'proposed'
                    CHECK (state IN ('proposed', 'ready', 'in-progress', 'in-review', 'merged', 'ignored', 'paused')),
  investigation     INTEGER NOT NULL DEFAULT 0 CHECK (investigation IN (0, 1)),
  agent             TEXT NOT NULL,
  complexity        TEXT NOT NULL DEFAULT 'not-easy' CHECK (complexity IN ('easy', 'not-easy', 'forbidden')),
  complexity_icon   TEXT NOT NULL DEFAULT '',
  complexity_reason TEXT NOT NULL DEFAULT '',
  summary           TEXT NOT NULL DEFAULT '',
  status            TEXT NOT NULL DEFAULT '',
  pr_url            TEXT CHECK (pr_url IS NULL OR pr_url LIKE 'https://%' OR pr_url LIKE 'http://%'),
  source            TEXT NOT NULL DEFAULT '',
  facts             TEXT NOT NULL DEFAULT '',
  expected          TEXT NOT NULL DEFAULT '',
  limits            TEXT NOT NULL DEFAULT '',
  out_of_scope      TEXT NOT NULL DEFAULT '',
  ranking           TEXT NOT NULL DEFAULT '',
  follow_up         TEXT NOT NULL DEFAULT '',
  gh_issue          TEXT,
  created_at        TEXT NOT NULL,
  updated_at        TEXT NOT NULL,
  parent_id         INTEGER REFERENCES tasks (id),
  emoji             TEXT NOT NULL DEFAULT '',
  origin            TEXT NOT NULL DEFAULT '',
  paused_at         TEXT,
  paused_from       TEXT,
  closed_reason     TEXT NOT NULL DEFAULT '',
  repo              TEXT NOT NULL DEFAULT '',
  -- Skipper mode of an epic: `auto` (the engine launches its skipper and its pawns) or `manual`.
  skipper_mode      TEXT NOT NULL DEFAULT 'auto' CHECK (skipper_mode IN ('auto', 'manual')),
  -- Closed task that this task follows (`csb add --follows`): set at the creation only.
  follows           INTEGER REFERENCES tasks (id),
  -- Date the operator asked to close an epic (`csb epic close`): NULL outside the closing phase.
  closing_at        TEXT
);

CREATE INDEX IF NOT EXISTS tasks_parent ON tasks (parent_id);
-- One follow-up per task: the tries form a chain.
CREATE UNIQUE INDEX IF NOT EXISTS tasks_follows ON tasks (follows) WHERE follows IS NOT NULL;

CREATE TABLE IF NOT EXISTS events (
  id         INTEGER PRIMARY KEY,
  task_id    INTEGER NOT NULL REFERENCES tasks (id) ON DELETE CASCADE,
  at         TEXT NOT NULL,
  author     TEXT NOT NULL DEFAULT '',
  kind       TEXT NOT NULL DEFAULT 'note',
  body       TEXT NOT NULL,
  source_ref TEXT,
  -- `edit` event: JSON object, column → old value of each changed field. NULL otherwise.
  before     TEXT,
  UNIQUE (task_id, source_ref)
);

CREATE INDEX IF NOT EXISTS events_task_at ON events (task_id, at);

CREATE TABLE IF NOT EXISTS outages (
  id           INTEGER PRIMARY KEY,
  tool         TEXT NOT NULL,
  problem      TEXT NOT NULL,
  action       TEXT NOT NULL,
  reporters    TEXT NOT NULL DEFAULT '',
  reports      INTEGER NOT NULL DEFAULT 1,
  first_seen   TEXT NOT NULL,
  last_seen    TEXT NOT NULL,
  resolved_at  TEXT,
  resolved_by  TEXT,
  resolve_note TEXT NOT NULL DEFAULT '',
  session_id   TEXT
);

CREATE UNIQUE INDEX IF NOT EXISTS outages_open_tool ON outages (tool) WHERE resolved_at IS NULL;

CREATE TABLE IF NOT EXISTS locks (
  key        TEXT PRIMARY KEY,
  author     TEXT NOT NULL,
  at         TEXT NOT NULL,
  expires_at TEXT NOT NULL,
  note       TEXT NOT NULL DEFAULT ''
);

CREATE TABLE IF NOT EXISTS passes (
  id        INTEGER PRIMARY KEY,
  agent     TEXT NOT NULL,
  at        TEXT NOT NULL,
  summary   TEXT NOT NULL,
  session   TEXT,
  outcome   TEXT CHECK (outcome IN ('work', 'quiet', 'silent', 'failed')),
  -- 1: the engine ended the pass `failed` with no published pass (wakes delivered again).
  engine_failed INTEGER NOT NULL DEFAULT 0
);

CREATE UNIQUE INDEX IF NOT EXISTS passes_session ON passes (session) WHERE session IS NOT NULL;
CREATE INDEX IF NOT EXISTS passes_at ON passes (at);

CREATE TABLE IF NOT EXISTS questions (
  id            INTEGER PRIMARY KEY,
  task_id       INTEGER REFERENCES tasks (id) ON DELETE CASCADE,
  ref_url       TEXT CHECK (ref_url IS NULL OR ref_url LIKE 'https://%' OR ref_url LIKE 'http://%'),
  author        TEXT NOT NULL,
  question      TEXT NOT NULL,
  options       TEXT NOT NULL DEFAULT '[]',
  recommended   INTEGER,
  state         TEXT NOT NULL DEFAULT 'open'
                CHECK (state IN ('open', 'answered', 'handled', 'withdrawn')),
  asked_at      TEXT NOT NULL,
  answer        TEXT,
  answer_option INTEGER,
  answered_by   TEXT,
  answered_at   TEXT,
  handled_by    TEXT,
  handled_at    TEXT,
  todo_id       INTEGER REFERENCES todos (id),
  detail        TEXT NOT NULL DEFAULT '',
  signal        TEXT,
  CHECK (task_id IS NOT NULL OR ref_url IS NOT NULL OR signal IS NOT NULL)
);

CREATE INDEX IF NOT EXISTS questions_state ON questions (state);

-- Action of the operator outside the board (kind send or do, checked by the code), on a task, on
-- a URL, or on neither (`--no-task`).
CREATE TABLE IF NOT EXISTS todos (
  id           INTEGER PRIMARY KEY,
  task_id      INTEGER REFERENCES tasks (id) ON DELETE CASCADE,
  ref_url      TEXT CHECK (ref_url IS NULL OR ref_url LIKE 'https://%' OR ref_url LIKE 'http://%'),
  author       TEXT NOT NULL,
  kind         TEXT NOT NULL,
  title        TEXT NOT NULL,
  target       TEXT NOT NULL DEFAULT '',
  body         TEXT NOT NULL,
  wants_result INTEGER NOT NULL DEFAULT 0 CHECK (wants_result IN (0, 1)),
  state        TEXT NOT NULL DEFAULT 'open',
  created_at   TEXT NOT NULL,
  result       TEXT NOT NULL DEFAULT '',
  closed_by    TEXT,
  closed_at    TEXT
);

CREATE INDEX IF NOT EXISTS todos_state ON todos (state);

CREATE TABLE IF NOT EXISTS health (
  id     INTEGER PRIMARY KEY,
  pr_url TEXT NOT NULL CHECK (pr_url LIKE 'https://%' OR pr_url LIKE 'http://%'),
  sha    TEXT NOT NULL,
  score  INTEGER NOT NULL CHECK (score BETWEEN 1 AND 5),
  reason TEXT NOT NULL,
  detail TEXT NOT NULL DEFAULT '',
  author TEXT NOT NULL,
  at     TEXT NOT NULL,
  UNIQUE (pr_url, sha)
);

CREATE INDEX IF NOT EXISTS health_url_at ON health (pr_url, at);

CREATE TABLE IF NOT EXISTS health_closed (
  pr_url TEXT PRIMARY KEY,
  reason TEXT NOT NULL CHECK (reason IN ('merged', 'closed')),
  author TEXT NOT NULL,
  at     TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS signals (
  id          INTEGER PRIMARY KEY,
  fingerprint TEXT NOT NULL UNIQUE,
  agent       TEXT NOT NULL,
  title       TEXT NOT NULL,
  ref_url     TEXT CHECK (ref_url IS NULL OR ref_url LIKE 'https://%' OR ref_url LIKE 'http://%'),
  family      TEXT NOT NULL DEFAULT '',
  first_day   TEXT NOT NULL,
  last_day    TEXT NOT NULL,
  task_id     INTEGER REFERENCES tasks (id) ON DELETE SET NULL,
  muted_at    TEXT,
  muted_by    TEXT,
  backlog     INTEGER NOT NULL DEFAULT 0 CHECK (backlog IN (0, 1))
);

CREATE INDEX IF NOT EXISTS signals_family ON signals (family);

CREATE TABLE IF NOT EXISTS signal_days (
  signal_id INTEGER NOT NULL REFERENCES signals (id) ON DELETE CASCADE,
  day       TEXT NOT NULL,
  count     INTEGER NOT NULL CHECK (count >= 1),
  PRIMARY KEY (signal_id, day)
);

CREATE TABLE IF NOT EXISTS signal_families (
  family   TEXT PRIMARY KEY,
  muted_at TEXT NOT NULL,
  muted_by TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS collect_runs (
  id             INTEGER PRIMARY KEY,
  source         TEXT NOT NULL,
  at             TEXT NOT NULL,
  duration_ms    INTEGER NOT NULL DEFAULT 0 CHECK (duration_ms >= 0),
  seen_count     INTEGER NOT NULL DEFAULT 0 CHECK (seen_count >= 0),
  new_count      INTEGER NOT NULL DEFAULT 0 CHECK (new_count >= 0),
  due_count      INTEGER NOT NULL DEFAULT 0 CHECK (due_count >= 0),
  rejected_count INTEGER NOT NULL DEFAULT 0 CHECK (rejected_count >= 0),
  exit_code      INTEGER,
  error          TEXT NOT NULL DEFAULT '',
  agent          TEXT,
  session        TEXT
);

CREATE INDEX IF NOT EXISTS collect_runs_source_at ON collect_runs (source, at);

CREATE TABLE IF NOT EXISTS outcomes (
  id          INTEGER PRIMARY KEY,
  task_id     INTEGER NOT NULL REFERENCES tasks (id) ON DELETE CASCADE,
  merged_at   TEXT NOT NULL,
  rule        TEXT NOT NULL,
  fingerprint TEXT NOT NULL DEFAULT '',
  result      TEXT NOT NULL,
  result_at   TEXT NOT NULL,
  detail      TEXT NOT NULL DEFAULT '',
  UNIQUE (task_id, merged_at)
);

CREATE INDEX IF NOT EXISTS outcomes_result ON outcomes (result);

-- Annotation of a signal (fingerprint) or of a family (key): one row per version, the most
-- recent is the current one; an empty body clears it. Never updated nor deleted.
CREATE TABLE IF NOT EXISTS signal_annotations (
  id     INTEGER PRIMARY KEY,
  key    TEXT NOT NULL,
  body   TEXT NOT NULL,
  author TEXT NOT NULL,
  at     TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS signal_annotations_key_at ON signal_annotations (key, at);

-- Decline of a signal (fingerprint) or of a family (key): the date of the last "not now". Only the
-- days after it count for the due rule. The text of the decline is an annotation. `count` is the
-- number of declines of the key: each one divides the strength.
CREATE TABLE IF NOT EXISTS signal_declines (
  key    TEXT PRIMARY KEY,
  at     TEXT NOT NULL,
  author TEXT NOT NULL,
  count  INTEGER NOT NULL DEFAULT 1
);

-- Memory of an agent: one row per version of the entry (agent, key), the most recent is the
-- current one; an empty body removes it. Never updated nor deleted.
CREATE TABLE IF NOT EXISTS memory (
  id         INTEGER PRIMARY KEY,
  agent      TEXT NOT NULL,
  key        TEXT NOT NULL,
  body       TEXT NOT NULL,
  author     TEXT NOT NULL,
  at         TEXT NOT NULL,
  expires_at TEXT
);

CREATE INDEX IF NOT EXISTS memory_agent_key_at ON memory (agent, key, at);

-- Snapshot of the PRs of the operator read by the PR watch (`csb tick`): one row per PR key.
-- Left out of the backup, like the locks: the next watch fills it again. `title`: on the forge.
-- `review`: opinions of people. `open_threads`: unresolved. `merged_at`: date of the merge on the forge.
CREATE TABLE IF NOT EXISTS prs (
  pr_key          TEXT PRIMARY KEY,
  repo            TEXT NOT NULL,
  branch          TEXT NOT NULL,
  sha             TEXT NOT NULL,
  state           TEXT NOT NULL CHECK (state IN ('open', 'merged', 'closed')),
  draft           INTEGER NOT NULL CHECK (draft IN (0, 1)),
  checks          TEXT NOT NULL CHECK (checks IN ('none', 'pending', 'passed', 'failed')),
  conflict        INTEGER NOT NULL CHECK (conflict IN (0, 1)),
  comments        INTEGER NOT NULL,
  reviews         INTEGER NOT NULL,
  threads         INTEGER NOT NULL,
  thread_comments INTEGER NOT NULL,
  seen_at         TEXT NOT NULL,
  -- When the watch first read this head sha. Empty for a row from before v10: old enough.
  sha_at          TEXT NOT NULL DEFAULT '',
  title           TEXT NOT NULL DEFAULT '',
  review          TEXT NOT NULL DEFAULT 'none'
                  CHECK (review IN ('none', 'approved', 'changes_requested')),
  open_threads    INTEGER NOT NULL DEFAULT 0,
  merged_at       TEXT
);

-- Wake events: one row per event and per woken agent (resident id, skipper-<id>, or the role review).
-- Left out of the backup, like the locks. `tick_at`: start of the tick that delivered or dropped the
-- wake (the wakes of one tick form its bulk). `reason`: why it was dropped, or the last failure of a
-- pending wake (launch or session); engine text, 240 characters at most.
CREATE TABLE IF NOT EXISTS wakes (
  id           INTEGER PRIMARY KEY,
  agent        TEXT NOT NULL,
  kind         TEXT NOT NULL,
  task_id      INTEGER REFERENCES tasks (id) ON DELETE CASCADE,
  ref_url      TEXT,
  at           TEXT NOT NULL,
  state        TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'delivered', 'dropped')),
  session      TEXT,
  delivered_at TEXT,
  -- Deliveries to a session that the engine ended `failed`: dropped at 2.
  attempts     INTEGER NOT NULL DEFAULT 0,
  tick_at      TEXT,
  reason       TEXT NOT NULL DEFAULT '',
  -- Schedule that recorded a `scheduled` wake: one pending wake per schedule. NULL otherwise.
  schedule_id  INTEGER,
  -- 1: the operator lifted the interval of the agent until its next session.
  skip_interval INTEGER NOT NULL DEFAULT 0,
  -- 1: the operator lifted the wait of this wake for the checks of its PR.
  skip_checks  INTEGER NOT NULL DEFAULT 0,
  -- Model that the schedule of a `scheduled` wake names. NULL otherwise.
  model        TEXT
);

CREATE INDEX IF NOT EXISTS wakes_pending ON wakes (agent) WHERE state = 'pending';

-- Report of a pawn: one row per launch, read from the log (local) or by the report argv (cloud).
CREATE TABLE IF NOT EXISTS pawn_reports (
  id        INTEGER PRIMARY KEY,
  task_id   INTEGER NOT NULL REFERENCES tasks (id) ON DELETE CASCADE,
  launch_id INTEGER NOT NULL UNIQUE REFERENCES events (id) ON DELETE CASCADE,
  session   TEXT NOT NULL,
  reads     INTEGER NOT NULL DEFAULT 0,
  last_read TEXT,
  outcome   TEXT CHECK (outcome IN ('pr', 'blocked', 'replan', 'drop', 'silent', 'unknown')),
  event_id  INTEGER REFERENCES events (id) ON DELETE SET NULL
);

-- Review of a PR at one head sha by a review pawn. The row is created at the launch: the unique
-- key is the "once per sha" guard. A row without a verdict and with a session is running; without
-- a session it waits for its next attempt.
CREATE TABLE IF NOT EXISTS reviews (
  id          INTEGER PRIMARY KEY,
  pr_key      TEXT NOT NULL,
  sha         TEXT NOT NULL,
  task_id     INTEGER REFERENCES tasks (id) ON DELETE SET NULL,
  session     TEXT,
  attempts    INTEGER NOT NULL DEFAULT 1,
  launched_at TEXT NOT NULL,
  ended_at    TEXT,
  verdict     TEXT CHECK (verdict IN ('ok', 'gaps', 'failed')),
  reason      TEXT NOT NULL DEFAULT '',
  detail      TEXT NOT NULL DEFAULT '',
  UNIQUE (pr_key, sha)
);

-- Schedules: a target fired by the tick at a time rule. Exactly one of `cron` (5 fields, local
-- time) and `at` (one date, UTC; the schedule is deleted after it fires). `last_fired_at`: date
-- of the last firing, also the start of the window of the next check. `reason`: data of the
-- operator or of a skipper, 500 characters at most; never in a prompt. `model`: a name of `models`
-- of the harness for the runs of a resident or a skipper; NULL: the model of the agent.
CREATE TABLE IF NOT EXISTS schedules (
  id            INTEGER PRIMARY KEY,
  target_kind   TEXT NOT NULL CHECK (target_kind IN ('resident', 'skipper', 'collector', 'job')),
  target        TEXT NOT NULL,
  cron          TEXT,
  at            TEXT,
  enabled       INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
  reason        TEXT NOT NULL DEFAULT '',
  author        TEXT NOT NULL,
  created_at    TEXT NOT NULL,
  last_fired_at TEXT,
  last_result   TEXT CHECK (last_result IN ('fired', 'kept', 'failed', 'skipped')),
  last_detail   TEXT NOT NULL DEFAULT '',
  start_at      TEXT,
  model         TEXT,
  CHECK ((cron IS NULL) <> (at IS NULL))
);

PRAGMA user_version = 21;

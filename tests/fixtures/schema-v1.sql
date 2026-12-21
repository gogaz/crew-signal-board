-- Schema v1 of board.db, kept as it was: the migration tests of src/db.rs start from it. Never edit.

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
  repo              TEXT NOT NULL DEFAULT ''
);

CREATE INDEX IF NOT EXISTS tasks_parent ON tasks (parent_id);

CREATE TABLE IF NOT EXISTS events (
  id         INTEGER PRIMARY KEY,
  task_id    INTEGER NOT NULL REFERENCES tasks (id) ON DELETE CASCADE,
  at         TEXT NOT NULL,
  author     TEXT NOT NULL DEFAULT '',
  kind       TEXT NOT NULL DEFAULT 'note',
  body       TEXT NOT NULL,
  source_ref TEXT,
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
  attention INTEGER NOT NULL DEFAULT 0 CHECK (attention IN (0, 1))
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
  CHECK (task_id IS NOT NULL OR ref_url IS NOT NULL)
);

CREATE INDEX IF NOT EXISTS questions_state ON questions (state);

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

PRAGMA user_version = 1;

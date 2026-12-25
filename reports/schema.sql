CREATE TABLE IF NOT EXISTS reports (
  id TEXT PRIMARY KEY,
  key TEXT NOT NULL UNIQUE, -- made by the sender, so one sent twice is stored once
  at TEXT NOT NULL,
  title TEXT NOT NULL,
  category TEXT NOT NULL,
  description TEXT NOT NULL,
  steps TEXT NOT NULL,
  expected TEXT NOT NULL,
  actual TEXT NOT NULL,
  frequency TEXT NOT NULL,
  version TEXT NOT NULL,
  build TEXT NOT NULL,
  os TEXT NOT NULL,
  runner TEXT NOT NULL,
  error TEXT NOT NULL,
  fingerprint TEXT NOT NULL, -- the same for the same error; empty without one
  status TEXT NOT NULL DEFAULT 'new',
  fix TEXT NOT NULL DEFAULT '',
  fixed_in TEXT NOT NULL DEFAULT '',
  size INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS reports_at ON reports (at);
CREATE INDEX IF NOT EXISTS reports_fingerprint ON reports (fingerprint);

-- The diagnostic files of a report: {"name": "text"} as gzip. Apart, so a list never reads them.
CREATE TABLE IF NOT EXISTS bundles (id TEXT PRIMARY KEY, files BLOB NOT NULL);

CREATE TABLE IF NOT EXISTS notes (id TEXT NOT NULL, at TEXT NOT NULL, text TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS notes_id ON notes (id);

-- What the developer and the sender of a report write to each other. The sender shows the report's key.
CREATE TABLE IF NOT EXISTS messages (
  n INTEGER PRIMARY KEY AUTOINCREMENT,
  id TEXT NOT NULL,
  at TEXT NOT NULL,
  dev INTEGER NOT NULL, -- 1 from the developer, 0 from the sender
  text TEXT NOT NULL,
  seen TEXT NOT NULL DEFAULT '' -- when the other side opened it
);
CREATE INDEX IF NOT EXISTS messages_id ON messages (id);

-- The messages that ask to open a closed report again; the message holds the reason.
CREATE TABLE IF NOT EXISTS reopens (
  n INTEGER PRIMARY KEY, -- the message
  id TEXT NOT NULL,
  done INTEGER NOT NULL DEFAULT 0 -- 1 once the developer answered or changed the status
);
CREATE INDEX IF NOT EXISTS reopens_id ON reopens (id);

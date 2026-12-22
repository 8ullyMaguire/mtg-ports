CREATE TABLE IF NOT EXISTS meta (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS cards (
  name TEXT PRIMARY KEY,
  idx INTEGER NOT NULL,
  data_json TEXT NOT NULL,
  imported_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS ratings (
  name TEXT NOT NULL,
  color TEXT NOT NULL,
  gih_wr REAL NOT NULL,
  alsa REAL NOT NULL,
  iwd REAL NOT NULL,
  game_count INTEGER NOT NULL,
  source TEXT NOT NULL DEFAULT 'fixture',
  PRIMARY KEY (name, color)
);

CREATE TABLE IF NOT EXISTS picks (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  draft_id TEXT NOT NULL,
  pack_number INTEGER NOT NULL,
  pick_number INTEGER NOT NULL,
  offered_json TEXT NOT NULL,
  picked TEXT NOT NULL,
  pool_json TEXT NOT NULL,
  won REAL NOT NULL,
  rank TEXT NOT NULL,
  user_win_rate_bucket REAL,
  date TEXT NOT NULL,
  source TEXT NOT NULL,
  importance REAL,
  UNIQUE (draft_id, pack_number, pick_number)
);

CREATE TABLE IF NOT EXISTS decks (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  draft_id TEXT NOT NULL UNIQUE,
  deck_json TEXT NOT NULL,
  sideboard_json TEXT NOT NULL,
  source TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS models (
  name TEXT PRIMARY KEY,
  kind TEXT NOT NULL,
  weights_json TEXT NOT NULL,
  metrics_json TEXT NOT NULL,
  metadata_json TEXT NOT NULL,
  trained_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS imports (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  kind TEXT NOT NULL,
  source TEXT NOT NULL,
  sha256 TEXT NOT NULL,
  bytes INTEGER NOT NULL,
  rows INTEGER NOT NULL,
  summary_json TEXT NOT NULL,
  imported_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS dataset_rows (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  kind TEXT NOT NULL,
  source TEXT NOT NULL,
  sha256 TEXT NOT NULL,
  rows_count INTEGER NOT NULL,
  summary_json TEXT NOT NULL,
  imported_at TEXT NOT NULL DEFAULT (datetime('now'))
);

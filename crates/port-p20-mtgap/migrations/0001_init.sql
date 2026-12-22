CREATE TABLE IF NOT EXISTS imports (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  kind TEXT NOT NULL,
  source TEXT NOT NULL,
  sha256 TEXT NOT NULL,
  bytes INTEGER NOT NULL,
  records INTEGER NOT NULL,
  summary_json TEXT NOT NULL,
  imported_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS collection_cards (
  grp_id INTEGER PRIMARY KEY,
  qty INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS wildcards (
  kind TEXT PRIMARY KEY,
  qty INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS boosters (
  set_code TEXT PRIMARY KEY,
  count INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS vault_state (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  progress REAL NOT NULL
);

CREATE TABLE IF NOT EXISTS decks (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  main_json TEXT NOT NULL,
  sideboard_json TEXT NOT NULL,
  source TEXT NOT NULL,
  updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS matches (
  match_id TEXT PRIMARY KEY,
  winning_team INTEGER NOT NULL,
  event_id TEXT,
  source TEXT NOT NULL,
  imported_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS grp_map (
  grp_id INTEGER PRIMARY KEY,
  name TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS card_catalog (
  grp_id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  rarity TEXT,
  set_code TEXT,
  mana_value REAL
);

CREATE TABLE IF NOT EXISTS sources (
  name TEXT PRIMARY KEY,
  enabled INTEGER NOT NULL CHECK(enabled IN (0, 1)),
  reason TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS meta (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS card_snapshots (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  version TEXT NOT NULL,
  source TEXT NOT NULL,
  sha256 TEXT NOT NULL UNIQUE,
  card_count INTEGER NOT NULL,
  raw_json TEXT NOT NULL,
  imported_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS cards (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  snapshot_id INTEGER NOT NULL REFERENCES card_snapshots(id) ON DELETE CASCADE,
  scryfall_id TEXT NOT NULL,
  oracle_id TEXT NOT NULL,
  name TEXT NOT NULL,
  name_lower TEXT NOT NULL,
  set_code TEXT NOT NULL,
  collector_number TEXT NOT NULL,
  released_at TEXT NOT NULL DEFAULT '',
  card_json TEXT NOT NULL,
  UNIQUE(scryfall_id)
);

CREATE INDEX IF NOT EXISTS idx_cards_name ON cards(name_lower);
CREATE INDEX IF NOT EXISTS idx_cards_set_col ON cards(set_code, collector_number);
CREATE INDEX IF NOT EXISTS idx_cards_oracle ON cards(oracle_id);

CREATE TABLE IF NOT EXISTS decklists (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  kind TEXT NOT NULL CHECK(kind IN ('regular', 'extended')),
  sha256 TEXT NOT NULL UNIQUE,
  decklist_id TEXT NOT NULL UNIQUE,
  text TEXT NOT NULL,
  created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS decks (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  slug TEXT NOT NULL UNIQUE,
  name TEXT NOT NULL,
  author TEXT NOT NULL DEFAULT '',
  format TEXT NOT NULL DEFAULT '',
  archetype TEXT NOT NULL DEFAULT '',
  color TEXT NOT NULL DEFAULT '',
  main_count INTEGER NOT NULL DEFAULT 0,
  side_count INTEGER NOT NULL DEFAULT 0,
  theme TEXT,
  url TEXT,
  date TEXT,
  source TEXT NOT NULL,
  source_sha256 TEXT NOT NULL UNIQUE,
  regular_sha256 TEXT NOT NULL,
  extended_sha256 TEXT NOT NULL,
  raw_decklist TEXT NOT NULL,
  normalized_json TEXT NOT NULL,
  imported_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_decks_format ON decks(format);
CREATE INDEX IF NOT EXISTS idx_decks_archetype ON decks(archetype);
CREATE INDEX IF NOT EXISTS idx_decks_source_sha ON decks(source_sha256);

CREATE TABLE IF NOT EXISTS imports (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  kind TEXT NOT NULL,
  source TEXT NOT NULL,
  sha256 TEXT NOT NULL UNIQUE,
  bytes INTEGER NOT NULL,
  created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

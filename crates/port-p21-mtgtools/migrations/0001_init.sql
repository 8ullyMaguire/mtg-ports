CREATE TABLE IF NOT EXISTS sets (
  code TEXT PRIMARY KEY,
  id TEXT NOT NULL,
  name TEXT NOT NULL,
  set_type TEXT NOT NULL DEFAULT '',
  block TEXT NOT NULL DEFAULT '',
  card_count INTEGER NOT NULL DEFAULT 0,
  released_at TEXT NOT NULL DEFAULT '',
  source TEXT NOT NULL,
  content_hash TEXT NOT NULL,
  imported_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS cards (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  set_code TEXT NOT NULL,
  set_name TEXT NOT NULL DEFAULT '',
  collector_number TEXT NOT NULL DEFAULT '',
  rarity TEXT NOT NULL DEFAULT '',
  mana_cost TEXT,
  cmc REAL,
  type_line TEXT NOT NULL DEFAULT '',
  oracle_text TEXT NOT NULL DEFAULT '',
  colors_json TEXT,
  color_identity_json TEXT,
  power TEXT,
  toughness TEXT,
  loyalty TEXT,
  power_num REAL,
  toughness_num REAL,
  loyalty_num REAL,
  layout TEXT NOT NULL DEFAULT 'normal',
  card_faces_json TEXT,
  image_uris_json TEXT,
  source TEXT NOT NULL,
  content_hash TEXT NOT NULL,
  imported_at TEXT NOT NULL DEFAULT (datetime('now')),
  FOREIGN KEY (set_code) REFERENCES sets(code)
);

CREATE INDEX IF NOT EXISTS idx_cards_name ON cards(name COLLATE NOCASE);
CREATE INDEX IF NOT EXISTS idx_cards_set ON cards(set_code);
CREATE INDEX IF NOT EXISTS idx_cards_rarity ON cards(rarity);

CREATE TABLE IF NOT EXISTS saved_lists (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  kind TEXT NOT NULL CHECK (kind IN ('list','deck')),
  name TEXT NOT NULL,
  cards_json TEXT NOT NULL,
  sideboard_json TEXT NOT NULL,
  card_count INTEGER NOT NULL DEFAULT 0,
  unique_cards INTEGER NOT NULL DEFAULT 0,
  content_hash TEXT NOT NULL,
  source TEXT NOT NULL DEFAULT 'user',
  sha256 TEXT NOT NULL,
  created_at TEXT NOT NULL DEFAULT (datetime('now')),
  updated_at TEXT NOT NULL DEFAULT (datetime('now')),
  UNIQUE (kind, name)
);

CREATE TABLE IF NOT EXISTS cards (
  oracle_id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  name_folded TEXT NOT NULL,
  mana_cost TEXT NOT NULL,
  mana_value REAL NOT NULL,
  colors TEXT NOT NULL,
  color_identity TEXT NOT NULL,
  type_line TEXT NOT NULL,
  types TEXT NOT NULL,
  supertypes TEXT NOT NULL,
  subtypes TEXT NOT NULL,
  oracle_text TEXT NOT NULL,
  flavor_text TEXT NOT NULL,
  layout TEXT NOT NULL,
  power TEXT,
  toughness TEXT,
  loyalty TEXT,
  keywords TEXT NOT NULL,
  legalities_json TEXT NOT NULL,
  rulings_json TEXT NOT NULL,
  card_json TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_cards_name_folded ON cards(name_folded);

CREATE TABLE IF NOT EXISTS sets (
  code TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  released_at TEXT NOT NULL,
  set_type TEXT NOT NULL,
  block TEXT
);

CREATE TABLE IF NOT EXISTS printings (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  oracle_id TEXT NOT NULL REFERENCES cards(oracle_id) ON DELETE CASCADE,
  set_code TEXT NOT NULL REFERENCES sets(code),
  collector_number TEXT NOT NULL,
  rarity TEXT NOT NULL,
  artist TEXT NOT NULL,
  watermark TEXT,
  price_usd TEXT,
  price_usd_foil TEXT,
  price_eur TEXT,
  price_tix TEXT,
  UNIQUE(set_code, collector_number)
);

CREATE INDEX IF NOT EXISTS idx_printings_oracle ON printings(oracle_id);
CREATE INDEX IF NOT EXISTS idx_printings_set ON printings(set_code);

CREATE TABLE IF NOT EXISTS imports (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  version TEXT NOT NULL,
  source TEXT NOT NULL,
  sha256 TEXT NOT NULL,
  card_count INTEGER NOT NULL,
  set_count INTEGER NOT NULL,
  raw_json TEXT NOT NULL,
  imported_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE VIRTUAL TABLE IF NOT EXISTS cards_fts USING fts5(
  oracle_id UNINDEXED,
  name,
  type_line,
  oracle_text,
  flavor_text
);

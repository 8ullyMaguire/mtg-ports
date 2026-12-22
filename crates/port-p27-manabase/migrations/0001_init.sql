CREATE TABLE IF NOT EXISTS cards (
  name TEXT PRIMARY KEY,
  name_lower TEXT NOT NULL UNIQUE,
  mana_cost_string TEXT NOT NULL,
  cmc REAL NOT NULL,
  card_json TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_cards_name_lower ON cards(name_lower);

CREATE TABLE IF NOT EXISTS card_snapshots (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  version TEXT NOT NULL,
  source TEXT NOT NULL,
  sha256 TEXT NOT NULL,
  card_count INTEGER NOT NULL,
  raw_json TEXT NOT NULL,
  imported_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS decks (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  name TEXT NOT NULL UNIQUE,
  deck_text TEXT NOT NULL,
  deck_sha256 TEXT NOT NULL,
  active INTEGER NOT NULL DEFAULT 1,
  created_at TEXT NOT NULL DEFAULT (datetime('now')),
  updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS deck_meta (
  deck_id INTEGER PRIMARY KEY REFERENCES decks(id) ON DELETE CASCADE,
  maxturns INTEGER NOT NULL DEFAULT 5,
  trials INTEGER NOT NULL DEFAULT 0,
  on_the_draw INTEGER NOT NULL DEFAULT 0,
  updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS result_totals (
  deck_id INTEGER NOT NULL REFERENCES decks(id) ON DELETE CASCADE,
  turn INTEGER NOT NULL,
  card TEXT NOT NULL,
  casts INTEGER NOT NULL DEFAULT 0,
  draws INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (deck_id, turn, card)
);

CREATE TABLE IF NOT EXISTS hand_totals (
  deck_id INTEGER NOT NULL REFERENCES decks(id) ON DELETE CASCADE,
  handsize INTEGER NOT NULL,
  kept INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (deck_id, handsize)
);

CREATE TABLE IF NOT EXISTS deck_archives (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  deck_name TEXT NOT NULL,
  deck_text TEXT NOT NULL,
  deck_sha256 TEXT NOT NULL,
  snapshot_json TEXT NOT NULL,
  archived_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS simulations (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  deck_id INTEGER,
  deck_name TEXT NOT NULL,
  deck_sha256 TEXT NOT NULL,
  trials INTEGER NOT NULL,
  maxturns INTEGER NOT NULL,
  on_the_draw INTEGER NOT NULL,
  seed TEXT NOT NULL,
  request_json TEXT NOT NULL,
  result_json TEXT NOT NULL,
  created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

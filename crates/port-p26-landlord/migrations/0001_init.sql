CREATE TABLE IF NOT EXISTS cards (
  name TEXT PRIMARY KEY,
  name_lower TEXT NOT NULL UNIQUE,
  mana_cost_string TEXT NOT NULL,
  kind TEXT NOT NULL,
  turn INTEGER NOT NULL,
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

CREATE TABLE IF NOT EXISTS simulations (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  code TEXT NOT NULL,
  code_sha256 TEXT NOT NULL,
  runs INTEGER NOT NULL,
  seed TEXT NOT NULL,
  on_the_play INTEGER NOT NULL,
  mulligan_down_to INTEGER NOT NULL,
  mulligan_on_lands_json TEXT NOT NULL,
  request_json TEXT NOT NULL,
  result_json TEXT NOT NULL,
  created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

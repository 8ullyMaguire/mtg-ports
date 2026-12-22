CREATE TABLE IF NOT EXISTS collections (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  format TEXT NOT NULL,
  source TEXT NOT NULL,
  sha256 TEXT NOT NULL,
  lines INTEGER NOT NULL,
  unique_cards INTEGER NOT NULL,
  total_copies INTEGER NOT NULL,
  counts_json TEXT NOT NULL,
  raw_text TEXT NOT NULL,
  imported_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS corpus_decks (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  commander TEXT,
  source TEXT NOT NULL,
  cards_json TEXT NOT NULL,
  content_hash TEXT NOT NULL,
  imported_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS corpus_cubes (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  visibility TEXT NOT NULL,
  source TEXT NOT NULL,
  cards_json TEXT NOT NULL,
  content_hash TEXT NOT NULL,
  imported_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS prices (
  card TEXT NOT NULL,
  set_code TEXT NOT NULL,
  price_cents INTEGER NOT NULL,
  PRIMARY KEY (card, set_code, price_cents)
);

CREATE TABLE IF NOT EXISTS cache_entries (
  source TEXT PRIMARY KEY,
  sha256 TEXT NOT NULL,
  bytes INTEGER NOT NULL,
  path TEXT NOT NULL,
  cached_at TEXT NOT NULL DEFAULT (datetime('now'))
);

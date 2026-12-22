CREATE TABLE IF NOT EXISTS names (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  name TEXT NOT NULL,
  normalized TEXT NOT NULL UNIQUE,
  source TEXT NOT NULL,
  sha256 TEXT NOT NULL,
  updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS printings (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  name TEXT NOT NULL,
  normalized TEXT NOT NULL,
  set_code TEXT NOT NULL,
  set_name TEXT NOT NULL,
  collector_number TEXT NOT NULL,
  rarity TEXT NOT NULL,
  mana_cost TEXT NOT NULL,
  mana_value REAL NOT NULL,
  colors_json TEXT NOT NULL,
  color_identity_json TEXT NOT NULL,
  type_line TEXT NOT NULL,
  oracle_text TEXT NOT NULL,
  keywords_json TEXT NOT NULL,
  price_usd REAL NOT NULL DEFAULT 0,
  source TEXT NOT NULL,
  UNIQUE(name, set_code, collector_number)
);

CREATE TABLE IF NOT EXISTS scans (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  seq INTEGER NOT NULL,
  file_path TEXT NOT NULL,
  file_sha256 TEXT,
  format TEXT,
  width INTEGER,
  height INTEGER,
  extracted_title TEXT,
  extracted_type_line TEXT,
  set_code TEXT,
  collector_number TEXT,
  rarity TEXT,
  matched_name TEXT,
  percentage REAL,
  verified_printing INTEGER,
  decision TEXT NOT NULL,
  error TEXT,
  duration_ms INTEGER NOT NULL DEFAULT 0,
  debug_json TEXT,
  logged_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
);

CREATE INDEX IF NOT EXISTS idx_scans_logged_at ON scans(logged_at);
CREATE INDEX IF NOT EXISTS idx_scans_seq ON scans(seq);

CREATE TABLE IF NOT EXISTS collection (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  card_name TEXT NOT NULL,
  card_set TEXT NOT NULL,
  quantity INTEGER NOT NULL,
  unit_value REAL NOT NULL DEFAULT 0,
  estimated_value REAL NOT NULL DEFAULT 0,
  updated_at TEXT NOT NULL DEFAULT (datetime('now')),
  UNIQUE(card_name, card_set)
);

CREATE TABLE IF NOT EXISTS needs_attention (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  file_path TEXT NOT NULL,
  image_sha256 TEXT NOT NULL,
  matched_name TEXT,
  set_code TEXT,
  collector_number TEXT,
  reason TEXT NOT NULL,
  logged_at TEXT NOT NULL DEFAULT (datetime('now')),
  UNIQUE(file_path, image_sha256, matched_name)
);

CREATE TABLE IF NOT EXISTS image_hashes (
  image_sha256 TEXT PRIMARY KEY,
  algorithm TEXT NOT NULL,
  hash_value TEXT NOT NULL,
  file_path TEXT,
  created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

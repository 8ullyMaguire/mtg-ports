CREATE TABLE IF NOT EXISTS catalog_snapshots (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  version TEXT NOT NULL,
  source TEXT NOT NULL,
  sha256 TEXT NOT NULL,
  mana_count INTEGER NOT NULL,
  mtg_font_count INTEGER NOT NULL,
  react_count INTEGER NOT NULL,
  raw_json TEXT NOT NULL,
  imported_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_catalog_snapshots_imported_at
  ON catalog_snapshots(imported_at);

CREATE TABLE IF NOT EXISTS symbols (
  source TEXT NOT NULL,
  class TEXT NOT NULL,
  label TEXT NOT NULL,
  category TEXT NOT NULL,
  content TEXT NOT NULL,
  codepoint TEXT NOT NULL,
  PRIMARY KEY (source, class)
);

CREATE INDEX IF NOT EXISTS idx_symbols_source ON symbols(source);
CREATE INDEX IF NOT EXISTS idx_symbols_category ON symbols(category);

CREATE TABLE IF NOT EXISTS react_symbols (
  group_name TEXT NOT NULL,
  class TEXT NOT NULL,
  label TEXT NOT NULL,
  ord INTEGER NOT NULL,
  PRIMARY KEY (group_name, class)
);

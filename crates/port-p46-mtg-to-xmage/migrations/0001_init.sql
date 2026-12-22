CREATE TABLE IF NOT EXISTS config (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL,
  updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS decks (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  source TEXT NOT NULL,
  username TEXT NOT NULL,
  deck_id TEXT NOT NULL,
  name TEXT NOT NULL,
  format TEXT NOT NULL,
  public_url TEXT,
  dck_content TEXT NOT NULL,
  card_count INTEGER NOT NULL DEFAULT 0,
  sha256 TEXT NOT NULL,
  origin TEXT NOT NULL DEFAULT 'fixture',
  problematic_count INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL DEFAULT (datetime('now')),
  UNIQUE(source, username, deck_id)
);

CREATE TABLE IF NOT EXISTS imports (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  source TEXT NOT NULL,
  kind TEXT NOT NULL,
  ref TEXT,
  sha256 TEXT NOT NULL,
  bytes INTEGER NOT NULL,
  deck_count INTEGER NOT NULL DEFAULT 0,
  card_count INTEGER NOT NULL DEFAULT 0,
  imported_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_decks_source_user ON decks(source, username);
CREATE INDEX IF NOT EXISTS idx_imports_imported_at ON imports(imported_at);

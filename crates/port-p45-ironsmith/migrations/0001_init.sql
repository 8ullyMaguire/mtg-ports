CREATE TABLE IF NOT EXISTS games (
  id TEXT PRIMARY KEY,
  seed INTEGER NOT NULL,
  turn INTEGER NOT NULL DEFAULT 1,
  state TEXT NOT NULL,
  created_at TEXT NOT NULL DEFAULT (datetime('now')),
  updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS lobbies (
  code TEXT PRIMARY KEY,
  host TEXT NOT NULL,
  format TEXT NOT NULL DEFAULT 'standard',
  public INTEGER NOT NULL DEFAULT 1,
  hide_ip INTEGER NOT NULL DEFAULT 0,
  state TEXT NOT NULL DEFAULT 'waiting',
  paused INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS lobby_players (
  lobby_code TEXT NOT NULL,
  name TEXT NOT NULL,
  seat INTEGER NOT NULL,
  identity TEXT NOT NULL,
  ready INTEGER NOT NULL DEFAULT 0,
  disconnected_at TEXT,
  PRIMARY KEY (lobby_code, name)
);

CREATE TABLE IF NOT EXISTS lobby_chat (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  lobby_code TEXT NOT NULL,
  sender TEXT NOT NULL,
  text TEXT NOT NULL,
  at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS settings (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL,
  updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS imports (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  kind TEXT NOT NULL,
  ref TEXT,
  sha256 TEXT NOT NULL,
  bytes INTEGER NOT NULL,
  imported_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS cards (
    name TEXT PRIMARY KEY,
    raw_json TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS format_definitions (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    file_name TEXT NOT NULL,
    sets_json TEXT NOT NULL,
    cards_json TEXT NOT NULL,
    banned_json TEXT NOT NULL,
    hash TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS formats (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    file_name TEXT NOT NULL,
    sets_json TEXT NOT NULL,
    cards_json TEXT NOT NULL,
    banned_json TEXT NOT NULL,
    source TEXT NOT NULL,
    hash TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS snapshots (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL,
    name TEXT NOT NULL,
    latest_set TEXT,
    hash TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS validations (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    format_id TEXT NOT NULL,
    deck_hash TEXT NOT NULL,
    legal INTEGER NOT NULL,
    issues_json TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS settings (
    key TEXT PRIMARY KEY,
    value_json TEXT NOT NULL
);

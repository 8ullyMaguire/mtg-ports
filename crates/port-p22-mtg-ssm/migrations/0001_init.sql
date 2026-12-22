CREATE TABLE IF NOT EXISTS sets (
    code TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    set_type TEXT NOT NULL,
    released_at TEXT,
    block TEXT,
    parent_set_code TEXT,
    card_count INTEGER NOT NULL,
    digital INTEGER NOT NULL,
    raw_json TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS cards (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    set_code TEXT NOT NULL,
    collector_number TEXT NOT NULL,
    layout TEXT NOT NULL,
    digital INTEGER NOT NULL,
    lang TEXT NOT NULL,
    artist TEXT,
    price_usd REAL,
    price_usd_foil REAL,
    raw_json TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS migrations (
    old_id TEXT PRIMARY KEY,
    strategy TEXT NOT NULL,
    new_id TEXT,
    raw_json TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS collections (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS collection_counts (
    collection_id INTEGER NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    scryfall_id TEXT NOT NULL,
    nonfoil INTEGER NOT NULL DEFAULT 0,
    foil INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (collection_id, scryfall_id)
);

CREATE TABLE IF NOT EXISTS imports (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL,
    source TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

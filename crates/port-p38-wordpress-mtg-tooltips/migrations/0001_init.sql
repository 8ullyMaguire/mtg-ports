CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS sets (
    code TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    released_at TEXT NOT NULL DEFAULT '',
    card_count INTEGER NOT NULL DEFAULT 0,
    raw_json TEXT NOT NULL DEFAULT '{}'
);

CREATE TABLE IF NOT EXISTS cards (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    name_lower TEXT NOT NULL,
    set_code TEXT,
    set_upper TEXT NOT NULL DEFAULT '',
    collector_number TEXT,
    number_norm TEXT NOT NULL DEFAULT '',
    type_line TEXT NOT NULL DEFAULT '',
    oracle_text TEXT NOT NULL DEFAULT '',
    mana_cost TEXT NOT NULL DEFAULT '',
    cmc REAL NOT NULL DEFAULT 0,
    image_uri TEXT,
    image_small TEXT,
    image_normal TEXT,
    image_large TEXT,
    raw_json TEXT NOT NULL DEFAULT '{}',
    origin TEXT NOT NULL DEFAULT 'embedded',
    card_sha256 TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE(name_lower, set_upper, number_norm)
);

CREATE INDEX IF NOT EXISTS idx_cards_name ON cards(name_lower);
CREATE INDEX IF NOT EXISTS idx_cards_set ON cards(set_upper);
CREATE INDEX IF NOT EXISTS idx_cards_number ON cards(number_norm);

CREATE TABLE IF NOT EXISTS settings (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    style INTEGER NOT NULL DEFAULT 0,
    deck_width INTEGER NOT NULL DEFAULT 510,
    font_size INTEGER NOT NULL DEFAULT 100,
    line_height INTEGER NOT NULL DEFAULT 140,
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS imports (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    inserted INTEGER NOT NULL DEFAULT 0,
    updated INTEGER NOT NULL DEFAULT 0,
    skipped INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

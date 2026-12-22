CREATE TABLE IF NOT EXISTS cards (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    mana_cost TEXT NOT NULL DEFAULT '',
    cmc INTEGER NOT NULL DEFAULT 0,
    type_line TEXT NOT NULL DEFAULT '',
    layout TEXT NOT NULL DEFAULT 'normal',
    colors TEXT NOT NULL DEFAULT '[]',
    color_identity TEXT NOT NULL DEFAULT '[]',
    types TEXT NOT NULL DEFAULT '[]',
    supertypes TEXT NOT NULL DEFAULT '[]',
    subtypes TEXT NOT NULL DEFAULT '[]',
    oracle_text TEXT NOT NULL DEFAULT '',
    flavor_text TEXT NOT NULL DEFAULT '',
    nameless_text TEXT NOT NULL DEFAULT '',
    reminderless_text TEXT NOT NULL DEFAULT '',
    power TEXT,
    toughness TEXT,
    rating REAL,
    image_name TEXT,
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS printings (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    card_id TEXT NOT NULL REFERENCES cards(id) ON DELETE CASCADE,
    multiverseid INTEGER NOT NULL,
    set_code TEXT NOT NULL,
    set_name TEXT NOT NULL,
    rarity TEXT NOT NULL,
    artist TEXT NOT NULL DEFAULT '',
    flavor TEXT,
    number TEXT NOT NULL DEFAULT '',
    low_price REAL,
    med_price REAL,
    hi_price REAL,
    foil_price REAL,
    mtgo_price REAL,
    mtgo_foil_price REAL,
    image_uri TEXT,
    store_link TEXT,
    mtgo_store_link TEXT,
    UNIQUE(card_id, multiverseid)
);

CREATE TABLE IF NOT EXISTS legalities (
    card_id TEXT NOT NULL REFERENCES cards(id) ON DELETE CASCADE,
    format TEXT NOT NULL,
    status TEXT NOT NULL,
    PRIMARY KEY (card_id, format)
);

CREATE TABLE IF NOT EXISTS rulings (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    card_id TEXT NOT NULL REFERENCES cards(id) ON DELETE CASCADE,
    ruling_date TEXT NOT NULL DEFAULT '',
    text TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS imports (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL,
    source TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    records INTEGER NOT NULL,
    imported_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS alerts (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE,
    query_json TEXT NOT NULL,
    max_price REAL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    last_checked_at TEXT
);

CREATE TABLE IF NOT EXISTS alert_matches (
    alert_id INTEGER NOT NULL REFERENCES alerts(id) ON DELETE CASCADE,
    card_id TEXT NOT NULL,
    first_seen_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (alert_id, card_id)
);

CREATE VIRTUAL TABLE IF NOT EXISTS cards_fts USING fts5(
    id UNINDEXED,
    name,
    oracle_text,
    type_line,
    flavor_text,
    nameless_text,
    tokenize = 'unicode61'
);

CREATE INDEX IF NOT EXISTS idx_printings_card ON printings(card_id);
CREATE INDEX IF NOT EXISTS idx_printings_set ON printings(set_code);
CREATE INDEX IF NOT EXISTS idx_legalities_card ON legalities(card_id);
CREATE INDEX IF NOT EXISTS idx_rulings_card ON rulings(card_id);

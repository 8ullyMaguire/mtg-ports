CREATE TABLE IF NOT EXISTS sources (
    name TEXT PRIMARY KEY,
    enabled INTEGER NOT NULL CHECK(enabled IN (0, 1)),
    reason TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS aliases (
    misspelling TEXT PRIMARY KEY,
    canonical TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS formats (
    code TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    legal_sets_json TEXT NOT NULL,
    banned_json TEXT NOT NULL,
    source_sha256 TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS prices (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    card_name TEXT NOT NULL,
    set_code TEXT NOT NULL DEFAULT '',
    collector_number TEXT NOT NULL DEFAULT '',
    vendor TEXT NOT NULL DEFAULT '',
    usd REAL,
    tix REAL,
    eur REAL,
    source_sha256 TEXT NOT NULL,
    UNIQUE(card_name, set_code, collector_number, vendor)
);

CREATE INDEX IF NOT EXISTS idx_prices_name ON prices(card_name COLLATE NOCASE);

CREATE TABLE IF NOT EXISTS decks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    slug TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    author TEXT NOT NULL DEFAULT '',
    format TEXT NOT NULL DEFAULT '',
    archetype TEXT NOT NULL DEFAULT '',
    event TEXT NOT NULL DEFAULT '',
    date TEXT NOT NULL DEFAULT '',
    source TEXT NOT NULL,
    source_sha256 TEXT NOT NULL,
    raw_decklist TEXT NOT NULL,
    imported_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS deck_cards (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    deck_id INTEGER NOT NULL REFERENCES decks(id) ON DELETE CASCADE,
    section TEXT NOT NULL CHECK(section IN ('mainboard', 'sideboard', 'commander')),
    quantity INTEGER NOT NULL CHECK(quantity > 0),
    name TEXT NOT NULL,
    set_code TEXT,
    collector_number TEXT,
    foil INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX IF NOT EXISTS idx_deck_cards_deck ON deck_cards(deck_id);
CREATE INDEX IF NOT EXISTS idx_decks_source_sha ON decks(source_sha256);

CREATE TABLE IF NOT EXISTS imports (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL,
    source TEXT NOT NULL,
    sha256 TEXT NOT NULL UNIQUE,
    bytes INTEGER NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

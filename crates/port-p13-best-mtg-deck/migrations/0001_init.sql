CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS cards (
    name TEXT PRIMARY KEY,
    display_name TEXT NOT NULL,
    rarity TEXT,
    card_type TEXT NOT NULL,
    prices_usd REAL NOT NULL,
    prices_eur REAL NOT NULL,
    source TEXT NOT NULL DEFAULT 'fixture'
);

CREATE TABLE IF NOT EXISTS formats (
    name TEXT PRIMARY KEY,
    arena INTEGER NOT NULL DEFAULT 0,
    sort_order INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS decks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    format TEXT NOT NULL REFERENCES formats(name) ON DELETE CASCADE,
    name TEXT NOT NULL,
    UNIQUE(format, name)
);

CREATE TABLE IF NOT EXISTS deck_cards (
    deck_id INTEGER NOT NULL REFERENCES decks(id) ON DELETE CASCADE,
    card_key TEXT NOT NULL,
    card_name TEXT NOT NULL,
    copies INTEGER NOT NULL CHECK(copies > 0),
    board TEXT NOT NULL CHECK(board IN ('main', 'side')),
    PRIMARY KEY (deck_id, card_key, board)
);

CREATE TABLE IF NOT EXISTS collections (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    add_basics INTEGER NOT NULL DEFAULT 1,
    cards_json TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS imports (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

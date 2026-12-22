CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS imports (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    imported_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS cards (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    slug TEXT NOT NULL UNIQUE,
    type_line TEXT NOT NULL,
    oracle_text TEXT NOT NULL DEFAULT '',
    mana_cost TEXT NOT NULL DEFAULT '',
    cmc REAL NOT NULL DEFAULT 0,
    color_identity TEXT NOT NULL DEFAULT '[]',
    price_usd REAL NOT NULL DEFAULT 0,
    released_at TEXT NOT NULL DEFAULT '',
    keywords TEXT NOT NULL DEFAULT '[]',
    data TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_cards_name ON cards(name);

CREATE TABLE IF NOT EXISTS commanders (
    id TEXT PRIMARY KEY,
    card_id TEXT NOT NULL REFERENCES cards(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    slug TEXT NOT NULL UNIQUE,
    color_identity TEXT NOT NULL DEFAULT '[]'
);

CREATE TABLE IF NOT EXISTS decks (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    commander_slug TEXT NOT NULL REFERENCES commanders(slug) ON DELETE CASCADE,
    saved_at TEXT NOT NULL,
    bracket INTEGER NOT NULL DEFAULT 1 CHECK(bracket BETWEEN 1 AND 5),
    budget_usd REAL NOT NULL DEFAULT 0,
    source TEXT NOT NULL DEFAULT 'user',
    data TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_decks_commander ON decks(commander_slug);

CREATE TABLE IF NOT EXISTS deck_cards (
    deck_id TEXT NOT NULL REFERENCES decks(id) ON DELETE CASCADE,
    card_id TEXT NOT NULL REFERENCES cards(id) ON DELETE CASCADE,
    qty INTEGER NOT NULL DEFAULT 1,
    PRIMARY KEY (deck_id, card_id)
);

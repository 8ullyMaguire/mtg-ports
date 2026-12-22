CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS sets (
    code TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    symbol_available INTEGER NOT NULL DEFAULT 0,
    symbol_note TEXT NOT NULL DEFAULT ''
);

CREATE TABLE IF NOT EXISTS decks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    formatted_name TEXT NOT NULL,
    type TEXT NOT NULL,
    category TEXT,
    format TEXT,
    set_code TEXT NOT NULL,
    set_code_upper TEXT NOT NULL,
    set_name TEXT NOT NULL,
    release_date TEXT NOT NULL DEFAULT '',
    cards_json TEXT NOT NULL,
    sideboard_json TEXT NOT NULL DEFAULT '[]',
    commander_json TEXT NOT NULL DEFAULT '[]',
    extra_json TEXT NOT NULL DEFAULT '{}',
    main_count INTEGER NOT NULL DEFAULT 0,
    sideboard_count INTEGER NOT NULL DEFAULT 0,
    commander_count INTEGER NOT NULL DEFAULT 0,
    source_url TEXT,
    display TEXT,
    languages TEXT,
    origin TEXT NOT NULL DEFAULT 'embedded',
    deck_sha256 TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE(formatted_name, type, set_code_upper)
);

CREATE INDEX IF NOT EXISTS idx_decks_type ON decks(type);
CREATE INDEX IF NOT EXISTS idx_decks_set ON decks(set_code_upper);
CREATE INDEX IF NOT EXISTS idx_decks_format ON decks(format);
CREATE INDEX IF NOT EXISTS idx_decks_category ON decks(category);

CREATE TABLE IF NOT EXISTS deck_cards (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    deck_id INTEGER NOT NULL REFERENCES decks(id) ON DELETE CASCADE,
    board TEXT NOT NULL CHECK(board IN ('main', 'sideboard', 'commander')),
    position INTEGER NOT NULL DEFAULT 0,
    card_name TEXT NOT NULL,
    set_code TEXT NOT NULL,
    number TEXT NOT NULL DEFAULT '*',
    count INTEGER NOT NULL,
    foil INTEGER NOT NULL DEFAULT 0,
    etched INTEGER NOT NULL DEFAULT 0,
    token INTEGER NOT NULL DEFAULT 0,
    annotated INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX IF NOT EXISTS idx_deck_cards_name ON deck_cards(card_name);
CREATE INDEX IF NOT EXISTS idx_deck_cards_deck ON deck_cards(deck_id);
CREATE INDEX IF NOT EXISTS idx_deck_cards_set ON deck_cards(set_code);
CREATE INDEX IF NOT EXISTS idx_deck_cards_annotated ON deck_cards(annotated);

CREATE TABLE IF NOT EXISTS imports (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    imported INTEGER NOT NULL DEFAULT 0,
    skipped INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

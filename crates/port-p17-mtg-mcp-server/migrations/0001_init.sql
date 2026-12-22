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
    oracle_id TEXT NOT NULL DEFAULT '',
    name TEXT NOT NULL,
    set_code TEXT NOT NULL DEFAULT '',
    collector_number TEXT NOT NULL DEFAULT '',
    mana_cost TEXT NOT NULL DEFAULT '',
    type_line TEXT NOT NULL DEFAULT '',
    oracle_text TEXT NOT NULL DEFAULT '',
    cmc REAL NOT NULL DEFAULT 0,
    color_identity TEXT NOT NULL DEFAULT '[]',
    keywords TEXT NOT NULL DEFAULT '[]',
    rarity TEXT NOT NULL DEFAULT '',
    prices TEXT NOT NULL DEFAULT '{}',
    legalities TEXT NOT NULL DEFAULT '{}',
    edhrec_rank INTEGER,
    released_at TEXT NOT NULL DEFAULT '',
    game_changer INTEGER NOT NULL DEFAULT 0,
    power TEXT,
    toughness TEXT,
    data TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_cards_name ON cards(name);

CREATE TABLE IF NOT EXISTS sets (
    code TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    set_type TEXT NOT NULL DEFAULT '',
    released_at TEXT NOT NULL DEFAULT '',
    card_count INTEGER NOT NULL DEFAULT 0,
    data TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS rulings (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    card_id TEXT NOT NULL,
    name TEXT NOT NULL,
    published_at TEXT NOT NULL DEFAULT '',
    source TEXT NOT NULL DEFAULT '',
    comment TEXT NOT NULL DEFAULT '',
    data TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS combos (
    id TEXT PRIMARY KEY,
    cards TEXT NOT NULL,
    results TEXT NOT NULL,
    color_identity TEXT NOT NULL DEFAULT '[]',
    bracket INTEGER NOT NULL DEFAULT 1,
    description TEXT NOT NULL DEFAULT '',
    data TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS draft_ratings (
    set_code TEXT NOT NULL,
    name TEXT NOT NULL,
    color TEXT NOT NULL DEFAULT '',
    rarity TEXT NOT NULL DEFAULT '',
    gih_wr REAL NOT NULL DEFAULT 0,
    alsa REAL NOT NULL DEFAULT 0,
    iwd REAL NOT NULL DEFAULT 0,
    game_count INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (set_code, name)
);

CREATE TABLE IF NOT EXISTS draft_archetypes (
    set_code TEXT NOT NULL,
    colors TEXT NOT NULL,
    wins INTEGER NOT NULL DEFAULT 0,
    games INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (set_code, colors)
);

CREATE TABLE IF NOT EXISTS edhrec_staples (
    commander TEXT NOT NULL,
    name TEXT NOT NULL,
    synergy REAL NOT NULL DEFAULT 0,
    inclusion REAL NOT NULL DEFAULT 0,
    num_decks INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (commander, name)
);

CREATE TABLE IF NOT EXISTS moxfield_decks (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    format TEXT NOT NULL DEFAULT '',
    author TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL DEFAULT '',
    data TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS spicerack_tournaments (
    id TEXT PRIMARY KEY,
    event_format TEXT NOT NULL,
    name TEXT NOT NULL,
    date TEXT NOT NULL DEFAULT '',
    player_count INTEGER NOT NULL DEFAULT 0,
    data TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS spicerack_standings (
    tournament_id TEXT NOT NULL,
    rank INTEGER NOT NULL,
    player TEXT NOT NULL,
    record TEXT NOT NULL DEFAULT '',
    decklist_id TEXT NOT NULL DEFAULT '',
    archetype TEXT NOT NULL DEFAULT '',
    data TEXT NOT NULL,
    PRIMARY KEY (tournament_id, rank)
);

CREATE TABLE IF NOT EXISTS spicerack_decklists (
    id TEXT PRIMARY KEY,
    tournament_id TEXT NOT NULL,
    player TEXT NOT NULL DEFAULT '',
    archetype TEXT NOT NULL DEFAULT '',
    data TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS goldfish_archetypes (
    format TEXT NOT NULL,
    slug TEXT NOT NULL,
    name TEXT NOT NULL,
    meta_share REAL NOT NULL DEFAULT 0,
    deck_count INTEGER NOT NULL DEFAULT 0,
    price_paper REAL NOT NULL DEFAULT 0,
    colors TEXT NOT NULL DEFAULT '[]',
    decklist TEXT NOT NULL DEFAULT '[]',
    sideboard TEXT NOT NULL DEFAULT '[]',
    data TEXT NOT NULL,
    PRIMARY KEY (format, slug)
);

CREATE TABLE IF NOT EXISTS goldfish_staples (
    format TEXT NOT NULL,
    name TEXT NOT NULL,
    inclusion_pct REAL NOT NULL DEFAULT 0,
    decks INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (format, name)
);

CREATE TABLE IF NOT EXISTS rules (
    number TEXT PRIMARY KEY,
    section TEXT NOT NULL DEFAULT '',
    title TEXT NOT NULL DEFAULT '',
    text TEXT NOT NULL DEFAULT '',
    data TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS glossary (
    term TEXT PRIMARY KEY,
    definition TEXT NOT NULL,
    data TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS keywords (
    name TEXT PRIMARY KEY,
    rule TEXT NOT NULL,
    data TEXT NOT NULL
);

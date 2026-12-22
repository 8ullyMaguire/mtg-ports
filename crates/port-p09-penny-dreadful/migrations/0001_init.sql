CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS seasons (
    id INTEGER PRIMARY KEY,
    code TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    number INTEGER NOT NULL,
    starts TEXT NOT NULL,
    ends TEXT NOT NULL,
    rotation_date TEXT NOT NULL,
    legal_sets TEXT NOT NULL,
    supplemental_sets TEXT NOT NULL,
    bans TEXT NOT NULL,
    additions TEXT NOT NULL,
    base_formats TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS cards (
    name TEXT PRIMARY KEY COLLATE NOCASE,
    oracle_id TEXT NOT NULL,
    sets_json TEXT NOT NULL,
    legalities_json TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS archetypes (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    key_cards TEXT NOT NULL,
    colors TEXT NOT NULL,
    description TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS people (
    name TEXT PRIMARY KEY COLLATE NOCASE,
    discord_id TEXT,
    mtgo_username TEXT
);

CREATE TABLE IF NOT EXISTS competitions (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    type TEXT NOT NULL,
    season_id INTEGER NOT NULL,
    format TEXT NOT NULL,
    starts TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS decks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    person TEXT NOT NULL,
    name TEXT NOT NULL,
    archetype_id TEXT,
    competition_id INTEGER,
    format TEXT NOT NULL DEFAULT 'Penny Dreadful',
    cards_json TEXT NOT NULL,
    sideboard_json TEXT NOT NULL DEFAULT '[]',
    votes INTEGER NOT NULL DEFAULT 0,
    status TEXT NOT NULL DEFAULT 'active',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS matches (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    competition_id INTEGER,
    season_id INTEGER NOT NULL,
    left_person TEXT NOT NULL,
    right_person TEXT NOT NULL,
    left_deck_id INTEGER,
    right_deck_id INTEGER,
    left_games INTEGER NOT NULL,
    right_games INTEGER NOT NULL,
    round INTEGER NOT NULL DEFAULT 1,
    played_at TEXT NOT NULL,
    source TEXT NOT NULL DEFAULT 'fixture'
);

CREATE TABLE IF NOT EXISTS comments (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    deck_id INTEGER NOT NULL,
    person TEXT NOT NULL,
    body TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS admin_actions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    action TEXT NOT NULL,
    actor TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS achievement_defs (
    key TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    description TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS log_matches (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    format TEXT NOT NULL,
    comment TEXT NOT NULL DEFAULT '',
    players_json TEXT NOT NULL,
    games_json TEXT NOT NULL,
    winner TEXT,
    score TEXT,
    tournament TEXT,
    source_sha256 TEXT NOT NULL UNIQUE,
    source TEXT NOT NULL,
    imported_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS imports (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL,
    source TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS bot_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    verb TEXT NOT NULL,
    args_json TEXT NOT NULL,
    response TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_matches_comp ON matches(competition_id);
CREATE INDEX IF NOT EXISTS idx_matches_season ON matches(season_id);
CREATE INDEX IF NOT EXISTS idx_decks_comp ON decks(competition_id);

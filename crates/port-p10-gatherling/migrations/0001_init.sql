CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS formats (
    name TEXT PRIMARY KEY,
    singleton INTEGER NOT NULL DEFAULT 0,
    commander INTEGER NOT NULL DEFAULT 0,
    min_main_cards_allowed INTEGER NOT NULL DEFAULT 0,
    max_main_cards_allowed INTEGER NOT NULL DEFAULT 2000,
    min_side_cards_allowed INTEGER NOT NULL DEFAULT 0,
    max_side_cards_allowed INTEGER NOT NULL DEFAULT 15,
    legality_key TEXT
);

CREATE TABLE IF NOT EXISTS cards (
    name TEXT PRIMARY KEY,
    scryfall_id TEXT,
    type_line TEXT NOT NULL DEFAULT '',
    rarity TEXT,
    set_code TEXT,
    legalities TEXT NOT NULL DEFAULT '{}'
);

CREATE TABLE IF NOT EXISTS players (
    name TEXT PRIMARY KEY,
    password_hash TEXT NOT NULL DEFAULT '',
    email TEXT,
    email_privacy INTEGER NOT NULL DEFAULT 0,
    timezone REAL NOT NULL DEFAULT 0,
    discord_id TEXT,
    discord_handle TEXT,
    api_key_hash TEXT,
    mtgo_username TEXT,
    mtga_username TEXT,
    super INTEGER NOT NULL DEFAULT 0,
    verified INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS series (
    name TEXT PRIMARY KEY,
    active INTEGER NOT NULL DEFAULT 1,
    start_day TEXT NOT NULL DEFAULT 'Monday',
    start_time TEXT NOT NULL DEFAULT '0:00:00',
    prereg_default INTEGER NOT NULL DEFAULT 1,
    mtgo_room TEXT NOT NULL DEFAULT '',
    season_format TEXT,
    season_master_link TEXT,
    discord_guild_id TEXT,
    discord_channel_id TEXT,
    discord_channel_name TEXT,
    discord_guild_name TEXT
);

CREATE TABLE IF NOT EXISTS series_organizers (
    series TEXT NOT NULL REFERENCES series(name) ON DELETE CASCADE,
    player TEXT NOT NULL,
    PRIMARY KEY (series, player)
);

CREATE TABLE IF NOT EXISTS playerbans (
    series TEXT NOT NULL REFERENCES series(name) ON DELETE CASCADE,
    player TEXT NOT NULL,
    date TEXT NOT NULL DEFAULT (date('now')),
    reason TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (series, player)
);

CREATE TABLE IF NOT EXISTS events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE,
    series TEXT NOT NULL REFERENCES series(name),
    season INTEGER NOT NULL DEFAULT 0,
    number INTEGER NOT NULL DEFAULT 0,
    format TEXT NOT NULL,
    host TEXT NOT NULL,
    cohost TEXT,
    start TEXT NOT NULL,
    kvalue INTEGER NOT NULL DEFAULT 16,
    active INTEGER NOT NULL DEFAULT 0,
    finalized INTEGER NOT NULL DEFAULT 0,
    current_round INTEGER NOT NULL DEFAULT 0,
    mainrounds INTEGER NOT NULL DEFAULT 3,
    mainstruct TEXT NOT NULL DEFAULT 'Swiss',
    finalrounds INTEGER NOT NULL DEFAULT 0,
    finalstruct TEXT NOT NULL DEFAULT 'Single Elimination',
    threadurl TEXT NOT NULL DEFAULT '',
    metaurl TEXT NOT NULL DEFAULT '',
    reporturl TEXT NOT NULL DEFAULT '',
    prereg_allowed INTEGER NOT NULL DEFAULT 0,
    player_reportable INTEGER NOT NULL DEFAULT 0,
    player_reported_draws INTEGER NOT NULL DEFAULT 0,
    player_editdecks INTEGER NOT NULL DEFAULT 1,
    prereg_cap INTEGER NOT NULL DEFAULT 0,
    private_decks INTEGER NOT NULL DEFAULT 1,
    private_finals INTEGER NOT NULL DEFAULT 1,
    late_entry_limit INTEGER NOT NULL DEFAULT 0,
    private INTEGER NOT NULL DEFAULT 0,
    client INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE IF NOT EXISTS subevents (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    parent TEXT NOT NULL REFERENCES events(name) ON DELETE CASCADE,
    rounds INTEGER NOT NULL DEFAULT 0,
    timing INTEGER NOT NULL,
    type TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS decks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL DEFAULT 'Temp',
    archetype TEXT NOT NULL DEFAULT 'Unclassified',
    playername TEXT NOT NULL,
    format TEXT NOT NULL,
    notes TEXT NOT NULL DEFAULT '',
    tribe TEXT NOT NULL DEFAULT '',
    deck_colors TEXT NOT NULL DEFAULT '',
    created_date TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS deckcontents (
    deck INTEGER NOT NULL REFERENCES decks(id) ON DELETE CASCADE,
    card TEXT NOT NULL,
    qty INTEGER NOT NULL,
    issideboard INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (deck, card, issideboard)
);

CREATE TABLE IF NOT EXISTS deckerrors (
    deck INTEGER NOT NULL REFERENCES decks(id) ON DELETE CASCADE,
    error TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS entries (
    event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    player TEXT NOT NULL,
    deck_id INTEGER REFERENCES decks(id) ON DELETE SET NULL,
    medal TEXT NOT NULL DEFAULT 'dot',
    drop_round INTEGER NOT NULL DEFAULT 0,
    initial_byes INTEGER NOT NULL DEFAULT 0,
    initial_seed INTEGER NOT NULL DEFAULT 127,
    registered_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (event_id, player)
);

CREATE TABLE IF NOT EXISTS standings (
    event TEXT NOT NULL REFERENCES events(name) ON DELETE CASCADE,
    player TEXT NOT NULL,
    active INTEGER NOT NULL DEFAULT 1,
    score INTEGER NOT NULL DEFAULT 0,
    matches_played INTEGER NOT NULL DEFAULT 0,
    matches_won INTEGER NOT NULL DEFAULT 0,
    draws INTEGER NOT NULL DEFAULT 0,
    games_won INTEGER NOT NULL DEFAULT 0,
    games_played INTEGER NOT NULL DEFAULT 0,
    byes INTEGER NOT NULL DEFAULT 0,
    OP_Match REAL NOT NULL DEFAULT 0,
    PL_Game REAL NOT NULL DEFAULT 0,
    OP_Game REAL NOT NULL DEFAULT 0,
    seed INTEGER NOT NULL DEFAULT 127,
    matched INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (event, player)
);

CREATE TABLE IF NOT EXISTS matches (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    subevent INTEGER NOT NULL REFERENCES subevents(id) ON DELETE CASCADE,
    round INTEGER NOT NULL DEFAULT 0,
    playera TEXT NOT NULL,
    playerb TEXT NOT NULL,
    result TEXT NOT NULL DEFAULT 'P',
    playera_wins INTEGER NOT NULL DEFAULT 0,
    playera_losses INTEGER NOT NULL DEFAULT 0,
    playera_draws INTEGER NOT NULL DEFAULT 0,
    playerb_wins INTEGER NOT NULL DEFAULT 0,
    playerb_losses INTEGER NOT NULL DEFAULT 0,
    playerb_draws INTEGER NOT NULL DEFAULT 0,
    verification TEXT NOT NULL DEFAULT 'unverified'
);
CREATE INDEX IF NOT EXISTS idx_matches_subevent ON matches(subevent, round);

CREATE TABLE IF NOT EXISTS ratings (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    event TEXT NOT NULL,
    player TEXT NOT NULL,
    rating INTEGER NOT NULL,
    format TEXT NOT NULL,
    updated TEXT NOT NULL,
    wins INTEGER NOT NULL DEFAULT 0,
    losses INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS season_points (
    series TEXT NOT NULL,
    season INTEGER NOT NULL,
    event TEXT NOT NULL,
    player TEXT NOT NULL,
    adjustment INTEGER NOT NULL DEFAULT 0,
    reason TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (event, player)
);

CREATE TABLE IF NOT EXISTS invitations (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    event TEXT NOT NULL REFERENCES events(name) ON DELETE CASCADE,
    player TEXT NOT NULL,
    message TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'queued',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS event_timers (
    event TEXT PRIMARY KEY REFERENCES events(name) ON DELETE CASCADE,
    round INTEGER NOT NULL,
    minutes INTEGER NOT NULL,
    started_at INTEGER NOT NULL,
    paused_at INTEGER,
    remaining_seconds INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS coverage_items (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    event TEXT NOT NULL REFERENCES events(name) ON DELETE CASCADE,
    kind TEXT NOT NULL DEFAULT 'note',
    player TEXT,
    note TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS judge_calls (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    event TEXT NOT NULL REFERENCES events(name) ON DELETE CASCADE,
    round INTEGER NOT NULL DEFAULT 0,
    match_id INTEGER,
    table_label TEXT,
    player TEXT,
    reason TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'open',
    resolution TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    resolved_at TEXT
);

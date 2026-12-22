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
    oracle_id TEXT,
    set_code TEXT NOT NULL,
    collector_number TEXT,
    rarity TEXT NOT NULL DEFAULT 'common',
    colors TEXT NOT NULL DEFAULT '[]',
    data TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_cards_set ON cards(set_code);
CREATE INDEX IF NOT EXISTS idx_cards_name ON cards(name);

CREATE TABLE IF NOT EXISTS rooms (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    owner TEXT NOT NULL,
    owner_is_player INTEGER NOT NULL DEFAULT 1,
    is_public INTEGER NOT NULL DEFAULT 0,
    description TEXT NOT NULL DEFAULT '',
    bots INTEGER NOT NULL DEFAULT 0,
    max_players INTEGER NOT NULL DEFAULT 8,
    boosters_per_player INTEGER NOT NULL DEFAULT 3,
    cards_per_booster INTEGER NOT NULL DEFAULT 15,
    max_timer INTEGER NOT NULL DEFAULT 75,
    tournament_timer INTEGER NOT NULL DEFAULT 0,
    review_timer INTEGER NOT NULL DEFAULT 0,
    hide_picks INTEGER NOT NULL DEFAULT 0,
    personal_logs INTEGER NOT NULL DEFAULT 1,
    allow_spectators INTEGER NOT NULL DEFAULT 0,
    randomize_seating INTEGER NOT NULL DEFAULT 0,
    disable_bot_suggestions INTEGER NOT NULL DEFAULT 0,
    team_draft INTEGER NOT NULL DEFAULT 0,
    draft_log_recipients TEXT NOT NULL DEFAULT 'everyone',
    draft_log_unlock_timer INTEGER NOT NULL DEFAULT 0,
    distribution_mode TEXT NOT NULL DEFAULT 'regular',
    set_restriction TEXT NOT NULL DEFAULT '["m21"]',
    custom_boosters TEXT NOT NULL DEFAULT '[]',
    custom_card_list TEXT,
    use_custom_card_list INTEGER NOT NULL DEFAULT 0,
    drafting INTEGER NOT NULL DEFAULT 0,
    paused INTEGER NOT NULL DEFAULT 0,
    mode TEXT,
    state_json TEXT,
    draft_time INTEGER,
    last_takeover_request INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL DEFAULT (unixepoch() * 1000)
);

CREATE TABLE IF NOT EXISTS room_users (
    room_id TEXT NOT NULL REFERENCES rooms(id) ON DELETE CASCADE,
    user_id TEXT NOT NULL,
    user_name TEXT NOT NULL,
    role TEXT NOT NULL CHECK(role IN ('player','spectator','owner')),
    is_bot INTEGER NOT NULL DEFAULT 0,
    is_replaced INTEGER NOT NULL DEFAULT 0,
    is_disconnected INTEGER NOT NULL DEFAULT 0,
    connected INTEGER NOT NULL DEFAULT 1,
    seat INTEGER,
    ready_state TEXT NOT NULL DEFAULT 'Unknown',
    replace_at INTEGER,
    joined_at INTEGER NOT NULL DEFAULT (unixepoch() * 1000),
    pool TEXT NOT NULL DEFAULT '[]',
    decklist TEXT,
    PRIMARY KEY (room_id, user_id)
);
CREATE INDEX IF NOT EXISTS idx_room_users_room ON room_users(room_id, seat);

CREATE TABLE IF NOT EXISTS room_events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    room_id TEXT NOT NULL REFERENCES rooms(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    actor TEXT,
    payload TEXT NOT NULL DEFAULT '{}',
    created_at INTEGER NOT NULL DEFAULT (unixepoch() * 1000)
);
CREATE INDEX IF NOT EXISTS idx_room_events_room ON room_events(room_id, id);

CREATE TABLE IF NOT EXISTS draft_logs (
    session_id TEXT PRIMARY KEY,
    room_id TEXT,
    data TEXT NOT NULL,
    time INTEGER NOT NULL DEFAULT 0,
    last_updated INTEGER NOT NULL DEFAULT 0,
    imported_from TEXT,
    created_at INTEGER NOT NULL DEFAULT (unixepoch() * 1000)
);
CREATE INDEX IF NOT EXISTS idx_draft_logs_room ON draft_logs(room_id);

CREATE TABLE IF NOT EXISTS votes (
    room_id TEXT NOT NULL REFERENCES rooms(id) ON DELETE CASCADE,
    voter TEXT NOT NULL,
    candidate TEXT NOT NULL,
    approve INTEGER NOT NULL,
    created_at INTEGER NOT NULL DEFAULT (unixepoch() * 1000),
    PRIMARY KEY (room_id, voter, candidate)
);

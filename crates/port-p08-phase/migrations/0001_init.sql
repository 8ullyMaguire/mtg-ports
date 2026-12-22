CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS games (
    code TEXT PRIMARY KEY,
    mode TEXT NOT NULL,
    revision INTEGER NOT NULL DEFAULT 0,
    seed INTEGER NOT NULL,
    state_json TEXT NOT NULL,
    host_token TEXT NOT NULL,
    started INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS players (
    code TEXT NOT NULL REFERENCES games(code) ON DELETE CASCADE,
    seat INTEGER NOT NULL,
    name TEXT NOT NULL,
    token TEXT NOT NULL,
    joined_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (code, seat),
    UNIQUE (code, token)
);

CREATE TABLE IF NOT EXISTS actions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    code TEXT NOT NULL REFERENCES games(code) ON DELETE CASCADE,
    seat INTEGER NOT NULL,
    revision INTEGER NOT NULL,
    action_json TEXT NOT NULL,
    result_json TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_actions_code ON actions(code, revision);

CREATE TABLE IF NOT EXISTS replays (
    token TEXT PRIMARY KEY,
    code TEXT NOT NULL,
    revision INTEGER NOT NULL,
    frames_json TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS card_snapshots (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    card_count INTEGER NOT NULL,
    meta_json TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS cards (
    name_key TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    data_json TEXT NOT NULL,
    source TEXT NOT NULL,
    snapshot_sha256 TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS probe_cards (
    card_name TEXT PRIMARY KEY,
    set_code TEXT NOT NULL DEFAULT '',
    supported INTEGER NOT NULL,
    gap_count INTEGER NOT NULL,
    entry_json TEXT NOT NULL
);

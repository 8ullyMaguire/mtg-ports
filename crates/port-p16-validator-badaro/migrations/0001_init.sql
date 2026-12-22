CREATE TABLE IF NOT EXISTS formats (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    sets_json TEXT NOT NULL,
    banned_json TEXT NOT NULL,
    restricted_json TEXT NOT NULL,
    rules_json TEXT NOT NULL,
    source TEXT NOT NULL DEFAULT '',
    sha256 TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS cards (
    name TEXT NOT NULL,
    set_code TEXT NOT NULL,
    collector_number TEXT NOT NULL DEFAULT '',
    rarity TEXT NOT NULL DEFAULT 'common',
    type_line TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (name, set_code)
);

CREATE INDEX IF NOT EXISTS idx_cards_name ON cards(lower(name));
CREATE INDEX IF NOT EXISTS idx_cards_set ON cards(set_code);

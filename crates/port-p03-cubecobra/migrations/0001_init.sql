CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS cards (
    card_id TEXT PRIMARY KEY,
    oracle_id TEXT NOT NULL,
    name TEXT NOT NULL,
    set_code TEXT,
    collector_number TEXT,
    rarity TEXT,
    cmc REAL,
    type_line TEXT,
    colors TEXT,
    color_identity TEXT,
    mana_cost TEXT,
    oracle_text TEXT,
    legalities TEXT,
    artist TEXT,
    mtgo_id INTEGER,
    layout TEXT,
    data TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_cards_name ON cards(name);
CREATE INDEX IF NOT EXISTS idx_cards_oracle ON cards(oracle_id);

CREATE TABLE IF NOT EXISTS cubes (
    id TEXT PRIMARY KEY,
    short_id TEXT,
    slug TEXT UNIQUE,
    name TEXT NOT NULL,
    owner TEXT NOT NULL,
    visibility TEXT NOT NULL DEFAULT 'private' CHECK(visibility IN ('private','unlisted','public')),
    description TEXT NOT NULL DEFAULT '',
    tags TEXT NOT NULL DEFAULT '[]',
    like_count INTEGER NOT NULL DEFAULT 0,
    version INTEGER NOT NULL DEFAULT 1,
    default_status TEXT NOT NULL DEFAULT 'Owned',
    default_printing TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    published_at TEXT
);

CREATE TABLE IF NOT EXISTS cube_cards (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    cube_id TEXT NOT NULL REFERENCES cubes(id) ON DELETE CASCADE,
    card_id TEXT,
    oracle_id TEXT,
    name TEXT NOT NULL,
    board TEXT NOT NULL DEFAULT 'mainboard' CHECK(board IN ('mainboard','maybeboard','considering')),
    category TEXT NOT NULL DEFAULT '',
    tags TEXT NOT NULL DEFAULT '[]',
    notes TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'Owned',
    finish TEXT NOT NULL DEFAULT 'Non-foil',
    img_url TEXT NOT NULL DEFAULT '',
    img_back_url TEXT NOT NULL DEFAULT '',
    custom INTEGER NOT NULL DEFAULT 0,
    custom_data TEXT,
    token INTEGER NOT NULL DEFAULT 0,
    token_of TEXT,
    sort_order INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX IF NOT EXISTS idx_cube_cards_cube ON cube_cards(cube_id, board, sort_order);

CREATE TABLE IF NOT EXISTS cube_versions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    cube_id TEXT NOT NULL REFERENCES cubes(id) ON DELETE CASCADE,
    version INTEGER NOT NULL,
    label TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    snapshot TEXT NOT NULL,
    UNIQUE(cube_id, version)
);

CREATE TABLE IF NOT EXISTS changelogs (
    id TEXT PRIMARY KEY,
    cube_id TEXT NOT NULL REFERENCES cubes(id) ON DELETE CASCADE,
    version INTEGER NOT NULL,
    date_ms INTEGER NOT NULL,
    changes TEXT NOT NULL,
    text TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_changelogs_cube ON changelogs(cube_id, date_ms);

CREATE TABLE IF NOT EXISTS cube_likes (
    cube_id TEXT NOT NULL REFERENCES cubes(id) ON DELETE CASCADE,
    user TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (cube_id, user)
);

CREATE TABLE IF NOT EXISTS cube_follows (
    cube_id TEXT NOT NULL REFERENCES cubes(id) ON DELETE CASCADE,
    user TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (cube_id, user)
);

CREATE TABLE IF NOT EXISTS category_order (
    cube_id TEXT NOT NULL REFERENCES cubes(id) ON DELETE CASCADE,
    path TEXT NOT NULL,
    position INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (cube_id, path)
);

CREATE TABLE IF NOT EXISTS p1p1_packs (
    id TEXT PRIMARY KEY,
    cube_id TEXT NOT NULL REFERENCES cubes(id) ON DELETE CASCADE,
    date TEXT NOT NULL,
    seed TEXT NOT NULL,
    pack TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE (cube_id, date)
);

CREATE TABLE IF NOT EXISTS p1p1_votes (
    pack_id TEXT NOT NULL REFERENCES p1p1_packs(id) ON DELETE CASCADE,
    user TEXT NOT NULL,
    card TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (pack_id, user)
);

CREATE TABLE IF NOT EXISTS pick_records (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    cube_id TEXT NOT NULL REFERENCES cubes(id) ON DELETE CASCADE,
    draft_id TEXT,
    user TEXT,
    pack_id TEXT,
    pick_number INTEGER,
    card_name TEXT NOT NULL,
    set_code TEXT,
    rarity TEXT,
    seed TEXT,
    raw TEXT NOT NULL,
    imported_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX IF NOT EXISTS idx_pick_records_cube ON pick_records(cube_id);

CREATE TABLE IF NOT EXISTS draft_rooms (
    id TEXT PRIMARY KEY,
    cube_id TEXT NOT NULL REFERENCES cubes(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    owner TEXT NOT NULL,
    seats INTEGER NOT NULL DEFAULT 4,
    seed TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'open' CHECK(status IN ('open','drafting','complete')),
    rotations INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS draft_players (
    room_id TEXT NOT NULL REFERENCES draft_rooms(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    seat INTEGER NOT NULL,
    is_bot INTEGER NOT NULL DEFAULT 0,
    picks TEXT NOT NULL DEFAULT '[]',
    pool TEXT NOT NULL DEFAULT '[]',
    pack TEXT NOT NULL DEFAULT '[]',
    pick_count INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (room_id, name)
);

CREATE TABLE IF NOT EXISTS users (
    name TEXT PRIMARY KEY,
    display_name TEXT,
    bio TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS blog_posts (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user TEXT NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    cube_id TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS blog_comments (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    post_id INTEGER NOT NULL REFERENCES blog_posts(id) ON DELETE CASCADE,
    user TEXT NOT NULL,
    body TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS forum_threads (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user TEXT NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    cube_id TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS forum_posts (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    thread_id INTEGER NOT NULL REFERENCES forum_threads(id) ON DELETE CASCADE,
    user TEXT NOT NULL,
    body TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS imports (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    imported_at TEXT NOT NULL DEFAULT (datetime('now'))
);

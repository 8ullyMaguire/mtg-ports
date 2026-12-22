CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS sets (
    code TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    origin TEXT NOT NULL DEFAULT 'embedded'
);

CREATE TABLE IF NOT EXISTS cards (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    sfid TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    set_code TEXT NOT NULL,
    set_name TEXT NOT NULL,
    collector_number TEXT NOT NULL DEFAULT '*',
    phash TEXT NOT NULL DEFAULT '',
    descriptors_json TEXT NOT NULL DEFAULT '[]',
    keypoints INTEGER NOT NULL DEFAULT 0,
    ocr_tokens TEXT NOT NULL DEFAULT '[]',
    image_sha256 TEXT NOT NULL DEFAULT '',
    image_mime TEXT,
    image_bytes BLOB,
    origin TEXT NOT NULL DEFAULT 'embedded',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE(set_code, collector_number, name)
);

CREATE INDEX IF NOT EXISTS idx_cards_name ON cards(name);
CREATE INDEX IF NOT EXISTS idx_cards_set ON cards(set_code);
CREATE INDEX IF NOT EXISTS idx_cards_set_number ON cards(set_code, collector_number);

CREATE TABLE IF NOT EXISTS scans (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source TEXT NOT NULL DEFAULT 'cli',
    filename TEXT,
    status TEXT NOT NULL CHECK(status IN ('recognized', 'refused')),
    mode TEXT NOT NULL DEFAULT 'image',
    card_id INTEGER REFERENCES cards(id) ON DELETE SET NULL,
    sfid TEXT,
    recognized_name TEXT,
    set_code TEXT,
    collector_number TEXT,
    confidence REAL NOT NULL DEFAULT 0.0,
    match_count INTEGER NOT NULL DEFAULT 0,
    keypoints INTEGER NOT NULL DEFAULT 0,
    phash_distance INTEGER,
    phash TEXT NOT NULL DEFAULT '',
    bbox_json TEXT,
    width INTEGER,
    height INTEGER,
    image_sha256 TEXT NOT NULL DEFAULT '',
    image_mime TEXT,
    image_bytes BLOB,
    ocr_text TEXT,
    candidates_json TEXT NOT NULL DEFAULT '[]',
    reason TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_scans_status ON scans(status);
CREATE INDEX IF NOT EXISTS idx_scans_created ON scans(created_at);

CREATE TABLE IF NOT EXISTS collection (
    card_id INTEGER NOT NULL REFERENCES cards(id) ON DELETE CASCADE,
    board TEXT NOT NULL CHECK(board IN ('main', 'sideboard')),
    quantity INTEGER NOT NULL CHECK(quantity > 0),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (card_id, board)
);

CREATE INDEX IF NOT EXISTS idx_collection_board ON collection(board);

CREATE TABLE IF NOT EXISTS imports (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    imported INTEGER NOT NULL DEFAULT 0,
    updated INTEGER NOT NULL DEFAULT 0,
    skipped INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

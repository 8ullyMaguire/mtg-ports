-- P43 MTG Scanner local storage schema (embedded, idempotent via schema_migrations).

CREATE TABLE IF NOT EXISTS sets (
    code TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    release_date TEXT NOT NULL,
    card_count INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS filters (
    filter_index INTEGER PRIMARY KEY CHECK (filter_index >= 3 AND filter_index <= 15),
    type TEXT,
    ext TEXT,
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS batches (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    total INTEGER NOT NULL DEFAULT 0,
    processed INTEGER NOT NULL DEFAULT 0,
    ok INTEGER NOT NULL DEFAULT 0,
    unreadable INTEGER NOT NULL DEFAULT 0,
    errors INTEGER NOT NULL DEFAULT 0,
    seconds_per_card REAL NOT NULL DEFAULT 2.0,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    completed_at TEXT
);

CREATE TABLE IF NOT EXISTS queue (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    batch_id TEXT NOT NULL,
    position INTEGER NOT NULL,
    path TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'processing', 'done', 'error')),
    scan_id INTEGER,
    error TEXT,
    enqueued_at TEXT NOT NULL DEFAULT (datetime('now')),
    processed_at TEXT,
    FOREIGN KEY (batch_id) REFERENCES batches(id)
);

CREATE TABLE IF NOT EXISTS scans (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    batch_id TEXT,
    source_path TEXT,
    filename TEXT,
    ocr_text TEXT NOT NULL,
    number TEXT NOT NULL DEFAULT '',
    extention TEXT NOT NULL DEFAULT '',
    lang TEXT NOT NULL DEFAULT '',
    type TEXT NOT NULL DEFAULT '',
    filter_bin TEXT NOT NULL DEFAULT '2',
    filter_label TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'unreadable',
    confidence REAL NOT NULL DEFAULT 0.0,
    workflow_json TEXT NOT NULL DEFAULT '[]',
    image_sha256 TEXT,
    duration_ms INTEGER NOT NULL DEFAULT 0,
    error TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    FOREIGN KEY (batch_id) REFERENCES batches(id)
);

CREATE INDEX IF NOT EXISTS idx_scans_batch ON scans(batch_id);
CREATE INDEX IF NOT EXISTS idx_queue_batch ON queue(batch_id);

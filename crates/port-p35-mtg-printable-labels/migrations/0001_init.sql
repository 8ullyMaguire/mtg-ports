CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS sets (
    code TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    group_name TEXT NOT NULL DEFAULT 'expansion',
    release_date TEXT NOT NULL DEFAULT '',
    origin TEXT NOT NULL DEFAULT 'embedded',
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_sets_group ON sets(group_name);
CREATE INDEX IF NOT EXISTS idx_sets_release ON sets(release_date);

CREATE TABLE IF NOT EXISTS sheets (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    format TEXT NOT NULL CHECK(format IN ('pdf', 'svg', 'png')),
    layout TEXT NOT NULL,
    variant TEXT NOT NULL,
    page_size TEXT NOT NULL,
    orientation TEXT NOT NULL,
    margin_pt REAL NOT NULL,
    gutter_pt REAL NOT NULL,
    cols INTEGER NOT NULL,
    rows INTEGER NOT NULL,
    per_page INTEGER NOT NULL,
    label_width_pt REAL NOT NULL,
    label_height_pt REAL NOT NULL,
    page_width_pt REAL NOT NULL,
    page_height_pt REAL NOT NULL,
    pages INTEGER NOT NULL,
    set_codes_json TEXT NOT NULL,
    label_count INTEGER NOT NULL,
    bytes INTEGER NOT NULL,
    sha256 TEXT NOT NULL,
    file_path TEXT,
    options_json TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS sheet_labels (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    sheet_id INTEGER NOT NULL REFERENCES sheets(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    page INTEGER NOT NULL,
    col INTEGER NOT NULL,
    row INTEGER NOT NULL,
    x_pt REAL NOT NULL,
    y_pt REAL NOT NULL,
    width_pt REAL NOT NULL,
    height_pt REAL NOT NULL,
    set_code TEXT NOT NULL,
    set_name TEXT NOT NULL,
    code_line TEXT NOT NULL,
    name_line TEXT NOT NULL,
    detail_line TEXT NOT NULL,
    symbol_key TEXT NOT NULL,
    symbol_available INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX IF NOT EXISTS idx_sheet_labels_sheet ON sheet_labels(sheet_id);

CREATE TABLE IF NOT EXISTS imports (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    imported INTEGER NOT NULL DEFAULT 0,
    skipped INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

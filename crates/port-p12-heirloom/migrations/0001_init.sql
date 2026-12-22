CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS sets (
    code TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    release_date TEXT NOT NULL DEFAULT ''
);

CREATE TABLE IF NOT EXISTS cards (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE COLLATE NOCASE,
    layout TEXT NOT NULL DEFAULT 'normal',
    mana_cost TEXT NOT NULL DEFAULT '',
    cmc TEXT NOT NULL DEFAULT '0',
    type TEXT NOT NULL DEFAULT '',
    oracle_text TEXT NOT NULL DEFAULT '',
    power TEXT,
    toughness TEXT,
    loyalty TEXT,
    image_name TEXT,
    colors TEXT NOT NULL DEFAULT '[]',
    color_identity TEXT NOT NULL DEFAULT '[]',
    legacy_legal INTEGER NOT NULL DEFAULT 1,
    legalities TEXT NOT NULL DEFAULT '{}',
    heirloom_legal INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS printings (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    card_id INTEGER NOT NULL REFERENCES cards(id) ON DELETE CASCADE,
    set_code TEXT NOT NULL REFERENCES sets(code) ON DELETE RESTRICT,
    collector_number TEXT NOT NULL DEFAULT '',
    rarity TEXT NOT NULL,
    original_rarity TEXT,
    is_promo INTEGER NOT NULL DEFAULT 0,
    is_precon INTEGER NOT NULL DEFAULT 0,
    usd REAL,
    tix REAL,
    eur REAL,
    UNIQUE(card_id, set_code)
);

CREATE TABLE IF NOT EXISTS card_prices (
    card_id INTEGER PRIMARY KEY REFERENCES cards(id) ON DELETE CASCADE,
    usd REAL,
    tix REAL,
    eur REAL,
    updated_at TEXT NOT NULL DEFAULT ''
);

CREATE TABLE IF NOT EXISTS price_history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    card_id INTEGER NOT NULL REFERENCES cards(id) ON DELETE CASCADE,
    set_code TEXT,
    currency TEXT NOT NULL,
    price REAL NOT NULL,
    observed_at TEXT NOT NULL,
    source TEXT NOT NULL,
    UNIQUE(card_id, set_code, currency, observed_at, source)
);

CREATE TABLE IF NOT EXISTS snapshots (
    month TEXT PRIMARY KEY,
    created_at TEXT NOT NULL DEFAULT '',
    fixture_hash TEXT NOT NULL DEFAULT '',
    note TEXT NOT NULL DEFAULT '',
    card_count INTEGER NOT NULL DEFAULT 0,
    v1_mtgo_count INTEGER NOT NULL DEFAULT 0,
    v1_paper_count INTEGER NOT NULL DEFAULT 0,
    v1_mysql_count INTEGER NOT NULL DEFAULT 0,
    v2_count INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS legality_snapshots (
    month TEXT NOT NULL REFERENCES snapshots(month) ON DELETE CASCADE,
    card_id INTEGER NOT NULL REFERENCES cards(id) ON DELETE CASCADE,
    v1_mtgo INTEGER NOT NULL,
    v1_paper INTEGER NOT NULL,
    v1_mysql INTEGER NOT NULL,
    v2 INTEGER NOT NULL,
    v1_mtgo_reason TEXT NOT NULL,
    v1_paper_reason TEXT NOT NULL,
    v1_mysql_reason TEXT NOT NULL,
    v2_reason TEXT NOT NULL,
    printings_json TEXT NOT NULL DEFAULT '[]',
    PRIMARY KEY(month, card_id)
);

CREATE TABLE IF NOT EXISTS imports (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL,
    source TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    imported_at TEXT NOT NULL DEFAULT (datetime('now')),
    detail TEXT NOT NULL DEFAULT ''
);

CREATE VIEW IF NOT EXISTS v2_card AS
SELECT c.id AS id,
       c.layout AS layout,
       c.name AS name,
       c.mana_cost AS mana_cost,
       c.cmc AS cmc,
       c.type AS type,
       c.oracle_text AS text,
       c.power AS power,
       c.toughness AS toughness,
       c.loyalty AS loyalty,
       c.image_name AS image_name,
       c.heirloom_legal AS heirloom_legal,
       p.tix AS tix,
       p.usd AS usd,
       p.eur AS eur
FROM cards c
LEFT JOIN card_prices p ON p.card_id = c.id;

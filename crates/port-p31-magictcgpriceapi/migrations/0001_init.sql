CREATE TABLE IF NOT EXISTS price_book_snapshots (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  version TEXT NOT NULL,
  source TEXT NOT NULL,
  sha256 TEXT NOT NULL,
  card_count INTEGER NOT NULL,
  observation_count INTEGER NOT NULL,
  raw_json TEXT NOT NULL,
  imported_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS price_observations (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  snapshot_id INTEGER NOT NULL REFERENCES price_book_snapshots(id) ON DELETE CASCADE,
  card_name TEXT NOT NULL,
  card_name_lower TEXT NOT NULL,
  set_name TEXT NOT NULL,
  set_name_lower TEXT NOT NULL,
  set_code TEXT NOT NULL,
  set_code_lower TEXT NOT NULL,
  image_url TEXT,
  provider TEXT NOT NULL,
  observed_at TEXT NOT NULL,
  low_cents INTEGER,
  mid_cents INTEGER,
  high_cents INTEGER,
  price_cents INTEGER,
  currency TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_obs_card ON price_observations(card_name_lower, provider);
CREATE INDEX IF NOT EXISTS idx_obs_snapshot ON price_observations(snapshot_id);

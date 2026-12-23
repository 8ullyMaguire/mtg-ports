-- Clean-room card mana metadata for deck statistics (mana symbols, curve, average CMC).
ALTER TABLE cards ADD COLUMN mana_cost TEXT NOT NULL DEFAULT '';
ALTER TABLE cards ADD COLUMN cmc REAL NOT NULL DEFAULT 0;

-- Clean-room Delver Lens backup/mapping schema fixture for port-p23-macaco
-- mapping DB: editions(_id, tl_abb), cards(_id, number, edition)
-- backup DB: lists(_id, name), cards(_id, list, card, foil, language, quantity, image)
CREATE TABLE IF NOT EXISTS editions (_id INTEGER PRIMARY KEY, tl_abb TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS cards (_id INTEGER PRIMARY KEY, number TEXT NOT NULL, edition INTEGER NOT NULL);

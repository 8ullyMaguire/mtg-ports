//! Embedded fixtures, SQLite seeding, import/export and provenance.

use anyhow::{anyhow, Context, Result};
use port_core::{record_provenance, sha256_hex};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::path::Path;

pub const FIXTURE_FILES: &[(&str, &str)] = &[
    ("cards.jsonl", include_str!("../fixtures/cards.jsonl")),
    ("sets.json", include_str!("../fixtures/sets.json")),
    ("rulings.json", include_str!("../fixtures/rulings.json")),
    ("combos.json", include_str!("../fixtures/combos.json")),
    ("draft.json", include_str!("../fixtures/draft.json")),
    ("edhrec.json", include_str!("../fixtures/edhrec.json")),
    ("moxfield.json", include_str!("../fixtures/moxfield.json")),
    ("spicerack.json", include_str!("../fixtures/spicerack.json")),
    ("goldfish.json", include_str!("../fixtures/goldfish.json")),
    ("rules.json", include_str!("../fixtures/rules.json")),
];

pub fn fixture_sha(name: &str) -> Option<String> {
    FIXTURE_FILES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, c)| sha256_hex(c.as_bytes()))
}

pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "card".to_string()
    } else {
        out
    }
}

#[derive(Clone, Debug)]
pub struct Card {
    pub raw: Value,
}

impl Card {
    pub fn from_value(v: &Value) -> Self {
        Card { raw: v.clone() }
    }
    fn s(&self, key: &str) -> &str {
        self.raw.get(key).and_then(|v| v.as_str()).unwrap_or("")
    }
    pub fn id(&self) -> &str {
        self.s("id")
    }
    pub fn oracle_id(&self) -> &str {
        self.s("oracle_id")
    }
    pub fn name(&self) -> &str {
        self.s("name")
    }
    pub fn set_code(&self) -> &str {
        self.s("set")
    }
    pub fn collector_number(&self) -> &str {
        self.s("collector_number")
    }
    pub fn mana_cost(&self) -> &str {
        self.s("mana_cost")
    }
    pub fn type_line(&self) -> &str {
        self.s("type_line")
    }
    pub fn oracle_text(&self) -> &str {
        self.s("oracle_text")
    }
    pub fn rarity(&self) -> &str {
        self.s("rarity")
    }
    pub fn released_at(&self) -> &str {
        self.s("released_at")
    }
    pub fn cmc(&self) -> f64 {
        self.raw
            .get("cmc")
            .and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
            .unwrap_or(0.0)
    }
    pub fn color_identity(&self) -> Vec<String> {
        arr_strings(&self.raw, "color_identity")
    }
    pub fn colors(&self) -> Vec<String> {
        let c = arr_strings(&self.raw, "colors");
        if c.is_empty() {
            self.color_identity()
        } else {
            c
        }
    }
    pub fn keywords(&self) -> Vec<String> {
        arr_strings(&self.raw, "keywords")
    }
    pub fn prices(&self) -> Value {
        self.raw.get("prices").cloned().unwrap_or(json!({}))
    }
    pub fn legalities(&self) -> Value {
        self.raw.get("legalities").cloned().unwrap_or(json!({}))
    }
    pub fn legality(&self, format: &str) -> String {
        self.legalities()
            .get(format)
            .and_then(|v| v.as_str())
            .unwrap_or("not_legal")
            .to_string()
    }
    pub fn edhrec_rank(&self) -> Option<i64> {
        self.raw.get("edhrec_rank").and_then(|v| v.as_i64())
    }
    pub fn game_changer(&self) -> bool {
        self.raw
            .get("game_changer")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    }
    pub fn power(&self) -> Option<f64> {
        stat_f64(&self.raw, "power")
    }
    pub fn toughness(&self) -> Option<f64> {
        stat_f64(&self.raw, "toughness")
    }
    pub fn price_usd(&self) -> Option<f64> {
        let p = self.prices();
        ["usd", "usd_foil", "usd_etched", "eur", "eur_foil"]
            .iter()
            .find_map(|k| p.get(*k).and_then(|v| v.as_str()).and_then(|s| s.parse::<f64>().ok()))
    }
    pub fn legal_in(&self, format: &str) -> bool {
        matches!(self.legality(format).as_str(), "legal" | "restricted")
    }
    pub fn slim(&self) -> Value {
        json!({
            "name": self.name(),
            "mana_cost": self.mana_cost(),
            "type_line": self.type_line(),
            "rarity": self.rarity(),
            "price_usd": self.raw.get("prices").and_then(|p| p.get("usd")).cloned().unwrap_or(Value::Null),
            "edhrec_rank": self.edhrec_rank().map(Value::from).unwrap_or(Value::Null),
        })
    }
    pub fn detail(&self) -> Value {
        json!({
            "id": self.id(),
            "oracle_id": self.oracle_id(),
            "name": self.name(),
            "set": self.set_code(),
            "set_name": self.raw.get("set_name").cloned().unwrap_or(Value::Null),
            "collector_number": self.collector_number(),
            "mana_cost": self.mana_cost(),
            "type_line": self.type_line(),
            "oracle_text": self.oracle_text(),
            "cmc": self.cmc(),
            "colors": self.colors(),
            "color_identity": self.color_identity(),
            "keywords": self.keywords(),
            "rarity": self.rarity(),
            "prices": self.prices(),
            "legalities": self.legalities(),
            "edhrec_rank": self.edhrec_rank().map(Value::from).unwrap_or(Value::Null),
            "released_at": self.released_at(),
            "power": self.power().map(Value::from).unwrap_or(Value::Null),
            "toughness": self.toughness().map(Value::from).unwrap_or(Value::Null),
            "game_changer": self.game_changer(),
            "image_uri": self.raw.get("image_uris").and_then(|i| i.get("normal")).cloned().unwrap_or(Value::Null),
        })
    }
}

fn arr_strings(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(|x| x.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
        .unwrap_or_default()
}

fn stat_f64(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(|x| {
        x.as_f64()
            .or_else(|| x.as_i64().map(|i| i as f64))
            .or_else(|| x.as_str().and_then(|s| s.parse().ok()))
    })
}

fn jstr(v: &Value, key: &str) -> String {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

pub fn insert_card(conn: &Connection, card: &Value) -> Result<()> {
    let name = jstr(card, "name");
    if name.trim().is_empty() {
        return Err(anyhow!("invalid card: missing name"));
    }
    let id = {
        let raw_id = jstr(card, "id");
        if raw_id.is_empty() {
            format!("import:{}", slugify(&name))
        } else {
            raw_id
        }
    };
    conn.execute(
        "INSERT OR REPLACE INTO cards
         (id, oracle_id, name, set_code, collector_number, mana_cost, type_line, oracle_text,
          cmc, color_identity, keywords, rarity, prices, legalities, edhrec_rank, released_at,
          game_changer, power, toughness, data)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20)",
        params![
            id,
            jstr(card, "oracle_id"),
            name,
            jstr(card, "set"),
            jstr(card, "collector_number"),
            jstr(card, "mana_cost"),
            jstr(card, "type_line"),
            jstr(card, "oracle_text"),
            card.get("cmc").and_then(|v| v.as_f64()).unwrap_or(0.0),
            serde_json::to_string(&arr_strings(card, "color_identity"))?,
            serde_json::to_string(&arr_strings(card, "keywords"))?,
            jstr(card, "rarity"),
            serde_json::to_string(card.get("prices").unwrap_or(&json!({})))?,
            serde_json::to_string(card.get("legalities").unwrap_or(&json!({})))?,
            card.get("edhrec_rank").and_then(|v| v.as_i64()),
            jstr(card, "released_at"),
            if card.get("game_changer").and_then(|v| v.as_bool()).unwrap_or(false) { 1i64 } else { 0i64 },
            card.get("power").map(|v| v.to_string().trim_matches('"').to_string()),
            card.get("toughness").map(|v| v.to_string().trim_matches('"').to_string()),
            serde_json::to_string(card)?,
        ],
    )?;
    Ok(())
}

fn insert_set(conn: &Connection, s: &Value) -> Result<()> {
    let code = jstr(s, "code");
    if code.is_empty() {
        return Err(anyhow!("invalid set: missing code"));
    }
    conn.execute(
        "INSERT OR REPLACE INTO sets (code,name,set_type,released_at,card_count,data) VALUES (?1,?2,?3,?4,?5,?6)",
        params![
            code,
            jstr(s, "name"),
            jstr(s, "set_type"),
            jstr(s, "released_at"),
            s.get("card_count").and_then(|v| v.as_i64()).unwrap_or(0),
            serde_json::to_string(s)?,
        ],
    )?;
    Ok(())
}

fn insert_combo(conn: &Connection, c: &Value) -> Result<()> {
    let id = jstr(c, "id");
    if id.is_empty() || !c.get("cards").map(|v| v.is_array()).unwrap_or(false) {
        return Err(anyhow!("invalid combo: requires id and cards array"));
    }
    conn.execute(
        "INSERT OR REPLACE INTO combos (id,cards,results,color_identity,bracket,description,data) VALUES (?1,?2,?3,?4,?5,?6,?7)",
        params![
            id,
            serde_json::to_string(c.get("cards").unwrap_or(&json!([])))?,
            serde_json::to_string(c.get("results").unwrap_or(&json!([])))?,
            serde_json::to_string(&arr_strings(c, "color_identity"))?,
            c.get("bracket").and_then(|v| v.as_i64()).unwrap_or(1),
            jstr(c, "description"),
            serde_json::to_string(c)?,
        ],
    )?;
    Ok(())
}

fn insert_edhrec_staple(conn: &Connection, s: &Value) -> Result<()> {
    let commander = jstr(s, "commander");
    let name = jstr(s, "name");
    if commander.is_empty() || name.is_empty() {
        return Err(anyhow!("invalid edhrec staple: requires commander and name"));
    }
    conn.execute(
        "INSERT OR REPLACE INTO edhrec_staples (commander,name,synergy,inclusion,num_decks) VALUES (?1,?2,?3,?4,?5)",
        params![
            commander,
            name,
            s.get("synergy").and_then(|v| v.as_f64()).unwrap_or(0.0),
            s.get("inclusion").and_then(|v| v.as_f64()).unwrap_or(0.0),
            s.get("num_decks").and_then(|v| v.as_i64()).unwrap_or(0),
        ],
    )?;
    Ok(())
}

fn insert_moxfield_deck(conn: &Connection, d: &Value) -> Result<()> {
    let id = jstr(d, "id");
    if id.is_empty() {
        return Err(anyhow!("invalid moxfield deck: missing id"));
    }
    conn.execute(
        "INSERT OR REPLACE INTO moxfield_decks (id,name,format,author,created_at,updated_at,data) VALUES (?1,?2,?3,?4,?5,?6,?7)",
        params![
            id,
            jstr(d, "name"),
            jstr(d, "format"),
            jstr(d, "author"),
            jstr(d, "created_at"),
            jstr(d, "updated_at"),
            serde_json::to_string(d)?,
        ],
    )?;
    Ok(())
}

fn insert_tournament(conn: &Connection, t: &Value) -> Result<()> {
    let id = jstr(t, "id");
    if id.is_empty() {
        return Err(anyhow!("invalid tournament: missing id"));
    }
    conn.execute(
        "INSERT OR REPLACE INTO spicerack_tournaments (id,event_format,name,date,player_count,data) VALUES (?1,?2,?3,?4,?5,?6)",
        params![
            id,
            jstr(t, "event_format"),
            jstr(t, "name"),
            jstr(t, "date"),
            t.get("player_count").and_then(|v| v.as_i64()).unwrap_or(0),
            serde_json::to_string(t)?,
        ],
    )?;
    Ok(())
}

fn insert_standing(conn: &Connection, s: &Value) -> Result<()> {
    let tid = jstr(s, "tournament_id");
    if tid.is_empty() {
        return Err(anyhow!("invalid standing: missing tournament_id"));
    }
    conn.execute(
        "INSERT OR REPLACE INTO spicerack_standings (tournament_id,rank,player,record,decklist_id,archetype,data) VALUES (?1,?2,?3,?4,?5,?6,?7)",
        params![
            tid,
            s.get("rank").and_then(|v| v.as_i64()).unwrap_or(0),
            jstr(s, "player"),
            jstr(s, "record"),
            jstr(s, "decklist_id"),
            jstr(s, "archetype"),
            serde_json::to_string(s)?,
        ],
    )?;
    Ok(())
}

fn insert_decklist(conn: &Connection, d: &Value) -> Result<()> {
    let id = jstr(d, "id");
    if id.is_empty() {
        return Err(anyhow!("invalid decklist: missing id"));
    }
    conn.execute(
        "INSERT OR REPLACE INTO spicerack_decklists (id,tournament_id,player,archetype,data) VALUES (?1,?2,?3,?4,?5)",
        params![
            id,
            jstr(d, "tournament_id"),
            jstr(d, "player"),
            jstr(d, "archetype"),
            serde_json::to_string(d)?,
        ],
    )?;
    Ok(())
}

fn insert_goldfish_archetype(conn: &Connection, format: &str, a: &Value) -> Result<()> {
    let slug = {
        let s = jstr(a, "slug");
        if s.is_empty() {
            slugify(&jstr(a, "archetype"))
        } else {
            s
        }
    };
    conn.execute(
        "INSERT OR REPLACE INTO goldfish_archetypes
         (format,slug,name,meta_share,deck_count,price_paper,colors,decklist,sideboard,data)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        params![
            format,
            slug,
            jstr(a, "archetype"),
            a.get("meta_share").and_then(|v| v.as_f64()).unwrap_or(0.0),
            a.get("deck_count").and_then(|v| v.as_i64()).unwrap_or(0),
            a.get("price_paper").and_then(|v| v.as_f64()).unwrap_or(0.0),
            serde_json::to_string(a.get("colors").unwrap_or(&json!([])))?,
            serde_json::to_string(a.get("decklist").unwrap_or(&json!([])))?,
            serde_json::to_string(a.get("sideboard").unwrap_or(&json!([])))?,
            serde_json::to_string(a)?,
        ],
    )?;
    Ok(())
}

fn insert_goldfish_staple(conn: &Connection, format: &str, s: &Value) -> Result<()> {
    let name = jstr(s, "name");
    if name.is_empty() {
        return Err(anyhow!("invalid goldfish staple: missing name"));
    }
    conn.execute(
        "INSERT OR REPLACE INTO goldfish_staples (format,name,inclusion_pct,decks) VALUES (?1,?2,?3,?4)",
        params![
            format,
            name,
            s.get("inclusion_pct").and_then(|v| v.as_f64()).unwrap_or(0.0),
            s.get("decks").and_then(|v| v.as_i64()).unwrap_or(0),
        ],
    )?;
    Ok(())
}

fn insert_rule(conn: &Connection, r: &Value) -> Result<()> {
    let number = jstr(r, "number");
    if number.is_empty() {
        return Err(anyhow!("invalid rule: missing number"));
    }
    conn.execute(
        "INSERT OR REPLACE INTO rules (number,section,title,text,data) VALUES (?1,?2,?3,?4,?5)",
        params![
            number,
            jstr(r, "section"),
            jstr(r, "title"),
            jstr(r, "text"),
            serde_json::to_string(r)?,
        ],
    )?;
    Ok(())
}

fn insert_glossary(conn: &Connection, g: &Value) -> Result<()> {
    let term = jstr(g, "term");
    if term.is_empty() {
        return Err(anyhow!("invalid glossary: missing term"));
    }
    conn.execute(
        "INSERT OR REPLACE INTO glossary (term,definition,data) VALUES (?1,?2,?3)",
        params![term, jstr(g, "definition"), serde_json::to_string(g)?],
    )?;
    Ok(())
}

fn insert_keyword(conn: &Connection, k: &Value) -> Result<()> {
    let name = jstr(k, "name");
    if name.is_empty() {
        return Err(anyhow!("invalid keyword: missing name"));
    }
    conn.execute(
        "INSERT OR REPLACE INTO keywords (name,rule,data) VALUES (?1,?2,?3)",
        params![name, jstr(k, "rule"), serde_json::to_string(k)?],
    )?;
    Ok(())
}

fn table_count(conn: &Connection, table: &str) -> Result<i64> {
    Ok(conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))?)
}

fn record_embedded(conn: &Connection, data_dir: &Path, name: &str, content: &str) -> Result<()> {
    let key = format!("fixture:{name}");
    let existing: Option<String> = conn
        .query_row("SELECT value FROM meta WHERE key = ?1", [&key], |r| r.get(0))
        .ok();
    if existing.is_some() {
        return Ok(());
    }
    let sha = sha256_hex(content.as_bytes());
    let bytes = content.len();
    conn.execute(
        "INSERT OR REPLACE INTO meta(key,value) VALUES (?1,?2)",
        params![key, sha],
    )?;
    conn.execute(
        "INSERT INTO imports(source,sha256,bytes) VALUES (?1,?2,?3)",
        params![format!("embedded:fixtures/{name}"), sha, bytes as i64],
    )?;
    record_provenance(data_dir, &format!("embedded:fixtures/{name}"), &sha, bytes)?;
    Ok(())
}

pub fn seed_if_empty(conn: &mut Connection, data_dir: &Path) -> Result<()> {
    if table_count(conn, "cards")? == 0 {
        let content = FIXTURE_FILES.iter().find(|(n, _)| *n == "cards.jsonl").unwrap().1;
        for (idx, line) in content.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let card: Value = serde_json::from_str(line)
                .with_context(|| format!("parse fixture cards.jsonl line {}", idx + 1))?;
            insert_card(conn, &card)?;
        }
    }
    if table_count(conn, "sets")? == 0 {
        let content = FIXTURE_FILES.iter().find(|(n, _)| *n == "sets.json").unwrap().1;
        let sets: Value = serde_json::from_str(content)?;
        if let Some(arr) = sets.as_array() {
            for s in arr {
                insert_set(conn, s)?;
            }
        }
    }
    if table_count(conn, "rulings")? == 0 {
        let content = FIXTURE_FILES.iter().find(|(n, _)| *n == "rulings.json").unwrap().1;
        let obj: Value = serde_json::from_str(content)?;
        if let Some(map) = obj.as_object() {
            for (name, rulings) in map {
                if let Some(arr) = rulings.as_array() {
                    for r in arr {
                        let card_id = {
                            let oid = jstr(r, "oracle_id");
                            if oid.is_empty() { name.clone() } else { oid }
                        };
                        conn.execute(
                            "INSERT INTO rulings(card_id,name,published_at,source,comment,data) VALUES (?1,?2,?3,?4,?5,?6)",
                            params![
                                card_id,
                                name,
                                jstr(r, "published_at"),
                                jstr(r, "source"),
                                jstr(r, "comment"),
                                serde_json::to_string(r)?,
                            ],
                        )?;
                    }
                }
            }
        }
    }
    if table_count(conn, "combos")? == 0 {
        let content = FIXTURE_FILES.iter().find(|(n, _)| *n == "combos.json").unwrap().1;
        let doc: Value = serde_json::from_str(content)?;
        if let Some(arr) = doc.get("combos").and_then(|v| v.as_array()) {
            for c in arr {
                insert_combo(conn, c)?;
            }
        }
    }
    if table_count(conn, "draft_ratings")? == 0 {
        let content = FIXTURE_FILES.iter().find(|(n, _)| *n == "draft.json").unwrap().1;
        let doc: Value = serde_json::from_str(content)?;
        if let Some(sets) = doc.get("sets").and_then(|v| v.as_object()) {
            for (set_code, set) in sets {
                if let Some(arr) = set.get("ratings").and_then(|v| v.as_array()) {
                    for r in arr {
                        conn.execute(
                            "INSERT OR REPLACE INTO draft_ratings(set_code,name,color,rarity,gih_wr,alsa,iwd,game_count)
                             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                            params![
                                set_code,
                                jstr(r, "name"),
                                jstr(r, "color"),
                                jstr(r, "rarity"),
                                r.get("gih_wr").and_then(|v| v.as_f64()).unwrap_or(0.0),
                                r.get("alsa").and_then(|v| v.as_f64()).unwrap_or(0.0),
                                r.get("iwd").and_then(|v| v.as_f64()).unwrap_or(0.0),
                                r.get("game_count").and_then(|v| v.as_i64()).unwrap_or(0),
                            ],
                        )?;
                    }
                }
                if let Some(arr) = set.get("archetypes").and_then(|v| v.as_array()) {
                    for a in arr {
                        conn.execute(
                            "INSERT OR REPLACE INTO draft_archetypes(set_code,colors,wins,games) VALUES (?1,?2,?3,?4)",
                            params![
                                set_code,
                                jstr(a, "colors"),
                                a.get("wins").and_then(|v| v.as_i64()).unwrap_or(0),
                                a.get("games").and_then(|v| v.as_i64()).unwrap_or(0),
                            ],
                        )?;
                    }
                }
            }
        }
    }
    if table_count(conn, "edhrec_staples")? == 0 {
        let content = FIXTURE_FILES.iter().find(|(n, _)| *n == "edhrec.json").unwrap().1;
        let doc: Value = serde_json::from_str(content)?;
        if let Some(arr) = doc.get("staples").and_then(|v| v.as_array()) {
            for s in arr {
                insert_edhrec_staple(conn, s)?;
            }
        }
    }
    if table_count(conn, "moxfield_decks")? == 0 {
        let content = FIXTURE_FILES.iter().find(|(n, _)| *n == "moxfield.json").unwrap().1;
        let doc: Value = serde_json::from_str(content)?;
        if let Some(arr) = doc.get("decks").and_then(|v| v.as_array()) {
            for d in arr {
                insert_moxfield_deck(conn, d)?;
            }
        }
    }
    if table_count(conn, "spicerack_tournaments")? == 0 {
        let content = FIXTURE_FILES.iter().find(|(n, _)| *n == "spicerack.json").unwrap().1;
        let doc: Value = serde_json::from_str(content)?;
        if let Some(arr) = doc.get("tournaments").and_then(|v| v.as_array()) {
            for t in arr {
                insert_tournament(conn, t)?;
            }
        }
        if let Some(arr) = doc.get("standings").and_then(|v| v.as_array()) {
            for s in arr {
                insert_standing(conn, s)?;
            }
        }
        if let Some(arr) = doc.get("decklists").and_then(|v| v.as_array()) {
            for d in arr {
                insert_decklist(conn, d)?;
            }
        }
    }
    if table_count(conn, "goldfish_archetypes")? == 0 {
        let content = FIXTURE_FILES.iter().find(|(n, _)| *n == "goldfish.json").unwrap().1;
        let doc: Value = serde_json::from_str(content)?;
        if let Some(meta) = doc.get("metagame").and_then(|v| v.as_object()) {
            for (format, arr) in meta {
                if let Some(list) = arr.as_array() {
                    for a in list {
                        insert_goldfish_archetype(conn, format, a)?;
                    }
                }
            }
        }
        if let Some(st) = doc.get("staples").and_then(|v| v.as_object()) {
            for (format, arr) in st {
                if let Some(list) = arr.as_array() {
                    for s in list {
                        insert_goldfish_staple(conn, format, s)?;
                    }
                }
            }
        }
    }
    if table_count(conn, "rules")? == 0 {
        let content = FIXTURE_FILES.iter().find(|(n, _)| *n == "rules.json").unwrap().1;
        let doc: Value = serde_json::from_str(content)?;
        if let Some(arr) = doc.get("rules").and_then(|v| v.as_array()) {
            for r in arr {
                insert_rule(conn, r)?;
            }
        }
        if let Some(arr) = doc.get("glossary").and_then(|v| v.as_array()) {
            for g in arr {
                insert_glossary(conn, g)?;
            }
        }
        if let Some(arr) = doc.get("keywords").and_then(|v| v.as_array()) {
            for k in arr {
                insert_keyword(conn, k)?;
            }
        }
    }
    for (name, content) in FIXTURE_FILES {
        record_embedded(conn, data_dir, name, content)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Loaders
// ---------------------------------------------------------------------------

pub fn load_cards(conn: &Connection) -> Result<Vec<Card>> {
    let mut stmt = conn.prepare("SELECT data FROM cards ORDER BY name COLLATE NOCASE")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        let txt = row?;
        let v: Value = serde_json::from_str(&txt)?;
        out.push(Card::from_value(&v));
    }
    Ok(out)
}

pub fn load_sets(conn: &Connection) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare("SELECT data FROM sets ORDER BY code")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(serde_json::from_str(&row?)?);
    }
    Ok(out)
}

pub fn load_rulings(conn: &Connection, name: &str) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare("SELECT data FROM rulings WHERE lower(name) = lower(?1) ORDER BY id")?;
    let rows = stmt.query_map([name], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(serde_json::from_str(&row?)?);
    }
    Ok(out)
}

pub fn load_combos(conn: &Connection) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare("SELECT data FROM combos ORDER BY id")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(serde_json::from_str(&row?)?);
    }
    Ok(out)
}

pub fn load_draft_ratings(conn: &Connection, set_code: &str) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare(
        "SELECT name,color,rarity,gih_wr,alsa,iwd,game_count FROM draft_ratings WHERE set_code = ?1 ORDER BY gih_wr DESC, name",
    )?;
    let rows = stmt.query_map([set_code.to_lowercase()], |r| {
        Ok(json!({
            "name": r.get::<_, String>(0)?,
            "color": r.get::<_, String>(1)?,
            "rarity": r.get::<_, String>(2)?,
            "gih_wr": r.get::<_, f64>(3)?,
            "alsa": r.get::<_, f64>(4)?,
            "iwd": r.get::<_, f64>(5)?,
            "game_count": r.get::<_, i64>(6)?,
        }))
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub fn load_draft_archetypes(conn: &Connection, set_code: &str) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare(
        "SELECT colors,wins,games FROM draft_archetypes WHERE set_code = ?1 ORDER BY CAST(wins AS REAL)/games DESC, colors",
    )?;
    let rows = stmt.query_map([set_code.to_lowercase()], |r| {
        let wins = r.get::<_, i64>(1)?;
        let games = r.get::<_, i64>(2)?;
        let wr = if games > 0 { wins as f64 / games as f64 } else { 0.0 };
        Ok(json!({
            "colors": r.get::<_, String>(0)?,
            "wins": wins,
            "games": games,
            "win_rate": (wr * 10000.0).round() / 10000.0,
        }))
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub fn load_staples(conn: &Connection, commander: &str) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare(
        "SELECT name,synergy,inclusion,num_decks FROM edhrec_staples WHERE lower(commander) = lower(?1) ORDER BY inclusion DESC, synergy DESC, name",
    )?;
    let rows = stmt.query_map([commander], |r| {
        Ok(json!({
            "name": r.get::<_, String>(0)?,
            "synergy": r.get::<_, f64>(1)?,
            "inclusion": r.get::<_, f64>(2)?,
            "num_decks": r.get::<_, i64>(3)?,
        }))
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub fn load_moxfield_decks(conn: &Connection) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare("SELECT data FROM moxfield_decks ORDER BY id")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(serde_json::from_str(&row?)?);
    }
    Ok(out)
}

pub fn load_tournaments(conn: &Connection, event_format: &str) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare(
        "SELECT data FROM spicerack_tournaments WHERE lower(event_format) = lower(?1) ORDER BY date DESC, id",
    )?;
    let rows = stmt.query_map([event_format], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(serde_json::from_str(&row?)?);
    }
    Ok(out)
}

pub fn load_all_tournaments(conn: &Connection) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare("SELECT data FROM spicerack_tournaments ORDER BY date DESC, id")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(serde_json::from_str(&row?)?);
    }
    Ok(out)
}

pub fn load_standings(conn: &Connection, tournament_id: &str) -> Result<Vec<Value>> {
    let mut stmt =
        conn.prepare("SELECT data FROM spicerack_standings WHERE tournament_id = ?1 ORDER BY rank")?;
    let rows = stmt.query_map([tournament_id], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(serde_json::from_str(&row?)?);
    }
    Ok(out)
}

pub fn load_decklists_for_format(conn: &Connection, event_format: &str) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare(
        "SELECT d.data FROM spicerack_decklists d JOIN spicerack_tournaments t ON t.id = d.tournament_id
         WHERE lower(t.event_format) = lower(?1) ORDER BY t.date DESC, d.id",
    )?;
    let rows = stmt.query_map([event_format], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(serde_json::from_str(&row?)?);
    }
    Ok(out)
}

pub fn load_decklist_by_id(conn: &Connection, id: &str) -> Result<Option<Value>> {
    let txt: Option<String> = conn
        .query_row("SELECT data FROM spicerack_decklists WHERE id = ?1", [id], |r| r.get(0))
        .ok();
    match txt {
        Some(t) => Ok(Some(serde_json::from_str(&t)?)),
        None => Ok(None),
    }
}

pub fn load_goldfish_metagame(conn: &Connection, format: &str) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare(
        "SELECT data FROM goldfish_archetypes WHERE lower(format) = lower(?1) ORDER BY meta_share DESC, name",
    )?;
    let rows = stmt.query_map([format], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(serde_json::from_str(&row?)?);
    }
    Ok(out)
}

pub fn load_goldfish_staples(conn: &Connection, format: &str) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare(
        "SELECT name,inclusion_pct,decks FROM goldfish_staples WHERE lower(format) = lower(?1) ORDER BY inclusion_pct DESC, name",
    )?;
    let rows = stmt.query_map([format], |r| {
        Ok(json!({
            "name": r.get::<_, String>(0)?,
            "inclusion_pct": r.get::<_, f64>(1)?,
            "decks": r.get::<_, i64>(2)?,
        }))
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub fn load_rules(conn: &Connection) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare("SELECT data FROM rules ORDER BY number")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(serde_json::from_str(&row?)?);
    }
    Ok(out)
}

pub fn load_glossary(conn: &Connection) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare("SELECT data FROM glossary ORDER BY term")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(serde_json::from_str(&row?)?);
    }
    Ok(out)
}

pub fn load_keywords(conn: &Connection) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare("SELECT data FROM keywords ORDER BY name")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(serde_json::from_str(&row?)?);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Export / import / provenance
// ---------------------------------------------------------------------------

pub fn export_bundle(conn: &Connection) -> Result<Value> {
    let mut doc = serde_json::Map::new();
    doc.insert("schema".into(), json!("port-p17-mtg-mcp-server.export.v1"));
    doc.insert("cards".into(), Value::Array(load_cards(conn)?.iter().map(|c| c.raw.clone()).collect()));
    doc.insert("sets".into(), Value::Array(load_sets(conn)?));
    doc.insert("combos".into(), Value::Array(load_combos(conn)?));

    let mut ruling_stmt = conn.prepare("SELECT data FROM rulings ORDER BY id")?;
    let rulings: Vec<Value> = ruling_stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .filter_map(|r| r.ok())
        .filter_map(|t| serde_json::from_str(&t).ok())
        .collect();
    doc.insert("rulings".into(), Value::Array(rulings));

    let mut draft_sets = serde_json::Map::new();
    let mut set_stmt = conn.prepare("SELECT DISTINCT set_code FROM draft_ratings ORDER BY set_code")?;
    let set_codes: Vec<String> = set_stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .filter_map(|r| r.ok())
        .collect();
    for sc in set_codes {
        draft_sets.insert(
            sc.clone(),
            json!({
                "ratings": load_draft_ratings(conn, &sc)?,
                "archetypes": load_draft_archetypes(conn, &sc)?.iter().map(|a| json!({
                    "colors": a["colors"],
                    "wins": a["wins"],
                    "games": a["games"],
                })).collect::<Vec<_>>(),
            }),
        );
    }
    doc.insert("draft".into(), json!({"sets": Value::Object(draft_sets)}));

    let mut staple_stmt = conn.prepare(
        "SELECT commander,name,synergy,inclusion,num_decks FROM edhrec_staples ORDER BY commander,name",
    )?;
    let staples: Vec<Value> = staple_stmt
        .query_map([], |r| {
            Ok(json!({
                "commander": r.get::<_, String>(0)?,
                "name": r.get::<_, String>(1)?,
                "synergy": r.get::<_, f64>(2)?,
                "inclusion": r.get::<_, f64>(3)?,
                "num_decks": r.get::<_, i64>(4)?,
            }))
        })?
        .filter_map(|r| r.ok())
        .collect();
    doc.insert("edhrec".into(), json!({"staples": staples}));
    doc.insert("moxfield".into(), json!({"decks": load_moxfield_decks(conn)?}));

    let mut stmt = conn.prepare("SELECT data FROM spicerack_standings ORDER BY tournament_id, rank")?;
    let standings: Vec<Value> = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .filter_map(|r| r.ok())
        .filter_map(|t| serde_json::from_str(&t).ok())
        .collect();
    let mut stmt2 = conn.prepare("SELECT data FROM spicerack_decklists ORDER BY id")?;
    let decklists: Vec<Value> = stmt2
        .query_map([], |r| r.get::<_, String>(0))?
        .filter_map(|r| r.ok())
        .filter_map(|t| serde_json::from_str(&t).ok())
        .collect();
    doc.insert(
        "spicerack".into(),
        json!({
            "tournaments": load_all_tournaments(conn)?,
            "standings": standings,
            "decklists": decklists,
        }),
    );

    let mut meta_map = serde_json::Map::new();
    let mut fmt_stmt = conn.prepare("SELECT DISTINCT format FROM goldfish_archetypes ORDER BY format")?;
    let formats: Vec<String> = fmt_stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .filter_map(|r| r.ok())
        .collect();
    for fmt in formats {
        meta_map.insert(fmt.clone(), Value::Array(load_goldfish_metagame(conn, &fmt)?));
    }
    let mut staple_map = serde_json::Map::new();
    let mut fmt_stmt2 = conn.prepare("SELECT DISTINCT format FROM goldfish_staples ORDER BY format")?;
    let formats2: Vec<String> = fmt_stmt2
        .query_map([], |r| r.get::<_, String>(0))?
        .filter_map(|r| r.ok())
        .collect();
    for fmt in formats2 {
        staple_map.insert(fmt.clone(), Value::Array(load_goldfish_staples(conn, &fmt)?));
    }
    doc.insert(
        "goldfish".into(),
        json!({"metagame": Value::Object(meta_map), "staples": Value::Object(staple_map)}),
    );
    doc.insert(
        "rules".into(),
        json!({"rules": load_rules(conn)?, "glossary": load_glossary(conn)?, "keywords": load_keywords(conn)?}),
    );
    Ok(Value::Object(doc))
}

pub fn import_bundle(conn: &mut Connection, data_dir: &Path, raw: &str, source: &str) -> Result<Value> {
    let doc: Value = serde_json::from_str(raw).context("parse import JSON")?;
    let sha = sha256_hex(raw.as_bytes());
    let mut counts = serde_json::Map::new();
    if let Some(arr) = doc.as_array() {
        let mut n = 0;
        for card in arr {
            if card.get("name").and_then(|v| v.as_str()).unwrap_or("").trim().is_empty() {
                return Err(anyhow!("invalid import payload: card missing name"));
            }
            insert_card(conn, card)?;
            n += 1;
        }
        counts.insert("cards".into(), json!(n));
    } else if let Some(obj) = doc.as_object() {
        let mut recognized = false;
        let mut card_count = 0usize;
        if let Some(cards) = obj.get("cards") {
            let arr = cards.as_array().ok_or_else(|| anyhow!("invalid import payload: cards must be an array"))?;
            for card in arr {
                if card.get("name").and_then(|v| v.as_str()).unwrap_or("").trim().is_empty() {
                    return Err(anyhow!("invalid import payload: card missing name"));
                }
                insert_card(conn, card)?;
                card_count += 1;
            }
            recognized = true;
        }
        counts.insert("cards".into(), json!(card_count));
        if let Some(sets) = obj.get("sets").and_then(|v| v.as_array()) {
            for s in sets {
                insert_set(conn, s)?;
            }
            counts.insert("sets".into(), json!(sets.len()));
            recognized = true;
        }
        if let Some(combos) = obj.get("combos").and_then(|v| v.as_array()) {
            for c in combos {
                insert_combo(conn, c)?;
            }
            counts.insert("combos".into(), json!(combos.len()));
            recognized = true;
        }
        if let Some(draft) = obj.get("draft").and_then(|v| v.get("sets")).and_then(|v| v.as_object()) {
            let mut n = 0;
            for (set_code, set) in draft {
                if let Some(arr) = set.get("ratings").and_then(|v| v.as_array()) {
                    for r in arr {
                        conn.execute(
                            "INSERT OR REPLACE INTO draft_ratings(set_code,name,color,rarity,gih_wr,alsa,iwd,game_count)
                             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                            params![
                                set_code,
                                jstr(r, "name"),
                                jstr(r, "color"),
                                jstr(r, "rarity"),
                                r.get("gih_wr").and_then(|v| v.as_f64()).unwrap_or(0.0),
                                r.get("alsa").and_then(|v| v.as_f64()).unwrap_or(0.0),
                                r.get("iwd").and_then(|v| v.as_f64()).unwrap_or(0.0),
                                r.get("game_count").and_then(|v| v.as_i64()).unwrap_or(0),
                            ],
                        )?;
                        n += 1;
                    }
                }
                if let Some(arr) = set.get("archetypes").and_then(|v| v.as_array()) {
                    for a in arr {
                        conn.execute(
                            "INSERT OR REPLACE INTO draft_archetypes(set_code,colors,wins,games) VALUES (?1,?2,?3,?4)",
                            params![
                                set_code,
                                jstr(a, "colors"),
                                a.get("wins").and_then(|v| v.as_i64()).unwrap_or(0),
                                a.get("games").and_then(|v| v.as_i64()).unwrap_or(0),
                            ],
                        )?;
                    }
                }
            }
            counts.insert("draft_ratings".into(), json!(n));
            recognized = true;
        }
        if let Some(staples) = obj.get("edhrec").and_then(|v| v.get("staples")).and_then(|v| v.as_array()) {
            for s in staples {
                insert_edhrec_staple(conn, s)?;
            }
            counts.insert("edhrec_staples".into(), json!(staples.len()));
            recognized = true;
        }
        if let Some(decks) = obj.get("moxfield").and_then(|v| v.get("decks")).and_then(|v| v.as_array()) {
            for d in decks {
                insert_moxfield_deck(conn, d)?;
            }
            counts.insert("moxfield_decks".into(), json!(decks.len()));
            recognized = true;
        }
        if let Some(sp) = obj.get("spicerack") {
            let mut n = 0;
            if let Some(arr) = sp.get("tournaments").and_then(|v| v.as_array()) {
                for t in arr {
                    insert_tournament(conn, t)?;
                    n += 1;
                }
            }
            if let Some(arr) = sp.get("standings").and_then(|v| v.as_array()) {
                for s in arr {
                    insert_standing(conn, s)?;
                }
            }
            if let Some(arr) = sp.get("decklists").and_then(|v| v.as_array()) {
                for d in arr {
                    insert_decklist(conn, d)?;
                }
            }
            counts.insert("spicerack_tournaments".into(), json!(n));
            recognized = true;
        }
        if let Some(gf) = obj.get("goldfish") {
            if let Some(meta) = gf.get("metagame").and_then(|v| v.as_object()) {
                for (format, arr) in meta {
                    if let Some(list) = arr.as_array() {
                        for a in list {
                            insert_goldfish_archetype(conn, format, a)?;
                        }
                    }
                }
            }
            if let Some(st) = gf.get("staples").and_then(|v| v.as_object()) {
                for (format, arr) in st {
                    if let Some(list) = arr.as_array() {
                        for s in list {
                            insert_goldfish_staple(conn, format, s)?;
                        }
                    }
                }
            }
            recognized = true;
            counts.insert("goldfish".into(), json!(true));
        }
        if let Some(rules) = obj.get("rules") {
            if let Some(arr) = rules.get("rules").and_then(|v| v.as_array()) {
                for r in arr {
                    insert_rule(conn, r)?;
                }
            }
            if let Some(arr) = rules.get("glossary").and_then(|v| v.as_array()) {
                for g in arr {
                    insert_glossary(conn, g)?;
                }
            }
            if let Some(arr) = rules.get("keywords").and_then(|v| v.as_array()) {
                for k in arr {
                    insert_keyword(conn, k)?;
                }
            }
            recognized = true;
            counts.insert("rules".into(), json!(true));
        }
        if !recognized {
            return Err(anyhow!(
                "invalid import payload: expected a JSON array of cards or an object containing cards, sets, combos, draft, edhrec, moxfield, spicerack, goldfish or rules"
            ));
        }
    } else {
        return Err(anyhow!("invalid import payload: expected JSON object or array"));
    }
    conn.execute(
        "INSERT INTO imports(source,sha256,bytes) VALUES (?1,?2,?3)",
        params![source, sha, raw.len() as i64],
    )?;
    conn.execute(
        "INSERT OR REPLACE INTO meta(key,value) VALUES ('last_import_sha256',?1)",
        [&sha],
    )?;
    record_provenance(data_dir, source, &sha, raw.len())?;
    Ok(json!({"imported": Value::Object(counts), "sha256": sha, "bytes": raw.len(), "source": source}))
}

pub fn provenance_value(conn: &Connection) -> Result<Value> {
    let mut stmt = conn.prepare("SELECT source,sha256,bytes,imported_at FROM imports ORDER BY id")?;
    let rows = stmt.query_map([], |r| {
        Ok(json!({
            "source": r.get::<_, String>(0)?,
            "sha256": r.get::<_, String>(1)?,
            "bytes": r.get::<_, i64>(2)?,
            "imported_at": r.get::<_, String>(3)?,
        }))
    })?;
    let mut imports = Vec::new();
    for row in rows {
        imports.push(row?);
    }
    let fixtures: Vec<Value> = FIXTURE_FILES
        .iter()
        .map(|(name, content)| {
            json!({"name": name, "sha256": sha256_hex(content.as_bytes()), "bytes": content.len()})
        })
        .collect();
    Ok(json!({"port": "p17-mtg-mcp-server", "imports": imports, "fixtures": fixtures}))
}

pub fn db_counts(conn: &Connection) -> Value {
    let mut map = serde_json::Map::new();
    for t in [
        "cards", "sets", "rulings", "combos", "draft_ratings", "edhrec_staples", "moxfield_decks",
        "spicerack_tournaments", "goldfish_archetypes", "rules", "glossary", "keywords",
    ] {
        let n: i64 = conn
            .query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get(0))
            .unwrap_or(0);
        map.insert(t.to_string(), json!(n));
    }
    Value::Object(map)
}

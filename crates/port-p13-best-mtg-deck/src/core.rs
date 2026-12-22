//! P13 — clean-room Best-MTG-Deck domain logic.
//!
//! Behavior port of ElLorans/Best-MTG-Deck + 8ullyMaguire best_deck_local:
//! collection line parsing, cost-to-complete per format tier, USD/EUR prices,
//! rarity/type metadata, deck parser/formatter, MTGA plain-text export and
//! Arena wildcard accounting. State is SQLite under `--data-dir`; data comes
//! only from embedded fixtures or explicit user imports.

use crate::{PortErr, FIXTURE_CARDS, FIXTURE_FORMATS};
use anyhow::Result as AnyResult;
use port_core::{open_db, record_provenance, sha256_hex};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

pub const MIGRATION: (&str, &str) = ("0001_init", include_str!("../migrations/0001_init.sql"));
pub const PORT_ID: &str = "p13-best-mtg-deck";
pub const BASIC_LANDS: [(&str, i64); 5] = [
    ("island", 25),
    ("mountain", 25),
    ("swamp", 25),
    ("plains", 25),
    ("forest", 25),
];
pub const BASIC_LAND_NAMES: [&str; 5] = ["forest", "swamp", "mountain", "plains", "island"];

#[derive(Clone, Debug)]
pub struct Card {
    pub name: String,
    pub rarity: Option<String>,
    pub card_type: String,
    pub prices_usd: f64,
    pub prices_eur: f64,
}

impl Card {
    pub fn price(&self, currency: &str) -> f64 {
        if currency == "usd" {
            self.prices_usd
        } else {
            self.prices_eur
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "name": self.name,
            "rarity": self.rarity,
            "card_type": self.card_type,
            "prices_usd": self.prices_usd,
            "prices_eur": self.prices_eur,
        })
    }
}

#[derive(Clone, Debug)]
pub struct FormatRow {
    pub name: String,
    pub arena: bool,
}

// ---------------------------------------------------------------------------
// Storage and fixture seeding
// ---------------------------------------------------------------------------

pub fn open_store(data_dir: &Path) -> AnyResult<Connection> {
    let conn = open_db(data_dir, &[MIGRATION])?;
    seed_fixtures(&conn, data_dir)?;
    Ok(conn)
}

fn seed_fixtures(conn: &Connection, data_dir: &Path) -> AnyResult<()> {
    let card_count: i64 = conn.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0))?;
    if card_count == 0 {
        let doc: Value = serde_json::from_str(FIXTURE_CARDS)?;
        let cards = doc["cards"].as_array().cloned().unwrap_or_default();
        let tx = conn.unchecked_transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT OR IGNORE INTO cards(name, display_name, rarity, card_type, prices_usd, prices_eur, source)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'fixture')",
            )?;
            for c in &cards {
                let display = c["name"].as_str().unwrap_or("").trim();
                if display.is_empty() {
                    continue;
                }
                stmt.execute(params![
                    display.to_lowercase(),
                    display,
                    c["rarity"].as_str(),
                    c["card_type"].as_str().unwrap_or("Other"),
                    c["prices_usd"].as_f64().unwrap_or(0.0),
                    c["prices_eur"].as_f64().unwrap_or(0.0),
                ])?;
            }
        }
        tx.commit()?;
        let hash = sha256_hex(FIXTURE_CARDS.as_bytes());
        conn.execute(
            "INSERT OR REPLACE INTO meta(key, value) VALUES('seed:cards', ?1)",
            params![hash],
        )?;
        record_provenance(data_dir, "embedded:fixtures/cards.json", &hash, FIXTURE_CARDS.len())?;
    }

    let format_count: i64 = conn.query_row("SELECT COUNT(*) FROM formats", [], |r| r.get(0))?;
    if format_count == 0 {
        let doc: Value = serde_json::from_str(FIXTURE_FORMATS)?;
        let formats = doc["formats"].as_array().cloned().unwrap_or_default();
        let tx = conn.unchecked_transaction()?;
        {
            let mut fstmt = tx.prepare(
                "INSERT OR IGNORE INTO formats(name, arena, sort_order) VALUES (?1, ?2, ?3)",
            )?;
            let mut dstmt = tx.prepare("INSERT OR IGNORE INTO decks(format, name) VALUES (?1, ?2)")?;
            let mut cstmt = tx.prepare(
                "INSERT OR IGNORE INTO deck_cards(deck_id, card_key, card_name, copies, board)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for (idx, f) in formats.iter().enumerate() {
                let fname = f["name"].as_str().unwrap_or("");
                fstmt.execute(params![fname, if f["arena"].as_bool().unwrap_or(false) { 1 } else { 0 }, idx as i64 + 1])?;
                for d in f["decks"].as_array().cloned().unwrap_or_default() {
                    let dname = d["name"].as_str().unwrap_or("");
                    dstmt.execute(params![fname, dname])?;
                    let deck_id: i64 = tx.query_row(
                        "SELECT id FROM decks WHERE format = ?1 AND name = ?2",
                        params![fname, dname],
                        |r| r.get(0),
                    )?;
                    for (board, key) in [("main", "mainboard"), ("side", "sideboard")] {
                        if let Some(obj) = d[key].as_object() {
                            for (card, copies) in obj {
                                let n = copies.as_i64().unwrap_or(0);
                                if n > 0 {
                                    cstmt.execute(params![deck_id, card.to_lowercase(), card, n, board])?;
                                }
                            }
                        }
                    }
                }
            }
        }
        tx.commit()?;
        let hash = sha256_hex(FIXTURE_FORMATS.as_bytes());
        conn.execute(
            "INSERT OR REPLACE INTO meta(key, value) VALUES('seed:formats', ?1)",
            params![hash],
        )?;
        record_provenance(data_dir, "embedded:fixtures/formats.json", &hash, FIXTURE_FORMATS.len())?;
    }
    Ok(())
}

pub fn card_count(conn: &Connection) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0)).unwrap_or(0)
}
pub fn format_count(conn: &Connection) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM formats", [], |r| r.get(0)).unwrap_or(0)
}
pub fn deck_count(conn: &Connection) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM decks", [], |r| r.get(0)).unwrap_or(0)
}
pub fn collection_count(conn: &Connection) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM collections", [], |r| r.get(0)).unwrap_or(0)
}

pub fn load_cards_map(conn: &Connection) -> Result<HashMap<String, Card>, PortErr> {
    let mut stmt = conn.prepare(
        "SELECT name, display_name, rarity, card_type, prices_usd, prices_eur FROM cards",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            Card {
                name: r.get::<_, String>(1)?,
                rarity: r.get::<_, Option<String>>(2)?,
                card_type: r.get::<_, String>(3)?,
                prices_usd: r.get::<_, f64>(4)?,
                prices_eur: r.get::<_, f64>(5)?,
            },
        ))
    })?;
    let mut map = HashMap::new();
    for row in rows {
        let (key, card) = row?;
        map.insert(key, card);
    }
    Ok(map)
}

pub fn get_card(conn: &Connection, name: &str) -> Result<Option<Card>, PortErr> {
    let key = name.trim().to_lowercase();
    let mut stmt = conn.prepare(
        "SELECT display_name, rarity, card_type, prices_usd, prices_eur FROM cards WHERE name = ?1",
    )?;
    let card = stmt
        .query_row([&key], |r| {
            Ok(Card {
                name: r.get(0)?,
                rarity: r.get(1)?,
                card_type: r.get(2)?,
                prices_usd: r.get(3)?,
                prices_eur: r.get(4)?,
            })
        })
        .optional()?;
    if card.is_some() {
        return Ok(card);
    }
    // Allow caller to pass the display spelling or the front half of a split card.
    let front = key.split(" // ").next().unwrap_or(&key).to_string();
    if front != key {
        return get_card(conn, &front);
    }
    let mut all = conn.prepare("SELECT display_name, rarity, card_type, prices_usd, prices_eur FROM cards WHERE lower(display_name) = ?1")?;
    let card = all
        .query_row([&key], |r| {
            Ok(Card {
                name: r.get(0)?,
                rarity: r.get(1)?,
                card_type: r.get(2)?,
                prices_usd: r.get(3)?,
                prices_eur: r.get(4)?,
            })
        })
        .optional()?;
    Ok(card)
}

pub fn list_cards(conn: &Connection, query: Option<&str>) -> Result<Value, PortErr> {
    let cards = load_cards_map(conn)?;
    let q = query.unwrap_or("").trim().to_lowercase();
    let mut values: Vec<Value> = cards
        .values()
        .filter(|c| q.is_empty() || c.name.to_lowercase().contains(&q) || c.card_type.to_lowercase().contains(&q))
        .map(|c| c.to_json())
        .collect();
    values.sort_by(|a, b| {
        a["name"]
            .as_str()
            .unwrap_or("")
            .to_lowercase()
            .cmp(&b["name"].as_str().unwrap_or("").to_lowercase())
    });
    Ok(json!({"cards": values, "count": values.len()}))
}

// ---------------------------------------------------------------------------
// Format tiers
// ---------------------------------------------------------------------------

fn normalize_format_key(s: &str) -> String {
    let mut k = s.trim().to_lowercase().replace('_', " ");
    while k.contains("  ") {
        k = k.replace("  ", " ");
    }
    match k.as_str() {
        "commander1v1" | "commander 1vs1" | "commander1vs1" | "commander1v1 " => "commander 1v1".into(),
        "historicbrawl" => "historic brawl".into(),
        _ => k,
    }
}

pub fn resolve_format(conn: &Connection, name: &str) -> Result<FormatRow, PortErr> {
    let wanted = normalize_format_key(name);
    let mut stmt = conn.prepare("SELECT name, arena FROM formats ORDER BY sort_order")?;
    let rows = stmt.query_map([], |r| {
        Ok(FormatRow {
            name: r.get(0)?,
            arena: r.get::<_, i64>(1)? != 0,
        })
    })?;
    for row in rows {
        let f = row?;
        if normalize_format_key(&f.name) == wanted {
            return Ok(f);
        }
    }
    Err(PortErr::not_found(format!(
        "not_found: format '{name}' does not exist"
    )))
}

pub fn list_formats(conn: &Connection) -> Result<Value, PortErr> {
    let mut stmt = conn.prepare("SELECT name, arena FROM formats ORDER BY sort_order")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? != 0)))?;
    let mut formats = Vec::new();
    for row in rows {
        let (name, arena) = row?;
        let mut dstmt = conn.prepare("SELECT name FROM decks WHERE format = ?1 ORDER BY name")?;
        let decks: Vec<String> = dstmt
            .query_map([&name], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        formats.push(json!({
            "name": name,
            "arena": arena,
            "deck_count": decks.len(),
            "decks": decks,
        }));
    }
    let count = formats.len();
    Ok(json!({"formats": formats, "count": count}))
}

// ---------------------------------------------------------------------------
// Collection parsing (mirrors upstream mtg_parser.py behavior)
// ---------------------------------------------------------------------------

pub fn clean_input(input: &str) -> String {
    input
        .to_lowercase()
        .replace("  ", " ")
        .replace('\t', " ")
        .replace('\r', "")
        .replace('’', "'")
}

pub fn line_to_tuple(s: &str) -> Result<(String, i64), String> {
    let s = s.trim().replace("  ", " ");
    if s.is_empty() {
        return Err("empty line".into());
    }
    let (name_part, copies_part) = if s.chars().next().unwrap().is_ascii_digit() {
        match s.split_once(' ') {
            Some((copies, name)) => (name.to_string(), copies.to_string()),
            None => return Err("missing card name".into()),
        }
    } else if s.chars().next().unwrap().is_alphabetic() {
        match s.rsplit_once(' ') {
            Some((name, copies)) => (name.to_string(), copies.to_string()),
            None => return Err("missing copies".into()),
        }
    } else {
        return Err("line must start with a digit or letter".into());
    };
    let cleaned_copies = copies_part.replace('x', "");
    let copies: i64 = cleaned_copies
        .parse()
        .map_err(|_| format!("invalid copies '{copies_part}'"))?;
    let mut name = name_part;
    if name.starts_with("x ") {
        name = name[2..].to_string();
    }
    if let Some(front) = name.split(" (").next() {
        name = front.to_string();
    }
    Ok((name.trim().to_string(), copies))
}

pub fn parse_collection(input: &str, add_basics: bool) -> Result<BTreeMap<String, i64>, String> {
    let cleaned = clean_input(input);
    let mut collection: BTreeMap<String, i64> = BTreeMap::new();
    for line in cleaned.lines() {
        if line.trim().chars().count() > 2 {
            let (name, copies) = line_to_tuple(line)
                .map_err(|_| format!("This line is not in the right format:\n{line}"))?;
            *collection.entry(name).or_insert(0) += copies;
            if add_basics {
                for (basic, n) in BASIC_LANDS {
                    collection.insert(basic.to_string(), n);
                }
            }
        }
    }
    Ok(collection)
}

pub fn basic_lands_collection() -> BTreeMap<String, i64> {
    BASIC_LANDS
        .iter()
        .map(|(k, v)| ((*k).to_string(), *v))
        .collect()
}

pub fn collection_totals(map: &BTreeMap<String, i64>) -> (i64, usize) {
    (map.values().sum(), map.len())
}

// ---------------------------------------------------------------------------
// Prices, deck calculations and cost-to-complete
// ---------------------------------------------------------------------------

pub fn normalize_currency(currency: &str) -> Result<&'static str, PortErr> {
    match currency.trim().to_lowercase().as_str() {
        "usd" | "$" | "dollar" | "dollars" => Ok("usd"),
        "eur" | "€" | "euro" | "euros" | "mtga" => Ok("eur"),
        other => Err(PortErr::bad(format!(
            "bad_currency: expected usd or eur, got '{other}'"
        ))),
    }
}

fn is_basic_land(name: &str) -> bool {
    BASIC_LAND_NAMES.contains(&name.to_lowercase().as_str())
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

pub fn value_collection(
    conn: &Connection,
    collection: &BTreeMap<String, i64>,
    currency: &str,
) -> Result<Value, PortErr> {
    let cards = load_cards_map(conn)?;
    let mut recognized = Vec::new();
    let mut unrecognized = Vec::new();
    let mut tot_copies = 0i64;
    let mut different_cards = 0usize;
    let mut tot_value = 0.0f64;
    for (name, copies) in collection {
        if let Some(card) = cards.get(name) {
            let price = card.price(currency);
            let line_total = round2(*copies as f64 * price);
            recognized.push(json!({
                "name": name,
                "copies": copies,
                "price": price,
                "tot_price": line_total,
            }));
            tot_copies += copies;
            different_cards += 1;
            tot_value += line_total;
        } else {
            unrecognized.push(name.clone());
        }
    }
    Ok(json!({
        "currency": currency,
        "tot_copies": tot_copies,
        "different_cards": different_cards,
        "tot_value": round2(tot_value),
        "recognized": recognized,
        "unrecognized": unrecognized,
    }))
}

fn find_card<'a>(cards: &'a HashMap<String, Card>, display: &str) -> Option<&'a Card> {
    let lower = display.to_lowercase();
    if let Some(c) = cards.get(&lower) {
        return Some(c);
    }
    let front = lower.split(" // ").next().unwrap_or(&lower).to_string();
    cards.get(&front)
}

fn lookup_board_cards(
    conn: &Connection,
    deck_id: i64,
) -> Result<(BTreeMap<String, i64>, BTreeMap<String, i64>), PortErr> {
    let mut stmt = conn.prepare(
        "SELECT card_name, copies, board FROM deck_cards WHERE deck_id = ?1 ORDER BY board, card_name",
    )?;
    let rows = stmt.query_map([deck_id], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?))
    })?;
    let mut main = BTreeMap::new();
    let mut side = BTreeMap::new();
    for row in rows {
        let (name, copies, board) = row?;
        if board == "side" {
            side.insert(name, copies);
        } else {
            main.insert(name, copies);
        }
    }
    Ok((main, side))
}

#[derive(Clone, Debug)]
pub struct DeckCalc {
    pub price: i64,
    pub your_price: i64,
    pub value_you_own: i64,
    pub cards: i64,
    pub your_cards: i64,
    pub cards_you_need: i64,
    pub wc: Option<Map<String, Value>>,
}

fn compute_deck(
    cards: &HashMap<String, Card>,
    main: &BTreeMap<String, i64>,
    side: &BTreeMap<String, i64>,
    arena: bool,
    collection: &BTreeMap<String, i64>,
    currency: &str,
) -> Result<DeckCalc, PortErr> {
    let mut total: BTreeMap<String, i64> = main.clone();
    for (k, v) in side {
        *total.entry(k.clone()).or_insert(0) += v;
    }
    let mut price = 0.0f64;
    let mut owned_value = 0.0f64;
    let mut your_cards = 0i64;
    let mut wc: Option<Map<String, Value>> = if arena {
        let mut m = Map::new();
        for r in ["Mythic", "Rare", "Uncommon", "Common"] {
            m.insert(r.to_string(), json!(0));
        }
        Some(m)
    } else {
        None
    };
    for (display, copies) in &total {
        let card = find_card(cards, display).ok_or_else(|| {
            PortErr::bad(format!("bad_deck: no price metadata for card '{display}'"))
        })?;
        let unit = card.price(currency);
        price += *copies as f64 * unit;
        if let Some(m) = wc.as_mut() {
            if !is_basic_land(display) {
                let rarity = card.rarity.as_deref().ok_or_else(|| {
                    PortErr::bad(format!("bad_deck: missing rarity for arena card '{display}'"))
                })?;
                let cur = m.get(rarity).and_then(|v| v.as_i64()).unwrap_or(0);
                m.insert(rarity.to_string(), json!(cur + copies));
            }
        }
        if let Some(owned) = collection.get(&display.to_lowercase()) {
            let minimum = (*copies).min(*owned);
            if minimum > 0 {
                your_cards += minimum;
                owned_value += minimum as f64 * unit;
                if let Some(m) = wc.as_mut() {
                    if !is_basic_land(display) {
                        if let Some(rarity) = card.rarity.as_deref() {
                            let cur = m.get(rarity).and_then(|v| v.as_i64()).unwrap_or(0);
                            m.insert(rarity.to_string(), json!(cur - minimum));
                        }
                    }
                }
            }
        }
    }
    let price_int = price as i64;
    let own_float = price - owned_value;
    let your_price = own_float as i64;
    let value_you_own = if price_int > 0 {
        ((1.0 - your_price as f64 / price_int as f64) * 100.0) as i64
    } else {
        0
    };
    let cards_total: i64 = total.values().sum();
    Ok(DeckCalc {
        price: price_int,
        your_price,
        value_you_own,
        cards: cards_total,
        your_cards,
        cards_you_need: cards_total - your_cards,
        wc,
    })
}

fn card_detail_list(
    cards: &HashMap<String, Card>,
    board: &BTreeMap<String, i64>,
    collection: &BTreeMap<String, i64>,
    currency: &str,
) -> Result<Vec<Value>, PortErr> {
    let mut list = Vec::new();
    for (display, copies) in board {
        let card = find_card(cards, display).ok_or_else(|| {
            PortErr::bad(format!("bad_deck: no price metadata for card '{display}'"))
        })?;
        let unit = card.price(currency);
        let owned = collection
            .get(&display.to_lowercase())
            .copied()
            .unwrap_or(0)
            .min(*copies);
        let missing = *copies - owned;
        list.push(json!({
            "name": display,
            "copies_total": copies,
            "copies_owned": owned,
            "copies_missing": missing,
            "unit_price": unit,
            "price_for_you": round2(missing as f64 * unit),
            "tot_price": round2(*copies as f64 * unit),
            "rarity": card.rarity,
            "wildcards": card.rarity,
        }));
    }
    Ok(list)
}

pub fn mtga_export(
    format_name: &str,
    deck_name: &str,
    main: &BTreeMap<String, i64>,
    side: &BTreeMap<String, i64>,
) -> String {
    let brawl = format_name.eq_ignore_ascii_case("Brawl")
        || format_name.eq_ignore_ascii_case("Historic Brawl");
    let mut out = String::new();
    if brawl {
        out.push_str("Commander\n");
        out.push_str(&format!("1 {deck_name}\n\n"));
        out.push_str("Deck\n");
        for (card, copies) in main {
            let adjusted = if card.eq_ignore_ascii_case(deck_name) {
                copies - 1
            } else {
                *copies
            };
            if adjusted > 0 {
                out.push_str(&format!("{adjusted} {card}\n"));
            }
        }
    } else {
        out.push_str("Deck\n");
        for (card, copies) in main {
            out.push_str(&format!("{copies} {card}\n"));
        }
    }
    if !side.is_empty() {
        out.push_str("\nSideboard\n");
        for (card, copies) in side {
            out.push_str(&format!("{copies} {card}\n"));
        }
    }
    out
}

fn deck_rows_for_format(conn: &Connection, format: &str) -> Result<Vec<(i64, String)>, PortErr> {
    let mut stmt = conn.prepare("SELECT id, name FROM decks WHERE format = ?1 ORDER BY name")?;
    let rows = stmt.query_map([format], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn complete_format(
    conn: &Connection,
    format_name: &str,
    collection: &BTreeMap<String, i64>,
    currency: &str,
    sort: &str,
) -> Result<Value, PortErr> {
    let fmt = resolve_format(conn, format_name)?;
    let cards = load_cards_map(conn)?;
    let decks = deck_rows_for_format(conn, &fmt.name)?;
    let mut summaries = Vec::new();
    for (deck_id, deck_name) in decks {
        let (main, side) = lookup_board_cards(conn, deck_id)?;
        let calc = compute_deck(&cards, &main, &side, fmt.arena, collection, currency)?;
        summaries.push(json!({
            "name": deck_name,
            "format": fmt.name,
            "formato": fmt.name,
            "price": calc.price,
            "tot_price": calc.price,
            "your_price": calc.your_price,
            "value": calc.value_you_own,
            "value_you_own": calc.value_you_own,
            "cards_needed": calc.cards_you_need,
            "cards_total": calc.cards,
            "wc": calc.wc,
        }));
    }
    sort_summaries(&mut summaries, sort)?;
    for (idx, s) in summaries.iter_mut().enumerate() {
        s["rank"] = json!(idx + 1);
    }
    Ok(json!({
        "format": fmt.name,
        "arena": fmt.arena,
        "currency": currency,
        "sort": sort,
        "decks": summaries,
        "count": summaries.len(),
    }))
}

fn sort_summaries(summaries: &mut [Value], sort: &str) -> Result<(), PortErr> {
    match sort {
        "value" => summaries.sort_by(|a, b| {
            let av = a["value"].as_i64().unwrap_or(0);
            let bv = b["value"].as_i64().unwrap_or(0);
            bv.cmp(&av).then_with(|| {
                a["name"].as_str().unwrap_or("").cmp(b["name"].as_str().unwrap_or(""))
            })
        }),
        "cheapest" => summaries.sort_by(|a, b| {
            let ap = a["your_price"].as_i64().unwrap_or(0);
            let bp = b["your_price"].as_i64().unwrap_or(0);
            ap.cmp(&bp)
                .then_with(|| {
                    b["value"].as_i64().unwrap_or(0).cmp(&a["value"].as_i64().unwrap_or(0))
                })
                .then_with(|| {
                    a["name"].as_str().unwrap_or("").cmp(b["name"].as_str().unwrap_or(""))
                })
        }),
        "name" => summaries.sort_by(|a, b| {
            a["name"]
                .as_str()
                .unwrap_or("")
                .to_lowercase()
                .cmp(&b["name"].as_str().unwrap_or("").to_lowercase())
        }),
        other => {
            return Err(PortErr::bad(format!(
                "bad_sort: expected value, cheapest or name, got '{other}'"
            )))
        }
    }
    Ok(())
}

pub fn complete_all(
    conn: &Connection,
    collection: &BTreeMap<String, i64>,
    currency: &str,
    sort: &str,
) -> Result<Value, PortErr> {
    let mut stmt = conn.prepare("SELECT name FROM formats ORDER BY sort_order")?;
    let names: Vec<String> = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut formats = Vec::new();
    for name in names {
        let one = complete_format(conn, &name, collection, currency, sort)?;
        formats.push(json!({
            "format": one["format"],
            "arena": one["arena"],
            "currency": one["currency"],
            "sort": one["sort"],
            "decks": one["decks"],
            "count": one["count"],
        }));
    }
    let count = formats.len();
    Ok(json!({"formats": formats, "count": count, "currency": currency, "sort": sort}))
}

pub fn complete_option(
    conn: &Connection,
    collection: &BTreeMap<String, i64>,
    format: Option<&str>,
    currency: &str,
    sort: &str,
) -> Result<Value, PortErr> {
    match format {
        Some(f) if !f.trim().is_empty() => complete_format(conn, f, collection, currency, sort),
        _ => complete_all(conn, collection, currency, sort),
    }
}

pub fn deck_detail(
    conn: &Connection,
    format_name: &str,
    deck_name: &str,
    collection: &BTreeMap<String, i64>,
    currency: &str,
) -> Result<Value, PortErr> {
    let fmt = resolve_format(conn, format_name)?;
    let deck_id: Option<i64> = conn
        .query_row(
            "SELECT id FROM decks WHERE format = ?1 AND lower(name) = lower(?2)",
            params![fmt.name, deck_name],
            |r| r.get(0),
        )
        .optional()?;
    let deck_id = deck_id.ok_or_else(|| {
        PortErr::not_found(format!(
            "not_found: format '{}' does not contain deck '{}'",
            fmt.name, deck_name
        ))
    })?;
    let cards = load_cards_map(conn)?;
    let (main, side) = lookup_board_cards(conn, deck_id)?;
    let calc = compute_deck(&cards, &main, &side, fmt.arena, collection, currency)?;
    let list = card_detail_list(&cards, &main, collection, currency)?;
    let list_side = card_detail_list(&cards, &side, collection, currency)?;
    let mtga = mtga_export(&fmt.name, deck_name, &main, &side);
    Ok(json!({
        "name": deck_name,
        "format": fmt.name,
        "format_name": fmt.name,
        "formato": fmt.name,
        "arena": fmt.arena,
        "currency": currency,
        "mainboard": main,
        "sideboard": side,
        "list": list,
        "list_side": list_side,
        "tot_price": calc.price,
        "price": calc.price,
        "your_price": calc.your_price,
        "value": calc.value_you_own,
        "value_you_own": calc.value_you_own,
        "cards_needed": calc.cards_you_need,
        "cards_you_need": calc.cards_you_need,
        "cards_total": calc.cards,
        "cards": calc.cards,
        "your_cards": calc.your_cards,
        "wc": calc.wc,
        "wildcards": calc.wc,
        "mtga": mtga,
        "mtga_export": mtga,
    }))
}

// ---------------------------------------------------------------------------
// Deck parser and formatter
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize)]
pub struct DeckLine {
    pub raw: String,
    pub line: String,
    pub card: String,
    pub copies: i64,
    pub is_correct: bool,
    pub reason: Option<String>,
}

#[derive(Clone, Debug)]
pub struct TypeGroup {
    pub name: String,
    pub copies: i64,
    pub cards: Vec<DeckLine>,
}

#[derive(Clone, Debug)]
pub struct ParsedDeck {
    pub lines: Vec<DeckLine>,
    pub groups: Vec<TypeGroup>,
    pub sideboard: Option<TypeGroup>,
    pub mainboard: BTreeMap<String, i64>,
    pub sideboard_map: BTreeMap<String, i64>,
    pub main_count: i64,
    pub sideboard_count: i64,
}

const ORDERED_TYPE_NAMES: [&str; 15] = [
    "Creatures",
    "Sorceries",
    "Instants",
    "Enchantments",
    "Planeswalkers",
    "Battles",
    "Artifacts",
    "Conspiracies",
    "Dungeons",
    "Phenomenons",
    "Planes",
    "Schemes",
    "Vanguards",
    "Others",
    "Lands",
];

const TYPE_PRETTY: [(&str, &str); 14] = [
    ("land", "Lands"),
    ("creature", "Creatures"),
    ("sorcery", "Sorceries"),
    ("instant", "Instants"),
    ("enchantment", "Enchantments"),
    ("planeswalker", "Planeswalkers"),
    ("battle", "Battles"),
    ("artifact", "Artifacts"),
    ("conspiracy", "Conspiracies"),
    ("dungeon", "Dungeons"),
    ("phenomenon", "Phenomenons"),
    ("plane", "Planes"),
    ("scheme", "Schemes"),
    ("vanguard", "Vanguards"),
];

pub fn type_group_for(card_type: &str) -> String {
    let t = if card_type.trim().is_empty() {
        "other".to_string()
    } else {
        card_type.to_lowercase()
    };
    for (key, label) in TYPE_PRETTY {
        if t.contains(key) {
            return label.to_string();
        }
    }
    "Others".to_string()
}

fn type_for_card(cards: &HashMap<String, Card>, card: &str) -> String {
    match find_card(cards, card) {
        Some(c) => type_group_for(&c.card_type),
        None => "Others".to_string(),
    }
}

pub fn capitalize_word(s: &str) -> String {
    let exceptions = ["and", "or", "the", "a", "of", "in"];
    let lowered = s.to_lowercase();
    let words: Vec<&str> = lowered.split(' ').collect();
    if words.is_empty() {
        return String::new();
    }
    let cap = |w: &str| -> String {
        let mut chars = w.chars();
        match chars.next() {
            Some(first) => {
                let mut out = first.to_uppercase().to_string();
                out.push_str(&chars.as_str().to_lowercase());
                out
            }
            None => String::new(),
        }
    };
    let mut out = Vec::new();
    for (i, w) in words.iter().enumerate() {
        if i == 0 {
            out.push(cap(w));
        } else if exceptions.contains(w) {
            out.push((*w).to_string());
        } else {
            out.push(cap(w));
        }
    }
    out.join(" ")
}

pub fn analyze_lines(cards: &HashMap<String, Card>, text: &str) -> Vec<DeckLine> {
    let cleaned = clean_input(text);
    let mut result = Vec::new();
    for original in cleaned.lines() {
        let trimmed = original.trim();
        if trimmed.chars().count() < 2 {
            result.push(DeckLine {
                raw: original.to_string(),
                line: trimmed.to_string(),
                card: trimmed.to_string(),
                copies: 0,
                is_correct: false,
                reason: Some("short_line".into()),
            });
            continue;
        }
        match line_to_tuple(trimmed) {
            Ok((card, copies)) => {
                if let Some(meta) = find_card(cards, &card) {
                    let canonical = meta.name.to_lowercase();
                    result.push(DeckLine {
                        raw: original.to_string(),
                        line: format!("{copies} {canonical}"),
                        card: canonical,
                        copies,
                        is_correct: true,
                        reason: None,
                    });
                } else {
                    result.push(DeckLine {
                        raw: original.to_string(),
                        line: format!("{copies} {card}"),
                        card,
                        copies: 0,
                        is_correct: false,
                        reason: Some("unknown_card".into()),
                    });
                }
            }
            Err(_) => result.push(DeckLine {
                raw: original.to_string(),
                line: trimmed.to_string(),
                card: trimmed.to_string(),
                copies: 0,
                is_correct: false,
                reason: Some("bad_format".into()),
            }),
        }
    }
    result
}

pub fn parse_deck(cards: &HashMap<String, Card>, text: &str) -> ParsedDeck {
    let lines = analyze_lines(cards, text);
    let mut groups: HashMap<String, TypeGroup> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut sideboard_seen = false;
    let mut side_lines: Vec<DeckLine> = Vec::new();
    let mut side_copies = 0i64;
    let mut mainboard = BTreeMap::new();
    let mut sideboard_map = BTreeMap::new();
    let mut main_count = 0i64;
    for line in &lines {
        if line.line.starts_with("sideboard") {
            sideboard_seen = true;
            continue;
        }
        if sideboard_seen {
            if line.is_correct {
                side_copies += line.copies;
                *sideboard_map.entry(line.card.clone()).or_insert(0) += line.copies;
                side_lines.push(line.clone());
            }
            continue;
        }
        if line.is_correct {
            *mainboard.entry(line.card.clone()).or_insert(0) += line.copies;
            main_count += line.copies;
            let group_name = type_for_card(cards, &line.card);
            if !groups.contains_key(&group_name) {
                order.push(group_name.clone());
                groups.insert(
                    group_name.clone(),
                    TypeGroup { name: group_name.clone(), copies: 0, cards: Vec::new() },
                );
            }
            if let Some(g) = groups.get_mut(&group_name) {
                g.copies += line.copies;
                g.cards.push(line.clone());
            }
        }
    }
    let mut ordered_groups: Vec<TypeGroup> = Vec::new();
    for name in ORDERED_TYPE_NAMES {
        if let Some(g) = groups.remove(name) {
            ordered_groups.push(g);
        }
    }
    for name in order {
        if let Some(g) = groups.remove(&name) {
            ordered_groups.push(g);
        }
    }
    for g in ordered_groups.iter_mut() {
        g.cards.sort_by(|a, b| {
            b.copies
                .cmp(&a.copies)
                .then_with(|| a.card.cmp(&b.card))
        });
    }
    let sideboard = if sideboard_seen {
        side_lines.sort_by(|a, b| {
            b.copies
                .cmp(&a.copies)
                .then_with(|| a.card.cmp(&b.card))
        });
        Some(TypeGroup { name: "Sideboard".into(), copies: side_copies, cards: side_lines })
    } else {
        None
    };
    ParsedDeck {
        lines,
        groups: ordered_groups,
        sideboard,
        mainboard,
        sideboard_map,
        main_count,
        sideboard_count: side_copies,
    }
}

fn split_bb(groups: &[TypeGroup]) -> Option<usize> {
    let lengths: Vec<usize> = groups.iter().map(|g| g.cards.len() + 1).collect();
    let total: usize = lengths.iter().sum();
    if total == 0 {
        return None;
    }
    let half = total as f64 / 2.0;
    let mut temp = 0usize;
    for (index, l) in lengths.iter().enumerate() {
        temp += *l;
        if temp as f64 >= half {
            return Some(index);
        }
    }
    None
}

pub struct FormatOpts {
    pub deck_name: String,
    pub player_name: String,
    pub event_name: String,
    pub role: String,
    pub note: String,
}

impl Default for FormatOpts {
    fn default() -> Self {
        Self {
            deck_name: String::new(),
            player_name: String::new(),
            event_name: String::new(),
            role: String::new(),
            note: String::new(),
        }
    }
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

pub fn format_deck(
    conn: &Connection,
    text: &str,
    opts: &FormatOpts,
) -> Result<Value, PortErr> {
    let cards = load_cards_map(conn)?;
    let parsed = parse_deck(&cards, text);
    let side_recap = match &parsed.sideboard {
        Some(sb) => format!("Sideboard: {}", sb.copies),
        None => "Sideboard: 0".to_string(),
    };
    let mut sideboard_lines = String::new();
    if let Some(sb) = &parsed.sideboard {
        sideboard_lines.push_str(&format!("Sideboard ({}):\n", sb.copies));
        for line in &sb.cards {
            sideboard_lines.push_str(&format!(
                "{} [card]{}[/card]\n",
                line.copies,
                capitalize_word(&line.card)
            ));
        }
    }
    let split_index = split_bb(&parsed.groups);
    let mut bbcode = format!(
        "[table][tr][td3][b]{}[/b] by {} {}[/td3][/tr]\n[tr][td]",
        opts.deck_name, opts.player_name, opts.role
    );
    let mut tot_main = 0i64;
    for (index, g) in parsed.groups.iter().enumerate() {
        if index > 0 {
            bbcode.push('\n');
        }
        bbcode.push_str(&format!("{} ({}):\n", g.name, g.copies));
        for line in &g.cards {
            bbcode.push_str(&format!(
                "{} [card]{}[/card]\n",
                line.copies,
                capitalize_word(&line.card)
            ));
        }
        tot_main += g.copies;
        if split_index == Some(index) {
            bbcode.push_str("[/td][td]\n");
        }
    }
    bbcode.push_str(&format!("\n[/td]\n[td]\n{sideboard_lines}\n[/td][/tr]\n"));
    if !opts.event_name.is_empty() {
        bbcode.push_str(&format!("[tr][td3]{}[/td3][/tr]\n", opts.event_name));
    }
    let note = if opts.note.is_empty() { "-" } else { opts.note.as_str() };
    bbcode.push_str(&format!(
        "[tr][td2][i]ndr.[/i]\n{}[/td2]\n[td]Details\nMain Deck: {}\n{}\n[/td][/tr][/table]\n",
        note, tot_main, side_recap
    ));

    let mut html = format!(
        "<table class=\"deck\" style=\"width: 70%;  background-color: #ecf3f7;\" cellspacing=\"7\">\n<tbody>\n<tr>\n<td colspan=\"3\" style=\"background-color: #e1e9e9;\" align=\"center\"><span style=\"font-weight: bold\">{}</span> by {}</td>\n</tr>\n<tr>\n<td valign=\"top\" align=\"left\">\n",
        html_escape(&opts.deck_name),
        html_escape(&opts.player_name)
    );
    for g in &parsed.groups {
        html.push_str(&format!(
            "<div><b>{} ({}):</b><br>",
            g.name, g.copies
        ));
        for line in &g.cards {
            let card = capitalize_word(&line.card);
            html.push_str(&format!(
                "{} <a class='simple' target='_blank' rel='noopener noreferrer' href='https://deckbox.org/mtg/{}'>{}</a><br> ",
                line.copies,
                html_escape(&line.card),
                html_escape(&card)
            ));
        }
        html.push_str("</div>\n");
    }
    html.push_str(&format!(
        "</td>\n<td valign='top' align='left'><b>{}</b><br>",
        side_recap
    ));
    if let Some(sb) = &parsed.sideboard {
        for line in &sb.cards {
            let card = capitalize_word(&line.card);
            html.push_str(&format!(
                "{} <a class='simple' target='_blank' rel='noopener noreferrer' href='https://deckbox.org/mtg/{}'>{}</a><br> ",
                line.copies,
                html_escape(&line.card),
                html_escape(&card)
            ));
        }
    }
    html.push_str(&format!(
        "</td>\n</tr>\n<tr>\n<td colspan=\"2\" style=\"background-color: #e1e9e9;\" align=\"center\"><span style=\"font-style: italic\">ndr.</span><br>{}</td>\n<td valign=\"top\">Details<br>Main Deck: {}<br>{}</td>\n</tr>\n</tbody>\n</table>\n",
        html_escape(note),
        tot_main,
        side_recap
    ));

    let mistakes = parsed
        .lines
        .iter()
        .filter(|l| !l.is_correct)
        .cloned()
        .collect::<Vec<_>>();
    let groups_json: Vec<Value> = parsed
        .groups
        .iter()
        .map(|g| {
            json!({
                "type": g.name,
                "copies": g.copies,
                "cards": g.cards.iter().map(|l| json!({"card": l.card, "copies": l.copies, "line": l.line})).collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(json!({
        "bbcode": bbcode,
        "html": html,
        "lines": parsed.lines,
        "mistakes": mistakes,
        "groups": groups_json,
        "sideboard": parsed.sideboard.as_ref().map(|sb| json!({
            "copies": sb.copies,
            "cards": sb.cards.iter().map(|l| json!({"card": l.card, "copies": l.copies, "line": l.line})).collect::<Vec<_>>(),
        })),
        "mainboard": parsed.mainboard,
        "sideboard_map": parsed.sideboard_map,
        "main_count": parsed.main_count,
        "sideboard_count": parsed.sideboard_count,
        "total_cards": parsed.main_count + parsed.sideboard_count,
        "ok": mistakes.is_empty(),
    }))
}

pub fn parse_deck_json(conn: &Connection, text: &str) -> Result<Value, PortErr> {
    let cards = load_cards_map(conn)?;
    let parsed = parse_deck(&cards, text);
    let mistakes = parsed
        .lines
        .iter()
        .filter(|l| !l.is_correct)
        .cloned()
        .collect::<Vec<_>>();
    let groups_json: Vec<Value> = parsed
        .groups
        .iter()
        .map(|g| {
            json!({
                "type": g.name,
                "copies": g.copies,
                "cards": g.cards.iter().map(|l| json!({"card": l.card, "copies": l.copies, "line": l.line})).collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(json!({
        "lines": parsed.lines,
        "mistakes": mistakes,
        "groups": groups_json,
        "sideboard": parsed.sideboard.as_ref().map(|sb| json!({
            "copies": sb.copies,
            "cards": sb.cards.iter().map(|l| json!({"card": l.card, "copies": l.copies, "line": l.line})).collect::<Vec<_>>(),
        })),
        "mainboard": parsed.mainboard,
        "sideboard_map": parsed.sideboard_map,
        "main_count": parsed.main_count,
        "sideboard_count": parsed.sideboard_count,
        "total_cards": parsed.main_count + parsed.sideboard_count,
        "ok": mistakes.is_empty(),
    }))
}

// ---------------------------------------------------------------------------
// Collections, imports and provenance
// ---------------------------------------------------------------------------

pub fn save_collection(
    conn: &Connection,
    name: &str,
    text: &str,
    add_basics: bool,
) -> Result<Value, PortErr> {
    let name = name.trim();
    if name.is_empty() {
        return Err(PortErr::bad("bad_request: collection name is required"));
    }
    let map = parse_collection(text, add_basics).map_err(PortErr::bad)?;
    let json_text = serde_json::to_string(&map)?;
    conn.execute(
        "INSERT INTO collections(name, add_basics, cards_json) VALUES (?1, ?2, ?3)",
        params![name, if add_basics { 1 } else { 0 }, json_text],
    )?;
    let id = conn.last_insert_rowid();
    let (total, different) = collection_totals(&map);
    Ok(json!({
        "id": id,
        "name": name,
        "add_basics": add_basics,
        "cards": map,
        "total_copies": total,
        "different_cards": different,
    }))
}

pub fn get_collection(conn: &Connection, id: i64) -> Result<Value, PortErr> {
    let row: Option<(i64, String, i64, String, String)> = conn
        .query_row(
            "SELECT id, name, add_basics, cards_json, created_at FROM collections WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;
    let (id, name, add_basics, cards_json, created_at) = row.ok_or_else(|| {
        PortErr::not_found(format!("not_found: collection {id} does not exist"))
    })?;
    let map: BTreeMap<String, i64> = serde_json::from_str(&cards_json)?;
    let (total, different) = collection_totals(&map);
    Ok(json!({
        "id": id,
        "name": name,
        "add_basics": add_basics != 0,
        "cards": map,
        "total_copies": total,
        "different_cards": different,
        "created_at": created_at,
    }))
}

pub fn list_collections(conn: &Connection) -> Result<Value, PortErr> {
    let mut stmt = conn.prepare("SELECT id, name, add_basics, created_at FROM collections ORDER BY id")?;
    let rows = stmt.query_map([], |r| {
        Ok(json!({
            "id": r.get::<_, i64>(0)?,
            "name": r.get::<_, String>(1)?,
            "add_basics": r.get::<_, i64>(2)? != 0,
            "created_at": r.get::<_, String>(3)?,
        }))
    })?;
    let list: Vec<Value> = rows.collect::<Result<Vec<_>, _>>()?;
    Ok(json!({"collections": list, "count": list.len()}))
}

pub fn collection_cards_by_id(conn: &Connection, id: i64) -> Result<BTreeMap<String, i64>, PortErr> {
    let json_text: String = conn
        .query_row("SELECT cards_json FROM collections WHERE id = ?1", [id], |r| r.get(0))
        .optional()?
        .ok_or_else(|| PortErr::not_found(format!("not_found: collection {id} does not exist")))?;
    Ok(serde_json::from_str(&json_text)?)
}

fn parse_card_value(v: &Value) -> Result<Card, PortErr> {
    let name = v["name"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| PortErr::bad("invalid_card_payload: card name is required"))?;
    let prices_usd = v["prices_usd"]
        .as_f64()
        .or_else(|| v["prices_usd"].as_i64().map(|x| x as f64))
        .ok_or_else(|| PortErr::bad(format!("invalid_card_payload: prices_usd required for '{name}'")))?;
    let prices_eur = v["prices_eur"]
        .as_f64()
        .or_else(|| v["prices_eur"].as_i64().map(|x| x as f64))
        .ok_or_else(|| PortErr::bad(format!("invalid_card_payload: prices_eur required for '{name}'")))?;
    let card_type = v["card_type"]
        .as_str()
        .or_else(|| v["type_line"].as_str())
        .unwrap_or("Other")
        .to_string();
    let rarity = v["rarity"].as_str().map(|s| s.to_string());
    Ok(Card {
        name: name.to_string(),
        rarity,
        card_type,
        prices_usd,
        prices_eur,
    })
}

fn parse_cards_payload(bytes: &[u8]) -> Result<Vec<Card>, PortErr> {
    let text = std::str::from_utf8(bytes)
        .map_err(|e| PortErr::bad(format!("invalid_card_payload: not utf-8: {e}")))?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(PortErr::bad("invalid_card_payload: empty payload"));
    }
    let values: Vec<Value> = if let Ok(parsed) = serde_json::from_str::<Value>(trimmed) {
        match parsed {
            Value::Array(arr) => arr,
            Value::Object(obj) => {
                if let Some(arr) = obj.get("cards").and_then(|c| c.as_array()) {
                    arr.clone()
                } else if obj.contains_key("name") {
                    vec![Value::Object(obj)]
                } else {
                    return Err(PortErr::bad(
                        "invalid_card_payload: expected array, {cards:[...]} or card object",
                    ));
                }
            }
            _ => return Err(PortErr::bad("invalid_card_payload: expected json array/object")),
        }
    } else {
        let mut vals = Vec::new();
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let v: Value = serde_json::from_str(line)
                .map_err(|e| PortErr::bad(format!("invalid_card_payload: bad jsonl line: {e}")))?;
            vals.push(v);
        }
        if vals.is_empty() {
            return Err(PortErr::bad("invalid_card_payload: no card rows"));
        }
        vals
    };
    let mut cards = Vec::new();
    for v in &values {
        if !v.is_object() {
            return Err(PortErr::bad("invalid_card_payload: each row must be an object"));
        }
        cards.push(parse_card_value(v)?);
    }
    if cards.is_empty() {
        return Err(PortErr::bad("invalid_card_payload: no card rows"));
    }
    Ok(cards)
}

pub fn import_cards_payload(
    conn: &Connection,
    data_dir: &Path,
    source: &str,
    bytes: &[u8],
) -> Result<Value, PortErr> {
    let cards = parse_cards_payload(bytes)?;
    let sha = sha256_hex(bytes);
    let tx = conn.unchecked_transaction()?;
    let mut inserted = 0i64;
    let mut updated = 0i64;
    {
        let mut exists = tx.prepare("SELECT 1 FROM cards WHERE name = ?1")?;
        let mut upsert = tx.prepare(
            "INSERT INTO cards(name, display_name, rarity, card_type, prices_usd, prices_eur, source)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(name) DO UPDATE SET display_name = excluded.display_name,
                rarity = excluded.rarity, card_type = excluded.card_type,
                prices_usd = excluded.prices_usd, prices_eur = excluded.prices_eur,
                source = excluded.source",
        )?;
        for c in &cards {
            let key = c.name.to_lowercase();
            let had: bool = exists.query_row([&key], |_| Ok(())).optional()?.is_some();
            upsert.execute(params![
                key,
                c.name,
                c.rarity,
                c.card_type,
                c.prices_usd,
                c.prices_eur,
                source
            ])?;
            if had {
                updated += 1;
            } else {
                inserted += 1;
            }
        }
    }
    tx.commit()?;
    conn.execute(
        "INSERT INTO imports(source, sha256, bytes) VALUES (?1, ?2, ?3)",
        params![source, sha, bytes.len() as i64],
    )?;
    record_provenance(data_dir, source, &sha, bytes.len())
        .map_err(|e| PortErr::bad(format!("provenance_error: {e}")))?;
    Ok(json!({
        "imported": inserted + updated,
        "inserted": inserted,
        "updated": updated,
        "sha256": sha,
        "bytes": bytes.len(),
        "source": source,
        "provenance_recorded": true,
    }))
}

pub fn list_provenance(data_dir: &Path) -> Value {
    let path: PathBuf = data_dir.join("provenance.jsonl");
    let mut records = Vec::new();
    if let Ok(text) = std::fs::read_to_string(&path) {
        for line in text.lines() {
            if let Ok(v) = serde_json::from_str::<Value>(line) {
                records.push(v);
            }
        }
    }
    json!({
        "records": records,
        "count": records.len(),
        "path": path.display().to_string(),
    })
}

pub fn export_snapshot(conn: &Connection, data_dir: &Path) -> Result<Value, PortErr> {
    let cards = load_cards_map(conn)?;
    let mut card_values: Vec<Value> = cards.values().map(|c| c.to_json()).collect();
    card_values.sort_by(|a, b| {
        a["name"]
            .as_str()
            .unwrap_or("")
            .to_lowercase()
            .cmp(&b["name"].as_str().unwrap_or("").to_lowercase())
    });
    let mut fstmt = conn.prepare("SELECT name, arena FROM formats ORDER BY sort_order")?;
    let frows = fstmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? != 0)))?;
    let mut formats = Vec::new();
    for row in frows {
        let (name, arena) = row?;
        let decks = deck_rows_for_format(conn, &name)?;
        let mut deck_values = Vec::new();
        for (deck_id, deck_name) in decks {
            let (main, side) = lookup_board_cards(conn, deck_id)?;
            deck_values.push(json!({"name": deck_name, "mainboard": main, "sideboard": side}));
        }
        formats.push(json!({"name": name, "arena": arena, "decks": deck_values}));
    }
    let mut cstmt = conn.prepare("SELECT id, name, add_basics, cards_json, created_at FROM collections ORDER BY id")?;
    let crows = cstmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)? != 0,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
        ))
    })?;
    let mut collections = Vec::new();
    for row in crows {
        let (id, name, add_basics, cards_json, created_at) = row?;
        collections.push(json!({
            "id": id, "name": name, "add_basics": add_basics,
            "cards": serde_json::from_str::<Value>(&cards_json).unwrap_or(json!({})),
            "created_at": created_at,
        }));
    }
    Ok(json!({
        "port": PORT_ID,
        "version": port_core::VERSION,
        "cards": card_values,
        "formats": formats,
        "collections": collections,
        "provenance": list_provenance(data_dir),
    }))
}

//! P13 — clean-room Best-MTG-Deck parity port.
//!
//! One binary with `serve` (JSON API, legacy page routes and embedded UI) and
//! `--headless` CLI verbs. All state lives in SQLite under `--data-dir`;
//! card/deck data comes from committed fixtures or explicit user imports only.

mod cli;
mod core;
mod http;

use anyhow::Result;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use clap::{Parser as ClapParser, Subcommand};
use port_core::resolve_data_dir;
use rust_embed::RustEmbed;
use serde_json::json;
use std::path::PathBuf;

pub const PORT_ID: &str = core::PORT_ID;
pub const FIXTURE_CARDS: &str = include_str!("../fixtures/cards.json");
pub const FIXTURE_FORMATS: &str = include_str!("../fixtures/formats.json");

#[derive(RustEmbed)]
#[folder = "assets/"]
pub struct UiAssets;

impl UiAssets {
    pub fn get_asset(path: &str) -> Option<(String, Vec<u8>)> {
        let path = path.trim_start_matches('/');
        let path = if path.is_empty() { "index.html" } else { path };
        let asset = Self::get(path)?;
        let mime = match path.rsplit('.').next().unwrap_or("") {
            "html" => "text/html; charset=utf-8",
            "css" => "text/css; charset=utf-8",
            "js" => "application/javascript; charset=utf-8",
            "json" => "application/json",
            "svg" => "image/svg+xml",
            "png" => "image/png",
            "txt" => "text/plain; charset=utf-8",
            _ => "application/octet-stream",
        };
        Some((mime.to_string(), asset.data.to_vec()))
    }
}

#[derive(Debug, Clone)]
pub struct PortErr {
    pub status: StatusCode,
    pub message: String,
}

impl PortErr {
    pub fn bad(message: impl Into<String>) -> Self {
        Self { status: StatusCode::BAD_REQUEST, message: message.into() }
    }
    pub fn not_found(message: impl Into<String>) -> Self {
        Self { status: StatusCode::NOT_FOUND, message: message.into() }
    }
}

impl std::fmt::Display for PortErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}
impl std::error::Error for PortErr {}

impl From<rusqlite::Error> for PortErr {
    fn from(e: rusqlite::Error) -> Self {
        PortErr::bad(e.to_string())
    }
}
impl From<serde_json::Error> for PortErr {
    fn from(e: serde_json::Error) -> Self {
        PortErr::bad(e.to_string())
    }
}
impl From<std::io::Error> for PortErr {
    fn from(e: std::io::Error) -> Self {
        PortErr::bad(e.to_string())
    }
}
impl From<anyhow::Error> for PortErr {
    fn from(e: anyhow::Error) -> Self {
        PortErr::bad(e.to_string())
    }
}
impl IntoResponse for PortErr {
    fn into_response(self) -> Response {
        (self.status, Json(json!({"error": self.message, "success": false}))).into_response()
    }
}

#[derive(ClapParser)]
#[command(
    name = "port-p13-best-mtg-deck",
    version,
    about = "Local clean-room Best-MTG-Deck parity port"
)]
pub struct Cli {
    #[arg(long, global = true)]
    pub data_dir: Option<PathBuf>,
    #[arg(long, global = true)]
    pub headless: bool,
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand)]
pub enum Command {
    /// Serve HTTP JSON API, legacy page routes and embedded UI.
    Serve {
        #[arg(long, default_value = "127.0.0.1:18113")]
        addr: String,
    },
    /// List embedded format tiers and deck counts.
    Formats,
    /// List card metadata (prices USD/EUR, rarity, type).
    Cards {
        #[arg(long)]
        q: Option<String>,
    },
    /// Show one card's metadata.
    CardShow { name: String },
    /// Parse a collection list and print the normalized map.
    CollectionParse {
        path: Option<String>,
        #[arg(long)]
        no_basics: bool,
    },
    /// Parse and store a collection in SQLite.
    CollectionSave {
        name: String,
        path: Option<String>,
        #[arg(long)]
        no_basics: bool,
    },
    /// Price a collection in USD or EUR.
    CollectionValue {
        path: Option<String>,
        #[arg(long, default_value = "eur")]
        currency: String,
        #[arg(long)]
        no_basics: bool,
    },
    /// Cost-to-complete for every deck in one or all format tiers.
    CollectionComplete {
        path: Option<String>,
        #[arg(long)]
        format: Option<String>,
        #[arg(long, default_value = "eur")]
        currency: String,
        #[arg(long, default_value = "value")]
        sort: String,
        #[arg(long)]
        no_basics: bool,
    },
    /// Parse a deck list into boards, groups and mistakes.
    DeckParse { path: Option<String> },
    /// Parse and format a deck list as BBCode + HTML.
    DeckFormat {
        path: Option<String>,
        #[arg(long, default_value = "")]
        deck_name: String,
        #[arg(long, default_value = "")]
        player_name: String,
        #[arg(long, default_value = "")]
        event_name: String,
        #[arg(long, default_value = "")]
        role: String,
        #[arg(long, default_value = "")]
        note: String,
    },
    /// Show a deck with card-by-card costs, wildcards and MTGA text.
    DeckShow {
        format: String,
        deck: String,
        #[arg(long)]
        collection: Option<i64>,
        #[arg(long)]
        collection_file: Option<PathBuf>,
        #[arg(long, default_value = "eur")]
        currency: String,
    },
    /// Export a deck's MTGA plain-text list.
    ExportMtga {
        format: String,
        deck: String,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        raw: bool,
    },
    /// Import card metadata JSON/JSONL with SHA-256 provenance.
    ImportCards { path: PathBuf },
    /// Export a JSON snapshot of cards, formats, decks and collections.
    Export { #[arg(long)] out: PathBuf },
    /// Import a card snapshot JSON/JSONL with provenance.
    Import { path: PathBuf },
    /// Show provenance records under --data-dir.
    Provenance,
}

#[tokio::main]
async fn main() {
    if let Err(err) = run().await {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

async fn run() -> Result<()> {
    let cli = Cli::parse();
    let data_dir = resolve_data_dir(PORT_ID, cli.data_dir.as_deref())?;
    let conn = core::open_store(&data_dir)?;
    if let Some(Command::Serve { addr }) = &cli.command {
        let state = http::AppState {
            db: std::sync::Arc::new(std::sync::Mutex::new(conn)),
            data_dir: data_dir.clone(),
        };
        return http::serve(state, addr).await;
    }
    cli::dispatch(&cli, &conn, &data_dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{self, FormatOpts};
    use serde_json::{json, Value};
    use std::collections::BTreeMap;
    use tempfile::tempdir;

    fn store() -> (tempfile::TempDir, rusqlite::Connection) {
        let dir = tempdir().unwrap();
        let conn = core::open_store(dir.path()).unwrap();
        (dir, conn)
    }

    fn fixture_cards() -> Vec<Value> {
        let doc: Value = serde_json::from_str(FIXTURE_CARDS).unwrap();
        doc["cards"].as_array().unwrap().clone()
    }

    fn fixture_formats() -> Vec<Value> {
        let doc: Value = serde_json::from_str(FIXTURE_FORMATS).unwrap();
        doc["formats"].as_array().unwrap().clone()
    }

    fn fixture_deck(format: &str, deck: &str) -> (BTreeMap<String, i64>, BTreeMap<String, i64>, bool) {
        for f in fixture_formats() {
            if f["name"].as_str() == Some(format) {
                for d in f["decks"].as_array().unwrap() {
                    if d["name"].as_str() == Some(deck) {
                        let main = d["mainboard"]
                            .as_object()
                            .unwrap()
                            .iter()
                            .map(|(k, v)| (k.clone(), v.as_i64().unwrap()))
                            .collect();
                        let side = d["sideboard"]
                            .as_object()
                            .unwrap()
                            .iter()
                            .map(|(k, v)| (k.clone(), v.as_i64().unwrap()))
                            .collect();
                        return (main, side, f["arena"].as_bool().unwrap_or(false));
                    }
                }
            }
        }
        panic!("fixture deck not found: {format} / {deck}");
    }

    fn expected_deck(
        format: &str,
        deck: &str,
        collection: &BTreeMap<String, i64>,
        currency: &str,
    ) -> (i64, i64, i64, i64, i64) {
        let (main, side, arena) = fixture_deck(format, deck);
        let mut total: BTreeMap<String, i64> = main;
        for (k, v) in side {
            *total.entry(k).or_insert(0) += v;
        }
        let cards = fixture_cards();
        let find = |name: &str| -> (f64, Option<String>) {
            for c in &cards {
                if c["name"].as_str().unwrap().eq_ignore_ascii_case(name) {
                    let p = if currency == "usd" { c["prices_usd"].as_f64().unwrap() } else { c["prices_eur"].as_f64().unwrap() };
                    return (p, c["rarity"].as_str().map(|s| s.to_string()));
                }
            }
            panic!("missing fixture card {name}");
        };
        let mut price = 0.0f64;
        let mut owned_val = 0.0f64;
        let mut your_cards = 0i64;
        let basics = ["forest", "swamp", "mountain", "plains", "island"];
        for (card, copies) in &total {
            let (unit, _rarity) = find(card);
            price += *copies as f64 * unit;
            if let Some(owned) = collection.get(&card.to_lowercase()) {
                let minimum = (*copies).min(*owned);
                your_cards += minimum;
                owned_val += minimum as f64 * unit;
                if arena && !basics.contains(&card.to_lowercase().as_str()) {
                    let _ = minimum;
                }
            }
        }
        let price_int = price as i64;
        let your_price = (price_int as f64 - owned_val) as i64;
        let value = if price_int > 0 {
            ((1.0 - your_price as f64 / price_int as f64) * 100.0) as i64
        } else {
            0
        };
        let cards_total: i64 = total.values().sum();
        (price_int, your_price, value, cards_total - your_cards, cards_total)
    }

    #[test]
    fn p13_collection_line_parsers() {
        let cleaned = core::clean_input("  \taAGasLKH  ");
        assert_eq!(cleaned, "  aagaslkh ");
        assert_eq!(core::clean_input("  aAGa \tsLKH  "), " aaga  slkh ");

        for line in [
            "1 fireflux squad",
            "1  fireflux squad",
            "1x fireflux squad",
            "1 fireflux squad (mtga) 333",
            "fireflux squad 1",
        ] {
            let (name, copies) = core::line_to_tuple(line).unwrap();
            assert_eq!(name, "fireflux squad", "input: {line}");
            assert_eq!(copies, 1, "input: {line}");
        }
        let (name, copies) = core::line_to_tuple("1x ponder").unwrap();
        assert_eq!((name.as_str(), copies), ("ponder", 1));
        let (name, copies) = core::line_to_tuple("island 25").unwrap();
        assert_eq!((name.as_str(), copies), ("island", 25));
        assert!(core::line_to_tuple("1").is_err());
        assert!(core::line_to_tuple("!bad 1").is_err());

        // Empty collection stays empty (upstream does not add basics without a valid line).
        assert!(core::parse_collection("", true).unwrap().is_empty());

        let p = core::parse_collection(
            "1 fireflux squad\n1  fireflux squad\n1x fireflux squad\n1 fireflux squad (mtga) 333\nfireflux squad 1",
            true,
        )
        .unwrap();
        assert_eq!(p["fireflux squad"], 5);
        for b in ["island", "mountain", "swamp", "plains", "forest"] {
            assert_eq!(p[b], 25, "basic {b}");
        }

        // Basics are overridden to 4x25=... as upstream collection.update(BASIC_LANDS_DICT).
        let p = core::parse_collection("4 island\n1 lightning bolt", true).unwrap();
        assert_eq!(p["island"], 25);
        assert_eq!(p["lightning bolt"], 1);
        assert_eq!(p["plains"], 25);

        let p = core::parse_collection("island 25\n1 lightning bolt (mtga) 333", false).unwrap();
        assert_eq!(p.len(), 2);
        assert_eq!(p["island"], 25);
        assert_eq!(p["lightning bolt"], 1);

        let err = core::parse_collection("fireflux squad", true).unwrap_err();
        assert!(err.contains("This line is not in the right format"), "{err}");
        let err = core::parse_collection(": bad line", true).unwrap_err();
        assert!(err.contains("This line is not in the right format"), "{err}");
    }

    #[test]
    fn p13_format_tiers_and_card_metadata() {
        let (_dir, conn) = store();
        let formats = core::list_formats(&conn).unwrap();
        let names: Vec<String> = formats["formats"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["name"].as_str().unwrap().to_string())
            .collect();
        for expected in [
            "Standard", "Modern", "Pioneer", "Pauper", "Legacy", "Vintage", "Commander",
            "Commander 1v1", "Historic", "Brawl", "Historic Brawl", "Penny", "Cube",
        ] {
            assert!(names.contains(&expected.to_string()), "missing tier {expected}: {names:?}");
        }
        assert_eq!(formats["count"], json!(13));
        let arena: Vec<(String, bool)> = formats["formats"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| {
                (
                    f["name"].as_str().unwrap().to_string(),
                    f["arena"].as_bool().unwrap(),
                )
            })
            .collect();
        for (name, flag) in arena {
            let expected = matches!(name.as_str(), "Standard" | "Historic" | "Brawl" | "Historic Brawl");
            assert_eq!(flag, expected, "arena flag for {name}");
        }
        // Exact fixture metadata equality for a basic and a non-basic card.
        let cards = fixture_cards();
        assert_eq!(core::card_count(&conn), cards.len() as i64);
        for name in ["Island", "Lightning Bolt"] {
            let expected = cards
                .iter()
                .find(|c| c["name"].as_str() == Some(name))
                .unwrap();
            let got = core::get_card(&conn, name).unwrap().unwrap().to_json();
            assert_eq!(&got, expected, "fixture card mismatch for {name}");
        }
        let bolt = core::get_card(&conn, "lightning bolt").unwrap().unwrap();
        assert!(bolt.rarity.is_some());
        assert_eq!(bolt.card_type, "Instant");
        // Case-insensitive lookup and unknown card.
        assert!(core::get_card(&conn, "LIGHTNING BOLT").unwrap().is_some());
        assert!(core::get_card(&conn, "No Such Card").unwrap().is_none());
        // Names that differ only by underscore normalization resolve.
        assert_eq!(core::resolve_format(&conn, "Commander_1v1").unwrap().name, "Commander 1v1");
        assert_eq!(core::resolve_format(&conn, "Historic_Brawl").unwrap().name, "Historic Brawl");
        assert!(core::resolve_format(&conn, "NopeFormat").is_err());
    }

    #[test]
    fn p13_collection_complete_per_tier() {
        let (_dir, conn) = store();
        let collection = core::parse_collection("4 Lightning Bolt\n4 Mountain\n2 Solitude\n2 Island", true).unwrap();
        let all = core::complete_all(&conn, &collection, "eur", "value").unwrap();
        assert_eq!(all["count"], json!(13));
        assert_eq!(all["formats"].as_array().unwrap().len(), 13);
        for f in all["formats"].as_array().unwrap() {
            assert!(f["decks"].as_array().unwrap().len() >= 1, "no decks in {f}");
            for d in f["decks"].as_array().unwrap() {
                for key in ["name", "format", "tot_price", "your_price", "value", "cards_needed", "cards_total", "rank"] {
                    assert!(!d[key].is_null(), "missing {key} in {d}");
                }
            }
        }
        // Exact math checked independently against the fixture for Legacy Burn.
        let got = core::deck_detail(&conn, "Legacy", "Burn", &collection, "eur").unwrap();
        let (price, your_price, value, needed, total) = expected_deck("Legacy", "Burn", &collection, "eur");
        assert_eq!(got["tot_price"], json!(price), "tot_price");
        assert_eq!(got["your_price"], json!(your_price), "your_price");
        assert_eq!(got["value"], json!(value), "value");
        assert_eq!(got["cards_needed"], json!(needed), "cards_needed");
        assert_eq!(got["cards_total"], json!(total), "cards_total");
        assert_eq!(got["mainboard"], json!(fixture_deck("Legacy", "Burn").0));
        assert_eq!(got["sideboard"], json!(fixture_deck("Legacy", "Burn").1));

        // Owning the four Lightning Bolts reduces cards_needed by 4 and cost by 4x price.
        let (_, _, _, needed_base, _) = expected_deck("Legacy", "Burn", &BTreeMap::new(), "eur");
        let p = core::parse_collection("4 Lightning Bolt", false).unwrap();
        let detail = core::deck_detail(&conn, "Legacy", "Burn", &p, "eur").unwrap();
        assert_eq!(detail["cards_needed"].as_i64().unwrap(), needed_base - 4);
        let bolt = core::get_card(&conn, "Lightning Bolt").unwrap().unwrap();
        let expected_reduction = (4.0 * bolt.prices_eur) as i64;
        let base_detail = core::deck_detail(&conn, "Legacy", "Burn", &BTreeMap::new(), "eur").unwrap();
        assert_eq!(
            base_detail["your_price"].as_i64().unwrap() - expected_reduction,
            detail["your_price"].as_i64().unwrap()
        );
        // Unknown format is a 404-shaped error.
        let err = core::complete_format(&conn, "Nope", &collection, "eur", "value").unwrap_err();
        assert_eq!(err.status, axum::http::StatusCode::NOT_FOUND);
    }

    #[test]
    fn p13_prices_usd_eur() {
        let (_dir, conn) = store();
        let collection = core::parse_collection("4 island\n1 unknown card", false).unwrap();
        let usd = core::value_collection(&conn, &collection, "usd").unwrap();
        let eur = core::value_collection(&conn, &collection, "eur").unwrap();
        assert_eq!(usd["tot_copies"], json!(4));
        assert_eq!(usd["different_cards"], json!(1));
        assert_eq!(usd["tot_value"], json!(1.44));
        assert_eq!(eur["tot_value"], json!(0.24));
        assert_eq!(usd["recognized"][0]["name"], json!("island"));
        assert_eq!(usd["recognized"][0]["price"], json!(0.36));
        assert_eq!(eur["recognized"][0]["price"], json!(0.06));
        assert_eq!(usd["unrecognized"], json!(["unknown card"]));
        assert_eq!(core::normalize_currency("€").unwrap(), "eur");
        assert_eq!(core::normalize_currency("$").unwrap(), "usd");
        assert!(core::normalize_currency("gbp").is_err());
        // Currency affects deck totals too.
        let d_usd = core::deck_detail(&conn, "Legacy", "Burn", &BTreeMap::new(), "usd").unwrap();
        let d_eur = core::deck_detail(&conn, "Legacy", "Burn", &BTreeMap::new(), "eur").unwrap();
        assert!(d_usd["tot_price"].as_i64().unwrap() != d_eur["tot_price"].as_i64().unwrap());
    }

    #[test]
    fn p13_deck_parser_formatter() {
        let (_dir, conn) = store();
        assert_eq!(core::capitalize_word("theRe is a    way"), "There Is a    Way");
        assert_eq!(core::capitalize_word("lIlIANA oF tHe VeIL"), "Liliana of the Veil");
        assert_eq!(core::type_group_for("Legendary Creature"), "Creatures");
        assert_eq!(core::type_group_for("Artifact Land"), "Lands");
        assert_eq!(core::type_group_for("Basic Land"), "Lands");
        assert_eq!(core::type_group_for("Instant"), "Instants");
        assert_eq!(core::type_group_for("Unknown thing"), "Others");

        let text = "4 Lightning Bolt\n2 Mountain\n1 Solitude\nSideboard\n1 Lava Spike\n1 Not A Real Card\n1x\n";
        let opts = FormatOpts {
            deck_name: "Smoke Deck".into(),
            player_name: "Alice".into(),
            event_name: "Local Event".into(),
            role: "Winner".into(),
            note: "note".into(),
        };
        let out = core::format_deck(&conn, text, &opts).unwrap();
        let bbcode = out["bbcode"].as_str().unwrap();
        assert!(bbcode.starts_with("[table][tr][td3][b]Smoke Deck[/b] by Alice Winner[/td3][/tr]"), "{bbcode}");
        assert!(bbcode.contains("4 [card]Lightning Bolt[/card]"), "{bbcode}");
        assert!(bbcode.contains("1 [card]Solitude[/card]"), "{bbcode}");
        assert!(bbcode.contains("2 [card]Mountain[/card]"), "{bbcode}");
        assert!(bbcode.contains("Sideboard (1):\n1 [card]Lava Spike[/card]"), "{bbcode}");
        assert!(bbcode.contains("Main Deck: 7"), "{bbcode}");
        assert!(bbcode.contains("Sideboard: 1"), "{bbcode}");
        assert!(bbcode.contains("Local Event"), "{bbcode}");
        assert!(bbcode.contains("note"), "{bbcode}");
        let html = out["html"].as_str().unwrap();
        assert!(html.contains("<table class=\"deck\""), "{html}");
        assert!(html.contains("<b>Instants (4):</b>"), "{html}");
        assert!(html.contains("https://deckbox.org/mtg/lightning bolt"), "{html}");
        assert!(html.contains("<b>Sideboard: 1</b>"), "{html}");
        assert_eq!(out["main_count"], json!(7));
        assert_eq!(out["sideboard_count"], json!(1));
        assert_eq!(out["ok"], json!(false));
        let mistakes = out["mistakes"].as_array().unwrap();
        assert_eq!(mistakes.len(), 3, "{mistakes:?}");
        assert!(mistakes.iter().any(|m| m["reason"] == json!("unknown_card")));
        assert_eq!(mistakes.iter().filter(|m| m["reason"] == json!("bad_format")).count(), 2);
        let has_instants = out["groups"]
            .as_array()
            .unwrap()
            .iter()
            .any(|g| g["type"] == json!("Instants") && g["copies"] == json!(4));
        assert!(has_instants, "{}", out["groups"]);
        // Deck without sideboard heading reports Sideboard: 0 and no sideboard group.
        let simple = core::format_deck(&conn, "4 Lightning Bolt", &FormatOpts::default()).unwrap();
        assert!(simple["bbcode"].as_str().unwrap().contains("Sideboard: 0"));
        assert_eq!(simple["ok"], json!(true));
        assert!(simple["sideboard"].is_null());
        // parse endpoint mirrors boards.
        let parsed = core::parse_deck_json(&conn, "4 Lightning Bolt\n2 Mountain\nSideboard\n1 Lava Spike").unwrap();
        assert_eq!(parsed["mainboard"], json!({"lightning bolt": 4, "mountain": 2}));
        assert_eq!(parsed["sideboard_map"], json!({"lava spike": 1}));
    }

    #[test]
    fn p13_mtga_export_and_wildcards() {
        let (_dir, conn) = store();
        let basics = core::basic_lands_collection();
        let detail = core::deck_detail(&conn, "Standard", "Dimir Rogues", &basics, "eur").unwrap();
        assert_eq!(detail["arena"], json!(true));
        assert_eq!(detail["cards_total"], json!(60));
        let wc = detail["wc"].as_object().unwrap();
        for key in ["Mythic", "Rare", "Uncommon", "Common"] {
            assert!(wc.contains_key(key), "wc missing {key}");
            assert!(wc[key].as_i64().unwrap() >= 0);
        }
        let mtga = detail["mtga"].as_str().unwrap();
        assert!(mtga.starts_with("Deck\n"), "{mtga}");
        let deck_lines: i64 = mtga
            .lines()
            .skip(1)
            .filter(|l| !l.is_empty())
            .map(|l| l.split(' ').next().unwrap().parse::<i64>().unwrap())
            .sum();
        assert_eq!(deck_lines, 60);

        // Owning the full deck zeroes wildcards needed, cost and cards_needed.
        let (main, side, _) = fixture_deck("Standard", "Dimir Rogues");
        let mut own = BTreeMap::new();
        for (k, v) in main.into_iter().chain(side.into_iter()) {
            own.insert(k.to_lowercase(), v);
        }
        let owned = core::deck_detail(&conn, "Standard", "Dimir Rogues", &own, "eur").unwrap();
        assert_eq!(owned["your_price"], json!(0));
        assert_eq!(owned["cards_needed"], json!(0));
        assert_eq!(owned["value"], json!(100));
        for key in ["Mythic", "Rare", "Uncommon", "Common"] {
            assert_eq!(owned["wc"][key], json!(0), "wildcard {key} not zero");
        }

        // Brawl exports a Commander section + deck.
        let brawl = core::deck_detail(&conn, "Brawl", "Magda, Brazen Outlaw", &basics, "eur").unwrap();
        let brawl_mtga = brawl["mtga"].as_str().unwrap();
        assert!(
            brawl_mtga.starts_with("Commander\n1 Magda, Brazen Outlaw\n\nDeck\n"),
            "{brawl_mtga}"
        );

        // Non-arena decks have no wildcards; sideboarded decks export Sideboard section.
        let legacy = core::deck_detail(&conn, "Legacy", "Burn", &basics, "eur").unwrap();
        assert!(legacy["wc"].is_null());
        let legacy_mtga = legacy["mtga"].as_str().unwrap();
        assert!(legacy_mtga.contains("\nSideboard\n"), "{legacy_mtga}");
        assert!(legacy_mtga.contains("Leyline of the Void"));
    }

    #[test]
    fn p13_ranking_and_cheapest_selection() {
        let (_dir, conn) = store();
        let empty = BTreeMap::new();
        let value_view = core::complete_format(&conn, "Standard", &empty, "eur", "value").unwrap();
        let cheapest_view = core::complete_format(&conn, "Standard", &empty, "eur", "cheapest").unwrap();
        let name_view = core::complete_format(&conn, "Standard", &empty, "eur", "name").unwrap();
        assert_eq!(value_view["count"], json!(2));
        let vals: Vec<i64> = value_view["decks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["value"].as_i64().unwrap())
            .collect();
        assert!(vals.windows(2).all(|w| w[0] >= w[1]), "value sort {vals:?}");
        let prices: Vec<i64> = cheapest_view["decks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["your_price"].as_i64().unwrap())
            .collect();
        assert!(prices.windows(2).all(|w| w[0] <= w[1]), "cheapest sort {prices:?}");
        let names: Vec<String> = name_view["decks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["name"].as_str().unwrap().to_string())
            .collect();
        let mut sorted = names.clone();
        sorted.sort_by_key(|s| s.to_lowercase());
        assert_eq!(names, sorted);
        for (i, d) in cheapest_view["decks"].as_array().unwrap().iter().enumerate() {
            assert_eq!(d["rank"], json!(i as i64 + 1));
        }
        // Owning the full Dimir Rogues deck makes it the cheapest to complete.
        let (main, side, _) = fixture_deck("Standard", "Dimir Rogues");
        let mut own = BTreeMap::new();
        for (k, v) in main.into_iter().chain(side.into_iter()) {
            own.insert(k.to_lowercase(), v);
        }
        let ranked = core::complete_format(&conn, "Standard", &own, "eur", "cheapest").unwrap();
        let first = &ranked["decks"][0];
        assert_eq!(first["name"], json!("Dimir Rogues"));
        assert_eq!(first["your_price"], json!(0));
        assert_eq!(first["value"], json!(100));
        assert_eq!(first["rank"], json!(1));
        // Invalid sort is a 400 bad_sort error.
        let err = core::complete_format(&conn, "Standard", &own, "eur", "sideways").unwrap_err();
        assert_eq!(err.status, axum::http::StatusCode::BAD_REQUEST);
    }

    #[test]
    fn p13_import_cards_and_provenance() {
        let (dir, conn) = store();
        let before = core::card_count(&conn);
        let payload = br#"[{"name":"Smoke Test Card","rarity":"Rare","card_type":"Instant","prices_usd":1.25,"prices_eur":0.95}]"#;
        let res = core::import_cards_payload(&conn, dir.path(), "import-cards:unit-test", payload).unwrap();
        assert_eq!(res["imported"], json!(1));
        assert_eq!(res["inserted"], json!(1));
        assert_eq!(res["provenance_recorded"], json!(true));
        assert_eq!(core::card_count(&conn), before + 1);
        let card = core::get_card(&conn, "Smoke Test Card").unwrap().unwrap();
        assert_eq!(card.prices_usd, 1.25);
        assert_eq!(card.rarity.as_deref(), Some("Rare"));
        // Re-import updates rather than duplicates.
        let res2 = core::import_cards_payload(&conn, dir.path(), "import-cards:unit-test-2", payload).unwrap();
        assert_eq!(res2["inserted"], json!(0));
        assert_eq!(res2["updated"], json!(1));
        assert_eq!(core::card_count(&conn), before + 1);
        // Invalid payload rejected without changing card count.
        let err = core::import_cards_payload(&conn, dir.path(), "bad", b"not json").unwrap_err();
        assert_eq!(err.status, axum::http::StatusCode::BAD_REQUEST);
        assert_eq!(core::card_count(&conn), before + 1);
        // Provenance file contains embedded fixture records and import record with sha.
        let prov = std::fs::read_to_string(dir.path().join("provenance.jsonl")).unwrap();
        assert!(prov.contains("embedded:fixtures/cards.json"), "{prov}");
        assert!(prov.contains("embedded:fixtures/formats.json"), "{prov}");
        assert!(prov.contains("import-cards:unit-test"), "{prov}");
        assert!(prov.contains(res["sha256"].as_str().unwrap()), "{prov}");
        let listed = core::list_provenance(dir.path());
        assert!(listed["count"].as_i64().unwrap() >= 4);
    }

    #[test]
    fn p13_fixture_bounds_documented_and_no_scraping() {
        let cards: Value = serde_json::from_str(FIXTURE_CARDS).unwrap();
        let formats: Value = serde_json::from_str(FIXTURE_FORMATS).unwrap();
        assert!(cards["note"].as_str().unwrap().contains("not the full card corpus"));
        assert!(formats["note"].as_str().unwrap().contains("not the full scraped decklist corpus"));
        assert_eq!(cards["cards"].as_array().unwrap().len(), 509);
        assert_eq!(formats["formats"].as_array().unwrap().len(), 13);
        let decks: usize = formats["formats"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["decks"].as_array().unwrap().len())
            .sum();
        assert_eq!(decks, 15);
        // Fixture decklists only reference cards present in the card fixture.
        let card_names: std::collections::HashSet<String> = cards["cards"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["name"].as_str().unwrap().to_lowercase())
            .collect();
        for f in formats["formats"].as_array().unwrap() {
            for d in f["decks"].as_array().unwrap() {
                for board in ["mainboard", "sideboard"] {
                    for card in d[board].as_object().unwrap().keys() {
                        assert!(card_names.contains(&card.to_lowercase()), "deck card missing from fixture: {card}");
                    }
                }
            }
        }
        // Localization data is intentionally absent; no invented translations.
        assert!(!FIXTURE_CARDS.contains("translations"));
        // The clean-room crate has no network client dependency in its manifest.
        let manifest = include_str!("../Cargo.toml");
        for banned in ["reqwest", "ureq", "hyper", "curl"] {
            assert!(!manifest.contains(banned), "unexpected network crate {banned}");
        }
    }

    #[test]
    fn p13_runtime_contract() {
        let (dir, conn) = store();
        assert_eq!(PORT_ID, "p13-best-mtg-deck");
        let db = dir.path().join("port.sqlite3");
        assert!(db.exists());
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&db).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let tables: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name IN ('cards','formats','decks','deck_cards','collections','imports','meta','schema_migrations')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tables, 8);
        let health = port_core::health_payload(PORT_ID, json!({"cards": core::card_count(&conn)}));
        assert_eq!(health["runtime"], json!("rust-single-binary"));
        // Export snapshot carries deterministic fixture + collections data.
        let snap = core::export_snapshot(&conn, dir.path()).unwrap();
        assert_eq!(snap["port"], json!(PORT_ID));
        assert_eq!(snap["cards"].as_array().unwrap().len(), fixture_cards().len());
        assert_eq!(snap["formats"].as_array().unwrap().len(), 13);
    }
}

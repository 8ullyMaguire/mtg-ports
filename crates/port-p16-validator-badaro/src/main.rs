//! P16 — clean-room Badaro deck validator parity port.
//!
//! One lightweight binary: `serve` (HTTP JSON API + embedded UI), and
//! `--headless` CLI verbs for static format lists, decklist validation,
//! format/card imports, export and provenance. All state lives in SQLite
//! under `--data-dir`; fixture data is embedded or explicitly imported.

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

pub fn ui_asset_count() -> usize {
    UiAssets::iter().count()
}

#[derive(Debug, Clone)]
pub struct PortErr {
    pub status: StatusCode,
    pub code: String,
    pub message: String,
}

impl PortErr {
    pub fn bad_code(code: &str, message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            code: code.to_string(),
            message: message.into(),
        }
    }
    pub fn not_found_code(code: &str, message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            code: code.to_string(),
            message: message.into(),
        }
    }
}

impl std::fmt::Display for PortErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}
impl std::error::Error for PortErr {}

impl From<rusqlite::Error> for PortErr {
    fn from(e: rusqlite::Error) -> Self {
        PortErr::bad_code("storage_error", e.to_string())
    }
}
impl From<serde_json::Error> for PortErr {
    fn from(e: serde_json::Error) -> Self {
        PortErr::bad_code("bad_json", e.to_string())
    }
}
impl From<std::io::Error> for PortErr {
    fn from(e: std::io::Error) -> Self {
        PortErr::bad_code("io_error", e.to_string())
    }
}
impl From<anyhow::Error> for PortErr {
    fn from(e: anyhow::Error) -> Self {
        PortErr::bad_code("internal_error", e.to_string())
    }
}
impl IntoResponse for PortErr {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(json!({
                "error": self.code,
                "message": self.message,
                "success": false
            })),
        )
            .into_response()
    }
}

#[derive(ClapParser)]
#[command(
    name = "port-p16-validator-badaro",
    version,
    about = "Local clean-room static nostalgia-format deck validator port"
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
    Serve {
        #[arg(long, default_value = "127.0.0.1:18116")]
        addr: String,
    },
    Formats,
    FormatShow {
        id: String,
    },
    Cards {
        #[arg(long)]
        format: Option<String>,
        #[arg(long)]
        q: Option<String>,
    },
    Validate {
        format: String,
        #[arg(long)]
        file: Option<PathBuf>,
        #[arg(long)]
        decklist: Option<String>,
    },
    CardCheck {
        format: String,
        card: String,
        #[arg(long, default_value_t = 1)]
        quantity: i64,
        #[arg(long)]
        set: Option<String>,
    },
    ImportFormat {
        path: PathBuf,
    },
    ImportCards {
        path: PathBuf,
    },
    Export {
        #[arg(long)]
        out: PathBuf,
    },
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
    use rusqlite::Connection;
    use serde_json::{json, Value};
    use tempfile::tempdir;

    fn store() -> (tempfile::TempDir, Connection) {
        let dir = tempdir().unwrap();
        let conn = core::open_store(dir.path()).unwrap();
        (dir, conn)
    }

    fn valid_premodern_deck() -> String {
        [
            "// Premodern 60-card fixture deck",
            "Deck",
            "4 Lightning Bolt",
            "4 Swords to Plowshares",
            "4 Wasteland",
            "4 Counterspell",
            "4 Birds of Paradise",
            "4 Llanowar Elves",
            "4 Dark Ritual",
            "4 Wild Mongrel",
            "4 Psychatog",
            "4 Nimble Mongoose",
            "20 Island",
            "Sideboard",
            "4 Duress",
            "4 Fact or Fiction",
            "4 Aquamoeba",
            "3 Circular Logic",
        ]
        .join("\n")
    }

    fn valid_oldschool_deck() -> String {
        [
            "Deck",
            "4 Black Lotus",
            "4 Sol Ring",
            "4 Mishra's Factory",
            "4 Erhnam Djinn",
            "4 Library of Alexandria",
            "4 Serra Angel",
            "4 Hypnotic Specter",
            "4 Ancestral Recall",
            "4 Triskelion",
            "4 Strip Mine",
            "20 Mountain",
        ]
        .join("\n")
    }

    fn card<'a>(result: &'a Value, name: &str) -> &'a Value {
        result["cards"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == json!(name))
            .unwrap_or_else(|| panic!("card {name} missing from {result}"))
    }

    fn reason_codes(card: &Value) -> Vec<String> {
        card["reasons"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn p16_fixture_formats_seed_and_membership() {
        let (dir, conn) = store();
        let formats = core::formats_list(&conn).unwrap();
        assert_eq!(formats["count"], json!(2), "{formats}");
        let ids: Vec<&str> = formats["formats"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, vec!["oldschool", "premodern"]);

        let pre = core::format_show(&conn, "premodern").unwrap();
        assert_eq!(pre["name"], json!("Premodern"));
        assert_eq!(pre["sets_count"], json!(29));
        assert_eq!(pre["banned_count"], json!(33));
        assert_eq!(pre["rules"]["min_maindeck"], json!(60));
        assert_eq!(pre["rules"]["max_copies"], json!(4));
        let sets = pre["sets"].as_array().unwrap();
        assert!(sets.contains(&json!("4ED")) && sets.contains(&json!("TMP")) && sets.contains(&json!("SCG")));
        assert!(!sets.contains(&json!("ISD")));
        let banned = pre["banned"].as_array().unwrap();
        assert!(banned.contains(&json!("Brainstorm")) && banned.contains(&json!("Force of Will")));
        let fixture_hash = port_core::sha256_hex(core::FIXTURE_FORMATS.as_bytes());
        assert_eq!(pre["sha256"], json!(fixture_hash));
        assert_eq!(pre["sha256"].as_str().unwrap().len(), 64);

        let old = core::format_show(&conn, "oldschool").unwrap();
        assert_eq!(old["sets_count"], json!(4));
        assert!(old["banned"].as_array().unwrap().contains(&json!("Chaos Orb")));
        assert!(old["sets"].as_array().unwrap().contains(&json!("ARN")));

        let missing = core::format_show(&conn, "nope").unwrap_err();
        assert_eq!(missing.status, StatusCode::NOT_FOUND);
        assert_eq!(missing.code, "format_not_found");

        let cards = core::cards_list(&conn, None, None).unwrap();
        assert_eq!(cards["count"], json!(50), "fixture card rows");
        let bolts = core::cards_list(&conn, Some("bolt"), None).unwrap();
        assert!(bolts["cards"].as_array().unwrap().iter().any(|c| c["name"] == json!("Lightning Bolt")));
        let pre_cards = core::cards_list(&conn, None, Some("premodern")).unwrap();
        assert!(pre_cards["count"].as_i64().unwrap() < 50);
        assert!(pre_cards["cards"].as_array().unwrap().iter().any(|c| c["name"] == json!("Brainstorm")));
        assert!(!pre_cards["cards"].as_array().unwrap().iter().any(|c| c["name"] == json!("Black Lotus")));

        let prov = core::provenance_records(dir.path()).unwrap();
        assert_eq!(prov["count"], json!(2), "{prov}");
        let prov_text = std::fs::read_to_string(dir.path().join("provenance.jsonl")).unwrap();
        assert!(prov_text.contains("embedded:fixtures/formats.json"));
        assert!(prov_text.contains("embedded:fixtures/cards.jsonl"));
        assert!(prov_text.contains(&fixture_hash));
    }

    #[test]
    fn p16_decklist_parser_shapes_and_errors() {
        let text = [
            "# comment line",
            "4 Lightning Bolt",
            "2x Swords to Plowshares",
            "Wasteland x3",
            "4 Brainstorm (ICE) 61",
            "// another comment",
            "Sideboard:",
            "1 Duress",
            "2 Fact or Fiction (INV)",
            "Commander",
            "1 Psychatog",
        ]
        .join("\n");
        let parsed = core::parse_decklist(&text).unwrap();
        assert_eq!(parsed.main.len(), 4);
        assert_eq!(parsed.side.len(), 2);
        assert_eq!(parsed.commander.len(), 1);
        assert_eq!(parsed.main[0].quantity, 4);
        assert_eq!(parsed.main[0].name, "Lightning Bolt");
        assert_eq!(parsed.main[1].quantity, 2);
        assert_eq!(parsed.main[1].name, "Swords to Plowshares");
        assert_eq!(parsed.main[2].quantity, 3);
        assert_eq!(parsed.main[2].name, "Wasteland");
        assert_eq!(parsed.main[3].name, "Brainstorm");
        assert_eq!(parsed.main[3].set.as_deref(), Some("ICE"));
        assert_eq!(parsed.side[0].name, "Duress");
        assert_eq!(parsed.side[1].name, "Fact or Fiction");
        assert_eq!(parsed.side[1].set.as_deref(), Some("INV"));
        assert_eq!(parsed.commander[0].name, "Psychatog");

        let suffix_num = core::parse_decklist("Lightning Bolt 4").unwrap();
        assert_eq!(suffix_num.main[0].quantity, 4);
        assert_eq!(suffix_num.main[0].name, "Lightning Bolt");

        for bad in ["Not a deck line", "0 Lightning Bolt", "# only comment", "4 "] {
            let err = core::parse_decklist(bad).unwrap_err();
            assert_eq!(err.code, "bad_decklist", "{bad}: {err}");
        }
    }

    #[test]
    fn p16_premodern_validation_and_per_card_reasons() {
        let (_dir, conn) = store();
        let valid = core::validate_deck(&conn, "premodern", &valid_premodern_deck()).unwrap();
        assert_eq!(valid["valid"], json!(true), "{valid}");
        assert_eq!(valid["parsed"]["maindeck_count"], json!(60));
        assert_eq!(valid["parsed"]["sideboard_count"], json!(15));
        assert_eq!(valid["verdict_counts"]["cards"], json!(15));
        assert_eq!(valid["verdict_counts"]["illegal"], json!(0));
        assert_eq!(valid["errors"].as_array().unwrap().len(), 0);
        assert_eq!(valid["format_meta"]["sha256"], json!(port_core::sha256_hex(core::FIXTURE_FORMATS.as_bytes())));
        assert_eq!(card(&valid, "Island")["legal"], json!(true));
        assert_eq!(card(&valid, "Island")["quantity"], json!(20));
        assert_eq!(card(&valid, "Lightning Bolt")["legal"], json!(true));
        assert!(card(&valid, "Lightning Bolt")["legal_printings"].as_array().unwrap().contains(&json!("4ED")));

        let bad = [
            "5 Lightning Bolt",
            "1 Brainstorm",
            "4 Liliana of the Veil",
            "1 Mystery Card",
            "25 Island",
            "Sideboard",
            "16 Plains",
        ]
        .join("\n");
        let result = core::validate_deck(&conn, "premodern", &bad).unwrap();
        assert_eq!(result["valid"], json!(false), "{result}");
        assert_eq!(reason_codes(card(&result, "Lightning Bolt")), vec!["too_many_copies"]);
        assert_eq!(reason_codes(card(&result, "Brainstorm")), vec!["banned"]);
        assert_eq!(reason_codes(card(&result, "Liliana of the Veil")), vec!["not_in_format"]);
        assert_eq!(reason_codes(card(&result, "Mystery Card")), vec!["unknown_card"]);
        assert_eq!(card(&result, "Island")["legal"], json!(true), "20 basic lands are exempt");
        assert_eq!(card(&result, "Plains")["legal"], json!(true), "16 sideboard basics are exempt from 4-of");
        let error_codes: Vec<&str> = result["errors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["code"].as_str().unwrap())
            .collect();
        assert!(error_codes.contains(&"deck_too_small"), "{error_codes:?}");
        assert!(error_codes.contains(&"sideboard_too_large"), "{error_codes:?}");
        assert_eq!(result["verdict_counts"]["illegal"], json!(4));

        let bolt = core::card_check(&conn, "premodern", "Lightning Bolt", 1, None).unwrap();
        assert_eq!(bolt["legal"], json!(true));
        assert_eq!(bolt["card"]["reasons"], json!([]));
        let brainstorm = core::card_check(&conn, "premodern", "brainstorm", 1, None).unwrap();
        assert_eq!(brainstorm["legal"], json!(false));
        assert_eq!(brainstorm["card"]["name"], json!("Brainstorm"));
        assert_eq!(brainstorm["card"]["reasons"], json!(["banned"]));
        let too_many = core::card_check(&conn, "premodern", "Lightning Bolt", 5, None).unwrap();
        assert_eq!(too_many["card"]["reasons"], json!(["too_many_copies"]));
        let set_bad = core::card_check(&conn, "premodern", "Lightning Bolt", 1, Some("ISD")).unwrap();
        let set_reasons = reason_codes(&set_bad["card"]);
        assert!(set_reasons.contains(&"unknown_printing".to_string()), "{set_reasons:?}");
        assert!(set_reasons.contains(&"printing_not_in_format".to_string()), "{set_reasons:?}");
        let unknown = core::card_check(&conn, "premodern", "Mystery Card", 1, None).unwrap();
        assert_eq!(unknown["card"]["reasons"], json!(["unknown_card"]));

        let missing = core::card_check(&conn, "vintage", "Lightning Bolt", 1, None).unwrap_err();
        assert_eq!(missing.status, StatusCode::NOT_FOUND);
        assert_eq!(missing.code, "format_not_found");
        let parse_err = core::validate_deck(&conn, "premodern", "oops").unwrap_err();
        assert_eq!(parse_err.code, "bad_decklist");
        let unknown_fmt = core::validate_deck(&conn, "nope", &valid_premodern_deck()).unwrap_err();
        assert_eq!(unknown_fmt.code, "format_not_found");
    }

    #[test]
    fn p16_restricted_and_singleton_rules_via_import() {
        let (dir, conn) = store();
        let formats_path = dir.path().join("custom_formats.json");
        std::fs::write(
            &formats_path,
            r#"[
              {"id":"test-restricted","name":"Test Restricted","sets":["4ED"],"banned":["Dark Ritual"],"restricted":["Lightning Bolt"],
               "rules":{"min_maindeck":0,"max_maindeck":2000,"max_copies":4,"max_sideboard":2,"singleton":false,"basic_land_exempt":true}},
              {"id":"test-singleton","name":"Test Singleton","sets":["4ED"],
               "rules":{"min_maindeck":0,"max_maindeck":2000,"max_copies":4,"max_sideboard":15,"singleton":true,"basic_land_exempt":true}}
            ]"#,
        )
        .unwrap();
        let imported = core::import_formats_file(&conn, dir.path(), &formats_path).unwrap();
        assert_eq!(imported["imported"], json!(2));
        assert_eq!(imported["provenance_recorded"], json!(true));
        assert_eq!(imported["format_ids"], json!(["test-restricted", "test-singleton"]));
        assert_eq!(imported["sha256"].as_str().unwrap().len(), 64);
        assert!(imported["source"].as_str().unwrap().starts_with("import-format:"));
        assert_eq!(core::formats_list(&conn).unwrap()["count"], json!(4));
        assert_eq!(core::format_show(&conn, "test-restricted").unwrap()["rules"]["max_sideboard"], json!(2));

        let restricted = core::validate_deck(
            &conn,
            "test-restricted",
            "2 Lightning Bolt\n1 Dark Ritual\n1 Sol Ring",
        )
        .unwrap();
        assert_eq!(restricted["valid"], json!(false));
        assert_eq!(reason_codes(card(&restricted, "Lightning Bolt")), vec!["restricted"]);
        assert_eq!(reason_codes(card(&restricted, "Dark Ritual")), vec!["banned"]);
        assert_eq!(reason_codes(card(&restricted, "Sol Ring")), vec!["not_in_format"]);
        let side_bad = core::validate_deck(&conn, "test-restricted", "1 Lightning Bolt\nSideboard\n4 Island").unwrap();
        assert!(side_bad["errors"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["code"] == json!("sideboard_too_large")));

        let singleton = core::validate_deck(&conn, "test-singleton", "2 Lightning Bolt\n20 Island").unwrap();
        assert_eq!(singleton["valid"], json!(false));
        assert_eq!(reason_codes(card(&singleton, "Lightning Bolt")), vec!["singleton_violation"]);
        assert_eq!(card(&singleton, "Island")["legal"], json!(true), "basic lands stay exempt in singleton");

        // Re-import keeps hashes/ids idempotent and appends provenance.
        let again = core::import_formats_file(&conn, dir.path(), &formats_path).unwrap();
        assert_eq!(again["sha256"], imported["sha256"]);
        assert_eq!(core::formats_list(&conn).unwrap()["count"], json!(4));
        let prov = core::provenance_records(dir.path()).unwrap();
        assert_eq!(prov["count"], json!(4), "{prov}");
        let prov_text = std::fs::read_to_string(dir.path().join("provenance.jsonl")).unwrap();
        assert!(prov_text.contains("import-format:custom_formats.json"));

        // Invalid format definition is rejected before provenance is recorded.
        let bad_fmt = dir.path().join("bad_format.json");
        std::fs::write(&bad_fmt, r#"{"id":"bad","sets":[]}"#).unwrap();
        let err = core::import_formats_file(&conn, dir.path(), &bad_fmt).unwrap_err();
        assert_eq!(err.code, "bad_format_definition");
        assert_eq!(core::provenance_records(dir.path()).unwrap()["count"], json!(4));

        // Definition-valued imports (HTTP path).
        let value = json!({"definition": {"id": "test-value", "name": "Test Value", "sets": ["TMP"], "rules": {"min_maindeck": 0}}});
        let val_imp = core::import_formats_value(&conn, dir.path(), &value["definition"]).unwrap();
        assert_eq!(val_imp["imported"], json!(1));
        assert_eq!(core::format_show(&conn, "test-value").unwrap()["sets_count"], json!(1));

        // Card fixture import (JSONL) and value import (array).
        let cards_path = dir.path().join("extra_cards.jsonl");
        std::fs::write(
            &cards_path,
            "{\"name\":\"Smoke Test Card\",\"set\":\"4ED\",\"rarity\":\"common\",\"type_line\":\"Instant\"}\n",
        )
        .unwrap();
        let cards_imp = core::import_cards_file(&conn, dir.path(), &cards_path).unwrap();
        assert_eq!(cards_imp["imported"], json!(1));
        assert_eq!(cards_imp["provenance_recorded"], json!(true));
        assert!(cards_imp["source"].as_str().unwrap().starts_with("import-cards:"));
        assert_eq!(core::cards_list(&conn, Some("smoke test"), None).unwrap()["count"], json!(1));
        let check = core::card_check(&conn, "premodern", "Smoke Test Card", 1, None).unwrap();
        assert_eq!(check["legal"], json!(true));
        let card_value = json!([{"name": "Array Card", "set": "5ED", "rarity": "common", "type_line": "Sorcery"}]);
        let card_val_imp = core::import_cards_value(&conn, dir.path(), &card_value).unwrap();
        assert_eq!(card_val_imp["imported"], json!(1));
        assert_eq!(core::card_check(&conn, "premodern", "Array Card", 1, None).unwrap()["legal"], json!(true));
        let prov_text = std::fs::read_to_string(dir.path().join("provenance.jsonl")).unwrap();
        assert!(prov_text.contains("import-cards:extra_cards.jsonl"));
        assert!(prov_text.contains("import-cards:http"));

        let out = dir.path().join("snapshot.json");
        let exported = core::export_to_file(&conn, &out).unwrap();
        assert_eq!(exported["formats"], json!(5));
        assert!(exported["bytes"].as_i64().unwrap() > 200);
        let snap: Value = serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
        assert_eq!(snap["port"], json!("p16-validator-badaro"));
        assert_eq!(snap["formats"].as_array().unwrap().len(), 5);
        assert!(snap["cards"].as_array().unwrap().len() >= 52);
    }

    #[test]
    fn p16_oldschool_format_rules_and_health() {
        let (dir, conn) = store();
        let valid = core::validate_deck(&conn, "oldschool", &valid_oldschool_deck()).unwrap();
        assert_eq!(valid["valid"], json!(true), "{valid}");
        assert_eq!(valid["parsed"]["maindeck_count"], json!(60));
        assert_eq!(card(&valid, "Mountain")["quantity"], json!(20));

        let chaos = core::card_check(&conn, "oldschool", "Chaos Orb", 1, None).unwrap();
        assert_eq!(chaos["legal"], json!(false));
        assert_eq!(chaos["card"]["reasons"], json!(["banned"]));
        let sol = core::card_check(&conn, "oldschool", "Sol Ring", 1, None).unwrap();
        assert_eq!(sol["legal"], json!(true));
        let wasteland = core::card_check(&conn, "oldschool", "Wasteland", 1, None).unwrap();
        assert_eq!(wasteland["card"]["reasons"], json!(["not_in_format"]));
        let sol_pre = core::card_check(&conn, "premodern", "Sol Ring", 1, None).unwrap();
        assert_eq!(sol_pre["card"]["reasons"], json!(["not_in_format"]));

        let health = core::healthz_payload(&conn, dir.path(), ui_asset_count());
        assert_eq!(health["status"], json!("ok"));
        assert_eq!(health["port"], json!("p16-validator-badaro"));
        assert_eq!(health["formats"], json!(2));
        assert_eq!(health["cards"], json!(50));
        assert_eq!(health["provenance_records"], json!(2));
        assert_eq!(health["shared_ui_assets"], json!(1));
        assert_eq!(health["ui_assets"], json!(3));
    }

    #[test]
    fn p16_cardlist_validator_original_semantics() {
        let (_dir, conn) = store();
        let valid = core::validate_cardlist(
            &conn,
            "premodern",
            "4 Lightning Bolt\n4x Swords to Plowshares\nWasteland\n# comment line\n04 Island",
        )
        .unwrap();
        assert_eq!(valid["valid"], json!(true), "{valid}");
        assert_eq!(valid["text"], json!("No errors found in this card list"));
        assert_eq!(valid["checked_lines"], json!(4), "{valid}");
        assert_eq!(valid["messages"], json!([]));

        let mixed = core::validate_cardlist(
            &conn,
            "premodern",
            "4 Brainstorm\n4 Mystery Card\n4 liliana of the veil\n5 Lightning Bolt\n4 Lightning Bolt (XYZ)\n4 Lightning Bolt (4ED) extra\n4 Brainstorm\n# ignored",
        )
        .unwrap();
        assert_eq!(mixed["valid"], json!(false), "{mixed}");
        assert_eq!(
            mixed["text"],
            json!(
                "Brainstorm is banned in this format\n\
                 Mystery Card is not part of this format\n\
                 liliana of the veil is not part of this format\n\
                 Lightning Bolt  extra is not part of this format\n\
                 Brainstorm is banned in this format"
            ),
            "{mixed}"
        );
        assert_eq!(mixed["checked_lines"], json!(7), "{mixed}");
        let cards = mixed["cards"].as_array().unwrap();
        let bolt = cards.iter().find(|c| c["line"] == json!(4)).unwrap();
        assert_eq!(bolt["legal"], json!(true), "quantities are ignored: {bolt}");
        let paren = cards.iter().find(|c| c["line"] == json!(5)).unwrap();
        assert_eq!(paren["legal"], json!(true), "parenthetical notes are ignored: {paren}");
        let banned = cards.iter().find(|c| c["line"] == json!(7)).unwrap();
        assert_eq!(banned["reason"], json!("banned"));

        for (deck, want) in [
            ("", "Card list is empty"),
            ("   \n\n", "Card list is empty"),
            ("# only comment", "Card list is empty"),
            ("  # leading-space comment", "Card list is empty"),
            ("4 # comment after quantity", "Card list is empty"),
        ] {
            let res = core::validate_cardlist(&conn, "premodern", deck).unwrap();
            assert_eq!(res["text"], json!(want), "{deck:?}: {res}");
            assert_eq!(res["valid"], json!(false));
        }

        let odd = core::validate_cardlist(
            &conn,
            "premodern",
            "garbage line\nLightning Bolt 4\nLightning Bolt x4\n4. Lightning Bolt\n4) Lightning Bolt\n  4 Lightning Bolt\n\t4 Lightning Bolt\n4 Lightning Bolt (4ED",
        )
        .unwrap();
        assert_eq!(
            odd["text"],
            json!(
                "garbage line is not part of this format\n\
                 Lightning Bolt 4 is not part of this format\n\
                 Lightning Bolt x4 is not part of this format\n\
                 4. Lightning Bolt is not part of this format\n\
                 4) Lightning Bolt is not part of this format\n\
                 4 Lightning Bolt is not part of this format\n\
                 4 Lightning Bolt is not part of this format\n\
                 Lightning Bolt (4ED is not part of this format"
            ),
            "{odd}"
        );

        let case = core::validate_cardlist(&conn, "premodern", "4 brainstorm\n4 BRAINSTORM").unwrap();
        assert_eq!(
            case["text"],
            json!("brainstorm is banned in this format\nBRAINSTORM is banned in this format")
        );
        let old = core::validate_cardlist(&conn, "oldschool", "4 Black Lotus\n4 Brainstorm").unwrap();
        assert_eq!(
            old["text"],
            json!("Brainstorm is not part of this format"),
            "{old}"
        );

        let missing = core::validate_cardlist(&conn, "vintage", "4 Lightning Bolt").unwrap_err();
        assert_eq!(missing.status, StatusCode::NOT_FOUND);
        assert_eq!(missing.code, "format_not_found");
    }

    #[test]
    fn p16_ui_original_theme_and_cardlist_tokens() {
        let html = UiAssets::get_asset("index.html").unwrap().1;
        let html = String::from_utf8(html).unwrap();
        for needle in [
            "<title>🐴 MTG Deck Validator</title>",
            "Badaro Validator",
            "id=\"validateForm\"",
            "id=\"formatSelect\"",
            "id=\"deckInput\"",
            "for=\"deckInput\"",
            "id=\"resultOutput\"",
            "for=\"resultOutput\"",
            "readonly",
            "id=\"cardForm\"",
            "id=\"importForm\"",
            "Format:",
            "Card List:",
            "Result:",
        ] {
            assert!(html.contains(needle), "index.html missing {needle:?}");
        }
        let js = UiAssets::get_asset("app.js").unwrap().1;
        let js = String::from_utf8(js).unwrap();
        for needle in [
            "/api/validate/cardlist",
            "/api/validate",
            "/api/formats/",
            "cardForm",
            "resultOutput",
        ] {
            assert!(js.contains(needle), "app.js missing {needle:?}");
        }
        let css = UiAssets::get_asset("app.css").unwrap().1;
        let css = String::from_utf8(css).unwrap();
        for needle in [
            "color-scheme: light",
            "linear-gradient",
            "#e9ecef",
            "max-width: 720px",
            "overflow-wrap",
            ":focus-visible",
        ] {
            assert!(css.contains(needle), "app.css missing {needle:?}");
        }
    }
}

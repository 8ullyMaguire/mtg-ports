//! P13 — headless CLI dispatch.

use crate::core::{self, FormatOpts};
use crate::Command;
use anyhow::{anyhow, Result};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::io::Read;
use std::path::Path;

fn api_err(e: crate::PortErr) -> anyhow::Error {
    anyhow!(e.message)
}

fn print_json(v: &Value) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(v)?);
    Ok(())
}

fn read_input(path: &Option<String>) -> Result<String> {
    match path.as_deref() {
        None | Some("-") => {
            let mut buf = String::new();
            std::io::stdin().read_to_string(&mut buf)?;
            Ok(buf)
        }
        Some(p) => Ok(std::fs::read_to_string(p)?),
    }
}

fn collection_from_path(path: &Option<String>, add_basics: bool) -> Result<std::collections::BTreeMap<String, i64>> {
    match path.as_deref() {
        None => {
            // A bare CLI call with no input uses the upstream default: basic lands only.
            Ok(core::basic_lands_collection())
        }
        Some("-") => {
            let text = read_input(path)?;
            core::parse_collection(&text, add_basics).map_err(anyhow::Error::msg)
        }
        Some(p) => {
            let text = std::fs::read_to_string(p)?;
            core::parse_collection(&text, add_basics).map_err(anyhow::Error::msg)
        }
    }
}

pub fn dispatch(cli: &crate::Cli, conn: &Connection, data_dir: &Path) -> Result<()> {
    let Some(cmd) = &cli.command else {
        print_json(&json!({
            "port": core::PORT_ID,
            "version": port_core::VERSION,
            "commands": ["serve", "formats", "cards", "card-show", "collection-parse", "collection-save",
                         "collection-value", "collection-complete", "deck-parse", "deck-format", "deck-show",
                         "export-mtga", "import-cards", "export", "import", "provenance"]
        }))?;
        return Ok(());
    };
    match cmd {
        Command::Serve { .. } => unreachable!("serve handled in main"),
        Command::Formats => {
            let v = core::list_formats(conn).map_err(api_err)?;
            print_json(&v)
        }
        Command::Cards { q } => {
            let v = core::list_cards(conn, q.as_deref()).map_err(api_err)?;
            print_json(&v)
        }
        Command::CardShow { name } => {
            let card = core::get_card(conn, name)
                .map_err(api_err)?
                .ok_or_else(|| anyhow!("not_found: card '{name}' does not exist"))?;
            print_json(&card.to_json())
        }
        Command::CollectionParse { path, no_basics } => {
            let text = read_input(path)?;
            let map = core::parse_collection(&text, !no_basics).map_err(anyhow::Error::msg)?;
            let (total, different) = core::collection_totals(&map);
            print_json(&json!({
                "collection": map,
                "cards": map,
                "total_copies": total,
                "different_cards": different,
                "add_basics": !no_basics,
            }))
        }
        Command::CollectionSave { name, path, no_basics } => {
            let text = read_input(path)?;
            let v = core::save_collection(conn, name, &text, !no_basics).map_err(api_err)?;
            print_json(&v)
        }
        Command::CollectionValue { path, currency, no_basics } => {
            let cur = core::normalize_currency(currency).map_err(api_err)?;
            let text = read_input(path)?;
            let map = core::parse_collection(&text, !no_basics).map_err(anyhow::Error::msg)?;
            let v = core::value_collection(conn, &map, cur).map_err(api_err)?;
            print_json(&v)
        }
        Command::CollectionComplete { path, format, currency, sort, no_basics } => {
            let cur = core::normalize_currency(currency).map_err(api_err)?;
            let map = collection_from_path(path, !no_basics)?;
            let v = core::complete_option(conn, &map, format.as_deref(), cur, sort).map_err(api_err)?;
            print_json(&v)
        }
        Command::DeckParse { path } => {
            let text = read_input(path)?;
            let v = core::parse_deck_json(conn, &text).map_err(api_err)?;
            print_json(&v)
        }
        Command::DeckFormat { path, deck_name, player_name, event_name, role, note } => {
            let text = read_input(path)?;
            let opts = FormatOpts {
                deck_name: deck_name.clone(),
                player_name: player_name.clone(),
                event_name: event_name.clone(),
                role: role.clone(),
                note: note.clone(),
            };
            let v = core::format_deck(conn, &text, &opts).map_err(api_err)?;
            print_json(&v)
        }
        Command::DeckShow { format, deck, collection, collection_file, currency } => {
            let cur = core::normalize_currency(currency).map_err(api_err)?;
            let map = if let Some(id) = collection {
                core::collection_cards_by_id(conn, *id).map_err(api_err)?
            } else if let Some(path) = collection_file {
                let text = std::fs::read_to_string(path)?;
                core::parse_collection(&text, true).map_err(anyhow::Error::msg)?
            } else {
                core::basic_lands_collection()
            };
            let v = core::deck_detail(conn, format, deck, &map, cur).map_err(api_err)?;
            print_json(&v)
        }
        Command::ExportMtga { format, deck, out, raw } => {
            let map = core::basic_lands_collection();
            let v = core::deck_detail(conn, format, deck, &map, "eur").map_err(api_err)?;
            let content = v["mtga"].as_str().unwrap_or("").to_string();
            if let Some(path) = out {
                std::fs::write(path, &content)?;
            }
            if *raw {
                print!("{content}");
            } else {
                print_json(&json!({
                    "format": v["format"],
                    "deck": v["name"],
                    "bytes": content.len(),
                    "out": out.as_ref().map(|p| p.display().to_string()),
                    "content": content,
                }))?;
            }
            Ok(())
        }
        Command::ImportCards { path } => {
            let bytes = std::fs::read(path)?;
            let source = format!("import-cards:{}", path.display());
            let v = core::import_cards_payload(conn, data_dir, &source, &bytes).map_err(api_err)?;
            print_json(&v)
        }
        Command::Import { path } => {
            let bytes = std::fs::read(path)?;
            let source = format!("import:{}", path.display());
            let v = core::import_cards_payload(conn, data_dir, &source, &bytes).map_err(api_err)?;
            print_json(&v)
        }
        Command::Export { out } => {
            let snapshot = core::export_snapshot(conn, data_dir).map_err(api_err)?;
            let text = serde_json::to_string_pretty(&snapshot)?;
            std::fs::write(out, &text)?;
            let sha = port_core::sha256_hex(text.as_bytes());
            let _ = port_core::record_provenance(data_dir, "export:snapshot", &sha, text.len());
            print_json(&json!({
                "out": out.display().to_string(),
                "bytes": text.len(),
                "sha256": sha,
                "cards": snapshot["cards"].as_array().map(|a| a.len()).unwrap_or(0),
                "formats": snapshot["formats"].as_array().map(|a| a.len()).unwrap_or(0),
                "collections": snapshot["collections"].as_array().map(|a| a.len()).unwrap_or(0),
            }))
        }
        Command::Provenance => {
            let v = core::list_provenance(data_dir);
            print_json(&v)
        }
    }
}


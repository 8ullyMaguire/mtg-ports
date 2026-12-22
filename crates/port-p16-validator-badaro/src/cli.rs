//! P16 — CLI surface (`--headless` + `serve`).

use crate::core;
use crate::{Cli, Command};
use anyhow::Result;
use rusqlite::Connection;
use serde_json::{json, Value};
use std::path::Path;

fn print_json(v: &Value) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(v)?);
    Ok(())
}

pub fn dispatch(cli: &Cli, conn: &Connection, data_dir: &Path) -> Result<()> {
    let Some(cmd) = &cli.command else {
        return Err(anyhow::anyhow!("a subcommand is required (try --help)"));
    };
    let value: Value = match cmd {
        Command::Serve { .. } => return Err(anyhow::anyhow!("serve is handled by main")),
        Command::Formats => core::formats_list(conn)?,
        Command::FormatShow { id } => core::format_show(conn, id)?,
        Command::Cards { format, q } => core::cards_list(conn, q.as_deref(), format.as_deref())?,
        Command::Validate { format, file, decklist } => {
            let text = if let Some(path) = file {
                std::fs::read_to_string(path)?
            } else if let Some(d) = decklist {
                d.clone()
            } else {
                return Err(anyhow::anyhow!("validate requires --file <path> or --decklist <text>"));
            };
            core::validate_deck(conn, format, &text)?
        }
        Command::CardCheck { format, card, quantity, set } => {
            core::card_check(conn, format, card, *quantity, set.as_deref())?
        }
        Command::ImportFormat { path } => core::import_formats_file(conn, data_dir, Path::new(path))?,
        Command::ImportCards { path } => core::import_cards_file(conn, data_dir, Path::new(path))?,
        Command::Export { out } => core::export_to_file(conn, Path::new(out))?,
        Command::Provenance => core::provenance_records(data_dir)?,
    };
    print_json(&value)
}

#[allow(dead_code)]
fn _json_helper() -> Value {
    json!({})
}

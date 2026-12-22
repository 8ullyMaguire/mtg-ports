//! P26 — clean-room landlord + mtgoncurve.com parity port binary.

use anyhow::{anyhow, bail, Context, Result};
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Args as ClapArgs, Parser as ClapParser, Subcommand};
use port_core::{health_payload, open_db, record_provenance, resolve_data_dir, sha256_hex};
use port_p26_landlord::{
    build_analysis, card_list_value, decode_permalink, encode_permalink, fixture_hashes,
    inspect_deck, normalize_run, parse_scryfall_cards, run_simulation, Card, CardDb,
    PermalinkInputs, RunInput, ATTRIBUTION, ASSUMPTIONS, FIXTURE_CARDS, FIXTURE_DECK, MIGRATION_SQL,
    PORT_ID,
};
use rusqlite::{params, Connection, OptionalExtension};
use rust_embed::RustEmbed;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const ROUTE_COUNT: usize = 21;

type Db = Arc<Mutex<Connection>>;

#[derive(RustEmbed)]
#[folder = "assets/"]
struct OwnAssets;

#[derive(Clone)]
struct AppState {
    db: Db,
    data_dir: Arc<PathBuf>,
}

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

#[derive(ClapParser)]
#[command(
    name = "port-p26-landlord",
    version,
    about = "Local clean-room mtgoncurve/landlord on-curve simulation port (CLI + HTTP + UI)"
)]
struct Cli {
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,
    #[arg(long, global = true)]
    headless: bool,
    #[arg(long, global = true)]
    import: Option<PathBuf>,
    #[arg(long, global = true)]
    export: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(ClapArgs, Clone, Debug)]
struct RunArgs {
    #[arg(long)]
    code: Option<String>,
    #[arg(long)]
    file: Option<PathBuf>,
    #[arg(long, default_value_t = 1000)]
    runs: usize,
    #[arg(long)]
    on_the_play: bool,
    #[arg(long)]
    on_the_draw: bool,
    #[arg(long, default_value_t = 7)]
    initial_hand_size: usize,
    #[arg(long, default_value_t = 5)]
    mulligan_down_to: usize,
    #[arg(long, default_value = "0,1,6,7")]
    mulligan_on_lands: String,
    #[arg(long)]
    cards_to_keep: Option<PathBuf>,
    #[arg(long)]
    seed: Option<u64>,
    #[arg(long, default_value = "london")]
    strategy: String,
}

#[derive(ClapArgs, Clone, Debug)]
struct DeckArgs {
    #[arg(long)]
    code: Option<String>,
    #[arg(long)]
    file: Option<PathBuf>,
}

#[derive(Subcommand)]
enum Command {
    Serve {
        #[arg(long, default_value = "127.0.0.1:18126")]
        addr: String,
    },
    Status,
    Run(RunArgs),
    Analysis(RunArgs),
    Inspect(DeckArgs),
    Permalink(RunArgs),
    DecodePermalink {
        v0: String,
    },
    Cards {
        #[arg(long)]
        query: Option<String>,
    },
    ImportCards {
        file: PathBuf,
        #[arg(long)]
        version: Option<String>,
        #[arg(long)]
        source: Option<String>,
    },
    ExportCards {
        #[arg(long)]
        out: Option<PathBuf>,
    },
    Snapshots,
    Snapshot {
        id: i64,
    },
    Simulations,
    Simulation {
        id: i64,
    },
    Provenance,
    Export {
        file: PathBuf,
    },
    Import {
        file: PathBuf,
        #[arg(long)]
        source: Option<String>,
    },
    SampleDeck,
}

fn main() {
    if let Err(err) = run() {
        eprintln!("error: {err:#}");
        std::process::exit(1);
    }
}

fn print_json(value: &Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".into())
    );
}

fn read_text(path: &Path) -> Result<String> {
    if path.as_os_str() == "-" {
        use std::io::Read;
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s)?;
        Ok(s)
    } else {
        fs::read_to_string(path).with_context(|| format!("read {}", path.display()))
    }
}

fn write_text(path: &Path, text: &str) -> Result<()> {
    if path.as_os_str() == "-" {
        print!("{text}");
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(path, text).with_context(|| format!("write {}", path.display()))
}

fn deck_code_from(code: &Option<String>, file: &Option<PathBuf>) -> Result<String> {
    if let Some(path) = file {
        return read_text(path);
    }
    if let Some(code) = code {
        if code == "-" {
            return read_text(Path::new("-"));
        }
        return Ok(code.clone());
    }
    bail!("bad_query: provide --code <decklist> or --file <path>")
}

fn parse_lands(raw: &str) -> Result<Vec<usize>> {
    let mut out = Vec::new();
    for part in raw.split(',') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        out.push(
            p.parse::<usize>()
                .map_err(|_| anyhow!("bad_query: mulligan-on-lands values must be numbers"))?,
        );
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

fn run_args_to_input(args: &RunArgs) -> Result<RunInput> {
    let code = deck_code_from(&args.code, &args.file)?;
    let cards_to_keep = match &args.cards_to_keep {
        Some(path) => Some(read_text(path)?),
        None => None,
    };
    let on_the_play = if args.on_the_draw { false } else { !args.on_the_draw };
    let mut input = RunInput {
        code,
        runs: args.runs,
        on_the_play,
        initial_hand_size: args.initial_hand_size,
        mulligan_down_to: args.mulligan_down_to,
        mulligan_on_lands: parse_lands(&args.mulligan_on_lands)?,
        acceptable_hand_list: Vec::new(),
        cards_to_keep,
        seed: args.seed,
        strategy: Some(args.strategy.clone()),
    };
    if args.on_the_play && args.on_the_draw {
        bail!("bad_query: choose either --on-the-play or --on-the-draw");
    }
    if args.on_the_play {
        input.on_the_play = true;
    }
    Ok(input)
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    let data_dir = resolve_data_dir(PORT_ID, cli.data_dir.as_deref())?;
    let conn = open_db(&data_dir, &[("0001_init", MIGRATION_SQL)])?;
    seed_if_empty(&conn, &data_dir)?;

    let mut global_import: Option<Value> = None;
    if let Some(path) = &cli.import {
        let raw = read_text(path)?;
        let source = format!("file:{}", path.display());
        let summary = import_any(&conn, &data_dir, &raw, &source)?;
        global_import = Some(summary.clone());
        eprintln!("imported {}", path.display());
    }
    let mut global_export: Option<Value> = None;
    if let Some(path) = &cli.export {
        let doc = export_state(&conn)?;
        let text = serde_json::to_string_pretty(&doc)?;
        write_text(path, &text)?;
        global_export = Some(json!({
            "exported": true,
            "file": path.display().to_string(),
            "bytes": text.len(),
            "sha256": sha256_hex(text.as_bytes())
        }));
        eprintln!("exported state to {}", path.display());
    }

    let command = cli.command;
    if command.is_none() {
        if let Some(v) = global_import {
            print_json(&v);
            return Ok(());
        }
        if let Some(v) = global_export {
            print_json(&v);
            return Ok(());
        }
        // Default headless behavior: status summary.
        let db = load_db(&conn)?;
        print_json(&status_value(&conn, &db)?);
        return Ok(());
    }

    match command.unwrap() {
        Command::Serve { addr } => {
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(serve(addr, conn, data_dir))?;
            Ok(())
        }
        Command::Status => {
            let db = load_db(&conn)?;
            print_json(&status_value(&conn, &db)?);
            Ok(())
        }
        Command::Run(args) => {
            let input = run_args_to_input(&args)?;
            let db = load_db(&conn)?;
            let outcome = run_simulation(&input, &db)
                .map_err(|e| anyhow!("bad_query: {}", e.message))?;
            let id = insert_simulation(&conn, &input, &outcome)?;
            eprintln!("simulation id={id} seed={}", outcome.normalized.seed);
            print_json(&serde_json::to_value(&outcome.output)?);
            Ok(())
        }
        Command::Analysis(args) => {
            let input = run_args_to_input(&args)?;
            let db = load_db(&conn)?;
            let norm =
                normalize_run(&input, &db).map_err(|e| anyhow!("bad_query: {}", e.message))?;
            let analysis = build_analysis(&norm);
            let mut value = serde_json::to_value(&analysis)?;
            let inputs = PermalinkInputs::from_run_input(&input);
            let v0 = encode_permalink(&inputs).map_err(|e| anyhow!("bad_query: {e}"))?;
            value["share"] = json!({"v0": v0, "url_path": format!("/?v0={v0}"), "inputs": inputs});
            value["seed"] = json!(norm.seed);
            print_json(&value);
            Ok(())
        }
        Command::Inspect(args) => {
            let code = deck_code_from(&args.code, &args.file)?;
            let db = load_db(&conn)?;
            let report =
                inspect_deck(&code, &db).map_err(|e| anyhow!("bad_query: {}", e.message))?;
            print_json(&serde_json::to_value(&report)?);
            Ok(())
        }
        Command::Permalink(args) => {
            let input = run_args_to_input(&args)?;
            let inputs = PermalinkInputs::from_run_input(&input);
            let v0 = encode_permalink(&inputs).map_err(|e| anyhow!("bad_query: {e}"))?;
            print_json(&json!({
                "object": "permalink",
                "v0": v0,
                "url_path": format!("/?v0={v0}"),
                "inputs": inputs
            }));
            Ok(())
        }
        Command::DecodePermalink { v0 } => {
            let inputs = decode_permalink(&v0).map_err(|e| anyhow!("bad_query: {e}"))?;
            print_json(&json!({
                "object": "permalink_decode",
                "inputs": inputs,
                "run_input": inputs.to_run_input()
            }));
            Ok(())
        }
        Command::Cards { query } => {
            let db = load_db(&conn)?;
            let mut value = card_list_value(&db);
            if let Some(q) = query {
                let needle = q.to_lowercase();
                if let Some(arr) = value.get_mut("cards").and_then(|v| v.as_array_mut()) {
                    arr.retain(|c| {
                        c.get("name")
                            .and_then(|n| n.as_str())
                            .map(|n| n.to_lowercase().contains(&needle))
                            .unwrap_or(false)
                    });
                    value["count"] = json!(arr.len());
                }
            }
            print_json(&value);
            Ok(())
        }
        Command::ImportCards {
            file,
            version,
            source,
        } => {
            let raw = read_text(&file)?;
            let version = version.unwrap_or_else(|| {
                file.file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("user-snapshot")
                    .to_string()
            });
            let source = source.unwrap_or_else(|| format!("file:{}", file.display()));
            let summary = insert_cards_replace(&conn, &data_dir, &raw, &version, &source)
                .map_err(|e| anyhow!("bad_query: {e}"))?;
            print_json(&summary);
            Ok(())
        }
        Command::ExportCards { out } => match out {
            Some(path) => {
                let raw = active_snapshot_raw(&conn)?;
                write_text(&path, &raw)?;
                print_json(&json!({
                    "exported": true,
                    "file": path.display().to_string(),
                    "bytes": raw.len(),
                    "sha256": sha256_hex(raw.as_bytes())
                }));
                Ok(())
            }
            None => {
                let raw = active_snapshot_raw(&conn)?;
                print!("{raw}");
                Ok(())
            }
        },
        Command::Snapshots => {
            print_json(&snapshots_value(&conn)?);
            Ok(())
        }
        Command::Snapshot { id } => {
            let snapshot = snapshot_by_id(&conn, id)?
                .ok_or_else(|| anyhow!("snapshot_not_found: no snapshot {id}"))?;
            print_json(&json!({
                "id": snapshot.id,
                "version": snapshot.version,
                "source": snapshot.source,
                "sha256": snapshot.sha256,
                "card_count": snapshot.card_count,
                "raw_bytes": snapshot.raw_json.len(),
                "imported_at": snapshot.imported_at,
                "active": is_active_snapshot(&conn, snapshot.id)?
            }));
            Ok(())
        }
        Command::Simulations => {
            print_json(&simulations_value(&conn)?);
            Ok(())
        }
        Command::Simulation { id } => {
            let row = simulation_by_id(&conn, id)?
                .ok_or_else(|| anyhow!("simulation_not_found: no simulation {id}"))?;
            print_json(&row);
            Ok(())
        }
        Command::Provenance => {
            print_json(&provenance_value(&data_dir)?);
            Ok(())
        }
        Command::Export { file } => {
            let doc = export_state(&conn)?;
            let text = serde_json::to_string_pretty(&doc)?;
            write_text(&file, &text)?;
            print_json(&json!({
                "exported": true,
                "file": file.display().to_string(),
                "bytes": text.len(),
                "sha256": sha256_hex(text.as_bytes())
            }));
            Ok(())
        }
        Command::Import { file, source } => {
            let raw = read_text(&file)?;
            let src = source.unwrap_or_else(|| format!("cli:import:{}", file.display()));
            print_json(&import_any(&conn, &data_dir, &raw, &src)?);
            Ok(())
        }
        Command::SampleDeck => {
            print!("{FIXTURE_DECK}");
            Ok(())
        }
    }
}

// ---------------------------------------------------------------------------
// Storage
// ---------------------------------------------------------------------------

fn load_db(conn: &Connection) -> Result<CardDb> {
    let mut stmt = conn.prepare("SELECT card_json FROM cards ORDER BY name_lower")?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
    let mut cards: Vec<Card> = Vec::new();
    for row in rows {
        let text = row?;
        let card: Card = serde_json::from_str(&text)?;
        cards.push(card);
    }
    Ok(CardDb::from_cards(cards))
}

fn seed_if_empty(conn: &Connection, data_dir: &Path) -> Result<()> {
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0))?;
    if count == 0 {
        let cards = parse_scryfall_cards(FIXTURE_CARDS)
            .map_err(|e| anyhow!("bad_fixture: {e}"))?;
        let sha = sha256_hex(FIXTURE_CARDS.as_bytes());
        insert_cards_replace_rows(conn, &cards, FIXTURE_CARDS, "embedded-fixture-1", "embedded:fixtures/cards.json")?;
        record_provenance(data_dir, "embedded:fixtures/cards.json", &sha, FIXTURE_CARDS.len())?;
    }
    Ok(())
}

fn insert_cards_replace_rows(
    conn: &Connection,
    cards: &[Card],
    raw: &str,
    version: &str,
    source: &str,
) -> Result<i64> {
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM cards", [])?;
    for card in cards {
        let card_json = serde_json::to_string(card)?;
        tx.execute(
            "INSERT OR REPLACE INTO cards (name, name_lower, mana_cost_string, kind, turn, card_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                card.name,
                card.name.to_lowercase(),
                card.mana_cost_string,
                card.kind.label(),
                card.turn as i64,
                card_json
            ],
        )?;
    }
    let sha = sha256_hex(raw.as_bytes());
    tx.execute(
        "INSERT INTO card_snapshots (version, source, sha256, card_count, raw_json)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![version, source, sha, cards.len() as i64, raw],
    )?;
    let id = tx.last_insert_rowid();
    tx.commit()?;
    Ok(id)
}

fn insert_cards_replace(
    conn: &Connection,
    data_dir: &Path,
    raw: &str,
    version: &str,
    source: &str,
) -> Result<Value, String> {
    let cards = parse_scryfall_cards(raw)?;
    let sha = sha256_hex(raw.as_bytes());
    let id = insert_cards_replace_rows(conn, &cards, raw, version, source).map_err(|e| e.to_string())?;
    record_provenance(data_dir, source, &sha, raw.len()).map_err(|e| e.to_string())?;
    Ok(json!({
        "object": "card_snapshot",
        "snapshot_id": id,
        "version": version,
        "source": source,
        "cards": cards.len(),
        "bytes": raw.len(),
        "sha256": sha,
        "active": true
    }))
}

#[derive(Clone, Debug)]
struct SnapshotRow {
    id: i64,
    version: String,
    source: String,
    sha256: String,
    card_count: i64,
    raw_json: String,
    imported_at: String,
}

fn snapshot_by_id(conn: &Connection, id: i64) -> Result<Option<SnapshotRow>> {
    Ok(conn
        .query_row(
            "SELECT id, version, source, sha256, card_count, raw_json, imported_at
             FROM card_snapshots WHERE id = ?1",
            [id],
            |row| {
                Ok(SnapshotRow {
                    id: row.get(0)?,
                    version: row.get(1)?,
                    source: row.get(2)?,
                    sha256: row.get(3)?,
                    card_count: row.get(4)?,
                    raw_json: row.get(5)?,
                    imported_at: row.get(6)?,
                })
            },
        )
        .optional()?)
}

fn active_snapshot(conn: &Connection) -> Result<Option<SnapshotRow>> {
    Ok(conn
        .query_row(
            "SELECT id, version, source, sha256, card_count, raw_json, imported_at
             FROM card_snapshots ORDER BY id DESC LIMIT 1",
            [],
            |row| {
                Ok(SnapshotRow {
                    id: row.get(0)?,
                    version: row.get(1)?,
                    source: row.get(2)?,
                    sha256: row.get(3)?,
                    card_count: row.get(4)?,
                    raw_json: row.get(5)?,
                    imported_at: row.get(6)?,
                })
            },
        )
        .optional()?)
}

fn is_active_snapshot(conn: &Connection, id: i64) -> Result<bool> {
    Ok(active_snapshot(conn)?.map(|s| s.id == id).unwrap_or(false))
}

fn active_snapshot_raw(conn: &Connection) -> Result<String> {
    active_snapshot(conn)?
        .map(|s| s.raw_json)
        .ok_or_else(|| anyhow!("not_found: no active card snapshot"))
}

fn snapshots_value(conn: &Connection) -> Result<Value> {
    let active_id = active_snapshot(conn)?.map(|s| s.id);
    let mut stmt = conn.prepare(
        "SELECT id, version, source, sha256, card_count, imported_at
         FROM card_snapshots ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(json!({
            "id": row.get::<_, i64>(0)?,
            "version": row.get::<_, String>(1)?,
            "source": row.get::<_, String>(2)?,
            "sha256": row.get::<_, String>(3)?,
            "card_count": row.get::<_, i64>(4)?,
            "imported_at": row.get::<_, String>(5)?,
        }))
    })?;
    let mut snapshots = Vec::new();
    for row in rows {
        let mut v = row?;
        v["active"] = json!(active_id == v["id"].as_i64());
        snapshots.push(v);
    }
    Ok(json!({"count": snapshots.len(), "active_id": active_id, "snapshots": snapshots}))
}

fn insert_simulation(
    conn: &Connection,
    input: &RunInput,
    outcome: &port_p26_landlord::RunOutcome,
) -> Result<i64> {
    let request_json = serde_json::to_string(input)?;
    let result_json = serde_json::to_string(&outcome.output)?;
    let lands_json = serde_json::to_string(&outcome.normalized.mulligan_on_lands)?;
    conn.execute(
        "INSERT INTO simulations (code, code_sha256, runs, seed, on_the_play, mulligan_down_to,
                                  mulligan_on_lands_json, request_json, result_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            outcome.normalized.code,
            sha256_hex(outcome.normalized.code.as_bytes()),
            outcome.normalized.runs as i64,
            outcome.normalized.seed.to_string(),
            if outcome.normalized.on_the_play { 1 } else { 0 },
            outcome.normalized.mulligan_down_to as i64,
            lands_json,
            request_json,
            result_json
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

fn simulations_value(conn: &Connection) -> Result<Value> {
    let mut stmt = conn.prepare(
        "SELECT id, code_sha256, runs, seed, on_the_play, mulligan_down_to, created_at
         FROM simulations ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(json!({
            "id": row.get::<_, i64>(0)?,
            "code_sha256": row.get::<_, String>(1)?,
            "runs": row.get::<_, i64>(2)?,
            "seed": row.get::<_, String>(3)?,
            "on_the_play": row.get::<_, i64>(4)? == 1,
            "mulligan_down_to": row.get::<_, i64>(5)?,
            "created_at": row.get::<_, String>(6)?,
        }))
    })?;
    let mut simulations = Vec::new();
    for row in rows {
        simulations.push(row?);
    }
    Ok(json!({"count": simulations.len(), "simulations": simulations}))
}

fn simulation_by_id(conn: &Connection, id: i64) -> Result<Option<Value>> {
    let row = conn
        .query_row(
            "SELECT id, code, code_sha256, runs, seed, on_the_play, mulligan_down_to,
                    mulligan_on_lands_json, request_json, result_json, created_at
             FROM simulations WHERE id = ?1",
            [id],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, i64>(5)?,
                    row.get::<_, i64>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, String>(9)?,
                    row.get::<_, String>(10)?,
                ))
            },
        )
        .optional()?;
    Ok(row.map(|r| {
        json!({
            "id": r.0,
            "code": r.1,
            "code_sha256": r.2,
            "runs": r.3,
            "seed": r.4,
            "on_the_play": r.5 == 1,
            "mulligan_down_to": r.6,
            "mulligan_on_lands": serde_json::from_str::<Value>(&r.7).unwrap_or(Value::Null),
            "request": serde_json::from_str::<Value>(&r.8).unwrap_or(Value::Null),
            "result": serde_json::from_str::<Value>(&r.9).unwrap_or(Value::Null),
            "created_at": r.10,
        })
    }))
}

fn provenance_entries(data_dir: &Path) -> Result<Vec<Value>> {
    let path = data_dir.join("provenance.jsonl");
    let mut entries = Vec::new();
    if path.exists() {
        let raw = fs::read_to_string(&path)?;
        for line in raw.lines().filter(|l| !l.trim().is_empty()) {
            if let Ok(v) = serde_json::from_str::<Value>(line) {
                entries.push(v);
            }
        }
    }
    Ok(entries)
}

fn provenance_value(data_dir: &Path) -> Result<Value> {
    let entries = provenance_entries(data_dir)?;
    Ok(json!({"count": entries.len(), "entries": entries}))
}

fn export_state(conn: &Connection) -> Result<Value> {
    let active = active_snapshot(conn)?
        .ok_or_else(|| anyhow!("not_found: no active card snapshot"))?;
    let snapshots = snapshots_value(conn)?;
    let simulations = simulations_value(conn)?;
    Ok(json!({
        "schema": "port-p26-landlord.state.v1",
        "port": PORT_ID,
        "active_snapshot": {
            "id": active.id,
            "version": active.version,
            "source": active.source,
            "sha256": active.sha256,
            "card_count": active.card_count,
            "raw_json": active.raw_json
        },
        "snapshots": snapshots["snapshots"],
        "simulations": simulations["simulations"]
    }))
}

fn import_any(conn: &Connection, data_dir: &Path, raw: &str, source: &str) -> Result<Value> {
    let trimmed = raw.trim();
    let maybe_state: Option<Value> = if trimmed.starts_with('{') {
        serde_json::from_str::<Value>(trimmed).ok()
    } else {
        None
    };
    if let Some(doc) = maybe_state {
        if doc.get("schema").and_then(|v| v.as_str()) == Some("port-p26-landlord.state.v1") {
            return import_state(conn, data_dir, &doc, source);
        }
    }
    insert_cards_replace(conn, data_dir, raw, "imported-snapshot", source)
        .map_err(|e| anyhow!("bad_query: {e}"))
}

fn import_state(conn: &Connection, data_dir: &Path, doc: &Value, source: &str) -> Result<Value> {
    let snap = doc
        .get("active_snapshot")
        .ok_or_else(|| anyhow!("bad_query: state snapshot missing active_snapshot"))?;
    let raw = match snap.get("raw_json") {
        Some(Value::String(s)) => s.clone(),
        Some(other) => serde_json::to_string(other)?,
        None => bail!("bad_query: state snapshot missing active_snapshot.raw_json"),
    };
    let version = snap
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("state-import");
    let summary = insert_cards_replace(conn, data_dir, &raw, version, source)
        .map_err(|e| anyhow!("bad_query: {e}"))?;
    Ok(json!({
        "object": "state_import",
        "imported": true,
        "kind": "state-snapshot",
        "cards": summary["cards"],
        "snapshot_id": summary["snapshot_id"],
        "version": version,
        "sha256": summary["sha256"],
        "source": source
    }))
}

fn status_value(conn: &Connection, db: &CardDb) -> Result<Value> {
    let count = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(0);
    let active = active_snapshot(conn)?.map(|s| {
        json!({
            "id": s.id,
            "version": s.version,
            "source": s.source,
            "sha256": s.sha256,
            "card_count": s.card_count,
            "imported_at": s.imported_at
        })
    });
    let hashes: Vec<Value> = fixture_hashes()
        .iter()
        .map(|(name, sha, bytes)| json!({"name": name, "sha256": sha, "bytes": bytes}))
        .collect();
    Ok(json!({
        "port": PORT_ID,
        "version": port_core::VERSION,
        "runtime": "rust-single-binary",
        "cards": db.len(),
        "card_snapshots": count("SELECT COUNT(*) FROM card_snapshots"),
        "simulations": count("SELECT COUNT(*) FROM simulations"),
        "active_snapshot": active,
        "routes": ROUTE_COUNT,
        "strategies": ["london", "never", "always"],
        "modifiers": ["X", "T", "M"],
        "attribution": ATTRIBUTION,
        "assumptions": ASSUMPTIONS,
        "fixture_hashes": hashes,
        "ui_assets": OwnAssets::iter().count(),
        "shared_ui_assets": port_ui::asset_count()
    }))
}

// ---------------------------------------------------------------------------
// HTTP
// ---------------------------------------------------------------------------

fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(http_healthz))
        .route("/api/status", get(http_status))
        .route("/api/cards", get(http_cards))
        .route("/api/run", post(http_run))
        .route("/api/analysis", post(http_analysis))
        .route("/api/inspect", post(http_inspect))
        .route("/api/permalink", get(http_permalink_get).post(http_permalink_post))
        .route("/api/decode", post(http_decode))
        .route("/api/import-cards", post(http_import_cards))
        .route("/api/export-cards", get(http_export_cards))
        .route("/api/snapshots", get(http_snapshots))
        .route("/api/snapshots/{id}", get(http_snapshot))
        .route("/api/simulations", get(http_simulations))
        .route("/api/simulations/{id}", get(http_simulation))
        .route("/api/provenance", get(http_provenance))
        .route("/api/export", get(http_export))
        .route("/api/import", post(http_import))
        .route("/api/sample-deck", get(http_sample_deck))
        .route("/static/{*path}", get(http_static))
        .route("/assets/{*path}", get(http_shared_asset))
        .route("/about", get(http_ui_root))
        .route("/", get(http_ui_root))
        .fallback(http_fallback)
        .with_state(state)
}

async fn serve(addr: String, conn: Connection, data_dir: PathBuf) -> Result<()> {
    let state = AppState {
        db: Arc::new(Mutex::new(conn)),
        data_dir: Arc::new(data_dir),
    };
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .with_context(|| format!("bind {addr}"))?;
    eprintln!("port-p26-landlord listening on http://{addr}");
    axum::serve(listener, build_router(state)).await?;
    Ok(())
}

fn error_json(code: u16, error: &str, detail: &str) -> Value {
    json!({"error": error, "code": code, "detail": detail})
}

fn json_status(status: StatusCode, body: Value) -> Response {
    (status, Json(body)).into_response()
}

fn error_response(err: anyhow::Error) -> Response {
    let msg = format!("{err:#}");
    let code = msg.split(':').next().unwrap_or("error").trim().to_string();
    let status = match code.as_str() {
        "bad_request" | "bad_query" | "bad_permalink" | "bad_base64" | "bad_cards_json"
        | "bad_deckcode" | "bad_card_name" | "empty_deckcode" => StatusCode::BAD_REQUEST,
        c if c.ends_with("_not_found") || c == "not_found" => StatusCode::NOT_FOUND,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    json_status(status, error_json(status.as_u16(), &code, &msg))
}

fn api_response(result: Result<Value>) -> Response {
    match result {
        Ok(v) => (StatusCode::OK, Json(v)).into_response(),
        Err(e) => error_response(e),
    }
}

fn parse_body(body: &str) -> Result<Value> {
    serde_json::from_str::<Value>(body).map_err(|e| anyhow!("bad_request: invalid JSON body: {e}"))
}

fn parse_run_input(body: &str) -> Result<RunInput> {
    serde_json::from_str::<RunInput>(body)
        .map_err(|e| anyhow!("bad_request: invalid RunInput JSON: {e}"))
}

async fn http_healthz(State(state): State<AppState>) -> Json<Value> {
    let guard = state.db.lock().ok();
    let (cards, snapshots, simulations) = match guard {
        Some(conn) => (
            conn.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get::<_, i64>(0)).unwrap_or(0),
            conn.query_row("SELECT COUNT(*) FROM card_snapshots", [], |r| r.get::<_, i64>(0)).unwrap_or(0),
            conn.query_row("SELECT COUNT(*) FROM simulations", [], |r| r.get::<_, i64>(0)).unwrap_or(0),
        ),
        None => (0, 0, 0),
    };
    let hashes: Vec<Value> = fixture_hashes()
        .iter()
        .map(|(name, sha, bytes)| json!({"name": name, "sha256": sha, "bytes": bytes}))
        .collect();
    Json(health_payload(
        PORT_ID,
        json!({
            "cards": cards,
            "card_snapshots": snapshots,
            "simulations": simulations,
            "routes": ROUTE_COUNT,
            "ui_assets": OwnAssets::iter().count(),
            "shared_ui_assets": port_ui::asset_count(),
            "fixture_hashes": hashes
        }),
    ))
}

async fn http_status(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let db = load_db(&conn)?;
        status_value(&conn, &db)
    })())
}

async fn http_cards(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let db = load_db(&conn)?;
        Ok(card_list_value(&db))
    })())
}

async fn http_run(State(state): State<AppState>, body: String) -> Response {
    let result: Result<Value> = (|| {
        let input = parse_run_input(&body)?;
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let db = load_db(&conn)?;
        let outcome =
            run_simulation(&input, &db).map_err(|e| anyhow!("bad_query: {}", e.message))?;
        let _id = insert_simulation(&conn, &input, &outcome)?;
        serde_json::to_value(&outcome.output).map_err(|e| anyhow!("internal_error: {e}"))
    })();
    api_response(result)
}

async fn http_analysis(State(state): State<AppState>, body: String) -> Response {
    let result: Result<Value> = (|| {
        let input = parse_run_input(&body)?;
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let db = load_db(&conn)?;
        let norm = normalize_run(&input, &db).map_err(|e| anyhow!("bad_query: {}", e.message))?;
        let analysis = build_analysis(&norm);
        let mut value = serde_json::to_value(&analysis)?;
        let inputs = PermalinkInputs::from_run_input(&input);
        let v0 = encode_permalink(&inputs).map_err(|e| anyhow!("bad_query: {e}"))?;
        value["share"] = json!({"v0": v0, "url_path": format!("/?v0={v0}"), "inputs": inputs});
        value["seed"] = json!(norm.seed);
        Ok(value)
    })();
    api_response(result)
}

async fn http_inspect(State(state): State<AppState>, body: String) -> Response {
    let result: Result<Value> = (|| {
        let input = parse_run_input(&body)?;
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let db = load_db(&conn)?;
        let report =
            inspect_deck(&input.code, &db).map_err(|e| anyhow!("bad_query: {}", e.message))?;
        Ok(serde_json::to_value(&report)?)
    })();
    api_response(result)
}

async fn http_permalink_post(State(_state): State<AppState>, body: String) -> Response {
    let result: Result<Value> = (|| {
        let input = parse_run_input(&body)?;
        let inputs = PermalinkInputs::from_run_input(&input);
        let v0 = encode_permalink(&inputs).map_err(|e| anyhow!("bad_query: {e}"))?;
        Ok(json!({
            "v0": v0,
            "url_path": format!("/?v0={v0}"),
            "inputs": inputs
        }))
    })();
    api_response(result)
}

async fn http_permalink_get(
    State(_state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let result: Result<Value> = (|| {
        let code = query
            .get("code")
            .ok_or_else(|| anyhow!("bad_query: code query parameter is required"))?;
        let input = RunInput {
            code: code.clone(),
            ..RunInput::default()
        };
        let inputs = PermalinkInputs::from_run_input(&input);
        let v0 = encode_permalink(&inputs).map_err(|e| anyhow!("bad_query: {e}"))?;
        Ok(json!({
            "v0": v0,
            "url_path": format!("/?v0={v0}"),
            "inputs": inputs
        }))
    })();
    api_response(result)
}

async fn http_decode(State(_state): State<AppState>, body: String) -> Response {
    let result: Result<Value> = (|| {
        let doc = parse_body(&body)?;
        let v0 = doc
            .get("v0")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("bad_query: v0 is required"))?;
        let inputs = decode_permalink(v0).map_err(|e| anyhow!("bad_query: {e}"))?;
        Ok(json!({
            "object": "permalink_decode",
            "inputs": inputs,
            "run_input": inputs.to_run_input()
        }))
    })();
    api_response(result)
}

async fn http_import_cards(State(state): State<AppState>, body: String) -> Response {
    let result: Result<Value> = (|| {
        let (raw, version, source) = {
            let trimmed = body.trim();
            let parsed: Option<Value> = if trimmed.starts_with('{') {
                serde_json::from_str::<Value>(trimmed).ok()
            } else {
                None
            };
            if let Some(doc) = parsed {
                if let Some(Value::String(raw)) = doc.get("raw").cloned() {
                    let version = doc
                        .get("version")
                        .and_then(|v| v.as_str())
                        .unwrap_or("http-snapshot")
                        .to_string();
                    let source = doc
                        .get("source")
                        .and_then(|v| v.as_str())
                        .unwrap_or("http:import-cards")
                        .to_string();
                    (raw, version, source)
                } else if doc.get("schema").is_some() {
                    (trimmed.to_string(), "http-snapshot".to_string(), "http:import-cards".to_string())
                } else {
                    (body.clone(), "http-snapshot".to_string(), "http:import-cards".to_string())
                }
            } else {
                (body.clone(), "http-snapshot".to_string(), "http:import-cards".to_string())
            }
        };
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        insert_cards_replace(&conn, &state.data_dir, &raw, &version, &source)
            .map_err(|e| anyhow!("bad_query: {e}"))
    })();
    api_response(result)
}

async fn http_export_cards(State(state): State<AppState>) -> Response {
    let res: Result<String> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        active_snapshot_raw(&conn)
    })();
    match res {
        Ok(raw) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
            raw,
        )
            .into_response(),
        Err(e) => error_response(e),
    }
}

async fn http_snapshots(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        snapshots_value(&conn)
    })())
}

async fn http_snapshot(State(state): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let snapshot = snapshot_by_id(&conn, id)?
            .ok_or_else(|| anyhow!("snapshot_not_found: no snapshot {id}"))?;
        Ok(json!({
            "id": snapshot.id,
            "version": snapshot.version,
            "source": snapshot.source,
            "sha256": snapshot.sha256,
            "card_count": snapshot.card_count,
            "raw_bytes": snapshot.raw_json.len(),
            "imported_at": snapshot.imported_at,
            "active": is_active_snapshot(&conn, snapshot.id)?
        }))
    })())
}

async fn http_simulations(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        simulations_value(&conn)
    })())
}

async fn http_simulation(State(state): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        simulation_by_id(&conn, id)?
            .ok_or_else(|| anyhow!("simulation_not_found: no simulation {id}"))
    })())
}

async fn http_provenance(State(state): State<AppState>) -> Response {
    api_response(provenance_value(&state.data_dir))
}

async fn http_export(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        export_state(&conn)
    })())
}

async fn http_import(State(state): State<AppState>, body: String) -> Response {
    let result: Result<Value> = (|| {
        let doc = parse_body(&body)?;
        if doc.get("schema").and_then(|v| v.as_str()) != Some("port-p26-landlord.state.v1") {
            bail!("bad_request: expected port-p26-landlord.state.v1 document");
        }
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        import_state(&conn, &state.data_dir, &doc, "http:import")
    })();
    api_response(result)
}

async fn http_sample_deck(State(_state): State<AppState>) -> Json<Value> {
    Json(json!({
        "file": "deck-sample.txt",
        "code": FIXTURE_DECK,
        "advanced_file": "deck-advanced.txt",
        "advanced_code": port_p26_landlord::FIXTURE_ADVANCED_DECK
    }))
}

fn mime_for(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "application/javascript; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

async fn http_static(AxPath(path): AxPath<String>) -> Response {
    let clean = path.trim_start_matches('/');
    match OwnAssets::get(clean) {
        Some(asset) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, mime_for(clean))],
            asset.data.into_owned(),
        )
            .into_response(),
        None => json_status(
            StatusCode::NOT_FOUND,
            error_json(404, "not_found", &format!("static asset not found: {clean}")),
        ),
    }
}

async fn http_shared_asset(AxPath(path): AxPath<String>) -> Response {
    match port_ui::get(&path) {
        Some((mime, bytes)) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, mime.as_str())],
            bytes,
        )
            .into_response(),
        None => json_status(
            StatusCode::NOT_FOUND,
            error_json(404, "not_found", &format!("shared asset not found: {path}")),
        ),
    }
}

async fn http_ui_root() -> Response {
    match OwnAssets::get("index.html") {
        Some(asset) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            asset.data.into_owned(),
        )
            .into_response(),
        None => json_status(
            StatusCode::INTERNAL_SERVER_ERROR,
            error_json(500, "internal_error", "embedded UI index missing"),
        ),
    }
}

async fn http_fallback() -> Response {
    json_status(
        StatusCode::NOT_FOUND,
        error_json(404, "not_found", "no such route"),
    )
}

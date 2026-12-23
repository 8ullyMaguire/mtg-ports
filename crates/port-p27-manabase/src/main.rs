//! P27 — clean-room Manabase parity port binary.

use anyhow::{anyhow, bail, Context, Result};
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Args as ClapArgs, Parser as ClapParser, Subcommand};
use port_core::{health_payload, open_db, record_provenance, resolve_data_dir, sha256_hex};
use port_p27_manabase::{
    benchmarks_json, benchmarks_text, build_benchmarks, card_report, compare_decks,
    fixture_hashes, normalize_run_input, parse_cards_json, parse_decklist, render_report_html,
    render_report_reddit, render_report_text, run_simulation, sort_card_reports, sources_report,
    Card, CardDb, ReportView, RunInput, RunOutput, FIXTURE_DECK, FIXTURE_FETCH_DECK, MIGRATION_SQL,
    PORT_ID, ATTRIBUTION, ASSUMPTIONS,
};
use rusqlite::{params, Connection, OptionalExtension};
use rust_embed::RustEmbed;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const ROUTE_COUNT: usize = 26;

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
    name = "port-p27-manabase",
    version,
    about = "Local clean-room Chris-Cunningham/Manabase mana-base simulator port (CLI + HTTP + UI)"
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
struct DeckArgs {
    #[arg(long)]
    code: Option<String>,
    #[arg(long)]
    file: Option<PathBuf>,
}

#[derive(ClapArgs, Clone, Debug)]
struct SimArgs {
    #[arg(long)]
    code: Option<String>,
    #[arg(long)]
    file: Option<PathBuf>,
    #[arg(long, alias = "runs", default_value_t = 1000)]
    trials: usize,
    #[arg(long, alias = "max-turns", alias = "turns", default_value_t = 5)]
    maxturns: usize,
    #[arg(long)]
    on_the_draw: bool,
    #[arg(long)]
    on_the_play: bool,
    #[arg(long)]
    no_mulligan: bool,
    #[arg(long)]
    seed: Option<u64>,
    #[arg(long)]
    name: Option<String>,
    #[arg(long)]
    verbose: bool,
}

#[derive(Subcommand)]
enum Command {
    Serve {
        #[arg(long, default_value = "127.0.0.1:18127")]
        addr: String,
    },
    Status,
    Parse(DeckArgs),
    Sources(DeckArgs),
    Run(SimArgs),
    Lines(SimArgs),
    Report {
        #[arg(long)]
        name: String,
        #[arg(long, default_value = "text")]
        format: String,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    Compare {
        /// Comma-separated deck names to compare.
        #[arg(long)]
        names: String,
        #[arg(long, default_value = "reddit")]
        format: String,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    Benchmarks {
        #[arg(long, default_value_t = 60)]
        deck_size: usize,
        #[arg(long, default_value_t = 24)]
        lands: usize,
        #[arg(long, default_value = "json")]
        format: String,
        #[arg(long)]
        on_the_draw: bool,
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
    Decks,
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
    SampleFetchDeck,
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

fn code_from(args: &DeckArgs) -> Result<String> {
    if let Some(path) = &args.file {
        return read_text(path);
    }
    if let Some(code) = &args.code {
        if code == "-" {
            return read_text(Path::new("-"));
        }
        return Ok(code.clone());
    }
    bail!("bad_query: provide --code <decklist> or --file <path>")
}

fn split_compare_names(raw: &str) -> Result<Vec<String>> {
    let names: Vec<String> = raw
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if names.len() < 2 {
        bail!("bad_query: provide at least two comma-separated deck names");
    }
    let mut seen: Vec<String> = Vec::new();
    for n in &names {
        if seen.contains(n) {
            bail!("bad_query: duplicate deck name {n}");
        }
        seen.push(n.clone());
    }
    Ok(names)
}

fn deck_source_name(args: &DeckArgs) -> Option<String> {
    args.file
        .as_ref()
        .and_then(|p| p.file_stem())
        .and_then(|s| s.to_str())
        .map(|s| s.to_string())
}

fn sim_input(args: &SimArgs, force_lines: bool, default_name: Option<String>) -> Result<RunInput> {
    if args.on_the_play && args.on_the_draw {
        bail!("bad_query: choose either --on-the-play or --on-the-draw");
    }
    let code = code_from(&DeckArgs {
        code: args.code.clone(),
        file: args.file.clone(),
    })?;
    if args.trials == 0 || args.trials > 200_000 {
        bail!("bad_query: trials must be between 1 and 200000");
    }
    if args.maxturns == 0 || args.maxturns > 20 {
        bail!("bad_query: maxturns must be between 1 and 20");
    }
    let name = args.name.clone().or(default_name);
    Ok(RunInput {
        code,
        trials: args.trials,
        maxturns: args.maxturns,
        on_the_draw: args.on_the_draw,
        mulligans: !args.no_mulligan,
        seed: args.seed,
        deck_name: if force_lines {
            name
        } else {
            name.or_else(|| Some("deck".to_string()))
        },
        record_lines: force_lines || args.verbose,
    })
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
        Command::Parse(args) => {
            let code = code_from(&args)?;
            let db = load_db(&conn)?;
            let value = parse_deck_value(&code, &db).map_err(|e| anyhow!("bad_query: {e}"))?;
            print_json(&value);
            Ok(())
        }
        Command::Sources(args) => {
            let code = code_from(&args)?;
            let db = load_db(&conn)?;
            let report = sources_report(&code, &db).map_err(|e| anyhow!("bad_query: {e}"))?;
            print_json(&serde_json::to_value(&report)?);
            Ok(())
        }
        Command::Run(args) => {
            let default_name = deck_source_name(&DeckArgs {
                code: args.code.clone(),
                file: args.file.clone(),
            });
            let input = sim_input(&args, false, default_name)?;
            let db = load_db(&conn)?;
            let output = run_simulation(&input, &db).map_err(|e| anyhow!("bad_query: {e}"))?;
            let sim_id = store_run(&conn, &db, &input, &output)?;
            eprintln!(
                "simulation id stored for deck_id={} name={} seed={}",
                sim_id,
                output.deck_name.as_deref().unwrap_or("deck"),
                output.seed
            );
            print_json(&serde_json::to_value(&output)?);
            Ok(())
        }
        Command::Lines(args) => {
            let input = sim_input(&args, true, None)?;
            let db = load_db(&conn)?;
            let output = run_simulation(&input, &db).map_err(|e| anyhow!("bad_query: {e}"))?;
            print_json(&serde_json::to_value(&output)?);
            Ok(())
        }
        Command::Report { name, format, out } => {
            let db = load_db(&conn)?;
            let view = load_report_view(&conn, &db, &name)?;
            let text = match format.as_str() {
                "text" => render_report_text(&view),
                "html" => render_report_html(&view),
                "reddit" => render_report_reddit(&view),
                "json" => serde_json::to_string_pretty(&view)?,
                other => bail!("bad_query: unknown report format {other}"),
            };
            write_text(out.as_deref().unwrap_or(Path::new("-")), &text)?;
            Ok(())
        }
        Command::Compare {
            names,
            format,
            out,
        } => {
            let db = load_db(&conn)?;
            let list = split_compare_names(&names)?;
            let mut reports = Vec::new();
            for name in &list {
                reports.push(load_report_view(&conn, &db, name)?);
            }
            let cmp = compare_decks(&reports);
            let text = match format.as_str() {
                "reddit" => cmp.reddit.clone(),
                "json" => serde_json::to_string_pretty(&cmp)?,
                other => bail!("bad_query: unknown compare format {other}"),
            };
            write_text(out.as_deref().unwrap_or(Path::new("-")), &text)?;
            Ok(())
        }
        Command::Benchmarks {
            deck_size,
            lands,
            format,
            on_the_draw: _,
        } => {
            match format.as_str() {
                "json" => print!(
                    "{}",
                    benchmarks_json(deck_size, lands).map_err(|e| anyhow!("bad_query: {e}"))?
                ),
                "text" => print!(
                    "{}",
                    benchmarks_text(deck_size, lands).map_err(|e| anyhow!("bad_query: {e}"))?
                ),
                other => bail!("bad_query: unknown benchmark format {other}"),
            }
            Ok(())
        }
        Command::Cards { query } => {
            let db = load_db(&conn)?;
            print_json(&card_list_value(&db, query.as_deref()));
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
        Command::Decks => {
            print_json(&decks_value(&conn)?);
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
        Command::SampleFetchDeck => {
            print!("{FIXTURE_FETCH_DECK}");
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
        let cards = parse_cards_json(port_p27_manabase::FIXTURE_CARDS)
            .map_err(|e| anyhow!("bad_fixture: {e}"))?;
        let sha = sha256_hex(port_p27_manabase::FIXTURE_CARDS.as_bytes());
        insert_cards_replace_rows(
            conn,
            &cards,
            port_p27_manabase::FIXTURE_CARDS,
            "embedded-fixture-1",
            "embedded:fixtures/cards.json",
        )?;
        record_provenance(
            data_dir,
            "embedded:fixtures/cards.json",
            &sha,
            port_p27_manabase::FIXTURE_CARDS.len(),
        )?;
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
            "INSERT OR REPLACE INTO cards (name, name_lower, mana_cost_string, cmc, card_json)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                card.name,
                card.name.to_lowercase(),
                card.mana_cost,
                card.cmc,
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
    let cards = parse_cards_json(raw)?;
    let sha = sha256_hex(raw.as_bytes());
    let id =
        insert_cards_replace_rows(conn, &cards, raw, version, source).map_err(|e| e.to_string())?;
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

fn deck_id_by_name(conn: &Connection, name: &str) -> Result<Option<i64>> {
    Ok(conn
        .query_row("SELECT id FROM decks WHERE name = ?1", [name], |r| {
            r.get::<_, i64>(0)
        })
        .optional()?)
}

fn deck_totals_snapshot(conn: &Connection, deck_id: i64) -> Result<Value> {
    let meta: Option<(i64, i64, i64)> = conn
        .query_row(
            "SELECT maxturns, trials, on_the_draw FROM deck_meta WHERE deck_id = ?1",
            [deck_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let mut hand_totals = serde_json::Map::new();
    {
        let mut stmt = conn
            .prepare("SELECT handsize, kept FROM hand_totals WHERE deck_id = ?1 ORDER BY handsize")?;
        let rows =
            stmt.query_map([deck_id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
        for row in rows {
            let (hs, kept) = row?;
            hand_totals.insert(hs.to_string(), json!(kept));
        }
    }
    let mut result_totals = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT turn, card, casts, draws FROM result_totals
             WHERE deck_id = ?1 ORDER BY turn, card",
        )?;
        let rows = stmt.query_map([deck_id], |r| {
            Ok(json!({
                "turn": r.get::<_, i64>(0)?,
                "card": r.get::<_, String>(1)?,
                "casts": r.get::<_, i64>(2)?,
                "draws": r.get::<_, i64>(3)?,
            }))
        })?;
        for row in rows {
            result_totals.push(row?);
        }
    }
    Ok(json!({
        "meta": meta.map(|(m, t, d)| json!({"maxturns": m, "trials": t, "on_the_draw": d == 1})),
        "hand_totals": hand_totals,
        "result_totals": result_totals
    }))
}

fn ensure_deck_for_run(
    conn: &Connection,
    name: &str,
    code: &str,
    deck_sha: &str,
) -> Result<i64> {
    if let Some(id) = deck_id_by_name(conn, name)? {
        let existing_sha: String = conn.query_row(
            "SELECT deck_sha256 FROM decks WHERE id = ?1",
            [id],
            |r| r.get(0),
        )?;
        if existing_sha != deck_sha {
            let snapshot = serde_json::to_string(&deck_totals_snapshot(conn, id)?)?;
            let old_text: String = conn.query_row(
                "SELECT deck_text FROM decks WHERE id = ?1",
                [id],
                |r| r.get(0),
            )?;
            conn.execute(
                "INSERT INTO deck_archives (deck_name, deck_text, deck_sha256, snapshot_json)
                 VALUES (?1, ?2, ?3, ?4)",
                params![name, old_text, existing_sha, snapshot],
            )?;
            let tx = conn.unchecked_transaction()?;
            tx.execute("DELETE FROM result_totals WHERE deck_id = ?1", [id])?;
            tx.execute("DELETE FROM hand_totals WHERE deck_id = ?1", [id])?;
            tx.execute("DELETE FROM deck_meta WHERE deck_id = ?1", [id])?;
            tx.execute(
                "UPDATE decks SET deck_text = ?1, deck_sha256 = ?2, updated_at = datetime('now') WHERE id = ?3",
                params![code, deck_sha, id],
            )?;
            tx.commit()?;
        }
        Ok(id)
    } else {
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO decks (name, deck_text, deck_sha256) VALUES (?1, ?2, ?3)",
            params![name, code, deck_sha],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO deck_meta (deck_id, maxturns, trials, on_the_draw) VALUES (?1, 0, 0, 0)",
            [id],
        )?;
        for hs in 4..=7 {
            tx.execute(
                "INSERT OR IGNORE INTO hand_totals (deck_id, handsize, kept) VALUES (?1, ?2, 0)",
                params![id, hs],
            )?;
        }
        tx.commit()?;
        Ok(id)
    }
}

fn store_run(
    conn: &Connection,
    _db: &CardDb,
    input: &RunInput,
    output: &RunOutput,
) -> Result<i64> {
    let name = output
        .deck_name
        .clone()
        .unwrap_or_else(|| "deck".to_string());
    let deck_sha = output.deck_sha256.clone();
    let deck_id = ensure_deck_for_run(conn, &name, &input.code, &deck_sha)?;
    let tx = conn.unchecked_transaction()?;
    for (turn_idx, row) in output.casts.iter().enumerate() {
        let turn = (turn_idx + 1) as i64;
        for (card, casts) in row {
            let draws = *output.draws.get(card).unwrap_or(&0) as i64;
            tx.execute(
                "INSERT INTO result_totals (deck_id, turn, card, casts, draws)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(deck_id, turn, card) DO UPDATE SET
                   casts = casts + excluded.casts,
                   draws = draws + excluded.draws",
                params![deck_id, turn, card, *casts as i64, draws],
            )?;
        }
    }
    for (hs, kept) in &output.hand_sizes {
        tx.execute(
            "INSERT INTO hand_totals (deck_id, handsize, kept) VALUES (?1, ?2, ?3)
             ON CONFLICT(deck_id, handsize) DO UPDATE SET kept = kept + excluded.kept",
            params![deck_id, *hs as i64, *kept as i64],
        )?;
    }
    let old_meta: Option<(i64, i64)> = tx
        .query_row(
            "SELECT maxturns, trials FROM deck_meta WHERE deck_id = ?1",
            [deck_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let (old_maxturns, old_trials) = old_meta.unwrap_or((0, 0));
    let new_maxturns = old_maxturns.max(output.maxturns as i64);
    let new_trials = old_trials + output.trials as i64;
    tx.execute(
        "INSERT INTO deck_meta (deck_id, maxturns, trials, on_the_draw, updated_at)
         VALUES (?1, ?2, ?3, ?4, datetime('now'))
         ON CONFLICT(deck_id) DO UPDATE SET
           maxturns = excluded.maxturns,
           trials = excluded.trials,
           on_the_draw = excluded.on_the_draw,
           updated_at = datetime('now')",
        params![
            deck_id,
            new_maxturns,
            new_trials,
            if output.on_the_draw { 1 } else { 0 }
        ],
    )?;
    let request_json = serde_json::to_string(input)?;
    let result_json = serde_json::to_string(output)?;
    tx.execute(
        "INSERT INTO simulations (deck_id, deck_name, deck_sha256, trials, maxturns, on_the_draw, seed, request_json, result_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            deck_id,
            name,
            deck_sha,
            output.trials as i64,
            output.maxturns as i64,
            if output.on_the_draw { 1 } else { 0 },
            output.seed.to_string(),
            request_json,
            result_json
        ],
    )?;
    let sim_id = tx.last_insert_rowid();
    tx.commit()?;
    Ok(sim_id)
}

fn load_report_view(conn: &Connection, db: &CardDb, name: &str) -> Result<ReportView> {
    let deck: Option<(i64, String, String)> = conn
        .query_row(
            "SELECT id, deck_text, deck_sha256 FROM decks WHERE name = ?1",
            [name],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((deck_id, deck_text, deck_sha)) = deck else {
        bail!("deck_not_found: no deck named {name}");
    };
    let meta: Option<(i64, i64, i64)> = conn
        .query_row(
            "SELECT maxturns, trials, on_the_draw FROM deck_meta WHERE deck_id = ?1",
            [deck_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let (maxturns, trials, on_the_draw) = meta.unwrap_or((5, 0, 0));
    let maxturns = maxturns.max(1) as usize;
    let mut hand_sizes: BTreeMap<u32, usize> = (4u32..=7).map(|k| (k, 0)).collect();
    {
        let mut stmt = conn.prepare("SELECT handsize, kept FROM hand_totals WHERE deck_id = ?1")?;
        let rows = stmt.query_map([deck_id], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
        })?;
        for row in rows {
            let (hs, kept) = row?;
            if (4..=7).contains(&hs) {
                hand_sizes.insert(hs as u32, kept.max(0) as usize);
            }
        }
    }
    let mut totals: HashMap<(usize, String), (usize, usize)> = HashMap::new();
    {
        let mut stmt =
            conn.prepare("SELECT turn, card, casts, draws FROM result_totals WHERE deck_id = ?1")?;
        let rows = stmt.query_map([deck_id], |r| {
            Ok((
                r.get::<_, i64>(0)? as usize,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)? as usize,
                r.get::<_, i64>(3)? as usize,
            ))
        })?;
        for row in rows {
            let (turn, card, casts, draws) = row?;
            totals.insert((turn, card), (casts, draws));
        }
    }
    let parsed = parse_decklist(&deck_text, db).map_err(|e| anyhow!("bad_query: {e}"))?;
    let mut names: Vec<String> = parsed
        .cards
        .iter()
        .filter(|c| !db.is_land(&c.name))
        .map(|c| c.name.clone())
        .collect();
    names.sort();
    let mut cards = Vec::new();
    for card in names {
        let mut casts_by_turn = Vec::new();
        let mut draws_by_turn = Vec::new();
        for turn in 1..=maxturns {
            let (casts, draws) = totals
                .get(&(turn, card.clone()))
                .copied()
                .unwrap_or((0, 0));
            casts_by_turn.push(casts);
            draws_by_turn.push(draws);
        }
        cards.push(card_report(
            &card,
            db.get(&card).map(|c| c.cmc).unwrap_or(0.0),
            casts_by_turn,
            draws_by_turn,
        ));
    }
    sort_card_reports(&mut cards);
    Ok(ReportView {
        deck_name: name.to_string(),
        deck_sha256: deck_sha,
        maxturns,
        trials: trials.max(0) as usize,
        on_the_draw: on_the_draw == 1,
        mulligans: true,
        hand_sizes,
        cards,
        lines: Vec::new(),
    })
}

fn decks_value(conn: &Connection) -> Result<Value> {
    let mut stmt = conn.prepare(
        "SELECT d.id, d.name, d.deck_sha256, d.created_at, d.updated_at,
                COALESCE(m.maxturns, 5), COALESCE(m.trials, 0), COALESCE(m.on_the_draw, 0)
         FROM decks d LEFT JOIN deck_meta m ON m.deck_id = d.id ORDER BY d.id ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(json!({
            "id": r.get::<_, i64>(0)?,
            "name": r.get::<_, String>(1)?,
            "deck_sha256": r.get::<_, String>(2)?,
            "created_at": r.get::<_, String>(3)?,
            "updated_at": r.get::<_, String>(4)?,
            "maxturns": r.get::<_, i64>(5)?,
            "trials": r.get::<_, i64>(6)?,
            "on_the_draw": r.get::<_, i64>(7)? == 1,
        }))
    })?;
    let mut decks = Vec::new();
    for row in rows {
        decks.push(row?);
    }
    Ok(json!({"count": decks.len(), "decks": decks}))
}

fn simulations_value(conn: &Connection) -> Result<Value> {
    let mut stmt = conn.prepare(
        "SELECT id, deck_id, deck_name, deck_sha256, trials, maxturns, on_the_draw, seed, created_at
         FROM simulations ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(json!({
            "id": r.get::<_, i64>(0)?,
            "deck_id": r.get::<_, Option<i64>>(1)?,
            "deck_name": r.get::<_, String>(2)?,
            "deck_sha256": r.get::<_, String>(3)?,
            "trials": r.get::<_, i64>(4)?,
            "maxturns": r.get::<_, i64>(5)?,
            "on_the_draw": r.get::<_, i64>(6)? == 1,
            "seed": r.get::<_, String>(7)?,
            "created_at": r.get::<_, String>(8)?,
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
            "SELECT id, deck_id, deck_name, deck_sha256, trials, maxturns, on_the_draw, seed,
                    request_json, result_json, created_at
             FROM simulations WHERE id = ?1",
            [id],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, Option<i64>>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, i64>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, String>(8)?,
                    r.get::<_, String>(9)?,
                    r.get::<_, String>(10)?,
                ))
            },
        )
        .optional()?;
    Ok(row.map(|r| {
        json!({
            "id": r.0,
            "deck_id": r.1,
            "deck_name": r.2,
            "deck_sha256": r.3,
            "trials": r.4,
            "maxturns": r.5,
            "on_the_draw": r.6 == 1,
            "seed": r.7,
            "request": serde_json::from_str::<Value>(&r.8).unwrap_or(Value::Null),
            "result": serde_json::from_str::<Value>(&r.9).unwrap_or(Value::Null),
            "created_at": r.10,
        })
    }))
}

fn export_state(conn: &Connection) -> Result<Value> {
    let active = active_snapshot(conn)?
        .ok_or_else(|| anyhow!("not_found: no active card snapshot"))?;
    let snapshots = snapshots_value(conn)?;
    let mut decks = Vec::new();
    let mut deck_stmt =
        conn.prepare("SELECT id, name, deck_text, deck_sha256 FROM decks ORDER BY id ASC")?;
    let deck_rows = deck_stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
        ))
    })?;
    for row in deck_rows {
        let (id, name, deck_text, deck_sha256) = row?;
        let totals = deck_totals_snapshot(conn, id)?;
        let meta = totals.get("meta").cloned().unwrap_or(Value::Null);
        let hand_totals = totals.get("hand_totals").cloned().unwrap_or(json!({}));
        let result_totals = totals.get("result_totals").cloned().unwrap_or(json!([]));
        let mut archives = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT deck_text, deck_sha256, snapshot_json, archived_at
                 FROM deck_archives WHERE deck_name = ?1 ORDER BY id ASC",
            )?;
            let rows = stmt.query_map([&name], |r| {
                Ok(json!({
                    "deck_text": r.get::<_, String>(0)?,
                    "deck_sha256": r.get::<_, String>(1)?,
                    "snapshot": serde_json::from_str::<Value>(&r.get::<_, String>(2)?).unwrap_or(Value::Null),
                    "archived_at": r.get::<_, String>(3)?,
                }))
            })?;
            for a in rows {
                archives.push(a?);
            }
        }
        decks.push(json!({
            "name": name,
            "deck_text": deck_text,
            "deck_sha256": deck_sha256,
            "meta": meta,
            "hand_totals": hand_totals,
            "result_totals": result_totals,
            "archives": archives
        }));
    }
    let sims = simulations_value(conn)?;
    let mut full_sims = Vec::new();
    for s in sims["simulations"].as_array().cloned().unwrap_or_default() {
        if let Some(id) = s["id"].as_i64() {
            if let Some(detail) = simulation_by_id(conn, id)? {
                full_sims.push(json!({
                    "deck_name": detail["deck_name"],
                    "deck_sha256": detail["deck_sha256"],
                    "trials": detail["trials"],
                    "maxturns": detail["maxturns"],
                    "on_the_draw": detail["on_the_draw"],
                    "seed": detail["seed"],
                    "request": detail["request"],
                    "result": detail["result"],
                    "created_at": detail["created_at"]
                }));
            }
        }
    }
    Ok(json!({
        "schema": "port-p27-manabase.state.v1",
        "port": PORT_ID,
        "active_snapshot": {
            "id": active.id,
            "version": active.version,
            "source": active.source,
            "sha256": active.sha256,
            "card_count": active.card_count,
            "raw_json": active.raw_json,
            "imported_at": active.imported_at
        },
        "snapshots": snapshots["snapshots"],
        "decks": decks,
        "simulations": full_sims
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
        if doc.get("schema").and_then(|v| v.as_str()) == Some("port-p27-manabase.state.v1") {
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

    let mut deck_count = 0usize;
    if let Some(decks) = doc.get("decks").and_then(|v| v.as_array()) {
        let tx = conn.unchecked_transaction()?;
        tx.execute("DELETE FROM simulations", [])?;
        tx.execute("DELETE FROM result_totals", [])?;
        tx.execute("DELETE FROM hand_totals", [])?;
        tx.execute("DELETE FROM deck_meta", [])?;
        tx.execute("DELETE FROM deck_archives", [])?;
        tx.execute("DELETE FROM decks", [])?;
        for deck in decks {
            let name = deck.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let text = deck.get("deck_text").and_then(|v| v.as_str()).unwrap_or("");
            let sha = deck.get("deck_sha256").and_then(|v| v.as_str()).unwrap_or("");
            if name.is_empty() || text.is_empty() {
                continue;
            }
            tx.execute(
                "INSERT INTO decks (name, deck_text, deck_sha256) VALUES (?1, ?2, ?3)",
                params![name, text, sha],
            )?;
            let deck_id = tx.last_insert_rowid();
            let meta = deck.get("meta").cloned().unwrap_or(json!({}));
            let maxturns = meta.get("maxturns").and_then(|v| v.as_i64()).unwrap_or(5);
            let trials = meta.get("trials").and_then(|v| v.as_i64()).unwrap_or(0);
            let on_draw = meta
                .get("on_the_draw")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            tx.execute(
                "INSERT INTO deck_meta (deck_id, maxturns, trials, on_the_draw) VALUES (?1, ?2, ?3, ?4)",
                params![deck_id, maxturns, trials, if on_draw { 1 } else { 0 }],
            )?;
            for hs in 4..=7 {
                let kept = deck
                    .get("hand_totals")
                    .and_then(|h| h.get(hs.to_string()))
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0);
                tx.execute(
                    "INSERT INTO hand_totals (deck_id, handsize, kept) VALUES (?1, ?2, ?3)",
                    params![deck_id, hs, kept],
                )?;
            }
            if let Some(rows) = deck.get("result_totals").and_then(|v| v.as_array()) {
                for row in rows {
                    let turn = row.get("turn").and_then(|v| v.as_i64()).unwrap_or(0);
                    let card = row.get("card").and_then(|v| v.as_str()).unwrap_or("");
                    let casts = row.get("casts").and_then(|v| v.as_i64()).unwrap_or(0);
                    let draws = row.get("draws").and_then(|v| v.as_i64()).unwrap_or(0);
                    if turn > 0 && !card.is_empty() {
                        tx.execute(
                            "INSERT OR REPLACE INTO result_totals (deck_id, turn, card, casts, draws)
                             VALUES (?1, ?2, ?3, ?4, ?5)",
                            params![deck_id, turn, card, casts, draws],
                        )?;
                    }
                }
            }
            if let Some(archives) = deck.get("archives").and_then(|v| v.as_array()) {
                for archive in archives {
                    let a_text = archive
                        .get("deck_text")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let a_sha = archive
                        .get("deck_sha256")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let snapshot = archive
                        .get("snapshot")
                        .map(|v| serde_json::to_string(v).unwrap_or_else(|_| "{}".into()))
                        .unwrap_or_else(|| "{}".into());
                    tx.execute(
                        "INSERT INTO deck_archives (deck_name, deck_text, deck_sha256, snapshot_json)
                         VALUES (?1, ?2, ?3, ?4)",
                        params![name, a_text, a_sha, snapshot],
                    )?;
                }
            }
            deck_count += 1;
        }
        if let Some(sims) = doc.get("simulations").and_then(|v| v.as_array()) {
            for sim in sims {
                let name = sim.get("deck_name").and_then(|v| v.as_str()).unwrap_or("");
                let sha = sim.get("deck_sha256").and_then(|v| v.as_str()).unwrap_or("");
                let trials = sim.get("trials").and_then(|v| v.as_i64()).unwrap_or(0);
                let maxturns = sim.get("maxturns").and_then(|v| v.as_i64()).unwrap_or(5);
                let on_draw = sim
                    .get("on_the_draw")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let seed = sim.get("seed").and_then(|v| v.as_str()).unwrap_or("0");
                let request =
                    serde_json::to_string(&sim.get("request").cloned().unwrap_or(Value::Null))?;
                let result =
                    serde_json::to_string(&sim.get("result").cloned().unwrap_or(Value::Null))?;
                let deck_id: Option<i64> = tx
                    .query_row("SELECT id FROM decks WHERE name = ?1", [name], |r| r.get(0))
                    .optional()?;
                tx.execute(
                    "INSERT INTO simulations (deck_id, deck_name, deck_sha256, trials, maxturns, on_the_draw, seed, request_json, result_json)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        deck_id,
                        name,
                        sha,
                        trials,
                        maxturns,
                        if on_draw { 1 } else { 0 },
                        seed,
                        request,
                        result
                    ],
                )?;
            }
        }
        tx.commit()?;
    }
    Ok(json!({
        "object": "state_import",
        "imported": true,
        "kind": "state-snapshot",
        "cards": summary["cards"],
        "snapshot_id": summary["snapshot_id"],
        "version": version,
        "sha256": summary["sha256"],
        "decks": deck_count,
        "source": source
    }))
}

fn parse_deck_value(code: &str, db: &CardDb) -> Result<Value, String> {
    let parsed = parse_decklist(code, db)?;
    let land_count: usize = parsed
        .cards
        .iter()
        .filter(|c| db.is_land(&c.name))
        .map(|c| c.count)
        .sum();
    let cards: Vec<Value> = parsed
        .cards
        .iter()
        .map(|c| {
            let card = db.get(&c.name);
            json!({
                "count": c.count,
                "name": c.name,
                "is_land": db.is_land(&c.name),
                "cmc": card.map(|x| x.cmc).unwrap_or(0.0),
                "mana_cost": card.map(|x| x.mana_cost.clone()).unwrap_or_default(),
                "types": card.map(|x| x.types.clone()).unwrap_or_default()
            })
        })
        .collect();
    Ok(json!({
        "object": "deck_parse",
        "deck_size": parsed.size,
        "unique_cards": parsed.cards.len(),
        "land_count": land_count,
        "nonland_count": parsed.size - land_count,
        "cards": cards
    }))
}

fn card_list_value(db: &CardDb, query: Option<&str>) -> Value {
    let q = query.map(|s| s.to_lowercase());
    let cards: Vec<Value> = db
        .names_sorted()
        .into_iter()
        .filter(|name| match &q {
            Some(q) => name.to_lowercase().contains(q),
            None => true,
        })
        .filter_map(|name| db.get(&name).cloned())
        .map(|c| serde_json::to_value(&c).unwrap_or(Value::Null))
        .collect();
    json!({"object": "card_list", "count": cards.len(), "cards": cards})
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
        "decks": count("SELECT COUNT(*) FROM decks"),
        "simulations": count("SELECT COUNT(*) FROM simulations"),
        "active_snapshot": active,
        "routes": ROUTE_COUNT,
        "attribution": ATTRIBUTION,
        "assumptions": ASSUMPTIONS,
        "supported": {
            "decklist_parser": true,
            "mulligan": true,
            "shuffle_draw_simulation": true,
            "colored_source_counting": true,
            "castability_by_turn": true,
            "lines_of_play": true,
            "fetchlands": true,
            "scrylands": true,
            "etb_tapped": true,
            "checklands": true,
            "shocklands": true,
            "urborg": true,
            "chained_to_the_rocks": true,
            "evolving_wilds": true,
            "mana_dorks": true,
            "mana_rocks": true,
            "satyr_wayfinder": true,
            "courser_of_kruphix": true,
            "trial_aggregation": true,
            "printed_report": true,
            "html_table_report": true,
            "benchmarks": true,
            "no_python_runtime": true
        },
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
        .route("/api/parse", post(http_parse))
        .route("/api/sources", post(http_sources))
        .route("/api/run", post(http_run))
        .route("/api/lines", post(http_lines))
        .route("/api/report", get(http_report))
        .route("/api/compare", get(http_compare))
        .route("/api/benchmarks", get(http_benchmarks))
        .route("/api/decks", get(http_decks))
        .route("/api/simulations", get(http_simulations))
        .route("/api/simulations/{id}", get(http_simulation))
        .route("/api/import-cards", post(http_import_cards))
        .route("/api/export-cards", get(http_export_cards))
        .route("/api/snapshots", get(http_snapshots))
        .route("/api/snapshots/{id}", get(http_snapshot))
        .route("/api/provenance", get(http_provenance))
        .route("/api/export", get(http_export))
        .route("/api/import", post(http_import))
        .route("/api/sample-deck", get(http_sample_deck))
        .route("/api/sample-fetch-deck", get(http_sample_fetch_deck))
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
    eprintln!("port-p27-manabase listening on http://{addr}");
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
        "bad_request" | "bad_query" | "bad_cards_json" => StatusCode::BAD_REQUEST,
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

fn code_from_body(body: &str) -> Result<(Value, String)> {
    let doc = parse_body(body)?;
    let code = doc
        .get("code")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    if let Some(code) = code {
        return Ok((doc, code));
    }
    let file = doc
        .get("file")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    if let Some(path) = file {
        let text = read_text(Path::new(&path))?;
        return Ok((doc, text));
    }
    bail!("bad_query: code is required");
}

async fn http_healthz(State(state): State<AppState>) -> Json<Value> {
    let guard = state.db.lock().ok();
    let (cards, snapshots, decks, simulations) = match guard {
        Some(conn) => (
            conn.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get::<_, i64>(0))
                .unwrap_or(0),
            conn.query_row("SELECT COUNT(*) FROM card_snapshots", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap_or(0),
            conn.query_row("SELECT COUNT(*) FROM decks", [], |r| r.get::<_, i64>(0))
                .unwrap_or(0),
            conn.query_row("SELECT COUNT(*) FROM simulations", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap_or(0),
        ),
        None => (0, 0, 0, 0),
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
            "decks": decks,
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
        Ok(card_list_value(&db, None))
    })())
}

async fn http_parse(State(state): State<AppState>, body: String) -> Response {
    let result: Result<Value> = (|| {
        let (_doc, code) = code_from_body(&body)?;
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let db = load_db(&conn)?;
        parse_deck_value(&code, &db).map_err(|e| anyhow!("bad_query: {e}"))
    })();
    api_response(result)
}

async fn http_sources(State(state): State<AppState>, body: String) -> Response {
    let result: Result<Value> = (|| {
        let (_doc, code) = code_from_body(&body)?;
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let db = load_db(&conn)?;
        let report = sources_report(&code, &db).map_err(|e| anyhow!("bad_query: {e}"))?;
        serde_json::to_value(&report).map_err(|e| anyhow!("internal_error: {e}"))
    })();
    api_response(result)
}

async fn http_run(State(state): State<AppState>, body: String) -> Response {
    let result: Result<Value> = (|| {
        let doc = parse_body(&body)?;
        let mut input = normalize_run_input(&doc).map_err(|e| anyhow!("bad_query: {e}"))?;
        if input.deck_name.is_none() {
            input.deck_name = Some("http-deck".to_string());
        }
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let db = load_db(&conn)?;
        let output = run_simulation(&input, &db).map_err(|e| anyhow!("bad_query: {e}"))?;
        store_run(&conn, &db, &input, &output)?;
        serde_json::to_value(&output).map_err(|e| anyhow!("internal_error: {e}"))
    })();
    api_response(result)
}

async fn http_lines(State(state): State<AppState>, body: String) -> Response {
    let result: Result<Value> = (|| {
        let doc = parse_body(&body)?;
        let mut input = normalize_run_input(&doc).map_err(|e| anyhow!("bad_query: {e}"))?;
        input.record_lines = true;
        if doc.get("trials").is_none() && doc.get("runs").is_none() {
            input.trials = 1;
        }
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let db = load_db(&conn)?;
        let output = run_simulation(&input, &db).map_err(|e| anyhow!("bad_query: {e}"))?;
        serde_json::to_value(&output).map_err(|e| anyhow!("internal_error: {e}"))
    })();
    api_response(result)
}

async fn http_report(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let result: Result<Value> = (|| {
        let name = query
            .get("name")
            .ok_or_else(|| anyhow!("bad_query: name query parameter is required"))?;
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let db = load_db(&conn)?;
        let view = load_report_view(&conn, &db, name)?;
        let text = render_report_text(&view);
        let html = render_report_html(&view);
        let reddit = render_report_reddit(&view);
        let mut value = serde_json::to_value(&view)?;
        value["object"] = json!("report");
        value["text"] = json!(text);
        value["html"] = json!(html);
        value["reddit"] = json!(reddit);
        Ok(value)
    })();
    api_response(result)
}

async fn http_compare(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let result: Result<Value> = (|| {
        let raw = query
            .get("names")
            .or_else(|| query.get("decks"))
            .ok_or_else(|| anyhow!("bad_query: names query parameter is required"))?;
        let list = split_compare_names(raw)?;
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let db = load_db(&conn)?;
        let mut reports = Vec::new();
        for name in &list {
            reports.push(load_report_view(&conn, &db, name)?);
        }
        serde_json::to_value(compare_decks(&reports)).map_err(|e| anyhow!("internal_error: {e}"))
    })();
    api_response(result)
}

async fn http_benchmarks(
    State(_state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let result: Result<Value> = (|| {
        let parse_usize = |key: &str, default: usize| -> Result<usize> {
            match query.get(key) {
                Some(raw) => raw
                    .parse::<usize>()
                    .map_err(|_| anyhow!("bad_query: invalid {key}")),
                None => Ok(default),
            }
        };
        let deck_size = parse_usize("deck_size", 60)?;
        let lands = parse_usize("lands", 24)?;
        let out = build_benchmarks(deck_size, lands).map_err(|e| anyhow!("bad_query: {e}"))?;
        serde_json::to_value(&out).map_err(|e| anyhow!("internal_error: {e}"))
    })();
    api_response(result)
}

async fn http_decks(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        decks_value(&conn)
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
                } else {
                    (
                        body.clone(),
                        "http-snapshot".to_string(),
                        "http:import-cards".to_string(),
                    )
                }
            } else {
                (
                    body.clone(),
                    "http-snapshot".to_string(),
                    "http:import-cards".to_string(),
                )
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
        if doc.get("schema").and_then(|v| v.as_str()) != Some("port-p27-manabase.state.v1") {
            bail!("bad_request: expected port-p27-manabase.state.v1 document");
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
        "fetch_file": "deck-fetch.txt",
        "fetch_code": FIXTURE_FETCH_DECK
    }))
}

async fn http_sample_fetch_deck(State(_state): State<AppState>) -> Json<Value> {
    Json(json!({
        "file": "deck-fetch.txt",
        "code": FIXTURE_FETCH_DECK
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

async fn http_static(State(_state): State<AppState>, AxPath(path): AxPath<String>) -> Response {
    match OwnAssets::get(&path) {
        Some(asset) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, mime_for(&path))],
            asset.data.to_vec(),
        )
            .into_response(),
        None => error_response(anyhow!("not_found: no static asset {path}")),
    }
}

async fn http_shared_asset(
    State(_state): State<AppState>,
    AxPath(path): AxPath<String>,
) -> Response {
    match port_ui::get(&path) {
        Some((mime, bytes)) => (StatusCode::OK, [(header::CONTENT_TYPE, mime)], bytes).into_response(),
        None => error_response(anyhow!("not_found: no shared asset {path}")),
    }
}

async fn http_ui_root(State(_state): State<AppState>) -> Response {
    match OwnAssets::get("index.html") {
        Some(asset) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            asset.data.to_vec(),
        )
            .into_response(),
        None => error_response(anyhow!("not_found: index.html missing")),
    }
}

async fn http_fallback() -> Response {
    error_response(anyhow!("not_found: unknown route"))
}

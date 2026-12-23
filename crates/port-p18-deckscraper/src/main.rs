//! P18 — clean-room deckscraper parity port.
//!
//! Reverse deck/cube search over local permitted corpora: collection CSV shapes
//! in, ownership/missing/budget/commander filters, `_average`/`_cube` outputs,
//! commander grouping, text/CSV reports, local source cache with disabled
//! EDHREC/CubeCobra refusal, SQLite WAL storage, embedded UI, CLI + HTTP.

mod batch;
mod core;

use anyhow::{anyhow, bail, Context, Result};
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path as AxPath, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Json, Router};
use clap::{Args as ClapArgs, Parser as ClapParser, Subcommand};
use core::{
    canonical_name, card_content_hash, check_source_permission, parse_collection_csv,
    parse_corpus, reverse_search, validate_options, CardEntry, CollectionSummary,
    Corpus, CubeRec, DeckRec, PriceEntry, ReverseOptions, ATTRIBUTION, SOURCE_PERMISSIONS,
};
use port_core::{
    health_payload, open_db, record_provenance, resolve_data_dir, sha256_hex,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const PORT_ID: &str = "p18-deckscraper";
const MIGRATION: (&str, &str) = (
    "0001_init",
    include_str!("../migrations/0001_init.sql"),
);
const FIXTURE_CORPUS: &str = include_str!("../fixtures/corpus.json");
const FIXTURE_COLLECTION: &str = include_str!("../fixtures/collection-sample.csv");
const NOTICE_TEXT: &str = include_str!("../NOTICE.md");
const ROUTE_COUNT: usize = 18;

type Db = Arc<Mutex<Connection>>;
type ApiError = (StatusCode, Json<Value>);
type ApiResult = std::result::Result<Value, ApiError>;

#[derive(rust_embed::RustEmbed)]
#[folder = "assets/"]
struct CrateAssets;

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
    name = "port-p18-deckscraper",
    version,
    about = "Local clean-room deckscraper reverse deck/cube search port (no scraping)"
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
struct ReverseArgs {
    #[arg(long)]
    own: Option<PathBuf>,
    #[arg(long)]
    collection_id: Option<i64>,
    #[arg(long = "collection-format", default_value = "auto")]
    collection_format: String,
    #[arg(long, default_value_t = 0.0)]
    min_owned_pct: f64,
    #[arg(long)]
    max_missing: Option<usize>,
    #[arg(long)]
    budget_cents: Option<u64>,
    #[arg(long)]
    price_cap_cents: Option<u64>,
    #[arg(long)]
    commander: Option<String>,
    #[arg(long, default_value = "all")]
    kind: String,
    #[arg(long, default_value = "public_owned")]
    cube_visibility: String,
    #[arg(long)]
    include_average: bool,
    #[arg(long, default_value_t = 0.5)]
    min_inclusion: f64,
    #[arg(long)]
    format: Option<String>,
    #[arg(long)]
    out: Option<PathBuf>,
}

#[derive(Subcommand)]
enum Command {
    Serve {
        #[arg(long, default_value = "127.0.0.1:18118")]
        addr: String,
    },
    ImportCollection {
        file: PathBuf,
        #[arg(long, default_value = "auto")]
        format: String,
        #[arg(long)]
        source: Option<String>,
    },
    ImportCorpus {
        file: PathBuf,
        #[arg(long)]
        source: Option<String>,
    },
    Reverse(ReverseArgs),
    Report(ReverseArgs),
    Average(ReverseArgs),
    Collections,
    Decks,
    Cubes,
    Cache {
        #[arg(long)]
        refresh: Option<String>,
        #[arg(long)]
        clear: bool,
    },
    Sources,
    Stats,
    Provenance,
    Export {
        file: PathBuf,
    },
    /// Original-style folder workflow: read every collection file in --input-dir,
    /// apply application.properties thresholds, and write output/<commander>/*.txt,
    /// output/_average/*.txt and output/_cube/*.txt.
    Batch {
        #[arg(long, default_value = "input")]
        input_dir: PathBuf,
        #[arg(long, default_value = "output")]
        output_dir: PathBuf,
        #[arg(long)]
        config: Option<PathBuf>,
    },
}

fn main() {
    if let Err(err) = run() {
        eprintln!("error: {err:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    let data_dir = resolve_data_dir(PORT_ID, cli.data_dir.as_deref())?;
    let conn = open_db(&data_dir, &[MIGRATION])?;
    seed_if_empty(&conn, &data_dir)?;

    let mut import_summary: Option<Value> = None;
    if let Some(path) = &cli.import {
        let raw = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
        let source = format!("file:{}", path.display());
        let is_json = raw.trim_start().starts_with('{')
            || path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("json"))
                .unwrap_or(false);
        if is_json {
            let imported = import_corpus_text(&conn, &data_dir, &raw, &source)?;
            import_summary = Some(imported.0);
        } else {
            let (id, summary, sha) =
                insert_collection(&conn, &data_dir, &raw, "auto", &source)?;
            import_summary = Some(json!({
                "object": "collection",
                "id": id,
                "format": summary.format,
                "lines": summary.lines,
                "unique_cards": summary.unique_cards,
                "total_copies": summary.total_copies,
                "sha256": sha,
                "source": source
            }));
        }
        eprintln!("imported {}", path.display());
    }
    let mut export_summary: Option<Value> = None;
    if let Some(path) = &cli.export {
        let summary = export_corpus_file(&conn, path)?;
        eprintln!(
            "exported corpus to {}",
            path.display()
        );
        export_summary = Some(summary);
    }

    let command = match cli.command {
        Some(command) => command,
        None => {
            if let Some(summary) = import_summary {
                print_json(&summary);
                return Ok(());
            }
            if let Some(summary) = export_summary {
                print_json(&summary);
                return Ok(());
            }
            Command::Serve {
                addr: "127.0.0.1:18118".into(),
            }
        }
    };

    match command {
        Command::Serve { addr } => {
            let state = AppState {
                db: Arc::new(Mutex::new(conn)),
                data_dir: Arc::new(data_dir),
            };
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(async move {
                let app = router(state);
                let listener = tokio::net::TcpListener::bind(&addr).await?;
                eprintln!("port-p18-deckscraper listening on http://{addr}");
                axum::serve(listener, app).await?;
                Ok::<(), anyhow::Error>(())
            })?;
        }
        Command::ImportCollection {
            file,
            format,
            source,
        } => {
            let raw =
                fs::read_to_string(&file).with_context(|| format!("read {}", file.display()))?;
            let source = source.unwrap_or_else(|| format!("file:{}", file.display()));
            let (id, summary, sha) =
                insert_collection(&conn, &data_dir, &raw, &format, &source)?;
            print_json(&json!({
                "object": "collection",
                "id": id,
                "format": summary.format,
                "lines": summary.lines,
                "unique_cards": summary.unique_cards,
                "total_copies": summary.total_copies,
                "sha256": sha,
                "source": source
            }));
        }
        Command::ImportCorpus { file, source } => {
            let raw =
                fs::read_to_string(&file).with_context(|| format!("read {}", file.display()))?;
            let source = source.unwrap_or_else(|| format!("file:{}", file.display()));
            let (summary, _corpus, _n, _m, _p) =
                import_corpus_text(&conn, &data_dir, &raw, &source)?;
            print_json(&summary);
        }
        Command::Reverse(args) => {
            run_reverse(&conn, &data_dir, &args, "json", false, None)?;
        }
        Command::Report(args) => {
            run_reverse(&conn, &data_dir, &args, "text", false, None)?;
        }
        Command::Average(args) => {
            run_reverse(&conn, &data_dir, &args, "json", true, Some("reverse_average"))?;
        }
        Command::Collections => {
            print_json(&collections_value(&conn)?);
        }
        Command::Decks => {
            print_json(&decks_value(&conn)?);
        }
        Command::Cubes => {
            print_json(&cubes_value(&conn)?);
        }
        Command::Cache { refresh, clear } => {
            if let Some(source) = refresh {
                print_json(&cache_refresh(&conn, &data_dir, &source)?);
            } else if clear {
                print_json(&cache_clear(&conn, &data_dir)?);
            } else {
                print_json(&cache_status(&conn)?);
            }
        }
        Command::Sources => {
            print_json(&sources_value());
        }
        Command::Stats => {
            print_json(&stats_value(&conn)?);
        }
        Command::Provenance => {
            print_json(&provenance_value(&conn, &data_dir)?);
        }
        Command::Export { file } => {
            print_json(&export_corpus_file(&conn, &file)?);
        }
        Command::Batch {
            input_dir,
            output_dir,
            config,
        } => {
            print_json(&run_batch(
                &conn,
                &data_dir,
                &input_dir,
                &output_dir,
                config.as_deref(),
            )?);
        }
    }
    Ok(())
}

fn run_batch(
    conn: &Connection,
    data_dir: &Path,
    input_dir: &Path,
    output_dir: &Path,
    config_path: Option<&Path>,
) -> Result<Value> {
    let (cfg, cfg_source) = match config_path {
        Some(path) => {
            let text = fs::read_to_string(path)
                .with_context(|| format!("read config {}", path.display()))?;
            (
                batch::parse_properties(&text)
                    .with_context(|| format!("parse config {}", path.display()))?,
                path.display().to_string(),
            )
        }
        None => {
            let default_path = PathBuf::from("application.properties");
            if default_path.is_file() {
                let text = fs::read_to_string(&default_path)
                    .with_context(|| format!("read config {}", default_path.display()))?;
                (
                    batch::parse_properties(&text).with_context(|| {
                        format!("parse config {}", default_path.display())
                    })?,
                    default_path.display().to_string(),
                )
            } else {
                (batch::BatchConfig::default(), "built-in defaults".to_string())
            }
        }
    };

    let input_abs = if input_dir.is_absolute() {
        input_dir.to_path_buf()
    } else {
        std::env::current_dir()?.join(input_dir)
    };
    let mut files: Vec<PathBuf> = Vec::new();
    if let Ok(entries) = fs::read_dir(input_dir) {
        for entry in entries {
            let entry = entry?;
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if path.is_file() && !name.starts_with('.') {
                files.push(path);
            }
        }
    }
    files.sort();
    if files.is_empty() {
        bail!("No files present in input directory: {}", input_abs.display());
    }

    let mut merged_counts: BTreeMap<String, i64> = BTreeMap::new();
    let mut total_lines = 0usize;
    let mut total_copies = 0i64;
    let mut formats: Vec<String> = Vec::new();
    let mut inputs = Vec::new();
    for path in &files {
        let raw = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
        let summary = parse_collection_csv(&raw, "auto")
            .with_context(|| format!("parse collection {}", path.display()))?;
        let sha = sha256_hex(raw.as_bytes());
        record_provenance(
            data_dir,
            &format!("batch:{}", path.display()),
            &sha,
            raw.len(),
        )?;
        for (name, qty) in &summary.counts {
            *merged_counts.entry(name.clone()).or_insert(0) += qty;
        }
        total_lines += summary.lines;
        total_copies += summary.total_copies;
        if !formats.contains(&summary.format) {
            formats.push(summary.format.clone());
        }
        inputs.push(json!({
            "file": path.display().to_string(),
            "format": summary.format,
            "lines": summary.lines,
            "unique_cards": summary.unique_cards,
            "total_copies": summary.total_copies,
            "sha256": sha
        }));
    }
    let format = match formats.len() {
        0 => "auto".to_string(),
        1 => formats[0].clone(),
        _ => "multiple".to_string(),
    };
    let collection = CollectionSummary {
        format,
        lines: total_lines,
        unique_cards: merged_counts.len(),
        total_copies,
        counts: merged_counts,
    };
    let opts = ReverseOptions {
        min_owned_pct: 0.0,
        max_missing: None,
        budget_cents: None,
        price_cap_cents: None,
        commander: None,
        kind: "all".to_string(),
        cube_visibility: "public_owned".to_string(),
        include_average: true,
        min_inclusion: 0.5,
    };
    validate_options(&opts)?;
    let corpus = load_corpus(conn)?;
    let result = reverse_search(&corpus, &collection, &opts)?;
    let planned = batch::plan_batch(&result, &cfg);
    let written_paths = batch::write_batch(output_dir, &planned)?;
    let mut written = Vec::new();
    let mut deck_files = 0usize;
    let mut average_files = 0usize;
    let mut cube_files = 0usize;
    for (item, path) in planned.iter().zip(written_paths.iter()) {
        match item.kind.as_str() {
            "deck" => deck_files += 1,
            "average" => average_files += 1,
            "cube" => cube_files += 1,
            _ => {}
        }
        written.push(json!({
            "kind": item.kind,
            "group": item.group,
            "file": item.relative_path,
            "path": path.display().to_string(),
            "owned_pct": item.owned_pct,
            "bytes": item.content.len()
        }));
    }
    Ok(json!({
        "object": "batch",
        "config": batch::config_json(&cfg),
        "config_source": cfg_source,
        "input_dir": input_abs.display().to_string(),
        "output_dir": output_dir.display().to_string(),
        "collection": {
            "format": collection.format,
            "lines": collection.lines,
            "unique_cards": collection.unique_cards,
            "total_copies": collection.total_copies
        },
        "inputs": inputs,
        "written": written,
        "counts": {
            "decks": deck_files,
            "average": average_files,
            "cubes": cube_files
        },
        "notes": [
            "clean-room output bodies; folder/file layout follows the upstream README",
            "no follower metadata in the local corpus, so no _cube/_popular folder is emitted",
            "ownAllLands: basic lands are already excluded from the owned denominator",
            "no scraping or network calls: EDHREC/CubeCobra remain refused"
        ]
    }))
}

fn print_json(value: &Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".into())
    );
}

fn options_from_args(args: &ReverseArgs) -> ReverseOptions {
    ReverseOptions {
        min_owned_pct: args.min_owned_pct,
        max_missing: args.max_missing,
        budget_cents: args.budget_cents,
        price_cap_cents: args.price_cap_cents,
        commander: args
            .commander
            .clone()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        kind: args.kind.trim().to_ascii_lowercase(),
        cube_visibility: args.cube_visibility.trim().to_ascii_lowercase(),
        include_average: args.include_average,
        min_inclusion: args.min_inclusion,
    }
}

fn resolve_collection(
    conn: &Connection,
    data_dir: &Path,
    args: &ReverseArgs,
) -> Result<CollectionSummary> {
    if let Some(path) = &args.own {
        let raw = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
        let summary = parse_collection_csv(&raw, &args.collection_format)?;
        let sha = sha256_hex(raw.as_bytes());
        record_provenance(
            data_dir,
            &format!("own:{}", path.display()),
            &sha,
            raw.len(),
        )?;
        return Ok(summary);
    }
    if let Some(id) = args.collection_id {
        let row: Option<(String, String)> = conn
            .query_row(
                "SELECT format, raw_text FROM collections WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((format, raw)) = row else {
            bail!("not_found: collection {id} not found");
        };
        return parse_collection_csv(&raw, &format);
    }
    bail!("one of --own FILE or --collection-id ID is required");
}

fn run_reverse(
    conn: &Connection,
    data_dir: &Path,
    args: &ReverseArgs,
    default_format: &str,
    force_average: bool,
    object_override: Option<&str>,
) -> Result<()> {
    let collection = resolve_collection(conn, data_dir, args)?;
    let mut opts = options_from_args(args);
    if force_average {
        opts.include_average = true;
    }
    validate_options(&opts)?;
    let corpus = load_corpus(conn)?;
    let result = reverse_search(&corpus, &collection, &opts)?;
    let fmt = args
        .format
        .clone()
        .unwrap_or_else(|| default_format.to_string())
        .trim()
        .to_ascii_lowercase();
    let rendered = match fmt.as_str() {
        "json" => {
            let mut value = result.to_json();
            if let Some(obj) = object_override {
                value["object"] = json!(obj);
            }
            format!("{}\n", serde_json::to_string_pretty(&value)?)
        }
        "text" | "txt" => result.to_text(),
        "csv" => result.to_csv()?,
        other => bail!("unknown --format {other}; expected json|text|csv"),
    };
    if let Some(out) = &args.out {
        fs::write(out, rendered.as_bytes()).with_context(|| format!("write {}", out.display()))?;
        print_json(&json!({
            "object": "report_written",
            "format": fmt,
            "out": out.display().to_string(),
            "bytes": rendered.len()
        }));
    } else {
        print!("{rendered}");
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// SQLite storage
// ---------------------------------------------------------------------------

fn seed_if_empty(conn: &Connection, data_dir: &Path) -> Result<()> {
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM corpus_decks", [], |r| r.get(0))?;
    if count == 0 {
        let corpus = parse_corpus(FIXTURE_CORPUS).with_context(|| "parse embedded corpus fixture")?;
        insert_corpus(conn, &corpus)?;
        record_provenance(
            data_dir,
            "embedded:fixtures/corpus.json",
            &sha256_hex(FIXTURE_CORPUS.as_bytes()),
            FIXTURE_CORPUS.len(),
        )?;
    }
    Ok(())
}

fn insert_corpus(conn: &Connection, corpus: &Corpus) -> Result<(usize, usize, usize)> {
    let tx = conn.unchecked_transaction()?;
    for deck in &corpus.decks {
        let cards_json = serde_json::to_string(&deck.cards)?;
        tx.execute(
            "INSERT OR REPLACE INTO corpus_decks(id, name, commander, source, cards_json, content_hash)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                deck.id,
                deck.name,
                deck.commander,
                deck.source,
                cards_json,
                card_content_hash(&deck.cards)
            ],
        )?;
    }
    for cube in &corpus.cubes {
        let cards_json = serde_json::to_string(&cube.cards)?;
        tx.execute(
            "INSERT OR REPLACE INTO corpus_cubes(id, name, visibility, source, cards_json, content_hash)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                cube.id,
                cube.name,
                cube.visibility,
                cube.source,
                cards_json,
                card_content_hash(&cube.cards)
            ],
        )?;
    }
    let mut price_count = 0usize;
    for (name, entries) in &corpus.prices {
        let card = canonical_name(name);
        for entry in entries {
            tx.execute(
                "INSERT OR REPLACE INTO prices(card, set_code, price_cents) VALUES (?1, ?2, ?3)",
                params![card, entry.set, entry.price_cents as i64],
            )?;
            price_count += 1;
        }
    }
    tx.commit()?;
    Ok((corpus.decks.len(), corpus.cubes.len(), price_count))
}

fn load_corpus(conn: &Connection) -> Result<Corpus> {
    let mut prices: BTreeMap<String, Vec<PriceEntry>> = BTreeMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT card, set_code, price_cents FROM prices ORDER BY card, set_code, price_cents",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?;
        for row in rows {
            let (card, set, price) = row?;
            prices.entry(card).or_default().push(PriceEntry {
                set,
                price_cents: price.max(0) as u64,
            });
        }
    }
    let mut decks = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT id, name, commander, source, cards_json FROM corpus_decks ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })?;
        for row in rows {
            let (id, name, commander, source, cards_json) = row?;
            let cards: Vec<CardEntry> =
                serde_json::from_str(&cards_json).with_context(|| format!("decode deck {id}"))?;
            decks.push(DeckRec {
                id,
                name,
                commander,
                source,
                cards,
            });
        }
    }
    let mut cubes = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT id, name, visibility, source, cards_json FROM corpus_cubes ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })?;
        for row in rows {
            let (id, name, visibility, source, cards_json) = row?;
            let cards: Vec<CardEntry> =
                serde_json::from_str(&cards_json).with_context(|| format!("decode cube {id}"))?;
            cubes.push(CubeRec {
                id,
                name,
                visibility,
                source,
                cards,
            });
        }
    }
    Ok(Corpus {
        schema: core::CORPUS_SCHEMA.to_string(),
        attribution: ATTRIBUTION.to_string(),
        prices,
        decks,
        cubes,
    })
}

fn insert_collection(
    conn: &Connection,
    data_dir: &Path,
    raw: &str,
    requested_format: &str,
    source: &str,
) -> Result<(i64, CollectionSummary, String)> {
    let summary = parse_collection_csv(raw, requested_format)?;
    let sha = sha256_hex(raw.as_bytes());
    let counts_json = serde_json::to_string(&summary.counts)?;
    conn.execute(
        "INSERT INTO collections(format, source, sha256, lines, unique_cards, total_copies, counts_json, raw_text)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            summary.format,
            source,
            sha,
            summary.lines as i64,
            summary.unique_cards as i64,
            summary.total_copies,
            counts_json,
            raw
        ],
    )?;
    let id = conn.last_insert_rowid();
    record_provenance(data_dir, source, &sha, raw.len())?;
    Ok((id, summary, sha))
}

fn import_corpus_text(
    conn: &Connection,
    data_dir: &Path,
    raw: &str,
    source: &str,
) -> Result<(Value, Corpus, usize, usize, usize)> {
    let corpus = parse_corpus(raw)?;
    let (decks, cubes, prices) = insert_corpus(conn, &corpus)?;
    let sha = sha256_hex(raw.as_bytes());
    record_provenance(data_dir, source, &sha, raw.len())?;
    let summary = json!({
        "object": "corpus_import",
        "decks": decks,
        "cubes": cubes,
        "prices": prices,
        "sha256": sha,
        "source": source
    });
    Ok((summary, corpus, decks, cubes, prices))
}

fn corpus_snapshot(conn: &Connection) -> Result<Value> {
    let corpus = load_corpus(conn)?;
    let mut prices = serde_json::Map::new();
    for (name, entries) in &corpus.prices {
        prices.insert(name.clone(), json!(entries));
    }
    let decks: Vec<Value> = corpus
        .decks
        .iter()
        .map(|d| {
            json!({
                "id": d.id,
                "name": d.name,
                "commander": d.commander,
                "source": d.source,
                "cards": d.cards
            })
        })
        .collect();
    let cubes: Vec<Value> = corpus
        .cubes
        .iter()
        .map(|c| {
            json!({
                "id": c.id,
                "name": c.name,
                "visibility": c.visibility,
                "source": c.source,
                "cards": c.cards
            })
        })
        .collect();
    Ok(json!({
        "schema": core::CORPUS_SCHEMA,
        "attribution": ATTRIBUTION,
        "prices": Value::Object(prices),
        "decks": decks,
        "cubes": cubes
    }))
}

fn export_corpus_file(conn: &Connection, path: &Path) -> Result<Value> {
    let snapshot = corpus_snapshot(conn)?;
    let text = serde_json::to_string_pretty(&snapshot)?;
    fs::write(path, text.as_bytes()).with_context(|| format!("write {}", path.display()))?;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    let decks = snapshot["decks"].as_array().map(|a| a.len()).unwrap_or(0);
    let cubes = snapshot["cubes"].as_array().map(|a| a.len()).unwrap_or(0);
    let prices = snapshot["prices"].as_object().map(|o| o.len()).unwrap_or(0);
    Ok(json!({
        "object": "export",
        "file": path.display().to_string(),
        "bytes": text.len(),
        "sha256": sha256_hex(text.as_bytes()),
        "exported": {"decks": decks, "cubes": cubes, "price_cards": prices}
    }))
}

// ---------------------------------------------------------------------------
// Source cache and provenance
// ---------------------------------------------------------------------------

fn cache_status(conn: &Connection) -> Result<Value> {
    let mut entries = Vec::new();
    let mut stmt = conn
        .prepare("SELECT source, sha256, bytes, path, cached_at FROM cache_entries ORDER BY source")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
        ))
    })?;
    for row in rows {
        let (source, sha256, bytes, path, cached_at) = row?;
        entries.push(json!({
            "source": source,
            "sha256": sha256,
            "bytes": bytes,
            "path": path,
            "cached_at": cached_at
        }));
    }
    Ok(json!({
        "object": "cache",
        "entries": entries,
        "sources": sources_list(),
        "disabled_sources": ["edhrec", "cubecobra"]
    }))
}

fn cache_refresh(conn: &Connection, data_dir: &Path, source: &str) -> Result<Value> {
    check_source_permission(source).map_err(|e| anyhow!(e))?;
    let source_l = source.trim().to_ascii_lowercase();
    let payload = match source_l.as_str() {
        "fixture" => FIXTURE_CORPUS.to_string(),
        "user_import" => serde_json::to_string_pretty(&corpus_snapshot(conn)?)?,
        other => bail!("source_refused: unknown source `{other}`"),
    };
    let dir = data_dir.join("cache");
    fs::create_dir_all(&dir).with_context(|| format!("create cache dir {}", dir.display()))?;
    let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
    let path = dir.join(format!("{source_l}.json"));
    fs::write(&path, payload.as_bytes()).with_context(|| format!("write {}", path.display()))?;
    let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    let sha = sha256_hex(payload.as_bytes());
    let bytes = payload.len();
    conn.execute(
        "INSERT OR REPLACE INTO cache_entries(source, sha256, bytes, path, cached_at)
         VALUES (?1, ?2, ?3, ?4, datetime('now'))",
        params![source_l, sha, bytes as i64, path.display().to_string()],
    )?;
    record_provenance(
        data_dir,
        &format!("cache:{source_l}"),
        &sha,
        bytes,
    )?;
    Ok(json!({
        "object": "cache_refresh",
        "source": source_l,
        "sha256": sha,
        "bytes": bytes,
        "path": path.display().to_string()
    }))
}

fn cache_clear(conn: &Connection, data_dir: &Path) -> Result<Value> {
    let cleared: i64 = conn.query_row("SELECT COUNT(*) FROM cache_entries", [], |r| r.get(0))?;
    conn.execute("DELETE FROM cache_entries", [])?;
    let dir = data_dir.join("cache");
    if dir.exists() {
        let mut removed = 0usize;
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            if entry.path().is_file() && fs::remove_file(entry.path()).is_ok() {
                removed += 1;
            }
        }
        return Ok(json!({"object": "cache_clear", "cleared_entries": cleared, "removed_files": removed}));
    }
    Ok(json!({"object": "cache_clear", "cleared_entries": cleared, "removed_files": 0}))
}

fn read_provenance(data_dir: &Path) -> Vec<Value> {
    let path = data_dir.join("provenance.jsonl");
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .collect()
}

fn provenance_value(_conn: &Connection, data_dir: &Path) -> Result<Value> {
    let records = read_provenance(data_dir);
    let imports = records
        .iter()
        .filter(|r| {
            r.get("source").and_then(|s| s.as_str())
                != Some("embedded:fixtures/corpus.json")
        })
        .count();
    Ok(json!({
        "object": "provenance",
        "embedded_fixture": "embedded:fixtures/corpus.json",
        "embedded_fixture_sha256": sha256_hex(FIXTURE_CORPUS.as_bytes()),
        "attribution": ATTRIBUTION,
        "notice": NOTICE_TEXT,
        "records": records,
        "imports": imports
    }))
}

fn sources_list() -> Vec<Value> {
    SOURCE_PERMISSIONS
        .iter()
        .map(|(name, mode)| {
            json!({
                "name": name,
                "permission_mode": mode,
                "enabled": *mode != "disabled",
                "scrapes_network": false
            })
        })
        .collect()
}

fn sources_value() -> Value {
    json!({
        "object": "sources",
        "sources": sources_list(),
        "disabled_sources": ["edhrec", "cubecobra"],
        "scraping": "refused"
    })
}

fn collections_value(conn: &Connection) -> Result<Value> {
    let mut collections = Vec::new();
    let mut stmt = conn.prepare(
        "SELECT id, format, source, sha256, lines, unique_cards, total_copies, imported_at
         FROM collections ORDER BY id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, i64>(4)?,
            r.get::<_, i64>(5)?,
            r.get::<_, i64>(6)?,
            r.get::<_, String>(7)?,
        ))
    })?;
    for row in rows {
        let (id, format, source, sha256, lines, unique_cards, total_copies, imported_at) = row?;
        collections.push(json!({
            "id": id,
            "format": format,
            "source": source,
            "sha256": sha256,
            "lines": lines,
            "unique_cards": unique_cards,
            "total_copies": total_copies,
            "imported_at": imported_at
        }));
    }
    Ok(json!({
        "object": "collections",
        "total": collections.len(),
        "collections": collections
    }))
}

fn decks_value(conn: &Connection) -> Result<Value> {
    let corpus = load_corpus(conn)?;
    let decks: Vec<Value> = corpus
        .decks
        .iter()
        .map(|d| {
            json!({
                "id": d.id,
                "name": d.name,
                "commander": d.commander,
                "source": d.source,
                "content_hash": card_content_hash(&d.cards),
                "cards": d.cards
            })
        })
        .collect();
    Ok(json!({"object": "decks", "total": decks.len(), "decks": decks}))
}

fn cubes_value(conn: &Connection) -> Result<Value> {
    let corpus = load_corpus(conn)?;
    let cubes: Vec<Value> = corpus
        .cubes
        .iter()
        .map(|c| {
            json!({
                "id": c.id,
                "name": c.name,
                "visibility": c.visibility,
                "source": c.source,
                "content_hash": card_content_hash(&c.cards),
                "cards": c.cards
            })
        })
        .collect();
    Ok(json!({"object": "cubes", "total": cubes.len(), "cubes": cubes}))
}

fn stats_value(conn: &Connection) -> Result<Value> {
    let count = |sql: &str| -> Result<i64> { Ok(conn.query_row(sql, [], |r| r.get(0))?) };
    Ok(json!({
        "object": "stats",
        "collections": count("SELECT COUNT(*) FROM collections")?,
        "decks": count("SELECT COUNT(*) FROM corpus_decks")?,
        "cubes": count("SELECT COUNT(*) FROM corpus_cubes")?,
        "prices": count("SELECT COUNT(*) FROM prices")?,
        "cache_entries": count("SELECT COUNT(*) FROM cache_entries")?,
        "sources": SOURCE_PERMISSIONS.len(),
        "disabled_sources": 2,
        "fixture_sha256": sha256_hex(FIXTURE_CORPUS.as_bytes())
    }))
}

// ---------------------------------------------------------------------------
// HTTP API
// ---------------------------------------------------------------------------

fn api_err(status: StatusCode, code: &str, details: &str) -> ApiError {
    (status, Json(error_json(status.as_u16(), code, details)))
}

fn error_json(status: u16, code: &str, details: &str) -> Value {
    json!({"object": "error", "code": code, "status": status, "details": details})
}

fn json_status(status: StatusCode, value: Value) -> Response {
    (status, Json(value)).into_response()
}

fn api_response(result: ApiResult) -> Response {
    match result {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err((status, Json(value))) => (status, Json(value)).into_response(),
    }
}

fn bytes_response(mime: &str, bytes: Vec<u8>) -> Response {
    let mut response = (StatusCode::OK, bytes).into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(mime).unwrap_or(HeaderValue::from_static("application/octet-stream")),
    );
    response
}

fn ui_response(path: &str) -> Response {
    let normalized = path.trim_start_matches('/');
    let normalized = if normalized.is_empty() {
        "index.html"
    } else {
        normalized
    };
    if let Some(asset) = CrateAssets::get(normalized) {
        let mime = match normalized.rsplit('.').next().unwrap_or("") {
            "html" => "text/html; charset=utf-8",
            "css" => "text/css; charset=utf-8",
            "js" => "application/javascript; charset=utf-8",
            "json" => "application/json",
            "svg" => "image/svg+xml",
            "txt" => "text/plain; charset=utf-8",
            _ => "application/octet-stream",
        };
        return bytes_response(mime, asset.data.to_vec());
    }
    if let Some((mime, bytes)) = port_ui::get(path) {
        return bytes_response(&mime, bytes);
    }
    json_status(
        StatusCode::NOT_FOUND,
        error_json(
            404,
            "not_found",
            &format!("no route or asset for /{normalized}"),
        ),
    )
}

fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(http_healthz))
        .route("/provenance", get(http_provenance))
        .route("/stats", get(http_stats))
        .route("/api/stats", get(http_stats))
        .route("/api/sources", get(http_sources))
        .route("/api/cache", get(http_cache))
        .route("/api/cache/refresh", post(http_cache_refresh))
        .route("/api/collections", get(http_collections))
        .route("/api/decks", get(http_decks))
        .route("/api/cubes", get(http_cubes))
        .route("/api/export", get(http_export))
        .route("/api/sample-collection", get(http_sample_collection))
        .route("/api/reverse", post(http_reverse))
        .route("/api/average", post(http_average))
        .route("/api/collection", post(http_collection))
        .route("/api/corpus", post(http_corpus))
        .route("/", get(http_ui))
        .route("/{*path}", any(http_asset))
        .fallback(http_fallback)
        .with_state(state)
}

async fn http_healthz(State(state): State<AppState>) -> Json<Value> {
    let conn = state.db.lock().unwrap();
    let count = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(0);
    Json(health_payload(
        PORT_ID,
        json!({
            "collections": count("SELECT COUNT(*) FROM collections"),
            "decks": count("SELECT COUNT(*) FROM corpus_decks"),
            "cubes": count("SELECT COUNT(*) FROM corpus_cubes"),
            "prices": count("SELECT COUNT(*) FROM prices"),
            "cache_entries": count("SELECT COUNT(*) FROM cache_entries"),
            "routes": ROUTE_COUNT,
            "ui_assets": port_ui::asset_count() + CrateAssets::iter().count(),
            "fixture_sha256": sha256_hex(FIXTURE_CORPUS.as_bytes()),
            "scraping": "disabled"
        }),
    ))
}

async fn http_provenance(State(state): State<AppState>) -> Response {
    let result = (|| -> Result<Value> {
        let conn = state.db.lock().map_err(|e| anyhow!(e.to_string()))?;
        provenance_value(&conn, &state.data_dir)
    })();
    match result {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => json_status(
            StatusCode::INTERNAL_SERVER_ERROR,
            error_json(500, "internal_error", &e.to_string()),
        ),
    }
}

async fn http_stats(State(state): State<AppState>) -> Response {
    let result = (|| -> Result<Value> {
        let conn = state.db.lock().map_err(|e| anyhow!(e.to_string()))?;
        stats_value(&conn)
    })();
    match result {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => json_status(
            StatusCode::INTERNAL_SERVER_ERROR,
            error_json(500, "internal_error", &e.to_string()),
        ),
    }
}

async fn http_sources() -> Json<Value> {
    Json(sources_value())
}

async fn http_cache(State(state): State<AppState>) -> Response {
    let result = (|| -> Result<Value> {
        let conn = state.db.lock().map_err(|e| anyhow!(e.to_string()))?;
        cache_status(&conn)
    })();
    match result {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => json_status(
            StatusCode::INTERNAL_SERVER_ERROR,
            error_json(500, "internal_error", &e.to_string()),
        ),
    }
}

async fn http_cache_refresh(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let Json(body) = body.map_err(|e| {
            api_err(
                StatusCode::BAD_REQUEST,
                "bad_request",
                &format!("invalid JSON body: {e}"),
            )
        })?;
        let source = body
            .get("source")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "`source` is required"))?;
        let conn = state
            .db
            .lock()
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        match cache_refresh(&conn, &state.data_dir, source) {
            Ok(v) => Ok(v),
            Err(e) => {
                let msg = e.to_string();
                if msg.contains("source_refused") {
                    Err(api_err(StatusCode::BAD_REQUEST, "source_refused", &msg))
                } else {
                    Err(api_err(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "internal_error",
                        &msg,
                    ))
                }
            }
        }
    })();
    api_response(result)
}

async fn http_collections(State(state): State<AppState>) -> Response {
    let result = (|| -> Result<Value> {
        let conn = state.db.lock().map_err(|e| anyhow!(e.to_string()))?;
        collections_value(&conn)
    })();
    match result {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => json_status(
            StatusCode::INTERNAL_SERVER_ERROR,
            error_json(500, "internal_error", &e.to_string()),
        ),
    }
}

async fn http_decks(State(state): State<AppState>) -> Response {
    let result = (|| -> Result<Value> {
        let conn = state.db.lock().map_err(|e| anyhow!(e.to_string()))?;
        decks_value(&conn)
    })();
    match result {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => json_status(
            StatusCode::INTERNAL_SERVER_ERROR,
            error_json(500, "internal_error", &e.to_string()),
        ),
    }
}

async fn http_cubes(State(state): State<AppState>) -> Response {
    let result = (|| -> Result<Value> {
        let conn = state.db.lock().map_err(|e| anyhow!(e.to_string()))?;
        cubes_value(&conn)
    })();
    match result {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => json_status(
            StatusCode::INTERNAL_SERVER_ERROR,
            error_json(500, "internal_error", &e.to_string()),
        ),
    }
}

async fn http_export(State(state): State<AppState>) -> Response {
    let result = (|| -> Result<Value> {
        let conn = state.db.lock().map_err(|e| anyhow!(e.to_string()))?;
        corpus_snapshot(&conn)
    })();
    match result {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => json_status(
            StatusCode::INTERNAL_SERVER_ERROR,
            error_json(500, "internal_error", &e.to_string()),
        ),
    }
}

async fn http_sample_collection() -> Response {
    let mut response = (StatusCode::OK, FIXTURE_COLLECTION.to_string()).into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/csv; charset=utf-8"),
    );
    response
}

fn opt_u64(body: &Value, key: &str) -> std::result::Result<Option<u64>, ApiError> {
    match body.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_u64().map(Some).ok_or_else(|| {
            api_err(
                StatusCode::BAD_REQUEST,
                "bad_request",
                &format!("`{key}` must be a non-negative integer"),
            )
        }),
    }
}

fn opt_usize(body: &Value, key: &str) -> std::result::Result<Option<usize>, ApiError> {
    opt_u64(body, key).map(|v| v.map(|n| n as usize))
}

fn opt_f64(body: &Value, key: &str, default: f64) -> std::result::Result<f64, ApiError> {
    match body.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v.as_f64().ok_or_else(|| {
            api_err(
                StatusCode::BAD_REQUEST,
                "bad_request",
                &format!("`{key}` must be a number"),
            )
        }),
    }
}

fn reverse_api_inner(
    state: &AppState,
    body: std::result::Result<Json<Value>, JsonRejection>,
    force_average: bool,
    object_override: Option<&str>,
) -> ApiResult {
    let Json(body) = body.map_err(|e| {
        api_err(
            StatusCode::BAD_REQUEST,
            "bad_request",
            &format!("invalid JSON body: {e}"),
        )
    })?;
    let format = body
        .get("format")
        .or_else(|| body.get("collection_format"))
        .and_then(|v| v.as_str())
        .unwrap_or("auto")
        .to_string();
    let collection = if let Some(own) = body
        .get("own")
        .or_else(|| body.get("own_text"))
        .or_else(|| body.get("csv"))
        .and_then(|v| v.as_str())
    {
        parse_collection_csv(own, &format)
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &e.to_string()))?
    } else if let Some(id) = body.get("collection_id").and_then(|v| v.as_i64()) {
        let conn = state
            .db
            .lock()
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        let row: Option<(String, String)> = conn
            .query_row(
                "SELECT format, raw_text FROM collections WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        let Some((fmt, raw)) = row else {
            return Err(api_err(
                StatusCode::NOT_FOUND,
                "not_found",
                &format!("collection {id} not found"),
            ));
        };
        parse_collection_csv(&raw, &fmt)
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &e.to_string()))?
    } else {
        return Err(api_err(
            StatusCode::BAD_REQUEST,
            "bad_request",
            "request must include `own` collection CSV or `collection_id`",
        ));
    };

    let opts = ReverseOptions {
        min_owned_pct: opt_f64(&body, "min_owned_pct", 0.0)?,
        max_missing: opt_usize(&body, "max_missing")?,
        budget_cents: opt_u64(&body, "budget_cents")?,
        price_cap_cents: opt_u64(&body, "price_cap_cents")?,
        commander: body
            .get("commander")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string()),
        kind: body
            .get("kind")
            .and_then(|v| v.as_str())
            .unwrap_or("all")
            .trim()
            .to_ascii_lowercase(),
        cube_visibility: body
            .get("cube_visibility")
            .and_then(|v| v.as_str())
            .unwrap_or("public_owned")
            .trim()
            .to_ascii_lowercase(),
        include_average: body
            .get("include_average")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
            || force_average,
        min_inclusion: opt_f64(&body, "min_inclusion", 0.5)?,
    };
    validate_options(&opts)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?;
    let conn = state
        .db
        .lock()
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
    let corpus = load_corpus(&conn)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
    let result = reverse_search(&corpus, &collection, &opts)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?;
    let mut value = result.to_json();
    if let Some(obj) = object_override {
        value["object"] = json!(obj);
    }
    Ok(value)
}

async fn http_reverse(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    api_response(reverse_api_inner(&state, body, false, None))
}

async fn http_average(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    api_response(reverse_api_inner(
        &state,
        body,
        true,
        Some("reverse_average"),
    ))
}

async fn http_collection(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let Json(body) = body.map_err(|e| {
            api_err(
                StatusCode::BAD_REQUEST,
                "bad_request",
                &format!("invalid JSON body: {e}"),
            )
        })?;
        let raw = body
            .get("csv")
            .or_else(|| body.get("own"))
            .or_else(|| body.get("text"))
            .and_then(|v| v.as_str())
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "`csv` is required"))?;
        let format = body
            .get("format")
            .or_else(|| body.get("collection_format"))
            .and_then(|v| v.as_str())
            .unwrap_or("auto");
        let source = body
            .get("source")
            .and_then(|v| v.as_str())
            .unwrap_or("api:collection");
        let conn = state
            .db
            .lock()
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        let (id, summary, sha) = insert_collection(&conn, &state.data_dir, raw, format, source)
            .map_err(|e| {
                let msg = e.to_string();
                if msg.contains("collection")
                    || msg.contains("format")
                    || msg.contains("CSV")
                    || msg.contains("csv")
                    || msg.contains("inventory")
                    || msg.contains("header")
                    || msg.contains("empty")
                {
                    api_err(StatusCode::BAD_REQUEST, "bad_query", &msg)
                } else {
                    api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &msg)
                }
            })?;
        Ok(json!({
            "object": "collection",
            "id": id,
            "format": summary.format,
            "lines": summary.lines,
            "unique_cards": summary.unique_cards,
            "total_copies": summary.total_copies,
            "counts": summary.counts,
            "sha256": sha,
            "source": source
        }))
    })();
    api_response(result)
}

async fn http_corpus(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let Json(body) = body.map_err(|e| {
            api_err(
                StatusCode::BAD_REQUEST,
                "bad_request",
                &format!("invalid JSON body: {e}"),
            )
        })?;
        let raw = serde_json::to_string(&body).map_err(|e| {
            api_err(StatusCode::BAD_REQUEST, "bad_request", &format!("serialize corpus: {e}"))
        })?;
        let (summary, _corpus, _decks, _cubes, _prices) = {
            let conn = state.db.lock().map_err(|e| {
                api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string())
            })?;
            import_corpus_text(&conn, &state.data_dir, &raw, "api:corpus")
                .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?
        };
        Ok(summary)
    })();
    api_response(result)
}

async fn http_ui() -> Response {
    ui_response("/")
}

async fn http_asset(AxPath(path): AxPath<String>) -> Response {
    ui_response(&path)
}

async fn http_fallback() -> Response {
    json_status(
        StatusCode::NOT_FOUND,
        error_json(404, "not_found", "no such route"),
    )
}

#[cfg(test)]
mod tests;

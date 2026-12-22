//! P20 — clean-room mtgap parity port.
//!
//! Local, single-binary MTG Arena `Player.log` tracker: collection, wildcards,
//! boosters/vault, deck summaries/import, match history de-duplicated by matchId,
//! card search and collection-aware deckbuilding, backed by SQLite under
//! `--data-dir`, with CLI + HTTP + embedded UI. No network, no scraping, no
//! Node/Electron/Windows runtime.

mod core;

use anyhow::{anyhow, bail, Context, Result};
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Json, Router};
use clap::{Args as ClapArgs, Parser as ClapParser, Subcommand};
use core::{
    build_deck, parse_catalog, parse_deck_input, parse_grp_map, parse_player_log, resolve_deck,
    search_cards, validate_parsed_log, validate_search_options, CatalogCard, DeckSpec, ParsedLog,
    SearchOptions, ATTRIBUTION,
};
use port_core::{health_payload, open_db, record_provenance, resolve_data_dir, sha256_hex};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const PORT_ID: &str = "p20-mtgap";
const MIGRATION: (&str, &str) = ("0001_init", include_str!("../migrations/0001_init.sql"));
const FIXTURE_LOG: &str = include_str!("../fixtures/player.log");
const FIXTURE_MAP: &str = include_str!("../fixtures/grp-map.json");
const FIXTURE_CATALOG: &str = include_str!("../fixtures/card-catalog.json");
const NOTICE_TEXT: &str = include_str!("../NOTICE.md");
const ROUTE_COUNT: usize = 21;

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

#[derive(Clone, Debug)]
struct StoredDeck {
    id: String,
    name: String,
    main: BTreeMap<u32, u32>,
    sideboard: BTreeMap<u32, u32>,
    source: String,
    updated_at: String,
}

#[derive(Clone, Debug)]
struct StoredMatch {
    match_id: String,
    winning_team: u32,
    event_id: Option<String>,
}

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

#[derive(ClapParser)]
#[command(
    name = "port-p20-mtgap",
    version,
    about = "Local clean-room mtgap (MTG Arena Player.log tracker) parity port"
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
struct SearchArgs {
    #[arg(long, alias = "query")]
    q: Option<String>,
    #[arg(long)]
    owned: bool,
    #[arg(long)]
    rarity: Option<String>,
    #[arg(long = "set")]
    set_code: Option<String>,
    #[arg(long)]
    limit: Option<usize>,
}

#[derive(Subcommand)]
enum Command {
    Serve {
        #[arg(long, default_value = "127.0.0.1:18120")]
        addr: String,
    },
    ImportLog {
        file: PathBuf,
        #[arg(long = "grp-map")]
        grp_map: Option<PathBuf>,
        #[arg(long)]
        source: Option<String>,
    },
    ImportDeck {
        file: PathBuf,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        source: Option<String>,
    },
    ImportMap {
        file: PathBuf,
        #[arg(long)]
        source: Option<String>,
    },
    Collection,
    Wildcards,
    #[command(alias = "inventory")]
    Boosters,
    Decks,
    Deck {
        id: String,
    },
    Matches,
    Search(SearchArgs),
    Deckbuild {
        #[arg(long = "deck-id")]
        deck_id: Option<String>,
        #[arg(long)]
        deck: Option<PathBuf>,
        #[arg(long)]
        name: Option<String>,
    },
    Catalog,
    Stats,
    Provenance,
    Export {
        file: PathBuf,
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
        import_summary = Some(import_log_text(&conn, &data_dir, &raw, &source)?);
        eprintln!("imported log {}", path.display());
    }
    let mut export_summary: Option<Value> = None;
    if let Some(path) = &cli.export {
        export_summary = Some(export_snapshot_file(&conn, path)?);
        eprintln!("exported snapshot to {}", path.display());
    }

    let command = match cli.command {
        Some(command) => command,
        None => {
            match (import_summary, export_summary) {
                (Some(import), Some(export)) => {
                    print_json(&json!({"object": "batch", "import": import, "export": export}));
                    return Ok(());
                }
                (Some(summary), None) | (None, Some(summary)) => {
                    print_json(&summary);
                    return Ok(());
                }
                (None, None) => Command::Serve {
                    addr: "127.0.0.1:18120".into(),
                },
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
                eprintln!("port-p20-mtgap listening on http://{addr}");
                axum::serve(listener, app).await?;
                Ok::<(), anyhow::Error>(())
            })?;
        }
        Command::ImportLog {
            file,
            grp_map,
            source,
        } => {
            let raw =
                fs::read_to_string(&file).with_context(|| format!("read {}", file.display()))?;
            if let Some(map_path) = grp_map {
                let map_raw = fs::read_to_string(&map_path)
                    .with_context(|| format!("read {}", map_path.display()))?;
                let map_source = format!("map:{}", map_path.display());
                import_map_text(&conn, &data_dir, &map_raw, &map_source)?;
            }
            let source = source.unwrap_or_else(|| format!("file:{}", file.display()));
            print_json(&import_log_text(&conn, &data_dir, &raw, &source)?);
        }
        Command::ImportDeck {
            file,
            name,
            source,
        } => {
            let raw =
                fs::read_to_string(&file).with_context(|| format!("read {}", file.display()))?;
            let default_name = name.unwrap_or_else(|| {
                file.file_stem()
                    .and_then(|s| s.to_str())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("Imported Deck")
                    .to_string()
            });
            let source = source.unwrap_or_else(|| format!("file:{}", file.display()));
            print_json(&import_deck_text(
                &conn,
                &data_dir,
                &raw,
                &default_name,
                &source,
            )?);
        }
        Command::ImportMap { file, source } => {
            let raw =
                fs::read_to_string(&file).with_context(|| format!("read {}", file.display()))?;
            let source = source.unwrap_or_else(|| format!("file:{}", file.display()));
            print_json(&import_map_text(&conn, &data_dir, &raw, &source)?);
        }
        Command::Collection => {
            print_json(&collection_value(&conn)?);
        }
        Command::Wildcards => {
            print_json(&wildcards_value(&conn)?);
        }
        Command::Boosters => {
            print_json(&boosters_value(&conn)?);
        }
        Command::Decks => {
            print_json(&decks_value(&conn)?);
        }
        Command::Deck { id } => {
            let deck = load_deck_by_id(&conn, &id)?
                .ok_or_else(|| anyhow!("not_found: deck `{id}` not found"))?;
            print_json(&deck_detail_value(&conn, &deck)?);
        }
        Command::Matches => {
            print_json(&matches_value(&conn)?);
        }
        Command::Search(args) => {
            let opts = SearchOptions {
                q: args
                    .q
                    .map(|q| q.trim().to_string())
                    .filter(|q| !q.is_empty()),
                owned: args.owned,
                rarity: args
                    .rarity
                    .map(|r| r.trim().to_string())
                    .filter(|r| !r.is_empty()),
                set_code: args
                    .set_code
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty()),
                limit: args.limit,
            };
            print_json(&search_value(&conn, &opts)?);
        }
        Command::Deckbuild {
            deck_id,
            deck,
            name,
        } => {
            let conn_guard = &conn;
            let map = load_grp_map(conn_guard)?;
            let catalog = load_catalog(conn_guard)?;
            let spec = resolve_deck_arg(conn_guard, &map, &catalog, deck_id, deck, name)?;
            let collection = load_collection(conn_guard)?;
            let wildcards = load_wildcards(conn_guard)?;
            let result = build_deck(&spec, &collection, &map, &catalog, &wildcards);
            print_json(&serde_json::to_value(result)?);
        }
        Command::Catalog => {
            print_json(&catalog_value(&conn)?);
        }
        Command::Stats => {
            print_json(&stats_value(&conn)?);
        }
        Command::Provenance => {
            print_json(&provenance_value(&data_dir)?);
        }
        Command::Export { file } => {
            print_json(&export_snapshot_file(&conn, &file)?);
        }
    }
    Ok(())
}

fn print_json(value: &Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".into())
    );
}

fn resolve_deck_arg(
    conn: &Connection,
    map: &BTreeMap<u32, String>,
    catalog: &[CatalogCard],
    deck_id: Option<String>,
    deck_file: Option<PathBuf>,
    name: Option<String>,
) -> Result<DeckSpec> {
    if let Some(path) = deck_file {
        let raw = fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
        let default_name = name.unwrap_or_else(|| {
            path.file_stem()
                .and_then(|s| s.to_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("Deckbuild Deck")
                .to_string()
        });
        let raw_deck = parse_deck_input(&raw, &default_name).map_err(|e| anyhow!(e))?;
        return resolve_deck(raw_deck, map, catalog, &default_name).map_err(|e| anyhow!(e));
    }
    if let Some(id) = deck_id {
        let deck = load_deck_by_id(conn, &id)?
            .ok_or_else(|| anyhow!("not_found: deck `{id}` not found"))?;
        return Ok(DeckSpec {
            id: Some(deck.id),
            name: deck.name,
            main: deck.main,
            sideboard: deck.sideboard,
        });
    }
    bail!("one of --deck-id or --deck is required");
}

// ---------------------------------------------------------------------------
// SQLite storage
// ---------------------------------------------------------------------------

fn seed_if_empty(conn: &Connection, data_dir: &Path) -> Result<()> {
    let imports: i64 = conn.query_row("SELECT COUNT(*) FROM imports", [], |r| r.get(0))?;
    if imports > 0 {
        return Ok(());
    }
    let map = parse_grp_map(FIXTURE_MAP).map_err(|e| anyhow!(e))?;
    let catalog = parse_catalog(FIXTURE_CATALOG).map_err(|e| anyhow!(e))?;
    upsert_map(conn, &map)?;
    upsert_catalog(conn, &catalog)?;
    let parsed = parse_player_log(FIXTURE_LOG);
    validate_parsed_log(&parsed).map_err(|e| anyhow!(e))?;
    apply_parsed_log(
        conn,
        data_dir,
        &parsed,
        "embedded:fixtures/player.log",
        FIXTURE_LOG,
        "fixture_log",
    )?;
    record_provenance(
        data_dir,
        "embedded:fixtures/grp-map.json",
        &sha256_hex(FIXTURE_MAP.as_bytes()),
        FIXTURE_MAP.len(),
    )?;
    record_provenance(
        data_dir,
        "embedded:fixtures/card-catalog.json",
        &sha256_hex(FIXTURE_CATALOG.as_bytes()),
        FIXTURE_CATALOG.len(),
    )?;
    Ok(())
}

fn upsert_map(conn: &Connection, map: &BTreeMap<u32, String>) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    for (grp, name) in map {
        tx.execute(
            "INSERT OR REPLACE INTO grp_map(grp_id, name) VALUES (?1, ?2)",
            params![*grp as i64, name],
        )?;
    }
    tx.commit()?;
    Ok(())
}

fn upsert_catalog(conn: &Connection, catalog: &[CatalogCard]) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    for card in catalog {
        tx.execute(
            "INSERT OR REPLACE INTO card_catalog(grp_id, name, rarity, set_code, mana_value)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                card.grp_id as i64,
                card.name,
                card.rarity,
                card.set_code,
                card.mana_value
            ],
        )?;
    }
    tx.commit()?;
    Ok(())
}

fn apply_parsed_log(
    conn: &Connection,
    data_dir: &Path,
    parsed: &ParsedLog,
    source: &str,
    raw: &str,
    kind: &str,
) -> Result<Value> {
    let tx = conn.unchecked_transaction()?;
    if parsed.inventory_records > 0 {
        if parsed.inventory_flags.cards {
            tx.execute("DELETE FROM collection_cards", [])?;
            for (grp, qty) in &parsed.collection {
                tx.execute(
                    "INSERT OR REPLACE INTO collection_cards(grp_id, qty) VALUES (?1, ?2)",
                    params![*grp as i64, *qty as i64],
                )?;
            }
        }
        if parsed.inventory_flags.wildcards {
            tx.execute("DELETE FROM wildcards", [])?;
            for (tier, qty) in &parsed.wildcards {
                tx.execute(
                    "INSERT OR REPLACE INTO wildcards(kind, qty) VALUES (?1, ?2)",
                    params![tier, *qty as i64],
                )?;
            }
        }
        if parsed.inventory_flags.boosters {
            tx.execute("DELETE FROM boosters", [])?;
            for (set_code, count) in &parsed.boosters {
                tx.execute(
                    "INSERT OR REPLACE INTO boosters(set_code, count) VALUES (?1, ?2)",
                    params![set_code, *count as i64],
                )?;
            }
        }
        if parsed.inventory_flags.vault {
            tx.execute(
                "INSERT OR REPLACE INTO vault_state(id, progress) VALUES (1, ?1)",
                params![parsed.vault_progress],
            )?;
        }
    }

    let mut decks_imported = 0usize;
    for deck in &parsed.decks {
        let main_json = serde_json::to_string(&deck.main)?;
        let side_json = serde_json::to_string(&deck.sideboard)?;
        tx.execute(
            "INSERT OR REPLACE INTO decks(id, name, main_json, sideboard_json, source, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, datetime('now'))",
            params![deck.id, deck.name, main_json, side_json, source],
        )?;
        decks_imported += 1;
    }

    let mut matches_added = 0usize;
    let mut matches_duplicate = 0usize;
    for m in &parsed.matches {
        let affected = tx.execute(
            "INSERT OR IGNORE INTO matches(match_id, winning_team, event_id, source)
             VALUES (?1, ?2, ?3, ?4)",
            params![m.id, m.winning_team as i64, m.event_id, source],
        )?;
        if affected > 0 {
            matches_added += 1;
        } else {
            matches_duplicate += 1;
        }
    }

    let collection_copies: i64 =
        tx.query_row("SELECT COALESCE(SUM(qty), 0) FROM collection_cards", [], |r| r.get(0))?;
    let collection_distinct: i64 =
        tx.query_row("SELECT COUNT(*) FROM collection_cards", [], |r| r.get(0))?;
    let wildcard_total: i64 =
        tx.query_row("SELECT COALESCE(SUM(qty), 0) FROM wildcards", [], |r| r.get(0))?;
    let booster_total: i64 =
        tx.query_row("SELECT COALESCE(SUM(count), 0) FROM boosters", [], |r| r.get(0))?;
    let vault_progress: f64 = tx
        .query_row("SELECT progress FROM vault_state WHERE id = 1", [], |r| r.get(0))
        .optional()?
        .unwrap_or(0.0);
    let decks_count: i64 =
        tx.query_row("SELECT COUNT(*) FROM decks", [], |r| r.get(0))?;
    let matches_count: i64 =
        tx.query_row("SELECT COUNT(*) FROM matches", [], |r| r.get(0))?;

    let sha = sha256_hex(raw.as_bytes());
    let summary = json!({
        "object": "import_log",
        "kind": kind,
        "source": source,
        "sha256": sha,
        "bytes": raw.len(),
        "lines_scanned": parsed.lines_scanned,
        "records": parsed.records,
        "inventory_records": parsed.inventory_records,
        "deck_records": parsed.deck_records,
        "match_records": parsed.match_records,
        "duplicate_matches": parsed.duplicate_matches,
        "skipped_records": parsed.skipped_records,
        "decks_imported": decks_imported,
        "matches_added": matches_added,
        "matches_duplicate": matches_duplicate,
        "collection_copies": collection_copies,
        "collection_distinct": collection_distinct,
        "wildcard_total": wildcard_total,
        "booster_total": booster_total,
        "vault_progress": vault_progress,
        "decks": decks_count,
        "matches": matches_count,
        "collection_replaced": parsed.inventory_flags.cards
    });
    let summary_json = serde_json::to_string(&summary)?;
    tx.execute(
        "INSERT INTO imports(kind, source, sha256, bytes, records, summary_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            kind,
            source,
            sha,
            raw.len() as i64,
            parsed.records as i64,
            summary_json
        ],
    )?;
    let id = conn.last_insert_rowid();
    tx.commit()?;
    record_provenance(data_dir, source, &sha, raw.len())?;
    let mut summary = summary;
    summary["id"] = json!(id);
    Ok(summary)
}

fn import_log_text(conn: &Connection, data_dir: &Path, raw: &str, source: &str) -> Result<Value> {
    let parsed = parse_player_log(raw);
    validate_parsed_log(&parsed).map_err(|e| anyhow!(e))?;
    apply_parsed_log(conn, data_dir, &parsed, source, raw, "log")
}

fn import_map_text(conn: &Connection, data_dir: &Path, raw: &str, source: &str) -> Result<Value> {
    let map = parse_grp_map(raw).map_err(|e| anyhow!(e))?;
    upsert_map(conn, &map)?;
    let sha = sha256_hex(raw.as_bytes());
    let summary = json!({
        "object": "import_map",
        "entries": map.len(),
        "sha256": sha,
        "bytes": raw.len(),
        "source": source
    });
    let summary_json = serde_json::to_string(&summary)?;
    conn.execute(
        "INSERT INTO imports(kind, source, sha256, bytes, records, summary_json)
         VALUES ('map', ?1, ?2, ?3, ?4, ?5)",
        params![
            source,
            sha,
            raw.len() as i64,
            map.len() as i64,
            summary_json
        ],
    )?;
    let id = conn.last_insert_rowid();
    record_provenance(data_dir, source, &sha, raw.len())?;
    let mut summary = summary;
    summary["id"] = json!(id);
    Ok(summary)
}

fn import_deck_text(
    conn: &Connection,
    data_dir: &Path,
    raw: &str,
    default_name: &str,
    source: &str,
) -> Result<Value> {
    let raw_deck = parse_deck_input(raw, default_name).map_err(|e| anyhow!(e))?;
    let map = load_grp_map(conn)?;
    let catalog = load_catalog(conn)?;
    let spec = resolve_deck(raw_deck, &map, &catalog, default_name).map_err(|e| anyhow!(e))?;
    let id = spec
        .id
        .clone()
        .ok_or_else(|| anyhow!("bad_deck: deck id was not generated"))?;
    let main_json = serde_json::to_string(&spec.main)?;
    let side_json = serde_json::to_string(&spec.sideboard)?;
    conn.execute(
        "INSERT OR REPLACE INTO decks(id, name, main_json, sideboard_json, source, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, datetime('now'))",
        params![id, spec.name, main_json, side_json, source],
    )?;
    let sha = sha256_hex(raw.as_bytes());
    let main_count: u32 = spec.main.values().sum();
    let sideboard_count: u32 = spec.sideboard.values().sum();
    let summary = json!({
        "object": "import_deck",
        "id": id,
        "name": spec.name,
        "main_count": main_count,
        "sideboard_count": sideboard_count,
        "total_count": main_count + sideboard_count,
        "sha256": sha,
        "bytes": raw.len(),
        "source": source
    });
    let summary_json = serde_json::to_string(&summary)?;
    conn.execute(
        "INSERT INTO imports(kind, source, sha256, bytes, records, summary_json)
         VALUES ('deck', ?1, ?2, ?3, ?4, ?5)",
        params![
            source,
            sha,
            raw.len() as i64,
            (main_count + sideboard_count) as i64,
            summary_json
        ],
    )?;
    let import_id = conn.last_insert_rowid();
    record_provenance(data_dir, source, &sha, raw.len())?;
    let mut summary = summary;
    summary["import_id"] = json!(import_id);
    Ok(summary)
}

fn load_collection(conn: &Connection) -> Result<BTreeMap<u32, u32>> {
    let mut out = BTreeMap::new();
    let mut stmt = conn.prepare("SELECT grp_id, qty FROM collection_cards ORDER BY grp_id")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
    for row in rows {
        let (grp, qty) = row?;
        if let (Ok(grp), Ok(qty)) = (u32::try_from(grp), u32::try_from(qty)) {
            if qty > 0 {
                out.insert(grp, qty);
            }
        }
    }
    Ok(out)
}

fn load_wildcards(conn: &Connection) -> Result<BTreeMap<String, u32>> {
    let mut out = BTreeMap::new();
    let mut stmt = conn.prepare("SELECT kind, qty FROM wildcards ORDER BY kind")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
    for row in rows {
        let (tier, qty) = row?;
        if let Ok(qty) = u32::try_from(qty) {
            out.insert(tier, qty);
        }
    }
    Ok(out)
}

fn load_boosters(conn: &Connection) -> Result<BTreeMap<String, u32>> {
    let mut out = BTreeMap::new();
    let mut stmt = conn.prepare("SELECT set_code, count FROM boosters ORDER BY set_code")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
    for row in rows {
        let (set_code, count) = row?;
        if let Ok(count) = u32::try_from(count) {
            out.insert(set_code, count);
        }
    }
    Ok(out)
}

fn load_vault_progress(conn: &Connection) -> Result<f64> {
    let progress: Option<f64> = conn
        .query_row("SELECT progress FROM vault_state WHERE id = 1", [], |r| r.get(0))
        .optional()?;
    Ok(progress.unwrap_or(0.0))
}

fn load_grp_map(conn: &Connection) -> Result<BTreeMap<u32, String>> {
    let mut out = BTreeMap::new();
    let mut stmt = conn.prepare("SELECT grp_id, name FROM grp_map ORDER BY grp_id")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
    for row in rows {
        let (grp, name) = row?;
        if let Ok(grp) = u32::try_from(grp) {
            out.insert(grp, name);
        }
    }
    Ok(out)
}

fn load_catalog(conn: &Connection) -> Result<Vec<CatalogCard>> {
    let mut out = Vec::new();
    let mut stmt = conn.prepare(
        "SELECT grp_id, name, rarity, set_code, mana_value FROM card_catalog ORDER BY grp_id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<String>>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, Option<f64>>(4)?,
        ))
    })?;
    for row in rows {
        let (grp, name, rarity, set_code, mana_value) = row?;
        if let Ok(grp_id) = u32::try_from(grp) {
            out.push(CatalogCard {
                grp_id,
                name,
                rarity,
                set_code,
                mana_value,
            });
        }
    }
    Ok(out)
}

fn decode_card_map(json_text: &str) -> Result<BTreeMap<u32, u32>> {
    let map: BTreeMap<u32, u32> =
        serde_json::from_str(json_text).with_context(|| format!("decode deck cards {json_text}"))?;
    Ok(map)
}

fn load_deck_by_id(conn: &Connection, id: &str) -> Result<Option<StoredDeck>> {
    let row: Option<(String, String, String, String, String, String)> = conn
        .query_row(
            "SELECT id, name, main_json, sideboard_json, source, updated_at FROM decks WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )
        .optional()?;
    match row {
        Some((id, name, main_json, side_json, source, updated_at)) => Ok(Some(StoredDeck {
            id,
            name,
            main: decode_card_map(&main_json)?,
            sideboard: decode_card_map(&side_json)?,
            source,
            updated_at,
        })),
        None => Ok(None),
    }
}

fn load_decks(conn: &Connection) -> Result<Vec<StoredDeck>> {
    let mut ids = Vec::new();
    {
        let mut stmt = conn.prepare("SELECT id FROM decks ORDER BY id")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        for row in rows {
            ids.push(row?);
        }
    }
    let mut out = Vec::new();
    for id in ids {
        if let Some(deck) = load_deck_by_id(conn, &id)? {
            out.push(deck);
        }
    }
    Ok(out)
}

fn load_matches(conn: &Connection) -> Result<Vec<StoredMatch>> {
    let mut out = Vec::new();
    let mut stmt = conn.prepare(
        "SELECT match_id, winning_team, event_id FROM matches ORDER BY match_id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, Option<String>>(2)?,
        ))
    })?;
    for row in rows {
        let (match_id, winning_team, event_id) = row?;
        out.push(StoredMatch {
            match_id,
            winning_team: u32::try_from(winning_team).unwrap_or(0),
            event_id,
        });
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// JSON views
// ---------------------------------------------------------------------------

fn resolve_meta(
    grp_id: u32,
    map: &BTreeMap<u32, String>,
    catalog_by_grp: &BTreeMap<u32, &CatalogCard>,
) -> (Option<String>, Option<String>, Option<String>) {
    let meta = catalog_by_grp.get(&grp_id).copied();
    let name = meta
        .map(|c| c.name.clone())
        .or_else(|| map.get(&grp_id).cloned());
    let rarity = meta.and_then(|c| c.rarity.clone());
    let set_code = meta.and_then(|c| c.set_code.clone());
    (name, rarity, set_code)
}

fn collection_value(conn: &Connection) -> Result<Value> {
    let collection = load_collection(conn)?;
    let map = load_grp_map(conn)?;
    let catalog = load_catalog(conn)?;
    let wildcards = load_wildcards(conn)?;
    let boosters = load_boosters(conn)?;
    let vault_progress = load_vault_progress(conn)?;
    let catalog_by_grp: BTreeMap<u32, &CatalogCard> =
        catalog.iter().map(|c| (c.grp_id, c)).collect();
    let mut cards = Vec::new();
    let mut unresolved = Vec::new();
    for (grp, qty) in &collection {
        let (name, rarity, set_code) = resolve_meta(*grp, &map, &catalog_by_grp);
        if name.is_none() {
            unresolved.push(*grp);
        }
        cards.push(json!({
            "grp_id": grp,
            "name": name,
            "rarity": rarity,
            "set_code": set_code,
            "qty": qty
        }));
    }
    let copies: u32 = collection.values().sum();
    let wildcard_total: u32 = wildcards.values().sum();
    let booster_list: Vec<Value> = boosters
        .iter()
        .map(|(set_code, count)| json!({"set_code": set_code, "count": count}))
        .collect();
    let booster_total: u32 = boosters.values().sum();
    Ok(json!({
        "object": "collection",
        "distinct": cards.len(),
        "copies": copies,
        "cards": cards,
        "unresolved_grp_ids": unresolved,
        "wildcards": wildcards,
        "wildcard_total": wildcard_total,
        "boosters": booster_list,
        "booster_total": booster_total,
        "vault_progress": vault_progress
    }))
}

fn wildcards_value(conn: &Connection) -> Result<Value> {
    let wildcards = load_wildcards(conn)?;
    let total: u32 = wildcards.values().sum();
    Ok(json!({
        "object": "wildcards",
        "wildcards": wildcards,
        "total": total
    }))
}

fn boosters_value(conn: &Connection) -> Result<Value> {
    let boosters = load_boosters(conn)?;
    let total: u32 = boosters.values().sum();
    let list: Vec<Value> = boosters
        .iter()
        .map(|(set_code, count)| json!({"set_code": set_code, "count": count}))
        .collect();
    let vault_progress = load_vault_progress(conn)?;
    Ok(json!({
        "object": "boosters",
        "boosters": list,
        "total": total,
        "vault_progress": vault_progress
    }))
}

fn deck_detail_value(conn: &Connection, deck: &StoredDeck) -> Result<Value> {
    let map = load_grp_map(conn)?;
    let catalog = load_catalog(conn)?;
    let catalog_by_grp: BTreeMap<u32, &CatalogCard> =
        catalog.iter().map(|c| (c.grp_id, c)).collect();
    let mut unresolved = Vec::new();
    let mut card_rows = |cards: &BTreeMap<u32, u32>| -> Vec<Value> {
        cards
            .iter()
            .map(|(grp, qty)| {
                let (name, rarity, set_code) = resolve_meta(*grp, &map, &catalog_by_grp);
                if name.is_none() {
                    unresolved.push(*grp);
                }
                json!({
                    "grp_id": grp,
                    "name": name,
                    "qty": qty,
                    "rarity": rarity,
                    "set_code": set_code
                })
            })
            .collect()
    };
    let main_rows = card_rows(&deck.main);
    let side_rows = card_rows(&deck.sideboard);
    unresolved.sort_unstable();
    unresolved.dedup();
    let main_count: u32 = deck.main.values().sum();
    let sideboard_count: u32 = deck.sideboard.values().sum();
    Ok(json!({
        "object": "deck",
        "id": deck.id,
        "name": deck.name,
        "source": deck.source,
        "updated_at": deck.updated_at,
        "main": main_rows,
        "sideboard": side_rows,
        "main_count": main_count,
        "sideboard_count": sideboard_count,
        "total_count": main_count + sideboard_count,
        "unresolved_grp_ids": unresolved
    }))
}

fn decks_value(conn: &Connection) -> Result<Value> {
    let decks = load_decks(conn)?;
    let mut out = Vec::new();
    for deck in &decks {
        out.push(deck_detail_value(conn, deck)?);
    }
    let total = out.len();
    Ok(json!({
        "object": "decks",
        "count": total,
        "total": total,
        "decks": out
    }))
}

fn matches_value(conn: &Connection) -> Result<Value> {
    let matches = load_matches(conn)?;
    let wins = matches.iter().filter(|m| m.winning_team == 1).count();
    let losses = matches.iter().filter(|m| m.winning_team == 2).count();
    let draws = matches.len() - wins - losses;
    let list: Vec<Value> = matches
        .iter()
        .map(|m| {
            let result = match m.winning_team {
                1 => "win",
                2 => "loss",
                _ => "draw",
            };
            json!({
                "match_id": m.match_id,
                "winning_team": m.winning_team,
                "result": result,
                "event_id": m.event_id
            })
        })
        .collect();
    let total = list.len();
    Ok(json!({
        "object": "matches",
        "count": total,
        "total": total,
        "wins": wins,
        "losses": losses,
        "draws": draws,
        "matches": list
    }))
}

fn catalog_value(conn: &Connection) -> Result<Value> {
    let catalog = load_catalog(conn)?;
    let collection = load_collection(conn)?;
    let cards: Vec<Value> = catalog
        .iter()
        .map(|c| {
            json!({
                "grp_id": c.grp_id,
                "name": c.name,
                "rarity": c.rarity,
                "set_code": c.set_code,
                "mana_value": c.mana_value,
                "owned": collection.get(&c.grp_id).copied().unwrap_or(0)
            })
        })
        .collect();
    let count = cards.len();
    Ok(json!({
        "object": "catalog",
        "count": count,
        "total": count,
        "cards": cards
    }))
}

fn search_value(conn: &Connection, opts: &SearchOptions) -> Result<Value> {
    validate_search_options(opts).map_err(|e| anyhow!(e))?;
    let catalog = load_catalog(conn)?;
    let collection = load_collection(conn)?;
    let map = load_grp_map(conn)?;
    let result = search_cards(&catalog, &collection, &map, opts);
    Ok(json!({
        "object": "cards",
        "query": opts.q,
        "owned_only": opts.owned,
        "rarity": opts.rarity,
        "set": opts.set_code,
        "total": result.total,
        "count": result.cards.len(),
        "cards": result.cards
    }))
}

fn count_scalar(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(0)
}

fn stats_value(conn: &Connection) -> Result<Value> {
    let collection_copies = count_scalar(conn, "SELECT COALESCE(SUM(qty), 0) FROM collection_cards");
    let collection_distinct = count_scalar(conn, "SELECT COUNT(*) FROM collection_cards");
    let wildcard_total = count_scalar(conn, "SELECT COALESCE(SUM(qty), 0) FROM wildcards");
    let booster_total = count_scalar(conn, "SELECT COALESCE(SUM(count), 0) FROM boosters");
    let decks = count_scalar(conn, "SELECT COUNT(*) FROM decks");
    let matches = count_scalar(conn, "SELECT COUNT(*) FROM matches");
    let wins = count_scalar(conn, "SELECT COUNT(*) FROM matches WHERE winning_team = 1");
    let losses = count_scalar(conn, "SELECT COUNT(*) FROM matches WHERE winning_team = 2");
    let catalog_cards = count_scalar(conn, "SELECT COUNT(*) FROM card_catalog");
    let grp_map_entries = count_scalar(conn, "SELECT COUNT(*) FROM grp_map");
    let imports = count_scalar(conn, "SELECT COUNT(*) FROM imports");
    Ok(json!({
        "object": "stats",
        "collection_copies": collection_copies,
        "collection_distinct": collection_distinct,
        "wildcard_total": wildcard_total,
        "booster_total": booster_total,
        "vault_progress": load_vault_progress(conn)?,
        "decks": decks,
        "matches": matches,
        "wins": wins,
        "losses": losses,
        "draws": matches - wins - losses,
        "catalog_cards": catalog_cards,
        "grp_map_entries": grp_map_entries,
        "imports": imports,
        "routes": ROUTE_COUNT,
        "attribution": ATTRIBUTION,
        "fixture_log_sha256": sha256_hex(FIXTURE_LOG.as_bytes()),
        "fixture_map_sha256": sha256_hex(FIXTURE_MAP.as_bytes()),
        "fixture_catalog_sha256": sha256_hex(FIXTURE_CATALOG.as_bytes())
    }))
}

fn snapshot_value(conn: &Connection) -> Result<Value> {
    let collection = collection_value(conn)?;
    let decks = decks_value(conn)?;
    let matches = matches_value(conn)?;
    let catalog = catalog_value(conn)?;
    let map = load_grp_map(conn)?;
    let mut map_obj = serde_json::Map::new();
    for (grp, name) in map {
        map_obj.insert(grp.to_string(), json!(name));
    }
    Ok(json!({
        "schema": "port-p20-mtgap.snapshot.v1",
        "port": PORT_ID,
        "version": port_core::VERSION,
        "attribution": ATTRIBUTION,
        "collection": collection,
        "decks": decks["decks"],
        "matches": matches["matches"],
        "catalog": catalog["cards"],
        "grp_map": Value::Object(map_obj)
    }))
}

fn export_snapshot_file(conn: &Connection, path: &Path) -> Result<Value> {
    let snapshot = snapshot_value(conn)?;
    let text = serde_json::to_string_pretty(&snapshot)?;
    fs::write(path, text.as_bytes()).with_context(|| format!("write {}", path.display()))?;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    let sha = sha256_hex(text.as_bytes());
    let exported = json!({
        "collection_copies": snapshot["collection"]["copies"],
        "decks": snapshot["decks"].as_array().map(|a| a.len()).unwrap_or(0),
        "matches": snapshot["matches"].as_array().map(|a| a.len()).unwrap_or(0),
        "catalog": snapshot["catalog"].as_array().map(|a| a.len()).unwrap_or(0)
    });
    Ok(json!({
        "object": "export",
        "file": path.display().to_string(),
        "bytes": text.len(),
        "sha256": sha,
        "exported": exported
    }))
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

fn provenance_value(data_dir: &Path) -> Result<Value> {
    let records = read_provenance(data_dir);
    let imports = records
        .iter()
        .filter(|r| {
            !r.get("source")
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .starts_with("embedded:")
        })
        .count();
    Ok(json!({
        "object": "provenance",
        "embedded_fixtures": [
            {
                "path": "embedded:fixtures/player.log",
                "sha256": sha256_hex(FIXTURE_LOG.as_bytes()),
                "bytes": FIXTURE_LOG.len()
            },
            {
                "path": "embedded:fixtures/grp-map.json",
                "sha256": sha256_hex(FIXTURE_MAP.as_bytes()),
                "bytes": FIXTURE_MAP.len()
            },
            {
                "path": "embedded:fixtures/card-catalog.json",
                "sha256": sha256_hex(FIXTURE_CATALOG.as_bytes()),
                "bytes": FIXTURE_CATALOG.len()
            }
        ],
        "attribution": ATTRIBUTION,
        "notice": NOTICE_TEXT,
        "records": records,
        "imports": imports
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

fn map_anyhow_error(err: anyhow::Error) -> ApiError {
    let msg = err.to_string();
    let (status, code) = if msg.starts_with("bad_query") {
        (StatusCode::BAD_REQUEST, "bad_query")
    } else if msg.starts_with("bad_log") {
        (StatusCode::BAD_REQUEST, "bad_log")
    } else if msg.starts_with("bad_deck") {
        (StatusCode::BAD_REQUEST, "bad_deck")
    } else if msg.starts_with("bad_map") {
        (StatusCode::BAD_REQUEST, "bad_map")
    } else if msg.starts_with("bad_catalog") {
        (StatusCode::BAD_REQUEST, "bad_catalog")
    } else if msg.starts_with("bad_request") {
        (StatusCode::BAD_REQUEST, "bad_request")
    } else if msg.starts_with("not_found") {
        (StatusCode::NOT_FOUND, "not_found")
    } else {
        (StatusCode::INTERNAL_SERVER_ERROR, "internal_error")
    };
    api_err(status, code, &msg)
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
        .route("/api/collection", get(http_collection))
        .route("/api/wildcards", get(http_wildcards))
        .route("/api/boosters", get(http_boosters))
        .route("/api/decks", get(http_decks))
        .route("/api/decks/{id}", get(http_deck))
        .route("/api/matches", get(http_matches))
        .route("/api/cards", get(http_cards))
        .route("/api/search", get(http_cards))
        .route("/api/catalog", get(http_catalog))
        .route("/api/export", get(http_export))
        .route("/api/fixture-log", get(http_fixture_log))
        .route("/api/import-log", post(http_import_log))
        .route("/api/import-deck", post(http_import_deck))
        .route("/api/import-map", post(http_import_map))
        .route("/api/deckbuild", post(http_deckbuild))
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
            "collection_copies": count("SELECT COALESCE(SUM(qty), 0) FROM collection_cards"),
            "collection_distinct": count("SELECT COUNT(*) FROM collection_cards"),
            "wildcards": count("SELECT COALESCE(SUM(qty), 0) FROM wildcards"),
            "boosters": count("SELECT COALESCE(SUM(count), 0) FROM boosters"),
            "vault_progress": load_vault_progress(&conn).unwrap_or(0.0),
            "decks": count("SELECT COUNT(*) FROM decks"),
            "matches": count("SELECT COUNT(*) FROM matches"),
            "imports": count("SELECT COUNT(*) FROM imports"),
            "catalog_cards": count("SELECT COUNT(*) FROM card_catalog"),
            "grp_map_entries": count("SELECT COUNT(*) FROM grp_map"),
            "routes": ROUTE_COUNT,
            "ui_assets": port_ui::asset_count() + CrateAssets::iter().count(),
            "fixture_log_sha256": sha256_hex(FIXTURE_LOG.as_bytes()),
            "fixture_map_sha256": sha256_hex(FIXTURE_MAP.as_bytes()),
            "fixture_catalog_sha256": sha256_hex(FIXTURE_CATALOG.as_bytes()),
            "network": "disabled"
        }),
    ))
}

async fn http_provenance(State(state): State<AppState>) -> Response {
    match provenance_value(&state.data_dir) {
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

async fn http_collection(State(state): State<AppState>) -> Response {
    let result = (|| -> Result<Value> {
        let conn = state.db.lock().map_err(|e| anyhow!(e.to_string()))?;
        collection_value(&conn)
    })();
    match result {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => json_status(
            StatusCode::INTERNAL_SERVER_ERROR,
            error_json(500, "internal_error", &e.to_string()),
        ),
    }
}

async fn http_wildcards(State(state): State<AppState>) -> Response {
    let result = (|| -> Result<Value> {
        let conn = state.db.lock().map_err(|e| anyhow!(e.to_string()))?;
        wildcards_value(&conn)
    })();
    match result {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => json_status(
            StatusCode::INTERNAL_SERVER_ERROR,
            error_json(500, "internal_error", &e.to_string()),
        ),
    }
}

async fn http_boosters(State(state): State<AppState>) -> Response {
    let result = (|| -> Result<Value> {
        let conn = state.db.lock().map_err(|e| anyhow!(e.to_string()))?;
        boosters_value(&conn)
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

async fn http_deck(State(state): State<AppState>, AxPath(id): AxPath<String>) -> Response {
    let result = (|| -> Result<Value> {
        let conn = state.db.lock().map_err(|e| anyhow!(e.to_string()))?;
        let deck = load_deck_by_id(&conn, &id)?
            .ok_or_else(|| anyhow!("not_found: deck `{id}` not found"))?;
        deck_detail_value(&conn, &deck)
    })();
    match result {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => {
            let api = map_anyhow_error(e);
            api_response(Err(api))
        }
    }
}

async fn http_matches(State(state): State<AppState>) -> Response {
    let result = (|| -> Result<Value> {
        let conn = state.db.lock().map_err(|e| anyhow!(e.to_string()))?;
        matches_value(&conn)
    })();
    match result {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => json_status(
            StatusCode::INTERNAL_SERVER_ERROR,
            error_json(500, "internal_error", &e.to_string()),
        ),
    }
}

async fn http_catalog(State(state): State<AppState>) -> Response {
    let result = (|| -> Result<Value> {
        let conn = state.db.lock().map_err(|e| anyhow!(e.to_string()))?;
        catalog_value(&conn)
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
        snapshot_value(&conn)
    })();
    match result {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => json_status(
            StatusCode::INTERNAL_SERVER_ERROR,
            error_json(500, "internal_error", &e.to_string()),
        ),
    }
}

async fn http_fixture_log() -> Response {
    bytes_response("text/plain; charset=utf-8", FIXTURE_LOG.as_bytes().to_vec())
}

fn parse_bool_param(value: &str) -> std::result::Result<bool, ApiError> {
    match value.trim().to_ascii_lowercase().as_str() {
        "" | "0" | "false" | "no" | "off" => Ok(false),
        "1" | "true" | "yes" | "on" => Ok(true),
        _ => Err(api_err(
            StatusCode::BAD_REQUEST,
            "bad_query",
            "`owned` must be true/false",
        )),
    }
}

async fn http_cards(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let result = (|| -> ApiResult {
        let q = params
            .get("q")
            .or_else(|| params.get("query"))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let owned = match params.get("owned") {
            Some(v) => parse_bool_param(v)?,
            None => false,
        };
        let rarity = params
            .get("rarity")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let set_code = params
            .get("set")
            .or_else(|| params.get("set_code"))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let limit = match params.get("limit").map(|s| s.trim()) {
            None | Some("") => None,
            Some(raw) => Some(raw.parse::<usize>().map_err(|_| {
                api_err(
                    StatusCode::BAD_REQUEST,
                    "bad_query",
                    &format!("limit `{raw}` must be a non-negative integer"),
                )
            })?),
        };
        let opts = SearchOptions {
            q,
            owned,
            rarity,
            set_code,
            limit,
        };
        let conn = state
            .db
            .lock()
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        search_value(&conn, &opts).map_err(map_anyhow_error)
    })();
    api_response(result)
}

async fn http_import_log(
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
            .get("log")
            .or_else(|| body.get("text"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| {
                api_err(
                    StatusCode::BAD_REQUEST,
                    "bad_request",
                    "`log` is required and must be non-empty",
                )
            })?;
        let source = body
            .get("source")
            .and_then(|v| v.as_str())
            .unwrap_or("api:import-log");
        let conn = state
            .db
            .lock()
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        if let Some(map_value) = body.get("grp_map") {
            let map_text = match map_value {
                Value::String(s) => s.clone(),
                Value::Object(_) => serde_json::to_string(map_value).map_err(|e| {
                    api_err(StatusCode::BAD_REQUEST, "bad_map", &format!("serialize grp_map: {e}"))
                })?,
                _ => {
                    return Err(api_err(
                        StatusCode::BAD_REQUEST,
                        "bad_map",
                        "`grp_map` must be an object or JSON string",
                    ))
                }
            };
            import_map_text(&conn, &state.data_dir, &map_text, "api:grp_map")
                .map_err(map_anyhow_error)?;
        }
        import_log_text(&conn, &state.data_dir, raw, source).map_err(map_anyhow_error)
    })();
    api_response(result)
}

async fn http_import_map(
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
        let map_value = body
            .get("map")
            .or_else(|| body.get("grp_map"))
            .or_else(|| body.get("text"))
            .ok_or_else(|| {
                api_err(
                    StatusCode::BAD_REQUEST,
                    "bad_request",
                    "`map` object or JSON text is required",
                )
            })?;
        let map_text = match map_value {
            Value::String(s) => s.clone(),
            Value::Object(_) => serde_json::to_string(map_value).map_err(|e| {
                api_err(StatusCode::BAD_REQUEST, "bad_map", &format!("serialize map: {e}"))
            })?,
            _ => {
                return Err(api_err(
                    StatusCode::BAD_REQUEST,
                    "bad_map",
                    "`map` must be an object or JSON string",
                ))
            }
        };
        let source = body
            .get("source")
            .and_then(|v| v.as_str())
            .unwrap_or("api:import_map");
        let conn = state
            .db
            .lock()
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        import_map_text(&conn, &state.data_dir, &map_text, source).map_err(map_anyhow_error)
    })();
    api_response(result)
}

async fn http_import_deck(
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
        let default_name = body
            .get("name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("Imported Deck");
        let source = body
            .get("source")
            .and_then(|v| v.as_str())
            .unwrap_or("api:import_deck");
        let raw = if let Some(text) = body.get("text").and_then(|v| v.as_str()) {
            text.to_string()
        } else if let Some(deck) = body.get("deck") {
            match deck {
                Value::String(s) => s.clone(),
                _ => serde_json::to_string(deck).map_err(|e| {
                    api_err(StatusCode::BAD_REQUEST, "bad_deck", &format!("serialize deck: {e}"))
                })?,
            }
        } else if body.get("main").is_some()
            || body.get("MainDeck").is_some()
            || body.get("CardsMain1").is_some()
        {
            serde_json::to_string(&body).map_err(|e| {
                api_err(StatusCode::BAD_REQUEST, "bad_deck", &format!("serialize deck: {e}"))
            })?
        } else {
            return Err(api_err(
                StatusCode::BAD_REQUEST,
                "bad_request",
                "`deck` or `text` is required",
            ));
        };
        let conn = state
            .db
            .lock()
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        import_deck_text(&conn, &state.data_dir, &raw, default_name, source).map_err(map_anyhow_error)
    })();
    api_response(result)
}

async fn http_deckbuild(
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
        let conn = state
            .db
            .lock()
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        let map = load_grp_map(&conn).map_err(map_anyhow_error)?;
        let catalog = load_catalog(&conn).map_err(map_anyhow_error)?;
        let spec = if let Some(deck_id) = body
            .get("deck_id")
            .or_else(|| body.get("deckId"))
            .and_then(|v| v.as_str())
        {
            let deck = load_deck_by_id(&conn, deck_id)
                .map_err(map_anyhow_error)?
                .ok_or_else(|| {
                    api_err(
                        StatusCode::NOT_FOUND,
                        "not_found",
                        &format!("not_found: deck `{deck_id}` not found"),
                    )
                })?;
            DeckSpec {
                id: Some(deck.id),
                name: deck.name,
                main: deck.main,
                sideboard: deck.sideboard,
            }
        } else {
            let raw = if let Some(deck) = body.get("deck") {
                match deck {
                    Value::String(s) => s.clone(),
                    _ => serde_json::to_string(deck).map_err(|e| {
                        api_err(StatusCode::BAD_REQUEST, "bad_deck", &format!("serialize deck: {e}"))
                    })?,
                }
            } else if let Some(text) = body.get("text").and_then(|v| v.as_str()) {
                text.to_string()
            } else if body.get("main").is_some()
                || body.get("MainDeck").is_some()
                || body.get("CardsMain1").is_some()
            {
                serde_json::to_string(&body).map_err(|e| {
                    api_err(StatusCode::BAD_REQUEST, "bad_deck", &format!("serialize deck: {e}"))
                })?
            } else {
                return Err(api_err(
                    StatusCode::BAD_REQUEST,
                    "bad_request",
                    "request must include `deck_id` or `deck`",
                ));
            };
            let raw_deck =
                parse_deck_input(&raw, "Deckbuild Deck").map_err(|e| {
                    api_err(
                        StatusCode::BAD_REQUEST,
                        if e.starts_with("bad_deck") { "bad_deck" } else { "bad_request" },
                        &e,
                    )
                })?;
            resolve_deck(raw_deck, &map, &catalog, "Deckbuild Deck").map_err(|e| {
                api_err(
                    StatusCode::BAD_REQUEST,
                    if e.starts_with("bad_deck") { "bad_deck" } else { "bad_request" },
                    &e,
                )
            })?
        };
        let collection = load_collection(&conn).map_err(map_anyhow_error)?;
        let wildcards = load_wildcards(&conn).map_err(map_anyhow_error)?;
        let result = build_deck(&spec, &collection, &map, &catalog, &wildcards);
        serde_json::to_value(result).map_err(|e| {
            api_err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal_error",
                &e.to_string(),
            )
        })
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

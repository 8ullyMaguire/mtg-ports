//! P46 — `port-p46-mtg-to-xmage` CLI, HTTP API and embedded UI.

use anyhow::{anyhow, bail, Context, Result};
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Parser as ClapParser, Subcommand};
use port_core::{health_payload, open_db, record_provenance, resolve_data_dir};
use port_p46_mtg_to_xmage as lib;
use port_p46_mtg_to_xmage::{
    card_count, convert_deck_to_xmage, db_config, export_state, fixture_decks, fixture_hashes,
    import_deck_payload, import_state_document, legacy_help_text, legacy_saved_pairs,
    legacy_start_message, load_config_file, load_decks, normalize_source, problematic_message,
    public_only_note, save_config_file, save_db_config, seed_fixture_decks, set_config_key,
    source_folder, upsert_deck, wrapper_templates, write_dck, LegacyConfig, MIGRATION_SQL,
    CONFIG_KEYS, SOURCES,
};
use rusqlite::Connection;
use rust_embed::RustEmbed;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path as FsPath, PathBuf};
use std::sync::{Arc, Mutex};

const ROUTE_COUNT: usize = 18;
const DEFAULT_HTTP_ADDR: &str = "127.0.0.1:18146";

#[derive(RustEmbed)]
#[folder = "assets/"]
struct OwnAssets;

#[derive(ClapParser)]
#[command(
    name = "port-p46-mtg-to-xmage",
    version,
    about = "Clean-room local-first MTG-To-XMage port (fetch/convert public decks to XMage .dck, serve)"
)]
struct Cli {
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,
    #[arg(long, global = true)]
    headless: bool,
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    #[arg(long, global = true)]
    import: Option<PathBuf>,
    #[arg(long, global = true)]
    export: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    Fetch {
        source: String,
        username: String,
        #[arg(short = 'o', long, alias = "output")]
        out: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    Run {
        #[arg(long)]
        moxfield: Option<String>,
        #[arg(long)]
        mtggoldfish: Option<String>,
        #[arg(long)]
        archidekt: Option<String>,
        #[arg(long)]
        tappedout: Option<String>,
        #[arg(short = 'o', long)]
        output: Option<PathBuf>,
        #[arg(short = 'v', action = clap::ArgAction::Count)]
        verbose: u8,
    },
    Decks {
        #[command(subcommand)]
        cmd: DecksCmd,
    },
    ImportDeck {
        source: String,
        username: String,
        deck_id: String,
        #[arg(long)]
        file: PathBuf,
        #[arg(long)]
        name: Option<String>,
        #[arg(short = 'o', long)]
        out: Option<PathBuf>,
    },
    Config {
        #[command(subcommand)]
        cmd: ConfigCmd,
    },
    Sources,
    HelpLegacy,
    InstallWrappers {
        #[arg(long)]
        dir: PathBuf,
        #[arg(long)]
        binary: Option<String>,
    },
    Provenance,
    Export {
        file: PathBuf,
    },
    Import {
        file: PathBuf,
    },
    Serve {
        #[arg(long, default_value = DEFAULT_HTTP_ADDR)]
        addr: String,
    },
}

#[derive(Subcommand)]
enum DecksCmd {
    List {
        #[arg(long)]
        source: Option<String>,
        #[arg(long)]
        username: Option<String>,
    },
    Get { id: i64 },
}

#[derive(Subcommand)]
enum ConfigCmd {
    List,
    Get { key: String },
    Set { key: String, value: String },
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

/// Rewrite upstream-style single-dash options (`-moxfield`, `-archidekt`, …)
/// into the `--` long form clap understands, and route them to `run`.
fn preprocess_args() -> Vec<std::ffi::OsString> {
    let legacy_flags = ["-moxfield", "-mtggoldfish", "-archidekt", "-tappedout"];
    let known = [
        "fetch", "run", "decks", "import-deck", "config", "sources", "help-legacy",
        "install-wrappers", "provenance", "export", "import", "serve", "help",
    ];
    let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    let bin = args[0].clone();
    let rest: Vec<String> = args
        .into_iter()
        .skip(1)
        .map(|a| a.to_string_lossy().to_string())
        .collect();
    let subcommand = rest.iter().find(|s| known.contains(&s.as_str())).cloned();
    let has_subcommand = subcommand.is_some();
    let is_fetch = subcommand.as_deref() == Some("fetch");

    // Upstream `program.py --help` always prints the legacy argparse help.
    if !has_subcommand && rest.iter().any(|s| s == "-h" || s == "--help") {
        return vec![bin, "help-legacy".into()];
    }

    let mut rewritten: Vec<std::ffi::OsString> = vec![bin];
    let mut sees_legacy = false;
    for s in rest {
        if legacy_flags.contains(&s.as_str()) {
            sees_legacy = true;
            rewritten.push(format!("--{}", &s[1..]).into());
        } else if s == "-o" {
            sees_legacy = true;
            rewritten.push(if is_fetch { "--out".into() } else { "--output".into() });
        } else {
            if s == "-v" || s == "-vv" {
                sees_legacy = true;
            }
            rewritten.push(s.into());
        }
    }
    if sees_legacy && !has_subcommand {
        rewritten.insert(1, "run".into());
    } else if !sees_legacy && !has_subcommand {
        // First bare token (a path or unknown word) implies `fetch`; with no
        // bare token the legacy no-flag mode runs the saved config usernames.
        let mut i = 1usize;
        while i < rewritten.len() {
            let s = rewritten[i].to_string_lossy().to_string();
            if matches!(s.as_str(), "--data-dir" | "--config" | "--import" | "--export") {
                i += 2;
                continue;
            }
            if s.starts_with('-') {
                i += 1;
                continue;
            }
            rewritten.insert(i, "fetch".into());
            break;
        }
    }
    rewritten
}

// ---------------------------------------------------------------------------
// Config paths and DB helpers
// ---------------------------------------------------------------------------

fn config_path(cli: Option<&FsPath>, data_dir: &FsPath) -> PathBuf {
    match cli {
        Some(p) => p.to_path_buf(),
        None => data_dir.join("config.json"),
    }
}

fn sync_config_file(conn: &Connection, path: &FsPath) -> Result<LegacyConfig> {
    let cfg = db_config(conn)?;
    save_config_file(path, &cfg)?;
    Ok(cfg)
}

fn output_dir_for(cli_out: Option<&FsPath>, cfg: &LegacyConfig, data_dir: &FsPath) -> PathBuf {
    if let Some(p) = cli_out {
        return p.to_path_buf();
    }
    if !cfg.folder.trim().is_empty() {
        return PathBuf::from(cfg.folder.trim());
    }
    data_dir.join("decks")
}

fn fetch_into(
    conn: &Connection,
    data_dir: &FsPath,
    out_root: &FsPath,
    source_raw: &str,
    username: &str,
) -> Result<Value> {
    let source = normalize_source(source_raw)?;
    if username.trim().is_empty() {
        bail!("bad_request: username must not be empty");
    }
    let decks = fixture_decks(source, username)?;
    if decks.is_empty() {
        let note = public_only_note(source).unwrap_or("Only public decks are searchable");
        bail!("not_found: no public decks for \"{username}\" on {source} ({note})");
    }
    let mut results = Vec::new();
    for deck in &decks {
        let written = write_dck(out_root, deck)?;
        upsert_deck(conn, deck, &written.content, &format!("fixture:{source}/{username}"))?;
        let sha = port_core::sha256_hex(written.content.as_bytes());
        record_provenance(
            data_dir,
            &format!("fixture:{source}/{username}/{}", deck.deck_id),
            &sha,
            written.bytes,
        )?;
        let conv = convert_deck_to_xmage(deck);
        results.push(json!({
            "deck_id": deck.deck_id,
            "name": deck.name,
            "format": deck.format,
            "public_url": deck.public_url,
            "path": written.path.display().to_string(),
            "cards": card_count(deck),
            "problematic": conv.problematic,
            "dck_sha256": sha,
            "bytes": written.bytes
        }));
    }
    // saved username for repeat runs (legacy config.json semantics)
    set_config_key(conn, source, username)?;
    let manifest_sha = port_core::sha256_hex(results_sha_material(&results).as_bytes());
    Ok(json!({
        "schema": "p46-fetch-v1",
        "source": source,
        "username": username,
        "public_only_note": public_only_note(source),
        "out_dir": out_root.display().to_string(),
        "count": results.len(),
        "cards": results.iter().filter_map(|d| d["cards"].as_u64()).sum::<u64>(),
        "problematic": results.iter().map(|d| d["problematic"].as_array().map(|a| a.len()).unwrap_or(0)).sum::<usize>(),
        "manifest_sha256": manifest_sha,
        "decks": results,
        "attribution": lib::ATTRIBUTION
    }))
}

fn results_sha_material(results: &[Value]) -> String {
    results
        .iter()
        .map(|d| format!("{}:{}", d["deck_id"].as_str().unwrap_or(""), d["dck_sha256"].as_str().unwrap_or("")))
        .collect::<Vec<_>>()
        .join("\n")
}

fn decks_value(conn: &Connection, source: Option<&str>, username: Option<&str>) -> Result<Value> {
    let rows = load_decks(conn, source, username)?;
    let decks: Vec<Value> = rows
        .into_iter()
        .map(|d| json!(d))
        .collect();
    Ok(json!({"count": decks.len(), "decks": decks}))
}

fn sources_value() -> Value {
    let sources: Vec<Value> = SOURCES
        .iter()
        .map(|s| {
            json!({
                "id": s,
                "label": match *s {
                    "moxfield" => "Moxfield",
                    "mtggoldfish" => "MTG Goldfish",
                    "archidekt" => "Archidekt",
                    "tappedout" => "TappedOut",
                    other => other,
                },
                "public_only_note": public_only_note(s),
                "output_folder": source_folder(s),
                "network_fetch": false,
                "mode": "fixture-or-user-payload"
            })
        })
        .collect();
    json!({"count": sources.len(), "sources": sources})
}

fn provenance_value(data_dir: &FsPath) -> Result<Value> {
    let path = data_dir.join("provenance.jsonl");
    let mut entries = Vec::new();
    if path.exists() {
        for line in fs::read_to_string(&path)?.lines() {
            if let Ok(v) = serde_json::from_str::<Value>(line) {
                entries.push(v);
            }
        }
    }
    Ok(json!({
        "count": entries.len(),
        "entries": entries,
        "attribution": lib::ATTRIBUTION,
        "fixture_hashes": fixture_hashes().iter().map(|(n, s, b)| json!({"name": n, "sha256": s, "bytes": b})).collect::<Vec<_>>()
    }))
}

fn imports_value(conn: &Connection) -> Result<Value> {
    let mut stmt = conn.prepare(
        "SELECT id, source, kind, ref, sha256, bytes, deck_count, card_count, imported_at FROM imports ORDER BY id DESC LIMIT 50",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(json!({
            "id": r.get::<_, i64>(0)?,
            "source": r.get::<_, String>(1)?,
            "kind": r.get::<_, String>(2)?,
            "ref": r.get::<_, Option<String>>(3)?,
            "sha256": r.get::<_, String>(4)?,
            "bytes": r.get::<_, i64>(5)?,
            "deck_count": r.get::<_, i64>(6)?,
            "card_count": r.get::<_, i64>(7)?,
            "imported_at": r.get::<_, String>(8)?
        }))
    })?;
    let mut entries = Vec::new();
    for row in rows {
        entries.push(row?);
    }
    Ok(json!({"count": entries.len(), "imports": entries}))
}

// ---------------------------------------------------------------------------
// CLI dispatch
// ---------------------------------------------------------------------------

fn run() -> Result<()> {
    let cli = Cli::parse_from(preprocess_args());
    let data_dir = resolve_data_dir(lib::PORT_ID, cli.data_dir.as_deref())?;
    let conn = open_db(&data_dir, &[("0001_init", MIGRATION_SQL)])?;
    seed_fixture_decks(&conn, &data_dir)?;
    let cfg_path = config_path(cli.config.as_deref(), &data_dir);
    if !cfg_path.exists() {
        let cfg = db_config(&conn)?;
        save_config_file(&cfg_path, &cfg)?;
    } else {
        // A user-edited legacy config.json wins over the DB copy on open.
        let file_cfg = load_config_file(&cfg_path)?;
        save_db_config(&conn, &file_cfg)?;
    }

    if let Some(import) = &cli.import {
        let raw = fs::read_to_string(import)?;
        print_json(&import_state_document(&conn, &data_dir, &raw, &format!("cli:import:{}", import.display()))?);
        return Ok(());
    }
    if let Some(export) = &cli.export {
        let state = export_state(&conn)?;
        fs::write(export, serde_json::to_string_pretty(&state)?)?;
        print_json(&json!({"exported": true, "path": export.display().to_string(), "decks": state["count"]}));
        return Ok(());
    }

    match cli.command.unwrap_or(Command::Run {
        moxfield: None,
        mtggoldfish: None,
        archidekt: None,
        tappedout: None,
        output: None,
        verbose: 0,
    }) {
        Command::Fetch { source, username, out, json: as_json } => {
            let cfg = db_config(&conn)?;
            let out_root = output_dir_for(out.as_deref(), &cfg, &data_dir);
            let result = fetch_into(&conn, &data_dir, &out_root, &source, &username)?;
            sync_config_file(&conn, &cfg_path)?;
            if as_json {
                print_json(&result);
            } else {
                println!(
                    "{}: {} decks, {} cards -> {}",
                    result["source"].as_str().unwrap_or(""),
                    result["count"],
                    result["cards"],
                    result["out_dir"].as_str().unwrap_or("")
                );
                for d in result["decks"].as_array().cloned().unwrap_or_default() {
                    println!("  {} [{}] {} cards -> {}", d["name"].as_str().unwrap_or(""), d["format"].as_str().unwrap_or(""), d["cards"], d["path"].as_str().unwrap_or(""));
                    if let Some(list) = d["problematic"].as_array() {
                        if !list.is_empty() {
                            println!("{}", problematic_message(list.len()));
                        }
                    }
                }
            }
        }
        Command::Run { moxfield, mtggoldfish, archidekt, tappedout, output, verbose } => {
            let mut pairs: Vec<(&str, String)> = Vec::new();
            for (src, val) in [
                ("moxfield", moxfield),
                ("mtggoldfish", mtggoldfish),
                ("archidekt", archidekt),
                ("tappedout", tappedout),
            ] {
                if let Some(u) = val {
                    pairs.push((src, u));
                }
            }
            if pairs.is_empty() {
                // No flags: reuse the usernames saved in config.json, matching
                // `python program.py` and the .bat/.desktop shortcuts.
                let saved = db_config(&conn)?;
                for (src, username) in legacy_saved_pairs(&saved) {
                    pairs.push((src, username));
                }
                if pairs.is_empty() {
                    print!("{}", legacy_help_text("port-p46-mtg-to-xmage"));
                    return Ok(());
                }
            }
            let cfg = db_config(&conn)?;
            let out_root = output_dir_for(output.as_deref(), &cfg, &data_dir);
            let mut all = Vec::new();
            for (src, username) in pairs {
                println!("{}", legacy_start_message(src, &username));
                let result = fetch_into(&conn, &data_dir, &out_root, src, &username)?;
                let decks = result["decks"].as_array().cloned().unwrap_or_default();
                if verbose > 0 {
                    for d in &decks {
                        println!("  saved {} ({})", d["path"].as_str().unwrap_or(""), d["cards"]);
                        if verbose > 1 {
                            println!("    {}", d["public_url"].as_str().unwrap_or(""));
                        }
                    }
                }
                for d in &decks {
                    if let Some(list) = d["problematic"].as_array() {
                        if !list.is_empty() {
                            println!("{}", problematic_message(list.len()));
                        }
                    }
                }
                println!(
                    "  {}: {} decks converted",
                    result["source"].as_str().unwrap_or(""),
                    result["count"]
                );
                all.push(result);
            }
            sync_config_file(&conn, &cfg_path)?;
            let _ = all;
        }
        Command::Decks { cmd } => match cmd {
            DecksCmd::List { source, username } => {
                let source = match source {
                    Some(s) => Some(normalize_source(&s)?.to_string()),
                    None => None,
                };
                print_json(&decks_value(&conn, source.as_deref(), username.as_deref())?);
            }
            DecksCmd::Get { id } => {
                let rows = load_decks(&conn, None, None)?;
                match rows.into_iter().find(|d| d.id == id) {
                    Some(d) => print_json(&json!(d)),
                    None => bail!("not_found: deck {id} does not exist"),
                }
            }
        },
        Command::ImportDeck { source, username, deck_id, file, name, out } => {
            let raw = if file.as_os_str() == "-" {
                use std::io::Read;
                let mut s = String::new();
                std::io::stdin().read_to_string(&mut s)?;
                s
            } else {
                fs::read_to_string(&file).with_context(|| format!("read {}", file.display()))?
            };
            let imported = import_deck_payload(
                &conn,
                &data_dir,
                &source,
                &username,
                &deck_id,
                &raw,
                name.as_deref(),
                &format!("import:{}", file.display()),
            )?;
            let cfg = db_config(&conn)?;
            let out_root = output_dir_for(out.as_deref(), &cfg, &data_dir);
            let written = write_dck(&out_root, &imported.deck)?;
            let mut summary = imported.summary.clone();
            summary["path"] = json!(written.path.display().to_string());
            print_json(&summary);
        }
        Command::Config { cmd } => match cmd {
            ConfigCmd::List => {
                let cfg = sync_config_file(&conn, &cfg_path)?;
                print_json(&json!({
                    "config": serde_json::to_value(&cfg)?,
                    "file": cfg_path.display().to_string(),
                    "keys": CONFIG_KEYS
                }));
            }
            ConfigCmd::Get { key } => {
                let cfg = db_config(&conn)?;
                let value = match key.as_str() {
                    "folder" => cfg.folder,
                    "moxfield" => cfg.moxfield,
                    "mtggoldfish" => cfg.mtggoldfish,
                    "archidekt" => cfg.archidekt,
                    "tappedout" => cfg.tappedout,
                    other => bail!("bad_config: unknown key \"{other}\" (expected one of {})", CONFIG_KEYS.join(", ")),
                };
                println!("{value}");
            }
            ConfigCmd::Set { key, value } => {
                let result = set_config_key(&conn, &key, &value)?;
                sync_config_file(&conn, &cfg_path)?;
                print_json(&result);
            }
        },
        Command::Sources => {
            print_json(&sources_value());
        }
        Command::HelpLegacy => {
            print!("{}", legacy_help_text("port-p46-mtg-to-xmage"));
        }
        Command::InstallWrappers { dir, binary } => {
            let binary = binary.unwrap_or_else(|| "port-p46-mtg-to-xmage".to_string());
            let (desktop, bat) = wrapper_templates(&binary);
            fs::create_dir_all(&dir)?;
            let desktop_path = dir.join("download-decks.desktop");
            let bat_path = dir.join("download-decks.bat");
            fs::write(&desktop_path, desktop)?;
            fs::write(&bat_path, bat)?;
            print_json(&json!({
                "written": true,
                "desktop": desktop_path.display().to_string(),
                "batch": bat_path.display().to_string()
            }));
        }
        Command::Provenance => {
            print_json(&provenance_value(&data_dir)?);
        }
        Command::Export { file } => {
            let state = export_state(&conn)?;
            fs::write(&file, serde_json::to_string_pretty(&state)?)?;
            print_json(&json!({"exported": true, "path": file.display().to_string(), "decks": state["count"]}));
        }
        Command::Import { file } => {
            let raw = fs::read_to_string(&file)?;
            print_json(&import_state_document(&conn, &data_dir, &raw, &format!("cli:import:{}", file.display()))?);
        }
        Command::Serve { addr } => {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()?;
            rt.block_on(serve(addr, conn, data_dir, cfg_path))?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// HTTP
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct AppState {
    db: Arc<Mutex<Connection>>,
    data_dir: Arc<PathBuf>,
    config_path: Arc<PathBuf>,
}

fn error_json(code: u16, error: &str, detail: &str) -> Value {
    json!({"error": error, "code": code, "detail": detail})
}

fn json_status(status: StatusCode, body: Value) -> Response {
    (status, Json(body)).into_response()
}

fn error_response(err: anyhow::Error) -> Response {
    let msg = format!("{err:#}");
    let trimmed = msg.trim();
    let (code, status) = if trimmed.starts_with("not_found") || trimmed.contains("does not exist") {
        let code = trimmed.split(':').next().unwrap_or("not_found").trim();
        let code = if code.is_empty() || code.contains(' ') { "not_found" } else { code };
        (code.to_string(), StatusCode::NOT_FOUND)
    } else if trimmed.starts_with("bad_") || trimmed.contains("is not valid") || trimmed.contains("must be") || trimmed.contains("invalid") {
        let prefix = trimmed.split(':').next().unwrap_or("").trim();
        let code = if prefix.starts_with("bad_") && !prefix.contains(' ') {
            prefix.to_string()
        } else {
            "bad_request".to_string()
        };
        (code, StatusCode::BAD_REQUEST)
    } else {
        ("error".to_string(), StatusCode::INTERNAL_SERVER_ERROR)
    };
    let strip = format!("{code}:");
    let detail = trimmed
        .strip_prefix(&strip)
        .map(str::trim)
        .unwrap_or(trimmed);
    json_status(status, error_json(status.as_u16(), &code, detail))
}

fn api_response(result: Result<Value>) -> Response {
    match result {
        Ok(v) => (StatusCode::OK, Json(v)).into_response(),
        Err(e) => error_response(e),
    }
}

fn mime_for(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "application/javascript; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn body_text(status: StatusCode, content_type: &str, body: String) -> Response {
    (
        status,
        [(header::CONTENT_TYPE, content_type.to_string())],
        body,
    )
        .into_response()
}

fn count_table(conn: &Connection, table: &str) -> i64 {
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap_or(0)
}

async fn http_healthz(State(state): State<AppState>) -> Json<Value> {
    let guard = state.db.lock().ok();
    let (decks, imports, config_rows) = match guard {
        Some(conn) => (
            count_table(&conn, "decks"),
            count_table(&conn, "imports"),
            count_table(&conn, "config"),
        ),
        None => (0, 0, 0),
    };
    Json(health_payload(
        lib::PORT_ID,
        json!({
            "decks": decks,
            "imports": imports,
            "config_keys": config_rows,
            "routes": ROUTE_COUNT,
            "ui_assets": OwnAssets::iter().count(),
            "shared_ui_assets": port_ui::asset_count(),
            "fixture_count": fixture_hashes().len(),
            "fixture_hashes": fixture_hashes().iter().map(|(n, s, b)| json!({"name": n, "sha256": s, "bytes": b})).collect::<Vec<_>>()
        }),
    ))
}

async fn http_ui_root() -> Response {
    match OwnAssets::get("index.html") {
        Some(asset) => body_text(
            StatusCode::OK,
            "text/html; charset=utf-8",
            String::from_utf8_lossy(&asset.data).to_string(),
        ),
        None => body_text(StatusCode::NOT_FOUND, "text/plain", "UI not embedded".into()),
    }
}

fn own_asset_response(path: &str) -> Response {
    match OwnAssets::get(path) {
        Some(asset) => body_text(
            StatusCode::OK,
            mime_for(path),
            String::from_utf8_lossy(&asset.data).to_string(),
        ),
        None => error_response(anyhow!("not_found: asset {path}")),
    }
}

async fn http_app_js() -> Response {
    own_asset_response("app.js")
}

async fn http_style_css() -> Response {
    own_asset_response("style.css")
}

async fn http_own_asset(AxPath(path): AxPath<String>) -> Response {
    let clean = path.trim_start_matches('/');
    if OwnAssets::get(clean).is_some() {
        own_asset_response(clean)
    } else if let Some((mime, bytes)) = port_ui::get(clean) {
        body_text(
            StatusCode::OK,
            &mime,
            String::from_utf8_lossy(&bytes).to_string(),
        )
    } else {
        error_response(anyhow!("not_found: asset {clean}"))
    }
}

async fn http_status(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let cfg = db_config(&conn)?;
        Ok(json!({
            "port": lib::PORT_ID,
            "version": lib::APP_VERSION,
            "runtime": "rust-single-binary",
            "counts": {
                "decks": count_table(&conn, "decks"),
                "imports": count_table(&conn, "imports")
            },
            "config": serde_json::to_value(&cfg)?,
            "sources": SOURCES,
            "fixture_count": fixture_hashes().len(),
            "attribution": lib::ATTRIBUTION
        }))
    })())
}

async fn http_sources() -> Json<Value> {
    Json(sources_value())
}

async fn http_fetch(State(state): State<AppState>, body: String) -> Response {
    api_response((|| {
        let doc: Value = serde_json::from_str(&body)
            .map_err(|e| anyhow!("bad_request: invalid JSON body: {e}"))?;
        let source = doc
            .get("source")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("bad_request: fetch requires \"source\" and \"username\""))?;
        let username = doc
            .get("username")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("bad_request: fetch requires \"source\" and \"username\""))?;
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let cfg = db_config(&conn)?;
        let out_root = output_dir_for(None, &cfg, &state.data_dir);
        let result = fetch_into(&conn, &state.data_dir, &out_root, source, username)?;
        sync_config_file(&conn, &state.config_path)?;
        Ok(result)
    })())
}

async fn http_import_deck(State(state): State<AppState>, body: String) -> Response {
    api_response((|| {
        let doc: Value = serde_json::from_str(&body)
            .map_err(|e| anyhow!("bad_request: invalid JSON body: {e}"))?;
        let source = doc
            .get("source")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("bad_request: import-deck requires source, username, deck_id and payload"))?;
        let username = doc
            .get("username")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("bad_request: import-deck requires source, username, deck_id and payload"))?;
        let deck_id = doc
            .get("deck_id")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("bad_request: import-deck requires source, username, deck_id and payload"))?;
        let payload = doc
            .get("payload")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("bad_request: import-deck requires source, username, deck_id and payload"))?;
        if payload.trim().is_empty() {
            bail!("bad_request: payload must not be empty");
        }
        let name = doc.get("name").and_then(Value::as_str);
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let imported = import_deck_payload(
            &conn,
            &state.data_dir,
            source,
            username,
            deck_id,
            payload,
            name,
            "http:import-deck",
        )?;
        let cfg = db_config(&conn)?;
        let out_root = output_dir_for(None, &cfg, &state.data_dir);
        let written = write_dck(&out_root, &imported.deck)?;
        let mut summary = imported.summary.clone();
        summary["path"] = json!(written.path.display().to_string());
        Ok(summary)
    })())
}

async fn http_decks(State(state): State<AppState>, Query(query): Query<std::collections::HashMap<String, String>>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let source = match query.get("source") {
            Some(s) => Some(normalize_source(s)?.to_string()),
            None => None,
        };
        let username = query.get("username").map(|s| s.as_str());
        decks_value(&conn, source.as_deref(), username)
    })())
}

async fn http_deck_get(State(state): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let rows = load_decks(&conn, None, None)?;
        match rows.into_iter().find(|d| d.id == id) {
            Some(d) => Ok(json!(d)),
            None => bail!("not_found: deck {id} does not exist"),
        }
    })())
}

async fn http_config(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let cfg = db_config(&conn)?;
        Ok(json!({
            "config": serde_json::to_value(&cfg)?,
            "file": state.config_path.display().to_string(),
            "keys": CONFIG_KEYS
        }))
    })())
}

async fn http_config_set(State(state): State<AppState>, body: String) -> Response {
    api_response((|| {
        let doc: Value = serde_json::from_str(&body)
            .map_err(|e| anyhow!("bad_request: invalid JSON body: {e}"))?;
        let key = doc
            .get("key")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("bad_request: requires key and value"))?;
        let value = doc
            .get("value")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("bad_request: requires key and value"))?;
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let result = set_config_key(&conn, key, value)?;
        sync_config_file(&conn, &state.config_path)?;
        Ok(result)
    })())
}

async fn http_provenance(State(state): State<AppState>) -> Response {
    api_response(provenance_value(&state.data_dir))
}

async fn http_imports(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        imports_value(&conn)
    })())
}

async fn http_export(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        export_state(&conn)
    })())
}

async fn http_import_state(State(state): State<AppState>, body: String) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        import_state_document(&conn, &state.data_dir, &body, "http:import")
    })())
}

async fn http_help() -> Json<Value> {
    Json(json!({"help": legacy_help_text("port-p46-mtg-to-xmage"), "options": ["-moxfield", "-mtggoldfish", "-archidekt", "-tappedout", "-o", "-v", "-vv"]}))
}

async fn http_fallback() -> Response {
    error_response(anyhow!("not_found: route not found"))
}

fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(http_healthz))
        .route("/", get(http_ui_root))
        .route("/app.js", get(http_app_js))
        .route("/style.css", get(http_style_css))
        .route("/assets/{*path}", get(http_own_asset))
        .route("/api/status", get(http_status))
        .route("/api/sources", get(http_sources))
        .route("/api/fetch", post(http_fetch))
        .route("/api/import-deck", post(http_import_deck))
        .route("/api/decks", get(http_decks))
        .route("/api/decks/{id}", get(http_deck_get))
        .route("/api/config", get(http_config))
        .route("/api/config/set", post(http_config_set))
        .route("/api/provenance", get(http_provenance))
        .route("/api/imports", get(http_imports))
        .route("/api/export", get(http_export))
        .route("/api/import", post(http_import_state))
        .route("/api/help", get(http_help))
        .fallback(http_fallback)
        .with_state(state)
}

async fn serve(addr: String, conn: Connection, data_dir: PathBuf, config_path: PathBuf) -> Result<()> {
    let state = AppState {
        db: Arc::new(Mutex::new(conn)),
        data_dir: Arc::new(data_dir),
        config_path: Arc::new(config_path),
    };
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .with_context(|| format!("bind {addr}"))?;
    eprintln!("{} listening on http://{addr}", lib::PORT_ID);
    axum::serve(listener, build_router(state)).await?;
    Ok(())
}

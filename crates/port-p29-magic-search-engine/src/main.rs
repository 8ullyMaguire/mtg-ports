//! P29 — clean-room magic-search-engine (mtg.wtf) parity port binary.

use anyhow::{anyhow, bail, Context, Result};
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Parser as ClapParser, Subcommand};
use port_core::{health_payload, open_db, resolve_data_dir, sha256_hex};
use port_p29_magic_search_engine::*;
use rusqlite::Connection;
use rust_embed::RustEmbed;
use serde::Deserialize;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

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
    name = "port-p29-magic-search-engine",
    version,
    disable_help_subcommand = true,
    about = "Local clean-room magic-search-engine (mtg.wtf) parity port (CLI + HTTP + UI)"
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

#[derive(Subcommand)]
enum Command {
    Serve {
        #[arg(long, default_value = "127.0.0.1:18129")]
        addr: String,
    },
    Status,
    #[command(alias = "find-cards", alias = "find_cards", alias = "search")]
    Find {
        #[arg(long, short = 'v')]
        verbose: bool,
        #[arg(long)]
        checklist: bool,
        #[arg(long)]
        json: bool,
        #[arg(required = true, num_args = 1..)]
        query: Vec<String>,
    },
    Card {
        #[arg(long)]
        set: String,
        #[arg(long)]
        number: String,
        #[arg(long)]
        json: bool,
    },
    Sets,
    Set {
        code: String,
        #[arg(long)]
        json: bool,
    },
    Formats,
    Format {
        name: String,
        #[arg(long)]
        json: bool,
    },
    Random {
        #[arg(long)]
        seed: Option<u64>,
        #[arg(long)]
        json: bool,
    },
    Autocomplete {
        query: String,
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
    Fts {
        query: String,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    Help {
        topic: Option<String>,
    },
    Provenance,
    Export {
        file: PathBuf,
    },
    Import {
        file: PathBuf,
        #[arg(long)]
        version: Option<String>,
        #[arg(long)]
        source: Option<String>,
    },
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

fn find_hits(conn: &Connection, q: &str, seed: u64) -> Result<SearchOutcome> {
    let parsed = parse_query(q).map_err(|e| anyhow!("bad_query: {e}"))?;
    execute_search(conn, &parsed, seed)
}

fn card_human(card: &Card, selected: &Printing, detail: &Value) -> String {
    let mut s = String::new();
    s.push_str(&format!("{}\n", card.name));
    if !card.mana_cost.is_empty() {
        s.push_str(&format!("Mana cost: {}\n", card.mana_cost));
    }
    s.push_str(&format!("Type: {}\n", card.type_line));
    if let (Some(p), Some(t)) = (&card.power, &card.toughness) {
        s.push_str(&format!("Power/Toughness: {p}/{t}\n"));
    }
    if let Some(l) = &card.loyalty {
        s.push_str(&format!("Loyalty: {l}\n"));
    }
    if !card.oracle_text.is_empty() {
        s.push_str(&format!("Text: {}\n", card.oracle_text.replace('\n', " / ")));
    }
    if !card.flavor_text.is_empty() {
        s.push_str(&format!("Flavor: {}\n", card.flavor_text));
    }
    s.push_str(&format!(
        "Selected printing: {} #{} ({}) artist {}\n",
        selected.set, selected.collector_number, selected.rarity, selected.artist
    ));
    s.push_str(&format!(
        "Prices: usd={} foil={} eur={} tix={}\n",
        selected.price_usd.as_deref().unwrap_or("-"),
        selected.price_usd_foil.as_deref().unwrap_or("-"),
        selected.price_eur.as_deref().unwrap_or("-"),
        selected.price_tix.as_deref().unwrap_or("-")
    ));
    if let Some(printings) = detail["printings"].as_array() {
        s.push_str(&format!("Printings ({}):\n", printings.len()));
        for p in printings {
            s.push_str(&format!(
                "  {} #{} {} usd={} path={}\n",
                p["set"].as_str().unwrap_or(""),
                p["collector_number"].as_str().unwrap_or(""),
                p["rarity"].as_str().unwrap_or(""),
                p["prices"]["usd"].as_str().unwrap_or("-"),
                p["card_path"].as_str().unwrap_or("")
            ));
        }
    }
    if let Some(legals) = detail["legalities"].as_object() {
        s.push_str("Legalties:\n");
        for (k, v) in legals {
            s.push_str(&format!("  {k}: {}\n", v.as_str().unwrap_or("")));
        }
    }
    if !card.rulings.is_empty() {
        s.push_str("Rulings:\n");
        for r in &card.rulings {
            s.push_str(&format!("  {}: {}\n", r.date, r.text));
        }
    }
    s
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
        let summary = import_any(&conn, &data_dir, &raw, &source, None)?;
        global_import = Some(serde_json::to_value(&summary)?);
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
        print_json(&status_value(&conn, &data_dir)?);
        return Ok(());
    }

    match command.unwrap() {
        Command::Serve { addr } => {
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(serve(addr, conn, data_dir))?;
            Ok(())
        }
        Command::Status => {
            print_json(&status_value(&conn, &data_dir)?);
            Ok(())
        }
        Command::Find {
            verbose,
            checklist,
            json,
            query,
        } => {
            let q = query.join(" ");
            let outcome = find_hits(&conn, &q, 0)?;
            if json {
                let cards: Vec<Value> = outcome
                    .hits
                    .iter()
                    .map(|h| upstream_card_json(&h.card, &h.printing))
                    .collect();
                print_json(&json!({"query": q, "total": cards.len(), "cards": cards}));
            } else if checklist {
                for h in &outcome.hits {
                    for p in &h.printings {
                        println!("{}\t{}\t{}", p.set.to_uppercase(), p.collector_number, h.card.name);
                    }
                }
            } else if verbose {
                for (idx, h) in outcome.hits.iter().enumerate() {
                    let sets: Vec<String> = h
                        .card
                        .printings
                        .iter()
                        .map(|p| {
                            let mark = if h.printings.iter().any(|m| m.set == p.set && m.collector_number == p.collector_number) {
                                "+"
                            } else {
                                "-"
                            };
                            format!("{}{}", mark, p.set.to_lowercase())
                        })
                        .collect();
                    if !h.card.mana_cost.is_empty() {
                        println!("{} {}", h.card.name, h.card.mana_cost);
                    } else {
                        println!("{}", h.card.name);
                    }
                    println!("[{}]", sets.join(" "));
                    println!("{}", h.card.type_line);
                    if !h.card.oracle_text.is_empty() {
                        println!("{}", h.card.oracle_text);
                    }
                    if let (Some(p), Some(t)) = (&h.card.power, &h.card.toughness) {
                        println!("{}/{}", p, t);
                    }
                    if let Some(l) = &h.card.loyalty {
                        println!("Loyalty: {l}");
                    }
                    if idx + 1 != outcome.hits.len() {
                        println!();
                    }
                }
            } else {
                for h in &outcome.hits {
                    println!("{}", h.card.name);
                }
            }
            Ok(())
        }
        Command::Card { set, number, json } => {
            let Some((card, selected)) = lookup_printing(&conn, &set, &number)? else {
                bail!("not_found: card {set} {number} not found");
            };
            let sets = sets_map(&conn)?;
            let detail = card_detail_value(&card, &selected, &sets);
            if json {
                print_json(&detail);
            } else {
                print!("{}", card_human(&card, &selected, &detail));
            }
            Ok(())
        }
        Command::Sets => {
            let v = sets_value(&conn)?;
            for s in v["sets"].as_array().cloned().unwrap_or_default() {
                println!(
                    "{}\t{}\t{}\t{}\t{} cards",
                    s["code"].as_str().unwrap_or(""),
                    s["name"].as_str().unwrap_or(""),
                    s["released_at"].as_str().unwrap_or(""),
                    s["set_type"].as_str().unwrap_or(""),
                    s["card_count"]
                );
            }
            Ok(())
        }
        Command::Set { code, json } => {
            let Some(v) = set_detail_value(&conn, &code)? else {
                bail!("not_found: set {code} not found");
            };
            if json {
                print_json(&v);
            } else {
                println!("{} ({}) {} — {} cards", v["name"].as_str().unwrap_or(""), v["code"].as_str().unwrap_or(""), v["released_at"].as_str().unwrap_or(""), v["card_count"]);
                for c in v["cards"].as_array().cloned().unwrap_or_default() {
                    println!(
                        "{}\t{}\t{} {}",
                        c["collector_number"].as_str().unwrap_or(""),
                        c["name"].as_str().unwrap_or(""),
                        c["rarity"].as_str().unwrap_or(""),
                        c["mana_cost"].as_str().unwrap_or("")
                    );
                }
            }
            Ok(())
        }
        Command::Formats => {
            let v = formats_value(&conn)?;
            for f in v["formats"].as_array().cloned().unwrap_or_default() {
                println!(
                    "{}\t{}\tlegal={} banned={} restricted={}",
                    f["id"].as_str().unwrap_or(""),
                    f["name"].as_str().unwrap_or(""),
                    f["legal_count"],
                    f["banned_count"],
                    f["restricted_count"]
                );
            }
            Ok(())
        }
        Command::Format { name, json } => {
            let Some(v) = format_detail_value(&conn, &name)? else {
                bail!("not_found: format {name} not found");
            };
            if json {
                print_json(&v);
            } else {
                println!("{} ({})", v["name"].as_str().unwrap_or(""), v["id"].as_str().unwrap_or(""));
                println!("legal: {} banned: {} restricted: {}", v["legal_count"], v["banned_count"], v["restricted_count"]);
                for key in ["legal", "banned", "restricted"] {
                    for c in v[key].as_array().cloned().unwrap_or_default() {
                        println!(
                            "{}\t{}\t{}",
                            key,
                            c["name"].as_str().unwrap_or(""),
                            c["mana_cost"].as_str().unwrap_or("")
                        );
                    }
                }
            }
            Ok(())
        }
        Command::Random { seed, json } => {
            let actual_seed = seed.unwrap_or_else(|| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos() as u64)
                    .unwrap_or(1)
            });
            let Some(hit) = random_hit(&conn, actual_seed)? else {
                bail!("not_found: no cards available");
            };
            let sets = sets_map(&conn)?;
            let detail = card_detail_value(&hit.card, &hit.printing, &sets);
            if json {
                print_json(&json!({"seed": actual_seed, "card": detail}));
            } else {
                println!(
                    "{} ({} #{}) — {}",
                    hit.card.name,
                    hit.printing.set.to_lowercase(),
                    hit.printing.collector_number,
                    card_path(&hit.printing)
                );
            }
            Ok(())
        }
        Command::Autocomplete { query, limit } => {
            let out = autocomplete(&conn, &query, limit)?;
            for s in out {
                println!("{}", s["name"].as_str().unwrap_or(""));
            }
            Ok(())
        }
        Command::Fts { query, limit } => {
            let cards = fts_search(&conn, &query, limit).map_err(|e| anyhow!("bad_query: {e}"))?;
            print_json(&json!({"query": query, "count": cards.len(), "cards": cards}));
            Ok(())
        }
        Command::Help { topic } => {
            match topic.as_deref().map(|t| t.to_lowercase()).as_deref() {
                None | Some("syntax") | Some("search") => print!("{}", syntax_help()),
                Some("rules") => println!("Rules text is not bundled; see https://magic.wizards.com/en/rules for the Comprehensive Rules."),
                Some("contact") | Some("about") => {
                    println!("Clean-room P29 magic-search-engine parity port. No network, no scraping, fixture data only.");
                }
                Some(other) => bail!("bad_query: unknown help topic {other}"),
            }
            Ok(())
        }
        Command::Provenance => {
            print_json(&provenance_value(&data_dir));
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
        Command::Import {
            file,
            version,
            source,
        } => {
            let raw = read_text(&file)?;
            let src = source.unwrap_or_else(|| format!("file:{}", file.display()));
            let summary = import_any(&conn, &data_dir, &raw, &src, version.as_deref())?;
            print_json(&serde_json::to_value(&summary)?);
            Ok(())
        }
    }
}

// ---------------------------------------------------------------------------
// HTTP helpers
// ---------------------------------------------------------------------------

fn error_json(code: u16, error: &str, detail: &str) -> Value {
    json!({"error": error, "code": code, "detail": detail})
}

fn json_status(status: StatusCode, body: Value) -> Response {
    (status, Json(body)).into_response()
}

fn err_response(err: anyhow::Error) -> Response {
    let msg = format!("{err:#}");
    let (code_name, detail) = match msg.split_once(':') {
        Some((prefix, rest)) if matches!(prefix.trim(), "bad_query" | "bad_request" | "not_found" | "card_not_found" | "set_not_found" | "format_not_found") => {
            (prefix.trim().to_string(), rest.trim().to_string())
        }
        _ => ("internal_error".to_string(), msg),
    };
    let (status, code) = match code_name.as_str() {
        "bad_query" => (StatusCode::BAD_REQUEST, 400),
        "bad_request" => (StatusCode::BAD_REQUEST, 400),
        "not_found" => (StatusCode::NOT_FOUND, 404),
        "card_not_found" => (StatusCode::NOT_FOUND, 404),
        "set_not_found" => (StatusCode::NOT_FOUND, 404),
        "format_not_found" => (StatusCode::NOT_FOUND, 404),
        _ => (StatusCode::INTERNAL_SERVER_ERROR, 500),
    };
    json_status(status, error_json(code, &code_name, &detail))
}

fn api_response(result: Result<Value>) -> Response {
    match result {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => err_response(e),
    }
}

#[derive(Debug, Deserialize, Default)]
struct SearchParams {
    q: Option<String>,
    page: Option<String>,
    per_page: Option<String>,
    random_seed: Option<String>,
    seed: Option<String>,
    sort: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct SimpleParams {
    q: Option<String>,
    limit: Option<String>,
    seed: Option<String>,
}

fn search_from_params(
    conn: &Connection,
    params: &SearchParams,
) -> Result<(SearchOutcome, usize, usize, u64)> {
    let q = params.q.clone().unwrap_or_default();
    let seed = params
        .random_seed
        .as_deref()
        .or(params.seed.as_deref())
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let mut parsed = parse_query(&q).map_err(|e| anyhow!("bad_query: {e}"))?;
    if parsed.meta.sort.is_none() {
        if let Some(sort) = &params.sort {
            let s = sort.trim().to_lowercase();
            if !s.is_empty() {
                parsed.meta.sort = Some(s);
            }
        }
    }
    let outcome = execute_search(conn, &parsed, seed)?;
    let page = params
        .page
        .as_deref()
        .and_then(|p| p.parse::<usize>().ok())
        .map(|p| p.max(1))
        .unwrap_or(1);
    let per_page = params
        .per_page
        .as_deref()
        .and_then(|p| p.parse::<usize>().ok())
        .unwrap_or(10)
        .clamp(1, 200);
    Ok((outcome, page, per_page, seed))
}

// ---------------------------------------------------------------------------
// HTTP API handlers
// ---------------------------------------------------------------------------

async fn http_healthz(State(state): State<AppState>) -> Response {
    let result: Result<Value> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let count = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(0);
        Ok(health_payload(
            PORT_ID,
            json!({
                "cards": count("SELECT COUNT(*) FROM cards"),
                "printings": count("SELECT COUNT(*) FROM printings"),
                "sets": count("SELECT COUNT(*) FROM sets"),
                "formats": count("SELECT COUNT(DISTINCT json_each.key) FROM cards, json_each(cards.legalities_json)"),
                "fts_rows": count("SELECT COUNT(*) FROM cards_fts"),
                "routes": ROUTE_COUNT,
                "ui_assets": OwnAssets::iter().count(),
                "shared_ui_assets": port_ui::asset_count(),
                "upstream": UPSTREAM_ID,
                "attribution": ATTRIBUTION
            }),
        ))
    })();
    api_response(result)
}

async fn http_status(State(state): State<AppState>) -> Response {
    let result: Result<Value> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let mut v = status_value(&conn, &state.data_dir)?;
        if let Some(obj) = v.as_object_mut() {
            obj.insert("ui_assets".into(), json!(OwnAssets::iter().count()));
            obj.insert("shared_ui_assets".into(), json!(port_ui::asset_count()));
        }
        Ok(v)
    })();
    api_response(result)
}

async fn http_api_search(State(state): State<AppState>, Query(params): Query<SearchParams>) -> Response {
    let result: Result<Value> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let (outcome, page, per_page, _seed) = search_from_params(&conn, &params)?;
        let total = outcome.hits.len();
        let total_pages = if total == 0 { 0 } else { (total + per_page - 1) / per_page };
        let start = (page - 1).saturating_mul(per_page);
        let cards: Vec<Value> = outcome
            .hits
            .iter()
            .skip(start)
            .take(per_page)
            .map(|h| {
                let mut v = upstream_card_json(&h.card, &h.printing);
                v["oracle_id"] = json!(h.card.oracle_id);
                v["set"] = json!(h.printing.set.to_lowercase());
                v["collector_number"] = json!(h.printing.collector_number);
                v["rarity"] = json!(h.printing.rarity);
                v["prices"] = h.printing.prices_value();
                v
            })
            .collect();
        Ok(json!({
            "query": outcome.query,
            "page": page,
            "per_page": per_page,
            "total": total,
            "total_pages": total_pages,
            "warnings": outcome.warnings,
            "cards": cards
        }))
    })();
    api_response(result)
}

async fn http_cardapi_search(
    State(state): State<AppState>,
    Query(params): Query<SearchParams>,
) -> Response {
    let result: Result<Value> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let q = params.q.clone().unwrap_or_else(|| "".into());
        let trimmed = q.trim();
        if trimmed.is_empty() {
            return Ok(json!({"total": 0, "warnings": Value::Null, "cards": []}));
        }
        let parsed = parse_query(trimmed).map_err(|e| anyhow!("bad_query: {e}"))?;
        let outcome = execute_search(&conn, &parsed, 0)?;
        let total = outcome.hits.len();
        let page = params
            .page
            .as_deref()
            .and_then(|p| p.parse::<usize>().ok())
            .map(|p| p.max(1))
            .unwrap_or(1);
        let per_page = 10usize;
        let start = (page - 1).saturating_mul(per_page);
        let cards: Vec<Value> = outcome
            .hits
            .iter()
            .skip(start)
            .take(per_page)
            .map(|h| upstream_card_json(&h.card, &h.printing))
            .collect();
        Ok(json!({
            "total": total,
            "warnings": if outcome.warnings.is_empty() { Value::Null } else { json!(outcome.warnings) },
            "cards": cards
        }))
    })();
    api_response(result)
}

async fn http_cardapi_show(
    State(state): State<AppState>,
    AxPath((set, number)): AxPath<(String, String)>,
) -> Response {
    let result: Result<Value> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        match lookup_printing(&conn, &set, &number)? {
            Some((card, printing)) => Ok(upstream_card_json(&card, &printing)),
            None => Ok(json!({"error": "Not found"})),
        }
    })();
    match result {
        Ok(v) => {
            if v.get("error").is_some() {
                json_status(StatusCode::NOT_FOUND, v)
            } else {
                json_status(StatusCode::OK, v)
            }
        }
        Err(e) => err_response(e),
    }
}

async fn http_cardapi_show_named(
    State(state): State<AppState>,
    AxPath((set, number, _name)): AxPath<(String, String, String)>,
) -> Response {
    http_cardapi_show(State(state), AxPath((set, number))).await
}

async fn http_api_card(
    State(state): State<AppState>,
    AxPath((set, number)): AxPath<(String, String)>,
) -> Response {
    let result: Result<Value> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let Some((card, selected)) = lookup_printing(&conn, &set, &number)? else {
            bail!("card_not_found: card {} {} not found", set, number);
        };
        let sets = sets_map(&conn)?;
        Ok(card_detail_value(&card, &selected, &sets))
    })();
    api_response(result)
}

async fn http_api_sets(State(state): State<AppState>) -> Response {
    let result: Result<Value> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        sets_value(&conn)
    })();
    api_response(result)
}

async fn http_api_set(State(state): State<AppState>, AxPath(id): AxPath<String>) -> Response {
    let result: Result<Value> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        match set_detail_value(&conn, &id)? {
            Some(v) => Ok(v),
            None => bail!("set_not_found: set {id} not found"),
        }
    })();
    api_response(result)
}

async fn http_api_formats(State(state): State<AppState>) -> Response {
    let result: Result<Value> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        formats_value(&conn)
    })();
    api_response(result)
}

async fn http_api_format(State(state): State<AppState>, AxPath(id): AxPath<String>) -> Response {
    let result: Result<Value> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        match format_detail_value(&conn, &id)? {
            Some(v) => Ok(v),
            None => bail!("format_not_found: format {id} not found"),
        }
    })();
    api_response(result)
}

async fn http_api_random(State(state): State<AppState>, Query(params): Query<SimpleParams>) -> Response {
    let result: Result<Value> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let seed = params
            .seed
            .as_deref()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or_else(|| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos() as u64)
                    .unwrap_or(1)
            });
        let Some(hit) = random_hit(&conn, seed)? else {
            bail!("not_found: no cards available");
        };
        let sets = sets_map(&conn)?;
        Ok(json!({
            "seed": seed,
            "card": card_detail_value(&hit.card, &hit.printing, &sets)
        }))
    })();
    api_response(result)
}

async fn http_api_autocomplete(
    State(state): State<AppState>,
    Query(params): Query<SimpleParams>,
) -> Response {
    let result: Result<Value> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let q = params.q.clone().unwrap_or_default();
        let limit = params
            .limit
            .as_deref()
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(10)
            .clamp(1, 50);
        let suggestions = autocomplete(&conn, &q, limit)?;
        Ok(json!({"query": q, "count": suggestions.len(), "suggestions": suggestions}))
    })();
    api_response(result)
}

async fn http_api_fts(State(state): State<AppState>, Query(params): Query<SimpleParams>) -> Response {
    let result: Result<Value> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let q = params.q.clone().unwrap_or_default();
        let limit = params
            .limit
            .as_deref()
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(20)
            .clamp(1, 100);
        let cards = fts_search(&conn, &q, limit).map_err(|e| anyhow!("bad_query: {e}"))?;
        Ok(json!({"query": q, "count": cards.len(), "cards": cards}))
    })();
    api_response(result)
}

async fn http_provenance(State(state): State<AppState>) -> Response {
    api_response(Ok(provenance_value(&state.data_dir)))
}

async fn http_export(State(state): State<AppState>) -> Response {
    let result: Result<Value> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        export_state(&conn)
    })();
    api_response(result)
}

async fn http_import(State(state): State<AppState>, body: String) -> Response {
    let result: Result<Value> = (|| {
        if body.trim().is_empty() {
            bail!("bad_request: empty request body");
        }
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let summary = import_any(&conn, &state.data_dir, &body, "http:import", None)?;
        Ok(serde_json::to_value(summary)?)
    })();
    api_response(result)
}

// ---------------------------------------------------------------------------
// HTML rendering
// ---------------------------------------------------------------------------

fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push('+'),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

fn page_shell(title: &str, body: &str) -> String {
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{} · mtg.wtf port</title>
<link rel="stylesheet" href="/static/style.css">
<script src="/static/app.js" defer></script>
</head>
<body>
<header class="site-header">
  <a class="brand" href="/">mtg.wtf <span>port</span></a>
  <form class="search-form" action="/card" method="get" role="search">
    <label class="sr-only" for="site-search">Search cards</label>
    <input id="site-search" name="q" type="search" list="card-names" autocomplete="off" placeholder="Lightning Bolt, t:goblin, c:wu o:&quot;draw a card&quot;" value="{}">
    <datalist id="card-names"></datalist>
    <button type="submit">Search</button>
  </form>
  <nav class="site-nav" aria-label="Sections">
    <a href="/card">Cards</a>
    <a href="/set">Sets</a>
    <a href="/format">Formats</a>
    <a href="/random">Random</a>
    <a href="/help/syntax">Syntax</a>
  </nav>
</header>
<main class="container">
{}
</main>
<footer>
  <p>Local clean-room P29 magic-search-engine / mtg.wtf parity port · single Rust binary · fixture data only · no network or Ruby runtime.</p>
  <p><a href="/about">About</a> · <a href="/help/syntax">Syntax help</a> · <a href="/help/rules">Rules</a> · <a href="/help/contact">Contact</a></p>
</footer>
</body>
</html>
"#,
        html_escape(title),
        html_escape(""),
        body
    )
}

fn render_error_page(title: &str, message: &str) -> String {
    let body = format!(
        "<section class=\"panel\"><h1>{}</h1><p class=\"error-box\">{}</p><p><a href=\"/card\">Back to search</a></p></section>",
        html_escape(title),
        html_escape(message)
    );
    page_shell(title, &body)
}

fn render_card_list(cards: &[Value]) -> String {
    if cards.is_empty() {
        return "<p class=\"empty\">No cards matched this query.</p>".into();
    }
    let mut out = String::from("<ul class=\"card-list\">");
    for c in cards {
        let name = c["name"].as_str().unwrap_or("");
        let path = c["card_path"].as_str().unwrap_or("#");
        let mana = c["mana_cost"].as_str().unwrap_or("");
        let typeline = c["typeline"].as_str().unwrap_or("");
        let text = c["text"].as_str().unwrap_or("");
        let pt = match (c["power"].as_str(), c["toughness"].as_str()) {
            (Some(p), Some(t)) => format!("<span class=\"pt\">{}/{}</span>", html_escape(p), html_escape(t)),
            _ => String::new(),
        };
        let extra = if let Some(r) = c["rarity"].as_str() {
            format!(
                " <span class=\"meta\">{} · {} {}</span>",
                html_escape(r),
                html_escape(c["set"].as_str().unwrap_or("")),
                html_escape(c["collector_number"].as_str().unwrap_or(""))
            )
        } else {
            String::new()
        };
        out.push_str(&format!(
            "<li class=\"card-row\"><div class=\"card-head\"><a class=\"card-name\" href=\"{}\">{}</a> <span class=\"mana\">{}</span>{}{}</div><div class=\"type-line\">{}</div><div class=\"oracle\">{}</div></li>",
            html_escape(path),
            html_escape(name),
            html_escape(mana),
            extra,
            pt,
            html_escape(typeline),
            html_escape(text).replace('\n', "<br>")
        ));
    }
    out.push_str("</ul>");
    out
}

fn render_search_page(conn: &Connection, params: &SearchParams) -> Result<(u16, String)> {
    let q = params.q.clone().unwrap_or_default();
    let (status, body) = if q.trim().is_empty() {
        let body = "<section class=\"panel\"><h1>Card search</h1><p>Enter a query such as <code>lightning</code>, <code>t:goblin</code>, <code>c=wu o:\"draw a card\"</code> or <code>f:modern r>=rare</code>. See <a href=\"/help/syntax\">Syntax help</a>.</p></section>".to_string();
        (200u16, body)
    } else {
        let mut p = SearchParams {
            q: params.q.clone(),
            page: params.page.clone(),
            per_page: Some("25".into()),
            random_seed: params.random_seed.clone(),
            seed: params.seed.clone(),
            sort: params.sort.clone(),
        };
        if p.per_page.is_none() {
            p.per_page = Some("25".into());
        }
        match search_from_params(conn, &p) {
            Err(e) => {
                let msg = format!("{e:#}");
                let detail = msg.split_once(':').map(|(_, r)| r.trim().to_string()).unwrap_or(msg);
                let body = format!(
                    "<section class=\"panel\"><h1>Search error</h1><p class=\"error-box\">bad_query: {}</p><p><a href=\"/card\">Clear search</a></p></section>",
                    html_escape(&detail)
                );
                (400u16, body)
            }
            Ok((outcome, page, per_page, _seed)) => {
                let total = outcome.hits.len();
                let total_pages = if total == 0 { 0 } else { (total + per_page - 1) / per_page };
                let start = (page - 1).saturating_mul(per_page);
                let cards: Vec<Value> = outcome
                    .hits
                    .iter()
                    .skip(start)
                    .take(per_page)
                    .map(|h| {
                        let mut v = upstream_card_json(&h.card, &h.printing);
                        v["set"] = json!(h.printing.set.to_lowercase());
                        v["collector_number"] = json!(h.printing.collector_number);
                        v["rarity"] = json!(h.printing.rarity);
                        v
                    })
                    .collect();
                let mut body = format!(
                    "<section class=\"panel search-results\"><h1>Results for <code>{}</code></h1><p class=\"result-count\">{} card(s), page {} of {}</p>",
                    html_escape(&q),
                    total,
                    page,
                    total_pages.max(1)
                );
                body.push_str(&render_card_list(&cards));
                if total_pages > 1 {
                    body.push_str("<nav class=\"pagination\" aria-label=\"Pagination\">");
                    if page > 1 {
                        body.push_str(&format!(
                            "<a href=\"/card?q={}&page={}\">Previous</a> ",
                            url_encode(&q),
                            page - 1
                        ));
                    }
                    if page < total_pages {
                        body.push_str(&format!(
                            "<a href=\"/card?q={}&page={}\">Next</a>",
                            url_encode(&q),
                            page + 1
                        ));
                    }
                    body.push_str("</nav>");
                }
                body.push_str("</section>");
                (200u16, body)
            }
        }
    };
    Ok((status, page_shell("Card search", &body)))
}

fn status_badge(status: &str) -> &'static str {
    match status {
        "legal" => "badge-legal",
        "banned" => "badge-banned",
        "restricted" => "badge-restricted",
        _ => "badge-na",
    }
}

fn render_card_page(conn: &Connection, set: &str, number: &str) -> Result<(u16, String)> {
    let Some((card, selected)) = lookup_printing(conn, set, number)? else {
        return Ok((
            404,
            render_error_page("Card not found", &format!("No printing found for set {set} number {number}.")),
        ));
    };
    let sets = sets_map(conn)?;
    let _detail = card_detail_value(&card, &selected, &sets);
    let mut body = String::new();
    body.push_str("<section class=\"panel card-detail\">");
    body.push_str(&format!(
        "<h1>{} <span class=\"mana\">{}</span></h1>",
        html_escape(&card.name),
        html_escape(&card.mana_cost)
    ));
    body.push_str(&format!(
        "<p class=\"type-line\">{} <span class=\"meta\">{} · {} #{} · {} · {}</span></p>",
        html_escape(&card.type_line),
        html_escape(&sets.get(&selected.set.to_lowercase()).map(|s| s.name.clone()).unwrap_or_default()),
        html_escape(&selected.set),
        html_escape(&selected.collector_number),
        html_escape(&selected.rarity),
        html_escape(&selected.artist)
    ));
    if !card.oracle_text.is_empty() {
        body.push_str(&format!(
            "<div class=\"oracle\">{}</div>",
            html_escape(&card.oracle_text).replace('\n', "<br>")
        ));
    }
    if !card.flavor_text.is_empty() {
        body.push_str(&format!("<p class=\"flavor\">{}</p>", html_escape(&card.flavor_text)));
    }
    if let (Some(p), Some(t)) = (&card.power, &card.toughness) {
        body.push_str(&format!("<p class=\"pt\">{} / {}</p>", html_escape(p), html_escape(t)));
    }
    if let Some(l) = &card.loyalty {
        body.push_str(&format!("<p class=\"loyalty\">Loyalty: {}</p>", html_escape(l)));
    }
    body.push_str("<p class=\"note\">Card art is not bundled; <code>image_path</code> is null. All card data below comes from the local fixture/import database.</p>");
    body.push_str("<h2>Prices (selected printing)</h2>");
    body.push_str(&format!(
        "<table class=\"table\"><thead><tr><th>USD</th><th>USD foil</th><th>EUR</th><th>TIX</th></tr></thead><tbody><tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr></tbody></table>",
        html_escape(selected.price_usd.as_deref().unwrap_or("—")),
        html_escape(selected.price_usd_foil.as_deref().unwrap_or("—")),
        html_escape(selected.price_eur.as_deref().unwrap_or("—")),
        html_escape(selected.price_tix.as_deref().unwrap_or("—"))
    ));
    body.push_str("<h2>Printings</h2>");
    body.push_str("<table class=\"table\"><thead><tr><th>Set</th><th>No.</th><th>Rarity</th><th>Artist</th><th>USD</th><th>Foil</th><th>EUR</th><th>TIX</th><th>Watermark</th></tr></thead><tbody>");
    for p in &card.printings {
        body.push_str(&format!(
            "<tr><td><a href=\"{}\">{} ({})</a></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            html_escape(&card_path(p)),
            html_escape(&p.set.to_lowercase()),
            html_escape(sets.get(&p.set.to_lowercase()).map(|s| s.name.as_str()).unwrap_or("")),
            html_escape(&p.collector_number),
            html_escape(&p.rarity),
            html_escape(&p.artist),
            html_escape(p.price_usd.as_deref().unwrap_or("—")),
            html_escape(p.price_usd_foil.as_deref().unwrap_or("—")),
            html_escape(p.price_eur.as_deref().unwrap_or("—")),
            html_escape(p.price_tix.as_deref().unwrap_or("—")),
            html_escape(p.watermark.as_deref().unwrap_or("—"))
        ));
    }
    body.push_str("</tbody></table>");
    body.push_str("<h2>Legalities</h2><table class=\"table\"><thead><tr><th>Format</th><th>Status</th></tr></thead><tbody>");
    for (fmt, status) in &card.legalities {
        body.push_str(&format!(
            "<tr><td><a href=\"/format/{}\">{}</a></td><td><span class=\"badge {}\">{}</span></td></tr>",
            html_escape(fmt),
            html_escape(&format_display_name(fmt)),
            status_badge(status),
            html_escape(status)
        ));
    }
    body.push_str("</tbody></table>");
    body.push_str("<h2>Rulings</h2>");
    if card.rulings.is_empty() {
        body.push_str("<p class=\"empty\">No rulings in the local database for this card.</p>");
    } else {
        body.push_str("<ul class=\"rulings\">");
        for r in &card.rulings {
            body.push_str(&format!(
                "<li><span class=\"meta\">{}</span> {}</li>",
                html_escape(&r.date),
                html_escape(&r.text)
            ));
        }
        body.push_str("</ul>");
    }
    body.push_str("</section>");
    Ok((200, page_shell(&card.name, &body)))
}

fn format_display_name(id: &str) -> String {
    id.split('_')
        .map(|p| {
            let mut cs = p.chars();
            match cs.next() {
                Some(f) => f.to_uppercase().collect::<String>() + cs.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn render_sets_page(conn: &Connection) -> Result<(u16, String)> {
    let v = sets_value(conn)?;
    let mut body = String::from("<section class=\"panel\"><h1>Sets</h1><table class=\"table\"><thead><tr><th>Code</th><th>Name</th><th>Released</th><th>Type</th><th>Cards</th></tr></thead><tbody>");
    for s in v["sets"].as_array().cloned().unwrap_or_default() {
        body.push_str(&format!(
            "<tr><td><a href=\"/set/{}\">{}</a></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            html_escape(s["code"].as_str().unwrap_or("")),
            html_escape(&s["code"].as_str().unwrap_or("").to_uppercase()),
            html_escape(s["name"].as_str().unwrap_or("")),
            html_escape(s["released_at"].as_str().unwrap_or("")),
            html_escape(s["set_type"].as_str().unwrap_or("")),
            s["card_count"]
        ));
    }
    body.push_str("</tbody></table></section>");
    Ok((200, page_shell("Sets", &body)))
}

fn render_set_page(conn: &Connection, code: &str, missing_scans: bool) -> Result<(u16, String)> {
    let Some(v) = set_detail_value(conn, code)? else {
        return Ok((404, render_error_page("Set not found", &format!("No set with code {code}."))));
    };
    let mut body = format!(
        "<section class=\"panel\"><h1>{} <span class=\"meta\">{} · {} · {} cards</span></h1>",
        html_escape(v["name"].as_str().unwrap_or("")),
        html_escape(&v["code"].as_str().unwrap_or("").to_uppercase()),
        html_escape(v["released_at"].as_str().unwrap_or("")),
        v["card_count"]
    );
    if missing_scans {
        body.push_str("<p class=\"note\">No card images are bundled by this port, so every printing in this set is listed here.</p>");
    }
    body.push_str("<table class=\"table\"><thead><tr><th>No.</th><th>Card</th><th>Mana</th><th>Type</th><th>Rarity</th><th>Artist</th><th>USD</th></tr></thead><tbody>");
    for c in v["cards"].as_array().cloned().unwrap_or_default() {
        body.push_str(&format!(
            "<tr><td>{}</td><td><a href=\"{}\">{}</a></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            html_escape(c["collector_number"].as_str().unwrap_or("")),
            html_escape(c["path"].as_str().unwrap_or("#")),
            html_escape(c["name"].as_str().unwrap_or("")),
            html_escape(c["mana_cost"].as_str().unwrap_or("")),
            html_escape(c["type_line"].as_str().unwrap_or("")),
            html_escape(c["rarity"].as_str().unwrap_or("")),
            html_escape(c["artist"].as_str().unwrap_or("")),
            html_escape(c["prices"]["usd"].as_str().unwrap_or("—"))
        ));
    }
    body.push_str("</tbody></table></section>");
    Ok((200, page_shell(v["name"].as_str().unwrap_or("Set"), &body)))
}

fn render_formats_page(conn: &Connection) -> Result<(u16, String)> {
    let v = formats_value(conn)?;
    let mut body = String::from("<section class=\"panel\"><h1>Formats</h1><table class=\"table\"><thead><tr><th>Format</th><th>Legal</th><th>Banned</th><th>Restricted</th></tr></thead><tbody>");
    for f in v["formats"].as_array().cloned().unwrap_or_default() {
        body.push_str(&format!(
            "<tr><td><a href=\"/format/{}\">{}</a></td><td>{}</td><td>{}</td><td>{}</td></tr>",
            html_escape(f["id"].as_str().unwrap_or("")),
            html_escape(f["name"].as_str().unwrap_or("")),
            f["legal_count"],
            f["banned_count"],
            f["restricted_count"]
        ));
    }
    body.push_str("</tbody></table></section>");
    Ok((200, page_shell("Formats", &body)))
}

fn render_format_page(conn: &Connection, name: &str) -> Result<(u16, String)> {
    let Some(v) = format_detail_value(conn, name)? else {
        return Ok((404, render_error_page("Format not found", &format!("No format {name}."))));
    };
    let mut body = format!(
        "<section class=\"panel\"><h1>{} <span class=\"meta\">legal {} · banned {} · restricted {}</span></h1>",
        html_escape(v["name"].as_str().unwrap_or("")),
        v["legal_count"],
        v["banned_count"],
        v["restricted_count"]
    );
    for (key, title) in [("banned", "Banned"), ("restricted", "Restricted"), ("legal", "Legal")] {
        body.push_str(&format!("<h2>{}</h2>", title));
        let items = v[key].as_array().cloned().unwrap_or_default();
        if items.is_empty() {
            body.push_str("<p class=\"empty\">None in the local database.</p>");
        } else {
            body.push_str("<ul class=\"card-list compact\">");
            for c in items {
                body.push_str(&format!(
                    "<li><a href=\"{}\">{}</a> <span class=\"mana\">{}</span> <span class=\"meta\">{}</span></li>",
                    html_escape(c["path"].as_str().unwrap_or("#")),
                    html_escape(c["name"].as_str().unwrap_or("")),
                    html_escape(c["mana_cost"].as_str().unwrap_or("")),
                    html_escape(c["type_line"].as_str().unwrap_or(""))
                ));
            }
            body.push_str("</ul>");
        }
    }
    body.push_str("</section>");
    Ok((200, page_shell(v["name"].as_str().unwrap_or("Format"), &body)))
}

fn render_help_page(topic: &str) -> (u16, String) {
    let (title, body) = match topic {
        "syntax" => {
            let mut html = String::from("<section class=\"panel\"><h1>Search Help</h1><p>Supported clean-room query grammar; see examples below.</p><pre class=\"syntax-help\">");
            html.push_str(&html_escape(syntax_help()));
            html.push_str("</pre></section>");
            ("Syntax", html)
        }
        "rules" => (
            "Rules",
            "<section class=\"panel\"><h1>Rules</h1><p>The Comprehensive Rules text is not bundled by this port. The query engine follows the grammar on the <a href=\"/help/syntax\">Syntax help</a> page.</p></section>".to_string(),
        ),
        "contact" => (
            "Contact",
            "<section class=\"panel\"><h1>Contact &amp; About</h1><p>Local clean-room P29 port of taw/magic-search-engine / mtg.wtf. No network requests, no scraping, fixture or user-supplied data only.</p></section>".to_string(),
        ),
        _ => ("Help", "<section class=\"panel\"><h1>Help</h1><p>Choose <a href=\"/help/syntax\">Syntax</a>.</p></section>".to_string()),
    };
    (200, page_shell(title, &body))
}

async fn http_search_page(State(state): State<AppState>, Query(params): Query<SearchParams>) -> Response {
    let result: Result<(u16, String)> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        render_search_page(&conn, &params)
    })();
    match result {
        Ok((code, html)) => (
            StatusCode::from_u16(code).unwrap_or(StatusCode::OK),
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            html,
        )
            .into_response(),
        Err(e) => err_response(e),
    }
}

async fn http_card_page(
    State(state): State<AppState>,
    AxPath((set, number)): AxPath<(String, String)>,
) -> Response {
    let result: Result<(u16, String)> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        render_card_page(&conn, &set, &number)
    })();
    match result {
        Ok((code, html)) => (
            StatusCode::from_u16(code).unwrap_or(StatusCode::OK),
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            html,
        )
            .into_response(),
        Err(e) => err_response(e),
    }
}

async fn http_card_page_named(
    State(state): State<AppState>,
    AxPath((set, number, _name)): AxPath<(String, String, String)>,
) -> Response {
    http_card_page(State(state), AxPath((set, number))).await
}

async fn http_sets_page(State(state): State<AppState>) -> Response {
    let result: Result<(u16, String)> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        render_sets_page(&conn)
    })();
    match result {
        Ok((code, html)) => (
            StatusCode::from_u16(code).unwrap_or(StatusCode::OK),
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            html,
        )
            .into_response(),
        Err(e) => err_response(e),
    }
}

async fn http_set_page(State(state): State<AppState>, AxPath(id): AxPath<String>) -> Response {
    let result: Result<(u16, String)> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        render_set_page(&conn, &id, false)
    })();
    match result {
        Ok((code, html)) => (
            StatusCode::from_u16(code).unwrap_or(StatusCode::OK),
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            html,
        )
            .into_response(),
        Err(e) => err_response(e),
    }
}

async fn http_set_missing_scans(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
) -> Response {
    let result: Result<(u16, String)> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        render_set_page(&conn, &id, true)
    })();
    match result {
        Ok((code, html)) => (
            StatusCode::from_u16(code).unwrap_or(StatusCode::OK),
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            html,
        )
            .into_response(),
        Err(e) => err_response(e),
    }
}

async fn http_formats_page(State(state): State<AppState>) -> Response {
    let result: Result<(u16, String)> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        render_formats_page(&conn)
    })();
    match result {
        Ok((code, html)) => (
            StatusCode::from_u16(code).unwrap_or(StatusCode::OK),
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            html,
        )
            .into_response(),
        Err(e) => err_response(e),
    }
}

async fn http_format_page(State(state): State<AppState>, AxPath(id): AxPath<String>) -> Response {
    let result: Result<(u16, String)> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        render_format_page(&conn, &id)
    })();
    match result {
        Ok((code, html)) => (
            StatusCode::from_u16(code).unwrap_or(StatusCode::OK),
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            html,
        )
            .into_response(),
        Err(e) => err_response(e),
    }
}

async fn http_help_syntax() -> Response {
    let (_, html) = render_help_page("syntax");
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        html,
    )
        .into_response()
}

async fn http_help_rules() -> Response {
    let (_, html) = render_help_page("rules");
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        html,
    )
        .into_response()
}

async fn http_help_contact() -> Response {
    let (_, html) = render_help_page("contact");
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        html,
    )
        .into_response()
}

async fn http_random_redirect(
    State(state): State<AppState>,
    Query(params): Query<SimpleParams>,
) -> Response {
    let result: Result<Option<String>> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let seed = params
            .seed
            .as_deref()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or_else(|| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos() as u64)
                    .unwrap_or(1)
            });
        Ok(random_hit(&conn, seed)?.map(|h| card_path(&h.printing)))
    })();
    match result {
        Ok(Some(path)) => (
            StatusCode::FOUND,
            [(header::LOCATION, path)],
            "redirecting to random card",
        )
            .into_response(),
        Ok(None) => err_response(anyhow!("not_found: no cards available")),
        Err(e) => err_response(e),
    }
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

async fn http_about() -> Response {
    let body = "<section class=\"panel\"><h1>About this port</h1><p>Clean-room single-binary parity port of taw/magic-search-engine (mtg.wtf) for local card search, card detail, set and format pages, prices display, random card and autocomplete. Data comes only from the embedded fixture or user-supplied imports; no network, scraping, or Ruby on Rails runtime.</p><p>Query examples: <code>lightning</code>, <code>t:goblin -mv=2</code>, <code>c=wu o:\"draw a card\"</code>, <code>f:modern r>=rare</code>, <code>!Lightning Bolt</code>, <code>o:\"~ deals 3 damage\"</code>.</p></section>";
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        page_shell("About", body),
    )
        .into_response()
}

async fn http_fallback() -> Response {
    json_status(
        StatusCode::NOT_FOUND,
        error_json(404, "not_found", "no such route"),
    )
}

fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(http_healthz))
        .route("/api/status", get(http_status))
        .route("/api/search", get(http_api_search))
        .route("/api/cards", get(http_api_search))
        .route("/api/card/{set}/{number}", get(http_api_card))
        .route("/api/sets", get(http_api_sets))
        .route("/api/sets/{id}", get(http_api_set))
        .route("/api/formats", get(http_api_formats))
        .route("/api/formats/{id}", get(http_api_format))
        .route("/api/random", get(http_api_random))
        .route("/api/autocomplete", get(http_api_autocomplete))
        .route("/api/fts", get(http_api_fts))
        .route("/api/provenance", get(http_provenance))
        .route("/api/export", get(http_export))
        .route("/api/import", post(http_import))
        .route("/cardapi/search", get(http_cardapi_search))
        .route("/cardapi/{set}/{id}", get(http_cardapi_show))
        .route("/cardapi/{set}/{id}/{name}", get(http_cardapi_show_named))
        .route("/card", get(http_search_page))
        .route("/card/{set}/{id}", get(http_card_page))
        .route("/card/{set}/{id}/{name}", get(http_card_page_named))
        .route("/set", get(http_sets_page))
        .route("/set/{id}", get(http_set_page))
        .route("/set/{id}/missing_scans", get(http_set_missing_scans))
        .route("/format", get(http_formats_page))
        .route("/format/{id}", get(http_format_page))
        .route("/help/syntax", get(http_help_syntax))
        .route("/help/rules", get(http_help_rules))
        .route("/help/contact", get(http_help_contact))
        .route("/random", get(http_random_redirect))
        .route("/static/{*path}", get(http_static))
        .route("/assets/{*path}", get(http_shared_asset))
        .route("/", get(http_ui_root))
        .route("/about", get(http_about))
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
    eprintln!("port-p29-magic-search-engine listening on http://{addr}");
    axum::serve(listener, build_router(state)).await?;
    Ok(())
}

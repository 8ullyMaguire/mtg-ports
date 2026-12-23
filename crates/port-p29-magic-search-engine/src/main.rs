//! P29 — clean-room magic-search-engine (mtg.wtf) parity port binary.

use anyhow::{anyhow, bail, Context, Result};
use axum::extract::{Form, Path as AxPath, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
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

fn site_footer_nav() -> &'static str {
    r#"<footer class="site-footer">
<nav class="footer-nav" aria-label="Site links">
<div class="nav-row"><a href="/help/syntax">Syntax Help</a><span class="dot" aria-hidden="true">•</span><a href="/help/rules">Rules</a><span class="dot" aria-hidden="true">•</span><a href="/help/contact">Contact</a></div>
<div class="nav-row"><a href="/set">Sets</a><span class="dot" aria-hidden="true">•</span><a href="/artist">Artists</a><span class="dot" aria-hidden="true">•</span><a href="/format">Formats</a><span class="dot" aria-hidden="true">•</span><a href="/sealed">Sealed</a><span class="dot" aria-hidden="true">•</span><a href="/pack">Packs</a><span class="dot" aria-hidden="true">•</span><a href="/product">Products</a><span class="dot" aria-hidden="true">•</span><a href="/limited_format">Limited Formats</a><span class="dot" aria-hidden="true">•</span><a href="/deck">Decks</a><span class="dot" aria-hidden="true">•</span><a href="/deck/visualize">View Your Deck</a><span class="dot" aria-hidden="true">•</span><a href="/settings">Settings</a></div>
</nav>
<p class="port-note">Clean-room local P29 port · single Rust binary · fixture data only · <a href="/about">About</a></p>
</footer>"#
}

fn page_shell_q(title: &str, body: &str, q: &str) -> String {
    let page_title = if title.trim().is_empty() {
        "mtg.wtf".to_string()
    } else {
        format!("{} - mtg.wtf", html_escape(title))
    };
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="description" content="Local clean-room mtg.wtf card search port">
<title>{page_title}</title>
<link rel="stylesheet" href="/static/style.css">
<script src="/static/app.js" defer></script>
</head>
<body>
<div class="container">
<header class="site-head">
<a class="site-logo" href="/">mtg.wtf</a>
<form class="search-row" action="/card" method="get" role="search">
<label class="sr-only" for="q">Search cards</label>
<input id="q" name="q" type="search" list="card-names" autocomplete="off" autocapitalize="off" placeholder="Lightning Bolt, t:goblin, c=wu" value="{q}">
<datalist id="card-names"></datalist>
<button class="btn-outline" type="submit">Search</button>
</form>
</header>
<main class="page-main">
{body}
</main>
</div>
{footer}
</body>
</html>
"#,
        page_title = page_title,
        q = html_escape(q),
        body = body,
        footer = site_footer_nav()
    )
}

fn page_shell(title: &str, body: &str) -> String {
    page_shell_q(title, body, "")
}

fn render_error_page(title: &str, message: &str) -> String {
    let body = format!(
        "<section class=\"panel\"><h1>{}</h1><p class=\"error-box\">{}</p><p><a href=\"/card\">Back to search</a></p></section>",
        html_escape(title),
        html_escape(message)
    );
    page_shell(title, &body)
}

fn render_card_list(cards: &[Value], view: &str) -> String {
    if cards.is_empty() {
        return "<p class=\"empty\">No cards matched this query.</p>".into();
    }
    if view == "checklist" {
        let mut out = String::from("<div class=\"table-wrap\"><table class=\"table checklist\"><thead><tr><th>Name</th><th>Mana</th><th>Type</th><th>Set</th><th>No.</th></tr></thead><tbody>");
        for c in cards {
            out.push_str(&format!(
                "<tr><td><a href=\"{}\">{}</a></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                html_escape(c["card_path"].as_str().unwrap_or("#")),
                html_escape(c["name"].as_str().unwrap_or("")),
                html_escape(c["mana_cost"].as_str().unwrap_or("")),
                html_escape(c["typeline"].as_str().unwrap_or("")),
                html_escape(c["set"].as_str().unwrap_or("")),
                html_escape(c["collector_number"].as_str().unwrap_or(""))
            ));
        }
        out.push_str("</tbody></table></div>");
        return out;
    }
    let text_only = view == "text";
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
        if text_only {
            out.push_str(&format!(
                "<li class=\"card-row card-text-only\"><div class=\"card-head\"><a class=\"card-name\" href=\"{}\">{}</a></div><div class=\"oracle\">{}</div></li>",
                html_escape(path),
                html_escape(name),
                html_escape(text).replace('\n', "<br>")
            ));
            continue;
        }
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

fn render_search_page(
    conn: &Connection,
    params: &SearchParams,
    default_view: Option<&str>,
) -> Result<(u16, String)> {
    let q = params.q.clone().unwrap_or_default();
    let (status, body) = if q.trim().is_empty() {
        let body = "<section><h1>Card search</h1><p>Enter a query such as <code>lightning</code>, <code>t:goblin</code>, <code>c=wu o:\"draw a card\"</code> or <code>f:modern r>=rare</code>. See <a href=\"/help/syntax\">Syntax help</a>.</p></section>".to_string();
        (200u16, body)
    } else {
        let parsed = match parse_query(&q) {
            Ok(p) => p,
            Err(e) => {
                let body = format!(
                    "<section><h1>Search error</h1><p class=\"error-box\">bad_query: {}</p><p><a href=\"/card\">Clear search</a></p></section>",
                    html_escape(&e.to_string())
                );
                return Ok((400, page_shell_q(&q, &body, &q)));
            }
        };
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
                    "<section><h1>Search error</h1><p class=\"error-box\">bad_query: {}</p><p><a href=\"/card\">Clear search</a></p></section>",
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
                let view = parsed
                    .meta
                    .view
                    .as_deref()
                    .or(default_view)
                    .unwrap_or("default");
                let desc = describe_query(&parsed.expr);
                let noun = if total == 1 { "card" } else { "cards" };
                let summary = if desc.is_empty() {
                    format!("{total} {noun} found")
                } else {
                    format!("{total} {noun} found where {desc}")
                };
                let mut body = format!(
                    "<section class=\"search-results\"><h1>Card search</h1><p class=\"results-summary\">{}</p><p class=\"meta result-count\">page {} of {}</p>",
                    html_escape(&summary),
                    page,
                    total_pages.max(1)
                );
                if view == "images" {
                    body.push_str("<p class=\"note\">Card images are not bundled by this clean-room port; card details are shown instead.</p>");
                }
                if view == "full" {
                    body.push_str("<p class=\"note\">Full view: card rows include printing, rarity, type and rules text.</p>");
                }
                body.push_str(&render_card_list(&cards, view));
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
    let title = if q.trim().is_empty() { "Card search" } else { q.as_str() };
    Ok((status, page_shell_q(title, &body, &q)))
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
    body.push_str("<section class=\"card-detail\">");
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
    let set_info = sets.get(&selected.set.to_lowercase());
    let released = set_info.map(|s| s.released_at.clone()).unwrap_or_default();
    let set_name = set_info.map(|s| s.name.clone()).unwrap_or_default();
    body.push_str("<h2>Details</h2>");
    body.push_str("<div class=\"table-wrap\"><table class=\"table details\"><tbody>");
    body.push_str(&format!(
        "<tr><th scope=\"row\">Artist</th><td><a href=\"/artist/{}\">{}</a></td></tr>",
        html_escape(&artist_slug(&selected.artist)),
        html_escape(&selected.artist)
    ));
    body.push_str(&format!(
        "<tr><th scope=\"row\">Collector Number</th><td>{}</td></tr>",
        html_escape(&selected.collector_number)
    ));
    body.push_str(&format!(
        "<tr><th scope=\"row\">Rarity</th><td>{}</td></tr>",
        html_escape(&selected.rarity)
    ));
    if !released.is_empty() {
        body.push_str(&format!(
            "<tr><th scope=\"row\">Released</th><td>{}</td></tr>",
            html_escape(&released)
        ));
    }
    body.push_str(&format!(
        "<tr><th scope=\"row\">Set</th><td><a href=\"/set/{}\">{}</a></td></tr>",
        html_escape(&selected.set.to_lowercase()),
        html_escape(&set_name)
    ));
    body.push_str("</tbody></table></div>");
    body.push_str("<p class=\"note\">Card art is not bundled; <code>image_path</code> is null. All card data below comes from the local fixture/import database.</p>");
    body.push_str("<h2>Prices (selected printing)</h2>");
    body.push_str(&format!(
        "<div class=\"table-wrap\"><table class=\"table\"><thead><tr><th scope=\"col\">USD</th><th scope=\"col\">USD foil</th><th scope=\"col\">EUR</th><th scope=\"col\">TIX</th></tr></thead><tbody><tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr></tbody></table></div>",
        html_escape(selected.price_usd.as_deref().unwrap_or("—")),
        html_escape(selected.price_usd_foil.as_deref().unwrap_or("—")),
        html_escape(selected.price_eur.as_deref().unwrap_or("—")),
        html_escape(selected.price_tix.as_deref().unwrap_or("—"))
    ));
    body.push_str("<h2>Printings</h2>");
    body.push_str("<div class=\"table-wrap\"><table class=\"table\"><thead><tr><th scope=\"col\">Set</th><th scope=\"col\">No.</th><th scope=\"col\">Rarity</th><th scope=\"col\">Artist</th><th scope=\"col\">USD</th><th scope=\"col\">Foil</th><th scope=\"col\">EUR</th><th scope=\"col\">TIX</th><th scope=\"col\">Watermark</th></tr></thead><tbody>");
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
    body.push_str("</tbody></table></div>");
    body.push_str("<h2>Legalities</h2><div class=\"table-wrap\"><table class=\"table\"><thead><tr><th scope=\"col\">Format</th><th scope=\"col\">Status</th></tr></thead><tbody>");
    for (fmt, status) in &card.legalities {
        body.push_str(&format!(
            "<tr><td><a href=\"/format/{}\">{}</a></td><td><span class=\"badge {}\">{}</span></td></tr>",
            html_escape(fmt),
            html_escape(&format_display_name(fmt)),
            status_badge(status),
            html_escape(status)
        ));
    }
    body.push_str("</tbody></table></div>");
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
    let mut body = String::from("<section class=\"set-index\"><h1>Magic Sets</h1><ul class=\"link-list\">");
    for s in v["sets"].as_array().cloned().unwrap_or_default() {
        let code = s["code"].as_str().unwrap_or("");
        let count = s["card_count"].as_i64().unwrap_or(0);
        body.push_str(&format!(
            "<li><a href=\"/set/{}\">{}</a> <span class=\"count\">({}, {} {})</span> <span class=\"meta\">{} · {}</span></li>",
            html_escape(code),
            html_escape(s["name"].as_str().unwrap_or("")),
            html_escape(&code.to_uppercase()),
            count,
            if count == 1 { "card" } else { "cards" },
            html_escape(s["released_at"].as_str().unwrap_or("")),
            html_escape(s["set_type"].as_str().unwrap_or(""))
        ));
    }
    body.push_str("</ul></section>");
    Ok((200, page_shell("Sets", &body)))
}

fn render_set_page(conn: &Connection, code: &str, missing_scans: bool) -> Result<(u16, String)> {
    let Some(v) = set_detail_value(conn, code)? else {
        return Ok((404, render_error_page("Set not found", &format!("No set with code {code}."))));
    };
    let count = v["card_count"].as_i64().unwrap_or(0);
    let mut body = format!(
        "<section class=\"set-detail\"><h1>{}</h1><p>{} contains {} {}.</p><p class=\"meta\">{} · Released: {} · {}</p>",
        html_escape(v["name"].as_str().unwrap_or("")),
        html_escape(v["name"].as_str().unwrap_or("")),
        count,
        if count == 1 { "card" } else { "cards" },
        html_escape(&v["code"].as_str().unwrap_or("").to_uppercase()),
        html_escape(v["released_at"].as_str().unwrap_or("")),
        html_escape(v["set_type"].as_str().unwrap_or(""))
    );
    if missing_scans {
        body.push_str("<p class=\"note\">No card images are bundled by this port, so every printing in this set is listed here.</p>");
    }
    body.push_str("<div class=\"table-wrap\"><table class=\"table\"><thead><tr><th scope=\"col\">No.</th><th scope=\"col\">Card</th><th scope=\"col\">Mana</th><th scope=\"col\">Type</th><th scope=\"col\">Rarity</th><th scope=\"col\">Artist</th><th scope=\"col\">USD</th></tr></thead><tbody>");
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
    body.push_str("</tbody></table></div></section>");
    Ok((200, page_shell(v["name"].as_str().unwrap_or("Set"), &body)))
}

fn render_formats_page(conn: &Connection) -> Result<(u16, String)> {
    let v = formats_value(conn)?;
    let mut body = String::from("<section class=\"format-index\"><h1>Magic Formats</h1><p>Magic has a lot of official and unofficial formats. This clean-room port carries local legality information for the following:</p><ul class=\"link-list\">");
    for f in v["formats"].as_array().cloned().unwrap_or_default() {
        body.push_str(&format!(
            "<li><a href=\"/format/{}\">{}</a> <span class=\"meta\">legal {} · banned {} · restricted {}</span></li>",
            html_escape(f["id"].as_str().unwrap_or("")),
            html_escape(f["name"].as_str().unwrap_or("")),
            f["legal_count"],
            f["banned_count"],
            f["restricted_count"]
        ));
    }
    body.push_str("</ul></section>");
    Ok((200, page_shell("Formats", &body)))
}

fn render_format_page(conn: &Connection, name: &str) -> Result<(u16, String)> {
    let Some(v) = format_detail_value(conn, name)? else {
        return Ok((404, render_error_page("Format not found", &format!("No format {name}."))));
    };
    let mut body = format!(
        "<section class=\"format-detail\"><h1>Formats — {} <span class=\"meta\">legal {} · banned {} · restricted {}</span></h1>",
        html_escape(v["name"].as_str().unwrap_or("")),
        v["legal_count"],
        v["banned_count"],
        v["restricted_count"]
    );
    for (key, title) in [("banned", "Banned cards"), ("restricted", "Restricted cards"), ("legal", "Legal cards")] {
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
            let help = syntax_help();
            let trimmed = help.strip_prefix("Search Help\n===========\n\n").unwrap_or(help);
            let mut html = String::from("<section class=\"help-page\"><h1>Search Help</h1><p>Here are some examples. Everything is case insensitive. All Unicode characters like \"Æ\" can be spelled with their plain equivalents like \"Ae\" as well.</p><p>Most syntax from other search engines works here. The clean-room port supports the fields and operators below.</p><pre class=\"syntax-help\">");
            html.push_str(&html_escape(trimmed));
            html.push_str("</pre></section>");
            ("Syntax", html)
        }
        "rules" => (
            "Rules",
            "<section class=\"help-page\"><h1>Rules</h1><p>The Comprehensive Rules text is not bundled by this port. The query engine follows the grammar on the <a href=\"/help/syntax\">Syntax help</a> page.</p></section>".to_string(),
        ),
        "contact" => (
            "Contact",
            "<section class=\"help-page\"><h1>Contact</h1><p>Local clean-room P29 port of taw/magic-search-engine / mtg.wtf. No network requests, no scraping, fixture or user-supplied data only.</p></section>".to_string(),
        ),
        _ => ("Help", "<section class=\"help-page\"><h1>Help</h1><p>Choose <a href=\"/help/syntax\">Syntax</a>.</p></section>".to_string()),
    };
    (200, page_shell(title, &body))
}

fn render_artists_page(conn: &Connection) -> Result<(u16, String)> {
    let mut stmt = conn.prepare(
        "SELECT artist, COUNT(DISTINCT oracle_id) FROM printings GROUP BY artist ORDER BY lower(artist), artist",
    )?;
    let rows: Vec<(String, i64)> = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut body = String::from("<section class=\"artist-index\"><h1>Artists</h1><ul class=\"link-list\">");
    for (artist, count) in rows {
        body.push_str(&format!(
            "<li><a href=\"/artist/{}\">{}</a> <span class=\"meta\">({} {})</span></li>",
            html_escape(&artist_slug(&artist)),
            html_escape(&artist),
            count,
            if count == 1 { "card" } else { "cards" }
        ));
    }
    body.push_str("</ul></section>");
    Ok((200, page_shell("Artists", &body)))
}

fn render_artist_page(conn: &Connection, slug: &str) -> Result<(u16, String)> {
    let mut stmt = conn.prepare("SELECT DISTINCT artist FROM printings ORDER BY lower(artist)")?;
    let artists: Vec<String> = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let Some(artist) = artists.into_iter().find(|a| artist_slug(a) == slug.to_lowercase()) else {
        return Ok((404, render_error_page("Artist not found", &format!("No artist with slug {slug}."))));
    };
    let mut stmt = conn.prepare(
        "SELECT s.name, s.code, c.name, c.mana_cost, c.type_line, p.set_code, p.collector_number \
         FROM printings p JOIN cards c ON c.oracle_id = p.oracle_id JOIN sets s ON s.code = p.set_code \
         WHERE p.artist = ?1 ORDER BY s.released_at DESC, c.name_folded, p.collector_number",
    )?;
    let rows: Vec<(String, String, String, String, String, String, String)> = stmt
        .query_map([&artist], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
            ))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let total = rows.len();
    let mut body = format!(
        "<section class=\"artist-detail\"><h1>{}</h1><p>{} drew {} {}.</p>",
        html_escape(&artist),
        html_escape(&artist),
        total,
        if total == 1 { "card" } else { "cards" }
    );
    let mut current_set = String::new();
    for (set_name, _set_code, card_name, mana, type_line, set_code, number) in rows {
        if set_name != current_set {
            if !current_set.is_empty() {
                body.push_str("</ul>");
            }
            body.push_str(&format!("<h2>{}</h2><ul class=\"card-list compact\">", html_escape(&set_name)));
            current_set = set_name;
        }
        body.push_str(&format!(
            "<li><a href=\"/card/{}/{}\">{}</a> <span class=\"mana\">{}</span> <span class=\"meta\">{}</span></li>",
            html_escape(&set_code),
            html_escape(&number),
            html_escape(&card_name),
            html_escape(&mana),
            html_escape(&type_line)
        ));
    }
    if !current_set.is_empty() {
        body.push_str("</ul>");
    }
    body.push_str("</section>");
    Ok((200, page_shell(&artist, &body)))
}

fn checked_attr(selected: bool) -> &'static str {
    if selected {
        " checked"
    } else {
        ""
    }
}

fn render_settings_page(view: &str, export: &str) -> (u16, String) {
    let views = [
        ("default", "Card Details (view:default)"),
        ("full", "Full Details (view:full)"),
        ("images", "Images Only (view:images)"),
        ("text", "Text Only (view:text)"),
        ("checklist", "Checklist (view:checklist)"),
    ];
    let exports = [
        ("text", "Text (.txt) — All information included"),
        ("names", "Card names only (.txt)"),
        ("arena", "Arena style (.txt) — Archidekt, Moxfield"),
        ("csv", "CSV (.csv)"),
    ];
    let mut body = String::from("<section class=\"settings-page\"><h1>Settings</h1><form class=\"settings-form\" action=\"/settings\" method=\"post\"><fieldset><legend>Choose default view</legend><p class=\"meta\">You can override it with view: query, or with a view=&lt;mode&gt; query parameter.</p>");
    for (val, label) in views {
        body.push_str(&format!(
            "<label class=\"radio-row\"><input type=\"radio\" name=\"default_view\" value=\"{}\"{}> {}</label>",
            val,
            checked_attr(view == val),
            html_escape(label)
        ));
    }
    body.push_str("</fieldset><fieldset><legend>Choose the deck export format to offer first</legend>");
    for (val, label) in exports {
        body.push_str(&format!(
            "<label class=\"radio-row\"><input type=\"radio\" name=\"default_deck_export\" value=\"{}\"{}> {}</label>",
            val,
            checked_attr(export == val),
            html_escape(label)
        ));
    }
    body.push_str("</fieldset><button class=\"btn-outline\" type=\"submit\">Save settings</button></form><p class=\"meta\">Preferences are stored in cookies for this browser. This local port implements the core text, names, arena and CSV deck exports; upstream-only deck export formats are not bundled.</p></section>");
    (200, page_shell("Settings", &body))
}

fn deck_category(card: &Card) -> &'static str {
    for t in &card.types {
        match t.to_lowercase().as_str() {
            "creature" => return "Creature",
            "planeswalker" => return "Planeswalker",
            "instant" => return "Instant",
            "sorcery" => return "Sorcery",
            "enchantment" => return "Enchantment",
            "artifact" => return "Artifact",
            "battle" => return "Battle",
            "land" => return "Land",
            _ => {}
        }
    }
    "Other"
}

fn render_deck_groups(
    body: &mut String,
    groups: &[Vec<Value>],
    side: bool,
    categories: &[&str],
) {
    for (i, entries) in groups.iter().enumerate() {
        if entries.is_empty() {
            continue;
        }
        let sum: u64 = entries.iter().filter_map(|e| e["quantity"].as_u64()).sum();
        let heading = if side {
            format!("Sideboard · {} ({})", categories[i], sum)
        } else {
            format!("{} ({})", categories[i], sum)
        };
        body.push_str(&format!("<h2>{}</h2><ul class=\"deck-list card-list compact\">", html_escape(&heading)));
        for e in entries {
            body.push_str(&format!(
                "<li class=\"deck-entry\" data-count=\"{}\" data-name=\"{}\" data-set=\"{}\" data-number=\"{}\" data-sideboard=\"{}\"><span class=\"deck-qty\">{}</span> <a href=\"{}\">{}</a> <span class=\"mana\">{}</span> <span class=\"meta\">{}</span></li>",
                e["quantity"],
                html_escape(e["name"].as_str().unwrap_or("")),
                html_escape(e["set"].as_str().unwrap_or("")),
                html_escape(e["number"].as_str().unwrap_or("")),
                if side { "true" } else { "false" },
                e["quantity"],
                html_escape(e["path"].as_str().unwrap_or("#")),
                html_escape(e["name"].as_str().unwrap_or("")),
                html_escape(e["mana"].as_str().unwrap_or("")),
                html_escape(e["type_line"].as_str().unwrap_or(""))
            ));
        }
        body.push_str("</ul>");
    }
}

fn render_deck_visualize_page(
    conn: &Connection,
    submitted: Option<&str>,
    default_export: &str,
) -> Result<(u16, String)> {
    let categories = ["Creature", "Planeswalker", "Instant", "Sorcery", "Enchantment", "Artifact", "Battle", "Land", "Other"];
    let mut main_groups: Vec<Vec<Value>> = vec![Vec::new(); categories.len()];
    let mut side_groups: Vec<Vec<Value>> = vec![Vec::new(); categories.len()];
    let mut unknown: Vec<String> = Vec::new();
    let mut error_note = String::new();
    if let Some(text) = submitted {
        let lines = parse_decklist(text);
        if lines.is_empty() && !text.trim().is_empty() {
            error_note = "No decklist lines could be parsed. Use lines like `4 Lightning Bolt`.".into();
        } else if text.trim().is_empty() {
            error_note = "Paste a decklist or choose a text file, then submit.".into();
        }
        for line in lines {
            let escaped_name = line.name.replace('"', "");
            let q = format!("name=\"{escaped_name}\"");
            let hit = search_query(conn, &q, 0).ok().and_then(|o| o.hits.into_iter().next());
            let Some(hit) = hit else {
                unknown.push(format!("{} {}", line.quantity, line.name));
                continue;
            };
            let printing = match (&line.set, &line.number) {
                (Some(set), Some(num)) => hit
                    .printings
                    .iter()
                    .find(|p| p.set.eq_ignore_ascii_case(set) && p.collector_number == *num)
                    .cloned()
                    .or_else(|| {
                        hit.printings
                            .iter()
                            .find(|p| p.set.eq_ignore_ascii_case(set))
                            .cloned()
                    })
                    .unwrap_or_else(|| hit.printing.clone()),
                (Some(set), None) => hit
                    .printings
                    .iter()
                    .find(|p| p.set.eq_ignore_ascii_case(set))
                    .cloned()
                    .unwrap_or_else(|| hit.printing.clone()),
                _ => hit.printing.clone(),
            };
            let cat = deck_category(&hit.card);
            let idx = categories.iter().position(|c| *c == cat).unwrap_or(categories.len() - 1);
            let entry = json!({
                "quantity": line.quantity,
                "name": hit.card.name,
                "mana": hit.card.mana_cost,
                "type_line": hit.card.type_line,
                "path": card_path(&printing),
                "set": printing.set.to_lowercase(),
                "number": printing.collector_number
            });
            if line.sideboard {
                side_groups[idx].push(entry);
            } else {
                main_groups[idx].push(entry);
            }
        }
    }
    let mut body = String::from("<section class=\"deck-visualizer\"><h1>Deck visualizer</h1>");
    if submitted.is_some() && (main_groups.iter().any(|g| !g.is_empty()) || side_groups.iter().any(|g| !g.is_empty())) {
        body.push_str("<section class=\"deck-result\" aria-label=\"Parsed decklist\">");
        render_deck_groups(&mut body, &main_groups, false, &categories);
        render_deck_groups(&mut body, &side_groups, true, &categories);
        if !unknown.is_empty() {
            body.push_str(&format!(
                "<p class=\"note\">{} line(s) not found in the local index: {}</p>",
                unknown.len(),
                html_escape(&unknown.join(", "))
            ));
        }
        body.push_str("</section>");
        let exports = [("text", "Text"), ("names", "Card names only"), ("arena", "Arena style"), ("csv", "CSV")];
        let selected = if exports.iter().any(|(v, _)| *v == default_export) { default_export } else { "text" };
        body.push_str("<section class=\"deck-export\"><h2>Export deck</h2><div class=\"export-row\"><label for=\"deck-export-format\">Format</label><select id=\"deck-export-format\">");
        for (val, label) in exports {
            body.push_str(&format!(
                "<option value=\"{}\"{}>{}</option>",
                val,
                if val == selected { " selected" } else { "" },
                label
            ));
        }
        body.push_str("</select><button type=\"button\" class=\"btn-outline\" id=\"deck-copy\">Copy</button><button type=\"button\" class=\"btn-outline\" id=\"deck-download\">Download</button></div><label class=\"sr-only\" for=\"deck-export-output\">Deck export text</label><textarea id=\"deck-export-output\" class=\"export-output\" rows=\"6\" readonly></textarea><p id=\"deck-export-status\" class=\"meta\" role=\"status\" aria-live=\"polite\"></p></section>");
    }
    if !error_note.is_empty() {
        body.push_str(&format!("<p class=\"error-box\">{}</p>", html_escape(&error_note)));
    }
    let deck_value = submitted.unwrap_or("");
    body.push_str("<section class=\"deck-form\"><h2>Paste or upload a deck</h2><form class=\"deck-submit\" action=\"/deck/visualize\" method=\"post\"><label for=\"deck\">Decklist</label><textarea id=\"deck\" name=\"deck\" rows=\"8\" placeholder=\"60 Mountain&#10;&#10;Sideboard&#10;&#10;15 Island\">");
    body.push_str(&html_escape(deck_value));
    body.push_str("</textarea><div class=\"deck-upload\"><label for=\"deck_upload\">Upload</label><input id=\"deck_upload\" name=\"deck_upload\" type=\"file\" accept=\".txt,.dec,.deck,text/plain\"><button class=\"btn-outline\" type=\"submit\">Submit</button></div></form></section>");
    body.push_str("<p class=\"meta\">Decklists are parsed locally against the embedded card index; nothing is uploaded to a network service.</p></section>");
    Ok((200, page_shell("Deck Visualizer", &body)))
}

fn render_placeholder_page(title: &str, intro: &str) -> (u16, String) {
    let body = format!(
        "<section class=\"placeholder-page\"><h1>{}</h1><p>{}</p><p>This clean-room port ships only card, set and format fixture data; sealed product, booster pack, preconstructed deck and limited-format catalogues are not bundled.</p><p><a href=\"/set\">Browse sets</a> · <a href=\"/card\">Search cards</a> · <a href=\"/deck/visualize\">Deck visualizer</a></p></section>",
        html_escape(title),
        html_escape(intro)
    );
    (200, page_shell(title, &body))
}

fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    let raw = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in raw.split(';') {
        let part = part.trim();
        if let Some((k, v)) = part.split_once('=') {
            if k.trim() == name {
                return Some(v.trim().to_string());
            }
        }
    }
    None
}

async fn http_search_page(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<SearchParams>,
) -> Response {
    let default_view = cookie_value(&headers, "p29_view");
    let result: Result<(u16, String)> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        render_search_page(&conn, &params, default_view.as_deref())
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
    let body = "<section class=\"help-page\"><h1>About this port</h1><p>Clean-room single-binary parity port of taw/magic-search-engine (mtg.wtf) for local card search, card detail, set and format pages, prices display, random card, autocomplete, artists, settings and a local deck visualizer. Data comes only from the embedded fixture or user-supplied imports; no network, scraping, or Ruby on Rails runtime.</p><p>Query examples: <code>lightning</code>, <code>t:goblin -mv=2</code>, <code>c=wu o:\"draw a card\"</code>, <code>f:modern r>=rare</code>, <code>!Lightning Bolt</code>, <code>o:\"~ deals 3 damage\"</code>.</p></section>";
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        page_shell("About", body),
    )
        .into_response()
}

fn html_response(code: u16, html: String) -> Response {
    (
        StatusCode::from_u16(code).unwrap_or(StatusCode::OK),
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        html,
    )
        .into_response()
}

async fn http_artists_page(State(state): State<AppState>) -> Response {
    let result: Result<(u16, String)> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        render_artists_page(&conn)
    })();
    match result {
        Ok((code, html)) => html_response(code, html),
        Err(e) => err_response(e),
    }
}

async fn http_artist_page(
    State(state): State<AppState>,
    AxPath(slug): AxPath<String>,
) -> Response {
    let result: Result<(u16, String)> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        render_artist_page(&conn, &slug)
    })();
    match result {
        Ok((code, html)) => html_response(code, html),
        Err(e) => err_response(e),
    }
}

#[derive(Debug, Deserialize, Default)]
struct SettingsForm {
    default_view: Option<String>,
    default_deck_export: Option<String>,
}

async fn http_settings_page(headers: HeaderMap) -> Response {
    let view = cookie_value(&headers, "p29_view").unwrap_or_else(|| "default".into());
    let export = cookie_value(&headers, "p29_deck_export").unwrap_or_else(|| "text".into());
    let (code, html) = render_settings_page(&view, &export);
    html_response(code, html)
}

async fn http_settings_post(Form(form): Form<SettingsForm>) -> Response {
    let view = form.default_view.unwrap_or_else(|| "default".into());
    let export = form.default_deck_export.unwrap_or_else(|| "text".into());
    let valid_views = ["default", "full", "images", "text", "checklist"];
    let valid_exports = ["text", "names", "arena", "csv"];
    if !valid_views.contains(&view.as_str()) || !valid_exports.contains(&export.as_str()) {
        let html = render_error_page("Settings error", "Invalid settings value.");
        return html_response(400, html);
    }
    let mut resp = (
        StatusCode::SEE_OTHER,
        [(header::LOCATION, "/settings")],
        "saved settings",
    )
        .into_response();
    for cookie in [
        format!("p29_view={view}; Path=/; SameSite=Lax; Max-Age=31536000"),
        format!("p29_deck_export={export}; Path=/; SameSite=Lax; Max-Age=31536000"),
    ] {
        if let Ok(v) = axum::http::HeaderValue::from_str(&cookie) {
            resp.headers_mut().append(header::SET_COOKIE, v);
        }
    }
    resp
}

#[derive(Debug, Deserialize, Default)]
struct DeckForm {
    deck: Option<String>,
}

async fn http_deck_visualize_get(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    let export = cookie_value(&headers, "p29_deck_export").unwrap_or_else(|| "text".into());
    let result: Result<(u16, String)> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        render_deck_visualize_page(&conn, None, &export)
    })();
    match result {
        Ok((code, html)) => html_response(code, html),
        Err(e) => err_response(e),
    }
}

async fn http_deck_visualize_post(
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(form): Form<DeckForm>,
) -> Response {
    let export = cookie_value(&headers, "p29_deck_export").unwrap_or_else(|| "text".into());
    let result: Result<(u16, String)> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        render_deck_visualize_page(&conn, Some(form.deck.as_deref().unwrap_or("")), &export)
    })();
    match result {
        Ok((code, html)) => html_response(code, html),
        Err(e) => err_response(e),
    }
}

async fn http_deck_page() -> Response {
    let (code, html) = render_placeholder_page(
        "Preconstructed Decks",
        "mtg.wtf lists preconstructed decks for each set; this fixture does not include deck lists.",
    );
    html_response(code, html)
}

async fn http_sealed_page() -> Response {
    let (code, html) = render_placeholder_page(
        "Sealed",
        "mtg.wtf lists sealed product offerings; this fixture does not include sealed product data.",
    );
    html_response(code, html)
}

async fn http_pack_page() -> Response {
    let (code, html) = render_placeholder_page(
        "Packs",
        "mtg.wtf lists booster pack contents; this fixture does not include booster pack data.",
    );
    html_response(code, html)
}

async fn http_product_page() -> Response {
    let (code, html) = render_placeholder_page(
        "Sealed Products",
        "mtg.wtf lists sealed products; this fixture does not include product data.",
    );
    html_response(code, html)
}

async fn http_limited_format_page() -> Response {
    let (code, html) = render_placeholder_page(
        "Limited Formats",
        "mtg.wtf lists limited formats for sets; this fixture does not include limited-format data.",
    );
    html_response(code, html)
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
        .route("/artist", get(http_artists_page))
        .route("/artist/{slug}", get(http_artist_page))
        .route("/settings", get(http_settings_page).post(http_settings_post))
        .route("/deck/visualize", get(http_deck_visualize_get).post(http_deck_visualize_post))
        .route("/deck", get(http_deck_page))
        .route("/sealed", get(http_sealed_page))
        .route("/pack", get(http_pack_page))
        .route("/product", get(http_product_page))
        .route("/limited_format", get(http_limited_format_page))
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

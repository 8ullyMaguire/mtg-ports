//! P30 — port-p30-mtg-hunter single binary.
//!
//! Lightweight clean-room mtg-hunter parity port: local SQLite/FTS5 card
//! database, faceted search/browser API, card detail, batch import/export,
//! local deals and saved hunter alerts; CLI + HTTP + embedded UI.

use anyhow::{Context, Result};
use axum::body::Bytes;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Json, Router};
use clap::{Args as ClapArgs, Parser as ClapParser, Subcommand};
use port_core::{health_payload, resolve_data_dir, sha256_hex};
use port_p30_mtg_hunter::{
    card_detail_db, check_alert, check_all_alerts, create_alert, deals_db,
    delete_alert, export_payload, facets_db, fixture_hashes, import_payload, list_alerts,
    open_store, provenance_entries, search_db, status_counts, AlertSpec, DealQuery, SearchQuery,
    ATTRIBUTION, FIXTURE_CARDS, PORT_ID, ROUTE_COUNT,
};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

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
    name = "port-p30-mtg-hunter",
    version,
    about = "Local clean-room mtg-hunter card database/browser parity port"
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

#[derive(ClapArgs, Clone, Debug, Default)]
struct SearchArgs {
    #[arg(long = "q", alias = "query")]
    q: Option<String>,
    #[arg(long)]
    oracle: Option<String>,
    #[arg(long)]
    flavor: Option<String>,
    #[arg(long = "type")]
    type_q: Option<String>,
    #[arg(long, default_value = "and")]
    q_op: String,
    #[arg(long, default_value = "and")]
    oracle_op: String,
    #[arg(long, default_value = "and")]
    flavor_op: String,
    #[arg(long, default_value = "and")]
    type_op_q: String,
    #[arg(long, aliases = ["colors", "colour", "colours"], value_delimiter = ',')]
    color: Vec<String>,
    #[arg(long, default_value = "and")]
    color_op: String,
    #[arg(long)]
    color_only: bool,
    #[arg(long, value_delimiter = ',')]
    identity: Vec<String>,
    #[arg(long, default_value = "and")]
    identity_op: String,
    #[arg(long)]
    identity_only: bool,
    #[arg(long, value_delimiter = ',')]
    power: Vec<String>,
    #[arg(long, default_value = "and")]
    power_op: String,
    #[arg(long, value_delimiter = ',')]
    toughness: Vec<String>,
    #[arg(long, default_value = "and")]
    toughness_op: String,
    #[arg(long, value_delimiter = ',')]
    rarity: Vec<String>,
    #[arg(long, default_value = "and")]
    rarity_op: String,
    #[arg(long, value_delimiter = ',')]
    set: Vec<String>,
    #[arg(long, default_value = "and")]
    set_op: String,
    #[arg(long, value_delimiter = ',')]
    format: Vec<String>,
    #[arg(long, default_value = "and")]
    format_op: String,
    #[arg(long = "banned-restricted", value_delimiter = ',')]
    banned_restricted: Vec<String>,
    #[arg(long, default_value = "and")]
    banned_op: String,
    #[arg(long = "types", value_delimiter = ',')]
    types: Vec<String>,
    #[arg(long = "type-op", default_value = "and")]
    type_op: String,
    #[arg(long, value_delimiter = ',')]
    supertype: Vec<String>,
    #[arg(long, default_value = "and")]
    supertype_op: String,
    #[arg(long, value_delimiter = ',')]
    subtype: Vec<String>,
    #[arg(long, default_value = "and")]
    subtype_op: String,
    #[arg(long, value_delimiter = ',')]
    symbol: Vec<String>,
    #[arg(long, default_value = "and")]
    symbol_op: String,
    #[arg(long = "mana-cost", value_delimiter = ',')]
    mana_cost: Vec<String>,
    #[arg(long, default_value = "and")]
    mana_cost_op: String,
    #[arg(long, value_delimiter = ',')]
    artist: Vec<String>,
    #[arg(long, default_value = "and")]
    artist_op: String,
    #[arg(long = "colour-count", value_delimiter = ',')]
    colour_count: Vec<i64>,
    #[arg(long = "colour-count-op", default_value = "and")]
    colour_count_op: String,
    #[arg(long)]
    cmc_min: Option<f64>,
    #[arg(long)]
    cmc_max: Option<f64>,
    #[arg(long)]
    paper_min: Option<f64>,
    #[arg(long)]
    paper_max: Option<f64>,
    #[arg(long)]
    mtgo_min: Option<f64>,
    #[arg(long)]
    mtgo_max: Option<f64>,
    #[arg(long)]
    sort: Option<String>,
    #[arg(long)]
    order: Option<String>,
    #[arg(long)]
    page: Option<usize>,
    #[arg(long)]
    limit: Option<usize>,
}

impl SearchArgs {
    fn into_query(self) -> SearchQuery {
        SearchQuery {
            q: self.q,
            oracle: self.oracle,
            flavor: self.flavor,
            type_q: self.type_q,
            q_op: self.q_op,
            oracle_op: self.oracle_op,
            flavor_op: self.flavor_op,
            type_op_q: self.type_op_q,
            colors: self.color,
            color_op: self.color_op,
            color_only: self.color_only,
            color_identities: self.identity,
            identity_op: self.identity_op,
            identity_only: self.identity_only,
            powers: self.power,
            power_op: self.power_op,
            toughnesses: self.toughness,
            toughness_op: self.toughness_op,
            rarities: self.rarity,
            rarity_op: self.rarity_op,
            sets: self.set,
            set_op: self.set_op,
            formats: self.format,
            format_op: self.format_op,
            banned_restricted: self.banned_restricted,
            banned_op: self.banned_op,
            types: self.types,
            type_op: self.type_op,
            supertypes: self.supertype,
            supertype_op: self.supertype_op,
            subtypes: self.subtype,
            subtype_op: self.subtype_op,
            symbols: self.symbol,
            symbol_op: self.symbol_op,
            mana_costs: self.mana_cost,
            mana_cost_op: self.mana_cost_op,
            artists: self.artist,
            artist_op: self.artist_op,
            colour_counts: self.colour_count,
            colour_count_op: self.colour_count_op,
            cmc_min: self.cmc_min,
            cmc_max: self.cmc_max,
            paper_min: self.paper_min,
            paper_max: self.paper_max,
            mtgo_min: self.mtgo_min,
            mtgo_max: self.mtgo_max,
            sort: self.sort.unwrap_or_default(),
            order: self.order.unwrap_or_default(),
            page: self.page.unwrap_or(1),
            limit: self.limit.unwrap_or(12),
        }
    }
}

#[derive(ClapArgs, Clone, Debug, Default)]
struct DealArgs {
    #[arg(long)]
    max_price: Option<f64>,
    #[arg(long)]
    min_savings: Option<f64>,
    #[arg(long, default_value = "paper")]
    mode: String,
    #[arg(long)]
    foil: bool,
    #[arg(long = "set")]
    set_code: Option<String>,
    #[arg(long)]
    rarity: Option<String>,
    #[arg(long, default_value_t = 20)]
    limit: usize,
}

impl DealArgs {
    fn into_query(self) -> DealQuery {
        DealQuery {
            max_price: self.max_price,
            min_savings: self.min_savings,
            mode: self.mode,
            foil: self.foil,
            set_code: self.set_code,
            rarity: self.rarity,
            limit: self.limit,
        }
    }
}

#[derive(Subcommand)]
enum AlertCommand {
    List,
    Create {
        #[arg(long)]
        name: String,
        #[arg(long)]
        max_price: Option<f64>,
        #[command(flatten)]
        filters: SearchArgs,
    },
    Check {
        #[arg(long)]
        id: Option<i64>,
    },
    Delete { id: i64 },
}

#[derive(Subcommand)]
enum Command {
    Serve {
        #[arg(long, default_value = "127.0.0.1:18330")]
        addr: String,
    },
    Import {
        file: PathBuf,
        #[arg(long)]
        source: Option<String>,
    },
    Export {
        out: PathBuf,
    },
    Status,
    Provenance,
    Search {
        #[arg(value_name = "QUERY")]
        query: Option<String>,
        #[command(flatten)]
        filters: SearchArgs,
    },
    Facets {
        #[arg(value_name = "QUERY")]
        query: Option<String>,
        #[command(flatten)]
        filters: SearchArgs,
    },
    Card {
        ident: String,
    },
    Deals(DealArgs),
    Alerts {
        #[command(subcommand)]
        action: AlertCommand,
    },
}

fn print_json(value: &Value) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

fn read_import_file(path: &Path) -> Result<String> {
    if path == Path::new("-") {
        use std::io::Read;
        let mut s = String::new();
        std::io::stdin()
            .read_to_string(&mut s)
            .context("bad_request: cannot read stdin")?;
        Ok(s)
    } else {
        fs::read_to_string(path)
            .with_context(|| format!("bad_request: cannot read import file {}", path.display()))
    }
}

fn import_file(conn: &Connection, data_dir: &Path, path: &Path, source: Option<&str>) -> Result<Value> {
    let raw = read_import_file(path)?;
    let default_source = if path == Path::new("-") {
        "stdin".to_string()
    } else {
        format!("file:{}", path.display())
    };
    let source = source.map(|s| s.to_string()).unwrap_or(default_source);
    import_payload(conn, data_dir, &raw, &source)
}

fn write_export_file(conn: &Connection, out: &Path) -> Result<Value> {
    let payload = export_payload(conn)?;
    let text = serde_json::to_string_pretty(&payload)? + "\n";
    if out == Path::new("-") {
        print!("{text}");
    } else {
        if let Some(parent) = out.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .with_context(|| format!("bad_request: cannot create {}", parent.display()))?;
            }
        }
        fs::write(out, text.as_bytes())
            .with_context(|| format!("bad_request: cannot write export file {}", out.display()))?;
    }
    let cards = payload["cards"].as_array().map(|a| a.len()).unwrap_or(0);
    Ok(json!({
        "object": "card_export",
        "exported": true,
        "cards": cards,
        "sha256": sha256_hex(text.as_bytes()),
        "bytes": text.len(),
        "path": out.display().to_string()
    }))
}

fn status_json(conn: &Connection, data_dir: &Path) -> Result<Value> {
    let counts = status_counts(conn)?;
    let hashes: Vec<Value> = fixture_hashes()
        .into_iter()
        .map(|(name, sha, bytes)| json!({"name": name, "sha256": sha, "bytes": bytes}))
        .collect();
    Ok(json!({
        "object": "status",
        "port": PORT_ID,
        "version": env!("CARGO_PKG_VERSION"),
        "runtime": "rust-single-binary",
        "cards": counts.cards,
        "printings": counts.printings,
        "rulings": counts.rulings,
        "legalities": counts.legalities,
        "imports": counts.imports,
        "alerts": counts.alerts,
        "alert_matches": counts.alert_matches,
        "routes": ROUTE_COUNT,
        "ui_assets": port_ui::asset_count() + CrateAssets::iter().count(),
        "shared_ui_assets": port_ui::asset_count(),
        "fixture_hashes": hashes,
        "attribution": ATTRIBUTION,
        "network": "disabled",
        "data_dir": data_dir.display().to_string()
    }))
}

fn run_command(conn: &Connection, data_dir: &Path, command: Command) -> Result<()> {
    match command {
        Command::Serve { addr } => {
            let serve_conn = open_store(data_dir)?;
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(serve(serve_conn, data_dir, &addr))?;
        }
        Command::Import { file, source } => {
            let result = import_file(conn, data_dir, &file, source.as_deref())?;
            print_json(&result)?;
        }
        Command::Export { out } => {
            let result = write_export_file(conn, &out)?;
            print_json(&result)?;
        }
        Command::Status => {
            print_json(&status_json(conn, data_dir)?)?;
        }
        Command::Provenance => {
            let entries = provenance_entries(data_dir)?;
            print_json(&json!({"object": "provenance", "count": entries.len(), "entries": entries}))?;
        }
        Command::Search { query, mut filters } => {
            if filters.q.is_none() {
                filters.q = query;
            }
            print_json(&search_db(conn, filters.into_query())?)?;
        }
        Command::Facets { query, mut filters } => {
            if filters.q.is_none() {
                filters.q = query;
            }
            print_json(&facets_db(conn, filters.into_query())?)?;
        }
        Command::Card { ident } => {
            print_json(&card_detail_db(conn, &ident)?)?;
        }
        Command::Deals(args) => {
            print_json(&deals_db(conn, Some(args.into_query()))?)?;
        }
        Command::Alerts { action } => match action {
            AlertCommand::List => {
                print_json(&list_alerts(conn)?)?;
            }
            AlertCommand::Create {
                name,
                max_price,
                filters,
            } => {
                let spec = AlertSpec {
                    name,
                    query: filters.into_query(),
                    max_price,
                };
                print_json(&create_alert(conn, spec)?)?;
            }
            AlertCommand::Check { id } => {
                let result = match id {
                    Some(id) => check_alert(conn, id)?,
                    None => check_all_alerts(conn)?,
                };
                print_json(&result)?;
            }
            AlertCommand::Delete { id } => {
                print_json(&delete_alert(conn, id)?)?;
            }
        },
    }
    Ok(())
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    let data_dir = resolve_data_dir(PORT_ID, cli.data_dir.as_deref())?;
    let conn = open_store(&data_dir)?;
    if let Some(path) = cli.import.as_deref() {
        let result = import_file(&conn, &data_dir, path, None)?;
        if cli.command.is_none() {
            print_json(&result)?;
        }
    }
    if let Some(command) = cli.command {
        run_command(&conn, &data_dir, command)?;
    } else if cli.import.is_none() && cli.export.is_none() {
        print_json(&status_json(&conn, &data_dir)?)?;
    }
    if let Some(out) = cli.export.as_deref() {
        let result = write_export_file(&conn, out)?;
        print_json(&result)?;
    }
    Ok(())
}

fn main() {
    if let Err(err) = run() {
        eprintln!("error: {err:#}");
        std::process::exit(1);
    }
}

// ---------------------------------------------------------------------------
// HTTP helpers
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
    let msg = format!("{err:#}");
    let (status, code) = if msg.starts_with("bad_query") {
        (StatusCode::BAD_REQUEST, "bad_query")
    } else if msg.starts_with("bad_import") {
        (StatusCode::BAD_REQUEST, "bad_import")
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
            "png" => "image/png",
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
        error_json(404, "not_found", &format!("no route or asset for /{normalized}")),
    )
}

fn parse_bool_param(value: &str) -> Result<bool, ApiError> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(true),
        "0" | "false" | "no" | "off" | "" => Ok(false),
        _ => Err(api_err(
            StatusCode::BAD_REQUEST,
            "bad_query",
            &format!("bad_query: invalid boolean `{value}`"),
        )),
    }
}

fn parse_num<T: std::str::FromStr>(params: &HashMap<String, String>, key: &str) -> Result<Option<T>, ApiError> {
    match params.get(key) {
        None => Ok(None),
        Some(v) if v.trim().is_empty() => Ok(None),
        Some(v) => v
            .trim()
            .parse::<T>()
            .map(Some)
            .map_err(|_| api_err(StatusCode::BAD_REQUEST, "bad_query", &format!("bad_query: invalid {key} `{v}`"))),
    }
}

fn list_param(params: &HashMap<String, String>, keys: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    for key in keys {
        if let Some(v) = params.get(*key) {
            for part in v.split(',') {
                let part = part.trim();
                if !part.is_empty() {
                    out.push(part.to_string());
                }
            }
        }
    }
    out
}

fn string_param(params: &HashMap<String, String>, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(v) = params.get(*key) {
            if !v.trim().is_empty() {
                return Some(v.clone());
            }
        }
    }
    None
}

fn op_param(params: &HashMap<String, String>, keys: &[&str]) -> String {
    string_param(params, keys).unwrap_or_else(|| "and".to_string())
}

fn search_query_from_params(params: &HashMap<String, String>) -> Result<SearchQuery, ApiError> {
    let mut q = SearchQuery::default();
    q.q = string_param(params, &["q", "query"]);
    q.oracle = string_param(params, &["oracle", "oracle_text"]);
    q.flavor = string_param(params, &["flavor", "flavour"]);
    q.type_q = string_param(params, &["type"]);
    q.q_op = op_param(params, &["q_op", "query_op"]);
    q.oracle_op = op_param(params, &["oracle_op"]);
    q.flavor_op = op_param(params, &["flavor_op", "flavour_op"]);
    q.type_op_q = op_param(params, &["type_op_q", "type_text_op"]);
    q.colors = list_param(params, &["color", "colors", "colour"]);
    q.color_op = op_param(params, &["color_op", "colour_op"]);
    if let Some(v) = string_param(params, &["color_only", "colour_only", "only"]) {
        q.color_only = parse_bool_param(&v)?;
    }
    q.color_identities = list_param(params, &["identity", "color_identity", "colour_identity"]);
    q.identity_op = op_param(params, &["identity_op"]);
    if let Some(v) = string_param(params, &["identity_only"]) {
        q.identity_only = parse_bool_param(&v)?;
    }
    q.powers = list_param(params, &["power", "powers"]);
    q.power_op = op_param(params, &["power_op"]);
    q.toughnesses = list_param(params, &["toughness", "toughnesses"]);
    q.toughness_op = op_param(params, &["toughness_op"]);
    q.rarities = list_param(params, &["rarity", "rarities"]);
    q.rarity_op = op_param(params, &["rarity_op"]);
    q.sets = list_param(params, &["set", "sets"]);
    q.set_op = op_param(params, &["set_op"]);
    q.formats = list_param(params, &["format", "formats"]);
    q.format_op = op_param(params, &["format_op"]);
    q.banned_restricted = list_param(params, &["banned_restricted", "banned"]);
    q.banned_op = op_param(params, &["banned_op"]);
    q.types = list_param(params, &["types", "card_type"]);
    q.type_op = op_param(params, &["types_op", "type_op"]);
    q.supertypes = list_param(params, &["supertype", "supertypes"]);
    q.supertype_op = op_param(params, &["supertype_op"]);
    q.subtypes = list_param(params, &["subtype", "subtypes"]);
    q.subtype_op = op_param(params, &["subtype_op"]);
    q.symbols = list_param(params, &["symbol", "symbols"]);
    q.symbol_op = op_param(params, &["symbol_op"]);
    q.mana_costs = list_param(params, &["mana_cost", "mana_costs"]);
    q.mana_cost_op = op_param(params, &["mana_cost_op"]);
    q.artists = list_param(params, &["artist", "artists"]);
    q.artist_op = op_param(params, &["artist_op"]);
    for key in ["colour_count", "colour_counts", "color_count"] {
        if let Some(v) = string_param(params, &[key]) {
            for part in v.split(',') {
                if part.trim().is_empty() {
                    continue;
                }
                let n = part.trim().parse::<i64>().map_err(|_| {
                    api_err(
                        StatusCode::BAD_REQUEST,
                        "bad_query",
                        &format!("bad_query: invalid colour_count `{part}`"),
                    )
                })?;
                q.colour_counts.push(n);
            }
        }
    }
    q.colour_count_op = op_param(params, &["colour_count_op"]);
    q.cmc_min = parse_num::<f64>(params, "cmc_min")?;
    q.cmc_max = parse_num::<f64>(params, "cmc_max")?;
    q.paper_min = parse_num::<f64>(params, "paper_min")?;
    q.paper_max = parse_num::<f64>(params, "paper_max")?;
    q.mtgo_min = parse_num::<f64>(params, "mtgo_min")?;
    q.mtgo_max = parse_num::<f64>(params, "mtgo_max")?;
    q.sort = string_param(params, &["sort"]).unwrap_or_default();
    q.order = string_param(params, &["order"]).unwrap_or_default();
    q.page = parse_num::<usize>(params, "page")?.unwrap_or(1);
    q.limit = parse_num::<usize>(params, "limit")?.unwrap_or(12);
    Ok(q)
}

fn deal_query_from_params(params: &HashMap<String, String>) -> Result<DealQuery, ApiError> {
    let mut q = DealQuery::default();
    q.max_price = parse_num::<f64>(params, "max_price")?;
    q.min_savings = parse_num::<f64>(params, "min_savings")?;
    q.mode = string_param(params, &["mode"]).unwrap_or_else(|| "paper".to_string());
    if let Some(v) = string_param(params, &["foil"]) {
        q.foil = parse_bool_param(&v)?;
    }
    q.set_code = string_param(params, &["set", "set_code"]);
    q.rarity = string_param(params, &["rarity"]);
    q.limit = parse_num::<usize>(params, "limit")?.unwrap_or(20);
    Ok(q)
}

// ---------------------------------------------------------------------------
// HTTP handlers
// ---------------------------------------------------------------------------

async fn http_healthz(State(state): State<AppState>) -> Json<Value> {
    let conn = state.db.lock().unwrap();
    let counts = status_counts(&conn).unwrap_or_default();
    let hashes: Vec<Value> = fixture_hashes()
        .into_iter()
        .map(|(name, sha, bytes)| json!({"name": name, "sha256": sha, "bytes": bytes}))
        .collect();
    Json(health_payload(
        PORT_ID,
        json!({
            "cards": counts.cards,
            "printings": counts.printings,
            "rulings": counts.rulings,
            "legalities": counts.legalities,
            "imports": counts.imports,
            "alerts": counts.alerts,
            "alert_matches": counts.alert_matches,
            "routes": ROUTE_COUNT,
            "ui_assets": port_ui::asset_count() + CrateAssets::iter().count(),
            "shared_ui_assets": port_ui::asset_count(),
            "fixture_hashes": hashes,
            "attribution": ATTRIBUTION,
            "network": "disabled"
        }),
    ))
}

async fn http_status(State(state): State<AppState>) -> Response {
    let conn = state.db.lock().unwrap();
    match status_json(&conn, &state.data_dir) {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => api_response(Err(map_anyhow_error(e))),
    }
}

async fn http_search(State(state): State<AppState>, Query(params): Query<HashMap<String, String>>) -> Response {
    let result = (|| -> ApiResult {
        let query = search_query_from_params(&params)?;
        let conn = state.db.lock().unwrap();
        search_db(&conn, query).map_err(map_anyhow_error)
    })();
    api_response(result)
}

async fn http_facets(State(state): State<AppState>, Query(params): Query<HashMap<String, String>>) -> Response {
    let result = (|| -> ApiResult {
        let query = search_query_from_params(&params)?;
        let conn = state.db.lock().unwrap();
        facets_db(&conn, query).map_err(map_anyhow_error)
    })();
    api_response(result)
}

async fn http_card(State(state): State<AppState>, AxPath(ident): AxPath<String>) -> Response {
    let result = (|| -> ApiResult {
        let conn = state.db.lock().unwrap();
        card_detail_db(&conn, &ident).map_err(map_anyhow_error)
    })();
    api_response(result)
}

async fn http_deals(State(state): State<AppState>, Query(params): Query<HashMap<String, String>>) -> Response {
    let result = (|| -> ApiResult {
        let dq = deal_query_from_params(&params)?;
        let conn = state.db.lock().unwrap();
        deals_db(&conn, Some(dq)).map_err(map_anyhow_error)
    })();
    api_response(result)
}

async fn http_alerts_list(State(state): State<AppState>) -> Response {
    let result = (|| -> ApiResult {
        let conn = state.db.lock().unwrap();
        list_alerts(&conn).map_err(map_anyhow_error)
    })();
    api_response(result)
}

async fn http_alerts_create(State(state): State<AppState>, payload: std::result::Result<Json<Value>, JsonRejection>) -> Response {
    let result = (|| -> ApiResult {
        let Json(value) = payload.map_err(|e| {
            api_err(StatusCode::BAD_REQUEST, "bad_request", &format!("bad_request: invalid JSON body: {e}"))
        })?;
        let spec: AlertSpec = serde_json::from_value(value).map_err(|e| {
            api_err(StatusCode::BAD_REQUEST, "bad_request", &format!("bad_request: invalid alert payload: {e}"))
        })?;
        let conn = state.db.lock().unwrap();
        create_alert(&conn, spec).map_err(map_anyhow_error)
    })();
    match result {
        Ok(v) => (StatusCode::CREATED, Json(v)).into_response(),
        Err((status, Json(v))) => (status, Json(v)).into_response(),
    }
}

async fn http_alert_get(State(state): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    let result = (|| -> ApiResult {
        let conn = state.db.lock().unwrap();
        port_p30_mtg_hunter::get_alert(&conn, id).map_err(map_anyhow_error)
    })();
    api_response(result)
}

async fn http_alert_delete(State(state): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    let result = (|| -> ApiResult {
        let conn = state.db.lock().unwrap();
        delete_alert(&conn, id).map_err(map_anyhow_error)
    })();
    api_response(result)
}

async fn http_alert_check_one(State(state): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    let result = (|| -> ApiResult {
        let conn = state.db.lock().unwrap();
        check_alert(&conn, id).map_err(map_anyhow_error)
    })();
    api_response(result)
}

async fn http_alert_check_all(State(state): State<AppState>, Query(params): Query<HashMap<String, String>>) -> Response {
    let result = (|| -> ApiResult {
        let conn = state.db.lock().unwrap();
        if let Some(id) = parse_num::<i64>(&params, "id")? {
            check_alert(&conn, id).map_err(map_anyhow_error)
        } else {
            check_all_alerts(&conn).map_err(map_anyhow_error)
        }
    })();
    api_response(result)
}

async fn http_provenance(State(state): State<AppState>) -> Response {
    let result = (|| -> ApiResult {
        let entries = provenance_entries(&state.data_dir).map_err(map_anyhow_error)?;
        Ok(json!({"object": "provenance", "count": entries.len(), "entries": entries}))
    })();
    api_response(result)
}

async fn http_export(State(state): State<AppState>) -> Response {
    let result = (|| -> ApiResult {
        let conn = state.db.lock().unwrap();
        export_payload(&conn).map_err(map_anyhow_error)
    })();
    api_response(result)
}

async fn http_import(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    let result = (|| -> ApiResult {
        let raw = String::from_utf8(body.to_vec()).map_err(|e| {
            api_err(StatusCode::BAD_REQUEST, "bad_import", &format!("bad_import: body is not UTF-8: {e}"))
        })?;
        let source = string_param(&params, &["source"]).unwrap_or_else(|| "http:import".to_string());
        let conn = state.db.lock().unwrap();
        import_payload(&conn, &state.data_dir, &raw, &source).map_err(map_anyhow_error)
    })();
    api_response(result)
}

async fn http_fixture() -> Response {
    match serde_json::from_str::<Value>(FIXTURE_CARDS) {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => api_response(Err(api_err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_error",
            &format!("fixture parse error: {e}"),
        ))),
    }
}

async fn http_ui() -> Response {
    ui_response("/")
}

async fn http_asset(AxPath(path): AxPath<String>) -> Response {
    ui_response(&path)
}

async fn http_fallback() -> Response {
    json_status(StatusCode::NOT_FOUND, error_json(404, "not_found", "no such route"))
}

fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(http_healthz))
        .route("/api/status", get(http_status))
        .route("/api/search", get(http_search))
        .route("/api/facets", get(http_facets))
        .route("/api/cards/{ident}", get(http_card))
        .route("/api/deals", get(http_deals))
        .route("/api/alerts", get(http_alerts_list).post(http_alerts_create))
        .route("/api/alerts/check", post(http_alert_check_all))
        .route("/api/alerts/{id}", get(http_alert_get).delete(http_alert_delete))
        .route("/api/alerts/{id}/check", post(http_alert_check_one))
        .route("/api/provenance", get(http_provenance))
        .route("/api/export", get(http_export))
        .route("/api/import", post(http_import))
        .route("/api/fixture", get(http_fixture))
        .route("/", get(http_ui))
        .route("/assets/{*path}", any(http_asset))
        .route("/static/{*path}", any(http_asset))
        .route("/{*path}", any(http_asset))
        .fallback(http_fallback)
        .with_state(state)
}

async fn serve(conn: Connection, data_dir: &Path, addr: &str) -> Result<()> {
    let state = AppState {
        db: Arc::new(Mutex::new(conn)),
        data_dir: Arc::new(data_dir.to_path_buf()),
    };
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .with_context(|| format!("bind {addr}"))?;
    eprintln!("port-p30-mtg-hunter listening on http://{addr}");
    axum::serve(listener, router(state))
        .await
        .context("serve http")?;
    Ok(())
}

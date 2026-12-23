//! P22 — clean-room mtg_ssm parity binary: upstream-shaped CLI verbs plus
//! `serve`, embedded UI, JSON API and `/healthz`.

use anyhow::{anyhow, bail, Context, Result};
use axum::body::Body;
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, HeaderValue, StatusCode, Uri};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Json, Router};
use clap::{Parser as ClapParser, Subcommand};
use port_core::{health_payload, resolve_data_dir};
use port_p22_mtg_ssm::{
    card_detail, diff_card_counts, dialect_for_path, merge_card_counts, query_cards,
    read_bytes_or_stdin, read_collection_file, read_csv_collection, serialize_collection,
    value_summary, write_collection_file, App, CardCounts, CountsMap, DialectKind, FilterOpts,
    Oracle, QueryOpts, UsageError, PORT_ID,
};
use rust_embed::RustEmbed;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const DEFAULT_ADDR: &str = "127.0.0.1:18022";

const DIALECT_HELP: &str = "available dialects:\n  csv      csv          csv collection writing a row for every printing.\n  csv      terse        csv collection writing only rows that have counts.\n  xlsx     xlsx         excel xlsx collection.\n";

#[derive(RustEmbed)]
#[folder = "assets/"]
struct OwnAssets;

impl OwnAssets {
    fn get_asset(path: &str) -> Option<(String, Vec<u8>)> {
        let path = path.trim_start_matches('/');
        let path = if path.is_empty() { "index.html" } else { path };
        let asset = Self::get(path)?;
        let mime = match path.rsplit('.').next().unwrap_or("") {
            "html" => "text/html; charset=utf-8",
            "css" => "text/css; charset=utf-8",
            "js" => "application/javascript; charset=utf-8",
            "json" => "application/json",
            "svg" => "image/svg+xml",
            "png" => "image/png",
            "txt" => "text/plain; charset=utf-8",
            _ => "application/octet-stream",
        };
        Some((mime.to_string(), asset.data.to_vec()))
    }
}

#[derive(ClapParser)]
#[command(
    name = "port-p22-mtg-ssm",
    version,
    about = "Magic collection Spreadsheet Manager (clean-room parity port)",
    after_help = DIALECT_HELP
)]
struct Cli {
    /// Store catalog, saved collections and provenance under this directory
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,
    /// Run CLI extensions without opening a server (with no action, print status)
    #[arg(long, global = true)]
    headless: bool,
    /// Import a p22_state JSON bundle before running the action
    #[arg(long, global = true)]
    import: Option<PathBuf>,
    /// Export a p22_state JSON bundle after running the action
    #[arg(long, global = true)]
    export: Option<PathBuf>,
    /// Include digital only sets (e.g. Vintage Masters)
    #[arg(long, global = true)]
    include_digital: bool,
    /// Include foreign only cards/sets (e.g. Renaissance)
    #[arg(long, global = true)]
    include_foreign_only: bool,
    /// Treat set promos as a separate set/tab
    #[arg(long, global = true)]
    separate_promos: bool,
    /// Comma separated list of set types to exclude from data, from: core, expansion, eternal, masters, masterpiece, from_the_vault, spellbook, premium_deck, duel_deck, draft_innovation, treasure_chest, commander, planechase, archenemy, vanguard, funny, starter, box, promo, token, memorabilia, alchemy, arsenal, minigame
    #[arg(long, global = true, default_value = "token,memorabilia,minigame")]
    exclude_set_types: String,
    /// Comma separated list of card layouts to exclude from data, from: adventure, art_series, augment, case, class, double_faced_token, double_sided, emblem, flip, host, leveler, meld, modal_dfc, mutate, normal, planar, prepare, prototype, reversible_card, saga, scheme, split, token, transform, vanguard
    #[arg(
        long,
        global = true,
        default_value = "art_series,double_faced_token,emblem,token"
    )]
    exclude_card_layouts: String,
    /// Mapping of file extensions to serializer dialects. May be repeated for multiple different extensions.
    #[arg(
        short = 'd',
        long = "dialect",
        num_args = 2,
        action = clap::ArgAction::Append,
        value_names = ["EXTENSION", "DIALECT"],
        global = true
    )]
    dialect: Vec<String>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Create a new, empty collection spreadsheet
    #[command(visible_alias = "c")]
    Create { collection: PathBuf },
    /// Update cards in a collection spreadsheet, preserving counts
    #[command(visible_alias = "u")]
    Update { collection: PathBuf },
    /// Merge one or more collection spreadsheets into another. May also be used for format conversions.
    #[command(visible_alias = "m")]
    Merge {
        collection: PathBuf,
        #[arg(required = true, num_args = 1..)]
        imports: Vec<PathBuf>,
    },
    /// Create a collection from the differences between two other collections
    #[command(visible_alias = "d")]
    Diff {
        left: PathBuf,
        right: PathBuf,
        output: PathBuf,
    },
    /// Serve HTTP API, embedded UI and /healthz
    Serve {
        /// Address to bind the HTTP server to
        #[arg(long, default_value = DEFAULT_ADDR)]
        addr: String,
    },
    /// Print catalog/collection status
    Status,
    /// Query/filter/search catalog cards or a saved collection
    Query {
        q: Option<String>,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        set: Option<String>,
        #[arg(long = "type")]
        set_type: Option<String>,
        #[arg(long)]
        layout: Option<String>,
        #[arg(long)]
        lang: Option<String>,
        #[arg(long)]
        collection: Option<String>,
        #[arg(long)]
        limit: Option<usize>,
        #[arg(long, default_value_t = 0)]
        offset: usize,
    },
    /// Show card metadata by scryfall id or card name
    Show { card: String },
    /// Summarize counts and USD value for a collection file
    Value { collection: PathBuf },
    /// Import Scryfall sets/cards/migrations snapshot files
    ImportScryfall {
        #[arg(long)]
        sets: Option<PathBuf>,
        #[arg(long)]
        cards: Option<PathBuf>,
        #[arg(long)]
        migrations: Option<PathBuf>,
    },
    /// List saved collections
    Collections,
    /// Import a p22_state JSON bundle
    Import { file: PathBuf },
    /// Export a p22_state JSON bundle
    Export { file: PathBuf },
    /// Print provenance records
    Provenance,
}

fn print_json(value: &Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".into())
    );
}

fn read_text(path: &Path) -> Result<String> {
    if path.as_os_str() == "-" {
        let bytes = read_bytes_or_stdin(path)?;
        String::from_utf8(bytes).context("stdin is not UTF-8")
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

fn build_filter(cli: &Cli) -> Result<FilterOpts> {
    Ok(FilterOpts {
        exclude_set_types: FilterOpts::set_types_from_csv(&cli.exclude_set_types)?,
        exclude_card_layouts: FilterOpts::layouts_from_csv(&cli.exclude_card_layouts)?,
        include_digital: cli.include_digital,
        include_foreign_only: cli.include_foreign_only,
        separate_promos: cli.separate_promos,
    })
}

fn build_dialect_map(pairs: &[String]) -> Result<BTreeMap<String, String>> {
    let mut map = BTreeMap::new();
    for pair in pairs.chunks(2) {
        if pair.len() != 2 {
            bail!("bad_request: --dialect requires EXTENSION DIALECT pairs");
        }
        map.insert(pair[0].to_lowercase(), pair[1].to_lowercase());
    }
    Ok(map)
}

fn find_card(oracle: &Oracle, needle: &str) -> Result<port_p22_mtg_ssm::Card> {
    let lower = needle.to_lowercase();
    if let Some(card) = oracle.id_to_card.get(&lower) {
        return Ok(card.clone());
    }
    let mut sorted_sets: Vec<_> = oracle.sets.iter().collect();
    sorted_sets.sort_by_key(|s| {
        (
            s.released_at.clone().unwrap_or_else(|| "0000-00-00".to_string()),
            s.code.clone(),
        )
    });
    for s in sorted_sets {
        let ids = oracle.setcode_to_cards.get(&s.code).cloned().unwrap_or_default();
        for id in ids {
            let card = &oracle.id_to_card[&id];
            if card.name.to_lowercase() == lower || card.collector_number.to_lowercase() == lower {
                return Ok(card.clone());
            }
        }
    }
    bail!("not_found: card '{needle}'")
}

fn run() -> Result<i32> {
    let cli = Cli::parse();
    let data_dir = resolve_data_dir(PORT_ID, cli.data_dir.as_deref())?;
    let mut app = App::open(&data_dir)?;

    if let Some(path) = &cli.import {
        let raw = read_text(path)?;
        let source = format!("cli:--import:{}", path.display());
        print_json(&app.import_state(&raw, &source)?);
    }
    if let Some(path) = &cli.export {
        let doc = app.export_state()?;
        let text = serde_json::to_string_pretty(&doc)?;
        if path.as_os_str() == "-" {
            println!("{text}");
        } else {
            write_text(path, &text)?;
            print_json(&json!({
                "success": true,
                "exported": true,
                "file": path.display().to_string(),
                "bytes": text.len(),
            }));
        }
    }

    let had_global_io = cli.import.is_some() || cli.export.is_some();
    let opts = build_filter(&cli)?;
    let dialect_map = build_dialect_map(&cli.dialect)?;
    let command = match cli.command {
        Some(c) => c,
        None if had_global_io => return Ok(0),
        None if cli.headless => Command::Status,
        None => {
            // Match the packaged upstream CLI: with no action, print usage and
            // exit 2 rather than silently starting a long-running server.
            eprintln!(
                "Usage: port-p22-mtg-ssm [OPTIONS] <COMMAND>\n\nFor more information, try '--help'.\nerror: the following arguments are required: action"
            );
            return Ok(2);
        }
    };

    match command {
        Command::Create { collection } => {
            let oracle = app.filtered_oracle(&opts)?;
            let kind = dialect_for_path(&collection, &dialect_map)?;
            write_collection_file(&oracle, &CountsMap::new(), &collection, kind, None)?;
            Ok(0)
        }
        Command::Update { collection } => {
            let oracle = app.filtered_oracle(&opts)?;
            let kind = dialect_for_path(&collection, &dialect_map)?;
            println!("Reading counts from {}", collection.display());
            let counts = read_collection_file(&collection, &oracle, &dialect_map)?;
            write_collection_file(&oracle, &counts, &collection, kind, None)?;
            Ok(0)
        }
        Command::Merge { collection, imports } => {
            let oracle = app.filtered_oracle(&opts)?;
            let kind = dialect_for_path(&collection, &dialect_map)?;
            let mut counts = CountsMap::new();
            if collection.exists() {
                println!("Reading counts from {}", collection.display());
                counts = read_collection_file(&collection, &oracle, &dialect_map)?;
            }
            for import_path in &imports {
                println!("Merging counts from {}", import_path.display());
                let input = read_collection_file(import_path, &oracle, &dialect_map)?;
                counts = merge_card_counts(&counts, &input);
            }
            write_collection_file(&oracle, &counts, &collection, kind, None)?;
            Ok(0)
        }
        Command::Diff { left, right, output } => {
            let oracle = app.filtered_oracle(&opts)?;
            let output_kind = dialect_for_path(&output, &dialect_map)?;
            println!("Diffing counts between {} and {}", left.display(), right.display());
            let lcounts = read_collection_file(&left, &oracle, &dialect_map)?;
            let rcounts = read_collection_file(&right, &oracle, &dialect_map)?;
            let diff = diff_card_counts(&lcounts, &rcounts);
            write_collection_file(&oracle, &diff, &output, output_kind, None)?;
            Ok(0)
        }
        Command::Serve { addr } => {
            let shared: Shared = Arc::new(Mutex::new(app));
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(async move {
                let listener = tokio::net::TcpListener::bind(&addr).await?;
                let bound = listener.local_addr()?;
                eprintln!("{PORT_ID} listening on http://{bound}");
                axum::serve(listener, build_router(shared)).await?;
                Ok::<(), anyhow::Error>(())
            })?;
            Ok(0)
        }
        Command::Status => {
            print_json(&app.status_summary()?);
            Ok(0)
        }
        Command::Query {
            q,
            name,
            set,
            set_type,
            layout,
            lang,
            collection,
            limit,
            offset,
        } => {
            let oracle = app.filtered_oracle(&opts)?;
            let query_opts = QueryOpts {
                q,
                name,
                set,
                set_type,
                layout,
                lang,
                limit,
                offset,
            };
            let cards = query_cards(&oracle, &query_opts);
            if let Some(coll_name) = collection {
                let counts = app
                    .collection_counts(&coll_name)?
                    .ok_or_else(|| anyhow!("not_found: collection '{coll_name}'"))?;
                let mut rows = Vec::new();
                for card in cards {
                    let cc = counts.get(&card.id).copied().unwrap_or_default();
                    if !cc.any() {
                        continue;
                    }
                    let value_cents = port_p22_mtg_ssm::item_value_cents(&card, cc);
                    let mut detail = card_detail(&card, &oracle);
                    if let Some(obj) = detail.as_object_mut() {
                        obj.insert("nonfoil".into(), json!(cc.nonfoil));
                        obj.insert("foil".into(), json!(cc.foil));
                        obj.insert("have".into(), json!(cc.nonfoil + cc.foil));
                        obj.insert("value_usd".into(), json!(value_cents as f64 / 100.0));
                    }
                    rows.push(detail);
                }
                print_json(&json!({
                    "success": true,
                    "collection": coll_name,
                    "count": rows.len(),
                    "cards": rows,
                }));
            } else {
                let rows: Vec<Value> = cards.iter().map(|c| card_detail(c, &oracle)).collect();
                print_json(&json!({
                    "success": true,
                    "count": rows.len(),
                    "cards": rows,
                }));
            }
            Ok(0)
        }
        Command::Show { card } => {
            let oracle = app.filtered_oracle(&opts)?;
            let found = find_card(&oracle, &card)?;
            let mut detail = card_detail(&found, &oracle);
            if let Some(obj) = detail.as_object_mut() {
                obj.insert("success".into(), json!(true));
            }
            print_json(&detail);
            Ok(0)
        }
        Command::Value { collection } => {
            let oracle = app.filtered_oracle(&opts)?;
            let counts = read_collection_file(&collection, &oracle, &dialect_map)?;
            let summary = value_summary(&oracle, &counts, Some(&collection.display().to_string()));
            print_json(&summary);
            Ok(0)
        }
        Command::ImportScryfall {
            sets,
            cards,
            migrations,
        } => {
            if sets.is_none() && cards.is_none() && migrations.is_none() {
                bail!("bad_request: provide --sets, --cards and/or --migrations");
            }
            let sets_text = match &sets {
                Some(p) => Some(read_text(p)?),
                None => None,
            };
            let cards_bytes = match &cards {
                Some(p) => Some(read_bytes_or_stdin(p)?),
                None => None,
            };
            let migrations_text = match &migrations {
                Some(p) => Some(read_text(p)?),
                None => None,
            };
            let prefix = format!(
                "cli:import-scryfall:sets={}:cards={}:migrations={}",
                sets.as_ref().map(|p| p.display().to_string()).unwrap_or_default(),
                cards.as_ref().map(|p| p.display().to_string()).unwrap_or_default(),
                migrations.as_ref().map(|p| p.display().to_string()).unwrap_or_default(),
            );
            let result = app.import_snapshot(
                sets_text.as_deref(),
                cards_bytes.as_deref(),
                migrations_text.as_deref(),
                &prefix,
            )?;
            print_json(&result);
            Ok(0)
        }
        Command::Collections => {
            let list = app.list_collections()?;
            print_json(&json!({"success": true, "count": list.len(), "collections": list}));
            Ok(0)
        }
        Command::Import { file } => {
            let raw = read_text(&file)?;
            let source = format!("cli:import:{}", file.display());
            print_json(&app.import_state(&raw, &source)?);
            Ok(0)
        }
        Command::Export { file } => {
            let doc = app.export_state()?;
            let text = serde_json::to_string_pretty(&doc)?;
            if file.as_os_str() == "-" {
                println!("{text}");
            } else {
                write_text(&file, &text)?;
                print_json(&json!({
                    "success": true,
                    "exported": true,
                    "file": file.display().to_string(),
                    "bytes": text.len(),
                }));
            }
            Ok(0)
        }
        Command::Provenance => {
            print_json(&app.provenance_summary()?);
            Ok(0)
        }
    }
}

fn main() {
    match run() {
        Ok(0) => {}
        Ok(code) => std::process::exit(code),
        Err(err) => {
            if let Some(usage) = err.downcast_ref::<UsageError>() {
                eprintln!("error: {usage}");
                std::process::exit(2);
            }
            eprintln!("error: {err:#}");
            std::process::exit(1);
        }
    }
}

// ---------------------------------------------------------------------------
// HTTP API + UI
// ---------------------------------------------------------------------------

type Shared = Arc<Mutex<App>>;

#[derive(Debug, Clone)]
struct PortErr {
    status: StatusCode,
    message: String,
}

impl PortErr {
    fn bad(message: impl Into<String>) -> Self {
        Self { status: StatusCode::BAD_REQUEST, message: message.into() }
    }
    fn not_found(message: impl Into<String>) -> Self {
        Self { status: StatusCode::NOT_FOUND, message: message.into() }
    }
}

impl std::fmt::Display for PortErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}
impl std::error::Error for PortErr {}

impl From<anyhow::Error> for PortErr {
    fn from(e: anyhow::Error) -> Self {
        let msg = format!("{e:#}");
        if msg.starts_with("not_found") {
            PortErr::not_found(msg)
        } else {
            PortErr::bad(msg)
        }
    }
}
impl From<rusqlite::Error> for PortErr {
    fn from(e: rusqlite::Error) -> Self {
        PortErr::bad(e.to_string())
    }
}
impl From<serde_json::Error> for PortErr {
    fn from(e: serde_json::Error) -> Self {
        PortErr::bad(e.to_string())
    }
}
impl From<std::io::Error> for PortErr {
    fn from(e: std::io::Error) -> Self {
        PortErr::bad(e.to_string())
    }
}
impl IntoResponse for PortErr {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(json!({"success": false, "error": self.message})),
        )
            .into_response()
    }
}

fn lock_app(shared: &Shared) -> Result<std::sync::MutexGuard<'_, App>, PortErr> {
    shared
        .lock()
        .map_err(|_| PortErr::bad("internal: app lock poisoned"))
}

fn query_bool(params: &HashMap<String, String>, key: &str) -> bool {
    matches!(
        params.get(key).map(|s| s.to_lowercase()).as_deref(),
        Some("1") | Some("true") | Some("yes") | Some("on")
    )
}

fn filter_from_query(params: &HashMap<String, String>) -> Result<FilterOpts, PortErr> {
    let mut opts = FilterOpts::default();
    if query_bool(params, "include_digital") {
        opts.include_digital = true;
    }
    if query_bool(params, "include_foreign_only") {
        opts.include_foreign_only = true;
    }
    if query_bool(params, "separate_promos") {
        opts.separate_promos = true;
    }
    if let Some(v) = params.get("exclude_set_types") {
        opts.exclude_set_types = FilterOpts::set_types_from_csv(v).map_err(|e| PortErr::bad(format!("{e:#}")))?;
    }
    if let Some(v) = params.get("exclude_card_layouts") {
        opts.exclude_card_layouts =
            FilterOpts::layouts_from_csv(v).map_err(|e| PortErr::bad(format!("{e:#}")))?;
    }
    Ok(opts)
}

fn query_opts_from(params: &HashMap<String, String>) -> QueryOpts {
    QueryOpts {
        q: params.get("q").cloned(),
        name: params.get("name").cloned(),
        set: params.get("set").cloned(),
        set_type: params.get("set_type").or_else(|| params.get("type")).cloned(),
        layout: params.get("layout").cloned(),
        lang: params.get("lang").cloned(),
        limit: params.get("limit").and_then(|v| v.parse::<usize>().ok()),
        offset: params.get("offset").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0),
    }
}

fn json_object(body: &axum::body::Bytes) -> Result<Map<String, Value>, PortErr> {
    if body.is_empty() {
        return Ok(Map::new());
    }
    let v: Value = serde_json::from_slice(body).map_err(|e| PortErr::bad(format!("bad_request: invalid json body: {e}")))?;
    match v {
        Value::Object(m) => Ok(m),
        _ => Err(PortErr::bad("bad_request: json body must be an object")),
    }
}

fn req_str(m: &Map<String, Value>, key: &str) -> Result<String, PortErr> {
    m.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| PortErr::bad(format!("bad_request: missing string field '{key}'")))
}

fn opt_str(m: &Map<String, Value>, key: &str) -> Option<String> {
    m.get(key).and_then(|v| v.as_str()).map(|s| s.to_string())
}

fn counts_from_value(v: &Value) -> Result<CountsMap, PortErr> {
    let mut counts = CountsMap::new();
    let obj = v
        .as_object()
        .ok_or_else(|| PortErr::bad("bad_request: counts must be an object"))?;
    for (id, cc) in obj {
        counts.insert(
            id.to_lowercase(),
            CardCounts {
                nonfoil: cc.get("nonfoil").and_then(|x| x.as_i64()).unwrap_or(0),
                foil: cc.get("foil").and_then(|x| x.as_i64()).unwrap_or(0),
            },
        );
    }
    Ok(counts)
}

fn counts_from_body(
    body: &Map<String, Value>,
    oracle: &Oracle,
) -> Result<Option<CountsMap>, PortErr> {
    if let Some(csv_text) = opt_str(body, "csv").or_else(|| opt_str(body, "text")) {
        let format = opt_str(body, "format").unwrap_or_else(|| "csv".to_string());
        let counts = match format.as_str() {
            "csv" | "terse" => read_csv_collection(&csv_text, oracle)?,
            _ => return Err(PortErr::bad(format!("bad_request: unsupported collection body format '{format}'"))),
        };
        return Ok(Some(counts));
    }
    if let Some(counts_val) = body.get("counts") {
        return Ok(Some(counts_from_value(counts_val)?));
    }
    Ok(None)
}

fn build_router(shared: Shared) -> Router {
    Router::new()
        .route("/healthz", get(http_healthz))
        .route("/", get(ui_index))
        .route("/assets/{*path}", get(ui_asset))
        .route("/api", any(api_not_found))
        .route("/api/status", get(http_status))
        .route("/api/sets", get(http_sets))
        .route("/api/cards", get(http_cards))
        .route("/api/cards/{card}", get(http_card_detail))
        .route("/api/query", get(http_query))
        .route("/api/collections", get(http_collections).post(http_collection_create))
        .route(
            "/api/collections/{name}",
            get(http_collection_get).delete(http_collection_delete),
        )
        .route("/api/collections/{name}/merge", post(http_collection_merge))
        .route("/api/collections/{name}/export", get(http_collection_export))
        .route("/api/collection/value", post(http_collection_value))
        .route("/api/collection/diff", post(http_collection_diff))
        .route("/api/provenance", get(http_provenance))
        .route("/api/export", get(http_export_state))
        .route("/api/import", post(http_import_state))
        .route("/api/import-scryfall", post(http_import_scryfall))
        .route("/api/{*rest}", any(api_not_found))
        .fallback(page_not_found)
        .with_state(shared)
}

async fn http_healthz(State(shared): State<Shared>) -> Result<Json<Value>, PortErr> {
    let app = lock_app(&shared)?;
    let status = app.status_summary()?;
    let extra = json!({
        "sets": status["sets"],
        "cards": status["cards"],
        "migrations": status["migrations"],
        "collections": status["collections"],
        "provenance_records": status["provenance_records"],
        "ui_shared_assets": status["ui_shared_assets"],
    });
    Ok(Json(health_payload(PORT_ID, extra)))
}

async fn ui_index() -> Response {
    match OwnAssets::get_asset("index.html") {
        Some((mime, data)) => {
            let mut resp = Response::new(Body::from(data));
            resp.headers_mut()
                .insert(header::CONTENT_TYPE, HeaderValue::from_str(&mime).unwrap());
            resp
        }
        None => (StatusCode::NOT_FOUND, "not found").into_response(),
    }
}

async fn ui_asset(AxPath(path): AxPath<String>) -> Response {
    match OwnAssets::get_asset(&path) {
        Some((mime, data)) => {
            let mut resp = Response::new(Body::from(data));
            resp.headers_mut()
                .insert(header::CONTENT_TYPE, HeaderValue::from_str(&mime).unwrap());
            resp
        }
        None => (StatusCode::NOT_FOUND, "not found").into_response(),
    }
}

async fn http_status(State(shared): State<Shared>) -> Result<Json<Value>, PortErr> {
    let app = lock_app(&shared)?;
    Ok(Json(app.status_summary()?))
}

async fn http_sets(
    State(shared): State<Shared>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<Value>, PortErr> {
    let opts = filter_from_query(&params)?;
    let app = lock_app(&shared)?;
    let oracle = app.filtered_oracle(&opts)?;
    let sets: Vec<Value> = oracle
        .sets
        .iter()
        .map(|s| {
            json!({
                "code": s.code.to_uppercase(),
                "set_code": s.code,
                "name": s.name,
                "set_type": s.set_type,
                "released_at": s.released_at,
                "block": s.block,
                "parent_set_code": s.parent_set_code,
                "card_count": s.card_count,
                "cards": oracle.setcode_to_cards.get(&s.code).map(|v| v.len()).unwrap_or(0),
                "digital": s.digital,
            })
        })
        .collect();
    Ok(Json(json!({
        "success": true,
        "count": sets.len(),
        "cards": oracle.cards.len(),
        "sets": sets,
    })))
}

async fn http_cards(
    State(shared): State<Shared>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<Value>, PortErr> {
    let opts = filter_from_query(&params)?;
    let qopts = query_opts_from(&params);
    let app = lock_app(&shared)?;
    let oracle = app.filtered_oracle(&opts)?;
    let cards = query_cards(&oracle, &qopts);
    let rows: Vec<Value> = cards.iter().map(|c| card_detail(c, &oracle)).collect();
    Ok(Json(json!({
        "success": true,
        "count": rows.len(),
        "cards": rows,
    })))
}

async fn http_card_detail(
    State(shared): State<Shared>,
    Query(params): Query<HashMap<String, String>>,
    AxPath(card): AxPath<String>,
) -> Result<Json<Value>, PortErr> {
    let opts = filter_from_query(&params)?;
    let app = lock_app(&shared)?;
    let oracle = app.filtered_oracle(&opts)?;
    let found = find_card(&oracle, &card)?;
    let mut detail = card_detail(&found, &oracle);
    if let Some(obj) = detail.as_object_mut() {
        obj.insert("success".into(), json!(true));
    }
    Ok(Json(detail))
}

async fn http_query(
    State(shared): State<Shared>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<Value>, PortErr> {
    let opts = filter_from_query(&params)?;
    let qopts = query_opts_from(&params);
    let app = lock_app(&shared)?;
    let oracle = app.filtered_oracle(&opts)?;
    let cards = query_cards(&oracle, &qopts);
    if let Some(coll_name) = params.get("collection") {
        let counts = app
            .collection_counts(coll_name)?
            .ok_or_else(|| PortErr::not_found(format!("not_found: collection '{coll_name}'")))?;
        let mut rows = Vec::new();
        for card in cards {
            let cc = counts.get(&card.id).copied().unwrap_or_default();
            if !cc.any() {
                continue;
            }
            let value_cents = port_p22_mtg_ssm::item_value_cents(&card, cc);
            let mut detail = card_detail(&card, &oracle);
            if let Some(obj) = detail.as_object_mut() {
                obj.insert("nonfoil".into(), json!(cc.nonfoil));
                obj.insert("foil".into(), json!(cc.foil));
                obj.insert("have".into(), json!(cc.nonfoil + cc.foil));
                obj.insert("value_usd".into(), json!(value_cents as f64 / 100.0));
            }
            rows.push(detail);
        }
        Ok(Json(json!({
            "success": true,
            "collection": coll_name,
            "count": rows.len(),
            "cards": rows,
        })))
    } else {
        let rows: Vec<Value> = cards.iter().map(|c| card_detail(c, &oracle)).collect();
        Ok(Json(json!({"success": true, "count": rows.len(), "cards": rows})))
    }
}

async fn http_collections(State(shared): State<Shared>) -> Result<Json<Value>, PortErr> {
    let app = lock_app(&shared)?;
    let list = app.list_collections()?;
    Ok(Json(json!({"success": true, "count": list.len(), "collections": list})))
}

async fn http_collection_create(
    State(shared): State<Shared>,
    body: axum::body::Bytes,
) -> Result<Json<Value>, PortErr> {
    let map = json_object(&body)?;
    let name = req_str(&map, "name")?;
    let mut app = lock_app(&shared)?;
    let oracle = app.filtered_oracle(&FilterOpts::default())?;
    let counts = counts_from_body(&map, &oracle)?.unwrap_or_default();
    let summary = app.save_collection(&name, &counts)?;
    Ok(Json(summary))
}

async fn http_collection_get(
    State(shared): State<Shared>,
    AxPath(name): AxPath<String>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<Value>, PortErr> {
    let opts = filter_from_query(&params)?;
    let app = lock_app(&shared)?;
    let summary = app
        .collection_summary(&name, &opts)?
        .ok_or_else(|| PortErr::not_found(format!("not_found: collection '{name}'")))?;
    let mut summary = summary;
    if let Some(obj) = summary.as_object_mut() {
        obj.insert("success".into(), json!(true));
    }
    Ok(Json(summary))
}

async fn http_collection_delete(
    State(shared): State<Shared>,
    AxPath(name): AxPath<String>,
) -> Result<Json<Value>, PortErr> {
    let mut app = lock_app(&shared)?;
    if app.delete_collection(&name)? {
        Ok(Json(json!({"success": true, "deleted": name})))
    } else {
        Err(PortErr::not_found(format!("not_found: collection '{name}'")))
    }
}

async fn http_collection_merge(
    State(shared): State<Shared>,
    AxPath(name): AxPath<String>,
    body: axum::body::Bytes,
) -> Result<Json<Value>, PortErr> {
    let map = json_object(&body)?;
    let mut app = lock_app(&shared)?;
    let oracle = app.filtered_oracle(&FilterOpts::default())?;
    let mut counts = app.collection_counts(&name)?.unwrap_or_default();
    let mut merged_any = false;
    if let Some(csv_text) = opt_str(&map, "csv").or_else(|| opt_str(&map, "text")) {
        let input = read_csv_collection(&csv_text, &oracle)?;
        counts = merge_card_counts(&counts, &input);
        merged_any = true;
    }
    if let Some(arr) = map.get("imports").and_then(|v| v.as_array()) {
        for item in arr {
            let text = item
                .as_str()
                .ok_or_else(|| PortErr::bad("bad_request: imports must be CSV strings"))?;
            let input = read_csv_collection(text, &oracle)?;
            counts = merge_card_counts(&counts, &input);
            merged_any = true;
        }
    }
    if let Some(counts_val) = map.get("counts") {
        let input = counts_from_value(counts_val)?;
        counts = merge_card_counts(&counts, &input);
        merged_any = true;
    }
    if !merged_any {
        return Err(PortErr::bad("bad_request: provide csv/text, imports or counts"));
    }
    let summary = app.save_collection(&name, &counts)?;
    Ok(Json(summary))
}

async fn http_collection_export(
    State(shared): State<Shared>,
    AxPath(name): AxPath<String>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Response, PortErr> {
    let app = lock_app(&shared)?;
    let counts = app
        .collection_counts(&name)?
        .ok_or_else(|| PortErr::not_found(format!("not_found: collection '{name}'")))?;
    let oracle = app.filtered_oracle(&FilterOpts::default())?;
    let dialect = params.get("dialect").map(|s| s.as_str()).unwrap_or("csv");
    let kind = match dialect {
        "csv" | "full" => DialectKind::CsvFull,
        "terse" => DialectKind::CsvTerse,
        "xlsx" => DialectKind::Xlsx,
        other => return Err(PortErr::bad(format!("bad_request: unknown dialect '{other}'"))),
    };
    let bytes = serialize_collection(kind, &oracle, &counts)?;
    let mime = match kind {
        DialectKind::Xlsx => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        _ => "text/csv; charset=utf-8",
    };
    let mut resp = Response::new(Body::from(bytes));
    resp.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_str(mime).unwrap());
    let filename = match kind {
        DialectKind::Xlsx => format!("{name}.xlsx"),
        DialectKind::CsvTerse => format!("{name}.terse.csv"),
        DialectKind::CsvFull => format!("{name}.csv"),
    };
    if let Ok(hv) = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")) {
        resp.headers_mut().insert(header::CONTENT_DISPOSITION, hv);
    }
    Ok(resp)
}

async fn http_collection_value(
    State(shared): State<Shared>,
    body: axum::body::Bytes,
) -> Result<Json<Value>, PortErr> {
    let map = json_object(&body)?;
    let app = lock_app(&shared)?;
    let oracle = app.filtered_oracle(&FilterOpts::default())?;
    let name = opt_str(&map, "name").or_else(|| opt_str(&map, "collection"));
    let counts = if let Some(c) = counts_from_body(&map, &oracle)? {
        c
    } else if let Some(n) = &name {
        app.collection_counts(n)?
            .ok_or_else(|| PortErr::not_found(format!("not_found: collection '{n}'")))?
    } else {
        return Err(PortErr::bad("bad_request: provide csv/text, counts or collection name"));
    };
    Ok(Json(value_summary(&oracle, &counts, name.as_deref())))
}

async fn http_collection_diff(
    State(shared): State<Shared>,
    body: axum::body::Bytes,
) -> Result<Json<Value>, PortErr> {
    let map = json_object(&body)?;
    let left = opt_str(&map, "left_csv")
        .or_else(|| opt_str(&map, "left"))
        .ok_or_else(|| PortErr::bad("bad_request: missing left_csv"))?;
    let right = opt_str(&map, "right_csv")
        .or_else(|| opt_str(&map, "right"))
        .ok_or_else(|| PortErr::bad("bad_request: missing right_csv"))?;
    let app = lock_app(&shared)?;
    let oracle = app.filtered_oracle(&FilterOpts::default())?;
    let lcounts = read_csv_collection(&left, &oracle)?;
    let rcounts = read_csv_collection(&right, &oracle)?;
    let diff = diff_card_counts(&lcounts, &rcounts);
    let mut counts_obj = Map::new();
    for (id, cc) in &diff {
        counts_obj.insert(
            id.clone(),
            json!({"nonfoil": cc.nonfoil, "foil": cc.foil}),
        );
    }
    Ok(Json(json!({
        "success": true,
        "count": diff.len(),
        "counts": counts_obj,
    })))
}

async fn http_provenance(State(shared): State<Shared>) -> Result<Json<Value>, PortErr> {
    let app = lock_app(&shared)?;
    Ok(Json(app.provenance_summary()?))
}

async fn http_export_state(State(shared): State<Shared>) -> Result<Json<Value>, PortErr> {
    let app = lock_app(&shared)?;
    Ok(Json(app.export_state()?))
}

async fn http_import_state(
    State(shared): State<Shared>,
    body: axum::body::Bytes,
) -> Result<Json<Value>, PortErr> {
    let text = std::str::from_utf8(&body)
        .map_err(|_| PortErr::bad("bad_request: state body must be UTF-8 JSON"))?
        .to_string();
    let mut app = lock_app(&shared)?;
    Ok(Json(app.import_state(&text, "http:import")?))
}

async fn http_import_scryfall(
    State(shared): State<Shared>,
    body: axum::body::Bytes,
) -> Result<Json<Value>, PortErr> {
    let map = json_object(&body)?;
    let sets_text = map.get("sets").map(|v| serde_json::to_string(v)).transpose()?;
    let cards_bytes = map
        .get("cards")
        .map(|v| {
            let mut b = serde_json::to_vec(v)?;
            b.push(b'\n');
            Ok::<Vec<u8>, serde_json::Error>(b)
        })
        .transpose()?;
    let migrations_text = map
        .get("migrations")
        .map(|v| serde_json::to_string(v))
        .transpose()?;
    let mut app = lock_app(&shared)?;
    let result = app.import_snapshot(
        sets_text.as_deref(),
        cards_bytes.as_deref(),
        migrations_text.as_deref(),
        "http:import-scryfall",
    )?;
    Ok(Json(result))
}

async fn api_not_found(uri: Uri) -> PortErr {
    PortErr::not_found(format!("not_found: {}", uri.path()))
}

async fn page_not_found(uri: Uri) -> Response {
    (
        StatusCode::NOT_FOUND,
        Html(format!(
            "<!doctype html><title>Not Found</title><h1>404</h1><p>not_found: {}</p>",
            uri.path()
        )),
    )
        .into_response()
}

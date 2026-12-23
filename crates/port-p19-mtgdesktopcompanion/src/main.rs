//! P19 — clean-room MTG Desktop Companion parity port.
//!
//! Local-first single-binary collection/stock/wishlist manager, constructed and
//! sealed deck builder, import/export, card search, price dashboards/alerts,
//! accounts/store/trades, provider registry, embedded UI, CLI + JSON HTTP.

mod core;

use anyhow::{anyhow, bail, Context, Result};
use axum::extract::rejection::JsonRejection;
use axum::extract::{OriginalUri, Path as AxPath, Query as AxQuery, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, delete, get, post};
use axum::{Json, Router};
use clap::{Args as ClapArgs, Parser as ClapParser, Subcommand};
use core::{
    check_legality, compute_deck_stats, detect_deck_format, evaluate_alert_state, export_collection_csv,
    export_price_csv, line_finish, lookup_price, normalize_board, normalize_condition,
    parse_cards_json, parse_collection_csv, parse_deck_text, parse_formats_json, parse_price_csv,
    parse_providers_json, parse_search_query, parse_trade_spec, price_valuation, render_deck,
    run_search, sealed_build_plan, sealed_generate, Card, CollectionImport, CollectionLine,
    DeckLine, DeckStats, FormatDef, LegalityReport, PriceEntry, PriceLine, PriceValuation, ProviderDef,
    SealedDeckPlan, SealedPool, TradeLine, ATTRIBUTION,
};
use port_core::{health_payload, open_db, record_provenance, resolve_data_dir, sha256_hex};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const PORT_ID: &str = "p19-mtgdesktopcompanion";
const MIGRATION: (&str, &str) = ("0001_init", include_str!("../migrations/0001_init.sql"));
const FIXTURE_CARDS: &str = include_str!("../fixtures/cards.json");
const FIXTURE_PRICES: &str = include_str!("../fixtures/prices.csv");
const FIXTURE_FORMATS: &str = include_str!("../fixtures/formats.json");
const FIXTURE_PROVIDERS: &str = include_str!("../fixtures/providers.json");
const FIXTURE_COLLECTION: &str = include_str!("../fixtures/collection-sample.csv");
const FIXTURE_DECK: &str = include_str!("../fixtures/deck-mtga.txt");
const NOTICE_TEXT: &str = include_str!("../NOTICE.md");
const ROUTE_COUNT: usize = 47;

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
    name = "port-p19-mtgdesktopcompanion",
    version,
    about = "Local clean-room MTG Desktop Companion port (collection, decks, prices, wishlist/stock, UI/API)"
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
struct CollectionAddArgs {
    name: String,
    #[arg(long)]
    set: Option<String>,
    #[arg(long)]
    collector: Option<String>,
    #[arg(long)]
    foil: bool,
    #[arg(long)]
    etched: bool,
    #[arg(long, default_value = "NM")]
    condition: String,
    #[arg(long, default_value_t = 1)]
    quantity: i64,
    #[arg(long)]
    purchase_price_cents: Option<i64>,
}

#[derive(Subcommand)]
enum Command {
    Serve {
        #[arg(long, default_value = "127.0.0.1:18119")]
        addr: String,
    },
    Collection {
        #[command(subcommand)]
        cmd: CollectionCmd,
    },
    Stock {
        #[command(subcommand)]
        cmd: StockCmd,
    },
    Wishlist {
        #[command(subcommand)]
        cmd: WishlistCmd,
    },
    Deck {
        #[command(subcommand)]
        cmd: DeckCmd,
    },
    Search {
        query: String,
        #[arg(long)]
        limit: Option<usize>,
        #[arg(long)]
        offset: Option<usize>,
        #[arg(long, default_value = "json")]
        format: String,
    },
    Card {
        name: String,
        #[arg(long)]
        set: Option<String>,
    },
    Dashboard {
        #[arg(long, default_value = "json")]
        format: String,
    },
    Alerts {
        #[command(subcommand)]
        cmd: AlertsCmd,
    },
    Prices {
        #[command(subcommand)]
        cmd: PricesCmd,
    },
    Sealed {
        #[command(subcommand)]
        cmd: SealedCmd,
    },
    Providers {
        #[command(subcommand)]
        cmd: ProvidersCmd,
    },
    Accounts {
        #[command(subcommand)]
        cmd: AccountsCmd,
    },
    Store {
        #[command(subcommand)]
        cmd: StoreCmd,
    },
    Trades {
        #[command(subcommand)]
        cmd: TradesCmd,
    },
    Formats,
    Stats,
    Provenance,
    Export {
        file: PathBuf,
    },
}

#[derive(Subcommand)]
enum CollectionCmd {
    Add(CollectionAddArgs),
    List,
    Remove { id: i64 },
    Import {
        file: PathBuf,
        #[arg(long)]
        source: Option<String>,
    },
    Export { file: PathBuf },
}

#[derive(Subcommand)]
enum StockCmd {
    Add {
        name: String,
        #[arg(long)]
        set: Option<String>,
        #[arg(long)]
        collector: Option<String>,
        #[arg(long)]
        foil: bool,
        #[arg(long)]
        etched: bool,
        #[arg(long, default_value = "NM")]
        condition: String,
        #[arg(long, default_value_t = 1)]
        quantity: i64,
        #[arg(long)]
        ask_cents: Option<i64>,
    },
    List,
    Update {
        id: i64,
        #[arg(long)]
        quantity: Option<i64>,
        #[arg(long)]
        ask_cents: Option<i64>,
    },
    Remove { id: i64 },
}

#[derive(Subcommand)]
enum WishlistCmd {
    Add {
        name: String,
        #[arg(long)]
        set: Option<String>,
        #[arg(long)]
        collector: Option<String>,
        #[arg(long)]
        foil: bool,
        #[arg(long)]
        etched: bool,
        #[arg(long, default_value = "NM")]
        condition: String,
        #[arg(long, default_value_t = 1)]
        quantity: i64,
        #[arg(long)]
        target_cents: Option<i64>,
        #[arg(long, default_value = "")]
        notes: String,
    },
    List,
    Remove { id: i64 },
}

#[derive(Subcommand)]
enum DeckCmd {
    Create {
        name: String,
        #[arg(long, default_value = "constructed")]
        mode: String,
        #[arg(long, default_value = "standard")]
        format: String,
        #[arg(long)]
        commander: Option<String>,
    },
    List,
    Show { id: i64 },
    Delete { id: i64 },
    Add {
        id: i64,
        name: String,
        #[arg(long, default_value_t = 1)]
        qty: i64,
        #[arg(long, default_value = "main")]
        board: String,
        #[arg(long)]
        set: Option<String>,
        #[arg(long)]
        collector: Option<String>,
        #[arg(long)]
        foil: bool,
        #[arg(long)]
        etched: bool,
        #[arg(long, default_value = "NM")]
        condition: String,
    },
    Remove {
        id: i64,
        name: String,
        #[arg(long, default_value = "main")]
        board: String,
    },
    Import {
        file: PathBuf,
        name: String,
        #[arg(long, default_value = "auto")]
        format: String,
        #[arg(long, default_value = "constructed")]
        mode: String,
        #[arg(long = "deck-format", default_value = "standard")]
        deck_format: String,
        #[arg(long)]
        commander: Option<String>,
        #[arg(long)]
        source: Option<String>,
    },
    Export {
        id: i64,
        #[arg(long, default_value = "plain")]
        format: String,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    Stats {
        id: i64,
        #[arg(long, default_value = "json")]
        format: String,
    },
    Legality {
        id: i64,
        #[arg(long, default_value = "standard")]
        format: String,
    },
}

#[derive(Subcommand)]
enum AlertsCmd {
    List,
    Create {
        card_name: String,
        #[arg(long)]
        set: Option<String>,
        #[arg(long)]
        vendor: String,
        #[arg(long, default_value = "above")]
        direction: String,
        #[arg(long)]
        threshold_cents: i64,
    },
    Delete { id: i64 },
    Evaluate,
}

#[derive(Subcommand)]
enum PricesCmd {
    List,
    Set {
        card_name: String,
        #[arg(long)]
        set: String,
        #[arg(long)]
        vendor: String,
        #[arg(long)]
        price_cents: i64,
        #[arg(long)]
        currency: Option<String>,
        #[arg(long, default_value = "normal")]
        finish: String,
    },
    Import {
        file: PathBuf,
        #[arg(long)]
        source: Option<String>,
    },
    Export { file: PathBuf },
}

#[derive(Subcommand)]
enum SealedCmd {
    Generate {
        #[arg(long)]
        seed: String,
        #[arg(long = "set", default_value = "M21")]
        set_code: String,
        #[arg(long, default_value_t = 6)]
        boosters: u32,
        #[arg(long, default_value = "json")]
        format: String,
    },
    Build {
        #[arg(long)]
        seed: String,
        #[arg(long = "set", default_value = "M21")]
        set_code: String,
        #[arg(long, default_value_t = 6)]
        boosters: u32,
        name: String,
        #[arg(long, default_value = "sealed")]
        deck_format: String,
    },
}

#[derive(Subcommand)]
enum ProvidersCmd {
    List,
    Enable { id: String },
    Disable { id: String },
    Run {
        id: String,
        #[arg(long)]
        message: Option<String>,
    },
}

#[derive(Subcommand)]
enum AccountsCmd {
    List,
    Create {
        username: String,
        #[arg(long)]
        display_name: Option<String>,
    },
    Delete { id: i64 },
}

#[derive(Subcommand)]
enum StoreCmd {
    List,
    Orders {
        #[arg(long)]
        account: Option<i64>,
    },
    Buy {
        #[arg(long)]
        account: i64,
        #[arg(long = "stock-id")]
        stock_id: i64,
        #[arg(long, default_value_t = 1)]
        quantity: i64,
    },
}

#[derive(Subcommand)]
enum TradesCmd {
    List,
    Propose {
        #[arg(long)]
        from: i64,
        #[arg(long)]
        to: i64,
        #[arg(long)]
        offer: String,
        #[arg(long)]
        request: String,
    },
    Accept { id: i64 },
    Reject { id: i64 },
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
        if raw.trim_start().starts_with('{') {
            bail!("bad_request: global --import accepts a collection CSV; use deck/prices import commands for other inputs");
        }
        let source = format!("file:{}", path.display());
        let summary = import_collection_text(&conn, &data_dir, &raw, &source)?;
        import_summary = Some(summary);
        eprintln!("imported collection from {}", path.display());
    }
    let mut export_summary: Option<Value> = None;
    if let Some(path) = &cli.export {
        let summary = export_snapshot_file(&conn, path)?;
        export_summary = Some(summary);
        eprintln!("exported snapshot to {}", path.display());
    }

    let command = match cli.command {
        Some(cmd) => cmd,
        None => {
            if let Some(v) = import_summary {
                print_json(&v);
                return Ok(());
            }
            if let Some(v) = export_summary {
                print_json(&v);
                return Ok(());
            }
            Command::Serve {
                addr: "127.0.0.1:18119".into(),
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
                eprintln!("port-p19-mtgdesktopcompanion listening on http://{addr}");
                axum::serve(listener, app).await?;
                Ok::<(), anyhow::Error>(())
            })?;
        }
        Command::Collection { cmd } => match cmd {
            CollectionCmd::Add(args) => {
                let line = collection_line_from_add(&args)?;
                let id = insert_collection_line(&conn, &line)?;
                print_json(&collection_item_value(&conn, id)?);
            }
            CollectionCmd::List => print_json(&collection_value(&conn)?),
            CollectionCmd::Remove { id } => {
                let n = conn.execute("DELETE FROM collection_items WHERE id = ?1", [id])?;
                if n == 0 {
                    bail!("not_found: collection item {id} not found");
                }
                print_json(&json!({"object": "collection_item_deleted", "id": id, "deleted": true}));
            }
            CollectionCmd::Import { file, source } => {
                let raw = fs::read_to_string(&file).with_context(|| format!("read {}", file.display()))?;
                let source = source.unwrap_or_else(|| format!("file:{}", file.display()));
                print_json(&import_collection_text(&conn, &data_dir, &raw, &source)?);
            }
            CollectionCmd::Export { file } => {
                let lines = collection_lines(&conn)?;
                let csv = export_collection_csv(&lines);
                fs::write(&file, csv.as_bytes()).with_context(|| format!("write {}", file.display()))?;
                print_json(&json!({
                    "object": "collection_export",
                    "path": file.display().to_string(),
                    "rows": lines.len(),
                    "bytes": csv.len()
                }));
            }
        },
        Command::Stock { cmd } => match cmd {
            StockCmd::Add { name, set, collector, foil, etched, condition, quantity, ask_cents } => {
                let cond = normalize_condition(&condition).map_err(|e| anyhow!("bad_request: {e}"))?;
                let id = insert_stock_item(&conn, &name, set.as_deref().unwrap_or(""), collector.as_deref().unwrap_or(""), foil, etched, &cond, quantity, ask_cents)?;
                print_json(&stock_item_value(&conn, id)?);
            }
            StockCmd::List => print_json(&stock_value(&conn)?),
            StockCmd::Update { id, quantity, ask_cents } => {
                let v = update_stock_item(&conn, id, quantity, ask_cents)?;
                print_json(&v);
            }
            StockCmd::Remove { id } => {
                let n = conn.execute("DELETE FROM stock_items WHERE id = ?1", [id])?;
                if n == 0 {
                    bail!("not_found: stock item {id} not found");
                }
                print_json(&json!({"object": "stock_item_deleted", "id": id, "deleted": true}));
            }
        },
        Command::Wishlist { cmd } => match cmd {
            WishlistCmd::Add { name, set, collector, foil, etched, condition, quantity, target_cents, notes } => {
                let cond = normalize_condition(&condition).map_err(|e| anyhow!("bad_request: {e}"))?;
                let id = insert_wishlist_item(&conn, &name, set.as_deref().unwrap_or(""), collector.as_deref().unwrap_or(""), foil, etched, &cond, quantity, target_cents, &notes)?;
                print_json(&wishlist_item_value(&conn, id)?);
            }
            WishlistCmd::List => print_json(&wishlist_value(&conn)?),
            WishlistCmd::Remove { id } => {
                let n = conn.execute("DELETE FROM wishlist_items WHERE id = ?1", [id])?;
                if n == 0 {
                    bail!("not_found: wishlist item {id} not found");
                }
                print_json(&json!({"object": "wishlist_item_deleted", "id": id, "deleted": true}));
            }
        },
        Command::Deck { cmd } => match cmd {
            DeckCmd::Create { name, mode, format, commander } => {
                let id = create_deck(&conn, &name, &mode, &format, commander.as_deref(), "user")?;
                print_json(&deck_value(&conn, id)?);
            }
            DeckCmd::List => print_json(&decks_list_value(&conn)?),
            DeckCmd::Show { id } => print_json(&deck_value(&conn, id)?),
            DeckCmd::Delete { id } => {
                let n = conn.execute("DELETE FROM decks WHERE id = ?1", [id])?;
                if n == 0 {
                    bail!("not_found: deck {id} not found");
                }
                print_json(&json!({"object": "deck_deleted", "id": id, "deleted": true}));
            }
            DeckCmd::Add { id, name, qty, board, set, collector, foil, etched, condition } => {
                let line = add_deck_card(&conn, id, &name, set.as_deref(), collector.as_deref(), qty, &board, foil, etched, &condition)?;
                print_json(&json!({"object": "deck_card", "deck_id": id, "card": line}));
            }
            DeckCmd::Remove { id, name, board } => {
                let removed = remove_deck_card(&conn, id, &name, &board)?;
                print_json(&json!({"object": "deck_card_removed", "deck_id": id, "removed": removed}));
            }
            DeckCmd::Import { file, name, format, mode, deck_format, commander, source } => {
                let raw = fs::read_to_string(&file).with_context(|| format!("read {}", file.display()))?;
                let source = source.unwrap_or_else(|| format!("file:{}", file.display()));
                let summary = import_deck_text(&conn, &data_dir, &raw, &name, &format, &mode, &deck_format, commander.as_deref(), &source)?;
                print_json(&summary);
            }
            DeckCmd::Export { id, format, out } => {
                let content = deck_export_content(&conn, id, &format)?;
                if let Some(path) = out {
                    fs::write(&path, content.as_bytes()).with_context(|| format!("write {}", path.display()))?;
                    print_json(&json!({
                        "object": "deck_export",
                        "deck_id": id,
                        "format": format,
                        "out": path.display().to_string(),
                        "bytes": content.len(),
                        "sha256": sha256_hex(content.as_bytes())
                    }));
                } else {
                    print!("{content}");
                }
            }
            DeckCmd::Stats { id, format } => {
                let stats = deck_stats_value(&conn, id)?;
                let fmt = format.trim().to_ascii_lowercase();
                if fmt == "json" {
                    print_json(&stats);
                } else if fmt == "text" {
                    print_deck_stats_text(&stats);
                } else {
                    bail!("bad_request: unknown --format {format}; expected json|text");
                }
            }
            DeckCmd::Legality { id, format } => {
                let v = deck_legality_value(&conn, id, &format)?;
                print_json(&v);
            }
        },
        Command::Search { query, limit, offset, format } => {
            let parsed = parse_search_query(&query).map_err(|e| anyhow!("bad_query: {e}"))?;
            let cards = load_cards(&conn)?;
            let res = run_search(&cards, &parsed, limit.unwrap_or(50), offset.unwrap_or(0))
                .map_err(|e| anyhow!("bad_query: {e}"))?;
            let fmt = format.trim().to_ascii_lowercase();
            if fmt == "json" {
                print_json(&json!({
                    "object": "list",
                    "query": query,
                    "total": res.total,
                    "limit": res.limit,
                    "offset": res.offset,
                    "cards": res.cards
                }));
            } else if fmt == "text" {
                for c in &res.cards {
                    println!(
                        "{} ({} {}) [{}] cmc={} {}",
                        c.name, c.set_code, c.collector_number, c.rarity, c.cmc, c.type_line
                    );
                }
            } else {
                bail!("bad_request: unknown --format {format}; expected json|text");
            }
        }
        Command::Card { name, set } => {
            print_json(&card_value(&conn, &name, set.as_deref())?);
        }
        Command::Dashboard { format } => {
            let v = dashboard_value(&conn)?;
            let fmt = format.trim().to_ascii_lowercase();
            if fmt == "json" {
                print_json(&v);
            } else if fmt == "text" {
                print_dashboard_text(&v);
            } else {
                bail!("bad_request: unknown --format {format}; expected json|text");
            }
        }
        Command::Alerts { cmd } => match cmd {
            AlertsCmd::List => print_json(&alerts_value(&conn)?),
            AlertsCmd::Create { card_name, set, vendor, direction, threshold_cents } => {
                print_json(&create_alert(&conn, &card_name, set.as_deref().unwrap_or(""), &vendor, &direction, threshold_cents)?);
            }
            AlertsCmd::Delete { id } => {
                let n = conn.execute("DELETE FROM alerts WHERE id = ?1", [id])?;
                if n == 0 {
                    bail!("not_found: alert {id} not found");
                }
                print_json(&json!({"object": "alert_deleted", "id": id, "deleted": true}));
            }
            AlertsCmd::Evaluate => print_json(&evaluate_alerts(&conn)?),
        },
        Command::Prices { cmd } => match cmd {
            PricesCmd::List => print_json(&prices_value(&conn)?),
            PricesCmd::Set { card_name, set, vendor, price_cents, currency, finish } => {
                print_json(&set_price(&conn, &card_name, &set, &vendor, price_cents, currency.as_deref(), &finish)?);
            }
            PricesCmd::Import { file, source } => {
                let raw = fs::read_to_string(&file).with_context(|| format!("read {}", file.display()))?;
                let source = source.unwrap_or_else(|| format!("file:{}", file.display()));
                print_json(&import_prices_text(&conn, &data_dir, &raw, &source)?);
            }
            PricesCmd::Export { file } => {
                let entries = load_prices(&conn)?;
                let csv = export_price_csv(&entries);
                fs::write(&file, csv.as_bytes()).with_context(|| format!("write {}", file.display()))?;
                print_json(&json!({
                    "object": "price_export",
                    "path": file.display().to_string(),
                    "rows": entries.len(),
                    "bytes": csv.len()
                }));
            }
        },
        Command::Sealed { cmd } => match cmd {
            SealedCmd::Generate { seed, set_code, boosters, format } => {
                let cards = load_cards(&conn)?;
                let pool = sealed_generate(&cards, &set_code, &seed, boosters).map_err(|e| anyhow!("bad_query: {e}"))?;
                let v = sealed_pool_value(&pool);
                let fmt = format.trim().to_ascii_lowercase();
                if fmt == "json" {
                    print_json(&v);
                } else if fmt == "text" {
                    print_sealed_text(&pool);
                } else {
                    bail!("bad_request: unknown --format {format}; expected json|text");
                }
            }
            SealedCmd::Build { seed, set_code, boosters, name, deck_format } => {
                let cards = load_cards(&conn)?;
                let plan = sealed_build_plan(&cards, &set_code, &seed, boosters).map_err(|e| anyhow!("bad_query: {e}"))?;
                let v = create_sealed_deck(&conn, &plan, &name, &deck_format, &seed, &set_code, boosters)?;
                print_json(&v);
            }
        },
        Command::Providers { cmd } => match cmd {
            ProvidersCmd::List => print_json(&providers_value(&conn)?),
            ProvidersCmd::Enable { id } => print_json(&set_provider_enabled(&conn, &id, true)?),
            ProvidersCmd::Disable { id } => print_json(&set_provider_enabled(&conn, &id, false)?),
            ProvidersCmd::Run { id, message } => print_json(&run_provider(&conn, &data_dir, &id, message.as_deref())?),
        },
        Command::Accounts { cmd } => match cmd {
            AccountsCmd::List => print_json(&accounts_value(&conn)?),
            AccountsCmd::Create { username, display_name } => {
                print_json(&create_account(&conn, &username, display_name.as_deref())?);
            }
            AccountsCmd::Delete { id } => {
                let n = conn.execute("DELETE FROM accounts WHERE id = ?1", [id])?;
                if n == 0 {
                    bail!("not_found: account {id} not found");
                }
                print_json(&json!({"object": "account_deleted", "id": id, "deleted": true}));
            }
        },
        Command::Store { cmd } => match cmd {
            StoreCmd::List => print_json(&store_listings(&conn)?),
            StoreCmd::Orders { account } => print_json(&orders_value(&conn, account)?),
            StoreCmd::Buy { account, stock_id, quantity } => {
                print_json(&create_store_order(&conn, account, &[(stock_id, quantity)])?);
            }
        },
        Command::Trades { cmd } => match cmd {
            TradesCmd::List => print_json(&trades_value(&conn)?),
            TradesCmd::Propose { from, to, offer, request } => {
                let offer_lines = parse_trade_spec(&offer).map_err(|e| anyhow!("bad_request: {e}"))?;
                let request_lines = parse_trade_spec(&request).map_err(|e| anyhow!("bad_request: {e}"))?;
                print_json(&create_trade(&conn, from, to, &offer_lines, &request_lines)?);
            }
            TradesCmd::Accept { id } => print_json(&set_trade_status(&conn, id, "accepted")?),
            TradesCmd::Reject { id } => print_json(&set_trade_status(&conn, id, "rejected")?),
        },
        Command::Formats => print_json(&formats_value(&conn)?),
        Command::Stats => print_json(&stats_value(&conn)?),
        Command::Provenance => print_json(&provenance_value(&conn, &data_dir)?),
        Command::Export { file } => print_json(&export_snapshot_file(&conn, &file)?),
    }
    Ok(())
}

fn print_json(value: &Value) {
    println!("{}", serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".into()));
}

// ---------------------------------------------------------------------------
// Fixture seeding + loaders
// ---------------------------------------------------------------------------

fn seed_if_empty(conn: &Connection, data_dir: &Path) -> Result<()> {
    let count = |table: &str| -> Result<i64> {
        Ok(conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))?)
    };
    if count("cards")? == 0 {
        let catalog = parse_cards_json(FIXTURE_CARDS).map_err(|e| anyhow!("bad_request: {e}"))?;
        let tx = conn.unchecked_transaction()?;
        for c in &catalog.cards {
            tx.execute(
                "INSERT INTO cards(name,set_code,collector_number,rarity,mana_cost,cmc,colors_json,color_identity_json,type_line,oracle_text,power,toughness)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
                params![
                    c.name,
                    c.set_code,
                    c.collector_number,
                    c.rarity,
                    c.mana_cost,
                    c.cmc,
                    serde_json::to_string(&c.colors)?,
                    serde_json::to_string(&c.color_identity)?,
                    c.type_line,
                    c.oracle_text,
                    c.power,
                    c.toughness
                ],
            )?;
        }
        tx.commit()?;
        record_provenance(data_dir, "embedded:fixtures/cards.json", &sha256_hex(FIXTURE_CARDS.as_bytes()), FIXTURE_CARDS.len())?;
    }
    if count("prices")? == 0 {
        let entries = parse_price_csv(FIXTURE_PRICES).map_err(|e| anyhow!("bad_request: {e}"))?;
        let tx = conn.unchecked_transaction()?;
        for p in &entries {
            tx.execute(
                "INSERT OR REPLACE INTO prices(card_name,set_code,vendor,finish,price_cents,currency) VALUES (?1,?2,?3,?4,?5,?6)",
                params![p.card_name, p.set_code, p.vendor, p.finish, p.price_cents as i64, p.currency],
            )?;
        }
        tx.commit()?;
        record_provenance(data_dir, "embedded:fixtures/prices.csv", &sha256_hex(FIXTURE_PRICES.as_bytes()), FIXTURE_PRICES.len())?;
    }
    if count("formats")? == 0 {
        let formats = parse_formats_json(FIXTURE_FORMATS).map_err(|e| anyhow!("bad_request: {e}"))?;
        let tx = conn.unchecked_transaction()?;
        for f in &formats {
            tx.execute(
                "INSERT INTO formats(name,label,allowed_sets_json,banned_json,min_deck_size,max_copies,max_sideboard,singleton,require_commander)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                params![
                    f.name,
                    f.label,
                    serde_json::to_string(&f.allowed_sets)?,
                    serde_json::to_string(&f.banned)?,
                    f.min_deck_size,
                    f.max_copies,
                    f.max_sideboard,
                    f.singleton as i64,
                    f.require_commander as i64
                ],
            )?;
        }
        tx.commit()?;
        record_provenance(data_dir, "embedded:fixtures/formats.json", &sha256_hex(FIXTURE_FORMATS.as_bytes()), FIXTURE_FORMATS.len())?;
    }
    if count("providers")? == 0 {
        let providers = parse_providers_json(FIXTURE_PROVIDERS).map_err(|e| anyhow!("bad_request: {e}"))?;
        let tx = conn.unchecked_transaction()?;
        for p in &providers {
            tx.execute(
                "INSERT INTO providers(id,kind,name,enabled,permission_mode,config_json) VALUES (?1,?2,?3,?4,?5,?6)",
                params![
                    p.id,
                    p.kind,
                    p.name,
                    p.enabled as i64,
                    p.permission_mode,
                    serde_json::to_string(&p.config)?
                ],
            )?;
        }
        tx.commit()?;
        record_provenance(data_dir, "embedded:fixtures/providers.json", &sha256_hex(FIXTURE_PROVIDERS.as_bytes()), FIXTURE_PROVIDERS.len())?;
    }
    Ok(())
}

fn load_cards(conn: &Connection) -> Result<Vec<Card>> {
    let mut stmt = conn.prepare(
        "SELECT name,set_code,collector_number,rarity,mana_cost,cmc,colors_json,color_identity_json,type_line,oracle_text,power,toughness
         FROM cards ORDER BY name COLLATE NOCASE, set_code, collector_number",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, f64>(5)?,
            r.get::<_, String>(6)?,
            r.get::<_, String>(7)?,
            r.get::<_, String>(8)?,
            r.get::<_, String>(9)?,
            r.get::<_, Option<String>>(10)?,
            r.get::<_, Option<String>>(11)?,
        ))
    })?;
    let mut cards = Vec::new();
    for row in rows {
        let (name, set_code, collector_number, rarity, mana_cost, cmc, colors_json, color_identity_json, type_line, oracle_text, power, toughness) = row?;
        cards.push(Card {
            name,
            set_code,
            collector_number,
            rarity,
            mana_cost,
            cmc,
            colors: serde_json::from_str(&colors_json).unwrap_or_default(),
            color_identity: serde_json::from_str(&color_identity_json).unwrap_or_default(),
            type_line,
            oracle_text,
            power,
            toughness,
        });
    }
    Ok(cards)
}

fn load_prices(conn: &Connection) -> Result<Vec<PriceEntry>> {
    let mut stmt = conn.prepare(
        "SELECT card_name,set_code,vendor,price_cents,currency,finish FROM prices ORDER BY card_name COLLATE NOCASE, set_code, vendor, finish",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(PriceEntry {
            card_name: r.get(0)?,
            set_code: r.get(1)?,
            vendor: r.get(2)?,
            price_cents: r.get::<_, i64>(3)?.max(0) as u64,
            currency: r.get(4)?,
            finish: r.get(5)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

fn load_formats(conn: &Connection) -> Result<Vec<FormatDef>> {
    let mut stmt = conn.prepare(
        "SELECT name,label,allowed_sets_json,banned_json,min_deck_size,max_copies,max_sideboard,singleton,require_commander
         FROM formats ORDER BY name",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(FormatDef {
            name: r.get(0)?,
            label: r.get(1)?,
            allowed_sets: serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or_default(),
            banned: serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default(),
            min_deck_size: r.get(4)?,
            max_copies: r.get(5)?,
            max_sideboard: r.get(6)?,
            singleton: r.get::<_, i64>(7)? != 0,
            require_commander: r.get::<_, i64>(8)? != 0,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

fn load_providers(conn: &Connection) -> Result<Vec<ProviderDef>> {
    let mut stmt = conn.prepare("SELECT id,kind,name,enabled,permission_mode,config_json FROM providers ORDER BY kind, id")?;
    let rows = stmt.query_map([], |r| {
        Ok(ProviderDef {
            id: r.get(0)?,
            kind: r.get(1)?,
            name: r.get(2)?,
            enabled: r.get::<_, i64>(3)? != 0,
            permission_mode: r.get(4)?,
            config: serde_json::from_str(&r.get::<_, String>(5)?).unwrap_or(Value::Null),
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Collection / stock / wishlist storage
// ---------------------------------------------------------------------------

fn collection_line_from_add(args: &CollectionAddArgs) -> Result<CollectionLine> {
    if args.name.trim().is_empty() {
        bail!("bad_request: card name is required");
    }
    if args.quantity <= 0 {
        bail!("bad_request: quantity must be positive");
    }
    if let Some(p) = args.purchase_price_cents {
        if p < 0 {
            bail!("bad_request: purchase_price_cents must be non-negative");
        }
    }
    let condition = normalize_condition(&args.condition).map_err(|e| anyhow!("bad_request: {e}"))?;
    Ok(CollectionLine {
        name: args.name.trim().to_string(),
        set_code: args.set.clone().unwrap_or_default().trim().to_ascii_uppercase(),
        collector_number: args.collector.clone().unwrap_or_default().trim().to_string(),
        foil: args.foil,
        etched: args.etched,
        condition,
        quantity: args.quantity,
        purchase_price_cents: args.purchase_price_cents,
    })
}

fn insert_collection_line(conn: &Connection, line: &CollectionLine) -> Result<i64> {
    if line.name.trim().is_empty() {
        bail!("bad_request: card name is required");
    }
    if line.quantity <= 0 {
        bail!("bad_request: quantity must be positive");
    }
    if let Some(p) = line.purchase_price_cents {
        if p < 0 {
            bail!("bad_request: purchase_price_cents must be non-negative");
        }
    }
    let condition = normalize_condition(&line.condition).map_err(|e| anyhow!("bad_request: {e}"))?;
    conn.execute(
        "INSERT INTO collection_items(name,set_code,collector_number,foil,etched,condition,quantity,purchase_price_cents)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
         ON CONFLICT(name,set_code,collector_number,foil,etched,condition) DO UPDATE SET
           quantity = quantity + excluded.quantity,
           purchase_price_cents = COALESCE(excluded.purchase_price_cents, purchase_price_cents),
           updated_at = datetime('now')",
        params![
            line.name.trim(),
            line.set_code,
            line.collector_number,
            line.foil as i64,
            line.etched as i64,
            condition,
            line.quantity,
            line.purchase_price_cents
        ],
    )?;
    let id: i64 = conn.query_row(
        "SELECT id FROM collection_items WHERE name = ?1 AND set_code = ?2 AND collector_number = ?3 AND foil = ?4 AND etched = ?5 AND condition = ?6",
        params![line.name.trim(), line.set_code, line.collector_number, line.foil as i64, line.etched as i64, line.condition],
        |r| r.get(0),
    )?;
    Ok(id)
}

fn import_collection_text(conn: &Connection, data_dir: &Path, raw: &str, source: &str) -> Result<Value> {
    let summary: CollectionImport = parse_collection_csv(raw).map_err(|e| anyhow!("bad_query: {e}"))?;
    let tx = conn.unchecked_transaction()?;
    for line in &summary.lines {
        tx.execute(
            "INSERT INTO collection_items(name,set_code,collector_number,foil,etched,condition,quantity,purchase_price_cents)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
             ON CONFLICT(name,set_code,collector_number,foil,etched,condition) DO UPDATE SET
               quantity = quantity + excluded.quantity,
               purchase_price_cents = COALESCE(excluded.purchase_price_cents, purchase_price_cents),
               updated_at = datetime('now')",
            params![
                line.name.trim(),
                line.set_code,
                line.collector_number,
                line.foil as i64,
                line.etched as i64,
                line.condition,
                line.quantity,
                line.purchase_price_cents
            ],
        )?;
    }
    tx.commit()?;
    let sha = sha256_hex(raw.as_bytes());
    record_provenance(data_dir, source, &sha, raw.len())?;
    Ok(json!({
        "object": "collection_import",
        "format": "csv",
        "rows": summary.rows,
        "unique_rows": summary.unique_rows,
        "total_copies": summary.total_copies,
        "foil_rows": summary.foil_rows,
        "etched_rows": summary.etched_rows,
        "conditions": summary.conditions,
        "sha256": sha,
        "source": source
    }))
}

fn collection_lines(conn: &Connection) -> Result<Vec<CollectionLine>> {
    let mut stmt = conn.prepare(
        "SELECT name,set_code,collector_number,foil,etched,condition,quantity,purchase_price_cents
         FROM collection_items ORDER BY id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(CollectionLine {
            name: r.get(0)?,
            set_code: r.get(1)?,
            collector_number: r.get(2)?,
            foil: r.get::<_, i64>(3)? != 0,
            etched: r.get::<_, i64>(4)? != 0,
            condition: r.get(5)?,
            quantity: r.get(6)?,
            purchase_price_cents: r.get(7)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

fn collection_rows_value(conn: &Connection) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare(
        "SELECT id,name,set_code,collector_number,foil,etched,condition,quantity,purchase_price_cents,added_at,updated_at
         FROM collection_items ORDER BY id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(json!({
            "id": r.get::<_, i64>(0)?,
            "name": r.get::<_, String>(1)?,
            "set_code": r.get::<_, String>(2)?,
            "collector_number": r.get::<_, String>(3)?,
            "foil": r.get::<_, i64>(4)? != 0,
            "etched": r.get::<_, i64>(5)? != 0,
            "condition": r.get::<_, String>(6)?,
            "quantity": r.get::<_, i64>(7)?,
            "purchase_price_cents": r.get::<_, Option<i64>>(8)?,
            "added_at": r.get::<_, String>(9)?,
            "updated_at": r.get::<_, String>(10)?,
        }))
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

fn collection_item_value(conn: &Connection, id: i64) -> Result<Value> {
    let mut rows = collection_rows_value(conn)?;
    let pos = rows.iter().position(|v| v.get("id").and_then(Value::as_i64) == Some(id));
    match pos {
        Some(i) => Ok(json!({"object": "collection_item", "item": rows.remove(i)})),
        None => bail!("not_found: collection item {id} not found"),
    }
}

fn collection_value(conn: &Connection) -> Result<Value> {
    let rows = collection_rows_value(conn)?;
    let mut total_copies = 0i64;
    let mut conditions: BTreeMap<String, i64> = BTreeMap::new();
    let mut finishes = (0i64, 0i64, 0i64);
    for r in &rows {
        total_copies += r.get("quantity").and_then(Value::as_i64).unwrap_or(0);
        let cond = r.get("condition").and_then(Value::as_str).unwrap_or("NM").to_string();
        *conditions.entry(cond).or_insert(0) += 1;
        let foil = r.get("foil").and_then(Value::as_bool).unwrap_or(false);
        let etched = r.get("etched").and_then(Value::as_bool).unwrap_or(false);
        if etched {
            finishes.2 += 1;
        } else if foil {
            finishes.1 += 1;
        } else {
            finishes.0 += 1;
        }
    }
    Ok(json!({
        "object": "collection",
        "total_rows": rows.len(),
        "total_copies": total_copies,
        "conditions": conditions,
        "finishes": {"normal": finishes.0, "foil": finishes.1, "etched": finishes.2},
        "items": rows
    }))
}

fn stock_rows_value(conn: &Connection) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare(
        "SELECT id,name,set_code,collector_number,foil,etched,condition,quantity,ask_cents,added_at,updated_at
         FROM stock_items ORDER BY id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(json!({
            "id": r.get::<_, i64>(0)?,
            "name": r.get::<_, String>(1)?,
            "set_code": r.get::<_, String>(2)?,
            "collector_number": r.get::<_, String>(3)?,
            "foil": r.get::<_, i64>(4)? != 0,
            "etched": r.get::<_, i64>(5)? != 0,
            "condition": r.get::<_, String>(6)?,
            "quantity": r.get::<_, i64>(7)?,
            "ask_cents": r.get::<_, Option<i64>>(8)?,
            "added_at": r.get::<_, String>(9)?,
            "updated_at": r.get::<_, String>(10)?,
        }))
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

fn stock_value(conn: &Connection) -> Result<Value> {
    let items = stock_rows_value(conn)?;
    let total_copies: i64 = items.iter().map(|v| v.get("quantity").and_then(Value::as_i64).unwrap_or(0)).sum();
    Ok(json!({"object": "stock", "total_rows": items.len(), "total_copies": total_copies, "items": items}))
}

fn insert_stock_item(
    conn: &Connection,
    name: &str,
    set_code: &str,
    collector_number: &str,
    foil: bool,
    etched: bool,
    condition: &str,
    quantity: i64,
    ask_cents: Option<i64>,
) -> Result<i64> {
    if name.trim().is_empty() {
        bail!("bad_request: card name is required");
    }
    if quantity <= 0 {
        bail!("bad_request: quantity must be positive");
    }
    if let Some(a) = ask_cents {
        if a < 0 {
            bail!("bad_request: ask_cents must be non-negative");
        }
    }
    let condition = normalize_condition(condition).map_err(|e| anyhow!("bad_request: {e}"))?;
    conn.execute(
        "INSERT INTO stock_items(name,set_code,collector_number,foil,etched,condition,quantity,ask_cents)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
         ON CONFLICT(name,set_code,collector_number,foil,etched,condition) DO UPDATE SET
           quantity = quantity + excluded.quantity,
           ask_cents = COALESCE(excluded.ask_cents, ask_cents),
           updated_at = datetime('now')",
        params![
            name.trim(),
            set_code.trim().to_ascii_uppercase(),
            collector_number.trim(),
            foil as i64,
            etched as i64,
            condition,
            quantity,
            ask_cents
        ],
    )?;
    let id: i64 = conn.query_row(
        "SELECT id FROM stock_items WHERE name = ?1 AND set_code = ?2 AND collector_number = ?3 AND foil = ?4 AND etched = ?5 AND condition = ?6",
        params![name.trim(), set_code.trim().to_ascii_uppercase(), collector_number.trim(), foil as i64, etched as i64, condition],
        |r| r.get(0),
    )?;
    Ok(id)
}

fn stock_item_value(conn: &Connection, id: i64) -> Result<Value> {
    let mut rows = stock_rows_value(conn)?;
    let pos = rows.iter().position(|v| v.get("id").and_then(Value::as_i64) == Some(id));
    match pos {
        Some(i) => Ok(json!({"object": "stock_item", "item": rows.remove(i)})),
        None => bail!("not_found: stock item {id} not found"),
    }
}

fn update_stock_item(conn: &Connection, id: i64, quantity: Option<i64>, ask_cents: Option<i64>) -> Result<Value> {
    if quantity.is_none() && ask_cents.is_none() {
        bail!("bad_request: provide --quantity and/or --ask-cents");
    }
    if let Some(q) = quantity {
        if q <= 0 {
            bail!("bad_request: quantity must be positive");
        }
        let n = conn.execute("UPDATE stock_items SET quantity = ?1, updated_at = datetime('now') WHERE id = ?2", params![q, id])?;
        if n == 0 {
            bail!("not_found: stock item {id} not found");
        }
    }
    if let Some(a) = ask_cents {
        if a < 0 {
            bail!("bad_request: ask_cents must be non-negative");
        }
        conn.execute("UPDATE stock_items SET ask_cents = ?1, updated_at = datetime('now') WHERE id = ?2", params![a, id])?;
    }
    stock_item_value(conn, id)
}

fn wishlist_rows_value(conn: &Connection) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare(
        "SELECT id,name,set_code,collector_number,foil,etched,condition,quantity,target_cents,notes,added_at,updated_at
         FROM wishlist_items ORDER BY id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(json!({
            "id": r.get::<_, i64>(0)?,
            "name": r.get::<_, String>(1)?,
            "set_code": r.get::<_, String>(2)?,
            "collector_number": r.get::<_, String>(3)?,
            "foil": r.get::<_, i64>(4)? != 0,
            "etched": r.get::<_, i64>(5)? != 0,
            "condition": r.get::<_, String>(6)?,
            "quantity": r.get::<_, i64>(7)?,
            "target_cents": r.get::<_, Option<i64>>(8)?,
            "notes": r.get::<_, String>(9)?,
            "added_at": r.get::<_, String>(10)?,
            "updated_at": r.get::<_, String>(11)?,
        }))
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

fn wishlist_value(conn: &Connection) -> Result<Value> {
    let items = wishlist_rows_value(conn)?;
    let total_copies: i64 = items.iter().map(|v| v.get("quantity").and_then(Value::as_i64).unwrap_or(0)).sum();
    Ok(json!({"object": "wishlist", "total_rows": items.len(), "total_copies": total_copies, "items": items}))
}

fn insert_wishlist_item(
    conn: &Connection,
    name: &str,
    set_code: &str,
    collector_number: &str,
    foil: bool,
    etched: bool,
    condition: &str,
    quantity: i64,
    target_cents: Option<i64>,
    notes: &str,
) -> Result<i64> {
    if name.trim().is_empty() {
        bail!("bad_request: card name is required");
    }
    if quantity <= 0 {
        bail!("bad_request: quantity must be positive");
    }
    if let Some(t) = target_cents {
        if t < 0 {
            bail!("bad_request: target_cents must be non-negative");
        }
    }
    let condition = normalize_condition(condition).map_err(|e| anyhow!("bad_request: {e}"))?;
    conn.execute(
        "INSERT INTO wishlist_items(name,set_code,collector_number,foil,etched,condition,quantity,target_cents,notes)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
         ON CONFLICT(name,set_code,collector_number,foil,etched,condition) DO UPDATE SET
           quantity = quantity + excluded.quantity,
           target_cents = COALESCE(excluded.target_cents, target_cents),
           notes = excluded.notes,
           updated_at = datetime('now')",
        params![
            name.trim(),
            set_code.trim().to_ascii_uppercase(),
            collector_number.trim(),
            foil as i64,
            etched as i64,
            condition,
            quantity,
            target_cents,
            notes
        ],
    )?;
    let id: i64 = conn.query_row(
        "SELECT id FROM wishlist_items WHERE name = ?1 AND set_code = ?2 AND collector_number = ?3 AND foil = ?4 AND etched = ?5 AND condition = ?6",
        params![name.trim(), set_code.trim().to_ascii_uppercase(), collector_number.trim(), foil as i64, etched as i64, condition],
        |r| r.get(0),
    )?;
    Ok(id)
}

fn wishlist_item_value(conn: &Connection, id: i64) -> Result<Value> {
    let mut rows = wishlist_rows_value(conn)?;
    let pos = rows.iter().position(|v| v.get("id").and_then(Value::as_i64) == Some(id));
    match pos {
        Some(i) => Ok(json!({"object": "wishlist_item", "item": rows.remove(i)})),
        None => bail!("not_found: wishlist item {id} not found"),
    }
}

// ---------------------------------------------------------------------------
// Deck storage
// ---------------------------------------------------------------------------

fn resolve_card<'a>(cards: &'a [Card], name: &str, set_code: Option<&str>, collector: Option<&str>) -> Option<&'a Card> {
    let set = set_code.unwrap_or("").trim();
    let col = collector.unwrap_or("").trim();
    if set.is_empty() {
        cards.iter().find(|c| c.name.eq_ignore_ascii_case(name.trim()))
    } else {
        cards.iter().find(|c| {
            c.name.eq_ignore_ascii_case(name.trim())
                && c.set_code.eq_ignore_ascii_case(set)
                && (col.is_empty() || c.collector_number == col)
        })
    }
}

fn create_deck(conn: &Connection, name: &str, mode: &str, format: &str, commander: Option<&str>, source: &str) -> Result<i64> {
    let name = name.trim();
    if name.is_empty() {
        bail!("bad_request: deck name is required");
    }
    let mode = mode.trim().to_ascii_lowercase();
    if !matches!(mode.as_str(), "constructed" | "sealed") {
        bail!("bad_request: mode must be constructed or sealed");
    }
    let format = format.trim().to_ascii_lowercase();
    if format.is_empty() {
        bail!("bad_request: deck format is required");
    }
    conn.execute(
        "INSERT INTO decks(name,mode,format,commander,source) VALUES (?1,?2,?3,?4,?5)",
        params![name, mode, format, commander.map(str::trim), source],
    )?;
    Ok(conn.last_insert_rowid())
}

fn deck_exists(conn: &Connection, id: i64) -> Result<bool> {
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM decks WHERE id = ?1", [id], |r| r.get(0))?;
    Ok(n > 0)
}

fn load_deck_lines(conn: &Connection, deck_id: i64) -> Result<Vec<DeckLine>> {
    let mut stmt = conn.prepare(
        "SELECT name,set_code,collector_number,qty,board,foil,etched,condition FROM deck_cards
         WHERE deck_id = ?1
         ORDER BY CASE board WHEN 'commander' THEN 0 WHEN 'main' THEN 1 ELSE 2 END, name COLLATE NOCASE, set_code",
    )?;
    let rows = stmt.query_map([deck_id], |r| {
        Ok(DeckLine {
            name: r.get(0)?,
            set_code: r.get(1)?,
            collector_number: r.get(2)?,
            qty: r.get(3)?,
            board: r.get(4)?,
            foil: r.get::<_, i64>(5)? != 0,
            etched: r.get::<_, i64>(6)? != 0,
            condition: r.get(7)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

fn deck_value(conn: &Connection, id: i64) -> Result<Value> {
    let row: Option<(String, String, String, Option<String>, String, String, String)> = conn
        .query_row(
            "SELECT name,mode,format,commander,source,created_at,updated_at FROM decks WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
        )
        .optional()?;
    let Some((name, mode, format, commander, source, created_at, updated_at)) = row else {
        bail!("not_found: deck {id} not found");
    };
    let lines = load_deck_lines(conn, id)?;
    let cards = load_cards(conn)?;
    let stats = compute_deck_stats(&lines, &cards).map_err(|e| anyhow!("bad_request: {e}"))?;
    Ok(json!({
        "object": "deck",
        "id": id,
        "name": name,
        "mode": mode,
        "format": format,
        "commander": commander,
        "source": source,
        "created_at": created_at,
        "updated_at": updated_at,
        "cards": lines,
        "stats": stats
    }))
}

fn decks_list_value(conn: &Connection) -> Result<Value> {
    let mut stmt = conn.prepare("SELECT id,name,mode,format,commander,source,created_at,updated_at FROM decks ORDER BY id")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, Option<String>>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, String>(6)?,
            r.get::<_, String>(7)?,
        ))
    })?;
    let mut decks = Vec::new();
    for row in rows {
        let (id, name, mode, format, commander, source, created_at, updated_at) = row?;
        let lines = load_deck_lines(conn, id)?;
        let total: i64 = lines.iter().map(|l| l.qty).sum();
        let main: i64 = lines.iter().filter(|l| l.board == "main").map(|l| l.qty).sum();
        decks.push(json!({
            "id": id,
            "name": name,
            "mode": mode,
            "format": format,
            "commander": commander,
            "source": source,
            "created_at": created_at,
            "updated_at": updated_at,
            "card_lines": lines.len(),
            "total_cards": total,
            "main_count": main
        }));
    }
    Ok(json!({"object": "decks", "total": decks.len(), "decks": decks}))
}

fn add_deck_card(
    conn: &Connection,
    deck_id: i64,
    name: &str,
    set_code: Option<&str>,
    collector: Option<&str>,
    qty: i64,
    board: &str,
    foil: bool,
    etched: bool,
    condition: &str,
) -> Result<DeckLine> {
    if !deck_exists(conn, deck_id)? {
        bail!("not_found: deck {deck_id} not found");
    }
    if qty <= 0 {
        bail!("bad_request: qty must be positive");
    }
    if name.trim().is_empty() {
        bail!("bad_request: card name is required");
    }
    let cards = load_cards(conn)?;
    let card = resolve_card(&cards, name, set_code, collector)
        .ok_or_else(|| anyhow!("bad_query: unknown_card `{}` is not in the catalogue", name.trim()))?;
    let board = normalize_board(board).map_err(|e| anyhow!("bad_request: {e}"))?;
    let condition = normalize_condition(condition).map_err(|e| anyhow!("bad_request: {e}"))?;
    conn.execute(
        "INSERT INTO deck_cards(deck_id,name,set_code,collector_number,qty,board,foil,etched,condition)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
         ON CONFLICT(deck_id,name,board,foil,etched,condition) DO UPDATE SET
           qty = qty + excluded.qty,
           set_code = excluded.set_code,
           collector_number = excluded.collector_number",
        params![
            deck_id,
            card.name,
            card.set_code,
            card.collector_number,
            qty,
            board,
            foil as i64,
            etched as i64,
            condition
        ],
    )?;
    conn.execute("UPDATE decks SET updated_at = datetime('now') WHERE id = ?1", [deck_id])?;
    Ok(DeckLine {
        name: card.name.clone(),
        set_code: card.set_code.clone(),
        collector_number: card.collector_number.clone(),
        qty,
        board,
        foil,
        etched,
        condition,
    })
}

fn remove_deck_card(conn: &Connection, deck_id: i64, name: &str, board: &str) -> Result<i64> {
    if !deck_exists(conn, deck_id)? {
        bail!("not_found: deck {deck_id} not found");
    }
    let board = normalize_board(board).map_err(|e| anyhow!("bad_request: {e}"))?;
    let n = conn.execute(
        "DELETE FROM deck_cards WHERE deck_id = ?1 AND lower(name) = lower(?2) AND board = ?3",
        params![deck_id, name.trim(), board],
    )?;
    if n == 0 {
        bail!("not_found: card `{name}` not in deck {deck_id} board {board}");
    }
    conn.execute("UPDATE decks SET updated_at = datetime('now') WHERE id = ?1", [deck_id])?;
    Ok(n as i64)
}

fn import_deck_text(
    conn: &Connection,
    data_dir: &Path,
    raw: &str,
    name: &str,
    format_hint: &str,
    mode: &str,
    deck_format: &str,
    commander: Option<&str>,
    source: &str,
) -> Result<Value> {
    if name.trim().is_empty() {
        bail!("bad_request: deck name is required");
    }
    let hint = format_hint.trim().to_ascii_lowercase();
    let detected = if hint.is_empty() || hint == "auto" {
        detect_deck_format(raw).to_string()
    } else {
        hint.clone()
    };
    let parsed = parse_deck_text(raw, &detected).map_err(|e| anyhow!("bad_query: {e}"))?;
    let cards = load_cards(conn)?;
    let mut resolved_lines = Vec::new();
    for line in &parsed {
        let card = resolve_card(&cards, &line.name, Some(&line.set_code), Some(&line.collector_number))
            .ok_or_else(|| anyhow!("bad_query: unknown_card `{}` is not in the catalogue", line.name))?;
        let board = normalize_board(&line.board).map_err(|e| anyhow!("bad_query: {e}"))?;
        let condition = normalize_condition(&line.condition).map_err(|e| anyhow!("bad_query: {e}"))?;
        resolved_lines.push(DeckLine {
            name: card.name.clone(),
            set_code: card.set_code.clone(),
            collector_number: card.collector_number.clone(),
            qty: line.qty,
            board,
            foil: line.foil,
            etched: line.etched,
            condition,
        });
    }
    let deck_id = create_deck(conn, name, mode, deck_format, commander, source)?;
    let tx = conn.unchecked_transaction()?;
    for l in &resolved_lines {
        tx.execute(
            "INSERT INTO deck_cards(deck_id,name,set_code,collector_number,qty,board,foil,etched,condition)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
             ON CONFLICT(deck_id,name,board,foil,etched,condition) DO UPDATE SET qty = qty + excluded.qty",
            params![deck_id, l.name, l.set_code, l.collector_number, l.qty, l.board, l.foil as i64, l.etched as i64, l.condition],
        )?;
    }
    tx.commit()?;
    let sha = sha256_hex(raw.as_bytes());
    record_provenance(data_dir, source, &sha, raw.len())?;
    let total: i64 = resolved_lines.iter().map(|l| l.qty).sum();
    Ok(json!({
        "object": "deck_import",
        "deck_id": deck_id,
        "name": name,
        "mode": mode.trim().to_ascii_lowercase(),
        "format": deck_format,
        "detected_format": detected,
        "card_lines": resolved_lines.len(),
        "total_cards": total,
        "sha256": sha,
        "source": source
    }))
}

fn deck_export_content(conn: &Connection, id: i64, format: &str) -> Result<String> {
    if !deck_exists(conn, id)? {
        bail!("not_found: deck {id} not found");
    }
    let lines = load_deck_lines(conn, id)?;
    render_deck(format, &lines).map_err(|e| anyhow!("bad_request: {e}"))
}

fn deck_stats_value(conn: &Connection, id: i64) -> Result<Value> {
    let row: Option<(String, String)> = conn
        .query_row("SELECT name,mode FROM decks WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((name, mode)) = row else {
        bail!("not_found: deck {id} not found");
    };
    let lines = load_deck_lines(conn, id)?;
    let cards = load_cards(conn)?;
    let stats: DeckStats = compute_deck_stats(&lines, &cards).map_err(|e| anyhow!("bad_request: {e}"))?;
    Ok(json!({
        "object": "deck_stats",
        "deck_id": id,
        "deck_name": name,
        "mode": mode,
        "stats": stats
    }))
}

fn print_deck_stats_text(stats: &Value) {
    let s = stats.get("stats").cloned().unwrap_or(Value::Null);
    let get_i = |k: &str| s.get(k).and_then(Value::as_i64).unwrap_or(0);
    println!("Deck #{} — {}", stats.get("deck_id").and_then(Value::as_i64).unwrap_or(0), stats.get("deck_name").and_then(Value::as_str).unwrap_or(""));
    println!(
        "cards: total {} | main {} | sideboard {} | commander {} | unique {}",
        get_i("total_cards"),
        get_i("main_count"),
        get_i("sideboard_count"),
        get_i("commander_count"),
        get_i("unique_cards")
    );
    println!(
        "board: lands {} | nonlands {} | creatures {} | spells {} | avg cmc {:.2}",
        get_i("lands"),
        get_i("nonlands"),
        get_i("creatures"),
        get_i("spells"),
        s.get("average_cmc").and_then(Value::as_f64).unwrap_or(0.0)
    );
    if let Some(curve) = s.get("curve").and_then(Value::as_array) {
        let vals: Vec<String> = curve.iter().map(|v| v.as_i64().unwrap_or(0).to_string()).collect();
        println!("curve: {}", vals.join(","));
    }
}

fn find_format(conn: &Connection, name: &str) -> Result<FormatDef> {
    let formats = load_formats(conn)?;
    let found = formats
        .into_iter()
        .find(|f| f.name.eq_ignore_ascii_case(name.trim()))
        .ok_or_else(|| anyhow!("bad_request: unknown format `{name}`"))?;
    Ok(found)
}

fn deck_legality_value(conn: &Connection, id: i64, format_name: &str) -> Result<Value> {
    let row: Option<(String, Option<String>)> = conn
        .query_row("SELECT name,commander FROM decks WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((name, commander)) = row else {
        bail!("not_found: deck {id} not found");
    };
    let format = find_format(conn, format_name)?;
    let lines = load_deck_lines(conn, id)?;
    let cards = load_cards(conn)?;
    let report: LegalityReport = check_legality(&format, commander.as_deref(), &lines, &cards);
    Ok(json!({"object": "deck_legality", "deck_id": id, "deck_name": name, "report": report}))
}

fn sealed_pool_value(pool: &SealedPool) -> Value {
    json!({
        "object": "sealed_pool",
        "set_code": pool.set_code,
        "seed": pool.seed,
        "seed_input": pool.seed_input,
        "boosters": pool.boosters,
        "cards": pool.cards,
        "total_cards": pool.total_cards
    })
}

fn sealed_plan_summary(plan: &SealedDeckPlan) -> Value {
    json!({
        "pool": {
            "set_code": plan.pool.set_code,
            "seed": plan.pool.seed,
            "seed_input": plan.pool.seed_input,
            "cards": plan.pool.cards,
            "total_cards": plan.pool.total_cards
        },
        "main": plan.main,
        "total_cards": plan.total_cards
    })
}

fn create_sealed_deck(
    conn: &Connection,
    plan: &SealedDeckPlan,
    name: &str,
    deck_format: &str,
    seed: &str,
    set_code: &str,
    boosters: u32,
) -> Result<Value> {
    let source = format!("sealed:{}:{}:{}", set_code.trim().to_ascii_uppercase(), seed, boosters);
    let deck_id = create_deck(conn, name, "sealed", deck_format, None, &source)?;
    let tx = conn.unchecked_transaction()?;
    for c in &plan.main {
        tx.execute(
            "INSERT INTO deck_cards(deck_id,name,set_code,collector_number,qty,board,foil,etched,condition)
             VALUES (?1,?2,?3,?4,?5,'main',0,0,'NM')
             ON CONFLICT(deck_id,name,board,foil,etched,condition) DO UPDATE SET qty = qty + excluded.qty",
            params![deck_id, c.name, c.set_code, c.collector_number, c.qty],
        )?;
    }
    tx.commit()?;
    Ok(json!({
        "object": "sealed_deck",
        "deck_id": deck_id,
        "name": name,
        "deck_format": deck_format,
        "plan": sealed_plan_summary(plan)
    }))
}

fn print_sealed_text(pool: &SealedPool) {
    println!("Sealed pool {} seed {} ({} cards)", pool.set_code, pool.seed_input, pool.total_cards);
    for c in &pool.cards {
        println!("{} x {} ({}) [{}]", c.qty, c.name, c.set_code, c.rarity);
    }
}

// ---------------------------------------------------------------------------
// Prices / dashboard / alerts
// ---------------------------------------------------------------------------

fn import_prices_text(conn: &Connection, data_dir: &Path, raw: &str, source: &str) -> Result<Value> {
    let entries = parse_price_csv(raw).map_err(|e| anyhow!("bad_query: {e}"))?;
    let tx = conn.unchecked_transaction()?;
    for p in &entries {
        tx.execute(
            "INSERT OR REPLACE INTO prices(card_name,set_code,vendor,finish,price_cents,currency) VALUES (?1,?2,?3,?4,?5,?6)",
            params![p.card_name, p.set_code, p.vendor, p.finish, p.price_cents as i64, p.currency],
        )?;
    }
    tx.commit()?;
    let sha = sha256_hex(raw.as_bytes());
    record_provenance(data_dir, source, &sha, raw.len())?;
    let vendors: BTreeSet<String> = entries.iter().map(|e| e.vendor.clone()).collect();
    let cards: BTreeSet<String> = entries.iter().map(|e| e.card_name.to_ascii_lowercase()).collect();
    Ok(json!({
        "object": "price_import",
        "rows": entries.len(),
        "vendors": vendors,
        "cards": cards.len(),
        "sha256": sha,
        "source": source
    }))
}

fn set_price(
    conn: &Connection,
    card_name: &str,
    set_code: &str,
    vendor: &str,
    price_cents: i64,
    currency: Option<&str>,
    finish: &str,
) -> Result<Value> {
    if card_name.trim().is_empty() {
        bail!("bad_request: card_name is required");
    }
    if vendor.trim().is_empty() {
        bail!("bad_request: vendor is required");
    }
    if price_cents < 0 {
        bail!("bad_request: price_cents must be non-negative");
    }
    let vendor_l = vendor.trim().to_ascii_lowercase();
    let finish_l = finish.trim().to_ascii_lowercase();
    if !["normal", "foil", "etched"].contains(&finish_l.as_str()) {
        bail!("bad_request: finish must be normal|foil|etched");
    }
    let currency = currency
        .map(|c| c.trim().to_ascii_uppercase())
        .filter(|c| !c.is_empty())
        .unwrap_or_else(|| core::default_currency(&vendor_l).to_string());
    let entry = PriceEntry {
        card_name: card_name.trim().to_string(),
        set_code: set_code.trim().to_ascii_uppercase(),
        vendor: vendor_l,
        price_cents: price_cents as u64,
        currency,
        finish: finish_l,
    };
    conn.execute(
        "INSERT OR REPLACE INTO prices(card_name,set_code,vendor,finish,price_cents,currency) VALUES (?1,?2,?3,?4,?5,?6)",
        params![entry.card_name, entry.set_code, entry.vendor, entry.finish, entry.price_cents as i64, entry.currency],
    )?;
    Ok(json!({"object": "price_entry", "entry": entry}))
}

fn prices_value(conn: &Connection) -> Result<Value> {
    let entries = load_prices(conn)?;
    Ok(json!({"object": "prices", "total": entries.len(), "entries": entries}))
}

fn price_lines_from_collection(conn: &Connection) -> Result<Vec<PriceLine>> {
    Ok(collection_lines(conn)?
        .into_iter()
        .map(|l| PriceLine {
            name: l.name,
            set_code: l.set_code,
            quantity: l.quantity,
            finish: line_finish(l.foil, l.etched),
        })
        .collect())
}

fn price_lines_from_stock(conn: &Connection) -> Result<Vec<PriceLine>> {
    let rows = stock_rows_value(conn)?;
    Ok(rows
        .into_iter()
        .map(|v| PriceLine {
            name: v.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
            set_code: v.get("set_code").and_then(Value::as_str).unwrap_or("").to_string(),
            quantity: v.get("quantity").and_then(Value::as_i64).unwrap_or(0),
            finish: line_finish(
                v.get("foil").and_then(Value::as_bool).unwrap_or(false),
                v.get("etched").and_then(Value::as_bool).unwrap_or(false),
            ),
        })
        .collect())
}

fn price_lines_from_wishlist(conn: &Connection) -> Result<Vec<PriceLine>> {
    let rows = wishlist_rows_value(conn)?;
    Ok(rows
        .into_iter()
        .map(|v| PriceLine {
            name: v.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
            set_code: v.get("set_code").and_then(Value::as_str).unwrap_or("").to_string(),
            quantity: v.get("quantity").and_then(Value::as_i64).unwrap_or(0),
            finish: line_finish(
                v.get("foil").and_then(Value::as_bool).unwrap_or(false),
                v.get("etched").and_then(Value::as_bool).unwrap_or(false),
            ),
        })
        .collect())
}

fn dashboard_value(conn: &Connection) -> Result<Value> {
    let prices = load_prices(conn)?;
    let mut vendors: Vec<Value> = Vec::new();
    let mut seen: BTreeMap<String, String> = BTreeMap::new();
    for p in &prices {
        seen.entry(p.vendor.clone()).or_insert_with(|| p.currency.clone());
    }
    for (vendor, currency) in &seen {
        vendors.push(json!({"vendor": vendor, "currency": currency}));
    }
    let collection_lines = price_lines_from_collection(conn)?;
    let stock_lines = price_lines_from_stock(conn)?;
    let wishlist_lines = price_lines_from_wishlist(conn)?;
    let collection: PriceValuation = price_valuation(&collection_lines, &prices).map_err(|e| anyhow!("bad_request: {e}"))?;
    let stock: PriceValuation = price_valuation(&stock_lines, &prices).map_err(|e| anyhow!("bad_request: {e}"))?;
    let wishlist: PriceValuation = price_valuation(&wishlist_lines, &prices).map_err(|e| anyhow!("bad_request: {e}"))?;
    let mut decks = Vec::new();
    let mut stmt = conn.prepare("SELECT id,name FROM decks ORDER BY id")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
    for row in rows {
        let (id, name) = row?;
        let lines = load_deck_lines(conn, id)?;
        let deck_lines: Vec<PriceLine> = lines
            .iter()
            .filter(|l| l.board == "main" || l.board == "commander")
            .map(|l| PriceLine {
                name: l.name.clone(),
                set_code: l.set_code.clone(),
                quantity: l.qty,
                finish: line_finish(l.foil, l.etched),
            })
            .collect();
        let valuation: PriceValuation = price_valuation(&deck_lines, &prices).map_err(|e| anyhow!("bad_request: {e}"))?;
        decks.push(json!({"deck_id": id, "name": name, "valuation": valuation}));
    }
    Ok(json!({
        "object": "price_analysis",
        "vendors": vendors,
        "collection": collection,
        "stock": stock,
        "wishlist": wishlist,
        "decks": decks
    }))
}

fn fmt_money(cents: i64) -> String {
    format!("{}.{:02}", cents / 100, (cents % 100).abs())
}

fn print_dashboard_text(dash: &Value) {
    println!("Price dashboard");
    for section in ["collection", "stock", "wishlist"] {
        let val = dash.get(section).cloned().unwrap_or(Value::Null);
        let lines_total: i64 = val
            .get("by_vendor")
            .and_then(Value::as_array)
            .map(|a| a.len() as i64)
            .unwrap_or(0);
        println!("[{}] vendors {}", section, lines_total);
        if let Some(arr) = val.get("by_vendor").and_then(Value::as_array) {
            for v in arr {
                let vendor = v.get("vendor").and_then(Value::as_str).unwrap_or("");
                let currency = v.get("currency").and_then(Value::as_str).unwrap_or("");
                let total = match v.get("total_cents").and_then(Value::as_u64) {
                    Some(c) => fmt_money(c as i64),
                    None => format!(
                        "n/a (missing {})",
                        v.get("missing").and_then(Value::as_array).map(|m| m.len()).unwrap_or(0)
                    ),
                };
                println!("  {} {} {}", vendor, currency, total);
            }
        }
        if let Some(arr) = val.get("cheapest_mix").and_then(Value::as_array) {
            for m in arr {
                let currency = m.get("currency").and_then(Value::as_str).unwrap_or("");
                let total = match m.get("total_cents").and_then(Value::as_u64) {
                    Some(c) => fmt_money(c as i64),
                    None => "n/a".to_string(),
                };
                println!("  mix {} {}", currency, total);
            }
        }
    }
}

fn alert_rows(conn: &Connection) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare(
        "SELECT id,card_name,set_code,vendor,direction,threshold_cents,last_price_cents,triggered,triggered_at,created_at
         FROM alerts ORDER BY id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(json!({
            "id": r.get::<_, i64>(0)?,
            "card_name": r.get::<_, String>(1)?,
            "set_code": r.get::<_, String>(2)?,
            "vendor": r.get::<_, String>(3)?,
            "direction": r.get::<_, String>(4)?,
            "threshold_cents": r.get::<_, i64>(5)?,
            "last_price_cents": r.get::<_, Option<i64>>(6)?,
            "triggered": r.get::<_, i64>(7)? != 0,
            "triggered_at": r.get::<_, Option<String>>(8)?,
            "created_at": r.get::<_, String>(9)?,
        }))
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

fn alerts_value(conn: &Connection) -> Result<Value> {
    let items = alert_rows(conn)?;
    Ok(json!({"object": "alerts", "total": items.len(), "alerts": items}))
}

fn create_alert(conn: &Connection, card_name: &str, set_code: &str, vendor: &str, direction: &str, threshold_cents: i64) -> Result<Value> {
    if card_name.trim().is_empty() {
        bail!("bad_request: card_name is required");
    }
    if vendor.trim().is_empty() {
        bail!("bad_request: vendor is required");
    }
    let dir = direction.trim().to_ascii_lowercase();
    if !matches!(dir.as_str(), "above" | "below") {
        bail!("bad_request: direction must be above or below");
    }
    if threshold_cents < 0 {
        bail!("bad_request: threshold_cents must be non-negative");
    }
    conn.execute(
        "INSERT INTO alerts(card_name,set_code,vendor,direction,threshold_cents) VALUES (?1,?2,?3,?4,?5)",
        params![card_name.trim(), set_code.trim().to_ascii_uppercase(), vendor.trim().to_ascii_lowercase(), dir, threshold_cents],
    )?;
    let id = conn.last_insert_rowid();
    let mut rows = alert_rows(conn)?;
    let pos = rows.iter().position(|v| v.get("id").and_then(Value::as_i64) == Some(id));
    Ok(json!({"object": "alert", "alert": pos.map(|i| rows.remove(i)).unwrap_or(Value::Null)}))
}

fn evaluate_alerts(conn: &Connection) -> Result<Value> {
    let alerts = alert_rows(conn)?;
    let prices = load_prices(conn)?;
    let mut evaluated = 0usize;
    let mut fired = Vec::new();
    let mut missing = Vec::new();
    for a in &alerts {
        let id = a.get("id").and_then(Value::as_i64).unwrap_or(0);
        let card_name = a.get("card_name").and_then(Value::as_str).unwrap_or("").to_string();
        let set_code = a.get("set_code").and_then(Value::as_str).unwrap_or("").to_string();
        let vendor = a.get("vendor").and_then(Value::as_str).unwrap_or("").to_string();
        let direction = a.get("direction").and_then(Value::as_str).unwrap_or("above").to_string();
        let threshold = a.get("threshold_cents").and_then(Value::as_i64).unwrap_or(0);
        let last = a.get("last_price_cents").and_then(Value::as_i64);
        let triggered = a.get("triggered").and_then(Value::as_bool).unwrap_or(false);
        let line = PriceLine {
            name: card_name.clone(),
            set_code: set_code.clone(),
            quantity: 1,
            finish: "normal".into(),
        };
        match lookup_price(&prices, &line, &vendor, None) {
            Some(price) => {
                let current = price as i64;
                let (did_fire, new_triggered) = evaluate_alert_state(&direction, threshold, last, triggered, current)
                    .map_err(|e| anyhow!("bad_request: {e}"))?;
                conn.execute(
                    "UPDATE alerts SET last_price_cents = ?1, triggered = ?2,
                       triggered_at = CASE WHEN ?3 THEN datetime('now') ELSE triggered_at END
                     WHERE id = ?4",
                    params![current, new_triggered as i64, did_fire as i64, id],
                )?;
                evaluated += 1;
                if did_fire {
                    fired.push(json!({
                        "id": id,
                        "card_name": card_name,
                        "set_code": set_code,
                        "vendor": vendor,
                        "direction": direction,
                        "threshold_cents": threshold,
                        "current_price_cents": current
                    }));
                }
            }
            None => missing.push(json!({
                "id": id,
                "card_name": card_name,
                "set_code": set_code,
                "vendor": vendor,
                "finish": "normal"
            })),
        }
    }
    Ok(json!({
        "object": "alert_evaluation",
        "evaluated": evaluated,
        "fired": fired,
        "missing": missing
    }))
}

// ---------------------------------------------------------------------------
// Providers / accounts / store / trades
// ---------------------------------------------------------------------------

fn provider_value(p: &ProviderDef) -> Value {
    json!({
        "id": p.id,
        "kind": p.kind,
        "name": p.name,
        "enabled": p.enabled,
        "permission_mode": p.permission_mode,
        "config": p.config
    })
}

fn providers_value(conn: &Connection) -> Result<Value> {
    let providers = load_providers(conn)?;
    let values: Vec<Value> = providers.iter().map(provider_value).collect();
    let kinds: Vec<&str> = core::PROVIDER_KINDS.to_vec();
    Ok(json!({
        "object": "providers",
        "total": values.len(),
        "kinds": kinds,
        "providers": values,
        "network": "disabled"
    }))
}

fn load_provider(conn: &Connection, id: &str) -> Result<ProviderDef> {
    load_providers(conn)?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| anyhow!("not_found: provider `{id}` not found"))
}

fn set_provider_enabled(conn: &Connection, id: &str, enabled: bool) -> Result<Value> {
    let provider = load_provider(conn, id)?;
    if enabled && provider.permission_mode == "disabled" {
        bail!("source_refused: provider `{id}` is disabled by policy and has no permission fixture");
    }
    conn.execute("UPDATE providers SET enabled = ?1 WHERE id = ?2", params![enabled as i64, id])?;
    let updated = load_provider(conn, id)?;
    Ok(json!({"object": "provider", "provider": provider_value(&updated)}))
}

fn run_provider(conn: &Connection, data_dir: &Path, id: &str, message: Option<&str>) -> Result<Value> {
    let provider = load_provider(conn, id)?;
    if !provider.enabled {
        bail!("provider_disabled: provider `{id}` is disabled");
    }
    match provider.kind.as_str() {
        "cards" => {
            let cards = load_cards(conn)?;
            Ok(json!({
                "object": "provider_run",
                "provider": id,
                "kind": "cards",
                "action": "cards",
                "cards": cards.len(),
                "source": "fixtures/cards.json"
            }))
        }
        "cache" => {
            let dir = data_dir.join("cache");
            fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
            let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
            let path = dir.join("catalogue.json");
            fs::write(&path, FIXTURE_CARDS.as_bytes()).with_context(|| format!("write {}", path.display()))?;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
            let sha = sha256_hex(FIXTURE_CARDS.as_bytes());
            let bytes = FIXTURE_CARDS.len();
            conn.execute(
                "INSERT OR REPLACE INTO cache_entries(source,sha256,bytes,path,cached_at) VALUES (?1,?2,?3,?4,datetime('now'))",
                params![id, sha, bytes as i64, path.display().to_string()],
            )?;
            record_provenance(data_dir, &format!("cache:{id}"), &sha, bytes)?;
            Ok(json!({
                "object": "provider_run",
                "provider": id,
                "kind": "cache",
                "action": "cache_refresh",
                "sha256": sha,
                "bytes": bytes,
                "path": path.display().to_string()
            }))
        }
        "notifications" => {
            let msg = message
                .map(str::trim)
                .filter(|m| !m.is_empty())
                .ok_or_else(|| anyhow!("bad_request: `message` is required for notification providers"))?;
            conn.execute(
                "INSERT INTO notifications(provider_id,message) VALUES (?1,?2)",
                params![id, msg],
            )?;
            let nid = conn.last_insert_rowid();
            let path = data_dir.join("notifications.jsonl");
            let mut file = fs::OpenOptions::new().create(true).append(true).open(&path)?;
            use std::io::Write;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
            writeln!(file, "{}", json!({"provider": id, "message": msg, "recorded_id": nid}))?;
            Ok(json!({
                "object": "provider_run",
                "provider": id,
                "kind": "notifications",
                "action": "notify",
                "recorded_id": nid,
                "message": msg,
                "file": path.display().to_string()
            }))
        }
        "shops" => Ok(json!({
            "object": "provider_run",
            "provider": id,
            "kind": "shops",
            "action": "shop_listings",
            "listings": store_listings(conn)?
        })),
        "dashboards" => Ok(json!({
            "object": "provider_run",
            "provider": id,
            "kind": "dashboards",
            "action": "dashboard",
            "dashboard": dashboard_value(conn)?
        })),
        other => bail!("bad_request: unsupported provider kind `{other}`"),
    }
}

fn account_value_from_row(r: &rusqlite::Row) -> rusqlite::Result<Value> {
    Ok(json!({
        "id": r.get::<_, i64>(0)?,
        "username": r.get::<_, String>(1)?,
        "display_name": r.get::<_, String>(2)?,
        "token": r.get::<_, String>(3)?,
        "created_at": r.get::<_, String>(4)?,
    }))
}

fn accounts_rows(conn: &Connection) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare("SELECT id,username,display_name,token,created_at FROM accounts ORDER BY id")?;
    let rows = stmt.query_map([], |r| account_value_from_row(r))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

fn accounts_value(conn: &Connection) -> Result<Value> {
    let accounts = accounts_rows(conn)?;
    Ok(json!({"object": "accounts", "total": accounts.len(), "accounts": accounts}))
}

fn create_account(conn: &Connection, username: &str, display_name: Option<&str>) -> Result<Value> {
    let user = username.trim().to_ascii_lowercase();
    if user.len() < 2 || user.len() > 32 || !user.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        bail!("bad_request: username must be 2-32 chars of [a-z0-9_-]");
    }
    let exists: Option<i64> = conn.query_row("SELECT id FROM accounts WHERE username = ?1", [&user], |r| r.get(0)).optional()?;
    if exists.is_some() {
        bail!("bad_request: account `{user}` already exists");
    }
    let display = display_name.map(str::trim).filter(|d| !d.is_empty()).unwrap_or(&user).to_string();
    let token = sha256_hex(format!("port-p19:{user}").as_bytes());
    conn.execute(
        "INSERT INTO accounts(username,display_name,token) VALUES (?1,?2,?3)",
        params![user, display, token],
    )?;
    let id = conn.last_insert_rowid();
    let v: Value = conn.query_row("SELECT id,username,display_name,token,created_at FROM accounts WHERE id = ?1", [id], |r| account_value_from_row(r))?;
    Ok(json!({"object": "account", "account": v}))
}

fn account_exists(conn: &Connection, id: i64) -> Result<bool> {
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM accounts WHERE id = ?1", [id], |r| r.get(0))?;
    Ok(n > 0)
}

fn store_listings(conn: &Connection) -> Result<Value> {
    let prices = load_prices(conn)?;
    let rows = stock_rows_value(conn)?;
    let mut listings = Vec::new();
    for v in rows {
        let qty = v.get("quantity").and_then(Value::as_i64).unwrap_or(0);
        if qty <= 0 {
            continue;
        }
        let name = v.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        let set_code = v.get("set_code").and_then(Value::as_str).unwrap_or("").to_string();
        let finish = line_finish(
            v.get("foil").and_then(Value::as_bool).unwrap_or(false),
            v.get("etched").and_then(Value::as_bool).unwrap_or(false),
        );
        let ask = v.get("ask_cents").and_then(Value::as_i64);
        let (price_cents, currency, source) = if let Some(a) = ask {
            (Some(a as u64), "USD".to_string(), "ask")
        } else {
            let line = PriceLine { name: name.clone(), set_code: set_code.clone(), quantity: 1, finish: finish.clone() };
            match lookup_price(&prices, &line, "tcgplayer", Some("USD")) {
                Some(p) => (Some(p), "USD".to_string(), "price_book"),
                None => (None, "USD".to_string(), "unpriced"),
            }
        };
        listings.push(json!({
            "stock_id": v.get("id").cloned().unwrap_or(Value::Null),
            "name": name,
            "set_code": set_code,
            "collector_number": v.get("collector_number").cloned().unwrap_or(Value::Null),
            "foil": v.get("foil").cloned().unwrap_or(Value::Null),
            "etched": v.get("etched").cloned().unwrap_or(Value::Null),
            "condition": v.get("condition").cloned().unwrap_or(Value::Null),
            "quantity": qty,
            "ask_cents": ask,
            "price_cents": price_cents,
            "currency": currency,
            "price_source": source
        }));
    }
    Ok(json!({"object": "store_listings", "total": listings.len(), "listings": listings}))
}

fn order_value(conn: &Connection, id: i64) -> Result<Value> {
    let row: Option<(i64, String, i64, i64, String)> = conn
        .query_row(
            "SELECT account_id,items_json,total_cents,id,created_at FROM store_orders WHERE id = ?1",
            [id],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?, r.get::<_, String>(4)?)),
        )
        .optional()?;
    let Some((account_id, items_json, total_cents, id, created_at)) = row else {
        bail!("not_found: order {id} not found");
    };
    let items: Value = serde_json::from_str(&items_json).unwrap_or(Value::Null);
    Ok(json!({
        "object": "store_order",
        "id": id,
        "account_id": account_id,
        "items": items,
        "total_cents": total_cents,
        "currency": "USD",
        "created_at": created_at
    }))
}

fn orders_value(conn: &Connection, account_filter: Option<i64>) -> Result<Value> {
    let ids: Vec<i64> = match account_filter {
        Some(a) => {
            let mut stmt = conn.prepare("SELECT id FROM store_orders WHERE account_id = ?1 ORDER BY id")?;
            let rows = stmt.query_map([a], |r| r.get::<_, i64>(0))?;
            rows.collect::<std::result::Result<Vec<_>, _>>()?
        }
        None => {
            let mut stmt = conn.prepare("SELECT id FROM store_orders ORDER BY id")?;
            let rows = stmt.query_map([], |r| r.get::<_, i64>(0))?;
            rows.collect::<std::result::Result<Vec<_>, _>>()?
        }
    };
    let mut orders = Vec::new();
    for id in ids {
        orders.push(order_value(conn, id)?);
    }
    Ok(json!({"object": "store_orders", "total": orders.len(), "orders": orders}))
}

fn create_store_order(conn: &Connection, account_id: i64, items: &[(i64, i64)]) -> Result<Value> {
    if !account_exists(conn, account_id)? {
        bail!("not_found: account {account_id} not found");
    }
    if items.is_empty() {
        bail!("bad_request: at least one order item is required");
    }
    let prices = load_prices(conn)?;
    let tx = conn.unchecked_transaction()?;
    let mut order_items = Vec::new();
    let mut total = 0u64;
    for (stock_id, quantity) in items {
        if *quantity <= 0 {
            bail!("bad_request: quantity must be positive");
        }
        let row: Option<(String, String, String, i64, i64, String, i64, Option<i64>)> = tx
            .query_row(
                "SELECT name,set_code,collector_number,foil,etched,condition,quantity,ask_cents FROM stock_items WHERE id = ?1",
                [*stock_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?)),
            )
            .optional()?;
        let Some((name, set_code, _collector, foil, etched, _condition, available, ask)) = row else {
            bail!("not_found: stock item {stock_id} not found");
        };
        if available < *quantity {
            bail!("bad_request: insufficient stock for item {stock_id} (have {available}, want {quantity})");
        }
        let finish = line_finish(foil != 0, etched != 0);
        let unit = if let Some(a) = ask {
            a.max(0) as u64
        } else {
            let line = PriceLine { name: name.clone(), set_code: set_code.clone(), quantity: 1, finish };
            lookup_price(&prices, &line, "tcgplayer", Some("USD"))
                .ok_or_else(|| anyhow!("no_price: stock item {stock_id} has no asking price"))?
        };
        let line_total = unit * (*quantity as u64);
        total += line_total;
        if available == *quantity {
            tx.execute("DELETE FROM stock_items WHERE id = ?1", [*stock_id])?;
        } else {
            tx.execute(
                "UPDATE stock_items SET quantity = quantity - ?1, updated_at = datetime('now') WHERE id = ?2",
                params![*quantity, *stock_id],
            )?;
        }
        order_items.push(json!({
            "stock_id": stock_id,
            "name": name,
            "set_code": set_code,
            "quantity": quantity,
            "unit_cents": unit,
            "line_cents": line_total
        }));
    }
    tx.execute(
        "INSERT INTO store_orders(account_id,items_json,total_cents) VALUES (?1,?2,?3)",
        params![account_id, serde_json::to_string(&order_items)?, total as i64],
    )?;
    let order_id = tx.last_insert_rowid();
    tx.commit()?;
    order_value(conn, order_id)
}

fn validate_trade_lines(conn: &Connection, lines: &[TradeLine]) -> Result<Vec<TradeLine>> {
    if lines.is_empty() {
        bail!("bad_request: trade side has no cards");
    }
    let cards = load_cards(conn)?;
    let mut out = Vec::new();
    for l in lines {
        if l.quantity <= 0 {
            bail!("bad_request: trade quantity must be positive");
        }
        let card = resolve_card(&cards, &l.name, None, None)
            .ok_or_else(|| anyhow!("bad_query: unknown_card `{}` is not in the catalogue", l.name))?;
        out.push(TradeLine {
            name: card.name.clone(),
            quantity: l.quantity,
        });
    }
    Ok(out)
}

fn trade_value(conn: &Connection, id: i64) -> Result<Value> {
    let row: Option<(i64, i64, String, String, String, String, String)> = conn
        .query_row(
            "SELECT from_account_id,to_account_id,offer_json,request_json,status,created_at,updated_at FROM trades WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
        )
        .optional()?;
    let Some((from, to, offer_json, request_json, status, created_at, updated_at)) = row else {
        bail!("not_found: trade {id} not found");
    };
    let offer: Value = serde_json::from_str(&offer_json).unwrap_or(Value::Null);
    let request: Value = serde_json::from_str(&request_json).unwrap_or(Value::Null);
    Ok(json!({
        "object": "trade",
        "id": id,
        "from_account_id": from,
        "to_account_id": to,
        "offer": offer,
        "request": request,
        "status": status,
        "created_at": created_at,
        "updated_at": updated_at
    }))
}

fn trades_value(conn: &Connection) -> Result<Value> {
    let mut stmt = conn.prepare("SELECT id FROM trades ORDER BY id")?;
    let rows = stmt.query_map([], |r| r.get::<_, i64>(0))?;
    let mut ids = Vec::new();
    for row in rows {
        ids.push(row?);
    }
    let mut trades = Vec::new();
    for id in ids {
        trades.push(trade_value(conn, id)?);
    }
    Ok(json!({"object": "trades", "total": trades.len(), "trades": trades}))
}

fn create_trade(conn: &Connection, from: i64, to: i64, offer: &[TradeLine], request: &[TradeLine]) -> Result<Value> {
    if from == to {
        bail!("bad_request: from and to accounts must differ");
    }
    if !account_exists(conn, from)? {
        bail!("not_found: account {from} not found");
    }
    if !account_exists(conn, to)? {
        bail!("not_found: account {to} not found");
    }
    let offer = validate_trade_lines(conn, offer)?;
    let request = validate_trade_lines(conn, request)?;
    conn.execute(
        "INSERT INTO trades(from_account_id,to_account_id,offer_json,request_json) VALUES (?1,?2,?3,?4)",
        params![from, to, serde_json::to_string(&offer)?, serde_json::to_string(&request)?],
    )?;
    trade_value(conn, conn.last_insert_rowid())
}

fn set_trade_status(conn: &Connection, id: i64, status: &str) -> Result<Value> {
    let current: Option<String> = conn.query_row("SELECT status FROM trades WHERE id = ?1", [id], |r| r.get(0)).optional()?;
    let Some(current) = current else {
        bail!("not_found: trade {id} not found");
    };
    if current != "open" {
        bail!("bad_request: trade {id} is already {current}");
    }
    conn.execute("UPDATE trades SET status = ?1, updated_at = datetime('now') WHERE id = ?2", params![status, id])?;
    trade_value(conn, id)
}

// ---------------------------------------------------------------------------
// Stats / provenance / snapshot / card helpers
// ---------------------------------------------------------------------------

fn card_value(conn: &Connection, name: &str, set: Option<&str>) -> Result<Value> {
    let cards = load_cards(conn)?;
    let card = resolve_card(&cards, name, set, None)
        .ok_or_else(|| anyhow!("not_found: card `{name}` not found"))?;
    let prices: Vec<PriceEntry> = load_prices(conn)?
        .into_iter()
        .filter(|p| p.card_name.eq_ignore_ascii_case(&card.name) && p.set_code.eq_ignore_ascii_case(&card.set_code))
        .collect();
    Ok(json!({"object": "card", "card": card, "prices": prices}))
}

fn sets_value(conn: &Connection) -> Result<Value> {
    let cards = load_cards(conn)?;
    let mut map: BTreeMap<String, (usize, BTreeMap<String, usize>)> = BTreeMap::new();
    for c in &cards {
        let entry = map.entry(c.set_code.clone()).or_default();
        entry.0 += 1;
        *entry.1.entry(c.rarity.clone()).or_insert(0) += 1;
    }
    let sets: Vec<Value> = map
        .into_iter()
        .map(|(set_code, (cards, rarities))| json!({"set_code": set_code, "card_count": cards, "rarities": rarities}))
        .collect();
    Ok(json!({"object": "sets", "total": sets.len(), "sets": sets}))
}

fn formats_value(conn: &Connection) -> Result<Value> {
    let formats = load_formats(conn)?;
    Ok(json!({"object": "formats", "total": formats.len(), "formats": formats}))
}

fn stats_value(conn: &Connection) -> Result<Value> {
    let count = |sql: &str| -> i64 { conn.query_row(sql, [], |r| r.get(0)).unwrap_or(0) };
    Ok(json!({
        "object": "stats",
        "cards": count("SELECT COUNT(*) FROM cards"),
        "prices": count("SELECT COUNT(*) FROM prices"),
        "formats": count("SELECT COUNT(*) FROM formats"),
        "providers": count("SELECT COUNT(*) FROM providers"),
        "collection_rows": count("SELECT COUNT(*) FROM collection_items"),
        "collection_copies": count("SELECT COALESCE(SUM(quantity),0) FROM collection_items"),
        "stock_rows": count("SELECT COUNT(*) FROM stock_items"),
        "wishlist_rows": count("SELECT COUNT(*) FROM wishlist_items"),
        "decks": count("SELECT COUNT(*) FROM decks"),
        "alerts": count("SELECT COUNT(*) FROM alerts"),
        "accounts": count("SELECT COUNT(*) FROM accounts"),
        "trades": count("SELECT COUNT(*) FROM trades"),
        "orders": count("SELECT COUNT(*) FROM store_orders"),
        "cache_entries": count("SELECT COUNT(*) FROM cache_entries"),
        "notifications": count("SELECT COUNT(*) FROM notifications"),
        "routes": ROUTE_COUNT,
        "ui_assets": port_ui::asset_count() + CrateAssets::iter().count(),
        "fixture_sha256": sha256_hex(FIXTURE_CARDS.as_bytes())
    }))
}

fn read_provenance(data_dir: &Path) -> Vec<Value> {
    let path = data_dir.join("provenance.jsonl");
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .collect()
}

fn provenance_value(_conn: &Connection, data_dir: &Path) -> Result<Value> {
    let records = read_provenance(data_dir);
    let imports = records
        .iter()
        .filter(|r| !r.get("source").and_then(Value::as_str).unwrap_or("").starts_with("embedded:"))
        .count();
    let fixtures = json!([
        {"path": "fixtures/cards.json", "source": "embedded:fixtures/cards.json", "sha256": sha256_hex(FIXTURE_CARDS.as_bytes()), "bytes": FIXTURE_CARDS.len()},
        {"path": "fixtures/prices.csv", "source": "embedded:fixtures/prices.csv", "sha256": sha256_hex(FIXTURE_PRICES.as_bytes()), "bytes": FIXTURE_PRICES.len()},
        {"path": "fixtures/formats.json", "source": "embedded:fixtures/formats.json", "sha256": sha256_hex(FIXTURE_FORMATS.as_bytes()), "bytes": FIXTURE_FORMATS.len()},
        {"path": "fixtures/providers.json", "source": "embedded:fixtures/providers.json", "sha256": sha256_hex(FIXTURE_PROVIDERS.as_bytes()), "bytes": FIXTURE_PROVIDERS.len()}
    ]);
    Ok(json!({
        "object": "provenance",
        "embedded_fixture": "embedded:fixtures/cards.json",
        "embedded_fixture_sha256": sha256_hex(FIXTURE_CARDS.as_bytes()),
        "fixtures": fixtures,
        "attribution": ATTRIBUTION,
        "notice": NOTICE_TEXT,
        "records": records,
        "imports": imports
    }))
}

fn snapshot_value(conn: &Connection) -> Result<Value> {
    Ok(json!({
        "schema": "port-p19-mtgdesktopcompanion.snapshot.v1",
        "cards": load_cards(conn)?,
        "prices": load_prices(conn)?,
        "formats": load_formats(conn)?,
        "providers": load_providers(conn)?,
        "collection": collection_rows_value(conn)?,
        "stock": stock_rows_value(conn)?,
        "wishlist": wishlist_rows_value(conn)?,
        "decks": decks_list_value(conn)?.get("decks").cloned().unwrap_or(Value::Array(vec![])),
        "alerts": alert_rows(conn)?,
        "accounts": accounts_rows(conn)?,
        "trades": trades_value(conn)?.get("trades").cloned().unwrap_or(Value::Array(vec![])),
        "orders": orders_value(conn, None)?.get("orders").cloned().unwrap_or(Value::Array(vec![]))
    }))
}

fn export_snapshot_file(conn: &Connection, path: &Path) -> Result<Value> {
    let snapshot = snapshot_value(conn)?;
    let text = serde_json::to_string_pretty(&snapshot)?;
    fs::write(path, text.as_bytes()).with_context(|| format!("write {}", path.display()))?;
    Ok(json!({
        "object": "snapshot_export",
        "path": path.display().to_string(),
        "bytes": text.len(),
        "collection_rows": snapshot.get("collection").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0),
        "decks": snapshot.get("decks").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0)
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

fn api_from_anyhow(err: anyhow::Error) -> Response {
    let msg = format!("{err:#}");
    let (status, code) = if msg.starts_with("bad_query") {
        (StatusCode::BAD_REQUEST, "bad_query")
    } else if msg.starts_with("not_found") {
        (StatusCode::NOT_FOUND, "not_found")
    } else if msg.starts_with("source_refused") {
        (StatusCode::BAD_REQUEST, "source_refused")
    } else if msg.starts_with("provider_disabled") {
        (StatusCode::BAD_REQUEST, "provider_disabled")
    } else if msg.starts_with("bad_request") {
        (StatusCode::BAD_REQUEST, "bad_request")
    } else {
        (StatusCode::INTERNAL_SERVER_ERROR, "internal_error")
    };
    json_status(status, error_json(status.as_u16(), code, &msg))
}

fn api_result(result: Result<Value>) -> Response {
    match result {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => api_from_anyhow(e),
    }
}

fn with_conn<F>(state: &AppState, f: F) -> Result<Value>
where
    F: FnOnce(&Connection) -> Result<Value>,
{
    let conn = state.db.lock().map_err(|e| anyhow!("internal_error: db lock poisoned: {e}"))?;
    f(&conn)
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
    let normalized = if normalized.is_empty() { "index.html" } else { normalized };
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
        error_json(404, "not_found", &format!("no route or asset for /{normalized}")),
    )
}

/// Page metadata for the sidebar-shell UI: (page key, breadcrumb/title, nav key).
const UI_PAGES: [(&str, &str, &str, &str); 10] = [
    ("/", "collection", "Collection", "collection"),
    ("/collection", "collection", "Collection", "collection"),
    ("/search", "search", "Search", "search"),
    ("/wishlist", "wishlist", "Wishlist", "wishlist"),
    ("/stock", "stock", "Stock", "stock"),
    ("/decks", "decks", "Decks", "decks"),
    ("/prices", "prices", "Prices", "prices"),
    ("/trades", "trades", "Trades", "trades"),
    ("/shop", "trades", "Shop", "shop"),
    ("/admin", "admin", "Administration", "admin"),
];

const UI_NAV_KEYS: [&str; 11] = [
    "collection", "search", "wishlist", "stock", "prices", "sealed", "decks", "deckimport", "trades", "shop",
    "admin",
];

fn ui_page_meta(path: &str) -> Option<(&'static str, &'static str, &'static str)> {
    let trimmed = if path == "/" { "/" } else { path.trim_end_matches('/') };
    UI_PAGES
        .iter()
        .find(|(route, _, _, _)| *route == trimmed)
        .map(|(_, page, title, nav)| (*page, *title, *nav))
}

/// Server-render the embedded shell for a page path: sets `<body data-page>`,
/// page title/breadcrumb tokens and the active sidebar link (`aria-current`).
fn render_ui_page(path: &str) -> Option<String> {
    let (page, title, nav) = ui_page_meta(path)?;
    let raw = CrateAssets::get("index.html")?;
    let mut html = String::from_utf8(raw.data.to_vec()).ok()?;
    html = html.replace("%PAGE%", page).replace("%PAGE_TITLE%", title);
    for key in UI_NAV_KEYS {
        if key == nav {
            let anchor = format!("data-nav=\"{key}\"");
            html = html.replace(&anchor, &format!("data-nav=\"{key}\" data-active=\"true\" aria-current=\"page\""));
        }
    }
    Some(html)
}

fn ui_page_response(path: &str) -> Response {
    match render_ui_page(path) {
        Some(html) => bytes_response("text/html; charset=utf-8", html.into_bytes()),
        None => ui_response(path),
    }
}

fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(http_healthz))
        .route("/provenance", get(http_provenance))
        .route("/stats", get(http_stats))
        .route("/api/stats", get(http_stats))
        .route("/api/cards", get(http_cards_search))
        .route("/api/cards/{name}", get(http_card))
        .route("/api/search", post(http_search_post))
        .route("/api/sets", get(http_sets))
        .route("/api/formats", get(http_formats))
        .route("/api/collection", get(http_collection_get).post(http_collection_add))
        .route("/api/collection/{id}", delete(http_collection_delete))
        .route("/api/collection/import", post(http_collection_import))
        .route("/api/collection/export", get(http_collection_export))
        .route("/api/stock", get(http_stock_get).post(http_stock_add))
        .route("/api/stock/{id}", post(http_stock_update).delete(http_stock_delete))
        .route("/api/wishlist", get(http_wishlist_get).post(http_wishlist_add))
        .route("/api/wishlist/{id}", delete(http_wishlist_delete))
        .route("/api/decks", get(http_decks_get).post(http_decks_create))
        .route("/api/decks/import", post(http_decks_import))
        .route("/api/decks/{id}", get(http_deck_get).delete(http_deck_delete))
        .route("/api/decks/{id}/cards", post(http_deck_add_card).delete(http_deck_remove_card))
        .route("/api/decks/{id}/stats", get(http_deck_stats))
        .route("/api/decks/{id}/legality", get(http_deck_legality))
        .route("/api/decks/{id}/export", get(http_deck_export))
        .route("/api/prices", get(http_prices_get).post(http_price_set))
        .route("/api/prices/import", post(http_prices_import))
        .route("/api/prices/export", get(http_prices_export))
        .route("/api/dashboard", get(http_dashboard))
        .route("/api/alerts", get(http_alerts_get).post(http_alerts_create))
        .route("/api/alerts/{id}", delete(http_alerts_delete))
        .route("/api/alerts/evaluate", post(http_alerts_evaluate))
        .route("/api/sealed/generate", post(http_sealed_generate))
        .route("/api/sealed/build", post(http_sealed_build))
        .route("/api/providers", get(http_providers))
        .route("/api/plugins", get(http_providers))
        .route("/api/providers/{id}/toggle", post(http_provider_toggle))
        .route("/api/providers/{id}/run", post(http_provider_run))
        .route("/api/accounts", get(http_accounts_get).post(http_accounts_create))
        .route("/api/accounts/{id}", delete(http_accounts_delete))
        .route("/api/store", get(http_store))
        .route("/api/store/orders", get(http_orders_get).post(http_orders_create))
        .route("/api/trades", get(http_trades_get).post(http_trades_create))
        .route("/api/trades/{id}/accept", post(http_trade_accept))
        .route("/api/trades/{id}/reject", post(http_trade_reject))
        .route("/api/sample-collection", get(http_sample_collection))
        .route("/api/sample-deck", get(http_sample_deck))
        .route("/", get(http_ui))
        .route("/collection", get(http_ui_page))
        .route("/search", get(http_ui_page))
        .route("/decks", get(http_ui_page))
        .route("/prices", get(http_ui_page))
        .route("/wishlist", get(http_ui_page))
        .route("/stock", get(http_ui_page))
        .route("/trades", get(http_ui_page))
        .route("/shop", get(http_ui_page))
        .route("/admin", get(http_ui_page))
        .route("/{*path}", any(http_asset))
        .fallback(http_fallback)
        .with_state(state)
}

fn parse_body(body: std::result::Result<Json<Value>, JsonRejection>) -> std::result::Result<Value, ApiError> {
    match body {
        Ok(Json(v)) => Ok(v),
        Err(e) => Err(api_err(StatusCode::BAD_REQUEST, "bad_request", &format!("invalid JSON body: {e}"))),
    }
}

fn body_str(body: &Value, key: &str) -> Result<String> {
    body.get(key)
        .and_then(Value::as_str)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("bad_request: `{key}` is required"))
}

fn body_opt_str(body: &Value, key: &str) -> Option<String> {
    body.get(key).and_then(Value::as_str).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn body_opt_i64(body: &Value, key: &str) -> Result<Option<i64>> {
    match body.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_i64()
            .map(Some)
            .ok_or_else(|| anyhow!("bad_request: `{key}` must be an integer")),
    }
}

fn body_opt_bool(body: &Value, key: &str) -> Result<Option<bool>> {
    match body.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_bool()
            .map(Some)
            .ok_or_else(|| anyhow!("bad_request: `{key}` must be a boolean")),
    }
}

fn query_i64(params: &HashMap<String, String>, key: &str) -> Result<Option<i64>> {
    match params.get(key) {
        None => Ok(None),
        Some(v) if v.trim().is_empty() => Ok(None),
        Some(v) => v
            .trim()
            .parse::<i64>()
            .map(Some)
            .map_err(|_| anyhow!("bad_request: query `{key}` must be an integer")),
    }
}

fn query_usize(params: &HashMap<String, String>, key: &str) -> Result<Option<usize>> {
    match params.get(key) {
        None => Ok(None),
        Some(v) if v.trim().is_empty() => Ok(None),
        Some(v) => v
            .trim()
            .parse::<usize>()
            .map(Some)
            .map_err(|_| anyhow!("bad_request: query `{key}` must be a non-negative integer")),
    }
}

async fn http_healthz(State(state): State<AppState>) -> Json<Value> {
    let conn = state.db.lock().unwrap();
    let count = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(0);
    Json(health_payload(
        PORT_ID,
        json!({
            "cards": count("SELECT COUNT(*) FROM cards"),
            "prices": count("SELECT COUNT(*) FROM prices"),
            "collection_rows": count("SELECT COUNT(*) FROM collection_items"),
            "decks": count("SELECT COUNT(*) FROM decks"),
            "alerts": count("SELECT COUNT(*) FROM alerts"),
            "accounts": count("SELECT COUNT(*) FROM accounts"),
            "trades": count("SELECT COUNT(*) FROM trades"),
            "providers": count("SELECT COUNT(*) FROM providers"),
            "routes": ROUTE_COUNT,
            "ui_assets": port_ui::asset_count() + CrateAssets::iter().count(),
            "fixture_sha256": sha256_hex(FIXTURE_CARDS.as_bytes()),
            "network": "disabled",
            "scraping": "disabled"
        }),
    ))
}

async fn http_provenance(State(state): State<AppState>) -> Response {
    api_result(with_conn(&state, |c| provenance_value(c, &state.data_dir)))
}

async fn http_stats(State(state): State<AppState>) -> Response {
    api_result(with_conn(&state, stats_value))
}

async fn http_cards_search(State(state): State<AppState>, AxQuery(params): AxQuery<HashMap<String, String>>) -> Response {
    let q = params.get("q").cloned().unwrap_or_default();
    let limit = match query_usize(&params, "limit") { Ok(Some(v)) => v, Ok(None) => 50, Err(e) => return api_from_anyhow(e) };
    let offset = match query_usize(&params, "offset") { Ok(Some(v)) => v, Ok(None) => 0, Err(e) => return api_from_anyhow(e) };
    let result = (|| -> Result<Value> {
        let parsed = parse_search_query(&q).map_err(|e| anyhow!("bad_query: {e}"))?;
        let conn = state.db.lock().map_err(|e| anyhow!("internal_error: {e}"))?;
        let cards = load_cards(&conn)?;
        let res = run_search(&cards, &parsed, limit, offset).map_err(|e| anyhow!("bad_query: {e}"))?;
        Ok(json!({
            "object": "list",
            "query": q,
            "total": res.total,
            "limit": res.limit,
            "offset": res.offset,
            "cards": res.cards
        }))
    })();
    api_result(result)
}

async fn http_search_post(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result: ApiResult = (|| {
        let body = parse_body(body)?;
        let q = body.get("q").and_then(Value::as_str).unwrap_or("").to_string();
        if body.get("q").map_or(false, |v| !v.is_string() && !v.is_null()) {
            return Err(api_err(StatusCode::BAD_REQUEST, "bad_request", "`q` must be a string"));
        }
        let limit = body_opt_i64(&body, "limit").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?.unwrap_or(50);
        let offset = body_opt_i64(&body, "offset").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?.unwrap_or(0);
        if limit <= 0 || offset < 0 {
            return Err(api_err(StatusCode::BAD_REQUEST, "bad_request", "limit must be positive and offset non-negative"));
        }
        let parsed = parse_search_query(&q).map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &e))?;
        let conn = state.db.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        let cards = load_cards(&conn).map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        let res = run_search(&cards, &parsed, limit as usize, offset as usize)
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &e))?;
        Ok(json!({"object": "list", "query": q, "total": res.total, "limit": res.limit, "offset": res.offset, "cards": res.cards}))
    })();
    api_response(result)
}

async fn http_card(State(state): State<AppState>, AxPath(name): AxPath<String>, AxQuery(params): AxQuery<HashMap<String, String>>) -> Response {
    let set = params.get("set").cloned();
    api_result(with_conn(&state, |c| card_value(c, &name, set.as_deref())))
}

async fn http_sets(State(state): State<AppState>) -> Response {
    api_result(with_conn(&state, sets_value))
}

async fn http_formats(State(state): State<AppState>) -> Response {
    api_result(with_conn(&state, formats_value))
}

async fn http_collection_get(State(state): State<AppState>) -> Response {
    api_result(with_conn(&state, collection_value))
}

async fn http_collection_add(State(state): State<AppState>, body: std::result::Result<Json<Value>, JsonRejection>) -> Response {
    let result: ApiResult = (|| {
        let body = parse_body(body)?;
        let name = body_str(&body, "name").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?;
        let set_code = body_opt_str(&body, "set_code").or_else(|| body_opt_str(&body, "set")).unwrap_or_default();
        let collector = body_opt_str(&body, "collector_number").unwrap_or_default();
        let foil = body_opt_bool(&body, "foil").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?.unwrap_or(false);
        let etched = body_opt_bool(&body, "etched").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?.unwrap_or(false);
        let condition_raw = body_opt_str(&body, "condition").unwrap_or_else(|| "NM".into());
        let condition = normalize_condition(&condition_raw).map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e))?;
        let quantity = body_opt_i64(&body, "quantity").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?.unwrap_or(1);
        let purchase = body_opt_i64(&body, "purchase_price_cents").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?;
        let line = CollectionLine { name, set_code, collector_number: collector, foil, etched, condition, quantity, purchase_price_cents: purchase };
        let conn = state.db.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        let id = insert_collection_line(&conn, &line).map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?;
        collection_item_value(&conn, id).map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))
    })();
    api_response(result)
}

async fn http_collection_delete(State(state): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    api_result(with_conn(&state, |c| {
        let n = c.execute("DELETE FROM collection_items WHERE id = ?1", [id])?;
        if n == 0 {
            bail!("not_found: collection item {id} not found");
        }
        Ok(json!({"object": "collection_item_deleted", "id": id, "deleted": true}))
    }))
}

async fn http_collection_import(State(state): State<AppState>, body: std::result::Result<Json<Value>, JsonRejection>) -> Response {
    let result: ApiResult = (|| {
        let body = parse_body(body)?;
        let csv_text = body_str(&body, "csv").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?;
        let source = body_opt_str(&body, "source").unwrap_or_else(|| "api:collection_import".into());
        let conn = state.db.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        import_collection_text(&conn, &state.data_dir, &csv_text, &source).map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &e.to_string()))
    })();
    api_response(result)
}

async fn http_collection_export(State(state): State<AppState>) -> Response {
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(e) => return api_from_anyhow(anyhow!("internal_error: {e}")),
    };
    match collection_lines(&conn) {
        Ok(lines) => bytes_response("text/csv; charset=utf-8", export_collection_csv(&lines).into_bytes()),
        Err(e) => api_from_anyhow(e),
    }
}

async fn http_stock_get(State(state): State<AppState>) -> Response {
    api_result(with_conn(&state, stock_value))
}

async fn http_stock_add(State(state): State<AppState>, body: std::result::Result<Json<Value>, JsonRejection>) -> Response {
    let result: ApiResult = (|| {
        let body = parse_body(body)?;
        let name = body_str(&body, "name").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?;
        let set_code = body_opt_str(&body, "set_code").or_else(|| body_opt_str(&body, "set")).unwrap_or_default();
        let collector = body_opt_str(&body, "collector_number").unwrap_or_default();
        let foil = body_opt_bool(&body, "foil").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?.unwrap_or(false);
        let etched = body_opt_bool(&body, "etched").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?.unwrap_or(false);
        let condition_raw = body_opt_str(&body, "condition").unwrap_or_else(|| "NM".into());
        let condition = normalize_condition(&condition_raw).map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e))?;
        let quantity = body_opt_i64(&body, "quantity").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?.unwrap_or(1);
        let ask = body_opt_i64(&body, "ask_cents").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?;
        let conn = state.db.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        let id = insert_stock_item(&conn, &name, &set_code, &collector, foil, etched, &condition, quantity, ask)
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?;
        stock_item_value(&conn, id).map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))
    })();
    api_response(result)
}

async fn http_stock_update(State(state): State<AppState>, AxPath(id): AxPath<i64>, body: std::result::Result<Json<Value>, JsonRejection>) -> Response {
    let result: ApiResult = (|| {
        let body = parse_body(body)?;
        let quantity = body_opt_i64(&body, "quantity").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?;
        let ask = body_opt_i64(&body, "ask_cents").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?;
        let conn = state.db.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        update_stock_item(&conn, id, quantity, ask).map_err(|e| {
            let msg = e.to_string();
            if msg.contains("not_found") {
                api_err(StatusCode::NOT_FOUND, "not_found", &msg)
            } else {
                api_err(StatusCode::BAD_REQUEST, "bad_request", &msg)
            }
        })
    })();
    api_response(result)
}

async fn http_stock_delete(State(state): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    api_result(with_conn(&state, |c| {
        let n = c.execute("DELETE FROM stock_items WHERE id = ?1", [id])?;
        if n == 0 {
            bail!("not_found: stock item {id} not found");
        }
        Ok(json!({"object": "stock_item_deleted", "id": id, "deleted": true}))
    }))
}

async fn http_wishlist_get(State(state): State<AppState>) -> Response {
    api_result(with_conn(&state, wishlist_value))
}

async fn http_wishlist_add(State(state): State<AppState>, body: std::result::Result<Json<Value>, JsonRejection>) -> Response {
    let result: ApiResult = (|| {
        let body = parse_body(body)?;
        let name = body_str(&body, "name").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?;
        let set_code = body_opt_str(&body, "set_code").or_else(|| body_opt_str(&body, "set")).unwrap_or_default();
        let collector = body_opt_str(&body, "collector_number").unwrap_or_default();
        let foil = body_opt_bool(&body, "foil").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?.unwrap_or(false);
        let etched = body_opt_bool(&body, "etched").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?.unwrap_or(false);
        let condition_raw = body_opt_str(&body, "condition").unwrap_or_else(|| "NM".into());
        let condition = normalize_condition(&condition_raw).map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e))?;
        let quantity = body_opt_i64(&body, "quantity").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?.unwrap_or(1);
        let target = body_opt_i64(&body, "target_cents").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?;
        let notes = body_opt_str(&body, "notes").unwrap_or_default();
        let conn = state.db.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        let id = insert_wishlist_item(&conn, &name, &set_code, &collector, foil, etched, &condition, quantity, target, &notes)
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?;
        wishlist_item_value(&conn, id).map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))
    })();
    api_response(result)
}

async fn http_wishlist_delete(State(state): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    api_result(with_conn(&state, |c| {
        let n = c.execute("DELETE FROM wishlist_items WHERE id = ?1", [id])?;
        if n == 0 {
            bail!("not_found: wishlist item {id} not found");
        }
        Ok(json!({"object": "wishlist_item_deleted", "id": id, "deleted": true}))
    }))
}

async fn http_decks_get(State(state): State<AppState>) -> Response {
    api_result(with_conn(&state, decks_list_value))
}

async fn http_decks_create(State(state): State<AppState>, body: std::result::Result<Json<Value>, JsonRejection>) -> Response {
    let result: ApiResult = (|| {
        let body = parse_body(body)?;
        let name = body_str(&body, "name").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?;
        let mode = body_opt_str(&body, "mode").unwrap_or_else(|| "constructed".into());
        let format = body_opt_str(&body, "format").unwrap_or_else(|| "standard".into());
        let commander = body_opt_str(&body, "commander");
        let conn = state.db.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        let id = create_deck(&conn, &name, &mode, &format, commander.as_deref(), "user")
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?;
        deck_value(&conn, id).map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))
    })();
    api_response(result)
}

async fn http_decks_import(State(state): State<AppState>, body: std::result::Result<Json<Value>, JsonRejection>) -> Response {
    let result: ApiResult = (|| {
        let body = parse_body(body)?;
        let text = body_str(&body, "text").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?;
        let name = body_str(&body, "name").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?;
        let format_hint = body_opt_str(&body, "format").unwrap_or_else(|| "auto".into());
        let mode = body_opt_str(&body, "mode").unwrap_or_else(|| "constructed".into());
        let deck_format = body_opt_str(&body, "deck_format").unwrap_or_else(|| "standard".into());
        let commander = body_opt_str(&body, "commander");
        let source = body_opt_str(&body, "source").unwrap_or_else(|| "api:deck_import".into());
        let conn = state.db.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        import_deck_text(&conn, &state.data_dir, &text, &name, &format_hint, &mode, &deck_format, commander.as_deref(), &source)
            .map_err(|e| {
                let msg = e.to_string();
                if msg.starts_with("bad_query") {
                    api_err(StatusCode::BAD_REQUEST, "bad_query", &msg)
                } else if msg.starts_with("bad_request") {
                    api_err(StatusCode::BAD_REQUEST, "bad_request", &msg)
                } else {
                    api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &msg)
                }
            })
    })();
    api_response(result)
}

async fn http_deck_get(State(state): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    api_result(with_conn(&state, |c| deck_value(c, id)))
}

async fn http_deck_delete(State(state): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    api_result(with_conn(&state, |c| {
        let n = c.execute("DELETE FROM decks WHERE id = ?1", [id])?;
        if n == 0 {
            bail!("not_found: deck {id} not found");
        }
        Ok(json!({"object": "deck_deleted", "id": id, "deleted": true}))
    }))
}

async fn http_deck_add_card(State(state): State<AppState>, AxPath(id): AxPath<i64>, body: std::result::Result<Json<Value>, JsonRejection>) -> Response {
    let result: ApiResult = (|| {
        let body = parse_body(body)?;
        let name = body_str(&body, "name").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?;
        let qty = body_opt_i64(&body, "qty").or_else(|_| body_opt_i64(&body, "quantity")).map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?.unwrap_or(1);
        let board = body_opt_str(&body, "board").unwrap_or_else(|| "main".into());
        let set = body_opt_str(&body, "set_code").or_else(|| body_opt_str(&body, "set"));
        let collector = body_opt_str(&body, "collector_number");
        let foil = body_opt_bool(&body, "foil").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?.unwrap_or(false);
        let etched = body_opt_bool(&body, "etched").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?.unwrap_or(false);
        let condition = body_opt_str(&body, "condition").unwrap_or_else(|| "NM".into());
        let conn = state.db.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        let line = add_deck_card(&conn, id, &name, set.as_deref(), collector.as_deref(), qty, &board, foil, etched, &condition)
            .map_err(|e| {
                let msg = e.to_string();
                if msg.starts_with("not_found") {
                    api_err(StatusCode::NOT_FOUND, "not_found", &msg)
                } else if msg.starts_with("bad_query") {
                    api_err(StatusCode::BAD_REQUEST, "bad_query", &msg)
                } else {
                    api_err(StatusCode::BAD_REQUEST, "bad_request", &msg)
                }
            })?;
        Ok(json!({"object": "deck_card", "deck_id": id, "card": line}))
    })();
    api_response(result)
}

async fn http_deck_remove_card(
    State(state): State<AppState>,
    AxPath(id): AxPath<i64>,
    AxQuery(params): AxQuery<HashMap<String, String>>,
) -> Response {
    let result: ApiResult = (|| {
        let name = params.get("name").map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "query `name` is required"))?;
        let board = params.get("board").cloned().unwrap_or_else(|| "main".into());
        let conn = state.db.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        let removed = remove_deck_card(&conn, id, &name, &board).map_err(|e| {
            let msg = e.to_string();
            if msg.starts_with("not_found") {
                api_err(StatusCode::NOT_FOUND, "not_found", &msg)
            } else {
                api_err(StatusCode::BAD_REQUEST, "bad_request", &msg)
            }
        })?;
        Ok(json!({"object": "deck_card_removed", "deck_id": id, "removed": removed}))
    })();
    api_response(result)
}

async fn http_deck_stats(State(state): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    api_result(with_conn(&state, |c| deck_stats_value(c, id)))
}

async fn http_deck_legality(
    State(state): State<AppState>,
    AxPath(id): AxPath<i64>,
    AxQuery(params): AxQuery<HashMap<String, String>>,
) -> Response {
    let format = params.get("format").cloned().unwrap_or_else(|| "standard".into());
    api_result(with_conn(&state, |c| deck_legality_value(c, id, &format)))
}

async fn http_deck_export(
    State(state): State<AppState>,
    AxPath(id): AxPath<i64>,
    AxQuery(params): AxQuery<HashMap<String, String>>,
) -> Response {
    let format = params.get("format").cloned().unwrap_or_else(|| "plain".into());
    let result = (|| -> Result<Value> {
        let conn = state.db.lock().map_err(|e| anyhow!("internal_error: {e}"))?;
        let content = deck_export_content(&conn, id, &format)?;
        Ok(json!({
            "object": "deck_export",
            "deck_id": id,
            "format": format,
            "content": content,
            "bytes": content.len(),
            "sha256": sha256_hex(content.as_bytes())
        }))
    })();
    api_result(result)
}

async fn http_prices_get(State(state): State<AppState>) -> Response {
    api_result(with_conn(&state, prices_value))
}

async fn http_price_set(State(state): State<AppState>, body: std::result::Result<Json<Value>, JsonRejection>) -> Response {
    let result: ApiResult = (|| {
        let body = parse_body(body)?;
        let card_name = body_str(&body, "card_name").or_else(|_| body_str(&body, "name"))
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?;
        let set_code = body_opt_str(&body, "set_code").or_else(|| body_opt_str(&body, "set")).unwrap_or_default();
        let vendor = body_str(&body, "vendor").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?;
        let price_cents = body_opt_i64(&body, "price_cents").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "`price_cents` is required"))?;
        let currency = body_opt_str(&body, "currency");
        let finish = body_opt_str(&body, "finish").unwrap_or_else(|| "normal".into());
        let conn = state.db.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        set_price(&conn, &card_name, &set_code, &vendor, price_cents, currency.as_deref(), &finish)
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))
    })();
    api_response(result)
}

async fn http_prices_import(State(state): State<AppState>, body: std::result::Result<Json<Value>, JsonRejection>) -> Response {
    let result: ApiResult = (|| {
        let body = parse_body(body)?;
        let csv_text = body_str(&body, "csv").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?;
        let source = body_opt_str(&body, "source").unwrap_or_else(|| "api:price_import".into());
        let conn = state.db.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        import_prices_text(&conn, &state.data_dir, &csv_text, &source)
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &e.to_string()))
    })();
    api_response(result)
}

async fn http_prices_export(State(state): State<AppState>) -> Response {
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(e) => return api_from_anyhow(anyhow!("internal_error: {e}")),
    };
    match load_prices(&conn) {
        Ok(entries) => bytes_response("text/csv; charset=utf-8", export_price_csv(&entries).into_bytes()),
        Err(e) => api_from_anyhow(e),
    }
}

async fn http_dashboard(State(state): State<AppState>) -> Response {
    api_result(with_conn(&state, |c| dashboard_value(c)))
}

async fn http_alerts_get(State(state): State<AppState>) -> Response {
    api_result(with_conn(&state, alerts_value))
}

async fn http_alerts_create(State(state): State<AppState>, body: std::result::Result<Json<Value>, JsonRejection>) -> Response {
    let result: ApiResult = (|| {
        let body = parse_body(body)?;
        let card_name = body_str(&body, "card_name").or_else(|_| body_str(&body, "name"))
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?;
        let set_code = body_opt_str(&body, "set_code").or_else(|| body_opt_str(&body, "set")).unwrap_or_default();
        let vendor = body_str(&body, "vendor").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?;
        let direction = body_opt_str(&body, "direction").unwrap_or_else(|| "above".into());
        let threshold = body_opt_i64(&body, "threshold_cents").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "`threshold_cents` is required"))?;
        let conn = state.db.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        create_alert(&conn, &card_name, &set_code, &vendor, &direction, threshold)
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))
    })();
    api_response(result)
}

async fn http_alerts_delete(State(state): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    api_result(with_conn(&state, |c| {
        let n = c.execute("DELETE FROM alerts WHERE id = ?1", [id])?;
        if n == 0 {
            bail!("not_found: alert {id} not found");
        }
        Ok(json!({"object": "alert_deleted", "id": id, "deleted": true}))
    }))
}

async fn http_alerts_evaluate(State(state): State<AppState>) -> Response {
    api_result(with_conn(&state, evaluate_alerts))
}

async fn http_sealed_generate(State(state): State<AppState>, body: std::result::Result<Json<Value>, JsonRejection>) -> Response {
    let result: ApiResult = (|| {
        let body = parse_body(body)?;
        let seed_val = body.get("seed").cloned().unwrap_or(Value::Null);
        let seed = match &seed_val {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            _ => return Err(api_err(StatusCode::BAD_REQUEST, "bad_request", "`seed` is required (string or number)")),
        };
        if seed.trim().is_empty() {
            return Err(api_err(StatusCode::BAD_REQUEST, "bad_request", "`seed` is required"));
        }
        let set_code = body_opt_str(&body, "set_code").or_else(|| body_opt_str(&body, "set")).unwrap_or_default();
        if set_code.is_empty() {
            return Err(api_err(StatusCode::BAD_REQUEST, "bad_request", "`set_code` is required"));
        }
        let boosters = body_opt_i64(&body, "boosters").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?.unwrap_or(6);
        if boosters <= 0 || boosters > 12 {
            return Err(api_err(StatusCode::BAD_REQUEST, "bad_query", "boosters must be between 1 and 12"));
        }
        let conn = state.db.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        let cards = load_cards(&conn).map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        let pool = sealed_generate(&cards, &set_code, &seed, boosters as u32)
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &e))?;
        Ok(sealed_pool_value(&pool))
    })();
    api_response(result)
}

async fn http_sealed_build(State(state): State<AppState>, body: std::result::Result<Json<Value>, JsonRejection>) -> Response {
    let result: ApiResult = (|| {
        let body = parse_body(body)?;
        let seed_val = body.get("seed").cloned().unwrap_or(Value::Null);
        let seed = match &seed_val {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            _ => return Err(api_err(StatusCode::BAD_REQUEST, "bad_request", "`seed` is required (string or number)")),
        };
        if seed.trim().is_empty() {
            return Err(api_err(StatusCode::BAD_REQUEST, "bad_request", "`seed` is required"));
        }
        let set_code = body_opt_str(&body, "set_code").or_else(|| body_opt_str(&body, "set")).unwrap_or_default();
        if set_code.is_empty() {
            return Err(api_err(StatusCode::BAD_REQUEST, "bad_request", "`set_code` is required"));
        }
        let name = body_str(&body, "name").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?;
        let deck_format = body_opt_str(&body, "deck_format").or_else(|| body_opt_str(&body, "format")).unwrap_or_else(|| "sealed".into());
        let boosters = body_opt_i64(&body, "boosters").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?.unwrap_or(6);
        if boosters <= 0 || boosters > 12 {
            return Err(api_err(StatusCode::BAD_REQUEST, "bad_query", "boosters must be between 1 and 12"));
        }
        let conn = state.db.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        let cards = load_cards(&conn).map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        let plan = sealed_build_plan(&cards, &set_code, &seed, boosters as u32)
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &e))?;
        create_sealed_deck(&conn, &plan, &name, &deck_format, &seed, &set_code, boosters as u32)
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))
    })();
    api_response(result)
}

async fn http_providers(State(state): State<AppState>) -> Response {
    api_result(with_conn(&state, providers_value))
}

async fn http_provider_toggle(State(state): State<AppState>, AxPath(id): AxPath<String>, body: std::result::Result<Json<Value>, JsonRejection>) -> Response {
    let result: ApiResult = (|| {
        let body = parse_body(body)?;
        let enabled = body_opt_bool(&body, "enabled").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "`enabled` boolean is required"))?;
        let conn = state.db.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        set_provider_enabled(&conn, &id, enabled).map_err(|e| {
            let msg = e.to_string();
            if msg.starts_with("not_found") {
                api_err(StatusCode::NOT_FOUND, "not_found", &msg)
            } else if msg.starts_with("source_refused") {
                api_err(StatusCode::BAD_REQUEST, "source_refused", &msg)
            } else {
                api_err(StatusCode::BAD_REQUEST, "bad_request", &msg)
            }
        })
    })();
    api_response(result)
}

async fn http_provider_run(State(state): State<AppState>, AxPath(id): AxPath<String>, body: std::result::Result<Json<Value>, JsonRejection>) -> Response {
    let result: ApiResult = (|| {
        let body = match body {
            Ok(Json(v)) => v,
            Err(_) => json!({}),
        };
        let message = body_opt_str(&body, "message");
        let conn = state.db.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        run_provider(&conn, &state.data_dir, &id, message.as_deref()).map_err(|e| {
            let msg = e.to_string();
            if msg.starts_with("not_found") {
                api_err(StatusCode::NOT_FOUND, "not_found", &msg)
            } else if msg.starts_with("provider_disabled") {
                api_err(StatusCode::BAD_REQUEST, "provider_disabled", &msg)
            } else {
                api_err(StatusCode::BAD_REQUEST, "bad_request", &msg)
            }
        })
    })();
    api_response(result)
}

async fn http_accounts_get(State(state): State<AppState>) -> Response {
    api_result(with_conn(&state, accounts_value))
}

async fn http_accounts_create(State(state): State<AppState>, body: std::result::Result<Json<Value>, JsonRejection>) -> Response {
    let result: ApiResult = (|| {
        let body = parse_body(body)?;
        let username = body_str(&body, "username").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?;
        let display = body_opt_str(&body, "display_name");
        let conn = state.db.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        create_account(&conn, &username, display.as_deref())
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))
    })();
    api_response(result)
}

async fn http_accounts_delete(State(state): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    api_result(with_conn(&state, |c| {
        let n = c.execute("DELETE FROM accounts WHERE id = ?1", [id])?;
        if n == 0 {
            bail!("not_found: account {id} not found");
        }
        Ok(json!({"object": "account_deleted", "id": id, "deleted": true}))
    }))
}

async fn http_store(State(state): State<AppState>) -> Response {
    api_result(with_conn(&state, store_listings))
}

async fn http_orders_get(State(state): State<AppState>, AxQuery(params): AxQuery<HashMap<String, String>>) -> Response {
    let account = match query_i64(&params, "account_id") { Ok(v) => v, Err(e) => return api_from_anyhow(e) };
    api_result(with_conn(&state, |c| orders_value(c, account)))
}

async fn http_orders_create(State(state): State<AppState>, body: std::result::Result<Json<Value>, JsonRejection>) -> Response {
    let result: ApiResult = (|| {
        let body = parse_body(body)?;
        let account_id = body_opt_i64(&body, "account_id").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "`account_id` is required"))?;
        let items_val = body.get("items").and_then(Value::as_array)
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "`items` array is required"))?;
        if items_val.is_empty() {
            return Err(api_err(StatusCode::BAD_REQUEST, "bad_request", "`items` must not be empty"));
        }
        let mut items = Vec::new();
        for it in items_val {
            let stock_id = it.get("stock_id").and_then(Value::as_i64)
                .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "each item requires integer stock_id"))?;
            let quantity = it.get("quantity").and_then(Value::as_i64).unwrap_or(1);
            items.push((stock_id, quantity));
        }
        let conn = state.db.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        create_store_order(&conn, account_id, &items).map_err(|e| {
            let msg = e.to_string();
            if msg.starts_with("not_found") {
                api_err(StatusCode::NOT_FOUND, "not_found", &msg)
            } else if msg.starts_with("no_price") {
                api_err(StatusCode::BAD_REQUEST, "no_price", &msg)
            } else {
                api_err(StatusCode::BAD_REQUEST, "bad_request", &msg)
            }
        })
    })();
    api_response(result)
}

async fn http_trades_get(State(state): State<AppState>) -> Response {
    api_result(with_conn(&state, trades_value))
}

fn parse_trade_field(v: &Value) -> Result<Vec<TradeLine>> {
    match v {
        Value::String(s) => parse_trade_spec(s).map_err(|e| anyhow!("bad_request: {e}")),
        Value::Array(arr) => {
            let mut out = Vec::new();
            for item in arr {
                let name = item
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| anyhow!("bad_request: trade item requires name"))?;
                let qty = item.get("quantity").and_then(Value::as_i64).unwrap_or(1);
                out.push(TradeLine { name: name.to_string(), quantity: qty });
            }
            if out.is_empty() {
                bail!("bad_request: trade list is empty");
            }
            Ok(out)
        }
        _ => bail!("bad_request: trade offer/request must be a string or array"),
    }
}

async fn http_trades_create(State(state): State<AppState>, body: std::result::Result<Json<Value>, JsonRejection>) -> Response {
    let result: ApiResult = (|| {
        let body = parse_body(body)?;
        let from = body_opt_i64(&body, "from_account_id").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "`from_account_id` is required"))?;
        let to = body_opt_i64(&body, "to_account_id").map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "`to_account_id` is required"))?;
        let offer_v = body.get("offer").ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "`offer` is required"))?;
        let request_v = body.get("request").ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "`request` is required"))?;
        let offer = parse_trade_field(offer_v).map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?;
        let request = parse_trade_field(request_v).map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?;
        let conn = state.db.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        create_trade(&conn, from, to, &offer, &request).map_err(|e| {
            let msg = e.to_string();
            if msg.starts_with("not_found") {
                api_err(StatusCode::NOT_FOUND, "not_found", &msg)
            } else if msg.starts_with("bad_query") {
                api_err(StatusCode::BAD_REQUEST, "bad_query", &msg)
            } else {
                api_err(StatusCode::BAD_REQUEST, "bad_request", &msg)
            }
        })
    })();
    api_response(result)
}

async fn http_trade_accept(State(state): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    api_result(with_conn(&state, |c| set_trade_status(c, id, "accepted")))
}

async fn http_trade_reject(State(state): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    api_result(with_conn(&state, |c| set_trade_status(c, id, "rejected")))
}

async fn http_sample_collection() -> Response {
    bytes_response("text/csv; charset=utf-8", FIXTURE_COLLECTION.as_bytes().to_vec())
}

async fn http_sample_deck() -> Response {
    bytes_response("text/plain; charset=utf-8", FIXTURE_DECK.as_bytes().to_vec())
}

async fn http_ui(OriginalUri(uri): OriginalUri) -> Response {
    ui_page_response(uri.path())
}

async fn http_ui_page(OriginalUri(uri): OriginalUri) -> Response {
    ui_page_response(uri.path())
}

async fn http_asset(AxPath(path): AxPath<String>) -> Response {
    ui_response(&path)
}

async fn http_fallback() -> Response {
    json_status(StatusCode::NOT_FOUND, error_json(404, "not_found", "no such route"))
}

#[cfg(test)]
mod tests;

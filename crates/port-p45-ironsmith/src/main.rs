//! P45 — `port-p45-ironsmith` CLI, HTTP API and embedded UI.

use anyhow::{anyhow, bail, Context, Result};
use axum::extract::{Path as AxPath, Query as AxQuery, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Parser as ClapParser, Subcommand};
use port_core::{health_payload, open_db, resolve_data_dir};
use port_p45_ironsmith as lib;
use port_p45_ironsmith::{
    apply_action, auto_pass, board_setup, card_by_name, cards, check_legality, compile_custom_card,
    compile_oracle, deck_catalogue, execute_mana_plan, legal_actions, layers_trace, load_puzzle, new_game,
    parse_decklist, plan_mana, puzzle, puzzle_from_link, puzzle_share_link, puzzles, replay_and_verify,
    resync_snapshot, search_catalogue, sha256_hex, state_hash, undo_mana_taps, wasm_dispatch, Action,
    CatalogueQuery, ChessClock, CustomCardSpec, Game, GameOver, LobbyStore, ManaPlanReq, Phase, Setup,
    APP_VERSION, ATTRIBUTION, DISCONNECT_GRACE_SECONDS, MAX_PLAYERS, MIGRATION_SQL, PORT_ID, STATE_SCHEMA,
    WASM_EXPORTS,
};
use rusqlite::Connection;
use rust_embed::RustEmbed;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const ROUTE_COUNT: usize = 45;
const DEFAULT_HTTP_ADDR: &str = "127.0.0.1:18145";

#[derive(RustEmbed)]
#[folder = "assets/"]
struct OwnAssets;

const KEYBOARD_SHORTCUTS: &[(&str, &str)] = &[
    ("Space", "Pass priority / advance phase"),
    ("P", "Open priority / action panel"),
    ("A", "Declare attackers (combat)"),
    ("B", "Declare blockers (combat)"),
    ("L", "Play selected land"),
    ("C", "Cast selected card"),
    ("D", "Open decision panel"),
    ("T", "Open trigger ordering panel"),
    ("M", "Open Pay Mana plan panel"),
    ("Z", "Undo mana taps"),
    ("U", "Resync state from server"),
    ("?", "Phase and shortcut help"),
    ("Esc", "Close panel"),
    ("1-9", "Pick option in the active panel"),
];

const SETTINGS_KEYS: &[&str] = &[
    "player_name",
    "theme",
    "animations",
    "card_scale",
    "preferred_format",
    "relay_mode",
    "auto_pass",
    "hold_priority",
];

#[derive(ClapParser)]
#[command(
    name = "port-p45-ironsmith",
    version,
    about = "Clean-room deterministic MTG rules engine port (ironsmith): Oracle compiler, rules engine, lobbies, clocks, WASM bridge"
)]
struct Cli {
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,
    #[arg(long, global = true)]
    headless: bool,
    #[arg(long, global = true)]
    export: Option<PathBuf>,
    #[arg(long, global = true)]
    import: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    Cards {
        #[arg(long)]
        query: Option<String>,
    },
    Card {
        name: String,
    },
    Compile {
        #[arg(long)]
        oracle: Option<String>,
        #[arg(long)]
        card: Option<String>,
    },
    CompileCard {
        #[arg(long)]
        file: PathBuf,
    },
    Catalogue {
        #[arg(long)]
        q: Option<String>,
        #[arg(long)]
        format: Option<String>,
        #[arg(long)]
        color: Option<String>,
        #[arg(long)]
        featured: bool,
    },
    DeckParse {
        #[arg(long)]
        file: PathBuf,
    },
    Legality {
        #[arg(long)]
        file: PathBuf,
        #[arg(long, default_value = "standard")]
        format: String,
    },
    Puzzles,
    Puzzle {
        id: String,
    },
    PuzzleLink {
        id: String,
    },
    PuzzleLoad {
        id: String,
    },
    NewGame {
        #[arg(long, default_value_t = 45)]
        seed: u64,
        #[arg(long, value_delimiter = ',')]
        players: Option<Vec<String>>,
    },
    Wasm {
        op: String,
        #[arg(long, default_value = "{}")]
        payload: String,
    },
    HelpLegacy,
    Serve {
        #[arg(long, default_value = DEFAULT_HTTP_ADDR)]
        addr: String,
    },
}

#[derive(Clone)]
struct RuntimeStore {
    games: BTreeMap<String, Game>,
    lobbies: LobbyStore,
    settings: BTreeMap<String, Value>,
}

#[derive(Clone)]
struct AppState {
    db: Arc<Mutex<Connection>>,
    store: Arc<Mutex<RuntimeStore>>,
}

fn main() {
    if let Err(err) = run() {
        eprintln!("error: {err:#}");
        std::process::exit(1);
    }
}

fn print_json(value: &Value) {
    println!("{}", serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".into()));
}

fn read_text(file: &PathBuf) -> Result<String> {
    if file.as_os_str() == "-" {
        use std::io::Read;
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s)?;
        Ok(s)
    } else {
        fs::read_to_string(file).with_context(|| format!("read {}", file.display()))
    }
}

// ---------------------------------------------------------------------------
// Persistence helpers
// ---------------------------------------------------------------------------

fn save_game(conn: &Connection, game: &Game) -> Result<()> {
    let state = serde_json::to_string(game)?;
    conn.execute(
        "INSERT INTO games(id, seed, turn, state, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, datetime('now'), datetime('now'))
         ON CONFLICT(id) DO UPDATE SET turn = excluded.turn, state = excluded.state, updated_at = datetime('now')",
        rusqlite::params![game.id, game.seed as i64, game.turn as i64, state],
    )?;
    Ok(())
}

fn load_games(conn: &Connection) -> Result<Vec<Game>> {
    let mut stmt = conn.prepare("SELECT state FROM games ORDER BY updated_at DESC")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        let raw = row?;
        if let Ok(g) = serde_json::from_str::<Game>(&raw) {
            out.push(g);
        }
    }
    Ok(out)
}

fn load_settings(conn: &Connection) -> BTreeMap<String, Value> {
    let mut map = BTreeMap::new();
    if let Ok(mut stmt) = conn.prepare("SELECT key, value FROM settings") {
        if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))) {
            for row in rows.flatten() {
                let v = serde_json::from_str(&row.1).unwrap_or(Value::String(row.1));
                map.insert(row.0, v);
            }
        }
    }
    map
}

fn save_setting(conn: &Connection, key: &str, value: &Value) -> Result<()> {
    conn.execute(
        "INSERT INTO settings(key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        rusqlite::params![key, serde_json::to_string(value)?],
    )?;
    Ok(())
}

fn export_state(conn: &Connection) -> Result<Value> {
    let games = load_games(conn)?;
    let settings = load_settings(conn);
    let digest = sha256_hex(
        serde_json::to_string(&json!({
            "games": games.iter().map(state_hash).collect::<Vec<_>>(),
            "settings": settings
        }))?
        .as_bytes(),
    );
    Ok(json!({
        "schema": STATE_SCHEMA,
        "count": games.len(),
        "games": games.iter().map(|g| json!({
            "id": g.id,
            "state_hash": state_hash(g),
            "state": g
        })).collect::<Vec<_>>(),
        "settings": settings,
        "sha256": digest
    }))
}

fn import_state_document(conn: &Connection, raw: &str, source: &str) -> Result<Value> {
    let doc: Value = serde_json::from_str(raw).map_err(|e| anyhow!("bad_request: invalid JSON body: {e}"))?;
    if doc["schema"] != STATE_SCHEMA {
        bail!("bad_request: expected schema {STATE_SCHEMA}, got {}", doc["schema"]);
    }
    let mut games = 0usize;
    if let Some(arr) = doc["games"].as_array() {
        for entry in arr {
            let state = entry.get("state").cloned().unwrap_or(Value::Null);
            let game: Game = serde_json::from_value(state).map_err(|e| anyhow!("bad_request: bad game state: {e}"))?;
            save_game(conn, &game)?;
            games += 1;
        }
    }
    let mut settings = 0usize;
    if let Some(obj) = doc["settings"].as_object() {
        for (k, v) in obj {
            save_setting(conn, k, v)?;
            settings += 1;
        }
    }
    Ok(json!({
        "imported": true,
        "games": games,
        "settings": settings,
        "sha256": sha256_hex(raw.as_bytes()),
        "source": source
    }))
}

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

fn cli_game_snapshot(game: &Game, include_state: bool) -> Value {
    if include_state {
        resync_snapshot(game)
    } else {
        json!({
            "id": game.id,
            "turn": game.turn,
            "active": game.active,
            "phase": game.phase.name(),
            "priority": game.priority,
            "players": game.players.iter().map(|p| json!({"name": p.name, "life": p.life, "hand": p.hand.len()})).collect::<Vec<_>>(),
            "battlefield": game.battlefield.len(),
            "stack": game.stack.len(),
            "state_hash": state_hash(game)
        })
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    let data_dir = resolve_data_dir(PORT_ID, cli.data_dir.as_deref())?;
    let conn = open_db(&data_dir, &[("0001_init", MIGRATION_SQL)])?;

    if let Some(import) = &cli.import {
        let raw = read_text(import)?;
        print_json(&import_state_document(&conn, &raw, &format!("cli:import:{}", import.display()))?);
        return Ok(());
    }
    if let Some(export) = &cli.export {
        let state = export_state(&conn)?;
        fs::write(export, serde_json::to_string_pretty(&state)?)?;
        print_json(&json!({"exported": true, "path": export.display().to_string(), "games": state["count"], "sha256": state["sha256"]}));
        return Ok(());
    }

    match cli.command.unwrap_or(Command::Serve { addr: DEFAULT_HTTP_ADDR.into() }) {
        Command::Cards { query } => {
            let all = cards();
            let filtered: Vec<Value> = all
                .iter()
                .filter(|c| match &query {
                    Some(q) => {
                        let q = q.to_ascii_lowercase();
                        c.name.to_ascii_lowercase().contains(&q) || c.oracle_text.to_ascii_lowercase().contains(&q)
                    }
                    None => true,
                })
                .map(|c| serde_json::to_value(c).unwrap_or(Value::Null))
                .collect();
            print_json(&json!({"count": filtered.len(), "cards": filtered}));
        }
        Command::Card { name } => match card_by_name(&name) {
            Some(c) => print_json(&serde_json::to_value(c)?),
            None => bail!("not_found: card '{name}' is not in the authored snapshot"),
        },
        Command::Compile { oracle, card } => {
            let text = match (oracle, card) {
                (Some(t), _) => t,
                (None, Some(name)) => card_by_name(&name)
                    .ok_or_else(|| anyhow!("not_found: card '{name}' is not in the authored snapshot"))?
                    .oracle_text
                    .clone(),
                (None, None) => bail!("bad_request: give --oracle TEXT or --card NAME"),
            };
            let abilities = compile_oracle(&text)?;
            print_json(&json!({"oracle_text": text, "abilities": abilities}));
        }
        Command::CompileCard { file } => {
            let raw = read_text(&file)?;
            let spec: CustomCardSpec = serde_json::from_str(&raw).map_err(|e| anyhow!("bad_card: {e}"))?;
            let def = compile_custom_card(spec)?;
            print_json(&serde_json::to_value(&def)?);
        }
        Command::Catalogue { q, format, color, featured } => {
            let query = CatalogueQuery {
                q,
                format,
                color,
                featured: if featured { Some(true) } else { None },
            };
            let results = search_catalogue(&query);
            print_json(&json!({"count": results.len(), "decks": results}));
        }
        Command::DeckParse { file } => {
            let raw = read_text(&file)?;
            let parsed = parse_decklist(&raw)?;
            print_json(&json!({"deck": parsed, "total": parsed.total(), "deck_total": parsed.deck_total(), "commander_total": parsed.commander_total()}));
        }
        Command::Legality { file, format } => {
            let raw = read_text(&file)?;
            let parsed = parse_decklist(&raw)?;
            let report = check_legality(&parsed, &format);
            print_json(&serde_json::to_value(&report)?);
        }
        Command::Puzzles => {
            let list: Vec<Value> = puzzles().iter().map(|p| json!({
                "id": p.id, "name": p.name, "description": p.description, "objective": p.objective,
                "turn": p.turn, "phase": p.phase, "active": p.active, "players": p.players.len()
            })).collect();
            print_json(&json!({"count": list.len(), "puzzles": list}));
        }
        Command::Puzzle { id } => {
            let p = puzzle(&id).ok_or_else(|| anyhow!("not_found: puzzle '{id}' does not exist"))?;
            print_json(&serde_json::to_value(p)?);
        }
        Command::PuzzleLink { id } => {
            let p = puzzle(&id).ok_or_else(|| anyhow!("not_found: puzzle '{id}' does not exist"))?;
            print_json(&json!({"id": p.id, "link": puzzle_share_link(p)}));
        }
        Command::PuzzleLoad { id } => {
            let game = load_puzzle(&id)?;
            save_game(&conn, &game)?;
            print_json(&cli_game_snapshot(&game, true));
        }
        Command::NewGame { seed, players } => {
            let names = players.unwrap_or_else(|| vec!["Player 1".into(), "Player 2".into()]);
            let game = new_game(seed, &names)?;
            save_game(&conn, &game)?;
            print_json(&cli_game_snapshot(&game, true));
        }
        Command::Wasm { op, payload } => {
            let raw = wasm_dispatch(&op, &payload);
            let v: Value = serde_json::from_str(&raw).unwrap_or(Value::String(raw));
            print_json(&v);
            if v.get("error").is_some() {
                bail!("wasm op failed");
            }
        }
        Command::HelpLegacy => {
            print_json(&json!({
                "port": PORT_ID,
                "version": APP_VERSION,
                "attribution": ATTRIBUTION,
                "shortcuts": KEYBOARD_SHORTCUTS.iter().map(|(k, d)| json!({"keys": k, "action": d})).collect::<Vec<_>>(),
                "commands": [
                    "cards [--query]", "card NAME", "compile --oracle TEXT | --card NAME", "compile-card --file",
                    "catalogue [--q] [--format] [--color] [--featured]", "deck-parse --file", "legality --file --format",
                    "puzzles", "puzzle ID", "puzzle-link ID", "puzzle-load ID", "new-game [--seed] [--players]",
                    "wasm OP --payload JSON", "help-legacy", "serve [--addr]"
                ],
                "legacy": "upstream Chiplis/ironsmith shipped as a Java/JS desktop app; this port replaces the runtime with one Rust binary and a pure-Rust wasm export"
            }));
        }
        Command::Serve { addr } => {
            let store = RuntimeStore {
                games: load_games(&conn)?.into_iter().map(|g| (g.id.clone(), g)).collect(),
                lobbies: LobbyStore::default(),
                settings: load_settings(&conn),
            };
            let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
            rt.block_on(serve(addr, conn, data_dir, store))?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// HTTP
// ---------------------------------------------------------------------------

fn error_json(status: StatusCode, error: &str, detail: &str) -> Value {
    json!({"error": error, "code": status.as_u16(), "detail": detail})
}

fn json_status(status: StatusCode, body: Value) -> Response {
    (status, Json(body)).into_response()
}

fn error_response(err: anyhow::Error) -> Response {
    let msg = format!("{err:#}");
    let trimmed = msg.trim();
    let (code, status) = if trimmed.starts_with("lobby_full") {
        ("lobby_full".to_string(), StatusCode::CONFLICT)
    } else if trimmed.starts_with("not_found") || trimmed.contains("does not exist") || trimmed.contains("is not on the") {
        let prefix = trimmed.split(':').next().unwrap_or("").trim();
        let code = if prefix.starts_with("not_found") { prefix } else { "not_found" };
        (code.to_string(), StatusCode::NOT_FOUND)
    } else if trimmed.starts_with("bad_") || trimmed.contains("is not legal") || trimmed.contains("must be") || trimmed.contains("cannot ") || trimmed.contains("only the") || trimmed.contains("already ") {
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
    json_status(status, error_json(status, &code, &msg))
}

fn api_response(result: Result<Value>) -> Response {
    match result {
        Ok(v) => (StatusCode::OK, Json(v)).into_response(),
        Err(e) => error_response(e),
    }
}

fn api_response_400(result: Result<Value>) -> Response {
    match result {
        Ok(v) => (StatusCode::OK, Json(v)).into_response(),
        Err(e) => {
            let msg = format!("{e:#}");
            let resp = error_response(e);
            if resp.status() == StatusCode::INTERNAL_SERVER_ERROR {
                json_status(StatusCode::BAD_REQUEST, error_json(StatusCode::BAD_REQUEST, "bad_request", &msg))
            } else {
                resp
            }
        }
    }
}

fn parse_body(body: &str) -> Result<Value> {
    serde_json::from_str(body).map_err(|e| anyhow!("bad_request: invalid JSON body: {e}"))
}

fn mime_for(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "application/javascript; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

fn body_text(status: StatusCode, content_type: &str, body: String) -> Response {
    (status, [(header::CONTENT_TYPE, content_type.to_string())], body).into_response()
}

fn own_asset(path: &str) -> Option<(String, String)> {
    OwnAssets::get(path).map(|a| {
        (
            mime_for(path).to_string(),
            String::from_utf8_lossy(&a.data).to_string(),
        )
    })
}

async fn http_healthz(State(state): State<AppState>) -> Json<Value> {
    let games = state.store.lock().map(|s| s.games.len()).unwrap_or(0);
    let lobby_count = state.store.lock().map(|s| s.lobbies.lobbies.len()).unwrap_or(0);
    let persisted = match state.db.lock() {
        Ok(conn) => conn.query_row("SELECT COUNT(*) FROM games", [], |r| r.get::<_, i64>(0)).unwrap_or(0),
        Err(_) => 0,
    };
    Json(health_payload(
        PORT_ID,
        json!({
            "version": APP_VERSION,
            "games": games,
            "persisted_games": persisted,
            "lobbies": lobby_count,
            "cards": cards().len(),
            "routes": ROUTE_COUNT,
            "ui_assets": OwnAssets::iter().count(),
            "shared_ui_assets": port_ui::asset_count(),
            "wasm_exports": WASM_EXPORTS,
            "max_players": MAX_PLAYERS,
            "disconnect_grace_seconds": DISCONNECT_GRACE_SECONDS,
            "settings_keys": SETTINGS_KEYS,
            "attribution": ATTRIBUTION
        }),
    ))
}

async fn http_ui_root() -> Response {
    match own_asset("index.html") {
        Some((mime, body)) => body_text(StatusCode::OK, &mime, body),
        None => body_text(StatusCode::NOT_FOUND, "text/plain", "UI not embedded".into()),
    }
}

async fn http_app_js() -> Response {
    match own_asset("app.js") {
        Some((mime, body)) => body_text(StatusCode::OK, &mime, body),
        None => error_response(anyhow!("not_found: asset app.js")),
    }
}

async fn http_style_css() -> Response {
    match own_asset("style.css") {
        Some((mime, body)) => body_text(StatusCode::OK, &mime, body),
        None => error_response(anyhow!("not_found: asset style.css")),
    }
}

async fn http_asset(AxPath(path): AxPath<String>) -> Response {
    let clean = path.trim_start_matches('/');
    if let Some((mime, body)) = own_asset(clean) {
        body_text(StatusCode::OK, &mime, body)
    } else if let Some((mime, bytes)) = port_ui::get(clean) {
        body_text(StatusCode::OK, &mime, String::from_utf8_lossy(&bytes).to_string())
    } else {
        error_response(anyhow!("not_found: asset {clean}"))
    }
}

async fn http_status(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let s = state.store.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let persisted: i64 = conn.query_row("SELECT COUNT(*) FROM games", [], |r| r.get(0)).unwrap_or(0);
        Ok(json!({
            "port": PORT_ID,
            "version": APP_VERSION,
            "runtime": "rust-single-binary",
            "counts": {"games": s.games.len(), "persisted_games": persisted, "lobbies": s.lobbies.lobbies.len(), "cards": cards().len()},
            "settings": s.settings,
            "decks": deck_catalogue().len(),
            "puzzles": puzzles().len(),
            "formats": lib::FORMATS,
            "wasm_exports": WASM_EXPORTS,
            "attribution": ATTRIBUTION
        }))
    })())
}

async fn http_cards(AxQuery(q): AxQuery<HashMap<String, String>>) -> Response {
    api_response((|| {
        let all = cards();
        let filtered: Vec<Value> = all
            .iter()
            .filter(|c| match q.get("q") {
                Some(text) => {
                    let t = text.to_ascii_lowercase();
                    c.name.to_ascii_lowercase().contains(&t)
                        || c.oracle_text.to_ascii_lowercase().contains(&t)
                        || c.types.iter().any(|ty| ty.to_ascii_lowercase().contains(&t))
                }
                None => true,
            })
            .filter(|c| match q.get("format") {
                Some(f) => c.legal_formats.iter().any(|x| x.eq_ignore_ascii_case(f.trim())),
                None => true,
            })
            .map(|c| serde_json::to_value(c).unwrap_or(Value::Null))
            .collect();
        Ok(json!({"count": filtered.len(), "cards": filtered}))
    })())
}

async fn http_card(AxPath(name): AxPath<String>) -> Response {
    api_response((|| match card_by_name(&name) {
        Some(c) => Ok(serde_json::to_value(c)?),
        None => bail!("not_found: card '{name}' is not in the authored snapshot"),
    })())
}

async fn http_compile(body: String) -> Response {
    api_response_400((|| {
        let doc = parse_body(&body)?;
        let (text, source) = match (doc["oracle_text"].as_str(), doc["card"].as_str()) {
            (Some(t), _) => (t.to_string(), "oracle_text"),
            (None, Some(name)) => (
                card_by_name(name)
                    .ok_or_else(|| anyhow!("not_found: card '{name}' is not in the authored snapshot"))?
                    .oracle_text
                    .clone(),
                "card",
            ),
            (None, None) => bail!("bad_request: provide oracle_text or card"),
        };
        let abilities = compile_oracle(&text)?;
        Ok(json!({"schema": "p45-compile-v1", "source": source, "oracle_text": text, "abilities": abilities}))
    })())
}

async fn http_custom_card(body: String) -> Response {
    api_response_400((|| {
        let doc = parse_body(&body)?;
        let spec: CustomCardSpec = serde_json::from_value(doc).map_err(|e| anyhow!("bad_card: {e}"))?;
        let def = compile_custom_card(spec)?;
        Ok(json!({"compiled": true, "card": def}))
    })())
}

async fn http_catalogue(AxQuery(q): AxQuery<HashMap<String, String>>) -> Response {
    api_response((|| {
        let query = CatalogueQuery {
            q: q.get("q").cloned(),
            format: q.get("format").cloned(),
            color: q.get("color").cloned(),
            featured: q.get("featured").map(|f| f == "true" || f == "1"),
        };
        let decks = search_catalogue(&query);
        Ok(json!({"count": decks.len(), "decks": decks}))
    })())
}

async fn http_deck_parse(body: String) -> Response {
    api_response_400((|| {
        let doc = parse_body(&body)?;
        let text = doc["text"]
            .as_str()
            .ok_or_else(|| anyhow!("bad_request: deck parse requires text"))?;
        let deck = parse_decklist(text)?;
        Ok(json!({
            "schema": "p45-deck-v1",
            "deck": deck,
            "total": deck.total(),
            "deck_total": deck.deck_total(),
            "commander_total": deck.commander_total()
        }))
    })())
}

async fn http_legality(body: String) -> Response {
    api_response_400((|| {
        let doc = parse_body(&body)?;
        let text = doc["text"]
            .as_str()
            .ok_or_else(|| anyhow!("bad_request: legality requires text"))?;
        let format = doc["format"].as_str().unwrap_or("standard");
        let deck = parse_decklist(text)?;
        let report = check_legality(&deck, format);
        Ok(json!({"schema": "p45-legality-v1", "report": report}))
    })())
}

async fn http_puzzles() -> Response {
    api_response(Ok(json!({
        "count": puzzles().len(),
        "puzzles": puzzles().iter().map(|p| json!({
            "id": p.id, "name": p.name, "description": p.description, "objective": p.objective,
            "turn": p.turn, "phase": p.phase, "active": p.active,
            "players": p.players.iter().map(|pl| json!({"name": pl.name, "life": pl.life})).collect::<Vec<_>>(),
            "link": puzzle_share_link(p)
        })).collect::<Vec<_>>()
    })))
}

async fn http_puzzle(AxPath(id): AxPath<String>) -> Response {
    api_response((|| match puzzle(&id) {
        Some(p) => Ok(serde_json::to_value(p)?),
        None => bail!("not_found: puzzle '{id}' does not exist"),
    })())
}

async fn http_puzzle_load(State(state): State<AppState>, AxPath(id): AxPath<String>) -> Response {
    api_response_400((|| {
        let game = load_puzzle(&id)?;
        {
            let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
            save_game(&conn, &game)?;
        }
        let mut s = state.store.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let snapshot = resync_snapshot(&game);
        s.games.insert(game.id.clone(), game);
        Ok(snapshot)
    })())
}

async fn http_puzzle_share(body: String) -> Response {
    api_response_400((|| {
        let doc = parse_body(&body)?;
        let id = doc["id"].as_str().ok_or_else(|| anyhow!("bad_request: requires puzzle id"))?;
        let p = puzzle(id).ok_or_else(|| anyhow!("not_found: puzzle '{id}' does not exist"))?;
        Ok(json!({"id": p.id, "link": puzzle_share_link(p)}))
    })())
}

async fn http_puzzle_from_link(body: String) -> Response {
    api_response_400((|| {
        let doc = parse_body(&body)?;
        let link = doc["link"].as_str().ok_or_else(|| anyhow!("bad_request: requires link"))?;
        let p = puzzle_from_link(link)?;
        Ok(json!({"puzzle": p, "share_link": puzzle_share_link(&p)}))
    })())
}

async fn http_games_list(State(state): State<AppState>) -> Response {
    api_response((|| {
        let s = state.store.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let games: Vec<Value> = s
            .games
            .values()
            .map(|g| {
                json!({
                    "id": g.id, "turn": g.turn, "active": g.active, "phase": g.phase.name(),
                    "priority": g.priority, "players": g.players.iter().map(|p| json!({"name": p.name, "life": p.life})).collect::<Vec<_>>(),
                    "stack": g.stack.len(), "battlefield": g.battlefield.len(), "state_hash": state_hash(g),
                    "setup": g.setup
                })
            })
            .collect();
        Ok(json!({"count": games.len(), "games": games}))
    })())
}

async fn http_game_create(State(state): State<AppState>, body: String) -> Response {
    api_response_400((|| {
        let doc = if body.trim().is_empty() { json!({}) } else { parse_body(&body)? };
        let game = if let Some(id) = doc["puzzle_id"].as_str() {
            load_puzzle(id)?
        } else if doc.get("board").is_some() {
            board_setup(&doc["board"])?
        } else {
            let seed = doc["seed"].as_u64().unwrap_or(45);
            let names: Vec<String> = doc["players"]
                .as_array()
                .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                .unwrap_or_else(|| vec!["Player 1".into(), "Player 2".into()]);
            new_game(seed, &names)?
        };
        let mut game = game;
        if doc["goldfish"].as_bool().unwrap_or(false) {
            game.goldfish = true;
        }
        {
            let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
            save_game(&conn, &game)?;
        }
        let mut s = state.store.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let snapshot = resync_snapshot(&game);
        s.games.insert(game.id.clone(), game);
        Ok(json!({"created": true, "game": snapshot}))
    })())
}

async fn http_game_get(State(state): State<AppState>, AxPath(id): AxPath<String>) -> Response {
    api_response((|| {
        let s = state.store.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let game = s
            .games
            .get(&id)
            .ok_or_else(|| anyhow!("not_found: game '{id}' does not exist"))?;
        Ok(json!({"game": resync_snapshot(game), "legal": legal_actions(game, game.priority)}))
    })())
}

async fn http_game_legal(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    AxQuery(q): AxQuery<HashMap<String, String>>,
) -> Response {
    api_response((|| {
        let s = state.store.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let game = s
            .games
            .get(&id)
            .ok_or_else(|| anyhow!("not_found: game '{id}' does not exist"))?;
        let player = q
            .get("player")
            .and_then(|p| p.parse::<usize>().ok())
            .unwrap_or(game.priority);
        Ok(json!({"game": id, "player": player, "actions": legal_actions(game, player)}))
    })())
}

async fn http_game_action(State(state): State<AppState>, AxPath(id): AxPath<String>, body: String) -> Response {
    api_response_400((|| {
        let doc = parse_body(&body)?;
        let action_val = doc.get("action").cloned().ok_or_else(|| anyhow!("bad_request: requires action"))?;
        let action: Action = serde_json::from_value(action_val).map_err(|e| anyhow!("bad_request: bad action: {e}"))?;
        let mut s = state.store.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let game = s
            .games
            .get_mut(&id)
            .ok_or_else(|| anyhow!("not_found: game '{id}' does not exist"))?;
        let events = apply_action(game, action)?;
        let snapshot = resync_snapshot(game);
        let hash = state_hash(game);
        let legal = legal_actions(game, game.priority);
        {
            let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
            save_game(&conn, game)?;
        }
        Ok(json!({"events": events, "game": snapshot, "state_hash": hash, "legal": legal}))
    })())
}

async fn http_game_auto_pass(State(state): State<AppState>, AxPath(id): AxPath<String>, body: String) -> Response {
    api_response_400((|| {
        let doc = if body.trim().is_empty() { json!({}) } else { parse_body(&body)? };
        let hold = doc["hold_priority"].as_bool().unwrap_or(false);
        let mut s = state.store.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let game = s
            .games
            .get_mut(&id)
            .ok_or_else(|| anyhow!("not_found: game '{id}' does not exist"))?;
        let events = auto_pass(game, hold)?;
        let snapshot = resync_snapshot(game);
        let hash = state_hash(game);
        let legal = legal_actions(game, game.priority);
        {
            let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
            save_game(&conn, game)?;
        }
        Ok(json!({"events": events, "game": snapshot, "state_hash": hash, "legal": legal}))
    })())
}

async fn http_game_layers(State(state): State<AppState>, AxPath((id, perm)): AxPath<(String, u64)>) -> Response {
    api_response((|| {
        let s = state.store.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let game = s
            .games
            .get(&id)
            .ok_or_else(|| anyhow!("not_found: game '{id}' does not exist"))?;
        layers_trace(game, perm)
    })())
}

async fn http_game_resync(State(state): State<AppState>, AxPath(id): AxPath<String>) -> Response {
    api_response((|| {
        let s = state.store.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let game = s
            .games
            .get(&id)
            .ok_or_else(|| anyhow!("not_found: game '{id}' does not exist"))?;
        let snapshot = resync_snapshot(game);
        let replay = replay_and_verify(game).ok();
        let (verified, replay_hash) = match &replay {
            Some((fresh, ok)) => (*ok, Some(state_hash(fresh))),
            None => (false, None),
        };
        Ok(json!({
            "game": snapshot,
            "state_hash": state_hash(game),
            "replay_verified": verified,
            "replay_hash": replay_hash,
            "replay_supported": !matches!(game.setup, Setup::Custom)
        }))
    })())
}

async fn http_game_clock(State(state): State<AppState>, AxPath(id): AxPath<String>, body: String) -> Response {
    api_response_400((|| {
        let doc = if body.trim().is_empty() { json!({}) } else { parse_body(&body)? };
        let mut s = state.store.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let game = s
            .games
            .get_mut(&id)
            .ok_or_else(|| anyhow!("not_found: game '{id}' does not exist"))?;
        if game.clock.is_none() {
            let base = doc["base_ms"].as_i64().unwrap_or(1_800_000);
            let inc = doc["increment_ms"].as_i64().unwrap_or(0);
            let tournament = doc["tournament"].as_bool().unwrap_or(false);
            let limit = doc["round_limit_ms"].as_i64();
            let clock = ChessClock::new(game.players.len(), base, inc, tournament, limit)?;
            game.clock = Some(clock);
        }
        let active = doc["active"].as_u64().map(|v| v as usize).unwrap_or(game.active);
        let elapsed = doc["elapsed_ms"].as_i64().unwrap_or(0);
        let cert = game.clock.as_mut().unwrap().tick(active, elapsed);
        let clock_json = serde_json::to_value(&*game.clock.as_ref().unwrap())?;
        if let Some(c) = &cert {
            if game.game_over.is_none() {
                game.game_over = Some(GameOver { loser: c.loser, winner: c.winner, reason: "clock expired".into() });
            }
        }
        Ok(json!({"clock": clock_json, "certificate": cert}))
    })())
}

async fn http_game_mana_plan(State(state): State<AppState>, AxPath(id): AxPath<String>, body: String) -> Response {
    api_response_400((|| {
        let doc = parse_body(&body)?;
        let mut s = state.store.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let game = s
            .games
            .get_mut(&id)
            .ok_or_else(|| anyhow!("not_found: game '{id}' does not exist"))?;
        let player = doc["player"].as_u64().map(|v| v as usize).unwrap_or(game.priority);
        let cost = doc["cost"]
            .as_str()
            .ok_or_else(|| anyhow!("bad_request: requires cost"))?;
        let x = doc["x"].as_u64().map(|v| v as u32);
        let req: ManaPlanReq = serde_json::from_value(json!({
            "require": doc.get("require").cloned().unwrap_or_else(|| json!([])),
            "exclude": doc.get("exclude").cloned().unwrap_or_else(|| json!([])),
            "prefer": doc.get("prefer").cloned().unwrap_or_else(|| json!([])),
            "pay_life": doc.get("pay_life").cloned().unwrap_or(json!(true))
        }))
        .map_err(|e| anyhow!("bad_request: {e}"))?;
        let plan = plan_mana(game, player, cost, x, &req)?;
        let mut executed = false;
        if doc["execute"].as_bool().unwrap_or(false) && plan.ok {
            execute_mana_plan(game, player, &plan)?;
            executed = true;
        }
        let snapshot = resync_snapshot(game);
        if executed {
            let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
            save_game(&conn, game)?;
        }
        Ok(json!({"plan": plan, "executed": executed, "game": snapshot}))
    })())
}

async fn http_game_mana_undo(State(state): State<AppState>, AxPath(id): AxPath<String>) -> Response {
    api_response_400((|| {
        let mut s = state.store.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let game = s
            .games
            .get_mut(&id)
            .ok_or_else(|| anyhow!("not_found: game '{id}' does not exist"))?;
        undo_mana_taps(game)?;
        let snapshot = resync_snapshot(game);
        let tapped = game.battlefield.iter().filter(|p| p.tapped).count();
        let pool_total: i64 = game.players.iter().map(|p| p.pool.total() as i64).sum();
        Ok(json!({"undone": true, "tapped": tapped, "pool_total": pool_total, "game": snapshot}))
    })())
}

async fn http_wasm_info() -> Response {
    api_response(Ok(json!({
        "exports": WASM_EXPORTS,
        "ops": ["version", "compile_oracle", "compile_card", "deck_parse", "legality", "new_game", "legal_actions", "apply_action", "verify"],
        "target": "wasm32-unknown-unknown (rlib+cdylib, no Node runtime)",
        "js_api": "ironsmith_api.call(op, payloadJson) -> JSON"
    })))
}

async fn http_wasm_call(body: String) -> Response {
    api_response_400((|| {
        let doc = parse_body(&body)?;
        let op = doc["op"].as_str().ok_or_else(|| anyhow!("bad_request: requires op"))?;
        let payload = match doc.get("payload") {
            Some(Value::String(s)) => s.clone(),
            Some(other) => other.to_string(),
            None => "{}".to_string(),
        };
        let raw = wasm_dispatch(op, &payload);
        let v: Value = serde_json::from_str(&raw).unwrap_or(Value::String(raw));
        if let Some(err) = v.get("error").and_then(Value::as_str) {
            if err.starts_with("not_found") {
                bail!("not_found: {err}");
            }
            bail!("bad_request: {err}");
        }
        Ok(v)
    })())
}

async fn http_help() -> Response {
    api_response(Ok(json!({
        "port": PORT_ID,
        "version": APP_VERSION,
        "shortcuts": KEYBOARD_SHORTCUTS.iter().map(|(k, d)| json!({"keys": k, "action": d})).collect::<Vec<_>>(),
        "phases": Phase::track().iter().map(|p| json!({"phase": p.name(), "explain": p.explain()})).collect::<Vec<_>>(),
        "formats": lib::FORMATS,
        "settings_keys": SETTINGS_KEYS,
        "attribution": ATTRIBUTION
    })))
}

async fn http_settings(State(state): State<AppState>) -> Response {
    api_response((|| {
        let s = state.store.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        Ok(json!({"settings": s.settings, "keys": SETTINGS_KEYS}))
    })())
}

async fn http_settings_set(State(state): State<AppState>, body: String) -> Response {
    api_response_400((|| {
        let doc = parse_body(&body)?;
        let key = doc["key"].as_str().ok_or_else(|| anyhow!("bad_request: requires key and value"))?;
        if !SETTINGS_KEYS.contains(&key) {
            bail!("bad_request: unknown setting '{key}' (allowed: {})", SETTINGS_KEYS.join(", "));
        }
        let value = doc.get("value").cloned().ok_or_else(|| anyhow!("bad_request: requires key and value"))?;
        {
            let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
            save_setting(&conn, key, &value)?;
        }
        let mut s = state.store.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        s.settings.insert(key.to_string(), value.clone());
        Ok(json!({"updated": true, "key": key, "value": value}))
    })())
}

// ---------------------------- lobbies --------------------------------------

async fn http_lobbies_list(State(state): State<AppState>, AxQuery(q): AxQuery<HashMap<String, String>>) -> Response {
    api_response((|| {
        let s = state.store.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let lobbies = s.lobbies.list_public(q.get("format").map(|f| f.as_str()));
        Ok(json!({
            "count": lobbies.len(),
            "lobbies": lobbies.iter().map(|l| json!({
                "code": l.code, "host": l.host, "format": l.format, "state": l.state,
                "players": l.players.iter().map(|p| json!({"name": p.name, "seat": p.seat, "ready": p.ready})).collect::<Vec<_>>(),
                "max_players": MAX_PLAYERS, "hide_ip": l.hide_ip, "invite": s.lobbies.invite_link(&l.code).ok()
            })).collect::<Vec<_>>()
        }))
    })())
}

async fn http_lobby_get(State(state): State<AppState>, AxPath(code): AxPath<String>) -> Response {
    api_response((|| {
        let s = state.store.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let l = s.lobbies.get(&code)?;
        Ok(json!({"lobby": l, "invite": s.lobbies.invite_link(&code)?}))
    })())
}

async fn http_lobby_create(State(state): State<AppState>, body: String) -> Response {
    api_response_400((|| {
        let doc = if body.trim().is_empty() { json!({}) } else { parse_body(&body)? };
        let host = doc["host"].as_str().ok_or_else(|| anyhow!("bad_request: requires host"))?;
        let format = doc["format"].as_str().unwrap_or("standard");
        let public = doc["public"].as_bool().unwrap_or(true);
        let hide_ip = doc["hide_ip"].as_bool().unwrap_or(true);
        let mut s = state.store.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let lobby = s.lobbies.create(host, format, public, hide_ip)?;
        let invite = s.lobbies.invite_link(&lobby.code)?;
        Ok(json!({"created": true, "lobby": lobby, "invite": invite}))
    })())
}

#[derive(Deserialize)]
struct NameBody {
    #[serde(default)]
    name: String,
    #[serde(default)]
    ready: Option<bool>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    at: Option<i64>,
    #[serde(default)]
    identity: Option<String>,
    #[serde(default)]
    paused: Option<bool>,
}

async fn http_lobby_join(State(state): State<AppState>, AxPath(code): AxPath<String>, body: String) -> Response {
    api_response_400((|| {
        let doc: NameBody = serde_json::from_str(&body).map_err(|e| anyhow!("bad_request: {e}"))?;
        let mut s = state.store.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let lobby = s.lobbies.join(&code, &doc.name)?;
        Ok(json!({"lobby": lobby}))
    })())
}

async fn http_lobby_ready(State(state): State<AppState>, AxPath(code): AxPath<String>, body: String) -> Response {
    api_response_400((|| {
        let doc: NameBody = serde_json::from_str(&body).map_err(|e| anyhow!("bad_request: {e}"))?;
        let mut s = state.store.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let lobby = s.lobbies.set_ready(&code, &doc.name, doc.ready.unwrap_or(true))?;
        Ok(json!({"lobby": lobby}))
    })())
}

async fn http_lobby_start(State(state): State<AppState>, AxPath(code): AxPath<String>, body: String) -> Response {
    api_response_400((|| {
        let doc: NameBody = serde_json::from_str(&body).map_err(|e| anyhow!("bad_request: {e}"))?;
        let mut s = state.store.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let lobby = s.lobbies.start(&code, &doc.name)?;
        Ok(json!({"lobby": lobby}))
    })())
}

async fn http_lobby_rematch(State(state): State<AppState>, AxPath(code): AxPath<String>, body: String) -> Response {
    api_response_400((|| {
        let doc: NameBody = serde_json::from_str(&body).map_err(|e| anyhow!("bad_request: {e}"))?;
        let mut s = state.store.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let lobby = s.lobbies.rematch(&code, &doc.name)?;
        Ok(json!({"lobby": lobby}))
    })())
}

async fn http_lobby_chat(State(state): State<AppState>, AxPath(code): AxPath<String>, body: String) -> Response {
    api_response_400((|| {
        let doc: NameBody = serde_json::from_str(&body).map_err(|e| anyhow!("bad_request: {e}"))?;
        let text = doc.text.unwrap_or_default();
        let mut s = state.store.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let msg = s.lobbies.chat(&code, &doc.name, &text)?;
        if let Ok(conn) = state.db.lock() {
            let _ = conn.execute(
                "INSERT INTO lobby_chat(lobby_code, sender, text) VALUES (?1, ?2, ?3)",
                rusqlite::params![code, msg.sender, msg.text],
            );
        }
        Ok(json!({"message": msg}))
    })())
}

async fn http_lobby_disconnect(State(state): State<AppState>, AxPath(code): AxPath<String>, body: String) -> Response {
    api_response_400((|| {
        let doc: NameBody = serde_json::from_str(&body).map_err(|e| anyhow!("bad_request: {e}"))?;
        let mut s = state.store.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let at = doc.at.unwrap_or_else(lib::now_ms);
        let lobby = s.lobbies.disconnect(&code, &doc.name, at)?;
        Ok(json!({"lobby": lobby}))
    })())
}

async fn http_lobby_reconnect(State(state): State<AppState>, AxPath(code): AxPath<String>, body: String) -> Response {
    api_response_400((|| {
        let doc: NameBody = serde_json::from_str(&body).map_err(|e| anyhow!("bad_request: {e}"))?;
        let identity = doc.identity.ok_or_else(|| anyhow!("bad_request: requires identity"))?;
        let mut s = state.store.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let lobby = s.lobbies.reconnect(&code, &identity)?;
        Ok(json!({"lobby": lobby}))
    })())
}

async fn http_lobby_pause(State(state): State<AppState>, AxPath(code): AxPath<String>, body: String) -> Response {
    api_response_400((|| {
        let doc: NameBody = serde_json::from_str(&body).map_err(|e| anyhow!("bad_request: {e}"))?;
        let mut s = state.store.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let lobby = s.lobbies.set_paused(&code, &doc.name, doc.paused.unwrap_or(true))?;
        Ok(json!({"lobby": lobby}))
    })())
}

async fn http_lobby_tick(State(state): State<AppState>, AxPath(code): AxPath<String>, body: String) -> Response {
    api_response_400((|| {
        let doc = if body.trim().is_empty() { json!({}) } else { parse_body(&body)? };
        let now = doc["now"].as_i64().unwrap_or_else(lib::now_ms);
        let mut s = state.store.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let (lobby, forfeited) = s.lobbies.tick_grace(&code, now)?;
        if let Ok(conn) = state.db.lock() {
            let _ = conn.execute(
                "INSERT INTO lobbies(code, host, format, public, hide_ip, state, paused, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(code) DO UPDATE SET state = excluded.state, paused = excluded.paused",
                rusqlite::params![lobby.code, lobby.host, lobby.format, lobby.public as i64, lobby.hide_ip as i64, lobby.state, lobby.paused as i64, lobby.created_at],
            );
            for p in &lobby.players {
                let _ = conn.execute(
                    "INSERT OR REPLACE INTO lobby_players(lobby_code, name, seat, identity, ready, disconnected_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    rusqlite::params![
                        lobby.code,
                        p.name,
                        p.seat as i64,
                        p.identity,
                        p.ready as i64,
                        p.disconnected_at.map(|v| v.to_string())
                    ],
                );
            }
        }
        Ok(json!({"lobby": lobby, "forfeited": forfeited}))
    })())
}

async fn http_lobby_relay(State(state): State<AppState>, AxPath(code): AxPath<String>, body: String) -> Response {
    api_response_400((|| {
        let raw: Value = parse_body(&body)?;
        let name = raw["name"].as_str().ok_or_else(|| anyhow!("bad_request: relay send requires name"))?;
        let mut s = state.store.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let message = s.lobbies.relay_send(&code, name, raw["payload"].clone())?;
        Ok(json!({"message": message}))
    })())
}

async fn http_lobby_relay_poll(
    State(state): State<AppState>,
    AxPath(code): AxPath<String>,
    AxQuery(q): AxQuery<HashMap<String, String>>,
) -> Response {
    api_response((|| {
        let since = q.get("since").and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
        let s = state.store.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let messages = s.lobbies.relay_poll(&code, since);
        Ok(json!({"lobby": code, "since": since, "count": messages.len(), "messages": messages}))
    })())
}

async fn http_export(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        export_state(&conn)
    })())
}

async fn http_import_state(State(state): State<AppState>, body: String) -> Response {
    api_response_400((|| {
        let result = {
            let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
            import_state_document(&conn, &body, "http:import")?
        };
        let (games, settings) = {
            let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
            (load_games(&conn)?, load_settings(&conn))
        };
        let mut s = state.store.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        for g in games {
            s.games.insert(g.id.clone(), g);
        }
        s.settings = settings;
        Ok(result)
    })())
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
        .route("/assets/{*path}", get(http_asset))
        .route("/api/status", get(http_status))
        .route("/api/cards", get(http_cards))
        .route("/api/cards/custom", post(http_custom_card))
        .route("/api/cards/{name}", get(http_card))
        .route("/api/compile", post(http_compile))
        .route("/api/decks/catalogue", get(http_catalogue))
        .route("/api/decks/parse", post(http_deck_parse))
        .route("/api/decks/legality", post(http_legality))
        .route("/api/puzzles", get(http_puzzles))
        .route("/api/puzzles/shared", post(http_puzzle_from_link))
        .route("/api/puzzles/share", post(http_puzzle_share))
        .route("/api/puzzles/{id}", get(http_puzzle))
        .route("/api/puzzles/{id}/load", post(http_puzzle_load))
        .route("/api/games", get(http_games_list).post(http_game_create))
        .route("/api/games/{id}", get(http_game_get))
        .route("/api/games/{id}/legal", get(http_game_legal))
        .route("/api/games/{id}/action", post(http_game_action))
        .route("/api/games/{id}/auto-pass", post(http_game_auto_pass))
        .route("/api/games/{id}/layers/{perm}", get(http_game_layers))
        .route("/api/games/{id}/resync", get(http_game_resync))
        .route("/api/games/{id}/clock", post(http_game_clock))
        .route("/api/games/{id}/mana-plan", post(http_game_mana_plan))
        .route("/api/games/{id}/mana-undo", post(http_game_mana_undo))
        .route("/api/wasm", get(http_wasm_info))
        .route("/api/wasm/call", post(http_wasm_call))
        .route("/api/help", get(http_help))
        .route("/api/settings", get(http_settings))
        .route("/api/settings/set", post(http_settings_set))
        .route("/api/lobbies", get(http_lobbies_list).post(http_lobby_create))
        .route("/api/lobbies/{code}", get(http_lobby_get))
        .route("/api/lobbies/{code}/join", post(http_lobby_join))
        .route("/api/lobbies/{code}/ready", post(http_lobby_ready))
        .route("/api/lobbies/{code}/start", post(http_lobby_start))
        .route("/api/lobbies/{code}/rematch", post(http_lobby_rematch))
        .route("/api/lobbies/{code}/chat", post(http_lobby_chat))
        .route("/api/lobbies/{code}/disconnect", post(http_lobby_disconnect))
        .route("/api/lobbies/{code}/reconnect", post(http_lobby_reconnect))
        .route("/api/lobbies/{code}/pause", post(http_lobby_pause))
        .route("/api/lobbies/{code}/tick", post(http_lobby_tick))
        .route(
            "/api/lobbies/{code}/relay",
            get(http_lobby_relay_poll).post(http_lobby_relay),
        )
        .route("/api/export", get(http_export))
        .route("/api/import", post(http_import_state))
        .fallback(http_fallback)
        .with_state(state)
}

async fn serve(addr: String, conn: Connection, data_dir: PathBuf, store: RuntimeStore) -> Result<()> {
    let state = AppState {
        db: Arc::new(Mutex::new(conn)),
        store: Arc::new(Mutex::new(store)),
    };
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .with_context(|| format!("bind {addr}"))?;
    eprintln!("{PORT_ID} listening on http://{addr} (data: {})", data_dir.display());
    axum::serve(listener, build_router(state)).await?;
    Ok(())
}

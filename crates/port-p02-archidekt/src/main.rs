//! P02 — clean-room Archidekt-compatible local deck editor port.
//!
//! All card data comes from the embedded clean-room fixture or user imports;
//! this binary never fetches archidekt.com and copies no upstream code/data.

use anyhow::{Context, Result};
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Parser as ClapParser, Subcommand};
use port_core::{health_payload, open_db, record_provenance, resolve_data_dir, sha256_hex};
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const PORT_ID: &str = "p02-archidekt";
const MIGRATION: (&str, &str) = ("0001_init", include_str!("../migrations/0001_init.sql"));
const FIXTURE_CARDS: &str = include_str!("../fixtures/cards.jsonl");
const UI_HTML: &str = include_str!("../assets/ui.html");
const BOARDS: [&str; 5] = ["main", "side", "maybeboard", "considering", "command"];
const VENDORS: [&str; 4] = ["tcgplayer", "cardmarket", "mtgo", "cardkingdom"];
const EXPORT_SCHEMA: &str = "archidekt-port-deck-v1";

type Db = Arc<Mutex<Connection>>;
type ApiError = (StatusCode, Json<Value>);
type ApiResult<T> = Result<T, ApiError>;

#[derive(Clone)]
struct AppState {
    db: Db,
    allow_network: bool,
}

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

#[derive(ClapParser)]
#[command(
    name = "port-p02-archidekt",
    version,
    about = "Local clean-room Archidekt-compatible deck editor"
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
    #[arg(long, global = true)]
    allow_network: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    Serve {
        #[arg(long, default_value = "127.0.0.1:18102")]
        addr: String,
    },
    Register {
        username: String,
        password: String,
        #[arg(long)]
        display_name: Option<String>,
    },
    Login {
        username: String,
        password: String,
    },
    Logout {
        token: String,
    },
    Profile {
        username: String,
    },
    Settings {
        username: String,
        #[arg(long)]
        token: Option<String>,
        #[arg(long)]
        display_name: Option<String>,
        #[arg(long)]
        bio: Option<String>,
        #[arg(long)]
        comment_notifications: Option<bool>,
        #[arg(long)]
        fork_notifications: Option<bool>,
    },
    DeckCreate {
        owner: String,
        name: String,
        #[arg(long, default_value = "casual")]
        format: String,
        #[arg(long, default_value = "public")]
        visibility: String,
        #[arg(long, default_value = "")]
        folder: String,
        #[arg(long)]
        description: Option<String>,
        #[arg(long)]
        tags: Option<String>,
    },
    DeckList {
        #[arg(long)]
        owner: Option<String>,
        #[arg(long)]
        q: Option<String>,
        #[arg(long)]
        folder: Option<String>,
        #[arg(long)]
        tag: Option<String>,
        #[arg(long)]
        public_only: bool,
        #[arg(long)]
        token: Option<String>,
    },
    DeckGet {
        deck: i64,
        #[arg(long)]
        collection: Option<i64>,
        #[arg(long)]
        token: Option<String>,
    },
    DeckUpdate {
        deck: i64,
        #[arg(long)]
        owner: Option<String>,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        description: Option<String>,
        #[arg(long)]
        visibility: Option<String>,
        #[arg(long)]
        format: Option<String>,
        #[arg(long)]
        folder: Option<String>,
        #[arg(long)]
        tags: Option<String>,
        #[arg(long)]
        token: Option<String>,
    },
    CardAdd {
        deck: i64,
        name: String,
        #[arg(long, default_value_t = 1)]
        qty: i64,
        #[arg(long, default_value = "main")]
        board: String,
        #[arg(long, default_value = "")]
        category: String,
        #[arg(long)]
        tags: Option<String>,
        #[arg(long, default_value = "")]
        note: String,
        #[arg(long, default_value = "nonfoil")]
        finish: String,
        #[arg(long, default_value = "near_mint")]
        condition: String,
        #[arg(long)]
        owner: Option<String>,
        #[arg(long)]
        token: Option<String>,
    },
    CardRemove {
        deck: i64,
        name: String,
        #[arg(long)]
        board: Option<String>,
        #[arg(long)]
        owner: Option<String>,
        #[arg(long)]
        token: Option<String>,
    },
    CardMove {
        deck: i64,
        name: String,
        #[arg(long)]
        from_board: String,
        #[arg(long)]
        to_board: String,
        #[arg(long)]
        category: Option<String>,
        #[arg(long)]
        owner: Option<String>,
        #[arg(long)]
        token: Option<String>,
    },
    CategoryRuleAdd {
        deck: i64,
        category: String,
        #[arg(long, default_value = "any")]
        operator: String,
        #[arg(long, default_value = "tag")]
        field: String,
        #[arg(long)]
        values: String,
        #[arg(long, default_value = "")]
        color: String,
        #[arg(long)]
        owner: Option<String>,
        #[arg(long)]
        token: Option<String>,
    },
    CategoryRules {
        deck: i64,
    },
    CategoryApply {
        deck: i64,
        #[arg(long)]
        owner: Option<String>,
        #[arg(long)]
        token: Option<String>,
    },
    Stats {
        deck: i64,
    },
    Legality {
        deck: i64,
        format: String,
    },
    Playtest {
        deck: i64,
        #[arg(long, default_value_t = 42)]
        seed: u64,
        #[arg(long, default_value_t = 7)]
        hand_size: usize,
    },
    Goldfish {
        deck: i64,
        #[arg(long, default_value_t = 42)]
        seed: u64,
        #[arg(long, default_value_t = 5)]
        turns: u32,
    },
    Versions {
        deck: i64,
    },
    VersionRestore {
        deck: i64,
        version: i64,
        #[arg(long)]
        owner: Option<String>,
    },
    Compare {
        deck: i64,
        other: i64,
    },
    Diff {
        deck: i64,
        from: i64,
        to: i64,
    },
    Share {
        deck: i64,
        #[arg(long)]
        owner: Option<String>,
    },
    ShareGet {
        token: String,
    },
    Comment {
        deck: i64,
        user: String,
        body: String,
    },
    Like {
        deck: i64,
        user: String,
        #[arg(long)]
        unlike: bool,
    },
    Fork {
        deck: i64,
        new_owner: String,
        #[arg(long)]
        name: Option<String>,
    },
    CollectionCreate {
        owner: String,
        name: String,
    },
    CollectionAdd {
        collection: i64,
        name: String,
        #[arg(long, default_value_t = 1)]
        qty: i64,
        #[arg(long, default_value = "nonfoil")]
        finish: String,
    },
    CollectionShow {
        collection: i64,
    },
    CollectionImport {
        collection: i64,
        file: PathBuf,
    },
    ImportDeck {
        owner: String,
        file: PathBuf,
        #[arg(long)]
        name: Option<String>,
    },
    ExportDeck {
        deck: i64,
        file: PathBuf,
        #[arg(long, default_value = "json")]
        format: String,
    },
    ImportUrl {
        owner: String,
        url: String,
        permission: bool,
        #[arg(long)]
        name: Option<String>,
    },
    Notifications {
        user: String,
        #[arg(long)]
        token: Option<String>,
    },
    Activity {
        #[arg(long)]
        user: Option<String>,
    },
    Folders {
        #[arg(long)]
        owner: Option<String>,
    },
    Cards {
        #[arg(long)]
        q: Option<String>,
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
    seed_cards(&conn, &data_dir)?;
    if let Some(path) = &cli.import {
        import_any_file(&conn, &data_dir, path)?;
    }
    if let Some(path) = &cli.export {
        export_library_file(&conn, path)?;
    }
    let db: Db = Arc::new(Mutex::new(conn));
    let command = cli
        .command
        .unwrap_or(Command::Serve { addr: "127.0.0.1:18102".into() });
    match command {
        Command::Serve { addr } => {
            let state = AppState { db, allow_network: cli.allow_network };
            let app = router(state);
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(async move {
                let listener = tokio::net::TcpListener::bind(&addr).await?;
                eprintln!("port-p02-archidekt listening on http://{addr}");
                axum::serve(listener, app).await?;
                Ok::<(), anyhow::Error>(())
            })?
        }
        other => {
            let conn = db.lock().unwrap();
            let value = run_cli(&conn, &data_dir, other, cli.allow_network)?;
            print_json(&value);
        }
    }
    Ok(())
}

fn print_json(value: &Value) {
    println!("{}", serde_json::to_string_pretty(value).unwrap_or_else(|_| "null".into()));
}

fn run_cli(conn: &Connection, data_dir: &Path, cmd: Command, allow_network: bool) -> Result<Value> {
    let value = match cmd {
        Command::Serve { .. } => Value::Null,
        Command::Register { username, password, display_name } => api_anyhow(register(
            conn,
            &json!({"username": username, "password": password, "display_name": display_name}),
        ))?,
        Command::Login { username, password } => {
            api_anyhow(login(conn, &json!({"username": username, "password": password})))?
        }
        Command::Logout { token } => api_anyhow(logout(conn, &json!({"token": token})))?,
        Command::Profile { username } => api_anyhow(profile(conn, &username))?,
        Command::Settings {
            username,
            token,
            display_name,
            bio,
            comment_notifications,
            fork_notifications,
        } => {
            let mut body = json!({"token": token, "display_name": display_name, "bio": bio});
            if let Some(v) = comment_notifications {
                body["settings"] = json!({"comment_notifications": v});
            }
            if let Some(v) = fork_notifications {
                if !body.get("settings").is_some_and(|s| s.is_object()) {
                    body["settings"] = json!({});
                }
                body["settings"]["fork_notifications"] = json!(v);
            }
            api_anyhow(update_settings(conn, &username, &body))?
        }
        Command::DeckCreate {
            owner,
            name,
            format,
            visibility,
            folder,
            description,
            tags,
        } => {
            let mut body = json!({
                "owner": owner, "name": name, "format": format, "visibility": visibility,
                "folder": folder, "description": description.unwrap_or_default()
            });
            if let Some(t) = tags {
                body["tags"] = json!(split_tags(&t));
            }
            api_anyhow(create_deck(conn, &body, None))?
        }
        Command::DeckList { owner, q, folder, tag, public_only, token } => {
            let mut qm = HashMap::new();
            if let Some(v) = owner {
                qm.insert("owner".into(), v);
            }
            if let Some(v) = q {
                qm.insert("q".into(), v);
            }
            if let Some(v) = folder {
                qm.insert("folder".into(), v);
            }
            if let Some(v) = tag {
                qm.insert("tag".into(), v);
            }
            if public_only {
                qm.insert("public_only".into(), "1".into());
            }
            let viewer = token.and_then(|t| session_user_opt(conn, &t).ok().flatten());
            api_anyhow(list_decks(conn, &qm, viewer.as_deref()))?
        }
        Command::DeckGet { deck, collection, token } => {
            let viewer = token.and_then(|t| session_user_opt(conn, &t).ok().flatten());
            api_anyhow(get_deck(conn, deck, collection, viewer.as_deref()))?
        }
        Command::DeckUpdate {
            deck,
            owner,
            name,
            description,
            visibility,
            format,
            folder,
            tags,
            token,
        } => {
            let actor = resolve_cli_actor(conn, owner, token);
            let mut body = json!({});
            if let Some(v) = name {
                body["name"] = json!(v);
            }
            if let Some(v) = description {
                body["description"] = json!(v);
            }
            if let Some(v) = visibility {
                body["visibility"] = json!(v);
            }
            if let Some(v) = format {
                body["format"] = json!(v);
            }
            if let Some(v) = folder {
                body["folder"] = json!(v);
            }
            if let Some(v) = tags {
                body["tags"] = json!(split_tags(&v));
            }
            api_anyhow(update_deck(conn, deck, &body, actor.as_deref()))?
        }
        Command::CardAdd {
            deck,
            name,
            qty,
            board,
            category,
            tags,
            note,
            finish,
            condition,
            owner,
            token,
        } => {
            let actor = resolve_cli_actor(conn, owner, token);
            let mut body = json!({
                "name": name, "qty": qty, "board": board, "category": category, "note": note,
                "finish": finish, "condition": condition
            });
            if let Some(t) = tags {
                body["tags"] = json!(split_tags(&t));
            }
            api_anyhow(add_card(conn, deck, &body, actor.as_deref()))?
        }
        Command::CardRemove { deck, name, board, owner, token } => {
            let actor = resolve_cli_actor(conn, owner, token);
            let mut body = json!({"name": name});
            if let Some(b) = board {
                body["board"] = json!(b);
            }
            api_anyhow(remove_card(conn, deck, &body, actor.as_deref()))?
        }
        Command::CardMove { deck, name, from_board, to_board, category, owner, token } => {
            let actor = resolve_cli_actor(conn, owner, token);
            api_anyhow(move_card(
                conn,
                deck,
                &json!({"name": name, "from_board": from_board, "to_board": to_board, "category": category}),
                actor.as_deref(),
            ))?
        }
        Command::CategoryRuleAdd {
            deck,
            category,
            operator,
            field,
            values,
            color,
            owner,
            token,
        } => {
            let actor = resolve_cli_actor(conn, owner, token);
            api_anyhow(add_category_rule(
                conn,
                deck,
                &json!({"category": category, "operator": operator, "field": field,
                        "values": split_tags(&values), "color": color}),
                actor.as_deref(),
            ))?
        }
        Command::CategoryRules { deck } => api_anyhow(list_category_rules(conn, deck))?,
        Command::CategoryApply { deck, owner, token } => {
            let actor = resolve_cli_actor(conn, owner, token);
            api_anyhow(apply_category_rules(conn, deck, actor.as_deref()))?
        }
        Command::Stats { deck } => api_anyhow(deck_stats(conn, deck))?,
        Command::Legality { deck, format } => api_anyhow(deck_legality(conn, deck, &format))?,
        Command::Playtest { deck, seed, hand_size } => {
            api_anyhow(playtest_start(conn, deck, seed, hand_size))?
        }
        Command::Goldfish { deck, seed, turns } => api_anyhow(goldfish(conn, deck, seed, turns))?,
        Command::Versions { deck } => api_anyhow(version_list(conn, deck))?,
        Command::VersionRestore { deck, version, owner } => {
            api_anyhow(restore_version(conn, deck, version, owner.as_deref()))?
        }
        Command::Compare { deck, other } => api_anyhow(compare_decks(conn, deck, other))?,
        Command::Diff { deck, from, to } => api_anyhow(diff_versions(conn, deck, from, to))?,
        Command::Share { deck, owner } => api_anyhow(share_deck(conn, deck, owner.as_deref()))?,
        Command::ShareGet { token } => api_anyhow(get_share(conn, &token))?,
        Command::Comment { deck, user, body } => {
            api_anyhow(add_comment(conn, deck, &json!({"user": user, "body": body})))?
        }
        Command::Like { deck, user, unlike } => {
            if unlike {
                api_anyhow(unlike_deck(conn, deck, &user))?
            } else {
                api_anyhow(like_deck(conn, deck, &user))?
            }
        }
        Command::Fork { deck, new_owner, name } => {
            api_anyhow(fork_deck(conn, deck, &json!({"new_owner": new_owner, "name": name})))?
        }
        Command::CollectionCreate { owner, name } => {
            api_anyhow(create_collection(conn, &json!({"owner": owner, "name": name})))?
        }
        Command::CollectionAdd { collection, name, qty, finish } => api_anyhow(
            add_collection_card(conn, collection, &json!({"name": name, "qty": qty, "finish": finish})),
        )?,
        Command::CollectionShow { collection } => api_anyhow(show_collection(conn, collection))?,
        Command::CollectionImport { collection, file } => {
            let text = std::fs::read_to_string(&file)?;
            let bytes = text.as_bytes();
            record_provenance(data_dir, &format!("user-file:{}", file.display()), &sha256_hex(bytes), bytes.len())?;
            api_anyhow(import_collection_text(conn, collection, &text))?
        }
        Command::ImportDeck { owner, file, name } => {
            let raw = std::fs::read_to_string(&file)?;
            let bytes = raw.as_bytes();
            record_provenance(data_dir, &format!("user-file:{}", file.display()), &sha256_hex(bytes), bytes.len())?;
            api_anyhow(import_deck_auto(conn, &owner, &raw, name.as_deref()))?
        }
        Command::ExportDeck { deck, file, format } => {
            let (content, schema) = if format.eq_ignore_ascii_case("text") {
                (api_anyhow(export_deck_text(conn, deck))?, "text")
            } else {
                let v = api_anyhow(export_deck(conn, deck))?;
                (serde_json::to_string_pretty(&v)?, EXPORT_SCHEMA)
            };
            std::fs::write(&file, &content)?;
            json!({"exported": file.display().to_string(), "format": schema, "bytes": content.len(),
                   "sha256": sha256_hex(content.as_bytes())})
        }
        Command::ImportUrl { owner, url, permission, name } => api_anyhow(import_url(
            conn,
            data_dir,
            &json!({"owner": owner, "url": url, "permission": permission, "name": name}),
            allow_network,
        ))?,
        Command::Notifications { user, token } => {
            api_anyhow(list_notifications(conn, &user, token.as_deref(), false))?
        }
        Command::Activity { user } => api_anyhow(list_activity(conn, user.as_deref()))?,
        Command::Folders { owner } => api_anyhow(folder_tree_response(conn, owner.as_deref()))?,
        Command::Cards { q } => api_anyhow(cards_search(conn, q.as_deref().unwrap_or("")))?,
    };
    Ok(value)
}

fn resolve_cli_actor(conn: &Connection, owner: Option<String>, token: Option<String>) -> Option<String> {
    if let Some(t) = token {
        if let Ok(Some(u)) = session_user_opt(conn, &t) {
            return Some(u);
        }
    }
    owner
}

fn api_anyhow<T>(result: ApiResult<T>) -> Result<T> {
    result.map_err(|(_, Json(v))| anyhow::anyhow!("{}: {}", v["code"].as_str().unwrap_or("api_error"), v["details"].as_str().unwrap_or("request failed")))
}

// ---------------------------------------------------------------------------
// Errors and small helpers
// ---------------------------------------------------------------------------

fn error_json(status: u16, code: &str, details: &str) -> Value {
    json!({"object": "error", "status": status, "code": code, "details": details})
}

fn bad(details: &str) -> ApiError {
    (StatusCode::BAD_REQUEST, Json(error_json(400, "bad_request", details)))
}

fn forbidden(details: &str) -> ApiError {
    (StatusCode::FORBIDDEN, Json(error_json(403, "forbidden", details)))
}

fn not_found(code: &str, details: &str) -> ApiError {
    (StatusCode::NOT_FOUND, Json(error_json(404, code, details)))
}

fn bad_request_code(code: &str, details: &str) -> ApiError {
    (StatusCode::BAD_REQUEST, Json(error_json(400, code, details)))
}

fn now_nanos() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)
}

fn now_iso() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    format!("unix:{secs}")
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn require_str<'a>(body: &'a Value, key: &str) -> ApiResult<&'a str> {
    body.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| bad(&format!("{key} is required")))
}

fn opt_str<'a>(body: &'a Value, key: &str) -> Option<&'a str> {
    body.get(key).and_then(|v| v.as_str())
}

fn str_list(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        Some(Value::String(s)) => split_tags(s),
        _ => Vec::new(),
    }
}

fn split_tags(s: &str) -> Vec<String> {
    s.split(',')
        .map(|x| x.trim().to_string())
        .filter(|x| !x.is_empty())
        .collect()
}

fn parse_json_list(raw: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(raw).unwrap_or_default()
}

fn parse_json_value(raw: &str, fallback: Value) -> Value {
    serde_json::from_str(raw).unwrap_or(fallback)
}

fn password_hash(password: &str) -> String {
    sha256_hex(format!("archidekt-port:{password}").as_bytes())
}

fn header_token(headers: &HeaderMap) -> Option<String> {
    if let Some(v) = headers.get("x-session-token").and_then(|v| v.to_str().ok()) {
        if !v.trim().is_empty() {
            return Some(v.trim().to_string());
        }
    }
    if let Some(v) = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        let v = v.trim();
        if let Some(rest) = v.strip_prefix("Bearer ").or_else(|| v.strip_prefix("bearer ")) {
            return Some(rest.trim().to_string());
        }
    }
    None
}

fn session_user_opt(conn: &Connection, token: &str) -> Result<Option<String>, rusqlite::Error> {
    conn.query_row(
        "SELECT username FROM sessions WHERE token = ?1",
        [token],
        |r| r.get::<_, String>(0),
    )
    .optional()
}

fn body_token(headers: &HeaderMap, body: &Value) -> Option<String> {
    header_token(headers).or_else(|| body.get("token").and_then(|v| v.as_str()).map(|s| s.to_string()))
}

fn actor_for(conn: &Connection, headers: &HeaderMap, body: &Value, keys: &[&str]) -> Option<String> {
    if let Some(token) = body_token(headers, body) {
        if let Ok(Some(user)) = session_user_opt(conn, &token) {
            return Some(user);
        }
    }
    for key in keys {
        if let Some(v) = body.get(*key).and_then(|v| v.as_str()) {
            if !v.trim().is_empty() {
                return Some(v.trim().to_string());
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Cards and fixture seeding
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct Card {
    id: String,
    name: String,
    mana_cost: String,
    cmc: f64,
    colors: Vec<String>,
    color_identity: Vec<String>,
    type_line: String,
    oracle_text: String,
    rarity: String,
    set_code: String,
    legalities: Value,
    prices: Value,
}

fn card_from_value(v: &Value) -> ApiResult<Card> {
    let id = v.get("id").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
    let name = v.get("name").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
    if id.is_empty() || name.is_empty() {
        return Err(bad_request_code("bad_card", "card payload requires id and name"));
    }
    Ok(Card {
        id,
        name,
        mana_cost: v.get("mana_cost").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        cmc: v.get("cmc").and_then(|x| x.as_f64()).unwrap_or(0.0),
        colors: str_list(v.get("colors")),
        color_identity: str_list(v.get("color_identity")),
        type_line: v.get("type_line").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        oracle_text: v.get("oracle_text").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        rarity: v.get("rarity").and_then(|x| x.as_str()).unwrap_or("common").to_string(),
        set_code: v.get("set").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        legalities: v.get("legalities").cloned().unwrap_or_else(|| json!({})),
        prices: v.get("prices").cloned().unwrap_or_else(|| json!({})),
    })
}

fn upsert_card_value(conn: &Connection, v: &Value) -> ApiResult<Card> {
    let card = card_from_value(v)?;
    let collector = v.get("collector_number").and_then(|x| x.as_str()).unwrap_or("").to_string();
    conn.execute(
        "INSERT INTO cards(id,name,mana_cost,cmc,colors,color_identity,type_line,oracle_text,rarity,set_code,collector_number,legalities,prices,data)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)
         ON CONFLICT(id) DO UPDATE SET name=excluded.name, mana_cost=excluded.mana_cost, cmc=excluded.cmc,
           colors=excluded.colors, color_identity=excluded.color_identity, type_line=excluded.type_line,
           oracle_text=excluded.oracle_text, rarity=excluded.rarity, set_code=excluded.set_code,
           collector_number=excluded.collector_number, legalities=excluded.legalities,
           prices=excluded.prices, data=excluded.data",
        params![
            card.id,
            card.name,
            card.mana_cost,
            card.cmc,
            serde_json::to_string(&card.colors).unwrap(),
            serde_json::to_string(&card.color_identity).unwrap(),
            card.type_line,
            card.oracle_text,
            card.rarity,
            card.set_code,
            collector,
            card.legalities.to_string(),
            card.prices.to_string(),
            v.to_string()
        ],
    )
    .map_err(|e| bad_request_code("card_import_failed", &e.to_string()))?;
    Ok(card)
}

fn seed_cards(conn: &Connection, data_dir: &Path) -> Result<()> {
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0))?;
    if count == 0 {
        let mut imported = 0usize;
        for line in FIXTURE_CARDS.lines().filter(|l| !l.trim().is_empty()) {
            let value: Value = serde_json::from_str(line)?;
            api_anyhow(upsert_card_value(conn, &value))?;
            imported += 1;
        }
        record_provenance(
            data_dir,
            "embedded:fixtures/cards.jsonl",
            &sha256_hex(FIXTURE_CARDS.as_bytes()),
            FIXTURE_CARDS.len(),
        )?;
        conn.execute(
            "INSERT OR REPLACE INTO meta(key,value) VALUES ('fixture_cards', ?1)",
            [imported.to_string()],
        )?;
    }
    Ok(())
}

fn card_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Card> {
    let colors: String = row.get(4)?;
    let identity: String = row.get(5)?;
    let legalities: String = row.get(8)?;
    let prices: String = row.get(9)?;
    Ok(Card {
        id: row.get(0)?,
        name: row.get(1)?,
        mana_cost: row.get(2)?,
        cmc: row.get(3)?,
        colors: parse_json_list(&colors),
        color_identity: parse_json_list(&identity),
        type_line: row.get(6)?,
        oracle_text: row.get(7)?,
        rarity: row.get(11)?,
        set_code: row.get(12)?,
        legalities: parse_json_value(&legalities, json!({})),
        prices: parse_json_value(&prices, json!({})),
    })
}

const CARD_SELECT: &str = "SELECT id,name,mana_cost,cmc,colors,color_identity,type_line,oracle_text,legalities,prices,rarity,set_code,collector_number,data FROM cards";

fn card_columns(row: &rusqlite::Row<'_>) -> rusqlite::Result<(Card, String, String)> {
    let colors: String = row.get(4)?;
    let identity: String = row.get(5)?;
    let legalities: String = row.get(8)?;
    let prices: String = row.get(9)?;
    let card = Card {
        id: row.get(0)?,
        name: row.get(1)?,
        mana_cost: row.get(2)?,
        cmc: row.get(3)?,
        colors: parse_json_list(&colors),
        color_identity: parse_json_list(&identity),
        type_line: row.get(6)?,
        oracle_text: row.get(7)?,
        rarity: row.get(10)?,
        set_code: row.get(11)?,
        legalities: parse_json_value(&legalities, json!({})),
        prices: parse_json_value(&prices, json!({})),
    };
    let collector: String = row.get(12)?;
    let data: String = row.get(13)?;
    Ok((card, collector, data))
}

fn find_card(conn: &Connection, key: &str) -> ApiResult<Card> {
    let trimmed = key.trim();
    if trimmed.is_empty() {
        return Err(bad("card name or id is required"));
    }
    let sql = format!(
        "{CARD_SELECT} WHERE id = ?1 OR lower(name) = lower(?1) ORDER BY CASE WHEN id = ?1 THEN 0 ELSE 1 END LIMIT 1"
    );
    let row = conn
        .query_row(&sql, [trimmed], |r| card_from_row(r))
        .optional()
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    row.ok_or_else(|| not_found("unknown_card", &format!("card '{trimmed}' is not in the local card catalogue")))
}

fn card_price(prices: &Value, finish: &str, vendor: &str) -> Option<f64> {
    let key = match (vendor, finish) {
        ("tcgplayer", "foil") => "usd_foil",
        ("tcgplayer", "etched") => "usd_etched",
        ("tcgplayer", _) => "usd",
        ("cardmarket", "foil") => "eur_foil",
        ("cardmarket", _) => "eur",
        ("mtgo", "foil") => "tix_foil",
        ("mtgo", _) => "tix",
        _ => return None,
    };
    let raw = prices.get(key)?;
    match raw {
        Value::String(s) => s.parse::<f64>().ok(),
        Value::Number(n) => n.as_f64(),
        _ => None,
    }
}

fn card_vendor_prices(prices: &Value, finish: &str) -> Value {
    let mut map = Map::new();
    for vendor in VENDORS {
        map.insert(vendor.to_string(), json!(card_price(prices, finish, vendor)));
    }
    Value::Object(map)
}

fn card_search_json(card: &Card, collector: &str, data: &str) -> Value {
    let mut v = parse_json_value(data, json!({}));
    if !v.is_object() {
        v = json!({});
    }
    v["collector_number"] = json!(collector);
    v["prices"] = card_vendor_prices(&card.prices, "nonfoil");
    v["source"] = json!("embedded-clean-room-fixture");
    v
}

// ---------------------------------------------------------------------------
// Deck metadata, rows, prices, stats
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct DeckMeta {
    id: i64,
    name: String,
    owner: String,
    description: String,
    format: String,
    visibility: String,
    folder: String,
    tags: Vec<String>,
    share_token: Option<String>,
    forked_from: Option<i64>,
    created_at: String,
    updated_at: String,
}

fn deck_meta(conn: &Connection, id: i64) -> ApiResult<DeckMeta> {
    let sql = "SELECT id,name,owner,description,format,visibility,folder,tags,share_token,forked_from,created_at,updated_at FROM decks WHERE id = ?1";
    let meta = conn
        .query_row(sql, [id], |r| {
            let tags: String = r.get(7)?;
            Ok(DeckMeta {
                id: r.get(0)?,
                name: r.get(1)?,
                owner: r.get(2)?,
                description: r.get(3)?,
                format: r.get(4)?,
                visibility: r.get(5)?,
                folder: r.get(6)?,
                tags: parse_json_list(&tags),
                share_token: r.get(8)?,
                forked_from: r.get(9)?,
                created_at: r.get(10)?,
                updated_at: r.get(11)?,
            })
        })
        .optional()
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    meta.ok_or_else(|| not_found("deck_not_found", &format!("deck {id} was not found")))
}

fn audit_actor(_conn: &Connection, meta: &DeckMeta, actor: Option<&str>) -> ApiResult<()> {
    if let Some(a) = actor {
        if a != meta.owner {
            return Err(forbidden("deck owner or matching session token required"));
        }
    }
    Ok(())
}

fn deck_cards_rows(conn: &Connection, deck_id: i64) -> ApiResult<Vec<Value>> {
    let sql = "SELECT dc.id, dc.card_id, c.name, dc.qty, dc.board, dc.category, dc.tags, dc.note,
                      dc.finish, dc.condition, c.mana_cost, c.cmc, c.colors, c.color_identity,
                      c.type_line, c.oracle_text, c.rarity, c.set_code, c.legalities, c.prices
               FROM deck_cards dc JOIN cards c ON c.id = dc.card_id
               WHERE dc.deck_id = ?1
               ORDER BY dc.board, dc.category, c.name, dc.id";
    let mut stmt = conn.prepare(sql).map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let rows = stmt
        .query_map([deck_id], |row| {
            let id: i64 = row.get(0)?;
            let card_id: String = row.get(1)?;
            let name: String = row.get(2)?;
            let qty: i64 = row.get(3)?;
            let board: String = row.get(4)?;
            let category: String = row.get(5)?;
            let tags: String = row.get(6)?;
            let note: String = row.get(7)?;
            let finish: String = row.get(8)?;
            let condition: String = row.get(9)?;
            let mana_cost: String = row.get(10)?;
            let cmc: f64 = row.get(11)?;
            let colors: String = row.get(12)?;
            let identity: String = row.get(13)?;
            let type_line: String = row.get(14)?;
            let oracle_text: String = row.get(15)?;
            let rarity: String = row.get(16)?;
            let set_code: String = row.get(17)?;
            let legalities: String = row.get(18)?;
            let prices: String = row.get(19)?;
            let prices_v = parse_json_value(&prices, json!({}));
            let vendor_prices = card_vendor_prices(&prices_v, &finish);
            Ok(json!({
                "id": id, "card_id": card_id, "name": name, "qty": qty, "board": board,
                "category": category, "tags": parse_json_list(&tags), "note": note,
                "finish": finish, "condition": condition, "mana_cost": mana_cost, "cmc": cmc,
                "colors": parse_json_list(&colors), "color_identity": parse_json_list(&identity),
                "type_line": type_line, "oracle_text": oracle_text, "rarity": rarity,
                "set": set_code, "legalities": parse_json_value(&legalities, json!({})),
                "prices": vendor_prices, "price": vendor_prices["tcgplayer"]
            }))
        })
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| bad_request_code("db_error", &e.to_string()))?);
    }
    Ok(out)
}

fn deck_totals(rows: &[Value]) -> Value {
    let mut out = Map::new();
    for vendor in VENDORS {
        let mut total = 0.0f64;
        let mut missing = 0i64;
        for row in rows {
            if row["board"].as_str() != Some("main") {
                continue;
            }
            let qty = row["qty"].as_i64().unwrap_or(0) as f64;
            match row["prices"][vendor].as_f64() {
                Some(price) => total += price * qty,
                None => missing += 1,
            }
        }
        out.insert(
            vendor.to_string(),
            json!({"currency": match vendor {"tcgplayer"=>"USD","cardmarket"=>"EUR","mtgo"=>"TIX","cardkingdom"=>"USD",_=>"USD"},
                   "total": round2(total), "missing_prices": missing}),
        );
    }
    Value::Object(out)
}

fn card_type_bucket(type_line: &str) -> String {
    let lower = type_line.to_ascii_lowercase();
    for bucket in ["creature", "planeswalker", "instant", "sorcery", "enchantment", "artifact", "battle", "land"] {
        if lower.contains(bucket) {
            return bucket[..1].to_ascii_uppercase() + &bucket[1..];
        }
    }
    "Other".to_string()
}

fn pips_from_mana_cost(mana_cost: &str) -> HashMap<String, i64> {
    let mut pips = HashMap::new();
    let mut chars = mana_cost.chars();
    while let Some(ch) = chars.next() {
        if ch == '{' {
            let mut inside = String::new();
            for c in chars.by_ref() {
                if c == '}' {
                    break;
                }
                inside.push(c);
            }
            for sym in inside.split('/') {
                for c in sym.chars() {
                    if "WUBRG".contains(c) {
                        *pips.entry(c.to_string()).or_insert(0) += 1;
                    }
                }
                if sym.eq_ignore_ascii_case("C") {
                    *pips.entry("C".to_string()).or_insert(0) += 1;
                }
            }
        }
    }
    pips
}

fn deck_stats(conn: &Connection, deck_id: i64) -> ApiResult<Value> {
    deck_meta(conn, deck_id)?;
    let rows = deck_cards_rows(conn, deck_id)?;
    let mut total = 0i64;
    let mut main_count = 0i64;
    let mut land_count = 0i64;
    let mut nonland_count = 0i64;
    let mut cmc_sum = 0.0f64;
    let mut curve: BTreeMap<String, i64> = BTreeMap::new();
    for bin in 0..=7 {
        curve.insert(bin.to_string(), 0);
    }
    let mut types: BTreeMap<String, i64> = BTreeMap::new();
    let mut pips: BTreeMap<String, i64> = BTreeMap::new();
    let mut identity: BTreeMap<String, i64> = BTreeMap::new();
    let mut board_counts: BTreeMap<String, i64> = BTreeMap::new();
    for row in &rows {
        let qty = row["qty"].as_i64().unwrap_or(0);
        let board = row["board"].as_str().unwrap_or("main");
        *board_counts.entry(board.to_string()).or_insert(0) += qty;
        if board != "main" {
            continue;
        }
        total += qty;
        main_count += qty;
        let type_line = row["type_line"].as_str().unwrap_or("");
        let is_land = type_line.to_ascii_lowercase().contains("land");
        *types.entry(card_type_bucket(type_line)).or_insert(0) += qty;
        if is_land {
            land_count += qty;
        } else {
            nonland_count += qty;
            let cmc = row["cmc"].as_f64().unwrap_or(0.0).floor().max(0.0) as i64;
            let bin = cmc.min(7).to_string();
            *curve.entry(bin).or_insert(0) += qty;
            cmc_sum += row["cmc"].as_f64().unwrap_or(0.0) * qty as f64;
        }
        if let Some(mc) = row["mana_cost"].as_str() {
            for (sym, n) in pips_from_mana_cost(mc) {
                *pips.entry(sym).or_insert(0) += n * qty;
            }
        }
        if let Some(arr) = row["color_identity"].as_array() {
            for c in arr.iter().filter_map(|v| v.as_str()) {
                *identity.entry(c.to_string()).or_insert(0) += qty;
            }
        }
    }
    let average_cmc = if nonland_count > 0 { round2(cmc_sum / nonland_count as f64) } else { 0.0 };
    for color in ["W", "U", "B", "R", "G"] {
        pips.entry(color.to_string()).or_insert(0);
    }
    Ok(json!({
        "deck_id": deck_id, "total_cards": total, "mainboard_cards": main_count,
        "land_count": land_count, "nonland_count": nonland_count,
        "average_cmc": average_cmc, "mana_curve": curve, "types": types,
        "pips": pips, "color_identity": identity, "board_counts": board_counts
    }))
}

// ---------------------------------------------------------------------------
// Category rules and conditions
// ---------------------------------------------------------------------------

struct Rule {
    category: String,
    operator: String,
    field: String,
    values: Vec<String>,
    color: String,
}

fn value_matches(card: &Card, row_tags: &[String], field: &str, value: &str) -> bool {
    let v = value.trim().trim_start_matches('#').to_ascii_lowercase();
    if v.is_empty() {
        return false;
    }
    match field {
        "tag" => row_tags.iter().any(|t| t.eq_ignore_ascii_case(&v)),
        "color" => {
            card.color_identity.iter().any(|c| c.eq_ignore_ascii_case(&v))
                || card.colors.iter().any(|c| c.eq_ignore_ascii_case(&v))
        }
        "type" => card.type_line.to_ascii_lowercase().contains(&v),
        "name" => card.name.to_ascii_lowercase().contains(&v),
        "text" => card.oracle_text.to_ascii_lowercase().contains(&v),
        "mana_cost" => card.mana_cost.to_ascii_lowercase().contains(&v),
        _ => false,
    }
}

fn rule_matches(card: &Card, row_tags: &[String], rule: &Rule) -> bool {
    let matches: Vec<bool> = rule
        .values
        .iter()
        .map(|v| value_matches(card, row_tags, &rule.field, v))
        .collect();
    if matches.is_empty() {
        return false;
    }
    match rule.operator.as_str() {
        "any" => matches.iter().any(|m| *m),
        "all" => matches.iter().all(|m| *m),
        "none" => matches.iter().all(|m| !*m),
        _ => false,
    }
}

fn load_rules(conn: &Connection, deck_id: i64) -> ApiResult<Vec<Rule>> {
    let mut stmt = conn
        .prepare("SELECT category, operator, field, values_json, color FROM category_rules WHERE deck_id = ?1 ORDER BY id")
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let rows = stmt
        .query_map([deck_id], |r| {
            let raw: String = r.get(3)?;
            Ok(Rule {
                category: r.get(0)?,
                operator: r.get(1)?,
                field: r.get(2)?,
                values: parse_json_list(&raw),
                color: r.get(4)?,
            })
        })
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| bad_request_code("db_error", &e.to_string()))?);
    }
    Ok(out)
}

fn ensure_category(conn: &Connection, deck_id: i64, category: &str, color: &str) {
    if category.trim().is_empty() {
        return;
    }
    let _ = conn.execute(
        "INSERT INTO deck_categories(deck_id,name,color) VALUES (?1,?2,?3)
         ON CONFLICT(deck_id,name) DO UPDATE SET color = CASE WHEN excluded.color <> '' THEN excluded.color ELSE deck_categories.color END",
        params![deck_id, category.trim(), color],
    );
}

fn apply_rules_internal(conn: &Connection, deck_id: i64) -> ApiResult<i64> {
    let rules = load_rules(conn, deck_id)?;
    if rules.is_empty() {
        return Ok(0);
    }
    struct RowData {
        id: i64,
        card: Card,
        tags: Vec<String>,
        category: String,
    }
    let mut rows = Vec::new();
    {
        let sql = "SELECT dc.id, dc.tags, dc.category, c.id, c.name, c.mana_cost, c.cmc, c.colors,
                          c.color_identity, c.type_line, c.oracle_text, c.rarity, c.set_code, c.legalities, c.prices
                   FROM deck_cards dc JOIN cards c ON c.id = dc.card_id WHERE dc.deck_id = ?1 ORDER BY dc.id";
        let mut stmt = conn.prepare(sql).map_err(|e| bad_request_code("db_error", &e.to_string()))?;
        let mapped = stmt
            .query_map([deck_id], |r| {
                let id: i64 = r.get(0)?;
                let tags: String = r.get(1)?;
                let category: String = r.get(2)?;
                let colors: String = r.get(7)?;
                let identity: String = r.get(8)?;
                let legalities: String = r.get(13)?;
                let prices: String = r.get(14)?;
                let card = Card {
                    id: r.get(3)?,
                    name: r.get(4)?,
                    mana_cost: r.get(5)?,
                    cmc: 0.0, // populated below from the cards table
                    colors: parse_json_list(&colors),
                    color_identity: parse_json_list(&identity),
                    type_line: r.get(9)?,
                    oracle_text: r.get(10)?,
                    rarity: r.get(11)?,
                    set_code: r.get(12)?,
                    legalities: parse_json_value(&legalities, json!({})),
                    prices: parse_json_value(&prices, json!({})),
                };
                Ok((id, tags, category, card))
            })
            .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
        for row in mapped {
            let (id, tags, category, mut card) = row.map_err(|e| bad_request_code("db_error", &e.to_string()))?;
            // Fix cmc + mana_cost via a dedicated query to keep column indices obvious.
            let (mana_cost, cmc): (String, f64) = conn
                .query_row("SELECT mana_cost, cmc FROM cards WHERE id = ?1", [&card.id], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap_or((String::new(), 0.0));
            card.mana_cost = mana_cost;
            card.cmc = cmc;
            rows.push(RowData { id, card, tags: parse_json_list(&tags), category });
        }
    }
    let mut matched = 0i64;
    for row in rows {
        let mut chosen: Option<&Rule> = None;
        for rule in &rules {
            if rule_matches(&row.card, &row.tags, rule) {
                chosen = Some(rule);
                break;
            }
        }
        if let Some(rule) = chosen {
            if row.category != rule.category {
                conn.execute("UPDATE deck_cards SET category = ?1 WHERE id = ?2", params![rule.category, row.id])
                    .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
            }
            ensure_category(conn, deck_id, &rule.category, &rule.color);
            matched += 1;
        }
    }
    Ok(matched)
}

fn rule_json(id: i64, category: &str, operator: &str, field: &str, values: &[String], color: &str, created_at: &str) -> Value {
    json!({"id": id, "category": category, "operator": operator, "field": field, "values": values, "color": color, "created_at": created_at})
}

fn list_category_rules(conn: &Connection, deck_id: i64) -> ApiResult<Value> {
    deck_meta(conn, deck_id)?;
    let mut stmt = conn
        .prepare("SELECT id,category,operator,field,values_json,color,created_at FROM category_rules WHERE deck_id = ?1 ORDER BY id")
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let rows = stmt
        .query_map([deck_id], |r| {
            let values: String = r.get(4)?;
            let created_at: String = r.get(6)?;
            Ok(rule_json(r.get(0)?, &r.get::<_, String>(1)?, &r.get::<_, String>(2)?, &r.get::<_, String>(3)?, &parse_json_list(&values), &r.get::<_, String>(5)?, &created_at))
        })
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let mut rules = Vec::new();
    for row in rows {
        rules.push(row.map_err(|e| bad_request_code("db_error", &e.to_string()))?);
    }
    Ok(json!({"deck_id": deck_id, "rules": rules}))
}

fn add_category_rule(conn: &Connection, deck_id: i64, body: &Value, actor: Option<&str>) -> ApiResult<Value> {
    let meta = deck_meta(conn, deck_id)?;
    audit_actor(conn, &meta, actor)?;
    let category = require_str(body, "category")?.to_string();
    let operator = body.get("operator").and_then(|v| v.as_str()).unwrap_or("any").to_string();
    if !["any", "all", "none"].contains(&operator.as_str()) {
        return Err(bad_request_code("bad_operator", "operator must be any, all or none"));
    }
    let field = body.get("field").and_then(|v| v.as_str()).unwrap_or("tag").to_string();
    if !["tag", "type", "name", "color", "text", "mana_cost"].contains(&field.as_str()) {
        return Err(bad_request_code("bad_field", "field must be tag, type, name, color, text or mana_cost"));
    }
    let values = str_list(body.get("values"));
    if values.is_empty() {
        return Err(bad("values must contain at least one condition value"));
    }
    let color = body.get("color").and_then(|v| v.as_str()).unwrap_or("").to_string();
    conn.execute(
        "INSERT INTO category_rules(deck_id,category,operator,field,values_json,color) VALUES (?1,?2,?3,?4,?5,?6)",
        params![deck_id, category, operator, field, serde_json::to_string(&values).unwrap(), color],
    )
    .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let id = conn.last_insert_rowid();
    ensure_category(conn, deck_id, &category, &color);
    save_version(conn, deck_id, "category_rule_added", actor.unwrap_or(&meta.owner))?;
    let created: String = conn
        .query_row("SELECT created_at FROM category_rules WHERE id = ?1", [id], |r| r.get(0))
        .unwrap_or_default();
    Ok(rule_json(id, &category, &operator, &field, &values, &color, &created))
}

fn apply_category_rules(conn: &Connection, deck_id: i64, actor: Option<&str>) -> ApiResult<Value> {
    let meta = deck_meta(conn, deck_id)?;
    audit_actor(conn, &meta, actor)?;
    let matched = apply_rules_internal(conn, deck_id)?;
    save_version(conn, deck_id, "categories_applied", actor.unwrap_or(&meta.owner))?;
    let rows = deck_cards_rows(conn, deck_id)?;
    let cats = categories_summary(conn, deck_id, &rows)?;
    Ok(json!({"deck_id": deck_id, "matched": matched, "categories": cats}))
}

fn categories_summary(conn: &Connection, deck_id: i64, rows: &[Value]) -> ApiResult<Vec<Value>> {
    let mut colors: HashMap<String, String> = HashMap::new();
    {
        let mut stmt = conn
            .prepare("SELECT name,color FROM deck_categories WHERE deck_id = ?1")
            .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
        let mapped = stmt
            .query_map([deck_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
        for item in mapped {
            let (name, color) = item.map_err(|e| bad_request_code("db_error", &e.to_string()))?;
            colors.insert(name, color);
        }
    }
    let mut counts: BTreeMap<String, (i64, String)> = BTreeMap::new();
    for row in rows {
        let category = row["category"].as_str().unwrap_or("").to_string();
        if category.is_empty() {
            continue;
        }
        let qty = row["qty"].as_i64().unwrap_or(0);
        let color = colors.get(&category).cloned().unwrap_or_default();
        let entry = counts.entry(category).or_insert((0, color.clone()));
        entry.0 += qty;
    }
    let mut out = Vec::new();
    for (name, (count, color)) in counts {
        out.push(json!({"name": name, "color": color, "card_count": count}));
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Versions, snapshots, diff, compare
// ---------------------------------------------------------------------------

fn deck_snapshot_json(conn: &Connection, deck_id: i64) -> ApiResult<Value> {
    let meta = deck_meta(conn, deck_id)?;
    let rows = deck_cards_rows(conn, deck_id)?;
    let cards: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "name": r["name"], "qty": r["qty"], "board": r["board"],
                "category": r["category"], "tags": r["tags"], "note": r["note"],
                "finish": r["finish"], "condition": r["condition"]
            })
        })
        .collect();
    let rules = list_category_rules(conn, deck_id)?["rules"].clone();
    let cats = categories_summary(conn, deck_id, &rows)?;
    Ok(json!({
        "deck": {
            "name": meta.name, "owner": meta.owner, "description": meta.description,
            "format": meta.format, "visibility": meta.visibility, "folder": meta.folder,
            "tags": meta.tags
        },
        "cards": cards,
        "categories": cats,
        "category_rules": rules
    }))
}

fn save_version(conn: &Connection, deck_id: i64, label: &str, author: &str) -> ApiResult<i64> {
    let snapshot = deck_snapshot_json(conn, deck_id)?;
    let version: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(version), 0) + 1 FROM deck_versions WHERE deck_id = ?1",
            [deck_id],
            |r| r.get(0),
        )
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    conn.execute(
        "INSERT INTO deck_versions(deck_id,version,label,snapshot,author) VALUES (?1,?2,?3,?4,?5)",
        params![deck_id, version, label, snapshot.to_string(), author],
    )
    .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let _ = conn.execute("UPDATE decks SET updated_at = datetime('now') WHERE id = ?1", [deck_id]);
    Ok(version)
}

fn version_list(conn: &Connection, deck_id: i64) -> ApiResult<Value> {
    deck_meta(conn, deck_id)?;
    let mut stmt = conn
        .prepare("SELECT version,label,author,created_at,snapshot FROM deck_versions WHERE deck_id = ?1 ORDER BY version")
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let rows = stmt
        .query_map([deck_id], |r| {
            let snapshot: String = r.get(4)?;
            let snap = parse_json_value(&snapshot, json!({}));
            let card_count = snap["cards"].as_array().map(|a| a.len()).unwrap_or(0);
            Ok(json!({
                "version": r.get::<_, i64>(0)?, "label": r.get::<_, String>(1)?,
                "author": r.get::<_, String>(2)?, "created_at": r.get::<_, String>(3)?,
                "card_rows": card_count
            }))
        })
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let mut versions = Vec::new();
    for row in rows {
        versions.push(row.map_err(|e| bad_request_code("db_error", &e.to_string()))?);
    }
    Ok(json!({"deck_id": deck_id, "versions": versions, "count": versions.len()}))
}

fn restore_snapshot(conn: &Connection, deck_id: i64, snapshot: &Value) -> ApiResult<()> {
    let deck = snapshot.get("deck").ok_or_else(|| bad_request_code("bad_snapshot", "snapshot missing deck"))?;
    conn.execute(
        "UPDATE decks SET name=?1, description=?2, format=?3, visibility=?4, folder=?5, tags=?6 WHERE id=?7",
        params![
            deck["name"].as_str().unwrap_or("Restored deck"),
            deck["description"].as_str().unwrap_or(""),
            deck["format"].as_str().unwrap_or("casual"),
            deck["visibility"].as_str().unwrap_or("public"),
            deck["folder"].as_str().unwrap_or(""),
            serde_json::to_string(&str_list(deck.get("tags"))).unwrap(),
            deck_id
        ],
    )
    .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    conn.execute("DELETE FROM deck_cards WHERE deck_id = ?1", [deck_id])
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    conn.execute("DELETE FROM deck_categories WHERE deck_id = ?1", [deck_id])
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    conn.execute("DELETE FROM category_rules WHERE deck_id = ?1", [deck_id])
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    if let Some(cards) = snapshot["cards"].as_array() {
        for c in cards {
            let name = c["name"].as_str().unwrap_or("");
            let card = find_card(conn, name)?;
            conn.execute(
                "INSERT INTO deck_cards(deck_id,card_id,qty,board,category,tags,note,finish,condition)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
                 ON CONFLICT(deck_id,card_id,board,category,finish,condition) DO UPDATE SET qty = excluded.qty",
                params![
                    deck_id,
                    card.id,
                    c["qty"].as_i64().unwrap_or(1),
                    c["board"].as_str().unwrap_or("main"),
                    c["category"].as_str().unwrap_or(""),
                    serde_json::to_string(&str_list(c.get("tags"))).unwrap(),
                    c["note"].as_str().unwrap_or(""),
                    c["finish"].as_str().unwrap_or("nonfoil"),
                    c["condition"].as_str().unwrap_or("near_mint")
                ],
            )
            .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
        }
    }
    let mut cats = Vec::new();
    if let Some(list) = snapshot["categories"].as_array() {
        for c in list {
            let name = c["name"].as_str().unwrap_or("");
            if name.is_empty() {
                continue;
            }
            let color = c["color"].as_str().unwrap_or("");
            ensure_category(conn, deck_id, name, color);
            cats.push(json!({"name": name, "color": color}));
        }
    }
    if let Some(rules) = snapshot["category_rules"].as_array() {
        for r in rules {
            let category = r["category"].as_str().unwrap_or("");
            if category.is_empty() {
                continue;
            }
            conn.execute(
                "INSERT INTO category_rules(deck_id,category,operator,field,values_json,color) VALUES (?1,?2,?3,?4,?5,?6)",
                params![
                    deck_id,
                    category,
                    r["operator"].as_str().unwrap_or("any"),
                    r["field"].as_str().unwrap_or("tag"),
                    serde_json::to_string(&str_list(r.get("values"))).unwrap(),
                    r["color"].as_str().unwrap_or("")
                ],
            )
            .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
        }
    }
    Ok(())
}

fn restore_version(conn: &Connection, deck_id: i64, version: i64, actor: Option<&str>) -> ApiResult<Value> {
    let meta = deck_meta(conn, deck_id)?;
    audit_actor(conn, &meta, actor)?;
    let raw: Option<String> = conn
        .query_row(
            "SELECT snapshot FROM deck_versions WHERE deck_id = ?1 AND version = ?2",
            params![deck_id, version],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let raw = raw.ok_or_else(|| not_found("version_not_found", &format!("version {version} was not found")))?;
    let snapshot = parse_json_value(&raw, json!({}));
    restore_snapshot(conn, deck_id, &snapshot)?;
    let new_version = save_version(conn, deck_id, &format!("restored v{version}"), actor.unwrap_or(&meta.owner))?;
    log_activity(conn, Some(deck_id), actor.unwrap_or(&meta.owner), "version_restored", &format!("v{version} -> v{new_version}"));
    Ok(json!({"deck_id": deck_id, "restored_from": version, "version": new_version, "deck": get_deck(conn, deck_id, None, None)?}))
}

fn card_map_from_rows(rows: &[Value]) -> BTreeMap<(String, String), i64> {
    let mut map = BTreeMap::new();
    for r in rows {
        let key = (
            r["board"].as_str().unwrap_or("main").to_string(),
            r["name"].as_str().unwrap_or("").to_string(),
        );
        *map.entry(key).or_insert(0) += r["qty"].as_i64().unwrap_or(0);
    }
    map
}

fn card_map_from_snapshot(snapshot: &Value) -> BTreeMap<(String, String), i64> {
    let mut map = BTreeMap::new();
    if let Some(cards) = snapshot["cards"].as_array() {
        for c in cards {
            let key = (
                c["board"].as_str().unwrap_or("main").to_string(),
                c["name"].as_str().unwrap_or("").to_string(),
            );
            *map.entry(key).or_insert(0) += c["qty"].as_i64().unwrap_or(0);
        }
    }
    map
}

fn diff_maps(a: &BTreeMap<(String, String), i64>, b: &BTreeMap<(String, String), i64>) -> Value {
    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut changed = Vec::new();
    for (key, qty) in b {
        match a.get(key) {
            None => added.push(json!({"board": key.0, "name": key.1, "qty": qty})),
            Some(prev) if prev != qty => changed.push(json!({"board": key.0, "name": key.1, "a_qty": prev, "b_qty": qty})),
            _ => {}
        }
    }
    for (key, qty) in a {
        if !b.contains_key(key) {
            removed.push(json!({"board": key.0, "name": key.1, "qty": qty}));
        }
    }
    json!({"added": added, "removed": removed, "changed": changed})
}

fn compare_decks(conn: &Connection, deck_id: i64, other_id: i64) -> ApiResult<Value> {
    deck_meta(conn, deck_id)?;
    deck_meta(conn, other_id)?;
    let a = card_map_from_rows(&deck_cards_rows(conn, deck_id)?);
    let b = card_map_from_rows(&deck_cards_rows(conn, other_id)?);
    let diff = diff_maps(&a, &b);
    Ok(json!({"deck_id": deck_id, "other_id": other_id, "added": diff["added"], "removed": diff["removed"], "changed": diff["changed"],
               "identical": diff["added"].as_array().map(|x| x.is_empty()).unwrap_or(false)
                   && diff["removed"].as_array().map(|x| x.is_empty()).unwrap_or(false)
                   && diff["changed"].as_array().map(|x| x.is_empty()).unwrap_or(false)}))
}

fn snapshot_for_version(conn: &Connection, deck_id: i64, version: i64) -> ApiResult<Value> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT snapshot FROM deck_versions WHERE deck_id = ?1 AND version = ?2",
            params![deck_id, version],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let raw = raw.ok_or_else(|| not_found("version_not_found", &format!("version {version} was not found")))?;
    Ok(parse_json_value(&raw, json!({})))
}

fn diff_versions(conn: &Connection, deck_id: i64, from: i64, to: i64) -> ApiResult<Value> {
    deck_meta(conn, deck_id)?;
    let a = card_map_from_snapshot(&snapshot_for_version(conn, deck_id, from)?);
    let b = card_map_from_snapshot(&snapshot_for_version(conn, deck_id, to)?);
    let diff = diff_maps(&a, &b);
    Ok(json!({"deck_id": deck_id, "from": from, "to": to, "added": diff["added"], "removed": diff["removed"], "changed": diff["changed"]}))
}

// ---------------------------------------------------------------------------
// Accounts and sessions
// ---------------------------------------------------------------------------

fn default_settings() -> Value {
    json!({
        "comment_notifications": true,
        "like_notifications": true,
        "fork_notifications": true,
        "show_owned_by_default": true
    })
}

fn merge_settings(stored: &Value) -> Value {
    let mut merged = default_settings();
    if let (Value::Object(base), Value::Object(extra)) = (&mut merged, stored) {
        for (k, v) in extra {
            base.insert(k.clone(), v.clone());
        }
    }
    merged
}

fn user_row(conn: &Connection, username: &str) -> ApiResult<Value> {
    let sql = "SELECT username,password_hash,display_name,bio,settings,created_at FROM users WHERE username = ?1";
    let row = conn
        .query_row(sql, [username], |r| {
            let username: String = r.get(0)?;
            let password_hash: String = r.get(1)?;
            let display_name: String = r.get(2)?;
            let bio: String = r.get(3)?;
            let settings: String = r.get(4)?;
            let created_at: String = r.get(5)?;
            Ok((username, password_hash, display_name, bio, settings, created_at))
        })
        .optional()
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let (username, password_hash, display_name, bio, settings, created_at) =
        row.ok_or_else(|| not_found("user_not_found", &format!("user '{username}' was not found")))?;
    let public_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM decks WHERE owner = ?1 AND visibility = 'public'",
            [&username],
            |r| r.get(0),
        )
        .unwrap_or(0);
    Ok(json!({
        "username": username, "password_hash": password_hash, "display_name": display_name,
        "bio": bio, "settings": merge_settings(&parse_json_value(&settings, json!({}))),
        "created_at": created_at, "public_deck_count": public_count
    }))
}

fn profile(conn: &Connection, username: &str) -> ApiResult<Value> {
    let mut user = user_row(conn, username)?;
    if let Some(obj) = user.as_object_mut() {
        obj.remove("password_hash");
    }
    user["profile_url"] = json!(format!("/api/users/{username}"));
    Ok(user)
}

fn register(conn: &Connection, body: &Value) -> ApiResult<Value> {
    let username = require_str(body, "username")?.to_string();
    let password = require_str(body, "password")?;
    if username.len() > 40 || username.chars().any(|c| c.is_whitespace() || c == '/') {
        return Err(bad_request_code("bad_username", "username must be <= 40 chars without whitespace or slash"));
    }
    let exists: Option<String> = conn
        .query_row("SELECT username FROM users WHERE username = ?1", [&username], |r| r.get(0))
        .optional()
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    if exists.is_some() {
        return Err((StatusCode::CONFLICT, Json(error_json(409, "username_taken", "username already exists"))));
    }
    let display_name = opt_str(body, "display_name").filter(|s| !s.is_empty()).unwrap_or(&username).to_string();
    conn.execute(
        "INSERT INTO users(username,password_hash,display_name,settings) VALUES (?1,?2,?3,?4)",
        params![username, password_hash(password), display_name, default_settings().to_string()],
    )
    .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    profile(conn, &username)
}

fn login(conn: &Connection, body: &Value) -> ApiResult<Value> {
    let username = require_str(body, "username")?;
    let password = require_str(body, "password")?;
    let stored: Option<String> = conn
        .query_row("SELECT password_hash FROM users WHERE username = ?1", [username], |r| r.get(0))
        .optional()
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let stored = stored.ok_or_else(|| (StatusCode::UNAUTHORIZED, Json(error_json(401, "invalid_credentials", "invalid username or password"))))?;
    if stored != password_hash(password) {
        return Err((StatusCode::UNAUTHORIZED, Json(error_json(401, "invalid_credentials", "invalid username or password"))));
    }
    let session_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get(0))
        .unwrap_or(0);
    let token = sha256_hex(format!("session:{username}:{session_count}:{}", now_nanos()).as_bytes())[..32].to_string();
    conn.execute("INSERT INTO sessions(token,username) VALUES (?1,?2)", params![token, username])
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    Ok(json!({"token": token, "username": username, "user": profile(conn, username)?}))
}

fn logout(conn: &Connection, body: &Value) -> ApiResult<Value> {
    let token = require_str(body, "token")?;
    let removed = conn.execute("DELETE FROM sessions WHERE token = ?1", [token]).unwrap_or(0);
    Ok(json!({"logged_out": removed > 0}))
}

fn update_settings(conn: &Connection, username: &str, body: &Value) -> ApiResult<Value> {
    let token = require_str(body, "token")?;
    let session_user = session_user_opt(conn, token)
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?
        .ok_or_else(|| (StatusCode::UNAUTHORIZED, Json(error_json(401, "auth_required", "valid session token required"))))?;
    if session_user != username {
        return Err(forbidden("session token does not match user"));
    }
    let current = user_row(conn, username)?;
    let display_name = opt_str(body, "display_name").filter(|s| !s.is_empty()).map(|s| s.to_string())
        .unwrap_or_else(|| current["display_name"].as_str().unwrap_or(username).to_string());
    let bio = opt_str(body, "bio").map(|s| s.to_string())
        .unwrap_or_else(|| current["bio"].as_str().unwrap_or("").to_string());
    let mut settings = merge_settings(&current["settings"]);
    if let Some(incoming) = body.get("settings").and_then(|v| v.as_object()) {
        if let Some(obj) = settings.as_object_mut() {
            for (k, v) in incoming {
                obj.insert(k.clone(), v.clone());
            }
        }
    }
    conn.execute(
        "UPDATE users SET display_name=?1, bio=?2, settings=?3 WHERE username=?4",
        params![display_name, bio, settings.to_string(), username],
    )
    .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    profile(conn, username)
}

fn public_user_decks(conn: &Connection, username: &str, viewer: Option<&str>) -> ApiResult<Value> {
    profile(conn, username)?;
    let mut stmt = conn
        .prepare("SELECT id,name,owner,description,format,visibility,folder,tags,share_token,forked_from,created_at,updated_at FROM decks WHERE owner = ?1 ORDER BY id DESC")
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let rows = stmt
        .query_map([username], |r| {
            let tags: String = r.get(7)?;
            Ok(DeckMeta {
                id: r.get(0)?, name: r.get(1)?, owner: r.get(2)?, description: r.get(3)?,
                format: r.get(4)?, visibility: r.get(5)?, folder: r.get(6)?,
                tags: parse_json_list(&tags), share_token: r.get(8)?, forked_from: r.get(9)?,
                created_at: r.get(10)?, updated_at: r.get(11)?,
            })
        })
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let mut decks = Vec::new();
    let is_owner = viewer == Some(username);
    for row in rows {
        let meta = row.map_err(|e| bad_request_code("db_error", &e.to_string()))?;
        if meta.visibility != "public" && !is_owner {
            continue;
        }
        decks.push(deck_summary(conn, &meta));
    }
    Ok(json!({"username": username, "decks": decks, "count": decks.len()}))
}

// ---------------------------------------------------------------------------
// Deck CRUD
// ---------------------------------------------------------------------------

fn deck_summary(conn: &Connection, meta: &DeckMeta) -> Value {
    let card_count: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(qty),0) FROM deck_cards WHERE deck_id = ?1 AND board = 'main'",
            [meta.id],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let likes: i64 = conn
        .query_row("SELECT COUNT(*) FROM likes WHERE deck_id = ?1", [meta.id], |r| r.get(0))
        .unwrap_or(0);
    let comments: i64 = conn
        .query_row("SELECT COUNT(*) FROM comments WHERE deck_id = ?1", [meta.id], |r| r.get(0))
        .unwrap_or(0);
    json!({
        "id": meta.id, "name": meta.name, "owner": meta.owner, "description": meta.description,
        "format": meta.format, "visibility": meta.visibility, "folder": meta.folder,
        "tags": meta.tags, "share_token": meta.share_token, "forked_from": meta.forked_from,
        "card_count": card_count, "likes": likes, "comments": comments,
        "created_at": meta.created_at, "updated_at": meta.updated_at
    })
}

fn list_decks(conn: &Connection, query: &HashMap<String, String>, viewer: Option<&str>) -> ApiResult<Value> {
    let mut sql = String::from("SELECT id,name,owner,description,format,visibility,folder,tags,share_token,forked_from,created_at,updated_at FROM decks WHERE 1=1");
    let mut params_vec: Vec<String> = Vec::new();
    if let Some(owner) = query.get("owner").filter(|s| !s.is_empty()) {
        sql.push_str(" AND owner = ?");
        params_vec.push(owner.clone());
    }
    if let Some(folder) = query.get("folder").filter(|s| !s.is_empty()) {
        sql.push_str(" AND folder = ?");
        params_vec.push(folder.clone());
    }
    if let Some(q) = query.get("q").filter(|s| !s.is_empty()) {
        sql.push_str(" AND (name LIKE ? OR description LIKE ? OR EXISTS (SELECT 1 FROM deck_cards dc JOIN cards c ON c.id = dc.card_id WHERE dc.deck_id = decks.id AND c.name LIKE ?))");
        let like = format!("%{q}%");
        params_vec.push(like.clone());
        params_vec.push(like.clone());
        params_vec.push(like);
    }
    sql.push_str(" ORDER BY id DESC");
    let mut stmt = conn.prepare(&sql).map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let mapped = stmt
        .query_map(params_from_iter(params_vec.iter()), |r| {
            let tags: String = r.get(7)?;
            Ok(DeckMeta {
                id: r.get(0)?, name: r.get(1)?, owner: r.get(2)?, description: r.get(3)?,
                format: r.get(4)?, visibility: r.get(5)?, folder: r.get(6)?,
                tags: parse_json_list(&tags), share_token: r.get(8)?, forked_from: r.get(9)?,
                created_at: r.get(10)?, updated_at: r.get(11)?,
            })
        })
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let public_only = query.get("public_only").is_some_and(|v| v == "1" || v == "true");
    let tag_filter = query.get("tag").filter(|s| !s.is_empty()).map(|s| s.to_ascii_lowercase());
    let mut decks = Vec::new();
    for row in mapped {
        let meta = row.map_err(|e| bad_request_code("db_error", &e.to_string()))?;
        let is_owner = viewer == Some(meta.owner.as_str());
        if !is_owner && meta.visibility != "public" {
            continue;
        }
        if public_only && meta.visibility != "public" {
            continue;
        }
        if let Some(tag) = &tag_filter {
            if !meta.tags.iter().any(|t| t.eq_ignore_ascii_case(tag)) {
                continue;
            }
        }
        decks.push(deck_summary(conn, &meta));
    }
    Ok(json!({"decks": decks, "count": decks.len()}))
}

fn create_deck(conn: &Connection, body: &Value, resolved_owner: Option<String>) -> ApiResult<Value> {
    let owner = resolved_owner
        .filter(|s| !s.trim().is_empty())
        .or_else(|| opt_str(body, "owner").filter(|s| !s.trim().is_empty()).map(|s| s.to_string()))
        .ok_or_else(|| bad("owner is required"))?;
    let name = require_str(body, "name")?.to_string();
    let format = opt_str(body, "format").filter(|s| !s.is_empty()).unwrap_or("casual").to_string();
    let visibility = opt_str(body, "visibility").filter(|s| !s.is_empty()).unwrap_or("public").to_string();
    if !["public", "private", "unlisted"].contains(&visibility.as_str()) {
        return Err(bad_request_code("bad_visibility", "visibility must be public, private or unlisted"));
    }
    let description = opt_str(body, "description").unwrap_or("").to_string();
    let folder = opt_str(body, "folder").unwrap_or("").to_string();
    let tags = str_list(body.get("tags"));
    conn.execute(
        "INSERT INTO decks(name,owner,description,format,visibility,folder,tags) VALUES (?1,?2,?3,?4,?5,?6,?7)",
        params![name, owner, description, format, visibility, folder, serde_json::to_string(&tags).unwrap()],
    )
    .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let id = conn.last_insert_rowid();
    save_version(conn, id, "created", &owner)?;
    log_activity(conn, Some(id), &owner, "deck_created", &name);
    get_deck(conn, id, None, Some(&owner))
}

fn get_deck(conn: &Connection, deck_id: i64, collection: Option<i64>, viewer: Option<&str>) -> ApiResult<Value> {
    let meta = deck_meta(conn, deck_id)?;
    let is_owner = viewer == Some(meta.owner.as_str());
    if meta.visibility != "public" && !is_owner {
        return Err(forbidden("deck is private or unlisted"));
    }
    build_deck_view(conn, &meta, collection, true)
}

fn build_deck_view(conn: &Connection, meta: &DeckMeta, collection: Option<i64>, include_private_meta: bool) -> ApiResult<Value> {
    let mut rows = deck_cards_rows(conn, meta.id)?;
    let mut ownership: Option<Value> = None;
    if let Some(coll_id) = collection {
        let totals = collection_totals(conn, coll_id)?;
        ownership = Some(apply_owned(&mut rows, &totals, coll_id));
    }
    let cats = categories_summary(conn, meta.id, &rows)?;
    let rules = list_category_rules(conn, meta.id)?["rules"].clone();
    let versions: i64 = conn
        .query_row("SELECT COUNT(*) FROM deck_versions WHERE deck_id = ?1", [meta.id], |r| r.get(0))
        .unwrap_or(0);
    let comments: i64 = conn
        .query_row("SELECT COUNT(*) FROM comments WHERE deck_id = ?1", [meta.id], |r| r.get(0))
        .unwrap_or(0);
    let likes: i64 = conn
        .query_row("SELECT COUNT(*) FROM likes WHERE deck_id = ?1", [meta.id], |r| r.get(0))
        .unwrap_or(0);
    let mut v = json!({
        "id": meta.id, "name": meta.name, "owner": meta.owner,
        "description": meta.description, "format": meta.format, "visibility": meta.visibility,
        "folder": meta.folder, "tags": meta.tags, "share_token": meta.share_token,
        "share_url": meta.share_token.as_ref().map(|t| format!("/api/share/{t}")),
        "web_url": meta.share_token.as_ref().map(|t| format!("/share/{t}")),
        "forked_from": meta.forked_from, "created_at": meta.created_at, "updated_at": meta.updated_at,
        "cards": rows, "categories": cats, "category_rules": rules,
        "totals": deck_totals(&rows),
        "versions": versions, "comments": comments, "likes": likes
    });
    if let Some(o) = ownership {
        v["ownership"] = o;
    }
    if !include_private_meta {
        // Reserved for shared/future redaction; local exports keep the same shape.
    }
    Ok(v)
}

fn update_deck(conn: &Connection, deck_id: i64, body: &Value, actor: Option<&str>) -> ApiResult<Value> {
    let meta = deck_meta(conn, deck_id)?;
    audit_actor(conn, &meta, actor)?;
    let name = opt_str(body, "name").filter(|s| !s.is_empty()).map(|s| s.to_string()).unwrap_or(meta.name);
    let description = opt_str(body, "description").map(|s| s.to_string()).unwrap_or(meta.description);
    let format = opt_str(body, "format").filter(|s| !s.is_empty()).map(|s| s.to_string()).unwrap_or(meta.format);
    let visibility = opt_str(body, "visibility").filter(|s| !s.is_empty()).map(|s| s.to_string()).unwrap_or(meta.visibility);
    if !["public", "private", "unlisted"].contains(&visibility.as_str()) {
        return Err(bad_request_code("bad_visibility", "visibility must be public, private or unlisted"));
    }
    let folder = opt_str(body, "folder").map(|s| s.to_string()).unwrap_or(meta.folder);
    let tags = if body.get("tags").is_some() { str_list(body.get("tags")) } else { meta.tags.clone() };
    conn.execute(
        "UPDATE decks SET name=?1, description=?2, format=?3, visibility=?4, folder=?5, tags=?6 WHERE id=?7",
        params![name, description, format, visibility, folder, serde_json::to_string(&tags).unwrap(), deck_id],
    )
    .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    save_version(conn, deck_id, "deck_updated", actor.unwrap_or(&meta.owner))?;
    log_activity(conn, Some(deck_id), actor.unwrap_or(&meta.owner), "deck_updated", &name);
    get_deck(conn, deck_id, None, Some(&meta.owner))
}

fn validate_board(board: &str) -> ApiResult<()> {
    if BOARDS.contains(&board) {
        Ok(())
    } else {
        Err(bad_request_code("bad_board", "board must be main, side, maybeboard, considering or command"))
    }
}

fn validate_finish(finish: &str) -> ApiResult<()> {
    if ["nonfoil", "foil", "etched"].contains(&finish) {
        Ok(())
    } else {
        Err(bad_request_code("bad_finish", "finish must be nonfoil, foil or etched"))
    }
}

fn add_card(conn: &Connection, deck_id: i64, body: &Value, actor: Option<&str>) -> ApiResult<Value> {
    let meta = deck_meta(conn, deck_id)?;
    audit_actor(conn, &meta, actor)?;
    let card_key = body.get("name").and_then(|v| v.as_str())
        .or_else(|| body.get("card_id").and_then(|v| v.as_str()))
        .ok_or_else(|| bad("name or card_id is required"))?;
    let card = find_card(conn, card_key)?;
    let qty = body.get("qty").and_then(|v| v.as_i64()).or_else(|| body.get("quantity").and_then(|v| v.as_i64())).unwrap_or(1);
    if qty <= 0 {
        return Err(bad_request_code("bad_quantity", "qty must be positive"));
    }
    let board = body.get("board").and_then(|v| v.as_str()).unwrap_or("main").to_string();
    validate_board(&board)?;
    let finish = body.get("finish").and_then(|v| v.as_str()).unwrap_or("nonfoil").to_string();
    validate_finish(&finish)?;
    let condition = body.get("condition").and_then(|v| v.as_str()).unwrap_or("near_mint").to_string();
    let category = body.get("category").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let tags = str_list(body.get("tags"));
    let note = body.get("note").and_then(|v| v.as_str()).unwrap_or("").to_string();
    conn.execute(
        "INSERT INTO deck_cards(deck_id,card_id,qty,board,category,tags,note,finish,condition)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
         ON CONFLICT(deck_id,card_id,board,category,finish,condition)
         DO UPDATE SET qty = deck_cards.qty + excluded.qty, tags = excluded.tags, note = excluded.note",
        params![deck_id, card.id, qty, board, category, serde_json::to_string(&tags).unwrap(), note, finish, condition],
    )
    .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    if !category.is_empty() {
        ensure_category(conn, deck_id, &category, "");
    }
    apply_rules_internal(conn, deck_id)?;
    save_version(conn, deck_id, &format!("card_added:{}", card.name), actor.unwrap_or(&meta.owner))?;
    log_activity(conn, Some(deck_id), actor.unwrap_or(&meta.owner), "card_added", &format!("{qty}x {} -> {board}", card.name));
    get_deck(conn, deck_id, None, Some(&meta.owner))
}

fn remove_card(conn: &Connection, deck_id: i64, body: &Value, actor: Option<&str>) -> ApiResult<Value> {
    let meta = deck_meta(conn, deck_id)?;
    audit_actor(conn, &meta, actor)?;
    let name = require_str(body, "name")?;
    let card = find_card(conn, name)?;
    let board = opt_str(body, "board");
    let rows_removed = if let Some(b) = board {
        validate_board(b)?;
        conn.execute(
            "DELETE FROM deck_cards WHERE deck_id = ?1 AND card_id = ?2 AND board = ?3",
            params![deck_id, card.id, b],
        )
    } else {
        conn.execute(
            "DELETE FROM deck_cards WHERE deck_id = ?1 AND card_id = ?2",
            params![deck_id, card.id],
        )
    }
    .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    if rows_removed == 0 {
        return Err(not_found("card_not_in_deck", "card is not in the requested board"));
    }
    save_version(conn, deck_id, &format!("card_removed:{}", card.name), actor.unwrap_or(&meta.owner))?;
    log_activity(conn, Some(deck_id), actor.unwrap_or(&meta.owner), "card_removed", &card.name);
    get_deck(conn, deck_id, None, Some(&meta.owner))
}

fn move_card(conn: &Connection, deck_id: i64, body: &Value, actor: Option<&str>) -> ApiResult<Value> {
    let meta = deck_meta(conn, deck_id)?;
    audit_actor(conn, &meta, actor)?;
    let name = require_str(body, "name")?;
    let card = find_card(conn, name)?;
    let from_board = require_str(body, "from_board")?;
    let to_board = require_str(body, "to_board")?;
    validate_board(from_board)?;
    validate_board(to_board)?;
    let category = opt_str(body, "category").map(|s| s.trim().to_string());
    let changed = if let Some(cat) = category {
        conn.execute(
            "UPDATE deck_cards SET board = ?1, category = ?2 WHERE deck_id = ?3 AND card_id = ?4 AND board = ?5",
            params![to_board, cat, deck_id, card.id, from_board],
        )
    } else {
        conn.execute(
            "UPDATE deck_cards SET board = ?1 WHERE deck_id = ?2 AND card_id = ?3 AND board = ?4",
            params![to_board, deck_id, card.id, from_board],
        )
    }
    .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    if changed == 0 {
        return Err(not_found("card_not_in_deck", "card is not in the requested source board"));
    }
    save_version(conn, deck_id, &format!("card_moved:{}", card.name), actor.unwrap_or(&meta.owner))?;
    log_activity(conn, Some(deck_id), actor.unwrap_or(&meta.owner), "card_moved", &format!("{} {from_board}->{to_board}", card.name));
    get_deck(conn, deck_id, None, Some(&meta.owner))
}

// ---------------------------------------------------------------------------
// Collections and owned indicators
// ---------------------------------------------------------------------------

fn create_collection(conn: &Connection, body: &Value) -> ApiResult<Value> {
    let owner = require_str(body, "owner")?.to_string();
    let name = require_str(body, "name")?.to_string();
    let existing: Option<i64> = conn
        .query_row("SELECT id FROM collections WHERE owner = ?1 AND name = ?2", params![owner, name], |r| r.get(0))
        .optional()
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    if existing.is_some() {
        return Err((StatusCode::CONFLICT, Json(error_json(409, "collection_exists", "collection already exists for this owner"))));
    }
    conn.execute("INSERT INTO collections(owner,name) VALUES (?1,?2)", params![owner, name])
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    show_collection(conn, conn.last_insert_rowid())
}

fn collection_owner(conn: &Connection, id: i64) -> ApiResult<(String, String)> {
    conn.query_row("SELECT owner,name FROM collections WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?
        .ok_or_else(|| not_found("collection_not_found", &format!("collection {id} was not found")))
}

fn add_collection_card(conn: &Connection, id: i64, body: &Value) -> ApiResult<Value> {
    collection_owner(conn, id)?;
    let raw_name = require_str(body, "name")?.to_string();
    let qty = body.get("qty").and_then(|v| v.as_i64()).or_else(|| body.get("quantity").and_then(|v| v.as_i64())).unwrap_or(1);
    if qty < 0 {
        return Err(bad_request_code("bad_quantity", "qty must be >= 0"));
    }
    let finish = body.get("finish").and_then(|v| v.as_str()).unwrap_or("nonfoil").to_string();
    validate_finish(&finish)?;
    let (canonical, card_id) = match find_card(conn, &raw_name) {
        Ok(c) => (c.name, Some(c.id)),
        Err(_) => (raw_name, None),
    };
    if qty == 0 {
        conn.execute(
            "DELETE FROM collection_cards WHERE collection_id = ?1 AND lower(card_name) = lower(?2) AND finish = ?3",
            params![id, canonical, finish],
        )
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    } else {
        conn.execute(
            "INSERT INTO collection_cards(collection_id,card_name,card_id,qty,finish) VALUES (?1,?2,?3,?4,?5)
             ON CONFLICT(collection_id,card_name,finish) DO UPDATE SET qty = collection_cards.qty + excluded.qty, card_id = excluded.card_id",
            params![id, canonical, card_id, qty, finish],
        )
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    }
    show_collection(conn, id)
}

fn show_collection(conn: &Connection, id: i64) -> ApiResult<Value> {
    let (owner, name) = collection_owner(conn, id)?;
    let mut stmt = conn
        .prepare("SELECT card_name,qty,finish FROM collection_cards WHERE collection_id = ?1 ORDER BY card_name, finish")
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let rows = stmt
        .query_map([id], |r| Ok(json!({"name": r.get::<_, String>(0)?, "qty": r.get::<_, i64>(1)?, "finish": r.get::<_, String>(2)?})))
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let mut cards = Vec::new();
    let mut total_qty = 0i64;
    for row in rows {
        let c = row.map_err(|e| bad_request_code("db_error", &e.to_string()))?;
        total_qty += c["qty"].as_i64().unwrap_or(0);
        cards.push(c);
    }
    Ok(json!({"id": id, "owner": owner, "name": name, "cards": cards, "total_qty": total_qty, "unique_cards": cards.len()}))
}

fn collection_totals(conn: &Connection, id: i64) -> ApiResult<HashMap<String, i64>> {
    collection_owner(conn, id)?;
    let mut stmt = conn
        .prepare("SELECT lower(card_name), SUM(qty) FROM collection_cards WHERE collection_id = ?1 GROUP BY lower(card_name)")
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let rows = stmt
        .query_map([id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let mut map = HashMap::new();
    for row in rows {
        let (name, qty) = row.map_err(|e| bad_request_code("db_error", &e.to_string()))?;
        map.insert(name, qty);
    }
    Ok(map)
}

fn apply_owned(rows: &mut [Value], totals: &HashMap<String, i64>, collection_id: i64) -> Value {
    let mut total_cards = 0i64;
    let mut owned_cards = 0i64;
    let mut main_needed: HashMap<String, i64> = HashMap::new();
    for row in rows.iter_mut() {
        let name = row["name"].as_str().unwrap_or("").to_ascii_lowercase();
        let qty = row["qty"].as_i64().unwrap_or(0);
        let owned = totals.get(&name).copied().unwrap_or(0).min(qty).max(0);
        row["owned_qty"] = json!(owned);
        row["owned"] = json!(owned >= qty);
        if row["board"].as_str() == Some("main") {
            *main_needed.entry(name).or_insert(0) += qty;
        }
    }
    for (name, qty) in &main_needed {
        total_cards += qty;
        owned_cards += totals.get(name).copied().unwrap_or(0).min(*qty).max(0);
    }
    let missing = total_cards - owned_cards;
    let percent = if total_cards > 0 { round1(owned_cards as f64 * 100.0 / total_cards as f64) } else { 100.0 };
    json!({
        "collection_id": collection_id, "total_cards": total_cards, "owned_cards": owned_cards,
        "missing_cards": missing, "percent_owned": percent
    })
}

fn import_collection_text(conn: &Connection, id: i64, text: &str) -> ApiResult<Value> {
    collection_owner(conn, id)?;
    for parsed in parse_deck_text(text) {
        add_collection_card(conn, id, &json!({"name": parsed.name, "qty": parsed.qty, "finish": "nonfoil"}))?;
    }
    show_collection(conn, id)
}

// ---------------------------------------------------------------------------
// Legality
// ---------------------------------------------------------------------------

struct FormatRules {
    min_cards: i64,
    max_copies: i64,
    singleton: bool,
    needs_commander: bool,
    check_legality: bool,
}

fn format_rules(format: &str) -> Option<FormatRules> {
    match format {
        "casual" => Some(FormatRules { min_cards: 0, max_copies: 4, singleton: false, needs_commander: false, check_legality: false }),
        "standard" | "modern" | "pioneer" | "legacy" | "vintage" | "pauper" | "paupercommander" => {
            Some(FormatRules { min_cards: 60, max_copies: 4, singleton: false, needs_commander: false, check_legality: true })
        }
        "commander" => Some(FormatRules { min_cards: 100, max_copies: 1, singleton: true, needs_commander: true, check_legality: true }),
        "brawl" => Some(FormatRules { min_cards: 60, max_copies: 1, singleton: true, needs_commander: true, check_legality: true }),
        _ => None,
    }
}

fn is_basic_land(card: &Card) -> bool {
    let lower = card.type_line.to_ascii_lowercase();
    lower.contains("basic") && lower.contains("land")
}

fn deck_legality(conn: &Connection, deck_id: i64, format_raw: &str) -> ApiResult<Value> {
    deck_meta(conn, deck_id)?;
    let format = format_raw.trim().to_ascii_lowercase();
    let rules = format_rules(&format)
        .ok_or_else(|| bad_request_code("bad_format", &format!("unsupported format '{format_raw}'")))?;
    let rows = deck_cards_rows(conn, deck_id)?;
    let mut errors: Vec<Value> = Vec::new();
    let mut main_count = 0i64;
    let mut main_cards: Vec<(Card, i64)> = Vec::new();
    let mut command_cards: Vec<(Card, i64)> = Vec::new();
    for row in &rows {
        let board = row["board"].as_str().unwrap_or("main");
        let qty = row["qty"].as_i64().unwrap_or(0);
        let card = card_for_legality(row);
        match board {
            "main" => {
                main_count += qty;
                main_cards.push((card, qty));
            }
            "command" => command_cards.push((card, qty)),
            _ => {}
        }
    }
    if main_count < rules.min_cards {
        errors.push(json!({
            "code": "too_few_cards", "format": format, "required": rules.min_cards, "actual": main_count,
            "message": format!("deck has {main_count} mainboard cards; {format} requires at least {}", rules.min_cards)
        }));
    }
    if rules.check_legality {
        for (card, qty) in main_cards.iter().chain(command_cards.iter()) {
            let status = card.legalities.get(&format).and_then(|v| v.as_str()).unwrap_or("not_legal");
            if status != "legal" && !(format == "vintage" && status == "restricted") {
                errors.push(json!({
                    "code": "illegal_card", "format": format, "card": card.name, "status": status,
                    "message": format!("{} is {} in {}", card.name, status, format)
                }));
            }
            if *qty > 0 {
                // quantity checks handled below
            }
        }
    }
    let mut copies: BTreeMap<String, (i64, bool)> = BTreeMap::new();
    for (card, qty) in &main_cards {
        let entry = copies.entry(card.name.clone()).or_insert((0, is_basic_land(card)));
        entry.0 += qty;
    }
    for (name, (qty, basic)) in &copies {
        if *basic {
            continue;
        }
        if *qty > rules.max_copies {
            errors.push(json!({
                "code": if rules.singleton { "singleton_violation" } else { "too_many_copies" },
                "format": format, "card": name, "allowed": rules.max_copies, "actual": qty,
                "message": format!("{name} appears {qty} times; {format} allows {}{}", rules.max_copies, if rules.singleton { " (singleton)" } else { "" })
            }));
        }
    }
    let mut commander_name: Option<String> = None;
    if rules.needs_commander {
        let legal_commanders: Vec<&(Card, i64)> = command_cards
            .iter()
            .filter(|(c, q)| *q > 0 && c.type_line.to_ascii_lowercase().contains("legendary") && c.type_line.to_ascii_lowercase().contains("creature"))
            .collect();
        if legal_commanders.len() != 1 || command_cards.iter().map(|(_, q)| *q).sum::<i64>() != 1 {
            errors.push(json!({
                "code": "missing_commander", "format": format,
                "message": format!("{format} requires exactly one legendary creature on the command board")
            }));
        } else if let Some((commander, _)) = legal_commanders.first() {
            commander_name = Some(commander.name.clone());
            let commander_identity = &commander.color_identity;
            for (card, qty) in &main_cards {
                if *qty <= 0 {
                    continue;
                }
                let off: Vec<&String> = card
                    .color_identity
                    .iter()
                    .filter(|c| !commander_identity.iter().any(|id| id.eq_ignore_ascii_case(c)))
                    .collect();
                if !off.is_empty() {
                    errors.push(json!({
                        "code": "color_identity", "format": format, "card": card.name,
                        "commander": commander.name, "off_colors": off,
                        "message": format!("{} has color identity outside commander {}", card.name, commander.name)
                    }));
                }
            }
        }
    }
    let sideboard_count: i64 = rows
        .iter()
        .filter(|r| r["board"].as_str() == Some("side"))
        .map(|r| r["qty"].as_i64().unwrap_or(0))
        .sum();
    errors.sort_by(|a, b| {
        let ka = format!("{}:{}", a["code"].as_str().unwrap_or(""), a["card"].as_str().unwrap_or(""));
        let kb = format!("{}:{}", b["code"].as_str().unwrap_or(""), b["card"].as_str().unwrap_or(""));
        ka.cmp(&kb)
    });
    Ok(json!({
        "deck_id": deck_id, "format": format, "legal": errors.is_empty(), "errors": errors,
        "card_count": main_count, "sideboard_count": sideboard_count,
        "commander": commander_name
    }))
}

fn card_for_legality(row: &Value) -> Card {
    Card {
        id: row["card_id"].as_str().unwrap_or("").to_string(),
        name: row["name"].as_str().unwrap_or("").to_string(),
        mana_cost: row["mana_cost"].as_str().unwrap_or("").to_string(),
        cmc: row["cmc"].as_f64().unwrap_or(0.0),
        colors: str_list(row.get("colors")),
        color_identity: str_list(row.get("color_identity")),
        type_line: row["type_line"].as_str().unwrap_or("").to_string(),
        oracle_text: row["oracle_text"].as_str().unwrap_or("").to_string(),
        rarity: row["rarity"].as_str().unwrap_or("common").to_string(),
        set_code: row["set"].as_str().unwrap_or("").to_string(),
        legalities: row["legalities"].clone(),
        prices: json!({}),
    }
}

// ---------------------------------------------------------------------------
// Playtest / goldfish
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct PtCard {
    name: String,
    is_land: bool,
}

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407))
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 11
    }
}

fn shuffle<T>(rng: &mut Rng, items: &mut [T]) {
    let mut i = items.len();
    while i > 1 {
        i -= 1;
        let j = (rng.next() as usize) % (i + 1);
        items.swap(i, j);
    }
}

fn draw_top<T: Clone>(library: &mut Vec<T>) -> Option<T> {
    library.pop()
}

fn load_playable(conn: &Connection, deck_id: i64) -> ApiResult<Vec<PtCard>> {
    deck_meta(conn, deck_id)?;
    let rows = deck_cards_rows(conn, deck_id)?;
    let mut library = Vec::new();
    for row in &rows {
        if row["board"].as_str() != Some("main") {
            continue;
        }
        let qty = row["qty"].as_i64().unwrap_or(0).max(0);
        let name = row["name"].as_str().unwrap_or("").to_string();
        let type_line = row["type_line"].as_str().unwrap_or("").to_ascii_lowercase();
        for _ in 0..qty {
            library.push(PtCard { name: name.clone(), is_land: type_line.contains("land") });
        }
    }
    if library.is_empty() {
        return Err(bad_request_code("empty_deck", "deck has no mainboard cards to playtest"));
    }
    Ok(library)
}

fn playtest_start(conn: &Connection, deck_id: i64, seed: u64, hand_size: usize) -> ApiResult<Value> {
    if hand_size > 20 {
        return Err(bad_request_code("bad_hand_size", "hand_size must be <= 20"));
    }
    let mut library = load_playable(conn, deck_id)?;
    let deck_size = library.len();
    let mut rng = Rng::new(seed);
    shuffle(&mut rng, &mut library);
    let mut hand = Vec::new();
    for _ in 0..hand_size {
        if let Some(card) = draw_top(&mut library) {
            hand.push(card.name);
        }
    }
    let lib_names: Vec<String> = library.iter().map(|c| c.name.clone()).collect();
    let state = json!({
        "library": lib_names, "hand": hand, "battlefield": [], "turn": 1,
        "lands_played": 0, "seed": seed, "hand_size": hand_size, "deck_size": deck_size
    });
    let id = format!("pt-{}", &sha256_hex(format!("{deck_id}:{seed}:{}", now_nanos()).as_bytes())[..12]);
    conn.execute(
        "INSERT INTO playtest_sessions(id,deck_id,seed,hand_size,state) VALUES (?1,?2,?3,?4,?5)",
        params![id, deck_id, seed as i64, hand_size as i64, state.to_string()],
    )
    .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    Ok(json!({"id": id, "deck_id": deck_id, "deck_size": deck_size, "state": state}))
}

fn load_session(conn: &Connection, deck_id: i64, session_id: &str) -> ApiResult<(Value, u64, usize)> {
    let row: Option<(String, i64, i64)> = conn
        .query_row(
            "SELECT state,seed,hand_size FROM playtest_sessions WHERE id = ?1 AND deck_id = ?2",
            params![session_id, deck_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let (raw, seed, hand_size) = row.ok_or_else(|| not_found("session_not_found", "playtest session was not found"))?;
    Ok((parse_json_value(&raw, json!({})), seed as u64, hand_size as usize))
}

fn save_session_state(conn: &Connection, session_id: &str, state: &Value) -> ApiResult<()> {
    conn.execute("UPDATE playtest_sessions SET state = ?1 WHERE id = ?2", params![state.to_string(), session_id])
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    Ok(())
}

fn state_strings(state: &Value, key: &str) -> Vec<String> {
    state[key].as_array().map(|a| a.iter().filter_map(|v| v.as_str()).map(|s| s.to_string()).collect()).unwrap_or_default()
}

fn playtest_get(conn: &Connection, deck_id: i64, session_id: &str) -> ApiResult<Value> {
    let (state, _, _) = load_session(conn, deck_id, session_id)?;
    Ok(json!({"id": session_id, "deck_id": deck_id, "state": state}))
}

fn playtest_draw(conn: &Connection, deck_id: i64, session_id: &str) -> ApiResult<Value> {
    let (mut state, _, _) = load_session(conn, deck_id, session_id)?;
    let mut library = state_strings(&state, "library");
    let drawn = draw_top(&mut library);
    if let Some(card) = &drawn {
        if !state["hand"].is_array() {
            state["hand"] = json!([]);
        }
        if let Some(hand) = state["hand"].as_array_mut() {
            hand.push(json!(card));
        }
    }
    state["library"] = json!(library);
    save_session_state(conn, session_id, &state)?;
    Ok(json!({"id": session_id, "drawn": drawn, "state": state}))
}

fn playtest_play(conn: &Connection, deck_id: i64, session_id: &str, card_name: &str) -> ApiResult<Value> {
    let (mut state, _, _) = load_session(conn, deck_id, session_id)?;
    let mut hand = state_strings(&state, "hand");
    let pos = hand
        .iter()
        .position(|c| c.eq_ignore_ascii_case(card_name))
        .ok_or_else(|| not_found("not_in_hand", &format!("'{card_name}' is not in the playtest hand")))?;
    hand.remove(pos);
    let played = card_name.to_string();
    let is_land = match find_card(conn, &played) {
        Ok(card) => card.type_line.to_ascii_lowercase().contains("land"),
        Err(_) => false,
    };
    if !state["battlefield"].is_array() {
        state["battlefield"] = json!([]);
    }
    if let Some(battlefield) = state["battlefield"].as_array_mut() {
        battlefield.push(json!(played));
    }
    let lands = state["lands_played"].as_i64().unwrap_or(0) + if is_land { 1 } else { 0 };
    state["lands_played"] = json!(lands);
    state["hand"] = json!(hand);
    save_session_state(conn, session_id, &state)?;
    Ok(json!({"id": session_id, "played": played, "is_land": is_land, "state": state}))
}

fn playtest_next_turn(conn: &Connection, deck_id: i64, session_id: &str) -> ApiResult<Value> {
    let (mut state, _, _) = load_session(conn, deck_id, session_id)?;
    let turn = state["turn"].as_i64().unwrap_or(1) + 1;
    state["turn"] = json!(turn);
    save_session_state(conn, session_id, &state)?;
    Ok(json!({"id": session_id, "state": state}))
}

fn goldfish(conn: &Connection, deck_id: i64, seed: u64, turns: u32) -> ApiResult<Value> {
    if turns > 100 {
        return Err(bad_request_code("bad_turns", "turns must be <= 100"));
    }
    let mut library = load_playable(conn, deck_id)?;
    let deck_size = library.len();
    let mut rng = Rng::new(seed);
    shuffle(&mut rng, &mut library);
    let mut hand: Vec<PtCard> = Vec::new();
    for _ in 0..7 {
        if let Some(c) = draw_top(&mut library) {
            hand.push(c);
        }
    }
    let opening_hand: Vec<String> = hand.iter().map(|c| c.name.clone()).collect();
    let mut battlefield: Vec<String> = Vec::new();
    let mut lands_played = 0i64;
    let mut turn_log = Vec::new();
    for turn in 1..=turns {
        if let Some(c) = draw_top(&mut library) {
            hand.push(c);
        }
        if let Some(pos) = hand.iter().position(|c| c.is_land) {
            let land = hand.remove(pos);
            if (lands_played as u32) < turn {
                battlefield.push(land.name);
                lands_played += 1;
            } else {
                hand.push(land);
            }
        }
        let hand_size = hand.len();
        let lib_len = library.len();
        turn_log.push(json!({"turn": turn, "hand_size": hand_size, "library": lib_len, "lands_played": lands_played}));
    }
    let final_hand: Vec<String> = hand.iter().map(|c| c.name.clone()).collect();
    Ok(json!({
        "deck_id": deck_id, "seed": seed, "turns": turns, "deck_size": deck_size,
        "opening_hand": opening_hand, "opening_hand_size": opening_hand.len(),
        "hand": final_hand, "battlefield": battlefield,
        "library_remaining": library.len(), "cards_drawn": deck_size - library.len(),
        "lands_played": lands_played, "turn_log": turn_log
    }))
}

// ---------------------------------------------------------------------------
// Sharing, comments, likes, fork, notifications, activity
// ---------------------------------------------------------------------------

fn share_deck(conn: &Connection, deck_id: i64, actor: Option<&str>) -> ApiResult<Value> {
    let meta = deck_meta(conn, deck_id)?;
    audit_actor(conn, &meta, actor)?;
    let token = if let Some(t) = meta.share_token.clone() {
        t
    } else {
        let t = format!("share-{}", &sha256_hex(format!("deck:{deck_id}:{}", now_nanos()).as_bytes())[..16]);
        conn.execute("UPDATE decks SET share_token = ?1 WHERE id = ?2", params![t, deck_id])
            .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
        t
    };
    log_activity(conn, Some(deck_id), actor.unwrap_or(&meta.owner), "shared", &token);
    Ok(json!({
        "deck_id": deck_id, "share_token": token, "share_url": format!("/api/share/{token}"),
        "web_url": format!("/share/{token}"), "visibility": meta.visibility
    }))
}

fn get_share(conn: &Connection, token: &str) -> ApiResult<Value> {
    let meta = conn
        .query_row(
            "SELECT id,name,owner,description,format,visibility,folder,tags,share_token,forked_from,created_at,updated_at FROM decks WHERE share_token = ?1",
            [token],
            |r| {
                let tags: String = r.get(7)?;
                Ok(DeckMeta {
                    id: r.get(0)?, name: r.get(1)?, owner: r.get(2)?, description: r.get(3)?,
                    format: r.get(4)?, visibility: r.get(5)?, folder: r.get(6)?,
                    tags: parse_json_list(&tags), share_token: r.get(8)?, forked_from: r.get(9)?,
                    created_at: r.get(10)?, updated_at: r.get(11)?,
                })
            },
        )
        .optional()
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?
        .ok_or_else(|| not_found("share_not_found", "share link was not found"))?;
    let mut deck = build_deck_view(conn, &meta, None, false)?;
    deck["shared"] = json!(true);
    deck["comments_list"] = list_comments(conn, meta.id)?["comments"].clone();
    Ok(deck)
}

fn add_comment(conn: &Connection, deck_id: i64, body: &Value) -> ApiResult<Value> {
    let meta = deck_meta(conn, deck_id)?;
    let author = body.get("user").or_else(|| body.get("author")).and_then(|v| v.as_str())
        .map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
        .ok_or_else(|| bad("user or author is required"))?;
    let text = require_str(body, "body")?.to_string();
    conn.execute("INSERT INTO comments(deck_id,author,body) VALUES (?1,?2,?3)", params![deck_id, author, text])
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let id = conn.last_insert_rowid();
    let created_at: String = conn
        .query_row("SELECT created_at FROM comments WHERE id = ?1", [id], |r| r.get(0))
        .unwrap_or_default();
    if author != meta.owner {
        notify(conn, &meta.owner, "comment", &format!("{author} commented on {}", meta.name), Some(deck_id))?;
    }
    log_activity(conn, Some(deck_id), &author, "commented", &format!("comment {id}"));
    Ok(json!({"id": id, "deck_id": deck_id, "author": author, "body": text, "created_at": created_at}))
}

fn list_comments(conn: &Connection, deck_id: i64) -> ApiResult<Value> {
    deck_meta(conn, deck_id)?;
    let mut stmt = conn
        .prepare("SELECT id,author,body,created_at FROM comments WHERE deck_id = ?1 ORDER BY id")
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let rows = stmt
        .query_map([deck_id], |r| Ok(json!({"id": r.get::<_, i64>(0)?, "author": r.get::<_, String>(1)?, "body": r.get::<_, String>(2)?, "created_at": r.get::<_, String>(3)?})))
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let mut comments = Vec::new();
    for row in rows {
        comments.push(row.map_err(|e| bad_request_code("db_error", &e.to_string()))?);
    }
    Ok(json!({"deck_id": deck_id, "comments": comments, "count": comments.len()}))
}

fn like_deck(conn: &Connection, deck_id: i64, user: &str) -> ApiResult<Value> {
    let meta = deck_meta(conn, deck_id)?;
    let user = user.trim();
    if user.is_empty() {
        return Err(bad("user is required"));
    }
    let changed = conn
        .execute("INSERT OR IGNORE INTO likes(deck_id,user) VALUES (?1,?2)", params![deck_id, user])
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    if changed > 0 {
        if user != meta.owner {
            notify(conn, &meta.owner, "like", &format!("{user} liked {}", meta.name), Some(deck_id))?;
        }
        log_activity(conn, Some(deck_id), user, "liked", "");
    }
    let likes: i64 = conn.query_row("SELECT COUNT(*) FROM likes WHERE deck_id = ?1", [deck_id], |r| r.get(0)).unwrap_or(0);
    Ok(json!({"deck_id": deck_id, "liked": true, "likes": likes, "changed": changed > 0}))
}

fn unlike_deck(conn: &Connection, deck_id: i64, user: &str) -> ApiResult<Value> {
    deck_meta(conn, deck_id)?;
    let changed = conn
        .execute("DELETE FROM likes WHERE deck_id = ?1 AND user = ?2", params![deck_id, user.trim()])
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let likes: i64 = conn.query_row("SELECT COUNT(*) FROM likes WHERE deck_id = ?1", [deck_id], |r| r.get(0)).unwrap_or(0);
    Ok(json!({"deck_id": deck_id, "liked": false, "likes": likes, "changed": changed > 0}))
}

fn fork_deck(conn: &Connection, deck_id: i64, body: &Value) -> ApiResult<Value> {
    let meta = deck_meta(conn, deck_id)?;
    let new_owner = body.get("new_owner").or_else(|| body.get("user")).and_then(|v| v.as_str())
        .map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
        .ok_or_else(|| bad("new_owner or user is required"))?;
    let new_name = body.get("name").and_then(|v| v.as_str()).filter(|s| !s.is_empty())
        .map(|s| s.to_string()).unwrap_or_else(|| format!("{} (fork)", meta.name));
    let visibility = body.get("visibility").and_then(|v| v.as_str()).unwrap_or("public").to_string();
    if !["public", "private", "unlisted"].contains(&visibility.as_str()) {
        return Err(bad_request_code("bad_visibility", "visibility must be public, private or unlisted"));
    }
    let snapshot = deck_snapshot_json(conn, deck_id)?;
    conn.execute(
        "INSERT INTO decks(name,owner,description,format,visibility,folder,tags,forked_from)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        params![
            new_name, new_owner, meta.description, meta.format, visibility, meta.folder,
            serde_json::to_string(&meta.tags).unwrap(), deck_id
        ],
    )
    .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let new_id = conn.last_insert_rowid();
    if let Some(cards) = snapshot["cards"].as_array() {
        for c in cards {
            let card = find_card(conn, c["name"].as_str().unwrap_or(""))?;
            conn.execute(
                "INSERT INTO deck_cards(deck_id,card_id,qty,board,category,tags,note,finish,condition)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
                 ON CONFLICT(deck_id,card_id,board,category,finish,condition) DO UPDATE SET qty = excluded.qty",
                params![
                    new_id, card.id, c["qty"].as_i64().unwrap_or(1), c["board"].as_str().unwrap_or("main"),
                    c["category"].as_str().unwrap_or(""), serde_json::to_string(&str_list(c.get("tags"))).unwrap(),
                    c["note"].as_str().unwrap_or(""), c["finish"].as_str().unwrap_or("nonfoil"),
                    c["condition"].as_str().unwrap_or("near_mint")
                ],
            )
            .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
        }
    }
    if let Some(cats) = snapshot["categories"].as_array() {
        for c in cats {
            let name = c["name"].as_str().unwrap_or("");
            if !name.is_empty() {
                ensure_category(conn, new_id, name, c["color"].as_str().unwrap_or(""));
            }
        }
    }
    if let Some(rules) = snapshot["category_rules"].as_array() {
        for r in rules {
            let category = r["category"].as_str().unwrap_or("");
            if category.is_empty() {
                continue;
            }
            conn.execute(
                "INSERT INTO category_rules(deck_id,category,operator,field,values_json,color) VALUES (?1,?2,?3,?4,?5,?6)",
                params![new_id, category, r["operator"].as_str().unwrap_or("any"), r["field"].as_str().unwrap_or("tag"),
                        serde_json::to_string(&str_list(r.get("values"))).unwrap(), r["color"].as_str().unwrap_or("")],
            )
            .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
        }
    }
    save_version(conn, new_id, &format!("forked from deck {deck_id}"), &new_owner)?;
    if new_owner != meta.owner {
        notify(conn, &meta.owner, "fork", &format!("{new_owner} forked {}", meta.name), Some(deck_id))?;
    }
    log_activity(conn, Some(new_id), &new_owner, "forked", &format!("from deck {deck_id}"));
    log_activity(conn, Some(deck_id), &new_owner, "forked", &format!("deck {new_id}"));
    get_deck(conn, new_id, None, Some(&new_owner))
}

fn notify(conn: &Connection, user: &str, kind: &str, body: &str, deck_id: Option<i64>) -> ApiResult<()> {
    let pref_key = match kind {
        "comment" => "comment_notifications",
        "like" => "like_notifications",
        "fork" => "fork_notifications",
        _ => "comment_notifications",
    };
    let settings_raw: Option<String> = conn
        .query_row("SELECT settings FROM users WHERE username = ?1", [user], |r| r.get(0))
        .optional()
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    if let Some(raw) = settings_raw {
        let settings = merge_settings(&parse_json_value(&raw, json!({})));
        if settings[pref_key].as_bool() == Some(false) {
            return Ok(());
        }
    }
    conn.execute(
        "INSERT INTO notifications(user,kind,body,deck_id) VALUES (?1,?2,?3,?4)",
        params![user, kind, body, deck_id],
    )
    .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    Ok(())
}

fn log_activity(conn: &Connection, deck_id: Option<i64>, actor: &str, action: &str, detail: &str) {
    let _ = conn.execute(
        "INSERT INTO activity(deck_id,actor,action,detail) VALUES (?1,?2,?3,?4)",
        params![deck_id, actor, action, detail],
    );
}

fn list_notifications(conn: &Connection, user: &str, token: Option<&str>, unread_only: bool) -> ApiResult<Value> {
    let mut user = user.trim().to_string();
    if let Some(t) = token.filter(|t| !t.is_empty()) {
        if let Some(session_user) = session_user_opt(conn, t).map_err(|e| bad_request_code("db_error", &e.to_string()))? {
            if user.is_empty() {
                user = session_user;
            } else if user != session_user {
                return Err(forbidden("session token does not match requested user"));
            }
        }
    }
    if user.is_empty() {
        return Err(bad("user or token is required"));
    }
    let sql = if unread_only {
        "SELECT id,user,kind,body,deck_id,read,created_at FROM notifications WHERE user = ?1 AND read = 0 ORDER BY id DESC"
    } else {
        "SELECT id,user,kind,body,deck_id,read,created_at FROM notifications WHERE user = ?1 ORDER BY id DESC"
    };
    let mut stmt = conn.prepare(sql).map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let rows = stmt
        .query_map([&user], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?, "user": r.get::<_, String>(1)?, "kind": r.get::<_, String>(2)?,
                "body": r.get::<_, String>(3)?, "deck_id": r.get::<_, Option<i64>>(4)?,
                "read": r.get::<_, i64>(5)? != 0, "created_at": r.get::<_, String>(6)?
            }))
        })
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let mut notifications = Vec::new();
    for row in rows {
        notifications.push(row.map_err(|e| bad_request_code("db_error", &e.to_string()))?);
    }
    let unread = notifications.iter().filter(|n| n["read"] == false).count();
    Ok(json!({"user": user, "notifications": notifications, "count": notifications.len(), "unread": unread}))
}

fn mark_notifications_read(conn: &Connection, body: &Value) -> ApiResult<Value> {
    let user = require_str(body, "user")?.to_string();
    if body.get("all").and_then(|v| v.as_bool()).unwrap_or(false) {
        let changed = conn
            .execute("UPDATE notifications SET read = 1 WHERE user = ?1", [&user])
            .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
        return Ok(json!({"user": user, "marked_read": changed}));
    }
    let id = body.get("id").and_then(|v| v.as_i64()).ok_or_else(|| bad("id or all=true is required"))?;
    let changed = conn
        .execute("UPDATE notifications SET read = 1 WHERE user = ?1 AND id = ?2", params![user, id])
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    Ok(json!({"user": user, "id": id, "marked_read": changed}))
}

fn list_activity(conn: &Connection, user: Option<&str>) -> ApiResult<Value> {
    let mut stmt = conn
        .prepare("SELECT a.id,a.deck_id,a.actor,a.action,a.detail,a.created_at, d.owner FROM activity a LEFT JOIN decks d ON d.id = a.deck_id WHERE (?1 IS NULL OR d.owner = ?1 OR a.actor = ?1) ORDER BY a.id DESC LIMIT 100")
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let rows = stmt
        .query_map([user], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?, "deck_id": r.get::<_, Option<i64>>(1)?, "actor": r.get::<_, String>(2)?,
                "action": r.get::<_, String>(3)?, "detail": r.get::<_, String>(4)?, "created_at": r.get::<_, String>(5)?,
                "deck_owner": r.get::<_, Option<String>>(6)?
            }))
        })
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let mut activity = Vec::new();
    for row in rows {
        activity.push(row.map_err(|e| bad_request_code("db_error", &e.to_string()))?);
    }
    let count = activity.len();
    Ok(json!({"activity": activity, "count": count}))
}

// ---------------------------------------------------------------------------
// Folder tree, browse, card search
// ---------------------------------------------------------------------------

struct FolderNode {
    name: String,
    path: String,
    deck_count: i64,
    children: Vec<FolderNode>,
}

impl FolderNode {
    fn to_json(&self) -> Value {
        json!({
            "name": self.name, "path": self.path, "deck_count": self.deck_count,
            "children": self.children.iter().map(|c| c.to_json()).collect::<Vec<_>>()
        })
    }
}

fn folder_tree(conn: &Connection, owner: Option<&str>) -> ApiResult<Vec<FolderNode>> {
    let sql = if owner.is_some() {
        "SELECT folder, COUNT(*) FROM decks WHERE owner = ?1 AND folder <> '' GROUP BY folder ORDER BY folder"
    } else {
        "SELECT folder, COUNT(*) FROM decks WHERE folder <> '' GROUP BY folder ORDER BY folder"
    };
    let param: Vec<String> = owner.map(|o| vec![o.to_string()]).unwrap_or_default();
    let mut stmt = conn.prepare(sql).map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let mapped = stmt
        .query_map(params_from_iter(param.iter()), |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let mut raw: Vec<(String, i64)> = Vec::new();
    for row in mapped {
        raw.push(row.map_err(|e| bad_request_code("db_error", &e.to_string()))?);
    }
    fn insert_node(nodes: &mut Vec<FolderNode>, parts: &[&str], full: &str, prefix: &str, count: i64) {
        if parts.is_empty() {
            return;
        }
        let name = parts[0];
        let path = if prefix.is_empty() { name.to_string() } else { format!("{prefix}/{name}") };
        let is_leaf = parts.len() == 1;
        if let Some(existing) = nodes.iter_mut().find(|n| n.name == name) {
            if is_leaf {
                existing.deck_count += count;
            } else {
                insert_node(&mut existing.children, &parts[1..], full, &path, count);
            }
        } else {
            let mut node = FolderNode { name: name.to_string(), path: path.clone(), deck_count: if is_leaf { count } else { 0 }, children: Vec::new() };
            if !is_leaf {
                insert_node(&mut node.children, &parts[1..], full, &path, count);
            }
            nodes.push(node);
        }
    }
    let mut tree: Vec<FolderNode> = Vec::new();
    for (folder, count) in raw {
        let parts: Vec<&str> = folder.split('/').filter(|s| !s.is_empty()).collect();
        insert_node(&mut tree, &parts, &folder, "", count);
    }
    Ok(tree)
}

fn folder_tree_response(conn: &Connection, owner: Option<&str>) -> ApiResult<Value> {
    let tree = folder_tree(conn, owner)?;
    let nodes: Vec<Value> = tree.iter().map(|n| n.to_json()).collect();
    Ok(json!({"owner": owner, "tree": nodes}))
}

fn browse_decks(conn: &Connection, q: Option<&str>) -> ApiResult<Value> {
    let mut query = HashMap::new();
    query.insert("public_only".to_string(), "1".to_string());
    if let Some(q) = q.filter(|s| !s.trim().is_empty()) {
        query.insert("q".to_string(), q.trim().to_string());
    }
    let listed = list_decks(conn, &query, None)?;
    let mut decks = listed["decks"].clone();
    if let Some(arr) = decks.as_array_mut() {
        for d in arr {
            if let Some(id) = d["id"].as_i64() {
                if let Ok(stats) = deck_stats(conn, id) {
                    d["total_cards"] = stats["total_cards"].clone();
                    d["land_count"] = stats["land_count"].clone();
                }
            }
        }
    }
    let count = decks.as_array().map(|a| a.len()).unwrap_or(0);
    Ok(json!({"decks": decks, "count": count, "source": "local-public-decks"}))
}

fn cards_search(conn: &Connection, q: &str) -> ApiResult<Value> {
    let like = format!("%{}%", q.trim());
    let sql = format!("{CARD_SELECT} WHERE name LIKE ?1 ORDER BY name LIMIT 100");
    let mut stmt = conn.prepare(&sql).map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let rows = stmt
        .query_map([like], |r| card_columns(r))
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    let mut data = Vec::new();
    for row in rows {
        let (card, collector, data_raw) = row.map_err(|e| bad_request_code("db_error", &e.to_string()))?;
        data.push(card_search_json(&card, &collector, &data_raw));
    }
    let count = data.len();
    Ok(json!({"object": "list", "total_cards": count, "data": data, "source": "embedded-clean-room-fixture"}))
}

fn card_detail(conn: &Connection, key: &str) -> ApiResult<Value> {
    let card = find_card(conn, key)?;
    let (collector, data_raw): (String, String) = conn
        .query_row("SELECT collector_number, data FROM cards WHERE id = ?1", [&card.id], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    Ok(card_search_json(&card, &collector, &data_raw))
}

// ---------------------------------------------------------------------------
// Import / export
// ---------------------------------------------------------------------------

struct ParsedCard {
    name: String,
    qty: i64,
    board: String,
}

fn strip_set_suffix(name: &str) -> String {
    let trimmed = name.trim();
    if let Some(open) = trimmed.rfind(" (") {
        if trimmed.ends_with(')') {
            return trimmed[..open].trim().to_string();
        }
        if let Some(close) = trimmed[open..].find(')') {
            let after = trimmed[open + close + 1..].trim();
            if after.split_whitespace().count() <= 1 {
                return trimmed[..open].trim().to_string();
            }
        }
    }
    trimmed.to_string()
}

fn parse_deck_text(text: &str) -> Vec<ParsedCard> {
    let mut out = Vec::new();
    let mut board = "main".to_string();
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
            continue;
        }
        let header = line.trim_matches(|c| c == '[' || c == ']').trim_end_matches(':').trim().to_ascii_lowercase();
        match header.as_str() {
            "main" | "mainboard" | "deck" | "decklist" => {
                board = "main".to_string();
                continue;
            }
            "sideboard" | "side" | "side board" => {
                board = "side".to_string();
                continue;
            }
            "maybeboard" | "maybe" | "maybe board" => {
                board = "maybeboard".to_string();
                continue;
            }
            "considering" | "consider" => {
                board = "considering".to_string();
                continue;
            }
            "commander" | "command" | "command zone" => {
                board = "command".to_string();
                continue;
            }
            _ => {}
        }
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.is_empty() {
            continue;
        }
        let (qty, name) = if let Some(q) = parse_qty_token(tokens[0]) {
            (q, tokens[1..].join(" "))
        } else if tokens.len() >= 2 {
            if let Some(q) = parse_qty_token(tokens[tokens.len() - 1]) {
                (q, tokens[..tokens.len() - 1].join(" "))
            } else {
                (1, line.to_string())
            }
        } else {
            (1, line.to_string())
        };
        let name = strip_set_suffix(&name);
        if name.is_empty() || qty <= 0 {
            continue;
        }
        // Ignore lines that are obviously pure section labels.
        if matches!(name.to_ascii_lowercase().as_str(), "sideboard" | "maybeboard" | "commander" | "mainboard" | "considering") {
            continue;
        }
        out.push(ParsedCard { name, qty, board: board.clone() });
    }
    out
}

fn parse_qty_token(token: &str) -> Option<i64> {
    let t = token.trim().trim_end_matches('x').trim_end_matches('X');
    t.parse::<i64>().ok().filter(|q| *q > 0)
}

fn insert_parsed_cards(conn: &Connection, deck_id: i64, parsed: &[ParsedCard]) -> ApiResult<()> {
    for p in parsed {
        let card = find_card(conn, &p.name).map_err(|_| {
            not_found("unknown_card", &format!("card '{}' is not in the local card catalogue", p.name))
        })?;
        validate_board(&p.board)?;
        conn.execute(
            "INSERT INTO deck_cards(deck_id,card_id,qty,board,category,tags,note,finish,condition)
             VALUES (?1,?2,?3,?4,'','[]','','nonfoil','near_mint')
             ON CONFLICT(deck_id,card_id,board,category,finish,condition) DO UPDATE SET qty = deck_cards.qty + excluded.qty",
            params![deck_id, card.id, p.qty, p.board],
        )
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
    }
    Ok(())
}

fn import_deck_text_core(conn: &Connection, owner: &str, text: &str, name: Option<&str>, format: Option<&str>) -> ApiResult<Value> {
    let parsed = parse_deck_text(text);
    if parsed.is_empty() {
        return Err(bad_request_code("empty_decklist", "no card lines were found in the decklist"));
    }
    for p in &parsed {
        if find_card(conn, &p.name).is_err() {
            return Err(not_found("unknown_card", &format!("card '{}' is not in the local card catalogue", p.name)));
        }
    }
    let deck_name = name.filter(|s| !s.is_empty()).unwrap_or("Imported deck");
    let deck = create_deck(conn, &json!({"owner": owner, "name": deck_name, "format": format.unwrap_or("casual")}), Some(owner.to_string()))?;
    let deck_id = deck["id"].as_i64().ok_or_else(|| bad("deck id missing after create"))?;
    insert_parsed_cards(conn, deck_id, &parsed)?;
    save_version(conn, deck_id, "imported_text", owner)?;
    log_activity(conn, Some(deck_id), owner, "imported", "text decklist");
    get_deck(conn, deck_id, None, Some(owner))
}

fn import_deck_json_core(conn: &Connection, owner: &str, data: &Value, name_override: Option<&str>) -> ApiResult<Value> {
    let deck_obj = data.get("deck").unwrap_or(data);
    let name = name_override.filter(|s| !s.is_empty())
        .or_else(|| deck_obj.get("name").and_then(|v| v.as_str()))
        .unwrap_or("Imported deck");
    let format = deck_obj.get("format").and_then(|v| v.as_str()).unwrap_or("casual");
    let visibility = deck_obj.get("visibility").and_then(|v| v.as_str()).unwrap_or("public");
    let description = deck_obj.get("description").and_then(|v| v.as_str()).unwrap_or("");
    let folder = deck_obj.get("folder").and_then(|v| v.as_str()).unwrap_or("");
    let tags = str_list(deck_obj.get("tags"));
    let cards = data.get("cards").and_then(|v| v.as_array()).ok_or_else(|| bad_request_code("bad_deck_json", "deck JSON requires a cards array"))?;
    for c in cards {
        let cname = c.get("name").and_then(|v| v.as_str()).unwrap_or("");
        if cname.is_empty() {
            return Err(bad_request_code("bad_deck_json", "each card requires a name"));
        }
        if find_card(conn, cname).is_err() {
            return Err(not_found("unknown_card", &format!("card '{cname}' is not in the local card catalogue")));
        }
    }
    let deck = create_deck(
        conn,
        &json!({"owner": owner, "name": name, "format": format, "visibility": visibility,
                "description": description, "folder": folder, "tags": tags}),
        Some(owner.to_string()),
    )?;
    let deck_id = deck["id"].as_i64().ok_or_else(|| bad("deck id missing after create"))?;
    for c in cards {
        let card = find_card(conn, c["name"].as_str().unwrap_or(""))?;
        let qty = c.get("quantity").and_then(|v| v.as_i64()).or_else(|| c.get("qty").and_then(|v| v.as_i64())).unwrap_or(1);
        if qty <= 0 {
            continue;
        }
        let board = c.get("board").and_then(|v| v.as_str()).unwrap_or("main");
        validate_board(board)?;
        let finish = c.get("finish").and_then(|v| v.as_str()).unwrap_or("nonfoil");
        validate_finish(finish)?;
        let category = c.get("category").and_then(|v| v.as_str()).unwrap_or("");
        let card_tags = str_list(c.get("tags"));
        let note = c.get("note").and_then(|v| v.as_str()).unwrap_or("");
        let condition = c.get("condition").and_then(|v| v.as_str()).unwrap_or("near_mint");
        conn.execute(
            "INSERT INTO deck_cards(deck_id,card_id,qty,board,category,tags,note,finish,condition)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
             ON CONFLICT(deck_id,card_id,board,category,finish,condition) DO UPDATE SET qty = deck_cards.qty + excluded.qty, tags = excluded.tags, note = excluded.note",
            params![deck_id, card.id, qty, board, category, serde_json::to_string(&card_tags).unwrap(), note, finish, condition],
        )
        .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
        if !category.is_empty() {
            ensure_category(conn, deck_id, category, "");
        }
    }
    if let Some(cats) = data.get("categories").and_then(|v| v.as_array()) {
        for c in cats {
            let cname = c.get("name").and_then(|v| v.as_str()).unwrap_or("");
            if !cname.is_empty() {
                ensure_category(conn, deck_id, cname, c.get("color").and_then(|v| v.as_str()).unwrap_or(""));
            }
        }
    }
    if let Some(rules) = data.get("category_rules").and_then(|v| v.as_array()) {
        for r in rules {
            let category = r.get("category").and_then(|v| v.as_str()).unwrap_or("");
            if category.is_empty() {
                continue;
            }
            let values = str_list(r.get("values"));
            if values.is_empty() {
                continue;
            }
            conn.execute(
                "INSERT INTO category_rules(deck_id,category,operator,field,values_json,color) VALUES (?1,?2,?3,?4,?5,?6)",
                params![deck_id, category, r.get("operator").and_then(|v| v.as_str()).unwrap_or("any"),
                        r.get("field").and_then(|v| v.as_str()).unwrap_or("tag"),
                        serde_json::to_string(&values).unwrap(), r.get("color").and_then(|v| v.as_str()).unwrap_or("")],
            )
            .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
        }
    }
    save_version(conn, deck_id, "imported_json", owner)?;
    log_activity(conn, Some(deck_id), owner, "imported", "json deck");
    get_deck(conn, deck_id, None, Some(owner))
}

fn import_deck_auto(conn: &Connection, owner: &str, raw: &str, name: Option<&str>) -> ApiResult<Value> {
    let trimmed = raw.trim_start();
    if trimmed.starts_with('{') {
        let value: Value = serde_json::from_str(trimmed).map_err(|e| bad_request_code("bad_deck_json", &e.to_string()))?;
        if value.get("object").and_then(|v| v.as_str()) == Some("card") {
            let card = upsert_card_value(conn, &value)?;
            return Ok(json!({"imported": "card", "id": card.id, "name": card.name}));
        }
        if let Some(decks) = value.get("decks").and_then(|v| v.as_array()) {
            let mut out = Vec::new();
            for d in decks {
                out.push(import_deck_json_core(conn, owner, d, None)?);
            }
            return Ok(json!({"imported": "library", "decks": out, "count": out.len()}));
        }
        return import_deck_json_core(conn, owner, &value, name);
    }
    import_deck_text_core(conn, owner, raw, name, None)
}

fn export_deck(conn: &Connection, deck_id: i64) -> ApiResult<Value> {
    let snapshot = deck_snapshot_json(conn, deck_id)?;
    let meta = deck_meta(conn, deck_id)?;
    Ok(json!({
        "schema": EXPORT_SCHEMA, "exported_at": now_iso(),
        "deck": snapshot["deck"], "cards": snapshot["cards"],
        "categories": snapshot["categories"], "category_rules": snapshot["category_rules"],
        "source": "local-clean-room-port", "deck_id": meta.id, "format": meta.format
    }))
}

fn export_deck_text(conn: &Connection, deck_id: i64) -> ApiResult<String> {
    deck_meta(conn, deck_id)?;
    let rows = deck_cards_rows(conn, deck_id)?;
    let mut lines = Vec::new();
    let mut write_board = |board: &str, header: Option<&str>| {
        let mut wrote = false;
        for row in &rows {
            if row["board"].as_str() != Some(board) {
                continue;
            }
            if !wrote {
                if let Some(h) = header {
                    lines.push(h.to_string());
                }
                wrote = true;
            }
            lines.push(format!("{} {}", row["qty"].as_i64().unwrap_or(0), row["name"].as_str().unwrap_or("")));
        }
    };
    write_board("main", None);
    write_board("side", Some("Sideboard"));
    write_board("maybeboard", Some("Maybeboard"));
    write_board("considering", Some("Considering"));
    write_board("command", Some("Commander"));
    Ok(lines.join("\n") + "\n")
}

fn export_library_file(conn: &Connection, path: &Path) -> Result<()> {
    let mut stmt = conn.prepare("SELECT id FROM decks ORDER BY id")?;
    let ids: Vec<i64> = stmt
        .query_map([], |r| r.get(0))?
        .filter_map(|r| r.ok())
        .collect();
    let mut decks = Vec::new();
    for id in ids {
        decks.push(api_anyhow(export_deck(conn, id))?);
    }
    let body = json!({"schema": "archidekt-port-library-v1", "exported_at": now_iso(), "decks": decks, "count": decks.len()});
    std::fs::write(path, serde_json::to_string_pretty(&body)?)?;
    Ok(())
}

fn import_any_file(conn: &Connection, data_dir: &Path, path: &Path) -> Result<()> {
    let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
    record_provenance(data_dir, &format!("user-file:{}", path.display()), &sha256_hex(&bytes), bytes.len())?;
    let raw = String::from_utf8_lossy(&bytes).to_string();
    let trimmed = raw.trim_start();
    if trimmed.starts_with('{') {
        let value: Value = serde_json::from_str(trimmed).context("parse import JSON")?;
        if value.get("object").and_then(|v| v.as_str()) == Some("card") {
            api_anyhow(upsert_card_value(conn, &value))?;
            return Ok(());
        }
        if value.get("cards").is_some() || value.get("decks").is_some() {
            api_anyhow(import_deck_auto(conn, "local", trimmed, None))?;
            return Ok(());
        }
        api_anyhow(upsert_card_value(conn, &value))?;
        return Ok(());
    }
    // JSONL card records.
    let mut imported = 0usize;
    for line in raw.lines().filter(|l| !l.trim().is_empty()) {
        if let Ok(value) = serde_json::from_str::<Value>(line) {
            if value.get("id").and_then(|v| v.as_str()).is_some() && value.get("name").and_then(|v| v.as_str()).is_some() {
                api_anyhow(upsert_card_value(conn, &value))?;
                imported += 1;
            }
        }
    }
    if imported > 0 {
        return Ok(());
    }
    api_anyhow(import_deck_auto(conn, "local", &raw, None))?;
    Ok(())
}

fn fetch_http_text(url: &str) -> Result<String, String> {
    let rest = url.strip_prefix("http://").ok_or_else(|| "only http:// URLs are supported by the local importer".to_string())?;
    let (host_port, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let addr = if host_port.contains(':') { host_port.to_string() } else { format!("{host_port}:80") };
    let mut stream = TcpStream::connect(&addr).map_err(|e| format!("connect failed: {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let req = format!("GET {path} HTTP/1.0\r\nHost: {host_port}\r\nUser-Agent: port-p02-archidekt/0.1\r\n\r\n");
    stream.write_all(req.as_bytes()).map_err(|e| format!("write failed: {e}"))?;
    let mut buf = String::new();
    stream.read_to_string(&mut buf).map_err(|e| format!("read failed: {e}"))?;
    let (headers, body) = buf.split_once("\r\n\r\n").ok_or_else(|| "malformed HTTP response".to_string())?;
    if !headers.lines().next().unwrap_or("").contains(" 200 ") {
        return Err(format!("upstream returned {}", headers.lines().next().unwrap_or("unknown status")));
    }
    Ok(body.to_string())
}

fn import_url(conn: &Connection, data_dir: &Path, body: &Value, allow_network: bool) -> ApiResult<Value> {
    let owner = require_str(body, "owner")?.to_string();
    let url = require_str(body, "url")?.to_string();
    let permission = body.get("permission").and_then(|v| v.as_bool()).unwrap_or(false);
    if !permission {
        return Err((StatusCode::FORBIDDEN, Json(error_json(403, "permission_required", "importing a URL requires explicit permission=true (permission-gated importer)"))));
    }
    let name = opt_str(body, "name");
    if let Some(path) = url.strip_prefix("file://") {
        let bytes = std::fs::read(path).map_err(|e| not_found("url_not_found", &format!("cannot read {path}: {e}")))?;
        record_provenance(data_dir, &format!("url:{url}"), &sha256_hex(&bytes), bytes.len())
            .map_err(|e| bad_request_code("provenance_failed", &e.to_string()))?;
        let raw = String::from_utf8_lossy(&bytes).to_string();
        let mut deck = import_deck_auto(conn, &owner, &raw, name)?;
        deck["imported_from_url"] = json!(url);
        return Ok(deck);
    }
    if url.starts_with("http://") || url.starts_with("https://") {
        if !allow_network {
            return Err((StatusCode::FORBIDDEN, Json(error_json(403, "network_disabled", "network URL import is disabled; start the binary with --allow-network after confirming permission"))));
        }
        if url.starts_with("https://") {
            return Err(bad_request_code("unsupported_scheme", "https import is not available in this lightweight build; use file:// or http:// with permission"));
        }
        let raw = fetch_http_text(&url).map_err(|e| (StatusCode::BAD_GATEWAY, Json(error_json(502, "fetch_failed", &e))))?;
        record_provenance(data_dir, &format!("url:{url}"), &sha256_hex(raw.as_bytes()), raw.len())
            .map_err(|e| bad_request_code("provenance_failed", &e.to_string()))?;
        let mut deck = import_deck_auto(conn, &owner, &raw, name)?;
        deck["imported_from_url"] = json!(url);
        return Ok(deck);
    }
    Err(bad_request_code("unsupported_url", "url must use file://, http:// or https://"))
}

// ---------------------------------------------------------------------------
// HTTP API
// ---------------------------------------------------------------------------

fn respond(result: ApiResult<Value>) -> Response {
    match result {
        Ok(v) => (StatusCode::OK, Json(v)).into_response(),
        Err((status, json)) => (status, json).into_response(),
    }
}

fn query_viewer(conn: &Connection, headers: &HeaderMap, query: &HashMap<String, String>) -> Option<String> {
    let token = header_token(headers).or_else(|| query.get("token").cloned());
    token.and_then(|t| session_user_opt(conn, &t).ok().flatten())
}

fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(http_healthz))
        .route("/", get(http_ui))
        .route("/browse", get(http_ui))
        .route("/share/{token}", get(http_ui))
        .route("/api/register", post(http_register))
        .route("/api/login", post(http_login))
        .route("/api/logout", post(http_logout))
        .route("/api/users/{username}", get(http_user))
        .route("/api/users/{username}/decks", get(http_user_decks))
        .route("/api/users/{username}/settings", post(http_settings))
        .route("/api/decks", get(http_list_decks).post(http_create_deck))
        .route("/api/decks/import", post(http_import_deck))
        .route("/api/decks/{id}", get(http_get_deck).post(http_update_deck))
        .route("/api/decks/{id}/cards", get(http_deck_cards).post(http_add_card))
        .route("/api/decks/{id}/cards/remove", post(http_remove_card))
        .route("/api/decks/{id}/cards/move", post(http_move_card))
        .route("/api/decks/{id}/category-rules", get(http_rules).post(http_add_rule))
        .route("/api/decks/{id}/category-rules/apply", post(http_apply_rules))
        .route("/api/decks/{id}/categories", get(http_categories))
        .route("/api/decks/{id}/stats", get(http_stats))
        .route("/api/decks/{id}/legality", get(http_legality))
        .route("/api/decks/{id}/playtest/start", post(http_playtest_start))
        .route("/api/decks/{id}/playtest/{session}", get(http_playtest_get))
        .route("/api/decks/{id}/playtest/{session}/draw", post(http_playtest_draw))
        .route("/api/decks/{id}/playtest/{session}/play", post(http_playtest_play))
        .route("/api/decks/{id}/playtest/{session}/turn", post(http_playtest_turn))
        .route("/api/decks/{id}/goldfish", get(http_goldfish))
        .route("/api/decks/{id}/versions", get(http_versions))
        .route("/api/decks/{id}/versions/restore", post(http_restore_version))
        .route("/api/decks/{id}/compare/{other}", get(http_compare))
        .route("/api/decks/{id}/diff", get(http_diff))
        .route("/api/decks/{id}/share", post(http_share))
        .route("/api/decks/{id}/comments", get(http_comments).post(http_add_comment))
        .route("/api/decks/{id}/like", post(http_like).delete(http_unlike))
        .route("/api/decks/{id}/fork", post(http_fork))
        .route("/api/decks/{id}/activity", get(http_deck_activity))
        .route("/api/decks/{id}/export", get(http_export_deck))
        .route("/api/share/{token}", get(http_share_get))
        .route("/api/notifications", get(http_notifications))
        .route("/api/notifications/read", post(http_notifications_read))
        .route("/api/activity", get(http_activity))
        .route("/api/folders", get(http_folders))
        .route("/api/browse", get(http_browse))
        .route("/api/cards", get(http_cards))
        .route("/api/cards/{key}", get(http_card))
        .route("/api/collections", get(http_collections).post(http_create_collection))
        .route("/api/collections/{id}", get(http_show_collection))
        .route("/api/collections/{id}/cards", post(http_add_collection_card))
        .route("/api/collections/{id}/import", post(http_import_collection))
        .route("/api/import/url", post(http_import_url))
        .route("/api/meta", get(http_meta))
        .fallback(not_found_route)
        .with_state(state)
}

async fn not_found_route() -> Response {
    (StatusCode::NOT_FOUND, Json(error_json(404, "not_found", "no such route"))).into_response()
}

async fn http_healthz(State(st): State<AppState>) -> Json<Value> {
    let conn = st.db.lock().unwrap();
    let cards: i64 = conn.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0)).unwrap_or(0);
    let decks: i64 = conn.query_row("SELECT COUNT(*) FROM decks", [], |r| r.get(0)).unwrap_or(0);
    Json(health_payload(
        PORT_ID,
        json!({"cards": cards, "decks": decks, "ui_assets": port_ui::asset_count() + 1,
               "routes": 40, "schema": EXPORT_SCHEMA}),
    ))
}

async fn http_meta(State(st): State<AppState>) -> Response {
    let conn = st.db.lock().unwrap();
    let cards: i64 = conn.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0)).unwrap_or(0);
    let decks: i64 = conn.query_row("SELECT COUNT(*) FROM decks", [], |r| r.get(0)).unwrap_or(0);
    respond(Ok(json!({
        "port": PORT_ID, "version": port_core::VERSION, "schema": EXPORT_SCHEMA,
        "fixture_sha256": sha256_hex(FIXTURE_CARDS.as_bytes()), "cards": cards, "decks": decks,
        "ui_assets": port_ui::asset_count() + 1, "clean_room": true,
        "behavior_source": "mtg-platform/docs/port-features/P02-archidekt.md",
        "attribution": "See crates/port-p02-archidekt/NOTICE.md and <data-dir>/provenance.jsonl"
    })))
}

async fn http_ui() -> Response {
    let mut response = (StatusCode::OK, UI_HTML).into_response();
    response.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("text/html; charset=utf-8"));
    response
}

async fn http_register(State(st): State<AppState>, Json(body): Json<Value>) -> Response {
    let conn = st.db.lock().unwrap();
    respond(register(&conn, &body))
}

async fn http_login(State(st): State<AppState>, Json(body): Json<Value>) -> Response {
    let conn = st.db.lock().unwrap();
    respond(login(&conn, &body))
}

async fn http_logout(State(st): State<AppState>, Json(body): Json<Value>) -> Response {
    let conn = st.db.lock().unwrap();
    respond(logout(&conn, &body))
}

async fn http_user(State(st): State<AppState>, AxPath(username): AxPath<String>) -> Response {
    let conn = st.db.lock().unwrap();
    respond(profile(&conn, &username))
}

async fn http_user_decks(
    State(st): State<AppState>,
    AxPath(username): AxPath<String>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let conn = st.db.lock().unwrap();
    let viewer = query_viewer(&conn, &headers, &query);
    respond(public_user_decks(&conn, &username, viewer.as_deref()))
}

async fn http_settings(State(st): State<AppState>, AxPath(username): AxPath<String>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let conn = st.db.lock().unwrap();
    let mut body = body;
    if body.get("token").is_none() {
        if let Some(t) = header_token(&headers) {
            body["token"] = json!(t);
        }
    }
    respond(update_settings(&conn, &username, &body))
}

async fn http_list_decks(State(st): State<AppState>, headers: HeaderMap, Query(query): Query<HashMap<String, String>>) -> Response {
    let conn = st.db.lock().unwrap();
    let viewer = query_viewer(&conn, &headers, &query);
    respond(list_decks(&conn, &query, viewer.as_deref()))
}

async fn http_create_deck(State(st): State<AppState>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let conn = st.db.lock().unwrap();
    let owner = actor_for(&conn, &headers, &body, &["owner"]);
    respond(create_deck(&conn, &body, owner))
}

async fn http_get_deck(
    State(st): State<AppState>,
    AxPath(id): AxPath<i64>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let conn = st.db.lock().unwrap();
    let viewer = query_viewer(&conn, &headers, &query);
    let collection = query.get("collection").and_then(|v| v.parse::<i64>().ok());
    respond(get_deck(&conn, id, collection, viewer.as_deref()))
}

async fn http_update_deck(State(st): State<AppState>, AxPath(id): AxPath<i64>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let conn = st.db.lock().unwrap();
    let actor = actor_for(&conn, &headers, &body, &["owner"]);
    respond(update_deck(&conn, id, &body, actor.as_deref()))
}

async fn http_deck_cards(State(st): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    let conn = st.db.lock().unwrap();
    if let Err(e) = deck_meta(&conn, id) {
        return respond(Err(e));
    }
    match deck_cards_rows(&conn, id) {
        Ok(rows) => respond(Ok(json!({"deck_id": id, "cards": rows, "count": rows.len()}))),
        Err(e) => respond(Err(e)),
    }
}

async fn http_add_card(State(st): State<AppState>, AxPath(id): AxPath<i64>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let conn = st.db.lock().unwrap();
    let actor = actor_for(&conn, &headers, &body, &["owner"]);
    respond(add_card(&conn, id, &body, actor.as_deref()))
}

async fn http_remove_card(State(st): State<AppState>, AxPath(id): AxPath<i64>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let conn = st.db.lock().unwrap();
    let actor = actor_for(&conn, &headers, &body, &["owner"]);
    respond(remove_card(&conn, id, &body, actor.as_deref()))
}

async fn http_move_card(State(st): State<AppState>, AxPath(id): AxPath<i64>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let conn = st.db.lock().unwrap();
    let actor = actor_for(&conn, &headers, &body, &["owner"]);
    respond(move_card(&conn, id, &body, actor.as_deref()))
}

async fn http_rules(State(st): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    let conn = st.db.lock().unwrap();
    respond(list_category_rules(&conn, id))
}

async fn http_add_rule(State(st): State<AppState>, AxPath(id): AxPath<i64>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let conn = st.db.lock().unwrap();
    let actor = actor_for(&conn, &headers, &body, &["owner"]);
    respond(add_category_rule(&conn, id, &body, actor.as_deref()))
}

async fn http_apply_rules(State(st): State<AppState>, AxPath(id): AxPath<i64>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let conn = st.db.lock().unwrap();
    let actor = actor_for(&conn, &headers, &body, &["owner"]);
    respond(apply_category_rules(&conn, id, actor.as_deref()))
}

async fn http_categories(State(st): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    let conn = st.db.lock().unwrap();
    let result = (|| -> ApiResult<Value> {
        deck_meta(&conn, id)?;
        let rows = deck_cards_rows(&conn, id)?;
        let cats = categories_summary(&conn, id, &rows)?;
        Ok(json!({"deck_id": id, "categories": cats}))
    })();
    respond(result)
}

async fn http_stats(State(st): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    let conn = st.db.lock().unwrap();
    respond(deck_stats(&conn, id))
}

async fn http_legality(
    State(st): State<AppState>,
    AxPath(id): AxPath<i64>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let conn = st.db.lock().unwrap();
    let format = query.get("format").cloned().unwrap_or_else(|| "casual".to_string());
    respond(deck_legality(&conn, id, &format))
}

async fn http_playtest_start(State(st): State<AppState>, AxPath(id): AxPath<i64>, Json(body): Json<Value>) -> Response {
    let conn = st.db.lock().unwrap();
    let seed = body.get("seed").and_then(|v| v.as_u64()).unwrap_or(42);
    let hand_size = body.get("hand_size").and_then(|v| v.as_u64()).unwrap_or(7) as usize;
    respond(playtest_start(&conn, id, seed, hand_size))
}

async fn http_playtest_get(State(st): State<AppState>, AxPath((id, session)): AxPath<(i64, String)>) -> Response {
    let conn = st.db.lock().unwrap();
    respond(playtest_get(&conn, id, &session))
}

async fn http_playtest_draw(State(st): State<AppState>, AxPath((id, session)): AxPath<(i64, String)>) -> Response {
    let conn = st.db.lock().unwrap();
    respond(playtest_draw(&conn, id, &session))
}

async fn http_playtest_play(State(st): State<AppState>, AxPath((id, session)): AxPath<(i64, String)>, Json(body): Json<Value>) -> Response {
    let conn = st.db.lock().unwrap();
    let card = body.get("card").and_then(|v| v.as_str()).unwrap_or("");
    if card.is_empty() {
        return respond(Err(bad("card is required")));
    }
    respond(playtest_play(&conn, id, &session, card))
}

async fn http_playtest_turn(State(st): State<AppState>, AxPath((id, session)): AxPath<(i64, String)>) -> Response {
    let conn = st.db.lock().unwrap();
    respond(playtest_next_turn(&conn, id, &session))
}

async fn http_goldfish(
    State(st): State<AppState>,
    AxPath(id): AxPath<i64>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let conn = st.db.lock().unwrap();
    let seed = query.get("seed").and_then(|v| v.parse::<u64>().ok()).unwrap_or(42);
    let turns = query.get("turns").and_then(|v| v.parse::<u32>().ok()).unwrap_or(5);
    respond(goldfish(&conn, id, seed, turns))
}

async fn http_versions(State(st): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    let conn = st.db.lock().unwrap();
    respond(version_list(&conn, id))
}

async fn http_restore_version(State(st): State<AppState>, AxPath(id): AxPath<i64>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let conn = st.db.lock().unwrap();
    let actor = actor_for(&conn, &headers, &body, &["owner"]);
    let version = body.get("version").and_then(|v| v.as_i64()).unwrap_or(0);
    if version <= 0 {
        return respond(Err(bad("version is required")));
    }
    respond(restore_version(&conn, id, version, actor.as_deref()))
}

async fn http_compare(State(st): State<AppState>, AxPath((id, other)): AxPath<(i64, i64)>) -> Response {
    let conn = st.db.lock().unwrap();
    respond(compare_decks(&conn, id, other))
}

async fn http_diff(
    State(st): State<AppState>,
    AxPath(id): AxPath<i64>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let conn = st.db.lock().unwrap();
    let from = query.get("from").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
    let to = query.get("to").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
    if from <= 0 || to <= 0 {
        return respond(Err(bad("from and to version numbers are required")));
    }
    respond(diff_versions(&conn, id, from, to))
}

async fn http_share(State(st): State<AppState>, AxPath(id): AxPath<i64>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let conn = st.db.lock().unwrap();
    let actor = actor_for(&conn, &headers, &body, &["owner"]);
    respond(share_deck(&conn, id, actor.as_deref()))
}

async fn http_share_get(State(st): State<AppState>, AxPath(token): AxPath<String>) -> Response {
    let conn = st.db.lock().unwrap();
    respond(get_share(&conn, &token))
}

async fn http_comments(State(st): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    let conn = st.db.lock().unwrap();
    respond(list_comments(&conn, id))
}

async fn http_add_comment(State(st): State<AppState>, AxPath(id): AxPath<i64>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let conn = st.db.lock().unwrap();
    let mut body = body;
    if let Some(actor) = actor_for(&conn, &headers, &body, &["user", "author"]) {
        body["user"] = json!(actor);
    }
    respond(add_comment(&conn, id, &body))
}

async fn http_like(State(st): State<AppState>, AxPath(id): AxPath<i64>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let conn = st.db.lock().unwrap();
    let user = actor_for(&conn, &headers, &body, &["user"]).unwrap_or_default();
    respond(like_deck(&conn, id, &user))
}

async fn http_unlike(
    State(st): State<AppState>,
    AxPath(id): AxPath<i64>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let conn = st.db.lock().unwrap();
    let user = query_viewer(&conn, &headers, &query)
        .or_else(|| query.get("user").cloned())
        .unwrap_or_default();
    respond(unlike_deck(&conn, id, &user))
}

async fn http_fork(State(st): State<AppState>, AxPath(id): AxPath<i64>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let conn = st.db.lock().unwrap();
    let mut body = body;
    if let Some(actor) = actor_for(&conn, &headers, &body, &["new_owner", "user"]) {
        body["new_owner"] = json!(actor);
    }
    respond(fork_deck(&conn, id, &body))
}

async fn http_deck_activity(State(st): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    let conn = st.db.lock().unwrap();
    respond((|| -> ApiResult<Value> {
        let meta = deck_meta(&conn, id)?;
        let all = list_activity(&conn, None)?;
        let filtered: Vec<Value> = all["activity"].as_array().cloned().unwrap_or_default()
            .into_iter().filter(|a| a["deck_id"].as_i64() == Some(id)).collect();
        Ok(json!({"deck_id": id, "owner": meta.owner, "activity": filtered}))
    })())
}

async fn http_export_deck(
    State(st): State<AppState>,
    AxPath(id): AxPath<i64>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let conn = st.db.lock().unwrap();
    let shape = query.get("shape").map(|s| s.as_str()).unwrap_or("json");
    if shape.eq_ignore_ascii_case("text") {
        match export_deck_text(&conn, id) {
            Ok(text) => {
                let mut response = (StatusCode::OK, text).into_response();
                response.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain; charset=utf-8"));
                response
            }
            Err(e) => respond(Err(e)),
        }
    } else {
        respond(export_deck(&conn, id))
    }
}

async fn http_notifications(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let conn = st.db.lock().unwrap();
    let token = header_token(&headers).or_else(|| query.get("token").cloned());
    let user = query.get("user").cloned().unwrap_or_default();
    let unread_only = query.get("unread").is_some_and(|v| v == "1" || v == "true");
    respond(list_notifications(&conn, &user, token.as_deref(), unread_only))
}

async fn http_notifications_read(State(st): State<AppState>, Json(body): Json<Value>) -> Response {
    let conn = st.db.lock().unwrap();
    respond(mark_notifications_read(&conn, &body))
}

async fn http_activity(State(st): State<AppState>, Query(query): Query<HashMap<String, String>>) -> Response {
    let conn = st.db.lock().unwrap();
    respond(list_activity(&conn, query.get("user").map(|s| s.as_str()).filter(|s| !s.is_empty())))
}

async fn http_folders(State(st): State<AppState>, Query(query): Query<HashMap<String, String>>) -> Response {
    let conn = st.db.lock().unwrap();
    respond(folder_tree_response(&conn, query.get("owner").map(|s| s.as_str()).filter(|s| !s.is_empty())))
}

async fn http_browse(State(st): State<AppState>, Query(query): Query<HashMap<String, String>>) -> Response {
    let conn = st.db.lock().unwrap();
    respond(browse_decks(&conn, query.get("q").map(|s| s.as_str())))
}

async fn http_cards(State(st): State<AppState>, Query(query): Query<HashMap<String, String>>) -> Response {
    let conn = st.db.lock().unwrap();
    respond(cards_search(&conn, query.get("q").map(|s| s.as_str()).unwrap_or("")))
}

async fn http_card(State(st): State<AppState>, AxPath(key): AxPath<String>) -> Response {
    let conn = st.db.lock().unwrap();
    respond(card_detail(&conn, &key))
}

async fn http_collections(State(st): State<AppState>, Query(query): Query<HashMap<String, String>>) -> Response {
    let conn = st.db.lock().unwrap();
    let result = (|| -> ApiResult<Value> {
        let mut sql = String::from("SELECT c.id,c.owner,c.name,c.created_at, COALESCE((SELECT SUM(qty) FROM collection_cards cc WHERE cc.collection_id=c.id),0) FROM collections c");
        let mut params_vec: Vec<String> = Vec::new();
        if let Some(owner) = query.get("owner").filter(|s| !s.is_empty()) {
            sql.push_str(" WHERE c.owner = ?");
            params_vec.push(owner.clone());
        }
        sql.push_str(" ORDER BY c.id");
        let mut stmt = conn.prepare(&sql).map_err(|e| bad_request_code("db_error", &e.to_string()))?;
        let rows = stmt
            .query_map(params_from_iter(params_vec.iter()), |r| {
                Ok(json!({"id": r.get::<_, i64>(0)?, "owner": r.get::<_, String>(1)?, "name": r.get::<_, String>(2)?,
                          "created_at": r.get::<_, String>(3)?, "total_qty": r.get::<_, i64>(4)?}))
            })
            .map_err(|e| bad_request_code("db_error", &e.to_string()))?;
        let mut collections = Vec::new();
        for row in rows {
            collections.push(row.map_err(|e| bad_request_code("db_error", &e.to_string()))?);
        }
        Ok(json!({"collections": collections, "count": collections.len()}))
    })();
    respond(result)
}

async fn http_create_collection(State(st): State<AppState>, Json(body): Json<Value>) -> Response {
    let conn = st.db.lock().unwrap();
    respond(create_collection(&conn, &body))
}

async fn http_show_collection(State(st): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    let conn = st.db.lock().unwrap();
    respond(show_collection(&conn, id))
}

async fn http_add_collection_card(State(st): State<AppState>, AxPath(id): AxPath<i64>, Json(body): Json<Value>) -> Response {
    let conn = st.db.lock().unwrap();
    respond(add_collection_card(&conn, id, &body))
}

async fn http_import_collection(State(st): State<AppState>, AxPath(id): AxPath<i64>, Json(body): Json<Value>) -> Response {
    let conn = st.db.lock().unwrap();
    match body.get("text").and_then(|v| v.as_str()) {
        Some(text) => respond(import_collection_text(&conn, id, text)),
        None => respond(Err(bad("text is required"))),
    }
}

async fn http_import_deck(State(st): State<AppState>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let conn = st.db.lock().unwrap();
    let owner = actor_for(&conn, &headers, &body, &["owner"]).unwrap_or_else(|| "local".to_string());
    let shape = body.get("shape").and_then(|v| v.as_str()).unwrap_or("auto");
    let name = opt_str(&body, "name");
    let result = match shape {
        "text" => body.get("data").and_then(|v| v.as_str())
            .ok_or_else(|| bad("data text is required"))
            .and_then(|text| import_deck_text_core(&conn, &owner, text, name, opt_str(&body, "format"))),
        "json" => body.get("data")
            .map(|data| {
                if let Some(s) = data.as_str() {
                    serde_json::from_str::<Value>(s).map_err(|e| bad_request_code("bad_deck_json", &e.to_string()))
                } else {
                    Ok(data.clone())
                }
                .and_then(|v| import_deck_json_core(&conn, &owner, &v, name))
            })
            .unwrap_or_else(|| Err(bad("data is required"))),
        _ => body.get("data").and_then(|v| v.as_str())
            .ok_or_else(|| bad("data is required"))
            .and_then(|raw| import_deck_auto(&conn, &owner, raw, name)),
    };
    respond(result)
}

async fn http_import_url(State(st): State<AppState>, Json(body): Json<Value>) -> Response {
    let conn = st.db.lock().unwrap();
    let result = import_url_http(&conn, &body, st.allow_network);
    respond(result)
}

fn import_url_http(conn: &Connection, body: &Value, allow_network: bool) -> ApiResult<Value> {
    // Determine data dir from the SQLite database path.
    let db_path: Option<String> = conn
        .query_row("PRAGMA database_list", [], |r| r.get::<_, String>(2))
        .optional()
        .unwrap_or(None);
    let data_dir = db_path
        .as_deref()
        .and_then(|p| Path::new(p).parent())
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    import_url(conn, &data_dir, body, allow_network)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db() -> (Connection, tempfile::TempDir) {
        let dir = tempfile::TempDir::new().unwrap();
        let conn = open_db(dir.path(), &[MIGRATION]).unwrap();
        seed_cards(&conn, dir.path()).unwrap();
        (conn, dir)
    }

    fn seat_user(conn: &Connection, username: &str) -> String {
        register(conn, &json!({"username": username, "password": "pw", "display_name": format!("{username} display")})).unwrap();
        login(conn, &json!({"username": username, "password": "pw"})).unwrap()["token"].as_str().unwrap().to_string()
    }

    fn make_deck(conn: &Connection, owner: &str, name: &str) -> i64 {
        create_deck(conn, &json!({"owner": owner, "name": name}), Some(owner.to_string())).unwrap()["id"].as_i64().unwrap()
    }

    #[test]
    fn p02_boards_multiple() {
        let (conn, _d) = temp_db();
        let deck = make_deck(&conn, "alice", "Boards deck");
        for (card, board, qty) in [
            ("Abrupt Decay", "main", 4),
            ("Mesa Enchantress", "side", 2),
            ("Whir of Invention", "maybeboard", 1),
            ("Pteramander", "considering", 1),
            ("Mine Security", "command", 1),
        ] {
            add_card(&conn, deck, &json!({"name": card, "qty": qty, "board": board}), Some("alice")).unwrap();
        }
        let view = get_deck(&conn, deck, None, Some("alice")).unwrap();
        let boards: Vec<String> = view["cards"].as_array().unwrap().iter().map(|c| c["board"].as_str().unwrap().to_string()).collect();
        for board in ["main", "side", "maybeboard", "considering", "command"] {
            assert!(boards.contains(&board.to_string()), "missing board {board}");
        }
        assert_eq!(view["cards"].as_array().unwrap().len(), 5);
        // Moving a card between boards and removing from a board.
        let moved = move_card(&conn, deck, &json!({"name": "Mesa Enchantress", "from_board": "side", "to_board": "main"}), Some("alice")).unwrap();
        assert!(moved["cards"].as_array().unwrap().iter().any(|c| c["name"] == "Mesa Enchantress" && c["board"] == "main"));
        let err = add_card(&conn, deck, &json!({"name": "Abrupt Decay", "board": "bogus"}), Some("alice")).unwrap_err();
        assert_eq!(err.1.0["code"], "bad_board");
    }

    #[test]
    fn p02_categories_conditions() {
        let (conn, _d) = temp_db();
        let deck = make_deck(&conn, "alice", "Condition deck");
        add_card(&conn, deck, &json!({"name": "Abrupt Decay", "qty": 1, "tags": ["removal", "instant"]}), Some("alice")).unwrap();
        add_card(&conn, deck, &json!({"name": "Mesa Enchantress", "qty": 1, "tags": ["removal"]}), Some("alice")).unwrap();
        add_card(&conn, deck, &json!({"name": "Swarmyard", "qty": 1, "tags": ["land"]}), Some("alice")).unwrap();

        // any: one of the values matches
        add_category_rule(&conn, deck, &json!({"category": "Answers", "operator": "any", "field": "tag", "values": ["removal"], "color": "#cc3333"}), Some("alice")).unwrap();
        // all: both tags must match
        add_category_rule(&conn, deck, &json!({"category": "Instants Removal", "operator": "all", "field": "tag", "values": ["removal", "instant"]}), Some("alice")).unwrap();
        // none: no value matches
        add_category_rule(&conn, deck, &json!({"category": "Nonland", "operator": "none", "field": "type", "values": ["land"]}), Some("alice")).unwrap();
        let applied = apply_category_rules(&conn, deck, Some("alice")).unwrap();
        assert_eq!(applied["matched"], 2);
        let view = get_deck(&conn, deck, None, Some("alice")).unwrap();
        let cat_of = |name: &str| view["cards"].as_array().unwrap().iter().find(|c| c["name"] == name).unwrap()["category"].as_str().unwrap().to_string();
        // First matching rule wins in insertion order: Abrupt Decay matches Answers first.
        assert_eq!(cat_of("Abrupt Decay"), "Answers");
        assert_eq!(cat_of("Mesa Enchantress"), "Answers");
        // Swarmyard is a land, so the "none of type land" rule does not match it.
        assert_eq!(cat_of("Swarmyard"), "");

        // Direct evaluator check of any/all/none semantics.
        let card = find_card(&conn, "Abrupt Decay").unwrap();
        let tags = vec!["removal".to_string(), "instant".to_string()];
        let any_rule = Rule { category: "x".into(), operator: "any".into(), field: "tag".into(), values: vec!["removal".into(), "missing".into()], color: String::new() };
        let all_rule = Rule { category: "x".into(), operator: "all".into(), field: "tag".into(), values: vec!["removal".into(), "instant".into()], color: String::new() };
        let all_missing = Rule { category: "x".into(), operator: "all".into(), field: "tag".into(), values: vec!["removal".into(), "missing".into()], color: String::new() };
        let none_rule = Rule { category: "x".into(), operator: "none".into(), field: "tag".into(), values: vec!["land".into()], color: String::new() };
        assert!(rule_matches(&card, &tags, &any_rule));
        assert!(rule_matches(&card, &tags, &all_rule));
        assert!(!rule_matches(&card, &tags, &all_missing));
        assert!(rule_matches(&card, &tags, &none_rule));
        assert!(!rule_matches(&card, &tags, &Rule { category: "x".into(), operator: "none".into(), field: "tag".into(), values: vec!["removal".into()], color: String::new() }));
    }

    #[test]
    fn p02_tags_notes_custom_categories() {
        let (conn, _d) = temp_db();
        let deck = make_deck(&conn, "alice", "Tags deck");
        add_card(&conn, deck, &json!({"name": "Whir of Invention", "qty": 2, "category": "Custom Artifacts", "tags": ["tutor", "combo"], "note": "fetch Engine"}), Some("alice")).unwrap();
        let view = get_deck(&conn, deck, None, Some("alice")).unwrap();
        let card = view["cards"].as_array().unwrap().iter().find(|c| c["name"] == "Whir of Invention").unwrap();
        assert_eq!(card["tags"], json!(["tutor", "combo"]));
        assert_eq!(card["note"], "fetch Engine");
        assert_eq!(card["category"], "Custom Artifacts");
        let cats = view["categories"].as_array().unwrap();
        assert!(cats.iter().any(|c| c["name"] == "Custom Artifacts" && c["card_count"] == 2));
        let removed = remove_card(&conn, deck, &json!({"name": "Whir of Invention"}), Some("alice")).unwrap();
        assert_eq!(removed["cards"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn p02_collection_owned_matching() {
        let (conn, _d) = temp_db();
        let coll = create_collection(&conn, &json!({"owner": "alice", "name": "Binder"})).unwrap();
        let id = coll["id"].as_i64().unwrap();
        add_collection_card(&conn, id, &json!({"name": "Abrupt Decay", "qty": 2})).unwrap();
        add_collection_card(&conn, id, &json!({"name": "mesa enchantress", "qty": 1, "finish": "foil"})).unwrap();
        let deck = make_deck(&conn, "alice", "Owned deck");
        add_card(&conn, deck, &json!({"name": "Abrupt Decay", "qty": 4}), Some("alice")).unwrap();
        add_card(&conn, deck, &json!({"name": "Mesa Enchantress", "qty": 1}), Some("alice")).unwrap();
        let view = get_deck(&conn, deck, Some(id), Some("alice")).unwrap();
        let cards = view["cards"].as_array().unwrap();
        let decay = cards.iter().find(|c| c["name"] == "Abrupt Decay").unwrap();
        assert_eq!(decay["owned_qty"], 2);
        assert_eq!(decay["owned"], false);
        let mesa = cards.iter().find(|c| c["name"] == "Mesa Enchantress").unwrap();
        assert_eq!(mesa["owned_qty"], 1);
        assert_eq!(mesa["owned"], true);
        assert_eq!(view["ownership"]["total_cards"], 5);
        assert_eq!(view["ownership"]["owned_cards"], 3);
        assert_eq!(view["ownership"]["missing_cards"], 2);
        assert_eq!(view["ownership"]["percent_owned"], 60.0);
        // Removing from collection updates matches; collection import parses text.
        add_collection_card(&conn, id, &json!({"name": "Abrupt Decay", "qty": 2})).unwrap();
        let view2 = get_deck(&conn, deck, Some(id), Some("alice")).unwrap();
        let decay2 = view2["cards"].as_array().unwrap().iter().find(|c| c["name"] == "Abrupt Decay").unwrap();
        assert_eq!(decay2["owned"], true);
        let imported = import_collection_text(&conn, id, "1 Swarmyard\n2 Whir of Invention\n").unwrap();
        assert!(imported["cards"].as_array().unwrap().iter().any(|c| c["name"] == "Swarmyard" && c["qty"] == 1));
    }

    #[test]
    fn p02_owned_indicators() {
        let (conn, _d) = temp_db();
        let coll = create_collection(&conn, &json!({"owner": "alice", "name": "Owned"})).unwrap()["id"].as_i64().unwrap();
        add_collection_card(&conn, coll, &json!({"name": "Swarmyard", "qty": 1})).unwrap();
        let deck = make_deck(&conn, "alice", "Indicator deck");
        add_card(&conn, deck, &json!({"name": "Swarmyard", "qty": 2}), Some("alice")).unwrap();
        add_card(&conn, deck, &json!({"name": "Abrupt Decay", "qty": 1}), Some("alice")).unwrap();
        let view = get_deck(&conn, deck, Some(coll), Some("alice")).unwrap();
        for card in view["cards"].as_array().unwrap() {
            assert!(card.get("owned").is_some(), "owned indicator missing on {}", card["name"]);
            assert!(card.get("owned_qty").is_some());
            if card["name"] == "Swarmyard" {
                assert_eq!(card["owned_qty"], 1);
                assert_eq!(card["owned"], false);
            } else {
                assert_eq!(card["owned"], false);
                assert_eq!(card["owned_qty"], 0);
            }
        }
        assert_eq!(view["ownership"]["percent_owned"], 33.3);
    }

    #[test]
    fn p02_prices_vendors_total() {
        let (conn, _d) = temp_db();
        let deck = make_deck(&conn, "alice", "Price deck");
        add_card(&conn, deck, &json!({"name": "Abrupt Decay", "qty": 2}), Some("alice")).unwrap();
        add_card(&conn, deck, &json!({"name": "Mesa Enchantress", "qty": 1}), Some("alice")).unwrap();
        add_card(&conn, deck, &json!({"name": "Swarmyard", "qty": 1}), Some("alice")).unwrap();
        let view = get_deck(&conn, deck, None, Some("alice")).unwrap();
        // TCGPlayer USD: 2*1.89 + 0.55 = 4.33; Cardmarket EUR: 2*2.23 + 0.54 = 5.00; MTGO has no tix fixture.
        assert_eq!(view["totals"]["tcgplayer"]["total"], 4.33);
        assert_eq!(view["totals"]["tcgplayer"]["missing_prices"], 1);
        assert_eq!(view["totals"]["cardmarket"]["total"], 5.0);
        assert_eq!(view["totals"]["mtgo"]["total"], 0.0);
        assert_eq!(view["totals"]["cardkingdom"]["total"], 0.0);
        let decay = view["cards"].as_array().unwrap().iter().find(|c| c["name"] == "Abrupt Decay").unwrap();
        assert_eq!(decay["prices"]["tcgplayer"], 1.89);
        assert_eq!(decay["prices"]["cardmarket"], 2.23);
        assert!(decay["prices"]["cardkingdom"].is_null());
        // Foil pricing uses foil fields only.
        add_card(&conn, deck, &json!({"name": "Pteramander", "qty": 1, "finish": "foil"}), Some("alice")).unwrap();
        let view2 = get_deck(&conn, deck, None, Some("alice")).unwrap();
        let pter = view2["cards"].as_array().unwrap().iter().find(|c| c["name"] == "Pteramander").unwrap();
        assert_eq!(pter["prices"]["tcgplayer"], 7.46);
        assert_eq!(pter["prices"]["cardmarket"], 6.77);
    }

    #[test]
    fn p02_stats_curve_types_pips() {
        let (conn, _d) = temp_db();
        let deck = make_deck(&conn, "alice", "Stats deck");
        add_card(&conn, deck, &json!({"name": "Abrupt Decay", "qty": 4}), Some("alice")).unwrap();
        add_card(&conn, deck, &json!({"name": "Mesa Enchantress", "qty": 2}), Some("alice")).unwrap();
        add_card(&conn, deck, &json!({"name": "Swarmyard", "qty": 4}), Some("alice")).unwrap();
        add_card(&conn, deck, &json!({"name": "Whir of Invention", "qty": 1}), Some("alice")).unwrap();
        let stats = deck_stats(&conn, deck).unwrap();
        assert_eq!(stats["total_cards"], 11);
        assert_eq!(stats["land_count"], 4);
        assert_eq!(stats["nonland_count"], 7);
        assert_eq!(stats["average_cmc"], 2.43); // (4*2 + 2*3 + 1*3) / 7 = 17/7
        assert_eq!(stats["mana_curve"]["2"], 4);
        assert_eq!(stats["mana_curve"]["3"], 3);
        assert_eq!(stats["types"]["Creature"], 2);
        assert_eq!(stats["types"]["Instant"], 5);
        assert_eq!(stats["types"]["Land"], 4);
        assert_eq!(stats["pips"]["B"], 4); // 4x {B}{G}
        assert_eq!(stats["pips"]["G"], 4);
        assert_eq!(stats["pips"]["W"], 4);
        assert_eq!(stats["pips"]["U"], 3);
        assert_eq!(stats["color_identity"]["B"], 4);
        assert_eq!(stats["board_counts"]["main"], 11);
    }

    #[test]
    fn p02_legality_formats_errors() {
        let (conn, _d) = temp_db();
        let deck = make_deck(&conn, "alice", "Legal deck");
        // Add a synthetic user-supplied basic land so a 60-card modern deck is buildable in the test.
        upsert_card_value(&conn, &json!({
            "id": "test-basic-forest", "name": "Forest", "mana_cost": "", "cmc": 0.0,
            "colors": [], "color_identity": ["G"], "type_line": "Basic Land — Forest",
            "oracle_text": "({T}: Add {G}.)", "rarity": "common", "set": "test",
            "collector_number": "1", "legalities": {"modern": "legal", "legacy": "legal", "vintage": "legal", "commander": "legal", "standard": "legal", "pioneer": "legal", "pauper": "legal"},
            "prices": {}
        })).unwrap();
        add_card(&conn, deck, &json!({"name": "Abrupt Decay", "qty": 4}), Some("alice")).unwrap();
        add_card(&conn, deck, &json!({"name": "Mesa Enchantress", "qty": 4}), Some("alice")).unwrap();
        add_card(&conn, deck, &json!({"name": "Whir of Invention", "qty": 4}), Some("alice")).unwrap();
        add_card(&conn, deck, &json!({"name": "Pteramander", "qty": 4}), Some("alice")).unwrap();
        add_card(&conn, deck, &json!({"name": "Swarmyard", "qty": 4}), Some("alice")).unwrap();
        add_card(&conn, deck, &json!({"name": "Forest", "qty": 40}), Some("alice")).unwrap();
        let legal = deck_legality(&conn, deck, "modern").unwrap();
        assert_eq!(legal["legal"], true, "modern deck should be legal: {legal}");
        assert_eq!(legal["card_count"], 60);
        assert!(legal["errors"].as_array().unwrap().is_empty());

        // Standard: fixture cards are not standard-legal -> named illegal_card errors.
        let standard = deck_legality(&conn, deck, "standard").unwrap();
        assert_eq!(standard["legal"], false);
        assert!(standard["errors"].as_array().unwrap().iter().any(|e| e["code"] == "illegal_card" && e["card"] == "Abrupt Decay"));

        // Too many copies of a non-basic card.
        let deck2 = make_deck(&conn, "alice", "Too many");
        add_card(&conn, deck2, &json!({"name": "Abrupt Decay", "qty": 5}), Some("alice")).unwrap();
        let res = deck_legality(&conn, deck2, "modern").unwrap();
        assert_eq!(res["legal"], false);
        assert!(res["errors"].as_array().unwrap().iter().any(|e| e["code"] == "too_many_copies" && e["card"] == "Abrupt Decay" && e["allowed"] == 4));
        assert!(res["errors"].as_array().unwrap().iter().any(|e| e["code"] == "too_few_cards"));

        // Commander requires a legendary creature commander on the command board.
        let cmd = make_deck(&conn, "alice", "Commander deck");
        add_card(&conn, cmd, &json!({"name": "Abrupt Decay", "qty": 1}), Some("alice")).unwrap();
        let res = deck_legality(&conn, cmd, "commander").unwrap();
        assert!(res["errors"].as_array().unwrap().iter().any(|e| e["code"] == "missing_commander"));
        // Bad format returns named error.
        let err = deck_legality(&conn, cmd, "nonsense").unwrap_err();
        assert_eq!(err.1.0["code"], "bad_format");
        // Named error messages are present.
        assert!(standard["errors"].as_array().unwrap()[0]["message"].as_str().unwrap().len() > 5);
    }

    #[test]
    fn p02_playtest_goldfish() {
        let (conn, _d) = temp_db();
        let deck = make_deck(&conn, "alice", "Playtest deck");
        add_card(&conn, deck, &json!({"name": "Abrupt Decay", "qty": 4}), Some("alice")).unwrap();
        add_card(&conn, deck, &json!({"name": "Mesa Enchantress", "qty": 4}), Some("alice")).unwrap();
        add_card(&conn, deck, &json!({"name": "Swarmyard", "qty": 4}), Some("alice")).unwrap();
        let started = playtest_start(&conn, deck, 42, 7).unwrap();
        let session = started["id"].as_str().unwrap().to_string();
        assert_eq!(started["state"]["hand"].as_array().unwrap().len(), 7);
        assert_eq!(started["state"]["library"].as_array().unwrap().len(), 5);
        assert_eq!(started["state"]["turn"], 1);
        let hand_card = started["state"]["hand"][0].as_str().unwrap().to_string();
        let drawn = playtest_draw(&conn, deck, &session).unwrap();
        assert!(drawn["drawn"].is_string());
        assert_eq!(drawn["state"]["library"].as_array().unwrap().len(), 4);
        assert_eq!(drawn["state"]["hand"].as_array().unwrap().len(), 8);
        let played = playtest_play(&conn, deck, &session, &hand_card).unwrap();
        assert_eq!(played["played"], hand_card);
        assert_eq!(played["state"]["hand"].as_array().unwrap().len(), 7);
        assert_eq!(played["state"]["battlefield"].as_array().unwrap().len(), 1);
        let turned = playtest_next_turn(&conn, deck, &session).unwrap();
        assert_eq!(turned["state"]["turn"], 2);
        let err = playtest_play(&conn, deck, &session, "Not In Hand").unwrap_err();
        assert_eq!(err.1.0["code"], "not_in_hand");

        // Deterministic goldfish: same seed yields identical transcript, 5 turns draws 5, lands played.
        let g1 = goldfish(&conn, deck, 42, 5).unwrap();
        let g2 = goldfish(&conn, deck, 42, 5).unwrap();
        assert_eq!(g1, g2);
        assert_eq!(g1["opening_hand_size"], 7);
        assert_eq!(g1["turns"], 5);
        assert_eq!(g1["cards_drawn"], 12);
        assert_eq!(g1["library_remaining"], 0);
        assert!(g1["lands_played"].as_i64().unwrap() >= 1);
        assert_eq!(g1["turn_log"].as_array().unwrap().len(), 5);
        let empty = make_deck(&conn, "alice", "Empty deck");
        let err = goldfish(&conn, empty, 1, 3).unwrap_err();
        assert_eq!(err.1.0["code"], "empty_deck");
    }

    #[test]
    fn p02_compare_diff_versions() {
        let (conn, _d) = temp_db();
        let a = make_deck(&conn, "alice", "Deck A");
        add_card(&conn, a, &json!({"name": "Abrupt Decay", "qty": 2}), Some("alice")).unwrap();
        add_card(&conn, a, &json!({"name": "Swarmyard", "qty": 1}), Some("alice")).unwrap();
        let b = make_deck(&conn, "alice", "Deck B");
        add_card(&conn, b, &json!({"name": "Abrupt Decay", "qty": 4}), Some("alice")).unwrap();
        add_card(&conn, b, &json!({"name": "Whir of Invention", "qty": 1}), Some("alice")).unwrap();
        let cmp = compare_decks(&conn, a, b).unwrap();
        assert_eq!(cmp["identical"], false);
        assert!(cmp["added"].as_array().unwrap().iter().any(|x| x["name"] == "Whir of Invention"));
        assert!(cmp["removed"].as_array().unwrap().iter().any(|x| x["name"] == "Swarmyard"));
        assert!(cmp["changed"].as_array().unwrap().iter().any(|x| x["name"] == "Abrupt Decay" && x["a_qty"] == 2 && x["b_qty"] == 4));
        // versions diff v1 -> latest
        let versions = version_list(&conn, a).unwrap();
        let v1 = versions["versions"][0]["version"].as_i64().unwrap();
        let latest = versions["versions"].as_array().unwrap().last().unwrap()["version"].as_i64().unwrap();
        let diff = diff_versions(&conn, a, v1, latest).unwrap();
        assert!(diff["added"].as_array().unwrap().iter().any(|x| x["name"] == "Abrupt Decay" && x["qty"] == 2));
        assert_eq!(diff_versions(&conn, a, latest, latest).unwrap()["added"], json!([]));
    }

    #[test]
    fn p02_versions_restore() {
        let (conn, _d) = temp_db();
        let deck = make_deck(&conn, "alice", "History deck");
        add_card(&conn, deck, &json!({"name": "Abrupt Decay", "qty": 2}), Some("alice")).unwrap();
        let v2 = version_list(&conn, deck).unwrap()["versions"].as_array().unwrap().last().unwrap()["version"].as_i64().unwrap();
        add_card(&conn, deck, &json!({"name": "Whir of Invention", "qty": 1}), Some("alice")).unwrap();
        move_card(&conn, deck, &json!({"name": "Abrupt Decay", "from_board": "main", "to_board": "side"}), Some("alice")).unwrap();
        let before = get_deck(&conn, deck, None, Some("alice")).unwrap();
        assert_eq!(before["cards"].as_array().unwrap().len(), 2);
        let restored = restore_version(&conn, deck, v2, Some("alice")).unwrap();
        assert_eq!(restored["restored_from"], v2);
        let after = get_deck(&conn, deck, None, Some("alice")).unwrap();
        assert_eq!(after["cards"].as_array().unwrap().len(), 1);
        let card = &after["cards"][0];
        assert_eq!(card["name"], "Abrupt Decay");
        assert_eq!(card["qty"], 2);
        assert_eq!(card["board"], "main");
        let versions = version_list(&conn, deck).unwrap();
        assert_eq!(versions["count"], 5); // created, card, card, move, restore
    }

    #[test]
    fn p02_share_visibility_comments_likes_fork() {
        let (conn, _d) = temp_db();
        let alice_token = seat_user(&conn, "alice");
        seat_user(&conn, "bob");
        let deck = create_deck(&conn, &json!({"name": "Shared deck", "description": "Shareable"}), Some("alice".into())).unwrap()["id"].as_i64().unwrap();
        add_card(&conn, deck, &json!({"name": "Abrupt Decay", "qty": 2}), Some("alice")).unwrap();
        let vis = create_deck(&conn, &json!({"owner": "alice", "name": "Private deck", "visibility": "private"}), Some("alice".into())).unwrap();
        let priv_id = vis["id"].as_i64().unwrap();
        assert!(get_deck(&conn, priv_id, None, Some("bob")).is_err());
        assert!(get_deck(&conn, priv_id, None, Some("alice")).is_ok());
        let shared = share_deck(&conn, deck, Some("alice")).unwrap();
        let token = shared["share_token"].as_str().unwrap().to_string();
        let share_view = get_share(&conn, &token).unwrap();
        assert_eq!(share_view["shared"], true);
        assert_eq!(share_view["cards"].as_array().unwrap().len(), 1);
        assert_eq!(share_view["comments_list"], json!([]));
        let comment = add_comment(&conn, deck, &json!({"user": "bob", "body": "Nice build"})).unwrap();
        assert_eq!(comment["author"], "bob");
        let comments = list_comments(&conn, deck).unwrap();
        assert_eq!(comments["count"], 1);
        let liked = like_deck(&conn, deck, "bob").unwrap();
        assert_eq!(liked["likes"], 1);
        assert_eq!(like_deck(&conn, deck, "bob").unwrap()["changed"], false);
        assert_eq!(unlike_deck(&conn, deck, "bob").unwrap()["likes"], 0);
        let fork = fork_deck(&conn, deck, &json!({"new_owner": "bob", "name": "Bob's fork"})).unwrap();
        assert_eq!(fork["owner"], "bob");
        assert_eq!(fork["forked_from"], deck);
        assert_eq!(fork["cards"].as_array().unwrap().len(), 1);
        assert_eq!(fork["versions"], 1);
        // Original unchanged; notifications created for alice.
        assert_eq!(get_deck(&conn, deck, None, Some("alice")).unwrap()["cards"].as_array().unwrap().len(), 1);
        let notes = list_notifications(&conn, "alice", Some(&alice_token), false).unwrap();
        let kinds: Vec<&str> = notes["notifications"].as_array().unwrap().iter().filter_map(|n| n["kind"].as_str()).collect();
        assert!(kinds.contains(&"comment"));
        assert!(kinds.contains(&"like"));
        assert!(kinds.contains(&"fork"));
        let _ = alice_token;
    }

    #[test]
    fn p02_accounts_sessions_profiles() {
        let (conn, _d) = temp_db();
        let user = register(&conn, &json!({"username": "alice", "password": "s3cret", "display_name": "Alice"})).unwrap();
        assert_eq!(user["display_name"], "Alice");
        assert!(user.get("password_hash").is_none());
        let dup = register(&conn, &json!({"username": "alice", "password": "x"})).unwrap_err();
        assert_eq!(dup.0, StatusCode::CONFLICT);
        assert_eq!(dup.1.0["code"], "username_taken");
        let bad = login(&conn, &json!({"username": "alice", "password": "wrong"})).unwrap_err();
        assert_eq!(bad.0, StatusCode::UNAUTHORIZED);
        assert_eq!(bad.1.0["code"], "invalid_credentials");
        let logged = login(&conn, &json!({"username": "alice", "password": "s3cret"})).unwrap();
        let token = logged["token"].as_str().unwrap().to_string();
        assert_eq!(session_user_opt(&conn, &token).unwrap().as_deref(), Some("alice"));
        let deck = create_deck(&conn, &json!({"name": "Account deck", "owner": "alice"}), None).unwrap();
        assert_eq!(deck["owner"], "alice");
        let out = logout(&conn, &json!({"token": token})).unwrap();
        assert_eq!(out["logged_out"], true);
        assert!(session_user_opt(&conn, &token).unwrap().is_none());
        let p = profile(&conn, "alice").unwrap();
        assert_eq!(p["username"], "alice");
        assert_eq!(p["public_deck_count"], 1);
        assert_eq!(p["settings"]["comment_notifications"], true);
    }

    #[test]
    fn p02_public_user_deck_lists() {
        let (conn, _d) = temp_db();
        seat_user(&conn, "alice");
        let public = make_deck(&conn, "alice", "Public deck");
        create_deck(&conn, &json!({"owner": "alice", "name": "Secret deck", "visibility": "private"}), None).unwrap();
        let listed = public_user_decks(&conn, "alice", None).unwrap();
        assert_eq!(listed["count"], 1);
        assert_eq!(listed["decks"][0]["id"], public);
        let own = public_user_decks(&conn, "alice", Some("alice")).unwrap();
        assert_eq!(own["count"], 2);
    }

    #[test]
    fn p02_import_export_shapes() {
        let (conn, _d) = temp_db();
        let deck = make_deck(&conn, "alice", "Export deck");
        add_card(&conn, deck, &json!({"name": "Abrupt Decay", "qty": 4, "category": "Removal", "tags": ["instant"], "note": "key"}), Some("alice")).unwrap();
        add_card(&conn, deck, &json!({"name": "Swarmyard", "qty": 2, "board": "side"}), Some("alice")).unwrap();
        let exported = export_deck(&conn, deck).unwrap();
        assert_eq!(exported["schema"], EXPORT_SCHEMA);
        assert_eq!(exported["cards"].as_array().unwrap().len(), 2);
        let text = export_deck_text(&conn, deck).unwrap();
        assert!(text.contains("4 Abrupt Decay"));
        assert!(text.contains("Sideboard\n2 Swarmyard"));
        // Text parser shapes.
        let parsed = parse_deck_text("4 Abrupt Decay\n2x Mesa Enchantress\n1 Whir of Invention (sld) 2602\nSwarmyard 2\nSideboard\n1 Pteramander\n");
        assert_eq!(parsed.len(), 5);
        assert_eq!(parsed[0].name, "Abrupt Decay");
        assert_eq!(parsed[0].qty, 4);
        assert_eq!(parsed[1].qty, 2);
        assert_eq!(parsed[2].name, "Whir of Invention");
        assert_eq!(parsed[3].name, "Swarmyard");
        assert_eq!(parsed[3].qty, 2);
        assert_eq!(parsed[4].board, "side");
        // JSON roundtrip.
        let imported = import_deck_auto(&conn, "bob", &serde_json::to_string(&exported).unwrap(), Some("Roundtrip")).unwrap();
        assert_eq!(imported["name"], "Roundtrip");
        assert_eq!(imported["owner"], "bob");
        assert_eq!(imported["cards"].as_array().unwrap().len(), 2);
        let imp_cards = imported["cards"].as_array().unwrap();
        let decay = imp_cards.iter().find(|c| c["name"] == "Abrupt Decay").unwrap();
        assert_eq!(decay["category"], "Removal");
        assert_eq!(decay["tags"], json!(["instant"]));
        // Text roundtrip.
        let text_import = import_deck_text_core(&conn, "bob", &text, Some("Text roundtrip"), None).unwrap();
        assert_eq!(text_import["cards"].as_array().unwrap().len(), 2);
        // Unknown card is rejected with named error.
        let err = import_deck_text_core(&conn, "bob", "4 Not A Real Card\n", Some("Bad"), None).unwrap_err();
        assert_eq!(err.1.0["code"], "unknown_card");
    }

    #[test]
    fn p02_folders_tags_search() {
        let (conn, _d) = temp_db();
        let d1 = create_deck(&conn, &json!({"owner": "alice", "name": "Burn Modern", "folder": "modern/burn", "tags": ["aggro", "burn"], "description": "fast red deck"}), None).unwrap()["id"].as_i64().unwrap();
        create_deck(&conn, &json!({"owner": "alice", "name": "Control Legacy", "folder": "legacy/control", "tags": ["control"]}), None).unwrap();
        create_deck(&conn, &json!({"owner": "bob", "name": "Bob's burn", "folder": "modern/burn", "tags": ["burn"]}), None).unwrap();
        add_card(&conn, d1, &json!({"name": "Abrupt Decay", "qty": 1}), Some("alice")).unwrap();
        let by_q = list_decks(&conn, &HashMap::from([("q".into(), "abrupt".into())]), Some("alice")).unwrap();
        assert_eq!(by_q["count"], 1);
        assert_eq!(by_q["decks"][0]["id"], d1);
        let by_folder = list_decks(&conn, &HashMap::from([("owner".into(), "alice".into()), ("folder".into(), "modern/burn".into())]), Some("alice")).unwrap();
        assert_eq!(by_folder["count"], 1);
        let by_tag = list_decks(&conn, &HashMap::from([("tag".into(), "control".into())]), Some("alice")).unwrap();
        assert_eq!(by_tag["count"], 1);
        let tree = folder_tree(&conn, Some("alice")).unwrap();
        let modern = tree.iter().find(|n| n.name == "modern").unwrap();
        assert_eq!(modern.deck_count, 0);
        let burn = modern.children.iter().find(|n| n.name == "burn").unwrap();
        assert_eq!(burn.path, "modern/burn");
        assert_eq!(burn.deck_count, 1);
        let resp = folder_tree_response(&conn, Some("alice")).unwrap();
        let tree_json = resp["tree"].as_array().unwrap();
        let modern_json = tree_json.iter().find(|n| n["name"] == "modern").unwrap();
        assert_eq!(modern_json["children"][0]["path"], "modern/burn");
        // Update folder/tags and search.
        update_deck(&conn, d1, &json!({"folder": "archive", "tags": ["burn", "archived"]}), Some("alice")).unwrap();
        let archived = list_decks(&conn, &HashMap::from([("tag".into(), "archived".into())]), Some("alice")).unwrap();
        assert_eq!(archived["count"], 1);
    }

    #[test]
    fn p02_browse_discovery() {
        let (conn, _d) = temp_db();
        let d1 = make_deck(&conn, "alice", "Browse visible");
        add_card(&conn, d1, &json!({"name": "Abrupt Decay", "qty": 2}), Some("alice")).unwrap();
        create_deck(&conn, &json!({"owner": "alice", "name": "Secret", "visibility": "private"}), None).unwrap();
        let browse = browse_decks(&conn, None).unwrap();
        assert_eq!(browse["source"], "local-public-decks");
        assert_eq!(browse["count"], 1);
        assert_eq!(browse["decks"][0]["name"], "Browse visible");
        assert_eq!(browse["decks"][0]["total_cards"], 2);
        let found = browse_decks(&conn, Some("abrupt")).unwrap();
        assert_eq!(found["count"], 1);
        let none = browse_decks(&conn, Some("zzzz")).unwrap();
        assert_eq!(none["count"], 0);
    }

    #[test]
    fn p02_editor_ui_and_assets() {
        let (conn, _d) = temp_db();
        let html = UI_HTML;
        assert!(html.contains("<title>Archidekt port (P02)"));
        for marker in [
            "draggable=true", "playtest-table", "folder-tree", "board-tabs", "category-tree",
            "settings-form", "import-text", "share", "hero-search-form", "stats-panel",
            "legality-result", "versions-list", "comments-list", "playtest-controls",
            "card-results", "collection-id", "shared-view", "--accent:#f58a1f",
            "(max-width:720px)", "Browse &amp; discover",
        ] {
            assert!(html.contains(marker), "UI missing {marker}");
        }
        assert!(html.contains("data-board=\"main\"") && html.contains("data-board=\"command\""));
        assert!(html.contains("data-owned") || html.contains("owned"));
        // Redesigned editor exposes structured stats/legality/playtest/share panels instead of raw JSON dumps.
        assert!(!html.contains("show('browse-out'"));
        assert!(html.contains("renderPlaytest") && html.contains("loadCommunity"));
        assert!(html.contains("X-Session-Token"));
        // Meta endpoint reports embedded UI assets.
        let cards: i64 = conn.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0)).unwrap();
        assert_eq!(cards, 11);
        assert!(ui_fixture_contains_form());
    }

    fn ui_fixture_contains_form() -> bool {
        UI_HTML.contains("<form") && UI_HTML.contains("onclick=\"loadBrowse()\"")
    }

    #[test]
    fn p02_category_colors_folder_tree() {
        let (conn, _d) = temp_db();
        let deck = make_deck(&conn, "alice", "Colour deck");
        add_card(&conn, deck, &json!({"name": "Abrupt Decay", "qty": 1}), Some("alice")).unwrap();
        add_category_rule(&conn, deck, &json!({"category": "Removal", "operator": "any", "field": "type", "values": ["instant"], "color": "#ff8800"}), Some("alice")).unwrap();
        apply_category_rules(&conn, deck, Some("alice")).unwrap();
        let view = get_deck(&conn, deck, None, Some("alice")).unwrap();
        let cat = view["categories"].as_array().unwrap().iter().find(|c| c["name"] == "Removal").unwrap();
        assert_eq!(cat["color"], "#ff8800");
        assert_eq!(view["cards"][0]["category"], "Removal");
        // Nested folder tree with 3 levels.
        create_deck(&conn, &json!({"owner": "alice", "name": "Deep", "folder": "a/b/c"}), None).unwrap();
        let tree = folder_tree(&conn, Some("alice")).unwrap();
        let a = tree.iter().find(|n| n.name == "a").unwrap();
        assert_eq!(a.children[0].name, "b");
        assert_eq!(a.children[0].children[0].path, "a/b/c");
        assert_eq!(a.children[0].children[0].deck_count, 1);
    }

    #[test]
    fn p02_playtest_visual_state() {
        let (conn, _d) = temp_db();
        let deck = make_deck(&conn, "alice", "Visual pt");
        add_card(&conn, deck, &json!({"name": "Swarmyard", "qty": 4}), Some("alice")).unwrap();
        add_card(&conn, deck, &json!({"name": "Abrupt Decay", "qty": 4}), Some("alice")).unwrap();
        let started = playtest_start(&conn, deck, 7, 5).unwrap();
        let session = started["id"].as_str().unwrap().to_string();
        let fetched = playtest_get(&conn, deck, &session).unwrap();
        assert_eq!(fetched["state"]["hand"].as_array().unwrap().len(), 5);
        assert_eq!(fetched["state"]["battlefield"], json!([]));
        assert_eq!(fetched["state"]["library"].as_array().unwrap().len(), 3);
        // Play a land if present in hand (play all hand until land found) and check lands_played.
        let hand: Vec<String> = fetched["state"]["hand"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect();
        let mut played_land = false;
        for c in &hand {
            if find_card(&conn, c).unwrap().type_line.to_lowercase().contains("land") {
                let res = playtest_play(&conn, deck, &session, c).unwrap();
                assert_eq!(res["is_land"], true);
                assert_eq!(res["state"]["lands_played"], 1);
                played_land = true;
                break;
            }
        }
        assert!(played_land, "expected a land in the deterministic opening hand: {hand:?}");
    }

    #[test]
    fn p02_notifications_activity() {
        let (conn, _d) = temp_db();
        seat_user(&conn, "alice");
        let deck = make_deck(&conn, "alice", "Notify deck");
        add_comment(&conn, deck, &json!({"user": "bob", "body": "hello"})).unwrap();
        like_deck(&conn, deck, "bob").unwrap();
        let notes = list_notifications(&conn, "alice", None, false).unwrap();
        assert_eq!(notes["count"], 2);
        assert_eq!(notes["unread"], 2);
        let mark = mark_notifications_read(&conn, &json!({"user": "alice", "all": true})).unwrap();
        assert_eq!(mark["marked_read"], 2);
        assert_eq!(list_notifications(&conn, "alice", None, true).unwrap()["count"], 0);
        let activity = list_activity(&conn, Some("alice")).unwrap();
        let actions: Vec<&str> = activity["activity"].as_array().unwrap().iter().filter_map(|a| a["action"].as_str()).collect();
        assert!(actions.contains(&"commented"));
        assert!(actions.contains(&"liked"));
        assert!(actions.contains(&"deck_created"));
    }

    #[test]
    fn p02_account_settings_notifications() {
        let (conn, _d) = temp_db();
        let token = seat_user(&conn, "alice");
        let updated = update_settings(&conn, "alice", &json!({"token": token, "display_name": "Alice B", "bio": "deckbuilder", "settings": {"comment_notifications": false, "fork_notifications": false}})).unwrap();
        assert_eq!(updated["display_name"], "Alice B");
        assert_eq!(updated["bio"], "deckbuilder");
        assert_eq!(updated["settings"]["comment_notifications"], false);
        assert_eq!(updated["settings"]["like_notifications"], true);
        // Unauthorized token fails.
        seat_user(&conn, "bob");
        let bob_token = login(&conn, &json!({"username": "bob", "password": "pw"})).unwrap()["token"].as_str().unwrap().to_string();
        let err = update_settings(&conn, "alice", &json!({"token": bob_token})).unwrap_err();
        assert_eq!(err.0, StatusCode::FORBIDDEN);
        // Comment notification suppressed by preference; likes still notify.
        let deck = create_deck(&conn, &json!({"owner": "alice", "name": "Prefs deck"}), Some("alice".into())).unwrap()["id"].as_i64().unwrap();
        add_comment(&conn, deck, &json!({"user": "bob", "body": "hi"})).unwrap();
        like_deck(&conn, deck, "bob").unwrap();
        let notes = list_notifications(&conn, "alice", Some(&token), false).unwrap();
        assert_eq!(notes["count"], 1);
        assert_eq!(notes["notifications"][0]["kind"], "like");
    }

    #[test]
    fn p02_permission_url_import() {
        let (conn, d) = temp_db();
        let path = d.path().join("deck.txt");
        std::fs::write(&path, "2 Abrupt Decay\nSideboard\n1 Swarmyard\n").unwrap();
        let url = format!("file://{}", path.display());
        let denied = import_url(&conn, d.path(), &json!({"owner": "alice", "url": url}), false).unwrap_err();
        assert_eq!(denied.0, StatusCode::FORBIDDEN);
        assert_eq!(denied.1.0["code"], "permission_required");
        let net_denied = import_url(&conn, d.path(), &json!({"owner": "alice", "url": "http://127.0.0.1:9/x", "permission": true}), false).unwrap_err();
        assert_eq!(net_denied.1.0["code"], "network_disabled");
        let imported = import_url(&conn, d.path(), &json!({"owner": "alice", "url": url, "permission": true, "name": "URL deck"}), false).unwrap();
        assert_eq!(imported["name"], "URL deck");
        assert_eq!(imported["cards"].as_array().unwrap().len(), 2);
        assert!(imported["imported_from_url"].as_str().unwrap().starts_with("file://"));
        let provenance = std::fs::read_to_string(d.path().join("provenance.jsonl")).unwrap();
        assert!(provenance.contains("embedded:fixtures/cards.jsonl"));
        assert!(provenance.contains("url:file://"));
        let bad = import_url(&conn, d.path(), &json!({"owner": "alice", "url": "ftp://x", "permission": true}), false).unwrap_err();
        assert_eq!(bad.1.0["code"], "unsupported_url");
    }

    #[test]
    fn p02_cards_metadata_and_provenance() {
        let (conn, d) = temp_db();
        let cards = cards_search(&conn, "decay").unwrap();
        assert_eq!(cards["total_cards"], 1);
        assert_eq!(cards["data"][0]["name"], "Abrupt Decay");
        assert_eq!(cards["data"][0]["prices"]["tcgplayer"], 1.89);
        let detail = card_detail(&conn, "Abrupt Decay").unwrap();
        assert_eq!(detail["oracle_id"], "1c747fe2-289e-492a-a846-aa77707e2dc3");
        let missing = card_detail(&conn, "No Such Card").unwrap_err();
        assert_eq!(missing.1.0["code"], "unknown_card");
        let provenance = std::fs::read_to_string(d.path().join("provenance.jsonl")).unwrap();
        assert!(provenance.contains("embedded:fixtures/cards.jsonl"));
        assert!(provenance.contains(&sha256_hex(FIXTURE_CARDS.as_bytes())));
        let meta_note = include_str!("../NOTICE.md");
        assert!(meta_note.contains("clean-room") && meta_note.contains("Archidekt"));
    }

    #[test]
    fn p02_error_envelopes() {
        let (conn, _d) = temp_db();
        let err = get_deck(&conn, 999, None, None).unwrap_err();
        assert_eq!(err.0, StatusCode::NOT_FOUND);
        assert_eq!(err.1.0["object"], "error");
        assert_eq!(err.1.0["status"], 404);
        assert_eq!(err.1.0["code"], "deck_not_found");
        let err = add_card(&conn, 999, &json!({"name": "Abrupt Decay"}), None).unwrap_err();
        assert_eq!(err.1.0["code"], "deck_not_found");
        let deck = make_deck(&conn, "alice", "Err deck");
        let err = add_card(&conn, deck, &json!({"name": "Missing Card"}), Some("alice")).unwrap_err();
        assert_eq!(err.1.0["code"], "unknown_card");
        let err = add_category_rule(&conn, deck, &json!({"category": "x", "operator": "bogus", "field": "tag", "values": ["a"]}), Some("alice")).unwrap_err();
        assert_eq!(err.1.0["code"], "bad_operator");
        let err = add_card(&conn, deck, &json!({"name": "Abrupt Decay"}), Some("bob")).unwrap_err();
        assert_eq!(err.0, StatusCode::FORBIDDEN);
        let err = deck_legality(&conn, deck, "bogus").unwrap_err();
        assert_eq!(err.1.0["code"], "bad_format");
    }
}

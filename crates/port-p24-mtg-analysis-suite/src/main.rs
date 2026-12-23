//! P24 — combined clean-room port of mtgas + mtgnode + senseis-top.
//!
//! One single-binary Rust service/crate covering the three P24 inventories:
//! a browser tabletop/deck simulator with shared rooms (mtgas), a local lobby,
//! deck builder, accounts and self-play/debug tabletop (mtgnode), and a shared
//! life counter with room codes, spectators and mobile UI (senseis-top). All
//! three use one shared room protocol over JSON HTTP + WebSocket, SQLite under
//! `--data-dir`, embedded migrations/assets/fixtures, and provenance hashing.
//! No PHP/Node/Socket.IO/React runtime, no copied code, no scraping.

#![allow(dead_code)] // retained parity helper surface shared with tests/fixtures
mod core;
mod store;

#[cfg(test)]
mod tests;

use anyhow::{anyhow, bail, Context, Result};
use axum::extract::rejection::JsonRejection;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, Path as AxPath, Query, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, delete, get, post};
use axum::{Json, Router};
use clap::{Parser as ClapParser, Subcommand};
use core::{
    canonical_name, deck_expanded_names, shuffle_names, ActionRequest, Catalog, RoomError, RoomKind,
    ATTRIBUTION, DEFAULT_LIFE, RUNTIME,
};
use port_core::{health_payload, record_provenance, resolve_data_dir, sha256_hex};
use rusqlite::OptionalExtension;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use store::{
    mime_for_path, Store, FIXTURE_CARDS, FIXTURE_DECKS, FIXTURE_LOCAL_IMAGE, FIXTURE_SAMPLE_DECK,
    NOTICE_TEXT,
};

const ROUTE_COUNT: usize = 64;

type Db = Arc<Mutex<Store>>;
type ApiError = (StatusCode, Json<Value>);
type ApiResult = std::result::Result<Value, ApiError>;

#[derive(rust_embed::RustEmbed)]
#[folder = "assets/"]
struct CrateAssets;

#[derive(Clone)]
struct AppState {
    store: Db,
    data_dir: Arc<PathBuf>,
    tx: tokio::sync::broadcast::Sender<Value>,
}

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

#[derive(ClapParser)]
#[command(
    name = "port-p24-mtg-analysis-suite",
    version,
    about = "Local clean-room mtgas + mtgnode + senseis-top combined port (fixtures only, no scraping)"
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
        #[arg(long, default_value = "127.0.0.1:18124")]
        addr: String,
    },
    Health,
    Stats,
    Provenance,
    Rooms,
    CreateRoom {
        #[arg(long)]
        code: Option<String>,
        #[arg(long)]
        name: Option<String>,
        #[arg(long, default_value = "senseis")]
        kind: String,
        #[arg(long)]
        password: Option<String>,
        #[arg(long)]
        max_seats: Option<usize>,
        #[arg(long, default_value_t = DEFAULT_LIFE as i64)]
        starting_life: i64,
        #[arg(long)]
        self_play: bool,
        #[arg(long, default_value = "local")]
        user_id: String,
        #[arg(long)]
        host_name: Option<String>,
    },
    Room {
        code: String,
    },
    JoinRoom {
        code: String,
        #[arg(long, default_value = "local")]
        user_id: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        life: Option<i64>,
        #[arg(long)]
        seat: Option<usize>,
        #[arg(long)]
        spectator: bool,
        #[arg(long)]
        password: Option<String>,
    },
    LeaveRoom {
        code: String,
        #[arg(long)]
        user_id: Option<String>,
        #[arg(long)]
        seat: Option<usize>,
    },
    Life {
        code: String,
        #[arg(long)]
        seat: Option<usize>,
        #[arg(long)]
        user_id: Option<String>,
        #[arg(long, default_value_t = 1)]
        delta: i64,
    },
    SetLife {
        code: String,
        #[arg(long)]
        seat: Option<usize>,
        #[arg(long)]
        user_id: Option<String>,
        #[arg(long)]
        value: i64,
    },
    Reset {
        code: String,
    },
    Turn {
        code: String,
        #[arg(long)]
        seat: Option<usize>,
        #[arg(long)]
        set: bool,
    },
    SeatUpdate {
        code: String,
        #[arg(long)]
        seat: Option<usize>,
        #[arg(long)]
        user_id: Option<String>,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        color: Option<String>,
    },
    Counter {
        code: String,
        #[arg(long)]
        seat: Option<usize>,
        #[arg(long)]
        user_id: Option<String>,
        #[arg(long)]
        name: String,
        #[arg(long, default_value_t = 1)]
        delta: i64,
        #[arg(long)]
        value: Option<i64>,
    },
    Chat {
        code: String,
        #[arg(long)]
        seat: Option<usize>,
        #[arg(long)]
        user_id: Option<String>,
        text: String,
    },
    Draw {
        code: String,
        #[arg(long)]
        seat: Option<usize>,
        #[arg(long)]
        user_id: Option<String>,
        #[arg(long, default_value_t = 1)]
        n: usize,
    },
    Play {
        code: String,
        #[arg(long)]
        seat: Option<usize>,
        #[arg(long)]
        user_id: Option<String>,
        card: String,
    },
    MoveCard {
        code: String,
        #[arg(long)]
        seat: Option<usize>,
        #[arg(long)]
        user_id: Option<String>,
        #[arg(long)]
        card_id: Option<u64>,
        #[arg(long)]
        card: Option<String>,
        #[arg(long)]
        zone: String,
        #[arg(long)]
        x: Option<f64>,
        #[arg(long)]
        y: Option<f64>,
    },
    Tap {
        code: String,
        #[arg(long)]
        seat: Option<usize>,
        #[arg(long)]
        user_id: Option<String>,
        card: String,
    },
    Untap {
        code: String,
        #[arg(long)]
        seat: Option<usize>,
        #[arg(long)]
        user_id: Option<String>,
        card: String,
    },
    Attack {
        code: String,
        #[arg(long)]
        seat: Option<usize>,
        #[arg(long)]
        user_id: Option<String>,
        card: String,
        #[arg(long)]
        target: usize,
    },
    Shuffle {
        code: String,
        #[arg(long)]
        seat: Option<usize>,
        #[arg(long)]
        user_id: Option<String>,
        #[arg(long, default_value_t = 1)]
        seed: u64,
    },
    LoadDeck {
        code: String,
        #[arg(long)]
        seat: Option<usize>,
        #[arg(long)]
        user_id: Option<String>,
        #[arg(long)]
        deck_id: i64,
        #[arg(long, default_value_t = 1)]
        seed: u64,
    },
    Log {
        code: String,
        #[arg(long, default_value_t = 0)]
        after: i64,
    },
    History {
        code: String,
    },
    Share {
        code: String,
    },
    DeckImport {
        file: PathBuf,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        user: Option<String>,
    },
    DeckParse {
        file: PathBuf,
    },
    Decks {
        #[arg(long)]
        user: Option<String>,
    },
    Deck {
        id: i64,
    },
    DeckShuffle {
        id: i64,
        #[arg(long, default_value_t = 1)]
        seed: u64,
    },
    DeleteDeck {
        id: i64,
    },
    SearchCards {
        query: String,
    },
    Card {
        id: String,
    },
    Sets,
    Register {
        username: String,
        #[arg(long, default_value = "test")]
        password: String,
    },
    Login {
        username: String,
        #[arg(long, default_value = "test")]
        password: String,
    },
    Me {
        token: String,
    },
    ImageImport {
        file: PathBuf,
        #[arg(long)]
        name: String,
        #[arg(long)]
        source: Option<String>,
    },
    Images,
    Import {
        file: PathBuf,
    },
    Export {
        file: PathBuf,
    },
    SelfPlay {
        #[arg(long)]
        code: Option<String>,
        #[arg(long)]
        name: Option<String>,
        #[arg(long, default_value = "local")]
        user_id: String,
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

fn cli_out<T: serde::Serialize>(res: std::result::Result<T, RoomError>) -> Result<T> {
    match res {
        Ok(v) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&v).unwrap_or_else(|_| "{}".into())
            );
            Ok(v)
        }
        Err(e) => bail!("{}", e),
    }
}

fn action_value(action: &str, seat: Option<usize>, user_id: Option<&str>) -> Value {
    let mut map = serde_json::Map::new();
    map.insert("type".into(), json!(action));
    if let Some(s) = seat {
        map.insert("seat".into(), json!(s));
    }
    if let Some(u) = user_id {
        map.insert("user_id".into(), json!(u));
    }
    Value::Object(map)
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    let data_dir = resolve_data_dir(core::PORT_ID, cli.data_dir.as_deref())?;
    let store = Store::open(&data_dir)?;

    let mut global_summary: Option<Value> = None;
    if let Some(path) = &cli.import {
        let raw = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
        let summary = store.import_snapshot(&raw, &format!("file:{}", path.display()))?;
        eprintln!("imported {}", path.display());
        global_summary = Some(summary);
    }
    if let Some(path) = &cli.export {
        let summary = store.export_file(path)?;
        eprintln!("exported snapshot to {}", path.display());
        global_summary = Some(summary);
    }

    let command = match cli.command {
        Some(cmd) => cmd,
        None => {
            if let Some(summary) = global_summary {
                print_json(&summary);
                return Ok(());
            }
            Command::Serve {
                addr: "127.0.0.1:18124".into(),
            }
        }
    };

    match command {
        Command::Serve { addr } => {
            let db = Arc::new(Mutex::new(store));
            let (tx, _rx) = tokio::sync::broadcast::channel(256);
            let state = AppState {
                store: db,
                data_dir: Arc::new(data_dir),
                tx,
            };
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(async move {
                let app = router(state);
                let listener = tokio::net::TcpListener::bind(&addr).await?;
                eprintln!("{} listening on http://{addr}", core::APP_NAME);
                axum::serve(listener, app).await?;
                Ok::<(), anyhow::Error>(())
            })?;
        }
        Command::Health => {
            let counts = store
                .counts()
                .map_err(|e| anyhow!(e.to_string()))?;
            print_json(&health_payload(
                core::PORT_ID,
                json!({
                    "runtime": RUNTIME,
                    "rooms": counts["rooms"],
                    "decks": counts["decks"],
                    "users": counts["users"],
                    "images": counts["images"],
                    "cards": counts["cards"],
                    "sets": counts["sets"],
                    "events": counts["events"],
                    "routes": ROUTE_COUNT,
                    "ui_assets": port_ui::asset_count() + CrateAssets::iter().count(),
                    "room_kinds": ["mtgas", "mtgnode", "senseis"],
                    "source_mode": "fixtures-only",
                    "scraping": "disabled",
                    "network": "disabled",
                    "fixture_cards_sha256": sha256_hex(FIXTURE_CARDS.as_bytes()),
                    "fixture_decks_sha256": sha256_hex(FIXTURE_DECKS.as_bytes()),
                    "fixture_sample_deck_sha256": sha256_hex(FIXTURE_SAMPLE_DECK.as_bytes())
                }),
            ));
        }
        Command::Stats => {
            let mut stats = store
                .counts()
                .map_err(|e| anyhow!(e.to_string()))?;
            stats["object"] = json!("stats");
            print_json(&stats);
        }
        Command::Provenance => {
            print_json(&provenance_value(&store));
        }
        Command::Rooms => {
            cli_out(store.rooms())?;
        }
        Command::CreateRoom {
            code,
            name,
            kind,
            password,
            max_seats,
            starting_life,
            self_play,
            user_id,
            host_name,
        } => {
            let (code, result) = create_room_with_code(
                &store,
                code,
                name.as_deref(),
                &kind,
                password.as_deref(),
                max_seats,
                Some(starting_life),
                self_play,
                &user_id,
                host_name.as_deref(),
            )?;
            let _ = code;
            print_json(&result);
        }
        Command::Room { code } => {
            let room = store
                .get_room(&code)
                .map_err(|e| anyhow!(e.to_string()))?;
            print_json(&room.to_json());
        }
        Command::JoinRoom {
            code,
            user_id,
            name,
            life,
            seat,
            spectator,
            password,
        } => {
            cli_out(store.join_room(
                &code,
                &user_id,
                name.as_deref(),
                life,
                seat,
                spectator,
                password.as_deref(),
            ))?;
        }
        Command::LeaveRoom {
            code,
            user_id,
            seat,
        } => {
            cli_out(store.leave_room(&code, user_id.as_deref(), seat))?;
        }
        Command::Life {
            code,
            seat,
            user_id,
            delta,
        } => {
            let action = if delta < 0 { "DECREMENT_LIFE" } else { "INCREMENT_LIFE" };
            let mut body = action_value(action, seat, user_id.as_deref());
            body["delta"] = json!(delta.abs().max(1));
            cli_out(store.room_action(&code, &body))?;
        }
        Command::SetLife {
            code,
            seat,
            user_id,
            value,
        } => {
            let mut body = action_value("SET_LIFE_REQUEST", seat, user_id.as_deref());
            body["value"] = json!(value);
            cli_out(store.room_action(&code, &body))?;
        }
        Command::Reset { code } => {
            let body = action_value("RESET_GAME", None, None);
            cli_out(store.room_action(&code, &body))?;
        }
        Command::Turn { code, seat, set } => {
            let action = if set { "SET_TURN" } else { "NEXT_TURN" };
            let body = action_value(action, seat, None);
            cli_out(store.room_action(&code, &body))?;
        }
        Command::SeatUpdate {
            code,
            seat,
            user_id,
            name,
            color,
        } => {
            let mut body = action_value("SEAT_UPDATE", seat, user_id.as_deref());
            if let Some(n) = name {
                body["name"] = json!(n);
            }
            if let Some(c) = color {
                body["color"] = json!(c);
            }
            cli_out(store.room_action(&code, &body))?;
        }
        Command::Counter {
            code,
            seat,
            user_id,
            name,
            delta,
            value,
        } => {
            let mut body = action_value("COUNTER", seat, user_id.as_deref());
            body["name"] = json!(name);
            body["delta"] = json!(delta);
            if let Some(v) = value {
                body["value"] = json!(v);
            }
            cli_out(store.room_action(&code, &body))?;
        }
        Command::Chat {
            code,
            seat,
            user_id,
            text,
        } => {
            let mut body = action_value("CHAT", seat, user_id.as_deref());
            body["text"] = json!(text);
            cli_out(store.room_action(&code, &body))?;
        }
        Command::Draw {
            code,
            seat,
            user_id,
            n,
        } => {
            let mut body = action_value("DRAW", seat, user_id.as_deref());
            body["n"] = json!(n);
            cli_out(store.room_action(&code, &body))?;
        }
        Command::Play {
            code,
            seat,
            user_id,
            card,
        } => {
            let mut body = action_value("PLAY_CARD", seat, user_id.as_deref());
            body["card"] = json!(card);
            cli_out(store.room_action(&code, &body))?;
        }
        Command::MoveCard {
            code,
            seat,
            user_id,
            card_id,
            card,
            zone,
            x,
            y,
        } => {
            let mut body = action_value("MOVE_CARD", seat, user_id.as_deref());
            if let Some(id) = card_id {
                body["card_id"] = json!(id);
            }
            if let Some(c) = card {
                body["card"] = json!(c);
            }
            body["zone"] = json!(zone);
            if let Some(x) = x {
                body["x"] = json!(x);
            }
            if let Some(y) = y {
                body["y"] = json!(y);
            }
            cli_out(store.room_action(&code, &body))?;
        }
        Command::Tap {
            code,
            seat,
            user_id,
            card,
        } => {
            let mut body = action_value("TAP", seat, user_id.as_deref());
            body["card"] = json!(card);
            cli_out(store.room_action(&code, &body))?;
        }
        Command::Untap {
            code,
            seat,
            user_id,
            card,
        } => {
            let mut body = action_value("UNTAP", seat, user_id.as_deref());
            body["card"] = json!(card);
            cli_out(store.room_action(&code, &body))?;
        }
        Command::Attack {
            code,
            seat,
            user_id,
            card,
            target,
        } => {
            let mut body = action_value("ATTACK", seat, user_id.as_deref());
            body["card"] = json!(card);
            body["target"] = json!(target);
            cli_out(store.room_action(&code, &body))?;
        }
        Command::Shuffle {
            code,
            seat,
            user_id,
            seed,
        } => {
            let mut body = action_value("SHUFFLE", seat, user_id.as_deref());
            body["seed"] = json!(seed);
            cli_out(store.room_action(&code, &body))?;
        }
        Command::LoadDeck {
            code,
            seat,
            user_id,
            deck_id,
            seed,
        } => {
            let mut body = action_value("LOAD_DECK", seat, user_id.as_deref());
            body["deck_id"] = json!(deck_id);
            body["seed"] = json!(seed);
            cli_out(store.room_action(&code, &body))?;
        }
        Command::Log { code, after } => {
            cli_out(store.room_log(&code, after))?;
        }
        Command::History { code } => {
            cli_out(store.room_history(&code))?;
        }
        Command::Share { code } => {
            let room = store
                .get_room(&code)
                .map_err(|e| anyhow!(e.to_string()))?;
            print_json(&json!({
                "object": "share",
                "room_code": room.code,
                "code": room.code,
                "share_path": format!("/r/{}", room.code),
                "share_url": format!("/r/{}", room.code),
                "kind": room.kind.as_str(),
                "password_required": room.password_required()
            }));
        }
        Command::DeckImport { file, name, user } => {
            let raw =
                fs::read_to_string(&file).with_context(|| format!("read {}", file.display()))?;
            let user_id = match user.as_deref() {
                Some(u) => Some(
                    store
                        .user_id_by_username(u)
                        .map_err(|e| anyhow!(e.to_string()))?,
                ),
                None => None,
            };
            let deck_name = name.unwrap_or_else(|| {
                file.file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Imported Deck")
                    .to_string()
            });
            let source = format!("file:{}", file.display());
            let (id, parsed, sha) = store
                .parse_and_insert_deck(user_id, Some(&deck_name), &raw, &source)
                .map_err(|e| anyhow!(e.to_string()))?;
            print_json(&json!({
                "object": "deck_import",
                "id": id,
                "name": deck_name,
                "source": source,
                "sha256": sha,
                "total_cards": parsed.total_cards,
                "main_count": parsed.main_count,
                "sideboard_count": parsed.sideboard_count,
                "commander_count": parsed.commander_count,
                "unresolved": parsed.unresolved,
                "cards": parsed.cards
            }));
        }
        Command::DeckParse { file } => {
            let raw =
                fs::read_to_string(&file).with_context(|| format!("read {}", file.display()))?;
            let parsed = store
                .parse_deck_text(&raw)
                .map_err(|e| anyhow!(e.to_string()))?;
            print_json(&json!({
                "object": "parsed_deck",
                "format": "plain",
                "cards": parsed.cards,
                "total_cards": parsed.total_cards,
                "main_count": parsed.main_count,
                "sideboard_count": parsed.sideboard_count,
                "commander_count": parsed.commander_count,
                "unresolved": parsed.unresolved
            }));
        }
        Command::Decks { user } => {
            cli_out(store.decks(user.as_deref()))?;
        }
        Command::Deck { id } => {
            cli_out(store.deck_detail(id))?;
        }
        Command::DeckShuffle { id, seed } => {
            cli_out(store.shuffle_deck(id, seed))?;
        }
        Command::DeleteDeck { id } => {
            cli_out(store.delete_deck(id))?;
        }
        Command::SearchCards { query } => {
            let cards = match store.catalog.search(&query) {
                Ok(cards) => cards,
                Err(e) => bail!("{}", e),
            };
            let items: Vec<Value> = cards
                .iter()
                .map(|c| card_json(&store, c))
                .collect();
            print_json(&json!({
                "object": "card_search",
                "query": query,
                "total": items.len(),
                "cards": items
            }));
        }
        Command::Card { id } => {
            let card = store
                .catalog
                .card_by_id(&id)
                .ok_or_else(|| anyhow!("not_found: card `{id}` not found"))?;
            print_json(&card_json(&store, card));
        }
        Command::Sets => {
            let sets = store.catalog.sets();
            print_json(&json!({"object": "sets", "total": sets.len(), "sets": sets}));
        }
        Command::Register { username, password } => {
            cli_out(store.register_user(&username, &password))?;
        }
        Command::Login { username, password } => {
            cli_out(store.authenticate_user(&username, &password))?;
        }
        Command::Me { token } => {
            cli_out(store.user_by_token(&token))?;
        }
        Command::ImageImport { file, name, source } => {
            cli_out(store.import_image_file(&file, &name, source.as_deref()))?;
        }
        Command::Images => {
            cli_out(store.images())?;
        }
        Command::Import { file } => {
            let raw =
                fs::read_to_string(&file).with_context(|| format!("read {}", file.display()))?;
            let summary = store.import_snapshot(&raw, &format!("file:{}", file.display()))?;
            print_json(&summary);
        }
        Command::Export { file } => {
            let summary = store.export_file(&file)?;
            print_json(&summary);
        }
        Command::SelfPlay { code, name, user_id } => {
            let (_, result) = create_room_with_code(
                &store,
                code,
                name.as_deref().or(Some("Debug")),
                "mtgnode",
                None,
                Some(2),
                Some(DEFAULT_LIFE as i64),
                true,
                &user_id,
                Some("Player 1"),
            )?;
            print_json(&result);
        }
    }
    Ok(())
}

fn create_room_with_code(
    store: &Store,
    code: Option<String>,
    name: Option<&str>,
    kind: &str,
    password: Option<&str>,
    max_seats: Option<usize>,
    starting_life: Option<i64>,
    self_play: bool,
    user_id: &str,
    host_name: Option<&str>,
) -> Result<(String, Value)> {
    let explicit = code.is_some();
    for attempt in 0..32u64 {
        let candidate = match &code {
            Some(c) => c.clone(),
            None => {
                let nanos = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                core::generate_room_code(
                    &format!("{}|{}|{}|{}", name.unwrap_or("room"), kind, user_id, nanos),
                    attempt,
                )
            }
        };
        match store.create_room(
            &candidate,
            name,
            kind,
            password,
            max_seats,
            starting_life,
            self_play,
            user_id,
            host_name,
        ) {
            Ok(value) => {
                let code = value["code"].as_str().unwrap_or("").to_string();
                return Ok((code, value));
            }
            Err(RoomError::RoomExists) if !explicit => continue,
            Err(e) => return Err(anyhow!("{}", e)),
        }
    }
    bail!("could not allocate a unique room code");
}

fn card_json(store: &Store, card: &core::Card) -> Value {
    let image_url = store.image_url_for_card(&card.name);
    json!({
        "object": "card",
        "id": card.id,
        "name": card.name,
        "set": card.set,
        "set_name": card.set_name,
        "collector_number": card.collector_number,
        "mana_cost": card.mana_cost,
        "mana_value": card.mana_value,
        "colors": card.colors,
        "color_identity": card.color_identity,
        "type_line": card.type_line,
        "rarity": card.rarity,
        "image_url": image_url,
        "image_source": if image_url.is_some() { "local" } else { "none" },
        "remote_fetch": false
    })
}

fn provenance_value(store: &Store) -> Value {
    let records = store.read_provenance();
    let embedded_sources = [
        "embedded:fixtures/cards.json",
        "embedded:fixtures/decks.json",
    ];
    let imports = records
        .iter()
        .filter(|r| {
            let src = r.get("source").and_then(|s| s.as_str()).unwrap_or("");
            !embedded_sources.contains(&src)
        })
        .count();
    json!({
        "object": "provenance",
        "embedded_fixtures": {
            "cards": {"source": "embedded:fixtures/cards.json", "sha256": sha256_hex(FIXTURE_CARDS.as_bytes()), "bytes": FIXTURE_CARDS.len()},
            "decks": {"source": "embedded:fixtures/decks.json", "sha256": sha256_hex(FIXTURE_DECKS.as_bytes()), "bytes": FIXTURE_DECKS.len()},
            "sample_deck": {"source": "embedded:fixtures/sample-deck.txt", "sha256": sha256_hex(FIXTURE_SAMPLE_DECK.as_bytes()), "bytes": FIXTURE_SAMPLE_DECK.len()},
            "local_card": {"source": "embedded:fixtures/local-card.svg", "sha256": sha256_hex(FIXTURE_LOCAL_IMAGE.as_bytes()), "bytes": FIXTURE_LOCAL_IMAGE.len()}
        },
        "attribution": ATTRIBUTION,
        "notice": NOTICE_TEXT,
        "records": records,
        "imports": imports,
        "scraping": "disabled",
        "network": "disabled"
    })
}

// ---------------------------------------------------------------------------
// HTTP helpers
// ---------------------------------------------------------------------------

fn api_err(status: StatusCode, code: &str, details: &str) -> ApiError {
    (
        status,
        Json(json!({
            "object": "error",
            "code": code,
            "status": status.as_u16(),
            "details": details
        })),
    )
}

/// Decode a standard base64 payload (with optional data-URL prefix/padding)
/// for local browser file uploads. No external crate needed.
fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let payload = input
        .trim()
        .split_once(',')
        .filter(|(head, _)| head.starts_with("data:") && head.contains("base64"))
        .map(|(_, body)| body)
        .unwrap_or(input);
    let clean: Vec<u8> = payload.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if clean.is_empty() || clean.len() % 4 != 0 {
        return None;
    }
    let val = |c: u8| -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some((c - b'A') as u32),
            b'a'..=b'z' => Some((c - b'a' + 26) as u32),
            b'0'..=b'9' => Some((c - b'0' + 52) as u32),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity(clean.len() / 4 * 3);
    for chunk in clean.chunks(4) {
        let a = val(chunk[0])?;
        let b = val(chunk[1])?;
        out.push(((a << 2) | (b >> 4)) as u8);
        if chunk[2] != b'=' {
            let c = val(chunk[2])?;
            out.push(((b << 4) | (c >> 2)) as u8);
            if chunk[3] != b'=' {
                let d = val(chunk[3])?;
                out.push(((c << 6) | d) as u8);
            }
        }
    }
    Some(out)
}

fn error_json(status: u16, code: &str, details: &str) -> Value {
    json!({"object": "error", "code": code, "status": status, "details": details})
}

fn room_err(e: RoomError) -> ApiError {
    let status = StatusCode::from_u16(e.http_status()).unwrap_or(StatusCode::BAD_REQUEST);
    api_err(status, e.code(), &e.to_string())
}

fn api_response(result: ApiResult) -> Response {
    match result {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err((status, Json(value))) => (status, Json(value)).into_response(),
    }
}

fn json_status(status: StatusCode, value: Value) -> Response {
    (status, Json(value)).into_response()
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
        let mime = mime_for_path(normalized);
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

fn lock_store(state: &AppState) -> std::result::Result<std::sync::MutexGuard<'_, Store>, ApiError> {
    state
        .store
        .lock()
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))
}

fn query_value(query: &HashMap<String, String>, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(v) = query.get(*key) {
            if !v.trim().is_empty() {
                return Some(v.trim().to_string());
            }
        }
    }
    None
}

fn parse_body(body: std::result::Result<Json<Value>, JsonRejection>) -> std::result::Result<Value, ApiError> {
    let Json(value) = body.map_err(|e| {
        api_err(
            StatusCode::BAD_REQUEST,
            "bad_request",
            &format!("invalid JSON body: {e}"),
        )
    })?;
    if !value.is_object() {
        return Err(api_err(
            StatusCode::BAD_REQUEST,
            "bad_request",
            "JSON body must be an object",
        ));
    }
    Ok(value)
}

// ---------------------------------------------------------------------------
// HTTP handlers
// ---------------------------------------------------------------------------

fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(http_healthz))
        .route("/provenance", get(http_provenance))
        .route("/stats", get(http_stats))
        .route("/api/stats", get(http_stats))
        .route("/api/rooms", get(http_rooms).post(http_create_room))
        .route("/api/games", get(http_games))
        .route("/api/game/get_and_clean", get(http_games))
        .route("/api/rooms/{code}", get(http_room).delete(http_delete_room))
        .route("/api/rooms/{code}/state", get(http_room))
        .route("/api/rooms/{code}/join", post(http_join_room))
        .route("/api/rooms/{code}/leave", post(http_leave_room))
        .route("/api/rooms/{code}/action", post(http_room_action))
        .route("/api/rooms/{code}/log", get(http_room_log))
        .route("/api/rooms/{code}/history", get(http_room_history))
        .route("/api/rooms/{code}/share", get(http_room_share))
        .route("/api/rooms/{code}/connect", post(http_playground_connect_code))
        .route("/api/rooms/{code}/message", post(http_playground_message_code))
        .route("/api/decks", get(http_decks).post(http_create_deck))
        .route("/api/decks/{id}", get(http_deck).delete(http_delete_deck))
        .route("/api/decks/{id}/shuffle", post(http_deck_shuffle))
        .route("/api/deck/parse", post(http_deck_parse))
        .route("/deck/parse", post(http_deck_parse))
        .route("/api/deck/{id}/detail", get(http_deck))
        .route("/deck/{id}/detail", get(http_deck))
        .route("/api/users/{username}/decks", get(http_user_decks))
        .route("/user/{username}/decks", get(http_user_decks))
        .route("/api/user/create", post(http_user_create))
        .route("/user/create", get(http_user_create).post(http_user_create))
        .route("/api/accounts/register", post(http_register))
        .route("/api/accounts/login", post(http_login))
        .route("/api/accounts/me", get(http_me))
        .route("/api/ajax/login/authenticate", post(http_ajax_login))
        .route("/ajax/login/authenticate", post(http_ajax_login))
        .route("/api/cards/search", get(http_cards_search))
        .route("/cards/search", get(http_cards_search))
        .route("/api/cards/{id}", get(http_card))
        .route("/card/{id}", get(http_card))
        .route("/cards", post(http_batch_cards))
        .route("/api/sets", get(http_sets))
        .route("/sets", get(http_sets))
        .route("/api/set/{id}", get(http_set))
        .route("/set/{id}", get(http_set))
        .route("/api/set/{id}/cards", get(http_set_cards))
        .route("/set/{id}/cards", get(http_set_cards))
        .route("/api/images", get(http_images).post(http_image_post))
        .route("/api/images/{name}", get(http_image))
        .route("/api/export", get(http_export))
        .route("/api/import", post(http_import))
        .route("/api/sample-deck", get(http_sample_deck))
        .route("/ws", get(http_ws))
        .route("/ws_server.php", get(http_ws))
        .route("/", get(http_ui))
        .route("/index.php", get(http_ui))
        .route("/play.php", get(http_ui))
        .route("/deckbuilder.php", get(http_ui))
        .route("/lobby", get(http_ui))
        .route("/deck-builder", get(http_ui))
        .route("/playground/{id}", get(http_playground_ui))
        .route("/playground/{id}/connect", post(http_playground_connect))
        .route("/playground/{id}/message", post(http_playground_message))
        .route("/r/{code}", get(http_shared_room_ui))
        .route("/spectate/{code}", get(http_spectate_ui))
        .route("/room/{code}", get(http_shared_room_ui))
        .route("/{*path}", any(http_asset))
        .fallback(http_fallback)
        .layer(DefaultBodyLimit::max(8 * 1024 * 1024))
        .with_state(state)
}

async fn http_healthz(State(state): State<AppState>) -> Json<Value> {
    let counts = {
        let store = state.store.lock().unwrap();
        store.counts().unwrap_or_else(|_| json!({}))
    };
    Json(health_payload(
        core::PORT_ID,
        json!({
            "runtime": RUNTIME,
            "rooms": counts["rooms"],
            "decks": counts["decks"],
            "users": counts["users"],
            "images": counts["images"],
            "cards": counts["cards"],
            "sets": counts["sets"],
            "events": counts["events"],
            "routes": ROUTE_COUNT,
            "ui_assets": port_ui::asset_count() + CrateAssets::iter().count(),
            "room_kinds": ["mtgas", "mtgnode", "senseis"],
            "fixture_cards_sha256": sha256_hex(FIXTURE_CARDS.as_bytes()),
            "fixture_decks_sha256": sha256_hex(FIXTURE_DECKS.as_bytes()),
            "fixture_sample_deck_sha256": sha256_hex(FIXTURE_SAMPLE_DECK.as_bytes()),
            "source_mode": "fixtures-only",
            "scraping": "disabled",
            "network": "disabled"
        }),
    ))
}

async fn http_provenance(State(state): State<AppState>) -> Response {
    let store = state.store.lock().unwrap();
    json_status(StatusCode::OK, provenance_value(&store))
}

async fn http_stats(State(state): State<AppState>) -> Response {
    let result = (|| -> ApiResult {
        let store = lock_store(&state)?;
        let mut counts = store.counts().map_err(room_err)?;
        counts["object"] = json!("stats");
        Ok(counts)
    })();
    api_response(result)
}

async fn http_rooms(State(state): State<AppState>) -> Response {
    let result = (|| -> ApiResult {
        let store = lock_store(&state)?;
        store.rooms().map_err(room_err)
    })();
    api_response(result)
}

async fn http_games(State(state): State<AppState>) -> Response {
    let result = (|| -> ApiResult {
        let store = lock_store(&state)?;
        let rooms = store.rooms().map_err(room_err)?;
        Ok(json!({
            "object": "games",
            "total": rooms["rooms"].as_array().map(|a| a.len()).unwrap_or(0),
            "games": rooms["rooms"],
            "rooms": rooms["rooms"]
        }))
    })();
    api_response(result)
}

async fn http_create_room(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = parse_body(body)?;
        let code = body
            .get("code")
            .or_else(|| body.get("roomId"))
            .or_else(|| body.get("room_id"))
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let name = body.get("name").and_then(|v| v.as_str()).map(|s| s.to_string());
        let kind = body
            .get("kind")
            .and_then(|v| v.as_str())
            .unwrap_or("senseis");
        let password = body
            .get("password")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let max_seats = body.get("max_seats").and_then(|v| v.as_u64()).map(|v| v as usize);
        let starting_life = body
            .get("starting_life")
            .and_then(|v| v.as_i64())
            .or_else(|| body.get("life").and_then(|v| v.as_i64()));
        let self_play = body
            .get("self_play")
            .or_else(|| body.get("debug"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let user_id = body
            .get("user_id")
            .or_else(|| body.get("userId"))
            .and_then(|v| v.as_str())
            .unwrap_or("host")
            .to_string();
        let host_name = body.get("host_name").and_then(|v| v.as_str());
        let store = lock_store(&state)?;
        let (_, value) = create_room_with_code(
            &store,
            code,
            name.as_deref(),
            kind,
            password.as_deref(),
            max_seats,
            starting_life,
            self_play,
            &user_id,
            host_name,
        )
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?;
        Ok(value)
    })();
    api_response(result)
}

async fn http_room(State(state): State<AppState>, AxPath(code): AxPath<String>) -> Response {
    let result = (|| -> ApiResult {
        let store = lock_store(&state)?;
        let room = store.get_room(&code).map_err(room_err)?;
        Ok(room.to_json())
    })();
    api_response(result)
}

async fn http_delete_room(State(state): State<AppState>, AxPath(code): AxPath<String>) -> Response {
    let result = (|| -> ApiResult {
        let store = lock_store(&state)?;
        store.delete_room(&code).map_err(room_err)
    })();
    api_response(result)
}

async fn http_join_room(
    State(state): State<AppState>,
    AxPath(code): AxPath<String>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = parse_body(body)?;
        let user_id = body
            .get("user_id")
            .or_else(|| body.get("userId"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "MISSING_USER_ID", "`user_id` is required"))?;
        let name = body.get("name").and_then(|v| v.as_str());
        let life = body
            .get("life")
            .and_then(|v| v.as_i64())
            .or_else(|| {
                body.get("life")
                    .and_then(|v| v.as_str())
                    .and_then(|s| s.parse::<i64>().ok())
            });
        let seat = body.get("seat").and_then(|v| v.as_u64()).map(|v| v as usize);
        let spectator = body
            .get("spectator")
            .or_else(|| body.get("spectatorMode"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let password = body.get("password").and_then(|v| v.as_str());
        let store = lock_store(&state)?;
        store
            .join_room(&code, user_id, name, life, seat, spectator, password)
            .map_err(room_err)
    })();
    let response = api_response(result);
    if response.status().is_success() {
        let _ = state.tx.send(json!({"type": "ROOM_LIST_CHANGED"}));
    }
    response
}

async fn http_leave_room(
    State(state): State<AppState>,
    AxPath(code): AxPath<String>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = parse_body(body)?;
        let user_id = body
            .get("user_id")
            .or_else(|| body.get("userId"))
            .and_then(|v| v.as_str());
        let seat = body.get("seat").and_then(|v| v.as_u64()).map(|v| v as usize);
        if user_id.is_none() && seat.is_none() {
            return Err(api_err(
                StatusCode::BAD_REQUEST,
                "bad_request",
                "`user_id` or `seat` is required",
            ));
        }
        let store = lock_store(&state)?;
        store.leave_room(&code, user_id, seat).map_err(room_err)
    })();
    api_response(result)
}

async fn http_room_action(
    State(state): State<AppState>,
    AxPath(code): AxPath<String>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = parse_body(body)?;
        let store = lock_store(&state)?;
        store.room_action(&code, &body).map_err(room_err)
    })();
    let response = api_response(result);
    if response.status().is_success() {
        let _ = state.tx.send(json!({"type": "ROOM_UPDATED"}));
    }
    response
}

async fn http_room_log(
    State(state): State<AppState>,
    AxPath(code): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let result = (|| -> ApiResult {
        let after = query
            .get("after")
            .and_then(|s| s.trim().parse::<i64>().ok())
            .unwrap_or(0);
        let store = lock_store(&state)?;
        store.room_log(&code, after).map_err(room_err)
    })();
    api_response(result)
}

async fn http_room_history(
    State(state): State<AppState>,
    AxPath(code): AxPath<String>,
) -> Response {
    let result = (|| -> ApiResult {
        let store = lock_store(&state)?;
        store.room_history(&code).map_err(room_err)
    })();
    api_response(result)
}

async fn http_room_share(
    State(state): State<AppState>,
    AxPath(code): AxPath<String>,
) -> Response {
    let result = (|| -> ApiResult {
        let store = lock_store(&state)?;
        let room = store.get_room(&code).map_err(room_err)?;
        Ok(json!({
            "object": "share",
            "room_code": room.code,
            "code": room.code,
            "share_path": format!("/r/{}", room.code),
            "share_url": format!("/r/{}", room.code),
            "kind": room.kind.as_str(),
            "password_required": room.password_required(),
            "kind_label": match room.kind { RoomKind::Mtgas => "mtgas tabletop", RoomKind::Mtgnode => "mtgnode tabletop", RoomKind::Senseis => "senseis-top life counter" }
        }))
    })();
    api_response(result)
}

fn user_id_from_body(store: &Store, body: &Value) -> ApiResult2<Option<i64>> {
    if let Some(uid) = body.get("user_id").and_then(|v| v.as_i64()) {
        return Ok(Some(uid));
    }
    if let Some(uname) = body
        .get("username")
        .or_else(|| body.get("user"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let id = store.user_id_by_username(uname).map_err(room_err)?;
        return Ok(Some(id));
    }
    Ok(None)
}

type ApiResult2<T> = std::result::Result<T, ApiError>;

async fn http_decks(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let result = (|| -> ApiResult {
        let store = lock_store(&state)?;
        let user = query
            .get("user")
            .or_else(|| query.get("username"))
            .map(|s| s.as_str());
        store.decks(user).map_err(room_err)
    })();
    api_response(result)
}

async fn http_create_deck(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = parse_body(body)?;
        let store = lock_store(&state)?;
        let user_id = user_id_from_body(&store, &body)?;
        let name = body
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Untitled Deck");
        let raw_text = if let Some(text) = body.get("text").and_then(|v| v.as_str()) {
            text.to_string()
        } else if let Some(cards) = body.get("cards").and_then(|v| v.as_array()) {
            let mut lines = String::new();
            for card in cards {
                let n = card.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
                let q = card
                    .get("qty")
                    .or_else(|| card.get("quantity"))
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0);
                if n.is_empty() || q <= 0 {
                    return Err(api_err(
                        StatusCode::BAD_REQUEST,
                        "bad_request",
                        "each card needs a name and positive qty",
                    ));
                }
                lines.push_str(&format!("{q} {n}\n"));
            }
            lines
        } else {
            return Err(api_err(
                StatusCode::BAD_REQUEST,
                "bad_request",
                "`text` or `cards` is required",
            ));
        };
        let source = body
            .get("source")
            .and_then(|v| v.as_str())
            .unwrap_or("api")
            .to_string();
        let (id, parsed, sha) = store
            .parse_and_insert_deck(user_id, Some(name), &raw_text, &source)
            .map_err(room_err)?;
        let mut deck = store.deck_detail(id).map_err(room_err)?;
        deck["import"] = json!({
            "sha256": sha,
            "total_cards": parsed.total_cards,
            "main_count": parsed.main_count,
            "sideboard_count": parsed.sideboard_count,
            "commander_count": parsed.commander_count,
            "unresolved": parsed.unresolved
        });
        Ok(deck)
    })();
    api_response(result)
}

async fn http_deck(State(state): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    let result = (|| -> ApiResult {
        let store = lock_store(&state)?;
        store.deck_detail(id).map_err(room_err)
    })();
    api_response(result)
}

async fn http_delete_deck(State(state): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    let result = (|| -> ApiResult {
        let store = lock_store(&state)?;
        store.delete_deck(id).map_err(room_err)
    })();
    api_response(result)
}

async fn http_deck_shuffle(
    State(state): State<AppState>,
    AxPath(id): AxPath<i64>,
    Query(query): Query<HashMap<String, String>>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let mut seed = query
            .get("seed")
            .and_then(|s| s.trim().parse::<i64>().ok());
        if let Ok(Json(value)) = body {
            if let Some(s) = value
                .get("seed")
                .and_then(|v| v.as_i64())
                .or_else(|| value.get("seed").and_then(|v| v.as_str()).and_then(|s| s.parse::<i64>().ok()))
            {
                seed = Some(s);
            }
        }
        let seed = seed.unwrap_or(1).max(0) as u64;
        let store = lock_store(&state)?;
        store.shuffle_deck(id, seed).map_err(room_err)
    })();
    api_response(result)
}

async fn http_deck_parse(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let text = if let Ok(Json(value)) = body {
            value
                .get("text")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .or_else(|| {
                    value
                        .get("format")
                        .and_then(|v| v.as_str())
                        .and_then(|_| value.get("data").and_then(|v| v.as_str()))
                        .map(|s| s.to_string())
                })
        } else {
            None
        }
        .or_else(|| query_value(&query, &["text", "data"]))
        .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "`text` is required"))?;
        let store = lock_store(&state)?;
        let parsed = store.parse_deck_text(&text).map_err(room_err)?;
        Ok(json!({
            "object": "parsed_deck",
            "format": "plain",
            "cards": parsed.cards,
            "total_cards": parsed.total_cards,
            "main_count": parsed.main_count,
            "sideboard_count": parsed.sideboard_count,
            "commander_count": parsed.commander_count,
            "unresolved": parsed.unresolved
        }))
    })();
    api_response(result)
}

async fn http_user_decks(
    State(state): State<AppState>,
    AxPath(username): AxPath<String>,
) -> Response {
    let result = (|| -> ApiResult {
        let store = lock_store(&state)?;
        store.decks(Some(&username)).map_err(room_err)
    })();
    api_response(result)
}

async fn http_user_create(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let mut username = query_value(&query, &["username"]);
        let mut password = query_value(&query, &["password"]);
        if let Ok(Json(value)) = body {
            if username.is_none() {
                username = value
                    .get("username")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
            }
            if password.is_none() {
                password = value
                    .get("password")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
            }
        }
        let username =
            username.ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "`username` is required"))?;
        let password = password.unwrap_or_else(|| "test".to_string());
        let store = lock_store(&state)?;
        store.register_user(&username, &password).map_err(room_err)
    })();
    api_response(result)
}

async fn http_register(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = parse_body(body)?;
        let username = body
            .get("username")
            .and_then(|v| v.as_str())
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "`username` is required"))?;
        let password = body
            .get("password")
            .and_then(|v| v.as_str())
            .unwrap_or("test");
        let store = lock_store(&state)?;
        store.register_user(username, password).map_err(room_err)
    })();
    api_response(result)
}

async fn http_login(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = parse_body(body)?;
        let username = body
            .get("username")
            .and_then(|v| v.as_str())
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "`username` is required"))?;
        let password = body
            .get("password")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let store = lock_store(&state)?;
        store.authenticate_user(username, password).map_err(room_err)
    })();
    api_response(result)
}

fn token_from_request(headers: &axum::http::HeaderMap, query: &HashMap<String, String>) -> Option<String> {
    if let Some(v) = headers.get(header::AUTHORIZATION) {
        if let Ok(s) = v.to_str() {
            let s = s.trim();
            if let Some(rest) = s.strip_prefix("Bearer ").or_else(|| s.strip_prefix("bearer ")) {
                if !rest.trim().is_empty() {
                    return Some(rest.trim().to_string());
                }
            }
        }
    }
    query_value(query, &["token"])
}

async fn http_me(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let result = (|| -> ApiResult {
        let token = token_from_request(&headers, &query)
            .ok_or_else(|| api_err(StatusCode::UNAUTHORIZED, "INVALID_PASS", "missing bearer token"))?;
        let store = lock_store(&state)?;
        store.user_by_token(&token).map_err(room_err)
    })();
    api_response(result)
}

async fn http_ajax_login(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let mut username = query_value(&query, &["username"]);
        let mut password = query_value(&query, &["password"]);
        if let Ok(Json(value)) = body {
            if username.is_none() {
                username = value
                    .get("username")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
            }
            if password.is_none() {
                password = value
                    .get("password")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
            }
        }
        let Some(username) = username else {
            return Ok(json!({"authenticated": false, "code": "MISSING_USER_ID"}));
        };
        let password = password.unwrap_or_default();
        let store = lock_store(&state)?;
        match store.authenticate_user(&username, &password) {
            Ok(user) => Ok(json!({
                "authenticated": true,
                "token": user["token"],
                "user": user
            })),
            Err(e) => Ok(json!({"authenticated": false, "code": e.code()})),
        }
    })();
    api_response(result)
}

async fn http_cards_search(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let result = (|| -> ApiResult {
        let q = query_value(&query, &["query", "q", "name"])
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_query", "`query` is required"))?;
        let store = lock_store(&state)?;
        let cards = store.catalog.search(&q).map_err(room_err)?;
        let items: Vec<Value> = cards.iter().map(|c| card_json(&store, c)).collect();
        Ok(json!({
            "object": "card_search",
            "query": q,
            "total": items.len(),
            "cards": items
        }))
    })();
    api_response(result)
}

async fn http_card(State(state): State<AppState>, AxPath(id): AxPath<String>) -> Response {
    let result = (|| -> ApiResult {
        let store = lock_store(&state)?;
        let card = store.catalog.card_by_id(&id).ok_or_else(|| {
            api_err(
                StatusCode::NOT_FOUND,
                "not_found",
                &format!("card `{id}` not found"),
            )
        })?;
        Ok(card_json(&store, card))
    })();
    api_response(result)
}

async fn http_batch_cards(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let raw = if let Some(cards) = query.get("cards") {
            cards.clone()
        } else if let Ok(Json(value)) = body {
            match value.get("cards") {
                Some(Value::String(s)) => s.clone(),
                Some(v @ Value::Array(_)) => serde_json::to_string(v).map_err(|e| {
                    api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string())
                })?,
                _ => {
                    return Err(api_err(
                        StatusCode::BAD_REQUEST,
                        "bad_request",
                        "`cards` must be a JSON array or JSON string",
                    ))
                }
            }
        } else {
            return Err(api_err(
                StatusCode::BAD_REQUEST,
                "bad_request",
                "`cards` is required",
            ));
        };
        let ids: Vec<String> = match serde_json::from_str::<Value>(&raw) {
            Ok(Value::Array(arr)) => arr
                .into_iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect(),
            Ok(Value::String(s)) => vec![s],
            _ => {
                return Err(api_err(
                    StatusCode::BAD_REQUEST,
                    "bad_request",
                    "`cards` must be a JSON array of card ids",
                ))
            }
        };
        let store = lock_store(&state)?;
        let cards: Vec<Value> = ids
            .iter()
            .filter_map(|id| store.catalog.card_by_id(id))
            .map(|c| card_json(&store, c))
            .collect();
        Ok(json!({"object": "cards", "total": cards.len(), "cards": cards}))
    })();
    api_response(result)
}

async fn http_sets(State(state): State<AppState>) -> Response {
    let result = (|| -> ApiResult {
        let store = lock_store(&state)?;
        let sets = store.catalog.sets();
        Ok(json!({"object": "sets", "total": sets.len(), "sets": sets}))
    })();
    api_response(result)
}

async fn http_set(State(state): State<AppState>, AxPath(id): AxPath<String>) -> Response {
    let result = (|| -> ApiResult {
        let store = lock_store(&state)?;
        let cards = store.catalog.set_cards(&id);
        if cards.is_empty() {
            return Err(api_err(
                StatusCode::NOT_FOUND,
                "not_found",
                &format!("set `{id}` not found"),
            ));
        }
        let set = store
            .catalog
            .sets()
            .into_iter()
            .find(|s| s["code"].as_str().map(|c| c.eq_ignore_ascii_case(&id)).unwrap_or(false))
            .unwrap_or_else(|| json!({"code": id.to_ascii_uppercase(), "card_count": cards.len()}));
        Ok(json!({"object": "set", "set": set}))
    })();
    api_response(result)
}

async fn http_set_cards(State(state): State<AppState>, AxPath(id): AxPath<String>) -> Response {
    let result = (|| -> ApiResult {
        let store = lock_store(&state)?;
        let cards = store.catalog.set_cards(&id);
        if cards.is_empty() {
            return Err(api_err(
                StatusCode::NOT_FOUND,
                "not_found",
                &format!("set `{id}` not found"),
            ));
        }
        let items: Vec<Value> = cards.iter().map(|c| card_json(&store, c)).collect();
        Ok(json!({
            "object": "set_cards",
            "set": id.to_ascii_uppercase(),
            "total": items.len(),
            "cards": items
        }))
    })();
    api_response(result)
}

async fn http_images(State(state): State<AppState>) -> Response {
    let result = (|| -> ApiResult {
        let store = lock_store(&state)?;
        store.images().map_err(room_err)
    })();
    api_response(result)
}

async fn http_image(State(state): State<AppState>, AxPath(name): AxPath<String>) -> Response {
    let store = state.store.lock().unwrap();
    match store.image_for(&name) {
        Some((mime, data, _meta)) => bytes_response(&mime, data),
        None => json_status(
            StatusCode::NOT_FOUND,
            error_json(
                404,
                "not_found",
                &format!("no local card image `{name}` imported; remote fetch is disabled"),
            ),
        ),
    }
}

async fn http_image_post(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = parse_body(body)?;
        let name = body
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "`name` is required"))?;
        let content = body.get("content").and_then(|v| v.as_str());
        let content_b64 = body.get("content_base64").and_then(|v| v.as_str());
        if content.is_none() && content_b64.is_none() {
            return Err(api_err(
                StatusCode::BAD_REQUEST,
                "bad_request",
                "`content` or `content_base64` is required",
            ));
        }
        let decoded: Option<Vec<u8>> = if let Some(b64) = content_b64 {
            if b64.len() > 6 * 1024 * 1024 {
                return Err(api_err(
                    StatusCode::BAD_REQUEST,
                    "bad_request",
                    "base64 image payload is too large (max 4 MiB decoded)",
                ));
            }
            Some(decode_base64(b64).ok_or_else(|| {
                api_err(
                    StatusCode::BAD_REQUEST,
                    "bad_request",
                    "`content_base64` is not valid base64",
                )
            })?)
        } else {
            None
        };
        let filename = body
            .get("filename")
            .and_then(|v| v.as_str())
            .unwrap_or_else(|| {
                let text = content.unwrap_or("");
                if text.trim_start().starts_with("<svg")
                    || decoded
                        .as_ref()
                        .map(|b| b.starts_with(b"<svg") || b.windows(4).any(|w| w == b"<svg"))
                        .unwrap_or(false)
                {
                    "card.svg"
                } else {
                    "card.bin"
                }
            });
        let store = lock_store(&state)?;
        let result = match decoded {
            Some(bytes) => store.import_image_bytes(&bytes, filename, name, "api:local"),
            None => store.import_image_bytes(content.unwrap_or("").as_bytes(), filename, name, "api:local"),
        };
        result.map_err(room_err)
    })();
    api_response(result)
}

async fn http_export(State(state): State<AppState>) -> Response {
    let result = (|| -> ApiResult {
        let store = lock_store(&state)?;
        store
            .export_snapshot()
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))
    })();
    api_response(result)
}

async fn http_import(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = parse_body(body)?;
        let raw = serde_json::to_string(&body)
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?;
        let store = lock_store(&state)?;
        store
            .import_snapshot(&raw, "api:import")
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))
    })();
    api_response(result)
}

async fn http_sample_deck() -> Response {
    let mut response = (StatusCode::OK, FIXTURE_SAMPLE_DECK.to_string()).into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    response
}

async fn http_ui() -> Response {
    ui_response("/")
}

async fn http_playground_ui(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
) -> Response {
    if id.eq_ignore_ascii_case("debug") {
        let store = state.store.lock().unwrap();
        if store.get_room("DEBUG").is_err() {
            let _ = store.create_room(
                "DEBUG",
                Some("Debug"),
                "mtgnode",
                None,
                Some(2),
                Some(DEFAULT_LIFE as i64),
                true,
                "local",
                Some("Player 1"),
            );
        }
        drop(store);
        return ui_response("/");
    }
    let store = state.store.lock().unwrap();
    if store.get_room(&id).is_err() {
        return json_status(
            StatusCode::NOT_FOUND,
            error_json(404, "not_found", &format!("no game/room `{id}`")),
        );
    }
    drop(store);
    ui_response("/")
}

async fn http_shared_room_ui(
    State(state): State<AppState>,
    AxPath(code): AxPath<String>,
) -> Response {
    let store = state.store.lock().unwrap();
    if store.get_room(&code).is_err() {
        return json_status(
            StatusCode::NOT_FOUND,
            error_json(404, "ROOM_NOT_FOUND", &format!("room `{code}` does not exist")),
        );
    }
    drop(store);
    ui_response("/")
}

async fn http_spectate_ui(
    State(state): State<AppState>,
    AxPath(code): AxPath<String>,
) -> Response {
    let store = state.store.lock().unwrap();
    if store.get_room(&code).is_err() {
        return json_status(
            StatusCode::NOT_FOUND,
            error_json(404, "ROOM_NOT_FOUND", &format!("room `{code}` does not exist")),
        );
    }
    drop(store);
    ui_response("/")
}

async fn http_playground_connect_code(
    State(state): State<AppState>,
    AxPath(code): AxPath<String>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    playground_connect(state, code, body).await
}

async fn http_playground_connect(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    playground_connect(state, id, body).await
}

async fn playground_connect(
    state: AppState,
    code: String,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = if let Ok(Json(v)) = body { v } else { json!({}) };
        let user_id = body
            .get("user_id")
            .or_else(|| body.get("userId"))
            .and_then(|v| v.as_str())
            .unwrap_or("local");
        let name = body.get("name").and_then(|v| v.as_str());
        let seat = body.get("seat").and_then(|v| v.as_u64()).map(|v| v as usize);
        let store = lock_store(&state)?;
        let room = store.get_room(&code).map_err(room_err)?;
        match store.join_room(&code, user_id, name, None, seat, false, None) {
            Ok(joined) => {
                let player = joined["seat"].as_u64().unwrap_or(1);
                Ok(json!({
                    "object": "connect",
                    "player": player,
                    "seat": player,
                    "user_id": user_id,
                    "debug": room.self_play,
                    "self_play": room.self_play,
                    "kicked": false,
                    "room_code": room.code,
                    "room": joined["room"],
                    "users": joined["users"]
                }))
            }
            Err(RoomError::RoomFull) => Ok(json!({"object": "connect", "kicked": true, "reason": "ROOM_FULL"})),
            Err(e) => Err(room_err(e)),
        }
    })();
    api_response(result)
}

async fn http_playground_message_code(
    State(state): State<AppState>,
    AxPath(code): AxPath<String>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    playground_message(state, code, body).await
}

async fn http_playground_message(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    playground_message(state, id, body).await
}

async fn playground_message(
    state: AppState,
    code: String,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = if let Ok(Json(v)) = body { v } else { json!({}) };
        let mut action_body = serde_json::Map::new();
        if let Some(head) = body.get("head").and_then(|v| v.as_str()) {
            action_body.insert("type".into(), json!(head));
        }
        if let Some(inner) = body.get("body") {
            if let Some(obj) = inner.as_object() {
                for (k, v) in obj {
                    action_body.insert(k.clone(), v.clone());
                }
            }
        }
        if let Some(obj) = body.as_object() {
            for (k, v) in obj {
                if k != "head" && k != "body" && !action_body.contains_key(k) {
                    action_body.insert(k.clone(), v.clone());
                }
            }
        }
        let action_value = Value::Object(action_body);
        let store = lock_store(&state)?;
        store.room_action(&code, &action_value).map_err(room_err)
    })();
    let response = api_response(result);
    if response.status().is_success() {
        let _ = state.tx.send(json!({"type": "ROOM_UPDATED"}));
    }
    response
}

async fn http_asset(AxPath(path): AxPath<String>) -> Response {
    ui_response(&path)
}

async fn http_fallback() -> Response {
    json_status(
        StatusCode::NOT_FOUND,
        error_json(404, "not_found", "route not found"),
    )
}

// ---------------------------------------------------------------------------
// WebSocket shared room protocol
// ---------------------------------------------------------------------------

async fn http_ws(ws: WebSocketUpgrade, State(state): State<AppState>) -> Response {
    ws.on_upgrade(move |socket| ws_session(socket, state))
}

async fn ws_send(ws: &mut WebSocket, value: &Value) -> bool {
    let text = serde_json::to_string(value).unwrap_or_else(|_| "{}".to_string());
    ws.send(Message::Text(text.into())).await.is_ok()
}

async fn ws_session(mut ws: WebSocket, state: AppState) {
    let mut rx = state.tx.subscribe();
    let mut current_room: Option<String> = None;
    let mut current_user: Option<String> = None;
    let mut current_password: Option<String> = None;
    loop {
        tokio::select! {
            incoming = ws.recv() => {
                let Some(Ok(message)) = incoming else { break; };
                match message {
                    Message::Text(text) => {
                        let value: Value = match serde_json::from_str(&text) {
                            Ok(v) => v,
                            Err(_) => {
                                let _ = ws_send(&mut ws, &json!({"type": "WS_ERROR", "error": "UNKNOWN_ERROR", "cause": "parse"})).await;
                                continue;
                            }
                        };
                        let raw_type = value
                            .get("type")
                            .or_else(|| value.get("action"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        let action = raw_type.trim().to_ascii_uppercase().replace([' ', '-'], "_");
                        match action.as_str() {
                            "LIST_ROOMS_REQUEST" => {
                                let result = {
                                    let store = state.store.lock().unwrap();
                                    store.rooms()
                                };
                                match result {
                                    Ok(rooms) => {
                                        let _ = ws_send(&mut ws, &json!({
                                            "type": "LIST_ROOMS_SUCCESS",
                                            "rooms": rooms["rooms"],
                                            "games": rooms["rooms"]
                                        })).await;
                                    }
                                    Err(e) => {
                                        let _ = ws_send(&mut ws, &json!({"type": "WS_ERROR", "error": e.code(), "cause": action})).await;
                                    }
                                }
                            }
                            "JOIN_ROOM_REQUEST" => {
                                let code = value
                                    .get("roomId")
                                    .or_else(|| value.get("room_id"))
                                    .or_else(|| value.get("code"))
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .to_string();
                                let user_id = value
                                    .get("userId")
                                    .or_else(|| value.get("user_id"))
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .to_string();
                                let password = value.get("password").and_then(|v| v.as_str()).map(|s| s.to_string());
                                let name = value.get("name").and_then(|v| v.as_str());
                                let life = value
                                    .get("life")
                                    .and_then(|v| v.as_i64())
                                    .or_else(|| value.get("life").and_then(|v| v.as_str()).and_then(|s| s.parse::<i64>().ok()));
                                let seat = value.get("seat").and_then(|v| v.as_u64()).map(|v| v as usize);
                                let spectator = value
                                    .get("spectatorMode")
                                    .or_else(|| value.get("spectator"))
                                    .and_then(|v| v.as_bool())
                                    .unwrap_or(false);
                                let result = {
                                    let store = state.store.lock().unwrap();
                                    store.join_room(&code, &user_id, name, life, seat, spectator, password.as_deref())
                                };
                                match result {
                                    Ok(joined) => {
                                        current_room = Some(code.to_ascii_uppercase());
                                        current_user = Some(user_id.clone());
                                        current_password = password.clone();
                                        let _ = ws_send(&mut ws, &json!({
                                            "type": "JOIN_ROOM_SUCCESS",
                                            "roomId": code.to_ascii_uppercase(),
                                            "code": code.to_ascii_uppercase(),
                                            "userId": user_id,
                                            "password": password,
                                            "seat": joined["seat"],
                                            "spectator": joined["spectator"],
                                            "reconnect": joined["reconnect"],
                                            "users": joined["users"],
                                            "room": joined["room"],
                                            "sharePath": joined["room"]["share_path"]
                                        })).await;
                                        let _ = state.tx.send(json!({"type": "ROOM_UPDATED", "room_code": code.to_ascii_uppercase()}));
                                    }
                                    Err(e) => {
                                        let _ = ws_send(&mut ws, &json!({"type": "WS_ERROR", "error": e.code(), "cause": action})).await;
                                    }
                                }
                            }
                            "LEAVE_ROOM_REQUEST" => {
                                let code = value
                                    .get("roomId")
                                    .or_else(|| value.get("room_id"))
                                    .or_else(|| value.get("code"))
                                    .and_then(|v| v.as_str())
                                    .map(|s| s.to_string())
                                    .or_else(|| current_room.clone())
                                    .unwrap_or_default();
                                let user_id = value
                                    .get("userId")
                                    .or_else(|| value.get("user_id"))
                                    .and_then(|v| v.as_str())
                                    .map(|s| s.to_string())
                                    .or_else(|| current_user.clone());
                                let result = {
                                    let store = state.store.lock().unwrap();
                                    store.leave_room(&code, user_id.as_deref(), None)
                                };
                                match result {
                                    Ok(_) => {
                                        let _ = ws_send(&mut ws, &json!({"type": "LEAVE_ROOM_SUCCESS", "roomId": code.to_ascii_uppercase()})).await;
                                        if current_room.as_deref() == Some(code.to_ascii_uppercase().as_str()) {
                                            current_room = None;
                                            current_user = None;
                                            current_password = None;
                                        }
                                        let _ = state.tx.send(json!({"type": "ROOM_UPDATED", "room_code": code.to_ascii_uppercase()}));
                                    }
                                    Err(e) => {
                                        let _ = ws_send(&mut ws, &json!({"type": "WS_ERROR", "error": e.code(), "cause": action})).await;
                                    }
                                }
                            }
                            _ => {
                                // Any shared room action (SET_LIFE_REQUEST, INCREMENT_LIFE, DRAW, CHAT, ...).
                                let code = value
                                    .get("roomId")
                                    .or_else(|| value.get("room_id"))
                                    .or_else(|| value.get("code"))
                                    .and_then(|v| v.as_str())
                                    .map(|s| s.to_string())
                                    .or_else(|| current_room.clone())
                                    .unwrap_or_default();
                                let mut action_value = value.clone();
                                if let Some(obj) = action_value.as_object_mut() {
                                    if !obj.contains_key("user_id") && !obj.contains_key("userId") {
                                        if let Some(uid) = &current_user {
                                            obj.insert("user_id".into(), json!(uid));
                                        }
                                    }
                                    if !obj.contains_key("password") {
                                        if let Some(p) = &current_password {
                                            obj.insert("password".into(), json!(p));
                                        }
                                    }
                                }
                                let result = {
                                    let store = state.store.lock().unwrap();
                                    store.room_action(&code, &action_value)
                                };
                                match result {
                                    Ok(result) => {
                                        let _ = ws_send(&mut ws, &json!({
                                            "type": "UPDATE_USERS",
                                            "roomId": code.to_ascii_uppercase(),
                                            "users": result["users"],
                                            "room": result["room"],
                                            "action_result": result
                                        })).await;
                                        let _ = state.tx.send(json!({"type": "ROOM_UPDATED", "room_code": code.to_ascii_uppercase()}));
                                    }
                                    Err(e) => {
                                        let _ = ws_send(&mut ws, &json!({"type": "WS_ERROR", "error": e.code(), "cause": action})).await;
                                    }
                                }
                            }
                        }
                    }
                    Message::Close(_) => break,
                    _ => {}
                }
            }
            broadcast = rx.recv() => {
                match broadcast {
                    Ok(event) => {
                        let event_type = event.get("type").and_then(|v| v.as_str()).unwrap_or("");
                        if event_type == "ROOM_UPDATED" || event_type == "ROOM_LIST_CHANGED" {
                            let code = event.get("room_code").and_then(|v| v.as_str());
                            let relevant = match (code, &current_room) {
                                (Some(c), Some(cur)) => c.eq_ignore_ascii_case(cur),
                                (None, _) => true,
                                _ => false,
                            };
                            if relevant {
                                if let Some(room_code) = &current_room {
                                    let payload = {
                                        let store = state.store.lock().unwrap();
                                        match store.get_room(room_code) {
                                            Ok(room) => json!({
                                                "type": "UPDATE_USERS",
                                                "roomId": room.code,
                                                "users": room.users_senseis(None),
                                                "room": room.to_json()
                                            }),
                                            Err(_) => json!({"type": "LIST_ROOMS_SUCCESS"}),
                                        }
                                    };
                                    if payload["type"] == "LIST_ROOMS_SUCCESS" {
                                        let rooms = {
                                            let store = state.store.lock().unwrap();
                                            store.rooms().unwrap_or_else(|_| json!({"rooms": []}))
                                        };
                                        let _ = ws_send(&mut ws, &json!({"type": "LIST_ROOMS_SUCCESS", "rooms": rooms["rooms"], "games": rooms["rooms"]})).await;
                                    } else {
                                        let _ = ws_send(&mut ws, &payload).await;
                                    }
                                }
                            }
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        }
    }
    if let (Some(code), Some(user_id)) = (current_room, current_user) {
        let store = state.store.lock().unwrap();
        let _ = store.leave_room(&code, Some(&user_id), None);
        drop(store);
        let _ = state.tx.send(json!({"type": "ROOM_UPDATED", "room_code": code}));
    }
}

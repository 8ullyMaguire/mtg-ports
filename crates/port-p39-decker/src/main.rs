//! P39 — decker parity port binary (headless CLI + upstream positional CLI + HTTP + embedded UI).

use anyhow::{anyhow, bail, Context, Result};
use axum::body::Bytes;
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, StatusCode, Uri};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use clap::{Parser as ClapParser, Subcommand};
use port_core::{health_payload, resolve_data_dir, sha256_hex};
use port_p39_decker::{
    build_face_url, deck_to_json, export_tts_with_sheet, fixture_hashes, identify_header,
    identify_text, parse_deck_json_payload, parse_deck_text, parse_json_tolerant, parse_tts_json,
    App, Deck, ListQuery, TtsOptions, TtsShape, DEFAULT_FACE_BASE, PORT_ID,
};
use rust_embed::RustEmbed;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

type Shared = Arc<Mutex<App>>;

#[derive(RustEmbed)]
#[folder = "assets/"]
struct OwnAssets;

#[derive(ClapParser)]
#[command(
    name = "port-p39-decker",
    version,
    about = "Local clean-room decker parity port (Tabletop Simulator deck export/load, deck editor, CLI/API/UI)",
    subcommand_precedence_over_arg = true
)]
struct Cli {
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,
    /// Accepted for the common ports surface; every non-serve command runs headless.
    #[arg(long, global = true)]
    headless: bool,
    #[arg(long, global = true)]
    import: Option<PathBuf>,
    #[arg(long, global = true)]
    export: Option<PathBuf>,

    /// Upstream decker positional deck file: parse and export a Tabletop Simulator DeckCustom JSON.
    #[arg(value_name = "DECK_FILE")]
    file: Option<PathBuf>,
    /// Upstream `-o` output file for the positional deck export.
    #[arg(short = 'o', long = "output")]
    output: Option<PathBuf>,
    /// Upstream `-I` identify the game header in the deck file and print its id.
    #[arg(short = 'I', long = "identify")]
    identify: bool,
    /// Upstream `-g` override the game id for the positional deck export.
    #[arg(short = 'g', long = "game")]
    game: Option<String>,
    /// Upstream `-d` download one card image (network + card art; blocked offline here).
    #[arg(short = 'd', long = "download")]
    download: Option<String>,
    /// Deck-sheet image URL base for positional export (default http://localhost:20002/).
    #[arg(long)]
    face_base: Option<String>,
    /// Back image URL for positional export (defaults to empty string, like upstream).
    #[arg(long)]
    back_url: Option<String>,
    /// TTS export shape: save (ObjectStates wrapper, default) or bare (DeckCustom object).
    #[arg(long)]
    shape: Option<String>,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    Serve {
        #[arg(long, default_value = "127.0.0.1:18139")]
        addr: String,
    },
    Status,
    Identify {
        file: PathBuf,
    },
    Parse {
        file: PathBuf,
        #[arg(long, default_value = "json")]
        format: String,
    },
    Export {
        selector: String,
        #[arg(long, default_value = "tts")]
        format: String,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long, default_value = DEFAULT_FACE_BASE)]
        face_base: String,
        #[arg(long)]
        back_url: Option<String>,
        #[arg(long, default_value = "save")]
        shape: String,
    },
    /// Save a deck as a `decker-deck-v1` .json deck file.
    Save {
        selector: String,
        #[arg(long)]
        out: PathBuf,
    },
    /// Load/validate a TTS DeckCustom JSON, deck JSON or .deck text file (saves into SQLite).
    Load {
        file: PathBuf,
        #[arg(long)]
        validate_only: bool,
    },
    ValidateTts {
        file: PathBuf,
    },
    List {
        #[arg(long)]
        q: Option<String>,
        #[arg(long)]
        game: Option<String>,
        #[arg(long)]
        limit: Option<i64>,
        #[arg(long)]
        offset: Option<i64>,
    },
    Show {
        selector: String,
    },
    Stats {
        selector: String,
    },
    Create {
        name: String,
        #[arg(long, default_value = "Magic: The Gathering")]
        header: String,
    },
    AddCard {
        selector: String,
        copies: u32,
        name: String,
    },
    RemoveCard {
        selector: String,
        name: String,
        #[arg(long)]
        copies: Option<u32>,
    },
    Delete {
        selector: String,
    },
    Import {
        file: PathBuf,
        #[arg(long)]
        source: Option<String>,
    },
    ExportAll {
        #[arg(long, default_value = "deckjson")]
        format: String,
        #[arg(long)]
        out: Option<PathBuf>,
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
    fs::read_to_string(path).with_context(|| format!("read {}", path.display()))
}

fn write_file_with_parent(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(path, bytes).with_context(|| format!("write {}", path.display()))
}

fn parse_summary(deck: &Deck) -> Value {
    let total: u32 = deck.cards.iter().map(|c| c.copies).sum();
    let mut copies = serde_json::Map::new();
    for card in &deck.cards {
        copies.insert(card.name.clone(), json!(card.copies));
    }
    json!({
        "header": deck.header,
        "game": deck.game,
        "total_cards": total,
        "distinct_cards": deck.cards.len(),
        "copies": copies,
        "cards": deck.cards
    })
}

fn validate_payload(raw: &str) -> Result<Value> {
    let trimmed = raw.trim_start();
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
    let value: Value = parse_json_tolerant(trimmed)?;
        let is_tts = value
            .get("ObjectStates")
            .map(Value::is_array)
            .unwrap_or(false)
            || value.get("DeckIDs").is_some()
            || (value.get("Name").and_then(Value::as_str) == Some("DeckCustom"));
        if is_tts {
            let loaded = parse_tts_json(trimmed)?;
            Ok(json!({"kind": "tts", "valid": true, "deck": loaded}))
        } else {
            let decks = parse_deck_json_payload(trimmed, None)?;
            let parsed: Vec<Value> = decks
                .iter()
                .map(|(name, deck)| {
                    let mut v = parse_summary(deck);
                    if let Some(obj) = v.as_object_mut() {
                        obj.insert("name".to_string(), json!(name));
                    }
                    v
                })
                .collect();
            Ok(json!({
                "kind": "deckjson",
                "valid": true,
                "count": parsed.len(),
                "decks": parsed
            }))
        }
    } else {
        let deck = parse_deck_text(raw)?;
        Ok(json!({"kind": "decktext", "valid": true, "deck": parse_summary(&deck)}))
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    let _ = cli.headless;
    let data_dir = resolve_data_dir(PORT_ID, cli.data_dir.as_deref())?;
    let app = App::open(&data_dir)?;

    // Upstream `decker -d <card>` downloads a single card image into the
    // ~/.cache/decker/cards/<game>/ cache over the network. This local-first
    // port has no network and bundles no card art, so the flag is recognised
    // and fails clearly instead of silently fetching or inventing art.
    if let Some(card) = &cli.download {
        let card = card.trim();
        if card.is_empty() {
            bail!("bad_query: -d card name must not be empty");
        }
        let game = cli
            .game
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("none");
        bail!("{}", download_blocked_error(card, game));
    }

    if let Some(path) = &cli.import {
        let result = app.import_file(path, None)?;
        print_json(&result);
    }
    if let Some(path) = &cli.export {
        let doc = app.export_all_deckjson()?;
        if path.as_os_str() == "-" {
            print_json(&doc);
        } else {
            let bytes = serde_json::to_vec_pretty(&doc)?;
            write_file_with_parent(path, &bytes)?;
            print_json(&json!({
                "exported": true,
                "format": "deckjson",
                "file": path.display().to_string(),
                "decks": doc.as_array().map(|a| a.len()).unwrap_or(0),
                "bytes": bytes.len(),
                "sha256": sha256_hex(&bytes)
            }));
        }
    }

    // Upstream decker positional CLI: `decker [flags] file.deck`.
    if let Some(file) = &cli.file {
        let bytes = fs::read(file).with_context(|| format!("read {}", file.display()))?;
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| anyhow!("bad_request: deck file must be UTF-8"))?;
        if cli.identify {
            println!("{}", identify_text(text));
            return Ok(());
        }
        let mut deck = parse_deck_text(text)?;
        if let Some(game) = &cli.game {
            if !game.trim().is_empty() {
                deck.game = game.trim().to_string();
            }
        }
        let name = file
            .file_stem()
            .and_then(|s| s.to_str())
            .map(str::to_string)
            .unwrap_or_else(|| "Untitled Deck".to_string());
        let source = format!("cli:deck:{}", file.display());
        let sha = sha256_hex(&bytes);
        app.save_parsed_deck(&name, &deck, &source, &sha)?;
        let opts = TtsOptions {
            face_base: cli
                .face_base
                .clone()
                .unwrap_or_else(|| DEFAULT_FACE_BASE.to_string()),
            back_url: cli.back_url.clone(),
            shape: TtsShape::parse(cli.shape.as_deref().unwrap_or("save"))?,
        };
        let sheet_file = format!(
            "{}.jpg",
            file.file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("deck")
        );
        let tts = export_tts_with_sheet(&name, &sheet_file, &deck, &opts)?;
        let out = cli
            .output
            .clone()
            .unwrap_or_else(|| PathBuf::from(format!("{}.json", file.display())));
        write_file_with_parent(&out, tts.as_bytes())?;
        print_json(&json!({
            "exported": true,
            "format": "tts",
            "deck": name,
            "file": out.display().to_string(),
            "game": deck.game,
            "total_cards": deck.cards.iter().map(|c| c.copies).sum::<u32>(),
            "distinct_cards": deck.cards.len(),
            "bytes": tts.len(),
            "sha256": sha256_hex(tts.as_bytes()),
            "source_sha256": sha
        }));
        return Ok(());
    }

    let had_global_io = cli.import.is_some() || cli.export.is_some();
    let command = match cli.command {
        Some(c) => c,
        None if had_global_io => return Ok(()),
        None => Command::Serve {
            addr: "127.0.0.1:18139".into(),
        },
    };
    match command {
        Command::Serve { addr } => {
            let shared: Shared = Arc::new(Mutex::new(app));
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(async move {
                let router = build_router(shared);
                let listener = tokio::net::TcpListener::bind(&addr).await?;
                let bound = listener.local_addr()?;
                eprintln!("{PORT_ID} listening on http://{bound}");
                axum::serve(listener, router).await?;
                Ok::<(), anyhow::Error>(())
            })?;
        }
        Command::Status => print_json(&app.status_summary()?),
        Command::Identify { file } => {
            let text = read_text(&file)?;
            println!("{}", identify_text(&text));
        }
        Command::Parse { file, format } => {
            let text = read_text(&file)?;
            let deck = parse_deck_text(&text)?;
            match format.as_str() {
                "json" => print_json(&parse_summary(&deck)),
                "deck" | "deckjson" => {
                    let name = file
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("Deck");
                    print_json(&serde_json::from_str::<Value>(&deck_to_json(name, &deck)?)?);
                }
                other => bail!("bad_query: format must be json or deckjson (got '{other}')"),
            }
        }
        Command::Export {
            selector,
            format,
            out,
            face_base,
            back_url,
            shape,
        } => match format.as_str() {
            "tts" => {
                let opts = TtsOptions {
                    face_base,
                    back_url,
                    shape: TtsShape::parse(&shape)?,
                };
                let text = app.export_tts_text(&selector, &opts)?;
                match out {
                    Some(path) => {
                        write_file_with_parent(&path, text.as_bytes())?;
                        let row = app.find_deck(&selector)?;
                        print_json(&json!({
                            "exported": true,
                            "format": "tts",
                            "file": path.display().to_string(),
                            "deck": row.name,
                            "bytes": text.len(),
                            "sha256": sha256_hex(text.as_bytes()),
                            "shape": shape
                        }));
                    }
                    None => {
                        let stdout = std::io::stdout();
                        let mut handle = stdout.lock();
                        handle.write_all(text.as_bytes())?;
                        handle.flush()?;
                    }
                }
            }
            "deckjson" | "json" => {
                let text = app.deck_json_text(&selector)?;
                match out {
                    Some(path) => {
                        write_file_with_parent(&path, text.as_bytes())?;
                        let row = app.find_deck(&selector)?;
                        print_json(&json!({
                            "exported": true,
                            "format": "deckjson",
                            "file": path.display().to_string(),
                            "deck": row.name,
                            "bytes": text.len(),
                            "sha256": sha256_hex(text.as_bytes())
                        }));
                    }
                    None => {
                        let stdout = std::io::stdout();
                        let mut handle = stdout.lock();
                        handle.write_all(text.as_bytes())?;
                        handle.flush()?;
                    }
                }
            }
            other => bail!("bad_query: format must be tts or deckjson (got '{other}')"),
        },
        Command::Save { selector, out } => {
            let text = app.deck_json_text(&selector)?;
            write_file_with_parent(&out, text.as_bytes())?;
            let row = app.find_deck(&selector)?;
            print_json(&json!({
                "exported": true,
                "format": "deckjson",
                "file": out.display().to_string(),
                "deck": row.name,
                "bytes": text.len(),
                "sha256": sha256_hex(text.as_bytes())
            }));
        }
        Command::Load {
            file,
            validate_only,
        } => {
            let text = read_text(&file)?;
            if validate_only {
                print_json(&validate_payload(&text)?);
            } else {
                let result = app.import_file(&file, None)?;
                print_json(&result);
            }
        }
        Command::ValidateTts { file } => {
            let text = read_text(&file)?;
            let loaded = parse_tts_json(&text)?;
            print_json(&serde_json::to_value(&loaded)?);
        }
        Command::List {
            q,
            game,
            limit,
            offset,
        } => {
            let query = ListQuery {
                q,
                game,
                limit,
                offset,
            };
            print_json(&app.list_decks(&query)?);
        }
        Command::Show { selector } => print_json(&app.deck_detail(&selector)?),
        Command::Stats { selector } => {
            let row = app.find_deck(&selector)?;
            print_json(&App::deck_stats_value(&row));
        }
        Command::Create { name, header } => print_json(&app.create_deck(&name, &header)?),
        Command::AddCard {
            selector,
            copies,
            name,
        } => print_json(&app.add_card(&selector, &name, copies)?),
        Command::RemoveCard {
            selector,
            name,
            copies,
        } => print_json(&app.remove_card(&selector, &name, copies)?),
        Command::Delete { selector } => print_json(&app.delete_deck(&selector)?),
        Command::Import { file, source } => {
            let result = app.import_file(&file, source.as_deref())?;
            print_json(&result);
        }
        Command::ExportAll { format, out } => {
            let opts = TtsOptions::default();
            let doc = match format.as_str() {
                "deckjson" | "json" => app.export_all_deckjson()?,
                "tts" => app.export_all_tts(&opts)?,
                other => bail!("bad_query: format must be deckjson or tts (got '{other}')"),
            };
            match out {
                Some(path) => {
                    let bytes = serde_json::to_vec_pretty(&doc)?;
                    write_file_with_parent(&path, &bytes)?;
                    print_json(&json!({
                        "exported": true,
                        "format": format,
                        "file": path.display().to_string(),
                        "decks": doc.as_array().map(|a| a.len()).unwrap_or(0),
                        "bytes": bytes.len(),
                        "sha256": sha256_hex(&bytes)
                    }));
                }
                None => print_json(&doc),
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// HTTP surface
// ---------------------------------------------------------------------------

fn lock_app(state: &Shared) -> Result<std::sync::MutexGuard<'_, App>> {
    state
        .lock()
        .map_err(|_| anyhow!("internal_error: app lock poisoned"))
}

fn api_response(res: Result<Value>) -> Response {
    match res {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err(err) => error_response(err),
    }
}

fn error_response(err: anyhow::Error) -> Response {
    let msg = format!("{err:#}");
    let two_oh = |code: &str, rest: &str| {
        (
            StatusCode::BAD_REQUEST,
            code.to_string(),
            rest.trim().to_string(),
        )
    };
    let (status, code, message) = if let Some(rest) = msg.strip_prefix("bad_query:") {
        two_oh("bad_query", rest)
    } else if let Some(rest) = msg.strip_prefix("bad_request:") {
        two_oh("bad_request", rest)
    } else if let Some(rest) = msg.strip_prefix("bad_json:") {
        two_oh("bad_json", rest)
    } else if let Some(rest) = msg.strip_prefix("bad_tts:") {
        two_oh("bad_tts", rest)
    } else if let Some(rest) = msg.strip_prefix("bad_deck:") {
        two_oh("bad_deck", rest)
    } else if let Some(rest) = msg.strip_prefix("tts_mismatch:") {
        two_oh("tts_mismatch", rest)
    } else if let Some(rest) = msg.strip_prefix("not_found:") {
        (
            StatusCode::NOT_FOUND,
            "not_found".to_string(),
            rest.trim().to_string(),
        )
    } else if let Some(rest) = msg.strip_prefix("conflict:") {
        (
            StatusCode::CONFLICT,
            "conflict".to_string(),
            rest.trim().to_string(),
        )
    } else {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_error".to_string(),
            msg,
        )
    };
    (
        status,
        Json(json!({"error": code, "message": message})),
    )
        .into_response()
}

fn parse_limit(query: &HashMap<String, String>, key: &str) -> Result<Option<i64>> {
    match query.get(key) {
        None => Ok(None),
        Some(v) => v
            .parse::<i64>()
            .map(Some)
            .map_err(|_| anyhow!("bad_query: {key} must be an integer")),
    }
}

fn escape_html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn page_shell(title: &str, body: &str) -> String {
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
<title>{title}</title><link rel=\"stylesheet\" href=\"/assets/app.css\"></head>\
<body><a class=\"skip-link\" href=\"#main\">Skip to content</a>\
<header><h1>P39 decker local port</h1>\
<nav aria-label=\"Primary\"><a href=\"/\">Decks</a> <a href=\"/api/status\">Status API</a> \
<a href=\"/api/export?format=deckjson\">Export all deck JSON</a></nav></header>\
<main id=\"main\" tabindex=\"-1\">{body}</main>\
<footer class=\"muted\">Offline clean-room parity port of Splizard/decker 0.9.6 — .deck parser, classic TTS DeckCustom export/load, deck editor. No network or card art.</footer>\
<script src=\"/assets/app.js\"></script></body></html>"
    )
}

async fn healthz(State(state): State<Shared>) -> Response {
    let result = (|| -> Result<Value> {
        let app = lock_app(&state)?;
        let extra = app.health_extra()?;
        let mut payload = health_payload(PORT_ID, extra);
        if let Some(obj) = payload.as_object_mut() {
            obj.insert(
                "ui_assets".to_string(),
                json!(port_ui::asset_count() + OwnAssets::iter().count()),
            );
        }
        Ok(payload)
    })();
    api_response(result)
}

async fn api_status(State(state): State<Shared>) -> Response {
    api_response((|| {
        let app = lock_app(&state)?;
        app.status_summary()
    })())
}

async fn api_decks(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response((|| {
        let app = lock_app(&state)?;
        let list_query = ListQuery {
            q: query.get("q").cloned(),
            game: query.get("game").cloned(),
            limit: parse_limit(&query, "limit")?,
            offset: parse_limit(&query, "offset")?,
        };
        app.list_decks(&list_query)
    })())
}

async fn api_create_deck(
    State(state): State<Shared>,
    body: Bytes,
) -> Response {
    api_response((|| {
        let raw = std::str::from_utf8(&body)
            .map_err(|_| anyhow!("bad_request: body must be UTF-8"))?;
        let value: Value = serde_json::from_str(raw)
            .map_err(|e| anyhow!("bad_request: body must be JSON: {e}"))?;
        let name = value
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("bad_query: name is required"))?;
        let header = value.get("header").and_then(Value::as_str).unwrap_or("");
        let app = lock_app(&state)?;
        app.create_deck(name, header)
    })())
}

async fn api_deck(
    State(state): State<Shared>,
    AxPath(selector): AxPath<String>,
) -> Response {
    api_response((|| {
        let app = lock_app(&state)?;
        app.deck_detail(&selector)
    })())
}

async fn api_delete_deck(
    State(state): State<Shared>,
    AxPath(selector): AxPath<String>,
) -> Response {
    api_response((|| {
        let app = lock_app(&state)?;
        app.delete_deck(&selector)
    })())
}

async fn api_deck_stats(
    State(state): State<Shared>,
    AxPath(selector): AxPath<String>,
) -> Response {
    api_response((|| {
        let app = lock_app(&state)?;
        let row = app.find_deck(&selector)?;
        Ok(App::deck_stats_value(&row))
    })())
}

fn tts_options_from_query(query: &HashMap<String, String>) -> Result<TtsOptions> {
    let shape = TtsShape::parse(query.get("shape").map(String::as_str).unwrap_or("save"))?;
    Ok(TtsOptions {
        face_base: query
            .get("face_base")
            .cloned()
            .unwrap_or_else(|| DEFAULT_FACE_BASE.to_string()),
        back_url: query.get("back_url").cloned(),
        shape,
    })
}

async fn api_deck_tts(
    State(state): State<Shared>,
    AxPath(selector): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let result = (|| -> Result<Value> {
        let opts = tts_options_from_query(&query)?;
        let app = lock_app(&state)?;
        let text = app.export_tts_text(&selector, &opts)?;
        serde_json::from_str(&text).map_err(|e| anyhow!("bad_deck: TTS JSON invalid: {e}"))
    })();
    match result {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err(err) => error_response(err),
    }
}

async fn api_deck_json(
    State(state): State<Shared>,
    AxPath(selector): AxPath<String>,
) -> Response {
    api_response((|| {
        let app = lock_app(&state)?;
        app.deck_json_value(&selector)
    })())
}

async fn api_add_card(
    State(state): State<Shared>,
    AxPath(selector): AxPath<String>,
    body: Bytes,
) -> Response {
    api_response((|| {
        let raw = std::str::from_utf8(&body)
            .map_err(|_| anyhow!("bad_request: body must be UTF-8"))?;
        let value: Value = serde_json::from_str(raw)
            .map_err(|e| anyhow!("bad_request: body must be JSON: {e}"))?;
        let name = value
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("bad_query: card name is required"))?;
        let copies = value
            .get("copies")
            .and_then(Value::as_u64)
            .unwrap_or(1) as u32;
        let app = lock_app(&state)?;
        app.add_card(&selector, name, copies)
    })())
}

async fn api_remove_card(
    State(state): State<Shared>,
    AxPath((selector, name)): AxPath<(String, String)>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response((|| {
        let copies = match query.get("copies") {
            None => None,
            Some(v) => Some(
                v.parse::<u32>()
                    .map_err(|_| anyhow!("bad_query: copies must be a positive integer"))?,
            ),
        };
        let app = lock_app(&state)?;
        app.remove_card(&selector, &name, copies)
    })())
}

async fn api_identify(
    Query(query): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    let result = (|| -> Result<Value> {
        let header = if let Some(h) = query.get("header") {
            h.trim().to_string()
        } else {
            String::from_utf8(body.to_vec())
                .map_err(|_| anyhow!("bad_request: body must be UTF-8"))?
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .to_string()
        };
        if header.is_empty() {
            bail!("bad_query: header line is required");
        }
        Ok(json!({"header": header, "game": identify_header(&header)}))
    })();
    api_response(result)
}

async fn api_parse(body: Bytes) -> Response {
    api_response((|| {
        let raw = std::str::from_utf8(&body)
            .map_err(|_| anyhow!("bad_request: body must be UTF-8"))?;
        let deck = parse_deck_text(raw).map_err(|e| {
            let msg = format!("{e:#}");
            if msg.starts_with("bad_deck:") {
                anyhow!("bad_request: {msg}")
            } else {
                e
            }
        })?;
        Ok(parse_summary(&deck))
    })())
}

async fn api_validate_tts(body: Bytes) -> Response {
    api_response((|| {
        let raw = std::str::from_utf8(&body)
            .map_err(|_| anyhow!("bad_request: body must be UTF-8"))?;
        let loaded = parse_tts_json(raw)?;
        Ok(json!({"valid": true, "deck": loaded}))
    })())
}

async fn api_load_tts(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    api_response((|| {
        let raw = std::str::from_utf8(&body)
            .map_err(|_| anyhow!("bad_request: body must be UTF-8"))?;
        let loaded = parse_tts_json(raw)?;
        let save = matches!(
            query.get("save").map(String::as_str),
            Some("1") | Some("true") | Some("yes")
        );
        if save {
            let source = query
                .get("source")
                .cloned()
                .unwrap_or_else(|| "http:tts:load".to_string());
            let app = lock_app(&state)?;
            let imported = app.import_payload(raw, &source, None)?;
            Ok(json!({"valid": true, "saved": true, "deck": loaded, "import": imported}))
        } else {
            Ok(json!({"valid": true, "saved": false, "deck": loaded}))
        }
    })())
}

async fn api_import(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    api_response((|| {
        let raw = std::str::from_utf8(&body)
            .map_err(|_| anyhow!("bad_request: body must be UTF-8"))?;
        let source = query
            .get("source")
            .cloned()
            .unwrap_or_else(|| "http:import".to_string());
        let app = lock_app(&state)?;
        app.import_payload(raw, &source, None)
    })())
}

async fn api_export(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response((|| {
        let app = lock_app(&state)?;
        let format = query
            .get("format")
            .map(String::as_str)
            .unwrap_or("deckjson");
        match format {
            "deckjson" | "json" => app.export_all_deckjson(),
            "tts" => {
                let opts = tts_options_from_query(&query)?;
                app.export_all_tts(&opts)
            }
            other => bail!("bad_query: format must be deckjson or tts (got '{other}')"),
        }
    })())
}

async fn ui_index(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let result = (|| -> Result<String> {
        let app = lock_app(&state)?;
        let list_query = ListQuery {
            q: query.get("q").cloned(),
            game: query.get("game").cloned(),
            limit: Some(100),
            offset: Some(0),
        };
        let list = app.list_decks(&list_query)?;
        let q_val = escape_html(query.get("q").map(String::as_str).unwrap_or(""));
        let game_val = escape_html(query.get("game").map(String::as_str).unwrap_or(""));
        let mut rows = String::new();
        for deck in list["decks"].as_array().cloned().unwrap_or_default() {
            let id = deck["id"].as_i64().unwrap_or(0);
            rows.push_str(&format!(
                "<tr><td>{id}</td><td><a href=\"/decks/{id}\">{}</a></td><td>{}</td><td>{}/{}</td><td>{}</td>\
<td><a href=\"/api/decks/{id}/tts\">TTS JSON</a> · <a href=\"/api/decks/{id}/json\">deck .json</a></td></tr>",
                escape_html(deck["name"].as_str().unwrap_or("")),
                escape_html(deck["game"].as_str().unwrap_or("")),
                deck["total_cards"],
                deck["distinct_cards"],
                escape_html(deck["source_name"].as_str().unwrap_or("")),
            ));
        }
        let body = format!(
            "<h2>Decks</h2>\
<p class=\"muted\">Local decker parity port: .deck parser, classic Tabletop Simulator DeckCustom export/load, deck editor and analysis. {}/{} decks shown; committed fixtures + user imports only, no network or invented data.</p>\
<form id=\"searchForm\" method=\"get\" action=\"/\" class=\"filters\">\
<div><label for=\"q\">Search</label><input id=\"q\" name=\"q\" value=\"{q_val}\" placeholder=\"deck name or game\"></div>\
<div><label for=\"game\">Game</label><input id=\"game\" name=\"game\" value=\"{game_val}\" placeholder=\"magic\"></div>\
<button type=\"submit\">Search</button></form>\
<p class=\"muted\" id=\"deckSummary\" role=\"status\">Loading local decks…</p>\
<div class=\"table-wrap\"><table><caption>Local deck library</caption><thead><tr><th scope=\"col\">ID</th><th scope=\"col\">Name</th><th scope=\"col\">Game</th><th scope=\"col\">Cards (distinct)</th><th scope=\"col\">Source</th><th scope=\"col\">Export</th></tr></thead>\
<tbody id=\"deckRows\">{rows}</tbody></table></div>\
<section class=\"card\"><h2>Create deck</h2>\
<form id=\"createForm\">\
<div><label for=\"newName\">Deck name</label><input id=\"newName\" name=\"name\" placeholder=\"My Deck\"></div>\
<div><label for=\"newHeader\">Game header</label><input id=\"newHeader\" name=\"header\" value=\"Magic: The Gathering\"></div>\
<button type=\"submit\" id=\"createBtn\">Create deck</button></form></section>\
<section class=\"card\"><h2>Import deck / TTS JSON / .deck text</h2>\
<label for=\"importJson\">Import payload</label>\
<textarea id=\"importJson\" rows=\"8\" cols=\"80\" placeholder=\"{{&quot;format&quot;:&quot;decker-deck-v1&quot;,&quot;name&quot;:...}} or TTS DeckCustom save JSON or .deck text\"></textarea>\
<button type=\"button\" id=\"importBtn\">Import into local DB</button>\
<pre id=\"opResult\" aria-live=\"polite\"></pre></section>",
            list["count"].as_i64().unwrap_or(0),
            list["total"].as_i64().unwrap_or(0),
        );
        Ok(page_shell(
            "P39 decker local port — decks",
            &body,
        ))
    })();
    match result {
        Ok(html) => (StatusCode::OK, Html(html)).into_response(),
        Err(err) => error_response(err),
    }
}

async fn ui_deck(
    State(state): State<Shared>,
    AxPath(selector): AxPath<String>,
) -> Response {
    let result = (|| -> Result<String> {
        let app = lock_app(&state)?;
        let row = app.find_deck(&selector)?;
        let stats = App::deck_stats_value(&row);
        let sheet_url = build_face_url(DEFAULT_FACE_BASE, &format!("{}.jpg", row.name))
            .unwrap_or_default();
        let mut rows = String::new();
        for card in &row.cards {
            rows.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td><code>{}</code></td>\
<td><button type=\"button\" class=\"removeCardBtn\" data-deck=\"{}\" data-card=\"{}\">Remove</button></td></tr>",
                card.copies,
                escape_html(&card.name),
                escape_html(&card.image_name),
                row.id,
                escape_html(&card.name),
            ));
        }
        let body = format!(
            "<p><a href=\"/\">← Back to decks</a></p>\
<h2>{}</h2>\
<p class=\"meta\">Game: <strong>{}</strong> · Header: <strong>{}</strong> · Cards: <strong>{}</strong> in <strong>{}</strong> stacks · Max stack: <strong>{}</strong></p>\
<p class=\"muted\">Source: <code>{}</code> · Origin: {} · Deck sha256: <code>{}</code></p>\
<p class=\"muted\">Classic TTS deck-sheet FaceURL: <code>{}</code> (single CustomDeck key <code>1</code>). Upstream renders the 4096×4096 sheet with ImageMagick; this offline port exports the JSON only.</p>\
<p><a href=\"/api/decks/{}/tts\">Download TTS DeckCustom JSON</a> · <a href=\"/api/decks/{}/json\">Download deck .json</a> · <a href=\"/api/decks/{}\">API detail</a> · <a href=\"/api/decks/{}/stats\">Stats API</a></p>\
<h3>Cards</h3>\
<div class=\"table-wrap\"><table><caption>Cards in {}</caption><thead><tr><th scope=\"col\">Copies</th><th scope=\"col\">Card</th><th scope=\"col\">Image name</th><th scope=\"col\">Editor</th></tr></thead><tbody>{}</tbody></table></div>\
<section class=\"card\"><h3>Add card</h3>\
<form id=\"addCardForm\" data-deck=\"{}\">\
<div><label for=\"addCardName\">Card name</label><input id=\"addCardName\" name=\"name\" placeholder=\"Lightning Bolt\"></div>\
<div><label for=\"addCardCopies\">Copies</label><input id=\"addCardCopies\" name=\"copies\" type=\"number\" value=\"1\" min=\"1\"></div>\
<button type=\"submit\" id=\"addCardBtn\">Add card</button></form>\
<pre id=\"opResult\" aria-live=\"polite\"></pre></section>",
            escape_html(&row.name),
            escape_html(&row.game),
            escape_html(&row.header),
            stats["total_cards"],
            stats["distinct_cards"],
            stats["max_stack"],
            escape_html(&row.source_name),
            escape_html(&row.origin),
            escape_html(&row.deck_sha256),
            escape_html(&sheet_url),
            row.id,
            row.id,
            row.id,
            row.id,
            escape_html(&row.name),
            rows,
            row.id,
        );
        Ok(page_shell(
            &format!("{} — P39 decker local port", row.name),
            &body,
        ))
    })();
    match result {
        Ok(html) => (StatusCode::OK, Html(html)).into_response(),
        Err(err) => error_response(err),
    }
}

fn mime_for(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "application/javascript; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

async fn static_asset(AxPath(path): AxPath<String>) -> Response {
    let path = path.trim_start_matches('/');
    if let Some(asset) = OwnAssets::get(path) {
        let mime = mime_for(path);
        return (
            StatusCode::OK,
            [(header::CONTENT_TYPE, mime)],
            asset.data.to_vec(),
        )
            .into_response();
    }
    if let Some((mime, bytes)) = port_ui::get(path) {
        return (
            StatusCode::OK,
            [(header::CONTENT_TYPE, mime.as_str())],
            bytes,
        )
            .into_response();
    }
    (
        StatusCode::NOT_FOUND,
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        b"404 not found".to_vec(),
    )
        .into_response()
}

async fn fallback(uri: Uri) -> Response {
    let path = uri.path();
    if path.starts_with("/api") {
        (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "not_found", "message": format!("route {path} not found")})),
        )
            .into_response()
    } else {
        (
            StatusCode::NOT_FOUND,
            Html(format!(
                "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>404 not found</title></head>\
<body><h1>404 not found</h1><p>No route for {}</p><p><a href=\"/\">Back to decks</a></p></body></html>",
                escape_html(path)
            )),
        )
            .into_response()
    }
}

fn build_router(state: Shared) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/api/status", get(api_status))
        .route("/api/decks", get(api_decks).post(api_create_deck))
        .route(
            "/api/decks/{selector}",
            get(api_deck).delete(api_delete_deck),
        )
        .route("/api/decks/{selector}/stats", get(api_deck_stats))
        .route("/api/decks/{selector}/tts", get(api_deck_tts))
        .route("/api/decks/{selector}/json", get(api_deck_json))
        .route("/api/decks/{selector}/deckjson", get(api_deck_json))
        .route("/api/decks/{selector}/cards", post(api_add_card))
        .route(
            "/api/decks/{selector}/cards/{name}",
            delete(api_remove_card),
        )
        .route("/api/identify", get(api_identify).post(api_identify))
        .route("/api/parse", post(api_parse))
        .route("/api/tts/validate", post(api_validate_tts))
        .route("/api/tts/load", post(api_load_tts))
        .route("/api/import", post(api_import))
        .route("/api/export", get(api_export))
        .route("/", get(ui_index))
        .route("/decks", get(ui_index))
        .route("/decks/{selector}", get(ui_deck))
        .route("/assets/{*path}", get(static_asset))
        .fallback(fallback)
        .with_state(state)
}

/// Error text for upstream `-d` card download, which needs network + card art.
fn download_blocked_error(card: &str, game: &str) -> String {
    format!(
        "blocked: -d download for card `{card}` (game `{game}`) needs network card-art download; this clean-room local port is offline and bundles no card art"
    )
}

#[allow(dead_code)]
fn _fixture_hashes_used() -> usize {
    fixture_hashes().len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p39_cli_download_blocked_offline() {
        let cli = Cli::try_parse_from([
            "port-p39-decker",
            "--headless",
            "--data-dir",
            "/tmp/unused-p39-test",
            "-d",
            "Lightning Bolt",
            "-g",
            "magic",
        ])
        .unwrap();
        assert_eq!(cli.download.as_deref(), Some("Lightning Bolt"));
        assert_eq!(cli.game.as_deref(), Some("magic"));
        let msg = download_blocked_error("Lightning Bolt", "magic");
        assert!(msg.contains("blocked: -d download for card `Lightning Bolt`"), "{msg}");
        assert!(msg.contains("offline") && msg.contains("bundles no card art"), "{msg}");
        // Upstream default game id when -g is omitted is "none".
        let msg2 = download_blocked_error("Hello", "none");
        assert!(msg2.contains("game `none`"), "{msg2}");
        // `-d` cannot be confused with the `-I` identify flag or subcommands.
        let id = Cli::try_parse_from(["port-p39-decker", "-I", "sample.deck"]).unwrap();
        assert!(id.identify && id.download.is_none());
    }
}

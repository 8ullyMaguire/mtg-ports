//! P41 — mtg-card-reader parity port binary (headless CLI + HTTP API + embedded UI).

use anyhow::{anyhow, bail, Context, Result};
use axum::body::Bytes;
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, StatusCode, Uri};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Parser as ClapParser, Subcommand};
use port_core::{health_payload, resolve_data_dir};
use port_p41_mtg_card_reader::{App, ListQuery, PORT_ID};
use rust_embed::RustEmbed;
use serde_json::{json, Map, Value};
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
    name = "port-p41-mtg-card-reader",
    version,
    about = "Local clean-room MTG card reader parity port (P41a CLI + P41b web reader: scan, recognition, collection, history)"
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
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    Serve {
        #[arg(long, default_value = "127.0.0.1:18141")]
        addr: String,
    },
    Status,
    Sets,
    Set {
        code: String,
    },
    Cards {
        #[arg(long)]
        q: Option<String>,
        #[arg(long)]
        set: Option<String>,
        #[arg(long)]
        limit: Option<i64>,
        #[arg(long)]
        offset: Option<i64>,
    },
    Card {
        selector: String,
    },
    Scan {
        image: Option<PathBuf>,
        #[arg(long)]
        set: Option<String>,
        #[arg(long = "ocr-text")]
        ocr_text: Option<String>,
        #[arg(long)]
        min_matches: Option<i64>,
        #[arg(long)]
        threshold: Option<f64>,
        #[arg(long)]
        source: Option<String>,
        #[arg(long)]
        filename: Option<String>,
    },
    Batch {
        dir: PathBuf,
        #[arg(long)]
        set: Option<String>,
    },
    Ocr {
        text: String,
        #[arg(long)]
        set: Option<String>,
    },
    Scans {
        #[arg(long)]
        limit: Option<i64>,
        #[arg(long)]
        offset: Option<i64>,
        #[arg(long)]
        status: Option<String>,
    },
    ScanShow {
        id: i64,
    },
    Import {
        file: PathBuf,
        #[arg(long)]
        source: Option<String>,
    },
    Export {
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long, default_value = "json")]
        format: String,
    },
    Collection,
    CollectionAdd {
        selector: String,
        #[arg(long, default_value_t = 1)]
        count: i64,
        #[arg(long, default_value = "main")]
        board: String,
    },
    CollectionRemove {
        selector: String,
        #[arg(long)]
        count: Option<i64>,
        #[arg(long)]
        all: bool,
        #[arg(long, default_value = "main")]
        board: String,
    },
    CollectionClear,
    CollectionExport {
        #[arg(long, default_value = "txt")]
        format: String,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    Provenance,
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

fn read_bytes(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).with_context(|| format!("read {}", path.display()))
}

fn write_file_with_parent(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(path, bytes).with_context(|| format!("write {}", path.display()))
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    let _ = cli.headless;
    let data_dir = resolve_data_dir(PORT_ID, cli.data_dir.as_deref())?;
    let mut app = App::open(&data_dir)?;

    if let Some(path) = &cli.import {
        let raw = read_text(path)?;
        let source = format!("cli:--import:{}", path.display());
        let res = app.import_cards_json(&raw, &source)?;
        print_json(&res);
    }
    if let Some(path) = &cli.export {
        let doc = app.export_all_json()?;
        if path.as_os_str() == "-" {
            print_json(&doc);
        } else {
            let bytes = serde_json::to_vec_pretty(&doc)?;
            write_file_with_parent(path, &bytes)?;
            print_json(&json!({
                "exported": true,
                "file": path.display().to_string(),
                "cards": doc["cards"].as_array().map(|a| a.len()).unwrap_or(0),
                "scans": doc["scans"].as_array().map(|a| a.len()).unwrap_or(0),
                "bytes": bytes.len(),
            }));
        }
    }

    let had_global_io = cli.import.is_some() || cli.export.is_some();
    let command = match cli.command {
        Some(c) => c,
        None if had_global_io => return Ok(()),
        None => Command::Serve {
            addr: "127.0.0.1:18141".into(),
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
        Command::Sets => print_json(&app.sets_list()?),
        Command::Set { code } => print_json(&app.set_detail(&code)?),
        Command::Cards {
            q,
            set,
            limit,
            offset,
        } => {
            let query = ListQuery {
                q,
                set,
                limit,
                offset,
            };
            print_json(&app.list_cards(&query)?);
        }
        Command::Card { selector } => print_json(&app.card_detail(&selector)?),
        Command::Scan {
            image,
            set,
            ocr_text,
            min_matches,
            threshold,
            source,
            filename,
        } => {
            let bytes = match &image {
                Some(path) => Some(read_bytes(path)?),
                None => None,
            };
            let default_filename = image.as_ref().and_then(|p| {
                p.file_name().map(|s| s.to_string_lossy().to_string())
            });
            let src = source.unwrap_or_else(|| "cli:scan".to_string());
            let fname = filename.or(default_filename);
            let res = app.identify_bytes(
                bytes.as_deref(),
                ocr_text.as_deref(),
                set.as_deref(),
                min_matches,
                threshold,
                &src,
                fname.as_deref(),
            )?;
            print_json(&res);
        }
        Command::Batch { dir, set } => {
            if !dir.is_dir() {
                bail!("bad_query: {} is not a directory", dir.display());
            }
            let mut files: Vec<PathBuf> = fs::read_dir(&dir)?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| {
                    p.is_file()
                        && p.extension()
                            .and_then(|e| e.to_str())
                            .map(|e| {
                                matches!(e.to_lowercase().as_str(), "png" | "pgm" | "bmp")
                            })
                            .unwrap_or(false)
                })
                .collect();
            files.sort();
            if files.is_empty() {
                bail!(
                    "bad_query: no supported images (png/pgm/bmp) found in {}",
                    dir.display()
                );
            }
            let mut results = Vec::new();
            let mut recognized = 0i64;
            let mut refused = 0i64;
            for path in &files {
                let bytes = read_bytes(path)?;
                let fname = path
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                let res = app.identify_bytes(
                    Some(&bytes),
                    None,
                    set.as_deref(),
                    None,
                    None,
                    "cli:batch",
                    Some(&fname),
                )?;
                if res["status"] == "recognized" {
                    recognized += 1;
                } else {
                    refused += 1;
                }
                results.push(res);
            }
            print_json(&json!({
                "count": results.len(),
                "recognized": recognized,
                "refused": refused,
                "results": results,
            }));
        }
        Command::Ocr { text, set } => {
            let res = app.identify_bytes(
                None,
                Some(&text),
                set.as_deref(),
                None,
                None,
                "cli:ocr",
                None,
            )?;
            print_json(&res);
        }
        Command::Scans {
            limit,
            offset,
            status,
        } => print_json(&app.scans_list(limit, offset, status.as_deref())?),
        Command::ScanShow { id } => print_json(&app.scan_detail(id)?),
        Command::Import { file, source } => {
            let raw = read_text(&file)?;
            let src = source.unwrap_or_else(|| format!("cli:import:{}", file.display()));
            print_json(&app.import_cards_json(&raw, &src)?);
        }
        Command::Export { out, format } => {
            if format.to_lowercase() != "json" {
                bail!("bad_query: format must be json (got '{format}')");
            }
            let doc = app.export_all_json()?;
            match out {
                Some(path) if path.as_os_str() != "-" => {
                    let bytes = serde_json::to_vec_pretty(&doc)?;
                    write_file_with_parent(&path, &bytes)?;
                    print_json(&json!({
                        "exported": true,
                        "format": "json",
                        "file": path.display().to_string(),
                        "cards": doc["cards"].as_array().map(|a| a.len()).unwrap_or(0),
                        "scans": doc["scans"].as_array().map(|a| a.len()).unwrap_or(0),
                        "bytes": bytes.len(),
                    }));
                }
                _ => print_json(&doc),
            }
        }
        Command::Collection => print_json(&app.collection_summary()?),
        Command::CollectionAdd {
            selector,
            count,
            board,
        } => print_json(&app.collection_add(&selector, count, &board)?),
        Command::CollectionRemove {
            selector,
            count,
            all,
            board,
        } => print_json(&app.collection_remove(&selector, count, all, &board)?),
        Command::CollectionClear => print_json(&app.collection_clear()?),
        Command::CollectionExport { format, out } => {
            let val = app.collection_export(&format)?;
            match out {
                Some(path) => {
                    let bytes = if format.eq_ignore_ascii_case("txt")
                        || format.eq_ignore_ascii_case("text")
                        || format.eq_ignore_ascii_case("decklist")
                    {
                        val["text"].as_str().unwrap_or("").as_bytes().to_vec()
                    } else {
                        serde_json::to_vec_pretty(&val)?
                    };
                    write_file_with_parent(&path, &bytes)?;
                    print_json(&json!({
                        "exported": true,
                        "format": val["format"],
                        "file": path.display().to_string(),
                        "bytes": bytes.len(),
                        "total_copies": val["collection"]["total_copies"],
                    }));
                }
                None => {
                    if val["format"] == "txt" {
                        let text = val["text"].as_str().unwrap_or("");
                        let stdout = std::io::stdout();
                        let mut handle = stdout.lock();
                        handle.write_all(text.as_bytes())?;
                        if !text.ends_with('\n') {
                            handle.write_all(b"\n")?;
                        }
                        handle.flush()?;
                    } else {
                        print_json(&val);
                    }
                }
            }
        }
        Command::Provenance => {
            let entries = app.provenance_entries()?;
            print_json(&json!({"count": entries.len(), "entries": entries}));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Error mapping + form parsing
// ---------------------------------------------------------------------------

fn lock_app(state: &Shared) -> Result<std::sync::MutexGuard<'_, App>> {
    state
        .lock()
        .map_err(|_| anyhow!("internal_error: app lock poisoned"))
}

fn classify_error(err: &anyhow::Error) -> (StatusCode, &'static str, String) {
    let msg = format!("{err:#}");
    if let Some(rest) = msg.strip_prefix("bad_query:") {
        (
            StatusCode::BAD_REQUEST,
            "bad_query",
            rest.trim().to_string(),
        )
    } else if let Some(rest) = msg.strip_prefix("bad_request:") {
        (
            StatusCode::BAD_REQUEST,
            "bad_request",
            rest.trim().to_string(),
        )
    } else if let Some(rest) = msg.strip_prefix("not_found:") {
        (
            StatusCode::NOT_FOUND,
            "not_found",
            rest.trim().to_string(),
        )
    } else {
        (StatusCode::INTERNAL_SERVER_ERROR, "internal_error", msg)
    }
}

fn error_response(err: anyhow::Error) -> Response {
    let (status, code, message) = classify_error(&err);
    (
        status,
        Json(json!({"error": code, "message": message})),
    )
        .into_response()
}

fn api_response(res: Result<Value>) -> Response {
    match res {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err(err) => error_response(err),
    }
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

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hi = (bytes[i + 1] as char).to_digit(16);
                let lo = (bytes[i + 2] as char).to_digit(16);
                if let (Some(h), Some(l)) = (hi, lo) {
                    out.push((h * 16 + l) as u8);
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

fn parse_urlencoded_form(body: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in body.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        map.insert(percent_decode(k), percent_decode(v));
    }
    map
}

fn parse_multipart_form(content_type: &str, body: &[u8]) -> Result<HashMap<String, String>> {
    let boundary = content_type
        .split(';')
        .map(str::trim)
        .find_map(|part| part.strip_prefix("boundary="))
        .map(|b| b.trim_matches('"').to_string())
        .ok_or_else(|| anyhow!("bad_request: multipart boundary missing"))?;
    if boundary.is_empty() {
        bail!("bad_request: multipart boundary empty");
    }
    let marker = format!("--{boundary}");
    let body_str = String::from_utf8_lossy(body);
    let mut map = HashMap::new();
    for raw_part in body_str.split(&marker) {
        let mut part = raw_part;
        if let Some(rest) = part.strip_prefix("\r\n") {
            part = rest;
        } else if let Some(rest) = part.strip_prefix("--") {
            let _ = rest;
            continue;
        } else {
            continue;
        }
        if part.starts_with("--") {
            break;
        }
        let Some((headers, content)) = part.split_once("\r\n\r\n") else {
            continue;
        };
        let mut name: Option<String> = None;
        for line in headers.lines() {
            let lower = line.to_lowercase();
            if lower.starts_with("content-disposition:") {
                if let Some(pos) = lower.find("name=\"") {
                    let after = &line[pos + 6..];
                    if let Some(end) = after.find('"') {
                        name = Some(after[..end].to_string());
                    }
                }
            }
        }
        let Some(name) = name else { continue };
        let value = content.trim_end_matches("\r\n").to_string();
        map.insert(name, value);
    }
    Ok(map)
}

fn parse_form_body(content_type: Option<&str>, body: &[u8]) -> Result<HashMap<String, String>> {
    let ct = content_type.unwrap_or("").to_lowercase();
    if ct.contains("multipart/form-data") {
        return parse_multipart_form(content_type.unwrap_or(""), body);
    }
    if ct.contains("application/json") {
        let v: Value = serde_json::from_slice(body)
            .map_err(|e| anyhow!("bad_request: invalid JSON: {e}"))?;
        let obj = v
            .as_object()
            .ok_or_else(|| anyhow!("bad_request: expected JSON object"))?;
        let mut map = HashMap::new();
        for (k, val) in obj {
            if let Some(s) = val.as_str() {
                map.insert(k.clone(), s.to_string());
            } else if !val.is_null() {
                map.insert(k.clone(), val.to_string());
            }
        }
        return Ok(map);
    }
    let text = std::str::from_utf8(body)
        .map_err(|_| anyhow!("bad_request: form body must be UTF-8"))?;
    Ok(parse_urlencoded_form(text))
}

fn error_plain(status: StatusCode, msg: &str) -> Response {
    (
        status,
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        msg.to_string(),
    )
        .into_response()
}

fn json_object(body: &Bytes) -> Result<Map<String, Value>> {
    let v: Value = serde_json::from_slice(body)
        .map_err(|e| anyhow!("bad_request: invalid JSON: {e}"))?;
    v.as_object()
        .cloned()
        .ok_or_else(|| anyhow!("bad_request: expected JSON object"))
}

fn selector_from_object(obj: &Map<String, Value>) -> Result<String> {
    for key in ["card", "selector", "sfid", "name"] {
        if let Some(s) = obj.get(key).and_then(|v| v.as_str()).map(str::trim) {
            if !s.is_empty() {
                return Ok(s.to_string());
            }
        }
    }
    for key in ["id", "card_id"] {
        if let Some(v) = obj.get(key) {
            if let Some(s) = v.as_str() {
                if !s.trim().is_empty() {
                    return Ok(s.trim().to_string());
                }
            } else if let Some(n) = v.as_i64() {
                return Ok(n.to_string());
            }
        }
    }
    if let (Some(set), Some(num)) = (
        obj.get("set_code").and_then(|v| v.as_str()),
        obj.get("collector_number").and_then(|v| v.as_str()),
    ) {
        return Ok(format!("{}:{}", set.trim(), num.trim()));
    }
    bail!("bad_request: card selector is required (card, id, sfid, name or set_code+collector_number)")
}

// ---------------------------------------------------------------------------
// HTTP handlers: API
// ---------------------------------------------------------------------------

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
    api_response((|| lock_app(&state)?.status_summary())())
}

async fn api_sets(State(state): State<Shared>) -> Response {
    api_response((|| lock_app(&state)?.sets_list())())
}

async fn api_set(State(state): State<Shared>, AxPath(code): AxPath<String>) -> Response {
    api_response((|| lock_app(&state)?.set_detail(&code))())
}

async fn api_cards(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response((|| {
        let app = lock_app(&state)?;
        app.list_cards(&ListQuery {
            q: query.get("q").cloned(),
            set: query.get("set").cloned(),
            limit: parse_limit(&query, "limit")?,
            offset: parse_limit(&query, "offset")?,
        })
    })())
}

async fn api_card(State(state): State<Shared>, AxPath(selector): AxPath<String>) -> Response {
    api_response((|| lock_app(&state)?.card_detail(&selector))())
}

async fn api_card_image(State(state): State<Shared>, AxPath(selector): AxPath<String>) -> Response {
    let result = (|| lock_app(&state)?.card_image(&selector))();
    match result {
        Ok((mime, bytes)) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, mime)],
            bytes,
        )
            .into_response(),
        Err(err) => error_response(err),
    }
}

async fn api_collection(State(state): State<Shared>) -> Response {
    api_response((|| lock_app(&state)?.collection_summary())())
}

async fn api_collection_add(State(state): State<Shared>, body: Bytes) -> Response {
    api_response((|| {
        let obj = json_object(&body)?;
        let selector = selector_from_object(&obj)?;
        let quantity = match obj.get("quantity").or_else(|| obj.get("count")) {
            None => 1,
            Some(v) => v
                .as_i64()
                .ok_or_else(|| anyhow!("bad_query: quantity must be an integer"))?,
        };
        let board = obj
            .get("board")
            .and_then(|v| v.as_str())
            .unwrap_or("main");
        let mut app = lock_app(&state)?;
        app.collection_add(&selector, quantity, board)
    })())
}

async fn api_collection_remove(State(state): State<Shared>, body: Bytes) -> Response {
    api_response((|| {
        let obj = json_object(&body)?;
        let selector = selector_from_object(&obj)?;
        let quantity = match obj.get("quantity").or_else(|| obj.get("count")) {
            None => None,
            Some(Value::Null) => None,
            Some(v) => Some(
                v.as_i64()
                    .ok_or_else(|| anyhow!("bad_query: quantity must be an integer"))?,
            ),
        };
        let all = obj.get("all").and_then(|v| v.as_bool()).unwrap_or(false);
        let board = obj
            .get("board")
            .and_then(|v| v.as_str())
            .unwrap_or("main");
        let mut app = lock_app(&state)?;
        app.collection_remove(&selector, quantity, all, board)
    })())
}

async fn api_collection_clear(State(state): State<Shared>, _body: Bytes) -> Response {
    api_response((|| lock_app(&state)?.collection_clear())())
}

async fn api_collection_export(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response((|| {
        let app = lock_app(&state)?;
        let format = query
            .get("format")
            .map(String::as_str)
            .unwrap_or("txt");
        app.collection_export(format)
    })())
}

async fn api_identify(State(state): State<Shared>, body: Bytes) -> Response {
    api_response((|| {
        let obj = if body.first() == Some(&b'{') {
            json_object(&body)?
        } else {
            // Also accept urlencoded form bodies for API convenience.
            let map = parse_urlencoded_form(
                std::str::from_utf8(&body)
                    .map_err(|_| anyhow!("bad_request: body must be UTF-8"))?,
            );
            let mut out = Map::new();
            for (k, v) in map {
                out.insert(k, json!(v));
            }
            out
        };
        let image = obj
            .get("image")
            .or_else(|| obj.get("image_data_uri"))
            .and_then(|v| v.as_str());
        let ocr_text = obj.get("ocr_text").and_then(|v| v.as_str());
        let set_filter = obj
            .get("setcode")
            .or_else(|| obj.get("set"))
            .and_then(|v| v.as_str());
        let filename = obj.get("filename").and_then(|v| v.as_str());
        let min_matches = match obj.get("min_matches") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                v.as_i64()
                    .ok_or_else(|| anyhow!("bad_query: min_matches must be an integer"))?,
            ),
        };
        let min_confidence = match obj.get("min_confidence").or_else(|| obj.get("threshold")) {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                v.as_f64()
                    .ok_or_else(|| anyhow!("bad_query: min_confidence must be a number"))?,
            ),
        };
        let mut app = lock_app(&state)?;
        app.identify_data_uri(
            image,
            ocr_text,
            set_filter,
            min_matches,
            min_confidence,
            "http:api/identify",
            filename,
        )
    })())
}

async fn api_identify_batch(State(state): State<Shared>, body: Bytes) -> Response {
    api_response((|| {
        let obj = json_object(&body)?;
        let items = obj
            .get("images")
            .and_then(|v| v.as_array())
            .ok_or_else(|| anyhow!("bad_request: images array is required"))?;
        if items.is_empty() {
            bail!("bad_request: images array is empty");
        }
        let set_filter = obj
            .get("setcode")
            .or_else(|| obj.get("set"))
            .and_then(|v| v.as_str());
        let mut results = Vec::new();
        let mut recognized = 0i64;
        let mut refused = 0i64;
        let mut errors = 0i64;
        let mut app = lock_app(&state)?;
        for (idx, item) in items.iter().enumerate() {
            let (image, filename) = match item {
                Value::String(s) => (Some(s.as_str()), None),
                Value::Object(m) => (
                    m.get("image")
                        .or_else(|| m.get("image_data_uri"))
                        .and_then(|v| v.as_str()),
                    m.get("filename").and_then(|v| v.as_str()),
                ),
                _ => {
                    errors += 1;
                    results.push(json!({"index": idx, "status": "error", "error": "bad_request: item must be string or object"}));
                    continue;
                }
            };
            match app.identify_data_uri(
                image,
                None,
                set_filter,
                None,
                None,
                "http:api/identify/batch",
                filename,
            ) {
                Ok(res) => {
                    if res["status"] == "recognized" {
                        recognized += 1;
                    } else {
                        refused += 1;
                    }
                    results.push(res);
                }
                Err(err) => {
                    errors += 1;
                    results.push(json!({"index": idx, "status": "error", "error": format!("{err:#}")}));
                }
            }
        }
        Ok(json!({
            "count": results.len(),
            "recognized": recognized,
            "refused": refused,
            "errors": errors,
            "results": results,
        }))
    })())
}

/// Upstream MTG-Card-Reader-Web compatible `POST /identify_card` endpoint.
async fn identify_card(State(state): State<Shared>, headers: axum::http::HeaderMap, body: Bytes) -> Response {
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok());
    let fields = match parse_form_body(content_type, &body) {
        Ok(f) => f,
        Err(_) => return error_plain(StatusCode::BAD_REQUEST, "Failed to parse data into valid image."),
    };
    let image = fields.get("image").cloned().unwrap_or_default();
    if image.trim().is_empty() {
        return error_plain(StatusCode::BAD_REQUEST, "Failed to parse data into valid image.");
    }
    let setcode = fields.get("setcode").map(String::as_str);
    let mut app = match lock_app(&state) {
        Ok(a) => a,
        Err(_) => return error_plain(StatusCode::INTERNAL_SERVER_ERROR, "Internal error."),
    };
    let result = app.identify_data_uri(
        Some(&image),
        None,
        setcode,
        None,
        None,
        "http:identify_card",
        None,
    );
    match result {
        Ok(res) => {
            if res["status"] == "recognized" {
                let sfid = res["card"]["sfid"].as_str().unwrap_or("").to_string();
                (
                    StatusCode::OK,
                    [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
                    sfid,
                )
                    .into_response()
            } else {
                error_plain(StatusCode::NOT_FOUND, "No card match found.")
            }
        }
        Err(err) => {
            let (status, _code, _) = classify_error(&err);
            if status == StatusCode::BAD_REQUEST {
                error_plain(StatusCode::BAD_REQUEST, "Failed to parse data into valid image.")
            } else {
                error_plain(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Internal server error during identification.",
                )
            }
        }
    }
}

async fn api_scans(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response((|| {
        let app = lock_app(&state)?;
        app.scans_list(
            parse_limit(&query, "limit")?,
            parse_limit(&query, "offset")?,
            query.get("status").map(String::as_str),
        )
    })())
}

fn parse_id(raw: &str, what: &str) -> Result<i64> {
    raw.trim()
        .parse::<i64>()
        .map_err(|_| anyhow!("bad_query: {what} must be an integer"))
}

async fn api_scan(State(state): State<Shared>, AxPath(id): AxPath<String>) -> Response {
    api_response((|| {
        let id = parse_id(&id, "scan id")?;
        let app = lock_app(&state)?;
        app.scan_detail(id)
    })())
}

async fn api_scan_image(State(state): State<Shared>, AxPath(id): AxPath<String>) -> Response {
    let result = (|| {
        let id = parse_id(&id, "scan id")?;
        let app = lock_app(&state)?;
        app.scan_image(id)
    })();
    match result {
        Ok((mime, bytes)) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, mime)],
            bytes,
        )
            .into_response(),
        Err(err) => error_response(err),
    }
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
            .unwrap_or_else(|| "http:api/import".to_string());
        let mut app = lock_app(&state)?;
        app.import_cards_json(raw, &source)
    })())
}

async fn api_export(State(state): State<Shared>) -> Response {
    api_response((|| lock_app(&state)?.export_all_json())())
}

async fn api_provenance(State(state): State<Shared>) -> Response {
    api_response((|| {
        let app = lock_app(&state)?;
        let entries = app.provenance_entries()?;
        Ok(json!({"count": entries.len(), "entries": entries}))
    })())
}

// ---------------------------------------------------------------------------
// HTTP handlers: embedded UI + static assets
// ---------------------------------------------------------------------------

fn escape_html(input: &str) -> String {
    input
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
<meta name=\"color-scheme\" content=\"light\">\
<title>{title}</title><link rel=\"stylesheet\" href=\"/assets/app.css\"></head>\
<body><header><div class=\"header-inner\"><h1>MTG Card Reader \
<span class=\"brand-sub\">P41 local parity port</span></h1>\
<nav aria-label=\"Primary\"><a href=\"/\">Reader</a> <a href=\"/history\">Scan history</a> \
<a href=\"/collection\">Collection</a> <a href=\"/api/status\">Status API</a></nav></div></header>\
<main>{body}</main>\
<footer class=\"muted\"><span>Clean-room local parity port of \
TrifectaIII/MTG-Card-Reader + MTG-Card-Reader-Web · no OpenCV/Python/network · \
synthetic fixtures + user imports only</span>\
<a href=\"https://github.com/TrifectaIII/MTG-Card-Reader-Web\" rel=\"noopener\">Upstream project</a>\
<button type=\"button\" id=\"infoButton\" class=\"open-modal\" aria-haspopup=\"dialog\">Info</button></footer>\
<dialog id=\"infoModal\" class=\"info-modal\" role=\"dialog\" aria-modal=\"true\" aria-labelledby=\"infoTitle\">\
<div class=\"modal-inner\"><div class=\"modal-head\"><h2 id=\"infoTitle\">Information</h2>\
<button type=\"button\" class=\"close-x close-modal\" aria-label=\"Close information\">&times;</button></div>\
<div class=\"info-cols\">\
<section class=\"infocol\"><h3>&#128203; Instructions</h3>\
<p>Plug in a webcam or upload a card image, place the card in frame, choose the appropriate \
set and press IDENTIFY CARD. Once the card is identified, add copies to the deck list using \
the buttons provided.</p>\
<p><strong>For best results, ensure good lighting, keep the card in focus and use as \
featureless a background as possible.</strong></p></section>\
<section class=\"infocol\"><h3>&#128296; Tools</h3>\
<ul><li><a href=\"https://www.rust-lang.org/\" rel=\"noopener\">Rust</a></li>\
<li><a href=\"https://github.com/tokio-rs/axum\" rel=\"noopener\">Axum</a></li>\
<li><a href=\"https://www.sqlite.org/\" rel=\"noopener\">SQLite</a></li>\
<li><a href=\"https://github.com/pyros2097/rust-embed\" rel=\"noopener\">rust-embed</a></li>\
<li>No OpenCV, Python, Node or network runtime</li></ul></section>\
</div><div class=\"modal-actions\"><button type=\"button\" class=\"close-modal button-primary\">Close</button></div>\
</div></dialog><script src=\"/assets/app.js\" defer></script></body></html>"
    )
}

async fn ui_index(State(state): State<Shared>) -> Response {
    let result = (|| -> Result<String> {
        let app = lock_app(&state)?;
        let sets = app.sets_map()?;
        let summary = app.collection_summary()?;
        let mut options = String::from("<option value=\"\">Please Select a Set</option>");
        for (code, name) in &sets {
            options.push_str(&format!(
                "<option value=\"{}\">{} ({})</option>",
                escape_html(code),
                escape_html(name),
                escape_html(code)
            ));
        }
        let decklist = escape_html(summary["decklist_text"].as_str().unwrap_or(""));
        let cards: i64 = app.conn.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0))?;
        let scans: i64 = app.conn.query_row("SELECT COUNT(*) FROM scans", [], |r| r.get(0))?;
        let body = format!(
            "<h2 class=\"title\">MTG Card Reader</h2>\
<p class=\"muted\">Local database: {cards} cards · {scans} scans · fixtures {sets_n} sets. \
Upload a card image or use a browser camera, choose a set and press Identify.</p>\
<div id=\"notification\" class=\"notification\" role=\"status\" aria-live=\"polite\" hidden>\
<span id=\"notificationText\"></span>\
<button type=\"button\" id=\"closeNotification\" class=\"close_notif\">Close</button></div>\
<div class=\"reader-grid\">\
<section class=\"panel camera-panel\">\
<h3>Camera &amp; upload</h3>\
<label for=\"cameraSelect\">Select Video Input:</label>\
<select id=\"cameraSelect\" class=\"cam_select\"></select>\
<button type=\"button\" id=\"reloadCamButton\" class=\"reload_cam_button\">Reload Video</button>\
<video id=\"webcamFeed\" class=\"webcam_feed\" autoplay playsinline muted></video>\
<p id=\"cameraStatus\" class=\"muted\" aria-live=\"polite\">Camera idle.</p>\
<div class=\"row\"><label for=\"imageFile\">Or upload a card image:</label>\
<input id=\"imageFile\" name=\"imageFile\" type=\"file\" accept=\"image/png,image/x-portable-graymap,image/bmp\"></div>\
<fieldset class=\"crop-box\"><legend>Client-side crop (optional)</legend>\
<div class=\"crop-grid\">\
<div class=\"crop-field\"><label for=\"cropX\">Crop X</label><input id=\"cropX\" name=\"cropX\" type=\"number\" min=\"0\" value=\"0\"></div>\
<div class=\"crop-field\"><label for=\"cropY\">Crop Y</label><input id=\"cropY\" name=\"cropY\" type=\"number\" min=\"0\" value=\"0\"></div>\
<div class=\"crop-field\"><label for=\"cropW\">Crop Width</label><input id=\"cropW\" name=\"cropW\" type=\"number\" min=\"0\" value=\"0\"></div>\
<div class=\"crop-field\"><label for=\"cropH\">Crop Height</label><input id=\"cropH\" name=\"cropH\" type=\"number\" min=\"0\" value=\"0\"></div>\
</div>\
<button type=\"button\" id=\"captureCropButton\">Capture &amp; Crop</button></fieldset>\
</section>\
<section class=\"panel identify-panel\">\
<h3>Identify</h3>\
<label for=\"setcode\">Set:</label>\
<select id=\"setcode\" name=\"setcode\" class=\"set_selector\">{options}</select>\
<button type=\"button\" id=\"identifyButton\" class=\"identify_card_button button-primary\" disabled>Identify</button>\
<div class=\"card-display\">\
<span id=\"cardName\" class=\"card_name\">&nbsp;</span>\
<img id=\"cardImage\" class=\"card_image\" src=\"/assets/cardback.svg\" alt=\"card preview\">\
<p id=\"cardLink\" class=\"card_link\">&nbsp;</p>\
</div>\
<div class=\"adding_buttons\">\
<button type=\"button\" id=\"add1\" class=\"add_button\" disabled>Add 1</button>\
<button type=\"button\" id=\"add4\" class=\"add_button\" disabled>Add 4</button>\
<button type=\"button\" id=\"add10\" class=\"add_button\" disabled>Add 10</button>\
<button type=\"button\" id=\"rem1\" class=\"remove_button\" disabled>Remove 1</button>\
<button type=\"button\" id=\"rem4\" class=\"remove_button\" disabled>Remove 4</button>\
<button type=\"button\" id=\"rem10\" class=\"remove_button\" disabled>Remove 10</button>\
<button type=\"button\" id=\"remall\" class=\"remove_button\" disabled>Remove All</button>\
</div>\
<p id=\"scanStatus\" class=\"muted\" aria-live=\"polite\"></p>\
<p><a id=\"resultLink\" href=\"/history\">View scan history</a></p>\
</section>\
<section class=\"panel text-panel\">\
<h3>Deck list</h3>\
<textarea id=\"cardList\" class=\"card_list\" rows=\"18\" placeholder=\"Cards you add will appear here!\" aria-label=\"Card list\">{decklist}</textarea>\
<div class=\"text_buttons\">\
<button type=\"button\" id=\"sideboardButton\" class=\"sideboard_button text_button\">Start Sideboard</button>\
<button type=\"button\" id=\"saveButton\" class=\"save_button text_button\">Save to File &#128190;</button>\
<button type=\"button\" id=\"clearButton\" class=\"clear_button text_button\">Clear All &#128163;</button>\
<button type=\"button\" id=\"testNotification\" class=\"open_notif\">Test Notification</button>\
</div>\
<pre id=\"opResult\" aria-live=\"polite\"></pre>\
</section>\
</div>",
            sets_n = sets.len()
        );
        Ok(page_shell("P41 MTG Card Reader — local port", &body))
    })();
    match result {
        Ok(html) => (StatusCode::OK, Html(html)).into_response(),
        Err(err) => error_response(err),
    }
}

async fn ui_result(State(state): State<Shared>, AxPath(id): AxPath<String>) -> Response {
    let result = (|| -> Result<String> {
        let id = parse_id(&id, "scan id")?;
        let app = lock_app(&state)?;
        let scan = app.scan_detail(id)?;
        let status = scan["status"].as_str().unwrap_or("");
        let bbox = &scan["bbox"];
        let mut overlay = String::new();
        if let (Some(x), Some(y), Some(w), Some(h), Some(iw), Some(ih)) = (
            bbox.get("x").and_then(|v| v.as_f64()),
            bbox.get("y").and_then(|v| v.as_f64()),
            bbox.get("width").and_then(|v| v.as_f64()),
            bbox.get("height").and_then(|v| v.as_f64()),
            scan["width"].as_f64(),
            scan["height"].as_f64(),
        ) {
            let left = if iw > 0.0 { x / iw * 100.0 } else { 0.0 };
            let top = if ih > 0.0 { y / ih * 100.0 } else { 0.0 };
            let ww = if iw > 0.0 { w / iw * 100.0 } else { 0.0 };
            let hh = if ih > 0.0 { h / ih * 100.0 } else { 0.0 };
            overlay = format!(
                "<div id=\"cardOverlay\" class=\"card-overlay\" data-x=\"{}\" data-y=\"{}\" \
data-width=\"{}\" data-height=\"{}\" style=\"position:absolute;left:{:.2}%;top:{:.2}%;\
width:{:.2}%;height:{:.2}%;border:2px solid #ff3f81;box-sizing:border-box;\"></div>",
                x as i64, y as i64, w as i64, h as i64, left, top, ww, hh
            );
        }
        let preview = if scan["has_image"] == true {
            format!(
                "<div class=\"preview-wrap\"><img id=\"scanPreview\" src=\"/api/scans/{id}/image\" \
alt=\"uploaded card preview\">{overlay}</div>"
            )
        } else {
            "<p class=\"muted\">Fixture OCR-token scan has no stored image to preview.</p>".to_string()
        };
        let card_line = match scan["recognized_name"].as_str() {
            Some(name) => format!(
                "Card: <strong>{}</strong> ({} {}) · sfid <code>{}</code>",
                escape_html(name),
                escape_html(scan["set_code"].as_str().unwrap_or("")),
                escape_html(scan["collector_number"].as_str().unwrap_or("")),
                escape_html(scan["sfid"].as_str().unwrap_or(""))
            ),
            None => format!(
                "No match — reason: <strong>{}</strong>",
                escape_html(scan["reason"].as_str().unwrap_or("no_match"))
            ),
        };
        let cand_rows: String = scan["candidates"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .map(|c| {
                format!(
                    "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                    escape_html(c["name"].as_str().unwrap_or("")),
                    escape_html(c["set_code"].as_str().unwrap_or("")),
                    c["match_count"],
                    c["confidence"]
                )
            })
            .collect();
        let body = format!(
            "<p><a href=\"/\">← Card reader</a> · <a href=\"/history\">Scan history</a></p>\
<h2>Scan #{id} — {status}</h2>\
{preview}\
<p class=\"meta\">Status: <strong>{status}</strong> · Mode: <strong>{mode}</strong> · \
Confidence: <strong>{confidence}</strong> · Matches: <strong>{matches}</strong> · \
Keypoints: <strong>{keypoints}</strong> · Reason: <strong>{reason}</strong></p>\
<p>{card_line}</p>\
<p class=\"muted\">Created: {created} · Source: {source} · Filename: {filename}</p>\
<p><a href=\"/api/scans/{id}\">API detail</a> · <a href=\"/api/scans/{id}/image\">Original image</a></p>\
<h3>Candidates</h3>\
<div class=\"table-wrap\"><table><thead><tr><th>Name</th><th>Set</th><th>Matches</th><th>Confidence</th></tr></thead>\
<tbody>{cand_rows}</tbody></table></div>",
            mode = escape_html(scan["mode"].as_str().unwrap_or("")),
            confidence = scan["confidence"],
            matches = scan["match_count"],
            keypoints = scan["keypoints"],
            reason = escape_html(scan["reason"].as_str().unwrap_or("—")),
            created = escape_html(scan["created_at"].as_str().unwrap_or("")),
            source = escape_html(scan["source"].as_str().unwrap_or("")),
            filename = escape_html(scan["filename"].as_str().unwrap_or("—")),
        );
        Ok(page_shell(
            &format!("Scan #{id} — P41 MTG Card Reader"),
            &body,
        ))
    })();
    match result {
        Ok(html) => (StatusCode::OK, Html(html)).into_response(),
        Err(err) => error_response(err),
    }
}

async fn ui_history(State(state): State<Shared>) -> Response {
    let result = (|| -> Result<String> {
        let app = lock_app(&state)?;
        let list = app.scans_list(Some(100), Some(0), None)?;
        let mut rows = String::new();
        for scan in list["scans"].as_array().cloned().unwrap_or_default() {
            let id = scan["id"].as_i64().unwrap_or(0);
            rows.push_str(&format!(
                "<tr><td><a href=\"/scan/{id}\">{id}</a></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td>\
<td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                escape_html(scan["created_at"].as_str().unwrap_or("")),
                escape_html(scan["status"].as_str().unwrap_or("")),
                escape_html(scan["mode"].as_str().unwrap_or("")),
                escape_html(scan["filename"].as_str().unwrap_or("—")),
                escape_html(scan["recognized_name"].as_str().unwrap_or("—")),
                scan["confidence"],
                scan["match_count"],
                if scan["has_image"] == true {
                    format!("<a href=\"/scan/{id}\">preview</a>")
                } else {
                    "—".to_string()
                },
            ));
        }
        if rows.is_empty() {
            rows.push_str("<tr><td colspan=\"9\">No scans yet.</td></tr>".into());
        }
        let body = format!(
            "<h2>Scan history</h2>\
<p class=\"muted\">Showing {} of {} persisted scans (SQLite under --data-dir).</p>\
<div class=\"table-wrap\"><table><thead><tr><th>ID</th><th>Created</th><th>Status</th><th>Mode</th><th>Filename</th>\
<th>Card</th><th>Confidence</th><th>Matches</th><th>Preview</th></tr></thead>\
<tbody>{rows}</tbody></table></div>",
            list["count"], list["total"]
        );
        Ok(page_shell("Scan history — P41 MTG Card Reader", &body))
    })();
    match result {
        Ok(html) => (StatusCode::OK, Html(html)).into_response(),
        Err(err) => error_response(err),
    }
}

async fn ui_collection(State(state): State<Shared>) -> Response {
    let result = (|| -> Result<String> {
        let app = lock_app(&state)?;
        let summary = app.collection_summary()?;
        let mut rows = String::new();
        for e in summary["entries"].as_array().cloned().unwrap_or_default() {
            rows.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                escape_html(e["board"].as_str().unwrap_or("")),
                e["quantity"],
                escape_html(e["name"].as_str().unwrap_or("")),
                escape_html(e["set_code"].as_str().unwrap_or("")),
                escape_html(e["collector_number"].as_str().unwrap_or("")),
                escape_html(e["sfid"].as_str().unwrap_or("")),
            ));
        }
        if rows.is_empty() {
            rows.push_str("<tr><td colspan=\"6\">Collection is empty.</td></tr>".into());
        }
        let body = format!(
            "<h2>Collection / deck list</h2>\
<p class=\"muted\">{} entries · {} copies (main {}, sideboard {}). \
Collection lookup is against the local card database only.</p>\
<div class=\"table-wrap\"><table><thead><tr><th>Board</th><th>Qty</th><th>Card</th><th>Set</th><th>Number</th><th>SFID</th></tr></thead>\
<tbody>{rows}</tbody></table></div>\
<h3>Upstream-style deck list text</h3>\
<pre id=\"decklistText\">{}</pre>",
            summary["count"],
            summary["total_copies"],
            summary["main_copies"],
            summary["sideboard_copies"],
            escape_html(summary["decklist_text"].as_str().unwrap_or("")),
        );
        Ok(page_shell("Collection — P41 MTG Card Reader", &body))
    })();
    match result {
        Ok(html) => (StatusCode::OK, Html(html)).into_response(),
        Err(err) => error_response(err),
    }
}

async fn static_sets_json(State(state): State<Shared>) -> Response {
    let result = (|| -> Result<Vec<u8>> {
        let app = lock_app(&state)?;
        Ok(serde_json::to_vec(&app.sets_map()?)?)
    })();
    match result {
        Ok(bytes) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/json")],
            bytes,
        )
            .into_response(),
        Err(err) => error_response(err),
    }
}

async fn static_card_data(State(state): State<Shared>) -> Response {
    let result = (|| -> Result<Vec<u8>> {
        let app = lock_app(&state)?;
        let sets = app.sets_list()?;
        let mut out = Map::new();
        for set in sets["sets"].as_array().cloned().unwrap_or_default() {
            let code = set["code"].as_str().unwrap_or("").to_string();
            let name = set["name"].as_str().unwrap_or("").to_string();
            let cards = app.list_cards(&ListQuery {
                q: None,
                set: Some(code.clone()),
                limit: Some(1000),
                offset: Some(0),
            })?;
            let mut mtg_cards = Map::new();
            for c in cards["cards"].as_array().cloned().unwrap_or_default() {
                let sfid = c["sfid"].as_str().unwrap_or("").to_string();
                mtg_cards.insert(
                    sfid.clone(),
                    json!({"sfid": sfid, "name": c["name"]}),
                );
            }
            out.insert(
                code.clone(),
                json!({
                    "setCode": code,
                    "name": name,
                    "mtgCards": mtg_cards,
                }),
            );
        }
        Ok(serde_json::to_vec(&out)?)
    })();
    match result {
        Ok(bytes) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/json")],
            bytes,
        )
            .into_response(),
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
    if let Some(asset) = OwnAssets::get(&path) {
        return (
            StatusCode::OK,
            [(header::CONTENT_TYPE, mime_for(&path))],
            asset.data.into_owned(),
        )
            .into_response();
    }
    if let Some((mime, bytes)) = port_ui::get(&path) {
        return (
            StatusCode::OK,
            [(header::CONTENT_TYPE, mime.as_str())],
            bytes,
        )
            .into_response();
    }
    (
        StatusCode::NOT_FOUND,
        Json(json!({"error": "not_found", "message": format!("asset {path} not found")})),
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
<body><h1>404 not found</h1><p>No route for {}</p><p><a href=\"/\">Back to card reader</a></p></body></html>",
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
        .route("/api/sets", get(api_sets))
        .route("/api/sets/{code}", get(api_set))
        .route("/api/cards", get(api_cards))
        .route("/api/cards/{selector}", get(api_card))
        .route("/api/cards/{selector}/image", get(api_card_image))
        .route("/api/collection", get(api_collection))
        .route("/api/collection/add", post(api_collection_add))
        .route("/api/collection/remove", post(api_collection_remove))
        .route("/api/collection/clear", post(api_collection_clear))
        .route("/api/collection/export", get(api_collection_export))
        .route("/api/identify", post(api_identify))
        .route("/api/identify/batch", post(api_identify_batch))
        .route("/api/scans", get(api_scans))
        .route("/api/scans/{id}", get(api_scan))
        .route("/api/scans/{id}/image", get(api_scan_image))
        .route("/api/import", post(api_import))
        .route("/api/export", get(api_export))
        .route("/api/provenance", get(api_provenance))
        .route("/identify_card", post(identify_card))
        .route("/", get(ui_index))
        .route("/scan/{id}", get(ui_result))
        .route("/result/{id}", get(ui_result))
        .route("/history", get(ui_history))
        .route("/collection", get(ui_collection))
        .route("/static/sets.json", get(static_sets_json))
        .route("/static/cardData.json", get(static_card_data))
        .route("/static/{*path}", get(static_asset))
        .route("/assets/{*path}", get(static_asset))
        .fallback(fallback)
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p41_form_and_error_helpers() {
        let form = parse_urlencoded_form("image=data%3Aimage%2Fpng%3Bbase64%2CAAAA&setcode=fix");
        assert_eq!(form.get("image").unwrap(), "data:image/png;base64,AAAA");
        assert_eq!(form.get("setcode").unwrap(), "fix");
        let boundary = "----testbound";
        let body = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"image\"\r\n\r\n\
data:image/png;base64,AAAA\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"setcode\"\r\n\r\nfix\r\n--{boundary}--\r\n"
        );
        let mp = parse_form_body(
            Some(&format!("multipart/form-data; boundary={boundary}")),
            body.as_bytes(),
        )
        .unwrap();
        assert_eq!(mp.get("image").unwrap(), "data:image/png;base64,AAAA");
        assert_eq!(mp.get("setcode").unwrap(), "fix");
        let (st, code, msg) = classify_error(&anyhow!("bad_query: nope"));
        assert_eq!(st, StatusCode::BAD_REQUEST);
        assert_eq!(code, "bad_query");
        assert_eq!(msg, "nope");
        let (st, code, _) = classify_error(&anyhow!("not_found: gone"));
        assert_eq!(st, StatusCode::NOT_FOUND);
        assert_eq!(code, "not_found");
        let (st, code, _) = classify_error(&anyhow!("bad_request: bad"));
        assert_eq!(st, StatusCode::BAD_REQUEST);
        assert_eq!(code, "bad_request");
        let obj: Map<String, Value> = serde_json::from_value(json!({"card":"fix:001","quantity":4}))
            .unwrap();
        assert_eq!(selector_from_object(&obj).unwrap(), "fix:001");
        let obj2: Map<String, Value> =
            serde_json::from_value(json!({"set_code":"fix","collector_number":"002"})).unwrap();
        assert_eq!(selector_from_object(&obj2).unwrap(), "fix:002");
        assert!(selector_from_object(&Map::new()).is_err());
    }

    #[test]
    fn p41_page_shell_modal_notification_and_assets() {
        let shell = page_shell("Test — P41 MTG Card Reader", "<p>body</p>");
        for needle in [
            "id=\"infoModal\"",
            "role=\"dialog\"",
            "aria-modal=\"true\"",
            "id=\"infoButton\"",
            "open-modal",
            "Information",
            "Instructions",
            "Tools",
            "class=\"close-modal",
            "header-inner",
            "Upstream project",
            "brand-sub",
        ] {
            assert!(shell.contains(needle), "page shell missing {needle}");
        }
        let css_asset = OwnAssets::get("app.css").unwrap();
        let css = std::str::from_utf8(css_asset.data.as_ref()).unwrap();
        for needle in [".table-wrap", "pre:empty", ".crop-grid", "button:focus-visible"] {
            assert!(css.contains(needle), "app.css missing {needle}");
        }
        let js_asset = OwnAssets::get("app.js").unwrap();
        let js = std::str::from_utf8(js_asset.data.as_ref()).unwrap();
        for needle in [
            "showModal",
            "close-modal",
            "testNotification",
            "closeNotification",
            "No camera detected",
            "cardback.svg",
        ] {
            assert!(js.contains(needle), "app.js missing {needle}");
        }
    }
}

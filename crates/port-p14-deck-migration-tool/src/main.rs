//! P14 — Deck Migration Tool parity port binary (headless CLI + HTTP + embedded UI).

use anyhow::{anyhow, bail, Context, Result};
use axum::body::Bytes;
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, StatusCode, Uri};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Parser as ClapParser, Subcommand};
use port_core::{health_payload, resolve_data_dir, sha256_hex};
use port_p14_deck_migration_tool::{
    convert_payload, parse_dck, App, ListQuery, PORT_ID,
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
    name = "port-p14-deck-migration-tool",
    version,
    about = "Local clean-room deck migration tool parity port (frozen precon .dck/JSON import, export, mapping, migration)"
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
        #[arg(long, default_value = "127.0.0.1:18114")]
        addr: String,
    },
    Status,
    List {
        #[arg(long)]
        q: Option<String>,
        #[arg(long = "type")]
        type_: Option<String>,
        #[arg(long)]
        set: Option<String>,
        #[arg(long)]
        format: Option<String>,
        #[arg(long)]
        category: Option<String>,
        #[arg(long)]
        limit: Option<i64>,
        #[arg(long)]
        offset: Option<i64>,
    },
    Search {
        q: String,
        #[arg(long = "type")]
        type_: Option<String>,
        #[arg(long)]
        set: Option<String>,
        #[arg(long)]
        format: Option<String>,
        #[arg(long)]
        category: Option<String>,
        #[arg(long)]
        limit: Option<i64>,
        #[arg(long)]
        offset: Option<i64>,
    },
    Show {
        selector: String,
    },
    Dck {
        selector: String,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    Export {
        selector: String,
        #[arg(long, default_value = "dck")]
        format: String,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    ExportAll {
        #[arg(long, default_value = "dck")]
        format: String,
        #[arg(long)]
        out: PathBuf,
    },
    Migrate {
        input: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        error_file: Option<PathBuf>,
        #[arg(long)]
        no_import: bool,
        #[arg(long)]
        source: Option<String>,
    },
    Import {
        file: PathBuf,
        #[arg(long)]
        source: Option<String>,
    },
    Pool {
        #[arg(long)]
        q: Option<String>,
        #[arg(long)]
        deck: Option<String>,
        #[arg(long)]
        board: Option<String>,
        #[arg(long)]
        limit: Option<i64>,
        #[arg(long)]
        offset: Option<i64>,
    },
    ParseDck {
        file: PathBuf,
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

fn run() -> Result<()> {
    let cli = Cli::parse();
    let _ = cli.headless;
    let data_dir = resolve_data_dir(PORT_ID, cli.data_dir.as_deref())?;
    let mut app = App::open(&data_dir)?;

    if let Some(path) = &cli.import {
        let raw = read_text(path)?;
        let source = format!("cli:--import:{}", path.display());
        print_json(&app.import_payload(&raw, &source)?);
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
                "decks": doc.as_array().map(|a| a.len()).unwrap_or(0),
                "bytes": bytes.len(),
            }));
        }
    }

    let had_global_io = cli.import.is_some() || cli.export.is_some();
    let command = match cli.command {
        Some(c) => c,
        None if had_global_io => return Ok(()),
        None => Command::Serve {
            addr: "127.0.0.1:18114".into(),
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
        Command::List {
            q,
            type_,
            set,
            format,
            category,
            limit,
            offset,
        } => {
            let query = ListQuery {
                q,
                type_,
                set,
                format,
                category,
                limit,
                offset,
            };
            print_json(&app.list_decks(&query)?);
        }
        Command::Search {
            q,
            type_,
            set,
            format,
            category,
            limit,
            offset,
        } => {
            let query = ListQuery {
                q: Some(q),
                type_,
                set,
                format,
                category,
                limit,
                offset,
            };
            print_json(&app.search(&query)?);
        }
        Command::Show { selector } => print_json(&app.deck_detail(&selector)?),
        Command::Dck { selector, out } => {
            let (slug, text) = app.deck_dck(&selector)?;
            if let Some(path) = out {
                write_file_with_parent(&path, text.as_bytes())?;
                print_json(&json!({
                    "written": true,
                    "file": path.display().to_string(),
                    "deck": slug,
                    "bytes": text.len(),
                    "sha256": sha256_hex(text.as_bytes()),
                }));
            } else {
                let stdout = std::io::stdout();
                let mut handle = stdout.lock();
                handle.write_all(text.as_bytes())?;
                handle.flush()?;
            }
        }
        Command::Export {
            selector,
            format,
            out,
        } => {
            let record = app.find_deck(&selector)?;
            match format.as_str() {
                "dck" => {
                    let text = record.dck_text()?;
                    if let Some(path) = out {
                        write_file_with_parent(&path, text.as_bytes())?;
                        print_json(&json!({
                            "exported": true,
                            "format": "dck",
                            "file": path.display().to_string(),
                            "deck": record.name,
                            "slug": record.formatted_name,
                            "bytes": text.len(),
                            "sha256": sha256_hex(text.as_bytes()),
                        }));
                    } else {
                        let stdout = std::io::stdout();
                        let mut handle = stdout.lock();
                        handle.write_all(text.as_bytes())?;
                        handle.flush()?;
                    }
                }
                "json" => {
                    let value = record.export_json();
                    if let Some(path) = out {
                        let bytes = serde_json::to_vec_pretty(&value)?;
                        write_file_with_parent(&path, &bytes)?;
                        print_json(&json!({
                            "exported": true,
                            "format": "json",
                            "file": path.display().to_string(),
                            "deck": record.name,
                            "slug": record.formatted_name,
                            "bytes": bytes.len(),
                        }));
                    } else {
                        print_json(&value);
                    }
                }
                other => bail!("bad_query: format must be dck or json (got '{other}')"),
            }
        }
        Command::ExportAll { format, out } => match format.as_str() {
            "dck" => {
                let doc = app.export_all_dck()?;
                fs::create_dir_all(&out)?;
                let files = doc["files"].as_array().cloned().unwrap_or_default();
                for file in &files {
                    let rel = file["path"].as_str().unwrap_or("");
                    let content = file["content"].as_str().unwrap_or("");
                    let dest = out.join(rel);
                    write_file_with_parent(&dest, content.as_bytes())?;
                }
                print_json(&json!({
                    "exported": true,
                    "format": "dck",
                    "out_dir": out.display().to_string(),
                    "decks": files.len(),
                    "files": files.iter().map(|f| f["path"].clone()).collect::<Vec<_>>(),
                }));
            }
            "json" => {
                let all = app.export_all_json()?;
                if out.as_os_str() == "-" {
                    print_json(&all);
                } else {
                    let bytes = serde_json::to_vec_pretty(&all)?;
                    write_file_with_parent(&out, &bytes)?;
                    print_json(&json!({
                        "exported": true,
                        "format": "json",
                        "file": out.display().to_string(),
                        "decks": all.as_array().map(|a| a.len()).unwrap_or(0),
                        "bytes": bytes.len(),
                    }));
                }
            }
            other => bail!("bad_query: format must be dck or json (got '{other}')"),
        },
        Command::Migrate {
            input,
            out,
            error_file,
            no_import,
            source,
        } => {
            let raw = read_text(&input)?;
            let src = source.unwrap_or_else(|| format!("cli:migrate:{}", input.display()));
            let res = app.migrate_to_dir(
                &raw,
                &out,
                error_file.as_deref(),
                !no_import,
                &src,
            )?;
            print_json(&res);
        }
        Command::Import { file, source } => {
            let raw = read_text(&file)?;
            let src = source.unwrap_or_else(|| format!("cli:import:{}", file.display()));
            print_json(&app.import_payload(&raw, &src)?);
        }
        Command::Pool {
            q,
            deck,
            board,
            limit,
            offset,
        } => {
            print_json(&app.pool_page(
                q.as_deref(),
                deck.as_deref(),
                board.as_deref(),
                limit,
                offset,
            )?);
        }
        Command::ParseDck { file } => {
            let raw = read_text(&file)?;
            print_json(&parse_dck(&raw)?);
        }
    }
    Ok(())
}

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
    let (status, code, message) = if let Some(rest) = msg.strip_prefix("bad_query:") {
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
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_error",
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
            type_: query.get("type").cloned(),
            set: query.get("set").cloned(),
            format: query.get("format").cloned(),
            category: query.get("category").cloned(),
            limit: parse_limit(&query, "limit")?,
            offset: parse_limit(&query, "offset")?,
        };
        app.list_decks(&list_query)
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

async fn api_deck_json(
    State(state): State<Shared>,
    AxPath(selector): AxPath<String>,
) -> Response {
    api_response((|| {
        let app = lock_app(&state)?;
        app.deck_export_json(&selector)
    })())
}

async fn api_deck_dck(
    State(state): State<Shared>,
    AxPath(selector): AxPath<String>,
) -> Response {
    let result = (|| -> Result<(String, String)> {
        let app = lock_app(&state)?;
        app.deck_dck(&selector)
    })();
    match result {
        Ok((slug, text)) => {
            let mut resp = (StatusCode::OK, text.into_bytes()).into_response();
            resp.headers_mut().insert(
                header::CONTENT_TYPE,
                header::HeaderValue::from_static("text/plain; charset=utf-8"),
            );
            if let Ok(value) =
                header::HeaderValue::from_str(&format!("attachment; filename=\"{slug}.dck\""))
            {
                resp.headers_mut()
                    .insert(header::CONTENT_DISPOSITION, value);
            }
            resp
        }
        Err(err) => error_response(err),
    }
}

async fn api_pool(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response((|| {
        let app = lock_app(&state)?;
        let deck_sel = query.get("deck").or_else(|| query.get("deck_id"));
        let limit = parse_limit(&query, "limit")?;
        let offset = parse_limit(&query, "offset")?;
        app.pool_page(
            query.get("q").map(String::as_str),
            deck_sel.map(String::as_str),
            query.get("board").map(String::as_str),
            limit,
            offset,
        )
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
            .unwrap_or("json");
        match format {
            "json" => app.export_all_json(),
            "dck" => app.export_all_dck(),
            other => bail!("bad_query: format must be json or dck (got '{other}')"),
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
        let mut app = lock_app(&state)?;
        app.import_payload(raw, &source)
    })())
}

async fn api_migrate(State(_state): State<Shared>, body: Bytes) -> Response {
    api_response((|| {
        let raw = std::str::from_utf8(&body)
            .map_err(|_| anyhow!("bad_request: body must be UTF-8"))?;
        let conv = convert_payload(raw)?;
        let files: Vec<Value> = conv
            .valid
            .iter()
            .map(|item| {
                json!({
                    "path": item.rel_path,
                    "deck": item.prepared.name,
                    "content": item.dck,
                    "sha256": sha256_hex(item.dck.as_bytes()),
                    "bytes": item.dck.len(),
                })
            })
            .collect();
        Ok(json!({
            "total": conv.total,
            "migrated": conv.valid.len(),
            "errors": conv.errors.len(),
            "error_details": conv.errors,
            "files": files,
            "sha256": conv.sha256,
            "bytes": conv.bytes,
        }))
    })())
}

async fn api_parse_dck(State(_state): State<Shared>, body: Bytes) -> Response {
    api_response((|| {
        let raw = std::str::from_utf8(&body)
            .map_err(|_| anyhow!("bad_request: body must be UTF-8"))?;
        parse_dck(raw)
    })())
}

fn mime_for(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "css" => "text/css; charset=utf-8",
        "js" => "application/javascript; charset=utf-8",
        "html" => "text/html; charset=utf-8",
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

fn escape_html(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn url_encode_component(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn page_href(
    base: &str,
    query: &HashMap<String, String>,
    filter_keys: &[&str],
    limit: i64,
    default_limit: i64,
    offset: i64,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    for key in filter_keys {
        if let Some(value) = query.get(*key) {
            if !value.trim().is_empty() {
                parts.push(format!(
                    "{}={}",
                    url_encode_component(key),
                    url_encode_component(value)
                ));
            }
        }
    }
    if limit != default_limit {
        parts.push(format!("limit={limit}"));
    }
    if offset > 0 {
        parts.push(format!("offset={offset}"));
    }
    if parts.is_empty() {
        base.to_string()
    } else {
        format!("{base}?{}", parts.join("&"))
    }
}

fn pagination_nav(
    base: &str,
    query: &HashMap<String, String>,
    filter_keys: &[&str],
    total: i64,
    count: i64,
    limit: i64,
    default_limit: i64,
    offset: i64,
) -> String {
    if total <= limit && offset == 0 {
        return String::new();
    }
    let mut controls = String::new();
    if offset > 0 {
        let prev_offset = (offset - limit).max(0);
        let href = escape_html(&page_href(
            base,
            query,
            filter_keys,
            limit,
            default_limit,
            prev_offset,
        ));
        controls.push_str(&format!("<a rel=\"prev\" href=\"{href}\">← Previous</a>"));
    }
    if count > 0 && offset + count < total {
        let next_offset = offset + limit;
        let href = escape_html(&page_href(
            base,
            query,
            filter_keys,
            limit,
            default_limit,
            next_offset,
        ));
        if !controls.is_empty() {
            controls.push(' ');
        }
        controls.push_str(&format!("<a rel=\"next\" href=\"{href}\">Next →</a>"));
    }
    let from = if count == 0 { 0 } else { offset + 1 };
    let to = offset + count;
    format!(
        "<nav class=\"pager\" aria-label=\"Result pages\"><span class=\"muted\">Entries {from}–{to} of {total}</span> {controls}</nav>"
    )
}

fn page_shell(title: &str, body: &str) -> String {
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
<title>{title}</title><link rel=\"icon\" href=\"data:,\"><link rel=\"stylesheet\" href=\"/assets/app.css\"></head>\
<body><header><h1>P14 Deck Migration Tool local port</h1>\
<nav><a href=\"/\">Browse precons</a> <a href=\"/pool\">Precon card pool</a> \
<a href=\"/api/status\">Status API</a></nav></header>\
<main>{body}</main><script src=\"/assets/app.js\"></script></body></html>"
    )
}

async fn ui_index(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let result = (|| -> Result<String> {
        let app = lock_app(&state)?;
        let limit = parse_limit(&query, "limit")?.unwrap_or(100);
        let offset = parse_limit(&query, "offset")?.unwrap_or(0);
        let list_query = ListQuery {
            q: query.get("q").cloned(),
            type_: query.get("type").cloned(),
            set: query.get("set").cloned(),
            format: query.get("format").cloned(),
            category: query.get("category").cloned(),
            limit: Some(limit),
            offset: Some(offset),
        };
        let list = app.list_decks(&list_query)?;
        let q_val = escape_html(query.get("q").map(String::as_str).unwrap_or(""));
        let type_val = escape_html(query.get("type").map(String::as_str).unwrap_or(""));
        let set_val = escape_html(query.get("set").map(String::as_str).unwrap_or(""));
        let fmt_val = escape_html(query.get("format").map(String::as_str).unwrap_or(""));
        let cat_val = escape_html(query.get("category").map(String::as_str).unwrap_or(""));
        let mut rows = String::new();
        let deck_list = list["decks"].as_array().cloned().unwrap_or_default();
        for deck in &deck_list {
            let id = deck["id"].as_i64().unwrap_or(0);
            rows.push_str(&format!(
                "<tr><td data-label=\"ID\">{id}</td><td data-label=\"Name\"><a href=\"/decks/{id}\">{}</a></td><td data-label=\"Type\">{}</td>\
<td data-label=\"Set\">{} ({})</td><td data-label=\"Format\">{}</td><td data-label=\"Category\">{}</td><td data-label=\"Main/SB/Cmd\">{}/{}/{}</td>\
<td data-label=\"Export\"><a href=\"/api/decks/{id}/dck\">.dck</a> · <a href=\"/api/decks/{id}/json\">JSON</a></td></tr>",
                escape_html(deck["name"].as_str().unwrap_or("")),
                escape_html(deck["type"].as_str().unwrap_or("")),
                escape_html(deck["set_name"].as_str().unwrap_or("")),
                escape_html(deck["set_code_upper"].as_str().unwrap_or("")),
                escape_html(deck["format"].as_str().unwrap_or("—")),
                escape_html(deck["category"].as_str().unwrap_or("—")),
                deck["main_count"],
                deck["sideboard_count"],
                deck["commander_count"],
            ));
        }
        if deck_list.is_empty() {
            rows.push_str(
                "<tr><td data-label=\"Status\" colspan=\"8\" class=\"muted\">No precon decks match the current filters.</td></tr>",
            );
        }
        let total = list["total"].as_i64().unwrap_or(0);
        let count = list["count"].as_i64().unwrap_or(0);
        let pager = pagination_nav(
            "/",
            &query,
            &["q", "type", "set", "format", "category"],
            total,
            count,
            limit,
            100,
            offset,
        );
        let body = format!(
            "<h2>Preconstructed decks</h2>\
<form method=\"get\" action=\"/\" class=\"filters\">\
<div><label for=\"q\">Search</label><input id=\"q\" name=\"q\" value=\"{q_val}\" placeholder=\"name or set\"></div>\
<div><label for=\"type\">Type</label><input id=\"type\" name=\"type\" value=\"{type_val}\" placeholder=\"Starter Kit\"></div>\
<div><label for=\"set\">Set</label><input id=\"set\" name=\"set\" value=\"{set_val}\" placeholder=\"blb\"></div>\
<div><label for=\"format\">Format</label><input id=\"format\" name=\"format\" value=\"{fmt_val}\" placeholder=\"standard\"></div>\
<div><label for=\"category\">Category</label><input id=\"category\" name=\"category\" value=\"{cat_val}\" placeholder=\"deck\"></div>\
<button type=\"submit\">Search</button></form>\
<p class=\"muted\" id=\"deckSummary\">Showing {count} of {total} precon decks (committed fixtures + user imports only).</p>\
<table class=\"responsive\"><thead><tr><th scope=\"col\">ID</th><th scope=\"col\">Name</th><th scope=\"col\">Type</th><th scope=\"col\">Set</th><th scope=\"col\">Format</th><th scope=\"col\">Category</th><th scope=\"col\">Main/SB/Cmd</th><th scope=\"col\">Export</th></tr></thead><tbody id=\"deckRows\">{rows}</tbody></table>{pager}\
<section class=\"card\"><h2>Import / migrate JSON</h2>\
<p class=\"muted\">Paste a JSON array of precon decks (upstream <code>decks_v2.json</code> field shape: name, type, category, format, set_code, set_name, release_date, cards, sideboard, commander). Imports are hashed and recorded in provenance.jsonl.</p>\
<label for=\"importJson\">Deck JSON payload</label>\
<textarea id=\"importJson\" rows=\"8\" cols=\"80\" placeholder=\"[{{&quot;name&quot;: ...}}]\"></textarea>\
<div><button type=\"button\" id=\"importBtn\">Import into local DB</button> \
<button type=\"button\" id=\"migrateBtn\">Preview migration</button></div>\
<pre id=\"opResult\" aria-live=\"polite\"></pre></section>",
        );
        Ok(page_shell("P14 Deck Migration Tool local port — precons", &body))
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
        let deck = app.find_deck(&selector)?;
        let mut main_rows = String::new();
        for card in &deck.cards {
            main_rows.push_str(&format!(
                "<tr><td data-label=\"Count\">{}</td><td data-label=\"Card\">{}</td><td data-label=\"Set\">{}</td><td data-label=\"Number\">{}</td></tr>",
                card["count"],
                escape_html(card["name"].as_str().unwrap_or("")),
                escape_html(card["set_code"].as_str().unwrap_or("")),
                escape_html(&card["number"].as_str().unwrap_or("").to_string()),
            ));
        }
        let mut side_rows = String::new();
        for card in &deck.sideboard {
            side_rows.push_str(&format!(
                "<tr><td data-label=\"Count\">{}</td><td data-label=\"Card\">{}</td><td data-label=\"Set\">{}</td><td data-label=\"Number\">{}</td></tr>",
                card["count"],
                escape_html(card["name"].as_str().unwrap_or("")),
                escape_html(card["set_code"].as_str().unwrap_or("")),
                escape_html(card["number"].as_str().unwrap_or("")),
            ));
        }
        let mut cmd_rows = String::new();
        for card in &deck.commander {
            cmd_rows.push_str(&format!(
                "<tr><td data-label=\"Count\">{}</td><td data-label=\"Card\">{}</td><td data-label=\"Set\">{}</td><td data-label=\"Number\">{}</td></tr>",
                card["count"],
                escape_html(card["name"].as_str().unwrap_or("")),
                escape_html(card["set_code"].as_str().unwrap_or("")),
                escape_html(card["number"].as_str().unwrap_or("")),
            ));
        }
        let table = |rows: &str| {
            format!(
                "<table class=\"responsive\"><thead><tr><th scope=\"col\">Count</th><th scope=\"col\">Card</th><th scope=\"col\">Set</th><th scope=\"col\">Number</th></tr></thead><tbody>{rows}</tbody></table>"
            )
        };
        let sideboard = if side_rows.is_empty() {
            "<p class=\"muted\">No sideboard entries.</p>".to_string()
        } else {
            table(&side_rows)
        };
        let commander = if cmd_rows.is_empty() {
            "<p class=\"muted\">No commander entries.</p>".to_string()
        } else {
            table(&cmd_rows)
        };
        let body = format!(
            "<p><a href=\"/\">← Back to precon decks</a></p>\
<h2>{}</h2><p class=\"meta\">Type: <strong>{}</strong> · Set: <strong>{} ({})</strong> · Release: <strong>{}</strong> · Format: <strong>{}</strong> · Category: <strong>{}</strong></p>\
<p class=\"muted\">Formatted name: <code>{}</code> · Export path: <code>{}</code> · Source: {}</p>\
<p><a href=\"/api/decks/{}/dck\">Download .dck</a> · <a href=\"/api/decks/{}/json\">Download JSON</a> · <a href=\"/api/decks/{}\">API detail</a></p>\
<h3>Main deck ({} cards, {} entries)</h3>{}<h3>Sideboard ({} cards, {} entries)</h3>{}\
<h3>Commander ({})</h3>{}",
            escape_html(&deck.name),
            escape_html(&deck.type_),
            escape_html(&deck.set_name),
            escape_html(&deck.set_code_upper),
            escape_html(&deck.release_date),
            escape_html(deck.format.as_deref().unwrap_or("—")),
            escape_html(deck.category.as_deref().unwrap_or("—")),
            escape_html(&deck.formatted_name),
            escape_html(&deck.dck_path()),
            escape_html(&deck.source),
            deck.id,
            deck.id,
            deck.id,
            deck.main_count,
            deck.cards.len(),
            table(&main_rows),
            deck.sideboard_count,
            deck.sideboard.len(),
            sideboard,
            deck.commander_count,
            commander,
        );
        Ok(page_shell(
            &format!("{} — P14 Deck Migration Tool local port", deck.name),
            &body,
        ))
    })();
    match result {
        Ok(html) => (StatusCode::OK, Html(html)).into_response(),
        Err(err) => error_response(err),
    }
}

async fn ui_pool(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let result = (|| -> Result<String> {
        let app = lock_app(&state)?;
        let limit = parse_limit(&query, "limit")?.unwrap_or(200);
        let offset = parse_limit(&query, "offset")?.unwrap_or(0);
        let pool = app.pool_page(
            query.get("q").map(String::as_str),
            query.get("deck").map(String::as_str),
            query.get("board").map(String::as_str),
            Some(limit),
            Some(offset),
        )?;
        let q_val = escape_html(query.get("q").map(String::as_str).unwrap_or(""));
        let deck_val = escape_html(query.get("deck").map(String::as_str).unwrap_or(""));
        let board_val = query.get("board").map(String::as_str).unwrap_or("");
        let opts = [
            ("", "All boards"),
            ("main", "Main deck"),
            ("sideboard", "Sideboard"),
            ("commander", "Commander"),
        ]
        .iter()
        .map(|(value, label)| {
            format!(
                "<option value=\"{value}\"{}>{label}</option>",
                if *value == board_val { " selected" } else { "" }
            )
        })
        .collect::<String>();
        let mut rows = String::new();
        let card_list = pool["cards"].as_array().cloned().unwrap_or_default();
        for card in &card_list {
            let deck_id = card["deck_id"].as_i64().unwrap_or(0);
            rows.push_str(&format!(
                "<tr><td data-label=\"Deck\"><a href=\"/decks/{deck_id}\">{}</a></td><td data-label=\"Board\">{}</td><td data-label=\"Count\">{}</td><td data-label=\"Card\">{}</td><td data-label=\"Set\">{}</td><td data-label=\"Number\">{}</td></tr>",
                escape_html(card["deck_name"].as_str().unwrap_or("")),
                escape_html(card["board"].as_str().unwrap_or("")),
                card["count"],
                escape_html(card["name"].as_str().unwrap_or("")),
                escape_html(card["set_code"].as_str().unwrap_or("")),
                escape_html(card["number"].as_str().unwrap_or("")),
            ));
        }
        if card_list.is_empty() {
            rows.push_str(
                "<tr><td data-label=\"Status\" colspan=\"6\" class=\"muted\">No precon cards match the current filters.</td></tr>",
            );
        }
        let total = pool["total"].as_i64().unwrap_or(0);
        let count = pool["count"].as_i64().unwrap_or(0);
        let pager = pagination_nav(
            "/pool",
            &query,
            &["q", "deck", "board"],
            total,
            count,
            limit,
            200,
            offset,
        );
        let body = format!(
            "<h2>Precon-only card pool</h2>\
<p class=\"muted\">Only cards present in this local precon dataset are indexed; no external/network cards are added. Showing {count} of {total} entries.</p>\
<form method=\"get\" action=\"/pool\" class=\"filters\">\
<div><label for=\"q\">Card name</label><input id=\"q\" name=\"q\" value=\"{q_val}\" placeholder=\"Plains\"></div>\
<div><label for=\"deck\">Deck</label><input id=\"deck\" name=\"deck\" value=\"{deck_val}\" placeholder=\"Hare Raising\"></div>\
<div><label for=\"board\">Board</label><select id=\"board\" name=\"board\">{opts}</select></div>\
<button type=\"submit\">Filter pool</button></form>\
<table class=\"responsive\"><thead><tr><th scope=\"col\">Deck</th><th scope=\"col\">Board</th><th scope=\"col\">Count</th><th scope=\"col\">Card</th><th scope=\"col\">Set</th><th scope=\"col\">Number</th></tr></thead><tbody>{rows}</tbody></table>{pager}",
        );
        Ok(page_shell("Precon card pool — P14 Deck Migration Tool local port", &body))
    })();
    match result {
        Ok(html) => (StatusCode::OK, Html(html)).into_response(),
        Err(err) => error_response(err),
    }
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
        let body = format!(
            "<h2>404 not found</h2><p>No route for <code>{}</code></p>\
<p><a href=\"/\">Back to precon decks</a></p>",
            escape_html(path)
        );
        (
            StatusCode::NOT_FOUND,
            Html(page_shell(
                "404 not found — P14 Deck Migration Tool local port",
                &body,
            )),
        )
            .into_response()
    }
}

fn build_router(state: Shared) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/api/status", get(api_status))
        .route("/api/decks", get(api_decks))
        .route("/api/decks/{selector}", get(api_deck))
        .route("/api/decks/{selector}/json", get(api_deck_json))
        .route("/api/decks/{selector}/dck", get(api_deck_dck))
        .route("/api/pool", get(api_pool))
        .route("/api/export", get(api_export))
        .route("/api/import", post(api_import))
        .route("/api/migrate", post(api_migrate))
        .route("/api/parse-dck", post(api_parse_dck))
        .route("/", get(ui_index))
        .route("/decks", get(ui_index))
        .route("/decks/{selector}", get(ui_deck))
        .route("/pool", get(ui_pool))
        .route("/assets/{*path}", get(static_asset))
        .fallback(fallback)
        .with_state(state)
}

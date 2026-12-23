//! P38 — wordpress_mtg_tooltips parity port binary (headless CLI + HTTP + embedded UI).

use anyhow::{anyhow, bail, Context, Result};
use axum::body::Bytes;
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, HeaderMap, StatusCode, Uri};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Parser as ClapParser, Subcommand};
use port_core::{health_payload, resolve_data_dir};
use port_p38_wordpress_mtg_tooltips::{
    esc_attr, esc_html, examples, fixture_hashes, parse_shortcodes_json, App, PORT_ID,
};
use rust_embed::RustEmbed;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

type Shared = Arc<Mutex<App>>;

#[derive(RustEmbed)]
#[folder = "assets/"]
struct OwnAssets;

#[derive(ClapParser)]
#[command(
    name = "port-p38-wordpress-mtg-tooltips",
    version,
    about = "Local clean-room wordpress_mtg_tooltips parity port (shortcodes, tooltips, settings, snippet server)"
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
        #[arg(long, default_value = "127.0.0.1:18138")]
        addr: String,
    },
    Status,
    Fixtures,
    Cards {
        #[arg(long)]
        q: Option<String>,
        #[arg(long)]
        set: Option<String>,
        #[arg(long)]
        nr: Option<String>,
        #[arg(long)]
        limit: Option<i64>,
        #[arg(long)]
        offset: Option<i64>,
    },
    Card {
        name: String,
        #[arg(long)]
        set: Option<String>,
        #[arg(long)]
        nr: Option<String>,
    },
    Tooltip {
        name: Option<String>,
        #[arg(long)]
        set: Option<String>,
        #[arg(long)]
        nr: Option<String>,
        #[arg(long)]
        href: Option<String>,
        #[arg(long, default_value = "json")]
        format: String,
    },
    Settings,
    SetSettings {
        #[arg(long)]
        style: Option<String>,
        #[arg(long)]
        deck_width: Option<String>,
        #[arg(long)]
        font_size: Option<String>,
        #[arg(long)]
        line_height: Option<String>,
    },
    ResetSettings,
    Render {
        content: Option<String>,
        #[arg(long)]
        file: Option<PathBuf>,
        #[arg(long)]
        style: Option<String>,
        #[arg(long, default_value = "html")]
        format: String,
    },
    RenderCard {
        name: String,
        #[arg(long)]
        style: Option<String>,
        #[arg(long, default_value = "html")]
        format: String,
    },
    RenderDeck {
        content: Option<String>,
        #[arg(long)]
        file: Option<PathBuf>,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        style: Option<String>,
        #[arg(long, default_value = "html")]
        format: String,
    },
    Parse {
        content: Option<String>,
        #[arg(long)]
        file: Option<PathBuf>,
    },
    Examples,
    Import {
        file: PathBuf,
        #[arg(long)]
        source: Option<String>,
    },
    Export {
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

fn read_stdin() -> Result<String> {
    let mut buf = String::new();
    std::io::stdin()
        .read_to_string(&mut buf)
        .context("read stdin")?;
    Ok(buf)
}

fn write_file_with_parent(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(path, bytes).with_context(|| format!("write {}", path.display()))
}

fn content_from_args(content: Option<String>, file: Option<&PathBuf>) -> Result<String> {
    if let Some(text) = content {
        Ok(text)
    } else if let Some(path) = file {
        read_text(path)
    } else {
        read_stdin()
    }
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
        let doc = app.export_json()?;
        if path.as_os_str() == "-" {
            print_json(&doc);
        } else {
            let bytes = serde_json::to_vec_pretty(&doc)?;
            write_file_with_parent(path, &bytes)?;
            print_json(&json!({
                "exported": true,
                "file": path.display().to_string(),
                "cards": doc["cards"].as_array().map(|a| a.len()).unwrap_or(0),
                "bytes": bytes.len()
            }));
        }
    }

    let had_global_io = cli.import.is_some() || cli.export.is_some();
    let command = match cli.command {
        Some(c) => c,
        None if had_global_io => return Ok(()),
        None => Command::Serve {
            addr: "127.0.0.1:18138".into(),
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
        Command::Fixtures => {
            let fixtures: Vec<Value> = fixture_hashes()
                .into_iter()
                .map(|(path, sha, bytes)| json!({"path": path, "sha256": sha, "bytes": bytes}))
                .collect();
            print_json(&json!({"count": fixtures.len(), "fixtures": fixtures}));
        }
        Command::Cards {
            q,
            set,
            nr,
            limit,
            offset,
        } => print_json(&app.search_cards(
            q.as_deref(),
            set.as_deref(),
            nr.as_deref(),
            limit,
            offset,
        )?),
        Command::Card { name, set, nr } => {
            print_json(&app.card_detail_json(&name, set.as_deref(), nr.as_deref())?)
        }
        Command::Tooltip {
            name,
            set,
            nr,
            href,
            format,
        } => {
            let value = app.tooltip_json(
                name.as_deref(),
                set.as_deref(),
                nr.as_deref(),
                href.as_deref(),
            )?;
            match format.as_str() {
                "json" => print_json(&value),
                "html" => print!("{}", app.tooltip_html(&value)),
                other => bail!("bad_query: format must be json or html (got '{other}')"),
            }
        }
        Command::Settings => print_json(&app.settings_json()),
        Command::SetSettings {
            style,
            deck_width,
            font_size,
            line_height,
        } => print_json(&app.update_settings(
            style.as_deref(),
            deck_width.as_deref(),
            font_size.as_deref(),
            line_height.as_deref(),
        )?),
        Command::ResetSettings => print_json(&app.reset_settings()?),
        Command::Render {
            content,
            file,
            style,
            format,
        } => {
            let text = content_from_args(content, file.as_ref())?;
            let (html, count) = app.render(&text, style.as_deref())?;
            match format.as_str() {
                "html" => print!("{html}"),
                "json" => print_json(&json!({
                    "input": text,
                    "html": html,
                    "shortcode_count": count
                })),
                other => bail!("bad_query: format must be html or json (got '{other}')"),
            }
        }
        Command::RenderCard { name, style, format } => {
            let html = app.render_card(&name, style.as_deref())?;
            match format.as_str() {
                "html" => print!("{html}"),
                "json" => print_json(&json!({"input": name, "html": html})),
                other => bail!("bad_query: format must be html or json (got '{other}')"),
            }
        }
        Command::RenderDeck {
            content,
            file,
            title,
            style,
            format,
        } => {
            let text = content_from_args(content, file.as_ref())?;
            let html = app.render_deck(&text, title.as_deref(), style.as_deref())?;
            match format.as_str() {
                "html" => print!("{html}"),
                "json" => print_json(&json!({"input": text, "html": html})),
                other => bail!("bad_query: format must be html or json (got '{other}')"),
            }
        }
        Command::Parse { content, file } => {
            let text = content_from_args(content, file.as_ref())?;
            print_json(&parse_shortcodes_json(&text));
        }
        Command::Examples => print_json(&app.examples_json()?),
        Command::Import { file, source } => {
            let raw = read_text(&file)?;
            let src = source.unwrap_or_else(|| format!("cli:import:{}", file.display()));
            print_json(&app.import_payload(&raw, &src)?);
        }
        Command::Export { out } => {
            let doc = app.export_json()?;
            if let Some(path) = out {
                let bytes = serde_json::to_vec_pretty(&doc)?;
                write_file_with_parent(&path, &bytes)?;
                print_json(&json!({
                    "exported": true,
                    "file": path.display().to_string(),
                    "cards": doc["cards"].as_array().map(|a| a.len()).unwrap_or(0),
                    "bytes": bytes.len()
                }));
            } else {
                print_json(&doc);
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// HTTP server
// ---------------------------------------------------------------------------

fn lock_app(state: &Shared) -> Result<std::sync::MutexGuard<'_, App>> {
    state
        .lock()
        .map_err(|_| anyhow!("internal_error: app lock poisoned"))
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
    } else if let Some(rest) = msg.strip_prefix("security_check_failed:") {
        (
            StatusCode::FORBIDDEN,
            "security_check_failed",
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

fn url_decode(input: &str) -> String {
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
                if let (Some(hi), Some(lo)) = (hi, lo) {
                    out.push((hi * 16 + lo) as u8);
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            _ => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

fn parse_form(body: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for pair in body.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        out.insert(url_decode(k), url_decode(v));
    }
    out
}

fn value_field(val: &Value, key: &str) -> Option<String> {
    match val.get(key) {
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Number(n)) => Some(n.to_string()),
        Some(Value::Bool(b)) => Some(if *b { "1".into() } else { "0".into() }),
        _ => None,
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
    api_response((|| lock_app(&state)?.status_summary())())
}

async fn api_fixtures() -> Response {
    let fixtures: Vec<Value> = fixture_hashes()
        .into_iter()
        .map(|(path, sha, bytes)| json!({"path": path, "sha256": sha, "bytes": bytes}))
        .collect();
    api_response(Ok(json!({"count": fixtures.len(), "fixtures": fixtures})))
}

async fn api_cards(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response((|| {
        let app = lock_app(&state)?;
        app.search_cards(
            query.get("q").map(String::as_str),
            query.get("set").map(String::as_str),
            query.get("nr").map(String::as_str),
            parse_limit(&query, "limit")?,
            parse_limit(&query, "offset")?,
        )
    })())
}

async fn api_card(
    State(state): State<Shared>,
    AxPath(name): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response((|| {
        let app = lock_app(&state)?;
        app.card_detail_json(
            &name,
            query.get("set").map(String::as_str),
            query.get("nr").map(String::as_str),
        )
    })())
}

async fn api_tooltip(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let result = (|| -> Result<(Value, String)> {
        let app = lock_app(&state)?;
        let value = app.tooltip_json(
            query.get("name").map(String::as_str),
            query.get("set").map(String::as_str),
            query.get("nr").map(String::as_str),
            query.get("href").map(String::as_str),
        )?;
        let format = query
            .get("format")
            .map(String::as_str)
            .unwrap_or("json");
        if format != "json" && format != "html" {
            bail!("bad_query: format must be json or html (got '{format}')");
        }
        let html = if format == "html" {
            app.tooltip_html(&value)
        } else {
            String::new()
        };
        Ok((value, html))
    })();
    match result {
        Ok((value, html)) => {
            if query.get("format").map(String::as_str) == Some("html") {
                (StatusCode::OK, Html(html)).into_response()
            } else {
                (StatusCode::OK, Json(value)).into_response()
            }
        }
        Err(err) => error_response(err),
    }
}

async fn api_sets(State(state): State<Shared>) -> Response {
    api_response((|| lock_app(&state)?.list_sets())())
}

async fn api_examples(State(state): State<Shared>) -> Response {
    api_response((|| lock_app(&state)?.examples_json())())
}

async fn api_settings_get(State(state): State<Shared>) -> Response {
    api_response((|| Ok(lock_app(&state)?.settings_json()))())
}

async fn api_settings_post(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    api_response((|| {
        let raw = std::str::from_utf8(&body)
            .map_err(|_| anyhow!("bad_request: body must be UTF-8"))?;
        let trimmed = raw.trim();
        let (style, width, font, line, mut nonce) = if trimmed.starts_with('{') {
            let doc: Value = serde_json::from_str(trimmed)
                .map_err(|e| anyhow!("bad_request: bad JSON ({e})"))?;
            (
                value_field(&doc, "style").or_else(|| value_field(&doc, "tooltip_style")),
                value_field(&doc, "deck_width")
                    .or_else(|| value_field(&doc, "tooltip_deck_width")),
                value_field(&doc, "font_size")
                    .or_else(|| value_field(&doc, "tooltip_font_size")),
                value_field(&doc, "line_height")
                    .or_else(|| value_field(&doc, "tooltip_line_height")),
                value_field(&doc, "deckbox_settings_nonce"),
            )
        } else {
            let form = parse_form(trimmed);
            (
                form.get("tooltip_style").or_else(|| form.get("style")).cloned(),
                form.get("tooltip_deck_width")
                    .or_else(|| form.get("deck_width"))
                    .cloned(),
                form.get("tooltip_font_size")
                    .or_else(|| form.get("font_size"))
                    .cloned(),
                form.get("tooltip_line_height")
                    .or_else(|| form.get("line_height"))
                    .cloned(),
                form.get("deckbox_settings_nonce").cloned(),
            )
        };
        if let Some(v) = query.get("deckbox_settings_nonce") {
            nonce = Some(v.clone());
        }
        if let Some(v) = headers
            .get("x-deckbox-nonce")
            .and_then(|v| v.to_str().ok())
        {
            nonce = Some(v.to_string());
        }
        let mut app = lock_app(&state)?;
        if !app.verify_nonce(nonce.as_deref()) {
            bail!("security_check_failed: Security check failed!");
        }
        app.update_settings(
            style.as_deref(),
            width.as_deref(),
            font.as_deref(),
            line.as_deref(),
        )
    })())
}

async fn api_render_post(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    let fmt_query = query
        .get("format")
        .cloned()
        .unwrap_or_else(|| "json".into());
    let result = (|| -> Result<(String, String, usize)> {
        let raw = std::str::from_utf8(&body)
            .map_err(|_| anyhow!("bad_request: body must be UTF-8"))?;
        let trimmed = raw.trim();
        let mut content = raw.to_string();
        let mut fmt = fmt_query.clone();
        let mut style = query
            .get("style")
            .or_else(|| query.get("default_style"))
            .cloned();
        if trimmed.starts_with('{') && query.get("raw").map(String::as_str) != Some("1") {
            let doc: Value = serde_json::from_str(trimmed)
                .map_err(|e| anyhow!("bad_request: bad JSON ({e})"))?;
            if let Some(obj) = doc.as_object() {
                if let Some(c) = obj.get("content").and_then(|v| v.as_str()) {
                    content = c.to_string();
                }
                if let Some(f) = obj.get("format").and_then(|v| v.as_str()) {
                    fmt = f.to_string();
                }
                if let Some(s) = obj
                    .get("style")
                    .or_else(|| obj.get("default_style"))
                    .and_then(|v| v.as_str())
                {
                    style = Some(s.to_string());
                }
            }
        }
        if fmt != "html" && fmt != "json" {
            bail!("bad_query: format must be html or json (got '{fmt}')");
        }
        let app = lock_app(&state)?;
        let (html, count) = app.render(&content, style.as_deref())?;
        Ok((content, if fmt == "html" { format!("html:{html}") } else { html }, count))
    })();
    match result {
        Ok((content, html, count)) => {
            if let Some(real) = html.strip_prefix("html:") {
                (StatusCode::OK, Html(real.to_string())).into_response()
            } else {
                (
                    StatusCode::OK,
                    Json(json!({
                        "input": content,
                        "html": html,
                        "shortcode_count": count
                    })),
                )
                    .into_response()
            }
        }
        Err(err) => error_response(err),
    }
}

async fn api_render_get(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let result = (|| -> Result<(String, usize, String)> {
        let app = lock_app(&state)?;
        let content = query
            .get("content")
            .cloned()
            .ok_or_else(|| anyhow!("bad_query: content query parameter is required"))?;
        let style = query
            .get("style")
            .or_else(|| query.get("default_style"))
            .map(String::as_str);
        let (html, count) = app.render(&content, style)?;
        let fmt = query
            .get("format")
            .map(String::as_str)
            .unwrap_or("json");
        let html_wrapped = if fmt == "html" {
            format!("html:{html}")
        } else if fmt == "json" {
            html
        } else {
            bail!("bad_query: format must be html or json (got '{fmt}')");
        };
        Ok((content, count, html_wrapped))
    })();
    match result {
        Ok((content, count, html)) => {
            if let Some(real) = html.strip_prefix("html:") {
                (StatusCode::OK, Html(real.to_string())).into_response()
            } else {
                (
                    StatusCode::OK,
                    Json(json!({"input": content, "html": html, "shortcode_count": count})),
                )
                    .into_response()
            }
        }
        Err(err) => error_response(err),
    }
}

async fn api_parse(State(_state): State<Shared>, body: Bytes) -> Response {
    api_response((|| {
        let raw = std::str::from_utf8(&body)
            .map_err(|_| anyhow!("bad_request: body must be UTF-8"))?;
        let trimmed = raw.trim();
        let content = if trimmed.starts_with('{') {
            let doc: Value = serde_json::from_str(trimmed)
                .map_err(|e| anyhow!("bad_request: bad JSON ({e})"))?;
            doc.get("content")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("bad_request: content field is required"))?
                .to_string()
        } else {
            raw.to_string()
        };
        Ok(parse_shortcodes_json(&content))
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

async fn api_export(State(state): State<Shared>) -> Response {
    api_response((|| lock_app(&state)?.export_json())())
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

async fn alias_tooltip_js() -> Response {
    match OwnAssets::get("tooltip.js") {
        Some(asset) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/javascript; charset=utf-8")],
            asset.data.into_owned(),
        )
            .into_response(),
        None => error_response(anyhow!("not_found: tooltip.js asset missing")),
    }
}

async fn alias_tooltip_css() -> Response {
    match OwnAssets::get("wp_deckbox_mtg.css") {
        Some(asset) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
            asset.data.into_owned(),
        )
            .into_response(),
        None => error_response(anyhow!("not_found: wp_deckbox_mtg.css asset missing")),
    }
}

fn page_shell(title: &str, body: &str) -> String {
    let current = |label: &str| {
        if title == label {
            " aria-current=\"page\""
        } else {
            ""
        }
    };
    let play_cur = current("Playground");
    let cards_cur = current("Local card index");
    let docs_cur = current("Shortcode reference");
    let settings_cur = current("Deckbox tooltip settings");
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
<title>{title}</title>\
<link rel=\"stylesheet\" href=\"/assets/app.css\">\
<link rel=\"stylesheet\" href=\"/assets/wp_deckbox_mtg.css\"></head>\
<body><a class=\"skip-link\" href=\"#main\">Skip to content</a>\
<header class=\"site-header\"><div class=\"header-inner\">\
<div class=\"brand\"><span class=\"brand-mark\" aria-hidden=\"true\">MTG</span><div>\
<h1>MTG Tooltips</h1><p class=\"brand-sub\">P38 wordpress_mtg_tooltips local port</p>\
</div></div>\
<nav class=\"site-nav\" aria-label=\"Primary\">\
<a href=\"/\"{play_cur}>Playground</a> \
<a href=\"/cards\"{cards_cur}>Cards</a> \
<a href=\"/docs\"{docs_cur}>Shortcode reference</a> \
<a href=\"/settings\"{settings_cur}>Settings</a> \
<a href=\"/api/status\">Status API</a></nav>\
</div></header>\
<main id=\"main\">{body}</main>\
<footer class=\"site-footer\"><p><code>P38 wordpress_mtg_tooltips local port</code> · clean-room parity port · local fixtures only, no PHP/WordPress runtime and no network calls.</p></footer>\
<script src=\"/assets/tooltip.js\"></script>\
<script src=\"/assets/app.js\"></script></body></html>",
        title = esc_html(title),
        body = body,
        play_cur = play_cur,
        cards_cur = cards_cur,
        docs_cur = docs_cur,
        settings_cur = settings_cur
    )
}

fn examples_payload_script() -> String {
    let list = examples().unwrap_or_else(|_| json!([]));
    let text = serde_json::to_string(&list)
        .unwrap_or_else(|_| "[]".into())
        .replace("</", "<\\/");
    format!(
        "<script type=\"application/json\" id=\"examplesData\">{}</script>",
        text
    )
}

async fn ui_index(State(state): State<Shared>) -> Response {
    let result = (|| -> Result<String> {
        let app = lock_app(&state)?;
        let status = app.status_summary()?;
        let cards = status["cards"].as_i64().unwrap_or(0);
        let sets = status["sets"].as_i64().unwrap_or(0);
        let with_image = status["cards_with_image"].as_i64().unwrap_or(0);
        let example_count = examples()
            .ok()
            .and_then(|v| v.as_array().map(|a| a.len()))
            .unwrap_or(0);
        let style = app.settings.effective_style();
        let body = format!(r##"<section class="hero">
  <div class="hero-copy">
    <p class="eyebrow">WordPress shortcodes · clean-room parity</p>
    <h2>Magic card tooltips &amp; deck lists without the WordPress runtime.</h2>
    <p class="hero-lead">Write <code>[card]</code> and <code>[deck]</code> shortcodes, preview the exact HTML a WordPress post would receive, and hover rendered links for local card metadata. Everything is served from one Rust binary using committed fixtures — no PHP, no network, no invented cards.</p>
  </div>
  <div class="stat-row">
    <div class="stat"><strong>{cards}</strong><span>cards in local index</span></div>
    <div class="stat"><strong>{sets}</strong><span>sets represented</span></div>
    <div class="stat"><strong>{with_image}</strong><span>with fixture images</span></div>
    <div class="stat"><strong>{examples}</strong><span>shortcode examples</span></div>
  </div>
</section>
<section class="panel">
  <div class="panel-head">
    <h2>Shortcode playground</h2>
    <p class="muted">Type or paste post content, then render it. The default deck style is currently <strong>{style}</strong>; change it under Settings.</p>
  </div>
  <form id="renderForm" method="get" action="/" class="playground-form">
    <label for="shortcodeInput">Post content with shortcodes</label>
    <textarea id="shortcodeInput" rows="8" placeholder="Check out [card]Lightning Bolt[/card] or paste a [deck] listing"></textarea>
    <div class="actions">
      <button type="button" id="renderBtn">Render shortcodes</button>
      <span class="muted">Ctrl/Cmd+Enter also renders.</span>
    </div>
  </form>
  <div class="preview-grid">
    <div>
      <h3>Rendered HTML preview</h3>
      <div id="renderResult" class="preview preview-output" aria-live="polite"></div>
    </div>
    <div>
      <h3>Rendered HTML source</h3>
      <pre id="renderSource" aria-live="polite"></pre>
    </div>
  </div>
</section>
<section class="panel">
  <div class="panel-head">
    <h2>Examples from the fixture set</h2>
    <p class="muted">Click an example to load it into the textarea and render it. Links keep the upstream <code>https://deckbox.org/mtg/...</code> hrefs; hovering or focusing shows local tooltip metadata from the fixture index.</p>
  </div>
  <ul id="exampleList" class="examples"></ul>
</section>
<section class="panel">
  <h2>Local card lookup</h2>
  <p class="muted">Tooltip data comes from committed fixtures (29 P27 cards with type/oracle text, 11 P01 printings with image references and set names). Unknown cards return <code>found:false</code> and never invent data.</p>
  <p class="demo">Hover or click: <a class="deckbox_link" target="_blank" href="https://deckbox.org/mtg/Abrupt Decay?set=GK1&amp;nr=57">Abrupt Decay</a> · <a class="deckbox_link" target="_blank" href="https://deckbox.org/mtg/Lightning Bolt">Lightning Bolt</a> · <a class="deckbox_link" target="_blank" href="https://deckbox.org/mtg/Nonexistent Card">Nonexistent Card</a></p>
  <p class="link-row"><a class="button-link" href="/cards">Browse all cards</a> <a href="/settings">Deck settings</a> <a href="/docs">Shortcode reference</a></p>
</section>
<section class="panel">
  <h2>API quick links</h2>
  <ul class="api-links">
    <li><a href="/api/status"><code>/api/status</code></a></li>
    <li><a href="/api/cards?q=damage"><code>/api/cards?q=damage</code></a></li>
    <li><a href="/api/tooltip?name=Abrupt%20Decay&amp;set=GK1&amp;nr=57"><code>/api/tooltip?name=Abrupt Decay&amp;set=GK1&amp;nr=57</code></a></li>
    <li><a href="/api/settings"><code>/api/settings</code></a></li>
    <li><a href="/assets/tooltip.js"><code>/assets/tooltip.js</code></a></li>
    <li><a href="/assets/wp_deckbox_mtg.css"><code>/assets/wp_deckbox_mtg.css</code></a></li>
  </ul>
</section>"##, cards = cards, sets = sets, with_image = with_image, examples = example_count, style = style);
        let body = format!("{body}{}", examples_payload_script());
        Ok(page_shell("Playground", &body))
    })();
    match result {
        Ok(html) => (StatusCode::OK, Html(html)).into_response(),
        Err(err) => error_response(err),
    }
}

async fn ui_cards(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let result = (|| -> Result<String> {
        let app = lock_app(&state)?;
        let q = query.get("q").map(String::as_str);
        let set = query.get("set").map(String::as_str);
        let nr = query.get("nr").map(String::as_str);
        let list = app.search_cards(q, set, nr, Some(100), Some(0))?;
        let mut rows = String::new();
        for card in list["cards"].as_array().cloned().unwrap_or_default() {
            let name = card["name"].as_str().unwrap_or("");
            let url = card["deckbox_url"].as_str().unwrap_or("");
            let oracle = card["oracle_text"].as_str().unwrap_or("");
            let image_cell = if card["image"]["available"].as_bool().unwrap_or(false) {
                let uri = card["image_uri"].as_str().unwrap_or("#");
                format!(
                    "<a href=\"{}\" target=\"_blank\" rel=\"noopener\">fixture image</a>",
                    esc_attr(uri)
                )
            } else {
                "<span class=\"muted\">none</span>".to_string()
            };
            rows.push_str(&format!(
                "<tr><td><a class=\"deckbox_link\" target=\"_blank\" href=\"{}\">{}</a></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                esc_attr(url),
                esc_html(name),
                esc_html(card["set_upper"].as_str().unwrap_or("—")),
                esc_html(card["collector_number"].as_str().unwrap_or("—")),
                esc_html(card["type_line"].as_str().unwrap_or("")),
                esc_html(&oracle.replace('\n', " ")),
                image_cell
            ));
        }
        let empty_note = if list["count"].as_i64().unwrap_or(0) == 0 {
            "<p class=\"muted\">No local cards match this filter.</p>"
        } else {
            ""
        };
        let body = format!(
            "<section class=\"panel\"><h2>Local card index</h2>\
<form method=\"get\" action=\"/cards\" class=\"filters\">\
<div><label for=\"q\">Text</label><input id=\"q\" name=\"q\" value=\"{}\" placeholder=\"damage / instant\"></div>\
<div><label for=\"set\">Set</label><input id=\"set\" name=\"set\" value=\"{}\" placeholder=\"GK1\"></div>\
<div><label for=\"nr\">Collector number</label><input id=\"nr\" name=\"nr\" value=\"{}\" placeholder=\"57\"></div>\
<button type=\"submit\">Search cards</button></form>\
<p class=\"muted\">Showing {} of {} local cards (committed fixtures + user imports only). Hover or focus card links for local tooltip metadata.</p>\
{empty_note}\
<div class=\"table-wrap\" tabindex=\"0\" role=\"region\" aria-label=\"Card results\">\
<table class=\"data-table\"><thead><tr><th scope=\"col\">Name</th><th scope=\"col\">Set</th><th scope=\"col\">Number</th><th scope=\"col\">Type line</th><th scope=\"col\">Oracle text</th><th scope=\"col\">Image</th></tr></thead><tbody>{}</tbody></table>\
</div></section>",
            esc_attr(q.unwrap_or("")),
            esc_attr(set.unwrap_or("")),
            esc_attr(nr.unwrap_or("")),
            list["count"],
            list["total"],
            rows
        );
        Ok(page_shell("Local card index", &body))
    })();
    match result {
        Ok(html) => (StatusCode::OK, Html(html)).into_response(),
        Err(err) => error_response(err),
    }
}

fn render_settings_page(app: &App, message: Option<&str>) -> String {
    let style = app.settings.style;
    let sel = |n: i64| {
        if style == n || (style == 0 && n == 1) {
            " selected"
        } else {
            ""
        }
    };
    let banner = message
        .map(|m| format!("<div class=\"updated\"><p><strong>{}</strong></p></div>", esc_html(m)))
        .unwrap_or_default();
    let body = format!(
        "<h2>Deckbox MtG Card Tooltips Settings</h2>\
{banner}\
<section class=\"panel\"><h3>General Settings</h3>\
<form action=\"/admin/settings\" method=\"post\" class=\"deckbox_form settings-form\">\
<input type=\"hidden\" name=\"deckbox_settings_nonce\" value=\"{}\" />\
<input type=\"hidden\" name=\"isPostback\" value=\"1\" />\
<table class=\"form-table\">\
<tr><th scope=\"row\"><label for=\"tooltip_style\">Default Deck Display Style:</label></th><td>\
<select id=\"tooltip_style\" name=\"tooltip_style\">\
<option value=\"1\"{sel1}>tooltip</option><option value=\"2\"{sel2}>embedded</option>\
</select></td></tr>\
<tr><th scope=\"row\"><label for=\"tooltip_deck_width\">Maximum deck width:</label></th><td>\
<input id=\"tooltip_deck_width\" type=\"text\" size=\"3\" name=\"tooltip_deck_width\" value=\"{width}\" /> px</td></tr>\
<tr><th scope=\"row\"><label for=\"tooltip_font_size\">Font size:</label></th><td>\
<input id=\"tooltip_font_size\" type=\"text\" size=\"3\" name=\"tooltip_font_size\" value=\"{font}\" /> %</td></tr>\
<tr><th scope=\"row\"><label for=\"tooltip_line_height\">Line height:</label></th><td>\
<input id=\"tooltip_line_height\" type=\"text\" size=\"3\" name=\"tooltip_line_height\" value=\"{line}\" /> %</td></tr>\
</table>\
<p class=\"submit\"><input type=\"submit\" value=\"Save Changes\" class=\"button button-primary\" /></p>\
</form>\
<p class=\"form-help\">Option name: <code>deckbox_tooltip_options</code>. Effective default style: <strong>{effective}</strong>. Values are sanitized like WordPress <code>absint()</code>; empty/zero size values fall back to 510px / 100% / 140%.</p>\
<p class=\"link-row\"><a href=\"/\">← Back to playground</a> <a href=\"/api/settings\">Settings JSON API</a></p>\
</section>",
        esc_attr(&app.nonce),
        sel1 = sel(1),
        sel2 = sel(2),
        width = app.settings.deck_width,
        font = app.settings.font_size,
        line = app.settings.line_height,
        effective = app.settings.effective_style()
    );
    page_shell("Deckbox tooltip settings", &body)
}

async fn ui_settings_get(State(state): State<Shared>) -> Response {
    let result = (|| -> Result<String> {
        let app = lock_app(&state)?;
        Ok(render_settings_page(&app, None))
    })();
    match result {
        Ok(html) => (StatusCode::OK, Html(html)).into_response(),
        Err(err) => error_response(err),
    }
}

async fn ui_settings_post(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let result = (|| -> Result<(StatusCode, String)> {
        let raw = std::str::from_utf8(&body)
            .map_err(|_| anyhow!("bad_request: body must be UTF-8"))?;
        let form = parse_form(raw);
        let mut nonce = form.get("deckbox_settings_nonce").cloned();
        if let Some(v) = query.get("deckbox_settings_nonce") {
            nonce = Some(v.clone());
        }
        if let Some(v) = headers.get("x-deckbox-nonce").and_then(|v| v.to_str().ok()) {
            nonce = Some(v.to_string());
        }
        let mut app = lock_app(&state)?;
        if !app.verify_nonce(nonce.as_deref()) {
            let body = "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Security check failed</title></head><body><h1>Security check failed!</h1><p>The settings nonce was missing or invalid.</p><p><a href=\"/admin/settings\">Back to settings</a></p></body></html>";
            return Ok((StatusCode::FORBIDDEN, body.to_string()));
        }
        let res = app.update_settings(
            form.get("tooltip_style").map(String::as_str),
            form.get("tooltip_deck_width").map(String::as_str),
            form.get("tooltip_font_size").map(String::as_str),
            form.get("tooltip_line_height").map(String::as_str),
        )?;
        let message = if res["changed"] == json!(true) {
            Some("settings saved")
        } else {
            None
        };
        Ok((StatusCode::OK, render_settings_page(&app, message)))
    })();
    match result {
        Ok((status, html)) => (status, Html(html)).into_response(),
        Err(err) => error_response(err),
    }
}

async fn ui_docs() -> Response {
    let body = r##"<h2>Shortcode reference (clean-room parity)</h2>
<section class="panel">
<h3>Card shortcodes</h3>
<p>Aliases: <code>[mtg_card]...[/mtg_card]</code>, <code>[card]...[/card]</code>, <code>[c]...[/c]</code>.</p>
<ul class="doc-list">
<li><code>[card]Lightning Bolt[/card]</code> → link to <code>https://deckbox.org/mtg/Lightning Bolt</code>.</li>
<li><code>[card]Lightning Bolt (M10) 146[/card]</code> → printing link <code>?set=M10&amp;nr=146</code>; display text is only the card name.</li>
<li><code>[card]Mountain (FIN)[/card]</code> → set code without collector number; set codes are case-insensitive and upper-cased.</li>
<li><code>[card style="embedded"]Lightning Bolt[/card]</code> → embedded image markup instead of tooltip link text.</li>
</ul>
</section>
<section class="panel">
<h3>Deck shortcodes</h3>
<p>Aliases: <code>[mtg_deck]...[/mtg_deck]</code>, <code>[deck]...[/deck]</code>, <code>[d]...[/d]</code>.</p>
<p>Attributes: <code>title="..."</code> (HTML-escaped heading) and <code>style="tooltip|embedded"</code> (explicit style wins; otherwise the saved default style applies).</p>
<p>Lines starting with a count are cards (<code>4 Lightning Bolt</code>, Arena format <code>4 Lightning Bolt (M10) 146</code>); all other non-empty lines are category headers. Category totals are computed automatically; a column break is inserted before the first <code>Sideboard</code> or <code>Lands</code> category. The embedded style shows the first card image in a <code>.card_box</code> cell.</p>
</section>
<section class="panel">
<h3>Settings</h3>
<p>WordPress option <code>deckbox_tooltip_options</code>: default style (1 tooltip / 2 embedded), maximum deck width (default 510px), font size (100%), line height (140%). Admin form POST requires <code>deckbox_settings_nonce</code> and rejects invalid/missing nonces with HTTP 403 <code>Security check failed!</code>.</p>
</section>
<section class="panel">
<h3>HTTP API</h3>
<ul class="doc-list">
<li><code>GET /healthz</code>, <code>GET /api/status</code>, <code>GET /api/fixtures</code></li>
<li><code>GET /api/cards?q=&amp;set=&amp;nr=&amp;limit=&amp;offset=</code>, <code>GET /api/cards/{name}?set=&amp;nr=</code></li>
<li><code>GET /api/tooltip?name=&amp;set=&amp;nr=&amp;href=&amp;format=json|html</code></li>
<li><code>POST /api/render?format=html|json</code> (raw text or <code>{"content": "..."}</code>), <code>GET /api/render?content=...</code>, <code>POST /api/parse</code></li>
<li><code>GET|POST /api/settings</code> (POST needs nonce in body/query/header), <code>GET /api/export</code>, <code>POST /api/import?source=</code></li>
<li>Static bundle: <code>/assets/tooltip.js</code>, <code>/tooltip.js</code>, <code>/assets/wp_deckbox_mtg.css</code>, <code>/wp_deckbox_mtg.css</code></li>
</ul>
</section>"##;
    (StatusCode::OK, Html(page_shell("Shortcode reference", body))).into_response()
}

async fn ui_cards_alias(State(state): State<Shared>, Query(query): Query<HashMap<String, String>>) -> Response {
    ui_cards(State(state), Query(query)).await
}

async fn ui_render_alias(State(state): State<Shared>) -> Response {
    ui_index(State(state)).await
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
            "<section class=\"panel\"><h2>404 not found</h2><p>No route for <code>{}</code>.</p><p><a href=\"/\">Back to playground</a></p></section>",
            esc_html(path)
        );
        (
            StatusCode::NOT_FOUND,
            Html(page_shell("404 not found", &body)),
        )
            .into_response()
    }
}

fn build_router(state: Shared) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/api/status", get(api_status))
        .route("/api/fixtures", get(api_fixtures))
        .route("/api/cards", get(api_cards))
        .route("/api/cards/{name}", get(api_card))
        .route("/api/tooltip", get(api_tooltip))
        .route("/api/sets", get(api_sets))
        .route("/api/examples", get(api_examples))
        .route(
            "/api/settings",
            get(api_settings_get).post(api_settings_post),
        )
        .route("/api/render", get(api_render_get).post(api_render_post))
        .route("/api/parse", post(api_parse))
        .route("/api/import", post(api_import))
        .route("/api/export", get(api_export))
        .route("/", get(ui_index))
        .route("/render", get(ui_render_alias))
        .route("/cards", get(ui_cards_alias))
        .route("/docs", get(ui_docs))
        .route("/settings", get(ui_settings_get).post(ui_settings_post))
        .route(
            "/admin/settings",
            get(ui_settings_get).post(ui_settings_post),
        )
        .route("/tooltip.js", get(alias_tooltip_js))
        .route("/wp_deckbox_mtg.css", get(alias_tooltip_css))
        .route("/assets/{*path}", get(static_asset))
        .fallback(fallback)
        .with_state(state)
}

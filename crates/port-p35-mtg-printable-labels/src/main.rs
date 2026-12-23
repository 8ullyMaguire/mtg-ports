//! P35 — mtg-printable-labels parity port binary (headless CLI + HTTP + embedded UI).

use anyhow::{anyhow, bail, Context, Result};
use axum::body::Bytes;
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, StatusCode, Uri};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Args, Parser as ClapParser, Subcommand};
use port_core::{health_payload, resolve_data_dir};
use port_p35_mtg_printable_labels::{
    App, GenerateRequest, LayoutOptions, ATTRIBUTION, FORMATS, LAYOUTS, ORIENTATIONS, PAGE_SIZES,
    PORT_ID, VARIANTS,
};
use rust_embed::RustEmbed;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

type Shared = Arc<Mutex<App>>;

#[derive(RustEmbed)]
#[folder = "assets/"]
struct OwnAssets;

#[derive(ClapParser)]
#[command(
    name = "port-p35-mtg-printable-labels",
    version,
    about = "Local clean-room mtg-printable-labels parity port (set label sheets: divider/card/sheet layouts, PDF/SVG/PNG, CLI + HTTP)"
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

#[derive(Args, Debug, Clone)]
struct LayoutArgs {
    /// Single set code, e.g. uma
    #[arg(long)]
    set: Option<String>,
    /// Comma-separated set codes, e.g. uma,grn
    #[arg(long)]
    sets: Option<String>,
    /// Use every set in the local catalog
    #[arg(long = "all")]
    all: bool,
    /// Label layout: divider or card
    #[arg(long, default_value = "divider")]
    layout: String,
    /// Page size: letter, a4 or legal
    #[arg(long, default_value = "letter")]
    page_size: String,
    /// Orientation: portrait or landscape
    #[arg(long, default_value = "landscape")]
    orientation: String,
    /// Page margin in inches
    #[arg(long, default_value = "0.35", allow_hyphen_values = true)]
    margin: String,
    /// Gap between labels in inches
    #[arg(long, default_value = "0.12", allow_hyphen_values = true)]
    gutter: String,
    /// Optional column count override
    #[arg(long, allow_hyphen_values = true)]
    cols: Option<String>,
    /// Optional row count override
    #[arg(long, allow_hyphen_values = true)]
    rows: Option<String>,
    /// Optional label width in inches
    #[arg(long, allow_hyphen_values = true)]
    label_width: Option<String>,
    /// Optional label height in inches
    #[arg(long, allow_hyphen_values = true)]
    label_height: Option<String>,
    /// Accent variant: default, uncommon or rare
    #[arg(long, default_value = "default")]
    variant: String,
}

fn cli_f64(key: &str, raw: &str) -> Result<f64> {
    let n = raw
        .trim()
        .parse::<f64>()
        .map_err(|_| anyhow!("bad_query: {key} must be a number"))?;
    if !n.is_finite() {
        bail!("bad_query: {key} must be a finite number");
    }
    Ok(n)
}

fn cli_u32(key: &str, raw: &str) -> Result<u32> {
    raw.trim()
        .parse::<u32>()
        .map_err(|_| anyhow!("bad_query: {key} must be a non-negative integer"))
}

impl LayoutArgs {
    fn into_request(self) -> Result<GenerateRequest> {
        let opt_f64 = |key: &str, v: Option<String>| -> Result<Option<f64>> {
            match v {
                None => Ok(None),
                Some(s) if s.trim().is_empty() => Ok(None),
                Some(s) => Ok(Some(cli_f64(key, &s)?)),
            }
        };
        let opt_u32 = |key: &str, v: Option<String>| -> Result<Option<u32>> {
            match v {
                None => Ok(None),
                Some(s) if s.trim().is_empty() => Ok(None),
                Some(s) => Ok(Some(cli_u32(key, &s)?)),
            }
        };
        Ok(GenerateRequest {
            set: self.set,
            sets: self.sets,
            all: self.all,
            options: LayoutOptions {
                layout: self.layout,
                page_size: self.page_size,
                orientation: self.orientation,
                margin_in: cli_f64("margin", &self.margin)?,
                gutter_in: cli_f64("gutter", &self.gutter)?,
                cols: opt_u32("cols", self.cols)?,
                rows: opt_u32("rows", self.rows)?,
                label_width_in: opt_f64("label_width", self.label_width)?,
                label_height_in: opt_f64("label_height", self.label_height)?,
                variant: self.variant,
            },
        })
    }
}

#[derive(Subcommand)]
enum Command {
    Serve {
        #[arg(long, default_value = "127.0.0.1:18135")]
        addr: String,
    },
    Status,
    Sets {
        #[arg(long)]
        q: Option<String>,
        #[arg(long)]
        group: Option<String>,
        #[arg(long)]
        limit: Option<i64>,
        #[arg(long)]
        offset: Option<i64>,
    },
    Set {
        code: String,
    },
    Layout {
        #[command(flatten)]
        args: LayoutArgs,
    },
    Generate {
        #[command(flatten)]
        args: LayoutArgs,
        /// Output format: pdf, svg or png
        #[arg(long, default_value = "pdf")]
        format: String,
        /// Output file path (default labels-<layout>-<variant>.<format>; '-' writes raw bytes to stdout)
        #[arg(long)]
        out: Option<PathBuf>,
    },
    Sheets {
        #[arg(long)]
        limit: Option<i64>,
        #[arg(long)]
        offset: Option<i64>,
    },
    Sheet {
        id: i64,
    },
    Import {
        file: PathBuf,
        #[arg(long)]
        source: Option<String>,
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
    fs::write(path, bytes).with_context(|| format!("write {}", path.display()))?;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    Ok(())
}

fn normalize_format(raw: &str) -> Result<String> {
    let f = raw.trim().to_ascii_lowercase();
    if !FORMATS.contains(&f.as_str()) {
        bail!("bad_query: format must be pdf, svg or png (got '{raw}')");
    }
    Ok(f)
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
        let doc = app.export_sets_json()?;
        let bytes = serde_json::to_vec_pretty(&doc)?;
        if path.as_os_str() == "-" {
            print_json(&doc);
        } else {
            write_file_with_parent(path, &bytes)?;
            print_json(&json!({
                "exported": true,
                "format": "json",
                "file": path.display().to_string(),
                "sets": doc.as_array().map(|a| a.len()).unwrap_or(0),
                "bytes": bytes.len(),
                "sha256": port_core::sha256_hex(&bytes),
            }));
        }
    }

    let had_global_io = cli.import.is_some() || cli.export.is_some();
    let command = match cli.command {
        Some(c) => c,
        None if had_global_io => return Ok(()),
        None => Command::Serve {
            addr: "127.0.0.1:18135".into(),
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
        Command::Sets {
            q,
            group,
            limit,
            offset,
        } => print_json(&app.sets_list(q.as_deref(), group.as_deref(), limit, offset)?),
        Command::Set { code } => print_json(&app.set_detail(&code)?),
        Command::Layout { args } => {
            let req = args.into_request()?;
            print_json(&app.layout_for_request(&req)?.to_json());
        }
        Command::Generate { args, format, out } => {
            let format = normalize_format(&format)?;
            let req = args.into_request()?;
            let (layout, bytes) = app.generate_bytes(&req, &format)?;
            let target = out.unwrap_or_else(|| {
                PathBuf::from(format!(
                    "labels-{}-{}.{}",
                    layout.layout, layout.variant, format
                ))
            });
            if target.as_os_str() == "-" {
                app.record_sheet(&layout, &format, &bytes, Some("-"))?;
                let stdout = std::io::stdout();
                let mut handle = stdout.lock();
                handle.write_all(&bytes)?;
                handle.flush()?;
            } else {
                write_file_with_parent(&target, &bytes)?;
                let summary = app.record_sheet(
                    &layout,
                    &format,
                    &bytes,
                    Some(&target.display().to_string()),
                )?;
                print_json(&summary);
            }
        }
        Command::Sheets { limit, offset } => print_json(&app.sheets_list(limit, offset)?),
        Command::Sheet { id } => print_json(&app.sheet_detail(id)?),
        Command::Import { file, source } => {
            let raw = read_text(&file)?;
            let src = source.unwrap_or_else(|| format!("cli:import:{}", file.display()));
            print_json(&app.import_payload(&raw, &src)?);
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// HTTP helpers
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

fn parse_limit_param(query: &HashMap<String, String>, key: &str) -> Result<Option<i64>> {
    match query.get(key) {
        None => Ok(None),
        Some(v) => v
            .parse::<i64>()
            .map(Some)
            .map_err(|_| anyhow!("bad_query: {key} must be an integer")),
    }
}

fn parse_f64_param(query: &HashMap<String, String>, key: &str, default: f64) -> Result<f64> {
    match query.get(key) {
        None => Ok(default),
        Some(v) => {
            let n = v
                .trim()
                .parse::<f64>()
                .map_err(|_| anyhow!("bad_query: {key} must be a number"))?;
            if !n.is_finite() {
                bail!("bad_query: {key} must be a finite number");
            }
            Ok(n)
        }
    }
}

fn parse_opt_f64_param(query: &HashMap<String, String>, key: &str) -> Result<Option<f64>> {
    match query.get(key) {
        None => Ok(None),
        Some(v) if v.trim().is_empty() => Ok(None),
        Some(_) => Ok(Some(parse_f64_param(query, key, 0.0)?)),
    }
}

fn parse_u32_param(query: &HashMap<String, String>, key: &str) -> Result<Option<u32>> {
    match query.get(key) {
        None => Ok(None),
        Some(v) if v.trim().is_empty() => Ok(None),
        Some(v) => v
            .trim()
            .parse::<u32>()
            .map(Some)
            .map_err(|_| anyhow!("bad_query: {key} must be a non-negative integer")),
    }
}

fn parse_bool_param(query: &HashMap<String, String>, key: &str) -> bool {
    matches!(
        query.get(key).map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("1") | Some("true") | Some("yes") | Some("on")
    )
}

fn request_from_query(query: &HashMap<String, String>) -> Result<GenerateRequest> {
    let opts = LayoutOptions {
        layout: query
            .get("layout")
            .cloned()
            .unwrap_or_else(|| "divider".into()),
        page_size: query
            .get("page_size")
            .cloned()
            .unwrap_or_else(|| "letter".into()),
        orientation: query
            .get("orientation")
            .cloned()
            .unwrap_or_else(|| "landscape".into()),
        margin_in: parse_f64_param(query, "margin", 0.35)?,
        gutter_in: parse_f64_param(query, "gutter", 0.12)?,
        cols: parse_u32_param(query, "cols")?,
        rows: parse_u32_param(query, "rows")?,
        label_width_in: parse_opt_f64_param(query, "label_width")?,
        label_height_in: parse_opt_f64_param(query, "label_height")?,
        variant: query
            .get("variant")
            .cloned()
            .unwrap_or_else(|| "default".into()),
    };
    let clean = |key: &str| {
        query
            .get(key)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };
    Ok(GenerateRequest {
        set: clean("set"),
        sets: clean("sets"),
        all: parse_bool_param(query, "all"),
        options: opts,
    })
}

fn format_from_query(query: &HashMap<String, String>) -> Result<String> {
    let raw = query.get("format").map(String::as_str).unwrap_or("pdf");
    normalize_format(raw)
}

fn has_selection_params(query: &HashMap<String, String>) -> bool {
    ["set", "sets", "all"]
        .iter()
        .any(|k| query.get(*k).map(|v| !v.trim().is_empty()).unwrap_or(false))
}

fn request_query_string(req: &GenerateRequest) -> String {
    let mut parts: Vec<String> = Vec::new();
    if req.all {
        parts.push("all=1".into());
    } else if let Some(s) = &req.sets {
        parts.push(format!("sets={s}"));
    } else if let Some(s) = &req.set {
        parts.push(format!("set={s}"));
    }
    let o = &req.options;
    parts.push(format!("layout={}", o.layout));
    parts.push(format!("page_size={}", o.page_size));
    parts.push(format!("orientation={}", o.orientation));
    parts.push(format!("margin={}", o.margin_in));
    parts.push(format!("gutter={}", o.gutter_in));
    if let Some(c) = o.cols {
        parts.push(format!("cols={c}"));
    }
    if let Some(r) = o.rows {
        parts.push(format!("rows={r}"));
    }
    if let Some(w) = o.label_width_in {
        parts.push(format!("label_width={w}"));
    }
    if let Some(h) = o.label_height_in {
        parts.push(format!("label_height={h}"));
    }
    parts.push(format!("variant={}", o.variant));
    parts.join("&")
}

// ---------------------------------------------------------------------------
// HTTP handlers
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
    api_response((|| {
        let app = lock_app(&state)?;
        app.status_summary()
    })())
}

async fn api_sets(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response((|| {
        let app = lock_app(&state)?;
        let limit = parse_limit_param(&query, "limit")?;
        let offset = parse_limit_param(&query, "offset")?;
        app.sets_list(
            query.get("q").map(String::as_str),
            query.get("group").map(String::as_str),
            limit,
            offset,
        )
    })())
}

async fn api_set(State(state): State<Shared>, AxPath(code): AxPath<String>) -> Response {
    api_response((|| {
        let app = lock_app(&state)?;
        app.set_detail(&code)
    })())
}

async fn api_layout(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response((|| {
        let app = lock_app(&state)?;
        let req = request_from_query(&query)?;
        app.layout_for_request(&req).map(|l| l.to_json())
    })())
}

async fn api_sheet(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let result = (|| -> Result<(String, Vec<u8>, String)> {
        let app = lock_app(&state)?;
        let req = request_from_query(&query)?;
        let format = format_from_query(&query)?;
        let (layout, bytes) = app.generate_bytes(&req, &format)?;
        let first = layout
            .labels
            .first()
            .map(|l| l.set_code.clone())
            .unwrap_or_else(|| "empty".into());
        let filename = format!(
            "labels-{}-{}-{}.{}",
            layout.layout, layout.variant, first, format
        );
        Ok((format, bytes, filename))
    })();
    match result {
        Ok((format, bytes, filename)) => {
            let mime = match format.as_str() {
                "pdf" => "application/pdf",
                "svg" => "image/svg+xml",
                _ => "image/png",
            };
            let mut resp = (StatusCode::OK, bytes).into_response();
            resp.headers_mut().insert(
                header::CONTENT_TYPE,
                header::HeaderValue::from_static(mime),
            );
            if let Ok(value) =
                header::HeaderValue::from_str(&format!("attachment; filename=\"{filename}\""))
            {
                resp.headers_mut()
                    .insert(header::CONTENT_DISPOSITION, value);
            }
            resp
        }
        Err(err) => error_response(err),
    }
}

async fn api_generate(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response((|| {
        let mut app = lock_app(&state)?;
        let req = request_from_query(&query)?;
        let format = format_from_query(&query)?;
        let data_dir = app.data_dir.clone();
        let (layout, bytes) = app.generate_bytes(&req, &format)?;
        let first = layout
            .labels
            .first()
            .map(|l| l.set_code.clone())
            .unwrap_or_else(|| "empty".into());
        let filename = format!(
            "labels-{}-{}-{}.{}",
            layout.layout, layout.variant, first, format
        );
        let gen_dir = data_dir.join("generated");
        fs::create_dir_all(&gen_dir)?;
        let _ = fs::set_permissions(&gen_dir, fs::Permissions::from_mode(0o700));
        let path = gen_dir.join(&filename);
        write_file_with_parent(&path, &bytes)?;
        let mut summary =
            app.record_sheet(&layout, &format, &bytes, Some(&path.display().to_string()))?;
        if let Some(obj) = summary.as_object_mut() {
            obj.insert("generated_file".into(), json!(filename));
            obj.insert("generated_dir".into(), json!(gen_dir.display().to_string()));
        }
        Ok(summary)
    })())
}

async fn api_sheets(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response((|| {
        let app = lock_app(&state)?;
        let limit = parse_limit_param(&query, "limit")?;
        let offset = parse_limit_param(&query, "offset")?;
        app.sheets_list(limit, offset)
    })())
}

async fn api_sheet_detail(
    State(state): State<Shared>,
    AxPath(id): AxPath<String>,
) -> Response {
    api_response((|| {
        let app = lock_app(&state)?;
        let id = id
            .trim()
            .parse::<i64>()
            .map_err(|_| anyhow!("bad_query: sheet id must be an integer"))?;
        app.sheet_detail(id)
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
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_else(|| "json".into());
        match format.as_str() {
            "json" | "sets" => app.export_sets_json(),
            other => bail!("bad_query: format must be json (got '{other}')"),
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

fn select_options(values: &[&str], current: &str) -> String {
    values
        .iter()
        .map(|v| {
            format!(
                "<option value=\"{v}\"{}>{v}</option>",
                if *v == current { " selected" } else { "" }
            )
        })
        .collect::<String>()
}

fn page_shell(title: &str, active: &str, body: &str) -> String {
    let nav_link = |href: &str, label: &str, key: &str| {
        format!(
            "<a href=\"{href}\"{}>{label}</a>",
            if active == key {
                " aria-current=\"page\""
            } else {
                ""
            }
        )
    };
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
<title>{title}</title><link rel=\"stylesheet\" href=\"/assets/app.css\"></head>\
<body><a class=\"skip-link\" href=\"#main\">Skip to content</a>\
<header class=\"site-header\"><div class=\"brand\"><h1>MTG Printable Labels</h1>\
<p class=\"tagline\">Printable set label sheets for card dividers \
<span class=\"port-badge\">P35 mtg-printable-labels local port</span></p></div>\
<nav aria-label=\"Primary\">{}{}{}{}</nav></header>\
<main id=\"main\">{body}</main>\
<footer class=\"site-footer\"><p>{attribution}</p>\
<p class=\"muted\">Runs offline: embedded SQLite, embedded UI assets, no external fonts or CDN. \
Set catalog and output files live under <code>--data-dir</code> with SHA-256 provenance.</p></footer>\
<script src=\"/assets/app.js\"></script></body></html>",
        nav_link("/", "Label sheets", "labels"),
        nav_link("/sets", "Sets", "sets"),
        nav_link("/sheets", "Generated sheets", "sheets"),
        nav_link("/api/status", "Status API", "status"),
        attribution = escape_html(ATTRIBUTION),
    )
}

async fn ui_index(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let result = (|| -> Result<String> {
        let app = lock_app(&state)?;
        let req = if has_selection_params(&query) {
            request_from_query(&query)?
        } else {
            GenerateRequest {
                set: None,
                sets: Some("uma".into()),
                all: false,
                options: request_from_query(&query)?.options,
            }
        };
        let layout = app.layout_for_request(&req)?;
        let svg = String::from_utf8(port_p35_mtg_printable_labels::render_layout(&layout, "svg")?)?;
        let inline_svg = svg
            .find("?>")
            .map(|i| svg[i + 2..].trim().to_string())
            .unwrap_or(svg);
        let mut rows = String::new();
        for l in &layout.labels {
            rows.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{} ({})</td><td>{}</td><td>{}/{} ({:.1}, {:.1})</td><td>{}</td></tr>",
                l.position + 1,
                l.page,
                escape_html(&l.code_line),
                escape_html(&l.set_code),
                escape_html(&l.name_line),
                l.col,
                l.row,
                l.x_pt,
                l.y_pt,
                if l.symbol_available { "yes" } else { "not bundled" }
            ));
        }
        let sets_val = if req.all {
            String::new()
        } else if let Some(s) = &req.sets {
            s.clone()
        } else {
            req.set.clone().unwrap_or_default()
        };
        let qs = escape_html(&request_query_string(&req));
        let layout_opts = select_options(LAYOUTS, &req.options.layout);
        let page_opts = select_options(PAGE_SIZES, &req.options.page_size);
        let orient_opts = select_options(ORIENTATIONS, &req.options.orientation);
        let variant_opts = select_options(VARIANTS, &req.options.variant);
        let cols_val = layout.cols.to_string();
        let rows_val = layout.rows.to_string();
        let lw_val = req
            .options
            .label_width_in
            .map(|v| v.to_string())
            .unwrap_or_default();
        let lh_val = req
            .options
            .label_height_in
            .map(|v| v.to_string())
            .unwrap_or_default();
        let body = format!(
            "<section class=\"hero\"><h2>Printable set label sheets</h2>\
<p class=\"lead\">Choose sets, a layout and a variant, then preview the sheet or download PDF, SVG or PNG. \
Clean-room fixtures and local imports only; no network, no CDN, no external fonts.</p></section>\
<form id=\"labelForm\" method=\"get\" action=\"/\" class=\"filters\" aria-label=\"Label sheet options\">\
<div><label for=\"sets\">Sets (comma-separated codes)</label><input id=\"sets\" name=\"sets\" value=\"{sets_val}\" placeholder=\"uma,grn\" autocomplete=\"off\"></div>\
<div class=\"check\"><input type=\"checkbox\" id=\"all\" name=\"all\" value=\"1\"{all_checked}><label for=\"all\">All sets</label></div>\
<div><label for=\"layout\">Layout</label><select id=\"layout\" name=\"layout\">{layout_opts}</select></div>\
<div><label for=\"page_size\">Page size</label><select id=\"page_size\" name=\"page_size\">{page_opts}</select></div>\
<div><label for=\"orientation\">Orientation</label><select id=\"orientation\" name=\"orientation\">{orient_opts}</select></div>\
<div><label for=\"margin\">Margin (in)</label><input id=\"margin\" name=\"margin\" value=\"{margin}\" inputmode=\"decimal\"></div>\
<div><label for=\"gutter\">Gutter (in)</label><input id=\"gutter\" name=\"gutter\" value=\"{gutter}\" inputmode=\"decimal\"></div>\
<div><label for=\"cols\">Columns</label><input id=\"cols\" name=\"cols\" value=\"{cols_val}\" inputmode=\"numeric\"></div>\
<div><label for=\"rows\">Rows</label><input id=\"rows\" name=\"rows\" value=\"{rows_val}\" inputmode=\"numeric\"></div>\
<div><label for=\"label_width\">Label width (in)</label><input id=\"label_width\" name=\"label_width\" value=\"{lw_val}\" placeholder=\"auto\" inputmode=\"decimal\"></div>\
<div><label for=\"label_height\">Label height (in)</label><input id=\"label_height\" name=\"label_height\" value=\"{lh_val}\" placeholder=\"auto\" inputmode=\"decimal\"></div>\
<div><label for=\"variant\">Variant</label><select id=\"variant\" name=\"variant\">{variant_opts}</select></div>\
<div class=\"form-action\"><button type=\"submit\">Preview labels</button></div></form>\
<p class=\"summary\" id=\"formSummary\" role=\"status\" aria-live=\"polite\">Layout <strong>{layout_name}</strong> · page <strong>{pw:.2}x{ph:.2} pt</strong> ({page_size} {orientation}) · {cols}x{rows} grid ({per_page}/page) · {pages} page(s), {label_count} label(s) · variant <strong>{variant}</strong> · symbol slots reserved, glyphs not bundled.</p>\
<p class=\"actions\"><a id=\"dlPdf\" data-dl=\"pdf\" href=\"/api/sheet?{qs}&amp;format=pdf\">Download PDF</a>\
<a id=\"dlSvg\" data-dl=\"svg\" href=\"/api/sheet?{qs}&amp;format=svg\">Download SVG</a>\
<a id=\"dlPng\" data-dl=\"png\" href=\"/api/sheet?{qs}&amp;format=png\">Download PNG</a>\
<a href=\"/api/layout?{qs}\">Layout JSON</a></p>\
<section class=\"preview-card\" aria-label=\"Sheet preview\"><div class=\"preview-head\"><h3>Sheet preview</h3>\
<p class=\"muted\">Layout {layout_name} · {cols}×{rows} grid · {pages} page(s)</p></div>\
<div class=\"preview\">{inline_svg}</div></section>\
<section class=\"card\"><h2>Labels on this sheet</h2>\
<div class=\"table-wrap\"><table><thead><tr><th>#</th><th>Page</th><th>Code</th><th>Set name</th><th>Col/Row (x, y pt)</th><th>Symbol</th></tr></thead><tbody>{rows}</tbody></table></div></section>\
<section class=\"card\" id=\"generateForm\"><h2>Save a generated sheet</h2>\
<p class=\"muted\">Render the current selection and store the artifact in this local port's sheet history (SQLite + SHA-256 provenance).</p>\
<div class=\"inline-form\"><div><label for=\"generateFormat\">Format</label><select id=\"generateFormat\" name=\"format\">\
<option value=\"pdf\" selected>pdf</option><option value=\"svg\">svg</option><option value=\"png\">png</option></select></div>\
<button type=\"button\" id=\"generateBtn\">Generate sheet</button></div>\
<p id=\"generateResult\" class=\"muted\" role=\"status\" aria-live=\"polite\"></p></section>\
<section class=\"card\"><h2>Printing tips</h2><ul class=\"tips\">\
<li>Print at 100% scale on US Letter sticker paper (8.5 × 11 in) for the default layout.</li>\
<li>For <strong>sheet</strong> layout, cut along the tick marks in the page margins; divider and card layouts draw boxed labels.</li>\
<li>Label plastic card dividers and file cards in set order; symbol glyph artwork is not bundled (reserved slots only).</li></ul></section>\
<section class=\"card\"><h2>Import sets JSON</h2>\
<p class=\"muted\">Paste a JSON array of set objects (code, name, group, release_date) or {{\"sets\":[...]}}. Imports are hashed into provenance.jsonl.</p>\
<label for=\"importSets\">Sets JSON payload</label>\
<textarea id=\"importSets\" rows=\"7\" cols=\"80\" placeholder=\"[{{&quot;code&quot;:&quot;zz1&quot;,&quot;name&quot;:&quot;My Set&quot;}}]\"></textarea>\
<button type=\"button\" id=\"importSetsBtn\">Import sets into local DB</button>\
<pre id=\"opResult\" aria-live=\"polite\"></pre></section>",
            sets_val = escape_html(&sets_val),
            all_checked = if req.all { " checked" } else { "" },
            margin = req.options.margin_in,
            gutter = req.options.gutter_in,
            layout_name = escape_html(&layout.layout),
            pw = layout.page_width_pt,
            ph = layout.page_height_pt,
            page_size = escape_html(&layout.page_size),
            orientation = escape_html(&layout.orientation),
            cols = layout.cols,
            rows = layout.rows,
            per_page = layout.per_page,
            pages = layout.pages,
            label_count = layout.labels.len(),
            variant = escape_html(&layout.variant),
            qs = qs,
            inline_svg = inline_svg,
        );
        Ok(page_shell(
            "MTG Printable Labels — Label sheets (P35 local port)",
            "labels",
            &body,
        ))
    })();
    match result {
        Ok(html) => (StatusCode::OK, Html(html)).into_response(),
        Err(err) => error_response(err),
    }
}

async fn ui_sets(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let result = (|| -> Result<String> {
        let app = lock_app(&state)?;
        let limit = parse_limit_param(&query, "limit")?;
        let offset = parse_limit_param(&query, "offset")?;
        let list = app.sets_list(
            query.get("q").map(String::as_str),
            query.get("group").map(String::as_str),
            limit,
            offset,
        )?;
        let q_val = escape_html(query.get("q").map(String::as_str).unwrap_or(""));
        let raw_group = query.get("group").map(String::as_str).unwrap_or("");
        let mut group_opts = format!(
            "<option value=\"\"{}>All groups</option>",
            if raw_group.is_empty() { " selected" } else { "" }
        );
        {
            let mut stmt = app
                .conn
                .prepare("SELECT DISTINCT group_name FROM sets ORDER BY group_name")?;
            let groups = stmt
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            for g in groups {
                let selected = if g == raw_group { " selected" } else { "" };
                group_opts.push_str(&format!(
                    "<option value=\"{}\"{}>{}</option>",
                    escape_html(&g),
                    selected,
                    escape_html(&g)
                ));
            }
        }
        let mut rows = String::new();
        for s in list["sets"].as_array().cloned().unwrap_or_default() {
            let code = escape_html(s["code"].as_str().unwrap_or(""));
            rows.push_str(&format!(
                "<tr><td>{code}</td><td><a href=\"/api/sets/{code}\">{}</a></td><td>{}</td><td>{}</td><td>{}</td><td>not bundled</td><td><a href=\"/?sets={code}\">Preview labels</a></td></tr>",
                escape_html(s["name"].as_str().unwrap_or("")),
                escape_html(s["group"].as_str().unwrap_or("")),
                escape_html(s["release_date"].as_str().unwrap_or("")),
                escape_html(s["origin"].as_str().unwrap_or("")),
            ));
        }
        if rows.is_empty() {
            rows.push_str(
                "<tr><td colspan=\"7\">No sets match this filter. <a href=\"/sets\">Clear filters</a></td></tr>",
            );
        }
        let note = list["symbol_source"]["note"].as_str().unwrap_or("");
        let body = format!(
            "<section class=\"hero\"><h2>Sets &amp; label text</h2>\
<p class=\"lead\">Showing {} of {} sets. {}</p></section>\
<form method=\"get\" action=\"/sets\" class=\"filters\" aria-label=\"Filter sets\">\
<div><label for=\"q\">Search</label><input id=\"q\" name=\"q\" value=\"{q_val}\" placeholder=\"name or code\" autocomplete=\"off\"></div>\
<div><label for=\"group\">Group</label><select id=\"group\" name=\"group\">{group_opts}</select></div>\
<div class=\"form-action\"><button type=\"submit\">Filter sets</button></div></form>\
<section class=\"card\"><div class=\"table-wrap\"><table><thead><tr><th>Code</th><th>Name</th><th>Group</th><th>Release date</th><th>Origin</th><th>Symbol asset</th><th>Labels</th></tr></thead><tbody>{rows}</tbody></table></div></section>",
            list["count"].as_i64().unwrap_or(0),
            list["total"].as_i64().unwrap_or(0),
            escape_html(note),
        );
        Ok(page_shell(
            "Sets & label text — MTG Printable Labels (P35 local port)",
            "sets",
            &body,
        ))
    })();
    match result {
        Ok(html) => (StatusCode::OK, Html(html)).into_response(),
        Err(err) => error_response(err),
    }
}

async fn ui_sheets(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let result = (|| -> Result<String> {
        let app = lock_app(&state)?;
        let limit = parse_limit_param(&query, "limit")?;
        let offset = parse_limit_param(&query, "offset")?;
        let list = app.sheets_list(limit, offset)?;
        let mut rows = String::new();
        for s in list["sheets"].as_array().cloned().unwrap_or_default() {
            let id = s["id"].as_i64().unwrap_or(0);
            rows.push_str(&format!(
                "<tr><td><a href=\"/sheets/{id}\">{id}</a></td><td>{}</td><td>{}</td><td>{} / {}</td><td>{} {}</td><td>{}</td><td><code>{}</code></td><td><a href=\"/sheets/{id}/download\">Download</a> · <a href=\"/api/sheets/{id}\">JSON</a></td></tr>",
                escape_html(s["name"].as_str().unwrap_or("")),
                escape_html(s["format"].as_str().unwrap_or("")),
                escape_html(s["layout"].as_str().unwrap_or("")),
                escape_html(s["variant"].as_str().unwrap_or("")),
                s["pages"],
                s["labels"],
                s["bytes"],
                escape_html(s["sha256"].as_str().unwrap_or("")),
            ));
        }
        let table = if rows.is_empty() {
            "<p class=\"empty\">No generated sheets yet. Open <a href=\"/\">Label sheets</a>, choose a selection and use <strong>Generate sheet</strong> to save one here.</p>".to_string()
        } else {
            format!(
                "<div class=\"table-wrap\"><table><thead><tr><th>ID</th><th>Name</th><th>Format</th><th>Layout / Variant</th><th>Pages Labels</th><th>Bytes</th><th>SHA-256</th><th>Artifact</th></tr></thead><tbody>{rows}</tbody></table></div>"
            )
        };
        let body = format!(
            "<section class=\"hero\"><h2>Generated label sheets</h2>\
<p class=\"lead\">Showing {} of {} generated sheets (metadata and artifact hashes stored in SQLite under <code>--data-dir</code>).</p></section>{}",
            list["count"].as_i64().unwrap_or(0),
            list["total"].as_i64().unwrap_or(0),
            table,
        );
        Ok(page_shell(
            "Generated sheets — MTG Printable Labels (P35 local port)",
            "sheets",
            &body,
        ))
    })();
    match result {
        Ok(html) => (StatusCode::OK, Html(html)).into_response(),
        Err(err) => error_response(err),
    }
}

async fn ui_sheet_detail(
    State(state): State<Shared>,
    AxPath(id): AxPath<String>,
) -> Response {
    let result = (|| -> Result<String> {
        let app = lock_app(&state)?;
        let id = id
            .trim()
            .parse::<i64>()
            .map_err(|_| anyhow!("bad_query: sheet id must be an integer"))?;
        let sheet = app.sheet_detail(id)?;
        let mut rows = String::new();
        for l in sheet["label_rows"].as_array().cloned().unwrap_or_default() {
            rows.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}/{}</td><td>{}</td><td>{}</td><td>{}</td><td>({:.1}, {:.1})</td></tr>",
                l["position"].as_i64().unwrap_or(0) + 1,
                l["page"],
                l["col"],
                l["row"],
                escape_html(l["code_line"].as_str().unwrap_or("")),
                escape_html(l["name_line"].as_str().unwrap_or("")),
                escape_html(l["detail_line"].as_str().unwrap_or("")),
                l["x_pt"].as_f64().unwrap_or(0.0),
                l["y_pt"].as_f64().unwrap_or(0.0),
            ));
        }
        let fmt_val = sheet["format"].as_str().unwrap_or("").to_string();
        let mut preview_block = String::new();
        if fmt_val == "svg" {
            if let Some(path) = sheet["file"].as_str() {
                if let Ok(svg) = fs::read_to_string(path) {
                    let inline = svg
                        .find("?>")
                        .map(|i| svg[i + 2..].trim().to_string())
                        .unwrap_or(svg);
                    preview_block = format!(
                        "<section class=\"preview-card\" aria-label=\"Saved sheet preview\"><div class=\"preview-head\"><h3>Saved SVG preview</h3></div><div class=\"preview\">{inline}</div></section>"
                    );
                }
            }
        }
        let body = format!(
            "<p class=\"crumbs\"><a href=\"/sheets\">← Back to generated sheets</a></p>\
<section class=\"hero\"><h2>Sheet #{id} — {name}</h2>\
<p class=\"meta\">Format <strong>{format}</strong> · Layout <strong>{layout}</strong> · Variant <strong>{variant}</strong> · Page <strong>{page_size} {orientation}</strong> · {pages} page(s) · {labels} label(s) · {bytes} bytes</p>\
<p class=\"muted\">SHA-256 <code>{sha}</code> · File: <code>{file}</code> · Created: {created}</p>\
<p class=\"actions\"><a href=\"/sheets/{id}/download\">Download {format}</a> · <a href=\"/api/sheets/{id}\">Sheet JSON</a> · <a href=\"/sheets\">All sheets</a></p></section>\
{preview_block}\
<section class=\"card\"><h2>Label rows</h2><div class=\"table-wrap\"><table><thead><tr><th>#</th><th>Page</th><th>Col/Row</th><th>Code</th><th>Set name</th><th>Detail</th><th>X, Y (pt)</th></tr></thead><tbody>{rows}</tbody></table></div></section>",
            id = sheet["id"],
            name = escape_html(sheet["name"].as_str().unwrap_or("")),
            format = escape_html(&fmt_val),
            layout = escape_html(sheet["layout"].as_str().unwrap_or("")),
            variant = escape_html(sheet["variant"].as_str().unwrap_or("")),
            page_size = escape_html(sheet["page_size"].as_str().unwrap_or("")),
            orientation = escape_html(sheet["orientation"].as_str().unwrap_or("")),
            pages = sheet["pages"],
            labels = sheet["labels"],
            bytes = sheet["bytes"],
            sha = escape_html(sheet["sha256"].as_str().unwrap_or("")),
            file = escape_html(sheet["file"].as_str().unwrap_or("")),
            created = escape_html(sheet["created_at"].as_str().unwrap_or("")),
            preview_block = preview_block,
        );
        Ok(page_shell(
            &format!("Sheet #{id} — MTG Printable Labels (P35 local port)"),
            "sheets",
            &body,
        ))
    })();
    match result {
        Ok(html) => (StatusCode::OK, Html(html)).into_response(),
        Err(err) => error_response(err),
    }
}

async fn ui_sheet_download(
    State(state): State<Shared>,
    AxPath(id): AxPath<String>,
) -> Response {
    let result = (|| -> Result<(i64, String, Vec<u8>)> {
        let app = lock_app(&state)?;
        let id = id
            .trim()
            .parse::<i64>()
            .map_err(|_| anyhow!("bad_query: sheet id must be an integer"))?;
        let sheet = app.sheet_detail(id)?;
        let fmt = sheet["format"].as_str().unwrap_or("pdf").to_string();
        let path = sheet["file"]
            .as_str()
            .ok_or_else(|| anyhow!("not_found: sheet {id} has no stored artifact"))?;
        let bytes = fs::read(path)
            .map_err(|_| anyhow!("not_found: artifact for sheet {id} is missing"))?;
        Ok((id, fmt, bytes))
    })();
    match result {
        Ok((id, fmt, bytes)) => {
            let mime = match fmt.as_str() {
                "pdf" => "application/pdf",
                "svg" => "image/svg+xml",
                "png" => "image/png",
                _ => "application/octet-stream",
            };
            let mut resp = (StatusCode::OK, bytes).into_response();
            resp.headers_mut().insert(
                header::CONTENT_TYPE,
                header::HeaderValue::from_static(mime),
            );
            if let Ok(value) = header::HeaderValue::from_str(&format!(
                "attachment; filename=\"sheet-{id}.{fmt}\""
            )) {
                resp.headers_mut()
                    .insert(header::CONTENT_DISPOSITION, value);
            }
            resp
        }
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
        (
            StatusCode::NOT_FOUND,
            Html(format!(
                "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>404 not found</title></head>\
<body><h1>404 not found</h1><p>No route for {}</p><p><a href=\"/\">Back to label sheets</a></p></body></html>",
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
        .route("/api/layout", get(api_layout))
        .route("/api/sheet", get(api_sheet))
        .route("/api/generate", post(api_generate))
        .route("/api/sheets", get(api_sheets))
        .route("/api/sheets/{id}", get(api_sheet_detail))
        .route("/api/export", get(api_export))
        .route("/api/import", post(api_import))
        .route("/", get(ui_index))
        .route("/sets", get(ui_sets))
        .route("/sheets", get(ui_sheets))
        .route("/sheets/{id}", get(ui_sheet_detail))
        .route("/sheets/{id}/download", get(ui_sheet_download))
        .route("/assets/{*path}", get(static_asset))
        .fallback(fallback)
        .with_state(state)
}

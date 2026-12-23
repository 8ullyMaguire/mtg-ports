//! P34 — magic-preconstructed-decks parity port binary (headless CLI + HTTP + embedded UI).

use anyhow::{anyhow, bail, Context, Result};
use axum::body::Bytes;
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, StatusCode, Uri};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Parser as ClapParser, Subcommand};
use port_core::{health_payload, resolve_data_dir};
use port_p34_magic_preconstructed_decks::{
    build_jsons_from_sources, embedded_decklist_sources, load_decklist_dir, validate_card_names_files,
    validate_metadata_files, App, BuildSource, ListQuery, PORT_ID,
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
    name = "port-p34-magic-preconstructed-decks",
    version,
    about = "Local clean-room magic-preconstructed-decks parity port (precon dataset import, browse, validation, export, card pools)"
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
        #[arg(long, default_value = "127.0.0.1:18134")]
        addr: String,
    },
    Status,
    Sets,
    Set {
        code: String,
    },
    Annotations {
        #[arg(long)]
        set: Option<String>,
    },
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
    Export {
        selector: String,
        #[arg(long, default_value = "txt")]
        format: String,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    ExportAll {
        #[arg(long, default_value = "json")]
        format: String,
        #[arg(long)]
        out: PathBuf,
    },
    Import {
        file: PathBuf,
        #[arg(long)]
        source: Option<String>,
    },
    ParseDecklist {
        file: PathBuf,
        #[arg(long = "type")]
        type_: Option<String>,
        #[arg(long)]
        set: Option<String>,
    },
    ValidateCardNames {
        #[arg(long)]
        dir: Option<PathBuf>,
    },
    ValidateMetadata {
        #[arg(long)]
        dir: Option<PathBuf>,
    },
    BuildJsons {
        #[arg(long)]
        dir: Option<PathBuf>,
        #[arg(long)]
        out: Option<PathBuf>,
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

fn infer_type_set(path: &Path, type_: &Option<String>, set: &Option<String>) -> Result<(String, String)> {
    let comps: Vec<String> = path
        .components()
        .filter_map(|c| c.as_os_str().to_str().map(str::to_string))
        .collect();
    let inferred_set = comps
        .iter()
        .rev()
        .nth(1)
        .cloned()
        .unwrap_or_default()
        .trim_end_matches('_')
        .to_string();
    let inferred_type = comps.iter().rev().nth(2).cloned().unwrap_or_default();
    let t = type_.clone().unwrap_or(inferred_type);
    let s = set.clone().unwrap_or(inferred_set);
    if t.trim().is_empty() || s.trim().is_empty() {
        bail!("bad_query: --type and --set are required when the path does not contain <type>/<set>/<file>.txt");
    }
    Ok((t, s))
}

fn sources_from_dir_or_embedded(dir: Option<&Path>) -> Result<Vec<BuildSource>> {
    match dir {
        Some(path) => load_decklist_dir(path),
        None => Ok(embedded_decklist_sources()),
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
            addr: "127.0.0.1:18134".into(),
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
        Command::Annotations { set } => print_json(&app.annotations(set.as_deref())?),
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
        Command::Export {
            selector,
            format,
            out,
        } => match format.as_str() {
            "txt" => {
                let (filename, text) = app.deck_txt(&selector)?;
                if let Some(path) = out {
                    write_file_with_parent(&path, text.as_bytes())?;
                    print_json(&json!({
                        "exported": true,
                        "format": "txt",
                        "file": path.display().to_string(),
                        "deck": filename,
                        "bytes": text.len(),
                        "sha256": port_core::sha256_hex(text.as_bytes()),
                    }));
                } else {
                    let stdout = std::io::stdout();
                    let mut handle = stdout.lock();
                    handle.write_all(text.as_bytes())?;
                    handle.flush()?;
                }
            }
            "json" => {
                let value = app.deck_export_json(&selector)?;
                if let Some(path) = out {
                    let bytes = serde_json::to_vec_pretty(&value)?;
                    write_file_with_parent(&path, &bytes)?;
                    print_json(&json!({
                        "exported": true,
                        "format": "json",
                        "file": path.display().to_string(),
                        "bytes": bytes.len(),
                    }));
                } else {
                    print_json(&value);
                }
            }
            other => bail!("bad_query: format must be txt or json (got '{other}')"),
        },
        Command::ExportAll { format, out } => match format.as_str() {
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
            "txt" => {
                let doc = app.export_all_txt()?;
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
                    "format": "txt",
                    "out_dir": out.display().to_string(),
                    "decks": files.len(),
                    "files": files.iter().map(|f| f["path"].clone()).collect::<Vec<_>>(),
                }));
            }
            other => bail!("bad_query: format must be json or txt (got '{other}')"),
        },
        Command::Import { file, source } => {
            let raw = read_text(&file)?;
            let src = source.unwrap_or_else(|| format!("cli:import:{}", file.display()));
            print_json(&app.import_payload(&raw, &src)?);
        }
        Command::ParseDecklist { file, type_, set } => {
            let raw = read_text(&file)?;
            let (type_key, set_code) = infer_type_set(&file, &type_, &set)?;
            print_json(&app.parse_decklist(&raw, &type_key, &set_code)?);
        }
        Command::ValidateCardNames { dir } => {
            let sources = sources_from_dir_or_embedded(dir.as_deref())?;
            let res = validate_card_names_files(&sources)?;
            print_json(&res);
            if res["ok"] != json!(true) {
                std::process::exit(1);
            }
        }
        Command::ValidateMetadata { dir } => {
            let sources = sources_from_dir_or_embedded(dir.as_deref())?;
            let res = validate_metadata_files(&sources)?;
            print_json(&res);
            if res["ok"] != json!(true) {
                std::process::exit(1);
            }
        }
        Command::BuildJsons { dir, out } => {
            let sources = sources_from_dir_or_embedded(dir.as_deref())?;
            let res = build_jsons_from_sources(&sources)?;
            if let Some(path) = out {
                let decks = res["decks"].clone();
                if path.as_os_str() == "-" {
                    print_json(&decks);
                } else {
                    let bytes = serde_json::to_vec_pretty(&decks)?;
                    write_file_with_parent(&path, &bytes)?;
                    print_json(&json!({
                        "written": true,
                        "file": path.display().to_string(),
                        "decks": decks.as_array().map(|a| a.len()).unwrap_or(0),
                        "bytes": bytes.len(),
                        "ok": res["ok"],
                        "errors": res["errors"],
                    }));
                }
            } else {
                print_json(&res);
            }
            if res["ok"] != json!(true) {
                std::process::exit(1);
            }
        }
        Command::Pool {
            q,
            deck,
            board,
            limit,
        } => {
            print_json(&app.pool(q.as_deref(), deck.as_deref(), board.as_deref(), limit)?);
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

async fn api_sets(State(state): State<Shared>) -> Response {
    api_response((|| {
        let app = lock_app(&state)?;
        app.sets_list()
    })())
}

async fn api_set(
    State(state): State<Shared>,
    AxPath(code): AxPath<String>,
) -> Response {
    api_response((|| {
        let app = lock_app(&state)?;
        app.set_detail(&code)
    })())
}

async fn api_annotations(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response((|| {
        let app = lock_app(&state)?;
        app.annotations(query.get("set").map(String::as_str))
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

async fn api_deck_txt(
    State(state): State<Shared>,
    AxPath(selector): AxPath<String>,
) -> Response {
    let result = (|| -> Result<(String, String)> {
        let app = lock_app(&state)?;
        app.deck_txt(&selector)
    })();
    match result {
        Ok((filename, text)) => {
            let mut resp = (StatusCode::OK, text.into_bytes()).into_response();
            resp.headers_mut().insert(
                header::CONTENT_TYPE,
                header::HeaderValue::from_static("text/plain; charset=utf-8"),
            );
            if let Ok(value) = header::HeaderValue::from_str(&format!(
                "attachment; filename=\"{filename}.txt\""
            )) {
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
        app.pool(
            query.get("q").map(String::as_str),
            deck_sel.map(String::as_str),
            query.get("board").map(String::as_str),
            limit,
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
            "txt" => app.export_all_txt(),
            other => bail!("bad_query: format must be json or txt (got '{other}')"),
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

fn query_source(
    query: &HashMap<String, String>,
    body: &Bytes,
) -> Result<BuildSource> {
    let type_key = query
        .get("type")
        .cloned()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| anyhow!("bad_query: type query parameter is required"))?;
    let set_code = query
        .get("set")
        .cloned()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| anyhow!("bad_query: set query parameter is required"))?;
    let filename = query
        .get("filename")
        .cloned()
        .unwrap_or_else(|| format!("{type_key}-deck.txt"));
    let text = std::str::from_utf8(body)
        .map_err(|_| anyhow!("bad_request: body must be UTF-8"))?
        .to_string();
    Ok(BuildSource {
        label: format!("{type_key}/{set_code}/{filename}"),
        type_key,
        set_code,
        filename,
        text,
    })
}

async fn api_parse_decklist(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    api_response((|| {
        let type_key = query
            .get("type")
            .cloned()
            .ok_or_else(|| anyhow!("bad_query: type query parameter is required"))?;
        let set_code = query
            .get("set")
            .cloned()
            .ok_or_else(|| anyhow!("bad_query: set query parameter is required"))?;
        let raw = std::str::from_utf8(&body)
            .map_err(|_| anyhow!("bad_request: body must be UTF-8"))?;
        let app = lock_app(&state)?;
        app.parse_decklist(raw, &type_key, &set_code)
    })())
}

async fn api_validate_card_names(
    State(_state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    api_response((|| {
        if query.get("type").is_some() {
            let source = query_source(&query, &body)?;
            return validate_card_names_files(&[source]);
        }
        let raw = std::str::from_utf8(&body)
            .map_err(|_| anyhow!("bad_request: body must be UTF-8"))?;
        let sources = if raw.trim().is_empty() {
            embedded_decklist_sources()
        } else {
            vec![BuildSource {
                type_key: "advanced".into(),
                set_code: "sth".into(),
                filename: "payload.txt".into(),
                label: "http:payload".into(),
                text: raw.to_string(),
            }]
        };
        validate_card_names_files(&sources)
    })())
}

async fn api_validate_metadata(
    State(_state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    api_response((|| {
        if query.get("type").is_some() {
            let source = query_source(&query, &body)?;
            return validate_metadata_files(&[source]);
        }
        let raw = std::str::from_utf8(&body)
            .map_err(|_| anyhow!("bad_request: body must be UTF-8"))?;
        let sources = if raw.trim().is_empty() {
            embedded_decklist_sources()
        } else {
            vec![BuildSource {
                type_key: "advanced".into(),
                set_code: "sth".into(),
                filename: "payload.txt".into(),
                label: "http:payload".into(),
                text: raw.to_string(),
            }]
        };
        validate_metadata_files(&sources)
    })())
}

async fn api_get_build_jsons(State(_state): State<Shared>) -> Response {
    api_response(build_jsons_from_sources(&embedded_decklist_sources()))
}

async fn api_post_build_jsons(
    State(_state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    api_response((|| {
        let source = query_source(&query, &body)?;
        build_jsons_from_sources(&[source])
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

fn page_shell(title: &str, active: &str, body: &str) -> String {
    let nav_link = |href: &str, label: &str, key: &str| -> String {
        let current = if active == key {
            " aria-current=\"page\""
        } else {
            ""
        };
        format!("<a href=\"{href}\"{current}>{label}</a>")
    };
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
<title>{title}</title><link rel=\"icon\" href=\"data:,\">\
<link rel=\"stylesheet\" href=\"/assets/app.css\"></head>\
<body><a class=\"skip-link\" href=\"#main\">Skip to main content</a>\
<header class=\"site-header\"><div class=\"brand\"><h1><a href=\"/\">P34 magic-preconstructed-decks local port</a></h1>\
<p class=\"tagline\">Offline precon decklist dataset browser &mdash; clean-room fixtures and user imports.</p></div>\
<nav aria-label=\"Primary\">{}{}{}{}</nav></header>\
<main id=\"main\" tabindex=\"-1\">{body}</main>\
<footer class=\"site-footer\"><p>Single-binary local port &middot; SQLite state under <code>--data-dir</code> &middot; imports hashed into <code>provenance.jsonl</code> &middot; <a href=\"/api/status\">status JSON</a></p></footer>\
<script src=\"/assets/app.js\"></script></body></html>",
        nav_link("/", "Browse precons", "browse"),
        nav_link("/pool", "Precon card pool", "pool"),
        nav_link("/sets", "Sets &amp; annotations", "sets"),
        nav_link("/api/status", "Status API", "status"),
    )
}

fn card_badges(card: &Value, deck_set: &str) -> String {
    let mut out = String::new();
    if card["foil"].as_bool().unwrap_or(false) {
        out.push_str(" <span class=\"badge\">foil</span>");
    }
    if card["etched"].as_bool().unwrap_or(false) {
        out.push_str(" <span class=\"badge\">etched</span>");
    }
    if card["token"].as_bool().unwrap_or(false) {
        out.push_str(" <span class=\"badge\">token</span>");
    }
    let card_set = card["set_code"].as_str().unwrap_or("");
    if !card_set.is_empty() && !deck_set.is_empty() && !card_set.eq_ignore_ascii_case(deck_set) {
        out.push_str(" <span class=\"badge cross-set\">cross-set</span>");
    }
    out
}

fn card_table(cards: &[Value], deck_set: &str, caption: &str) -> String {
    let mut rows = String::new();
    for card in cards {
        rows.push_str(&format!(
            "<tr><td data-label=\"Count\">{}</td><td data-label=\"Card\">{} {}</td>\
<td data-label=\"Set\">{}</td><td data-label=\"Number\">{}</td></tr>",
            card["count"],
            escape_html(card["name"].as_str().unwrap_or("")),
            card_badges(card, deck_set),
            escape_html(card["set_code"].as_str().unwrap_or("")),
            escape_html(card["number"].as_str().unwrap_or("")),
        ));
    }
    format!(
        "<table class=\"stack\"><caption class=\"sr-only\">{caption}</caption>\
<thead><tr><th scope=\"col\">Count</th><th scope=\"col\">Card</th><th scope=\"col\">Set</th><th scope=\"col\">Number</th></tr></thead>\
<tbody>{rows}</tbody></table>"
    )
}

async fn ui_index(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let result = (|| -> Result<String> {
        let app = lock_app(&state)?;
        let list_query = ListQuery {
            q: query.get("q").cloned(),
            type_: query.get("type").cloned(),
            set: query.get("set").cloned(),
            format: query.get("format").cloned(),
            category: query.get("category").cloned(),
            limit: Some(100),
            offset: Some(0),
        };
        let list = app.list_decks(&list_query)?;
        let q_val = escape_html(query.get("q").map(String::as_str).unwrap_or(""));
        let type_val = escape_html(query.get("type").map(String::as_str).unwrap_or(""));
        let set_val = escape_html(query.get("set").map(String::as_str).unwrap_or(""));
        let fmt_val = escape_html(query.get("format").map(String::as_str).unwrap_or(""));
        let cat_val = escape_html(query.get("category").map(String::as_str).unwrap_or(""));
        let decks = list["decks"].as_array().cloned().unwrap_or_default();
        let mut groups: Vec<(String, String, Vec<Value>)> = Vec::new();
        for deck in decks {
            let code = deck["set_code_upper"].as_str().unwrap_or("").to_string();
            let name = deck["set_name"].as_str().unwrap_or("").to_string();
            match groups.iter_mut().find(|g| g.0 == code) {
                Some(group) => group.2.push(deck),
                None => groups.push((code, name, vec![deck])),
            }
        }
        let mut groups_html = String::new();
        for (code, name, set_decks) in &groups {
            let slug = code.to_ascii_lowercase();
            let mut rows = String::new();
            for deck in set_decks {
                let id = deck["id"].as_i64().unwrap_or(0);
                let total = deck["main_count"].as_i64().unwrap_or(0)
                    + deck["sideboard_count"].as_i64().unwrap_or(0)
                    + deck["commander_count"].as_i64().unwrap_or(0);
                rows.push_str(&format!(
                    "<tr><td data-label=\"ID\">{id}</td><td data-label=\"Name\"><a href=\"/decks/{id}\">{}</a></td>\
<td data-label=\"Type\">{}</td><td data-label=\"Format\">{}</td><td data-label=\"Category\">{}</td>\
<td data-label=\"Main/SB/Cmd\">{}/{}/{}</td><td data-label=\"Cards\">{total} cards</td>\
<td data-label=\"Export\"><a href=\"/api/decks/{id}/txt\">decklist .txt</a> · <a href=\"/api/decks/{id}/json\">JSON</a></td></tr>",
                    escape_html(deck["name"].as_str().unwrap_or("")),
                    escape_html(deck["type"].as_str().unwrap_or("")),
                    escape_html(deck["format"].as_str().unwrap_or("—")),
                    escape_html(deck["category"].as_str().unwrap_or("—")),
                    deck["main_count"],
                    deck["sideboard_count"],
                    deck["commander_count"],
                ));
            }
            let n = set_decks.len();
            groups_html.push_str(&format!(
                "<section class=\"set-group\" aria-labelledby=\"set-{slug}\">\
<h3 id=\"set-{slug}\">{} <span class=\"badge\">{}</span> <span class=\"muted\">{n} {}</span></h3>\
<table class=\"stack\"><caption class=\"sr-only\">Decks in {} ({})</caption>\
<thead><tr><th scope=\"col\">ID</th><th scope=\"col\">Name</th><th scope=\"col\">Type</th><th scope=\"col\">Format</th>\
<th scope=\"col\">Category</th><th scope=\"col\">Main/SB/Cmd</th><th scope=\"col\">Cards</th><th scope=\"col\">Export</th></tr></thead>\
<tbody>{rows}</tbody></table></section>",
                escape_html(name),
                escape_html(code),
                if n == 1 { "deck" } else { "decks" },
                escape_html(name),
                escape_html(code),
            ));
        }
        if groups_html.is_empty() {
            groups_html = "<p class=\"empty\">No decks match these filters. <a href=\"/\">Clear all filters</a></p>".to_string();
        }
        let body = format!(
            "<h2>Preconstructed decks</h2>\
<p class=\"muted\">Showing {} of {} precon decks across {} sets (committed clean-room fixtures + user imports only).</p>\
<form method=\"get\" action=\"/\" class=\"filters\">\
<div><label for=\"q\">Search</label><input id=\"q\" name=\"q\" value=\"{q_val}\" placeholder=\"name or set\"></div>\
<div><label for=\"type\">Type</label><input id=\"type\" name=\"type\" value=\"{type_val}\" placeholder=\"Starter Kit\"></div>\
<div><label for=\"set\">Set</label><input id=\"set\" name=\"set\" value=\"{set_val}\" placeholder=\"blb\"></div>\
<div><label for=\"format\">Format</label><input id=\"format\" name=\"format\" value=\"{fmt_val}\" placeholder=\"standard\"></div>\
<div><label for=\"category\">Category</label><input id=\"category\" name=\"category\" value=\"{cat_val}\" placeholder=\"deck\"></div>\
<button type=\"submit\">Search</button><a class=\"clear-link\" href=\"/\">Clear filters</a></form>\
{groups_html}\
<section class=\"card\"><h2>Import decks JSON</h2>\
<p class=\"muted\">Paste or load a JSON array of precon decks (name, type, category, format, set_code, set_name, release_date, cards, sideboard, commander; cards may also be the upstream section map). Imports are hashed into provenance.jsonl.</p>\
<div class=\"field\"><label for=\"importFile\">Load JSON file into the box below</label><input type=\"file\" id=\"importFile\" accept=\".json,application/json\"></div>\
<label for=\"importJson\">Deck JSON payload</label>\
<textarea id=\"importJson\" rows=\"8\" cols=\"80\" placeholder=\"[{{&quot;name&quot;: ...}}]\"></textarea>\
<button type=\"button\" id=\"importBtn\">Import into local DB</button>\
<pre id=\"opResult\" aria-live=\"polite\"></pre></section>",
            list["count"].as_i64().unwrap_or(0),
            list["total"].as_i64().unwrap_or(0),
            groups.len(),
        );
        Ok(page_shell(
            "P34 magic-preconstructed-decks local port — precons",
            "browse",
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
        let deck = app.find_deck(&selector)?;
        let total = deck.main_count + deck.sideboard_count + deck.commander_count;
        let main_section = format!(
            "<h3>Main deck <span class=\"muted\">({} cards, {} entries)</span></h3>{}",
            deck.main_count,
            deck.cards.len(),
            card_table(&deck.cards, &deck.set_code, "Main deck cards")
        );
        let sideboard_section = if deck.sideboard.is_empty() {
            String::new()
        } else {
            format!(
                "<h3>Sideboard <span class=\"muted\">({} cards, {} entries)</span></h3>{}",
                deck.sideboard_count,
                deck.sideboard.len(),
                card_table(&deck.sideboard, &deck.set_code, "Sideboard cards")
            )
        };
        let commander_section = if deck.commander.is_empty() {
            String::new()
        } else {
            format!(
                "<h3>Commander <span class=\"muted\">({} cards, {} entries)</span></h3>{}",
                deck.commander_count,
                deck.commander.len(),
                card_table(&deck.commander, &deck.set_code, "Commander cards")
            )
        };
        let mut extra_section = String::new();
        for (section_name, cards) in &deck.extra_sections {
            if cards.is_empty() {
                continue;
            }
            let copies: i64 = cards
                .iter()
                .map(|c| c["count"].as_i64().unwrap_or(0))
                .sum();
            extra_section.push_str(&format!(
                "<h3>{} <span class=\"muted\">({} cards, {} entries)</span></h3>{}",
                escape_html(section_name),
                copies,
                cards.len(),
                card_table(cards, &deck.set_code, &format!("{section_name} cards"))
            ));
        }
        let mut meta_rows = String::new();
        let mut push_meta = |label: &str, value: String| {
            meta_rows.push_str(&format!("<div><dt>{label}</dt><dd>{value}</dd></div>"));
        };
        push_meta("Type", escape_html(&deck.type_));
        push_meta(
            "Set",
            format!(
                "<a href=\"/?set={}\">{} ({})</a>",
                escape_html(&deck.set_code),
                escape_html(&deck.set_name),
                escape_html(&deck.set_code_upper)
            ),
        );
        push_meta("Release", escape_html(&deck.release_date));
        push_meta(
            "Format",
            escape_html(deck.format.as_deref().unwrap_or("—")),
        );
        push_meta(
            "Category",
            escape_html(deck.category.as_deref().unwrap_or("—")),
        );
        push_meta(
            "Cards",
            format!(
                "{total} total ({} main, {} sideboard, {} commander)",
                deck.main_count, deck.sideboard_count, deck.commander_count
            ),
        );
        push_meta(
            "Decklist path",
            format!("<code>{}</code>", escape_html(&deck.txt_path())),
        );
        push_meta("Origin", escape_html(&deck.origin));
        if let Some(src) = deck.source_url.as_deref().filter(|s| !s.trim().is_empty()) {
            push_meta("Source", format!("<code>{}</code>", escape_html(src)));
        }
        let body = format!(
            "<p class=\"breadcrumb\"><a href=\"/\">← Back to precon decks</a></p>\
<div class=\"deck-head\"><div><h2>{}</h2>\
<p class=\"deck-headline\">{} — {} — {} deck — {}</p></div>\
<div class=\"actions\"><a class=\"button\" href=\"/api/decks/{}/txt\">Download decklist .txt</a>\
<a class=\"button secondary\" href=\"/api/decks/{}/json\">Download JSON</a></div></div>\
<dl class=\"meta-grid\">{meta_rows}</dl>\
<p class=\"muted\">API: <a href=\"/api/decks/{}\">detail JSON</a> · <a href=\"/pool?deck={}\">card pool entries for this deck</a></p>\
{main_section}{sideboard_section}{commander_section}{extra_section}",
            escape_html(&deck.name),
            escape_html(&deck.set_name),
            escape_html(&deck.type_),
            escape_html(
                deck.format
                    .as_deref()
                    .map(|f| {
                        let mut chars = f.chars();
                        match chars.next() {
                            Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                            None => String::new(),
                        }
                    })
                    .unwrap_or_else(|| "—".to_string())
                    .as_str()
            ),
            escape_html(&deck.release_date),
            deck.id,
            deck.id,
            deck.id,
            deck.id,
        );
        Ok(page_shell(
            &format!(
                "{} — P34 magic-preconstructed-decks local port",
                escape_html(&deck.name)
            ),
            "browse",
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
        let pool = app.pool(
            query.get("q").map(String::as_str),
            query.get("deck").map(String::as_str),
            query.get("board").map(String::as_str),
            Some(limit),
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
        let deck_index = app.list_decks(&ListQuery {
            q: None,
            type_: None,
            set: None,
            format: None,
            category: None,
            limit: Some(500),
            offset: Some(0),
        })?;
        let deck_options = deck_index["decks"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .map(|d| {
                format!(
                    "<option value=\"{}\"></option>",
                    escape_html(d["name"].as_str().unwrap_or(""))
                )
            })
            .collect::<String>();
        let mut rows = String::new();
        for card in pool["cards"].as_array().cloned().unwrap_or_default() {
            let deck_id = card["deck_id"].as_i64().unwrap_or(0);
            let badges = if card["annotated"].as_bool().unwrap_or(false) {
                "<span class=\"badge cross-set\">annotated</span>"
            } else {
                ""
            };
            rows.push_str(&format!(
                "<tr><td data-label=\"Deck\"><a href=\"/decks/{deck_id}\">{}</a></td>\
<td data-label=\"Board\">{}</td><td data-label=\"Count\">{}</td>\
<td data-label=\"Card\">{} {}</td><td data-label=\"Set\">{}</td>\
<td data-label=\"Number\">{}</td><td data-label=\"Annotated\">{}</td></tr>",
                escape_html(card["deck_name"].as_str().unwrap_or("")),
                escape_html(card["board"].as_str().unwrap_or("")),
                card["count"],
                escape_html(card["name"].as_str().unwrap_or("")),
                badges,
                escape_html(card["set_code"].as_str().unwrap_or("")),
                escape_html(card["number"].as_str().unwrap_or("")),
                if card["annotated"].as_bool().unwrap_or(false) { "yes" } else { "no" },
            ));
        }
        let body = format!(
            "<h2>Precon-only card pool</h2>\
<p class=\"muted\">Only cards present in this local precon dataset are indexed; no external/network cards are added. Showing {} of {} entries.</p>\
<form method=\"get\" action=\"/pool\" class=\"filters\">\
<div><label for=\"q\">Card name</label><input id=\"q\" name=\"q\" value=\"{q_val}\" placeholder=\"Plains\"></div>\
<div><label for=\"deck\">Deck</label><input id=\"deck\" name=\"deck\" value=\"{deck_val}\" placeholder=\"Hare Raising\" list=\"deckList\"></div>\
<datalist id=\"deckList\">{deck_options}</datalist>\
<div><label for=\"board\">Board</label><select id=\"board\" name=\"board\">{opts}</select></div>\
<button type=\"submit\">Filter pool</button><a class=\"clear-link\" href=\"/pool\">Clear filters</a></form>\
<table class=\"stack\"><caption class=\"sr-only\">Precon card pool entries</caption>\
<thead><tr><th scope=\"col\">Deck</th><th scope=\"col\">Board</th><th scope=\"col\">Count</th><th scope=\"col\">Card</th>\
<th scope=\"col\">Set</th><th scope=\"col\">Number</th><th scope=\"col\">Annotated</th></tr></thead>\
<tbody>{rows}</tbody></table>",
            pool["count"].as_i64().unwrap_or(0),
            pool["total"].as_i64().unwrap_or(0),
        );
        Ok(page_shell(
            "Precon card pool — P34 magic-preconstructed-decks local port",
            "pool",
            &body,
        ))
    })();
    match result {
        Ok(html) => (StatusCode::OK, Html(html)).into_response(),
        Err(err) => error_response(err),
    }
}

async fn ui_sets(State(state): State<Shared>) -> Response {
    let result = (|| -> Result<String> {
        let app = lock_app(&state)?;
        let sets = app.sets_list()?;
        let mut rows = String::new();
        for set in sets["sets"].as_array().cloned().unwrap_or_default() {
            let code = set["code"].as_str().unwrap_or("");
            rows.push_str(&format!(
                "<tr><td data-label=\"Code\"><a href=\"/?set={}\">{}</a> <span class=\"api-link\"><a href=\"/api/sets/{}\">API</a></span></td>\
<td data-label=\"Name\">{}</td><td data-label=\"Card entries\">{}</td><td data-label=\"Card copies\">{}</td>\
<td data-label=\"Cross-set annotations\">{}</td><td data-label=\"Symbol asset\">{}</td></tr>",
                escape_html(code),
                escape_html(code),
                escape_html(code),
                escape_html(set["name"].as_str().unwrap_or("")),
                set["cards"],
                set["card_copies"],
                set["annotations"],
                if set["symbol"]["available"].as_bool().unwrap_or(false) { "yes" } else { "no (not provided upstream)" },
            ));
        }
        let ann = app.annotations(None)?;
        let mut ann_rows = String::new();
        for a in ann["annotations"].as_array().cloned().unwrap_or_default() {
            let deck_id = a["deck_id"].as_i64().unwrap_or(0);
            let mut flags = Vec::new();
            if a["foil"].as_bool().unwrap_or(false) {
                flags.push("foil");
            }
            if a["etched"].as_bool().unwrap_or(false) {
                flags.push("etched");
            }
            if a["token"].as_bool().unwrap_or(false) {
                flags.push("token");
            }
            ann_rows.push_str(&format!(
                "<tr><td data-label=\"Card\">{}</td><td data-label=\"Set\">{}</td><td data-label=\"Number\">{}</td>\
<td data-label=\"Count\">{}</td><td data-label=\"Board\">{}</td>\
<td data-label=\"Deck\"><a href=\"/decks/{deck_id}\">{}</a></td><td data-label=\"Flags\">{}</td></tr>",
                escape_html(a["name"].as_str().unwrap_or("")),
                escape_html(a["set_code"].as_str().unwrap_or("")),
                escape_html(a["number"].as_str().unwrap_or("")),
                a["count"],
                escape_html(a["board"].as_str().unwrap_or("")),
                escape_html(a["deck_name"].as_str().unwrap_or("")),
                if flags.is_empty() { "—".to_string() } else { flags.join(", ") },
            ));
        }
        let note = sets["symbol_source"]["note"].as_str().unwrap_or("");
        let body = format!(
            "<h2>Sets &amp; card annotations</h2>\
<p class=\"muted\">{}</p>\
<table class=\"stack\"><caption class=\"sr-only\">Set catalog and annotation counts</caption>\
<thead><tr><th scope=\"col\">Code</th><th scope=\"col\">Name</th><th scope=\"col\">Card entries</th>\
<th scope=\"col\">Card copies</th><th scope=\"col\">Cross-set annotations</th><th scope=\"col\">Symbol asset</th></tr></thead>\
<tbody>{rows}</tbody></table>\
<h3>Cross-set annotations <span class=\"muted\">({} entries)</span></h3>\
<p class=\"muted\">Cards printed in a set other than the deck's own set, indexed from explicit decklist annotations.</p>\
<table class=\"stack\"><caption class=\"sr-only\">Cross-set card annotations</caption>\
<thead><tr><th scope=\"col\">Card</th><th scope=\"col\">Set</th><th scope=\"col\">Number</th><th scope=\"col\">Count</th>\
<th scope=\"col\">Board</th><th scope=\"col\">Deck</th><th scope=\"col\">Flags</th></tr></thead>\
<tbody>{ann_rows}</tbody></table>",
            escape_html(note),
            ann["total"].as_i64().unwrap_or(0),
        );
        Ok(page_shell(
            "Sets & annotations — P34 magic-preconstructed-decks local port",
            "sets",
            &body,
        ))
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
            "<h2>Page not found</h2><p>No route for <code>{}</code>.</p><p><a href=\"/\">Back to precon decks</a></p>",
            escape_html(path)
        );
        (
            StatusCode::NOT_FOUND,
            Html(page_shell("404 not found — P34 magic-preconstructed-decks local port", "", &body)),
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
        .route("/api/annotations", get(api_annotations))
        .route("/api/decks", get(api_decks))
        .route("/api/decks/{selector}", get(api_deck))
        .route("/api/decks/{selector}/json", get(api_deck_json))
        .route("/api/decks/{selector}/txt", get(api_deck_txt))
        .route("/api/pool", get(api_pool))
        .route("/api/export", get(api_export))
        .route("/api/import", post(api_import))
        .route("/api/parse-decklist", post(api_parse_decklist))
        .route(
            "/api/validate/card-names",
            get(api_validate_card_names).post(api_validate_card_names),
        )
        .route(
            "/api/validate/metadata",
            get(api_validate_metadata).post(api_validate_metadata),
        )
        .route(
            "/api/build-jsons",
            get(api_get_build_jsons).post(api_post_build_jsons),
        )
        .route("/", get(ui_index))
        .route("/decks", get(ui_index))
        .route("/decks/{selector}", get(ui_deck))
        .route("/pool", get(ui_pool))
        .route("/sets", get(ui_sets))
        .route("/assets/{*path}", get(static_asset))
        .fallback(fallback)
        .with_state(state)
}

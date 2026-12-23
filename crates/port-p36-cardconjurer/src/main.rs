//! P36 — cardconjurer parity port binary (headless CLI + HTTP API + embedded UI).

use anyhow::{anyhow, bail, Context, Result};
use axum::body::Bytes;
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, StatusCode, Uri};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Parser as ClapParser, Subcommand};
use port_core::{health_payload, resolve_data_dir, sha256_hex};
use port_p36_cardconjurer::render::{
    font_glyph_count, font_preview_svg, sample_art_png_data_url, sample_art_svg_data_url,
};
use port_p36_cardconjurer::store::{App, CardQuery, CardRecord};
use port_p36_cardconjurer::{
    fixture_fonts, mana_symbol_catalog, mana_symbol_svg, parse_mana_cost,
    CardSpec, FontAsset, PortError, PortResult, Template, PORT_ID,
};
use rust_embed::RustEmbed;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

type Shared = Arc<Mutex<App>>;

#[derive(RustEmbed)]
#[folder = "assets/"]
struct OwnAssets;

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

#[derive(ClapParser)]
#[command(
    name = "port-p36-cardconjurer",
    version,
    about = "Local clean-room cardconjurer parity port (custom card renderer, templates, SVG/PNG/PDF export, sheet layout, UI)"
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
        #[arg(long, default_value = "127.0.0.1:18136")]
        addr: String,
    },
    Status,
    Cards {
        #[arg(long)]
        q: Option<String>,
        #[arg(long)]
        frame: Option<String>,
        #[arg(long)]
        style: Option<String>,
        #[arg(long)]
        border: Option<String>,
        #[arg(long)]
        template: Option<String>,
        #[arg(long)]
        font: Option<String>,
        #[arg(long)]
        limit: Option<i64>,
        #[arg(long)]
        offset: Option<i64>,
    },
    Card {
        selector: String,
    },
    Create {
        file: PathBuf,
    },
    Update {
        selector: String,
        file: PathBuf,
    },
    Delete {
        selector: String,
    },
    Templates,
    Template {
        id: String,
    },
    CreateTemplate {
        file: PathBuf,
    },
    UpdateTemplate {
        id: String,
        file: PathBuf,
    },
    DeleteTemplate {
        id: String,
    },
    Fonts,
    Font {
        id: String,
    },
    Symbols,
    SymbolSvg {
        symbol: String,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    Render {
        #[arg(long)]
        id: Option<String>,
        #[arg(long)]
        file: Option<PathBuf>,
        #[arg(long, default_value = "png")]
        format: String,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        template: Option<String>,
        #[arg(long)]
        font: Option<String>,
    },
    Sheet {
        #[arg(long)]
        ids: Option<String>,
        #[arg(long)]
        file: Option<PathBuf>,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        template: Option<String>,
        #[arg(long)]
        font: Option<String>,
    },
    Import {
        file: PathBuf,
        #[arg(long)]
        source: Option<String>,
    },
    Export {
        file: PathBuf,
    },
    Provenance,
    SampleArt,
    SampleArtSvg,
}

fn pe(e: PortError) -> anyhow::Error {
    anyhow!("{e}")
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
    if path.as_os_str() == "-" {
        use std::io::Read;
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s)?;
        Ok(s)
    } else {
        fs::read_to_string(path).with_context(|| format!("read {}", path.display()))
    }
}

fn write_bytes(path: &Path, bytes: &[u8]) -> Result<()> {
    if path.as_os_str() == "-" {
        std::io::stdout().write_all(bytes)?;
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(path, bytes).with_context(|| format!("write {}", path.display()))
}

fn parse_spec_text(raw: &str) -> Result<CardSpec> {
    let value: Value =
        serde_json::from_str(raw.trim()).map_err(|e| anyhow!("bad_request: invalid JSON: {e}"))?;
    let spec_value = if let Some(obj) = value.as_object() {
        if let Some(spec) = obj.get("spec") {
            spec.clone()
        } else if obj.get("cards").is_some() || obj.get("schema").is_some() {
            bail!("bad_request: expected a card spec, not an import payload");
        } else {
            value.clone()
        }
    } else {
        bail!("bad_request: expected a card spec object");
    };
    let spec: CardSpec = serde_json::from_value(spec_value)
        .map_err(|e| anyhow!("bad_request: card spec: {e}"))?;
    spec.validate().map_err(pe)?;
    Ok(spec)
}

fn parse_template_text(raw: &str) -> Result<Template> {
    let value: Value =
        serde_json::from_str(raw.trim()).map_err(|e| anyhow!("bad_request: invalid JSON: {e}"))?;
    let tpl_value = if let Some(obj) = value.as_object() {
        if let Some(t) = obj.get("template") {
            t.clone()
        } else {
            value.clone()
        }
    } else {
        value.clone()
    };
    let tpl: Template = serde_json::from_value(tpl_value)
        .map_err(|e| anyhow!("bad_request: template: {e}"))?;
    tpl.validate().map_err(pe)?;
    Ok(tpl)
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    let _ = cli.headless;
    let data_dir = resolve_data_dir(PORT_ID, cli.data_dir.as_deref())?;
    let mut app = App::open(&data_dir).map_err(pe)?;

    let mut did_global = false;
    if let Some(path) = &cli.import {
        let raw = read_text(path)?;
        let source = format!("cli:--import:{}", path.display());
        let summary = app.import_payload(&raw, &source).map_err(pe)?;
        print_json(&summary);
        did_global = true;
    }
    if let Some(path) = &cli.export {
        let doc = app.export_state().map_err(pe)?;
        let text = serde_json::to_string_pretty(&doc)?;
        if path.as_os_str() == "-" {
            print!("{text}");
        } else {
            write_bytes(path, text.as_bytes())?;
            print_json(&json!({
                "exported": true,
                "file": path.display().to_string(),
                "bytes": text.len(),
                "sha256": sha256_hex(text.as_bytes()),
                "cards": doc.get("card_count").and_then(|v| v.as_i64()).unwrap_or(0),
                "templates": doc.get("template_count").and_then(|v| v.as_i64()).unwrap_or(0)
            }));
        }
        did_global = true;
    }

    let Some(command) = cli.command else {
        if did_global {
            return Ok(());
        }
        print_json(&app.status_value().map_err(pe)?);
        return Ok(());
    };

    match command {
        Command::Serve { addr } => {
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(serve(addr, app))?;
            Ok(())
        }
        Command::Status => {
            print_json(&app.status_value().map_err(pe)?);
            Ok(())
        }
        Command::Cards {
            q,
            frame,
            style,
            border,
            template,
            font,
            limit,
            offset,
        } => {
            let query = CardQuery {
                q,
                frame,
                style,
                border,
                template,
                font,
                limit,
                offset,
            };
            print_json(&app.cards_value(&query).map_err(pe)?);
            Ok(())
        }
        Command::Card { selector } => {
            let rec = app
                .get_card(&selector)
                .map_err(pe)?
                .ok_or_else(|| anyhow!("not_found: no card `{selector}`"))?;
            print_json(&rec.to_json());
            Ok(())
        }
        Command::Create { file } => {
            let raw = read_text(&file)?;
            let spec = parse_spec_text(&raw)?;
            let rec = app.create_card(&spec).map_err(pe)?;
            print_json(&rec.to_json());
            Ok(())
        }
        Command::Update { selector, file } => {
            let raw = read_text(&file)?;
            let spec = parse_spec_text(&raw)?;
            let rec = app
                .update_card(&selector, &spec)
                .map_err(pe)?
                .ok_or_else(|| anyhow!("not_found: no card `{selector}`"))?;
            print_json(&rec.to_json());
            Ok(())
        }
        Command::Delete { selector } => {
            let deleted = app.delete_card(&selector).map_err(pe)?;
            if !deleted {
                bail!("not_found: no card `{selector}`");
            }
            print_json(&json!({"deleted": true, "selector": selector}));
            Ok(())
        }
        Command::Templates => {
            let templates = app.list_templates().map_err(pe)?;
            print_json(&json!({"count": templates.len(), "templates": templates}));
            Ok(())
        }
        Command::Template { id } => {
            let tpl = app
                .get_template(&id)
                .map_err(pe)?
                .ok_or_else(|| anyhow!("not_found: no template `{id}`"))?;
            print_json(&json!({"template": tpl}));
            Ok(())
        }
        Command::CreateTemplate { file } => {
            let raw = read_text(&file)?;
            let tpl = parse_template_text(&raw)?;
            let created = app.create_template(&tpl).map_err(pe)?;
            print_json(&json!({"template": created}));
            Ok(())
        }
        Command::UpdateTemplate { id, file } => {
            let raw = read_text(&file)?;
            let tpl = parse_template_text(&raw)?;
            let updated = app
                .update_template(&id, &tpl)
                .map_err(pe)?
                .ok_or_else(|| anyhow!("not_found: no template `{id}`"))?;
            print_json(&json!({"template": updated}));
            Ok(())
        }
        Command::DeleteTemplate { id } => {
            let deleted = app.delete_template(&id).map_err(pe)?;
            if !deleted {
                bail!("not_found: no template `{id}`");
            }
            print_json(&json!({"deleted": true, "id": id}));
            Ok(())
        }
        Command::Fonts => {
            let fonts = fixture_fonts().map_err(pe)?;
            let items: Vec<Value> = fonts
                .iter()
                .map(|f| {
                    json!({
                        "id": f.id,
                        "name": f.name,
                        "family": f.family,
                        "advance": f.advance,
                        "line_height": f.line_height,
                        "license": f.license,
                        "description": f.description,
                        "glyph_width": 8,
                        "glyph_height": 12,
                        "glyph_count": font_glyph_count(),
                        "preview_url": format!("/api/fonts/{}/preview.svg", f.id)
                    })
                })
                .collect();
            print_json(&json!({"count": items.len(), "fonts": items}));
            Ok(())
        }
        Command::Font { id } => {
            let font = fixture_fonts()
                .map_err(pe)?
                .into_iter()
                .find(|f| f.id == id)
                .ok_or_else(|| anyhow!("font_not_found: no font asset `{id}`"))?;
            print_json(&font_detail(&font));
            Ok(())
        }
        Command::Symbols => {
            let symbols = mana_symbol_catalog();
            print_json(&json!({"count": symbols.len(), "symbols": symbols}));
            Ok(())
        }
        Command::SymbolSvg { symbol, out } => {
            let svg = mana_symbol_svg(&symbol).map_err(pe)?;
            match out {
                Some(path) => {
                    write_bytes(&path, svg.as_bytes())?;
                    print_json(&json!({
                        "object": "symbol_svg",
                        "symbol": symbol,
                        "bytes": svg.len(),
                        "sha256": sha256_hex(svg.as_bytes()),
                        "out": path.display().to_string()
                    }));
                }
                None => print!("{svg}"),
            }
            Ok(())
        }
        Command::Render {
            id,
            file,
            format,
            out,
            template,
            font,
        } => {
            let (mime, bytes, meta) = match (id.as_deref(), file.as_deref()) {
                (Some(id), None) => {
                    let (rec, mime, bytes) = app
                        .render_card(id, &format, font.as_deref())
                        .map_err(pe)?;
                    (mime, bytes, json!({"card_id": rec.id, "slug": rec.slug, "format": format}))
                }
                (None, Some(file)) => {
                    let raw = read_text(file)?;
                    let spec = parse_spec_text(&raw)?;
                    let (mime, bytes) = app
                        .render_spec(&spec, &format, template.as_deref(), font.as_deref())
                        .map_err(pe)?;
                    (
                        mime,
                        bytes,
                        json!({"format": format, "spec_name": spec.name}),
                    )
                }
                _ => bail!("bad_query: provide exactly one of --id <selector> or --file <spec.json>"),
            };
            let _ = mime;
            let summary = json!({
                "object": "render",
                "format": format,
                "bytes": bytes.len(),
                "sha256": sha256_hex(&bytes),
                "width": if format == "png" || format == "pdf" { Some(745) } else { None },
                "height": if format == "png" || format == "pdf" { Some(1040) } else { None },
                "meta": meta
            });
            match out {
                Some(path) => {
                    if path.as_os_str() == "-" {
                        write_bytes(&path, &bytes)?;
                    } else {
                        write_bytes(&path, &bytes)?;
                        let mut v = summary;
                        v["out"] = json!(path.display().to_string());
                        print_json(&v);
                    }
                }
                None => {
                    if format == "svg" {
                        print!("{}", String::from_utf8_lossy(&bytes));
                    } else {
                        bail!("bad_query: --out is required for binary --format {format}");
                    }
                }
            }
            Ok(())
        }
        Command::Sheet {
            ids,
            file,
            out,
            template,
            font,
        } => {
            let (bytes, count) = match (ids.as_deref(), file.as_deref()) {
                (Some(ids), None) => {
                    let selectors: Vec<String> = ids
                        .split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                    let bytes = app
                        .sheet_pdf_for_ids(&selectors, template.as_deref(), font.as_deref())
                        .map_err(pe)?;
                    (bytes, selectors.len())
                }
                (None, Some(file)) => {
                    let raw = read_text(file)?;
                    let value: Value = serde_json::from_str(raw.trim())
                        .map_err(|e| anyhow!("bad_request: invalid JSON: {e}"))?;
                    let specs: Vec<CardSpec> = if let Some(arr) = value.as_array() {
                        serde_json::from_value(Value::Array(arr.clone()))
                            .map_err(|e| anyhow!("bad_request: specs: {e}"))?
                    } else if let Some(arr) = value.get("specs").and_then(|v| v.as_array()) {
                        serde_json::from_value(Value::Array(arr.clone()))
                            .map_err(|e| anyhow!("bad_request: specs: {e}"))?
                    } else {
                        bail!("bad_request: sheet file must be a card spec array or {{\"specs\":[...]}}");
                    };
                    let bytes = app
                        .sheet_pdf_for_specs(&specs, template.as_deref(), font.as_deref())
                        .map_err(pe)?;
                    (bytes, specs.len())
                }
                (None, None) => {
                    return Err(PortError::new(
                        "empty_sheet",
                        "provide --ids <a,b> or --file <specs.json>",
                    )
                    .into());
                }
                (Some(_), Some(_)) => {
                    bail!("bad_query: provide only one of --ids <a,b> or --file <specs.json>")
                }
            };
            write_bytes(&out, &bytes)?;
            print_json(&json!({
                "object": "sheet_pdf",
                "format": "pdf",
                "cards": count,
                "pages": port_p36_cardconjurer::pdf::page_count(count),
                "bytes": bytes.len(),
                "sha256": sha256_hex(&bytes),
                "out": out.display().to_string(),
                "slot_mm": [63, 88],
                "cards_per_page": port_p36_cardconjurer::pdf::CARDS_PER_PAGE
            }));
            Ok(())
        }
        Command::Import { file, source } => {
            let raw = read_text(&file)?;
            let src = source.unwrap_or_else(|| format!("cli:import:{}", file.display()));
            print_json(&app.import_payload(&raw, &src).map_err(pe)?);
            Ok(())
        }
        Command::Export { file } => {
            let doc = app.export_state().map_err(pe)?;
            let text = serde_json::to_string_pretty(&doc)?;
            if file.as_os_str() == "-" {
                print!("{text}");
            } else {
                write_bytes(&file, text.as_bytes())?;
                print_json(&json!({
                    "exported": true,
                    "file": file.display().to_string(),
                    "bytes": text.len(),
                    "sha256": sha256_hex(text.as_bytes()),
                    "cards": doc.get("card_count").and_then(|v| v.as_i64()).unwrap_or(0),
                    "templates": doc.get("template_count").and_then(|v| v.as_i64()).unwrap_or(0)
                }));
            }
            Ok(())
        }
        Command::Provenance => {
            print_json(&app.provenance_value().map_err(pe)?);
            Ok(())
        }
        Command::SampleArt => {
            print!("{}", sample_art_png_data_url());
            Ok(())
        }
        Command::SampleArtSvg => {
            print!("{}", sample_art_svg_data_url());
            Ok(())
        }
    }
}

// ---------------------------------------------------------------------------
// HTTP
// ---------------------------------------------------------------------------

fn lock_app(state: &Shared) -> PortResult<std::sync::MutexGuard<'_, App>> {
    state
        .lock()
        .map_err(|_| PortError::new("db_error", "app lock poisoned"))
}

fn api_error(err: PortError) -> Response {
    let status = match err.code.as_str() {
        "not_found" => StatusCode::NOT_FOUND,
        "template_exists" => StatusCode::CONFLICT,
        "db_error" | "io_error" | "pdf_failed" | "render_failed" => {
            StatusCode::INTERNAL_SERVER_ERROR
        }
        _ => StatusCode::BAD_REQUEST,
    };
    (
        status,
        Json(json!({"error": err.code, "message": err.message})),
    )
        .into_response()
}

fn bytes_response(mime: &str, bytes: Vec<u8>, sha_hex: &str) -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, mime.to_string()),
            (header::HeaderName::from_static("x-port-sha256"), sha_hex.to_string()),
        ],
        bytes,
    )
        .into_response()
}

fn json_result<T: serde::Serialize>(result: PortResult<T>) -> Response {
    match result {
        Ok(v) => Json(json!(v)).into_response(),
        Err(e) => api_error(e),
    }
}

fn parse_card_body(body: &Bytes) -> PortResult<CardSpec> {
    let text = std::str::from_utf8(body)
        .map_err(|_| PortError::new("bad_request", "body is not valid UTF-8"))?;
    if text.trim().is_empty() {
        return Err(PortError::new("bad_request", "empty body; expected a card spec"));
    }
    let value: Value = serde_json::from_str(text.trim())
        .map_err(|e| PortError::new("bad_request", format!("invalid JSON: {e}")))?;
    let spec_value = if let Some(obj) = value.as_object() {
        obj.get("spec").cloned().unwrap_or(value.clone())
    } else {
        value.clone()
    };
    let spec: CardSpec = serde_json::from_value(spec_value)
        .map_err(|e| PortError::new("bad_request", format!("card spec: {e}")))?;
    spec.validate()?;
    Ok(spec)
}

fn parse_template_body(body: &Bytes) -> PortResult<Template> {
    let text = std::str::from_utf8(body)
        .map_err(|_| PortError::new("bad_request", "body is not valid UTF-8"))?;
    let value: Value = serde_json::from_str(text.trim())
        .map_err(|e| PortError::new("bad_request", format!("invalid JSON: {e}")))?;
    let tpl_value = if let Some(obj) = value.as_object() {
        obj.get("template").cloned().unwrap_or(value.clone())
    } else {
        value.clone()
    };
    let tpl: Template = serde_json::from_value(tpl_value)
        .map_err(|e| PortError::new("bad_request", format!("template: {e}")))?;
    tpl.validate()?;
    Ok(tpl)
}

fn font_detail(f: &FontAsset) -> Value {
    json!({
        "font": f,
        "glyph_width": 8,
        "glyph_height": 12,
        "glyph_count": font_glyph_count(),
        "first_codepoint": 32,
        "last_codepoint": 126,
        "embedded": true,
        "preview_url": format!("/api/fonts/{}/preview.svg", f.id),
        "decode": "8x12 monospace bitmap, ASCII 32..126; DejaVu Sans Mono derived (Bitstream Vera license)"
    })
}

async fn healthz(State(state): State<Shared>) -> Response {
    let result = lock_app(&state).and_then(|app| {
        Ok((
            app.cards_count()?,
            app.templates_count()?,
            app.status_value()?,
        ))
    });
    match result {
        Ok((cards, templates, _status)) => {
            let body = health_payload(
                PORT_ID,
                json!({
                    "cards": cards,
                    "templates": templates,
                    "fonts": fixture_fonts().map(|f| f.len()).unwrap_or(0),
                    "ui": true,
                    "ui_assets": OwnAssets::iter().count(),
                    "headless": true
                }),
            );
            Json(body).into_response()
        }
        Err(e) => api_error(e),
    }
}

async fn api_status(State(state): State<Shared>) -> Response {
    let result = lock_app(&state).and_then(|app| app.status_value());
    json_result(result)
}

async fn api_cards_get(
    State(state): State<Shared>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let result = lock_app(&state).and_then(|app| {
        let parse_i64 = |key: &str| -> PortResult<Option<i64>> {
            match q.get(key) {
                Some(v) if !v.trim().is_empty() => v
                    .trim()
                    .parse::<i64>()
                    .map(Some)
                    .map_err(|_| PortError::new("bad_query", format!("{key} must be an integer"))),
                _ => Ok(None),
            }
        };
        let query = CardQuery {
            q: q.get("q").cloned(),
            frame: q.get("frame").cloned(),
            style: q.get("style").cloned(),
            border: q.get("border").cloned(),
            template: q.get("template").cloned(),
            font: q.get("font").cloned(),
            limit: parse_i64("limit")?,
            offset: parse_i64("offset")?,
        };
        app.cards_value(&query)
    });
    json_result(result)
}

async fn api_cards_post(State(state): State<Shared>, body: Bytes) -> Response {
    let result = (|| -> PortResult<Value> {
        let spec = parse_card_body(&body)?;
        let mut app = lock_app(&state)?;
        let rec = app.create_card(&spec)?;
        Ok(rec.to_json())
    })();
    match result {
        Ok(v) => (StatusCode::CREATED, Json(v)).into_response(),
        Err(e) => api_error(e),
    }
}

async fn api_card_get(
    State(state): State<Shared>,
    AxPath(selector): AxPath<String>,
) -> Response {
    let result = lock_app(&state).and_then(|app| {
        app.get_card(&selector)?
            .map(|rec| rec.to_json())
            .ok_or_else(|| PortError::new("not_found", format!("no card `{selector}`")))
    });
    json_result(result)
}

async fn api_card_put(
    State(state): State<Shared>,
    AxPath(selector): AxPath<String>,
    body: Bytes,
) -> Response {
    let result = (|| -> PortResult<Value> {
        let spec = parse_card_body(&body)?;
        let mut app = lock_app(&state)?;
        let rec = app
            .update_card(&selector, &spec)?
            .ok_or_else(|| PortError::new("not_found", format!("no card `{selector}`")))?;
        Ok(rec.to_json())
    })();
    json_result(result)
}

async fn api_card_delete(
    State(state): State<Shared>,
    AxPath(selector): AxPath<String>,
) -> Response {
    let result = lock_app(&state).and_then(|mut app| {
        if app.delete_card(&selector)? {
            Ok(json!({"deleted": true, "selector": selector}))
        } else {
            Err(PortError::new("not_found", format!("no card `{selector}`")))
        }
    });
    json_result(result)
}

async fn api_card_render(
    State(state): State<Shared>,
    AxPath(selector): AxPath<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let format = q.get("format").map(String::as_str).unwrap_or("png");
    let font = q.get("font").map(String::as_str);
    let result = lock_app(&state).and_then(|app| app.render_card(&selector, format, font));
    match result {
        Ok((_rec, mime, bytes)) => {
            let sha = sha256_hex(&bytes);
            bytes_response(&mime, bytes, &sha)
        }
        Err(e) => api_error(e),
    }
}

async fn api_render_post(
    State(state): State<Shared>,
    Query(q): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    let format = q.get("format").map(String::as_str).unwrap_or("png");
    let template = q.get("template").map(String::as_str);
    let font = q.get("font").map(String::as_str);
    let result = (|| -> PortResult<(String, Vec<u8>)> {
        let spec = parse_card_body(&body)?;
        let app = lock_app(&state)?;
        app.render_spec(&spec, format, template, font)
    })();
    match result {
        Ok((mime, bytes)) => {
            let sha = sha256_hex(&bytes);
            bytes_response(&mime, bytes, &sha)
        }
        Err(e) => api_error(e),
    }
}

async fn api_validate(State(_state): State<Shared>, body: Bytes) -> Response {
    let result = (|| -> PortResult<Value> {
        let spec = parse_card_body(&body)?;
        let syms = parse_mana_cost(&spec.mana_cost)?;
        Ok(json!({
            "ok": true,
            "name": spec.name,
            "frame": spec.frame,
            "frame_style": spec.frame_style,
            "border": spec.border,
            "rarity": spec.rarity,
            "cmc": spec.cmc(),
            "colors": spec.colors(),
            "mana_symbols": syms.iter().map(|s| s.symbol_id()).collect::<Vec<_>>(),
            "template": spec.template,
            "font": spec.font,
            "canvas": {"width": 745, "height": 1040},
            "art_upload": spec.art_data_url.as_ref().map(|u| port_p36_cardconjurer::data_url_mime(u)),
            "watermark_upload": spec.watermark_data_url.as_ref().map(|u| port_p36_cardconjurer::data_url_mime(u))
        }))
    })();
    json_result(result)
}

async fn api_mana_symbols() -> Response {
    let symbols = mana_symbol_catalog();
    Json(json!({"count": symbols.len(), "symbols": symbols})).into_response()
}

async fn api_mana_symbol(Query(q): Query<HashMap<String, String>>) -> Response {
    let Some(symbol) = q.get("symbol") else {
        return api_error(PortError::new("bad_query", "symbol query parameter is required"));
    };
    match mana_symbol_svg(symbol) {
        Ok(svg) => {
            let sha = sha256_hex(svg.as_bytes());
            bytes_response("image/svg+xml", svg.into_bytes(), &sha)
        }
        Err(e) => api_error(e),
    }
}

async fn api_templates_get(State(state): State<Shared>) -> Response {
    let result = lock_app(&state).and_then(|app| {
        let templates = app.list_templates()?;
        Ok(json!({"count": templates.len(), "templates": templates}))
    });
    json_result(result)
}

async fn api_templates_post(State(state): State<Shared>, body: Bytes) -> Response {
    let result = (|| -> PortResult<Value> {
        let tpl = parse_template_body(&body)?;
        let mut app = lock_app(&state)?;
        let created = app.create_template(&tpl)?;
        Ok(json!({"template": created}))
    })();
    match result {
        Ok(v) => (StatusCode::CREATED, Json(v)).into_response(),
        Err(e) => api_error(e),
    }
}

async fn api_template_get(
    State(state): State<Shared>,
    AxPath(id): AxPath<String>,
) -> Response {
    let result = lock_app(&state).and_then(|app| {
        app.get_template(&id)?
            .map(|t| json!({"template": t}))
            .ok_or_else(|| PortError::new("not_found", format!("no template `{id}`")))
    });
    json_result(result)
}

async fn api_template_put(
    State(state): State<Shared>,
    AxPath(id): AxPath<String>,
    body: Bytes,
) -> Response {
    let result = (|| -> PortResult<Value> {
        let tpl = parse_template_body(&body)?;
        let mut app = lock_app(&state)?;
        let updated = app
            .update_template(&id, &tpl)?
            .ok_or_else(|| PortError::new("not_found", format!("no template `{id}`")))?;
        Ok(json!({"template": updated}))
    })();
    json_result(result)
}

async fn api_template_delete(
    State(state): State<Shared>,
    AxPath(id): AxPath<String>,
) -> Response {
    let result = lock_app(&state).and_then(|mut app| {
        if app.delete_template(&id)? {
            Ok(json!({"deleted": true, "id": id}))
        } else {
            Err(PortError::new("not_found", format!("no template `{id}`")))
        }
    });
    json_result(result)
}

async fn api_template_preview(
    State(state): State<Shared>,
    AxPath(id): AxPath<String>,
    Query(q): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    let format = q.get("format").map(String::as_str).unwrap_or("svg");
    let result = (|| -> PortResult<(String, Vec<u8>)> {
        let app = lock_app(&state)?;
        let tpl = app
            .get_template(&id)?
            .ok_or_else(|| PortError::new("not_found", format!("no template `{id}`")))?;
        let spec = if body.iter().all(|b| b.is_ascii_whitespace()) {
            let mut s = CardSpec::default();
            s.name = "Template Preview".to_string();
            s.mana_cost = "{2}{U}".to_string();
            s.type_line = "Creature — Preview".to_string();
            s.rules_text = "A live preview rendered with this template layout.".to_string();
            s.power = Some("2".to_string());
            s.toughness = Some("2".to_string());
            s.frame = tpl.frame.clone().unwrap_or_else(|| "creature".to_string());
            s.frame_style = tpl.frame_style.clone();
            s.border = tpl.border.clone();
            s.rarity = "rare".to_string();
            s.set_code = "P36".to_string();
            s.collector_number = "001".to_string();
            s.artist = "Port Fixture".to_string();
            s
        } else {
            parse_card_body(&body)?
        };
        app.render_spec(&spec, format, Some(&id), q.get("font").map(String::as_str))
    })();
    match result {
        Ok((mime, bytes)) => {
            let sha = sha256_hex(&bytes);
            bytes_response(&mime, bytes, &sha)
        }
        Err(e) => api_error(e),
    }
}

async fn api_fonts() -> Response {
    match fixture_fonts() {
        Ok(fonts) => {
            let items: Vec<Value> = fonts.iter().map(font_detail).collect();
            Json(json!({"count": items.len(), "fonts": items})).into_response()
        }
        Err(e) => api_error(e),
    }
}

async fn api_font(AxPath(id): AxPath<String>) -> Response {
    match fixture_fonts() {
        Ok(fonts) => match fonts.into_iter().find(|f| f.id == id) {
            Some(f) => Json(font_detail(&f)).into_response(),
            None => api_error(PortError::new("font_not_found", format!("no font asset `{id}`"))),
        },
        Err(e) => api_error(e),
    }
}

async fn api_font_preview(AxPath(id): AxPath<String>) -> Response {
    match fixture_fonts() {
        Ok(fonts) => match fonts.into_iter().find(|f| f.id == id) {
            Some(f) => {
                let svg = font_preview_svg(&f);
                let sha = sha256_hex(svg.as_bytes());
                bytes_response("image/svg+xml", svg.into_bytes(), &sha)
            }
            None => api_error(PortError::new("font_not_found", format!("no font asset `{id}`"))),
        },
        Err(e) => api_error(e),
    }
}

async fn api_sheet_get(
    State(state): State<Shared>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let result = (|| -> PortResult<Vec<u8>> {
        let ids = q
            .get("ids")
            .map(|s| s.as_str())
            .unwrap_or("")
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>();
        if ids.is_empty() {
            return Err(PortError::new("bad_query", "ids query parameter is required"));
        }
        let app = lock_app(&state)?;
        app.sheet_pdf_for_ids(
            &ids,
            q.get("template").map(String::as_str),
            q.get("font").map(String::as_str),
        )
    })();
    match result {
        Ok(bytes) => {
            let sha = sha256_hex(&bytes);
            bytes_response("application/pdf", bytes, &sha)
        }
        Err(e) => api_error(e),
    }
}

async fn api_sheet_post(
    State(state): State<Shared>,
    Query(q): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    let result = (|| -> PortResult<Vec<u8>> {
        let text = std::str::from_utf8(&body)
            .map_err(|_| PortError::new("bad_request", "body is not valid UTF-8"))?;
        let value: Value = serde_json::from_str(text.trim())
            .map_err(|e| PortError::new("bad_request", format!("invalid JSON: {e}")))?;
        let app = lock_app(&state)?;
        let template = q.get("template").map(String::as_str);
        let font = q.get("font").map(String::as_str);
        if let Some(arr) = value.as_array() {
            let specs: Vec<CardSpec> = serde_json::from_value(Value::Array(arr.clone()))
                .map_err(|e| PortError::new("bad_request", format!("specs: {e}")))?;
            return app.sheet_pdf_for_specs(&specs, template, font);
        }
        if let Some(specs_val) = value.get("specs") {
            let specs: Vec<CardSpec> = serde_json::from_value(specs_val.clone())
                .map_err(|e| PortError::new("bad_request", format!("specs: {e}")))?;
            return app.sheet_pdf_for_specs(&specs, template, font);
        }
        if let Some(ids_val) = value.get("ids").and_then(|v| v.as_array()) {
            let ids: Vec<String> = ids_val
                .iter()
                .map(|v| match v {
                    Value::String(s) => s.clone(),
                    Value::Number(n) => n.to_string(),
                    _ => String::new(),
                })
                .filter(|s| !s.is_empty())
                .collect();
            if ids.is_empty() {
                return Err(PortError::new("bad_query", "ids array is empty"));
            }
            return app.sheet_pdf_for_ids(&ids, template, font);
        }
        Err(PortError::new(
            "bad_request",
            "sheet body must be a spec array, {specs:[...]} or {ids:[...]}",
        ))
    })();
    match result {
        Ok(bytes) => {
            let sha = sha256_hex(&bytes);
            bytes_response("application/pdf", bytes, &sha)
        }
        Err(e) => api_error(e),
    }
}

async fn api_export(State(state): State<Shared>) -> Response {
    let result = lock_app(&state).and_then(|app| app.export_state());
    json_result(result)
}

async fn api_import(
    State(state): State<Shared>,
    Query(q): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    let result = (|| -> PortResult<Value> {
        let raw = std::str::from_utf8(&body)
            .map_err(|_| PortError::new("bad_request", "body is not valid UTF-8"))?;
        let source = q
            .get("source")
            .cloned()
            .unwrap_or_else(|| "http:import".to_string());
        let mut app = lock_app(&state)?;
        app.import_payload(raw, &source)
    })();
    match result {
        Ok(v) => Json(v).into_response(),
        Err(e) => api_error(e),
    }
}

async fn api_provenance(State(state): State<Shared>) -> Response {
    let result = lock_app(&state).and_then(|app| app.provenance_value());
    json_result(result)
}

// ---------------------------------------------------------------------------
// Embedded UI
// ---------------------------------------------------------------------------

fn escape_html(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn page_shell(title: &str, active: &str, body: &str) -> String {
    let link = |href: &str, label: &str, key: &str| {
        format!(
            "<a href=\"{href}\"{}>{label}</a>",
            if active == key {
                " aria-current=\"page\""
            } else {
                ""
            }
        )
    };
    let nav = [
        link("/", "Home", "home"),
        link("/creator", "Creator", "creator"),
        link("/cards", "Cards", "cards"),
        link("/templates", "Templates", "templates"),
        link("/sheet", "Card sheet", "sheet"),
        link("/fonts", "Fonts &amp; mana", "fonts"),
        link("/about", "About", "about"),
    ]
    .join(" ");
    let footer = "<footer class=\"site-footer\">\
<div><p class=\"footer-title\">Card Conjurer</p>\
<p>P36 clean-room local port: custom card editor, layout templates, print sheets and embedded font/mana assets in one Rust single binary.</p></div>\
<div><p class=\"footer-title\">Explore</p><a href=\"/creator\">Creator</a><a href=\"/cards\">Cards</a><a href=\"/templates\">Templates</a><a href=\"/sheet\">Card sheet</a><a href=\"/fonts\">Fonts &amp; mana</a><a href=\"/about\">About</a></div>\
<div><p class=\"footer-title\">Local API</p><a href=\"/api/status\">Status API</a><a href=\"/api/cards\">Cards API</a><a href=\"/api/templates\">Templates API</a><a href=\"/api/provenance\">Provenance</a><p>Embedded SQLite &middot; offline fixtures &middot; no runtime CDN.</p></div>\
</footer>";
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
<title>{} — P36 cardconjurer</title><link rel=\"stylesheet\" href=\"/assets/app.css\"></head>\
<body><header class=\"site-header\"><div class=\"brand\"><span class=\"brand-mark\" aria-hidden=\"true\">CC</span>\
<h1>Card Conjurer <span class=\"brand-sub\">P36 cardconjurer local port</span></h1></div>\
<nav aria-label=\"Primary\">{nav}</nav></header>\
<main>{body}</main>{footer}<script src=\"/assets/app.js\"></script></body></html>",
        escape_html(title)
    )
}

fn options_html(values: &[&str], selected: &str) -> String {
    values
        .iter()
        .map(|v| {
            format!(
                "<option value=\"{v}\"{}>{v}</option>",
                if *v == selected { " selected" } else { "" }
            )
        })
        .collect::<Vec<_>>()
        .join("")
}

fn card_editor_html(
    rec: Option<&CardRecord>,
    templates: &[Template],
    fonts: &[FontAsset],
    show_hero: bool,
) -> String {
    let spec = rec.map(|r| r.spec.clone()).unwrap_or_default();
    let card_id = rec.map(|r| r.id.to_string()).unwrap_or_default();
    let frames = [
        "creature",
        "instant",
        "sorcery",
        "enchantment",
        "artifact",
        "planeswalker",
        "land",
        "battle",
        "dfc",
        "token",
        "saga",
    ];
    let rarities = ["common", "uncommon", "rare", "mythic"];
    let styles = ["classic", "modern"];
    let borders = ["black", "white", "silver", "gold", "borderless"];
    let template_opts: String = templates
        .iter()
        .map(|t| {
            let sel = spec.template.as_deref() == Some(t.id.as_str());
            format!(
                "<option value=\"{}\"{}>{}{}</option>",
                escape_html(&t.id),
                if sel { " selected" } else { "" },
                escape_html(&t.name),
                if t.built_in { "" } else { " (custom)" }
            )
        })
        .collect();
    let font_opts: String = fonts
        .iter()
        .map(|f| {
            let sel = spec.font.as_deref() == Some(f.id.as_str())
                || (spec.font.is_none() && f.id == "port-sans");
            format!(
                "<option value=\"{}\"{}>{}</option>",
                escape_html(&f.id),
                if sel { " selected" } else { "" },
                escape_html(&f.name)
            )
        })
        .collect();
    let heading = match rec {
        Some(r) => format!("Edit card: {}", escape_html(&r.name)),
        None => "New custom card".to_string(),
    };
    let back = spec.back.as_ref();
    let back_name = back.map(|b| b.name.as_str()).unwrap_or("");
    let back_type = back.map(|b| b.type_line.as_str()).unwrap_or("");
    let back_rules = back.map(|b| b.rules_text.as_str()).unwrap_or("");
    let back_power = back.and_then(|b| b.power.as_deref()).unwrap_or("");
    let back_toughness = back.and_then(|b| b.toughness.as_deref()).unwrap_or("");
    let title = rec.map(|r| r.name.clone()).unwrap_or_else(|| "New card".to_string());

    let mut body = String::new();
    if show_hero && rec.is_none() {
        body.push_str(
            "<section class=\"hero\" aria-labelledby=\"heroHeading\"><div>\
<p class=\"eyebrow\">Clean-room card studio</p>\
<h2 id=\"heroHeading\">Design, preview and export custom cards</h2>\
<p>Compose frames, mana costs, rules text, artwork and watermarks, then render SVG, PNG or print-ready PDF sheets — all inside one local binary.</p>\
<a class=\"hero-cta\" href=\"#cardForm\">Start creating</a></div>\
<a class=\"hero-art\" href=\"/cards/1\" aria-label=\"Open an example rendered fixture card\">\
<img src=\"/api/cards/1/render?format=svg\" alt=\"Example rendered fixture card\"></a></section>",
        );
    }
    body.push_str(&format!("<h2>{heading}</h2>"));
    body.push_str(&format!(
        "<p class=\"muted\">Canvas 745×1040 · clean-room procedural frames · <a href=\"/api/status\">status</a> · <a href=\"/templates\">templates</a></p>"
    ));
    body.push_str("<div class=\"workspace\">");
    body.push_str(&format!(
        "<form id=\"cardForm\" data-card-id=\"{card_id}\" data-card-slug=\"{}\" class=\"editor\">",
        escape_html(rec.map(|r| r.slug.as_str()).unwrap_or(""))
    ));
    body.push_str("<div class=\"panel\"><h3>Text &amp; identity</h3>");
    body.push_str(&format!(
        "<div><label for=\"name\">Card name</label><input id=\"name\" name=\"name\" value=\"{}\" required></div>",
        escape_html(&spec.name)
    ));
    body.push_str(&format!(
        "<div><label for=\"manaCost\">Mana cost (brace form)</label><input id=\"manaCost\" name=\"mana_cost\" value=\"{}\" placeholder=\"{{2}}{{W/U}}{{W/P}}{{X}}{{E}}\"></div>",
        escape_html(&spec.mana_cost)
    ));
    body.push_str(&format!(
        "<div><label for=\"typeLine\">Type line</label><input id=\"typeLine\" name=\"type_line\" value=\"{}\" required></div>",
        escape_html(&spec.type_line)
    ));
    body.push_str(&format!(
        "<div><label for=\"rulesText\">Rules text</label><textarea id=\"rulesText\" name=\"rules_text\" rows=\"6\" cols=\"60\">{}</textarea></div>",
        escape_html(&spec.rules_text)
    ));
    body.push_str(&format!(
        "<div><label for=\"power\">Power</label><input id=\"power\" name=\"power\" value=\"{}\"></div>",
        escape_html(spec.power.as_deref().unwrap_or(""))
    ));
    body.push_str(&format!(
        "<div><label for=\"toughness\">Toughness</label><input id=\"toughness\" name=\"toughness\" value=\"{}\"></div>",
        escape_html(spec.toughness.as_deref().unwrap_or(""))
    ));
    body.push_str(&format!(
        "<div><label for=\"loyalty\">Loyalty</label><input id=\"loyalty\" name=\"loyalty\" value=\"{}\"></div>",
        escape_html(spec.loyalty.as_deref().unwrap_or(""))
    ));
    body.push_str(&format!(
        "<div><label for=\"defense\">Defense</label><input id=\"defense\" name=\"defense\" value=\"{}\"></div>",
        escape_html(spec.defense.as_deref().unwrap_or(""))
    ));
    body.push_str(&format!(
        "<div><label for=\"rarity\">Rarity</label><select id=\"rarity\" name=\"rarity\">{}</select></div>",
        options_html(&rarities, &spec.rarity)
    ));
    body.push_str(&format!(
        "<div><label for=\"setCode\">Set code</label><input id=\"setCode\" name=\"set_code\" value=\"{}\"></div>",
        escape_html(&spec.set_code)
    ));
    body.push_str(&format!(
        "<div><label for=\"collectorNumber\">Collector number</label><input id=\"collectorNumber\" name=\"collector_number\" value=\"{}\"></div>",
        escape_html(&spec.collector_number)
    ));
    body.push_str(&format!(
        "<div><label for=\"artist\">Artist</label><input id=\"artist\" name=\"artist\" value=\"{}\"></div>",
        escape_html(&spec.artist)
    ));
    body.push_str(&format!(
        "<div><label for=\"setSymbol\">Set symbol badge text</label><input id=\"setSymbol\" name=\"set_symbol\" value=\"{}\"></div>",
        escape_html(spec.set_symbol.as_deref().unwrap_or(""))
    ));
    body.push_str("</div>");

    body.push_str("<div class=\"panel\"><h3>Frame, template &amp; font</h3>");
    body.push_str(&format!(
        "<div><label for=\"frame\">Frame</label><select id=\"frame\" name=\"frame\">{}</select></div>",
        options_html(&frames, &spec.frame)
    ));
    body.push_str(&format!(
        "<div><label for=\"frameStyle\">Frame style</label><select id=\"frameStyle\" name=\"frame_style\">{}</select></div>",
        options_html(&styles, &spec.frame_style)
    ));
    body.push_str(&format!(
        "<div><label for=\"border\">Border</label><select id=\"border\" name=\"border\">{}</select></div>",
        options_html(&borders, &spec.border)
    ));
    body.push_str(&format!(
        "<div><label for=\"template\">Layout template</label><select id=\"template\" name=\"template\"><option value=\"\">(default by frame/style)</option>{template_opts}</select></div>"
    ));
    body.push_str(&format!(
        "<div><label for=\"font\">Font asset</label><select id=\"font\" name=\"font\"><option value=\"\">(default port-sans)</option>{font_opts}</select></div>"
    ));
    body.push_str("</div>");

    body.push_str("<div class=\"panel\"><h3>Art &amp; watermark upload</h3>");
    body.push_str(&format!(
        "<div><label for=\"watermark\">Text watermark</label><input id=\"watermark\" name=\"watermark\" value=\"{}\"></div>",
        escape_html(spec.watermark.as_deref().unwrap_or(""))
    ));
    body.push_str(&format!(
        "<div><label for=\"artColor\">Procedural art colour</label><input id=\"artColor\" name=\"art_color\" value=\"{}\" placeholder=\"#4a6a9a\"></div>",
        escape_html(spec.art_color.as_deref().unwrap_or(""))
    ));
    body.push_str(&format!(
        "<div><label for=\"artSeed\">Art seed</label><input id=\"artSeed\" name=\"art_seed\" value=\"{}\" inputmode=\"numeric\"></div>",
        spec.art_seed.map(|s| s.to_string()).unwrap_or_default()
    ));
    body.push_str(
        "<div><label for=\"artFile\">Artwork upload (PNG or SVG)</label><input id=\"artFile\" type=\"file\" accept=\"image/png,image/svg+xml\"></div>",
    );
    body.push_str(&format!(
        "<input type=\"hidden\" id=\"artDataUrl\" value=\"{}\">",
        escape_html(spec.art_data_url.as_deref().unwrap_or(""))
    ));
    body.push_str(&format!(
        "<div><label for=\"artX\">Art placement X (0..1)</label><input id=\"artX\" name=\"art_x\" value=\"{}\"></div>",
        spec.art_placement.x
    ));
    body.push_str(&format!(
        "<div><label for=\"artY\">Art placement Y (0..1)</label><input id=\"artY\" name=\"art_y\" value=\"{}\"></div>",
        spec.art_placement.y
    ));
    body.push_str(&format!(
        "<div><label for=\"artScale\">Art placement scale</label><input id=\"artScale\" name=\"art_scale\" value=\"{}\"></div>",
        spec.art_placement.scale
    ));
    body.push_str(
        "<div><label for=\"watermarkFile\">Watermark image upload (PNG or SVG)</label><input id=\"watermarkFile\" type=\"file\" accept=\"image/png,image/svg+xml\"></div>",
    );
    body.push_str(&format!(
        "<input type=\"hidden\" id=\"wmDataUrl\" value=\"{}\">",
        escape_html(spec.watermark_data_url.as_deref().unwrap_or(""))
    ));
    body.push_str(&format!(
        "<div><label for=\"wmX\">Watermark placement X</label><input id=\"wmX\" name=\"wm_x\" value=\"{}\"></div>",
        spec.watermark_placement.x
    ));
    body.push_str(&format!(
        "<div><label for=\"wmY\">Watermark placement Y</label><input id=\"wmY\" name=\"wm_y\" value=\"{}\"></div>",
        spec.watermark_placement.y
    ));
    body.push_str(&format!(
        "<div><label for=\"wmScale\">Watermark placement scale</label><input id=\"wmScale\" name=\"wm_scale\" value=\"{}\"></div>",
        spec.watermark_placement.scale
    ));
    body.push_str("</div>");

    body.push_str("<div class=\"panel\"><h3>Double-faced back / token</h3>");
    body.push_str(&format!(
        "<div><label for=\"backName\">Back name</label><input id=\"backName\" name=\"back_name\" value=\"{}\"></div>",
        escape_html(back_name)
    ));
    body.push_str(&format!(
        "<div><label for=\"backTypeLine\">Back type line</label><input id=\"backTypeLine\" name=\"back_type_line\" value=\"{}\"></div>",
        escape_html(back_type)
    ));
    body.push_str(&format!(
        "<div><label for=\"backRules\">Back rules text</label><textarea id=\"backRules\" name=\"back_rules_text\" rows=\"3\" cols=\"50\">{}</textarea></div>",
        escape_html(back_rules)
    ));
    body.push_str(&format!(
        "<div><label for=\"backPower\">Back power</label><input id=\"backPower\" name=\"back_power\" value=\"{}\"></div>",
        escape_html(back_power)
    ));
    body.push_str(&format!(
        "<div><label for=\"backToughness\">Back toughness</label><input id=\"backToughness\" name=\"back_toughness\" value=\"{}\"></div>",
        escape_html(back_toughness)
    ));
    body.push_str(&format!(
        "<div><label for=\"tokenOf\">Token copy of</label><input id=\"tokenOf\" name=\"token_of\" value=\"{}\"></div>",
        escape_html(spec.token_of.as_deref().unwrap_or(""))
    ));
    body.push_str("</div>");

    body.push_str("<div class=\"panel\"><h3>Options</h3>");
    for (id, label, checked) in [
        ("foil", "Foil overlay", spec.foil),
        ("nyx", "Nyx border glow", spec.nyx),
        ("miracle", "Miracle banner", spec.miracle),
        ("rareStamp", "Rarity stamp", spec.rare_stamp),
    ] {
        body.push_str(&format!(
            "<div class=\"check\"><input id=\"{id}\" type=\"checkbox\" name=\"{id}\"{}><label for=\"{id}\">{label}</label></div>",
            if checked { " checked" } else { "" }
        ));
    }
    body.push_str("</div>");

    let link_hidden = if rec.is_some() { "" } else { " hidden" };
    let delete_disabled = if rec.is_some() { "" } else { " disabled" };
    body.push_str(&format!(
        "<div class=\"actions\"><button type=\"submit\" id=\"saveBtn\">Save card</button> \
<button type=\"button\" id=\"previewBtn\">Render preview</button> \
<button type=\"button\" id=\"deleteBtn\"{delete_disabled}>Delete card</button> \
<a id=\"svgLink\" target=\"_blank\" rel=\"noopener\"{link_hidden}>SVG</a> \
<a id=\"pngLink\" target=\"_blank\" rel=\"noopener\"{link_hidden}>PNG</a> \
<a id=\"pdfLink\" target=\"_blank\" rel=\"noopener\"{link_hidden}>PDF</a></div>",
    ));
    body.push_str("</form>");
    body.push_str("<section class=\"preview\" aria-labelledby=\"previewHeading\"><div class=\"preview-head\"><h3 id=\"previewHeading\">Preview</h3><span class=\"preview-badge\">745×1040</span></div><p class=\"preview-note\">Live preview updates after edits. Press Render preview or save the card.</p><p class=\"preview-status\" id=\"previewStatus\" aria-live=\"polite\"></p><div class=\"preview-stage\"><div id=\"previewBox\" aria-live=\"polite\"><p class=\"muted\" id=\"previewHint\">Press Render preview or save the card.</p></div></div></section></div>");
    body.push_str("<pre id=\"saveResult\" aria-live=\"polite\"></pre>");
    if let Some(r) = rec {
        body.push_str(&format!(
            "<p><a href=\"/cards/{}\">Card detail page</a> · slug <code>{}</code></p>",
            r.id,
            escape_html(&r.slug)
        ));
    }
    let _ = back;
    let _ = title;
    let active = if rec.is_some() {
        "cards"
    } else if show_hero {
        "home"
    } else {
        "creator"
    };
    page_shell(&heading, active, &body)
}

async fn ui_editor(
    State(state): State<Shared>,
    uri: Uri,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let result = (|| -> PortResult<String> {
        let app = lock_app(&state)?;
        let templates = app.list_templates()?;
        let fonts = fixture_fonts()?;
        if let Some(sel) = q.get("card") {
            let rec = app
                .get_card(sel)?
                .ok_or_else(|| PortError::new("not_found", format!("no card `{sel}`")))?;
            return Ok(card_editor_html(Some(&rec), &templates, &fonts, false));
        }
        let show_hero = uri.path() == "/";
        Ok(card_editor_html(None, &templates, &fonts, show_hero))
    })();
    match result {
        Ok(html) => Html(html).into_response(),
        Err(e) => api_error(e),
    }
}

async fn ui_card_edit(
    State(state): State<Shared>,
    AxPath(selector): AxPath<String>,
) -> Response {
    let result = (|| -> PortResult<String> {
        let app = lock_app(&state)?;
        let rec = app
            .get_card(&selector)?
            .ok_or_else(|| PortError::new("not_found", format!("no card `{selector}`")))?;
        let templates = app.list_templates()?;
        let fonts = fixture_fonts()?;
        Ok(card_editor_html(Some(&rec), &templates, &fonts, false))
    })();
    match result {
        Ok(html) => Html(html).into_response(),
        Err(e) => api_error(e),
    }
}

async fn ui_card_detail(
    State(state): State<Shared>,
    AxPath(selector): AxPath<String>,
) -> Response {
    let result = (|| -> PortResult<String> {
        let app = lock_app(&state)?;
        let rec = app
            .get_card(&selector)?
            .ok_or_else(|| PortError::new("not_found", format!("no card `{selector}`")))?;
        let s = &rec.spec;
        let mut body = String::new();
        body.push_str(&format!(
            "<h2>{}</h2><p class=\"muted\">slug <code>{}</code> · card #{}</p>",
            escape_html(&rec.name),
            escape_html(&rec.slug),
            rec.id
        ));
        body.push_str(&format!(
            "<img class=\"cardimg\" src=\"/api/cards/{}/render?format=png\" alt=\"Rendered card: {}\">",
            rec.id,
            escape_html(&rec.name)
        ));
        body.push_str(&format!(
            "<p><a href=\"/api/cards/{}/render?format=png\">Download PNG</a> · \
<a href=\"/api/cards/{}/render?format=svg\">Download SVG</a> · \
<a href=\"/api/cards/{}/render?format=pdf\">Download PDF</a> · \
<a href=\"/cards/{}/edit\">Edit card</a> · <a href=\"/cards\">All cards</a></p>",
            rec.id, rec.id, rec.id, rec.id
        ));
        body.push_str("<table class=\"fields\"><tbody>");
        for (k, v) in [
            ("frame", s.frame.clone()),
            ("frame_style", s.frame_style.clone()),
            ("border", s.border.clone()),
            ("mana_cost", s.mana_cost.clone()),
            ("mana_value", s.cmc().to_string()),
            ("type_line", s.type_line.clone()),
            ("rarity", s.rarity.clone()),
            ("set_code", s.set_code.clone()),
            ("collector_number", s.collector_number.clone()),
            ("artist", s.artist.clone()),
            ("watermark", s.watermark.clone().unwrap_or_default()),
            ("template", rec.template_id.clone().unwrap_or_default()),
            ("font", rec.font_id.clone().unwrap_or_default()),
        ] {
            body.push_str(&format!(
                "<tr><th>{}</th><td>{}</td></tr>",
                escape_html(k),
                escape_html(&v)
            ));
        }
        body.push_str("</tbody></table>");
        body.push_str(&format!(
            "<section class=\"preview\"><h3>SVG render</h3><img src=\"/api/cards/{}/render?format=svg\" alt=\"SVG render of {}\"></section>",
            rec.id,
            escape_html(&rec.name)
        ));
        Ok(page_shell(&rec.name, "cards", &body))
    })();
    match result {
        Ok(html) => Html(html).into_response(),
        Err(e) => api_error(e),
    }
}

async fn ui_cards(
    State(state): State<Shared>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let result = (|| -> PortResult<String> {
        let app = lock_app(&state)?;
        let query = CardQuery {
            q: q.get("q").cloned(),
            frame: q.get("frame").cloned(),
            style: q.get("style").cloned(),
            border: q.get("border").cloned(),
            template: q.get("template").cloned(),
            font: q.get("font").cloned(),
            limit: Some(200),
            offset: Some(0),
        };
        let (total, cards) = app.list_cards(&query)?;
        let mut body = String::new();
        body.push_str("<h2>Cards</h2>");
        body.push_str("<p><a href=\"/\">New card</a> · <a href=\"/templates\">Templates</a> · <a href=\"/sheet\">Card sheet</a></p>");
        body.push_str(&format!(
            "<form method=\"get\" action=\"/cards\" class=\"filters\">\
<div><label for=\"q\">Search</label><input id=\"q\" name=\"q\" value=\"{}\"></div>\
<div><label for=\"frame\">Frame</label><input id=\"frame\" name=\"frame\" value=\"{}\"></div>\
<div><label for=\"style\">Style</label><input id=\"style\" name=\"style\" value=\"{}\"></div>\
<div><label for=\"border\">Border</label><input id=\"border\" name=\"border\" value=\"{}\"></div>\
<button type=\"submit\">Filter</button></form>",
            escape_html(q.get("q").map(String::as_str).unwrap_or("")),
            escape_html(q.get("frame").map(String::as_str).unwrap_or("")),
            escape_html(q.get("style").map(String::as_str).unwrap_or("")),
            escape_html(q.get("border").map(String::as_str).unwrap_or(""))
        ));
        body.push_str(&format!("<p class=\"muted\">{} card(s) shown</p>", total));
        body.push_str("<table><thead><tr><th>ID</th><th>Name</th><th>Frame</th><th>Style</th><th>Border</th><th>Template</th><th>Font</th><th>Actions</th></tr></thead><tbody>");
        for c in &cards {
            body.push_str(&format!(
                "<tr><td>{}</td><td><a href=\"/cards/{}\">{}</a></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td>\
<td><a href=\"/cards/{}/edit\">Edit</a> · <a href=\"/api/cards/{}/render?format=png\">PNG</a> · <a href=\"/api/cards/{}/render?format=svg\">SVG</a></td></tr>",
                c.id,
                c.id,
                escape_html(&c.name),
                escape_html(&c.spec.frame),
                escape_html(&c.spec.frame_style),
                escape_html(&c.spec.border),
                escape_html(c.template_id.as_deref().unwrap_or("default")),
                escape_html(c.font_id.as_deref().unwrap_or("port-sans")),
                c.id,
                c.id,
                c.id
            ));
        }
        body.push_str("</tbody></table>");
        Ok(page_shell("Cards", "cards", &body))
    })();
    match result {
        Ok(html) => Html(html).into_response(),
        Err(e) => api_error(e),
    }
}

async fn ui_templates(State(state): State<Shared>) -> Response {
    let result = (|| -> PortResult<String> {
        let app = lock_app(&state)?;
        let templates = app.list_templates()?;
        let mut body = String::new();
        body.push_str("<h2>Templates</h2>");
        body.push_str("<p><a class=\"button-link\" href=\"/templates/new\">New custom template</a> · <a href=\"/\">Card editor</a></p>");
        body.push_str("<p class=\"muted\">Built-in templates are clean-room layouts with editable coordinates; custom templates can be edited and deleted.</p>");
        body.push_str("<table><thead><tr><th>ID</th><th>Name</th><th>Style</th><th>Border</th><th>Frame</th><th>Font</th><th>Kind</th><th>Preview</th><th>Actions</th></tr></thead><tbody>");
        for t in &templates {
            let edit = if t.built_in {
                "<a href=\"/templates/new\">Clone as new</a>".to_string()
            } else {
                format!(
                    "<a href=\"/templates/{}/edit\">Edit</a> · <a href=\"/api/templates/{}\">API</a>",
                    escape_html(&t.id),
                    escape_html(&t.id)
                )
            };
            body.push_str(&format!(
                "<tr><td><code>{}</code></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td>\
<td><a href=\"/api/templates/{}/preview?format=png\" target=\"_blank\" rel=\"noopener\"><img class=\"tplthumb\" src=\"/api/templates/{}/preview?format=svg\" alt=\"Template preview: {}\" loading=\"lazy\"></a>\
<a href=\"/api/templates/{}/preview?format=svg\">SVG</a> · <a href=\"/api/templates/{}/preview?format=png\">PNG</a></td><td>{edit}</td></tr>",
                escape_html(&t.id),
                escape_html(&t.name),
                escape_html(&t.frame_style),
                escape_html(&t.border),
                escape_html(t.frame.as_deref().unwrap_or("auto")),
                escape_html(t.font.as_deref().unwrap_or("default")),
                if t.built_in { "built-in" } else { "custom" },
                escape_html(&t.id),
                escape_html(&t.id),
                escape_html(&t.name),
                escape_html(&t.id),
                escape_html(&t.id)
            ));
        }
        body.push_str("</tbody></table>");
        body.push_str("<section class=\"card\"><h3>Template JSON API</h3><p>POST <code>/api/templates</code> with <code>{name, frame_style, border, title_y, art_box:{x,y,w,h}, text_box:{x,y,w,h}, accent, font}</code> to create a custom template; PUT <code>/api/templates/{id}</code> to update; DELETE to remove custom templates.</p></section>");
        Ok(page_shell("Templates", "templates", &body))
    })();
    match result {
        Ok(html) => Html(html).into_response(),
        Err(e) => api_error(e),
    }
}

async fn ui_template_edit(
    State(state): State<Shared>,
    AxPath(id): AxPath<String>,
) -> Response {
    let result = (|| -> PortResult<String> {
        let app = lock_app(&state)?;
        let tpl = app
            .get_template(&id)?
            .ok_or_else(|| PortError::new("not_found", format!("no template `{id}`")))?;
        let fonts = fixture_fonts()?;
        let read_only = tpl.built_in;
        let mut body = String::new();
        body.push_str(&format!("<h2>Template editor: {}</h2>", escape_html(&tpl.name)));
        if read_only {
            body.push_str("<p class=\"notice\">Built-in templates are read-only. Create a custom template with <a href=\"/templates/new\">New custom template</a>.</p>");
        }
        body.push_str(&format!(
            "<form id=\"templateForm\" data-template-id=\"{}\" data-read-only=\"{}\" class=\"editor\">",
            escape_html(&tpl.id),
            if read_only { "true" } else { "false" }
        ));
        let ro = if read_only { " disabled" } else { "" };
        body.push_str("<div class=\"panel\"><h3>Template definition</h3>");
        body.push_str(&format!(
            "<div><label for=\"tplId\">Template ID (slug)</label><input id=\"tplId\" name=\"id\" value=\"{}\"{ro}></div>",
            escape_html(&tpl.id)
        ));
        body.push_str(&format!(
            "<div><label for=\"tplName\">Name</label><input id=\"tplName\" name=\"name\" value=\"{}\" required{ro}></div>",
            escape_html(&tpl.name)
        ));
        body.push_str(&format!(
            "<div><label for=\"tplStyle\">Frame style</label><select id=\"tplStyle\" name=\"frame_style\"{ro}>{}</select></div>",
            options_html(&["classic", "modern"], &tpl.frame_style)
        ));
        body.push_str(&format!(
            "<div><label for=\"tplBorder\">Border</label><select id=\"tplBorder\" name=\"border\"{ro}>{}</select></div>",
            options_html(&["black", "white", "silver", "gold", "borderless"], &tpl.border)
        ));
        body.push_str(&format!(
            "<div><label for=\"tplFrame\">Frame override (optional)</label><input id=\"tplFrame\" name=\"frame\" value=\"{}\"{ro}></div>",
            escape_html(tpl.frame.as_deref().unwrap_or(""))
        ));
        body.push_str(&format!(
            "<div><label for=\"tplTitleY\">Title Y offset</label><input id=\"tplTitleY\" name=\"title_y\" value=\"{}\"{ro}></div>",
            tpl.title_y.map(|v| v.to_string()).unwrap_or_default()
        ));
        let art = tpl.art_box.clone().unwrap_or(port_p36_cardconjurer::Rect { x: 32, y: 132, w: 681, h: 330 });
        let text = tpl.text_box.clone().unwrap_or(port_p36_cardconjurer::Rect { x: 32, y: 472, w: 681, h: 500 });
        for (prefix, label, r) in [("art", "Art box", &art), ("text", "Text box", &text)] {
            for (field, val) in [("x", r.x), ("y", r.y), ("w", r.w), ("h", r.h)] {
                let fid = format!("{prefix}_{field}");
                body.push_str(&format!(
                    "<div><label for=\"tpl_{fid}\">{label} {field}</label><input id=\"tpl_{fid}\" name=\"{fid}\" value=\"{val}\"{ro}></div>"
                ));
            }
        }
        body.push_str(&format!(
            "<div><label for=\"tplAccent\">Accent colour (#rrggbb)</label><input id=\"tplAccent\" name=\"accent\" value=\"{}\"{ro}></div>",
            escape_html(tpl.accent.as_deref().unwrap_or(""))
        ));
        let font_options: String = fonts
            .iter()
            .map(|f| {
                format!(
                    "<option value=\"{}\"{}>{}</option>",
                    escape_html(&f.id),
                    if tpl.font.as_deref() == Some(f.id.as_str()) { " selected" } else { "" },
                    escape_html(&f.name)
                )
            })
            .collect();
        body.push_str(&format!(
            "<div><label for=\"tplFont\">Font asset</label><select id=\"tplFont\" name=\"font\"{ro}><option value=\"\">(default)</option>{font_options}</select></div>"
        ));
        body.push_str(&format!(
            "<div><label for=\"tplDescription\">Description</label><textarea id=\"tplDescription\" name=\"description\" rows=\"3\" cols=\"60\"{ro}>{}</textarea></div>",
            escape_html(&tpl.description)
        ));
        body.push_str("</div>");
        body.push_str(&format!(
            "<div class=\"actions\"><button type=\"submit\" id=\"saveTemplateBtn\"{}>Save template</button>\
 <a href=\"/api/templates/{}/preview?format=svg\" target=\"_blank\" rel=\"noopener\">Preview SVG</a>\
 <a href=\"/api/templates/{}/preview?format=png\" target=\"_blank\" rel=\"noopener\">Preview PNG</a>\
 <a href=\"/templates\">Back to templates</a></div></form>",
            if read_only { " disabled" } else { "" },
            escape_html(&tpl.id),
            escape_html(&tpl.id)
        ));
        body.push_str(&format!(
            "<section class=\"preview\"><h3>Template preview</h3><img src=\"/api/templates/{}/preview?format=png\" alt=\"Preview rendered with template {}\"></section>",
            escape_html(&tpl.id),
            escape_html(&tpl.name)
        ));
        body.push_str("<pre id=\"templateResult\" aria-live=\"polite\"></pre>");
        Ok(page_shell("Template editor", "templates", &body))
    })();
    match result {
        Ok(html) => Html(html).into_response(),
        Err(e) => api_error(e),
    }
}

async fn ui_template_new(State(_state): State<Shared>) -> Response {
    let result = (|| -> PortResult<String> {
        let fonts = fixture_fonts()?;
        let mut body = String::new();
        body.push_str("<h2>New custom template</h2>");
        body.push_str("<form id=\"templateForm\" data-template-id=\"\" data-read-only=\"false\" class=\"editor\">");
        body.push_str("<div class=\"panel\"><h3>Template definition</h3>");
        body.push_str("<div><label for=\"tplId\">Template ID (slug, optional; derived from name when empty)</label><input id=\"tplId\" name=\"id\"></div>");
        body.push_str("<div><label for=\"tplName\">Name</label><input id=\"tplName\" name=\"name\" required></div>");
        body.push_str(&format!(
            "<div><label for=\"tplStyle\">Frame style</label><select id=\"tplStyle\" name=\"frame_style\">{}</select></div>",
            options_html(&["classic", "modern"], "classic")
        ));
        body.push_str(&format!(
            "<div><label for=\"tplBorder\">Border</label><select id=\"tplBorder\" name=\"border\">{}</select></div>",
            options_html(&["black", "white", "silver", "gold", "borderless"], "black")
        ));
        body.push_str("<div><label for=\"tplFrame\">Frame override (optional)</label><input id=\"tplFrame\" name=\"frame\"></div>");
        body.push_str("<div><label for=\"tplTitleY\">Title Y offset</label><input id=\"tplTitleY\" name=\"title_y\" value=\"26\"></div>");
        for (prefix, label, vals) in [
            ("art", "Art box", (32, 132, 681, 330)),
            ("text", "Text box", (32, 472, 681, 500)),
        ] {
            for (field, val) in [("x", vals.0), ("y", vals.1), ("w", vals.2), ("h", vals.3)] {
                let fid = format!("{prefix}_{field}");
                body.push_str(&format!(
                    "<div><label for=\"tpl_{fid}\">{label} {field}</label><input id=\"tpl_{fid}\" name=\"{fid}\" value=\"{val}\"></div>"
                ));
            }
        }
        body.push_str("<div><label for=\"tplAccent\">Accent colour (#rrggbb)</label><input id=\"tplAccent\" name=\"accent\"></div>");
        let font_options: String = fonts
            .iter()
            .map(|f| format!("<option value=\"{}\">{}</option>", escape_html(&f.id), escape_html(&f.name)))
            .collect();
        body.push_str(&format!(
            "<div><label for=\"tplFont\">Font asset</label><select id=\"tplFont\" name=\"font\"><option value=\"\">(default)</option>{font_options}</select></div>"
        ));
        body.push_str("<div><label for=\"tplDescription\">Description</label><textarea id=\"tplDescription\" name=\"description\" rows=\"3\" cols=\"60\"></textarea></div>");
        body.push_str("</div>");
        body.push_str("<div class=\"actions\"><button type=\"submit\" id=\"saveTemplateBtn\">Create template</button> <a href=\"/templates\">Back to templates</a></div></form>");
        body.push_str("<pre id=\"templateResult\" aria-live=\"polite\"></pre>");
        Ok(page_shell("New template", "templates", &body))
    })();
    match result {
        Ok(html) => Html(html).into_response(),
        Err(e) => api_error(e),
    }
}

async fn ui_sheet(
    State(state): State<Shared>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let result = (|| -> PortResult<String> {
        let app = lock_app(&state)?;
        let (_, cards) = app.list_cards(&CardQuery {
            limit: Some(500),
            offset: Some(0),
            ..Default::default()
        })?;
        let selected: HashSet<String> = q
            .get("ids")
            .map(|s| s.split(',').map(|v| v.trim().to_string()).collect())
            .unwrap_or_default();
        let mut body = String::new();
        body.push_str("<h2>Card sheet / print layout</h2>");
        body.push_str("<p class=\"muted\">A4 pages with a 3×3 grid of 63×88 mm card slots, nine cards per page. Select cards and download the PDF.</p>");
        body.push_str("<form id=\"sheetForm\" method=\"get\" action=\"/sheet\">");
        body.push_str("<div class=\"sheetgrid\">");
        for c in &cards {
            let checked = if selected.contains(&c.id.to_string()) { " checked" } else { "" };
            body.push_str(&format!(
                "<label class=\"sheetcards\"><input type=\"checkbox\" name=\"ids\" value=\"{}\"{}> <img src=\"/api/cards/{}/render?format=png\" alt=\"{}\" width=\"80\" height=\"112\"> <span>{} ({})</span></label>",
                c.id,
                checked,
                c.id,
                escape_html(&c.name),
                escape_html(&c.name),
                escape_html(&c.spec.frame),
            ));
        }
        body.push_str("</div>");
        body.push_str("<div class=\"actions\"><button type=\"submit\">Load selected sheet</button><button type=\"button\" id=\"sheetPdfBtn\">Download sheet PDF</button></div>");
        body.push_str("</form>");
        let ids_join = selected.iter().cloned().collect::<Vec<_>>().join(",");
        body.push_str(&format!(
            "<p><a id=\"sheetPdfLink\" href=\"/api/sheet?ids={}\">Download sheet PDF for selected cards</a></p>",
            escape_html(&ids_join)
        ));
        body.push_str("<pre id=\"sheetResult\" aria-live=\"polite\"></pre>");
        Ok(page_shell("Card sheet", "sheet", &body))
    })();
    match result {
        Ok(html) => Html(html).into_response(),
        Err(e) => api_error(e),
    }
}

async fn ui_fonts() -> Response {
    let fonts = fixture_fonts().unwrap_or_default();
    let mut body = String::new();
    body.push_str("<h2>Font assets &amp; mana symbols</h2>");
    body.push_str("<p class=\"muted\">Embedded font assets and the clean-room mana symbol catalog served by this binary.</p>");
    body.push_str("<table><thead><tr><th>ID</th><th>Name</th><th>Family</th><th>Advance</th><th>Line height</th><th>Glyphs</th><th>Preview</th></tr></thead><tbody>");
    for f in &fonts {
        body.push_str(&format!(
            "<tr><td><code>{}</code></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td><a href=\"/api/fonts/{}/preview.svg\"><img class=\"fontpreview\" src=\"/api/fonts/{}/preview.svg\" alt=\"Font preview {}\" width=\"260\" loading=\"lazy\"></a></td></tr>",
            escape_html(&f.id),
            escape_html(&f.name),
            escape_html(&f.family),
            f.advance,
            f.line_height,
            font_glyph_count(),
            escape_html(&f.id),
            escape_html(&f.id),
            escape_html(&f.name)
        ));
    }
    body.push_str("</tbody></table>");
    body.push_str("<h3>Mana symbols</h3>");
    body.push_str("<p class=\"muted\">Generic 0..20, W/U/B/R/G/C, X, energy E, two-colour and 2/colour hybrids, phyrexian colour/P.</p><div class=\"symbols\">");
    for sym in mana_symbol_catalog() {
        let id = sym.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let encoded = id.replace('/', "%2F");
        body.push_str(&format!(
            "<figure><a href=\"/api/mana/symbol?symbol={}\"><img src=\"/api/mana/symbol?symbol={}\" alt=\"Mana symbol {}\" width=\"56\" height=\"56\" loading=\"lazy\"></a><figcaption>{}</figcaption></figure>",
            encoded, encoded, escape_html(id), escape_html(id)
        ));
    }
    body.push_str("</div>");
    body.push_str("<section class=\"card\"><h3>Font API</h3><p>GET <code>/api/fonts</code>, <code>/api/fonts/{id}</code>, <code>/api/fonts/{id}/preview.svg</code>; mana catalog at <code>/api/mana/symbols</code> and <code>/api/mana/symbol?symbol=W%2FU</code>.</p></section>");
    Html(page_shell("Fonts & mana", "fonts", &body)).into_response()
}

async fn ui_about() -> Response {
    let mut body = String::new();
    body.push_str("<h2>About this local port</h2>");
    body.push_str("<p class=\"muted\">P36 CardConjurer is a clean-room Rust single-binary port of a custom trading-card creator workflow. It ships procedural frames, authored fixture cards, layout templates, print-sheet PDF generation and embedded font/mana assets.</p>");
    body.push_str("<section class=\"panel\"><h3>What is Card Conjurer?</h3><p>Card Conjurer is a free, web-based custom card creator: choose or build templates, add card text and art, then export images, PDFs or sheets. This local port reproduces that workflow offline in one binary.</p><p>The UI runs with no JavaScript framework, no Node/Python backend and no external CDN. Data lives in embedded SQLite under <code>--data-dir</code>; every fixture import is recorded in <code>provenance.jsonl</code>.</p></section>");
    body.push_str("<section class=\"panel\"><h3>Surfaces</h3><p><a href=\"/creator\">Creator</a> edits cards and previews renders; <a href=\"/cards\">Cards</a> searches fixtures; <a href=\"/templates\">Templates</a> browses and edits layouts; <a href=\"/sheet\">Card sheet</a> builds A4 print pages; <a href=\"/fonts\">Fonts &amp; mana</a> shows font previews and the 49-symbol catalog; <a href=\"/api/status\">Status API</a> reports counts and source policy.</p></section>");
    body.push_str("<section class=\"panel\"><h3>Asset boundary</h3><p>Upstream CardConjurer template artwork, frame images, WotC mana symbol PNGs and third-party fonts are not redistributed or copied. Exact upstream asset parity is recorded as out-of-scope in <code>parity/P36-cardconjurer.csv</code> (P36-15); this port pins its own clean-room SVG/PNG/PDF fixtures instead.</p></section>");
    Html(page_shell("About", "about", &body)).into_response()
}

async fn static_asset(AxPath(path): AxPath<String>) -> Response {
    if let Some(asset) = OwnAssets::get(&path) {
        let mime = match path.rsplit('.').next().unwrap_or("") {
            "html" => "text/html; charset=utf-8",
            "css" => "text/css; charset=utf-8",
            "js" => "application/javascript; charset=utf-8",
            "svg" => "image/svg+xml",
            "json" => "application/json",
            _ => "application/octet-stream",
        };
        return (
            StatusCode::OK,
            [(header::CONTENT_TYPE, mime)],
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
<body><h1>404 not found</h1><p>No route for {}</p><p><a href=\"/\">Back to card editor</a></p></body></html>",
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
        .route("/api/cards", get(api_cards_get).post(api_cards_post))
        .route(
            "/api/cards/{selector}",
            get(api_card_get).put(api_card_put).delete(api_card_delete),
        )
        .route("/api/cards/{selector}/render", get(api_card_render))
        .route("/api/render", post(api_render_post))
        .route("/api/validate", post(api_validate))
        .route("/api/mana/symbols", get(api_mana_symbols))
        .route("/api/mana/symbol", get(api_mana_symbol))
        .route("/api/templates", get(api_templates_get).post(api_templates_post))
        .route(
            "/api/templates/{id}",
            get(api_template_get)
                .put(api_template_put)
                .delete(api_template_delete),
        )
        .route("/api/templates/{id}/preview", post(api_template_preview).get(api_template_preview))
        .route("/api/fonts", get(api_fonts))
        .route("/api/fonts/{id}", get(api_font))
        .route("/api/fonts/{id}/preview.svg", get(api_font_preview))
        .route("/api/sheet", get(api_sheet_get).post(api_sheet_post))
        .route("/api/import", post(api_import))
        .route("/api/export", get(api_export))
        .route("/api/provenance", get(api_provenance))
        .route("/", get(ui_editor))
        .route("/creator", get(ui_editor))
        .route("/cards", get(ui_cards))
        .route("/cards/new", get(ui_editor))
        .route("/cards/{selector}", get(ui_card_detail))
        .route("/cards/{selector}/edit", get(ui_card_edit))
        .route("/templates", get(ui_templates))
        .route("/template", get(ui_templates))
        .route("/templates/new", get(ui_template_new))
        .route("/templates/{id}/edit", get(ui_template_edit))
        .route("/sheet", get(ui_sheet))
        .route("/fonts", get(ui_fonts))
        .route("/about", get(ui_about))
        .route("/assets/{*path}", get(static_asset))
        .fallback(fallback)
        .with_state(state)
}

async fn serve(addr: String, app: App) -> Result<()> {
    let state: Shared = Arc::new(Mutex::new(app));
    let router = build_router(state);
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .with_context(|| format!("bind {addr}"))?;
    let local = listener.local_addr()?;
    eprintln!("port-p36-cardconjurer serving on http://{local}");
    axum::serve(listener, router).await?;
    Ok(())
}

//! P35 — clean-room single-binary parity port of mariofmachado/MTG-Printable-Labels
//! (printable set label/sticker sheets: divider and card layouts, page/margin controls,
//! single/multiple set sheets, PDF/SVG/PNG output, CLI and HTTP).
//!
//! Data comes only from the embedded committed clean-room fixtures and user-supplied
//! files/imports. No upstream PDF/PSD/INDD/font/Keyrune SVG bytes are copied, no scraping,
//! no network client, no external font/CDN at runtime and no invented set rows. Every
//! seed/import/generated artifact is SHA-256 hashed and appended to
//! `<data-dir>/provenance.jsonl`.

use anyhow::{anyhow, bail, Context, Result};
use port_core::{open_db, record_provenance, sha256_hex, VERSION};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub mod png;
pub mod render;

pub const PORT_ID: &str = "p35-mtg-printable-labels";
pub const UPSTREAM_REPO: &str = "https://github.com/mariofmachado/MTG-Printable-Labels";
pub const ATTRIBUTION: &str = "Clean-room parity port of mariofmachado/MTG-Printable-Labels; no upstream PDF/PSD/font/Keyrune bytes embedded";

pub const PAGE_SIZES: &[&str] = &["letter", "a4", "legal"];
pub const ORIENTATIONS: &[&str] = &["portrait", "landscape"];
pub const LAYOUTS: &[&str] = &["divider", "card", "sheet"];
pub const VARIANTS: &[&str] = &["default", "uncommon", "rare"];
pub const FORMATS: &[&str] = &["pdf", "svg", "png"];

pub const LETTER_W_PT: f64 = 612.0;
pub const LETTER_H_PT: f64 = 792.0;
pub const A4_W_PT: f64 = 595.28;
pub const A4_H_PT: f64 = 841.89;
pub const LEGAL_W_PT: f64 = 612.0;
pub const LEGAL_H_PT: f64 = 1008.0;

const FIXTURE_SETS: &[u8] = include_bytes!("../fixtures/sets.json");
const FIXTURE_REFERENCE: &[u8] = include_bytes!("../fixtures/upstream_reference.json");
const GOLDEN_UMA_SVG: &[u8] = include_bytes!("../fixtures/golden/uma_divider.svg");
const GOLDEN_UMA_PDF: &[u8] = include_bytes!("../fixtures/golden/uma_divider.pdf");
const GOLDEN_UMA_PNG: &[u8] = include_bytes!("../fixtures/golden/uma_divider.png");
const GOLDEN_MULTI_SVG: &[u8] = include_bytes!("../fixtures/golden/multi_card.svg");
const MIGRATION_INIT: &str = include_str!("../migrations/0001_init.sql");

pub const GOLDEN_SET_CODES: &str = "uma,grn,blb,ltr,fdn,one,thb,eld";

pub fn fixture_hashes() -> Vec<(String, String, usize)> {
    [
        ("fixtures/sets.json", FIXTURE_SETS),
        ("fixtures/upstream_reference.json", FIXTURE_REFERENCE),
        ("fixtures/golden/uma_divider.svg", GOLDEN_UMA_SVG),
        ("fixtures/golden/uma_divider.pdf", GOLDEN_UMA_PDF),
        ("fixtures/golden/uma_divider.png", GOLDEN_UMA_PNG),
        ("fixtures/golden/multi_card.svg", GOLDEN_MULTI_SVG),
    ]
    .iter()
    .map(|(name, bytes)| (name.to_string(), sha256_hex(bytes), bytes.len()))
    .collect()
}

pub fn golden_uma_bytes(format: &str) -> Option<&'static [u8]> {
    match format {
        "svg" => Some(GOLDEN_UMA_SVG),
        "pdf" => Some(GOLDEN_UMA_PDF),
        "png" => Some(GOLDEN_UMA_PNG),
        _ => None,
    }
}

pub fn golden_multi_svg_bytes() -> &'static [u8] {
    GOLDEN_MULTI_SVG
}

pub fn variant_accent_rgb(variant: &str) -> [u8; 3] {
    // Variant ink palette observed black-box from the rendered upstream PDFs
    // (default near-black, uncommon slate, rare brass) without copying artwork.
    match variant {
        "uncommon" => [0x70, 0x78, 0x83],
        "rare" => [0xa4, 0x8f, 0x4c],
        _ => [0x11, 0x11, 0x11],
    }
}

const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August",
    "September", "October", "November", "December",
];

/// Render `YYYY-MM-DD` as the upstream-style `Month YYYY` label line.
pub fn month_year(date: &str) -> String {
    let mut parts = date.split('-');
    let year = parts.next().unwrap_or("");
    let month = parts.next().and_then(|m| m.parse::<usize>().ok());
    match month {
        Some(m) if (1..=12).contains(&m) && year.len() == 4 => {
            format!("{} {year}", MONTHS[m - 1])
        }
        _ if !date.is_empty() => date.to_string(),
        _ => String::new(),
    }
}

pub fn variant_accent_hex(variant: &str) -> String {
    let c = variant_accent_rgb(variant);
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

pub fn group_display(group: &str) -> &str {
    match group {
        "expansion" => "Expansion",
        "core" => "Core Set",
        "masters" => "Masters",
        "ftv" => "From the Vault",
        "duel_deck" => "Duel Deck",
        "box" => "Box Set",
        "commander" => "Commander",
        "promo" => "Promo",
        _ => "Set",
    }
}

pub fn render_layout(layout: &SheetLayout, format: &str) -> Result<Vec<u8>> {
    render::render_layout(layout, format)
}

// ---------------------------------------------------------------------------
// Embedded catalog
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct SetInfo {
    pub code: String,
    pub name: String,
    pub group: String,
    pub release_date: String,
}

#[derive(Debug, Clone)]
pub struct SetCatalog {
    pub sets: Vec<SetInfo>,
    pub symbol_note: String,
}

pub fn embedded_set_catalog() -> Result<SetCatalog> {
    let doc: Value =
        serde_json::from_slice(FIXTURE_SETS).context("parse embedded fixtures/sets.json")?;
    let symbol_note = doc
        .get("symbol_note")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let arr = doc
        .get("sets")
        .and_then(|v| v.as_array())
        .ok_or_else(|| anyhow!("fixtures/sets.json missing sets array"))?;
    let mut sets = Vec::new();
    for (i, item) in arr.iter().enumerate() {
        let obj = item
            .as_object()
            .ok_or_else(|| anyhow!("fixtures/sets.json set[{i}] must be an object"))?;
        let code = obj
            .get("code")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("fixtures/sets.json set[{i}] missing code"))?
            .trim()
            .to_lowercase();
        let name = obj
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("fixtures/sets.json set[{i}] missing name"))?
            .trim()
            .to_string();
        let group = obj
            .get("group")
            .and_then(|v| v.as_str())
            .unwrap_or("expansion")
            .trim()
            .to_lowercase();
        let release_date = obj
            .get("release_date")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if code.is_empty() || name.is_empty() {
            bail!("fixtures/sets.json set[{i}] has empty code or name");
        }
        sets.push(SetInfo {
            code,
            name,
            group: if group.is_empty() {
                "expansion".into()
            } else {
                group
            },
            release_date,
        });
    }
    Ok(SetCatalog { sets, symbol_note })
}

#[derive(Debug, Clone)]
pub struct SetRecord {
    pub code: String,
    pub name: String,
    pub group_name: String,
    pub release_date: String,
    pub origin: String,
}

impl SetRecord {
    pub fn to_json(&self) -> Value {
        json!({
            "code": self.code,
            "code_upper": self.code.to_uppercase(),
            "name": self.name,
            "group": self.group_name,
            "group_display": group_display(&self.group_name),
            "release_date": self.release_date,
            "origin": self.origin,
        })
    }
}

// ---------------------------------------------------------------------------
// Layout options + geometry engine
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct LayoutOptions {
    pub layout: String,
    pub page_size: String,
    pub orientation: String,
    pub margin_in: f64,
    pub gutter_in: f64,
    pub cols: Option<u32>,
    pub rows: Option<u32>,
    pub label_width_in: Option<f64>,
    pub label_height_in: Option<f64>,
    pub variant: String,
}

impl Default for LayoutOptions {
    fn default() -> Self {
        LayoutOptions {
            layout: "divider".into(),
            page_size: "letter".into(),
            orientation: "landscape".into(),
            margin_in: 0.35,
            gutter_in: 0.12,
            cols: None,
            rows: None,
            label_width_in: None,
            label_height_in: None,
            variant: "default".into(),
        }
    }
}

impl LayoutOptions {
    pub fn to_json(&self) -> Value {
        json!({
            "layout": self.layout,
            "page_size": self.page_size,
            "orientation": self.orientation,
            "margin_in": self.margin_in,
            "gutter_in": self.gutter_in,
            "cols": self.cols,
            "rows": self.rows,
            "label_width_in": self.label_width_in,
            "label_height_in": self.label_height_in,
            "variant": self.variant,
        })
    }
}

fn page_dimensions(page_size: &str) -> Result<(f64, f64)> {
    match page_size {
        "letter" => Ok((LETTER_W_PT, LETTER_H_PT)),
        "a4" => Ok((A4_W_PT, A4_H_PT)),
        "legal" => Ok((LEGAL_W_PT, LEGAL_H_PT)),
        other => bail!("bad_query: page_size must be letter, a4 or legal (got '{other}')"),
    }
}

pub fn validate_options(opts: &LayoutOptions) -> Result<()> {
    if !LAYOUTS.contains(&opts.layout.as_str()) {
        bail!(
            "bad_query: layout must be divider, card or sheet (got '{}')",
            opts.layout
        );
    }
    if !PAGE_SIZES.contains(&opts.page_size.as_str()) {
        bail!(
            "bad_query: page_size must be letter, a4 or legal (got '{}')",
            opts.page_size
        );
    }
    if !ORIENTATIONS.contains(&opts.orientation.as_str()) {
        bail!(
            "bad_query: orientation must be portrait or landscape (got '{}')",
            opts.orientation
        );
    }
    if !VARIANTS.contains(&opts.variant.as_str()) {
        bail!(
            "bad_query: variant must be default, uncommon or rare (got '{}')",
            opts.variant
        );
    }
    if !opts.margin_in.is_finite() || !(0.0..=3.0).contains(&opts.margin_in) {
        bail!("bad_query: margin must be between 0 and 3 inches");
    }
    if !opts.gutter_in.is_finite() || !(0.0..=2.0).contains(&opts.gutter_in) {
        bail!("bad_query: gutter must be between 0 and 2 inches");
    }
    if let Some(cols) = opts.cols {
        if !(1..=8).contains(&cols) {
            bail!("bad_query: cols must be between 1 and 8");
        }
    }
    if let Some(rows) = opts.rows {
        if !(1..=16).contains(&rows) {
            bail!("bad_query: rows must be between 1 and 16");
        }
    }
    if let Some(w) = opts.label_width_in {
        if !w.is_finite() || !(w > 0.0 && w <= 20.0) {
            bail!("bad_query: label_width must be greater than 0 and at most 20 inches");
        }
    }
    if let Some(h) = opts.label_height_in {
        if !h.is_finite() || !(h > 0.0 && h <= 20.0) {
            bail!("bad_query: label_height must be greater than 0 and at most 20 inches");
        }
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct SheetLabel {
    pub position: usize,
    pub page: i64,
    pub col: i64,
    pub row: i64,
    pub x_pt: f64,
    pub y_pt: f64,
    pub width_pt: f64,
    pub height_pt: f64,
    pub set_code: String,
    pub set_name: String,
    pub code_line: String,
    pub name_line: String,
    pub detail_line: String,
    pub symbol_key: String,
    pub symbol_available: bool,
}

impl SheetLabel {
    pub fn to_json(&self) -> Value {
        json!({
            "position": self.position,
            "page": self.page,
            "col": self.col,
            "row": self.row,
            "x_pt": round3(self.x_pt),
            "y_pt": round3(self.y_pt),
            "width_pt": round3(self.width_pt),
            "height_pt": round3(self.height_pt),
            "set_code": self.set_code,
            "set_name": self.set_name,
            "code_line": self.code_line,
            "name_line": self.name_line,
            "detail_line": self.detail_line,
            "symbol_key": self.symbol_key,
            "symbol_available": self.symbol_available,
        })
    }
}

#[derive(Debug, Clone)]
pub struct SheetLayout {
    pub layout: String,
    pub variant: String,
    pub page_size: String,
    pub orientation: String,
    pub margin_pt: f64,
    pub gutter_pt: f64,
    pub cols: u32,
    pub rows: u32,
    pub per_page: usize,
    pub pages: i64,
    pub label_width_pt: f64,
    pub label_height_pt: f64,
    pub page_width_pt: f64,
    pub page_height_pt: f64,
    pub set_count: usize,
    pub labels: Vec<SheetLabel>,
    pub options: LayoutOptions,
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

impl SheetLayout {
    pub fn to_json(&self) -> Value {
        json!({
            "layout": self.layout,
            "variant": self.variant,
            "accent": variant_accent_hex(&self.variant),
            "page_size": self.page_size,
            "orientation": self.orientation,
            "page_width_pt": round3(self.page_width_pt),
            "page_height_pt": round3(self.page_height_pt),
            "canvas_width_pt": round3(self.page_width_pt),
            "canvas_height_pt": round3(self.page_height_pt * self.pages.max(1) as f64),
            "margin_pt": round3(self.margin_pt),
            "gutter_pt": round3(self.gutter_pt),
            "cols": self.cols,
            "rows": self.rows,
            "per_page": self.per_page,
            "pages": self.pages,
            "label_width_pt": round3(self.label_width_pt),
            "label_height_pt": round3(self.label_height_pt),
            "set_count": self.set_count,
            "labels_count": self.labels.len(),
            "symbol_source": {
                "available": false,
                "asset": null,
                "note": embedded_set_catalog().map(|c| c.symbol_note).unwrap_or_default(),
            },
            "external_font_cdn": false,
            "attribution": ATTRIBUTION,
            "options": self.options.to_json(),
            "labels": self.labels.iter().map(SheetLabel::to_json).collect::<Vec<_>>(),
        })
    }
}

pub fn build_layout(sets: &[SetRecord], opts: &LayoutOptions) -> Result<SheetLayout> {
    validate_options(opts)?;
    let (base_w, base_h) = page_dimensions(&opts.page_size)?;
    let mut page_w = base_w;
    let mut page_h = base_h;
    if opts.orientation == "landscape" {
        std::mem::swap(&mut page_w, &mut page_h);
    }
    let margin_pt = opts.margin_in * 72.0;
    let gutter_pt = opts.gutter_in * 72.0;
    let (default_cols, default_rows) = match opts.layout.as_str() {
        "card" => (2u32, 3u32),
        // Compact divider sheet: 4 columns x 15 rows (60 labels/page), matching
        // the grid density observed in the upstream Letter-landscape PDF output.
        "sheet" => (4u32, 15u32),
        _ => (2u32, 5u32),
    };
    let cols = opts.cols.unwrap_or(default_cols);
    let rows = opts.rows.unwrap_or(default_rows);
    let usable_w = page_w - 2.0 * margin_pt;
    let usable_h = page_h - 2.0 * margin_pt;
    if usable_w <= 0.0 || usable_h <= 0.0 {
        bail!("bad_query: margin leaves no printable area on the page");
    }
    let label_w = match opts.label_width_in {
        Some(w) => w * 72.0,
        None => (usable_w - (cols as f64 - 1.0) * gutter_pt) / cols as f64,
    };
    let label_h = match opts.label_height_in {
        Some(h) => h * 72.0,
        None => (usable_h - (rows as f64 - 1.0) * gutter_pt) / rows as f64,
    };
    if label_w <= 0.0 || label_h <= 0.0 {
        bail!("bad_query: label dimensions must be positive");
    }
    let used_w = cols as f64 * label_w + (cols as f64 - 1.0) * gutter_pt;
    let used_h = rows as f64 * label_h + (rows as f64 - 1.0) * gutter_pt;
    if used_w > usable_w + 0.01 || used_h > usable_h + 0.01 {
        bail!(
            "bad_query: label grid {}x{} at {:.2}x{:.2}in does not fit the {:.2}x{:.2}in printable area",
            cols,
            rows,
            label_w / 72.0,
            label_h / 72.0,
            usable_w / 72.0,
            usable_h / 72.0
        );
    }
    let per_page = (cols * rows) as usize;
    let pages = if sets.is_empty() {
        0
    } else {
        ((sets.len() + per_page - 1) / per_page) as i64
    };
    let mut labels = Vec::with_capacity(sets.len());
    for (idx, set) in sets.iter().enumerate() {
        let page = (idx / per_page + 1) as i64;
        let slot = idx % per_page;
        let col = (slot as u32 % cols) as i64;
        let row = (slot as u32 / cols) as i64;
        let x_pt = margin_pt + col as f64 * (label_w + gutter_pt);
        let y_pt = margin_pt + row as f64 * (label_h + gutter_pt);
        let code_line = set.code.to_uppercase();
        let detail_line = if opts.layout == "sheet" {
            let my = month_year(&set.release_date);
            if my.is_empty() {
                code_line.clone()
            } else {
                format!("{} \u{2022} {}", code_line, my)
            }
        } else {
            format!("{} - {}", group_display(&set.group_name), set.release_date)
        };
        labels.push(SheetLabel {
            position: idx,
            page,
            col,
            row,
            x_pt,
            y_pt,
            width_pt: label_w,
            height_pt: label_h,
            set_code: set.code.clone(),
            set_name: set.name.clone(),
            code_line,
            name_line: set.name.clone(),
            detail_line,
            symbol_key: set.code.clone(),
            symbol_available: false,
        });
    }
    Ok(SheetLayout {
        layout: opts.layout.clone(),
        variant: opts.variant.clone(),
        page_size: opts.page_size.clone(),
        orientation: opts.orientation.clone(),
        margin_pt,
        gutter_pt,
        cols,
        rows,
        per_page,
        pages,
        label_width_pt: label_w,
        label_height_pt: label_h,
        page_width_pt: page_w,
        page_height_pt: page_h,
        set_count: sets.len(),
        labels,
        options: opts.clone(),
    })
}

#[derive(Debug, Clone)]
pub struct GenerateRequest {
    pub set: Option<String>,
    pub sets: Option<String>,
    pub all: bool,
    pub options: LayoutOptions,
}

impl Default for GenerateRequest {
    fn default() -> Self {
        GenerateRequest {
            set: None,
            sets: None,
            all: false,
            options: LayoutOptions::default(),
        }
    }
}

// ---------------------------------------------------------------------------
// App + storage
// ---------------------------------------------------------------------------

pub struct App {
    pub conn: Connection,
    pub data_dir: PathBuf,
}

impl App {
    pub fn open(data_dir: &Path) -> Result<App> {
        fs::create_dir_all(data_dir)?;
        let _ = fs::set_permissions(data_dir, fs::Permissions::from_mode(0o700));
        let conn = open_db(data_dir, &[("0001_init", MIGRATION_INIT)])?;
        let mut app = App {
            conn,
            data_dir: data_dir.to_path_buf(),
        };
        app.seed_if_needed()?;
        Ok(app)
    }

    fn meta_get(&self, key: &str) -> Option<String> {
        self.conn
            .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
            .optional()
            .ok()
            .flatten()
    }

    fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO meta(key, value) VALUES(?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    fn seed_if_needed(&mut self) -> Result<()> {
        if self.meta_get("seeded").as_deref() == Some("1") {
            return Ok(());
        }
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM sets", [], |r| r.get(0))?;
        if count == 0 {
            let catalog = embedded_set_catalog()?;
            let tx = self.conn.transaction()?;
            for s in &catalog.sets {
                tx.execute(
                    "INSERT INTO sets(code, name, group_name, release_date, origin)
                     VALUES (?1, ?2, ?3, ?4, 'embedded')
                     ON CONFLICT(code) DO UPDATE SET name = excluded.name,
                        group_name = excluded.group_name, release_date = excluded.release_date,
                        updated_at = datetime('now')",
                    params![s.code, s.name, s.group, s.release_date],
                )?;
            }
            tx.execute(
                "INSERT INTO meta(key, value) VALUES('seeded', '1')
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [],
            )?;
            tx.commit()?;
            for (name, sha, bytes) in fixture_hashes() {
                record_provenance(
                    &self.data_dir,
                    &format!("embedded:{name}"),
                    &sha,
                    bytes,
                )?;
            }
        } else {
            self.set_meta("seeded", "1")?;
        }
        Ok(())
    }

    fn load_all_sets(&self) -> Result<Vec<SetRecord>> {
        let mut stmt = self
            .conn
            .prepare("SELECT code, name, group_name, release_date, origin FROM sets")?;
        let rows = stmt.query_map([], |r| {
            Ok(SetRecord {
                code: r.get(0)?,
                name: r.get(1)?,
                group_name: r.get(2)?,
                release_date: r.get(3)?,
                origin: r.get(4)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        out.sort_by(|a, b| {
            a.release_date
                .cmp(&b.release_date)
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| a.code.cmp(&b.code))
        });
        Ok(out)
    }

    pub fn load_set(&self, code: &str) -> Result<Option<SetRecord>> {
        let code = code.trim().to_lowercase();
        let rec = self
            .conn
            .query_row(
                "SELECT code, name, group_name, release_date, origin FROM sets WHERE code = ?1",
                [&code],
                |r| {
                    Ok(SetRecord {
                        code: r.get(0)?,
                        name: r.get(1)?,
                        group_name: r.get(2)?,
                        release_date: r.get(3)?,
                        origin: r.get(4)?,
                    })
                },
            )
            .optional()?;
        Ok(rec)
    }

    pub fn status_summary(&self) -> Result<Value> {
        let sets: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM sets", [], |r| r.get(0))?;
        let sheets: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM sheets", [], |r| r.get(0))?;
        let labels: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM sheet_labels", [], |r| r.get(0))?;
        let imports: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM imports", [], |r| r.get(0))?;
        let fixtures: Vec<Value> = fixture_hashes()
            .into_iter()
            .map(|(path, sha, bytes)| json!({"path": path, "sha256": sha, "bytes": bytes}))
            .collect();
        let symbol_note = embedded_set_catalog().map(|c| c.symbol_note).unwrap_or_default();
        Ok(json!({
            "port": PORT_ID,
            "version": VERSION,
            "data_dir": self.data_dir.display().to_string(),
            "sets_count": sets,
            "sheets": sheets,
            "sheet_labels": labels,
            "imports": imports,
            "fixtures": fixtures,
            "layouts": LAYOUTS,
            "variants": VARIANTS,
            "page_sizes": PAGE_SIZES,
            "formats": FORMATS,
            "upstream": {
                "repo": UPSTREAM_REPO,
                "license": "GPL-3.0",
                "clean_room": true,
                "attribution": ATTRIBUTION,
            },
            "symbol_source": {
                "available": false,
                "asset": null,
                "note": symbol_note,
            },
            "source_policy": {
                "scraping": false,
                "network": false,
                "third_party_mirror": false,
                "external_font_cdn": false,
                "adobe_runtime": false,
                "runtime": "rust-single-binary",
                "data_sources": ["committed clean-room fixtures", "user-supplied files/imports"],
                "blocked_inputs": "Keyrune SVG glyph set (third-party GPL-3.0 artwork) and upstream PSD/PDF layout reference fixture are not copied; exact template parity blocked"
            },
            "provenance": "fixtures + imports + generated artifacts hashed in provenance.jsonl",
        }))
    }

    pub fn health_extra(&self) -> Result<Value> {
        let sets: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM sets", [], |r| r.get(0))?;
        let sheets: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM sheets", [], |r| r.get(0))?;
        let labels: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM sheet_labels", [], |r| r.get(0))?;
        Ok(json!({
            "sets": sets,
            "sheets": sheets,
            "sheet_labels": labels,
            "layouts": LAYOUTS.len(),
            "variants": VARIANTS.len(),
            "symbol_available": false,
            "api": "/api",
        }))
    }

    // --- catalog ---

    pub fn sets_list(
        &self,
        q: Option<&str>,
        group: Option<&str>,
        limit: Option<i64>,
        offset: Option<i64>,
    ) -> Result<Value> {
        let limit = validate_limit(limit, 100, 1000)?;
        let offset = validate_offset(offset)?;
        let q_lc = q.map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty());
        let g_lc = group
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty());
        let all = self.load_all_sets()?;
        let filtered: Vec<SetRecord> = all
            .into_iter()
            .filter(|s| {
                if let Some(q) = &q_lc {
                    let hay = format!("{} {} {}", s.code, s.name, s.group_name).to_lowercase();
                    if !hay.contains(q) {
                        return false;
                    }
                }
                if let Some(g) = &g_lc {
                    if s.group_name != *g {
                        return false;
                    }
                }
                true
            })
            .collect();
        let total = filtered.len() as i64;
        let page: Vec<Value> = filtered
            .iter()
            .skip(offset as usize)
            .take(limit as usize)
            .map(SetRecord::to_json)
            .collect();
        let symbol_note = embedded_set_catalog().map(|c| c.symbol_note).unwrap_or_default();
        Ok(json!({
            "count": page.len(),
            "total": total,
            "limit": limit,
            "offset": offset,
            "q": q,
            "group": group,
            "symbol_source": {
                "available": false,
                "asset": null,
                "note": symbol_note,
            },
            "sets": page,
        }))
    }

    pub fn set_detail(&self, code: &str) -> Result<Value> {
        let rec = self
            .load_set(code)?
            .ok_or_else(|| anyhow!("not_found: set code '{}' not found", code.trim()))?;
        let detail_line = format!(
            "{} - {}",
            group_display(&rec.group_name),
            rec.release_date
        );
        Ok(json!({
            "set": rec.to_json(),
            "label": {
                "code_line": rec.code.to_uppercase(),
                "name_line": rec.name,
                "detail_line": detail_line,
                "symbol_key": rec.code,
                "symbol_available": false,
            },
            "symbol_source": {
                "available": false,
                "asset": null,
                "note": embedded_set_catalog().map(|c| c.symbol_note).unwrap_or_default(),
            },
        }))
    }

    // --- layout / generate ---

    pub fn select_sets(&self, req: &GenerateRequest) -> Result<Vec<SetRecord>> {
        let all = self.load_all_sets()?;
        if req.all {
            if all.is_empty() {
                bail!("bad_query: no sets available");
            }
            return Ok(all);
        }
        let mut codes: Vec<String> = Vec::new();
        if let Some(s) = &req.set {
            let s = s.trim();
            if !s.is_empty() {
                codes.push(s.to_lowercase());
            }
        }
        if let Some(list) = &req.sets {
            for part in list.split(',') {
                let p = part.trim();
                if !p.is_empty() {
                    codes.push(p.to_lowercase());
                }
            }
        }
        if codes.is_empty() {
            bail!("bad_query: set, sets or all is required");
        }
        let mut unique = BTreeSet::new();
        let mut selected = Vec::new();
        for code in codes {
            if !unique.insert(code.clone()) {
                continue;
            }
            let rec = all
                .iter()
                .find(|s| s.code == code)
                .cloned()
                .ok_or_else(|| anyhow!("not_found: set code '{code}' not found"))?;
            selected.push(rec);
        }
        selected.sort_by(|a, b| {
            a.release_date
                .cmp(&b.release_date)
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| a.code.cmp(&b.code))
        });
        if selected.is_empty() {
            bail!("bad_query: no sets selected");
        }
        Ok(selected)
    }

    pub fn layout_for_request(&self, req: &GenerateRequest) -> Result<SheetLayout> {
        let sets = self.select_sets(req)?;
        build_layout(&sets, &req.options)
    }

    pub fn generate_bytes(&self, req: &GenerateRequest, format: &str) -> Result<(SheetLayout, Vec<u8>)> {
        let layout = self.layout_for_request(req)?;
        let bytes = render_layout(&layout, format)?;
        Ok((layout, bytes))
    }

    pub fn record_sheet(
        &mut self,
        layout: &SheetLayout,
        format: &str,
        bytes: &[u8],
        file_path: Option<&str>,
    ) -> Result<Value> {
        if !FORMATS.contains(&format) {
            bail!("bad_query: format must be pdf, svg or png (got '{format}')");
        }
        let sha = sha256_hex(bytes);
        let set_codes: Vec<String> = layout.labels.iter().map(|l| l.set_code.clone()).collect();
        let set_codes_json = serde_json::to_string(&set_codes)?;
        let first_code = layout
            .labels
            .first()
            .map(|l| l.set_code.clone())
            .unwrap_or_else(|| "empty".into());
        let name = format!(
            "{}-{}-{}-{}-{}p",
            layout.layout, layout.variant, layout.page_size, first_code, layout.pages
        );
        let options_json = serde_json::to_string(&layout.options.to_json())?;
        let id;
        {
            let tx = self.conn.transaction()?;
            tx.execute(
                "INSERT INTO sheets(name, format, layout, variant, page_size, orientation,
                    margin_pt, gutter_pt, cols, rows, per_page, label_width_pt, label_height_pt,
                    page_width_pt, page_height_pt, pages, set_codes_json, label_count, bytes,
                    sha256, file_path, options_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15,
                    ?16, ?17, ?18, ?19, ?20, ?21, ?22)",
                params![
                    name,
                    format,
                    layout.layout,
                    layout.variant,
                    layout.page_size,
                    layout.orientation,
                    layout.margin_pt,
                    layout.gutter_pt,
                    layout.cols,
                    layout.rows,
                    layout.per_page as i64,
                    layout.label_width_pt,
                    layout.label_height_pt,
                    layout.page_width_pt,
                    layout.page_height_pt,
                    layout.pages,
                    set_codes_json,
                    layout.labels.len() as i64,
                    bytes.len() as i64,
                    sha,
                    file_path,
                    options_json,
                ],
            )?;
            id = tx.last_insert_rowid();
            for l in &layout.labels {
                tx.execute(
                    "INSERT INTO sheet_labels(sheet_id, position, page, col, row, x_pt, y_pt,
                        width_pt, height_pt, set_code, set_name, code_line, name_line, detail_line,
                        symbol_key, symbol_available)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
                    params![
                        id,
                        l.position as i64,
                        l.page,
                        l.col,
                        l.row,
                        l.x_pt,
                        l.y_pt,
                        l.width_pt,
                        l.height_pt,
                        l.set_code,
                        l.set_name,
                        l.code_line,
                        l.name_line,
                        l.detail_line,
                        l.symbol_key,
                        if l.symbol_available { 1 } else { 0 },
                    ],
                )?;
            }
            tx.commit()?;
        }
        record_provenance(
            &self.data_dir,
            &format!("generate:{format}:{}:{}", layout.layout, layout.variant),
            &sha,
            bytes.len(),
        )?;
        Ok(json!({
            "id": id,
            "name": name,
            "format": format,
            "layout": layout.layout,
            "variant": layout.variant,
            "page_size": layout.page_size,
            "orientation": layout.orientation,
            "pages": layout.pages,
            "labels": layout.labels.len(),
            "sets": layout.set_count,
            "bytes": bytes.len() as i64,
            "sha256": sha,
            "file": file_path,
            "page_width_pt": round3(layout.page_width_pt),
            "page_height_pt": round3(layout.page_height_pt),
            "label_width_pt": round3(layout.label_width_pt),
            "label_height_pt": round3(layout.label_height_pt),
            "symbol_available": false,
            "attribution": ATTRIBUTION,
            "provenance_recorded": true,
        }))
    }

    pub fn generate_and_record(
        &mut self,
        req: &GenerateRequest,
        format: &str,
        file_path: Option<&str>,
    ) -> Result<(Vec<u8>, Value)> {
        let (layout, bytes) = self.generate_bytes(req, format)?;
        let summary = self.record_sheet(&layout, format, &bytes, file_path)?;
        Ok((bytes, summary))
    }

    // --- sheet history ---

    pub fn sheets_list(&self, limit: Option<i64>, offset: Option<i64>) -> Result<Value> {
        let limit = validate_limit(limit, 50, 500)?;
        let offset = validate_offset(offset)?;
        let total: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM sheets", [], |r| r.get(0))?;
        let mut stmt = self.conn.prepare(
            "SELECT id, name, format, layout, variant, page_size, orientation, pages,
                label_count, bytes, sha256, file_path, created_at
             FROM sheets ORDER BY id DESC LIMIT ?1 OFFSET ?2",
        )?;
        let rows = stmt.query_map(params![limit, offset], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "name": r.get::<_, String>(1)?,
                "format": r.get::<_, String>(2)?,
                "layout": r.get::<_, String>(3)?,
                "variant": r.get::<_, String>(4)?,
                "page_size": r.get::<_, String>(5)?,
                "orientation": r.get::<_, String>(6)?,
                "pages": r.get::<_, i64>(7)?,
                "labels": r.get::<_, i64>(8)?,
                "bytes": r.get::<_, i64>(9)?,
                "sha256": r.get::<_, String>(10)?,
                "file": r.get::<_, Option<String>>(11)?,
                "created_at": r.get::<_, String>(12)?,
            }))
        })?;
        let mut sheets = Vec::new();
        for row in rows {
            sheets.push(row?);
        }
        Ok(json!({
            "count": sheets.len(),
            "total": total,
            "limit": limit,
            "offset": offset,
            "sheets": sheets,
        }))
    }

    pub fn sheet_detail(&self, id: i64) -> Result<Value> {
        let sheet = self
            .conn
            .query_row(
                "SELECT id, name, format, layout, variant, page_size, orientation, margin_pt,
                    gutter_pt, cols, rows, per_page, label_width_pt, label_height_pt,
                    page_width_pt, page_height_pt, pages, set_codes_json, label_count, bytes,
                    sha256, file_path, options_json, created_at
                 FROM sheets WHERE id = ?1",
                [id],
                |r| {
                    Ok(json!({
                        "id": r.get::<_, i64>(0)?,
                        "name": r.get::<_, String>(1)?,
                        "format": r.get::<_, String>(2)?,
                        "layout": r.get::<_, String>(3)?,
                        "variant": r.get::<_, String>(4)?,
                        "page_size": r.get::<_, String>(5)?,
                        "orientation": r.get::<_, String>(6)?,
                        "margin_pt": round3(r.get::<_, f64>(7)?),
                        "gutter_pt": round3(r.get::<_, f64>(8)?),
                        "cols": r.get::<_, i64>(9)?,
                        "rows": r.get::<_, i64>(10)?,
                        "per_page": r.get::<_, i64>(11)?,
                        "label_width_pt": round3(r.get::<_, f64>(12)?),
                        "label_height_pt": round3(r.get::<_, f64>(13)?),
                        "page_width_pt": round3(r.get::<_, f64>(14)?),
                        "page_height_pt": round3(r.get::<_, f64>(15)?),
                        "pages": r.get::<_, i64>(16)?,
                        "set_codes": r.get::<_, String>(17)?,
                        "labels": r.get::<_, i64>(18)?,
                        "bytes": r.get::<_, i64>(19)?,
                        "sha256": r.get::<_, String>(20)?,
                        "file": r.get::<_, Option<String>>(21)?,
                        "options": r.get::<_, String>(22)?,
                        "created_at": r.get::<_, String>(23)?,
                    }))
                },
            )
            .optional()?
            .ok_or_else(|| anyhow!("not_found: sheet id {id} not found"))?;
        let mut stmt = self.conn.prepare(
            "SELECT position, page, col, row, x_pt, y_pt, width_pt, height_pt, set_code,
                set_name, code_line, name_line, detail_line, symbol_key, symbol_available
             FROM sheet_labels WHERE sheet_id = ?1 ORDER BY position",
        )?;
        let rows = stmt.query_map([id], |r| {
            Ok(json!({
                "position": r.get::<_, i64>(0)?,
                "page": r.get::<_, i64>(1)?,
                "col": r.get::<_, i64>(2)?,
                "row": r.get::<_, i64>(3)?,
                "x_pt": round3(r.get::<_, f64>(4)?),
                "y_pt": round3(r.get::<_, f64>(5)?),
                "width_pt": round3(r.get::<_, f64>(6)?),
                "height_pt": round3(r.get::<_, f64>(7)?),
                "set_code": r.get::<_, String>(8)?,
                "set_name": r.get::<_, String>(9)?,
                "code_line": r.get::<_, String>(10)?,
                "name_line": r.get::<_, String>(11)?,
                "detail_line": r.get::<_, String>(12)?,
                "symbol_key": r.get::<_, String>(13)?,
                "symbol_available": r.get::<_, bool>(14)?,
            }))
        })?;
        let mut labels = Vec::new();
        for row in rows {
            labels.push(row?);
        }
        let mut out = sheet;
        if let Some(obj) = out.as_object_mut() {
            obj.insert("label_rows".into(), Value::Array(labels));
        }
        Ok(out)
    }

    // --- import / export ---

    pub fn import_payload(&mut self, raw: &str, source: &str) -> Result<Value> {
        let bytes = raw.as_bytes();
        let value: Value = serde_json::from_str(raw)
            .map_err(|e| anyhow!("bad_request: invalid JSON: {e}"))?;
        let items = if let Some(arr) = value.as_array() {
            arr.clone()
        } else if let Some(arr) = value
            .as_object()
            .and_then(|o| o.get("sets"))
            .and_then(|v| v.as_array())
        {
            arr.clone()
        } else {
            bail!(
                "bad_request: payload must be a JSON array of sets or an object with a sets array"
            );
        };
        if items.is_empty() {
            bail!("bad_request: sets array is empty");
        }
        let total = items.len();
        let mut valid: Vec<SetInfo> = Vec::new();
        let mut errors: Vec<String> = Vec::new();
        for (i, item) in items.iter().enumerate() {
            let Some(obj) = item.as_object() else {
                errors.push(format!("set[{i}]: entry must be an object"));
                continue;
            };
            let code = obj
                .get("code")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_lowercase())
                .unwrap_or_default();
            if code.len() < 2
                || code.len() > 10
                || !code
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
            {
                errors.push(format!(
                    "set[{i}]: code must be 2-10 lowercase letters/digits"
                ));
                continue;
            }
            let name = obj
                .get("name")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .unwrap_or_default();
            if name.is_empty() {
                errors.push(format!("set[{i}] ({code}): name is required"));
                continue;
            }
            let group = obj
                .get("group")
                .or_else(|| obj.get("group_name"))
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_lowercase())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "expansion".into());
            if !group
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
            {
                errors.push(format!("set[{i}] ({code}): group has invalid characters"));
                continue;
            }
            let release_date = obj
                .get("release_date")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .unwrap_or_default();
            if !release_date.is_empty() && !validate_date(&release_date) {
                errors.push(format!(
                    "set[{i}] ({code}): release_date must be YYYY-MM-DD or empty"
                ));
                continue;
            }
            valid.push(SetInfo {
                code,
                name,
                group,
                release_date,
            });
        }
        if valid.is_empty() {
            bail!("bad_request: no valid sets in payload: {}", errors.join("; "));
        }
        let sha = sha256_hex(bytes);
        let mut inserted = 0i64;
        let mut updated = 0i64;
        {
            let tx = self.conn.transaction()?;
            for s in &valid {
                let existing: Option<String> = tx
                    .query_row("SELECT code FROM sets WHERE code = ?1", [&s.code], |r| {
                        r.get(0)
                    })
                    .optional()?;
                if existing.is_some() {
                    updated += 1;
                } else {
                    inserted += 1;
                }
                tx.execute(
                    "INSERT INTO sets(code, name, group_name, release_date, origin)
                     VALUES (?1, ?2, ?3, ?4, 'import')
                     ON CONFLICT(code) DO UPDATE SET name = excluded.name,
                        group_name = excluded.group_name, release_date = excluded.release_date,
                        origin = 'import', updated_at = datetime('now')",
                    params![s.code, s.name, s.group, s.release_date],
                )?;
            }
            tx.execute(
                "INSERT INTO imports(source, sha256, bytes, imported, skipped)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    source,
                    sha,
                    bytes.len() as i64,
                    valid.len() as i64,
                    errors.len() as i64,
                ],
            )?;
            tx.commit()?;
        }
        record_provenance(
            &self.data_dir,
            &format!("import:{source}"),
            &sha,
            bytes.len(),
        )?;
        let sets_count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM sets", [], |r| r.get(0))?;
        Ok(json!({
            "source": source,
            "sha256": sha,
            "bytes": bytes.len() as i64,
            "total": total,
            "imported": valid.len(),
            "inserted": inserted,
            "updated": updated,
            "skipped": errors.len(),
            "errors": errors,
            "provenance_recorded": true,
            "sets_count": sets_count,
        }))
    }

    pub fn export_sets_json(&self) -> Result<Value> {
        let sets = self.load_all_sets()?;
        Ok(Value::Array(sets.iter().map(SetRecord::to_json).collect()))
    }
}

fn validate_date(s: &str) -> bool {
    if s.len() != 10 {
        return false;
    }
    let b = s.as_bytes();
    if b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    b.iter().enumerate().all(|(i, c)| {
        if i == 4 || i == 7 {
            *c == b'-'
        } else {
            c.is_ascii_digit()
        }
    })
}

fn validate_limit(limit: Option<i64>, default: i64, max: i64) -> Result<i64> {
    match limit {
        None => Ok(default),
        Some(v) if v < 0 => bail!("bad_query: limit must be non-negative"),
        Some(v) if v > max => bail!("bad_query: limit must be at most {max}"),
        Some(v) => Ok(v),
    }
}

fn validate_offset(offset: Option<i64>) -> Result<i64> {
    match offset {
        None => Ok(0),
        Some(v) if v < 0 => bail!("bad_query: offset must be non-negative"),
        Some(v) => Ok(v),
    }
}

#[cfg(test)]
mod tests;

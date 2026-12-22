//! SQLite-backed store for P36: cards, templates, import/export and provenance.

use crate::render::{render_png, render_png_image, render_svg, resolve_font};
use crate::{
    fixture_cards, fixture_fonts, fixture_templates, mana_symbol_catalog, slugify, CardSpec,
    FontAsset, PortError, PortResult, Template, FIXTURE_CARDS, FIXTURE_FONTS, FIXTURE_TEMPLATES,
    MIGRATION_SQL, PORT_ID,
};
use port_core::{open_db, record_provenance, sha256_hex};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

pub const STATE_SCHEMA: &str = "port-p36-cardconjurer.state.v1";

#[derive(Clone, Debug)]
pub struct CardRecord {
    pub id: i64,
    pub slug: String,
    pub name: String,
    pub spec: CardSpec,
    pub template_id: Option<String>,
    pub font_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl CardRecord {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "slug": self.slug,
            "name": self.name,
            "spec": self.spec,
            "template_id": self.template_id,
            "font_id": self.font_id,
            "created_at": self.created_at,
            "updated_at": self.updated_at,
            "render": {
                "svg": format!("/api/cards/{}/render?format=svg", self.id),
                "png": format!("/api/cards/{}/render?format=png", self.id),
                "pdf": format!("/api/cards/{}/render?format=pdf", self.id),
            }
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct CardQuery {
    pub q: Option<String>,
    pub frame: Option<String>,
    pub style: Option<String>,
    pub border: Option<String>,
    pub template: Option<String>,
    pub font: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

pub struct App {
    pub conn: Connection,
    pub data_dir: PathBuf,
}

fn db_err(context: &str) -> impl Fn(rusqlite::Error) -> PortError + '_ {
    move |e| PortError::new("db_error", format!("{context}: {e}"))
}

fn core_err(e: anyhow::Error) -> PortError {
    PortError::new("db_error", format!("{e:#}"))
}

impl App {
    pub fn open(data_dir: &Path) -> PortResult<App> {
        if !data_dir.exists() {
            fs::create_dir_all(data_dir).map_err(|e| {
                PortError::new("io_error", format!("create data dir {}: {e}", data_dir.display()))
            })?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(data_dir, fs::Permissions::from_mode(0o700));
            }
        }
        let conn = open_db(data_dir, &[("0001_init", MIGRATION_SQL)]).map_err(core_err)?;
        let mut app = App {
            conn,
            data_dir: data_dir.to_path_buf(),
        };
        app.seed_if_empty()?;
        Ok(app)
    }

    fn seed_if_empty(&mut self) -> PortResult<()> {
        let cards_empty: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0))
            .map_err(db_err("count cards"))?;
        let templates_empty: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM templates", [], |r| r.get(0))
            .map_err(db_err("count templates"))?;
        if templates_empty == 0 {
            let templates = fixture_templates()?;
            let tx = self.conn.unchecked_transaction().map_err(db_err("begin"))?;
            for t in &templates {
                insert_template_row(&tx, t, true)?;
            }
            tx.commit().map_err(db_err("commit templates"))?;
            record_provenance(
                &self.data_dir,
                "embedded:fixtures/templates.json",
                &sha256_hex(FIXTURE_TEMPLATES.as_bytes()),
                FIXTURE_TEMPLATES.len(),
            )
            .map_err(core_err)?;
        }
        if cards_empty == 0 {
            let cards = fixture_cards()?;
            let tx = self.conn.unchecked_transaction().map_err(db_err("begin"))?;
            let mut existing: HashSet<String> = HashSet::new();
            for c in &cards {
                let slug = unique_slug(&tx, &slugify(&c.name), &mut existing)?;
                insert_card_row(&tx, &slug, c)?;
            }
            tx.commit().map_err(db_err("commit cards"))?;
            record_provenance(
                &self.data_dir,
                "embedded:fixtures/cards.json",
                &sha256_hex(FIXTURE_CARDS.as_bytes()),
                FIXTURE_CARDS.len(),
            )
            .map_err(core_err)?;
            record_provenance(
                &self.data_dir,
                "embedded:fixtures/fonts.json",
                &sha256_hex(FIXTURE_FONTS.as_bytes()),
                FIXTURE_FONTS.len(),
            )
            .map_err(core_err)?;
        }
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Cards
    // -----------------------------------------------------------------------

    pub fn cards_count(&self) -> PortResult<i64> {
        self.conn
            .query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0))
            .map_err(db_err("count cards"))
    }

    pub fn templates_count(&self) -> PortResult<i64> {
        self.conn
            .query_row("SELECT COUNT(*) FROM templates", [], |r| r.get(0))
            .map_err(db_err("count templates"))
    }

    fn card_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<CardRecord> {
        let spec_json: String = row.get(3)?;
        let spec: CardSpec = serde_json::from_str(&spec_json).unwrap_or_default();
        Ok(CardRecord {
            id: row.get(0)?,
            slug: row.get(1)?,
            name: row.get(2)?,
            spec,
            template_id: row.get(4)?,
            font_id: row.get(5)?,
            created_at: row.get(6)?,
            updated_at: row.get(7)?,
        })
    }

    pub fn get_card(&self, selector: &str) -> PortResult<Option<CardRecord>> {
        let mut rec: Option<CardRecord> = None;
        if let Ok(id) = selector.parse::<i64>() {
            rec = self
                .conn
                .query_row(
                    "SELECT id, slug, name, spec_json, template_id, font_id, created_at, updated_at
                     FROM cards WHERE id = ?1",
                    [id],
                    Self::card_from_row,
                )
                .optional()
                .map_err(db_err("get card"))?;
        }
        if rec.is_none() {
            rec = self
                .conn
                .query_row(
                    "SELECT id, slug, name, spec_json, template_id, font_id, created_at, updated_at
                     FROM cards WHERE slug = ?1",
                    [selector.to_ascii_lowercase()],
                    Self::card_from_row,
                )
                .optional()
                .map_err(db_err("get card"))?;
        }
        if rec.is_none() {
            let slug = slugify(selector);
            rec = self
                .conn
                .query_row(
                    "SELECT id, slug, name, spec_json, template_id, font_id, created_at, updated_at
                     FROM cards WHERE slug = ?1",
                    [slug],
                    Self::card_from_row,
                )
                .optional()
                .map_err(db_err("get card"))?;
        }
        Ok(rec)
    }

    pub fn list_cards(&self, query: &CardQuery) -> PortResult<(usize, Vec<CardRecord>)> {
        let limit = query.limit.unwrap_or(100);
        let offset = query.offset.unwrap_or(0);
        if limit < 0 || limit > 1000 || offset < 0 {
            return Err(PortError::new(
                "bad_query",
                "limit must be 0..1000 and offset >= 0",
            ));
        }
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, slug, name, spec_json, template_id, font_id, created_at, updated_at
                 FROM cards ORDER BY id ASC",
            )
            .map_err(db_err("prepare cards"))?;
        let rows = stmt
            .query_map([], Self::card_from_row)
            .map_err(db_err("query cards"))?;
        let mut all = Vec::new();
        for row in rows {
            all.push(row.map_err(db_err("card row"))?);
        }
        let q = query.q.as_ref().map(|s| s.to_ascii_lowercase());
        let filtered: Vec<CardRecord> = all
            .into_iter()
            .filter(|r| {
                if let Some(q) = &q {
                    let hay = format!(
                        "{} {} {} {}",
                        r.name, r.slug, r.spec.type_line, r.spec.set_code
                    )
                    .to_ascii_lowercase();
                    if !hay.contains(q) {
                        return false;
                    }
                }
                if let Some(f) = &query.frame {
                    if !r.spec.frame.eq_ignore_ascii_case(f) {
                        return false;
                    }
                }
                if let Some(s) = &query.style {
                    if !r.spec.frame_style.eq_ignore_ascii_case(s) {
                        return false;
                    }
                }
                if let Some(b) = &query.border {
                    if !r.spec.border.eq_ignore_ascii_case(b) {
                        return false;
                    }
                }
                if let Some(t) = &query.template {
                    if r.template_id.as_deref() != Some(t.as_str()) {
                        return false;
                    }
                }
                if let Some(f) = &query.font {
                    if r.font_id.as_deref() != Some(f.as_str()) {
                        return false;
                    }
                }
                true
            })
            .collect();
        let total = filtered.len();
        let start = (offset as usize).min(total);
        let end = (start + limit as usize).min(total);
        Ok((total, filtered[start..end].to_vec()))
    }

    pub fn cards_value(&self, query: &CardQuery) -> PortResult<Value> {
        let (total, cards) = self.list_cards(query)?;
        let items: Vec<Value> = cards.iter().map(|c| c.to_json()).collect();
        Ok(json!({
            "total": total,
            "count": items.len(),
            "limit": query.limit.unwrap_or(100),
            "offset": query.offset.unwrap_or(0),
            "cards": items
        }))
    }

    pub fn create_card(&mut self, spec: &CardSpec) -> PortResult<CardRecord> {
        spec.validate()?;
        let base = slugify(&spec.name);
        let mut existing: HashSet<String> = HashSet::new();
        let slug = unique_slug(&self.conn, &base, &mut existing)?;
        insert_card_row(&self.conn, &slug, spec)?;
        let rec = self
            .get_card(&slug)?
            .ok_or_else(|| PortError::new("db_error", "created card disappeared"))?;
        let raw = serde_json::to_string(spec).unwrap_or_default();
        record_provenance(
            &self.data_dir,
            &format!("card:create:{slug}"),
            &sha256_hex(raw.as_bytes()),
            raw.len(),
        )
        .map_err(core_err)?;
        Ok(rec)
    }

    pub fn update_card(&mut self, selector: &str, spec: &CardSpec) -> PortResult<Option<CardRecord>> {
        spec.validate()?;
        let Some(existing) = self.get_card(selector)? else {
            return Ok(None);
        };
        let spec_json = serde_json::to_string(spec)
            .map_err(|e| PortError::new("bad_request", format!("serialize spec: {e}")))?;
        self.conn
            .execute(
                "UPDATE cards SET name = ?1, spec_json = ?2, template_id = ?3, font_id = ?4,
                 updated_at = datetime('now') WHERE id = ?5",
                params![
                    spec.name.trim(),
                    spec_json,
                    spec.template,
                    spec.font,
                    existing.id
                ],
            )
            .map_err(db_err("update card"))?;
        let rec = self.get_card(&existing.slug)?;
        record_provenance(
            &self.data_dir,
            &format!("card:update:{}", existing.slug),
            &sha256_hex(spec_json.as_bytes()),
            spec_json.len(),
        )
        .map_err(core_err)?;
        Ok(rec)
    }

    pub fn delete_card(&mut self, selector: &str) -> PortResult<bool> {
        let Some(existing) = self.get_card(selector)? else {
            return Ok(false);
        };
        self.conn
            .execute("DELETE FROM cards WHERE id = ?1", [existing.id])
            .map_err(db_err("delete card"))?;
        record_provenance(
            &self.data_dir,
            &format!("card:delete:{}", existing.slug),
            &sha256_hex(existing.slug.as_bytes()),
            existing.slug.len(),
        )
        .map_err(core_err)?;
        Ok(true)
    }

    // -----------------------------------------------------------------------
    // Templates
    // -----------------------------------------------------------------------

    fn template_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Template> {
        let art_json: Option<String> = row.get(6)?;
        let text_json: Option<String> = row.get(7)?;
        Ok(Template {
            id: row.get(0)?,
            name: row.get(1)?,
            frame_style: row.get(2)?,
            border: row.get(3)?,
            description: row.get(4)?,
            frame: row.get(5)?,
            title_y: row.get(8)?,
            art_box: art_json.and_then(|s| serde_json::from_str(&s).ok()),
            text_box: text_json.and_then(|s| serde_json::from_str(&s).ok()),
            accent: row.get(9)?,
            font: row.get(10)?,
            built_in: row.get::<_, i64>(11)? != 0,
        })
    }

    pub fn list_templates(&self) -> PortResult<Vec<Template>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, name, frame_style, border, description, frame, art_box_json,
                        text_box_json, title_y, accent, font, built_in
                 FROM templates ORDER BY built_in DESC, id ASC",
            )
            .map_err(db_err("prepare templates"))?;
        let rows = stmt
            .query_map([], Self::template_from_row)
            .map_err(db_err("query templates"))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(db_err("template row"))?);
        }
        Ok(out)
    }

    pub fn get_template(&self, id: &str) -> PortResult<Option<Template>> {
        self.conn
            .query_row(
                "SELECT id, name, frame_style, border, description, frame, art_box_json,
                        text_box_json, title_y, accent, font, built_in
                 FROM templates WHERE id = ?1",
                [id],
                Self::template_from_row,
            )
            .optional()
            .map_err(db_err("get template"))
    }

    pub fn create_template(&mut self, input: &Template) -> PortResult<Template> {
        let mut t = input.clone();
        t.id = if t.id.trim().is_empty() {
            slugify(&t.name)
        } else {
            t.id.trim().to_string()
        };
        if !crate::is_slug(&t.id) {
            return Err(PortError::new(
                "bad_template",
                "template id must be a lowercase slug",
            ));
        }
        t.built_in = false;
        t.validate()?;
        if self.get_template(&t.id)?.is_some() {
            return Err(PortError::new(
                "template_exists",
                format!("template `{}` already exists", t.id),
            ));
        }
        insert_template_row(&self.conn, &t, false)?;
        let raw = serde_json::to_string(&t).unwrap_or_default();
        record_provenance(
            &self.data_dir,
            &format!("template:create:{}", t.id),
            &sha256_hex(raw.as_bytes()),
            raw.len(),
        )
        .map_err(core_err)?;
        self.get_template(&t.id)?
            .ok_or_else(|| PortError::new("db_error", "created template disappeared"))
    }

    pub fn update_template(&mut self, id: &str, input: &Template) -> PortResult<Option<Template>> {
        let Some(existing) = self.get_template(id)? else {
            return Ok(None);
        };
        if existing.built_in {
            return Err(PortError::new(
                "builtin_template_read_only",
                format!("built-in template `{id}` is read-only; create a custom template instead"),
            ));
        }
        let mut t = input.clone();
        t.id = id.to_string();
        t.built_in = false;
        t.validate()?;
        let art = t
            .art_box
            .as_ref()
            .map(|r| serde_json::to_string(r).unwrap_or_default());
        let text = t
            .text_box
            .as_ref()
            .map(|r| serde_json::to_string(r).unwrap_or_default());
        self.conn
            .execute(
                "UPDATE templates SET name = ?1, frame_style = ?2, border = ?3, description = ?4,
                 frame = ?5, art_box_json = ?6, text_box_json = ?7, title_y = ?8, accent = ?9,
                 font = ?10, built_in = 0, updated_at = datetime('now') WHERE id = ?11",
                params![
                    t.name, t.frame_style, t.border, t.description, t.frame, art, text, t.title_y,
                    t.accent, t.font, id
                ],
            )
            .map_err(db_err("update template"))?;
        let raw = serde_json::to_string(&t).unwrap_or_default();
        record_provenance(
            &self.data_dir,
            &format!("template:update:{id}"),
            &sha256_hex(raw.as_bytes()),
            raw.len(),
        )
        .map_err(core_err)?;
        self.get_template(id)
    }

    pub fn delete_template(&mut self, id: &str) -> PortResult<bool> {
        let Some(existing) = self.get_template(id)? else {
            return Ok(false);
        };
        if existing.built_in {
            return Err(PortError::new(
                "builtin_template_read_only",
                format!("built-in template `{id}` is read-only; custom templates only may be deleted"),
            ));
        }
        self.conn
            .execute("DELETE FROM templates WHERE id = ?1", [id])
            .map_err(db_err("delete template"))?;
        record_provenance(
            &self.data_dir,
            &format!("template:delete:{id}"),
            &sha256_hex(id.as_bytes()),
            id.len(),
        )
        .map_err(core_err)?;
        Ok(true)
    }

    // -----------------------------------------------------------------------
    // Import / export
    // -----------------------------------------------------------------------

    pub fn export_state(&self) -> PortResult<Value> {
        let (_, cards) = self.list_cards(&CardQuery {
            limit: Some(1000),
            offset: Some(0),
            ..Default::default()
        })?;
        let templates = self.list_templates()?;
        let specs: Vec<CardSpec> = cards.iter().map(|c| c.spec.clone()).collect();
        Ok(json!({
            "schema": STATE_SCHEMA,
            "port": PORT_ID,
            "cards": specs,
            "templates": templates,
            "card_count": specs.len(),
            "template_count": templates.len()
        }))
    }

    pub fn import_payload(&mut self, raw: &str, source: &str) -> PortResult<Value> {
        let trimmed = raw.trim();
        let value: Value = serde_json::from_str(trimmed).map_err(|e| {
            PortError::new("bad_request", format!("invalid JSON payload: {e}"))
        })?;
        let mut card_values: Vec<Value> = Vec::new();
        let mut template_values: Vec<Value> = Vec::new();
        let mut is_state = false;
        if let Some(arr) = value.as_array() {
            card_values = arr.clone();
        } else if let Some(obj) = value.as_object() {
            if obj.get("schema").and_then(|v| v.as_str()) == Some(STATE_SCHEMA) {
                is_state = true;
                if let Some(arr) = obj.get("cards").and_then(|v| v.as_array()) {
                    card_values = arr.clone();
                }
                if let Some(arr) = obj.get("templates").and_then(|v| v.as_array()) {
                    template_values = arr.clone();
                }
            } else if let Some(arr) = obj.get("cards").and_then(|v| v.as_array()) {
                card_values = arr.clone();
                if let Some(arr) = obj.get("templates").and_then(|v| v.as_array()) {
                    template_values = arr.clone();
                }
            } else if let Some(spec) = obj.get("spec") {
                card_values.push(spec.clone());
            } else if obj.get("name").is_some() {
                card_values.push(value.clone());
            } else {
                return Err(PortError::new(
                    "bad_request",
                    "payload must be a card array, {cards:[...]}, {spec:{...}}, a single card spec, or the exported state schema",
                ));
            }
        } else {
            return Err(PortError::new("bad_request", "unsupported JSON payload"));
        }
        let mut cards = Vec::new();
        for (i, v) in card_values.iter().enumerate() {
            let spec: CardSpec = serde_json::from_value(v.clone()).map_err(|e| {
                PortError::new("bad_request", format!("card[{i}] does not match CardSpec: {e}"))
            })?;
            spec.validate()
                .map_err(|e| PortError::new("bad_request", format!("card[{i}]: {}", e.message)))?;
            cards.push(spec);
        }
        let mut templates = Vec::new();
        for (i, v) in template_values.iter().enumerate() {
            let t: Template = serde_json::from_value(v.clone()).map_err(|e| {
                PortError::new(
                    "bad_request",
                    format!("template[{i}] does not match Template: {e}"),
                )
            })?;
            t.validate()
                .map_err(|e| PortError::new("bad_request", format!("template[{i}]: {}", e.message)))?;
            templates.push(t);
        }
        let mut inserted = 0usize;
        let mut updated = 0usize;
        let mut skipped = 0usize;
        let tx = self.conn.unchecked_transaction().map_err(db_err("begin import"))?;
        for t in &templates {
            let id = if t.id.trim().is_empty() {
                slugify(&t.name)
            } else {
                t.id.clone()
            };
            if let Some(existing) = self.get_template(&id)? {
                if existing.built_in || t.built_in {
                    skipped += 1;
                    continue;
                }
                let mut upd = t.clone();
                upd.id = id.clone();
                upd.built_in = false;
                let art = upd
                    .art_box
                    .as_ref()
                    .map(|r| serde_json::to_string(r).unwrap_or_default());
                let text = upd
                    .text_box
                    .as_ref()
                    .map(|r| serde_json::to_string(r).unwrap_or_default());
                tx.execute(
                    "UPDATE templates SET name = ?1, frame_style = ?2, border = ?3, description = ?4,
                     frame = ?5, art_box_json = ?6, text_box_json = ?7, title_y = ?8, accent = ?9,
                     font = ?10, updated_at = datetime('now') WHERE id = ?11",
                    params![
                        upd.name, upd.frame_style, upd.border, upd.description, upd.frame, art, text,
                        upd.title_y, upd.accent, upd.font, id
                    ],
                )
                .map_err(db_err("update template import"))?;
                updated += 1;
            } else {
                let mut tpl = t.clone();
                tpl.id = id;
                tpl.built_in = false;
                insert_template_row(&tx, &tpl, false)?;
                inserted += 1;
            }
        }
        let mut card_inserted = 0usize;
        let mut card_updated = 0usize;
        let mut existing_slugs: HashSet<String> = HashSet::new();
        for spec in &cards {
            let base = slugify(&spec.name);
            let found: Option<i64> = tx
                .query_row(
                    "SELECT id FROM cards WHERE slug = ?1",
                    [&base],
                    |r| r.get(0),
                )
                .optional()
                .map_err(db_err("lookup import card"))?;
            if let Some(id) = found {
                let spec_json = serde_json::to_string(spec)
                    .map_err(|e| PortError::new("bad_request", format!("serialize: {e}")))?;
                tx.execute(
                    "UPDATE cards SET name = ?1, spec_json = ?2, template_id = ?3, font_id = ?4,
                     updated_at = datetime('now') WHERE id = ?5",
                    params![spec.name.trim(), spec_json, spec.template, spec.font, id],
                )
                .map_err(db_err("update imported card"))?;
                card_updated += 1;
            } else {
                let slug = unique_slug(&tx, &base, &mut existing_slugs)?;
                insert_card_row(&tx, &slug, spec)?;
                card_inserted += 1;
            }
        }
        let sha = sha256_hex(raw.as_bytes());
        tx.execute(
            "INSERT INTO imports (source, sha256, bytes, cards, templates)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                source,
                sha,
                raw.len() as i64,
                (card_inserted + card_updated) as i64,
                (inserted + updated) as i64
            ],
        )
        .map_err(db_err("insert import"))?;
        tx.commit().map_err(db_err("commit import"))?;
        record_provenance(&self.data_dir, source, &sha, raw.len()).map_err(core_err)?;
        let _ = is_state;
        Ok(json!({
            "object": "import_summary",
            "source": source,
            "sha256": sha,
            "bytes": raw.len(),
            "imported": card_inserted + card_updated + inserted + updated,
            "inserted": card_inserted,
            "updated": card_updated,
            "skipped": skipped,
            "cards": card_inserted + card_updated,
            "templates": inserted + updated,
            "card_inserted": card_inserted,
            "card_updated": card_updated,
            "template_inserted": inserted,
            "template_updated": updated,
            "provenance_recorded": true
        }))
    }

    pub fn imports_count(&self) -> PortResult<i64> {
        self.conn
            .query_row("SELECT COUNT(*) FROM imports", [], |r| r.get(0))
            .map_err(db_err("count imports"))
    }

    // -----------------------------------------------------------------------
    // Rendering helpers
    // -----------------------------------------------------------------------

    pub fn resolve_render_inputs(
        &self,
        spec: &CardSpec,
        template_override: Option<&str>,
        font_override: Option<&str>,
    ) -> PortResult<(Option<Template>, Option<FontAsset>)> {
        let template = match template_override {
            Some(id) => Some(self.get_template(id)?.ok_or_else(|| {
                PortError::new("template_not_found", format!("no template `{id}`"))
            })?),
            None => match &spec.template {
                Some(id) => Some(self.get_template(id)?.ok_or_else(|| {
                    PortError::new("template_not_found", format!("no template `{id}`"))
                })?),
                None => None,
            },
        };
        let font = match font_override {
            Some(id) => Some(resolve_font(Some(id))?),
            None => match &spec.font {
                Some(id) => Some(resolve_font(Some(id))?),
                None => None,
            },
        };
        Ok((template, font))
    }

    pub fn render_spec(
        &self,
        spec: &CardSpec,
        format: &str,
        template_override: Option<&str>,
        font_override: Option<&str>,
    ) -> PortResult<(String, Vec<u8>)> {
        spec.validate()?;
        let (tpl, font) = self.resolve_render_inputs(spec, template_override, font_override)?;
        match format {
            "svg" => Ok((
                "image/svg+xml".to_string(),
                render_svg(spec, tpl.as_ref(), font.as_ref())?.into_bytes(),
            )),
            "png" => Ok((
                "image/png".to_string(),
                render_png(spec, tpl.as_ref(), font.as_ref())?,
            )),
            "pdf" => {
                let img = render_png_image(spec, tpl.as_ref(), font.as_ref())?;
                Ok((
                    "application/pdf".to_string(),
                    crate::pdf::single_card_pdf(&[img])?,
                ))
            }
            other => Err(PortError::new(
                "bad_format",
                format!("format `{other}` must be svg, png or pdf"),
            )),
        }
    }

    pub fn render_card(
        &self,
        selector: &str,
        format: &str,
        font_override: Option<&str>,
    ) -> PortResult<(CardRecord, String, Vec<u8>)> {
        let rec = self
            .get_card(selector)?
            .ok_or_else(|| PortError::new("not_found", format!("no card `{selector}`")))?;
        let (mime, bytes) = self.render_spec(&rec.spec, format, None, font_override)?;
        Ok((rec, mime, bytes))
    }

    pub fn render_spec_image(
        &self,
        spec: &CardSpec,
        template_override: Option<&str>,
        font_override: Option<&str>,
    ) -> PortResult<crate::render::RgbImage> {
        spec.validate()?;
        let (tpl, font) = self.resolve_render_inputs(spec, template_override, font_override)?;
        render_png_image(spec, tpl.as_ref(), font.as_ref())
    }

    pub fn sheet_pdf_for_specs(
        &self,
        specs: &[CardSpec],
        template_override: Option<&str>,
        font_override: Option<&str>,
    ) -> PortResult<Vec<u8>> {
        if specs.is_empty() {
            return Err(PortError::new(
                "empty_sheet",
                "provide card ids or specs for the sheet",
            ));
        }
        let mut images = Vec::new();
        for s in specs {
            images.push(self.render_spec_image(s, template_override, font_override)?);
        }
        crate::pdf::sheet_pdf(&images)
    }

    pub fn sheet_pdf_for_ids(
        &self,
        selectors: &[String],
        template_override: Option<&str>,
        font_override: Option<&str>,
    ) -> PortResult<Vec<u8>> {
        let mut specs = Vec::new();
        for sel in selectors {
            let rec = self
                .get_card(sel.trim())?
                .ok_or_else(|| PortError::new("not_found", format!("no card `{sel}`")))?;
            specs.push(rec.spec);
        }
        self.sheet_pdf_for_specs(&specs, template_override, font_override)
    }

    pub fn provenance_entries(&self) -> PortResult<Vec<Value>> {
        let path = self.data_dir.join("provenance.jsonl");
        let mut entries = Vec::new();
        if path.exists() {
            let raw = fs::read_to_string(&path)
                .map_err(|e| PortError::new("io_error", format!("read provenance: {e}")))?;
            for line in raw.lines().filter(|l| !l.trim().is_empty()) {
                if let Ok(v) = serde_json::from_str::<Value>(line) {
                    entries.push(v);
                }
            }
        }
        Ok(entries)
    }

    pub fn provenance_value(&self) -> PortResult<Value> {
        let entries = self.provenance_entries()?;
        Ok(json!({"count": entries.len(), "entries": entries}))
    }

    pub fn status_value(&self) -> PortResult<Value> {
        let cards = self.cards_count()?;
        let templates = self.templates_count()?;
        let fonts = fixture_fonts()?;
        let symbols = mana_symbol_catalog();
        let imports = self.imports_count()?;
        Ok(json!({
            "object": "status",
            "port": PORT_ID,
            "version": port_core::VERSION,
            "runtime": "rust-single-binary",
            "data_dir": self.data_dir.display().to_string(),
            "cards": cards,
            "templates": templates,
            "custom_templates": templates.saturating_sub(fixture_templates()?.len() as i64),
            "fonts": fonts.len(),
            "mana_symbols": symbols.len(),
            "imports": imports,
            "fixtures": crate::embedded_fixture_hashes(),
            "features": {
                "frames": ["creature","instant","sorcery","enchantment","artifact","planeswalker","land","battle","dfc","token","saga"],
                "styles": ["classic","modern"],
                "borders": ["black","white","silver","gold","borderless"],
                "mana_kinds": ["generic","color","hybrid","phyrexian","x","energy"],
                "exports": ["svg","png","pdf","sheet_pdf"],
                "art_upload": ["image/png","image/svg+xml"],
                "template_editor": true,
                "font_assets": true,
                "embedded_ui": true,
                "headless": true,
                "http": true
            },
            "source_policy": {
                "network": false,
                "scraping": false,
                "js_runtime": false,
                "node_runtime": false,
                "upstream_code_copied": false,
                "upstream_template_art_copied": false,
                "wotc_mana_art_copied": false,
                "runtime": "rust-single-binary"
            },
            "attribution": crate::ATTRIBUTION,
            "assumptions": crate::ASSUMPTIONS
        }))
    }
}

fn unique_slug(
    conn: &Connection,
    base: &str,
    in_batch: &mut HashSet<String>,
) -> PortResult<String> {
    let mut n = 1usize;
    loop {
        let candidate = if n == 1 {
            base.to_string()
        } else {
            format!("{base}-{n}")
        };
        if in_batch.contains(&candidate) {
            n += 1;
            continue;
        }
        let exists: Option<i64> = conn
            .query_row("SELECT id FROM cards WHERE slug = ?1", [&candidate], |r| r.get(0))
            .optional()
            .map_err(db_err("slug lookup"))?;
        if exists.is_none() {
            in_batch.insert(candidate.clone());
            return Ok(candidate);
        }
        n += 1;
    }
}

fn insert_card_row(conn: &Connection, slug: &str, spec: &CardSpec) -> PortResult<()> {
    let spec_json = serde_json::to_string(spec)
        .map_err(|e| PortError::new("bad_request", format!("serialize spec: {e}")))?;
    conn.execute(
        "INSERT INTO cards (slug, name, spec_json, template_id, font_id) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![slug, spec.name.trim(), spec_json, spec.template, spec.font],
    )
    .map_err(db_err("insert card"))?;
    Ok(())
}

fn insert_template_row(conn: &Connection, t: &Template, built_in: bool) -> PortResult<()> {
    let art = t
        .art_box
        .as_ref()
        .map(|r| serde_json::to_string(r).unwrap_or_default());
    let text = t
        .text_box
        .as_ref()
        .map(|r| serde_json::to_string(r).unwrap_or_default());
    conn.execute(
        "INSERT INTO templates (id, name, frame_style, border, description, frame, art_box_json,
            text_box_json, title_y, accent, font, built_in)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            t.id,
            t.name,
            t.frame_style,
            t.border,
            t.description,
            t.frame,
            art,
            text,
            t.title_y,
            t.accent,
            t.font,
            if built_in || t.built_in { 1 } else { 0 }
        ],
    )
    .map_err(db_err("insert template"))?;
    Ok(())
}

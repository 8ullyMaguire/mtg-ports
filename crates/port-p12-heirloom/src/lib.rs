//! P12 — clean-room single-binary parity port of 8ullyMaguire Heirloom v1 + v2.
//!
//! Heirloom v1 is a per-rarity price legality format (MTGO caps, paper EUR variant,
//! one cheap eligible printing makes a card legal, promo/precon evaluated at original
//! highest rarity, monthly frozen legality snapshots, trend vs low/high price views).
//! Heirloom v2 is a Flask/SQLAlchemy site whose per-card `heirloom_legal` flag is
//! `usd <= 0.5 and tix <= 0.2` over the lowest price seen across sets, with per-set
//! prices and price history.
//!
//! Data comes only from the embedded clean-room synthetic fixture or user imports.
//! No scraping, no network, no PHP/Python/MySQL runtime, no invented upstream claims.

use anyhow::{anyhow, bail, Context, Result};
use port_core::{open_db, record_provenance, sha256_hex, VERSION};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

pub const PORT_ID: &str = "p12-heirloom";
pub const FIXTURE_MONTH: &str = "2026-12";
pub const DEFAULT_V1_POLICY: &str = "v1-mtgo";
pub const V2_USD_CAP: f64 = 0.5;
pub const V2_TIX_CAP: f64 = 0.2;

const FIXTURE_PRICEBOOK: &[u8] = include_bytes!("../fixtures/pricebook.json");
const FIXTURE_DECK: &[u8] = include_bytes!("../fixtures/deck-sample.txt");
const MIGRATION_INIT: &str = include_str!("../migrations/0001_init.sql");

const V1_MTGO_CAPS: &[(&str, Option<f64>)] = &[
    ("Basic Land", None),
    ("Common", Some(0.05)),
    ("Uncommon", Some(0.10)),
    ("Rare", Some(0.20)),
    ("Special", Some(0.20)),
    ("Mythic Rare", Some(1.00)),
];

const V1_PAPER_EUR_CAPS: &[(&str, Option<f64>)] = &[
    ("Basic Land", None),
    ("Common", Some(0.15)),
    ("Uncommon", Some(0.25)),
    ("Rare", Some(0.40)),
    ("Special", Some(0.40)),
    ("Mythic Rare", Some(0.40)),
];

const V1_MYSQL_USD_CAPS: &[(&str, Option<f64>)] = &[
    ("Basic Land", None),
    ("Common", Some(0.25)),
    ("Uncommon", Some(0.35)),
    ("Rare", Some(0.60)),
    ("Special", Some(0.60)),
    ("Mythic Rare", Some(1.00)),
];

const V1_MYSQL_TIX_CAPS: &[(&str, Option<f64>)] = &[
    ("Basic Land", None),
    ("Common", Some(0.13)),
    ("Uncommon", Some(0.25)),
    ("Rare", Some(0.50)),
    ("Special", Some(0.50)),
    ("Mythic Rare", Some(1.00)),
];

#[derive(Debug, Clone)]
pub struct PolicyDef {
    pub id: &'static str,
    pub label: &'static str,
    pub currency: &'static str,
    pub rule: &'static str,
}

pub fn policy_defs() -> Vec<PolicyDef> {
    vec![
        PolicyDef {
            id: "v1-mtgo",
            label: "Heirloom v1 MTGO per-rarity caps",
            currency: "tix",
            rule: "legacy-legal cards only; common<=0.05, uncommon<=0.10, rare/special<=0.20, mythic<=1.00; basic lands always legal; one eligible printing makes the card legal; promo/precon evaluated at original highest rarity",
        },
        PolicyDef {
            id: "v1-paper-eur",
            label: "Heirloom v1 paper EUR variant caps",
            currency: "eur",
            rule: "legacy-legal cards only; common<=0.15, uncommon<=0.25, rare/special<=0.40, mythic<=0.40 EUR; basic lands always legal; one eligible printing makes the card legal; promo/precon evaluated at original highest rarity",
        },
        PolicyDef {
            id: "v1-mysql",
            label: "Heirloom v1 observed MySQL loader thresholds",
            currency: "usd+tix",
            rule: "legacy-legal cards only; common usd<=0.25&tix<=0.13, uncommon 0.35/0.25, rare/special 0.60/0.50, mythic 1.00/1.00; basic lands always legal; one eligible printing makes the card legal; promo/precon evaluated at original highest rarity",
        },
        PolicyDef {
            id: "v2",
            label: "Heirloom v2 per-card flag",
            currency: "usd+tix",
            rule: "usd<=0.5 and tix<=0.2 computed from the lowest price seen across sets; per-card heirloom_legal flag updated on price import; monthly snapshots freeze verdicts until refresh",
        },
    ]
}

fn policy_def(id: &str) -> Result<PolicyDef> {
    policy_defs()
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| anyhow!("bad_request: unknown policy {id}"))
}

pub fn policy_json() -> Value {
    let defs = policy_defs();
    let mut list = Vec::new();
    for p in &defs {
        let mut obj = Map::new();
        obj.insert("id".into(), json!(p.id));
        obj.insert("label".into(), json!(p.label));
        obj.insert("currency".into(), json!(p.currency));
        obj.insert("rule".into(), json!(p.rule));
        if p.id == "v1-mtgo" {
            obj.insert("caps".into(), caps_json(V1_MTGO_CAPS));
        } else if p.id == "v1-paper-eur" {
            obj.insert("caps".into(), caps_json(V1_PAPER_EUR_CAPS));
        } else if p.id == "v1-mysql" {
            obj.insert("caps_usd".into(), caps_json(V1_MYSQL_USD_CAPS));
            obj.insert("caps_tix".into(), caps_json(V1_MYSQL_TIX_CAPS));
        } else if p.id == "v2" {
            obj.insert("usd_cap".into(), json!(V2_USD_CAP));
            obj.insert("tix_cap".into(), json!(V2_TIX_CAP));
            obj.insert("lowest_seen_across_sets".into(), json!(true));
        }
        list.push(Value::Object(obj));
    }
    json!({"count": list.len(), "policies": list, "default_v1_policy": DEFAULT_V1_POLICY})
}

fn caps_json(caps: &[(&str, Option<f64>)]) -> Value {
    let mut m = Map::new();
    for (k, v) in caps {
        m.insert((*k).to_string(), match v { Some(x) => json!(x), None => Value::Null });
    }
    Value::Object(m)
}

pub fn fixture_hashes() -> Vec<(String, String, usize)> {
    [
        ("fixtures/pricebook.json", FIXTURE_PRICEBOOK),
        ("fixtures/deck-sample.txt", FIXTURE_DECK),
        ("migrations/0001_init.sql", MIGRATION_INIT.as_bytes()),
    ]
    .iter()
    .map(|(name, bytes)| (name.to_string(), sha256_hex(bytes), bytes.len()))
    .collect()
}

#[derive(Debug, Clone)]
pub struct CardRow {
    pub id: i64,
    pub name: String,
    pub layout: String,
    pub mana_cost: String,
    pub cmc: String,
    pub card_type: String,
    pub oracle_text: String,
    pub power: Option<String>,
    pub toughness: Option<String>,
    pub loyalty: Option<String>,
    pub image_name: Option<String>,
    pub colors: Vec<String>,
    pub color_identity: Vec<String>,
    pub legacy_legal: bool,
    pub legalities: BTreeMap<String, String>,
    pub heirloom_legal: bool,
}

#[derive(Debug, Clone)]
pub struct PrintingRow {
    pub id: i64,
    pub card_id: i64,
    pub set_code: String,
    pub collector_number: String,
    pub rarity: String,
    pub original_rarity: Option<String>,
    pub is_promo: bool,
    pub is_precon: bool,
    pub usd: Option<f64>,
    pub tix: Option<f64>,
    pub eur: Option<f64>,
}

#[derive(Debug, Clone, Default)]
pub struct CardPrice {
    pub usd: Option<f64>,
    pub tix: Option<f64>,
    pub eur: Option<f64>,
    pub updated_at: String,
}

#[derive(Debug, Clone)]
pub struct SnapshotLegality {
    pub v1_mtgo: bool,
    pub v1_paper: bool,
    pub v1_mysql: bool,
    pub v2: bool,
    pub v1_mtgo_reason: String,
    pub v1_paper_reason: String,
    pub v1_mysql_reason: String,
    pub v2_reason: String,
    pub printings_json: String,
}

#[derive(Debug, Clone)]
pub struct EvalResult {
    pub legal: bool,
    pub reason: String,
    pub eligible: Vec<String>,
    pub best_printing: Option<String>,
}

pub fn normalize_rarity(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "basic" | "basic land" => "Basic Land".to_string(),
        "common" | "c" => "Common".to_string(),
        "uncommon" | "u" => "Uncommon".to_string(),
        "rare" | "r" => "Rare".to_string(),
        "special" | "s" => "Special".to_string(),
        "mythic" | "mythic rare" | "m" => "Mythic Rare".to_string(),
        _ => raw.trim().to_string(),
    }
}

fn rarity_rank(raw: &str) -> u8 {
    match normalize_rarity(raw).as_str() {
        "Basic Land" => 0,
        "Common" => 1,
        "Uncommon" => 2,
        "Rare" => 3,
        "Special" => 3,
        "Mythic Rare" => 4,
        _ => 2,
    }
}

fn cap_for(caps: &[(&str, Option<f64>)], rarity: &str) -> Option<f64> {
    caps.iter()
        .find(|(r, _)| *r == rarity)
        .and_then(|(_, c)| *c)
        .or_else(|| caps.iter().find(|(r, _)| *r == "Special").and_then(|(_, c)| *c))
}

fn effective_rarity(p: &PrintingRow) -> String {
    let printed = normalize_rarity(&p.rarity);
    if p.is_promo || p.is_precon {
        if let Some(orig) = &p.original_rarity {
            let orig = normalize_rarity(orig);
            if rarity_rank(&orig) > rarity_rank(&printed) {
                return orig;
            }
        }
    }
    printed
}

fn promo_note(p: &PrintingRow) -> &'static str {
    if p.is_promo {
        ":promo_original_rarity"
    } else if p.is_precon {
        ":precon_original_rarity"
    } else {
        ""
    }
}

fn evaluate_printing_v1(
    p: &PrintingRow,
    card: &CardRow,
    policy_id: &str,
) -> (bool, String, String, String) {
    let eff = effective_rarity(p);
    let label = format!("{}#{}:{}", p.set_code, p.collector_number, eff);
    if !card.legacy_legal {
        return (false, "not_legacy_legal".to_string(), eff, label);
    }
    if eff == "Basic Land" {
        return (
            true,
            format!("eligible_printing:{}:basic_land", p.set_code),
            eff,
            label,
        );
    }
    match policy_id {
        "v1-mtgo" => {
            let cap = cap_for(V1_MTGO_CAPS, &eff).unwrap_or(0.0);
            match p.tix {
                None => (false, "no_tix_price".to_string(), eff, label),
                Some(v) if v <= cap + 1e-9 => (
                    true,
                    format!(
                        "eligible_printing:{}:{}:tix={:.2}<=cap{:.2}{}",
                        p.set_code, eff, v, cap, promo_note(p)
                    ),
                    eff,
                    label,
                ),
                Some(v) => (
                    false,
                    format!("printing:{}:{}:tix={:.2}>cap{:.2}{}", p.set_code, eff, v, cap, promo_note(p)),
                    eff,
                    label,
                ),
            }
        }
        "v1-paper-eur" => {
            let cap = cap_for(V1_PAPER_EUR_CAPS, &eff).unwrap_or(0.0);
            match p.eur {
                None => (false, "no_eur_price".to_string(), eff, label),
                Some(v) if v <= cap + 1e-9 => (
                    true,
                    format!(
                        "eligible_printing:{}:{}:eur={:.2}<=cap{:.2}{}",
                        p.set_code, eff, v, cap, promo_note(p)
                    ),
                    eff,
                    label,
                ),
                Some(v) => (
                    false,
                    format!("printing:{}:{}:eur={:.2}>cap{:.2}{}", p.set_code, eff, v, cap, promo_note(p)),
                    eff,
                    label,
                ),
            }
        }
        "v1-mysql" => {
            let usd_cap = cap_for(V1_MYSQL_USD_CAPS, &eff).unwrap_or(0.0);
            let tix_cap = cap_for(V1_MYSQL_TIX_CAPS, &eff).unwrap_or(0.0);
            match (p.usd, p.tix) {
                (None, _) => (false, "no_usd_price".to_string(), eff, label),
                (_, None) => (false, "no_tix_price".to_string(), eff, label),
                (Some(usd), Some(tix))
                    if usd <= usd_cap + 1e-9 && tix <= tix_cap + 1e-9 =>
                {
                    (
                        true,
                        format!(
                            "eligible_printing:{}:{}:usd={:.2}<=cap{:.2},tix={:.2}<=cap{:.2}{}",
                            p.set_code, eff, usd, usd_cap, tix, tix_cap, promo_note(p)
                        ),
                        eff,
                        label,
                    )
                }
                (Some(usd), Some(tix)) => (
                    false,
                    format!(
                        "printing:{}:{}:usd={:.2}<=cap{:.2}? tix={:.2}<=cap{:.2}?{}",
                        p.set_code, eff, usd, usd_cap, tix, tix_cap, promo_note(p)
                    ),
                    eff,
                    label,
                ),
            }
        }
        other => (
            false,
            format!("unknown_policy:{other}"),
            eff,
            label,
        ),
    }
}

pub fn evaluate_card_v1(card: &CardRow, printings: &[PrintingRow], policy_id: &str) -> EvalResult {
    if policy_id == "v2" || policy_def(policy_id).is_err() {
        return EvalResult {
            legal: false,
            reason: format!("unknown_policy:{policy_id}"),
            eligible: Vec::new(),
            best_printing: None,
        };
    }
    if !card.legacy_legal {
        return EvalResult {
            legal: false,
            reason: "not_legacy_legal".to_string(),
            eligible: Vec::new(),
            best_printing: None,
        };
    }
    let mut eligible = Vec::new();
    let mut rejected = Vec::new();
    let mut best = None;
    for p in printings {
        let (ok, reason, _eff, label) = evaluate_printing_v1(p, card, policy_id);
        if ok {
            if best.is_none() {
                best = Some(label.clone());
            }
            eligible.push(reason);
        } else {
            rejected.push(format!("{label}:{reason}"));
        }
    }
    if !eligible.is_empty() {
        EvalResult {
            legal: true,
            reason: eligible.join("; "),
            eligible,
            best_printing: best,
        }
    } else if rejected.is_empty() {
        EvalResult {
            legal: false,
            reason: "no_printings".to_string(),
            eligible,
            best_printing: None,
        }
    } else {
        EvalResult {
            legal: false,
            reason: rejected.join("; "),
            eligible,
            best_printing: None,
        }
    }
}

pub fn evaluate_v2_prices(lowest: Option<&CardPrice>) -> (bool, String) {
    let Some(p) = lowest else {
        return (false, "missing_price: lowest usd/tix required".to_string());
    };
    let (Some(usd), Some(tix)) = (p.usd, p.tix) else {
        return (false, "missing_price: lowest usd and tix required".to_string());
    };
    let usd_ok = usd <= V2_USD_CAP + 1e-9;
    let tix_ok = tix <= V2_TIX_CAP + 1e-9;
    if usd_ok && tix_ok {
        (
            true,
            format!(
                "lowest_usd={:.2}<=0.50;lowest_tix={:.2}<=0.20",
                usd, tix
            ),
        )
    } else {
        (
            false,
            format!(
                "lowest_usd={:.2}{}0.50;lowest_tix={:.2}{}0.20",
                usd,
                if usd_ok { "<=" } else { ">" },
                tix,
                if tix_ok { "<=" } else { ">" }
            ),
        )
    }
}

fn parse_json_list(raw: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(raw).unwrap_or_default()
}

fn parse_json_map(raw: &str) -> BTreeMap<String, String> {
    serde_json::from_str::<BTreeMap<String, String>>(raw).unwrap_or_default()
}

fn opt_f64(v: Option<&Value>, what: &str) -> Result<Option<f64>> {
    match v {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => {
            let x = n.as_f64().ok_or_else(|| anyhow!("bad_request: {what} must be a number"))?;
            if x < 0.0 {
                bail!("bad_request: {what} must not be negative");
            }
            Ok(Some(x))
        }
        Some(Value::String(s)) => {
            if s.trim().is_empty() {
                return Ok(None);
            }
            let x: f64 = s
                .trim()
                .parse()
                .map_err(|_| anyhow!("bad_request: {what} must be a number"))?;
            if x < 0.0 {
                bail!("bad_request: {what} must not be negative");
            }
            Ok(Some(x))
        }
        _ => bail!("bad_request: {what} must be a number or null"),
    }
}

fn opt_bool(v: Option<&Value>, default: bool) -> bool {
    match v {
        None | Some(Value::Null) => default,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        Some(Value::String(s)) => matches!(s.trim().to_ascii_lowercase().as_str(), "true" | "1" | "yes"),
        _ => default,
    }
}

fn now_sql(conn: &Connection) -> String {
    conn.query_row("SELECT datetime('now')", [], |r| r.get(0))
        .unwrap_or_else(|_| "unknown".to_string())
}

fn validate_month(month: &str) -> Result<String> {
    let parts: Vec<&str> = month.split('-').collect();
    if parts.len() != 2 || parts[0].len() != 4 || parts[1].len() != 2 {
        bail!("bad_request: month must be YYYY-MM");
    }
    let y: i32 = parts[0]
        .parse()
        .map_err(|_| anyhow!("bad_request: month must be YYYY-MM"))?;
    let m: i32 = parts[1]
        .parse()
        .map_err(|_| anyhow!("bad_request: month must be YYYY-MM"))?;
    if !(1900..=9999).contains(&y) || !(1..=12).contains(&m) {
        bail!("bad_request: month must be YYYY-MM");
    }
    Ok(format!("{y:04}-{m:02}"))
}

pub fn next_month_start(month: &str) -> String {
    let parts: Vec<&str> = month.split('-').collect();
    let y: i32 = parts.first().and_then(|s| s.parse().ok()).unwrap_or(2026);
    let m: i32 = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(12);
    if m >= 12 {
        format!("{:04}-01-01", y + 1)
    } else {
        format!("{:04}-{:02}-01", y, m + 1)
    }
}

pub fn parse_decklist(text: &str) -> Result<Vec<(i64, String, String)>> {
    let mut section = "Deck".to_string();
    let mut out = Vec::new();
    for (idx, raw) in text.lines().enumerate() {
        let mut line = raw.trim().to_string();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        if let Some(pos) = line.find('#') {
            line.truncate(pos);
            line = line.trim().to_string();
            if line.is_empty() {
                continue;
            }
        }
        let lower = line.to_ascii_lowercase();
        if lower == "deck" || lower == "mainboard" || lower == "main" {
            section = "Deck".to_string();
            continue;
        }
        if lower == "sideboard" || lower == "side" {
            section = "Sideboard".to_string();
            continue;
        }
        if lower == "commander" {
            section = "Commander".to_string();
            continue;
        }
        let mut toks: Vec<&str> = line.split_whitespace().collect();
        if toks.len() < 2 {
            bail!("bad_request: deck line {} is not recognized: {line}", idx + 1);
        }
        let first = toks[0];
        let first_num = first.trim_end_matches('x').trim_end_matches('X');
        let (count, name_tokens): (i64, &[&str]) = if let Ok(n) = first_num.parse::<i64>() {
            (n, &toks[1..])
        } else if let Some(last) = toks.last().copied().and_then(|s| s.parse::<i64>().ok()) {
            toks.pop();
            (last, &toks[..])
        } else {
            bail!("bad_request: deck line {} has no card count: {line}", idx + 1);
        };
        if count <= 0 || count > 99 {
            bail!("bad_request: deck line {} has invalid count: {line}", idx + 1);
        }
        let mut name = name_tokens.join(" ");
        // Strip a trailing "(SET) 123" printing annotation when present.
        if let Some(pidx) = name.rfind(" (") {
            let tail = &name[pidx..];
            if tail.contains(')') {
                let after = tail.split_once(')').map(|(_, rest)| rest.trim()).unwrap_or("");
                if after.is_empty() || after.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                    name = name[..pidx].trim().to_string();
                }
            }
        }
        if name.is_empty() {
            bail!("bad_request: deck line {} has no card name", idx + 1);
        }
        out.push((count, name, section.clone()));
    }
    if out.is_empty() {
        bail!("bad_request: decklist is empty");
    }
    Ok(out)
}

#[derive(Debug, Clone)]
pub struct DeckCardCheck {
    pub count: i64,
    pub name: String,
    pub section: String,
    pub v1_legal: bool,
    pub v2_legal: bool,
    pub v1_reason: String,
    pub v2_reason: String,
    pub known: bool,
}

#[derive(Debug, Clone)]
pub struct DeckReport {
    pub cards: Vec<DeckCardCheck>,
    pub errors: Vec<String>,
    pub mode: String,
    pub month: String,
    pub policy: String,
    pub legal: bool,
    pub v1_legal: bool,
    pub v2_legal: bool,
    pub main_count: i64,
    pub sideboard_count: i64,
    pub commander_count: i64,
}

pub struct App {
    pub conn: Connection,
    pub data_dir: PathBuf,
}

impl App {
    pub fn open(data_dir: &Path) -> Result<Self> {
        let conn = open_db(data_dir, &[("0001_init", MIGRATION_INIT)])?;
        let mut app = App {
            conn,
            data_dir: data_dir.to_path_buf(),
        };
        app.seed_if_empty()?;
        Ok(app)
    }

    fn meta(&self, key: &str) -> Result<Option<String>> {
        self.conn
            .query_row("SELECT value FROM meta WHERE key=?1", [key], |r| r.get(0))
            .optional()
            .map_err(Into::into)
    }

    fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO meta(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    fn seed_if_empty(&mut self) -> Result<()> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0))?;
        if count == 0 {
            let doc: Value =
                serde_json::from_slice(FIXTURE_PRICEBOOK).context("parse embedded pricebook")?;
            self.import_doc(
                &doc,
                "embedded:fixtures/pricebook.json",
                FIXTURE_PRICEBOOK,
                "fixture",
            )?;
            let sha = sha256_hex(FIXTURE_PRICEBOOK);
            record_provenance(
                &self.data_dir,
                "embedded:fixtures/pricebook.json",
                &sha,
                FIXTURE_PRICEBOOK.len(),
            )?;
            self.set_meta("fixture_hash", &sha)?;
            self.set_meta("fixture_month", FIXTURE_MONTH)?;
            self.create_snapshot(FIXTURE_MONTH, "embedded fixture monthly snapshot")?;
        } else if self.meta("current_month")?.is_none() {
            let month = self
                .meta("fixture_month")?
                .unwrap_or_else(|| FIXTURE_MONTH.to_string());
            self.create_snapshot(&month, "initial snapshot")?;
        }
        Ok(())
    }

    pub fn current_month(&self) -> String {
        self.meta("current_month")
            .ok()
            .flatten()
            .unwrap_or_else(|| FIXTURE_MONTH.to_string())
    }

    fn cards_all(&self) -> Result<Vec<CardRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id,name,layout,mana_cost,cmc,type,oracle_text,power,toughness,loyalty,image_name,colors,color_identity,legacy_legal,legalities,heirloom_legal FROM cards ORDER BY name COLLATE NOCASE",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(CardRow {
                id: row.get(0)?,
                name: row.get(1)?,
                layout: row.get(2)?,
                mana_cost: row.get(3)?,
                cmc: row.get(4)?,
                card_type: row.get(5)?,
                oracle_text: row.get(6)?,
                power: row.get(7)?,
                toughness: row.get(8)?,
                loyalty: row.get(9)?,
                image_name: row.get(10)?,
                colors: parse_json_list(&row.get::<_, String>(11)?),
                color_identity: parse_json_list(&row.get::<_, String>(12)?),
                legacy_legal: row.get::<_, i64>(13)? != 0,
                legalities: parse_json_map(&row.get::<_, String>(14)?),
                heirloom_legal: row.get::<_, i64>(15)? != 0,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn get_card(&self, name: &str) -> Result<CardRow> {
        let row = self
            .conn
            .query_row(
                "SELECT id,name,layout,mana_cost,cmc,type,oracle_text,power,toughness,loyalty,image_name,colors,color_identity,legacy_legal,legalities,heirloom_legal FROM cards WHERE name=?1 COLLATE NOCASE",
                [name],
                |row| {
                    Ok(CardRow {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        layout: row.get(2)?,
                        mana_cost: row.get(3)?,
                        cmc: row.get(4)?,
                        card_type: row.get(5)?,
                        oracle_text: row.get(6)?,
                        power: row.get(7)?,
                        toughness: row.get(8)?,
                        loyalty: row.get(9)?,
                        image_name: row.get(10)?,
                        colors: parse_json_list(&row.get::<_, String>(11)?),
                        color_identity: parse_json_list(&row.get::<_, String>(12)?),
                        legacy_legal: row.get::<_, i64>(13)? != 0,
                        legalities: parse_json_map(&row.get::<_, String>(14)?),
                        heirloom_legal: row.get::<_, i64>(15)? != 0,
                    })
                },
            )
            .optional()?;
        row.ok_or_else(|| anyhow!("card_not_found: {name}"))
    }

    fn printings_all(&self) -> Result<Vec<PrintingRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id,card_id,set_code,collector_number,rarity,original_rarity,is_promo,is_precon,usd,tix,eur FROM printings ORDER BY card_id,id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(PrintingRow {
                id: row.get(0)?,
                card_id: row.get(1)?,
                set_code: row.get(2)?,
                collector_number: row.get(3)?,
                rarity: row.get(4)?,
                original_rarity: row.get(5)?,
                is_promo: row.get::<_, i64>(6)? != 0,
                is_precon: row.get::<_, i64>(7)? != 0,
                usd: row.get(8)?,
                tix: row.get(9)?,
                eur: row.get(10)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn printings_for(&self, card_id: i64) -> Result<Vec<PrintingRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id,card_id,set_code,collector_number,rarity,original_rarity,is_promo,is_precon,usd,tix,eur FROM printings WHERE card_id=?1 ORDER BY id",
        )?;
        let rows = stmt.query_map([card_id], |row| {
            Ok(PrintingRow {
                id: row.get(0)?,
                card_id: row.get(1)?,
                set_code: row.get(2)?,
                collector_number: row.get(3)?,
                rarity: row.get(4)?,
                original_rarity: row.get(5)?,
                is_promo: row.get::<_, i64>(6)? != 0,
                is_precon: row.get::<_, i64>(7)? != 0,
                usd: row.get(8)?,
                tix: row.get(9)?,
                eur: row.get(10)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    fn lowest_all(&self) -> Result<HashMap<i64, CardPrice>> {
        let mut stmt = self
            .conn
            .prepare("SELECT card_id,usd,tix,eur,updated_at FROM card_prices")?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                CardPrice {
                    usd: row.get(1)?,
                    tix: row.get(2)?,
                    eur: row.get(3)?,
                    updated_at: row.get(4)?,
                },
            ))
        })?;
        let mut out = HashMap::new();
        for r in rows {
            let (id, p) = r?;
            out.insert(id, p);
        }
        Ok(out)
    }

    pub fn lowest_for(&self, card_id: i64) -> Result<Option<CardPrice>> {
        self.conn
            .query_row(
                "SELECT usd,tix,eur,updated_at FROM card_prices WHERE card_id=?1",
                [card_id],
                |row| {
                    Ok(CardPrice {
                        usd: row.get(0)?,
                        tix: row.get(1)?,
                        eur: row.get(2)?,
                        updated_at: row.get(3)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    fn snapshot_row(&self, month: &str, card_id: i64) -> Result<Option<SnapshotLegality>> {
        self.conn
            .query_row(
                "SELECT v1_mtgo,v1_paper,v1_mysql,v2,v1_mtgo_reason,v1_paper_reason,v1_mysql_reason,v2_reason,printings_json FROM legality_snapshots WHERE month=?1 AND card_id=?2",
                params![month, card_id],
                |row| {
                    Ok(SnapshotLegality {
                        v1_mtgo: row.get::<_, i64>(0)? != 0,
                        v1_paper: row.get::<_, i64>(1)? != 0,
                        v1_mysql: row.get::<_, i64>(2)? != 0,
                        v2: row.get::<_, i64>(3)? != 0,
                        v1_mtgo_reason: row.get(4)?,
                        v1_paper_reason: row.get(5)?,
                        v1_mysql_reason: row.get(6)?,
                        v2_reason: row.get(7)?,
                        printings_json: row.get(8)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    fn snapshot_rows_for_month(&self, month: &str) -> Result<HashMap<i64, SnapshotLegality>> {
        let mut stmt = self.conn.prepare(
            "SELECT card_id,v1_mtgo,v1_paper,v1_mysql,v2,v1_mtgo_reason,v1_paper_reason,v1_mysql_reason,v2_reason,printings_json FROM legality_snapshots WHERE month=?1",
        )?;
        let rows = stmt.query_map([month], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                SnapshotLegality {
                    v1_mtgo: row.get::<_, i64>(1)? != 0,
                    v1_paper: row.get::<_, i64>(2)? != 0,
                    v1_mysql: row.get::<_, i64>(3)? != 0,
                    v2: row.get::<_, i64>(4)? != 0,
                    v1_mtgo_reason: row.get(5)?,
                    v1_paper_reason: row.get(6)?,
                    v1_mysql_reason: row.get(7)?,
                    v2_reason: row.get(8)?,
                    printings_json: row.get(9)?,
                },
            ))
        })?;
        let mut out = HashMap::new();
        for r in rows {
            let (id, s) = r?;
            out.insert(id, s);
        }
        Ok(out)
    }

    fn snap_row_fields(row: &SnapshotLegality, policy: &str) -> (bool, String) {
        match policy {
            "v1-mtgo" => (row.v1_mtgo, row.v1_mtgo_reason.clone()),
            "v1-paper-eur" => (row.v1_paper, row.v1_paper_reason.clone()),
            "v1-mysql" => (row.v1_mysql, row.v1_mysql_reason.clone()),
            "v2" => (row.v2, row.v2_reason.clone()),
            _ => (false, format!("unknown_policy:{policy}")),
        }
    }

    fn snapshot_exists(&self, month: &str) -> Result<bool> {
        let n: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM snapshots WHERE month=?1",
            [month],
            |r| r.get(0),
        )?;
        Ok(n > 0)
    }

    pub fn import_doc(
        &mut self,
        doc: &Value,
        source: &str,
        raw: &[u8],
        kind: &str,
    ) -> Result<Value> {
        let obj = doc
            .as_object()
            .ok_or_else(|| anyhow!("bad_request: import payload must be a JSON object"))?;
        let cards = obj
            .get("cards")
            .and_then(Value::as_array)
            .ok_or_else(|| anyhow!("bad_request: cards array required"))?;

        let mut sets_count = 0usize;
        if let Some(sets) = obj.get("sets").and_then(Value::as_array) {
            for s in sets {
                let code = s
                    .get("code")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .ok_or_else(|| anyhow!("bad_request: set code is required"))?;
                let name = s
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or(code);
                let release = s
                    .get("release_date")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                self.conn.execute(
                    "INSERT INTO sets(code,name,release_date) VALUES(?1,?2,?3) ON CONFLICT(code) DO UPDATE SET name=excluded.name, release_date=excluded.release_date",
                    params![code, name, release],
                )?;
                sets_count += 1;
            }
        }

        let mut printings_count = 0usize;
        let mut history_count = 0usize;
        let observed_default = obj
            .get("observed_at")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| now_sql(&self.conn));
        let history_provided = obj.get("history").and_then(Value::as_array).is_some();
        let mut touched_card_ids = Vec::new();
        let mut auto_history: Vec<(i64, String, String, f64, String)> = Vec::new();

        for c in cards {
            let name = c
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .ok_or_else(|| anyhow!("bad_request: card name is required"))?;
            let layout = c.get("layout").and_then(Value::as_str).unwrap_or("normal");
            let mana_cost = c.get("mana_cost").and_then(Value::as_str).unwrap_or("");
            let cmc = c
                .get("cmc")
                .map(|v| match v {
                    Value::String(s) => s.clone(),
                    Value::Number(n) => n.to_string(),
                    _ => "0".to_string(),
                })
                .unwrap_or_else(|| "0".to_string());
            let card_type = c.get("type").and_then(Value::as_str).unwrap_or("");
            let oracle_text = c
                .get("text")
                .or_else(|| c.get("oracle_text"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let power = c.get("power").and_then(Value::as_str).map(str::to_string);
            let toughness = c.get("toughness").and_then(Value::as_str).map(str::to_string);
            let loyalty = c.get("loyalty").and_then(Value::as_str).map(str::to_string);
            let image_name = c.get("image_name").and_then(Value::as_str).map(str::to_string);
            let colors: Vec<String> = c
                .get("colors")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            let color_identity: Vec<String> = c
                .get("color_identity")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            let legacy_legal = opt_bool(c.get("legacy_legal"), true);
            let legalities = c
                .get("legalities")
                .and_then(Value::as_object)
                .map(|m| {
                    m.iter()
                        .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                        .collect::<BTreeMap<String, String>>()
                })
                .unwrap_or_default();
            let colors_json = serde_json::to_string(&colors)?;
            let identity_json = serde_json::to_string(&color_identity)?;
            let legalities_json = serde_json::to_string(&legalities)?;
            self.conn.execute(
                "INSERT INTO cards(name,layout,mana_cost,cmc,type,oracle_text,power,toughness,loyalty,image_name,colors,color_identity,legacy_legal,legalities) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14) ON CONFLICT(name) DO UPDATE SET layout=excluded.layout,mana_cost=excluded.mana_cost,cmc=excluded.cmc,type=excluded.type,oracle_text=excluded.oracle_text,power=excluded.power,toughness=excluded.toughness,loyalty=excluded.loyalty,image_name=excluded.image_name,colors=excluded.colors,color_identity=excluded.color_identity,legacy_legal=excluded.legacy_legal,legalities=excluded.legalities",
                params![
                    name,
                    layout,
                    mana_cost,
                    cmc,
                    card_type,
                    oracle_text,
                    power,
                    toughness,
                    loyalty,
                    image_name,
                    colors_json,
                    identity_json,
                    if legacy_legal { 1 } else { 0 },
                    legalities_json
                ],
            )?;
            let card_id: i64 = self.conn.query_row(
                "SELECT id FROM cards WHERE name=?1 COLLATE NOCASE",
                [name],
                |r| r.get(0),
            )?;
            touched_card_ids.push(card_id);

            let printings = c
                .get("printings")
                .and_then(Value::as_array)
                .ok_or_else(|| anyhow!("bad_request: card {name} printings array required"))?;
            if printings.is_empty() {
                bail!("bad_request: card {name} has no printings");
            }
            for p in printings {
                let set_code = p
                    .get("set")
                    .or_else(|| p.get("set_code"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .ok_or_else(|| anyhow!("bad_request: card {name} printing set is required"))?;
                self.conn.execute(
                    "INSERT INTO sets(code,name,release_date) VALUES(?1,?1,'') ON CONFLICT(code) DO NOTHING",
                    [set_code],
                )?;
                let collector = p
                    .get("collector_number")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let rarity_raw = p
                    .get("rarity")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("bad_request: card {name} printing rarity is required"))?;
                let rarity = normalize_rarity(rarity_raw);
                let original_rarity = p
                    .get("original_rarity")
                    .and_then(Value::as_str)
                    .map(normalize_rarity);
                let is_promo = opt_bool(p.get("is_promo"), false);
                let is_precon = opt_bool(p.get("is_precon"), false);
                let usd = opt_f64(p.get("usd"), "usd")?;
                let tix = opt_f64(p.get("tix"), "tix")?;
                let eur = opt_f64(p.get("eur"), "eur")?;
                self.conn.execute(
                    "INSERT INTO printings(card_id,set_code,collector_number,rarity,original_rarity,is_promo,is_precon,usd,tix,eur) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10) ON CONFLICT(card_id,set_code) DO UPDATE SET collector_number=excluded.collector_number,rarity=excluded.rarity,original_rarity=excluded.original_rarity,is_promo=excluded.is_promo,is_precon=excluded.is_precon,usd=excluded.usd,tix=excluded.tix,eur=excluded.eur",
                    params![
                        card_id,
                        set_code,
                        collector,
                        rarity,
                        original_rarity,
                        if is_promo { 1 } else { 0 },
                        if is_precon { 1 } else { 0 },
                        usd,
                        tix,
                        eur
                    ],
                )?;
                printings_count += 1;
                if !history_provided {
                    if let Some(v) = usd {
                        auto_history.push((card_id, set_code.to_string(), "usd".to_string(), v, observed_default.clone()));
                    }
                    if let Some(v) = tix {
                        auto_history.push((card_id, set_code.to_string(), "tix".to_string(), v, observed_default.clone()));
                    }
                    if let Some(v) = eur {
                        auto_history.push((card_id, set_code.to_string(), "eur".to_string(), v, observed_default.clone()));
                    }
                }
            }
        }

        if let Some(history) = obj.get("history").and_then(Value::as_array) {
            for h in history {
                let name = h
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("bad_request: history name is required"))?;
                let card_id: i64 = self
                    .conn
                    .query_row(
                        "SELECT id FROM cards WHERE name=?1 COLLATE NOCASE",
                        [name],
                        |r| r.get(0),
                    )
                    .optional()?
                    .ok_or_else(|| anyhow!("bad_request: history references unknown card {name}"))?;
                let set_code = h.get("set").and_then(Value::as_str);
                let currency = h
                    .get("currency")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("bad_request: history currency is required"))?;
                if !matches!(currency, "usd" | "tix" | "eur") {
                    bail!("bad_request: history currency must be usd, tix or eur");
                }
                let price = opt_f64(h.get("price"), "history price")?
                    .ok_or_else(|| anyhow!("bad_request: history price is required"))?;
                let observed_at = h
                    .get("observed_at")
                    .and_then(Value::as_str)
                    .unwrap_or(&observed_default);
                let hsource = h.get("source").and_then(Value::as_str).unwrap_or(source);
                let before = self.conn.total_changes();
                self.conn.execute(
                    "INSERT OR IGNORE INTO price_history(card_id,set_code,currency,price,observed_at,source) VALUES(?1,?2,?3,?4,?5,?6)",
                    params![card_id, set_code, currency, price, observed_at, hsource],
                )?;
                if self.conn.total_changes() > before {
                    history_count += 1;
                }
            }
        } else {
            for (card_id, set_code, currency, price, observed_at) in auto_history {
                let before = self.conn.total_changes();
                self.conn.execute(
                    "INSERT OR IGNORE INTO price_history(card_id,set_code,currency,price,observed_at,source) VALUES(?1,?2,?3,?4,?5,?6)",
                    params![card_id, set_code, currency, price, observed_at, source],
                )?;
                if self.conn.total_changes() > before {
                    history_count += 1;
                }
            }
        }

        // Lowest-price-seen-across-sets tracking (v2): monotonic min per card/currency.
        let mut ids: Vec<i64> = self
            .conn
            .prepare("SELECT id FROM cards")?
            .query_map([], |r| r.get(0))?
            .filter_map(|r| r.ok())
            .collect();
        ids.sort_unstable();
        let updated_at = observed_default.clone();
        for card_id in ids {
            let lows: (Option<f64>, Option<f64>, Option<f64>) = self.conn.query_row(
                "SELECT MIN(usd),MIN(tix),MIN(eur) FROM printings WHERE card_id=?1",
                [card_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?;
            let old = self.lowest_for(card_id)?;
            let merge = |o: Option<f64>, n: Option<f64>| match (o, n) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (None, Some(b)) => Some(b),
                (Some(a), None) => Some(a),
                (None, None) => None,
            };
            let usd = merge(old.as_ref().and_then(|p| p.usd), lows.0);
            let tix = merge(old.as_ref().and_then(|p| p.tix), lows.1);
            let eur = merge(old.as_ref().and_then(|p| p.eur), lows.2);
            let stamp = if updated_at.is_empty() { now_sql(&self.conn) } else { updated_at.clone() };
            self.conn.execute(
                "INSERT INTO card_prices(card_id,usd,tix,eur,updated_at) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(card_id) DO UPDATE SET usd=excluded.usd,tix=excluded.tix,eur=excluded.eur,updated_at=excluded.updated_at",
                params![card_id, usd, tix, eur, stamp],
            )?;
            let current = CardPrice { usd, tix, eur, updated_at: stamp };
            let (legal, _reason) = evaluate_v2_prices(Some(&current));
            self.conn.execute(
                "UPDATE cards SET heirloom_legal=?1 WHERE id=?2",
                params![if legal { 1 } else { 0 }, card_id],
            )?;
        }

        let sha = sha256_hex(raw);
        let detail = json!({
            "sets": sets_count,
            "printings": printings_count,
            "history_inserted": history_count,
            "cards": cards.len(),
            "seed": kind == "fixture"
        })
        .to_string();
        self.conn.execute(
            "INSERT INTO imports(kind,source,sha256,bytes,detail) VALUES(?1,?2,?3,?4,?5)",
            params![kind, source, sha, raw.len() as i64, detail],
        )?;

        Ok(json!({
            "imported": true,
            "kind": kind,
            "source": source,
            "sha256": sha,
            "bytes": raw.len(),
            "cards": cards.len(),
            "sets": sets_count,
            "printings": printings_count,
            "history_inserted": history_count,
            "lowest_seen_across_sets": true,
            "snapshot_unchanged_until_refresh": true,
            "touched_cards": touched_card_ids.len()
        }))
    }

    pub fn import_pricebook(&mut self, raw: &str, source: &str) -> Result<Value> {
        let doc: Value = serde_json::from_str(raw)
            .map_err(|e| anyhow!("bad_request: invalid JSON payload: {e}"))?;
        let mut summary = self.import_doc(&doc, source, raw.as_bytes(), "pricebook")?;
        let sha = sha256_hex(raw.as_bytes());
        record_provenance(&self.data_dir, source, &sha, raw.len())?;
        summary["provenance"] = json!(true);
        Ok(summary)
    }

    pub fn create_snapshot(&mut self, month: &str, note: &str) -> Result<Value> {
        let month = validate_month(month)?;
        let cards = self.cards_all()?;
        let printings = self.printings_all()?;
        let lowest = self.lowest_all()?;
        let mut by_card: HashMap<i64, Vec<PrintingRow>> = HashMap::new();
        for p in &printings {
            by_card.entry(p.card_id).or_default().push(p.clone());
        }
        let mut rows = Vec::new();
        let mut counts = [0i64; 4];
        for c in &cards {
            let ps = by_card.get(&c.id).cloned().unwrap_or_default();
            let mtgo = evaluate_card_v1(c, &ps, "v1-mtgo");
            let paper = evaluate_card_v1(c, &ps, "v1-paper-eur");
            let mysql = evaluate_card_v1(c, &ps, "v1-mysql");
            let (v2, v2_reason) = evaluate_v2_prices(lowest.get(&c.id));
            if mtgo.legal { counts[0] += 1; }
            if paper.legal { counts[1] += 1; }
            if mysql.legal { counts[2] += 1; }
            if v2 { counts[3] += 1; }
            let pjson: Vec<Value> = ps
                .iter()
                .map(|p| {
                    json!({
                        "set": p.set_code,
                        "collector_number": p.collector_number,
                        "rarity": p.rarity,
                        "effective_rarity": effective_rarity(p),
                        "original_rarity": p.original_rarity,
                        "is_promo": p.is_promo,
                        "is_precon": p.is_precon,
                        "usd": p.usd,
                        "tix": p.tix,
                        "eur": p.eur
                    })
                })
                .collect();
            rows.push((
                c.id,
                mtgo.legal,
                paper.legal,
                mysql.legal,
                v2,
                mtgo.reason,
                paper.reason,
                mysql.reason,
                v2_reason,
                serde_json::to_string(&pjson)?,
            ));
        }
        let now = now_sql(&self.conn);
        let fixture_hash = self
            .meta("fixture_hash")?
            .unwrap_or_else(|| sha256_hex(FIXTURE_PRICEBOOK));
        let current_month = self.current_month();
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO snapshots(month,created_at,fixture_hash,note,card_count,v1_mtgo_count,v1_paper_count,v1_mysql_count,v2_count) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9) ON CONFLICT(month) DO UPDATE SET created_at=excluded.created_at,fixture_hash=excluded.fixture_hash,note=excluded.note,card_count=excluded.card_count,v1_mtgo_count=excluded.v1_mtgo_count,v1_paper_count=excluded.v1_paper_count,v1_mysql_count=excluded.v1_mysql_count,v2_count=excluded.v2_count",
            params![month, now, fixture_hash, note, cards.len() as i64, counts[0], counts[1], counts[2], counts[3]],
        )?;
        tx.execute("DELETE FROM legality_snapshots WHERE month=?1", [&month])?;
        for r in &rows {
            tx.execute(
                "INSERT INTO legality_snapshots(month,card_id,v1_mtgo,v1_paper,v1_mysql,v2,v1_mtgo_reason,v1_paper_reason,v1_mysql_reason,v2_reason,printings_json) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
                params![
                    month,
                    r.0,
                    if r.1 { 1 } else { 0 },
                    if r.2 { 1 } else { 0 },
                    if r.3 { 1 } else { 0 },
                    if r.4 { 1 } else { 0 },
                    r.5,
                    r.6,
                    r.7,
                    r.8,
                    r.9
                ],
            )?;
        }
        if month >= current_month {
            tx.execute(
                "INSERT INTO meta(key,value) VALUES('current_month',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                [&month],
            )?;
        }
        tx.execute(
            "INSERT INTO meta(key,value) VALUES('last_refresh_month',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [&month],
        )?;
        tx.execute(
            "INSERT INTO meta(key,value) VALUES('last_refresh_at',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [&now],
        )?;
        tx.commit()?;
        Ok(json!({
            "refreshed": true,
            "month": month,
            "snapshot": true,
            "card_count": cards.len(),
            "v1_mtgo_legal": counts[0],
            "v1_paper_legal": counts[1],
            "v1_mysql_legal": counts[2],
            "v2_legal": counts[3],
            "note": note,
            "created_at": now
        }))
    }

    pub fn refresh(&mut self, month: Option<&str>, note: Option<&str>) -> Result<Value> {
        let month = month
            .map(str::to_string)
            .unwrap_or_else(|| self.current_month());
        self.create_snapshot(&month, note.unwrap_or("manual monthly refresh"))
    }

    pub fn snapshots(&self) -> Result<Value> {
        let mut stmt = self.conn.prepare(
            "SELECT month,created_at,fixture_hash,note,card_count,v1_mtgo_count,v1_paper_count,v1_mysql_count,v2_count FROM snapshots ORDER BY month",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(json!({
                "month": r.get::<_, String>(0)?,
                "created_at": r.get::<_, String>(1)?,
                "fixture_hash": r.get::<_, String>(2)?,
                "note": r.get::<_, String>(3)?,
                "card_count": r.get::<_, i64>(4)?,
                "v1_mtgo_legal": r.get::<_, i64>(5)?,
                "v1_paper_legal": r.get::<_, i64>(6)?,
                "v1_mysql_legal": r.get::<_, i64>(7)?,
                "v2_legal": r.get::<_, i64>(8)?
            }))
        })?;
        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(json!({"count": list.len(), "snapshots": list, "current_month": self.current_month()}))
    }

    pub fn status_summary(&self) -> Result<Value> {
        let card_count: i64 = self.conn.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0))?;
        let printing_count: i64 =
            self.conn.query_row("SELECT COUNT(*) FROM printings", [], |r| r.get(0))?;
        let set_count: i64 = self.conn.query_row("SELECT COUNT(*) FROM sets", [], |r| r.get(0))?;
        let live_v2: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM cards WHERE heirloom_legal=1",
            [],
            |r| r.get(0),
        )?;
        let history_count: i64 =
            self.conn.query_row("SELECT COUNT(*) FROM price_history", [], |r| r.get(0))?;
        let current = self.current_month();
        let last_at = self.meta("last_refresh_at")?.unwrap_or_default();
        let last_month = self.meta("last_refresh_month")?.unwrap_or_else(|| current.clone());
        let fixture_hash = self
            .meta("fixture_hash")?
            .unwrap_or_else(|| sha256_hex(FIXTURE_PRICEBOOK));
        Ok(json!({
            "port": PORT_ID,
            "version": VERSION,
            "runtime": "rust-single-binary",
            "card_count": card_count,
            "printing_count": printing_count,
            "set_count": set_count,
            "history_observations": history_count,
            "month": current,
            "last_refresh_month": last_month,
            "last_refresh_at": last_at,
            "monthly_refresh": true,
            "refresh_interval": "monthly",
            "next_refresh": next_month_start(&current),
            "live_v2_legal": live_v2,
            "policy_ids": policy_defs().iter().map(|p| p.id).collect::<Vec<_>>(),
            "fixture_hash": fixture_hash,
            "ui_assets": crate::fixture_hashes().len(),
            "fixture_hashes": fixture_hashes().iter().map(|(n,h,b)| json!({"name":n,"sha256":h,"bytes":b})).collect::<Vec<_>>()
        }))
    }

    pub fn updated(&self) -> Result<Value> {
        let current = self.current_month();
        let month = self.meta("last_refresh_month")?.unwrap_or_else(|| current.clone());
        let at = self.meta("last_refresh_at")?.unwrap_or_default();
        let next = next_month_start(&month);
        Ok(json!({
            "month": current,
            "last_refresh_month": month,
            "last_refresh_at": at,
            "monthly_refresh": true,
            "refresh_interval": "monthly",
            "next_refresh": next,
            "note": "legality snapshots stay frozen until an explicit refresh creates a new monthly snapshot"
        }))
    }

    pub fn sets(&self) -> Result<Value> {
        let mut stmt = self
            .conn
            .prepare("SELECT code,name,release_date FROM sets ORDER BY release_date,code")?;
        let rows = stmt.query_map([], |r| {
            Ok(json!({
                "code": r.get::<_, String>(0)?,
                "name": r.get::<_, String>(1)?,
                "release_date": r.get::<_, String>(2)?
            }))
        })?;
        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(json!({"count": list.len(), "sets": list}))
    }

    pub fn resolve_month(&self, month: Option<&str>) -> Result<String> {
        match month {
            Some(m) if !m.trim().is_empty() => validate_month(m.trim()),
            _ => Ok(self.current_month()),
        }
    }

    pub fn legality(
        &self,
        card_name: &str,
        mode: Option<&str>,
        policy: Option<&str>,
        month: Option<&str>,
    ) -> Result<Value> {
        let card = self.get_card(card_name)?;
        let printings = self.printings_for(card.id)?;
        let lowest = self.lowest_for(card.id)?;
        let policy_id = policy.unwrap_or(DEFAULT_V1_POLICY);
        let _ = policy_def(policy_id)?;
        let mode = mode.unwrap_or("both").to_ascii_lowercase();
        if !matches!(mode.as_str(), "v1" | "v2" | "both") {
            bail!("bad_request: mode must be v1, v2 or both");
        }
        let month = self.resolve_month(month)?;
        let snap = self
            .snapshot_row(&month, card.id)?
            .ok_or_else(|| anyhow!("snapshot_not_found: no snapshot for month {month}"))?;
        let (v1_legal, v1_reason) = Self::snap_row_fields(&snap, policy_id);
        let (v2_legal, v2_reason) = (snap.v2, snap.v2_reason.clone());
        let live_mtgo = evaluate_card_v1(&card, &printings, "v1-mtgo");
        let live_paper = evaluate_card_v1(&card, &printings, "v1-paper-eur");
        let live_mysql = evaluate_card_v1(&card, &printings, "v1-mysql");
        let (live_v2, live_v2_reason) = evaluate_v2_prices(lowest.as_ref());
        let live_flag: i64 = self.conn.query_row(
            "SELECT heirloom_legal FROM cards WHERE id=?1",
            [card.id],
            |r| r.get(0),
        )?;
        let mut out = json!({
            "card": card.name,
            "month": month,
            "mode": mode,
            "policy": policy_id,
            "snapshot": true,
            "live_v2_flag": live_flag != 0,
            "v2_flag": live_flag != 0,
            "live": {
                "v1-mtgo": {"legal": live_mtgo.legal, "reason": live_mtgo.reason},
                "v1-paper-eur": {"legal": live_paper.legal, "reason": live_paper.reason},
                "v1-mysql": {"legal": live_mysql.legal, "reason": live_mysql.reason},
                "v2": {"legal": live_v2, "reason": live_v2_reason}
            },
            "v1_all": {
                "v1-mtgo": {"legal": snap.v1_mtgo, "reason": snap.v1_mtgo_reason},
                "v1-paper-eur": {"legal": snap.v1_paper, "reason": snap.v1_paper_reason},
                "v1-mysql": {"legal": snap.v1_mysql, "reason": snap.v1_mysql_reason}
            },
            "v2": {"legal": v2_legal, "reason": v2_reason}
        });
        match mode.as_str() {
            "v1" => {
                out["legal"] = json!(v1_legal);
                out["reason"] = json!(v1_reason);
            }
            "v2" => {
                out["legal"] = json!(v2_legal);
                out["reason"] = json!(v2_reason);
            }
            _ => {
                out["legal"] = json!(v1_legal && v2_legal);
                out["v1"] = json!({"policy": policy_id, "legal": v1_legal, "reason": v1_reason});
                out["reason"] = json!(format!("v1: {v1_reason}; v2: {v2_reason}"));
            }
        }
        Ok(out)
    }

    pub fn legal_list(
        &self,
        mode: Option<&str>,
        policy: Option<&str>,
        month: Option<&str>,
        rarity: Option<&str>,
    ) -> Result<Value> {
        let mode = mode.unwrap_or("v1").to_ascii_lowercase();
        if !matches!(mode.as_str(), "v1" | "v2" | "both") {
            bail!("bad_request: mode must be v1, v2 or both");
        }
        let policy_id = policy.unwrap_or(DEFAULT_V1_POLICY);
        let _ = policy_def(policy_id)?;
        let month = self.resolve_month(month)?;
        if !self.snapshot_exists(&month)? {
            bail!("snapshot_not_found: no snapshot for month {month}");
        }
        let cards = self.cards_all()?;
        let printings = self.printings_all()?;
        let mut by_card: HashMap<i64, Vec<PrintingRow>> = HashMap::new();
        for p in &printings {
            by_card.entry(p.card_id).or_default().push(p.clone());
        }
        let snaps = self.snapshot_rows_for_month(&month)?;
        let rarity_filter = rarity.map(|r| normalize_rarity(r));
        let mut cards_out = Vec::new();
        let mut names = Vec::new();
        for c in &cards {
            let Some(s) = snaps.get(&c.id) else { continue };
            let (v1_legal, v1_reason) = Self::snap_row_fields(s, policy_id);
            let legal = match mode.as_str() {
                "v1" => v1_legal,
                "v2" => s.v2,
                _ => v1_legal && s.v2,
            };
            if !legal {
                continue;
            }
            let ps = by_card.get(&c.id).cloned().unwrap_or_default();
            let primary = ps
                .iter()
                .max_by_key(|p| rarity_rank(&p.rarity))
                .map(|p| normalize_rarity(&p.rarity))
                .unwrap_or_else(|| "Special".to_string());
            if let Some(rf) = &rarity_filter {
                if &primary != rf && *rf != "All" {
                    continue;
                }
            }
            names.push(c.name.clone());
            cards_out.push(json!({
                "name": c.name,
                "rarity": primary,
                "mana_cost": c.mana_cost,
                "colors": c.colors,
                "type": c.card_type,
                "v1_legal": v1_legal,
                "v2_legal": s.v2,
                "v1_reason": v1_reason,
                "v2_reason": s.v2_reason
            }));
        }
        names.sort();
        let joined = names.join("\n");
        Ok(json!({
            "month": month,
            "mode": mode,
            "policy": policy_id,
            "count": cards_out.len(),
            "total_cards": cards.len(),
            "hash": sha256_hex(joined.as_bytes()),
            "hash_algorithm": "sha256 of newline-joined sorted legal names",
            "cards": cards_out
        }))
    }

    fn currency_stats(
        &self,
        card_id: i64,
        currency: &str,
        fallback: Option<f64>,
    ) -> Result<Option<Value>> {
        let mut stmt = self.conn.prepare(
            "SELECT price,observed_at,set_code,source FROM price_history WHERE card_id=?1 AND currency=?2 ORDER BY observed_at,id",
        )?;
        let rows = stmt.query_map(params![card_id, currency], |r| {
            Ok((
                r.get::<_, f64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        let mut obs = Vec::new();
        for r in rows {
            obs.push(r?);
        }
        if obs.is_empty() {
            if let Some(v) = fallback {
                obs.push((v, "current".to_string(), None, "card_prices".to_string()));
            }
        }
        if obs.is_empty() {
            return Ok(None);
        }
        let prices: Vec<f64> = obs.iter().map(|o| o.0).collect();
        let low = prices.iter().cloned().fold(f64::INFINITY, f64::min);
        let high = prices.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        let latest = *prices.last().unwrap_or(&0.0);
        let tail_start = prices.len().saturating_sub(3);
        let tail = &prices[tail_start..];
        let trend = tail.iter().sum::<f64>() / tail.len() as f64;
        let round4 = |x: f64| (x * 10000.0).round() / 10000.0;
        Ok(Some(json!({
            "low": round4(low),
            "high": round4(high),
            "latest": round4(latest),
            "trend": round4(trend),
            "trend_method": "mean of latest up to 3 observations",
            "observations": obs.len(),
            "last_observed_at": obs.last().map(|o| o.1.clone())
        })))
    }

    fn printing_evals_json(&self, card: &CardRow, ps: &[PrintingRow]) -> Vec<Value> {
        ps.iter()
            .map(|p| {
                let eff = effective_rarity(p);
                let mtgo = evaluate_printing_v1(p, card, "v1-mtgo");
                let paper = evaluate_printing_v1(p, card, "v1-paper-eur");
                let mysql = evaluate_printing_v1(p, card, "v1-mysql");
                let per_print_v2 = match (p.usd, p.tix) {
                    (Some(u), Some(t)) => u <= V2_USD_CAP + 1e-9 && t <= V2_TIX_CAP + 1e-9,
                    _ => false,
                };
                json!({
                    "id": p.id,
                    "card": card.name,
                    "set": p.set_code,
                    "collector_number": p.collector_number,
                    "rarity": p.rarity,
                    "effective_rarity": eff,
                    "original_rarity": p.original_rarity,
                    "is_promo": p.is_promo,
                    "is_precon": p.is_precon,
                    "usd": p.usd,
                    "tix": p.tix,
                    "eur": p.eur,
                    "v1": {
                        "v1-mtgo": {"legal": mtgo.0, "reason": mtgo.1},
                        "v1-paper-eur": {"legal": paper.0, "reason": paper.1},
                        "v1-mysql": {"legal": mysql.0, "reason": mysql.1}
                    },
                    "v2_printing_price_check": per_print_v2
                })
            })
            .collect()
    }

    pub fn card_detail(&self, name: &str) -> Result<Value> {
        let card = self.get_card(name)?;
        let ps = self.printings_for(card.id)?;
        let lowest = self.lowest_for(card.id)?;
        let mtgo = evaluate_card_v1(&card, &ps, "v1-mtgo");
        let paper = evaluate_card_v1(&card, &ps, "v1-paper-eur");
        let mysql = evaluate_card_v1(&card, &ps, "v1-mysql");
        let (v2_live, v2_live_reason) = evaluate_v2_prices(lowest.as_ref());
        let month = self.current_month();
        let snap = self.snapshot_row(&month, card.id)?;
        let hist = self.history(&card.name)?;
        let mut stats = Map::new();
        for cur in ["usd", "tix", "eur"] {
            let fb = lowest.as_ref().and_then(|l| match cur { "usd" => l.usd, "tix" => l.tix, _ => l.eur });
            if let Some(s) = self.currency_stats(card.id, cur, fb)? {
                stats.insert(cur.to_string(), s);
            }
        }
        Ok(json!({
            "card": card.name,
            "layout": card.layout,
            "mana_cost": card.mana_cost,
            "cmc": card.cmc,
            "type": card.card_type,
            "text": card.oracle_text,
            "power": card.power,
            "toughness": card.toughness,
            "loyalty": card.loyalty,
            "image_name": card.image_name,
            "colors": card.colors,
            "color_identity": card.color_identity,
            "legacy_legal": card.legacy_legal,
            "legalities": card.legalities,
            "heirloom_legal": card.heirloom_legal,
            "v2_live_flag": v2_live,
            "v2_live_reason": v2_live_reason,
            "lowest_seen_across_sets": lowest.as_ref().map(|l| json!({"usd": l.usd, "tix": l.tix, "eur": l.eur, "updated_at": l.updated_at})),
            "printings": self.printing_evals_json(&card, &ps),
            "live": {
                "v1-mtgo": {"legal": mtgo.legal, "reason": mtgo.reason, "best_printing": mtgo.best_printing},
                "v1-paper-eur": {"legal": paper.legal, "reason": paper.reason, "best_printing": paper.best_printing},
                "v1-mysql": {"legal": mysql.legal, "reason": mysql.reason, "best_printing": mysql.best_printing},
                "v2": {"legal": v2_live, "reason": v2_live_reason}
            },
            "snapshot": {
                "month": month,
                "v1-mtgo": snap.as_ref().map(|s| json!({"legal": s.v1_mtgo, "reason": s.v1_mtgo_reason})),
                "v1-paper-eur": snap.as_ref().map(|s| json!({"legal": s.v1_paper, "reason": s.v1_paper_reason})),
                "v1-mysql": snap.as_ref().map(|s| json!({"legal": s.v1_mysql, "reason": s.v1_mysql_reason})),
                "v2": snap.as_ref().map(|s| json!({"legal": s.v2, "reason": s.v2_reason}))
            },
            "price_stats": stats,
            "history": hist["history"]
        }))
    }

    pub fn price(&self, name: &str) -> Result<Value> {
        let d = self.card_detail(name)?;
        Ok(json!({
            "card": d["card"],
            "printings": d["printings"],
            "lowest_seen_across_sets": d["lowest_seen_across_sets"],
            "price_stats": d["price_stats"],
            "history_count": d["history"].as_array().map(|a| a.len()).unwrap_or(0)
        }))
    }

    fn primary_rarity(ps: &[PrintingRow]) -> String {
        ps.iter()
            .max_by_key(|p| rarity_rank(&p.rarity))
            .map(|p| normalize_rarity(&p.rarity))
            .unwrap_or_else(|| "Special".to_string())
    }

    fn card_rows_base(&self, month: Option<&str>) -> Result<(String, Vec<Value>)> {
        let month = self.resolve_month(month)?;
        let cards = self.cards_all()?;
        let printings = self.printings_all()?;
        let lowest = self.lowest_all()?;
        let snaps = self.snapshot_rows_for_month(&month)?;
        let mut by_card: HashMap<i64, Vec<PrintingRow>> = HashMap::new();
        for p in &printings {
            by_card.entry(p.card_id).or_default().push(p.clone());
        }
        let mut rows = Vec::new();
        for c in &cards {
            let ps = by_card.get(&c.id).cloned().unwrap_or_default();
            let low = lowest.get(&c.id);
            let s = snaps.get(&c.id);
            let (v1_mtgo, r_mtgo) = s
                .map(|s| Self::snap_row_fields(s, "v1-mtgo"))
                .unwrap_or_else(|| {
                    let e = evaluate_card_v1(c, &ps, "v1-mtgo");
                    (e.legal, e.reason)
                });
            let (v1_paper, _) = s
                .map(|s| Self::snap_row_fields(s, "v1-paper-eur"))
                .unwrap_or_else(|| {
                    let e = evaluate_card_v1(c, &ps, "v1-paper-eur");
                    (e.legal, e.reason)
                });
            let (v1_mysql, _) = s
                .map(|s| Self::snap_row_fields(s, "v1-mysql"))
                .unwrap_or_else(|| {
                    let e = evaluate_card_v1(c, &ps, "v1-mysql");
                    (e.legal, e.reason)
                });
            let (v2, v2_reason) = s
                .map(|s| (s.v2, s.v2_reason.clone()))
                .unwrap_or_else(|| evaluate_v2_prices(low));
            let cheapest_set = ps
                .iter()
                .filter(|p| p.usd.is_some() || p.tix.is_some() || p.eur.is_some())
                .min_by(|a, b| {
                    let av = a.usd.or(a.tix).or(a.eur).unwrap_or(f64::INFINITY);
                    let bv = b.usd.or(b.tix).or(b.eur).unwrap_or(f64::INFINITY);
                    av.partial_cmp(&bv).unwrap_or(std::cmp::Ordering::Equal)
                })
                .map(|p| p.set_code.clone())
                .unwrap_or_default();
            let mut stats = Map::new();
            for cur in ["usd", "tix", "eur"] {
                let fb = low.and_then(|l| match cur { "usd" => l.usd, "tix" => l.tix, _ => l.eur });
                if let Some(st) = self.currency_stats(c.id, cur, fb)? {
                    stats.insert(cur.to_string(), st);
                }
            }
            rows.push(json!({
                "id": c.id,
                "name": c.name,
                "rarity": Self::primary_rarity(&ps),
                "mana_cost": c.mana_cost,
                "cmc": c.cmc,
                "type": c.card_type,
                "colors": c.colors,
                "color_identity": c.color_identity,
                "legacy_legal": c.legacy_legal,
                "legalities": c.legalities,
                "set": cheapest_set,
                "usd": low.and_then(|l| l.usd),
                "tix": low.and_then(|l| l.tix),
                "eur": low.and_then(|l| l.eur),
                "v1_mtgo_legal": v1_mtgo,
                "v1_paper_legal": v1_paper,
                "v1_mysql_legal": v1_mysql,
                "v1_legal": v1_mtgo,
                "v1_reason": r_mtgo,
                "v2_legal": v2,
                "v2_reason": v2_reason,
                "heirloom_legal": c.heirloom_legal,
                "lowest_seen_across_sets": {"usd": low.and_then(|l| l.usd), "tix": low.and_then(|l| l.tix), "eur": low.and_then(|l| l.eur)},
                "price_stats": stats,
                "month": month
            }));
        }
        Ok((month, rows))
    }

    pub fn cards_list(
        &self,
        q: Option<&str>,
        rarity: Option<&str>,
        color: Option<&str>,
        legal: Option<&str>,
        month: Option<&str>,
    ) -> Result<Value> {
        let (month, mut rows) = self.card_rows_base(month)?;
        if let Some(q) = q.filter(|s| !s.trim().is_empty()) {
            let ql = q.to_ascii_lowercase();
            rows.retain(|r| r["name"].as_str().unwrap_or("").to_ascii_lowercase().contains(&ql));
        }
        if let Some(r) = rarity.filter(|s| !s.trim().is_empty() && !s.eq_ignore_ascii_case("all")) {
            let rn = normalize_rarity(r);
            rows.retain(|x| x["rarity"].as_str().unwrap_or("") == rn);
        }
        if let Some(c) = color.filter(|s| !s.trim().is_empty() && !s.eq_ignore_ascii_case("all")) {
            let cs: Vec<String> = c
                .split(',')
                .map(|x| x.trim().to_ascii_uppercase())
                .filter(|x| !x.is_empty())
                .collect();
            rows.retain(|x| {
                let cols: Vec<String> = x["colors"]
                    .as_array()
                    .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                    .unwrap_or_default();
                cs.iter().any(|code| {
                    if code == "C" {
                        cols.is_empty()
                    } else {
                        cols.iter().any(|c| c.eq_ignore_ascii_case(code))
                    }
                })
            });
        }
        if let Some(l) = legal.filter(|s| !s.trim().is_empty()) {
            match l.to_ascii_lowercase().as_str() {
                "heirloom" | "v1" => rows.retain(|r| r["v1_mtgo_legal"].as_bool().unwrap_or(false)),
                "v2" => rows.retain(|r| r["v2_legal"].as_bool().unwrap_or(false)),
                "both" => rows.retain(|r| {
                    r["v1_mtgo_legal"].as_bool().unwrap_or(false)
                        && r["v2_legal"].as_bool().unwrap_or(false)
                }),
                "all" => {}
                other => bail!("bad_request: unknown legal filter {other}"),
            }
        }
        Ok(json!({"month": month, "count": rows.len(), "cards": rows}))
    }

    pub fn prices_table(&self, sort: Option<&str>, currency: Option<&str>, month: Option<&str>) -> Result<Value> {
        let currency = currency.unwrap_or("usd").to_ascii_lowercase();
        if !matches!(currency.as_str(), "usd" | "tix" | "eur") {
            bail!("bad_request: currency must be usd, tix or eur");
        }
        let sort = sort.unwrap_or("name").to_ascii_lowercase();
        if !matches!(sort.as_str(), "name" | "usd" | "tix" | "eur" | "trend" | "rarity") {
            bail!("bad_request: sort must be name, usd, tix, eur, trend or rarity");
        }
        let (month, mut rows) = self.card_rows_base(month)?;
        match sort.as_str() {
            "name" => rows.sort_by(|a, b| {
                a["name"].as_str().unwrap_or("").to_ascii_lowercase().cmp(&b["name"].as_str().unwrap_or("").to_ascii_lowercase())
            }),
            "rarity" => rows.sort_by(|a, b| {
                let ar = rarity_rank(a["rarity"].as_str().unwrap_or(""));
                let br = rarity_rank(b["rarity"].as_str().unwrap_or(""));
                br.cmp(&ar).then_with(|| a["name"].as_str().unwrap_or("").cmp(b["name"].as_str().unwrap_or("")))
            }),
            "trend" => rows.sort_by(|a, b| {
                let av = a["price_stats"].get(&currency).and_then(|v| v["trend"].as_f64()).unwrap_or(f64::INFINITY);
                let bv = b["price_stats"].get(&currency).and_then(|v| v["trend"].as_f64()).unwrap_or(f64::INFINITY);
                av.partial_cmp(&bv).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a["name"].as_str().unwrap_or("").cmp(b["name"].as_str().unwrap_or("")))
            }),
            k => rows.sort_by(|a, b| {
                let av = a[k].as_f64().unwrap_or(f64::INFINITY);
                let bv = b[k].as_f64().unwrap_or(f64::INFINITY);
                av.partial_cmp(&bv).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a["name"].as_str().unwrap_or("").cmp(b["name"].as_str().unwrap_or("")))
            }),
        }
        Ok(json!({"month": month, "sort": sort, "currency": currency, "count": rows.len(), "rows": rows}))
    }

    pub fn trends(&self, card: Option<&str>, currency: Option<&str>) -> Result<Value> {
        let currencies: Vec<String> = match currency {
            Some(c) => {
                let c = c.to_ascii_lowercase();
                if !matches!(c.as_str(), "usd" | "tix" | "eur") {
                    bail!("bad_request: currency must be usd, tix or eur");
                }
                vec![c]
            }
            None => vec!["usd".into(), "tix".into(), "eur".into()],
        };
        if let Some(name) = card {
            let c = self.get_card(name)?;
            let low = self.lowest_for(c.id)?;
            let mut per = Map::new();
            for cur in &currencies {
                let fb = low.as_ref().and_then(|l| match cur.as_str() { "usd" => l.usd, "tix" => l.tix, _ => l.eur });
                if let Some(st) = self.currency_stats(c.id, cur, fb)? {
                    per.insert(cur.clone(), st);
                }
            }
            return Ok(json!({"card": c.name, "currencies": per, "view": "trend_vs_low_high"}));
        }
        let cards = self.cards_all()?;
        let low = self.lowest_all()?;
        let mut rows = Vec::new();
        for c in &cards {
            for cur in &currencies {
                let fb = low.get(&c.id).and_then(|l| match cur.as_str() { "usd" => l.usd, "tix" => l.tix, _ => l.eur });
                if let Some(st) = self.currency_stats(c.id, cur, fb)? {
                    rows.push(json!({
                        "card": c.name,
                        "currency": cur,
                        "low": st["low"],
                        "high": st["high"],
                        "latest": st["latest"],
                        "trend": st["trend"],
                        "observations": st["observations"],
                        "trend_method": st["trend_method"]
                    }));
                }
            }
        }
        Ok(json!({"count": rows.len(), "rows": rows, "view": "trend_vs_low_high"}))
    }

    pub fn history(&self, card: &str) -> Result<Value> {
        let c = self.get_card(card)?;
        let mut stmt = self.conn.prepare(
            "SELECT set_code,currency,price,observed_at,source FROM price_history WHERE card_id=?1 ORDER BY observed_at,id",
        )?;
        let rows = stmt.query_map([c.id], |r| {
            Ok(json!({
                "set": r.get::<_, Option<String>>(0)?,
                "currency": r.get::<_, String>(1)?,
                "price": r.get::<_, f64>(2)?,
                "observed_at": r.get::<_, String>(3)?,
                "source": r.get::<_, String>(4)?
            }))
        })?;
        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(json!({"card": c.name, "count": list.len(), "history": list}))
    }

    pub fn printings(&self, card: Option<&str>, set: Option<&str>) -> Result<Value> {
        let cards = if let Some(name) = card {
            vec![self.get_card(name)?]
        } else {
            self.cards_all()?
        };
        let mut out = Vec::new();
        for c in &cards {
            let ps = self.printings_for(c.id)?;
            let mut vals = self.printing_evals_json(c, &ps);
            if let Some(s) = set {
                vals.retain(|v| v["set"].as_str().unwrap_or("").eq_ignore_ascii_case(s));
            }
            out.extend(vals);
        }
        Ok(json!({"count": out.len(), "printings": out}))
    }

    pub fn check_deck(
        &self,
        text: &str,
        mode: Option<&str>,
        policy: Option<&str>,
        month: Option<&str>,
    ) -> Result<Value> {
        let mode = mode.unwrap_or("v1").to_ascii_lowercase();
        if !matches!(mode.as_str(), "v1" | "v2" | "both") {
            bail!("bad_request: mode must be v1, v2 or both");
        }
        let policy_id = policy.unwrap_or(DEFAULT_V1_POLICY);
        let _ = policy_def(policy_id)?;
        let month = self.resolve_month(month)?;
        if !self.snapshot_exists(&month)? {
            bail!("snapshot_not_found: no snapshot for month {month}");
        }
        let cards = parse_decklist(text)?;
        let mut checks = Vec::new();
        let mut errors = Vec::new();
        let mut main_count = 0i64;
        let mut sideboard_count = 0i64;
        let mut commander_count = 0i64;
        let mut all_v1 = true;
        let mut all_v2 = true;
        for (count, name, section) in cards {
            match section.as_str() {
                "Sideboard" => sideboard_count += count,
                "Commander" => commander_count += count,
                _ => main_count += count,
            }
            let row = self
                .conn
                .query_row(
                    "SELECT id FROM cards WHERE name=?1 COLLATE NOCASE",
                    [&name],
                    |r| r.get::<_, i64>(0),
                )
                .optional()?;
            if let Some(card_id) = row {
                let snap = self.snapshot_row(&month, card_id)?;
                let (v1, v1_reason, v2, v2_reason) = match snap {
                    Some(s) => {
                        let (l, r) = Self::snap_row_fields(&s, policy_id);
                        (l, r, s.v2, s.v2_reason)
                    }
                    None => (false, "no_snapshot_row".to_string(), false, "no_snapshot_row".to_string()),
                };
                let mode_ok = match mode.as_str() {
                    "v1" => v1,
                    "v2" => v2,
                    _ => v1 && v2,
                };
                if !v1 { all_v1 = false; }
                if !v2 { all_v2 = false; }
                if !mode_ok {
                    let why = match mode.as_str() {
                        "v1" => v1_reason.clone(),
                        "v2" => v2_reason.clone(),
                        _ => format!("v1: {v1_reason}; v2: {v2_reason}"),
                    };
                    errors.push(format!(
                        "{count}x {name} ({section}) is not legal in Heirloom {mode} [{policy_id}/{month}]: {why}"
                    ));
                }
                checks.push(DeckCardCheck {
                    count,
                    name,
                    section,
                    v1_legal: v1,
                    v2_legal: v2,
                    v1_reason,
                    v2_reason,
                    known: true,
                });
            } else {
                all_v1 = false;
                all_v2 = false;
                errors.push(format!("{count}x {name} ({section}): unknown card"));
                checks.push(DeckCardCheck {
                    count,
                    name,
                    section,
                    v1_legal: false,
                    v2_legal: false,
                    v1_reason: "unknown_card".to_string(),
                    v2_reason: "unknown_card".to_string(),
                    known: false,
                });
            }
        }
        let legal = errors.is_empty();
        let report = DeckReport {
            cards: checks,
            errors: errors.clone(),
            mode: mode.clone(),
            month: month.clone(),
            policy: policy_id.to_string(),
            legal,
            v1_legal: all_v1,
            v2_legal: all_v2,
            main_count,
            sideboard_count,
            commander_count,
        };
        Ok(json!({
            "format": "Heirloom",
            "mode": report.mode,
            "policy": report.policy,
            "month": report.month,
            "legal": report.legal,
            "v1_legal": report.v1_legal,
            "v2_legal": report.v2_legal,
            "main_count": report.main_count,
            "sideboard_count": report.sideboard_count,
            "commander_count": report.commander_count,
            "total_cards": report.main_count + report.sideboard_count + report.commander_count,
            "card_count": report.cards.len(),
            "cards": report.cards.iter().map(|c| json!({
                "count": c.count,
                "name": c.name,
                "section": c.section,
                "known": c.known,
                "v1_legal": c.v1_legal,
                "v2_legal": c.v2_legal,
                "v1_reason": c.v1_reason,
                "v2_reason": c.v2_reason
            })).collect::<Vec<_>>(),
            "errors": report.errors
        }))
    }

    pub fn v2_schema(&self) -> Result<Value> {
        let tables = vec![
            json!({"table": "card", "columns": ["id","layout","name","mana_cost","cmc","type","text","power","toughness","loyalty","image_name","heirloom_legal","tix","usd","eur"], "view": "v2_card"}),
            json!({"table": "color", "columns": ["id","name","symbol"]}),
            json!({"table": "card_color", "columns": ["id","card_id","color_id"]}),
            json!({"table": "card_color_identity", "columns": ["id","card_id","color_id"]}),
            json!({"table": "card_supertype", "columns": ["id","card_id","supertype"]}),
            json!({"table": "card_type", "columns": ["id","card_id","type"]}),
            json!({"table": "card_subtype", "columns": ["id","card_id","subtype"]}),
            json!({"table": "rarity", "columns": ["id","name"]}),
            json!({"table": "price_history", "columns": ["id","card_id","set_code","currency","price","observed_at","source"]}),
            json!({"table": "printings", "columns": ["id","card_id","set_code","collector_number","rarity","original_rarity","is_promo","is_precon","usd","tix","eur"]}),
            json!({"table": "card_prices", "columns": ["card_id","usd","tix","eur","updated_at"]})
        ];
        Ok(json!({
            "schema": "Heirloom v2 SQLAlchemy schema parity mapped onto embedded SQLite",
            "tables": tables,
            "routes": ["/", "/index", "/search", "/user/<name>", "/api/v2/cards", "/api/v2/card/<name>", "/api/v2/legality-list"],
            "heirloom_rule": "usd<=0.5 and tix<=0.2",
            "lowest_price_seen_across_sets": true
        }))
    }

    pub fn v2_cards(&self, q: Option<&str>, legal: Option<bool>) -> Result<Value> {
        let cards = self.cards_all()?;
        let low = self.lowest_all()?;
        let mut rows = Vec::new();
        for c in &cards {
            if let Some(q) = q.filter(|s| !s.trim().is_empty()) {
                if !c.name.to_ascii_lowercase().contains(&q.to_ascii_lowercase()) {
                    continue;
                }
            }
            if let Some(want) = legal {
                if c.heirloom_legal != want {
                    continue;
                }
            }
            let l = low.get(&c.id);
            rows.push(json!({
                "id": c.id,
                "layout": c.layout,
                "name": c.name,
                "mana_cost": c.mana_cost,
                "cmc": c.cmc,
                "type": c.card_type,
                "text": c.oracle_text,
                "power": c.power,
                "toughness": c.toughness,
                "loyalty": c.loyalty,
                "image_name": c.image_name,
                "heirloom_legal": if c.heirloom_legal { 1 } else { 0 },
                "tix": l.and_then(|p| p.tix),
                "usd": l.and_then(|p| p.usd),
                "eur": l.and_then(|p| p.eur)
            }));
        }
        Ok(json!({"count": rows.len(), "cards": rows}))
    }

    pub fn export_state(&self) -> Result<Value> {
        let cards = self.cards_all()?;
        let printings = self.printings_all()?;
        let mut by_card: HashMap<i64, Vec<PrintingRow>> = HashMap::new();
        for p in &printings {
            by_card.entry(p.card_id).or_default().push(p.clone());
        }
        let mut card_vals = Vec::new();
        for c in &cards {
            let ps = by_card.get(&c.id).cloned().unwrap_or_default();
            card_vals.push(json!({
                "name": c.name,
                "layout": c.layout,
                "mana_cost": c.mana_cost,
                "cmc": c.cmc,
                "type": c.card_type,
                "text": c.oracle_text,
                "power": c.power,
                "toughness": c.toughness,
                "loyalty": c.loyalty,
                "image_name": c.image_name,
                "colors": c.colors,
                "color_identity": c.color_identity,
                "legacy_legal": c.legacy_legal,
                "legalities": c.legalities,
                "printings": ps.iter().map(|p| json!({
                    "set": p.set_code,
                    "collector_number": p.collector_number,
                    "rarity": p.rarity,
                    "original_rarity": p.original_rarity,
                    "is_promo": p.is_promo,
                    "is_precon": p.is_precon,
                    "usd": p.usd,
                    "tix": p.tix,
                    "eur": p.eur
                })).collect::<Vec<_>>()
            }));
        }
        let mut hstmt = self.conn.prepare(
            "SELECT c.name,h.set_code,h.currency,h.price,h.observed_at,h.source FROM price_history h JOIN cards c ON c.id=h.card_id ORDER BY h.id",
        )?;
        let history: Vec<Value> = hstmt
            .query_map([], |r| {
                Ok(json!({
                    "name": r.get::<_, String>(0)?,
                    "set": r.get::<_, Option<String>>(1)?,
                    "currency": r.get::<_, String>(2)?,
                    "price": r.get::<_, f64>(3)?,
                    "observed_at": r.get::<_, String>(4)?,
                    "source": r.get::<_, String>(5)?
                }))
            })?
            .filter_map(|r| r.ok())
            .collect();
        let sets_val = self.sets()?["sets"].clone();
        Ok(json!({
            "format": "heirloom",
            "port": PORT_ID,
            "version": VERSION,
            "month": self.current_month(),
            "sets": sets_val,
            "cards": card_vals,
            "history": history,
            "snapshots": self.snapshots()?,
            "updated": self.updated()?,
            "policy": policy_json()
        }))
    }

    pub fn pricebook_template(&self) -> Value {
        json!({
            "sets": [{"code": "SET", "name": "Set Name", "release_date": "2026-01-01"}],
            "observed_at": "2026-12-01",
            "cards": [{
                "name": "Card Name", "mana_cost": "{1}", "cmc": "1", "type": "Instant", "text": "",
                "colors": ["R"], "color_identity": ["R"], "legacy_legal": true,
                "printings": [{"set": "SET", "collector_number": "1", "rarity": "Common", "original_rarity": null, "is_promo": false, "is_precon": false, "usd": 0.05, "tix": 0.02, "eur": 0.10}]
            }]
        })
    }

    // ------------------------------------------------------------------ UI
    pub fn render_page(
        &mut self,
        path: &str,
        query: &HashMap<String, String>,
        raw_query: &str,
    ) -> Result<(u16, String)> {
        let trimmed = path.trim_end_matches('/');
        let path = if trimmed.is_empty() { "/" } else { trimmed };
        match path {
            "/" => Ok((200, self.ui_hub()?)),
            "/v1" | "/v1/index" | "/v1/search.php" => Ok((200, self.ui_v1(query, raw_query)?)),
            "/v2" | "/v2/index" | "/index" => Ok((200, self.ui_v2(query)?)),
            "/search" => Ok((200, self.ui_v2_search(query)?)),
            "/heirloom" => Ok((200, self.ui_legal_list(query)?)),
            "/check" => Ok((200, self.ui_check(query)?)),
            "/prices" | "/table" => Ok((200, self.ui_prices(query)?)),
            "/trends" => Ok((200, self.ui_trends(query)?)),
            "/history" => Ok((200, self.ui_history(query)?)),
            "/sets" => Ok((200, self.ui_sets()?)),
            "/admin" | "/monthly" => Ok((200, self.ui_admin()?)),
            p if p.starts_with("/user/") => {
                let name = p.trim_start_matches("/user/");
                Ok((200, self.ui_user(name)))
            }
            p if p.starts_with("/card/") => {
                let name = p.trim_start_matches("/card/");
                self.ui_card(name)
            }
            _ => Ok((404, self.ui_404(path))),
        }
    }

    fn ui_header(&self, title: &str, active: &str) -> String {
        let escaped_title = html_escape(title);
        let mut nav = String::new();
        for (href, label) in [
            ("/v1", "v1 Checker"),
            ("/v2", "v2 Search"),
            ("/heirloom", "Legal List"),
            ("/check", "Deck Check"),
            ("/prices", "Prices"),
            ("/trends", "Trends"),
            ("/history", "History"),
            ("/sets", "Sets"),
            ("/admin", "Monthly"),
        ] {
            if active == href {
                nav.push_str(&format!(
                    "<a href=\"{href}\" aria-current=\"page\">{label}</a>"
                ));
            } else {
                nav.push_str(&format!("<a href=\"{href}\">{label}</a>"));
            }
        }
        format!(
            "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"UTF-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><meta name=\"color-scheme\" content=\"dark\"><meta name=\"description\" content=\"Clean-room local Heirloom v1 and v2 legality checker: per-rarity price caps, monthly snapshots, deck checker and v2 price history.\"><title>{escaped_title}</title><link rel=\"stylesheet\" href=\"/static/app.css\"><meta name=\"keywords\" content=\"heirloom, heirloom format, magic: the gathering, mtg, mtgo\"></head><body><a class=\"skip-link\" href=\"#main\">Skip to main content</a><header class=\"site-header\"><div class=\"topbar\"><a class=\"brand\" href=\"/\"><span class=\"brand-mark\" aria-hidden=\"true\"></span>Heirloom Port</a><nav class=\"site-nav\" aria-label=\"Primary\">{nav}</nav></div></header><main id=\"main\" tabindex=\"-1\"><h1>{escaped_title}</h1>"
        )
    }

    fn ui_footer(&self) -> String {
        let month = self.current_month();
        let last = self.meta("last_refresh_month").ok().flatten().unwrap_or(month.clone());
        format!(
            "</main><footer class=\"site-footer\"><div class=\"footer-inner\">Last update: {} &middot; monthly refresh next: {} &middot; data: clean-room fixture/user imports, no scraping</div></footer></body></html>",
            html_escape(&last),
            html_escape(&next_month_start(&last))
        )
    }

    fn ui_hub(&self) -> Result<String> {
        let st = self.status_summary()?;
        let snap = self.snapshots()?;
        let month = self.current_month();
        let next = next_month_start(&month);
        let mut html = self.ui_header("Heirloom v1 + v2 Parity Port — Heirloom Legality Checker", "");
        html.push_str(&format!(
            r#"<p class="lede">Local clean-room Rust single-binary port of Heirloom v1 (PHP) and Heirloom v2 (Flask). Month <code>{month}</code>, {cards} cards, {printings} printings, {sets} sets, {v2} v2-legal cards. <span class="badge badge-gold">monthly refresh</span></p>"#,
            month = html_escape(&month),
            cards = st["card_count"],
            printings = st["printing_count"],
            sets = st["set_count"],
            v2 = st["live_v2_legal"]
        ));
        html.push_str(&format!(
            r#"<div class="stat-grid" role="list" aria-label="Current snapshot summary">
<div class="stat" role="listitem"><span class="stat-value">{month}</span><span class="stat-label">Current month</span></div>
<div class="stat" role="listitem"><span class="stat-value">{cards}</span><span class="stat-label">Cards</span></div>
<div class="stat" role="listitem"><span class="stat-value">{printings}</span><span class="stat-label">Printings</span></div>
<div class="stat" role="listitem"><span class="stat-value">{v2}</span><span class="stat-label">v2 legal</span></div>
</div>"#,
            month = html_escape(&month),
            cards = st["card_count"],
            printings = st["printing_count"],
            v2 = st["live_v2_legal"]
        ));
        html.push_str(r#"<section class="card" aria-labelledby="quick-search-title">
<h2 id="quick-search-title">Search the Heirloom database</h2>
<form class="toolbar hub-search" action="/search" method="get" name="search" role="search">
<div class="field"><label for="home-format">Format</label><select id="home-format" name="select"><option value="Heirloom" selected>Heirloom</option><option value="Standard">Standard</option><option value="Modern">Modern</option><option value="Legacy">Legacy</option></select></div>
<div class="field field-grow"><label for="home-card">Card name</label><input id="home-card" type="search" name="q" placeholder="e.g. Hollow Ember" /></div>
<button type="submit">Search v2</button>
</form>
<p class="muted">The same format select and card query as <code>/v2</code> and <code>/index</code>; results use the per-card v2 legality flag.</p>
</section>"#);
        html.push_str(r#"<div class="feature-grid">
<section class="card">
<h2>v1 — per-rarity price legality</h2>
<p>MTGO caps common $0.05 / uncommon $0.10 / rare $0.20 / mythic $1.00; paper EUR variant 0.15 / 0.25 / 0.40 / 0.40; one cheap eligible printing makes a card legal; promo/precon at original highest rarity; monthly snapshots; trend vs low/high prices.</p>
<p class="link-row"><a href="/v1">Open v1 checker</a> &middot; <a href="/heirloom">Legal list</a> &middot; <a href="/trends">Price trends</a></p>
</section>
<section class="card">
<h2>v2 — per-card heirloom_legal flag</h2>
<p>usd &lt;= 0.5 and tix &lt;= 0.2 over the lowest price seen across sets; per-set card prices; price history; search page and per-card flag.</p>
<p class="link-row"><a href="/v2">Open v2 search</a> &middot; <a href="/api/v2/cards">/api/v2/cards</a> &middot; <a href="/api/v2/schema">schema</a></p>
</section>
</div>"#);
        html.push_str(&format!(
            r#"<section class="card">
<h2>Snapshots</h2>
<p>Current month <code>{month}</code>; next refresh <code>{next}</code>.</p>
<details class="disclosure"><summary>View raw snapshot JSON</summary><pre>{snap}</pre></details>
<p class="link-row"><a href="/check">Deck checker</a> &middot; <a href="/prices">Price table</a> &middot; <a href="/api/status">/api/status</a> &middot; <a href="/api/policy">/api/policy</a></p>
</section>"#,
            month = html_escape(&month),
            next = html_escape(&next),
            snap = html_escape(&serde_json::to_string_pretty(&snap)?)
        ));
        html.push_str(&self.ui_footer());
        Ok(html)
    }

    fn ui_v1(&self, query: &HashMap<String, String>, raw_query: &str) -> Result<String> {
        let pairs = parse_raw_query(raw_query);
        let mut colors: Vec<String> = Vec::new();
        let mut rarities: Vec<String> = Vec::new();
        let mut card_search: Option<String> = None;
        let mut format = query.get("format").cloned().unwrap_or_else(|| "Heirloom".to_string());
        let mut show_only_names = false;
        for (k, v) in &pairs {
            match k.as_str() {
                "cardSearch" | "q" => card_search = Some(v.clone()),
                "color[]" | "color" => colors.push(v.clone()),
                "rarity[]" | "rarity" => rarities.push(v.clone()),
                "format" => format = v.clone(),
                "showOnlyNames" => show_only_names = true,
                _ => {}
            }
        }
        let search_provided = card_search.is_some();
        let card_search_val = card_search.clone().unwrap_or_default();
        let mut html = self.ui_header("Heirloom Legality Checker", "/v1");
        html.push_str(r#"<form id="frmSearch" class="toolbar v1-filters" action="/v1" method="GET">"#);
        html.push_str(&format!(
            r#"<div class="field field-grow"><label for="cardSearch">Card name</label><input id="cardSearch" type="search" name="cardSearch" placeholder="e.g. Ember" value="{}" /></div>"#,
            html_escape(&card_search_val)
        ));
        html.push_str(r#"<fieldset class="field"><legend>Color</legend><div class="checks">"#);
        for (code, label) in [("W", "White"), ("U", "Blue"), ("B", "Black"), ("R", "Red"), ("G", "Green"), ("C", "Colorless")] {
            let checked = if colors.iter().any(|c| c == code) { " checked=\"checked\"" } else { "" };
            html.push_str(&format!(
                r#"<label class="check"><input type="checkbox" name="color[]" value="{code}"{checked} /><i class="ms ms-{}" aria-hidden="true">{code}</i>{label}</label>"#,
                code.to_ascii_lowercase(),
                label = label
            ));
        }
        html.push_str("</div></fieldset>");
        html.push_str(r#"<div class="field"><label for="formatSelection">Format</label><select name="format" id="formatSelection">"#);
        for opt in ["Heirloom", "Penny Dreadful", "Standard", "Modern", "Legacy"] {
            let sel = if format == opt { " selected=\"selected\"" } else { "" };
            html.push_str(&format!("<option value=\"{opt}\"{sel}>{opt}</option>"));
        }
        html.push_str("</select></div>");
        html.push_str(r#"<fieldset class="field"><legend>Rarity</legend><div class="checks">"#);
        for (code, label) in [("C", "Common"), ("U", "Uncommon"), ("R", "Rare")] {
            let checked = if rarities.iter().any(|r| r == code) { " checked=\"checked\"" } else { "" };
            html.push_str(&format!(
                r#"<label class="check"><input type="checkbox" name="rarity[]" value="{code}"{checked} />{label}</label>"#
            ));
        }
        html.push_str("</div></fieldset>");
        html.push_str("<label class=\"check check-wide\"><input type=\"checkbox\" name=\"showOnlyNames\"");
        if show_only_names { html.push_str(" checked=\"checked\""); }
        html.push_str(" /> Show only names</label>");
        html.push_str("<div class=\"form-actions\"><button id=\"search-submit\" type=\"submit\">Search</button></div></form>");
        if search_provided {
            let rows = self.v1_search(
                &card_search_val,
                &colors,
                &rarities,
                &format,
            )?;
            if rows.is_empty() {
                html.push_str(&format!(
                    r#"<div class="empty-state"><p>No search results for {}:</p><p class="muted">Try a shorter card name or clear a color or rarity filter.</p></div>"#,
                    html_escape(&card_search_val)
                ));
            } else {
                html.push_str(&format!(
                    r#"<div class="result-meta"><p><strong>Total cards: {}</strong></p>"#,
                    rows.len()
                ));
                if !card_search_val.is_empty() {
                    html.push_str(&format!(
                        "<p>Search results for {}:</p>",
                        html_escape(&card_search_val)
                    ));
                }
                html.push_str("</div>");
                if show_only_names {
                    html.push_str(r#"<div class="table-scroll" role="region" aria-label="Card names" tabindex="0"><table id="cardTable"><tbody>"#);
                    for r in &rows {
                        html.push_str(&format!(
                            "<tr><td>{}</td></tr>",
                            html_escape(r["name"].as_str().unwrap_or(""))
                        ));
                    }
                    html.push_str("</tbody></table></div>");
                } else {
                    html.push_str(r#"<div class="table-scroll" role="region" aria-label="Heirloom v1 search results" tabindex="0"><table id="cardTable" class="tablesorter" aria-label="Heirloom v1 search results"><thead><tr><th scope="col">R</th><th scope="col">COLOR</th><th scope="col">NAME</th><th scope="col">USD</th><th scope="col">TIX</th></tr></thead><tbody>"#);
                    for r in &rows {
                        html.push_str(&format!(
                            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                            html_escape(r["rarity"].as_str().unwrap_or("")),
                            color_pips_value(&r["colors"]),
                            html_escape(r["name"].as_str().unwrap_or("")),
                            fmt_opt_f64(r["usd"].as_f64()),
                            fmt_opt_f64(r["tix"].as_f64())
                        ));
                    }
                    html.push_str("</tbody></table></div>");
                }
            }
        } else {
            html.push_str(r#"<div class="empty-state"><p>Enter a card name to search the Heirloom database.</p><p class="muted">Filter by color, rarity or format; results list v1 legal cards sorted by USD.</p></div>"#);
        }
        html.push_str(&self.ui_footer());
        Ok(html)
    }

    fn ui_v2_header(&self, title: &str) -> String {
        format!(
            r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="UTF-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{}</title>
<meta name="color-scheme" content="light">
<meta name="description" content="Heirloom card price search">
<link rel="stylesheet" href="/static/app.css">
</head>
<body class="v2-page">
<a class="skip-link" href="#main">Skip to main content</a>
<nav class="navbar v2-navbar" aria-label="Main navigation">
  <div class="container v2-navbar-inner">
    <a class="navbar-brand v2-brand" href="/v2">Heirloom</a>
    <button class="v2-nav-toggle" type="button" aria-label="Toggle navigation" aria-expanded="false" aria-controls="v2-nav-links">
      <span class="v2-icon-bar"></span>
      <span class="v2-icon-bar"></span>
      <span class="v2-icon-bar"></span>
    </button>
    <div class="v2-nav-links" id="v2-nav-links">
      <a href="/v2">Home</a>
    </div>
  </div>
</nav>
<main id="main" class="container v2-main">
"##,
            html_escape(title)
        )
    }

    fn ui_v2_footer(&self) -> String {
        r#"</main><script>
(function(){
  var buttons = document.querySelectorAll('.v2-nav-toggle');
  for (var i = 0; i < buttons.length; i++) {
    buttons[i].addEventListener('click', function () {
      var id = this.getAttribute('aria-controls');
      var target = id ? document.getElementById(id) : null;
      if (!target) return;
      var open = target.classList.toggle('open');
      this.setAttribute('aria-expanded', open ? 'true' : 'false');
    });
  }
})();
</script></body></html>"#
            .to_string()
    }

    fn ui_v2_form(&self, selected: &str, q: &str) -> String {
        let mut html = String::from(
            r#"<form class="v2-search" style="display: inline;" action="/search" method="get" name="search">
    <select id="select" name="select" aria-label="Format">"#,
        );
        for opt in ["Heirloom", "Standard", "Modern", "Legacy"] {
            let sel = if selected == opt {
                " selected=\"selected\""
            } else {
                ""
            };
            html.push_str(&format!("<option{sel} value=\"{opt}\">{opt}</option>"));
        }
        html.push_str(&format!(
            r#"</select>
    <input id="q" name="q" required size="20" type="text" aria-label="Card name" value="{}">
    <input type="submit" value="Search">
  </form>"#,
            html_escape(q)
        ));
        html
    }

    fn ui_v2_home(&self, query: &HashMap<String, String>) -> Result<String> {
        let selected = query.get("select").map(String::as_str).unwrap_or("");
        let mut html = self.ui_v2_header("Index");
        html.push_str(r#"<div class="page-header v2-page-header"><h1 class="sr-only">Heirloom card search</h1>"#);
        html.push_str(&self.ui_v2_form(selected, ""));
        html.push_str("</div>");
        html.push_str(&self.ui_v2_footer());
        Ok(html)
    }

    fn ui_v2(&self, query: &HashMap<String, String>) -> Result<String> {
        self.ui_v2_home(query)
    }

    fn ui_v2_search(&self, query: &HashMap<String, String>) -> Result<String> {
        if !query.contains_key("q") {
            return self.ui_v2_home(query);
        }
        let q = query.get("q").map(String::as_str).unwrap_or("");
        let selected = query.get("select").map(String::as_str).unwrap_or("");
        let filter = if selected == "Heirloom" { "Heirloom" } else { "" };
        let rows = self.v2_search(q, filter)?;
        let mut html = self.ui_v2_header("Index");
        html.push_str(r#"<div class="page-header v2-page-header">"#);
        html.push_str(&self.ui_v2_form(selected, q));
        html.push_str(&format!(
            "\n  <h1>Search results for &quot;{}&quot;:</h1>\n",
            html_escape(q)
        ));
        if rows.is_empty() {
            html.push_str("<p>No Items</p>");
        } else {
            html.push_str(r#"<table class="v2-table" aria-label="Search results"><thead><tr><th scope="col">NAME</th><th scope="col">COST</th><th scope="col">USD</th><th scope="col">TIX</th></tr></thead><tbody>"#);
            for r in &rows {
                html.push_str(&format!(
                    "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                    html_escape(r["name"].as_str().unwrap_or("")),
                    html_escape(r["mana_cost"].as_str().unwrap_or("")),
                    fmt_v2_price(r["usd"].as_f64()),
                    fmt_v2_price(r["tix"].as_f64())
                ));
            }
            html.push_str("</tbody></table>");
        }
        html.push_str("</div>");
        html.push_str(&self.ui_v2_footer());
        Ok(html)
    }

    fn ui_user(&self, name: &str) -> String {
        let display = if name.trim().is_empty() || name == "Guest" {
            "Guest"
        } else {
            "Guest"
        };
        let mut html = self.ui_v2_header("Heirloom");
        html.push_str(&format!(
            r#"<div class="page-header v2-page-header"><h1>User: {}</h1></div>"#,
            html_escape(display)
        ));
        html.push_str(&self.ui_v2_footer());
        html
    }

    fn ui_legal_list(&self, query: &HashMap<String, String>) -> Result<String> {
        let mode = query.get("mode").map(|s| s.as_str());
        let policy = query.get("policy").map(|s| s.as_str());
        let month = query.get("month").map(|s| s.as_str());
        let rarity = query.get("rarity").map(|s| s.as_str());
        let doc = self.legal_list(mode, policy, month, rarity)?;
        let mut html = self.ui_header("Heirloom Legal List", "/heirloom");
        html.push_str(r#"<form class="toolbar" method="get" action="/heirloom">
<div class="field"><label for="ll-mode">Mode</label><select id="ll-mode" name="mode">"#);
        for (val, label) in [("v1", "v1"), ("v2", "v2"), ("both", "both")] {
            let sel = if doc["mode"] == val {
                " selected=\"selected\""
            } else {
                ""
            };
            html.push_str(&format!(
                "<option value=\"{val}\"{sel}>{label}</option>"
            ));
        }
        html.push_str(&format!(
            r#"</select></div>
<div class="field field-grow"><label for="ll-policy">Policy</label><input id="ll-policy" name="policy" value="{}" placeholder="v1-mtgo" /></div>
<div class="field"><label for="ll-month">Month</label><input id="ll-month" name="month" value="{}" placeholder="YYYY-MM" /></div>
<button type="submit">Show</button>
</form>"#,
            html_escape(doc["policy"].as_str().unwrap_or("")),
            html_escape(doc["month"].as_str().unwrap_or(""))
        ));
        html.push_str(&format!(
            r#"<div class="result-meta"><p>Month <code>{}</code>, mode <b>{}</b>, policy <code>{}</code>: {} of {} cards legal. Hash <code class="hash">{}</code></p></div>"#,
            html_escape(doc["month"].as_str().unwrap_or("")),
            html_escape(doc["mode"].as_str().unwrap_or("")),
            html_escape(doc["policy"].as_str().unwrap_or("")),
            doc["count"],
            doc["total_cards"],
            html_escape(doc["hash"].as_str().unwrap_or(""))
        ));
        html.push_str(r#"<div class="table-scroll" role="region" aria-label="Heirloom legal list" tabindex="0"><table class="legal-list" aria-label="Heirloom legal list"><thead><tr><th scope="col">NAME</th><th scope="col">RARITY</th><th scope="col">COST</th><th scope="col">V1</th><th scope="col">V2</th><th scope="col">REASON</th></tr></thead><tbody>"#);
        for c in doc["cards"].as_array().cloned().unwrap_or_default() {
            let v1 = c["v1_legal"].as_bool().unwrap_or(false);
            let v2 = c["v2_legal"].as_bool().unwrap_or(false);
            html.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td><span class=\"badge{}\">{}</span></td><td><span class=\"badge{}\">{}</span></td><td><code class=\"reason\">{}</code></td></tr>",
                html_escape(c["name"].as_str().unwrap_or("")),
                html_escape(c["rarity"].as_str().unwrap_or("")),
                html_escape(c["mana_cost"].as_str().unwrap_or("")),
                if v1 { " legal" } else { " illegal" },
                if v1 { "legal" } else { "illegal" },
                if v2 { " legal" } else { " illegal" },
                if v2 { "legal" } else { "illegal" },
                html_escape(c["v1_reason"].as_str().unwrap_or(""))
            ));
        }
        html.push_str("</tbody></table></div>");
        html.push_str(&self.ui_footer());
        Ok(html)
    }

    fn ui_check(&self, query: &HashMap<String, String>) -> Result<String> {
        let deck = query.get("deck").cloned().unwrap_or_default();
        let mode = query
            .get("mode")
            .cloned()
            .unwrap_or_else(|| "v1".to_string());
        let policy = query
            .get("policy")
            .cloned()
            .unwrap_or_else(|| DEFAULT_V1_POLICY.to_string());
        let month = query.get("month").cloned();
        let mut html = self.ui_header("Heirloom Deck Checker", "/check");
        html.push_str(r#"<form class="toolbar toolbar-stack" method="get" action="/check">
<div class="field"><label for="check-mode">Mode</label><select id="check-mode" name="mode">"#);
        for val in ["v1", "v2", "both"] {
            let sel = if mode == val {
                " selected=\"selected\""
            } else {
                ""
            };
            html.push_str(&format!("<option value=\"{val}\"{sel}>{val}</option>"));
        }
        html.push_str(&format!(
            r#"</select></div>
<div class="field field-grow"><label for="check-policy">Policy</label><input id="check-policy" name="policy" value="{}" placeholder="v1-mtgo" /></div>
<div class="field"><label for="check-month">Month</label><input id="check-month" name="month" value="{}" placeholder="YYYY-MM" /></div>
<div class="field field-full"><label for="check-deck">Decklist</label><textarea id="check-deck" name="deck" rows="8" placeholder="4 Hollow Ember&#10;2x Glimmering Vault&#10;Sideboard">{}</textarea></div>
<div class="field-full form-actions"><button type="submit">Check Deck</button></div>
</form>"#,
            html_escape(&policy),
            html_escape(month.as_deref().unwrap_or("")),
            html_escape(&deck)
        ));
        if !deck.trim().is_empty() {
            let report = self.check_deck(&deck, Some(&mode), Some(&policy), month.as_deref())?;
            let ok = report["legal"].as_bool().unwrap_or(false);
            html.push_str(&format!(
                r#"<section class="card"><h2>Deck result: <span class="badge{}">{}</span></h2><p>Mode <b>{}</b>, policy <code>{}</code>, month <code>{}</code>; maindeck {} / sideboard {} / commander {}.</p>"#,
                if ok { " legal" } else { " illegal" },
                if ok { "LEGAL" } else { "ILLEGAL" },
                html_escape(report["mode"].as_str().unwrap_or("")),
                html_escape(report["policy"].as_str().unwrap_or("")),
                html_escape(report["month"].as_str().unwrap_or("")),
                report["main_count"],
                report["sideboard_count"],
                report["commander_count"]
            ));
            if let Some(errs) = report["errors"].as_array() {
                if !errs.is_empty() {
                    html.push_str(r#"<div class="alert" role="alert"><h3>Errors</h3><ul>"#);
                    for e in errs {
                        html.push_str(&format!(
                            "<li>{}</li>",
                            html_escape(e.as_str().unwrap_or(""))
                        ));
                    }
                    html.push_str("</ul></div>");
                }
            }
            html.push_str(r#"<div class="table-scroll" role="region" aria-label="Deck check results" tabindex="0"><table aria-label="Deck check results"><thead><tr><th scope="col">COUNT</th><th scope="col">SECTION</th><th scope="col">NAME</th><th scope="col">V1</th><th scope="col">V2</th><th scope="col">REASON</th></tr></thead><tbody>"#);
            for c in report["cards"].as_array().cloned().unwrap_or_default() {
                let v1 = c["v1_legal"].as_bool().unwrap_or(false);
                let v2 = c["v2_legal"].as_bool().unwrap_or(false);
                html.push_str(&format!(
                    "<tr><td>{}</td><td>{}</td><td>{}</td><td><span class=\"badge{}\">{}</span></td><td><span class=\"badge{}\">{}</span></td><td><code class=\"reason\">{}</code></td></tr>",
                    c["count"],
                    html_escape(c["section"].as_str().unwrap_or("")),
                    html_escape(c["name"].as_str().unwrap_or("")),
                    if v1 { " legal" } else { " illegal" },
                    if v1 { "legal" } else { "illegal" },
                    if v2 { " legal" } else { " illegal" },
                    if v2 { "legal" } else { "illegal" },
                    html_escape(c["v1_reason"].as_str().unwrap_or(""))
                ));
            }
            html.push_str("</tbody></table></div></section>");
        } else {
            html.push_str(r#"<div class="empty-state"><p>Paste a decklist above: one card per line, with a count.</p><p class="muted">Accepts <code>4 Hollow Ember</code>, <code>2x Glimmering Vault</code>, comments, and <code>Deck</code> / <code>Sideboard</code> / <code>Commander</code> sections.</p></div>"#);
        }
        html.push_str(&self.ui_footer());
        Ok(html)
    }

    fn ui_prices(&self, query: &HashMap<String, String>) -> Result<String> {
        let sort = query.get("sort").map(|s| s.as_str());
        let currency = query.get("currency").map(|s| s.as_str());
        let month = query.get("month").map(|s| s.as_str());
        let doc = self.prices_table(sort, currency, month)?;
        let cur = doc["currency"].as_str().unwrap_or("usd");
        let mut html = self.ui_header("Heirloom Price Table", "/prices");
        html.push_str(r#"<form class="toolbar" method="get" action="/prices"><div class="field"><label for="price-sort">Sort</label><select id="price-sort" name="sort">"#);
        for opt in ["name", "usd", "tix", "eur", "trend", "rarity"] {
            let sel = if doc["sort"] == opt {
                " selected=\"selected\""
            } else {
                ""
            };
            html.push_str(&format!("<option value=\"{opt}\"{sel}>{opt}</option>"));
        }
        html.push_str(r#"</select></div><div class="field"><label for="price-currency">Currency</label><select id="price-currency" name="currency">"#);
        for opt in ["usd", "tix", "eur"] {
            let sel = if cur == opt {
                " selected=\"selected\""
            } else {
                ""
            };
            html.push_str(&format!("<option value=\"{opt}\"{sel}>{opt}</option>"));
        }
        html.push_str("</select></div><button type=\"submit\">Apply</button></form>");
        html.push_str(r#"<div class="table-scroll" role="region" aria-label="Heirloom price table" tabindex="0"><table class="price-table" aria-label="Heirloom price table"><thead><tr><th scope="col">NAME</th><th scope="col">RARITY</th><th scope="col">SET</th><th scope="col">USD</th><th scope="col">TIX</th><th scope="col">EUR</th><th scope="col">V1</th><th scope="col">V2</th><th scope="col">LOW</th><th scope="col">HIGH</th><th scope="col">TREND</th></tr></thead><tbody>"#);
        for r in doc["rows"].as_array().cloned().unwrap_or_default() {
            let st = &r["price_stats"][cur];
            let v1 = r["v1_mtgo_legal"].as_bool().unwrap_or(false);
            let v2 = r["v2_legal"].as_bool().unwrap_or(false);
            html.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td><span class=\"badge{}\">{}</span></td><td><span class=\"badge{}\">{}</span></td><td>{}</td><td>{}</td><td>{}</td></tr>",
                html_escape(r["name"].as_str().unwrap_or("")),
                html_escape(r["rarity"].as_str().unwrap_or("")),
                html_escape(r["set"].as_str().unwrap_or("")),
                fmt_opt_f64(r["usd"].as_f64()),
                fmt_opt_f64(r["tix"].as_f64()),
                fmt_opt_f64(r["eur"].as_f64()),
                if v1 { " legal" } else { " illegal" },
                if v1 { "legal" } else { "illegal" },
                if v2 { " legal" } else { " illegal" },
                if v2 { "legal" } else { "illegal" },
                fmt_opt_f64(st["low"].as_f64()),
                fmt_opt_f64(st["high"].as_f64()),
                fmt_opt_f64(st["trend"].as_f64())
            ));
        }
        html.push_str("</tbody></table></div>");
        html.push_str(r#"<p class="muted">Low/high/trend use the selected currency; trend is the mean of the latest up to 3 observations compared with the all-time low and high.</p>"#);
        html.push_str(&self.ui_footer());
        Ok(html)
    }

    fn ui_trends(&self, query: &HashMap<String, String>) -> Result<String> {
        let card = query.get("card").map(|s| s.as_str());
        let currency = query.get("currency").map(|s| s.as_str());
        let doc = self.trends(card, currency)?;
        let mut html = self.ui_header("Heirloom Price Trends vs Low/High", "/trends");
        html.push_str(&format!(
            r#"<form class="toolbar" method="get" action="/trends">
<div class="field field-grow"><label for="trend-card">Card name</label><input id="trend-card" type="search" name="card" placeholder="e.g. Hollow Ember" value="{}" /></div>
<div class="field"><label for="trend-currency">Currency</label><select id="trend-currency" name="currency"><option value="">all</option>"#,
            html_escape(card.unwrap_or(""))
        ));
        for opt in ["usd", "tix", "eur"] {
            let sel = if currency == Some(opt) {
                " selected=\"selected\""
            } else {
                ""
            };
            html.push_str(&format!("<option value=\"{opt}\"{sel}>{opt}</option>"));
        }
        html.push_str("</select></div><button type=\"submit\">Show</button></form>");
        let rows: Vec<Value> = if let Some(arr) = doc.get("rows").and_then(Value::as_array) {
            arr.clone()
        } else {
            let mut tmp = Vec::new();
            if let Some(currs) = doc.get("currencies").and_then(Value::as_object) {
                for (c, st) in currs {
                    tmp.push(json!({
                        "card": doc["card"], "currency": c,
                        "low": st["low"], "high": st["high"], "latest": st["latest"],
                        "trend": st["trend"], "observations": st["observations"]
                    }));
                }
            }
            tmp
        };
        if rows.is_empty() {
            html.push_str(r#"<div class="empty-state"><p>No price observations matched.</p><p class="muted">Try another card name or clear the currency filter.</p></div>"#);
        } else {
            html.push_str(r#"<div class="table-scroll" role="region" aria-label="Heirloom price trend table" tabindex="0"><table class="trend-table" aria-label="Heirloom price trend table"><thead><tr><th scope="col">CARD</th><th scope="col">CURRENCY</th><th scope="col">LOW</th><th scope="col">HIGH</th><th scope="col">LATEST</th><th scope="col">TREND</th><th scope="col">OBS</th></tr></thead><tbody>"#);
            for r in rows {
                html.push_str(&format!(
                    "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                    html_escape(r["card"].as_str().unwrap_or("")),
                    html_escape(r["currency"].as_str().unwrap_or("")),
                    fmt_opt_f64(r["low"].as_f64()),
                    fmt_opt_f64(r["high"].as_f64()),
                    fmt_opt_f64(r["latest"].as_f64()),
                    fmt_opt_f64(r["trend"].as_f64()),
                    r["observations"]
                ));
            }
            html.push_str("</tbody></table></div>");
        }
        html.push_str(r#"<p class="muted">Trend = mean of the latest up to 3 observations, compared with the all-time low/high.</p>"#);
        html.push_str(&self.ui_footer());
        Ok(html)
    }

    fn ui_history(&self, query: &HashMap<String, String>) -> Result<String> {
        let card = query.get("card").cloned().unwrap_or_default();
        let mut html = self.ui_header("Heirloom Price History Table", "/history");
        html.push_str(&format!(
            r#"<form class="toolbar" method="get" action="/history">
<div class="field field-grow"><label for="history-card">Card name</label><input id="history-card" type="search" name="card" placeholder="e.g. Hollow Ember" value="{}" /></div>
<button type="submit">Show</button>
</form>"#,
            html_escape(&card)
        ));
        if !card.trim().is_empty() {
            let doc = self.history(&card)?;
            html.push_str(&format!(
                r#"<p>{} observations for {}</p>"#,
                doc["count"],
                html_escape(&card)
            ));
            if doc["count"].as_i64().unwrap_or(0) == 0 {
                html.push_str(r#"<div class="empty-state"><p>No price observations recorded for this card yet.</p></div>"#);
            } else {
                html.push_str(r#"<div class="table-scroll" role="region" aria-label="Price history observations" tabindex="0"><table class="history-table" aria-label="Price history observations"><thead><tr><th scope="col">OBSERVED</th><th scope="col">CURRENCY</th><th scope="col">PRICE</th><th scope="col">SET</th><th scope="col">SOURCE</th></tr></thead><tbody>"#);
                for h in doc["history"].as_array().cloned().unwrap_or_default() {
                    html.push_str(&format!(
                        "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                        html_escape(h["observed_at"].as_str().unwrap_or("")),
                        html_escape(h["currency"].as_str().unwrap_or("")),
                        fmt_opt_f64(h["price"].as_f64()),
                        html_escape(h["set"].as_str().unwrap_or("")),
                        html_escape(h["source"].as_str().unwrap_or(""))
                    ));
                }
                html.push_str("</tbody></table></div>");
            }
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT c.name,h.observed_at,h.currency,h.price,COALESCE(h.set_code,''),h.source FROM price_history h JOIN cards c ON c.id=h.card_id ORDER BY c.name,h.observed_at,h.id",
            )?;
            let rows: Vec<Value> = stmt
                .query_map([], |r| {
                    Ok(json!({
                        "card": r.get::<_, String>(0)?,
                        "observed_at": r.get::<_, String>(1)?,
                        "currency": r.get::<_, String>(2)?,
                        "price": r.get::<_, f64>(3)?,
                        "set": r.get::<_, String>(4)?,
                        "source": r.get::<_, String>(5)?
                    }))
                })?
                .filter_map(|r| r.ok())
                .collect();
            if rows.is_empty() {
                html.push_str(r#"<div class="empty-state"><p>No price observations recorded yet.</p></div>"#);
            } else {
                html.push_str(r#"<div class="table-scroll" role="region" aria-label="All price history observations" tabindex="0"><table class="history-table" aria-label="All price history observations"><thead><tr><th scope="col">CARD</th><th scope="col">OBSERVED</th><th scope="col">CURRENCY</th><th scope="col">PRICE</th><th scope="col">SET</th><th scope="col">SOURCE</th></tr></thead><tbody>"#);
                for h in rows {
                    html.push_str(&format!(
                        "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                        html_escape(h["card"].as_str().unwrap_or("")),
                        html_escape(h["observed_at"].as_str().unwrap_or("")),
                        html_escape(h["currency"].as_str().unwrap_or("")),
                        fmt_opt_f64(h["price"].as_f64()),
                        html_escape(h["set"].as_str().unwrap_or("")),
                        html_escape(h["source"].as_str().unwrap_or(""))
                    ));
                }
                html.push_str("</tbody></table></div>");
            }
        }
        html.push_str(&self.ui_footer());
        Ok(html)
    }

    fn ui_sets(&self) -> Result<String> {
        let doc = self.sets()?;
        let mut html = self.ui_header("Heirloom Sets", "/sets");
        html.push_str(r#"<div class="table-scroll" role="region" aria-label="Heirloom sets" tabindex="0"><table class="sets-table" aria-label="Heirloom sets"><thead><tr><th scope="col">CODE</th><th scope="col">NAME</th><th scope="col">RELEASE</th></tr></thead><tbody>"#);
        for s in doc["sets"].as_array().cloned().unwrap_or_default() {
            html.push_str(&format!(
                "<tr><td><code>{}</code></td><td>{}</td><td>{}</td></tr>",
                html_escape(s["code"].as_str().unwrap_or("")),
                html_escape(s["name"].as_str().unwrap_or("")),
                html_escape(s["release_date"].as_str().unwrap_or(""))
            ));
        }
        html.push_str("</tbody></table></div>");
        html.push_str(&self.ui_footer());
        Ok(html)
    }

    fn ui_admin(&self) -> Result<String> {
        let snap = self.snapshots()?;
        let updated = self.updated()?;
        let mut html = self.ui_header("Heirloom Admin / Monthly Refresh", "/admin");
        html.push_str(&format!(
            r#"<section class="card"><h2>Monthly refresh</h2><p>Last refresh month <code>{}</code> ({}); next refresh <code>{}</code>.</p><p class="muted">Legality snapshots stay frozen until an explicit refresh; v2 per-card flags update from lowest price seen on import.</p><details class="disclosure"><summary>View snapshot JSON</summary><pre>{}</pre></details></section>"#,
            html_escape(updated["last_refresh_month"].as_str().unwrap_or("")),
            html_escape(updated["last_refresh_at"].as_str().unwrap_or("")),
            html_escape(updated["next_refresh"].as_str().unwrap_or("")),
            html_escape(&serde_json::to_string_pretty(&snap)?)
        ));
        html.push_str(r#"<section class="card"><h2>Admin/import operations (headless CLI + HTTP)</h2><ul class="command-list"><li><code>port-p12-heirloom --headless --data-dir DIR import-pricebook pricebook.json</code></li><li><code>port-p12-heirloom --headless --data-dir DIR refresh --month 2027-01</code></li><li><code>port-p12-heirloom --headless --data-dir DIR admin update pricebook.json --month 2027-01</code></li><li><code>POST /api/import/pricebook</code> (JSON price book)</li><li><code>POST /api/refresh {"month":"2027-01"}</code></li><li><code>GET /api/export</code> / <code>POST /api/import</code></li></ul><p class="muted">No scraping: MTGGoldfish is not contacted. Price data comes only from the embedded synthetic fixture or user imports.</p></section>"#);
        html.push_str(&self.ui_footer());
        Ok(html)
    }

    fn ui_card(&self, name: &str) -> Result<(u16, String)> {
        let d = match self.card_detail(name) {
            Ok(d) => d,
            Err(e) => {
                let msg = e.to_string();
                if msg.starts_with("card_not_found") {
                    return Ok((404, self.ui_404(&format!("/card/{name}"))));
                }
                return Err(e);
            }
        };
        let card_name = d["card"].as_str().unwrap_or("");
        let mut html = self.ui_header(&format!("Heirloom card: {}", card_name), "");
        html.push_str(&format!(
            r#"<section class="card"><p class="eyebrow">Card detail</p><p><strong>{}</strong> <code>{}</code> &middot; {} &middot; CMC {}</p><p>Colors: {}; Legacy legal: {}; v2 heirloom_legal flag: {}</p><p>Lowest seen across sets: USD {} / TIX {} / EUR {}</p>"#,
            html_escape(card_name),
            html_escape(d["mana_cost"].as_str().unwrap_or("")),
            html_escape(d["type"].as_str().unwrap_or("")),
            html_escape(d["cmc"].as_str().unwrap_or("")),
            color_pips_value(&d["colors"]),
            d["legacy_legal"],
            d["v2_live_flag"],
            fmt_opt_f64(d["lowest_seen_across_sets"]["usd"].as_f64()),
            fmt_opt_f64(d["lowest_seen_across_sets"]["tix"].as_f64()),
            fmt_opt_f64(d["lowest_seen_across_sets"]["eur"].as_f64())
        ));
        html.push_str(r#"<div class="policy-grid">"#);
        for pol in ["v1-mtgo", "v1-paper-eur", "v1-mysql", "v2"] {
            let l = &d["live"][pol];
            let legal = l["legal"].as_bool().unwrap_or(false);
            html.push_str(&format!(
                r#"<div class="policy-row"><span class="badge{}">{}</span> <code>{}</code> <span class="reason">{}</span></div>"#,
                if legal { " legal" } else { " illegal" },
                pol,
                if legal { "legal" } else { "illegal" },
                html_escape(l["reason"].as_str().unwrap_or(""))
            ));
        }
        html.push_str("</div>");
        html.push_str(r#"<h2>Printings and per-set prices</h2><div class="table-scroll" role="region" aria-label="Printings and per-set prices" tabindex="0"><table aria-label="Printings and per-set prices"><thead><tr><th scope="col">SET</th><th scope="col">#</th><th scope="col">RARITY</th><th scope="col">EFFECTIVE</th><th scope="col">PROMO</th><th scope="col">PRECON</th><th scope="col">USD</th><th scope="col">TIX</th><th scope="col">EUR</th><th scope="col">V1 MTGO</th></tr></thead><tbody>"#);
        for p in d["printings"].as_array().cloned().unwrap_or_default() {
            let legal = p["v1"]["v1-mtgo"]["legal"].as_bool().unwrap_or(false);
            html.push_str(&format!(
                "<tr><td><code>{}</code></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td><span class=\"badge{}\">{}</span></td></tr>",
                html_escape(p["set"].as_str().unwrap_or("")),
                html_escape(p["collector_number"].as_str().unwrap_or("")),
                html_escape(p["rarity"].as_str().unwrap_or("")),
                html_escape(p["effective_rarity"].as_str().unwrap_or("")),
                if p["is_promo"].as_bool().unwrap_or(false) { "yes" } else { "no" },
                if p["is_precon"].as_bool().unwrap_or(false) { "yes" } else { "no" },
                fmt_opt_f64(p["usd"].as_f64()),
                fmt_opt_f64(p["tix"].as_f64()),
                fmt_opt_f64(p["eur"].as_f64()),
                if legal { " legal" } else { " illegal" },
                if legal { "legal" } else { "illegal" }
            ));
        }
        html.push_str(r#"</tbody></table></div><h2>Price history</h2><div class="table-scroll" role="region" aria-label="Card price history" tabindex="0"><table aria-label="Card price history"><thead><tr><th scope="col">OBSERVED</th><th scope="col">CURRENCY</th><th scope="col">PRICE</th><th scope="col">SET</th></tr></thead><tbody>"#);
        for h in d["history"].as_array().cloned().unwrap_or_default() {
            html.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                html_escape(h["observed_at"].as_str().unwrap_or("")),
                html_escape(h["currency"].as_str().unwrap_or("")),
                fmt_opt_f64(h["price"].as_f64()),
                html_escape(h["set"].as_str().unwrap_or(""))
            ));
        }
        html.push_str("</tbody></table></div></section>");
        html.push_str(&self.ui_footer());
        Ok((200, html))
    }

    fn ui_404(&self, path: &str) -> String {
        let mut html = self.ui_v2_header("Flasky - Page Not Found");
        html.push_str(&format!(
            r#"<div class="page-header v2-page-header"><h1>Not Found</h1><p class="sr-only">404 — the page <code>{}</code> was not found.</p></div>"#,
            html_escape(path)
        ));
        html.push_str(&self.ui_v2_footer());
        html
    }

    fn v1_search(
        &self,
        card_search: &str,
        colors: &[String],
        rarities: &[String],
        format: &str,
    ) -> Result<Vec<Value>> {
        let cards = self.cards_all()?;
        let printings = self.printings_all()?;
        let low = self.lowest_all()?;
        let month = self.current_month();
        let snaps = self.snapshot_rows_for_month(&month)?;
        let mut by_card: HashMap<i64, Vec<PrintingRow>> = HashMap::new();
        for p in &printings {
            by_card.entry(p.card_id).or_default().push(p.clone());
        }
        let needle = card_search.trim().to_ascii_lowercase();
        let mut rows = Vec::new();
        for c in &cards {
            if !needle.is_empty() && !c.name.to_ascii_lowercase().contains(&needle) {
                continue;
            }
            let ps = by_card.get(&c.id).cloned().unwrap_or_default();
            let primary = Self::primary_rarity(&ps);
            if !rarities.is_empty() {
                let ok = rarities.iter().any(|r| normalize_rarity(r) == primary);
                if !ok { continue; }
            }
            if !colors.is_empty() {
                let ok = colors.iter().any(|code| {
                    let up = code.to_ascii_uppercase();
                    if up == "C" {
                        c.colors.is_empty()
                    } else {
                        c.colors.iter().any(|x| x.eq_ignore_ascii_case(&up))
                    }
                });
                if !ok { continue; }
            }
            let fmt_ok = match format {
                "" | "Heirloom" => snaps.get(&c.id).map(|s| s.v1_mtgo).unwrap_or_else(|| {
                    evaluate_card_v1(c, &ps, "v1-mtgo").legal
                }),
                other => c
                    .legalities
                    .get(other)
                    .map(|v| v.eq_ignore_ascii_case("Legal"))
                    .unwrap_or(false),
            };
            if !fmt_ok { continue; }
            let l = low.get(&c.id);
            rows.push(json!({
                "name": c.name,
                "rarity": primary,
                "mana_cost": c.mana_cost,
                "colors": c.colors,
                "usd": l.and_then(|p| p.usd),
                "tix": l.and_then(|p| p.tix),
                "eur": l.and_then(|p| p.eur),
                "set": ps.first().map(|p| p.set_code.clone()).unwrap_or_default()
            }));
        }
        rows.sort_by(|a, b| {
            let av = a["usd"].as_f64().unwrap_or(f64::NEG_INFINITY);
            let bv = b["usd"].as_f64().unwrap_or(f64::NEG_INFINITY);
            bv.partial_cmp(&av).unwrap_or(std::cmp::Ordering::Equal).then_with(|| {
                a["name"].as_str().unwrap_or("").cmp(b["name"].as_str().unwrap_or(""))
            })
        });
        Ok(rows)
    }

    fn v2_search(&self, q: &str, select: &str) -> Result<Vec<Value>> {
        let cards = self.cards_all()?;
        let low = self.lowest_all()?;
        let needle = q.trim().to_ascii_lowercase();
        let mut rows = Vec::new();
        for c in &cards {
            if !c.name.to_ascii_lowercase().contains(&needle) {
                continue;
            }
            if select == "Heirloom" && !c.heirloom_legal {
                continue;
            }
            let l = low.get(&c.id);
            rows.push(json!({
                "name": c.name,
                "mana_cost": c.mana_cost,
                "usd": l.and_then(|p| p.usd),
                "tix": l.and_then(|p| p.tix),
                "eur": l.and_then(|p| p.eur)
            }));
        }
        rows.sort_by(|a, b| a["name"].as_str().unwrap_or("").cmp(b["name"].as_str().unwrap_or("")));
        Ok(rows)
    }
}

fn color_label(code: &str) -> &'static str {
    match code {
        "W" => "White",
        "U" => "Blue",
        "B" => "Black",
        "R" => "Red",
        "G" => "Green",
        "C" => "Colorless",
        _ => "Colorless",
    }
}

fn color_pip(code: &str) -> String {
    let up = code.to_ascii_uppercase();
    let c = match up.as_str() {
        "W" | "U" | "B" | "R" | "G" | "C" => up.as_str(),
        _ => "C",
    };
    let label = color_label(c);
    format!(
        "<i class=\"ms ms-{}\" title=\"{label}\" aria-label=\"{label}\">{c}</i>",
        c.to_ascii_lowercase()
    )
}

fn color_pips_value(v: &Value) -> String {
    let codes: Vec<String> = v
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    if codes.is_empty() {
        color_pip("C")
    } else {
        codes.iter().map(|c| color_pip(c)).collect::<Vec<_>>().join(" ")
    }
}

fn fmt_opt_f64(v: Option<f64>) -> String {
    match v {
        Some(x) => {
            if (x - x.round()).abs() < 1e-9 {
                format!("{:.2}", x)
            } else {
                format!("{:.4}", x)
            }
        }
        None => "—".to_string(),
    }
}

fn fmt_v2_price(v: Option<f64>) -> String {
    match v {
        Some(x) => {
            let s = format!("{x}");
            if x.fract() == 0.0 && !s.contains('.') {
                format!("{s}.0")
            } else {
                s
            }
        }
        None => "None".to_string(),
    }
}

pub fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

pub fn parse_raw_query(raw: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for pair in raw.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        out.push((percent_decode(k), percent_decode(v)));
    }
    out
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let h = (bytes[i + 1] as char).to_digit(16);
                let l = (bytes[i + 2] as char).to_digit(16);
                if let (Some(h), Some(l)) = (h, l) {
                    out.push((h * 16 + l) as u8);
                    i += 3;
                } else {
                    out.push(b'%');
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

pub fn fixture_deck() -> &'static str {
    std::str::from_utf8(FIXTURE_DECK).unwrap_or("")
}

pub fn write_export_file(path: &Path, doc: &Value) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(path, serde_json::to_string_pretty(doc)?)
        .with_context(|| format!("write {}", path.display()))?;
    let _ = fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o600));
    Ok(())
}

pub fn provenance_summary(_app: &App) -> Value {
    json!({"source": "embedded:fixtures/pricebook.json", "fixture_hashes": fixture_hashes().iter().map(|(n,h,b)| json!({"name":n,"sha256":h,"bytes":b})).collect::<Vec<_>>()})
}


#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn open() -> (tempfile::TempDir, App) {
        let dir = tempdir().unwrap();
        let app = App::open(dir.path()).unwrap();
        (dir, app)
    }

    fn card(app: &App, name: &str) -> Value {
        app.card_detail(name).unwrap()
    }

    #[test]
    fn v1_per_rarity_policies_and_v2_thresholds() {
        let (_d, app) = open();
        let hollow = card(&app, "Hollow Ember");
        assert_eq!(hollow["live"]["v1-mtgo"]["legal"], true, "{hollow}");
        assert_eq!(hollow["live"]["v1-paper-eur"]["legal"], true);
        assert_eq!(hollow["live"]["v1-mysql"]["legal"], true);
        assert_eq!(hollow["live"]["v2"]["legal"], true);
        assert!(hollow["live"]["v1-mtgo"]["reason"].as_str().unwrap().contains("eligible_printing:LEG"));
        assert!(hollow["printings"].as_array().unwrap().iter().any(|p| p["set"] == "MOD" && p["v1"]["v1-mtgo"]["legal"] == false));

        let titan = card(&app, "Titan's Requiem");
        assert_eq!(titan["live"]["v1-mtgo"]["legal"], true, "mythic tix 0.90 <= 1.00");
        assert_eq!(titan["live"]["v1-paper-eur"]["legal"], true, "eur 0.38 <= 0.40");
        assert_eq!(titan["live"]["v2"]["legal"], false, "usd 0.95 > 0.50");

        let verdant = card(&app, "Verdant Pact");
        assert_eq!(verdant["live"]["v1-mtgo"]["legal"], false, "common tix 0.07 > 0.05");
        assert_eq!(verdant["live"]["v1-paper-eur"]["legal"], false, "common eur 0.16 > 0.15");
        assert_eq!(verdant["live"]["v1-mysql"]["legal"], true, "usd 0.09<=0.25 and tix 0.07<=0.13");
        assert_eq!(verdant["live"]["v2"]["legal"], true);

        let obsidian = card(&app, "Obsidian Ledger");
        assert_eq!(obsidian["live"]["v1-mtgo"]["legal"], false);
        assert_eq!(obsidian["live"]["v1-paper-eur"]["legal"], false);
        assert_eq!(obsidian["live"]["v1-mysql"]["legal"], true);
        assert_eq!(obsidian["live"]["v2"]["legal"], false, "tix 0.22 > 0.20");

        let sunlit = card(&app, "Sunlit Archive");
        assert_eq!(sunlit["live"]["v1-mtgo"]["legal"], true, "rare tix 0.18 <= 0.20");
        assert_eq!(sunlit["live"]["v1-paper-eur"]["legal"], true);
        assert_eq!(sunlit["live"]["v2"]["legal"], false, "usd 0.55 > 0.50");

        let basic = card(&app, "Basic Isle");
        assert_eq!(basic["live"]["v1-mtgo"]["legal"], true);
        assert_eq!(basic["live"]["v1-paper-eur"]["legal"], true);
        assert_eq!(basic["live"]["v2"]["legal"], true);
        assert!(basic["live"]["v1-mtgo"]["reason"].as_str().unwrap().contains("basic_land"));
    }

    #[test]
    fn promo_precon_evaluated_at_original_highest_rarity() {
        let (_d, app) = open();
        let promo = card(&app, "Promo Jewel");
        let p = &promo["printings"][0];
        assert_eq!(p["rarity"], "Common");
        assert_eq!(p["original_rarity"], "Rare");
        assert_eq!(p["effective_rarity"], "Rare");
        assert_eq!(p["is_promo"], true);
        assert_eq!(promo["live"]["v1-mtgo"]["legal"], true, "{promo}");
        assert!(promo["live"]["v1-mtgo"]["reason"].as_str().unwrap().contains("promo_original_rarity"));
        assert_eq!(promo["live"]["v1-paper-eur"]["legal"], true);
        assert_eq!(promo["live"]["v2"]["legal"], true);

        let precon = card(&app, "Precon Crown");
        assert_eq!(precon["printings"][0]["rarity"], "Common");
        assert_eq!(precon["printings"][0]["original_rarity"], "Rare");
        assert_eq!(precon["printings"][0]["effective_rarity"], "Rare");
        assert_eq!(precon["live"]["v1-mtgo"]["legal"], true, "{precon}");
        assert!(precon["live"]["v1-mtgo"]["reason"].as_str().unwrap().contains("precon_original_rarity"));

        let relic = card(&app, "Promo Relic");
        assert_eq!(relic["live"]["v1-mtgo"]["legal"], true, "mythic tix .55<=1");
        assert_eq!(relic["live"]["v1-paper-eur"]["legal"], false, "mythic eur .45>.40");
        assert_eq!(relic["live"]["v2"]["legal"], false);
    }

    #[test]
    fn legacy_requirement_is_v1_only() {
        let (_d, app) = open();
        let unprinted = card(&app, "Unprinted Legend");
        assert_eq!(unprinted["legacy_legal"], false);
        assert_eq!(unprinted["live"]["v1-mtgo"]["legal"], false);
        assert_eq!(unprinted["live"]["v1-mtgo"]["reason"], "not_legacy_legal");
        assert_eq!(unprinted["live"]["v1-paper-eur"]["legal"], false);
        assert_eq!(unprinted["live"]["v1-mysql"]["legal"], false);
        assert_eq!(unprinted["live"]["v2"]["legal"], true);
        assert_eq!(unprinted["heirloom_legal"], true);
    }

    #[test]
    fn one_cheap_printing_any_and_all_logic() {
        let (_d, app) = open();
        let broker = card(&app, "Moonlit Broker");
        assert_eq!(broker["live"]["v1-mtgo"]["legal"], true);
        let ps = broker["printings"].as_array().unwrap();
        assert!(ps.iter().any(|p| p["set"] == "LEG" && p["v1"]["v1-mtgo"]["legal"] == true));
        assert!(ps.iter().any(|p| p["set"] == "MOD" && p["v1"]["v1-mtgo"]["legal"] == false));

        let (_d2, mut app2) = open();
        let payload = json!({
            "cards": [
                {"name": "Twin Print", "legacy_legal": true, "colors": ["R"], "printings": [
                    {"set": "LEG", "rarity": "Common", "usd": 0.20, "tix": 0.20, "eur": 0.20},
                    {"set": "MOD", "rarity": "Common", "usd": 0.20, "tix": 0.03, "eur": 0.20}
                ]},
                {"name": "All Expensive", "legacy_legal": true, "colors": ["U"], "printings": [
                    {"set": "LEG", "rarity": "Common", "usd": 0.50, "tix": 0.50, "eur": 0.50},
                    {"set": "MOD", "rarity": "Common", "usd": 0.60, "tix": 0.60, "eur": 0.60}
                ]}
            ]
        });
        app2.import_pricebook(&payload.to_string(), "unit:one-cheap").unwrap();
        let twin = card(&app2, "Twin Print");
        assert_eq!(twin["live"]["v1-mtgo"]["legal"], true, "any one cheap printing wins");
        assert!(twin["live"]["v1-mtgo"]["reason"].as_str().unwrap().contains("eligible_printing:MOD"));
        let expensive = card(&app2, "All Expensive");
        assert_eq!(expensive["live"]["v1-mtgo"]["legal"], false, "all printings must be checked");
    }

    #[test]
    fn monthly_refresh_freezes_v1_and_v2_tracks_lowest_seen() {
        let (_d, mut app) = open();
        let initial = app.legality("Moonlit Broker", Some("v1"), Some("v1-mtgo"), None).unwrap();
        assert_eq!(initial["month"], "2026-12");
        assert_eq!(initial["legal"], true, "{initial}");
        let initial_v2 = app.legality("Moonlit Broker", Some("v2"), None, None).unwrap();
        assert_eq!(initial_v2["legal"], true);

        let update = json!({
            "observed_at": "2027-01-10",
            "cards": [{
                "name": "Moonlit Broker", "legacy_legal": true, "colors": ["B"], "mana_cost": "{1}{B}", "type": "Creature — Human Rogue",
                "printings": [
                    {"set": "LEG", "collector_number": "109", "rarity": "Uncommon", "usd": 0.60, "tix": 0.35, "eur": 0.60},
                    {"set": "MOD", "collector_number": "059", "rarity": "Uncommon", "usd": 0.95, "tix": 0.80, "eur": 0.85}
                ]
            }]
        });
        let imported = app.import_pricebook(&update.to_string(), "unit:price-rise").unwrap();
        assert_eq!(imported["imported"], true);
        assert_eq!(imported["snapshot_unchanged_until_refresh"], true);

        let frozen = app.legality("Moonlit Broker", Some("v1"), Some("v1-mtgo"), Some("2026-12")).unwrap();
        assert_eq!(frozen["legal"], true, "{frozen}");
        assert_eq!(frozen["live"]["v1-mtgo"]["legal"], false, "live eval sees tix .35 > .10");
        let lowest = app.lowest_for(app.get_card("Moonlit Broker").unwrap().id).unwrap().unwrap();
        assert!((lowest.tix.unwrap() - 0.09).abs() < 1e-9, "{lowest:?}");
        assert!((lowest.usd.unwrap() - 0.19).abs() < 1e-9, "{lowest:?}");
        let frozen_v2 = app.legality("Moonlit Broker", Some("v2"), None, Some("2026-12")).unwrap();
        assert_eq!(frozen_v2["legal"], true);

        let refreshed = app.refresh(Some("2027-01"), Some("unit monthly")).unwrap();
        assert_eq!(refreshed["refreshed"], true);
        assert_eq!(refreshed["month"], "2027-01");
        let now = app.legality("Moonlit Broker", Some("v1"), Some("v1-mtgo"), Some("2027-01")).unwrap();
        assert_eq!(now["legal"], false, "{now}");
        assert!(now["reason"].as_str().unwrap().contains("tix=0.35>cap0.10"), "{now}");
        let old = app.legality("Moonlit Broker", Some("v1"), Some("v1-mtgo"), Some("2026-12")).unwrap();
        assert_eq!(old["legal"], true);
        let new_v2 = app.legality("Moonlit Broker", Some("v2"), None, Some("2027-01")).unwrap();
        assert_eq!(new_v2["legal"], true, "lowest seen stays .09");
        assert_eq!(app.current_month(), "2027-01");
        assert_eq!(app.updated().unwrap()["next_refresh"], "2027-02-01");

        let cheaper = json!({
            "observed_at": "2027-01-11",
            "cards": [{
                "name": "Moonlit Broker", "legacy_legal": true, "colors": ["B"],
                "printings": [
                    {"set": "LEG", "collector_number": "109", "rarity": "Uncommon", "usd": 0.01, "tix": 0.01, "eur": 0.01},
                    {"set": "MOD", "collector_number": "059", "rarity": "Uncommon", "usd": 0.95, "tix": 0.80, "eur": 0.85}
                ]
            }]
        });
        app.import_pricebook(&cheaper.to_string(), "unit:price-drop").unwrap();
        let lowest2 = app.lowest_for(app.get_card("Moonlit Broker").unwrap().id).unwrap().unwrap();
        assert!((lowest2.tix.unwrap() - 0.01).abs() < 1e-9);
        assert!((lowest2.usd.unwrap() - 0.01).abs() < 1e-9);
    }

    #[test]
    fn trend_low_high_and_history_table() {
        let (_d, app) = open();
        let t = app.trends(Some("Hollow Ember"), Some("usd")).unwrap();
        let usd = &t["currencies"]["usd"];
        assert_eq!(usd["low"], 0.02);
        assert_eq!(usd["high"], 0.04);
        assert_eq!(usd["latest"], 0.04);
        assert_eq!(usd["trend"], 0.03);
        assert_eq!(usd["observations"], 3);
        let tx = app.trends(Some("Hollow Ember"), Some("tix")).unwrap();
        assert!((tx["currencies"]["tix"]["trend"].as_f64().unwrap() - 0.0167).abs() < 1e-9);
        let led = app.trends(Some("Obsidian Ledger"), Some("usd")).unwrap();
        assert_eq!(led["currencies"]["usd"]["low"], 0.30);
        assert_eq!(led["currencies"]["usd"]["high"], 0.40);
        assert_eq!(led["currencies"]["usd"]["latest"], 0.30);
        assert!((led["currencies"]["usd"]["trend"].as_f64().unwrap() - 0.3467).abs() < 1e-9);
        let hist = app.history("Hollow Ember").unwrap();
        assert_eq!(hist["count"], 9);
        let table = app.prices_table(Some("usd"), Some("usd"), None).unwrap();
        assert_eq!(table["count"], 12);
        let first = &table["rows"][0];
        assert_eq!(first["name"], "Basic Isle");
        let all = app.trends(None, Some("usd")).unwrap();
        assert_eq!(all["count"], 12);
        let allc = app.trends(None, None).unwrap();
        assert_eq!(allc["count"], 36);
        let rows = table["rows"].as_array().unwrap();
        let hollow = rows.iter().find(|r| r["name"] == "Hollow Ember").unwrap();
        assert_eq!(hollow["lowest_seen_across_sets"]["usd"], 0.04);
        assert_eq!(hollow["price_stats"]["usd"]["trend"], 0.03);
    }

    #[test]
    fn deck_checker_v1_v2_and_errors() {
        let (_d, app) = open();
        let v1 = app.check_deck(fixture_deck(), Some("v1"), None, None).unwrap();
        assert_eq!(v1["legal"], true, "{v1}");
        assert_eq!(v1["v1_legal"], true);
        assert_eq!(v1["v2_legal"], false, "Sunlit Archive sideboard is v2 illegal");
        assert_eq!(v1["main_count"], 13);
        assert_eq!(v1["sideboard_count"], 1);
        assert_eq!(v1["total_cards"], 14);
        assert_eq!(v1["errors"].as_array().unwrap().len(), 0);

        let v2 = app.check_deck(fixture_deck(), Some("v2"), None, None).unwrap();
        assert_eq!(v2["legal"], false);
        let errs = v2["errors"].as_array().unwrap();
        assert_eq!(errs.len(), 1);
        assert!(errs[0].as_str().unwrap().contains("Sunlit Archive"));

        let both = app.check_deck(fixture_deck(), Some("both"), None, None).unwrap();
        assert_eq!(both["legal"], false);

        let unknown = app.check_deck("4 Not A Real Card\n", Some("v1"), None, None).unwrap();
        assert_eq!(unknown["legal"], false);
        assert!(unknown["errors"][0].as_str().unwrap().contains("unknown card"));
        assert_eq!(unknown["cards"][0]["known"], false);

        let illegal = app.check_deck("4 Verdant Pact\n", Some("v1"), None, None).unwrap();
        assert_eq!(illegal["legal"], false);
        assert!(illegal["errors"][0].as_str().unwrap().contains("tix=0.07>cap0.05"));
        let illegal_paper = app.check_deck("4 Verdant Pact\n", Some("v1"), Some("v1-paper-eur"), None).unwrap();
        assert_eq!(illegal_paper["legal"], false);
        assert!(illegal_paper["errors"][0].as_str().unwrap().contains("eur=0.16>cap0.15"));

        assert!(app.check_deck("not a deck line", None, None, None).is_err());
        assert!(app.check_deck("", None, None, None).is_err());
        let parsed = parse_decklist("# c\n4 Hollow Ember (LEG) 101\n2x Moonlit Broker\nSideboard\n1 Sunlit Archive\n").unwrap();
        assert_eq!(parsed[0], (4, "Hollow Ember".to_string(), "Deck".to_string()));
        assert_eq!(parsed[1], (2, "Moonlit Broker".to_string(), "Deck".to_string()));
        assert_eq!(parsed[2], (1, "Sunlit Archive".to_string(), "Sideboard".to_string()));
    }

    #[test]
    fn v2_per_card_flag_schema_and_lowest_price_import() {
        let (_d, mut app) = open();
        let legal = app.v2_cards(None, Some(true)).unwrap();
        assert_eq!(legal["count"], 8, "{legal}");
        let names: Vec<String> = legal["cards"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap().to_string()).collect();
        assert!(names.contains(&"Unprinted Legend".to_string()));
        assert!(names.contains(&"Hollow Ember".to_string()));
        assert!(!names.contains(&"Sunlit Archive".to_string()));
        let unprinted = app.v2_cards(Some("Unprinted"), Some(true)).unwrap();
        assert_eq!(unprinted["count"], 1);
        let schema = app.v2_schema().unwrap();
        assert_eq!(schema["heirloom_rule"], "usd<=0.5 and tix<=0.2");
        let cols = schema["tables"][0]["columns"].as_array().unwrap();
        assert!(cols.iter().any(|c| c == "heirloom_legal"));
        assert!(cols.iter().any(|c| c == "mana_cost"));
        let empty = app.v2_cards(Some("Titan"), Some(true)).unwrap();
        assert_eq!(empty["count"], 0, "Titan usd .95 > .5");

        let payload = json!({
            "observed_at": "2027-02-01",
            "cards": [{"name": "Fresh Cheap", "legacy_legal": false, "colors": ["G"], "printings": [
                {"set": "NEW", "collector_number": "1", "rarity": "Rare", "usd": 0.40, "tix": 0.10, "eur": 0.30}
            ]}]
        });
        app.import_pricebook(&payload.to_string(), "unit:fresh").unwrap();
        let fresh = card(&app, "Fresh Cheap");
        assert_eq!(fresh["heirloom_legal"], true);
        assert_eq!(fresh["live"]["v2"]["legal"], true);
        assert_eq!(fresh["live"]["v1-mtgo"]["legal"], false, "not legacy legal");

        let raised = json!({
            "observed_at": "2027-02-02",
            "cards": [{"name": "Fresh Cheap", "legacy_legal": false, "colors": ["G"], "printings": [
                {"set": "NEW", "collector_number": "1", "rarity": "Rare", "usd": 0.60, "tix": 0.10, "eur": 0.30}
            ]}]
        });
        app.import_pricebook(&raised.to_string(), "unit:fresh-rise").unwrap();
        let fresh2 = card(&app, "Fresh Cheap");
        assert_eq!(fresh2["lowest_seen_across_sets"]["usd"], 0.40);
        assert_eq!(fresh2["heirloom_legal"], true);
        assert_eq!(fresh2["live"]["v2"]["legal"], true);

        let pricey_payload = json!({
            "observed_at": "2027-02-03",
            "cards": [{"name": "Fresh Pricey", "legacy_legal": true, "colors": ["G"], "printings": [
                {"set": "NEW", "collector_number": "2", "rarity": "Rare", "usd": 0.60, "tix": 0.10, "eur": 0.30}
            ]}]
        });
        app.import_pricebook(&pricey_payload.to_string(), "unit:pricey").unwrap();
        let pricey = card(&app, "Fresh Pricey");
        assert_eq!(pricey["heirloom_legal"], false);
        assert_eq!(pricey["live"]["v2"]["legal"], false);
        let cheaper = json!({
            "observed_at": "2027-02-04",
            "cards": [{"name": "Fresh Pricey", "legacy_legal": true, "colors": ["G"], "printings": [
                {"set": "NEW", "collector_number": "2", "rarity": "Rare", "usd": 0.30, "tix": 0.10, "eur": 0.30}
            ]}]
        });
        app.import_pricebook(&cheaper.to_string(), "unit:pricey-drop").unwrap();
        let pricey2 = card(&app, "Fresh Pricey");
        assert_eq!(pricey2["lowest_seen_across_sets"]["usd"], 0.30);
        assert_eq!(pricey2["heirloom_legal"], true);
    }

    #[test]
    fn search_legal_list_and_policy_views() {
        let (_d, app) = open();
        let ember = app.v1_search("Ember", &[], &[], "Heirloom").unwrap();
        assert_eq!(ember.len(), 1);
        assert_eq!(ember[0]["name"], "Hollow Ember");
        let all = app.v1_search("", &[], &[], "Heirloom").unwrap();
        assert_eq!(all.len(), 9, "v1-mtgo legal count: {all:?}");
        let black_uncommon = app.v1_search("", &["B".to_string()], &["U".to_string()], "Heirloom").unwrap();
        let names: Vec<&str> = black_uncommon.iter().map(|r| r["name"].as_str().unwrap()).collect();
        assert!(names.contains(&"Moonlit Broker"));
        assert!(!names.contains(&"Obsidian Ledger"), "Obsidian is not v1-mtgo legal");
        assert!(!names.contains(&"Hollow Ember"));
        let legacy = app.v1_search("Legend", &[], &[], "Legacy").unwrap();
        assert!(legacy.is_empty(), "Unprinted Legend is not Legacy legal");
        let pd = app.v1_search("Unprinted", &[], &[], "Penny Dreadful").unwrap();
        assert_eq!(pd.len(), 1);

        let v2_ember = app.v2_search("Ember", "Heirloom").unwrap();
        assert_eq!(v2_ember.len(), 1);
        let v2_legend = app.v2_search("Legend", "Heirloom").unwrap();
        assert_eq!(v2_legend[0]["name"], "Unprinted Legend");
        assert!(app.v2_search("Titan", "Heirloom").unwrap().is_empty());
        assert_eq!(app.v2_search("Titan", "Legacy").unwrap().len(), 1);

        let list = app.legal_list(Some("v1"), Some("v1-mtgo"), Some("2026-12"), None).unwrap();
        assert_eq!(list["count"], 9, "{list}");
        assert_eq!(list["hash"].as_str().unwrap().len(), 64);
        let list2 = app.legal_list(Some("v1"), Some("v1-mtgo"), Some("2026-12"), None).unwrap();
        assert_eq!(list["hash"], list2["hash"]);
        let paper = app.legal_list(Some("v1"), Some("v1-paper-eur"), Some("2026-12"), None).unwrap();
        assert_eq!(paper["count"], 8, "{paper}");
        let v2 = app.legal_list(Some("v2"), None, Some("2026-12"), None).unwrap();
        assert_eq!(v2["count"], 8);
        let both = app.legal_list(Some("both"), Some("v1-mtgo"), Some("2026-12"), None).unwrap();
        assert_eq!(both["count"], 6, "{both}");
        let common = app.legal_list(Some("v1"), Some("v1-mtgo"), Some("2026-12"), Some("Common")).unwrap();
        assert_eq!(common["count"], 3, "Hollow Ember + promo/precon common printings: {common}");
        assert!(common["cards"].as_array().unwrap().iter().any(|c| c["name"] == "Hollow Ember"));
        let p = policy_json();
        assert_eq!(p["count"], 4);
        assert!(p["policies"].as_array().unwrap().iter().any(|x| x["id"] == "v1-mtgo" && x["caps"]["Common"] == 0.05));
        assert!(app.legality("Hollow Ember", Some("v1"), Some("nope"), None).is_err());
        assert!(app.legal_list(Some("v1"), Some("v1-mtgo"), Some("2026-99"), None).is_err());
        assert!(app.legality("Hollow Ember", Some("v1"), None, Some("2020-01")).is_err());
    }

    #[test]
    fn import_export_roundtrip_and_validation() {
        let (_d, app) = open();
        let exported = app.export_state().unwrap();
        assert_eq!(exported["port"], PORT_ID);
        assert_eq!(exported["cards"].as_array().unwrap().len(), 12);
        assert_eq!(exported["sets"].as_array().unwrap().len(), 5);
        assert_eq!(exported["history"].as_array().unwrap().len(), 54);
        assert_eq!(exported["snapshots"]["count"], 1);
        let raw = serde_json::to_string(&exported).unwrap();
        let (_d2, mut fresh) = open();
        let res = fresh.import_pricebook(&raw, "unit:export-roundtrip").unwrap();
        assert_eq!(res["imported"], true);
        assert_eq!(fresh.cards_list(None, None, None, None, None).unwrap()["count"], 12);
        assert_eq!(fresh.status_summary().unwrap()["printing_count"], 16);
        assert_eq!(fresh.status_summary().unwrap()["history_observations"], 54);
        let prov = std::fs::read_to_string(fresh.data_dir.join("provenance.jsonl")).unwrap();
        assert!(prov.contains("unit:export-roundtrip"));
        let imports: i64 = fresh.conn.query_row("SELECT COUNT(*) FROM imports", [], |r| r.get(0)).unwrap();
        assert!(imports >= 2);

        assert!(fresh.import_pricebook("{not json", "unit:bad").is_err());
        assert!(fresh.import_pricebook("{}", "unit:bad").is_err());
        let neg = json!({"cards":[{"name":"Bad","printings":[{"set":"LEG","rarity":"Common","usd":-1.0}]}]}).to_string();
        let err = fresh.import_pricebook(&neg, "unit:bad").unwrap_err().to_string();
        assert!(err.contains("bad_request"), "{err}");
        let missing_rarity = json!({"cards":[{"name":"Bad","printings":[{"set":"LEG"}]}]}).to_string();
        assert!(fresh.import_pricebook(&missing_rarity, "unit:bad").is_err());
        let bad_history = json!({"cards":[{"name":"Bad","printings":[{"set":"LEG","rarity":"Common","usd":0.1}]}],"history":[{"name":"Unknown","currency":"usd","price":0.1,"observed_at":"2026-01-01"}]}).to_string();
        assert!(fresh.import_pricebook(&bad_history, "unit:bad").is_err());
    }

    #[test]
    fn ui_pages_and_fixture_assets() {
        let (_d, mut app) = open();
        let q = HashMap::new();
        let (status, html) = app.render_page("/v1", &q, "cardSearch=Ember&format=Heirloom").unwrap();
        assert_eq!(status, 200);
        assert!(html.contains("id=\"frmSearch\""));
        assert!(html.contains("id=\"cardTable\""));
        assert!(html.contains("Hollow Ember"));
        assert!(html.contains("/static/app.css"));

        let (_, names_html) = app.render_page("/v1", &q, "cardSearch=&showOnlyNames=1").unwrap();
        assert!(names_html.contains("<table id=\"cardTable\"><tbody>"));
        assert!(names_html.contains("Moonlit Broker"));
        assert!(!names_html.contains("<thead>"));

        let (_, filtered) = app.render_page("/v1", &q, "cardSearch=&color[]=B&rarity[]=U").unwrap();
        assert!(filtered.contains("Moonlit Broker"));
        assert!(!filtered.contains("Obsidian Ledger"), "v1 Heirloom search filters to legal cards");
        assert!(!filtered.contains("Hollow Ember"));

        let mut search_q = HashMap::new();
        search_q.insert("q".to_string(), "Ember".to_string());
        search_q.insert("select".to_string(), "Heirloom".to_string());
        let (s2, v2html) = app.render_page("/v2", &q, "").unwrap();
        assert_eq!(s2, 200);
        assert!(v2html.contains("name=\"select\""));
        assert!(v2html.contains("Heirloom"));
        let (s3, srch) = app.render_page("/search", &search_q, "q=Ember&select=Heirloom").unwrap();
        assert_eq!(s3, 200);
        assert!(srch.contains("Search results for"));
        assert!(srch.contains("Hollow Ember"));

        let (_, user) = app.render_page("/user/Guest", &q, "").unwrap();
        assert!(user.contains("User: Guest"));
        let (_, hub) = app.render_page("/", &q, "").unwrap();
        assert!(hub.contains("Heirloom v1 + v2 Parity Port"));
        assert!(hub.contains("/v1"));
        assert!(hub.contains("/v2"));
        let (_, heirloom) = app.render_page("/heirloom", &q, "").unwrap();
        assert!(heirloom.contains("legal-list"));
        assert!(heirloom.contains("Month <code>2026-12</code>"));

        let mut check_q = HashMap::new();
        check_q.insert("deck".to_string(), fixture_deck().to_string());
        check_q.insert("mode".to_string(), "v1".to_string());
        let (_, check_html) = app.render_page("/check", &check_q, "").unwrap();
        assert!(check_html.contains("LEGAL"));
        assert!(check_html.contains("Hollow Ember"));
        check_q.insert("mode".to_string(), "v2".to_string());
        let (_, check_v2) = app.render_page("/check", &check_q, "").unwrap();
        assert!(check_v2.contains("ILLEGAL"));
        assert!(check_v2.contains("Sunlit Archive"));

        let (_, prices) = app.render_page("/prices", &q, "").unwrap();
        assert!(prices.contains("price-table"));
        assert!(prices.contains("Hollow Ember"));
        let mut trend_q = HashMap::new();
        trend_q.insert("card".to_string(), "Hollow Ember".to_string());
        let (_, trends) = app.render_page("/trends", &trend_q, "").unwrap();
        assert!(trends.contains("0.0300") || trends.contains("0.03"), "{trends}");
        let mut hist_q = HashMap::new();
        hist_q.insert("card".to_string(), "Hollow Ember".to_string());
        let (_, history) = app.render_page("/history", &hist_q, "").unwrap();
        assert!(history.contains("2026-12-01"));
        let (_, cardpage) = app.render_page("/card/Hollow Ember", &q, "").unwrap();
        assert!(cardpage.contains("Printings and per-set prices"));
        assert!(cardpage.contains("Price history"));
        let (_, sets) = app.render_page("/sets", &q, "").unwrap();
        assert!(sets.contains("Legacy Core (synthetic)"));
        let (_, admin) = app.render_page("/admin", &q, "").unwrap();
        assert!(admin.contains("Monthly refresh"));
        assert!(admin.contains("No scraping"));
        let (s404, page404) = app.render_page("/nope", &q, "").unwrap();
        assert_eq!(s404, 404);
        assert!(page404.contains("404"));
        let (s404b, _) = app.render_page("/card/Not A Card", &q, "").unwrap();
        assert_eq!(s404b, 404);
    }

    #[test]
    fn v2_light_shell_and_search_states_match_observed_original() {
        let (_d, mut app) = open();
        let q = HashMap::new();
        let (status, home) = app.render_page("/v2", &q, "").unwrap();
        assert_eq!(status, 200);
        assert!(home.contains("<title>Index</title>"), "{home}");
        assert!(home.contains("<body class=\"v2-page\">"));
        assert!(home.contains("class=\"navbar v2-navbar\""));
        assert!(home.contains("id=\"select\" name=\"select\""));
        assert!(home.contains("<option value=\"Heirloom\">Heirloom</option>"));
        assert!(home.contains("id=\"q\" name=\"q\" required size=\"20\" type=\"text\""));
        assert!(home.contains("action=\"/search\""));
        assert!(!home.contains("Search results for"));
        assert!(!home.contains("Last update:"));

        let (_, no_q) = app.render_page("/search", &q, "select=Heirloom").unwrap();
        assert!(no_q.contains("<title>Index</title>"));
        assert!(!no_q.contains("Search results for"));

        let mut sq = HashMap::new();
        sq.insert("q".to_string(), "Ember".to_string());
        sq.insert("select".to_string(), "Heirloom".to_string());
        let (_, results) = app.render_page("/search", &sq, "q=Ember&select=Heirloom").unwrap();
        assert!(results.contains("<title>Index</title>"));
        assert!(results.contains("<h1>Search results for &quot;Ember&quot;:</h1>"), "{results}");
        assert!(results.contains("<th scope=\"col\">NAME</th><th scope=\"col\">COST</th><th scope=\"col\">USD</th><th scope=\"col\">TIX</th>"));
        assert!(results.contains("<tr><td>Hollow Ember</td><td>{R}</td><td>0.04</td><td>0.02</td></tr>"), "{results}");
        assert!(!results.contains("<footer"));
        assert!(results.contains("<option selected=\"selected\" value=\"Heirloom\">Heirloom</option>"));

        let mut miss = HashMap::new();
        miss.insert("q".to_string(), "zzzz".to_string());
        miss.insert("select".to_string(), "Heirloom".to_string());
        let (_, empty) = app.render_page("/search", &miss, "q=zzzz&select=Heirloom").unwrap();
        assert!(empty.contains("<h1>Search results for &quot;zzzz&quot;:</h1>"));
        assert!(empty.contains("<p>No Items</p>"));
        assert!(!empty.contains("<table"));

        let mut sunlit = HashMap::new();
        sunlit.insert("q".to_string(), "Sunlit".to_string());
        let (_, other_format) = app.render_page("/search", &sunlit, "q=Sunlit").unwrap();
        assert!(other_format.contains("Sunlit Archive"));
        sunlit.insert("select".to_string(), "Heirloom".to_string());
        let (_, heirloom_only) = app.render_page("/search", &sunlit, "q=Sunlit&select=Heirloom").unwrap();
        assert!(heirloom_only.contains("<p>No Items</p>"));
        assert!(!heirloom_only.contains("Sunlit Archive"));

        let (_, user) = app.render_page("/user/Guest", &q, "").unwrap();
        assert!(user.contains("<title>Heirloom</title>"));
        assert!(user.contains("<h1>User: Guest</h1>"));
        assert!(user.contains("class=\"v2-page\""));

        let (s404, page404) = app.render_page("/nope", &q, "").unwrap();
        assert_eq!(s404, 404);
        assert!(page404.contains("<title>Flasky - Page Not Found</title>"));
        assert!(page404.contains("<h1>Not Found</h1>"));
        assert!(page404.contains("404"));
    }

    #[test]
    fn fixture_hashes_and_provenance_file() {
        let (dir, app) = open();
        let hashes = fixture_hashes();
        assert_eq!(hashes.len(), 3);
        assert_eq!(hashes[0].0, "fixtures/pricebook.json");
        assert_eq!(hashes[0].1.len(), 64);
        let prov = std::fs::read_to_string(dir.path().join("provenance.jsonl")).unwrap();
        assert!(prov.contains(&hashes[0].1));
        assert!(prov.contains("embedded:fixtures/pricebook.json"));
        let imported: i64 = app.conn.query_row("SELECT COUNT(*) FROM imports", [], |r| r.get(0)).unwrap();
        assert_eq!(imported, 1);
        assert!(app.status_summary().unwrap()["fixture_hash"].as_str().unwrap().len() == 64);
        assert_eq!(app.current_month(), "2026-12");
    }
}

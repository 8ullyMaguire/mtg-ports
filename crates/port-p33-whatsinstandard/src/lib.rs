//! P33 — clean-room `whatsinstandard` rotation calendar + API v6 parity port.
//!
//! Pure domain logic lives here: date parsing/comparison, snapshot validation,
//! upstream API v6 generation, rotation rounds/filters, ban filtering and the
//! derived rotation report. No network, no upstream JS runtime.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;

pub const PORT_ID: &str = "p33-whatsinstandard";
pub const API_SCHEMA_URL: &str = "https://whatsinstandard.com/api/v6/schema.json";
pub const ATTRIBUTION: &str = "Clean-room port of glacials/whatsinstandard (MIT) using committed attributed snapshots; Standard rotation facts are Wizards of the Coast public game facts.";
pub const MIGRATION_SQL: &str = include_str!("../migrations/0001_init.sql");
pub const FIXTURE_INTERNAL: &str = include_str!("../fixtures/internal.json");
pub const FIXTURE_STANDARD: &str = include_str!("../fixtures/standard.expected.json");
pub const FIXTURE_SCHEMA: &str = include_str!("../fixtures/schema.json");

// ---------------------------------------------------------------------------
// Dates
// ---------------------------------------------------------------------------

pub const DAY_MS: i64 = 86_400_000;

fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Days since 1970-01-01 (Howard Hinnant's civil calendar algorithm).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = ((month as i64) + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

/// Parse the upstream timezone-less ISO 8601 timestamp
/// (`YYYY-MM-DDTHH:MM:SS.mmm`, or a bare `YYYY-MM-DD`) as UTC milliseconds.
pub fn parse_iso_ms(input: &str) -> Option<i64> {
    let s = input.trim();
    let (date_part, time_part) = match s.split_once('T') {
        Some((d, t)) => (d, Some(t)),
        None => (s, None),
    };
    let mut dp = date_part.split('-');
    let year: i64 = dp.next()?.parse().ok()?;
    let month: u32 = dp.next()?.parse().ok()?;
    let day: u32 = dp.next()?.parse().ok()?;
    if dp.next().is_some() || date_part.len() != 10 || !(1..=12).contains(&month) {
        return None;
    }
    if day < 1 || day > days_in_month(year, month) {
        return None;
    }
    let (mut hour, mut minute, mut second, mut millis) = (0i64, 0i64, 0i64, 0i64);
    if let Some(t) = time_part {
        let t = t.trim_end_matches('Z');
        let mut tp = t.split(':');
        hour = tp.next()?.parse().ok()?;
        minute = tp.next()?.parse().ok()?;
        let sec_part = tp.next()?;
        if tp.next().is_some() {
            return None;
        }
        let (sec, frac) = match sec_part.split_once('.') {
            Some((a, b)) => (a, b),
            None => (sec_part, ""),
        };
        second = sec.parse().ok()?;
        if !frac.is_empty() {
            if frac.len() > 3 || !frac.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            let mut padded = frac.to_string();
            while padded.len() < 3 {
                padded.push('0');
            }
            millis = padded.parse().ok()?;
        }
        if hour > 23 || minute > 59 || second > 59 {
            return None;
        }
    }
    let days = days_from_civil(year, month, day);
    Some(days * DAY_MS + hour * 3_600_000 + minute * 60_000 + second * 1000 + millis)
}

fn month_from_name(name: &str) -> Option<u32> {
    let lower = name.to_ascii_lowercase();
    let months = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    months
        .iter()
        .position(|m| *m == lower)
        .map(|i| i as u32 + 1)
}

/// Parse an upstream rough date: `"Q1 2029"`, `"September 2026"`, or a bare ISO date.
pub fn parse_rough_ms(rough: &str) -> Option<i64> {
    let r = rough.trim();
    let parts: Vec<&str> = r.split_whitespace().collect();
    if parts.len() == 2 {
        let year: i64 = parts[1].parse().ok()?;
        if parts[0].len() == 2 && parts[0].starts_with('Q') {
            let q: u32 = parts[0][1..].parse().ok()?;
            if !(1..=4).contains(&q) {
                return None;
            }
            let month = (q - 1) * 3 + 1;
            return Some(days_from_civil(year, month, 15) * DAY_MS);
        }
        if let Some(month) = month_from_name(parts[0]) {
            return Some(days_from_civil(year, month, 1) * DAY_MS);
        }
        return None;
    }
    parse_iso_ms(r)
}

fn weekday_name(days: i64) -> &'static str {
    // 1970-01-01 was a Thursday.
    let idx = (days + 4).rem_euclid(7) as usize;
    ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"][idx]
}

fn month_name(month: u32) -> &'static str {
    [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ]
    .get((month.saturating_sub(1)) as usize)
    .copied()
    .unwrap_or("")
}

pub fn is_midnight_iso(value: &str) -> bool {
    value.len() == 23 && value.ends_with("T00:00:00.000") && parse_iso_ms(value).is_some()
}

// ---------------------------------------------------------------------------
// BiDate (upstream rough + optional exact date)
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct BiDate {
    pub exact: Option<String>,
    pub rough: String,
}

impl BiDate {
    pub fn is_exact(&self) -> bool {
        self.exact.is_some()
    }

    /// Upstream `BiDate.hasPassed`: unknown exact date means "has not passed".
    pub fn has_passed(&self, now_ms: i64) -> bool {
        match &self.exact {
            Some(exact) => parse_iso_ms(exact)
                .map(|ms| ms <= now_ms)
                .unwrap_or(false),
            None => false,
        }
    }

    /// Best-guess timestamp for ordering: exact date if present, otherwise rough.
    pub fn to_date_ms(&self) -> i64 {
        self.exact
            .as_deref()
            .and_then(parse_iso_ms)
            .or_else(|| parse_rough_ms(&self.rough))
            .unwrap_or(i64::MAX)
    }

    /// Upstream `BiDate.humanize` shape: long weekday/date for exact dates,
    /// early/late year for quarters, otherwise the rough string.
    pub fn humanize(&self) -> String {
        if let Some(exact) = &self.exact {
            if let Some(ms) = parse_iso_ms(exact) {
                let days = ms.div_euclid(DAY_MS);
                let (y, m, d) = civil_from_days(days);
                return format!(
                    "{}, {} {}, {}",
                    weekday_name(days),
                    month_name(m),
                    d,
                    y
                );
            }
            return exact.clone();
        }
        let parts: Vec<&str> = self.rough.split_whitespace().collect();
        if parts.len() == 2 && parts[0].len() == 2 && parts[0].starts_with('Q') {
            match parts[0] {
                "Q1" | "Q2" => return format!("early {}", parts[1]),
                "Q3" | "Q4" => return format!("late {}", parts[1]),
                _ => {}
            }
        }
        self.rough.clone()
    }

    pub fn relative_to(&self, now_ms: i64) -> String {
        let target = match &self.exact {
            Some(exact) => match parse_iso_ms(exact) {
                Some(ms) => ms,
                None => return self.rough.clone(),
            },
            None => match parse_rough_ms(&self.rough) {
                Some(ms) => ms,
                None => return self.rough.clone(),
            },
        };
        let diff = target - now_ms;
        if diff == 0 {
            return "now".to_string();
        }
        let abs = diff.abs();
        let (amount, unit) = if abs < 60_000 {
            (1000i64, "second")
        } else if abs < 3_600_000 {
            (60_000, "minute")
        } else if abs < DAY_MS {
            (3_600_000, "hour")
        } else if abs < 7 * DAY_MS {
            (DAY_MS, "day")
        } else if abs < 30 * DAY_MS {
            (7 * DAY_MS, "week")
        } else if abs < 365 * DAY_MS {
            (30 * DAY_MS, "month")
        } else {
            (365 * DAY_MS, "year")
        };
        let n = if unit == "month" || unit == "year" {
            ((abs + amount / 2) / amount).max(1)
        } else {
            (abs / amount).max(1)
        };
        let plural = if n == 1 { "" } else { "s" };
        if diff > 0 {
            format!("in {n} {unit}{plural}")
        } else {
            format!("{n} {unit}{plural} ago")
        }
    }
}

// ---------------------------------------------------------------------------
// API v6 model (field order matches upstream generated JSON)
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    pub common: String,
    pub uncommon: String,
    pub rare: String,
    #[serde(rename = "mythicRare")]
    pub mythic_rare: String,
}

impl Symbol {
    pub fn for_code(code: Option<&str>) -> Self {
        let code = code.unwrap_or("null");
        let base = "http://gatherer.wizards.com/Handlers/Image.ashx?type=symbol&size=large";
        Symbol {
            common: format!("{base}&rarity=C&set={code}"),
            uncommon: format!("{base}&rarity=U&set={code}"),
            rare: format!("{base}&rarity=R&set={code}"),
            mythic_rare: format!("{base}&rarity=M&set={code}"),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct V6Set {
    pub name: Option<String>,
    pub codename: Option<String>,
    pub code: Option<String>,
    pub symbol: Symbol,
    #[serde(rename = "enterDate")]
    pub enter_date: BiDate,
    #[serde(rename = "exitDate")]
    pub exit_date: BiDate,
}

impl V6Set {
    pub fn has_entered(&self, now_ms: i64) -> bool {
        self.enter_date.has_passed(now_ms)
    }

    pub fn is_dropped(&self, now_ms: i64) -> bool {
        self.exit_date.has_passed(now_ms)
    }

    pub fn is_standard(&self, now_ms: i64) -> bool {
        self.has_entered(now_ms) && !self.is_dropped(now_ms)
    }

    pub fn internal_id(&self) -> String {
        self.code
            .clone()
            .or_else(|| self.name.as_ref().map(|n| n.replace(' ', "-")))
            .or_else(|| self.codename.as_ref().map(|n| n.replace(' ', "-")))
            .unwrap_or_else(|| "set".to_string())
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct V6Ban {
    #[serde(rename = "cardName")]
    pub card_name: String,
    #[serde(rename = "cardImageUrl")]
    pub card_image_url: String,
    #[serde(rename = "setCode")]
    pub set_code: String,
    pub reason: String,
    #[serde(rename = "announcementUrl")]
    pub announcement_url: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct V6Standard {
    #[serde(rename = "$schema")]
    pub schema: String,
    pub deprecated: bool,
    pub sets: Vec<V6Set>,
    pub bans: Vec<V6Ban>,
}

// ---------------------------------------------------------------------------
// Internal snapshot model (upstream web/api/internal.json shape)
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SetRecord {
    pub name: Option<String>,
    pub codename: Option<String>,
    pub code: Option<String>,
    pub enter_date: Option<String>,
    pub rough_enter_date: String,
    pub exit_date: Option<String>,
    pub rough_exit_date: String,
}

impl SetRecord {
    pub fn to_v6(&self) -> V6Set {
        V6Set {
            name: self.name.clone(),
            codename: self.codename.clone(),
            code: self.code.clone(),
            symbol: Symbol::for_code(self.code.as_deref()),
            enter_date: BiDate {
                exact: self.enter_date.clone(),
                rough: self.rough_enter_date.clone(),
            },
            exit_date: BiDate {
                exact: self.exit_date.clone(),
                rough: self.rough_exit_date.clone(),
            },
        }
    }

    fn from_v6(set: V6Set) -> SetRecord {
        SetRecord {
            name: set.name,
            codename: set.codename,
            code: set.code,
            enter_date: set.enter_date.exact,
            rough_enter_date: set.enter_date.rough,
            exit_date: set.exit_date.exact,
            rough_exit_date: set.exit_date.rough,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct BanRecord {
    pub card_name: String,
    pub card_image_url: String,
    pub set_code: String,
    pub reason: String,
    pub announcement_url: String,
}

impl BanRecord {
    pub fn to_v6(&self) -> V6Ban {
        V6Ban {
            card_name: self.card_name.clone(),
            card_image_url: self.card_image_url.clone(),
            set_code: self.set_code.clone(),
            reason: self.reason.clone(),
            announcement_url: self.announcement_url.clone(),
        }
    }

    fn from_v6(ban: V6Ban) -> BanRecord {
        BanRecord {
            card_name: ban.card_name,
            card_image_url: ban.card_image_url,
            set_code: ban.set_code,
            reason: ban.reason,
            announcement_url: ban.announcement_url,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct InternalSnapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Value>,
    pub sets: Vec<SetRecord>,
    pub bans: Vec<BanRecord>,
}

impl InternalSnapshot {
    pub fn api_v6(&self) -> V6Standard {
        V6Standard {
            schema: API_SCHEMA_URL.to_string(),
            deprecated: false,
            sets: self.sets.iter().map(SetRecord::to_v6).collect(),
            bans: self.bans.iter().map(BanRecord::to_v6).collect(),
        }
    }

    pub fn api_v6_string(&self) -> String {
        let mut text = serde_json::to_string_pretty(&self.api_v6())
            .unwrap_or_else(|_| "{}".to_string());
        text.push('\n');
        text
    }

    pub fn embedded() -> Result<InternalSnapshot, String> {
        let snap: InternalSnapshot =
            serde_json::from_str(FIXTURE_INTERNAL).map_err(|e| format!("embedded fixture: {e}"))?;
        validate_snapshot(&snap)?;
        Ok(snap)
    }
}

fn is_three_char_code(code: &str) -> bool {
    code.len() == 3
        && code
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

pub fn validate_snapshot(snapshot: &InternalSnapshot) -> Result<(), String> {
    if snapshot.sets.is_empty() {
        return Err("snapshot must contain at least one set".to_string());
    }
    let mut codes: HashSet<&str> = HashSet::new();
    for (i, set) in snapshot.sets.iter().enumerate() {
        if set.name.is_none() && set.codename.is_none() && set.code.is_none() {
            return Err(format!("set[{i}] must have name, codename or code"));
        }
        if let Some(code) = &set.code {
            if !is_three_char_code(code) {
                return Err(format!("set[{i}] code must match [A-Z0-9]{{3}}: {code}"));
            }
            if !codes.insert(code.as_str()) {
                return Err(format!("duplicate set code {code}"));
            }
        }
        if set.rough_enter_date.trim().is_empty() {
            return Err(format!("set[{i}] missing rough_enter_date"));
        }
        if set.rough_exit_date.trim().is_empty() {
            return Err(format!("set[{i}] missing rough_exit_date"));
        }
        if parse_rough_ms(&set.rough_exit_date).is_none() {
            return Err(format!(
                "set[{i}] rough_exit_date must be a quarter or month: {}",
                set.rough_exit_date
            ));
        }
        if let Some(enter) = &set.enter_date {
            if !is_midnight_iso(enter) {
                return Err(format!("set[{i}] enter_date must be midnight ISO 8601: {enter}"));
            }
        }
        if let Some(exit) = &set.exit_date {
            if !is_midnight_iso(exit) {
                return Err(format!("set[{i}] exit_date must be midnight ISO 8601: {exit}"));
            }
        }
        if let (Some(enter), Some(exit)) = (&set.enter_date, &set.exit_date) {
            let (Some(e), Some(x)) = (parse_iso_ms(enter), parse_iso_ms(exit)) else {
                return Err(format!("set[{i}] has unparseable dates"));
            };
            if e >= x {
                return Err(format!("set[{i}] enter_date must precede exit_date"));
            }
        }
    }
    for (i, ban) in snapshot.bans.iter().enumerate() {
        if ban.card_name.trim().is_empty() {
            return Err(format!("ban[{i}] missing card_name"));
        }
        if !ban.card_image_url.starts_with("https://") {
            return Err(format!("ban[{i}] card_image_url must use https"));
        }
        if !codes.contains(ban.set_code.as_str()) {
            return Err(format!(
                "ban[{i}] set_code {} is not in sets",
                ban.set_code
            ));
        }
        if !ban.reason.starts_with("Banned for") && !ban.reason.starts_with("Banned to") {
            return Err(format!(
                "ban[{i}] reason must start with 'Banned for' or 'Banned to'"
            ));
        }
        if !ban.announcement_url.starts_with("https://magic.wizards.com") {
            return Err(format!(
                "ban[{i}] announcement_url must be an official Wizards link"
            ));
        }
    }
    Ok(())
}

/// Parse either the upstream internal.json shape or an API v6 `standard.json`.
pub fn parse_snapshot_json(raw: &str) -> Result<InternalSnapshot, String> {
    let value: Value =
        serde_json::from_str(raw).map_err(|e| format!("invalid JSON snapshot: {e}"))?;
    let object = value
        .as_object()
        .ok_or_else(|| "snapshot must be a JSON object".to_string())?;
    if !object.contains_key("sets") || !object.contains_key("bans") {
        return Err("snapshot must contain sets and bans arrays".to_string());
    }
    let looks_v6 = object.contains_key("$schema")
        || object.contains_key("deprecated")
        || object
            .get("sets")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .map(|s| s.get("enterDate").is_some())
            .unwrap_or(false);
    let snapshot = if looks_v6 {
        let doc: V6Standard = serde_json::from_value(value)
            .map_err(|e| format!("invalid API v6 snapshot: {e}"))?;
        InternalSnapshot {
            meta: None,
            sets: doc.sets.into_iter().map(SetRecord::from_v6).collect(),
            bans: doc.bans.into_iter().map(BanRecord::from_v6).collect(),
        }
    } else {
        serde_json::from_value(value)
            .map_err(|e| format!("invalid internal snapshot: {e}"))?
    };
    validate_snapshot(&snapshot)?;
    Ok(snapshot)
}

// ---------------------------------------------------------------------------
// Rotation rounds + filtering (upstream Round.js / CardSet.js)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Round {
    pub exit_date: BiDate,
    pub sets: Vec<V6Set>,
    pub internal_id: String,
}

impl Round {
    pub fn is_dropped(&self, now_ms: i64) -> bool {
        self.exit_date.has_passed(now_ms)
    }

    pub fn is_fully_released(&self, now_ms: i64) -> bool {
        self.sets.iter().all(|set| set.has_entered(now_ms))
    }

    pub fn exit_ms(&self) -> i64 {
        self.exit_date.to_date_ms()
    }

    pub fn to_json(&self, now_ms: i64) -> Value {
        json!({
            "internalId": self.internal_id,
            "exitDate": &self.exit_date,
            "humanizedExitDate": self.exit_date.humanize(),
            "relativeExitDate": self.exit_date.relative_to(now_ms),
            "isDropped": self.is_dropped(now_ms),
            "isFullyReleased": self.is_fully_released(now_ms),
            "sets": &self.sets
        })
    }
}

/// Group sets into rounds by `exitDate.rough`, preserving set order within each
/// round and ordering rounds chronologically (not alphabetically).
pub fn roundify(sets: &[V6Set]) -> Vec<Round> {
    let mut groups: Vec<(String, Vec<V6Set>)> = Vec::new();
    for set in sets {
        let key = set.exit_date.rough.clone();
        if let Some((_, group)) = groups.iter_mut().find(|(k, _)| *k == key) {
            group.push(set.clone());
        } else {
            groups.push((key, vec![set.clone()]));
        }
    }
    let mut rounds: Vec<Round> = groups
        .into_iter()
        .map(|(_, group)| {
            let exit_date = group[0].exit_date.clone();
            let internal_id = group[0].internal_id();
            Round {
                exit_date,
                sets: group,
                internal_id,
            }
        })
        .collect();
    rounds.sort_by_key(|round| round.exit_ms());
    rounds
}

pub fn dropped_rounds(rounds: &[Round], now_ms: i64) -> Vec<Round> {
    rounds
        .iter()
        .filter(|round| round.is_dropped(now_ms))
        .cloned()
        .collect()
}

pub fn undropped_rounds(rounds: &[Round], now_ms: i64) -> Vec<Round> {
    rounds
        .iter()
        .filter(|round| !round.is_dropped(now_ms))
        .cloned()
        .collect()
}

/// Upstream `Round.relevant`: drop dropped rounds, then keep fully released
/// rounds plus the first two unreleased rounds.
pub fn relevant_rounds(rounds: &[Round], now_ms: i64) -> Vec<Round> {
    let mut unreleased_rounds = 0usize;
    let mut out = Vec::new();
    for round in rounds {
        if round.is_dropped(now_ms) {
            continue;
        }
        if round.is_fully_released(now_ms) {
            out.push(round.clone());
        } else {
            unreleased_rounds += 1;
            if unreleased_rounds <= 2 {
                out.push(round.clone());
            }
        }
    }
    out
}

pub fn standard_sets(sets: &[V6Set], now_ms: i64) -> Vec<V6Set> {
    sets.iter()
        .filter(|set| set.is_standard(now_ms))
        .cloned()
        .collect()
}

pub fn dropped_sets(sets: &[V6Set], now_ms: i64) -> Vec<V6Set> {
    sets.iter()
        .filter(|set| set.is_dropped(now_ms))
        .cloned()
        .collect()
}

pub fn unreleased_sets(sets: &[V6Set], now_ms: i64) -> Vec<V6Set> {
    sets.iter()
        .filter(|set| !set.has_entered(now_ms))
        .cloned()
        .collect()
}

pub fn undropped_sets(sets: &[V6Set], now_ms: i64) -> Vec<V6Set> {
    sets.iter()
        .filter(|set| !set.is_dropped(now_ms))
        .cloned()
        .collect()
}

/// Bans whose `setCode` is among the given sets (upstream `bansFor`).
pub fn bans_for_sets<'a>(sets: &[V6Set], bans: &'a [V6Ban]) -> Vec<&'a V6Ban> {
    let codes: HashSet<&str> = sets.iter().filter_map(|set| set.code.as_deref()).collect();
    bans.iter()
        .filter(|ban| codes.contains(ban.set_code.as_str()))
        .collect()
}

/// When the next set entering Standard has a known exact release date, the
/// earliest undropped round is the one that rotates out on that date. Fill in
/// its exact exit date so the UI can show the timestamped rotation date (the
/// rough quarter still remains on the round).
pub fn infer_next_rotation_exact(rounds: &mut [Round], sets: &[V6Set], now_ms: i64) {
    let next_enter = sets
        .iter()
        .filter_map(|set| set.enter_date.exact.as_deref())
        .filter_map(parse_iso_ms)
        .filter(|ms| *ms > now_ms)
        .min();
    let Some(next_enter) = next_enter else {
        return;
    };
    let Some(first) = rounds.first_mut() else {
        return;
    };
    if first.is_dropped(now_ms) || first.exit_date.exact.is_some() {
        return;
    }
    if first.exit_ms() <= next_enter {
        first.exit_date.exact = Some(iso_from_ms(next_enter));
    }
}

/// Derived report consumed by the UI and `/api/rotation`.
pub fn rotation_report(snapshot: &InternalSnapshot, now_ms: i64) -> Value {
    let api = snapshot.api_v6();
    let sets = &api.sets;
    let bans = &api.bans;
    let rounds = roundify(sets);
    let mut relevant = relevant_rounds(&rounds, now_ms);
    infer_next_rotation_exact(&mut relevant, sets, now_ms);
    let dropped = dropped_rounds(&rounds, now_ms);
    let standard = standard_sets(sets, now_ms);
    let unreleased = unreleased_sets(sets, now_ms);
    let dropped_set_list = dropped_sets(sets, now_ms);
    let undropped = undropped_sets(sets, now_ms);
    let current_bans: Vec<&V6Ban> = bans_for_sets(&undropped, bans);
    let standard_bans: Vec<&V6Ban> = bans_for_sets(&standard, bans);
    json!({
        "now": now_ms,
        "nowIso": iso_from_ms(now_ms),
        "sets": {
            "standard": &standard,
            "unreleased": &unreleased,
            "dropped": &dropped_set_list
        },
        "rounds": relevant.iter().map(|r| r.to_json(now_ms)).collect::<Vec<_>>(),
        "recentlyDropped": dropped.last().map(|r| r.to_json(now_ms)),
        "bans": current_bans,
        "standardBans": standard_bans,
        "counts": {
            "sets_total": sets.len(),
            "bans_total": bans.len(),
            "standard": standard.len(),
            "unreleased": unreleased.len(),
            "dropped": dropped_set_list.len(),
            "rounds_relevant": relevant.len(),
            "rounds_dropped": dropped.len(),
            "bans_current": current_bans.len()
        }
    })
}

pub fn iso_from_ms(ms: i64) -> String {
    let days = ms.div_euclid(DAY_MS);
    let rem = ms.rem_euclid(DAY_MS);
    let (y, m, d) = civil_from_days(days);
    let hour = rem / 3_600_000;
    let minute = (rem % 3_600_000) / 60_000;
    let second = (rem % 60_000) / 1000;
    let millis = rem % 1000;
    format!("{y:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}")
}

pub fn fixture_hashes() -> Vec<(&'static str, String, usize)> {
    vec![
        (
            "fixtures/internal.json",
            port_core::sha256_hex(FIXTURE_INTERNAL.as_bytes()),
            FIXTURE_INTERNAL.len(),
        ),
        (
            "fixtures/standard.expected.json",
            port_core::sha256_hex(FIXTURE_STANDARD.as_bytes()),
            FIXTURE_STANDARD.len(),
        ),
        (
            "fixtures/schema.json",
            port_core::sha256_hex(FIXTURE_SCHEMA.as_bytes()),
            FIXTURE_SCHEMA.len(),
        ),
    ]
}

#[cfg(test)]
mod tests;

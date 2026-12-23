//! Pure collection parsing, corpus validation and reverse-search scoring.
//!
//! Clean-room behavior port of deckscraper's user-visible reverse deck search:
//! collection CSV shapes in, ownership/missing/cost/commander filters, grouped
//! output, `_average` and `_cube` output shapes. No scraping and no upstream code.

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub const CORPUS_SCHEMA: &str = "port-p18-deckscraper.corpus.v1";
pub const ATTRIBUTION: &str = "Clean-room reverse deck/cube search over locally supplied or embedded permitted corpora; never scrapes EDHREC or CubeCobra.";
pub const COLLECTION_FORMATS: [&str; 7] = [
    "deckbox", "deckstats", "manabox", "moxfield", "mtggoldfish", "tappedout", "generic",
];
pub const CUBE_VISIBILITIES: [&str; 4] = ["public_owned", "public", "owned", "all"];

pub const SOURCE_PERMISSIONS: [(&str, &str); 4] = [
    ("fixture", "manual_export"),
    ("user_import", "manual_export"),
    ("edhrec", "disabled"),
    ("cubecobra", "disabled"),
];

pub fn source_permission(name: &str) -> Option<&'static str> {
    SOURCE_PERMISSIONS
        .iter()
        .find(|(n, _)| *n == name.trim().to_ascii_lowercase())
        .map(|(_, m)| *m)
}

/// Refuse disabled/unknown candidate sources by name before any read/cache work.
pub fn check_source_permission(name: &str) -> std::result::Result<(), String> {
    match source_permission(name) {
        None => Err(format!(
            "source_refused: unknown source `{name}` (known: fixture, user_import, edhrec, cubecobra)"
        )),
        Some("disabled") => Err(format!(
            "source_refused: source `{name}` has permission mode `disabled`; scraping/caching EDHREC or CubeCobra is not adopted"
        )),
        Some(mode) => {
            if mode == "manual_export" {
                Ok(())
            } else {
                Err(format!("source_refused: permission mode `{mode}` is not allowed"))
            }
        }
    }
}

pub fn canonical_name(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

// ---------------------------------------------------------------------------
// Collection CSV parsing
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CollectionLine {
    pub name: String,
    pub quantity: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collector_number: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CollectionSummary {
    pub format: String,
    pub lines: usize,
    pub unique_cards: usize,
    pub total_copies: i64,
    pub counts: BTreeMap<String, i64>,
}

fn norm_header(raw: &str) -> String {
    raw.trim()
        .trim_start_matches('\u{feff}')
        .to_ascii_lowercase()
        .replace('_', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn parse_qty_token(token: &str) -> Option<i64> {
    let t = token.trim();
    let t = t
        .strip_prefix('x')
        .or_else(|| t.strip_prefix('X'))
        .unwrap_or(t);
    let t = t.strip_suffix('x').or_else(|| t.strip_suffix('X')).unwrap_or(t);
    t.parse::<i64>().ok().filter(|n| *n > 0)
}

fn detect_collection_format(headers: &[String]) -> &'static str {
    let has = |name: &str| headers.iter().any(|h| h == name);
    if has("manabox id") || has("scryfall id") {
        return "manabox";
    }
    if has("tradelist count") || has("deckbox") {
        return "deckbox";
    }
    if has("playtest card")
        || has("alter")
        || (has("edition") && has("condition") && has("collector number") && has("count"))
    {
        return "moxfield";
    }
    if has("deckstats")
        || (has("quantity") && has("name") && has("collector number") && !has("set code"))
    {
        return "deckstats";
    }
    if has("mtggoldfish") || (has("count") && has("name") && has("set code")) {
        return "mtggoldfish";
    }
    if has("tappedout")
        || ((has("qty") || has("count"))
            && (has("card") || has("name"))
            && (has("edition") || has("set")))
    {
        return "tappedout";
    }
    "generic"
}

fn find_column(headers: &[String], aliases: &[&str]) -> Option<usize> {
    for alias in aliases {
        if let Some(idx) = headers.iter().position(|h| h == alias) {
            return Some(idx);
        }
    }
    None
}

fn filter_comment_lines(text: &str) -> String {
    text.trim_start_matches('\u{feff}')
        .lines()
        .filter(|line| {
            let t = line.trim();
            !t.starts_with('#') && !t.starts_with("//")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn parse_plain_collection(text: &str) -> Result<CollectionSummary> {
    let mut lines = Vec::new();
    for raw in text.lines() {
        let line = raw.replace(" *F*", "").replace(" foil", "");
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 2 {
            continue;
        }
        if let Some(qty) = parse_qty_token(parts[0]) {
            let name = parts[1..].join(" ");
            lines.push(CollectionLine {
                name,
                quantity: qty,
                set_code: None,
                collector_number: None,
            });
            continue;
        }
        if let Some(qty) = parse_qty_token(parts[parts.len() - 1]) {
            let name = parts[..parts.len() - 1].join(" ");
            lines.push(CollectionLine {
                name,
                quantity: qty,
                set_code: None,
                collector_number: None,
            });
        }
    }
    if lines.is_empty() {
        bail!(
            "Your inventory header values couldn't be parsed. Make sure that your inventory csv file has a header, and it has a quantity and card name column. Accepted quantity column names (case insensitive): [count, amount, quantity, qty], accepted card name column names (case insensitive): [name, card_name, card]"
        );
    }
    Ok(summarize_collection("generic".to_string(), &lines))
}

fn summarize_collection(format: String, lines: &[CollectionLine]) -> CollectionSummary {
    let mut counts: BTreeMap<String, i64> = BTreeMap::new();
    for line in lines {
        *counts
            .entry(canonical_name(&line.name))
            .or_insert(0) += line.quantity;
    }
    CollectionSummary {
        format,
        lines: lines.len(),
        unique_cards: counts.len(),
        total_copies: counts.values().sum(),
        counts,
    }
}

/// Parse a collection CSV in any of the six named export shapes or a generic
/// count/amount/quantity/qty + name/card_name/card header shape.
pub fn parse_collection_csv(text: &str, requested_format: &str) -> Result<CollectionSummary> {
    let requested = requested_format.trim().to_ascii_lowercase();
    if requested != "auto" && !COLLECTION_FORMATS.contains(&requested.as_str()) {
        bail!(
            "unknown collection format `{requested}`; expected auto|{}",
            COLLECTION_FORMATS.join("|")
        );
    }
    let cleaned = filter_comment_lines(text);
    if cleaned.trim().is_empty() {
        bail!("empty collection: no rows supplied");
    }

    let mut rdr = csv::ReaderBuilder::new()
        .has_headers(true)
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(cleaned.as_bytes());
    let headers_raw: Vec<String> = rdr
        .headers()
        .with_context(|| "read collection CSV header")?
        .iter()
        .map(norm_header)
        .collect();
    let headers = headers_raw;
    let qty_idx = find_column(&headers, &["count", "quantity", "qty", "amount", "tradelist count"]);
    let name_idx = find_column(&headers, &["name", "card name", "card"]);
    let (Some(qi), Some(ni)) = (qty_idx, name_idx) else {
        return parse_plain_collection(&cleaned);
    };
    let detected = detect_collection_format(&headers);
    let format = if requested == "auto" {
        detected.to_string()
    } else {
        requested.trim().to_string()
    };
    let set_idx = find_column(&headers, &["set code", "edition", "set", "expansion"]);
    let collector_idx = find_column(
        &headers,
        &["collector number", "card number", "set number", "collector"],
    );

    let mut lines = Vec::new();
    for rec in rdr.records() {
        let rec = rec.with_context(|| "read collection CSV row")?;
        let qty_raw = rec.get(qi).unwrap_or("").trim();
        let Some(qty) = parse_qty_token(qty_raw) else {
            continue;
        };
        let name = rec.get(ni).unwrap_or("").trim();
        if name.is_empty() {
            continue;
        }
        let set_code = set_idx
            .and_then(|i| rec.get(i))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        let collector_number = collector_idx
            .and_then(|i| rec.get(i))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        lines.push(CollectionLine {
            name: name.to_string(),
            quantity: qty,
            set_code,
            collector_number,
        });
    }
    if lines.is_empty() {
        bail!("no collection rows found in CSV");
    }
    Ok(summarize_collection(format, &lines))
}

pub fn collection_counts_from_summary(summary: &CollectionSummary) -> BTreeMap<String, i64> {
    summary.counts.clone()
}

// ---------------------------------------------------------------------------
// Corpus validation
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct PriceEntry {
    #[serde(default)]
    pub set: String,
    pub price_cents: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CardEntry {
    pub name: String,
    pub qty: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeckRec {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub commander: Option<String>,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub cards: Vec<CardEntry>,
}

fn default_visibility() -> String {
    "public".to_string()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CubeRec {
    pub id: String,
    pub name: String,
    #[serde(default = "default_visibility")]
    pub visibility: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub cards: Vec<CardEntry>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Corpus {
    pub schema: String,
    #[serde(default)]
    pub attribution: String,
    #[serde(default)]
    pub prices: BTreeMap<String, Vec<PriceEntry>>,
    #[serde(default)]
    pub decks: Vec<DeckRec>,
    #[serde(default)]
    pub cubes: Vec<CubeRec>,
}

fn normalize_cards(cards: &[CardEntry]) -> Result<Vec<CardEntry>> {
    if cards.is_empty() {
        bail!("card list must not be empty");
    }
    let mut agg: BTreeMap<String, (String, i64)> = BTreeMap::new();
    for card in cards {
        let display = card.name.trim();
        if display.is_empty() {
            bail!("card name must not be empty");
        }
        if card.qty <= 0 {
            bail!("card `{display}` has non-positive quantity {}", card.qty);
        }
        let key = canonical_name(display);
        agg.entry(key)
            .and_modify(|(_, qty)| *qty += card.qty)
            .or_insert((display.to_string(), card.qty));
    }
    Ok(agg
        .into_values()
        .map(|(name, qty)| CardEntry { name, qty })
        .collect())
}

pub fn parse_corpus(raw: &str) -> Result<Corpus> {
    let mut corpus: Corpus =
        serde_json::from_str(raw).with_context(|| "parse corpus JSON")?;
    if corpus.schema != CORPUS_SCHEMA {
        bail!(
            "unsupported corpus schema `{}` (expected `{CORPUS_SCHEMA}`)",
            corpus.schema
        );
    }
    if corpus.decks.is_empty() && corpus.cubes.is_empty() {
        bail!("corpus must contain at least one deck or cube");
    }
    let mut deck_ids = std::collections::BTreeSet::new();
    for deck in &mut corpus.decks {
        deck.id = deck.id.trim().to_string();
        deck.name = deck.name.trim().to_string();
        if deck.id.is_empty() || deck.name.is_empty() {
            bail!("deck id and name must not be empty");
        }
        if !deck_ids.insert(deck.id.clone()) {
            bail!("duplicate deck id `{}`", deck.id);
        }
        deck.commander = deck
            .commander
            .take()
            .map(|c| c.trim().to_string())
            .filter(|c| !c.is_empty());
        deck.cards = normalize_cards(&deck.cards)
            .with_context(|| format!("deck `{}`", deck.id))?;
    }
    let mut cube_ids = std::collections::BTreeSet::new();
    for cube in &mut corpus.cubes {
        cube.id = cube.id.trim().to_string();
        cube.name = cube.name.trim().to_string();
        if cube.id.is_empty() || cube.name.is_empty() {
            bail!("cube id and name must not be empty");
        }
        if !cube_ids.insert(cube.id.clone()) {
            bail!("duplicate cube id `{}`", cube.id);
        }
        cube.visibility = cube.visibility.trim().to_ascii_lowercase();
        if !matches!(cube.visibility.as_str(), "public" | "owned" | "private") {
            bail!(
                "cube `{}` has invalid visibility `{}` (expected public|owned|private)",
                cube.id,
                cube.visibility
            );
        }
        cube.cards = normalize_cards(&cube.cards)
            .with_context(|| format!("cube `{}`", cube.id))?;
    }
    Ok(corpus)
}

pub fn card_content_hash(cards: &[CardEntry]) -> String {
    let mut lines: Vec<(String, String, i64)> = cards
        .iter()
        .map(|c| (canonical_name(&c.name), c.name.clone(), c.qty))
        .collect();
    lines.sort_by(|a, b| a.0.cmp(&b.0));
    let text = lines
        .iter()
        .map(|(_, name, qty)| format!("{qty} {name}"))
        .collect::<Vec<_>>()
        .join("\n");
    port_core::sha256_hex(text.as_bytes())
}

#[derive(Clone, Debug)]
pub struct PriceBook {
    by_card: BTreeMap<String, Vec<PriceEntry>>,
}

impl PriceBook {
    pub fn from_map(map: &BTreeMap<String, Vec<PriceEntry>>) -> Self {
        let mut by_card: BTreeMap<String, Vec<PriceEntry>> = BTreeMap::new();
        for (name, entries) in map {
            by_card
                .entry(canonical_name(name))
                .or_default()
                .extend(entries.iter().cloned());
        }
        PriceBook { by_card }
    }

    pub fn cheapest(&self, name: &str, cap_cents: Option<u64>) -> Option<(u64, String)> {
        let entries = self.by_card.get(&canonical_name(name))?;
        let mut eligible: Vec<&PriceEntry> = entries
            .iter()
            .filter(|e| cap_cents.map(|c| e.price_cents <= c).unwrap_or(true))
            .collect();
        eligible.sort_by(|a, b| {
            a.price_cents
                .cmp(&b.price_cents)
                .then_with(|| a.set.cmp(&b.set))
        });
        eligible
            .first()
            .map(|e| (e.price_cents, e.set.clone()))
    }
}

// ---------------------------------------------------------------------------
// Ownership / reverse search
// ---------------------------------------------------------------------------

pub fn is_basic_land_name(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "plains"
            | "island"
            | "swamp"
            | "mountain"
            | "forest"
            | "wastes"
            | "snow-covered plains"
            | "snow-covered island"
            | "snow-covered swamp"
            | "snow-covered mountain"
            | "snow-covered forest"
    )
}

#[derive(Clone, Debug, Serialize)]
pub struct HitLine {
    pub name: String,
    pub needed: i64,
    pub owned: i64,
    pub missing: i64,
    pub unit_cents: Option<u64>,
    pub cost_cents: Option<u64>,
    pub set_code: Option<String>,
    pub unpriced: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct ReverseHit {
    pub id: String,
    pub name: String,
    pub commander: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visibility: Option<String>,
    pub decklist_hash: String,
    pub cards_total: i64,
    pub required: i64,
    pub owned_required: i64,
    pub owned_pct: f64,
    pub missing: usize,
    pub basics_excluded: i64,
    pub complete: bool,
    pub priced: bool,
    pub total_cents: Option<u64>,
    pub total_usd: Option<String>,
    pub unpriced: Vec<String>,
    pub lines: Vec<HitLine>,
}

pub fn format_usd(cents: u64) -> String {
    format!("{}.{:02}", cents / 100, cents % 100)
}

pub fn compute_hit(
    id: &str,
    name: &str,
    commander: Option<&str>,
    visibility: Option<&str>,
    cards: &[CardEntry],
    owned_counts: &BTreeMap<String, i64>,
    prices: &PriceBook,
    price_cap_cents: Option<u64>,
) -> ReverseHit {
    let mut required = 0i64;
    let mut basics_excluded = 0i64;
    let mut cards_total = 0i64;
    let mut lines = Vec::new();
    let mut owned_required = 0i64;
    let mut missing_total = 0usize;
    let mut total_cents = Some(0u64);
    let mut priced = true;
    let mut unpriced = Vec::new();

    let mut sorted: Vec<&CardEntry> = cards.iter().filter(|c| c.qty > 0).collect();
    sorted.sort_by_key(|c| canonical_name(&c.name));

    for card in sorted {
        cards_total += card.qty;
        if is_basic_land_name(&card.name) {
            basics_excluded += card.qty;
            continue;
        }
        required += card.qty;
        let available = *owned_counts
            .get(&canonical_name(&card.name))
            .unwrap_or(&0);
        let owned = available.min(card.qty).max(0);
        let missing = card.qty - owned;
        owned_required += owned;
        missing_total += missing.max(0) as usize;
        let mut unit_cents = None;
        let mut set_code = None;
        let mut cost_cents = Some(0u64);
        let mut line_unpriced = false;
        if missing > 0 {
            match prices.cheapest(&card.name, price_cap_cents) {
                Some((unit, set)) => {
                    unit_cents = Some(unit);
                    set_code = Some(set);
                    let cost = unit.saturating_mul(missing as u64);
                    cost_cents = Some(cost);
                    if let Some(total) = total_cents.as_mut() {
                        *total = total.saturating_add(cost);
                    }
                }
                None => {
                    line_unpriced = true;
                    cost_cents = None;
                    priced = false;
                    total_cents = None;
                    unpriced.push(card.name.clone());
                }
            }
        }
        lines.push(HitLine {
            name: card.name.clone(),
            needed: card.qty,
            owned,
            missing,
            unit_cents,
            cost_cents,
            set_code,
            unpriced: line_unpriced,
        });
    }

    if !priced {
        total_cents = None;
    }
    let owned_pct = if required == 0 {
        100.0
    } else {
        ((owned_required as f64 / required as f64) * 1000.0).round() / 10.0
    };
    ReverseHit {
        id: id.to_string(),
        name: name.to_string(),
        commander: commander.map(|c| c.to_string()),
        visibility: visibility.map(|v| v.to_string()),
        decklist_hash: card_content_hash(cards),
        cards_total,
        required,
        owned_required,
        owned_pct,
        missing: missing_total,
        basics_excluded,
        complete: missing_total == 0,
        priced,
        total_cents,
        total_usd: total_cents.map(format_usd),
        unpriced,
        lines,
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct AverageCard {
    pub name: String,
    pub decks_present: usize,
    pub inclusion_pct: f64,
    pub avg_qty: f64,
    pub qty: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct AverageHit {
    pub commander: String,
    pub deck_count: usize,
    pub cards: Vec<AverageCard>,
    pub required: i64,
    pub owned_required: i64,
    pub owned_pct: f64,
    pub missing: usize,
    pub basics_excluded: i64,
    pub complete: bool,
    pub priced: bool,
    pub total_cents: Option<u64>,
    pub total_usd: Option<String>,
    pub unpriced: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct ReverseOptions {
    pub min_owned_pct: f64,
    pub max_missing: Option<usize>,
    pub budget_cents: Option<u64>,
    pub price_cap_cents: Option<u64>,
    pub commander: Option<String>,
    pub kind: String,
    pub cube_visibility: String,
    pub include_average: bool,
    pub min_inclusion: f64,
}

impl Default for ReverseOptions {
    fn default() -> Self {
        ReverseOptions {
            min_owned_pct: 0.0,
            max_missing: None,
            budget_cents: None,
            price_cap_cents: None,
            commander: None,
            kind: "all".to_string(),
            cube_visibility: "public_owned".to_string(),
            include_average: false,
            min_inclusion: 0.5,
        }
    }
}

impl Serialize for ReverseOptions {
    fn serialize<S>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        use serde::ser::SerializeStruct;
        let mut st = serializer.serialize_struct("ReverseOptions", 9)?;
        st.serialize_field("min_owned_pct", &self.min_owned_pct)?;
        st.serialize_field("max_missing", &self.max_missing)?;
        st.serialize_field("budget_cents", &self.budget_cents)?;
        st.serialize_field("price_cap_cents", &self.price_cap_cents)?;
        st.serialize_field("commander", &self.commander)?;
        st.serialize_field("kind", &self.kind)?;
        st.serialize_field("cube_visibility", &self.cube_visibility)?;
        st.serialize_field("include_average", &self.include_average)?;
        st.serialize_field("min_inclusion", &self.min_inclusion)?;
        st.end()
    }
}

pub fn validate_options(opts: &ReverseOptions) -> Result<()> {
    if !opts.min_owned_pct.is_finite() || !(0.0..=100.0).contains(&opts.min_owned_pct) {
        bail!("min_owned_pct must be between 0 and 100");
    }
    if !opts.min_inclusion.is_finite() || !(0.0..=1.0).contains(&opts.min_inclusion) {
        bail!("min_inclusion must be between 0 and 1");
    }
    if !matches!(opts.kind.as_str(), "decks" | "cubes" | "all") {
        bail!("kind must be one of decks|cubes|all");
    }
    if !CUBE_VISIBILITIES.contains(&opts.cube_visibility.as_str()) {
        bail!(
            "cube_visibility must be one of {}",
            CUBE_VISIBILITIES.join("|")
        );
    }
    Ok(())
}

fn hit_sort(a: &ReverseHit, b: &ReverseHit) -> std::cmp::Ordering {
    b.owned_pct
        .partial_cmp(&a.owned_pct)
        .unwrap_or(std::cmp::Ordering::Equal)
        .then_with(|| a.missing.cmp(&b.missing))
        .then_with(|| match (a.total_cents, b.total_cents) {
            (Some(x), Some(y)) => x.cmp(&y),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        })
        .then_with(|| a.decklist_hash.cmp(&b.decklist_hash))
}

fn hit_passes(hit: &ReverseHit, opts: &ReverseOptions) -> bool {
    if hit.owned_pct < opts.min_owned_pct {
        return false;
    }
    if let Some(max_missing) = opts.max_missing {
        if hit.missing > max_missing {
            return false;
        }
    }
    if let Some(budget) = opts.budget_cents {
        if !matches!(hit.total_cents, Some(c) if c <= budget) {
            return false;
        }
    }
    true
}

fn commander_matches(cards: &[CardEntry], commander: &str) -> bool {
    let want = canonical_name(commander);
    cards
        .iter()
        .any(|c| c.qty > 0 && canonical_name(&c.name) == want)
}

pub fn compute_averages(
    corpus: &Corpus,
    owned_counts: &BTreeMap<String, i64>,
    prices: &PriceBook,
    price_cap_cents: Option<u64>,
    min_inclusion: f64,
    commander_filter: Option<&str>,
) -> Vec<AverageHit> {
    let mut groups: BTreeMap<String, Vec<&DeckRec>> = BTreeMap::new();
    for deck in &corpus.decks {
        let Some(cmd) = deck.commander.as_deref() else {
            continue;
        };
        if let Some(filter) = commander_filter {
            if canonical_name(cmd) != canonical_name(filter) {
                continue;
            }
        }
        groups.entry(cmd.to_string()).or_default().push(deck);
    }

    let mut out = Vec::new();
    for (commander, decks) in groups {
        let deck_count = decks.len();
        let mut stats: BTreeMap<String, (String, usize, i64)> = BTreeMap::new();
        for deck in &decks {
            for card in &deck.cards {
                if card.qty <= 0 {
                    continue;
                }
                let key = canonical_name(&card.name);
                stats
                    .entry(key)
                    .and_modify(|(_, present, sum)| {
                        *present += 1;
                        *sum += card.qty;
                    })
                    .or_insert((card.name.trim().to_string(), 1, card.qty));
            }
        }
        let mut avg_cards = Vec::new();
        let mut card_entries = Vec::new();
        for (_, (name, present, sum)) in stats {
            let inclusion = present as f64 / deck_count as f64;
            if inclusion + 1e-9 < min_inclusion {
                continue;
            }
            let avg_qty = sum as f64 / deck_count as f64;
            let qty = (avg_qty.round() as i64).max(1);
            avg_cards.push(AverageCard {
                name: name.clone(),
                decks_present: present,
                inclusion_pct: (inclusion * 1000.0).round() / 10.0,
                avg_qty: (avg_qty * 100.0).round() / 100.0,
                qty,
            });
            card_entries.push(CardEntry { name, qty });
        }
        let hit = compute_hit(
            &format!("average:{}", commander),
            &format!("{} average", commander),
            Some(&commander),
            None,
            &card_entries,
            owned_counts,
            prices,
            price_cap_cents,
        );
        out.push(AverageHit {
            commander,
            deck_count,
            cards: avg_cards,
            required: hit.required,
            owned_required: hit.owned_required,
            owned_pct: hit.owned_pct,
            missing: hit.missing,
            basics_excluded: hit.basics_excluded,
            complete: hit.complete,
            priced: hit.priced,
            total_cents: hit.total_cents,
            total_usd: hit.total_usd,
            unpriced: hit.unpriced,
        });
    }
    out.sort_by(|a, b| {
        b.owned_pct
            .partial_cmp(&a.owned_pct)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.missing.cmp(&b.missing))
            .then_with(|| match (a.total_cents, b.total_cents) {
                (Some(x), Some(y)) => x.cmp(&y),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            })
            .then_with(|| a.commander.cmp(&b.commander))
    });
    out
}

fn average_passes(avg: &AverageHit, opts: &ReverseOptions) -> bool {
    if avg.owned_pct < opts.min_owned_pct {
        return false;
    }
    if let Some(max_missing) = opts.max_missing {
        if avg.missing > max_missing {
            return false;
        }
    }
    if let Some(budget) = opts.budget_cents {
        if !matches!(avg.total_cents, Some(c) if c <= budget) {
            return false;
        }
    }
    true
}

fn cube_visibility_allowed(visibility: &str, filter: &str) -> bool {
    match filter {
        "public_owned" => matches!(visibility, "public" | "owned"),
        "public" => visibility == "public",
        "owned" => visibility == "owned",
        "all" => true,
        _ => false,
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct ReverseResult {
    pub collection: CollectionSummary,
    pub filters: ReverseOptions,
    pub total_decks: usize,
    pub total_cubes: usize,
    pub decks: Vec<ReverseHit>,
    pub cubes: Vec<ReverseHit>,
    pub averages: Vec<AverageHit>,
    pub groups: BTreeMap<String, Vec<String>>,
}

impl ReverseResult {
    pub fn to_json(&self) -> Value {
        let groups: serde_json::Map<String, Value> = self
            .groups
            .iter()
            .map(|(k, v)| (k.clone(), json!(v)))
            .collect();
        json!({
            "object": "reverse_search",
            "collection": self.collection,
            "filters": self.filters,
            "total_candidates": {"decks": self.total_decks, "cubes": self.total_cubes},
            "matched": {
                "decks": self.decks.len(),
                "average": self.averages.len(),
                "cubes": self.cubes.len()
            },
            "decks": self.decks,
            "_average": self.averages,
            "_cube": self.cubes,
            "groups": Value::Object(groups),
            "attribution": ATTRIBUTION
        })
    }

    pub fn to_text(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "Collection: {} ({} cards, {} copies)\n",
            self.collection.format, self.collection.unique_cards, self.collection.total_copies
        ));
        out.push_str(&format!(
            "Filters: min_owned_pct={:.1} max_missing={} budget_cents={} price_cap_cents={} commander={} kind={} cube_visibility={}\n",
            self.filters.min_owned_pct,
            self.filters
                .max_missing
                .map(|v| v.to_string())
                .unwrap_or_else(|| "none".into()),
            self.filters
                .budget_cents
                .map(|v| v.to_string())
                .unwrap_or_else(|| "none".into()),
            self.filters
                .price_cap_cents
                .map(|v| v.to_string())
                .unwrap_or_else(|| "none".into()),
            self.filters.commander.as_deref().unwrap_or("none"),
            self.filters.kind,
            self.filters.cube_visibility
        ));
        out.push_str(&format!("Decks: {}\n", self.decks.len()));
        for hit in &self.decks {
            let group = hit.commander.as_deref().unwrap_or("(no commander)");
            out.push_str(&format!("[{group}]\n"));
            out.push_str(&format!(
                "  {:.1}% owned | {}/{} | missing {} | basics excluded {} | {} | {}\n",
                hit.owned_pct,
                hit.owned_required,
                hit.required,
                hit.missing,
                hit.basics_excluded,
                cost_label(hit.total_usd.as_deref(), hit.priced),
                hit.name
            ));
        }
        out.push_str(&format!("_Average: {}\n", self.averages.len()));
        for avg in &self.averages {
            out.push_str(&format!(
                "  [{}] {:.1}% owned | {}/{} | missing {} | basics excluded {} | {} | decks {}\n",
                avg.commander,
                avg.owned_pct,
                avg.owned_required,
                avg.required,
                avg.missing,
                avg.basics_excluded,
                cost_label(avg.total_usd.as_deref(), avg.priced),
                avg.deck_count
            ));
        }
        out.push_str(&format!("_Cube: {}\n", self.cubes.len()));
        for hit in &self.cubes {
            out.push_str(&format!(
                "  {:.1}% owned | {}/{} | missing {} | basics excluded {} | {} | {} [{}]\n",
                hit.owned_pct,
                hit.owned_required,
                hit.required,
                hit.missing,
                hit.basics_excluded,
                cost_label(hit.total_usd.as_deref(), hit.priced),
                hit.name,
                hit.visibility.as_deref().unwrap_or("public")
            ));
        }
        out
    }

    pub fn to_csv(&self) -> Result<String> {
        let mut wtr = csv::WriterBuilder::new().from_writer(Vec::new());
        wtr.write_record([
            "kind",
            "group",
            "name",
            "owned_pct",
            "required",
            "owned_required",
            "missing",
            "basics_excluded",
            "complete",
            "priced",
            "total_cents",
            "total_usd",
            "commander",
            "visibility",
        ])?;
        for hit in &self.decks {
            wtr.write_record([
                "deck".to_string(),
                hit.commander.clone().unwrap_or_else(|| "(no commander)".into()),
                hit.name.clone(),
                format!("{:.1}", hit.owned_pct),
                hit.required.to_string(),
                hit.owned_required.to_string(),
                hit.missing.to_string(),
                hit.basics_excluded.to_string(),
                hit.complete.to_string(),
                hit.priced.to_string(),
                hit.total_cents.map(|v| v.to_string()).unwrap_or_default(),
                hit.total_usd.clone().unwrap_or_default(),
                hit.commander.clone().unwrap_or_default(),
                String::new(),
            ])?;
        }
        for avg in &self.averages {
            wtr.write_record([
                "average".to_string(),
                avg.commander.clone(),
                format!("_average:{}", avg.commander),
                format!("{:.1}", avg.owned_pct),
                avg.required.to_string(),
                avg.owned_required.to_string(),
                avg.missing.to_string(),
                avg.basics_excluded.to_string(),
                avg.complete.to_string(),
                avg.priced.to_string(),
                avg.total_cents.map(|v| v.to_string()).unwrap_or_default(),
                avg.total_usd.clone().unwrap_or_default(),
                avg.commander.clone(),
                String::new(),
            ])?;
        }
        for hit in &self.cubes {
            wtr.write_record([
                "cube".to_string(),
                String::new(),
                hit.name.clone(),
                format!("{:.1}", hit.owned_pct),
                hit.required.to_string(),
                hit.owned_required.to_string(),
                hit.missing.to_string(),
                hit.basics_excluded.to_string(),
                hit.complete.to_string(),
                hit.priced.to_string(),
                hit.total_cents.map(|v| v.to_string()).unwrap_or_default(),
                hit.total_usd.clone().unwrap_or_default(),
                String::new(),
                hit.visibility.clone().unwrap_or_default(),
            ])?;
        }
        wtr.flush()?;
        let bytes = wtr.into_inner().map_err(|e| anyhow!("csv flush: {e}"))?;
        String::from_utf8(bytes).with_context(|| "csv output is not utf-8")
    }
}

fn cost_label(total_usd: Option<&str>, priced: bool) -> String {
    match (total_usd, priced) {
        (Some(usd), _) => format!("${usd}"),
        (None, _) => "unpriced".to_string(),
    }
}

pub fn reverse_search(
    corpus: &Corpus,
    collection: &CollectionSummary,
    opts: &ReverseOptions,
) -> Result<ReverseResult> {
    validate_options(opts)?;
    let counts = collection_counts_from_summary(collection);
    let prices = PriceBook::from_map(&corpus.prices);
    let mut decks = Vec::new();
    let mut cubes = Vec::new();
    let mut averages = Vec::new();

    if opts.kind == "decks" || opts.kind == "all" {
        for deck in &corpus.decks {
            if let Some(cmd) = &opts.commander {
                let field_matches = deck
                    .commander
                    .as_deref()
                    .map(|c| canonical_name(c) == canonical_name(cmd))
                    .unwrap_or(false);
                if !field_matches && !commander_matches(&deck.cards, cmd) {
                    continue;
                }
            }
            let hit = compute_hit(
                &deck.id,
                &deck.name,
                deck.commander.as_deref(),
                None,
                &deck.cards,
                &counts,
                &prices,
                opts.price_cap_cents,
            );
            if hit_passes(&hit, opts) {
                decks.push(hit);
            }
        }
        decks.sort_by(hit_sort);
        if opts.include_average {
            let mut avgs = compute_averages(
                corpus,
                &counts,
                &prices,
                opts.price_cap_cents,
                opts.min_inclusion,
                opts.commander.as_deref(),
            );
            avgs.retain(|a| average_passes(a, opts));
            averages = avgs;
        }
    }

    if opts.kind == "cubes" || opts.kind == "all" {
        for cube in &corpus.cubes {
            if !cube_visibility_allowed(&cube.visibility, &opts.cube_visibility) {
                continue;
            }
            let hit = compute_hit(
                &cube.id,
                &cube.name,
                None,
                Some(&cube.visibility),
                &cube.cards,
                &counts,
                &prices,
                opts.price_cap_cents,
            );
            if hit_passes(&hit, opts) {
                cubes.push(hit);
            }
        }
        cubes.sort_by(hit_sort);
    }

    let mut groups: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for hit in &decks {
        let group = hit
            .commander
            .clone()
            .unwrap_or_else(|| "(no commander)".to_string());
        groups.entry(group).or_default().push(hit.name.clone());
    }

    Ok(ReverseResult {
        collection: collection.clone(),
        filters: opts.clone(),
        total_decks: corpus.decks.len(),
        total_cubes: corpus.cubes.len(),
        decks,
        cubes,
        averages,
        groups,
    })
}

#[cfg(test)]
pub fn empty_collection_summary() -> CollectionSummary {
    CollectionSummary {
        format: "auto".to_string(),
        lines: 0,
        unique_cards: 0,
        total_copies: 0,
        counts: BTreeMap::new(),
    }
}

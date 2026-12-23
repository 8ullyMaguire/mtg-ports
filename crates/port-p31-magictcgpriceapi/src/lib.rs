//! P31 — clean-room MagicTCGPriceAPI parity core.
//!
//! Behavior port of bedoherty/MagicTCGPriceAPI: legacy JSON price/image routes,
//! local price-book import, per-card/per-printing quotes, price history, a
//! 300-second quote cache and deterministic response formatting. No upstream
//! source, HTML or market data is copied or fetched; fixtures are authored
//! clean-room sample price books.

use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::fmt;

pub const PORT_ID: &str = "p31-magictcgpriceapi";
pub const ATTRIBUTION: &str = "Clean-room behavior port of bedoherty/MagicTCGPriceAPI (MIT upstream reference; no upstream code or scraped data copied).";
pub const FIXTURE_PRICE_BOOK: &str = include_str!("../fixtures/price-book.json");
pub const FIXTURE_EXPECTED_TCGPLAYER: &str = include_str!("../fixtures/expected-tcgplayer.json");
pub const FIXTURE_EXPECTED_EBAY: &str = include_str!("../fixtures/expected-ebay.json");
pub const FIXTURE_EXPECTED_CFB: &str = include_str!("../fixtures/expected-cfb.json");
pub const FIXTURE_EXPECTED_IMAGE: &str = include_str!("../fixtures/expected-image.json");
pub const MIGRATION_SQL: &str = include_str!("../migrations/0001_init.sql");
pub const STATE_SCHEMA: &str = "port-p31-magictcgpriceapi.state.v1";
pub const CACHE_TTL_SECONDS: u64 = 300;
pub const PROVIDERS: &[&str] = &["tcgplayer", "ebay", "cfb"];

pub fn fixture_hashes() -> Vec<(String, String, usize)> {
    [
        ("fixtures/price-book.json", FIXTURE_PRICE_BOOK),
        ("fixtures/expected-tcgplayer.json", FIXTURE_EXPECTED_TCGPLAYER),
        ("fixtures/expected-ebay.json", FIXTURE_EXPECTED_EBAY),
        ("fixtures/expected-cfb.json", FIXTURE_EXPECTED_CFB),
        ("fixtures/expected-image.json", FIXTURE_EXPECTED_IMAGE),
        ("migrations/0001_init.sql", MIGRATION_SQL),
    ]
    .iter()
    .map(|(name, text)| {
        (
            name.to_string(),
            port_core::sha256_hex(text.as_bytes()),
            text.len(),
        )
    })
    .collect()
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryError {
    pub code: &'static str,
    pub detail: String,
}

impl QueryError {
    pub fn bad_query(detail: impl Into<String>) -> Self {
        Self {
            code: "bad_query",
            detail: detail.into(),
        }
    }

    pub fn price_not_found(detail: impl Into<String>) -> Self {
        Self {
            code: "price_not_found",
            detail: detail.into(),
        }
    }

    pub fn image_not_found(detail: impl Into<String>) -> Self {
        Self {
            code: "image_not_found",
            detail: detail.into(),
        }
    }
}

impl fmt::Display for QueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.detail)
    }
}

impl std::error::Error for QueryError {}

pub fn require_cardname(raw: &str) -> Result<String, QueryError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(QueryError::bad_query("cardname is required"));
    }
    Ok(trimmed.to_string())
}

/// Original App Engine behavior for a legacy request without `cardname`:
/// HTTP 200 `application/json` with empty-string placeholders instead of an
/// error envelope. Observed black-box via Wayback captures of the live API
/// (TCGPlayer -> three slots, eBay/CFB/images -> one slot).
pub fn legacy_empty_payload(endpoint: LegacyEndpoint) -> &'static str {
    match endpoint {
        LegacyEndpoint::Tcgplayer => "[\"\", \"\", \"\"]",
        _ => "[\"\"]",
    }
}

// ---------------------------------------------------------------------------
// Money and legacy JSON formatting
// ---------------------------------------------------------------------------

/// Parse a dollar amount or numeric JSON value into integer cents.
pub fn parse_money_cents(value: &Value) -> Result<Option<i64>, String> {
    if value.is_null() {
        return Ok(None);
    }
    let amount = match value {
        Value::Number(n) => n
            .as_f64()
            .ok_or_else(|| "price number is not finite".to_string())?,
        Value::String(s) => {
            let cleaned: String = s
                .trim()
                .trim_start_matches('$')
                .chars()
                .filter(|c| *c != ',')
                .collect();
            if cleaned.is_empty() {
                return Err("price string is empty".to_string());
            }
            cleaned
                .parse::<f64>()
                .map_err(|_| format!("invalid price string: {s}"))?
        }
        other => return Err(format!("price must be a number or string, got {other}")),
    };
    if !amount.is_finite() || amount < 0.0 {
        return Err(format!("price must be a non-negative finite number: {amount}"));
    }
    Ok(Some((amount * 100.0).round() as i64))
}

pub fn format_money(cents: i64) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let abs = cents.abs();
    format!("{sign}${}.{:02}", abs / 100, abs % 100)
}

/// Upstream (Python `json.dumps`) formats arrays of strings with `, ` separators.
pub fn python_dumps_strings(values: &[String]) -> String {
    let mut out = String::from("[");
    for (idx, value) in values.iter().enumerate() {
        if idx > 0 {
            out.push_str(", ");
        }
        match serde_json::to_string(value) {
            Ok(encoded) => out.push_str(&encoded),
            Err(_) => out.push_str("\"\""),
        }
    }
    out.push(']');
    out
}

// ---------------------------------------------------------------------------
// Price-book parsing
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuoteInput {
    pub provider: String,
    pub observed_at: String,
    pub low_cents: Option<i64>,
    pub mid_cents: Option<i64>,
    pub high_cents: Option<i64>,
    pub price_cents: Option<i64>,
    pub currency: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedCard {
    pub name: String,
    pub set_name: String,
    pub set_code: String,
    pub image_url: Option<String>,
    pub quotes: Vec<QuoteInput>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedBook {
    pub version: Option<String>,
    pub currency: String,
    pub cards: Vec<ParsedCard>,
}

impl ParsedBook {
    pub fn observation_count(&self) -> usize {
        self.cards.iter().map(|c| c.quotes.len()).sum()
    }

    pub fn to_observations(&self, snapshot_id: i64) -> Vec<Observation> {
        let mut out = Vec::new();
        let mut next_id = 1i64;
        for card in &self.cards {
            for quote in &card.quotes {
                out.push(Observation {
                    id: next_id,
                    snapshot_id,
                    card_name: card.name.clone(),
                    card_name_lower: card.name.to_lowercase(),
                    set_name: card.set_name.clone(),
                    set_name_lower: card.set_name.to_lowercase(),
                    set_code: card.set_code.clone(),
                    set_code_lower: card.set_code.to_lowercase(),
                    image_url: card.image_url.clone(),
                    provider: quote.provider.clone(),
                    observed_at: quote.observed_at.clone(),
                    low_cents: quote.low_cents,
                    mid_cents: quote.mid_cents,
                    high_cents: quote.high_cents,
                    price_cents: quote.price_cents,
                    currency: quote.currency.clone(),
                });
                next_id += 1;
            }
        }
        out
    }
}

fn str_field<'a>(obj: &'a serde_json::Map<String, Value>, keys: &[&str]) -> Option<&'a str> {
    for key in keys {
        if let Some(s) = obj.get(*key).and_then(|v| v.as_str()) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
    }
    None
}

fn parse_quote(
    obj: &serde_json::Map<String, Value>,
    default_currency: &str,
) -> Result<QuoteInput, String> {
    let provider = obj
        .get("provider")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "quote provider is required".to_string())?;
    if !PROVIDERS.contains(&provider.as_str()) {
        return Err(format!(
            "unknown provider '{provider}'; expected one of tcgplayer, ebay, cfb"
        ));
    }
    let observed_at = str_field(obj, &["observed_at", "date"])
        .unwrap_or("undated")
        .to_string();
    let currency = str_field(obj, &["currency"])
        .unwrap_or(default_currency)
        .to_ascii_uppercase();
    let mut quote = QuoteInput {
        provider: provider.clone(),
        observed_at,
        low_cents: None,
        mid_cents: None,
        high_cents: None,
        price_cents: None,
        currency,
    };
    if provider == "tcgplayer" {
        let low = obj
            .get("low")
            .ok_or_else(|| "tcgplayer quote requires low, mid and high".to_string())?;
        let mid = obj
            .get("mid")
            .ok_or_else(|| "tcgplayer quote requires low, mid and high".to_string())?;
        let high = obj
            .get("high")
            .ok_or_else(|| "tcgplayer quote requires low, mid and high".to_string())?;
        quote.low_cents = parse_money_cents(low)?;
        quote.mid_cents = parse_money_cents(mid)?;
        quote.high_cents = parse_money_cents(high)?;
        if quote.low_cents.is_none() || quote.mid_cents.is_none() || quote.high_cents.is_none() {
            return Err("tcgplayer quote requires low, mid and high".to_string());
        }
    } else {
        let price = obj
            .get("price")
            .ok_or_else(|| format!("{provider} quote requires price"))?;
        quote.price_cents = parse_money_cents(price)?;
        if quote.price_cents.is_none() {
            return Err(format!("{provider} quote requires price"));
        }
    }
    Ok(quote)
}

fn parse_canonical_card(
    obj: &serde_json::Map<String, Value>,
    default_currency: &str,
) -> Result<ParsedCard, String> {
    let name = str_field(obj, &["name", "cardname", "card_name"])
        .ok_or_else(|| "card name is required".to_string())?
        .to_string();
    let set_name = str_field(obj, &["set", "cardset", "set_name"])
        .unwrap_or("")
        .to_string();
    let set_code = str_field(obj, &["set_code", "code"])
        .map(|s| s.to_string())
        .unwrap_or_else(|| set_name.clone());
    let image_url = str_field(obj, &["image_url", "image"]).map(|s| s.to_string());
    let quote_values = obj
        .get("quotes")
        .and_then(|v| v.as_array())
        .ok_or_else(|| format!("card '{name}' requires a quotes array"))?;
    if quote_values.is_empty() {
        return Err(format!("card '{name}' requires at least one quote"));
    }
    let mut quotes = Vec::with_capacity(quote_values.len());
    for value in quote_values {
        let quote_obj = value
            .as_object()
            .ok_or_else(|| format!("card '{name}' has a quote that is not an object"))?;
        quotes.push(parse_quote(quote_obj, default_currency)?);
    }
    Ok(ParsedCard {
        name,
        set_name,
        set_code,
        image_url,
        quotes,
    })
}

fn parse_flat_entry(
    obj: &serde_json::Map<String, Value>,
    default_currency: &str,
) -> Result<ParsedCard, String> {
    let name = str_field(obj, &["cardname", "card_name", "name"])
        .ok_or_else(|| "card name is required".to_string())?
        .to_string();
    let set_raw = str_field(obj, &["cardset", "set", "set_name"]).unwrap_or("");
    let set_name = set_raw.to_string();
    let set_code = str_field(obj, &["set_code", "code", "cardset"])
        .map(|s| s.to_string())
        .unwrap_or_else(|| set_name.clone());
    let image_url = str_field(obj, &["image_url", "image"]).map(|s| s.to_string());
    let quote = parse_quote(obj, default_currency)?;
    Ok(ParsedCard {
        name,
        set_name,
        set_code,
        image_url,
        quotes: vec![quote],
    })
}

/// Parse either the canonical `{version,currency,cards:[...]}` book or a flat
/// legacy-shaped array of `{cardname,cardset,provider,...}` quote entries.
pub fn parse_price_book(raw: &str) -> Result<ParsedBook, String> {
    let root: Value =
        serde_json::from_str(raw).map_err(|e| format!("invalid price book JSON: {e}"))?;
    let default_currency = root
        .get("currency")
        .and_then(|v| v.as_str())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("USD")
        .to_ascii_uppercase();
    let version = root
        .get("version")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let mut cards: Vec<ParsedCard> = Vec::new();
    let mut flat_groups: BTreeMap<(String, String, String), ParsedCard> = BTreeMap::new();

    let (entries, canonical_mode): (Vec<&Value>, bool) = match &root {
        Value::Array(arr) => (arr.iter().collect(), false),
        Value::Object(obj) => {
            if let Some(arr) = obj.get("cards").and_then(|v| v.as_array()) {
                (arr.iter().collect(), true)
            } else if let Some(arr) = obj.get("entries").and_then(|v| v.as_array()) {
                (arr.iter().collect(), false)
            } else {
                return Err(
                    "price book must be a JSON array or an object with cards or entries".to_string(),
                );
            }
        }
        _ => {
            return Err(
                "price book must be a JSON array or an object with cards or entries".to_string(),
            )
        }
    };
    if entries.is_empty() {
        return Err("price book contains no cards".to_string());
    }

    for entry in entries {
        let obj = entry
            .as_object()
            .ok_or_else(|| "price book entries must be objects".to_string())?;
        if canonical_mode || obj.get("quotes").and_then(|v| v.as_array()).is_some() {
            cards.push(parse_canonical_card(obj, &default_currency)?);
        } else {
            let card = parse_flat_entry(obj, &default_currency)?;
            let key = (
                card.name.to_lowercase(),
                card.set_name.to_lowercase(),
                card.set_code.to_lowercase(),
            );
            if let Some(existing) = flat_groups.get_mut(&key) {
                if existing.image_url.is_none() {
                    existing.image_url = card.image_url;
                }
                existing.quotes.extend(card.quotes);
            } else {
                flat_groups.insert(key, card);
            }
        }
    }
    cards.extend(flat_groups.into_values());
    if cards.is_empty() {
        return Err("price book contains no cards".to_string());
    }
    Ok(ParsedBook {
        version,
        currency: default_currency,
        cards,
    })
}

// ---------------------------------------------------------------------------
// Stored observations and index queries
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    pub id: i64,
    pub snapshot_id: i64,
    pub card_name: String,
    pub card_name_lower: String,
    pub set_name: String,
    pub set_name_lower: String,
    pub set_code: String,
    pub set_code_lower: String,
    pub image_url: Option<String>,
    pub provider: String,
    pub observed_at: String,
    pub low_cents: Option<i64>,
    pub mid_cents: Option<i64>,
    pub high_cents: Option<i64>,
    pub price_cents: Option<i64>,
    pub currency: String,
}

fn date_rank(observed_at: &str) -> &str {
    if observed_at == "undated" {
        ""
    } else {
        observed_at
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LegacyEndpoint {
    Tcgplayer,
    Ebay,
    Cfb,
    ImageUrl,
}

impl LegacyEndpoint {
    pub fn provider(self) -> &'static str {
        match self {
            Self::Tcgplayer => "tcgplayer",
            Self::Ebay => "ebay",
            Self::Cfb => "cfb",
            Self::ImageUrl => "image",
        }
    }

    pub fn cache_label(self) -> &'static str {
        match self {
            Self::Tcgplayer => "TCG",
            Self::Ebay => "Ebay",
            Self::Cfb => "CFB",
            Self::ImageUrl => "Image",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Tcgplayer => "tcgplayer",
            Self::Ebay => "ebay",
            Self::Cfb => "cfb",
            Self::ImageUrl => "imageurl",
        }
    }

    pub fn route(self) -> &'static str {
        match self {
            Self::Tcgplayer => "/api/tcgplayer/price.json",
            Self::Ebay => "/api/ebay/price.json",
            Self::Cfb => "/api/cfb/price.json",
            Self::ImageUrl => "/api/images/imageurl.json",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct PriceIndex {
    observations: Vec<Observation>,
}

impl PriceIndex {
    pub fn new(mut observations: Vec<Observation>) -> Self {
        observations.sort_by_key(|o| o.id);
        Self { observations }
    }

    pub fn observations(&self) -> &[Observation] {
        &self.observations
    }

    fn matches_printing(obs: &Observation, card_lower: &str, set_lower: &str) -> bool {
        obs.card_name_lower == card_lower
            && (set_lower.is_empty()
                || obs.set_name_lower == set_lower
                || obs.set_code_lower == set_lower)
    }

    pub fn latest(&self, provider: &str, cardname: &str, cardset: &str) -> Option<&Observation> {
        let name = cardname.trim().to_lowercase();
        let set = cardset.trim().to_lowercase();
        self.observations
            .iter()
            .filter(|o| {
                Self::matches_printing(o, &name, &set)
                    && o.provider.eq_ignore_ascii_case(provider)
            })
            .max_by(|a, b| {
                (date_rank(&a.observed_at), a.id).cmp(&(date_rank(&b.observed_at), b.id))
            })
    }

    pub fn history(&self, cardname: &str, cardset: &str) -> Vec<&Observation> {
        let name = cardname.trim().to_lowercase();
        let set = cardset.trim().to_lowercase();
        let mut rows: Vec<&Observation> = self
            .observations
            .iter()
            .filter(|o| Self::matches_printing(o, &name, &set))
            .collect();
        rows.sort_by(|a, b| {
            (date_rank(&a.observed_at), a.id).cmp(&(date_rank(&b.observed_at), b.id))
        });
        rows
    }

    pub fn image_url(&self, cardname: &str, cardset: &str) -> Option<String> {
        let name = cardname.trim().to_lowercase();
        let set = cardset.trim().to_lowercase();
        self.observations
            .iter()
            .filter(|o| {
                Self::matches_printing(o, &name, &set)
                    && o.image_url
                        .as_deref()
                        .map(|u| !u.trim().is_empty())
                        .unwrap_or(false)
            })
            .max_by(|a, b| {
                (date_rank(&a.observed_at), a.id).cmp(&(date_rank(&b.observed_at), b.id))
            })
            .and_then(|o| o.image_url.clone())
    }

    /// Legacy endpoint payload: Python `json.dumps` array of price/image strings.
    pub fn legacy_payload(
        &self,
        endpoint: LegacyEndpoint,
        cardname: &str,
        cardset: &str,
    ) -> Result<String, QueryError> {
        let name = require_cardname(cardname)?;
        if endpoint == LegacyEndpoint::ImageUrl {
            let url = self.image_url(&name, cardset).ok_or_else(|| {
                QueryError::image_not_found(format!(
                    "no image URL for cardname='{}' cardset='{}'",
                    name,
                    cardset.trim()
                ))
            })?;
            return Ok(python_dumps_strings(&[url]));
        }
        let obs = self.latest(endpoint.provider(), &name, cardset).ok_or_else(|| {
            QueryError::price_not_found(format!(
                "no {} price for cardname='{}' cardset='{}'",
                endpoint.provider(),
                name,
                cardset.trim()
            ))
        })?;
        let values = match endpoint {
            LegacyEndpoint::Tcgplayer => {
                let low = obs.low_cents.ok_or_else(|| {
                    QueryError::price_not_found(format!(
                        "tcgplayer quote is missing low for cardname='{}'",
                        name
                    ))
                })?;
                let mid = obs.mid_cents.ok_or_else(|| {
                    QueryError::price_not_found(format!(
                        "tcgplayer quote is missing mid for cardname='{}'",
                        name
                    ))
                })?;
                let high = obs.high_cents.ok_or_else(|| {
                    QueryError::price_not_found(format!(
                        "tcgplayer quote is missing high for cardname='{}'",
                        name
                    ))
                })?;
                vec![
                    format_money(low),
                    format_money(mid),
                    format_money(high),
                ]
            }
            LegacyEndpoint::Ebay | LegacyEndpoint::Cfb => {
                let price = obs.price_cents.ok_or_else(|| {
                    QueryError::price_not_found(format!(
                        "{} quote is missing price for cardname='{}'",
                        endpoint.provider(),
                        name
                    ))
                })?;
                vec![format_money(price)]
            }
            LegacyEndpoint::ImageUrl => unreachable!(),
        };
        Ok(python_dumps_strings(&values))
    }

    pub fn cards_value(&self, query: Option<&str>) -> Value {
        struct Acc<'a> {
            name: String,
            set: String,
            set_code: String,
            image_url: Option<String>,
            image_rank: (&'a str, i64),
            latest: HashMap<String, &'a Observation>,
        }
        let mut printings: BTreeMap<(String, String, String), Acc<'_>> = BTreeMap::new();
        for obs in &self.observations {
            let key = (
                obs.card_name_lower.clone(),
                obs.set_name_lower.clone(),
                obs.set_code_lower.clone(),
            );
            let rank = (date_rank(&obs.observed_at), obs.id);
            let acc = printings.entry(key).or_insert_with(|| Acc {
                name: obs.card_name.clone(),
                set: obs.set_name.clone(),
                set_code: obs.set_code.clone(),
                image_url: None,
                image_rank: ("", i64::MIN),
                latest: HashMap::new(),
            });
            if let Some(url) = obs.image_url.as_deref().filter(|u| !u.trim().is_empty()) {
                if rank >= acc.image_rank {
                    acc.image_url = Some(url.to_string());
                    acc.image_rank = rank;
                }
            }
            let replace_provider = acc
                .latest
                .get(&obs.provider)
                .map(|prev| rank >= (date_rank(&prev.observed_at), prev.id))
                .unwrap_or(true);
            if replace_provider {
                acc.latest.insert(obs.provider.clone(), obs);
            }
        }
        let needle = query.map(|q| q.trim().to_lowercase()).unwrap_or_default();
        let mut cards = Vec::new();
        for acc in printings.into_values() {
            if !needle.is_empty()
                && !acc.name.to_lowercase().contains(&needle)
                && !acc.set.to_lowercase().contains(&needle)
                && !acc.set_code.to_lowercase().contains(&needle)
            {
                continue;
            }
            let mut latest = serde_json::Map::new();
            for provider in PROVIDERS {
                if let Some(obs) = acc.latest.get(*provider) {
                    latest.insert((*provider).to_string(), quote_json(obs));
                }
            }
            cards.push(json!({
                "name": acc.name,
                "set": acc.set,
                "set_code": acc.set_code,
                "image_url": acc.image_url,
                "latest": Value::Object(latest)
            }));
        }
        json!({
            "object": "card_list",
            "query": query.filter(|q| !q.trim().is_empty()),
            "count": cards.len(),
            "cards": cards
        })
    }

    pub fn history_value(&self, cardname: &str, cardset: &str) -> Result<Value, QueryError> {
        let name = require_cardname(cardname)?;
        let rows = self.history(&name, cardset);
        if rows.is_empty() {
            return Err(QueryError::price_not_found(format!(
                "no price history for cardname='{}' cardset='{}'",
                name,
                cardset.trim()
            )));
        }
        let display_name = rows[0].card_name.clone();
        let set_filter = cardset.trim();
        let series: Vec<Value> = rows.iter().map(|obs| quote_json(obs)).collect();
        Ok(json!({
            "object": "price_history",
            "cardname": display_name,
            "cardset": if set_filter.is_empty() { Value::Null } else { json!(rows[0].set_name) },
            "count": series.len(),
            "series": series
        }))
    }
}

fn quote_json(obs: &Observation) -> Value {
    json!({
        "provider": obs.provider,
        "cardset": obs.set_name,
        "set_code": obs.set_code,
        "observed_at": obs.observed_at,
        "low": obs.low_cents.map(format_money),
        "mid": obs.mid_cents.map(format_money),
        "high": obs.high_cents.map(format_money),
        "price": obs.price_cents.map(format_money),
        "currency": obs.currency,
        "snapshot_id": obs.snapshot_id
    })
}

// ---------------------------------------------------------------------------
// Legacy memcache-style quote cache (300 s TTL)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct CacheEntry {
    body: String,
    expires_at_ms: u64,
}

#[derive(Clone, Debug)]
pub struct QuoteCache {
    entries: HashMap<String, CacheEntry>,
    ttl_ms: u64,
    hits: u64,
    misses: u64,
}

impl Default for QuoteCache {
    fn default() -> Self {
        Self::new(CACHE_TTL_SECONDS * 1000)
    }
}

impl QuoteCache {
    pub fn new(ttl_ms: u64) -> Self {
        Self {
            entries: HashMap::new(),
            ttl_ms,
            hits: 0,
            misses: 0,
        }
    }

    pub fn ttl_seconds(&self) -> u64 {
        self.ttl_ms / 1000
    }

    pub fn get(&mut self, key: &str, now_ms: u64) -> Option<String> {
        if let Some(entry) = self.entries.get(key) {
            if now_ms >= entry.expires_at_ms {
                self.entries.remove(key);
            }
        }
        match self.entries.get(key) {
            Some(entry) => {
                self.hits += 1;
                Some(entry.body.clone())
            }
            None => {
                self.misses += 1;
                None
            }
        }
    }

    pub fn insert(&mut self, key: &str, body: &str, now_ms: u64) {
        self.entries.insert(
            key.to_string(),
            CacheEntry {
                body: body.to_string(),
                expires_at_ms: now_ms.saturating_add(self.ttl_ms),
            },
        );
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn stats(&self) -> (usize, u64, u64) {
        (self.entries.len(), self.hits, self.misses)
    }
}

/// Upstream memcache key shape: `TCG <cardname> [<cardset>]`, `Ebay ...`,
/// `CFB ...`, `Image ...`.
pub fn legacy_cache_key(endpoint: LegacyEndpoint, cardname: &str, cardset: &str) -> String {
    let name = cardname.trim();
    let set = cardset.trim();
    if set.is_empty() {
        format!("{} {}", endpoint.cache_label(), name)
    } else {
        format!("{} {} {}", endpoint.cache_label(), name, set)
    }
}

#[cfg(test)]
mod tests;

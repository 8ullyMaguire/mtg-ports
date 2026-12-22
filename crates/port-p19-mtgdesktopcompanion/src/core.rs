//! Pure rules, parsing and derived-logic for the P19 clean-room port.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const BASIC_LAND_NAMES: &[&str] = &["plains", "island", "swamp", "mountain", "forest"];
pub const PROVIDER_KINDS: &[&str] = &["cards", "cache", "notifications", "shops", "dashboards"];
pub const FINISHES: &[&str] = &["normal", "foil", "etched"];
pub const ATTRIBUTION: &str = "Clean-room behavior port of nicho92/MtgDesktopCompanion (Java desktop collection/deck manager); fixtures are synthetic sample data, no upstream code/data copied, no network/scraping.";

// ---------------------------------------------------------------------------
// Fixture catalogue / formats / providers
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Card {
    pub name: String,
    pub set_code: String,
    pub collector_number: String,
    pub rarity: String,
    pub mana_cost: String,
    pub cmc: f64,
    pub colors: Vec<String>,
    pub color_identity: Vec<String>,
    pub type_line: String,
    pub oracle_text: String,
    pub power: Option<String>,
    pub toughness: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Catalog {
    pub schema: String,
    pub attribution: String,
    pub cards: Vec<Card>,
}

pub fn parse_cards_json(raw: &str) -> Result<Catalog, String> {
    let catalog: Catalog = serde_json::from_str(raw).map_err(|e| format!("bad cards fixture: {e}"))?;
    if catalog.cards.is_empty() {
        return Err("cards fixture is empty".into());
    }
    let mut seen = BTreeSet::new();
    for c in &catalog.cards {
        if c.name.trim().is_empty() {
            return Err("card with empty name".into());
        }
        if c.set_code.trim().is_empty() {
            return Err(format!("card `{}` has empty set_code", c.name));
        }
        if c.type_line.trim().is_empty() {
            return Err(format!("card `{}` has empty type_line", c.name));
        }
        if !matches!(c.rarity.as_str(), "common" | "uncommon" | "rare" | "mythic") {
            return Err(format!("card `{}` has bad rarity `{}`", c.name, c.rarity));
        }
        if !c.cmc.is_finite() || c.cmc < 0.0 {
            return Err(format!("card `{}` has bad cmc", c.name));
        }
        for color in c.colors.iter().chain(c.color_identity.iter()) {
            if !matches!(color.as_str(), "W" | "U" | "B" | "R" | "G") {
                return Err(format!("card `{}` has bad color `{color}`", c.name));
            }
        }
        let key = (
            c.name.to_ascii_lowercase(),
            c.set_code.to_ascii_uppercase(),
            c.collector_number.clone(),
        );
        if !seen.insert(key) {
            return Err(format!("duplicate card `{}` in {}", c.name, c.set_code));
        }
    }
    Ok(catalog)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProviderDef {
    pub id: String,
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub enabled: bool,
    pub permission_mode: String,
    #[serde(default)]
    pub config: serde_json::Value,
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct ProvidersFile {
    pub schema: String,
    pub attribution: String,
    pub providers: Vec<ProviderDef>,
}

pub fn parse_providers_json(raw: &str) -> Result<Vec<ProviderDef>, String> {
    let file: ProvidersFile = serde_json::from_str(raw).map_err(|e| format!("bad providers fixture: {e}"))?;
    if file.providers.is_empty() {
        return Err("providers fixture is empty".into());
    }
    let mut seen = BTreeSet::new();
    for p in &file.providers {
        if p.id.trim().is_empty() || p.name.trim().is_empty() {
            return Err("provider with empty id or name".into());
        }
        if !PROVIDER_KINDS.contains(&p.kind.as_str()) {
            return Err(format!("provider `{}` has unknown kind `{}`", p.id, p.kind));
        }
        if !["fixture", "local", "disabled", "manual_export"].contains(&p.permission_mode.as_str()) {
            return Err(format!(
                "provider `{}` has unknown permission_mode `{}`",
                p.id, p.permission_mode
            ));
        }
        if !seen.insert(p.id.clone()) {
            return Err(format!("duplicate provider id `{}`", p.id));
        }
    }
    Ok(file.providers)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FormatDef {
    pub name: String,
    pub label: String,
    pub allowed_sets: Vec<String>,
    pub banned: Vec<String>,
    pub min_deck_size: i64,
    pub max_copies: i64,
    pub max_sideboard: i64,
    pub singleton: bool,
    pub require_commander: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct FormatsFile {
    pub schema: String,
    pub attribution: String,
    pub formats: Vec<FormatDef>,
}

pub fn parse_formats_json(raw: &str) -> Result<Vec<FormatDef>, String> {
    let file: FormatsFile = serde_json::from_str(raw).map_err(|e| format!("bad formats fixture: {e}"))?;
    if file.formats.is_empty() {
        return Err("formats fixture is empty".into());
    }
    let mut seen = BTreeSet::new();
    for f in &file.formats {
        if f.name.trim().is_empty() || f.label.trim().is_empty() {
            return Err("format with empty name or label".into());
        }
        if f.min_deck_size <= 0 || f.max_copies <= 0 || f.max_sideboard < 0 {
            return Err(format!("format `{}` has invalid size/copy bounds", f.name));
        }
        if !seen.insert(f.name.to_ascii_lowercase()) {
            return Err(format!("duplicate format `{}`", f.name));
        }
    }
    Ok(file.formats)
}

// ---------------------------------------------------------------------------
// Collection CSV
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CollectionLine {
    pub name: String,
    pub set_code: String,
    pub collector_number: String,
    pub foil: bool,
    pub etched: bool,
    pub condition: String,
    pub quantity: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub purchase_price_cents: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CollectionImport {
    pub rows: usize,
    pub unique_rows: usize,
    pub total_copies: i64,
    pub foil_rows: usize,
    pub etched_rows: usize,
    pub conditions: BTreeMap<String, usize>,
    pub lines: Vec<CollectionLine>,
}

pub fn normalize_condition(raw: &str) -> Result<String, String> {
    let v = raw.trim().to_ascii_lowercase().replace(['_', '-'], " ");
    let code = match v.as_str() {
        "" | "nm" | "near mint" | "mint" | "m" => "NM",
        "lp" | "lightly played" | "light played" => "LP",
        "mp" | "moderately played" | "played" => "MP",
        "hp" | "heavily played" | "heavy played" => "HP",
        "dm" | "damaged" | "dmg" | "poor" => "DM",
        other => return Err(format!("unknown condition `{other}`")),
    };
    Ok(code.to_string())
}

pub fn parse_bool(raw: &str) -> Result<bool, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "false" | "0" | "no" | "n" | "f" | "normal" | "nonfoil" | "non-foil" => Ok(false),
        "true" | "1" | "yes" | "y" | "t" | "foil" | "etched" => Ok(true),
        other => Err(format!("unknown boolean `{other}`")),
    }
}

fn norm_header(h: &str) -> String {
    h.trim()
        .trim_start_matches('\u{feff}')
        .to_ascii_lowercase()
        .replace('_', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn parse_money_cents(raw: &str) -> Result<i64, String> {
    let v = raw.trim().trim_start_matches('$').trim();
    if v.is_empty() {
        return Err("empty money value".into());
    }
    if v.contains('.') {
        let dollars: f64 = v.parse().map_err(|_| format!("bad money value `{raw}`"))?;
        if !dollars.is_finite() || dollars < 0.0 {
            return Err(format!("bad money value `{raw}`"));
        }
        Ok((dollars * 100.0).round() as i64)
    } else {
        let cents: i64 = v.parse().map_err(|_| format!("bad money value `{raw}`"))?;
        if cents < 0 {
            return Err(format!("bad money value `{raw}`"));
        }
        Ok(cents)
    }
}

/// Parse a companion collection CSV. Header aliases: name/card/card_name,
/// set/set_code/edition, collector_number/collector number/card number/number,
/// quantity/count/qty/amount, foil, etched/etching, condition, purchase price.
pub fn parse_collection_csv(raw: &str) -> Result<CollectionImport, String> {
    let text = raw.trim_start_matches('\u{feff}');
    let mut lines_iter = text.lines();
    let header_line = loop {
        match lines_iter.next() {
            Some(l) if l.trim().is_empty() || l.trim_start().starts_with('#') => continue,
            Some(l) => break l,
            None => return Err("empty collection CSV".into()),
        }
    };
    let headers: Vec<String> = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_reader(header_line.as_bytes())
        .records()
        .next()
        .transpose()
        .map_err(|e| format!("bad CSV header: {e}"))?
        .map(|r| r.iter().map(norm_header).collect())
        .unwrap_or_default();
    let col = |aliases: &[&str]| headers.iter().position(|h| aliases.contains(&h.as_str()));
    let name_i = col(&["name", "card", "card name"])
        .ok_or_else(|| "collection CSV requires a name/card column".to_string())?;
    let qty_i = col(&["quantity", "count", "qty", "amount"])
        .ok_or_else(|| "collection CSV requires a quantity/count column".to_string())?;
    let set_i = col(&["set", "set code", "edition", "expansion"]);
    let num_i = col(&["collector number", "collector", "card number", "number"]);
    let foil_i = col(&["foil"]);
    let etched_i = col(&["etched", "etching"]);
    let cond_i = col(&["condition"]);
    let purchase_i = col(&["purchase price cents", "purchase price"]);

    let start = text.find(header_line).unwrap_or(0);
    let body_text = &text[start..];
    // Use csv reader over the body text so quoted commas keep working.
    let mut rdr = csv::ReaderBuilder::new()
        .has_headers(true)
        .flexible(true)
        .from_reader(body_text.as_bytes());
    let mut out = Vec::new();
    for (idx, rec) in rdr.records().enumerate() {
        let rec = rec.map_err(|e| format!("bad CSV row {}: {e}", idx + 2))?;
        if rec.iter().all(|f| f.trim().is_empty()) {
            continue;
        }
        let first = rec.get(0).unwrap_or("");
        if first.trim_start().starts_with('#') {
            continue;
        }
        let get = |i: Option<usize>| i.and_then(|i| rec.get(i)).unwrap_or("").trim().to_string();
        let name = get(Some(name_i));
        if name.is_empty() {
            return Err(format!("row {}: empty card name", idx + 2));
        }
        let qty_raw = get(Some(qty_i));
        let qty: i64 = qty_raw
            .parse()
            .map_err(|_| format!("row {}: bad quantity `{qty_raw}`", idx + 2))?;
        if qty <= 0 {
            return Err(format!("row {}: quantity must be positive", idx + 2));
        }
        let foil = parse_bool(&get(foil_i)).map_err(|e| format!("row {}: {e}", idx + 2))?;
        let etched = parse_bool(&get(etched_i)).map_err(|e| format!("row {}: {e}", idx + 2))?;
        let condition = normalize_condition(&get(cond_i)).map_err(|e| format!("row {}: {e}", idx + 2))?;
        let set_code = get(set_i).to_ascii_uppercase();
        let collector_number = get(num_i);
        let purchase_price_cents = match purchase_i {
            Some(i) => {
                let raw_price = get(Some(i));
                if raw_price.is_empty() {
                    None
                } else {
                    Some(parse_money_cents(&raw_price).map_err(|e| format!("row {}: {e}", idx + 2))?)
                }
            }
            None => None,
        };
        out.push(CollectionLine {
            name,
            set_code,
            collector_number,
            foil,
            etched,
            condition,
            quantity: qty,
            purchase_price_cents,
        });
    }
    if out.is_empty() {
        return Err("collection CSV has no card rows".into());
    }
    Ok(summarize_collection(out))
}

pub fn summarize_collection(lines: Vec<CollectionLine>) -> CollectionImport {
    let mut keys = BTreeSet::new();
    let mut conditions: BTreeMap<String, usize> = BTreeMap::new();
    let mut total = 0i64;
    let mut foil_rows = 0usize;
    let mut etched_rows = 0usize;
    for l in &lines {
        keys.insert((
            l.name.to_ascii_lowercase(),
            l.set_code.clone(),
            l.collector_number.clone(),
            l.foil,
            l.etched,
            l.condition.clone(),
        ));
        *conditions.entry(l.condition.clone()).or_insert(0) += 1;
        total += l.quantity;
        if l.foil {
            foil_rows += 1;
        }
        if l.etched {
            etched_rows += 1;
        }
    }
    CollectionImport {
        rows: lines.len(),
        unique_rows: keys.len(),
        total_copies: total,
        foil_rows,
        etched_rows,
        conditions,
        lines,
    }
}

pub fn export_collection_csv(lines: &[CollectionLine]) -> String {
    let mut out = String::from("name,set_code,collector_number,foil,etched,condition,quantity\n");
    let mut sorted = lines.to_vec();
    sorted.sort_by(|a, b| {
        (a.name.to_ascii_lowercase(), &a.set_code, &a.collector_number, a.foil, a.etched, &a.condition)
            .cmp(&(b.name.to_ascii_lowercase(), &b.set_code, &b.collector_number, b.foil, b.etched, &b.condition))
    });
    for l in sorted {
        out.push_str(&format!(
            "{},{},{},{},{},{},{}\n",
            csv_field(&l.name),
            l.set_code,
            l.collector_number,
            l.foil,
            l.etched,
            l.condition,
            l.quantity
        ));
    }
    out
}

fn csv_field(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

// ---------------------------------------------------------------------------
// Prices
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PriceEntry {
    pub card_name: String,
    pub set_code: String,
    pub vendor: String,
    pub price_cents: u64,
    pub currency: String,
    pub finish: String,
}

pub fn parse_price_csv(raw: &str) -> Result<Vec<PriceEntry>, String> {
    let text = raw.trim_start_matches('\u{feff}');
    let mut rdr = csv::ReaderBuilder::new()
        .has_headers(true)
        .flexible(true)
        .from_reader(text.as_bytes());
    let headers: Vec<String> = rdr
        .headers()
        .map_err(|e| format!("bad price CSV header: {e}"))?
        .iter()
        .map(norm_header)
        .collect();
    let col = |aliases: &[&str]| headers.iter().position(|h| aliases.contains(&h.as_str()));
    let name_i = col(&["card name", "name", "card"])
        .ok_or_else(|| "price CSV requires a card_name/name column".to_string())?;
    let set_i = col(&["set code", "set", "edition"]);
    let vendor_i = col(&["vendor", "source"]).ok_or_else(|| "price CSV requires a vendor column".to_string())?;
    let price_i = col(&["price cents", "price", "price_cents"])
        .ok_or_else(|| "price CSV requires a price_cents/price column".to_string())?;
    let currency_i = col(&["currency"]);
    let finish_i = col(&["finish", "foil", "variant"]);
    let mut out = Vec::new();
    for (idx, rec) in rdr.records().enumerate() {
        let rec = rec.map_err(|e| format!("bad price row {}: {e}", idx + 2))?;
        if rec.iter().all(|f| f.trim().is_empty()) {
            continue;
        }
        let get = |i: Option<usize>| i.and_then(|i| rec.get(i)).unwrap_or("").trim().to_string();
        let card_name = get(Some(name_i));
        if card_name.is_empty() {
            return Err(format!("price row {}: empty card_name", idx + 2));
        }
        let vendor = get(Some(vendor_i)).to_ascii_lowercase();
        if vendor.is_empty() {
            return Err(format!("price row {}: empty vendor", idx + 2));
        }
        let price_raw = get(Some(price_i));
        let price_cents: i64 = price_raw
            .parse()
            .map_err(|_| format!("price row {}: bad price_cents `{price_raw}`", idx + 2))?;
        if price_cents < 0 {
            return Err(format!("price row {}: negative price_cents", idx + 2));
        }
        let currency = {
            let c = get(currency_i).to_ascii_uppercase();
            if c.is_empty() {
                default_currency(&vendor).to_string()
            } else {
                c
            }
        };
        let mut finish = get(finish_i).to_ascii_lowercase();
        if finish.is_empty() {
            finish = "normal".into();
        }
        if !FINISHES.contains(&finish.as_str()) {
            return Err(format!("price row {}: unknown finish `{finish}`", idx + 2));
        }
        out.push(PriceEntry {
            card_name,
            set_code: get(set_i).to_ascii_uppercase(),
            vendor,
            price_cents: price_cents as u64,
            currency,
            finish,
        });
    }
    if out.is_empty() {
        return Err("price CSV has no rows".into());
    }
    Ok(out)
}

pub fn default_currency(vendor: &str) -> &'static str {
    match vendor.to_ascii_lowercase().as_str() {
        "cardmarket" => "EUR",
        "cardhoarder" => "TIX",
        _ => "USD",
    }
}

pub fn export_price_csv(entries: &[PriceEntry]) -> String {
    let mut out = String::from("card_name,set_code,vendor,finish,price_cents,currency\n");
    let mut sorted = entries.to_vec();
    sorted.sort_by(|a, b| {
        (
            a.card_name.to_ascii_lowercase(),
            &a.set_code,
            &a.vendor,
            &a.finish,
            a.price_cents,
            &a.currency,
        )
            .cmp(&(
                b.card_name.to_ascii_lowercase(),
                &b.set_code,
                &b.vendor,
                &b.finish,
                b.price_cents,
                &b.currency,
            ))
    });
    for e in sorted {
        out.push_str(&format!(
            "{},{},{},{},{},{}\n",
            csv_field(&e.card_name),
            e.set_code,
            e.vendor,
            e.finish,
            e.price_cents,
            e.currency
        ));
    }
    out
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PriceLine {
    pub name: String,
    pub set_code: String,
    pub quantity: i64,
    pub finish: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MissingPrice {
    pub name: String,
    pub set_code: String,
    pub finish: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VendorTotal {
    pub vendor: String,
    pub currency: String,
    pub total_cents: Option<u64>,
    pub priced_subtotal_cents: u64,
    pub priced_lines: usize,
    pub unpriced_lines: usize,
    pub missing: Vec<MissingPrice>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MixLine {
    pub name: String,
    pub set_code: String,
    pub finish: String,
    pub quantity: i64,
    pub vendor: String,
    pub price_cents: u64,
    pub line_cents: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CheapestMix {
    pub currency: String,
    pub total_cents: Option<u64>,
    pub priced_subtotal_cents: u64,
    pub lines: Vec<MixLine>,
    pub missing: Vec<MissingPrice>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PriceValuation {
    pub by_vendor: Vec<VendorTotal>,
    pub cheapest_mix: Vec<CheapestMix>,
}

pub fn lookup_price(
    prices: &[PriceEntry],
    line: &PriceLine,
    vendor: &str,
    currency: Option<&str>,
) -> Option<u64> {
    prices
        .iter()
        .filter(|p| {
            p.vendor.eq_ignore_ascii_case(vendor)
                && p.finish.eq_ignore_ascii_case(&line.finish)
                && p.card_name.eq_ignore_ascii_case(&line.name)
                && (line.set_code.is_empty() || p.set_code.eq_ignore_ascii_case(&line.set_code))
                && currency.map_or(true, |c| p.currency.eq_ignore_ascii_case(c))
        })
        .map(|p| p.price_cents)
        .min()
}

pub fn price_valuation(lines: &[PriceLine], prices: &[PriceEntry]) -> Result<PriceValuation, String> {
    let mut vendor_currencies: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for p in prices {
        vendor_currencies
            .entry(p.vendor.clone())
            .or_default()
            .insert(p.currency.clone());
    }
    for (vendor, currencies) in &vendor_currencies {
        if currencies.len() > 1 {
            return Err(format!("vendor `{vendor}` has mixed currencies {currencies:?}"));
        }
    }
    let mut by_vendor = Vec::new();
    for (vendor, currencies) in &vendor_currencies {
        let currency = currencies.iter().next().cloned().unwrap_or_default();
        let mut subtotal = 0u64;
        let mut priced_lines = 0usize;
        let mut missing = Vec::new();
        for line in lines {
            match lookup_price(prices, line, vendor, None) {
                Some(price) => {
                    subtotal += price * line.quantity.max(0) as u64;
                    priced_lines += 1;
                }
                None => missing.push(MissingPrice {
                    name: line.name.clone(),
                    set_code: line.set_code.clone(),
                    finish: line.finish.clone(),
                }),
            }
        }
        by_vendor.push(VendorTotal {
            vendor: vendor.clone(),
            currency,
            total_cents: if missing.is_empty() { Some(subtotal) } else { None },
            priced_subtotal_cents: subtotal,
            priced_lines,
            unpriced_lines: missing.len(),
            missing,
        });
    }
    let mut all_currencies = BTreeSet::new();
    for c in vendor_currencies.values() {
        all_currencies.extend(c.iter().cloned());
    }
    let mut cheapest_mix = Vec::new();
    for currency in all_currencies {
        let mut subtotal = 0u64;
        let mut mix_lines = Vec::new();
        let mut missing = Vec::new();
        for line in lines {
            let mut best: Option<(u64, String)> = None;
            for (vendor, currencies) in &vendor_currencies {
                if !currencies.contains(&currency) {
                    continue;
                }
                if let Some(price) = lookup_price(prices, line, vendor, Some(&currency)) {
                    let candidate = (price, vendor.clone());
                    if best.as_ref().map_or(true, |b| candidate < *b) {
                        best = Some(candidate);
                    }
                }
            }
            match best {
                Some((price, vendor)) => {
                    let line_cents = price * line.quantity.max(0) as u64;
                    subtotal += line_cents;
                    mix_lines.push(MixLine {
                        name: line.name.clone(),
                        set_code: line.set_code.clone(),
                        finish: line.finish.clone(),
                        quantity: line.quantity,
                        vendor,
                        price_cents: price,
                        line_cents,
                    });
                }
                None => missing.push(MissingPrice {
                    name: line.name.clone(),
                    set_code: line.set_code.clone(),
                    finish: line.finish.clone(),
                }),
            }
        }
        cheapest_mix.push(CheapestMix {
            currency,
            total_cents: if missing.is_empty() { Some(subtotal) } else { None },
            priced_subtotal_cents: subtotal,
            lines: mix_lines,
            missing,
        });
    }
    Ok(PriceValuation { by_vendor, cheapest_mix })
}

pub fn line_finish(foil: bool, etched: bool) -> String {
    if etched {
        "etched".into()
    } else if foil {
        "foil".into()
    } else {
        "normal".into()
    }
}

// ---------------------------------------------------------------------------
// Card search grammar
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpOp {
    Eq,
    Gt,
    Gte,
    Lt,
    Lte,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Filter {
    Any(String),
    Name(String),
    Type(String),
    Set(String),
    Rarity(String),
    Color(String),
    Identity(String),
    Text(String),
    Cmc(CmpOp, f64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct SearchQuery {
    pub filters: Vec<Filter>,
}

pub fn parse_search_query(q: &str) -> Result<SearchQuery, String> {
    let chars: Vec<char> = q.chars().collect();
    let mut i = 0usize;
    let mut raw: Vec<(Option<String>, String)> = Vec::new();
    while i < chars.len() {
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        if chars[i] == '"' {
            let (val, next) = read_quoted(&chars, i)?;
            if val.trim().is_empty() {
                return Err("empty quoted search term".into());
            }
            raw.push((None, val));
            i = next;
            continue;
        }
        let start = i;
        while i < chars.len() && !chars[i].is_whitespace() && chars[i] != ':' && chars[i] != '"' {
            i += 1;
        }
        let word: String = chars[start..i].iter().collect();
        if i < chars.len() && chars[i] == ':' {
            if word.is_empty() {
                return Err("missing field name before `:`".into());
            }
            i += 1;
            if i >= chars.len() {
                return Err(format!("missing value for field `{word}`"));
            }
            let value = if chars[i] == '"' {
                let (v, next) = read_quoted(&chars, i)?;
                i = next;
                v
            } else {
                let vstart = i;
                while i < chars.len() && !chars[i].is_whitespace() {
                    i += 1;
                }
                chars[vstart..i].iter().collect()
            };
            if value.trim().is_empty() {
                return Err(format!("missing value for field `{word}`"));
            }
            raw.push((Some(word), value));
        } else if i < chars.len() && chars[i] == '"' {
            // e.g. name:"Abrupt Decay" was handled above only when ':' seen;
            // a quote immediately after an unquoted word is not valid syntax.
            return Err(format!("unexpected quote after `{word}`"));
        } else {
            if word.is_empty() {
                return Err("unexpected character in query".into());
            }
            raw.push((None, word));
        }
    }
    let mut filters = Vec::new();
    for (field, value) in raw {
        match field {
            None => {
                if let Some((op, num)) = parse_cmc_comparator(&value) {
                    filters.push(Filter::Cmc(op, parse_cmc_number(&num)?));
                } else {
                    filters.push(Filter::Any(value));
                }
            }
            Some(f) => {
                let f = f.to_ascii_lowercase();
                let filter = match f.as_str() {
                    "name" => Filter::Name(value),
                    "type" | "t" => Filter::Type(value),
                    "set" | "s" | "edition" => Filter::Set(value),
                    "rarity" | "r" => Filter::Rarity(value),
                    "color" | "c" | "colour" => Filter::Color(value),
                    "identity" | "id" | "ci" => Filter::Identity(value),
                    "text" | "oracle" | "o" => Filter::Text(value),
                    "cmc" | "mv" | "manavalue" => parse_cmc_filter(&value)?,
                    other => return Err(format!("unknown field `{other}`")),
                };
                filters.push(filter);
            }
        }
    }
    Ok(SearchQuery { filters })
}

fn read_quoted(chars: &[char], start: usize) -> Result<(String, usize), String> {
    let mut i = start + 1;
    let mut out = String::new();
    let mut closed = false;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' && i + 1 < chars.len() {
            i += 1;
            out.push(chars[i]);
            i += 1;
            continue;
        }
        if c == '"' {
            closed = true;
            i += 1;
            break;
        }
        out.push(c);
        i += 1;
    }
    if !closed {
        return Err("unterminated quote in query".into());
    }
    Ok((out, i))
}

fn parse_cmc_comparator(value: &str) -> Option<(CmpOp, String)> {
    for prefix in ["cmc", "mv"] {
        if let Some(rest) = value.strip_prefix(prefix) {
            if let Some(num) = rest.strip_prefix(">=") {
                return Some((CmpOp::Gte, num.to_string()));
            }
            if let Some(num) = rest.strip_prefix("<=") {
                return Some((CmpOp::Lte, num.to_string()));
            }
            if let Some(num) = rest.strip_prefix('>') {
                return Some((CmpOp::Gt, num.to_string()));
            }
            if let Some(num) = rest.strip_prefix('<') {
                return Some((CmpOp::Lt, num.to_string()));
            }
            if let Some(num) = rest.strip_prefix('=') {
                return Some((CmpOp::Eq, num.to_string()));
            }
        }
    }
    None
}

fn parse_cmc_number(raw: &str) -> Result<f64, String> {
    let v: f64 = raw.parse().map_err(|_| format!("bad cmc value `{raw}`"))?;
    if !v.is_finite() || v < 0.0 {
        return Err(format!("bad cmc value `{raw}`"));
    }
    Ok(v)
}

fn parse_cmc_filter(value: &str) -> Result<Filter, String> {
    let (op, rest) = if let Some(r) = value.strip_prefix(">=") {
        (CmpOp::Gte, r)
    } else if let Some(r) = value.strip_prefix("<=") {
        (CmpOp::Lte, r)
    } else if let Some(r) = value.strip_prefix('>') {
        (CmpOp::Gt, r)
    } else if let Some(r) = value.strip_prefix('<') {
        (CmpOp::Lt, r)
    } else if let Some(r) = value.strip_prefix('=') {
        (CmpOp::Eq, r)
    } else {
        (CmpOp::Eq, value)
    };
    Ok(Filter::Cmc(op, parse_cmc_number(rest)?))
}

pub fn card_matches(card: &Card, query: &SearchQuery) -> bool {
    query.filters.iter().all(|f| filter_matches(card, f))
}

fn filter_matches(card: &Card, filter: &Filter) -> bool {
    match filter {
        Filter::Any(term) => {
            let t = term.to_ascii_lowercase();
            card.name.to_ascii_lowercase().contains(&t)
                || card.type_line.to_ascii_lowercase().contains(&t)
                || card.oracle_text.to_ascii_lowercase().contains(&t)
        }
        Filter::Name(v) => card.name.to_ascii_lowercase().contains(&v.to_ascii_lowercase()),
        Filter::Type(v) => card.type_line.to_ascii_lowercase().contains(&v.to_ascii_lowercase()),
        Filter::Set(v) => card.set_code.eq_ignore_ascii_case(v),
        Filter::Rarity(v) => card.rarity.eq_ignore_ascii_case(v),
        Filter::Color(v) => color_matches(&card.colors, v),
        Filter::Identity(v) => color_matches(&card.color_identity, v),
        Filter::Text(v) => card.oracle_text.to_ascii_lowercase().contains(&v.to_ascii_lowercase()),
        Filter::Cmc(op, value) => match op {
            CmpOp::Eq => (card.cmc - value).abs() < 1e-9,
            CmpOp::Gt => card.cmc > *value + 1e-9,
            CmpOp::Gte => card.cmc + 1e-9 >= *value,
            CmpOp::Lt => card.cmc < *value - 1e-9,
            CmpOp::Lte => card.cmc <= *value + 1e-9,
        },
    }
}

fn color_matches(colors: &[String], raw: &str) -> bool {
    let v = raw.trim().to_ascii_lowercase();
    match v.as_str() {
        "colorless" | "c" | "none" => colors.is_empty(),
        "multicolor" | "multi" | "m" => colors.len() > 1,
        other => {
            let wanted: Vec<String> = other
                .chars()
                .filter(|c| !c.is_whitespace())
                .map(|c| c.to_ascii_uppercase().to_string())
                .collect();
            if wanted.is_empty() {
                return false;
            }
            wanted.iter().any(|w| colors.iter().any(|c| c == w))
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SearchResult {
    pub total: usize,
    pub limit: usize,
    pub offset: usize,
    pub cards: Vec<Card>,
}

pub fn run_search(cards: &[Card], query: &SearchQuery, limit: usize, offset: usize) -> Result<SearchResult, String> {
    if limit == 0 || limit > 200 {
        return Err("limit must be between 1 and 200".into());
    }
    let mut matched: Vec<Card> = cards.iter().filter(|c| card_matches(c, query)).cloned().collect();
    matched.sort_by(|a, b| {
        (a.name.to_ascii_lowercase(), a.set_code.clone(), a.collector_number.clone()).cmp(&(
            b.name.to_ascii_lowercase(),
            b.set_code.clone(),
            b.collector_number.clone(),
        ))
    });
    let total = matched.len();
    let page = matched.into_iter().skip(offset).take(limit).collect();
    Ok(SearchResult { total, limit, offset, cards: page })
}

// ---------------------------------------------------------------------------
// Deck import/export + stats + legality
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeckLine {
    pub name: String,
    #[serde(default)]
    pub set_code: String,
    #[serde(default)]
    pub collector_number: String,
    pub qty: i64,
    pub board: String,
    #[serde(default)]
    pub foil: bool,
    #[serde(default)]
    pub etched: bool,
    #[serde(default = "default_condition")]
    pub condition: String,
}

pub fn default_condition() -> String {
    "NM".into()
}

pub fn normalize_board(raw: &str) -> Result<String, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "main" | "mainboard" | "deck" => Ok("main".into()),
        "side" | "sideboard" | "sb" => Ok("side".into()),
        "commander" | "cmd" => Ok("commander".into()),
        other => Err(format!("unknown deck board `{other}`")),
    }
}

pub fn detect_deck_format(raw: &str) -> &'static str {
    let text = raw.trim_start_matches('\u{feff}');
    let first = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("//"))
        .unwrap_or("");
    let first_low = first.to_ascii_lowercase();
    if first.contains(',') && first_low.contains("name") && (first_low.contains("count") || first_low.contains("quantity")) {
        return "moxfield";
    }
    if text.lines().any(|l| {
        let t = l.trim();
        t.chars().next().map_or(false, |c| c.is_ascii_digit())
            && t.contains('(')
            && t.rfind(')').map_or(false, |p| t[p + 1..].trim().chars().all(|c| c.is_ascii_alphanumeric()) && !t[p + 1..].trim().is_empty())
    }) {
        return "mtga";
    }
    if first_low == "deck"
        || first_low == "sideboard"
        || text.lines().any(|l| l.trim().to_ascii_lowercase().starts_with("sb:"))
    {
        return "mtgo";
    }
    "plain"
}

pub fn parse_deck_text(raw: &str, format_hint: &str) -> Result<Vec<DeckLine>, String> {
    let hint = format_hint.trim().to_ascii_lowercase();
    let format = if hint.is_empty() || hint == "auto" {
        detect_deck_format(raw).to_string()
    } else {
        hint
    };
    let lines = match format.as_str() {
        "mtga" => parse_mtga_deck(raw)?,
        "mtgo" => parse_mtgo_deck(raw)?,
        "moxfield" => parse_moxfield_deck(raw)?,
        "plain" | "txt" | "text" => parse_plain_deck(raw)?,
        other => return Err(format!("unknown deck format `{other}`")),
    };
    if lines.is_empty() {
        return Err("deck contains no cards".into());
    }
    Ok(lines)
}

fn strip_comment(line: &str) -> &str {
    let t = line.trim();
    if t.starts_with('#') || t.starts_with("//") {
        ""
    } else {
        t
    }
}

fn parse_deck_qty_name(rest: &str, allow_x: bool) -> Result<(i64, String), String> {
    let t = rest.trim();
    let mut parts = t.splitn(2, char::is_whitespace);
    let qty_raw = parts.next().unwrap_or("");
    let qty_str = if allow_x {
        qty_raw.trim_end_matches(['x', 'X'])
    } else {
        qty_raw
    };
    let qty: i64 = qty_str
        .parse()
        .map_err(|_| format!("bad deck line `{t}`: expected `N Card Name`"))?;
    if qty <= 0 {
        return Err(format!("bad deck line `{t}`: quantity must be positive"));
    }
    let name = parts.next().unwrap_or("").trim().to_string();
    if name.is_empty() {
        return Err(format!("bad deck line `{t}`: missing card name"));
    }
    Ok((qty, name))
}

fn parse_mtga_deck(raw: &str) -> Result<Vec<DeckLine>, String> {
    let mut board = "main".to_string();
    let mut out = Vec::new();
    for (idx, raw_line) in raw.lines().enumerate() {
        let line = strip_comment(raw_line);
        if line.is_empty() {
            continue;
        }
        let low = line.to_ascii_lowercase();
        if low == "deck" {
            board = "main".into();
            continue;
        }
        if low == "sideboard" {
            board = "side".into();
            continue;
        }
        if low == "commander" {
            board = "commander".into();
            continue;
        }
        let first = line.split_whitespace().next().unwrap_or("");
        if first.parse::<i64>().is_err() {
            return Err(format!("mtga line {}: expected quantity first: `{line}`", idx + 1));
        }
        let (qty, rest) = {
            let mut sp = line.splitn(2, char::is_whitespace);
            let q: i64 = sp
                .next()
                .unwrap_or("")
                .parse()
                .map_err(|_| format!("mtga line {}: bad quantity", idx + 1))?;
            (q, sp.next().unwrap_or("").trim().to_string())
        };
        if qty <= 0 {
            return Err(format!("mtga line {}: quantity must be positive", idx + 1));
        }
        let (name, set_code, collector_number) = if let Some(open) = rest.rfind('(') {
            let close = rest[open + 1..]
                .find(')')
                .map(|p| open + 1 + p)
                .ok_or_else(|| format!("mtga line {}: unterminated `(`", idx + 1))?;
            let name = rest[..open].trim().to_string();
            let set_code = rest[open + 1..close].trim().to_ascii_uppercase();
            let collector_number = rest[close + 1..].trim().to_string();
            (name, set_code, collector_number)
        } else {
            (rest, String::new(), String::new())
        };
        if name.is_empty() {
            return Err(format!("mtga line {}: missing card name", idx + 1));
        }
        out.push(DeckLine {
            name,
            set_code,
            collector_number,
            qty,
            board: board.clone(),
            foil: false,
            etched: false,
            condition: "NM".into(),
        });
    }
    Ok(out)
}

fn parse_mtgo_deck(raw: &str) -> Result<Vec<DeckLine>, String> {
    let mut board = "main".to_string();
    let mut out = Vec::new();
    for (idx, raw_line) in raw.lines().enumerate() {
        let line = strip_comment(raw_line);
        if line.is_empty() {
            continue;
        }
        let low = line.to_ascii_lowercase();
        if low == "deck" {
            board = "main".into();
            continue;
        }
        if low == "sideboard" {
            board = "side".into();
            continue;
        }
        if low == "commander" {
            board = "commander".into();
            continue;
        }
        let (line_board, body) = if let Some(rest) = low.strip_prefix("sb:") {
            let _ = rest;
            ("side".to_string(), line[3..].trim())
        } else if let Some(rest) = low.strip_prefix("cmdr:") {
            let _ = rest;
            ("commander".to_string(), line[5..].trim())
        } else {
            (board.clone(), line)
        };
        let (qty, name) = parse_deck_qty_name(body, true)
            .map_err(|e| format!("mtgo line {}: {e}", idx + 1))?;
        out.push(DeckLine {
            name,
            set_code: String::new(),
            collector_number: String::new(),
            qty,
            board: line_board,
            foil: false,
            etched: false,
            condition: "NM".into(),
        });
    }
    Ok(out)
}

fn parse_plain_deck(raw: &str) -> Result<Vec<DeckLine>, String> {
    let mut board = "main".to_string();
    let mut out = Vec::new();
    for (idx, raw_line) in raw.lines().enumerate() {
        let line = strip_comment(raw_line);
        if line.is_empty() {
            continue;
        }
        let low = line.to_ascii_lowercase();
        if low == "deck" {
            board = "main".into();
            continue;
        }
        if low == "sideboard" {
            board = "side".into();
            continue;
        }
        if low == "commander" {
            board = "commander".into();
            continue;
        }
        let (line_board, body) = if low.starts_with("sb:") {
            ("side".to_string(), line[3..].trim())
        } else if low.starts_with("cmdr:") {
            ("commander".to_string(), line[5..].trim())
        } else {
            (board.clone(), line)
        };
        let (qty, name) = parse_deck_qty_name(body, true)
            .map_err(|e| format!("plain line {}: {e}", idx + 1))?;
        out.push(DeckLine {
            name,
            set_code: String::new(),
            collector_number: String::new(),
            qty,
            board: line_board,
            foil: false,
            etched: false,
            condition: "NM".into(),
        });
    }
    Ok(out)
}

fn parse_moxfield_deck(raw: &str) -> Result<Vec<DeckLine>, String> {
    let text = raw.trim_start_matches('\u{feff}');
    let mut rdr = csv::ReaderBuilder::new()
        .has_headers(true)
        .flexible(true)
        .from_reader(text.as_bytes());
    let headers: Vec<String> = rdr
        .headers()
        .map_err(|e| format!("bad moxfield deck CSV header: {e}"))?
        .iter()
        .map(norm_header)
        .collect();
    let col = |aliases: &[&str]| headers.iter().position(|h| aliases.contains(&h.as_str()));
    let name_i = col(&["name", "card"]).ok_or_else(|| "moxfield deck CSV requires Name".to_string())?;
    let count_i = col(&["count", "quantity", "qty"]).ok_or_else(|| "moxfield deck CSV requires Count".to_string())?;
    let set_i = col(&["set code", "set", "edition"]);
    let num_i = col(&["collector number", "collector", "number"]);
    let board_i = col(&["board", "section"]);
    let foil_i = col(&["foil"]);
    let etched_i = col(&["etched", "etching"]);
    let cond_i = col(&["condition"]);
    let mut out = Vec::new();
    for (idx, rec) in rdr.records().enumerate() {
        let rec = rec.map_err(|e| format!("moxfield row {}: {e}", idx + 2))?;
        if rec.iter().all(|f| f.trim().is_empty()) {
            continue;
        }
        let get = |i: Option<usize>| i.and_then(|i| rec.get(i)).unwrap_or("").trim().to_string();
        let name = get(Some(name_i));
        if name.is_empty() {
            return Err(format!("moxfield row {}: empty card name", idx + 2));
        }
        let qty: i64 = get(Some(count_i))
            .parse()
            .map_err(|_| format!("moxfield row {}: bad count", idx + 2))?;
        if qty <= 0 {
            return Err(format!("moxfield row {}: count must be positive", idx + 2));
        }
        let board = normalize_board(&get(board_i)).map_err(|e| format!("moxfield row {}: {e}", idx + 2))?;
        out.push(DeckLine {
            name,
            set_code: get(set_i).to_ascii_uppercase(),
            collector_number: get(num_i),
            qty,
            board,
            foil: parse_bool(&get(foil_i)).map_err(|e| format!("moxfield row {}: {e}", idx + 2))?,
            etched: parse_bool(&get(etched_i)).map_err(|e| format!("moxfield row {}: {e}", idx + 2))?,
            condition: normalize_condition(&get(cond_i)).map_err(|e| format!("moxfield row {}: {e}", idx + 2))?,
        });
    }
    Ok(out)
}

fn sorted_deck_lines(lines: &[DeckLine]) -> Vec<DeckLine> {
    let board_rank = |b: &str| match b {
        "commander" => 0,
        "main" => 1,
        "side" => 2,
        _ => 3,
    };
    let mut sorted = lines.to_vec();
    sorted.sort_by(|a, b| {
        (board_rank(&a.board), a.name.to_ascii_lowercase(), &a.set_code, &a.collector_number)
            .cmp(&(board_rank(&b.board), b.name.to_ascii_lowercase(), &b.set_code, &b.collector_number))
    });
    sorted
}

pub fn render_deck(format: &str, lines: &[DeckLine]) -> Result<String, String> {
    let fmt = format.trim().to_ascii_lowercase();
    let sorted = sorted_deck_lines(lines);
    let mut out = String::new();
    match fmt.as_str() {
        "plain" | "txt" | "text" => {
            for l in sorted.iter().filter(|l| l.board == "commander") {
                out.push_str(&format!("CMDR: {} {}\n", l.qty, l.name));
            }
            for l in sorted.iter().filter(|l| l.board == "main") {
                out.push_str(&format!("{} {}\n", l.qty, l.name));
            }
            let side: Vec<&DeckLine> = sorted.iter().filter(|l| l.board == "side").collect();
            if !side.is_empty() {
                out.push_str("\nSideboard\n");
                for l in side {
                    out.push_str(&format!("{} {}\n", l.qty, l.name));
                }
            }
        }
        "mtgo" => {
            out.push_str("Deck\n");
            for l in sorted.iter().filter(|l| l.board == "main") {
                out.push_str(&format!("{} {}\n", l.qty, l.name));
            }
            let cmdr: Vec<&DeckLine> = sorted.iter().filter(|l| l.board == "commander").collect();
            if !cmdr.is_empty() {
                out.push_str("\nCommander\n");
                for l in cmdr {
                    out.push_str(&format!("{} {}\n", l.qty, l.name));
                }
            }
            let side: Vec<&DeckLine> = sorted.iter().filter(|l| l.board == "side").collect();
            if !side.is_empty() {
                out.push_str("\nSideboard\n");
                for l in side {
                    out.push_str(&format!("{} {}\n", l.qty, l.name));
                }
            }
        }
        "mtga" => {
            let cmdr: Vec<&DeckLine> = sorted.iter().filter(|l| l.board == "commander").collect();
            if !cmdr.is_empty() {
                out.push_str("Commander\n");
                for l in cmdr {
                    out.push_str(&format!("{} {}\n", l.qty, l.name));
                }
                out.push('\n');
            }
            out.push_str("Deck\n");
            for l in sorted.iter().filter(|l| l.board == "main") {
                out.push_str(&mtga_line(l));
            }
            let side: Vec<&DeckLine> = sorted.iter().filter(|l| l.board == "side").collect();
            if !side.is_empty() {
                out.push_str("\nSideboard\n");
                for l in side {
                    out.push_str(&mtga_line(l));
                }
            }
        }
        "moxfield" => {
            out.push_str("Count,Name,Set code,Collector number,Board\n");
            for l in &sorted {
                out.push_str(&format!(
                    "{},{},{},{},{}\n",
                    l.qty,
                    csv_field(&l.name),
                    l.set_code,
                    l.collector_number,
                    l.board
                ));
            }
        }
        other => return Err(format!("unknown deck format `{other}`")),
    }
    Ok(out)
}

fn mtga_line(l: &DeckLine) -> String {
    if l.set_code.is_empty() {
        format!("{} {}\n", l.qty, l.name)
    } else if l.collector_number.is_empty() {
        format!("{} {} ({})\n", l.qty, l.name, l.set_code)
    } else {
        format!("{} {} ({}) {}\n", l.qty, l.name, l.set_code, l.collector_number)
    }
}

// Deck stats
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DeckStats {
    pub total_cards: i64,
    pub main_count: i64,
    pub sideboard_count: i64,
    pub commander_count: i64,
    pub unique_cards: usize,
    pub lands: i64,
    pub nonlands: i64,
    pub creatures: i64,
    pub spells: i64,
    pub average_cmc: f64,
    pub curve: Vec<i64>,
    pub types: BTreeMap<String, i64>,
    pub colors: BTreeMap<String, i64>,
}

pub fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn catalogue_lookup<'a>(name: &str, set_code: &str, collector: &str, cards: &'a [Card]) -> Option<&'a Card> {
    if !set_code.is_empty() {
        if let Some(c) = cards.iter().find(|c| {
            c.name.eq_ignore_ascii_case(name)
                && c.set_code.eq_ignore_ascii_case(set_code)
                && (collector.is_empty() || c.collector_number == collector)
        }) {
            return Some(c);
        }
    }
    cards.iter().find(|c| c.name.eq_ignore_ascii_case(name))
}

fn primary_type(type_line: &str) -> &'static str {
    let t = type_line.to_ascii_lowercase();
    for kind in ["planeswalker", "creature", "land", "instant", "sorcery", "artifact", "enchantment"] {
        if t.contains(kind) {
            return match kind {
                "planeswalker" => "Planeswalker",
                "creature" => "Creature",
                "land" => "Land",
                "instant" => "Instant",
                "sorcery" => "Sorcery",
                "artifact" => "Artifact",
                _ => "Enchantment",
            };
        }
    }
    "Other"
}

pub fn is_land(card: &Card) -> bool {
    card.type_line.to_ascii_lowercase().contains("land")
}

pub fn is_basic_land_name(name: &str) -> bool {
    BASIC_LAND_NAMES.contains(&name.trim().to_ascii_lowercase().as_str())
}

pub fn compute_deck_stats(lines: &[DeckLine], cards: &[Card]) -> Result<DeckStats, String> {
    let mut total = 0i64;
    let mut main_count = 0i64;
    let mut side_count = 0i64;
    let mut commander_count = 0i64;
    let mut unique = BTreeSet::new();
    let mut lands = 0i64;
    let mut nonlands = 0i64;
    let mut creatures = 0i64;
    let mut curve = vec![0i64; 8];
    let mut types: BTreeMap<String, i64> = BTreeMap::new();
    let mut colors: BTreeMap<String, i64> = BTreeMap::new();
    let mut cmc_sum = 0.0f64;
    for line in lines {
        let card = catalogue_lookup(&line.name, &line.set_code, &line.collector_number, cards)
            .ok_or_else(|| format!("unknown_card: `{}` is not in the catalogue", line.name))?;
        unique.insert(card.name.to_ascii_lowercase());
        total += line.qty;
        match line.board.as_str() {
            "main" => {
                main_count += line.qty;
                if is_land(card) {
                    lands += line.qty;
                } else {
                    nonlands += line.qty;
                    cmc_sum += card.cmc * line.qty as f64;
                    let bucket = if card.cmc >= 7.0 { 7 } else { card.cmc.floor().max(0.0) as usize };
                    curve[bucket.min(7)] += line.qty;
                    if card.type_line.to_ascii_lowercase().contains("creature") {
                        creatures += line.qty;
                    }
                    for color in &card.colors {
                        *colors.entry(color.clone()).or_insert(0) += line.qty;
                    }
                    if card.colors.is_empty() {
                        *colors.entry("C".into()).or_insert(0) += line.qty;
                    }
                }
                *types.entry(primary_type(&card.type_line).to_string()).or_insert(0) += line.qty;
            }
            "side" => side_count += line.qty,
            "commander" => commander_count += line.qty,
            other => return Err(format!("unknown board `{other}`")),
        }
    }
    let average_cmc = if nonlands > 0 {
        round2(cmc_sum / nonlands as f64)
    } else {
        0.0
    };
    let spells = nonlands - creatures;
    Ok(DeckStats {
        total_cards: total,
        main_count,
        sideboard_count: side_count,
        commander_count,
        unique_cards: unique.len(),
        lands,
        nonlands,
        creatures,
        spells,
        average_cmc,
        curve,
        types,
        colors,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LegalityIssue {
    pub code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<String>,
    pub details: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LegalityReport {
    pub format: String,
    pub legal: bool,
    pub main_count: i64,
    pub sideboard_count: i64,
    pub commander_count: i64,
    pub issues: Vec<LegalityIssue>,
}

pub fn check_legality(format: &FormatDef, deck_commander: Option<&str>, lines: &[DeckLine], cards: &[Card]) -> LegalityReport {
    let mut issues = Vec::new();
    let mut main_count = 0i64;
    let mut side_count = 0i64;
    let mut commander_count = 0i64;
    let mut copies: BTreeMap<String, i64> = BTreeMap::new();
    let mut display_names: BTreeMap<String, String> = BTreeMap::new();
    let mut resolved: Vec<(&DeckLine, &Card)> = Vec::new();
    let banned: BTreeSet<String> = format.banned.iter().map(|b| b.to_ascii_lowercase()).collect();
    let allowed: BTreeSet<String> = format.allowed_sets.iter().map(|s| s.to_ascii_uppercase()).collect();
    for line in lines {
        match line.board.as_str() {
            "main" => main_count += line.qty,
            "side" => side_count += line.qty,
            "commander" => commander_count += line.qty,
            other => issues.push(LegalityIssue {
                code: "unknown_board".into(),
                card: Some(line.name.clone()),
                details: format!("unknown board `{other}`"),
            }),
        }
        match catalogue_lookup(&line.name, &line.set_code, &line.collector_number, cards) {
            Some(card) => {
                resolved.push((line, card));
                let key = card.name.to_ascii_lowercase();
                *copies.entry(key.clone()).or_insert(0) += line.qty;
                display_names.entry(key).or_insert_with(|| card.name.clone());
            }
            None => issues.push(LegalityIssue {
                code: "unknown_card".into(),
                card: Some(line.name.clone()),
                details: format!("`{}` is not in the catalogue", line.name),
            }),
        }
    }
    // Size checks.
    if format.singleton {
        let size = main_count + commander_count;
        if size != format.min_deck_size {
            issues.push(LegalityIssue {
                code: "deck_size".into(),
                card: None,
                details: format!("expected exactly {} cards including commander, got {}", format.min_deck_size, size),
            });
        }
    } else if main_count < format.min_deck_size {
        issues.push(LegalityIssue {
            code: "deck_size".into(),
            card: None,
            details: format!("main deck has {} cards, minimum is {}", main_count, format.min_deck_size),
        });
    }
    if side_count > format.max_sideboard {
        issues.push(LegalityIssue {
            code: "sideboard_size".into(),
            card: None,
            details: format!("sideboard has {} cards, maximum is {}", side_count, format.max_sideboard),
        });
    }
    if format.require_commander {
        if commander_count != 1 {
            issues.push(LegalityIssue {
                code: "missing_commander".into(),
                card: deck_commander.map(str::to_string),
                details: format!("commander board has {} cards, expected 1", commander_count),
            });
        }
    }
    for (_, card) in &resolved {
        let key = card.name.to_ascii_lowercase();
        if banned.contains(&key) {
            issues.push(LegalityIssue {
                code: "banned".into(),
                card: Some(card.name.clone()),
                details: format!("{} is banned in {}", card.name, format.name),
            });
        }
        if !allowed.is_empty() && !allowed.contains(&card.set_code.to_ascii_uppercase()) {
            issues.push(LegalityIssue {
                code: "not_in_format".into(),
                card: Some(card.name.clone()),
                details: format!("set {} is not allowed in {}", card.set_code, format.name),
            });
        }
        if !is_basic_land_name(&card.name) {
            let max_copies = if format.singleton { 1 } else { format.max_copies };
            let count = copies.get(&key).copied().unwrap_or(0);
            if count > max_copies {
                issues.push(LegalityIssue {
                    code: "too_many_copies".into(),
                    card: Some(card.name.clone()),
                    details: format!("{} copies of {} (maximum {})", count, card.name, max_copies),
                });
            }
        }
    }
    // Commander color identity check.
    if format.require_commander {
        let commander_card = resolved
            .iter()
            .find(|(l, _)| l.board == "commander")
            .map(|(_, c)| *c);
        if let Some(cmd) = commander_card {
            for (line, card) in &resolved {
                if line.board == "commander" {
                    continue;
                }
                let off: Vec<&String> = card
                    .color_identity
                    .iter()
                    .filter(|c| !cmd.color_identity.iter().any(|x| x == *c))
                    .collect();
                if !off.is_empty() {
                    issues.push(LegalityIssue {
                        code: "off_color_identity".into(),
                        card: Some(card.name.clone()),
                        details: format!(
                            "{} has color identity outside commander {} ({:?})",
                            card.name, cmd.name, off
                        ),
                    });
                }
            }
        }
    }
    // Deduplicate identical issues and sort deterministically.
    issues.sort_by(|a, b| (a.code.clone(), a.card.clone(), a.details.clone()).cmp(&(b.code.clone(), b.card.clone(), b.details.clone())));
    issues.dedup();
    let _ = display_names;
    LegalityReport {
        format: format.name.clone(),
        legal: issues.is_empty(),
        main_count,
        sideboard_count: side_count,
        commander_count,
        issues,
    }
}

// ---------------------------------------------------------------------------
// Sealed generator/builder
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SealedCard {
    pub name: String,
    pub set_code: String,
    pub collector_number: String,
    pub rarity: String,
    pub qty: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SealedPool {
    pub set_code: String,
    pub seed: u64,
    pub seed_input: String,
    pub boosters: Vec<Vec<SealedCard>>,
    pub cards: Vec<SealedCard>,
    pub total_cards: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SealedDeckPlan {
    pub pool: SealedPool,
    pub main: Vec<SealedCard>,
    pub total_cards: i64,
}

struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self { state: seed }
    }
    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

pub fn seed_to_u64(seed: &str) -> u64 {
    let trimmed = seed.trim();
    if let Ok(v) = trimmed.parse::<u64>() {
        return v;
    }
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for b in trimmed.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn rarity_rank(rarity: &str) -> u8 {
    match rarity {
        "mythic" => 4,
        "rare" => 3,
        "uncommon" => 2,
        "common" => 1,
        _ => 0,
    }
}

fn sealed_slot_pool<'a>(set_cards: &[&'a Card], slot: &str) -> Vec<&'a Card> {
    let filtered: Vec<&Card> = match slot {
        "common" => set_cards
            .iter()
            .copied()
            .filter(|c| c.rarity == "common" && !is_land(c))
            .collect(),
        "uncommon" => set_cards.iter().copied().filter(|c| c.rarity == "uncommon").collect(),
        "rare" => set_cards
            .iter()
            .copied()
            .filter(|c| c.rarity == "rare" || c.rarity == "mythic")
            .collect(),
        "land" => set_cards.iter().copied().filter(|c| is_land(c)).collect(),
        _ => Vec::new(),
    };
    if filtered.is_empty() {
        set_cards.to_vec()
    } else {
        filtered
    }
}

pub fn sealed_generate(cards: &[Card], set_code: &str, seed_input: &str, boosters: u32) -> Result<SealedPool, String> {
    if boosters == 0 || boosters > 12 {
        return Err("boosters must be between 1 and 12".into());
    }
    let set = set_code.trim().to_ascii_uppercase();
    if set.is_empty() {
        return Err("set code is required".into());
    }
    let mut set_cards: Vec<&Card> = cards.iter().filter(|c| c.set_code.eq_ignore_ascii_case(&set)).collect();
    if set_cards.is_empty() {
        return Err(format!("unknown set `{set}` in catalogue"));
    }
    set_cards.sort_by(|a, b| (a.name.to_ascii_lowercase(), &a.collector_number).cmp(&(b.name.to_ascii_lowercase(), &b.collector_number)));
    let mut rng = SplitMix64::new(seed_to_u64(seed_input));
    let slots: [(&str, usize); 4] = [("common", 10), ("uncommon", 3), ("rare", 1), ("land", 1)];
    let mut booster_list = Vec::new();
    for _ in 0..boosters {
        let mut booster = Vec::new();
        for (slot_name, count) in slots {
            let pool = sealed_slot_pool(&set_cards, slot_name);
            for _ in 0..count {
                let idx = (rng.next_u64() % pool.len() as u64) as usize;
                let c = pool[idx];
                booster.push(SealedCard {
                    name: c.name.clone(),
                    set_code: c.set_code.clone(),
                    collector_number: c.collector_number.clone(),
                    rarity: c.rarity.clone(),
                    qty: 1,
                });
            }
        }
        booster_list.push(booster);
    }
    // Group identical printings into pool lines.
    let mut counts: BTreeMap<(String, String, String), (String, String, i64)> = BTreeMap::new();
    for booster in &booster_list {
        for c in booster {
            let key = (c.name.to_ascii_lowercase(), c.set_code.clone(), c.collector_number.clone());
            let entry = counts
                .entry(key)
                .or_insert_with(|| (c.name.clone(), c.rarity.clone(), 0));
            entry.2 += 1;
        }
    }
    // Recover the printing metadata from the set cards using name/set/collector.
    let mut sorted_cards: Vec<SealedCard> = counts
        .into_iter()
        .map(|((_, set, col), (name, rarity, qty))| {
            let c = cards
                .iter()
                .find(|x| x.name == name && x.set_code == set && x.collector_number == col)
                .or_else(|| cards.iter().find(|x| x.name == name));
            SealedCard {
                set_code: c.map(|c| c.set_code.clone()).unwrap_or(set),
                collector_number: c.map(|c| c.collector_number.clone()).unwrap_or(col),
                name,
                rarity,
                qty,
            }
        })
        .collect();
    sorted_cards.sort_by(|a, b| (a.name.to_ascii_lowercase(), &a.set_code, &a.collector_number).cmp(&(b.name.to_ascii_lowercase(), &b.set_code, &b.collector_number)));
    let total_cards = (boosters as i64) * 15;
    Ok(SealedPool {
        set_code: set,
        seed: seed_to_u64(seed_input),
        seed_input: seed_input.to_string(),
        boosters: booster_list,
        cards: sorted_cards,
        total_cards,
    })
}

pub fn sealed_build_plan(cards: &[Card], set_code: &str, seed_input: &str, boosters: u32) -> Result<SealedDeckPlan, String> {
    let pool = sealed_generate(cards, set_code, seed_input, boosters)?;
    let mut nonlands: Vec<SealedCard> = Vec::new();
    let mut lands: Vec<SealedCard> = Vec::new();
    for c in &pool.cards {
        let card = cards
            .iter()
            .find(|x| x.name.eq_ignore_ascii_case(&c.name))
            .ok_or_else(|| format!("unknown_card: `{}`", c.name))?;
        if is_land(card) {
            lands.push(c.clone());
        } else {
            nonlands.push(c.clone());
        }
    }
    let cmc_of = |name: &str| -> f64 {
        cards
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(name))
            .map(|c| c.cmc)
            .unwrap_or(0.0)
    };
    nonlands.sort_by(|a, b| {
        (
            std::cmp::Reverse(rarity_rank(&a.rarity)),
            cmc_of(&a.name) as i64,
            a.name.to_ascii_lowercase(),
            &a.collector_number,
        )
            .cmp(&(
                std::cmp::Reverse(rarity_rank(&b.rarity)),
                cmc_of(&b.name) as i64,
                b.name.to_ascii_lowercase(),
                &b.collector_number,
            ))
    });
    lands.sort_by(|a, b| (a.name.to_ascii_lowercase(), &a.collector_number).cmp(&(b.name.to_ascii_lowercase(), &b.collector_number)));
    let target_total = 40i64.min(pool.total_cards);
    let mut selected: BTreeMap<(String, String, String), (SealedCard, i64)> = BTreeMap::new();
    let mut chosen = 0i64;
    let take = |c: &SealedCard,
                    cap: i64,
                    chosen: &mut i64,
                    selected: &mut BTreeMap<(String, String, String), (SealedCard, i64)>| {
        let remaining = cap - *chosen;
        if remaining <= 0 {
            return;
        }
        let n = c.qty.min(remaining);
        if n <= 0 {
            return;
        }
        let key = (c.name.to_ascii_lowercase(), c.set_code.clone(), c.collector_number.clone());
        let entry = selected.entry(key).or_insert_with(|| (c.clone(), 0));
        entry.1 += n;
        *chosen += n;
    };
    for c in &nonlands {
        take(c, 23, &mut chosen, &mut selected);
    }
    for c in &lands {
        take(c, target_total, &mut chosen, &mut selected);
    }
    for c in &nonlands {
        take(c, target_total, &mut chosen, &mut selected);
    }
    let mut main: Vec<SealedCard> = selected
        .into_values()
        .map(|(mut card, qty)| {
            card.qty = qty;
            card
        })
        .collect();
    main.sort_by(|a, b| (a.name.to_ascii_lowercase(), &a.set_code).cmp(&(b.name.to_ascii_lowercase(), &b.set_code)));
    let total_cards = main.iter().map(|c| c.qty).sum();
    Ok(SealedDeckPlan {
        pool,
        main,
        total_cards,
    })
}

// ---------------------------------------------------------------------------
// Alerts + trade spec
// ---------------------------------------------------------------------------

pub fn evaluate_alert_state(
    direction: &str,
    threshold_cents: i64,
    last_price_cents: Option<i64>,
    triggered: bool,
    current_cents: i64,
) -> Result<(bool, bool), String> {
    let dir = direction.trim().to_ascii_lowercase();
    let above = match dir.as_str() {
        "above" => true,
        "below" => false,
        other => return Err(format!("unknown alert direction `{other}`")),
    };
    if threshold_cents < 0 {
        return Err("threshold_cents must be non-negative".into());
    }
    let condition = if above {
        current_cents > threshold_cents
    } else {
        current_cents < threshold_cents
    };
    let prev_condition = match last_price_cents {
        Some(p) => {
            if above {
                p > threshold_cents
            } else {
                p < threshold_cents
            }
        }
        None => false,
    };
    let fired = condition && !triggered && !prev_condition;
    let new_triggered = if fired {
        true
    } else if !condition {
        false
    } else {
        triggered
    };
    Ok((fired, new_triggered))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TradeLine {
    pub name: String,
    pub quantity: i64,
}

pub fn parse_trade_spec(raw: &str) -> Result<Vec<TradeLine>, String> {
    let mut out = Vec::new();
    for part in raw.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let (name, qty_raw) = part
            .rsplit_once(':')
            .ok_or_else(|| format!("bad trade item `{part}`; expected `Name:Qty`"))?;
        let name = name.trim();
        if name.is_empty() {
            return Err(format!("bad trade item `{part}`: empty card name"));
        }
        let quantity: i64 = qty_raw
            .trim()
            .parse()
            .map_err(|_| format!("bad trade item `{part}`: bad quantity"))?;
        if quantity <= 0 {
            return Err(format!("bad trade item `{part}`: quantity must be positive"));
        }
        out.push(TradeLine {
            name: name.to_string(),
            quantity,
        });
    }
    if out.is_empty() {
        return Err("trade spec is empty".into());
    }
    Ok(out)
}

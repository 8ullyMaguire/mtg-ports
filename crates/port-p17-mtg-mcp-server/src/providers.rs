//! Provider tool handlers backed only by local fixtures + SQLite.

use crate::app::{tool_ok, App, ToolOutcome};
use crate::engine::*;
use crate::store::{self, Card};
use crate::util::*;
use anyhow::{anyhow, Result};
use serde_json::{json, Value};

pub fn card_payload(card: &Card) -> Value {
    let mut v = card.detail();
    if let Some(m) = v.as_object_mut() {
        m.insert("object".to_string(), json!("card"));
    }
    v
}

pub fn card_line(card: &Card, concise: bool) -> String {
    let price = card
        .raw
        .get("prices")
        .and_then(|p| p.get("usd"))
        .and_then(|v| v.as_str())
        .unwrap_or("n/a");
    if concise {
        format!("{} ({})", card.name(), card.type_line())
    } else {
        format!(
            "{} | {} | {} | {} | ${}",
            card.name(),
            if card.mana_cost().is_empty() { "-" } else { card.mana_cost() },
            card.type_line(),
            card.rarity(),
            price
        )
    }
}

pub fn find_bulk_card(app: &App, name: &str) -> Result<Card> {
    with_conn(app, |conn| {
        let cards = store::load_cards(conn)?;
        find_card_exact(&cards, name).ok_or_else(|| anyhow!("card not found: '{name}'"))
    })
}

pub fn ping(_app: &App, _args: &Value) -> Result<ToolOutcome> {
    Ok(tool_ok("local", json!({"result": "pong", "pong": true}), "pong".to_string()))
}

// ---------------------------------------------------------------------------
// Scryfall tools
// ---------------------------------------------------------------------------

pub fn scryfall_search_cards(app: &App, args: &Value) -> Result<ToolOutcome> {
    let query = arg_str(args, "query")?;
    let page = arg_i64(args, "page", 1)?.max(1) as usize;
    let limit = arg_i64(args, "limit", 30)?;
    let concise = arg_fmt(args)? == "concise";
    let cards = with_conn(app, store::load_cards)?;
    let matches = search_cards(&cards, &query).map_err(|e| anyhow!(e))?;
    let total = matches.len();
    let per_page = if limit <= 0 { total.max(1) } else { limit as usize };
    let start = (page - 1).saturating_mul(per_page);
    let slice: &[Card] = if start >= total { &[] } else { &matches[start..(start + per_page).min(total)] };
    let has_more = start + slice.len() < total;
    let data: Vec<Value> = slice
        .iter()
        .map(|c| if concise { c.slim() } else { card_payload(c) })
        .collect();
    let text = if slice.is_empty() {
        format!("No cards matched query '{query}' (page {page}).")
    } else {
        let mut lines = vec![format!(
            "{} card(s) matched '{}' (page {}, showing {})",
            total, query, page, slice.len()
        )];
        for c in slice {
            lines.push(card_line(c, concise));
        }
        if has_more {
            lines.push(format!("More results available on page {}.", page + 1));
        }
        lines.join("\n")
    };
    Ok(tool_ok(
        "scryfall",
        json!({
            "object": "list",
            "query": query,
            "page": page,
            "limit": per_page,
            "total_cards": total,
            "has_more": has_more,
            "data": data,
        }),
        text,
    ))
}

pub fn scryfall_card_details(app: &App, args: &Value) -> Result<ToolOutcome> {
    let name = arg_str(args, "name")?;
    let fuzzy = arg_bool(args, "fuzzy", false)?;
    let concise = arg_fmt(args)? == "concise";
    let card = with_conn(app, |conn| {
        let cards = store::load_cards(conn)?;
        find_card(&cards, &name, fuzzy)
    })?;
    let text = if concise {
        card_line(&card, true)
    } else {
        format!(
            "{}\nMana cost: {}\nType: {}\nOracle text: {}\nColour identity: {}\nRarity: {}\nSet: {} ({})\nLegal in modern: {}\nEDHREC rank: {}\nPrices: {}",
            card.name(),
            if card.mana_cost().is_empty() { "-" } else { card.mana_cost() },
            card.type_line(),
            card.oracle_text(),
            card.color_identity().join(""),
            card.rarity(),
            card.set_code(),
            card.collector_number(),
            card.legality("modern"),
            card.edhrec_rank().map(|r| r.to_string()).unwrap_or_else(|| "n/a".into()),
            card.prices()
        )
    };
    Ok(tool_ok("scryfall", card_payload(&card), text))
}

pub fn scryfall_card_price(app: &App, args: &Value) -> Result<ToolOutcome> {
    let name = arg_str(args, "name")?;
    let card = find_bulk_card(app, &name)?;
    let prices = card.prices();
    let pick = |k: &str| prices.get(k).cloned().unwrap_or(Value::Null);
    let usd = pick("usd");
    let text = format!(
        "{} — USD: {} | USD foil: {} | EUR: {} | TIX: {} (set {} #{})",
        card.name(),
        usd.as_str().unwrap_or("n/a"),
        prices.get("usd_foil").and_then(|v| v.as_str()).unwrap_or("n/a"),
        prices.get("eur").and_then(|v| v.as_str()).unwrap_or("n/a"),
        prices.get("tix").and_then(|v| v.as_str()).unwrap_or("n/a"),
        card.set_code(),
        card.collector_number()
    );
    Ok(tool_ok(
        "scryfall",
        json!({
            "object": "card_price",
            "name": card.name(),
            "set": card.set_code(),
            "collector_number": card.collector_number(),
            "usd": usd,
            "usd_foil": pick("usd_foil"),
            "usd_etched": pick("usd_etched"),
            "eur": pick("eur"),
            "eur_foil": pick("eur_foil"),
            "tix": pick("tix"),
            "prices": prices,
        }),
        text,
    ))
}

pub fn scryfall_card_rulings(app: &App, args: &Value) -> Result<ToolOutcome> {
    let name = arg_str(args, "name")?;
    let (card, rulings) = with_conn(app, |conn| {
        let cards = store::load_cards(conn)?;
        let card = find_card(&cards, &name, false)?;
        let rulings = store::load_rulings(conn, card.name())?;
        Ok((card, rulings))
    })?;
    let text = if rulings.is_empty() {
        format!("No rulings are present in the local fixture for {}.", card.name())
    } else {
        rulings
            .iter()
            .map(|r| {
                format!(
                    "{} [{}]: {}",
                    r.get("published_at").and_then(|v| v.as_str()).unwrap_or(""),
                    r.get("source").and_then(|v| v.as_str()).unwrap_or(""),
                    r.get("comment").and_then(|v| v.as_str()).unwrap_or("")
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    Ok(tool_ok(
        "scryfall",
        json!({
            "object": "rulings",
            "name": card.name(),
            "oracle_id": card.oracle_id(),
            "rulings": rulings,
            "total_rulings": rulings.len(),
        }),
        text,
    ))
}

pub fn scryfall_set_info(app: &App, args: &Value) -> Result<ToolOutcome> {
    let code = arg_str(args, "set_code")?.trim().to_lowercase();
    let sets = with_conn(app, store::load_sets)?;
    let set = sets
        .iter()
        .find(|s| s.get("code").and_then(|v| v.as_str()).map(|c| c.eq_ignore_ascii_case(&code)).unwrap_or(false))
        .cloned()
        .ok_or_else(|| anyhow!("set not found: '{code}'"))?;
    let text = format!(
        "{} ({}): {} — released {}, {} cards",
        set.get("name").and_then(|v| v.as_str()).unwrap_or(""),
        set.get("code").and_then(|v| v.as_str()).unwrap_or(""),
        set.get("set_type").and_then(|v| v.as_str()).unwrap_or(""),
        set.get("released_at").and_then(|v| v.as_str()).unwrap_or("unknown"),
        set.get("card_count").and_then(|v| v.as_i64()).unwrap_or(0)
    );
    Ok(tool_ok("scryfall", set, text))
}

pub fn scryfall_whats_new(app: &App, args: &Value) -> Result<ToolOutcome> {
    let days = arg_i64(args, "days", 30)?.max(0);
    let set_code = arg_opt_str(args, "set_code")?.map(|s| s.to_lowercase());
    let fmt = match arg_opt_str(args, "format")? {
        Some(f) => Some(normalize_format(&f)?),
        None => None,
    };
    let limit = arg_usize(args, "limit", 30)?;
    let concise = arg_fmt(args)? == "concise";
    let cards = with_conn(app, store::load_cards)?;
    let latest = cards
        .iter()
        .filter_map(|c| parse_date_days(c.released_at()).map(|d| (d, c.released_at().to_string())))
        .max_by_key(|(d, _)| *d);
    let (latest_days, latest_date) = latest.ok_or_else(|| anyhow!("catalogue has no release dates"))?;
    let cutoff = latest_days - days;
    let mut recent: Vec<Card> = cards
        .into_iter()
        .filter(|c| {
            parse_date_days(c.released_at())
                .map(|d| d <= latest_days && d >= cutoff)
                .unwrap_or(false)
        })
        .filter(|c| set_code.as_ref().map(|sc| c.set_code().eq_ignore_ascii_case(sc)).unwrap_or(true))
        .filter(|c| fmt.map(|f| c.legal_in(f)).unwrap_or(true))
        .collect();
    recent.sort_by(|a, b| b.released_at().cmp(a.released_at()).then_with(|| a.name().cmp(b.name())));
    if limit > 0 && recent.len() > limit {
        recent.truncate(limit);
    }
    let data: Vec<Value> = recent
        .iter()
        .map(|c| {
            json!({
                "name": c.name(),
                "set": c.set_code(),
                "set_name": c.raw.get("set_name"),
                "released_at": c.released_at(),
                "rarity": c.rarity(),
                "mana_cost": c.mana_cost(),
                "type_line": c.type_line(),
                "price_usd": c.raw.get("prices").and_then(|p| p.get("usd")),
            })
        })
        .collect();
    let text = if recent.is_empty() {
        format!("No cards released in the last {days} days relative to {latest_date}.")
    } else {
        let mut lines = vec![format!(
            "{} card(s) in the last {} days relative to latest release {}:",
            recent.len(),
            days,
            latest_date
        )];
        for c in &recent {
            lines.push(card_line(c, concise));
        }
        lines.join("\n")
    };
    Ok(tool_ok(
        "scryfall",
        json!({
            "object": "list",
            "reference_date": latest_date,
            "days": days,
            "total_cards": data.len(),
            "data": data,
        }),
        text,
    ))
}

// ---------------------------------------------------------------------------
// Bulk tools
// ---------------------------------------------------------------------------

pub fn bulk_card_lookup(app: &App, args: &Value) -> Result<ToolOutcome> {
    let name = arg_str(args, "name")?;
    let card = find_bulk_card(app, &name)?;
    let text = format!("{}\n{}", card.name(), card.oracle_text());
    Ok(tool_ok(
        "bulk",
        json!({
            "object": "card",
            "lookup": "exact",
            "rate_limit_free": true,
            "card": card_payload(&card),
            "name": card.name(),
            "mana_cost": card.mana_cost(),
            "type_line": card.type_line(),
            "oracle_text": card.oracle_text(),
            "colors": card.colors(),
            "color_identity": card.color_identity(),
            "power": card.power(),
            "toughness": card.toughness(),
            "keywords": card.keywords(),
            "prices": card.prices(),
            "legalities": card.legalities(),
            "edhrec_rank": card.edhrec_rank(),
        }),
        text,
    ))
}

pub fn bulk_card_search(app: &App, args: &Value) -> Result<ToolOutcome> {
    let query = arg_str(args, "query")?;
    let field = arg_opt_str(args, "search_field")?.unwrap_or_else(|| "name".to_string());
    if !["name", "type", "text"].contains(&field.as_str()) {
        return Err(anyhow!("invalid search_field '{field}': expected name, type or text"));
    }
    let limit = arg_usize(args, "limit", 20)?;
    let concise = arg_fmt(args)? == "concise";
    let needle = query.to_lowercase();
    let cards = with_conn(app, store::load_cards)?;
    let mut matched: Vec<Card> = cards
        .into_iter()
        .filter(|c| match field.as_str() {
            "name" => c.name().to_lowercase().contains(&needle),
            "type" => c.type_line().to_lowercase().contains(&needle),
            _ => c.oracle_text().to_lowercase().contains(&needle),
        })
        .collect();
    matched.sort_by(|a, b| a.name().cmp(b.name()));
    let total = matched.len();
    if limit > 0 && matched.len() > limit {
        matched.truncate(limit);
    }
    let data: Vec<Value> = matched.iter().map(|c| c.slim()).collect();
    let text = if matched.is_empty() {
        format!("No bulk cards matched {field} query '{query}'.")
    } else {
        let mut lines = vec![format!("{} match(es) for {field} query '{}':", total, query)];
        for c in &matched {
            lines.push(card_line(c, concise));
        }
        lines.join("\n")
    };
    Ok(tool_ok(
        "bulk",
        json!({
            "object": "list",
            "query": query,
            "search_field": field,
            "total_matches": total,
            "data": data,
        }),
        text,
    ))
}

pub fn bulk_format_legality(app: &App, args: &Value) -> Result<ToolOutcome> {
    let names = arg_string_array(args, "cards")?;
    let fmt = normalize_format(&arg_str(args, "format")?)?;
    let mut results = Vec::with_capacity(names.len());
    let mut lines = Vec::with_capacity(names.len());
    for name in &names {
        match find_bulk_card(app, name) {
            Ok(card) => {
                let legality = card.legality(fmt);
                let legal = matches!(legality.as_str(), "legal" | "restricted");
                lines.push(format!(
                    "{} is {} in {} (legal: {})",
                    card.name(),
                    legality,
                    fmt,
                    if legal { "yes" } else { "no" }
                ));
                results.push(json!({
                    "card_name": card.name(),
                    "format": fmt,
                    "found": true,
                    "legality": legality,
                    "legal": legal,
                    "restricted": legality == "restricted",
                    "banned": legality == "banned",
                }));
            }
            Err(_) => {
                lines.push(format!("{name} not found in the local bulk fixture"));
                results.push(json!({
                    "card_name": name,
                    "format": fmt,
                    "found": false,
                    "legality": "not_found",
                    "legal": false,
                    "restricted": false,
                    "banned": false,
                }));
            }
        }
    }
    Ok(tool_ok(
        "bulk",
        json!({
            "format": fmt,
            "total_cards": results.len(),
            "results": results,
        }),
        lines.join("\n"),
    ))
}

pub fn bulk_format_search(app: &App, args: &Value) -> Result<ToolOutcome> {
    let fmt = normalize_format(&arg_str(args, "format")?)?;
    let query = arg_str(args, "query")?.to_lowercase();
    let identity = match arg_opt_str(args, "color_identity")? {
        Some(v) => Some(parse_color_identity(&v)?),
        None => None,
    };
    let max_price = arg_opt_f64(args, "max_price")?;
    let rarity = arg_opt_str(args, "rarity")?.map(|r| r.to_lowercase());
    let limit = arg_usize(args, "limit", 20)?;
    let concise = arg_fmt(args)? == "concise";
    let cards = with_conn(app, store::load_cards)?;
    let mut matched: Vec<Card> = cards
        .into_iter()
        .filter(|c| {
            c.legal_in(fmt)
                && (c.name().to_lowercase().contains(&query)
                    || c.type_line().to_lowercase().contains(&query)
                    || c.oracle_text().to_lowercase().contains(&query))
                && identity.as_ref().map(|set| identity_from_strings(&c.color_identity()).is_subset(set)).unwrap_or(true)
                && max_price.map(|m| c.price_usd().map(|p| p <= m).unwrap_or(false)).unwrap_or(true)
                && rarity.as_ref().map(|r| c.rarity().eq_ignore_ascii_case(r)).unwrap_or(true)
        })
        .collect();
    matched.sort_by(|a, b| a.name().cmp(b.name()));
    let total = matched.len();
    if limit > 0 && matched.len() > limit {
        matched.truncate(limit);
    }
    let text = if matched.is_empty() {
        format!("No legal cards in {fmt} matched '{query}'.")
    } else {
        let mut lines = vec![format!("{} {fmt}-legal card(s) matched '{}':", total, query)];
        for c in &matched {
            lines.push(card_line(c, concise));
        }
        lines.join("\n")
    };
    Ok(tool_ok(
        "bulk",
        json!({
            "object": "list",
            "format": fmt,
            "query": query,
            "total_cards": total,
            "data": matched.iter().map(|c| c.slim()).collect::<Vec<_>>(),
        }),
        text,
    ))
}

pub fn bulk_format_staples(app: &App, args: &Value) -> Result<ToolOutcome> {
    let fmt = normalize_format(&arg_str(args, "format")?)?;
    let color = arg_opt_str(args, "color")?;
    let card_type = arg_opt_str(args, "card_type")?;
    let limit = arg_usize(args, "limit", 20)?;
    let mode = arg_opt_str(args, "ranking_mode")?.unwrap_or_else(|| "auto".to_string());
    if !["auto", "edhrec", "competitive", "tournament"].contains(&mode.as_str()) {
        return Err(anyhow!("invalid ranking_mode '{mode}'"));
    }
    let concise = arg_fmt(args)? == "concise";
    let color_set = match color.as_deref() {
        Some(c) => Some(parse_color_identity(c)?),
        None => None,
    };
    let cards = with_conn(app, store::load_cards)?;
    let scope: Vec<Card> = cards
        .into_iter()
        .filter(|c| c.legal_in(fmt))
        .filter(|c| match &color_set {
            Some(set) => identity_from_strings(&c.color_identity()).is_subset(set),
            None => true,
        })
        .filter(|c| match &card_type {
            Some(t) => c.type_line().to_lowercase().contains(&t.to_lowercase()),
            None => true,
        })
        .collect();
    let resolved_mode = if mode == "auto" {
        if matches!(fmt, "commander" | "brawl" | "oathbreaker") { "edhrec" } else { "competitive" }
    } else {
        mode.as_str()
    };
    let mut ranked: Vec<(Card, Option<f64>, Option<f64>)> = if resolved_mode == "tournament" {
        let staples = with_conn(app, |conn| store::load_goldfish_staples(conn, fmt))?;
        let map: std::collections::HashMap<String, f64> = staples
            .iter()
            .filter_map(|s| {
                Some((
                    s.get("name").and_then(|v| v.as_str())?.to_lowercase(),
                    s.get("inclusion_pct").and_then(|v| v.as_f64())?,
                ))
            })
            .collect();
        scope
            .into_iter()
            .map(|c| {
                let inc = map.get(&c.name().to_lowercase()).copied();
                (c, None, inc)
            })
            .collect()
    } else if resolved_mode == "edhrec" {
        scope.into_iter().map(|c| { let rank = c.edhrec_rank().map(|r| r as f64); (c, rank, None) }).collect()
    } else {
        scope
            .into_iter()
            .map(|c| {
                let score = round2(10.0 - c.cmc());
                (c, Some(score), None)
            })
            .collect()
    };
    match resolved_mode {
        "tournament" => ranked.sort_by(|a, b| {
            b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.0.name().cmp(b.0.name()))
        }),
        "edhrec" => ranked.sort_by(|a, b| {
            let ar = a.1.unwrap_or(f64::MAX);
            let br = b.1.unwrap_or(f64::MAX);
            ar.partial_cmp(&br).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.0.name().cmp(b.0.name()))
        }),
        _ => ranked.sort_by(|a, b| {
            b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.0.name().cmp(b.0.name()))
        }),
    }
    let total = ranked.len();
    if limit > 0 && ranked.len() > limit {
        ranked.truncate(limit);
    }
    let data: Vec<Value> = ranked
        .iter()
        .enumerate()
        .map(|(i, (c, score, inc))| {
            let mut obj = json!({
                "rank": i + 1,
                "name": c.name(),
                "mana_cost": c.mana_cost(),
                "type_line": c.type_line(),
                "rarity": c.rarity(),
                "price_usd": c.raw.get("prices").and_then(|p| p.get("usd")),
                "edhrec_rank": c.edhrec_rank(),
            });
            if let Some(s) = score {
                obj["score"] = json!(s);
            }
            if let Some(v) = inc {
                obj["inclusion_pct"] = json!(v);
            }
            if concise {
                json!({"rank": i + 1, "name": c.name(), "mana_cost": c.mana_cost(), "type_line": c.type_line()})
            } else {
                obj
            }
        })
        .collect();
    let mut lines = vec![format!(
        "{} staple(s) legal in {} (ranking: {}):",
        total, fmt, resolved_mode
    )];
    for (i, (c, score, inc)) in ranked.iter().enumerate() {
        if resolved_mode == "tournament" {
            lines.push(format!("{}. {} — {}% decks", i + 1, c.name(), inc.unwrap_or(0.0)));
        } else if resolved_mode == "competitive" {
            lines.push(format!("{}. {} — score {}", i + 1, c.name(), score.unwrap_or(0.0)));
        } else {
            lines.push(format!(
                "{}. {} — EDHREC #{}",
                i + 1,
                c.name(),
                c.edhrec_rank().map(|r| r.to_string()).unwrap_or_else(|| "n/a".into())
            ));
        }
    }
    Ok(tool_ok(
        "bulk",
        json!({
            "object": "list",
            "format": fmt,
            "ranking_mode": resolved_mode,
            "total_cards": total,
            "data": data,
        }),
        lines.join("\n"),
    ))
}

pub fn bulk_ban_list(app: &App, args: &Value) -> Result<ToolOutcome> {
    let fmt = normalize_format(&arg_str(args, "format")?)?;
    let cards = with_conn(app, store::load_cards)?;
    let banned: Vec<String> = cards
        .iter()
        .filter(|c| c.legality(fmt) == "banned")
        .map(|c| c.name().to_string())
        .collect();
    let restricted: Vec<String> = cards
        .iter()
        .filter(|c| c.legality(fmt) == "restricted")
        .map(|c| c.name().to_string())
        .collect();
    let text = if banned.is_empty() && restricted.is_empty() {
        format!("No banned or restricted cards in the local fixture for {fmt}.")
    } else {
        format!("{} ({fmt}): banned: [{}], restricted: [{}]", banned.len() + restricted.len(), banned.join(", "), restricted.join(", "))
    };
    Ok(tool_ok(
        "bulk",
        json!({
            "format": fmt,
            "banned": banned,
            "restricted": restricted,
            "banned_count": banned.len(),
            "restricted_count": restricted.len(),
            "total": banned.len() + restricted.len(),
        }),
        text,
    ))
}

pub fn bulk_card_in_formats(app: &App, args: &Value) -> Result<ToolOutcome> {
    let card_name = arg_str(args, "card_name")?;
    let card = find_bulk_card(app, &card_name)?;
    let formats = [
        "standard", "pioneer", "modern", "legacy", "vintage", "pauper", "commander", "brawl",
        "oathbreaker", "limited",
    ];
    let mut map = serde_json::Map::new();
    let mut lines = vec![format!("{} across formats:", card.name())];
    for f in formats {
        let leg = card.legality(f);
        lines.push(format!("  {f}: {leg}"));
        map.insert(f.to_string(), json!(leg));
    }
    Ok(tool_ok(
        "bulk",
        json!({"card_name": card.name(), "formats": Value::Object(map)}),
        lines.join("\n"),
    ))
}

pub fn bulk_random_card(app: &App, args: &Value) -> Result<ToolOutcome> {
    let fmt = match arg_opt_str(args, "format")? {
        Some(f) => Some(normalize_format(&f)?),
        None => None,
    };
    let card_type = arg_opt_str(args, "card_type")?;
    let identity = match arg_opt_str(args, "color_identity")? {
        Some(v) => Some(parse_color_identity(&v)?),
        None => None,
    };
    let rarity = arg_opt_str(args, "rarity")?.map(|r| r.to_lowercase());
    let cards = with_conn(app, store::load_cards)?;
    let candidates: Vec<Card> = cards
        .into_iter()
        .filter(|c| fmt.map(|f| c.legal_in(f)).unwrap_or(true))
        .filter(|c| match &card_type {
            Some(t) => c.type_line().to_lowercase().contains(&t.to_lowercase()),
            None => true,
        })
        .filter(|c| identity.as_ref().map(|set| identity_from_strings(&c.color_identity()).is_subset(set)).unwrap_or(true))
        .filter(|c| rarity.as_ref().map(|r| c.rarity().eq_ignore_ascii_case(r)).unwrap_or(true))
        .collect();
    if candidates.is_empty() {
        return Err(anyhow!("no cards matched the random filter"));
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as usize)
        .unwrap_or(0);
    let idx = nanos % candidates.len();
    let card = &candidates[idx];
    let text = format!("Random card: {}\n{}", card.name(), card.oracle_text());
    Ok(tool_ok(
        "bulk",
        json!({
            "object": "card",
            "random": true,
            "candidate_count": candidates.len(),
            "card": card_payload(card),
        }),
        text,
    ))
}

pub fn bulk_similar_cards(app: &App, args: &Value) -> Result<ToolOutcome> {
    let card_name = arg_str(args, "card_name")?;
    let fmt = match arg_opt_str(args, "format")? {
        Some(f) => Some(normalize_format(&f)?),
        None => None,
    };
    let max_price = arg_opt_f64(args, "max_price")?;
    let limit = arg_usize(args, "limit", 10)?;
    let concise = arg_fmt(args)? == "concise";
    let cards = with_conn(app, store::load_cards)?;
    let seed = find_card_exact(&cards, &card_name).ok_or_else(|| anyhow!("card not found: '{card_name}'"))?;
    let type_words = |c: &Card| -> std::collections::BTreeSet<String> {
        c.type_line()
            .to_lowercase()
            .split(|ch: char| !ch.is_ascii_alphanumeric())
            .filter(|w| w.len() > 2 && !matches!(*w, "the" | "and" | "with"))
            .map(String::from)
            .collect()
    };
    let seed_types = type_words(&seed);
    let seed_keywords: std::collections::BTreeSet<String> =
        seed.keywords().iter().map(|k| k.to_lowercase()).collect();
    let seed_identity = identity_from_strings(&seed.color_identity());
    let mut scored: Vec<(f64, Vec<String>, Vec<String>, Card)> = cards
        .iter()
        .filter(|c| c.name() != seed.name())
        .filter(|c| fmt.map(|f| c.legal_in(f)).unwrap_or(true))
        .filter(|c| max_price.map(|m| c.price_usd().map(|p| p <= m).unwrap_or(false)).unwrap_or(true))
        .map(|c| {
            let types = type_words(c);
            let shared_types: Vec<String> = seed_types.intersection(&types).cloned().collect();
            let kws: std::collections::BTreeSet<String> = c.keywords().iter().map(|k| k.to_lowercase()).collect();
            let shared_kws: Vec<String> = seed_keywords.intersection(&kws).cloned().collect();
            let identity = identity_from_strings(&c.color_identity());
            let color_overlap = seed_identity.intersection(&identity).count() as f64;
            let cmc_close = 1.0 / (1.0 + (c.cmc() - seed.cmc()).abs()) * 2.0;
            let rarity_bonus = if c.rarity() == seed.rarity() { 0.5 } else { 0.0 };
            let score = shared_types.len() as f64 * 2.0
                + shared_kws.len() as f64 * 3.0
                + color_overlap
                + cmc_close
                + rarity_bonus;
            (round4(score), shared_kws, shared_types, c.clone())
        })
        .filter(|(s, _, _, _)| *s > 0.0)
        .collect();
    scored.sort_by(|a, b| {
        b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.3.name().cmp(b.3.name()))
    });
    if limit > 0 && scored.len() > limit {
        scored.truncate(limit);
    }
    let data: Vec<Value> = scored
        .iter()
        .map(|(score, kws, types, c)| {
            json!({
                "name": c.name(),
                "score": score,
                "shared_keywords": kws,
                "shared_type_words": types,
                "mana_cost": c.mana_cost(),
                "type_line": c.type_line(),
                "edhrec_rank": c.edhrec_rank(),
            })
        })
        .collect();
    let text = if data.is_empty() {
        format!("No similar cards found for {}.", seed.name())
    } else {
        let mut lines = vec![format!("Cards similar to {}:", seed.name())];
        for (score, _, _, c) in &scored {
            lines.push(format!("{:.2} — {}", score, card_line(c, concise)));
        }
        lines.join("\n")
    };
    Ok(tool_ok(
        "bulk",
        json!({"card_name": seed.name(), "total": data.len(), "data": data}),
        text,
    ))
}

// ---------------------------------------------------------------------------
// Spellbook tools
// ---------------------------------------------------------------------------

pub fn spellbook_find_combos(app: &App, args: &Value) -> Result<ToolOutcome> {
    let card_name = arg_str(args, "card_name")?;
    let identity = match arg_opt_str(args, "color_identity")? {
        Some(v) => Some(parse_color_identity(&v)?),
        None => None,
    };
    let limit = arg_usize(args, "limit", 10)?;
    let concise = arg_fmt(args)? == "concise";
    let combos = with_conn(app, store::load_combos)?;
    let found = find_combos_for_card(&combos, &card_name, identity.as_ref(), limit);
    let text = if found.is_empty() {
        format!("No combos found involving '{card_name}'.")
    } else {
        let mut lines = vec![format!("{} combo(s) involving {}:", found.len(), card_name)];
        for c in &found {
            lines.push(format!(
                "{}: {} -> {}",
                c.get("id").and_then(|v| v.as_str()).unwrap_or(""),
                combo_card_names(c).join(" + "),
                c.get("results")
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", "))
                    .unwrap_or_default()
            ));
            if !concise {
                lines.push(format!("  {}", c.get("description").and_then(|v| v.as_str()).unwrap_or("")));
            }
        }
        lines.join("\n")
    };
    Ok(tool_ok(
        "spellbook",
        json!({"object": "list", "card_name": card_name, "total": found.len(), "data": found}),
        text,
    ))
}

pub fn spellbook_combo_details(app: &App, args: &Value) -> Result<ToolOutcome> {
    let combo_id = arg_str(args, "combo_id")?;
    let concise = arg_fmt(args)? == "concise";
    let combos = with_conn(app, store::load_combos)?;
    let combo = combos
        .iter()
        .find(|c| c.get("id").and_then(|v| v.as_str()) == Some(combo_id.as_str()))
        .cloned()
        .ok_or_else(|| anyhow!("combo not found: '{combo_id}'"))?;
    let text = if concise {
        format!("{}: {}", combo_id, combo_card_names(&combo).join(" + "))
    } else {
        format!(
            "Combo {}\nCards: {}\nResults: {}\nBracket: {}\nSteps: {}",
            combo_id,
            combo_card_names(&combo).join(" + "),
            combo.get("results").cloned().unwrap_or(Value::Null),
            combo.get("bracket").and_then(|v| v.as_i64()).unwrap_or(1),
            combo.get("description").and_then(|v| v.as_str()).unwrap_or("")
        )
    };
    Ok(tool_ok("spellbook", combo, text))
}

pub fn spellbook_find_decklist_combos(app: &App, args: &Value) -> Result<ToolOutcome> {
    let commanders = arg_string_array(args, "commanders")?;
    let decklist = arg_string_array(args, "decklist")?;
    let concise = arg_fmt(args)? == "concise";
    let mut names: Vec<String> = commanders.clone();
    for (_, n) in parse_decklist_entries(&decklist) {
        names.push(n);
    }
    let combos = with_conn(app, store::load_combos)?;
    let included = find_decklist_combos(&combos, &names);
    let present: std::collections::BTreeSet<String> = names.iter().map(|n| n.to_lowercase()).collect();
    let almost: Vec<Value> = combos
        .iter()
        .filter(|c| {
            let cnames = combo_card_names(c);
            let missing: Vec<String> = cnames.iter().filter(|n| !present.contains(&n.to_lowercase())).cloned().collect();
            missing.len() == 1
        })
        .map(|c| {
            let missing: Vec<String> = combo_card_names(c)
                .into_iter()
                .filter(|n| !present.contains(&n.to_lowercase()))
                .collect();
            json!({"combo": c, "missing": missing})
        })
        .collect();
    let text = format!(
        "Included combos: {} | Almost included: {}",
        included.len(),
        almost.len()
    );
    Ok(tool_ok(
        "spellbook",
        json!({
            "included": included,
            "almost_included": almost,
            "total_included": included.len(),
            "total_almost": almost.len(),
            "commanders": commanders,
            "concise": concise,
        }),
        text,
    ))
}

pub fn spellbook_estimate_bracket(app: &App, args: &Value) -> Result<ToolOutcome> {
    let commanders = arg_string_array(args, "commanders")?;
    let decklist = arg_string_array(args, "decklist")?;
    let mut names: Vec<String> = commanders.clone();
    for (_, n) in parse_decklist_entries(&decklist) {
        names.push(n);
    }
    let (cards, combos) = with_conn(app, |conn| Ok((store::load_cards(conn)?, store::load_combos(conn)?)))?;
    let found = find_decklist_combos(&combos, &names);
    let deck_cards: Vec<Card> = names
        .iter()
        .filter_map(|n| find_card_exact(&cards, n))
        .collect();
    let (bracket, reasons) = estimate_bracket(&found, &deck_cards);
    let game_changers: Vec<String> = deck_cards.iter().filter(|c| c.game_changer()).map(|c| c.name().to_string()).collect();
    let banned: Vec<String> = deck_cards
        .iter()
        .filter(|c| matches!(c.legality("commander").as_str(), "banned" | "not_legal"))
        .map(|c| c.name().to_string())
        .collect();
    let two_card = found.iter().filter(|c| combo_card_names(c).len() == 2).count();
    let lock_combos = found
        .iter()
        .filter(|c| c.get("description").and_then(|v| v.as_str()).map(|d| d.to_lowercase().contains("lock")).unwrap_or(false))
        .count();
    let text = format!("Bracket {} ({})\nReasons: {}", bracket, match bracket {
        1 => "Exhibition",
        2 => "Core",
        3 => "Upgraded",
        4 => "Optimized",
        _ => "cEDH",
    }, reasons.join("; "));
    Ok(tool_ok(
        "spellbook",
        json!({
            "bracket": bracket,
            "tag": format!("Bracket {bracket}"),
            "reasons": reasons,
            "banned_cards": banned,
            "game_changer_cards": game_changers,
            "combo_count": found.len(),
            "two_card_combos": two_card,
            "lock_combos": lock_combos,
        }),
        text,
    ))
}

// ---------------------------------------------------------------------------
// Draft tools
// ---------------------------------------------------------------------------

pub fn draft_card_ratings(app: &App, args: &Value) -> Result<ToolOutcome> {
    let set_code = arg_str(args, "set_code")?.to_lowercase();
    let event_type = arg_opt_str(args, "event_type")?.unwrap_or_else(|| "PremierDraft".to_string());
    let limit = arg_usize(args, "limit", 50)?;
    let raw_sort = arg_opt_str(args, "sort_by")?.unwrap_or_else(|| "gih_wr".to_string());
    let sort_by = if ["gih_wr", "alsa", "iwd", "name"].contains(&raw_sort.as_str()) { raw_sort } else { "gih_wr".to_string() };
    let concise = arg_fmt(args)? == "concise";
    let mut ratings = with_conn(app, |conn| store::load_draft_ratings(conn, &set_code))?;
    if ratings.is_empty() {
        return Err(anyhow!("no draft ratings found for set '{set_code}'"));
    }
    if sort_by == "name" {
        ratings.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    } else {
        ratings.sort_by(|a, b| {
            let av = a.get(&sort_by).and_then(|v| v.as_f64()).unwrap_or(0.0);
            let bv = b.get(&sort_by).and_then(|v| v.as_f64()).unwrap_or(0.0);
            bv.partial_cmp(&av).unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a["name"].as_str().cmp(&b["name"].as_str()))
        });
    }
    let total = ratings.len();
    if limit > 0 && ratings.len() > limit {
        ratings.truncate(limit);
    }
    let data: Vec<Value> = ratings
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let mut obj = json!({
                "rank": i + 1,
                "name": r["name"],
                "color": r["color"],
                "rarity": r["rarity"],
                "gih_wr": r["gih_wr"],
                "alsa": r["alsa"],
                "iwd": r["iwd"],
                "game_count": r["game_count"],
            });
            if concise {
                obj = json!({"rank": i + 1, "name": r["name"], "color": r["color"], "rarity": r["rarity"], "gih_wr": r["gih_wr"], "alsa": r["alsa"], "iwd": r["iwd"]});
            }
            obj
        })
        .collect();
    let mut lines = vec![format!("{} — {} ({} cards with data):", set_code.to_uppercase(), event_type, total)];
    for r in &ratings {
        lines.push(format!(
            "{:.1}% {} {} (ALSA {:.1}, IWD {:+.1}%, {} games)",
            r["gih_wr"].as_f64().unwrap_or(0.0) * 100.0,
            r["name"].as_str().unwrap_or(""),
            r["color"].as_str().unwrap_or(""),
            r["alsa"].as_f64().unwrap_or(0.0),
            r["iwd"].as_f64().unwrap_or(0.0) * 100.0,
            r["game_count"].as_i64().unwrap_or(0)
        ));
    }
    Ok(tool_ok(
        "draft",
        json!({
            "object": "list",
            "set_code": set_code,
            "event_type": event_type,
            "sort_by": sort_by,
            "total_cards": total,
            "data": data,
        }),
        lines.join("\n"),
    ))
}

pub fn draft_archetype_stats(app: &App, args: &Value) -> Result<ToolOutcome> {
    let set_code = arg_str(args, "set_code")?.to_lowercase();
    let start_date = arg_str(args, "start_date")?;
    let end_date = arg_str(args, "end_date")?;
    let event_type = arg_opt_str(args, "event_type")?.unwrap_or_else(|| "PremierDraft".to_string());
    if parse_date_days(&start_date).is_none() || parse_date_days(&end_date).is_none() {
        return Err(anyhow!("start_date and end_date must be YYYY-MM-DD"));
    }
    let archetypes = with_conn(app, |conn| store::load_draft_archetypes(conn, &set_code))?;
    if archetypes.is_empty() {
        return Err(anyhow!("no draft archetype stats found for set '{set_code}'"));
    }
    let mut lines = vec![format!(
        "{} — {} archetype win rates ({start_date} to {end_date}):",
        set_code.to_uppercase(),
        event_type
    )];
    for a in &archetypes {
        lines.push(format!(
            "{}: {:.1}% ({}/{} games)",
            a["colors"].as_str().unwrap_or(""),
            a["win_rate"].as_f64().unwrap_or(0.0) * 100.0,
            a["wins"].as_i64().unwrap_or(0),
            a["games"].as_i64().unwrap_or(0)
        ));
    }
    Ok(tool_ok(
        "draft",
        json!({
            "set_code": set_code,
            "event_type": event_type,
            "start_date": start_date,
            "end_date": end_date,
            "data": archetypes,
        }),
        lines.join("\n"),
    ))
}

// ---------------------------------------------------------------------------
// EDHREC tools
// ---------------------------------------------------------------------------

pub fn edhrec_commander_staples(app: &App, args: &Value) -> Result<ToolOutcome> {
    let commander = arg_str(args, "commander_name")?;
    let category = arg_opt_str(args, "category")?;
    let limit = arg_usize(args, "limit", 10)?;
    let concise = arg_fmt(args)? == "concise";
    let (cards, staples_all) = with_conn(app, |conn| Ok((store::load_cards(conn)?, store::load_staples(conn, &commander)?)))?;
    if staples_all.is_empty() {
        return Err(anyhow!("no EDHREC staples found for commander '{commander}'"));
    }
    let mut staples = staples_all;
    if let Some(cat) = &category {
        let needle = cat.trim_end_matches('s').to_lowercase();
        staples.retain(|s| {
            let name = s.get("name").and_then(|v| v.as_str()).unwrap_or("");
            find_card_exact(&cards, name)
                .map(|c| c.type_line().to_lowercase().contains(&needle))
                .unwrap_or(false)
        });
    }
    let total = staples.len();
    if limit > 0 && staples.len() > limit {
        staples.truncate(limit);
    }
    let data: Vec<Value> = staples
        .iter()
        .map(|s| {
            if concise {
                json!({"name": s["name"], "synergy": s["synergy"], "inclusion": s["inclusion"]})
            } else {
                json!({
                    "name": s["name"],
                    "synergy": s["synergy"],
                    "inclusion": s["inclusion"],
                    "inclusion_pct": (s["inclusion"].as_f64().unwrap_or(0.0) * 100.0 * 100.0).round() / 100.0,
                    "num_decks": s["num_decks"],
                })
            }
        })
        .collect();
    let mut lines = vec![format!("Top cards for {commander} ({total} in local sample):")];
    for s in &staples {
        lines.push(format!(
            "{} — synergy {:+.3}, inclusion {:.0}%, {} decks",
            s["name"].as_str().unwrap_or(""),
            s["synergy"].as_f64().unwrap_or(0.0),
            s["inclusion"].as_f64().unwrap_or(0.0) * 100.0,
            s["num_decks"].as_i64().unwrap_or(0)
        ));
    }
    Ok(tool_ok(
        "edhrec",
        json!({
            "object": "list",
            "commander": commander,
            "category": category,
            "total_cards": total,
            "data": data,
        }),
        lines.join("\n"),
    ))
}

pub fn edhrec_card_synergy(app: &App, args: &Value) -> Result<ToolOutcome> {
    let card_name = arg_str(args, "card_name")?;
    let commander = arg_str(args, "commander_name")?;
    let staples = with_conn(app, |conn| store::load_staples(conn, &commander))?;
    let row = staples
        .iter()
        .find(|s| s["name"].as_str().map(|n| n.eq_ignore_ascii_case(&card_name)).unwrap_or(false))
        .cloned()
        .ok_or_else(|| anyhow!("no synergy data for '{card_name}' with commander '{commander}'"))?;
    let synergy = row["synergy"].as_f64().unwrap_or(0.0);
    let inclusion = row["inclusion"].as_f64().unwrap_or(0.0);
    let signature = synergy >= 0.2 || inclusion >= 0.6;
    let text = format!(
        "{card_name} with {commander}: synergy {:+.3}, inclusion {:.0}%, {} decks, signature: {}",
        synergy,
        inclusion * 100.0,
        row["num_decks"].as_i64().unwrap_or(0),
        if signature { "yes" } else { "no" }
    );
    Ok(tool_ok(
        "edhrec",
        json!({
            "card_name": card_name,
            "commander_name": commander,
            "synergy": synergy,
            "inclusion": inclusion,
            "num_decks": row["num_decks"],
            "signature_card": signature,
        }),
        text,
    ))
}

// ---------------------------------------------------------------------------
// Moxfield tools
// ---------------------------------------------------------------------------

pub fn normalize_deck_id(input: &str) -> String {
    let trimmed = input.trim();
    if let Some(pos) = trimmed.find("/decks/") {
        let rest = &trimmed[pos + "/decks/".len()..];
        return rest
            .split(|c| c == '/' || c == '?' || c == '#')
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
    }
    trimmed.to_string()
}

pub fn find_moxfield_deck(app: &App, deck_id: &str) -> Result<Value> {
    let id = normalize_deck_id(deck_id);
    let decks = with_conn(app, store::load_moxfield_decks)?;
    decks
        .into_iter()
        .find(|d| d.get("id").and_then(|v| v.as_str()).map(|i| i.eq_ignore_ascii_case(&id)).unwrap_or(false))
        .ok_or_else(|| anyhow!("deck not found: '{id}'"))
}

pub fn moxfield_decklist(app: &App, args: &Value) -> Result<ToolOutcome> {
    let deck_id = arg_str(args, "deck_id")?;
    let concise = arg_fmt(args)? == "concise";
    let deck = find_moxfield_deck(app, &deck_id)?;
    let cards = deck.get("cards").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let sideboard = deck.get("sideboard").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let total_cards: i64 = cards
        .iter()
        .filter_map(|c| c.get("qty").and_then(|v| v.as_i64()))
        .sum();
    let mut lines = vec![
        format!(
            "{} ({}) by {} [{}]",
            deck["name"].as_str().unwrap_or(""),
            deck["format"].as_str().unwrap_or(""),
            deck["author"].as_str().unwrap_or(""),
            deck["id"].as_str().unwrap_or("")
        ),
        format!("Mainboard ({total_cards} cards):"),
    ];
    for c in &cards {
        lines.push(format!("{} {}", c.get("qty").and_then(|v| v.as_i64()).unwrap_or(1), c.get("name").and_then(|v| v.as_str()).unwrap_or("")));
    }
    if !sideboard.is_empty() {
        lines.push("Sideboard:".to_string());
        for c in &sideboard {
            lines.push(format!("{} {}", c.get("qty").and_then(|v| v.as_i64()).unwrap_or(1), c.get("name").and_then(|v| v.as_str()).unwrap_or("")));
        }
    }
    if concise {
        lines.truncate(1);
    }
    Ok(tool_ok(
        "moxfield",
        json!({
            "object": "deck",
            "deck": {
                "id": deck["id"],
                "name": deck["name"],
                "format": deck["format"],
                "author": deck["author"],
                "created_at": deck["created_at"],
                "updated_at": deck["updated_at"],
            },
            "cards": cards,
            "sideboard": sideboard,
            "total_cards": total_cards,
        }),
        lines.join("\n"),
    ))
}

pub fn moxfield_deck_info(app: &App, args: &Value) -> Result<ToolOutcome> {
    let deck_id = arg_str(args, "deck_id")?;
    let deck = find_moxfield_deck(app, &deck_id)?;
    let main_count: i64 = deck.get("cards").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|c| c.get("qty").and_then(|v| v.as_i64())).sum()).unwrap_or(0);
    let side_count: i64 = deck.get("sideboard").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|c| c.get("qty").and_then(|v| v.as_i64())).sum()).unwrap_or(0);
    let text = format!(
        "{} ({}) by {} — updated {}, {} mainboard / {} sideboard cards",
        deck["name"].as_str().unwrap_or(""),
        deck["format"].as_str().unwrap_or(""),
        deck["author"].as_str().unwrap_or(""),
        deck["updated_at"].as_str().unwrap_or(""),
        main_count,
        side_count
    );
    Ok(tool_ok(
        "moxfield",
        json!({
            "id": deck["id"],
            "name": deck["name"],
            "format": deck["format"],
            "author": deck["author"],
            "created_at": deck["created_at"],
            "updated_at": deck["updated_at"],
            "public_url": format!("https://www.moxfield.com/decks/{}", deck["id"].as_str().unwrap_or("")),
            "mainboard_count": main_count,
            "sideboard_count": side_count,
        }),
        text,
    ))
}

pub fn moxfield_search_decks(app: &App, args: &Value) -> Result<ToolOutcome> {
    let query = arg_opt_str(args, "query")?.map(|s| s.to_lowercase());
    let format = arg_opt_str(args, "format")?.map(|s| s.to_lowercase());
    let sort = arg_opt_str(args, "sort")?.unwrap_or_else(|| "Updated".to_string());
    let raw_sort = sort.to_lowercase();
    let sort_norm = if ["updated", "created", "views"].contains(&raw_sort.as_str()) { raw_sort } else { "updated".to_string() };
    let page = arg_i64(args, "page", 1)?.max(1) as usize;
    let page_size = arg_i64(args, "page_size", 20)?.max(1) as usize;
    let mut decks = with_conn(app, store::load_moxfield_decks)?;
    decks.retain(|d| {
        let name_author = format!(
            "{} {}",
            d["name"].as_str().unwrap_or(""),
            d["author"].as_str().unwrap_or("")
        ).to_lowercase();
        let qok = query.as_ref().map(|q| name_author.contains(q)).unwrap_or(true);
        let fok = format.as_ref().map(|f| d["format"].as_str().unwrap_or("").eq_ignore_ascii_case(f)).unwrap_or(true);
        qok && fok
    });
    match sort_norm.as_str() {
        "created" => decks.sort_by(|a, b| b["created_at"].as_str().cmp(&a["created_at"].as_str()).then_with(|| a["name"].as_str().cmp(&b["name"].as_str()))),
        "views" => decks.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str())),
        _ => decks.sort_by(|a, b| b["updated_at"].as_str().cmp(&a["updated_at"].as_str()).then_with(|| a["name"].as_str().cmp(&b["name"].as_str()))),
    }
    let total = decks.len();
    let start = (page - 1) * page_size;
    let page_decks: Vec<Value> = if start >= total {
        Vec::new()
    } else {
        decks[start..(start + page_size).min(total)]
            .iter()
            .map(|d| {
                let count: i64 = d.get("cards").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|c| c.get("qty").and_then(|v| v.as_i64())).sum()).unwrap_or(0);
                json!({
                    "id": d["id"],
                    "name": d["name"],
                    "format": d["format"],
                    "author": d["author"],
                    "card_count": count,
                    "updated_at": d["updated_at"],
                    "public_url": format!("https://www.moxfield.com/decks/{}", d["id"].as_str().unwrap_or("")),
                })
            })
            .collect()
    };
    let text = format!(
        "{} deck(s) matched (page {page}, showing {}):",
        total,
        page_decks.len()
    );
    Ok(tool_ok(
        "moxfield",
        json!({
            "decks": page_decks,
            "total": total,
            "page": page,
            "page_size": page_size,
            "sort": sort,
        }),
        text,
    ))
}

pub fn moxfield_user_decks(app: &App, args: &Value) -> Result<ToolOutcome> {
    let username = arg_str(args, "username")?;
    let format = arg_opt_str(args, "format")?.map(|s| s.to_lowercase());
    let decks = with_conn(app, store::load_moxfield_decks)?;
    let user_decks: Vec<Value> = decks
        .iter()
        .filter(|d| d["author"].as_str().map(|a| a.eq_ignore_ascii_case(&username)).unwrap_or(false))
        .filter(|d| format.as_ref().map(|f| d["format"].as_str().unwrap_or("").eq_ignore_ascii_case(f)).unwrap_or(true))
        .map(|d| {
            let count: i64 = d.get("cards").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|c| c.get("qty").and_then(|v| v.as_i64())).sum()).unwrap_or(0);
            json!({"id": d["id"], "name": d["name"], "format": d["format"], "card_count": count})
        })
        .collect();
    if user_decks.is_empty() {
        return Err(anyhow!("user not found or has no matching decks: '{username}'"));
    }
    let text = format!("{} deck(s) for {}:", user_decks.len(), username);
    Ok(tool_ok(
        "moxfield",
        json!({"username": username, "decks": user_decks, "total": user_decks.len()}),
        text,
    ))
}

// ---------------------------------------------------------------------------
// Spicerack tools
// ---------------------------------------------------------------------------

fn filter_recent(tournaments: Vec<Value>, num_days: i64) -> Vec<Value> {
    let latest = tournaments
        .iter()
        .filter_map(|t| t.get("date").and_then(|v| v.as_str()).and_then(parse_date_days))
        .max();
    match latest {
        Some(reference) => tournaments
            .into_iter()
            .filter(|t| {
                t.get("date")
                    .and_then(|v| v.as_str())
                    .and_then(parse_date_days)
                    .map(|d| reference - d <= num_days.max(0))
                    .unwrap_or(false)
            })
            .collect(),
        None => tournaments,
    }
}

pub fn spicerack_recent_tournaments(app: &App, args: &Value) -> Result<ToolOutcome> {
    let format = arg_str(args, "format")?.to_lowercase();
    let num_days = arg_i64(args, "num_days", 14)?;
    let limit = arg_usize(args, "limit", 10)?;
    let concise = arg_fmt(args)? == "concise";
    let all = with_conn(app, |conn| store::load_tournaments(conn, &format))?;
    if all.is_empty() {
        return Err(anyhow!("no tournaments found for format '{format}'"));
    }
    let mut tournaments = filter_recent(all, num_days);
    let total = tournaments.len();
    if limit > 0 && tournaments.len() > limit {
        tournaments.truncate(limit);
    }
    let data: Vec<Value> = tournaments
        .iter()
        .map(|t| {
            if concise {
                json!({"id": t["id"], "name": t["name"], "date": t["date"]})
            } else {
                json!({"id": t["id"], "name": t["name"], "date": t["date"], "event_format": t["event_format"], "player_count": t["player_count"]})
            }
        })
        .collect();
    let mut lines = vec![format!("{} {format} tournament(s) in the last {num_days} days:", total)];
    for t in &tournaments {
        lines.push(format!(
            "{} — {} ({}, {} players)",
            t["id"].as_str().unwrap_or(""),
            t["name"].as_str().unwrap_or(""),
            t["date"].as_str().unwrap_or(""),
            t["player_count"].as_i64().unwrap_or(0)
        ));
    }
    Ok(tool_ok(
        "spicerack",
        json!({"format": format, "num_days": num_days, "total": total, "tournaments": data}),
        lines.join("\n"),
    ))
}

pub fn spicerack_tournament_results(app: &App, args: &Value) -> Result<ToolOutcome> {
    let tournament_id = arg_str(args, "tournament_id")?;
    let format_filter = arg_opt_str(args, "format")?;
    let num_days = arg_i64(args, "num_days", 30)?;
    let top_n = arg_usize(args, "top_n", 8)?;
    let concise = arg_fmt(args)? == "concise";
    let (tournaments, standings) = with_conn(app, |conn| {
        Ok((store::load_all_tournaments(conn)?, store::load_standings(conn, &tournament_id)?))
    })?;
    let tournament = tournaments
        .into_iter()
        .find(|t| t.get("id").and_then(|v| v.as_str()) == Some(tournament_id.as_str()))
        .ok_or_else(|| anyhow!("tournament not found: '{tournament_id}'"))?;
    let total = standings.len();
    let standings: Vec<Value> = if top_n > 0 { standings.into_iter().take(top_n).collect() } else { standings };
    let mut lines = vec![format!(
        "{} — {} ({}, {} players):",
        tournament["name"].as_str().unwrap_or(""),
        tournament["event_format"].as_str().unwrap_or(""),
        tournament["date"].as_str().unwrap_or(""),
        tournament["player_count"].as_i64().unwrap_or(0)
    )];
    for s in &standings {
        lines.push(format!(
            "#{} {} ({}) {}",
            s["rank"].as_i64().unwrap_or(0),
            s["player"].as_str().unwrap_or(""),
            s["record"].as_str().unwrap_or(""),
            s["archetype"].as_str().unwrap_or("")
        ));
    }
    Ok(tool_ok(
        "spicerack",
        json!({
            "tournament": tournament,
            "standings": standings,
            "total_standings": total,
            "format": format_filter,
            "num_days": num_days,
            "concise": concise,
        }),
        lines.join("\n"),
    ))
}

pub fn spicerack_format_decklists(app: &App, args: &Value) -> Result<ToolOutcome> {
    let format = arg_str(args, "format")?.to_lowercase();
    let num_days = arg_i64(args, "num_days", 14)?;
    let limit = arg_usize(args, "limit", 10)?;
    let concise = arg_fmt(args)? == "concise";
    let (all, decklists) = with_conn(app, |conn| {
        Ok((store::load_tournaments(conn, &format)?, store::load_decklists_for_format(conn, &format)?))
    })?;
    if all.is_empty() {
        return Err(anyhow!("no tournaments found for format '{format}'"));
    }
    let recent = filter_recent(all, num_days);
    let allowed: std::collections::BTreeSet<String> = recent
        .iter()
        .filter_map(|t| t.get("id").and_then(|v| v.as_str()).map(String::from))
        .collect();
    let mut filtered: Vec<Value> = decklists
        .into_iter()
        .filter(|d| d.get("tournament_id").and_then(|v| v.as_str()).map(|t| allowed.contains(t)).unwrap_or(false))
        .collect();
    let total = filtered.len();
    if limit > 0 && filtered.len() > limit {
        filtered.truncate(limit);
    }
    let data: Vec<Value> = filtered
        .iter()
        .map(|d| {
            json!({
                "id": d["id"],
                "tournament_id": d["tournament_id"],
                "player": d["player"],
                "archetype": d["archetype"],
                "cards": d["cards"],
            })
        })
        .collect();
    let text = format!("{} {format} decklist(s) in the last {num_days} days:", total);
    Ok(tool_ok(
        "spicerack",
        json!({"format": format, "num_days": num_days, "total": total, "decklists": data, "concise": concise}),
        text,
    ))
}

// ---------------------------------------------------------------------------
// Goldfish tools
// ---------------------------------------------------------------------------

pub fn find_archetype(app: &App, format: &str, archetype: &str) -> Result<Value> {
    let list = with_conn(app, |conn| store::load_goldfish_metagame(conn, format))?;
    if list.is_empty() {
        return Err(anyhow!("no metagame data for format '{format}'"));
    }
    let needle = archetype.trim().to_lowercase();
    list.iter()
        .find(|a| {
            a["archetype"].as_str().map(|n| n.to_lowercase() == needle || n.to_lowercase().contains(&needle)).unwrap_or(false)
                || a["slug"].as_str().map(|s| s.eq_ignore_ascii_case(&needle)).unwrap_or(false)
        })
        .cloned()
        .ok_or_else(|| anyhow!("archetype not found: '{archetype}'"))
}

pub fn tier_for_share(share: f64) -> &'static str {
    if share > 10.0 {
        "T1"
    } else if share >= 3.0 {
        "T2"
    } else {
        "T3"
    }
}

pub fn goldfish_metagame(app: &App, args: &Value) -> Result<ToolOutcome> {
    let format = arg_str(args, "format")?.to_lowercase();
    let concise = arg_fmt(args)? == "concise";
    let list = with_conn(app, |conn| store::load_goldfish_metagame(conn, &format))?;
    if list.is_empty() {
        return Err(anyhow!("no metagame data for format '{format}'"));
    }
    let total = list.len();
    let data: Vec<Value> = list
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let share = a["meta_share"].as_f64().unwrap_or(0.0);
            if concise {
                json!({"rank": i + 1, "name": a["archetype"], "slug": a["slug"], "meta_share": a["meta_share"]})
            } else {
                json!({
                    "rank": i + 1,
                    "name": a["archetype"],
                    "slug": a["slug"],
                    "meta_share": a["meta_share"],
                    "deck_count": a["deck_count"],
                    "price_paper": a["price_paper"],
                    "tier": tier_for_share(share),
                })
            }
        })
        .collect();
    let mut lines = vec![format!("{format} metagame ({} archetypes):", total)];
    for (i, a) in list.iter().enumerate() {
        lines.push(format!(
            "{}. [{}] {} — {:.1}% ({} decks, ${:.2})",
            i + 1,
            tier_for_share(a["meta_share"].as_f64().unwrap_or(0.0)),
            a["archetype"].as_str().unwrap_or(""),
            a["meta_share"].as_f64().unwrap_or(0.0),
            a["deck_count"].as_i64().unwrap_or(0),
            a["price_paper"].as_f64().unwrap_or(0.0)
        ));
    }
    Ok(tool_ok(
        "goldfish",
        json!({"format": format, "total_archetypes": total, "archetypes": data}),
        lines.join("\n"),
    ))
}

pub fn goldfish_archetype_list(app: &App, args: &Value) -> Result<ToolOutcome> {
    let format = arg_str(args, "format")?.to_lowercase();
    let archetype = arg_str(args, "archetype")?;
    let concise = arg_fmt(args)? == "concise";
    let a = find_archetype(app, &format, &archetype)?;
    let mainboard = a.get("decklist").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let sideboard = a.get("sideboard").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let main_count: i64 = mainboard.iter().filter_map(|c| c.get("qty").and_then(|v| v.as_i64())).sum();
    let mut lines = vec![format!(
        "{} ({}) — {:.1}% meta, ${:.2} paper, {} mainboard cards",
        a["archetype"].as_str().unwrap_or(""),
        format,
        a["meta_share"].as_f64().unwrap_or(0.0),
        a["price_paper"].as_f64().unwrap_or(0.0),
        main_count
    )];
    for c in &mainboard {
        lines.push(format!("{} {}", c.get("qty").and_then(|v| v.as_i64()).unwrap_or(1), c.get("name").and_then(|v| v.as_str()).unwrap_or("")));
    }
    if !sideboard.is_empty() && !concise {
        lines.push("Sideboard:".to_string());
        for c in &sideboard {
            lines.push(format!("{} {}", c.get("qty").and_then(|v| v.as_i64()).unwrap_or(1), c.get("name").and_then(|v| v.as_str()).unwrap_or("")));
        }
    }
    Ok(tool_ok(
        "goldfish",
        json!({
            "format": format,
            "archetype": a["archetype"],
            "slug": a["slug"],
            "meta_share": a["meta_share"],
            "deck_count": a["deck_count"],
            "price_paper": a["price_paper"],
            "colors": a["colors"],
            "mainboard": mainboard,
            "sideboard": sideboard,
        }),
        lines.join("\n"),
    ))
}

pub fn goldfish_format_staples(app: &App, args: &Value) -> Result<ToolOutcome> {
    let format = arg_str(args, "format")?.to_lowercase();
    let limit = arg_usize(args, "limit", 20)?;
    let concise = arg_fmt(args)? == "concise";
    let mut staples = with_conn(app, |conn| store::load_goldfish_staples(conn, &format))?;
    if staples.is_empty() {
        return Err(anyhow!("no format staples found for format '{format}'"));
    }
    let total = staples.len();
    if limit > 0 && staples.len() > limit {
        staples.truncate(limit);
    }
    let data: Vec<Value> = staples
        .iter()
        .enumerate()
        .map(|(i, s)| {
            if concise {
                json!({"rank": i + 1, "name": s["name"], "inclusion_pct": s["inclusion_pct"]})
            } else {
                json!({"rank": i + 1, "name": s["name"], "inclusion_pct": s["inclusion_pct"], "decks": s["decks"]})
            }
        })
        .collect();
    let mut lines = vec![format!("{format} staples ({total}):", )];
    for (i, s) in staples.iter().enumerate() {
        lines.push(format!(
            "{}. {} — {:.1}% of decks",
            i + 1,
            s["name"].as_str().unwrap_or(""),
            s["inclusion_pct"].as_f64().unwrap_or(0.0)
        ));
    }
    Ok(tool_ok(
        "goldfish",
        json!({"format": format, "total": total, "staples": data}),
        lines.join("\n"),
    ))
}

pub fn compute_archetype_price(app: &App, format: &str, archetype: &str) -> Result<(Value, f64, i64, Vec<Value>, Vec<String>)> {
    let a = find_archetype(app, format, archetype)?;
    let cards = with_conn(app, store::load_cards)?;
    let deck = a.get("decklist").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let mut total = 0.0;
    let mut card_count = 0i64;
    let mut missing_prices = Vec::new();
    let mut priced_cards = Vec::new();
    for entry in &deck {
        let name = entry.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let qty = entry.get("qty").and_then(|v| v.as_i64()).unwrap_or(1);
        card_count += qty;
        match find_card_exact(&cards, name) {
            Some(card) => match card.price_usd() {
                Some(price) => {
                    total += price * qty as f64;
                    priced_cards.push(json!({"name": name, "qty": qty, "unit_usd": price, "subtotal_usd": round2(price * qty as f64)}));
                }
                None => {
                    missing_prices.push(name.to_string());
                    priced_cards.push(json!({"name": name, "qty": qty, "unit_usd": Value::Null, "subtotal_usd": 0.0}));
                }
            },
            None => {
                missing_prices.push(name.to_string());
                priced_cards.push(json!({"name": name, "qty": qty, "unit_usd": Value::Null, "subtotal_usd": 0.0}));
            }
        }
    }
    Ok((a, round2(total), card_count, priced_cards, missing_prices))
}

pub fn goldfish_deck_price(app: &App, args: &Value) -> Result<ToolOutcome> {
    let format = arg_str(args, "format")?.to_lowercase();
    let archetype = arg_str(args, "archetype")?;
    let concise = arg_fmt(args)? == "concise";
    let (a, total, card_count, priced_cards, missing) = compute_archetype_price(app, &format, &archetype)?;
    let text = format!(
        "{} ({}) — estimated price ${:.2} across {} cards (fixture list price ${:.2})",
        a["archetype"].as_str().unwrap_or(""),
        format,
        total,
        card_count,
        a["price_paper"].as_f64().unwrap_or(0.0)
    );
    Ok(tool_ok(
        "goldfish",
        json!({
            "format": format,
            "archetype": a["archetype"],
            "slug": a["slug"],
            "estimated_total_usd": total,
            "card_count": card_count,
            "fixture_price_paper": a["price_paper"],
            "cards": if concise { json!([]) } else { json!(priced_cards) },
            "missing_price_cards": missing,
        }),
        text,
    ))
}

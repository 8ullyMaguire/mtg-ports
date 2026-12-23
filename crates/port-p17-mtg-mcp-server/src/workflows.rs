//! Composed workflow tools and local rules tools over the same fixtures.

use crate::app::{tool_ok, App, ToolOutcome};
use crate::engine::*;
use crate::providers;
use crate::store::{self, Card};
use crate::util::*;
use anyhow::{anyhow, Result};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};

fn deck_args(args: &Value, key: &str) -> Result<(Vec<(i64, String)>, Vec<(i64, String)>)> {
    let entries = arg_string_array(args, key)?;
    Ok(parse_decklist_split(&entries))
}

fn starter_cards(app: &App) -> Result<Vec<Card>> {
    with_conn(app, store::load_cards)
}

fn staple_map(app: &App, commander: &str) -> Result<HashMap<String, (f64, f64, i64)>> {
    let rows = with_conn(app, |conn| store::load_staples(conn, commander))?;
    let mut map = HashMap::new();
    for r in rows {
        let name = r["name"].as_str().unwrap_or("").to_lowercase();
        map.insert(
            name,
            (
                r["synergy"].as_f64().unwrap_or(0.0),
                r["inclusion"].as_f64().unwrap_or(0.0),
                r["num_decks"].as_i64().unwrap_or(0),
            ),
        );
    }
    Ok(map)
}

fn required_num(args: &Value, key: &str) -> Result<f64> {
    if args.get(key).is_none() || args.get(key).map(|v| v.is_null()).unwrap_or(false) {
        return Err(anyhow!("missing required argument: {key}"));
    }
    arg_f64(args, key, 0.0)
}

// ---------------------------------------------------------------------------
// Commander workflows
// ---------------------------------------------------------------------------

pub fn commander_overview(app: &App, args: &Value) -> Result<ToolOutcome> {
    let name = arg_str(args, "commander_name")?;
    let concise = arg_fmt(args)? == "concise";
    let (cards, combos, staples) = with_conn(app, |conn| {
        Ok((store::load_cards(conn)?, store::load_combos(conn)?, store::load_staples(conn, &name)?))
    })?;
    let commander = find_card(&cards, &name, true)?;
    let found = find_combos_for_card(&combos, commander.name(), None, 5);
    let staple_rows: Vec<Value> = staples.iter().take(if concise { 5 } else { 10 }).cloned().collect();
    let mut lines = vec![format!(
        "{} — {} ({}), colour identity {}, EDHREC rank {}",
        commander.name(),
        if commander.mana_cost().is_empty() { "no mana cost" } else { commander.mana_cost() },
        commander.type_line(),
        commander.color_identity().join(""),
        commander.edhrec_rank().map(|r| r.to_string()).unwrap_or_else(|| "n/a".into())
    )];
    lines.push(format!("Oracle text: {}", commander.oracle_text()));
    if !found.is_empty() {
        lines.push(format!("Top combos ({}):", found.len()));
        for c in &found {
            lines.push(format!("  {} — {}", combo_card_names(c).join(" + "), c["results"]));
        }
    }
    if !staple_rows.is_empty() {
        lines.push("Top local staples:".to_string());
        for s in &staple_rows {
            lines.push(format!(
                "  {} — synergy {:+.3}, inclusion {:.0}%",
                s["name"].as_str().unwrap_or(""),
                s["synergy"].as_f64().unwrap_or(0.0),
                s["inclusion"].as_f64().unwrap_or(0.0) * 100.0
            ));
        }
    }
    Ok(tool_ok(
        "workflows",
        json!({
            "commander": providers::card_payload(&commander),
            "combos": found,
            "staples": staple_rows,
            "sources": ["scryfall", "spellbook", "edhrec"],
        }),
        lines.join("\n"),
    ))
}

pub fn evaluate_upgrade(app: &App, args: &Value) -> Result<ToolOutcome> {
    let card_name = arg_str(args, "card_name")?;
    let commander = arg_str(args, "commander_name")?;
    let (cards, combos, staples) = with_conn(app, |conn| {
        Ok((store::load_cards(conn)?, store::load_combos(conn)?, store::load_staples(conn, &commander)?))
    })?;
    let card = find_card(&cards, &card_name, true)?;
    let _commander_card = find_card(&cards, &commander, true)?;
    let synergy = staples
        .iter()
        .find(|s| s["name"].as_str().map(|n| n.eq_ignore_ascii_case(card.name())).unwrap_or(false))
        .cloned();
    let found = find_combos_for_card(&combos, card.name(), None, 5);
    let text = format!(
        "{} ({}) for {}: price ${:.2}, synergy {}, combos {}",
        card.name(),
        card.type_line(),
        commander,
        card.price_usd().unwrap_or(0.0),
        synergy.as_ref().map(|s| format!("{:+.3}", s["synergy"].as_f64().unwrap_or(0.0))).unwrap_or_else(|| "n/a".into()),
        found.len()
    );
    Ok(tool_ok(
        "workflows",
        json!({
            "card": providers::card_payload(&card),
            "commander_name": commander,
            "synergy": synergy,
            "combos_enabled": found,
            "sources": ["scryfall", "spellbook", "edhrec"],
        }),
        text,
    ))
}

pub fn suggest_cuts(app: &App, args: &Value) -> Result<ToolOutcome> {
    app.ensure_provider("spellbook")?;
    let commander = arg_str(args, "commander_name")?;
    let num_cuts = arg_usize(args, "num_cuts", 5)?;
    let concise = arg_fmt(args)? == "concise";
    let (main, _side) = deck_args(args, "decklist")?;
    let (_cards, combos) = with_conn(app, |conn| Ok((store::load_cards(conn)?, store::load_combos(conn)?)))?;
    let staples = if app.config.enable_edhrec {
        staple_map(app, &commander)?
    } else {
        HashMap::new()
    };
    let names: Vec<String> = main.iter().map(|(_, n)| n.clone()).chain(std::iter::once(commander.clone())).collect();
    let found_combos = find_decklist_combos(&combos, &names);
    let protected: BTreeSet<String> = found_combos
        .iter()
        .flat_map(|c| combo_card_names(c))
        .map(|n| n.to_lowercase())
        .collect();
    let mut candidates: Vec<(f64, String, String, Value)> = Vec::new();
    for (_, name) in &main {
        if name.eq_ignore_ascii_case(&commander) {
            continue;
        }
        let lower = name.to_lowercase();
        if protected.contains(&lower) {
            candidates.push((10.0, name.clone(), "PROTECTED — combo piece".into(), json!({"name": name, "protected": true})));
        } else if let Some((syn, inc, decks)) = staples.get(&lower) {
            let score = inc * 0.6 + syn.max(0.0) * 0.4;
            candidates.push((
                score,
                name.clone(),
                format!("synergy {:+.3}, inclusion {:.0}% ({} decks)", syn, inc * 100.0, decks),
                json!({"name": name, "synergy": syn, "inclusion": inc, "num_decks": decks}),
            ));
        } else {
            candidates.push((0.5, name.clone(), "Low confidence — no data found".into(), json!({"name": name, "low_confidence": true})));
        }
    }
    candidates.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.1.cmp(&b.1)));
    let total = candidates.len();
    candidates.truncate(num_cuts);
    let cuts: Vec<Value> = candidates
        .iter()
        .map(|(score, name, reason, obj)| {
            let mut o = obj.clone();
            if let Some(m) = o.as_object_mut() {
                m.insert("name".into(), json!(name));
                m.insert("reason".into(), json!(reason));
                m.insert("cut_score".into(), json!(round4(*score)));
            }
            o
        })
        .collect();
    let text = if concise {
        format!("Cut candidates: {}", cuts.len())
    } else {
        let mut l = vec![format!("Cut candidates for {commander} ({} considered, showing {}):", total, cuts.len())];
        for c in &cuts {
            l.push(format!("{} — {}", c["name"].as_str().unwrap_or(""), c["reason"].as_str().unwrap_or("")));
        }
        l.join("\n")
    };
    Ok(tool_ok(
        "workflows",
        json!({"commander": commander, "cuts": cuts, "candidates_considered": total, "protected_combo_pieces": protected.into_iter().collect::<Vec<_>>()}),
        text,
    ))
}

pub fn card_comparison(app: &App, args: &Value) -> Result<ToolOutcome> {
    let names = arg_string_array(args, "cards")?;
    if names.len() < 2 || names.len() > 5 {
        return Err(anyhow!("cards must contain between 2 and 5 card names"));
    }
    let commander = arg_str(args, "commander_name")?;
    let concise = arg_fmt(args)? == "concise";
    let (cards, combos, staples) = with_conn(app, |conn| {
        Ok((store::load_cards(conn)?, store::load_combos(conn)?, store::load_staples(conn, &commander)?))
    })?;
    let _commander_card = find_card(&cards, &commander, true)?;
    let mut rows = Vec::new();
    for name in &names {
        let card = find_card(&cards, name, true)?;
        let staple = staples.iter().find(|s| s["name"].as_str().map(|n| n.eq_ignore_ascii_case(card.name())).unwrap_or(false));
        let combo_count = combos
            .iter()
            .filter(|c| combo_card_names(c).iter().any(|n| n.eq_ignore_ascii_case(card.name())))
            .count();
        rows.push(json!({
            "name": card.name(),
            "mana_cost": card.mana_cost(),
            "type_line": card.type_line(),
            "synergy": staple.map(|s| s["synergy"].clone()).unwrap_or(Value::Null),
            "inclusion": staple.map(|s| s["inclusion"].clone()).unwrap_or(Value::Null),
            "combo_count": combo_count,
            "price_usd": card.raw.get("prices").and_then(|p| p.get("usd")).cloned().unwrap_or(Value::Null),
        }));
    }
    let text = if concise {
        names.join(" vs ")
    } else {
        let mut lines = vec![format!("Card comparison for {commander}:")];
        for r in &rows {
            lines.push(format!(
                "{} — {} | synergy {} | inclusion {} | combos {} | ${}",
                r["name"].as_str().unwrap_or(""),
                r["mana_cost"].as_str().unwrap_or(""),
                r["synergy"],
                r["inclusion"],
                r["combo_count"],
                r["price_usd"]
            ));
        }
        lines.join("\n")
    };
    Ok(tool_ok(
        "workflows",
        json!({"commander_name": commander, "cards": rows, "sources": ["scryfall", "spellbook", "edhrec"]}),
        text,
    ))
}

pub fn budget_upgrade(app: &App, args: &Value) -> Result<ToolOutcome> {
    app.ensure_provider("edhrec")?;
    let commander = arg_str(args, "commander_name")?;
    let budget = required_num(args, "budget")?;
    if budget < 0.0 {
        return Err(anyhow!("budget must be >= 0"));
    }
    let num = arg_usize(args, "num_suggestions", 10)?;
    let concise = arg_fmt(args)? == "concise";
    let (cards, staples) = with_conn(app, |conn| Ok((store::load_cards(conn)?, store::load_staples(conn, &commander)?)))?;
    let _commander_card = find_card(&cards, &commander, true)?;
    let mut suggestions: Vec<(f64, Value)> = Vec::new();
    for s in &staples {
        let name = s["name"].as_str().unwrap_or("");
        let card = match find_card_exact(&cards, name) {
            Some(c) => c,
            None => continue,
        };
        let price = match card.price_usd() {
            Some(p) if p > 0.0 && p <= budget => p,
            _ => continue,
        };
        let synergy = s["synergy"].as_f64().unwrap_or(0.0);
        let value = synergy / price;
        suggestions.push((
            value,
            json!({
                "name": name,
                "synergy": synergy,
                "inclusion": s["inclusion"],
                "price_usd": price,
                "synergy_per_dollar": round4(value),
            }),
        ));
    }
    suggestions.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal)
        .then_with(|| a.1["name"].as_str().cmp(&b.1["name"].as_str())));
    let total = suggestions.len();
    suggestions.truncate(num);
    let data: Vec<Value> = suggestions.into_iter().map(|(_, v)| v).collect();
    if data.is_empty() {
        return Ok(tool_ok(
            "workflows",
            json!({"commander_name": commander, "budget": budget, "suggestions": [], "total": 0}),
            format!("No staple cards under ${budget:.2} with a local price for {commander}."),
        ));
    }
    let text = if concise {
        format!("{} budget upgrade(s) for {commander}", data.len())
    } else {
        let mut lines = vec![format!("Budget upgrades for {commander} (max ${budget:.2} per card):")];
        for d in &data {
            lines.push(format!(
                "{} — synergy {:+.3}, ${:.2}, {:.3} synergy/$",
                d["name"].as_str().unwrap_or(""),
                d["synergy"].as_f64().unwrap_or(0.0),
                d["price_usd"].as_f64().unwrap_or(0.0),
                d["synergy_per_dollar"].as_f64().unwrap_or(0.0)
            ));
        }
        lines.join("\n")
    };
    Ok(tool_ok(
        "workflows",
        json!({"commander_name": commander, "budget": budget, "total_candidates": total, "suggestions": data}),
        text,
    ))
}

pub fn deck_analysis(app: &App, args: &Value) -> Result<ToolOutcome> {
    let commander = arg_str(args, "commander_name")?;
    let concise = arg_fmt(args)? == "concise";
    let (main, _side) = deck_args(args, "decklist")?;
    let (cards, combos, staples) = with_conn(app, |conn| {
        Ok((store::load_cards(conn)?, store::load_combos(conn)?, store::load_staples(conn, &commander)?))
    })?;
    let commander_card = find_card(&cards, &commander, true)?;
    let mut curve: BTreeMap<String, i64> = ["0", "1", "2", "3", "4", "5", "6", "7+"].iter().map(|k| (k.to_string(), 0)).collect();
    let mut pips: BTreeMap<char, f64> = BTreeMap::new();
    let mut unresolved: Vec<String> = Vec::new();
    let mut resolved: Vec<(i64, Card)> = Vec::new();
    let mut total_price = 0.0;
    let mut weighted_cmc = 0.0;
    let mut total_cards = 0i64;
    let mut names: Vec<String> = vec![commander.clone()];
    for (qty, name) in &main {
        total_cards += qty;
        names.push(name.clone());
        match find_card_exact(&cards, name) {
            Some(card) => {
                let bucket = if card.cmc() >= 7.0 { "7+".to_string() } else { format!("{}", card.cmc().floor() as i64) };
                *curve.entry(bucket).or_insert(0) += qty;
                for (c, n) in count_pips(card.mana_cost()) {
                    *pips.entry(c).or_insert(0.0) += n * *qty as f64;
                }
                total_price += card.price_usd().unwrap_or(0.0) * *qty as f64;
                weighted_cmc += card.cmc() * *qty as f64;
                resolved.push((*qty, card));
            }
            None => unresolved.push(name.clone()),
        }
    }
    let resolved_count: i64 = resolved.iter().map(|(q, _)| *q).sum();
    let avg_cmc = if resolved_count > 0 { weighted_cmc / resolved_count as f64 } else { 0.0 };
    let found_combos = find_decklist_combos(&combos, &names);
    let mut deck_cards: Vec<Card> = resolved.iter().map(|(_, c)| c.clone()).collect();
    deck_cards.push(commander_card.clone());
    let (bracket, reasons) = estimate_bracket(&found_combos, &deck_cards);
    let staple_map: HashMap<String, (f64, f64, i64)> = staples
        .iter()
        .map(|s| (s["name"].as_str().unwrap_or("").to_lowercase(), (s["synergy"].as_f64().unwrap_or(0.0), s["inclusion"].as_f64().unwrap_or(0.0), s["num_decks"].as_i64().unwrap_or(0))))
        .collect();
    let mut lowest: Vec<(f64, String, f64, f64)> = resolved
        .iter()
        .filter_map(|(_, c)| {
            staple_map.get(&c.name().to_lowercase()).map(|(s, i, _)| (*i * 0.6 + s.max(0.0) * 0.4, c.name().to_string(), *s, *i))
        })
        .collect();
    lowest.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    lowest.truncate(5);
    let lowest_json: Vec<Value> = lowest
        .iter()
        .map(|(_, n, s, i)| json!({"name": n, "synergy": s, "inclusion": i}))
        .collect();
    let pips_json: Value = pips.iter().map(|(c, n)| (c.to_string(), json!(round2(*n)))).collect::<serde_json::Map<String, Value>>().into();
    let text = if concise {
        format!("{}: {} cards, avg CMC {:.2}, bracket {}, {} combo(s)", commander, total_cards, avg_cmc, bracket, found_combos.len())
    } else {
        let mut lines = vec![
            format!("Deck analysis for {commander}: {} cards, average CMC {:.2}, price ${:.2}", total_cards, avg_cmc, round2(total_price)),
            format!("Mana curve: {}", curve.iter().map(|(k, v)| format!("{k}:{v}")).collect::<Vec<_>>().join(" ")),
            format!("Colour pips: {}", pips.iter().map(|(k, v)| format!("{k}:{}", round2(*v))).collect::<Vec<_>>().join(" ")),
            format!("Combos: {}, bracket {} ({})", found_combos.len(), bracket, reasons.join("; ")),
        ];
        if !unresolved.is_empty() {
            lines.push(format!("Unresolved: {}", unresolved.join(", ")));
        }
        lines.join("\n")
    };
    Ok(tool_ok(
        "workflows",
        json!({
            "commander": commander,
            "card_count": total_cards,
            "resolved_card_count": resolved_count,
            "average_cmc": round2(avg_cmc),
            "curve": curve,
            "color_pips": pips_json,
            "combos": found_combos,
            "bracket": bracket,
            "bracket_reasons": reasons,
            "total_price_usd": round2(total_price),
            "unresolved": unresolved,
            "lowest_synergy": lowest_json,
            "sources": ["scryfall", "bulk", "spellbook", "edhrec"],
        }),
        text,
    ))
}

pub fn commander_comparison(app: &App, args: &Value) -> Result<ToolOutcome> {
    let names = arg_string_array(args, "commanders")?;
    if names.len() < 2 || names.len() > 5 {
        return Err(anyhow!("commanders must contain between 2 and 5 names"));
    }
    let concise = arg_fmt(args)? == "concise";
    let (cards, combos, staples) = with_conn(app, |conn| Ok((store::load_cards(conn)?, store::load_combos(conn)?, store::load_staples(conn, &names[0])?)))?;
    let _ = staples;
    let mut rows = Vec::new();
    for name in &names {
        let card = find_card(&cards, name, true)?;
        let combo_count = combos.iter().filter(|c| combo_card_names(c).iter().any(|n| n.eq_ignore_ascii_case(card.name()))).count();
        let commander_staples = with_conn(app, |conn| store::load_staples(conn, card.name()))?;
        let top: Vec<Value> = commander_staples.iter().take(3).map(|s| json!({"name": s["name"], "synergy": s["synergy"], "inclusion": s["inclusion"]})).collect();
        rows.push(json!({
            "name": card.name(),
            "mana_cost": card.mana_cost(),
            "type_line": card.type_line(),
            "color_identity": card.color_identity(),
            "edhrec_rank": card.edhrec_rank(),
            "combo_count": combo_count,
            "top_staples": top,
        }));
    }
    let text = if concise {
        format!("{} commanders compared", rows.len())
    } else {
        let mut lines = vec!["Commander comparison:".to_string()];
        for r in &rows {
            lines.push(format!(
                "{} — {} | identity {} | rank {} | combos {} | top staples: {}",
                r["name"].as_str().unwrap_or(""),
                r["mana_cost"].as_str().unwrap_or(""),
                r["color_identity"],
                r["edhrec_rank"],
                r["combo_count"],
                r["top_staples"].as_array().map(|a| a.iter().filter_map(|s| s["name"].as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default()
            ));
        }
        lines.join("\n")
    };
    Ok(tool_ok(
        "workflows",
        json!({"commanders": rows, "sources": ["scryfall", "bulk", "spellbook", "edhrec"]}),
        text,
    ))
}

pub fn tribal_staples(app: &App, args: &Value) -> Result<ToolOutcome> {
    let tribe = arg_str(args, "tribe")?;
    let identity = match arg_opt_str(args, "color_identity")? {
        Some(v) => Some(parse_color_identity(&v)?),
        None => None,
    };
    let fmt = match arg_opt_str(args, "format")? {
        Some(f) => Some(normalize_format(&f)?),
        None => None,
    };
    let limit = arg_usize(args, "limit", 20)?;
    let concise = arg_fmt(args)? == "concise";
    let cards = starter_cards(app)?;
    let needle = tribe.to_lowercase();
    let mut matched: Vec<Card> = cards
        .into_iter()
        .filter(|c| c.type_line().to_lowercase().contains(&needle))
        .filter(|c| fmt.map(|f| c.legal_in(f)).unwrap_or(true))
        .filter(|c| match &identity {
            Some(set) => identity_from_strings(&c.color_identity()).is_subset(set),
            None => true,
        })
        .collect();
    matched.sort_by(|a, b| {
        a.edhrec_rank().unwrap_or(i64::MAX).cmp(&b.edhrec_rank().unwrap_or(i64::MAX))
            .then_with(|| a.name().cmp(b.name()))
    });
    let total = matched.len();
    if limit > 0 && matched.len() > limit {
        matched.truncate(limit);
    }
    let mut lines = vec![format!("{} {tribe} card(s) found:", total)];
    for c in &matched {
        lines.push(providers::card_line(c, concise));
    }
    Ok(tool_ok(
        "workflows",
        json!({
            "tribe": tribe,
            "total": total,
            "cards": matched.iter().map(|c| json!({
                "name": c.name(),
                "type_line": c.type_line(),
                "oracle_text": c.oracle_text(),
                "mana_cost": c.mana_cost(),
                "price_usd": c.raw.get("prices").and_then(|p| p.get("usd")),
                "edhrec_rank": c.edhrec_rank(),
            })).collect::<Vec<_>>(),
        }),
        lines.join("\n"),
    ))
}

pub fn color_identity_staples(app: &App, args: &Value) -> Result<ToolOutcome> {
    let identity_raw = arg_str(args, "color_identity")?;
    let identity = parse_color_identity(&identity_raw)?;
    let category = arg_opt_str(args, "category")?;
    let limit = arg_usize(args, "limit", 20)?;
    let concise = arg_fmt(args)? == "concise";
    let cards = starter_cards(app)?;
    let mut matched: Vec<Card> = cards
        .into_iter()
        .filter(|c| identity_from_strings(&c.color_identity()).is_subset(&identity))
        .filter(|c| match &category {
            Some(cat) => c.type_line().to_lowercase().contains(&cat.trim_end_matches('s').to_lowercase()),
            None => true,
        })
        .collect();
    matched.sort_by(|a, b| {
        a.edhrec_rank().unwrap_or(i64::MAX).cmp(&b.edhrec_rank().unwrap_or(i64::MAX))
            .then_with(|| a.name().cmp(b.name()))
    });
    let total = matched.len();
    if limit > 0 && matched.len() > limit {
        matched.truncate(limit);
    }
    let mut lines = vec![format!("Top staples in identity {} ({}):", identity_raw, total)];
    for c in &matched {
        lines.push(format!(
            "{} — rank {} — {}",
            c.name(),
            c.edhrec_rank().map(|r| format!("#{r}")).unwrap_or_else(|| "n/a".into()),
            if concise { c.type_line().to_string() } else { format!("{} ${}", c.type_line(), c.raw.get("prices").and_then(|p| p.get("usd")).and_then(|v| v.as_str()).unwrap_or("n/a")) }
        ));
    }
    Ok(tool_ok(
        "workflows",
        json!({
            "color_identity": identity_raw,
            "category": category,
            "total": total,
            "cards": matched.iter().map(|c| json!({
                "name": c.name(), "mana_cost": c.mana_cost(), "type_line": c.type_line(),
                "price_usd": c.raw.get("prices").and_then(|p| p.get("usd")),
                "edhrec_rank": c.edhrec_rank(),
            })).collect::<Vec<_>>(),
        }),
        lines.join("\n"),
    ))
}

pub fn precon_upgrade(app: &App, args: &Value) -> Result<ToolOutcome> {
    app.ensure_provider("spellbook")?;
    let commander = arg_str(args, "commander")?;
    let budget = arg_f64(args, "budget", 50.0)?;
    let num_upgrades = arg_usize(args, "num_upgrades", 10)?;
    let concise = arg_fmt(args)? == "concise";
    let (main, _side) = deck_args(args, "decklist")?;
    let (cards, combos) = with_conn(app, |conn| Ok((store::load_cards(conn)?, store::load_combos(conn)?)))?;
    let staples = if app.config.enable_edhrec {
        with_conn(app, |conn| store::load_staples(conn, &commander))?
    } else {
        Vec::new()
    };
    let names: Vec<String> = main.iter().map(|(_, n)| n.clone()).chain(std::iter::once(commander.clone())).collect();
    let protected: BTreeSet<String> = find_decklist_combos(&combos, &names)
        .iter()
        .flat_map(|c| combo_card_names(c))
        .map(|n| n.to_lowercase())
        .collect();
    let present: BTreeSet<String> = main.iter().map(|(_, n)| n.to_lowercase()).collect();
    let staple_map: HashMap<String, (f64, f64)> = staples
        .iter()
        .map(|s| (s["name"].as_str().unwrap_or("").to_lowercase(), (s["synergy"].as_f64().unwrap_or(0.0), s["inclusion"].as_f64().unwrap_or(0.0))))
        .collect();
    let mut cuts: Vec<(f64, String)> = main
        .iter()
        .filter(|(_, n)| !n.eq_ignore_ascii_case(&commander) && !protected.contains(&n.to_lowercase()))
        .map(|(_, n)| {
            let (syn, inc) = staple_map.get(&n.to_lowercase()).copied().unwrap_or((0.0, 0.0));
            (inc * 0.6 + syn.max(0.0) * 0.4, n.clone())
        })
        .collect();
    cuts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.1.cmp(&b.1)));
    let mut adds: Vec<(f64, String, f64)> = staples
        .iter()
        .filter(|s| {
            let name = s["name"].as_str().unwrap_or("");
            !present.contains(&name.to_lowercase())
        })
        .filter_map(|s| {
            let name = s["name"].as_str().unwrap_or("");
            let card = find_card_exact(&cards, name)?;
            let price = card.price_usd()?;
            Some((s["synergy"].as_f64().unwrap_or(0.0), name.to_string(), price))
        })
        .collect();
    adds.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.1.cmp(&b.1)));
    let mut remaining = budget;
    let mut swaps = Vec::new();
    let mut cut_iter = cuts.into_iter();
    for (syn, add_name, price) in adds {
        if swaps.len() >= num_upgrades || swaps.len() >= num_upgrades {
            break;
        }
        if price > remaining || price <= 0.0 {
            continue;
        }
        let cut = match cut_iter.next() {
            Some(c) => c,
            None => break,
        };
        remaining -= price;
        swaps.push(json!({
            "cut": cut.1,
            "add": add_name,
            "synergy": syn,
            "price_usd": price,
            "reason": "upgrade weakest non-combo card with higher-synergy staple",
        }));
    }
    let text = if concise {
        format!("{} swap(s) for {commander}", swaps.len())
    } else {
        let mut lines = vec![format!("Precon upgrade plan for {commander} (budget ${budget:.2}):")];
        for s in &swaps {
            lines.push(format!("{} -> {} (synergy {:+.3}, ${:.2})", s["cut"].as_str().unwrap_or(""), s["add"].as_str().unwrap_or(""), s["synergy"].as_f64().unwrap_or(0.0), s["price_usd"].as_f64().unwrap_or(0.0)));
        }
        if swaps.is_empty() {
            lines.push("No valid swaps within the local fixture and budget.".to_string());
        }
        lines.join("\n")
    };
    Ok(tool_ok(
        "workflows",
        json!({"commander": commander, "budget": budget, "budget_remaining": round2(remaining), "swaps": swaps}),
        text,
    ))
}

// ---------------------------------------------------------------------------
// Draft / limited workflows
// ---------------------------------------------------------------------------

pub fn draft_pack_pick(app: &App, args: &Value) -> Result<ToolOutcome> {
    app.ensure_provider("draft")?;
    let pack = arg_string_array(args, "pack")?;
    let set_code = arg_str(args, "set_code")?.to_lowercase();
    let current_picks = arg_string_array_opt(args, "current_picks")?;
    let concise = arg_fmt(args)? == "concise";
    let ratings = with_conn(app, |conn| store::load_draft_ratings(conn, &set_code))?;
    if ratings.is_empty() {
        return Err(anyhow!("no draft ratings found for set '{set_code}'"));
    }
    let map: HashMap<String, Value> = ratings.iter().map(|r| (r["name"].as_str().unwrap_or("").to_lowercase(), r.clone())).collect();
    let mut pick_colors: BTreeSet<char> = BTreeSet::new();
    for p in &current_picks {
        if let Some(r) = map.get(&p.to_lowercase()) {
            for ch in r["color"].as_str().unwrap_or("").chars() {
                if "WUBRG".contains(ch) {
                    pick_colors.insert(ch);
                }
            }
        }
    }
    let mut recognized: Vec<(f64, Value)> = Vec::new();
    let mut no_data = Vec::new();
    for name in &pack {
        match map.get(&name.to_lowercase()) {
            Some(r) => {
                let on_color = if pick_colors.is_empty() {
                    Value::Null
                } else {
                    json!(r["color"].as_str().unwrap_or("").chars().any(|c| pick_colors.contains(&c)))
                };
                recognized.push((
                    r["gih_wr"].as_f64().unwrap_or(0.0),
                    json!({
                        "name": r["name"], "color": r["color"], "rarity": r["rarity"],
                        "gih_wr": r["gih_wr"], "alsa": r["alsa"], "iwd": r["iwd"],
                        "game_count": r["game_count"], "on_color": on_color,
                    }),
                ));
            }
            None => no_data.push(name.clone()),
        }
    }
    recognized.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.1["name"].as_str().cmp(&b.1["name"].as_str())));
    let order: Vec<Value> = recognized.into_iter().map(|(_, v)| v).collect();
    let mut lines = vec![format!("Draft pick order for {set_code} ({} ranked):", order.len())];
    for (i, r) in order.iter().enumerate() {
        let fit = match r.get("on_color") {
            Some(Value::Bool(true)) => " [on-color]",
            Some(Value::Bool(false)) => " [off-color]",
            _ => "",
        };
        lines.push(format!(
            "{}. {} — {:.1}% {} (ALSA {:.1}){}",
            i + 1,
            r["name"].as_str().unwrap_or(""),
            r["gih_wr"].as_f64().unwrap_or(0.0) * 100.0,
            r["color"].as_str().unwrap_or(""),
            r["alsa"].as_f64().unwrap_or(0.0),
            fit
        ));
    }
    if !no_data.is_empty() && !concise {
        lines.push(format!("No data: {}", no_data.join(", ")));
    }
    Ok(tool_ok(
        "workflows",
        json!({
            "set_code": set_code,
            "pack_size": pack.len(),
            "pick_order": order,
            "no_data": no_data,
            "current_picks": current_picks,
        }),
        lines.join("\n"),
    ))
}

pub fn set_overview(app: &App, args: &Value) -> Result<ToolOutcome> {
    app.ensure_provider("draft")?;
    let set_code = arg_str(args, "set_code")?.to_lowercase();
    let event_type = arg_opt_str(args, "event_type")?.unwrap_or_else(|| "PremierDraft".to_string());
    let concise = arg_fmt(args)? == "concise";
    let ratings = with_conn(app, |conn| store::load_draft_ratings(conn, &set_code))?;
    if ratings.is_empty() {
        return Err(anyhow!("no draft ratings found for set '{set_code}'"));
    }
    let mut values: Vec<f64> = ratings.iter().filter_map(|r| r["gih_wr"].as_f64()).collect();
    let median = round4(median(&mut values));
    let mut commons: Vec<Value> = ratings.iter().filter(|r| r["rarity"] == "common").cloned().collect();
    let mut uncommons: Vec<Value> = ratings.iter().filter(|r| r["rarity"] == "uncommon").cloned().collect();
    let mut traps: Vec<Value> = ratings
        .iter()
        .filter(|r| matches!(r["rarity"].as_str().unwrap_or(""), "rare" | "mythic") && r["gih_wr"].as_f64().unwrap_or(1.0) < median)
        .cloned()
        .collect();
    commons.sort_by(|a, b| b["gih_wr"].as_f64().partial_cmp(&a["gih_wr"].as_f64()).unwrap_or(std::cmp::Ordering::Equal));
    uncommons.sort_by(|a, b| b["gih_wr"].as_f64().partial_cmp(&a["gih_wr"].as_f64()).unwrap_or(std::cmp::Ordering::Equal));
    traps.sort_by(|a, b| a["gih_wr"].as_f64().partial_cmp(&b["gih_wr"].as_f64()).unwrap_or(std::cmp::Ordering::Equal));
    commons.truncate(10);
    uncommons.truncate(10);
    let text = if concise {
        format!("{} overview: median GIH WR {:.1}%, {} commons", set_code.to_uppercase(), median * 100.0, commons.len())
    } else {
        let mut lines = vec![format!("{} — {} · median GIH WR {:.1}%", set_code.to_uppercase(), event_type, median * 100.0)];
        lines.push("Top commons:".into());
        for c in &commons {
            lines.push(format!("  {} {} — {:.1}% (ALSA {:.1})", c["name"].as_str().unwrap_or(""), c["color"].as_str().unwrap_or(""), c["gih_wr"].as_f64().unwrap_or(0.0) * 100.0, c["alsa"].as_f64().unwrap_or(0.0)));
        }
        lines.push("Top uncommons:".into());
        for u in &uncommons {
            lines.push(format!("  {} {} — {:.1}%", u["name"].as_str().unwrap_or(""), u["color"].as_str().unwrap_or(""), u["gih_wr"].as_f64().unwrap_or(0.0) * 100.0));
        }
        if !traps.is_empty() {
            lines.push(format!("Trap rares/mythics: {}", traps.iter().map(|t| format!("{} ({:.1}%)", t["name"].as_str().unwrap_or(""), t["gih_wr"].as_f64().unwrap_or(0.0) * 100.0)).collect::<Vec<_>>().join(", ")));
        }
        lines.join("\n")
    };
    Ok(tool_ok(
        "workflows",
        json!({
            "set_code": set_code,
            "event_type": event_type,
            "median_gih_wr": median,
            "cards_with_data": ratings.len(),
            "top_commons": commons,
            "top_uncommons": uncommons,
            "trap_rares": traps,
        }),
        text,
    ))
}

pub fn draft_signal_read(app: &App, args: &Value) -> Result<ToolOutcome> {
    app.ensure_provider("draft")?;
    let picks = arg_string_array(args, "picks")?;
    let set_code = arg_str(args, "set_code")?.to_lowercase();
    let current_pack = arg_string_array_opt(args, "current_pack")?;
    let concise = arg_fmt(args)? == "concise";
    let ratings = with_conn(app, |conn| store::load_draft_ratings(conn, &set_code))?;
    if ratings.is_empty() {
        return Err(anyhow!("no draft ratings found for set '{set_code}'"));
    }
    let map: HashMap<String, Value> = ratings.iter().map(|r| (r["name"].as_str().unwrap_or("").to_lowercase(), r.clone())).collect();
    let mut color_counts: BTreeMap<String, i64> = "WUBRG".chars().map(|c| (c.to_string(), 0)).collect();
    for p in &picks {
        if let Some(r) = map.get(&p.to_lowercase()) {
            for ch in r["color"].as_str().unwrap_or("").chars() {
                if let Some(v) = color_counts.get_mut(&ch.to_string()) {
                    *v += 1;
                }
            }
        }
    }
    let mut openness: BTreeMap<String, f64> = BTreeMap::new();
    for c in "WUBRG".chars() {
        let avgs: Vec<f64> = ratings
            .iter()
            .filter(|r| r["color"].as_str().unwrap_or("").contains(c))
            .filter_map(|r| r["alsa"].as_f64())
            .collect();
        let avg = if avgs.is_empty() { 0.0 } else { avgs.iter().sum::<f64>() / avgs.len() as f64 };
        openness.insert(c.to_string(), round2(avg));
    }
    let recommended = color_counts
        .iter()
        .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
        .map(|(k, v)| if *v > 0 { k.clone() } else {
            openness.iter().max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal)).map(|(k, _)| k.clone()).unwrap_or_else(|| "U".into())
        })
        .unwrap_or_else(|| "U".into());
    let pack_rows: Vec<Value> = current_pack
        .iter()
        .filter_map(|n| map.get(&n.to_lowercase()).map(|r| json!({"name": r["name"], "color": r["color"], "gih_wr": r["gih_wr"], "alsa": r["alsa"]})))
        .collect();
    let text = if concise {
        format!("Recommended direction: {recommended}")
    } else {
        format!(
            "Colour commitment: {} | Openness (avg ALSA): {} | Recommended direction: {}",
            color_counts.iter().map(|(k, v)| format!("{k}:{v}")).collect::<Vec<_>>().join(" "),
            openness.iter().map(|(k, v)| format!("{k}:{v:.1}")).collect::<Vec<_>>().join(" "),
            recommended
        )
    };
    Ok(tool_ok(
        "workflows",
        json!({
            "set_code": set_code,
            "color_counts": color_counts,
            "openness": openness,
            "recommended_colors": recommended,
            "current_pack": pack_rows,
        }),
        text,
    ))
}

pub fn draft_log_review(app: &App, args: &Value) -> Result<ToolOutcome> {
    app.ensure_provider("draft")?;
    let picks = arg_string_array(args, "picks")?;
    let set_code = arg_str(args, "set_code")?.to_lowercase();
    let final_deck = arg_string_array_opt(args, "final_deck")?;
    let concise = arg_fmt(args)? == "concise";
    let ratings = with_conn(app, |conn| store::load_draft_ratings(conn, &set_code))?;
    if ratings.is_empty() {
        return Err(anyhow!("no draft ratings found for set '{set_code}'"));
    }
    let map: HashMap<String, Value> = ratings.iter().map(|r| (r["name"].as_str().unwrap_or("").to_lowercase(), r.clone())).collect();
    let mut rows = Vec::new();
    let mut recognized = 0usize;
    let mut sum = 0.0;
    for (i, name) in picks.iter().enumerate() {
        match map.get(&name.to_lowercase()) {
            Some(r) => {
                let wr = r["gih_wr"].as_f64().unwrap_or(0.0);
                recognized += 1;
                sum += wr;
                let verdict = if wr >= 0.58 { "great" } else if wr >= 0.54 { "solid" } else if wr >= 0.50 { "speculative" } else { "weak" };
                rows.push(json!({"pick": i + 1, "name": name, "gih_wr": wr, "verdict": verdict}));
            }
            None => rows.push(json!({"pick": i + 1, "name": name, "gih_wr": Value::Null, "verdict": "no data"})),
        }
    }
    let avg = if recognized > 0 { sum / recognized as f64 } else { 0.0 };
    let grade = if recognized == 0 {
        "N/A"
    } else if avg >= 0.60 {
        "A"
    } else if avg >= 0.57 {
        "B"
    } else if avg >= 0.54 {
        "C"
    } else if avg >= 0.50 {
        "D"
    } else {
        "F"
    };
    let text = if concise {
        format!("Draft grade {grade} (avg GIH WR {:.1}%)", avg * 100.0)
    } else {
        let mut lines = vec![format!("Draft review for {}: {} picks, avg GIH WR {:.1}%, grade {}", set_code.to_uppercase(), picks.len(), avg * 100.0, grade)];
        for r in &rows {
            if let Some(wr) = r["gih_wr"].as_f64() {
                lines.push(format!("P{} {} — {:.1}% ({})", r["pick"], r["name"].as_str().unwrap_or(""), wr * 100.0, r["verdict"].as_str().unwrap_or("")));
            } else {
                lines.push(format!("P{} {} — no data", r["pick"], r["name"].as_str().unwrap_or("")));
            }
        }
        lines.join("\n")
    };
    Ok(tool_ok(
        "workflows",
        json!({
            "set_code": set_code,
            "picks": rows,
            "recognized_picks": recognized,
            "average_gih_wr": round4(avg),
            "grade": grade,
            "final_deck_size": final_deck.len(),
        }),
        text,
    ))
}

pub fn sealed_pool_build(app: &App, args: &Value) -> Result<ToolOutcome> {
    let pool = arg_string_array(args, "pool")?;
    let set_code = arg_str(args, "set_code")?.to_lowercase();
    let concise = arg_fmt(args)? == "concise";
    let (cards, ratings) = with_conn(app, |conn| {
        Ok((store::load_cards(conn)?, store::load_draft_ratings(conn, &set_code)?))
    })?;
    let rating_map: HashMap<String, f64> = ratings
        .iter()
        .filter_map(|r| Some((r["name"].as_str()?.to_lowercase(), r["gih_wr"].as_f64()?)))
        .collect();
    let mut entries: Vec<(String, f64, BTreeSet<char>)> = Vec::new();
    for name in &pool {
        let card = find_card(&cards, name, true)?;
        let score = rating_map.get(&card.name().to_lowercase()).copied().unwrap_or_else(|| {
            match card.rarity() {
                "mythic" => 0.60,
                "rare" => 0.56,
                "uncommon" => 0.53,
                _ => 0.50,
            }
        });
        entries.push((card.name().to_string(), score, identity_from_strings(&card.color_identity())));
    }
    let colors = ['W', 'U', 'B', 'R', 'G'];
    let mut builds: Vec<(f64, Value)> = Vec::new();
    for i in 0..colors.len() {
        for j in (i + 1)..colors.len() {
            let pair: BTreeSet<char> = [colors[i], colors[j]].into_iter().collect();
            let mut eligible: Vec<(f64, String)> = entries
                .iter()
                .filter(|(_, _, id)| id.is_subset(&pair))
                .map(|(n, s, _)| (*s, n.clone()))
                .collect();
            eligible.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.1.cmp(&b.1)));
            eligible.truncate(23);
            let score = round4(eligible.iter().map(|(s, _)| *s).sum());
            let cards_list: Vec<Value> = eligible.iter().map(|(_, n)| json!({"name": n, "qty": 1})).collect();
            builds.push((
                score,
                json!({
                    "colors": format!("{}{}", colors[i], colors[j]),
                    "score": score,
                    "spell_count": eligible.len(),
                    "land_count": 17,
                    "cards": cards_list,
                }),
            ));
        }
    }
    builds.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    builds.truncate(3);
    let data: Vec<Value> = builds.into_iter().map(|(_, v)| v).collect();
    let text = if concise {
        format!("Best sealed build: {}", data.first().and_then(|b| b["colors"].as_str()).unwrap_or("n/a"))
    } else {
        let mut lines = vec![format!("Sealed builds from {} pool cards ({set_code}):", pool.len())];
        for b in &data {
            lines.push(format!("{} — score {:.4}, {}+ lands", b["colors"].as_str().unwrap_or(""), b["score"].as_f64().unwrap_or(0.0), b["land_count"].as_i64().unwrap_or(17)));
        }
        lines.join("\n")
    };
    Ok(tool_ok(
        "workflows",
        json!({"set_code": set_code, "pool_size": pool.len(), "builds": data}),
        text,
    ))
}

pub fn rotation_check(app: &App, args: &Value) -> Result<ToolOutcome> {
    let requested = arg_string_array_opt(args, "cards")?;
    let concise = arg_fmt(args)? == "concise";
    let (cards, sets) = with_conn(app, |conn| Ok((store::load_cards(conn)?, store::load_sets(conn)?)))?;
    let reference = cards
        .iter()
        .filter_map(|c| parse_date_days(c.released_at()))
        .max()
        .unwrap_or(0);
    let mut set_rows = Vec::new();
    for s in &sets {
        let code = s["code"].as_str().unwrap_or("");
        let released = s["released_at"].as_str().unwrap_or("");
        let days = parse_date_days(released);
        let standard_legal = cards.iter().any(|c| c.set_code().eq_ignore_ascii_case(code) && c.legal_in("standard"));
        let rotating = days.map(|d| reference - d > 730).unwrap_or(false);
        set_rows.push(json!({
            "code": code,
            "name": s["name"],
            "released_at": released,
            "set_type": s["set_type"],
            "standard_legal": standard_legal,
            "rotating": rotating,
        }));
    }
    set_rows.sort_by(|a, b| b["released_at"].as_str().cmp(&a["released_at"].as_str()));
    let standard_sets: Vec<Value> = set_rows.iter().filter(|s| s["standard_legal"].as_bool().unwrap_or(false)).cloned().collect();
    let rotating_sets: Vec<Value> = set_rows.iter().filter(|s| s["rotating"].as_bool().unwrap_or(false)).cloned().collect();
    let mut card_status = Vec::new();
    for name in &requested {
        if let Some(card) = find_card(&cards, name, true).ok() {
            let set_released = sets
                .iter()
                .find(|s| s["code"].as_str().map(|c| c.eq_ignore_ascii_case(card.set_code())).unwrap_or(false))
                .and_then(|s| s["released_at"].as_str())
                .unwrap_or("");
            let rotating = parse_date_days(set_released).map(|d| reference - d > 730).unwrap_or(false);
            card_status.push(json!({
                "name": card.name(),
                "set": card.set_code(),
                "released_at": set_released,
                "standard_legality": card.legality("standard"),
                "rotating": rotating,
            }));
        } else {
            card_status.push(json!({"name": name, "error": "card not found"}));
        }
    }
    let text = if concise {
        format!("{} standard-legal sets, {} rotating sets", standard_sets.len(), rotating_sets.len())
    } else {
        format!(
            "Standard check relative to {}: {} standard-legal set(s), {} older/rotating set(s); {} card(s) checked.",
            reference,
            standard_sets.len(),
            rotating_sets.len(),
            card_status.len()
        )
    };
    Ok(tool_ok(
        "workflows",
        json!({
            "reference_ordinal_day": reference,
            "standard_sets": standard_sets,
            "rotating_sets": rotating_sets,
            "all_sets": set_rows,
            "card_status": card_status,
        }),
        text,
    ))
}

// ---------------------------------------------------------------------------
// Deck building and constructed workflows
// ---------------------------------------------------------------------------

pub fn theme_search(app: &App, args: &Value) -> Result<ToolOutcome> {
    let theme = arg_str(args, "theme")?;
    let identity = match arg_opt_str(args, "color_identity")? {
        Some(v) => Some(parse_color_identity(&v)?),
        None => None,
    };
    let fmt = match arg_opt_str(args, "format")? {
        Some(f) => Some(normalize_format(&f)?),
        None => None,
    };
    let max_price = arg_opt_f64(args, "max_price")?;
    let limit = arg_usize(args, "limit", 20)?;
    let concise = arg_fmt(args)? == "concise";
    let cards = starter_cards(app)?;
    let mut matched: Vec<(usize, Card)> = cards
        .into_iter()
        .filter(|c| fmt.map(|f| c.legal_in(f)).unwrap_or(true))
        .filter(|c| match &identity {
            Some(set) => identity_from_strings(&c.color_identity()).is_subset(set),
            None => true,
        })
        .filter(|c| match max_price {
            Some(p) => c.price_usd().map(|x| x <= p).unwrap_or(false),
            None => true,
        })
        .filter_map(|c| {
            let hay = format!("{} {} {}", c.name(), c.type_line(), c.oracle_text());
            let score = theme_score(&hay, &theme);
            if score > 0 { Some((score, c)) } else { None }
        })
        .collect();
    matched.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.edhrec_rank().unwrap_or(i64::MAX).cmp(&b.1.edhrec_rank().unwrap_or(i64::MAX))).then_with(|| a.1.name().cmp(b.1.name())));
    let total = matched.len();
    if limit > 0 && matched.len() > limit {
        matched.truncate(limit);
    }
    let data: Vec<Value> = matched
        .iter()
        .map(|(score, c)| {
            json!({
                "name": c.name(),
                "type_line": c.type_line(),
                "oracle_text": c.oracle_text(),
                "mana_cost": c.mana_cost(),
                "price_usd": c.raw.get("prices").and_then(|p| p.get("usd")),
                "score": score,
            })
        })
        .collect();
    let text = if matched.is_empty() {
        format!("No cards matched theme '{theme}'.")
    } else {
        let mut lines = vec![format!("{} card(s) matched theme '{}':", total, theme)];
        for (score, c) in &matched {
            lines.push(format!("{} [score {}] — {}", c.name(), score, if concise { c.type_line().to_string() } else { c.oracle_text().chars().take(100).collect() }));
        }
        lines.join("\n")
    };
    Ok(tool_ok(
        "workflows",
        json!({"theme": theme, "total_matches": total, "cards": data}),
        text,
    ))
}

pub fn build_around(app: &App, args: &Value) -> Result<ToolOutcome> {
    let seed_names = arg_string_array(args, "cards")?;
    if seed_names.is_empty() || seed_names.len() > 5 {
        return Err(anyhow!("cards must contain between 1 and 5 card names"));
    }
    let fmt = normalize_format(&arg_str(args, "format")?)?;
    let budget = arg_opt_f64(args, "budget")?;
    let limit = arg_usize(args, "limit", 20)?;
    let concise = arg_fmt(args)? == "concise";
    let (cards, combos) = with_conn(app, |conn| Ok((store::load_cards(conn)?, store::load_combos(conn)?)))?;
    let mut seeds = Vec::new();
    let mut keywords: BTreeSet<String> = BTreeSet::new();
    let mut type_words: BTreeSet<String> = BTreeSet::new();
    let mut seed_identity: BTreeSet<char> = BTreeSet::new();
    for name in &seed_names {
        let card = find_card(&cards, name, true)?;
        for k in card.keywords() {
            keywords.insert(k.to_lowercase());
        }
        for w in card.type_line().to_lowercase().split(|ch: char| !ch.is_ascii_alphanumeric()) {
            if w.len() > 2 {
                type_words.insert(w.to_string());
            }
        }
        seed_identity.extend(identity_from_strings(&card.color_identity()));
        seeds.push(card);
    }
    let seed_lower: BTreeSet<String> = seeds.iter().map(|c| c.name().to_lowercase()).collect();
    let mut candidates: Vec<(f64, Card)> = cards
        .iter()
        .filter(|c| c.legal_in(fmt) && !seed_lower.contains(&c.name().to_lowercase()))
        .filter(|c| match budget {
            Some(b) => c.price_usd().map(|p| p <= b).unwrap_or(false),
            None => true,
        })
        .filter_map(|c| {
            let kws: BTreeSet<String> = c.keywords().iter().map(|k| k.to_lowercase()).collect();
            let shared_kws = keywords.intersection(&kws).count();
            let ctypes: BTreeSet<String> = c.type_line().to_lowercase().split(|ch: char| !ch.is_ascii_alphanumeric()).filter(|w| w.len() > 2).map(String::from).collect();
            let shared_types = type_words.intersection(&ctypes).count();
            let cid = identity_from_strings(&c.color_identity());
            let overlap = seed_identity.intersection(&cid).count();
            let text_bonus = if keywords.iter().any(|k| c.oracle_text().to_lowercase().contains(k)) { 1 } else { 0 };
            let score = shared_kws as f64 * 3.0 + shared_types as f64 * 2.0 + overlap as f64 + text_bonus as f64;
            if score > 0.0 { Some((round4(score), c.clone())) } else { None }
        })
        .collect();
    candidates.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.1.name().cmp(b.1.name())));
    let total = candidates.len();
    if limit > 0 && candidates.len() > limit {
        candidates.truncate(limit);
    }
    let combos_found: Vec<Value> = seed_names
        .iter()
        .flat_map(|n| find_combos_for_card(&combos, n, None, 5))
        .collect();
    let data: Vec<Value> = candidates
        .iter()
        .map(|(score, c)| json!({"name": c.name(), "type_line": c.type_line(), "oracle_text": c.oracle_text(), "score": score, "price_usd": c.raw.get("prices").and_then(|p| p.get("usd"))}))
        .collect();
    let text = if concise {
        format!("{} synergy candidates", data.len())
    } else {
        let mut lines = vec![format!("Build-around candidates ({} found):", total)];
        for (score, c) in &candidates {
            lines.push(format!("{:.2} — {}", score, providers::card_line(c, false)));
        }
        lines.join("\n")
    };
    Ok(tool_ok(
        "workflows",
        json!({
            "seed_cards": seeds.iter().map(|c| c.name()).collect::<Vec<_>>(),
            "detected_keywords": keywords.into_iter().collect::<Vec<_>>(),
            "candidates": data,
            "combo_potential": combos_found,
            "sources": ["bulk", "spellbook"],
        }),
        text,
    ))
}

pub fn complete_deck(app: &App, args: &Value) -> Result<ToolOutcome> {
    let (main, _side) = deck_args(args, "decklist")?;
    let fmt = normalize_format(&arg_str(args, "format")?)?;
    let commander = arg_opt_str(args, "commander")?;
    let budget = arg_opt_f64(args, "budget")?;
    let concise = arg_fmt(args)? == "concise";
    let cards = starter_cards(app)?;
    let target = if commander.is_some() || fmt == "commander" {
        100
    } else if fmt == "limited" {
        40
    } else {
        60
    };
    let current: i64 = main.iter().map(|(q, _)| *q).sum();
    let present: BTreeSet<String> = main.iter().map(|(_, n)| n.to_lowercase()).collect();
    let mut categories: BTreeMap<String, i64> = ["lands", "creatures", "removal", "draw", "ramp", "other"].iter().map(|k| (k.to_string(), 0)).collect();
    for (qty, name) in &main {
        if let Some(card) = find_card_exact(&cards, name) {
            let ty = card.type_line().to_lowercase();
            let oracle = card.oracle_text().to_lowercase();
            let cat = if ty.contains("land") { "lands" }
                else if ty.contains("creature") { "creatures" }
                else if oracle.contains("destroy") || oracle.contains("exile") || oracle.contains("damage") { "removal" }
                else if oracle.contains("draw") { "draw" }
                else if oracle.contains("add {") || oracle.contains("search your library for a land") { "ramp" }
                else { "other" };
            *categories.entry(cat.to_string()).or_insert(0) += qty;
        } else {
            *categories.entry("other".to_string()).or_insert(0) += qty;
        }
    }
    let mut suggestions: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let mut pool: Vec<Card> = cards
        .iter()
        .filter(|c| c.legal_in(fmt))
        .filter(|c| !present.contains(&c.name().to_lowercase()))
        .filter(|c| match budget { Some(b) => c.price_usd().map(|p| p <= b).unwrap_or(false), None => true })
        .cloned()
        .collect();
    pool.sort_by(|a, b| a.edhrec_rank().unwrap_or(i64::MAX).cmp(&b.edhrec_rank().unwrap_or(i64::MAX)).then_with(|| a.name().cmp(b.name())));
    for c in pool {
        let ty = c.type_line().to_lowercase();
        let oracle = c.oracle_text().to_lowercase();
        let cat = if ty.contains("land") { "lands" }
            else if ty.contains("creature") { "creatures" }
            else if oracle.contains("destroy") || oracle.contains("exile") || oracle.contains("damage") { "removal" }
            else if oracle.contains("draw") { "draw" }
            else if oracle.contains("add {") { "ramp" }
            else { "other" };
        let list = suggestions.entry(cat.to_string()).or_default();
        if list.len() < 3 {
            list.push(json!({"name": c.name(), "type_line": c.type_line(), "price_usd": c.raw.get("prices").and_then(|p| p.get("usd"))}));
        }
    }
    let missing = (target - current).max(0);
    let text = if concise {
        format!("{current}/{target} cards ({missing} missing)")
    } else {
        format!(
            "Deck has {current} of {target} cards ({missing} missing). Categories: {}. Suggested additions: {}.",
            categories.iter().map(|(k, v)| format!("{k}:{v}")).collect::<Vec<_>>().join(", "),
            suggestions.iter().map(|(k, v)| format!("{k}=[{}]", v.iter().filter_map(|c| c["name"].as_str()).collect::<Vec<_>>().join(", "))).collect::<Vec<_>>().join("; ")
        )
    };
    Ok(tool_ok(
        "workflows",
        json!({
            "format": fmt,
            "target_size": target,
            "current_size": current,
            "missing": missing,
            "categories": categories,
            "suggestions": suggestions,
        }),
        text,
    ))
}

pub fn suggest_mana_base(app: &App, args: &Value) -> Result<ToolOutcome> {
    let (main, _side) = deck_args(args, "decklist")?;
    let fmt = normalize_format(&arg_str(args, "format")?)?;
    let total_override = arg_opt_f64(args, "total_lands")?.map(|v| v.max(0.0) as i64);
    let concise = arg_fmt(args)? == "concise";
    let cards = starter_cards(app)?;
    let mut pips: BTreeMap<char, f64> = BTreeMap::new();
    let mut resolved_count = 0i64;
    let mut cmc_sum = 0.0;
    let mut deck_identity: BTreeSet<char> = BTreeSet::new();
    for (qty, name) in &main {
        if let Some(card) = find_card_exact(&cards, name) {
            resolved_count += *qty;
            cmc_sum += card.cmc() * *qty as f64;
            deck_identity.extend(identity_from_strings(&card.color_identity()));
            for (c, n) in count_pips(card.mana_cost()) {
                *pips.entry(c).or_insert(0.0) += n * *qty as f64;
            }
        }
    }
    let avg_cmc = if resolved_count > 0 { cmc_sum / resolved_count as f64 } else { 0.0 };
    let land_count = total_override.unwrap_or(suggest_land_count(avg_cmc, fmt));
    let total_pips: f64 = pips.values().sum();
    let mut distribution: BTreeMap<String, i64> = BTreeMap::new();
    let basic_for = |c: char| match c { 'W' => "Plains", 'U' => "Island", 'B' => "Swamp", 'R' => "Mountain", 'G' => "Forest", _ => "Wastes" };
    let mut assigned = 0i64;
    if total_pips > 0.0 {
        for (c, n) in &pips {
            let count = ((n / total_pips) * land_count as f64).floor() as i64;
            assigned += count;
            *distribution.entry(basic_for(*c).to_string()).or_insert(0) += count;
        }
    }
    if assigned < land_count {
        if let Some((c, _)) = pips.iter().max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal)) {
            *distribution.entry(basic_for(*c).to_string()).or_insert(0) += land_count - assigned;
        } else {
            *distribution.entry("Wastes".to_string()).or_insert(0) += land_count;
        }
    }
    let duals: Vec<Value> = cards
        .iter()
        .filter(|c| c.type_line().to_lowercase().contains("land") && c.legal_in(fmt))
        .filter(|c| identity_from_strings(&c.color_identity()).is_subset(&deck_identity))
        .map(|c| json!({"name": c.name(), "color_identity": c.color_identity(), "oracle_text": c.oracle_text()}))
        .collect();
    let pips_json: Value = pips.iter().map(|(c, n)| (c.to_string(), json!(round2(*n)))).collect::<serde_json::Map<String, Value>>().into();
    let text = if concise {
        format!("{} lands ({:.1} avg CMC)", land_count, avg_cmc)
    } else {
        format!(
            "Average CMC {:.2}; recommended {} lands. Pips: {}. Basics: {}.",
            avg_cmc,
            land_count,
            pips.iter().map(|(c, n)| format!("{c}:{}", round2(*n))).collect::<Vec<_>>().join(" "),
            distribution.iter().map(|(k, v)| format!("{k}:{v}")).collect::<Vec<_>>().join(", ")
        )
    };
    Ok(tool_ok(
        "workflows",
        json!({
            "format": fmt,
            "avg_cmc": round2(avg_cmc),
            "color_pips": pips_json,
            "recommended_land_count": land_count,
            "basic_land_distribution": distribution,
            "dual_land_suggestions": duals,
        }),
        text,
    ))
}

pub fn price_comparison(app: &App, args: &Value) -> Result<ToolOutcome> {
    let names = arg_string_array(args, "cards")?;
    let concise = arg_fmt(args)? == "concise";
    let cards = starter_cards(app)?;
    let mut rows = Vec::new();
    let mut total = 0.0;
    for name in &names {
        let card = find_card(&cards, name, true)?;
        let prices = card.prices();
        let usd = prices.get("usd").and_then(|v| v.as_str()).and_then(|s| s.parse::<f64>().ok());
        let unit = card.price_usd().unwrap_or(0.0);
        total += unit;
        rows.push(json!({
            "name": card.name(),
            "usd": prices.get("usd").cloned().unwrap_or(Value::Null),
            "usd_foil": prices.get("usd_foil").cloned().unwrap_or(Value::Null),
            "eur": prices.get("eur").cloned().unwrap_or(Value::Null),
            "tix": prices.get("tix").cloned().unwrap_or(Value::Null),
            "effective_usd": unit,
            "usd_value": usd,
        }));
    }
    let text = if concise {
        format!("{} cards, total ${:.2}", rows.len(), round2(total))
    } else {
        let mut lines = vec![format!("Price comparison (total ${:.2} using USD/foil/other fallback):", round2(total))];
        for r in &rows {
            lines.push(format!(
                "{} — USD {} | foil {} | EUR {} | TIX {}",
                r["name"].as_str().unwrap_or(""),
                r["usd"],
                r["usd_foil"],
                r["eur"],
                r["tix"]
            ));
        }
        lines.join("\n")
    };
    Ok(tool_ok(
        "workflows",
        json!({"cards": rows, "total_usd": round2(total)}),
        text,
    ))
}

// ---------------------------------------------------------------------------
// Constructed workflows
// ---------------------------------------------------------------------------

pub fn metagame_snapshot(app: &App, args: &Value) -> Result<ToolOutcome> {
    let format = arg_str(args, "format")?.to_lowercase();
    let concise = arg_fmt(args)? == "concise";
    let list = with_conn(app, |conn| store::load_goldfish_metagame(conn, &format))?;
    if list.is_empty() {
        return Err(anyhow!("no metagame data for format '{format}'"));
    }
    let mut tier1 = Vec::new();
    let mut tier2 = Vec::new();
    let mut tier3 = Vec::new();
    let mut rows = Vec::new();
    for (i, a) in list.iter().enumerate() {
        let share = a["meta_share"].as_f64().unwrap_or(0.0);
        let tier = providers::tier_for_share(share);
        let row = json!({
            "rank": i + 1,
            "name": a["archetype"],
            "slug": a["slug"],
            "meta_share": share,
            "deck_count": a["deck_count"],
            "price_paper": a["price_paper"],
            "tier": tier,
        });
        match tier {
            "T1" => tier1.push(row.clone()),
            "T2" => tier2.push(row.clone()),
            _ => tier3.push(row.clone()),
        }
        rows.push(row);
    }
    let text = if concise {
        format!("{format}: T1={} T2={} T3={}", tier1.len(), tier2.len(), tier3.len())
    } else {
        let mut lines = vec![format!("{format} metagame snapshot (T1 >10%, T2 3-10%, T3 <3%):")];
        for r in &rows {
            lines.push(format!(
                "{} [{}] {} — {:.1}% ({} decks, ${:.2})",
                r["rank"], r["tier"].as_str().unwrap_or(""), r["name"].as_str().unwrap_or(""),
                r["meta_share"].as_f64().unwrap_or(0.0), r["deck_count"].as_i64().unwrap_or(0), r["price_paper"].as_f64().unwrap_or(0.0)
            ));
        }
        lines.join("\n")
    };
    Ok(tool_ok(
        "workflows",
        json!({"format": format, "tiers": {"tier1": tier1, "tier2": tier2, "tier3": tier3}, "archetypes": rows}),
        text,
    ))
}

pub fn archetype_decklist(app: &App, args: &Value) -> Result<ToolOutcome> {
    app.ensure_provider("goldfish")?;
    providers::goldfish_archetype_list(app, args)
}

pub fn archetype_comparison(app: &App, args: &Value) -> Result<ToolOutcome> {
    app.ensure_provider("goldfish")?;
    let format = arg_str(args, "format")?.to_lowercase();
    let names = arg_string_array(args, "archetypes")?;
    if names.len() < 2 || names.len() > 4 {
        return Err(anyhow!("archetypes must contain between 2 and 4 names"));
    }
    let concise = arg_fmt(args)? == "concise";
    let mut rows = Vec::new();
    let mut name_sets: Vec<(String, BTreeSet<String>)> = Vec::new();
    for name in &names {
        let a = providers::find_archetype(app, &format, name)?;
        let mainboard = a.get("decklist").and_then(|v| v.as_array()).cloned().unwrap_or_default();
        let sideboard = a.get("sideboard").and_then(|v| v.as_array()).cloned().unwrap_or_default();
        let main_count: i64 = mainboard.iter().filter_map(|c| c.get("qty").and_then(|v| v.as_i64())).sum();
        let side_count: i64 = sideboard.iter().filter_map(|c| c.get("qty").and_then(|v| v.as_i64())).sum();
        let set: BTreeSet<String> = mainboard.iter().filter_map(|c| c.get("name").and_then(|v| v.as_str()).map(String::from)).collect();
        name_sets.push((a["archetype"].as_str().unwrap_or("").to_string(), set));
        rows.push(json!({
            "name": a["archetype"],
            "slug": a["slug"],
            "meta_share": a["meta_share"],
            "deck_count": a["deck_count"],
            "price_paper": a["price_paper"],
            "colors": a["colors"],
            "mainboard_size": main_count,
            "sideboard_size": side_count,
        }));
    }
    let shared: Vec<String> = if name_sets.is_empty() {
        Vec::new()
    } else {
        let mut iter = name_sets.iter().map(|(_, s)| s.clone());
        let first = iter.next().unwrap();
        iter.fold(first, |acc, s| acc.intersection(&s).cloned().collect()).into_iter().collect()
    };
    let text = if concise {
        format!("{} archetypes compared", rows.len())
    } else {
        let mut lines = vec![format!("{format} archetype comparison:")];
        for r in &rows {
            lines.push(format!(
                "{} — {:.1}% (${:.2}), colors {}, mainboard {}",
                r["name"].as_str().unwrap_or(""), r["meta_share"].as_f64().unwrap_or(0.0),
                r["price_paper"].as_f64().unwrap_or(0.0), r["colors"], r["mainboard_size"]
            ));
        }
        if !shared.is_empty() {
            lines.push(format!("Shared staples: {}", shared.join(", ")));
        }
        lines.join("\n")
    };
    Ok(tool_ok(
        "workflows",
        json!({"format": format, "archetypes": rows, "shared_staples": shared}),
        text,
    ))
}

pub fn format_entry_guide(app: &App, args: &Value) -> Result<ToolOutcome> {
    let fmt = normalize_format(&arg_str(args, "format")?)?;
    let budget = arg_opt_f64(args, "budget")?;
    let concise = arg_fmt(args)? == "concise";
    let rules = format_rules(fmt);
    let meta = if app.config.enable_goldfish {
        with_conn(app, |conn| store::load_goldfish_metagame(conn, fmt)).unwrap_or_default()
    } else {
        Vec::new()
    };
    let mut archetypes: Vec<Value> = meta
        .iter()
        .filter(|a| match budget { Some(b) => a["price_paper"].as_f64().unwrap_or(f64::MAX) <= b, None => true })
        .map(|a| json!({"name": a["archetype"], "slug": a["slug"], "meta_share": a["meta_share"], "price_paper": a["price_paper"], "colors": a["colors"]}))
        .collect();
    archetypes.sort_by(|a, b| a["price_paper"].as_f64().partial_cmp(&b["price_paper"].as_f64()).unwrap_or(std::cmp::Ordering::Equal));
    let recommended = archetypes.first().cloned();
    let staples = if app.config.enable_goldfish {
        with_conn(app, |conn| store::load_goldfish_staples(conn, fmt)).unwrap_or_default()
    } else {
        Vec::new()
    };
    let text = if concise {
        format!("{fmt}: {} archetypes", archetypes.len())
    } else {
        format!(
            "Entering {fmt}: deck minimum {}, sideboard max {:?}, copy limit {:?}, singleton {}. {} affordable archetype(s); recommended: {}.",
            rules.min_main, rules.max_sideboard, rules.max_copies, rules.singleton,
            archetypes.len(),
            recommended.as_ref().and_then(|r| r["name"].as_str()).unwrap_or("none in fixture")
        )
    };
    Ok(tool_ok(
        "workflows",
        json!({
            "format": fmt,
            "rules": {
                "min_main": rules.min_main,
                "max_sideboard": rules.max_sideboard,
                "max_copies": rules.max_copies,
                "singleton": rules.singleton,
                "check_color_identity": rules.check_color_identity,
                "restricted_as_one": rules.restricted_as_one,
            },
            "archetypes": archetypes,
            "recommended_deck": recommended,
            "staples": staples,
        }),
        text,
    ))
}

fn deck_color_identity(cards: &[Card], names: &[String]) -> BTreeSet<char> {
    let mut out = BTreeSet::new();
    for n in names {
        if let Some(c) = find_card_exact(cards, n) {
            out.extend(identity_from_strings(&c.color_identity()));
        }
    }
    out
}

pub fn suggest_sideboard(app: &App, args: &Value) -> Result<ToolOutcome> {
    let (main, _side) = deck_args(args, "decklist")?;
    let fmt = normalize_format(&arg_str(args, "format")?)?;
    let meta_context = arg_opt_str(args, "meta_context")?;
    let concise = arg_fmt(args)? == "concise";
    let cards = starter_cards(app)?;
    let deck_names: Vec<String> = main.iter().map(|(_, n)| n.clone()).collect();
    let deck_identity = deck_color_identity(&cards, &deck_names);
    let present: BTreeSet<String> = deck_names.iter().map(|n| n.to_lowercase()).collect();
    let mut candidates: Vec<Card> = cards
        .iter()
        .filter(|c| c.legal_in(fmt) && !present.contains(&c.name().to_lowercase()))
        .filter(|c| identity_from_strings(&c.color_identity()).is_subset(&deck_identity))
        .cloned()
        .collect();
    candidates.sort_by(|a, b| a.edhrec_rank().unwrap_or(i64::MAX).cmp(&b.edhrec_rank().unwrap_or(i64::MAX)).then_with(|| a.name().cmp(b.name())));
    let mut categories: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for cat in ["graveyard_hate", "removal", "counterspells", "board_wipes", "other"] {
        categories.insert(cat.to_string(), Vec::new());
    }
    for c in &candidates {
        let oracle = c.oracle_text().to_lowercase();
        let cat = if oracle.contains("graveyard") { "graveyard_hate" }
            else if oracle.contains("destroy all") || oracle.contains("each creature") { "board_wipes" }
            else if oracle.contains("counter target") { "counterspells" }
            else if oracle.contains("destroy") || oracle.contains("exile") || oracle.contains("damage") { "removal" }
            else { "other" };
        let list = categories.get_mut(cat).unwrap();
        if list.len() < 4 {
            list.push(json!({"name": c.name(), "type_line": c.type_line(), "oracle_text": c.oracle_text(), "category": cat}));
        }
    }
    let total_candidates: usize = categories.values().map(|v| v.len()).sum();
    if total_candidates > 15 {
        // Trim deterministically to 15 across categories in declared order.
        let mut remaining = 15usize;
        for cat in ["graveyard_hate", "removal", "counterspells", "board_wipes", "other"] {
            if let Some(list) = categories.get_mut(cat) {
                list.truncate(remaining);
                remaining = remaining.saturating_sub(list.len());
            }
        }
    }
    let text = if concise {
        format!("{} sideboard candidate(s) in {}", total_candidates.min(15), fmt)
    } else {
        format!(
            "Sideboard suggestions for {fmt} (deck colours {}): {}.",
            deck_identity.iter().collect::<String>(),
            categories.iter().map(|(k, v)| format!("{k}=[{}]", v.iter().filter_map(|c| c["name"].as_str()).collect::<Vec<_>>().join(", "))).collect::<Vec<_>>().join("; ")
        )
    };
    let _ = meta_context;
    Ok(tool_ok(
        "workflows",
        json!({
            "format": fmt,
            "deck_colors": deck_identity.iter().map(|c| c.to_string()).collect::<Vec<_>>(),
            "categories": categories,
            "total_candidates": total_candidates,
            "notes": ["Candidates are filtered to the deck colour identity and local format legality."],
        }),
        text,
    ))
}

pub fn sideboard_guide(app: &App, args: &Value) -> Result<ToolOutcome> {
    let (main, _) = deck_args(args, "decklist")?;
    let (side, _) = deck_args(args, "sideboard")?;
    let fmt = normalize_format(&arg_str(args, "format")?)?;
    let matchup = arg_str(args, "matchup")?;
    let concise = arg_fmt(args)? == "concise";
    let cards = starter_cards(app)?;
    let lower_matchup = matchup.to_lowercase();
    let strategy = if lower_matchup.contains("control") {
        "grindy/resilient threats"
    } else if lower_matchup.contains("combo") || lower_matchup.contains("storm") {
        "disrupt combo"
    } else if lower_matchup.contains("aggro") || lower_matchup.contains("burn") || lower_matchup.contains("tempo") {
        "stabilize and remove threats"
    } else if lower_matchup.contains("graveyard") || lower_matchup.contains("reanimator") || lower_matchup.contains("dredge") {
        "hate graveyards"
    } else {
        "midrange interaction"
    };
    let mut ins = Vec::new();
    for (_, name) in &side {
        let oracle = find_card_exact(&cards, name).map(|c| c.oracle_text().to_lowercase()).unwrap_or_default();
        let reason = if oracle.contains("graveyard") && (lower_matchup.contains("graveyard") || lower_matchup.contains("reanimator") || lower_matchup.contains("dredge")) {
            "graveyard hate attacks the matchup plan".to_string()
        } else if oracle.contains("counter target") && (lower_matchup.contains("control") || lower_matchup.contains("combo") || lower_matchup.contains("storm")) {
            "counterspell answers key spells".to_string()
        } else if (oracle.contains("destroy") || oracle.contains("exile") || oracle.contains("damage")) && (lower_matchup.contains("aggro") || lower_matchup.contains("creature")) {
            "removal interacts with opposing creatures".to_string()
        } else {
            "flex sideboard option".to_string()
        };
        ins.push(json!({"name": name, "reason": reason}));
    }
    let mut outs: Vec<Value> = main
        .iter()
        .take(5)
        .map(|(_, name)| json!({"name": name, "reason": "trim slower or narrow maindeck card on the play/draw for this matchup"}))
        .collect();
    let swaps = ins.len().min(outs.len());
    outs.truncate(swaps);
    ins.truncate(swaps.max(1).min(ins.len()));
    let text = if concise {
        format!("{} IN / {} OUT vs {}", ins.len(), outs.len(), matchup)
    } else {
        format!(
            "Sideboard guide vs {matchup} ({fmt}) — strategy: {strategy}. IN: {}; OUT: {}.",
            ins.iter().filter_map(|v| v["name"].as_str()).collect::<Vec<_>>().join(", "),
            outs.iter().filter_map(|v| v["name"].as_str()).collect::<Vec<_>>().join(", ")
        )
    };
    Ok(tool_ok(
        "workflows",
        json!({
            "format": fmt,
            "matchup": matchup,
            "strategy": strategy,
            "in": ins,
            "out": outs,
            "balanced_swaps": swaps,
        }),
        text,
    ))
}

pub fn sideboard_matrix(app: &App, args: &Value) -> Result<ToolOutcome> {
    let (_main, _) = deck_args(args, "decklist")?;
    let (side, _) = deck_args(args, "sideboard")?;
    let fmt = normalize_format(&arg_str(args, "format")?)?;
    let mut matchups = arg_string_array_opt(args, "matchups")?;
    if matchups.is_empty() {
        let meta = if app.config.enable_goldfish {
            with_conn(app, |conn| store::load_goldfish_metagame(conn, fmt)).unwrap_or_default()
        } else {
            Vec::new()
        };
        matchups = meta.iter().filter_map(|a| a["archetype"].as_str().map(String::from)).collect();
        if matchups.is_empty() {
            matchups = vec!["Aggro".into(), "Control".into(), "Combo".into()];
        }
    }
    let cards = starter_cards(app)?;
    let mut rows = Vec::new();
    for (_, name) in &side {
        let oracle = find_card_exact(&cards, name).map(|c| c.oracle_text().to_lowercase()).unwrap_or_default();
        let mut cells = serde_json::Map::new();
        for m in &matchups {
            let lm = m.to_lowercase();
            let verdict = if oracle.contains("graveyard") && (lm.contains("dredge") || lm.contains("reanimator") || lm.contains("graveyard")) {
                "IN"
            } else if oracle.contains("counter target") && (lm.contains("control") || lm.contains("combo") || lm.contains("storm")) {
                "IN"
            } else if (oracle.contains("destroy") || oracle.contains("exile") || oracle.contains("damage")) && (lm.contains("aggro") || lm.contains("tempo") || lm.contains("burn")) {
                "IN"
            } else if oracle.contains("creature") && lm.contains("control") {
                "OUT"
            } else {
                "FLEX"
            };
            cells.insert(m.clone(), json!(verdict));
        }
        rows.push(json!({"card": name, "cells": Value::Object(cells)}));
    }
    let concise = arg_fmt(args)? == "concise";
    let text = if concise {
        format!("sideboard matrix: {} cards x {} matchups", rows.len(), matchups.len())
    } else {
        let mut lines = vec![format!("Sideboard matrix ({fmt}) matchups: {}", matchups.join(", "))];
        for r in &rows {
            lines.push(format!(
                "{} — {}",
                r["card"].as_str().unwrap_or(""),
                matchups.iter().map(|m| format!("{}:{}", m, r["cells"].get(m).and_then(|v| v.as_str()).unwrap_or("FLEX"))).collect::<Vec<_>>().join(" ")
            ));
        }
        lines.join("\n")
    };
    Ok(tool_ok(
        "workflows",
        json!({"format": fmt, "matchups": matchups, "rows": rows}),
        text,
    ))
}

pub fn deck_validate(app: &App, args: &Value) -> Result<ToolOutcome> {
    let (main, mut side) = deck_args(args, "decklist")?;
    let fmt = normalize_format(&arg_str(args, "format")?)?;
    let commander = arg_opt_str(args, "commander")?;
    let extra_side = arg_string_array_opt(args, "sideboard")?;
    if !extra_side.is_empty() {
        let (s_main, s_side) = parse_decklist_split(&extra_side);
        side.extend(s_main);
        side.extend(s_side);
    }
    let concise = arg_fmt(args)? == "concise";
    let rules = format_rules(fmt);
    let cards = starter_cards(app)?;
    let mut errors: Vec<String> = Vec::new();
    let main_count: i64 = main.iter().map(|(q, _)| *q).sum();
    let side_count: i64 = side.iter().map(|(q, _)| *q).sum();
    if main_count < rules.min_main {
        errors.push(format!("deck has {main_count} cards; {fmt} requires at least {}", rules.min_main));
    }
    if let Some(max_side) = rules.max_sideboard {
        if side_count > max_side {
            errors.push(format!("sideboard has {side_count} cards; {fmt} allows at most {max_side}"));
        }
    }
    // Copy limits (basic lands exempt)
    let mut counts: BTreeMap<String, (i64, String)> = BTreeMap::new();
    for (qty, name) in &main {
        let entry = counts.entry(name.to_lowercase()).or_insert((0, name.clone()));
        entry.0 += qty;
    }
    for (lower, (qty, name)) in &counts {
        if is_basic_land(name) {
            continue;
        }
        let mut limit = rules.max_copies;
        if rules.restricted_as_one {
            if let Some(card) = find_card_exact(&cards, name) {
                if card.legality(fmt) == "restricted" {
                    limit = Some(1);
                }
            }
        }
        if let Some(max) = limit {
            if *qty > max {
                errors.push(format!("too many copies of {name}: {qty} > {max}"));
            }
        }
        let _ = lower;
    }
    // Card legality / unknown cards / rarity
    let mut resolved: Vec<Card> = Vec::new();
    for (_, name) in &main {
        if is_basic_land(name) {
            continue;
        }
        match find_card_exact(&cards, name) {
            Some(card) => {
                if !card.legal_in(fmt) {
                    let leg = card.legality(fmt);
                    if leg != "restricted" {
                        errors.push(format!("{name} is {leg} in {fmt}"));
                    }
                }
                if fmt == "pauper" && card.rarity() != "common" && !card.keywords().iter().any(|k| k.eq_ignore_ascii_case("basic land")) {
                    errors.push(format!("{name} is {} rarity; pauper requires common", card.rarity()));
                }
                resolved.push(card);
            }
            None => errors.push(format!("unknown card: {name}")),
        }
    }
    // Commander colour identity
    if rules.check_color_identity {
        match &commander {
            Some(cmd_name) => match find_card_exact(&cards, cmd_name) {
                Some(cmd_card) => {
                    let identity = identity_from_strings(&cmd_card.color_identity());
                    for card in &resolved {
                        if !identity_from_strings(&card.color_identity()).is_subset(&identity) {
                            errors.push(format!(
                                "{} has colour identity {} outside commander {} ({})",
                                card.name(),
                                card.color_identity().join(""),
                                cmd_card.name(),
                                cmd_card.color_identity().join("")
                            ));
                        }
                    }
                }
                None => errors.push(format!("commander not found: {cmd_name}")),
            },
            None => errors.push(format!("commander is required for {fmt}")),
        }
    }
    let valid = errors.is_empty();
    let text = if concise {
        format!("{} ({fmt})", if valid { "VALID" } else { "INVALID" })
    } else if valid {
        format!("VALID {fmt} deck: {main_count} mainboard, {side_count} sideboard.")
    } else {
        let mut lines = vec![format!("INVALID {fmt} deck: {main_count} mainboard, {side_count} sideboard.")];
        for e in &errors {
            lines.push(format!("- {e}"));
        }
        lines.join("\n")
    };
    Ok(tool_ok(
        "workflows",
        json!({
            "format": fmt,
            "valid": valid,
            "errors": errors,
            "main_count": main_count,
            "sideboard_count": side_count,
            "min_main": rules.min_main,
            "max_sideboard": rules.max_sideboard,
            "max_copies": rules.max_copies,
            "singleton": rules.singleton,
        }),
        text,
    ))
}

// ---------------------------------------------------------------------------
// Rules tools
// ---------------------------------------------------------------------------

fn resolve_mechanic(rules: &[Value], keywords: &[Value], input: &str) -> Result<(String, Value)> {
    let trimmed = input.trim();
    if trimmed.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) {
        if let Some(rule) = find_rule_number(rules, trimmed) {
            return Ok((trimmed.to_string(), rule));
        }
    }
    find_keyword_rule(rules, keywords, trimmed)
        .ok_or_else(|| anyhow!("unknown rule or mechanic: '{trimmed}'"))
}

pub fn rules_lookup(app: &App, args: &Value) -> Result<ToolOutcome> {
    let query = match arg_str(args, "query") {
        Ok(q) => q,
        Err(_) => arg_str(args, "number")?,
    };
    let section = arg_opt_str(args, "section")?;
    let concise = arg_fmt(args)? == "concise";
    let (rules, keywords) = with_conn(app, |conn| Ok((store::load_rules(conn)?, store::load_keywords(conn)?)))?;
    let (matched, rule) = match resolve_mechanic(&rules, &keywords, &query) {
        Ok(found) => found,
        Err(err) => {
            if let Some(sec) = &section {
                let sec_l = sec.to_lowercase();
                let q_l = query.to_lowercase();
                let found = rules.iter().find(|r| {
                    r["section"].as_str().unwrap_or("").to_lowercase().contains(&sec_l)
                        && (r["title"].as_str().unwrap_or("").to_lowercase().contains(&q_l)
                            || r["text"].as_str().unwrap_or("").to_lowercase().contains(&q_l))
                });
                match found {
                    Some(r) => ("section_search".to_string(), (*r).clone()),
                    None => return Err(err),
                }
            } else {
                return Err(err);
            }
        }
    };
    let text = if concise {
        format!("{}: {}", rule["number"].as_str().unwrap_or(""), rule["title"].as_str().unwrap_or(""))
    } else {
        format!("{} — {}\n{}", rule["number"].as_str().unwrap_or(""), rule["title"].as_str().unwrap_or(""), rule["text"].as_str().unwrap_or(""))
    };
    Ok(tool_ok(
        "rules",
        json!({
            "query": query,
            "section": section,
            "matched_by": matched,
            "rule": rule,
            "rules": [rule],
            "definition": rule["text"],
        }),
        text,
    ))
}

pub fn keyword_explain(app: &App, args: &Value) -> Result<ToolOutcome> {
    let keyword = arg_str(args, "keyword")?;
    let concise = arg_fmt(args)? == "concise";
    let (rules, keywords, cards) = with_conn(app, |conn| {
        Ok((store::load_rules(conn)?, store::load_keywords(conn)?, store::load_cards(conn)?))
    })?;
    let (num, rule) = find_keyword_rule(&rules, &keywords, &keyword)
        .ok_or_else(|| anyhow!("keyword not found: '{keyword}'"))?;
    let examples: Vec<Value> = cards
        .iter()
        .filter(|c| {
            c.keywords().iter().any(|k| k.eq_ignore_ascii_case(&keyword))
                || c.oracle_text().to_lowercase().contains(&keyword.to_lowercase())
        })
        .map(|c| json!({"name": c.name(), "type_line": c.type_line(), "oracle_text": c.oracle_text()}))
        .collect();
    let text = if concise {
        format!("{}: rule {}", keyword, num)
    } else {
        format!(
            "{} (rule {}): {}\nExample local cards: {}",
            keyword,
            num,
            rule["text"].as_str().unwrap_or(""),
            examples.iter().filter_map(|e| e["name"].as_str()).collect::<Vec<_>>().join(", ")
        )
    };
    Ok(tool_ok(
        "rules",
        json!({"keyword": keyword, "rule_number": num, "rule": rule, "example_cards": examples}),
        text,
    ))
}

pub fn rules_interaction(app: &App, args: &Value) -> Result<ToolOutcome> {
    let a = arg_str(args, "mechanic_a")?;
    let b = arg_str(args, "mechanic_b")?;
    let concise = arg_fmt(args)? == "concise";
    let (rules, keywords) = with_conn(app, |conn| Ok((store::load_rules(conn)?, store::load_keywords(conn)?)))?;
    let (num_a, rule_a) = resolve_mechanic(&rules, &keywords, &a)?;
    let (num_b, rule_b) = resolve_mechanic(&rules, &keywords, &b)?;
    let la = a.to_lowercase();
    let lb = b.to_lowercase();
    let pair = format!("{la}|{lb}");
    let mut notes = Vec::new();
    if pair.contains("deathtouch") && pair.contains("trample") {
        notes.push("Deathtouch + trample: assign only 1 damage to each blocker as lethal, then the rest to the defending player or planeswalker. (Rules 702.2, 702.19, 510.4)".to_string());
    } else if pair.contains("deathtouch") && (pair.contains("first strike") || pair.contains("double strike")) {
        notes.push("Deathtouch + first strike: 1 damage is lethal; the blocker is destroyed in the first strike damage step before it can deal regular combat damage. (Rules 702.2, 702.5)".to_string());
    } else if pair.contains("lifelink") && pair.contains("trample") {
        notes.push("Lifelink + trample: life is gained for all damage dealt, including excess damage to the player. (Rules 702.15, 702.19)".to_string());
    } else {
        notes.push("Apply each mechanic's rule in the relevant turn/combat step; state-based actions are checked whenever a player would receive priority. (Rule 704.5)".to_string());
    }
    let text = if concise {
        format!("{} + {}: {}", rule_a["title"].as_str().unwrap_or(&a), rule_b["title"].as_str().unwrap_or(&b), notes.join(" "))
    } else {
        format!(
            "{} ({}) + {} ({}):\n{}\n{}",
            rule_a["title"].as_str().unwrap_or(&a), num_a,
            rule_b["title"].as_str().unwrap_or(&b), num_b,
            notes.join("\n"),
            format!("Rule {}: {}\nRule {}: {}", num_a, rule_a["text"].as_str().unwrap_or(""), num_b, rule_b["text"].as_str().unwrap_or(""))
        )
    };
    Ok(tool_ok(
        "rules",
        json!({
            "mechanic_a": a,
            "mechanic_b": b,
            "rules": [
                {"number": num_a, "rule": rule_a},
                {"number": num_b, "rule": rule_b},
            ],
            "interaction_notes": notes,
        }),
        text,
    ))
}

pub fn rules_scenario(app: &App, args: &Value) -> Result<ToolOutcome> {
    let scenario = arg_str(args, "scenario")?;
    let concise = arg_fmt(args)? == "concise";
    let (rules, keywords) = with_conn(app, |conn| Ok((store::load_rules(conn)?, store::load_keywords(conn)?)))?;
    let detected = extract_keywords_from_text(&rules, &keywords, &scenario);
    let mut matched = Vec::new();
    for kw in &detected {
        if let Some((num, rule)) = find_keyword_rule(&rules, &keywords, kw) {
            matched.push(json!({"keyword": kw, "number": num, "rule": rule}));
        }
    }
    let framework = vec![
        "Identify the turn step and which player has priority.",
        "Apply replacement effects, then resolve spells/abilities in order.",
        "Assign combat damage simultaneously, then check state-based actions.",
        "Apply triggered abilities after state-based actions before priority is given again.",
    ];
    let text = if concise {
        format!("Detected mechanics: {}", if detected.is_empty() { "none".into() } else { detected.join(", ") })
    } else {
        let mut lines = vec![format!("Scenario: {scenario}")];
        if !detected.is_empty() {
            lines.push(format!("Detected mechanics: {}", detected.join(", ")));
            for m in &matched {
                lines.push(format!("- {} ({}): {}", m["keyword"].as_str().unwrap_or(""), m["number"].as_str().unwrap_or(""), m["rule"]["text"].as_str().unwrap_or("")));
            }
        }
        lines.push("Framework:".into());
        for f in &framework {
            lines.push(format!("- {f}"));
        }
        lines.join("\n")
    };
    Ok(tool_ok(
        "rules",
        json!({"scenario": scenario, "detected_keywords": detected, "rules": matched, "framework": framework}),
        text,
    ))
}

pub fn combat_calculator(app: &App, args: &Value) -> Result<ToolOutcome> {
    let attackers = arg_string_array(args, "attackers")?;
    let blockers = arg_string_array_opt(args, "blockers")?;
    let keywords = arg_string_array_opt(args, "keywords")?;
    let concise = arg_fmt(args)? == "concise";
    let cards = starter_cards(app)?;
    let result = combat_calculator_inner(&cards, &attackers, &blockers, &keywords)?;
    let mut lines = vec!["Combat calculation:".to_string()];
    if let Some(assignments) = result["assignments"].as_array() {
        for a in assignments {
            lines.push(format!(
                "{} vs {} — to blocker {}, to player {}, attacker destroyed {}, blocker destroyed {}, life gain {}",
                a["attacker"].as_str().unwrap_or(""),
                a["blocker"].as_str().unwrap_or("none"),
                a["damage_to_blocker"],
                a["damage_to_player"],
                a["attacker_destroyed"],
                a["blocker_destroyed"],
                a["life_gain"]
            ));
            if concise {
                break;
            }
        }
    }
    let text = lines.join("\n");
    Ok(tool_ok("rules", result, text))
}

fn combat_calculator_inner(cards: &[Card], attackers: &[String], blockers: &[String], keywords: &[String]) -> Result<Value> {
    crate::engine::combat_calculator(cards, attackers, blockers, keywords)
}

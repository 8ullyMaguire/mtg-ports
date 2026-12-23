//! Tool dispatch, MCP resource resolution and prompt rendering.

use crate::app::{App, ToolOutcome};
use crate::defs;
use crate::engine::*;
use crate::providers;
use crate::store::{self, Card};
use crate::util::*;
use crate::workflows;
use anyhow::{anyhow, Result};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub fn dispatch_tool(app: &App, name: &str, args: &Value) -> Result<ToolOutcome> {
    use providers as p;
    use workflows as w;
    match name {
        "ping" => p::ping(app, args),
        "scryfall_search_cards" => p::scryfall_search_cards(app, args),
        "scryfall_card_details" => p::scryfall_card_details(app, args),
        "scryfall_card_price" => p::scryfall_card_price(app, args),
        "scryfall_card_rulings" => p::scryfall_card_rulings(app, args),
        "scryfall_set_info" => p::scryfall_set_info(app, args),
        "scryfall_whats_new" => p::scryfall_whats_new(app, args),
        "bulk_card_lookup" => p::bulk_card_lookup(app, args),
        "bulk_card_search" => p::bulk_card_search(app, args),
        "bulk_format_legality" => p::bulk_format_legality(app, args),
        "bulk_format_search" => p::bulk_format_search(app, args),
        "bulk_format_staples" => p::bulk_format_staples(app, args),
        "bulk_ban_list" => p::bulk_ban_list(app, args),
        "bulk_card_in_formats" => p::bulk_card_in_formats(app, args),
        "bulk_random_card" => p::bulk_random_card(app, args),
        "bulk_similar_cards" => p::bulk_similar_cards(app, args),
        "spellbook_find_combos" => p::spellbook_find_combos(app, args),
        "spellbook_combo_details" => p::spellbook_combo_details(app, args),
        "spellbook_find_decklist_combos" => p::spellbook_find_decklist_combos(app, args),
        "spellbook_estimate_bracket" => p::spellbook_estimate_bracket(app, args),
        "draft_card_ratings" => p::draft_card_ratings(app, args),
        "draft_archetype_stats" => p::draft_archetype_stats(app, args),
        "edhrec_commander_staples" => p::edhrec_commander_staples(app, args),
        "edhrec_card_synergy" => p::edhrec_card_synergy(app, args),
        "moxfield_decklist" => p::moxfield_decklist(app, args),
        "moxfield_deck_info" => p::moxfield_deck_info(app, args),
        "moxfield_search_decks" => p::moxfield_search_decks(app, args),
        "moxfield_user_decks" => p::moxfield_user_decks(app, args),
        "spicerack_recent_tournaments" => p::spicerack_recent_tournaments(app, args),
        "spicerack_tournament_results" => p::spicerack_tournament_results(app, args),
        "spicerack_format_decklists" => p::spicerack_format_decklists(app, args),
        "goldfish_metagame" => p::goldfish_metagame(app, args),
        "goldfish_archetype_list" => p::goldfish_archetype_list(app, args),
        "goldfish_format_staples" => p::goldfish_format_staples(app, args),
        "goldfish_deck_price" => p::goldfish_deck_price(app, args),
        "commander_overview" => w::commander_overview(app, args),
        "evaluate_upgrade" => w::evaluate_upgrade(app, args),
        "draft_pack_pick" => w::draft_pack_pick(app, args),
        "suggest_cuts" => w::suggest_cuts(app, args),
        "card_comparison" => w::card_comparison(app, args),
        "budget_upgrade" => w::budget_upgrade(app, args),
        "deck_analysis" => w::deck_analysis(app, args),
        "set_overview" => w::set_overview(app, args),
        "theme_search" => w::theme_search(app, args),
        "build_around" => w::build_around(app, args),
        "complete_deck" => w::complete_deck(app, args),
        "commander_comparison" => w::commander_comparison(app, args),
        "tribal_staples" => w::tribal_staples(app, args),
        "precon_upgrade" => w::precon_upgrade(app, args),
        "color_identity_staples" => w::color_identity_staples(app, args),
        "sealed_pool_build" => w::sealed_pool_build(app, args),
        "draft_signal_read" => w::draft_signal_read(app, args),
        "draft_log_review" => w::draft_log_review(app, args),
        "rotation_check" => w::rotation_check(app, args),
        "metagame_snapshot" => w::metagame_snapshot(app, args),
        "archetype_decklist" => w::archetype_decklist(app, args),
        "archetype_comparison" => w::archetype_comparison(app, args),
        "format_entry_guide" => w::format_entry_guide(app, args),
        "suggest_sideboard" => w::suggest_sideboard(app, args),
        "sideboard_guide" => w::sideboard_guide(app, args),
        "sideboard_matrix" => w::sideboard_matrix(app, args),
        "deck_validate" => w::deck_validate(app, args),
        "suggest_mana_base" => w::suggest_mana_base(app, args),
        "price_comparison" => w::price_comparison(app, args),
        "rules_lookup" => w::rules_lookup(app, args),
        "keyword_explain" => w::keyword_explain(app, args),
        "rules_interaction" => w::rules_interaction(app, args),
        "rules_scenario" => w::rules_scenario(app, args),
        "combat_calculator" => w::combat_calculator(app, args),
        _ => Err(anyhow!("unknown tool: {name}")),
    }
}

pub fn tools_catalog() -> Value {
    let tools: Vec<Value> = defs::tool_defs()
        .into_iter()
        .map(|d| {
            json!({
                "name": d.name,
                "description": d.description,
                "inputSchema": d.input_schema,
                "annotations": {
                    "readOnlyHint": true,
                    "idempotentHint": true,
                    "openWorldHint": d.open_world,
                },
                "_meta": {
                    "provider": d.provider,
                    "tags": d.tags,
                    "fastmcp": {
                        "tags": d.tags,
                    },
                },
            })
        })
        .collect();
    json!({"tools": tools})
}

pub fn prompts_catalog() -> Value {
    let prompts: Vec<Value> = defs::prompt_defs()
        .into_iter()
        .map(|p| {
            let args: Vec<Value> = p
                .args
                .iter()
                .map(|a| json!({"name": a.name, "description": a.description, "required": a.required}))
                .collect();
            json!({"name": p.name, "description": p.description, "arguments": args})
        })
        .collect();
    json!({"prompts": prompts})
}

pub fn render_prompt(name: &str, args: &Value) -> Result<Value> {
    let def = defs::prompt_find(name).ok_or_else(|| anyhow!("unknown prompt: {name}"))?;
    for a in &def.args {
        if a.required {
            match args.get(&a.name).and_then(|v| v.as_str()) {
                Some(s) if !s.trim().is_empty() => {}
                _ => return Err(anyhow!("missing required prompt argument: {}", a.name)),
            }
        }
    }
    let mut rendered_args = Vec::new();
    for a in &def.args {
        let v = args.get(&a.name).and_then(|v| v.as_str()).unwrap_or("").to_string();
        rendered_args.push(format!("{}: {}", a.name, if v.is_empty() { "(optional, omitted)" } else { &v }));
    }
    let tool_hint = match name {
        "evaluate_commander_swap" => "Use suggest_cuts, card_comparison, evaluate_upgrade and deck_validate with the local fixtures.",
        "deck_health_check" => "Use deck_analysis, deck_validate and suggest_mana_base.",
        "draft_strategy" => "Use set_overview, draft_card_ratings and draft_signal_read.",
        "find_upgrades" => "Use budget_upgrade and precon_upgrade.",
        "evaluate_collection" => "Use price_comparison and card_comparison.",
        "rules_question" => "Use rules_lookup, keyword_explain and rules_interaction.",
        "sealed_session" => "Use sealed_pool_build and set_overview.",
        "draft_review" => "Use draft_log_review and draft_signal_read.",
        "explore_format" => "Use metagame_snapshot and format_entry_guide.",
        _ => "Use the relevant local tools and cite rule numbers where applicable.",
    };
    let text = format!(
        "Prompt: {}\n{}\n\nArguments:\n{}\n\nGuidance: {} All data comes from the port's local fixtures; report anything unavailable instead of inventing it.",
        def.name,
        def.description,
        rendered_args.join("\n"),
        tool_hint
    );
    Ok(json!({
        "description": def.description,
        "messages": [{"role": "user", "content": {"type": "text", "text": text}}],
    }))
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&input[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn normalize_resource_segs(segs: Vec<String>) -> Vec<String> {
    let s = |i: usize| segs.get(i).cloned().unwrap_or_default();
    match (s(0).as_str(), s(1).as_str()) {
        ("scryfall", "set") => vec!["set".into(), s(2)],
        ("scryfall", "card") if segs.len() >= 4 => vec!["card".into(), s(2), s(3)],
        ("scryfall", "card") => vec!["card".into(), s(2)],
        ("spellbook", "combo") => vec!["combo".into(), s(2)],
        ("edhrec", "commander") => vec!["commander".into(), s(2), "staples".into()],
        ("moxfield", "moxfield") => vec!["moxfield".into(), s(2)],
        ("bulk", "card-data") => vec!["card-data".into(), s(2)],
        ("bulk", "card") => vec!["card".into(), s(2), s(3)],
        ("bulk", "format") => vec!["format".into(), s(2), s(3)],
        ("spicerack", "tournament") => vec!["tournament".into(), s(2), "recent".into()],
        ("goldfish", "metagame") => vec!["metagame".into(), s(2)],
        ("draft", "draft") if segs.len() >= 4 => vec!["draft".into(), s(2), s(3)],
        _ => segs,
    }
}

fn resource_json(uri: &str, value: Value) -> Value {
    json!({
        "contents": [{
            "uri": uri,
            "mimeType": "text/plain",
            "text": serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".to_string()),
        }]
    })
}

fn set_resource_error_provider(app: &App, provider: &str) -> Result<()> {
    app.ensure_provider(provider)
}

pub fn read_resource(app: &App, uri: &str) -> Result<Value> {
    let raw = uri.strip_prefix("mtg://").ok_or_else(|| anyhow!("invalid resource URI (expected mtg://...): {uri}"))?;
    let segs: Vec<String> = normalize_resource_segs(raw.split('/').map(percent_decode).collect());
    let seg = |i: usize| -> Result<String> {
        segs.get(i).cloned().filter(|s| !s.is_empty()).ok_or_else(|| anyhow!("malformed resource URI: {uri}"))
    };
    let value: Value = match segs.first().map(String::as_str).unwrap_or("") {
        "card-data" => {
            set_resource_error_provider(app, "bulk")?;
            let name = seg(1)?;
            let card = providers::find_bulk_card(app, &name)?;
            providers::card_payload(&card)
        }
        "card" => {
            let name = seg(1)?;
            let (cards, _combos) = with_conn(app, |conn| Ok((store::load_cards(conn)?, store::load_combos(conn)?)))?;
            let card = find_card(&cards, &name, false)?;
            match segs.get(2).map(String::as_str) {
                None => providers::card_payload(&card),
                Some("rulings") => {
                    let rulings = with_conn(app, |conn| store::load_rulings(conn, card.name()))?;
                    json!({"name": card.name(), "oracle_id": card.oracle_id(), "rulings": rulings, "total_rulings": rulings.len()})
                }
                Some("formats") => {
                    let mut map = serde_json::Map::new();
                    for f in ["standard", "pioneer", "modern", "legacy", "vintage", "pauper", "commander", "brawl", "oathbreaker", "limited"] {
                        map.insert(f.to_string(), json!(card.legality(f)));
                    }
                    json!({"card_name": card.name(), "set": card.set_code(), "formats": Value::Object(map)})
                }
                Some("similar") => {
                    let res = providers::bulk_similar_cards(app, &json!({"card_name": card.name(), "limit": 10}))?;
                    let mut structured = res.structured;
                    if let Some(m) = structured.as_object_mut() {
                        m.remove("_provenance");
                    }
                    structured
                }
                Some(other) => return Err(anyhow!("unknown card sub-resource: {other}")),
            }
        }
        "set" => {
            let code = seg(1)?;
            let sets = with_conn(app, store::load_sets)?;
            sets.into_iter()
                .find(|s| s.get("code").and_then(|v| v.as_str()).map(|c| c.eq_ignore_ascii_case(&code)).unwrap_or(false))
                .ok_or_else(|| anyhow!("set not found: {code}"))?
        }
        "combo" => {
            set_resource_error_provider(app, "spellbook")?;
            let id = seg(1)?;
            let combos = with_conn(app, store::load_combos)?;
            combos
                .into_iter()
                .find(|c| c.get("id").and_then(|v| v.as_str()) == Some(id.as_str()))
                .ok_or_else(|| anyhow!("combo not found: {id}"))?
        }
        "draft" => {
            set_resource_error_provider(app, "draft")?;
            let set_code = seg(1)?;
            let leaf = seg(2)?;
            let ratings = with_conn(app, |conn| store::load_draft_ratings(conn, &set_code))?;
            if ratings.is_empty() {
                return Err(anyhow!("no draft ratings found for set '{set_code}'"));
            }
            match leaf.as_str() {
                "ratings" => json!({"set_code": set_code, "total_cards": ratings.len(), "data": ratings}),
                "signals" => {
                    let mut openness = serde_json::Map::new();
                    for c in "WUBRG".chars() {
                        let avgs: Vec<f64> = ratings.iter().filter(|r| r["color"].as_str().unwrap_or("").contains(c)).filter_map(|r| r["alsa"].as_f64()).collect();
                        let avg = if avgs.is_empty() { 0.0 } else { avgs.iter().sum::<f64>() / avgs.len() as f64 };
                        openness.insert(c.to_string(), json!(round2(avg)));
                    }
                    let mut order: Vec<(String, f64)> = openness.iter().map(|(k, v)| (k.clone(), v.as_f64().unwrap_or(0.0))).collect();
                    order.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
                    json!({
                        "set_code": set_code,
                        "openness": Value::Object(openness),
                        "open_colors": order.iter().map(|(k, _)| k.clone()).collect::<Vec<_>>(),
                        "note": "Higher average ALSA means cards of that colour are taken later, so the colour is more open in this sample.",
                    })
                }
                other => return Err(anyhow!("unknown draft sub-resource: {other}")),
            }
        }
        "commander" => {
            set_resource_error_provider(app, "edhrec")?;
            let name = seg(1)?;
            let leaf = seg(2)?;
            if leaf != "staples" {
                return Err(anyhow!("unknown commander sub-resource: {leaf}"));
            }
            let staples = with_conn(app, |conn| store::load_staples(conn, &name))?;
            if staples.is_empty() {
                return Err(anyhow!("no EDHREC staples found for commander '{name}'"));
            }
            json!({"commander": name, "total_cards": staples.len(), "data": staples})
        }
        "moxfield" => {
            set_resource_error_provider(app, "moxfield")?;
            let deck_id = seg(1)?;
            providers::find_moxfield_deck(app, &deck_id)?
        }
        "tournament" => {
            set_resource_error_provider(app, "spicerack")?;
            let fmt = seg(1)?;
            let leaf = seg(2)?;
            if leaf != "recent" {
                return Err(anyhow!("unknown tournament sub-resource: {leaf}"));
            }
            let mut t = with_conn(app, |conn| store::load_tournaments(conn, &fmt))?;
            if t.is_empty() {
                return Err(anyhow!("no tournaments found for format '{fmt}'"));
            }
            t.truncate(10);
            json!({"format": fmt, "total": t.len(), "tournaments": t})
        }
        "metagame" => {
            set_resource_error_provider(app, "goldfish")?;
            let fmt = seg(1)?;
            let list = with_conn(app, |conn| store::load_goldfish_metagame(conn, &fmt))?;
            if list.is_empty() {
                return Err(anyhow!("no metagame data for format '{fmt}'"));
            }
            json!({"format": fmt, "total_archetypes": list.len(), "archetypes": list})
        }
        "format" => {
            let fmt_raw = seg(1)?;
            let leaf = seg(2)?;
            let fmt = normalize_format(&fmt_raw)?;
            let cards = with_conn(app, store::load_cards)?;
            match leaf.as_str() {
                "legal-cards" => {
                    let legal: Vec<Value> = cards.iter().filter(|c| c.legal_in(fmt)).map(|c| c.slim()).collect();
                    json!({"format": fmt, "total_cards": legal.len(), "data": legal})
                }
                "banned" => {
                    let banned: Vec<Value> = cards.iter().filter(|c| c.legality(fmt) == "banned").map(|c| json!({"name": c.name(), "legality": "banned"})).collect();
                    let restricted: Vec<Value> = cards.iter().filter(|c| c.legality(fmt) == "restricted").map(|c| json!({"name": c.name(), "legality": "restricted"})).collect();
                    json!({"format": fmt, "banned": banned, "restricted": restricted, "total": banned.len() + restricted.len()})
                }
                other => return Err(anyhow!("unknown format sub-resource: {other}")),
            }
        }
        "rules" => {
            set_resource_error_provider(app, "rules")?;
            let head = seg(1)?;
            let (rules, keywords, glossary) = with_conn(app, |conn| {
                Ok((store::load_rules(conn)?, store::load_keywords(conn)?, store::load_glossary(conn)?))
            })?;
            match head.as_str() {
                "glossary" => {
                    let term = seg(2)?;
                    glossary
                        .into_iter()
                        .find(|g| g.get("term").and_then(|v| v.as_str()).map(|t| t.eq_ignore_ascii_case(&term)).unwrap_or(false))
                        .ok_or_else(|| anyhow!("glossary term not found: {term}"))?
                }
                "keywords" => json!({"total": keywords.len(), "keywords": keywords}),
                "sections" => {
                    let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
                    for r in &rules {
                        let section = r.get("section").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        map.entry(section).or_default().push(r.get("number").and_then(|v| v.as_str()).unwrap_or("").to_string());
                    }
                    let sections: Vec<Value> = map.into_iter().map(|(section, numbers)| json!({"section": section, "rule_numbers": numbers, "count": numbers.len()})).collect();
                    json!({"total_sections": sections.len(), "sections": sections})
                }
                number => find_rule_number(&rules, number).ok_or_else(|| anyhow!("rule not found: {number}"))?,
            }
        }
        "theme" => {
            let theme = seg(1)?;
            let cards = with_conn(app, store::load_cards)?;
            let mut matched: Vec<(usize, Card)> = cards
                .into_iter()
                .filter_map(|c| {
                    let hay = format!("{} {} {}", c.name(), c.type_line(), c.oracle_text());
                    let score = theme_score(&hay, &theme);
                    if score > 0 { Some((score, c)) } else { None }
                })
                .collect();
            matched.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name().cmp(b.1.name())));
            matched.truncate(25);
            json!({"theme": theme, "total": matched.len(), "cards": matched.iter().map(|(s, c)| json!({"name": c.name(), "type_line": c.type_line(), "oracle_text": c.oracle_text(), "score": s})).collect::<Vec<_>>()})
        }
        "tribe" => {
            let tribe = seg(1)?;
            let leaf = seg(2)?;
            if leaf != "staples" {
                return Err(anyhow!("unknown tribe sub-resource: {leaf}"));
            }
            let cards = with_conn(app, store::load_cards)?;
            let needle = tribe.to_lowercase();
            let mut matched: Vec<Card> = cards.into_iter().filter(|c| c.type_line().to_lowercase().contains(&needle)).collect();
            matched.sort_by(|a, b| a.edhrec_rank().unwrap_or(i64::MAX).cmp(&b.edhrec_rank().unwrap_or(i64::MAX)).then_with(|| a.name().cmp(b.name())));
            let total = matched.len();
            matched.truncate(25);
            json!({"tribe": tribe, "total": total, "cards": matched.iter().map(|c| json!({"name": c.name(), "type_line": c.type_line(), "oracle_text": c.oracle_text(), "edhrec_rank": c.edhrec_rank()})).collect::<Vec<_>>()})
        }
        other => return Err(anyhow!("unknown resource scheme: mtg://{other}")),
    };
    Ok(resource_json(uri, value))
}

pub fn resources_list() -> Value {
    let resources: Vec<Value> = defs::static_resources()
        .into_iter()
        .map(|(name, uri, description)| json!({
            "uri": uri,
            "name": name,
            "description": description,
            "mimeType": "text/plain",
            "_meta": {"fastmcp": {"tags": []}},
        }))
        .collect();
    json!({"resources": resources})
}

pub fn resource_templates_list() -> Value {
    let templates: Vec<Value> = defs::resource_defs()
        .into_iter()
        .map(|r| json!({
            "uriTemplate": r.uri_template,
            "name": r.name,
            "description": r.description,
            "mimeType": "text/plain",
            "_meta": {"fastmcp": {"tags": []}},
        }))
        .collect();
    json!({"resourceTemplates": templates})
}

pub fn catalog_counts() -> (usize, usize, usize) {
    (
        defs::tool_defs().len(),
        defs::prompt_defs().len(),
        defs::static_resources().len() + defs::resource_defs().len(),
    )
}

pub fn provider_of_tool(name: &str) -> &'static str {
    defs::tool_defs().into_iter().find(|d| d.name == name).map(|d| d.provider).unwrap_or("unknown")
}

#[allow(dead_code)]
fn unused(_: &BTreeSet<String>) {}

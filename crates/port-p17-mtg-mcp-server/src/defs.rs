//! MCP catalogue: 69 tools, 19 prompts and 21 resource templates.

use serde_json::{json, Map, Value};

pub const TAGS_STABLE: &[&str] = &["stable"];
pub const TAGS_LOOKUP: &[&str] = &["lookup", "stable"];
pub const TAGS_SEARCH: &[&str] = &["search", "stable"];
pub const TAGS_COMMANDER: &[&str] = &["commander", "analysis", "stable"];
pub const TAGS_DRAFT: &[&str] = &["draft", "analysis", "stable"];
pub const TAGS_COMBO: &[&str] = &["combo", "stable"];
pub const TAGS_PRICING: &[&str] = &["pricing", "stable"];
pub const TAGS_VALIDATE: &[&str] = &["validate", "all-formats", "stable"];
pub const TAGS_BUILD: &[&str] = &["build", "analyze", "all-formats", "stable"];
pub const TAGS_ALL_FORMATS: &[&str] = &["all-formats", "stable"];
pub const TAGS_CONSTRUCTED: &[&str] = &["constructed", "analysis", "stable"];
pub const TAGS_LIMITED: &[&str] = &["limited", "draft", "analysis", "stable"];
pub const TAGS_RULES: &[&str] = &["rules", "all-formats", "stable"];
pub const TAGS_BETA: &[&str] = &["beta"];
pub const TAGS_HEALTH: &[&str] = &["health", "stable"];

#[derive(Clone, Debug)]
pub struct ToolDef {
    pub name: &'static str,
    pub description: &'static str,
    pub input_schema: Value,
    pub provider: &'static str,
    pub tags: &'static [&'static str],
    pub open_world: bool,
}

#[derive(Clone, Debug)]
pub struct PromptArgDef {
    pub name: &'static str,
    pub description: &'static str,
    pub required: bool,
}

#[derive(Clone, Debug)]
pub struct PromptDef {
    pub name: &'static str,
    pub description: &'static str,
    pub args: Vec<PromptArgDef>,
}

#[derive(Clone, Debug)]
pub struct ResourceDef {
    pub uri_template: &'static str,
    pub name: &'static str,
    pub description: &'static str,
}

fn arr_schema(desc: &str, item_type: &str) -> Value {
    json!({"type": "array", "description": desc, "items": {"type": item_type}})
}

fn schema(props: Vec<(&str, Value)>, required: &[&str]) -> Value {
    let mut map = Map::new();
    for (k, v) in props {
        map.insert(k.to_string(), v);
    }
    let mut obj = Map::new();
    obj.insert("type".to_string(), json!("object"));
    obj.insert("properties".to_string(), Value::Object(map));
    if !required.is_empty() {
        obj.insert("required".to_string(), json!(required));
    }
    obj.insert("additionalProperties".to_string(), json!(false));
    Value::Object(obj)
}

fn p_str(desc: &str) -> Value {
    json!({"type": "string", "description": desc})
}
fn p_str_def(desc: &str, default: &str) -> Value {
    json!({"type": "string", "description": desc, "default": default})
}
fn p_opt_str(desc: &str) -> Value {
    json!({"type": ["string", "null"], "description": desc, "default": null})
}
fn p_int(desc: &str, default: i64) -> Value {
    json!({"type": "integer", "description": desc, "default": default})
}
fn p_opt_int(desc: &str) -> Value {
    json!({"type": ["integer", "null"], "description": desc, "default": null})
}
fn p_bool(desc: &str, default: bool) -> Value {
    json!({"type": "boolean", "description": desc, "default": default})
}
fn p_num(desc: &str) -> Value {
    json!({"type": "number", "description": desc})
}
fn p_num_def(desc: &str, default: f64) -> Value {
    json!({"type": "number", "description": desc, "default": default})
}
fn p_opt_num(desc: &str) -> Value {
    json!({"type": ["number", "null"], "description": desc, "default": null})
}
fn p_enum(desc: &str, values: &[&str], default: &str) -> Value {
    json!({"type": "string", "description": desc, "enum": values, "default": default})
}
fn p_opt_enum(desc: &str, values: &[&str]) -> Value {
    json!({"type": ["string", "null"], "description": desc, "enum": values})
}
fn p_fmt() -> Value {
    json!({"type": "string", "description": "Output verbosity: 'detailed' (default) or 'concise'", "enum": ["detailed", "concise"], "default": "detailed"})
}

fn td(
    name: &'static str,
    description: &'static str,
    provider: &'static str,
    tags: &'static [&'static str],
    open_world: bool,
    input_schema: Value,
) -> ToolDef {
    ToolDef { name, description, input_schema, provider, tags, open_world }
}

pub fn tool_defs() -> Vec<ToolDef> {
    let mut v = Vec::with_capacity(69);
    v.push(td("ping", "Health check — returns 'pong'.", "local", TAGS_HEALTH, false, schema(vec![], &[])));

    // Scryfall (6)
    v.push(td("scryfall_search_cards", "Search for cards using the local Scryfall-style query grammar.", "scryfall", TAGS_SEARCH, true, schema(vec![
        ("query", p_str("Scryfall-style query, e.g. f:commander id:sultai t:creature")),
        ("page", p_int("Page number (1-based)", 1)),
        ("limit", p_int("Results per page (0 for all)", 30)),
        ("response_format", p_fmt()),
    ], &["query"])));
    v.push(td("scryfall_card_details", "Get full details for a card by exact or fuzzy name.", "scryfall", TAGS_LOOKUP, true, schema(vec![
        ("name", p_str("Card name")), ("fuzzy", p_bool("Allow fuzzy name matching", false)), ("response_format", p_fmt()),
    ], &["name"])));
    v.push(td("scryfall_card_price", "Get current prices for a card.", "scryfall", TAGS_PRICING, true, schema(vec![
        ("name", p_str("Card name")),
    ], &["name"])));
    v.push(td("scryfall_card_rulings", "Get rulings and clarifications for a card.", "scryfall", TAGS_LOOKUP, true, schema(vec![
        ("name", p_str("Card name")),
    ], &["name"])));
    v.push(td("scryfall_set_info", "Get set metadata by set code.", "scryfall", TAGS_LOOKUP, true, schema(vec![
        ("set_code", p_str("Set code, e.g. mdd")),
    ], &["set_code"])));
    v.push(td("scryfall_whats_new", "List recently released or previewed cards relative to the latest catalogue release.", "scryfall", TAGS_SEARCH, true, schema(vec![
        ("days", p_int("Look-back window in days", 30)),
        ("set_code", p_opt_str("Filter to a set code, e.g. mdd")),
        ("format", p_opt_str("Filter to cards legal in a format")),
        ("limit", p_int("Maximum cards to return (0 for all)", 30)),
        ("response_format", p_fmt()),
    ], &[])));

    // Bulk (9)
    v.push(td("bulk_card_lookup", "Rate-limit-free card lookup by exact name from the local bulk fixture.", "bulk", TAGS_LOOKUP, true, schema(vec![
        ("name", p_str("Exact card name")), ("response_format", p_fmt()),
    ], &["name"])));
    v.push(td("bulk_card_search", "Search local bulk cards by name, type or oracle text.", "bulk", TAGS_SEARCH, true, schema(vec![
        ("query", p_str("Search text")), ("search_field", p_enum("Field to search", &["name", "type", "text"], "name")),
        ("limit", p_int("Maximum results", 20)), ("response_format", p_fmt()),
    ], &["query"])));
    v.push(td("bulk_format_legality", "Batch legality check for cards in a specific format.", "bulk", TAGS_VALIDATE, true, schema(vec![
        ("cards", arr_schema("Card names to check legality for", "string")),
        ("format", p_str("Format to check, e.g. commander, modern, standard, legacy")),
    ], &["cards", "format"])));
    v.push(td("bulk_format_search", "Search cards legal in a specific format.", "bulk", TAGS_SEARCH, true, schema(vec![
        ("format", p_str("Format name")),
        ("query", p_str("Name/type/oracle text substring")),
        ("color_identity", p_opt_str("Colour identity filter, e.g. sultai, WU, red")),
        ("max_price", p_opt_num("Maximum USD price filter")),
        ("rarity", p_opt_str("Rarity filter, e.g. common, rare")),
        ("limit", p_int("Maximum results", 20)),
        ("response_format", p_fmt()),
    ], &["format", "query"])));
    v.push(td("bulk_format_staples", "Rank staple cards legal in a format by EDHREC rank or competitive/tournament score.", "bulk", TAGS_ALL_FORMATS, true, schema(vec![
        ("format", p_str("Format name")),
        ("color", p_opt_str("Colour identity filter, e.g. simic or UR")),
        ("card_type", p_opt_str("Card type filter, e.g. creature")),
        ("limit", p_int("Maximum results", 20)),
        ("ranking_mode", p_enum("Ranking mode", &["auto", "edhrec", "competitive", "tournament"], "auto")),
        ("response_format", p_fmt()),
    ], &["format"])));
    v.push(td("bulk_ban_list", "List banned and restricted cards for a format.", "bulk", TAGS_ALL_FORMATS, true, schema(vec![
        ("format", p_str("Format name")),
    ], &["format"])));
    v.push(td("bulk_card_in_formats", "Show a card's legality across all formats.", "bulk", TAGS_VALIDATE, true, schema(vec![
        ("card_name", p_str("Card name")),
    ], &["card_name"])));
    v.push(td("bulk_random_card", "Get a deterministic pseudo-random local card, optionally filtered.", "bulk", TAGS_LOOKUP, true, schema(vec![
        ("format", p_opt_str("Format filter")),
        ("color_identity", p_opt_str("Colour identity filter, e.g. sultai, WU, red")),
        ("card_type", p_opt_str("Card type filter, e.g. creature, instant, land")),
        ("rarity", p_opt_str("Rarity filter, e.g. common, rare")),
    ], &[])));
    v.push(td("bulk_similar_cards", "Find cards similar by type, keywords, colour and mana value.", "bulk", TAGS_SEARCH, true, schema(vec![
        ("card_name", p_str("Seed card name")),
        ("format", p_opt_str("Format filter (only legal cards returned)")),
        ("max_price", p_opt_num("Maximum USD price filter")),
        ("limit", p_int("Maximum results", 10)),
        ("response_format", p_fmt()),
    ], &["card_name"])));

    // Spellbook (4)
    v.push(td("spellbook_find_combos", "Search local combo fixtures involving a card or within a colour identity.", "spellbook", TAGS_COMBO, true, schema(vec![
        ("card_name", p_str("Card name")), ("color_identity", p_opt_str("Colour identity filter")),
        ("limit", p_int("Maximum combos", 10)),
    ], &["card_name"])));
    v.push(td("spellbook_combo_details", "Get detailed combo steps by combo ID.", "spellbook", TAGS_COMBO, true, schema(vec![
        ("combo_id", p_str("Combo ID")),
    ], &["combo_id"])));
    v.push(td("spellbook_find_decklist_combos", "Find combos present in (or nearly present in) a Commander decklist.", "spellbook", TAGS_COMBO, true, schema(vec![
        ("commanders", arr_schema("Commander names", "string")), ("decklist", arr_schema("Decklist card names", "string")),
    ], &["commanders", "decklist"])));
    v.push(td("spellbook_estimate_bracket", "Estimate the Commander bracket for a decklist from combo density and game changers.", "spellbook", TAGS_COMBO, true, schema(vec![
        ("commanders", arr_schema("Commander names", "string")), ("decklist", arr_schema("Decklist card names", "string")),
    ], &["commanders", "decklist"])));

    // Draft (2)
    v.push(td("draft_card_ratings", "Get card win rates and draft data for a set.", "draft", TAGS_DRAFT, true, schema(vec![
        ("set_code", p_str("Set code")), ("event_type", p_str_def("Event type", "PremierDraft")),
        ("limit", p_int("Maximum results (0 for all)", 50)),
        ("sort_by", p_str_def("Sort field", "gih_wr")),
        ("response_format", p_fmt()),
    ], &["set_code"])));
    v.push(td("draft_archetype_stats", "Get win rates by colour pair for a draft set and date window.", "draft", TAGS_DRAFT, true, schema(vec![
        ("set_code", p_str("Set code")), ("start_date", p_str("Start date YYYY-MM-DD")),
        ("end_date", p_str("End date YYYY-MM-DD")), ("event_type", p_str_def("Event type", "PremierDraft")),
    ], &["set_code", "start_date", "end_date"])));

    // EDHREC (2)
    v.push(td("edhrec_commander_staples", "Get the most-played cards for a commander with synergy and inclusion.", "edhrec", TAGS_COMMANDER, true, schema(vec![
        ("commander_name", p_str("Commander name")), ("category", p_opt_str("Card category filter")),
        ("limit", p_int("Maximum results (0 for all)", 10)), ("response_format", p_fmt()),
    ], &["commander_name"])));
    v.push(td("edhrec_card_synergy", "Get synergy data for a card with a specific commander.", "edhrec", TAGS_COMMANDER, true, schema(vec![
        ("card_name", p_str("Card name")), ("commander_name", p_str("Commander name")),
    ], &["card_name", "commander_name"])));

    // Moxfield (4)
    v.push(td("moxfield_decklist", "Fetch a full local decklist by deck ID or Moxfield-style URL.", "moxfield", TAGS_BETA, true, schema(vec![
        ("deck_id", p_str("Deck ID or URL")),
    ], &["deck_id"])));
    v.push(td("moxfield_deck_info", "Get local deck metadata by deck ID or URL.", "moxfield", TAGS_BETA, true, schema(vec![
        ("deck_id", p_str("Deck ID or URL")),
    ], &["deck_id"])));
    v.push(td("moxfield_search_decks", "Search local public decks by keyword, format or sort order.", "moxfield", TAGS_BETA, true, schema(vec![
        ("query", p_opt_str("Keyword in name or author")), ("format", p_opt_str("Format filter")),
        ("sort", p_str_def("Sort order: Updated, Created or Views", "Updated")),
        ("page", p_int("Page number", 1)), ("page_size", p_int("Page size", 20)),
    ], &[])));
    v.push(td("moxfield_user_decks", "List a local user's public decks.", "moxfield", TAGS_BETA, true, schema(vec![
        ("username", p_str("Username")), ("format", p_opt_str("Format filter")),
    ], &["username"])));

    // Spicerack (3)
    v.push(td("spicerack_recent_tournaments", "List recent local tournaments for a competitive format.", "spicerack", TAGS_CONSTRUCTED, true, schema(vec![
        ("format", p_str("Format, e.g. Modern")), ("num_days", p_int("Look-back window in days", 14)),
        ("limit", p_int("Maximum tournaments", 10)), ("response_format", p_fmt()),
    ], &["format"])));
    v.push(td("spicerack_tournament_results", "Get full standings for a tournament by ID.", "spicerack", TAGS_CONSTRUCTED, true, schema(vec![
        ("tournament_id", p_str("Tournament ID")),
        ("format", p_opt_str("Optional format filter")),
        ("num_days", p_int("Look-back window in days", 30)),
        ("top_n", p_int("Top N standings", 8)), ("response_format", p_fmt()),
    ], &["tournament_id"])));
    v.push(td("spicerack_format_decklists", "Get top-finishing decklists across recent tournaments for a format.", "spicerack", TAGS_CONSTRUCTED, true, schema(vec![
        ("format", p_str("Format, e.g. Modern")), ("num_days", p_int("Look-back window in days", 14)),
        ("limit", p_int("Maximum decklists", 10)), ("response_format", p_fmt()),
    ], &["format"])));

    // Goldfish (4)
    v.push(td("goldfish_metagame", "Get the local metagame breakdown for a competitive format.", "goldfish", TAGS_BETA, true, schema(vec![
        ("format", p_str("Format, e.g. Modern")), ("response_format", p_fmt()),
    ], &["format"])));
    v.push(td("goldfish_archetype_list", "Get a sample decklist for an archetype in a format.", "goldfish", TAGS_BETA, true, schema(vec![
        ("format", p_str("Format")), ("archetype", p_str("Archetype name or slug")), ("response_format", p_fmt()),
    ], &["format", "archetype"])));
    v.push(td("goldfish_format_staples", "Get the most-played cards in a format with deck inclusion percentages.", "goldfish", TAGS_BETA, true, schema(vec![
        ("format", p_str("Format")), ("limit", p_int("Maximum results", 20)), ("response_format", p_fmt()),
    ], &["format"])));
    v.push(td("goldfish_deck_price", "Get the estimated paper price for an archetype deck.", "goldfish", TAGS_BETA, true, schema(vec![
        ("format", p_str("Format")), ("archetype", p_str("Archetype name or slug")), ("response_format", p_fmt()),
    ], &["format", "archetype"])));

    // Workflows (29)
    v.push(td("commander_overview", "Comprehensive local profile for a commander: card, combos and staples.", "workflows", TAGS_COMMANDER, true, schema(vec![
        ("commander_name", p_str("Commander card name")), ("response_format", p_fmt()),
    ], &["commander_name"])));
    v.push(td("evaluate_upgrade", "Assess whether a card is worth adding to a commander deck.", "workflows", TAGS_COMMANDER, true, schema(vec![
        ("card_name", p_str("Card to evaluate")), ("commander_name", p_str("Commander name")), ("response_format", p_fmt()),
    ], &["card_name", "commander_name"])));
    v.push(td("draft_pack_pick", "Rank cards in a draft pack using local draft ratings.", "workflows", TAGS_DRAFT, true, schema(vec![
        ("pack", arr_schema("Card names in the pack", "string")), ("set_code", p_str("Set code")),
        ("current_picks", arr_schema("Cards already picked", "string")), ("response_format", p_fmt()),
    ], &["pack", "set_code"])));
    v.push(td("suggest_cuts", "Identify the weakest cards to cut from a commander decklist.", "workflows", TAGS_COMMANDER, true, schema(vec![
        ("decklist", arr_schema("Decklist entries", "string")), ("commander_name", p_str("Commander name")),
        ("num_cuts", p_int("Number of cuts", 5)), ("response_format", p_fmt()),
    ], &["decklist", "commander_name"])));
    v.push(td("card_comparison", "Compare 2-5 cards side-by-side for a commander deck.", "workflows", TAGS_COMMANDER, true, schema(vec![
        ("cards", arr_schema("2-5 card names", "string")), ("commander_name", p_str("Commander name")), ("response_format", p_fmt()),
    ], &["cards", "commander_name"])));
    v.push(td("budget_upgrade", "Suggest budget-friendly upgrades ranked by synergy per dollar.", "workflows", TAGS_COMMANDER, true, schema(vec![
        ("commander_name", p_str("Commander name")), ("budget", p_num("Maximum price per card in USD")),
        ("num_suggestions", p_int("Number of suggestions", 10)), ("response_format", p_fmt()),
    ], &["commander_name", "budget"])));
    v.push(td("deck_analysis", "Full decklist health check: curve, colours, combos, bracket, budget.", "workflows", TAGS_COMMANDER, true, schema(vec![
        ("decklist", arr_schema("Decklist entries", "string")), ("commander_name", p_str("Commander name")), ("response_format", p_fmt()),
    ], &["decklist", "commander_name"])));
    v.push(td("set_overview", "Draft format overview: top commons/uncommons and trap rares.", "workflows", TAGS_LIMITED, true, schema(vec![
        ("set_code", p_str("Set code")), ("event_type", p_str_def("Event type", "PremierDraft")), ("response_format", p_fmt()),
    ], &["set_code"])));
    v.push(td("theme_search", "Search cards matching a mechanical, tribal or abstract theme.", "workflows", TAGS_SEARCH, true, schema(vec![
        ("theme", p_str("Theme, e.g. sacrifice, tokens, discard")), ("color_identity", p_opt_str("Colour identity filter")),
        ("format", p_opt_str("Format filter")), ("max_price", p_opt_num("Maximum USD price")),
        ("limit", p_int("Maximum results", 20)), ("response_format", p_fmt()),
    ], &["theme"])));
    v.push(td("build_around", "Detect synergies from 1-5 key cards and find complements.", "workflows", TAGS_BUILD, true, schema(vec![
        ("cards", arr_schema("1-5 key card names", "string")), ("format", p_str("Format")),
        ("budget", p_opt_num("Maximum price per card")), ("limit", p_int("Maximum results", 20)), ("response_format", p_fmt()),
    ], &["cards", "format"])));
    v.push(td("complete_deck", "Gap analysis and card suggestions for a partial decklist.", "workflows", TAGS_BUILD, true, schema(vec![
        ("decklist", arr_schema("Decklist entries", "string")), ("format", p_str("Format")),
        ("commander", p_opt_str("Commander name")), ("budget", p_opt_num("Maximum price per card")), ("response_format", p_fmt()),
    ], &["decklist", "format"])));
    v.push(td("commander_comparison", "Compare 2-5 commanders head-to-head across card data, combos and staples.", "workflows", TAGS_COMMANDER, true, schema(vec![
        ("commanders", arr_schema("2-5 commander names", "string")), ("response_format", p_fmt()),
    ], &["commanders"])));
    v.push(td("tribal_staples", "Best cards for a creature type within an optional colour identity.", "workflows", TAGS_BUILD, true, schema(vec![
        ("tribe", p_str("Creature type")), ("color_identity", p_opt_str("Colour identity")),
        ("format", p_opt_str("Format")), ("limit", p_int("Maximum results", 20)), ("response_format", p_fmt()),
    ], &["tribe"])));
    v.push(td("precon_upgrade", "Analyze a precon decklist and suggest weakest-to-strongest swap pairs.", "workflows", TAGS_COMMANDER, true, schema(vec![
        ("decklist", arr_schema("Precon decklist entries", "string")), ("commander", p_str("Commander name")),
        ("budget", p_num_def("Total upgrade budget in USD", 50.0)), ("num_upgrades", p_int("Number of swaps", 10)), ("response_format", p_fmt()),
    ], &["decklist", "commander"])));
    v.push(td("color_identity_staples", "Top-played cards across all commanders in a colour identity.", "workflows", TAGS_COMMANDER, true, schema(vec![
        ("color_identity", p_str("Colour identity")), ("category", p_opt_str("Card category")),
        ("limit", p_int("Maximum results", 20)), ("response_format", p_fmt()),
    ], &["color_identity"])));
    v.push(td("sealed_pool_build", "Suggest the best 40-card sealed builds from a card pool.", "workflows", TAGS_LIMITED, true, schema(vec![
        ("pool", arr_schema("Card names in the pool", "string")), ("set_code", p_str("Set code")), ("response_format", p_fmt()),
    ], &["pool", "set_code"])));
    v.push(td("draft_signal_read", "Analyze draft picks to detect open colour signals and direction.", "workflows", TAGS_LIMITED, true, schema(vec![
        ("picks", arr_schema("Card names in pick order", "string")), ("set_code", p_str("Set code")),
        ("current_pack", arr_schema("Cards in the current pack", "string")), ("response_format", p_fmt()),
    ], &["picks", "set_code"])));
    v.push(td("draft_log_review", "Review a completed draft pick-by-pick with an overall grade.", "workflows", TAGS_LIMITED, true, schema(vec![
        ("picks", arr_schema("Pick sequence", "string")), ("set_code", p_str("Set code")),
        ("final_deck", arr_schema("Final deck card names", "string")), ("response_format", p_fmt()),
    ], &["picks", "set_code"])));
    v.push(td("rotation_check", "Check Standard rotation status and optional per-card rotation status.", "workflows", TAGS_ALL_FORMATS, true, schema(vec![
        ("cards", arr_schema("Optional card names", "string")), ("response_format", p_fmt()),
    ], &[])));
    v.push(td("metagame_snapshot", "Get the local metagame breakdown with tier assignment.", "workflows", TAGS_CONSTRUCTED, true, schema(vec![
        ("format", p_str("Format")), ("response_format", p_fmt()),
    ], &["format"])));
    v.push(td("archetype_decklist", "Get the stock decklist for a competitive archetype.", "workflows", TAGS_CONSTRUCTED, true, schema(vec![
        ("format", p_str("Format")), ("archetype", p_str("Archetype name or slug")), ("response_format", p_fmt()),
    ], &["format", "archetype"])));
    v.push(td("archetype_comparison", "Compare 2-4 competitive archetypes side-by-side.", "workflows", TAGS_CONSTRUCTED, true, schema(vec![
        ("format", p_str("Format")), ("archetypes", arr_schema("2-4 archetype names", "string")), ("response_format", p_fmt()),
    ], &["format", "archetypes"])));
    v.push(td("format_entry_guide", "Beginner-oriented guide for entering a competitive format.", "workflows", TAGS_CONSTRUCTED, true, schema(vec![
        ("format", p_str("Format")), ("budget", p_opt_num("Budget in USD")), ("response_format", p_fmt()),
    ], &["format"])));
    v.push(td("suggest_sideboard", "Suggest a 15-card sideboard for a competitive deck.", "workflows", TAGS_CONSTRUCTED, true, schema(vec![
        ("decklist", arr_schema("Decklist entries", "string")), ("format", p_str("Format")),
        ("meta_context", p_opt_str("Optional metagame context")), ("response_format", p_fmt()),
    ], &["decklist", "format"])));
    v.push(td("sideboard_guide", "Get a sideboard in/out plan for a specific matchup.", "workflows", TAGS_CONSTRUCTED, true, schema(vec![
        ("decklist", arr_schema("Decklist entries", "string")), ("sideboard", arr_schema("Sideboard entries", "string")),
        ("format", p_str("Format")), ("matchup", p_str("Matchup name")), ("response_format", p_fmt()),
    ], &["decklist", "sideboard", "format", "matchup"])));
    v.push(td("sideboard_matrix", "Generate a sideboard matrix for a deck across common matchups.", "workflows", TAGS_CONSTRUCTED, true, schema(vec![
        ("decklist", arr_schema("Decklist entries", "string")), ("sideboard", arr_schema("Sideboard entries", "string")),
        ("format", p_str("Format")), ("matchups", arr_schema("Optional matchup names", "string")), ("response_format", p_fmt()),
    ], &["decklist", "sideboard", "format"])));
    v.push(td("deck_validate", "Validate a decklist against format construction rules.", "workflows", TAGS_VALIDATE, true, schema(vec![
        ("decklist", arr_schema("Decklist entries", "string")), ("format", p_str("Format")),
        ("commander", p_opt_str("Commander name for Commander formats")),
        ("sideboard", arr_schema("Optional sideboard entries", "string")), ("response_format", p_fmt()),
    ], &["decklist", "format"])));
    v.push(td("suggest_mana_base", "Suggest lands based on colour pip distribution.", "workflows", TAGS_BUILD, true, schema(vec![
        ("decklist", arr_schema("Decklist entries", "string")), ("format", p_str("Format")),
        ("total_lands", p_opt_int("Override total land count")), ("response_format", p_fmt()),
    ], &["decklist", "format"])));
    v.push(td("price_comparison", "Compare prices across multiple cards.", "workflows", TAGS_PRICING, true, schema(vec![
        ("cards", arr_schema("Card names", "string")), ("response_format", p_fmt()),
    ], &["cards"])));

    // Rules (5)
    v.push(td("rules_lookup", "Look up a rule by number or keyword.", "rules", TAGS_RULES, true, schema(vec![
        ("query", p_str("Rule number (e.g. 704.5k) or keyword to search for")),
        ("section", p_opt_str("Narrow search to a section, e.g. combat, stack, lands, state-based")),
        ("response_format", p_fmt()),
    ], &["query"])));
    v.push(td("keyword_explain", "Explain a keyword with rules and example local cards.", "rules", TAGS_RULES, true, schema(vec![
        ("keyword", p_str("Keyword name")), ("response_format", p_fmt()),
    ], &["keyword"])));
    v.push(td("rules_interaction", "Explain how two mechanics interact with rule citations.", "rules", TAGS_RULES, true, schema(vec![
        ("mechanic_a", p_str("First mechanic")), ("mechanic_b", p_str("Second mechanic")), ("response_format", p_fmt()),
    ], &["mechanic_a", "mechanic_b"])));
    v.push(td("rules_scenario", "Provide a rules framework and citations for a game scenario.", "rules", TAGS_RULES, true, schema(vec![
        ("scenario", p_str("Game scenario description")), ("response_format", p_fmt()),
    ], &["scenario"])));
    v.push(td("combat_calculator", "Step-by-step combat damage framework with keyword interactions.", "rules", TAGS_RULES, true, schema(vec![
        ("attackers", arr_schema("Attacker card names or P/T", "string")),
        ("blockers", arr_schema("Blocker card names or P/T ordered against attackers", "string")),
        ("keywords", arr_schema("Extra keywords applied to attackers", "string")), ("response_format", p_fmt()),
    ], &["attackers", "blockers"])));

    v
}

pub fn tool_find(name: &str) -> Option<ToolDef> {
    tool_defs().into_iter().find(|d| d.name == name)
}

fn parg(name: &'static str, description: &'static str, required: bool) -> PromptArgDef {
    PromptArgDef { name, description, required }
}

pub fn prompt_defs() -> Vec<PromptDef> {
    vec![
        PromptDef { name: "evaluate_commander_swap", description: "Evaluate swapping a card in a Commander deck.", args: vec![parg("commander", "Commander the deck is built around", true), parg("adding", "Card being added", true), parg("cutting", "Card being cut", true)] },
        PromptDef { name: "deck_health_check", description: "Guide a comprehensive deck health assessment.", args: vec![parg("commander", "Commander card name", true)] },
        PromptDef { name: "draft_strategy", description: "Guide a draft format preparation session.", args: vec![parg("set_code", "Three-letter set code", true)] },
        PromptDef { name: "find_upgrades", description: "Guide a budget upgrade session for a Commander deck.", args: vec![parg("commander", "Commander name", true), parg("budget", "Maximum price per card in USD", true)] },
        PromptDef { name: "build_deck", description: "Guide building a deck from scratch for any format.", args: vec![parg("concept", "Deck concept", true), parg("format", "Format", true), parg("budget", "Optional budget in USD", false)] },
        PromptDef { name: "evaluate_collection", description: "Evaluate a card collection for trade and deck value.", args: vec![parg("cards", "Comma-separated card names", true)] },
        PromptDef { name: "format_intro", description: "Introduction to a Magic format.", args: vec![parg("format", "Format to learn about", true)] },
        PromptDef { name: "card_alternatives", description: "Find alternatives to a card for budget or format reasons.", args: vec![parg("card_name", "Card to find alternatives for", true), parg("format", "Format the alternatives must be legal in", true), parg("budget", "Budget in USD", true)] },
        PromptDef { name: "rules_question", description: "Ask a rules question with Comprehensive Rules citations.", args: vec![parg("question", "Rules question", true)] },
        PromptDef { name: "build_around_deck", description: "Build a deck around specific cards or a win condition.", args: vec![parg("cards", "Key card names", true), parg("format", "Format", true), parg("budget", "Optional budget", false)] },
        PromptDef { name: "build_tribal_deck", description: "Build a tribal deck for any format.", args: vec![parg("tribe", "Creature type", true), parg("format", "Format", true), parg("commander", "Optional commander", false), parg("budget", "Optional budget", false)] },
        PromptDef { name: "build_theme_deck", description: "Build a themed deck around a strategy or archetype.", args: vec![parg("theme", "Deck theme", true), parg("format", "Format", true), parg("color_identity", "Optional colour identity", false), parg("budget", "Optional budget", false)] },
        PromptDef { name: "upgrade_precon", description: "Upgrade a precon Commander deck with a budget.", args: vec![parg("commander", "Commander of the precon", true), parg("budget", "Total upgrade budget in USD", true)] },
        PromptDef { name: "sealed_session", description: "Guide a sealed deck building session.", args: vec![parg("set_code", "Set code", true)] },
        PromptDef { name: "draft_review", description: "Review a completed draft with analysis and grade.", args: vec![parg("set_code", "Set code", true)] },
        PromptDef { name: "compare_commanders", description: "Compare commanders to choose between them.", args: vec![parg("commanders", "Comma-separated commander names", true)] },
        PromptDef { name: "rotation_plan", description: "Plan for Standard rotation and replacements.", args: vec![] },
        PromptDef { name: "explore_format", description: "Explore a competitive format's metagame.", args: vec![parg("format", "Format", true)] },
        PromptDef { name: "build_constructed_deck", description: "Build a competitive constructed deck with metagame awareness.", args: vec![parg("concept", "Deck concept", true), parg("format", "Format", true), parg("budget", "Optional budget", false)] },
    ]
}

pub fn prompt_find(name: &str) -> Option<PromptDef> {
    prompt_defs().into_iter().find(|d| d.name == name)
}

fn rd(uri_template: &'static str, name: &'static str, description: &'static str) -> ResourceDef {
    ResourceDef { uri_template, name, description }
}

/// Static resources exposed via resources/list (matched to upstream FastMCP static resources).
pub fn static_resources() -> Vec<(&'static str, &'static str, &'static str)> {
    vec![
        ("list_keywords", "mtg://rules/keywords", "All keywords with brief definitions."),
        ("list_sections", "mtg://rules/sections", "Section index for the Comprehensive Rules."),
    ]
}

pub fn resource_defs() -> Vec<ResourceDef> {
    vec![
        rd("mtg://scryfall/set/{code}", "set_resource", "Set metadata as JSON."),
        rd("mtg://scryfall/card/{name}", "card_resource", "Get card data as JSON by exact name."),
        rd("mtg://scryfall/card/{name}/rulings", "card_rulings_resource", "Get card rulings as JSON by card name."),
        rd("mtg://spellbook/combo/{combo_id}", "combo_resource", "Get combo details as JSON by Spellbook ID."),
        rd("mtg://draft/draft/{set_code}/ratings", "draft_ratings_resource", "Get card ratings for a set as JSON."),
        rd("mtg://edhrec/commander/{name}/staples", "commander_staples_resource", "Get commander staples data as JSON."),
        rd("mtg://moxfield/moxfield/{deck_id}", "moxfield_deck_resource", "Get Moxfield deck data as JSON."),
        rd("mtg://bulk/format/{format}/legal-cards", "format_legal_cards_resource", "Legal cards in a format as JSON."),
        rd("mtg://bulk/format/{format}/banned", "format_banned_resource", "Banned card list for a format as JSON."),
        rd("mtg://bulk/card/{name}/formats", "card_formats_resource", "Card legality map as JSON."),
        rd("mtg://bulk/card/{name}/similar", "card_similar_resource", "Similar cards as JSON (top 10 by similarity score)."),
        rd("mtg://bulk/card-data/{name}", "card_data_resource", "Get card data from the local bulk fixture as JSON."),
        rd("mtg://spicerack/tournament/{event_format}/recent", "get_recent_tournaments", "Recent tournament data as JSON for a format."),
        rd("mtg://goldfish/metagame/{format}", "metagame_resource", "Metagame data as JSON for a format."),
        rd("mtg://rules/{number}", "get_rule", "Rule text by number (e.g. mtg://rules/704.5k)."),
        rd("mtg://rules/glossary/{term}", "get_glossary_term", "Glossary definition by term."),
        rd("mtg://theme/{theme}", "get_theme_mappings", "Theme keyword mappings — oracle text patterns that define a theme."),
        rd("mtg://tribe/{tribe}/staples", "get_tribe_staples", "Top cards for a creature type."),
        rd("mtg://draft/{set_code}/signals", "get_draft_signals", "Colour openness heuristics for a draft set."),
    ]
}

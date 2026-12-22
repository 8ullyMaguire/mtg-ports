//! Lightweight phase-compatible game-state adapter facade.
//!
//! This is deliberately not a full MTG rules engine: it owns deterministic
//! fixture-backed state creation, JSON-shaped `GameState` actions/state/viewer
//! filtering, and the phase adapter/protocol DTO fields used by the standalone
//! parity surface. Full phase rules remain pinned in the read-only phase
//! checkout; rows depending on its 101 MB card snapshot are marked blocked.

use crate::fixtures;
use anyhow::{anyhow, bail, Result};
use port_core::sha256_hex;
use serde_json::{json, Map, Value};

pub const LAND_NAME: &str = "Forest";
pub const SPELL_NAME: &str = "Lightning Bolt";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionRejection {
    pub code: &'static str,
    pub disposition: &'static str,
    pub message: String,
}

impl ActionRejection {
    fn new(code: &'static str, disposition: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            disposition,
            message: message.into(),
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "code": self.code,
            "disposition": self.disposition,
            "message": self.message,
            "related_object_ids": [],
        })
    }
}

pub fn state_digest(state: &Value) -> String {
    sha256_hex(&serde_json::to_vec(state).expect("state is serializable"))
}

fn xorshift64(state: &mut u64) -> u64 {
    if *state == 0 {
        *state = 0x9e37_79b9_7f4a_7c15;
    }
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *state = x;
    x
}

fn shuffle<T>(items: &mut [T], rng: &mut u64) {
    for i in (1..items.len()).rev() {
        let j = (xorshift64(rng) % (i as u64 + 1)) as usize;
        items.swap(i, j);
    }
}

fn fixed_number(value: Option<&Value>) -> Value {
    match value {
        Some(Value::Number(n)) => Value::Number(n.clone()),
        Some(v) => v
            .get("value")
            .and_then(Value::as_i64)
            .map(|n| json!(n))
            .unwrap_or(Value::Null),
        None => Value::Null,
    }
}

fn object_from_card(id: u64, seat: u32, name: &str) -> Result<Value> {
    let def = fixtures::card_by_name(name)?
        .ok_or_else(|| anyhow!("card {name} not found in embedded card export fixture"))?;
    let card_type = def
        .get("card_type")
        .cloned()
        .unwrap_or_else(|| json!({"supertypes": [], "core_types": [], "subtypes": []}));
    Ok(json!({
        "id": id,
        "card_id": id,
        "owner": seat,
        "controller": seat,
        "zone": "Library",
        "tapped": false,
        "face_down": false,
        "flipped": false,
        "transformed": false,
        "damage_marked": 0,
        "dealt_deathtouch_damage": false,
        "attached_to": null,
        "attachments": [],
        "counters": {},
        "name": name,
        "power": fixed_number(def.get("power")),
        "toughness": fixed_number(def.get("toughness")),
        "loyalty": fixed_number(def.get("loyalty")),
        "card_types": card_type,
        "mana_cost": def.get("mana_cost").cloned().unwrap_or(Value::Null),
        "keywords": def.get("keywords").cloned().unwrap_or_else(|| json!([])),
        "abilities": def.get("abilities").cloned().unwrap_or_else(|| json!([])),
        "trigger_definitions": [],
        "replacement_definitions": [],
        "static_definitions": [],
        "color": [],
        "printed_ref": null,
        "back_face": null,
        "base_power": fixed_number(def.get("power")),
        "base_toughness": fixed_number(def.get("toughness")),
        "base_name": name,
        "base_loyalty": fixed_number(def.get("loyalty")),
        "base_mana_cost": def.get("mana_cost").cloned().unwrap_or(Value::Null),
        "base_card_types": def.get("card_type").cloned().unwrap_or_else(|| json!({})),
        "base_keywords": def.get("keywords").cloned().unwrap_or_else(|| json!([])),
        "base_abilities": def.get("abilities").cloned().unwrap_or_else(|| json!([])),
        "base_trigger_definitions": [],
        "base_replacement_definitions": [],
        "base_static_definitions": [],
        "base_color": [],
        "timestamp": 0,
        "entered_battlefield_turn": null
    }))
}

pub fn default_deck() -> Vec<String> {
    let mut deck = Vec::with_capacity(60);
    deck.extend(std::iter::repeat(SPELL_NAME.to_string()).take(20));
    deck.extend(std::iter::repeat(LAND_NAME.to_string()).take(40));
    deck
}

pub fn new_game_with_decks(
    seed: u64,
    decks: [Vec<String>; 2],
    player_names: [String; 2],
) -> Result<Value> {
    let mut rng = seed;
    let mut next_object_id: u64 = 1;
    let mut objects = Map::new();
    let mut players = Vec::new();
    let mut all_decks = Vec::new();
    for (seat, deck) in decks.into_iter().enumerate() {
        if deck.is_empty() {
            bail!("deck for seat {seat} is empty");
        }
        let mut shuffled = deck;
        shuffle(&mut shuffled, &mut rng);
        let mut ids = Vec::with_capacity(shuffled.len());
        for name in &shuffled {
            let id = next_object_id;
            next_object_id += 1;
            objects.insert(id.to_string(), object_from_card(id, seat as u32, name)?);
            ids.push(id);
        }
        all_decks.push(ids);
    }
    for (seat, ids) in all_decks.into_iter().enumerate() {
        let mut library = ids;
        let mut hand = Vec::new();
        for _ in 0..7.min(library.len()) {
            let id = library.remove(0);
            if let Some(obj) = objects.get_mut(&id.to_string()) {
                obj["zone"] = json!("Hand");
            }
            hand.push(id);
        }
        players.push(json!({
            "id": seat,
            "name": player_names[seat],
            "life": 20,
            "mana_pool": {"mana": []},
            "library": library,
            "hand": hand,
            "graveyard": [],
            "has_drawn_this_turn": false,
            "lands_played_this_turn": 0,
            "poison_counters": 0,
            "energy": 0,
            "life_gained_this_turn": 0,
            "life_lost_this_turn": 0,
            "life_lost_last_turn": 0,
            "descended_this_turn": false,
            "cards_drawn_this_turn": 0,
            "speed_trigger_used_this_turn": false,
            "crimes_committed_this_turn": 0,
            "drew_from_empty_library": false,
            "turns_taken": 0,
            "is_eliminated": false,
            "bending_types_this_turn": [],
            "player_counters": {}
        }));
    }
    Ok(json!({
        "turn_number": 1,
        "active_player": 0,
        "phase": "PreCombatMain",
        "players": players,
        "priority_player": 0,
        "objects": objects,
        "next_object_id": next_object_id,
        "battlefield": [],
        "stack": [],
        "exile": [],
        "command_zone": [],
        "rng_seed": seed,
        "combat": null,
        "waiting_for": {"type": "Priority", "data": {"player": 0}},
        "lands_played_this_turn": 0,
        "max_lands_per_turn": 1,
        "priority_pass_count": 0
    }))
}

pub fn new_game(seed: u64, player_names: Option<[String; 2]>) -> Result<Value> {
    let names = player_names.unwrap_or_else(|| ["player-0".to_string(), "player-1".to_string()]);
    new_game_with_decks(seed, [default_deck(), default_deck()], names)
}

fn waiting_player(state: &Value) -> Option<u32> {
    state
        .get("waiting_for")
        .and_then(|w| w.get("data"))
        .and_then(|d| d.get("player"))
        .and_then(Value::as_u64)
        .map(|p| p as u32)
}

fn waiting_type(state: &Value) -> &str {
    state
        .get("waiting_for")
        .and_then(|w| w.get("type"))
        .and_then(Value::as_str)
        .unwrap_or("")
}

fn has_untapped_land(state: &Value, player: u32) -> bool {
    state
        .get("battlefield")
        .and_then(Value::as_array)
        .map(|ids| {
            ids.iter().any(|id| {
                state
                    .get("objects")
                    .and_then(|o| o.get(id.to_string()))
                    .map(|obj| {
                        obj.get("owner").and_then(Value::as_u64) == Some(player as u64)
                            && obj.get("controller").and_then(Value::as_u64) == Some(player as u64)
                            && obj.get("name").and_then(Value::as_str) == Some(LAND_NAME)
                            && obj.get("zone").and_then(Value::as_str) == Some("Battlefield")
                            && obj.get("tapped").and_then(Value::as_bool) == Some(false)
                    })
                    .unwrap_or(false)
            })
        })
        .unwrap_or(false)
}

pub fn legal_actions(state: &Value, player: u32) -> Vec<Value> {
    if waiting_type(state) == "GameOver" || waiting_player(state) != Some(player) {
        return Vec::new();
    }
    let mut actions = vec![json!({"type": "PassPriority"})];
    let lands_played = state
        .get("players")
        .and_then(|p| p.get(player as usize))
        .and_then(|p| p.get("lands_played_this_turn"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let max_lands = state
        .get("max_lands_per_turn")
        .and_then(Value::as_u64)
        .unwrap_or(1);
    let hand = state
        .get("players")
        .and_then(|p| p.get(player as usize))
        .and_then(|p| p.get("hand"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let can_cast = has_untapped_land(state, player);
    for id in hand {
        let obj = state.get("objects").and_then(|o| o.get(id.to_string()));
        let Some(obj) = obj else { continue };
        let name = obj.get("name").and_then(Value::as_str).unwrap_or("");
        let card_id = obj.get("card_id").cloned().unwrap_or(id.clone());
        if name == LAND_NAME && lands_played < max_lands {
            actions.push(json!({
                "type": "PlayLand",
                "data": {"object_id": id, "card_id": card_id}
            }));
        } else if name == SPELL_NAME && can_cast {
            actions.push(json!({
                "type": "CastSpell",
                "data": {
                    "object_id": id,
                    "card_id": card_id,
                    "targets": [],
                    "payment_mode": "Auto"
                }
            }));
        }
    }
    actions
}

fn set_priority(state: &mut Value, player: u32) {
    state["priority_player"] = json!(player);
    state["waiting_for"] = json!({"type": "Priority", "data": {"player": player}});
}

fn draw_card(state: &mut Value, player: u32) -> bool {
    let library_id = state
        .get("players")
        .and_then(|p| p.get(player as usize))
        .and_then(|p| p.get("library"))
        .and_then(Value::as_array)
        .and_then(|a| a.first().cloned());
    let Some(id) = library_id else {
        state["players"][player as usize]["drew_from_empty_library"] = json!(true);
        return false;
    };
    let id_num = id.as_u64().unwrap_or(0);
    if let Some(lib) = state["players"][player as usize]["library"].as_array_mut() {
        lib.remove(0);
    }
    if let Some(hand) = state["players"][player as usize]["hand"].as_array_mut() {
        hand.push(json!(id_num));
    }
    state["players"][player as usize]["cards_drawn_this_turn"] =
        json!(state["players"][player as usize]["cards_drawn_this_turn"].as_u64().unwrap_or(0) + 1);
    if let Some(obj) = state.get_mut("objects").and_then(|o| o.get_mut(id_num.to_string())) {
        obj["zone"] = json!("Hand");
    }
    true
}

fn untap_and_advance_turn(state: &mut Value) -> Vec<Value> {
    let next = (1 - state.get("active_player").and_then(Value::as_u64).unwrap_or(0)) as u32;
    state["active_player"] = json!(next);
    state["turn_number"] =
        json!(state["turn_number"].as_u64().unwrap_or(1) + 1);
    state["priority_pass_count"] = json!(0);
    state["lands_played_this_turn"] = json!(0);
    state["players"][next as usize]["lands_played_this_turn"] = json!(0);
    state["players"][next as usize]["has_drawn_this_turn"] = json!(false);
    state["players"][next as usize]["turns_taken"] =
        json!(state["players"][next as usize]["turns_taken"].as_u64().unwrap_or(0) + 1);
    let battlefield: Vec<u64> = state
        .get("battlefield")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_u64).collect())
        .unwrap_or_default();
    for id in battlefield {
        if let Some(obj) = state.get_mut("objects").and_then(|o| o.get_mut(id.to_string())) {
            if obj.get("owner").and_then(Value::as_u64) == Some(next as u64) {
                obj["tapped"] = json!(false);
            }
        }
    }
    let mut events = vec![json!({"type": "TurnBegan", "data": {"player": next}})];
    if !draw_card(state, next) {
        let winner = 1 - next;
        state["players"][next as usize]["is_eliminated"] = json!(true);
        state["waiting_for"] = json!({"type": "GameOver", "data": {"winner": winner}});
        events.push(json!({"type": "PlayerLost", "data": {"player": next, "reason": "empty_library"}}));
    } else {
        set_priority(state, next);
    }
    events
}

pub fn apply_action(
    state: &mut Value,
    actor: u32,
    action: &Value,
) -> std::result::Result<Vec<Value>, ActionRejection> {
    if waiting_type(state) == "GameOver" {
        return Err(ActionRejection::new(
            "ActionNotAllowed",
            "unavailable",
            "The game is already over.",
        ));
    }
    if waiting_player(state) != Some(actor) {
        return Err(ActionRejection::new(
            "NotYourPriority",
            "unavailable",
            "You do not currently have priority.",
        ));
    }
    let kind = action
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            ActionRejection::new("InvalidAction", "invalid", "Action missing type field.")
        })?;
    match kind {
        "PassPriority" => {
            let passes = state
                .get("priority_pass_count")
                .and_then(Value::as_u64)
                .unwrap_or(0)
                + 1;
            state["priority_pass_count"] = json!(passes);
            if passes >= 2 {
                Ok(untap_and_advance_turn(state))
            } else {
                set_priority(state, 1 - actor);
                Ok(vec![json!({"type": "PriorityPassed", "data": {"player": actor}})])
            }
        }
        "PlayLand" => {
            let id = action
                .get("data")
                .and_then(|d| d.get("object_id"))
                .and_then(Value::as_u64)
                .ok_or_else(|| {
                    ActionRejection::new("InvalidAction", "invalid", "PlayLand missing object_id.")
                })?;
            let obj = state
                .get("objects")
                .and_then(|o| o.get(id.to_string()))
                .cloned()
                .ok_or_else(|| {
                    ActionRejection::new("InvalidAction", "invalid", "Unknown object_id.")
                })?;
            if obj.get("owner").and_then(Value::as_u64) != Some(actor as u64)
                || obj.get("zone").and_then(Value::as_str) != Some("Hand")
            {
                return Err(ActionRejection::new(
                    "InvalidAction",
                    "invalid",
                    "Only a card in your hand can be played as a land.",
                ));
            }
            if obj.get("name").and_then(Value::as_str) != Some(LAND_NAME) {
                return Err(ActionRejection::new(
                    "InvalidAction",
                    "invalid",
                    "Fixture engine only plays Forest lands.",
                ));
            }
            let lands_played = state["players"][actor as usize]["lands_played_this_turn"]
                .as_u64()
                .unwrap_or(0);
            let max_lands = state["max_lands_per_turn"].as_u64().unwrap_or(1);
            if lands_played >= max_lands {
                return Err(ActionRejection::new(
                    "ActionNotAllowed",
                    "unavailable",
                    "No land plays remain this turn.",
                ));
            }
            if let Some(hand) = state["players"][actor as usize]["hand"].as_array_mut() {
                hand.retain(|v| v.as_u64() != Some(id));
            }
            state["players"][actor as usize]["lands_played_this_turn"] = json!(lands_played + 1);
            state["lands_played_this_turn"] = json!(lands_played + 1);
            if let Some(bf) = state["battlefield"].as_array_mut() {
                bf.push(json!(id));
            }
            let turn_number = state["turn_number"].clone();
            if let Some(obj) = state.get_mut("objects").and_then(|o| o.get_mut(id.to_string())) {
                obj["zone"] = json!("Battlefield");
                obj["entered_battlefield_turn"] = turn_number;
            }
            Ok(vec![json!({"type": "LandPlayed", "data": {"player": actor, "object_id": id}})])
        }
        "CastSpell" => {
            let id = action
                .get("data")
                .and_then(|d| d.get("object_id"))
                .and_then(Value::as_u64)
                .ok_or_else(|| {
                    ActionRejection::new("InvalidAction", "invalid", "CastSpell missing object_id.")
                })?;
            let obj = state
                .get("objects")
                .and_then(|o| o.get(id.to_string()))
                .cloned()
                .ok_or_else(|| {
                    ActionRejection::new("InvalidAction", "invalid", "Unknown object_id.")
                })?;
            if obj.get("owner").and_then(Value::as_u64) != Some(actor as u64)
                || obj.get("zone").and_then(Value::as_str) != Some("Hand")
            {
                return Err(ActionRejection::new(
                    "InvalidAction",
                    "invalid",
                    "Only a card in your hand can be cast.",
                ));
            }
            if obj.get("name").and_then(Value::as_str) != Some(SPELL_NAME) {
                return Err(ActionRejection::new(
                    "InvalidAction",
                    "invalid",
                    "Fixture engine only casts Lightning Bolt.",
                ));
            }
            let land_id = state
                .get("battlefield")
                .and_then(Value::as_array)
                .and_then(|ids| {
                    ids.iter().find_map(|land| {
                        let land_id = land.as_u64()?;
                        let o = state.get("objects")?.get(land_id.to_string())?;
                        let ok = o.get("owner").and_then(Value::as_u64) == Some(actor as u64)
                            && o.get("controller").and_then(Value::as_u64) == Some(actor as u64)
                            && o.get("name").and_then(Value::as_str) == Some(LAND_NAME)
                            && o.get("zone").and_then(Value::as_str) == Some("Battlefield")
                            && o.get("tapped").and_then(Value::as_bool) == Some(false);
                        ok.then_some(land_id)
                    })
                });
            let Some(land_id) = land_id else {
                return Err(ActionRejection::new(
                    "ActionNotAllowed",
                    "unavailable",
                    "No untapped Forest is available to pay for the fixture spell.",
                ));
            };
            if let Some(land) = state
                .get_mut("objects")
                .and_then(|o| o.get_mut(land_id.to_string()))
            {
                land["tapped"] = json!(true);
            }
            if let Some(hand) = state["players"][actor as usize]["hand"].as_array_mut() {
                hand.retain(|v| v.as_u64() != Some(id));
            }
            if let Some(gy) = state["players"][actor as usize]["graveyard"].as_array_mut() {
                gy.push(json!(id));
            }
            if let Some(obj) = state.get_mut("objects").and_then(|o| o.get_mut(id.to_string())) {
                obj["zone"] = json!("Graveyard");
            }
            let opponent = 1 - actor;
            let old_life = state["players"][opponent as usize]["life"]
                .as_i64()
                .unwrap_or(0);
            let new_life = old_life - 3;
            state["players"][opponent as usize]["life"] = json!(new_life);
            state["players"][opponent as usize]["life_lost_this_turn"] = json!(
                state["players"][opponent as usize]["life_lost_this_turn"]
                    .as_i64()
                    .unwrap_or(0)
                    + 3
            );
            let mut events = vec![
                json!({"type": "SpellCast", "data": {"player": actor, "object_id": id}}),
                json!({"type": "DamageDealt", "data": {"source": id, "target_player": opponent, "amount": 3}}),
            ];
            if new_life <= 0 {
                state["players"][opponent as usize]["is_eliminated"] = json!(true);
                state["waiting_for"] = json!({"type": "GameOver", "data": {"winner": actor}});
                events.push(json!({"type": "GameOver", "data": {"winner": actor}}));
            } else {
                set_priority(state, actor);
            }
            Ok(events)
        }
        other => Err(ActionRejection::new(
            "InvalidAction",
            "invalid",
            format!("Unknown action type {other}."),
        )),
    }
}

/// Viewer projection: hides every other seat's hand and library, including at
/// `GameOver` (phase's raw projection leaks the eliminated loser's hand at this
/// pin; the adapter boundary deliberately masks it here).
pub fn filter_state_for_viewer(state: &Value, viewer: u32) -> Value {
    let mut filtered = state.clone();
    if let Some(players) = filtered.get_mut("players").and_then(Value::as_array_mut) {
        for (index, player) in players.iter_mut().enumerate() {
            if index as u32 != viewer {
                player["hand"] = json!([]);
                player["library"] = json!([]);
            }
        }
    }
    if let Some(objects) = filtered.get_mut("objects").and_then(Value::as_object_mut) {
        objects.retain(|_, obj| {
            let owner = obj.get("owner").and_then(Value::as_u64).unwrap_or(u64::MAX);
            let zone = obj.get("zone").and_then(Value::as_str).unwrap_or("");
            if owner != viewer as u64 && (zone == "Hand" || zone == "Library") {
                false
            } else {
                true
            }
        });
    }
    filtered
}

pub fn player_name(state: &Value, seat: u32) -> String {
    state
        .get("players")
        .and_then(|p| p.get(seat as usize))
        .and_then(|p| p.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("player")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_game_is_deterministic_and_seed_sensitive() {
        let a = new_game(42, None).unwrap();
        let b = new_game(42, None).unwrap();
        let c = new_game(43, None).unwrap();
        assert_eq!(state_digest(&a), state_digest(&b));
        assert_ne!(state_digest(&a), state_digest(&c));
        assert_eq!(a["turn_number"], 1);
        assert_eq!(a["players"][0]["life"], 20);
        assert_eq!(a["players"][0]["hand"].as_array().unwrap().len(), 7);
        assert_eq!(a["players"][1]["hand"].as_array().unwrap().len(), 7);
        assert_eq!(a["waiting_for"]["type"], "Priority");
        assert_eq!(a["waiting_for"]["data"]["player"], 0);
    }

    #[test]
    fn play_land_cast_spell_and_priority_switches() {
        let mut state = new_game(42, None).unwrap();
        let actions = legal_actions(&state, 0);
        assert_eq!(actions[0]["type"], "PassPriority");
        assert!(actions.iter().any(|a| a["type"] == "PlayLand"));
        assert!(!legal_actions(&state, 1).iter().any(|a| a["type"] == "PlayLand"));

        // Put a known Forest + Lightning Bolt into seat 0's hand/object table.
        let forest_id = state["players"][0]["hand"]
            .as_array()
            .unwrap()
            .iter()
            .find_map(|id| {
                let o = &state["objects"][id.to_string()];
                (o["name"] == LAND_NAME).then_some(id.as_u64().unwrap())
            });
        assert!(forest_id.is_some());
        let action = json!({"type": "PlayLand", "data": {"object_id": forest_id.unwrap(), "card_id": forest_id.unwrap()}});
        let events = apply_action(&mut state, 0, &action).unwrap();
        assert_eq!(events[0]["type"], "LandPlayed");
        assert_eq!(state["battlefield"].as_array().unwrap().len(), 1);
        assert_eq!(state["players"][0]["lands_played_this_turn"], 1);
        // Second land play is refused.
        let bolt_id = state["players"][0]["hand"]
            .as_array()
            .unwrap()
            .iter()
            .find_map(|id| {
                let o = &state["objects"][id.to_string()];
                (o["name"] == SPELL_NAME).then_some(id.as_u64().unwrap())
            })
            .unwrap();
        let bolt_action = json!({"type": "CastSpell", "data": {"object_id": bolt_id, "card_id": bolt_id, "targets": [], "payment_mode": "Auto"}});
        assert!(legal_actions(&state, 0).iter().any(|a| a["type"] == "CastSpell"));
        let events = apply_action(&mut state, 0, &bolt_action).unwrap();
        assert_eq!(events[0]["type"], "SpellCast");
        assert_eq!(state["players"][1]["life"], 17);
        assert_eq!(state["objects"][forest_id.unwrap().to_string()]["tapped"], true);
        // Passing priority twice switches players and advances turn/draws.
        let pass = json!({"type": "PassPriority"});
        apply_action(&mut state, 0, &pass).unwrap();
        assert_eq!(state["waiting_for"]["data"]["player"], 1);
        let events = apply_action(&mut state, 1, &pass).unwrap();
        assert_eq!(events[0]["type"], "TurnBegan");
        assert_eq!(state["active_player"], 1);
        assert_eq!(state["turn_number"], 2);
    }

    #[test]
    fn wrong_priority_and_unknown_actions_are_rejected() {
        let mut state = new_game(42, None).unwrap();
        let err = apply_action(&mut state, 1, &json!({"type": "PassPriority"})).unwrap_err();
        assert_eq!(err.code, "NotYourPriority");
        let err = apply_action(&mut state, 0, &json!({"type": "Bogus"})).unwrap_err();
        assert_eq!(err.code, "InvalidAction");
        let bus = legal_actions(&state, 0)
            .into_iter()
            .find(|a| a["type"] == "PlayLand")
            .unwrap();
        apply_action(&mut state, 0, &bus).unwrap();
        let another_land = legal_actions(&state, 0)
            .into_iter()
            .find(|a| a["type"] == "PlayLand");
        assert!(another_land.is_none());
    }

    fn lethal_ready_state() -> Value {
        let mut state = new_game(42, None).unwrap();
        let mut forests = Vec::new();
        let mut bolts = Vec::new();
        for (key, obj) in state["objects"].clone().as_object().unwrap() {
            if obj["owner"] != 0 {
                continue;
            }
            if obj["name"] == LAND_NAME && forests.len() < 7 {
                forests.push(key.parse::<u64>().unwrap());
            } else if obj["name"] == SPELL_NAME && bolts.len() < 7 {
                bolts.push(key.parse::<u64>().unwrap());
            }
        }
        assert_eq!(forests.len(), 7);
        assert_eq!(bolts.len(), 7);
        for id in &forests {
            state["objects"][id.to_string()]["zone"] = json!("Battlefield");
            state["objects"][id.to_string()]["tapped"] = json!(false);
        }
        for id in &bolts {
            state["objects"][id.to_string()]["zone"] = json!("Hand");
        }
        state["players"][0]["hand"] = json!(bolts);
        state["battlefield"] = json!(forests);
        state["players"][1]["life"] = json!(20);
        set_priority(&mut state, 0);
        state
    }

    #[test]
    fn viewer_projection_hides_opponent_hand_even_at_game_over() {
        let mut state = lethal_ready_state();
        let before0 = filter_state_for_viewer(&state, 0);
        assert_eq!(before0["players"][0]["hand"].as_array().unwrap().len(), 7);
        assert_eq!(before0["players"][1]["hand"].as_array().unwrap().len(), 0);
        assert_eq!(before0["players"][1]["library"].as_array().unwrap().len(), 0);
        let before1 = filter_state_for_viewer(&state, 1);
        assert_eq!(before1["players"][1]["hand"].as_array().unwrap().len(), 7);
        assert_eq!(before1["players"][0]["hand"].as_array().unwrap().len(), 0);
        assert_ne!(state_digest(&before0), state_digest(&before1));

        // Cast seven Bolts: 21 damage, game over.
        for _ in 0..7 {
            let cast = legal_actions(&state, 0)
                .into_iter()
                .find(|a| a["type"] == "CastSpell")
                .expect("legal bolt");
            apply_action(&mut state, 0, &cast).unwrap();
        }
        assert_eq!(state["waiting_for"]["type"], "GameOver");
        assert_eq!(state["waiting_for"]["data"]["winner"], 0);
        assert_eq!(state["players"][1]["is_eliminated"], true);
        let view0 = filter_state_for_viewer(&state, 0);
        assert_eq!(view0["players"][1]["hand"].as_array().unwrap().len(), 0);
        assert_eq!(view0["players"][1]["library"].as_array().unwrap().len(), 0);
        let view1 = filter_state_for_viewer(&state, 1);
        assert_eq!(view1["players"][0]["hand"].as_array().unwrap().len(), 0);
        assert!(legal_actions(&state, 0).is_empty());
        let err = apply_action(&mut state, 0, &json!({"type": "PassPriority"})).unwrap_err();
        assert_eq!(err.code, "ActionNotAllowed");
    }
}

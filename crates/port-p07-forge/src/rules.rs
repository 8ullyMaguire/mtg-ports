//! Lightweight clean-room Rust rules core for P07 fixture cards.
//!
//! This is intentionally a small deterministic engine over the committed
//! fixture card set: land drops, mana payment from untapped sources, creature
//! and spell casting, a fixture card-script DSL, combat, life totals, draws,
//! turn advancement and win checks. It is not a claim of full Forge card
//! corpus or Java event-DSL parity (those rows are blocked/recorded in P07).

use crate::fixtures::{card_by_id, cards, find_card, CardDef, Rng};
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};

#[derive(Clone, Debug)]
pub struct Permanent {
    pub uid: u32,
    pub card: CardDef,
    pub tapped: bool,
    pub summoning_sick: bool,
    pub power_bonus: i32,
    pub toughness_bonus: i32,
    pub damage: i32,
}

impl Permanent {
    pub fn power(&self) -> i32 {
        self.card.p() + self.power_bonus
    }
    pub fn toughness(&self) -> i32 {
        self.card.t() + self.toughness_bonus
    }
    pub fn is_creature(&self) -> bool {
        self.card.is_creature()
    }
    pub fn summary(&self) -> Value {
        json!({
            "uid": self.uid,
            "id": self.card.id,
            "name": self.card.name,
            "type_line": self.card.type_line,
            "tapped": self.tapped,
            "summoning_sick": self.summoning_sick,
            "power": self.power(),
            "toughness": self.toughness(),
            "damage": self.damage,
            "keywords": self.card.keywords,
            "oracle_text": self.card.oracle_text,
        })
    }
}

#[derive(Clone, Debug)]
pub struct PlayerState {
    pub name: String,
    pub life: i32,
    pub hand: Vec<String>,
    pub library: Vec<String>,
    pub battlefield: Vec<Permanent>,
    pub graveyard: Vec<String>,
    pub land_played: bool,
}

impl PlayerState {
    pub fn hand_names(&self) -> Vec<String> {
        self.hand
            .iter()
            .map(|id| card_by_id(id).map(|c| c.name.clone()).unwrap_or_else(|| id.clone()))
            .collect()
    }
    pub fn graveyard_names(&self) -> Vec<String> {
        self.graveyard
            .iter()
            .map(|id| card_by_id(id).map(|c| c.name.clone()).unwrap_or_else(|| id.clone()))
            .collect()
    }
    pub fn summary(&self) -> Value {
        json!({
            "name": self.name,
            "life": self.life,
            "hand": self.hand_names(),
            "library_count": self.library.len(),
            "battlefield": self.battlefield.iter().map(|p| p.summary()).collect::<Vec<_>>(),
            "graveyard": self.graveyard_names(),
            "land_played": self.land_played,
        })
    }
}

#[derive(Clone, Debug)]
pub struct GameState {
    pub players: Vec<PlayerState>,
    pub active: usize,
    pub turn: u32,
    pub next_uid: u32,
    pub winner: Option<usize>,
    pub log: Vec<String>,
}

enum Target {
    Player(usize),
    Creature(usize, usize),
}

fn names_to_ids(value: Option<&Value>) -> Result<Vec<String>> {
    let Some(v) = value else {
        return Ok(Vec::new());
    };
    let arr = v.as_array().ok_or_else(|| anyhow!("card list must be an array"))?;
    let mut ids = Vec::new();
    for item in arr {
        let name = item
            .as_str()
            .ok_or_else(|| anyhow!("card entry must be a string"))?;
        let card = find_card(name).ok_or_else(|| anyhow!("unknown fixture card: {name}"))?;
        ids.push(card.id.clone());
    }
    Ok(ids)
}

pub fn parse_mana_cost(cost: &str) -> Result<(i32, Vec<String>)> {
    let mut generic = 0i32;
    let mut digits = String::new();
    let mut colored = Vec::new();
    for ch in cost.chars() {
        if ch.is_ascii_digit() {
            digits.push(ch);
        } else {
            if !digits.is_empty() {
                generic += digits.parse::<i32>().map_err(|_| anyhow!("bad mana cost"))?;
                digits.clear();
            }
            match ch {
                'W' | 'U' | 'B' | 'R' | 'G' => colored.push(ch.to_string()),
                '{' | '}' | ' ' | '/' => {}
                'X' => {}
                other => bail!("unsupported mana symbol: {other}"),
            }
        }
    }
    if !digits.is_empty() {
        generic += digits.parse::<i32>().map_err(|_| anyhow!("bad mana cost"))?;
    }
    Ok((generic, colored))
}

impl GameState {
    pub fn from_definition(def: &Value, seed: u64) -> Result<GameState> {
        let players_val = def
            .get("players")
            .and_then(|v| v.as_array())
            .ok_or_else(|| anyhow!("definition must contain a players array"))?;
        if players_val.len() < 2 {
            bail!("a game needs at least two players");
        }
        let mut next_uid = 1u32;
        let mut players = Vec::new();
        for (idx, p) in players_val.iter().enumerate() {
            let name = p
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("Player")
                .to_string();
            let life = p.get("life").and_then(|v| v.as_i64()).unwrap_or(20) as i32;
            let mut hand = names_to_ids(p.get("hand"))?;
            let mut library = names_to_ids(p.get("library"))?;
            if p.get("deck").is_some() {
                let mut deck = names_to_ids(p.get("deck"))?;
                let pseed = seed.wrapping_add((idx as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
                let mut rng = Rng::new(pseed);
                rng.shuffle(&mut deck);
                for _ in 0..7.min(deck.len()) {
                    if let Some(id) = deck.pop() {
                        hand.push(id);
                    }
                }
                library = deck;
            }
            let mut battlefield = Vec::new();
            if let Some(bf) = p.get("battlefield").and_then(|v| v.as_array()) {
                for item in bf {
                    let (card_key, tapped, sick) = if let Some(s) = item.as_str() {
                        (s.to_string(), false, false)
                    } else {
                        let key = item
                            .get("card")
                            .and_then(|v| v.as_str())
                            .ok_or_else(|| anyhow!("battlefield entry missing card"))?
                            .to_string();
                        let tapped = item.get("tapped").and_then(|v| v.as_bool()).unwrap_or(false);
                        let sick = item
                            .get("summoning_sick")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        (key, tapped, sick)
                    };
                    let card = find_card(&card_key)
                        .ok_or_else(|| anyhow!("unknown fixture card: {card_key}"))?
                        .clone();
                    battlefield.push(Permanent {
                        uid: next_uid,
                        card,
                        tapped,
                        summoning_sick: sick,
                        power_bonus: 0,
                        toughness_bonus: 0,
                        damage: 0,
                    });
                    next_uid += 1;
                }
            }
            let graveyard = names_to_ids(p.get("graveyard"))?;
            players.push(PlayerState {
                name,
                life,
                hand,
                library,
                battlefield,
                graveyard,
                land_played: false,
            });
        }
        Ok(GameState {
            players,
            active: 0,
            turn: 1,
            next_uid,
            winner: None,
            log: Vec::new(),
        })
    }

    pub fn summary(&self) -> Value {
        json!({
            "turn": self.turn,
            "active": self.active,
            "winner": self.winner,
            "winner_name": self.winner.map(|i| self.players[i].name.clone()),
            "players": self.players.iter().map(|p| p.summary()).collect::<Vec<_>>(),
            "log": self.log,
        })
    }

    pub fn apply(&mut self, action: &Value) -> Result<Value> {
        if self.winner.is_some() {
            bail!("game already finished");
        }
        let op = action
            .get("op")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("action missing op"))?;
        match op {
            "play_land" => self.act_play_land(action),
            "cast" => self.act_cast(action),
            "combat" => self.act_combat(),
            "end_turn" | "pass" => self.act_end_turn(),
            other => bail!("unknown action op: {other}"),
        }
    }

    #[allow(dead_code)]
    pub fn run_actions(&mut self, actions: &[Value]) -> Result<Vec<Value>> {
        let mut effects = Vec::new();
        for action in actions {
            effects.push(self.apply(action)?);
        }
        Ok(effects)
    }

    fn opponent_of(&self, idx: usize) -> usize {
        if self.players.len() == 2 {
            1 - idx
        } else {
            (idx + 1) % self.players.len()
        }
    }

    fn mark_if_dead(&mut self, idx: usize) {
        if self.winner.is_none() && self.players[idx].life <= 0 {
            self.winner = Some(self.opponent_of(idx));
        }
    }

    fn draw_cards(&mut self, player: usize, n: usize) -> usize {
        let mut drawn = 0;
        for _ in 0..n {
            if let Some(id) = self.players[player].library.pop() {
                self.players[player].hand.push(id);
                drawn += 1;
            } else {
                self.winner = Some(self.opponent_of(player));
                self.log.push(format!("{} attempts to draw from an empty library and loses", self.players[player].name));
                break;
            }
        }
        drawn
    }

    fn pay_mana(&mut self, player: usize, colored: &[String], generic: i32) -> Result<()> {
        let len = self.players[player].battlefield.len();
        let mut used = vec![false; len];
        for color in colored {
            let mut found = None;
            for i in 0..len {
                if used[i] {
                    continue;
                }
                let perm = &self.players[player].battlefield[i];
                if perm.tapped || perm.card.produces.is_empty() {
                    continue;
                }
                if perm.card.produces.iter().any(|p| p == color) {
                    found = Some(i);
                    break;
                }
            }
            match found {
                Some(i) => used[i] = true,
                None => bail!("insufficient mana: need {color}"),
            }
        }
        let mut generic_left = generic;
        for i in 0..len {
            if generic_left == 0 {
                break;
            }
            if used[i] {
                continue;
            }
            let perm = &self.players[player].battlefield[i];
            if perm.tapped || perm.card.produces.is_empty() {
                continue;
            }
            used[i] = true;
            generic_left -= 1;
        }
        if generic_left > 0 {
            bail!("insufficient mana: need {generic_left} generic");
        }
        for i in 0..len {
            if used[i] {
                self.players[player].battlefield[i].tapped = true;
            }
        }
        Ok(())
    }

    fn act_play_land(&mut self, action: &Value) -> Result<Value> {
        let active = self.active;
        let key = action
            .get("card")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("play_land requires card"))?;
        let card = find_card(key).ok_or_else(|| anyhow!("unknown card: {key}"))?;
        if !card.is_land() {
            bail!("{} is not a land", card.name);
        }
        if self.players[active].land_played {
            bail!("land already played this turn");
        }
        let pos = self.players[active]
            .hand
            .iter()
            .position(|id| id == &card.id)
            .ok_or_else(|| anyhow!("{} is not in hand", card.name))?;
        self.players[active].hand.remove(pos);
        let uid = self.next_uid;
        self.next_uid += 1;
        self.players[active].battlefield.push(Permanent {
            uid,
            card: card.clone(),
            tapped: false,
            summoning_sick: false,
            power_bonus: 0,
            toughness_bonus: 0,
            damage: 0,
        });
        self.players[active].land_played = true;
        self.log.push(format!("{} plays {}", self.players[active].name, card.name));
        Ok(json!({"ok": true, "op": "play_land", "card": card.name, "uid": uid}))
    }

    fn resolve_target(&self, active: usize, action: &Value, spec: &str) -> Result<Target> {
        if let Some(t) = action.get("target") {
            return self.parse_target_value(t, active);
        }
        match spec {
            "self" => Ok(Target::Player(active)),
            "opponent" | "player" | "any" => Ok(Target::Player(self.opponent_of(active))),
            "creature" => bail!("a creature target is required"),
            other => bail!("unsupported target spec: {other}"),
        }
    }

    fn parse_target_value(&self, value: &Value, active: usize) -> Result<Target> {
        if let Some(s) = value.as_str() {
            return match s {
                "self" => Ok(Target::Player(active)),
                "opponent" => Ok(Target::Player(self.opponent_of(active))),
                "any" | "player" => Ok(Target::Player(self.opponent_of(active))),
                other if other.starts_with("player:") => {
                    let idx = other[7..]
                        .parse::<usize>()
                        .map_err(|_| anyhow!("bad player target: {other}"))?;
                    if idx >= self.players.len() {
                        bail!("player target out of range: {idx}");
                    }
                    Ok(Target::Player(idx))
                }
                other => self.find_creature_target(other),
            };
        }
        if let Some(n) = value.as_u64() {
            return self.find_creature_by_uid(n as u32);
        }
        if let Some(obj) = value.as_object() {
            let kind = obj.get("kind").and_then(|v| v.as_str()).unwrap_or("");
            match kind {
                "player" => {
                    let idx = obj
                        .get("index")
                        .and_then(|v| v.as_u64())
                        .ok_or_else(|| anyhow!("player target needs index"))? as usize;
                    if idx >= self.players.len() {
                        bail!("player target out of range: {idx}");
                    }
                    Ok(Target::Player(idx))
                }
                "creature" => {
                    if let Some(uid) = obj.get("uid").and_then(|v| v.as_u64()) {
                        self.find_creature_by_uid(uid as u32)
                    } else if let Some(name) = obj.get("name").and_then(|v| v.as_str()) {
                        self.find_creature_target(name)
                    } else if let Some(id) = obj.get("id").and_then(|v| v.as_str()) {
                        self.find_creature_target(id)
                    } else {
                        bail!("creature target needs uid, id or name")
                    }
                }
                other => bail!("unsupported target kind: {other}"),
            }
        } else {
            bail!("unsupported target value")
        }
    }

    fn find_creature_target(&self, key: &str) -> Result<Target> {
        let card = find_card(key);
        for (pi, p) in self.players.iter().enumerate() {
            for (ci, perm) in p.battlefield.iter().enumerate() {
                if perm.card.id.eq_ignore_ascii_case(key)
                    || perm.card.name.eq_ignore_ascii_case(key)
                    || card.map(|c| c.id == perm.card.id).unwrap_or(false)
                {
                    return Ok(Target::Creature(pi, ci));
                }
            }
        }
        bail!("creature target not found: {key}")
    }

    fn find_creature_by_uid(&self, uid: u32) -> Result<Target> {
        for (pi, p) in self.players.iter().enumerate() {
            for (ci, perm) in p.battlefield.iter().enumerate() {
                if perm.uid == uid {
                    return Ok(Target::Creature(pi, ci));
                }
            }
        }
        bail!("creature uid not found: {uid}")
    }

    fn act_cast(&mut self, action: &Value) -> Result<Value> {
        let active = self.active;
        let key = action
            .get("card")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("cast requires card"))?;
        let card = find_card(key).ok_or_else(|| anyhow!("unknown card: {key}"))?.clone();
        let pos = self.players[active]
            .hand
            .iter()
            .position(|id| id == &card.id)
            .ok_or_else(|| anyhow!("{} is not in hand", card.name))?;
        let (generic, colored) = parse_mana_cost(&card.mana_cost)?;
        self.pay_mana(active, &colored, generic)?;
        self.players[active].hand.remove(pos);
        let mut effects = Vec::new();
        let mut uid_value = Value::Null;
        if card.is_permanent() {
            let uid = self.next_uid;
            self.next_uid += 1;
            uid_value = json!(uid);
            self.players[active].battlefield.push(Permanent {
                uid,
                card: card.clone(),
                tapped: false,
                summoning_sick: card.is_creature(),
                power_bonus: 0,
                toughness_bonus: 0,
                damage: 0,
            });
        } else {
            if let Some(script) = card.script.clone() {
                effects = self.resolve_script(active, action, &script)?;
            }
            self.players[active].graveyard.push(card.id.clone());
        }
        self.log.push(format!("{} casts {}", self.players[active].name, card.name));
        Ok(json!({
            "ok": true,
            "op": "cast",
            "card": card.name,
            "uid": uid_value,
            "effects": effects,
        }))
    }

    fn resolve_script(&mut self, active: usize, action: &Value, script: &str) -> Result<Vec<Value>> {
        let mut results = Vec::new();
        for clause in script.split(';') {
            let clause = clause.trim();
            if clause.is_empty() {
                continue;
            }
            let toks: Vec<&str> = clause.split_whitespace().collect();
            let op = *toks.first().ok_or_else(|| anyhow!("empty script clause"))?;
            let target_spec = toks
                .iter()
                .find(|t| t.starts_with("target:"))
                .map(|t| t.trim_start_matches("target:"))
                .unwrap_or("");
            match op {
                "deal_damage" => {
                    let n: i32 = toks
                        .get(1)
                        .ok_or_else(|| anyhow!("deal_damage needs amount"))?
                        .parse()
                        .map_err(|_| anyhow!("bad damage amount"))?;
                    let target = self.resolve_target(active, action, target_spec)?;
                    match target {
                        Target::Player(idx) => {
                            self.players[idx].life -= n;
                            self.log.push(format!(
                                "{} takes {} damage",
                                self.players[idx].name, n
                            ));
                            self.mark_if_dead(idx);
                        }
                        Target::Creature(owner, idx) => {
                            self.damage_creature(owner, idx, n);
                        }
                    }
                    results.push(json!({"op": "deal_damage", "amount": n}));
                }
                "draw" => {
                    let n: usize = toks
                        .get(1)
                        .ok_or_else(|| anyhow!("draw needs count"))?
                        .parse()
                        .map_err(|_| anyhow!("bad draw count"))?;
                    let drawn = self.draw_cards(active, n);
                    results.push(json!({"op": "draw", "drawn": drawn}));
                }
                "gain_life" => {
                    let n: i32 = toks
                        .get(1)
                        .ok_or_else(|| anyhow!("gain_life needs amount"))?
                        .parse()
                        .map_err(|_| anyhow!("bad life amount"))?;
                    let target = self.resolve_target(active, action, target_spec)?;
                    match target {
                        Target::Player(idx) => {
                            self.players[idx].life += n;
                            results.push(json!({"op": "gain_life", "amount": n, "player": self.players[idx].name}));
                        }
                        Target::Creature(_, _) => bail!("gain_life target must be a player"),
                    }
                }
                "destroy" => {
                    let target = self.resolve_target(active, action, if target_spec.is_empty() { "creature" } else { target_spec })?;
                    match target {
                        Target::Creature(owner, idx) => {
                            let perm = self.players[owner].battlefield.remove(idx);
                            let name = perm.card.name.clone();
                            self.players[owner].graveyard.push(perm.card.id);
                            self.log.push(format!("{name} is destroyed"));
                            results.push(json!({"op": "destroy", "card": name}));
                        }
                        Target::Player(_) => bail!("destroy target must be a creature"),
                    }
                }
                "pump" => {
                    let p: i32 = toks
                        .get(1)
                        .ok_or_else(|| anyhow!("pump needs power"))?
                        .parse()
                        .map_err(|_| anyhow!("bad pump power"))?;
                    let t: i32 = toks
                        .get(2)
                        .ok_or_else(|| anyhow!("pump needs toughness"))?
                        .parse()
                        .map_err(|_| anyhow!("bad pump toughness"))?;
                    let target = self.resolve_target(active, action, if target_spec.is_empty() { "creature" } else { target_spec })?;
                    match target {
                        Target::Creature(owner, idx) => {
                            let perm = &mut self.players[owner].battlefield[idx];
                            perm.power_bonus += p;
                            perm.toughness_bonus += t;
                            let name = perm.card.name.clone();
                            results.push(json!({"op": "pump", "card": name, "power": p, "toughness": t}));
                        }
                        Target::Player(_) => bail!("pump target must be a creature"),
                    }
                }
                "ramp_land" => {
                    let n: usize = toks
                        .get(1)
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(1);
                    let mut moved = Vec::new();
                    for _ in 0..n {
                        let pos = (0..self.players[active].library.len())
                            .rev()
                            .find(|&i| {
                                card_by_id(&self.players[active].library[i])
                                    .map(|c| c.is_land())
                                    .unwrap_or(false)
                            });
                        match pos {
                            Some(i) => {
                                let id = self.players[active].library.remove(i);
                                let card = card_by_id(&id).unwrap().clone();
                                let uid = self.next_uid;
                                self.next_uid += 1;
                                moved.push(card.name.clone());
                                self.players[active].battlefield.push(Permanent {
                                    uid,
                                    card,
                                    tapped: true,
                                    summoning_sick: false,
                                    power_bonus: 0,
                                    toughness_bonus: 0,
                                    damage: 0,
                                });
                            }
                            None => break,
                        }
                    }
                    results.push(json!({"op": "ramp_land", "lands": moved}));
                }
                "damage_all" => {
                    let n: i32 = toks
                        .get(1)
                        .ok_or_else(|| anyhow!("damage_all needs amount"))?
                        .parse()
                        .map_err(|_| anyhow!("bad damage amount"))?;
                    let mut dead = Vec::new();
                    for (pi, p) in self.players.iter_mut().enumerate() {
                        for perm in &mut p.battlefield {
                            if perm.is_creature() {
                                perm.damage += n;
                                if perm.damage >= perm.toughness().max(0) {
                                    dead.push((pi, perm.uid));
                                }
                            }
                        }
                    }
                    for (pi, uid) in dead {
                        if let Some(idx) = self.players[pi].battlefield.iter().position(|p| p.uid == uid) {
                            let perm = self.players[pi].battlefield.remove(idx);
                            self.players[pi].graveyard.push(perm.card.id);
                        }
                    }
                    results.push(json!({"op": "damage_all", "amount": n}));
                }
                other => bail!("unknown script op: {other}"),
            }
        }
        Ok(results)
    }

    fn damage_creature(&mut self, owner: usize, idx: usize, amount: i32) {
        let dead = {
            let perm = &mut self.players[owner].battlefield[idx];
            perm.damage += amount;
            perm.damage >= perm.toughness().max(0)
        };
        if dead {
            let perm = self.players[owner].battlefield.remove(idx);
            self.players[owner].graveyard.push(perm.card.id);
        }
    }

    fn act_combat(&mut self) -> Result<Value> {
        let active = self.active;
        let opp = self.opponent_of(active);
        let attackers: Vec<usize> = self.players[active]
            .battlefield
            .iter()
            .enumerate()
            .filter(|(_, p)| p.is_creature() && !p.tapped && !p.summoning_sick)
            .map(|(i, _)| i)
            .collect();
        if attackers.is_empty() {
            bail!("no eligible attackers");
        }
        let mut total = 0i32;
        let mut names = Vec::new();
        for &i in &attackers {
            let perm = &mut self.players[active].battlefield[i];
            perm.tapped = true;
            total += perm.power().max(0);
            names.push(perm.card.name.clone());
        }
        self.players[opp].life -= total;
        self.log.push(format!(
            "{} attacks with {} for {} damage",
            self.players[active].name,
            names.join(", "),
            total
        ));
        self.mark_if_dead(opp);
        Ok(json!({
            "ok": true,
            "op": "combat",
            "attackers": names,
            "damage": total,
            "defending_player": self.players[opp].name,
        }))
    }

    fn act_end_turn(&mut self) -> Result<Value> {
        let n = self.players.len();
        self.active = (self.active + 1) % n;
        self.turn += 1;
        let active = self.active;
        for perm in &mut self.players[active].battlefield {
            perm.tapped = false;
            if perm.is_creature() {
                perm.summoning_sick = false;
            }
        }
        self.players[active].land_played = false;
        let drawn = self.draw_cards(active, 1);
        self.log.push(format!(
            "{} begins turn {} and draws {}",
            self.players[active].name, self.turn, drawn
        ));
        Ok(json!({
            "ok": true,
            "op": "end_turn",
            "active": self.active,
            "turn": self.turn,
            "drawn": drawn,
        }))
    }

    pub fn matches_expected(&self, expected: &Value) -> bool {
        if let Some(w) = expected.get("winner") {
            if w.is_null() {
                if self.winner.is_some() {
                    return false;
                }
            } else if self.winner != w.as_u64().map(|n| n as usize) {
                return false;
            }
        }
        if let Some(life) = expected.get("life").and_then(|v| v.as_array()) {
            if life.len() != self.players.len() {
                return false;
            }
            for (i, l) in life.iter().enumerate() {
                if self.players[i].life != l.as_i64().unwrap_or(i64::MIN) as i32 {
                    return false;
                }
            }
        }
        if let Some(turn) = expected.get("turn").and_then(|v| v.as_u64()) {
            if self.turn as u64 != turn {
                return false;
            }
        }
        if let Some(bf) = expected.get("battlefield").and_then(|v| v.as_array()) {
            if bf.len() != self.players.len() {
                return false;
            }
            for (i, names) in bf.iter().enumerate() {
                let want: Vec<String> = names
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(|s| s.to_string()))
                            .collect()
                    })
                    .unwrap_or_default();
                let got: Vec<String> = self.players[i]
                    .battlefield
                    .iter()
                    .map(|p| p.card.name.clone())
                    .collect();
                if got != want {
                    return false;
                }
            }
        }
        true
    }

    pub fn objective_met(&self, objective: &Value) -> Result<bool> {
        let kind = objective
            .get("type")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("objective missing type"))?;
        match kind {
            "win" => {
                let player = objective.get("player").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                let max_turn = objective.get("max_turn").and_then(|v| v.as_u64());
                let won = self.winner == Some(player);
                let on_time = max_turn.map(|m| self.turn as u64 <= m).unwrap_or(true);
                Ok(won && on_time)
            }
            "damage_total" => {
                let player = objective.get("player").and_then(|v| v.as_u64()).unwrap_or(1) as usize;
                let gte = objective.get("gte").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                let initial = objective.get("initial_life").and_then(|v| v.as_i64()).unwrap_or(20) as i32;
                let dealt = initial - self.players.get(player).map(|p| p.life).unwrap_or(initial);
                Ok(dealt >= gte)
            }
            other => bail!("unsupported objective type: {other}"),
        }
    }
}

fn card_rating(card: &CardDef) -> i32 {
    let rarity = match card.rarity.as_str() {
        "rare" => 3,
        "uncommon" => 2,
        _ => 1,
    };
    let stats = if card.is_creature() {
        card.p() + card.t()
    } else if card.is_land() {
        0
    } else {
        4
    };
    rarity * 10 + stats + card.mana_value
}

pub fn pack_card_ids(kind: &str, seed: u64) -> Result<Vec<String>> {
    let boosters = crate::fixtures::boosters();
    let booster = crate::fixtures::find_in_array(&boosters, "boosters", "id", kind)
        .ok_or_else(|| anyhow!("unknown booster kind: {kind}"))?;
    let composition = booster
        .get("composition")
        .and_then(|v| v.as_array())
        .ok_or_else(|| anyhow!("booster missing composition"))?;
    let mut rng = Rng::new(seed);
    let mut picked = Vec::new();
    for slot in composition {
        let rarity = slot.get("rarity").and_then(|v| v.as_str()).unwrap_or("");
        let count = slot.get("count").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let pool: Vec<&CardDef> = cards().iter().filter(|c| c.rarity == rarity).collect();
        if pool.is_empty() {
            bail!("no fixture cards of rarity {rarity}");
        }
        for _ in 0..count {
            let idx = rng.range(pool.len());
            picked.push(pool[idx].id.clone());
        }
    }
    Ok(picked)
}

pub fn ai_choose_action(difficulty_id: &str, state: &Value) -> Result<Value> {
    let ai = crate::fixtures::ai();
    let difficulty = crate::fixtures::find_in_array(&ai, "difficulties", "id", difficulty_id)
        .ok_or_else(|| anyhow!("unknown AI difficulty: {difficulty_id}"))?
        .clone();
    let mistake_rate = difficulty.get("mistake_rate").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let opp_life = state.get("opponent_life").and_then(|v| v.as_i64()).unwrap_or(20) as i32;
    let seed = state.get("seed").and_then(|v| v.as_u64()).unwrap_or(0);
    let hand: Vec<String> = state
        .get("hand")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default();
    let battlefield: Vec<Value> = state
        .get("battlefield")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let opponent_creatures = state
        .get("opponent_creatures")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);

    #[derive(Clone)]
    struct Cand {
        name: String,
        score: i64,
        action: Value,
    }
    let mut candidates: Vec<Cand> = Vec::new();
    let mut ready_power = 0i64;
    let mut battlefield_creatures = 0i64;
    for item in &battlefield {
        let key = item
            .as_str()
            .map(|s| s.to_string())
            .or_else(|| item.get("card").and_then(|v| v.as_str()).map(|s| s.to_string()));
        let Some(key) = key else { continue };
        let Some(card) = find_card(&key) else { continue };
        if card.is_creature() {
            battlefield_creatures += 1;
            let tapped = item.get("tapped").and_then(|v| v.as_bool()).unwrap_or(false);
            let sick = item.get("summoning_sick").and_then(|v| v.as_bool()).unwrap_or(false);
            if !tapped && !sick {
                ready_power += card.p() as i64;
            }
        }
    }
    if ready_power > 0 {
        let score = if ready_power >= opp_life as i64 {
            1000 + ready_power * 10
        } else {
            ready_power * 10
        };
        candidates.push(Cand {
            name: "combat".into(),
            score,
            action: json!({"op": "combat"}),
        });
    }
    for name in &hand {
        let Some(card) = find_card(name) else { continue };
        if card.is_land() {
            candidates.push(Cand {
                name: format!("play_land:{}", card.name),
                score: 7,
                action: json!({"op": "play_land", "card": card.name}),
            });
        } else if card.is_creature() {
            let score = (card.p() * 2 + card.t() + card.mana_value) as i64;
            candidates.push(Cand {
                name: format!("cast:{}", card.name),
                score,
                action: json!({"op": "cast", "card": card.name}),
            });
        } else if let Some(script) = &card.script {
            let mut score = 0i64;
            for clause in script.split(';') {
                let toks: Vec<&str> = clause.split_whitespace().collect();
                let op = toks.first().copied().unwrap_or("");
                let spec = toks
                    .iter()
                    .find(|t| t.starts_with("target:"))
                    .map(|t| t.trim_start_matches("target:"))
                    .unwrap_or("");
                match op {
                    "deal_damage" => {
                        let n = toks.get(1).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
                        if spec == "creature" {
                            score += if opponent_creatures > 0 { n * 8 } else { n * 2 };
                        } else if n >= opp_life as i64 {
                            score += 1000 + n * 10;
                        } else {
                            score += n * 10;
                        }
                    }
                    "draw" => {
                        let n = toks.get(1).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
                        score += 5 * n;
                    }
                    "gain_life" => {
                        let n = toks.get(1).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
                        score += 4 * n;
                    }
                    "pump" => score += if battlefield_creatures > 0 { 20 } else { 2 },
                    "destroy" => score += if opponent_creatures > 0 { 30 } else { 1 },
                    "ramp_land" => score += 12,
                    _ => {}
                }
            }
            candidates.push(Cand {
                name: format!("cast:{}", card.name),
                score,
                action: json!({"op": "cast", "card": card.name}),
            });
        }
    }
    candidates.push(Cand {
        name: "end_turn".into(),
        score: 0,
        action: json!({"op": "end_turn"}),
    });
    candidates.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.name.cmp(&b.name)));
    let best_score = candidates[0].score;
    let mut idx = 0usize;
    let roll = ((seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407) >> 33) % 100) as f64;
    let mistake_applied = candidates.len() > 1 && roll < mistake_rate * 100.0;
    if mistake_applied {
        idx = 1 + ((seed / 7) as usize % (candidates.len() - 1));
    }
    let chosen = candidates[idx].clone();
    Ok(json!({
        "difficulty": difficulty_id,
        "parameters": {
            "mistake_rate": mistake_rate,
            "lookahead": difficulty.get("lookahead").cloned().unwrap_or(json!(0)),
            "attack_threshold": difficulty.get("attack_threshold").cloned().unwrap_or(json!(0)),
        },
        "action": chosen.action,
        "chosen": chosen.name,
        "score": chosen.score,
        "best_score": best_score,
        "mistake_applied": mistake_applied,
        "candidates": candidates.iter().map(|c| json!({"name": c.name, "score": c.score})).collect::<Vec<_>>(),
    }))
}

pub fn card_rating_for_draft(card: &CardDef) -> i32 {
    card_rating(card)
}

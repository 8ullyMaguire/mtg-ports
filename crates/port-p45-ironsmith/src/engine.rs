//! Deterministic rules engine for P45 ironsmith (stack, priority, phases, combat,
//! costs, triggers, replacement effects, CR 613 P/T layers, mana planning).

use crate::*;
use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

// ---------------------------------------------------------------------------
// Phases
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Untap,
    Upkeep,
    Draw,
    PrecombatMain,
    BeginCombat,
    DeclareAttackers,
    DeclareBlockers,
    CombatDamage,
    EndCombat,
    PostcombatMain,
    EndStep,
    Cleanup,
}

impl Phase {
    pub fn name(&self) -> &'static str {
        match self {
            Phase::Untap => "untap",
            Phase::Upkeep => "upkeep",
            Phase::Draw => "draw",
            Phase::PrecombatMain => "precombat_main",
            Phase::BeginCombat => "begin_combat",
            Phase::DeclareAttackers => "declare_attackers",
            Phase::DeclareBlockers => "declare_blockers",
            Phase::CombatDamage => "combat_damage",
            Phase::EndCombat => "end_combat",
            Phase::PostcombatMain => "postcombat_main",
            Phase::EndStep => "end_step",
            Phase::Cleanup => "cleanup",
        }
    }

    pub fn from_name(name: &str) -> Option<Phase> {
        Some(match name.trim().to_ascii_lowercase().as_str() {
            "untap" => Phase::Untap,
            "upkeep" => Phase::Upkeep,
            "draw" => Phase::Draw,
            "precombat_main" => Phase::PrecombatMain,
            "begin_combat" => Phase::BeginCombat,
            "declare_attackers" => Phase::DeclareAttackers,
            "declare_blockers" => Phase::DeclareBlockers,
            "combat_damage" => Phase::CombatDamage,
            "end_combat" => Phase::EndCombat,
            "postcombat_main" => Phase::PostcombatMain,
            "end_step" => Phase::EndStep,
            "cleanup" => Phase::Cleanup,
            _ => return None,
        })
    }

    pub fn track() -> Vec<Phase> {
        vec![
            Phase::Untap,
            Phase::Upkeep,
            Phase::Draw,
            Phase::PrecombatMain,
            Phase::BeginCombat,
            Phase::DeclareAttackers,
            Phase::DeclareBlockers,
            Phase::CombatDamage,
            Phase::EndCombat,
            Phase::PostcombatMain,
            Phase::EndStep,
            Phase::Cleanup,
        ]
    }

    /// Explanation used by the UI `?` phase help button.
    pub fn explain(&self) -> &'static str {
        match self {
            Phase::Untap => "Untap: untap your permanents, clear summoning sickness, reset land drop.",
            Phase::Upkeep => "Upkeep: upkeep triggers go on the stack; both players get priority.",
            Phase::Draw => "Draw: the active player draws one card.",
            Phase::PrecombatMain => "Precombat main: play a land, cast sorceries, creatures and enchantments.",
            Phase::BeginCombat => "Begin combat: last chance before attackers are chosen.",
            Phase::DeclareAttackers => "Declare attackers: active player picks untapped, non-sick creatures.",
            Phase::DeclareBlockers => "Declare blockers: defending player assigns blockers legally.",
            Phase::CombatDamage => "Combat damage: first strike, then normal damage, with lifelink/deathtouch/trample.",
            Phase::EndCombat => "End combat: attackers and blockers are cleared; priority both players.",
            Phase::PostcombatMain => "Postcombat main: second main phase.",
            Phase::EndStep => "End step: 'until end of turn' effects still apply; priority both players.",
            Phase::Cleanup => "Cleanup: 'until end of turn' effects end, damage is cleared, next turn starts.",
        }
    }

    fn next(&self) -> Phase {
        match self {
            Phase::Untap => Phase::Upkeep,
            Phase::Upkeep => Phase::Draw,
            Phase::Draw => Phase::PrecombatMain,
            Phase::PrecombatMain => Phase::BeginCombat,
            Phase::BeginCombat => Phase::DeclareAttackers,
            Phase::DeclareAttackers => Phase::DeclareBlockers,
            Phase::DeclareBlockers => Phase::CombatDamage,
            Phase::CombatDamage => Phase::EndCombat,
            Phase::EndCombat => Phase::PostcombatMain,
            Phase::PostcombatMain => Phase::EndStep,
            Phase::EndStep => Phase::Cleanup,
            Phase::Cleanup => Phase::Untap,
        }
    }
}

// ---------------------------------------------------------------------------
// Zones, permanents, stack
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct ManaPool {
    pub w: u32,
    pub u: u32,
    pub b: u32,
    pub r: u32,
    pub g: u32,
    pub c: u32,
}

impl ManaPool {
    pub fn add(&mut self, color: &str) {
        match color.to_ascii_uppercase().as_str() {
            "W" => self.w += 1,
            "U" => self.u += 1,
            "B" => self.b += 1,
            "R" => self.r += 1,
            "G" => self.g += 1,
            _ => self.c += 1,
        }
    }
    pub fn total(&self) -> u32 {
        self.w + self.u + self.b + self.r + self.g + self.c
    }
    fn field(&mut self, color: &str) -> Option<&mut u32> {
        match color.to_ascii_uppercase().as_str() {
            "W" => Some(&mut self.w),
            "U" => Some(&mut self.u),
            "B" => Some(&mut self.b),
            "R" => Some(&mut self.r),
            "G" => Some(&mut self.g),
            "C" => Some(&mut self.c),
            _ => None,
        }
    }
    pub fn take_color(&mut self, color: &str) -> bool {
        if let Some(f) = self.field(color) {
            if *f > 0 {
                *f -= 1;
                return true;
            }
        }
        false
    }
    pub fn take_generic(&mut self) -> bool {
        for c in ["C", "W", "U", "B", "R", "G"] {
            if self.take_color(c) {
                return true;
            }
        }
        false
    }
    pub fn as_json(&self) -> Value {
        json!({"W": self.w, "U": self.u, "B": self.b, "R": self.r, "G": self.g, "C": self.c})
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CardInstance {
    pub id: u64,
    pub def_name: String,
    pub owner: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Permanent {
    pub id: u64,
    pub def_name: String,
    pub controller: usize,
    pub owner: usize,
    pub tapped: bool,
    pub summoning_sick: bool,
    pub damage: u32,
    pub is_token: bool,
    #[serde(default)]
    pub token_power: Option<i32>,
    #[serde(default)]
    pub token_toughness: Option<i32>,
    #[serde(default)]
    pub token_colors: Vec<String>,
    #[serde(default)]
    pub token_subtype: String,
    #[serde(default)]
    pub counters: BTreeMap<String, i32>,
    pub entered_turn: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Player {
    pub name: String,
    pub life: i32,
    pub hand: Vec<u64>,
    pub library: Vec<u64>,
    pub graveyard: Vec<u64>,
    pub exile: Vec<u64>,
    pub command: Vec<u64>,
    pub pool: ManaPool,
    pub land_played: bool,
    pub lost: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Target {
    Player { player: usize },
    Permanent { id: u64 },
    Spell { id: u64 },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StackItem {
    Spell {
        id: u64,
        card_id: u64,
        name: String,
        controller: usize,
        targets: Vec<Target>,
        x: Option<u32>,
        mode: Option<usize>,
        #[serde(default)]
        is_permanent: bool,
    },
    Triggered {
        id: u64,
        controller: usize,
        name: String,
        effect: Effect,
    },
    Activated {
        id: u64,
        permanent: u64,
        ability: usize,
        controller: usize,
        name: String,
        effect: Effect,
        targets: Vec<Target>,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LogEntry {
    pub turn: u32,
    pub phase: String,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Blocker {
    pub blocker: u64,
    pub attacker: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PendingTrigger {
    pub id: u64,
    pub controller: usize,
    pub source: String,
    pub text: String,
    pub effect: Effect,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DecisionKind {
    Modes,
    Number,
    CardNames,
    Counters,
    Objects,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DecisionPanel {
    pub kind: DecisionKind,
    pub prompt: String,
    pub options: Vec<String>,
    pub min: usize,
    pub max: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PendingCast {
    pub player: usize,
    pub card_id: u64,
    pub targets: Vec<Target>,
    pub mode: Option<usize>,
    pub x: Option<u32>,
    pub pay_life: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PendingEffect {
    pub controller: usize,
    pub effect: Effect,
    pub targets: Vec<Target>,
    pub source_perm: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ContinuousEffect {
    Pump {
        source: Option<u64>,
        target: u64,
        power: i32,
        toughness: i32,
        until_end_of_turn: bool,
        timestamp: u64,
    },
    SetBasePt {
        source: Option<u64>,
        target: u64,
        power: i32,
        toughness: i32,
        until_end_of_turn: bool,
        timestamp: u64,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ManaSnapshot {
    pub tapped: Vec<u64>,
    pub pools: Vec<ManaPool>,
    pub life: Vec<i32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ManaPlanReq {
    #[serde(default)]
    pub require: Vec<String>,
    #[serde(default)]
    pub exclude: Vec<String>,
    #[serde(default)]
    pub prefer: Vec<String>,
    #[serde(default = "default_true")]
    pub pay_life: bool,
}

impl Default for ManaPlanReq {
    fn default() -> Self {
        Self { require: Vec::new(), exclude: Vec::new(), prefer: Vec::new(), pay_life: true }
    }
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ManaTap {
    pub permanent: u64,
    pub color: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ManaPlan {
    pub ok: bool,
    pub taps: Vec<ManaTap>,
    pub life_payment: u32,
    pub phyrexian_paid_with_life: u32,
    pub mana_value: u32,
    pub shortfall: Option<String>,
    pub replan: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GameOver {
    pub loser: usize,
    pub winner: usize,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Setup {
    Random,
    Puzzle { id: String },
    Custom,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Game {
    pub id: String,
    pub schema: String,
    pub seed: u64,
    pub rng_state: u64,
    pub turn: u32,
    pub active: usize,
    pub priority: usize,
    pub phase: Phase,
    pub passes: usize,
    pub players: Vec<Player>,
    pub cards: BTreeMap<u64, CardInstance>,
    pub battlefield: Vec<Permanent>,
    pub stack: Vec<StackItem>,
    pub log: Vec<LogEntry>,
    pub next_id: u64,
    pub next_stack_id: u64,
    pub pending_triggers: Vec<PendingTrigger>,
    pub pending_decision: Option<DecisionPanel>,
    pub pending_cast: Option<PendingCast>,
    pub pending_effect: Option<PendingEffect>,
    pub continuous: Vec<ContinuousEffect>,
    pub timestamp: u64,
    pub replacement_order: Vec<String>,
    pub replacements_applied: Vec<String>,
    pub attackers: Vec<u64>,
    pub blockers: Vec<Blocker>,
    pub attackers_declared: bool,
    pub blockers_declared: bool,
    pub damage_step: u8,
    pub damage_resolved: bool,
    pub named_cards: Vec<String>,
    pub mana_snapshot: Option<ManaSnapshot>,
    pub game_over: Option<GameOver>,
    pub clock: Option<ChessClock>,
    pub action_log: Vec<Action>,
    pub setup: Setup,
    pub custom_cards: Vec<CardDef>,
    #[serde(default)]
    pub goldfish: bool,
    #[serde(default)]
    pub chosen_objects: Vec<u64>,
}

impl Game {
    pub fn setup_json_id(&self) -> Option<String> {
        match &self.setup {
            Setup::Puzzle { id } => Some(id.clone()),
            _ => None,
        }
    }

    pub fn stack_spell_id(&self) -> Option<u64> {
        self.stack.iter().rev().find_map(|s| match s {
            StackItem::Spell { id, .. } => Some(*id),
            _ => None,
        })
    }
}

// ---------------------------------------------------------------------------
// Actions
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    PlayLand {
        player: usize,
        card: u64,
    },
    CastSpell {
        player: usize,
        card: u64,
        #[serde(default)]
        targets: Vec<Target>,
        #[serde(default)]
        x: Option<u32>,
        #[serde(default)]
        mode: Option<usize>,
        #[serde(default)]
        pay_life: Option<bool>,
    },
    ActivateAbility {
        player: usize,
        permanent: u64,
        ability: usize,
        #[serde(default)]
        targets: Vec<Target>,
    },
    TapForMana {
        player: usize,
        permanent: u64,
        color: String,
    },
    PassPriority {
        player: usize,
    },
    DeclareAttackers {
        player: usize,
        attackers: Vec<u64>,
    },
    DeclareBlockers {
        player: usize,
        blocks: Vec<Blocker>,
    },
    ChooseDecision {
        player: usize,
        choice: Vec<String>,
    },
    OrderTriggers {
        player: usize,
        order: Vec<usize>,
    },
    OrderReplacements {
        player: usize,
        order: Vec<String>,
    },
    UndoMana,
}

// ---------------------------------------------------------------------------
// Deterministic RNG + game setup
// ---------------------------------------------------------------------------

fn next_rand(state: &mut u64) -> u64 {
    // xorshift64*
    let mut x = *state;
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    *state = x;
    x.wrapping_mul(0x2545F4914F6CDD1D)
}

fn shuffle(ids: &mut Vec<u64>, state: &mut u64) {
    for i in (1..ids.len()).rev() {
        let j = (next_rand(state) % ((i as u64) + 1)) as usize;
        ids.swap(i, j);
    }
}

fn default_library(index: usize) -> Vec<&'static str> {
    let (land, others): (&str, &[&str]) = match index % 2 {
        0 => (
            "Forge Mountain",
            &["Spark", "Bolt of Lightning", "Goblin Raider", "Hasty Ogre", "Healing Touch", "Bear Cub", "Growth"],
        ),
        _ => (
            "Forge Island",
            &["Watchful Owl", "Thought Seer", "Cancel Spell", "Shrink", "Name Caller", "Bear Cub", "Raise Banner"],
        ),
    };
    let mut out = Vec::new();
    for _ in 0..17 {
        out.push(land);
    }
    for i in 0..23 {
        out.push(others[i % others.len()]);
    }
    out
}

fn player_from_names(game: &mut Game, index: usize, name: &str) {
    let mut library = Vec::new();
    for card_name in default_library(index) {
        let id = game.next_id;
        game.next_id += 1;
        game.cards.insert(
            id,
            CardInstance { id, def_name: card_name.to_string(), owner: index },
        );
        library.push(id);
    }
    shuffle(&mut library, &mut game.rng_state);
    let mut hand = Vec::new();
    for _ in 0..7 {
        if let Some(c) = library.pop() {
            hand.push(c);
        }
    }
    game.players.push(Player {
        name: name.to_string(),
        life: 20,
        hand,
        library,
        graveyard: Vec::new(),
        exile: Vec::new(),
        command: Vec::new(),
        pool: ManaPool::default(),
        land_played: false,
        lost: false,
    });
}

fn base_game(seed: u64, players: &[String]) -> Result<Game> {
    if players.len() < 2 || players.len() > MAX_PLAYERS {
        bail!("bad_request: player count must be 2..={MAX_PLAYERS}");
    }
    let id_hash = sha256_hex(format!("p45-game:{seed}:{}", players.join(",")).as_bytes());
    let mut game = Game {
        id: id_hash[..12].to_string(),
        schema: STATE_SCHEMA.to_string(),
        seed,
        rng_state: if seed == 0 { 0x9E3779B97F4A7C15 } else { seed.wrapping_mul(0x9E3779B97F4A7C15) | 1 },
        turn: 1,
        active: 0,
        priority: 0,
        phase: Phase::PrecombatMain,
        passes: 0,
        players: Vec::new(),
        cards: BTreeMap::new(),
        battlefield: Vec::new(),
        stack: Vec::new(),
        log: Vec::new(),
        next_id: 1,
        next_stack_id: 1,
        pending_triggers: Vec::new(),
        pending_decision: None,
        pending_cast: None,
        pending_effect: None,
        continuous: Vec::new(),
        timestamp: 1,
        replacement_order: vec!["double".into(), "prevent".into()],
        replacements_applied: Vec::new(),
        attackers: Vec::new(),
        blockers: Vec::new(),
        attackers_declared: false,
        blockers_declared: false,
        damage_step: 0,
        damage_resolved: false,
        named_cards: Vec::new(),
        mana_snapshot: None,
        game_over: None,
        clock: None,
        action_log: Vec::new(),
        setup: Setup::Random,
        custom_cards: Vec::new(),
        goldfish: false,
        chosen_objects: Vec::new(),
    };
    for (i, n) in players.iter().enumerate() {
        player_from_names(&mut game, i, n);
    }
    Ok(game)
}

pub fn new_game(seed: u64, players: &[String]) -> Result<Game> {
    let mut game = base_game(seed, players)?;
    game.log.push(LogEntry {
        turn: 1,
        phase: "precombat_main".into(),
        text: format!("Game {} started with seed {seed}; players: {}", game.id, players.join(" vs ")),
    });
    Ok(game)
}

fn add_card_instance(game: &mut Game, name: &str, owner: usize) -> Result<u64> {
    let id = game.next_id;
    game.next_id += 1;
    game.cards.insert(id, CardInstance { id, def_name: name.to_string(), owner });
    Ok(id)
}

fn add_permanent(game: &mut Game, name: &str, controller: usize, owner: usize, tapped: bool) -> Result<u64> {
    if !game.custom_cards.iter().any(|c| c.name == name) && card_by_name(name).is_none() {
        bail!("bad_card: unknown card '{name}'");
    }
    let id = add_card_instance(game, name, owner)?;
    let sick = !card_has_keyword_in_game(game, name, Keyword::Haste)
        && !card_is_land_in_game(game, name);
    game.battlefield.push(Permanent {
        id,
        def_name: name.to_string(),
        controller,
        owner,
        tapped,
        summoning_sick: sick,
        damage: 0,
        is_token: false,
        token_power: None,
        token_toughness: None,
        token_colors: Vec::new(),
        token_subtype: String::new(),
        counters: BTreeMap::new(),
        entered_turn: game.turn,
    });
    Ok(id)
}

fn add_token(game: &mut Game, controller: usize, power: u32, toughness: u32, colors: &[String], subtype: &str) -> u64 {
    let id = game.next_id;
    game.next_id += 1;
    let name = format!("{subtype} Token");
    game.cards.insert(id, CardInstance { id, def_name: name.clone(), owner: controller });
    game.battlefield.push(Permanent {
        id,
        def_name: name,
        controller,
        owner: controller,
        tapped: false,
        summoning_sick: true,
        damage: 0,
        is_token: true,
        token_power: Some(power as i32),
        token_toughness: Some(toughness as i32),
        token_colors: colors.to_vec(),
        token_subtype: subtype.to_string(),
        counters: BTreeMap::new(),
        entered_turn: game.turn,
    });
    id
}

fn card_has_keyword_in_game(game: &Game, name: &str, kw: Keyword) -> bool {
    if let Some(c) = game.custom_cards.iter().find(|c| c.name == name) {
        return c.has_keyword(kw);
    }
    card_by_name(name).map(|c| c.has_keyword(kw)).unwrap_or(false)
}

fn card_is_land_in_game(game: &Game, name: &str) -> bool {
    if let Some(c) = game.custom_cards.iter().find(|c| c.name == name) {
        return c.is_land();
    }
    card_by_name(name).map(|c| c.is_land()).unwrap_or(false)
}

fn card_def_in_game(game: &Game, name: &str) -> Option<CardDef> {
    if let Some(c) = game.custom_cards.iter().find(|c| c.name == name) {
        return Some(c.clone());
    }
    card_by_name(name).cloned()
}

pub fn load_puzzle(id: &str) -> Result<Game> {
    let p = puzzle(id).ok_or_else(|| anyhow!("not_found: puzzle '{id}' does not exist"))?;
    let names: Vec<String> = p.players.iter().map(|pl| pl.name.clone()).collect();
    let mut game = base_game(45, &names)?;
    // Clear the default libraries/hands; rebuild from puzzle definition.
    for pl in &mut game.players {
        pl.hand.clear();
        pl.library.clear();
    }
    game.battlefield.clear();
    game.cards.clear();
    game.next_id = 1;
    game.setup = Setup::Puzzle { id: p.id.clone() };
    game.turn = p.turn;
    game.active = p.active.min(game.players.len().saturating_sub(1));
    game.priority = p.active;
    game.phase = Phase::from_name(&p.phase)
        .ok_or_else(|| anyhow!("bad_puzzle: unknown phase '{}'", p.phase))?;
    for (idx, pp) in p.players.iter().enumerate() {
        game.players[idx].life = pp.life;
        for name in &pp.hand {
            let cid = add_card_instance(&mut game, name, idx)?;
            game.players[idx].hand.push(cid);
        }
        for perm in &pp.battlefield {
            add_permanent(&mut game, &perm.name, idx, idx, perm.tapped)?;
        }
        for name in &pp.library {
            let cid = add_card_instance(&mut game, name, idx)?;
            game.players[idx].library.push(cid);
        }
        for name in &pp.graveyard {
            let cid = add_card_instance(&mut game, name, idx)?;
            game.players[idx].graveyard.push(cid);
        }
    }
    game.log.push(LogEntry {
        turn: game.turn,
        phase: game.phase.name().into(),
        text: format!("Puzzle '{}' loaded: {}", p.name, p.objective),
    });
    Ok(game)
}

// ---------------------------------------------------------------------------
// Layers (CR 613)
// ---------------------------------------------------------------------------

/// Compute a permanent's power/toughness applying layers in order:
/// 7a base, 7b set-base (timestamps), 7c modifiers (pumps + anthems), 7d counters.
pub fn modified_pt(game: &Game, perm: &Permanent) -> (i32, i32) {
    let base = if perm.is_token {
        (perm.token_power.unwrap_or(0), perm.token_toughness.unwrap_or(0))
    } else {
        card_def_in_game(game, &perm.def_name)
            .map(|c| (c.power.unwrap_or(0), c.toughness.unwrap_or(0)))
            .unwrap_or((0, 0))
    };
    // Layer 7b: set base P/T, latest timestamp wins.
    let mut set_base: Option<(u64, i32, i32)> = None;
    for eff in &game.continuous {
        if let ContinuousEffect::SetBasePt { target, power, toughness, timestamp, .. } = eff {
            if *target == perm.id {
                if set_base.map(|(ts, _, _)| *timestamp > ts).unwrap_or(true) {
                    set_base = Some((*timestamp, *power, *toughness));
                }
            }
        }
    }
    let (mut power, mut toughness) = match set_base {
        Some((_, p, t)) => (p, t),
        None => base,
    };
    // Layer 7c: modifiers (pumps and static anthems).
    for eff in &game.continuous {
        if let ContinuousEffect::Pump { target, power: p, toughness: t, .. } = eff {
            if *target == perm.id {
                power += p;
                toughness += t;
            }
        }
    }
    for source in &game.battlefield {
        let def = match card_def_in_game(game, &source.def_name) {
            Some(d) => d,
            None => continue,
        };
        for ab in &def.abilities {
            if let Ability::Anthem { power: p, toughness: t, other_only, controller_only, .. } = ab {
                if *controller_only && source.controller != perm.controller {
                    continue;
                }
                if *other_only && source.id == perm.id {
                    continue;
                }
                if perm.is_token || card_def_in_game(game, &perm.def_name).map(|d| d.is_creature()).unwrap_or(true) {
                    power += p;
                    toughness += t;
                }
            }
        }
    }
    // Layer 7d: counters.
    if let Some(n) = perm.counters.get("+1/+1") {
        power += n;
        toughness += n;
    }
    if let Some(n) = perm.counters.get("-1/-1") {
        power -= n;
        toughness -= n;
    }
    (power, toughness)
}

/// Step-by-step trace of the layer application (for UI/tests).
pub fn layers_trace(game: &Game, perm_id: u64) -> Result<Value> {
    let perm = game
        .battlefield
        .iter()
        .find(|p| p.id == perm_id)
        .ok_or_else(|| anyhow!("not_found: permanent {perm_id} is not on the battlefield"))?;
    let def = card_def_in_game(game, &perm.def_name);
    let base = if perm.is_token {
        (perm.token_power.unwrap_or(0), perm.token_toughness.unwrap_or(0))
    } else {
        def.as_ref().map(|c| (c.power.unwrap_or(0), c.toughness.unwrap_or(0))).unwrap_or((0, 0))
    };
    let mut set_base: Option<(u64, i32, i32)> = None;
    for eff in &game.continuous {
        if let ContinuousEffect::SetBasePt { target, power, toughness, timestamp, .. } = eff {
            if *target == perm.id && set_base.map(|(ts, _, _)| *timestamp > ts).unwrap_or(true) {
                set_base = Some((*timestamp, *power, *toughness));
            }
        }
    }
    let _after_7b = set_base.map(|(_, p, t)| (p, t)).unwrap_or(base);
    let mut pump_sum = (0i32, 0i32);
    for eff in &game.continuous {
        if let ContinuousEffect::Pump { target, power, toughness, .. } = eff {
            if *target == perm.id {
                pump_sum.0 += power;
                pump_sum.1 += toughness;
            }
        }
    }
    let mut anthem_sum = (0i32, 0i32);
    for source in &game.battlefield {
        if let Some(d) = card_def_in_game(game, &source.def_name) {
            for ab in &d.abilities {
                if let Ability::Anthem { power, toughness, other_only, controller_only, .. } = ab {
                    if *controller_only && source.controller != perm.controller {
                        continue;
                    }
                    if *other_only && source.id == perm.id {
                        continue;
                    }
                    anthem_sum.0 += power;
                    anthem_sum.1 += toughness;
                }
            }
        }
    }
    let counters = (
        *perm.counters.get("+1/+1").unwrap_or(&0) - *perm.counters.get("-1/-1").unwrap_or(&0),
        *perm.counters.get("+1/+1").unwrap_or(&0) - *perm.counters.get("-1/-1").unwrap_or(&0),
    );
    let (final_p, final_t) = modified_pt(game, perm);
    Ok(json!({
        "permanent": perm.id,
        "name": perm.def_name,
        "layer_7a_base": {"power": base.0, "toughness": base.1},
        "layer_7b_set_base": set_base.map(|(_, p, t)| json!({"power": p, "toughness": t})),
        "layer_7c_pump": {"power": pump_sum.0, "toughness": pump_sum.1},
        "layer_7c_anthem": {"power": anthem_sum.0, "toughness": anthem_sum.1},
        "layer_7d_counters": {"power": counters.0, "toughness": counters.1},
        "final": {"power": final_p, "toughness": final_t},
    }))
}

// ---------------------------------------------------------------------------
// Trigger helpers
// ---------------------------------------------------------------------------

fn ability_defs_in_game(game: &Game, perm: &Permanent) -> Vec<Ability> {
    card_def_in_game(game, &perm.def_name)
        .map(|c| c.abilities)
        .unwrap_or_default()
}

fn queue_trigger(game: &mut Game, controller: usize, source: &str, text: &str, effect: Effect) {
    let id = game.next_stack_id;
    game.next_stack_id += 1;
    game.pending_triggers.push(PendingTrigger {
        id,
        controller,
        source: source.to_string(),
        text: text.to_string(),
        effect,
    });
}

fn collect_trigger_event(game: &mut Game, event: TriggerEvent) {
    let mut found = Vec::new();
    for perm in &game.battlefield {
        for ab in ability_defs_in_game(game, perm) {
            if let Ability::Triggered { event: ev, effect, text } = ab {
                if ev == event {
                    // Upkeep triggers only fire for the active player's controller.
                    if event == TriggerEvent::Upkeep && perm.controller != game.active {
                        continue;
                    }
                    found.push((perm.controller, perm.def_name.clone(), text, effect));
                }
            }
        }
    }
    for (controller, source, text, effect) in found {
        queue_trigger(game, controller, &source, &text, effect);
    }
}

// ---------------------------------------------------------------------------
// Replacement effects
// ---------------------------------------------------------------------------

fn controller_has_replacement(game: &Game, player: usize, want_double: bool) -> Option<u64> {
    for perm in &game.battlefield {
        if perm.controller != player {
            continue;
        }
        for ab in ability_defs_in_game(game, perm) {
            if let Ability::Replacement { effect, .. } = ab {
                match (effect, want_double) {
                    (ReplacementEffect::DoubleDamage { controller_only: true }, true) => return Some(perm.id),
                    (ReplacementEffect::PreventOne { controller_only: true }, false) => return Some(perm.id),
                    _ => {}
                }
            }
        }
    }
    None
}

/// Apply damage through the replacement order preference (double / prevent),
/// returning the final damage dealt.
pub fn apply_damage(
    game: &mut Game,
    source_perm: Option<u64>,
    target: Target,
    amount: u32,
) -> u32 {
    let source_controller = source_perm.and_then(|id| game.battlefield.iter().find(|p| p.id == id).map(|p| p.controller));
    apply_damage_from(game, source_perm, source_controller, target, amount)
}

/// Damage with an explicit source controller (spells and triggers have no
/// source permanent but their controller still owns replacement effects).
pub fn apply_damage_from(
    game: &mut Game,
    source_perm: Option<u64>,
    source_controller: Option<usize>,
    target: Target,
    amount: u32,
) -> u32 {
    let target_controller = match &target {
        Target::Permanent { id } => game.battlefield.iter().find(|p| p.id == *id).map(|p| p.controller),
        Target::Player { player } => Some(*player),
        Target::Spell { .. } => None,
    };
    let double_available = source_controller
        .map(|c| controller_has_replacement(game, c, true).is_some())
        .unwrap_or(false);
    let prevent_available = match &target {
        Target::Permanent { .. } => target_controller
            .map(|c| controller_has_replacement(game, c, false).is_some())
            .unwrap_or(false),
        _ => false,
    };
    let mut dmg = amount;
    for effect_name in game.replacement_order.clone() {
        match effect_name.as_str() {
            "double" if double_available => {
                let before = dmg;
                dmg *= 2;
                game.replacements_applied.push(format!("double damage ({before} -> {dmg})"));
            }
            "prevent" if prevent_available => {
                let before = dmg;
                dmg = dmg.saturating_sub(1);
                game.replacements_applied.push(format!("prevent 1 ({before} -> {dmg})"));
            }
            _ => {}
        }
    }
    match target {
        Target::Player { player } => {
            if let Some(p) = game.players.get_mut(player) {
                p.life -= dmg as i32;
            }
            if let Some(src) = source_perm {
                if game
                    .battlefield
                    .iter()
                    .find(|p| p.id == src)
                    .map(|p| card_def_in_game(game, &p.def_name).map(|d| d.has_keyword(Keyword::Lifelink)).unwrap_or(false))
                    .unwrap_or(false)
                    && dmg > 0
                {
                    let ctrl = game.battlefield.iter().find(|p| p.id == src).map(|p| p.controller);
                    if let Some(c) = ctrl {
                        game.players[c].life += dmg as i32;
                    }
                }
            }
        }
        Target::Permanent { id } => {
            let deathtouch = source_perm
                .and_then(|src| game.battlefield.iter().find(|p| p.id == src))
                .map(|p| card_def_in_game(game, &p.def_name).map(|d| d.has_keyword(Keyword::Deathtouch)).unwrap_or(false))
                .unwrap_or(false);
            let lifelink = source_perm
                .and_then(|src| game.battlefield.iter().find(|p| p.id == src))
                .map(|p| card_def_in_game(game, &p.def_name).map(|d| d.has_keyword(Keyword::Lifelink)).unwrap_or(false))
                .unwrap_or(false);
            let mut lethal = false;
            let mut controller = None;
            if let Some(idx) = game.battlefield.iter().position(|p| p.id == id) {
                let (_, toughness) = modified_pt(game, &game.battlefield[idx]);
                let perm = &mut game.battlefield[idx];
                perm.damage += dmg;
                controller = Some(perm.controller);
                lethal = perm.damage >= toughness.max(0) as u32 || (deathtouch && dmg > 0);
            }
            if lifelink && dmg > 0 {
                if let Some(c) = source_controller {
                    game.players[c].life += dmg as i32;
                }
            }
            if lethal {
                destroy_permanent(game, id, "lethal damage");
            }
            let _ = controller;
        }
        Target::Spell { .. } => {}
    }
    dmg
}

pub fn destroy_permanent(game: &mut Game, id: u64, reason: &str) {
    let Some(pos) = game.battlefield.iter().position(|p| p.id == id) else {
        return;
    };
    let perm = game.battlefield.remove(pos);
    let name = perm.def_name.clone();
    game.log.push(LogEntry {
        turn: game.turn,
        phase: game.phase.name().into(),
        text: format!("{name} goes to the graveyard ({reason})"),
    });
    // Dies triggers
    if let Some(def) = card_def_in_game(game, &name) {
        if !perm.is_token {
            for ab in &def.abilities {
                if let Ability::Triggered { event: TriggerEvent::Dies, effect, text } = ab {
                    queue_trigger(game, perm.controller, &name, text, effect.clone());
                }
            }
        }
    }
    if !perm.is_token {
        if let Some(card) = game.cards.get(&id) {
            let owner = card.owner;
            game.players[owner].graveyard.push(id);
        }
    }
}

// ---------------------------------------------------------------------------
// Combat damage
// ---------------------------------------------------------------------------

fn has_kw(game: &Game, perm: &Permanent, kw: Keyword) -> bool {
    card_def_in_game(game, &perm.def_name)
        .map(|d| d.has_keyword(kw))
        .unwrap_or(false)
}

fn resolve_combat_damage(game: &mut Game) {
    let any_first = game
        .attackers
        .iter()
        .chain(game.blockers.iter().map(|b| &b.blocker))
        .filter_map(|id| game.battlefield.iter().find(|p| p.id == *id))
        .any(|p| has_kw(game, p, Keyword::FirstStrike) || has_kw(game, p, Keyword::DoubleStrike));
    let step = game.damage_step;
    if step == 0 && any_first {
        // First-strike step: only first/double strike creatures deal damage.
        deal_combat_damage(game, true);
        game.damage_step = 1;
    } else {
        deal_combat_damage(game, false);
        game.damage_step = 2;
        game.damage_resolved = true;
    }
}

fn creature_strikes_now(game: &Game, id: u64, first_strike_only: bool) -> bool {
    let Some(p) = game.battlefield.iter().find(|p| p.id == id) else {
        return false;
    };
    let def = card_def_in_game(game, &p.def_name);
    let has = |kw| def.as_ref().map(|d| d.has_keyword(kw)).unwrap_or(false);
    let fs = has(Keyword::FirstStrike);
    let ds = has(Keyword::DoubleStrike);
    if first_strike_only {
        fs || ds
    } else {
        !fs || ds
    }
}

#[derive(Clone, Copy)]
struct CombatSnap {
    power: i32,
    toughness: i32,
    damage: u32,
    deathtouch: bool,
    trample: bool,
    controller: usize,
}

fn combat_snap(game: &Game, id: u64) -> Option<CombatSnap> {
    let p = game.battlefield.iter().find(|p| p.id == id)?;
    let def = card_def_in_game(game, &p.def_name);
    let has = |kw| def.as_ref().map(|d| d.has_keyword(kw)).unwrap_or(false);
    let (power, toughness) = modified_pt(game, p);
    Some(CombatSnap {
        power,
        toughness,
        damage: p.damage,
        deathtouch: has(Keyword::Deathtouch),
        trample: has(Keyword::Trample),
        controller: p.controller,
    })
}

fn deal_combat_damage(game: &mut Game, first_strike_only: bool) {
    let attackers = game.attackers.clone();
    let blocks = game.blockers.clone();
    let mut pending: Vec<(Option<u64>, Target, u32)> = Vec::new();

    for aid in &attackers {
        let Some(a) = combat_snap(game, *aid) else { continue };
        if !creature_strikes_now(game, *aid, first_strike_only) || a.power <= 0 {
            continue;
        }
        let mut remaining = a.power as u32;
        let att_blocks: Vec<u64> = blocks.iter().filter(|b| b.attacker == *aid).map(|b| b.blocker).collect();
        if att_blocks.is_empty() {
            let defender = (a.controller + 1) % game.players.len();
            pending.push((Some(*aid), Target::Player { player: defender }, remaining));
            continue;
        }
        for bid in att_blocks {
            if remaining == 0 {
                break;
            }
            let Some(b) = combat_snap(game, bid) else { continue };
            let lethal_needed = if a.deathtouch {
                1
            } else {
                (b.toughness.max(0) as u32).saturating_sub(b.damage).max(1)
            };
            let assign = remaining.min(lethal_needed);
            if assign > 0 {
                pending.push((Some(*aid), Target::Permanent { id: bid }, assign));
                remaining -= assign;
            }
        }
        if a.trample && remaining > 0 {
            let defender = (a.controller + 1) % game.players.len();
            pending.push((Some(*aid), Target::Player { player: defender }, remaining));
        }
    }

    // Blockers deal damage to the attackers they blocked, simultaneously.
    for blk in &blocks {
        if !creature_strikes_now(game, blk.blocker, first_strike_only) {
            continue;
        }
        let Some(b) = combat_snap(game, blk.blocker) else { continue };
        if b.power <= 0 {
            continue;
        }
        if combat_snap(game, blk.attacker).is_some() {
            pending.push((Some(blk.blocker), Target::Permanent { id: blk.attacker }, b.power as u32));
        }
    }

    for (source, target, amount) in pending {
        apply_damage(game, source, target, amount);
    }
}

// ---------------------------------------------------------------------------
// Effects
// ---------------------------------------------------------------------------

fn damage_amount(effect: &Effect, x: Option<u32>) -> Option<u32> {
    match effect {
        Effect::Damage { amount, .. } => Some(match amount {
            DamageAmount::Fixed(n) => *n,
            DamageAmount::X => x.unwrap_or(0),
        }),
        _ => None,
    }
}

fn validate_target(game: &Game, spec: &TargetSpec, target: &Target, caster: usize) -> Result<()> {
    match (spec, target) {
        (TargetSpec::AnyTarget, Target::Player { player }) => {
            if *player >= game.players.len() {
                bail!("bad_target: player {player} does not exist");
            }
            Ok(())
        }
        (TargetSpec::AnyTarget, Target::Permanent { id }) | (TargetSpec::TargetCreature, Target::Permanent { id }) => {
            let perm = game
                .battlefield
                .iter()
                .find(|p| p.id == *id)
                .ok_or_else(|| anyhow!("bad_target: permanent {id} is not on the battlefield"))?;
            let is_creature = perm.is_token
                || card_def_in_game(game, &perm.def_name)
                    .map(|d| d.is_creature())
                    .unwrap_or(false);
            if !is_creature {
                bail!("bad_target: permanent {id} ({}) is not a creature", perm.def_name);
            }
            if matches!(spec, TargetSpec::TargetCreature)
                && card_def_in_game(game, &perm.def_name)
                    .map(|d| d.has_keyword(Keyword::Hexproof))
                    .unwrap_or(false)
                && perm.controller != caster
            {
                bail!("bad_target: permanent {id} has hexproof");
            }
            Ok(())
        }
        (TargetSpec::TargetSpell, Target::Spell { id }) => {
            if game.stack.iter().any(|s| matches!(s, StackItem::Spell { id: sid, .. } if sid == id || matches!(s, StackItem::Spell { id: sid, .. } if *sid == *id))) {
                Ok(())
            } else if game.stack.iter().any(|s| match s {
                StackItem::Spell { id: sid, .. } => sid == id,
                StackItem::Triggered { id: sid, .. } => sid == id,
                StackItem::Activated { id: sid, .. } => sid == id,
            }) {
                Ok(())
            } else {
                bail!("bad_target: spell {id} is not on the stack");
            }
        }
        (spec, t) => bail!("bad_target: {} is not a legal {} target", serde_json::to_string(t).unwrap_or_default(), spec.label()),
    }
}

fn required_target_specs(def: &CardDef, mode: Option<usize>) -> Vec<TargetSpec> {
    let mut out = Vec::new();
    let effects: Vec<Effect> = if let Some(m) = mode {
        def.modes.get(m).map(|mm| mm.effects.clone()).unwrap_or_default()
    } else if !def.modes.is_empty() {
        Vec::new()
    } else {
        def.spell_effects.clone()
    };
    for e in effects {
        match e {
            Effect::Damage { target, .. } => out.push(target),
            Effect::Pump { target, .. } => out.push(target),
            Effect::SetBasePt { target, .. } => out.push(target),
            Effect::Destroy { target } => out.push(target),
            Effect::AddCounters { target, .. } => out.push(target),
            _ => {}
        }
    }
    out
}

fn resolve_effect_with_targets(
    game: &mut Game,
    controller: usize,
    effect: &Effect,
    targets: &[Target],
    x: Option<u32>,
    source_perm: Option<u64>,
) -> Result<()> {
    match effect {
        Effect::Damage { .. } => {
            let amount = damage_amount(effect, x).unwrap_or(0);
            let target = targets
                .first()
                .cloned()
                .ok_or_else(|| anyhow!("bad_target: damage effect needs a target"))?;
            // Source permanent for lifelink/replacements: a permanent spell or activated ability.
            let final_dmg = apply_damage_from(game, source_perm, Some(controller), target.clone(), amount);
            game.log.push(LogEntry {
                turn: game.turn,
                phase: game.phase.name().into(),
                text: format!("Deals {final_dmg} damage to {}", describe_target(game, &target)),
            });
        }
        Effect::GainLife { amount, .. } => {
            game.players[controller].life += *amount as i32;
            game.log.push(LogEntry {
                turn: game.turn,
                phase: game.phase.name().into(),
                text: format!("{} gains {amount} life", game.players[controller].name),
            });
        }
        Effect::Draw { count, .. } => draw_cards(game, controller, *count),
        Effect::Pump { power, toughness, .. } => {
            let target = targets
                .first()
                .cloned()
                .ok_or_else(|| anyhow!("bad_target: pump effect needs a target"))?;
            if let Target::Permanent { id } = target {
                let ts = game.timestamp;
                game.timestamp += 1;
                game.continuous.push(ContinuousEffect::Pump {
                    source: source_perm,
                    target: id,
                    power: *power,
                    toughness: *toughness,
                    until_end_of_turn: true,
                    timestamp: ts,
                });
                let (p, t) = modified_pt(
                    game,
                    game.battlefield.iter().find(|p| p.id == id).unwrap(),
                );
                game.log.push(LogEntry {
                    turn: game.turn,
                    phase: game.phase.name().into(),
                    text: format!("Target creature gets {power:+}/{toughness:+} until end of turn (now {p}/{t})"),
                });
            }
        }
        Effect::SetBasePt { power, toughness, .. } => {
            let target = targets
                .first()
                .cloned()
                .ok_or_else(|| anyhow!("bad_target: set-base effect needs a target"))?;
            if let Target::Permanent { id } = target {
                let ts = game.timestamp;
                game.timestamp += 1;
                game.continuous.push(ContinuousEffect::SetBasePt {
                    source: source_perm,
                    target: id,
                    power: *power,
                    toughness: *toughness,
                    until_end_of_turn: true,
                    timestamp: ts,
                });
            }
        }
        Effect::Destroy { .. } => {
            let target = targets
                .first()
                .cloned()
                .ok_or_else(|| anyhow!("bad_target: destroy effect needs a target"))?;
            if let Target::Permanent { id } = target {
                destroy_permanent(game, id, "destroy effect");
            }
        }
        Effect::DestroyAllCreatures => {
            let ids: Vec<u64> = game
                .battlefield
                .iter()
                .filter(|p| {
                    p.is_token
                        || card_def_in_game(game, &p.def_name)
                            .map(|d| d.is_creature())
                            .unwrap_or(false)
                })
                .map(|p| p.id)
                .collect();
            for id in ids {
                destroy_permanent(game, id, "destroy all creatures");
            }
        }
        Effect::CounterSpell => {
            let target = targets
                .first()
                .cloned()
                .ok_or_else(|| anyhow!("bad_target: counterspell needs a target spell"))?;
            if let Target::Spell { id } = target {
                let Some(pos) = game.stack.iter().position(|s| match s {
                    StackItem::Spell { id: sid, .. } => *sid == id,
                    StackItem::Triggered { id: sid, .. } => *sid == id,
                    StackItem::Activated { id: sid, .. } => *sid == id,
                }) else {
                    bail!("bad_target: spell {id} is not on the stack");
                };
                let item = game.stack.remove(pos);
                let name = match &item {
                    StackItem::Spell { name, controller, .. } => {
                        let owner = game.cards.get(&item_card_id(&item)).map(|c| c.owner).unwrap_or(*controller);
                        game.players[owner].graveyard.push(item_card_id(&item));
                        name.clone()
                    }
                    StackItem::Triggered { name, .. } => name.clone(),
                    StackItem::Activated { name, .. } => name.clone(),
                };
                game.log.push(LogEntry {
                    turn: game.turn,
                    phase: game.phase.name().into(),
                    text: format!("{name} is countered"),
                });
            }
        }
        Effect::CreateToken { power, toughness, colors, subtype } => {
            let id = add_token(game, controller, *power, *toughness, colors, subtype);
            game.log.push(LogEntry {
                turn: game.turn,
                phase: game.phase.name().into(),
                text: format!("Creates a {power}/{toughness} {subtype} token (#{id})"),
            });
        }
        Effect::AddCounters { count, .. } => {
            // Ask the Counters decision panel before applying.
            if game.pending_decision.is_none() {
                game.pending_decision = Some(DecisionPanel {
                    kind: DecisionKind::Counters,
                    prompt: format!("Choose the counter type for {} counter(s)", count),
                    options: vec!["+1/+1".to_string(), "-1/-1".to_string()],
                    min: 1,
                    max: 1,
                });
                game.pending_effect = Some(PendingEffect {
                    controller,
                    effect: effect.clone(),
                    targets: targets.to_vec(),
                    source_perm,
                });
                return Ok(());
            }
        }
        Effect::ChooseCardName => {
            if game.pending_decision.is_none() {
                let mut options: Vec<String> = Vec::new();
                for name in ["Bear Cub", "Bolt of Lightning", "Forge Mountain", "Spark", "Watchful Owl"] {
                    options.push(name.to_string());
                }
                game.pending_decision = Some(DecisionPanel {
                    kind: DecisionKind::CardNames,
                    prompt: "Choose a card name".into(),
                    options,
                    min: 1,
                    max: 1,
                });
                game.pending_effect = Some(PendingEffect {
                    controller,
                    effect: effect.clone(),
                    targets: targets.to_vec(),
                    source_perm,
                });
                return Ok(());
            }
        }
        Effect::ChooseObject => {
            if game.pending_decision.is_none() {
                let options: Vec<String> = game
                    .battlefield
                    .iter()
                    .map(|p| format!("{} (#{})", p.def_name, p.id))
                    .collect();
                if options.is_empty() {
                    game.log.push(LogEntry {
                        turn: game.turn,
                        phase: game.phase.name().into(),
                        text: "Choose an object: no permanents on the battlefield".into(),
                    });
                } else {
                    game.pending_decision = Some(DecisionPanel {
                        kind: DecisionKind::Objects,
                        prompt: "Choose a permanent".into(),
                        options,
                        min: 1,
                        max: 1,
                    });
                    game.pending_effect = Some(PendingEffect {
                        controller,
                        effect: effect.clone(),
                        targets: targets.to_vec(),
                        source_perm,
                    });
                    return Ok(());
                }
            }
        }
    }
    Ok(())
}

fn item_card_id(item: &StackItem) -> u64 {
    match item {
        StackItem::Spell { card_id, .. } => *card_id,
        _ => 0,
    }
}

fn describe_target(game: &Game, t: &Target) -> String {
    match t {
        Target::Player { player } => game
            .players
            .get(*player)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| format!("player {player}")),
        Target::Permanent { id } => game
            .battlefield
            .iter()
            .find(|p| p.id == *id)
            .map(|p| p.def_name.clone())
            .unwrap_or_else(|| format!("permanent {id}")),
        Target::Spell { id } => format!("spell #{id}"),
    }
}

fn draw_cards(game: &mut Game, player: usize, count: u32) {
    for _ in 0..count {
        let Some(id) = game.players[player].library.pop() else {
            // Empty library: deterministic loss.
            game.players[player].lost = true;
            game.game_over = Some(GameOver {
                loser: player,
                winner: (player + 1) % game.players.len(),
                reason: "library empty".into(),
            });
            return;
        };
        game.players[player].hand.push(id);
    }
}

// ---------------------------------------------------------------------------
// Cost payment + mana planning
// ---------------------------------------------------------------------------

fn mana_sources(game: &Game, player: usize) -> Vec<(u64, Vec<String>)> {
    game.battlefield
        .iter()
        .filter(|p| p.controller == player && !p.tapped)
        .filter_map(|p| {
            let def = card_def_in_game(game, &p.def_name)?;
            let mut produces = Vec::new();
            for ab in def.abilities {
                if let Ability::ManaAbility { cost, produces: prod, .. } = ab {
                    if cost.tap && cost.mana.is_empty() && cost.life == 0 {
                        produces.extend(prod);
                    }
                }
            }
            if produces.is_empty() {
                None
            } else {
                Some((p.id, produces))
            }
        })
        .collect()
}

/// Plan which untapped mana sources to use for `cost_text` with the given
/// require/exclude/prefer preference (Phyrexian symbols pay life first by default).
pub fn plan_mana(
    game: &Game,
    player: usize,
    cost_text: &str,
    x: Option<u32>,
    req: &ManaPlanReq,
) -> Result<ManaPlan> {
    let parsed = ManaCost::parse(cost_text)?;
    let mut symbols = Vec::new();
    for s in &parsed.symbols {
        match s {
            ManaSymbol::X => symbols.push(ManaSymbol::Generic(x.unwrap_or(0))),
            other => symbols.push(other.clone()),
        }
    }
    let mv = parsed.mana_value() + if parsed.has_x() { x.unwrap_or(0) } else { 0 };
    let sources = mana_sources(game, player);
    let mut used: Vec<u64> = Vec::new();
    let mut taps: Vec<ManaTap> = Vec::new();
    let mut life_payment = 0u32;
    let mut phyrexian_life = 0u32;
    let mut shortfall = String::new();

    let pick = |sources: &[(u64, Vec<String>)], used: &mut Vec<u64>, color: &str, exclude: &[String], prefer: &[String]| -> Option<u64> {
        let mut candidates: Vec<&(u64, Vec<String>)> = sources
            .iter()
            .filter(|(id, prod)| !used.contains(id) && prod.iter().any(|c| c.eq_ignore_ascii_case(color)))
            .collect();
        // Prefer ordering: sources that produce preferred colours that are NOT the excluded ones.
        candidates.sort_by_key(|(_, prod)| {
            let pref_idx = prefer
                .iter()
                .position(|p| prod.iter().any(|c| c.eq_ignore_ascii_case(p)))
                .map(|i| i as i32)
                .unwrap_or(999);
            let excluded = if exclude.iter().any(|e| e.eq_ignore_ascii_case(color)) { 1 } else { 0 };
            (excluded, pref_idx)
        });
        candidates.first().map(|(id, _)| *id)
    };

    // 1. Coloured and phyrexian symbols.
    for sym in &symbols {
        match sym {
            ManaSymbol::White | ManaSymbol::Blue | ManaSymbol::Black | ManaSymbol::Red | ManaSymbol::Green | ManaSymbol::Colorless => {
                let color = sym.color_letter().unwrap();
                match pick(&sources, &mut used, color, &req.exclude, &req.prefer) {
                    Some(id) => {
                        used.push(id);
                        taps.push(ManaTap { permanent: id, color: color.to_string() });
                    }
                    None => {
                        shortfall = format!("cannot pay {{{color}}}");
                    }
                }
            }
            ManaSymbol::Phyrexian(color) => {
                if req.pay_life {
                    life_payment += 2;
                    phyrexian_life += 1;
                } else {
                    match pick(&sources, &mut used, color, &req.exclude, &req.prefer) {
                        Some(id) => {
                            used.push(id);
                            taps.push(ManaTap { permanent: id, color: color.clone() });
                        }
                        None => shortfall = format!("cannot pay phyrexian {{{color}/P}}"),
                    }
                }
            }
            ManaSymbol::Generic(_) | ManaSymbol::X => {}
        }
    }

    // 2. Generic symbols: use prefer order across colours, skipping excluded colours.
    let generic: u32 = symbols
        .iter()
        .filter_map(|s| match s {
            ManaSymbol::Generic(n) => Some(*n),
            _ => None,
        })
        .sum();
    let mut order: Vec<String> = req.prefer.clone();
    for c in ["C", "R", "G", "W", "U", "B"] {
        if !order.iter().any(|o| o.eq_ignore_ascii_case(c)) {
            order.push(c.to_string());
        }
    }
    let mut paid = 0u32;
    while paid < generic {
        let mut chosen: Option<(u64, String)> = None;
        for color in &order {
            let excluded_color = req.exclude.iter().any(|e| e.eq_ignore_ascii_case(color));
            if excluded_color {
                continue;
            }
            if let Some(id) = pick(&sources, &mut used, color, &req.exclude, &req.prefer) {
                chosen = Some((id, color.clone()));
                break;
            }
        }
        // Fallback: any remaining source not producing an excluded colour.
        if chosen.is_none() {
            for (id, prod) in &sources {
                if used.contains(id) {
                    continue;
                }
                let color = prod.first().cloned().unwrap_or_else(|| "C".into());
                if req.exclude.iter().any(|e| e.eq_ignore_ascii_case(&color)) {
                    continue;
                }
                chosen = Some((*id, color));
                break;
            }
        }
        match chosen {
            Some((id, color)) => {
                used.push(id);
                taps.push(ManaTap { permanent: id, color });
                paid += 1;
            }
            None => {
                shortfall = format!("need {generic} generic mana, could only plan {paid}");
                break;
            }
        }
    }

    // 3. Required colours must be used (at least one source of that colour tapped).
    for color in &req.require {
        let already = taps.iter().any(|t| t.color.eq_ignore_ascii_case(color));
        if already {
            continue;
        }
        match pick(&sources, &mut used, color, &[], &req.prefer) {
            Some(id) => {
                used.push(id);
                taps.push(ManaTap { permanent: id, color: color.clone() });
            }
            None => {
                shortfall = format!("required colour {color} has no untapped source");
            }
        }
    }

    let ok = shortfall.is_empty();
    Ok(ManaPlan {
        ok,
        taps,
        life_payment,
        phyrexian_paid_with_life: phyrexian_life,
        mana_value: mv,
        shortfall: if ok { None } else { Some(shortfall) },
        replan: !ok,
    })
}

pub fn execute_mana_plan(game: &mut Game, player: usize, plan: &ManaPlan) -> Result<()> {
    let snapshot = ManaSnapshot {
        tapped: game
            .battlefield
            .iter()
            .filter(|p| p.tapped)
            .map(|p| p.id)
            .collect(),
        pools: game.players.iter().map(|p| p.pool.clone()).collect(),
        life: game.players.iter().map(|p| p.life).collect(),
    };
    game.mana_snapshot = Some(snapshot);
    for tap in &plan.taps {
        let Some(pos) = game.battlefield.iter().position(|p| p.id == tap.permanent) else {
            bail!("bad_plan: source {} not on battlefield", tap.permanent);
        };
        if game.battlefield[pos].controller != player {
            bail!("bad_plan: source {} is not controlled by player", tap.permanent);
        }
        if game.battlefield[pos].tapped {
            bail!("bad_plan: source {} is already tapped", tap.permanent);
        }
        let def = card_def_in_game(game, &game.battlefield[pos].def_name)
            .ok_or_else(|| anyhow!("bad_plan: source has no definition"))?;
        let mut can_produce = false;
        for ab in &def.abilities {
            if let Ability::ManaAbility { cost, produces, .. } = ab {
                if cost.tap
                    && cost.mana.is_empty()
                    && cost.life == 0
                    && produces.iter().any(|c| c.eq_ignore_ascii_case(&tap.color))
                {
                    can_produce = true;
                }
            }
        }
        if !can_produce {
            bail!("bad_plan: source {} cannot produce {}", tap.permanent, tap.color);
        }
        game.battlefield[pos].tapped = true;
        game.players[player].pool.add(&tap.color);
    }
    if plan.life_payment > 0 {
        game.players[player].life -= plan.life_payment as i32;
    }
    game.log.push(LogEntry {
        turn: game.turn,
        phase: game.phase.name().into(),
        text: format!(
            "Mana plan: tapped {} source(s), generated {}, paid {} life",
            plan.taps.len(),
            plan.taps.iter().map(|t| t.color.clone()).collect::<Vec<_>>().join(""),
            plan.life_payment
        ),
    });
    Ok(())
}

pub fn undo_mana_taps(game: &mut Game) -> Result<()> {
    let snap = game
        .mana_snapshot
        .take()
        .ok_or_else(|| anyhow!("bad_request: no mana plan to undo"))?;
    for perm in &mut game.battlefield {
        if snap.tapped.contains(&perm.id) {
            perm.tapped = true;
        } else if perm.controller < snap.pools.len() {
            // Only untap permanents that were untapped in the snapshot.
        }
    }
    // Untap sources that were tapped *after* the snapshot: compare by restoring flags.
    for perm in &mut game.battlefield {
        perm.tapped = snap.tapped.contains(&perm.id);
    }
    for (i, pool) in snap.pools.iter().enumerate() {
        if let Some(p) = game.players.get_mut(i) {
            p.pool = pool.clone();
        }
    }
    for (i, life) in snap.life.iter().enumerate() {
        if let Some(p) = game.players.get_mut(i) {
            p.life = *life;
        }
    }
    game.log.push(LogEntry {
        turn: game.turn,
        phase: game.phase.name().into(),
        text: "Mana plan undone (taps, pool and life restored)".into(),
    });
    Ok(())
}

/// Pay a mana cost from the current pool (used when casting with pool already filled).
fn pay_from_pool(game: &mut Game, player: usize, symbols: &[ManaSymbol]) -> Result<()> {
    // Coloured + phyrexian first (phyrexian may pay 2 life).
    let mut generic = 0u32;
    let mut colored: Vec<String> = Vec::new();
    for s in symbols {
        match s {
            ManaSymbol::White => colored.push("W".into()),
            ManaSymbol::Blue => colored.push("U".into()),
            ManaSymbol::Black => colored.push("B".into()),
            ManaSymbol::Red => colored.push("R".into()),
            ManaSymbol::Green => colored.push("G".into()),
            ManaSymbol::Colorless => colored.push("C".into()),
            ManaSymbol::Generic(n) => generic += n,
            ManaSymbol::Phyrexian(c) => colored.push(c.clone()),
            ManaSymbol::X => {}
        }
    }
    let pool = &mut game.players[player].pool;
    for c in &colored {
        if !pool.take_color(c) {
            // phyrexian fallback: 2 life
            if pool.total() > 0 && pool.take_generic() {
                // Should not happen for coloured symbols without matching source.
            }
            bail!("bad_cast: mana pool lacks {{{c}}}");
        }
    }
    for _ in 0..generic {
        if !pool.take_generic() {
            bail!("bad_cast: mana pool lacks {generic} generic mana");
        }
    }
    Ok(())
}

fn pay_phyrexian_with_life(game: &mut Game, player: usize, symbols: &[ManaSymbol]) -> u32 {
    let mut life = 0;
    for s in symbols {
        if let ManaSymbol::Phyrexian(c) = s {
            let has_mana = game.players[player].pool.take_color(c);
            if has_mana {
                continue;
            }
            game.players[player].life -= 2;
            life += 2;
        }
    }
    life
}

// ---------------------------------------------------------------------------
// Casting
// ---------------------------------------------------------------------------

fn card_def_by_id(game: &Game, card_id: u64) -> Result<CardDef> {
    let inst = game
        .cards
        .get(&card_id)
        .ok_or_else(|| anyhow!("not_found: card instance {card_id} does not exist"))?;
    card_def_in_game(game, &inst.def_name)
        .ok_or_else(|| anyhow!("not_found: card '{}' has no definition", inst.def_name))
}

fn validate_cast_common(game: &Game, player: usize, card_id: u64) -> Result<CardDef> {
    if game.game_over.is_some() {
        bail!("bad_state: game is over");
    }
    if player >= game.players.len() {
        bail!("bad_request: player {player} does not exist");
    }
    if player != game.priority {
        bail!("bad_state: player {player} does not hold priority (holder: {})", game.priority);
    }
    if !game.players[player].hand.contains(&card_id) {
        bail!("bad_state: card {card_id} is not in player {player}'s hand");
    }
    let def = card_def_by_id(game, card_id)?;
    if def.is_land() {
        bail!("bad_cast: '{0}' is a land — play it with PlayLand", def.name);
    }
    let is_instant = def.types.iter().any(|t| t == "Instant");
    let has_flash = def.has_keyword(Keyword::Flash);
    if !is_instant && !has_flash {
        if player != game.active {
            bail!("bad_state: only the active player may cast '{}' now", def.name);
        }
        if !matches!(game.phase, Phase::PrecombatMain | Phase::PostcombatMain) {
            bail!("bad_state: '{}' can only be cast in a main phase", def.name);
        }
        if !game.stack.is_empty() {
            bail!("bad_state: stack is not empty; cannot cast '{}'", def.name);
        }
    }
    if !game.pending_triggers.is_empty() {
        bail!("bad_state: pending triggers must be ordered first");
    }
    Ok(def)
}

fn finish_cast(game: &mut Game, pending: PendingCast) -> Result<Vec<String>> {
    let player = pending.player;
    let def = card_def_by_id(game, pending.card_id)?;
    // Validate targets for the chosen mode / spell effects.
    let specs = required_target_specs(&def, pending.mode);
    if specs.len() > pending.targets.len() {
        bail!(
            "bad_target: '{}' requires {} target(s) ({}), got {}",
            def.name,
            specs.len(),
            specs.iter().map(|s| s.label()).collect::<Vec<_>>().join(", "),
            pending.targets.len()
        );
    }
    for (spec, target) in specs.iter().zip(pending.targets.iter()) {
        validate_target(game, spec, target, player)?;
    }
    // Pay the cost: either from pool already filled, or run the automatic plan.
    let mut symbols = Vec::new();
    for s in &def.mana_cost.symbols {
        match s {
            ManaSymbol::X => symbols.push(ManaSymbol::Generic(pending.x.unwrap_or(0))),
            other => symbols.push(other.clone()),
        }
    }
    let plan = plan_mana(
        game,
        player,
        &def.mana_cost.render(),
        pending.x,
        &ManaPlanReq { pay_life: pending.pay_life, ..Default::default() },
    )?;
    if !plan.ok {
        bail!(
            "bad_cast: cannot pay cost {} ({})",
            def.mana_cost.render(),
            plan.shortfall.unwrap_or_default()
        );
    }
    execute_mana_plan(game, player, &plan)?;
    let _ = pay_phyrexian_with_life(game, player, &symbols);
    // Consume the coloured/generic pool just generated by the plan.
    pay_from_pool(game, player, &symbols)?;

    // Move hand -> stack.
    let hand_pos = game
        .players[player]
        .hand
        .iter()
        .position(|c| *c == pending.card_id)
        .ok_or_else(|| anyhow!("bad_state: card disappeared from hand"))?;
    game.players[player].hand.remove(hand_pos);
    let stack_id = game.next_stack_id;
    game.next_stack_id += 1;
    game.stack.push(StackItem::Spell {
        id: stack_id,
        card_id: pending.card_id,
        name: def.name.clone(),
        controller: player,
        targets: pending.targets.clone(),
        x: pending.x,
        mode: pending.mode,
        is_permanent: def.is_creature() || def.types.iter().any(|t| t == "Enchantment"),
    });
    game.passes = 0;
    game.priority = game.active;
    let mut events = vec![format!(
        "{} casts {} (#{})",
        game.players[player].name, def.name, stack_id
    )];
    game.log.push(LogEntry {
        turn: game.turn,
        phase: game.phase.name().into(),
        text: events[0].clone(),
    });
    // ETB never happens on cast; it happens on resolution.
    // Resolve immediately if the spell is a pure pool-payment with no responses?
    // No: stack resolution happens when both players pass priority.
    let _ = &mut events;
    Ok(events)
}

fn complete_cast(game: &mut Game, action_targets: &[Target], action_mode: Option<usize>, action_x: Option<u32>, pay_life: Option<bool>, player: usize, card_id: u64) -> Result<Vec<String>> {
    let def = validate_cast_common(game, player, card_id)?;
    let mode = action_mode;
    let x = action_x;
    // Mode choice panel
    if !def.modes.is_empty() && mode.is_none() {
        let labels: Vec<String> = def.modes.iter().map(|m| m.label.clone()).collect();
        game.pending_decision = Some(DecisionPanel {
            kind: DecisionKind::Modes,
            prompt: format!("Choose one mode for {}", def.name),
            options: labels,
            min: 1,
            max: 1,
        });
        game.pending_cast = Some(PendingCast {
            player,
            card_id,
            targets: action_targets.to_vec(),
            mode: None,
            x,
            pay_life: pay_life.unwrap_or(true),
        });
        return Ok(vec![format!("decision: modes for {}", def.name)]);
    }
    if let Some(m) = mode {
        if m >= def.modes.len() {
            bail!("bad_request: mode {m} does not exist on '{}'", def.name);
        }
    }
    // X cost panel
    if def.mana_cost.has_x() && x.is_none() {
        let options: Vec<String> = (0..=10).map(|n| n.to_string()).collect();
        game.pending_decision = Some(DecisionPanel {
            kind: DecisionKind::Number,
            prompt: format!("Choose the value of X for {} (0-10)", def.name),
            options,
            min: 1,
            max: 1,
        });
        game.pending_cast = Some(PendingCast {
            player,
            card_id,
            targets: action_targets.to_vec(),
            mode,
            x: None,
            pay_life: pay_life.unwrap_or(true),
        });
        return Ok(vec![format!("decision: number for {}", def.name)]);
    }
    finish_cast(
        game,
        PendingCast {
            player,
            card_id,
            targets: action_targets.to_vec(),
            mode,
            x,
            pay_life: pay_life.unwrap_or(true),
        },
    )
}

// ---------------------------------------------------------------------------
// Stack resolution + phase engine
// ---------------------------------------------------------------------------

fn resolve_top_of_stack(game: &mut Game) {
    let Some(item) = game.stack.pop() else {
        return;
    };
    match item {
        StackItem::Spell { card_id, name, controller, targets, x, mode, is_permanent, .. } => {
            let def = match card_def_by_id(game, card_id) {
                Ok(d) => d,
                Err(_) => return,
            };
            if is_permanent {
                // Creature/enchantment enters the battlefield.
                let sick = def.is_creature() && !def.has_keyword(Keyword::Haste) && !def.is_land();
                game.battlefield.push(Permanent {
                    id: card_id,
                    def_name: def.name.clone(),
                    controller,
                    owner: controller,
                    tapped: false,
                    summoning_sick: sick,
                    damage: 0,
                    is_token: false,
                    token_power: None,
                    token_toughness: None,
                    token_colors: Vec::new(),
                    token_subtype: String::new(),
                    counters: BTreeMap::new(),
                    entered_turn: game.turn,
                });
                game.log.push(LogEntry {
                    turn: game.turn,
                    phase: game.phase.name().into(),
                    text: format!("{name} enters the battlefield under {}'s control", game.players[controller].name),
                });
                // ETB triggers
                for ab in &def.abilities {
                    if let Ability::Triggered { event: TriggerEvent::Etb, effect, text } = ab {
                        queue_trigger(game, controller, &def.name, text, effect.clone());
                    }
                }
            } else {
                // Instant / sorcery: apply effects then graveyard.
                let effects: Vec<Effect> = if let Some(m) = mode {
                    def.modes.get(m).map(|mm| mm.effects.clone()).unwrap_or_default()
                } else {
                    def.spell_effects.clone()
                };
                let mut slot = 0usize;
                for effect in &effects {
                    let needs_target = matches!(
                        effect,
                        Effect::Damage { .. }
                            | Effect::Pump { .. }
                            | Effect::SetBasePt { .. }
                            | Effect::Destroy { .. }
                            | Effect::AddCounters { .. }
                            | Effect::CounterSpell
                    );
                    let slice: Vec<Target> = if needs_target {
                        let t = targets.get(slot).cloned();
                        slot += 1;
                        t.into_iter().collect()
                    } else {
                        Vec::new()
                    };
                    let e = resolve_effect_with_targets(game, controller, effect, &slice, x, None);
                    if let Err(err) = e {
                        game.log.push(LogEntry {
                            turn: game.turn,
                            phase: game.phase.name().into(),
                            text: format!("{name} fails to resolve: {err:#}"),
                        });
                    }
                }
                game.players[controller].graveyard.push(card_id);
                game.log.push(LogEntry {
                    turn: game.turn,
                    phase: game.phase.name().into(),
                    text: format!("{name} resolves"),
                });
            }
        }
        StackItem::Triggered { controller, name, effect, .. } => {
            if let Err(err) = resolve_effect_with_targets(game, controller, &effect, &[], None, None) {
                game.log.push(LogEntry {
                    turn: game.turn,
                    phase: game.phase.name().into(),
                    text: format!("trigger '{name}' failed: {err:#}"),
                });
            }
        }
        StackItem::Activated { permanent, controller, name, effect, targets, .. } => {
            let still_there = game.battlefield.iter().any(|p| p.id == permanent);
            if still_there {
                if let Err(err) = resolve_effect_with_targets(game, controller, &effect, &targets, None, Some(permanent)) {
                    game.log.push(LogEntry {
                        turn: game.turn,
                        phase: game.phase.name().into(),
                        text: format!("activated ability of {name} failed: {err:#}"),
                    });
                }
            }
        }
    }
    // Check state-based life/game over
    check_game_over(game);
}

fn check_game_over(game: &mut Game) {
    if game.game_over.is_some() {
        return;
    }
    for (i, p) in game.players.iter().enumerate() {
        if p.life <= 0 {
            game.game_over = Some(GameOver {
                loser: i,
                winner: (i + 1) % game.players.len(),
                reason: "life total reached 0".into(),
            });
            return;
        }
    }
}

fn enter_phase(game: &mut Game, phase: Phase) -> bool {
    // returns true when the engine should pause for player input
    game.phase = phase;
    game.passes = 0;
    match phase {
        Phase::Untap => {
            let active = game.active;
            for perm in &mut game.battlefield {
                if perm.controller == active {
                    perm.tapped = false;
                    perm.summoning_sick = false;
                }
            }
            game.players[active].land_played = false;
            game.priority = active;
            false
        }
        Phase::Upkeep => {
            let active = game.active;
            collect_trigger_event(game, TriggerEvent::Upkeep);
            let _ = active;
            if !game.pending_triggers.is_empty() {
                game.priority = game.active;
                true
            } else {
                false
            }
        }
        Phase::Draw => {
            let active = game.active;
            if !(game.turn == 1 && active == 0) {
                draw_cards(game, active, 1);
                game.log.push(LogEntry {
                    turn: game.turn,
                    phase: "draw".into(),
                    text: format!("{} draws a card", game.players[active].name),
                });
            }
            game.priority = active;
            false
        }
        Phase::PrecombatMain => {
            game.priority = game.active;
            true
        }
        Phase::BeginCombat => {
            game.priority = game.active;
            true
        }
        Phase::DeclareAttackers => {
            game.attackers.clear();
            game.blockers.clear();
            game.attackers_declared = false;
            game.blockers_declared = false;
            game.damage_step = 0;
            game.damage_resolved = false;
            game.priority = game.active;
            true
        }
        Phase::DeclareBlockers => {
            game.priority = (game.active + 1) % game.players.len();
            true
        }
        Phase::CombatDamage => {
            if !game.attackers.is_empty() {
                resolve_combat_damage(game);
            } else {
                game.damage_resolved = true;
            }
            game.priority = game.active;
            true
        }
        Phase::EndCombat => {
            game.attackers.clear();
            game.blockers.clear();
            game.priority = game.active;
            true
        }
        Phase::PostcombatMain => {
            game.priority = game.active;
            true
        }
        Phase::EndStep => {
            game.priority = game.active;
            true
        }
        Phase::Cleanup => {
            let turn = game.turn;
            game.continuous.retain(|eff| match eff {
                ContinuousEffect::Pump { until_end_of_turn, .. } => !*until_end_of_turn,
                ContinuousEffect::SetBasePt { until_end_of_turn, .. } => !*until_end_of_turn,
            });
            for perm in &mut game.battlefield {
                perm.damage = 0;
            }
            game.turn = turn + 1;
            game.active = (game.active + 1) % game.players.len();
            game.priority = game.active;
            game.log.push(LogEntry {
                turn: game.turn,
                phase: "untap".into(),
                text: format!("Turn {} begins ({})", game.turn, game.players[game.active].name),
            });
            // Enter next turn's Untap and continue automatically.
            enter_phase(game, Phase::Untap);
            false
        }
    }
}

fn advance_phase(game: &mut Game) {
    let mut next = game.phase.next();
    loop {
        let pause = if matches!(next, Phase::Untap) && game.phase == Phase::Cleanup {
            // Cleanup already started the next turn via enter_phase(Cleanup) path.
            true
        } else {
            enter_phase(game, next)
        };
        if pause {
            break;
        }
        if matches!(next, Phase::Cleanup) {
            break; // cleanup handled next turn start internally
        }
        next = next.next();
        if matches!(game.phase, Phase::Cleanup) {
            break;
        }
    }
}

// ---------------------------------------------------------------------------
// Legal actions
// ---------------------------------------------------------------------------

fn legal_target_options(game: &Game, spec: &TargetSpec, caster: usize) -> Vec<Value> {
    let mut out = Vec::new();
    match spec {
        TargetSpec::TargetCreature | TargetSpec::AnyTarget => {
            if matches!(spec, TargetSpec::AnyTarget) {
                for (i, p) in game.players.iter().enumerate() {
                    let t = Target::Player { player: i };
                    if validate_target(game, spec, &t, caster).is_ok() {
                        out.push(json!({"kind": "player", "player": i, "name": p.name}));
                    }
                }
            }
            for perm in &game.battlefield {
                let t = Target::Permanent { id: perm.id };
                if validate_target(game, spec, &t, caster).is_ok() {
                    out.push(json!({
                        "kind": "permanent",
                        "id": perm.id,
                        "name": perm.def_name,
                        "controller": perm.controller
                    }));
                }
            }
        }
        TargetSpec::TargetSpell => {
            for item in &game.stack {
                match item {
                    StackItem::Spell { id, name, .. }
                    | StackItem::Triggered { id, name, .. }
                    | StackItem::Activated { id, name, .. } => {
                        let t = Target::Spell { id: *id };
                        if validate_target(game, spec, &t, caster).is_ok() {
                            out.push(json!({"kind": "spell", "id": id, "name": name}));
                        }
                    }
                }
            }
        }
    }
    out
}

/// Auto-pass priority while the current player has only `pass_priority` legal.
/// With `hold_priority = true`, nothing is passed. Returns the auto-pass event texts.
pub fn auto_pass(game: &mut Game, hold_priority: bool) -> Result<Vec<String>> {
    if hold_priority {
        return Ok(vec!["hold priority: auto-pass skipped".to_string()]);
    }
    let mut events = Vec::new();
    for _ in 0..64 {
        if game.game_over.is_some()
            || game.pending_decision.is_some()
            || !game.pending_triggers.is_empty()
        {
            break;
        }
        let acts = legal_actions(game, game.priority);
        if acts.len() != 1 || acts[0]["type"].as_str() != Some("pass_priority") {
            break;
        }
        let player = game.priority;
        let action = Action::PassPriority { player };
        let ev = apply_action_inner(game, action.clone())?;
        game.action_log.push(action);
        events.extend(ev);
    }
    Ok(events)
}

/// Goldfish: the human seat is player 0. Whenever priority is elsewhere or the
/// opponent's turn is active, the opponent (and the human on the opponent's turn)
/// passes automatically until it is player 0's turn and priority again.
fn goldfish_advance(game: &mut Game) -> Result<Vec<String>> {
    let mut events = Vec::new();
    for _ in 0..256 {
        if game.game_over.is_some()
            || game.pending_decision.is_some()
            || !game.pending_triggers.is_empty()
        {
            break;
        }
        if game.active == 0 && game.priority == 0 {
            break;
        }
        let player = game.priority;
        let ev = apply_action_inner(game, Action::PassPriority { player })?;
        events.extend(ev);
    }
    Ok(events)
}

pub fn legal_actions(game: &Game, player: usize) -> Vec<Value> {
    let mut out = Vec::new();
    if game.game_over.is_some() || player >= game.players.len() {
        return out;
    }
    if let Some(panel) = &game.pending_decision {
        out.push(json!({
            "type": "choose_decision",
            "player": player,
            "kind": panel.kind,
            "options": panel.options,
            "min": panel.min,
            "max": panel.max,
            "prompt": panel.prompt
        }));
        return out;
    }
    if !game.pending_triggers.is_empty() {
        let mine: Vec<u64> = game.pending_triggers.iter().filter(|t| t.controller == player).map(|t| t.id).collect();
        if !mine.is_empty() {
            out.push(json!({
                "type": "order_triggers",
                "player": player,
                "triggers": mine,
                "descriptions": game.pending_triggers.iter().filter(|t| t.controller == player).map(|t| t.text.clone()).collect::<Vec<_>>()
            }));
        }
        return out;
    }
    if player == game.priority {
        out.push(json!({"type": "pass_priority", "player": player}));
        if game.phase == Phase::DeclareAttackers && player == game.active {
            out.push(json!({"type": "declare_attackers", "player": player}));
        }
        if game.phase == Phase::DeclareBlockers && player != game.active {
            out.push(json!({"type": "declare_blockers", "player": player}));
        }
        if matches!(game.phase, Phase::PrecombatMain | Phase::PostcombatMain)
            && player == game.active
            && !game.players[player].land_played
            && game.stack.is_empty()
        {
            for card_id in &game.players[player].hand {
                if let Some(inst) = game.cards.get(card_id) {
                    if card_is_land_in_game(game, &inst.def_name) {
                        out.push(json!({"type": "play_land", "player": player, "card": card_id, "name": inst.def_name}));
                    }
                }
            }
        }
        for card_id in &game.players[player].hand {
            if let Some(inst) = game.cards.get(card_id) {
                if let Some(def) = card_def_in_game(game, &inst.def_name) {
                    if def.is_land() {
                        continue;
                    }
                    let instant = def.types.iter().any(|t| t == "Instant") || def.has_keyword(Keyword::Flash);
                    let main_ok = player == game.active
                        && matches!(game.phase, Phase::PrecombatMain | Phase::PostcombatMain)
                        && game.stack.is_empty();
                    if instant || main_ok {
                        let specs: Vec<TargetSpec> = def
                            .modes
                            .iter()
                            .flat_map(|m| m.effects.clone())
                            .chain(def.spell_effects.clone())
                            .flat_map(|e| match e {
                                Effect::Damage { target, .. }
                                | Effect::Pump { target, .. }
                                | Effect::SetBasePt { target, .. }
                                | Effect::Destroy { target }
                                | Effect::AddCounters { target, .. } => vec![target],
                                _ => vec![],
                            })
                            .collect();
                        let target_options: Vec<Vec<Value>> = specs
                            .iter()
                            .map(|spec| legal_target_options(game, spec, player))
                            .collect();
                        out.push(json!({
                            "type": "cast_spell",
                            "player": player,
                            "card": card_id,
                            "name": def.name,
                            "mana_cost": def.mana_cost.render(),
                            "modes": def.modes.iter().map(|m| m.label.clone()).collect::<Vec<_>>(),
                            "targets": specs.iter().map(|s| s.label()).collect::<Vec<_>>(),
                            "target_options": target_options
                        }));
                    }
                }
            }
        }
        for perm in &game.battlefield {
            if perm.controller != player || perm.tapped {
                continue;
            }
            if let Some(def) = card_def_in_game(game, &perm.def_name) {
                for (idx, ab) in def.abilities.iter().enumerate() {
                    if let Ability::Activated { cost, .. } = ab {
                        if !cost.tap || cost.life == 0 {
                            out.push(json!({
                                "type": "activate_ability",
                                "player": player,
                                "permanent": perm.id,
                                "ability": idx,
                                "name": def.name
                            }));
                        }
                    }
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Action application
// ---------------------------------------------------------------------------

pub fn apply_action(game: &mut Game, action: Action) -> Result<Vec<String>> {
    if let Some(over) = &game.game_over {
        let _ = over;
        // Allow resync reads only; reject further actions.
        bail!("bad_state: game is over");
    }
    // Record for deterministic replay (resync/recovery).
    let recordable = action.clone();
    let result = apply_action_inner(game, action);
    if result.is_ok() {
        game.action_log.push(recordable);
        if game.goldfish {
            let _ = goldfish_advance(game);
        }
    }
    result
}

fn apply_action_inner(game: &mut Game, action: Action) -> Result<Vec<String>> {
    match action {
        Action::PassPriority { player } => {
            if player != game.priority {
                bail!("bad_state: player {player} does not hold priority ({})", game.priority);
            }
            if !game.pending_triggers.is_empty() {
                bail!("bad_state: triggers must be ordered before passing priority");
            }
            if game.pending_decision.is_some() {
                bail!("bad_state: a decision panel is open ({}); choose it first", game.pending_decision.as_ref().unwrap().prompt);
            }
            if game.phase == Phase::DeclareAttackers && player == game.active {
                // Passing in declare attackers declares no attacks.
                game.attackers.clear();
                game.attackers_declared = true;
                let pause = enter_phase(game, Phase::EndCombat);
                if !pause {
                    advance_phase(game);
                }
                return Ok(vec!["no attackers declared".to_string()]);
            }
            if game.phase == Phase::DeclareBlockers && player != game.active {
                game.blockers.clear();
                game.blockers_declared = true;
                let pause = enter_phase(game, Phase::CombatDamage);
                if !pause {
                    advance_phase(game);
                }
                return Ok(vec!["no blockers declared".to_string()]);
            }
            game.passes += 1;
            if game.passes >= game.players.len() {
                game.passes = 0;
                if !game.stack.is_empty() {
                    resolve_top_of_stack(game);
                    if game.pending_triggers.is_empty() && game.pending_decision.is_none() {
                        game.priority = game.active;
                    }
                    return Ok(vec!["stack top resolved".to_string()]);
                }
                // Combat damage two-step check.
                if game.phase == Phase::CombatDamage && !game.damage_resolved {
                    resolve_combat_damage(game);
                    game.priority = game.active;
                    return Ok(vec![format!("combat damage step {}", game.damage_step)]);
                }
                advance_phase(game);
                return Ok(vec![format!("phase -> {}", game.phase.name())]);
            }
            // Priority passes to the next player.
            game.priority = (game.priority + 1) % game.players.len();
            Ok(vec![format!("priority -> {}", game.players[game.priority].name)])
        }
        Action::PlayLand { player, card } => {
            if player != game.priority || player != game.active {
                bail!("bad_state: only the active player with priority may play a land");
            }
            if !matches!(game.phase, Phase::PrecombatMain | Phase::PostcombatMain) {
                bail!("bad_state: lands may only be played in a main phase");
            }
            if !game.stack.is_empty() {
                bail!("bad_state: cannot play a land with spells on the stack");
            }
            if !game.pending_triggers.is_empty() {
                bail!("bad_state: pending triggers must be ordered first");
            }
            if game.players[player].land_played {
                bail!("bad_state: already played a land this turn");
            }
            let Some(inst) = game.cards.get(&card).cloned() else {
                bail!("not_found: card {card} does not exist");
            };
            if !card_is_land_in_game(game, &inst.def_name) {
                bail!("bad_land: '{}' is not a land", inst.def_name);
            }
            if inst.owner != player || !game.players[player].hand.contains(&card) {
                bail!("bad_state: land {card} is not in player {player}'s hand");
            }
            let pos = game.players[player].hand.iter().position(|c| *c == card).unwrap();
            game.players[player].hand.remove(pos);
            game.players[player].land_played = true;
            game.battlefield.push(Permanent {
                id: card,
                def_name: inst.def_name.clone(),
                controller: player,
                owner: player,
                tapped: false,
                summoning_sick: false,
                damage: 0,
                is_token: false,
                token_power: None,
                token_toughness: None,
                token_colors: Vec::new(),
                token_subtype: String::new(),
                counters: BTreeMap::new(),
                entered_turn: game.turn,
            });
            game.passes = 0;
            game.priority = player;
            let text = format!("{} plays {}", game.players[player].name, inst.def_name);
            game.log.push(LogEntry { turn: game.turn, phase: game.phase.name().into(), text: text.clone() });
            Ok(vec![text])
        }
        Action::CastSpell { player, card, targets, x, mode, pay_life } => {
            complete_cast(game, &targets, mode, x, pay_life, player, card)
        }
        Action::ActivateAbility { player, permanent, ability, targets } => {
            if player != game.priority {
                bail!("bad_state: player {player} does not hold priority");
            }
            let Some(perm) = game.battlefield.iter().find(|p| p.id == permanent).cloned() else {
                bail!("not_found: permanent {permanent} is not on the battlefield");
            };
            if perm.controller != player {
                bail!("bad_state: player {player} does not control permanent {permanent}");
            }
            let def = card_def_by_id(game, permanent)?;
            let Some(ab) = def.abilities.get(ability) else {
                bail!("bad_request: '{0}' has no ability #{ability}", def.name);
            };
            let Ability::Activated { cost, effect, .. } = ab.clone() else {
                bail!("bad_request: ability #{ability} of '{}' is not an activated non-mana ability", def.name);
            };
            if cost.tap && perm.tapped {
                bail!("bad_state: '{0}' is already tapped", def.name);
            }
            if cost.life > 0 && game.players[player].life <= cost.life as i32 {
                bail!("bad_state: cannot pay {0} life", cost.life);
            }
            if !cost.mana.is_empty() {
                let plan = plan_mana(game, player, &cost.mana.render(), None, &ManaPlanReq::default())?;
                if !plan.ok {
                    bail!("bad_cost: cannot pay {} ({})", cost.mana.render(), plan.shortfall.unwrap_or_default());
                }
                execute_mana_plan(game, player, &plan)?;
                pay_from_pool(game, player, &cost.mana.symbols)?;
            }
            let specs = required_target_specs(
                &CardDef {
                    name: def.name.clone(),
                    set: def.set.clone(),
                    collector: def.collector.clone(),
                    mana_cost: ManaCost::default(),
                    colors: def.colors.clone(),
                    types: def.types.clone(),
                    subtypes: def.subtypes.clone(),
                    power: def.power,
                    toughness: def.toughness,
                    oracle_text: def.oracle_text.clone(),
                    rarity: def.rarity.clone(),
                    legal_formats: def.legal_formats.clone(),
                    abilities: Vec::new(),
                    spell_effects: vec![effect.clone()],
                    modes: Vec::new(),
                },
                None,
            );
            if specs.len() > targets.len() {
                bail!("bad_target: ability requires {} target(s)", specs.len());
            }
            for (spec, target) in specs.iter().zip(targets.iter()) {
                validate_target(game, spec, target, player)?;
            }
            if cost.tap {
                if let Some(p) = game.battlefield.iter_mut().find(|p| p.id == permanent) {
                    p.tapped = true;
                }
            }
            if cost.life > 0 {
                game.players[player].life -= cost.life as i32;
            }
            let sid = game.next_stack_id;
            game.next_stack_id += 1;
            game.stack.push(StackItem::Activated {
                id: sid,
                permanent,
                ability,
                controller: player,
                name: def.name.clone(),
                effect,
                targets,
            });
            game.passes = 0;
            game.priority = game.active;
            let text = format!("{} activates {} (#{sid})", game.players[player].name, def.name);
            game.log.push(LogEntry { turn: game.turn, phase: game.phase.name().into(), text: text.clone() });
            Ok(vec![text])
        }
        Action::TapForMana { player, permanent, color } => {
            if player != game.priority && player != game.active {
                bail!("bad_state: player {player} cannot tap for mana now");
            }
            let Some(pos) = game.battlefield.iter().position(|p| p.id == permanent) else {
                bail!("not_found: permanent {permanent} is not on the battlefield");
            };
            if game.battlefield[pos].controller != player {
                bail!("bad_state: player {player} does not control permanent {permanent}");
            }
            if game.battlefield[pos].tapped {
                bail!("bad_state: permanent {permanent} is already tapped");
            }
            let def = card_def_by_id(game, permanent)?;
            let mut produces = Vec::new();
            for ab in &def.abilities {
                if let Ability::ManaAbility { cost, produces: prod, .. } = ab {
                    if cost.tap && cost.mana.is_empty() && cost.life == 0 {
                        produces.extend(prod.clone());
                    }
                }
            }
            if !produces.iter().any(|c| c.eq_ignore_ascii_case(&color)) {
                bail!("bad_request: '{}' cannot produce {color}", def.name);
            }
            game.battlefield[pos].tapped = true;
            game.players[player].pool.add(&color);
            Ok(vec![format!("{} taps {} for {}", game.players[player].name, def.name, color)])
        }
        Action::DeclareAttackers { player, attackers } => {
            if player != game.active || game.phase != Phase::DeclareAttackers {
                bail!("bad_state: attackers can only be declared by the active player in the declare attackers step");
            }
            if player != game.priority {
                bail!("bad_state: player {player} does not hold priority");
            }
            for id in &attackers {
                let Some(perm) = game.battlefield.iter().find(|p| p.id == *id) else {
                    bail!("bad_target: attacker {id} is not on the battlefield");
                };
                if perm.controller != player {
                    bail!("bad_target: attacker {id} is not controlled by the active player");
                }
                if perm.tapped {
                    bail!("bad_target: attacker {id} is tapped");
                }
                let def = card_def_by_id(game, *id)?;
                if !def.is_creature() {
                    bail!("bad_target: '{}' is not a creature", def.name);
                }
                if def.has_keyword(Keyword::Defender) {
                    bail!("bad_target: '{}' has defender", def.name);
                }
                if perm.summoning_sick && !def.has_keyword(Keyword::Haste) {
                    bail!("bad_target: '{}' has summoning sickness", def.name);
                }
            }
            game.attackers = attackers.clone();
            game.attackers_declared = true;
            // Tap attackers (vigilance does not tap).
            for id in &attackers {
                let vig = game
                    .battlefield
                    .iter()
                    .find(|p| p.id == *id)
                    .and_then(|p| card_def_in_game(game, &p.def_name))
                    .map(|d| d.has_keyword(Keyword::Vigilance))
                    .unwrap_or(false);
                if !vig {
                    if let Some(perm) = game.battlefield.iter_mut().find(|p| p.id == *id) {
                        perm.tapped = true;
                    }
                }
            }
            // Attack triggers
            for id in &attackers {
                let name = game.battlefield.iter().find(|p| p.id == *id).map(|p| p.def_name.clone());
                if let Some(name) = name {
                    if let Some(def) = card_def_in_game(game, &name) {
                        for ab in &def.abilities {
                            if let Ability::Triggered { event: TriggerEvent::Attacks, effect, text } = ab {
                                queue_trigger(game, player, &name, text, effect.clone());
                            }
                        }
                    }
                }
            }
            let pause = enter_phase(game, Phase::DeclareBlockers);
            if !pause {
                advance_phase(game);
            }
            let names: Vec<String> = attackers
                .iter()
                .filter_map(|id| game.battlefield.iter().find(|p| p.id == *id).map(|p| p.def_name.clone()))
                .collect();
            Ok(vec![format!("{} attacks with {}", game.players[player].name, if names.is_empty() { "nothing".into() } else { names.join(", ") })])
        }
        Action::DeclareBlockers { player, blocks } => {
            if game.phase != Phase::DeclareBlockers {
                bail!("bad_state: not in the declare blockers step");
            }
            if player == game.active {
                bail!("bad_state: the defending player declares blockers");
            }
            if player != game.priority {
                bail!("bad_state: player {player} does not hold priority");
            }
            for blk in &blocks {
                let Some(b) = game.battlefield.iter().find(|p| p.id == blk.blocker) else {
                    bail!("bad_target: blocker {} is not on the battlefield", blk.blocker);
                };
                if b.controller != player {
                    bail!("bad_target: blocker {} is not controlled by the defender", blk.blocker);
                }
                if b.tapped {
                    bail!("bad_target: blocker {} is tapped", blk.blocker);
                }
                let bdef = card_by_card_id(game, blk.blocker)?;
                if !bdef.is_creature() {
                    bail!("bad_target: blocker {} is not a creature", blk.blocker);
                }
                if !game.attackers.contains(&blk.attacker) {
                    bail!("bad_target: {} is not an attacking creature", blk.attacker);
                }
                let atk = game.battlefield.iter().find(|p| p.id == blk.attacker).ok_or_else(|| anyhow!("bad_target: attacker missing"))?;
                let adef = card_by_card_id(game, blk.attacker)?;
                let atk_flying = adef.has_keyword(Keyword::Flying);
                let atk_menace = adef.has_keyword(Keyword::Menace);
                let blk_flying = bdef.has_keyword(Keyword::Flying);
                let blk_reach = bdef.has_keyword(Keyword::Reach);
                if atk_flying && !(blk_flying || blk_reach) {
                    bail!("bad_target: {} cannot block a flyer", bdef.name);
                }
                if atk_menace {
                    let count = blocks.iter().filter(|x| x.attacker == blk.attacker).count();
                    if count < 2 {
                        bail!("bad_target: {} has menace and must be blocked by two creatures", adef.name);
                    }
                }
                let _ = atk;
            }
            game.blockers = blocks.clone();
            game.blockers_declared = true;
            let pause = enter_phase(game, Phase::CombatDamage);
            if !pause {
                advance_phase(game);
            }
            Ok(vec![format!("{} declares {} blocker(s)", game.players[player].name, blocks.len())])
        }
        Action::ChooseDecision { player, choice } => {
            let Some(panel) = game.pending_decision.clone() else {
                bail!("bad_state: no decision panel is open");
            };
            if choice.len() < panel.min || choice.len() > panel.max {
                bail!("bad_request: expected {}..={} choice(s)", panel.min, panel.max);
            }
            for c in &choice {
                if !panel.options.iter().any(|o| o == c) {
                    bail!("bad_request: '{c}' is not an option ({})", panel.options.join(", "));
                }
            }
            let _ = player;
            match panel.kind {
                DecisionKind::Modes => {
                    let label = &choice[0];
                    let idx = panel
                        .options
                        .iter()
                        .position(|o| o == label)
                        .ok_or_else(|| anyhow!("bad_request: unknown mode"))?;
                    let Some(pending) = game.pending_cast.take() else {
                        bail!("bad_state: no pending cast for mode decision");
                    };
                    game.pending_decision = None;
                    let mut p = pending;
                    p.mode = Some(idx);
                    return finish_cast(game, p);
                }
                DecisionKind::Number => {
                    let n: u32 = choice[0]
                        .parse()
                        .map_err(|_| anyhow!("bad_request: '{}' is not a number", choice[0]))?;
                    let Some(pending) = game.pending_cast.take() else {
                        bail!("bad_state: no pending cast for X decision");
                    };
                    game.pending_decision = None;
                    let mut p = pending;
                    p.x = Some(n);
                    return finish_cast(game, p);
                }
                DecisionKind::Counters => {
                    let kind = choice[0].clone();
                    let Some(pending) = game.pending_effect.take() else {
                        bail!("bad_state: no pending effect for counters");
                    };
                    game.pending_decision = None;
                    if let Effect::AddCounters { count, .. } = pending.effect {
                        if let Some(Target::Permanent { id }) = pending.targets.first() {
                            if let Some(perm) = game.battlefield.iter_mut().find(|p| p.id == *id) {
                                *perm.counters.entry(kind.clone()).or_insert(0) += count as i32;
                                let text = format!("Puts {count} {kind} counter(s) on {}", perm.def_name);
                                game.log.push(LogEntry { turn: game.turn, phase: game.phase.name().into(), text: text.clone() });
                                return Ok(vec![text]);
                            }
                        }
                        bail!("bad_target: counter target is no longer on the battlefield");
                    }
                    bail!("bad_state: pending effect is not a counter effect");
                }
                DecisionKind::CardNames => {
                    let name = choice[0].clone();
                    game.pending_effect = None;
                    game.pending_decision = None;
                    game.named_cards.push(name.clone());
                    let text = format!("Names {name}");
                    game.log.push(LogEntry { turn: game.turn, phase: game.phase.name().into(), text: text.clone() });
                    return Ok(vec![text]);
                }
                DecisionKind::Objects => {
                    let label = choice[0].clone();
                    let Some(perm) = game
                        .battlefield
                        .iter()
                        .find(|p| format!("{} (#{})", p.def_name, p.id) == label)
                        .cloned()
                    else {
                        bail!("bad_target: '{label}' is not on the battlefield");
                    };
                    game.pending_effect = None;
                    game.pending_decision = None;
                    game.chosen_objects.push(perm.id);
                    let text = format!("Chooses {} (#{})", perm.def_name, perm.id);
                    game.log.push(LogEntry { turn: game.turn, phase: game.phase.name().into(), text: text.clone() });
                    return Ok(vec![text]);
                }
            }
        }
        Action::OrderTriggers { player, order } => {
            if game.pending_triggers.is_empty() {
                bail!("bad_state: no triggers are waiting to be ordered");
            }
            let mine: Vec<u64> = game.pending_triggers.iter().filter(|t| t.controller == player).map(|t| t.id).collect();
            if order.len() != mine.len() || !order.iter().all(|i| mine.contains(&(*i as u64))) {
                bail!("bad_request: order must list each of player {player}'s trigger ids exactly once ({mine:?})");
            }
            // Put chosen triggers onto the stack in order (first listed is pushed first, resolves last).
            let chosen: Vec<PendingTrigger> = order
                .iter()
                .map(|id| {
                    let pos = game.pending_triggers.iter().position(|t| t.id == *id as u64).ok_or_else(|| anyhow!("bad_request: trigger {id} not pending"))?;
                    Ok(game.pending_triggers.remove(pos))
                })
                .collect::<Result<Vec<_>>>()?;
            let mut events = Vec::new();
            for t in chosen {
                let sid = game.next_stack_id;
                game.next_stack_id += 1;
                game.stack.push(StackItem::Triggered {
                    id: sid,
                    controller: t.controller,
                    name: t.source.clone(),
                    effect: t.effect.clone(),
                });
                events.push(format!("trigger #{} ({}) on the stack as #{sid}", t.id, t.text));
            }
            game.passes = 0;
            game.priority = game.active;
            Ok(events)
        }
        Action::OrderReplacements { player, order } => {
            let _ = player;
            for name in &order {
                if !matches!(name.as_str(), "double" | "prevent") {
                    bail!("bad_request: replacement effect '{name}' must be 'double' or 'prevent'");
                }
            }
            if order.len() != 2 || order[0] == order[1] {
                bail!("bad_request: order must contain 'double' and 'prevent' once each");
            }
            game.replacement_order = order.clone();
            let text = format!("Replacement order set: apply {} first, then {}", order[0], order[1]);
            game.log.push(LogEntry { turn: game.turn, phase: game.phase.name().into(), text: text.clone() });
            Ok(vec![text])
        }
        Action::UndoMana => {
            undo_mana_taps(game)?;
            Ok(vec!["mana plan undone".to_string()])
        }
    }
}

fn card_by_card_id(game: &Game, id: u64) -> Result<CardDef> {
    let perm = game.battlefield.iter().find(|p| p.id == id);
    if let Some(p) = perm {
        if let Some(d) = card_def_in_game(game, &p.def_name) {
            return Ok(d);
        }
        if p.is_token {
            return Ok(CardDef {
                name: p.def_name.clone(),
                set: "TOKEN".into(),
                collector: "0".into(),
                mana_cost: ManaCost::default(),
                colors: p.token_colors.clone(),
                types: vec!["Creature".into()],
                subtypes: vec![p.token_subtype.clone()],
                power: p.token_power,
                toughness: p.token_toughness,
                oracle_text: String::new(),
                rarity: "common".into(),
                legal_formats: Vec::new(),
                abilities: Vec::new(),
                spell_effects: Vec::new(),
                modes: Vec::new(),
            });
        }
    }
    card_def_by_id(game, id)
}

// ---------------------------------------------------------------------------
// Resync / recovery
// ---------------------------------------------------------------------------

pub fn state_hash(game: &Game) -> String {
    let canonical = serde_json::to_string(game).unwrap_or_default();
    sha256_hex(canonical.as_bytes())
}

/// Full state snapshot for `GET /api/game/{id}` and auto-resync.
pub fn resync_snapshot(game: &Game) -> Value {
    let mut v = serde_json::to_value(game).unwrap_or(Value::Null);
    if let Some(obj) = v.as_object_mut() {
        obj.insert("state_hash".into(), Value::String(state_hash(game)));
        obj.insert(
            "phase_explanation".into(),
            Value::String(game.phase.explain().to_string()),
        );
    }
    v
}

/// Replay the recorded action log from the setup and verify the state hash.
pub fn replay_and_verify(game: &Game) -> Result<(Game, bool)> {
    let mut fresh = match &game.setup {
        Setup::Puzzle { id } => load_puzzle(id)?,
        Setup::Random | Setup::Custom => {
            let names: Vec<String> = game.players.iter().map(|p| p.name.clone()).collect();
            new_game(game.seed, &names)?
        }
    };
    fresh.goldfish = game.goldfish;
    if let Setup::Custom = game.setup {
        fresh.players = game.players.clone();
        fresh.cards = game.cards.clone();
        fresh.battlefield = Vec::new();
        fresh.custom_cards = game.custom_cards.clone();
        // Custom setups can't be replayed exactly without the setup payload; treat log-only.
    }
    for action in &game.action_log {
        apply_action(&mut fresh, action.clone())?;
    }
    let matches = state_hash(&fresh) == state_hash(game);
    Ok((fresh, matches))
}

/// Build a custom board from a JSON setup description (custom cards/board setup parity).
pub fn board_setup(spec: &Value) -> Result<Game> {
    let names: Vec<String> = spec["players"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|v| v["name"].as_str().unwrap_or("Player").to_string())
                .collect()
        })
        .unwrap_or_else(|| vec!["Player 1".into(), "Player 2".into()]);
    let mut game = base_game(spec["seed"].as_u64().unwrap_or(45), &names)?;
    for p in &mut game.players {
        p.hand.clear();
        p.library.clear();
    }
    game.battlefield.clear();
    game.cards.clear();
    game.next_id = 1;
    game.setup = Setup::Custom;
    game.turn = spec["turn"].as_u64().unwrap_or(1) as u32;
    if let Some(p) = spec["active"].as_u64() {
        game.active = p as usize;
        game.priority = p as usize;
    }
    if let Some(phase) = spec["phase"].as_str() {
        if let Some(ph) = Phase::from_name(phase) {
            game.phase = ph;
        }
    }
    if let Some(cards) = spec["custom_cards"].as_array() {
        for c in cards {
            let s: CustomCardSpec = serde_json::from_value(c.clone())
                .map_err(|e| anyhow!("bad_card: {e}"))?;
            game.custom_cards.push(compile_custom_card(s)?);
        }
    }
    if let Some(players) = spec["players"].as_array() {
        for (idx, ps) in players.iter().enumerate() {
            if idx >= game.players.len() {
                break;
            }
            if let Some(life) = ps["life"].as_i64() {
                game.players[idx].life = life as i32;
            }
            if let Some(hand) = ps["hand"].as_array() {
                for v in hand {
                    if let Some(name) = v.as_str() {
                        let id = add_card_instance(&mut game, name, idx)?;
                        game.players[idx].hand.push(id);
                    }
                }
            }
            if let Some(bf) = ps["battlefield"].as_array() {
                for v in bf {
                    let name = v["name"].as_str().ok_or_else(|| anyhow!("bad_setup: battlefield entry needs a name"))?;
                    let tapped = v["tapped"].as_bool().unwrap_or(false);
                    let pid = add_permanent(&mut game, name, idx, idx, tapped)?;
                    if let Some(p) = game.battlefield.iter_mut().find(|p| p.id == pid) {
                        // Setup permanents start ready unless the scenario says otherwise.
                        p.summoning_sick = v["summoning_sick"].as_bool().unwrap_or(false);
                        if let Some(counters) = v["counters"].as_object() {
                            for (k, val) in counters {
                                p.counters.insert(k.clone(), val.as_i64().unwrap_or(0) as i32);
                            }
                        }
                    }
                }
            }
            if let Some(lib) = ps["library"].as_array() {
                for v in lib {
                    if let Some(name) = v.as_str() {
                        let id = add_card_instance(&mut game, name, idx)?;
                        game.players[idx].library.push(id);
                    }
                }
            }
        }
    }
    game.log.push(LogEntry {
        turn: game.turn,
        phase: game.phase.name().into(),
        text: "Custom board setup loaded".into(),
    });
    Ok(game)
}

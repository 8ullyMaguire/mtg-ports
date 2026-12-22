//! Embedded clean-room fixtures and deterministic helpers for P07.
//!
//! No data is fetched at runtime. Card records come from the committed
//! fixture JSONL (or an explicit user import); every other game-mode fixture
//! is embedded in the binary at compile time.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::OnceLock;

pub const CARDS_JSONL: &str = include_str!("../fixtures/cards.jsonl");
pub const BOOSTERS_JSON: &str = include_str!("../fixtures/boosters.json");
pub const ACHIEVEMENTS_JSON: &str = include_str!("../fixtures/achievements.json");
pub const QUEST_JSON: &str = include_str!("../fixtures/quest.json");
pub const PUZZLES_JSON: &str = include_str!("../fixtures/puzzles.json");
pub const TUTORIALS_JSON: &str = include_str!("../fixtures/tutorials.json");
pub const GAUNTLETS_JSON: &str = include_str!("../fixtures/gauntlets.json");
pub const PLANES_JSON: &str = include_str!("../fixtures/planes.json");
pub const VARIANTS_JSON: &str = include_str!("../fixtures/variants.json");
pub const AI_JSON: &str = include_str!("../fixtures/ai.json");
pub const SCENARIOS_JSON: &str = include_str!("../fixtures/scenarios.json");

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CardDef {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub mana_cost: String,
    #[serde(default)]
    pub mana_value: i32,
    #[serde(default)]
    pub colors: Vec<String>,
    #[serde(default)]
    pub type_line: String,
    #[serde(default)]
    pub types: Vec<String>,
    #[serde(default)]
    pub subtypes: Vec<String>,
    #[serde(default)]
    pub rarity: String,
    #[serde(default)]
    pub set: String,
    #[serde(default)]
    pub oracle_text: String,
    #[serde(default)]
    pub power: Option<i32>,
    #[serde(default)]
    pub toughness: Option<i32>,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub produces: Vec<String>,
    #[serde(default)]
    pub script: Option<String>,
}

impl CardDef {
    pub fn is_land(&self) -> bool {
        self.types.iter().any(|t| t == "Land")
    }
    pub fn is_creature(&self) -> bool {
        self.types.iter().any(|t| t == "Creature")
    }
    pub fn is_permanent(&self) -> bool {
        self.is_creature()
            || self.types.iter().any(|t| matches!(t.as_str(), "Artifact" | "Enchantment"))
    }
    pub fn p(&self) -> i32 {
        self.power.unwrap_or(0)
    }
    pub fn t(&self) -> i32 {
        self.toughness.unwrap_or(0)
    }
    pub fn summary(&self) -> Value {
        serde_json::json!({
            "id": self.id,
            "name": self.name,
            "mana_cost": self.mana_cost,
            "mana_value": self.mana_value,
            "colors": self.colors,
            "type_line": self.type_line,
            "types": self.types,
            "rarity": self.rarity,
            "set": self.set,
            "power": self.power,
            "toughness": self.toughness,
            "oracle_text": self.oracle_text,
            "keywords": self.keywords,
            "produces": self.produces,
        })
    }
}

pub fn cards() -> &'static Vec<CardDef> {
    static CARDS: OnceLock<Vec<CardDef>> = OnceLock::new();
    CARDS.get_or_init(|| {
        CARDS_JSONL
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| serde_json::from_str::<CardDef>(line).expect("valid fixture card JSONL"))
            .collect()
    })
}

pub fn card_lines() -> Vec<&'static str> {
    CARDS_JSONL
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect()
}

pub fn find_card(key: &str) -> Option<&'static CardDef> {
    let key = key.trim();
    let lower = key.to_lowercase();
    cards()
        .iter()
        .find(|c| c.id.eq_ignore_ascii_case(key) || c.name.to_lowercase() == lower)
}

pub fn card_by_id(id: &str) -> Option<&'static CardDef> {
    cards().iter().find(|c| c.id == id)
}

pub fn parse_fixture(text: &'static str) -> Value {
    serde_json::from_str(text).expect("valid embedded fixture JSON")
}

pub fn boosters() -> Value {
    parse_fixture(BOOSTERS_JSON)
}
pub fn achievements() -> Value {
    parse_fixture(ACHIEVEMENTS_JSON)
}
pub fn quest() -> Value {
    parse_fixture(QUEST_JSON)
}
pub fn puzzles() -> Value {
    parse_fixture(PUZZLES_JSON)
}
pub fn tutorials() -> Value {
    parse_fixture(TUTORIALS_JSON)
}
pub fn gauntlets() -> Value {
    parse_fixture(GAUNTLETS_JSON)
}
pub fn planes() -> Value {
    parse_fixture(PLANES_JSON)
}
pub fn variants() -> Value {
    parse_fixture(VARIANTS_JSON)
}
pub fn ai() -> Value {
    parse_fixture(AI_JSON)
}
pub fn scenarios() -> Value {
    parse_fixture(SCENARIOS_JSON)
}

pub fn find_in_array<'a>(fixture: &'a Value, array_key: &str, id_key: &str, id: &str) -> Option<&'a Value> {
    fixture
        .get(array_key)?
        .as_array()?
        .iter()
        .find(|item| item.get(id_key).and_then(|v| v.as_str()) == Some(id))
}

/// Deterministic SplitMix64 generator; no external randomness dependency.
#[derive(Clone, Debug)]
pub struct Rng {
    state: u64,
}

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self {
            state: seed.wrapping_add(0x9E37_79B9_7F4A_7C15),
        }
    }
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub fn range(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next_u64() % n as u64) as usize
        }
    }
    pub fn shuffle<T>(&mut self, slice: &mut [T]) {
        for i in (1..slice.len()).rev() {
            let j = self.range(i + 1);
            slice.swap(i, j);
        }
    }
}

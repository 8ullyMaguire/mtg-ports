//! P36 — clean-room CardConjurer parity port library.
//!
//! Models custom card specs, validates them by code, parses mana symbols, renders
//! deterministic SVG/PNG cards with clean-room procedural frames, exports PDF sheets,
//! and provides a SQLite-backed store for cards, templates and provenance.

use serde::{Deserialize, Serialize};
use std::fmt;

pub mod font;
pub mod pdf;
pub mod render;
pub mod store;
#[cfg(test)]
mod tests;

pub const PORT_ID: &str = "p36-cardconjurer";
pub const CARD_W: usize = 745;
pub const CARD_H: usize = 1040;
pub const ATTRIBUTION: &str = "Clean-room parity port of shopglobal/cardconjurer behavior (no upstream code, templates, fonts or WotC art copied).";
pub const ASSUMPTIONS: &str = "Card frames are original clean-room procedural renderings at 745x1040; exact upstream CardConjurer template artwork and WotC mana/frame images are not redistributed.";

pub const FIXTURE_CARDS: &str = include_str!("../fixtures/cards.json");
pub const FIXTURE_TEMPLATES: &str = include_str!("../fixtures/templates.json");
pub const FIXTURE_FONTS: &str = include_str!("../fixtures/fonts.json");
pub const MIGRATION_SQL: &str = include_str!("../migrations/0001_init.sql");

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortError {
    pub code: String,
    pub message: String,
}

impl PortError {
    pub fn new(code: &str, message: impl Into<String>) -> PortError {
        PortError {
            code: code.to_string(),
            message: message.into(),
        }
    }
}

impl fmt::Display for PortError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for PortError {}

pub type PortResult<T> = Result<T, PortError>;

fn default_rarity() -> String {
    "common".to_string()
}

fn default_classic() -> String {
    "classic".to_string()
}

fn default_black() -> String {
    "black".to_string()
}

fn default_rare_stamp() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArtPlacement {
    /// Normalised horizontal centre in the placement box (0..1).
    pub x: f32,
    /// Normalised vertical centre in the placement box (0..1).
    pub y: f32,
    /// 1.0 fills the placement box (cover fit); larger zooms in.
    pub scale: f32,
}

impl Default for ArtPlacement {
    fn default() -> ArtPlacement {
        ArtPlacement {
            x: 0.5,
            y: 0.4,
            scale: 1.0,
        }
    }
}

impl ArtPlacement {
    pub fn validate(&self, field: &str) -> PortResult<()> {
        let ok = self.x.is_finite()
            && self.y.is_finite()
            && self.scale.is_finite()
            && (0.0..=1.0).contains(&self.x)
            && (0.0..=1.0).contains(&self.y)
            && self.scale > 0.0
            && self.scale <= 10.0;
        if !ok {
            return Err(PortError::new(
                "bad_placement",
                format!("{field} must have x,y in 0..1 and scale in (0,10]"),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FontAsset {
    pub id: String,
    pub name: String,
    pub family: String,
    /// Horizontal advance in pixels at scale 1.
    pub advance: u32,
    pub line_height: u32,
    pub license: String,
    #[serde(default)]
    pub description: String,
}

impl FontAsset {
    pub fn validate(&self) -> PortResult<()> {
        if !is_slug(&self.id) {
            return Err(PortError::new("bad_font", "font id must be a slug"));
        }
        if self.name.trim().is_empty() {
            return Err(PortError::new("bad_font", "font needs a name"));
        }
        if self.advance == 0 || self.advance > 64 || self.line_height == 0 || self.line_height > 96 {
            return Err(PortError::new(
                "bad_font",
                "font advance/line_height must be within 1..64 / 1..96",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Template {
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default = "default_classic")]
    pub frame_style: String,
    #[serde(default = "default_black")]
    pub border: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub frame: Option<String>,
    #[serde(default)]
    pub title_y: Option<i32>,
    #[serde(default)]
    pub art_box: Option<Rect>,
    #[serde(default)]
    pub text_box: Option<Rect>,
    #[serde(default)]
    pub accent: Option<String>,
    #[serde(default)]
    pub font: Option<String>,
    #[serde(default)]
    pub built_in: bool,
}

impl Template {
    pub fn validate(&self) -> PortResult<()> {
        if self.name.trim().is_empty() {
            return Err(PortError::new("bad_template", "template needs a name"));
        }
        if !matches!(self.frame_style.as_str(), "classic" | "modern") {
            return Err(PortError::new(
                "bad_template",
                format!(
                    "template frame_style `{}` must be classic or modern",
                    self.frame_style
                ),
            ));
        }
        if !matches!(
            self.border.as_str(),
            "black" | "white" | "silver" | "gold" | "borderless"
        ) {
            return Err(PortError::new(
                "bad_template",
                format!(
                    "template border `{}` must be black, white, silver, gold or borderless",
                    self.border
                ),
            ));
        }
        if let Some(frame) = &self.frame {
            Frame::parse(frame)?;
        }
        if let Some(accent) = &self.accent {
            parse_hex_color(accent)?;
        }
        if let Some(font) = &self.font {
            if !is_slug(font) {
                return Err(PortError::new(
                    "bad_template",
                    "template font must be a font id slug",
                ));
            }
        }
        if let Some(t) = self.title_y {
            if !(0..=400).contains(&t) {
                return Err(PortError::new(
                    "bad_template",
                    "template title_y must be within 0..400",
                ));
            }
        }
        for (name, rect) in [("art_box", &self.art_box), ("text_box", &self.text_box)] {
            if let Some(r) = rect {
                if r.w <= 0
                    || r.h <= 0
                    || r.x < 0
                    || r.y < 0
                    || r.x + r.w > CARD_W as i32
                    || r.y + r.h > CARD_H as i32
                {
                    return Err(PortError::new(
                        "bad_template",
                        format!("template {name} must fit inside 745x1040 with positive size"),
                    ));
                }
            }
        }
        Ok(())
    }
}

/// One face of a double-faced card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct SideSpec {
    pub name: String,
    #[serde(default)]
    pub mana_cost: String,
    #[serde(default)]
    pub type_line: String,
    #[serde(default)]
    pub rules_text: String,
    #[serde(default)]
    pub power: Option<String>,
    #[serde(default)]
    pub toughness: Option<String>,
    #[serde(default)]
    pub loyalty: Option<String>,
    #[serde(default)]
    pub defense: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CardSpec {
    pub name: String,
    #[serde(default)]
    pub mana_cost: String,
    #[serde(default)]
    pub type_line: String,
    #[serde(default)]
    pub rules_text: String,
    #[serde(default)]
    pub power: Option<String>,
    #[serde(default)]
    pub toughness: Option<String>,
    #[serde(default)]
    pub loyalty: Option<String>,
    #[serde(default)]
    pub defense: Option<String>,
    /// common | uncommon | rare | mythic
    #[serde(default = "default_rarity")]
    pub rarity: String,
    #[serde(default)]
    pub set_code: String,
    #[serde(default)]
    pub collector_number: String,
    #[serde(default)]
    pub artist: String,
    /// Short text set-symbol badge (upload/artwork set symbols are out of scope).
    #[serde(default)]
    pub set_symbol: Option<String>,
    /// creature | instant | sorcery | enchantment | artifact | planeswalker | land | battle | dfc | token | saga
    #[serde(default = "default_frame")]
    pub frame: String,
    /// classic | modern
    #[serde(default = "default_classic")]
    pub frame_style: String,
    /// black | white | silver | gold | borderless
    #[serde(default = "default_black")]
    pub border: String,
    #[serde(default)]
    pub watermark: Option<String>,
    /// Base colour for the clean-room procedural art box (`#rrggbb` or `#rgb`).
    #[serde(default)]
    pub art_color: Option<String>,
    /// Seeds the procedural art; defaults to a hash of the card name.
    #[serde(default)]
    pub art_seed: Option<u64>,
    /// User-supplied artwork as a `data:image/png` or `data:image/svg+xml` URL.
    #[serde(default)]
    pub art_data_url: Option<String>,
    #[serde(default)]
    pub art_placement: ArtPlacement,
    /// User-supplied watermark image as a `data:image/png` or `data:image/svg+xml` URL.
    #[serde(default)]
    pub watermark_data_url: Option<String>,
    #[serde(default)]
    pub watermark_placement: ArtPlacement,
    /// Optional template slug (the built-in matching the frame/style is used when absent).
    #[serde(default)]
    pub template: Option<String>,
    /// Optional font asset id (defaults to port-sans).
    #[serde(default)]
    pub font: Option<String>,
    #[serde(default)]
    pub foil: bool,
    #[serde(default)]
    pub nyx: bool,
    #[serde(default)]
    pub miracle: bool,
    #[serde(default = "default_rare_stamp")]
    pub rare_stamp: bool,
    /// The back face; required when `frame == "dfc"`.
    #[serde(default)]
    pub back: Option<Box<SideSpec>>,
    /// For tokens: what this token is a copy of (flavour line only).
    #[serde(default)]
    pub token_of: Option<String>,
}

fn default_frame() -> String {
    "creature".to_string()
}

impl Default for CardSpec {
    fn default() -> CardSpec {
        CardSpec {
            name: String::new(),
            mana_cost: String::new(),
            type_line: String::new(),
            rules_text: String::new(),
            power: None,
            toughness: None,
            loyalty: None,
            defense: None,
            rarity: default_rarity(),
            set_code: String::new(),
            collector_number: String::new(),
            artist: String::new(),
            set_symbol: None,
            frame: default_frame(),
            frame_style: default_classic(),
            border: default_black(),
            watermark: None,
            art_color: None,
            art_seed: None,
            art_data_url: None,
            art_placement: ArtPlacement::default(),
            watermark_data_url: None,
            watermark_placement: ArtPlacement {
                x: 0.5,
                y: 0.78,
                scale: 1.0,
            },
            template: None,
            font: None,
            foil: false,
            nyx: false,
            miracle: false,
            rare_stamp: true,
            back: None,
            token_of: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Frame {
    #[default]
    Creature,
    Instant,
    Sorcery,
    Enchantment,
    Artifact,
    Planeswalker,
    Land,
    Battle,
    Dfc,
    Token,
    Saga,
}

impl Frame {
    pub fn as_str(&self) -> &'static str {
        match self {
            Frame::Creature => "creature",
            Frame::Instant => "instant",
            Frame::Sorcery => "sorcery",
            Frame::Enchantment => "enchantment",
            Frame::Artifact => "artifact",
            Frame::Planeswalker => "planeswalker",
            Frame::Land => "land",
            Frame::Battle => "battle",
            Frame::Dfc => "dfc",
            Frame::Token => "token",
            Frame::Saga => "saga",
        }
    }

    pub fn parse(s: &str) -> PortResult<Frame> {
        match s.trim().to_ascii_lowercase().as_str() {
            "creature" => Ok(Frame::Creature),
            "instant" => Ok(Frame::Instant),
            "sorcery" => Ok(Frame::Sorcery),
            "enchantment" => Ok(Frame::Enchantment),
            "artifact" => Ok(Frame::Artifact),
            "planeswalker" => Ok(Frame::Planeswalker),
            "land" => Ok(Frame::Land),
            "battle" => Ok(Frame::Battle),
            "dfc" => Ok(Frame::Dfc),
            "token" => Ok(Frame::Token),
            "saga" => Ok(Frame::Saga),
            other => Err(PortError::new(
                "bad_frame",
                format!("frame `{other}` is not one of creature, instant, sorcery, enchantment, artifact, planeswalker, land, battle, dfc, token, saga"),
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum FrameStyle {
    #[default]
    Classic,
    Modern,
}

impl FrameStyle {
    pub fn parse(s: &str) -> PortResult<FrameStyle> {
        match s.trim().to_ascii_lowercase().as_str() {
            "classic" => Ok(FrameStyle::Classic),
            "modern" => Ok(FrameStyle::Modern),
            other => Err(PortError::new(
                "bad_frame_style",
                format!("frame_style `{other}` must be classic or modern"),
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Border {
    #[default]
    Black,
    White,
    Silver,
    Gold,
    Borderless,
}

impl Border {
    pub fn parse(s: &str) -> PortResult<Border> {
        match s.trim().to_ascii_lowercase().as_str() {
            "black" => Ok(Border::Black),
            "white" => Ok(Border::White),
            "silver" => Ok(Border::Silver),
            "gold" => Ok(Border::Gold),
            "borderless" => Ok(Border::Borderless),
            other => Err(PortError::new(
                "bad_border",
                format!("border `{other}` must be black, white, silver, gold or borderless"),
            )),
        }
    }
}

/// One parsed mana symbol: generic, colour, X, hybrid, phyrexian or energy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManaSymbol {
    Generic(u32),
    Color(char),
    X,
    Hybrid(char, char),
    Phyrexian(char),
    Energy,
}

impl ManaSymbol {
    pub fn cmc(&self) -> u32 {
        match self {
            ManaSymbol::Generic(n) => *n,
            ManaSymbol::Color(_) | ManaSymbol::Hybrid(_, _) | ManaSymbol::Phyrexian(_) => 1,
            ManaSymbol::X | ManaSymbol::Energy => 0,
        }
    }

    pub fn colors(&self) -> Vec<char> {
        match self {
            ManaSymbol::Color(c) | ManaSymbol::Phyrexian(c) => vec![*c],
            ManaSymbol::Hybrid(a, b) => vec![*a, *b]
                .into_iter()
                .filter(|c| "WUBRG".contains(*c))
                .collect(),
            _ => Vec::new(),
        }
    }

    pub fn label(&self) -> String {
        match self {
            ManaSymbol::Generic(n) => n.to_string(),
            ManaSymbol::Color(c) => c.to_string(),
            ManaSymbol::X => "X".to_string(),
            ManaSymbol::Hybrid(a, b) => format!("{a}/{b}"),
            ManaSymbol::Phyrexian(c) => format!("{c}/P"),
            ManaSymbol::Energy => "E".to_string(),
        }
    }

    pub fn symbol_id(&self) -> String {
        match self {
            ManaSymbol::Generic(n) => format!("{n}"),
            ManaSymbol::Color(c) => c.to_string(),
            ManaSymbol::X => "X".to_string(),
            ManaSymbol::Hybrid(a, b) => format!("{a}/{b}"),
            ManaSymbol::Phyrexian(c) => format!("{c}/P"),
            ManaSymbol::Energy => "E".to_string(),
        }
    }
}

/// Parse a brace-form mana cost. Refuses unbalanced braces, unknown letters and empty symbols
/// with `bad_mana_cost`.
pub fn parse_mana_cost(cost: &str) -> PortResult<Vec<ManaSymbol>> {
    let mut out = Vec::new();
    let mut i = 0;
    let mut symbol = String::new();
    while i < cost.len() {
        let ch = cost[i..].chars().next().unwrap();
        match ch {
            '{' => {
                if !symbol.is_empty() {
                    return Err(PortError::new(
                        "bad_mana_cost",
                        format!(
                            "`{cost}`: `{symbol}` is outside braces; write every symbol as {{...}}"
                        ),
                    ));
                }
                i += 1;
                let mut inner = String::new();
                loop {
                    let Some(c) = cost[i..].chars().next() else {
                        return Err(PortError::new(
                            "bad_mana_cost",
                            format!("`{cost}`: unclosed `{{`"),
                        ));
                    };
                    if c == '}' {
                        i += 1;
                        break;
                    }
                    inner.push(c);
                    i += c.len_utf8();
                }
                out.push(parse_symbol(&inner, cost)?);
            }
            ' ' | '\t' => i += 1,
            _ => {
                symbol.push(ch);
                i += ch.len_utf8();
            }
        }
    }
    if !symbol.is_empty() {
        return Err(PortError::new(
            "bad_mana_cost",
            format!("`{cost}`: `{symbol}` is outside braces; write every symbol as {{...}}"),
        ));
    }
    Ok(out)
}

fn parse_symbol(inner: &str, whole: &str) -> PortResult<ManaSymbol> {
    let s = inner.trim().to_ascii_uppercase();
    if s.is_empty() {
        return Err(PortError::new(
            "bad_mana_cost",
            format!("`{whole}`: empty {{}}"),
        ));
    }
    if let Ok(n) = s.parse::<u32>() {
        return Ok(ManaSymbol::Generic(n));
    }
    if s == "X" {
        return Ok(ManaSymbol::X);
    }
    if s == "E" {
        return Ok(ManaSymbol::Energy);
    }
    let valid = |c: char| "WUBRGC".contains(c);
    if s.chars().count() == 1 && valid(s.chars().next().unwrap()) {
        return Ok(ManaSymbol::Color(s.chars().next().unwrap()));
    }
    if let Some((a, b)) = s.split_once('/') {
        let ac: Vec<char> = a.chars().collect();
        let bc: Vec<char> = b.chars().collect();
        if ac.len() == 1 && bc.len() == 1 {
            let a_ch = ac[0];
            let b_ch = bc[0];
            if b_ch == 'P' && "WUBRG".contains(a_ch) {
                return Ok(ManaSymbol::Phyrexian(a_ch));
            }
            let a_ok = valid(a_ch) || a_ch.is_ascii_digit();
            let b_ok = valid(b_ch) || b_ch.is_ascii_digit();
            if a_ok && b_ok {
                return Ok(ManaSymbol::Hybrid(a_ch, b_ch));
            }
        }
    }
    Err(PortError::new(
        "bad_mana_cost",
        format!(
            "`{whole}`: `{{{inner}}}` is not a mana symbol (use {{1}}..N, {{W}} {{U}} {{B}} {{R}} {{G}} {{C}}, {{X}}, {{E}}, phyrexian like {{W/P}}, or hybrid like {{W/U}}, {{2/R}})"
        ),
    ))
}

/// The complete clean-room mana symbol catalog exposed over CLI/HTTP.
pub fn mana_symbol_catalog() -> Vec<serde_json::Value> {
    use serde_json::json;
    let mut out = Vec::new();
    for c in ['W', 'U', 'B', 'R', 'G', 'C'] {
        out.push(json!({
            "id": c.to_string(),
            "label": c.to_string(),
            "kind": "color",
            "cost": format!("{{{c}}}"),
            "colors": [c.to_string()]
        }));
    }
    out.push(json!({"id":"X","label":"X","kind":"variable","cost":"{X}","colors":[]}));
    out.push(json!({"id":"E","label":"E","kind":"energy","cost":"{E}","colors":[]}));
    for n in 0..=20u32 {
        out.push(json!({
            "id": n.to_string(),
            "label": n.to_string(),
            "kind": "generic",
            "cost": format!("{{{n}}}"),
            "colors": []
        }));
    }
    let hybrids = [
        ("W", "U"), ("W", "B"), ("U", "B"), ("U", "R"), ("B", "R"), ("B", "G"), ("R", "G"),
        ("R", "W"), ("G", "W"), ("G", "U"), ("2", "W"), ("2", "U"), ("2", "B"), ("2", "R"),
        ("2", "G"),
    ];
    for (a, b) in hybrids {
        out.push(json!({
            "id": format!("{a}/{b}"),
            "label": format!("{a}/{b}"),
            "kind": "hybrid",
            "cost": format!("{{{a}/{b}}}"),
            "colors": [a.to_string(), b.to_string()]
        }));
    }
    for c in ['W', 'U', 'B', 'R', 'G'] {
        out.push(json!({
            "id": format!("{c}/P"),
            "label": format!("{c}/P"),
            "kind": "phyrexian",
            "cost": format!("{{{c}/P}}"),
            "colors": [c.to_string()]
        }));
    }
    out
}

/// Render a standalone mana symbol SVG (used by the symbol catalog/UI).
pub fn mana_symbol_svg(symbol: &str) -> PortResult<String> {
    let sym = parse_symbol(symbol.trim_matches(|c| c == '{' || c == '}'), &format!("{{{symbol}}}"))?;
    let col = render::pip_color(&sym);
    let hexcol = format!("#{:02x}{:02x}{:02x}", col[0], col[1], col[2]);
    let fg = if render::luma(col) < 140 { "#ffffff" } else { "#1c1c1e" };
    let label = escape_xml(&sym.label());
    let border = format!("#{:02x}{:02x}{:02x}", render::shade(col, -0.45)[0], render::shade(col, -0.45)[1], render::shade(col, -0.45)[2]);
    Ok(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"64\" height=\"64\" viewBox=\"0 0 64 64\" data-symbol=\"{}\"><circle cx=\"32\" cy=\"32\" r=\"30\" fill=\"{border}\"/><circle cx=\"32\" cy=\"32\" r=\"27\" fill=\"{hexcol}\"/><text x=\"32\" y=\"41\" text-anchor=\"middle\" font-family=\"monospace\" font-size=\"22\" font-weight=\"700\" fill=\"{fg}\">{label}</text></svg>\n",
        escape_xml(&sym.symbol_id())
    ))
}

impl CardSpec {
    pub fn frame_enum(&self) -> PortResult<Frame> {
        Frame::parse(&self.frame)
    }

    pub fn style_enum(&self) -> PortResult<FrameStyle> {
        FrameStyle::parse(&self.frame_style)
    }

    pub fn border_enum(&self) -> PortResult<Border> {
        Border::parse(&self.border)
    }

    /// Total mana value: numbers add their value, every other pip counts 1, X/energy count 0.
    pub fn cmc(&self) -> u32 {
        parse_mana_cost(&self.mana_cost)
            .map(|syms| syms.iter().map(|s| s.cmc()).sum())
            .unwrap_or(0)
    }

    pub fn colors(&self) -> Vec<char> {
        let mut out: Vec<char> = Vec::new();
        if let Ok(syms) = parse_mana_cost(&self.mana_cost) {
            for s in &syms {
                for c in s.colors() {
                    if !out.contains(&c) {
                        out.push(c);
                    }
                }
            }
        }
        if matches!(Frame::parse(&self.frame), Ok(Frame::Land)) {
            for l in ["Plains", "Island", "Swamp", "Mountain", "Forest"] {
                if self
                    .type_line
                    .to_ascii_lowercase()
                    .contains(&l.to_ascii_lowercase())
                {
                    let c = match l {
                        "Plains" => 'W',
                        "Island" => 'U',
                        "Swamp" => 'B',
                        "Mountain" => 'R',
                        _ => 'G',
                    };
                    if !out.contains(&c) {
                        out.push(c);
                    }
                }
            }
        }
        out.sort_by_key(|c| "WUBRG".find(*c).unwrap_or(9));
        out
    }

    /// Refuse incomplete or malformed specs by name before rendering or storing.
    pub fn validate(&self) -> PortResult<()> {
        if self.name.trim().is_empty() {
            return Err(PortError::new("missing_name", "a card needs a name"));
        }
        if self.type_line.trim().is_empty() {
            return Err(PortError::new(
                "missing_type_line",
                "a card needs a type line",
            ));
        }
        parse_mana_cost(&self.mana_cost)?;
        if !matches!(
            self.rarity.as_str(),
            "common" | "uncommon" | "rare" | "mythic"
        ) {
            return Err(PortError::new(
                "bad_rarity",
                format!(
                    "rarity `{}` must be common, uncommon, rare or mythic",
                    self.rarity
                ),
            ));
        }
        let frame = Frame::parse(&self.frame)?;
        FrameStyle::parse(&self.frame_style)?;
        Border::parse(&self.border)?;
        if let Some(c) = &self.art_color {
            parse_hex_color(c)?;
        }
        self.art_placement.validate("art_placement")?;
        self.watermark_placement.validate("watermark_placement")?;
        if let Some(url) = &self.art_data_url {
            validate_image_data_url(url, "art_data_url")?;
        }
        if let Some(url) = &self.watermark_data_url {
            validate_image_data_url(url, "watermark_data_url")?;
        }
        if let Some(tpl) = &self.template {
            if !is_slug(tpl) {
                return Err(PortError::new(
                    "bad_template_ref",
                    "template reference must be a slug",
                ));
            }
        }
        if let Some(font) = &self.font {
            if !is_slug(font) {
                return Err(PortError::new(
                    "bad_font_ref",
                    "font reference must be a slug",
                ));
            }
        }
        match frame {
            Frame::Creature => {
                if self.power.is_none() || self.toughness.is_none() {
                    return Err(PortError::new(
                        "missing_power_toughness",
                        "a creature needs both power and toughness",
                    ));
                }
            }
            Frame::Planeswalker => {
                if self.loyalty.is_none() {
                    return Err(PortError::new(
                        "missing_loyalty",
                        "a planeswalker needs starting loyalty",
                    ));
                }
            }
            Frame::Battle => {
                if self.defense.is_none() {
                    return Err(PortError::new(
                        "missing_defense",
                        "a battle needs defense",
                    ));
                }
            }
            Frame::Saga => {
                if self.rules_text.trim().is_empty() {
                    return Err(PortError::new(
                        "missing_chapters",
                        "a saga needs at least one chapter line in rules_text (one chapter per line)",
                    ));
                }
            }
            Frame::Dfc => {
                let Some(back) = &self.back else {
                    return Err(PortError::new(
                        "missing_back",
                        "a double-faced card needs a `back` side",
                    ));
                };
                if back.name.trim().is_empty() || back.type_line.trim().is_empty() {
                    return Err(PortError::new(
                        "missing_back",
                        "the back side needs a name and a type line",
                    ));
                }
                if back.power.is_some() != back.toughness.is_some() {
                    return Err(PortError::new(
                        "missing_power_toughness",
                        "the back side has only one of power/toughness",
                    ));
                }
            }
            _ => {}
        }
        Ok(())
    }
}

/// Parse `#rrggbb` (or `#rgb`) into an RGB triple.
pub fn parse_hex_color(s: &str) -> PortResult<[u8; 3]> {
    let h = s.trim().trim_start_matches('#');
    let bad = || {
        PortError::new(
            "bad_colour",
            format!("colour `{s}` must be #rrggbb (or #rgb)"),
        )
    };
    let hex = |s: &str| -> PortResult<u8> { u8::from_str_radix(s, 16).map_err(|_| bad()) };
    match h.len() {
        6 => Ok([hex(&h[0..2])?, hex(&h[2..4])?, hex(&h[4..6])?]),
        3 => Ok([
            hex(&h[0..1])? * 17,
            hex(&h[1..2])? * 17,
            hex(&h[2..3])? * 17,
        ]),
        _ => Err(bad()),
    }
}

pub fn is_slug(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !s.starts_with('-')
        && !s.ends_with('-')
}

pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        out = format!("card-{:08x}", fnv1a(name) as u32);
    }
    if out.len() > 48 {
        out.truncate(48);
        while out.ends_with('-') {
            out.pop();
        }
    }
    out
}

/// Deterministic FNV-1a 64-bit hash (used for seeds and non-cryptographic ids).
pub fn fnv1a(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

pub fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// Parse and validate an uploaded image data URL (PNG or SVG only; no remote URLs).
pub fn validate_image_data_url(url: &str, field: &str) -> PortResult<(String, Vec<u8>)> {
    let Some(rest) = url.strip_prefix("data:") else {
        return Err(PortError::new(
            "bad_art_image",
            format!("{field} must be a data: URL (remote URLs are refused)"),
        ));
    };
    let Some((meta, data)) = rest.split_once(',') else {
        return Err(PortError::new(
            "bad_art_image",
            format!("{field} is not a valid data URL"),
        ));
    };
    let mime = meta.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    if mime != "image/png" && mime != "image/svg+xml" {
        return Err(PortError::new(
            "bad_art_image",
            format!("{field} mime `{mime}` must be image/png or image/svg+xml"),
        ));
    }
    let bytes = if meta.split(';').any(|p| p.eq_ignore_ascii_case("base64")) {
        b64_decode(data).map_err(|e| PortError::new("bad_art_image", format!("{field}: {e}")))?
    } else {
        data.as_bytes().to_vec()
    };
    if bytes.is_empty() {
        return Err(PortError::new(
            "bad_art_image",
            format!("{field} payload is empty"),
        ));
    }
    if mime == "image/png" && bytes.len() < 8 {
        return Err(PortError::new(
            "bad_art_image",
            format!("{field} PNG payload is truncated"),
        ));
    }
    Ok((mime, bytes))
}

pub fn data_url_mime(url: &str) -> Option<String> {
    let rest = url.strip_prefix("data:")?;
    let (meta, _) = rest.split_once(',')?;
    Some(meta.split(';').next().unwrap_or("").trim().to_ascii_lowercase())
}

pub fn b64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    let mut i = 0;
    while i < bytes.len() {
        let b0 = bytes[i] as u32;
        let b1 = if i + 1 < bytes.len() { bytes[i + 1] as u32 } else { 0 };
        let b2 = if i + 2 < bytes.len() { bytes[i + 2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        if i + 1 < bytes.len() {
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if i + 2 < bytes.len() {
            out.push(TABLE[(n & 63) as usize] as char);
        } else {
            out.push('=');
        }
        i += 3;
    }
    out
}

pub fn b64_decode(s: &str) -> Result<Vec<u8>, String> {
    let mut vals: Vec<u8> = Vec::new();
    let mut pad = 0usize;
    for ch in s.chars() {
        if ch.is_whitespace() {
            continue;
        }
        if ch == '=' {
            pad += 1;
            vals.push(0);
            continue;
        }
        if pad > 0 {
            return Err("base64 padding appeared before the end".into());
        }
        let v = match ch {
            'A'..='Z' => ch as u8 - b'A',
            'a'..='z' => ch as u8 - b'a' + 26,
            '0'..='9' => ch as u8 - b'0' + 52,
            '+' => 62,
            '/' => 63,
            other => return Err(format!("invalid base64 character `{other}`")),
        };
        vals.push(v);
    }
    if vals.len() % 4 != 0 || pad > 2 {
        return Err("invalid base64 length/padding".into());
    }
    let mut out = Vec::new();
    let full_chunks = vals.len() / 4;
    for (ci, chunk) in vals.chunks(4).enumerate() {
        let n = ((chunk[0] as u32) << 18)
            | ((chunk[1] as u32) << 12)
            | ((chunk[2] as u32) << 6)
            | chunk[3] as u32;
        out.push((n >> 16) as u8);
        if ci + 1 == full_chunks && pad >= 2 {
            continue;
        }
        out.push((n >> 8) as u8);
        if ci + 1 == full_chunks && pad == 1 {
            continue;
        }
        out.push(n as u8);
    }
    Ok(out)
}

/// Wrap `text` to `max_chars` per line, honouring explicit newlines and splitting long words.
pub fn wrap_lines(text: &str, max_chars: usize) -> Vec<String> {
    let max_chars = max_chars.max(1);
    let mut lines: Vec<String> = Vec::new();
    if text.is_empty() {
        return lines;
    }
    for para in text.split('\n') {
        let mut cur = String::new();
        for word in para.split_whitespace() {
            let wlen = word.chars().count();
            if cur.is_empty() {
                if wlen > max_chars {
                    let mut rest: Vec<char> = word.chars().collect();
                    while rest.len() > max_chars {
                        let chunk: String = rest.drain(..max_chars).collect();
                        lines.push(chunk);
                    }
                    cur = rest.into_iter().collect();
                } else {
                    cur = word.to_string();
                }
            } else if cur.chars().count() + 1 + wlen <= max_chars {
                cur.push(' ');
                cur.push_str(word);
            } else {
                lines.push(std::mem::take(&mut cur));
                if wlen > max_chars {
                    let mut rest: Vec<char> = word.chars().collect();
                    while rest.len() > max_chars {
                        let chunk: String = rest.drain(..max_chars).collect();
                        lines.push(chunk);
                    }
                    cur = rest.into_iter().collect();
                } else {
                    cur = word.to_string();
                }
            }
        }
        lines.push(cur);
    }
    lines
}

pub fn fixture_fonts() -> PortResult<Vec<FontAsset>> {
    let fonts: Vec<FontAsset> = serde_json::from_str(FIXTURE_FONTS)
        .map_err(|e| PortError::new("bad_fixture", format!("fonts.json: {e}")))?;
    for f in &fonts {
        f.validate()?;
    }
    Ok(fonts)
}

pub fn fixture_templates() -> PortResult<Vec<Template>> {
    let templates: Vec<Template> = serde_json::from_str(FIXTURE_TEMPLATES)
        .map_err(|e| PortError::new("bad_fixture", format!("templates.json: {e}")))?;
    for t in &templates {
        t.validate()?;
    }
    Ok(templates)
}

pub fn fixture_cards() -> PortResult<Vec<CardSpec>> {
    let cards: Vec<CardSpec> = serde_json::from_str(FIXTURE_CARDS)
        .map_err(|e| PortError::new("bad_fixture", format!("cards.json: {e}")))?;
    for c in &cards {
        c.validate()?;
    }
    Ok(cards)
}

pub fn embedded_fixture_hashes() -> Vec<serde_json::Value> {
    use port_core::sha256_hex;
    use serde_json::json;
    vec![
        json!({"name":"fixtures/cards.json","bytes":FIXTURE_CARDS.len(),"sha256":sha256_hex(FIXTURE_CARDS.as_bytes())}),
        json!({"name":"fixtures/templates.json","bytes":FIXTURE_TEMPLATES.len(),"sha256":sha256_hex(FIXTURE_TEMPLATES.as_bytes())}),
        json!({"name":"fixtures/fonts.json","bytes":FIXTURE_FONTS.len(),"sha256":sha256_hex(FIXTURE_FONTS.as_bytes())}),
    ]
}

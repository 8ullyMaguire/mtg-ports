//! Deterministic clean-room card renderer: 745x1040 software rasterizer (PNG) plus
//! matching SVG output, embedded bitmap font, uploaded PNG/SVG artwork placement,
//! template layout overrides, a tiny PNG codec and an inflate decoder for user PNGs.

use crate::font::{FIRST, GLYPHS, GLYPH_H, GLYPH_W};
use crate::{
    escape_xml, parse_hex_color, parse_mana_cost, validate_image_data_url, wrap_lines,
    ArtPlacement, Border, CardSpec, FontAsset, Frame, FrameStyle, ManaSymbol, PortError, PortResult,
    Rect, SideSpec, Template, CARD_H, CARD_W,
};

pub type Rgb = [u8; 3];

pub fn luma(c: Rgb) -> u32 {
    (299 * c[0] as u32 + 587 * c[1] as u32 + 114 * c[2] as u32) / 1000
}

pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    [
        (a[0] as f32 * (1.0 - t) + b[0] as f32 * t) as u8,
        (a[1] as f32 * (1.0 - t) + b[1] as f32 * t) as u8,
        (a[2] as f32 * (1.0 - t) + b[2] as f32 * t) as u8,
    ]
}

pub fn shade(c: Rgb, t: f32) -> Rgb {
    if t >= 0.0 {
        mix(c, [255, 255, 255], t)
    } else {
        mix(c, [0, 0, 0], -t)
    }
}

pub fn hex_rgb(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

const BLACK: Rgb = [18, 18, 18];
const WHITE: Rgb = [250, 250, 245];
const INK: Rgb = [28, 28, 30];
const PANEL_LIGHT: Rgb = [242, 238, 224];

pub struct RgbImage {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<u8>,
}

pub struct RgbaImage {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
}

// ---------------------------------------------------------------------------
// Font resolution
// ---------------------------------------------------------------------------

pub fn default_font() -> FontAsset {
    FontAsset {
        id: "port-sans".to_string(),
        name: "Port Sans (8x12)".to_string(),
        family: "monospace".to_string(),
        advance: 8,
        line_height: 12,
        license: "DejaVu Sans Mono derived (Bitstream Vera derivative, free to embed)".to_string(),
        description: "Default embedded monospace bitmap glyph asset.".to_string(),
    }
}

pub fn resolve_font(id: Option<&str>) -> PortResult<FontAsset> {
    let Some(id) = id else {
        return Ok(default_font());
    };
    let fonts = crate::fixture_fonts()?;
    fonts
        .into_iter()
        .find(|f| f.id == id)
        .ok_or_else(|| PortError::new("font_not_found", format!("no font asset `{id}`")))
}

fn effective_template<'a>(
    spec: &CardSpec,
    template: Option<&'a Template>,
) -> PortResult<Option<Template>> {
    if template.is_some() {
        return Ok(None);
    }
    let Some(id) = &spec.template else {
        return Ok(None);
    };
    let templates = crate::fixture_templates()?;
    templates
        .into_iter()
        .find(|t| t.id == *id)
        .map(Some)
        .ok_or_else(|| PortError::new("template_not_found", format!("no template `{id}`")))
}

// ---------------------------------------------------------------------------
// Canvas
// ---------------------------------------------------------------------------

struct Canvas {
    w: usize,
    h: usize,
    rgb: Vec<u8>,
    adv: i32,
}

impl Canvas {
    fn new(w: usize, h: usize, fill: Rgb, adv: i32) -> Canvas {
        let mut c = Canvas {
            w,
            h,
            rgb: vec![0; w * h * 3],
            adv: adv.max(1),
        };
        c.fill_rect(0, 0, w as i32, h as i32, fill);
        c
    }

    fn put(&mut self, x: i32, y: i32, c: Rgb, alpha: f32) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return;
        }
        let i = ((y as usize) * self.w + x as usize) * 3;
        if alpha >= 0.999 {
            self.rgb[i] = c[0];
            self.rgb[i + 1] = c[1];
            self.rgb[i + 2] = c[2];
        } else {
            for (k, ch) in c.iter().enumerate() {
                self.rgb[i + k] =
                    (self.rgb[i + k] as f32 * (1.0 - alpha) + *ch as f32 * alpha) as u8;
            }
        }
    }

    fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: Rgb) {
        self.fill_rect_blend(x, y, w, h, c, 1.0);
    }

    fn fill_rect_blend(&mut self, x: i32, y: i32, w: i32, h: i32, c: Rgb, alpha: f32) {
        if w <= 0 || h <= 0 {
            return;
        }
        for yy in y.max(0)..(y + h).min(self.h as i32) {
            for xx in x.max(0)..(x + w).min(self.w as i32) {
                self.put(xx, yy, c, alpha);
            }
        }
    }

    fn stroke_rect(&mut self, x: i32, y: i32, w: i32, h: i32, t: i32, c: Rgb) {
        self.fill_rect(x, y, w, t, c);
        self.fill_rect(x, y + h - t, w, t, c);
        self.fill_rect(x, y, t, h, c);
        self.fill_rect(x + w - t, y, t, h, c);
    }

    fn stroke_rect_blend(&mut self, x: i32, y: i32, w: i32, h: i32, t: i32, c: Rgb, alpha: f32) {
        self.fill_rect_blend(x, y, w, t, c, alpha);
        self.fill_rect_blend(x, y + h - t, w, t, c, alpha);
        self.fill_rect_blend(x, y, t, h, c, alpha);
        self.fill_rect_blend(x + w - t, y, t, h, c, alpha);
    }

    fn fill_circle_blend(&mut self, cx: i32, cy: i32, r: i32, c: Rgb, alpha: f32) {
        if r <= 0 {
            return;
        }
        for yy in (cy - r).max(0)..=(cy + r).min(self.h as i32 - 1) {
            for xx in (cx - r).max(0)..=(cx + r).min(self.w as i32 - 1) {
                let dx = xx - cx;
                let dy = yy - cy;
                if dx * dx + dy * dy <= r * r {
                    self.put(xx, yy, c, alpha);
                }
            }
        }
    }

    fn fill_circle(&mut self, cx: i32, cy: i32, r: i32, c: Rgb) {
        self.fill_circle_blend(cx, cy, r, c, 1.0);
    }

    #[allow(clippy::too_many_arguments)]
    fn glyph(
        &mut self,
        ch: char,
        x: i32,
        y: i32,
        scale: i32,
        c: Rgb,
        alpha: f32,
        shadow: Option<Rgb>,
    ) {
        let folded = match ch {
            '\u{2014}' | '\u{2013}' | '\u{2212}' | '\u{2022}' | '\u{00b7}' => '-',
            '\u{2019}' | '\u{2018}' => '\'',
            '\u{201c}' | '\u{201d}' => '"',
            '\u{2026}' => '.',
            other => other,
        };
        let code = folded as u32;
        let idx = if (FIRST as u32..=126).contains(&code) {
            (code - FIRST as u32) as usize
        } else {
            ('?' as u32 - FIRST as u32) as usize
        };
        let glyph = &GLYPHS[idx];
        let s = scale.max(1);
        for (ry, row) in glyph.iter().enumerate() {
            for rx in 0..GLYPH_W {
                if row & (1 << (7 - rx)) != 0 {
                    let px = x + rx as i32 * s;
                    let py = y + ry as i32 * s;
                    if let Some(sh) = shadow {
                        self.fill_rect(px + s, py + s, s, s, sh);
                    }
                    self.fill_rect_blend(px, py, s, s, c, alpha);
                }
            }
        }
    }

    fn text(&mut self, x: i32, y: i32, text: &str, scale: i32, c: Rgb, shadow: Option<Rgb>) -> i32 {
        let mut cx = x;
        let s = scale.max(1);
        for ch in text.chars() {
            self.glyph(ch, cx, y, s, c, 1.0, shadow);
            cx += self.adv * s;
        }
        cx - x
    }

    fn text_centered(
        &mut self,
        cx_center: i32,
        y: i32,
        text: &str,
        scale: i32,
        c: Rgb,
        shadow: Option<Rgb>,
    ) {
        let w = text_width(text, scale, self.adv);
        self.text(cx_center - w / 2, y, text, scale, c, shadow);
    }

    #[allow(clippy::too_many_arguments)]
    fn text_wrapped(
        &mut self,
        x: i32,
        y: i32,
        max_w: i32,
        text: &str,
        scale: i32,
        c: Rgb,
        line_h: i32,
        max_lines: usize,
    ) -> usize {
        let cell = self.adv * scale.max(1);
        let max_chars = (max_w / cell).max(1) as usize;
        let lines = wrap_lines(text, max_chars);
        let mut drawn = 0;
        for line in lines {
            if drawn >= max_lines {
                break;
            }
            if !line.is_empty() {
                self.text(x, y + drawn as i32 * line_h, &line, scale, c, None);
            }
            drawn += 1;
        }
        drawn
    }
}

pub fn text_width(text: &str, scale: i32, adv: i32) -> i32 {
    text.chars().count() as i32 * adv * scale.max(1)
}

// ---------------------------------------------------------------------------
// Palette & layout
// ---------------------------------------------------------------------------

struct Palette {
    frame: Rgb,
    frame_light: Rgb,
    panel: Rgb,
    title_text: Rgb,
    bar_text: Rgb,
    border: Rgb,
    art_base: Rgb,
}

fn palette(spec: &CardSpec, frame: Frame, border: Border, accent: Option<Rgb>) -> Palette {
    let colors = spec.colors();
    let mut base = match frame {
        Frame::Land => {
            if colors.len() >= 2 {
                [168, 150, 105]
            } else {
                match colors.first() {
                    Some('W') => [226, 214, 178],
                    Some('U') => [92, 132, 162],
                    Some('B') => [110, 100, 96],
                    Some('R') => [182, 128, 102],
                    Some('G') => [128, 156, 112],
                    _ => [158, 140, 112],
                }
            }
        }
        Frame::Artifact | Frame::Token => [176, 182, 188],
        _ => match colors.len() {
            0 => {
                if frame == Frame::Battle {
                    [188, 120, 130]
                } else {
                    [172, 172, 184]
                }
            }
            1 => match colors[0] {
                'W' => [246, 236, 198],
                'U' => [58, 112, 178],
                'B' => [64, 56, 68],
                'R' => [200, 86, 58],
                _ => [124, 166, 108],
            },
            _ => [210, 178, 96],
        },
    };
    if let Some(a) = accent {
        base = mix(base, a, 0.55);
    }
    if spec.miracle {
        base = mix(base, [64, 118, 168], 0.35);
    }
    let border_col = match border {
        Border::Black => BLACK,
        Border::White => [244, 242, 236],
        Border::Silver => [172, 174, 178],
        Border::Gold => [186, 154, 82],
        Border::Borderless => base,
    };
    let title_text = if luma(base) < 150 { WHITE } else { INK };
    let panel = mix(base, PANEL_LIGHT, 0.78);
    let art_base = spec
        .art_color
        .as_deref()
        .and_then(|c| parse_hex_color(c).ok())
        .unwrap_or_else(|| match colors.first() {
            Some('W') => [216, 204, 160],
            Some('U') => [48, 92, 150],
            Some('B') => [58, 48, 62],
            Some('R') => [188, 84, 52],
            Some('G') => [96, 140, 84],
            _ => [140, 132, 150],
        });
    Palette {
        frame: base,
        frame_light: shade(base, 0.16),
        panel,
        title_text,
        bar_text: title_text,
        border: border_col,
        art_base,
    }
}

fn splitmix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

pub fn pip_color(sym: &ManaSymbol) -> Rgb {
    match sym {
        ManaSymbol::Generic(_) => [214, 212, 208],
        ManaSymbol::X => [196, 178, 128],
        ManaSymbol::Energy => [236, 196, 72],
        ManaSymbol::Color(c) | ManaSymbol::Phyrexian(c) => match c {
            'W' => [250, 248, 232],
            'U' => [66, 126, 198],
            'B' => [64, 56, 70],
            'R' => [212, 82, 56],
            'G' => [108, 168, 104],
            _ => [186, 186, 190],
        },
        ManaSymbol::Hybrid(a, b) => {
            let col = |ch: char| -> Rgb {
                match ch {
                    'W' => [250, 248, 232],
                    'U' => [66, 126, 198],
                    'B' => [64, 56, 70],
                    'R' => [212, 82, 56],
                    'G' => [108, 168, 104],
                    _ => [214, 212, 208],
                }
            };
            mix(col(*a), col(*b), 0.5)
        }
    }
}

fn rarity_letter(r: &str) -> &'static str {
    match r {
        "uncommon" => "U",
        "rare" => "R",
        "mythic" => "M",
        _ => "C",
    }
}

fn rarity_color(r: &str) -> Rgb {
    match r {
        "uncommon" => [150, 160, 172],
        "rare" => [206, 176, 78],
        "mythic" => [220, 112, 44],
        _ => [72, 72, 76],
    }
}

fn roman(n: usize) -> String {
    let table = [(10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I")];
    let mut out = String::new();
    let mut v = n.max(1);
    for (num, sym) in table {
        while v >= num {
            out.push_str(sym);
            v -= num;
        }
    }
    out
}

#[derive(Clone)]
struct FaceLayout {
    style_modern: bool,
    is_token: bool,
    is_saga: bool,
    x0: i32,
    w: i32,
    title_y: i32,
    s_title: i32,
    pip_cy: i32,
    pip_r: i32,
    bar_y: i32,
    bar_h: i32,
    art: Rect,
    text: Rect,
    box_w: i32,
    box_h: i32,
    box_x: i32,
    box_y: i32,
}

fn compute_layout(
    spec: &CardSpec,
    frame: Frame,
    style: FrameStyle,
    tpl: Option<&Template>,
    y0: i32,
    height: i32,
    compact: bool,
) -> FaceLayout {
    let x0 = 18;
    let w = CARD_W as i32 - 36;
    let style_modern = style == FrameStyle::Modern && !compact;
    let s_title = if compact { 2 } else { 3 };
    let is_token = frame == Frame::Token;
    let is_saga = frame == Frame::Saga;
    let title_y = y0
        + if compact {
            24
        } else if let Some(t) = tpl.and_then(|t| t.title_y) {
            t
        } else if style_modern {
            30
        } else {
            26
        };
    let pip_cy = title_y + 9 * s_title + 6;
    let pip_r = if compact { 13 } else { 18 };
    let bar_y = if compact {
        y0 + 56
    } else {
        title_y + 16 * s_title + 12
    };
    let bar_h = if compact { 24 } else { 38 };
    let footer_h = if compact { 0 } else { 44 };
    let default_art_top = bar_y + bar_h + 8;
    let default_art_h = if compact {
        120
    } else if is_saga {
        230
    } else {
        330
    };
    let use_tpl_boxes = !compact && y0 == 0;
    let art = if use_tpl_boxes {
        match tpl.and_then(|t| t.art_box.clone()) {
            Some(r) => r,
            None => Rect {
                x: x0 + 14,
                y: default_art_top,
                w: w - 28,
                h: default_art_h,
            },
        }
    } else {
        Rect {
            x: x0 + 14,
            y: default_art_top,
            w: w - 28,
            h: default_art_h,
        }
    };
    let default_text_top = art.y + art.h + 10;
    let text_bottom = y0 + height - footer_h - 14;
    let default_text_h = (text_bottom - default_text_top).max(40);
    let text = if use_tpl_boxes {
        match tpl.and_then(|t| t.text_box.clone()) {
            Some(r) => r,
            None => Rect {
                x: x0 + 14,
                y: default_text_top,
                w: w - 28,
                h: default_text_h,
            },
        }
    } else {
        Rect {
            x: x0 + 14,
            y: default_text_top,
            w: w - 28,
            h: default_text_h,
        }
    };
    let box_w = if compact { 100 } else { 186 };
    let box_h = if compact { 34 } else { 60 };
    let box_x = CARD_W as i32 - 32 - box_w;
    let box_y = text.y + text.h - box_h + 8;
    let _ = spec;
    FaceLayout {
        style_modern,
        is_token,
        is_saga,
        x0,
        w,
        title_y,
        s_title,
        pip_cy,
        pip_r,
        bar_y,
        bar_h,
        art,
        text,
            box_w,
        box_h,
        box_x,
        box_y,
    }
}

struct FaceView<'a> {
    name: &'a str,
    mana_cost: &'a str,
    type_line: &'a str,
    rules_text: &'a str,
    power: Option<&'a str>,
    toughness: Option<&'a str>,
    loyalty: Option<&'a str>,
    defense: Option<&'a str>,
}

impl<'a> From<&'a CardSpec> for FaceView<'a> {
    fn from(s: &'a CardSpec) -> FaceView<'a> {
        FaceView {
            name: &s.name,
            mana_cost: &s.mana_cost,
            type_line: &s.type_line,
            rules_text: &s.rules_text,
            power: s.power.as_deref(),
            toughness: s.toughness.as_deref(),
            loyalty: s.loyalty.as_deref(),
            defense: s.defense.as_deref(),
        }
    }
}

impl<'a> From<&'a SideSpec> for FaceView<'a> {
    fn from(s: &'a SideSpec) -> FaceView<'a> {
        FaceView {
            name: &s.name,
            mana_cost: &s.mana_cost,
            type_line: &s.type_line,
            rules_text: &s.rules_text,
            power: s.power.as_deref(),
            toughness: s.toughness.as_deref(),
            loyalty: s.loyalty.as_deref(),
            defense: s.defense.as_deref(),
        }
    }
}

// ---------------------------------------------------------------------------
// Rendering — shared effective options
// ---------------------------------------------------------------------------

struct Effective<'a> {
    frame: Frame,
    style: FrameStyle,
    border: Border,
    accent: Option<Rgb>,
    tpl: Option<&'a Template>,
    font: FontAsset,
}

fn effective<'a>(
    spec: &CardSpec,
    template: Option<&'a Template>,
    font: Option<&FontAsset>,
    owned_tpl: &'a mut Option<Template>,
) -> PortResult<Effective<'a>> {
    *owned_tpl = effective_template(spec, template)?;
    let tpl = template.or(owned_tpl.as_ref());
    let frame = match tpl.and_then(|t| t.frame.as_deref()) {
        Some(f) => Frame::parse(f)?,
        None => spec.frame_enum()?,
    };
    let style = FrameStyle::parse(tpl.map(|t| t.frame_style.as_str()).unwrap_or(&spec.frame_style))?;
    let border = Border::parse(tpl.map(|t| t.border.as_str()).unwrap_or(&spec.border))?;
    let accent = match tpl.and_then(|t| t.accent.as_deref()) {
        Some(c) => Some(parse_hex_color(c)?),
        None => None,
    };
    let font = match font {
        Some(f) => f.clone(),
        None => {
            let id = spec
                .font
                .as_deref()
                .or_else(|| tpl.and_then(|t| t.font.as_deref()));
            resolve_font(id)?
        }
    };
    Ok(Effective {
        frame,
        style,
        border,
        accent,
        tpl,
        font,
    })
}

// ---------------------------------------------------------------------------
// PNG renderer
// ---------------------------------------------------------------------------

fn draw_art_procedural(c: &mut Canvas, r: Rect, base: Rgb, seed: u64) {
    let (x, y, w, h) = (r.x, r.y, r.w, r.h);
    let mut s = seed;
    let top = shade(base, 0.35);
    let bottom = shade(base, -0.35);
    for yy in 0..h {
        let t = yy as f32 / h.max(1) as f32;
        let row = mix(top, bottom, t);
        c.fill_rect(x, y + yy, w, 1, row);
    }
    let horizon = y + (h as f32 * 0.62) as i32;
    c.fill_rect_blend(x, horizon, w, h - (horizon - y), shade(base, -0.5), 0.35);
    let cx = x + (splitmix(&mut s) % w.max(1) as u64) as i32;
    let cy = y + (h as f32 * 0.30) as i32 + (splitmix(&mut s) % (h as u64 / 6).max(1)) as i32;
    let rad = 26 + (splitmix(&mut s) % 34) as i32;
    let glow = shade(base, 0.65);
    c.fill_circle_blend(cx, cy, rad + 14, glow, 0.35);
    c.fill_circle(cx, cy, rad, glow);
    for i in 0..6 {
        let sx = x + (splitmix(&mut s) % w.max(1) as u64) as i32;
        let sy = horizon - 10 + (splitmix(&mut s) % (h as u64 / 3).max(1)) as i32;
        let sw = 50 + (splitmix(&mut s) % (w as u64 / 3).max(1)) as i32;
        let sh = 24 + (splitmix(&mut s) % (h as u64 / 4).max(1)) as i32;
        let col = if i % 2 == 0 {
            shade(base, -0.55)
        } else {
            shade(base, 0.45)
        };
        c.fill_rect_blend(sx - sw / 2, sy - sh / 2, sw, sh, col, 0.45);
    }
    c.stroke_rect(x, y, w, h, 4, BLACK);
    c.stroke_rect(x + 4, y + 4, w - 8, h - 8, 2, shade(base, 0.5));
}

fn cover_box(box_rect: Rect, img_w: usize, img_h: usize, placement: &ArtPlacement) -> Rect {
    let (iw, ih) = (img_w.max(1) as f32, img_h.max(1) as f32);
    let cover = (box_rect.w as f32 / iw).max(box_rect.h as f32 / ih) * placement.scale;
    let dw = (iw * cover).round().max(1.0) as i32;
    let dh = (ih * cover).round().max(1.0) as i32;
    let cx = box_rect.x + (placement.x * box_rect.w as f32).round() as i32;
    let cy = box_rect.y + (placement.y * box_rect.h as f32).round() as i32;
    Rect {
        x: cx - dw / 2,
        y: cy - dh / 2,
        w: dw,
        h: dh,
    }
}

fn draw_rgba_clipped(c: &mut Canvas, img: &RgbaImage, dest: Rect, clip: Rect, opacity: f32) {
    for py in clip.y.max(0)..(clip.y + clip.h).min(CARD_H as i32) {
        for px in clip.x.max(0)..(clip.x + clip.w).min(CARD_W as i32) {
            if px < dest.x || py < dest.y || px >= dest.x + dest.w || py >= dest.y + dest.h {
                continue;
            }
            let u = ((px - dest.x) as f32 + 0.5) / dest.w as f32;
            let v = ((py - dest.y) as f32 + 0.5) / dest.h as f32;
            let sx = (u * img.w as f32).floor() as i32;
            let sy = (v * img.h as f32).floor() as i32;
            if sx < 0 || sy < 0 || sx >= img.w as i32 || sy >= img.h as i32 {
                continue;
            }
            let i = ((sy as usize) * img.w + sx as usize) * 4;
            let a = img.rgba[i + 3] as f32 / 255.0 * opacity;
            if a > 0.001 {
                let col = [img.rgba[i], img.rgba[i + 1], img.rgba[i + 2]];
                c.put(px, py, col, a);
            }
        }
    }
}

fn decode_png_art(spec: &CardSpec, url: Option<&String>) -> PortResult<Option<(RgbaImage, String)>> {
    let Some(url) = url else {
        return Ok(None);
    };
    let (mime, bytes) = validate_image_data_url(url, "art_data_url")?;
    if mime == "image/svg+xml" {
        return Ok(None);
    }
    let img = decode_png_to_rgba(&bytes).map_err(|e| {
        PortError::new(
            "bad_art_image",
            format!("{}: {e}", spec.name),
        )
    })?;
    Ok(Some((img, mime)))
}

fn draw_uploads_png(
    c: &mut Canvas,
    spec: &CardSpec,
    layout: &FaceLayout,
    draw_art: bool,
) -> PortResult<()> {
    if draw_art {
        if let Some((img, _)) = decode_png_art(spec, spec.art_data_url.as_ref())? {
            let dest = cover_box(layout.art, img.w, img.h, &spec.art_placement);
            draw_rgba_clipped(c, &img, dest, layout.art, 1.0);
        }
    }
    if let Some((img, _)) = decode_png_art(spec, spec.watermark_data_url.as_ref())? {
        let full = Rect {
            x: 0,
            y: 0,
            w: CARD_W as i32,
            h: CARD_H as i32,
        };
        let target_w = (CARD_W as f32 * 0.55 * spec.watermark_placement.scale).round().max(1.0) as i32;
        let target_h =
            ((target_w as f32) * img.h as f32 / img.w.max(1) as f32).round().max(1.0) as i32;
        let cx = (spec.watermark_placement.x * CARD_W as f32).round() as i32;
        let cy = (spec.watermark_placement.y * CARD_H as f32).round() as i32;
        let dest = Rect {
            x: cx - target_w / 2,
            y: cy - target_h / 2,
            w: target_w,
            h: target_h,
        };
        draw_rgba_clipped(c, &img, dest, full, 0.45);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn draw_pips(
    c: &mut Canvas,
    symbols: &[ManaSymbol],
    right_x: i32,
    cy: i32,
    radius: i32,
    adv: i32,
) -> i32 {
    let mut x = right_x;
    for sym in symbols.iter().rev() {
        let cx = x - radius;
        if cx < 210 {
            break;
        }
        let col = pip_color(sym);
        c.fill_circle(cx, cy, radius, shade(col, -0.45));
        c.fill_circle(cx, cy, radius - 2, col);
        let label = sym.label();
        let scale = if label.chars().count() > 1 { 1 } else { 2 };
        let w = text_width(&label, scale, adv);
        let fg = if luma(col) < 140 { WHITE } else { INK };
        c.text(
            cx - w / 2,
            cy - (GLYPH_H as i32 * scale) / 2,
            &label,
            scale,
            fg,
            None,
        );
        x -= radius * 2 + 6;
    }
    x
}

#[allow(clippy::too_many_arguments)]
fn draw_face_png(
    c: &mut Canvas,
    spec: &CardSpec,
    face: &FaceView,
    eff: &Effective,
    pal: &Palette,
    y0: i32,
    height: i32,
    compact: bool,
    is_front: bool,
) -> PortResult<()> {
    let layout = compute_layout(spec, eff.frame, eff.style, eff.tpl, y0, height, compact);
    let adv = eff.font.advance as i32;
    let x0 = layout.x0;
    let w = layout.w;

    // frame body
    c.fill_rect(x0, y0 + 14, w, height - 28, pal.frame);
    for corner in [
        (x0, y0 + 14),
        (x0 + w - 18, y0 + 14),
        (x0, y0 + height - 32),
        (x0 + w - 18, y0 + height - 32),
    ] {
        c.fill_rect(corner.0, corner.1, 18, 18, pal.border);
    }
    if layout.style_modern {
        c.fill_rect(x0, y0 + 14, w, 6, shade(pal.frame, -0.35));
    }

    let symbols = parse_mana_cost(face.mana_cost)?;
    let left_limit = if layout.is_token || symbols.is_empty() {
        CARD_W as i32 - 40
    } else {
        draw_pips(c, &symbols, CARD_W as i32 - 38, layout.pip_cy, layout.pip_r, adv) - 8
    };
    let title = face.name;
    let avail = left_limit - 36;
    let mut scale = layout.s_title;
    while scale > 1 && text_width(title, scale, adv) > avail {
        scale -= 1;
    }
    let shadow = if luma(pal.frame) < 150 {
        Some(shade(pal.frame, -0.55))
    } else {
        None
    };
    c.text(36, layout.title_y, title, scale, pal.title_text, shadow);

    // type line
    c.fill_rect(x0 + 10, layout.bar_y, w - 20, layout.bar_h, pal.frame_light);
    c.fill_rect(x0 + 10, layout.bar_y, w - 20, 2, shade(pal.frame, -0.4));
    let mut type_text = String::new();
    if layout.is_token && !face.type_line.contains("Token") {
        type_text.push_str("Token ");
    }
    type_text.push_str(face.type_line);
    let type_scale = if compact { 1 } else { 2 };
    let bar_limit = if !compact && spec.set_symbol.is_some() {
        CARD_W as i32 - 160
    } else {
        CARD_W as i32 - 80
    };
    let mut t_scale = type_scale;
    while t_scale > 1 && text_width(&type_text, t_scale, adv) > bar_limit - 40 {
        t_scale -= 1;
    }
    c.text(
        40,
        layout.bar_y + (layout.bar_h - GLYPH_H as i32 * t_scale) / 2,
        &type_text,
        t_scale,
        pal.bar_text,
        None,
    );
    if !compact {
        let mut right = CARD_W as i32 - 80;
        if let Some(sym) = &spec.set_symbol {
            let badge = sym.trim();
            if !badge.is_empty() {
                let bw = text_width(badge, 1, adv) + 12;
                c.fill_rect(right - bw, layout.bar_y + 8, bw, 22, shade(pal.frame, -0.35));
                c.text(right - bw + 6, layout.bar_y + 13, badge, 1, WHITE, None);
                right -= bw + 8;
            }
        }
        if spec.rare_stamp && !layout.is_token {
            let cx = right - 14;
            let cy = layout.bar_y + layout.bar_h / 2;
            let rr = 14;
            c.fill_circle(cx, cy, rr, shade(rarity_color(&spec.rarity), -0.5));
            c.fill_circle(cx, cy, rr - 2, rarity_color(&spec.rarity));
            let letter = rarity_letter(&spec.rarity);
            let lw = text_width(letter, 1, adv);
            c.text(
                cx - lw / 2,
                cy - GLYPH_H as i32 / 2,
                letter,
                1,
                if luma(rarity_color(&spec.rarity)) < 120 {
                    WHITE
                } else {
                    INK
                },
                None,
            );
        }
    }

    // art
    let seed = spec.art_seed.unwrap_or_else(|| crate::fnv1a(face.name)) ^ 0x9E37_79B9_7F4A_7C15;
    draw_art_procedural(c, layout.art, pal.art_base, seed);
    if is_front {
        if let Some((img, _)) = decode_png_art(spec, spec.art_data_url.as_ref())? {
            let dest = cover_box(layout.art, img.w, img.h, &spec.art_placement);
            draw_rgba_clipped(c, &img, dest, layout.art, 1.0);
        }
    }

    // text box
    c.fill_rect(layout.text.x, layout.text.y, layout.text.w, layout.text.h, pal.panel);
    c.stroke_rect(
        layout.text.x,
        layout.text.y,
        layout.text.w,
        layout.text.h,
        3,
        shade(pal.frame, -0.45),
    );
    if layout.is_saga {
        let chapters: Vec<&str> = face
            .rules_text
            .split('\n')
            .map(|l| l.trim())
            .filter(|l| !l.is_empty())
            .collect();
        let mut y = layout.text.y + 14;
        let row_h = ((layout.text.h - 20) / chapters.len().max(1) as i32).max(24);
        for (i, ch) in chapters.iter().enumerate() {
            let num = roman(i + 1);
            let nw = text_width(&num, 2, adv);
            let badge_x = layout.x0 + 22;
            c.fill_rect(badge_x, y + 2, nw + 16, 26, shade(pal.frame, -0.35));
            c.text(badge_x + 8, y + 8, &num, 2, WHITE, None);
            c.text_wrapped(
                badge_x + nw + 30,
                y,
                CARD_W as i32 - 14 - 16 - (badge_x + nw + 30),
                ch,
                2,
                INK,
                26,
                2,
            );
            y += row_h;
        }
    } else {
        let scale = if compact { 1 } else { 2 };
        let line_h = if compact { adv + 3 } else { adv * 2 + 6 };
        let max_lines = (layout.text.h / line_h.max(1)).max(1) as usize;
        c.text_wrapped(
            layout.text.x + 14,
            layout.text.y + 14,
            layout.text.w - 28,
            face.rules_text,
            scale,
            INK,
            line_h,
            max_lines,
        );
    }

    // P/T, loyalty or defense
    let badge: Option<(String, Rgb)> = face
        .power
        .zip(face.toughness)
        .map(|(p, t)| (format!("{p}/{t}"), pal.frame))
        .or_else(|| face.loyalty.map(|l| (format!("L {l}"), pal.frame)))
        .or_else(|| face.defense.map(|d| (format!("D {d}"), pal.frame)));
    if let Some((label, col)) = badge {
        c.fill_rect(layout.box_x, layout.box_y, layout.box_w, layout.box_h, shade(col, -0.55));
        c.fill_rect(
            layout.box_x + 2,
            layout.box_y + 2,
            layout.box_w - 4,
            layout.box_h - 4,
            col,
        );
        c.stroke_rect(
            layout.box_x + 6,
            layout.box_y + 6,
            layout.box_w - 12,
            layout.box_h - 12,
            2,
            shade(col, -0.35),
        );
        let scale = if compact { 2 } else { 3 };
        let fg = if luma(col) < 150 { WHITE } else { INK };
        c.text_centered(
            layout.box_x + layout.box_w / 2,
            layout.box_y + (layout.box_h - GLYPH_H as i32 * scale) / 2,
            &label,
            scale,
            fg,
            None,
        );
    }

    // text watermark
    if let Some(wm) = &spec.watermark {
        let wm_scale = if compact { 1 } else { 2 };
        let yy = layout.art.y + layout.art.h - GLYPH_H as i32 * wm_scale - 12;
        c.text_centered(
            CARD_W as i32 / 2,
            yy,
            wm,
            wm_scale,
            WHITE,
            Some(shade(pal.art_base, -0.6)),
        );
    }

    if is_front {
        draw_uploads_png(c, spec, &layout, true)?;
    }

    // collector / footer
    if !compact {
        let collector = if spec.collector_number.trim().is_empty() {
            "000".to_string()
        } else {
            spec.collector_number.trim().to_string()
        };
        let set = if spec.set_code.trim().is_empty() {
            "CUS".to_string()
        } else {
            spec.set_code.trim().to_ascii_uppercase()
        };
        let artist = if spec.artist.trim().is_empty() {
            "Unknown".to_string()
        } else {
            spec.artist.trim().to_string()
        };
        let rarity = spec
            .rarity
            .to_ascii_uppercase()
            .chars()
            .next()
            .map(|c| c.to_string())
            .unwrap_or_else(|| "C".to_string());
        let line = format!("{collector} {rarity} {set} - EN - {artist}");
        let fg = pal.title_text;
        let shadow = if luma(pal.frame) < 150 {
            Some(shade(pal.frame, -0.55))
        } else {
            None
        };
        c.text(36, y0 + height - 40, &line, 1, fg, shadow);
        if let Some(of) = &spec.token_of {
            let t = format!("Token copy of {of}");
            let tw = text_width(&t, 1, adv);
            c.text(CARD_W as i32 - 36 - tw, y0 + height - 40, &t, 1, fg, shadow);
        }
    }

    // optional overlays: miracle banner, nyx border glow
    if spec.miracle && is_front {
        c.fill_rect(18, 0, 200, 22, [220, 190, 96]);
        c.text(28, 5, "MIRACLE", 1, INK, None);
    }
    if spec.nyx && is_front {
        c.stroke_rect_blend(20, 16, CARD_W as i32 - 40, CARD_H as i32 - 32, 6, [94, 72, 170], 0.45);
    }
    Ok(())
}

/// Draw a card spec to an RGB image at 745x1040.
pub fn render_png_image(
    spec: &CardSpec,
    template: Option<&Template>,
    font: Option<&FontAsset>,
) -> PortResult<RgbImage> {
    spec.validate()?;
    let mut owned = None;
    let eff = effective(spec, template, font, &mut owned)?;
    let tpl = eff.tpl;
    let pal = palette(spec, eff.frame, eff.border, eff.accent);
    let adv = eff.font.advance as i32;
    let mut c = Canvas::new(CARD_W, CARD_H, pal.border, adv);
    if eff.frame == Frame::Dfc {
        let Some(back) = &spec.back else {
            return Err(PortError::new(
                "missing_back",
                "a double-faced card needs a `back` side",
            ));
        };
        draw_face_png(
            &mut c,
            spec,
            &FaceView::from(spec),
            &eff,
            &pal,
            0,
            CARD_H as i32 / 2 - 4,
            true,
            true,
        )?;
        let mut back_spec = spec.clone();
        back_spec.name = back.name.clone();
        back_spec.mana_cost = back.mana_cost.clone();
        back_spec.type_line = back.type_line.clone();
        back_spec.rules_text = back.rules_text.clone();
        back_spec.power = back.power.clone();
        back_spec.toughness = back.toughness.clone();
        back_spec.loyalty = back.loyalty.clone();
        back_spec.defense = back.defense.clone();
        back_spec.art_seed = Some(spec.art_seed.unwrap_or_else(|| crate::fnv1a(&spec.name)) ^ 0xA5A5_5A5A);
        let back_pal = palette(&back_spec, eff.frame, eff.border, eff.accent);
        let back_face = FaceView::from(back.as_ref());
        let back_eff = Effective {
            frame: eff.frame,
            style: eff.style,
            border: eff.border,
            accent: eff.accent,
            tpl,
            font: eff.font.clone(),
        };
        draw_face_png(
            &mut c,
            &back_spec,
            &back_face,
            &back_eff,
            &back_pal,
            CARD_H as i32 / 2 + 4,
            CARD_H as i32 / 2 - 4,
            true,
            false,
        )?;
        c.fill_rect(18, CARD_H as i32 / 2 - 5, CARD_W as i32 - 36, 10, BLACK);
        draw_uploads_png(
            &mut c,
            spec,
            &compute_layout(spec, eff.frame, eff.style, None, 0, CARD_H as i32, false),
            true,
        )?;
    } else {
        draw_face_png(
            &mut c,
            spec,
            &FaceView::from(spec),
            &eff,
            &pal,
            0,
            CARD_H as i32,
            false,
            true,
        )?;
    }
    if spec.foil {
        for y in 0..CARD_H {
            for x in 0..CARD_W {
                if ((x + y) % 140) < 24 {
                    c.put(x as i32, y as i32, [245, 240, 210], 0.12);
                }
            }
        }
    }
    Ok(RgbImage {
        w: CARD_W,
        h: CARD_H,
        rgb: c.rgb,
    })
}

/// Render and PNG-encode in one call (byte-stable for the same spec/options).
pub fn render_png(
    spec: &CardSpec,
    template: Option<&Template>,
    font: Option<&FontAsset>,
) -> PortResult<Vec<u8>> {
    let img = render_png_image(spec, template, font)?;
    Ok(encode_png_rgb(img.w, img.h, &img.rgb))
}

// ---------------------------------------------------------------------------
// SVG renderer
// ---------------------------------------------------------------------------

fn svg_art_procedural(out: &mut String, r: &Rect, base: Rgb, seed: u64) {
    let (x, y, w, h) = (r.x, r.y, r.w, r.h);
    let mut s = seed;
    let top = shade(base, 0.35);
    let bottom = shade(base, -0.35);
    out.push_str(&format!(
        "<g data-art=\"procedural\" data-box=\"art\"><rect x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\" fill=\"url(#artgrad)\"/>"
    ));
    // id="artgrad" is defined in the defs with the first face's colours.
    let horizon = y + (h as f32 * 0.62) as i32;
    out.push_str(&format!(
        "<rect x=\"{x}\" y=\"{horizon}\" width=\"{w}\" height=\"{}\" fill=\"{}\" opacity=\"0.35\"/>",
        h - (horizon - y),
        hex_rgb(shade(base, -0.5))
    ));
    let cx = x + (splitmix(&mut s) % w.max(1) as u64) as i32;
    let cy = y + (h as f32 * 0.30) as i32 + (splitmix(&mut s) % (h as u64 / 6).max(1)) as i32;
    let rad = 26 + (splitmix(&mut s) % 34) as i32;
    let glow = shade(base, 0.65);
    out.push_str(&format!(
        "<circle cx=\"{cx}\" cy=\"{cy}\" r=\"{}\" fill=\"{}\" opacity=\"0.35\"/>",
        rad + 14,
        hex_rgb(glow)
    ));
    out.push_str(&format!(
        "<circle cx=\"{cx}\" cy=\"{cy}\" r=\"{rad}\" fill=\"{}\"/>",
        hex_rgb(glow)
    ));
    for i in 0..6 {
        let sx = x + (splitmix(&mut s) % w.max(1) as u64) as i32;
        let sy = horizon - 10 + (splitmix(&mut s) % (h as u64 / 3).max(1)) as i32;
        let sw = 50 + (splitmix(&mut s) % (w as u64 / 3).max(1)) as i32;
        let sh = 24 + (splitmix(&mut s) % (h as u64 / 4).max(1)) as i32;
        let col = if i % 2 == 0 {
            shade(base, -0.55)
        } else {
            shade(base, 0.45)
        };
        out.push_str(&format!(
            "<rect x=\"{}\" y=\"{}\" width=\"{sw}\" height=\"{sh}\" fill=\"{}\" opacity=\"0.45\"/>",
            sx - sw / 2,
            sy - sh / 2,
            hex_rgb(col)
        ));
    }
    out.push_str(&format!(
        "<rect x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\" fill=\"none\" stroke=\"{}\" stroke-width=\"4\"/></g>",
        hex_rgb(BLACK)
    ));
    let _ = (top, bottom);
}

fn svg_uploads(out: &mut String, spec: &CardSpec, art_rect: &Rect) -> PortResult<()> {
    if let Some(url) = &spec.art_data_url {
        let (mime, bytes) = validate_image_data_url(url, "art_data_url")?;
        let (iw, ih) = if mime == "image/png" {
            let img = decode_png_to_rgba(&bytes).map_err(|e| {
                PortError::new("bad_art_image", format!("{}: {e}", spec.name))
            })?;
            (img.w as usize, img.h as usize)
        } else {
            (128, 128)
        };
        let dest = cover_box(*art_rect, iw, ih, &spec.art_placement);
        out.push_str(&format!(
            "<g data-art=\"uploaded\" clip-path=\"url(#artclip)\"><image href=\"{}\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" preserveAspectRatio=\"none\"/></g>",
            escape_xml(url),
            dest.x,
            dest.y,
            dest.w,
            dest.h
        ));
    }
    if let Some(url) = &spec.watermark_data_url {
        let (mime, bytes) = validate_image_data_url(url, "watermark_data_url")?;
        let (iw, ih) = if mime == "image/png" {
            let img = decode_png_to_rgba(&bytes).map_err(|e| {
                PortError::new("bad_art_image", format!("{}: {e}", spec.name))
            })?;
            (img.w as usize, img.h as usize)
        } else {
            (128, 128)
        };
        let target_w = (CARD_W as f32 * 0.55 * spec.watermark_placement.scale).round().max(1.0) as i32;
        let target_h =
            ((target_w as f32) * ih as f32 / iw.max(1) as f32).round().max(1.0) as i32;
        let cx = (spec.watermark_placement.x * CARD_W as f32).round() as i32;
        let cy = (spec.watermark_placement.y * CARD_H as f32).round() as i32;
        out.push_str(&format!(
            "<image data-watermark-image=\"true\" href=\"{}\" x=\"{}\" y=\"{}\" width=\"{target_w}\" height=\"{target_h}\" opacity=\"0.45\" preserveAspectRatio=\"none\"/>",
            escape_xml(url),
            cx - target_w / 2,
            cy - target_h / 2
        ));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn draw_face_svg(
    out: &mut String,
    spec: &CardSpec,
    face: &FaceView,
    eff: &Effective,
    pal: &Palette,
    y0: i32,
    height: i32,
    compact: bool,
    is_front: bool,
) -> PortResult<()> {
    let layout = compute_layout(spec, eff.frame, eff.style, eff.tpl, y0, height, compact);
    let adv = eff.font.advance as i32;
    let x0 = layout.x0;
    let w = layout.w;
    out.push_str(&format!(
        "<g data-face=\"{}\"><rect x=\"{x0}\" y=\"{}\" width=\"{w}\" height=\"{}\" fill=\"{}\"/>",
        if is_front { "front" } else { "back" },
        y0 + 14,
        height - 28,
        hex_rgb(pal.frame)
    ));
    if layout.style_modern {
        out.push_str(&format!(
            "<rect x=\"{x0}\" y=\"{}\" width=\"{w}\" height=\"6\" fill=\"{}\"/>",
            y0 + 14,
            hex_rgb(shade(pal.frame, -0.35))
        ));
    }
    let symbols = parse_mana_cost(face.mana_cost)?;
    let mut left_limit = CARD_W as i32 - 40;
    if !layout.is_token && !symbols.is_empty() {
        let mut x = CARD_W as i32 - 38;
        let mut pips = String::new();
        for sym in symbols.iter().rev() {
            let cx = x - layout.pip_r;
            if cx < 210 {
                break;
            }
            let col = pip_color(sym);
            let label = sym.label();
            let scale = if label.chars().count() > 1 { 1 } else { 2 };
            let tw = text_width(&label, scale, adv);
            let fg = if luma(col) < 140 { WHITE } else { INK };
            pips.push_str(&format!(
                "<g data-mana=\"{}\"><circle cx=\"{cx}\" cy=\"{}\" r=\"{}\" fill=\"{}\"/><circle cx=\"{cx}\" cy=\"{}\" r=\"{}\" fill=\"{}\"/><text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-family=\"{}\" font-size=\"{}\" font-weight=\"700\" fill=\"{}\">{}</text></g>",
                escape_xml(&sym.symbol_id()),
                layout.pip_cy,
                layout.pip_r,
                hex_rgb(shade(col, -0.45)),
                layout.pip_cy,
                layout.pip_r - 2,
                hex_rgb(col),
                cx - tw / 2,
                layout.pip_cy + 5 * scale,
                escape_xml(&eff.font.family),
                11 * scale,
                hex_rgb(fg),
                escape_xml(&label)
            ));
            x -= layout.pip_r * 2 + 6;
        }
        left_limit = x - 8;
        out.push_str(&format!("<g data-mana-cost=\"{}\">{pips}</g>", escape_xml(&face.mana_cost)));
    }
    let title = face.name;
    let avail = left_limit - 36;
    let mut scale = layout.s_title;
    while scale > 1 && text_width(title, scale, adv) > avail {
        scale -= 1;
    }
    let shadow = if luma(pal.frame) < 150 {
        Some(shade(pal.frame, -0.55))
    } else {
        None
    };
    out.push_str(&format!(
        "<text data-field=\"name\" x=\"36\" y=\"{}\" font-family=\"{}\" font-size=\"{}\" font-weight=\"700\" fill=\"{}\"{}>{}</text>",
        layout.title_y + 11 * scale,
        escape_xml(&eff.font.family),
        12 * scale,
        hex_rgb(pal.title_text),
        shadow
            .map(|s| format!(" stroke=\"{}\" stroke-width=\"1\"", hex_rgb(s)))
            .unwrap_or_default(),
        escape_xml(title)
    ));

    // type bar
    out.push_str(&format!(
        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{}\"/>",
        x0 + 10,
        layout.bar_y,
        w - 20,
        layout.bar_h,
        hex_rgb(pal.frame_light)
    ));
    let mut type_text = String::new();
    if layout.is_token && !face.type_line.contains("Token") {
        type_text.push_str("Token ");
    }
    type_text.push_str(face.type_line);
    let type_scale = if compact { 1 } else { 2 };
    let bar_limit = if !compact && spec.set_symbol.is_some() {
        CARD_W as i32 - 160
    } else {
        CARD_W as i32 - 80
    };
    let mut t_scale = type_scale;
    while t_scale > 1 && text_width(&type_text, t_scale, adv) > bar_limit - 40 {
        t_scale -= 1;
    }
    out.push_str(&format!(
        "<text data-field=\"type_line\" x=\"40\" y=\"{}\" font-family=\"{}\" font-size=\"{}\" fill=\"{}\">{}</text>",
        layout.bar_y + (layout.bar_h - GLYPH_H as i32 * t_scale) / 2 + 11 * t_scale,
        escape_xml(&eff.font.family),
        12 * t_scale,
        hex_rgb(pal.bar_text),
        escape_xml(&type_text)
    ));
    if !compact {
        let mut right = CARD_W as i32 - 80;
        if let Some(sym) = &spec.set_symbol {
            let badge = sym.trim();
            if !badge.is_empty() {
                let bw = text_width(badge, 1, adv) + 12;
                out.push_str(&format!(
                    "<g data-field=\"set_symbol\"><rect x=\"{}\" y=\"{}\" width=\"{bw}\" height=\"22\" fill=\"{}\"/><text x=\"{}\" y=\"{}\" font-family=\"{}\" font-size=\"12\" fill=\"#ffffff\">{}</text></g>",
                    right - bw,
                    layout.bar_y + 8,
                    hex_rgb(shade(pal.frame, -0.35)),
                    right - bw + 6,
                    layout.bar_y + 24,
                    escape_xml(&eff.font.family),
                    escape_xml(badge)
                ));
                right -= bw + 8;
            }
        }
        if spec.rare_stamp && !layout.is_token {
            let cx = right - 14;
            let cy = layout.bar_y + layout.bar_h / 2;
            let col = rarity_color(&spec.rarity);
            let letter = rarity_letter(&spec.rarity);
            let fg = if luma(col) < 120 { WHITE } else { INK };
            out.push_str(&format!(
                "<g data-field=\"rarity_stamp\"><circle cx=\"{cx}\" cy=\"{cy}\" r=\"14\" fill=\"{}\"/><circle cx=\"{cx}\" cy=\"{cy}\" r=\"12\" fill=\"{}\"/><text x=\"{cx}\" y=\"{}\" text-anchor=\"middle\" font-family=\"{}\" font-size=\"12\" fill=\"{}\">{letter}</text></g>",
                hex_rgb(shade(col, -0.5)),
                hex_rgb(col),
                cy + 5,
                escape_xml(&eff.font.family),
                hex_rgb(fg)
            ));
        }
    }

    // art
    let seed = spec.art_seed.unwrap_or_else(|| crate::fnv1a(face.name)) ^ 0x9E37_79B9_7F4A_7C15;
    let _ = seed;
    svg_art_procedural(out, &layout.art, pal.art_base, seed);
    if is_front {
        svg_uploads(out, spec, &layout.art)?;
    }

    // text box
    out.push_str(&format!(
        "<rect data-box=\"text\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"3\"/>",
        layout.text.x,
        layout.text.y,
        layout.text.w,
        layout.text.h,
        hex_rgb(pal.panel),
        hex_rgb(shade(pal.frame, -0.45))
    ));
    if layout.is_saga {
        let chapters: Vec<&str> = face
            .rules_text
            .split('\n')
            .map(|l| l.trim())
            .filter(|l| !l.is_empty())
            .collect();
        let mut y = layout.text.y + 14;
        let row_h = ((layout.text.h - 20) / chapters.len().max(1) as i32).max(24);
        for (i, ch) in chapters.iter().enumerate() {
            let num = roman(i + 1);
            let nw = text_width(&num, 2, adv);
            let badge_x = layout.x0 + 22;
            out.push_str(&format!(
                "<rect x=\"{badge_x}\" y=\"{}\" width=\"{}\" height=\"26\" fill=\"{}\"/><text x=\"{}\" y=\"{}\" font-family=\"{}\" font-size=\"24\" fill=\"#ffffff\">{num}</text>",
                y + 2,
                nw + 16,
                hex_rgb(shade(pal.frame, -0.35)),
                badge_x + 8,
                y + 26,
                escape_xml(&eff.font.family)
            ));
            let max_chars = ((CARD_W as i32 - 14 - 16 - (badge_x + nw + 30)) / (adv * 2)).max(1) as usize;
            for (li, line) in wrap_lines(ch, max_chars).into_iter().take(2).enumerate() {
                out.push_str(&format!(
                    "<text data-field=\"rules_text\" x=\"{}\" y=\"{}\" font-family=\"{}\" font-size=\"24\" fill=\"{}\">{}</text>",
                    badge_x + nw + 30,
                    y + 20 + li as i32 * 26,
                    escape_xml(&eff.font.family),
                    hex_rgb(INK),
                    escape_xml(&line)
                ));
            }
            y += row_h;
        }
    } else {
        let scale = if compact { 1 } else { 2 };
        let line_h = if compact { adv + 3 } else { adv * 2 + 6 };
        let max_lines = (layout.text.h / line_h.max(1)).max(1) as usize;
        let max_chars = ((layout.text.w - 28) / (adv * scale)).max(1) as usize;
        for (li, line) in wrap_lines(face.rules_text, max_chars)
            .into_iter()
            .take(max_lines)
            .enumerate()
        {
            out.push_str(&format!(
                "<text data-field=\"rules_text\" x=\"{}\" y=\"{}\" font-family=\"{}\" font-size=\"{}\" fill=\"{}\">{}</text>",
                layout.text.x + 14,
                layout.text.y + 14 + li as i32 * line_h + 11 * scale,
                escape_xml(&eff.font.family),
                12 * scale,
                hex_rgb(INK),
                escape_xml(&line)
            ));
        }
    }

    let badge: Option<(String, Rgb, &str)> = face
        .power
        .zip(face.toughness)
        .map(|(p, t)| (format!("{p}/{t}"), pal.frame, "power_toughness"))
        .or_else(|| face.loyalty.map(|l| (format!("L {l}"), pal.frame, "loyalty")))
        .or_else(|| face.defense.map(|d| (format!("D {d}"), pal.frame, "defense")));
    if let Some((label, col, field)) = badge {
        let scale = if compact { 2 } else { 3 };
        let fg = if luma(col) < 150 { WHITE } else { INK };
        out.push_str(&format!(
            "<g data-field=\"{field}\"><rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{}\"/><rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{}\"/><text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-family=\"{}\" font-size=\"{}\" font-weight=\"700\" fill=\"{}\">{}</text></g>",
            layout.box_x,
            layout.box_y,
            layout.box_w,
            layout.box_h,
            hex_rgb(shade(col, -0.55)),
            layout.box_x + 2,
            layout.box_y + 2,
            layout.box_w - 4,
            layout.box_h - 4,
            hex_rgb(col),
            layout.box_x + layout.box_w / 2,
            layout.box_y + (layout.box_h - GLYPH_H as i32 * scale) / 2 + 11 * scale,
            escape_xml(&eff.font.family),
            12 * scale,
            hex_rgb(fg),
            escape_xml(&label)
        ));
    }

    if let Some(wm) = &spec.watermark {
        let wm_scale = if compact { 1 } else { 2 };
        let yy = layout.art.y + layout.art.h - GLYPH_H as i32 * wm_scale - 12;
        out.push_str(&format!(
            "<text data-field=\"watermark\" x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-family=\"{}\" font-size=\"{}\" font-weight=\"700\" fill=\"#ffffff\" stroke=\"{}\" stroke-width=\"1\">{}</text>",
            CARD_W as i32 / 2,
            yy + 11 * wm_scale,
            escape_xml(&eff.font.family),
            12 * wm_scale,
            hex_rgb(shade(pal.art_base, -0.6)),
            escape_xml(wm)
        ));
    }

    if !compact {
        let collector = if spec.collector_number.trim().is_empty() {
            "000".to_string()
        } else {
            spec.collector_number.trim().to_string()
        };
        let set = if spec.set_code.trim().is_empty() {
            "CUS".to_string()
        } else {
            spec.set_code.trim().to_ascii_uppercase()
        };
        let artist = if spec.artist.trim().is_empty() {
            "Unknown".to_string()
        } else {
            spec.artist.trim().to_string()
        };
        let rarity = spec
            .rarity
            .to_ascii_uppercase()
            .chars()
            .next()
            .map(|c| c.to_string())
            .unwrap_or_else(|| "C".to_string());
        let line = format!("{collector} {rarity} {set} - EN - {artist}");
        out.push_str(&format!(
            "<text data-field=\"collector\" x=\"36\" y=\"{}\" font-family=\"{}\" font-size=\"12\" fill=\"{}\">{}</text>",
            y0 + height - 29,
            escape_xml(&eff.font.family),
            hex_rgb(pal.title_text),
            escape_xml(&line)
        ));
        if let Some(of) = &spec.token_of {
            let t = format!("Token copy of {of}");
            out.push_str(&format!(
                "<text data-field=\"token_of\" x=\"{}\" y=\"{}\" font-family=\"{}\" font-size=\"12\" fill=\"{}\">{}</text>",
                CARD_W as i32 - 36,
                y0 + height - 29,
                escape_xml(&eff.font.family),
                hex_rgb(pal.title_text),
                escape_xml(&t)
            ));
        }
    }
    if spec.miracle && is_front {
        out.push_str(&format!(
            "<g data-overlay=\"miracle\"><rect x=\"18\" y=\"0\" width=\"200\" height=\"22\" fill=\"#d0be60\"/><text x=\"28\" y=\"16\" font-family=\"{}\" font-size=\"12\" fill=\"{}\">MIRACLE</text></g>",
            escape_xml(&eff.font.family),
            hex_rgb(INK)
        ));
    }
    if spec.nyx && is_front {
        out.push_str(&format!(
            "<rect data-overlay=\"nyx\" x=\"20\" y=\"16\" width=\"{}\" height=\"{}\" fill=\"none\" stroke=\"#5e48aa\" stroke-width=\"6\" opacity=\"0.45\"/>",
            CARD_W as i32 - 40,
            CARD_H as i32 - 32
        ));
    }
    out.push_str(&format!(
        "<clipPath id=\"artclip{}\"><rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/></clipPath>",
        if is_front { "f" } else { "b" },
        layout.art.x,
        layout.art.y,
        layout.art.w,
        layout.art.h
    ));
    out.push_str("</g>");
    Ok(())
}

/// Render a card spec to a deterministic SVG string at 745x1040.
pub fn render_svg(
    spec: &CardSpec,
    template: Option<&Template>,
    font: Option<&FontAsset>,
) -> PortResult<String> {
    spec.validate()?;
    let mut owned = None;
    let eff = effective(spec, template, font, &mut owned)?;
    let pal = palette(spec, eff.frame, eff.border, eff.accent);
    let mut out = String::new();
    let template_id = eff
        .tpl
        .map(|t| t.id.clone())
        .or_else(|| spec.template.clone())
        .unwrap_or_else(|| "default".to_string());
    out.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{CARD_W}\" height=\"{CARD_H}\" viewBox=\"0 0 {CARD_W} {CARD_H}\" data-port=\"p36-cardconjurer\" data-frame=\"{}\" data-style=\"{}\" data-border=\"{}\" data-template=\"{}\" data-font=\"{}\">",
        eff.frame.as_str(),
        match eff.style { FrameStyle::Classic => "classic", FrameStyle::Modern => "modern" },
        match eff.border { Border::Black => "black", Border::White => "white", Border::Silver => "silver", Border::Gold => "gold", Border::Borderless => "borderless" },
        escape_xml(&template_id),
        escape_xml(&eff.font.id)
    ));
    out.push_str(&format!(
        "<defs><linearGradient id=\"artgrad\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\"><stop offset=\"0%\" stop-color=\"{}\"/><stop offset=\"100%\" stop-color=\"{}\"/></linearGradient></defs>",
        hex_rgb(shade(pal.art_base, 0.35)),
        hex_rgb(shade(pal.art_base, -0.35))
    ));
    out.push_str(&format!(
        "<rect data-box=\"border\" x=\"0\" y=\"0\" width=\"{CARD_W}\" height=\"{CARD_H}\" fill=\"{}\"/>",
        hex_rgb(pal.border)
    ));
    if eff.frame == Frame::Dfc {
        let Some(back) = &spec.back else {
            return Err(PortError::new(
                "missing_back",
                "a double-faced card needs a `back` side",
            ));
        };
        draw_face_svg(
            &mut out,
            spec,
            &FaceView::from(spec),
            &eff,
            &pal,
            0,
            CARD_H as i32 / 2 - 4,
            true,
            true,
        )?;
        let mut back_spec = spec.clone();
        back_spec.name = back.name.clone();
        back_spec.mana_cost = back.mana_cost.clone();
        back_spec.type_line = back.type_line.clone();
        back_spec.rules_text = back.rules_text.clone();
        back_spec.power = back.power.clone();
        back_spec.toughness = back.toughness.clone();
        back_spec.loyalty = back.loyalty.clone();
        back_spec.defense = back.defense.clone();
        back_spec.art_seed =
            Some(spec.art_seed.unwrap_or_else(|| crate::fnv1a(&spec.name)) ^ 0xA5A5_5A5A);
        let back_pal = palette(&back_spec, eff.frame, eff.border, eff.accent);
        let back_face = FaceView::from(back.as_ref());
        draw_face_svg(
            &mut out,
            &back_spec,
            &back_face,
            &eff,
            &back_pal,
            CARD_H as i32 / 2 + 4,
            CARD_H as i32 / 2 - 4,
            true,
            false,
        )?;
        out.push_str(&format!(
            "<rect data-box=\"dfc-divider\" x=\"18\" y=\"{}\" width=\"{}\" height=\"10\" fill=\"{}\"/>",
            CARD_H as i32 / 2 - 5,
            CARD_W as i32 - 36,
            hex_rgb(BLACK)
        ));
    } else {
        draw_face_svg(
            &mut out,
            spec,
            &FaceView::from(spec),
            &eff,
            &pal,
            0,
            CARD_H as i32,
            false,
            true,
        )?;
    }
    if spec.foil {
        out.push_str(
            "<rect data-overlay=\"foil\" x=\"0\" y=\"0\" width=\"745\" height=\"1040\" fill=\"#f5f0d2\" opacity=\"0.12\"/>",
        );
    }
    out.push_str(&format!(
        "<text data-field=\"attribution\" x=\"4\" y=\"{}\" font-family=\"monospace\" font-size=\"8\" fill=\"#888888\">clean-room P36 render</text>",
        CARD_H as i32 - 3
    ));
    out.push_str("</svg>\n");
    Ok(out)
}

// ---------------------------------------------------------------------------
// PNG encode / decode (zlib stored blocks; inflate for uploaded PNGs)
// ---------------------------------------------------------------------------

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for b in data {
        crc ^= *b as u32;
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    crc ^ 0xffff_ffff
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for byte in data {
        a = (a + *byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

pub fn zlib_store(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let mut i = 0;
    if data.is_empty() {
        out.extend_from_slice(&[0x01, 0x00, 0x00, 0xff, 0xff]);
    }
    while i < data.len() {
        let n = (data.len() - i).min(65535);
        let last = i + n == data.len();
        out.push(if last { 1 } else { 0 });
        out.push((n & 0xff) as u8);
        out.push((n >> 8) as u8);
        let nl = (!(n as u16)) as u16;
        out.push((nl & 0xff) as u8);
        out.push((nl >> 8) as u8);
        out.extend_from_slice(&data[i..i + n]);
        i += n;
    }
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

fn png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_input = Vec::with_capacity(4 + data.len());
    crc_input.extend_from_slice(kind);
    crc_input.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
}

pub fn encode_png_rgb(w: usize, h: usize, rgb: &[u8]) -> Vec<u8> {
    assert_eq!(rgb.len(), w * h * 3);
    let mut raw = Vec::with_capacity(h * (1 + w * 3));
    for y in 0..h {
        raw.push(0);
        raw.extend_from_slice(&rgb[y * w * 3..(y + 1) * w * 3]);
    }
    let idat = zlib_store(&raw);
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    png_chunk(&mut out, b"IHDR", &ihdr);
    png_chunk(&mut out, b"IDAT", &idat);
    png_chunk(&mut out, b"IEND", &[]);
    out
}

struct Bits<'a> {
    data: &'a [u8],
    byte: usize,
    bit: u32,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Bits<'a> {
        Bits {
            data,
            byte: 0,
            bit: 0,
        }
    }
    fn read_bits(&mut self, n: u32) -> Result<u32, String> {
        let mut v = 0u32;
        for i in 0..n {
            if self.byte >= self.data.len() {
                return Err("unexpected end of deflate stream".into());
            }
            let b = ((self.data[self.byte] >> self.bit) & 1) as u32;
            v |= b << i;
            self.bit += 1;
            if self.bit == 8 {
                self.bit = 0;
                self.byte += 1;
            }
        }
        Ok(v)
    }
    fn align(&mut self) {
        if self.bit != 0 {
            self.bit = 0;
            self.byte += 1;
        }
    }
}

type HuffTable = Vec<Vec<(u32, usize)>>;

fn build_huff(lengths: &[u8]) -> Result<HuffTable, String> {
    let mut count = [0u32; 16];
    for &l in lengths {
        if l > 15 {
            return Err("huffman code length > 15".into());
        }
        if l > 0 {
            count[l as usize] += 1;
        }
    }
    let mut next_code = [0u32; 16];
    let mut code = 0u32;
    for bits in 1..=15 {
        code = (code + count[bits - 1]) << 1;
        next_code[bits] = code;
    }
    let mut table: HuffTable = vec![Vec::new(); 16];
    for (sym, &l) in lengths.iter().enumerate() {
        if l > 0 {
            let c = next_code[l as usize];
            next_code[l as usize] += 1;
            table[l as usize].push((c, sym));
        }
    }
    for bucket in table.iter_mut() {
        bucket.sort_by_key(|(c, _)| *c);
    }
    Ok(table)
}

fn decode_huff(br: &mut Bits, table: &HuffTable) -> Result<usize, String> {
    let mut code = 0u32;
    for len in 1..=15 {
        code = (code << 1) | br.read_bits(1)?;
        if let Ok(pos) = table[len].binary_search_by_key(&code, |(c, _)| *c) {
            return Ok(table[len][pos].1);
        }
    }
    Err("invalid huffman code".into())
}

pub fn zlib_inflate(data: &[u8]) -> Result<Vec<u8>, String> {
    if data.len() < 2 {
        return Err("zlib stream too short".into());
    }
    let cmf = data[0];
    let flg = data[1];
    if cmf & 0x0f != 8 {
        return Err("unsupported zlib compression method".into());
    }
    if ((cmf as u16) * 256 + flg as u16) % 31 != 0 {
        return Err("bad zlib header checksum".into());
    }
    if flg & 0x20 != 0 {
        return Err("preset zlib dictionary is unsupported".into());
    }
    let mut br = Bits::new(&data[2..]);
    let mut out: Vec<u8> = Vec::new();
    const LEN_BASE: [usize; 29] = [
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
        131, 163, 195, 227, 258,
    ];
    const LEN_EXTRA: [u32; 29] = [
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
    ];
    const DIST_BASE: [usize; 30] = [
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
        2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
    ];
    const DIST_EXTRA: [u32; 30] = [
        0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
        13, 13,
    ];
    loop {
        let final_block = br.read_bits(1)? == 1;
        let btype = br.read_bits(2)?;
        match btype {
            0 => {
                br.align();
                if br.byte + 4 > br.data.len() {
                    return Err("truncated stored block".into());
                }
                let len = br.data[br.byte] as usize | ((br.data[br.byte + 1] as usize) << 8);
                let nlen = br.data[br.byte + 2] as usize | ((br.data[br.byte + 3] as usize) << 8);
                if len != (!nlen & 0xffff) {
                    return Err("stored block length mismatch".into());
                }
                br.byte += 4;
                if br.byte + len > br.data.len() {
                    return Err("truncated stored block data".into());
                }
                out.extend_from_slice(&br.data[br.byte..br.byte + len]);
                br.byte += len;
            }
            1 | 2 => {
                let (lit_table, dist_table) = if btype == 1 {
                    let mut lit_lens = vec![8u8; 288];
                    for i in 144..256 {
                        lit_lens[i] = 9;
                    }
                    for i in 256..280 {
                        lit_lens[i] = 7;
                    }
                    (build_huff(&lit_lens)?, build_huff(&[5u8; 32])?)
                } else {
                    let hlit = br.read_bits(5)? as usize + 257;
                    let hdist = br.read_bits(5)? as usize + 1;
                    let hclen = br.read_bits(4)? as usize + 4;
                    let order = [
                        16usize, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
                    ];
                    let mut cl_lens = [0u8; 19];
                    for i in 0..hclen {
                        cl_lens[order[i]] = br.read_bits(3)? as u8;
                    }
                    let cl_table = build_huff(&cl_lens)?;
                    let total = hlit + hdist;
                    let mut lengths = Vec::with_capacity(total);
                    while lengths.len() < total {
                        let sym = decode_huff(&mut br, &cl_table)?;
                        match sym {
                            0..=15 => lengths.push(sym as u8),
                            16 => {
                                let prev = *lengths
                                    .last()
                                    .ok_or_else(|| "repeat with no previous length".to_string())?;
                                let repeat = br.read_bits(2)? as usize + 3;
                                for _ in 0..repeat {
                                    lengths.push(prev);
                                }
                            }
                            17 => {
                                let repeat = br.read_bits(3)? as usize + 3;
                                lengths.extend(std::iter::repeat(0).take(repeat));
                            }
                            18 => {
                                let repeat = br.read_bits(7)? as usize + 11;
                                lengths.extend(std::iter::repeat(0).take(repeat));
                            }
                            _ => return Err("bad code-length symbol".into()),
                        }
                    }
                    lengths.truncate(total);
                    let lit_lens = lengths[..hlit].to_vec();
                    let dist_lens = lengths[hlit..].to_vec();
                    if lit_lens.get(256).copied().unwrap_or(0) == 0 {
                        return Err("dynamic block has no end-of-block symbol".into());
                    }
                    (build_huff(&lit_lens)?, build_huff(&dist_lens)?)
                };
                loop {
                    let sym = decode_huff(&mut br, &lit_table)?;
                    if sym < 256 {
                        out.push(sym as u8);
                    } else if sym == 256 {
                        break;
                    } else {
                        let idx = sym - 257;
                        if idx >= LEN_BASE.len() {
                            return Err("bad length symbol".into());
                        }
                        let len = LEN_BASE[idx] + br.read_bits(LEN_EXTRA[idx])? as usize;
                        let dsym = decode_huff(&mut br, &dist_table)?;
                        if dsym >= DIST_BASE.len() {
                            return Err("bad distance symbol".into());
                        }
                        let dist = DIST_BASE[dsym] + br.read_bits(DIST_EXTRA[dsym])? as usize;
                        if dist == 0 || dist > out.len() {
                            return Err("distance beyond output".into());
                        }
                        for _ in 0..len {
                            let b = out[out.len() - dist];
                            out.push(b);
                        }
                    }
                }
            }
            _ => return Err("reserved deflate block type".into()),
        }
        if final_block {
            break;
        }
    }
    Ok(out)
}

pub fn decode_png_to_rgba(bytes: &[u8]) -> Result<RgbaImage, String> {
    if bytes.len() < 8 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
        return Err("not a PNG file".into());
    }
    let mut pos = 8;
    let mut width = 0usize;
    let mut height = 0usize;
    let mut color_type = 0u8;
    let mut idat: Vec<u8> = Vec::new();
    while pos + 8 <= bytes.len() {
        let len = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]])
            as usize;
        let kind = &bytes[pos + 4..pos + 8];
        pos += 8;
        if pos + len + 4 > bytes.len() {
            return Err("truncated PNG chunk".into());
        }
        let data = &bytes[pos..pos + len];
        pos += len + 4; // skip CRC
        match kind {
            b"IHDR" => {
                if len < 13 {
                    return Err("short IHDR".into());
                }
                width = u32::from_be_bytes([data[0], data[1], data[2], data[3]]) as usize;
                height = u32::from_be_bytes([data[4], data[5], data[6], data[7]]) as usize;
                if data[8] != 8 {
                    return Err("only 8-bit PNG uploads are supported".into());
                }
                color_type = data[9];
                if data[12] != 0 {
                    return Err("interlaced PNG uploads are unsupported".into());
                }
            }
            b"IDAT" => idat.extend_from_slice(data),
            b"IEND" => break,
            _ => {}
        }
    }
    if width == 0 || height == 0 {
        return Err("PNG missing IHDR".into());
    }
    if width * height > 4_000_000 {
        return Err("PNG upload is too large".into());
    }
    let channels = match color_type {
        0 => 1,
        2 => 3,
        6 => 4,
        other => return Err(format!("unsupported PNG colour type {other}")),
    };
    let raw = zlib_inflate(&idat)?;
    let stride = width * channels;
    if raw.len() < height * (stride + 1) {
        return Err("PNG pixel data is short".into());
    }
    let mut prev = vec![0u8; stride];
    let mut cur = vec![0u8; stride];
    let mut rgba = vec![0u8; width * height * 4];
    let mut off = 0usize;
    for y in 0..height {
        let filter = raw[off];
        off += 1;
        cur.copy_from_slice(&raw[off..off + stride]);
        off += stride;
        let bpp = channels;
        for i in 0..stride {
            let a = if i >= bpp { cur[i - bpp] } else { 0 } as i32;
            let b = prev[i] as i32;
            let c = if i >= bpp { prev[i - bpp] } else { 0 } as i32;
            let val = cur[i] as i32;
            cur[i] = match filter {
                0 => val as u8,
                1 => (val + a) as u8,
                2 => (val + b) as u8,
                3 => (val + (a + b) / 2) as u8,
                4 => {
                    let p = a + b - c;
                    let pa = (p - a).abs();
                    let pb = (p - b).abs();
                    let pc = (p - c).abs();
                    let pr = if pa <= pb && pa <= pc {
                        a
                    } else if pb <= pc {
                        b
                    } else {
                        c
                    };
                    (val + pr) as u8
                }
                other => return Err(format!("unknown PNG filter {other}")),
            };
        }
        for x in 0..width {
            let o = (y * width + x) * 4;
            let s = x * channels;
            match channels {
                1 => {
                    let g = cur[s];
                    rgba[o] = g;
                    rgba[o + 1] = g;
                    rgba[o + 2] = g;
                    rgba[o + 3] = 255;
                }
                3 => {
                    rgba[o] = cur[s];
                    rgba[o + 1] = cur[s + 1];
                    rgba[o + 2] = cur[s + 2];
                    rgba[o + 3] = 255;
                }
                _ => {
                    rgba[o] = cur[s];
                    rgba[o + 1] = cur[s + 1];
                    rgba[o + 2] = cur[s + 2];
                    rgba[o + 3] = cur[s + 3];
                }
            }
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    Ok(RgbaImage {
        w: width,
        h: height,
        rgba,
    })
}

/// Render a tiny RGBA image to PNG (used in tests/UI upload fixtures).
pub fn encode_png_rgba(w: usize, h: usize, rgba: &[u8]) -> Vec<u8> {
    assert_eq!(rgba.len(), w * h * 4);
    let mut raw = Vec::with_capacity(h * (1 + w * 4));
    for y in 0..h {
        raw.push(0);
        raw.extend_from_slice(&rgba[y * w * 4..(y + 1) * w * 4]);
    }
    let idat = zlib_store(&raw);
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    png_chunk(&mut out, b"IHDR", &ihdr);
    png_chunk(&mut out, b"IDAT", &idat);
    png_chunk(&mut out, b"IEND", &[]);
    out
}

pub fn png_dimensions(bytes: &[u8]) -> Option<(usize, usize)> {
    if bytes.len() < 24 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]) as usize;
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]) as usize;
    Some((w, h))
}

/// Build a tiny original 4x4 checkerboard PNG data URL for upload tests/UI fixtures.
pub fn sample_art_png_data_url() -> String {
    let mut rgba = vec![0u8; 4 * 4 * 4];
    for y in 0..4 {
        for x in 0..4 {
            let o = (y * 4 + x) * 4;
            let on = (x + y) % 2 == 0;
            rgba[o] = if on { 200 } else { 40 };
            rgba[o + 1] = if on { 80 } else { 120 };
            rgba[o + 2] = if on { 60 } else { 200 };
            rgba[o + 3] = 255;
        }
    }
    let png = encode_png_rgba(4, 4, &rgba);
    format!("data:image/png;base64,{}", crate::b64_encode(&png))
}

pub fn sample_art_svg_data_url() -> String {
    let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"64\" height=\"64\"><rect width=\"64\" height=\"64\" fill=\"#315a8a\"/><circle cx=\"32\" cy=\"32\" r=\"18\" fill=\"#e0b040\"/></svg>";
    format!("data:image/svg+xml;base64,{}", crate::b64_encode(svg.as_bytes()))
}

/// `FontAsset` -> preview SVG with the embedded glyph set.
pub fn font_preview_svg(font: &FontAsset) -> String {
    let id = escape_xml(&font.id);
    let family = escape_xml(&font.family);
    let mut out = String::new();
    out.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"520\" height=\"120\" viewBox=\"0 0 520 120\" data-font=\"{id}\"><rect width=\"520\" height=\"120\" fill=\"#f4f1e8\"/><text x=\"12\" y=\"24\" font-family=\"{family}\" font-size=\"14\" fill=\"#222\">{}</text><text x=\"12\" y=\"64\" font-family=\"{family}\" font-size=\"24\" fill=\"#222\">ABC abc 123 {{W}}{{U}}{{B}}{{R}}{{G}}{{X}}{{E}}</text><text x=\"12\" y=\"100\" font-family=\"{family}\" font-size=\"12\" fill=\"#555\">advance={} line_height={} glyphs=95 (ASCII 32..126)</text></svg>\n",
        escape_xml(&font.name),
        font.advance,
        font.line_height
    ));
    out
}

/// Allow the UI to point relative `<use>`/preview code at a font asset without external URLs.
pub fn font_glyph_count() -> usize {
    GLYPHS.len()
}

//! Clean-room annotated-output renderer for P40.
//!
//! Draws the detected card boxes and a small bitmap name label onto a copy of
//! the input image, mirroring the observable output of the upstream CLI's
//! `-o` result image (a bright-green axis-aligned rectangle with a green
//! label band and white card-name text). Pure Rust, no font or image service.

use crate::png::Image;

pub const BOX_COLOR: [u8; 3] = [0, 255, 0];
pub const LABEL_TEXT_COLOR: [u8; 3] = [255, 255, 255];
pub const BOX_STROKE: usize = 3;
const GLYPH_SCALE: usize = 2;
const GLYPH_W: usize = 5;
const GLYPH_H: usize = 7;
const GLYPH_ADVANCE: usize = GLYPH_W + 1;

#[derive(Clone, Debug)]
pub struct Annotation {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
    pub label: String,
}

fn rows(pattern: [&str; 7]) -> [u8; 7] {
    let mut out = [0u8; 7];
    for (i, row) in pattern.iter().enumerate() {
        let mut v = 0u8;
        for (j, ch) in row.chars().enumerate() {
            if ch == '1' {
                v |= 1 << (4 - j);
            }
        }
        out[i] = v;
    }
    out
}

fn glyph(ch: char) -> [u8; 7] {
    match ch {
        'A' => rows([
            "01110", "10001", "10001", "11111", "10001", "10001", "10001",
        ]),
        'B' => rows([
            "11110", "10001", "10001", "11110", "10001", "10001", "11110",
        ]),
        'C' => rows([
            "01110", "10001", "10000", "10000", "10000", "10001", "01110",
        ]),
        'D' => rows([
            "11110", "10001", "10001", "10001", "10001", "10001", "11110",
        ]),
        'E' => rows([
            "11111", "10000", "10000", "11110", "10000", "10000", "11111",
        ]),
        'F' => rows([
            "11111", "10000", "10000", "11110", "10000", "10000", "10000",
        ]),
        'G' => rows([
            "01110", "10001", "10000", "10111", "10001", "10001", "01111",
        ]),
        'H' => rows([
            "10001", "10001", "10001", "11111", "10001", "10001", "10001",
        ]),
        'I' => rows([
            "01110", "00100", "00100", "00100", "00100", "00100", "01110",
        ]),
        'J' => rows([
            "00111", "00010", "00010", "00010", "00010", "10010", "01100",
        ]),
        'K' => rows([
            "10001", "10010", "10100", "11000", "10100", "10010", "10001",
        ]),
        'L' => rows([
            "10000", "10000", "10000", "10000", "10000", "10000", "11111",
        ]),
        'M' => rows([
            "10001", "11011", "10101", "10101", "10001", "10001", "10001",
        ]),
        'N' => rows([
            "10001", "11001", "10101", "10011", "10001", "10001", "10001",
        ]),
        'O' => rows([
            "01110", "10001", "10001", "10001", "10001", "10001", "01110",
        ]),
        'P' => rows([
            "11110", "10001", "10001", "11110", "10000", "10000", "10000",
        ]),
        'Q' => rows([
            "01110", "10001", "10001", "10001", "10101", "10010", "01101",
        ]),
        'R' => rows([
            "11110", "10001", "10001", "11110", "10100", "10010", "10001",
        ]),
        'S' => rows([
            "01111", "10000", "10000", "01110", "00001", "00001", "11110",
        ]),
        'T' => rows([
            "11111", "00100", "00100", "00100", "00100", "00100", "00100",
        ]),
        'U' => rows([
            "10001", "10001", "10001", "10001", "10001", "10001", "01110",
        ]),
        'V' => rows([
            "10001", "10001", "10001", "10001", "10001", "01010", "00100",
        ]),
        'W' => rows([
            "10001", "10001", "10001", "10101", "10101", "10101", "01010",
        ]),
        'X' => rows([
            "10001", "10001", "01010", "00100", "01010", "10001", "10001",
        ]),
        'Y' => rows([
            "10001", "10001", "01010", "00100", "00100", "00100", "00100",
        ]),
        'Z' => rows([
            "11111", "00001", "00010", "00100", "01000", "10000", "11111",
        ]),
        'a' => rows([
            "00000", "00000", "01110", "00001", "01111", "10001", "01111",
        ]),
        'b' => rows([
            "10000", "10000", "11110", "10001", "10001", "10001", "11110",
        ]),
        'c' => rows([
            "00000", "00000", "01110", "10000", "10000", "10001", "01110",
        ]),
        'd' => rows([
            "00001", "00001", "01111", "10001", "10001", "10001", "01111",
        ]),
        'e' => rows([
            "00000", "00000", "01110", "10001", "11111", "10000", "01110",
        ]),
        'f' => rows([
            "00110", "01001", "01000", "11100", "01000", "01000", "01000",
        ]),
        'g' => rows([
            "00000", "01111", "10001", "10001", "01111", "00001", "01110",
        ]),
        'h' => rows([
            "10000", "10000", "11110", "10001", "10001", "10001", "10001",
        ]),
        'i' => rows([
            "00100", "00000", "01100", "00100", "00100", "00100", "01110",
        ]),
        'j' => rows([
            "00010", "00000", "00110", "00010", "00010", "10010", "01100",
        ]),
        'k' => rows([
            "10000", "10000", "10010", "10100", "11000", "10100", "10010",
        ]),
        'l' => rows([
            "01100", "00100", "00100", "00100", "00100", "00100", "01110",
        ]),
        'm' => rows([
            "00000", "00000", "11010", "10101", "10101", "10001", "10001",
        ]),
        'n' => rows([
            "00000", "00000", "11110", "10001", "10001", "10001", "10001",
        ]),
        'o' => rows([
            "00000", "00000", "01110", "10001", "10001", "10001", "01110",
        ]),
        'p' => rows([
            "00000", "11110", "10001", "10001", "11110", "10000", "10000",
        ]),
        'q' => rows([
            "00000", "01111", "10001", "10001", "01111", "00001", "00001",
        ]),
        'r' => rows([
            "00000", "00000", "10110", "11001", "10000", "10000", "10000",
        ]),
        's' => rows([
            "00000", "00000", "01111", "10000", "01110", "00001", "11110",
        ]),
        't' => rows([
            "01000", "01000", "11100", "01000", "01000", "01001", "00110",
        ]),
        'u' => rows([
            "00000", "00000", "10001", "10001", "10001", "10011", "01101",
        ]),
        'v' => rows([
            "00000", "00000", "10001", "10001", "10001", "01010", "00100",
        ]),
        'w' => rows([
            "00000", "00000", "10001", "10001", "10101", "10101", "01010",
        ]),
        'x' => rows([
            "00000", "00000", "10001", "01010", "00100", "01010", "10001",
        ]),
        'y' => rows([
            "00000", "00000", "10001", "10001", "01111", "00001", "01110",
        ]),
        'z' => rows([
            "00000", "00000", "11111", "00010", "00100", "01000", "11111",
        ]),
        '0' => rows([
            "01110", "10001", "10011", "10101", "11001", "10001", "01110",
        ]),
        '1' => rows([
            "00100", "01100", "00100", "00100", "00100", "00100", "01110",
        ]),
        '2' => rows([
            "01110", "10001", "00001", "00010", "00100", "01000", "11111",
        ]),
        '3' => rows([
            "11111", "00010", "00100", "00010", "00001", "10001", "01110",
        ]),
        '4' => rows([
            "00010", "00110", "01010", "10010", "11111", "00010", "00010",
        ]),
        '5' => rows([
            "11111", "10000", "11110", "00001", "00001", "10001", "01110",
        ]),
        '6' => rows([
            "00110", "01000", "10000", "11110", "10001", "10001", "01110",
        ]),
        '7' => rows([
            "11111", "00001", "00010", "00100", "01000", "01000", "01000",
        ]),
        '8' => rows([
            "01110", "10001", "10001", "01110", "10001", "10001", "01110",
        ]),
        '9' => rows([
            "01110", "10001", "10001", "01111", "00001", "00010", "01100",
        ]),
        '-' => rows([
            "00000", "00000", "00000", "11111", "00000", "00000", "00000",
        ]),
        '_' => rows([
            "00000", "00000", "00000", "00000", "00000", "00000", "11111",
        ]),
        '.' => rows([
            "00000", "00000", "00000", "00000", "00000", "01100", "01100",
        ]),
        ':' => rows([
            "00000", "01100", "01100", "00000", "01100", "01100", "00000",
        ]),
        '/' => rows([
            "00001", "00010", "00010", "00100", "01000", "01000", "10000",
        ]),
        ' ' => [0u8; 7],
        _ => rows([
            "11111", "10001", "10101", "10101", "10101", "10001", "11111",
        ]),
    }
}

fn fill_rect(img: &mut Image, x0: i32, y0: i32, w: i32, h: i32, color: [u8; 3]) {
    if w <= 0 || h <= 0 {
        return;
    }
    for yy in y0..y0 + h {
        if yy < 0 || yy >= img.height as i32 {
            continue;
        }
        for xx in x0..x0 + w {
            if xx >= 0 && xx < img.width as i32 {
                img.set(xx as usize, yy as usize, color);
            }
        }
    }
}

fn stroke_rect(
    img: &mut Image,
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    thickness: usize,
    color: [u8; 3],
) {
    if w == 0 || h == 0 {
        return;
    }
    let x0 = x.min(img.width.saturating_sub(1)) as i32;
    let y0 = y.min(img.height.saturating_sub(1)) as i32;
    let x1 = (x + w.saturating_sub(1)).min(img.width.saturating_sub(1)) as i32;
    let y1 = (y + h.saturating_sub(1)).min(img.height.saturating_sub(1)) as i32;
    let t = thickness.max(1) as i32;
    fill_rect(img, x0, y0, x1 - x0 + 1, t, color);
    fill_rect(img, x0, y1 - t + 1, x1 - x0 + 1, t, color);
    fill_rect(img, x0, y0, t, y1 - y0 + 1, color);
    fill_rect(img, x1 - t + 1, y0, t, y1 - y0 + 1, color);
}

fn draw_text(img: &mut Image, x: i32, y: i32, text: &str, color: [u8; 3]) {
    let scale = GLYPH_SCALE as i32;
    let mut cursor = x;
    for ch in text.chars() {
        let bits = glyph(ch);
        for (row, mask) in bits.iter().enumerate() {
            for col in 0..GLYPH_W {
                if mask & (1 << (4 - col)) != 0 {
                    fill_rect(
                        img,
                        cursor + col as i32 * scale,
                        y + row as i32 * scale,
                        scale,
                        scale,
                        color,
                    );
                }
            }
        }
        cursor += GLYPH_ADVANCE as i32 * scale;
    }
}

/// Draw every annotation onto a copy of `img`: a 3px green box plus a green
/// label band (white text) at the top-left, matching the upstream observable
/// annotated-output style. Original pixels outside the boxes/labels are kept.
pub fn draw_annotations(img: &Image, annotations: &[Annotation]) -> Image {
    let mut out = img.clone();
    let scale = GLYPH_SCALE as i32;
    let text_h = GLYPH_H as i32 * scale;
    let pad = 3i32;
    for ann in annotations {
        let label_w = (ann.label.chars().count() as i32) * (GLYPH_ADVANCE as i32 * scale) + pad * 2;
        let band_h = text_h + pad * 2;
        let bx = ann.x as i32;
        let mut by = ann.y as i32 - band_h;
        if by < 0 {
            by = (ann.y as i32 + 1).min((img.height as i32 - band_h).max(0));
        }
        if !ann.label.is_empty() {
            fill_rect(
                &mut out,
                bx,
                by,
                label_w.min(img.width as i32 - bx),
                band_h,
                BOX_COLOR,
            );
            draw_text(&mut out, bx + pad, by + pad, &ann.label, LABEL_TEXT_COLOR);
        }
        stroke_rect(
            &mut out, ann.x, ann.y, ann.width, ann.height, BOX_STROKE, BOX_COLOR,
        );
    }
    out
}

/// Number of pure green pixels in an image, useful for deterministic tests and
/// gate evidence without depending on any external image library.
pub fn green_pixel_count(img: &Image) -> usize {
    img.pixels.iter().filter(|p| **p == BOX_COLOR).count()
}

//! Minimal deterministic RGB PNG writer (no external image/zlib crates) plus a
//! 5x7 bitmap rasterizer for label-sheet previews.

use crate::render::{page_paint_ops, PaintOp};
use crate::{Result, SheetLayout};

pub fn render_png(layout: &SheetLayout) -> Result<Vec<u8>> {
    let w = layout.page_width_pt.round().max(1.0) as usize;
    let page_h = layout.page_height_pt.round().max(1.0) as usize;
    let pages = layout.pages.max(1) as usize;
    let h = page_h * pages;
    let mut fb = vec![255u8; w * h * 3];
    for page in 1..=pages as i64 {
        let yoff = ((page - 1) as usize * page_h) as i32;
        for op in page_paint_ops(layout, page) {
            draw_op(&mut fb, w, h, yoff, &op);
        }
    }
    Ok(encode_rgb(w, h, &fb))
}

fn put_px(fb: &mut [u8], fw: usize, fh: usize, x: i32, y: i32, color: [u8; 3]) {
    if x < 0 || y < 0 || x >= fw as i32 || y >= fh as i32 {
        return;
    }
    let idx = ((y as usize) * fw + x as usize) * 3;
    fb[idx] = color[0];
    fb[idx + 1] = color[1];
    fb[idx + 2] = color[2];
}

fn fill_rect(
    fb: &mut [u8],
    fw: usize,
    fh: usize,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    color: [u8; 3],
) {
    if w <= 0 || h <= 0 {
        return;
    }
    let x0 = x.max(0);
    let y0 = y.max(0);
    let x1 = (x + w).min(fw as i32);
    let y1 = (y + h).min(fh as i32);
    for yy in y0..y1 {
        for xx in x0..x1 {
            put_px(fb, fw, fh, xx, yy, color);
        }
    }
}

fn draw_solid_line(
    fb: &mut [u8],
    fw: usize,
    fh: usize,
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
    thick: i32,
    color: [u8; 3],
) {
    let t = thick.max(1);
    if y1 == y2 {
        let (a, b) = if x1 <= x2 { (x1, x2) } else { (x2, x1) };
        fill_rect(fb, fw, fh, a, y1 - t / 2, b - a + 1, t, color);
    } else if x1 == x2 {
        let (a, b) = if y1 <= y2 { (y1, y2) } else { (y2, y1) };
        fill_rect(fb, fw, fh, x1 - t / 2, a, t, b - a + 1, color);
    } else {
        let steps = (x2 - x1).abs().max((y2 - y1).abs()).max(1);
        for i in 0..=steps {
            let xx = x1 + (x2 - x1) * i / steps;
            let yy = y1 + (y2 - y1) * i / steps;
            fill_rect(fb, fw, fh, xx - t / 2, yy - t / 2, t, t, color);
        }
    }
}

fn draw_dashed_line(
    fb: &mut [u8],
    fw: usize,
    fh: usize,
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
    thick: i32,
    color: [u8; 3],
) {
    let len = (x2 - x1).abs().max((y2 - y1).abs());
    if len == 0 {
        return;
    }
    let dx = (x2 - x1).signum();
    let dy = (y2 - y1).signum();
    let mut pos = 0;
    while pos <= len {
        let end = (pos + 2).min(len);
        draw_solid_line(
            fb,
            fw,
            fh,
            x1 + dx * pos,
            y1 + dy * pos,
            x1 + dx * end,
            y1 + dy * end,
            thick,
            color,
        );
        pos += 5;
    }
}

fn draw_rect_outline(
    fb: &mut [u8],
    fw: usize,
    fh: usize,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    thick: i32,
    color: [u8; 3],
    dash: bool,
) {
    let x0 = x;
    let y0 = y;
    let x1 = x + w - 1;
    let y1 = y + h - 1;
    if dash {
        draw_dashed_line(fb, fw, fh, x0, y0, x1, y0, thick, color);
        draw_dashed_line(fb, fw, fh, x0, y1, x1, y1, thick, color);
        draw_dashed_line(fb, fw, fh, x0, y0, x0, y1, thick, color);
        draw_dashed_line(fb, fw, fh, x1, y0, x1, y1, thick, color);
    } else {
        draw_solid_line(fb, fw, fh, x0, y0, x1, y0, thick, color);
        draw_solid_line(fb, fw, fh, x0, y1, x1, y1, thick, color);
        draw_solid_line(fb, fw, fh, x0, y0, x0, y1, thick, color);
        draw_solid_line(fb, fw, fh, x1, y0, x1, y1, thick, color);
    }
}

fn draw_op(fb: &mut [u8], fw: usize, fh: usize, yoff: i32, op: &PaintOp) {
    match op {
        PaintOp::Rect {
            x,
            y,
            w,
            h,
            fill,
            stroke,
            stroke_w,
            dash,
        } => {
            let x0 = x.round() as i32;
            let y0 = y.round() as i32 + yoff;
            let rw = w.round().max(1.0) as i32;
            let rh = h.round().max(1.0) as i32;
            if let Some(color) = fill {
                fill_rect(fb, fw, fh, x0, y0, rw, rh, *color);
            }
            if let Some(color) = stroke {
                let thick = stroke_w.round().max(1.0) as i32;
                draw_rect_outline(fb, fw, fh, x0, y0, rw, rh, thick, *color, *dash);
            }
        }
        PaintOp::Line {
            x1,
            y1,
            x2,
            y2,
            color,
            width,
        } => {
            let thick = width.round().max(1.0) as i32;
            draw_solid_line(
                fb,
                fw,
                fh,
                x1.round() as i32,
                y1.round() as i32 + yoff,
                x2.round() as i32,
                y2.round() as i32 + yoff,
                thick,
                *color,
            );
        }
        PaintOp::Text {
            x,
            y,
            text,
            size,
            color,
            bold,
        } => {
            draw_text(
                fb,
                fw,
                fh,
                x.round() as i32,
                y.round() as i32 + yoff,
                text,
                *size,
                *color,
                *bold,
            );
        }
    }
}

fn draw_text(
    fb: &mut [u8],
    fw: usize,
    fh: usize,
    x: i32,
    baseline_y: i32,
    text: &str,
    size: f64,
    color: [u8; 3],
    bold: bool,
) {
    let scale = ((size / 7.0).round() as i32).clamp(1, 4);
    let cell_w = 6 * scale;
    let top = baseline_y - 7 * scale;
    for (idx, ch) in text.chars().enumerate() {
        let cx = x + idx as i32 * cell_w;
        let rows = glyph(ch);
        for (ry, bits) in rows.iter().enumerate() {
            for rx in 0..5 {
                if bits & (1 << (4 - rx)) != 0 {
                    let px = cx + rx * scale;
                    let py = top + ry as i32 * scale;
                    fill_rect(fb, fw, fh, px, py, scale, scale, color);
                    if bold {
                        fill_rect(fb, fw, fh, px + scale, py, 1, scale, color);
                    }
                }
            }
        }
    }
}

// A compact 5x7 bitmap font covering the label text alphabet.
fn glyph(ch: char) -> [u8; 7] {
    match ch {
        ' ' => [0, 0, 0, 0, 0, 0, 0],
        '\u{2022}' => [0, 0, 0x0E, 0x0E, 0x0E, 0, 0],
        '!' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x00, 0x04],
        '&' => [0x0C, 0x12, 0x14, 0x08, 0x15, 0x12, 0x0D],
        '\'' => [0x04, 0x04, 0x08, 0, 0, 0, 0],
        '(' => [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02],
        ')' => [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08],
        '+' => [0, 0x04, 0x04, 0x1F, 0x04, 0x04, 0],
        ',' => [0, 0, 0, 0, 0x04, 0x04, 0x08],
        '-' => [0, 0, 0, 0x1F, 0, 0, 0],
        '.' => [0, 0, 0, 0, 0, 0x0C, 0x0C],
        '/' => [0x01, 0x01, 0x02, 0x04, 0x08, 0x10, 0x10],
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F],
        '3' => [0x1F, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        ':' => [0, 0x0C, 0x0C, 0, 0x0C, 0x0C, 0],
        ';' => [0, 0x0C, 0x0C, 0, 0x04, 0x04, 0x08],
        '?' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0, 0x04],
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0E],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0C],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        'a' => [0, 0, 0x0E, 0x01, 0x0F, 0x11, 0x0F],
        'b' => [0x10, 0x10, 0x16, 0x19, 0x11, 0x11, 0x1E],
        'c' => [0, 0, 0x0E, 0x10, 0x10, 0x11, 0x0E],
        'd' => [0x01, 0x01, 0x0D, 0x13, 0x11, 0x11, 0x0F],
        'e' => [0, 0, 0x0E, 0x11, 0x1F, 0x10, 0x0E],
        'f' => [0x06, 0x09, 0x08, 0x1C, 0x08, 0x08, 0x08],
        'g' => [0x0F, 0x11, 0x11, 0x0F, 0x01, 0x01, 0x0E],
        'h' => [0x10, 0x10, 0x16, 0x19, 0x11, 0x11, 0x11],
        'i' => [0x04, 0x00, 0x0C, 0x04, 0x04, 0x04, 0x0E],
        'j' => [0x02, 0, 0x06, 0x02, 0x02, 0x12, 0x0C],
        'k' => [0x10, 0x10, 0x12, 0x14, 0x18, 0x14, 0x12],
        'l' => [0x0C, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'm' => [0, 0, 0x1A, 0x15, 0x15, 0x15, 0x15],
        'n' => [0, 0, 0x16, 0x19, 0x11, 0x11, 0x11],
        'o' => [0, 0, 0x0E, 0x11, 0x11, 0x11, 0x0E],
        'p' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'q' => [0x0F, 0x11, 0x11, 0x0F, 0x01, 0x01, 0x01],
        'r' => [0, 0, 0x16, 0x19, 0x10, 0x10, 0x10],
        's' => [0, 0, 0x0F, 0x10, 0x0E, 0x01, 0x1E],
        't' => [0x08, 0x08, 0x1C, 0x08, 0x08, 0x09, 0x06],
        'u' => [0, 0, 0x11, 0x11, 0x11, 0x13, 0x0D],
        'v' => [0, 0, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'w' => [0, 0, 0x11, 0x11, 0x15, 0x15, 0x0A],
        'x' => [0, 0, 0x11, 0x0A, 0x04, 0x0A, 0x11],
        'y' => [0x11, 0x11, 0x11, 0x0F, 0x01, 0x01, 0x0E],
        'z' => [0, 0, 0x1F, 0x02, 0x04, 0x08, 0x1F],
        _ => [0, 0, 0, 0, 0, 0, 0],
    }
}

// ---------------------------------------------------------------------------
// PNG + zlib (fixed Huffman with distance-1 RLE) + checksums
// ---------------------------------------------------------------------------

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in data {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn write_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let mut crc_data = Vec::with_capacity(4 + data.len());
    crc_data.extend_from_slice(kind);
    crc_data.extend_from_slice(data);
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_data).to_be_bytes());
}

fn encode_rgb(w: usize, h: usize, rgb: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    write_chunk(&mut out, b"IHDR", &ihdr);
    let mut raw = Vec::with_capacity(h * (1 + w * 3));
    for y in 0..h {
        raw.push(0);
        raw.extend_from_slice(&rgb[y * w * 3..(y + 1) * w * 3]);
    }
    let idat = zlib_compress(&raw);
    write_chunk(&mut out, b"IDAT", &idat);
    write_chunk(&mut out, b"IEND", &[]);
    out
}

struct BitWriter {
    out: Vec<u8>,
    buf: u64,
    bits: u8,
}

impl BitWriter {
    fn new() -> Self {
        BitWriter {
            out: Vec::new(),
            buf: 0,
            bits: 0,
        }
    }

    fn push_bits(&mut self, value: u64, n: u8) {
        self.buf |= (value & ((1u64 << n) - 1)) << self.bits;
        self.bits += n;
        while self.bits >= 8 {
            self.out.push((self.buf & 0xff) as u8);
            self.buf >>= 8;
            self.bits -= 8;
        }
    }

    fn push_huff(&mut self, code: u32, len: u8) {
        for i in (0..len).rev() {
            self.push_bits(((code >> i) & 1) as u64, 1);
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.bits > 0 {
            self.out.push((self.buf & 0xff) as u8);
        }
        self.out
    }
}

fn write_fixed_symbol(bw: &mut BitWriter, sym: u32) {
    if sym <= 143 {
        bw.push_huff(0x30 + sym, 8);
    } else if sym <= 255 {
        bw.push_huff(0x190 + (sym - 144), 9);
    } else if sym <= 279 {
        bw.push_huff(sym - 256, 7);
    } else {
        bw.push_huff(0xC0 + (sym - 280), 8);
    }
}

fn write_length(bw: &mut BitWriter, len: usize) {
    let l = len as u32;
    let (sym, extra_bits, extra_val) = if l <= 10 {
        (257 + (l - 3), 0u8, 0u32)
    } else if l <= 18 {
        let d = l - 11;
        (265 + (d / 2), 1, d % 2)
    } else if l <= 34 {
        let d = l - 19;
        (269 + (d / 4), 2, d % 4)
    } else if l <= 66 {
        let d = l - 35;
        (273 + (d / 8), 3, d % 8)
    } else if l <= 130 {
        let d = l - 67;
        (277 + (d / 16), 4, d % 16)
    } else if l <= 257 {
        let d = l - 131;
        (281 + (d / 32), 5, d % 32)
    } else {
        (285, 0, 0)
    };
    write_fixed_symbol(bw, sym);
    if extra_bits > 0 {
        bw.push_bits(extra_val as u64, extra_bits);
    }
}

fn zlib_compress(raw: &[u8]) -> Vec<u8> {
    let mut bw = BitWriter::new();
    bw.push_bits(1, 1); // BFINAL = 1
    bw.push_bits(1, 2); // BTYPE = 01 (fixed Huffman)
    let mut i = 0usize;
    while i < raw.len() {
        let b = raw[i];
        let mut run = 1usize;
        while run < 258 && i + run < raw.len() && raw[i + run] == b {
            run += 1;
        }
        if run >= 4 {
            // Emit one literal so the distance-1 back-reference repeats this byte.
            write_fixed_symbol(&mut bw, b as u32);
            let mut rem = run - 1;
            while rem >= 3 {
                let chunk = rem.min(258);
                write_length(&mut bw, chunk);
                bw.push_huff(0, 5); // distance code 0 => distance 1
                rem -= chunk;
            }
            for _ in 0..rem {
                write_fixed_symbol(&mut bw, b as u32);
            }
            i += run;
        } else {
            write_fixed_symbol(&mut bw, b as u32);
            i += 1;
        }
    }
    write_fixed_symbol(&mut bw, 256); // end of block
    let deflate = bw.finish();
    let mut out = Vec::with_capacity(2 + deflate.len() + 4);
    out.push(0x78);
    out.push(0x01);
    out.extend_from_slice(&deflate);
    out.extend_from_slice(&adler32(raw).to_be_bytes());
    out
}

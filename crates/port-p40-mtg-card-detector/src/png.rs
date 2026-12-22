//! Minimal pure-Rust PNG (8-bit RGB/RGBA/gray) decoder and encoder.
//!
//! Uses only `flate2` for zlib inflate/deflate; no image service, Python,
//! OpenCV or external runtime is involved.

use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use std::io::{Read, Write};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<[u8; 3]>,
}

impl Image {
    pub fn new(width: usize, height: usize, bg: [u8; 3]) -> Self {
        Self {
            width,
            height,
            pixels: vec![bg; width * height],
        }
    }

    pub fn from_rgb(width: usize, height: usize, pixels: Vec<[u8; 3]>) -> Self {
        assert_eq!(pixels.len(), width * height);
        Self {
            width,
            height,
            pixels,
        }
    }

    pub fn get(&self, x: usize, y: usize) -> [u8; 3] {
        self.pixels[y * self.width + x]
    }

    pub fn set(&mut self, x: usize, y: usize, color: [u8; 3]) {
        if x < self.width && y < self.height {
            self.pixels[y * self.width + x] = color;
        }
    }

    pub fn crop(&self, x: usize, y: usize, w: usize, h: usize) -> Image {
        let w = w.min(self.width.saturating_sub(x));
        let h = h.min(self.height.saturating_sub(y));
        let mut pixels = Vec::with_capacity(w * h);
        for yy in y..y + h {
            for xx in x..x + w {
                pixels.push(self.get(xx, yy));
            }
        }
        Image::from_rgb(w, h, pixels)
    }

    pub fn paste(&mut self, src: &Image, ox: usize, oy: usize) {
        for y in 0..src.height {
            for x in 0..src.width {
                if ox + x < self.width && oy + y < self.height {
                    self.pixels[(oy + y) * self.width + ox + x] = src.get(x, y);
                }
            }
        }
    }

    pub fn adjust_brightness(&self, delta: i32) -> Image {
        let pixels = self
            .pixels
            .iter()
            .map(|p| {
                [
                    (p[0] as i32 + delta).clamp(0, 255) as u8,
                    (p[1] as i32 + delta).clamp(0, 255) as u8,
                    (p[2] as i32 + delta).clamp(0, 255) as u8,
                ]
            })
            .collect();
        Image::from_rgb(self.width, self.height, pixels)
    }
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = if crc & 1 != 0 { 0xedb8_8320 } else { 0 };
            crc = (crc >> 1) ^ mask;
        }
    }
    !crc
}

fn paeth(a: u8, b: u8, c: u8) -> i32 {
    let p = a as i32 + b as i32 - c as i32;
    let pa = (p - a as i32).abs();
    let pb = (p - b as i32).abs();
    let pc = (p - c as i32).abs();
    if pa <= pb && pa <= pc {
        a as i32
    } else if pb <= pc {
        b as i32
    } else {
        c as i32
    }
}

/// Decode an 8-bit, non-interlaced PNG with color type 0 (gray), 2 (RGB),
/// 4 (gray+alpha) or 6 (RGBA). Returns an error string prefixed with `bad_png`.
pub fn decode_png(bytes: &[u8]) -> Result<Image, String> {
    if bytes.len() < 8 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
        return Err("bad_png: missing PNG signature".to_string());
    }
    let mut pos = 8usize;
    let mut ihdr: Option<(usize, usize, u8, u8, u8, u8)> = None;
    let mut idat: Vec<u8> = Vec::new();
    let mut saw_iend = false;
    while pos + 8 <= bytes.len() {
        let len = u32::from_be_bytes(bytes[pos..pos + 4].try_into().unwrap()) as usize;
        if pos + 12 + len > bytes.len() {
            return Err("bad_png: truncated chunk".to_string());
        }
        let tag = &bytes[pos + 4..pos + 8];
        let data = &bytes[pos + 8..pos + 8 + len];
        let stored_crc = u32::from_be_bytes(bytes[pos + 8 + len..pos + 12 + len].try_into().unwrap());
        let computed = crc32(&bytes[pos + 4..pos + 8 + len]);
        if stored_crc != computed {
            return Err("bad_png: chunk CRC mismatch".to_string());
        }
        match tag {
            b"IHDR" => {
                if data.len() != 13 {
                    return Err("bad_png: invalid IHDR".to_string());
                }
                let w = u32::from_be_bytes(data[0..4].try_into().unwrap()) as usize;
                let h = u32::from_be_bytes(data[4..8].try_into().unwrap()) as usize;
                let bit_depth = data[8];
                let color_type = data[9];
                let compression = data[10];
                let filter = data[11];
                let interlace = data[12];
                if w == 0 || h == 0 || w > 16384 || h > 16384 || w.saturating_mul(h) > 32_000_000 {
                    return Err("bad_png: invalid dimensions".to_string());
                }
                if bit_depth != 8 || compression != 0 || filter != 0 || interlace != 0 {
                    return Err("bad_png: only 8-bit non-interlaced PNG is supported".to_string());
                }
                ihdr = Some((w, h, bit_depth, color_type, compression, filter));
            }
            b"IDAT" => idat.extend_from_slice(data),
            b"IEND" => {
                saw_iend = true;
                break;
            }
            _ => {}
        }
        pos += 12 + len;
    }
    if !saw_iend {
        return Err("bad_png: missing IEND".to_string());
    }
    let (w, h, _, color_type, _, _) = ihdr.ok_or_else(|| "bad_png: missing IHDR".to_string())?;
    let channels = match color_type {
        0 => 1usize,
        2 => 3usize,
        4 => 2usize,
        6 => 4usize,
        _ => return Err(format!("bad_png: unsupported color type {color_type}")),
    };
    let mut decoder = ZlibDecoder::new(idat.as_slice());
    let mut inflated = Vec::new();
    decoder
        .read_to_end(&mut inflated)
        .map_err(|e| format!("bad_png: zlib decode failed: {e}"))?;
    let stride = w * channels;
    if inflated.len() < h * (stride + 1) {
        return Err("bad_png: inflated data too short".to_string());
    }
    let mut pixels = Vec::with_capacity(w * h);
    let mut prev = vec![0u8; stride];
    let mut offset = 0usize;
    for _ in 0..h {
        let filter = inflated[offset];
        offset += 1;
        let mut row = inflated[offset..offset + stride].to_vec();
        offset += stride;
        for i in 0..stride {
            let a = if i >= channels { row[i - channels] } else { 0 };
            let b = prev[i];
            let c = if i >= channels { prev[i - channels] } else { 0 };
            let add = match filter {
                0 => 0,
                1 => a as i32,
                2 => b as i32,
                3 => (a as i32 + b as i32) / 2,
                4 => paeth(a, b, c),
                other => return Err(format!("bad_png: unsupported filter {other}")),
            };
            row[i] = ((row[i] as i32 + add) & 0xff) as u8;
        }
        for x in 0..w {
            let base = x * channels;
            let px = match channels {
                1 => {
                    let g = row[base];
                    [g, g, g]
                }
                2 => {
                    let g = row[base];
                    [g, g, g]
                }
                3 => [row[base], row[base + 1], row[base + 2]],
                _ => [row[base], row[base + 1], row[base + 2]],
            };
            pixels.push(px);
        }
        prev = row;
    }
    Ok(Image::from_rgb(w, h, pixels))
}

fn push_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(tag);
    out.extend_from_slice(data);
    let mut crc_input = Vec::with_capacity(4 + data.len());
    crc_input.extend_from_slice(tag);
    crc_input.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
}

/// Encode an RGB image as a deterministic 8-bit PNG (filter type 0 rows).
pub fn encode_png(img: &Image) -> Vec<u8> {
    let mut raw = Vec::with_capacity(img.height * (1 + img.width * 3));
    for y in 0..img.height {
        raw.push(0u8);
        for x in 0..img.width {
            let p = img.get(x, y);
            raw.extend_from_slice(&p);
        }
    }
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&raw).expect("in-memory zlib write");
    let compressed = encoder.finish().expect("in-memory zlib finish");
    let mut out = Vec::new();
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&(img.width as u32).to_be_bytes());
    ihdr.extend_from_slice(&(img.height as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    push_chunk(&mut out, b"IHDR", &ihdr);
    push_chunk(&mut out, b"IDAT", &compressed);
    push_chunk(&mut out, b"IEND", &[]);
    out
}

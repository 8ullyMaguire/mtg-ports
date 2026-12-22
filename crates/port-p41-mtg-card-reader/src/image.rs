//! Clean-room pure-Rust image decoding, card-region detection, perceptual hash,
//! and ORB-like keypoint/descriptor matching for P41.
//!
//! No OpenCV, no Python, no ImageMagick, no external model files. Supported
//! inputs are PNG (8-bit, non-interlaced, filters 0-4), binary PGM (P5) and
//! uncompressed 24/32-bit BMP. Everything else is rejected as bad_request.

use anyhow::{anyhow, bail, Result};

pub const NORM_W: usize = 96;
pub const NORM_H: usize = 128;
pub const MAX_DESCRIPTORS: usize = 48;

#[derive(Debug, Clone)]
pub struct DecodedImage {
    pub width: usize,
    pub height: usize,
    pub gray: Vec<u8>,
    pub mime: String,
    pub format: String,
}

// ---------------------------------------------------------------------------
// Base64
// ---------------------------------------------------------------------------

fn b64_val(c: u8) -> Option<u8> {
    match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

pub fn base64_decode(input: &str) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut buf: u32 = 0;
    let mut bits: u32 = 0;
    for &raw in input.as_bytes() {
        if raw == b'=' || raw.is_ascii_whitespace() {
            continue;
        }
        let v = b64_val(raw).ok_or_else(|| anyhow!("bad_request: invalid base64 character"))?;
        buf = (buf << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    if bits == 6 || bits > 7 {
        bail!("bad_request: invalid base64 padding");
    }
    Ok(out)
}

pub fn base64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    let mut i = 0;
    while i + 3 <= bytes.len() {
        let n = (u32::from(bytes[i]) << 16) | (u32::from(bytes[i + 1]) << 8) | u32::from(bytes[i + 2]);
        out.push(ALPHABET[((n >> 18) & 63) as usize] as char);
        out.push(ALPHABET[((n >> 12) & 63) as usize] as char);
        out.push(ALPHABET[((n >> 6) & 63) as usize] as char);
        out.push(ALPHABET[(n & 63) as usize] as char);
        i += 3;
    }
    match bytes.len() - i {
        1 => {
            let n = u32::from(bytes[i]) << 16;
            out.push(ALPHABET[((n >> 18) & 63) as usize] as char);
            out.push(ALPHABET[((n >> 12) & 63) as usize] as char);
            out.push('=');
            out.push('=');
        }
        2 => {
            let n = (u32::from(bytes[i]) << 16) | (u32::from(bytes[i + 1]) << 8);
            out.push(ALPHABET[((n >> 18) & 63) as usize] as char);
            out.push(ALPHABET[((n >> 12) & 63) as usize] as char);
            out.push(ALPHABET[((n >> 6) & 63) as usize] as char);
            out.push('=');
        }
        _ => {}
    }
    out
}

// ---------------------------------------------------------------------------
// zlib/deflate inflate (RFC 1950 / RFC 1951)
// ---------------------------------------------------------------------------

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bit_buf: u32,
    bit_cnt: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        BitReader {
            data,
            pos: 0,
            bit_buf: 0,
            bit_cnt: 0,
        }
    }

    fn read_bits(&mut self, n: u32) -> Result<u32> {
        while self.bit_cnt < n {
            if self.pos >= self.data.len() {
                bail!("bad_request: truncated deflate stream");
            }
            self.bit_buf |= u32::from(self.data[self.pos]) << self.bit_cnt;
            self.pos += 1;
            self.bit_cnt += 8;
        }
        let mask = if n == 32 { u32::MAX } else { (1u32 << n) - 1 };
        let value = self.bit_buf & mask;
        self.bit_buf >>= n;
        self.bit_cnt -= n;
        Ok(value)
    }

    fn align_byte(&mut self) {
        self.bit_buf = 0;
        self.bit_cnt = 0;
    }

    fn read_byte(&mut self) -> Result<u8> {
        if self.pos >= self.data.len() {
            bail!("bad_request: truncated deflate stored block");
        }
        let b = self.data[self.pos];
        self.pos += 1;
        Ok(b)
    }
}

struct Huffman {
    codes: Vec<Vec<(u16, u16)>>,
}

impl Huffman {
    fn build(lengths: &[u8]) -> Result<Huffman> {
        let mut counts = [0u16; 16];
        for &len in lengths {
            if len > 15 {
                bail!("bad_request: invalid huffman code length");
            }
            if len > 0 {
                counts[len as usize] += 1;
            }
        }
        let mut next = [0u16; 16];
        let mut code: u16 = 0;
        for bits in 1..=15 {
            code = (code + counts[bits - 1]) << 1;
            next[bits] = code;
        }
        let mut codes: Vec<Vec<(u16, u16)>> = vec![Vec::new(); 16];
        for (sym, &len) in lengths.iter().enumerate() {
            if len > 0 {
                let c = next[len as usize];
                next[len as usize] = next[len as usize].wrapping_add(1);
                codes[len as usize].push((c, sym as u16));
            }
        }
        Ok(Huffman { codes })
    }

    fn decode(&self, reader: &mut BitReader<'_>) -> Result<u16> {
        let mut code: u16 = 0;
        for len in 1..=15 {
            code = (code << 1) | reader.read_bits(1)? as u16;
            for &(c, sym) in &self.codes[len] {
                if c == code {
                    return Ok(sym);
                }
            }
        }
        bail!("bad_request: invalid huffman code in deflate stream")
    }
}

const LEN_BASE: [usize; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u32; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [usize; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u32; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
const CL_ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

pub fn zlib_inflate(data: &[u8]) -> Result<Vec<u8>> {
    if data.len() < 6 {
        bail!("bad_request: zlib stream too short");
    }
    let cmf = data[0];
    let flg = data[1];
    if (cmf & 0x0f) != 8 {
        bail!("bad_request: unsupported zlib compression method");
    }
    if (u16::from(cmf) * 256 + u16::from(flg)) % 31 != 0 {
        bail!("bad_request: bad zlib header");
    }
    if flg & 0x20 != 0 {
        bail!("bad_request: preset zlib dictionary unsupported");
    }
    let mut reader = BitReader::new(&data[2..]);
    let mut out: Vec<u8> = Vec::new();
    // Cap output to avoid unbounded memory bombs from malformed inputs.
    const MAX_OUT: usize = 64 * 1024 * 1024;
    loop {
        let bfinal = reader.read_bits(1)?;
        let btype = reader.read_bits(2)?;
        match btype {
            0 => {
                reader.align_byte();
                let len = u16::from(reader.read_byte()?) | (u16::from(reader.read_byte()?) << 8);
                let nlen = u16::from(reader.read_byte()?) | (u16::from(reader.read_byte()?) << 8);
                if len != !nlen {
                    bail!("bad_request: invalid stored block length");
                }
                for _ in 0..len {
                    if out.len() >= MAX_OUT {
                        bail!("bad_request: inflated image too large");
                    }
                    out.push(reader.read_byte()?);
                }
            }
            1 | 2 => {
                let (lit_table, dist_table) = if btype == 1 {
                    let mut lit_lens = vec![0u8; 288];
                    for (i, l) in lit_lens.iter_mut().enumerate() {
                        *l = match i {
                            0..=143 => 8,
                            144..=255 => 9,
                            256..=279 => 7,
                            _ => 8,
                        };
                    }
                    let dist_lens = vec![5u8; 32];
                    (Huffman::build(&lit_lens)?, Huffman::build(&dist_lens)?)
                } else {
                    let hlit = reader.read_bits(5)? as usize + 257;
                    let hdist = reader.read_bits(5)? as usize + 1;
                    let hclen = reader.read_bits(4)? as usize + 4;
                    let mut cl_lens = vec![0u8; 19];
                    for i in 0..hclen {
                        cl_lens[CL_ORDER[i]] = reader.read_bits(3)? as u8;
                    }
                    let cl_huff = Huffman::build(&cl_lens)?;
                    let total = hlit + hdist;
                    let mut lengths: Vec<u8> = Vec::with_capacity(total);
                    while lengths.len() < total {
                        let sym = cl_huff.decode(&mut reader)?;
                        match sym {
                            0..=15 => lengths.push(sym as u8),
                            16 => {
                                let prev = *lengths.last().ok_or_else(|| {
                                    anyhow!("bad_request: huffman repeat without previous length")
                                })?;
                                let repeat = reader.read_bits(2)? as usize + 3;
                                for _ in 0..repeat {
                                    if lengths.len() >= total {
                                        bail!("bad_request: huffman length overflow");
                                    }
                                    lengths.push(prev);
                                }
                            }
                            17 => {
                                let repeat = reader.read_bits(3)? as usize + 3;
                                for _ in 0..repeat {
                                    if lengths.len() >= total {
                                        bail!("bad_request: huffman zero-length overflow");
                                    }
                                    lengths.push(0);
                                }
                            }
                            18 => {
                                let repeat = reader.read_bits(7)? as usize + 11;
                                for _ in 0..repeat {
                                    if lengths.len() >= total {
                                        bail!("bad_request: huffman zero-length overflow");
                                    }
                                    lengths.push(0);
                                }
                            }
                            _ => bail!("bad_request: invalid code length symbol"),
                        }
                    }
                    let lit_lens = &lengths[..hlit];
                    let dist_lens = &lengths[hlit..];
                    (Huffman::build(lit_lens)?, Huffman::build(dist_lens)?)
                };
                loop {
                    let sym = lit_table.decode(&mut reader)?;
                    if sym < 256 {
                        if out.len() >= MAX_OUT {
                            bail!("bad_request: inflated image too large");
                        }
                        out.push(sym as u8);
                    } else if sym == 256 {
                        break;
                    } else {
                        let idx = sym as usize - 257;
                        if idx >= LEN_BASE.len() {
                            bail!("bad_request: invalid length symbol");
                        }
                        let len = LEN_BASE[idx] + reader.read_bits(LEN_EXTRA[idx])? as usize;
                        let dsym = dist_table.decode(&mut reader)? as usize;
                        if dsym >= DIST_BASE.len() {
                            bail!("bad_request: invalid distance symbol");
                        }
                        let dist = DIST_BASE[dsym] + reader.read_bits(DIST_EXTRA[dsym])? as usize;
                        if dist == 0 || dist > out.len() {
                            bail!("bad_request: invalid deflate back-reference");
                        }
                        for _ in 0..len {
                            if out.len() >= MAX_OUT {
                                bail!("bad_request: inflated image too large");
                            }
                            let b = out[out.len() - dist];
                            out.push(b);
                        }
                    }
                }
            }
            _ => bail!("bad_request: reserved deflate block type"),
        }
        if bfinal == 1 {
            break;
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Image decoders
// ---------------------------------------------------------------------------

fn lum(r: u8, g: u8, b: u8) -> u8 {
    ((2126u32 * u32::from(r) + 7152u32 * u32::from(g) + 722u32 * u32::from(b)) / 10000) as u8
}

fn paeth(a: i32, b: i32, c: i32) -> i32 {
    let p = a + b - c;
    let pa = (p - a).abs();
    let pb = (p - b).abs();
    let pc = (p - c).abs();
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

pub fn decode_png(bytes: &[u8]) -> Result<DecodedImage> {
    if bytes.len() < 8 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
        bail!("bad_request: not a PNG image");
    }
    let mut pos = 8usize;
    let mut width = 0usize;
    let mut height = 0usize;
    let mut bit_depth = 0u8;
    let mut color_type = 0u8;
    let mut interlace = 0u8;
    let mut idat: Vec<u8> = Vec::new();
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut seen_ihdr = false;
    while pos + 12 <= bytes.len() {
        let len = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]])
            as usize;
        let ctype = &bytes[pos + 4..pos + 8];
        if pos + 12 + len > bytes.len() {
            bail!("bad_request: truncated PNG chunk");
        }
        let data = &bytes[pos + 8..pos + 8 + len];
        pos += 12 + len;
        match ctype {
            b"IHDR" => {
                if len < 13 {
                    bail!("bad_request: invalid PNG IHDR");
                }
                width = u32::from_be_bytes([data[0], data[1], data[2], data[3]]) as usize;
                height = u32::from_be_bytes([data[4], data[5], data[6], data[7]]) as usize;
                bit_depth = data[8];
                color_type = data[9];
                if data[10] != 0 || data[11] != 0 {
                    bail!("bad_request: unsupported PNG compression/filter method");
                }
                interlace = data[12];
                seen_ihdr = true;
            }
            b"PLTE" => {
                for chunk in data.chunks_exact(3) {
                    palette.push([chunk[0], chunk[1], chunk[2]]);
                }
            }
            b"IDAT" => idat.extend_from_slice(data),
            b"IEND" => break,
            _ => {}
        }
    }
    if !seen_ihdr || width == 0 || height == 0 || width > 8192 || height > 8192 {
        bail!("bad_request: invalid or oversized PNG dimensions");
    }
    if bit_depth != 8 || interlace != 0 {
        bail!("bad_request: only 8-bit non-interlaced PNG is supported");
    }
    let channels = match color_type {
        0 => 1usize,
        2 => 3usize,
        3 => 1usize,
        4 => 2usize,
        6 => 4usize,
        _ => bail!("bad_request: unsupported PNG color type"),
    };
    if color_type == 3 && palette.is_empty() {
        bail!("bad_request: PNG palette missing");
    }
    let raw = zlib_inflate(&idat)?;
    let stride = width
        .checked_mul(channels)
        .ok_or_else(|| anyhow!("bad_request: PNG stride overflow"))?;
    let expected = (stride + 1)
        .checked_mul(height)
        .ok_or_else(|| anyhow!("bad_request: PNG size overflow"))?;
    if raw.len() < expected {
        bail!("bad_request: truncated PNG pixel data");
    }
    let mut rows = vec![0u8; stride * height];
    let mut prev = vec![0u8; stride];
    for y in 0..height {
        let base = y * (stride + 1);
        let filter = raw[base];
        let src = &raw[base + 1..base + 1 + stride];
        let mut cur = vec![0u8; stride];
        for i in 0..stride {
            let x = i32::from(src[i]);
            let a = if i >= channels {
                i32::from(cur[i - channels])
            } else {
                0
            };
            let b = i32::from(prev[i]);
            let c = if i >= channels {
                i32::from(prev[i - channels])
            } else {
                0
            };
            let recon = match filter {
                0 => x,
                1 => x + a,
                2 => x + b,
                3 => x + (a + b) / 2,
                4 => x + paeth(a, b, c),
                _ => bail!("bad_request: invalid PNG filter type"),
            };
            cur[i] = (recon & 0xff) as u8;
        }
        rows[y * stride..(y + 1) * stride].copy_from_slice(&cur);
        prev = cur;
    }
    let mut gray = vec![0u8; width * height];
    for y in 0..height {
        for x in 0..width {
            let row = &rows[y * stride..(y + 1) * stride];
            let off = x * channels;
            gray[y * width + x] = match color_type {
                0 | 4 => row[off],
                2 | 6 => lum(row[off], row[off + 1], row[off + 2]),
                3 => {
                    let idx = row[off] as usize;
                    let p = palette
                        .get(idx)
                        .ok_or_else(|| anyhow!("bad_request: PNG palette index out of range"))?;
                    lum(p[0], p[1], p[2])
                }
                _ => unreachable!(),
            };
        }
    }
    Ok(DecodedImage {
        width,
        height,
        gray,
        mime: "image/png".to_string(),
        format: "png".to_string(),
    })
}

fn next_pgm_token<'a>(data: &'a [u8], pos: &mut usize) -> Result<&'a [u8]> {
    loop {
        while *pos < data.len() && data[*pos].is_ascii_whitespace() {
            *pos += 1;
        }
        if *pos < data.len() && data[*pos] == b'#' {
            while *pos < data.len() && data[*pos] != b'\n' {
                *pos += 1;
            }
            continue;
        }
        break;
    }
    let start = *pos;
    while *pos < data.len() && !data[*pos].is_ascii_whitespace() && data[*pos] != b'#' {
        *pos += 1;
    }
    if start == *pos {
        bail!("bad_request: malformed PGM header");
    }
    Ok(&data[start..*pos])
}

pub fn decode_pgm(bytes: &[u8]) -> Result<DecodedImage> {
    let mut pos = 0usize;
    let magic = next_pgm_token(bytes, &mut pos)?;
    if magic != b"P5" {
        bail!("bad_request: only binary PGM (P5) is supported");
    }
    let parse_u = |tok: &[u8]| -> Result<usize> {
        std::str::from_utf8(tok)
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
            .ok_or_else(|| anyhow!("bad_request: malformed PGM header"))
    };
    let width = parse_u(next_pgm_token(bytes, &mut pos)?)?;
    let height = parse_u(next_pgm_token(bytes, &mut pos)?)?;
    let maxval = parse_u(next_pgm_token(bytes, &mut pos)?)?;
    if width == 0 || height == 0 || width > 8192 || height > 8192 || maxval == 0 || maxval > 255 {
        bail!("bad_request: unsupported PGM dimensions/maxval");
    }
    if pos >= bytes.len() || !bytes[pos].is_ascii_whitespace() {
        bail!("bad_request: malformed PGM separator");
    }
    pos += 1;
    let need = width * height;
    if bytes.len() < pos + need {
        bail!("bad_request: truncated PGM pixel data");
    }
    let gray = bytes[pos..pos + need].to_vec();
    Ok(DecodedImage {
        width,
        height,
        gray,
        mime: "image/x-portable-graymap".to_string(),
        format: "pgm".to_string(),
    })
}

pub fn decode_bmp(bytes: &[u8]) -> Result<DecodedImage> {
    if bytes.len() < 54 || &bytes[..2] != b"BM" {
        bail!("bad_request: not a BMP image");
    }
    let offset = u32::from_le_bytes([bytes[10], bytes[11], bytes[12], bytes[13]]) as usize;
    let width_i = i32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]);
    let height_i = i32::from_le_bytes([bytes[22], bytes[23], bytes[24], bytes[25]]);
    let bpp = u16::from_le_bytes([bytes[28], bytes[29]]);
    let compression = u32::from_le_bytes([bytes[30], bytes[31], bytes[32], bytes[33]]);
    if width_i <= 0 || height_i == 0 || (bpp != 24 && bpp != 32) || compression != 0 {
        bail!("bad_request: only uncompressed 24/32-bit BMP is supported");
    }
    let width = width_i as usize;
    let height = height_i.unsigned_abs() as usize;
    let top_down = height_i < 0;
    let bytes_per_px = (bpp / 8) as usize;
    let row_bytes = width * bytes_per_px;
    let stride = (row_bytes + 3) & !3;
    if offset + stride * height > bytes.len() {
        bail!("bad_request: truncated BMP pixel data");
    }
    let mut gray = vec![0u8; width * height];
    for y in 0..height {
        let src_y = if top_down { y } else { height - 1 - y };
        let row = &bytes[offset + src_y * stride..offset + src_y * stride + row_bytes];
        for x in 0..width {
            let p = &row[x * bytes_per_px..x * bytes_per_px + 3];
            gray[y * width + x] = lum(p[2], p[1], p[0]);
        }
    }
    Ok(DecodedImage {
        width,
        height,
        gray,
        mime: "image/bmp".to_string(),
        format: "bmp".to_string(),
    })
}

pub fn decode_image_bytes(bytes: &[u8]) -> Result<DecodedImage> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        decode_png(bytes)
    } else if bytes.starts_with(b"P5") {
        decode_pgm(bytes)
    } else if bytes.starts_with(b"BM") {
        decode_bmp(bytes)
    } else {
        bail!("bad_request: unsupported image format (supported: PNG, P5 PGM, BMP)")
    }
}

/// Decode a `data:image/...;base64,...` URI or a bare base64 payload.
pub fn decode_data_uri(uri: &str) -> Result<(DecodedImage, Vec<u8>)> {
    let payload = if let Some(comma) = uri.find(',') {
        let head = &uri[..comma];
        if !head.starts_with("data:") {
            bail!("bad_request: invalid image data URI");
        }
        if !head.contains("base64") {
            bail!("bad_request: image data URI must be base64 encoded");
        }
        &uri[comma + 1..]
    } else {
        uri
    };
    let bytes = base64_decode(payload)?;
    let decoded = decode_image_bytes(&bytes)?;
    Ok((decoded, bytes))
}

// ---------------------------------------------------------------------------
// Image processing: resize, region detection, pHash, descriptors
// ---------------------------------------------------------------------------

pub fn halve_if_wide(gray: &[u8], width: usize, height: usize) -> (Vec<u8>, usize, usize) {
    let mut cur = gray.to_vec();
    let mut w = width;
    let mut h = height;
    while w > 1000 && w >= 2 && h >= 2 {
        let nw = w / 2;
        let nh = h / 2;
        let mut next = vec![0u8; nw * nh];
        for y in 0..nh {
            for x in 0..nw {
                let a = u32::from(cur[(2 * y) * w + 2 * x]);
                let b = u32::from(cur[(2 * y) * w + 2 * x + 1]);
                let c = u32::from(cur[(2 * y + 1) * w + 2 * x]);
                let d = u32::from(cur[(2 * y + 1) * w + 2 * x + 1]);
                next[y * nw + x] = ((a + b + c + d) / 4) as u8;
            }
        }
        cur = next;
        w = nw;
        h = nh;
    }
    (cur, w, h)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

impl Region {
    pub fn full(width: usize, height: usize) -> Region {
        Region {
            x: 0,
            y: 0,
            width,
            height,
        }
    }
}

/// Clean-room card region detection: if the image border ring is a uniform
/// background, crop to the bounding box of pixels that differ from it.
/// Otherwise treat the image as an already-cropped card.
pub fn detect_card_region(gray: &[u8], width: usize, height: usize) -> Region {
    if width < 8 || height < 8 {
        return Region::full(width, height);
    }
    let mut border_sum = 0u64;
    let mut border_count = 0u64;
    let mut border_vals: Vec<u8> = Vec::new();
    for x in 0..width {
        for y in [0usize, 1, height - 2, height - 1] {
            let v = gray[y * width + x];
            border_vals.push(v);
            border_sum += u64::from(v);
            border_count += 1;
        }
    }
    for y in 0..height {
        for x in [0usize, 1, width - 2, width - 1] {
            let v = gray[y * width + x];
            border_vals.push(v);
            border_sum += u64::from(v);
            border_count += 1;
        }
    }
    if border_count == 0 {
        return Region::full(width, height);
    }
    let bg = (border_sum / border_count) as i32;
    let dev_sum: u64 = border_vals
        .iter()
        .map(|&v| u64::from((i32::from(v) - bg).unsigned_abs()))
        .sum();
    let mean_dev = dev_sum as f64 / border_count as f64;
    if mean_dev > 10.0 {
        return Region::full(width, height);
    }
    let mut min_x = width;
    let mut min_y = height;
    let mut max_x = 0usize;
    let mut max_y = 0usize;
    let mut found = false;
    for y in 0..height {
        for x in 0..width {
            let diff = (i32::from(gray[y * width + x]) - bg).abs();
            if diff > 20 {
                found = true;
                if x < min_x {
                    min_x = x;
                }
                if x > max_x {
                    max_x = x;
                }
                if y < min_y {
                    min_y = y;
                }
                if y > max_y {
                    max_y = y;
                }
            }
        }
    }
    if !found {
        return Region::full(width, height);
    }
    let x0 = min_x;
    let y0 = min_y;
    let w = max_x - min_x + 1;
    let h = max_y - min_y + 1;
    let area = w * h;
    if w < 20 || h < 20 || area * 5 < width * height * 2 || (w == width && h == height) {
        Region::full(width, height)
    } else {
        Region { x: x0, y: y0, width: w, height: h }
    }
}

pub fn crop_region(gray: &[u8], width: usize, height: usize, r: Region) -> Vec<u8> {
    let mut out = vec![0u8; r.width * r.height];
    for y in 0..r.height {
        let sy = r.y + y;
        if sy >= height {
            break;
        }
        for x in 0..r.width {
            let sx = r.x + x;
            if sx >= width {
                break;
            }
            out[y * r.width + x] = gray[sy * width + sx];
        }
    }
    out
}

/// Bilinear resize of an 8-bit gray image to `new_w x new_h`.
pub fn resize_gray(gray: &[u8], width: usize, height: usize, new_w: usize, new_h: usize) -> Vec<u8> {
    let mut out = vec![0u8; new_w * new_h];
    if width == 0 || height == 0 || new_w == 0 || new_h == 0 {
        return out;
    }
    for y in 0..new_h {
        let fy = if new_h > 1 {
            y as f64 * (height - 1) as f64 / (new_h - 1) as f64
        } else {
            0.0
        };
        let y0 = fy.floor() as usize;
        let y1 = (y0 + 1).min(height - 1);
        let wy = fy - y0 as f64;
        for x in 0..new_w {
            let fx = if new_w > 1 {
                x as f64 * (width - 1) as f64 / (new_w - 1) as f64
            } else {
                0.0
            };
            let x0 = fx.floor() as usize;
            let x1 = (x0 + 1).min(width - 1);
            let wx = fx - x0 as f64;
            let p00 = f64::from(gray[y0 * width + x0]);
            let p10 = f64::from(gray[y0 * width + x1]);
            let p01 = f64::from(gray[y1 * width + x0]);
            let p11 = f64::from(gray[y1 * width + x1]);
            let top = p00 * (1.0 - wx) + p10 * wx;
            let bot = p01 * (1.0 - wx) + p11 * wx;
            let val = top * (1.0 - wy) + bot * wy;
            out[y * new_w + x] = val.round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// Perceptual average hash (16x16 = 256 bits, returned as 32 bytes).
pub fn compute_phash(norm_gray: &[u8], width: usize, height: usize) -> [u8; 32] {
    let small = resize_gray(norm_gray, width, height, 16, 16);
    let sum: u32 = small.iter().map(|&v| u32::from(v)).sum();
    let mean = sum as f64 / 256.0;
    let mut bits = [0u8; 32];
    for (i, &v) in small.iter().enumerate() {
        if f64::from(v) >= mean {
            bits[i / 8] |= 1u8 << (i % 8);
        }
    }
    bits
}

pub fn phash_hex(bits: &[u8; 32]) -> String {
    let mut s = String::with_capacity(64);
    for &b in bits {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

pub fn phash_distance(a: &[u8; 32], b: &[u8; 32]) -> u32 {
    a.iter()
        .zip(b.iter())
        .map(|(x, y)| (x ^ y).count_ones())
        .sum()
}

pub fn phash_from_hex(hexstr: &str) -> Option<[u8; 32]> {
    if hexstr.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[i] = u8::from_str_radix(&hexstr[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

fn lcg_next(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    *state
}

fn brief_pairs() -> Vec<(i32, i32, i32, i32)> {
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut pairs = Vec::with_capacity(64);
    while pairs.len() < 64 {
        let mut vals = [0i32; 4];
        for v in vals.iter_mut() {
            *v = (lcg_next(&mut state) % 15) as i32 - 7;
        }
        if vals[0] == vals[2] && vals[1] == vals[3] {
            continue;
        }
        pairs.push((vals[0], vals[1], vals[2], vals[3]));
    }
    pairs
}

/// Clean-room ORB-like keypoint + binary descriptor extraction.
/// Returns (keypoints, descriptors). Keypoints are selected by local gradient
/// magnitude with non-maximum spacing; descriptors are 64-bit BRIEF-like
/// comparisons over fixed deterministic offset pairs.
pub fn extract_descriptors(norm_gray: &[u8], width: usize, height: usize) -> (Vec<(usize, usize)>, Vec<u64>) {
    if width < 20 || height < 20 {
        return (Vec::new(), Vec::new());
    }
    let margin = 8usize;
    let mut candidates: Vec<(u32, usize, usize)> = Vec::new();
    for y in margin..height.saturating_sub(margin) {
        for x in margin..width.saturating_sub(margin) {
            let left = i32::from(norm_gray[y * width + x - 1]);
            let right = i32::from(norm_gray[y * width + x + 1]);
            let up = i32::from(norm_gray[(y - 1) * width + x]);
            let down = i32::from(norm_gray[(y + 1) * width + x]);
            let score = (right - left).abs() + (down - up).abs();
            if score >= 24 {
                candidates.push((score as u32, x, y));
            }
        }
    }
    candidates.sort_by(|a, b| b.0.cmp(&a.0).then(a.2.cmp(&b.2)).then(a.1.cmp(&b.1)));
    let mut keypoints: Vec<(usize, usize)> = Vec::new();
    for (_score, x, y) in candidates {
        if keypoints.len() >= MAX_DESCRIPTORS {
            break;
        }
        let too_close = keypoints.iter().any(|&(kx, ky)| {
            let dx = kx as i32 - x as i32;
            let dy = ky as i32 - y as i32;
            dx * dx + dy * dy < 9
        });
        if !too_close {
            keypoints.push((x, y));
        }
    }
    let pairs = brief_pairs();
    let mut descriptors = Vec::with_capacity(keypoints.len());
    for &(x, y) in &keypoints {
        let mut desc = 0u64;
        for (bit, &(dx1, dy1, dx2, dy2)) in pairs.iter().enumerate() {
            let ax = (x as i32 + dx1) as usize;
            let ay = (y as i32 + dy1) as usize;
            let bx = (x as i32 + dx2) as usize;
            let by = (y as i32 + dy2) as usize;
            let a = norm_gray[ay * width + ax];
            let b = norm_gray[by * width + bx];
            if a < b {
                desc |= 1u64 << bit;
            }
        }
        descriptors.push(desc);
    }
    (keypoints, descriptors)
}

/// Count ratio-test matches (NORM_HAMMING, 0.75 ratio) between probe and card descriptors.
pub fn match_descriptors(probe: &[u64], card: &[u64]) -> i64 {
    if probe.is_empty() || card.len() < 2 {
        return 0;
    }
    let mut good = 0i64;
    for &p in probe {
        let mut d1 = u32::MAX;
        let mut d2 = u32::MAX;
        for &c in card {
            let d = (p ^ c).count_ones();
            if d < d1 {
                d2 = d1;
                d1 = d;
            } else if d < d2 {
                d2 = d;
            }
        }
        if d1 != u32::MAX && d2 != u32::MAX {
            let passed = (f64::from(d1) < 0.75 * f64::from(d2)) || (d1 == 0 && d2 > 0);
            if passed {
                good += 1;
            }
        }
    }
    good
}

/// Full normalization pipeline used for both indexing and probing.
pub fn prepare_probe(gray: &[u8], width: usize, height: usize) -> (Region, Vec<u8>) {
    let (halved, w, h) = halve_if_wide(gray, width, height);
    let region = detect_card_region(&halved, w, h);
    let cropped = crop_region(&halved, w, h, region);
    let norm = resize_gray(&cropped, region.width, region.height, NORM_W, NORM_H);
    (region, norm)
}

pub fn index_image(gray: &[u8], width: usize, height: usize) -> Result<(String, Vec<u64>, usize, Region)> {
    if gray.len() != width * height {
        bail!("bad_request: image buffer size mismatch");
    }
    let (region, norm) = prepare_probe(gray, width, height);
    let phash = compute_phash(&norm, NORM_W, NORM_H);
    let (kps, desc) = extract_descriptors(&norm, NORM_W, NORM_H);
    Ok((phash_hex(&phash), desc, kps.len(), region))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_roundtrip() {
        for sample in [b"".as_slice(), b"a", b"ab", b"abc", b"hello world"] {
            let enc = base64_encode(sample);
            let dec = base64_decode(&enc).unwrap();
            assert_eq!(dec, sample);
        }
        assert!(base64_decode("!!!!").is_err());
    }

    #[test]
    fn pgm_and_bmp_decode() {
        let mut pgm = b"P5\n# comment\n4 2\n255\n".to_vec();
        pgm.extend_from_slice(&[0, 10, 20, 30, 40, 50, 60, 70]);
        let img = decode_pgm(&pgm).unwrap();
        assert_eq!(img.width, 4);
        assert_eq!(img.height, 2);
        assert_eq!(img.gray[0], 0);
        assert_eq!(img.gray[7], 70);
        assert!(decode_image_bytes(b"not an image").is_err());
    }
}

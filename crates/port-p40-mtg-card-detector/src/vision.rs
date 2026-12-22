//! Classical-CV card rectangle detection, perceptual fingerprints and
//! nearest-match scoring — pure Rust, no Python/OpenCV/TensorFlow.

use crate::png::Image;
use serde_json::{json, Value};

pub const CARD_ASPECT: f64 = 63.0 / 88.0;
pub const MAX_COMBINED_DISTANCE: u32 = 30;
pub const AMBIGUOUS_MARGIN: u32 = 2;

#[derive(Clone, Debug, PartialEq)]
pub struct Detection {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
    pub aspect_ratio: f64,
    pub fill_ratio: f64,
    pub confidence: f64,
}

impl Detection {
    pub fn to_json(&self) -> Value {
        json!({
            "box": {
                "x": self.x,
                "y": self.y,
                "width": self.width,
                "height": self.height
            },
            "aspect_ratio": round4(self.aspect_ratio),
            "fill_ratio": round4(self.fill_ratio),
            "detection_confidence": round4(self.confidence)
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fingerprint {
    pub dhash: u64,
    pub ahash: u64,
    pub color: [u8; 48],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Comparison {
    pub dhash_distance: u32,
    pub ahash_distance: u32,
    pub color_delta: u32,
    pub combined: u32,
}

pub fn round4(v: f64) -> f64 {
    (v * 10_000.0).round() / 10_000.0
}

fn color_distance(a: [u8; 3], b: [u8; 3]) -> u32 {
    (a[0] as i32 - b[0] as i32).unsigned_abs()
        + (a[1] as i32 - b[1] as i32).unsigned_abs()
        + (a[2] as i32 - b[2] as i32).unsigned_abs()
}

fn background_color(img: &Image) -> [u8; 3] {
    let mut sum = [0u64; 3];
    let mut count = 0u64;
    let mut add = |p: [u8; 3]| {
        sum[0] += p[0] as u64;
        sum[1] += p[1] as u64;
        sum[2] += p[2] as u64;
        count += 1;
    };
    for x in 0..img.width {
        add(img.get(x, 0));
        add(img.get(x, img.height - 1));
    }
    for y in 1..img.height.saturating_sub(1) {
        add(img.get(0, y));
        add(img.get(img.width - 1, y));
    }
    if count == 0 {
        return [255, 255, 255];
    }
    [
        (sum[0] / count) as u8,
        (sum[1] / count) as u8,
        (sum[2] / count) as u8,
    ]
}

/// Detect upright card-like rectangles via background foreground segmentation
/// and connected components. Boxes are sorted left-to-right, then top-to-bottom.
pub fn detect_cards(img: &Image) -> Vec<Detection> {
    if img.width < 8 || img.height < 8 {
        return Vec::new();
    }
    let bg = background_color(img);
    let w = img.width;
    let h = img.height;
    let mut mask = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            let d = color_distance(img.get(x, y), bg);
            mask[y * w + x] = d > 12;
        }
    }
    let mut visited = vec![false; w * h];
    let mut detections = Vec::new();
    for start in 0..w * h {
        if !mask[start] || visited[start] {
            continue;
        }
        let mut stack = vec![start];
        visited[start] = true;
        let mut area = 0usize;
        let mut min_x = w;
        let mut max_x = 0usize;
        let mut min_y = h;
        let mut max_y = 0usize;
        while let Some(idx) = stack.pop() {
            let x = idx % w;
            let y = idx / w;
            area += 1;
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
            if x > 0 {
                let n = idx - 1;
                if mask[n] && !visited[n] {
                    visited[n] = true;
                    stack.push(n);
                }
            }
            if x + 1 < w {
                let n = idx + 1;
                if mask[n] && !visited[n] {
                    visited[n] = true;
                    stack.push(n);
                }
            }
            if y > 0 {
                let n = idx - w;
                if mask[n] && !visited[n] {
                    visited[n] = true;
                    stack.push(n);
                }
            }
            if y + 1 < h {
                let n = idx + w;
                if mask[n] && !visited[n] {
                    visited[n] = true;
                    stack.push(n);
                }
            }
        }
        if area < 200 {
            continue;
        }
        let bw = max_x - min_x + 1;
        let bh = max_y - min_y + 1;
        if bw == 0 || bh == 0 {
            continue;
        }
        let aspect = bw as f64 / bh as f64;
        let fill = area as f64 / (bw * bh) as f64;
        if !(0.55..=0.88).contains(&aspect) || fill < 0.80 {
            continue;
        }
        let aspect_score = (1.0 - (aspect - CARD_ASPECT).abs() / 0.25).clamp(0.0, 1.0);
        detections.push(Detection {
            x: min_x,
            y: min_y,
            width: bw,
            height: bh,
            aspect_ratio: aspect,
            fill_ratio: fill,
            confidence: round4(aspect_score * fill),
        });
    }
    if detections.is_empty() {
        // A full-frame card image has no contrasting background border; accept it
        // when the whole frame itself has card proportions.
        let aspect = w as f64 / h as f64;
        if (0.55..=0.88).contains(&aspect) {
            let aspect_score = (1.0 - (aspect - CARD_ASPECT).abs() / 0.25).clamp(0.0, 1.0);
            detections.push(Detection {
                x: 0,
                y: 0,
                width: w,
                height: h,
                aspect_ratio: aspect,
                fill_ratio: 1.0,
                confidence: round4(aspect_score),
            });
        }
    }
    detections.sort_by_key(|d| (d.x, d.y));
    detections
}

fn gray(p: [u8; 3]) -> f64 {
    (299.0 * p[0] as f64 + 587.0 * p[1] as f64 + 114.0 * p[2] as f64) / 1000.0
}

fn resize_gray(img: &Image, tw: usize, th: usize) -> Vec<f64> {
    let mut out = vec![0.0f64; tw * th];
    for ty in 0..th {
        let y0 = ty * img.height / th;
        let y1 = ((ty + 1) * img.height / th).max(y0 + 1).min(img.height);
        for tx in 0..tw {
            let x0 = tx * img.width / tw;
            let x1 = ((tx + 1) * img.width / tw).max(x0 + 1).min(img.width);
            let mut sum = 0.0f64;
            let mut n = 0usize;
            for y in y0..y1 {
                for x in x0..x1 {
                    sum += gray(img.get(x, y));
                    n += 1;
                }
            }
            out[ty * tw + tx] = if n > 0 { sum / n as f64 } else { 0.0 };
        }
    }
    out
}

pub fn fingerprint(img: &Image) -> Fingerprint {
    // dHash: 9x8 grayscale, compare horizontally adjacent pixels.
    let g9x8 = resize_gray(img, 9, 8);
    let mut dhash = 0u64;
    for y in 0..8 {
        for x in 0..8 {
            if g9x8[y * 9 + x] > g9x8[y * 9 + x + 1] {
                dhash |= 1u64 << (y * 8 + x);
            }
        }
    }
    // aHash: 8x8 grayscale compared against its mean.
    let g8x8 = resize_gray(img, 8, 8);
    let mean: f64 = g8x8.iter().sum::<f64>() / 64.0;
    let mut ahash = 0u64;
    for (i, v) in g8x8.iter().enumerate() {
        if *v >= mean {
            ahash |= 1u64 << i;
        }
    }
    // 4x4 colour signature (16 cells x RGB).
    let mut color = [0u8; 48];
    for ty in 0..4 {
        let y0 = ty * img.height / 4;
        let y1 = ((ty + 1) * img.height / 4).max(y0 + 1).min(img.height);
        for tx in 0..4 {
            let x0 = tx * img.width / 4;
            let x1 = ((tx + 1) * img.width / 4).max(x0 + 1).min(img.width);
            let (mut sr, mut sg, mut sb, mut n) = (0u64, 0u64, 0u64, 0u64);
            for y in y0..y1 {
                for x in x0..x1 {
                    let p = img.get(x, y);
                    sr += p[0] as u64;
                    sg += p[1] as u64;
                    sb += p[2] as u64;
                    n += 1;
                }
            }
            let base = (ty * 4 + tx) * 3;
            if n > 0 {
                color[base] = (sr / n) as u8;
                color[base + 1] = (sg / n) as u8;
                color[base + 2] = (sb / n) as u8;
            }
        }
    }
    Fingerprint {
        dhash,
        ahash,
        color,
    }
}

pub fn compare(a: &Fingerprint, b: &Fingerprint) -> Comparison {
    let dhash_distance = (a.dhash ^ b.dhash).count_ones();
    let ahash_distance = (a.ahash ^ b.ahash).count_ones();
    let mut total: u32 = 0;
    for i in 0..48 {
        total += (a.color[i] as i32 - b.color[i] as i32).unsigned_abs();
    }
    let color_delta = (total + 24) / 48;
    let combined = dhash_distance + ahash_distance + color_delta;
    Comparison {
        dhash_distance,
        ahash_distance,
        color_delta,
        combined,
    }
}

pub fn confidence_for(combined: u32) -> f64 {
    let c = (1.0 - combined as f64 / 120.0).clamp(0.0, 1.0);
    round4(c)
}

pub fn fingerprint_to_json(fp: &Fingerprint) -> Value {
    json!({
        "dhash": format!("{:016x}", fp.dhash),
        "ahash": format!("{:016x}", fp.ahash),
        "color": fp.color.iter().map(|v| json!(v)).collect::<Vec<_>>()
    })
}

pub fn fingerprint_from_parts(dhash_hex: &str, ahash_hex: &str, color: &[u8; 48]) -> Option<Fingerprint> {
    let dhash = u64::from_str_radix(dhash_hex, 16).ok()?;
    let ahash = u64::from_str_radix(ahash_hex, 16).ok()?;
    Some(Fingerprint {
        dhash,
        ahash,
        color: *color,
    })
}

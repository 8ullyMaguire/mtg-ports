//! Deterministic SVG, PDF and PNG rendering for P35 label sheets.
//!
//! All three outputs are generated from one shared paint-operation list per page so
//! geometry and label text stay aligned. No external font files or CDN are referenced:
//! SVG uses a generic font stack, PDF uses the built-in Type1 Helvetica metrics-only
//! fonts, and PNG uses a small in-binary 5x7 bitmap font.

use crate::{png, variant_accent_rgb, SheetLabel, SheetLayout, ATTRIBUTION};
use anyhow::{bail, Result};

const DARK: [u8; 3] = [0x11, 0x18, 0x27];
const GRAY: [u8; 3] = [0x4b, 0x55, 0x63];
const SLOT: [u8; 3] = [0x9c, 0xa3, 0xaf];
const WHITE: [u8; 3] = [0xff, 0xff, 0xff];

#[derive(Clone, Debug)]
pub enum PaintOp {
    Rect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        fill: Option<[u8; 3]>,
        stroke: Option<[u8; 3]>,
        stroke_w: f64,
        dash: bool,
    },
    Line {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        color: [u8; 3],
        width: f64,
    },
    Text {
        x: f64,
        y: f64,
        text: String,
        size: f64,
        color: [u8; 3],
        bold: bool,
    },
}

pub(crate) fn fmt_num(v: f64) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    let s = format!("{:.3}", v);
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-0" {
        "0".into()
    } else {
        trimmed.to_string()
    }
}

fn hex(rgb: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

fn svg_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn page_paint_ops(layout: &SheetLayout, page: i64) -> Vec<PaintOp> {
    let mut ops = vec![PaintOp::Rect {
        x: 0.0,
        y: 0.0,
        w: layout.page_width_pt,
        h: layout.page_height_pt,
        fill: Some(WHITE),
        stroke: None,
        stroke_w: 0.0,
        dash: false,
    }];
    let accent = variant_accent_rgb(&layout.variant);
    for label in layout.labels.iter().filter(|l| l.page == page) {
        match layout.layout.as_str() {
            "card" => push_card_ops(&mut ops, label, accent),
            "sheet" => push_sheet_ops(&mut ops, label, accent),
            _ => push_divider_ops(&mut ops, label, accent),
        }
    }
    if layout.layout == "sheet" {
        push_cut_ticks(&mut ops, layout, accent);
    }
    ops
}

/// Compact borderless sheet cell: set name over `CODE • Month YYYY`, reserved
/// symbol slot on the right. Mirrors the arrangement observed on the rendered
/// upstream Letter-landscape PDF sheets (text block left, symbol right, no box).
fn push_sheet_ops(ops: &mut Vec<PaintOp>, label: &SheetLabel, ink: [u8; 3]) {
    let pad = 3.0;
    let slot = (label.height_pt * 0.70)
        .min(label.width_pt * 0.16)
        .max(0.0);
    if slot >= 6.0 {
        let slot_x = label.x_pt + label.width_pt - pad - slot;
        let slot_y = label.y_pt + (label.height_pt - slot) / 2.0;
        ops.push(PaintOp::Rect {
            x: slot_x,
            y: slot_y,
            w: slot,
            h: slot,
            fill: None,
            stroke: Some(SLOT),
            stroke_w: 0.6,
            dash: true,
        });
    }
    let name_size = (label.height_pt * 0.40).clamp(6.0, 11.0);
    let detail_size = (label.height_pt * 0.24).clamp(4.5, 7.0);
    ops.push(PaintOp::Text {
        x: label.x_pt + pad,
        y: label.y_pt + label.height_pt * 0.46,
        text: label.name_line.clone(),
        size: name_size,
        color: ink,
        bold: true,
    });
    ops.push(PaintOp::Text {
        x: label.x_pt + pad,
        y: label.y_pt + label.height_pt * 0.80,
        text: label.detail_line.clone(),
        size: detail_size,
        color: ink,
        bold: false,
    });
}

/// Short crop marks in the page margins on every row/column boundary, matching
/// the cut-guide ticks observed on the rendered upstream sheet.
fn push_cut_ticks(ops: &mut Vec<PaintOp>, layout: &SheetLayout, ink: [u8; 3]) {
    let outer = 8.0;
    let inner = 18.0;
    let half_gutter = layout.gutter_pt / 2.0;
    for r in 0..=layout.rows {
        let y = (layout.margin_pt - half_gutter
            + r as f64 * (layout.label_height_pt + layout.gutter_pt))
            .clamp(6.0, layout.page_height_pt - 6.0);
        ops.push(PaintOp::Line {
            x1: outer,
            y1: y,
            x2: inner,
            y2: y,
            color: ink,
            width: 0.75,
        });
        ops.push(PaintOp::Line {
            x1: layout.page_width_pt - inner,
            y1: y,
            x2: layout.page_width_pt - outer,
            y2: y,
            color: ink,
            width: 0.75,
        });
    }
    for c in 0..=layout.cols {
        let x = (layout.margin_pt - half_gutter
            + c as f64 * (layout.label_width_pt + layout.gutter_pt))
            .clamp(6.0, layout.page_width_pt - 6.0);
        ops.push(PaintOp::Line {
            x1: x,
            y1: outer,
            x2: x,
            y2: inner,
            color: ink,
            width: 0.75,
        });
        ops.push(PaintOp::Line {
            x1: x,
            y1: layout.page_height_pt - inner,
            x2: x,
            y2: layout.page_height_pt - outer,
            color: ink,
            width: 0.75,
        });
    }
}

fn push_divider_ops(ops: &mut Vec<PaintOp>, label: &SheetLabel, accent: [u8; 3]) {
    let pad = 10.0;
    let slot = (label.height_pt - 2.0 * pad)
        .min(label.width_pt * 0.22)
        .max(0.0);
    let slot_x = label.x_pt + pad;
    let slot_y = label.y_pt + (label.height_pt - slot) / 2.0;
    let text_x = if slot >= 8.0 {
        slot_x + slot + 10.0
    } else {
        label.x_pt + pad
    };
    ops.push(PaintOp::Rect {
        x: label.x_pt,
        y: label.y_pt,
        w: label.width_pt,
        h: label.height_pt,
        fill: Some(WHITE),
        stroke: Some(DARK),
        stroke_w: 0.75,
        dash: false,
    });
    ops.push(PaintOp::Rect {
        x: label.x_pt,
        y: label.y_pt,
        w: 4.0,
        h: label.height_pt,
        fill: Some(accent),
        stroke: None,
        stroke_w: 0.0,
        dash: false,
    });
    if slot >= 8.0 {
        ops.push(PaintOp::Rect {
            x: slot_x,
            y: slot_y,
            w: slot,
            h: slot,
            fill: None,
            stroke: Some(SLOT),
            stroke_w: 0.75,
            dash: true,
        });
    }
    let code_size = (label.height_pt * 0.24).min(22.0).max(8.0);
    let name_size = (label.height_pt * 0.14).min(12.0).max(6.5);
    let detail_size = (label.height_pt * 0.10).min(8.5).max(5.5);
    ops.push(PaintOp::Text {
        x: text_x + 2.0,
        y: label.y_pt + label.height_pt * 0.42,
        text: label.code_line.clone(),
        size: code_size,
        color: DARK,
        bold: true,
    });
    ops.push(PaintOp::Text {
        x: text_x + 2.0,
        y: label.y_pt + label.height_pt * 0.68,
        text: label.name_line.clone(),
        size: name_size,
        color: DARK,
        bold: false,
    });
    ops.push(PaintOp::Text {
        x: text_x + 2.0,
        y: label.y_pt + label.height_pt * 0.86,
        text: label.detail_line.clone(),
        size: detail_size,
        color: GRAY,
        bold: false,
    });
    ops.push(PaintOp::Line {
        x1: label.x_pt + 4.0,
        y1: label.y_pt + label.height_pt - 5.0,
        x2: label.x_pt + label.width_pt - 5.0,
        y2: label.y_pt + label.height_pt - 5.0,
        color: accent,
        width: 0.5,
    });
}

fn push_card_ops(ops: &mut Vec<PaintOp>, label: &SheetLabel, accent: [u8; 3]) {
    let pad = 10.0;
    let header_h = (label.height_pt * 0.30).min(30.0).max(14.0);
    let lower_h = label.height_pt - header_h;
    ops.push(PaintOp::Rect {
        x: label.x_pt,
        y: label.y_pt,
        w: label.width_pt,
        h: label.height_pt,
        fill: Some(WHITE),
        stroke: Some(DARK),
        stroke_w: 0.75,
        dash: false,
    });
    ops.push(PaintOp::Rect {
        x: label.x_pt,
        y: label.y_pt,
        w: label.width_pt,
        h: header_h,
        fill: Some(accent),
        stroke: None,
        stroke_w: 0.0,
        dash: false,
    });
    let slot = (lower_h - 16.0)
        .min(label.width_pt * 0.18)
        .max(0.0);
    if slot >= 8.0 {
        let slot_x = label.x_pt + label.width_pt - pad - slot;
        let slot_y = label.y_pt + header_h + (lower_h - slot) / 2.0;
        ops.push(PaintOp::Rect {
            x: slot_x,
            y: slot_y,
            w: slot,
            h: slot,
            fill: None,
            stroke: Some(SLOT),
            stroke_w: 0.75,
            dash: true,
        });
    }
    let code_size = (header_h * 0.62).min(20.0).max(8.0);
    let name_size = (lower_h * 0.24).min(14.0).max(6.5);
    let detail_size = (lower_h * 0.15).min(9.0).max(5.5);
    ops.push(PaintOp::Text {
        x: label.x_pt + pad,
        y: label.y_pt + header_h * 0.70,
        text: label.code_line.clone(),
        size: code_size,
        color: WHITE,
        bold: true,
    });
    ops.push(PaintOp::Text {
        x: label.x_pt + pad,
        y: label.y_pt + header_h + lower_h * 0.40,
        text: label.name_line.clone(),
        size: name_size,
        color: DARK,
        bold: false,
    });
    ops.push(PaintOp::Text {
        x: label.x_pt + pad,
        y: label.y_pt + header_h + lower_h * 0.68,
        text: label.detail_line.clone(),
        size: detail_size,
        color: GRAY,
        bold: false,
    });
}

pub fn render_layout(layout: &SheetLayout, format: &str) -> Result<Vec<u8>> {
    match format {
        "svg" => Ok(render_svg(layout).into_bytes()),
        "pdf" => render_pdf(layout),
        "png" => png::render_png(layout),
        other => bail!("bad_query: format must be pdf, svg or png (got '{other}')"),
    }
}

// ---------------------------------------------------------------------------
// SVG
// ---------------------------------------------------------------------------

fn render_svg(layout: &SheetLayout) -> String {
    let pages = layout.pages.max(1);
    let total_h = layout.page_height_pt * pages as f64;
    let mut out = String::new();
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    out.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}pt\" height=\"{h}pt\" viewBox=\"0 0 {w} {h}\" data-port=\"p35-mtg-printable-labels\" data-layout=\"{layout}\" data-variant=\"{variant}\" data-page-size=\"{ps}\" data-pages=\"{pages}\">\n",
        w = fmt_num(layout.page_width_pt),
        h = fmt_num(total_h),
        layout = svg_escape(&layout.layout),
        variant = svg_escape(&layout.variant),
        ps = svg_escape(&layout.page_size),
        pages = pages,
    ));
    out.push_str(&format!(
        "<title>{} labels - clean-room P35 port</title>\n",
        svg_escape(&layout.layout)
    ));
    out.push_str(&format!(
        "<desc>{}</desc>\n",
        svg_escape(ATTRIBUTION)
    ));
    for page in 1..=pages {
        let offset = (page as f64 - 1.0) * layout.page_height_pt;
        out.push_str(&format!(
            "<g id=\"page-{page}\" data-page=\"{page}\" transform=\"translate(0,{})\">\n",
            fmt_num(offset)
        ));
        for op in page_paint_ops(layout, page) {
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
                    let fill_attr = fill
                        .map(|c| hex(c))
                        .unwrap_or_else(|| "none".to_string());
                    let mut attrs = format!(
                        "x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{}\"",
                        fmt_num(x),
                        fmt_num(y),
                        fmt_num(w),
                        fmt_num(h),
                        fill_attr
                    );
                    if let Some(sc) = stroke {
                        attrs.push_str(&format!(
                            " stroke=\"{}\" stroke-width=\"{}\"",
                            hex(sc),
                            fmt_num(stroke_w)
                        ));
                        if dash {
                            attrs.push_str(" stroke-dasharray=\"3 2\"");
                        }
                    }
                    out.push_str(&format!("<rect {attrs}/>\n"));
                }
                PaintOp::Line {
                    x1,
                    y1,
                    x2,
                    y2,
                    color,
                    width,
                } => {
                    out.push_str(&format!(
                        "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"{}\"/>\n",
                        fmt_num(x1),
                        fmt_num(y1),
                        fmt_num(x2),
                        fmt_num(y2),
                        hex(color),
                        fmt_num(width)
                    ));
                }
                PaintOp::Text {
                    x,
                    y,
                    text,
                    size,
                    color,
                    bold,
                } => {
                    let weight = if bold { "bold" } else { "normal" };
                    out.push_str(&format!(
                        "<text x=\"{}\" y=\"{}\" font-family=\"Helvetica, Arial, sans-serif\" font-size=\"{}\" font-weight=\"{}\" fill=\"{}\">{}</text>\n",
                        fmt_num(x),
                        fmt_num(y),
                        fmt_num(size),
                        weight,
                        hex(color),
                        svg_escape(&text)
                    ));
                }
            }
        }
        out.push_str("</g>\n");
    }
    out.push_str("</svg>\n");
    out
}

// ---------------------------------------------------------------------------
// PDF
// ---------------------------------------------------------------------------

fn pdf_color(c: [u8; 3]) -> String {
    format!(
        "{:.3} {:.3} {:.3}",
        c[0] as f64 / 255.0,
        c[1] as f64 / 255.0,
        c[2] as f64 / 255.0
    )
}

fn pdf_escape_text(input: &str) -> String {
    let mut out = String::new();
    for ch in input.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '(' => out.push_str("\\("),
            ')' => out.push_str("\\)"),
            '\u{2022}' => out.push_str("\\225"),
            c if c.is_ascii() && !c.is_ascii_control() => out.push(c),
            _ => out.push('?'),
        }
    }
    out
}

fn page_content_pdf(layout: &SheetLayout, page: i64) -> String {
    let page_h = layout.page_height_pt;
    let mut s = String::new();
    for op in page_paint_ops(layout, page) {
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
                let py = page_h - (y + h);
                if dash {
                    s.push_str("[3 2] 0 d\n");
                }
                if let Some(fc) = fill {
                    s.push_str(&format!("{} rg\n", pdf_color(fc)));
                }
                if let Some(sc) = stroke {
                    s.push_str(&format!("{} RG\n{} w\n", pdf_color(sc), fmt_num(stroke_w)));
                }
                s.push_str(&format!(
                    "{} {} {} {} re\n",
                    fmt_num(x),
                    fmt_num(py),
                    fmt_num(w),
                    fmt_num(h)
                ));
                match (fill, stroke) {
                    (Some(_), Some(_)) => s.push_str("B\n"),
                    (Some(_), None) => s.push_str("f\n"),
                    (None, Some(_)) => s.push_str("S\n"),
                    (None, None) => s.push_str("n\n"),
                }
                if dash {
                    s.push_str("[] 0 d\n");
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
                s.push_str(&format!(
                    "{} RG\n{} w\n{} {} m\n{} {} l\nS\n",
                    pdf_color(color),
                    fmt_num(width),
                    fmt_num(x1),
                    fmt_num(page_h - y1),
                    fmt_num(x2),
                    fmt_num(page_h - y2)
                ));
            }
            PaintOp::Text {
                x,
                y,
                text,
                size,
                color,
                bold,
            } => {
                let font = if bold { "/F2" } else { "/F1" };
                s.push_str(&format!(
                    "BT {} {:.2} Tf {} rg 1 0 0 1 {} {} Tm ({}) Tj ET\n",
                    font,
                    size,
                    pdf_color(color),
                    fmt_num(x),
                    fmt_num(page_h - y),
                    pdf_escape_text(&text)
                ));
            }
        }
    }
    s
}

fn render_pdf(layout: &SheetLayout) -> Result<Vec<u8>> {
    let pages = layout.pages.max(1);
    let mut objects: Vec<String> = Vec::new();
    let kids: Vec<String> = (0..pages)
        .map(|i| format!("{} 0 R", 6 + 2 * i))
        .collect();
    objects.push("<< /Type /Catalog /Pages 2 0 R >>".into());
    objects.push(format!(
        "<< /Type /Pages /Kids [{}] /Count {} >>",
        kids.join(" "),
        pages
    ));
    objects.push(
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
    );
    objects.push(
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>"
            .into(),
    );
    objects.push(format!(
        "<< /Title (P35 printable set labels) /Creator (port-p35-mtg-printable-labels {}) /Producer (mtg-ports clean-room parity port) /Subject ({}) >>",
        port_core::VERSION,
        pdf_escape_text(ATTRIBUTION)
    ));
    for page in 1..=pages {
        let content = page_content_pdf(layout, page);
        let content_id = 7 + 2 * (page - 1) as usize;
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {} 0 R >>",
            fmt_num(layout.page_width_pt),
            fmt_num(layout.page_height_pt),
            content_id
        ));
        objects.push(format!(
            "<< /Length {} >>\nstream\n{}endstream",
            content.len(),
            content
        ));
    }

    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
    let mut offsets: Vec<usize> = Vec::new();
    for (i, obj) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", i + 1, obj).as_bytes());
    }
    let xref_pos = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for off in &offsets {
        out.extend_from_slice(format!("{:010} 00000 n \n", off).as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R /Info 5 0 R >>\nstartxref\n{}\n%%EOF\n",
            objects.len() + 1,
            xref_pos
        )
        .as_bytes(),
    );
    Ok(out)
}

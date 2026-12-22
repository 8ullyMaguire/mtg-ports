//! Minimal deterministic PDF writer + printable card sheet (9 cards per A4 page, 3x3).

use crate::render::{zlib_store, RgbImage};
use crate::PortResult;

pub const CARDS_PER_PAGE: usize = 9;
pub const CARDS_PER_ROW: usize = 3;
/// Card width in PDF points: 63 mm.
pub const SLOT_W: f32 = 178.58;
/// Card height in PDF points: 88 mm.
pub const SLOT_H: f32 = SLOT_W * 88.0 / 63.0;
const GAP_X: f32 = 8.0;
const GAP_Y: f32 = 8.0;
const PAGE_W: f32 = 595.0;
const PAGE_H: f32 = 842.0;

struct PdfDoc {
    objects: Vec<Vec<u8>>,
    /// (object number, resource name) per added image.
    pub images: Vec<(usize, String)>,
    pages: Vec<usize>,
    font_obj: usize,
}

impl PdfDoc {
    fn new() -> PdfDoc {
        // Objects 1 (Catalog) and 2 (Pages) are reserved and filled at render time.
        PdfDoc {
            objects: vec![Vec::new(), Vec::new()],
            images: Vec::new(),
            pages: Vec::new(),
            font_obj: 0,
        }
    }

    fn add_object(&mut self, body: Vec<u8>) -> usize {
        self.objects.push(body);
        self.objects.len()
    }

    fn add_image(&mut self, img: &RgbImage) -> usize {
        let compressed = zlib_store(&img.rgb);
        let mut body = Vec::new();
        body.extend_from_slice(
            format!(
                "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream\n",
                img.w,
                img.h,
                compressed.len()
            )
            .as_bytes(),
        );
        body.extend_from_slice(&compressed);
        body.extend_from_slice(b"\nendstream");
        let obj_num = self.add_object(body);
        let name = format!("Im{}", obj_num);
        self.images.push((obj_num, name.clone()));
        obj_num
    }

    fn add_page(&mut self, content: &str, image_names: &[String]) {
        let content_obj = self.add_object(
            format!(
                "<< /Length {} >>\nstream\n{}\nendstream",
                content.len(),
                content
            )
            .into_bytes(),
        );
        let mut xobjects = String::new();
        for name in image_names {
            if let Some((obj, _)) = self.images.iter().find(|(_, n)| n == name) {
                xobjects.push_str(&format!("/{name} {obj} 0 R "));
            }
        }
        let page = self.add_object(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {PAGE_W} {PAGE_H}] /Resources << /XObject << {xobjects}>> >> /Contents {content_obj} 0 R >>"
            )
            .into_bytes(),
        );
        self.pages.push(page);
    }

    fn render(mut self) -> Vec<u8> {
        let kids: String = self
            .pages
            .iter()
            .map(|p| format!("{p} 0 R"))
            .collect::<Vec<_>>()
            .join(" ");
        self.objects[0] =
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec();
        self.objects[1] = format!(
            "<< /Type /Pages /Kids [{kids}] /Count {} >>",
            self.pages.len()
        )
        .into_bytes();
        let mut out: Vec<u8> = Vec::new();
        out.extend_from_slice(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n");
        let mut offsets = vec![0usize; self.objects.len()];
        for (idx, body) in self.objects.iter().enumerate() {
            offsets[idx] = out.len();
            out.extend_from_slice(format!("{} 0 obj\n", idx + 1).as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref_pos = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n", self.objects.len() + 1).as_bytes());
        out.extend_from_slice(b"0000000000 65535 f \n");
        for off in &offsets {
            out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
                self.objects.len() + 1
            )
            .as_bytes(),
        );
        out
    }
}

fn pdf_escape(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        match ch {
            '(' | ')' | '\\' => {
                out.push('\\');
                out.push(ch);
            }
            c if c.is_ascii_graphic() || c == ' ' => out.push(c),
            _ => out.push('?'),
        }
    }
    out
}

fn image_op(name: &str, x: f32, y: f32, w: f32, h: f32) -> String {
    format!("q\n{w:.2} 0 0 {h:.2} {x:.2} {y:.2} cm\n/{name} Do\nQ\n")
}

fn rect_op(x: f32, y: f32, w: f32, h: f32) -> String {
    format!("0.5 w 0 0 0 RG\n{x:.2} {y:.2} {w:.2} {h:.2} re S\n")
}

fn text_op(x: f32, y: f32, size: f32, text: &str) -> String {
    format!(
        "BT /F1 {size:.1} Tf {x:.2} {y:.2} Td ({}) Tj ET\n",
        pdf_escape(text)
    )
}

fn doc_base(doc: &mut PdfDoc) {
    let font_obj = doc.add_object(
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    );
    doc.font_obj = font_obj;
}

fn add_page_with_font(doc: &mut PdfDoc, content: &str, names: &[String]) {
    let before = doc.pages.len();
    doc.add_page(content, names);
    let page_obj = doc.pages[before];
    let font_obj = doc.font_obj;
    let body = String::from_utf8_lossy(&doc.objects[page_obj - 1]).to_string();
    let patched = body.replace(
        "/Resources << /XObject",
        &format!("/Resources << /Font << /F1 {font_obj} 0 R >> /XObject"),
    );
    doc.objects[page_obj - 1] = patched.into_bytes();
}

/// Number of pages a sheet of `cards` cards occupies.
pub fn page_count(cards: usize) -> usize {
    cards.div_ceil(CARDS_PER_PAGE)
}

fn render_doc(images: &[RgbImage], single: bool) -> PortResult<Vec<u8>> {
    if images.is_empty() {
        return Err(crate::PortError::new(
            "empty_sheet",
            "no cards to place on the sheet",
        ));
    }
    let mut doc = PdfDoc::new();
    doc_base(&mut doc);
    if single {
        let img = &images[0];
        let img_obj = doc.add_image(img);
        let name = doc.images.last().map(|(_, n)| n.clone()).unwrap_or_default();
        let x = (PAGE_W - SLOT_W) / 2.0;
        let y = PAGE_H / 2.0 - SLOT_H / 2.0;
        let mut content = String::new();
        content.push_str(&image_op(&name, x, y, SLOT_W, SLOT_H));
        content.push_str(&rect_op(x, y, SLOT_W, SLOT_H));
        content.push_str(&text_op(
            x,
            24.0,
            8.0,
            "p36-cardconjurer single card PDF - 63 x 88 mm",
        ));
        let _ = img_obj;
        add_page_with_font(&mut doc, &content, &[name]);
    } else {
        let grid_w = CARDS_PER_ROW as f32 * SLOT_W + (CARDS_PER_ROW as f32 - 1.0) * GAP_X;
        let grid_h = 3.0 * SLOT_H + 2.0 * GAP_Y;
        let x0 = (PAGE_W - grid_w) / 2.0;
        let top = PAGE_H - (PAGE_H - grid_h) / 2.0;
        for (page_idx, chunk) in images.chunks(CARDS_PER_PAGE).enumerate() {
            let mut content = String::new();
            let mut names = Vec::new();
            for (slot, img) in chunk.iter().enumerate() {
                doc.add_image(img);
                let name = doc
                    .images
                    .last()
                    .map(|(_, n)| n.clone())
                    .unwrap_or_default();
                let col = slot % CARDS_PER_ROW;
                let row = slot / CARDS_PER_ROW;
                let cx = x0 + col as f32 * (SLOT_W + GAP_X);
                let cy = top - row as f32 * (SLOT_H + GAP_Y) - SLOT_H;
                content.push_str(&image_op(&name, cx, cy, SLOT_W, SLOT_H));
                content.push_str(&rect_op(cx, cy, SLOT_W, SLOT_H));
                names.push(name);
            }
            let footer = format!(
                "p36-cardconjurer card sheet - page {} - cut on the outlines (63 x 88 mm)",
                page_idx + 1
            );
            content.push_str(&text_op(x0, 16.0, 7.0, &footer));
            add_page_with_font(&mut doc, &content, &names);
        }
    }
    let bytes = doc.render();
    if !is_valid_pdf(&bytes) {
        return Err(crate::PortError::new(
            "pdf_failed",
            "sheet PDF failed structural validation",
        ));
    }
    Ok(bytes)
}

/// Place card images 9 per A4 page (3x3, 63x88 mm slots) and return deterministic PDF bytes.
pub fn sheet_pdf(images: &[RgbImage]) -> PortResult<Vec<u8>> {
    render_doc(images, false)
}

/// Single-card PDF page centered on A4 at 63x88 mm.
pub fn single_card_pdf(images: &[RgbImage]) -> PortResult<Vec<u8>> {
    render_doc(images, true)
}

pub fn is_valid_pdf(bytes: &[u8]) -> bool {
    bytes.starts_with(b"%PDF-1.")
        && bytes.windows(5).any(|w| w == b"%%EOF")
        && bytes.windows(4).any(|w| w == b"xref")
        && bytes.windows(7).any(|w| w == b"trailer")
}

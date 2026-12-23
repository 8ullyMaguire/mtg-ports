//! Minimal clean-room XLSX (SpreadsheetML in a ZIP container) writer and reader.
//!
//! No third-party ZIP/XML crate is used. The writer emits deterministic stored
//! ZIP entries; the reader handles stored and deflated entries so a workbook
//! produced by a normal spreadsheet tool can be imported. Supports inline
//! strings, shared strings, numbers, booleans and formula text.

use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    Empty,
    Str(String),
    Num(String),
    /// Numeric cell carrying an explicit cell style index.
    StyledNum(String, u8),
    Formula(String),
}

/// Column presentation metadata (OOXML `cols` element).
///
/// Style index 0 is the default; style 1 is the currency cell format and
/// style 2 is the ISO date cell format declared in our minimal styles.xml.
#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    pub width: f64,
    pub hidden: bool,
    pub style: u8,
}

impl Column {
    pub fn width(width: f64) -> Self {
        Self { width, hidden: false, style: 0 }
    }
    pub fn hidden(width: f64) -> Self {
        Self { width, hidden: true, style: 0 }
    }
    pub fn styled(width: f64, style: u8) -> Self {
        Self { width, hidden: false, style }
    }
    pub fn hidden_styled(width: f64, style: u8) -> Self {
        Self { width, hidden: true, style }
    }
}

#[derive(Clone, Debug)]
pub struct Sheet {
    pub name: String,
    pub rows: Vec<Vec<Cell>>,
    /// Per-column widths/hidden/style metadata; empty means no `cols` element.
    pub columns: Vec<Column>,
    /// Freeze panes as `(frozen_columns, frozen_rows)`; `None` means no pane.
    pub freeze: Option<(usize, usize)>,
}

impl Sheet {
    pub fn new(name: impl Into<String>, rows: Vec<Vec<Cell>>) -> Self {
        Self { name: name.into(), rows, columns: Vec::new(), freeze: None }
    }
    pub fn with_columns(mut self, columns: Vec<Column>) -> Self {
        self.columns = columns;
        self
    }
    pub fn with_freeze(mut self, columns: usize, rows: usize) -> Self {
        self.freeze = Some((columns, rows));
        self
    }
}

#[derive(Clone, Debug)]
pub struct ReadSheet {
    pub name: String,
    pub rows: Vec<Vec<String>>,
}

fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for i in 0..256u32 {
        let mut c = i;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
        table[i as usize] = c;
    }
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc = table[((crc ^ b as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    !crc
}

fn write_zip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        let offset = out.len() as u32;
        let crc = crc32(data);
        let n = name.as_bytes();
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // stored
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0x0021u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(n.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(n);
        out.extend_from_slice(data);

        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0x0021u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(n.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(n);
    }
    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn le16(b: &[u8], i: usize) -> Result<u16, String> {
    b.get(i..i + 2)
        .map(|s| u16::from_le_bytes([s[0], s[1]]))
        .ok_or_else(|| "xlsx: truncated zip".to_string())
}

fn le32(b: &[u8], i: usize) -> Result<u32, String> {
    b.get(i..i + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| "xlsx: truncated zip".to_string())
}

pub(crate) fn read_zip(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    if bytes.len() < 22 {
        return Err("xlsx: file too small".into());
    }
    let mut eocd = None;
    let min = bytes.len().saturating_sub(65557);
    for i in (min..=bytes.len() - 22).rev() {
        if bytes[i..i + 4] == [0x50, 0x4b, 0x05, 0x06] {
            eocd = Some(i);
            break;
        }
    }
    let eocd = eocd.ok_or_else(|| "xlsx: not a zip archive".to_string())?;
    let count = le16(bytes, eocd + 10)? as usize;
    let cd_offset = le32(bytes, eocd + 16)? as usize;
    let mut pos = cd_offset;
    let mut out = Vec::new();
    for _ in 0..count {
        if bytes.get(pos..pos + 4) != Some(&[0x50, 0x4b, 0x01, 0x02][..]) {
            return Err("xlsx: bad central directory".into());
        }
        let method = le16(bytes, pos + 10)?;
        let crc = le32(bytes, pos + 16)?;
        let comp_size = le32(bytes, pos + 20)? as usize;
        let uncomp_size = le32(bytes, pos + 24)? as usize;
        let name_len = le16(bytes, pos + 28)? as usize;
        let extra_len = le16(bytes, pos + 30)? as usize;
        let comment_len = le16(bytes, pos + 32)? as usize;
        let local_off = le32(bytes, pos + 42)? as usize;
        let name = String::from_utf8_lossy(
            bytes
                .get(pos + 46..pos + 46 + name_len)
                .ok_or_else(|| "xlsx: bad entry name".to_string())?,
        )
        .to_string();
        pos += 46 + name_len + extra_len + comment_len;

        if bytes.get(local_off..local_off + 4) != Some(&[0x50, 0x4b, 0x03, 0x04][..]) {
            return Err("xlsx: bad local header".into());
        }
        let l_name = le16(bytes, local_off + 26)? as usize;
        let l_extra = le16(bytes, local_off + 28)? as usize;
        let data_start = local_off + 30 + l_name + l_extra;
        let comp = bytes
            .get(data_start..data_start + comp_size)
            .ok_or_else(|| "xlsx: truncated entry data".to_string())?;
        let data = match method {
            0 => comp.to_vec(),
            8 => inflate(comp)?,
            other => return Err(format!("xlsx: unsupported zip method {other}")),
        };
        if data.len() != uncomp_size {
            return Err(format!(
                "xlsx: size mismatch for {name}: {} != {uncomp_size}",
                data.len()
            ));
        }
        if crc32(&data) != crc {
            return Err(format!("xlsx: crc mismatch for {name}"));
        }
        out.push((name, data));
    }
    Ok(out)
}

struct BitReader<'a> {
    data: &'a [u8],
    byte: usize,
    bit: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, byte: 0, bit: 0 }
    }
    fn read_bit(&mut self) -> Result<u32, String> {
        if self.byte >= self.data.len() {
            return Err("inflate: unexpected end of stream".into());
        }
        let v = ((self.data[self.byte] >> self.bit) & 1) as u32;
        self.bit += 1;
        if self.bit == 8 {
            self.bit = 0;
            self.byte += 1;
        }
        Ok(v)
    }
    fn read_bits(&mut self, n: u32) -> Result<u32, String> {
        let mut v = 0u32;
        for i in 0..n {
            v |= self.read_bit()? << i;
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

fn reverse_bits(mut code: u32, len: u32) -> u32 {
    let mut out = 0u32;
    for _ in 0..len {
        out = (out << 1) | (code & 1);
        code >>= 1;
    }
    out
}

struct Huff {
    buckets: Vec<Vec<(u32, u16)>>,
}

impl Huff {
    fn build(lengths: &[u8]) -> Result<Self, String> {
        let mut counts = [0u32; 16];
        for &l in lengths {
            if l as usize > 15 {
                return Err("inflate: invalid huffman length".into());
            }
            if l > 0 {
                counts[l as usize] += 1;
            }
        }
        let mut next = [0u32; 16];
        let mut code = 0u32;
        for bits in 1..=15 {
            code = (code + counts[bits - 1]) << 1;
            next[bits] = code;
        }
        let mut buckets: Vec<Vec<(u32, u16)>> = vec![Vec::new(); 16];
        for (sym, &len) in lengths.iter().enumerate() {
            if len > 0 {
                let c = next[len as usize];
                next[len as usize] += 1;
                buckets[len as usize].push((reverse_bits(c, len as u32), sym as u16));
            }
        }
        Ok(Self { buckets })
    }
    fn decode(&self, br: &mut BitReader<'_>) -> Result<u16, String> {
        let mut code = 0u32;
        for len in 1..=15 {
            code |= br.read_bit()? << (len - 1);
            if let Some(&(_, sym)) = self.buckets[len].iter().find(|(c, _)| *c == code) {
                return Ok(sym);
            }
        }
        Err("inflate: invalid huffman code".into())
    }
}

const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
    131, 163, 195, 227, 258,
];
const LENGTH_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
    13, 13,
];

fn inflate(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut br = BitReader::new(data);
    let mut out: Vec<u8> = Vec::new();
    loop {
        let bfinal = br.read_bits(1)?;
        let btype = br.read_bits(2)?;
        let (lit_huff, dist_huff) = match btype {
            0 => {
                br.align();
                if br.byte + 4 > data.len() {
                    return Err("inflate: truncated stored block".into());
                }
                let len = u16::from_le_bytes([data[br.byte], data[br.byte + 1]]) as usize;
                let nlen = u16::from_le_bytes([data[br.byte + 2], data[br.byte + 3]]) as usize;
                br.byte += 4;
                if (len ^ 0xFFFF) != nlen || br.byte + len > data.len() {
                    return Err("inflate: bad stored block length".into());
                }
                out.extend_from_slice(&data[br.byte..br.byte + len]);
                br.byte += len;
                if bfinal == 1 {
                    break;
                }
                continue;
            }
            1 => {
                let mut lit = vec![0u8; 288];
                for (i, v) in lit.iter_mut().enumerate() {
                    *v = match i {
                        0..=143 => 8,
                        144..=255 => 9,
                        256..=279 => 7,
                        _ => 8,
                    };
                }
                let dist = vec![5u8; 32];
                (Huff::build(&lit)?, Huff::build(&dist)?)
            }
            2 => {
                let hlit = br.read_bits(5)? as usize + 257;
                let hdist = br.read_bits(5)? as usize + 1;
                let hclen = br.read_bits(4)? as usize + 4;
                let order = [16usize, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
                let mut cl = vec![0u8; 19];
                for &idx in order.iter().take(hclen) {
                    cl[idx] = br.read_bits(3)? as u8;
                }
                let cl_huff = Huff::build(&cl)?;
                let mut lengths = Vec::with_capacity(hlit + hdist);
                while lengths.len() < hlit + hdist {
                    let sym = cl_huff.decode(&mut br)?;
                    match sym {
                        0..=15 => lengths.push(sym as u8),
                        16 => {
                            let prev = *lengths.last().ok_or_else(|| "inflate: repeat without previous".to_string())?;
                            let n = br.read_bits(2)? as usize + 3;
                            for _ in 0..n {
                                lengths.push(prev);
                            }
                        }
                        17 => {
                            let n = br.read_bits(3)? as usize + 3;
                            for _ in 0..n {
                                lengths.push(0);
                            }
                        }
                        18 => {
                            let n = br.read_bits(7)? as usize + 11;
                            for _ in 0..n {
                                lengths.push(0);
                            }
                        }
                        _ => return Err("inflate: bad code length symbol".into()),
                    }
                }
                if lengths.len() != hlit + hdist {
                    return Err("inflate: dynamic length overflow".into());
                }
                let lit = Huff::build(&lengths[..hlit])?;
                let dist = Huff::build(&lengths[hlit..])?;
                (lit, dist)
            }
            _ => return Err("inflate: invalid block type".into()),
        };
        loop {
            let sym = lit_huff.decode(&mut br)?;
            if sym < 256 {
                out.push(sym as u8);
            } else if sym == 256 {
                break;
            } else if sym <= 285 {
                let idx = (sym - 257) as usize;
                let len = LENGTH_BASE[idx] as usize + br.read_bits(LENGTH_EXTRA[idx] as u32)? as usize;
                let dsym = dist_huff.decode(&mut br)? as usize;
                if dsym >= 30 {
                    return Err("inflate: invalid distance code".into());
                }
                let dist = DIST_BASE[dsym] as usize + br.read_bits(DIST_EXTRA[dsym] as u32)? as usize;
                if dist == 0 || dist > out.len() {
                    return Err("inflate: distance beyond output".into());
                }
                for _ in 0..len {
                    let v = out[out.len() - dist];
                    out.push(v);
                }
            } else {
                return Err("inflate: invalid literal/length symbol".into());
            }
        }
        if bfinal == 1 {
            break;
        }
    }
    Ok(out)
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn xml_unescape(s: &str) -> String {
    let mut out = String::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'&' {
            if let Some(semi) = s[i..].find(';') {
                let ent = &s[i + 1..i + semi];
                let repl = match ent {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                        u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32)
                    }
                    _ if ent.starts_with('#') => {
                        ent[1..].parse::<u32>().ok().and_then(char::from_u32)
                    }
                    _ => None,
                };
                if let Some(ch) = repl {
                    out.push(ch);
                    i += semi + 1;
                    continue;
                }
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let needle = format!("{name}=\"");
    let start = tag.find(&needle)? + needle.len();
    let end = tag[start..].find('"')? + start;
    Some(xml_unescape(&tag[start..end]))
}

fn col_letter(mut col: usize) -> String {
    let mut out = Vec::new();
    col += 1;
    while col > 0 {
        let r = (col - 1) % 26;
        out.push((b'A' + r as u8) as char);
        col = (col - 1) / 26;
    }
    out.iter().rev().collect()
}

fn col_index(letters: &str) -> Option<usize> {
    let mut v = 0usize;
    let mut any = false;
    for c in letters.bytes() {
        if !c.is_ascii_uppercase() {
            break;
        }
        any = true;
        v = v * 26 + (c - b'A' + 1) as usize;
    }
    if any { Some(v - 1) } else { None }
}

fn sheet_xml(sheet: &Sheet) -> String {
    let rows = &sheet.rows;
    let mut x = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">",
    );
    if let Some((cols, frozen)) = sheet.freeze {
        let top_left = format!("{}{}", col_letter(cols), frozen + 1);
        let pane = if cols > 0 && frozen > 0 {
            "bottomRight"
        } else if cols > 0 {
            "topRight"
        } else {
            "bottomLeft"
        };
        x.push_str("<sheetViews><sheetView workbookViewId=\"0\"><pane");
        if cols > 0 {
            x.push_str(&format!(" xSplit=\"{cols}\""));
        }
        if frozen > 0 {
            x.push_str(&format!(" ySplit=\"{frozen}\""));
        }
        x.push_str(&format!(
            " topLeftCell=\"{top_left}\" activePane=\"{pane}\" state=\"frozen\"/></sheetView></sheetViews>"
        ));
    }
    if !sheet.columns.is_empty() {
        x.push_str("<cols>");
        for (i, col) in sheet.columns.iter().enumerate() {
            let n = i + 1;
            x.push_str(&format!("<col min=\"{n}\" max=\"{n}\" width=\"{}\"", col.width));
            if col.style != 0 {
                x.push_str(&format!(" style=\"{}\"", col.style));
            }
            if col.hidden {
                x.push_str(" hidden=\"1\"");
            }
            x.push_str(" customWidth=\"1\"/>");
        }
        x.push_str("</cols>");
    }
    x.push_str("<sheetData>");
    for (ri, row) in rows.iter().enumerate() {
        let r = ri + 1;
        x.push_str(&format!("<row r=\"{r}\">"));
        for (ci, cell) in row.iter().enumerate() {
            let reference = format!("{}{}", col_letter(ci), r);
            match cell {
                Cell::Empty => {}
                Cell::Str(s) => x.push_str(&format!(
                    "<c r=\"{reference}\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>",
                    xml_escape(s)
                )),
                Cell::Num(n) => x.push_str(&format!("<c r=\"{reference}\" t=\"n\"><v>{}</v></c>", xml_escape(n))),
                Cell::StyledNum(n, style) => x.push_str(&format!(
                    "<c r=\"{reference}\" s=\"{style}\" t=\"n\"><v>{}</v></c>",
                    xml_escape(n)
                )),
                Cell::Formula(f) => {
                    let body = f.strip_prefix('=').unwrap_or(f);
                    x.push_str(&format!(
                        "<c r=\"{reference}\"><f>{}</f></c>",
                        xml_escape(body)
                    ));
                }
            }
        }
        x.push_str("</row>");
    }
    x.push_str("</sheetData></worksheet>");
    x
}

fn styles_xml() -> &'static str {
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><numFmts count=\"2\"><numFmt numFmtId=\"164\" formatCode=\"&quot;$&quot;#,##0.00\"/><numFmt numFmtId=\"165\" formatCode=\"yyyy-mm-dd\"/></numFmts><fonts count=\"1\"><font><sz val=\"11\"/><name val=\"Calibri\"/></font></fonts><fills count=\"2\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill></fills><borders count=\"1\"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs><cellXfs count=\"3\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/><xf numFmtId=\"164\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyNumberFormat=\"1\"/><xf numFmtId=\"165\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyNumberFormat=\"1\"/></cellXfs><cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles></styleSheet>"
}

pub fn write_xlsx(sheets: &[Sheet]) -> Vec<u8> {
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    let mut ct = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>",
    );
    let mut workbook = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets>",
    );
    let mut wrels = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
    );
    for (i, sheet) in sheets.iter().enumerate() {
        let rid = i + 1;
        let path = format!("worksheets/sheet{rid}.xml");
        workbook.push_str(&format!(
            "<sheet name=\"{}\" sheetId=\"{rid}\" r:id=\"rId{rid}\"/>",
            xml_escape(&sheet.name)
        ));
        wrels.push_str(&format!(
            "<Relationship Id=\"rId{rid}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"{path}\"/>"
        ));
        ct.push_str(&format!(
            "<Override PartName=\"/xl/{path}\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>"
        ));
        entries.push((format!("xl/{path}"), sheet_xml(sheet).into_bytes()));
    }
    workbook.push_str("</sheets></workbook>");
    let styles_rid = sheets.len() + 1;
    wrels.push_str(&format!(
        "<Relationship Id=\"rId{styles_rid}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>"
    ));
    wrels.push_str("</Relationships>");
    ct.push_str("<Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>");
    ct.push_str("</Types>");

    let mut all: Vec<(String, Vec<u8>)> = vec![
        ("[Content_Types].xml".into(), ct.into_bytes()),
        (
            "_rels/.rels".into(),
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>".as_bytes().to_vec(),
        ),
        ("xl/workbook.xml".into(), workbook.into_bytes()),
        ("xl/_rels/workbook.xml.rels".into(), wrels.into_bytes()),
        ("xl/styles.xml".into(), styles_xml().as_bytes().to_vec()),
    ];
    all.extend(entries);
    write_zip(&all)
}

fn find_tags<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let open_prefix = format!("<{tag}");
    let mut pos = 0;
    while let Some(rel) = xml[pos..].find(&open_prefix) {
        let start = pos + rel;
        let after = start + open_prefix.len();
        let rest = &xml[after..];
        let next = rest.chars().next().unwrap_or('>');
        if !(next == '>' || next == '/' || next.is_whitespace()) {
            pos = after;
            continue;
        }
        let end_rel = rest.find('>').unwrap_or(rest.len() - 1);
        out.push(&xml[start..after + end_rel + 1]);
        pos = after + end_rel + 1;
    }
    out
}

fn strip_cdata(s: &str) -> String {
    s.replace("<![CDATA[", "").replace("]]>", "")
}

fn parse_shared_strings(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(rel) = xml[pos..].find("<si>").or_else(|| xml[pos..].find("<si ")) {
        let start = pos + rel;
        let end = xml[start..].find("</si>").map(|v| start + v).unwrap_or(xml.len());
        let block = &xml[start..end];
        let mut text = String::new();
        let mut tpos = 0;
        while let Some(trel) = block[tpos..].find("<t").and_then(|i| {
            let rest = &block[tpos + i + 2..];
            let ch = rest.chars().next().unwrap_or('>');
            if ch == '>' || ch.is_whitespace() { Some(tpos + i) } else { None }
        }) {
            let tstart = tpos + trel;
            let gt = block[tstart..].find('>').map(|v| tstart + v + 1).unwrap_or(block.len());
            let tend = block[gt..].find("</t>").map(|v| gt + v).unwrap_or(block.len());
            text.push_str(&xml_unescape(&strip_cdata(&block[gt..tend])));
            tpos = (tend + 4).min(block.len());
        }
        out.push(text);
        pos = end + 5;
    }
    out
}

fn parse_sheet(rows_xml: &str, shared: &[String]) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut pos = 0;
    while let Some(rrel) = rows_xml[pos..].find("<row") {
        let rstart = pos + rrel;
        let after = &rows_xml[rstart + 4..];
        if !after.starts_with(|c: char| c == '>' || c.is_whitespace() || c == '/') {
            pos = rstart + 4;
            continue;
        }
        let gt = rows_xml[rstart..].find('>').map(|v| rstart + v + 1).unwrap_or(rows_xml.len());
        if rows_xml[rstart..gt].ends_with("/>") {
            rows.push(Vec::new());
            pos = gt;
            continue;
        }
        let rend = rows_xml[gt..].find("</row>").map(|v| gt + v).unwrap_or(rows_xml.len());
        let row_xml = &rows_xml[gt..rend];
        let mut row: Vec<String> = Vec::new();
        let mut cpos = 0;
        let mut next_auto = 0usize;
        while let Some(crel) = row_xml[cpos..].find("<c") {
            let cstart = cpos + crel;
            let cafter = &row_xml[cstart + 2..];
            if !cafter.starts_with(|c: char| c == '>' || c.is_whitespace() || c == '/') {
                cpos = cstart + 2;
                continue;
            }
            let cgt = row_xml[cstart..].find('>').map(|v| cstart + v + 1).unwrap_or(row_xml.len());
            let tag = &row_xml[cstart..cgt];
            let col = attr(tag, "r")
                .and_then(|r| {
                    let letters: String = r.chars().take_while(|c| c.is_ascii_uppercase()).collect();
                    col_index(&letters)
                })
                .unwrap_or(next_auto);
            let self_closing = tag.trim_end().ends_with("/>");
            let (body, cnext) = if self_closing {
                ("", cgt)
            } else {
                let cend = row_xml[cgt..].find("</c>").map(|v| cgt + v).unwrap_or(row_xml.len());
                (&row_xml[cgt..cend], (cend + 4).min(row_xml.len()))
            };
            let t = attr(tag, "t").unwrap_or_default();
            let extract_between = |open: &str, close: &str| -> Option<String> {
                let s = body.find(open)? + open.len();
                let e = body[s..].find(close)? + s;
                Some(xml_unescape(&strip_cdata(&body[s..e])))
            };
            let value = match t.as_str() {
                "s" => extract_between("<v>", "</v>")
                    .and_then(|idx| idx.trim().parse::<usize>().ok())
                    .and_then(|i| shared.get(i).cloned())
                    .unwrap_or_default(),
                "inlineStr" => {
                    let is = body.find("<is>").or_else(|| body.find("<is "));
                    if let Some(is_start) = is {
                        let is_end = body[is_start..].find("</is>").map(|v| is_start + v).unwrap_or(body.len());
                        let block = &body[is_start..is_end];
                        let mut text = String::new();
                        let mut tpos = 0;
                        while let Some(trel) = block[tpos..].find("<t") {
                            let ts = tpos + trel;
                            if !block[ts + 2..].starts_with(|c: char| c == '>' || c.is_whitespace()) {
                                tpos = ts + 2;
                                continue;
                            }
                            let tgt = block[ts..].find('>').map(|v| ts + v + 1).unwrap_or(block.len());
                            let te = block[tgt..].find("</t>").map(|v| tgt + v).unwrap_or(block.len());
                            text.push_str(&xml_unescape(&strip_cdata(&block[tgt..te])));
                            tpos = (te + 4).min(block.len());
                        }
                        text
                    } else {
                        String::new()
                    }
                }
                "str" => extract_between("<v>", "</v>").unwrap_or_default(),
                _ => {
                    if let Some(v) = extract_between("<v>", "</v>") {
                        v
                    } else if let Some(f) = extract_between("<f>", "</f>") {
                        format!("={f}")
                    } else {
                        String::new()
                    }
                }
            };
            if row.len() <= col {
                row.resize(col + 1, String::new());
            }
            row[col] = value;
            next_auto = col + 1;
            cpos = cnext;
        }
        rows.push(row);
        pos = rend + 6;
    }
    rows
}

pub fn read_xlsx(bytes: &[u8]) -> Result<Vec<ReadSheet>, String> {
    let entries = read_zip(bytes)?;
    let map: HashMap<String, Vec<u8>> = entries.into_iter().collect();
    let workbook = map
        .get("xl/workbook.xml")
        .ok_or_else(|| "xlsx: missing xl/workbook.xml".to_string())?;
    let workbook = String::from_utf8_lossy(workbook).to_string();
    let rels_xml = map
        .get("xl/_rels/workbook.xml.rels")
        .map(|b| String::from_utf8_lossy(b).to_string())
        .unwrap_or_default();
    let mut rels: HashMap<String, String> = HashMap::new();
    for tag in find_tags(&rels_xml, "Relationship") {
        if let (Some(id), Some(target)) = (attr(tag, "Id"), attr(tag, "Target")) {
            let norm = if let Some(stripped) = target.strip_prefix('/') {
                stripped.to_string()
            } else if target.starts_with("xl/") {
                target.clone()
            } else {
                format!("xl/{target}")
            };
            rels.insert(id, norm);
        }
    }
    let shared = map
        .get("xl/sharedStrings.xml")
        .map(|b| parse_shared_strings(&String::from_utf8_lossy(b)))
        .unwrap_or_default();
    let mut sheet_defs: Vec<(String, Option<String>)> = Vec::new();
    for tag in find_tags(&workbook, "sheet") {
        if let Some(name) = attr(tag, "name") {
            let rid = attr(tag, "r:id").or_else(|| attr(tag, "id"));
            sheet_defs.push((name, rid));
        }
    }
    let mut out = Vec::new();
    for (i, (name, rid)) in sheet_defs.into_iter().enumerate() {
        let path = rid
            .and_then(|r| rels.get(&r).cloned())
            .unwrap_or_else(|| format!("xl/worksheets/sheet{}.xml", i + 1));
        let Some(data) = map.get(&path) else { continue };
        let xml = String::from_utf8_lossy(data);
        let rows = parse_sheet(&xml, &shared);
        out.push(ReadSheet { name, rows });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_roundtrip_has_cells() {
        let bytes = write_xlsx(&[Sheet::new(
            "Sheet One",
            vec![
                vec![Cell::Str("name".into()), Cell::StyledNum("34186".into(), 2)],
                vec![Cell::Str("A & <B>".into()), Cell::Formula("=SUM(B1:B2)".into())],
            ],
        )
        .with_columns(vec![Column::width(20.0), Column::hidden_styled(9.0, 1)])
        .with_freeze(1, 1)]);
        let entries = read_zip(&bytes).unwrap();
        let sheet = String::from_utf8_lossy(
            &entries
                .iter()
                .find(|(path, _)| path == "xl/worksheets/sheet1.xml")
                .unwrap()
                .1,
        )
        .to_string();
        assert!(sheet.contains("<pane xSplit=\"1\" ySplit=\"1\" topLeftCell=\"B2\" activePane=\"bottomRight\" state=\"frozen\"/>"), "{sheet}");
        assert!(sheet.contains("<col min=\"1\" max=\"1\" width=\"20\" customWidth=\"1\"/>"), "{sheet}");
        assert!(sheet.contains("<col min=\"2\" max=\"2\" width=\"9\" style=\"1\" hidden=\"1\" customWidth=\"1\"/>"), "{sheet}");
        assert!(sheet.contains("<c r=\"B1\" s=\"2\" t=\"n\"><v>34186</v></c>"), "{sheet}");
        assert!(entries.iter().any(|(path, _)| path == "xl/styles.xml"));
        assert!(entries.iter().any(|(path, _)| path == "[Content_Types].xml"));
        let sheets = read_xlsx(&bytes).unwrap();
        assert_eq!(sheets.len(), 1);
        assert_eq!(sheets[0].name, "Sheet One");
        assert_eq!(sheets[0].rows[0], vec!["name", "34186"]);
        assert_eq!(sheets[0].rows[1][0], "A & <B>");
        assert_eq!(sheets[0].rows[1][1], "=SUM(B1:B2)");
    }
}

//! Excel binary workbooks (.xlsb): BIFF12 records in an OPC package, read — sheets, values,
//! formulas (their tokens written out in Excel's syntax), number formats, fonts, fills, merged
//! cells, column widths — and converted to .xlsx for rendering and further editing. Not edited in
//! place: `docu convert book.xlsb book.xlsx` makes a workbook docu edits.

use crate::biff::{err_text, func_by_index};
use crate::formula::{self, Val};
use crate::model::{Item, Match, Outline};
use crate::numfmt;
use crate::opc::Package;
use crate::text::{self, Finder};
use crate::xml::escape;
use crate::zip::Zip;
use crate::{err, Result};
use std::collections::BTreeMap;
use std::fmt::Write;

fn u16_at(d: &[u8], i: usize) -> u16 {
    d.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]])).unwrap_or(0)
}
fn u32_at(d: &[u8], i: usize) -> u32 {
    d.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).unwrap_or(0)
}
fn f64_at(d: &[u8], i: usize) -> f64 {
    d.get(i..i + 8).map(|b| f64::from_le_bytes(b.try_into().unwrap())).unwrap_or(0.0)
}

/// The records of a BIFF12 part: (type, data).
fn records(b: &[u8]) -> Vec<(u16, &[u8])> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let mut t = b[i] as u16;
        i += 1;
        if t & 0x80 != 0 {
            let Some(&n) = b.get(i) else { break };
            t = (t & 0x7F) | (((n & 0x7F) as u16) << 7);
            i += 1;
        }
        let mut size = 0usize;
        for k in 0..4 {
            let Some(&v) = b.get(i) else { break };
            i += 1;
            size |= ((v & 0x7F) as usize) << (7 * k);
            if v & 0x80 == 0 {
                break;
            }
        }
        let end = (i + size).min(b.len());
        out.push((t, &b[i..end]));
        i = end;
    }
    out
}

/// An `XLWideString` at `i`: the string and the offset after it.
fn wide(d: &[u8], i: usize) -> (String, usize) {
    let n = u32_at(d, i) as usize;
    if n == 0xFFFF_FFFF {
        return (String::new(), i + 4);
    }
    let units: Vec<u16> = (0..n).map(|k| u16_at(d, i + 4 + k * 2)).collect();
    (String::from_utf16_lossy(&units), i + 4 + n * 2)
}

#[derive(Clone, Debug, Default)]
struct Font {
    size: f64,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    color: Option<String>,
    name: String,
}

#[derive(Clone, Debug, Default)]
struct Xf {
    fmt: u16,
    font: u16,
    fill: Option<String>,
    halign: u8,
    valign: u8,
    wrap: bool,
}

#[derive(Clone, Debug)]
struct Cell {
    row: u32,
    col: u32,
    val: Val,
    formula: Option<String>,
    xf: u32,
}

struct Sheet {
    name: String,
    hidden: bool,
    cells: Vec<Cell>,
    merges: Vec<(u32, u32, u32, u32)>,
    cols: Vec<(u32, u32, f64, bool)>,
    rows: BTreeMap<u32, f64>,
}

pub struct Xlsb {
    sheets: Vec<Sheet>,
    formats: BTreeMap<u16, String>,
    fonts: Vec<Font>,
    xfs: Vec<Xf>,
    date1904: bool,
    pub kind: &'static str,
    pub warnings: Vec<String>,
}

/// Names and sheets formulas refer to.
struct Refs {
    sheets: Vec<String>,
    /// (first sheet index, or -1/-2 for none) per external sheet entry.
    xti: Vec<i32>,
    names: Vec<String>,
}

fn color(d: &[u8], i: usize) -> Option<String> {
    // BrtColor: flags (fValidRGB bit 0, xColorType bits 1..7), index, tint, r, g, b, a.
    let flags = *d.get(i)?;
    let kind = flags >> 1;
    if kind == 2 || flags & 1 != 0 && kind != 0 && kind != 3 {
        let (r, g, b) = (d[i + 4], d[i + 5], d[i + 6]);
        return Some(format!("{r:02X}{g:02X}{b:02X}"));
    }
    if kind == 3 {
        // A theme colour: the usual Office palette.
        let theme = ["FFFFFF", "000000", "E7E6E6", "44546A", "4472C4", "ED7D31", "A5A5A5", "FFC000", "5B9BD5", "70AD47", "0563C1", "954F72"];
        return theme.get(d[i + 1] as usize).map(|s| s.to_string());
    }
    if kind == 1 {
        // An indexed colour: the first eight of the default palette.
        let idx = ["000000", "FFFFFF", "FF0000", "00FF00", "0000FF", "FFFF00", "FF00FF", "00FFFF"];
        let k = d[i + 1] as usize;
        return idx.get(k % 8).map(|s| s.to_string()).filter(|_| k < 64);
    }
    None
}

impl Xlsb {
    /// Whether an OPC package is a binary workbook.
    pub fn is_xlsb(pkg: &Package) -> bool {
        pkg.main_part().and_then(|m| pkg.content_type(&m)).map(|ct| ct.contains("sheet.binary")).unwrap_or(false)
    }

    pub fn open(pkg: Package) -> Result<Xlsb> {
        let main = pkg.main_part().ok_or_else(|| err("no workbook part"))?;
        let zip_read = |p: &str| -> Result<Vec<u8>> { pkg.zip.read(p.trim_start_matches('/')) };
        let wb = zip_read(&main)?;
        let rels = pkg.rels(&main)?;
        let mut sheets_meta: Vec<(String, String, bool)> = Vec::new();
        let mut refs = Refs { sheets: Vec::new(), xti: Vec::new(), names: Vec::new() };
        let mut date1904 = false;
        let mut name_recs: Vec<Vec<u8>> = Vec::new();
        for (t, d) in records(&wb) {
            match t {
                156 => {
                    let hidden = u32_at(d, 0) != 0;
                    let (rid, i) = wide(d, 8);
                    let (name, _) = wide(d, i);
                    sheets_meta.push((name, rid, hidden));
                }
                153 => date1904 = d.first().map(|f| f & 1 != 0).unwrap_or(false),
                362 => {
                    let n = u32_at(d, 0) as usize;
                    for k in 0..n {
                        refs.xti.push(u32_at(d, 4 + k * 12 + 4) as i32);
                    }
                }
                39 => name_recs.push(d.to_vec()),
                _ => {}
            }
        }
        refs.sheets = sheets_meta.iter().map(|s| s.0.clone()).collect();
        for d in &name_recs {
            let (name, _) = wide(d, 9);
            refs.names.push(name.trim_start_matches("_xlfn.").to_string());
        }
        // Shared strings.
        let mut sst: Vec<String> = Vec::new();
        if let Some(p) = rels.first_part("sharedStrings") {
            for (t, d) in records(&zip_read(&p)?) {
                if t == 19 {
                    sst.push(wide(d, 1).0);
                }
            }
        }
        // Styles.
        let mut formats = BTreeMap::new();
        let mut fonts = Vec::new();
        let mut fills: Vec<Option<String>> = Vec::new();
        let mut xfs = Vec::new();
        if let Some(p) = rels.first_part("styles") {
            let mut in_cell_xfs = false;
            for (t, d) in records(&zip_read(&p)?) {
                match t {
                    44 => {
                        formats.insert(u16_at(d, 0), wide(d, 2).0);
                    }
                    43 => {
                        let grbit = u16_at(d, 2);
                        fonts.push(Font {
                            size: u16_at(d, 0) as f64 / 20.0,
                            italic: grbit & 0x2 != 0,
                            strike: grbit & 0x8 != 0,
                            bold: u16_at(d, 4) >= 700,
                            underline: d.get(8).map(|u| *u != 0).unwrap_or(false),
                            color: color(d, 12).filter(|c| c != "000000"),
                            name: wide(d, 21).0,
                        });
                    }
                    45 => {
                        let fls = u32_at(d, 0);
                        fills.push(if fls == 1 { color(d, 4) } else { None });
                    }
                    617 => in_cell_xfs = true,
                    618 => in_cell_xfs = false,
                    47 if in_cell_xfs => {
                        let flags = u16_at(d, 12);
                        xfs.push(Xf {
                            fmt: u16_at(d, 2),
                            font: u16_at(d, 4),
                            fill: fills.get(u16_at(d, 6) as usize).cloned().flatten(),
                            halign: (flags & 0x7) as u8,
                            valign: ((flags >> 3) & 0x7) as u8,
                            wrap: flags & 0x40 != 0,
                        });
                    }
                    _ => {}
                }
            }
        }
        // Sheets.
        let mut sheets = Vec::new();
        for (name, rid, hidden) in sheets_meta {
            let Some(part) = rels.part(&rid) else { continue };
            let data = zip_read(&part)?;
            let mut sh = Sheet { name, hidden, cells: Vec::new(), merges: Vec::new(), cols: Vec::new(), rows: BTreeMap::new() };
            let mut row = 0u32;
            // Shared formulas: (first row, last row, first col, last col, rgce) after their master.
            let mut shared: Vec<(u32, u32, u32, u32, Vec<u8>)> = Vec::new();
            let mut pending_exp: Vec<usize> = Vec::new();
            for (t, d) in records(&data) {
                match t {
                    0 => {
                        row = u32_at(d, 0);
                        let h = u16_at(d, 8);
                        if d.get(11).map(|f| f & 0x20 != 0).unwrap_or(false) || (h != 0 && h != 0x12C) {
                            sh.rows.insert(row, h as f64 / 20.0);
                        }
                    }
                    1..=11 => {
                        let col = u32_at(d, 0);
                        let xf = u32_at(d, 4) & 0xFF_FFFF;
                        let (val, rest) = match t {
                            1 => (Val::Empty, None),
                            2 => {
                                let rk = u32_at(d, 8);
                                let v = if rk & 2 != 0 { ((rk as i32) >> 2) as f64 } else { f64::from_bits(((rk & 0xFFFF_FFFC) as u64) << 32) };
                                (Val::Num(if rk & 1 != 0 { v / 100.0 } else { v }), None)
                            }
                            3 => (Val::Err(crate::formula::XlErr::parse(err_text(d[8])).unwrap_or(crate::formula::XlErr::Value)), None),
                            4 => (Val::Bool(d.get(8).map(|b| *b != 0).unwrap_or(false)), None),
                            5 => (Val::Num(f64_at(d, 8)), None),
                            6 => (Val::Str(wide(d, 8).0), None),
                            7 => (Val::Str(sst.get(u32_at(d, 8) as usize).cloned().unwrap_or_default()), None),
                            8 => {
                                let (s, i) = wide(d, 8);
                                (Val::Str(s), Some(i + 2))
                            }
                            9 => (Val::Num(f64_at(d, 8)), Some(18)),
                            10 => (Val::Bool(d.get(8).map(|b| *b != 0).unwrap_or(false)), Some(11)),
                            _ => (Val::Err(crate::formula::XlErr::parse(err_text(d[8])).unwrap_or(crate::formula::XlErr::Value)), Some(11)),
                        };
                        let mut formula = None;
                        if let Some(at) = rest {
                            let cce = u32_at(d, at) as usize;
                            let rgce = d.get(at + 4..at + 4 + cce).unwrap_or(&[]);
                            if rgce.first() == Some(&0x01) {
                                pending_exp.push(sh.cells.len());
                            } else {
                                match decompile(rgce, (row, col), &refs) {
                                    Ok(f) => formula = Some(f),
                                    Err(e) => sh_warn(&mut Vec::new(), &e),
                                }
                            }
                        }
                        if matches!(val, Val::Empty) && formula.is_none() && t != 1 {
                            continue;
                        }
                        sh.cells.push(Cell { row, col, val, formula, xf });
                    }
                    426 | 427 => {
                        // BrtArrFmla, BrtShrFmla: the range, then the formula (relative tokens in a
                        // shared one).
                        let (r0, r1, c0, c1) = (u32_at(d, 0), u32_at(d, 4), u32_at(d, 8), u32_at(d, 12));
                        let cce = u32_at(d, 16) as usize;
                        shared.push((r0, r1, c0, c1, d.get(20..20 + cce).unwrap_or(&[]).to_vec()));
                    }
                    176 => sh.merges.push((u32_at(d, 0), u32_at(d, 4), u32_at(d, 8), u32_at(d, 12))),
                    60 => {
                        let w = u32_at(d, 8) as f64 / 256.0;
                        let hidden = u16_at(d, 16) & 1 != 0;
                        sh.cols.push((u32_at(d, 0), u32_at(d, 4), w, hidden));
                    }
                    _ => {}
                }
            }
            // Cells of shared formulas: their tokens relative to the cell.
            for k in pending_exp {
                let (r, c) = (sh.cells[k].row, sh.cells[k].col);
                if let Some(s) = shared.iter().find(|s| r >= s.0 && r <= s.1 && c >= s.2 && c <= s.3) {
                    sh.cells[k].formula = decompile(&s.4, (r, c), &refs).ok();
                }
            }
            sheets.push(sh);
        }
        Ok(Xlsb { sheets, formats, fonts, xfs, date1904, kind: "xlsb", warnings: Vec::new() })
    }

    fn format_code(&self, xf: u32) -> String {
        let fmt = self.xfs.get(xf as usize).map(|x| x.fmt).unwrap_or(0);
        self.formats.get(&fmt).cloned().or_else(|| numfmt::builtin(fmt as u32).map(str::to_string)).unwrap_or_else(|| "General".into())
    }

    fn shown(&self, c: &Cell) -> String {
        match &c.val {
            Val::Num(n) => numfmt::format_number(*n, &self.format_code(c.xf), self.date1904),
            Val::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
            Val::Str(s) => s.clone(),
            Val::Err(e) => e.text().into(),
            _ => String::new(),
        }
    }

    pub fn outline(&self, _runs: bool, filter: &[String]) -> Result<Outline> {
        let mut items = Vec::new();
        for sh in &self.sheets {
            let (er, ec) = sh.cells.iter().fold((0, 0), |a, c| (a.0.max(c.row), a.1.max(c.col)));
            let mut it = Item { addr: formula::quote_sheet(&sh.name), kind: "sheet".into(), text: format!("A1:{}", formula::cell_name(er, ec)), ..Default::default() };
            if sh.hidden {
                it.extra.push(("hidden".into(), String::new()));
            }
            if !sh.merges.is_empty() {
                it.extra.push(("merged".into(), sh.merges.iter().map(|m| format!("{}:{}", formula::cell_name(m.0, m.2), formula::cell_name(m.1, m.3))).collect::<Vec<_>>().join(" ")));
            }
            let mut cells: Vec<Item> = Vec::new();
            let mut sorted: Vec<&Cell> = sh.cells.iter().filter(|c| !matches!(c.val, Val::Empty) || c.formula.is_some()).collect();
            sorted.sort_by_key(|c| (c.row, c.col));
            for c in sorted {
                let shown = self.shown(c);
                let mut ci = Item { addr: format!("{}!{}", formula::quote_sheet(&sh.name), formula::cell_name(c.row, c.col)), kind: "cell".into(), text: shown.clone(), depth: 1, ..Default::default() };
                if let Some(f) = &c.formula {
                    ci.extra.push(("formula".into(), format!("={f}")));
                }
                let raw = match &c.val {
                    Val::Num(n) => numfmt::general(*n),
                    v => v.as_text(),
                };
                if raw != shown {
                    ci.extra.push(("value".into(), raw));
                }
                cells.push(ci);
            }
            items.push(it);
            items.extend(cells);
        }
        if filter.is_empty() {
            return Ok(Outline { items });
        }
        // Filters: a sheet, or cells by range.
        let mut out = Vec::new();
        for f in filter {
            if let Some(sh) = self.sheets.iter().find(|s| s.name.eq_ignore_ascii_case(f.trim_matches('\''))) {
                let pre = format!("{}!", formula::quote_sheet(&sh.name));
                out.extend(items.iter().filter(|i| i.addr == formula::quote_sheet(&sh.name) || i.addr.starts_with(&pre)).cloned());
                continue;
            }
            let a = formula::parse_area(f).ok_or_else(|| err(format!("bad address {f:?}")))?;
            let sheet = a.sheet.clone().unwrap_or_else(|| self.sheets.first().map(|s| s.name.clone()).unwrap_or_default());
            let (r0, r1) = a.rows();
            let (c0, c1) = a.cols();
            for it in &items {
                if let Some(area) = it.addr.split_once('!').and_then(|(s, c)| (s.trim_matches('\'').eq_ignore_ascii_case(&sheet)).then(|| formula::parse_area(c)).flatten()) {
                    if area.a.row >= r0 && area.a.row <= r1 && area.a.col >= c0 && area.a.col <= c1 {
                        out.push(it.clone());
                    }
                }
            }
        }
        Ok(Outline { items: out })
    }

    pub fn plain(&self) -> String {
        let mut s = String::new();
        for sh in &self.sheets {
            s.push_str(&format!("== {}\n", sh.name));
            let grid: BTreeMap<(u32, u32), String> = sh.cells.iter().map(|c| ((c.row, c.col), self.shown(c))).collect();
            let (er, ec) = sh.cells.iter().fold((0, 0), |a, c| (a.0.max(c.row), a.1.max(c.col)));
            if sh.cells.is_empty() {
                continue;
            }
            for r in 0..=er {
                let line: Vec<String> = (0..=ec).map(|c| grid.get(&(r, c)).cloned().unwrap_or_default().replace(['\t', '\n'], " ")).collect();
                s.push_str(line.join("\t").trim_end());
                s.push('\n');
            }
        }
        s
    }

    pub fn find(&self, f: &Finder, _scope: Option<&str>, formulas: bool) -> Result<Vec<Match>> {
        let mut out = Vec::new();
        for sh in &self.sheets {
            for c in &sh.cells {
                let hay = if formulas { c.formula.clone().map(|f| format!("={f}")).unwrap_or_else(|| self.shown(c)) } else { self.shown(c) };
                for (a, b, _) in f.find(&hay, None) {
                    out.push(Match { addr: format!("{}!{}", formula::quote_sheet(&sh.name), formula::cell_name(c.row, c.col)), start: a, end: b, text: hay.chars().skip(a).take(b - a).collect(), context: text::escape_line(&hay) });
                }
            }
        }
        Ok(out)
    }

    /// The workbook as .xlsx.
    pub fn to_xlsx(&self) -> Result<Vec<u8>> {
        const HDR: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
        const SML: &str = "xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"";
        let attr = |s: &str| {
            let mut o = String::new();
            crate::xml::escape_attr(s, &mut o);
            o
        };
        let mut z = Zip::new();
        let mut strings: Vec<String> = Vec::new();
        let mut sheets_xml = String::new();
        let mut rels = String::new();
        let mut overrides = String::new();
        for (si, sh) in self.sheets.iter().enumerate() {
            let n = si + 1;
            let _ = write!(sheets_xml, "<sheet name=\"{}\" sheetId=\"{n}\"{} r:id=\"rId{n}\"/>", attr(&sh.name), if sh.hidden { " state=\"hidden\"" } else { "" });
            let _ = write!(rels, "<Relationship Id=\"rId{n}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{n}.xml\"/>");
            let _ = write!(overrides, "<Override PartName=\"/xl/worksheets/sheet{n}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>");
            let mut w = format!("{HDR}<worksheet {SML}><sheetFormatPr defaultRowHeight=\"15\"/>");
            if !sh.cols.is_empty() {
                w.push_str("<cols>");
                for (a, b, width, hidden) in &sh.cols {
                    let _ = write!(w, "<col min=\"{}\" max=\"{}\" width=\"{width:.2}\" customWidth=\"1\"{}/>", a + 1, (b + 1).min(16384), if *hidden { " hidden=\"1\"" } else { "" });
                }
                w.push_str("</cols>");
            }
            w.push_str("<sheetData>");
            let mut by_row: BTreeMap<u32, Vec<&Cell>> = BTreeMap::new();
            for c in &sh.cells {
                by_row.entry(c.row).or_default().push(c);
            }
            for r in sh.rows.keys() {
                by_row.entry(*r).or_default();
            }
            for (r, cells) in by_row {
                let ht = sh.rows.get(&r).map(|h| format!(" ht=\"{h}\" customHeight=\"1\"")).unwrap_or_default();
                let _ = write!(w, "<row r=\"{}\"{ht}>", r + 1);
                for c in cells {
                    let refn = formula::cell_name(c.row, c.col);
                    let s = if c.xf > 0 { format!(" s=\"{}\"", c.xf) } else { String::new() };
                    let fx = c.formula.as_ref().map(|f| format!("<f>{}</f>", escape(&formula::to_file(f).unwrap_or_else(|_| f.clone()))));
                    match (&c.val, fx) {
                        (Val::Str(t), None) => {
                            strings.push(t.clone());
                            let _ = write!(w, "<c r=\"{refn}\"{s} t=\"s\"><v>{}</v></c>", strings.len() - 1);
                        }
                        (Val::Str(t), Some(fx)) => {
                            let _ = write!(w, "<c r=\"{refn}\"{s} t=\"str\">{fx}<v>{}</v></c>", escape(t));
                        }
                        (Val::Num(v), fx) => {
                            let _ = write!(w, "<c r=\"{refn}\"{s}>{}<v>{}</v></c>", fx.unwrap_or_default(), crate::xlsx::num_text(*v));
                        }
                        (Val::Bool(b), fx) => {
                            let _ = write!(w, "<c r=\"{refn}\"{s} t=\"b\">{}<v>{}</v></c>", fx.unwrap_or_default(), *b as u8);
                        }
                        (Val::Err(e), fx) => {
                            let _ = write!(w, "<c r=\"{refn}\"{s} t=\"e\">{}<v>{}</v></c>", fx.unwrap_or_default(), e.text());
                        }
                        (_, Some(fx)) => {
                            let _ = write!(w, "<c r=\"{refn}\"{s}>{fx}</c>");
                        }
                        _ => {
                            let _ = write!(w, "<c r=\"{refn}\"{s}/>");
                        }
                    }
                }
                w.push_str("</row>");
            }
            w.push_str("</sheetData>");
            if !sh.merges.is_empty() {
                let _ = write!(w, "<mergeCells count=\"{}\">", sh.merges.len());
                for m in &sh.merges {
                    let _ = write!(w, "<mergeCell ref=\"{}:{}\"/>", formula::cell_name(m.0, m.2), formula::cell_name(m.1, m.3));
                }
                w.push_str("</mergeCells>");
            }
            w.push_str("</worksheet>");
            z.write(&format!("xl/worksheets/sheet{n}.xml"), w.into_bytes());
        }
        // Styles: the formats, fonts, fills and cell formats as they were (indices kept).
        let mut st = format!("{HDR}<styleSheet {SML}>");
        if !self.formats.is_empty() {
            let _ = write!(st, "<numFmts count=\"{}\">", self.formats.len());
            for (id, code) in &self.formats {
                let _ = write!(st, "<numFmt numFmtId=\"{id}\" formatCode=\"{}\"/>", attr(code));
            }
            st.push_str("</numFmts>");
        }
        let fonts: Vec<Font> = if self.fonts.is_empty() { vec![Font { size: 11.0, name: "Calibri".into(), ..Default::default() }] } else { self.fonts.clone() };
        let _ = write!(st, "<fonts count=\"{}\">", fonts.len());
        for f in &fonts {
            let _ = write!(
                st,
                "<font>{}{}{}{}<sz val=\"{}\"/>{}<name val=\"{}\"/></font>",
                if f.bold { "<b/>" } else { "" },
                if f.italic { "<i/>" } else { "" },
                if f.strike { "<strike/>" } else { "" },
                if f.underline { "<u/>" } else { "" },
                if f.size > 0.0 { f.size } else { 11.0 },
                f.color.as_ref().map(|c| format!("<color rgb=\"FF{c}\"/>")).unwrap_or_default(),
                attr(if f.name.is_empty() { "Calibri" } else { &f.name })
            );
        }
        st.push_str("</fonts>");
        let mut fills: Vec<String> = vec!["<fill><patternFill patternType=\"none\"/></fill>".into(), "<fill><patternFill patternType=\"gray125\"/></fill>".into()];
        let mut xfs = String::new();
        let xf_list: Vec<Xf> = if self.xfs.is_empty() { vec![Xf::default()] } else { self.xfs.clone() };
        for xf in &xf_list {
            let fill_id = match &xf.fill {
                Some(h) => {
                    let f = format!("<fill><patternFill patternType=\"solid\"><fgColor rgb=\"FF{h}\"/><bgColor indexed=\"64\"/></patternFill></fill>");
                    match fills.iter().position(|x| *x == f) {
                        Some(i) => i,
                        None => {
                            fills.push(f);
                            fills.len() - 1
                        }
                    }
                }
                None => 0,
            };
            let h = ["general", "left", "center", "right", "fill", "justify", "centerContinuous", "distributed"].get(xf.halign as usize).copied().unwrap_or("general");
            let v = ["top", "center", "bottom", "justify", "distributed"].get(xf.valign as usize).copied().unwrap_or("bottom");
            let font = (xf.font as usize).min(fonts.len() - 1);
            let _ = write!(xfs, "<xf numFmtId=\"{}\" fontId=\"{font}\" fillId=\"{fill_id}\" borderId=\"0\" xfId=\"0\"><alignment horizontal=\"{h}\" vertical=\"{v}\"{}/></xf>", xf.fmt, if xf.wrap { " wrapText=\"1\"" } else { "" });
        }
        let _ = write!(st, "<fills count=\"{}\">{}</fills>", fills.len(), fills.concat());
        st.push_str("<borders count=\"1\"><border><left/><right/><top/><bottom/><diagonal/></border></borders>");
        st.push_str("<cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs>");
        let _ = write!(st, "<cellXfs count=\"{}\">{xfs}</cellXfs>", xf_list.len());
        st.push_str("<cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles></styleSheet>");
        z.write("xl/styles.xml", st.into_bytes());
        let mut sst = format!("{HDR}<sst {SML} count=\"{}\" uniqueCount=\"{}\">", strings.len(), strings.len());
        for s in &strings {
            let _ = write!(sst, "<si><t xml:space=\"preserve\">{}</t></si>", escape(&crate::xlsx::encode_x(s)));
        }
        sst.push_str("</sst>");
        z.write("xl/sharedStrings.xml", sst.into_bytes());
        let k = self.sheets.len() + 1;
        let _ = write!(rels, "<Relationship Id=\"rId{k}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/><Relationship Id=\"rId{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings\" Target=\"sharedStrings.xml\"/>", k + 1);
        z.write("xl/_rels/workbook.xml.rels", format!("{HDR}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{rels}</Relationships>").into_bytes());
        let date = if self.date1904 { "<workbookPr date1904=\"1\"/>" } else { "<workbookPr/>" };
        z.write("xl/workbook.xml", format!("{HDR}<workbook {SML}>{date}<sheets>{sheets_xml}</sheets><calcPr calcId=\"0\" fullCalcOnLoad=\"1\"/></workbook>").into_bytes());
        z.write("_rels/.rels", format!("{HDR}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>").into_bytes());
        z.write("[Content_Types].xml", format!("{HDR}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>{overrides}<Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/><Override PartName=\"/xl/sharedStrings.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml\"/></Types>").into_bytes());
        let mut ordered = Zip::new();
        for nm in ["[Content_Types].xml", "_rels/.rels"].iter().map(|s| s.to_string()).chain(z.names()) {
            if !ordered.contains(&nm) {
                ordered.write(&nm, z.read(&nm)?);
            }
        }
        ordered.save()
    }
}

fn sh_warn(_w: &mut Vec<String>, _e: &str) {}

/// A cell reference of BIFF12 (row: 4 bytes, column: 14 bits and the relative flags).
fn cell_ref(row: u32, col: u16, base: Option<(u32, u32)>) -> String {
    let row_rel = col & 0x8000 != 0;
    let col_rel = col & 0x4000 != 0;
    let c = (col & 0x3FFF) as i64;
    let r = row as i64;
    let (r, c) = match base {
        // Relative rows are 20-bit signed offsets (0xFFFFF: one up), columns 14-bit ones.
        Some((br, bc)) => (if row_rel { br as i64 + ((((row & 0xF_FFFF) << 12) as i32) >> 12) as i64 } else { r }, if col_rel { bc as i64 + ((c << 50) >> 50) } else { c }),
        None => (r, c),
    };
    if r < 0 || c < 0 {
        return "#REF!".into();
    }
    format!("{}{}{}{}", if col_rel { "" } else { "$" }, formula::col_name(c as u32), if row_rel { "" } else { "$" }, r + 1)
}

/// BIFF12 formula tokens as Excel's text, at the cell (row, col).
fn decompile(rgce: &[u8], at: (u32, u32), refs: &Refs) -> std::result::Result<String, String> {
    let mut st: Vec<String> = Vec::new();
    let mut i = 0;
    let pop = |st: &mut Vec<String>| st.pop().ok_or_else(|| "formula stack underflow".to_string());
    let sheet_of = |ixti: u16| -> Option<String> {
        let t = *refs.xti.get(ixti as usize)?;
        if t < 0 {
            return None;
        }
        refs.sheets.get(t as usize).map(|s| format!("{}!", formula::quote_sheet(s)))
    };
    while i < rgce.len() {
        let ptg = rgce[i];
        i += 1;
        match ptg {
            0x01 => return Err("shared".into()),
            0x03..=0x11 => {
                let b = pop(&mut st)?;
                let a = pop(&mut st)?;
                let op = ["+", "-", "*", "/", "^", "&", "<", "<=", "=", ">=", ">", "<>", " ", ",", ":"][(ptg - 3) as usize];
                st.push(format!("{a}{op}{b}"));
            }
            0x12 => {
                let a = pop(&mut st)?;
                st.push(format!("+{a}"));
            }
            0x13 => {
                let a = pop(&mut st)?;
                st.push(format!("-{a}"));
            }
            0x14 => {
                let a = pop(&mut st)?;
                st.push(format!("{a}%"));
            }
            0x15 => {
                let a = pop(&mut st)?;
                st.push(format!("({a})"));
            }
            0x16 => st.push(String::new()),
            0x17 => {
                let n = u16_at(rgce, i) as usize;
                let units: Vec<u16> = (0..n).map(|k| u16_at(rgce, i + 2 + k * 2)).collect();
                i += 2 + n * 2;
                st.push(format!("\"{}\"", String::from_utf16_lossy(&units).replace('"', "\"\"")));
            }
            0x18 => return Err("structured references".into()),
            0x19 => {
                let kind = rgce[i];
                i += 1;
                match kind {
                    0x04 => {
                        let n = u16_at(rgce, i) as usize;
                        i += 2 + (n + 1) * 2;
                    }
                    0x10 => {
                        let a = pop(&mut st)?;
                        st.push(format!("SUM({a})"));
                        i += 2;
                    }
                    _ => i += 2,
                }
            }
            0x1C => {
                st.push(err_text(rgce[i]).to_string());
                i += 1;
            }
            0x1D => {
                st.push(if rgce[i] != 0 { "TRUE".into() } else { "FALSE".into() });
                i += 1;
            }
            0x1E => {
                st.push(u16_at(rgce, i).to_string());
                i += 2;
            }
            0x1F => {
                st.push(numfmt::general(f64_at(rgce, i)));
                i += 8;
            }
            p if p >= 0x20 => {
                let base = (p & 0x1F) | 0x20;
                match base {
                    0x20 => {
                        st.push("{}".into());
                        i += 14;
                    }
                    0x21 => {
                        let idx = u16_at(rgce, i);
                        i += 2;
                        let (name, n) = func_by_index(idx).unwrap_or(("UNKNOWN", 0));
                        let mut args = Vec::new();
                        for _ in 0..n.max(0) {
                            args.push(pop(&mut st)?);
                        }
                        args.reverse();
                        st.push(format!("{name}({})", args.join(",")));
                    }
                    0x22 => {
                        let argc = (rgce[i] & 0x7F) as usize;
                        let idx = u16_at(rgce, i + 1) & 0x7FFF;
                        i += 3;
                        let mut args = Vec::new();
                        for _ in 0..argc {
                            args.push(pop(&mut st)?);
                        }
                        args.reverse();
                        if idx == 255 {
                            let name = if args.is_empty() { "UNKNOWN".to_string() } else { args.remove(0) };
                            st.push(format!("{}({})", name.trim_start_matches("_xlfn."), args.join(",")));
                        } else {
                            st.push(format!("{}({})", func_by_index(idx).map(|f| f.0).unwrap_or("UNKNOWN"), args.join(",")));
                        }
                    }
                    0x23 => {
                        let idx = u32_at(rgce, i);
                        i += 4;
                        st.push(refs.names.get((idx as usize).wrapping_sub(1)).cloned().unwrap_or_else(|| format!("NAME{idx}")));
                    }
                    0x24 => {
                        st.push(cell_ref(u32_at(rgce, i), u16_at(rgce, i + 4), None));
                        i += 6;
                    }
                    0x25 => {
                        let (r1, r2, c1, c2) = (u32_at(rgce, i), u32_at(rgce, i + 4), u16_at(rgce, i + 8), u16_at(rgce, i + 10));
                        st.push(format!("{}:{}", cell_ref(r1, c1, None), cell_ref(r2, c2, None)));
                        i += 12;
                    }
                    0x26 | 0x27 | 0x28 => i += 6,
                    0x29 => i += 2,
                    0x2A => {
                        st.push("#REF!".into());
                        i += 6;
                    }
                    0x2B => {
                        st.push("#REF!".into());
                        i += 12;
                    }
                    0x2C => {
                        st.push(cell_ref(u32_at(rgce, i), u16_at(rgce, i + 4), Some(at)));
                        i += 6;
                    }
                    0x2D => {
                        let (r1, r2, c1, c2) = (u32_at(rgce, i), u32_at(rgce, i + 4), u16_at(rgce, i + 8), u16_at(rgce, i + 10));
                        st.push(format!("{}:{}", cell_ref(r1, c1, Some(at)), cell_ref(r2, c2, Some(at))));
                        i += 12;
                    }
                    0x39 => {
                        let idx = u32_at(rgce, i + 2);
                        i += 6;
                        st.push(refs.names.get((idx as usize).wrapping_sub(1)).cloned().unwrap_or_else(|| format!("NAME{idx}")));
                    }
                    0x3A => {
                        let sheet = sheet_of(u16_at(rgce, i)).unwrap_or_default();
                        st.push(format!("{sheet}{}", cell_ref(u32_at(rgce, i + 2), u16_at(rgce, i + 6), None)));
                        i += 8;
                    }
                    0x3B => {
                        let sheet = sheet_of(u16_at(rgce, i)).unwrap_or_default();
                        let (r1, r2, c1, c2) = (u32_at(rgce, i + 2), u32_at(rgce, i + 6), u16_at(rgce, i + 10), u16_at(rgce, i + 12));
                        st.push(format!("{sheet}{}:{}", cell_ref(r1, c1, None), cell_ref(r2, c2, None)));
                        i += 14;
                    }
                    0x3C => {
                        st.push("#REF!".into());
                        i += 8;
                    }
                    0x3D => {
                        st.push("#REF!".into());
                        i += 14;
                    }
                    _ => return Err(format!("formula token {p:#x}")),
                }
            }
            p => return Err(format!("formula token {p:#x}")),
        }
    }
    st.pop().ok_or_else(|| "empty formula".into())
}

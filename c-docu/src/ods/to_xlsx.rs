//! An OpenDocument spreadsheet as .xlsx: sheets, values and formulas (in Excel's syntax, with
//! their results), the look of the cells (fonts, fills, borders, number formats, alignment),
//! column widths, row heights, merged cells and hidden sheets. For `docu convert` and rendering.

use super::Ods;
use crate::formula::{self, Val};
use crate::odf::{self, Part};
use crate::xml::{escape, STYLE, TABLE};
use crate::zip::Zip;
use crate::Result;
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

const HDR: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
const SML: &str = "xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"";

fn attr(s: &str) -> String {
    let mut o = String::new();
    crate::xml::escape_attr(s, &mut o);
    o
}

/// Interned style pieces: each distinct XML once, by index.
#[derive(Default)]
struct Table {
    items: Vec<String>,
}

impl Table {
    fn id(&mut self, x: String) -> usize {
        match self.items.iter().position(|i| *i == x) {
            Some(i) => i,
            None => {
                self.items.push(x);
                self.items.len() - 1
            }
        }
    }
}

impl Ods {
    pub fn to_xlsx(&self) -> Result<Vec<u8>> {
        let mut z = Zip::new();
        let mut strings: Vec<String> = Vec::new();
        let mut string_ix: HashMap<String, usize> = HashMap::new();
        let mut fonts = Table::default();
        let mut fills = Table::default();
        let mut borders = Table::default();
        let mut xfs = Table::default();
        let mut numfmts: Vec<String> = Vec::new();
        fonts.id("<font><sz val=\"10\"/><name val=\"Liberation Sans\"/></font>".into());
        fills.id("<fill><patternFill patternType=\"none\"/></fill>".into());
        fills.id("<fill><patternFill patternType=\"gray125\"/></fill>".into());
        borders.id("<border><left/><right/><top/><bottom/><diagonal/></border>".into());
        xfs.id("<xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/>".into());
        let mut style_xf: HashMap<Option<String>, usize> = HashMap::new();
        let mut xf_of = |st: Option<&str>, this: &Ods, fonts: &mut Table, fills: &mut Table, borders: &mut Table, xfs: &mut Table, numfmts: &mut Vec<String>| -> usize {
            let key = st.map(str::to_string);
            if let Some(&x) = style_xf.get(&key) {
                return x;
            }
            let pkg = &this.pkg;
            let tp = odf::resolved(pkg, Part::Content, "table-cell", st, "text-properties");
            let cp = odf::resolved(pkg, Part::Content, "table-cell", st, "table-cell-properties");
            let pp = odf::resolved(pkg, Part::Content, "table-cell", st, "paragraph-properties");
            let g = |a: &[(String, String)], k: &str| odf::get(a, k).map(str::to_string);
            let mut f = String::from("<font>");
            if g(&tp, "fo:font-weight").map(|w| w == "bold" || w.parse::<u32>().map(|n| n >= 600).unwrap_or(false)).unwrap_or(false) {
                f.push_str("<b/>");
            }
            if matches!(g(&tp, "fo:font-style").as_deref(), Some("italic") | Some("oblique")) {
                f.push_str("<i/>");
            }
            if g(&tp, "style:text-line-through-style").map(|s| s != "none").unwrap_or(false) {
                f.push_str("<strike/>");
            }
            if g(&tp, "style:text-underline-style").map(|s| s != "none").unwrap_or(false) {
                f.push_str("<u/>");
            }
            let size = g(&tp, "fo:font-size").and_then(|s| odf::to_pt(&s)).unwrap_or(10.0);
            let _ = write!(f, "<sz val=\"{size}\"/>");
            if let Some(c) = g(&tp, "fo:color").and_then(|c| odf::hex(&c)) {
                let _ = write!(f, "<color rgb=\"FF{c}\"/>");
            }
            let name = g(&tp, "style:font-name").map(|n| odf::font_family(pkg, Part::Content, &n)).unwrap_or_else(|| "Liberation Sans".into());
            let _ = write!(f, "<name val=\"{}\"/></font>", attr(&name));
            let font = fonts.id(f);
            let fill = match g(&cp, "fo:background-color").and_then(|c| odf::hex(&c)) {
                Some(h) => fills.id(format!("<fill><patternFill patternType=\"solid\"><fgColor rgb=\"FF{h}\"/><bgColor indexed=\"64\"/></patternFill></fill>")),
                None => 0,
            };
            let side = |name: &str, keys: &[&str]| -> String {
                let v = keys.iter().find_map(|k| odf::get(&cp, k));
                match v.and_then(odf::border) {
                    Some((w, style, color)) => {
                        let s = match (style.as_str(), w) {
                            ("double", _) => "double",
                            ("dashed", _) => "dashed",
                            ("dotted", _) => "dotted",
                            (_, w) if w >= 2.0 => "thick",
                            (_, w) if w >= 1.0 => "medium",
                            _ => "thin",
                        };
                        format!("<{name} style=\"{s}\"><color rgb=\"FF{color}\"/></{name}>")
                    }
                    None => format!("<{name}/>"),
                }
            };
            let b = format!(
                "<border>{}{}{}{}<diagonal/></border>",
                side("left", &["fo:border-left", "fo:border"]),
                side("right", &["fo:border-right", "fo:border"]),
                side("top", &["fo:border-top", "fo:border"]),
                side("bottom", &["fo:border-bottom", "fo:border"])
            );
            let border = borders.id(b);
            let fmt = match odf::data_style_of(pkg, Part::Content, "table-cell", st) {
                Some(code) if code != "General" => match crate::numfmt::builtin_id(&code) {
                    Some(id) => id,
                    None => {
                        let i = match numfmts.iter().position(|c| *c == code) {
                            Some(i) => i,
                            None => {
                                numfmts.push(code);
                                numfmts.len() - 1
                            }
                        };
                        164 + i as u32
                    }
                },
                _ => 0,
            };
            let h = match g(&pp, "fo:text-align").as_deref() {
                Some("center") => "center",
                Some("end") | Some("right") => "right",
                Some("justify") => "justify",
                Some("start") | Some("left") => "left",
                _ => "general",
            };
            let v = match g(&cp, "style:vertical-align").as_deref() {
                Some("top") => "top",
                Some("middle") => "center",
                _ => "bottom",
            };
            // Wrapping set on the cell's own styles (the default style's would wrap every cell:
            // the spreadsheet program grows rows to fit, the renderer does not).
            let own = odf::resolved_with(pkg, Part::Content, "table-cell", st, "table-cell-properties", false);
            let wrap = g(&own, "fo:wrap-option").as_deref() == Some("wrap");
            let x = format!(
                "<xf numFmtId=\"{fmt}\" fontId=\"{font}\" fillId=\"{fill}\" borderId=\"{border}\" xfId=\"0\" applyNumberFormat=\"1\" applyFont=\"1\" applyFill=\"1\" applyBorder=\"1\" applyAlignment=\"1\"><alignment horizontal=\"{h}\" vertical=\"{v}\"{}/></xf>",
                if wrap { " wrapText=\"1\"" } else { "" }
            );
            let id = xfs.id(x);
            style_xf.insert(key, id);
            id
        };
        let sheets = self.sheets();
        let mut sheets_xml = String::new();
        let mut rels = String::new();
        let mut overrides = String::new();
        for (si, (name, _)) in sheets.iter().enumerate() {
            let n = si + 1;
            let _ = write!(sheets_xml, "<sheet name=\"{}\" sheetId=\"{n}\"{} r:id=\"rId{n}\"/>", attr(name), if self.sheet_hidden(si) { " state=\"hidden\"" } else { "" });
            let _ = write!(rels, "<Relationship Id=\"rId{n}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{n}.xml\"/>");
            let _ = write!(overrides, "<Override PartName=\"/xl/worksheets/sheet{n}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>");
            let table = self.table(si);
            let cells = self.cells(si);
            let (er, ec) = cells.iter().fold((0u32, 0u32), |a, c| (a.0.max(c.row), a.1.max(c.col)));
            let mut w = format!("{HDR}<worksheet {SML}><sheetFormatPr defaultRowHeight=\"12.8\"/>");
            // Columns: widths from their styles (inches → Excel's characters).
            let mut cols = String::new();
            for (p, first, count) in odf::columns(table) {
                if first > ec.max(25) {
                    break;
                }
                let el = odf::at(table, &p).unwrap();
                let st = el.attr_ns(TABLE, "style-name");
                let width = st.and_then(|s| odf::find_style(&self.pkg, Part::Content, "table-column", s)).and_then(|s| s.child(STYLE, "table-column-properties")).and_then(|p| p.attr_ns(STYLE, "column-width")).and_then(odf::to_pt);
                let hidden = el.attr_ns(TABLE, "visibility") == Some("collapse");
                if let Some(wpt) = width {
                    let chars = ((wpt / 0.75 - 5.0) / 7.0).max(0.5);
                    let last = (first + count).min(ec.max(25) + 1);
                    let _ = write!(cols, "<col min=\"{}\" max=\"{last}\" width=\"{:.2}\" customWidth=\"1\"{}/>", first + 1, chars, if hidden { " hidden=\"1\"" } else { "" });
                }
            }
            if !cols.is_empty() {
                let _ = write!(w, "<cols>{cols}</cols>");
            }
            w.push_str("<sheetData>");
            let mut by_row: BTreeMap<u32, Vec<&super::Cell>> = BTreeMap::new();
            for c in &cells {
                by_row.entry(c.row).or_default().push(c);
            }
            // Row heights.
            let mut heights: HashMap<u32, f64> = HashMap::new();
            for r in odf::grid(table) {
                if r.row > er {
                    break;
                }
                let el = odf::at(table, &r.path).unwrap();
                let h = el
                    .attr_ns(TABLE, "style-name")
                    .and_then(|s| odf::find_style(&self.pkg, Part::Content, "table-row", s))
                    .and_then(|s| s.child(STYLE, "table-row-properties"))
                    .filter(|p| p.attr_ns(STYLE, "use-optimal-row-height") != Some("true"))
                    .and_then(|p| p.attr_ns(STYLE, "row-height"))
                    .and_then(odf::to_pt);
                if let Some(h) = h {
                    for k in 0..r.count.min(er + 1 - r.row) {
                        heights.insert(r.row + k, h);
                    }
                }
            }
            let mut rows: Vec<u32> = by_row.keys().copied().collect();
            rows.extend(heights.keys().copied());
            rows.sort();
            rows.dedup();
            for r in rows {
                let ht = heights.get(&r).map(|h| format!(" ht=\"{h:.2}\" customHeight=\"1\"")).unwrap_or_default();
                let _ = write!(w, "<row r=\"{}\"{ht}>", r + 1);
                let mut rc = by_row.get(&r).cloned().unwrap_or_default();
                rc.sort_by_key(|c| c.col);
                for c in rc {
                    let refn = formula::cell_name(c.row, c.col);
                    let xf = xf_of(c.style.as_deref(), self, &mut fonts, &mut fills, &mut borders, &mut xfs, &mut numfmts);
                    let s = if xf > 0 { format!(" s=\"{xf}\"") } else { String::new() };
                    let fx = c.formula.as_ref().map(|f| format!("<f>{}</f>", escape(&formula::to_file(f).unwrap_or_else(|_| f.clone()))));
                    match (&c.val, fx) {
                        (Val::Str(t), None) => {
                            let i = *string_ix.entry(t.clone()).or_insert_with(|| {
                                strings.push(t.clone());
                                strings.len() - 1
                            });
                            let _ = write!(w, "<c r=\"{refn}\"{s} t=\"s\"><v>{i}</v></c>");
                        }
                        (Val::Str(t), Some(fx)) => {
                            let _ = write!(w, "<c r=\"{refn}\"{s} t=\"str\">{fx}<v>{}</v></c>", escape(t));
                        }
                        (Val::Num(nv), fx) => {
                            let _ = write!(w, "<c r=\"{refn}\"{s}>{}<v>{}</v></c>", fx.unwrap_or_default(), crate::xlsx::num_text(*nv));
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
            let merges = self.merges(si);
            if !merges.is_empty() {
                let _ = write!(w, "<mergeCells count=\"{}\">", merges.len());
                for m in &merges {
                    let _ = write!(w, "<mergeCell ref=\"{m}\"/>");
                }
                w.push_str("</mergeCells>");
            }
            w.push_str("<pageMargins left=\"0.7\" right=\"0.7\" top=\"0.75\" bottom=\"0.75\" header=\"0.3\" footer=\"0.3\"/></worksheet>");
            z.write(&format!("xl/worksheets/sheet{n}.xml"), w.into_bytes());
        }
        let mut st = format!("{HDR}<styleSheet {SML}>");
        if !numfmts.is_empty() {
            let _ = write!(st, "<numFmts count=\"{}\">", numfmts.len());
            for (i, code) in numfmts.iter().enumerate() {
                let _ = write!(st, "<numFmt numFmtId=\"{}\" formatCode=\"{}\"/>", 164 + i, attr(code));
            }
            st.push_str("</numFmts>");
        }
        let _ = write!(st, "<fonts count=\"{}\">{}</fonts>", fonts.items.len(), fonts.items.concat());
        let _ = write!(st, "<fills count=\"{}\">{}</fills>", fills.items.len(), fills.items.concat());
        let _ = write!(st, "<borders count=\"{}\">{}</borders>", borders.items.len(), borders.items.concat());
        st.push_str("<cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs>");
        let _ = write!(st, "<cellXfs count=\"{}\">{}</cellXfs>", xfs.items.len(), xfs.items.concat());
        st.push_str("<cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles></styleSheet>");
        z.write("xl/styles.xml", st.into_bytes());
        let mut sst = format!("{HDR}<sst {SML} count=\"{}\" uniqueCount=\"{}\">", strings.len(), strings.len());
        for s in &strings {
            let _ = write!(sst, "<si><t xml:space=\"preserve\">{}</t></si>", escape(&crate::xlsx::encode_x(s)));
        }
        sst.push_str("</sst>");
        z.write("xl/sharedStrings.xml", sst.into_bytes());
        let k = sheets.len() + 1;
        let _ = write!(rels, "<Relationship Id=\"rId{k}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/><Relationship Id=\"rId{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings\" Target=\"sharedStrings.xml\"/>", k + 1);
        // Named ranges as defined names.
        let mut names = String::new();
        let mut named: Vec<(String, String)> = self.named_ranges().into_iter().collect();
        named.sort();
        if !named.is_empty() {
            names.push_str("<definedNames>");
            for (n, f) in named {
                let _ = write!(names, "<definedName name=\"{}\">{}</definedName>", attr(&n), escape(&f));
            }
            names.push_str("</definedNames>");
        }
        z.write("xl/_rels/workbook.xml.rels", format!("{HDR}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{rels}</Relationships>").into_bytes());
        z.write("xl/workbook.xml", format!("{HDR}<workbook {SML}><workbookPr/><sheets>{sheets_xml}</sheets>{names}<calcPr calcId=\"0\" fullCalcOnLoad=\"1\"/></workbook>").into_bytes());
        z.write("_rels/.rels", format!("{HDR}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>").into_bytes());
        z.write(
            "[Content_Types].xml",
            format!("{HDR}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>{overrides}<Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/><Override PartName=\"/xl/sharedStrings.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml\"/></Types>").into_bytes(),
        );
        let mut ordered = Zip::new();
        for nm in ["[Content_Types].xml", "_rels/.rels"].iter().map(|s| s.to_string()).chain(z.names()) {
            if !ordered.contains(&nm) {
                ordered.write(&nm, z.read(&nm)?);
            }
        }
        ordered.save()
    }
}

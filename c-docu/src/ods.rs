//! OpenDocument spreadsheets (.ods, .ots, .fods), edited in part. Cells are addressed as Excel's
//! (`Sheet1!B3`, `'My sheet'!A1:C9`); a cell's element is split out of a repeat only when it is
//! written. Formulas are OpenFormula in the file (`of:=SUM([.B2:.C2])`) and Excel's syntax on the
//! command line; they are recalculated with docu's evaluator after an edit, and the values and the
//! text the cells show (by their number styles) written back.

use crate::formula::{self, Area, Ctx, Val, XlErr};
use crate::model::{Item, Match, Outline, RunInfo};
use crate::numfmt;
use crate::odf::{self, Part, Pkg};
use crate::props::{Color, Props};
use crate::text::{self, Finder};
use crate::xml::{Element, Node, Ns, Text, FO, NUMBER, OFFICE, STYLE, TABLE, TEXT};
use crate::{err, Result};
use std::collections::{HashMap, HashSet};

mod to_xlsx;

pub struct Ods {
    pub pkg: Pkg,
    pub kind: &'static str,
    pub warnings: Vec<String>,
    changed: HashSet<(usize, u32, u32)>,
    calcext: Ns,
}

/// A cell as read: its value (the cached one for a formula), its formula in Excel's syntax, the
/// text it shows, its style name.
#[derive(Clone, Debug)]
struct Cell {
    row: u32,
    col: u32,
    val: Val,
    formula: Option<String>,
    shown: String,
    style: Option<String>,
}

fn days_to_iso(serial: f64) -> String {
    // Serial days since 1899-12-30 (ODF's default null date).
    let days = serial.floor() as i64;
    let (y, m, d) = numfmt::civil_from_days(days + numfmt::days_from_civil(1899, 12, 30));
    let frac = serial - serial.floor();
    if frac.abs() < 1e-9 {
        format!("{y:04}-{m:02}-{d:02}")
    } else {
        let secs = (frac * 86400.0).round() as i64;
        format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}", secs / 3600, (secs / 60) % 60, secs % 60)
    }
}

fn iso_to_days(s: &str) -> Option<f64> {
    let (date, time) = s.split_once('T').unwrap_or((s, ""));
    let mut it = date.split('-');
    let y: i64 = it.next()?.parse().ok()?;
    let m: u32 = it.next()?.parse().ok()?;
    let d: u32 = it.next()?.parse().ok()?;
    let mut v = (numfmt::days_from_civil(y, m, d) - numfmt::days_from_civil(1899, 12, 30)) as f64;
    if !time.is_empty() {
        let mut t = time.split(':');
        let h: f64 = t.next()?.parse().ok()?;
        let mi: f64 = t.next().unwrap_or("0").parse().ok()?;
        let se: f64 = t.next().unwrap_or("0").trim_end_matches('Z').parse().unwrap_or(0.0);
        v += (h * 3600.0 + mi * 60.0 + se) / 86400.0;
    }
    Some(v)
}

/// `PT12H30M15S` as a fraction of a day.
fn duration_to_days(s: &str) -> Option<f64> {
    let t = s.strip_prefix("PT").or_else(|| s.strip_prefix("-PT"))?;
    let (mut h, mut m, mut sec) = (0.0, 0.0, 0.0);
    let mut num = String::new();
    for c in t.chars() {
        match c {
            'H' => h = num.parse().ok()?,
            'M' => m = num.parse().ok()?,
            'S' => sec = num.parse().ok()?,
            _ => {
                num.push(c);
                continue;
            }
        }
        num.clear();
    }
    let v = (h * 3600.0 + m * 60.0 + sec) / 86400.0;
    Some(if s.starts_with('-') { -v } else { v })
}

fn days_to_duration(v: f64) -> String {
    let secs = (v.abs() * 86400.0).round() as i64;
    format!("{}PT{:02}H{:02}M{:02}S", if v < 0.0 { "-" } else { "" }, secs / 3600, (secs / 60) % 60, secs % 60)
}

fn num_text(n: f64) -> String {
    if n == n.trunc() && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

impl Ods {
    pub fn open(pkg: Pkg) -> Result<Ods> {
        let kind = if pkg.flat() { "fods" } else if pkg.mimetype.ends_with("-template") { "ots" } else { "ods" };
        if pkg.content.root.path(OFFICE, &["body", "spreadsheet"]).is_none() {
            return Err(err("an OpenDocument spreadsheet without office:spreadsheet"));
        }
        let calcext = Ns::intern("urn:org:documentfoundation:names:experimental:calc:xmlns:calcext:1.0");
        Ok(Ods { pkg, kind, warnings: Vec::new(), changed: HashSet::new(), calcext })
    }

    fn sheet_holder(&self) -> Vec<usize> {
        let root = &self.pkg.content.root;
        let b = odf::child_index(root, OFFICE, "body").unwrap();
        let s = odf::child_index(root.children[b].as_element().unwrap(), OFFICE, "spreadsheet").unwrap();
        vec![b, s]
    }

    /// (name, path from the content root) of each sheet.
    fn sheets(&self) -> Vec<(String, Vec<usize>)> {
        let hp = self.sheet_holder();
        let holder = self.pkg.at(Part::Content, &hp).unwrap();
        holder
            .children
            .iter()
            .enumerate()
            .filter_map(|(i, n)| {
                let e = n.as_element().filter(|e| e.is(TABLE, "table"))?;
                let mut p = hp.clone();
                p.push(i);
                Some((e.attr_ns(TABLE, "name").unwrap_or("").to_string(), p))
            })
            .collect()
    }

    pub fn sheet_names(&self) -> Vec<String> {
        self.sheets().into_iter().map(|s| s.0).collect()
    }

    pub fn sheet_index(&self, name: &str) -> Option<usize> {
        let n = name.trim_matches('\'');
        self.sheets().iter().position(|s| s.0.eq_ignore_ascii_case(n))
    }

    fn table(&self, si: usize) -> &Element {
        let p = &self.sheets()[si].1;
        self.pkg.at(Part::Content, p).unwrap()
    }

    fn sheet_hidden(&self, si: usize) -> bool {
        let t = self.table(si);
        t.attr_ns(TABLE, "style-name")
            .and_then(|s| odf::find_style(&self.pkg, Part::Content, "table", s))
            .and_then(|s| s.child(STYLE, "table-properties"))
            .map(|p| p.attr_ns(TABLE, "display") == Some("false"))
            .unwrap_or(false)
    }

    // ── reading cells ────────────────────────────────────────────────────────────────────────

    /// The cells of a sheet that hold something, repeats expanded (within the used area).
    fn cells(&self, si: usize) -> Vec<Cell> {
        let table = self.table(si);
        let cols = odf::columns(table);
        let col_default = |c: u32| cols.iter().find(|(_, a, n)| c >= *a && c < a + n).and_then(|(p, _, _)| odf::at(table, p)?.attr_ns(TABLE, "default-cell-style-name").map(str::to_string));
        let mut out = Vec::new();
        for r in odf::grid(table) {
            let rowel = odf::at(table, &r.path).unwrap();
            let row_default = rowel.attr_ns(TABLE, "default-cell-style-name").map(str::to_string);
            let mut row_cells = Vec::new();
            for c in &r.cells {
                let ce = odf::at(rowel, &c.path).unwrap();
                let style = ce.attr_ns(TABLE, "style-name").map(str::to_string);
                if c.covered && ce.children.is_empty() {
                    continue;
                }
                let Some((val, f, shown)) = self.read_cell(ce) else { continue };
                if c.covered {
                    continue;
                }
                for k in 0..c.count.min(1024) {
                    let col = c.col + k;
                    let st = style.clone().or_else(|| row_default.clone()).or_else(|| col_default(col));
                    row_cells.push(Cell { row: 0, col, val: val.clone(), formula: f.clone(), shown: shown.clone(), style: st });
                }
            }
            if row_cells.is_empty() {
                continue;
            }
            for k in 0..r.count.min(1024) {
                for c in &row_cells {
                    let mut c2 = c.clone();
                    c2.row = r.row + k;
                    out.push(c2);
                }
            }
        }
        out
    }

    /// A cell element's value, formula and shown text; None when it holds nothing.
    fn read_cell(&self, ce: &Element) -> Option<(Val, Option<String>, String)> {
        let shown: String = ce.elements().filter(|e| e.is(TEXT, "p") || e.is(TEXT, "h")).map(|p| odf::text_of(p).replace('\u{FFFC}', "")).collect::<Vec<_>>().join("\n");
        let f = ce.attr_ns(TABLE, "formula").and_then(odf::formula_from_odf);
        let vt = ce.attr_ns(OFFICE, "value-type");
        let val = match vt {
            Some("float") | Some("percentage") | Some("currency") => ce.attr_ns(OFFICE, "value").and_then(|v| v.parse::<f64>().ok()).map(Val::Num).unwrap_or(Val::Num(0.0)),
            Some("date") => ce.attr_ns(OFFICE, "date-value").and_then(iso_to_days).map(Val::Num).unwrap_or(Val::Empty),
            Some("time") => ce.attr_ns(OFFICE, "time-value").and_then(duration_to_days).map(Val::Num).unwrap_or(Val::Empty),
            Some("boolean") => Val::Bool(matches!(ce.attr_ns(OFFICE, "boolean-value"), Some("true") | Some("1"))),
            Some("string") => Val::Str(ce.attr_ns(OFFICE, "string-value").map(str::to_string).unwrap_or_else(|| shown.clone())),
            _ => {
                if ce.attr_ns(self.calcext, "value-type") == Some("error") {
                    Val::Err(XlErr::parse(&shown).unwrap_or(XlErr::Value))
                } else if !shown.is_empty() {
                    Val::Str(shown.clone())
                } else {
                    Val::Empty
                }
            }
        };
        if matches!(val, Val::Empty) && f.is_none() {
            return None;
        }
        Some((val, f, shown))
    }

    /// The data style (as an Excel format code) a cell style uses.
    fn format_of(&self, style: Option<&str>) -> String {
        let Some(s) = style.and_then(|s| odf::find_style(&self.pkg, Part::Content, "table-cell", s)) else { return "General".into() };
        let ds = match s.attr_ns(STYLE, "data-style-name") {
            Some(d) => d.to_string(),
            None => match s.attr_ns(STYLE, "parent-style-name") {
                Some(p) if p != style.unwrap() => return self.format_of(Some(p)),
                _ => return "General".into(),
            },
        };
        for part in [Part::Content, self.pkg.styles_part()] {
            for holder in ["automatic-styles", "styles"] {
                if let Some(h) = self.pkg.root(part).child(OFFICE, holder) {
                    if let Some(d) = h.elements().find(|e| e.ns() == NUMBER && e.attr_ns(STYLE, "name") == Some(ds.as_str())) {
                        return odf::data_style_code(d);
                    }
                }
            }
        }
        "General".into()
    }

    fn display(&self, v: &Val, style: Option<&str>) -> String {
        match v {
            Val::Num(n) => numfmt::format_number(*n, &self.format_of(style), false),
            Val::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
            Val::Str(s) => s.clone(),
            Val::Err(e) => e.text().into(),
            Val::Empty => String::new(),
            Val::Arr(_) => v.clone().first().as_text(),
        }
    }

    fn used(&self, si: usize) -> (u32, u32) {
        self.cells(si).iter().fold((0, 0), |a, c| (a.0.max(c.row), a.1.max(c.col)))
    }

    fn addr_of(&self, si: usize, r: u32, c: u32) -> String {
        format!("{}!{}", formula::quote_sheet(&self.sheets()[si].0), formula::cell_name(r, c))
    }

    /// A cell address or range (`Sheet1!A1:B3`, `B2` on the first sheet, a sheet's name).
    fn resolve(&self, addr: &str) -> Result<(usize, Area)> {
        let a = addr.trim();
        if let Some(si) = self.sheet_index(a) {
            let (er, ec) = self.used(si);
            return Ok((si, Area { sheet: None, a: formula::parse_cell("A1").unwrap(), b: formula::CellRef { row: er, col: ec, abs_row: false, abs_col: false }, whole: None }));
        }
        let area = formula::parse_area(a).ok_or_else(|| err(format!("bad address {addr:?} (Sheet1!B3, 'My sheet'!A1:C9, Sheet1!3:5)")))?;
        let si = match &area.sheet {
            Some(s) => self.sheet_index(s).ok_or_else(|| err(format!("no sheet {s:?} (there are {})", self.sheet_names().join(", "))))?,
            None => 0,
        };
        Ok((si, area))
    }

    pub fn outline(&self, runs: bool, filter: &[String]) -> Result<Outline> {
        let mut items = Vec::new();
        let mut wanted: Vec<(usize, Option<Area>)> = Vec::new();
        if filter.is_empty() {
            wanted = (0..self.sheets().len()).map(|i| (i, None)).collect();
        } else {
            for f in filter {
                let (si, a) = self.resolve(f)?;
                wanted.push((si, if self.sheet_index(f.trim()).is_some() { None } else { Some(a) }));
            }
        }
        for (si, area) in wanted {
            let (er, ec) = self.used(si);
            let mut it = Item { addr: formula::quote_sheet(&self.sheets()[si].0), kind: "sheet".into(), text: format!("A1:{}", formula::cell_name(er, ec)), ..Default::default() };
            if self.sheet_hidden(si) {
                it.extra.push(("hidden".into(), String::new()));
            }
            let merges = self.merges(si);
            if !merges.is_empty() {
                it.extra.push(("merged".into(), merges.join(" ")));
            }
            items.push(it);
            let mut cells = self.cells(si);
            cells.sort_by_key(|c| (c.row, c.col));
            for c in cells {
                if let Some(a) = &area {
                    let (r0, r1) = a.rows();
                    let (c0, c1) = a.cols();
                    if c.row < r0 || c.row > r1 || c.col < c0 || c.col > c1 {
                        continue;
                    }
                }
                let mut it = Item { addr: self.addr_of(si, c.row, c.col), kind: "cell".into(), text: c.shown.clone(), depth: 1, ..Default::default() };
                if let Some(f) = &c.formula {
                    it.extra.push(("formula".into(), format!("={f}")));
                }
                let raw = match &c.val {
                    Val::Num(n) => numfmt::general(*n),
                    v => v.as_text(),
                };
                if raw != c.shown {
                    it.extra.push(("value".into(), raw));
                }
                if runs {
                    it.runs = vec![RunInfo { text: c.shown.clone(), props: odf::text_style_summary(&self.pkg, Part::Content, "table-cell", c.style.as_deref()), start: 0, index: 0 }];
                }
                items.push(it);
            }
        }
        Ok(Outline { items })
    }

    fn merges(&self, si: usize) -> Vec<String> {
        let table = self.table(si);
        let mut out = Vec::new();
        for r in odf::grid(table) {
            let rowel = odf::at(table, &r.path).unwrap();
            for c in &r.cells {
                if c.covered || (c.span.0 <= 1 && c.span.1 <= 1) {
                    continue;
                }
                let _ = rowel;
                out.push(format!("{}:{}", formula::cell_name(r.row, c.col), formula::cell_name(r.row + c.span.0 - 1, c.col + c.span.1 - 1)));
            }
        }
        out
    }

    /// Tab-separated text of each sheet's used range.
    pub fn plain(&self) -> String {
        let mut s = String::new();
        for (si, (name, _)) in self.sheets().iter().enumerate() {
            s.push_str(&format!("== {name}\n"));
            let cells = self.cells(si);
            let grid: HashMap<(u32, u32), String> = cells.iter().map(|c| ((c.row, c.col), c.shown.clone())).collect();
            let (er, ec) = cells.iter().fold((0, 0), |a, c| (a.0.max(c.row), a.1.max(c.col)));
            if cells.is_empty() {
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

    /// Rows of shown text of a sheet (for CSV).
    pub fn rows(&self, si: usize) -> Vec<Vec<String>> {
        let cells = self.cells(si);
        if cells.is_empty() {
            return Vec::new();
        }
        let grid: HashMap<(u32, u32), String> = cells.iter().map(|c| ((c.row, c.col), c.shown.clone())).collect();
        let (er, ec) = cells.iter().fold((0, 0), |a, c| (a.0.max(c.row), a.1.max(c.col)));
        (0..=er).map(|r| (0..=ec).map(|c| grid.get(&(r, c)).cloned().unwrap_or_default()).collect()).collect()
    }

    pub fn find(&self, f: &Finder, scope: Option<&str>, formulas: bool) -> Result<Vec<Match>> {
        let mut out = Vec::new();
        let (sheets, area): (Vec<usize>, Option<Area>) = match scope {
            None => ((0..self.sheets().len()).collect(), None),
            Some(s) => {
                let (si, a) = self.resolve(s)?;
                (vec![si], if self.sheet_index(s).is_some() { None } else { Some(a) })
            }
        };
        for si in sheets {
            let mut cells = self.cells(si);
            cells.sort_by_key(|c| (c.row, c.col));
            for c in cells {
                if let Some(a) = &area {
                    let (r0, r1) = a.rows();
                    let (c0, c1) = a.cols();
                    if c.row < r0 || c.row > r1 || c.col < c0 || c.col > c1 {
                        continue;
                    }
                }
                let hay = if formulas { c.formula.clone().map(|f| format!("={f}")).unwrap_or(c.shown.clone()) } else { c.shown.clone() };
                for (a, b, _) in f.find(&hay, None) {
                    out.push(Match { addr: self.addr_of(si, c.row, c.col), start: a, end: b, text: hay.chars().skip(a).take(b - a).collect(), context: text::escape_line(&hay) });
                }
            }
        }
        Ok(out)
    }

    // ── writing cells ────────────────────────────────────────────────────────────────────────

    /// The path (from the content root) of a cell's element, split out of repeats; None when a
    /// merge covers it.
    fn cell_path(&mut self, si: usize, r: u32, c: u32) -> Option<Vec<usize>> {
        let tp = self.sheets()[si].1.clone();
        let table = self.pkg.at_mut(Part::Content, &tp)?;
        let p = odf::materialize(table, r, c)?;
        let mut full = tp;
        full.extend(p);
        Some(full)
    }

    /// The style a cell element shows with (its own, its row's or its column's default).
    fn effective_style(&self, si: usize, r: u32, c: u32) -> Option<String> {
        let table = self.table(si);
        let rows = odf::grid(table);
        let row = rows.iter().find(|x| r >= x.row && r < x.row + x.count)?;
        let rowel = odf::at(table, &row.path)?;
        let own = row.cells.iter().find(|x| c >= x.col && c < x.col + x.count).and_then(|x| odf::at(rowel, &x.path)?.attr_ns(TABLE, "style-name").map(str::to_string));
        own.or_else(|| rowel.attr_ns(TABLE, "default-cell-style-name").map(str::to_string)).or_else(|| {
            odf::columns(table).iter().find(|(_, a, n)| c >= *a && c < a + n).and_then(|(p, _, _)| odf::at(table, p)?.attr_ns(TABLE, "default-cell-style-name").map(str::to_string))
        })
    }

    pub fn set(&mut self, addr: &str, value: &str) -> Result<String> {
        let (si, area) = self.resolve(addr)?;
        if area.whole.is_some() {
            return Err(err("set takes cells or a range, not whole rows or columns"));
        }
        let rows: Vec<Vec<String>> = if value.contains(['|', ';', '\n']) && !value.starts_with('=') {
            value.split(['\n', ';']).map(|r| r.split('|').map(|c| c.to_string()).collect()).collect()
        } else {
            vec![vec![value.to_string()]]
        };
        let (r0, mut r1) = area.rows();
        let (c0, mut c1) = area.cols();
        if area.single() {
            r1 = r0 + rows.len() as u32 - 1;
            c1 = c0 + rows.iter().map(|r| r.len()).max().unwrap_or(1) as u32 - 1;
        }
        let one = rows.len() == 1 && rows[0].len() == 1;
        for r in r0..=r1 {
            for c in c0..=c1 {
                let v = if one {
                    rows[0][0].clone()
                } else {
                    match rows.get((r - r0) as usize).and_then(|row| row.get((c - c0) as usize)) {
                        Some(v) => v.clone(),
                        None => continue,
                    }
                };
                let v = if one && v.starts_with('=') && (r, c) != (r0, c0) { format!("={}", formula::shift(&v[1..], (r - r0) as i64, (c - c0) as i64)) } else { v };
                self.set_cell(si, r, c, &v)?;
            }
        }
        let a = if (r0, c0) == (r1, c1) { formula::cell_name(r0, c0) } else { format!("{}:{}", formula::cell_name(r0, c0), formula::cell_name(r1, c1)) };
        Ok(format!("{}!{a}", formula::quote_sheet(&self.sheets()[si].0)))
    }

    pub fn set_cell(&mut self, si: usize, r: u32, c: u32, value: &str) -> Result<()> {
        enum V {
            Num(f64, &'static str),
            Str(String),
            Bool(bool),
            Formula(String),
            Empty,
        }
        let style = self.effective_style(si, r, c);
        let code = self.format_of(style.as_deref());
        let v = if value.is_empty() {
            V::Empty
        } else if let Some(t) = value.strip_prefix('\'') {
            V::Str(t.to_string())
        } else if value.starts_with('=') && value.len() > 1 {
            formula::parse(&value[1..]).map_err(|e| err(format!("bad formula {value:?}: {e}")))?;
            V::Formula(value[1..].to_string())
        } else if value.eq_ignore_ascii_case("true") || value.eq_ignore_ascii_case("false") {
            V::Bool(value.eq_ignore_ascii_case("true"))
        } else if let Ok(n) = value.trim().parse::<f64>() {
            V::Num(n, if code.contains('%') { "percentage" } else if numfmt::is_date(&code) { "date" } else { "float" })
        } else if let Some(n) = formula::parse_date_time(value).filter(|_| value.contains(['-', '/', ':'])) {
            if !numfmt::is_date(&code) {
                let fmt = if value.contains(':') && value.contains(['-', '/']) { "yyyy-mm-dd hh:mm" } else if value.contains(':') { "hh:mm" } else { "yyyy-mm-dd" };
                self.style_cells(si, &[(r, c)], &Props { number_format: Some(fmt.into()), keys: vec!["numfmt".into()], ..Default::default() })?;
            }
            V::Num(n, if value.contains(['-', '/']) { "date" } else { "time" })
        } else if let Some(n) = formula::text_to_num(value).filter(|_| value.trim().ends_with('%')) {
            if !code.contains('%') {
                self.style_cells(si, &[(r, c)], &Props { number_format: Some("0%".into()), keys: vec!["numfmt".into()], ..Default::default() })?;
            }
            V::Num(n, "percentage")
        } else {
            V::Str(value.to_string())
        };
        let path = self.cell_path(si, r, c).ok_or_else(|| err(format!("{} is covered by a merged cell", self.addr_of(si, r, c))))?;
        let calcext = self.calcext;
        let cell = self.pkg.at_mut(Part::Content, &path).unwrap();
        clear_value(cell, calcext);
        cell.remove_attr(TABLE, "formula");
        match v {
            V::Empty => {
                cell.children.retain(|n| !n.as_element().map(|e| e.is(TEXT, "p")).unwrap_or(false));
            }
            V::Str(s) => {
                cell.set_attr("office:value-type", OFFICE, "string");
                cell.set_attr("calcext:value-type", calcext, "string");
                let lines = text::lines_of(&s);
                crate::odt::set_paragraphs(cell, &lines);
            }
            V::Bool(b) => write_value(cell, calcext, &Val::Bool(b), None, ""),
            V::Num(n, kind) => write_value(cell, calcext, &Val::Num(n), Some(kind), ""),
            V::Formula(f) => {
                cell.set_attr("table:formula", TABLE, &odf::formula_to_odf(&f));
                // The value comes with recalculation.
                write_value(cell, calcext, &Val::Num(0.0), Some("float"), "");
            }
        }
        // The shown text of a number (formulas get theirs when recalculated).
        let shown_val = {
            let cell = self.pkg.at(Part::Content, &path).unwrap();
            if cell.attr_ns(TABLE, "formula").is_none() && cell.attr_ns(OFFICE, "value-type").map(|t| t != "string").unwrap_or(false) {
                self.read_cell(cell).map(|x| x.0)
            } else {
                None
            }
        };
        if let Some(v) = shown_val {
            let style = self.effective_style(si, r, c);
            let shown = self.display(&v, style.as_deref());
            let cell = self.pkg.at_mut(Part::Content, &path).unwrap();
            crate::odt::set_paragraphs(cell, &[shown.as_str()]);
        }
        self.changed.insert((si, r, c));
        Ok(())
    }

    // ── formulas ─────────────────────────────────────────────────────────────────────────────

    /// Recalculates formulas: all (`all`) or those depending on the cells edited.
    pub fn recalc(&mut self, all: bool) -> usize {
        if !all && self.changed.is_empty() {
            return 0;
        }
        let nsheets = self.sheets().len();
        let mut formulas: Vec<(usize, u32, u32, String)> = Vec::new();
        let mut raws: Vec<HashMap<(u32, u32), (Val, Option<String>)>> = Vec::new();
        for si in 0..nsheets {
            let cells = self.cells(si);
            for c in &cells {
                if let Some(f) = &c.formula {
                    formulas.push((si, c.row, c.col, f.clone()));
                }
            }
            raws.push(cells.into_iter().map(|c| ((c.row, c.col), (c.val, c.formula))).collect());
        }
        let names = self.sheet_names();
        let refs: Vec<Vec<(usize, Area)>> = formulas
            .iter()
            .map(|(si, _, _, f)| {
                formula::tokenize(f)
                    .map(|toks| {
                        toks.into_iter()
                            .filter_map(|t| match t.kind {
                                formula::TokKind::Area(a) => Some((a.sheet.as_ref().and_then(|n| names.iter().position(|x| x.eq_ignore_ascii_case(n))).unwrap_or(*si), a)),
                                _ => None,
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            })
            .collect();
        let in_area = |a: &Area, r: u32, c: u32| {
            let (r0, r1) = a.rows();
            let (c0, c1) = a.cols();
            r >= r0 && r <= r1 && c >= c0 && c <= c1
        };
        let mut dirty: HashSet<(usize, u32, u32)> = HashSet::new();
        if all {
            dirty = formulas.iter().map(|f| (f.0, f.1, f.2)).collect();
        } else {
            let mut frontier: Vec<(usize, u32, u32)> = self.changed.iter().copied().collect();
            for f in &formulas {
                if self.changed.contains(&(f.0, f.1, f.2)) {
                    dirty.insert((f.0, f.1, f.2));
                }
            }
            let mut seen: HashSet<(usize, u32, u32)> = frontier.iter().copied().collect();
            while let Some((s, r, c)) = frontier.pop() {
                for (k, f) in formulas.iter().enumerate() {
                    if refs[k].iter().any(|(fs, a)| *fs == s && in_area(a, r, c)) {
                        let key = (f.0, f.1, f.2);
                        dirty.insert(key);
                        if seen.insert(key) {
                            frontier.push(key);
                        }
                    }
                }
            }
        }
        let named = self.named_ranges();
        let mut book = Book { names: &names, raws: &raws, named: &named, cache: HashMap::new(), computing: HashSet::new(), stack: Vec::new(), dirty: dirty.clone(), unsupported: HashSet::new() };
        let mut keys: Vec<_> = dirty.into_iter().collect();
        keys.sort();
        let mut results = Vec::new();
        for (s, r, c) in keys {
            results.push((s, r, c, book.value(s, r, c)));
        }
        let unsupported = book.unsupported.clone();
        let mut n = 0;
        for (s, r, c, v) in results {
            if v == Val::Err(XlErr::Name) && !unsupported.is_empty() {
                self.warnings.push(format!("{}: uses a function this tool does not calculate ({}); the spreadsheet program recalculates on open", self.addr_of(s, r, c), unsupported.iter().cloned().collect::<Vec<_>>().join(", ")));
                continue;
            }
            self.write_cached(s, r, c, &v);
            n += 1;
        }
        self.changed.clear();
        n
    }

    fn named_ranges(&self) -> HashMap<String, String> {
        let mut out = HashMap::new();
        let Some(holder) = self.pkg.at(Part::Content, &self.sheet_holder()) else { return out };
        if let Some(ne) = holder.child(TABLE, "named-expressions") {
            for e in ne.elements() {
                let Some(name) = e.attr_ns(TABLE, "name") else { continue };
                let f = if e.is(TABLE, "named-range") {
                    e.attr_ns(TABLE, "cell-range-address").map(|a| odf::formula_from_odf(&format!("of:=[{a}]")).unwrap_or_default())
                } else {
                    e.attr_ns(TABLE, "expression").and_then(odf::formula_from_odf)
                };
                if let Some(f) = f {
                    out.insert(name.to_ascii_uppercase(), f);
                }
            }
        }
        out
    }

    fn write_cached(&mut self, si: usize, r: u32, c: u32, v: &Val) {
        let style = self.effective_style(si, r, c);
        let code = self.format_of(style.as_deref());
        let shown = self.display(v, style.as_deref());
        let Some(path) = self.cell_path(si, r, c) else { return };
        let calcext = self.calcext;
        let cell = self.pkg.at_mut(Part::Content, &path).unwrap();
        clear_value(cell, calcext);
        let kind = if code.contains('%') { "percentage" } else if numfmt::is_date(&code) { "date" } else { "float" };
        write_value(cell, calcext, v, Some(kind), &shown);
        crate::odt::set_paragraphs(cell, &[shown.as_str()]);
    }

    // ── styles ───────────────────────────────────────────────────────────────────────────────

    pub fn style(&mut self, addr: &str, props: &Props, matching: Option<(&Finder, Option<usize>)>) -> Result<Vec<String>> {
        if matching.is_some() {
            return Err(err("--match is for text in paragraphs; a cell is styled whole"));
        }
        let (si, area) = self.resolve(addr)?;
        if props.column_width.is_some() || props.row_height.is_some() {
            self.size_cols_rows(si, &area, props)?;
        }
        let other: Vec<String> = props.keys.iter().filter(|k| *k != "colwidth" && *k != "rowheight").cloned().collect();
        if !other.is_empty() {
            let (r0, r1) = area.rows();
            let (c0, c1) = area.cols();
            if area.whole.is_some() && (r1 - r0 > 10000 || c1 - c0 > 1000) {
                let (er, ec) = self.used(si);
                let cells: Vec<(u32, u32)> = (r0..=r1.min(er)).flat_map(|r| (c0..=c1.min(ec)).map(move |c| (r, c))).collect();
                self.style_cells(si, &cells, props)?;
            } else {
                let cells: Vec<(u32, u32)> = (r0..=r1).flat_map(|r| (c0..=c1).map(move |c| (r, c))).collect();
                self.style_cells(si, &cells, props)?;
            }
        }
        Ok(vec![format!("{}!{}", formula::quote_sheet(&self.sheets()[si].0), area.text().split('!').next_back().unwrap_or(""))])
    }

    fn style_cells(&mut self, si: usize, cells: &[(u32, u32)], props: &Props) -> Result<()> {
        props.only(
            &[
                "bold", "italic", "underline", "strike", "size", "color", "font", "font.latin", "font.ea", "font.cs", "fill", "numfmt", "valign", "wrap", "align", "border", "colwidth",
                "rowheight", "bg", "highlight",
            ],
            "OpenDocument spreadsheet cells",
        )?;
        odf::ensure_style_containers(&mut self.pkg);
        let (tprops, fonts) = odf::text_props(props)?;
        let mut cprops: Vec<odf::Prop> = Vec::new();
        if let Some(Color::Rgb(h)) = props.fill.as_ref().or(props.shade.as_ref()) {
            cprops.push(("fo:background-color".into(), FO, format!("#{}", h.to_ascii_lowercase())));
        } else if props.fill.is_some() {
            cprops.push(("fo:background-color".into(), FO, "transparent".into()));
        }
        if let Some(v) = &props.valign {
            cprops.push(("style:vertical-align".into(), STYLE, match v.as_str() { "center" | "middle" => "middle", "bottom" => "bottom", _ => "top" }.into()));
        }
        if let Some(w) = props.wrap {
            cprops.push(("fo:wrap-option".into(), FO, if w { "wrap" } else { "no-wrap" }.into()));
        }
        for (edge, b) in &props.borders {
            let spec = if b.style == "none" {
                "none".to_string()
            } else {
                let style = match b.style.as_str() { "double" => "double", "dashed" => "dashed", "dotted" => "dotted", _ => "solid" };
                let color = b.color.as_ref().and_then(|c| c.hex()).map(|h| format!("#{}", h.to_ascii_lowercase())).unwrap_or_else(|| "#000000".into());
                format!("{}pt {style} {color}", b.width)
            };
            use crate::props::Edges;
            let names: &[&str] = match edge {
                Edges::All | Edges::Outline => &["fo:border"],
                Edges::Top => &["fo:border-top"],
                Edges::Bottom => &["fo:border-bottom"],
                Edges::Left => &["fo:border-left"],
                Edges::Right => &["fo:border-right"],
                _ => &["fo:border"],
            };
            for n in names {
                cprops.push((n.to_string(), FO, spec.clone()));
            }
        }
        let pprops = odf::para_props(&Props { align: props.align.clone(), ..Default::default() })?;
        let data_style = match &props.number_format {
            Some(code) => Some(self.number_style(code)?),
            None => None,
        };
        odf::declare_fonts(self.pkg.root_mut(Part::Content), &fonts);
        for &(r, c) in cells {
            let base = self.effective_style(si, r, c);
            let mut name = odf::derive_style(&mut self.pkg, Part::Content, "table-cell", "ce", base.as_deref(), "table-cell-properties", &cprops, &[("paragraph-properties", &pprops), ("text-properties", &tprops)]);
            if let Some(ds) = &data_style {
                // The data style is an attribute of the style itself.
                if let Some(mut st) = odf::find_style(&self.pkg, Part::Content, "table-cell", &name).cloned() {
                    if st.attr_ns(STYLE, "data-style-name") != Some(ds.as_str()) {
                        if !odf::is_automatic(&self.pkg, Part::Content, "table-cell", &name) {
                            let mut a = Element::new("style:style", STYLE);
                            a.set_attr("style:name", STYLE, "");
                            a.set_attr("style:family", STYLE, "table-cell");
                            a.set_attr("style:parent-style-name", STYLE, &name);
                            st = a;
                        }
                        st.set_attr("style:data-style-name", STYLE, ds);
                        name = odf::add_style(&mut self.pkg, Part::Content, "table-cell", "ce", st);
                    }
                }
            }
            let path = self.cell_path(si, r, c).ok_or_else(|| err(format!("{} is covered by a merged cell", self.addr_of(si, r, c))))?;
            let cell = self.pkg.at_mut(Part::Content, &path).unwrap();
            cell.set_attr("table:style-name", TABLE, &name);
            if data_style.is_some() {
                // The shown text follows the new format.
                let held = self.read_cell(self.pkg.at(Part::Content, &path).unwrap());
                if let Some((v, f, _)) = held {
                    if !matches!(v, Val::Str(_)) || f.is_some() {
                        self.write_cached(si, r, c, &v);
                    }
                }
            }
        }
        Ok(())
    }

    /// An automatic data style for an Excel format code (reused when one is the same).
    fn number_style(&mut self, code: &str) -> Result<String> {
        let probe = odf::data_style_from_code(code, "")?;
        let sig = probe.to_xml();
        let root = self.pkg.root_mut(Part::Content);
        let auto = odf::automatic_styles(root);
        for e in auto.elements().filter(|e| e.ns() == NUMBER) {
            let mut c = e.clone();
            c.set_attr("style:name", STYLE, "");
            if c.to_xml() == sig {
                return Ok(e.attr_ns(STYLE, "name").unwrap_or("").to_string());
            }
        }
        let used: HashSet<String> = auto.elements().filter_map(|e| e.attr_ns(STYLE, "name").map(str::to_string)).collect();
        let mut n = 1;
        while used.contains(&format!("Ndocu{n}")) {
            n += 1;
        }
        let name = format!("Ndocu{n}");
        let st = odf::data_style_from_code(code, &name)?;
        let at = auto.children.iter().position(|n| n.as_element().map(|e| e.is(STYLE, "style") && e.attr_ns(STYLE, "family") == Some("table-cell")).unwrap_or(false)).unwrap_or(auto.children.len());
        auto.children.insert(at, Node::Element(st));
        Ok(name)
    }

    fn size_cols_rows(&mut self, si: usize, area: &Area, props: &Props) -> Result<()> {
        odf::ensure_style_containers(&mut self.pkg);
        let tp = self.sheets()[si].1.clone();
        if let Some(w) = props.column_width {
            // Excel's width in characters: about 7 px each at 96 dpi, plus padding.
            let inches = (w * 7.0 + 5.0) / 96.0;
            let (c0, c1) = area.cols();
            for c in c0..=c1.min(c0 + 1023) {
                let table = self.pkg.at_mut(Part::Content, &tp).unwrap();
                let cols = odf::columns(table);
                let Some((p, first, count)) = cols.iter().find(|(_, a, n)| c >= *a && c < a + n).cloned() else { break };
                let (idx, parent) = p.split_last().unwrap();
                let host = odf::at_mut(table, parent).unwrap();
                let at = split_col(host, *idx, c - first, count);
                let base = host.children[at].as_element().unwrap().attr_ns(TABLE, "style-name").map(str::to_string);
                let name = odf::derive_style(&mut self.pkg, Part::Content, "table-column", "co", base.as_deref(), "table-column-properties", &[("style:column-width".into(), STYLE, format!("{inches:.4}in"))], &[]);
                let table = self.pkg.at_mut(Part::Content, &tp).unwrap();
                let host = odf::at_mut(table, parent).unwrap();
                host.children[at].as_element_mut().unwrap().set_attr("table:style-name", TABLE, &name);
            }
        }
        if let Some(h) = props.row_height {
            let (r0, r1) = area.rows();
            for r in r0..=r1.min(r0 + 4095) {
                let p = self.cell_path(si, r, 0).ok_or_else(|| err("no such row"))?;
                let rpath = &p[..p.len() - 1];
                let base = self.pkg.at(Part::Content, rpath).unwrap().attr_ns(TABLE, "style-name").map(str::to_string);
                let name = odf::derive_style(
                    &mut self.pkg,
                    Part::Content,
                    "table-row",
                    "ro",
                    base.as_deref(),
                    "table-row-properties",
                    &[("style:row-height".into(), STYLE, format!("{:.4}in", h / 72.0)), ("style:use-optimal-row-height".into(), STYLE, "false".into())],
                    &[],
                );
                self.pkg.at_mut(Part::Content, rpath).unwrap().set_attr("table:style-name", TABLE, &name);
            }
        }
        Ok(())
    }

    // ── structure ────────────────────────────────────────────────────────────────────────────

    pub fn insert(&mut self, _addr: &str, _after: bool, _text: &str, _count: usize) -> Result<Vec<String>> {
        Err(err("inserting rows or columns in .ods files is not supported yet (set the cells, or docu convert it to .xlsx)"))
    }

    pub fn delete(&mut self, addr: &str) -> Result<String> {
        let (si, area) = self.resolve(addr)?;
        if area.whole.is_some() {
            return Err(err("deleting rows or columns in .ods files is not supported yet (delete cell contents: Sheet1!B3:B9)"));
        }
        let (r0, r1) = area.rows();
        let (c0, c1) = area.cols();
        let (er, ec) = self.used(si);
        for r in r0..=r1.min(er) {
            for c in c0..=c1.min(ec) {
                if self.cells(si).iter().any(|x| x.row == r && x.col == c) {
                    self.set_cell(si, r, c, "")?;
                }
            }
        }
        Ok(format!("cleared {addr}"))
    }

    pub fn add_sheet(&mut self, name: &str, after: Option<usize>) -> Result<usize> {
        if self.sheet_index(name).is_some() {
            return Err(err(format!("there is a sheet {name:?}")));
        }
        let sheets = self.sheets();
        let mut t = Element::new("table:table", TABLE);
        t.set_attr("table:name", TABLE, name);
        if let Some(st) = sheets.first().and_then(|s| self.pkg.at(Part::Content, &s.1)).and_then(|e| e.attr_ns(TABLE, "style-name")).map(str::to_string) {
            t.set_attr("table:style-name", TABLE, &st);
        }
        t.push(Element::new("table:table-column", TABLE));
        let mut row = Element::new("table:table-row", TABLE);
        row.push(Element::new("table:table-cell", TABLE));
        t.push(row);
        let hp = self.sheet_holder();
        let at = match after.and_then(|a| sheets.get(a)) {
            Some(s) => *s.1.last().unwrap() + 1,
            None => sheets.last().map(|s| *s.1.last().unwrap() + 1).unwrap_or(0),
        };
        self.pkg.at_mut(Part::Content, &hp).unwrap().children.insert(at, Node::Element(t));
        Ok(self.sheet_index(name).unwrap())
    }

    pub fn rename_sheet(&mut self, old: &str, new: &str) -> Result<()> {
        let si = self.sheet_index(old).ok_or_else(|| err(format!("no sheet {old:?}")))?;
        if self.sheet_index(new).is_some() {
            return Err(err(format!("there is a sheet {new:?}")));
        }
        let real = self.sheets()[si].0.clone();
        let tp = self.sheets()[si].1.clone();
        self.pkg.at_mut(Part::Content, &tp).unwrap().set_attr("table:name", TABLE, new);
        // References to it in formulas and names.
        let q = |s: &str| if s.chars().all(|c| c.is_alphanumeric() || c == '_') { s.to_string() } else { format!("'{}'", s.replace('\'', "''")) };
        let (from, to) = (q(&real), q(new));
        let pats = [(format!("[${from}."), format!("[${to}.")), (format!(":${from}."), format!(":${to}.")), (format!("[{from}."), format!("[{to}.")), (format!("${from}."), format!("${to}."))];
        let root = self.pkg.root_mut(Part::Content);
        root.walk_mut(&mut |e: &mut Element| {
            for attr in ["formula", "cell-range-address", "expression", "base-cell-address", "target-range-address"] {
                if let Some(v) = e.attr_ns(TABLE, attr).map(str::to_string) {
                    let mut nv = v.clone();
                    for (a, b) in &pats {
                        nv = nv.replace(a.as_str(), b.as_str());
                    }
                    if nv != v {
                        e.set_attr(&format!("table:{attr}"), TABLE, &nv);
                    }
                }
            }
        });
        Ok(())
    }

    pub fn delete_sheet(&mut self, name: &str) -> Result<()> {
        let sheets = self.sheets();
        if sheets.len() <= 1 {
            return Err(err("a workbook keeps one sheet"));
        }
        let si = self.sheet_index(name).ok_or_else(|| err(format!("no sheet {name:?}")))?;
        let (idx, parent) = sheets[si].1.split_last().unwrap();
        self.pkg.at_mut(Part::Content, parent).unwrap().children.remove(*idx);
        Ok(())
    }

    pub fn set_sheet_hidden(&mut self, name: &str, hidden: bool) -> Result<()> {
        let si = self.sheet_index(name).ok_or_else(|| err(format!("no sheet {name:?}")))?;
        odf::ensure_style_containers(&mut self.pkg);
        let tp = self.sheets()[si].1.clone();
        let base = self.pkg.at(Part::Content, &tp).unwrap().attr_ns(TABLE, "style-name").map(str::to_string);
        let name = odf::derive_style(&mut self.pkg, Part::Content, "table", "ta", base.as_deref(), "table-properties", &[("table:display".into(), TABLE, if hidden { "false" } else { "true" }.into())], &[]);
        self.pkg.at_mut(Part::Content, &tp).unwrap().set_attr("table:style-name", TABLE, &name);
        Ok(())
    }

    pub fn save(&mut self) -> Result<Vec<u8>> {
        self.recalc(false);
        self.pkg.save()
    }

    pub fn replace(&mut self, f: &Finder, with: &str, scope: Option<&str>, nth: Option<usize>, formulas: bool) -> Result<Vec<String>> {
        let ms = self.find(f, scope, formulas)?;
        let mut done = Vec::new();
        let mut count = 0;
        // Per cell, the new content.
        let mut cells: Vec<(String, Vec<(usize, usize)>)> = Vec::new();
        for m in &ms {
            count += 1;
            if nth.map(|k| k == count).unwrap_or(true) {
                match cells.iter_mut().find(|(a, _)| *a == m.addr) {
                    Some((_, v)) => v.push((m.start, m.end)),
                    None => cells.push((m.addr.clone(), vec![(m.start, m.end)])),
                }
            }
        }
        for (addr, spans) in cells {
            let (si, area) = self.resolve(&addr)?;
            let (r, c) = (area.a.row, area.a.col);
            let cell = self.cells(si).into_iter().find(|x| x.row == r && x.col == c).unwrap();
            let hay = if formulas { cell.formula.clone().map(|f| format!("={f}")).unwrap_or(cell.shown.clone()) } else { cell.shown.clone() };
            let reps = f.find(&hay, Some(with));
            let mut s: Vec<char> = hay.chars().collect();
            for (a, b) in spans.iter().rev() {
                let rep = reps.iter().find(|x| x.0 == *a && x.1 == *b).map(|x| x.2.clone()).unwrap_or_else(|| with.to_string());
                s.splice(*a..*b, rep.chars());
                done.push(addr.clone());
            }
            let new: String = s.into_iter().collect();
            if formulas && new.starts_with('=') {
                self.set_cell(si, r, c, &new)?;
            } else if matches!(cell.val, Val::Str(_)) && cell.formula.is_none() {
                // Text: edited in its paragraphs, so rich text keeps its spans.
                let path = self.cell_path(si, r, c).unwrap();
                let el = self.pkg.at_mut(Part::Content, &path).unwrap();
                let mut left: Vec<(usize, usize)> = spans.clone();
                left.reverse();
                // Paragraph by paragraph, the matches that fall in each.
                let mut base = 0;
                let paths: Vec<usize> = el.children.iter().enumerate().filter(|(_, n)| n.as_element().map(|e| e.is(TEXT, "p")).unwrap_or(false)).map(|(i, _)| i).collect();
                for i in paths {
                    let p = el.children[i].as_element_mut().unwrap();
                    let t = odf::text_of(p);
                    let len = t.chars().count();
                    let mut mine: Vec<&(usize, usize)> = left.iter().filter(|(a, b)| *a >= base && *b <= base + len).collect();
                    mine.sort_by_key(|x| std::cmp::Reverse(x.0));
                    for (a, b) in mine {
                        let rep = reps.iter().find(|x| x.0 == *a && x.1 == *b).map(|x| x.2.clone()).unwrap_or_else(|| with.to_string());
                        odf::replace_range(p, a - base, b - base, &rep);
                    }
                    base += len + 1;
                }
                if el.attr_ns(OFFICE, "string-value").is_some() {
                    el.remove_attr(OFFICE, "string-value");
                }
                self.changed.insert((si, r, c));
            } else {
                self.set_cell(si, r, c, &new)?;
            }
        }
        done.reverse();
        Ok(done)
    }
}

fn split_col(host: &mut Element, idx: usize, pos: u32, count: u32) -> usize {
    if count <= 1 {
        return idx;
    }
    let Node::Element(el) = host.children.remove(idx) else { unreachable!() };
    let with = |n: u32| {
        let mut e = el.clone();
        if n <= 1 {
            e.remove_attr(TABLE, "number-columns-repeated");
        } else {
            e.set_attr("table:number-columns-repeated", TABLE, &n.to_string());
        }
        e
    };
    let mut parts = Vec::new();
    let mut at = idx;
    if pos > 0 {
        parts.push(Node::Element(with(pos)));
        at += 1;
    }
    parts.push(Node::Element(with(1)));
    if count - pos - 1 > 0 {
        parts.push(Node::Element(with(count - pos - 1)));
    }
    host.children.splice(idx..idx, parts);
    at
}

fn clear_value(cell: &mut Element, calcext: Ns) {
    for a in ["value-type", "value", "date-value", "time-value", "boolean-value", "string-value", "currency"] {
        cell.remove_attr(OFFICE, a);
    }
    cell.remove_attr(calcext, "value-type");
}

/// Writes a value into a cell element's attributes (and its shown text when given).
fn write_value(cell: &mut Element, calcext: Ns, v: &Val, kind: Option<&str>, shown: &str) {
    match v {
        Val::Num(n) => {
            let kind = kind.unwrap_or("float");
            match kind {
                "date" => {
                    cell.set_attr("office:value-type", OFFICE, "date");
                    cell.set_attr("office:date-value", OFFICE, &days_to_iso(*n));
                }
                "time" => {
                    cell.set_attr("office:value-type", OFFICE, "time");
                    cell.set_attr("office:time-value", OFFICE, &days_to_duration(*n));
                }
                k => {
                    cell.set_attr("office:value-type", OFFICE, k);
                    cell.set_attr("office:value", OFFICE, &num_text(*n));
                }
            }
            cell.set_attr("calcext:value-type", calcext, kind);
        }
        Val::Bool(b) => {
            cell.set_attr("office:value-type", OFFICE, "boolean");
            cell.set_attr("office:boolean-value", OFFICE, if *b { "true" } else { "false" });
            cell.set_attr("calcext:value-type", calcext, "boolean");
        }
        Val::Str(_) | Val::Empty | Val::Arr(_) => {
            cell.set_attr("office:value-type", OFFICE, "string");
            cell.set_attr("calcext:value-type", calcext, "string");
        }
        Val::Err(_) => {
            cell.set_attr("office:value-type", OFFICE, "float");
            cell.set_attr("office:value", OFFICE, "0");
            cell.set_attr("calcext:value-type", calcext, "error");
        }
    }
    if !shown.is_empty() {
        let _ = Text::new(shown);
    }
}

/// docu's evaluator over an ODS: cached values, and formulas evaluated when dirty.
struct Book<'a> {
    names: &'a [String],
    raws: &'a [HashMap<(u32, u32), (Val, Option<String>)>],
    named: &'a HashMap<String, String>,
    cache: HashMap<(usize, u32, u32), Val>,
    computing: HashSet<(usize, u32, u32)>,
    stack: Vec<(usize, u32, u32)>,
    dirty: HashSet<(usize, u32, u32)>,
    unsupported: HashSet<String>,
}

impl<'a> Book<'a> {
    fn value(&mut self, si: usize, r: u32, c: u32) -> Val {
        if let Some(v) = self.cache.get(&(si, r, c)) {
            return v.clone();
        }
        let raw = self.raws.get(si).and_then(|m| m.get(&(r, c))).cloned();
        let v = match raw {
            None => Val::Empty,
            Some((v, None)) => v,
            Some((cached, Some(f))) => {
                if !self.dirty.contains(&(si, r, c)) {
                    cached
                } else if !self.computing.insert((si, r, c)) {
                    Val::Num(0.0)
                } else {
                    self.stack.push((si, r, c));
                    let v = match formula::parse(&f) {
                        Ok(e) => {
                            collect_unknown(&e, &mut self.unsupported);
                            formula::eval(&e, self)
                        }
                        Err(_) => Val::Err(XlErr::Name),
                    };
                    self.stack.pop();
                    self.computing.remove(&(si, r, c));
                    v.first()
                }
            }
        };
        self.cache.insert((si, r, c), v.clone());
        v
    }
}

fn collect_unknown(e: &formula::Expr, out: &mut HashSet<String>) {
    use formula::Expr;
    match e {
        Expr::Call(n, args) => {
            if !crate::xlsx::KNOWN_FUNCTIONS.contains(&n.as_str()) {
                out.insert(n.clone());
            }
            for a in args {
                collect_unknown(a, out);
            }
        }
        Expr::Neg(a) | Expr::Pct(a) => collect_unknown(a, out),
        Expr::Bin(_, a, b) | Expr::Range(a, b) => {
            collect_unknown(a, out);
            collect_unknown(b, out);
        }
        _ => {}
    }
}

impl<'a> Ctx for Book<'a> {
    fn cell(&mut self, sheet: Option<&str>, row: u32, col: u32) -> Val {
        let cur = self.stack.last().map(|s| s.0).unwrap_or(0);
        let si = match sheet {
            Some(s) => match self.names.iter().position(|n| n.eq_ignore_ascii_case(s)) {
                Some(i) => i,
                None => return Val::Err(XlErr::Ref),
            },
            None => cur,
        };
        self.value(si, row, col)
    }
    fn extent(&mut self, sheet: Option<&str>) -> (u32, u32) {
        let cur = self.stack.last().map(|s| s.0).unwrap_or(0);
        let si = sheet.and_then(|s| self.names.iter().position(|n| n.eq_ignore_ascii_case(s))).unwrap_or(cur);
        self.raws.get(si).map(|m| m.keys().fold((0, 0), |a, k| (a.0.max(k.0), a.1.max(k.1)))).unwrap_or((0, 0))
    }
    fn name(&mut self, name: &str) -> Option<String> {
        self.named.get(&name.to_ascii_uppercase()).cloned()
    }
    fn sheet_exists(&mut self, sheet: &str) -> bool {
        self.names.iter().any(|n| n.eq_ignore_ascii_case(sheet))
    }
    fn here(&self) -> (u32, u32) {
        self.stack.last().map(|s| (s.1, s.2)).unwrap_or((0, 0))
    }
    fn now(&self) -> f64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0) / 86400.0 + 25569.0
    }
}

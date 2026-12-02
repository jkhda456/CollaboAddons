//! Delimited text (.csv, .tsv, .tab) as a one-sheet workbook, edited in part: the rows an edit
//! does not touch are written back as they were (their quoting, spacing, line ends), the encoding
//! (UTF-8 with or without a BOM, or the Korean code page Excel writes, CP949) and the delimiter
//! kept. Addresses as Excel's (`B3`, `data!A1:C9`, `3:5`), the sheet named after the file.

use crate::formula::{self, Area};
use crate::model::{Item, Match, Outline};
use crate::text::{self, Finder};
use crate::{err, Result};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Enc {
    Utf8,
    Utf8Bom,
    Cp949,
}

#[derive(Clone, Debug)]
struct Row {
    /// The row as it was in the file (without its line end); None once edited.
    raw: Option<String>,
    cells: Vec<String>,
}

pub struct Csv {
    pub kind: &'static str,
    pub name: String,
    delim: char,
    enc: Enc,
    eol: String,
    trailing_eol: bool,
    rows: Vec<Row>,
    pub warnings: Vec<String>,
}

/// Whether a path names a delimited text file.
pub fn is_csv_path(path: &str) -> bool {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    matches!(ext.as_str(), "csv" | "tsv" | "tab")
}

/// Splits text into rows of (raw, cells), quotes and embedded line ends handled.
fn parse(text: &str, delim: char) -> (Vec<Row>, bool) {
    let mut rows = Vec::new();
    let mut cells = Vec::new();
    let mut cell = String::new();
    let mut raw_start = 0usize;
    let mut quoted = false;
    let mut at_cell_start = true;
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut i = 0;
    let mut trailing = false;
    while i < chars.len() {
        let (pos, c) = chars[i];
        if quoted {
            if c == '"' {
                if chars.get(i + 1).map(|x| x.1) == Some('"') {
                    cell.push('"');
                    i += 2;
                    continue;
                }
                quoted = false;
            } else {
                cell.push(c);
            }
            i += 1;
            continue;
        }
        match c {
            '"' if at_cell_start => {
                quoted = true;
                at_cell_start = false;
            }
            c if c == delim => {
                cells.push(std::mem::take(&mut cell));
                at_cell_start = true;
            }
            '\r' | '\n' => {
                cells.push(std::mem::take(&mut cell));
                rows.push(Row { raw: Some(text[raw_start..pos].to_string()), cells: std::mem::take(&mut cells) });
                let skip = if c == '\r' && chars.get(i + 1).map(|x| x.1) == Some('\n') { 2 } else { 1 };
                i += skip;
                raw_start = chars.get(i).map(|x| x.0).unwrap_or(text.len());
                at_cell_start = true;
                trailing = i >= chars.len();
                continue;
            }
            c => {
                cell.push(c);
                at_cell_start = false;
            }
        }
        i += 1;
    }
    if raw_start < text.len() || !cell.is_empty() || !cells.is_empty() {
        cells.push(cell);
        rows.push(Row { raw: Some(text[raw_start..].to_string()), cells });
        trailing = false;
    }
    (rows, trailing)
}

impl Csv {
    pub fn open(data: &[u8], path: &str) -> Result<Csv> {
        let (text, enc) = if let Some(rest) = data.strip_prefix(b"\xEF\xBB\xBF") {
            (String::from_utf8(rest.to_vec()).map_err(|_| err(format!("{path}: not UTF-8 after its BOM")))?, Enc::Utf8Bom)
        } else if let Ok(s) = std::str::from_utf8(data) {
            (s.to_string(), Enc::Utf8)
        } else {
            let (s, _, bad) = encoding_rs::EUC_KR.decode(data);
            if bad {
                return Err(err(format!("{path}: neither UTF-8 nor CP949 text")));
            }
            (s.into_owned(), Enc::Cp949)
        };
        let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        let delim = if ext == "tsv" || ext == "tab" { '\t' } else { sniff(&text) };
        let eol = if text.contains("\r\n") { "\r\n" } else { "\n" }.to_string();
        let (rows, trailing_eol) = parse(&text, delim);
        let stem = std::path::Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Sheet1".into());
        Ok(Csv { kind: if delim == '\t' { "tsv" } else { "csv" }, name: stem, delim, enc, eol, trailing_eol, rows, warnings: Vec::new() })
    }

    fn quote(&self, s: &str) -> String {
        if s.contains([self.delim, '"', '\n', '\r']) || s.starts_with(' ') && self.delim != '\t' {
            format!("\"{}\"", s.replace('"', "\"\""))
        } else {
            s.to_string()
        }
    }

    pub fn save(&mut self) -> Result<Vec<u8>> {
        let mut out = String::new();
        for (i, r) in self.rows.iter().enumerate() {
            match &r.raw {
                Some(raw) => out.push_str(raw),
                None => {
                    let line: Vec<String> = r.cells.iter().map(|c| self.quote(c)).collect();
                    out.push_str(&line.join(&self.delim.to_string()));
                }
            }
            if i + 1 < self.rows.len() || self.trailing_eol {
                out.push_str(&self.eol);
            }
        }
        Ok(match self.enc {
            Enc::Utf8 => out.into_bytes(),
            Enc::Utf8Bom => [b"\xEF\xBB\xBF".to_vec(), out.into_bytes()].concat(),
            Enc::Cp949 => {
                let (b, _, bad) = encoding_rs::EUC_KR.encode(&out);
                if bad {
                    self.warnings.push("characters CP949 does not have were written as numeric references".into());
                }
                b.into_owned()
            }
        })
    }

    /// Rows of cells (for conversion).
    pub fn rows(&self) -> Vec<Vec<String>> {
        self.rows.iter().map(|r| r.cells.clone()).collect()
    }

    fn get(&self, r: u32, c: u32) -> &str {
        self.rows.get(r as usize).and_then(|x| x.cells.get(c as usize)).map(|s| s.as_str()).unwrap_or("")
    }

    fn put(&mut self, r: u32, c: u32, v: &str) {
        let (r, c) = (r as usize, c as usize);
        while self.rows.len() <= r {
            self.rows.push(Row { raw: None, cells: Vec::new() });
        }
        let row = &mut self.rows[r];
        if row.cells.get(c).map(|x| x == v).unwrap_or(v.is_empty()) {
            return;
        }
        while row.cells.len() <= c {
            row.cells.push(String::new());
        }
        row.cells[c] = v.to_string();
        // Trailing empty cells go (as they would not have been written).
        while row.cells.len() > 1 && row.cells.last().map(|x| x.is_empty()).unwrap_or(false) {
            row.cells.pop();
        }
        row.raw = None;
    }

    fn used(&self) -> (u32, u32) {
        let rows = self.rows.iter().rposition(|r| r.cells.iter().any(|c| !c.is_empty())).unwrap_or(0) as u32;
        let cols = self.rows.iter().map(|r| r.cells.len()).max().unwrap_or(1).max(1) as u32 - 1;
        (rows, cols)
    }

    fn resolve(&self, addr: &str) -> Result<Area> {
        let a = addr.trim();
        if a.eq_ignore_ascii_case(&self.name) {
            let (er, ec) = self.used();
            return Ok(formula::parse_area(&format!("A1:{}", formula::cell_name(er, ec))).unwrap());
        }
        let area = formula::parse_area(a).ok_or_else(|| err(format!("bad address {addr:?} (B3, A1:C9, 3:5, C:C)")))?;
        if let Some(s) = &area.sheet {
            if !s.eq_ignore_ascii_case(&self.name) {
                return Err(err(format!("no sheet {s:?}: a {} file has one, {:?}", self.kind, self.name)));
            }
        }
        Ok(area)
    }

    fn addr(&self, r: u32, c: u32) -> String {
        format!("{}!{}", formula::quote_sheet(&self.name), formula::cell_name(r, c))
    }

    pub fn outline(&self, _runs: bool, filter: &[String]) -> Result<Outline> {
        let (er, ec) = self.used();
        let mut items = vec![Item { addr: formula::quote_sheet(&self.name), kind: "sheet".into(), text: format!("A1:{}", formula::cell_name(er, ec)), ..Default::default() }];
        let areas: Vec<Area> = filter.iter().filter(|f| !f.eq_ignore_ascii_case(&self.name)).map(|f| self.resolve(f)).collect::<Result<_>>()?;
        for (r, row) in self.rows.iter().enumerate() {
            for (c, v) in row.cells.iter().enumerate() {
                if v.is_empty() {
                    continue;
                }
                let (r, c) = (r as u32, c as u32);
                if !areas.is_empty()
                    && !areas.iter().any(|a| {
                        let (r0, r1) = a.rows();
                        let (c0, c1) = a.cols();
                        r >= r0 && r <= r1 && c >= c0 && c <= c1
                    })
                {
                    continue;
                }
                items.push(Item { addr: self.addr(r, c), kind: "cell".into(), text: v.clone(), depth: 1, ..Default::default() });
            }
        }
        Ok(Outline { items })
    }

    /// Tab-separated text (for `text`, Markdown and CSV conversion).
    pub fn plain(&self) -> String {
        let mut s = format!("== {}\n", self.name);
        for r in &self.rows {
            let line: Vec<String> = r.cells.iter().map(|c| c.replace(['\t', '\n', '\r'], " ")).collect();
            s.push_str(line.join("\t").trim_end());
            s.push('\n');
        }
        s
    }

    pub fn find(&self, f: &Finder, scope: Option<&str>) -> Result<Vec<Match>> {
        let area = scope.map(|s| self.resolve(s)).transpose()?;
        let mut out = Vec::new();
        for (r, row) in self.rows.iter().enumerate() {
            for (c, v) in row.cells.iter().enumerate() {
                if let Some(a) = &area {
                    let (r0, r1) = a.rows();
                    let (c0, c1) = a.cols();
                    if (r as u32) < r0 || r as u32 > r1 || (c as u32) < c0 || c as u32 > c1 {
                        continue;
                    }
                }
                for (a, b, _) in f.find(v, None) {
                    out.push(Match { addr: self.addr(r as u32, c as u32), start: a, end: b, text: v.chars().skip(a).take(b - a).collect(), context: text::escape_line(v) });
                }
            }
        }
        Ok(out)
    }

    pub fn replace(&mut self, f: &Finder, with: &str, scope: Option<&str>, nth: Option<usize>) -> Result<Vec<String>> {
        let ms = self.find(f, scope)?;
        let mut done = Vec::new();
        let mut count = 0;
        let mut per: Vec<(String, Vec<(usize, usize)>)> = Vec::new();
        for m in ms {
            count += 1;
            if nth.map(|k| k == count).unwrap_or(true) {
                match per.iter_mut().find(|(a, _)| *a == m.addr) {
                    Some((_, v)) => v.push((m.start, m.end)),
                    None => per.push((m.addr, vec![(m.start, m.end)])),
                }
            }
        }
        for (addr, spans) in per {
            let a = self.resolve(&addr)?;
            let (r, c) = (a.a.row, a.a.col);
            let v = self.get(r, c).to_string();
            let reps = f.find(&v, Some(with));
            let mut chars: Vec<char> = v.chars().collect();
            for (x, y) in spans.iter().rev() {
                let rep = reps.iter().find(|t| t.0 == *x && t.1 == *y).map(|t| t.2.clone()).unwrap_or_else(|| with.to_string());
                chars.splice(*x..*y, rep.chars());
                done.push(addr.clone());
            }
            let nv: String = chars.into_iter().collect();
            self.put(r, c, &nv);
        }
        Ok(done)
    }

    pub fn set(&mut self, addr: &str, value: &str) -> Result<String> {
        let area = self.resolve(addr)?;
        if area.whole.is_some() {
            return Err(err("set takes cells or a range, not whole rows or columns"));
        }
        let value = text::unescape(value);
        let rows: Vec<Vec<String>> = if value.contains(['|', ';']) { value.split(['\n', ';']).map(|r| r.split('|').map(|c| c.to_string()).collect()).collect() } else { vec![vec![value.clone()]] };
        let (r0, r1) = area.rows();
        let (c0, c1) = area.cols();
        let one = rows.len() == 1 && rows[0].len() == 1;
        let (r1, c1) = if area.single() { (r0 + rows.len() as u32 - 1, c0 + rows.iter().map(|r| r.len()).max().unwrap_or(1) as u32 - 1) } else { (r1, c1) };
        for r in r0..=r1 {
            for c in c0..=c1 {
                let v = if one { rows[0][0].clone() } else { rows.get((r - r0) as usize).and_then(|x| x.get((c - c0) as usize)).cloned().unwrap_or_default() };
                self.put(r, c, &v);
            }
        }
        Ok(if (r0, c0) == (r1, c1) { self.addr(r0, c0) } else { format!("{}:{}", self.addr(r0, c0), formula::cell_name(r1, c1)) })
    }

    /// Rows (`3:3`, after or before) or columns (`C:C`) inserted; rows take "a|b|c" (`;` between).
    pub fn insert(&mut self, addr: &str, after: bool, value: &str, count: usize) -> Result<Vec<String>> {
        let a = self.resolve(addr)?;
        let value = text::unescape(value);
        match a.whole {
            Some('r') => {
                let at = if after { a.b.row + 1 } else { a.a.row } as usize;
                let given: Vec<Vec<String>> = if value.is_empty() { Vec::new() } else { value.split(['\n', ';']).map(|r| r.split('|').map(|c| c.to_string()).collect()).collect() };
                let n = given.len().max(count);
                for k in 0..n {
                    let cells = given.get(k).cloned().unwrap_or_default();
                    let at = at.min(self.rows.len());
                    self.rows.insert(at + k, Row { raw: None, cells });
                }
                Ok(vec![format!("{}!{}:{}", formula::quote_sheet(&self.name), at + 1, at + n)])
            }
            Some('c') => {
                let at = if after { a.b.col + 1 } else { a.a.col } as usize;
                let n = count.max(1);
                for r in &mut self.rows {
                    if r.cells.len() > at {
                        for _ in 0..n {
                            r.cells.insert(at, String::new());
                        }
                        r.raw = None;
                    }
                }
                Ok(vec![format!("{}!{}:{}", formula::quote_sheet(&self.name), formula::col_name(at as u32), formula::col_name((at + n - 1) as u32))])
            }
            _ => Err(err("insert takes rows (3:3) or columns (C:C) in a delimited file")),
        }
    }

    pub fn delete(&mut self, addr: &str) -> Result<String> {
        let a = self.resolve(addr)?;
        match a.whole {
            Some('r') => {
                let (r0, r1) = a.rows();
                let end = (r1 as usize + 1).min(self.rows.len());
                if (r0 as usize) < end {
                    self.rows.drain(r0 as usize..end);
                }
                Ok(format!("deleted rows {}", addr))
            }
            Some('c') => {
                let (c0, c1) = a.cols();
                for r in &mut self.rows {
                    if r.cells.len() > c0 as usize {
                        let end = (c1 as usize + 1).min(r.cells.len());
                        r.cells.drain(c0 as usize..end);
                        r.raw = None;
                    }
                }
                Ok(format!("deleted columns {}", addr))
            }
            _ => {
                let (r0, r1) = a.rows();
                let (c0, c1) = a.cols();
                for r in r0..=r1.min(self.rows.len() as u32) {
                    for c in c0..=c1.min(256) {
                        if !self.get(r, c).is_empty() {
                            self.put(r, c, "");
                        }
                    }
                }
                Ok(format!("cleared {addr}"))
            }
        }
    }

    /// The data as a new workbook: numbers and dates typed, text kept as text (a leading `=`
    /// does not make a formula).
    pub fn to_xlsx(&self) -> Result<Vec<u8>> {
        let bytes = crate::blank::new("x.xlsx")?;
        let crate::doc::AnyDoc::Xlsx(mut x) = crate::doc::AnyDoc::from_bytes(bytes, "x.xlsx")? else { unreachable!() };
        x.rename_sheet("Sheet1", &self.name.chars().filter(|c| !"[]:*?/\\".contains(*c)).take(31).collect::<String>())?;
        for (r, row) in self.rows.iter().enumerate() {
            for (c, v) in row.cells.iter().enumerate() {
                if v.is_empty() {
                    continue;
                }
                let v = if v.starts_with('=') || v.starts_with('\'') { format!("'{v}") } else { v.clone() };
                x.set_cell(0, r as u32, c as u32, &v)?;
            }
        }
        x.save()
    }
}

/// The delimiter of the first lines: the one of `,` `;` `\t` `|` seen most outside quotes.
fn sniff(text: &str) -> char {
    let head: String = text.lines().take(5).collect::<Vec<_>>().join("\n");
    let mut best = (',', 0);
    for d in [',', ';', '\t', '|'] {
        let mut n = 0;
        let mut q = false;
        for c in head.chars() {
            if c == '"' {
                q = !q;
            } else if c == d && !q {
                n += 1;
            }
        }
        if n > best.1 {
            best = (d, n);
        }
    }
    best.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_partial() {
        let src = "a,\"b, c\",d\r\n1,2,3\r\n\"multi\nline\",x,y\r\n";
        let mut c = Csv::open(src.as_bytes(), "t.csv").unwrap();
        assert_eq!(c.rows.len(), 3);
        assert_eq!(c.get(0, 1), "b, c");
        assert_eq!(c.get(2, 0), "multi\nline");
        assert_eq!(String::from_utf8(c.save().unwrap()).unwrap(), src);
        c.set("B2", "20").unwrap();
        assert_eq!(String::from_utf8(c.save().unwrap()).unwrap(), "a,\"b, c\",d\r\n1,20,3\r\n\"multi\nline\",x,y\r\n");
    }

    #[test]
    fn cp949() {
        let (bytes, _, _) = encoding_rs::EUC_KR.encode("이름,나이\n홍길동,30\n");
        let mut c = Csv::open(&bytes, "k.csv").unwrap();
        assert_eq!(c.get(1, 0), "홍길동");
        c.set("B2", "31").unwrap();
        let out = c.save().unwrap();
        assert_eq!(encoding_rs::EUC_KR.decode(&out).0, "이름,나이\n홍길동,31\n");
    }
}

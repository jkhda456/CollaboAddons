//! Hangul (HWP) documents through rhwp, the HWP/HWPX engine: `.hwp` (HWP 5), `.hwpx` (OWPML),
//! and the older HWP 3 and HWPML (`.hml`) files it reads. rhwp parses a document into its model,
//! edits it as Hangul's editor does (the line and page layout of what changed is computed again,
//! so Hangul opens the result as if it had made it) and writes it back in its own format.
//!
//! Addresses follow Word's: the body's paragraphs in document order, `p1` … (paragraphs in table
//! cells, text boxes and captions included, as Word's are), tables `t1` … with cells `t1.r2.c3`,
//! headers and footers `hdr1.p1`, `ftr1.p1`, footnotes `fn1.p1` and endnotes `en1.p1`.

use crate::model::{Item, Match, Outline, RunInfo};
use crate::props::{Color, LineSpacing, Props, Vert};
use crate::text::{self, Finder};
use crate::{err, Result};
use rhwp::model::control::Control;
use rhwp::model::header_footer::HeaderFooterApply;
use rhwp::model::paragraph::Paragraph;
use rhwp::DocumentCore;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
    Hwp,
    Hwpx,
    Hwp3,
    Hml,
}

pub struct Hwp {
    core: DocumentCore,
    format: Format,
    pub kind: &'static str,
    pub warnings: Vec<String>,
}

/// Where a paragraph is, as rhwp's editing calls name it.
#[derive(Clone, Debug)]
enum At {
    /// A paragraph of a section's body.
    Body { sec: usize, para: usize },
    /// A paragraph in a table cell, text box or caption: the body paragraph that holds the
    /// outermost object, and (control, cell, paragraph) down to it.
    Nested { sec: usize, para: usize, path: Vec<(usize, usize, usize)> },
    /// A header's or footer's paragraph (a section has one of each per page kind).
    HeaderFooter { sec: usize, header: bool, apply: u8, para: usize },
    /// A footnote's or endnote's paragraph.
    Note { sec: usize, para: usize, ctrl: usize, npara: usize },
    /// Somewhere rhwp does not edit (a table inside a header): read only.
    Fixed,
}

#[derive(Clone, Debug)]
struct P {
    addr: String,
    at: At,
    place: Option<String>,
    depth: usize,
}

#[derive(Clone, Debug)]
struct T {
    addr: String,
    sec: usize,
    para: usize,
    /// The way to the paragraph holding the table (empty in the body).
    path: Vec<(usize, usize, usize)>,
    ctrl: usize,
    rows: usize,
    cols: usize,
    /// (row, col, row span, col span, index of the cell's first paragraph in `Index::paras`)
    cells: Vec<(usize, usize, usize, usize, usize)>,
    /// Index of the first paragraph after the table's (where `read` announces it).
    first_para: usize,
}

#[derive(Default)]
struct Index {
    paras: Vec<P>,
    tables: Vec<T>,
    /// Stories other than the body: (id, label).
    stories: Vec<(String, String)>,
}

/// What an address names.
enum Target {
    Paras { list: Vec<usize>, range: Option<(usize, usize)> },
    Table(usize),
    Row(usize, usize),
    Cell(usize, usize),
}

fn hwp_err(e: impl std::fmt::Display) -> crate::Error {
    err(e.to_string())
}

fn apply_code(a: &HeaderFooterApply) -> u8 {
    match a {
        HeaderFooterApply::Both => 0,
        HeaderFooterApply::Even => 1,
        HeaderFooterApply::Odd => 2,
    }
}

fn apply_label(a: u8) -> &'static str {
    match a {
        1 => "even pages",
        2 => "odd pages",
        _ => "every page",
    }
}

/// Hangul's private-use characters for old Hangul (and its logo's 아래아 한) shown as Unicode
/// jamo; `map[i]` is the character of the stored text that shown character `i` comes from.
fn shown(raw: &str) -> (String, Vec<usize>) {
    let mut s = String::with_capacity(raw.len());
    let mut map = Vec::with_capacity(raw.len() + 1);
    for (i, c) in raw.chars().enumerate() {
        match rhwp::renderer::pua_oldhangul::map_pua_old_hangul(c) {
            Some(jamo) => {
                for &j in jamo {
                    s.push(j);
                    map.push(i);
                }
            }
            None => {
                s.push(c);
                map.push(i);
            }
        }
    }
    map.push(raw.chars().count());
    (s, map)
}

/// A range of shown characters as a range of stored ones (widened to whole stored characters).
fn to_raw(map: &[usize], a: usize, b: usize) -> (usize, usize) {
    let ra = map[a.min(map.len() - 1)];
    let rb = if b == 0 { 0 } else { map[(b - 1).min(map.len() - 1)] + 1 };
    (ra, rb.max(ra).min(*map.last().unwrap()))
}

fn context(t: &str, a: usize, b: usize) -> String {
    let chars: Vec<char> = t.chars().collect();
    let from = a.saturating_sub(30);
    let to = (b + 30).min(chars.len());
    let mut s = String::new();
    if from > 0 {
        s.push('…');
    }
    s.extend(&chars[from..a]);
    s.push('[');
    s.extend(&chars[a..b]);
    s.push(']');
    s.extend(&chars[b..to]);
    if to < chars.len() {
        s.push('…');
    }
    text::escape_line(&s)
}

fn css(c: u32) -> String {
    // COLORREF: 0x00BBGGRR.
    format!("#{:02X}{:02X}{:02X}", c & 0xFF, (c >> 8) & 0xFF, (c >> 16) & 0xFF)
}

/// Units: HWPUNIT is 1/7200 inch, so a point is 100 of them.
fn hwpunit(pt: f64) -> i32 {
    (pt * 100.0).round() as i32
}

impl Hwp {
    pub fn open(data: &[u8], path: &str) -> Result<Hwp> {
        use rhwp::parser::FileFormat;
        let format = match rhwp::parser::detect_format(data) {
            FileFormat::Hwp => Format::Hwp,
            FileFormat::Hwpx => Format::Hwpx,
            FileFormat::Hwp3 => Format::Hwp3,
            FileFormat::Hml => Format::Hml,
            FileFormat::DrmProtected => return Err(err(format!("{path}: protected by a DRM container; not supported"))),
            _ => return Err(err(format!("{path}: not a Hangul document"))),
        };
        let core = DocumentCore::from_bytes(data).map_err(|e| {
            let m = e.to_string();
            if m.contains("암호") || m.to_ascii_lowercase().contains("password") || m.contains("encrypt") {
                err(format!("{path}: password-protected (encrypted); not supported"))
            } else {
                err(format!("{path}: {m}"))
            }
        })?;
        let kind = match format {
            Format::Hwp => "hwp",
            Format::Hwpx => "hwpx",
            Format::Hwp3 => "hwp (HWP 3)",
            Format::Hml => "hml",
        };
        Ok(Hwp { core, format, kind, warnings: Vec::new() })
    }

    pub fn core(&self) -> &DocumentCore {
        &self.core
    }

    pub fn format(&self) -> Format {
        self.format
    }

    fn doc(&self) -> &rhwp::model::document::Document {
        self.core.document()
    }

    fn writable(&self) -> Result<()> {
        if self.doc().header.distribution {
            return Err(err("a distribution document (배포용 문서) is read-only: its author did not allow edits"));
        }
        Ok(())
    }

    // ── the index ────────────────────────────────────────────────────────────────────────────

    fn index(&self) -> Index {
        let mut ix = Index::default();
        let mut counts = [0usize; 4]; // headers, footers, footnotes, endnotes
        let mut seen_hf: Vec<(usize, bool, u8)> = Vec::new();
        let mut body_n = 0usize;
        for (sec, s) in self.doc().sections.iter().enumerate() {
            for (pi, p) in s.paragraphs.iter().enumerate() {
                body_n += 1;
                ix.paras.push(P { addr: format!("p{body_n}"), at: At::Body { sec, para: pi }, place: None, depth: 0 });
                self.scan_controls(&mut ix, p, sec, pi, &[], 0, "", &mut body_n, &mut counts, &mut seen_hf, true);
            }
        }
        ix
    }

    /// The objects in paragraph `p`: tables, text boxes and captions add paragraphs to the story
    /// being numbered (`n`); headers, footers and notes are stories of their own.
    #[allow(clippy::too_many_arguments)]
    fn scan_controls(
        &self,
        ix: &mut Index,
        p: &Paragraph,
        sec: usize,
        body_para: usize,
        path: &[(usize, usize, usize)],
        depth: usize,
        pre: &str,
        n: &mut usize,
        counts: &mut [usize; 4],
        seen_hf: &mut Vec<(usize, bool, u8)>,
        in_body: bool,
    ) {
        for (ci, c) in p.controls.iter().enumerate() {
            match c {
                Control::Table(t) => {
                    let ti = ix.tables.len();
                    ix.tables.push(T {
                        addr: format!("t{}", ti + 1),
                        sec,
                        para: body_para,
                        path: path.to_vec(),
                        ctrl: ci,
                        rows: t.row_count as usize,
                        cols: t.col_count as usize,
                        cells: Vec::new(),
                        first_para: ix.paras.len(),
                    });
                    for (k, cell) in t.cells.iter().enumerate() {
                        ix.tables[ti].cells.push((cell.row as usize, cell.col as usize, cell.row_span.max(1) as usize, cell.col_span.max(1) as usize, ix.paras.len()));
                        for (cpi, cp) in cell.paragraphs.iter().enumerate() {
                            let mut np = path.to_vec();
                            np.push((ci, k, cpi));
                            *n += 1;
                            let at = if in_body { At::Nested { sec, para: body_para, path: np.clone() } } else { At::Fixed };
                            ix.paras.push(P {
                                addr: format!("{pre}p{}", *n),
                                at,
                                place: Some(format!("t{}.r{}.c{}", ti + 1, cell.row + 1, cell.col + 1)),
                                depth: depth + 1,
                            });
                            self.scan_controls(ix, cp, sec, body_para, &np, depth + 1, pre, n, counts, seen_hf, in_body);
                        }
                    }
                }
                Control::Shape(s) => {
                    if let Some(tb) = s.drawing().and_then(|d| d.text_box.as_ref()) {
                        self.scan_list(ix, &tb.paragraphs, sec, body_para, path, ci, depth, pre, n, counts, seen_hf, in_body, "text box");
                    }
                }
                Control::Picture(pic) => {
                    if let Some(cap) = &pic.caption {
                        self.scan_list(ix, &cap.paragraphs, sec, body_para, path, ci, depth, pre, n, counts, seen_hf, in_body, "caption");
                    }
                }
                Control::Header(_) | Control::Footer(_) | Control::Footnote(_) | Control::Endnote(_) => {
                    let (k, prefix, label, paras): (usize, &str, String, &Vec<Paragraph>) = match c {
                        Control::Header(h) => (0, "hdr", format!("header ({})", apply_label(apply_code(&h.apply_to))), &h.paragraphs),
                        Control::Footer(f) => (1, "ftr", format!("footer ({})", apply_label(apply_code(&f.apply_to))), &f.paragraphs),
                        Control::Footnote(f) => (2, "fn", format!("footnote {}", f.number), &f.paragraphs),
                        Control::Endnote(f) => (3, "en", format!("endnote {}", f.number), &f.paragraphs),
                        _ => unreachable!(),
                    };
                    counts[k] += 1;
                    let id = format!("{prefix}{}", counts[k]);
                    ix.stories.push((id.clone(), label));
                    // rhwp edits a section's first header or footer for each kind of page, and
                    // notes in body paragraphs.
                    let editable_hf = |header: bool, apply: u8, seen: &mut Vec<(usize, bool, u8)>| {
                        if !path.is_empty() || !in_body || seen.contains(&(sec, header, apply)) {
                            false
                        } else {
                            seen.push((sec, header, apply));
                            true
                        }
                    };
                    let hf = match c {
                        Control::Header(h) => Some((true, apply_code(&h.apply_to))),
                        Control::Footer(f) => Some((false, apply_code(&f.apply_to))),
                        _ => None,
                    };
                    let hf_ok = hf.map(|(h, a)| editable_hf(h, a, seen_hf)).unwrap_or(false);
                    let mut sn = 0;
                    for (j, sp) in paras.iter().enumerate() {
                        sn += 1;
                        let at = match hf {
                            Some((header, apply)) if hf_ok => At::HeaderFooter { sec, header, apply, para: j },
                            None if path.is_empty() && in_body => At::Note { sec, para: body_para, ctrl: ci, npara: j },
                            _ => At::Fixed,
                        };
                        ix.paras.push(P { addr: format!("{id}.p{sn}"), at, place: None, depth: 1 });
                        // Tables in headers and notes: listed, not edited.
                        let spre = format!("{id}.");
                        self.scan_controls(ix, sp, sec, body_para, path, 1, &spre, &mut sn, counts, seen_hf, false);
                    }
                }
                _ => {}
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn scan_list(
        &self,
        ix: &mut Index,
        paras: &[Paragraph],
        sec: usize,
        body_para: usize,
        path: &[(usize, usize, usize)],
        ci: usize,
        depth: usize,
        pre: &str,
        n: &mut usize,
        counts: &mut [usize; 4],
        seen_hf: &mut Vec<(usize, bool, u8)>,
        in_body: bool,
        what: &str,
    ) {
        for (k, tp) in paras.iter().enumerate() {
            let mut np = path.to_vec();
            np.push((ci, 0, k));
            *n += 1;
            let at = if in_body { At::Nested { sec, para: body_para, path: np.clone() } } else { At::Fixed };
            ix.paras.push(P { addr: format!("{pre}p{}", *n), at, place: Some(what.into()), depth: depth + 1 });
            self.scan_controls(ix, tp, sec, body_para, &np, depth + 1, pre, n, counts, seen_hf, in_body);
        }
    }

    fn para_ref<'a>(&'a self, at: &At) -> Option<&'a Paragraph> {
        let d = self.doc();
        match at {
            At::Body { sec, para } => d.sections.get(*sec)?.paragraphs.get(*para),
            At::Nested { sec, para, path } => {
                let mut p = d.sections.get(*sec)?.paragraphs.get(*para)?;
                for &(ci, k, pi) in path {
                    p = match p.controls.get(ci)? {
                        Control::Table(t) => t.cells.get(k)?.paragraphs.get(pi)?,
                        Control::Shape(s) => s.drawing()?.text_box.as_ref()?.paragraphs.get(pi)?,
                        Control::Picture(pic) => pic.caption.as_ref()?.paragraphs.get(pi)?,
                        _ => return None,
                    };
                }
                Some(p)
            }
            At::HeaderFooter { sec, header, apply, para } => {
                for p in &d.sections.get(*sec)?.paragraphs {
                    for c in &p.controls {
                        match c {
                            Control::Header(h) if *header && apply_code(&h.apply_to) == *apply => return h.paragraphs.get(*para),
                            Control::Footer(f) if !*header && apply_code(&f.apply_to) == *apply => return f.paragraphs.get(*para),
                            _ => {}
                        }
                    }
                }
                None
            }
            At::Note { sec, para, ctrl, npara } => match d.sections.get(*sec)?.paragraphs.get(*para)?.controls.get(*ctrl)? {
                Control::Footnote(f) => f.paragraphs.get(*npara),
                Control::Endnote(f) => f.paragraphs.get(*npara),
                _ => None,
            },
            At::Fixed => None,
        }
    }

    /// Paragraph `pos` of a depth-first walk: a paragraph, then what its objects hold — the order
    /// the index lists them in (how read-only paragraphs are found).
    fn walk_para(&self, pos: usize) -> Option<&Paragraph> {
        fn walk<'a>(ps: &'a [Paragraph], out: &mut Vec<&'a Paragraph>) {
            for p in ps {
                out.push(p);
                for c in &p.controls {
                    match c {
                        Control::Table(t) => t.cells.iter().for_each(|cell| walk(&cell.paragraphs, out)),
                        Control::Shape(s) => {
                            if let Some(tb) = s.drawing().and_then(|d| d.text_box.as_ref()) {
                                walk(&tb.paragraphs, out)
                            }
                        }
                        Control::Picture(pic) => {
                            if let Some(cap) = &pic.caption {
                                walk(&cap.paragraphs, out)
                            }
                        }
                        Control::Header(h) => walk(&h.paragraphs, out),
                        Control::Footer(f) => walk(&f.paragraphs, out),
                        Control::Footnote(f) => walk(&f.paragraphs, out),
                        Control::Endnote(f) => walk(&f.paragraphs, out),
                        _ => {}
                    }
                }
            }
        }
        let mut all = Vec::new();
        for s in &self.doc().sections {
            walk(&s.paragraphs, &mut all);
        }
        all.get(pos).copied()
    }

    fn para(&self, ix: &Index, i: usize) -> Option<&Paragraph> {
        match &ix.paras[i].at {
            At::Fixed => self.walk_para(i),
            at => self.para_ref(at),
        }
    }

    fn para_text(&self, ix: &Index, i: usize) -> String {
        self.para(ix, i).map(|p| p.text.clone()).unwrap_or_default()
    }

    // ── addresses ────────────────────────────────────────────────────────────────────────────

    fn resolve(&self, ix: &Index, addr: &str) -> Result<Target> {
        let a = addr.trim();
        if a == "body" || a.is_empty() {
            return Ok(Target::Paras { list: ix.paras.iter().enumerate().filter(|(_, p)| !p.addr.contains('.')).map(|(i, _)| i).collect(), range: None });
        }
        // A character range: p3[2:9]
        let (base, range) = match a.find('[') {
            Some(i) if a.ends_with(']') => {
                let inner = &a[i + 1..a.len() - 1];
                let (x, y) = inner.split_once(':').ok_or_else(|| err(format!("bad range in {addr:?} (p3[2:9])")))?;
                let x: usize = if x.trim().is_empty() { 0 } else { x.trim().parse().map_err(|_| err(format!("bad range in {addr:?}")))? };
                let y: usize = if y.trim().is_empty() { usize::MAX } else { y.trim().parse().map_err(|_| err(format!("bad range in {addr:?}")))? };
                (&a[..i], Some((x, y)))
            }
            _ => (a, None),
        };
        // Stories: hdr1, hdr1.p2
        if let Some(story) = ix.stories.iter().find(|(id, _)| base == id || base.starts_with(&format!("{id}."))) {
            let id = &story.0;
            if base == id {
                return Ok(Target::Paras { list: ix.paras.iter().enumerate().filter(|(_, p)| p.addr.starts_with(&format!("{id}."))).map(|(i, _)| i).collect(), range });
            }
            let i = ix.paras.iter().position(|p| p.addr == base).ok_or_else(|| err(format!("no {base} (docu read FILE {id})")))?;
            return Ok(Target::Paras { list: vec![i], range });
        }
        for (pre, what) in [("hdr", "headers"), ("ftr", "footers"), ("fn", "footnotes"), ("en", "endnotes")] {
            if let Some(rest) = base.strip_prefix(pre) {
                if rest.split('.').next().map(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())).unwrap_or(false) {
                    let n = ix.stories.iter().filter(|(id, _)| id.starts_with(pre) && id[pre.len()..].chars().all(|c| c.is_ascii_digit())).count();
                    return Err(err(format!("no {base}: the document has {n} {what}")));
                }
            }
        }
        // Tables: t1, t1.r2, t1.r2.c3, t1.r2.c3.p1
        if let Some(rest) = base.strip_prefix('t') {
            let mut parts = rest.split('.');
            if let Ok(tn) = parts.next().unwrap_or("").parse::<usize>() {
                let ti = tn.checked_sub(1).filter(|&t| t < ix.tables.len()).ok_or_else(|| err(format!("no table {base} (there are {})", ix.tables.len())))?;
                let t = &ix.tables[ti];
                let r = parts.next();
                let c = parts.next();
                let pp = parts.next();
                let num = |s: &str, k: char| s.strip_prefix(k).and_then(|n| n.parse::<usize>().ok()).filter(|&n| n >= 1).ok_or_else(|| err(format!("bad address {addr:?} (t1.r2.c3.p1)")));
                let Some(r) = r else { return Ok(Target::Table(ti)) };
                let r = num(r, 'r')? - 1;
                if r >= t.rows {
                    return Err(err(format!("{} has {} rows", t.addr, t.rows)));
                }
                let Some(c) = c else { return Ok(Target::Row(ti, r)) };
                let c = num(c, 'c')? - 1;
                let cell = t
                    .cells
                    .iter()
                    .position(|&(cr, cc, rs, cs, _)| r >= cr && r < cr + rs && c >= cc && c < cc + cs)
                    .ok_or_else(|| err(format!("no cell {base}")))?;
                let list = self.cell_paras(ix, ti, cell);
                if let Some(pp) = pp {
                    let k = num(pp, 'p')? - 1;
                    let i = *list.get(k).ok_or_else(|| err(format!("{} has {} paragraphs", &base[..base.rfind('.').unwrap()], list.len())))?;
                    return Ok(Target::Paras { list: vec![i], range });
                }
                if range.is_some() {
                    return Err(err("a character range goes on a paragraph (t1.r2.c3.p1[0:4])"));
                }
                return Ok(Target::Cell(ti, cell));
            }
        }
        // Paragraphs: p3, p3-7
        if let Some(rest) = base.strip_prefix('p') {
            let (x, y) = match rest.split_once('-') {
                Some((x, y)) => (x.parse::<usize>(), y.parse::<usize>()),
                None => (rest.parse::<usize>(), rest.parse::<usize>()),
            };
            if let (Ok(x), Ok(y)) = (x, y) {
                let body: Vec<usize> = ix.paras.iter().enumerate().filter(|(_, p)| !p.addr.contains('.')).map(|(i, _)| i).collect();
                if x == 0 || y < x || y > body.len() {
                    return Err(err(format!("no {base} (the body has {} paragraphs)", body.len())));
                }
                if range.is_some() && x != y {
                    return Err(err("a character range goes on one paragraph"));
                }
                return Ok(Target::Paras { list: body[x - 1..y].to_vec(), range });
            }
        }
        Err(err(format!("bad address {addr:?} (p3, p3-7, p3[2:9], t1.r2.c3, hdr1.p1, fn1.p1, body)")))
    }

    /// The paragraphs of one cell (its own, not those of tables inside it).
    fn cell_paras(&self, ix: &Index, ti: usize, cell: usize) -> Vec<usize> {
        let t = &ix.tables[ti];
        let start = t.cells[cell].4;
        let Some(At::Nested { sec: s0, para: b0, path: p0 }) = ix.paras.get(start).map(|p| &p.at).cloned() else {
            // Read-only tables: their paragraphs by place.
            let place = ix.paras[start].place.clone();
            return ix.paras.iter().enumerate().skip(start).take_while(|(_, p)| p.place == place || p.depth > ix.paras[start].depth).filter(|(_, p)| p.place == place).map(|(i, _)| i).collect();
        };
        let depth = p0.len();
        let key = &p0[..depth - 1];
        let (ctrl, k, _) = p0[depth - 1];
        ix.paras
            .iter()
            .enumerate()
            .skip(start)
            .filter_map(|(i, p)| match &p.at {
                At::Nested { sec, para, path } if *sec == s0 && *para == b0 && path.len() == depth && &path[..depth - 1] == key && path[depth - 1].0 == ctrl && path[depth - 1].1 == k => Some(i),
                _ => None,
            })
            .collect()
    }

    fn table_of_para(&self, ix: &Index, i: usize) -> Option<usize> {
        let place = ix.paras[i].place.as_deref()?;
        let t = place.strip_prefix('t')?.split('.').next()?.parse::<usize>().ok()?;
        Some(t - 1)
    }

    // ── fields (누름틀) ───────────────────────────────────────────────────────────────────────

    /// The click-here fields (누름틀) in document order: (name, value, the index of the paragraph
    /// holding it).
    fn fields(&self, ix: &Index) -> Vec<(String, String, Option<usize>)> {
        use rhwp::document_core::queries::field_query::NestedEntry;
        let mut out = Vec::new();
        for f in self.core.collect_all_fields() {
            let Some(name) = f.field.field_name() else { continue };
            let loc = &f.location;
            let path: Vec<(usize, usize, usize)> = loc
                .nested_path
                .iter()
                .map(|e| match e {
                    NestedEntry::TableCell { control_index, cell_index, para_index } => (*control_index, *cell_index, *para_index),
                    NestedEntry::TextBox { control_index, para_index } => (*control_index, 0, *para_index),
                })
                .collect();
            let at = ix.paras.iter().position(|p| match &p.at {
                At::Body { sec, para } => path.is_empty() && *sec == loc.section_index && *para == loc.para_index,
                At::Nested { sec, para, path: pp } => *sec == loc.section_index && *para == loc.para_index && *pp == path,
                _ => false,
            });
            out.push((name.to_string(), f.value.clone(), at));
        }
        out
    }

    /// `field[NAME]` or `field[NAME#2]` (the second field of that name): (name, 0-based occurrence).
    fn field_addr(addr: &str) -> Option<(String, usize)> {
        let inner = addr.trim().strip_prefix("field[")?.strip_suffix(']')?;
        match inner.rsplit_once('#') {
            Some((n, k)) if k.parse::<usize>().map(|k| k >= 1).unwrap_or(false) => Some((n.to_string(), k.parse::<usize>().unwrap() - 1)),
            _ => Some((inner.to_string(), 0)),
        }
    }

    fn field_items(&self, ix: &Index) -> Vec<Item> {
        let mut seen: Vec<(String, usize)> = Vec::new();
        let mut items = Vec::new();
        for (name, value, at) in self.fields(ix) {
            let k = match seen.iter_mut().find(|(n, _)| *n == name) {
                Some((_, c)) => {
                    *c += 1;
                    *c
                }
                None => {
                    seen.push((name.clone(), 1));
                    1
                }
            };
            let addr = if k == 1 { format!("field[{name}]") } else { format!("field[{name}#{k}]") };
            items.push(Item { addr, kind: "field".into(), text: shown(&value).0, place: at.map(|i| ix.paras[i].addr.clone()), ..Default::default() });
        }
        items
    }

    // ── reading ──────────────────────────────────────────────────────────────────────────────

    pub fn outline(&self, runs: bool, filter: &[String]) -> Result<Outline> {
        let ix = self.index();
        let mut items = Vec::new();
        let mut announced = vec![false; ix.tables.len()];
        let mut story_done: Vec<String> = Vec::new();
        for (i, p) in ix.paras.iter().enumerate() {
            if let Some(story) = p.addr.split_once('.').map(|(s, _)| s.to_string()) {
                if !story_done.contains(&story) {
                    let label = ix.stories.iter().find(|(id, _)| *id == story).map(|(_, l)| l.clone()).unwrap_or_default();
                    items.push(Item { addr: story.clone(), kind: "story".into(), text: label, ..Default::default() });
                    story_done.push(story);
                }
            }
            if let Some(ti) = self.table_of_para(&ix, i) {
                if ti < announced.len() && !announced[ti] {
                    announced[ti] = true;
                    let t = &ix.tables[ti];
                    items.push(Item { addr: t.addr.clone(), kind: "table".into(), text: format!("{} rows x {} columns", t.rows, t.cols), depth: p.depth.saturating_sub(1), ..Default::default() });
                }
            }
            let Some(para) = self.para(&ix, i) else { continue };
            let mut it = Item { addr: p.addr.clone(), kind: "p".into(), text: shown(&para.text).0, depth: p.depth, place: p.place.clone(), ..Default::default() };
            if let Some(st) = self.doc().doc_info.styles.get(para.style_id as usize) {
                if !st.local_name.is_empty() {
                    it.style = Some(st.local_name.clone());
                }
            }
            let mut objects: Vec<&str> = Vec::new();
            for c in &para.controls {
                objects.push(match c {
                    Control::Table(_) => "table",
                    Control::Picture(_) => "image",
                    Control::Shape(_) => "shape",
                    Control::Equation(_) => "equation",
                    Control::Footnote(_) => "footnote",
                    Control::Endnote(_) => "endnote",
                    Control::Header(_) => "header",
                    Control::Footer(_) => "footer",
                    Control::Form(_) => "form",
                    Control::Hyperlink(_) => "link",
                    _ => continue,
                });
            }
            let mut uniq: Vec<&str> = Vec::new();
            for o in objects {
                if !uniq.contains(&o) {
                    uniq.push(o);
                }
            }
            let objects = uniq;
            if !objects.is_empty() {
                it.extra.push(("objects".into(), objects.join(",")));
            }
            if matches!(p.at, At::Fixed) {
                it.extra.push(("read-only".into(), String::new()));
            }
            let names: Vec<&str> = para.controls.iter().filter_map(|c| if let Control::Field(f) = c { f.field_name() } else { None }).collect();
            if !names.is_empty() {
                it.extra.push(("fields".into(), names.join(",")));
            }
            if runs {
                it.runs = self.runs_info(para);
            }
            items.push(it);
        }
        let fields = self.field_items(&ix);
        // field[NAME] in the filter: those fields (every one of that name without #N).
        let (wanted, rest): (Vec<&String>, Vec<&String>) = filter.iter().partition(|f| f.starts_with("field["));
        let mut out = if rest.is_empty() && !wanted.is_empty() { Outline::default() } else { crate::doc::filter_outline(Outline { items }, &rest.into_iter().cloned().collect::<Vec<_>>()) };
        for f in fields {
            let keep = if wanted.is_empty() {
                filter.is_empty()
            } else {
                wanted.iter().any(|w| {
                    let (name, k) = Self::field_addr(w).unwrap_or_default();
                    let (fname, fk) = Self::field_addr(&f.addr).unwrap_or_default();
                    name == fname && (k == fk || !w.contains('#'))
                })
            };
            if keep {
                out.items.push(f);
            }
        }
        if !wanted.is_empty() && !out.items.iter().any(|i| i.kind == "field") {
            return Err(err(format!("no field {} (docu read FILE lists the fields at the end)", wanted[0])));
        }
        Ok(out)
    }

    fn runs_info(&self, p: &Paragraph) -> Vec<RunInfo> {
        let chars: Vec<char> = p.text.chars().collect();
        let n = chars.len();
        // Char shape positions are UTF-16 positions of the stored text (objects included).
        let char_at = |pos: u32| p.char_offsets.iter().position(|&o| o >= pos).unwrap_or(n);
        let mut out = Vec::new();
        for (k, cs) in p.char_shapes.iter().enumerate() {
            let a = char_at(cs.start_pos);
            let b = p.char_shapes.get(k + 1).map(|x| char_at(x.start_pos)).unwrap_or(n);
            if b <= a {
                continue;
            }
            out.push(RunInfo { text: shown(&chars[a..b].iter().collect::<String>()).0, props: self.char_props(cs.char_shape_id as usize), start: a, index: 0 });
        }
        out
    }

    fn char_props(&self, id: usize) -> Vec<String> {
        let d = &self.doc().doc_info;
        let Some(cs) = d.char_shapes.get(id) else { return vec![format!("charshape={id}")] };
        let mut v = Vec::new();
        if cs.bold {
            v.push("bold".into());
        }
        if cs.italic {
            v.push("italic".into());
        }
        if !matches!(cs.underline_type, rhwp::model::style::UnderlineType::None) {
            v.push("underline".into());
        }
        if cs.strikethrough {
            v.push("strike".into());
        }
        if cs.superscript {
            v.push("super".into());
        }
        if cs.subscript {
            v.push("sub".into());
        }
        v.push(format!("size={}pt", cs.base_size as f64 / 100.0));
        if cs.text_color & 0xFFFFFF != 0 {
            v.push(format!("color={}", &css(cs.text_color)[1..]));
        }
        // Hangul (0) and Latin (1) faces.
        let face = |lang: usize| d.font_faces.get(lang).and_then(|f| f.get(cs.font_ids[lang] as usize)).map(|f| f.name.clone());
        match (face(0), face(1)) {
            (Some(h), Some(l)) if h == l => v.push(format!("font={h:?}")),
            (h, l) => {
                if let Some(h) = h {
                    v.push(format!("font.ea={h:?}"));
                }
                if let Some(l) = l {
                    v.push(format!("font.latin={l:?}"));
                }
            }
        }
        v
    }

    pub fn plain(&self) -> String {
        let mut s = String::new();
        if let Ok(o) = self.outline(false, &[]) {
            o.plain(&mut s);
        }
        s
    }

    pub fn page_count(&self) -> usize {
        self.core.page_count() as usize
    }

    pub fn find(&self, f: &Finder, scope: Option<&str>) -> Result<Vec<Match>> {
        let ix = self.index();
        let (list, range) = self.scope(&ix, scope)?;
        let mut out = Vec::new();
        for i in list {
            let raw = self.para_text(&ix, i);
            let (t, map) = shown(&raw);
            for (a, b, _) in f.find(&t, None) {
                if let Some((x, y)) = range {
                    let (ra, rb) = to_raw(&map, a, b);
                    if ra < x || rb > y {
                        continue;
                    }
                }
                out.push(Match { addr: ix.paras[i].addr.clone(), start: a, end: b, text: t.chars().skip(a).take(b - a).collect(), context: context(&t, a, b) });
            }
        }
        Ok(out)
    }

    /// The paragraphs a scope (`--in`) names; every paragraph without one.
    fn scope(&self, ix: &Index, scope: Option<&str>) -> Result<(Vec<usize>, Option<(usize, usize)>)> {
        match scope {
            None => Ok(((0..ix.paras.len()).collect(), None)),
            Some(s) => match self.resolve(ix, s)? {
                Target::Paras { list, range } => Ok((list, range)),
                Target::Table(ti) => {
                    let t = &ix.tables[ti];
                    Ok((ix.paras.iter().enumerate().filter(|(_, p)| p.place.as_deref().map(|pl| pl.starts_with(&format!("{}.", t.addr))).unwrap_or(false)).map(|(i, _)| i).collect(), None))
                }
                Target::Row(ti, r) => {
                    let pre = format!("{}.r{}.", ix.tables[ti].addr, r + 1);
                    Ok((ix.paras.iter().enumerate().filter(|(_, p)| p.place.as_deref().map(|pl| pl.starts_with(&pre)).unwrap_or(false)).map(|(i, _)| i).collect(), None))
                }
                Target::Cell(ti, c) => Ok((self.cell_paras(ix, ti, c), None)),
            },
        }
    }

    // ── editing ──────────────────────────────────────────────────────────────────────────────

    /// Replaces the stored characters [from, to) of a paragraph by `with`.
    fn replace_chars(&mut self, at: &At, from: usize, to: usize, with: &str) -> Result<()> {
        let n = to - from;
        let c = &mut self.core;
        match at {
            At::Body { sec, para } => {
                if n == 0 {
                    if !with.is_empty() {
                        c.insert_text_native(*sec, *para, from, with).map_err(hwp_err)?;
                    }
                } else {
                    c.replace_text_inheriting_char_shapes_native(*sec, *para, from, n, with).map_err(hwp_err)?;
                }
            }
            At::Nested { sec, para, path } => {
                if n > 0 {
                    c.delete_text_in_cell_by_path(*sec, *para, path, from, n).map_err(hwp_err)?;
                }
                if !with.is_empty() {
                    c.insert_text_in_cell_by_path(*sec, *para, path, from, with).map_err(hwp_err)?;
                }
            }
            At::HeaderFooter { sec, header, apply, para } => {
                if n == 0 {
                    if !with.is_empty() {
                        c.insert_text_in_header_footer_native(*sec, *header, *apply, *para, from, with).map_err(hwp_err)?;
                    }
                } else {
                    c.replace_range_in_header_footer_native(*sec, *header, *apply, *para, from, *para, to, with).map_err(hwp_err)?;
                }
            }
            At::Note { sec, para, ctrl, npara } => {
                if n > 0 {
                    c.delete_text_in_footnote_native(*sec, *para, *ctrl, *npara, from, n).map_err(hwp_err)?;
                }
                if !with.is_empty() {
                    c.insert_text_in_footnote_native(*sec, *para, *ctrl, *npara, from, with).map_err(hwp_err)?;
                }
            }
            At::Fixed => return Err(err("this paragraph is inside a header's or note's table, which is not edited (yet)")),
        }
        Ok(())
    }

    /// Splits a paragraph at a character: the text after it becomes the next paragraph.
    fn split(&mut self, at: &At, offset: usize) -> Result<()> {
        let c = &mut self.core;
        match at {
            At::Body { sec, para } => c.split_paragraph_native(*sec, *para, offset, None).map(|_| ()),
            At::Nested { sec, para, path } => c.split_paragraph_in_cell_by_path(*sec, *para, path, offset, None).map(|_| ()),
            At::HeaderFooter { sec, header, apply, para } => c.split_paragraph_in_header_footer_native(*sec, *header, *apply, *para, offset, None).map(|_| ()),
            At::Note { sec, para, ctrl, npara } => c.split_paragraph_in_footnote_native(*sec, *para, *ctrl, *npara, offset, None).map(|_| ()),
            At::Fixed => return Err(err("this paragraph is not edited (yet)")),
        }
        .map_err(hwp_err)
    }

    /// The location of the paragraph after `at` in the same list (after a split).
    fn next_at(at: &At) -> At {
        match at.clone() {
            At::Body { sec, para } => At::Body { sec, para: para + 1 },
            At::Nested { sec, para, mut path } => {
                if let Some(last) = path.last_mut() {
                    last.2 += 1;
                }
                At::Nested { sec, para, path }
            }
            At::HeaderFooter { sec, header, apply, para } => At::HeaderFooter { sec, header, apply, para: para + 1 },
            At::Note { sec, para, ctrl, npara } => At::Note { sec, para, ctrl, npara: npara + 1 },
            At::Fixed => At::Fixed,
        }
    }

    fn text_at(&self, at: &At) -> String {
        self.para_ref(at).map(|p| p.text.clone()).unwrap_or_default()
    }

    pub fn replace(&mut self, f: &Finder, with: &str, scope: Option<&str>, nth: Option<usize>) -> Result<Vec<String>> {
        self.writable()?;
        let ix = self.index();
        let (list, range) = self.scope(&ix, scope)?;
        let mut done = Vec::new();
        let mut count = 0;
        for i in list {
            let raw = self.para_text(&ix, i);
            let (t, map) = shown(&raw);
            let mut chosen = Vec::new();
            for (a, b, rep) in f.find(&t, Some(with)) {
                let (ra, rb) = to_raw(&map, a, b);
                if let Some((x, y)) = range {
                    if ra < x || rb > y {
                        continue;
                    }
                }
                count += 1;
                if nth.map(|k| k == count).unwrap_or(true) {
                    chosen.push((ra, rb, rep));
                }
            }
            if chosen.is_empty() {
                continue;
            }
            let at = ix.paras[i].at.clone();
            // Last first, so the earlier offsets stay right.
            for (a, b, rep) in chosen.into_iter().rev() {
                self.replace_chars(&at, a, b, &rep)?;
                done.push(ix.paras[i].addr.clone());
            }
        }
        Ok(done)
    }

    /// Sets the whole text of a paragraph (a blank line starts another one), a character range,
    /// or a cell (one paragraph per line).
    pub fn set_text(&mut self, addr: &str, value: &str) -> Result<String> {
        self.writable()?;
        let ix = self.index();
        let value = text::unescape(value);
        if let Some((name, k)) = Self::field_addr(addr) {
            self.core.set_field_value_by_name_at(&name, k, &value).map_err(|e| err(format!("{addr}: {e} (docu read FILE lists the fields at the end)")))?;
            return Ok(addr.to_string());
        }
        match self.resolve(&ix, addr)? {
            Target::Paras { list, range } => {
                if list.len() != 1 {
                    return Err(err("set takes one paragraph (or a cell); for several use replace or batch"));
                }
                let i = list[0];
                let at = ix.paras[i].at.clone();
                let n = self.para_text(&ix, i).chars().count();
                let (a, b) = range.map(|(a, b)| (a.min(n), b.min(n))).unwrap_or((0, n));
                if range.is_some() {
                    self.replace_chars(&at, a, b, &value)?;
                    return Ok(addr.to_string());
                }
                let paras: Vec<&str> = value.split("\n\n").collect();
                self.replace_chars(&at, 0, n, paras[0])?;
                self.append_paragraphs(&at, &paras[1..])?;
                Ok(ix.paras[i].addr.clone())
            }
            Target::Cell(ti, cell) => {
                let list = self.cell_paras(&ix, ti, cell);
                let lines = text::lines_of(&value);
                self.set_list(&ix, &list, &lines)?;
                Ok(addr.to_string())
            }
            Target::Row(ti, r) => {
                // "a|b|c" across the row's cells.
                let vals: Vec<String> = value.split('|').map(|s| s.trim().to_string()).collect();
                let t = ix.tables[ti].clone();
                for (k, v) in vals.iter().enumerate() {
                    let ix2 = self.index();
                    let Some(cell) = t.cells.iter().position(|&(cr, cc, _, _, _)| cr == r && cc == k) else { continue };
                    let list = self.cell_paras(&ix2, ti, cell);
                    self.set_list(&ix2, &list, &text::lines_of(v))?;
                }
                Ok(addr.to_string())
            }
            Target::Table(ti) => {
                // "a|b;c|d" from the first cell.
                let rows: Vec<Vec<String>> = value.split(';').map(|r| r.split('|').map(|c| c.trim().to_string()).collect()).collect();
                let t = ix.tables[ti].clone();
                for (r, row) in rows.iter().enumerate() {
                    for (k, v) in row.iter().enumerate() {
                        let ix2 = self.index();
                        let Some(cell) = t.cells.iter().position(|&(cr, cc, _, _, _)| cr == r && cc == k) else { continue };
                        let list = self.cell_paras(&ix2, ti, cell);
                        self.set_list(&ix2, &list, &text::lines_of(v))?;
                    }
                }
                Ok(addr.to_string())
            }
        }
    }

    /// Gives a list of paragraphs (a cell's) these lines: the first paragraphs take them, extra
    /// paragraphs are merged away, missing ones made by splitting.
    fn set_list(&mut self, ix: &Index, list: &[usize], lines: &[&str]) -> Result<()> {
        let Some(&first) = list.first() else { return Err(err("no paragraph there")) };
        let at0 = ix.paras[first].at.clone();
        // Remove the paragraphs after the first: empty each and merge it into the one before.
        for &i in list[1..].iter().rev() {
            let at = ix.paras[i].at.clone();
            let n = self.text_at(&at).chars().count();
            if n > 0 {
                self.replace_chars(&at, 0, n, "")?;
            }
            self.merge_into_previous(&at)?;
        }
        let n = self.text_at(&at0).chars().count();
        self.replace_chars(&at0, 0, n, lines.first().copied().unwrap_or(""))?;
        if lines.len() > 1 {
            self.append_paragraphs(&at0, &lines[1..])?;
        }
        Ok(())
    }

    fn merge_into_previous(&mut self, at: &At) -> Result<()> {
        let c = &mut self.core;
        match at {
            At::Body { sec, para } => c.merge_paragraph_native(*sec, *para).map(|_| ()),
            At::Nested { sec, para, path } => c.merge_paragraph_in_cell_by_path(*sec, *para, path).map(|_| ()),
            At::HeaderFooter { sec, header, apply, para } => c.merge_paragraph_in_header_footer_native(*sec, *header, *apply, *para).map(|_| ()),
            At::Note { sec, para, ctrl, npara } => c.merge_paragraph_in_footnote_native(*sec, *para, *ctrl, *npara).map(|_| ()),
            At::Fixed => return Err(err("this paragraph is not edited (yet)")),
        }
        .map_err(hwp_err)
    }

    /// New paragraphs after `at`, one per text, made by splitting at its end (so they take its
    /// paragraph and character shapes).
    fn append_paragraphs(&mut self, at: &At, texts: &[&str]) -> Result<Vec<At>> {
        let mut cur = at.clone();
        let mut made = Vec::new();
        for t in texts {
            let n = self.text_at(&cur).chars().count();
            self.split(&cur, n)?;
            cur = Self::next_at(&cur);
            let len = self.text_at(&cur).chars().count();
            self.replace_chars(&cur, 0, len, t)?;
            made.push(cur.clone());
        }
        Ok(made)
    }

    pub fn insert(&mut self, addr: &str, after: bool, value: &str, props: Option<&Props>) -> Result<Vec<String>> {
        self.writable()?;
        let ix = self.index();
        let value = text::unescape(value);
        match self.resolve(&ix, addr)? {
            Target::Paras { list, range: None } => {
                let i = if after { *list.last().unwrap() } else { list[0] };
                let at = ix.paras[i].at.clone();
                let lines = text::lines_of(&value);
                let made = if after {
                    self.append_paragraphs(&at, &lines)?
                } else {
                    // Split at the start: the paragraph's text moves on, the new text goes into
                    // the (now empty) first half.
                    self.split(&at, 0)?;
                    self.replace_chars(&at, 0, 0, lines[0])?;
                    let mut made = vec![at.clone()];
                    if lines.len() > 1 {
                        made.extend(self.append_paragraphs(&at, &lines[1..])?);
                    }
                    made
                };
                // The addresses of the new paragraphs, and their look.
                let ix2 = self.index();
                let first = if after { i + 1 } else { i };
                let addrs: Vec<String> = (first..first + made.len()).filter_map(|k| ix2.paras.get(k).map(|p| p.addr.clone())).collect();
                if let Some(pr) = props {
                    for a in &addrs {
                        self.style(a, pr, None)?;
                    }
                }
                Ok(addrs)
            }
            Target::Paras { range: Some(_), .. } => Err(err("insert goes after a paragraph (use set with p3[a:b] to put text in one)")),
            Target::Row(ti, r) => {
                let t = ix.tables[ti].clone();
                if !t.path.is_empty() {
                    return Err(err("rows are inserted in tables of the body (not in tables inside cells) for now"));
                }
                let rows: Vec<&str> = value.split(';').collect();
                let mut addrs = Vec::new();
                for (k, row) in rows.iter().enumerate() {
                    let at_row = if after { r + k } else { r + k };
                    self.core.insert_table_row_native(t.sec, t.para, t.ctrl, at_row as u16, after).map_err(hwp_err)?;
                    let new_r = if after { at_row + 1 } else { at_row };
                    let a = format!("{}.r{}", t.addr, new_r + 1);
                    if !row.trim().is_empty() {
                        self.set_text(&a, row)?;
                    }
                    addrs.push(a);
                }
                Ok(addrs)
            }
            _ => Err(err("insert takes a paragraph (p3) or a table row (t1.r2)")),
        }
    }

    pub fn delete(&mut self, addr: &str) -> Result<String> {
        self.writable()?;
        let ix = self.index();
        match self.resolve(&ix, addr)? {
            Target::Paras { list, range: Some((a, b)) } => {
                let at = ix.paras[list[0]].at.clone();
                let n = self.text_at(&at).chars().count();
                self.replace_chars(&at, a.min(n), b.min(n), "")?;
                Ok(format!("deleted {addr}"))
            }
            Target::Paras { list, range: None } => {
                for &i in list.iter().rev() {
                    let at = ix.paras[i].at.clone();
                    match &at {
                        At::Body { sec, para } => {
                            self.core.delete_paragraph_native(*sec, *para).map_err(hwp_err)?;
                        }
                        _ => {
                            let n = self.text_at(&at).chars().count();
                            if n > 0 {
                                self.replace_chars(&at, 0, n, "")?;
                            }
                            let first_of_list = match &at {
                                At::Nested { path, .. } => path.last().map(|x| x.2 == 0).unwrap_or(true),
                                At::HeaderFooter { para, .. } => *para == 0,
                                At::Note { npara, .. } => *npara == 0,
                                _ => true,
                            };
                            if !first_of_list {
                                self.merge_into_previous(&at)?;
                            }
                        }
                    }
                }
                Ok(format!("deleted {addr}"))
            }
            Target::Table(ti) => {
                let t = &ix.tables[ti];
                if t.path.is_empty() {
                    self.core.delete_table_control_native(t.sec, t.para, t.ctrl).map_err(hwp_err)?;
                } else {
                    self.core.delete_cell_table_control_by_path_native(t.sec, t.para, &path_json(&t.path), t.ctrl).map_err(hwp_err)?;
                }
                Ok(format!("deleted table {addr}"))
            }
            Target::Row(ti, r) => {
                let t = &ix.tables[ti];
                if !t.path.is_empty() {
                    return Err(err("rows are deleted in tables of the body (not in tables inside cells) for now"));
                }
                self.core.delete_table_row_native(t.sec, t.para, t.ctrl, r as u16).map_err(hwp_err)?;
                Ok(format!("deleted row {addr}"))
            }
            Target::Cell(ti, cell) => {
                let list = self.cell_paras(&ix, ti, cell);
                self.set_list(&ix, &list, &[""])?;
                Ok(format!("cleared {addr}"))
            }
        }
    }

    pub fn style(&mut self, addr: &str, props: &Props, matching: Option<(&Finder, Option<usize>)>) -> Result<Vec<String>> {
        self.writable()?;
        props.only(
            &[
                "bold", "italic", "underline", "strike", "size", "color", "highlight", "bg", "super", "sub", "baseline", "font", "font.latin", "font.ea", "align", "indent", "indent.right",
                "indent.first", "indent.hanging", "before", "after", "line", "keepnext", "keeplines", "pagebreak",
            ],
            "Hangul documents",
        )?;
        let (cjson, pjson) = style_json(props)?;
        let ix = self.index();
        let (list, range) = match self.resolve(&ix, addr)? {
            Target::Paras { list, range } => (list, range),
            Target::Table(_) | Target::Row(..) | Target::Cell(..) => self.scope(&ix, Some(addr))?,
        };
        let mut done = Vec::new();
        let mut count = 0;
        for i in list {
            let at = ix.paras[i].at.clone();
            let raw = self.para_text(&ix, i);
            let n = raw.chars().count();
            let mut spans = Vec::new();
            match matching {
                Some((f, nth)) => {
                    let (t, map) = shown(&raw);
                    for (a, b, _) in f.find(&t, None) {
                        count += 1;
                        if nth.map(|k| k == count).unwrap_or(true) {
                            spans.push(to_raw(&map, a, b));
                        }
                    }
                    if spans.is_empty() {
                        continue;
                    }
                }
                None => spans.push(range.map(|(a, b)| (a.min(n), b.min(n))).unwrap_or((0, n))),
            }
            if let Some(cj) = &cjson {
                for &(a, b) in &spans {
                    if b > a {
                        self.char_format(&at, a, b, cj)?;
                    }
                }
            }
            if let Some(pj) = &pjson {
                self.para_format(&at, pj)?;
            }
            done.push(ix.paras[i].addr.clone());
        }
        if done.is_empty() {
            return Err(err("no text matched"));
        }
        Ok(done)
    }

    fn char_format(&mut self, at: &At, a: usize, b: usize, json: &str) -> Result<()> {
        let c = &mut self.core;
        match at {
            At::Body { sec, para } => c.apply_char_format_native(*sec, *para, a, b, json).map(|_| ()),
            At::Nested { sec, para, path } => c.apply_char_format_in_cell_by_path(*sec, *para, path, a, b, json).map(|_| ()),
            At::HeaderFooter { sec, header, apply, para } => c.apply_char_format_in_header_footer_native(*sec, *header, *apply, *para, a, *para, b, json).map(|_| ()),
            At::Note { .. } => return Err(err("character formatting in footnotes is not supported yet")),
            At::Fixed => return Err(err("this paragraph is not edited (yet)")),
        }
        .map_err(hwp_err)
    }

    fn para_format(&mut self, at: &At, json: &str) -> Result<()> {
        let c = &mut self.core;
        match at {
            At::Body { sec, para } => c.apply_para_format_native(*sec, *para, json).map(|_| ()),
            At::Nested { sec, para, path } => c.apply_para_format_in_cell_by_path(*sec, *para, path, json).map(|_| ()),
            At::HeaderFooter { sec, header, apply, para } => c.apply_para_format_in_hf_native(*sec, *header, *apply, *para, json).map(|_| ()),
            At::Note { sec, para, ctrl, npara } => c.apply_para_format_in_footnote_native(*sec, *para, *ctrl, *npara, json).map(|_| ()),
            At::Fixed => return Err(err("this paragraph is not edited (yet)")),
        }
        .map_err(hwp_err)
    }

    /// A new table after (or before) a paragraph of the body, filled with `rows`.
    pub fn insert_table(&mut self, addr: &str, after: bool, rows: &[Vec<String>], header: bool) -> Result<String> {
        self.writable()?;
        let ix = self.index();
        let Target::Paras { list, range: None } = self.resolve(&ix, addr)? else { return Err(err("a new table goes after a paragraph (p3)")) };
        let i = if after { *list.last().unwrap() } else { list[0] };
        let At::Body { sec, para } = ix.paras[i].at.clone() else { return Err(err("new tables go in the body (after p3), not in cells, headers or notes")) };
        let nrows = rows.len().max(1);
        let ncols = rows.iter().map(|r| r.len()).max().unwrap_or(1).max(1);
        // The table goes in a paragraph of its own: split off an empty one after (before) ADDR.
        let n = self.text_at(&At::Body { sec, para }).chars().count();
        let target = if after {
            self.split(&At::Body { sec, para }, n)?;
            para + 1
        } else {
            self.split(&At::Body { sec, para }, 0)?;
            para
        };
        let before = self.index().tables.len();
        self.core.create_table_native(sec, target, 0, nrows as u16, ncols as u16).map_err(hwp_err)?;
        let ix2 = self.index();
        // The new table is the one in the target paragraph.
        let ti = ix2.tables.iter().position(|t| t.sec == sec && t.para == target && t.path.is_empty()).or_else(|| (ix2.tables.len() > before).then_some(before)).ok_or_else(|| err("the table was not made"))?;
        let taddr = ix2.tables[ti].addr.clone();
        for (r, row) in rows.iter().enumerate() {
            for (c, v) in row.iter().enumerate() {
                if !v.is_empty() {
                    self.set_text(&format!("{taddr}.r{}.c{}", r + 1, c + 1), v)?;
                }
            }
        }
        if header && !rows.is_empty() {
            let mut p = Props::default();
            p.bold = Some(true);
            p.keys.push("bold".into());
            self.style(&format!("{taddr}.r1"), &p, None)?;
        }
        Ok(taddr)
    }

    /// A picture in a new paragraph after `addr` (or at the end of a cell's paragraph): `w=`/`h=`
    /// set its size (the other follows the picture's proportions), else its own size at its dpi.
    pub fn insert_image(&mut self, addr: &str, after: bool, img: &crate::picture::Image, props: &Props) -> Result<String> {
        self.writable()?;
        props.only(&["w", "h", "alt"], "pictures in Hangul documents")?;
        let ix = self.index();
        let Target::Paras { list, range: None } = self.resolve(&ix, addr)? else { return Err(err("a picture goes after a paragraph (p3, t1.r2.c3.p1)")) };
        let i = if after { *list.last().unwrap() } else { list[0] };
        let at = ix.paras[i].at.clone();
        let (sec, para, path) = match &at {
            At::Body { sec, para } => (*sec, *para, Vec::new()),
            At::Nested { sec, para, path } => (*sec, *para, path.clone()),
            _ => return Err(err("pictures go in the body or in table cells")),
        };
        // Its size in points: given, or the picture's own at its resolution.
        let (pw, ph) = (img.px.0.max(1) as f64, img.px.1.max(1) as f64);
        let natural = (pw * 72.0 / img.dpi.0.max(1.0), ph * 72.0 / img.dpi.1.max(1.0));
        let (w, h) = match (props.width, props.height) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => (w, w * ph / pw),
            (None, Some(h)) => (h * pw / ph, h),
            (None, None) => natural,
        };
        let (target, offset, path) = if path.is_empty() {
            // A paragraph of its own after (before) ADDR.
            let n = self.text_at(&at).chars().count();
            if after {
                self.split(&at, n)?;
                (para + 1, 0, path)
            } else {
                self.split(&at, 0)?;
                (para, 0, path)
            }
        } else {
            (para, self.text_at(&at).chars().count(), path)
        };
        let alt = props.alt.clone().unwrap_or_default();
        self.core
            .insert_picture_native(sec, target, offset, &path, &img.bytes, hwpunit(w) as u32, hwpunit(h) as u32, img.px.0, img.px.1, img.ext, &alt, None, None)
            .map_err(hwp_err)?;
        let ix2 = self.index();
        let a = ix2.paras.iter().find(|p| matches!(&p.at, At::Body { sec: s, para: q } if *s == sec && *q == target) && path.is_empty()).map(|p| p.addr.clone()).unwrap_or_else(|| ix.paras[i].addr.clone());
        Ok(format!("inserted a picture in {a}"))
    }

    pub fn save(&mut self) -> Result<Vec<u8>> {
        self.writable()?;
        let saved = match self.format {
            Format::Hwpx => rhwp::serializer::serialize_hwpx_with_report(self.doc()),
            Format::Hml => {
                let meta = self.core.hml_metadata().ok_or_else(|| err("this HWPML document cannot be written back (convert it to .hwp or .hwpx)"))?;
                return rhwp::serializer::serialize_hml(self.doc(), meta).map_err(hwp_err);
            }
            Format::Hwp3 => {
                self.warnings.push("an HWP 3 file is written as HWP 5 (as Hangul saves it)".into());
                rhwp::serializer::serialize_hwp_with_report(self.doc())
            }
            Format::Hwp => rhwp::serializer::serialize_hwp_with_report(self.doc()),
        }
        .map_err(hwp_err)?;
        for loss in saved.content_loss().losses() {
            self.warnings.push(format!("not kept: {loss}"));
        }
        Ok(saved.into_bytes())
    }

    /// The document in the other Hangul format (`hwp` or `hwpx`).
    pub fn convert(&self, ext: &str) -> Result<Vec<u8>> {
        let doc = self.doc();
        match ext {
            "hwp" => rhwp::serializer::serialize_hwp(doc),
            "hwpx" => rhwp::serializer::serialize_hwpx(doc),
            _ => return Err(err(format!("a Hangul document converts to .hwp or .hwpx, not .{ext}"))),
        }
        .map_err(hwp_err)
    }
}

fn path_json(path: &[(usize, usize, usize)]) -> String {
    let parts: Vec<String> = path.iter().map(|(c, k, p)| format!("{{\"controlIndex\":{c},\"cellIndex\":{k},\"cellParaIndex\":{p}}}")).collect();
    format!("[{}]", parts.join(","))
}

/// docu's properties as rhwp's character and paragraph format JSON.
fn style_json(p: &Props) -> Result<(Option<String>, Option<String>)> {
    use serde_json::{json, Map, Value};
    let mut c = Map::new();
    if let Some(b) = p.bold {
        c.insert("bold".into(), json!(b));
    }
    if let Some(b) = p.italic {
        c.insert("italic".into(), json!(b));
    }
    if let Some(u) = &p.underline {
        let on = u != "none";
        c.insert("underline".into(), json!(on));
        c.insert("underlineType".into(), json!(if on { "Bottom" } else { "None" }));
    }
    if let Some(b) = p.strike {
        c.insert("strikethrough".into(), json!(b));
    }
    if let Some(sz) = p.size {
        c.insert("fontSize".into(), json!(hwpunit(sz)));
    }
    match &p.color {
        Some(Color::Rgb(h)) => {
            c.insert("textColor".into(), json!(format!("#{h}")));
        }
        Some(_) => {
            c.insert("textColor".into(), json!("#000000"));
        }
        None => {}
    }
    match p.highlight.as_ref().or(p.shade.as_ref()) {
        Some(Color::Rgb(h)) => {
            c.insert("shadeColor".into(), json!(format!("#{h}")));
        }
        Some(_) => {
            c.insert("shadeColor".into(), json!("#FFFFFF"));
        }
        None => {}
    }
    match p.vert {
        Some(Vert::Super) => {
            c.insert("superscript".into(), json!(true));
            c.insert("subscript".into(), json!(false));
        }
        Some(Vert::Sub) => {
            c.insert("subscript".into(), json!(true));
            c.insert("superscript".into(), json!(false));
        }
        Some(Vert::Baseline) => {
            c.insert("subscript".into(), json!(false));
            c.insert("superscript".into(), json!(false));
        }
        None => {}
    }
    if let Some(f) = p.font.as_ref().or(p.font_ea.as_ref()).or(p.font_latin.as_ref()) {
        c.insert("fontName".into(), json!(f));
    }
    let mut q = Map::new();
    if let Some(a) = &p.align {
        let v = match a.as_str() {
            "left" | "start" => "left",
            "right" | "end" => "right",
            "center" | "centre" => "center",
            "justify" | "both" => "justify",
            "distribute" => "distribute",
            other => return Err(err(format!("align={other}: left, center, right, justify or distribute"))),
        };
        q.insert("alignment".into(), json!(v));
    }
    // Hangul's paragraph margins are stored at twice their size in HWPUNIT.
    if let Some(v) = p.indent_left {
        q.insert("marginLeft".into(), json!(hwpunit(v) * 2));
    }
    if let Some(v) = p.indent_right {
        q.insert("marginRight".into(), json!(hwpunit(v) * 2));
    }
    if let Some(v) = p.indent_first {
        q.insert("indent".into(), json!(hwpunit(v) * 2));
    }
    if let Some(v) = p.indent_hanging {
        q.insert("indent".into(), json!(-hwpunit(v) * 2));
    }
    if let Some(v) = p.space_before {
        q.insert("spacingBefore".into(), json!(hwpunit(v) * 2));
    }
    if let Some(v) = p.space_after {
        q.insert("spacingAfter".into(), json!(hwpunit(v) * 2));
    }
    match &p.line {
        Some(LineSpacing::Multiple(m)) => {
            q.insert("lineSpacingType".into(), json!("Percent"));
            q.insert("lineSpacing".into(), json!((m * 100.0).round() as i32));
        }
        Some(LineSpacing::Exact(pt)) => {
            q.insert("lineSpacingType".into(), json!("Fixed"));
            q.insert("lineSpacing".into(), json!(hwpunit(*pt)));
        }
        Some(LineSpacing::AtLeast(pt)) => {
            q.insert("lineSpacingType".into(), json!("Minimum"));
            q.insert("lineSpacing".into(), json!(hwpunit(*pt)));
        }
        None => {}
    }
    if let Some(b) = p.keep_next {
        q.insert("keepWithNext".into(), json!(b));
    }
    if let Some(b) = p.keep_lines {
        q.insert("keepLines".into(), json!(b));
    }
    if let Some(b) = p.page_break_before {
        q.insert("pageBreakBefore".into(), json!(b));
    }
    let s = |m: Map<String, Value>| if m.is_empty() { None } else { Some(Value::Object(m).to_string()) };
    Ok((s(c), s(q)))
}

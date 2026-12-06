//! OpenDocument text (.odt, .ott, .fodt), edited in part. Addresses as Word's: the body's
//! paragraphs in document order (`p1`…; those in table cells, list items, sections and text boxes
//! included), tables `t1.r2.c3`, and stories: headers and footers of the page styles (`hdr1`,
//! `ftr1`), footnotes and endnotes (`fn1`, `en1`), comments (`cmt1`).

use crate::model::{Item, Match, Outline, RunInfo};
use crate::odf::{self, Part, Pkg};
use crate::props::Props;
use crate::text::{self, Finder};
use crate::xml::{Element, Node, Text, DC, DRAW, FO, OFFICE, STYLE, TABLE, TEXT};
use crate::{err, Result};

mod to_docx;

pub struct Odt {
    pub pkg: Pkg,
    pub kind: &'static str,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug)]
struct P {
    addr: String,
    part: Part,
    /// From the part's root to the `text:p`/`text:h`.
    path: Vec<usize>,
    place: Option<String>,
    depth: usize,
    /// Nesting of lists (0: not in a list).
    list: usize,
}

#[derive(Clone, Debug)]
struct T {
    addr: String,
    part: Part,
    path: Vec<usize>,
    rows: usize,
    cols: usize,
    /// (row, col, index of the cell's first paragraph in the index, count of its paragraphs)
    cells: Vec<(usize, usize, usize, usize)>,
}

#[derive(Default)]
struct Index {
    paras: Vec<P>,
    tables: Vec<T>,
    stories: Vec<(String, String)>,
}

enum Target {
    Paras { list: Vec<usize>, range: Option<(usize, usize)> },
    Table(usize),
    Row(usize, usize),
    Cell(usize, usize, usize),
}

/// Story numbering while walking.
#[derive(Default)]
struct Counters {
    hdr: usize,
    ftr: usize,
    fn_: usize,
    en: usize,
    cmt: usize,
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

pub fn is_para(e: &Element) -> bool {
    e.is(TEXT, "p") || e.is(TEXT, "h")
}

impl Odt {
    pub fn open(pkg: Pkg) -> Result<Odt> {
        let kind = if pkg.flat() { "fodt" } else if pkg.mimetype.ends_with("-template") { "ott" } else { "odt" };
        if pkg.content.root.path(OFFICE, &["body", "text"]).is_none() {
            return Err(err("an OpenDocument text without office:text"));
        }
        Ok(Odt { pkg, kind, warnings: Vec::new() })
    }

    fn body_path(&self) -> Vec<usize> {
        let root = &self.pkg.content.root;
        let b = odf::child_index(root, OFFICE, "body").unwrap();
        let t = odf::child_index(root.children[b].as_element().unwrap(), OFFICE, "text").unwrap();
        vec![b, t]
    }

    // ── the index ────────────────────────────────────────────────────────────────────────────

    fn index(&self) -> Index {
        let mut ix = Index::default();
        let mut c = Counters::default();
        // Headers and footers first in `stories`' order? No: the body, then stories as met.
        let body = self.body_path();
        let mut n = 0usize;
        let body_el = self.pkg.at(Part::Content, &body).unwrap();
        self.blocks(&mut ix, &mut c, Part::Content, body_el, &body, "", &mut n, 0, None, 0);
        // Page styles' headers and footers.
        let sp = self.pkg.styles_part();
        let root = self.pkg.root(sp);
        if let Some(mi) = odf::child_index(root, OFFICE, "master-styles") {
            let ms = root.children[mi].as_element().unwrap();
            for (pi, page) in ms.children.iter().enumerate() {
                let Some(page) = page.as_element().filter(|e| e.is(STYLE, "master-page")) else { continue };
                let pname = page.attr_ns(STYLE, "display-name").or(page.attr_ns(STYLE, "name")).map(odf::unescape_name).unwrap_or_default();
                for (hi, h) in page.children.iter().enumerate() {
                    let Some(h) = h.as_element().filter(|e| e.ns() == STYLE) else { continue };
                    let (pre, label) = match h.local() {
                        "header" => ("hdr", "header"),
                        "header-left" => ("hdr", "header, left pages"),
                        "header-first" => ("hdr", "header, first page"),
                        "footer" => ("ftr", "footer"),
                        "footer-left" => ("ftr", "footer, left pages"),
                        "footer-first" => ("ftr", "footer, first page"),
                        _ => continue,
                    };
                    if h.attr_ns(STYLE, "display") == Some("false") {
                        continue;
                    }
                    let k = if pre == "hdr" {
                        c.hdr += 1;
                        c.hdr
                    } else {
                        c.ftr += 1;
                        c.ftr
                    };
                    let id = format!("{pre}{k}");
                    ix.stories.push((id.clone(), format!("{label} ({pname})")));
                    let path = vec![mi, pi, hi];
                    let mut sn = 0;
                    self.blocks(&mut ix, &mut c, sp, h, &path, &format!("{id}."), &mut sn, 1, None, 0);
                }
            }
        }
        ix
    }

    /// Block content (paragraphs, lists, tables, sections) of a container.
    #[allow(clippy::too_many_arguments)]
    fn blocks(&self, ix: &mut Index, c: &mut Counters, part: Part, el: &Element, path: &[usize], pre: &str, n: &mut usize, depth: usize, place: Option<&str>, list: usize) {
        for (i, node) in el.children.iter().enumerate() {
            let Node::Element(e) = node else { continue };
            let mut p = path.to_vec();
            p.push(i);
            if is_para(e) {
                *n += 1;
                ix.paras.push(P { addr: format!("{pre}p{n}"), part, path: p.clone(), place: place.map(str::to_string), depth, list });
                self.inline_objects(ix, c, part, e, &p, pre, n, depth);
            } else if e.is(TEXT, "list") {
                for (j, item) in e.children.iter().enumerate() {
                    let Some(item) = item.as_element().filter(|x| x.is(TEXT, "list-item") || x.is(TEXT, "list-header")) else { continue };
                    let mut q = p.clone();
                    q.push(j);
                    self.blocks(ix, c, part, item, &q, pre, n, depth, place, list + 1);
                }
            } else if e.is(TABLE, "table") {
                let ti = ix.tables.iter().filter(|t| t.addr.starts_with(pre) && t.addr[pre.len()..].starts_with('t')).count();
                let taddr = format!("{pre}t{}", ti + 1);
                let rows = odf::grid(e);
                let cols = rows.iter().map(|r| r.cells.iter().map(|c| c.col + c.count).max().unwrap_or(0)).max().unwrap_or(0) as usize;
                let nrows = rows.last().map(|r| (r.row + r.count) as usize).unwrap_or(0);
                let tidx = ix.tables.len();
                ix.tables.push(T { addr: taddr.clone(), part, path: p.clone(), rows: nrows, cols, cells: Vec::new() });
                for r in &rows {
                    let rowel = odf::at(e, &r.path).unwrap();
                    for cell in &r.cells {
                        if cell.covered {
                            continue;
                        }
                        let cel = odf::at(rowel, &cell.path).unwrap();
                        let mut cp = p.clone();
                        cp.extend(&r.path);
                        cp.extend(&cell.path);
                        let start = ix.paras.len();
                        let pl = format!("{taddr}.r{}.c{}", r.row + 1, cell.col + 1);
                        self.blocks(ix, c, part, cel, &cp, pre, n, depth + 1, Some(&pl), list);
                        let count = ix.paras[start..].iter().filter(|q| q.place.as_deref() == Some(pl.as_str())).count();
                        ix.tables[tidx].cells.push((r.row as usize, cell.col as usize, start, count));
                    }
                }
            } else if (e.is(TEXT, "section") || e.is(TEXT, "index-body") || e.local().ends_with("-index") || e.is(TEXT, "table-of-content") || e.is(TEXT, "soft-page-break")) && e.ns() == TEXT {
                self.blocks(ix, c, part, e, &p, pre, n, depth, place, list);
            } else if e.ns() == DRAW {
                self.drawing(ix, c, part, e, &p, pre, n, depth);
            }
        }
    }

    /// Text boxes, notes and comments inside a paragraph.
    #[allow(clippy::too_many_arguments)]
    fn inline_objects(&self, ix: &mut Index, c: &mut Counters, part: Part, para: &Element, path: &[usize], pre: &str, n: &mut usize, depth: usize) {
        for (i, node) in para.children.iter().enumerate() {
            let Node::Element(e) = node else { continue };
            let mut p = path.to_vec();
            p.push(i);
            if e.ns() == TEXT && matches!(e.local(), "span" | "a" | "meta" | "ruby" | "ruby-base") {
                self.inline_objects(ix, c, part, e, &p, pre, n, depth);
            } else if e.ns() == DRAW {
                self.drawing(ix, c, part, e, &p, pre, n, depth);
            } else if e.is(TEXT, "note") {
                let endnote = e.attr_ns(TEXT, "note-class") == Some("endnote");
                let k = if endnote {
                    c.en += 1;
                    c.en
                } else {
                    c.fn_ += 1;
                    c.fn_
                };
                let id = format!("{}{k}", if endnote { "en" } else { "fn" });
                let cite = e.child(TEXT, "note-citation").map(|x| x.text()).unwrap_or_default();
                ix.stories.push((id.clone(), format!("{} {cite}", if endnote { "endnote" } else { "footnote" })));
                if let Some(bi) = odf::child_index(e, TEXT, "note-body") {
                    let mut bp = p.clone();
                    bp.push(bi);
                    let mut sn = 0;
                    self.blocks(ix, c, part, e.children[bi].as_element().unwrap(), &bp, &format!("{id}."), &mut sn, 1, None, 0);
                }
            } else if e.is(OFFICE, "annotation") {
                c.cmt += 1;
                let id = format!("cmt{}", c.cmt);
                let who = e.child(DC, "creator").map(|x| x.text()).unwrap_or_default();
                ix.stories.push((id.clone(), if who.is_empty() { "comment".into() } else { format!("comment by {who}") }));
                let mut sn = 0;
                self.blocks(ix, c, part, e, &p, &format!("{id}."), &mut sn, 1, None, 0);
            }
        }
    }

    /// The paragraphs of a frame's text box, or a shape's own text.
    #[allow(clippy::too_many_arguments)]
    fn drawing(&self, ix: &mut Index, c: &mut Counters, part: Part, e: &Element, path: &[usize], pre: &str, n: &mut usize, depth: usize) {
        if e.is(DRAW, "frame") {
            if let Some(ti) = odf::child_index(e, DRAW, "text-box") {
                let mut p = path.to_vec();
                p.push(ti);
                self.blocks(ix, c, part, e.children[ti].as_element().unwrap(), &p, pre, n, depth + 1, Some("text box"), 0);
            }
        } else if e.is(DRAW, "g") {
            for (i, node) in e.children.iter().enumerate() {
                if let Node::Element(x) = node {
                    if x.ns() == DRAW {
                        let mut p = path.to_vec();
                        p.push(i);
                        self.drawing(ix, c, part, x, &p, pre, n, depth);
                    }
                }
            }
        } else if e.elements().any(|x| is_para(x) || x.is(TEXT, "list")) {
            self.blocks(ix, c, part, e, path, pre, n, depth + 1, Some("text box"), 0);
        }
    }

    fn el(&self, p: &P) -> &Element {
        self.pkg.at(p.part, &p.path).expect("indexed paragraph")
    }

    // ── addresses ────────────────────────────────────────────────────────────────────────────

    fn resolve(&self, ix: &Index, addr: &str) -> Result<Target> {
        let a = addr.trim();
        let body_list = || ix.paras.iter().enumerate().filter(|(_, p)| !p.addr.contains('.')).map(|(i, _)| i).collect::<Vec<_>>();
        if a.is_empty() || a == "body" {
            return Ok(Target::Paras { list: body_list(), range: None });
        }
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
        // A story, or something in one: hdr1, hdr1.p2, hdr1.t1.r1.c1.
        let (pre, rest) = match ix.stories.iter().find(|(id, _)| base == id || base.starts_with(&format!("{id}."))) {
            Some((id, _)) => {
                if base == id {
                    let list: Vec<usize> = ix.paras.iter().enumerate().filter(|(_, p)| p.addr.starts_with(&format!("{id}."))).map(|(i, _)| i).collect();
                    return Ok(Target::Paras { list, range });
                }
                (format!("{id}."), &base[id.len() + 1..])
            }
            None => {
                for (sp, what) in [("hdr", "headers"), ("ftr", "footers"), ("fn", "footnotes"), ("en", "endnotes"), ("cmt", "comments")] {
                    if let Some(r) = base.strip_prefix(sp) {
                        if r.split('.').next().map(|d| !d.is_empty() && d.chars().all(|c| c.is_ascii_digit())).unwrap_or(false) {
                            let k = ix.stories.iter().filter(|(id, _)| id.starts_with(sp) && id[sp.len()..].chars().all(|c| c.is_ascii_digit())).count();
                            return Err(err(format!("no {base}: the document has {k} {what}")));
                        }
                    }
                }
                (String::new(), base)
            }
        };
        if let Some(t) = rest.strip_prefix('t') {
            let mut parts = t.split('.');
            if let Ok(tn) = parts.next().unwrap_or("").parse::<usize>() {
                let taddr = format!("{pre}t{tn}");
                let ti = ix.tables.iter().position(|x| x.addr == taddr).ok_or_else(|| err(format!("no table {taddr}")))?;
                let t = &ix.tables[ti];
                let num = |s: &str, k: char| s.strip_prefix(k).and_then(|n| n.parse::<usize>().ok()).filter(|&n| n >= 1).ok_or_else(|| err(format!("bad address {addr:?} (t1.r2.c3.p1)")));
                let Some(r) = parts.next() else { return Ok(Target::Table(ti)) };
                let r = num(r, 'r')? - 1;
                if r >= t.rows {
                    return Err(err(format!("{taddr} has {} rows", t.rows)));
                }
                let Some(c) = parts.next() else { return Ok(Target::Row(ti, r)) };
                let c = num(c, 'c')? - 1;
                if c >= t.cols {
                    return Err(err(format!("{taddr} has {} columns", t.cols)));
                }
                if let Some(pp) = parts.next() {
                    let k = num(pp, 'p')? - 1;
                    let cell = t.cells.iter().find(|x| x.0 == r && x.1 == c).ok_or_else(|| err(format!("no cell {base} (merged into another?)")))?;
                    let list: Vec<usize> = (cell.2..ix.paras.len()).filter(|&i| ix.paras[i].place.as_deref() == Some(&format!("{taddr}.r{}.c{}", r + 1, c + 1))).collect();
                    let i = *list.get(k).ok_or_else(|| err(format!("the cell has {} paragraphs", list.len())))?;
                    return Ok(Target::Paras { list: vec![i], range });
                }
                return Ok(Target::Cell(ti, r, c));
            }
        }
        if let Some(rest) = rest.strip_prefix('p') {
            let (x, y) = match rest.split_once('-') {
                Some((x, y)) => (x.parse::<usize>(), y.parse::<usize>()),
                None => (rest.parse::<usize>(), rest.parse::<usize>()),
            };
            if let (Ok(x), Ok(y)) = (x, y) {
                let list: Vec<usize> = if pre.is_empty() { body_list() } else { ix.paras.iter().enumerate().filter(|(_, p)| p.addr.starts_with(&pre)).map(|(i, _)| i).collect() };
                if x == 0 || y < x || y > list.len() {
                    return Err(err(format!("no {base} ({} has {} paragraphs)", if pre.is_empty() { "the body".to_string() } else { pre.trim_end_matches('.').to_string() }, list.len())));
                }
                if range.is_some() && x != y {
                    return Err(err("a character range goes on one paragraph"));
                }
                return Ok(Target::Paras { list: list[x - 1..y].to_vec(), range });
            }
        }
        Err(err(format!("bad address {addr:?} (p3, p3-7, p3[2:9], t1.r2.c3, hdr1.p1, fn1.p1, cmt1, body)")))
    }

    /// The paragraphs a scope (`--in`) names; every paragraph but comments' without one.
    fn scope(&self, ix: &Index, scope: Option<&str>) -> Result<(Vec<usize>, Option<(usize, usize)>)> {
        match scope {
            None => Ok((ix.paras.iter().enumerate().filter(|(_, p)| !p.addr.starts_with("cmt")).map(|(i, _)| i).collect(), None)),
            Some(s) => match self.resolve(ix, s)? {
                Target::Paras { list, range } => Ok((list, range)),
                Target::Table(ti) => {
                    let pre = format!("{}.", ix.tables[ti].addr);
                    Ok((ix.paras.iter().enumerate().filter(|(_, p)| p.place.as_deref().map(|x| x.starts_with(&pre)).unwrap_or(false)).map(|(i, _)| i).collect(), None))
                }
                Target::Row(ti, r) => {
                    let pre = format!("{}.r{}.", ix.tables[ti].addr, r + 1);
                    Ok((ix.paras.iter().enumerate().filter(|(_, p)| p.place.as_deref().map(|x| x.starts_with(&pre)).unwrap_or(false)).map(|(i, _)| i).collect(), None))
                }
                Target::Cell(ti, r, c) => {
                    let pl = format!("{}.r{}.c{}", ix.tables[ti].addr, r + 1, c + 1);
                    Ok((ix.paras.iter().enumerate().filter(|(_, p)| p.place.as_deref() == Some(pl.as_str())).map(|(i, _)| i).collect(), None))
                }
            },
        }
    }

    // ── reading ──────────────────────────────────────────────────────────────────────────────

    pub fn outline(&self, runs: bool, filter: &[String]) -> Result<Outline> {
        let ix = self.index();
        let mut items = Vec::new();
        let mut announced = vec![false; ix.tables.len()];
        let mut stories_done: Vec<String> = Vec::new();
        for p in ix.paras.iter() {
            if let Some((story, _)) = p.addr.split_once('.') {
                if !stories_done.iter().any(|s| s == story) {
                    let label = ix.stories.iter().find(|(id, _)| id == story).map(|(_, l)| l.clone()).unwrap_or_default();
                    items.push(Item { addr: story.to_string(), kind: "story".into(), text: label, ..Default::default() });
                    stories_done.push(story.to_string());
                }
            }
            if let Some(pl) = &p.place {
                if let Some(taddr) = pl.rsplit_once(".r").map(|(t, _)| t) {
                    if let Some(ti) = ix.tables.iter().position(|t| t.addr == taddr) {
                        if !announced[ti] {
                            announced[ti] = true;
                            let t = &ix.tables[ti];
                            items.push(Item { addr: t.addr.clone(), kind: "table".into(), text: format!("{} rows x {} columns", t.rows, t.cols), depth: p.depth.saturating_sub(1), ..Default::default() });
                        }
                    }
                }
            }
            let el = self.el(p);
            let mut it = Item { addr: p.addr.clone(), kind: "p".into(), text: odf::display_of(el), depth: p.depth, place: p.place.clone(), ..Default::default() };
            if let Some(st) = el.attr_ns(TEXT, "style-name") {
                let name = odf::display_name(&self.pkg, p.part, "paragraph", st);
                if !matches!(name.as_str(), "Standard" | "Default Paragraph Style" | "Default" | "Normal") {
                    it.style = Some(name);
                }
            }
            if el.is(TEXT, "h") {
                it.extra.push(("level".into(), el.attr_ns(TEXT, "outline-level").unwrap_or("1").to_string()));
            }
            if p.list > 0 {
                it.extra.push(("list".into(), p.list.to_string()));
            }
            if runs {
                it.runs = odf::runs(el)
                    .into_iter()
                    .map(|(a, b, st)| {
                        let segs = odf::segments(el);
                        let text: String = segs.iter().filter(|s| s.start >= a && s.end() <= b).map(|s| s.display.as_deref().unwrap_or(&s.text)).collect();
                        RunInfo { text, props: odf::text_style_summary(&self.pkg, p.part, "text", st.as_deref()), start: a, index: 0 }
                    })
                    .collect();
            }
            items.push(it);
        }
        Ok(crate::doc::filter_outline(Outline { items }, filter))
    }

    pub fn plain(&self) -> String {
        let mut s = String::new();
        if let Ok(o) = self.outline(false, &[]) {
            o.plain(&mut s);
        }
        s
    }

    pub fn find(&self, f: &Finder, scope: Option<&str>) -> Result<Vec<Match>> {
        let ix = self.index();
        let (list, range) = self.scope(&ix, scope)?;
        let mut out = Vec::new();
        for i in list {
            let t = odf::text_of(self.el(&ix.paras[i]));
            for (a, b, _) in f.find(&t, None) {
                if let Some((x, y)) = range {
                    if a < x || b > y {
                        continue;
                    }
                }
                out.push(Match { addr: ix.paras[i].addr.clone(), start: a, end: b, text: t.chars().skip(a).take(b - a).collect(), context: context(&t, a, b) });
            }
        }
        Ok(out)
    }

    // ── editing ──────────────────────────────────────────────────────────────────────────────

    fn para_mut(&mut self, p: &P) -> &mut Element {
        self.pkg.at_mut(p.part, &p.path).expect("indexed paragraph")
    }

    pub fn replace(&mut self, f: &Finder, with: &str, scope: Option<&str>, nth: Option<usize>) -> Result<Vec<String>> {
        let ix = self.index();
        let (list, range) = self.scope(&ix, scope)?;
        let mut done = Vec::new();
        let mut count = 0;
        for i in list {
            let p = &ix.paras[i];
            let t = odf::text_of(self.el(p));
            let mut chosen = Vec::new();
            for (a, b, rep) in f.find(&t, Some(with)) {
                if let Some((x, y)) = range {
                    if a < x || b > y {
                        continue;
                    }
                }
                count += 1;
                if nth.map(|k| k == count).unwrap_or(true) {
                    chosen.push((a, b, rep));
                }
            }
            for (a, b, rep) in chosen.into_iter().rev() {
                odf::replace_range(self.para_mut(p), a, b, &rep);
                done.push(p.addr.clone());
            }
        }
        Ok(done)
    }

    pub fn set_text(&mut self, addr: &str, value: &str) -> Result<String> {
        let ix = self.index();
        let value = text::unescape(value);
        match self.resolve(&ix, addr)? {
            Target::Paras { list, range } => {
                if list.len() != 1 {
                    return Err(err("set takes one paragraph (or a cell); for several use replace or batch"));
                }
                let p = ix.paras[list[0]].clone();
                let n = odf::text_of(self.el(&p)).chars().count();
                if let Some((a, b)) = range {
                    odf::replace_range(self.para_mut(&p), a.min(n), b.min(n), &value);
                    return Ok(addr.to_string());
                }
                let paras: Vec<&str> = value.split("\n\n").collect();
                odf::replace_range(self.para_mut(&p), 0, n, paras[0]);
                self.add_after(&p, &paras[1..])?;
                Ok(p.addr)
            }
            Target::Cell(ti, r, c) => {
                self.set_cell(&ix, ti, r, c, &value)?;
                Ok(addr.to_string())
            }
            Target::Row(ti, r) => {
                for (k, v) in value.split('|').enumerate() {
                    let ix2 = self.index();
                    if k < ix2.tables[ti].cols {
                        self.set_cell(&ix2, ti, r, k, v.trim())?;
                    }
                }
                Ok(addr.to_string())
            }
            Target::Table(ti) => {
                for (r, row) in value.split(';').enumerate() {
                    for (k, v) in row.split('|').enumerate() {
                        let ix2 = self.index();
                        if r < ix2.tables[ti].rows && k < ix2.tables[ti].cols {
                            self.set_cell(&ix2, ti, r, k, v.trim())?;
                        }
                    }
                }
                Ok(addr.to_string())
            }
        }
    }

    /// A cell's text: one paragraph per line (the first paragraph's look for all).
    fn set_cell(&mut self, ix: &Index, ti: usize, r: usize, c: usize, value: &str) -> Result<()> {
        let t = ix.tables[ti].clone();
        // Make the cell an element of its own when it is one of a repeat.
        let cell_path = {
            let table = self.pkg.at_mut(t.part, &t.path).unwrap();
            odf::materialize(table, r as u32, c as u32).ok_or_else(|| err(format!("{}.r{}.c{} is covered by a merged cell", t.addr, r + 1, c + 1)))?
        };
        let mut full = t.path.clone();
        full.extend(&cell_path);
        let cell = self.pkg.at_mut(t.part, &full).unwrap();
        let lines = text::lines_of(value);
        set_paragraphs(cell, &lines);
        Ok(())
    }

    /// New paragraphs after `p`, made like it (in a list: new items like its item).
    fn add_after(&mut self, p: &P, texts: &[&str]) -> Result<Vec<Vec<usize>>> {
        let mut made = Vec::new();
        let mut cur = p.path.clone();
        for t in texts {
            let (idx, parent) = cur.split_last().unwrap();
            let parent = parent.to_vec();
            let host = self.pkg.at_mut(p.part, &parent).unwrap();
            let in_item = host.is(TEXT, "list-item") || host.is(TEXT, "list-header");
            let mut np = blank_like(host.children[*idx].as_element().unwrap());
            odf::replace_range(&mut np, 0, 0, t);
            if in_item && host.elements().filter(|e| is_para(e)).count() == 1 {
                // A new list item after this one.
                let (iidx, list_path) = parent.split_last().unwrap();
                let list = self.pkg.at_mut(p.part, list_path).unwrap();
                let mut item = list.children[*iidx].as_element().unwrap().clone();
                item.children = vec![Node::Element(np)];
                item.remove_attr(TEXT, "start-value");
                list.children.insert(iidx + 1, Node::Element(item));
                let mut q = list_path.to_vec();
                q.push(iidx + 1);
                q.push(0);
                cur = q.clone();
                made.push(q);
            } else {
                host.children.insert(idx + 1, Node::Element(np));
                let mut q = parent.clone();
                q.push(idx + 1);
                cur = q.clone();
                made.push(q);
            }
        }
        Ok(made)
    }

    pub fn insert(&mut self, addr: &str, after: bool, value: &str, props: Option<&Props>) -> Result<Vec<String>> {
        let ix = self.index();
        let value = text::unescape(value);
        match self.resolve(&ix, addr)? {
            Target::Paras { list, range: None } => {
                let i = if after { *list.last().unwrap() } else { list[0] };
                let p = ix.paras[i].clone();
                let lines = text::lines_of(&value);
                let count = if after {
                    self.add_after(&p, &lines)?.len()
                } else {
                    // Before: a copy of p goes before it, with the first line; the rest follow it.
                    let (idx, parent) = p.path.split_last().unwrap();
                    let host = self.pkg.at_mut(p.part, parent).unwrap();
                    let mut np = blank_like(host.children[*idx].as_element().unwrap());
                    odf::replace_range(&mut np, 0, 0, lines[0]);
                    let in_item = (host.is(TEXT, "list-item") || host.is(TEXT, "list-header")) && host.elements().filter(|e| is_para(e)).count() == 1;
                    if in_item {
                        let (iidx, list_path) = parent.split_last().unwrap();
                        let lp = list_path.to_vec();
                        let list = self.pkg.at_mut(p.part, &lp).unwrap();
                        let mut item = list.children[*iidx].as_element().unwrap().clone();
                        item.children = vec![Node::Element(np)];
                        list.children.insert(*iidx, Node::Element(item));
                        let mut first = lp.clone();
                        first.extend([*iidx, 0]);
                        let fp = P { path: first, ..p.clone() };
                        1 + self.add_after(&fp, &lines[1..])?.len()
                    } else {
                        host.children.insert(*idx, Node::Element(np));
                        let fp = P { path: p.path.clone(), ..p.clone() };
                        1 + self.add_after(&fp, &lines[1..])?.len()
                    }
                };
                let ix2 = self.index();
                let first = if after { i + 1 } else { i };
                // Paragraphs inside the inserted ones (none: they are plain) follow in order.
                let addrs: Vec<String> = ix2.paras.iter().skip(first).filter(|q| q.part == p.part).take(count).map(|q| q.addr.clone()).collect();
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
                let rows: Vec<&str> = value.split(';').collect();
                let mut addrs = Vec::new();
                for (k, rowtext) in rows.iter().enumerate() {
                    let at_row = if after { r + k } else { r + k };
                    let table = self.pkg.at_mut(t.part, &t.path).unwrap();
                    // The row as an element of its own, then a copy of it with empty cells.
                    let cpath = odf::materialize(table, at_row as u32, 0).unwrap_or_default();
                    let rpath = &cpath[..cpath.len().saturating_sub(1)];
                    let (ridx, rparent) = rpath.split_last().ok_or_else(|| err("no such row"))?;
                    let host = odf::at_mut(table, rparent).unwrap();
                    let mut row = host.children[*ridx].as_element().unwrap().clone();
                    for cell in row.elements_mut() {
                        if cell.is(TABLE, "covered-table-cell") {
                            cell.children.clear();
                            continue;
                        }
                        cell.remove_attr(TABLE, "number-rows-spanned");
                        let first = cell.elements().find(|e| is_para(e)).cloned();
                        cell.children = match first {
                            Some(p) => vec![Node::Element(blank_like(&p))],
                            None => vec![Node::Element(Element::new("text:p", TEXT))],
                        };
                    }
                    // Covered cells of a vertical merge in the copied row become plain cells.
                    for cell in row.elements_mut() {
                        if cell.is(TABLE, "covered-table-cell") {
                            let mut c2 = Element::new("table:table-cell", TABLE);
                            c2.push(Element::new("text:p", TEXT));
                            *cell = c2;
                        }
                    }
                    let at = if after { ridx + 1 } else { *ridx };
                    host.children.insert(at, Node::Element(row));
                    let new_r = if after { at_row + 1 } else { at_row };
                    let a = format!("{}.r{}", t.addr, new_r + 1);
                    if !rowtext.trim().is_empty() {
                        self.set_text(&a, rowtext)?;
                    }
                    addrs.push(a);
                }
                Ok(addrs)
            }
            _ => Err(err("insert takes a paragraph (p3) or a table row (t1.r2)")),
        }
    }

    pub fn delete(&mut self, addr: &str) -> Result<String> {
        let ix = self.index();
        match self.resolve(&ix, addr)? {
            Target::Paras { list, range: Some((a, b)) } => {
                let p = ix.paras[list[0]].clone();
                let n = odf::text_of(self.el(&p)).chars().count();
                odf::replace_range(self.para_mut(&p), a.min(n), b.min(n), "");
                Ok(format!("deleted {addr}"))
            }
            Target::Paras { list, range: None } => {
                for &i in list.iter().rev() {
                    let p = ix.paras[i].clone();
                    let (idx, parent) = p.path.split_last().unwrap();
                    let host = self.pkg.at_mut(p.part, parent).unwrap();
                    let siblings = host.elements().filter(|e| is_para(e) || e.is(TEXT, "list") || e.is(TABLE, "table")).count();
                    let in_item = host.is(TEXT, "list-item") || host.is(TEXT, "list-header");
                    if in_item && siblings == 1 {
                        // The whole item goes (and the list, when it was its only item).
                        let (iidx, lp) = parent.split_last().unwrap();
                        let list_el = self.pkg.at_mut(p.part, lp).unwrap();
                        list_el.children.remove(*iidx);
                        if !list_el.elements().any(|e| e.is(TEXT, "list-item") || e.is(TEXT, "list-header")) {
                            let (lidx, lparent) = lp.split_last().unwrap();
                            self.pkg.at_mut(p.part, lparent).unwrap().children.remove(*lidx);
                        }
                    } else if siblings <= 1 {
                        // A cell, a note or a header keeps one paragraph: emptied.
                        let n = odf::text_of(self.el(&p)).chars().count();
                        odf::replace_range(self.para_mut(&p), 0, n, "");
                    } else {
                        host.children.remove(*idx);
                    }
                }
                Ok(format!("deleted {addr}"))
            }
            Target::Table(ti) => {
                let t = &ix.tables[ti];
                let (idx, parent) = t.path.split_last().unwrap();
                self.pkg.at_mut(t.part, parent).unwrap().children.remove(*idx);
                Ok(format!("deleted table {addr}"))
            }
            Target::Row(ti, r) => {
                let t = ix.tables[ti].clone();
                if t.rows <= 1 {
                    return Err(err("a table keeps one row (delete the table instead)"));
                }
                let table = self.pkg.at_mut(t.part, &t.path).unwrap();
                let cpath = odf::materialize(table, r as u32, 0).unwrap_or_default();
                let rpath = &cpath[..cpath.len().saturating_sub(1)];
                let (ridx, rparent) = rpath.split_last().ok_or_else(|| err("no such row"))?;
                odf::at_mut(table, rparent).unwrap().children.remove(*ridx);
                Ok(format!("deleted row {addr}"))
            }
            Target::Cell(ti, r, c) => {
                self.set_cell(&ix, ti, r, c, "")?;
                Ok(format!("cleared {addr}"))
            }
        }
    }

    pub fn style(&mut self, addr: &str, props: &Props, matching: Option<(&Finder, Option<usize>)>) -> Result<Vec<String>> {
        props.only(
            &[
                "bold", "italic", "underline", "strike", "dstrike", "size", "color", "highlight", "bg", "super", "sub", "baseline", "font", "font.latin", "font.ea", "font.cs", "caps",
                "smallcaps", "hidden", "spacing", "lang", "align", "style", "indent", "indent.right", "indent.first", "indent.hanging", "before", "after", "line", "keepnext", "keeplines",
                "pagebreak",
            ],
            "OpenDocument text",
        )?;
        let (tprops, fonts) = odf::text_props(props)?;
        let pprops = odf::para_props(props)?;
        odf::ensure_style_containers(&mut self.pkg);
        let ix = self.index();
        let (list, range) = self.scope(&ix, Some(addr))?;
        let mut done = Vec::new();
        let mut count = 0;
        for i in list {
            let p = ix.paras[i].clone();
            let t = odf::text_of(self.el(&p));
            let n = t.chars().count();
            let mut spans = Vec::new();
            match matching {
                Some((f, nth)) => {
                    for (a, b, _) in f.find(&t, None) {
                        count += 1;
                        if nth.map(|k| k == count).unwrap_or(true) {
                            spans.push((a, b));
                        }
                    }
                    if spans.is_empty() {
                        continue;
                    }
                }
                None => spans.push(range.map(|(a, b)| (a.min(n), b.min(n))).unwrap_or((0, n))),
            }
            if !tprops.is_empty() {
                odf::declare_fonts(self.pkg.root_mut(p.part), &fonts);
                for &(a, b) in spans.iter().rev() {
                    let part = p.part;
                    let tp = tprops.clone();
                    let mut para = self.para_mut(&p).clone();
                    {
                        let pkg = &mut self.pkg;
                        let mut styler = |old: Option<&str>| odf::derive_style(pkg, part, "text", "T", old, "text-properties", &tp, &[]);
                        odf::style_range(&mut para, a, b, &mut styler);
                    }
                    *self.para_mut(&p) = para;
                }
            }
            if let Some(name) = &props.para_style {
                let st = odf::named_style(&self.pkg, "paragraph", name).ok_or_else(|| err(format!("no paragraph style {name:?}")))?;
                let level = odf::find_style(&self.pkg, self.pkg.styles_part(), "paragraph", &st).and_then(|s| s.attr_ns(STYLE, "default-outline-level")).map(str::to_string);
                let el = self.para_mut(&p);
                el.set_attr("text:style-name", TEXT, &st);
                // A heading's style makes a heading (text:h with its level), others a paragraph.
                match (&level, el.is(TEXT, "h")) {
                    (Some(l), _) => {
                        rename(el, "text:h", TEXT);
                        el.set_attr("text:outline-level", TEXT, l);
                    }
                    (None, true) => {
                        rename(el, "text:p", TEXT);
                        el.remove_attr(TEXT, "outline-level");
                    }
                    _ => {}
                }
            }
            if !pprops.is_empty() {
                let base = self.el(&p).attr_ns(TEXT, "style-name").map(str::to_string);
                let name = odf::derive_style(&mut self.pkg, p.part, "paragraph", "P", base.as_deref(), "paragraph-properties", &pprops, &[]);
                self.para_mut(&p).set_attr("text:style-name", TEXT, &name);
            }
            done.push(p.addr.clone());
        }
        if done.is_empty() {
            return Err(err("no text matched"));
        }
        Ok(done)
    }

    /// A new table after (before) a paragraph of the body: thin borders, `header` makes the first
    /// row bold.
    pub fn insert_table(&mut self, addr: &str, after: bool, rows: &[Vec<String>], header: bool) -> Result<String> {
        odf::ensure_style_containers(&mut self.pkg);
        let ix = self.index();
        let Target::Paras { list, range: None } = self.resolve(&ix, addr)? else { return Err(err("a new table goes after a paragraph (p3)")) };
        let i = if after { *list.last().unwrap() } else { list[0] };
        let p = ix.paras[i].clone();
        let ncols = rows.iter().map(|r| r.len()).max().unwrap_or(1).max(1);
        let cell_style = odf::derive_style(&mut self.pkg, p.part, "table-cell", "Tc", None, "table-cell-properties", &[("fo:border".into(), FO, "0.5pt solid #000000".into()), ("fo:padding".into(), FO, "0.049in".into())], &[]);
        let tname = {
            let n = ix.tables.len() + 1;
            format!("Table{n}")
        };
        let mut table = Element::new("table:table", TABLE);
        table.set_attr("table:name", TABLE, &tname);
        let mut col = Element::new("table:table-column", TABLE);
        if ncols > 1 {
            col.set_attr("table:number-columns-repeated", TABLE, &ncols.to_string());
        }
        table.push(col);
        let para_style = self.el(&p).attr_ns(TEXT, "style-name").map(str::to_string);
        for row in rows.iter() {
            let mut r = Element::new("table:table-row", TABLE);
            for k in 0..ncols {
                let mut c = Element::new("table:table-cell", TABLE);
                c.set_attr("table:style-name", TABLE, &cell_style);
                c.set_attr("office:value-type", OFFICE, "string");
                let mut tp = Element::new("text:p", TEXT);
                if let Some(s) = &para_style {
                    tp.set_attr("text:style-name", TEXT, s);
                }
                let v = row.get(k).cloned().unwrap_or_default();
                if !v.is_empty() {
                    tp.children.push(Node::Text(Text::new(&v)));
                    odf::settle(&mut tp);
                }
                c.push(tp);
                r.push(c);
            }
            table.push(r);
        }
        // Tables go where paragraphs go: next to p (in its container).
        let (idx, parent) = p.path.split_last().unwrap();
        let host = self.pkg.at_mut(p.part, parent).unwrap();
        host.children.insert(if after { idx + 1 } else { *idx }, Node::Element(table));
        let ix2 = self.index();
        let mut tpath = parent.to_vec();
        tpath.push(if after { idx + 1 } else { *idx });
        let t = ix2.tables.iter().find(|t| t.part == p.part && t.path == tpath).ok_or_else(|| err("the table was not made"))?;
        let taddr = t.addr.clone();
        if header && !rows.is_empty() {
            let mut b = Props::default();
            b.bold = Some(true);
            b.keys.push("bold".into());
            self.style(&format!("{taddr}.r1"), &b, None)?;
        }
        Ok(taddr)
    }

    pub fn save(&mut self) -> Result<Vec<u8>> {
        self.pkg.save()
    }
}

fn rename(e: &mut Element, name: &str, ns: crate::xml::Ns) {
    if e.name() == name {
        return;
    }
    let mut n = Element::new(name, ns);
    for a in e.attrs() {
        n.set_attr(&a.name, a.ns, &a.value);
    }
    n.children = std::mem::take(&mut e.children);
    *e = n;
}

/// An empty paragraph like `p` (its element and attributes, no content, no ids).
pub fn blank_like(p: &Element) -> Element {
    let mut n = Element::new(p.name(), p.ns());
    for a in p.attrs() {
        if a.local() == "id" || (a.ns == TEXT && matches!(a.local(), "restart-numbering" | "start-value")) {
            continue;
        }
        n.set_attr(&a.name, a.ns, &a.value);
    }
    n
}

/// Gives a container (a cell, a text box) these lines as its paragraphs: the first paragraph's
/// look for all; other paragraphs go.
pub fn set_paragraphs(cell: &mut Element, lines: &[&str]) {
    let first = cell.elements().find(|e| is_para(e)).cloned().unwrap_or_else(|| Element::new("text:p", TEXT));
    let pos = cell.children.iter().position(|n| n.as_element().map(is_para).unwrap_or(false));
    let mut new: Vec<Node> = Vec::new();
    for (k, l) in lines.iter().enumerate() {
        let mut p = if k == 0 { first.clone() } else { blank_like(&first) };
        let n = odf::text_of(&p).chars().count();
        if k == 0 {
            odf::replace_range(&mut p, 0, n, l);
        } else {
            odf::replace_range(&mut p, 0, 0, l);
        }
        new.push(Node::Element(p));
    }
    if new.is_empty() {
        let mut p = first.clone();
        let n = odf::text_of(&p).chars().count();
        odf::replace_range(&mut p, 0, n, "");
        new.push(Node::Element(p));
    }
    // Paragraphs and lists go; other children (shapes anchored to the cell) stay.
    cell.children.retain(|n| !n.as_element().map(|e| is_para(e) || e.is(TEXT, "list")).unwrap_or(false));
    let at = pos.unwrap_or(0).min(cell.children.len());
    cell.children.splice(at..at, new);
}

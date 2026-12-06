//! OpenDocument presentations (.odp, .otp, .fodp), edited in part. Addresses as PowerPoint's:
//! slides `s2`, shapes `s2.sh3` (in a group `s2.sh3.sh1`, by name `s2.sh[Title 1]`), their
//! paragraphs `s2.sh3.p1`, table cells `s2.sh3.r1.c2`, the speaker notes `s2.notes`.

use crate::model::{Item, Match, Outline, RunInfo};
use crate::odf::{self, Part, Pkg};
use crate::odt::{blank_like, is_para, set_paragraphs};
use crate::props::Props;
use crate::text::{self, Finder};
use crate::xml::{Element, Node, DRAW, OFFICE, PRESENTATION, SVG, TABLE, TEXT};
use crate::{err, Result};

mod to_pptx;

pub struct Odp {
    pub pkg: Pkg,
    pub kind: &'static str,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug)]
struct Shape {
    addr: String,
    /// From the content root to the shape element.
    path: Vec<usize>,
    depth: usize,
}

#[derive(Clone, Debug)]
struct P {
    addr: String,
    path: Vec<usize>,
    depth: usize,
    level: usize,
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

/// A drawing element that is a shape of a slide.
fn is_shape(e: &Element) -> bool {
    e.ns() == DRAW && !matches!(e.local(), "page-thumbnail" | "layer-set" | "layer")
}

/// Where a shape's paragraphs are: its text box (a frame) or the shape itself.
fn text_holder(shape: &Element) -> Option<Vec<usize>> {
    if shape.is(DRAW, "frame") {
        let i = odf::child_index(shape, DRAW, "text-box")?;
        return Some(vec![i]);
    }
    if shape.is(DRAW, "g") {
        return None;
    }
    Some(Vec::new())
}

/// The paragraphs below a text holder (lists followed): (path from the holder, list level).
fn paras_in(holder: &Element) -> Vec<(Vec<usize>, usize)> {
    let mut out = Vec::new();
    fn walk(e: &Element, path: &mut Vec<usize>, level: usize, out: &mut Vec<(Vec<usize>, usize)>) {
        for (i, n) in e.children.iter().enumerate() {
            let Node::Element(c) = n else { continue };
            path.push(i);
            if is_para(c) {
                out.push((path.clone(), level));
            } else if c.is(TEXT, "list") {
                for (j, it) in c.children.iter().enumerate() {
                    if let Some(it) = it.as_element().filter(|x| x.is(TEXT, "list-item") || x.is(TEXT, "list-header")) {
                        path.push(j);
                        walk(it, path, level + 1, out);
                        path.pop();
                    }
                }
            }
            path.pop();
        }
    }
    walk(holder, &mut Vec::new(), 0, &mut out);
    out
}

fn cm(v: Option<&str>) -> Option<f64> {
    let v = v?.trim();
    let (num, unit) = v.split_at(v.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(v.len()));
    let n: f64 = num.parse().ok()?;
    Some(match unit {
        "cm" => n,
        "mm" => n / 10.0,
        "in" | "inch" => n * 2.54,
        "pt" => n * 2.54 / 72.0,
        "pc" => n * 2.54 / 6.0,
        "px" => n * 2.54 / 96.0,
        _ => n,
    })
}

impl Odp {
    pub fn open(pkg: Pkg) -> Result<Odp> {
        let kind = if pkg.flat() { "fodp" } else if pkg.mimetype.ends_with("-template") { "otp" } else { "odp" };
        if pkg.content.root.path(OFFICE, &["body", "presentation"]).is_none() && pkg.content.root.path(OFFICE, &["body", "drawing"]).is_none() {
            return Err(err("an OpenDocument presentation without office:presentation"));
        }
        Ok(Odp { pkg, kind, warnings: Vec::new() })
    }

    fn holder(&self) -> Vec<usize> {
        let root = &self.pkg.content.root;
        let b = odf::child_index(root, OFFICE, "body").unwrap();
        let be = root.children[b].as_element().unwrap();
        let p = odf::child_index(be, OFFICE, "presentation").or_else(|| odf::child_index(be, OFFICE, "drawing")).unwrap();
        vec![b, p]
    }

    /// Paths (from the content root) of the slides.
    fn slides(&self) -> Vec<Vec<usize>> {
        let hp = self.holder();
        let h = self.pkg.at(Part::Content, &hp).unwrap();
        h.children
            .iter()
            .enumerate()
            .filter(|(_, n)| n.as_element().map(|e| e.is(DRAW, "page")).unwrap_or(false))
            .map(|(i, _)| {
                let mut p = hp.clone();
                p.push(i);
                p
            })
            .collect()
    }

    pub fn slide_count(&self) -> usize {
        self.slides().len()
    }

    fn shapes(&self, slide: usize) -> Vec<Shape> {
        let sp = &self.slides()[slide];
        let page = self.pkg.at(Part::Content, sp).unwrap();
        let mut out = Vec::new();
        fn walk(e: &Element, path: &[usize], pre: &str, depth: usize, out: &mut Vec<Shape>) {
            let mut n = 0;
            for (i, c) in e.children.iter().enumerate() {
                let Some(c) = c.as_element().filter(|c| is_shape(c)) else { continue };
                n += 1;
                let mut p = path.to_vec();
                p.push(i);
                let addr = format!("{pre}.sh{n}");
                out.push(Shape { addr: addr.clone(), path: p.clone(), depth });
                if c.is(DRAW, "g") {
                    walk(c, &p, &addr, depth + 1, out);
                }
            }
        }
        walk(page, sp, &format!("s{}", slide + 1), 1, &mut out);
        out
    }

    fn notes_holder(&self, slide: usize) -> Option<Vec<usize>> {
        let sp = &self.slides()[slide];
        let page = self.pkg.at(Part::Content, sp)?;
        let ni = odf::child_index(page, PRESENTATION, "notes")?;
        let notes = page.children[ni].as_element()?;
        let fi = notes.children.iter().position(|n| n.as_element().map(|e| e.is(DRAW, "frame") && e.attr_ns(PRESENTATION, "class") == Some("notes")).unwrap_or(false))?;
        let frame = notes.children[fi].as_element()?;
        let ti = odf::child_index(frame, DRAW, "text-box")?;
        let mut p = sp.clone();
        p.extend([ni, fi, ti]);
        Some(p)
    }

    /// Every paragraph: shapes' (tables' cells too) and the notes'.
    fn paras(&self) -> Vec<P> {
        let mut out = Vec::new();
        for s in 0..self.slide_count() {
            for sh in self.shapes(s) {
                let el = self.pkg.at(Part::Content, &sh.path).unwrap();
                if let Some(tb) = text_holder(el) {
                    let mut hp = sh.path.clone();
                    hp.extend(&tb);
                    let holder = self.pkg.at(Part::Content, &hp).unwrap();
                    for (k, (pp, level)) in paras_in(holder).into_iter().enumerate() {
                        let mut full = hp.clone();
                        full.extend(pp);
                        out.push(P { addr: format!("{}.p{}", sh.addr, k + 1), path: full, depth: sh.depth + 1, level });
                    }
                }
                if let Some(ti) = odf::child_index(el, TABLE, "table") {
                    let table = el.children[ti].as_element().unwrap();
                    for r in odf::grid(table) {
                        let rowel = odf::at(table, &r.path).unwrap();
                        for c in r.cells.iter().filter(|c| !c.covered) {
                            let cel = odf::at(rowel, &c.path).unwrap();
                            for (k, (pp, level)) in paras_in(cel).into_iter().enumerate() {
                                let mut full = sh.path.clone();
                                full.push(ti);
                                full.extend(&r.path);
                                full.extend(&c.path);
                                full.extend(pp);
                                out.push(P { addr: format!("{}.r{}.c{}.p{}", sh.addr, r.row + 1, c.col + 1, k + 1), path: full, depth: sh.depth + 1, level });
                            }
                        }
                    }
                }
            }
            if let Some(np) = self.notes_holder(s) {
                let holder = self.pkg.at(Part::Content, &np).unwrap();
                for (k, (pp, level)) in paras_in(holder).into_iter().enumerate() {
                    let mut full = np.clone();
                    full.extend(pp);
                    out.push(P { addr: format!("s{}.notes.p{}", s + 1, k + 1), path: full, depth: 2, level });
                }
            }
        }
        out
    }

    /// The paragraphs an address names (a slide, a shape, a paragraph, notes, a cell) and a
    /// character range.
    fn select(&self, addr: &str) -> Result<(Vec<P>, Option<(usize, usize)>)> {
        let a = addr.trim();
        let (base, range) = match a.rfind('[') {
            Some(i) if a.ends_with(']') && a[i + 1..a.len() - 1].contains(':') => {
                let inner = &a[i + 1..a.len() - 1];
                let (x, y) = inner.split_once(':').unwrap();
                let x: usize = if x.trim().is_empty() { 0 } else { x.trim().parse().map_err(|_| err(format!("bad range in {addr:?}")))? };
                let y: usize = if y.trim().is_empty() { usize::MAX } else { y.trim().parse().map_err(|_| err(format!("bad range in {addr:?}")))? };
                (&a[..i], Some((x, y)))
            }
            _ => (a, None),
        };
        let base = self.by_name(base)?;
        let all = self.paras();
        let list: Vec<P> = all.into_iter().filter(|p| p.addr == base || p.addr.starts_with(&format!("{base}."))).collect();
        if list.is_empty() {
            let n = self.slide_count();
            return Err(err(format!("nothing at {addr} (docu read FILE; there are {n} slides)")));
        }
        Ok((list, range))
    }

    /// `s2.sh[Title 1]` → `s2.sh1`.
    fn by_name(&self, a: &str) -> Result<String> {
        let Some(i) = a.find(".sh[") else { return Ok(a.to_string()) };
        let close = a[i..].find(']').map(|j| i + j).ok_or_else(|| err(format!("bad address {a:?}")))?;
        let name = &a[i + 4..close];
        let slide: usize = a[1..i].parse::<usize>().map_err(|_| err(format!("bad address {a:?}")))?;
        if slide == 0 || slide > self.slide_count() {
            return Err(err(format!("there are {} slides", self.slide_count())));
        }
        let sh = self
            .shapes(slide - 1)
            .into_iter()
            .find(|s| self.pkg.at(Part::Content, &s.path).and_then(|e| e.attr_ns(DRAW, "name")).map(|n| n == name).unwrap_or(false))
            .ok_or_else(|| err(format!("no shape named {name:?} on s{slide}")))?;
        Ok(format!("{}{}", sh.addr, &a[close + 1..]))
    }

    fn el(&self, p: &P) -> &Element {
        self.pkg.at(Part::Content, &p.path).unwrap()
    }

    pub fn outline(&self, runs: bool, filter: &[String]) -> Result<Outline> {
        let mut items = Vec::new();
        let paras = self.paras();
        for s in 0..self.slide_count() {
            let sp = &self.slides()[s];
            let page = self.pkg.at(Part::Content, sp).unwrap();
            let layout = page.attr_ns(DRAW, "master-page-name").map(odf::unescape_name);
            let mut it = Item { addr: format!("s{}", s + 1), kind: "slide".into(), style: layout, ..Default::default() };
            if page.attr_ns(PRESENTATION, "visibility") == Some("hidden") {
                it.extra.push(("hidden".into(), String::new()));
            }
            items.push(it);
            for sh in self.shapes(s) {
                let el = self.pkg.at(Part::Content, &sh.path).unwrap();
                let mut it = Item { addr: sh.addr.clone(), kind: "shape".into(), depth: sh.depth, ..Default::default() };
                if let Some(c) = el.attr_ns(PRESENTATION, "class") {
                    it.place = Some(c.to_string());
                }
                if el.is(DRAW, "g") {
                    it.kind = "group".into();
                } else if el.child(TABLE, "table").is_some() {
                    it.kind = "table".into();
                    let t = el.child(TABLE, "table").unwrap();
                    let g = odf::grid(t);
                    let rows = g.last().map(|r| r.row + r.count).unwrap_or(0);
                    let cols = g.iter().map(|r| r.cells.iter().map(|c| c.col + c.count).max().unwrap_or(0)).max().unwrap_or(0);
                    it.text = format!("{rows} rows x {cols} columns");
                } else if el.descendants().iter().any(|d| d.is(DRAW, "image")) && text_holder(el).map(|_| !el.descendants().iter().any(|d| is_para(d))).unwrap_or(true) {
                    it.kind = "picture".into();
                }
                if let Some(n) = el.attr_ns(DRAW, "name") {
                    it.extra.push(("name".into(), n.to_string()));
                }
                if let (Some(x), Some(y), Some(w), Some(h)) = (cm(el.attr_ns(SVG, "x")), cm(el.attr_ns(SVG, "y")), cm(el.attr_ns(SVG, "width")), cm(el.attr_ns(SVG, "height"))) {
                    it.extra.push(("box".into(), format!("{x:.1},{y:.1} {w:.1}x{h:.1}cm")));
                }
                items.push(it);
                for p in paras.iter().filter(|p| p.addr.starts_with(&format!("{}.", sh.addr)) && p.addr[sh.addr.len() + 1..].starts_with(['p', 'r'])) {
                    items.push(self.para_item(p, runs));
                }
            }
            let notes: Vec<&P> = paras.iter().filter(|p| p.addr.starts_with(&format!("s{}.notes.", s + 1))).collect();
            if !notes.is_empty() {
                let text: Vec<String> = notes.iter().map(|p| odf::display_of(self.el(p))).collect();
                items.push(Item { addr: format!("s{}.notes", s + 1), kind: "notes".into(), text: text.join("\\n"), depth: 1, ..Default::default() });
            }
        }
        Ok(crate::doc::filter_outline(Outline { items }, filter))
    }

    fn para_item(&self, p: &P, runs: bool) -> Item {
        let el = self.el(p);
        let mut it = Item { addr: p.addr.clone(), kind: "p".into(), text: odf::display_of(el), depth: p.depth, ..Default::default() };
        if p.level > 1 {
            it.extra.push(("level".into(), p.level.to_string()));
        }
        if runs {
            let segs = odf::segments(el);
            it.runs = odf::runs(el)
                .into_iter()
                .map(|(a, b, st)| RunInfo {
                    text: segs.iter().filter(|s| s.start >= a && s.end() <= b).map(|s| s.display.as_deref().unwrap_or(&s.text)).collect(),
                    props: odf::text_style_summary(&self.pkg, Part::Content, "text", st.as_deref()),
                    start: a,
                    index: 0,
                })
                .collect();
        }
        it
    }

    pub fn plain(&self) -> String {
        let mut s = String::new();
        let paras = self.paras();
        for k in 0..self.slide_count() {
            s.push_str(&format!("\n== s{}\n", k + 1));
            for p in paras.iter().filter(|p| p.addr.starts_with(&format!("s{}.", k + 1)) && !p.addr.contains(".notes.")) {
                s.push_str(&odf::display_of(self.el(p)));
                s.push('\n');
            }
        }
        s
    }

    pub fn find(&self, f: &Finder, scope: Option<&str>) -> Result<Vec<Match>> {
        let (list, range) = match scope {
            Some(s) => self.select(s)?,
            None => (self.paras(), None),
        };
        let mut out = Vec::new();
        for p in list {
            let t = odf::text_of(self.el(&p));
            for (a, b, _) in f.find(&t, None) {
                if let Some((x, y)) = range {
                    if a < x || b > y {
                        continue;
                    }
                }
                out.push(Match { addr: p.addr.clone(), start: a, end: b, text: t.chars().skip(a).take(b - a).collect(), context: context(&t, a, b) });
            }
        }
        Ok(out)
    }

    pub fn replace(&mut self, f: &Finder, with: &str, scope: Option<&str>, nth: Option<usize>) -> Result<Vec<String>> {
        let (list, range) = match scope {
            Some(s) => self.select(s)?,
            None => (self.paras(), None),
        };
        let mut done = Vec::new();
        let mut count = 0;
        for p in list {
            let t = odf::text_of(self.el(&p));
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
                odf::replace_range(self.pkg.at_mut(Part::Content, &p.path).unwrap(), a, b, &rep);
                done.push(p.addr.clone());
            }
        }
        Ok(done)
    }

    /// The text holder (path from the content root) an address names: a shape's, a cell's, notes'.
    fn holder_of(&self, addr: &str) -> Result<Option<Vec<usize>>> {
        let a = self.by_name(addr.trim())?;
        if let Some(s) = a.strip_suffix(".notes") {
            let k: usize = s.trim_start_matches('s').parse().map_err(|_| err(format!("bad address {addr:?}")))?;
            if k == 0 || k > self.slide_count() {
                return Err(err(format!("there are {} slides", self.slide_count())));
            }
            return Ok(Some(self.notes_holder(k - 1).ok_or_else(|| err(format!("s{k} has no notes page")))?));
        }
        let Some((slide_part, _)) = a.split_once('.') else { return Ok(None) };
        let slide: usize = slide_part.trim_start_matches('s').parse().map_err(|_| err(format!("bad address {addr:?}")))?;
        if slide == 0 || slide > self.slide_count() {
            return Err(err(format!("there are {} slides", self.slide_count())));
        }
        // A table cell: s2.sh3.r1.c2
        if let Some(i) = a.find(".r") {
            let sh_addr = &a[..i];
            let rc = &a[i + 1..];
            let mut it = rc.split('.');
            let r: u32 = it.next().and_then(|x| x.strip_prefix('r')?.parse().ok()).ok_or_else(|| err(format!("bad address {addr:?}")))?;
            let c: u32 = it.next().and_then(|x| x.strip_prefix('c')?.parse().ok()).ok_or_else(|| err(format!("bad address {addr:?}")))?;
            if it.next().is_some() {
                return Ok(None);
            }
            let sh = self.shapes(slide - 1).into_iter().find(|s| s.addr == sh_addr).ok_or_else(|| err(format!("no shape {sh_addr}")))?;
            let el = self.pkg.at(Part::Content, &sh.path).unwrap();
            let ti = odf::child_index(el, TABLE, "table").ok_or_else(|| err(format!("{sh_addr} is not a table")))?;
            let mut tp = sh.path.clone();
            tp.push(ti);
            return Ok(Some(tp.into_iter().chain([u32::MAX as usize, r as usize - 1, c as usize - 1]).collect()));
        }
        if let Some(sh) = self.shapes(slide - 1).into_iter().find(|s| s.addr == a) {
            let el = self.pkg.at(Part::Content, &sh.path).unwrap();
            let tb = text_holder(el).ok_or_else(|| err(format!("{a} is a group: name a shape in it ({a}.sh1)")))?;
            let mut p = sh.path.clone();
            p.extend(tb);
            return Ok(Some(p));
        }
        Ok(None)
    }

    pub fn set_text(&mut self, addr: &str, value: &str) -> Result<String> {
        let value = text::unescape(value);
        if let Some(mut hp) = self.holder_of(addr)? {
            // A table cell (marked by u32::MAX): split it out of repeats first.
            if let Some(m) = hp.iter().position(|&x| x == u32::MAX as usize) {
                let (r, c) = (hp[m + 1] as u32, hp[m + 2] as u32);
                hp.truncate(m);
                let table = self.pkg.at_mut(Part::Content, &hp).unwrap();
                let cp = odf::materialize(table, r, c).ok_or_else(|| err(format!("{addr} is covered by a merged cell")))?;
                hp.extend(cp);
            }
            let holder = self.pkg.at_mut(Part::Content, &hp).unwrap();
            let lines = text::lines_of(&value);
            set_holder(holder, &lines);
            return Ok(addr.to_string());
        }
        let (list, range) = self.select(addr)?;
        if list.len() != 1 {
            return Err(err("set takes one paragraph, a shape, a cell or notes"));
        }
        let p = &list[0];
        let el = self.pkg.at_mut(Part::Content, &p.path).unwrap();
        let n = odf::text_of(el).chars().count();
        let (a, b) = range.map(|(a, b)| (a.min(n), b.min(n))).unwrap_or((0, n));
        odf::replace_range(el, a, b, &value);
        Ok(p.addr.clone())
    }

    pub fn insert(&mut self, addr: &str, after: bool, value: &str, props: Option<&Props>) -> Result<Vec<String>> {
        let value = text::unescape(value);
        let (list, range) = self.select(addr)?;
        if range.is_some() {
            return Err(err("insert goes after a paragraph"));
        }
        let p = if after { list.last().unwrap().clone() } else { list[0].clone() };
        let lines = text::lines_of(&value);
        let mut cur = p.path.clone();
        let mut made = 0;
        for (k, l) in lines.iter().enumerate() {
            let (idx, parent) = cur.split_last().unwrap();
            let parent = parent.to_vec();
            let host = self.pkg.at_mut(Part::Content, &parent).unwrap();
            let mut np = blank_like(host.children[*idx].as_element().unwrap());
            odf::replace_range(&mut np, 0, 0, l);
            let in_item = (host.is(TEXT, "list-item") || host.is(TEXT, "list-header")) && host.elements().filter(|e| is_para(e)).count() == 1;
            let before = !after && k == 0;
            if in_item {
                let (iidx, lp) = parent.split_last().unwrap();
                let list_el = self.pkg.at_mut(Part::Content, lp).unwrap();
                let mut item = list_el.children[*iidx].as_element().unwrap().clone();
                item.children = vec![Node::Element(np)];
                let at = if before { *iidx } else { iidx + 1 };
                list_el.children.insert(at, Node::Element(item));
                let mut q = lp.to_vec();
                q.extend([at, 0]);
                cur = q;
            } else {
                let at = if before { *idx } else { idx + 1 };
                host.children.insert(at, Node::Element(np));
                let mut q = parent.clone();
                q.push(at);
                cur = q;
            }
            made += 1;
        }
        // The new paragraphs' addresses: where they now are.
        let all = self.paras();
        let shape = p.addr.rsplit_once(".p").map(|x| x.0.to_string()).unwrap_or_default();
        let i = all.iter().position(|q| q.path == cur).unwrap_or(0);
        let addrs: Vec<String> = all[i + 1 - made.min(i + 1)..=i].iter().filter(|q| q.addr.starts_with(&shape)).map(|q| q.addr.clone()).collect();
        if let Some(pr) = props {
            for a in &addrs {
                self.style(a, pr, None)?;
            }
        }
        Ok(addrs)
    }

    pub fn delete(&mut self, addr: &str) -> Result<String> {
        let a = self.by_name(addr.trim())?;
        // A whole shape.
        if let Some((slide_part, rest)) = a.split_once('.') {
            if rest.starts_with("sh") && !rest.contains(".p") && !rest.contains(".r") {
                let slide: usize = slide_part.trim_start_matches('s').parse().map_err(|_| err(format!("bad address {addr:?}")))?;
                if slide == 0 || slide > self.slide_count() {
                    return Err(err(format!("there are {} slides", self.slide_count())));
                }
                let sh = self.shapes(slide - 1).into_iter().find(|s| s.addr == a).ok_or_else(|| err(format!("no shape {a}")))?;
                let (idx, parent) = sh.path.split_last().unwrap();
                self.pkg.at_mut(Part::Content, parent).unwrap().children.remove(*idx);
                return Ok(format!("deleted {a}"));
            }
        } else if let Some(k) = a.strip_prefix('s').and_then(|k| k.parse::<usize>().ok()) {
            self.delete_slide(k.checked_sub(1).ok_or_else(|| err("no slide s0"))?)?;
            return Ok(format!("deleted slide {a}"));
        }
        let (list, range) = self.select(&a)?;
        if let Some((x, y)) = range {
            let p = &list[0];
            let el = self.pkg.at_mut(Part::Content, &p.path).unwrap();
            let n = odf::text_of(el).chars().count();
            odf::replace_range(el, x.min(n), y.min(n), "");
            return Ok(format!("deleted {addr}"));
        }
        for p in list.iter().rev() {
            let (idx, parent) = p.path.split_last().unwrap();
            let host = self.pkg.at_mut(Part::Content, parent).unwrap();
            let in_item = host.is(TEXT, "list-item") || host.is(TEXT, "list-header");
            if in_item && host.elements().filter(|e| is_para(e) || e.is(TEXT, "list")).count() == 1 {
                let (iidx, lp) = parent.split_last().unwrap();
                let list_el = self.pkg.at_mut(Part::Content, lp).unwrap();
                list_el.children.remove(*iidx);
                if !list_el.elements().any(|e| e.is(TEXT, "list-item")) {
                    let (lidx, lpp) = lp.split_last().unwrap();
                    self.pkg.at_mut(Part::Content, lpp).unwrap().children.remove(*lidx);
                }
            } else {
                host.children.remove(*idx);
            }
        }
        Ok(format!("deleted {addr}"))
    }

    pub fn style(&mut self, addr: &str, props: &Props, matching: Option<(&Finder, Option<usize>)>) -> Result<Vec<String>> {
        props.only(
            &[
                "bold", "italic", "underline", "strike", "size", "color", "highlight", "bg", "super", "sub", "baseline", "font", "font.latin", "font.ea", "font.cs", "caps", "smallcaps",
                "spacing", "lang", "align", "indent", "indent.right", "indent.first", "indent.hanging", "before", "after", "line",
            ],
            "OpenDocument presentations",
        )?;
        let (tprops, fonts) = odf::text_props(props)?;
        let pprops = odf::para_props(props)?;
        odf::ensure_style_containers(&mut self.pkg);
        let (list, range) = self.select(addr)?;
        let mut done = Vec::new();
        let mut count = 0;
        for p in list {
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
                odf::declare_fonts(self.pkg.root_mut(Part::Content), &fonts);
                for &(a, b) in spans.iter().rev() {
                    let mut para = self.el(&p).clone();
                    {
                        let pkg = &mut self.pkg;
                        let tp = tprops.clone();
                        let mut styler = |old: Option<&str>| odf::derive_style(pkg, Part::Content, "text", "T", old, "text-properties", &tp, &[]);
                        odf::style_range(&mut para, a, b, &mut styler);
                    }
                    *self.pkg.at_mut(Part::Content, &p.path).unwrap() = para;
                }
            }
            if !pprops.is_empty() {
                let base = self.el(&p).attr_ns(TEXT, "style-name").map(str::to_string);
                let name = odf::derive_style(&mut self.pkg, Part::Content, "paragraph", "P", base.as_deref(), "paragraph-properties", &pprops, &[]);
                self.pkg.at_mut(Part::Content, &p.path).unwrap().set_attr("text:style-name", TEXT, &name);
            }
            done.push(p.addr.clone());
        }
        if done.is_empty() {
            return Err(err("no text matched"));
        }
        Ok(done)
    }

    // ── slides ───────────────────────────────────────────────────────────────────────────────

    pub fn list(&self) -> Vec<String> {
        let slides = self.slides();
        slides
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let page = self.pkg.at(Part::Content, p).unwrap();
                let name = page.attr_ns(DRAW, "name").unwrap_or("");
                let layout = page.attr_ns(DRAW, "master-page-name").map(odf::unescape_name).unwrap_or_default();
                format!("s{} {name} [{layout}]", i + 1)
            })
            .collect()
    }

    pub fn delete_slide(&mut self, i: usize) -> Result<()> {
        let slides = self.slides();
        if slides.len() <= 1 {
            return Err(err("a presentation keeps one slide"));
        }
        let p = slides.get(i).ok_or_else(|| err(format!("there are {} slides", slides.len())))?;
        let (idx, parent) = p.split_last().unwrap();
        self.pkg.at_mut(Part::Content, parent).unwrap().children.remove(*idx);
        Ok(())
    }

    pub fn duplicate_slide(&mut self, i: usize) -> Result<usize> {
        let slides = self.slides();
        let p = slides.get(i).ok_or_else(|| err(format!("there are {} slides", slides.len())))?.clone();
        let mut copy = self.pkg.at(Part::Content, &p).unwrap().clone();
        // Names and ids are unique in a presentation.
        let names: Vec<String> = slides.iter().filter_map(|s| self.pkg.at(Part::Content, s)?.attr_ns(DRAW, "name").map(str::to_string)).collect();
        if let Some(n) = copy.attr_ns(DRAW, "name").map(str::to_string) {
            let mut k = 2;
            while names.contains(&format!("{n} ({k})")) {
                k += 1;
            }
            copy.set_attr("draw:name", DRAW, &format!("{n} ({k})"));
        }
        copy.walk_mut(&mut |e: &mut Element| {
            let ids: Vec<(String, crate::xml::Ns)> = e.attrs().iter().filter(|a| a.local() == "id").map(|a| (a.name.clone(), a.ns)).collect();
            for (n, ns) in ids {
                let local = n.rsplit(':').next().unwrap_or(&n).to_string();
                e.remove_attr(ns, &local);
            }
        });
        let (idx, parent) = p.split_last().unwrap();
        self.pkg.at_mut(Part::Content, parent).unwrap().children.insert(idx + 1, Node::Element(copy));
        Ok(i + 1)
    }

    pub fn move_slide(&mut self, from: usize, to: usize) -> Result<()> {
        let slides = self.slides();
        if from >= slides.len() || to >= slides.len() {
            return Err(err(format!("there are {} slides", slides.len())));
        }
        let (fidx, parent) = slides[from].split_last().unwrap();
        let parent = parent.to_vec();
        let host = self.pkg.at_mut(Part::Content, &parent).unwrap();
        let node = host.children.remove(*fidx);
        // Recompute where slide `to` is now.
        let positions: Vec<usize> = host.children.iter().enumerate().filter(|(_, n)| n.as_element().map(|e| e.is(DRAW, "page")).unwrap_or(false)).map(|(i, _)| i).collect();
        let at = if to >= positions.len() { positions.last().map(|x| x + 1).unwrap_or(0) } else if to > from { positions[to - 1] + 1 } else { positions[to] };
        host.children.insert(at, node);
        Ok(())
    }

    pub fn save(&mut self) -> Result<Vec<u8>> {
        self.pkg.save()
    }
}

/// A text holder (text box, shape, cell, notes) given these lines, one paragraph each: in a list
/// when it held one (new items like its first), else paragraphs like its first.
fn set_holder(holder: &mut Element, lines: &[&str]) {
    if let Some(li) = holder.children.iter().position(|n| n.as_element().map(|e| e.is(TEXT, "list")).unwrap_or(false)) {
        let list = holder.children[li].as_element().unwrap().clone();
        let item = list.elements().find(|e| e.is(TEXT, "list-item")).cloned();
        if let Some(item) = item {
            let first_p = item.elements().find(|e| is_para(e)).cloned().unwrap_or_else(|| Element::new("text:p", TEXT));
            let mut new_list = list.clone();
            new_list.children.retain(|n| !n.as_element().map(|e| e.is(TEXT, "list-item") || e.is(TEXT, "list-header")).unwrap_or(false));
            for (k, l) in lines.iter().enumerate() {
                let mut p = if k == 0 { first_p.clone() } else { blank_like(&first_p) };
                let n = odf::text_of(&p).chars().count();
                odf::replace_range(&mut p, 0, n, l);
                let mut it = item.clone();
                it.children = vec![Node::Element(p)];
                new_list.push(it);
            }
            // Other lists and paragraphs go; the first list takes all the lines.
            holder.children.retain(|n| !n.as_element().map(|e| e.is(TEXT, "list") || is_para(e)).unwrap_or(false));
            let at = li.min(holder.children.len());
            holder.children.insert(at, Node::Element(new_list));
            return;
        }
    }
    set_paragraphs(holder, lines);
}

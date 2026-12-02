//! OpenDocument (ODF: .odt, .ods, .odp, their templates and the flat .fodt, .fods, .fodp): what
//! the three kinds share. The package is edited in part as an Office one is — the zip's other
//! entries copied as stored, the XML parts kept as written but where an edit goes.
//!
//! - text: a paragraph (`text:p`, `text:h`) holds text directly and in spans and links, with
//!   `text:s` (spaces), `text:tab`, `text:line-break`, fields and objects between; edits rewrite
//!   only the text nodes they cover and encode what they write as ODF wants it (runs of spaces as
//!   `text:s`, tabs and line breaks as elements);
//! - styles: an edit's look is an automatic style derived from the one in place (reused when an
//!   equal one exists), in the part that holds what it styles;
//! - tables: rows and cells repeat (`number-rows-repeated`); an edit splits a repeat only where it
//!   writes;
//! - formulas: OpenFormula (`of:=SUM([.A1:.B2])`) to and from Excel's syntax, for the evaluator
//!   docu has; number styles to and from Excel's format codes, for the text a cell shows.

use crate::props::{Color, LineSpacing, Props, Vert};
use crate::xml::{Document, Element, Node, Ns, Text, DRAW, FO, NONE, NUMBER, OFFICE, STYLE, SVG, TABLE, TEXT, XLINK};
use crate::zip::{self, Zip};
use crate::{err, Result};

// ── the package ──────────────────────────────────────────────────────────────────────────────

/// Which XML document an element is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Part {
    Content,
    Styles,
}

pub struct Pkg {
    zip: Option<Zip>,
    pub content: Document,
    /// styles.xml; None for a flat document (one XML file holding everything).
    styles: Option<Document>,
    pub mimetype: String,
    content_dirty: bool,
    styles_dirty: bool,
}

/// The kind of ODF document in these bytes ("text", "spreadsheet", "presentation", …), if any.
pub fn kind_of(data: &[u8]) -> Option<String> {
    if zip::is_zip(data) {
        // The first entry is `mimetype`, stored: its bytes are right after the local header.
        if data.len() > 38 && &data[30..38] == b"mimetype" {
            let n = u16::from_le_bytes([data[26], data[27]]) as usize;
            let m = u16::from_le_bytes([data[28], data[29]]) as usize;
            let size = u32::from_le_bytes([data[18], data[19], data[20], data[21]]) as usize;
            let at = 30 + n + m;
            let mt = std::str::from_utf8(data.get(at..at + size)?).ok()?;
            return mt.strip_prefix("application/vnd.oasis.opendocument.").map(|k| k.split('-').next().unwrap_or(k).to_string());
        }
        let z = Zip::open(data.to_vec()).ok()?;
        let mt = z.read_string("mimetype").ok()?;
        return mt.trim().strip_prefix("application/vnd.oasis.opendocument.").map(|k| k.split('-').next().unwrap_or(k).to_string());
    }
    // Flat XML: <office:document office:mimetype="…">.
    let head = std::str::from_utf8(&data[..data.len().min(4096)]).ok()?;
    if !head.contains("office:document") && !head.contains("urn:oasis:names:tc:opendocument:xmlns:office:1.0") {
        return None;
    }
    let i = head.find("office:mimetype=\"")?;
    let rest = &head[i + 17..];
    let mt = &rest[..rest.find('"')?];
    mt.strip_prefix("application/vnd.oasis.opendocument.").map(|k| k.split('-').next().unwrap_or(k).to_string())
}

impl Pkg {
    pub fn open(data: Vec<u8>) -> Result<Pkg> {
        if zip::is_zip(&data) {
            let z = Zip::open(data)?;
            if z.contains("encrypted-package") || z.read_string("META-INF/manifest.xml").map(|m| m.contains("manifest:encryption-data")).unwrap_or(false) {
                return Err(err("password-protected (encrypted); not supported"));
            }
            let mimetype = z.read_string("mimetype").unwrap_or_default().trim().to_string();
            let content = Document::parse(&z.read_string("content.xml")?)?;
            let styles = match z.read_string("styles.xml") {
                Ok(s) => Document::parse(&s)?,
                Err(_) => Document::parse("<office:document-styles xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\"/>")?,
            };
            return Ok(Pkg { zip: Some(z), content, styles: Some(styles), mimetype, content_dirty: false, styles_dirty: false });
        }
        let text = zip::decode_text(data).map_err(|_| err("not UTF-8 XML"))?;
        let content = Document::parse(&text)?;
        let mimetype = content.root.attr_ns(OFFICE, "mimetype").unwrap_or("").to_string();
        Ok(Pkg { zip: None, content, styles: None, mimetype, content_dirty: false, styles_dirty: false })
    }

    pub fn flat(&self) -> bool {
        self.zip.is_none()
    }

    pub fn root(&self, part: Part) -> &Element {
        match (part, &self.styles) {
            (Part::Styles, Some(s)) => &s.root,
            _ => &self.content.root,
        }
    }

    pub fn root_mut(&mut self, part: Part) -> &mut Element {
        match part {
            Part::Styles if self.styles.is_some() => {
                self.styles_dirty = true;
                &mut self.styles.as_mut().unwrap().root
            }
            _ => {
                self.content_dirty = true;
                &mut self.content.root
            }
        }
    }

    /// The part holding the document's named styles and master pages.
    pub fn styles_part(&self) -> Part {
        if self.styles.is_some() {
            Part::Styles
        } else {
            Part::Content
        }
    }

    pub fn save(&mut self) -> Result<Vec<u8>> {
        match &mut self.zip {
            None => Ok(self.content.to_string().into_bytes()),
            Some(z) => {
                if self.content_dirty {
                    z.write("content.xml", self.content.to_string().into_bytes());
                }
                if self.styles_dirty {
                    if let Some(s) = &self.styles {
                        z.write("styles.xml", s.to_string().into_bytes());
                    }
                }
                z.save()
            }
        }
    }

    /// The element at a path of child indices from a part's root.
    pub fn at(&self, part: Part, path: &[usize]) -> Option<&Element> {
        let mut e = self.root(part);
        for &i in path {
            e = e.children.get(i)?.as_element()?;
        }
        Some(e)
    }

    pub fn at_mut(&mut self, part: Part, path: &[usize]) -> Option<&mut Element> {
        let mut e = self.root_mut(part);
        for &i in path {
            e = e.children.get_mut(i)?.as_element_mut()?;
        }
        Some(e)
    }

    /// Reads another entry of the package (a picture).
    pub fn read_entry(&self, name: &str) -> Option<Vec<u8>> {
        self.zip.as_ref()?.read(name).ok()
    }
}

/// The element at a path below `e`.
pub fn at<'a>(e: &'a Element, path: &[usize]) -> Option<&'a Element> {
    let mut e = e;
    for &i in path {
        e = e.children.get(i)?.as_element()?;
    }
    Some(e)
}

pub fn at_mut<'a>(e: &'a mut Element, path: &[usize]) -> Option<&'a mut Element> {
    let mut e = e;
    for &i in path {
        e = e.children.get_mut(i)?.as_element_mut()?;
    }
    Some(e)
}

/// The index path of a child element with a local name under `e` (first match), as a vec.
pub fn child_index(e: &Element, ns: Ns, local: &str) -> Option<usize> {
    e.children.iter().position(|n| n.as_element().map(|c| c.is(ns, local)).unwrap_or(false))
}

// ── text in paragraphs ───────────────────────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq)]
pub enum SegKind {
    Text,
    /// `text:s`: this many spaces.
    Space,
    Tab,
    Break,
    /// A field, a note's reference, an object: one character that is not edited inside.
    Atom,
}

#[derive(Clone, Debug)]
pub struct Seg {
    /// Child indices from the paragraph to the text node or element.
    pub path: Vec<usize>,
    pub kind: SegKind,
    pub start: usize,
    pub len: usize,
    pub text: String,
    pub display: Option<String>,
}

impl Seg {
    pub fn end(&self) -> usize {
        self.start + self.len
    }
}

/// Inline elements whose content is the paragraph's own text.
fn descend(e: &Element) -> bool {
    (e.ns() == TEXT && matches!(e.local(), "span" | "a" | "meta" | "meta-field" | "ruby" | "ruby-base" | "hidden-paragraph"))
        || (e.ns() != TEXT && e.ns() != OFFICE && e.ns() != DRAW && e.local() == "span")
}

/// Elements that take no place in the text (marks, page breaks, comment anchors, change marks).
fn invisible(e: &Element) -> bool {
    match (e.ns(), e.local()) {
        (n, l) if n == TEXT => {
            matches!(
                l,
                "soft-page-break"
                    | "bookmark"
                    | "bookmark-start"
                    | "bookmark-end"
                    | "reference-mark"
                    | "reference-mark-start"
                    | "reference-mark-end"
                    | "change"
                    | "change-start"
                    | "change-end"
                    | "toc-mark"
                    | "toc-mark-start"
                    | "toc-mark-end"
                    | "alphabetical-index-mark"
                    | "alphabetical-index-mark-start"
                    | "alphabetical-index-mark-end"
                    | "user-index-mark"
                    | "user-index-mark-start"
                    | "user-index-mark-end"
                    | "ruby-text"
                    | "number"
            )
        }
        (n, l) if n == OFFICE => matches!(l, "annotation" | "annotation-end"),
        _ => false,
    }
}

/// How an object in a paragraph shows in `read`.
pub fn object_label(e: &Element) -> String {
    if e.is(TEXT, "note") {
        let cite = e.child(TEXT, "note-citation").map(|c| c.text()).unwrap_or_default();
        let class = e.attr_ns(TEXT, "note-class").unwrap_or("footnote");
        return format!("[^{}{}]", if class == "endnote" { "en" } else { "" }, cite);
    }
    if e.ns() == DRAW {
        let d = e.descendants();
        if d.iter().any(|x| x.is(DRAW, "text-box")) || (e.local() != "frame" && d.iter().any(|x| x.is(TEXT, "p"))) {
            return "[text box]".into();
        }
        if d.iter().any(|x| x.is(DRAW, "object") || x.is(DRAW, "object-ole")) {
            return if d.iter().any(|x| x.is(DRAW, "object") && x.attr_ns(XLINK, "href").map(|h| h.contains("Object")).unwrap_or(false)) { "[chart]".into() } else { "[object]".into() };
        }
        if d.iter().any(|x| x.is(DRAW, "image")) {
            return "[image]".into();
        }
        if d.iter().any(|x| x.is(TABLE, "table")) {
            return "[table]".into();
        }
        return "[shape]".into();
    }
    e.text()
}

pub fn segments(para: &Element) -> Vec<Seg> {
    let mut out = Vec::new();
    let mut pos = 0;
    let mut path = Vec::new();
    collect(para, &mut path, &mut out, &mut pos);
    out
}

fn collect(el: &Element, path: &mut Vec<usize>, out: &mut Vec<Seg>, pos: &mut usize) {
    for (i, n) in el.children.iter().enumerate() {
        path.push(i);
        match n {
            Node::Text(t) => {
                let len = t.get().chars().count();
                if len > 0 {
                    out.push(Seg { path: path.clone(), kind: SegKind::Text, start: *pos, len, text: t.get().to_string(), display: None });
                    *pos += len;
                }
            }
            Node::Element(e) => {
                if descend(e) {
                    collect(e, path, out, pos);
                } else if invisible(e) {
                } else if e.is(TEXT, "s") {
                    let c: usize = e.attr_ns(TEXT, "c").and_then(|c| c.parse().ok()).unwrap_or(1).max(1);
                    out.push(Seg { path: path.clone(), kind: SegKind::Space, start: *pos, len: c, text: " ".repeat(c), display: None });
                    *pos += c;
                } else if e.is(TEXT, "tab") {
                    out.push(Seg { path: path.clone(), kind: SegKind::Tab, start: *pos, len: 1, text: "\t".into(), display: None });
                    *pos += 1;
                } else if e.is(TEXT, "line-break") {
                    out.push(Seg { path: path.clone(), kind: SegKind::Break, start: *pos, len: 1, text: "\n".into(), display: None });
                    *pos += 1;
                } else {
                    let label = object_label(e);
                    out.push(Seg { path: path.clone(), kind: SegKind::Atom, start: *pos, len: 1, text: "\u{FFFC}".into(), display: Some(label) });
                    *pos += 1;
                }
            }
            Node::Other(_) => {}
        }
        path.pop();
    }
}

/// The text searches see (objects as U+FFFC).
pub fn text_of(para: &Element) -> String {
    segments(para).iter().map(|s| s.text.as_str()).collect()
}

/// The text `read` shows (objects by their label).
pub fn display_of(para: &Element) -> String {
    segments(para).iter().map(|s| s.display.as_deref().unwrap_or(&s.text)).collect()
}

fn char_slice(s: &str, a: usize, b: usize) -> String {
    s.chars().skip(a).take(b.saturating_sub(a)).collect()
}

fn text_node_mut<'a>(para: &'a mut Element, path: &[usize]) -> Option<&'a mut Text> {
    let (last, parent) = path.split_last()?;
    match at_mut(para, parent)?.children.get_mut(*last)? {
        Node::Text(t) => Some(t),
        _ => None,
    }
}

/// Replaces characters [from, to) of a paragraph by `with` (which takes the look of the text it
/// replaces, or of the text before when it is inserted). Returns whether anything changed.
pub fn replace_range(para: &mut Element, from: usize, to: usize, with: &str) -> bool {
    let segs = segments(para);
    let total = segs.last().map(|s| s.end()).unwrap_or(0);
    let (a, b) = (from.min(total), to.min(total).max(from.min(total)));
    if a == b && with.is_empty() {
        return false;
    }
    let n = with.chars().count();
    if n > 0 {
        let target = if b > a {
            segs.iter().find(|s| s.kind == SegKind::Text && s.start <= a && a < s.end())
        } else {
            segs.iter().find(|s| s.kind == SegKind::Text && s.start < a && a <= s.end()).or_else(|| segs.iter().find(|s| s.kind == SegKind::Text && s.start == a))
        };
        match target {
            Some(s) => {
                let t = text_node_mut(para, &s.path).unwrap();
                let old = t.get().to_string();
                let k = a - s.start;
                let new = format!("{}{}{}", char_slice(&old, 0, k), with, char_slice(&old, k, usize::MAX));
                t.set(&new);
            }
            None => {
                // Before the object at `a`, or after the last thing, or in an empty paragraph.
                let (parent, idx) = match segs.iter().find(|s| s.start >= a && s.len > 0) {
                    Some(s) => (s.path[..s.path.len() - 1].to_vec(), *s.path.last().unwrap()),
                    None => match segs.last() {
                        Some(s) => (s.path[..s.path.len() - 1].to_vec(), *s.path.last().unwrap() + 1),
                        None => {
                            // An empty paragraph: into its (last) span when it has one.
                            let mut p = Vec::new();
                            let mut e: &Element = para;
                            while let Some((i, c)) = e.children.iter().enumerate().rev().find_map(|(i, n)| n.as_element().filter(|c| c.is(TEXT, "span")).map(|c| (i, c))) {
                                p.push(i);
                                e = c;
                            }
                            let len = e.children.len();
                            (p, len)
                        }
                    },
                };
                let host = at_mut(para, &parent).unwrap();
                host.children.insert(idx, Node::Text(Text::new(with)));
            }
        }
    }
    if b > a {
        delete_range(para, a + n, b + n);
    }
    settle(para);
    true
}

/// Removes characters [a, b).
fn delete_range(para: &mut Element, a: usize, b: usize) {
    let segs = segments(para);
    for s in segs.iter().rev() {
        let (x, y) = (a.max(s.start), b.min(s.end()));
        if x >= y {
            continue;
        }
        let (last, parent) = s.path.split_last().unwrap();
        let host = at_mut(para, parent).unwrap();
        match s.kind {
            SegKind::Text => {
                if let Node::Text(t) = &mut host.children[*last] {
                    let old = t.get().to_string();
                    let new = format!("{}{}", char_slice(&old, 0, x - s.start), char_slice(&old, y - s.start, usize::MAX));
                    if new.is_empty() {
                        host.children.remove(*last);
                    } else {
                        t.set(&new);
                    }
                }
            }
            SegKind::Space => {
                let left = s.len - (y - x);
                if left == 0 {
                    host.children.remove(*last);
                } else if let Some(e) = host.children[*last].as_element_mut() {
                    if left == 1 {
                        e.remove_attr(TEXT, "c");
                    } else {
                        let name = e.qualify("c");
                        e.set_attr(&name, TEXT, &left.to_string());
                    }
                }
            }
            _ => {
                host.children.remove(*last);
            }
        }
    }
    drop_empty_spans(para);
}

/// Spans left with nothing in them go.
fn drop_empty_spans(e: &mut Element) {
    let mut i = 0;
    while i < e.children.len() {
        let remove = match &mut e.children[i] {
            Node::Element(c) if c.is(TEXT, "span") => {
                drop_empty_spans(c);
                c.children.is_empty()
            }
            Node::Element(c) if descend(c) => {
                drop_empty_spans(c);
                false
            }
            _ => false,
        };
        if remove {
            e.children.remove(i);
        } else {
            i += 1;
        }
    }
}

/// Text nodes written as ODF keeps them: tabs and line breaks as elements, a space after a space
/// (or at the start of the paragraph) as `text:s`. Nodes that need nothing stay as they are.
pub fn settle(para: &mut Element) {
    let segs = segments(para);
    let mut prev: Option<char> = None;
    let mut fixes: Vec<(Vec<usize>, Option<char>)> = Vec::new();
    for s in &segs {
        if s.kind == SegKind::Text {
            if needs_encoding(&s.text, prev) {
                fixes.push((s.path.clone(), prev));
            }
        }
        prev = match s.kind {
            SegKind::Tab | SegKind::Break => None,
            _ => s.text.chars().last().or(prev),
        };
    }
    for (path, prev) in fixes.into_iter().rev() {
        let (last, parent) = path.split_last().unwrap();
        let host = at_mut(para, parent).unwrap();
        let Node::Text(t) = &host.children[*last] else { continue };
        let nodes = encode(t.get(), prev);
        host.children.splice(*last..*last + 1, nodes);
    }
}

fn needs_encoding(s: &str, prev: Option<char>) -> bool {
    let mut p = prev;
    for c in s.chars() {
        match c {
            '\t' | '\n' | '\r' => return true,
            ' ' if p.is_none() || p == Some(' ') => return true,
            _ => {}
        }
        p = Some(c);
    }
    false
}

fn encode(s: &str, prev: Option<char>) -> Vec<Node> {
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut spaces = 0usize;
    let mut p = prev;
    let flush_spaces = |out: &mut Vec<Node>, spaces: &mut usize| {
        if *spaces > 0 {
            let mut e = Element::new("text:s", TEXT);
            if *spaces > 1 {
                e.set_attr("text:c", TEXT, &spaces.to_string());
            }
            out.push(Node::Element(e));
            *spaces = 0;
        }
    };
    for c in s.chars() {
        match c {
            '\t' | '\n' | '\r' => {
                if !buf.is_empty() {
                    out.push(Node::Text(Text::new(&buf)));
                    buf.clear();
                }
                flush_spaces(&mut out, &mut spaces);
                out.push(Node::Element(Element::new(if c == '\t' { "text:tab" } else { "text:line-break" }, TEXT)));
                p = None;
                continue;
            }
            ' ' if p.is_none() || p == Some(' ') => {
                if !buf.is_empty() {
                    out.push(Node::Text(Text::new(&buf)));
                    buf.clear();
                }
                spaces += 1;
            }
            c => {
                flush_spaces(&mut out, &mut spaces);
                buf.push(c);
            }
        }
        p = Some(c);
    }
    if !buf.is_empty() {
        out.push(Node::Text(Text::new(&buf)));
    }
    flush_spaces(&mut out, &mut spaces);
    out
}

/// Splits whatever spans character position `pos` into two (a text node, a `text:s`).
fn split_at(para: &mut Element, pos: usize) {
    let segs = segments(para);
    let Some(s) = segs.iter().find(|s| s.start < pos && pos < s.end()) else { return };
    let (last, parent) = s.path.split_last().unwrap();
    let host = at_mut(para, parent).unwrap();
    let k = pos - s.start;
    match s.kind {
        SegKind::Text => {
            if let Node::Text(t) = &host.children[*last] {
                let old = t.get().to_string();
                let (x, y) = (char_slice(&old, 0, k), char_slice(&old, k, usize::MAX));
                host.children.splice(*last..*last + 1, [Node::Text(Text::new(&x)), Node::Text(Text::new(&y))]);
            }
        }
        SegKind::Space => {
            let mut a = host.children[*last].as_element().unwrap().clone();
            let mut b = a.clone();
            let set = |e: &mut Element, n: usize| {
                if n == 1 {
                    e.remove_attr(TEXT, "c");
                } else {
                    let name = e.qualify("c");
                    e.set_attr(&name, TEXT, &n.to_string());
                }
            };
            set(&mut a, k);
            set(&mut b, s.len - k);
            host.children.splice(*last..*last + 1, [Node::Element(a), Node::Element(b)]);
        }
        _ => {}
    }
}

const MARK: &str = "docu-styled";

/// Gives characters [a, b) of a paragraph a look: each piece of text in the range ends up in a
/// span whose style `styler` makes from the style it had (None: plain paragraph text). Spans are
/// split at the range's edges; text outside the range keeps its span and style.
pub fn style_range(para: &mut Element, a: usize, b: usize, styler: &mut dyn FnMut(Option<&str>) -> String) -> bool {
    if b <= a {
        return false;
    }
    split_at(para, a);
    split_at(para, b);
    let mut changed = false;
    for _ in 0..10_000 {
        let segs = segments(para);
        // The pieces in range not yet in a styled span: their parents.
        let pending: Vec<&Seg> = segs
            .iter()
            .filter(|s| s.len > 0 && s.start >= a && s.end() <= b)
            .filter(|s| {
                let parent = at(para, &s.path[..s.path.len() - 1]).unwrap();
                parent.attr(MARK).is_none()
            })
            .collect();
        let Some(last) = pending.last() else { break };
        let ppath = last.path[..last.path.len() - 1].to_vec();
        let chosen: Vec<usize> = pending.iter().filter(|s| s.path[..s.path.len() - 1] == ppath[..]).map(|s| *s.path.last().unwrap()).collect();
        changed = true;
        let parent_is_span = at(para, &ppath).unwrap().is(TEXT, "span") && !ppath.is_empty();
        if parent_is_span {
            let span = at(para, &ppath).unwrap();
            // Content children (text and objects) of the span, and whether all are chosen.
            let content: Vec<usize> = span.children.iter().enumerate().filter(|(_, n)| matches!(n, Node::Text(_)) || n.as_element().map(|e| !invisible(e)).unwrap_or(false)).map(|(i, _)| i).collect();
            let old = span.attr_ns(TEXT, "style-name").map(str::to_string);
            let name = styler(old.as_deref());
            if content.iter().all(|i| chosen.contains(i)) {
                let span = at_mut(para, &ppath).unwrap();
                span.set_attr("text:style-name", TEXT, &name);
                span.set_attr(MARK, NONE, "1");
            } else {
                // Split the span: before, the chosen run, after.
                let (lo, hi) = (*chosen.iter().min().unwrap(), *chosen.iter().max().unwrap());
                let (sidx, gpath) = ppath.split_last().unwrap();
                let gp = at_mut(para, gpath).unwrap();
                let Node::Element(span) = gp.children.remove(*sidx) else { unreachable!() };
                let mut parts = Vec::new();
                let mk = |children: Vec<Node>| {
                    let mut s = span.clone();
                    s.children = children;
                    s
                };
                let before: Vec<Node> = span.children[..lo].to_vec();
                let mid: Vec<Node> = span.children[lo..=hi].to_vec();
                let after: Vec<Node> = span.children[hi + 1..].to_vec();
                if !before.is_empty() {
                    parts.push(Node::Element(mk(before)));
                }
                let mut m = mk(mid);
                m.set_attr("text:style-name", TEXT, &name);
                m.set_attr(MARK, NONE, "1");
                parts.push(Node::Element(m));
                if !after.is_empty() {
                    parts.push(Node::Element(mk(after)));
                }
                gp.children.splice(*sidx..*sidx, parts);
            }
        } else {
            // Plain text (in the paragraph, a link): wrap the run in a new span.
            let (lo, hi) = (*chosen.iter().min().unwrap(), *chosen.iter().max().unwrap());
            let name = styler(None);
            let host = at_mut(para, &ppath).unwrap();
            let mut span = Element::new("text:span", TEXT);
            span.set_attr("text:style-name", TEXT, &name);
            span.set_attr(MARK, NONE, "1");
            span.children = host.children.drain(lo..=hi).collect();
            host.children.insert(lo, Node::Element(span));
        }
    }
    para.walk_mut(&mut |e: &mut Element| {
        if e.attr(MARK).is_some() {
            e.remove_attr(NONE, MARK);
        }
    });
    changed
}

/// The text style names over a paragraph's characters: (start, end, style of the innermost span).
pub fn runs(para: &Element) -> Vec<(usize, usize, Option<String>)> {
    let segs = segments(para);
    let mut out: Vec<(usize, usize, Option<String>)> = Vec::new();
    for s in &segs {
        let mut style = None;
        for k in (0..s.path.len()).rev() {
            if let Some(e) = at(para, &s.path[..k]) {
                if e.is(TEXT, "span") && k > 0 {
                    style = e.attr_ns(TEXT, "style-name").map(str::to_string);
                    break;
                }
            }
        }
        match out.last_mut() {
            Some(l) if l.2 == style && l.1 == s.start => l.1 = s.end(),
            _ => out.push((s.start, s.end(), style)),
        }
    }
    out
}

// ── styles ───────────────────────────────────────────────────────────────────────────────────

/// `office:automatic-styles` of a part (made when missing).
pub fn automatic_styles(root: &mut Element) -> &mut Element {
    if child_index(root, OFFICE, "automatic-styles").is_none() {
        // After font-face-decls and office:styles, before master styles and the body.
        let at = root
            .children
            .iter()
            .position(|n| n.as_element().map(|e| e.is(OFFICE, "master-styles") || e.is(OFFICE, "body")).unwrap_or(false))
            .unwrap_or(root.children.len());
        root.children.insert(at, Node::Element(Element::new("office:automatic-styles", OFFICE)));
    }
    let i = child_index(root, OFFICE, "automatic-styles").unwrap();
    root.children[i].as_element_mut().unwrap()
}

/// A style element by family and name: the part's automatic styles first, then the named ones
/// (office:styles of the styles part).
pub fn find_style<'a>(pkg: &'a Pkg, part: Part, family: &str, name: &str) -> Option<&'a Element> {
    let look = |root: &'a Element, holder: &str| -> Option<&'a Element> {
        root.child(OFFICE, holder)?.elements().find(|s| s.is(STYLE, "style") && s.attr_ns(STYLE, "family") == Some(family) && s.attr_ns(STYLE, "name") == Some(name))
    };
    look(pkg.root(part), "automatic-styles").or_else(|| look(pkg.root(pkg.styles_part()), "styles")).or_else(|| look(pkg.root(pkg.styles_part()), "automatic-styles"))
}

/// Whether a style is one of a part's automatic ones.
pub fn is_automatic(pkg: &Pkg, part: Part, family: &str, name: &str) -> bool {
    pkg.root(part)
        .child(OFFICE, "automatic-styles")
        .map(|a| a.elements().any(|s| s.is(STYLE, "style") && s.attr_ns(STYLE, "family") == Some(family) && s.attr_ns(STYLE, "name") == Some(name)))
        .unwrap_or(false)
}

/// The property element of a style (`style:text-properties`), made when missing, in ODF's order.
pub fn props_el<'a>(style: &'a mut Element, local: &str) -> &'a mut Element {
    const ORDER: &[&str] = &["table-properties", "table-column-properties", "table-row-properties", "table-cell-properties", "graphic-properties", "drawing-page-properties", "paragraph-properties", "text-properties"];
    if child_index(style, STYLE, local).is_none() {
        let rank = ORDER.iter().position(|o| *o == local).unwrap_or(ORDER.len());
        let at = style
            .children
            .iter()
            .position(|n| n.as_element().map(|e| e.ns() == STYLE && ORDER.iter().position(|o| *o == e.local()).map(|r| r > rank).unwrap_or(false)).unwrap_or(false))
            .unwrap_or(style.children.len());
        style.children.insert(at, Node::Element(Element::new(&format!("style:{local}"), STYLE)));
    }
    let i = child_index(style, STYLE, local).unwrap();
    style.children[i].as_element_mut().unwrap()
}

/// An attribute to set: (qualified name, namespace, value).
pub type Prop = (String, Ns, String);

fn p(name: &str, ns: Ns, v: impl Into<String>) -> Prop {
    (name.to_string(), ns, v.into())
}

fn pt(v: f64) -> String {
    let r = (v * 100.0).round() / 100.0;
    format!("{r}pt")
}

/// docu's character properties as `style:text-properties` attributes; the fonts named, to be
/// declared.
pub fn text_props(pr: &Props) -> Result<(Vec<Prop>, Vec<String>)> {
    let mut v = Vec::new();
    let mut fonts = Vec::new();
    let three = |v: &mut Vec<Prop>, fo_name: &str, base: &str, val: &str| {
        v.push(p(fo_name, if fo_name.starts_with("fo:") { FO } else { STYLE }, val));
        v.push(p(&format!("style:{base}-asian"), STYLE, val));
        v.push(p(&format!("style:{base}-complex"), STYLE, val));
    };
    if let Some(b) = pr.bold {
        three(&mut v, "fo:font-weight", "font-weight", if b { "bold" } else { "normal" });
    }
    if let Some(i) = pr.italic {
        three(&mut v, "fo:font-style", "font-style", if i { "italic" } else { "normal" });
    }
    if let Some(u) = &pr.underline {
        match u.as_str() {
            "none" | "false" => v.push(p("style:text-underline-style", STYLE, "none")),
            kind => {
                let (style, typ) = match kind {
                    "double" => ("solid", "double"),
                    "wave" | "wavy" => ("wave", "single"),
                    "dotted" | "dot" => ("dotted", "single"),
                    "dash" | "dashed" => ("dash", "single"),
                    _ => ("solid", "single"),
                };
                v.push(p("style:text-underline-style", STYLE, style));
                v.push(p("style:text-underline-width", STYLE, "auto"));
                v.push(p("style:text-underline-color", STYLE, "font-color"));
                if typ == "double" {
                    v.push(p("style:text-underline-type", STYLE, "double"));
                }
            }
        }
    }
    if let Some(s) = pr.strike {
        v.push(p("style:text-line-through-style", STYLE, if s { "solid" } else { "none" }));
    }
    if pr.dstrike == Some(true) {
        v.push(p("style:text-line-through-style", STYLE, "solid"));
        v.push(p("style:text-line-through-type", STYLE, "double"));
    }
    match &pr.color {
        Some(Color::Rgb(h)) => v.push(p("fo:color", FO, format!("#{}", h.to_ascii_lowercase()))),
        Some(_) => v.push(p("style:use-window-font-color", STYLE, "true")),
        None => {}
    }
    if let Some(sz) = pr.size {
        three(&mut v, "fo:font-size", "font-size", &pt(sz));
    }
    if let Some(f) = &pr.font {
        fonts.push(f.clone());
        v.push(p("style:font-name", STYLE, f.clone()));
        v.push(p("style:font-name-asian", STYLE, f.clone()));
        v.push(p("style:font-name-complex", STYLE, f.clone()));
    }
    if let Some(f) = &pr.font_latin {
        fonts.push(f.clone());
        v.push(p("style:font-name", STYLE, f.clone()));
    }
    if let Some(f) = &pr.font_ea {
        fonts.push(f.clone());
        v.push(p("style:font-name-asian", STYLE, f.clone()));
    }
    if let Some(f) = &pr.font_cs {
        fonts.push(f.clone());
        v.push(p("style:font-name-complex", STYLE, f.clone()));
    }
    match pr.highlight.as_ref().or(pr.shade.as_ref()) {
        Some(Color::Rgb(h)) => v.push(p("fo:background-color", FO, format!("#{}", h.to_ascii_lowercase()))),
        Some(_) => v.push(p("fo:background-color", FO, "transparent")),
        None => {}
    }
    match pr.vert {
        Some(Vert::Super) => v.push(p("style:text-position", STYLE, "super 58%")),
        Some(Vert::Sub) => v.push(p("style:text-position", STYLE, "sub 58%")),
        Some(Vert::Baseline) => v.push(p("style:text-position", STYLE, "0% 100%")),
        None => {}
    }
    if let Some(c) = pr.caps {
        v.push(p("fo:text-transform", FO, if c { "uppercase" } else { "none" }));
    }
    if let Some(c) = pr.small_caps {
        v.push(p("fo:font-variant", FO, if c { "small-caps" } else { "normal" }));
    }
    if let Some(h) = pr.hidden {
        v.push(p("text:display", TEXT, if h { "none" } else { "true" }));
    }
    if let Some(s) = pr.letter_spacing {
        v.push(p("fo:letter-spacing", FO, pt(s)));
    }
    if let Some(l) = &pr.lang {
        let (lang, country) = l.split_once('-').unwrap_or((l, ""));
        let asian = matches!(lang, "ko" | "ja" | "zh");
        let base = if asian { "asian" } else { "" };
        if base.is_empty() {
            v.push(p("fo:language", FO, lang));
            if !country.is_empty() {
                v.push(p("fo:country", FO, country));
            }
        } else {
            v.push(p("style:language-asian", STYLE, lang));
            if !country.is_empty() {
                v.push(p("style:country-asian", STYLE, country));
            }
        }
    }
    Ok((v, fonts))
}

/// docu's paragraph properties as `style:paragraph-properties` attributes.
pub fn para_props(pr: &Props) -> Result<Vec<Prop>> {
    let mut v = Vec::new();
    if let Some(a) = &pr.align {
        let val = match a.as_str() {
            "left" | "start" => "start",
            "right" | "end" => "end",
            "center" | "centre" => "center",
            "justify" | "both" | "distribute" => "justify",
            other => return Err(err(format!("align={other}: left, center, right or justify"))),
        };
        v.push(p("fo:text-align", FO, val));
    }
    if let Some(x) = pr.indent_left {
        v.push(p("fo:margin-left", FO, pt(x)));
    }
    if let Some(x) = pr.indent_right {
        v.push(p("fo:margin-right", FO, pt(x)));
    }
    if let Some(x) = pr.indent_first {
        v.push(p("fo:text-indent", FO, pt(x)));
    }
    if let Some(x) = pr.indent_hanging {
        v.push(p("fo:text-indent", FO, pt(-x)));
    }
    if let Some(x) = pr.space_before {
        v.push(p("fo:margin-top", FO, pt(x)));
    }
    if let Some(x) = pr.space_after {
        v.push(p("fo:margin-bottom", FO, pt(x)));
    }
    match &pr.line {
        Some(LineSpacing::Multiple(m)) => v.push(p("fo:line-height", FO, format!("{}%", (m * 100.0).round()))),
        Some(LineSpacing::Exact(x)) => v.push(p("fo:line-height", FO, pt(*x))),
        Some(LineSpacing::AtLeast(x)) => v.push(p("style:line-height-at-least", STYLE, pt(*x))),
        None => {}
    }
    if let Some(b) = pr.keep_next {
        v.push(p("fo:keep-with-next", FO, if b { "always" } else { "auto" }));
    }
    if let Some(b) = pr.keep_lines {
        v.push(p("fo:keep-together", FO, if b { "always" } else { "auto" }));
    }
    if let Some(b) = pr.page_break_before {
        v.push(p("fo:break-before", FO, if b { "page" } else { "auto" }));
    }
    Ok(v)
}

/// Makes the parts' `office:font-face-decls` and `office:automatic-styles` when they are missing,
/// before an edit takes paths into the parts (making them later would move what follows).
pub fn ensure_style_containers(pkg: &mut Pkg) {
    for part in [Part::Content, Part::Styles] {
        let missing = {
            let root = pkg.root(part);
            child_index_missing(root)
        };
        if missing {
            let root = pkg.root_mut(part);
            if child_index(root, OFFICE, "font-face-decls").is_none() {
                let at = root
                    .children
                    .iter()
                    .position(|n| n.as_element().map(|e| e.is(OFFICE, "styles") || e.is(OFFICE, "automatic-styles") || e.is(OFFICE, "master-styles") || e.is(OFFICE, "body")).unwrap_or(false))
                    .unwrap_or(root.children.len());
                root.children.insert(at, Node::Element(Element::new("office:font-face-decls", OFFICE)));
            }
            automatic_styles(root);
        }
    }
}

fn child_index_missing(root: &Element) -> bool {
    child_index(root, OFFICE, "font-face-decls").is_none() || child_index(root, OFFICE, "automatic-styles").is_none()
}

/// Declares fonts a style names (`office:font-face-decls`), in the part using them.
pub fn declare_fonts(root: &mut Element, fonts: &[String]) {
    if fonts.is_empty() {
        return;
    }
    if child_index(root, OFFICE, "font-face-decls").is_none() {
        let at = root
            .children
            .iter()
            .position(|n| n.as_element().map(|e| e.is(OFFICE, "styles") || e.is(OFFICE, "automatic-styles") || e.is(OFFICE, "master-styles") || e.is(OFFICE, "body")).unwrap_or(false))
            .unwrap_or(root.children.len());
        root.children.insert(at, Node::Element(Element::new("office:font-face-decls", OFFICE)));
    }
    let i = child_index(root, OFFICE, "font-face-decls").unwrap();
    let decls = root.children[i].as_element_mut().unwrap();
    for f in fonts {
        if decls.elements().any(|d| d.attr_ns(STYLE, "name") == Some(f.as_str())) {
            continue;
        }
        let mut d = Element::new("style:font-face", STYLE);
        d.set_attr("style:name", STYLE, f);
        let family = if f.contains(' ') { format!("'{f}'") } else { f.clone() };
        d.set_attr("svg:font-family", SVG, &family);
        decls.push(d);
    }
}

/// A free style name with this prefix (`T3`) in a part's automatic styles.
fn free_name(auto: &Element, prefix: &str) -> String {
    let used: std::collections::HashSet<&str> = auto.elements().filter_map(|s| s.attr_ns(STYLE, "name")).collect();
    let mut n = auto.elements().filter_map(|s| s.attr_ns(STYLE, "name")?.strip_prefix(prefix)?.parse::<u32>().ok()).max().unwrap_or(0) + 1;
    loop {
        let name = format!("{prefix}{n}");
        if !used.contains(name.as_str()) {
            return name;
        }
        n += 1;
    }
}

/// The signature of a style for reuse: parent, attributes and properties (names sorted).
fn signature(s: &Element) -> String {
    let mut attrs: Vec<String> = s.attrs().iter().filter(|a| !(a.ns == STYLE && a.local() == "name")).map(|a| format!("{}={}", a.name, a.value)).collect();
    attrs.sort();
    let mut kids: Vec<String> = s
        .elements()
        .map(|c| {
            let mut a: Vec<String> = c.attrs().iter().map(|a| format!("{}={}", a.name, a.value)).collect();
            a.sort();
            let inner: String = c.elements().map(|g| g.to_xml()).collect();
            format!("{}[{}]{}", c.name(), a.join(","), inner)
        })
        .collect();
    kids.sort();
    format!("{}|{}", attrs.join(","), kids.join(";"))
}

/// An automatic style of `family` like `base` (an automatic style is copied; a named one becomes
/// the parent) with `props` set on its `prop_el` element (and `set` attributes on the style);
/// an equal automatic style already there is reused. Returns its name.
#[allow(clippy::too_many_arguments)]
pub fn derive_style(pkg: &mut Pkg, part: Part, family: &str, prefix: &str, base: Option<&str>, prop_el: &str, props: &[Prop], extra: &[(&str, &[Prop])]) -> String {
    let mut st = match base.and_then(|b| find_style(pkg, part, family, b).map(|s| (b, s.clone()))) {
        Some((b, s)) if is_automatic(pkg, part, family, b) => s,
        Some((b, _)) => {
            let mut s = Element::new("style:style", STYLE);
            s.set_attr("style:name", STYLE, "");
            s.set_attr("style:family", STYLE, family);
            s.set_attr("style:parent-style-name", STYLE, b);
            s
        }
        None => {
            let mut s = Element::new("style:style", STYLE);
            s.set_attr("style:name", STYLE, "");
            s.set_attr("style:family", STYLE, family);
            if let Some(b) = base {
                // A style named but not defined: keep it as the parent.
                s.set_attr("style:parent-style-name", STYLE, b);
            }
            s
        }
    };
    if !props.is_empty() {
        let el = props_el(&mut st, prop_el);
        for (n, ns, v) in props {
            el.set_attr(n, *ns, v);
        }
    }
    for (local, ps) in extra {
        if ps.is_empty() {
            continue;
        }
        let el = props_el(&mut st, local);
        for (n, ns, v) in ps.iter() {
            el.set_attr(n, *ns, v);
        }
    }
    add_style(pkg, part, family, prefix, st)
}

/// Puts an automatic style (its name ignored) into a part: an equal one already there is reused,
/// else it goes after the last of its family with a free name. Returns the name.
pub fn add_style(pkg: &mut Pkg, part: Part, family: &str, prefix: &str, mut st: Element) -> String {
    st.set_attr("style:name", STYLE, "");
    let sig = signature(&st);
    let root = pkg.root_mut(part);
    let auto = automatic_styles(root);
    if let Some(found) = auto.elements().find(|s| s.is(STYLE, "style") && s.attr_ns(STYLE, "family") == Some(family) && signature(&{
        let mut c = (*s).clone();
        c.set_attr("style:name", STYLE, "");
        c
    }) == sig)
    {
        return found.attr_ns(STYLE, "name").unwrap_or_default().to_string();
    }
    let name = free_name(auto, prefix);
    st.set_attr("style:name", STYLE, &name);
    let at = auto
        .children
        .iter()
        .rposition(|n| n.as_element().map(|e| e.is(STYLE, "style") && e.attr_ns(STYLE, "family") == Some(family)).unwrap_or(false))
        .map(|i| i + 1)
        .unwrap_or(auto.children.len());
    auto.children.insert(at, Node::Element(st));
    name
}

/// A named style by its name or display name (`Heading 1`, `Heading_20_1`).
pub fn named_style(pkg: &Pkg, family: &str, want: &str) -> Option<String> {
    let root = pkg.root(pkg.styles_part());
    let styles = root.child(OFFICE, "styles")?;
    let norm = |s: &str| s.to_lowercase().replace(['_', ' '], "").replace("20", "");
    let w = norm(want);
    styles
        .elements()
        .filter(|s| s.is(STYLE, "style") && s.attr_ns(STYLE, "family") == Some(family))
        .find(|s| s.attr_ns(STYLE, "name") == Some(want) || s.attr_ns(STYLE, "display-name").map(|d| d.eq_ignore_ascii_case(want)).unwrap_or(false))
        .or_else(|| styles.elements().filter(|s| s.is(STYLE, "style") && s.attr_ns(STYLE, "family") == Some(family)).find(|s| s.attr_ns(STYLE, "display-name").or(s.attr_ns(STYLE, "name")).map(|n| norm(n) == w).unwrap_or(false)))
        .and_then(|s| s.attr_ns(STYLE, "name").map(str::to_string))
}

/// How a style is called for people: its display name, or its name with ODF's escapes undone.
pub fn display_name(pkg: &Pkg, part: Part, family: &str, name: &str) -> String {
    if let Some(s) = find_style(pkg, part, family, name) {
        if let Some(d) = s.attr_ns(STYLE, "display-name") {
            return d.to_string();
        }
        // An automatic style shows as its parent.
        if is_automatic(pkg, part, family, name) {
            if let Some(par) = s.attr_ns(STYLE, "parent-style-name") {
                return display_name(pkg, part, family, par);
            }
        }
    }
    unescape_name(name)
}

/// `Heading_20_1` → `Heading 1`.
pub fn unescape_name(n: &str) -> String {
    let mut out = String::new();
    let mut rest = n;
    while let Some(i) = rest.find('_') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find('_') {
            Some(j) if j > 0 && j <= 4 && u32::from_str_radix(&after[..j], 16).is_ok() => {
                if let Some(c) = char::from_u32(u32::from_str_radix(&after[..j], 16).unwrap()) {
                    out.push(c);
                }
                rest = &after[j + 1..];
            }
            _ => {
                out.push('_');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The text properties in effect for a text style and its parents (closest first wins), as
/// docu's property words.
pub fn text_style_summary(pkg: &Pkg, part: Part, family: &str, name: Option<&str>) -> Vec<String> {
    let mut attrs: Vec<(String, String)> = Vec::new();
    let mut cur = name.map(str::to_string);
    let mut guard = 0;
    while let Some(n) = cur.take() {
        guard += 1;
        if guard > 20 {
            break;
        }
        let Some(s) = find_style(pkg, part, family, &n) else { break };
        if let Some(tp) = s.child(STYLE, "text-properties") {
            for a in tp.attrs() {
                if !attrs.iter().any(|(k, _)| *k == a.name) {
                    attrs.push((a.name.clone(), a.value.clone()));
                }
            }
        }
        cur = s.attr_ns(STYLE, "parent-style-name").map(str::to_string);
    }
    summarize_text_attrs(&attrs)
}

pub fn summarize_text_attrs(attrs: &[(String, String)]) -> Vec<String> {
    let get = |k: &str| attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    let mut v = Vec::new();
    if get("fo:font-weight").map(|w| w == "bold" || w.parse::<u32>().map(|n| n >= 600).unwrap_or(false)).unwrap_or(false) {
        v.push("bold".into());
    }
    if matches!(get("fo:font-style"), Some("italic") | Some("oblique")) {
        v.push("italic".into());
    }
    if get("style:text-underline-style").map(|u| u != "none").unwrap_or(false) {
        v.push("underline".into());
    }
    if get("style:text-line-through-style").map(|u| u != "none").unwrap_or(false) {
        v.push("strike".into());
    }
    if let Some(pos) = get("style:text-position") {
        if pos.starts_with("super") || pos.starts_with('3') {
            v.push("super".into());
        } else if pos.starts_with("sub") || pos.starts_with('-') {
            v.push("sub".into());
        }
    }
    if let Some(s) = get("fo:font-size") {
        v.push(format!("size={s}"));
    }
    if let Some(c) = get("fo:color") {
        v.push(format!("color={}", c.trim_start_matches('#').to_ascii_uppercase()));
    }
    if let Some(c) = get("fo:background-color").filter(|c| *c != "transparent") {
        v.push(format!("highlight={}", c.trim_start_matches('#').to_ascii_uppercase()));
    }
    if let Some(f) = get("style:font-name") {
        v.push(format!("font={f:?}"));
    }
    if let Some(f) = get("style:font-name-asian").filter(|f| Some(*f) != get("style:font-name")) {
        v.push(format!("font.ea={f:?}"));
    }
    v
}

// ── tables ───────────────────────────────────────────────────────────────────────────────────

/// A cell of a table: where its element is, the grid position of its first repeat, how many
/// times it repeats, and whether it is covered by a merged cell.
#[derive(Clone, Debug)]
pub struct GCell {
    pub path: Vec<usize>,
    pub col: u32,
    pub count: u32,
    pub covered: bool,
    pub span: (u32, u32),
}

#[derive(Clone, Debug)]
pub struct GRow {
    pub path: Vec<usize>,
    pub row: u32,
    pub count: u32,
    pub cells: Vec<GCell>,
}

/// The rows and cells of a `table:table` (paths relative to the table), repeats kept as they are.
pub fn grid(table: &Element) -> Vec<GRow> {
    let mut rows = Vec::new();
    let mut r = 0u32;
    let mut path = Vec::new();
    rows_in(table, &mut path, &mut rows, &mut r);
    rows
}

fn rows_in(e: &Element, path: &mut Vec<usize>, rows: &mut Vec<GRow>, r: &mut u32) {
    for (i, n) in e.children.iter().enumerate() {
        let Node::Element(c) = n else { continue };
        if c.ns() != TABLE {
            continue;
        }
        path.push(i);
        match c.local() {
            "table-row" => {
                let count: u32 = c.attr_ns(TABLE, "number-rows-repeated").and_then(|v| v.parse().ok()).unwrap_or(1).max(1);
                let mut cells = Vec::new();
                let mut col = 0u32;
                for (j, cn) in c.children.iter().enumerate() {
                    let Node::Element(ce) = cn else { continue };
                    if !(ce.is(TABLE, "table-cell") || ce.is(TABLE, "covered-table-cell")) {
                        continue;
                    }
                    let k: u32 = ce.attr_ns(TABLE, "number-columns-repeated").and_then(|v| v.parse().ok()).unwrap_or(1).max(1);
                    let span = (
                        ce.attr_ns(TABLE, "number-rows-spanned").and_then(|v| v.parse().ok()).unwrap_or(1).max(1),
                        ce.attr_ns(TABLE, "number-columns-spanned").and_then(|v| v.parse().ok()).unwrap_or(1).max(1),
                    );
                    cells.push(GCell { path: vec![j], col, count: k, covered: ce.is(TABLE, "covered-table-cell"), span });
                    col = col.saturating_add(k);
                }
                rows.push(GRow { path: path.clone(), row: *r, count, cells });
                *r = r.saturating_add(count);
            }
            "table-header-rows" | "table-rows" | "table-row-group" => rows_in(c, path, rows, r),
            _ => {}
        }
        path.pop();
    }
}

/// The columns of a table: (path, first column, count) of each `table:table-column`.
pub fn columns(table: &Element) -> Vec<(Vec<usize>, u32, u32)> {
    let mut out = Vec::new();
    let mut c = 0u32;
    fn walk(e: &Element, path: &mut Vec<usize>, out: &mut Vec<(Vec<usize>, u32, u32)>, c: &mut u32) {
        for (i, n) in e.children.iter().enumerate() {
            let Node::Element(x) = n else { continue };
            if x.ns() != TABLE {
                continue;
            }
            path.push(i);
            match x.local() {
                "table-column" => {
                    let k: u32 = x.attr_ns(TABLE, "number-columns-repeated").and_then(|v| v.parse().ok()).unwrap_or(1).max(1);
                    out.push((path.clone(), *c, k));
                    *c = c.saturating_add(k);
                }
                "table-columns" | "table-header-columns" | "table-column-group" => walk(x, path, out, c),
                _ => {}
            }
            path.pop();
        }
    }
    walk(table, &mut Vec::new(), &mut out, &mut c);
    out
}

/// Splits a repeated element (`attr` its repeat count) at `pos` within its repeats: the element
/// at `idx` of `parent` becomes up to three (before, the one, after). Returns the index of the
/// one at `pos`.
fn split_repeat(parent: &mut Element, idx: usize, pos: u32, count: u32, attr: &str) -> usize {
    if count <= 1 {
        return idx;
    }
    let Node::Element(el) = parent.children.remove(idx) else { unreachable!() };
    let with = |n: u32| {
        let mut e = el.clone();
        if n <= 1 {
            e.remove_attr(TABLE, attr);
        } else {
            let q = e.qualify(attr);
            let q = if q.starts_with("table:") { q } else { format!("table:{attr}") };
            e.set_attr(&q, TABLE, &n.to_string());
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
    parent.children.splice(idx..idx, parts);
    at
}

/// The path (relative to the table) of the cell element at (row, col), splitting row and cell
/// repeats so that it is an element of its own; cells and rows are added when the table is
/// shorter. None when the cell is covered by a merge.
pub fn materialize(table: &mut Element, row: u32, col: u32) -> Option<Vec<usize>> {
    let rows = grid(table);
    let rinfo = match rows.iter().find(|r| row >= r.row && row < r.row + r.count) {
        Some(r) => r.clone(),
        None => {
            // Past the last row: add empty rows (in the last row container).
            let last = rows.last().cloned();
            let (cont, after) = match &last {
                Some(l) => (l.path[..l.path.len() - 1].to_vec(), *l.path.last().unwrap() + 1),
                None => (Vec::new(), table.children.len()),
            };
            let next = last.as_ref().map(|l| l.row + l.count).unwrap_or(0);
            let host = at_mut(table, &cont)?;
            let mut insert_at = after;
            for _ in next..=row {
                let mut r = Element::new("table:table-row", TABLE);
                r.push(Element::new("table:table-cell", TABLE));
                host.children.insert(insert_at, Node::Element(r));
                insert_at += 1;
            }
            return materialize(table, row, col);
        }
    };
    let (ridx, rparent) = rinfo.path.split_last().unwrap();
    let host = at_mut(table, rparent)?;
    let new_ridx = split_repeat(host, *ridx, row - rinfo.row, rinfo.count, "number-rows-repeated");
    let mut rpath = rparent.to_vec();
    rpath.push(new_ridx);
    let rowel = at_mut(table, &rpath)?;
    // The cell.
    let mut c0 = 0u32;
    let mut found = None;
    for (j, n) in rowel.children.iter().enumerate() {
        let Node::Element(ce) = n else { continue };
        if !(ce.is(TABLE, "table-cell") || ce.is(TABLE, "covered-table-cell")) {
            continue;
        }
        let k: u32 = ce.attr_ns(TABLE, "number-columns-repeated").and_then(|v| v.parse().ok()).unwrap_or(1).max(1);
        if col >= c0 && col < c0 + k {
            found = Some((j, col - c0, k, ce.is(TABLE, "covered-table-cell")));
            break;
        }
        c0 = c0.saturating_add(k);
    }
    match found {
        Some((_, _, _, true)) => None,
        Some((j, off, k, false)) => {
            let at = split_repeat(rowel, j, off, k, "number-columns-repeated");
            let mut p = rpath;
            p.push(at);
            Some(p)
        }
        None => {
            // Past the row's last cell.
            for _ in c0..=col {
                rowel.push(Element::new("table:table-cell", TABLE));
            }
            let at = rowel.children.len() - 1;
            let mut p = rpath;
            p.push(at);
            Some(p)
        }
    }
}

// ── formulas ─────────────────────────────────────────────────────────────────────────────────

/// An OpenFormula reference (`.A1`, `$Sheet2.A1`, `'My sheet'.$B$2`) in Excel's form.
fn ref_to_excel(r: &str) -> String {
    let r = r.trim();
    // Split "sheet.cell" at the last '.' outside quotes.
    let mut in_q = false;
    let mut dot = None;
    for (i, c) in r.char_indices() {
        match c {
            '\'' => in_q = !in_q,
            '.' if !in_q => dot = Some(i),
            _ => {}
        }
    }
    match dot {
        Some(0) => r[1..].to_string(),
        Some(i) => {
            let sheet = r[..i].trim_start_matches('$');
            let sheet = if let Some(s) = sheet.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) { s.replace("''", "'") } else { sheet.to_string() };
            format!("{}!{}", crate::formula::quote_sheet(&sheet), &r[i + 1..])
        }
        None => r.to_string(),
    }
}

/// `of:=SUM([.B2:.C2])` → `SUM(B2:C2)`; None when it is not OpenFormula.
pub fn formula_from_odf(f: &str) -> Option<String> {
    let body = f.strip_prefix("of:").or_else(|| f.strip_prefix("oooc:")).unwrap_or(f);
    let body = body.strip_prefix('=').unwrap_or(body);
    let mut out = String::new();
    let mut chars = body.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                out.push('"');
                while let Some(d) = chars.next() {
                    out.push(d);
                    if d == '"' {
                        if chars.peek() == Some(&'"') {
                            out.push(chars.next().unwrap());
                            continue;
                        }
                        break;
                    }
                }
            }
            '[' => {
                let mut inner = String::new();
                let mut in_q = false;
                for d in chars.by_ref() {
                    if d == '\'' {
                        in_q = !in_q;
                    }
                    if d == ']' && !in_q {
                        break;
                    }
                    inner.push(d);
                }
                match inner.split_once(':') {
                    Some((x, y)) if !y.contains('\'') || y.starts_with('.') || y.starts_with('$') || y.starts_with('\'') => {
                        let a = ref_to_excel(x);
                        let b = ref_to_excel(y);
                        // A range on one sheet: the sheet once.
                        let b = match (a.split_once('!'), b.split_once('!')) {
                            (Some((sa, _)), Some((sb, cb))) if sa == sb => cb.to_string(),
                            _ => b,
                        };
                        out.push_str(&format!("{a}:{b}"));
                    }
                    _ => out.push_str(&ref_to_excel(&inner)),
                }
            }
            ';' => out.push(','),
            '~' => out.push(','),
            c => out.push(c),
        }
    }
    Some(out)
}

/// `SUM(B2:C2)` → `of:=SUM([.B2:.C2])`.
pub fn formula_to_odf(f: &str) -> String {
    let f = f.trim().strip_prefix('=').unwrap_or(f.trim());
    let Ok(toks) = crate::formula::tokenize(f) else { return format!("of:={f}") };
    let mut out = String::new();
    let mut last = 0;
    for t in &toks {
        out.push_str(&f[last..t.start]);
        let src = &f[t.start..t.end];
        match &t.kind {
            crate::formula::TokKind::Area(a) => {
                let sheet = |s: &Option<String>| match s {
                    Some(s) => {
                        let q = if s.chars().all(|c| c.is_alphanumeric() || c == '_') { s.clone() } else { format!("'{}'", s.replace('\'', "''")) };
                        format!("${q}")
                    }
                    None => String::new(),
                };
                let cell = |c: &crate::formula::CellRef| format!("{}{}{}{}", if c.abs_col { "$" } else { "" }, crate::formula::col_name(c.col), if c.abs_row { "$" } else { "" }, c.row + 1);
                let s = sheet(&a.sheet);
                match a.whole {
                    Some('c') => out.push_str(&format!("[{s}.{}{}:{s}.{}{}]", if a.a.abs_col { "$" } else { "" }, crate::formula::col_name(a.a.col), if a.b.abs_col { "$" } else { "" }, crate::formula::col_name(a.b.col))),
                    Some(_) => out.push_str(&format!("[{s}.{}:{s}.{}]", a.a.row + 1, a.b.row + 1)),
                    None if a.single() => out.push_str(&format!("[{s}.{}]", cell(&a.a))),
                    None => out.push_str(&format!("[{s}.{}:{s}.{}]", cell(&a.a), cell(&a.b))),
                }
            }
            crate::formula::TokKind::Comma => out.push(';'),
            _ => out.push_str(src),
        }
        last = t.end;
    }
    out.push_str(&f[last..]);
    format!("of:={out}")
}

// ── number styles ────────────────────────────────────────────────────────────────────────────

/// An ODF data style (`number:number-style`, `number:date-style`, …) as an Excel format code.
pub fn data_style_code(style: &Element) -> String {
    let mut code = String::new();
    let num = |e: &Element| -> String {
        let dec: usize = e.attr_ns(NUMBER, "decimal-places").and_then(|v| v.parse().ok()).unwrap_or(0);
        let mind: usize = e.attr_ns(NUMBER, "min-decimal-places").and_then(|v| v.parse().ok()).unwrap_or(dec);
        let minint: usize = e.attr_ns(NUMBER, "min-integer-digits").and_then(|v| v.parse().ok()).unwrap_or(1);
        let group = e.attr_ns(NUMBER, "grouping") == Some("true");
        let mut s = String::new();
        if group {
            s.push_str(if minint > 1 { "#,##" } else { "#,##" });
            s.push_str(&"0".repeat(minint.max(1)));
        } else {
            s.push_str(&"0".repeat(minint.max(1)));
        }
        if dec > 0 {
            s.push('.');
            s.push_str(&"0".repeat(mind));
            s.push_str(&"#".repeat(dec - mind.min(dec)));
        }
        s
    };
    for c in style.elements() {
        if c.ns() != NUMBER {
            if c.is(STYLE, "text-properties") || c.is(STYLE, "map") {
                continue;
            }
            continue;
        }
        match c.local() {
            "number" => code.push_str(&num(c)),
            "scientific-number" => {
                code.push_str(&num(c));
                code.push_str("E+");
                code.push_str(&"0".repeat(c.attr_ns(NUMBER, "min-exponent-digits").and_then(|v| v.parse().ok()).unwrap_or(2)));
            }
            "fraction" => code.push_str("# ?/?"),
            "text" => {
                let t = c.text();
                if style.is(NUMBER, "percentage-style") && t == "%" {
                    code.push('%');
                } else if t.chars().all(|ch| "-/:., ".contains(ch)) {
                    code.push_str(&t);
                } else {
                    code.push_str(&format!("\"{}\"", t.replace('"', "")));
                }
            }
            "currency-symbol" => code.push_str(&format!("\"{}\"", c.text())),
            "year" => code.push_str(if c.attr_ns(NUMBER, "style") == Some("long") { "yyyy" } else { "yy" }),
            "month" => {
                let long = c.attr_ns(NUMBER, "style") == Some("long");
                code.push_str(match (c.attr_ns(NUMBER, "textual") == Some("true"), long) {
                    (true, true) => "mmmm",
                    (true, false) => "mmm",
                    (false, true) => "mm",
                    (false, false) => "m",
                })
            }
            "day" => code.push_str(if c.attr_ns(NUMBER, "style") == Some("long") { "dd" } else { "d" }),
            "day-of-week" => code.push_str(if c.attr_ns(NUMBER, "style") == Some("long") { "dddd" } else { "ddd" }),
            "hours" => code.push_str(if c.attr_ns(NUMBER, "style") == Some("long") { "hh" } else { "h" }),
            "minutes" => code.push_str(if c.attr_ns(NUMBER, "style") == Some("long") { "mm" } else { "m" }),
            "seconds" => {
                code.push_str(if c.attr_ns(NUMBER, "style") == Some("long") { "ss" } else { "s" });
                if let Some(d) = c.attr_ns(NUMBER, "decimal-places").and_then(|v| v.parse::<usize>().ok()).filter(|d| *d > 0) {
                    code.push('.');
                    code.push_str(&"0".repeat(d));
                }
            }
            "am-pm" => code.push_str("AM/PM"),
            "boolean" => code.push_str("TRUE/FALSE"),
            "text-content" => code.push('@'),
            _ => {}
        }
    }
    if code.is_empty() {
        "General".into()
    } else {
        code
    }
}

/// An Excel format code as an ODF data style element named `name` (the common codes: numbers
/// with decimals and grouping, percentages, scientific, dates and times, literal text around).
pub fn data_style_from_code(code: &str, name: &str) -> Result<Element> {
    let c = code.split(';').next().unwrap_or(code).trim();
    let lc = c.to_ascii_lowercase();
    let is_date = crate::numfmt::is_date(c);
    let kind = if is_date {
        if lc.contains('y') || lc.contains('d') || (lc.contains('m') && !lc.contains('h') && !lc.contains('s')) {
            "date-style"
        } else {
            "time-style"
        }
    } else if c.contains('%') {
        "percentage-style"
    } else if c == "@" {
        "text-style"
    } else {
        "number-style"
    };
    let mut st = Element::new(&format!("number:{kind}"), NUMBER);
    st.set_attr("style:name", STYLE, name);
    let text = |s: &mut Element, t: &str| {
        if t.is_empty() {
            return;
        }
        let mut e = Element::new("number:text", NUMBER);
        e.set_text(t);
        s.push(e);
    };
    if kind == "text-style" {
        st.push(Element::new("number:text-content", NUMBER));
        return Ok(st);
    }
    let chars: Vec<char> = c.chars().collect();
    let mut i = 0;
    let mut lit = String::new();
    let mut prev_hour = false;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '"' {
            i += 1;
            while i < chars.len() && chars[i] != '"' {
                lit.push(chars[i]);
                i += 1;
            }
            i += 1;
            continue;
        }
        if ch == '\\' && i + 1 < chars.len() {
            lit.push(chars[i + 1]);
            i += 2;
            continue;
        }
        if is_date {
            let run = chars[i..].iter().take_while(|&&x| x.to_ascii_lowercase() == ch.to_ascii_lowercase()).count();
            let l = ch.to_ascii_lowercase();
            if "ymdhs".contains(l) {
                text(&mut st, &lit);
                lit.clear();
                let (tag, long, textual) = match l {
                    'y' => ("year", run >= 3, false),
                    'm' if prev_hour || chars[i + run..].iter().find(|x| x.is_ascii_alphabetic()).map(|x| x.to_ascii_lowercase() == 's').unwrap_or(false) => ("minutes", run >= 2, false),
                    'm' => ("month", run == 2 || run >= 4, run >= 3),
                    'd' if run >= 3 => ("day-of-week", run >= 4, false),
                    'd' => ("day", run >= 2, false),
                    'h' => ("hours", run >= 2, false),
                    _ => ("seconds", run >= 2, false),
                };
                prev_hour = l == 'h';
                let mut e = Element::new(&format!("number:{tag}"), NUMBER);
                if long {
                    e.set_attr("number:style", NUMBER, "long");
                }
                if textual {
                    e.set_attr("number:textual", NUMBER, "true");
                }
                st.push(e);
                i += run;
                continue;
            }
            if c[c.char_indices().nth(i).map(|x| x.0).unwrap_or(0)..].to_ascii_uppercase().starts_with("AM/PM") {
                text(&mut st, &lit);
                lit.clear();
                st.push(Element::new("number:am-pm", NUMBER));
                i += 5;
                continue;
            }
            lit.push(ch);
            i += 1;
            continue;
        }
        if "0#?,.".contains(ch) {
            text(&mut st, &lit);
            lit.clear();
            let start = i;
            while i < chars.len() && "0#?,.".contains(chars[i]) {
                i += 1;
            }
            let pat: String = chars[start..i].iter().collect();
            let (int, dec) = pat.split_once('.').unwrap_or((&pat, ""));
            let sci = i < chars.len() && (chars[i] == 'E' || chars[i] == 'e');
            let mut e = Element::new(if sci { "number:scientific-number" } else { "number:number" }, NUMBER);
            let decs = dec.chars().filter(|x| *x == '0' || *x == '#' || *x == '?').count();
            e.set_attr("number:decimal-places", NUMBER, &decs.to_string());
            e.set_attr("number:min-decimal-places", NUMBER, &dec.chars().filter(|x| *x == '0').count().to_string());
            e.set_attr("number:min-integer-digits", NUMBER, &int.chars().filter(|x| *x == '0').count().to_string());
            if int.contains(',') {
                e.set_attr("number:grouping", NUMBER, "true");
            }
            if sci {
                i += 1;
                if i < chars.len() && (chars[i] == '+' || chars[i] == '-') {
                    i += 1;
                }
                let n = chars[i..].iter().take_while(|x| **x == '0').count();
                e.set_attr("number:min-exponent-digits", NUMBER, &n.max(1).to_string());
                i += n;
            }
            st.push(e);
            continue;
        }
        if ch == '%' {
            text(&mut st, &lit);
            lit.clear();
            text(&mut st, "%");
            i += 1;
            continue;
        }
        if ch == '_' || ch == '*' {
            i += 2;
            continue;
        }
        if ch == '[' {
            // [$₩-412] currency, [Red] colours: the symbol only.
            let end = chars[i..].iter().position(|x| *x == ']').map(|p| i + p).unwrap_or(chars.len());
            let inner: String = chars[i + 1..end].iter().collect();
            if let Some(sym) = inner.strip_prefix('$') {
                lit.push_str(sym.split('-').next().unwrap_or(""));
            }
            i = end + 1;
            continue;
        }
        lit.push(ch);
        i += 1;
    }
    text(&mut st, &lit);
    if !st.elements().any(|e| e.ns() == NUMBER && e.local() != "text") {
        return Err(err(format!("numfmt={code:?}: not a format this tool writes for ODF (try 0.00, #,##0, 0%, yyyy-mm-dd)")));
    }
    Ok(st)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn para(xml: &str) -> Element {
        let doc = Document::parse(&format!("<text:p xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\">{xml}</text:p>")).unwrap();
        doc.root
    }

    fn inner(e: &Element) -> String {
        let s = e.to_xml();
        let a = s.find('>').unwrap() + 1;
        let b = s.rfind("</").unwrap();
        s[a..b].to_string()
    }

    #[test]
    fn text_and_spaces() {
        let p = para("a<text:s text:c=\"2\"/>b<text:tab/>c<text:span text:style-name=\"T1\">d</text:span>");
        assert_eq!(text_of(&p), "a  b\tcd");
    }

    #[test]
    fn replace_across_spans() {
        let mut p = para("The <text:span text:style-name=\"T1\">quick</text:span> fox");
        replace_range(&mut p, 4, 9, "slow");
        assert_eq!(inner(&p), "The <text:span text:style-name=\"T1\">slow</text:span> fox");
        replace_range(&mut p, 0, 4, "");
        assert_eq!(text_of(&p), "slow fox");
        replace_range(&mut p, 4, 5, "  ");
        assert_eq!(text_of(&p), "slow  fox");
        assert!(inner(&p).contains("<text:s/>"), "{}", inner(&p));
    }

    #[test]
    fn style_part_of_span() {
        let mut p = para("x<text:span text:style-name=\"T1\">abcd</text:span>y");
        style_range(&mut p, 2, 4, &mut |old| format!("{}b", old.unwrap_or("N")));
        assert_eq!(inner(&p), "x<text:span text:style-name=\"T1\">a</text:span><text:span text:style-name=\"T1b\">bc</text:span><text:span text:style-name=\"T1\">d</text:span>y");
        let mut q = para("plain words");
        style_range(&mut q, 6, 11, &mut |_| "B".into());
        assert_eq!(inner(&q), "plain <text:span text:style-name=\"B\">words</text:span>");
    }

    #[test]
    fn formulas() {
        assert_eq!(formula_from_odf("of:=SUM([.B2:.C2])").unwrap(), "SUM(B2:C2)");
        assert_eq!(formula_from_odf("of:=[$Data.A1]+['My sheet'.$B$2]").unwrap(), "Data!A1+'My sheet'!$B$2");
        assert_eq!(formula_from_odf("of:=IF([.A1]>0;\"a;b\";1)").unwrap(), "IF(A1>0,\"a;b\",1)");
        assert_eq!(formula_to_odf("=SUM(B2:C2)*Data!A1"), "of:=SUM([.B2:.C2])*[$Data.A1]");
        assert_eq!(formula_to_odf("IF(A1>0,1,2)"), "of:=IF([.A1]>0;1;2)");
    }

    #[test]
    fn number_styles() {
        let st = data_style_from_code("#,##0.00", "N1").unwrap();
        assert_eq!(data_style_code(&st), "#,##0.00");
        let st = data_style_from_code("0%", "N2").unwrap();
        assert_eq!(data_style_code(&st), "0%");
        let st = data_style_from_code("yyyy-mm-dd", "N3").unwrap();
        assert_eq!(data_style_code(&st), "yyyy-mm-dd");
    }
}

// ── resolved styles (for conversion) ─────────────────────────────────────────────────────────

/// The attributes of one property element (`text-properties`, …) in effect for a style: its own,
/// its parents', then the family's default style (the closest wins).
pub fn resolved(pkg: &Pkg, part: Part, family: &str, name: Option<&str>, prop_el: &str) -> Vec<(String, String)> {
    resolved_with(pkg, part, family, name, prop_el, true)
}

/// As `resolved`, without the family's default style when `defaults` is false.
pub fn resolved_with(pkg: &Pkg, part: Part, family: &str, name: Option<&str>, prop_el: &str, defaults: bool) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut add = |el: Option<&Element>| {
        if let Some(pe) = el.and_then(|s| s.child(STYLE, prop_el)) {
            for a in pe.attrs() {
                if !out.iter().any(|(k, _)| *k == a.name) {
                    out.push((a.name.clone(), a.value.clone()));
                }
            }
        }
    };
    let mut cur = name.map(str::to_string);
    let mut guard = 0;
    while let Some(n) = cur.take() {
        guard += 1;
        if guard > 30 {
            break;
        }
        let s = find_style(pkg, part, family, &n);
        add(s);
        cur = s.and_then(|s| s.attr_ns(STYLE, "parent-style-name")).map(str::to_string);
    }
    if defaults {
        let def = pkg.root(pkg.styles_part()).child(OFFICE, "styles").and_then(|st| st.elements().find(|e| e.is(STYLE, "default-style") && e.attr_ns(STYLE, "family") == Some(family)));
        add(def);
    }
    out
}

pub fn get<'a>(attrs: &'a [(String, String)], k: &str) -> Option<&'a str> {
    attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
}

/// A length (`2.5cm`, `0.5in`, `12pt`, `3mm`) in points.
pub fn to_pt(v: &str) -> Option<f64> {
    let v = v.trim();
    let i = v.find(|c: char| c.is_ascii_alphabetic() || c == '%').unwrap_or(v.len());
    let n: f64 = v[..i].trim().parse().ok()?;
    Some(match &v[i..] {
        "pt" | "" => n,
        "in" | "inch" => n * 72.0,
        "cm" => n * 72.0 / 2.54,
        "mm" => n * 72.0 / 25.4,
        "pc" => n * 12.0,
        "px" => n * 0.75,
        _ => return None,
    })
}

/// A font declared in a part (`style:font-face`): its family.
pub fn font_family(pkg: &Pkg, part: Part, name: &str) -> String {
    for p in [part, pkg.styles_part()] {
        if let Some(d) = pkg.root(p).child(OFFICE, "font-face-decls") {
            if let Some(f) = d.elements().find(|f| f.attr_ns(STYLE, "name") == Some(name)) {
                if let Some(fam) = f.attr_ns(SVG, "font-family") {
                    return fam.trim_matches('\'').trim_matches('"').to_string();
                }
            }
        }
    }
    name.to_string()
}

/// `#rrggbb` → `RRGGBB` (None for transparent and the like).
pub fn hex(c: &str) -> Option<String> {
    let h = c.trim().strip_prefix('#')?;
    (h.len() == 6 && h.chars().all(|x| x.is_ascii_hexdigit())).then(|| h.to_ascii_uppercase())
}

/// A border (`0.5pt solid #000000`): width in points, style word, colour.
pub fn border(v: &str) -> Option<(f64, String, String)> {
    if v.trim() == "none" || v.trim() == "hidden" {
        return None;
    }
    let mut w = 0.5;
    let mut style = "solid".to_string();
    let mut color = "000000".to_string();
    for part in v.split_whitespace() {
        if let Some(h) = hex(part) {
            color = h;
        } else if let Some(p) = to_pt(part) {
            w = p;
        } else {
            style = part.to_string();
        }
    }
    Some((w, style, color))
}

/// The data style (Excel code) a style names, searched in both parts.
pub fn data_style_of(pkg: &Pkg, part: Part, family: &str, name: Option<&str>) -> Option<String> {
    let mut cur = name.map(str::to_string);
    let mut guard = 0;
    while let Some(n) = cur.take() {
        guard += 1;
        if guard > 20 {
            break;
        }
        let s = find_style(pkg, part, family, &n)?;
        if let Some(ds) = s.attr_ns(STYLE, "data-style-name") {
            for p in [part, pkg.styles_part()] {
                for holder in ["automatic-styles", "styles"] {
                    if let Some(h) = pkg.root(p).child(OFFICE, holder) {
                        if let Some(d) = h.elements().find(|e| e.ns() == NUMBER && e.attr_ns(STYLE, "name") == Some(ds)) {
                            return Some(data_style_code(d));
                        }
                    }
                }
            }
            return None;
        }
        cur = s.attr_ns(STYLE, "parent-style-name").map(str::to_string);
    }
    None
}

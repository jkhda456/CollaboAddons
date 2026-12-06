//! Boxes from styled HTML, laid out: block flow (with margin collapsing), flexbox, grid,
//! absolute and relative positioning, floats (Taffy's algorithms, which follow the CSS
//! specifications), tables (as a grid of cells, columns shared out by their content), and
//! inline text broken into lines with real font metrics. Every box ends with its place on the
//! page in CSS px.

use super::html::{Dom, Kind as DKind};
use super::measure::{self, Atom, Measurer};
use super::style::{self, Calc, Color, Display, GridLine, Len, Position, Style, Styles, Theme, Track, TrackItem};
use std::rc::Rc;
use taffy as tf;
use tf::{CacheTree, LayoutPartialTree, NodeId, TraversePartialTree};

#[derive(Clone, Debug)]
pub enum Item {
    Text { text: String, style: Rc<Style>, deco: Vec<String>, link: Option<String>, mark: Option<Color>, el: Option<usize> },
    Br { style: Rc<Style> },
}

#[derive(Clone, Debug, Default)]
pub struct Inline {
    pub items: Vec<Item>,
    pub atoms: Vec<Atom>,
    pub lines: Vec<measure::Line>,
    pub strut: f32,
}

impl Inline {
    pub fn text(&self) -> String {
        let mut s = String::new();
        for it in &self.items {
            match it {
                Item::Text { text, .. } => s.push_str(text),
                Item::Br { .. } => s.push('\n'),
            }
        }
        s
    }
    pub fn is_blank(&self) -> bool {
        self.items.iter().all(|i| match i {
            Item::Text { text, .. } => text.trim().is_empty(),
            Item::Br { .. } => false,
        })
    }
}

#[derive(Clone, Debug)]
pub struct Pic {
    pub src: String,
    pub natural: Option<(f32, f32)>,
    /// An inline `<svg>`, its source.
    pub svg: Option<String>,
    pub alt: String,
}

#[derive(Clone, Debug)]
pub enum BoxKind {
    Block,
    Flex,
    Grid,
    Table { cols: usize, rows: usize, collapse: bool },
    Text(Inline),
    Image(Pic),
}

#[derive(Clone, Debug)]
pub struct Marker {
    pub kind: String,
    pub index: i64,
    pub level: usize,
}

#[derive(Clone, Debug)]
pub struct Cell {
    pub row: usize,
    pub col: usize,
    pub rowspan: usize,
    pub colspan: usize,
    pub tr: Option<usize>,
    pub header: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub struct LBox {
    pub el: Option<usize>,
    pub pseudo: Option<&'static str>,
    pub style: Rc<Style>,
    pub kind: BoxKind,
    pub children: Vec<usize>,
    pub parent: Option<usize>,
    pub marker: Option<Marker>,
    pub cell: Option<Cell>,
    /// The border box, page coordinates, px.
    pub rect: Rect,
    pub border: [f32; 4],
    pub padding: [f32; 4],
    pub margin: [f32; 4],
    ts: tf::Style,
    cache: tf::Cache,
    layout: tf::Layout,
    hoisted: Vec<NodeId>,
}

impl LBox {
    pub fn content(&self) -> Rect {
        let r = self.rect;
        let (t, rt, b, l) = (self.border[0] + self.padding[0], self.border[1] + self.padding[1], self.border[2] + self.padding[2], self.border[3] + self.padding[3]);
        Rect { x: r.x + l, y: r.y + t, w: (r.w - l - rt).max(0.0), h: (r.h - t - b).max(0.0) }
    }
    pub fn inline(&self) -> Option<&Inline> {
        match &self.kind {
            BoxKind::Text(i) => Some(i),
            _ => None,
        }
    }
}

pub struct Layout {
    pub boxes: Vec<LBox>,
    pub root: usize,
    calcs: Vec<Rc<Calc>>,
    pub warnings: Vec<String>,
}

/// Which font a style means: the name to write (None: the theme's body font), the East Asian
/// one, and the theme font it is (`+mn`, `+mj`).
#[derive(Clone, Debug, PartialEq)]
pub struct FontChoice {
    pub latin: String,
    pub ea: String,
    pub theme: Option<&'static str>,
}

pub fn is_korean_font(n: &str) -> bool {
    let l = n.to_lowercase();
    !n.is_ascii()
        || ["gothic", "malgun", "nanum", "pretendard", "noto sans kr", "noto serif kr", "noto sans cjk", "source han", "apple sd", "spoqa", "batang", "gulim", "dotum", "gungsuh", "myeongjo", "kopub", "s-core", "suit", "ibm plex sans kr", "wanted sans", "nexon", "gmarket", "jalnan", "binggrae", "hy"]
            .iter()
            .any(|k| l.contains(k))
}

pub fn font_choice(st: &Style, theme: &Theme) -> FontChoice {
    let minor = FontChoice { latin: theme.minor.clone(), ea: theme.minor_ea.clone(), theme: Some("+mn") };
    let mut chosen: Option<FontChoice> = None;
    for (i, fam) in st.font_family.iter().enumerate() {
        let f = fam.trim();
        let l = f.to_ascii_lowercase();
        let generic = match l.as_str() {
            "sans-serif" | "system-ui" | "-apple-system" | "blinkmacsystemfont" | "ui-sans-serif" | "ui-rounded" | "cursive" | "fantasy" | "emoji" | "math" | "fangsong" | "inherit" | "initial" => Some(minor.clone()),
            "serif" | "ui-serif" => Some(FontChoice { latin: "Times New Roman".into(), ea: "Batang".into(), theme: None }),
            "monospace" | "ui-monospace" => Some(FontChoice { latin: "Consolas".into(), ea: String::new(), theme: None }),
            _ => None,
        };
        if let Some(g) = generic {
            if chosen.is_none() {
                return g;
            }
            break;
        }
        match &mut chosen {
            None => {
                let theme_ref = if !theme.major.is_empty() && f.eq_ignore_ascii_case(&theme.major) && !f.eq_ignore_ascii_case(&theme.minor) {
                    if chosen.is_none() {
                        return FontChoice { latin: theme.major.clone(), ea: theme.major_ea.clone(), theme: Some("+mj") };
                    }
                    Some("+mj")
                } else if !theme.minor.is_empty() && f.eq_ignore_ascii_case(&theme.minor) {
                    return minor;
                } else {
                    None
                };
                chosen = Some(FontChoice { latin: f.to_string(), ea: if is_korean_font(f) { f.to_string() } else { String::new() }, theme: theme_ref });
                let _ = i;
            }
            Some(c) => {
                if c.ea.is_empty() && is_korean_font(f) {
                    c.ea = f.to_string();
                }
            }
        }
    }
    chosen.unwrap_or(minor)
}

enum Child {
    Node(usize),
    Pseudo(usize, bool),
}

struct Builder<'a> {
    dom: &'a Dom,
    st: &'a Styles,
    m: &'a Measurer<'a>,
    theme: &'a Theme,
    images: &'a dyn Fn(&str) -> Option<(f32, f32)>,
    boxes: Vec<LBox>,
    warnings: Vec<String>,
    list_depth: usize,
}

fn new_box(el: Option<usize>, pseudo: Option<&'static str>, style: Rc<Style>, kind: BoxKind) -> LBox {
    LBox {
        el,
        pseudo,
        style,
        kind,
        children: Vec::new(),
        parent: None,
        marker: None,
        cell: None,
        rect: Rect::default(),
        border: [0.0; 4],
        padding: [0.0; 4],
        margin: [0.0; 4],
        ts: tf::Style::DEFAULT,
        cache: tf::Cache::new(),
        layout: tf::Layout::with_order(0),
        hoisted: Vec::new(),
    }
}

impl<'a> Builder<'a> {
    fn style_of(&self, c: &Child) -> Option<Rc<Style>> {
        match c {
            Child::Node(i) => self.st.of[*i].clone().map(Rc::new),
            Child::Pseudo(i, after) => (if *after { self.st.after.get(i) } else { self.st.before.get(i) }).cloned().map(Rc::new),
        }
    }

    /// An element's children for boxes: ::before, the children (display: contents opened), ::after.
    fn kids(&self, el: usize) -> Vec<Child> {
        let mut out = Vec::new();
        if self.st.before.contains_key(&el) {
            out.push(Child::Pseudo(el, false));
        }
        for &c in &self.dom.nodes[el].children {
            if self.dom.is_element(c) {
                if let Some(s) = &self.st.of[c] {
                    if s.display == Display::Contents {
                        out.extend(self.kids(c));
                        continue;
                    }
                }
            }
            out.push(Child::Node(c));
        }
        if self.st.after.contains_key(&el) {
            out.push(Child::Pseudo(el, true));
        }
        out
    }

    fn is_atomic_tag(&self, el: usize) -> bool {
        matches!(self.dom.tag(el), Some("img" | "svg" | "video" | "canvas" | "iframe" | "object" | "embed" | "input" | "select" | "textarea"))
    }

    /// Whether a child takes a block-level box (a flex or grid container's children all do).
    fn block_level(&self, c: &Child, in_flex_grid: bool) -> bool {
        let Some(s) = self.style_of(c) else { return false };
        if s.display == Display::None {
            return false;
        }
        if let Child::Node(i) = c {
            if !self.dom.is_element(*i) {
                return false;
            }
            if in_flex_grid {
                return true;
            }
            if !s.display.is_inline_level() || s.float != "none" || s.is_positioned_out() {
                return true;
            }
            // An inline element holding blocks is a block here.
            if s.display == Display::Inline && self.has_block_child(*i) {
                return true;
            }
            false
        } else {
            in_flex_grid || !s.display.is_inline_level() || s.is_positioned_out() || s.float != "none"
        }
    }

    fn has_block_child(&self, el: usize) -> bool {
        self.kids(el).iter().any(|c| matches!(c, Child::Node(i) if self.dom.is_element(*i)) && self.block_level(c, false))
    }

    fn displayed(&self, c: &Child) -> bool {
        match c {
            Child::Node(i) => {
                if !self.dom.is_element(*i) {
                    return true;
                }
                self.st.of[*i].as_ref().map(|s| s.display != Display::None).unwrap_or(false)
            }
            Child::Pseudo(..) => self.style_of(c).map(|s| s.display != Display::None).unwrap_or(false),
        }
    }

    fn push(&mut self, b: LBox, parent: Option<usize>) -> usize {
        let i = self.boxes.len();
        self.boxes.push(b);
        if let Some(p) = parent {
            self.boxes[i].parent = Some(p);
            self.boxes[p].children.push(i);
        }
        i
    }

    /// A block-level box for an element (or pseudo-element) and everything in it.
    fn element(&mut self, c: &Child, parent: Option<usize>) -> Option<usize> {
        let style = self.style_of(c)?;
        if style.display == Display::None {
            return None;
        }
        let (el, pseudo) = match c {
            Child::Node(i) => (Some(*i), None),
            Child::Pseudo(i, after) => (Some(*i), Some(if *after { "after" } else { "before" })),
        };
        let display = style.display.blockify();
        // Replaced elements.
        if let (Child::Node(i), None) = (c, pseudo) {
            if self.is_atomic_tag(*i) {
                return self.replaced(*i, style, parent);
            }
            if matches!(display, Display::Table) {
                return Some(self.table(*i, style, parent));
            }
        }
        let kind = match display {
            Display::Flex => BoxKind::Flex,
            Display::Grid => BoxKind::Grid,
            _ => BoxKind::Block,
        };
        let id = self.push(new_box(el, pseudo, style.clone(), kind), parent);
        if display == Display::ListItem {
            if let (Child::Node(i), None) = (c, pseudo) {
                self.boxes[id].marker = Some(self.marker(*i, &style));
            }
        }
        match pseudo {
            Some(_) => {
                let text = style.content.as_ref().map(|v| v.concat()).unwrap_or_default();
                if !text.is_empty() {
                    let it = vec![Item::Text { text, style: style.clone(), deco: style.text_decoration.clone(), link: None, mark: None, el }];
                    let inl = self.inline_from(it, &style);
                    let t = new_box(None, None, style.clone(), BoxKind::Text(inl));
                    self.push(t, Some(id));
                }
            }
            None => {
                let el = el.unwrap();
                let is_list = matches!(self.dom.tag(el), Some("ul" | "ol" | "menu" | "dir"));
                if is_list {
                    self.list_depth += 1;
                }
                let kids = self.kids(el);
                let fg = matches!(display, Display::Flex | Display::Grid);
                self.children(id, &kids, &style, fg);
                if is_list {
                    self.list_depth -= 1;
                }
            }
        }
        if fg_order(&self.boxes[id]) {
            let mut ch = std::mem::take(&mut self.boxes[id].children);
            ch.sort_by_key(|&k| self.boxes[k].style.order);
            self.boxes[id].children = ch;
        }
        Some(id)
    }

    fn marker(&self, el: usize, style: &Style) -> Marker {
        // The number: the li's place among its list's items, from <ol start>, or its value.
        let mut index = 1i64;
        if let Some(p) = self.dom.nodes[el].parent {
            if let Some(s) = self.dom.attr(p, "start").and_then(|v| v.trim().parse::<i64>().ok()) {
                index = s;
            }
            for c in self.dom.elements(p) {
                if c == el {
                    break;
                }
                if self.dom.tag(c) == Some("li") {
                    index += 1;
                    if let Some(v) = self.dom.attr(c, "value").and_then(|v| v.trim().parse::<i64>().ok()) {
                        index = v + 1;
                    }
                }
            }
        }
        if let Some(v) = self.dom.attr(el, "value").and_then(|v| v.trim().parse::<i64>().ok()) {
            index = v;
        }
        Marker { kind: style.list_style_type.clone(), index, level: self.list_depth.saturating_sub(1) }
    }

    /// Boxes for the children of box `id`: block-level ones as they are, runs of inline content as
    /// anonymous text boxes (or, when they hold only pictures and inline blocks, as a row of them).
    fn children(&mut self, id: usize, kids: &[Child], style: &Rc<Style>, flex_grid: bool) {
        let mut run: Vec<&Child> = Vec::new();
        for c in kids {
            if !self.displayed(c) {
                continue;
            }
            if self.block_level(c, flex_grid) {
                if let Child::Node(n) = c {
                    if !self.dom.is_element(*n) {
                        run.push(c);
                        continue;
                    }
                }
                self.flush(id, &mut run, style, flex_grid);
                self.element(c, Some(id));
            } else {
                run.push(c);
            }
        }
        self.flush(id, &mut run, style, flex_grid);
    }

    fn flush(&mut self, id: usize, run: &mut Vec<&Child>, style: &Rc<Style>, flex_grid: bool) {
        if run.is_empty() {
            return;
        }
        let items: Vec<&Child> = std::mem::take(run);
        // Text outside atomic inlines?
        let has_text = items.iter().any(|c| match c {
            Child::Node(n) => self.has_text(*n),
            Child::Pseudo(..) => true,
        });
        let atomics: Vec<&Child> = items.iter().copied().filter(|c| matches!(c, Child::Node(n) if self.dom.is_element(*n) && self.is_atomic_inline(*n))).collect();
        if !has_text && !atomics.is_empty() {
            // A row of pictures / inline blocks: laid out as a wrapping row, aligned by text-align.
            let row_style = Rc::new(Style {
                display: Display::Flex,
                flex_wrap: "wrap".into(),
                align_items: "baseline".into(),
                justify_content: match style.text_align.as_str() {
                    "center" => "center".into(),
                    "right" | "end" => "flex-end".into(),
                    _ => "flex-start".into(),
                },
                column_gap: Len::Px(if items.len() > atomics.len() { style.font_size * 0.25 } else { 0.0 }),
                ..Style::initial_inheriting(style)
            });
            let row = if flex_grid { id } else { self.push(new_box(None, None, row_style.clone(), BoxKind::Flex), Some(id)) };
            for c in atomics {
                self.element(c, Some(row));
            }
            return;
        }
        let mut items_out = Vec::new();
        let mut last_space = true;
        let container_el = self.boxes[id].el.filter(|_| self.boxes[id].pseudo.is_none());
        for c in &items {
            self.inline_items(c, style, &style.text_decoration, None, None, container_el, &mut items_out, &mut last_space);
        }
        // Trailing collapsible space.
        trim_end(&mut items_out);
        if items_out.is_empty() || (items_out.iter().all(|i| matches!(i, Item::Text { text, .. } if text.trim().is_empty()))) {
            return;
        }
        let inl = self.inline_from(items_out, style);
        let anon = Rc::new(Style::initial_inheriting(style));
        self.push(new_box(None, None, anon, BoxKind::Text(inl)), Some(id));
    }

    fn has_text(&self, n: usize) -> bool {
        match &self.dom.nodes[n].kind {
            DKind::Text(t) => !t.trim().is_empty(),
            DKind::Element { .. } => {
                if self.is_atomic_inline(n) {
                    return false;
                }
                if self.st.of[n].as_ref().map(|s| s.display == Display::None).unwrap_or(true) {
                    return false;
                }
                self.dom.tag(n) == Some("br") || self.dom.nodes[n].children.iter().any(|&c| self.has_text(c)) || self.st.before.contains_key(&n) || self.st.after.contains_key(&n)
            }
            _ => false,
        }
    }

    fn is_atomic_inline(&self, n: usize) -> bool {
        if self.is_atomic_tag(n) {
            return true;
        }
        self.st.of[n].as_ref().map(|s| matches!(s.display, Display::InlineBlock | Display::InlineFlex | Display::InlineGrid | Display::InlineTable)).unwrap_or(false)
    }

    #[allow(clippy::too_many_arguments)]
    fn inline_items(&mut self, c: &Child, parent: &Rc<Style>, deco: &[String], link: Option<String>, mark: Option<Color>, parent_el: Option<usize>, out: &mut Vec<Item>, last_space: &mut bool) {
        match c {
            Child::Pseudo(i, after) => {
                let Some(s) = self.style_of(c) else { return };
                let text = s.content.as_ref().map(|v| v.concat()).unwrap_or_default();
                if !text.is_empty() {
                    let mut d = deco.to_vec();
                    d.extend(s.text_decoration.iter().cloned());
                    let _ = after;
                    push_text(out, &text, &s, &d, link, mark, Some(*i), last_space);
                }
            }
            Child::Node(n) => match &self.dom.nodes[*n].kind {
                DKind::Text(t) => {
                    let t = t.clone();
                    push_text(out, &t, parent, deco, link, mark, parent_el, last_space);
                }
                DKind::Element { tag, .. } => {
                    let Some(s) = self.st.of[*n].clone().map(Rc::new) else { return };
                    if s.display == Display::None {
                        return;
                    }
                    if tag == "br" {
                        trim_end(out);
                        out.push(Item::Br { style: parent.clone() });
                        *last_space = true;
                        return;
                    }
                    if self.is_atomic_tag(*n) {
                        if let Some(alt) = self.dom.attr(*n, "alt").filter(|a| !a.is_empty()) {
                            let _ = alt;
                        }
                        self.warnings.push(format!("a picture inside a line of text is left out (<{tag}>): give it its own line or a flex row"));
                        return;
                    }
                    let mut d = deco.to_vec();
                    for x in &s.text_decoration {
                        if !d.contains(x) {
                            d.push(x.clone());
                        }
                    }
                    let link = if tag == "a" { self.dom.attr(*n, "href").map(|h| h.to_string()).or(link) } else { link };
                    let mark = if s.background_color.visible() { Some(s.background_color.clone()) } else { mark };
                    for k in self.kids(*n) {
                        self.inline_items(&k, &s, &d, link.clone(), mark.clone(), Some(*n), out, last_space);
                    }
                }
                DKind::Document => {}
            },
        }
    }

    /// A style's line height in px (`normal` from its font).
    fn lh(&self, s: &Style) -> f32 {
        match s.line_height {
            style::LineHeight::Normal => {
                let fc = font_choice(s, self.theme);
                self.m.normal_line(&fc.latin, &fc.ea, s.font_weight, s.italic, s.font_size)
            }
            _ => s.line_px(),
        }
    }

    /// Atoms for line breaking.
    fn inline_from(&self, items: Vec<Item>, container: &Rc<Style>) -> Inline {
        let mut chars: Vec<(char, usize)> = Vec::new();
        for (k, it) in items.iter().enumerate() {
            match it {
                Item::Text { text, .. } => chars.extend(text.chars().map(|c| (c, k))),
                Item::Br { .. } => chars.push(('\n', k)),
            }
        }
        let mut atoms = Vec::with_capacity(chars.len() + 1);
        let indent = container.text_indent.px_or(0.0, 0.0);
        if indent > 0.0 {
            atoms.push(Atom { w: indent, space: false, brk: false, forced: false, lh: self.lh(container), item: 0 });
        }
        for (i, &(c, k)) in chars.iter().enumerate() {
            let next = chars.get(i + 1).map(|x| x.0);
            match &items[k] {
                Item::Br { style } => atoms.push(Atom { w: 0.0, space: false, brk: true, forced: true, lh: self.lh(style), item: k }),
                Item::Text { style: s, .. } => {
                    let ws = s.white_space.as_str();
                    let wrap = !matches!(ws, "nowrap" | "pre");
                    let collapsible = matches!(ws, "normal" | "nowrap" | "pre-line");
                    if c == '\n' {
                        atoms.push(Atom { w: 0.0, space: false, brk: true, forced: true, lh: self.lh(s), item: k });
                        continue;
                    }
                    let fc = font_choice(s, self.theme);
                    let ch = if c == '\t' { ' ' } else { c };
                    let mut w = self.m.advance(&fc.latin, &fc.ea, s.font_weight, s.italic, ch) * s.font_size + s.letter_spacing;
                    if c == '\t' {
                        w *= 8.0;
                    }
                    if ch == ' ' {
                        w += s.word_spacing;
                    }
                    let brk = wrap && next.map(|n| measure::can_break(c, n, s.keep_all)).unwrap_or(true);
                    atoms.push(Atom { w, space: collapsible && (c == ' ' || c == '\t'), brk, forced: false, lh: self.lh(s), item: k });
                }
            }
        }
        Inline { items, atoms, lines: Vec::new(), strut: self.lh(container) }
    }

    fn replaced(&mut self, el: usize, style: Rc<Style>, parent: Option<usize>) -> Option<usize> {
        let tag = self.dom.tag(el).unwrap_or("");
        let attr_px = |n: &str| self.dom.attr(el, n).and_then(|v| v.trim().trim_end_matches("px").parse::<f32>().ok());
        let mut st = (*style).clone();
        let (pic, natural) = match tag {
            "img" => {
                let src = self.dom.attr(el, "src").unwrap_or("").to_string();
                let nat = (self.images)(&src);
                if nat.is_none() {
                    self.warnings.push(format!("picture not found: {src}"));
                }
                (Pic { src, natural: nat, svg: None, alt: self.dom.attr(el, "alt").unwrap_or("").to_string() }, nat)
            }
            "svg" => {
                let raw = self.dom.attr(el, "__raw").unwrap_or("").to_string();
                let vb: Vec<f32> = self.dom.attr(el, "viewbox").map(|v| v.split(|c: char| c == ' ' || c == ',').filter_map(|x| x.parse().ok()).collect()).unwrap_or_default();
                let nat = match (attr_px("width"), attr_px("height")) {
                    (Some(w), Some(h)) => Some((w, h)),
                    _ if vb.len() == 4 => Some((vb[2], vb[3])),
                    _ => Some((300.0, 150.0)),
                };
                (Pic { src: String::new(), natural: nat, svg: Some(raw), alt: String::new() }, nat)
            }
            _ => {
                self.warnings.push(format!("<{tag}> is not drawn"));
                return None;
            }
        };
        // Presentational width/height attributes.
        if st.width.is_auto() {
            if let Some(w) = attr_px("width") {
                st.width = Len::Px(w);
            }
        }
        if st.height.is_auto() {
            if let Some(h) = attr_px("height") {
                st.height = Len::Px(h);
            }
        }
        if st.aspect_ratio.is_none() {
            if let Some((w, h)) = natural.filter(|(w, h)| *w > 0.0 && *h > 0.0) {
                st.aspect_ratio = Some(w / h);
            }
        }
        let id = self.push(new_box(Some(el), None, Rc::new(st), BoxKind::Image(pic)), parent);
        Some(id)
    }

    /// A table: its cells placed on a grid (colspan, rowspan), its columns sized by content.
    fn table(&mut self, el: usize, style: Rc<Style>, parent: Option<usize>) -> usize {
        // Rows in display order: header groups, bodies (and bare rows), footers.
        let mut heads = Vec::new();
        let mut bodies = Vec::new();
        let mut foots = Vec::new();
        let mut captions = Vec::new();
        for c in self.dom.elements(el) {
            match self.dom.tag(c) {
                Some("thead") => heads.extend(self.dom.elements(c).filter(|&r| self.dom.tag(r) == Some("tr"))),
                Some("tbody") => bodies.extend(self.dom.elements(c).filter(|&r| self.dom.tag(r) == Some("tr"))),
                Some("tfoot") => foots.extend(self.dom.elements(c).filter(|&r| self.dom.tag(r) == Some("tr"))),
                Some("tr") => bodies.push(c),
                Some("caption") => captions.push(c),
                _ => {}
            }
        }
        let rows: Vec<usize> = heads.into_iter().chain(bodies).chain(foots).collect();
        let mut occupied: Vec<Vec<bool>> = Vec::new();
        let mut cells: Vec<(usize, Cell)> = Vec::new();
        for (r, &tr) in rows.iter().enumerate() {
            if self.st.of[tr].as_ref().map(|s| s.display == Display::None).unwrap_or(false) {
                continue;
            }
            let mut col = 0;
            for td in self.dom.elements(tr) {
                if !matches!(self.dom.tag(td), Some("td" | "th")) {
                    continue;
                }
                while occupied.get(r).map(|row| row.get(col).copied().unwrap_or(false)).unwrap_or(false) {
                    col += 1;
                }
                let span = |n: &str| self.dom.attr(td, n).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(1).clamp(1, 1000);
                let (cs, rs) = (span("colspan"), span("rowspan"));
                for rr in r..r + rs {
                    while occupied.len() <= rr {
                        occupied.push(Vec::new());
                    }
                    for cc in col..col + cs {
                        while occupied[rr].len() <= cc {
                            occupied[rr].push(false);
                        }
                        occupied[rr][cc] = true;
                    }
                }
                cells.push((td, Cell { row: r, col, rowspan: rs, colspan: cs, tr: Some(tr), header: self.dom.tag(td) == Some("th") }));
                col += cs;
            }
        }
        let ncols = occupied.iter().map(|r| r.len()).max().unwrap_or(0).max(1);
        let nrows = rows.len().max(1);
        let collapse = style.border_collapse;
        let mut tstyle = (*style).clone();
        tstyle.display = Display::Grid;
        let gap = if collapse { 0.0 } else { style.border_spacing };
        tstyle.row_gap = Len::Px(gap);
        tstyle.column_gap = Len::Px(gap);
        if !collapse {
            // Spacing around the cells as well as between them.
            for k in 0..4 {
                tstyle.padding[k] = Len::Px(tstyle.padding[k].px_or(0.0, 0.0) + gap);
            }
        }
        let id = self.push(new_box(Some(el), None, Rc::new(tstyle), BoxKind::Table { cols: ncols, rows: nrows, collapse }), parent);
        let offset = usize::from(!captions.is_empty());
        for &cap in &captions {
            if let Some(b) = self.element(&Child::Node(cap), Some(id)) {
                self.boxes[b].cell = Some(Cell { row: 0, col: 0, rowspan: 1, colspan: ncols, tr: None, header: false });
            }
        }
        for (td, mut cell) in cells {
            let Some(cs) = self.st.of[td].clone() else { continue };
            let mut s = cs.clone();
            s.display = Display::Block;
            // Collapsed borders: each edge drawn once (the cell's own; a neighbour's shared edge kept).
            let sty = Rc::new(s);
            let b = self.push(new_box(Some(td), None, sty.clone(), BoxKind::Block), Some(id));
            let kids = self.kids(td);
            self.children(b, &kids, &sty, false);
            cell.row += offset;
            self.boxes[b].cell = Some(cell);
        }
        // Columns shared out like an automatic table: by each column's widest content.
        id
    }
}

/// A paragraph of a part of the page that is not laid out (a placeholder's text, a Word
/// document's flow): its inline content, the block it is in, its list marker.
pub struct FlowPara {
    pub items: Vec<Item>,
    pub style: Rc<Style>,
    pub el: Option<usize>,
    pub level: usize,
    pub marker: Option<Marker>,
}

pub struct Flow {
    pub boxes: Vec<FlowPara>,
}

/// The paragraphs under element `el`, in order (its own display aside).
pub fn flow(dom: &Dom, st: &Styles, m: &Measurer, theme: &Theme, el: usize) -> Flow {
    let images = |_: &str| None;
    let mut b = Builder { dom, st, m, theme, images: &images, boxes: Vec::new(), warnings: Vec::new(), list_depth: 0 };
    let mut s = st.of[el].clone().unwrap_or_else(Style::initial);
    if matches!(s.display, Display::None | Display::Contents) || s.display.is_inline_level() {
        s.display = Display::Block;
    }
    let s = Rc::new(s);
    let root = b.push(new_box(Some(el), None, s.clone(), BoxKind::Block), None);
    let kids = b.kids(el);
    b.children(root, &kids, &s, false);
    let mut out = Vec::new();
    fn rec(bx: &[LBox], i: usize, block: Option<usize>, li: Option<usize>, used: &mut Vec<usize>, out: &mut Vec<FlowPara>) {
        let x = &bx[i];
        let li = if x.marker.is_some() { Some(i) } else { li };
        let block = if x.el.is_some() && !matches!(x.kind, BoxKind::Text(_)) { x.el } else { block };
        if let BoxKind::Text(t) = &x.kind {
            let marker = match li {
                Some(l) if !used.contains(&l) => {
                    used.push(l);
                    bx[l].marker.clone()
                }
                _ => None,
            };
            let level = li.and_then(|l| bx[l].marker.as_ref().map(|m| m.level)).unwrap_or(0);
            out.push(FlowPara { items: t.items.clone(), style: x.style.clone(), el: block, level, marker });
            return;
        }
        for &c in &x.children {
            rec(bx, c, block, li, used, out);
        }
    }
    let mut used = Vec::new();
    rec(&b.boxes, root, Some(el), None, &mut used, &mut out);
    Flow { boxes: out }
}

fn fg_order(b: &LBox) -> bool {
    matches!(b.kind, BoxKind::Flex | BoxKind::Grid) && b.children.len() > 1
}

#[allow(clippy::too_many_arguments)]
fn push_text(out: &mut Vec<Item>, text: &str, s: &Rc<Style>, deco: &[String], link: Option<String>, mark: Option<Color>, el: Option<usize>, last_space: &mut bool) {
    let ws = s.white_space.as_str();
    let mut t = String::new();
    match ws {
        "pre" | "pre-wrap" | "break-spaces" => {
            t = text.replace("\r\n", "\n");
            *last_space = t.ends_with([' ', '\n']);
        }
        _ => {
            let keep_newlines = ws == "pre-line";
            for c in text.chars() {
                if c == '\n' && keep_newlines {
                    while t.ends_with(' ') {
                        t.pop();
                    }
                    t.push('\n');
                    *last_space = true;
                } else if c.is_whitespace() && c != '\u{a0}' {
                    if !*last_space {
                        t.push(' ');
                        *last_space = true;
                    }
                } else {
                    t.push(c);
                    *last_space = false;
                }
            }
        }
    }
    let t = match s.text_transform.as_str() {
        "uppercase" => t.to_uppercase(),
        "lowercase" => t.to_lowercase(),
        "capitalize" => {
            let mut o = String::new();
            let mut start = true;
            for c in t.chars() {
                if start && c.is_alphabetic() {
                    o.extend(c.to_uppercase());
                    start = false;
                } else {
                    if c.is_whitespace() {
                        start = true;
                    }
                    o.push(c);
                }
            }
            o
        }
        _ => t,
    };
    if t.is_empty() {
        return;
    }
    // Merge with the previous run when it looks the same.
    if let Some(Item::Text { text: pt, style: ps, deco: pd, link: pl, mark: pm, el: pe }) = out.last_mut() {
        if Rc::ptr_eq(ps, s) && pd.as_slice() == deco && *pl == link && *pm == mark && *pe == el {
            pt.push_str(&t);
            return;
        }
    }
    out.push(Item::Text { text: t, style: s.clone(), deco: deco.to_vec(), link, mark, el });
}

fn trim_end(out: &mut Vec<Item>) {
    while let Some(Item::Text { text, style, .. }) = out.last_mut() {
        if matches!(style.white_space.as_str(), "pre" | "pre-wrap" | "break-spaces") {
            return;
        }
        while text.ends_with(' ') {
            text.pop();
        }
        if text.is_empty() {
            out.pop();
        } else {
            return;
        }
    }
}

impl Style {
    /// An anonymous box's style: the inherited properties of its parent, the rest initial.
    pub fn initial_inheriting(p: &Style) -> Style {
        let mut s = Style::initial();
        s.visibility_hidden = p.visibility_hidden;
        s.color = p.color.clone();
        s.font_family = p.font_family.clone();
        s.font_size = p.font_size;
        s.font_weight = p.font_weight;
        s.italic = p.italic;
        s.small_caps = p.small_caps;
        s.line_height = p.line_height;
        s.text_align = p.text_align.clone();
        s.text_indent = p.text_indent.clone();
        s.letter_spacing = p.letter_spacing;
        s.word_spacing = p.word_spacing;
        s.text_transform = p.text_transform.clone();
        s.white_space = p.white_space.clone();
        s.keep_all = p.keep_all;
        s.list_style_type = p.list_style_type.clone();
        s.text_shadow = p.text_shadow.clone();
        s.border_collapse = p.border_collapse;
        s.border_spacing = p.border_spacing;
        s.display = Display::Block;
        s
    }
}

// ── Taffy styles ─────────────────────────────────────────────────────────────────────────────

struct Conv<'c> {
    calcs: &'c mut Vec<Rc<Calc>>,
}

impl Conv<'_> {
    fn handle(&mut self, c: &Rc<Calc>) -> tf::CalcHandle {
        self.calcs.push(c.clone());
        tf::CalcHandle::from_bits((self.calcs.len() as u64) << 3)
    }
    fn lp(&mut self, l: &Len) -> tf::LengthPercentage {
        match l {
            Len::Px(v) => tf::LengthPercentage::length(*v),
            Len::Pct(p) => tf::LengthPercentage::percent(*p / 100.0),
            Len::Calc(c) => tf::LengthPercentage::calc(self.handle(c)),
            _ => tf::LengthPercentage::length(0.0),
        }
    }
    fn lpa(&mut self, l: &Len) -> tf::LengthPercentageAuto {
        match l {
            Len::Px(v) => tf::LengthPercentageAuto::length(*v),
            Len::Pct(p) => tf::LengthPercentageAuto::percent(*p / 100.0),
            Len::Calc(c) => tf::LengthPercentageAuto::calc(self.handle(c)),
            _ => tf::LengthPercentageAuto::auto(),
        }
    }
    fn dim(&mut self, l: &Len) -> tf::Dimension {
        match l {
            Len::Px(v) => tf::Dimension::length(*v),
            Len::Pct(p) => tf::Dimension::percent(*p / 100.0),
            Len::Calc(c) => tf::Dimension::calc(self.handle(c)),
            _ => tf::Dimension::auto(),
        }
    }
    fn min_track(&mut self, t: &Track) -> tf::MinTrackSizingFunction {
        match t {
            Track::Len(Len::Px(v)) => tf::MinTrackSizingFunction::length(*v),
            Track::Len(Len::Pct(p)) => tf::MinTrackSizingFunction::percent(*p / 100.0),
            Track::Len(Len::Calc(c)) => tf::MinTrackSizingFunction::calc(self.handle(c)),
            Track::MinContent => tf::MinTrackSizingFunction::min_content(),
            Track::MaxContent => tf::MinTrackSizingFunction::max_content(),
            _ => tf::MinTrackSizingFunction::auto(),
        }
    }
    fn max_track(&mut self, t: &Track) -> tf::MaxTrackSizingFunction {
        match t {
            Track::Len(Len::Px(v)) => tf::MaxTrackSizingFunction::length(*v),
            Track::Len(Len::Pct(p)) => tf::MaxTrackSizingFunction::percent(*p / 100.0),
            Track::Len(Len::Calc(c)) => tf::MaxTrackSizingFunction::calc(self.handle(c)),
            Track::Fr(f) => tf::MaxTrackSizingFunction::fr(*f),
            Track::MinContent => tf::MaxTrackSizingFunction::min_content(),
            Track::MaxContent => tf::MaxTrackSizingFunction::max_content(),
            Track::FitContent(Len::Px(v)) => tf::MaxTrackSizingFunction::fit_content_px(*v),
            Track::FitContent(Len::Pct(p)) => tf::MaxTrackSizingFunction::fit_content_percent(*p / 100.0),
            _ => tf::MaxTrackSizingFunction::auto(),
        }
    }
    fn track(&mut self, t: &Track) -> tf::TrackSizingFunction {
        match t {
            Track::MinMax(a, b) => tf::MinMax { min: self.min_track(a), max: self.max_track(b) },
            // `1fr` is minmax(auto, 1fr).
            Track::Fr(_) => tf::MinMax { min: tf::MinTrackSizingFunction::auto(), max: self.max_track(t) },
            Track::FitContent(_) => tf::MinMax { min: tf::MinTrackSizingFunction::auto(), max: self.max_track(t) },
            _ => tf::MinMax { min: self.min_track(t), max: self.max_track(t) },
        }
    }
    fn template(&mut self, items: &[TrackItem]) -> Vec<tf::GridTemplateComponent<String>> {
        items
            .iter()
            .map(|it| match it {
                TrackItem::One(t) => tf::GridTemplateComponent::Single(self.track(t)),
                TrackItem::Repeat(n, ts) => tf::GridTemplateComponent::Repeat(tf::GridTemplateRepetition {
                    count: match n {
                        0 => tf::RepetitionCount::AutoFill,
                        -1 => tf::RepetitionCount::AutoFit,
                        n => tf::RepetitionCount::Count((*n).max(1) as u16),
                    },
                    tracks: ts.iter().map(|t| self.track(t)).collect(),
                    line_names: Vec::new(),
                }),
            })
            .collect()
    }
}

fn align_items(s: &str) -> Option<tf::AlignItems> {
    Some(match s {
        "start" | "self-start" => tf::AlignItems::START,
        "end" | "self-end" => tf::AlignItems::END,
        "flex-start" | "left" => tf::AlignItems::FLEX_START,
        "flex-end" | "right" => tf::AlignItems::FLEX_END,
        "center" => tf::AlignItems::CENTER,
        "baseline" => tf::AlignItems::BASELINE,
        "stretch" => tf::AlignItems::STRETCH,
        _ => return None,
    })
}

fn align_content(s: &str) -> Option<tf::AlignContent> {
    Some(match s {
        "start" | "left" => tf::AlignContent::START,
        "end" | "right" => tf::AlignContent::END,
        "flex-start" => tf::AlignContent::FLEX_START,
        "flex-end" => tf::AlignContent::FLEX_END,
        "center" => tf::AlignContent::CENTER,
        "stretch" => tf::AlignContent::STRETCH,
        "space-between" => tf::AlignContent::SPACE_BETWEEN,
        "space-around" => tf::AlignContent::SPACE_AROUND,
        "space-evenly" => tf::AlignContent::SPACE_EVENLY,
        _ => return None,
    })
}

fn grid_line(g: &GridLine) -> tf::GridPlacement<String> {
    match g {
        GridLine::Auto => tf::GridPlacement::Auto,
        GridLine::Line(n) => tf::style_helpers::line(*n),
        GridLine::Span(n) => tf::style_helpers::span(*n),
        GridLine::Named(_) => tf::GridPlacement::Auto,
    }
}

fn taffy_style(b: &LBox, parent: Option<&Style>, conv: &mut Conv) -> tf::Style {
    let s = &*b.style;
    let mut t = tf::Style::DEFAULT;
    t.display = match &b.kind {
        BoxKind::Flex => tf::Display::Flex,
        BoxKind::Grid | BoxKind::Table { .. } => tf::Display::Grid,
        BoxKind::Text(_) | BoxKind::Image(_) => tf::Display::Block,
        BoxKind::Block => tf::Display::Block,
    };
    t.box_sizing = if s.border_box { tf::BoxSizing::BorderBox } else { tf::BoxSizing::ContentBox };
    if matches!(b.kind, BoxKind::Text(_)) {
        // Anonymous: no box model of its own.
        t.box_sizing = tf::BoxSizing::BorderBox;
        return t;
    }
    t.position = match s.position {
        Position::Absolute | Position::Fixed => tf::Position::Absolute,
        Position::Relative | Position::Sticky => tf::Position::Relative,
        Position::Static => tf::Position::Static,
    };
    if s.position != Position::Static {
        t.inset = tf::Rect { top: conv.lpa(&s.inset[0]), right: conv.lpa(&s.inset[1]), bottom: conv.lpa(&s.inset[2]), left: conv.lpa(&s.inset[3]) };
    }
    t.float = match s.float.as_str() {
        "left" => tf::Float::Left,
        "right" => tf::Float::Right,
        _ => tf::Float::None,
    };
    t.clear = match s.clear.as_str() {
        "left" => tf::Clear::Left,
        "right" => tf::Clear::Right,
        "both" => tf::Clear::Both,
        _ => tf::Clear::None,
    };
    t.size = tf::Size { width: conv.dim(&s.width), height: conv.dim(&s.height) };
    t.min_size = tf::Size { width: conv.lpa(&s.min_width), height: conv.lpa(&s.min_height) };
    t.max_size = tf::Size { width: conv.lpa(&s.max_width), height: conv.lpa(&s.max_height) };
    t.aspect_ratio = s.aspect_ratio;
    t.margin = tf::Rect { top: conv.lpa(&s.margin[0]), right: conv.lpa(&s.margin[1]), bottom: conv.lpa(&s.margin[2]), left: conv.lpa(&s.margin[3]) };
    t.padding = tf::Rect { top: conv.lp(&s.padding[0]), right: conv.lp(&s.padding[1]), bottom: conv.lp(&s.padding[2]), left: conv.lp(&s.padding[3]) };
    let bw = |k: usize| if s.border[k].visible() || matches!(s.border[k].style.as_str(), "solid" | "dashed" | "dotted" | "double" | "groove" | "ridge" | "inset" | "outset") { s.border[k].width } else { 0.0 };
    t.border = tf::Rect { top: tf::LengthPercentage::length(bw(0)), right: tf::LengthPercentage::length(bw(1)), bottom: tf::LengthPercentage::length(bw(2)), left: tf::LengthPercentage::length(bw(3)) };
    if s.overflow_hidden {
        t.overflow = tf::Point { x: tf::Overflow::Hidden, y: tf::Overflow::Hidden };
    }
    if matches!(b.kind, BoxKind::Image(_)) {
        t.item_is_replaced = true;
    }
    if matches!(b.kind, BoxKind::Table { .. }) {
        t.item_is_table = true;
    }
    // Flex container.
    t.flex_direction = match s.flex_direction.as_str() {
        "column" => tf::FlexDirection::Column,
        "column-reverse" => tf::FlexDirection::ColumnReverse,
        "row-reverse" => tf::FlexDirection::RowReverse,
        _ => tf::FlexDirection::Row,
    };
    t.flex_wrap = match s.flex_wrap.as_str() {
        "wrap" => tf::FlexWrap::Wrap,
        "wrap-reverse" => tf::FlexWrap::WrapReverse,
        _ => tf::FlexWrap::NoWrap,
    };
    t.gap = tf::Size { width: conv.lp(&s.column_gap), height: conv.lp(&s.row_gap) };
    if let Some(a) = align_items(&s.align_items) {
        t.align_items = a;
    }
    t.align_self = align_items(&s.align_self);
    if let Some(a) = align_content(&s.align_content) {
        t.align_content = a;
    }
    if let Some(a) = align_items(&s.justify_items) {
        t.justify_items = a;
    }
    t.justify_self = align_items(&s.justify_self);
    if let Some(a) = align_content(&s.justify_content) {
        t.justify_content = a;
    } else if s.justify_content == "normal" && matches!(b.kind, BoxKind::Table { .. }) && s.width.is_auto() {
        t.justify_content = tf::AlignContent::START;
    }
    // Flex item.
    t.flex_grow = s.flex_grow;
    t.flex_shrink = s.flex_shrink;
    t.flex_basis = conv.dim(&s.flex_basis);
    // Grid container.
    t.grid_template_columns = conv.template(&s.grid_template_columns);
    t.grid_template_rows = conv.template(&s.grid_template_rows);
    t.grid_auto_columns = s.grid_auto_columns.iter().map(|x| conv.track(x)).collect();
    t.grid_auto_rows = s.grid_auto_rows.iter().map(|x| conv.track(x)).collect();
    t.grid_auto_flow = match (s.grid_auto_flow_column, s.grid_auto_flow_dense) {
        (false, false) => tf::GridAutoFlow::Row,
        (true, false) => tf::GridAutoFlow::Column,
        (false, true) => tf::GridAutoFlow::RowDense,
        (true, true) => tf::GridAutoFlow::ColumnDense,
    };
    // Grid item: lines, or a named area of the parent's template.
    let mut lines = s.grid_lines.clone();
    if let (Some(p), GridLine::Named(name)) = (parent, &lines[0]) {
        let name = name.clone();
        let mut found: Option<(usize, usize, usize, usize)> = None;
        for (r, row) in p.grid_template_areas.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                if *cell == name {
                    found = Some(match found {
                        None => (r, r, c, c),
                        Some((r0, r1, c0, c1)) => (r0.min(r), r1.max(r), c0.min(c), c1.max(c)),
                    });
                }
            }
        }
        if let Some((r0, r1, c0, c1)) = found {
            lines = [GridLine::Line(r0 as i16 + 1), GridLine::Line(r1 as i16 + 2), GridLine::Line(c0 as i16 + 1), GridLine::Line(c1 as i16 + 2)];
        } else {
            lines = [GridLine::Auto, GridLine::Auto, GridLine::Auto, GridLine::Auto];
        }
    }
    for l in lines.iter_mut() {
        if let GridLine::Named(n) = l {
            // `header-start` / `header-end` and other named lines are not supported: auto.
            let _ = n;
            *l = GridLine::Auto;
        }
    }
    t.grid_row = tf::Line { start: grid_line(&lines[0]), end: grid_line(&lines[1]) };
    t.grid_column = tf::Line { start: grid_line(&lines[2]), end: grid_line(&lines[3]) };
    if let Some(c) = &b.cell {
        t.grid_row = tf::Line { start: tf::style_helpers::line(c.row as i16 + 1), end: tf::style_helpers::span(c.rowspan as u16) };
        t.grid_column = tf::Line { start: tf::style_helpers::line(c.col as i16 + 1), end: tf::style_helpers::span(c.colspan as u16) };
    }
    t
}

// ── The tree Taffy lays out ──────────────────────────────────────────────────────────────────

pub struct ChildIter<'a>(std::slice::Iter<'a, usize>);
impl Iterator for ChildIter<'_> {
    type Item = NodeId;
    fn next(&mut self) -> Option<NodeId> {
        self.0.next().map(|&i| NodeId::from(i))
    }
}

impl TraversePartialTree for Layout {
    type ChildIter<'a> = ChildIter<'a>;
    fn child_ids(&self, n: NodeId) -> ChildIter<'_> {
        ChildIter(self.boxes[usize::from(n)].children.iter())
    }
    fn child_count(&self, n: NodeId) -> usize {
        self.boxes[usize::from(n)].children.len()
    }
    fn get_child_id(&self, n: NodeId, i: usize) -> NodeId {
        NodeId::from(self.boxes[usize::from(n)].children[i])
    }
}

impl tf::TraverseTree for Layout {}

impl Layout {
    fn calc(&self, h: tf::CalcHandle, basis: f32) -> f32 {
        let i = (h.to_bits() >> 3) as usize;
        self.calcs.get(i.wrapping_sub(1)).map(|c| c.eval(basis)).unwrap_or(0.0)
    }
}

impl LayoutPartialTree for Layout {
    type CustomIdent = String;
    type CoreContainerStyle<'a>
        = &'a tf::Style
    where
        Self: 'a;
    fn get_core_container_style(&self, n: NodeId) -> &tf::Style {
        &self.boxes[usize::from(n)].ts
    }
    fn resolve_calc_value(&self, val: tf::CalcHandle, basis: f32) -> f32 {
        self.calc(val, basis)
    }
    fn set_unrounded_layout(&mut self, n: NodeId, l: &tf::Layout) {
        self.boxes[usize::from(n)].layout = *l;
    }
    fn compute_child_layout(&mut self, n: NodeId, inputs: tf::LayoutInput) -> tf::LayoutOutput {
        tf::compute_cached_layout(self, n, inputs, |tree, n, inputs| {
            let i = usize::from(n);
            let mut out = match &tree.boxes[i].kind {
                BoxKind::Flex => tf::compute_flexbox_layout(tree, n, inputs),
                BoxKind::Grid | BoxKind::Table { .. } => tf::compute_grid_layout(tree, n, inputs),
                BoxKind::Block => tf::compute_block_layout(tree, n, inputs, None),
                BoxKind::Text(inl) => {
                    let calcs = &tree.calcs;
                    let resolve = |h: tf::CalcHandle, b: f32| calcs.get(((h.to_bits() >> 3) as usize).wrapping_sub(1)).map(|c| c.eval(b)).unwrap_or(0.0);
                    tf::compute_leaf_layout(inputs, &tree.boxes[i].ts, resolve, |known, avail| {
                        let (min, max) = measure::intrinsic(&inl.atoms, inl.strut);
                        let w = known.width.unwrap_or(match avail.width {
                            tf::AvailableSpace::MinContent => min,
                            tf::AvailableSpace::MaxContent => max,
                            tf::AvailableSpace::Definite(a) => max.min(a).max(min),
                        });
                        let h = known.height.unwrap_or_else(|| measure::break_lines(&inl.atoms, w, inl.strut).iter().map(|l| l.height).sum());
                        tf::Size { width: w, height: h }
                    })
                }
                BoxKind::Image(p) => {
                    let nat = p.natural.unwrap_or((0.0, 0.0));
                    let calcs = &tree.calcs;
                    let resolve = |h: tf::CalcHandle, b: f32| calcs.get(((h.to_bits() >> 3) as usize).wrapping_sub(1)).map(|c| c.eval(b)).unwrap_or(0.0);
                    tf::compute_leaf_layout(inputs, &tree.boxes[i].ts, resolve, |known, _avail| {
                        let ratio = if nat.0 > 0.0 { nat.1 / nat.0 } else { 1.0 };
                        match (known.width, known.height) {
                            (Some(w), Some(h)) => tf::Size { width: w, height: h },
                            (Some(w), None) => tf::Size { width: w, height: w * ratio },
                            (None, Some(h)) => tf::Size { width: if ratio > 0.0 { h / ratio } else { h }, height: h },
                            (None, None) => tf::Size { width: nat.0, height: nat.1 },
                        }
                    })
                }
            };
            if inputs.run_mode == tf::RunMode::PerformLayout {
                tf::compute_oof_layout(tree, n, &mut out);
            }
            out
        })
    }
}

impl tf::LayoutContainingBlock for Layout {
    type OofItemStyle<'a>
        = &'a tf::Style
    where
        Self: 'a;
    fn get_oof_item_style(&self, n: NodeId) -> &tf::Style {
        &self.boxes[usize::from(n)].ts
    }
    fn clear_hoisted_children(&mut self, n: NodeId) {
        self.boxes[usize::from(n)].hoisted.clear();
    }
    fn add_hoisted_children(&mut self, n: NodeId, h: &[NodeId]) {
        self.boxes[usize::from(n)].hoisted.extend_from_slice(h);
    }
}

impl CacheTree for Layout {
    fn cache_get(&self, n: NodeId, inputs: &tf::LayoutInput) -> Option<tf::LayoutOutput> {
        self.boxes[usize::from(n)].cache.get(inputs)
    }
    fn cache_store(&mut self, n: NodeId, inputs: &tf::LayoutInput, out: tf::LayoutOutput) {
        self.boxes[usize::from(n)].cache.store(inputs, out)
    }
    fn cache_clear(&mut self, n: NodeId) {
        self.boxes[usize::from(n)].cache.clear();
    }
}

impl tf::LayoutFlexboxContainer for Layout {
    type FlexboxContainerStyle<'a>
        = &'a tf::Style
    where
        Self: 'a;
    type FlexboxItemStyle<'a>
        = &'a tf::Style
    where
        Self: 'a;
    fn get_flexbox_container_style(&self, n: NodeId) -> &tf::Style {
        &self.boxes[usize::from(n)].ts
    }
    fn get_flexbox_child_style(&self, n: NodeId) -> &tf::Style {
        &self.boxes[usize::from(n)].ts
    }
}

impl tf::LayoutGridContainer for Layout {
    type GridContainerStyle<'a>
        = &'a tf::Style
    where
        Self: 'a;
    type GridItemStyle<'a>
        = &'a tf::Style
    where
        Self: 'a;
    fn get_grid_container_style(&self, n: NodeId) -> &tf::Style {
        &self.boxes[usize::from(n)].ts
    }
    fn get_grid_child_style(&self, n: NodeId) -> &tf::Style {
        &self.boxes[usize::from(n)].ts
    }
}

impl tf::LayoutBlockContainer for Layout {
    type BlockContainerStyle<'a>
        = &'a tf::Style
    where
        Self: 'a;
    type BlockItemStyle<'a>
        = &'a tf::Style
    where
        Self: 'a;
    fn get_block_container_style(&self, n: NodeId) -> &tf::Style {
        &self.boxes[usize::from(n)].ts
    }
    fn get_block_child_style(&self, n: NodeId) -> &tf::Style {
        &self.boxes[usize::from(n)].ts
    }
}

/// Lays out the page's `<html>` in a viewport of `width` × `height` px.
#[allow(clippy::too_many_arguments)]
pub fn layout(dom: &Dom, st: &Styles, m: &Measurer, theme: &Theme, images: &dyn Fn(&str) -> Option<(f32, f32)>, width: f32, height: f32) -> Layout {
    let mut b = Builder { dom, st, m, theme, images, boxes: Vec::new(), warnings: Vec::new(), list_depth: 0 };
    let html = dom.find(0, "html");
    let root = match html {
        Some(h) => b.element(&Child::Node(h), None),
        None => None,
    };
    let root = match root {
        Some(r) => r,
        None => {
            // A fragment: a block of the document's children.
            let s = Rc::new(Style { display: Display::Block, ..Style::initial() });
            let r = b.push(new_box(None, None, s.clone(), BoxKind::Block), None);
            let kids: Vec<Child> = dom.nodes[0].children.iter().map(|&c| Child::Node(c)).collect();
            b.children(r, &kids, &s, false);
            r
        }
    };
    let mut lay = Layout { boxes: b.boxes, root, calcs: Vec::new(), warnings: b.warnings };
    // Taffy styles (parents first: grid areas look at the parent).
    let mut calcs = Vec::new();
    for i in 0..lay.boxes.len() {
        let parent_style = lay.boxes[i].parent.map(|p| lay.boxes[p].style.clone());
        let ts = {
            let mut conv = Conv { calcs: &mut calcs };
            taffy_style(&lay.boxes[i], parent_style.as_deref(), &mut conv)
        };
        lay.boxes[i].ts = ts;
    }
    // Tables: collapsed borders counted once (a cell keeps its right and bottom edges, and the
    // left and top ones only on the table's edge); columns shared out by their content's widths.
    for i in 0..lay.boxes.len() {
        if let BoxKind::Table { collapse: true, .. } = lay.boxes[i].kind {
            lay.boxes[i].ts.border = tf::Rect::length(0.0);
            for c in lay.boxes[i].children.clone() {
                if let Some(cell) = lay.boxes[c].cell.clone() {
                    if cell.col > 0 {
                        lay.boxes[c].ts.border.left = tf::LengthPercentage::length(0.0);
                    }
                    if cell.row > 0 {
                        lay.boxes[c].ts.border.top = tf::LengthPercentage::length(0.0);
                    }
                }
            }
        }
        if let BoxKind::Table { cols, .. } = lay.boxes[i].kind {
            let mut widths = vec![0.0f32; cols];
            let mut fixed: Vec<Option<Len>> = vec![None; cols];
            for &c in &lay.boxes[i].children {
                let Some(cell) = &lay.boxes[c].cell else { continue };
                if cell.colspan != 1 || cell.col >= cols {
                    continue;
                }
                let w = max_content(&lay, c);
                widths[cell.col] = widths[cell.col].max(w);
                let cw = &lay.boxes[c].style.width;
                if !cw.is_auto() {
                    fixed[cell.col] = Some(cw.clone());
                }
            }
            let auto_width = lay.boxes[i].style.width.is_auto();
            let mut conv = Conv { calcs: &mut calcs };
            let tracks: Vec<tf::GridTemplateComponent<String>> = (0..cols)
                .map(|k| {
                    let t = match &fixed[k] {
                        Some(l) => Track::Len(l.clone()),
                        None if auto_width => Track::Auto,
                        None => Track::MinMax(Box::new(Track::MinContent), Box::new(Track::Fr(widths[k].max(1.0)))),
                    };
                    tf::GridTemplateComponent::Single(conv.track(&t))
                })
                .collect();
            lay.boxes[i].ts.grid_template_columns = tracks;
        }
    }
    lay.calcs = calcs;
    let avail = tf::Size { width: tf::AvailableSpace::Definite(width), height: tf::AvailableSpace::Definite(height) };
    // The root fills the viewport's width; its height is its content's (or what the page says).
    {
        let r = &mut lay.boxes[root].ts;
        if matches!(r.size.width, d if d == tf::Dimension::auto()) {
            r.size.width = tf::Dimension::length(width);
        }
    }
    tf::compute_root_layout(&mut lay, NodeId::from(root), avail);
    // Page coordinates.
    place(&mut lay, root, 0.0, 0.0);
    // Lines of text at their final widths.
    for i in 0..lay.boxes.len() {
        let w = lay.boxes[i].rect.w;
        if let BoxKind::Text(inl) = &mut lay.boxes[i].kind {
            inl.lines = measure::break_lines(&inl.atoms, w, inl.strut);
        }
    }
    lay
}

fn max_content(lay: &Layout, b: usize) -> f32 {
    let bx = &lay.boxes[b];
    let s = &bx.style;
    let pad = s.padding[1].px_or(0.0, 0.0) + s.padding[3].px_or(0.0, 0.0) + s.border[1].width.max(0.0) * f32::from(u8::from(s.border[1].visible())) + s.border[3].width * f32::from(u8::from(s.border[3].visible()));
    let inner = match &bx.kind {
        BoxKind::Text(inl) => measure::intrinsic(&inl.atoms, inl.strut).1,
        BoxKind::Image(p) => p.natural.map(|n| n.0).unwrap_or(0.0),
        _ => bx.children.iter().map(|&c| max_content(lay, c)).fold(0.0, f32::max),
    };
    inner + pad
}

fn place(lay: &mut Layout, i: usize, px: f32, py: f32) {
    let l = lay.boxes[i].layout;
    let (x, y) = (px + l.location.x, py + l.location.y);
    {
        let b = &mut lay.boxes[i];
        b.rect = Rect { x, y, w: l.size.width, h: l.size.height };
        b.border = [l.border.top, l.border.right, l.border.bottom, l.border.left];
        b.padding = [l.padding.top, l.padding.right, l.padding.bottom, l.padding.left];
        b.margin = [l.margin.top, l.margin.right, l.margin.bottom, l.margin.left];
    }
    let kids = lay.boxes[i].children.clone();
    for c in kids {
        if lay.boxes[c].ts.position == tf::Position::Absolute {
            continue;
        }
        place(lay, c, x, y);
    }
    let hoisted: Vec<usize> = lay.boxes[i].hoisted.iter().map(|&h| usize::from(h)).collect();
    for h in hoisted {
        place(lay, h, x, y);
    }
}

impl Layout {
    /// Boxes in painting order (parents before children).
    pub fn walk(&self) -> Vec<usize> {
        self.walk_from(self.root)
    }

    pub fn walk_from(&self, from: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut stack = vec![from];
        while let Some(i) = stack.pop() {
            out.push(i);
            for &c in self.boxes[i].children.iter().rev() {
                stack.push(c);
            }
        }
        out
    }

    /// The boxes as text, for checking layouts: `tag#id.class x,y wxh`.
    pub fn dump(&self, dom: &Dom) -> String {
        let mut s = String::new();
        fn rec(l: &Layout, dom: &Dom, i: usize, depth: usize, s: &mut String) {
            let b = &l.boxes[i];
            let name = match (b.el, &b.kind) {
                (_, BoxKind::Text(t)) => format!("\"{}\"", t.text().chars().take(30).collect::<String>()),
                (Some(e), _) => {
                    let mut n = dom.tag(e).unwrap_or("").to_string();
                    if let Some(p) = b.pseudo {
                        n.push_str("::");
                        n.push_str(p);
                    }
                    if let Some(id) = dom.attr(e, "id") {
                        n.push('#');
                        n.push_str(id);
                    }
                    n
                }
                (None, _) => "(anonymous)".into(),
            };
            let lines = match &b.kind {
                BoxKind::Text(t) => format!(" lines={}", t.lines.len()),
                _ => String::new(),
            };
            s.push_str(&format!("{}{} {:.1},{:.1} {:.1}x{:.1}{}\n", "  ".repeat(depth), name, b.rect.x, b.rect.y, b.rect.w, b.rect.h, lines));
            for &c in &b.children {
                rec(l, dom, c, depth + 1, s);
            }
        }
        rec(self, dom, self.root, 0, &mut s);
        s
    }

    /// Each element's border box (page px), for comparing with a browser.
    pub fn element_rects(&self) -> Vec<(usize, Rect)> {
        self.boxes.iter().filter(|b| b.pseudo.is_none()).filter_map(|b| b.el.map(|e| (e, b.rect))).collect()
    }
}

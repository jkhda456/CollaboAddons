//! A laid-out page as PowerPoint shapes: each box with a background, border or shadow a shape
//! (rounded by `border-radius`, filled with its color or gradient, outlined by its border), text
//! that flows down a box one text box with its paragraphs (margins as spacing, lists as bullets,
//! padding as insets), pictures as pictures (`object-fit` as cropping), tables as tables, all at
//! the place the layout gave them. Theme colors stay theme colors, theme fonts theme fonts.
//!
//! `data-ph="title"` fills the slide's placeholder instead; `data-like="s3.sh4"` makes the box a
//! copy of that shape (its exact look) with the box's text; `data-group` groups a box's shapes;
//! `id` or `data-name` names the shape.

use super::layout::{self, BoxKind, Item, Layout, Rect};
use super::style::{Color, Display, Image as BgImage, Position, Shadow, Style};
use super::Page;
use crate::pptx::{Pptx, Target};
use crate::render::office;
use crate::render::world::Fonts;
use crate::xml::{self, Element, Node, A, P, R};
use crate::{err, Result};
use std::collections::HashMap;

const EMU: f64 = 9525.0;
const HLINK: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink";

fn emu(px: f32) -> i64 {
    (px as f64 * EMU).round() as i64
}

fn pct(v: f64) -> i64 {
    (v * 100000.0).round() as i64
}

/// Where the page goes on the slide, in EMU.
#[derive(Clone, Copy, Debug)]
pub struct Region {
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
    /// The whole slide: the page's background is the slide's.
    pub slide: bool,
}

#[derive(Clone, Copy, Debug)]
struct Affine {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    e: f64,
    f: f64,
}

impl Affine {
    const ID: Affine = Affine { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };
    fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        (self.a * x + self.c * y + self.e, self.b * x + self.d * y + self.f)
    }
    fn then(&self, m: &Affine) -> Affine {
        // self applied after m: self ∘ m
        Affine {
            a: self.a * m.a + self.c * m.b,
            b: self.b * m.a + self.d * m.b,
            c: self.a * m.c + self.c * m.d,
            d: self.b * m.c + self.d * m.d,
            e: self.a * m.e + self.c * m.f + self.e,
            f: self.b * m.e + self.d * m.f + self.f,
        }
    }
    fn is_id(&self) -> bool {
        (self.a - 1.0).abs() < 1e-9 && self.b.abs() < 1e-9 && self.c.abs() < 1e-9 && (self.d - 1.0).abs() < 1e-9 && self.e.abs() < 1e-9 && self.f.abs() < 1e-9
    }
}

struct Shape {
    xml: String,
    /// A copied shape, as it is (not written out and read back).
    el: Option<Element>,
    /// x, y, w, h (EMU, unrotated)
    rect: (i64, i64, i64, i64),
    label: String,
}

pub struct Placed {
    pub lines: Vec<String>,
    pub warnings: Vec<String>,
    /// The placeholders the page filled (their shape ids).
    pub filled: Vec<u32>,
}

struct Em<'a> {
    p: &'a mut Pptx,
    si: usize,
    page: &'a Page,
    fonts: &'a Fonts,
    region: Region,
    next_id: u32,
    shapes: Vec<Shape>,
    counters: HashMap<String, usize>,
    named: HashMap<usize, String>,
    /// A group's shapes, by the group's index in `shapes`.
    group_kids: Vec<(usize, Vec<Shape>)>,
    warnings: Vec<String>,
    lines: Vec<String>,
    /// The slide's prefixes for PresentationML, DrawingML, relationships.
    pfx: (String, String, String),
    filled: Vec<u32>,
}

pub fn place(p: &mut Pptx, si: usize, page: &Page, region: Region, fonts: &Fonts) -> Result<Placed> {
    let doc = &mut p.slides[si].doc;
    let pfx = (doc.prefix_for(P), doc.prefix_for(A), doc.prefix_for(R));
    let next_id = doc.root.descendants().iter().filter(|e| e.local() == "cNvPr").filter_map(|e| e.attr_ns(xml::NONE, "id").and_then(|v| v.parse::<u32>().ok())).max().unwrap_or(1) + 1;
    let mut em = Em { p, si, page, fonts, region, next_id, shapes: Vec::new(), counters: HashMap::new(), named: HashMap::new(), group_kids: Vec::new(), warnings: page.warnings.clone(), lines: Vec::new(), pfx, filled: Vec::new() };
    let lay = &page.layout;
    // The page's background: the slide's when the page is the slide.
    let root = lay.root;
    let body = lay.boxes[root].children.iter().copied().find(|&c| lay.boxes[c].el.and_then(|e| page.dom.tag(e)) == Some("body"));
    let mut skip_bg: Vec<usize> = Vec::new();
    if region.slide {
        // The page, its body, and a `<section class="slide">` in it: the slide's background.
        let sections: Vec<usize> = body.map(|b| lay.boxes[b].children.iter().copied().filter(|&c| lay.boxes[c].el.map(|e| page.dom.classes(e).any(|k| k == "slide")).unwrap_or(false)).collect()).unwrap_or_default();
        for b in [Some(root), body].into_iter().flatten().chain(sections) {
            let s = &lay.boxes[b].style;
            if em.attr(b, "data-bg-from").is_some() {
                skip_bg.push(b);
                continue;
            }
            if s.background_color.visible() || !s.background_image.is_empty() {
                if let Some(fill) = em.fill_xml(s, s.opacity, lay.boxes[b].rect) {
                    em.set_background(&fill)?;
                    skip_bg.push(b);
                }
            }
        }
    }
    em.visit(root, 1.0, Affine::ID, &skip_bg)?;
    em.placeholders()?;
    em.commit()?;
    let Em { lines, warnings, filled, .. } = em;
    Ok(Placed { lines, warnings, filled })
}

impl<'a> Em<'a> {
    fn lay(&self) -> &'a Layout {
        &self.page.layout
    }

    fn attr(&self, b: usize, name: &str) -> Option<&'a str> {
        let page: &'a Page = self.page;
        page.layout.boxes[b].el.filter(|_| page.layout.boxes[b].pseudo.is_none()).and_then(|e| page.dom.attr(e, name))
    }

    fn id(&mut self) -> u32 {
        let i = self.next_id;
        self.next_id += 1;
        i
    }

    /// The shape's name: its id or data-name, else its class and a number, else the kind's.
    fn name(&mut self, b: Option<usize>, kind: &str, id: u32) -> String {
        if let Some(n) = b.and_then(|b| self.named.get(&b)) {
            return n.clone();
        }
        let n = self.new_name(b, kind, id);
        if let Some(b) = b {
            self.named.insert(b, n.clone());
        }
        n
    }

    fn new_name(&mut self, b: Option<usize>, kind: &str, id: u32) -> String {
        if let Some(b) = b {
            if let Some(n) = self.attr(b, "data-name").or_else(|| self.attr(b, "id")) {
                return n.to_string();
            }
            if let Some(c) = self.attr(b, "class").and_then(|c| c.split_whitespace().next()) {
                let n = self.counters.entry(c.to_string()).or_insert(0);
                *n += 1;
                return format!("{c} {n}");
            }
        }
        format!("{kind} {}", id - 1)
    }

    /// A box's rectangle on the slide: (x, y, w, h, rotation°) in EMU.
    fn place_rect(&self, r: Rect, m: &Affine) -> (i64, i64, i64, i64, f64) {
        let (cx, cy) = (r.x as f64 + r.w as f64 / 2.0, r.y as f64 + r.h as f64 / 2.0);
        let (ncx, ncy) = m.apply(cx, cy);
        let sx = (m.a * m.a + m.b * m.b).sqrt();
        let sy = (m.c * m.c + m.d * m.d).sqrt();
        let rot = m.b.atan2(m.a).to_degrees();
        let (w, h) = (r.w as f64 * sx, r.h as f64 * sy);
        let x = self.region.x + ((ncx - w / 2.0) * EMU).round() as i64;
        let y = self.region.y + ((ncy - h / 2.0) * EMU).round() as i64;
        (x, y, (w * EMU).round() as i64, (h * EMU).round() as i64, rot)
    }

    fn xfrm(&self, r: Rect, m: &Affine, tag: &str) -> (String, (i64, i64, i64, i64)) {
        let (x, y, w, h, rot) = self.place_rect(r, m);
        let rot = ((rot.rem_euclid(360.0)) * 60000.0).round() as i64;
        let rot_attr = if rot != 0 { format!(" rot=\"{rot}\"") } else { String::new() };
        (format!("<{tag}{rot_attr}><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{}\" cy=\"{}\"/></{tag}>", w.max(0), h.max(0)), (x, y, w, h))
    }

    fn visit(&mut self, b: usize, opacity: f32, m: Affine, skip_bg: &[usize]) -> Result<()> {
        let lay = self.lay();
        let bx = &lay.boxes[b];
        let s = &bx.style;
        let op = opacity * s.opacity;
        if op <= 0.001 {
            return Ok(());
        }
        // The box's own transform (about its centre).
        let mut m = m;
        let tx = s.translate.0.px_or(bx.rect.w, 0.0) as f64;
        let ty = s.translate.1.px_or(bx.rect.h, 0.0) as f64;
        if s.rotate != 0.0 || s.scale != (1.0, 1.0) || tx != 0.0 || ty != 0.0 {
            let (cx, cy) = (bx.rect.x as f64 + bx.rect.w as f64 / 2.0, bx.rect.y as f64 + bx.rect.h as f64 / 2.0);
            let (sin, cos) = (s.rotate as f64).to_radians().sin_cos();
            let (sx, sy) = (s.scale.0 as f64, s.scale.1 as f64);
            // T(c + t) · R · S · T(-c)
            let local = Affine { a: cos * sx, b: sin * sx, c: -sin * sy, d: cos * sy, e: 0.0, f: 0.0 };
            let (ex, ey) = local.apply(-cx, -cy);
            let local = Affine { e: ex + cx + tx, f: ey + cy + ty, ..local };
            m = m.then(&local);
        }
        let hidden = s.visibility_hidden;
        let group_start = self.shapes.len();
        // A placeholder's text, a copy of another shape.
        if self.attr(b, "data-ph").is_some() {
            return Ok(());
        }
        if let Some(src) = self.attr(b, "data-like") {
            self.like(b, src, &m)?;
            return Ok(());
        }
        match &bx.kind {
            BoxKind::Image(_) => {
                if !hidden {
                    self.picture(b, op, &m)?;
                }
                return Ok(());
            }
            BoxKind::Table { .. } => {
                if !hidden {
                    self.table(b, op, &m)?;
                }
                return Ok(());
            }
            BoxKind::Text(inl) => {
                if !hidden && !inl.is_blank() {
                    self.text_shape(b, op, &m, false, vec![ParaSrc { ifc: b, li: None, marker: None, level: 0 }], false)?;
                }
                return Ok(());
            }
            _ => {}
        }
        let own_bg = !skip_bg.contains(&b);
        if !hidden && self.flattenable(b) {
            let paras = self.paragraphs(b);
            self.text_shape(b, op, &m, own_bg, paras, false)?;
        } else {
            // A box with a fill holds the text of its plain children (a card's heading and
            // paragraphs); the rest are shapes of their own.
            let mut absorbed: Vec<usize> = Vec::new();
            if !hidden && own_bg && decorated(s) {
                if vertical(lay, b) && !matches!(bx.kind, BoxKind::Grid) {
                    absorbed = bx.children.iter().copied().filter(|&c| self.plain_text(c)).collect();
                }
                if absorbed.is_empty() {
                    self.rect_shape(b, op, &m)?;
                } else {
                    let paras: Vec<ParaSrc> = absorbed.iter().flat_map(|&c| self.paragraphs_of(c)).collect();
                    self.text_shape(b, op, &m, true, paras, true)?;
                }
            } else if !hidden {
                self.side_borders(b, op, &m);
            }
            // Children: in flow first, then positioned ones by z-index.
            let mut kids: Vec<(i32, usize, usize)> = bx
                .children
                .iter()
                .copied()
                .filter(|c| !absorbed.contains(c))
                .enumerate()
                .map(|(k, c)| {
                    let cs = &lay.boxes[c].style;
                    let z = if cs.position != Position::Static { cs.z_index.unwrap_or(0).saturating_mul(2).saturating_add(1) } else { 0 };
                    (z, k, c)
                })
                .collect();
            kids.sort();
            for (_, _, c) in kids {
                self.visit(c, op, m, skip_bg)?;
            }
        }
        if self.attr(b, "data-group").is_some() && self.shapes.len() > group_start {
            self.group(b, group_start);
        }
        Ok(())
    }

    // ── What becomes one text box ────────────────────────────────────────────────────────

    /// Whether a box's content is text flowing down it (one text box), with nothing in it that
    /// needs a shape of its own.
    fn flattenable(&self, b: usize) -> bool {
        let lay = self.lay();
        let mut has_text = false;
        if !vertical(lay, b) {
            return false;
        }
        let mut stack: Vec<usize> = lay.boxes[b].children.clone();
        while let Some(d) = stack.pop() {
            let x = &lay.boxes[d];
            match &x.kind {
                BoxKind::Text(t) => {
                    if !t.is_blank() {
                        has_text = true;
                    }
                    continue;
                }
                BoxKind::Block | BoxKind::Flex | BoxKind::Grid => {}
                _ => return false,
            }
            let s = &x.style;
            if decorated(s) || s.position == Position::Absolute || s.position == Position::Fixed || s.float != "none" || s.rotate != 0.0 || s.opacity < 1.0 || s.visibility_hidden {
                return false;
            }
            if self.attr(d, "data-ph").is_some() || self.attr(d, "data-like").is_some() || self.attr(d, "data-group").is_some() {
                return false;
            }
            if !vertical(lay, d) {
                return false;
            }
            stack.extend(x.children.iter().copied());
        }
        has_text
    }

    /// A child that is only text, with nothing of its own to draw.
    fn plain_text(&self, c: usize) -> bool {
        let lay = self.lay();
        let x = &lay.boxes[c];
        match &x.kind {
            BoxKind::Text(t) => !t.is_blank(),
            BoxKind::Block | BoxKind::Flex | BoxKind::Grid => {
                let s = &x.style;
                !decorated(s) && s.position != Position::Absolute && s.position != Position::Fixed && s.float == "none" && s.rotate == 0.0 && s.opacity >= 1.0 && !s.visibility_hidden && self.attr(c, "data-ph").is_none() && self.attr(c, "data-like").is_none() && self.flattenable(c)
            }
            _ => false,
        }
    }

    /// The paragraphs of a child (a text box itself, or what it holds).
    fn paragraphs_of(&self, c: usize) -> Vec<ParaSrc> {
        let lay = self.lay();
        if let BoxKind::Text(_) = lay.boxes[c].kind {
            return vec![ParaSrc { ifc: c, li: None, marker: None, level: 0 }];
        }
        self.paragraphs(c)
    }

    /// The paragraphs under a box, in order, with their list markers.
    fn paragraphs(&self, b: usize) -> Vec<ParaSrc> {
        let lay = self.lay();
        let mut out = Vec::new();
        fn rec(lay: &Layout, b: usize, li: Option<(usize, usize)>, out: &mut Vec<ParaSrc>, used: &mut Vec<usize>) {
            let x = &lay.boxes[b];
            let li = if x.marker.is_some() { Some((b, x.marker.as_ref().unwrap().level)) } else { li };
            if let BoxKind::Text(t) = &x.kind {
                if t.is_blank() && t.items.iter().all(|i| !matches!(i, Item::Br { .. })) {
                    return;
                }
                let marker = match li {
                    Some((l, _)) if !used.contains(&l) => {
                        used.push(l);
                        lay.boxes[l].marker.clone()
                    }
                    _ => None,
                };
                out.push(ParaSrc { ifc: b, li: li.map(|x| x.0), marker, level: li.map(|x| x.1).unwrap_or(0) });
                return;
            }
            for &c in &x.children {
                rec(lay, c, li, out, used);
            }
        }
        let mut used = Vec::new();
        rec(lay, b, None, &mut out, &mut used);
        out
    }

    // ── Shapes ───────────────────────────────────────────────────────────────────────────

    /// A text box for box `b` holding `paras`; `partial`: other shapes share the box (the text
    /// keeps to the top).
    fn text_shape(&mut self, b: usize, op: f32, m: &Affine, decorate: bool, paras: Vec<ParaSrc>, partial: bool) -> Result<()> {
        let lay = self.lay();
        let bx = &lay.boxes[b];
        let s = &bx.style;
        if paras.is_empty() {
            if decorate && decorated(s) {
                return self.rect_shape(b, op, m);
            }
            return Ok(());
        }
        let content = if matches!(bx.kind, BoxKind::Text(_)) { bx.rect } else { bx.content() };
        let first = lay.boxes[paras[0].ifc].rect;
        let last = lay.boxes[paras[paras.len() - 1].ifc].rect;
        let (gap_top, gap_bot) = (first.y - content.y, (content.y + content.h) - (last.y + last.h));
        let (anchor, t_ins, b_ins) = if partial {
            ("t", first.y - bx.rect.y, (bx.rect.y + bx.rect.h - content.y - content.h).max(0.0))
        } else if gap_top > 0.5 && (gap_top - gap_bot).abs() <= (0.02 * content.h).max(1.0) {
            ("ctr", content.y - bx.rect.y, bx.rect.y + bx.rect.h - content.y - content.h)
        } else if gap_top > 0.5 && gap_bot < 0.5 {
            ("b", content.y - bx.rect.y, bx.rect.y + bx.rect.h - content.y - content.h)
        } else {
            ("t", first.y - bx.rect.y, (bx.rect.y + bx.rect.h - content.y - content.h).max(0.0))
        };
        let l_ins = content.x - bx.rect.x;
        let r_ins = bx.rect.x + bx.rect.w - content.x - content.w;
        // Paragraph XML.
        let mut px = String::new();
        let mut prev_bottom: Option<f32> = None;
        // Text on one line stays on one line (a label sized to its text must not wrap if
        // PowerPoint's text comes out a hair wider).
        let nowrap = paras.iter().all(|p| matches!(lay.boxes[p.ifc].style.white_space.as_str(), "nowrap" | "pre") || lay.boxes[p.ifc].inline().map(|i| i.lines.len() <= 1).unwrap_or(true));
        for p in &paras {
            let r = lay.boxes[p.ifc].rect;
            let before = prev_bottom.map(|pb| (r.y - pb).max(0.0)).unwrap_or(0.0);
            prev_bottom = Some(r.y + r.h);
            let ifc_style = &lay.boxes[p.ifc].style;
            // A narrower block centred or pushed right in its box reads as aligned text.
            let mut align = text_align(ifc_style);
            let (left, right) = (r.x - content.x, content.x + content.w - r.x - r.w);
            let (mut mar_l, mut mar_r) = (left.max(0.0), right.max(0.0));
            if align == "l" && left > 0.5 && (left - right).abs() <= 1.0 && p.marker.is_none() && self.lay().boxes[p.ifc].parent.map(|pp| matches!(lay.boxes[pp].kind, BoxKind::Flex | BoxKind::Grid)).unwrap_or(false) {
                align = "ctr";
                mar_l = 0.0;
                mar_r = 0.0;
            } else if align == "l" && left > 0.5 && right < 0.5 && lay.boxes[p.ifc].parent.map(|pp| matches!(lay.boxes[pp].kind, BoxKind::Flex | BoxKind::Grid)).unwrap_or(false) {
                align = "r";
                mar_l = 0.0;
            }
            px.push_str(&self.para_xml(p, align, mar_l, mar_r, before, op, None));
        }
        let id = self.id();
        let name = self.name(if matches!(bx.kind, BoxKind::Text(_)) { None } else { Some(b) }, "TextBox", id);
        let descr = self.attr(b, "title").map(|t| format!(" descr=\"{}\"", xml::escape_attr_str(t))).unwrap_or_default();
        let has_deco = decorate && decorated(s);
        let (geom, inset) = if has_deco { self.geometry(b) } else { ("<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>".to_string(), 0.0) };
        let mut r = bx.rect;
        if inset > 0.0 {
            r = Rect { x: r.x + inset, y: r.y + inset, w: (r.w - 2.0 * inset).max(0.0), h: (r.h - 2.0 * inset).max(0.0) };
        }
        // An invisible box of left-aligned text a little wider on the right: a line that just
        // fits in the browser must not wrap where the font's widths differ by a hair.
        let all_left = paras.iter().all(|p| matches!(text_align(&lay.boxes[p.ifc].style), "l" | "just"));
        if !has_deco && all_left && !nowrap {
            r.w += (r.w * 0.04).min(16.0);
        }
        let (xf, rect) = self.xfrm(r, m, "a:xfrm");
        let fill = if has_deco { self.fill_xml(s, op, bx.rect).unwrap_or_else(|| "<a:noFill/>".into()) } else { "<a:noFill/>".into() };
        let ln = if has_deco { self.line_xml(s, op) } else { String::new() };
        let fx = if has_deco { effects(&s.box_shadow, op, bx.rect) } else { String::new() };
        let vert = if s.vertical_writing { " vert=\"eaVert\"" } else { "" };
        let autofit = if has_deco || !matches!(bx.style.height, super::style::Len::Auto) { "" } else { "<a:spAutoFit/>" };
        let ins = |v: f32| emu((v - inset).max(0.0));
        let xml = format!(
            "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{}\"{descr}/><p:cNvSpPr{}/><p:nvPr/></p:nvSpPr><p:spPr>{xf}{geom}{fill}{ln}{fx}</p:spPr><p:txBody><a:bodyPr wrap=\"{}\" lIns=\"{}\" tIns=\"{}\" rIns=\"{}\" bIns=\"{}\" anchor=\"{anchor}\" rtlCol=\"0\"{vert}>{autofit}</a:bodyPr><a:lstStyle/>{px}</p:txBody></p:sp>",
            xml::escape_attr_str(&name),
            if has_deco { "" } else { " txBox=\"1\"" },
            if nowrap { "none" } else { "square" },
            ins(l_ins),
            ins(t_ins),
            ins(r_ins),
            ins(b_ins)
        );
        let text: String = paras.iter().map(|p| self.lay().boxes[p.ifc].inline().map(|i| i.text()).unwrap_or_default()).collect::<Vec<_>>().join(" / ");
        self.push(xml, rect, format!("{name}: text \"{}\"", clip(&text, 40)));
        if has_deco {
            self.side_borders(b, op, m);
        }
        Ok(())
    }

    fn rect_shape(&mut self, b: usize, op: f32, m: &Affine) -> Result<()> {
        let lay = self.lay();
        let bx = &lay.boxes[b];
        let s = &bx.style;
        // Only some sides bordered: just those lines.
        if !s.background_color.visible() && s.background_image.is_empty() && s.box_shadow.is_empty() && uniform_border(s).is_none() {
            self.side_borders(b, op, m);
            return Ok(());
        }
        let (geom, inset) = self.geometry(b);
        let mut r = bx.rect;
        if inset > 0.0 {
            r = Rect { x: r.x + inset, y: r.y + inset, w: (r.w - 2.0 * inset).max(0.0), h: (r.h - 2.0 * inset).max(0.0) };
        }
        let (xf, rect) = self.xfrm(r, m, "a:xfrm");
        let fill = self.fill_xml(s, op, bx.rect).unwrap_or_else(|| "<a:noFill/>".into());
        let ln = self.line_xml(s, op);
        let ln = if ln.is_empty() { "<a:ln><a:noFill/></a:ln>".to_string() } else { ln };
        let fx = effects(&s.box_shadow, op, bx.rect);
        let id = self.id();
        let name = self.name(Some(b), "Rectangle", id);
        let xml = format!("<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{xf}{geom}{fill}{ln}{fx}</p:spPr><p:txBody><a:bodyPr rtlCol=\"0\" anchor=\"ctr\"/><a:lstStyle/><a:p><a:endParaRPr lang=\"en-US\" dirty=\"0\"/></a:p></p:txBody></p:sp>", xml::escape_attr_str(&name));
        self.push(xml, rect, format!("{name}: shape"));
        self.side_borders(b, op, m);
        Ok(())
    }

    /// Borders on some sides only (an accent bar, a rule under a heading): thin rectangles.
    fn side_borders(&mut self, b: usize, op: f32, m: &Affine) {
        let lay = self.lay();
        let bx = &lay.boxes[b];
        let s = &bx.style;
        if uniform_border(s).is_some() || !s.border.iter().any(|x| x.visible()) {
            return;
        }
        let r = bx.rect;
        let sides = [
            (0, Rect { x: r.x, y: r.y, w: r.w, h: s.border[0].width }),
            (1, Rect { x: r.x + r.w - s.border[1].width, y: r.y, w: s.border[1].width, h: r.h }),
            (2, Rect { x: r.x, y: r.y + r.h - s.border[2].width, w: r.w, h: s.border[2].width }),
            (3, Rect { x: r.x, y: r.y, w: s.border[3].width, h: r.h }),
        ];
        let base = self.name(Some(b), "Border", self.next_id);
        for (k, rr) in sides {
            let bd = &s.border[k];
            if !bd.visible() {
                continue;
            }
            let c = bd.color.clone().unwrap_or_else(|| s.color.clone());
            let (xf, rect) = self.xfrm(rr, m, "a:xfrm");
            let id = self.id();
            let name = format!("{base} {}", ["top", "right", "bottom", "left"][k]);
            let xml = format!("<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{xf}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>{}<a:ln><a:noFill/></a:ln></p:spPr></p:sp>", xml::escape_attr_str(&name), solid(&c, op));
            self.push(xml, rect, format!("{name}: border"));
        }
    }

    /// The shape's outline geometry from border-radius: (prstGeom, inset for a centred outline).
    fn geometry(&self, b: usize) -> (String, f32) {
        let bx = &self.lay().boxes[b];
        let s = &bx.style;
        let r = bx.rect;
        let inset = uniform_border(s).map(|w| w / 2.0).unwrap_or(0.0);
        let (w, h) = ((r.w - 2.0 * inset).max(0.01), (r.h - 2.0 * inset).max(0.01));
        let rad: Vec<f32> = s.radius.iter().map(|(hz, vt)| hz.px_or(r.w, 0.0).min(vt.px_or(r.h, 0.0)).max(0.0) - inset).map(|v| v.max(0.0)).collect();
        let short = w.min(h);
        let adj = |v: f32| ((v / short) as f64 * 100000.0).round().clamp(0.0, 50000.0) as i64;
        let geom = if rad.iter().all(|v| *v < 0.5) {
            "<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>".to_string()
        } else if rad.iter().all(|v| *v >= short / 2.0 - 0.5) && (w - h).abs() < 1.0 {
            "<a:prstGeom prst=\"ellipse\"><a:avLst/></a:prstGeom>".to_string()
        } else if (rad[0] - rad[1]).abs() < 0.5 && (rad[2] - rad[3]).abs() < 0.5 && (rad[0] - rad[2]).abs() >= 0.5 {
            format!("<a:prstGeom prst=\"round2SameRect\"><a:avLst><a:gd name=\"adj1\" fmla=\"val {}\"/><a:gd name=\"adj2\" fmla=\"val {}\"/></a:avLst></a:prstGeom>", adj(rad[0]), adj(rad[2]))
        } else {
            let v = rad.iter().cloned().fold(0.0, f32::max);
            format!("<a:prstGeom prst=\"roundRect\"><a:avLst><a:gd name=\"adj\" fmla=\"val {}\"/></a:avLst></a:prstGeom>", adj(v))
        };
        (geom, inset)
    }

    fn fill_xml(&mut self, s: &Style, op: f32, r: Rect) -> Option<String> {
        if let Some(img) = s.background_image.first() {
            match img {
                BgImage::Linear(deg, stops) => {
                    let ang = ((deg - 90.0).rem_euclid(360.0) as f64 * 60000.0).round() as i64;
                    return Some(format!("<a:gradFill rotWithShape=\"1\"><a:gsLst>{}</a:gsLst><a:lin ang=\"{ang}\" scaled=\"0\"/></a:gradFill>", gradient_stops(stops, op)));
                }
                BgImage::Radial(stops) => {
                    return Some(format!("<a:gradFill rotWithShape=\"1\"><a:gsLst>{}</a:gsLst><a:path path=\"circle\"><a:fillToRect l=\"50000\" t=\"50000\" r=\"50000\" b=\"50000\"/></a:path></a:gradFill>", gradient_stops(stops, op)));
                }
                BgImage::Url(u) => {
                    if let Some((rid, (nw, nh))) = self.media(u) {
                        let crop = if s.background_size == "cover" { cover_crop(nw, nh, r.w, r.h, &s.background_position) } else { String::new() };
                        let alpha = if op < 1.0 { format!("<a:alphaModFix amt=\"{}\"/>", pct(op as f64)) } else { String::new() };
                        return Some(format!("<a:blipFill dpi=\"0\" rotWithShape=\"1\"><a:blip r:embed=\"{rid}\">{alpha}</a:blip>{crop}<a:stretch><a:fillRect/></a:stretch></a:blipFill>"));
                    }
                    self.warnings.push(format!("background picture not found: {u}"));
                }
            }
        }
        if s.background_color.visible() {
            return Some(solid(&s.background_color, op));
        }
        None
    }

    fn line_xml(&self, s: &Style, op: f32) -> String {
        let Some(w) = uniform_border(s) else { return String::new() };
        let bd = &s.border[0];
        let c = bd.color.clone().unwrap_or_else(|| s.color.clone());
        let dash = match bd.style.as_str() {
            "dashed" => "<a:prstDash val=\"dash\"/>",
            "dotted" => "<a:prstDash val=\"sysDot\"/>",
            _ => "",
        };
        let cmpd = if bd.style == "double" { " cmpd=\"dbl\"" } else { "" };
        format!("<a:ln w=\"{}\"{cmpd}>{}{dash}</a:ln>", emu(w), solid(&c, op))
    }

    fn set_background(&mut self, fill: &str) -> Result<()> {
        let (pp, ap, rp) = self.pfx.clone();
        let doc = &mut self.p.slides[self.si].doc;
        let csld_i = doc.root.position(P, "cSld").ok_or_else(|| err("the slide has no cSld"))?;
        let src = format!("<p:bg><p:bgPr>{fill}<a:effectLst/></p:bgPr></p:bg>");
        let src = retag(&src, &pp, &ap, &rp);
        let el = xml::fragment(&src, &[(pp.as_str(), P), (ap.as_str(), A), (rp.as_str(), R)])?.remove(0);
        let csld = doc.root.children[csld_i].as_element_mut().unwrap();
        csld.remove_children(P, "bg");
        csld.children.insert(0, Node::Element(el));
        self.lines.push(format!("s{}: background {}", self.si + 1, clip(fill, 60)));
        Ok(())
    }

    // ── Text ─────────────────────────────────────────────────────────────────────────────

    /// One paragraph: `base`, when given, is the look the shape already has (a placeholder's): only
    /// what differs from it is written.
    #[allow(clippy::too_many_arguments)]
    fn para_xml(&mut self, p: &ParaSrc, align: &str, mar_l: f32, mar_r: f32, before: f32, op: f32, base: Option<&Style>) -> String {
        let lay = self.lay();
        let ifc = &lay.boxes[p.ifc];
        let Some(inl) = ifc.inline() else { return String::new() };
        let ps = &ifc.style;
        let mut ppr_attrs = String::new();
        let mut ppr_kids = String::new();
        let (mut mar_l, mut indent) = (mar_l, 0.0f32);
        let text_indent = ps.text_indent.px_or(ifc.rect.w, 0.0);
        if text_indent != 0.0 {
            indent = text_indent;
        }
        if base.is_none() || align != "l" {
            ppr_attrs.push_str(&format!(" algn=\"{align}\""));
        }
        // Line spacing: CSS line pitch over PowerPoint's single line of the font.
        if base.is_none() || ps.line_height != super::style::LineHeight::Normal {
            if let Some(v) = self.line_spacing(ps, inl) {
                ppr_kids.push_str(&v);
            }
        }
        if before > 0.05 {
            ppr_kids.push_str(&format!("<a:spcBef><a:spcPts val=\"{}\"/></a:spcBef>", (before * 75.0).round() as i64));
        } else if base.is_none() {
            ppr_kids.push_str("<a:spcBef><a:spcPts val=\"0\"/></a:spcBef>");
        }
        if base.is_none() {
            ppr_kids.push_str("<a:spcAft><a:spcPts val=\"0\"/></a:spcAft>");
        }
        match &p.marker {
            Some(mk) if mk.kind != "none" => {
                let first_style = first_text_style(inl).unwrap_or(ps);
                let size = first_style.font_size;
                let hang = (size * 1.25).min(mar_l.max(size * 0.9));
                indent = -hang;
                mar_l = mar_l.max(hang);
                let color = ps.color.clone();
                ppr_kids.push_str(&format!("<a:buClr>{}</a:buClr><a:buSzPct val=\"100000\"/>", clr(&color, op)));
                match bullet_of(mk) {
                    Bullet::Char(c, font) => ppr_kids.push_str(&format!("<a:buFont typeface=\"{font}\"/><a:buChar char=\"{}\"/>", xml::escape_attr_str(&c))),
                    Bullet::Auto(kind, start) => ppr_kids.push_str(&format!("<a:buFont typeface=\"+mj-lt\"/><a:buAutoNum type=\"{kind}\"{}/>", if start != 1 { format!(" startAt=\"{start}\"") } else { String::new() })),
                }
            }
            _ => {
                if p.li.is_none() || p.marker.as_ref().map(|m| m.kind == "none").unwrap_or(false) || base.is_none() {
                    ppr_kids.push_str("<a:buNone/>");
                }
            }
        }
        if mar_l > 0.05 || base.is_none() && indent != 0.0 {
            ppr_attrs.push_str(&format!(" marL=\"{}\"", emu(mar_l)));
        }
        if mar_r > 0.5 {
            ppr_attrs.push_str(&format!(" marR=\"{}\"", emu(mar_r)));
        }
        if indent != 0.0 {
            ppr_attrs.push_str(&format!(" indent=\"{}\"", emu(indent)));
        }
        if p.level > 0 && p.marker.is_some() {
            ppr_attrs.push_str(&format!(" lvl=\"{}\"", p.level.min(8)));
        }
        let mut runs = String::new();
        let mut last_style: Option<&Style> = None;
        for it in &inl.items {
            match it {
                Item::Text { text, style, deco, link, mark, .. } => {
                    let rpr = self.rpr(style, deco, link.as_deref(), mark.as_ref(), op, base, text);
                    for (k, part) in text.split('\n').enumerate() {
                        if k > 0 {
                            runs.push_str(&format!("<a:br>{}</a:br>", rpr.replace("<a:rPr", "<a:rPr").replacen("a:rPr", "a:rPr", 1)));
                        }
                        if !part.is_empty() {
                            runs.push_str(&format!("<a:r>{rpr}<a:t>{}</a:t></a:r>", xml::escape(part)));
                        }
                    }
                    last_style = Some(style);
                }
                Item::Br { style } => {
                    let rpr = self.rpr(style, &[], None, None, op, base, "");
                    runs.push_str(&format!("<a:br>{rpr}</a:br>"));
                }
            }
        }
        let end = self.rpr(last_style.unwrap_or(ps), &[], None, None, op, base, "").replace("<a:rPr", "<a:endParaRPr").replace("</a:rPr>", "</a:endParaRPr>");
        format!("<a:p><a:pPr{ppr_attrs}>{ppr_kids}</a:pPr>{runs}{end}</a:p>")
    }

    fn line_spacing(&self, ps: &Style, inl: &layout::Inline) -> Option<String> {
        let size = ps.font_size;
        let css = match ps.line_height {
            super::style::LineHeight::Normal => inl.strut,
            _ => ps.line_px(),
        };
        let fc = layout::font_choice(first_text_style(inl).unwrap_or(ps), &self.page.theme);
        let stack = office::font_stack(self.fonts, &fc.latin, Some(fc.ea.as_str()).filter(|s| !s.is_empty()));
        let (asc, desc) = office::line_metrics(self.fonts, &stack);
        let single = (asc + desc) as f32 * size;
        if single <= 0.0 {
            return None;
        }
        let ratio = css / single;
        if (ratio - 1.0).abs() < 0.03 {
            return Some("<a:lnSpc><a:spcPct val=\"100000\"/></a:lnSpc>".into());
        }
        Some(format!("<a:lnSpc><a:spcPct val=\"{}\"/></a:lnSpc>", pct(ratio as f64)))
    }

    /// A run's properties.
    #[allow(clippy::too_many_arguments)]
    fn rpr(&mut self, s: &Style, deco: &[String], link: Option<&str>, mark: Option<&Color>, op: f32, base: Option<&Style>, text: &str) -> String {
        let mut a = String::new();
        let lang = if text.chars().any(super::measure::is_hangul) { "ko-KR" } else { "en-US" };
        a.push_str(&format!(" lang=\"{lang}\""));
        let differs = |f: &dyn Fn(&Style) -> bool| base.map(|b| f(b) != f(s)).unwrap_or(true);
        let size = (s.font_size * 75.0).round() as i64;
        if base.map(|b| (b.font_size - s.font_size).abs() > 0.01).unwrap_or(true) {
            a.push_str(&format!(" sz=\"{}\"", size.clamp(100, 400000)));
        }
        if differs(&|x: &Style| x.bold()) {
            a.push_str(if s.bold() { " b=\"1\"" } else { " b=\"0\"" });
        }
        if differs(&|x: &Style| x.italic) {
            a.push_str(if s.italic { " i=\"1\"" } else { " i=\"0\"" });
        }
        if deco.iter().any(|d| d == "underline") {
            a.push_str(match s.text_decoration_style.as_str() {
                "double" => " u=\"dbl\"",
                "dotted" => " u=\"dotted\"",
                "dashed" => " u=\"dash\"",
                "wavy" => " u=\"wavy\"",
                _ => " u=\"sng\"",
            });
        }
        if deco.iter().any(|d| d == "line-through") {
            a.push_str(if s.text_decoration_style == "double" { " strike=\"dblStrike\"" } else { " strike=\"sngStrike\"" });
        }
        if s.small_caps {
            a.push_str(" cap=\"small\"");
        }
        if s.letter_spacing.abs() > 0.01 {
            a.push_str(&format!(" spc=\"{}\"", (s.letter_spacing * 75.0).round() as i64));
        }
        match s.vertical_align.as_str() {
            "super" | "top" | "text-top" => a.push_str(" baseline=\"30000\""),
            "sub" | "bottom" | "text-bottom" => a.push_str(" baseline=\"-25000\""),
            _ => {}
        }
        a.push_str(" dirty=\"0\"");
        let mut k = String::new();
        if base.map(|b| b.color != s.color).unwrap_or(true) || op < 1.0 {
            k.push_str(&solid(&s.color, op));
        }
        if let Some(sh) = s.text_shadow.first() {
            k.push_str(&format!("<a:effectLst>{}</a:effectLst>", shadow_xml(sh, op, None)));
        }
        if let Some(mk) = mark {
            k.push_str(&format!("<a:highlight>{}</a:highlight>", clr(mk, 1.0)));
        }
        // Fonts: the theme's stay references.
        let fc = layout::font_choice(s, &self.page.theme);
        let base_fc = base.map(|b| layout::font_choice(b, &self.page.theme));
        if base_fc.as_ref() != Some(&fc) {
            match fc.theme {
                Some("+mn") if base.is_none() => {}
                Some(t) => k.push_str(&format!("<a:latin typeface=\"{t}-lt\"/><a:ea typeface=\"{t}-ea\"/><a:cs typeface=\"{t}-cs\"/>")),
                None => {
                    k.push_str(&format!("<a:latin typeface=\"{}\"/>", xml::escape_attr_str(&fc.latin)));
                    if !fc.ea.is_empty() {
                        k.push_str(&format!("<a:ea typeface=\"{}\"/>", xml::escape_attr_str(&fc.ea)));
                    }
                }
            }
        }
        if let Some(url) = link {
            if !url.is_empty() {
                let rid = if let Some(slide) = url.strip_prefix('#') {
                    let _ = slide;
                    None
                } else {
                    Some(self.p.slides[self.si].rels.add(HLINK, url, true))
                };
                if let Some(rid) = rid {
                    k.push_str(&format!("<a:hlinkClick r:id=\"{rid}\"/>"));
                }
            }
        }
        if k.is_empty() {
            format!("<a:rPr{a}/>")
        } else {
            format!("<a:rPr{a}>{k}</a:rPr>")
        }
    }

    // ── Pictures and tables ──────────────────────────────────────────────────────────────

    /// A picture's media part in the package and its relationship from the slide: (rId, size px).
    fn media(&mut self, src: &str) -> Option<(String, (f32, f32))> {
        // A part of this package (as `docu html` writes them: ppt/media/image3.png).
        let part = src.trim_start_matches('/');
        let bytes = if self.p.pkg.has(part) { self.p.pkg.zip.read(part).ok() } else { None };
        let bytes = match bytes {
            Some(b) => b,
            None => super::image_bytes(src, &self.page.base)?,
        };
        let size = super::natural_px(&bytes)?;
        let txt = String::from_utf8_lossy(&bytes[..bytes.len().min(2048)]).to_string();
        if txt.contains("<svg") {
            let rid = self.svg_media(&String::from_utf8_lossy(&bytes), size)?;
            return Some((rid, size));
        }
        if self.p.pkg.has(part) {
            let rid = self.p.slides[self.si].rels.add_part(crate::picture::IMAGE_REL, part);
            return Some((rid, size));
        }
        let img = crate::picture::Image::from_bytes(bytes).ok()?;
        let media = crate::picture::add_media(&mut self.p.pkg, "ppt/media", &img);
        let rid = self.p.slides[self.si].rels.add_part(crate::picture::IMAGE_REL, &media);
        Some((rid, size))
    }

    /// An SVG as a picture: a PNG drawn from it (what every viewer shows), and the SVG itself
    /// (what PowerPoint shows, sharp at any size).
    fn svg_media(&mut self, src: &str, size: (f32, f32)) -> Option<String> {
        let opts = resvg::usvg::Options::default();
        let tree = resvg::usvg::Tree::from_str(src, &opts).ok()?;
        let scale = (1600.0 / size.0.max(size.1).max(1.0)).clamp(1.0, 4.0);
        let (w, h) = ((size.0 * scale).ceil().max(1.0) as u32, (size.1 * scale).ceil().max(1.0) as u32);
        let mut pm = resvg::tiny_skia::Pixmap::new(w, h)?;
        resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pm.as_mut());
        let png = pm.encode_png().ok()?;
        let img = crate::picture::Image::from_bytes(png).ok()?;
        let media = crate::picture::add_media(&mut self.p.pkg, "ppt/media", &img);
        let rid = self.p.slides[self.si].rels.add_part(crate::picture::IMAGE_REL, &media);
        let svg_part = self.p.pkg.free_name("ppt/media/image{}.svg");
        self.p.pkg.zip.write(&svg_part, src.as_bytes().to_vec());
        self.p.pkg.set_content_type(&svg_part, "image/svg+xml", true);
        let svg_rid = self.p.slides[self.si].rels.add_part(crate::picture::IMAGE_REL, &svg_part);
        Some(format!("{rid}|{svg_rid}"))
    }

    fn picture(&mut self, b: usize, op: f32, m: &Affine) -> Result<()> {
        let lay = self.lay();
        let bx = &lay.boxes[b];
        let BoxKind::Image(pic) = &bx.kind else { return Ok(()) };
        let s = &bx.style;
        let got = match &pic.svg {
            Some(raw) => super::svg_size(raw).and_then(|sz| self.svg_media(raw, sz).map(|r| (r, sz))),
            None => self.media(&pic.src),
        };
        let Some((rid, (nw, nh))) = got else {
            self.warnings.push(format!("picture not found: {}", if pic.src.is_empty() { "<svg>" } else { &pic.src }));
            return Ok(());
        };
        // The content box, fitted as object-fit says.
        let c = bx.content();
        let mut r = c;
        let mut crop = String::new();
        match s.object_fit.as_str() {
            "cover" => crop = cover_crop(nw, nh, c.w, c.h, &s.object_position),
            "contain" | "scale-down" => {
                let k = (c.w / nw).min(c.h / nh);
                let k = if s.object_fit == "scale-down" { k.min(1.0) } else { k };
                let (w, h) = (nw * k, nh * k);
                r = Rect { x: c.x + (c.w - w) / 2.0, y: c.y + (c.h - h) / 2.0, w, h };
            }
            "none" => {
                let (w, h) = (nw.min(c.w), nh.min(c.h));
                if nw > c.w || nh > c.h {
                    crop = cover_crop(nw, nh, w, h, &s.object_position);
                }
                r = Rect { x: c.x + (c.w - w) / 2.0, y: c.y + (c.h - h) / 2.0, w, h };
            }
            _ => {}
        }
        // Clipped by an ancestor with overflow: hidden (and its rounded corners).
        let mut geom_from = b;
        let mut a = bx.parent;
        while let Some(pi) = a {
            let pb = &lay.boxes[pi];
            if pb.style.overflow_hidden {
                let clip_r = pb.content();
                let (x0, y0) = (r.x.max(clip_r.x), r.y.max(clip_r.y));
                let (x1, y1) = ((r.x + r.w).min(clip_r.x + clip_r.w), (r.y + r.h).min(clip_r.y + clip_r.h));
                if x1 > x0 && y1 > y0 && (x0 > r.x + 0.5 || y0 > r.y + 0.5 || x1 < r.x + r.w - 0.5 || y1 < r.y + r.h - 0.5) && crop.is_empty() {
                    let f = |v: f32| ((v as f64) * 100000.0).round() as i64;
                    crop = format!("<a:srcRect l=\"{}\" t=\"{}\" r=\"{}\" b=\"{}\"/>", f((x0 - r.x) / r.w), f((y0 - r.y) / r.h), f((r.x + r.w - x1) / r.w), f((r.y + r.h - y1) / r.h));
                    r = Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
                }
                if pb.style.radius.iter().any(|(h, _)| h.px_or(pb.rect.w, 0.0) > 0.5) && s.radius.iter().all(|(h, _)| h.px_or(r.w, 0.0) < 0.5) {
                    geom_from = pi;
                }
                break;
            }
            a = pb.parent;
        }
        let geom = if geom_from == b { self.geometry(b).0 } else { self.geometry(geom_from).0 };
        let (xf, rect) = self.xfrm(r, m, "a:xfrm");
        let id = self.id();
        let name = self.name(Some(b), "Picture", id);
        let descr = if pic.alt.is_empty() { String::new() } else { format!(" descr=\"{}\"", xml::escape_attr_str(&pic.alt)) };
        let alpha = if op < 1.0 { format!("<a:alphaModFix amt=\"{}\"/>", pct(op as f64)) } else { String::new() };
        let blip = match rid.split_once('|') {
            Some((png, svg)) => format!("<a:blip r:embed=\"{png}\">{alpha}<a:extLst><a:ext uri=\"{{96DAC541-7B7A-43D3-8B79-37D633B846F1}}\"><asvg:svgBlip xmlns:asvg=\"http://schemas.microsoft.com/office/drawing/2016/SVG/main\" r:embed=\"{svg}\"/></a:ext></a:extLst></a:blip>"),
            None => format!("<a:blip r:embed=\"{rid}\">{alpha}</a:blip>"),
        };
        let ln = self.line_xml(s, op);
        let fx = effects(&s.box_shadow, op, bx.rect);
        let xml = format!(
            "<p:pic><p:nvPicPr><p:cNvPr id=\"{id}\" name=\"{}\"{descr}/><p:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></p:cNvPicPr><p:nvPr/></p:nvPicPr><p:blipFill>{blip}{crop}<a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>{xf}{geom}{ln}{fx}</p:spPr></p:pic>",
            xml::escape_attr_str(&name)
        );
        self.push(xml, rect, format!("{name}: picture"));
        Ok(())
    }

    fn table(&mut self, b: usize, op: f32, m: &Affine) -> Result<()> {
        let lay = self.lay();
        let bx = &lay.boxes[b];
        let BoxKind::Table { cols, rows, .. } = bx.kind else { return Ok(()) };
        // Column and row edges from the cells.
        let cells: Vec<usize> = bx.children.iter().copied().filter(|&c| lay.boxes[c].cell.is_some()).collect();
        if cells.is_empty() {
            return Ok(());
        }
        let nrows = cells.iter().map(|&c| lay.boxes[c].cell.as_ref().map(|x| x.row + x.rowspan).unwrap_or(0)).max().unwrap_or(rows).max(1);
        let mut xs: Vec<Option<(f32, f32)>> = vec![None; cols];
        let mut ys: Vec<Option<(f32, f32)>> = vec![None; nrows];
        for &c in &cells {
            let cell = lay.boxes[c].cell.as_ref().unwrap();
            let r = lay.boxes[c].rect;
            if cell.colspan == 1 && cell.col < cols {
                xs[cell.col] = Some(xs[cell.col].map(|(a, z)| (a.min(r.x), z.max(r.x + r.w))).unwrap_or((r.x, r.x + r.w)));
            }
            if cell.rowspan == 1 && cell.row < nrows {
                ys[cell.row] = Some(ys[cell.row].map(|(a, z)| (a.min(r.y), z.max(r.y + r.h))).unwrap_or((r.y, r.y + r.h)));
            }
        }
        let fill_gaps = |v: &mut Vec<Option<(f32, f32)>>, start: f32| {
            let mut last = start;
            for k in 0..v.len() {
                if v[k].is_none() {
                    v[k] = Some((last, last + 20.0));
                }
                last = v[k].unwrap().1;
            }
        };
        let x0 = cells.iter().map(|&c| lay.boxes[c].rect.x).fold(f32::INFINITY, f32::min);
        let y0 = cells.iter().map(|&c| lay.boxes[c].rect.y).fold(f32::INFINITY, f32::min);
        fill_gaps(&mut xs, x0);
        fill_gaps(&mut ys, y0);
        let widths: Vec<f32> = (0..cols).map(|k| if k + 1 < cols { xs[k + 1].unwrap().0 - xs[k].unwrap().0 } else { xs[k].unwrap().1 - xs[k].unwrap().0 }).collect();
        let heights: Vec<f32> = (0..nrows).map(|k| if k + 1 < nrows { ys[k + 1].unwrap().0 - ys[k].unwrap().0 } else { ys[k].unwrap().1 - ys[k].unwrap().0 }).collect();
        let total = Rect { x: x0, y: y0, w: widths.iter().sum(), h: heights.iter().sum() };
        // Each grid slot: the cell that starts there, or the merged cell covering it.
        let mut slot: Vec<Vec<Option<(usize, bool, bool)>>> = vec![vec![None; cols]; nrows];
        for &c in &cells {
            let cell = lay.boxes[c].cell.as_ref().unwrap();
            for r in cell.row..(cell.row + cell.rowspan).min(nrows) {
                for k in cell.col..(cell.col + cell.colspan).min(cols) {
                    slot[r][k] = Some((c, r == cell.row && k == cell.col, r != cell.row));
                }
            }
        }
        let table_style = &bx.style;
        let mut rows_xml = String::new();
        for r in 0..nrows {
            let mut tcs = String::new();
            for k in 0..cols {
                match slot[r][k] {
                    Some((c, true, _)) => tcs.push_str(&self.table_cell(c, op, table_style)),
                    Some((c, false, vmerge)) => {
                        let cell = lay.boxes[c].cell.as_ref().unwrap();
                        let h = if k != cell.col { " hMerge=\"1\"" } else { "" };
                        let v = if vmerge { " vMerge=\"1\"" } else { "" };
                        tcs.push_str(&format!("<a:tc{h}{v}><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:endParaRPr lang=\"en-US\" dirty=\"0\"/></a:p></a:txBody><a:tcPr/></a:tc>"));
                    }
                    None => tcs.push_str("<a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:endParaRPr lang=\"en-US\" dirty=\"0\"/></a:p></a:txBody><a:tcPr/></a:tc>"),
                }
            }
            rows_xml.push_str(&format!("<a:tr h=\"{}\">{tcs}</a:tr>", emu(heights[r])));
        }
        let grid: String = widths.iter().map(|w| format!("<a:gridCol w=\"{}\"/>", emu(*w))).collect();
        let tbl_fill = String::new();
        let (xf, rect) = self.xfrm(total, m, "p:xfrm");
        let id = self.id();
        let name = self.name(Some(b), "Table", id);
        let xml = format!(
            "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"{}\"/><p:cNvGraphicFramePr><a:graphicFrameLocks noGrp=\"1\"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr>{xf}<a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\"><a:tbl><a:tblPr>{tbl_fill}</a:tblPr><a:tblGrid>{grid}</a:tblGrid>{rows_xml}</a:tbl></a:graphicData></a:graphic></p:graphicFrame>",
            xml::escape_attr_str(&name)
        );
        self.push(xml, rect, format!("{name}: table {nrows}x{cols}"));
        Ok(())
    }

    fn table_cell(&mut self, c: usize, op: f32, table: &Style) -> String {
        let lay = self.lay();
        let bx = &lay.boxes[c];
        let s = &bx.style;
        let cell = bx.cell.clone().unwrap();
        let content = bx.content();
        let paras = self.paragraphs(c);
        let mut px = String::new();
        let mut prev: Option<f32> = None;
        for p in &paras {
            let r = lay.boxes[p.ifc].rect;
            let before = prev.map(|pb| (r.y - pb).max(0.0)).unwrap_or(0.0);
            prev = Some(r.y + r.h);
            let align = text_align(&lay.boxes[p.ifc].style);
            px.push_str(&self.para_xml(p, align, (r.x - content.x).max(0.0), (content.x + content.w - r.x - r.w).max(0.0), before, op, None));
        }
        if px.is_empty() {
            px = format!("<a:p>{}</a:p>", self.rpr(s, &[], None, None, op, None, "").replace("<a:rPr", "<a:endParaRPr").replace("</a:rPr>", "</a:endParaRPr>"));
        }
        let span = format!("{}{}", if cell.colspan > 1 { format!(" gridSpan=\"{}\"", cell.colspan) } else { String::new() }, if cell.rowspan > 1 { format!(" rowSpan=\"{}\"", cell.rowspan) } else { String::new() });
        let anchor = match s.vertical_align.as_str() {
            "middle" | "baseline" => "ctr",
            "bottom" => "b",
            _ => "t",
        };
        let pad = |k: usize| emu(s.padding[k].px_or(bx.rect.w, 0.0));
        let mut lns = String::new();
        for (k, tag) in [(3, "lnL"), (1, "lnR"), (0, "lnT"), (2, "lnB")] {
            let mut bd = s.border[k].clone();
            // The table's own border on its outer edges.
            if !bd.visible() && table.border[k].visible() {
                let outer = match k {
                    0 => cell.row == 0,
                    3 => cell.col == 0,
                    _ => false,
                };
                if outer {
                    bd = table.border[k].clone();
                }
            }
            if bd.visible() {
                let col = bd.color.clone().unwrap_or_else(|| s.color.clone());
                let dash = match bd.style.as_str() {
                    "dashed" => "<a:prstDash val=\"dash\"/>",
                    "dotted" => "<a:prstDash val=\"sysDot\"/>",
                    _ => "<a:prstDash val=\"solid\"/>",
                };
                lns.push_str(&format!("<a:{tag} w=\"{}\">{}{dash}</a:{tag}>", emu(bd.width), solid(&col, op)));
            } else {
                lns.push_str(&format!("<a:{tag} w=\"0\"><a:noFill/></a:{tag}>"));
            }
        }
        // The cell's background, else its row's.
        let row_bg = cell.tr.and_then(|tr| self.page.styles.of[tr].as_ref()).map(|rs| rs.background_color.clone()).filter(|c| c.visible());
        let fill = if s.background_color.visible() {
            solid(&s.background_color, op)
        } else if let Some(rb) = row_bg {
            solid(&rb, op)
        } else if table.background_color.visible() {
            solid(&table.background_color, op)
        } else {
            "<a:noFill/>".into()
        };
        format!(
            "<a:tc{span}><a:txBody><a:bodyPr/><a:lstStyle/>{px}</a:txBody><a:tcPr marL=\"{}\" marR=\"{}\" marT=\"{}\" marB=\"{}\" anchor=\"{anchor}\">{lns}{fill}</a:tcPr></a:tc>",
            pad(3),
            pad(1),
            pad(0),
            pad(2)
        )
    }

    // ── Placeholders, copies, groups ─────────────────────────────────────────────────────

    /// `data-ph` elements: their text into the slide's placeholders.
    fn placeholders(&mut self) -> Result<()> {
        let dom = &self.page.dom;
        let mut todo = Vec::new();
        for i in 0..dom.nodes.len() {
            if let Some(ph) = dom.attr(i, "data-ph") {
                // Not in a part of the page that is not shown (another slide's section).
                let mut a = dom.nodes[i].parent;
                let mut shown = true;
                while let Some(x) = a {
                    if self.page.styles.of[x].as_ref().map(|s| s.display == Display::None).unwrap_or(false) {
                        shown = false;
                        break;
                    }
                    a = dom.nodes[x].parent;
                }
                if shown {
                    todo.push((i, ph.to_string()));
                }
            }
        }
        for (el, which) in todo {
            let addr = self.find_placeholder(&which)?;
            let flow = layout::flow(&self.page.dom, &self.page.styles, &super::measure::Measurer::new(self.fonts), &self.page.theme, el);
            let base = self.page.styles.of[el].clone().unwrap_or_else(Style::initial);
            // The element's own author styles apply; the rest is the placeholder's.
            let author: Vec<String> = self.page.styles.author.get(el).cloned().unwrap_or_default();
            let mut base_for_runs = base.clone();
            for k in &author {
                match k.as_str() {
                    "color" => base_for_runs.color = Color { r: 1, g: 2, b: 3, a: 0.5, scheme: Some("?".into()), mods: Vec::new(), current: false },
                    "font-size" | "font" => base_for_runs.font_size = -1.0,
                    "font-weight" => base_for_runs.font_weight = if base.bold() { 400 } else { 700 },
                    "font-style" => base_for_runs.italic = !base.italic,
                    "font-family" => base_for_runs.font_family = vec!["?".into()],
                    _ => {}
                }
            }
            let mut px = String::new();
            for (k, p) in flow.boxes.iter().enumerate() {
                let _ = k;
                let align = if author.iter().any(|a| a == "text-align") { Some(text_align(&p.style)) } else { None };
                px.push_str(&self.flow_para_xml(&flow, p, align, &base_for_runs));
            }
            let target = self.p.resolve(&addr)?;
            if let Target::Shape(si, loc) = target {
                let el_x = crate::text::at_mut(&mut self.p.slides[si].doc.root, &loc.path);
                // Kept by `set --html`.
                el_x.remove_attr(xml::NONE, "docu-old");
                // Slide numbers, dates and footers keep their fields.
                if matches!(loc.placeholder.as_ref().map(|p| p.0.as_str()), Some("sldNum" | "dt" | "ftr")) {
                    continue;
                }
                if let Some(id) = el_x.elements().find(|c| c.local().starts_with("nv")).and_then(|nv| nv.child(P, "cNvPr")).and_then(|c| c.attr_ns(xml::NONE, "id")).and_then(|v| v.parse().ok()) {
                    self.filled.push(id);
                }
                let tb = match el_x.child_mut(P, "txBody") {
                    Some(t) => t,
                    None => continue,
                };
                tb.children.retain(|n| n.as_element().map(|e| !e.is(A, "p")).unwrap_or(true));
                for f in xml::fragment(&px, &[("a", A), ("r", R)])? {
                    tb.children.push(Node::Element(f));
                }
                self.lines.push(format!("{addr}: placeholder \"{}\"", clip(&dom.text_content(el).split_whitespace().collect::<Vec<_>>().join(" "), 40)));
            }
        }
        Ok(())
    }

    fn flow_para_xml(&mut self, flow: &layout::Flow, p: &layout::FlowPara, align: Option<&str>, base: &Style) -> String {
        let mut runs = String::new();
        for it in &p.items {
            match it {
                Item::Text { text, style, deco, link, mark, .. } => {
                    let rpr = self.rpr(style, deco, link.as_deref(), mark.as_ref(), 1.0, Some(base), text);
                    for (k, part) in text.split('\n').enumerate() {
                        if k > 0 {
                            runs.push_str(&format!("<a:br>{rpr}</a:br>"));
                        }
                        if !part.is_empty() {
                            runs.push_str(&format!("<a:r>{rpr}<a:t>{}</a:t></a:r>", xml::escape(part)));
                        }
                    }
                }
                Item::Br { style } => runs.push_str(&format!("<a:br>{}</a:br>", self.rpr(style, &[], None, None, 1.0, Some(base), ""))),
            }
        }
        let _ = flow;
        let algn = align.map(|a| format!(" algn=\"{a}\"")).unwrap_or_default();
        let lvl = if p.level > 0 { format!(" lvl=\"{}\"", p.level.min(8)) } else { String::new() };
        let ppr = if algn.is_empty() && lvl.is_empty() { String::new() } else { format!("<a:pPr{algn}{lvl}/>") };
        format!("<a:p>{ppr}{runs}<a:endParaRPr lang=\"en-US\" dirty=\"0\"/></a:p>")
    }

    /// The slide's placeholder named by `data-ph` (title, body, subtitle, an idx), made from the
    /// layout's when the slide has none.
    fn find_placeholder(&mut self, which: &str) -> Result<String> {
        let w = which.trim().to_ascii_lowercase();
        let matches = |t: &str, idx: &str| -> bool {
            match w.as_str() {
                "title" => t == "title" || t == "ctrTitle",
                "subtitle" | "subtitle." => t == "subTitle",
                "body" | "content" => t == "body" || (t.is_empty() && !idx.is_empty()) || t == "obj",
                n if n.chars().all(|c| c.is_ascii_digit()) => idx == n,
                other => t.eq_ignore_ascii_case(other),
            }
        };
        let shapes = Pptx::shapes(&self.p.slides[self.si].doc);
        for sh in &shapes {
            if let Some((t, idx)) = &sh.placeholder {
                if matches(t, idx) {
                    return Ok(format!("s{}.{}", self.si + 1, sh.id));
                }
            }
        }
        // From the layout.
        let lp = self.p.slides[self.si].layout.clone().ok_or_else(|| err("the slide has no layout"))?;
        let ld = self.p.pkg.xml(&lp)?;
        for sh in Pptx::shapes(&ld) {
            let Some((t, idx)) = &sh.placeholder else { continue };
            if !matches(t, idx) {
                continue;
            }
            let id = self.id();
            let ph = format!("<p:ph{}{}/>", if t.is_empty() { String::new() } else { format!(" type=\"{t}\"") }, if idx.is_empty() { String::new() } else { format!(" idx=\"{idx}\"") });
            let src = format!("<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{}\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr>{ph}</p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:endParaRPr lang=\"en-US\" dirty=\"0\"/></a:p></p:txBody></p:sp>", xml::escape_attr_str(&sh.name));
            let (pp, ap, rp) = self.pfx.clone();
            let doc = &mut self.p.slides[self.si].doc;
            let el = xml::fragment(&retag(&src, &pp, &ap, &rp), &[(pp.as_str(), P), (ap.as_str(), A), (rp.as_str(), R)])?.remove(0);
            let tree = Pptx::sp_tree_path(doc).ok_or_else(|| err("the slide has no shape tree"))?;
            let tree_el = crate::text::at_mut(&mut doc.root, &tree);
            // After the group properties (placeholders first, under the new shapes).
            let at_i = tree_el.children.iter().position(|n| n.as_element().map(|e| !e.local().starts_with("nvGrpSpPr") && !e.local().starts_with("grpSpPr")).unwrap_or(false)).unwrap_or(tree_el.children.len());
            tree_el.children.insert(at_i, Node::Element(el));
            let shapes = Pptx::shapes(&self.p.slides[self.si].doc);
            let sid = shapes.iter().find(|s| s.placeholder.as_ref().map(|(t2, i2)| t2 == t && i2 == idx).unwrap_or(false)).map(|s| s.id.clone()).unwrap_or_default();
            return Ok(format!("s{}.{sid}", self.si + 1));
        }
        Err(err(format!("data-ph=\"{which}\": the slide and its layout have no such placeholder")))
    }

    /// `data-like="s3.sh4"`: that shape, as it looks, in this box, with this box's text.
    fn like(&mut self, b: usize, src: &str, m: &Affine) -> Result<()> {
        let target = self.p.resolve(src)?;
        let Target::Shape(ssi, loc) = target else { return Err(err(format!("data-like=\"{src}\" is not a shape"))) };
        let mut el = crate::render::look::standalone(self.p, ssi, &loc)?;
        el.walk_mut(&mut |e| {
            e.remove_attr(xml::NONE, "docu-old");
        });
        let lay = self.lay();
        let bx = &lay.boxes[b];
        let (x, y, w, h, rot) = self.place_rect(bx.rect, m);
        set_xfrm(&mut el, x, y, w, h, rot);
        // New ids, its text.
        let id = self.id();
        let name = self.attr(b, "data-name").or_else(|| self.attr(b, "id")).map(|s| s.to_string());
        if let Some(nv) = el.elements_mut().find(|c| c.local().starts_with("nv")) {
            if let Some(c) = nv.child_mut(P, "cNvPr") {
                c.set_attr("id", xml::NONE, &id.to_string());
                if let Some(n) = &name {
                    c.set_attr("name", xml::NONE, n);
                }
            }
        }
        let text = self.page.dom.text_content(bx.el.unwrap_or(0));
        let lines: Vec<String> = {
            let flow = layout::flow(&self.page.dom, &self.page.styles, &super::measure::Measurer::new(self.fonts), &self.page.theme, bx.el.unwrap_or(0));
            flow.boxes.iter().map(|p| p.items.iter().map(|i| match i {
                Item::Text { text, .. } => text.clone(),
                Item::Br { .. } => "\u{b}".into(),
            }).collect::<String>()).collect()
        };
        if !text.trim().is_empty() {
            // A shape without text gets a text body (centred, as PowerPoint gives a shape's text).
            if el.is(P, "sp") && el.child(P, "txBody").is_none() {
                let (pp, ap, rp) = self.pfx.clone();
                let src = retag("<p:txBody><a:bodyPr rtlCol=\"0\" anchor=\"ctr\"/><a:lstStyle/><a:p><a:pPr algn=\"ctr\"/><a:r><a:rPr lang=\"ko-KR\" dirty=\"0\"/><a:t></a:t></a:r></a:p></p:txBody>", &pp, &ap, &rp);
                let tb = xml::fragment(&src, &[(pp.as_str(), P), (ap.as_str(), A), (rp.as_str(), R)])?.remove(0);
                el.children.push(Node::Element(tb));
            }
            if let Some(tb) = el.child_mut(P, "txBody") {
                crate::pptx::set_body_text(tb, &lines.join("\n"));
            }
        }
        // Renumber inner ids (groups).
        let mut n = self.next_id;
        el.walk_mut(&mut |e| {
            if e.local() == "cNvPr" && e.attr_ns(xml::NONE, "id") != Some(&id.to_string()) {
                e.set_attr("id", xml::NONE, &n.to_string());
                n += 1;
            }
        });
        self.next_id = n;
        // Relationships the copy needs (pictures, links) come from its slide.
        if ssi != self.si {
            return Err(err(format!("data-like=\"{src}\": the shape must be on the same slide or be copied first (docu copy)")));
        }
        let shown = name.clone().unwrap_or_else(|| el.elements().find(|c| c.local().starts_with("nv")).and_then(|nv| nv.child(P, "cNvPr")).and_then(|c| c.attr_ns(xml::NONE, "name")).unwrap_or("").to_string());
        let label = format!("{shown}: like {src}");
        self.shapes.push(Shape { xml: String::new(), el: Some(el), rect: (x, y, w, h), label });
        Ok(())
    }

    fn group(&mut self, b: usize, start: usize) {
        let kids: Vec<Shape> = self.shapes.drain(start..).collect();
        let (mut x0, mut y0, mut x1, mut y1) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
        for k in &kids {
            x0 = x0.min(k.rect.0);
            y0 = y0.min(k.rect.1);
            x1 = x1.max(k.rect.0 + k.rect.2);
            y1 = y1.max(k.rect.1 + k.rect.3);
        }
        let id = self.id();
        let name = self.name(Some(b), "Group", id);
        let inner = "";
        let xml = format!(
            "<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"{id}\" name=\"{}\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"{x0}\" y=\"{y0}\"/><a:ext cx=\"{}\" cy=\"{}\"/><a:chOff x=\"{x0}\" y=\"{y0}\"/><a:chExt cx=\"{}\" cy=\"{}\"/></a:xfrm></p:grpSpPr>{inner}</p:grpSp>",
            xml::escape_attr_str(&name),
            x1 - x0,
            y1 - y0,
            x1 - x0,
            y1 - y0
        );
        let label = format!("{name}: group of {}", kids.len());
        self.shapes.push(Shape { xml, el: None, rect: (x0, y0, x1 - x0, y1 - y0), label });
        self.group_kids.push((self.shapes.len() - 1, kids));
    }

    fn push(&mut self, xml: String, rect: (i64, i64, i64, i64), label: String) {
        self.shapes.push(Shape { xml, el: None, rect, label });
    }

    fn element_of(&self, s: Shape) -> Result<Element> {
        if let Some(e) = s.el {
            return Ok(e);
        }
        let (pp, ap, rp) = &self.pfx;
        let src = retag(&s.xml, pp, ap, rp);
        Ok(xml::fragment(&src, &[(pp.as_str(), P), (ap.as_str(), A), (rp.as_str(), R)])?.remove(0))
    }

    /// The shapes onto the slide's shape tree.
    fn commit(&mut self) -> Result<()> {
        let shapes = std::mem::take(&mut self.shapes);
        let mut groups = std::mem::take(&mut self.group_kids);
        let mut els = Vec::new();
        let mut labels = Vec::new();
        for (k, s) in shapes.into_iter().enumerate() {
            labels.push((s.label.clone(), s.rect));
            let mut el = self.element_of(s)?;
            // A group's shapes go inside it (nested groups too).
            fn fill(em: &Em, el: &mut Element, k: usize, groups: &mut Vec<(usize, Vec<Shape>)>) -> Result<()> {
                if let Some(pos) = groups.iter().position(|(g, _)| *g == k) {
                    let (_, kids) = groups.remove(pos);
                    for kid in kids {
                        el.children.push(Node::Element(em.element_of(kid)?));
                    }
                }
                Ok(())
            }
            fill(self, &mut el, k, &mut groups)?;
            els.push(el);
        }
        let doc = &mut self.p.slides[self.si].doc;
        let tree = Pptx::sp_tree_path(doc).ok_or_else(|| err("the slide has no shape tree"))?;
        let tree_el = crate::text::at_mut(&mut doc.root, &tree);
        let mut at_i = tree_el.position(P, "extLst").unwrap_or(tree_el.children.len());
        for el in els {
            tree_el.children.insert(at_i, Node::Element(el));
            at_i += 1;
        }
        // Addresses.
        let all = Pptx::shapes(&self.p.slides[self.si].doc);
        for (label, rect) in &labels {
            let name = label.split(": ").next().unwrap_or("");
            let addr = all.iter().rev().find(|x| x.name == name && !x.id.contains('.')).map(|x| format!("s{}.{}", self.si + 1, x.id)).unwrap_or_default();
            let (x, y, w, h) = *rect;
            self.lines.push(format!("{addr} {label} at {:.1},{:.1}cm {:.1}x{:.1}cm", x as f64 / 360000.0, y as f64 / 360000.0, w as f64 / 360000.0, h as f64 / 360000.0));
        }
        Ok(())
    }
}

struct ParaSrc {
    ifc: usize,
    li: Option<usize>,
    marker: Option<layout::Marker>,
    level: usize,
}

fn vertical(lay: &Layout, b: usize) -> bool {
    let x = &lay.boxes[b];
    let flow_kids = x.children.iter().filter(|&&c| !lay.boxes[c].style.is_positioned_out()).count();
    match x.kind {
        BoxKind::Block | BoxKind::Text(_) => true,
        BoxKind::Flex => x.style.flex_direction == "column" || flow_kids <= 1,
        BoxKind::Grid => flow_kids <= 1 || x.style.grid_template_columns.len() <= 1 && x.children.windows(2).all(|w| lay.boxes[w[1]].rect.y >= lay.boxes[w[0]].rect.y + lay.boxes[w[0]].rect.h - 0.5),
        _ => false,
    }
}

pub fn decorated(s: &Style) -> bool {
    s.background_color.visible() || !s.background_image.is_empty() || s.border.iter().any(|b| b.visible()) || !s.box_shadow.is_empty()
}

/// The border width when all four sides are the same visible border.
fn uniform_border(s: &Style) -> Option<f32> {
    let b0 = &s.border[0];
    if !b0.visible() {
        return None;
    }
    if s.border.iter().all(|b| b.visible() && (b.width - b0.width).abs() < 0.01 && b.style == b0.style && b.color == b0.color) {
        Some(b0.width)
    } else {
        None
    }
}

fn text_align(s: &Style) -> &'static str {
    match s.text_align.as_str() {
        "center" => "ctr",
        "right" | "end" => {
            if s.rtl && s.text_align == "end" {
                "l"
            } else {
                "r"
            }
        }
        "justify" => "just",
        _ => "l",
    }
}

fn first_text_style(inl: &layout::Inline) -> Option<&Style> {
    inl.items.iter().find_map(|i| match i {
        Item::Text { style, text, .. } if !text.trim().is_empty() => Some(&**style),
        _ => None,
    })
}

enum Bullet {
    Char(String, &'static str),
    Auto(&'static str, i64),
}

fn bullet_of(m: &layout::Marker) -> Bullet {
    match m.kind.as_str() {
        "decimal" | "decimal-leading-zero" => Bullet::Auto("arabicPeriod", m.index),
        "lower-alpha" | "lower-latin" => Bullet::Auto("alphaLcPeriod", m.index),
        "upper-alpha" | "upper-latin" => Bullet::Auto("alphaUcPeriod", m.index),
        "lower-roman" => Bullet::Auto("romanLcPeriod", m.index),
        "upper-roman" => Bullet::Auto("romanUcPeriod", m.index),
        "hangul" | "korean-hangul-formal" => Bullet::Auto("hangulKoreanPeriod", m.index),
        "circle" => Bullet::Char("○".into(), "Arial"),
        "square" => Bullet::Char("▪".into(), "Arial"),
        k if k.starts_with('"') => Bullet::Char(k[1..].chars().next().map(|c| c.to_string()).unwrap_or_else(|| "•".into()), "Arial"),
        _ => Bullet::Char("•".into(), "Arial"),
    }
}

/// A color as DrawingML (a theme color stays one), with its alpha times `op`.
pub fn clr(c: &Color, op: f32) -> String {
    let a = c.a * op;
    let mut kids = String::new();
    for (k, v) in &c.mods {
        kids.push_str(&format!("<a:{k} val=\"{v}\"/>"));
    }
    if a < 0.999 {
        kids.push_str(&format!("<a:alpha val=\"{}\"/>", pct(a as f64)));
    }
    match &c.scheme {
        Some(s) => {
            if kids.is_empty() {
                format!("<a:schemeClr val=\"{s}\"/>")
            } else {
                format!("<a:schemeClr val=\"{s}\">{kids}</a:schemeClr>")
            }
        }
        None => {
            if kids.is_empty() {
                format!("<a:srgbClr val=\"{}\"/>", c.hex())
            } else {
                format!("<a:srgbClr val=\"{}\">{kids}</a:srgbClr>", c.hex())
            }
        }
    }
}

pub fn solid(c: &Color, op: f32) -> String {
    format!("<a:solidFill>{}</a:solidFill>", clr(c, op))
}

fn gradient_stops(stops: &[(Color, Option<f32>)], op: f32) -> String {
    let n = stops.len();
    stops
        .iter()
        .enumerate()
        .map(|(i, (c, p))| {
            let pos = p.unwrap_or(if n > 1 { i as f32 / (n - 1) as f32 } else { 0.0 });
            format!("<a:gs pos=\"{}\">{}</a:gs>", pct(pos.clamp(0.0, 1.0) as f64), clr(c, op))
        })
        .collect()
}

fn shadow_xml(sh: &Shadow, op: f32, r: Option<Rect>) -> String {
    let dist = (sh.x * sh.x + sh.y * sh.y).sqrt();
    let dir = if dist > 0.0 { ((sh.y.atan2(sh.x).to_degrees() as f64).rem_euclid(360.0) * 60000.0).round() as i64 } else { 0 };
    let scale = match r {
        Some(r) if sh.spread.abs() > 0.01 && r.w > 0.0 && r.h > 0.0 => format!(" sx=\"{}\" sy=\"{}\"", pct(((r.w + 2.0 * sh.spread) / r.w) as f64), pct(((r.h + 2.0 * sh.spread) / r.h) as f64)),
        _ => String::new(),
    };
    let tag = if sh.inset { "innerShdw" } else { "outerShdw" };
    let algn = if sh.inset { String::new() } else { " algn=\"ctr\" rotWithShape=\"0\"".to_string() };
    format!("<a:{tag} blurRad=\"{}\" dist=\"{}\" dir=\"{dir}\"{scale}{algn}>{}</a:{tag}>", emu(sh.blur), emu(dist), clr(&sh.color, op))
}

fn effects(shadows: &[Shadow], op: f32, r: Rect) -> String {
    match shadows.iter().find(|s| !s.inset).or_else(|| shadows.first()) {
        Some(sh) => format!("<a:effectLst>{}</a:effectLst>", shadow_xml(sh, op, Some(r))),
        None => String::new(),
    }
}

/// The crop that shows a `nw`×`nh` picture covering `w`×`h`, placed as `position` says.
fn cover_crop(nw: f32, nh: f32, w: f32, h: f32, position: &str) -> String {
    if nw <= 0.0 || nh <= 0.0 || w <= 0.0 || h <= 0.0 {
        return String::new();
    }
    let (ia, ba) = (nw / nh, w / h);
    let pos = |axis_words: &[&str], default: f32| -> f32 {
        let ws: Vec<&str> = position.split_whitespace().collect();
        for wd in &ws {
            match *wd {
                "left" | "top" if axis_words.contains(wd) => return 0.0,
                "right" | "bottom" if axis_words.contains(wd) => return 1.0,
                _ => {}
            }
        }
        default
    };
    let f = |v: f32| ((v as f64) * 100000.0).round() as i64;
    if ia > ba {
        let vis = ba / ia;
        let px = pos(&["left", "right"], 0.5);
        let cut = 1.0 - vis;
        format!("<a:srcRect l=\"{}\" r=\"{}\"/>", f(cut * px), f(cut * (1.0 - px)))
    } else if ia < ba {
        let vis = ia / ba;
        let py = pos(&["top", "bottom"], 0.5);
        let cut = 1.0 - vis;
        format!("<a:srcRect t=\"{}\" b=\"{}\"/>", f(cut * py), f(cut * (1.0 - py)))
    } else {
        String::new()
    }
}

fn set_xfrm(el: &mut Element, x: i64, y: i64, w: i64, h: i64, rot: f64) {
    let xf = if el.is(P, "graphicFrame") {
        el.child_mut(P, "xfrm")
    } else {
        let props = if el.is(P, "grpSp") { "grpSpPr" } else { "spPr" };
        el.child_mut(P, props).and_then(|s| s.child_mut(A, "xfrm"))
    };
    let Some(xf) = xf else { return };
    if rot.abs() > 0.01 {
        xf.set_attr("rot", xml::NONE, &((rot.rem_euclid(360.0) * 60000.0).round() as i64).to_string());
    }
    if let Some(off) = xf.child_mut(A, "off") {
        off.set_attr("x", xml::NONE, &x.to_string());
        off.set_attr("y", xml::NONE, &y.to_string());
    }
    if let Some(ext) = xf.child_mut(A, "ext") {
        ext.set_attr("cx", xml::NONE, &w.to_string());
        ext.set_attr("cy", xml::NONE, &h.to_string());
    }
}

fn retag(src: &str, pp: &str, ap: &str, rp: &str) -> String {
    let mut s = src.to_string();
    for (usual, actual) in [("p", pp), ("a", ap), ("r", rp)] {
        if actual != usual {
            s = s.replace(&format!("<{usual}:"), &format!("<{actual}:")).replace(&format!("</{usual}:"), &format!("</{actual}:")).replace(&format!(" {usual}:"), &format!(" {actual}:"));
        }
    }
    s
}

fn clip(s: &str, n: usize) -> String {
    let t: String = s.chars().take(n).collect();
    if s.chars().count() > n {
        format!("{t}…")
    } else {
        t
    }
}

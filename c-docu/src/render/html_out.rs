//! Slides as HTML and CSS (`docu html deck.pptx s3`): each slide a 1280×720-px `<section>`, each
//! shape an absolutely placed element with its look as CSS — the theme's colors and fonts as
//! `var(--accent1)` and `var(--font-major)`, text boxes as padding and paragraphs, bullets as
//! lists, pictures as `<img>`, tables as `<table>`, shapes CSS cannot draw kept by `data-geom`
//! (and `data-like` for what only a copy keeps). Looks used more than once become classes named
//! after their shapes. `docu insert FILE SLIDE --html` reads it back.

use super::look::{self, body_paras, ph_of, shape_look, slide_ctx, Cache, Look, SlideCtx};
use super::office;
use super::pptx::{scheme_name, Ctx, Inherit, Inherits};
use super::world::Fonts;
use crate::pptx::{Pptx, ShapeLoc};
use crate::text::at;
use crate::xml::{Element, A, NONE, P, R};
use crate::Result;
use std::collections::HashMap;

const EMU_PX: f64 = 9525.0;

fn px(emu: f64) -> String {
    format!("{}px", look::num(emu / EMU_PX))
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn esc_attr(s: &str) -> String {
    esc(s).replace('"', "&quot;")
}

pub struct Options {
    /// Where pictures are written (a folder) and how the page refers to it; none: by their part
    /// names in the package (which `insert --html` reads back from the same deck).
    pub media: Option<(std::path::PathBuf, String)>,
    /// Only the style sheet.
    pub css_only: bool,
}

/// An element being written.
#[derive(Default, Clone)]
struct H {
    tag: String,
    attrs: Vec<(String, String)>,
    /// Placement (stays inline).
    place: Vec<(String, String)>,
    /// Look (may become a class).
    look: Vec<(String, String)>,
    /// What the class would be called.
    role: String,
    kids: Vec<HNode>,
}

#[derive(Clone)]
enum HNode {
    El(H),
    Text(String),
}

struct Out<'a> {
    p: &'a Pptx,
    fonts: &'a Fonts,
    opts: &'a Options,
    media: HashMap<String, String>,
    theme_names: (String, String),
}

/// `docu html FILE [ADDR...]` for a presentation.
pub fn pptx(p: &Pptx, file: &str, addrs: &[String], fonts: &Fonts, opts: &Options) -> Result<String> {
    let slides = look::slides_named(p, addrs)?;
    let shape_filter: Vec<&String> = addrs.iter().filter(|a| a.contains(".sh")).collect();
    let mut cache = Cache::default();
    let first = slides.first().copied().unwrap_or(0);
    let sc0 = slide_ctx(p, first.min(p.slides.len().saturating_sub(1)), &mut cache);
    let mut o = Out { p, fonts, opts, media: HashMap::new(), theme_names: (sc0.theme.major_latin.clone(), sc0.theme.minor_latin.clone()) };
    let mut sections = Vec::new();
    if !opts.css_only {
        for &si in &slides {
            let sc = slide_ctx(p, si, &mut cache);
            sections.push(o.slide(si, &sc, &shape_filter)?);
        }
    }
    // Looks used more than once become classes.
    let mut counts: HashMap<String, (usize, String)> = HashMap::new();
    for s in &sections {
        count_looks(s, &mut counts);
    }
    let mut classes: Vec<(String, String)> = Vec::new();
    let mut by_look: HashMap<String, String> = HashMap::new();
    let mut keys: Vec<(&String, &(usize, String))> = counts.iter().filter(|(_, (n, role))| *n >= 2 || !generic_role(role)).collect();
    keys.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then(a.0.cmp(b.0)));
    for (key, (_, role)) in keys {
        let decl = key.split_once('\u{1}').map(|(_, d)| d.to_string()).unwrap_or_default();
        let mut name = role.clone();
        let mut k = 2;
        while classes.iter().any(|(n, _)| *n == name) {
            name = format!("{role}-{k}");
            k += 1;
        }
        classes.push((name.clone(), decl));
        by_look.insert(key.clone(), name);
    }
    for s in sections.iter_mut() {
        apply_classes(s, &by_look);
    }
    // The page.
    let (sw, sh) = p.slide_size();
    let mut css = String::new();
    css.push_str(&format!("/* {file} as HTML (docu html): each slide a section of {} × {} px, each shape placed absolutely.\n   The theme's colors and fonts are variables: write var(--accent1), var(--font-major) in new pages\n   and they stay the theme's (docu insert FILE SLIDE --html PAGE). */\n", look::num(sw as f64 / EMU_PX), look::num(sh as f64 / EMU_PX)));
    css.push_str(":root {\n");
    let theme = super::look::web_theme(p, first.min(p.slides.len().saturating_sub(1)));
    for (k, v) in &theme.colors {
        css.push_str(&format!("  --{k}: #{v};\n"));
    }
    css.push_str(&format!("  --font-major: {};\n  --font-minor: {};\n}}\n", font_list(&theme.major, &theme.major_ea), font_list(&theme.minor, &theme.minor_ea)));
    css.push_str("html { font-size: 18pt; color: var(--tx1); font-family: var(--font-minor); }\nbody { margin: 0; }\n");
    css.push_str(&format!(".slide {{ position: relative; width: {}; height: {}; overflow: hidden; }}\n", px(sw as f64), px(sh as f64)));
    css.push_str(".slide > *, .group > * { position: absolute; box-sizing: border-box; margin: 0; }\n.slide p { margin: 0; }\n.slide ul, .slide ol { margin: 0; padding: 0; }\n.text { display: flex; flex-direction: column; }\n");
    for (name, decl) in &classes {
        css.push_str(&format!(".{name} {{ {decl} }}\n"));
    }
    if opts.css_only {
        return Ok(css);
    }
    let mut body = String::new();
    for s in &sections {
        write_h(s, 0, &mut body);
    }
    Ok(format!("<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<title>{}</title>\n<style>\n{css}</style>\n</head>\n<body>\n{body}</body>\n</html>\n", esc(file)))
}

fn font_list(latin: &str, ea: &str) -> String {
    let q = |f: &str| crate::web::style::quote_family(f);
    if !ea.is_empty() && ea != latin {
        format!("{}, {}", q(latin), q(ea))
    } else {
        q(latin)
    }
}

fn decl_string(d: &[(String, String)]) -> String {
    d.iter().map(|(k, v)| format!("{k}: {v};")).collect::<Vec<_>>().join(" ")
}

/// Elements of the same role and look share a class; named roles (a shape called card-01)
/// get theirs even when used once.
fn look_key(h: &H) -> String {
    format!("{}\u{1}{}", h.role, decl_string(&h.look))
}

fn generic_role(r: &str) -> bool {
    r == "text" || r == "shape" || r == "picture" || r.starts_with("ph-")
}

fn count_looks(h: &H, counts: &mut HashMap<String, (usize, String)>) {
    if !h.look.is_empty() && !h.role.is_empty() {
        let e = counts.entry(look_key(h)).or_insert((0, h.role.clone()));
        e.0 += 1;
    }
    for k in &h.kids {
        if let HNode::El(x) = k {
            count_looks(x, counts);
        }
    }
}

fn apply_classes(h: &mut H, by: &HashMap<String, String>) {
    if !h.look.is_empty() {
        if let Some(c) = by.get(&look_key(h)) {
            h.attrs.insert(0, ("class".into(), c.clone()));
            h.look.clear();
        }
    }
    for k in h.kids.iter_mut() {
        if let HNode::El(x) = k {
            apply_classes(x, by);
        }
    }
}

fn write_h(h: &H, depth: usize, out: &mut String) {
    let ind = "  ".repeat(depth);
    let mut attrs = String::new();
    // A class given by role and one from repetition: join them.
    let mut classes: Vec<String> = Vec::new();
    for (k, v) in &h.attrs {
        if k == "class" {
            classes.push(v.clone());
        }
    }
    if !classes.is_empty() {
        attrs.push_str(&format!(" class=\"{}\"", esc_attr(&classes.join(" "))));
    }
    for (k, v) in &h.attrs {
        if k != "class" {
            attrs.push_str(&format!(" {k}=\"{}\"", esc_attr(v)));
        }
    }
    let mut style: Vec<(String, String)> = h.place.clone();
    style.extend(h.look.iter().cloned());
    if !style.is_empty() {
        attrs.push_str(&format!(" style=\"{}\"", esc_attr(&decl_string(&style))));
    }
    if h.tag == "img" || h.tag == "col" {
        out.push_str(&format!("{ind}<{}{attrs}>\n", h.tag));
        return;
    }
    let inline = h.kids.iter().all(|k| matches!(k, HNode::Text(_)) || matches!(k, HNode::El(x) if matches!(x.tag.as_str(), "span" | "b" | "i" | "a" | "br")));
    if inline {
        out.push_str(&format!("{ind}<{}{attrs}>", h.tag));
        for k in &h.kids {
            write_inline(k, out);
        }
        out.push_str(&format!("</{}>\n", h.tag));
    } else {
        out.push_str(&format!("{ind}<{}{attrs}>\n", h.tag));
        for k in &h.kids {
            match k {
                HNode::El(x) => write_h(x, depth + 1, out),
                HNode::Text(t) => out.push_str(&format!("{ind}  {}\n", esc(t))),
            }
        }
        out.push_str(&format!("{ind}</{}>\n", h.tag));
    }
}

fn write_inline(k: &HNode, out: &mut String) {
    match k {
        HNode::Text(t) => out.push_str(&esc(t)),
        HNode::El(x) if x.tag == "br" => out.push_str("<br>"),
        HNode::El(x) => {
            let mut style = x.place.clone();
            style.extend(x.look.iter().cloned());
            let mut attrs = String::new();
            for (k, v) in &x.attrs {
                attrs.push_str(&format!(" {k}=\"{}\"", esc_attr(v)));
            }
            if !style.is_empty() {
                attrs.push_str(&format!(" style=\"{}\"", esc_attr(&decl_string(&style))));
            }
            out.push_str(&format!("<{}{attrs}>", x.tag));
            for c in &x.kids {
                write_inline(c, out);
            }
            out.push_str(&format!("</{}>", x.tag));
        }
    }
}

/// A shape's name as a class: `card-01-title` → `card-title`, generic names → none.
fn role_of(name: &str, fallback: &str) -> String {
    let n = name.trim().to_lowercase();
    let generic = ["textbox", "text box", "text", "rectangle", "rounded rectangle", "picture", "title", "subtitle", "content placeholder", "text placeholder", "group", "table", "oval", "shape", "straight connector", "connector", "freeform", "chart", "graphic", "image", "직사각형", "텍스트 상자", "그림", "제목", "부제목", "내용 개체 틀", "텍스트 개체 틀", "그룹", "표", "타원"];
    let base: String = n.split(|c: char| c.is_ascii_digit()).collect::<Vec<_>>().join("").replace("--", "-");
    let base = base.trim_matches(|c: char| c == '-' || c == '_' || c == ' ').replace(' ', "-").replace("--", "-");
    let clean: String = base.chars().filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_').collect();
    if clean.is_empty() || generic.iter().any(|g| clean == g.replace(' ', "-")) || !clean.chars().next().map(|c| c.is_alphabetic()).unwrap_or(false) {
        return fallback.to_string();
    }
    clean
}

impl<'a> Out<'a> {
    fn slide(&mut self, si: usize, sc: &SlideCtx, filter: &[&String]) -> Result<H> {
        let p = self.p;
        let slide = &p.slides[si];
        let layout_name = sc.layout.as_ref().and_then(|(_, d)| d.root.child(P, "cSld").and_then(|c| c.attr_ns(NONE, "name"))).unwrap_or("").to_string();
        let mut sec = H { tag: "section".into(), ..Default::default() };
        sec.attrs.push(("class".into(), "slide".into()));
        sec.attrs.push(("data-addr".into(), format!("s{}", si + 1)));
        if !layout_name.is_empty() {
            sec.attrs.push(("data-layout".into(), layout_name));
        }
        // The background: the slide's, its layout's or master's.
        let ctx = Ctx { theme: &sc.theme, map: &sc.map };
        for (k, d) in [Some(&slide.doc), sc.layout.as_ref().map(|l| &l.1), sc.master.as_ref().map(|m| &m.1)].into_iter().enumerate().filter_map(|(k, d)| d.map(|d| (k, d))) {
            let Some(bg) = d.root.child(P, "cSld").and_then(|c| c.child(P, "bg")) else { continue };
            if k > 0 {
                // Inherited: shown, not made the slide's own when read back.
                sec.attrs.push(("data-bg-from".into(), if k == 1 { "layout".into() } else { "master".into() }));
            }
            if let Some(pr) = bg.child(P, "bgPr") {
                if let Some(f) = pr.elements().find(|e| matches!(e.local(), "solidFill" | "gradFill" | "blipFill" | "noFill")) {
                    if let Some(c) = self.fill_css(f, &ctx, si, "", &slide.rels) {
                        sec.place.push(("background".into(), c));
                    }
                }
            } else if let Some(r) = bg.child(P, "bgRef") {
                if let Some(c) = color_css(r, &ctx) {
                    sec.place.push(("background".into(), c));
                }
            }
            break;
        }
        let mut top: Vec<H> = Vec::new();
        // The master's and layout's own drawings (behind the slide's; the layout gives them, so
        // `insert --html` leaves them out).
        let show = |d: &crate::xml::Document| d.root.attr_ns(NONE, "showMasterSp").map(|v| v != "0").unwrap_or(true);
        if filter.is_empty() && show(&slide.doc) {
            if let (Some((mp, md)), Some((_, ld))) = (sc.master.as_ref(), sc.layout.as_ref()) {
                if show(ld) {
                    let rels = p.pkg.rels(mp).unwrap_or_else(|_| slide.rels.clone());
                    let mut md = md.clone();
                    crate::dml::set_slide_number(&mut md.root, p.slide_number(si));
                    top.extend(self.shapes_of(si, sc, &md, &rels, Some("master"), filter)?);
                }
            }
            if let Some((lp, ld)) = sc.layout.as_ref() {
                let rels = p.pkg.rels(lp).unwrap_or_else(|_| slide.rels.clone());
                let mut ld = ld.clone();
                crate::dml::set_slide_number(&mut ld.root, p.slide_number(si));
                top.extend(self.shapes_of(si, sc, &ld, &rels, Some("layout"), filter)?);
            }
        }
        top.extend(self.shapes_of(si, sc, &slide.doc, &slide.rels, None, filter)?);
        // Groups with nothing wanted in them go.
        top.retain(|h| !(h.attrs.iter().any(|(k, v)| k == "class" && v == "group") && h.kids.is_empty()));
        sec.kids = top.into_iter().map(HNode::El).collect();
        Ok(sec)
    }

    /// The shapes of a slide, layout or master (`from`), placed on the slide.
    #[allow(clippy::too_many_arguments)]
    fn shapes_of(&mut self, si: usize, sc: &SlideCtx, doc: &crate::xml::Document, rels: &crate::opc::Rels, from: Option<&str>, filter: &[&String]) -> Result<Vec<H>> {
        let p = self.p;
        let mut top: Vec<H> = Vec::new();
        let shapes = Pptx::shapes(doc);
        // Page coordinates of every shape (groups map their children).
        let mut boxes: HashMap<String, (f64, f64, f64, f64)> = HashMap::new();
        let mut maps: HashMap<String, (f64, f64, f64, f64, f64, f64)> = HashMap::new(); // group: chOff, chExt → off, scale
        let mut stack: Vec<(String, H)> = Vec::new();
        for sh in &shapes {
            let parent_id = sh.id.rsplit_once('.').map(|(a, _)| a.to_string());
            let el = at(&doc.root, &sh.path);
            if from.is_some() && sh.placeholder.is_some() {
                continue;
            }
            let raw = (if from.is_some() { xfrm_of(el) } else { p.geometry(si, sh) }).map(|(x, y, w, h)| (x as f64, y as f64, w as f64, h as f64)).unwrap_or((0.0, 0.0, 0.0, 0.0));
            let abs = match parent_id.as_ref().and_then(|g| maps.get(g)) {
                Some(&(cx, cy, ox, oy, kx, ky)) => (ox + (raw.0 - cx) * kx, oy + (raw.1 - cy) * ky, raw.2 * kx, raw.3 * ky),
                None => raw,
            };
            boxes.insert(sh.id.clone(), abs);
            if sh.kind == "group" {
                if let Some(xf) = el.child(P, "grpSpPr").and_then(|g| g.child(A, "xfrm")) {
                    let g = |n: &str, a: &str| xf.child(A, n).and_then(|e| e.attr_ns(NONE, a)).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
                    let (chx, chy, chw, chh) = (g("chOff", "x"), g("chOff", "y"), g("chExt", "cx"), g("chExt", "cy"));
                    let kx = if chw > 0.0 { abs.2 / chw } else { 1.0 };
                    let ky = if chh > 0.0 { abs.3 / chh } else { 1.0 };
                    maps.insert(sh.id.clone(), (chx, chy, abs.0, abs.1, kx, ky));
                }
            }
            // Close groups that ended.
            while let Some((gid, _)) = stack.last() {
                if parent_id.as_deref() == Some(gid.as_str()) {
                    break;
                }
                let (_, g) = stack.pop().unwrap();
                match stack.last_mut() {
                    Some((_, pg)) => pg.kids.push(HNode::El(g)),
                    None => top.push(g),
                }
            }
            let parent_box = parent_id.as_ref().and_then(|g| boxes.get(g)).copied().unwrap_or((0.0, 0.0, 0.0, 0.0));
            let wanted = filter.is_empty() || filter.iter().any(|f| f.trim_start_matches(&format!("s{}.", si + 1)) == sh.id || sh.id.starts_with(&format!("{}.", f.trim_start_matches(&format!("s{}.", si + 1)))));
            let mut h = self.shape(si, sc, sh, el, abs, parent_box, rels, from)?;
            if !wanted && sh.kind != "group" {
                continue;
            }
            if sh.kind == "group" {
                h.attrs.insert(0, ("class".into(), "group".into()));
                h.attrs.push(("data-group".into(), String::new()));
                stack.push((sh.id.clone(), h));
                continue;
            }
            match stack.last_mut() {
                Some((_, g)) => g.kids.push(HNode::El(h)),
                None => top.push(h),
            }
        }
        while let Some((_, g)) = stack.pop() {
            match stack.last_mut() {
                Some((_, pg)) => pg.kids.push(HNode::El(g)),
                None => top.push(g),
            }
        }
        Ok(top)
    }

    #[allow(clippy::too_many_arguments)]
    fn shape(&mut self, si: usize, sc: &SlideCtx, sh: &ShapeLoc, el: &Element, abs: (f64, f64, f64, f64), parent: (f64, f64, f64, f64), rels: &crate::opc::Rels, from: Option<&str>) -> Result<H> {
        let ctx = Ctx { theme: &sc.theme, map: &sc.map };
        let mut h = H { tag: "div".into(), ..Default::default() };
        match from {
            Some(f) => h.attrs.push(("data-from".into(), f.into())),
            None => h.attrs.push(("data-addr".into(), format!("s{}.{}", si + 1, sh.id))),
        }
        if !sh.name.is_empty() {
            h.attrs.push(("data-name".into(), sh.name.clone()));
        }
        if let Some((t, idx)) = &sh.placeholder {
            let v = match t.as_str() {
                "title" | "ctrTitle" => "title".to_string(),
                "subTitle" => "subtitle".to_string(),
                _ if !idx.is_empty() => idx.clone(),
                other => other.to_string(),
            };
            h.attrs.push(("data-ph".into(), v));
        }
        // Placement.
        let (x, y, w, hh) = abs;
        let ph_shapes = sc.inh.find(ph_of(el));
        let sppr = el.child(P, "spPr").or_else(|| el.child(P, "grpSpPr"));
        let ph_sppr = ph_shapes.layout.as_ref().and_then(|e| e.child(P, "spPr")).or_else(|| ph_shapes.master.as_ref().and_then(|e| e.child(P, "spPr")));
        let (look, info) = shape_look(el, sc);
        let lget = |k: &str| look.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
        // A line drawn on the edge: half of it outside the shape (CSS borders are inside).
        let line_w = if lget("line.color").map(|c| c != "none").unwrap_or(false) { lget("line.width").and_then(|v| v.trim_end_matches("pt").parse::<f64>().ok()).unwrap_or(0.75) * 12700.0 } else { 0.0 };
        let (bx, by, bw, bh) = if sh.kind == "connector" { (x, y, w, hh) } else { (x - line_w / 2.0, y - line_w / 2.0, w + line_w, hh + line_w) };
        h.place.push(("left".into(), px(bx - parent.0)));
        h.place.push(("top".into(), px(by - parent.1)));
        h.place.push(("width".into(), px(bw)));
        h.place.push(("height".into(), px(bh)));
        let xf = sppr.and_then(|s| s.child(A, "xfrm")).or_else(|| el.child(P, "xfrm")).or_else(|| el.child(P, "grpSpPr").and_then(|g| g.child(A, "xfrm")));
        let mut transform = Vec::new();
        if let Some(r) = xf.and_then(|x| x.attr_ns(NONE, "rot")).and_then(|v| v.parse::<f64>().ok()).filter(|r| *r != 0.0) {
            transform.push(format!("rotate({}deg)", look::num(r / 60000.0)));
        }
        if xf.and_then(|x| x.attr_ns(NONE, "flipH")).map(|v| v == "1" || v == "true").unwrap_or(false) {
            transform.push("scaleX(-1)".into());
        }
        if xf.and_then(|x| x.attr_ns(NONE, "flipV")).map(|v| v == "1" || v == "true").unwrap_or(false) {
            transform.push("scaleY(-1)".into());
        }
        if !transform.is_empty() {
            h.place.push(("transform".into(), transform.join(" ")));
        }
        h.role = role_of(&sh.name, "");
        if sh.kind == "group" {
            return Ok(h);
        }
        // Fill, outline, corners, shadow.
        let mut lk: Vec<(String, String)> = Vec::new();
        if sh.kind != "picture" {
            let own = sppr.and_then(|s| s.elements().find(|e| matches!(e.local(), "gradFill" | "blipFill" | "pattFill")));
            let inherited = ph_sppr.and_then(|s| s.elements().find(|e| matches!(e.local(), "gradFill" | "blipFill")));
            if let Some(f) = own.or(inherited) {
                if let Some(c) = self.fill_css(f, &ctx, si, "", rels) {
                    lk.push(("background".into(), c));
                }
            } else if let Some(f) = lget("fill").filter(|f| f != "none") {
                lk.push(("background".into(), self.color_word_css(&f, sppr, ph_sppr, el, &ctx, "fill")));
            }
        }
        if line_w > 0.0 {
            let c = lget("line.color").unwrap_or_default();
            let dash = info.iter().find_map(|i| i.strip_prefix("dash=")).map(|d| if d.contains("ot") { "dotted" } else { "dashed" }).unwrap_or("solid");
            let col = self.color_word_css(&c, sppr, ph_sppr, el, &ctx, "line");
            lk.push(("border".into(), format!("{} {dash} {col}", look::pts(line_w / 12700.0))));
        }
        // Geometry.
        let geom = sppr.and_then(|s| s.child(A, "prstGeom")).or_else(|| ph_sppr.and_then(|s| s.child(A, "prstGeom")));
        let prst = geom.and_then(|g| g.attr_ns(NONE, "prst")).unwrap_or("rect");
        let adj: Vec<(String, f64)> = geom.and_then(|g| g.child(A, "avLst")).map(|a| a.children_named(A, "gd").filter_map(|gd| Some((gd.attr_ns(NONE, "name")?.to_string(), gd.attr_ns(NONE, "fmla")?.trim_start_matches("val ").trim().parse::<f64>().ok()?))).collect()).unwrap_or_default();
        let short = w.min(hh) / EMU_PX;
        let adj_of = |n: &str, d: f64| adj.iter().find(|(k, _)| k == n).map(|(_, v)| *v).unwrap_or(d);
        let custom = sppr.and_then(|s| s.child(A, "custGeom"));
        if custom.is_some() {
            if let Some(path) = clip_path(None, custom, None, w, hh) {
                lk.push(("clip-path".into(), path));
            }
            if from.is_none() {
                h.attrs.push(("data-like".into(), format!("s{}.{}", si + 1, sh.id)));
            }
        } else {
            match prst {
                "rect" => {}
                "roundRect" => lk.push(("border-radius".into(), format!("{}px", look::num(adj_of("adj", 16667.0) / 100000.0 * short)))),
                "ellipse" => lk.push(("border-radius".into(), "50%".into())),
                "round2SameRect" => {
                    let (a, b) = (adj_of("adj1", 16667.0) / 100000.0 * short, adj_of("adj2", 0.0) / 100000.0 * short);
                    lk.push(("border-radius".into(), format!("{0}px {0}px {1}px {1}px", look::num(a), look::num(b))));
                }
                "line" | "straightConnector1" => {}
                other => {
                    h.attrs.push(("data-geom".into(), other.to_string()));
                    if !adj.is_empty() {
                        h.attrs.push(("data-adj".into(), adj.iter().map(|(k, v)| format!("{k}={}", look::num(*v))).collect::<Vec<_>>().join(",")));
                    }
                    if let Some(path) = clip_path(Some(other), None, geom.and_then(|g| g.child(A, "avLst")), w, hh) {
                        lk.push(("clip-path".into(), path));
                    }
                }
            }
        }
        // Shadow.
        let effects = sppr.and_then(|s| s.child(A, "effectLst"));
        if let Some(sd) = effects.and_then(|e| e.child(A, "outerShdw")) {
            let g = |a: &str| sd.attr_ns(NONE, a).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
            let (dist, dir, blur) = (g("dist") / EMU_PX, g("dir") / 60000.0, g("blurRad") / EMU_PX);
            let (dx, dy) = (dist * dir.to_radians().cos(), dist * dir.to_radians().sin());
            let col = color_css(sd, &ctx).unwrap_or_else(|| "rgba(0,0,0,.35)".into());
            lk.push(("box-shadow".into(), format!("{}px {}px {}px {col}", look::num(dx), look::num(dy), look::num(blur))));
        }
        match sh.kind {
            "picture" => {
                h.tag = "img".into();
                let blip = el.descendants().into_iter().find(|e| e.local() == "blip").cloned();
                let rid = blip.as_ref().and_then(|b| b.attr_ns(R, "embed")).unwrap_or("").to_string();
                let src = self.media_src(rels, &rid);
                h.attrs.push(("src".into(), src));
                let alt = el.elements().find(|c| c.local().starts_with("nv")).and_then(|v| v.child(P, "cNvPr")).and_then(|c| c.attr_ns(NONE, "descr")).unwrap_or("");
                h.attrs.push(("alt".into(), alt.to_string()));
                if let Some(sr) = el.child(P, "blipFill").and_then(|b| b.child(A, "srcRect")) {
                    let g = |a: &str| sr.attr_ns(NONE, a).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0) / 100000.0;
                    let (l, t, r, b) = (g("l"), g("t"), g("r"), g("b"));
                    if l + r > 0.001 || t + b > 0.001 {
                        lk.push(("object-fit".into(), "cover".into()));
                        let px_ = if l + r > 0.001 { l / (l + r) * 100.0 } else { 50.0 };
                        let py_ = if t + b > 0.001 { t / (t + b) * 100.0 } else { 50.0 };
                        if (px_ - 50.0).abs() > 1.0 || (py_ - 50.0).abs() > 1.0 {
                            lk.push(("object-position".into(), format!("{}% {}%", look::num(px_), look::num(py_))));
                        }
                    }
                }
                h.role = role_of(&sh.name, "picture");
            }
            "table" => {
                h.tag = "table".into();
                self.table(si, sc, el, &mut h)?;
                h.role = String::new();
            }
            "chart" | "diagram" | "object" | "ink" => {
                if from.is_none() {
                    h.attrs.push(("data-like".into(), format!("s{}.{}", si + 1, sh.id)));
                }
                h.attrs.push(("data-kind".into(), sh.kind.into()));
                let txt = crate::text::text_of(&crate::dml::Dml, el);
                if !txt.trim().is_empty() {
                    h.kids.push(HNode::Text(txt.trim().to_string()));
                }
            }
            "connector" => {
                // A line: its border along the right edge of its box.
                h.attrs.push(("data-geom".into(), prst.to_string()));
            }
            _ => {}
        }
        // Text.
        if let Some(tb) = el.child(P, "txBody") {
            let ph = ph_of(el);
            let paras = body_paras(tb, ph, sc, &ph_shapes);
            if paras.iter().any(|p| !p.text.trim().is_empty()) {
                let (anchor, ins, wrap, vert) = body_props(tb, &ph_shapes);
                lk.push(("display".into(), "flex".into()));
                lk.push(("flex-direction".into(), "column".into()));
                match anchor.as_str() {
                    "ctr" => lk.push(("justify-content".into(), "center".into())),
                    "b" => lk.push(("justify-content".into(), "flex-end".into())),
                    _ => {}
                }
                lk.push(("padding".into(), format!("{} {} {} {}", look::pts(ins.1), look::pts(ins.2), look::pts(ins.3), look::pts(ins.0))));
                if !wrap {
                    lk.push(("white-space".into(), "nowrap".into()));
                }
                if vert {
                    lk.push(("writing-mode".into(), "vertical-rl".into()));
                }
                h.kids.extend(self.paragraphs(&paras, &sh.name));
            }
        }
        if h.role.is_empty() && sh.kind != "table" {
            h.role = if h.kids.is_empty() { "shape".into() } else { "text".into() };
            if let Some((t, _)) = &sh.placeholder {
                h.role = format!("ph-{}", match t.as_str() { "ctrTitle" => "title", "subTitle" => "subtitle", t => t });
            }
        }
        h.look = lk;
        Ok(h)
    }

    /// Paragraphs as `<p>` (bulleted runs of them as lists), their runs as spans where they differ.
    fn paragraphs(&mut self, paras: &[look::ParaInfo], shape_name: &str) -> Vec<HNode> {
        let mut out: Vec<HNode> = Vec::new();
        // Open lists, outermost first: (level, left margin in pt, list).
        let mut lists: Vec<(usize, f64, H)> = Vec::new();
        fn close_to(lists: &mut Vec<(usize, f64, H)>, out: &mut Vec<HNode>, keep: usize) {
            while lists.len() > keep {
                let (_, _, l) = lists.pop().unwrap();
                match lists.last_mut() {
                    Some((_, _, parent)) => match parent.kids.last_mut() {
                        Some(HNode::El(li)) if li.tag == "li" => li.kids.push(HNode::El(l)),
                        _ => parent.kids.push(HNode::El(l)),
                    },
                    None => out.push(HNode::El(l)),
                }
            }
        }
        let role = role_of(shape_name, "");
        for p in paras {
            let mut ph = H { tag: "p".into(), ..Default::default() };
            let pl = &p.para_all;
            let get = |k: &str| pl.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
            let mut d: Vec<(String, String)> = Vec::new();
            // The paragraph's text look (its most-used run look).
            d.extend(self.run_css(&p.base, None));
            match get("align").as_deref() {
                Some("center") => d.push(("text-align".into(), "center".into())),
                Some("right") => d.push(("text-align".into(), "right".into())),
                Some("justify") | Some("distribute") => d.push(("text-align".into(), "justify".into())),
                _ => {}
            }
            let pt = |k: &str| get(k).and_then(|v| v.trim_end_matches("pt").parse::<f64>().ok()).unwrap_or(0.0);
            let (mar, first, hang) = (pt("indent"), pt("indent.first"), pt("indent.hanging"));
            let (before, after) = (pt("before"), pt("after"));
            if before > 0.0 {
                d.push(("margin-top".into(), look::pts(before)));
            }
            if after > 0.0 {
                d.push(("margin-bottom".into(), look::pts(after)));
            }
            let size = p.base.iter().find(|(k, _)| k == "size").and_then(|(_, v)| v.trim_end_matches("pt").parse::<f64>().ok()).unwrap_or(18.0);
            match get("line").as_deref() {
                Some(l) if l.starts_with("exact:") => d.push(("line-height".into(), l.trim_start_matches("exact:").to_string())),
                Some(l) => {
                    if let Ok(v) = l.parse::<f64>() {
                        // PowerPoint's single line is the font's line (ascent + descent).
                        let fam = p.base.iter().find(|(k, _)| k == "font").map(|(_, v)| v.clone()).unwrap_or_default();
                        let ea = p.base.iter().find(|(k, _)| k == "font.ea").map(|(_, v)| v.clone());
                        let stack = office::font_stack(self.fonts, &fam, ea.as_deref().or(Some(fam.as_str())));
                        let (a, de) = office::line_metrics(self.fonts, &stack);
                        d.push(("line-height".into(), look::num(v * (a + de))));
                    }
                }
                None => {}
            }
            let bullet = get("bullet").filter(|b| b != "none");
            let numbered = get("list").as_deref() == Some("number");
            let level = get("level").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).saturating_sub(1);
            if bullet.is_some() || numbered {
                let hang_px = hang.max(0.0);
                let list_tag = if numbered { "ol" } else { "ul" };
                let marker = match &bullet {
                    Some(b) => format!("\"{} \"", b.replace('"', "\\\"")),
                    None => "decimal".into(),
                };
                let keep = lists.iter().take_while(|(lv, _, _)| *lv <= level).count();
                close_to(&mut lists, &mut out, keep);
                let same = lists.last().map(|(lv, _, l)| *lv == level && l.tag == list_tag && l.look.iter().any(|(k, v)| k == "list-style-type" && *v == marker)).unwrap_or(false);
                if !same {
                    if lists.last().map(|(lv, _, _)| *lv == level).unwrap_or(false) {
                        let n = lists.len() - 1;
                        close_to(&mut lists, &mut out, n);
                    }
                    let outer = lists.last().map(|(_, m, _)| *m).unwrap_or(0.0);
                    let mut l = H { tag: list_tag.into(), ..Default::default() };
                    l.look.push(("list-style-type".into(), marker));
                    l.look.push(("padding-left".into(), look::pts((mar.max(hang_px) - outer).max(0.0))));
                    lists.push((level, mar.max(hang_px), l));
                }
                ph.tag = "li".into();
            } else {
                close_to(&mut lists, &mut out, 0);
                if mar > 0.0 {
                    d.push(("padding-left".into(), look::pts(mar)));
                }
                if first != 0.0 {
                    d.push(("text-indent".into(), look::pts(first)));
                } else if hang > 0.0 {
                    d.push(("text-indent".into(), look::pts(-hang)));
                }
            }
            let _ = size;
            // Runs that differ from the paragraph's look.
            let text_chars: Vec<char> = p.text.chars().collect();
            let mut pos = 0;
            for (_, start, t, rl) in &p.runs {
                // Line breaks between runs.
                while pos < *start && pos < text_chars.len() {
                    if text_chars[pos] == '\n' {
                        ph.kids.push(HNode::El(H { tag: "br".into(), ..Default::default() }));
                    }
                    pos += 1;
                }
                pos = start + t.chars().count();
                let delta = look::delta(&p.base, rl);
                if delta.is_empty() {
                    ph.kids.push(HNode::Text(t.clone()));
                } else {
                    let mut sp = H { tag: "span".into(), ..Default::default() };
                    sp.look = self.run_css(&delta, Some(&p.base));
                    sp.kids.push(HNode::Text(t.clone()));
                    ph.kids.push(HNode::El(sp));
                }
            }
            if p.runs.is_empty() {
                ph.kids.push(HNode::El(H { tag: "br".into(), ..Default::default() }));
            }
            ph.look = d;
            ph.role = if role.is_empty() { String::new() } else { format!("{role}-text") };
            match lists.last_mut() {
                Some((_, _, l)) if ph.tag == "li" => l.kids.push(HNode::El(ph)),
                _ => out.push(HNode::El(ph)),
            }
        }
        close_to(&mut lists, &mut out, 0);
        out
    }

    fn run_css(&self, l: &Look, base: Option<&Look>) -> Vec<(String, String)> {
        run_css(l, base, &self.theme_names)
    }
}

/// A run look as CSS; `base`: what it differs from (flags it lacks are turned off); theme fonts
/// (major, minor) as variables.
fn run_css(l: &Look, base: Option<&Look>, theme_names: &(String, String)) -> Vec<(String, String)> {
        let mut d: Vec<(String, String)> = Vec::new();
        let get = |k: &str| l.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
        if let Some(f) = get("font") {
            let ea = get("font.ea");
            let fam = if f == theme_names.0 && f != theme_names.1 {
                "var(--font-major)".to_string()
            } else if f == theme_names.1 {
                "var(--font-minor)".to_string()
            } else {
                font_list(&f, ea.as_deref().unwrap_or(""))
            };
            d.push(("font-family".into(), fam));
        }
        if let Some(s) = get("size") {
            d.push(("font-size".into(), s));
        }
        match get("bold").as_deref() {
            Some("") => d.push(("font-weight".into(), "bold".into())),
            Some("false") => d.push(("font-weight".into(), "normal".into())),
            _ => {}
        }
        match get("italic").as_deref() {
            Some("") => d.push(("font-style".into(), "italic".into())),
            Some("false") => d.push(("font-style".into(), "normal".into())),
            _ => {}
        }
        let mut deco = Vec::new();
        if let Some(u) = get("underline").filter(|u| u != "false") {
            deco.push(match u.as_str() {
                "double" => "underline double",
                "dotted" => "underline dotted",
                "dash" => "underline dashed",
                "wave" => "underline wavy",
                _ => "underline",
            });
        }
        if get("strike").map(|v| v != "false").unwrap_or(false) || get("dstrike").map(|v| v != "false").unwrap_or(false) {
            deco.push("line-through");
        }
        if !deco.is_empty() {
            d.push(("text-decoration".into(), deco.join(" ")));
        } else if base.map(|b| b.iter().any(|(k, _)| k == "underline" || k == "strike")).unwrap_or(false) {
            d.push(("text-decoration".into(), "none".into()));
        }
        if get("caps").map(|v| v != "false").unwrap_or(false) {
            d.push(("text-transform".into(), "uppercase".into()));
        }
        if get("smallcaps").map(|v| v != "false").unwrap_or(false) {
            d.push(("font-variant".into(), "small-caps".into()));
        }
        if get("super").is_some() {
            d.push(("vertical-align".into(), "super".into()));
        }
        if get("sub").is_some() {
            d.push(("vertical-align".into(), "sub".into()));
        }
        if let Some(s) = get("spacing") {
            d.push(("letter-spacing".into(), s));
        }
        if let Some(c) = get("color") {
            d.push(("color".into(), word_css(&c)));
        }
        if let Some(c) = get("highlight") {
            d.push(("background-color".into(), word_css(&c)));
        }
        d
}

impl<'a> Out<'a> {
    /// A `fill=`/`line.color=` look word as CSS, from the element when it carries modifiers.
    fn color_word_css(&self, w: &str, sppr: Option<&Element>, ph_sppr: Option<&Element>, el: &Element, ctx: &Ctx, which: &str) -> String {
        // The fill element itself (a theme color with lumMod/lumOff reads better as color-mix()).
        let src = match which {
            "fill" => sppr.and_then(|s| s.child(A, "solidFill")).or_else(|| ph_sppr.and_then(|s| s.child(A, "solidFill"))),
            _ => sppr.and_then(|s| s.child(A, "ln")).and_then(|l| l.child(A, "solidFill")),
        };
        if let Some(f) = src {
            if let Some(c) = color_css(f, ctx) {
                return c;
            }
        }
        let _ = el;
        word_css(w)
    }

    fn fill_css(&mut self, f: &Element, ctx: &Ctx, _si: usize, _part: &str, rels: &crate::opc::Rels) -> Option<String> {
        match f.local() {
            "noFill" => Some("transparent".into()),
            "solidFill" => color_css(f, ctx),
            "gradFill" => {
                let stops: Vec<String> = f.child(A, "gsLst")?.children_named(A, "gs").filter_map(|gs| {
                    let pos = gs.attr_ns(NONE, "pos").and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0) / 1000.0;
                    Some(format!("{} {}%", color_css(gs, ctx)?, look::num(pos)))
                }).collect();
                if let Some(lin) = f.child(A, "lin") {
                    let ang = lin.attr_ns(NONE, "ang").and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0) / 60000.0;
                    Some(format!("linear-gradient({}deg, {})", look::num((ang + 90.0).rem_euclid(360.0)), stops.join(", ")))
                } else {
                    Some(format!("radial-gradient({})", stops.join(", ")))
                }
            }
            "blipFill" => {
                let rid = f.child(A, "blip").and_then(|b| b.attr_ns(R, "embed"))?;
                let src = self.media_src(rels, rid);
                Some(format!("url(\"{src}\") center / cover no-repeat"))
            }
            _ => None,
        }
    }

    /// A picture's src: its part name, or a file written beside the page.
    fn media_src(&mut self, rels: &crate::opc::Rels, rid: &str) -> String {
        let Some(part) = rels.part(rid) else { return String::new() };
        if let Some(s) = self.media.get(&part) {
            return s.clone();
        }
        let src = match &self.opts.media {
            Some((dir, href)) => {
                let name = part.rsplit('/').next().unwrap_or("image").to_string();
                if let Ok(bytes) = self.p.pkg.zip.read(&part) {
                    let _ = std::fs::create_dir_all(dir);
                    let _ = std::fs::write(dir.join(&name), bytes);
                }
                format!("{href}/{name}")
            }
            None => part.clone(),
        };
        self.media.insert(part, src.clone());
        src
    }

    fn table(&mut self, si: usize, sc: &SlideCtx, el: &Element, h: &mut H) -> Result<()> {
        let Some(tbl) = el.descendants().into_iter().find(|e| e.is(A, "tbl")).cloned() else { return Ok(()) };
        let ctx = Ctx { theme: &sc.theme, map: &sc.map };
        h.look.push(("border-collapse".into(), "collapse".into()));
        h.look.push(("table-layout".into(), "fixed".into()));
        if let Some(grid) = tbl.child(A, "tblGrid") {
            let mut cg = H { tag: "colgroup".into(), ..Default::default() };
            for gc in grid.children_named(A, "gridCol") {
                let w = gc.attr_ns(NONE, "w").and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
                let mut c = H { tag: "col".into(), ..Default::default() };
                c.place.push(("width".into(), px(w)));
                cg.kids.push(HNode::El(c));
            }
            h.kids.push(HNode::El(cg));
        }
        let none = Inherits::none().find(None);
        for tr in tbl.children_named(A, "tr") {
            let mut row = H { tag: "tr".into(), ..Default::default() };
            if let Some(ht) = tr.attr_ns(NONE, "h").and_then(|v| v.parse::<f64>().ok()) {
                row.place.push(("height".into(), px(ht)));
            }
            for tc in tr.children_named(A, "tc") {
                if tc.attr_ns(NONE, "hMerge").is_some() || tc.attr_ns(NONE, "vMerge").is_some() {
                    continue;
                }
                let mut td = H { tag: "td".into(), ..Default::default() };
                if let Some(n) = tc.attr_ns(NONE, "gridSpan") {
                    td.attrs.push(("colspan".into(), n.to_string()));
                }
                if let Some(n) = tc.attr_ns(NONE, "rowSpan") {
                    td.attrs.push(("rowspan".into(), n.to_string()));
                }
                let pr = tc.child(A, "tcPr");
                let g = |a: &str, d: f64| pr.and_then(|p| p.attr_ns(NONE, a)).and_then(|v| v.parse::<f64>().ok()).unwrap_or(d) / 12700.0;
                td.look.push(("padding".into(), format!("{} {} {} {}", look::pts(g("marT", 45720.0)), look::pts(g("marR", 91440.0)), look::pts(g("marB", 45720.0)), look::pts(g("marL", 91440.0)))));
                match pr.and_then(|p| p.attr_ns(NONE, "anchor")) {
                    Some("ctr") => td.look.push(("vertical-align".into(), "middle".into())),
                    Some("b") => td.look.push(("vertical-align".into(), "bottom".into())),
                    _ => td.look.push(("vertical-align".into(), "top".into())),
                }
                if let Some(f) = pr.and_then(|p| p.child(A, "solidFill")) {
                    if let Some(c) = color_css(f, &ctx) {
                        td.look.push(("background".into(), c));
                    }
                }
                for (tag, side) in [("lnT", "top"), ("lnR", "right"), ("lnB", "bottom"), ("lnL", "left")] {
                    if let Some(ln) = pr.and_then(|p| p.child(A, tag)) {
                        let w = ln.attr_ns(NONE, "w").and_then(|v| v.parse::<f64>().ok()).unwrap_or(12700.0) / 12700.0;
                        if let Some(c) = ln.child(A, "solidFill").and_then(|f| color_css(f, &ctx)) {
                            td.look.push((format!("border-{side}"), format!("{} solid {c}", look::pts(w))));
                        }
                    }
                }
                if let Some(tb) = tc.child(A, "txBody") {
                    let paras = body_paras(tb, None, sc, &none);
                    td.kids.extend(self.paragraphs(&paras, ""));
                }
                row.kids.push(HNode::El(td));
            }
            h.kids.push(HNode::El(row));
        }
        let _ = si;
        Ok(())
    }
}

fn xfrm_of(el: &Element) -> Option<(i64, i64, i64, i64)> {
    let xf = el.child(P, "spPr").and_then(|s| s.child(A, "xfrm")).or_else(|| el.child(P, "xfrm")).or_else(|| el.child(P, "grpSpPr").and_then(|s| s.child(A, "xfrm")))?;
    let g = |n: &str, a: &str| xf.child(A, n).and_then(|e| e.attr_ns(NONE, a)).and_then(|v| v.parse::<i64>().ok());
    Some((g("off", "x")?, g("off", "y")?, g("ext", "cx")?, g("ext", "cy")?))
}

/// Body properties: (anchor, insets l t r b in pt, wraps, vertical).
fn body_props(tb: &Element, ph: &Inherit) -> (String, (f64, f64, f64, f64), bool, bool) {
    let mut body: HashMap<String, String> = HashMap::new();
    for src in [ph.master.as_ref().and_then(|e| e.child(P, "txBody")), ph.layout.as_ref().and_then(|e| e.child(P, "txBody")), Some(tb)] {
        if let Some(bp) = src.and_then(|t| t.child(A, "bodyPr")) {
            for a in bp.attrs() {
                body.insert(a.local().to_string(), a.value.clone());
            }
        }
    }
    let ins = |k: &str, d: f64| body.get(k).and_then(|v| v.parse::<f64>().ok()).map(|v| v / 12700.0).unwrap_or(d);
    (
        body.get("anchor").cloned().unwrap_or_else(|| "t".into()),
        (ins("lIns", 7.2), ins("tIns", 3.6), ins("rIns", 7.2), ins("bIns", 3.6)),
        body.get("wrap").map(|w| w != "none").unwrap_or(true),
        body.get("vert").map(|v| v != "horz").unwrap_or(false),
    )
}

/// A color word of a look (`accent1`, `#RRGGBB`) as CSS.
fn word_css(w: &str) -> String {
    if w.starts_with('#') {
        w.to_string()
    } else if crate::props::scheme_color(w).is_some() {
        format!("var(--{w})")
    } else {
        w.to_string()
    }
}

/// The DrawingML color under `parent` as CSS: theme colors as variables (lighter and darker
/// ones as color-mix()), with their transparency.
pub(super) fn color_css(parent: &Element, ctx: &Ctx) -> Option<String> {
    let (hex, alpha) = office::dml_color(parent, ctx.theme, ctx.map, None)?;
    let c = parent.elements().find(|e| matches!(e.local(), "srgbClr" | "schemeClr" | "sysClr" | "prstClr" | "scrgbClr" | "hslClr"))?;
    let rgba = || {
        let (r, g, b) = (u8::from_str_radix(&hex[0..2], 16).unwrap_or(0), u8::from_str_radix(&hex[2..4], 16).unwrap_or(0), u8::from_str_radix(&hex[4..6], 16).unwrap_or(0));
        if alpha < 0.999 {
            format!("rgba({r}, {g}, {b}, {})", look::num(alpha))
        } else {
            format!("#{hex}")
        }
    };
    if c.local() == "schemeClr" {
        let name = c.attr_ns(NONE, "val").unwrap_or("");
        if name == "phClr" || crate::props::scheme_color(name).is_none() {
            return Some(rgba());
        }
        let mods: Vec<(String, f64)> = c.elements().filter_map(|m| Some((m.local().to_string(), m.attr_ns(NONE, "val")?.parse::<f64>().ok()?))).collect();
        let get = |k: &str| mods.iter().find(|(a, _)| a == k).map(|(_, v)| *v);
        let others = mods.iter().any(|(k, _)| !matches!(k.as_str(), "lumMod" | "lumOff" | "alpha"));
        let base = format!("var(--{name})");
        let col = match (get("lumMod"), get("lumOff")) {
            _ if others => return Some(rgba()),
            (None, None) => base,
            (Some(m), Some(o)) if (m + o - 100000.0).abs() < 500.0 => format!("color-mix(in srgb, {base} {}%, white)", look::num(m / 1000.0)),
            (Some(m), None) => format!("color-mix(in srgb, {base} {}%, black)", look::num(m / 1000.0)),
            _ => return Some(rgba()),
        };
        return Some(match get("alpha") {
            Some(a) if a < 99999.0 => format!("color-mix(in srgb, {col} {}%, transparent)", look::num(a / 1000.0)),
            _ => col,
        });
    }
    let _ = scheme_name;
    Some(rgba())
}

/// A preset or custom geometry as `clip-path: path()` (for browsers to draw it).
fn clip_path(prst: Option<&str>, custom: Option<&Element>, av: Option<&Element>, w: f64, h: f64) -> Option<String> {
    let (wp, hp) = (w / 12700.0, h / 12700.0);
    let shape = super::geom::shape(prst, custom, av, wp, hp)?;
    let k = 96.0 / 72.0;
    let f = |v: f64| look::num(v * k);
    let mut d = String::new();
    for p in &shape.paths {
        if p.fill == "none" {
            continue;
        }
        for c in &p.cmds {
            d.push_str(&match c {
                super::geom::Cmd::Move(x, y) => format!("M{} {} ", f(*x), f(*y)),
                super::geom::Cmd::Line(x, y) => format!("L{} {} ", f(*x), f(*y)),
                super::geom::Cmd::Cubic(a, b, c2, dd, e, g) => format!("C{} {} {} {} {} {} ", f(*a), f(*b), f(*c2), f(*dd), f(*e), f(*g)),
                super::geom::Cmd::Quad(a, b, c2, dd) => format!("Q{} {} {} {} ", f(*a), f(*b), f(*c2), f(*dd)),
                super::geom::Cmd::Close => "Z ".into(),
            });
        }
    }
    if d.is_empty() {
        return None;
    }
    Some(format!("path('{}')", d.trim()))
}

// ── Word ─────────────────────────────────────────────────────────────────────────────────────

/// A paragraph look's own keys as CSS (alignment, indents, spacing, line height).
fn para_css(l: &Look, base: &Look, fonts: &Fonts) -> Vec<(String, String)> {
    let get = |k: &str| l.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
    let pt = |k: &str| get(k).and_then(|v| v.trim_end_matches("pt").parse::<f64>().ok());
    let mut d: Vec<(String, String)> = Vec::new();
    match get("align").as_deref() {
        Some("center") => d.push(("text-align".into(), "center".into())),
        Some("right") => d.push(("text-align".into(), "right".into())),
        Some("justify") | Some("distribute") => d.push(("text-align".into(), "justify".into())),
        Some("left") => d.push(("text-align".into(), "left".into())),
        _ => {}
    }
    if let Some(v) = pt("indent") {
        d.push(("margin-left".into(), look::pts(v)));
    }
    if let Some(v) = pt("indent.right") {
        d.push(("margin-right".into(), look::pts(v)));
    }
    if let Some(v) = pt("indent.first") {
        d.push(("text-indent".into(), look::pts(v)));
    } else if let Some(v) = pt("indent.hanging") {
        d.push(("text-indent".into(), look::pts(-v)));
    }
    if let Some(v) = pt("before") {
        d.push(("margin-top".into(), look::pts(v)));
    }
    if let Some(v) = pt("after") {
        d.push(("margin-bottom".into(), look::pts(v)));
    }
    match get("line").as_deref() {
        Some(x) if x.starts_with("exact:") || x.starts_with("least:") => d.push(("line-height".into(), x[6..].to_string())),
        Some(x) => {
            if let Ok(v) = x.parse::<f64>() {
                let fam = base.iter().find(|(k, _)| k == "font").map(|(_, v)| v.clone()).unwrap_or_default();
                let stack = office::font_stack(fonts, &fam, None);
                let (a, de) = office::line_metrics(fonts, &stack);
                d.push(("line-height".into(), look::num(v * (a + de))));
            }
        }
        None => {}
    }
    if get("pagebreak").is_some() {
        d.push(("break-before".into(), "page".into()));
    }
    d
}

fn sub_decls(all: &[(String, String)], minus: &[(String, String)]) -> Vec<(String, String)> {
    all.iter().filter(|kv| !minus.contains(kv)).cloned().collect()
}

/// `docu html FILE.docx [ADDR...]`: the body as HTML, each Word style a class.
pub fn docx(d: &crate::docx::Docx, file: &str, addrs: &[String], fonts: &Fonts, opts: &Options) -> Result<String> {
    use crate::xml::W;
    let empty = Fonts::empty();
    let conv = super::docx::Conv::new(d, &empty);
    let paras = look::word_paras(d, &conv);
    let theme = look::docx_web_theme(d);
    let names = (theme.major.clone(), theme.minor.clone());
    let by_addr: HashMap<String, &look::WordPara> = paras.iter().map(|p| (p.addr.clone(), p)).collect();
    // Which body paragraphs to write.
    let wanted: Option<Vec<String>> = if addrs.is_empty() {
        None
    } else {
        let mut v = Vec::new();
        for a in addrs {
            match d.resolve(a)? {
                crate::docx::Target::Paras { paras, .. } => v.extend(paras.iter().map(|p| d.para_addr(p))),
                crate::docx::Target::Table { table, .. } => v.push(format!("t{}", table.index)),
                _ => {}
            }
        }
        Some(v)
    };
    let (body_paras, tables) = d.scan(0);
    let mut out = String::new();
    let mut classes: Vec<(String, String)> = Vec::new();
    let mut list_stack: Vec<String> = Vec::new();
    let mut done_tables: Vec<usize> = Vec::new();
    let mut media: HashMap<String, String> = HashMap::new();
    let close_lists = |out: &mut String, stack: &mut Vec<String>, keep: usize| {
        while stack.len() > keep {
            let t = stack.pop().unwrap();
            out.push_str(&format!("{}</{t}>\n", "  ".repeat(stack.len() + 1)));
        }
    };
    for p in body_paras.iter().filter(|p| p.index != 0 && !p.textbox) {
        let addr = d.para_addr(p);
        if let Some((ti, _, _)) = p.cell {
            if done_tables.contains(&ti) {
                continue;
            }
            done_tables.push(ti);
            if wanted.as_ref().map(|w| !w.contains(&format!("t{}", ti + 1)) && !w.contains(&addr)).unwrap_or(false) {
                continue;
            }
            close_lists(&mut out, &mut list_stack, 0);
            if let Some(t) = tables.get(ti) {
                out.push_str(&docx_table(d, t, &by_addr, &body_paras, &names, fonts, &mut classes, &mut media, opts));
            }
            continue;
        }
        if wanted.as_ref().map(|w| !w.contains(&addr)).unwrap_or(false) {
            continue;
        }
        let Some(wp) = by_addr.get(&addr) else { continue };
        let el = d.para_el(p);
        let (tag, class, list) = para_tag(d, wp);
        // Lists open and close by level.
        match &list {
            Some((kind, level)) => {
                let want = level + 1;
                let keep = want.min(list_stack.len());
                close_lists(&mut out, &mut list_stack, keep);
                if list_stack.len() == want && list_stack.last().map(|t| t != kind).unwrap_or(false) {
                    close_lists(&mut out, &mut list_stack, want - 1);
                }
                while list_stack.len() < want {
                    out.push_str(&format!("{}<{kind}>\n", "  ".repeat(list_stack.len() + 1)));
                    list_stack.push(kind.clone());
                }
            }
            None => close_lists(&mut out, &mut list_stack, 0),
        }
        let html = docx_para(d, wp, el, &tag, &class, &names, fonts, &mut classes, &mut media, opts);
        out.push_str(&format!("{}{html}\n", "  ".repeat(list_stack.len() + 1)));
    }
    close_lists(&mut out, &mut list_stack, 0);
    // The page: its text width and margins.
    let body = d.story_el(0);
    let tw = |e: Option<&Element>, a: &str, dflt: f64| e.and_then(|e| e.own(a)).and_then(|v| v.parse::<f64>().ok()).map(|v| v / 15.0).unwrap_or(dflt);
    let sp = body.child(W, "sectPr");
    let (pw, mar) = (tw(sp.and_then(|s| s.child(W, "pgSz")), "w", 816.0), sp.and_then(|s| s.child(W, "pgMar")));
    let (ml, mr, mt) = (tw(mar, "left", 96.0), tw(mar, "right", 96.0), tw(mar, "top", 96.0));
    let mut css = String::new();
    css.push_str(&format!("/* {file} as HTML (docu html): each Word paragraph style a class (Heading1, Quote …), lists as lists.\n   Write new content with these classes and var(--accent1) colors: docu insert FILE pN --html PAGE. */\n:root {{\n"));
    for (k, v) in &theme.colors {
        css.push_str(&format!("  --{k}: #{v};\n"));
    }
    css.push_str(&format!("  --font-major: {};\n  --font-minor: {};\n}}\n", font_list(&theme.major, &theme.major_ea), font_list(&theme.minor, &theme.minor_ea)));
    let color = if theme.text_color.is_empty() { String::new() } else { format!(" color: {};", word_css(&theme.text_color)) };
    css.push_str(&format!("html {{ font-size: {}pt; font-family: var(--font-minor);{color} }}\n", look::num(theme.size_pt as f64)));
    css.push_str(&format!("body {{ box-sizing: border-box; width: {}px; margin: 0 auto; padding: {}px {}px {}px {}px; }}\np, h1, h2, h3, h4, h5, h6, li {{ margin: 0; }}\nul, ol {{ margin: 0; }}\ntable {{ border-collapse: collapse; }}\n", look::num(pw), look::num(mt), look::num(mr), look::num(mt), look::num(ml)));
    for (name, decl) in &classes {
        css.push_str(&format!(".{name} {{ {decl} }}\n"));
    }
    if opts.css_only {
        return Ok(css);
    }
    Ok(format!("<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<title>{}</title>\n<style>\n{css}</style>\n</head>\n<body>\n{out}</body>\n</html>\n", esc(file)))
}

/// The tag, class and list (kind, level) of a Word paragraph.
fn para_tag(d: &crate::docx::Docx, wp: &look::WordPara) -> (String, String, Option<(String, usize)>) {
    let get = |k: &str| wp.look.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
    let style = get("style").unwrap_or_default();
    let lower = style.to_lowercase();
    let mut tag = "p".to_string();
    for n in 1..=6 {
        if lower == format!("heading {n}") || lower == format!("제목 {n}") {
            tag = format!("h{n}");
        }
    }
    let class = if style.is_empty() { String::new() } else { d.style_id(&style, "paragraph").unwrap_or_else(|_| style.replace(' ', "")) };
    let class: String = class.chars().filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_').collect();
    let list = get("list").map(|k| (if k == "number" { "ol".to_string() } else { "ul".to_string() }, get("level").and_then(|l| l.parse::<usize>().ok()).unwrap_or(1) - 1));
    if list.is_some() {
        tag = "li".into();
    }
    (tag, class, list)
}

#[allow(clippy::too_many_arguments)]
fn docx_para(d: &crate::docx::Docx, wp: &look::WordPara, el: &Element, tag: &str, class: &str, names: &(String, String), fonts: &Fonts, classes: &mut Vec<(String, String)>, media: &mut HashMap<String, String>, opts: &Options) -> String {
    // The style's look as its class (once), the paragraph's own on top.
    let style_css: Vec<(String, String)> = {
        let mut v = para_css(&wp.style_look, &wp.style_look, fonts);
        v.extend(run_css(&wp.style_look, None, names));
        v
    };
    if !class.is_empty() && !classes.iter().any(|(n, _)| n == class) {
        classes.push((class.to_string(), decl_string(&style_css)));
    }
    let mut own: Vec<(String, String)> = para_css(&wp.look, &wp.base, fonts);
    own.extend(run_css(&wp.base, None, names));
    let own = sub_decls(&own, &style_css);
    let mut attrs = format!(" data-addr=\"{}\"", wp.addr);
    if !class.is_empty() {
        attrs = format!(" class=\"{class}\"{attrs}");
    }
    if !own.is_empty() {
        attrs.push_str(&format!(" style=\"{}\"", esc_attr(&decl_string(&own))));
    }
    let mut inner = String::new();
    let chars: Vec<char> = wp.text.chars().collect();
    let mut pos = 0;
    for (_, start, t, rl) in &wp.runs {
        while pos < *start && pos < chars.len() {
            if chars[pos] == '\n' {
                inner.push_str("<br>");
            }
            pos += 1;
        }
        pos = start + t.chars().count();
        // A picture's stand-in text: the picture itself follows.
        let t = &t.replace("[image]", "");
        if t.is_empty() {
            continue;
        }
        let delta = look::delta(&wp.base, rl);
        if delta.is_empty() {
            inner.push_str(&esc(t));
        } else {
            inner.push_str(&format!("<span style=\"{}\">{}</span>", esc_attr(&decl_string(&run_css(&delta, Some(&wp.base), names))), esc(t)));
        }
    }
    // Pictures in it.
    for dr in el.descendants().into_iter().filter(|e| e.local() == "inline" || e.local() == "anchor") {
        let ext = dr.child(crate::xml::WP, "extent");
        let g = |a: &str| ext.and_then(|e| e.attr_ns(NONE, a)).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0) / EMU_PX;
        let rid = dr.descendants().into_iter().find(|e| e.local() == "blip").and_then(|b| b.attr_ns(R, "embed")).unwrap_or("").to_string();
        if let Some(part) = d.rels.part(&rid) {
            let src = media.entry(part.clone()).or_insert_with(|| match &opts.media {
                Some((dir, href)) => {
                    let name = part.rsplit('/').next().unwrap_or("image").to_string();
                    if let Ok(bytes) = d.pkg.zip.read(&part) {
                        let _ = std::fs::create_dir_all(dir);
                        let _ = std::fs::write(dir.join(&name), bytes);
                    }
                    format!("{href}/{name}")
                }
                None => part.clone(),
            });
            inner.push_str(&format!("<img src=\"{}\" style=\"width: {}px; height: {}px;\">", esc_attr(src), look::num(g("cx")), look::num(g("cy"))));
        }
    }
    if inner.is_empty() {
        inner.push_str("<br>");
    }
    format!("<{tag}{attrs}>{inner}</{tag}>")
}

#[allow(clippy::too_many_arguments)]
fn docx_table(d: &crate::docx::Docx, t: &crate::docx::TableLoc, by_addr: &HashMap<String, &look::WordPara>, paras: &[crate::docx::ParaLoc], names: &(String, String), fonts: &Fonts, classes: &mut Vec<(String, String)>, media: &mut HashMap<String, String>, opts: &Options) -> String {
    use crate::xml::W;
    let tel = at(d.story_el(0), &t.path);
    let mut out = format!("<table data-addr=\"t{}\">\n", t.index);
    if let Some(grid) = tel.child(W, "tblGrid") {
        out.push_str("  <colgroup>");
        for gc in grid.children_named(W, "gridCol") {
            let w = gc.own("w").and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0) / 15.0;
            out.push_str(&format!("<col style=\"width: {}px\">", look::num(w)));
        }
        out.push_str("</colgroup>\n");
    }
    let tbl_borders = tel.child(W, "tblPr").and_then(|p| p.child(W, "tblBorders"));
    let border_css = |b: &Element| -> Option<String> {
        let v = b.own("val").unwrap_or("single");
        if v == "nil" || v == "none" {
            return Some("none".into());
        }
        let w = b.own("sz").and_then(|s| s.parse::<f64>().ok()).unwrap_or(4.0) / 8.0;
        let c = b.own("color").filter(|c| *c != "auto").map(|c| format!("#{c}")).unwrap_or_else(|| "#000".into());
        Some(format!("{} {} {c}", look::pts(w), if v == "dashed" { "dashed" } else if v == "dotted" { "dotted" } else if v == "double" { "double" } else { "solid" }))
    };
    for (ri, row) in t.rows.iter().enumerate() {
        out.push_str("  <tr>");
        for (ci, cell_path) in row.cells.iter().enumerate() {
            let tc = at(d.story_el(0), cell_path);
            let pr = tc.child(W, "tcPr");
            if pr.and_then(|p| p.child(W, "vMerge")).map(|v| v.own("val") != Some("restart")).unwrap_or(false) {
                continue;
            }
            let mut st: Vec<(String, String)> = Vec::new();
            if let Some(f) = pr.and_then(|p| p.child(W, "shd")).and_then(|s| s.own("fill")).filter(|f| *f != "auto") {
                st.push(("background".into(), format!("#{f}")));
            }
            for (edge, inside) in [("top", "insideH"), ("left", "insideV"), ("bottom", "insideH"), ("right", "insideV")] {
                let own = pr.and_then(|p| p.child(W, "tcBorders")).and_then(|b| b.child(W, edge));
                let tbl = tbl_borders.and_then(|b| b.child(W, edge).or_else(|| b.child(W, inside)));
                if let Some(c) = own.or(tbl).and_then(|b| border_css(b)) {
                    st.push((format!("border-{edge}"), c));
                }
            }
            st.push(("padding".into(), "0 5.4pt".into()));
            let mut attrs = String::new();
            if let Some(n) = pr.and_then(|p| p.child(W, "gridSpan")).and_then(|g| g.own("val")) {
                attrs.push_str(&format!(" colspan=\"{n}\""));
            }
            let _ = ri;
            let inner: String = paras
                .iter()
                .filter(|p| p.index != 0 && p.path.starts_with(cell_path) && p.path.len() > cell_path.len())
                .filter_map(|p| {
                    let addr = d.para_addr(p);
                    let wp = by_addr.get(&addr)?;
                    let (tag, class, _) = para_tag(d, wp);
                    let tag = if tag == "li" { "p".to_string() } else { tag };
                    Some(docx_para(d, wp, d.para_el(p), &tag, &class, names, fonts, classes, media, opts))
                })
                .collect();
            out.push_str(&format!("<td{attrs} style=\"{}\">{inner}</td>", esc_attr(&decl_string(&st))));
            let _ = ci;
        }
        out.push_str("</tr>\n");
    }
    out.push_str("</table>");
    out
}

// ── Excel ────────────────────────────────────────────────────────────────────────────────────

/// An Excel border look (`thin #000000`) as CSS.
fn xl_border(v: &str) -> String {
    let mut it = v.split_whitespace();
    let kind = it.next().unwrap_or("thin");
    let color = it.next().map(word_css).unwrap_or_else(|| "#000".into());
    let (w, s) = match kind {
        "medium" | "mediumDashed" | "mediumDashDot" | "mediumDashDotDot" | "slantDashDot" => ("2px", if kind.contains("Dash") { "dashed" } else { "solid" }),
        "thick" => ("3px", "solid"),
        "double" => ("3px", "double"),
        "dashed" | "dashDot" | "dashDotDot" => ("1px", "dashed"),
        "dotted" | "hair" => ("1px", "dotted"),
        _ => ("1px", "solid"),
    };
    format!("{w} {s} {color}")
}

/// `docu html FILE.xlsx [RANGE]`: a range (the first sheet's used range) as a table, each
/// cell's format as CSS and its number format as `data-numfmt`.
pub fn xlsx(x: &crate::xlsx::Xlsx, file: &str, addrs: &[String], opts: &Options) -> Result<String> {
    use crate::xml::S;
    let theme = look::xlsx_theme(x);
    let names = (theme.major_latin.clone(), theme.minor_latin.clone());
    let (si, r0, c0, r1, c1) = match addrs.first() {
        Some(a) => {
            let (si, area) = x.resolve(a)?;
            let (ra, rb) = area.rows();
            let (ca, cb) = area.cols();
            (si, ra, ca, rb, cb)
        }
        None => {
            let (rows, cols) = x.extent(0);
            (0, 0, 0, rows.saturating_sub(1), cols.saturating_sub(1))
        }
    };
    let sheet = x.sheet_names().get(si).cloned().unwrap_or_default();
    let range = format!("'{}'!{}:{}", sheet.replace('\'', "''"), crate::formula::cell_name(r0, c0), crate::formula::cell_name(r1, c1));
    let o = x.outline(false, &[range.clone()])?;
    let mut text: HashMap<(u32, u32), String> = HashMap::new();
    for it in &o.items {
        if let Some(cr) = it.addr.rsplit('!').next().and_then(crate::formula::parse_cell) {
            text.insert((cr.row, cr.col), it.text.clone());
        }
    }
    let mut style: HashMap<(u32, u32), u32> = HashMap::new();
    for c in x.cells(si) {
        style.insert((c.row, c.col), c.style);
    }
    let doc = x.sheets[si].doc.as_ref();
    // Merged cells.
    let merges: Vec<(u32, u32, u32, u32)> = doc
        .and_then(|d| d.root.child(S, "mergeCells"))
        .map(|m| m.children_named(S, "mergeCell").filter_map(|c| c.own("ref").and_then(crate::formula::parse_area)).map(|a| (a.rows().0, a.cols().0, a.rows().1, a.cols().1)).collect())
        .unwrap_or_default();
    // Column widths and row heights.
    let mut colw: HashMap<u32, f64> = HashMap::new();
    if let Some(d) = doc {
        for cols in d.root.children_named(S, "cols") {
            for col in cols.children_named(S, "col") {
                let (min, max) = (col.own("min").and_then(|v| v.parse::<u32>().ok()).unwrap_or(1), col.own("max").and_then(|v| v.parse::<u32>().ok()).unwrap_or(1));
                if let Some(w) = col.own("width").and_then(|v| v.parse::<f64>().ok()) {
                    for c in min..=max.min(min + 2000) {
                        colw.insert(c - 1, (w * 7.0 + 5.0).round());
                    }
                }
            }
        }
    }
    let mut rowh: HashMap<u32, f64> = HashMap::new();
    if let Some(data) = doc.and_then(|d| d.root.child(S, "sheetData")) {
        for row in data.children_named(S, "row") {
            if let (Some(r), Some(h)) = (row.own("r").and_then(|v| v.parse::<u32>().ok()), row.own("ht").and_then(|v| v.parse::<f64>().ok())) {
                rowh.insert(r - 1, h * 96.0 / 72.0);
            }
        }
    }
    let mut out = format!("<table data-addr=\"{}\" data-sheet=\"{}\">\n  <colgroup>", esc_attr(&range), esc_attr(&sheet));
    for c in c0..=c1 {
        out.push_str(&format!("<col style=\"width: {}px\">", look::num(*colw.get(&c).unwrap_or(&64.0))));
    }
    out.push_str("</colgroup>\n");
    let mut classes: Vec<(String, String)> = Vec::new();
    for r in r0..=r1 {
        let h = rowh.get(&r).map(|h| format!(" style=\"height: {}px\"", look::num(*h))).unwrap_or_default();
        out.push_str(&format!("  <tr{h}>"));
        for c in c0..=c1 {
            // Inside a merged area but not its corner: covered.
            if merges.iter().any(|&(a, b, cc, d)| r >= a && r <= cc && c >= b && c <= d && !(r == a && c == b)) {
                continue;
            }
            let mut attrs = format!(" data-addr=\"{}\"", crate::formula::cell_name(r, c));
            if let Some(&(a, b, cc, d)) = merges.iter().find(|&&(a, b, _, _)| a == r && b == c) {
                if d > b {
                    attrs.push_str(&format!(" colspan=\"{}\"", d - b + 1));
                }
                if cc > a {
                    attrs.push_str(&format!(" rowspan=\"{}\"", cc - a + 1));
                }
            }
            let l = style.get(&(r, c)).map(|s| look::cell_look(x, *s, &theme)).unwrap_or_default();
            let get = |k: &str| l.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
            let mut css = run_css(&l, None, &names);
            if let Some(f) = get("fill") {
                css.push(("background".into(), word_css(&f)));
            }
            match get("align").as_deref() {
                Some("center") => css.push(("text-align".into(), "center".into())),
                Some("right") => css.push(("text-align".into(), "right".into())),
                Some("left") => css.push(("text-align".into(), "left".into())),
                Some("justify") | Some("distribute") => css.push(("text-align".into(), "justify".into())),
                _ => {}
            }
            match get("valign").as_deref() {
                Some("middle") => css.push(("vertical-align".into(), "middle".into())),
                Some("top") => css.push(("vertical-align".into(), "top".into())),
                _ => {}
            }
            css.push(("white-space".into(), if get("wrap").is_some() { "normal".into() } else { "nowrap".into() }));
            if let Some(b) = get("border") {
                css.push(("border".into(), xl_border(&b)));
            }
            for side in ["top", "bottom", "left", "right"] {
                if let Some(b) = get(&format!("border.{side}")) {
                    css.push((format!("border-{side}"), xl_border(&b)));
                }
            }
            if let Some(nf) = get("numfmt") {
                attrs.push_str(&format!(" data-numfmt=\"{}\"", esc_attr(&nf)));
            }
            let decl = decl_string(&css);
            // Formats used more than once: classes (fmt-1 …).
            let class = match classes.iter().position(|(_, d)| *d == decl) {
                Some(k) => k + 1,
                None => {
                    classes.push((format!("fmt-{}", classes.len() + 1), decl.clone()));
                    classes.len()
                }
            };
            let t = text.get(&(r, c)).cloned().unwrap_or_default();
            out.push_str(&format!("<td class=\"fmt-{class}\"{attrs}>{}</td>", esc(&t).replace('\n', "<br>")));
        }
        out.push_str("</tr>\n");
    }
    out.push_str("</table>\n");
    let mut css = format!("/* {file} {range} as HTML (docu html): each cell's format as CSS (classes fmt-N), number formats in data-numfmt. */\n");
    css.push_str(&format!(":root {{ --font-major: {}; --font-minor: {}; }}\n", font_list(&theme.major_latin, ""), font_list(&theme.minor_latin, "")));
    css.push_str("body { margin: 8px; font-family: var(--font-minor); font-size: 11pt; }\ntable { border-collapse: collapse; table-layout: fixed; }\ntd { padding: 1px 4px; overflow: hidden; }\n");
    for (n, d) in &classes {
        if !d.is_empty() {
            css.push_str(&format!(".{n} {{ {d} }}\n"));
        }
    }
    if opts.css_only {
        return Ok(css);
    }
    Ok(format!("<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<title>{}</title>\n<style>\n{css}</style>\n</head>\n<body>\n{out}</body>\n</html>\n", esc(file)))
}

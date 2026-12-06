//! What a document looks like, said in `docu style`'s properties (`font=Pretendard size=38pt
//! bold color=tx1 align=center`): the look of slides, shapes and paragraphs as PowerPoint shows
//! them (through placeholders, layouts, masters and the theme), of Word paragraphs and runs
//! (through their styles), of cells (through their formats). `docu look` prints it, `find
//! --look` shows it beside each match, `--like ADDR` applies one thing's look to another — so a
//! document's own style is what new pages and paragraphs are made in.
//!
//! A look has two parts: `look` (properties `docu style` sets) and `info` (what it does not: a
//! shape's geometry, shadow, a gradient; copy the thing to get those).

use super::office::{self, Theme};
use super::pptx::{level_props, scheme_name, Bullet, Ctx, DPara, DRun, Inherit, Inherits, Spacing};
use crate::doc::AnyDoc;
use crate::model::{Outline, RunInfo};
use crate::pptx::{Pptx, ShapeLoc};
use crate::text::at;
use crate::xml::{Document, Element, A, NONE, P};
use crate::{err, Result};
use serde_json::{json, Value};
use std::collections::HashMap;

/// `docu style` properties: (key, value), value "" for a flag.
pub type Look = Vec<(String, String)>;

/// A number for a property: at most two decimals, no trailing zeros.
pub fn num(v: f64) -> String {
    let s = format!("{:.2}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".into()
    } else {
        s.to_string()
    }
}

pub fn pts(v: f64) -> String {
    format!("{}pt", num(v))
}

/// The properties as a command line takes them: `bold`, `size=12pt`, `font="Calibri Light"`.
pub fn words(l: &Look) -> Vec<String> {
    l.iter()
        .map(|(k, v)| {
            if v.is_empty() {
                k.clone()
            } else if !v.chars().any(|c| c.is_whitespace() || "\"'$`\\!;&|<>()*?[]{}~".contains(c)) {
                format!("{k}={v}")
            } else if !v.contains('\'') {
                format!("{k}='{v}'")
            } else {
                format!("{k}=\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\"").replace('$', "\\$").replace('`', "\\`"))
            }
        })
        .collect()
}

/// The properties as `Props::parse` takes them (no shell quoting).
pub fn args(l: &Look) -> Vec<String> {
    l.iter().map(|(k, v)| if v.is_empty() { k.clone() } else { format!("{k}={v}") }).collect()
}

/// What `b` has that `base` does not (or has otherwise); flags `base` has and `b` lacks as `=false`.
pub fn delta(base: &Look, b: &Look) -> Look {
    let mut out: Look = b.iter().filter(|kv| !base.contains(kv)).cloned().collect();
    for (k, v) in base {
        if !b.iter().any(|(k2, _)| k2 == k) {
            if v.is_empty() {
                out.push((k.clone(), "false".into()));
            }
        }
    }
    out
}

fn push(l: &mut Look, k: &str, v: impl Into<String>) {
    l.push((k.to_string(), v.into()));
}

fn color_word(hex: &str, name: Option<&str>) -> String {
    match name {
        Some(n) => n.to_string(),
        None => format!("#{hex}"),
    }
}

// ── PowerPoint ──────────────────────────────────────────────────────────────────────────────

/// What a slide inherits from: its layout and master, the master's theme and color map.
pub(super) struct SlideCtx {
    pub(super) theme: Theme,
    pub(super) map: HashMap<String, String>,
    pub(super) inh: Inherits,
    pub(super) layout: Option<(String, Document)>,
    pub(super) master: Option<(String, Document)>,
}

#[derive(Default)]
pub(super) struct Cache {
    layouts: HashMap<String, (Document, Option<String>)>,
    masters: HashMap<String, (Document, Theme)>,
}

pub(super) fn slide_ctx(p: &Pptx, si: usize, cache: &mut Cache) -> SlideCtx {
    let slide = &p.slides[si];
    let mut layout = None;
    let mut master = None;
    let mut theme = Theme::load(&p.pkg, None);
    if let Some(lp) = &slide.layout {
        if !cache.layouts.contains_key(lp) {
            if let Ok(d) = p.pkg.xml(lp) {
                let mp = p.pkg.rels(lp).ok().and_then(|r| r.first_part("slideMaster"));
                cache.layouts.insert(lp.clone(), (d, mp));
            }
        }
        if let Some((ld, mp)) = cache.layouts.get(lp) {
            layout = Some((lp.clone(), ld.clone()));
            if let Some(mp) = mp {
                if !cache.masters.contains_key(mp) {
                    if let Ok(md) = p.pkg.xml(mp) {
                        let t = Theme::load(&p.pkg, p.pkg.rels(mp).ok().and_then(|r| r.first_part("theme")));
                        cache.masters.insert(mp.clone(), (md, t));
                    }
                }
                if let Some((md, t)) = cache.masters.get(mp) {
                    master = Some((mp.clone(), md.clone()));
                    theme = t.clone();
                }
            }
        }
    }
    let mut map = HashMap::new();
    if let Some(cm) = master.as_ref().and_then(|(_, d)| d.root.child(P, "clrMap")) {
        for a in cm.attrs() {
            map.insert(a.local().to_string(), a.value.clone());
        }
    }
    for d in [layout.as_ref().map(|l| &l.1), Some(&slide.doc)].into_iter().flatten() {
        if let Some(ov) = d.root.child(P, "clrMapOvr").and_then(|o| o.child(A, "overrideClrMapping")) {
            map.clear();
            for a in ov.attrs() {
                map.insert(a.local().to_string(), a.value.clone());
            }
        }
    }
    let inh = Inherits { layout: layout.as_ref().map(|l| l.1.clone()), master: master.as_ref().map(|m| m.1.clone()), pres: p.pres.root.child(P, "defaultTextStyle").cloned() };
    SlideCtx { theme, map, inh, layout, master }
}

fn font_of(f: &Option<String>, theme: &Theme, ea: bool) -> String {
    match f.as_deref() {
        Some(t) if t.starts_with('+') => theme.font(t, if ea { Some("ko-KR") } else { None }).unwrap_or_default(),
        Some(t) => t.to_string(),
        None => {
            if ea {
                theme.font("+mn-ea", Some("ko-KR")).unwrap_or_default()
            } else {
                theme.minor_latin.clone()
            }
        }
    }
}

/// A run's look.
pub(super) fn run_look(r: &DRun, theme: &Theme) -> Look {
    let mut l = Look::new();
    let latin = font_of(&r.latin, theme, false);
    let ea = font_of(&r.ea, theme, true);
    if !latin.is_empty() {
        push(&mut l, "font", latin.clone());
        if !ea.is_empty() && ea != latin {
            push(&mut l, "font.ea", ea);
        }
    } else if !ea.is_empty() {
        push(&mut l, "font", ea);
    }
    push(&mut l, "size", pts(r.size.unwrap_or(18.0)));
    if r.bold == Some(true) {
        push(&mut l, "bold", "");
    }
    if r.italic == Some(true) {
        push(&mut l, "italic", "");
    }
    if let Some(u) = r.underline.as_deref().filter(|u| *u != "none") {
        push(&mut l, "underline", match u {
            "sng" => "",
            "dbl" => "double",
            "heavy" => "thick",
            "dotted" | "dottedHeavy" => "dotted",
            "dash" | "dashHeavy" | "dashLong" | "dashLongHeavy" => "dash",
            "wavy" | "wavyHeavy" | "wavyDbl" => "wave",
            _ => "",
        });
    }
    match r.strike.as_deref() {
        Some("sngStrike") => push(&mut l, "strike", ""),
        Some("dblStrike") => push(&mut l, "dstrike", ""),
        _ => {}
    }
    match r.cap.as_deref() {
        Some("all") => push(&mut l, "caps", ""),
        Some("small") => push(&mut l, "smallcaps", ""),
        _ => {}
    }
    if let Some(b) = r.baseline.filter(|b| *b != 0.0) {
        push(&mut l, if b > 0.0 { "super" } else { "sub" }, "");
    }
    if let Some(s) = r.spc.filter(|s| *s != 0.0) {
        push(&mut l, "spacing", pts(s));
    }
    if let Some((hex, a)) = &r.color {
        if *a > 0.0 {
            push(&mut l, "color", color_word(hex, r.color_name.as_deref()));
        }
    }
    if let Some(h) = &r.highlight {
        push(&mut l, "highlight", format!("#{h}"));
    }
    l
}

/// A paragraph's own look (without its runs'); `all` keeps the defaults (left, no indent) that a
/// copy of the look needs and a reader does not.
fn para_look(d: &DPara, lvl: usize, size: f64, all: bool) -> Look {
    let mut l = Look::new();
    let align = match d.algn.as_deref() {
        Some("ctr") => "center",
        Some("r") => "right",
        Some("just") | Some("justLow") => "justify",
        Some("dist") | Some("thaiDist") => "distribute",
        _ => "left",
    };
    if all || align != "left" {
        push(&mut l, "align", align);
    }
    if lvl > 0 {
        push(&mut l, "level", (lvl + 1).to_string());
    }
    let mar = d.mar_l.unwrap_or(0.0);
    let ind = d.indent.unwrap_or(0.0);
    if all || mar != 0.0 {
        push(&mut l, "indent", pts(mar));
    }
    if ind < 0.0 {
        push(&mut l, "indent.hanging", pts(-ind));
    } else if ind > 0.0 || all {
        push(&mut l, "indent.first", pts(ind));
    }
    let sp = |s: &Option<Spacing>| match s {
        Some(Spacing::Pts(v)) => *v,
        Some(Spacing::Pct(v)) => v * size * 1.2,
        None => 0.0,
    };
    let (b, a) = (sp(&d.spc_bef), sp(&d.spc_aft));
    if all || b != 0.0 {
        push(&mut l, "before", pts(b));
    }
    if all || a != 0.0 {
        push(&mut l, "after", pts(a));
    }
    match &d.lnspc {
        Some(Spacing::Pct(v)) if all || (*v - 1.0).abs() > 0.001 => push(&mut l, "line", num(*v)),
        Some(Spacing::Pts(v)) => push(&mut l, "line", format!("exact:{}", pts(*v))),
        None if all => push(&mut l, "line", "1"),
        _ => {}
    }
    match &d.bullet {
        Some(Bullet::Char(c)) => push(&mut l, "bullet", c.clone()),
        Some(Bullet::Auto(..)) => push(&mut l, "list", "number"),
        _ if all => push(&mut l, "bullet", "none"),
        _ => {}
    }
    l
}

/// The paragraphs of a text body: each one's look, its runs' (with where they start) and its
/// level, as the slide shows them.
pub(super) struct ParaInfo {
    pub(super) para: Look,
    pub(super) para_all: Look,
    pub(super) runs: Vec<(usize, usize, String, Look)>,
    pub(super) base: Look,
    pub(super) text: String,
}

pub(super) fn body_paras(tb: &Element, ph: Option<&Element>, sc: &SlideCtx, ph_shapes: &Inherit) -> Vec<ParaInfo> {
    let ctx = Ctx { theme: &sc.theme, map: &sc.map };
    let own_list = tb.child(A, "lstStyle");
    let mut out = Vec::new();
    for p in tb.children_named(A, "p") {
        let ppr = p.child(A, "pPr");
        let lvl: usize = ppr.and_then(|x| x.attr_ns(NONE, "lvl")).and_then(|v| v.parse().ok()).unwrap_or(0);
        let mut dp = level_props(lvl, ph, &sc.inh, ph_shapes, own_list, &ctx);
        if let Some(x) = ppr {
            dp.apply(x, &ctx);
        }
        let mut runs = Vec::new();
        let mut pos = 0;
        let mut k = 0;
        let mut text = String::new();
        for r in p.elements() {
            match r.local() {
                "r" | "fld" => {
                    k += 1;
                    let mut rp = dp.run.clone();
                    if let Some(x) = r.child(A, "rPr") {
                        rp.apply(x, &ctx);
                    }
                    let t = r.child(A, "t").map(|t| t.text()).unwrap_or_default();
                    let n = t.chars().count();
                    runs.push((k, pos, t.clone(), run_look(&rp, &sc.theme)));
                    text.push_str(&t);
                    pos += n;
                }
                "br" => {
                    pos += 1;
                    text.push('\n');
                }
                _ => {}
            }
        }
        // The look most of the text has is the paragraph's; the other runs say how they differ.
        let base = if runs.is_empty() {
            let mut rp = dp.run.clone();
            if let Some(e) = p.child(A, "endParaRPr") {
                rp.apply(e, &ctx);
            }
            run_look(&rp, &sc.theme)
        } else {
            let mut weight: Vec<(Look, usize)> = Vec::new();
            for (_, _, t, l) in &runs {
                let n = t.chars().count().max(1);
                match weight.iter_mut().find(|(x, _)| x == l) {
                    Some(w) => w.1 += n,
                    None => weight.push((l.clone(), n)),
                }
            }
            let max = weight.iter().map(|w| w.1).max().unwrap_or(0);
            weight.into_iter().find(|w| w.1 == max).map(|w| w.0).unwrap_or_default()
        };
        let size = base.iter().find(|(k, _)| k == "size").and_then(|(_, v)| v.trim_end_matches("pt").parse().ok()).unwrap_or(18.0);
        out.push(ParaInfo { para: para_look(&dp, lvl, size, false), para_all: para_look(&dp, lvl, size, true), runs, base, text });
    }
    out
}

pub(super) fn ph_of(el: &Element) -> Option<&Element> {
    el.elements().find(|e| e.local().starts_with("nv")).and_then(|v| v.child(P, "nvPr")).and_then(|v| v.child(P, "ph"))
}

/// A DrawingML fill element as a look's `fill` (or an info word for what `style` does not make).
fn fill_word(f: &Element, ctx: &Ctx, key: &str, l: &mut Look, info: &mut Vec<String>) {
    match f.local() {
        "noFill" => push(l, key, "none"),
        "solidFill" => {
            if let Some((hex, a)) = office::dml_color(f, ctx.theme, ctx.map, None) {
                push(l, key, color_word(&hex, scheme_name(f).as_deref()));
                if a < 1.0 {
                    info.push(format!("{key}.alpha={}%", num(a * 100.0)));
                }
            }
        }
        "gradFill" => {
            let stops: Vec<String> = f
                .child(A, "gsLst")
                .map(|g| g.children_named(A, "gs").filter_map(|gs| office::dml_color(gs, ctx.theme, ctx.map, None).map(|(h, _)| color_word(&h, scheme_name(gs).as_deref()))).collect())
                .unwrap_or_default();
            info.push(format!("{key}=gradient({})", stops.join(",")));
        }
        "blipFill" => info.push(format!("{key}=picture")),
        "pattFill" => info.push(format!("{key}=pattern")),
        "grpFill" => info.push(format!("{key}=group")),
        _ => {}
    }
}

const FILLS: &[&str] = &["noFill", "solidFill", "gradFill", "blipFill", "pattFill", "grpFill"];

/// A shape's look: fill, outline, text body; geometry and effects as info.
pub(super) fn shape_look(el: &Element, sc: &SlideCtx) -> (Look, Vec<String>) {
    let ctx = Ctx { theme: &sc.theme, map: &sc.map };
    let mut l = Look::new();
    let mut info = Vec::new();
    let ph = ph_of(el);
    let ph_shapes = sc.inh.find(ph);
    let ph_sppr = ph_shapes.layout.as_ref().and_then(|e| e.child(P, "spPr")).or_else(|| ph_shapes.master.as_ref().and_then(|e| e.child(P, "spPr")));
    let sppr = el.child(P, "spPr");
    let style = el.child(P, "style");
    let is_pic = el.is(P, "pic");
    // Fill: the shape's own, else the theme style's (fillRef), else the placeholder's.
    if !is_pic && !el.is(P, "graphicFrame") && !el.is(P, "grpSp") {
        let own = sppr.and_then(|s| s.elements().find(|e| FILLS.contains(&e.local())));
        let inherited = ph_sppr.and_then(|s| s.elements().find(|e| FILLS.contains(&e.local())));
        match own.or(if style.is_none() { inherited } else { None }) {
            Some(f) => fill_word(f, &ctx, "fill", &mut l, &mut info),
            None => {
                if let Some(fr) = style.and_then(|s| s.child(A, "fillRef")).filter(|f| f.attr_ns(NONE, "idx").map(|i| i != "0").unwrap_or(false)) {
                    if let Some((hex, _)) = office::dml_color(fr, &sc.theme, &sc.map, None) {
                        push(&mut l, "fill", color_word(&hex, scheme_name(fr).as_deref()));
                    }
                }
            }
        }
    }
    // Outline.
    let ln = sppr.and_then(|s| s.child(A, "ln")).or_else(|| if style.is_none() { ph_sppr.and_then(|s| s.child(A, "ln")) } else { None });
    let lnref = style.and_then(|s| s.child(A, "lnRef")).filter(|f| f.attr_ns(NONE, "idx").map(|i| i != "0").unwrap_or(false));
    match (ln, lnref) {
        (Some(ln), _) => {
            let mut sub = Look::new();
            if let Some(f) = ln.elements().find(|e| FILLS.contains(&e.local())) {
                fill_word(f, &ctx, "line.color", &mut sub, &mut info);
            } else if let Some(r) = lnref {
                if let Some((hex, _)) = office::dml_color(r, &sc.theme, &sc.map, None) {
                    push(&mut sub, "line.color", color_word(&hex, scheme_name(r).as_deref()));
                }
            }
            let none = sub.iter().any(|(_, v)| v == "none");
            l.extend(sub);
            if !none {
                if let Some(w) = ln.attr_ns(NONE, "w").and_then(|v| v.parse::<f64>().ok()) {
                    push(&mut l, "line.width", pts(w / 12700.0));
                }
                if let Some(d) = ln.child(A, "prstDash").and_then(|d| d.attr_ns(NONE, "val")).filter(|d| *d != "solid") {
                    info.push(format!("dash={d}"));
                }
            }
        }
        (None, Some(r)) => {
            if let Some((hex, _)) = office::dml_color(r, &sc.theme, &sc.map, None) {
                push(&mut l, "line.color", color_word(&hex, scheme_name(r).as_deref()));
            }
        }
        _ => {}
    }
    // Rotation and flips.
    let xf = sppr.and_then(|s| s.child(A, "xfrm")).or_else(|| el.child(P, "xfrm")).or_else(|| el.child(P, "grpSpPr").and_then(|s| s.child(A, "xfrm")));
    if let Some(x) = xf {
        if let Some(r) = x.attr_ns(NONE, "rot").and_then(|v| v.parse::<f64>().ok()).filter(|r| *r != 0.0) {
            push(&mut l, "rotate", num(r / 60000.0));
        }
        for (a, w) in [("flipH", "flip=horizontal"), ("flipV", "flip=vertical")] {
            if x.attr_ns(NONE, a).map(|v| v == "1" || v == "true").unwrap_or(false) {
                info.push(w.into());
            }
        }
    }
    // Text body: the placeholders' body properties, then the shape's.
    if let Some(tb) = el.child(P, "txBody") {
        let mut body: HashMap<String, String> = HashMap::new();
        let mut autofit: Option<Element> = None;
        for src in [ph_shapes.master.as_ref().and_then(|e| e.child(P, "txBody")), ph_shapes.layout.as_ref().and_then(|e| e.child(P, "txBody")), Some(tb)] {
            if let Some(bp) = src.and_then(|t| t.child(A, "bodyPr")) {
                for a in bp.attrs() {
                    body.insert(a.local().to_string(), a.value.clone());
                }
                if let Some(af) = bp.elements().find(|e| matches!(e.local(), "normAutofit" | "spAutoFit" | "noAutofit")) {
                    autofit = Some(af.clone());
                }
            }
        }
        match body.get("anchor").map(|s| s.as_str()) {
            Some("ctr") => push(&mut l, "valign", "middle"),
            Some("b") => push(&mut l, "valign", "bottom"),
            _ => push(&mut l, "valign", "top"),
        }
        if body.get("wrap").map(|w| w == "none").unwrap_or(false) {
            push(&mut l, "wrap", "false");
        }
        match &autofit {
            Some(a) if a.local() == "normAutofit" => {
                push(&mut l, "autofit", "shrink");
                if let Some(s) = a.attr_ns(NONE, "fontScale").and_then(|v| v.parse::<f64>().ok()) {
                    info.push(format!("fontscale={}%", num(s / 1000.0)));
                }
            }
            Some(a) if a.local() == "spAutoFit" => push(&mut l, "autofit", "resize"),
            _ => {}
        }
        let ins = |k: &str, d: f64| body.get(k).and_then(|v| v.parse::<f64>().ok()).map(|v| v / 12700.0).unwrap_or(d);
        let (li, ti, ri, bi) = (ins("lIns", 7.2), ins("tIns", 3.6), ins("rIns", 7.2), ins("bIns", 3.6));
        if (li, ti, ri, bi) != (7.2, 3.6, 7.2, 3.6) {
            info.push(format!("inset={},{},{},{}pt", num(li), num(ti), num(ri), num(bi)));
        }
        if let Some(v) = body.get("vert").filter(|v| *v != "horz") {
            info.push(format!("vert={v}"));
        }
        if let Some(n) = body.get("numCol").filter(|n| *n != "1") {
            info.push(format!("columns={n}"));
        }
    }
    // Geometry and effects.
    let geom = sppr.and_then(|s| s.child(A, "prstGeom")).or_else(|| ph_sppr.and_then(|s| s.child(A, "prstGeom")));
    if sppr.and_then(|s| s.child(A, "custGeom")).is_some() {
        info.push("geom=custom".into());
    } else if let Some(g) = geom.and_then(|g| g.attr_ns(NONE, "prst")).filter(|g| *g != "rect") {
        let adj: Vec<String> = geom.and_then(|g| g.child(A, "avLst")).map(|a| a.children_named(A, "gd").filter_map(|gd| gd.attr_ns(NONE, "fmla").map(|f| f.trim_start_matches("val ").to_string())).collect()).unwrap_or_default();
        info.push(if adj.is_empty() { format!("geom={g}") } else { format!("geom={g}({})", adj.join(",")) });
    }
    let effects = sppr.and_then(|s| s.child(A, "effectLst"));
    if let Some(e) = effects {
        for x in e.elements() {
            match x.local() {
                "outerShdw" | "prstShdw" => {
                    let c = office::dml_color(x, &sc.theme, &sc.map, None).map(|(h, a)| if a < 1.0 { format!("#{h}@{}%", num(a * 100.0)) } else { format!("#{h}") });
                    let blur = x.attr_ns(NONE, "blurRad").and_then(|v| v.parse::<f64>().ok()).map(|v| pts(v / 12700.0));
                    let dist = x.attr_ns(NONE, "dist").and_then(|v| v.parse::<f64>().ok()).map(|v| pts(v / 12700.0));
                    let parts: Vec<String> = [c, blur.map(|b| format!("blur {b}")), dist.map(|d| format!("dist {d}"))].into_iter().flatten().collect();
                    info.push(if parts.is_empty() { "shadow".into() } else { format!("shadow({})", parts.join(" ")) });
                }
                "innerShdw" => info.push("inner-shadow".into()),
                "glow" => info.push("glow".into()),
                "softEdge" => info.push("soft-edge".into()),
                "reflection" => info.push("reflection".into()),
                _ => {}
            }
        }
    } else if style.and_then(|s| s.child(A, "effectRef")).and_then(|e| e.attr_ns(NONE, "idx")).map(|i| i != "0").unwrap_or(false) {
        info.push("effect=theme".into());
    }
    if is_pic {
        if el.child(P, "blipFill").and_then(|b| b.child(A, "srcRect")).map(|s| !s.attrs().is_empty()).unwrap_or(false) {
            info.push("cropped".into());
        }
    }
    (l, info)
}

/// A slide's theme as HTML pages see it: its colors by name (tx1, bg1 … through the slide's
/// color map), its heading and body fonts.
pub fn web_theme(p: &Pptx, si: usize) -> crate::web::style::Theme {
    let mut cache = Cache::default();
    let sc = slide_ctx(p, si, &mut cache);
    let mut colors = Vec::new();
    for k in ["accent1", "accent2", "accent3", "accent4", "accent5", "accent6", "dk1", "lt1", "dk2", "lt2", "hlink", "folHlink"] {
        if let Some(v) = sc.theme.colors.get(k) {
            colors.push((k.to_string(), v.to_uppercase()));
        }
    }
    for (alias, def) in [("tx1", "dk1"), ("bg1", "lt1"), ("tx2", "dk2"), ("bg2", "lt2")] {
        let mapped = sc.map.get(alias).cloned().unwrap_or_else(|| def.to_string());
        if let Some(v) = sc.theme.colors.get(&mapped) {
            colors.push((alias.to_string(), v.to_uppercase()));
        }
    }
    crate::web::style::Theme {
        colors,
        major: sc.theme.major_latin.clone(),
        minor: sc.theme.minor_latin.clone(),
        major_ea: sc.theme.font("+mj-ea", Some("ko-KR")).unwrap_or_default(),
        minor_ea: sc.theme.font("+mn-ea", Some("ko-KR")).unwrap_or_default(),
        size_pt: 18.0,
        text_color: "tx1".into(),
    }
}

/// The slide's background: (word, where it comes from).
pub(super) fn background(p: &Pptx, si: usize, sc: &SlideCtx) -> Option<String> {
    let ctx = Ctx { theme: &sc.theme, map: &sc.map };
    let srcs = [(Some(&p.slides[si].doc), ""), (sc.layout.as_ref().map(|l| &l.1), " (layout)"), (sc.master.as_ref().map(|m| &m.1), " (master)")];
    for (d, from) in srcs.into_iter().filter_map(|(d, f)| d.map(|d| (d, f))) {
        let Some(bg) = d.root.child(P, "cSld").and_then(|c| c.child(P, "bg")) else { continue };
        if let Some(pr) = bg.child(P, "bgPr") {
            let mut l = Look::new();
            let mut info = Vec::new();
            if let Some(f) = pr.elements().find(|e| FILLS.contains(&e.local())) {
                fill_word(f, &ctx, "background", &mut l, &mut info);
            }
            let w = l.first().map(|(k, v)| format!("{k}={v}")).or(info.first().cloned())?;
            return Some(format!("{w}{from}"));
        }
        if let Some(r) = bg.child(P, "bgRef") {
            let (hex, _) = office::dml_color(r, &sc.theme, &sc.map, None)?;
            return Some(format!("background={}{from}", color_word(&hex, scheme_name(r).as_deref())));
        }
    }
    None
}

/// The background a layout (or its master) gives.
pub(super) fn layout_background(sc: &SlideCtx) -> Option<String> {
    let ctx = Ctx { theme: &sc.theme, map: &sc.map };
    for d in [sc.layout.as_ref().map(|l| &l.1), sc.master.as_ref().map(|m| &m.1)].into_iter().flatten() {
        let Some(bg) = d.root.child(P, "cSld").and_then(|c| c.child(P, "bg")) else { continue };
        if let Some(pr) = bg.child(P, "bgPr") {
            let mut l = Look::new();
            let mut info = Vec::new();
            if let Some(f) = pr.elements().find(|e| FILLS.contains(&e.local())) {
                fill_word(f, &ctx, "background", &mut l, &mut info);
            }
            return l.first().map(|(k, v)| format!("{k}={v}")).or(info.first().cloned());
        }
        if let Some(r) = bg.child(P, "bgRef") {
            let (hex, _) = office::dml_color(r, &sc.theme, &sc.map, None)?;
            return Some(format!("background={}", color_word(&hex, scheme_name(r).as_deref())));
        }
    }
    None
}

/// Every look on the slides `filter` names (all slides when it is empty), keyed by address.
struct PptxLooks {
    items: HashMap<String, (Look, Vec<String>, Vec<RunInfo>)>,
    /// Paragraphs' full looks (for --like): address → (paragraph look with defaults, base run look).
    full: HashMap<String, (Look, Look)>,
    /// Paragraphs in order: (address, look words, text).
    paras: Vec<(String, Look, String)>,
    shapes: Vec<(String, String, String, Look, Vec<String>)>,
}

fn pptx_looks(p: &Pptx, slides: &[usize]) -> PptxLooks {
    let mut cache = Cache::default();
    let mut out = PptxLooks { items: HashMap::new(), full: HashMap::new(), paras: Vec::new(), shapes: Vec::new() };
    for &si in slides {
        let sc = slide_ctx(p, si, &mut cache);
        let doc = &p.slides[si].doc;
        let mut slide_info = Vec::new();
        if let Some(b) = background(p, si, &sc) {
            slide_info.push(b);
        }
        out.items.insert(format!("s{}", si + 1), (Look::new(), slide_info, Vec::new()));
        let shapes = Pptx::shapes(doc);
        for sh in &shapes {
            let el = at(&doc.root, &sh.path);
            let (l, info) = shape_look(el, &sc);
            let addr = format!("s{}.{}", si + 1, sh.id);
            if !l.is_empty() || !info.is_empty() {
                // A plain text frame (no fill, no outline) is not a look worth listing.
                let text_only = l.iter().all(|(k, v)| matches!(k.as_str(), "valign" | "wrap" | "autofit") || (matches!(k.as_str(), "fill" | "line.color") && v == "none"))
                    && info.iter().all(|i| i.starts_with("inset") || i.starts_with("fontscale"));
                if !text_only || sh.kind == "picture" {
                    out.shapes.push((addr.clone(), sh.kind.to_string(), sh.name.clone(), l.clone(), info.clone()));
                }
            }
            out.items.insert(addr, (l, info, Vec::new()));
        }
        for (baddr, body) in p.bodies(si, false) {
            // The shape the body belongs to (a table cell's: the table, no placeholder).
            let in_cell = baddr.contains(".r");
            let sh: Option<&ShapeLoc> = shapes.iter().filter(|s| baddr == format!("s{}.{}", si + 1, s.id) || baddr.starts_with(&format!("s{}.{}.r", si + 1, s.id))).last();
            let (ph, ph_shapes) = match sh.filter(|_| !in_cell) {
                Some(s) => {
                    let el = at(&doc.root, &s.path);
                    let ph = ph_of(el).cloned();
                    let inh = sc.inh.find(ph.as_ref());
                    (ph, inh)
                }
                None => (None, Inherit { layout: None, master: None }),
            };
            let tb = at(&doc.root, &body);
            for (i, pi) in body_paras(tb, ph.as_ref(), &sc, &ph_shapes).into_iter().enumerate() {
                let addr = format!("{baddr}.p{}", i + 1);
                let mut look = pi.para.clone();
                look.extend(pi.base.clone());
                let runs: Vec<RunInfo> = pi
                    .runs
                    .iter()
                    .filter(|(_, _, _, l)| *l != pi.base)
                    .map(|(k, start, t, l)| RunInfo { text: t.clone(), props: words(&delta(&pi.base, l)), start: *start, index: *k })
                    .collect();
                if !pi.text.trim().is_empty() {
                    out.paras.push((addr.clone(), look.clone(), pi.text.clone()));
                }
                out.full.insert(addr.clone(), (pi.para_all.clone(), pi.base.clone()));
                out.items.insert(addr, (look, Vec::new(), runs));
            }
        }
    }
    out
}

pub(super) fn slides_named(p: &Pptx, addrs: &[String]) -> Result<Vec<usize>> {
    if addrs.is_empty() {
        return Ok((0..p.slides.len()).collect());
    }
    let mut v = Vec::new();
    for a in addrs {
        let n: usize = a.strip_prefix('s').and_then(|r| r.split(['.', '[', '-']).next()).and_then(|n| n.parse().ok()).ok_or_else(|| err(format!("bad address {a:?} (s2, s2.sh3, s2.sh3.p1)")))?;
        if n == 0 || n > p.slides.len() {
            return Err(err(format!("{a}: the presentation has {} slides", p.slides.len())));
        }
        if let Some(to) = a.split_once('-').and_then(|(_, b)| b.trim_start_matches('s').parse::<usize>().ok()).filter(|_| !a.contains('.')) {
            for k in n..=to.min(p.slides.len()) {
                if !v.contains(&(k - 1)) {
                    v.push(k - 1);
                }
            }
        } else if !v.contains(&(n - 1)) {
            v.push(n - 1);
        }
    }
    Ok(v)
}

fn pptx_outline(p: &Pptx, addrs: &[String]) -> Result<Outline> {
    // Slide ranges (s4-s6) as the slides they name, for the outline's filter.
    let mut filter = Vec::new();
    for a in addrs {
        match a.split_once('-') {
            Some((x, y)) if !a.contains('.') => {
                let (x, y): (usize, usize) = (x.trim_start_matches('s').parse().map_err(|_| err(format!("bad address {a:?}")))?, y.trim_start_matches('s').parse().map_err(|_| err(format!("bad address {a:?}")))?);
                filter.extend((x..=y).map(|n| format!("s{n}")));
            }
            _ => filter.push(a.clone()),
        }
    }
    let mut o = p.outline(false, &filter)?;
    let looks = pptx_looks(p, &slides_named(p, &filter)?);
    for it in o.items.iter_mut() {
        if let Some((l, info, runs)) = looks.items.get(&it.addr) {
            it.look = words(l);
            it.info = info.clone();
            it.runs = runs.clone();
        }
    }
    Ok(o)
}

/// The look of one address as properties for `style` (`--like`): a paragraph's (its own and its
/// text's), a shape's (fill, outline, text body, and its first paragraph's), a slide's nothing.
fn pptx_like(p: &Pptx, addr: &str) -> Result<Look> {
    let looks = pptx_looks(p, &slides_named(p, &[addr.to_string()])?);
    let addr = match p.resolve(addr)? {
        crate::pptx::Target::Shape(si, sh) => format!("s{}.{}", si + 1, sh.id),
        crate::pptx::Target::Paras { slide, notes: false, first, body, .. } => {
            let b = p.bodies(slide, false).into_iter().find(|(_, b2)| *b2 == body).map(|(a, _)| a).unwrap_or_default();
            format!("{b}.p{first}")
        }
        crate::pptx::Target::Cell { slide, shape, row, col, .. } => format!("s{}.{}.r{}.c{}", slide + 1, shape.id, row + 1, col + 1),
        _ => return Err(err(format!("--like takes a shape, a paragraph or a table cell, not {addr}"))),
    };
    if let Some((para, run)) = looks.full.get(&addr) {
        let mut l = para.clone();
        l.extend(run.clone());
        return Ok(l);
    }
    let mut l = looks.items.get(&addr).map(|x| x.0.clone()).unwrap_or_default();
    // A shape or cell: its text's look too (its first paragraph's).
    if let Some((para, run)) = looks.full.get(&format!("{addr}.p1")) {
        l.extend(para.iter().filter(|(k, _)| k != "level").cloned());
        l.extend(run.clone());
    }
    Ok(l)
}

/// Slide numbers as ranges: s4-s10, s12.
fn ranges(nums: &[usize]) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < nums.len() {
        let mut j = i;
        while j + 1 < nums.len() && nums[j + 1] == nums[j] + 1 {
            j += 1;
        }
        out.push(if j > i + 1 { format!("s{}-s{}", nums[i], nums[j]) } else if j == i + 1 { format!("s{}, s{}", nums[i], nums[j]) } else { format!("s{}", nums[i]) });
        i = j + 1;
    }
    out.join(", ")
}

fn examples(v: &[String], n: usize) -> String {
    let mut s = v.iter().take(n).cloned().collect::<Vec<_>>().join(", ");
    if v.len() > n {
        s.push_str(&format!(" … (+{})", v.len() - n));
    }
    s
}

fn pptx_summary(p: &Pptx, file: &str) -> (String, Value) {
    let mut out = String::new();
    let (cx, cy) = p.slide_size();
    let (w, h) = (cx as f64 / 360000.0, cy as f64 / 360000.0);
    let ratio = cx as f64 / cy.max(1) as f64;
    let shape = [(16.0 / 9.0, "16:9"), (4.0 / 3.0, "4:3"), (16.0 / 10.0, "16:10"), (1.0, "1:1")].iter().find(|(r, _)| (ratio - r).abs() < 0.01).map(|(_, n)| *n).unwrap_or("custom");
    out.push_str(&format!("{file}: {}, {} slide{}, {} x {} cm ({shape})\n", p.kind, p.slides.len(), if p.slides.len() == 1 { "" } else { "s" }, num(w), num(h)));
    // The theme (the first master's).
    let mut cache = Cache::default();
    let sc = if p.slides.is_empty() { None } else { Some(slide_ctx(p, 0, &mut cache)) };
    let master_part = p.pres_rels.first_part("slideMaster");
    let theme_part = master_part.as_ref().and_then(|m| p.pkg.rels(m).ok()).and_then(|r| r.first_part("theme"));
    let theme = sc.as_ref().map(|s| s.theme.clone()).unwrap_or_else(|| Theme::load(&p.pkg, theme_part.clone()));
    let theme_name = theme_part.as_ref().and_then(|t| p.pkg.xml(t).ok()).and_then(|d| d.root.attr_ns(NONE, "name").map(str::to_string)).unwrap_or_default();
    let ea = |major: bool| theme.font(if major { "+mj-ea" } else { "+mn-ea" }, Some("ko-KR")).unwrap_or_default();
    let fonts = |major: bool| {
        let l = if major { &theme.major_latin } else { &theme.minor_latin };
        let e = ea(major);
        if e.is_empty() || &e == l {
            l.clone()
        } else {
            format!("{l} / {e} (East Asian)")
        }
    };
    out.push_str(&format!("theme{}: headings {}, body {}\n", if theme_name.is_empty() { String::new() } else { format!(" \"{theme_name}\"") }, fonts(true), fonts(false)));
    let order = ["dk1", "lt1", "dk2", "lt2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6", "hlink", "folHlink"];
    fn alias(k: &str) -> &str {
        match k {
            "dk1" => "tx1",
            "lt1" => "bg1",
            "dk2" => "tx2",
            "lt2" => "bg2",
            k => k,
        }
    }
    let colors: Vec<String> = order.iter().filter_map(|k| theme.colors.get(*k).map(|v| format!("{}=#{v}", alias(k)))).collect();
    out.push_str(&format!("  colors: {}\n", colors.join(" ")));
    // Layouts, with the slides that use them and their placeholders.
    out.push_str("layouts (slides using them; their placeholders):\n");
    let mut layouts_json = Vec::new();
    for m in p.pres_rels.by_kind("slideMaster") {
        let Some(mp) = p.pres_rels.part(&m.id) else { continue };
        let Ok(mrels) = p.pkg.rels(&mp) else { continue };
        for l in mrels.by_kind("slideLayout") {
            let Some(lp) = mrels.part(&l.id) else { continue };
            let Ok(ld) = p.pkg.xml(&lp) else { continue };
            let name = ld.root.child(P, "cSld").and_then(|c| c.attr_ns(NONE, "name")).unwrap_or("").to_string();
            let used: Vec<usize> = p.slides.iter().enumerate().filter(|(_, s)| s.layout.as_deref() == Some(lp.as_str())).map(|(i, _)| i + 1).collect();
            let phs: Vec<String> = Pptx::shapes(&ld)
                .iter()
                .filter_map(|s| s.placeholder.as_ref().map(|(t, idx)| (t, idx, s)))
                .filter(|(t, _, _)| !matches!(t.as_str(), "dt" | "ftr" | "sldNum"))
                .map(|(t, idx, _)| if idx.is_empty() || t != "body" { t.clone() } else { format!("{t} {idx}") })
                .collect();
            let own = Pptx::shapes(&ld).iter().filter(|s| s.placeholder.is_none()).count();
            // The background the layout gives its slides (its own or its master's).
            let bg = p.slides.iter().position(|s| s.layout.as_deref() == Some(lp.as_str())).and_then(|si| layout_background(&slide_ctx(p, si, &mut cache)));
            out.push_str(&format!(
                "  {name}: {}; {}{}{}\n",
                if used.is_empty() { "not used".to_string() } else { ranges(&used) },
                if phs.is_empty() { "no placeholders".to_string() } else { phs.join(", ") },
                if own > 0 { format!(" (+{own} drawn shape{})", if own == 1 { "" } else { "s" }) } else { String::new() },
                bg.as_ref().map(|b| format!("; {b}")).unwrap_or_default()
            ));
            layouts_json.push(json!({"name": name, "slides": used, "placeholders": phs, "shapes": own, "background": bg}));
        }
    }
    let looks = pptx_looks(p, &(0..p.slides.len()).collect::<Vec<_>>());
    // Text looks, most used first.
    let mut groups: Vec<(Look, Vec<String>)> = Vec::new();
    for (addr, l, _) in &looks.paras {
        match groups.iter_mut().find(|(x, _)| x == l) {
            Some(g) => g.1.push(addr.clone()),
            None => groups.push((l.clone(), vec![addr.clone()])),
        }
    }
    groups.sort_by(|a, b| b.1.len().cmp(&a.1.len()));
    out.push_str(&format!("text looks ({} paragraphs; most used first):\n", looks.paras.len()));
    let shown = 14;
    for (l, addrs) in groups.iter().take(shown) {
        out.push_str(&format!("  {:>3}x {} — {}\n", addrs.len(), words(l).join(" "), examples(addrs, 3)));
    }
    if groups.len() > shown {
        out.push_str(&format!("  … {} more (docu look FILE sN for a slide's)\n", groups.len() - shown));
    }
    // Shape looks (fills, outlines, geometry: cards, frames, decorations), by name when they share one.
    let mut sgroups: Vec<(String, Vec<String>, Vec<String>)> = Vec::new();
    for (addr, kind, name, l, info) in &looks.shapes {
        let mut key: Vec<String> = vec![kind.clone()];
        key.extend(words(l));
        if !info.is_empty() {
            key.push("|".into());
            key.extend(info.iter().cloned());
        }
        let k = key.join(" ");
        let label = if name.is_empty() { addr.clone() } else { format!("{addr} {name}") };
        match sgroups.iter_mut().find(|(x, _, _)| *x == k) {
            Some(g) => g.1.push(label),
            None => sgroups.push((k, vec![label], vec![addr.clone()])),
        }
    }
    sgroups.sort_by(|a, b| b.1.len().cmp(&a.1.len()));
    out.push_str(&format!("shape looks ({} shapes and pictures with a fill, outline or effect):\n", looks.shapes.len()));
    for (k, labels, _) in sgroups.iter().take(shown) {
        out.push_str(&format!("  {:>3}x {} — {}\n", labels.len(), k, examples(labels, 3)));
    }
    if sgroups.len() > shown {
        out.push_str(&format!("  … {} more\n", sgroups.len() - shown));
    }
    out.push_str("(docu look FILE s3 shows a slide's; docu slide FILE dup N, docu copy FILE SHAPE SLIDE and --like ADDR reuse them)\n");
    let j = json!({
        "file": file,
        "format": p.kind,
        "slides": p.slides.len(),
        "size_cm": [num(w), num(h)],
        "theme": {"name": theme_name, "fonts": {"headings": fonts(true), "body": fonts(false)}, "colors": colors},
        "layouts": layouts_json,
        "text_looks": groups.iter().map(|(l, a)| json!({"look": words(l), "count": a.len(), "where": a})).collect::<Vec<_>>(),
        "shape_looks": sgroups.iter().map(|(k, l, _)| json!({"look": k, "count": l.len(), "where": l})).collect::<Vec<_>>(),
    });
    (out, j)
}

/// The transform of a shape element (`a:xfrm` in its properties, `p:xfrm` of a frame).
fn xfrm_mut(el: &mut Element) -> Option<&mut Element> {
    if el.child(P, "xfrm").is_some() {
        return el.child_mut(P, "xfrm");
    }
    let props = ["spPr", "grpSpPr"].into_iter().find(|n| el.child(P, n).and_then(|s| s.child(A, "xfrm")).is_some())?;
    el.child_mut(P, props)?.child_mut(A, "xfrm")
}

fn attr_f(e: &Element, a: &str) -> f64 {
    e.attr_ns(NONE, a).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0)
}

/// Moves a shape by (dx, dy) EMU.
pub fn shift(el: &mut Element, dx: i64, dy: i64) {
    if let Some(off) = xfrm_mut(el).and_then(|x| x.child_mut(A, "off")) {
        let (x, y) = (attr_f(off, "x") as i64, attr_f(off, "y") as i64);
        off.set_attr("x", NONE, &(x + dx).to_string());
        off.set_attr("y", NONE, &(y + dy).to_string());
    }
}

/// Where a shape element is (x, y) in EMU.
pub fn origin(el: &Element) -> Option<(i64, i64)> {
    let x = el.child(P, "xfrm").or_else(|| el.child(P, "spPr").and_then(|s| s.child(A, "xfrm"))).or_else(|| el.child(P, "grpSpPr").and_then(|s| s.child(A, "xfrm")))?;
    let off = x.child(A, "off")?;
    Some((attr_f(off, "x") as i64, attr_f(off, "y") as i64))
}

/// A group's child coordinates mapped to its parent's: the shape's offset and size.
fn through_group(el: &mut Element, group: &Element) {
    let Some(gx) = group.child(P, "grpSpPr").and_then(|s| s.child(A, "xfrm")) else { return };
    let (Some(off), Some(ext)) = (gx.child(A, "off"), gx.child(A, "ext")) else { return };
    let ch_off = gx.child(A, "chOff");
    let ch_ext = gx.child(A, "chExt");
    let (cx0, cy0) = ch_off.map(|c| (attr_f(c, "x"), attr_f(c, "y"))).unwrap_or((attr_f(off, "x"), attr_f(off, "y")));
    let (cw, chh) = ch_ext.map(|c| (attr_f(c, "cx"), attr_f(c, "cy"))).unwrap_or((attr_f(ext, "cx"), attr_f(ext, "cy")));
    let sx = if cw > 0.0 { attr_f(ext, "cx") / cw } else { 1.0 };
    let sy = if chh > 0.0 { attr_f(ext, "cy") / chh } else { 1.0 };
    let (ox, oy) = (attr_f(off, "x"), attr_f(off, "y"));
    if let Some(x) = xfrm_mut(el) {
        if let Some(o) = x.child_mut(A, "off") {
            let (x0, y0) = (attr_f(o, "x"), attr_f(o, "y"));
            o.set_attr("x", NONE, &((ox + (x0 - cx0) * sx).round() as i64).to_string());
            o.set_attr("y", NONE, &((oy + (y0 - cy0) * sy).round() as i64).to_string());
        }
        if let Some(e) = x.child_mut(A, "ext") {
            let (w, h) = (attr_f(e, "cx"), attr_f(e, "cy"));
            e.set_attr("cx", NONE, &((w * sx).round() as i64).to_string());
            e.set_attr("cy", NONE, &((h * sy).round() as i64).to_string());
        }
    }
}

fn props_of(l: &Look) -> Result<crate::props::Props> {
    crate::props::Props::parse(&args(l))
}

/// A copy of a shape that stands on its own on any slide: a group member in slide coordinates,
/// a placeholder made a plain shape that looks as it did (its position, fill, outline, body
/// and every paragraph's and run's look written on it). For `docu copy` and `textbox --like`.
pub fn standalone(p: &Pptx, si: usize, loc: &ShapeLoc) -> Result<Element> {
    if !Pptx::copyable(loc.kind) {
        return Err(err(format!("s{}.{} is a {}, which keeps parts of its own: copy the slide (docu slide FILE dup {})", si + 1, loc.id, loc.kind, si + 1)));
    }
    let doc = &p.slides[si].doc;
    let mut el = at(&doc.root, &loc.path).clone();
    if loc.id.contains('.') {
        let shapes = Pptx::shapes(doc);
        let mut gid = loc.id.rsplit_once('.').map(|(g, _)| g.to_string());
        while let Some(g) = gid {
            if let Some(gl) = shapes.iter().find(|s| s.id == g) {
                through_group(&mut el, at(&doc.root, &gl.path));
            }
            gid = g.rsplit_once('.').map(|(x, _)| x.to_string());
        }
    }
    let Some(ph) = ph_of(&el).cloned() else { return Ok(el) };
    let mut cache = Cache::default();
    let sc = slide_ctx(p, si, &mut cache);
    let inh = sc.inh.find(Some(&ph));
    let ph_sppr = inh.layout.as_ref().and_then(|e| e.child(P, "spPr")).or_else(|| inh.master.as_ref().and_then(|e| e.child(P, "spPr"))).cloned();
    // Position, geometry, fill, outline and effects the placeholder gave it.
    let props_name = if el.is(P, "grpSp") { "grpSpPr" } else { "spPr" };
    if el.child(P, props_name).is_none() && !el.is(P, "graphicFrame") {
        let e = Element::new(&el.qualify(props_name), P);
        let at_i = el.children.iter().position(|n| n.as_element().map(|e| !e.local().starts_with("nv")).unwrap_or(false)).unwrap_or(el.children.len());
        el.children.insert(at_i, crate::xml::Node::Element(e));
    }
    if let Some(sp) = el.child_mut(P, props_name) {
        if sp.child(A, "xfrm").is_none() {
            if let Some((x, y, w, h)) = p.geometry(si, loc) {
                let pa = if sp.ns() == A { sp.prefix().to_string() } else { "a".to_string() };
                let mut xf = Element::new(&format!("{pa}:xfrm"), A);
                let mut off = Element::new(&format!("{pa}:off"), A);
                off.set_attr("x", NONE, &x.to_string());
                off.set_attr("y", NONE, &y.to_string());
                let mut ext = Element::new(&format!("{pa}:ext"), A);
                ext.set_attr("cx", NONE, &w.to_string());
                ext.set_attr("cy", NONE, &h.to_string());
                xf.push(off);
                xf.push(ext);
                crate::xml::put_in_order(sp, xf, crate::dml::SPPR_ORDER);
            }
        }
        if let Some(ps) = &ph_sppr {
            let has = |sp: &Element, names: &[&str]| sp.elements().any(|e| names.contains(&e.local()));
            let mut add: Vec<Element> = Vec::new();
            if !has(sp, &["prstGeom", "custGeom"]) {
                add.extend(ps.elements().filter(|e| matches!(e.local(), "prstGeom" | "custGeom")).cloned());
            }
            if !has(sp, FILLS) {
                add.extend(ps.elements().filter(|e| FILLS.contains(&e.local())).cloned());
            }
            if !has(sp, &["ln"]) {
                add.extend(ps.elements().filter(|e| e.local() == "ln").cloned());
            }
            if !has(sp, &["effectLst", "effectDag"]) {
                add.extend(ps.elements().filter(|e| matches!(e.local(), "effectLst" | "effectDag")).cloned());
            }
            for e in add {
                crate::xml::put_in_order(sp, e, crate::dml::SPPR_ORDER);
            }
        }
    }
    // The text: body properties from the placeholders, then every paragraph's and run's look.
    if el.child(P, "txBody").is_some() {
        let paras = body_paras(el.child(P, "txBody").unwrap(), Some(&ph), &sc, &inh);
        let mut body_attrs: Vec<(String, String)> = Vec::new();
        let mut autofit: Option<Element> = None;
        for src in [inh.master.as_ref().and_then(|e| e.child(P, "txBody")), inh.layout.as_ref().and_then(|e| e.child(P, "txBody"))].into_iter().flatten() {
            if let Some(bp) = src.child(A, "bodyPr") {
                for a in bp.attrs() {
                    body_attrs.retain(|(k, _)| k != &a.name);
                    body_attrs.push((a.name.clone(), a.value.clone()));
                }
                if let Some(af) = bp.elements().find(|e| matches!(e.local(), "normAutofit" | "spAutoFit" | "noAutofit")) {
                    autofit = Some(af.clone());
                }
            }
        }
        let tb = el.child_mut(P, "txBody").unwrap();
        if tb.child(A, "bodyPr").is_none() {
            let e = Element::new(&tb.qualify("bodyPr"), A);
            tb.children.insert(0, crate::xml::Node::Element(e));
        }
        let bp = tb.child_mut(A, "bodyPr").unwrap();
        for (k, v) in body_attrs {
            if bp.attr(&k).is_none() && !k.starts_with("xmlns") {
                bp.set_attr(&k, NONE, &v);
            }
        }
        if let Some(af) = autofit {
            if !bp.elements().any(|e| matches!(e.local(), "normAutofit" | "spAutoFit" | "noAutofit")) {
                crate::xml::put_in_order(bp, af, &["prstTxWarp", "noAutofit", "normAutofit", "spAutoFit", "scene3d", "sp3d", "flatTx", "extLst"]);
            }
        }
        let mut pi = 0;
        for pe in tb.elements_mut() {
            if !pe.is(A, "p") {
                continue;
            }
            let Some(info) = paras.get(pi) else { break };
            pi += 1;
            if pe.position(A, "pPr").is_none() {
                let e = Element::new(&pe.qualify("pPr"), A);
                pe.children.insert(0, crate::xml::Node::Element(e));
            }
            crate::dml::apply_ppr(pe.child_mut(A, "pPr").unwrap(), &props_of(&info.para_all)?);
            let mut k = 0;
            for r in pe.elements_mut() {
                let look = match r.local() {
                    "r" | "fld" => {
                        k += 1;
                        info.runs.iter().find(|x| x.0 == k).map(|x| x.3.clone()).unwrap_or_else(|| info.base.clone())
                    }
                    "endParaRPr" => info.base.clone(),
                    _ => continue,
                };
                let mut look = look;
                for flag in ["bold", "italic"] {
                    if !look.iter().any(|(k, _)| k == flag) {
                        push(&mut look, flag, "false");
                    }
                }
                let props = props_of(&look)?;
                if r.local() == "endParaRPr" {
                    crate::dml::apply_rpr(r, &props);
                    continue;
                }
                if r.position(A, "rPr").is_none() {
                    let e = Element::new(&r.qualify("rPr"), A);
                    r.children.insert(0, crate::xml::Node::Element(e));
                }
                crate::dml::apply_rpr(r.child_mut(A, "rPr").unwrap(), &props);
            }
        }
    }
    // No longer a placeholder.
    let nv = el.elements_mut().find(|e| e.local().starts_with("nv"));
    if let Some(nvpr) = nv.and_then(|v| v.child_mut(P, "nvPr")) {
        nvpr.remove_children(P, "ph");
    }
    Ok(el)
}

/// The look of `src` as properties for `style` or `insert` on `target`: only what the target
/// takes (a paragraph: no shape properties; a shape: no level).
pub fn like_props(d: &AnyDoc, src: &str, target: Option<&str>) -> Result<Look> {
    let mut l = like(d, src)?;
    // A text look replaces the target's: its runs' own formatting goes first (as a format
    // painter does), and in a slide what the source is not (bold, italic) is said, so the
    // target's placeholder does not bring it back.
    if l.iter().any(|(k, _)| k == "size" || k == "font") && matches!(d, AnyDoc::Pptx(_) | AnyDoc::Docx(_)) {
        if let AnyDoc::Pptx(_) = d {
            for f in ["bold", "italic"] {
                if !l.iter().any(|(k, _)| k == f) {
                    push(&mut l, f, "false");
                }
            }
        }
        l.insert(0, ("clear".to_string(), String::new()));
    }
    if let (AnyDoc::Pptx(p), Some(t)) = (d, target) {
        const SHAPE: &[&str] = &["fill", "line.color", "line.width", "rotate", "valign", "autofit", "wrap"];
        match p.resolve(t)? {
            crate::pptx::Target::Paras { .. } | crate::pptx::Target::Notes(_) => l.retain(|(k, _)| !SHAPE.contains(&k.as_str())),
            crate::pptx::Target::Cell { .. } | crate::pptx::Target::Row { .. } => l.retain(|(k, _)| !matches!(k.as_str(), "rotate" | "autofit" | "wrap" | "line.color" | "line.width" | "level")),
            _ => l.retain(|(k, _)| k != "level"),
        }
    }
    Ok(l)
}

// ── Word ────────────────────────────────────────────────────────────────────────────────────

use super::docx::{Conv as WordConv, PP, RP};
use crate::docx::{Docx, Wml};

fn word_run_look(rp: &RP, theme: &Theme) -> Look {
    let mut l = Look::new();
    let latin = rp.latin(theme);
    let ea = rp.east_asian(theme).unwrap_or_default();
    push(&mut l, "font", latin.clone());
    if !ea.is_empty() && ea != latin {
        push(&mut l, "font.ea", ea);
    }
    push(&mut l, "size", pts(rp.size.unwrap_or(10.0)));
    if rp.bold == Some(true) {
        push(&mut l, "bold", "");
    }
    if rp.italic == Some(true) {
        push(&mut l, "italic", "");
    }
    if let Some((u, _)) = rp.underline.as_ref().filter(|(u, _)| u != "none") {
        push(&mut l, "underline", match u.as_str() {
            "single" => "",
            "double" => "double",
            "thick" => "thick",
            "dotted" | "dottedHeavy" => "dotted",
            "dash" | "dashedHeavy" | "dashLong" | "dashLongHeavy" => "dash",
            "wave" | "wavyHeavy" | "wavyDouble" => "wave",
            "words" => "words",
            _ => "",
        });
    }
    if rp.strike == Some(true) {
        push(&mut l, "strike", "");
    }
    if rp.dstrike == Some(true) {
        push(&mut l, "dstrike", "");
    }
    if rp.caps == Some(true) {
        push(&mut l, "caps", "");
    }
    if rp.small_caps == Some(true) {
        push(&mut l, "smallcaps", "");
    }
    match rp.vert.as_deref() {
        Some("superscript") => push(&mut l, "super", ""),
        Some("subscript") => push(&mut l, "sub", ""),
        _ => {}
    }
    if let Some(sp) = rp.spacing.filter(|s| *s != 0.0) {
        push(&mut l, "spacing", pts(sp));
    }
    if let Some(c) = rp.color.as_deref().filter(|c| !c.eq_ignore_ascii_case("auto")) {
        push(&mut l, "color", format!("#{c}"));
    }
    if let Some(h) = rp.highlight.as_deref().filter(|h| !h.is_empty()) {
        push(&mut l, "highlight", format!("#{h}"));
    }
    if let Some(h) = rp.shade.as_deref() {
        push(&mut l, "bg", format!("#{h}"));
    }
    if rp.hidden == Some(true) {
        push(&mut l, "hidden", "");
    }
    l
}

fn word_para_look(pp: &PP, conv: &WordConv, d: &Docx, all: bool) -> Look {
    let mut l = Look::new();
    if let Some(sid) = &pp.style {
        push(&mut l, "style", d.style_name(sid));
    }
    let align = match pp.jc.as_deref() {
        Some("center") => "center",
        Some("right") | Some("end") => "right",
        Some("both") => "justify",
        Some("distribute") => "distribute",
        _ => "left",
    };
    if all || align != "left" {
        push(&mut l, "align", align);
    }
    let left = pp.left.unwrap_or(0.0);
    if all || left != 0.0 {
        push(&mut l, "indent", pts(left));
    }
    if let Some(r) = pp.right.filter(|r| *r != 0.0) {
        push(&mut l, "indent.right", pts(r));
    }
    match pp.first.unwrap_or(0.0) {
        f if f < 0.0 => push(&mut l, "indent.hanging", pts(-f)),
        f if f > 0.0 || all => push(&mut l, "indent.first", pts(f)),
        _ => {}
    }
    let b = pp.before.unwrap_or(0.0);
    if all || b != 0.0 {
        push(&mut l, "before", pts(b));
    }
    let a = pp.after.unwrap_or(0.0);
    if all || a != 0.0 {
        push(&mut l, "after", pts(a));
    }
    match (pp.line, pp.line_rule.as_deref()) {
        (Some(v), Some("exact")) => push(&mut l, "line", format!("exact:{}", pts(v / 20.0))),
        (Some(v), Some("atLeast")) => push(&mut l, "line", format!("least:{}", pts(v / 20.0))),
        (Some(v), _) if all || (v - 240.0).abs() > 0.5 => push(&mut l, "line", num(v / 240.0)),
        (None, _) if all => push(&mut l, "line", "1"),
        _ => {}
    }
    if pp.keep_next == Some(true) {
        push(&mut l, "keepnext", "");
    }
    if pp.keep_lines == Some(true) {
        push(&mut l, "keeplines", "");
    }
    if pp.page_break_before == Some(true) {
        push(&mut l, "pagebreak", "");
    }
    if let Some((id, lvl)) = pp.num.as_ref().filter(|(id, _)| id != "0") {
        let bullet = conv.level(id, *lvl).map(|lv| lv.fmt == "bullet").unwrap_or(false);
        push(&mut l, "list", if bullet { "bullet" } else { "number" });
        if *lvl > 0 {
            push(&mut l, "level", (lvl + 1).to_string());
        }
    }
    l
}

/// A paragraph without its mark's own formatting (what its runs start from).
fn without_mark(p: &Element) -> Element {
    let mut q = Element::new(&p.qualify("p"), crate::xml::W);
    if let Some(ppr) = p.child(crate::xml::W, "pPr") {
        let mut c = ppr.clone();
        c.remove_children(crate::xml::W, "rPr");
        q.push(c);
    }
    q
}

pub(super) struct WordPara {
    pub(super) addr: String,
    pub(super) look: Look,
    pub(super) full: (Look, Look),
    pub(super) style_look: Look,
    pub(super) runs: Vec<(usize, usize, String, Look)>,
    pub(super) base: Look,
    pub(super) text: String,
}

pub(super) fn word_paras(d: &Docx, conv: &WordConv) -> Vec<WordPara> {
    let mut out = Vec::new();
    for s in 0..d.stories.len() {
        let (paras, tables) = d.scan(s);
        let pre = d.story_prefix(s);
        for p in paras.iter().filter(|p| p.index != 0) {
            let el = d.para_el(p);
            let ts = p.cell.and_then(|(ti, _, _)| tables.get(ti)).and_then(|t| {
                let tel = at(d.story_el(s), &t.path);
                tel.child(crate::xml::W, "tblPr").and_then(|x| x.child(crate::xml::W, "tblStyle")).and_then(|x| x.val()).map(str::to_string)
            });
            let (pp, mark) = conv.para_props(el, ts.as_deref());
            let (_, base_rp) = conv.para_props(&without_mark(el), ts.as_deref());
            // The runs, as text::segments sees them.
            let mut runs: Vec<(usize, usize, String, Look)> = Vec::new();
            let mut last: Option<Vec<usize>> = None;
            let mut text = String::new();
            for seg in crate::text::segments(&Wml, el) {
                let t = seg.display.clone().unwrap_or(seg.text.clone());
                text.push_str(&t);
                if last.as_ref() == Some(&seg.run) {
                    if let Some(r) = runs.last_mut() {
                        r.2.push_str(&t);
                    }
                    continue;
                }
                last = Some(seg.run.clone());
                let run = at(el, &seg.run);
                let rp = conv.run_props(&base_rp, run);
                runs.push((runs.len() + 1, seg.start, t, word_run_look(&rp, &conv.theme)));
            }
            let base = if runs.is_empty() {
                word_run_look(&mark, &conv.theme)
            } else {
                let mut weight: Vec<(Look, usize)> = Vec::new();
                for (_, _, t, l) in &runs {
                    let n = t.chars().count().max(1);
                    match weight.iter_mut().find(|(x, _)| x == l) {
                        Some(w) => w.1 += n,
                        None => weight.push((l.clone(), n)),
                    }
                }
                let max = weight.iter().map(|w| w.1).max().unwrap_or(0);
                weight.into_iter().find(|w| w.1 == max).map(|w| w.0).unwrap_or_default()
            };
            let mut look = word_para_look(&pp, conv, d, false);
            look.extend(base.clone());
            // What its style alone gives (for the summary and --like).
            let mut only_style = Element::new(&el.qualify("p"), crate::xml::W);
            if let Some(sid) = &pp.style {
                let mut ppr = Element::new(&el.qualify("pPr"), crate::xml::W);
                let mut ps = Element::new(&el.qualify("pStyle"), crate::xml::W);
                ps.set_own("val", sid);
                ppr.push(ps);
                only_style.push(ppr);
            }
            let (spp, srp) = conv.para_props(&only_style, ts.as_deref());
            let mut style_look = word_para_look(&spp, conv, d, false);
            style_look.extend(word_run_look(&srp, &conv.theme));
            out.push(WordPara { addr: format!("{pre}p{}", p.index), look, full: (word_para_look(&pp, conv, d, true), base.clone()), style_look, runs, base, text });
        }
    }
    out
}

fn word_outline(d: &Docx, addrs: &[String]) -> Result<Outline> {
    let fonts = super::world::Fonts::empty();
    let conv = WordConv::new(d, &fonts);
    let mut o = crate::doc::filter_outline(d.outline(false), addrs);
    let paras = word_paras(d, &conv);
    for it in o.items.iter_mut() {
        if let Some(w) = paras.iter().find(|w| w.addr == it.addr) {
            it.look = words(&w.look);
            it.runs = w.runs.iter().filter(|(_, _, _, l)| *l != w.base).map(|(k, start, t, l)| RunInfo { text: t.clone(), props: words(&delta(&w.base, l)), start: *start, index: *k }).collect();
        }
    }
    Ok(o)
}

/// A Word paragraph's look for --like: its style and the formatting it has on top of it.
fn word_like(d: &Docx, addr: &str) -> Result<Look> {
    let fonts = super::world::Fonts::empty();
    let conv = WordConv::new(d, &fonts);
    let first = match d.resolve(addr)? {
        crate::docx::Target::Paras { paras, story, .. } => {
            let p = paras.first().ok_or_else(|| err(format!("{addr}: no paragraph")))?;
            format!("{}p{}", d.story_prefix(story), p.index)
        }
        _ => return Err(err(format!("--like {addr}: a paragraph (p3, t1.r2.c1.p1)"))),
    };
    let w = word_paras(d, &conv).into_iter().find(|w| w.addr == first).ok_or_else(|| err(format!("{addr}: no paragraph")))?;
    let mut full = w.full.0.clone();
    full.extend(w.full.1.clone());
    let style: Look = full.iter().filter(|(k, _)| k == "style").cloned().collect();
    let mut l = style;
    l.extend(delta(&w.style_look, &w.look).into_iter().filter(|(k, _)| k != "style"));
    Ok(l)
}

/// A workbook's theme as HTML pages see it.
pub fn xlsx_web_theme(x: &Xlsx) -> crate::web::style::Theme {
    let th = xlsx_theme(x);
    let mut colors = Vec::new();
    for k in ["accent1", "accent2", "accent3", "accent4", "accent5", "accent6", "dk1", "lt1", "dk2", "lt2", "hlink", "folHlink"] {
        if let Some(v) = th.colors.get(k) {
            colors.push((k.to_string(), v.to_uppercase()));
        }
    }
    for (alias, key) in [("tx1", "dk1"), ("bg1", "lt1"), ("tx2", "dk2"), ("bg2", "lt2")] {
        if let Some(v) = th.colors.get(key) {
            colors.push((alias.to_string(), v.to_uppercase()));
        }
    }
    crate::web::style::Theme { colors, major: th.major_latin.clone(), minor: th.minor_latin.clone(), size_pt: 11.0, ..Default::default() }
}

/// A Word document's theme as HTML pages see it, and its body text size (pt) and color.
pub fn docx_web_theme(d: &Docx) -> crate::web::style::Theme {
    let fonts = super::world::Fonts::empty();
    let conv = WordConv::new(d, &fonts);
    let th = &conv.theme;
    let mut colors = Vec::new();
    for k in ["accent1", "accent2", "accent3", "accent4", "accent5", "accent6", "dk1", "lt1", "dk2", "lt2", "hlink", "folHlink"] {
        if let Some(v) = th.colors.get(k) {
            colors.push((k.to_string(), v.to_uppercase()));
        }
    }
    for (alias, key) in [("tx1", "dk1"), ("bg1", "lt1"), ("tx2", "dk2"), ("bg2", "lt2")] {
        if let Some(v) = th.colors.get(key) {
            colors.push((alias.to_string(), v.to_uppercase()));
        }
    }
    let empty = Element::new("w:p", crate::xml::W);
    let (_, rp) = conv.para_props(&empty, None);
    let l = word_run_look(&rp, th);
    let size = l.iter().find(|(k, _)| k == "size").and_then(|(_, v)| v.trim_end_matches("pt").parse::<f32>().ok()).unwrap_or(11.0);
    let color = l.iter().find(|(k, _)| k == "color").map(|(_, v)| v.clone()).unwrap_or_default();
    let font = l.iter().find(|(k, _)| k == "font").map(|(_, v)| v.clone()).unwrap_or_default();
    crate::web::style::Theme {
        colors,
        major: th.major_latin.clone(),
        minor: if font.is_empty() { th.minor_latin.clone() } else { font },
        major_ea: th.font("majorEastAsia", Some("ko-KR")).unwrap_or_default(),
        minor_ea: th.font("minorEastAsia", Some("ko-KR")).unwrap_or_default(),
        size_pt: size,
        text_color: if color.is_empty() { String::new() } else if color.starts_with('#') { color } else { color },
    }
}

fn word_summary(d: &Docx, file: &str) -> (String, Value) {
    let fonts = super::world::Fonts::empty();
    let conv = WordConv::new(d, &fonts);
    let mut out = String::new();
    let paras = word_paras(d, &conv);
    let body_n = paras.iter().filter(|p| p.addr.starts_with('p')).count();
    out.push_str(&format!("{file}: {}, {body_n} paragraph{} in the body\n", d.kind, if body_n == 1 { "" } else { "s" }));
    // Page setup: the last section's.
    let body = d.story_el(0);
    let page = body.child(crate::xml::W, "sectPr").map(|sp| {
        let tw = |e: Option<&Element>, a: &str| e.and_then(|e| e.own(a)).and_then(|v| v.parse::<f64>().ok()).map(|v| v / 20.0);
        let sz = sp.child(crate::xml::W, "pgSz");
        let mar = sp.child(crate::xml::W, "pgMar");
        let (w, h) = (tw(sz, "w").unwrap_or(612.0), tw(sz, "h").unwrap_or(792.0));
        let cm = |pt: f64| num(pt * 2.54 / 72.0);
        let name = [((595.3, 841.9), "A4"), ((612.0, 792.0), "Letter"), ((419.5, 595.3), "A5"), ((612.0, 1008.0), "Legal"), ((515.9, 728.5), "B5")]
            .iter()
            .find(|((a, b), _)| ((w - a).abs() < 2.0 && (h - b).abs() < 2.0) || ((h - a).abs() < 2.0 && (w - b).abs() < 2.0))
            .map(|(_, n)| *n)
            .unwrap_or("custom");
        format!(
            "page: {name} {} {} x {} cm, margins {} / {} / {} / {} cm (top, right, bottom, left)",
            if w > h { "landscape" } else { "portrait" },
            cm(w),
            cm(h),
            cm(tw(mar, "top").unwrap_or(72.0)),
            cm(tw(mar, "right").unwrap_or(72.0)),
            cm(tw(mar, "bottom").unwrap_or(72.0)),
            cm(tw(mar, "left").unwrap_or(72.0))
        )
    });
    if let Some(p) = &page {
        out.push_str(&format!("{p}\n"));
    }
    let th = &conv.theme;
    out.push_str(&format!("theme fonts: headings {}, body {}{}\n", th.major_latin, th.minor_latin, th.font("minorEastAsia", Some("ko-KR")).map(|f| format!(" (East Asian: {f})")).unwrap_or_default()));
    // Paragraph styles, most used first, with what each looks like.
    let mut styles: Vec<(String, Look, Vec<String>)> = Vec::new();
    for p in paras.iter().filter(|p| !p.text.trim().is_empty()) {
        let name = p.style_look.iter().find(|(k, _)| k == "style").map(|(_, v)| v.clone()).unwrap_or_else(|| "(none)".into());
        match styles.iter_mut().find(|(n, _, _)| *n == name) {
            Some(g) => g.2.push(p.addr.clone()),
            None => styles.push((name, p.style_look.clone(), vec![p.addr.clone()])),
        }
    }
    styles.sort_by(|a, b| b.2.len().cmp(&a.2.len()));
    out.push_str("paragraph styles in use (what each looks like; where):\n");
    for (name, l, a) in &styles {
        let rest: Vec<String> = words(&l.iter().filter(|(k, _)| k != "style").cloned().collect::<Look>());
        out.push_str(&format!("  {:>3}x {:?}: {} — {}\n", a.len(), name, rest.join(" "), examples(a, 4)));
    }
    // Formatting on top of the styles: whole paragraphs, then runs.
    let mut direct: Vec<(String, Vec<String>)> = Vec::new();
    for p in paras.iter().filter(|p| !p.text.trim().is_empty()) {
        let dl = delta(&p.style_look, &p.look);
        if !dl.is_empty() {
            let k = words(&dl).join(" ");
            match direct.iter_mut().find(|(x, _)| *x == k) {
                Some(g) => g.1.push(p.addr.clone()),
                None => direct.push((k, vec![p.addr.clone()])),
            }
        }
        for (_, start, t, l) in p.runs.iter().filter(|(_, _, t, l)| *l != p.base && !t.trim().is_empty()) {
            let k = words(&delta(&p.base, l)).join(" ");
            let label = format!("{}[{}:{}] {:?}", p.addr, start, start + t.chars().count(), t.chars().take(24).collect::<String>());
            match direct.iter_mut().find(|(x, _)| *x == k) {
                Some(g) => g.1.push(label),
                None => direct.push((k, vec![label])),
            }
        }
    }
    direct.sort_by(|a, b| b.1.len().cmp(&a.1.len()));
    if !direct.is_empty() {
        out.push_str("formatting on top of the styles (most used first):\n");
        for (k, a) in direct.iter().take(14) {
            out.push_str(&format!("  {:>3}x {k} — {}\n", a.len(), examples(a, 3)));
        }
    }
    // Tables of the body.
    let (_, tables) = d.scan(0);
    let tlist: Vec<String> = tables
        .iter()
        .filter(|t| !t.nested)
        .map(|t| {
            let tel = at(d.story_el(0), &t.path);
            let style = tel.child(crate::xml::W, "tblPr").and_then(|x| x.child(crate::xml::W, "tblStyle")).and_then(|x| x.val()).map(|v| d.style_name(v));
            let cols = t.rows.iter().map(|r| r.cells.len()).max().unwrap_or(0);
            format!("t{} {}x{}{}", t.index, t.rows.len(), cols, style.map(|s| format!(" style {s:?}")).unwrap_or_default())
        })
        .collect();
    if !tlist.is_empty() {
        out.push_str(&format!("tables: {}\n", tlist.join(", ")));
    }
    let stories: Vec<String> = d.stories.iter().skip(1).filter(|s| s.id.starts_with("hdr") || s.id.starts_with("ftr")).map(|s| s.id.clone()).collect();
    if !stories.is_empty() {
        out.push_str(&format!("headers and footers: {}\n", stories.join(", ")));
    }
    out.push_str("(docu look FILE p3 shows a paragraph's look; insert FILE ADDR TEXT --like p3 and style FILE ADDR --like p3 reuse one)\n");
    let j = json!({
        "file": file, "format": d.kind, "page": page,
        "theme": {"headings": th.major_latin, "body": th.minor_latin},
        "styles": styles.iter().map(|(n, l, a)| json!({"style": n, "look": words(l), "count": a.len(), "where": a})).collect::<Vec<_>>(),
        "direct": direct.iter().map(|(k, a)| json!({"look": k, "count": a.len(), "where": a})).collect::<Vec<_>>(),
        "tables": tlist,
    });
    (out, j)
}

// ── Excel ───────────────────────────────────────────────────────────────────────────────────

use crate::xlsx::Xlsx;
use crate::xml::S;

pub(super) fn xlsx_theme(x: &Xlsx) -> Theme {
    Theme::load(&x.pkg, x.wb_rels.first_part("theme"))
}

fn sml_color_word(e: &Element, theme: &Theme) -> Option<String> {
    super::xlsx::sml_color(e, theme).map(|h| format!("#{h}"))
}

/// A cell format's look.
pub(super) fn cell_look(x: &Xlsx, s: u32, theme: &Theme) -> Look {
    let mut l = Look::new();
    let Some(st) = &x.styles else { return l };
    let list = |name: &str| -> Vec<&Element> { st.root.child(S, name).map(|e| e.elements().collect()).unwrap_or_default() };
    let xfs = list("cellXfs");
    let Some(xf) = xfs.get(s as usize) else { return l };
    let g = |a: &str| xf.own(a).and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
    if let Some(f) = list("fonts").get(g("fontId")) {
        let name = match f.child(S, "scheme").and_then(|n| n.own("val")) {
            Some("major") => theme.major_latin.clone(),
            Some("minor") => theme.minor_latin.clone(),
            _ => f.child(S, "name").and_then(|n| n.own("val")).unwrap_or("Calibri").to_string(),
        };
        push(&mut l, "font", name);
        push(&mut l, "size", pts(f.child(S, "sz").and_then(|n| n.own("val")).and_then(|v| v.parse().ok()).unwrap_or(11.0)));
        let flag = |k: &str| f.child(S, k).map(|e| e.own("val").map(|v| v != "0" && v != "false").unwrap_or(true)).unwrap_or(false);
        if flag("b") {
            push(&mut l, "bold", "");
        }
        if flag("i") {
            push(&mut l, "italic", "");
        }
        if let Some(u) = f.child(S, "u") {
            match u.own("val").unwrap_or("single") {
                "none" => {}
                "double" | "doubleAccounting" => push(&mut l, "underline", "double"),
                _ => push(&mut l, "underline", ""),
            }
        }
        if flag("strike") {
            push(&mut l, "strike", "");
        }
        match f.child(S, "vertAlign").and_then(|v| v.own("val")) {
            Some("superscript") => push(&mut l, "super", ""),
            Some("subscript") => push(&mut l, "sub", ""),
            _ => {}
        }
        if let Some(c) = f.child(S, "color").and_then(|c| sml_color_word(c, theme)).filter(|c| c != "#000000") {
            push(&mut l, "color", c);
        }
    }
    if let Some(pf) = list("fills").get(g("fillId")).and_then(|f| f.child(S, "patternFill")) {
        if pf.own("patternType").map(|t| t != "none").unwrap_or(false) {
            if let Some(c) = pf.child(S, "fgColor").and_then(|c| sml_color_word(c, theme)) {
                push(&mut l, "fill", c);
            }
        }
    }
    let nf = x.number_format(s);
    if nf != "General" {
        push(&mut l, "numfmt", nf);
    }
    if let Some(al) = xf.child(S, "alignment") {
        match al.own("horizontal") {
            Some("center") | Some("centerContinuous") => push(&mut l, "align", "center"),
            Some("right") => push(&mut l, "align", "right"),
            Some("left") => push(&mut l, "align", "left"),
            Some("justify") => push(&mut l, "align", "justify"),
            Some("distributed") => push(&mut l, "align", "distribute"),
            Some("fill") => push(&mut l, "align", "fill"),
            _ => {}
        }
        match al.own("vertical") {
            Some("center") => push(&mut l, "valign", "middle"),
            Some("top") => push(&mut l, "valign", "top"),
            _ => {}
        }
        if al.own("wrapText").map(|v| v == "1" || v == "true").unwrap_or(false) {
            push(&mut l, "wrap", "");
        }
        if let Some(i) = al.own("indent").filter(|i| *i != "0") {
            push(&mut l, "indentlevel", i);
        }
        if let Some(r) = al.own("textRotation").filter(|r| *r != "0") {
            push(&mut l, "rotate", r);
        }
    }
    if let Some(b) = list("borders").get(g("borderId")) {
        let edges: Vec<(&str, Option<String>)> = ["top", "bottom", "left", "right"]
            .iter()
            .map(|side| {
                let e = b.child(S, side).or_else(|| match *side {
                    "left" => b.child(S, "start"),
                    "right" => b.child(S, "end"),
                    _ => None,
                });
                (*side, e.and_then(|e| e.own("style").map(|st| format!("{st} {}", e.child(S, "color").and_then(|c| sml_color_word(c, theme)).unwrap_or("#000000".into())))))
            })
            .collect();
        if edges.iter().all(|(_, v)| v.is_some()) && edges.iter().all(|(_, v)| v == &edges[0].1) {
            push(&mut l, "border", edges[0].1.clone().unwrap());
        } else {
            for (side, v) in edges {
                if let Some(v) = v {
                    push(&mut l, &format!("border.{side}"), v);
                }
            }
        }
    }
    l
}

fn xlsx_outline(x: &Xlsx, addrs: &[String]) -> Result<Outline> {
    let theme = xlsx_theme(x);
    let mut o = x.outline(false, addrs)?;
    let mut styles: HashMap<String, u32> = HashMap::new();
    for si in 0..x.sheets.len() {
        for c in x.cells(si) {
            styles.insert(x.addr_of(si, c.row, c.col), c.style);
        }
    }
    for it in o.items.iter_mut() {
        if let Some(s) = styles.get(&it.addr) {
            it.look = words(&cell_look(x, *s, &theme));
        }
    }
    Ok(o)
}

fn xlsx_like(x: &Xlsx, addr: &str) -> Result<Look> {
    let theme = xlsx_theme(x);
    let (si, area) = x.resolve(addr)?;
    let (r, c) = (area.rows().0, area.cols().0);
    let s = x.cells(si).iter().find(|ci| ci.row == r && ci.col == c).map(|ci| ci.style).unwrap_or(0);
    Ok(cell_look(x, s, &theme))
}

fn xlsx_summary(x: &Xlsx, file: &str) -> (String, Value) {
    let theme = xlsx_theme(x);
    let mut out = String::new();
    out.push_str(&format!("{file}: {}, {} sheet{}\n", x.kind, x.sheets.len(), if x.sheets.len() == 1 { "" } else { "s" }));
    out.push_str(&format!("theme fonts: headings {}, body {}\n", theme.major_latin, theme.minor_latin));
    let mut groups: Vec<(Look, Vec<(usize, u32, u32)>)> = Vec::new();
    let mut sheets_json = Vec::new();
    for si in 0..x.sheets.len() {
        let cells = x.cells(si);
        let used: Vec<&crate::xlsx::CellInfo> = cells.iter().filter(|c| !matches!(c.raw, crate::xlsx::Raw::Value(crate::formula::Val::Empty))).collect();
        let range = if used.is_empty() {
            "empty".to_string()
        } else {
            let (r0, r1) = (used.iter().map(|c| c.row).min().unwrap(), used.iter().map(|c| c.row).max().unwrap());
            let (c0, c1) = (used.iter().map(|c| c.col).min().unwrap(), used.iter().map(|c| c.col).max().unwrap());
            format!("{}{}:{}{}, {} cells", crate::formula::col_name(c0), r0 + 1, crate::formula::col_name(c1), r1 + 1, used.len())
        };
        // Columns with their own widths.
        let mut widths: Vec<String> = Vec::new();
        if let Some(doc) = &x.sheets[si].doc {
            for cols in doc.root.children_named(S, "cols") {
                for col in cols.children_named(S, "col") {
                    let (Some(a), Some(b), Some(w)) = (col.own("min").and_then(|v| v.parse::<u32>().ok()), col.own("max").and_then(|v| v.parse::<u32>().ok()), col.own("width").and_then(|v| v.parse::<f64>().ok())) else { continue };
                    if b - a > 200 {
                        continue;
                    }
                    let name = if a == b { crate::formula::col_name(a - 1) } else { format!("{}:{}", crate::formula::col_name(a - 1), crate::formula::col_name(b - 1)) };
                    widths.push(format!("{name}={}", num(w)));
                }
            }
        }
        out.push_str(&format!("  {}{}: {range}{}\n", x.sheets[si].name, if x.sheets[si].hidden { " (hidden)" } else { "" }, if widths.is_empty() { String::new() } else { format!("; column widths {}", widths.join(" ")) }));
        sheets_json.push(json!({"sheet": x.sheets[si].name, "range": range, "widths": widths}));
        for c in used {
            let l = cell_look(x, c.style, &theme);
            match groups.iter_mut().find(|(g, _)| *g == l) {
                Some(g) => g.1.push((si, c.row, c.col)),
                None => groups.push((l, vec![(si, c.row, c.col)])),
            }
        }
    }
    groups.sort_by(|a, b| b.1.len().cmp(&a.1.len()));
    out.push_str("cell looks (most used first; where):\n");
    let mut gj = Vec::new();
    for (l, cells) in groups.iter().take(16) {
        // Per sheet: the area they fill when they fill it, else the first few.
        let mut wheres: Vec<String> = Vec::new();
        for si in 0..x.sheets.len() {
            let v: Vec<&(usize, u32, u32)> = cells.iter().filter(|c| c.0 == si).collect();
            if v.is_empty() {
                continue;
            }
            let (r0, r1) = (v.iter().map(|c| c.1).min().unwrap(), v.iter().map(|c| c.1).max().unwrap());
            let (c0, c1) = (v.iter().map(|c| c.2).min().unwrap(), v.iter().map(|c| c.2).max().unwrap());
            if ((r1 - r0 + 1) * (c1 - c0 + 1)) as usize == v.len() {
                wheres.push(if v.len() == 1 { x.addr_of(si, r0, c0) } else { format!("{}:{}{}", x.addr_of(si, r0, c0), crate::formula::col_name(c1), r1 + 1) });
            } else {
                wheres.extend(v.iter().take(3).map(|c| x.addr_of(si, c.1, c.2)));
                if v.len() > 3 {
                    wheres.push(format!("… (+{})", v.len() - 3));
                }
            }
        }
        out.push_str(&format!("  {:>4}x {} — {}\n", cells.len(), words(l).join(" "), wheres.join(", ")));
        gj.push(json!({"look": words(l), "count": cells.len(), "where": wheres}));
    }
    out.push_str("(docu look FILE 'Sheet1!A1:D5' shows cells' looks; style FILE RANGE --like CELL copies one's format)\n");
    (out, json!({"file": file, "format": x.kind, "sheets": sheets_json, "cell_looks": gj}))
}

// ── entry points ────────────────────────────────────────────────────────────────────────────

/// `docu look FILE`: the document's style at a glance. Text and JSON.
pub fn summary(d: &AnyDoc, file: &str) -> Result<(String, Value)> {
    match d {
        AnyDoc::Pptx(p) => Ok(pptx_summary(p, file)),
        AnyDoc::Docx(x) => Ok(word_summary(x, file)),
        AnyDoc::Xlsx(x) => Ok(xlsx_summary(x, file)),
        _ => Err(err(format!("docu look is for .pptx, .docx and .xlsx files (this is a {}: docu convert it to one, or docu read FILE --runs for its formatting)", d.kind()))),
    }
}

/// `docu look FILE ADDR...`: the outline of what the addresses name, each item with its look.
pub fn outline(d: &AnyDoc, addrs: &[String]) -> Result<Outline> {
    match d {
        AnyDoc::Pptx(p) => pptx_outline(p, addrs),
        AnyDoc::Docx(x) => word_outline(x, addrs),
        AnyDoc::Xlsx(x) => xlsx_outline(x, addrs),
        _ => Err(err(format!("docu look is for .pptx, .docx and .xlsx files (this is a {}: docu convert it to one, or docu read FILE --runs for its formatting)", d.kind()))),
    }
}

/// The look of one address as `style` properties (for `--like`).
pub fn like(d: &AnyDoc, addr: &str) -> Result<Look> {
    match d {
        AnyDoc::Pptx(p) => pptx_like(p, addr),
        AnyDoc::Docx(x) => word_like(x, addr),
        AnyDoc::Xlsx(x) => xlsx_like(x, addr),
        _ => Err(err(format!("--like works in .pptx, .docx and .xlsx files (this is a {})", d.kind()))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(v: &[(&str, &str)]) -> Look {
        v.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn words_quote_for_the_shell() {
        let w = words(&l(&[("font", "Malgun Gothic"), ("size", "38pt"), ("bold", ""), ("color", "#C00000"), ("numfmt", "#,##0.00"), ("numfmt", "yyyy\\-mm"), ("bullet", "it's")]));
        assert_eq!(w, ["font='Malgun Gothic'", "size=38pt", "bold", "color=#C00000", "numfmt=#,##0.00", "numfmt='yyyy\\-mm'", "bullet=\"it's\""]);
        // What Props takes: no quotes.
        assert_eq!(args(&l(&[("font", "Malgun Gothic"), ("bold", "")])), ["font=Malgun Gothic", "bold"]);
        assert!(crate::props::Props::parse(&args(&l(&[("font", "Malgun Gothic"), ("color", "accent1"), ("line", "1.05")]))).is_ok());
    }

    #[test]
    fn delta_says_what_differs() {
        let base = l(&[("font", "Calibri"), ("size", "18pt"), ("bold", ""), ("color", "tx1")]);
        let run = l(&[("font", "Calibri"), ("size", "18pt"), ("color", "accent1")]);
        assert_eq!(delta(&base, &run), l(&[("color", "accent1"), ("bold", "false")]));
        assert!(delta(&base, &base).is_empty());
    }

    #[test]
    fn numbers() {
        assert_eq!(num(38.0), "38");
        assert_eq!(num(10.5), "10.5");
        assert_eq!(num(1.049999), "1.05");
        assert_eq!(pts(-0.0), "0pt");
    }

    #[test]
    fn theme_colors_parse() {
        use crate::props::Color;
        assert_eq!(Color::parse("accent1").unwrap(), Color::Scheme("accent1".into()));
        assert_eq!(Color::parse("Text2").unwrap(), Color::Scheme("tx2".into()));
        assert_eq!(Color::parse("#0e8fa3").unwrap(), Color::Rgb("0E8FA3".into()));
        let mut p = crate::props::Props::parse(&["color=accent2".to_string(), "fill=bg1".to_string()]).unwrap();
        assert!(p.has_theme_colors());
        p.resolve_theme(&|n| Some(if n == "accent2" { "ED7D31".into() } else { "FFFFFF".into() })).unwrap();
        assert_eq!(p.color, Some(Color::Rgb("ED7D31".into())));
        assert_eq!(p.fill, Some(Color::Rgb("FFFFFF".into())));
    }
}

//! A page's tables as cells of a sheet, from a cell on: values (numbers, dates and `=formulas`
//! as typed), formats as the page gives them (fonts, colors, fills, borders, alignment,
//! `data-numfmt`), merged cells from colspan and rowspan, column widths from the layout.

use super::layout::{BoxKind, Item, Layout};
use super::style::{Border, Color};
use super::Page;
use crate::props::Props;
use crate::xlsx::Xlsx;
use crate::{err, Result};

pub fn insert(x: &mut Xlsx, addr: &str, page: &Page) -> Result<Vec<String>> {
    let (si, area) = x.resolve(addr)?;
    let (mut r0, c0) = (area.rows().0, area.cols().0);
    let lay = &page.layout;
    let tables: Vec<usize> = lay.walk().into_iter().filter(|&b| matches!(lay.boxes[b].kind, BoxKind::Table { .. })).collect();
    if tables.is_empty() {
        return Err(err("the page has no <table>"));
    }
    let sheet = x.sheet_names().get(si).cloned().unwrap_or_default();
    let q = |s: &str| if s.chars().all(|c| c.is_alphanumeric() || c == '_') { s.to_string() } else { format!("'{}'", s.replace('\'', "''")) };
    let mut out = Vec::new();
    for t in tables {
        let BoxKind::Table { cols, .. } = lay.boxes[t].kind else { continue };
        let cells: Vec<usize> = lay.boxes[t].children.iter().copied().filter(|&c| lay.boxes[c].cell.is_some()).collect();
        let nrows = cells.iter().map(|&c| lay.boxes[c].cell.as_ref().map(|x| x.row + x.rowspan).unwrap_or(0)).max().unwrap_or(0);
        let mut widths = vec![0.0f32; cols];
        for &c in &cells {
            let cell = lay.boxes[c].cell.clone().unwrap();
            let (r, k) = (r0 + cell.row as u32, c0 + cell.col as u32);
            let text = cell_text(lay, c);
            x.set_cell(si, r, k, &text)?;
            let words = cell_words(page, lay, c, cell.header);
            let cell_addr = format!("{}!{}", q(&sheet), crate::formula::cell_name(r, k));
            if cell.colspan > 1 || cell.rowspan > 1 {
                let end = crate::formula::cell_name(r + cell.rowspan as u32 - 1, k + cell.colspan as u32 - 1);
                x.style(&format!("{cell_addr}:{end}"), &Props::parse(&["merge".to_string()])?, None)?;
            }
            if !words.is_empty() {
                let mut p = Props::parse(&words)?;
                p.resolve_theme(&|n| page.theme.color(n).map(|s| s.to_string()))?;
                x.style(&cell_addr, &p, None)?;
            }
            if cell.colspan == 1 && cell.col < cols {
                widths[cell.col] = widths[cell.col].max(lay.boxes[c].rect.w);
            }
        }
        // Column widths (characters of the default font, about 7 px each).
        for (k, w) in widths.iter().enumerate() {
            if *w > 0.0 {
                let col = crate::formula::cell_name(0, c0 + k as u32);
                let letters: String = col.chars().filter(|c| c.is_ascii_alphabetic()).collect();
                // No narrower than Excel's default column unless the page says so.
                let explicit = cells.iter().any(|&c| lay.boxes[c].cell.as_ref().map(|x| x.col == k && x.colspan == 1).unwrap_or(false) && !lay.boxes[c].style.width.is_auto());
                let chars = ((w - 5.0) / 7.0).max(if explicit { 1.0 } else { 8.43 });
                x.style(&format!("{}!{letters}:{letters}", q(&sheet)), &Props::parse(&[format!("colwidth={}", crate::render::look::num(chars as f64))])?, None)?;
            }
        }
        let end = crate::formula::cell_name(r0 + nrows.max(1) as u32 - 1, c0 + cols.max(1) as u32 - 1);
        out.push(format!("{}!{}:{end}", q(&sheet), crate::formula::cell_name(r0, c0)));
        r0 += nrows as u32 + 1;
    }
    Ok(out)
}

/// A cell's text: its paragraphs, a line each.
fn cell_text(lay: &Layout, c: usize) -> String {
    let mut lines = Vec::new();
    for b in lay.walk_from(c) {
        if let BoxKind::Text(inl) = &lay.boxes[b].kind {
            let t: String = inl
                .items
                .iter()
                .map(|i| match i {
                    Item::Text { text, .. } => text.clone(),
                    Item::Br { .. } => "\n".into(),
                })
                .collect();
            lines.push(t);
        }
    }
    lines.join("\n")
}

fn hex(c: &Color) -> String {
    match &c.scheme {
        Some(s) if c.mods.is_empty() => s.clone(),
        _ => format!("#{}", c.hex()),
    }
}

fn border_word(b: &Border, fallback: &Color) -> String {
    let style = match (b.style.as_str(), b.width) {
        ("double", _) => "double",
        ("dashed", _) => "dashed",
        ("dotted", _) => "dotted",
        (_, w) if w >= 2.5 => "thick",
        (_, w) if w >= 1.5 => "medium",
        _ => "single",
    };
    format!("{style} {}", hex(b.color.as_ref().unwrap_or(fallback)))
}

/// The cell's format as `docu style` words: what the page set, and a header cell's bold.
fn cell_words(page: &Page, lay: &Layout, c: usize, header: bool) -> Vec<String> {
    let bx = &lay.boxes[c];
    let s = &bx.style;
    let el = bx.el;
    let author: Vec<String> = {
        let mut v = Vec::new();
        let mut cur = el;
        let mut first = true;
        while let Some(e) = cur {
            for n in page.styles.author.get(e).cloned().unwrap_or_default() {
                let inherited = matches!(n.as_str(), "color" | "font" | "font-size" | "font-family" | "font-weight" | "font-style" | "text-align");
                if (first || inherited) && !v.contains(&n) {
                    v.push(n);
                }
            }
            first = false;
            cur = page.dom.nodes[e].parent.filter(|&p| page.dom.is_element(p));
        }
        v
    };
    let has = |k: &str| author.iter().any(|a| a == k || (k.starts_with("font-") && a == "font") || (k == "background-color" && a == "background") || (k.starts_with("border") && a.starts_with("border")));
    // The text's own style (a span's) where the cell's text has one.
    let ts = bx.children.iter().find_map(|&k| match &lay.boxes[k].kind {
        BoxKind::Text(inl) => inl.items.iter().find_map(|i| match i {
            Item::Text { style, .. } => Some(style.clone()),
            _ => None,
        }),
        _ => None,
    });
    let t = ts.as_deref().unwrap_or(s);
    let mut w = Vec::new();
    if (has("font-weight") || header) && t.bold() {
        w.push("bold".to_string());
    }
    if has("font-style") && t.italic {
        w.push("italic".into());
    }
    if has("font-size") {
        w.push(format!("size={}pt", crate::render::look::num((t.font_size * 0.75) as f64)));
    }
    if has("font-family") {
        let fc = super::layout::font_choice(t, &page.theme);
        if fc.theme.is_none() {
            w.push(format!("font={}", fc.latin));
        }
    }
    if has("color") {
        w.push(format!("color={}", hex(&t.color)));
    }
    if t.text_decoration.iter().any(|d| d == "underline") {
        w.push("underline".into());
    }
    if t.text_decoration.iter().any(|d| d == "line-through") {
        w.push("strike".into());
    }
    if has("background-color") && s.background_color.visible() {
        w.push(format!("fill={}", hex(&s.background_color)));
    } else if let Some(tr) = bx.cell.as_ref().and_then(|x| x.tr) {
        if let Some(rs) = page.styles.of[tr].as_ref().filter(|rs| rs.background_color.visible()) {
            w.push(format!("fill={}", hex(&rs.background_color)));
        }
    }
    if has("text-align") || header {
        match s.text_align.as_str() {
            "center" => w.push("align=center".into()),
            "right" | "end" => w.push("align=right".into()),
            "justify" => w.push("align=justify".into()),
            "left" if has("text-align") => w.push("align=left".into()),
            _ => {}
        }
    }
    if has("vertical-align") {
        match s.vertical_align.as_str() {
            "middle" => w.push("valign=middle".into()),
            "top" => w.push("valign=top".into()),
            "bottom" => w.push("valign=bottom".into()),
            _ => {}
        }
    }
    if has("white-space") && s.white_space == "normal" || cell_text(lay, c).contains('\n') {
        w.push("wrap".into());
    }
    if has("border") {
        let bs = &s.border;
        if bs.iter().all(|b| b.visible() && b == &bs[0]) {
            w.push(format!("border={}", border_word(&bs[0], &s.color)));
        } else {
            for (k, side) in [(0, "top"), (1, "right"), (2, "bottom"), (3, "left")] {
                if bs[k].visible() {
                    w.push(format!("border.{side}={}", border_word(&bs[k], &s.color)));
                }
            }
        }
    }
    if let Some(nf) = el.and_then(|e| page.dom.attr(e, "data-numfmt")) {
        w.push(format!("numfmt={nf}"));
    }
    w
}

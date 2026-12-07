//! Pages as one HTML file to look at (`docu render FILE -o OUT.html`): each page drawn as inline
//! SVG, as in the PDF, with its text over it — transparent, so the page looks as laid out (with
//! docu's fonts, whatever the reader has) and its words are still selected, copied and searched.
//! Nothing outside the file is used, and no script (the page forbids them, so nothing a document
//! carries can run). Printed, each page is a sheet of its own size.

use std::collections::{HashMap, HashSet};
use typst::layout::{Frame, FrameItem, Transform};
use typst::model::Destination;

/// A piece of text where it is drawn: the matrix from its own coordinates (its baseline starts at
/// 0, 0) to the page's, in the page's units.
pub struct Run {
    pub m: [f64; 6],
    pub size: f64,
    pub width: f64,
    pub text: String,
}

pub struct Page {
    pub number: usize,
    /// In points.
    pub width: f64,
    pub height: f64,
    /// The page as an `<svg>` element.
    pub svg: String,
    pub runs: Vec<Run>,
    /// Links: matrix, width, height, address.
    pub links: Vec<([f64; 6], f64, f64, String)>,
}

/// A page Typst laid out.
pub fn page(p: &typst_layout::Page, number: usize) -> Page {
    let size = p.frame.size();
    let mut out = Page {
        number,
        width: size.x.to_pt(),
        height: size.y.to_pt(),
        svg: typst_svg::svg(p, &typst_svg::SvgOptions { render_bleed: false, pretty: false }),
        runs: Vec::new(),
        links: Vec::new(),
    };
    collect(&p.frame, Transform::identity(), &mut out);
    out
}

fn collect(frame: &Frame, ts: Transform, out: &mut Page) {
    for (pos, item) in frame.items() {
        let ts = ts.pre_concat(Transform::translate(pos.x, pos.y));
        let m = [ts.sx.get(), ts.ky.get(), ts.kx.get(), ts.sy.get(), ts.tx.to_pt(), ts.ty.to_pt()];
        match item {
            FrameItem::Group(g) => collect(&g.frame, ts.pre_concat(g.transform), out),
            FrameItem::Text(t) => out.runs.push(Run { m, size: t.size.to_pt(), width: t.width().to_pt(), text: t.text.to_string() }),
            FrameItem::Link(Destination::Url(u), size) => out.links.push((m, size.x.to_pt(), size.y.to_pt(), u.as_str().to_string())),
            _ => {}
        }
    }
}

fn num(v: f64) -> String {
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

fn matrix(m: &[f64; 6]) -> String {
    if m[0] == 1.0 && m[1] == 0.0 && m[2] == 0.0 && m[3] == 1.0 {
        format!("translate({} {})", num(m[4]), num(m[5]))
    } else {
        format!("matrix({:.5} {:.5} {:.5} {:.5} {} {})", m[0], m[1], m[2], m[3], num(m[4]), num(m[5]))
    }
}

/// Text as markup; characters that are nothing to select left out.
fn clean(s: &str) -> String {
    s.chars().filter(|c| !matches!(c, '\u{200B}' | '\u{FEFF}' | '\u{FFFC}') && (!c.is_control() || *c == '\t')).map(|c| if c == '\u{A0}' { ' ' } else { c }).collect()
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The text of a page over it: runs that follow one another on a line are one `<text>`, so a
/// search finds words whose letters look different and a copy has its lines.
fn text_layer(runs: &[Run]) -> String {
    // A line: its matrix, and its runs' places along it.
    let mut lines: Vec<([f64; 6], Vec<(f64, &Run, String)>)> = Vec::new();
    for r in runs {
        let mut t = clean(&r.text);
        if t.trim().is_empty() && !lines.last().map(|(_, l)| !l.is_empty()).unwrap_or(false) {
            continue;
        }
        if let Some((m, line)) = lines.last_mut() {
            let det = m[0] * m[3] - m[1] * m[2];
            let same = (0..4).all(|i| (m[i] - r.m[i]).abs() < 1e-4) && det.abs() > 1e-9;
            if same {
                let (dx, dy) = (r.m[4] - m[4], r.m[5] - m[5]);
                let x = (m[3] * dx - m[2] * dy) / det;
                let y = (m[0] * dy - m[1] * dx) / det;
                let (lx, last, lt) = line.last().unwrap();
                let gap = x - (lx + last.width);
                let em = last.size.max(r.size);
                // Raised and lowered text (footnote marks) stays on its line.
                if y.abs() < em * 0.5 && gap > -0.5 * em && gap < 2.0 * em {
                    if gap > 0.15 * em && !lt.ends_with(char::is_whitespace) && !t.starts_with(char::is_whitespace) {
                        t.insert(0, ' ');
                    }
                    line.push((x, r, t));
                    continue;
                }
            }
        }
        if !t.trim().is_empty() {
            lines.push((r.m, vec![(0.0, r, t)]));
        }
    }
    let mut out = String::new();
    for (m, line) in &lines {
        let fit = |w: f64| if w > 0.0 { format!(" textLength=\"{}\" lengthAdjust=\"spacingAndGlyphs\"", num(w)) } else { String::new() };
        let (_, first, t) = &line[0];
        if line.len() == 1 {
            out.push_str(&format!("<text transform=\"{}\" font-size=\"{}\"{}>{}</text>", matrix(m), num(first.size), fit(first.width), esc(t)));
            continue;
        }
        out.push_str(&format!("<text transform=\"{}\">", matrix(m)));
        for (x, r, t) in line {
            out.push_str(&format!("<tspan x=\"{}\" font-size=\"{}\"{}>{}</tspan>", num(*x), num(r.size), fit(r.width), esc(t)));
        }
        out.push_str("</text>");
    }
    out
}

/// Addresses a link may have: never a script's.
fn safe(url: &str) -> bool {
    let u = url.trim().to_ascii_lowercase();
    ["http://", "https://", "mailto:", "tel:", "ftp://", "#"].iter().any(|p| u.starts_with(p))
}

/// Leaves out of a page's SVG what an earlier page of the file has defined — letters' outlines,
/// clips, gradients (Typst names them after what they are, so the name is enough) — and pictures,
/// drawn again from there; its links too, which go over the text.
fn share(svg: &str, defined: &mut HashSet<String>, pictures: &mut HashMap<String, usize>) -> String {
    const DEFINITIONS: &[&str] = &["symbol", "clipPath", "linearGradient", "radialGradient", "pattern"];
    const PICTURE: &str = "<image ";
    let mut out = String::with_capacity(svg.len());
    let mut rest = svg;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let open = rest.find('>').map(|e| e + 1).unwrap_or(rest.len());
        let tag = &rest[..open];
        let name = tag[1..].split([' ', '>', '/']).next().unwrap_or("");
        if DEFINITIONS.contains(&name) {
            let id = tag.split(" id=\"").nth(1).and_then(|v| v.split('"').next()).unwrap_or("").to_string();
            let close = format!("</{name}>");
            let end = if tag.ends_with("/>") { Some(open) } else { rest.find(&close).map(|e| e + close.len()) };
            if let Some(end) = end.filter(|_| !id.is_empty() && !defined.insert(id)) {
                rest = &rest[end..];
                continue;
            }
        } else if name == "a" {
            if let Some(end) = rest.find("</a>") {
                rest = &rest[end + "</a>".len()..];
                continue;
            }
        } else if tag.starts_with(PICTURE) && tag.ends_with("/>") && tag.len() > 2000 {
            match pictures.get(tag) {
                Some(k) => out.push_str(&format!("<use href=\"#picture{k}\"/>")),
                None => {
                    let k = pictures.len() + 1;
                    out.push_str(&format!("<image id=\"picture{k}\" {}", &tag[PICTURE.len()..]));
                    pictures.insert(tag.to_string(), k);
                }
            }
            rest = &rest[open..];
            continue;
        }
        out.push('<');
        rest = &rest[1..];
    }
    out.push_str(rest);
    out
}

/// The HTML file of `pages`, called `title`.
pub fn file(title: &str, pages: Vec<Page>) -> String {
    let mut sizes: Vec<(String, String)> = Vec::new();
    let mut defined = HashSet::new();
    let mut pictures = HashMap::new();
    let mut body = String::new();
    for p in &pages {
        let size = (num(p.width), num(p.height));
        let k = sizes.iter().position(|s| *s == size).unwrap_or_else(|| {
            sizes.push(size.clone());
            sizes.len() - 1
        });
        let svg = share(p.svg.trim_start(), &mut defined, &mut pictures);
        let mut over = format!("<g class=\"text\">{}</g>", text_layer(&p.runs));
        for (m, w, h, url) in p.links.iter().filter(|l| safe(&l.3)) {
            over.push_str(&format!("<a href=\"{}\"><rect transform=\"{}\" width=\"{}\" height=\"{}\" fill=\"transparent\"/></a>", esc(url), matrix(m), num(*w), num(*h)));
        }
        // The drawing is for the eye; what is read (aloud too) is the text over it.
        let start = svg.find('>').map(|i| i + 1).unwrap_or(0);
        let end = svg.rfind("</svg>").unwrap_or(svg.len());
        body.push_str(&format!("<section class=\"page size{k}\" id=\"p{}\" aria-label=\"Page {}\">\n{}<g aria-hidden=\"true\">{}</g>{over}</svg>\n</section>\n", p.number, p.number, &svg[..start], &svg[start..end]));
    }
    let mut css = String::from(
        "html { background: #e6e7e9; }\n\
         body { margin: 0; padding: 16px; }\n\
         .page { margin: 0 auto 16px; max-width: 100%; background: #fff; box-shadow: 0 1px 4px rgba(0, 0, 0, .3); }\n\
         .page svg { display: block; }\n\
         .page > svg { width: 100%; height: auto; }\n\
         .page text { -webkit-user-select: none; user-select: none; }\n\
         .text text { fill: transparent; font-family: sans-serif; white-space: pre; -webkit-user-select: text; user-select: text; }\n\
         .text ::selection { fill: transparent; background: rgba(40, 110, 230, .35); }\n\
         @media print {\n\
         \x20 html { background: none; }\n\
         \x20 body { padding: 0; }\n\
         \x20 .page { margin: 0; max-width: none; box-shadow: none; break-after: page; break-inside: avoid; -webkit-print-color-adjust: exact; print-color-adjust: exact; }\n\
         \x20 .page:last-child { break-after: auto; }\n\
         }\n",
    );
    for (k, (w, h)) in sizes.iter().enumerate() {
        css.push_str(&format!(".size{k} {{ width: {w}pt; page: size{k}; }}\n@page size{k} {{ size: {w}pt {h}pt; margin: 0; }}\n"));
    }
    format!(
        "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src data:; style-src 'unsafe-inline'\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>{}</title>\n<style>\n{css}</style>\n</head>\n<body>\n{body}</body>\n</html>\n",
        esc(title)
    )
}

//! Rendering Hangul documents with rhwp's own layout (Hangul's line and page breaking, its font
//! metrics): each page as SVG; PNG drawn from it by resvg with docu's fonts; PDF by rhwp (svg2pdf,
//! text kept as text); HTML as the SVG pages in one file.

use super::Options;
use crate::hwp::Hwp;
use crate::{err, Result};
use std::sync::Arc;

/// The fonts for drawing pages: docu's folders, with Nanum for the generic families Hangul's font
/// lists end in (its family names are NanumMyeongjo and NanumGothic, without a space).
fn fontdb() -> Arc<resvg::usvg::fontdb::Database> {
    let mut db = resvg::usvg::fontdb::Database::new();
    for d in super::world::font_dirs() {
        if d.is_dir() {
            db.load_fonts_dir(&d);
        }
    }
    db.set_serif_family("NanumMyeongjo");
    db.set_sans_serif_family("NanumGothic");
    db.set_monospace_family("DejaVu Sans Mono");
    Arc::new(db)
}

pub fn render(d: &Hwp, out: &str, ext: &str, opts: &Options, page_path: impl Fn(&str, usize, bool, usize) -> String) -> Result<(Vec<String>, Vec<String>)> {
    let core = d.core();
    let n = core.page_count() as usize;
    let wanted = |i: usize| match &opts.pages {
        None => true,
        Some(r) => r.iter().any(|(a, b)| i + 1 >= *a && i + 1 <= *b),
    };
    let pages: Vec<usize> = (0..n).filter(|i| wanted(*i)).collect();
    if pages.is_empty() {
        return Err(err(format!("no such pages (the document has {n})")));
    }
    let mut written = Vec::new();
    let warnings = Vec::new();
    match ext {
        "pdf" => {
            let options = rhwp::renderer::pdf::PdfExportOptions {
                fallback_serif: "NanumMyeongjo".into(),
                fallback_sans: "NanumGothic".into(),
                fallback_mono: "DejaVu Sans Mono".into(),
                font_paths: super::world::font_dirs().into_iter().filter(|p| p.is_dir()).collect(),
                ..Default::default()
            };
            let nums: Vec<u32> = pages.iter().map(|&p| p as u32).collect();
            let pdf = core.render_pages_pdf_native_with_options(&nums, &options).map_err(|e| err(format!("PDF export failed: {e}")))?;
            std::fs::write(out, pdf).map_err(|e| err(format!("{out}: {e}")))?;
            written.push(out.to_string());
        }
        "svg" | "png" => {
            let db = if ext == "png" { Some(fontdb()) } else { None };
            for &i in &pages {
                let path = page_path(out, i + 1, pages.len() > 1 || out.contains("{p}"), n);
                let svg = core.render_page_svg_native(i as u32).map_err(|e| err(format!("page {}: {e}", i + 1)))?;
                if ext == "svg" {
                    std::fs::write(&path, svg).map_err(|e| err(format!("{path}: {e}")))?;
                } else {
                    let png = rasterize(&svg, db.clone().unwrap(), opts.ppi)?;
                    std::fs::write(&path, png).map_err(|e| err(format!("{path}: {e}")))?;
                }
                written.push(path);
            }
        }
        "html" | "htm" => {
            let mut drawn = Vec::new();
            for &i in &pages {
                let svg = core.render_page_svg_native(i as u32).map_err(|e| err(format!("page {}: {e}", i + 1)))?;
                drawn.push(html_page(core, i, &svg));
            }
            std::fs::write(out, super::page_html::file(&opts.title, drawn)).map_err(|e| err(format!("{out}: {e}")))?;
            written.push(out.to_string());
        }
        "typ" => return Err(err("a Hangul document is laid out by rhwp, not Typst: render it to .pdf, .png, .svg or .html")),
        _ => return Err(err(format!("render writes .pdf, .png, .svg or .html, not {out:?}"))),
    }
    Ok((written, warnings))
}

/// A page for an HTML file. rhwp draws text a letter at a time; the text to select and search is
/// its layout's runs.
fn html_page(core: &rhwp::document_core::DocumentCore, i: usize, svg: &str) -> super::page_html::Page {
    let attr = |name: &str| -> f64 {
        let head = &svg[..svg.find('>').unwrap_or(0)];
        head.split(&format!(" {name}=\"")).nth(1).and_then(|v| v.split('"').next()).and_then(|v| v.parse().ok()).unwrap_or(0.0)
    };
    let mut runs = Vec::new();
    let layout = core.get_page_text_layout_native(i as u32).ok().and_then(|j| serde_json::from_str::<serde_json::Value>(&j).ok());
    for r in layout.as_ref().and_then(|l| l["runs"].as_array()).into_iter().flatten() {
        let n = |k: &str| r[k].as_f64().unwrap_or(0.0);
        let text = r["displayText"].as_str().or(r["text"].as_str()).unwrap_or("");
        let size = if n("fontSize") > 0.0 { n("fontSize") } else { n("h") };
        // In reading order along the line (rhwp draws a line's parts by their looks).
        let (x, base) = (n("x"), n("y") + n("h") * 0.85);
        let mut at = runs.len();
        while at > 0 {
            let before: &super::page_html::Run = &runs[at - 1];
            if (before.m[5] - base).abs() > 1.0 || before.m[4] <= x {
                break;
            }
            at -= 1;
        }
        runs.insert(at, super::page_html::Run { m: [1.0, 0.0, 0.0, 1.0, x, base], size, width: n("w"), text: text.to_string() });
    }
    super::page_html::Page { number: i + 1, width: attr("width") * 0.75, height: attr("height") * 0.75, svg: own_ids(svg, i + 1), runs, links: Vec::new() }
}

/// A page's ids made its own (`p2-body-clip-5`): every page counts its own from the start, and
/// they share one file.
fn own_ids(svg: &str, page: usize) -> String {
    let mut out = svg.to_string();
    for start in [" id=\"", "url(#", "href=\"#"] {
        out = out.replace(start, &format!("{start}p{page}-"));
    }
    out
}

/// An SVG page (CSS pixels, 96 to the inch) as PNG at `ppi`, on white.
fn rasterize(svg: &str, db: Arc<resvg::usvg::fontdb::Database>, ppi: f64) -> Result<Vec<u8>> {
    use resvg::{tiny_skia, usvg};
    let opt = usvg::Options { fontdb: db, ..Default::default() };
    let tree = usvg::Tree::from_str(svg, &opt).map_err(|e| err(format!("SVG: {e}")))?;
    let scale = (ppi / 96.0) as f32;
    let size = tree.size();
    let w = (size.width() * scale).ceil().max(1.0) as u32;
    let h = (size.height() * scale).ceil().max(1.0) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(w, h).ok_or_else(|| err("page too large to draw"))?;
    pixmap.fill(tiny_skia::Color::WHITE);
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    pixmap.encode_png().map_err(|e| err(format!("PNG encoding failed: {e}")))
}

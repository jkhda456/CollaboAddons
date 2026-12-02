//! Rendering Hangul documents with rhwp's own layout (Hangul's line and page breaking, its font
//! metrics): each page as SVG; PNG drawn from it by resvg with docu's fonts; PDF by rhwp (svg2pdf,
//! text kept as text).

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
        "typ" => return Err(err("a Hangul document is laid out by rhwp, not Typst: render it to .pdf, .png or .svg")),
        _ => return Err(err(format!("render writes .pdf, .png or .svg, not {out:?}"))),
    }
    Ok((written, warnings))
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

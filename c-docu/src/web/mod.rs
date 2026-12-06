//! HTML and CSS in and out of documents: a page laid out as a browser would (`docu insert --html`)
//! becomes shapes on a slide, paragraphs and tables in a Word document or cells of a sheet; and
//! slides, shapes and documents come out as HTML with their CSS (`docu html`), for an agent to read
//! as a layout and write the next one in the same style.

pub mod css;
pub mod html;
pub mod layout;
pub mod measure;
pub mod style;
pub mod to_docx;
pub mod to_pptx;
pub mod to_xlsx;

use crate::render::world::Fonts;
use css::{Media, Sheet};
use std::path::{Path, PathBuf};

/// A page read, styled and laid out.
pub struct Page {
    pub dom: html::Dom,
    pub styles: style::Styles,
    pub layout: layout::Layout,
    pub theme: style::Theme,
    pub base: PathBuf,
    pub warnings: Vec<String>,
}

/// What a page is laid out against.
pub struct Setup<'a> {
    pub theme: style::Theme,
    /// The root font size (pt): the document's body text.
    pub root_pt: f32,
    pub width: f32,
    pub height: f32,
    /// Extra CSS docu adds under the page's (as the theme sheet).
    pub extra_css: String,
    pub fonts: &'a Fonts,
    /// A picture's natural size in px, by its `src`.
    pub images: &'a dyn Fn(&str) -> Option<(f32, f32)>,
}

/// The page's own style sheets: `<style>` elements and `<link rel=stylesheet>` files.
fn page_sheets(dom: &html::Dom, base: &Path, media: Media, warnings: &mut Vec<String>) -> Vec<Sheet> {
    let mut out = Vec::new();
    let mut stack = vec![0usize];
    let mut order = Vec::new();
    while let Some(i) = stack.pop() {
        order.push(i);
        for &c in dom.nodes[i].children.iter().rev() {
            stack.push(c);
        }
    }
    for i in order {
        match dom.tag(i) {
            Some("style") => {
                let m = dom.attr(i, "media").unwrap_or("all").to_ascii_lowercase();
                if m.contains("print") && !m.contains("screen") && !m.contains("all") {
                    continue;
                }
                out.push(css::parse_sheet(&dom.text_content(i), media));
            }
            Some("link") => {
                let rel = dom.attr(i, "rel").unwrap_or("").to_ascii_lowercase();
                if !rel.split_whitespace().any(|r| r == "stylesheet") {
                    continue;
                }
                let href = dom.attr(i, "href").unwrap_or("");
                if href.contains("://") {
                    warnings.push(format!("style sheet not read (only local files): {href}"));
                    continue;
                }
                let p = base.join(href);
                match std::fs::read_to_string(&p) {
                    Ok(s) => out.push(css::parse_sheet(&s, media)),
                    Err(e) => warnings.push(format!("style sheet {}: {e}", p.display())),
                }
            }
            _ => {}
        }
    }
    out
}

pub fn prepare(src: &str, base: &Path, setup: &Setup) -> Page {
    prepare_dom(html::parse(src), base, setup)
}

pub fn prepare_dom(dom: html::Dom, base: &Path, setup: &Setup) -> Page {
    let media = Media { width: setup.width as f64, height: setup.height as f64 };
    let mut warnings = Vec::new();
    let ua = css::parse_sheet(style::UA, media);
    let docu = css::parse_sheet(&format!("{}{}", setup.theme.sheet(setup.root_pt), setup.extra_css), media);
    let sheets = page_sheets(&dom, base, media, &mut warnings);
    let styles = style::compute(&dom, &ua, &docu, &sheets, &setup.theme, media);
    let m = measure::Measurer::new(setup.fonts);
    let lay = layout::layout(&dom, &styles, &m, &setup.theme, setup.images, setup.width, setup.height);
    let mut w: Vec<String> = Vec::new();
    for x in warnings.into_iter().chain(styles.warnings.iter().cloned()).chain(lay.warnings.iter().cloned()) {
        if !w.contains(&x) {
            w.push(x);
        }
    }
    Page { dom, styles, layout: lay, theme: setup.theme.clone(), base: base.to_path_buf(), warnings: w }
}

/// HTML from an argument: a file, `-` (standard input) or the markup itself.
pub fn read_source(arg: &str) -> crate::Result<(String, PathBuf)> {
    if arg == "-" {
        let mut s = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut s).map_err(|e| crate::err(format!("standard input: {e}")))?;
        return Ok((s, std::env::current_dir().unwrap_or_default()));
    }
    let t = arg.trim_start();
    if t.starts_with('<') {
        return Ok((arg.to_string(), std::env::current_dir().unwrap_or_default()));
    }
    let p = Path::new(arg);
    let s = std::fs::read_to_string(p).map_err(|e| crate::err(format!("{arg}: {e}")))?;
    let base = p.parent().map(|d| if d.as_os_str().is_empty() { Path::new(".") } else { d }).unwrap_or(Path::new(".")).to_path_buf();
    Ok((s, base))
}

/// The page's slides: `<section class="slide">` (or the body's `.slide` elements), when there
/// are two or more.
pub fn slide_sections(dom: &html::Dom) -> Vec<usize> {
    let body = dom.body();
    let v: Vec<usize> = dom.elements(body).filter(|&e| dom.classes(e).any(|c| c == "slide")).collect();
    if v.len() >= 2 {
        v
    } else {
        Vec::new()
    }
}

/// The page with only section `keep` of `sections` shown.
pub fn only_section(dom: &html::Dom, sections: &[usize], keep: usize) -> html::Dom {
    let mut d = dom.clone();
    for &s in sections {
        if s != keep {
            if let html::Kind::Element { attrs, .. } = &mut d.nodes[s].kind {
                attrs.retain(|(k, _)| k != "style");
                attrs.push(("style".into(), "display: none".into()));
            }
        }
    }
    d
}

/// A picture's natural size (px at 96 dpi) from a file or a `data:` URL.
pub fn image_bytes(src: &str, base: &Path) -> Option<Vec<u8>> {
    if let Some(rest) = src.strip_prefix("data:") {
        let (meta, data) = rest.split_once(',')?;
        if meta.ends_with(";base64") {
            return base64(data);
        }
        return Some(percent_decode(data).into_bytes());
    }
    if src.contains("://") && !src.starts_with("file://") {
        return None;
    }
    let p = src.trim_start_matches("file://");
    let path = if Path::new(p).is_absolute() { PathBuf::from(p) } else { base.join(p) };
    std::fs::read(path).ok()
}

pub fn natural_px(bytes: &[u8]) -> Option<(f32, f32)> {
    let s = String::from_utf8_lossy(&bytes[..bytes.len().min(2048)]);
    if s.contains("<svg") {
        return svg_size(&String::from_utf8_lossy(bytes));
    }
    let img = crate::picture::Image::from_bytes(bytes.to_vec()).ok()?;
    Some((img.px.0 as f32 * 96.0 / img.dpi.0 as f32, img.px.1 as f32 * 96.0 / img.dpi.1 as f32))
}

/// An SVG's size from its width/height or viewBox.
pub fn svg_size(src: &str) -> Option<(f32, f32)> {
    let opts = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_str(src, &opts).ok()?;
    let s = tree.size();
    Some((s.width(), s.height()))
}

fn base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut buf = 0u32;
    let mut bits = 0;
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return None,
        } as u32;
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `docu layout PAGE.html [W H]`: where each box goes (for checking against a browser).
pub fn layout_report(arg: &str, width: f32, height: f32, json: bool) -> crate::Result<String> {
    let (src, base) = read_source(arg)?;
    let fonts = Fonts::discover();
    let theme = style::Theme::default();
    let b2 = base.clone();
    let images = move |s: &str| image_bytes(s, &b2).and_then(|b| natural_px(&b));
    // As a slide takes it: placeholders' text and the layout's drawings out of the flow.
    let setup = Setup { theme, root_pt: 12.0, width, height, extra_css: "[data-ph], [data-from] { display: none !important }\n".into(), fonts: &fonts, images: &images };
    let page = prepare(&src, &base, &setup);
    if json {
        let mut v = Vec::new();
        for (e, r) in page.layout.element_rects() {
            if let Some(id) = page.dom.attr(e, "id") {
                v.push(serde_json::json!({"id": id, "x": r.x, "y": r.y, "w": r.w, "h": r.h}));
            }
        }
        return Ok(serde_json::to_string(&v).unwrap_or_default());
    }
    let mut s = page.layout.dump(&page.dom);
    for w in &page.warnings {
        s.push_str(&format!("warning: {w}\n"));
    }
    Ok(s)
}

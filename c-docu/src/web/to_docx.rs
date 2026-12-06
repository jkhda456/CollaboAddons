//! A page as Word content: headings in the document's Heading styles, `class="Quote"` (any
//! style's id or name) in that style, lists as Word lists, tables as Word tables (widths from the
//! layout across the page's text width), pictures inline; formatting the page itself gives (its
//! CSS, `<b>`, `<i>`, `<a>` …) as direct formatting over the styles, theme colors as theme colors.

use super::layout::{self, BoxKind, Item, Layout};
use super::style::{Color, Style};
use super::Page;
use crate::docx::{Docx, Target};
use crate::text::at_mut;
use crate::xml::{self, Node, A, PIC, R, W, WP};
use crate::{err, Result};

const TW: f32 = 15.0; // twips per CSS px

fn tw(px: f32) -> i64 {
    (px * TW).round() as i64
}

fn esc(s: &str) -> String {
    xml::escape(s)
}

/// Inline properties the page says something about for a run: its CSS (and the CSS of the
/// blocks it is in), and what its tags mean.
const RUN_PROPS: &[&str] = &["color", "font-size", "font-weight", "font-style", "font-family", "font", "text-decoration", "text-decoration-line", "background-color", "background", "letter-spacing", "font-variant", "vertical-align"];

pub struct Inserted {
    pub addrs: Vec<String>,
    pub warnings: Vec<String>,
}

struct Ctx<'a> {
    d: &'a mut Docx,
    page: &'a Page,
    story: usize,
    content_x: f32,
    next_drawing: u32,
    warnings: Vec<String>,
}

pub fn insert(d: &mut Docx, addr: &str, after: bool, page: &Page) -> Result<Inserted> {
    let target = d.resolve(addr)?;
    let (story, path) = match &target {
        Target::Paras { story, paras, .. } => (*story, if after { paras.last().unwrap().path.clone() } else { paras[0].path.clone() }),
        Target::Table { story, table } => (*story, table.path.clone()),
        Target::Story { story } => {
            let (paras, _) = d.scan(*story);
            let p = paras.iter().filter(|p| p.index != 0 && p.path.len() == 1).last().cloned().ok_or_else(|| err("the story has no paragraphs"))?;
            (*story, p.path.clone())
        }
        _ => return Err(err(format!("{addr}: a page goes after (or before) a paragraph or a table"))),
    };
    let lay = &page.layout;
    let body = lay.boxes[lay.root].children.iter().copied().find(|&c| lay.boxes[c].el.and_then(|e| page.dom.tag(e)) == Some("body")).unwrap_or(lay.root);
    let content_x = lay.boxes[body].content().x;
    let next_drawing = d.next_drawing_id(story);
    let mut cx = Ctx { d, page, story, content_x, next_drawing, warnings: page.warnings.clone() };
    let mut blocks: Vec<String> = Vec::new();
    cx.blocks(body, &mut blocks)?;
    if blocks.is_empty() {
        return Err(err("the page has no text, tables or pictures"));
    }
    // Into the story.
    let pfx = {
        let doc = &mut cx.d.parts[cx.d.stories[story].part].doc;
        [doc.prefix_for(W), doc.prefix_for(WP), doc.prefix_for(A), doc.prefix_for(PIC), doc.prefix_for(R)]
    };
    let mut els = Vec::new();
    for b in &blocks {
        let mut s = b.clone();
        for (usual, actual) in [("w", &pfx[0]), ("wp", &pfx[1]), ("a", &pfx[2]), ("pic", &pfx[3]), ("r", &pfx[4])] {
            if actual != usual {
                s = s.replace(&format!("<{usual}:"), &format!("<{actual}:")).replace(&format!("</{usual}:"), &format!("</{actual}:")).replace(&format!(" {usual}:"), &format!(" {actual}:"));
            }
        }
        els.push(xml::fragment(&s, &[(pfx[0].as_str(), W), (pfx[1].as_str(), WP), (pfx[2].as_str(), A), (pfx[3].as_str(), PIC), (pfx[4].as_str(), R)])?.remove(0));
    }
    let n = els.len();
    let story_el = cx.d.story_el_mut(story);
    let (pp, pi) = path.split_at(path.len() - 1);
    let parent = at_mut(story_el, pp);
    let at_i = if after { pi[0] + 1 } else { pi[0] };
    for (k, el) in els.into_iter().enumerate() {
        parent.children.insert(at_i + k, Node::Element(el));
    }
    // The new blocks' addresses.
    let (paras, tables) = cx.d.scan(story);
    let in_range = |p: &[usize]| p.len() >= path.len() && p[..pp.len()] == *pp && p[pp.len()] >= at_i && p[pp.len()] < at_i + n;
    let mut addrs: Vec<String> = Vec::new();
    let pre = cx.d.story_prefix(story);
    let new_paras: Vec<String> = paras.iter().filter(|p| p.index != 0 && p.cell.is_none() && in_range(&p.path)).map(|p| cx.d.para_addr(p)).collect();
    if !new_paras.is_empty() {
        addrs.push(if new_paras.len() == 1 { new_paras[0].clone() } else { format!("{}-{}", new_paras[0], new_paras.last().unwrap().trim_start_matches(&pre).trim_start_matches('p')) });
    }
    for t in tables.iter().filter(|t| in_range(&t.path)) {
        addrs.push(format!("{pre}t{}", t.index));
    }
    Ok(Inserted { addrs, warnings: cx.warnings })
}

impl<'a> Ctx<'a> {
    fn lay(&self) -> &'a Layout {
        let page: &'a Page = self.page;
        &page.layout
    }

    /// The blocks under box `b`, in order.
    fn blocks(&mut self, b: usize, out: &mut Vec<String>) -> Result<()> {
        let kids = self.lay().boxes[b].children.clone();
        for c in kids {
            let (kind, hidden) = {
                let x = &self.lay().boxes[c];
                (x.kind.clone(), x.style.visibility_hidden)
            };
            if hidden {
                continue;
            }
            match kind {
                BoxKind::Text(_) => {
                    if let Some(p) = self.paragraph(c)? {
                        out.push(p);
                    }
                }
                BoxKind::Image(_) => {
                    if let Some(p) = self.picture(c)? {
                        out.push(p);
                    }
                }
                BoxKind::Table { .. } => out.push(self.table(c)?),
                _ => {
                    let el = self.lay().boxes[c].el;
                    if el.and_then(|e| self.page.dom.tag(e)) == Some("hr") {
                        let s = self.lay().boxes[c].style.clone();
                        let col = s.border[0].color.clone().unwrap_or_else(|| s.color.clone());
                        out.push(format!("<w:p><w:pPr><w:pBdr><w:bottom w:val=\"single\" w:sz=\"6\" w:space=\"1\" w:color=\"{}\"/></w:pBdr></w:pPr></w:p>", col.hex()));
                        continue;
                    }
                    self.blocks(c, out)?;
                }
            }
        }
        Ok(())
    }

    /// The element a paragraph belongs to (its nearest box with one) and that box.
    fn block_of(&self, ifc: usize) -> (Option<usize>, usize) {
        let lay = self.lay();
        let mut b = lay.boxes[ifc].parent;
        while let Some(x) = b {
            if lay.boxes[x].el.is_some() && lay.boxes[x].pseudo.is_none() {
                return (lay.boxes[x].el, x);
            }
            b = lay.boxes[x].parent;
        }
        (None, ifc)
    }

    /// The Word style for an element: a class naming one, else its tag's.
    fn style_for(&self, el: usize) -> Option<String> {
        let page: &'a Page = self.page;
        let dom = &page.dom;
        for c in dom.classes(el) {
            if let Ok(id) = self.d.style_id(c, "paragraph") {
                return Some(id);
            }
        }
        let tag = dom.tag(el).unwrap_or("");
        let names: &[&str] = match tag {
            "h1" => &["heading 1", "Heading1", "제목 1"],
            "h2" => &["heading 2", "Heading2", "제목 2"],
            "h3" => &["heading 3", "Heading3", "제목 3"],
            "h4" => &["heading 4", "Heading4", "제목 4"],
            "h5" => &["heading 5", "Heading5", "제목 5"],
            "h6" => &["heading 6", "Heading6", "제목 6"],
            "blockquote" => &["Quote", "인용"],
            "pre" => &["HTML Preformatted", "Plain Text"],
            "caption" | "figcaption" => &["caption", "Caption", "캡션"],
            "li" => &["List Paragraph", "ListParagraph", "목록 단락"],
            "title" => &["Title"],
            _ => &[],
        };
        names.iter().find_map(|n| self.d.style_id(n, "paragraph").ok())
    }

    /// Whether the page set a property on an element (or, for inherited ones, on a block it is
    /// in): what goes in as direct formatting.
    fn author_set(&self, el: Option<usize>, props: &[&str], _upto: Option<usize>) -> Vec<String> {
        let page: &'a Page = self.page;
        let dom = &page.dom;
        let mut out = Vec::new();
        let mut cur = el;
        let mut first = true;
        while let Some(e) = cur {
            if let Some(names) = self.page.styles.author.get(e) {
                for n in names {
                    if props.contains(&n.as_str()) && (first || is_inherited(n)) && !out.contains(n) {
                        out.push(n.clone());
                    }
                }
            }
            first = false;
            cur = dom.nodes[e].parent.filter(|&p| dom.is_element(p));
        }
        out
    }

    fn paragraph(&mut self, ifc: usize) -> Result<Option<String>> {
        let (block_el, block_box) = self.block_of(ifc);
        let lay = self.lay();
        let inl = match &lay.boxes[ifc].kind {
            BoxKind::Text(i) => i.clone(),
            _ => return Ok(None),
        };
        if inl.is_blank() && !inl.items.iter().any(|i| matches!(i, Item::Br { .. })) {
            return Ok(None);
        }
        let ps = lay.boxes[ifc].style.clone();
        let bstyle = lay.boxes[block_box].style.clone();
        let r = lay.boxes[ifc].rect;
        let page: &'a Page = self.page;
        let dom = &page.dom;
        let tag = block_el.and_then(|e| dom.tag(e)).unwrap_or("").to_string();
        let mut ppr = String::new();
        let pstyle = block_el.and_then(|e| self.style_for(e));
        // Text in a Word style keeps the style's look; a heading the document has no style for
        // is written as it looks.
        let styled = pstyle.is_some() || !matches!(tag.as_str(), "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "pre" | "title" | "th");
        if let Some(s) = &pstyle {
            ppr.push_str(&format!("<w:pStyle w:val=\"{}\"/>", esc(s)));
        }
        if bstyle.break_before {
            ppr.push_str("<w:pageBreakBefore/>");
        }
        // Lists: Word's numbering.
        let marker = lay.boxes[block_box].marker.clone();
        if let Some(m) = &marker {
            if m.kind != "none" {
                let kind = if matches!(m.kind.as_str(), "decimal" | "lower-alpha" | "upper-alpha" | "lower-roman" | "upper-roman" | "decimal-leading-zero" | "lower-latin" | "upper-latin") { "number" } else { "bullet" };
                let num = self.d.list_num_id(kind)?;
                ppr.push_str(&format!("<w:numPr><w:ilvl w:val=\"{}\"/><w:numId w:val=\"{num}\"/></w:numPr>", m.level.min(8)));
            }
        }
        let set = self.author_set(block_el, &["background-color", "background", "border-bottom", "border-top", "border", "margin-top", "margin-bottom", "margin", "line-height", "text-align", "text-indent", "padding-left", "margin-left", "font"], None);
        let has = |k: &str| set.iter().any(|x| x == k);
        // Borders and shading of the block.
        if has("border-bottom") || has("border-top") || has("border") {
            let mut b = String::new();
            for (k, edge) in [(0, "top"), (2, "bottom")] {
                let bd = &bstyle.border[k];
                if bd.visible() {
                    let c = bd.color.clone().unwrap_or_else(|| bstyle.color.clone());
                    b.push_str(&format!("<w:{edge} w:val=\"{}\" w:sz=\"{}\" w:space=\"4\" w:color=\"{}\"/>", border_kind(&bd.style), ((bd.width * 0.75 * 8.0).round() as i64).clamp(2, 96), c.hex()));
                }
            }
            if !b.is_empty() {
                ppr.push_str(&format!("<w:pBdr>{b}</w:pBdr>"));
            }
        }
        if (has("background-color") || has("background")) && bstyle.background_color.visible() {
            ppr.push_str(&format!("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{}\"/>", bstyle.background_color.hex()));
        }
        // Spacing: the page's margins, line height.
        let mut sp = String::new();
        if has("margin-top") || has("margin") || !styled {
            sp.push_str(&format!(" w:before=\"{}\"", tw(lay.boxes[block_box].margin[0].max(0.0))));
        }
        if has("margin-bottom") || has("margin") || !styled {
            sp.push_str(&format!(" w:after=\"{}\"", tw(lay.boxes[block_box].margin[2].max(0.0))));
        }
        if has("line-height") || has("font") {
            match ps.line_height {
                super::style::LineHeight::Number(n) => sp.push_str(&format!(" w:line=\"{}\" w:lineRule=\"auto\"", (n / 1.15 * 240.0).round() as i64)),
                super::style::LineHeight::Px(px) => sp.push_str(&format!(" w:line=\"{}\" w:lineRule=\"exact\"", tw(px))),
                _ => {}
            }
        }
        if !sp.is_empty() {
            ppr.push_str(&format!("<w:spacing{sp}/>"));
        }
        // Indents: where the text sits across the page (blockquotes, nested blocks).
        let left = r.x - self.content_x;
        let indent = ps.text_indent.px_or(r.w, 0.0);
        if marker.is_none() && (left > 0.5 || indent != 0.0) {
            let mut ind = String::new();
            if left > 0.5 {
                ind.push_str(&format!(" w:left=\"{}\"", tw(left)));
            }
            if indent > 0.0 {
                ind.push_str(&format!(" w:firstLine=\"{}\"", tw(indent)));
            } else if indent < 0.0 {
                ind.push_str(&format!(" w:hanging=\"{}\"", tw(-indent)));
            }
            ppr.push_str(&format!("<w:ind{ind}/>"));
        }
        if has("text-align") || (!styled || matches!(tag.as_str(), "center" | "caption")) && !matches!(ps.text_align.as_str(), "start" | "left") {
            let jc = match ps.text_align.as_str() {
                "center" => "center",
                "right" | "end" => "right",
                "justify" => "both",
                _ => "left",
            };
            ppr.push_str(&format!("<w:jc w:val=\"{jc}\"/>"));
        }
        // Runs.
        let mut runs = String::new();
        for it in &inl.items {
            match it {
                Item::Text { text, style, deco, link, mark, el } => {
                    let rpr = self.rpr(style, deco, mark.as_ref(), *el, block_el, styled);
                    let mut r_xml = String::new();
                    for (k, part) in text.split('\n').enumerate() {
                        if k > 0 {
                            r_xml.push_str(&format!("<w:r>{rpr}<w:br/></w:r>"));
                        }
                        if !part.is_empty() {
                            r_xml.push_str(&format!("<w:r>{rpr}<w:t xml:space=\"preserve\">{}</w:t></w:r>", esc(part)));
                        }
                    }
                    match link.as_deref().filter(|u| !u.is_empty()) {
                        Some(u) if !u.starts_with('#') => {
                            let rid = self.d.link_rel(self.story, u);
                            runs.push_str(&format!("<w:hyperlink r:id=\"{rid}\">{r_xml}</w:hyperlink>"));
                        }
                        Some(u) => runs.push_str(&format!("<w:hyperlink w:anchor=\"{}\">{r_xml}</w:hyperlink>", esc(u.trim_start_matches('#')))),
                        None => runs.push_str(&r_xml),
                    }
                }
                Item::Br { .. } => runs.push_str("<w:r><w:br/></w:r>"),
            }
        }
        let ppr = if ppr.is_empty() { String::new() } else { format!("<w:pPr>{ppr}</w:pPr>") };
        Ok(Some(format!("<w:p>{ppr}{runs}</w:p>")))
    }

    /// A run's properties: what its tags mean and what the page's CSS says; with no Word style
    /// for its paragraph, everything it looks like.
    fn rpr(&mut self, s: &Style, deco: &[String], mark: Option<&Color>, el: Option<usize>, block: Option<usize>, styled: bool) -> String {
        let page: &'a Page = self.page;
        let dom = &page.dom;
        // Tags between the run and its block.
        let mut tags: Vec<String> = Vec::new();
        let mut cur = el;
        while let Some(e) = cur {
            if Some(e) == block {
                break;
            }
            if let Some(t) = dom.tag(e) {
                tags.push(t.to_string());
            }
            cur = dom.nodes[e].parent.filter(|&p| dom.is_element(p));
        }
        let tag = |t: &[&str]| tags.iter().any(|x| t.contains(&x.as_str()));
        let set = self.author_set(el, RUN_PROPS, block);
        let has = |k: &str| set.iter().any(|x| x == k) || (k.starts_with("font-") && set.iter().any(|x| x == "font"));
        let all = !styled;
        let mut r = String::new();
        // Fonts.
        if has("font-family") || all || tag(&["code", "kbd", "samp", "tt", "pre"]) {
            let fc = layout::font_choice(s, &self.page.theme);
            match fc.theme {
                Some("+mj") => r.push_str("<w:rFonts w:asciiTheme=\"majorHAnsi\" w:hAnsiTheme=\"majorHAnsi\" w:eastAsiaTheme=\"majorEastAsia\"/>"),
                Some(_) => {}
                None => {
                    let ea = if fc.ea.is_empty() { String::new() } else { format!(" w:eastAsia=\"{}\"", esc(&fc.ea)) };
                    r.push_str(&format!("<w:rFonts w:ascii=\"{0}\" w:hAnsi=\"{0}\"{ea}/>", esc(&fc.latin)));
                }
            }
        }
        if (has("font-weight") || all || tag(&["b", "strong", "th"])) && s.bold() {
            r.push_str("<w:b/>");
        } else if has("font-weight") && !s.bold() {
            r.push_str("<w:b w:val=\"0\"/>");
        }
        if (has("font-style") || all || tag(&["i", "em", "cite", "var", "dfn"])) && s.italic {
            r.push_str("<w:i/>");
        } else if has("font-style") && !s.italic {
            r.push_str("<w:i w:val=\"0\"/>");
        }
        if s.small_caps && (has("font-variant") || all) {
            r.push_str("<w:smallCaps/>");
        }
        if deco.iter().any(|d| d == "line-through") {
            r.push_str("<w:strike/>");
        }
        if (has("color") || all) && !(tag(&["a"]) && !has("color")) {
            r.push_str(&color_xml("color", &s.color));
        }
        if has("letter-spacing") && s.letter_spacing.abs() > 0.01 {
            r.push_str(&format!("<w:spacing w:val=\"{}\"/>", tw(s.letter_spacing)));
        }
        if has("font-size") || all {
            r.push_str(&format!("<w:sz w:val=\"{0}\"/><w:szCs w:val=\"{0}\"/>", (s.font_size * 1.5).round() as i64));
        }
        if deco.iter().any(|d| d == "underline") {
            let u = match s.text_decoration_style.as_str() {
                "double" => "double",
                "dotted" => "dotted",
                "dashed" => "dash",
                "wavy" => "wave",
                _ => "single",
            };
            r.push_str(&format!("<w:u w:val=\"{u}\"/>"));
        }
        if let Some(m) = mark {
            r.push_str(&format!("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{}\"/>", m.hex()));
        }
        match s.vertical_align.as_str() {
            "super" => r.push_str("<w:vertAlign w:val=\"superscript\"/>"),
            "sub" => r.push_str("<w:vertAlign w:val=\"subscript\"/>"),
            _ => {}
        }
        if tag(&["a"]) {
            if let Ok(id) = self.d.style_id("Hyperlink", "character") {
                r.insert_str(0, &format!("<w:rStyle w:val=\"{}\"/>", esc(&id)));
            }
        }
        if r.is_empty() {
            String::new()
        } else {
            format!("<w:rPr>{r}</w:rPr>")
        }
    }

    fn picture(&mut self, b: usize) -> Result<Option<String>> {
        let lay = self.lay();
        let bx = &lay.boxes[b];
        let BoxKind::Image(pic) = &bx.kind else { return Ok(None) };
        let c = bx.content();
        let bytes = match &pic.svg {
            Some(raw) => svg_png(raw, (c.w, c.h)),
            None => super::image_bytes(&pic.src, &self.page.base),
        };
        let Some(bytes) = bytes else {
            self.warnings.push(format!("picture not found: {}", pic.src));
            return Ok(None);
        };
        let bytes = if String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]).contains("<svg") { svg_png(&String::from_utf8_lossy(&bytes), (c.w, c.h)).unwrap_or(bytes) } else { bytes };
        let img = crate::picture::Image::from_bytes(bytes)?;
        let rid = self.d.image_rel(self.story, &img)?;
        let id = self.next_drawing;
        self.next_drawing += 1;
        let name = bx.el.and_then(|e| self.page.dom.attr(e, "id")).map(|s| s.to_string()).unwrap_or_else(|| format!("Picture {id}"));
        let run = Docx::picture_run_xml(id, &name, &pic.alt, &rid, (c.w as f64 * 9525.0) as i64, (c.h as f64 * 9525.0) as i64);
        let parent_align = bx.parent.map(|p| lay.boxes[p].style.text_align.clone()).unwrap_or_default();
        let jc = match parent_align.as_str() {
            "center" => "<w:pPr><w:jc w:val=\"center\"/></w:pPr>",
            "right" | "end" => "<w:pPr><w:jc w:val=\"right\"/></w:pPr>",
            _ => "",
        };
        Ok(Some(format!("<w:p>{jc}{run}</w:p>")))
    }

    fn table(&mut self, b: usize) -> Result<String> {
        let lay = self.lay();
        let bx = &lay.boxes[b];
        let BoxKind::Table { cols, .. } = bx.kind else { return Ok(String::new()) };
        let cells: Vec<usize> = bx.children.iter().copied().filter(|&c| lay.boxes[c].cell.is_some()).collect();
        let nrows = cells.iter().map(|&c| lay.boxes[c].cell.as_ref().map(|x| x.row + x.rowspan).unwrap_or(0)).max().unwrap_or(0).max(1);
        // Column widths from the cells.
        let mut xs: Vec<Option<(f32, f32)>> = vec![None; cols];
        for &c in &cells {
            let cell = lay.boxes[c].cell.as_ref().unwrap();
            let r = lay.boxes[c].rect;
            if cell.colspan == 1 && cell.col < cols {
                xs[cell.col] = Some(xs[cell.col].map(|(a, z)| (a.min(r.x), z.max(r.x + r.w))).unwrap_or((r.x, r.x + r.w)));
            }
        }
        let widths: Vec<f32> = xs.iter().map(|x| x.map(|(a, z)| z - a).unwrap_or(60.0)).collect();
        let ts = bx.style.clone();
        let mut slot: Vec<Vec<Option<(usize, bool)>>> = vec![vec![None; cols]; nrows];
        for &c in &cells {
            let cell = lay.boxes[c].cell.as_ref().unwrap();
            for r in cell.row..(cell.row + cell.rowspan).min(nrows) {
                for k in cell.col..(cell.col + cell.colspan).min(cols) {
                    slot[r][k] = Some((c, r == cell.row && k == cell.col));
                }
            }
        }
        let grid: String = widths.iter().map(|w| format!("<w:gridCol w:w=\"{}\"/>", tw(*w))).collect();
        let total: f32 = widths.iter().sum();
        let mut tbl_borders = String::new();
        for (k, edge) in [(0, "top"), (3, "left"), (2, "bottom"), (1, "right")] {
            let bd = &ts.border[k];
            if bd.visible() {
                tbl_borders.push_str(&border_xml(edge, bd, &ts));
            }
        }
        let tbl_borders = if tbl_borders.is_empty() { String::new() } else { format!("<w:tblBorders>{tbl_borders}</w:tblBorders>") };
        let jc = if !bx.style.margin[1].is_auto() || !bx.style.margin[3].is_auto() { String::new() } else { "<w:jc w:val=\"center\"/>".to_string() };
        let mut rows = String::new();
        for r in 0..nrows {
            let header = slot[r].iter().flatten().next().and_then(|(c, _)| lay.boxes[*c].cell.as_ref().and_then(|x| x.tr)).and_then(|tr| self.page.dom.nodes[tr].parent).and_then(|g| self.page.dom.tag(g)) == Some("thead");
            let mut tcs = String::new();
            let mut k = 0;
            while k < cols {
                match slot[r][k] {
                    Some((c, true)) => {
                        let cell = lay.boxes[c].cell.clone().unwrap();
                        tcs.push_str(&self.cell(c, &widths[k..(k + cell.colspan).min(cols)].iter().sum::<f32>(), cell.colspan, if cell.rowspan > 1 { Some("restart") } else { None }, &ts)?);
                        k += cell.colspan;
                    }
                    Some((c, false)) => {
                        let cell = lay.boxes[c].cell.clone().unwrap();
                        if k == cell.col {
                            // Below a merged cell: its continuation.
                            let w: f32 = widths[k..(k + cell.colspan).min(cols)].iter().sum();
                            let span = if cell.colspan > 1 { format!("<w:gridSpan w:val=\"{}\"/>", cell.colspan) } else { String::new() };
                            tcs.push_str(&format!("<w:tc><w:tcPr><w:tcW w:w=\"{}\" w:type=\"dxa\"/>{span}<w:vMerge/></w:tcPr><w:p/></w:tc>", tw(w)));
                            k += cell.colspan;
                        } else {
                            k += 1;
                        }
                    }
                    None => {
                        tcs.push_str(&format!("<w:tc><w:tcPr><w:tcW w:w=\"{}\" w:type=\"dxa\"/></w:tcPr><w:p/></w:tc>", tw(widths[k])));
                        k += 1;
                    }
                }
            }
            let trpr = if header { "<w:trPr><w:tblHeader/></w:trPr>" } else { "" };
            rows.push_str(&format!("<w:tr>{trpr}{tcs}</w:tr>"));
        }
        Ok(format!("<w:tbl><w:tblPr><w:tblW w:w=\"{}\" w:type=\"dxa\"/>{jc}{tbl_borders}<w:tblLayout w:type=\"fixed\"/><w:tblCellMar><w:left w:w=\"0\" w:type=\"dxa\"/><w:right w:w=\"0\" w:type=\"dxa\"/></w:tblCellMar><w:tblLook w:val=\"04A0\" w:firstRow=\"1\" w:lastRow=\"0\" w:firstColumn=\"0\" w:lastColumn=\"0\" w:noHBand=\"0\" w:noVBand=\"1\"/></w:tblPr><w:tblGrid>{grid}</w:tblGrid>{rows}</w:tbl>", tw(total)))
    }

    fn cell(&mut self, c: usize, width: &f32, span: usize, vmerge: Option<&str>, table: &Style) -> Result<String> {
        let lay = self.lay();
        let bx = &lay.boxes[c];
        let s = bx.style.clone();
        let mut pr = format!("<w:tcW w:w=\"{}\" w:type=\"dxa\"/>", tw(*width));
        if span > 1 {
            pr.push_str(&format!("<w:gridSpan w:val=\"{span}\"/>"));
        }
        if let Some(v) = vmerge {
            pr.push_str(&format!("<w:vMerge w:val=\"{v}\"/>"));
        }
        let mut borders = String::new();
        for (k, edge) in [(0, "top"), (3, "left"), (2, "bottom"), (1, "right")] {
            let bd = &s.border[k];
            if bd.visible() {
                borders.push_str(&border_xml(edge, bd, &s));
            }
        }
        if !borders.is_empty() {
            pr.push_str(&format!("<w:tcBorders>{borders}</w:tcBorders>"));
        }
        let row_bg = bx.cell.as_ref().and_then(|x| x.tr).and_then(|tr| self.page.styles.of[tr].as_ref()).map(|rs| rs.background_color.clone()).filter(|c| c.visible());
        let bg = if s.background_color.visible() { Some(s.background_color.clone()) } else { row_bg.or_else(|| Some(table.background_color.clone()).filter(|c| c.visible())) };
        if let Some(bg) = bg {
            pr.push_str(&format!("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{}\"/>", bg.hex()));
        }
        let pad = |k: usize| tw(s.padding[k].px_or(bx.rect.w, 0.0));
        pr.push_str(&format!("<w:tcMar><w:top w:w=\"{}\" w:type=\"dxa\"/><w:left w:w=\"{}\" w:type=\"dxa\"/><w:bottom w:w=\"{}\" w:type=\"dxa\"/><w:right w:w=\"{}\" w:type=\"dxa\"/></w:tcMar>", pad(0), pad(3), pad(2), pad(1)));
        match s.vertical_align.as_str() {
            "middle" | "baseline" => pr.push_str("<w:vAlign w:val=\"center\"/>"),
            "bottom" => pr.push_str("<w:vAlign w:val=\"bottom\"/>"),
            _ => {}
        }
        let mut inner = Vec::new();
        let saved = self.content_x;
        self.content_x = bx.content().x;
        self.blocks(c, &mut inner)?;
        self.content_x = saved;
        if inner.is_empty() || inner.last().map(|b| b.starts_with("<w:tbl")).unwrap_or(false) {
            inner.push("<w:p/>".into());
        }
        Ok(format!("<w:tc><w:tcPr>{pr}</w:tcPr>{}</w:tc>", inner.concat()))
    }
}

fn is_inherited(n: &str) -> bool {
    matches!(n, "color" | "font-size" | "font-weight" | "font-style" | "font-family" | "font" | "letter-spacing" | "font-variant" | "line-height" | "text-align" | "text-indent")
}

fn border_kind(style: &str) -> &'static str {
    match style {
        "dashed" => "dashed",
        "dotted" => "dotted",
        "double" => "double",
        _ => "single",
    }
}

fn border_xml(edge: &str, bd: &super::style::Border, s: &Style) -> String {
    let c = bd.color.clone().unwrap_or_else(|| s.color.clone());
    format!("<w:{edge} w:val=\"{}\" w:sz=\"{}\" w:space=\"0\" w:color=\"{}\"/>", border_kind(&bd.style), ((bd.width * 0.75 * 8.0).round() as i64).clamp(2, 96), c.hex())
}

/// A color as WordprocessingML: the theme's names kept (themeColor) with their value.
fn color_xml(tag: &str, c: &Color) -> String {
    let theme = c.scheme.as_deref().filter(|_| c.mods.is_empty()).map(|s| match s {
        "tx1" => "text1",
        "bg1" => "background1",
        "tx2" => "text2",
        "bg2" => "background2",
        "dk1" => "dark1",
        "lt1" => "light1",
        "dk2" => "dark2",
        "lt2" => "light2",
        "hlink" => "hyperlink",
        "folHlink" => "followedHyperlink",
        other => other,
    });
    match theme {
        Some(t) => format!("<w:{tag} w:val=\"{}\" w:themeColor=\"{t}\"/>", c.hex()),
        None => format!("<w:{tag} w:val=\"{}\"/>", c.hex()),
    }
}

/// An SVG drawn as a PNG at twice its size.
fn svg_png(src: &str, size: (f32, f32)) -> Option<Vec<u8>> {
    let opts = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_str(src, &opts).ok()?;
    let ts = tree.size();
    let (w, h) = (size.0.max(1.0) * 2.0, size.1.max(1.0) * 2.0);
    let mut pm = resvg::tiny_skia::Pixmap::new(w.ceil() as u32, h.ceil() as u32)?;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(w / ts.width().max(1.0), h / ts.height().max(1.0)), &mut pm.as_mut());
    pm.encode_png().ok()
}

//! An OpenDocument text as .docx: paragraphs and headings with their look (styles resolved into
//! direct formatting), runs, tabs and breaks, lists (numbering from the list styles), tables
//! (column widths, merged cells, fills, borders), pictures, footnotes and endnotes, the first page
//! style's size, margins, header and footer. Text boxes' paragraphs follow their anchors. For
//! `docu convert` and rendering.

use super::{is_para, Odt};
use crate::odf::{self, Part};
use crate::xml::{escape, Element, Node, DRAW, OFFICE, STYLE, SVG, TABLE, TEXT, XLINK};
use crate::zip::Zip;
use crate::Result;
use std::fmt::Write;

type Attrs = Vec<(String, String)>;

fn attr(s: &str) -> String {
    let mut o = String::new();
    crate::xml::escape_attr(s, &mut o);
    o
}

fn tw(pt: f64) -> i64 {
    (pt * 20.0).round() as i64
}

/// `b` over `a`: the attributes of `b` win.
fn overlay(a: &Attrs, b: &Attrs) -> Attrs {
    let mut out = b.clone();
    for (k, v) in a {
        if !out.iter().any(|(x, _)| x == k) {
            out.push((k.clone(), v.clone()));
        }
    }
    out
}

struct Conv<'a> {
    d: &'a Odt,
    media: Vec<(String, Vec<u8>)>,
    footnotes: Vec<String>,
    endnotes: Vec<String>,
    /// List style names, by numbering id (1-based index).
    lists: Vec<(Part, String)>,
}

impl Odt {
    pub fn to_docx(&self) -> Result<Vec<u8>> {
        Conv { d: self, media: Vec::new(), footnotes: Vec::new(), endnotes: Vec::new(), lists: Vec::new() }.run()
    }
}

impl<'a> Conv<'a> {
    fn pkg(&self) -> &odf::Pkg {
        &self.d.pkg
    }

    fn run(mut self) -> Result<Vec<u8>> {
        let body_path = self.d.body_path();
        let body_el = self.pkg().at(Part::Content, &body_path).unwrap().clone();
        let mut body = self.blocks(Part::Content, &body_el, None);
        // The page: the master page the first paragraph's style names, or Standard.
        let (sect, header, footer) = self.page();
        let mut hdr_rels = String::new();
        let mut parts: Vec<(String, String)> = Vec::new();
        let mut sect_refs = String::new();
        if let Some(h) = header {
            parts.push(("header1".into(), h));
            hdr_rels.push_str("<Relationship Id=\"rIdH1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/header\" Target=\"header1.xml\"/>");
            sect_refs.push_str("<w:headerReference w:type=\"default\" r:id=\"rIdH1\"/>");
        }
        if let Some(f) = footer {
            parts.push(("footer1".into(), f));
            hdr_rels.push_str("<Relationship Id=\"rIdF1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer\" Target=\"footer1.xml\"/>");
            sect_refs.push_str("<w:footerReference w:type=\"default\" r:id=\"rIdF1\"/>");
        }
        let _ = write!(body, "<w:sectPr>{sect_refs}{sect}</w:sectPr>");
        let ns = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"";
        const H: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
        let mut z = Zip::new();
        let mut ct = String::from("<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/><Default Extension=\"jpg\" ContentType=\"image/jpeg\"/><Default Extension=\"gif\" ContentType=\"image/gif\"/><Default Extension=\"bmp\" ContentType=\"image/bmp\"/><Default Extension=\"svg\" ContentType=\"image/svg+xml\"/><Default Extension=\"emf\" ContentType=\"image/x-emf\"/><Default Extension=\"wmf\" ContentType=\"image/x-wmf\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>");
        let mut rels = String::from("<Relationship Id=\"rIdStyles\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>");
        rels.push_str(&hdr_rels);
        for (name, content) in &parts {
            let tag = if name.starts_with("header") { "hdr" } else { "ftr" };
            let kind = if tag == "hdr" { "header" } else { "footer" };
            z.write(&format!("word/{name}.xml"), format!("{H}<w:{tag} {ns}>{}</w:{tag}>", if content.is_empty() { "<w:p/>" } else { content }).into_bytes());
            let _ = write!(ct, "<Override PartName=\"/word/{name}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}+xml\"/>");
        }
        for (kind, notes) in [("footnote", &self.footnotes), ("endnote", &self.endnotes)] {
            if notes.is_empty() {
                continue;
            }
            let mut x = format!("{H}<w:{kind}s {ns}><w:{kind} w:type=\"separator\" w:id=\"-1\"><w:p><w:r><w:separator/></w:r></w:p></w:{kind}><w:{kind} w:type=\"continuationSeparator\" w:id=\"0\"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:{kind}>");
            for (i, n) in notes.iter().enumerate() {
                let _ = write!(x, "<w:{kind} w:id=\"{}\">{}</w:{kind}>", i + 1, if n.is_empty() { "<w:p/>" } else { n });
            }
            let _ = write!(x, "</w:{kind}s>");
            z.write(&format!("word/{kind}s.xml"), x.into_bytes());
            let _ = write!(ct, "<Override PartName=\"/word/{kind}s.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}s+xml\"/>");
            let _ = write!(rels, "<Relationship Id=\"rId{kind}s\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}s\" Target=\"{kind}s.xml\"/>");
        }
        if !self.lists.is_empty() {
            let mut x = format!("{H}<w:numbering {ns}>");
            for (i, (part, name)) in self.lists.clone().iter().enumerate() {
                let _ = write!(x, "<w:abstractNum w:abstractNumId=\"{i}\"><w:multiLevelType w:val=\"hybridMultilevel\"/>{}</w:abstractNum>", self.levels(*part, name));
            }
            for i in 0..self.lists.len() {
                let _ = write!(x, "<w:num w:numId=\"{}\"><w:abstractNumId w:val=\"{i}\"/></w:num>", i + 1);
            }
            x.push_str("</w:numbering>");
            z.write("word/numbering.xml", x.into_bytes());
            ct.push_str("<Override PartName=\"/word/numbering.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml\"/>");
            rels.push_str("<Relationship Id=\"rIdNumbering\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering\" Target=\"numbering.xml\"/>");
        }
        for (i, (name, bytes)) in self.media.iter().enumerate() {
            z.write(&format!("word/media/{name}"), bytes.clone());
            let _ = write!(rels, "<Relationship Id=\"rIdImg{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"media/{name}\"/>", i + 1);
        }
        z.write("word/document.xml", format!("{H}<w:document {ns}><w:body>{body}</w:body></w:document>").into_bytes());
        z.write("word/styles.xml", format!("{H}<w:styles {ns}>{}</w:styles>", self.styles_xml()).into_bytes());
        z.write("word/_rels/document.xml.rels", format!("{H}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{rels}</Relationships>").into_bytes());
        z.write("_rels/.rels", format!("{H}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>").into_bytes());
        z.write("[Content_Types].xml", format!("{H}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">{ct}</Types>").into_bytes());
        let mut ordered = Zip::new();
        for nm in ["[Content_Types].xml", "_rels/.rels"].iter().map(|s| s.to_string()).chain(z.names()) {
            if !ordered.contains(&nm) {
                ordered.write(&nm, z.read(&nm)?);
            }
        }
        ordered.save()
    }

    /// The default run look and the headings.
    fn styles_xml(&self) -> String {
        let pkg = self.pkg();
        let def_t = odf::resolved(pkg, Part::Content, "paragraph", None, "text-properties");
        let rpr = rpr(pkg, Part::Content, &def_t, 12.0);
        let mut s = format!("<w:docDefaults><w:rPrDefault><w:rPr>{rpr}</w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault></w:docDefaults>");
        s.push_str("<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style>");
        for n in 1..=9 {
            let _ = write!(s, "<w:style w:type=\"paragraph\" w:styleId=\"Heading{n}\"><w:name w:val=\"heading {n}\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:pPr><w:keepNext/><w:outlineLvl w:val=\"{}\"/></w:pPr></w:style>", n - 1);
        }
        s.push_str("<w:style w:type=\"paragraph\" w:styleId=\"Title\"><w:name w:val=\"Title\"/><w:basedOn w:val=\"Normal\"/></w:style>");
        s.push_str("<w:style w:type=\"table\" w:default=\"1\" w:styleId=\"TableNormal\"><w:name w:val=\"Normal Table\"/><w:tblPr><w:tblCellMar><w:top w:w=\"0\" w:type=\"dxa\"/><w:left w:w=\"108\" w:type=\"dxa\"/><w:bottom w:w=\"0\" w:type=\"dxa\"/><w:right w:w=\"108\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr></w:style>");
        s
    }

    // ── blocks ───────────────────────────────────────────────────────────────────────────────

    fn blocks(&mut self, part: Part, el: &Element, list: Option<(usize, usize)>) -> String {
        let mut out = String::new();
        for n in &el.children {
            let Node::Element(e) = n else { continue };
            if is_para(e) {
                out.push_str(&self.para(part, e, list));
            } else if e.is(TEXT, "list") {
                let name = self.list_style(part, e).unwrap_or_default();
                let (num, level) = match list {
                    Some((num, level)) if name.is_empty() || self.lists.get(num - 1).map(|l| l.1 == name).unwrap_or(false) => (num, level + 1),
                    _ => (self.num_id(part, &name), 0),
                };
                for it in e.elements().filter(|x| x.is(TEXT, "list-item") || x.is(TEXT, "list-header")) {
                    out.push_str(&self.blocks(part, it, Some((num, level))));
                }
            } else if e.is(TABLE, "table") {
                out.push_str(&self.table(part, e));
                // Word wants a paragraph after a table in a cell; harmless elsewhere.
            } else if e.ns() == TEXT && matches!(e.local(), "section" | "index-body" | "table-of-content" | "alphabetical-index" | "illustration-index" | "table-index" | "user-index" | "bibliography" | "object-index") {
                out.push_str(&self.blocks(part, e, list));
            }
        }
        out
    }

    /// The list style of a `text:list` (its own, or its first paragraph's style's).
    fn list_style(&self, part: Part, list: &Element) -> Option<String> {
        if let Some(s) = list.attr_ns(TEXT, "style-name") {
            return Some(s.to_string());
        }
        let first = list.descendants().into_iter().find(|e| is_para(e))?;
        let st = first.attr_ns(TEXT, "style-name")?;
        let mut cur = Some(st.to_string());
        while let Some(n) = cur {
            let s = odf::find_style(self.pkg(), part, "paragraph", &n)?;
            if let Some(l) = s.attr_ns(STYLE, "list-style-name") {
                return Some(l.to_string());
            }
            cur = s.attr_ns(STYLE, "parent-style-name").map(str::to_string);
        }
        None
    }

    fn num_id(&mut self, part: Part, name: &str) -> usize {
        match self.lists.iter().position(|(p, n)| *p == part && n == name) {
            Some(i) => i + 1,
            None => {
                self.lists.push((part, name.to_string()));
                self.lists.len()
            }
        }
    }

    fn find_list_style(&self, part: Part, name: &str) -> Option<&Element> {
        for (p, holder) in [(part, "automatic-styles"), (self.pkg().styles_part(), "styles"), (self.pkg().styles_part(), "automatic-styles")] {
            if let Some(h) = self.pkg().root(p).child(OFFICE, holder) {
                if let Some(l) = h.elements().find(|e| e.is(TEXT, "list-style") && e.attr_ns(STYLE, "name") == Some(name)) {
                    return Some(l);
                }
            }
        }
        None
    }

    /// The levels of a list style as Word's.
    fn levels(&self, part: Part, name: &str) -> String {
        let ls = self.find_list_style(part, name);
        let mut out = String::new();
        for lvl in 1..=9 {
            let def = ls.and_then(|l| l.elements().find(|e| e.attr_ns(TEXT, "level") == Some(lvl.to_string().as_str())));
            let (fmt, text, start) = match def {
                Some(d) if d.is(TEXT, "list-level-style-bullet") => {
                    let ch = d.attr_ns(TEXT, "bullet-char").unwrap_or("•").to_string();
                    ("bullet".to_string(), ch, 1)
                }
                Some(d) if d.is(TEXT, "list-level-style-number") => {
                    let f = match d.attr_ns(STYLE, "num-format").unwrap_or("1") {
                        "a" => "lowerLetter",
                        "A" => "upperLetter",
                        "i" => "lowerRoman",
                        "I" => "upperRoman",
                        "" => "none",
                        "가, 나, 다, ..." => "ganada",
                        _ => "decimal",
                    };
                    let shown: usize = d.attr_ns(TEXT, "display-levels").and_then(|v| v.parse().ok()).unwrap_or(1);
                    let mut t = String::new();
                    t.push_str(d.attr_ns(STYLE, "num-prefix").unwrap_or(""));
                    for k in (lvl + 1 - shown.min(lvl))..=lvl {
                        if !t.is_empty() && k != lvl + 1 - shown.min(lvl) {
                            t.push('.');
                        }
                        let _ = write!(t, "%{k}");
                    }
                    t.push_str(d.attr_ns(STYLE, "num-suffix").unwrap_or(""));
                    (f.to_string(), t, d.attr_ns(TEXT, "start-value").and_then(|v| v.parse().ok()).unwrap_or(1))
                }
                _ => ("bullet".to_string(), "•".to_string(), 1),
            };
            // Indents: the label alignment (ODF 1.2) or the older space-before.
            let props = def.and_then(|d| d.child(STYLE, "list-level-properties"));
            let align = props.and_then(|p| p.child(STYLE, "list-level-label-alignment"));
            let (left, first) = match align {
                Some(a) => (a.attr_ns(crate::xml::FO, "margin-left").and_then(odf::to_pt).unwrap_or(18.0 * lvl as f64), a.attr_ns(crate::xml::FO, "text-indent").and_then(odf::to_pt).unwrap_or(-18.0)),
                None => {
                    let sb = props.and_then(|p| p.attr_ns(TEXT, "space-before")).and_then(odf::to_pt).unwrap_or(18.0 * (lvl - 1) as f64);
                    let mw = props.and_then(|p| p.attr_ns(TEXT, "min-label-width")).and_then(odf::to_pt).unwrap_or(18.0);
                    (sb + mw, -mw)
                }
            };
            let ind = if first < 0.0 { format!("<w:ind w:left=\"{}\" w:hanging=\"{}\"/>", tw(left), tw(-first)) } else { format!("<w:ind w:left=\"{}\" w:firstLine=\"{}\"/>", tw(left), tw(first)) };
            let font = if fmt == "bullet" && !text.is_ascii() { "<w:rPr><w:rFonts w:ascii=\"DejaVu Sans\" w:hAnsi=\"DejaVu Sans\"/></w:rPr>" } else { "" };
            let _ = write!(out, "<w:lvl w:ilvl=\"{}\"><w:start w:val=\"{start}\"/><w:numFmt w:val=\"{fmt}\"/><w:lvlText w:val=\"{}\"/><w:lvlJc w:val=\"left\"/><w:pPr>{ind}</w:pPr>{font}</w:lvl>", lvl - 1, attr(&text));
        }
        out
    }

    fn para(&mut self, part: Part, p: &Element, list: Option<(usize, usize)>) -> String {
        let pkg = &self.d.pkg;
        let st = p.attr_ns(TEXT, "style-name");
        let pp = odf::resolved(pkg, part, "paragraph", st, "paragraph-properties");
        let tp = odf::resolved(pkg, part, "paragraph", st, "text-properties");
        let mut ppr = String::new();
        if p.is(TEXT, "h") {
            let lvl: usize = p.attr_ns(TEXT, "outline-level").and_then(|v| v.parse().ok()).unwrap_or(1).clamp(1, 9);
            let _ = write!(ppr, "<w:pStyle w:val=\"Heading{lvl}\"/>");
        } else if st.map(|s| odf::display_name(pkg, part, "paragraph", s) == "Title").unwrap_or(false) {
            ppr.push_str("<w:pStyle w:val=\"Title\"/>");
        }
        if odf::get(&pp, "fo:keep-with-next") == Some("always") {
            ppr.push_str("<w:keepNext/>");
        }
        if odf::get(&pp, "fo:keep-together") == Some("always") {
            ppr.push_str("<w:keepLines/>");
        }
        if odf::get(&pp, "fo:break-before") == Some("page") {
            ppr.push_str("<w:pageBreakBefore/>");
        }
        if let Some((num, level)) = list {
            let _ = write!(ppr, "<w:numPr><w:ilvl w:val=\"{}\"/><w:numId w:val=\"{num}\"/></w:numPr>", level.min(8));
        }
        if let Some(c) = odf::get(&pp, "fo:background-color").and_then(odf::hex) {
            let _ = write!(ppr, "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{c}\"/>");
        }
        let before = odf::get(&pp, "fo:margin-top").and_then(odf::to_pt);
        let after = odf::get(&pp, "fo:margin-bottom").and_then(odf::to_pt);
        let line = match (odf::get(&pp, "fo:line-height"), odf::get(&pp, "style:line-height-at-least")) {
            (Some(v), _) if v.ends_with('%') => v.trim_end_matches('%').parse::<f64>().ok().map(|p| format!(" w:line=\"{}\" w:lineRule=\"auto\"", (p * 2.4).round() as i64)),
            (Some(v), _) => odf::to_pt(v).map(|x| format!(" w:line=\"{}\" w:lineRule=\"exact\"", tw(x))),
            (None, Some(v)) => odf::to_pt(v).map(|x| format!(" w:line=\"{}\" w:lineRule=\"atLeast\"", tw(x))),
            _ => None,
        };
        if before.is_some() || after.is_some() || line.is_some() {
            let _ = write!(ppr, "<w:spacing w:before=\"{}\" w:after=\"{}\"{}/>", tw(before.unwrap_or(0.0)), tw(after.unwrap_or(0.0)), line.unwrap_or_default());
        }
        if list.is_none() {
            let l = odf::get(&pp, "fo:margin-left").and_then(odf::to_pt);
            let r = odf::get(&pp, "fo:margin-right").and_then(odf::to_pt);
            let f = odf::get(&pp, "fo:text-indent").and_then(odf::to_pt);
            if l.is_some() || r.is_some() || f.is_some() {
                let first = match f {
                    Some(x) if x < 0.0 => format!(" w:hanging=\"{}\"", tw(-x)),
                    Some(x) => format!(" w:firstLine=\"{}\"", tw(x)),
                    None => String::new(),
                };
                let _ = write!(ppr, "<w:ind w:left=\"{}\" w:right=\"{}\"{first}/>", tw(l.unwrap_or(0.0)), tw(r.unwrap_or(0.0)));
            }
        }
        if let Some(a) = odf::get(&pp, "fo:text-align") {
            let jc = match a {
                "center" => "center",
                "end" | "right" => "right",
                "justify" => "both",
                _ => "left",
            };
            let _ = write!(ppr, "<w:jc w:val=\"{jc}\"/>");
        }
        let base_size = odf::get(&tp, "fo:font-size").and_then(odf::to_pt).unwrap_or(12.0);
        let mut runs = String::new();
        let mut after_paras = String::new();
        self.inline(part, p, &tp, base_size, &mut runs, &mut after_paras);
        format!("<w:p>{}{runs}</w:p>{after_paras}", if ppr.is_empty() { String::new() } else { format!("<w:pPr>{ppr}</w:pPr>") })
    }

    fn inline(&mut self, part: Part, el: &Element, tp: &Attrs, base: f64, out: &mut String, after: &mut String) {
        let pkg = &self.d.pkg;
        let r = rpr(pkg, part, tp, base);
        let run = |content: &str| format!("<w:r>{}{content}</w:r>", if r.is_empty() { String::new() } else { format!("<w:rPr>{r}</w:rPr>") });
        for n in &el.children {
            match n {
                Node::Text(t) => {
                    let s = t.get();
                    if !s.is_empty() {
                        out.push_str(&run(&format!("<w:t xml:space=\"preserve\">{}</w:t>", escape(&s.replace(['\n', '\r'], " ")))));
                    }
                }
                Node::Element(e) => {
                    if e.is(TEXT, "span") || e.is(TEXT, "a") || e.is(TEXT, "meta") || e.is(TEXT, "ruby-base") || e.is(TEXT, "ruby") {
                        let own = e.attr_ns(TEXT, "style-name").map(|s| odf::resolved_with(pkg, part, "text", Some(s), "text-properties", false)).unwrap_or_default();
                        let merged = overlay(tp, &own);
                        self.inline(part, e, &merged, base, out, after);
                    } else if e.is(TEXT, "s") {
                        let c: usize = e.attr_ns(TEXT, "c").and_then(|v| v.parse().ok()).unwrap_or(1);
                        out.push_str(&run(&format!("<w:t xml:space=\"preserve\">{}</w:t>", " ".repeat(c))));
                    } else if e.is(TEXT, "tab") {
                        out.push_str(&run("<w:tab/>"));
                    } else if e.is(TEXT, "line-break") {
                        out.push_str(&run("<w:br/>"));
                    } else if e.is(TEXT, "note") {
                        let endnote = e.attr_ns(TEXT, "note-class") == Some("endnote");
                        let body = e.child(TEXT, "note-body").cloned().unwrap_or_else(|| Element::new("text:note-body", TEXT));
                        let mut content = self.blocks(part, &body, None);
                        let (tag, list) = if endnote { ("endnote", &mut self.endnotes) } else { ("footnote", &mut self.footnotes) };
                        let refrun = format!("<w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:{tag}Ref/></w:r>");
                        match content.find("<w:p>") {
                            Some(i) if content[i..].starts_with("<w:p><w:pPr>") => {
                                let j = content[i..].find("</w:pPr>").map(|j| i + j + 8).unwrap_or(i + 5);
                                content.insert_str(j, &refrun);
                            }
                            Some(i) => content.insert_str(i + 5, &refrun),
                            None => content = format!("<w:p>{refrun}</w:p>"),
                        }
                        list.push(content);
                        let id = list.len();
                        out.push_str(&format!("<w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:{tag}Reference w:id=\"{id}\"/></w:r>"));
                    } else if e.is(TEXT, "page-number") {
                        out.push_str(&format!("<w:fldSimple w:instr=\" PAGE \">{}</w:fldSimple>", run(&format!("<w:t>{}</w:t>", escape(&e.text())))));
                    } else if e.is(TEXT, "page-count") {
                        out.push_str(&format!("<w:fldSimple w:instr=\" NUMPAGES \">{}</w:fldSimple>", run(&format!("<w:t>{}</w:t>", escape(&e.text())))));
                    } else if e.ns() == DRAW {
                        self.drawing(part, e, &run, out, after);
                    } else if e.is(OFFICE, "annotation") || e.is(OFFICE, "annotation-end") || (e.ns() == TEXT && (e.local().starts_with("bookmark") || e.local().starts_with("reference-mark") || e.local().starts_with("change") || e.local().ends_with("-mark") || e.local().ends_with("-mark-start") || e.local().ends_with("-mark-end") || e.local() == "soft-page-break")) {
                    } else {
                        // A field and the like: its text.
                        let t = e.text();
                        if !t.is_empty() {
                            out.push_str(&run(&format!("<w:t xml:space=\"preserve\">{}</w:t>", escape(&t))));
                        }
                    }
                }
                Node::Other(_) => {}
            }
        }
    }

    /// A frame or shape in a paragraph: a picture inline; text boxes' paragraphs after it.
    fn drawing(&mut self, part: Part, e: &Element, _run: &dyn Fn(&str) -> String, out: &mut String, after: &mut String) {
        if e.is(DRAW, "g") {
            for c in e.elements().filter(|c| c.ns() == DRAW).cloned().collect::<Vec<_>>() {
                self.drawing(part, &c, _run, out, after);
            }
            return;
        }
        let w = e.attr_ns(SVG, "width").and_then(odf::to_pt).unwrap_or(72.0);
        let h = e.attr_ns(SVG, "height").and_then(odf::to_pt).unwrap_or(72.0);
        if let Some(tb) = e.child(DRAW, "text-box") {
            let tb = tb.clone();
            after.push_str(&self.blocks(part, &tb, None));
            return;
        }
        if e.elements().any(|c| is_para(c) || c.is(TEXT, "list")) {
            let el = e.clone();
            after.push_str(&self.blocks(part, &el, None));
            return;
        }
        // The first raster (or vector Word reads) picture of the frame.
        let img = e.elements().filter(|c| c.is(DRAW, "image")).find_map(|i| {
            let href = i.attr_ns(XLINK, "href")?;
            let ext = href.rsplit('.').next()?.to_ascii_lowercase();
            if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "bmp" | "emf" | "wmf" | "svg") {
                return None;
            }
            Some((self.d.pkg.read_entry(href)?, ext))
        });
        let Some((bytes, ext)) = img else { return };
        self.media.push((format!("image{}.{ext}", self.media.len() + 1), bytes));
        let k = self.media.len();
        let (cx, cy) = ((w * 12700.0) as i64, (h * 12700.0) as i64);
        let name = e.attr_ns(DRAW, "name").unwrap_or("Picture");
        let _ = write!(
            out,
            "<w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{k}\" name=\"{}\"/><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic><pic:nvPicPr><pic:cNvPr id=\"{k}\" name=\"{}\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed=\"rIdImg{k}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>",
            attr(name),
            attr(name)
        );
    }

    fn table(&mut self, part: Part, t: &Element) -> String {
        let pkg = &self.d.pkg;
        // Column widths.
        let mut widths: Vec<f64> = Vec::new();
        for (p, _, count) in odf::columns(t) {
            let el = odf::at(t, &p).unwrap();
            let w = el.attr_ns(TABLE, "style-name").and_then(|s| odf::find_style(pkg, part, "table-column", s)).and_then(|s| s.child(STYLE, "table-column-properties")).and_then(|p| p.attr_ns(STYLE, "column-width")).and_then(odf::to_pt);
            for _ in 0..count.min(64) {
                widths.push(w.unwrap_or(0.0));
            }
        }
        let rows = odf::grid(t);
        let ncols = rows.iter().map(|r| r.cells.iter().map(|c| c.col + c.count).max().unwrap_or(0)).max().unwrap_or(0) as usize;
        widths.resize(ncols.max(widths.len()), 0.0);
        widths.truncate(ncols.max(1));
        let table_w = t.attr_ns(TABLE, "style-name").and_then(|s| odf::find_style(pkg, part, "table", s)).and_then(|s| s.child(STYLE, "table-properties")).and_then(|p| p.attr_ns(STYLE, "width")).and_then(odf::to_pt).unwrap_or(450.0);
        let known: f64 = widths.iter().sum();
        if known <= 0.0 {
            let each = table_w / widths.len().max(1) as f64;
            widths.iter_mut().for_each(|w| *w = each);
        } else {
            let missing = widths.iter().filter(|w| **w <= 0.0).count();
            if missing > 0 {
                let each = ((table_w - known) / missing as f64).max(36.0);
                widths.iter_mut().filter(|w| **w <= 0.0).for_each(|w| *w = each);
            }
        }
        let mut x = String::from("<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/><w:tblLayout w:type=\"fixed\"/></w:tblPr><w:tblGrid>");
        for w in &widths {
            let _ = write!(x, "<w:gridCol w:w=\"{}\"/>", tw(*w));
        }
        x.push_str("</w:tblGrid>");
        // Cells covered by a row span above: (row, col) → the span's column count.
        let mut vmerge: std::collections::HashMap<(u32, u32), u32> = std::collections::HashMap::new();
        for r in &rows {
            for c in &r.cells {
                if !c.covered && c.span.0 > 1 {
                    for k in 1..c.span.0 {
                        vmerge.insert((r.row + k, c.col), c.span.1);
                    }
                }
            }
        }
        for r in &rows {
            let rowel = odf::at(t, &r.path).unwrap();
            for _ in 0..r.count.min(256) {
                x.push_str("<w:tr>");
                let mut col = 0u32;
                let cells: Vec<_> = r.cells.clone();
                let mut ci = 0;
                while ci < cells.len() {
                    let c = &cells[ci];
                    if let Some(&span) = vmerge.get(&(r.row, c.col)) {
                        let w: f64 = widths.iter().skip(c.col as usize).take(span as usize).sum();
                        let _ = write!(x, "<w:tc><w:tcPr><w:tcW w:w=\"{}\" w:type=\"dxa\"/>{}<w:vMerge/></w:tcPr><w:p/></w:tc>", tw(w), if span > 1 { format!("<w:gridSpan w:val=\"{span}\"/>") } else { String::new() });
                        // Skip the covered cells of that span.
                        let end = c.col + span;
                        while ci < cells.len() && cells[ci].col < end {
                            ci += 1;
                        }
                        col = end;
                        continue;
                    }
                    if c.covered {
                        ci += 1;
                        continue;
                    }
                    let cel = odf::at(rowel, &c.path).unwrap().clone();
                    for _ in 0..c.count.min(64) {
                        let span = c.span.1;
                        let w: f64 = widths.iter().skip(col as usize).take(span as usize).sum();
                        let cp = odf::resolved(&self.d.pkg, part, "table-cell", cel.attr_ns(TABLE, "style-name"), "table-cell-properties");
                        let mut tcpr = format!("<w:tcW w:w=\"{}\" w:type=\"dxa\"/>", tw(w));
                        if span > 1 {
                            let _ = write!(tcpr, "<w:gridSpan w:val=\"{span}\"/>");
                        }
                        if c.span.0 > 1 {
                            tcpr.push_str("<w:vMerge w:val=\"restart\"/>");
                        }
                        let mut borders = String::new();
                        for (side, keys) in [("top", ["fo:border-top", "fo:border"]), ("left", ["fo:border-left", "fo:border"]), ("bottom", ["fo:border-bottom", "fo:border"]), ("right", ["fo:border-right", "fo:border"])] {
                            if let Some((bw, style, color)) = keys.iter().find_map(|k| odf::get(&cp, k)).and_then(odf::border) {
                                let val = if style == "double" { "double" } else if style == "dashed" { "dashed" } else if style == "dotted" { "dotted" } else { "single" };
                                let _ = write!(borders, "<w:{side} w:val=\"{val}\" w:sz=\"{}\" w:space=\"0\" w:color=\"{color}\"/>", ((bw * 8.0).round() as i64).max(2));
                            }
                        }
                        if !borders.is_empty() {
                            let _ = write!(tcpr, "<w:tcBorders>{borders}</w:tcBorders>");
                        }
                        if let Some(c) = odf::get(&cp, "fo:background-color").and_then(odf::hex) {
                            let _ = write!(tcpr, "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{c}\"/>");
                        }
                        match odf::get(&cp, "style:vertical-align") {
                            Some("middle") => tcpr.push_str("<w:vAlign w:val=\"center\"/>"),
                            Some("bottom") => tcpr.push_str("<w:vAlign w:val=\"bottom\"/>"),
                            _ => {}
                        }
                        let mut inner = self.blocks(part, &cel, None);
                        if !inner.ends_with("</w:p>") {
                            inner.push_str("<w:p/>");
                        }
                        let _ = write!(x, "<w:tc><w:tcPr>{tcpr}</w:tcPr>{inner}</w:tc>");
                        col += span;
                    }
                    ci += 1;
                }
                x.push_str("</w:tr>");
            }
        }
        x.push_str("</w:tbl>");
        x
    }

    /// The section properties of the first page style, and its header and footer.
    fn page(&mut self) -> (String, Option<String>, Option<String>) {
        let pkg = &self.d.pkg;
        let sp = pkg.styles_part();
        let root = pkg.root(sp);
        let masters = root.child(OFFICE, "master-styles");
        let first_master = masters.and_then(|m| m.elements().find(|e| e.is(STYLE, "master-page") && e.attr_ns(STYLE, "name") == Some("Standard")).or_else(|| m.elements().find(|e| e.is(STYLE, "master-page")))).cloned();
        let mut sect = String::from("<w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1134\" w:right=\"1134\" w:bottom=\"1134\" w:left=\"1134\" w:header=\"567\" w:footer=\"567\" w:gutter=\"0\"/>");
        let (mut header, mut footer) = (None, None);
        if let Some(m) = first_master {
            let layout = m.attr_ns(STYLE, "page-layout-name").and_then(|n| {
                let auto = root.child(OFFICE, "automatic-styles")?;
                auto.elements().find(|e| e.is(STYLE, "page-layout") && e.attr_ns(STYLE, "name") == Some(n))
            });
            if let Some(l) = layout {
                let p = l.child(STYLE, "page-layout-properties");
                let g = |k: &str| p.and_then(|p| p.attrs().iter().find(|a| a.name == k).map(|a| a.value.clone())).and_then(|v| odf::to_pt(&v));
                let hh = l.child(STYLE, "header-style").and_then(|h| h.child(STYLE, "header-footer-properties"));
                let fh = l.child(STYLE, "footer-style").and_then(|h| h.child(STYLE, "header-footer-properties"));
                let extra = |x: Option<&Element>| x.map(|x| x.attrs().iter().filter(|a| a.local() == "min-height" || a.local() == "margin-bottom" || a.local() == "margin-top").filter_map(|a| odf::to_pt(&a.value)).sum::<f64>()).unwrap_or(0.0);
                let (w, h) = (g("fo:page-width").unwrap_or(595.0), g("fo:page-height").unwrap_or(842.0));
                let (top, bottom) = (g("fo:margin-top").unwrap_or(56.7), g("fo:margin-bottom").unwrap_or(56.7));
                let has_h = m.child(STYLE, "header").is_some();
                let has_f = m.child(STYLE, "footer").is_some();
                let orient = if w > h { " w:orient=\"landscape\"" } else { "" };
                sect = format!(
                    "<w:pgSz w:w=\"{}\" w:h=\"{}\"{orient}/><w:pgMar w:top=\"{}\" w:right=\"{}\" w:bottom=\"{}\" w:left=\"{}\" w:header=\"{}\" w:footer=\"{}\" w:gutter=\"0\"/>",
                    tw(w),
                    tw(h),
                    tw(top + if has_h { extra(hh) } else { 0.0 }),
                    tw(g("fo:margin-right").unwrap_or(56.7)),
                    tw(bottom + if has_f { extra(fh) } else { 0.0 }),
                    tw(g("fo:margin-left").unwrap_or(56.7)),
                    tw(top),
                    tw(bottom)
                );
            }
            if let Some(h) = m.child(STYLE, "header") {
                let h = h.clone();
                header = Some(self.blocks(sp, &h, None));
            }
            if let Some(f) = m.child(STYLE, "footer") {
                let f = f.clone();
                footer = Some(self.blocks(sp, &f, None));
            }
        }
        (sect, header, footer)
    }
}

/// ODF text properties as Word's run properties.
fn rpr(pkg: &odf::Pkg, part: Part, tp: &Attrs, base: f64) -> String {
    let g = |k: &str| odf::get(tp, k);
    let mut r = String::new();
    let font = |k: &str| g(k).map(|n| odf::font_family(pkg, part, n));
    let (latin, ea, cs) = (font("style:font-name"), font("style:font-name-asian"), font("style:font-name-complex"));
    if latin.is_some() || ea.is_some() || cs.is_some() {
        r.push_str("<w:rFonts");
        if let Some(f) = &latin {
            let _ = write!(r, " w:ascii=\"{}\" w:hAnsi=\"{}\"", attr(f), attr(f));
        }
        if let Some(f) = &ea {
            let _ = write!(r, " w:eastAsia=\"{}\"", attr(f));
        }
        if let Some(f) = &cs {
            let _ = write!(r, " w:cs=\"{}\"", attr(f));
        }
        r.push_str("/>");
    }
    let bold = |v: Option<&str>| v.map(|w| w == "bold" || w.parse::<u32>().map(|n| n >= 600).unwrap_or(false)).unwrap_or(false);
    if bold(g("fo:font-weight")) {
        r.push_str("<w:b/>");
    } else if g("fo:font-weight").is_some() {
        r.push_str("<w:b w:val=\"0\"/>");
    }
    if matches!(g("fo:font-style"), Some("italic") | Some("oblique")) {
        r.push_str("<w:i/>");
    } else if g("fo:font-style").is_some() {
        r.push_str("<w:i w:val=\"0\"/>");
    }
    if g("fo:text-transform") == Some("uppercase") {
        r.push_str("<w:caps/>");
    }
    if g("fo:font-variant") == Some("small-caps") {
        r.push_str("<w:smallCaps/>");
    }
    if g("style:text-line-through-style").map(|s| s != "none").unwrap_or(false) {
        r.push_str(if g("style:text-line-through-type") == Some("double") { "<w:dstrike/>" } else { "<w:strike/>" });
    }
    if g("text:display") == Some("none") {
        r.push_str("<w:vanish/>");
    }
    if let Some(c) = g("fo:color").and_then(odf::hex) {
        let _ = write!(r, "<w:color w:val=\"{c}\"/>");
    }
    if let Some(s) = g("fo:font-size") {
        let pt = if let Some(p) = s.strip_suffix('%') { p.parse::<f64>().ok().map(|p| base * p / 100.0) } else { odf::to_pt(s) };
        if let Some(pt) = pt {
            let _ = write!(r, "<w:sz w:val=\"{}\"/><w:szCs w:val=\"{}\"/>", (pt * 2.0).round() as i64, (pt * 2.0).round() as i64);
        }
    }
    if let Some(c) = g("fo:background-color").and_then(odf::hex) {
        let _ = write!(r, "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{c}\"/>");
    }
    if let Some(u) = g("style:text-underline-style").filter(|u| *u != "none") {
        let val = if g("style:text-underline-type") == Some("double") {
            "double"
        } else {
            match u {
                "wave" => "wave",
                "dotted" => "dotted",
                "dash" => "dash",
                _ => "single",
            }
        };
        let _ = write!(r, "<w:u w:val=\"{val}\"/>");
    }
    if let Some(pos) = g("style:text-position") {
        let first = pos.split_whitespace().next().unwrap_or("");
        if first == "super" || first.trim_end_matches('%').parse::<f64>().map(|v| v > 0.0).unwrap_or(false) {
            r.push_str("<w:vertAlign w:val=\"superscript\"/>");
        } else if first == "sub" || first.trim_end_matches('%').parse::<f64>().map(|v| v < 0.0).unwrap_or(false) {
            r.push_str("<w:vertAlign w:val=\"subscript\"/>");
        }
    }
    r
}

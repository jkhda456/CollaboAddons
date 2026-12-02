//! RTF as .docx: paragraphs with their alignment, indents and spacing, runs with their look
//! (fonts, sizes, colours, bold, italic, underline, strike, super and subscript, highlight),
//! tables (cell widths), headers, footers, footnotes, pictures. For `docu convert` and rendering.

use super::{Cf, Para, Rtf};
use crate::xml::escape;
use crate::zip::Zip;
use crate::Result;
use std::fmt::Write;

fn attr(s: &str) -> String {
    let mut o = String::new();
    crate::xml::escape_attr(s, &mut o);
    o
}

impl Rtf {
    pub fn to_docx(&self) -> Result<Vec<u8>> {
        let mut media: Vec<(String, Vec<u8>)> = Vec::new();
        let mut body = String::new();
        let mut i = 0;
        let body_paras: Vec<usize> = (0..self.paras.len()).filter(|&k| self.paras[k].story == 0).collect();
        while i < body_paras.len() {
            let p = &self.paras[body_paras[i]];
            if let Some((t, _, _)) = p.cell {
                // The table's paragraphs, by row and cell.
                let mut j = i;
                while j < body_paras.len() && self.paras[body_paras[j]].cell.map(|c| c.0) == Some(t) {
                    j += 1;
                }
                body.push_str(&self.table_xml(t, &body_paras[i..j], &mut media));
                i = j;
                continue;
            }
            body.push_str(&self.para_xml(p, &mut media));
            i += 1;
        }
        if body.is_empty() {
            body.push_str("<w:p/>");
        }
        let mut headers: Vec<(String, String)> = Vec::new();
        let mut notes = String::new();
        let mut note_n = 0;
        for (si, (id, _)) in self.stories.iter().enumerate() {
            let content: String = self.paras.iter().filter(|p| p.story == si + 1).map(|p| self.para_xml(p, &mut media)).collect();
            if id.starts_with("hdr") && !headers.iter().any(|h| h.0.starts_with("header")) {
                headers.push(("header1".into(), content));
            } else if id.starts_with("ftr") && !headers.iter().any(|h| h.0.starts_with("footer")) {
                headers.push(("footer1".into(), content));
            } else if id.starts_with("fn") || id.starts_with("en") {
                note_n += 1;
                let refrun = "<w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:footnoteRef/></w:r>";
                let c = match content.find("<w:p>") {
                    Some(k) => {
                        let mut c = content.clone();
                        let at = c[k..].find("</w:pPr>").map(|x| k + x + 8).unwrap_or(k + 5);
                        c.insert_str(at, refrun);
                        c
                    }
                    None => format!("<w:p>{refrun}</w:p>"),
                };
                let _ = write!(notes, "<w:footnote w:id=\"{note_n}\">{c}</w:footnote>");
            }
        }
        let ns = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"";
        const H: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
        let mut z = Zip::new();
        let mut ct = String::from("<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/><Default Extension=\"emf\" ContentType=\"image/x-emf\"/><Default Extension=\"wmf\" ContentType=\"image/x-wmf\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>");
        let mut rels = String::from("<Relationship Id=\"rIdStyles\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>");
        let mut sect_refs = String::new();
        for (name, content) in &headers {
            let (tag, kind) = if name.starts_with("header") { ("hdr", "header") } else { ("ftr", "footer") };
            z.write(&format!("word/{name}.xml"), format!("{H}<w:{tag} {ns}>{}</w:{tag}>", if content.is_empty() { "<w:p/>" } else { content }).into_bytes());
            let _ = write!(ct, "<Override PartName=\"/word/{name}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}+xml\"/>");
            let _ = write!(rels, "<Relationship Id=\"rId{name}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}\" Target=\"{name}.xml\"/>");
            let _ = write!(sect_refs, "<w:{kind}Reference w:type=\"default\" r:id=\"rId{name}\"/>");
        }
        if note_n > 0 {
            z.write("word/footnotes.xml", format!("{H}<w:footnotes {ns}><w:footnote w:type=\"separator\" w:id=\"-1\"><w:p><w:r><w:separator/></w:r></w:p></w:footnote><w:footnote w:type=\"continuationSeparator\" w:id=\"0\"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:footnote>{notes}</w:footnotes>").into_bytes());
            ct.push_str("<Override PartName=\"/word/footnotes.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml\"/>");
            rels.push_str("<Relationship Id=\"rIdFootnotes\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes\" Target=\"footnotes.xml\"/>");
        }
        for (k, (name, bytes)) in media.iter().enumerate() {
            z.write(&format!("word/media/{name}"), bytes.clone());
            let _ = write!(rels, "<Relationship Id=\"rIdImg{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"media/{name}\"/>", k + 1);
        }
        let page = self.page();
        let _ = write!(body, "<w:sectPr>{sect_refs}{page}</w:sectPr>");
        let deff = self.fonts.iter().find(|f| !f.1.is_empty()).map(|f| f.1.clone()).unwrap_or_else(|| "Times New Roman".into());
        z.write("word/document.xml", format!("{H}<w:document {ns}><w:body>{body}</w:body></w:document>").into_bytes());
        z.write("word/styles.xml", format!("{H}<w:styles {ns}><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"{0}\" w:hAnsi=\"{0}\" w:eastAsia=\"{0}\"/><w:sz w:val=\"24\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style></w:styles>", attr(&deff)).into_bytes());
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

    /// The page from `\paperw`, `\paperh` and the margins (twips), Letter by default.
    fn page(&self) -> String {
        let toks = super::tokenize(&self.src);
        let get = |name: &str, def: i32| {
            toks.iter().find_map(|t| match &t.tok {
                super::Tok::Word(w, Some(a), _) if w == name => Some(*a),
                _ => None,
            })
            .unwrap_or(def)
        };
        format!(
            "<w:pgSz w:w=\"{}\" w:h=\"{}\"/><w:pgMar w:top=\"{}\" w:right=\"{}\" w:bottom=\"{}\" w:left=\"{}\" w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/>",
            get("paperw", 12240),
            get("paperh", 15840),
            get("margt", 1440),
            get("margr", 1800),
            get("margb", 1440),
            get("margl", 1800)
        )
    }

    fn para_xml(&self, p: &Para, media: &mut Vec<(String, Vec<u8>)>) -> String {
        let f = &p.pf;
        let mut ppr = String::new();
        if f.page_break {
            ppr.push_str("<w:pageBreakBefore/>");
        }
        if f.sb != 0 || f.sa != 0 || f.sl != 0 {
            let line = if f.sl == 0 {
                String::new()
            } else if f.slmult {
                format!(" w:line=\"{}\" w:lineRule=\"auto\"", f.sl.abs())
            } else if f.sl < 0 {
                format!(" w:line=\"{}\" w:lineRule=\"exact\"", -f.sl)
            } else {
                format!(" w:line=\"{}\" w:lineRule=\"atLeast\"", f.sl)
            };
            let _ = write!(ppr, "<w:spacing w:before=\"{}\" w:after=\"{}\"{line}/>", f.sb, f.sa);
        }
        if f.li != 0 || f.ri != 0 || f.fi != 0 {
            let first = if f.fi < 0 { format!(" w:hanging=\"{}\"", -f.fi) } else { format!(" w:firstLine=\"{}\"", f.fi) };
            let _ = write!(ppr, "<w:ind w:left=\"{}\" w:right=\"{}\"{first}/>", f.li, f.ri);
        }
        let jc = ["", "center", "right", "both"][f.align.min(3) as usize];
        if !jc.is_empty() {
            let _ = write!(ppr, "<w:jc w:val=\"{jc}\"/>");
        }
        let mut runs = String::new();
        let mut k = 0;
        while k < p.chars.len() {
            let cf = &p.chars[k].cf;
            if let Some(a) = &p.chars[k].atom {
                // A picture: [image N].
                if let Some(n) = a.strip_prefix("[image ").and_then(|x| x.strip_suffix(']')).and_then(|x| x.parse::<usize>().ok()) {
                    if let Some((kind, bytes, w, h)) = self.pictures.get(n - 1) {
                        media.push((format!("image{}.{kind}", media.len() + 1), bytes.clone()));
                        let id = media.len();
                        let (cx, cy) = ((*w as i64).max(1) * 635, (*h as i64).max(1) * 635);
                        let _ = write!(runs, "<w:r><w:drawing><wp:inline><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{id}\" name=\"Picture {id}\"/><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic><pic:nvPicPr><pic:cNvPr id=\"{id}\" name=\"Picture {id}\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed=\"rIdImg{id}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>");
                    }
                } else if a.starts_with("[^") {
                    // A note's reference: its number as superscript.
                    let _ = write!(runs, "<w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:t>{}</w:t></w:r>", escape(a.trim_start_matches("[^fn").trim_start_matches("[^en").trim_end_matches(']')));
                }
                k += 1;
                continue;
            }
            let mut j = k;
            let mut text = String::new();
            while j < p.chars.len() && p.chars[j].atom.is_none() && p.chars[j].cf == *cf {
                text.push(p.chars[j].c);
                j += 1;
            }
            let rpr = self.rpr(cf);
            let mut content = String::new();
            let mut buf = String::new();
            for c in text.chars() {
                match c {
                    '\t' | '\n' => {
                        if !buf.is_empty() {
                            let _ = write!(content, "<w:t xml:space=\"preserve\">{}</w:t>", escape(&buf));
                            buf.clear();
                        }
                        content.push_str(if c == '\t' { "<w:tab/>" } else { "<w:br/>" });
                    }
                    c => buf.push(c),
                }
            }
            if !buf.is_empty() {
                let _ = write!(content, "<w:t xml:space=\"preserve\">{}</w:t>", escape(&buf));
            }
            let _ = write!(runs, "<w:r>{}{content}</w:r>", if rpr.is_empty() { String::new() } else { format!("<w:rPr>{rpr}</w:rPr>") });
            k = j;
        }
        format!("<w:p>{}{runs}</w:p>", if ppr.is_empty() { String::new() } else { format!("<w:pPr>{ppr}</w:pPr>") })
    }

    fn rpr(&self, cf: &Cf) -> String {
        let mut r = String::new();
        if let Some(f) = self.fonts.iter().find(|f| f.0 == cf.f && !f.1.is_empty()) {
            let _ = write!(r, "<w:rFonts w:ascii=\"{0}\" w:hAnsi=\"{0}\" w:eastAsia=\"{0}\"/>", attr(&f.1));
        }
        if cf.b {
            r.push_str("<w:b/>");
        }
        if cf.i {
            r.push_str("<w:i/>");
        }
        if cf.caps {
            r.push_str("<w:caps/>");
        }
        if cf.strike {
            r.push_str("<w:strike/>");
        }
        if cf.hidden {
            r.push_str("<w:vanish/>");
        }
        if let Some(Some(c)) = self.colors.get(cf.cf as usize).filter(|_| cf.cf > 0) {
            let _ = write!(r, "<w:color w:val=\"{c}\"/>");
        }
        let _ = write!(r, "<w:sz w:val=\"{}\"/>", cf.fs);
        if let Some(Some(c)) = self.colors.get(cf.hl as usize).filter(|_| cf.hl > 0) {
            let _ = write!(r, "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{c}\"/>");
        }
        if cf.ul > 0 {
            let _ = write!(r, "<w:u w:val=\"{}\"/>", if cf.ul == 2 { "double" } else { "single" });
        }
        if cf.sup != 0 {
            let _ = write!(r, "<w:vertAlign w:val=\"{}\"/>", if cf.sup > 0 { "superscript" } else { "subscript" });
        }
        r
    }

    fn table_xml(&self, t: usize, paras: &[usize], media: &mut Vec<(String, Vec<u8>)>) -> String {
        let tab = &self.tables[t];
        let edges = &tab.widths;
        let mut widths: Vec<i32> = Vec::new();
        let mut last = 0;
        for e in edges {
            widths.push((e - last).max(200));
            last = *e;
        }
        if widths.is_empty() {
            widths = vec![2000; tab.cols.max(1)];
        }
        widths.resize(tab.cols.max(widths.len()), 2000);
        let mut x = String::from("<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/><w:tblBorders><w:top w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"000000\"/><w:left w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"000000\"/><w:bottom w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"000000\"/><w:right w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"000000\"/><w:insideH w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"000000\"/><w:insideV w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"000000\"/></w:tblBorders><w:tblLayout w:type=\"fixed\"/></w:tblPr><w:tblGrid>");
        for w in &widths {
            let _ = write!(x, "<w:gridCol w:w=\"{w}\"/>");
        }
        x.push_str("</w:tblGrid>");
        let rows = paras.iter().filter_map(|&k| self.paras[k].cell.map(|c| c.1)).max().map(|r| r + 1).unwrap_or(0);
        for r in 0..rows {
            x.push_str("<w:tr>");
            for c in 0..widths.len() {
                let mine: Vec<usize> = paras.iter().copied().filter(|&k| self.paras[k].cell.map(|x| x.1 == r && x.2 == c).unwrap_or(false)).collect();
                if mine.is_empty() && c >= tab.cols {
                    continue;
                }
                let inner: String = mine.iter().map(|&k| self.para_xml(&self.paras[k], media)).collect();
                let _ = write!(x, "<w:tc><w:tcPr><w:tcW w:w=\"{}\" w:type=\"dxa\"/></w:tcPr>{}</w:tc>", widths[c], if inner.is_empty() { "<w:p/>".to_string() } else { inner });
            }
            x.push_str("</w:tr>");
        }
        x.push_str("</w:tbl>");
        x
    }
}

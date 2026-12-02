//! An OpenDocument presentation as .pptx: the slide size, slides' backgrounds, frames and shapes
//! where they are (text with its look resolved from the presentation, paragraph and text styles;
//! bullets from the list styles), pictures, tables, groups. One master and a blank layout; the
//! look is written on the shapes. For `docu convert` and rendering.

use super::{is_shape, paras_in, text_holder, Odp};
use crate::odf::{self, Part};
use crate::odt::is_para;
use crate::xml::{escape, Element, Node, DRAW, FO, OFFICE, PRESENTATION, STYLE, SVG, TABLE, TEXT, XLINK};
use crate::zip::Zip;
use crate::Result;
use std::fmt::Write;

type Attrs = Vec<(String, String)>;

const HDR: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
const NS: &str = "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"";

fn attr(s: &str) -> String {
    let mut o = String::new();
    crate::xml::escape_attr(s, &mut o);
    o
}

fn emu(pt: f64) -> i64 {
    (pt * 12700.0).round() as i64
}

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
    d: &'a Odp,
    id: u32,
    media: Vec<(String, Vec<u8>)>,
    rels: String,
}

impl Odp {
    pub fn to_pptx(&self) -> Result<Vec<u8>> {
        let mut c = Conv { d: self, id: 1, media: Vec::new(), rels: String::new() };
        c.run()
    }
}

impl<'a> Conv<'a> {
    fn run(&mut self) -> Result<Vec<u8>> {
        let d = self.d;
        let pkg = &d.pkg;
        let (sw, sh) = self.slide_size();
        let mut z = Zip::new();
        let mut slide_list = String::new();
        let mut pres_rels = String::from("<Relationship Id=\"rIdMaster\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster\" Target=\"slideMasters/slideMaster1.xml\"/>");
        let mut ct = String::new();
        for (si, sp) in d.slides().into_iter().enumerate() {
            let page = pkg.at(Part::Content, &sp).unwrap().clone();
            self.rels = String::from("<Relationship Id=\"rIdL\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout\" Target=\"../slideLayouts/slideLayout1.xml\"/>");
            self.id = 1;
            let mut shapes = String::new();
            for c in page.elements().filter(|e| is_shape(e)) {
                shapes.push_str(&self.shape(c));
            }
            let bg = self.background(&page).map(|c| format!("<p:bg><p:bgPr><a:solidFill><a:srgbClr val=\"{c}\"/></a:solidFill><a:effectLst/></p:bgPr></p:bg>")).unwrap_or_default();
            let hidden = if page.attr_ns(PRESENTATION, "visibility") == Some("hidden") { " show=\"0\"" } else { "" };
            let n = si + 1;
            z.write(
                &format!("ppt/slides/slide{n}.xml"),
                format!("{HDR}<p:sld {NS}{hidden}><p:cSld>{bg}<p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>{shapes}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>").into_bytes(),
            );
            z.write(&format!("ppt/slides/_rels/slide{n}.xml.rels"), format!("{HDR}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{}</Relationships>", self.rels).into_bytes());
            let _ = write!(slide_list, "<p:sldId id=\"{}\" r:id=\"rIdS{n}\"/>", 255 + n);
            let _ = write!(pres_rels, "<Relationship Id=\"rIdS{n}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide\" Target=\"slides/slide{n}.xml\"/>");
            let _ = write!(ct, "<Override PartName=\"/ppt/slides/slide{n}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slide+xml\"/>");
        }
        for (name, bytes) in &self.media {
            z.write(&format!("ppt/media/{name}"), bytes.clone());
        }
        let tree0 = "<p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree>";
        z.write("ppt/slideMasters/slideMaster1.xml", format!("{HDR}<p:sldMaster {NS}><p:cSld>{tree0}</p:cSld><p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/><p:sldLayoutIdLst><p:sldLayoutId id=\"2147483649\" r:id=\"rIdL\"/></p:sldLayoutIdLst></p:sldMaster>").into_bytes());
        z.write("ppt/slideMasters/_rels/slideMaster1.xml.rels", format!("{HDR}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rIdL\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout\" Target=\"../slideLayouts/slideLayout1.xml\"/></Relationships>").into_bytes());
        z.write("ppt/slideLayouts/slideLayout1.xml", format!("{HDR}<p:sldLayout {NS}><p:cSld name=\"Blank\">{tree0}</p:cSld></p:sldLayout>").into_bytes());
        z.write("ppt/slideLayouts/_rels/slideLayout1.xml.rels", format!("{HDR}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rIdM\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster\" Target=\"../slideMasters/slideMaster1.xml\"/></Relationships>").into_bytes());
        z.write("ppt/presentation.xml", format!("{HDR}<p:presentation {NS}><p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" r:id=\"rIdMaster\"/></p:sldMasterIdLst><p:sldIdLst>{slide_list}</p:sldIdLst><p:sldSz cx=\"{}\" cy=\"{}\"/><p:notesSz cx=\"6858000\" cy=\"9144000\"/></p:presentation>", emu(sw), emu(sh)).into_bytes());
        z.write("ppt/_rels/presentation.xml.rels", format!("{HDR}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{pres_rels}</Relationships>").into_bytes());
        z.write("_rels/.rels", format!("{HDR}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"ppt/presentation.xml\"/></Relationships>").into_bytes());
        z.write("[Content_Types].xml", format!("{HDR}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/><Default Extension=\"jpg\" ContentType=\"image/jpeg\"/><Default Extension=\"gif\" ContentType=\"image/gif\"/><Default Extension=\"svg\" ContentType=\"image/svg+xml\"/><Default Extension=\"emf\" ContentType=\"image/x-emf\"/><Default Extension=\"wmf\" ContentType=\"image/x-wmf\"/><Default Extension=\"bmp\" ContentType=\"image/bmp\"/><Override PartName=\"/ppt/presentation.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml\"/><Override PartName=\"/ppt/slideMasters/slideMaster1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml\"/><Override PartName=\"/ppt/slideLayouts/slideLayout1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml\"/>{ct}</Types>").into_bytes());
        let mut ordered = Zip::new();
        for nm in ["[Content_Types].xml", "_rels/.rels"].iter().map(|s| s.to_string()).chain(z.names()) {
            if !ordered.contains(&nm) {
                ordered.write(&nm, z.read(&nm)?);
            }
        }
        ordered.save()
    }

    /// The page size of the first master page's layout, in points.
    fn slide_size(&self) -> (f64, f64) {
        let pkg = &self.d.pkg;
        let root = pkg.root(pkg.styles_part());
        let master = root.child(OFFICE, "master-styles").and_then(|m| m.elements().find(|e| e.is(STYLE, "master-page")));
        let layout = master.and_then(|m| m.attr_ns(STYLE, "page-layout-name")).and_then(|n| root.child(OFFICE, "automatic-styles")?.elements().find(|e| e.is(STYLE, "page-layout") && e.attr_ns(STYLE, "name") == Some(n)));
        let p = layout.and_then(|l| l.child(STYLE, "page-layout-properties"));
        let w = p.and_then(|p| p.attr_ns(FO, "page-width")).and_then(odf::to_pt).unwrap_or(720.0);
        let h = p.and_then(|p| p.attr_ns(FO, "page-height")).and_then(odf::to_pt).unwrap_or(405.0);
        (w, h)
    }

    /// A slide's background colour: its own page style's, else its master page's.
    fn background(&self, page: &Element) -> Option<String> {
        let pkg = &self.d.pkg;
        let fill = |st: Option<&str>, part: Part| -> Option<String> {
            let props = odf::resolved(pkg, part, "drawing-page", st, "drawing-page-properties");
            if odf::get(&props, "draw:fill") == Some("solid") {
                odf::get(&props, "draw:fill-color").and_then(odf::hex)
            } else {
                None
            }
        };
        fill(page.attr_ns(DRAW, "style-name"), Part::Content).or_else(|| {
            let mname = page.attr_ns(DRAW, "master-page-name")?;
            let root = pkg.root(pkg.styles_part());
            let m = root.child(OFFICE, "master-styles")?.elements().find(|e| e.is(STYLE, "master-page") && e.attr_ns(STYLE, "name") == Some(mname))?;
            fill(m.attr_ns(DRAW, "style-name"), pkg.styles_part())
        })
    }

    fn next_id(&mut self) -> u32 {
        self.id += 1;
        self.id
    }

    fn xfrm(e: &Element) -> String {
        let g = |k: &str| e.attr_ns(SVG, k).and_then(odf::to_pt);
        let (mut x, mut y) = (g("x").unwrap_or(0.0), g("y").unwrap_or(0.0));
        if let Some(t) = e.attr_ns(DRAW, "transform") {
            // translate (x y) of a rotated shape.
            if let Some(i) = t.find("translate") {
                let inner = &t[i + 9..];
                let inner = inner.trim_start().trim_start_matches('(');
                let inner = &inner[..inner.find(')').unwrap_or(inner.len())];
                let v: Vec<f64> = inner.split_whitespace().filter_map(odf::to_pt).collect();
                if v.len() == 2 {
                    x = v[0];
                    y = v[1];
                }
            }
        }
        format!("<a:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>", emu(x), emu(y), emu(g("width").unwrap_or(0.0)), emu(g("height").unwrap_or(0.0)))
    }

    /// The graphic look of a shape (fill and line).
    fn graphic(&self, e: &Element) -> (Attrs, String) {
        let pkg = &self.d.pkg;
        let gp = match (e.attr_ns(PRESENTATION, "style-name"), e.attr_ns(DRAW, "style-name")) {
            (Some(p), _) => odf::resolved(pkg, Part::Content, "presentation", Some(p), "graphic-properties"),
            (None, Some(s)) => odf::resolved(pkg, Part::Content, "graphic", Some(s), "graphic-properties"),
            _ => Vec::new(),
        };
        let mut sp = String::new();
        match odf::get(&gp, "draw:fill") {
            Some("solid") => {
                if let Some(c) = odf::get(&gp, "draw:fill-color").and_then(odf::hex) {
                    let _ = write!(sp, "<a:solidFill><a:srgbClr val=\"{c}\"/></a:solidFill>");
                }
            }
            _ => sp.push_str("<a:noFill/>"),
        }
        match odf::get(&gp, "draw:stroke") {
            Some("solid") | Some("dash") => {
                let w = odf::get(&gp, "svg:stroke-width").and_then(odf::to_pt).unwrap_or(0.75).max(0.25);
                let c = odf::get(&gp, "svg:stroke-color").and_then(odf::hex).unwrap_or_else(|| "3465A4".into());
                let _ = write!(sp, "<a:ln w=\"{}\"><a:solidFill><a:srgbClr val=\"{c}\"/></a:solidFill></a:ln>", emu(w));
            }
            _ => sp.push_str("<a:ln><a:noFill/></a:ln>"),
        }
        (gp, sp)
    }

    fn shape(&mut self, e: &Element) -> String {
        let name = e.attr_ns(DRAW, "name").unwrap_or("").to_string();
        if e.is(DRAW, "g") {
            let id = self.next_id();
            let mut inner = String::new();
            for c in e.elements().filter(|c| is_shape(c)) {
                inner.push_str(&self.shape(c));
            }
            // Children keep their page coordinates: the group's frame is the page's.
            return format!("<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"{id}\" name=\"{}\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr>{inner}</p:grpSp>", attr(&name));
        }
        if e.is(DRAW, "line") || e.is(DRAW, "connector") {
            let g = |k: &str| e.attr_ns(SVG, k).and_then(odf::to_pt).unwrap_or(0.0);
            let (x1, y1, x2, y2) = (g("x1"), g("y1"), g("x2"), g("y2"));
            let (_, sp) = self.graphic(e);
            let id = self.next_id();
            let flip = format!("{}{}", if x2 < x1 { " flipH=\"1\"" } else { "" }, if y2 < y1 { " flipV=\"1\"" } else { "" });
            let ln = sp.split_once("<a:ln").map(|(_, l)| format!("<a:ln{l}")).unwrap_or_default();
            return format!(
                "<p:cxnSp><p:nvCxnSpPr><p:cNvPr id=\"{id}\" name=\"{}\"/><p:cNvCxnSpPr/><p:nvPr/></p:nvCxnSpPr><p:spPr><a:xfrm{flip}><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm><a:prstGeom prst=\"line\"><a:avLst/></a:prstGeom>{ln}</p:spPr></p:cxnSp>",
                attr(&name),
                emu(x1.min(x2)),
                emu(y1.min(y2)),
                emu((x2 - x1).abs()),
                emu((y2 - y1).abs())
            );
        }
        // A picture.
        if e.is(DRAW, "frame") && e.child(DRAW, "text-box").is_none() && e.child(TABLE, "table").is_none() {
            let img = e.elements().filter(|c| c.is(DRAW, "image")).find_map(|i| {
                let href = i.attr_ns(XLINK, "href")?;
                let ext = href.rsplit('.').next()?.to_ascii_lowercase();
                if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "bmp" | "emf" | "wmf" | "svg") {
                    return None;
                }
                Some((self.d.pkg.read_entry(href)?, ext))
            });
            if let Some((bytes, ext)) = img {
                self.media.push((format!("image{}.{ext}", self.media.len() + 1), bytes));
                let k = self.media.len();
                let _ = write!(self.rels, "<Relationship Id=\"rIdImg{k}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"../media/image{k}.{ext}\"/>");
                let id = self.next_id();
                let descr = e.child(SVG, "desc").or(e.child(SVG, "title")).map(|d| format!(" descr=\"{}\"", attr(&d.text()))).unwrap_or_default();
                return format!(
                    "<p:pic><p:nvPicPr><p:cNvPr id=\"{id}\" name=\"{}\"{descr}/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed=\"rIdImg{k}\"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>",
                    attr(&name),
                    Self::xfrm(e)
                );
            }
            if e.elements().next().is_none() {
                return String::new();
            }
        }
        // A table.
        if let Some(t) = e.child(TABLE, "table") {
            return self.table(e, t);
        }
        // A text frame or a shape with text.
        let (gp, sp) = self.graphic(e);
        let prst = if e.is(DRAW, "ellipse") || e.is(DRAW, "circle") {
            "ellipse".to_string()
        } else if e.is(DRAW, "custom-shape") {
            let t = e.child(DRAW, "enhanced-geometry").and_then(|g| g.attr_ns(DRAW, "type")).unwrap_or("rect");
            match t {
                "rectangle" | "rect" | "ooxml-rect" => "rect".into(),
                "ellipse" | "ooxml-ellipse" => "ellipse".into(),
                "round-rectangle" | "ooxml-roundRect" => "roundRect".into(),
                t if t.starts_with("ooxml-") => t[6..].to_string(),
                _ => "rect".into(),
            }
        } else {
            "rect".into()
        };
        let body = self.text_body(e, &gp);
        let id = self.next_id();
        format!(
            "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{}<a:prstGeom prst=\"{prst}\"><a:avLst/></a:prstGeom>{sp}</p:spPr>{body}</p:sp>",
            attr(&name),
            Self::xfrm(e)
        )
    }

    /// The text of a frame or shape as a DrawingML text body.
    fn text_body(&mut self, e: &Element, gp: &Attrs) -> String {
        let Some(tb) = text_holder(e) else { return String::new() };
        let holder = crate::odf::at(e, &tb).unwrap();
        let paras = paras_in(holder);
        if paras.is_empty() {
            return String::new();
        }
        let pkg = &self.d.pkg;
        // The shape's text look: its presentation (or graphic) style, under the paragraph's.
        let base_t = match (e.attr_ns(PRESENTATION, "style-name"), e.attr_ns(DRAW, "style-name")) {
            (Some(p), _) => odf::resolved(pkg, Part::Content, "presentation", Some(p), "text-properties"),
            (None, Some(s)) => odf::resolved(pkg, Part::Content, "graphic", Some(s), "text-properties"),
            _ => Vec::new(),
        };
        let base_p = match (e.attr_ns(PRESENTATION, "style-name"), e.attr_ns(DRAW, "style-name")) {
            (Some(p), _) => odf::resolved(pkg, Part::Content, "presentation", Some(p), "paragraph-properties"),
            (None, Some(s)) => odf::resolved(pkg, Part::Content, "graphic", Some(s), "paragraph-properties"),
            _ => Vec::new(),
        };
        let ins = |k: &str, def: f64| odf::get(gp, k).or_else(|| odf::get(gp, "fo:padding")).and_then(odf::to_pt).unwrap_or(def);
        let anchor = match odf::get(gp, "draw:textarea-vertical-align") {
            Some("middle") => "ctr",
            Some("bottom") => "b",
            _ => "t",
        };
        let fit = if odf::get(gp, "style:shrink-to-fit") == Some("true") { "<a:normAutofit/>" } else { "" };
        let mut x = format!(
            "<p:txBody><a:bodyPr wrap=\"square\" lIns=\"{}\" tIns=\"{}\" rIns=\"{}\" bIns=\"{}\" anchor=\"{anchor}\">{fit}</a:bodyPr><a:lstStyle/>",
            emu(ins("fo:padding-left", 7.2)),
            emu(ins("fo:padding-top", 3.6)),
            emu(ins("fo:padding-right", 7.2)),
            emu(ins("fo:padding-bottom", 3.6))
        );
        for (path, level) in paras {
            let p = crate::odf::at(holder, &path).unwrap();
            x.push_str(&self.paragraph(p, level, &base_t, &base_p, holder, &path));
        }
        x.push_str("</p:txBody>");
        x
    }

    fn paragraph(&self, p: &Element, level: usize, base_t: &Attrs, base_p: &Attrs, holder: &Element, path: &[usize]) -> String {
        let pkg = &self.d.pkg;
        let st = p.attr_ns(TEXT, "style-name");
        let pp = overlay(base_p, &odf::resolved_with(pkg, Part::Content, "paragraph", st, "paragraph-properties", false));
        let tp = overlay(base_t, &odf::resolved_with(pkg, Part::Content, "paragraph", st, "text-properties", false));
        let mut ppr = String::new();
        let algn = match odf::get(&pp, "fo:text-align") {
            Some("center") => Some("ctr"),
            Some("end") | Some("right") => Some("r"),
            Some("justify") => Some("just"),
            _ => None,
        };
        let mut a = String::new();
        if let Some(al) = algn {
            let _ = write!(a, " algn=\"{al}\"");
        }
        if level > 1 {
            let _ = write!(a, " lvl=\"{}\"", (level - 1).min(8));
        }
        // Bullets from the list style of the list holding the paragraph.
        let bullet = if level > 0 { self.bullet(holder, path, level) } else { None };
        let (mar, indent) = match &bullet {
            Some((_, m, i)) => (Some(*m), Some(*i)),
            None => (odf::get(&pp, "fo:margin-left").and_then(odf::to_pt), odf::get(&pp, "fo:text-indent").and_then(odf::to_pt)),
        };
        if let Some(m) = mar {
            let _ = write!(a, " marL=\"{}\"", emu(m));
        }
        if let Some(i) = indent {
            let _ = write!(a, " indent=\"{}\"", emu(i));
        }
        if let Some(lh) = odf::get(&pp, "fo:line-height").and_then(|v| v.strip_suffix('%')).and_then(|v| v.parse::<f64>().ok()) {
            let _ = write!(ppr, "<a:lnSpc><a:spcPct val=\"{}\"/></a:lnSpc>", (lh * 1000.0) as i64);
        }
        if let Some(b) = odf::get(&pp, "fo:margin-top").and_then(odf::to_pt) {
            let _ = write!(ppr, "<a:spcBef><a:spcPts val=\"{}\"/></a:spcBef>", (b * 100.0) as i64);
        }
        if let Some(b) = odf::get(&pp, "fo:margin-bottom").and_then(odf::to_pt) {
            let _ = write!(ppr, "<a:spcAft><a:spcPts val=\"{}\"/></a:spcAft>", (b * 100.0) as i64);
        }
        match &bullet {
            Some((ch, _, _)) if !ch.is_empty() => {
                let _ = write!(ppr, "<a:buFont typeface=\"DejaVu Sans\"/><a:buChar char=\"{}\"/>", attr(ch));
            }
            _ => ppr.push_str("<a:buNone/>"),
        }
        let base_size = odf::get(&tp, "fo:font-size").and_then(odf::to_pt).unwrap_or(18.0);
        let mut runs = String::new();
        self.runs(p, &tp, base_size, &mut runs);
        let end = rpr(pkg, &tp, base_size, "a:endParaRPr");
        format!("<a:p><a:pPr{a}>{ppr}</a:pPr>{runs}{end}</a:p>")
    }

    /// The bullet of a list paragraph: (character, left margin, first-line indent) in points.
    fn bullet(&self, holder: &Element, path: &[usize], level: usize) -> Option<(String, f64, f64)> {
        // The outermost list on the way down names the style.
        let mut e = holder;
        let mut style = None;
        for &i in path {
            e = e.children.get(i)?.as_element()?;
            if e.is(TEXT, "list") && style.is_none() {
                style = e.attr_ns(TEXT, "style-name").map(str::to_string);
            }
        }
        let pkg = &self.d.pkg;
        let ls = style.and_then(|n| {
            [Part::Content, pkg.styles_part()].into_iter().find_map(|p| {
                ["automatic-styles", "styles"].into_iter().find_map(|h| pkg.root(p).child(OFFICE, h)?.elements().find(|x| x.is(TEXT, "list-style") && x.attr_ns(STYLE, "name") == Some(n.as_str())).cloned())
            })
        })?;
        let lvl = ls.elements().find(|x| x.attr_ns(TEXT, "level") == Some(level.to_string().as_str()))?;
        let ch = if lvl.is(TEXT, "list-level-style-bullet") { lvl.attr_ns(TEXT, "bullet-char").unwrap_or("•").to_string() } else { String::new() };
        let props = lvl.child(STYLE, "list-level-properties");
        let sb = props.and_then(|p| p.attr_ns(TEXT, "space-before")).and_then(odf::to_pt).unwrap_or(0.0);
        let mw = props.and_then(|p| p.attr_ns(TEXT, "min-label-width")).and_then(odf::to_pt).unwrap_or(18.0);
        Some((ch, sb + mw, -mw))
    }

    fn runs(&self, el: &Element, tp: &Attrs, base: f64, out: &mut String) {
        let pkg = &self.d.pkg;
        for n in &el.children {
            match n {
                Node::Text(t) => {
                    if !t.get().is_empty() {
                        let _ = write!(out, "<a:r>{}<a:t>{}</a:t></a:r>", rpr(pkg, tp, base, "a:rPr"), escape(t.get()));
                    }
                }
                Node::Element(e) => {
                    if e.is(TEXT, "span") || e.is(TEXT, "a") || e.is(TEXT, "meta") {
                        let own = e.attr_ns(TEXT, "style-name").map(|s| odf::resolved_with(pkg, Part::Content, "text", Some(s), "text-properties", false)).unwrap_or_default();
                        self.runs(e, &overlay(tp, &own), base, out);
                    } else if e.is(TEXT, "s") {
                        let c: usize = e.attr_ns(TEXT, "c").and_then(|v| v.parse().ok()).unwrap_or(1);
                        let _ = write!(out, "<a:r>{}<a:t>{}</a:t></a:r>", rpr(pkg, tp, base, "a:rPr"), " ".repeat(c));
                    } else if e.is(TEXT, "tab") {
                        let _ = write!(out, "<a:r>{}<a:t>\t</a:t></a:r>", rpr(pkg, tp, base, "a:rPr"));
                    } else if e.is(TEXT, "line-break") {
                        let _ = write!(out, "<a:br>{}</a:br>", rpr(pkg, tp, base, "a:rPr"));
                    } else if e.ns() == TEXT && !is_para(e) && !e.local().starts_with("bookmark") && e.local() != "soft-page-break" {
                        let t = e.text();
                        if !t.is_empty() {
                            let _ = write!(out, "<a:r>{}<a:t>{}</a:t></a:r>", rpr(pkg, tp, base, "a:rPr"), escape(&t));
                        }
                    }
                }
                Node::Other(_) => {}
            }
        }
    }

    fn table(&mut self, frame: &Element, t: &Element) -> String {
        let pkg = &self.d.pkg;
        let w = frame.attr_ns(SVG, "width").and_then(odf::to_pt).unwrap_or(400.0);
        let rows = odf::grid(t);
        let ncols = rows.iter().map(|r| r.cells.iter().map(|c| c.col + c.count).max().unwrap_or(0)).max().unwrap_or(1).max(1) as usize;
        let mut widths: Vec<f64> = Vec::new();
        for (p, _, count) in odf::columns(t) {
            let el = odf::at(t, &p).unwrap();
            let cw = el.attr_ns(TABLE, "style-name").and_then(|s| odf::find_style(pkg, Part::Content, "table-column", s)).and_then(|s| s.child(STYLE, "table-column-properties")).and_then(|p| p.attr_ns(STYLE, "column-width")).and_then(odf::to_pt);
            for _ in 0..count.min(64) {
                widths.push(cw.unwrap_or(w / ncols as f64));
            }
        }
        widths.resize(ncols, w / ncols as f64);
        let h = frame.attr_ns(SVG, "height").and_then(odf::to_pt).unwrap_or(40.0) / rows.iter().map(|r| r.count).sum::<u32>().max(1) as f64;
        let mut x = String::from("<a:tbl><a:tblPr firstRow=\"1\" bandRow=\"1\"/><a:tblGrid>");
        for cw in &widths {
            let _ = write!(x, "<a:gridCol w=\"{}\"/>", emu(*cw));
        }
        x.push_str("</a:tblGrid>");
        for r in &rows {
            let rowel = odf::at(t, &r.path).unwrap();
            let rdef = rowel.attr_ns(TABLE, "default-cell-style-name");
            for _ in 0..r.count.min(64) {
                let _ = write!(x, "<a:tr h=\"{}\">", emu(h));
                for c in &r.cells {
                    let cel = odf::at(rowel, &c.path).unwrap();
                    for _ in 0..c.count.min(64) {
                        if c.covered {
                            x.push_str("<a:tc hMerge=\"1\"><a:txBody><a:bodyPr/><a:lstStyle/><a:p/></a:txBody><a:tcPr/></a:tc>");
                            continue;
                        }
                        let cst = cel.attr_ns(TABLE, "style-name").or(rdef);
                        let gp = odf::resolved(pkg, Part::Content, "table-cell", cst, "graphic-properties");
                        let tp = odf::resolved(pkg, Part::Content, "table-cell", cst, "text-properties");
                        let mut body = String::from("<a:txBody><a:bodyPr/><a:lstStyle/>");
                        let paras = paras_in(cel);
                        if paras.is_empty() {
                            body.push_str("<a:p/>");
                        }
                        for (pp, level) in paras {
                            let p = odf::at(cel, &pp).unwrap();
                            body.push_str(&self.paragraph(p, level, &tp, &Vec::new(), cel, &pp));
                        }
                        body.push_str("</a:txBody>");
                        let fill = if odf::get(&gp, "draw:fill") == Some("solid") { odf::get(&gp, "draw:fill-color").and_then(odf::hex).map(|c| format!("<a:solidFill><a:srgbClr val=\"{c}\"/></a:solidFill>")).unwrap_or_default() } else { String::new() };
                        let span = if c.span.1 > 1 { format!(" gridSpan=\"{}\"", c.span.1) } else { String::new() };
                        let rspan = if c.span.0 > 1 { format!(" rowSpan=\"{}\"", c.span.0) } else { String::new() };
                        let line = "<a:lnL w=\"6350\"><a:solidFill><a:srgbClr val=\"FFFFFF\"/></a:solidFill></a:lnL><a:lnR w=\"6350\"><a:solidFill><a:srgbClr val=\"FFFFFF\"/></a:solidFill></a:lnR><a:lnT w=\"6350\"><a:solidFill><a:srgbClr val=\"FFFFFF\"/></a:solidFill></a:lnT><a:lnB w=\"6350\"><a:solidFill><a:srgbClr val=\"FFFFFF\"/></a:solidFill></a:lnB>";
                        let _ = write!(x, "<a:tc{span}{rspan}>{body}<a:tcPr>{line}{fill}</a:tcPr></a:tc>");
                    }
                }
                x.push_str("</a:tr>");
            }
        }
        x.push_str("</a:tbl>");
        let id = self.next_id();
        let name = frame.attr_ns(DRAW, "name").unwrap_or("Table");
        let xf = Self::xfrm(frame).replace("a:xfrm", "p:xfrm");
        format!("<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"{}\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>{xf}<a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\">{x}</a:graphicData></a:graphic></p:graphicFrame>", attr(name))
    }
}

/// ODF text properties as a DrawingML run's properties (`tag`: a:rPr or a:endParaRPr).
fn rpr(pkg: &odf::Pkg, tp: &Attrs, base: f64, tag: &str) -> String {
    let g = |k: &str| odf::get(tp, k);
    let mut a = String::new();
    let size = match g("fo:font-size") {
        Some(s) if s.ends_with('%') => s.trim_end_matches('%').parse::<f64>().ok().map(|p| base * p / 100.0),
        Some(s) => odf::to_pt(s),
        None => None,
    };
    if let Some(s) = size {
        let _ = write!(a, " sz=\"{}\"", (s * 100.0).round() as i64);
    }
    if g("fo:font-weight").map(|w| w == "bold" || w.parse::<u32>().map(|n| n >= 600).unwrap_or(false)).unwrap_or(false) {
        a.push_str(" b=\"1\"");
    }
    if matches!(g("fo:font-style"), Some("italic") | Some("oblique")) {
        a.push_str(" i=\"1\"");
    }
    if g("style:text-underline-style").map(|u| u != "none").unwrap_or(false) {
        a.push_str(" u=\"sng\"");
    }
    if g("style:text-line-through-style").map(|u| u != "none").unwrap_or(false) {
        a.push_str(" strike=\"sngStrike\"");
    }
    if let Some(pos) = g("style:text-position") {
        let first = pos.split_whitespace().next().unwrap_or("");
        if first == "super" {
            a.push_str(" baseline=\"30000\"");
        } else if first == "sub" {
            a.push_str(" baseline=\"-25000\"");
        } else if let Ok(v) = first.trim_end_matches('%').parse::<f64>() {
            if v != 0.0 {
                let _ = write!(a, " baseline=\"{}\"", (v * 1000.0) as i64);
            }
        }
    }
    let mut inner = String::new();
    if let Some(c) = g("fo:color").and_then(odf::hex) {
        let _ = write!(inner, "<a:solidFill><a:srgbClr val=\"{c}\"/></a:solidFill>");
    }
    if let Some(f) = g("style:font-name") {
        let _ = write!(inner, "<a:latin typeface=\"{}\"/>", attr(&odf::font_family(pkg, Part::Content, f)));
    }
    if let Some(f) = g("style:font-name-asian") {
        let _ = write!(inner, "<a:ea typeface=\"{}\"/>", attr(&odf::font_family(pkg, Part::Content, f)));
    }
    format!("<{tag} lang=\"en-US\"{a}>{inner}</{tag}>")
}

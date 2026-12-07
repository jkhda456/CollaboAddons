//! Opening a file as whatever document it is, and the operations every format answers to.

use crate::docx::Docx;
use crate::csv::Csv;
use crate::rtf::Rtf;
use crate::xlsb::Xlsb;
use crate::hwp::Hwp;
use crate::odp::Odp;
use crate::ods::Ods;
use crate::odt::Odt;
use crate::ppt::Ppt;
use crate::pptx::Pptx;
use crate::word97::Doc;
use crate::xls::Xls;
use crate::xlsx::Xlsx;
use crate::model::{Match, Outline};
use crate::opc::Package;
use crate::props::Props;
use crate::text::Finder;
use crate::zip::{self, Zip};
use crate::{err, Result};

pub enum AnyDoc {
    Docx(Docx),
    Xlsx(Xlsx),
    Pptx(Pptx),
    Xls(Xls),
    Ppt(Ppt),
    Doc(Doc),
    /// Hangul: .hwp, .hwpx (and HWP 3, HWPML), through rhwp.
    Hwp(Hwp),
    /// OpenDocument: .odt (.ott, .fodt), .ods (.ots, .fods), .odp (.otp, .fodp, .odg).
    Odt(Odt),
    Ods(Ods),
    Odp(Odp),
    /// Delimited text: .csv, .tsv, as a one-sheet workbook.
    Csv(Csv),
    /// Rich Text Format.
    Rtf(Rtf),
    /// Excel's binary workbook: read and converted, not edited.
    Xlsb(Xlsb),
}

pub const CFB_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

impl AnyDoc {
    pub fn open(path: &str) -> Result<AnyDoc> {
        let data = std::fs::read(path).map_err(|e| err(format!("{path}: {e}")))?;
        Self::from_bytes(data, path)
    }

    pub fn from_bytes(data: Vec<u8>, path: &str) -> Result<AnyDoc> {
        use rhwp::parser::FileFormat;
        if data.starts_with(b"{\\rtf") {
            return Ok(AnyDoc::Rtf(Rtf::open(data)?));
        }
        // Hangul's formats first: an HWPX package is a zip without OPC's content types.
        match rhwp::parser::detect_format(&data) {
            FileFormat::Hwpx | FileFormat::Hwp3 | FileFormat::Hml => return Ok(AnyDoc::Hwp(Hwp::open(&data, path)?)),
            FileFormat::DrmProtected => return Err(err(format!("{path}: protected by a DRM container (Fasoo, SoftCamp); not supported"))),
            _ => {}
        }
        if let Some(kind) = crate::odf::kind_of(&data) {
            let pkg = crate::odf::Pkg::open(data).map_err(|e| err(format!("{path}: {e}")))?;
            return Ok(match kind.as_str() {
                "text" => AnyDoc::Odt(Odt::open(pkg)?),
                "spreadsheet" => AnyDoc::Ods(Ods::open(pkg)?),
                "presentation" | "graphics" => AnyDoc::Odp(Odp::open(pkg)?),
                k => return Err(err(format!("{path}: an OpenDocument {k} file; docu takes text, spreadsheets and presentations"))),
            });
        }
        if zip::is_zip(&data) {
            let z = Zip::open(data)?;
            let pkg = Package::open(z)?;
            if Xlsb::is_xlsb(&pkg) {
                return Ok(AnyDoc::Xlsb(Xlsb::open(pkg)?));
            }
            if let Some(main) = pkg.main_part() {
                let ct = pkg.content_type(&main).unwrap_or_default();
                if ct.contains("wordprocessingml") || ct.contains("ms-word") {
                    return Ok(AnyDoc::Docx(Docx::open(pkg, &main)?));
                }
                if ct.contains("spreadsheetml") || ct.contains("ms-excel") {
                    return Ok(AnyDoc::Xlsx(Xlsx::open(pkg, &main)?));
                }
                if ct.contains("presentationml") || ct.contains("ms-powerpoint") {
                    return Ok(AnyDoc::Pptx(Pptx::open(pkg, &main)?));
                }
                return Err(err(format!("{path}: an OOXML package of a kind not supported yet ({ct})")));
            }
            return Err(err(format!("{path}: a zip archive, but not a document this tool knows")));
        }
        if data.starts_with(&CFB_MAGIC) {
            let c = crate::cfb::Cfb::open(&data)?;
            if c.stream("FileHeader").is_some() {
                return Ok(AnyDoc::Hwp(Hwp::open(&data, path)?));
            }
            if c.stream("EncryptedPackage").is_some() {
                return Err(err(format!("{path}: password-protected (encrypted); not supported")));
            }
            if c.stream("Workbook").is_some() || c.stream("Book").is_some() {
                return Ok(AnyDoc::Xls(Xls::open(c)?));
            }
            if c.stream("PowerPoint Document").is_some() {
                return Ok(AnyDoc::Ppt(Ppt::open(c)?));
            }
            if c.stream("WordDocument").is_some() {
                return Ok(AnyDoc::Doc(Doc::open(c)?));
            }
            return Err(err(format!("{path}: a binary (OLE) document of a kind not supported yet ({})", c.names().join(", "))));
        }
        if crate::csv::is_csv_path(path) {
            return Ok(AnyDoc::Csv(Csv::open(&data, path)?));
        }
        Err(err(format!("{path}: not a document this tool knows (docx, xlsx, pptx, doc, xls, ppt, hwp, hwpx, odt, ods, odp, rtf, csv)")))
    }

    pub fn kind(&self) -> &'static str {
        match self {
            AnyDoc::Docx(d) => d.kind,
            AnyDoc::Xlsx(d) => d.kind,
            AnyDoc::Pptx(d) => d.kind,
            AnyDoc::Xls(d) => d.kind,
            AnyDoc::Ppt(d) => d.kind,
            AnyDoc::Doc(d) => d.kind,
            AnyDoc::Hwp(d) => d.kind,
            AnyDoc::Odt(d) => d.kind,
            AnyDoc::Ods(d) => d.kind,
            AnyDoc::Odp(d) => d.kind,
            AnyDoc::Csv(d) => d.kind,
            AnyDoc::Rtf(d) => d.kind,
            AnyDoc::Xlsb(d) => d.kind,
        }
    }

    /// The content with addresses; `filter` limits it to some addresses (ranges for sheets).
    pub fn outline(&self, runs: bool, filter: &[String]) -> Result<Outline> {
        Ok(match self {
            AnyDoc::Docx(d) => filter_outline(d.outline(runs), filter),
            AnyDoc::Xlsx(d) => d.outline(runs, filter)?,
            AnyDoc::Pptx(d) => d.outline(runs, filter)?,
            AnyDoc::Xls(d) => d.outline(runs, filter)?,
            AnyDoc::Ppt(d) => d.outline(runs, filter)?,
            AnyDoc::Doc(d) => d.outline(runs, filter)?,
            AnyDoc::Hwp(d) => d.outline(runs, filter)?,
            AnyDoc::Odt(d) => d.outline(runs, filter)?,
            AnyDoc::Ods(d) => d.outline(runs, filter)?,
            AnyDoc::Odp(d) => d.outline(runs, filter)?,
            AnyDoc::Csv(d) => d.outline(runs, filter)?,
            AnyDoc::Rtf(d) => d.outline(runs, filter)?,
            AnyDoc::Xlsb(d) => d.outline(runs, filter)?,
        })
    }

    pub fn plain(&self) -> Result<String> {
        Ok(match self {
            AnyDoc::Xlsx(d) => d.plain(),
            AnyDoc::Xls(d) => d.plain(),
            AnyDoc::Ppt(d) => d.plain(),
            AnyDoc::Doc(d) => d.plain(),
            AnyDoc::Hwp(d) => d.plain(),
            AnyDoc::Odt(d) => d.plain(),
            AnyDoc::Ods(d) => d.plain(),
            AnyDoc::Odp(d) => d.plain(),
            AnyDoc::Csv(d) => d.plain(),
            AnyDoc::Rtf(d) => d.plain(),
            AnyDoc::Xlsb(d) => d.plain(),
            _ => {
                let mut s = String::new();
                self.outline(false, &[])?.plain(&mut s);
                s
            }
        })
    }

    pub fn find(&self, f: &Finder, scope: Option<&str>, formulas: bool) -> Result<Vec<Match>> {
        match self {
            AnyDoc::Docx(d) => d.find(f, scope),
            AnyDoc::Xlsx(d) => d.find(f, scope, formulas),
            AnyDoc::Pptx(d) => d.find(f, scope),
            AnyDoc::Xls(d) => d.find(f, scope, formulas),
            AnyDoc::Ppt(d) => d.find(f, scope),
            AnyDoc::Doc(d) => d.find(f, scope),
            AnyDoc::Hwp(d) => d.find(f, scope),
            AnyDoc::Odt(d) => d.find(f, scope),
            AnyDoc::Ods(d) => d.find(f, scope, formulas),
            AnyDoc::Odp(d) => d.find(f, scope),
            AnyDoc::Csv(d) => d.find(f, scope),
            AnyDoc::Rtf(d) => d.find(f, scope),
            AnyDoc::Xlsb(d) => d.find(f, scope, formulas),
        }
    }

    pub fn replace(&mut self, f: &Finder, with: &str, scope: Option<&str>, nth: Option<usize>, formulas: bool) -> Result<Vec<String>> {
        match self {
            AnyDoc::Docx(d) => d.replace(f, with, scope, nth),
            AnyDoc::Xlsx(d) => d.replace(f, with, scope, nth, formulas),
            AnyDoc::Pptx(d) => d.replace(f, with, scope, nth),
            AnyDoc::Xls(d) => d.replace(f, with, scope, nth),
            AnyDoc::Ppt(d) => d.replace(f, with, scope, nth),
            AnyDoc::Doc(d) => d.replace(f, with, scope, nth),
            AnyDoc::Hwp(d) => d.replace(f, with, scope, nth),
            AnyDoc::Odt(d) => d.replace(f, with, scope, nth),
            AnyDoc::Ods(d) => d.replace(f, with, scope, nth, formulas),
            AnyDoc::Odp(d) => d.replace(f, with, scope, nth),
            AnyDoc::Csv(d) => d.replace(f, with, scope, nth),
            AnyDoc::Rtf(d) => d.replace(f, with, scope, nth),
            AnyDoc::Xlsb(_) => Err(err("an .xlsb workbook is read here, not edited: docu convert it to .xlsx and edit that")),
        }
    }

    /// Where the last `replace` left matches as they were (in fields: slide and page numbers,
    /// dates).
    pub fn left(&self) -> &[String] {
        match self {
            AnyDoc::Docx(d) => &d.left,
            AnyDoc::Pptx(d) => &d.left,
            _ => &[],
        }
    }

    pub fn set(&mut self, addr: &str, value: &str) -> Result<String> {
        match self {
            AnyDoc::Docx(d) => d.set_text(addr, value),
            AnyDoc::Xlsx(d) => d.set(addr, value),
            AnyDoc::Pptx(d) => d.set_text(addr, value),
            AnyDoc::Xls(d) => d.set(addr, value),
            AnyDoc::Ppt(d) => d.set_text(addr, value),
            AnyDoc::Doc(d) => d.set_text(addr, value),
            AnyDoc::Hwp(d) => d.set_text(addr, value),
            AnyDoc::Odt(d) => d.set_text(addr, value),
            AnyDoc::Ods(d) => d.set(addr, value),
            AnyDoc::Odp(d) => d.set_text(addr, value),
            AnyDoc::Csv(d) => d.set(addr, value),
            AnyDoc::Rtf(d) => d.set_text(addr, value),
            AnyDoc::Xlsb(_) => Err(err("an .xlsb workbook is read here, not edited: docu convert it to .xlsx and edit that")),
        }
    }

    /// The value of a theme color (`accent1`, `tx1`) in this document's theme, for formats that
    /// write colors as values.
    pub fn theme_color(&self, name: &str) -> Option<String> {
        // Without a theme of their own Word and Excel use Office's.
        let office = || {
            let v = match name {
                "tx1" | "dk1" => "000000",
                "bg1" | "lt1" => "FFFFFF",
                "tx2" | "dk2" => "44546A",
                "bg2" | "lt2" => "E7E6E6",
                "accent1" => "4472C4",
                "accent2" => "ED7D31",
                "accent3" => "A5A5A5",
                "accent4" => "FFC000",
                "accent5" => "5B9BD5",
                "accent6" => "70AD47",
                "hlink" => "0563C1",
                "folHlink" => "954F72",
                _ => return None,
            };
            Some(v.to_string())
        };
        let (pkg, part) = match self {
            AnyDoc::Docx(d) => match d.rels.first_part("theme") {
                Some(t) => (&d.pkg, t),
                None => return office(),
            },
            AnyDoc::Xlsx(d) => match d.wb_rels.first_part("theme") {
                Some(t) => (&d.pkg, t),
                None => return office(),
            },
            AnyDoc::Pptx(d) => {
                let master = d.pres_rels.first_part("slideMaster")?;
                (&d.pkg, d.pkg.rels(&master).ok()?.first_part("theme")?)
            }
            _ => return None,
        };
        let doc = pkg.xml(&part).ok()?;
        let scheme = doc.root.child(crate::xml::A, "themeElements")?.child(crate::xml::A, "clrScheme")?;
        // Text and background colors as Word and Excel map them.
        let key = match name {
            "tx1" => "dk1",
            "tx2" => "dk2",
            "bg1" => "lt1",
            "bg2" => "lt2",
            n => n,
        };
        let c = scheme.elements().find(|e| e.local() == key)?;
        let hex = c.elements().find_map(|x| match x.local() {
            "srgbClr" => x.attr_ns(crate::xml::NONE, "val").map(|v| v.to_ascii_uppercase()),
            "sysClr" => x.attr_ns(crate::xml::NONE, "lastClr").map(|v| v.to_ascii_uppercase()),
            _ => None,
        });
        hex
    }

    /// Props with theme colors made values, unless the format keeps them as theme colors.
    fn theme_props(&self, props: &Props) -> Result<Option<Props>> {
        if !props.has_theme_colors() || matches!(self, AnyDoc::Pptx(_)) {
            return Ok(None);
        }
        let mut p = props.clone();
        p.resolve_theme(&|n| self.theme_color(n))?;
        Ok(Some(p))
    }

    pub fn style(&mut self, addr: &str, props: &Props, matching: Option<(&Finder, Option<usize>)>) -> Result<Vec<String>> {
        let resolved = self.theme_props(props)?;
        let props = resolved.as_ref().unwrap_or(props);
        match self {
            AnyDoc::Docx(d) => d.style(addr, props, matching),
            AnyDoc::Xlsx(d) => d.style(addr, props, matching),
            AnyDoc::Pptx(d) => d.style(addr, props, matching),
            AnyDoc::Xls(_) => Err(err("styles in .xls files are not changed by this tool yet (convert to .xlsx)")),
            AnyDoc::Ppt(d) => d.style(addr, props, matching),
            AnyDoc::Doc(d) => d.style(addr, props, matching),
            AnyDoc::Hwp(d) => d.style(addr, props, matching),
            AnyDoc::Odt(d) => d.style(addr, props, matching),
            AnyDoc::Ods(d) => d.style(addr, props, matching),
            AnyDoc::Odp(d) => d.style(addr, props, matching),
            AnyDoc::Csv(_) => {
                let _ = (addr, props, matching);
                Err(err("a delimited text file has no formatting (docu convert it to .xlsx)"))
            }
            AnyDoc::Rtf(d) => d.style(addr, props, matching),
            AnyDoc::Xlsb(_) => Err(err("an .xlsb workbook is read here, not edited: docu convert it to .xlsx and edit that")),
        }
    }

    pub fn insert(&mut self, addr: &str, after: bool, text: &str, props: Option<&Props>, count: usize) -> Result<Vec<String>> {
        let resolved = match props {
            Some(p) => self.theme_props(p)?,
            None => None,
        };
        let props = resolved.as_ref().or(props);
        match self {
            AnyDoc::Docx(d) => d.insert(addr, after, text, props),
            AnyDoc::Xlsx(d) => d.insert(addr, after, text, count),
            AnyDoc::Pptx(d) => d.insert(addr, after, text, props),
            AnyDoc::Xls(_) => Err(err("inserting rows in .xls files is not supported yet")),
            AnyDoc::Ppt(_) => Err(err("inserting into .ppt files is not supported (set or replace text instead)")),
            AnyDoc::Doc(d) => d.insert(addr, after, text),
            AnyDoc::Hwp(d) => d.insert(addr, after, text, props),
            AnyDoc::Odt(d) => d.insert(addr, after, text, props),
            AnyDoc::Ods(d) => d.insert(addr, after, text, count),
            AnyDoc::Odp(d) => d.insert(addr, after, text, props),
            AnyDoc::Csv(d) => d.insert(addr, after, text, count),
            AnyDoc::Rtf(d) => d.insert(addr, after, text, props),
            AnyDoc::Xlsb(_) => Err(err("an .xlsb workbook is read here, not edited: docu convert it to .xlsx and edit that")),
        }
    }

    pub fn delete(&mut self, addr: &str) -> Result<String> {
        match self {
            AnyDoc::Docx(d) => d.delete(addr),
            AnyDoc::Xlsx(d) => d.delete(addr),
            AnyDoc::Pptx(d) => d.delete(addr),
            AnyDoc::Xls(d) => d.delete(addr),
            AnyDoc::Ppt(d) => d.delete(addr),
            AnyDoc::Doc(d) => d.delete(addr),
            AnyDoc::Hwp(d) => d.delete(addr),
            AnyDoc::Odt(d) => d.delete(addr),
            AnyDoc::Ods(d) => d.delete(addr),
            AnyDoc::Odp(d) => d.delete(addr),
            AnyDoc::Csv(d) => d.delete(addr),
            AnyDoc::Rtf(d) => d.delete(addr),
            AnyDoc::Xlsb(_) => Err(err("an .xlsb workbook is read here, not edited: docu convert it to .xlsx and edit that")),
        }
    }

    pub fn insert_table(&mut self, addr: &str, after: bool, rows: &[Vec<String>], header: bool) -> Result<String> {
        match self {
            AnyDoc::Docx(d) => d.insert_table(addr, after, rows, header),
            AnyDoc::Hwp(d) => d.insert_table(addr, after, rows, header),
            AnyDoc::Odt(d) => d.insert_table(addr, after, rows, header),
            _ => Err(err("table is for documents (in a sheet, set a range: docu set FILE A1 \"a|b;c|d\")")),
        }
    }

    pub fn recalc(&mut self) -> Result<(usize, Vec<String>)> {
        match self {
            AnyDoc::Xlsx(d) => {
                let n = d.recalc(true);
                Ok((n, std::mem::take(&mut d.warnings)))
            }
            AnyDoc::Xls(d) => {
                let n = d.recalc(true);
                Ok((n, std::mem::take(&mut d.warnings)))
            }
            AnyDoc::Ods(d) => {
                let n = d.recalc(true);
                Ok((n, std::mem::take(&mut d.warnings)))
            }
            _ => Err(err("recalc is for workbooks")),
        }
    }

    pub fn warnings(&mut self) -> Vec<String> {
        match self {
            AnyDoc::Xlsx(d) => std::mem::take(&mut d.warnings),
            AnyDoc::Xls(d) => std::mem::take(&mut d.warnings),
            AnyDoc::Docx(d) => std::mem::take(&mut d.warnings),
            AnyDoc::Hwp(d) => std::mem::take(&mut d.warnings),
            AnyDoc::Odt(d) => std::mem::take(&mut d.warnings),
            AnyDoc::Ods(d) => std::mem::take(&mut d.warnings),
            AnyDoc::Odp(d) => std::mem::take(&mut d.warnings),
            AnyDoc::Csv(d) => std::mem::take(&mut d.warnings),
            AnyDoc::Rtf(d) => std::mem::take(&mut d.warnings),
            AnyDoc::Xlsb(d) => std::mem::take(&mut d.warnings),
            _ => Vec::new(),
        }
    }

    pub fn save(&mut self) -> Result<Vec<u8>> {
        match self {
            AnyDoc::Docx(d) => d.save(),
            AnyDoc::Xlsx(d) => d.save(),
            AnyDoc::Pptx(d) => d.save(),
            AnyDoc::Xls(d) => d.save(),
            AnyDoc::Ppt(d) => d.save(),
            AnyDoc::Doc(d) => d.save(),
            AnyDoc::Hwp(d) => d.save(),
            AnyDoc::Odt(d) => d.save(),
            AnyDoc::Ods(d) => d.save(),
            AnyDoc::Odp(d) => d.save(),
            AnyDoc::Csv(d) => d.save(),
            AnyDoc::Rtf(d) => d.save(),
            AnyDoc::Xlsb(_) => Err(err("an .xlsb workbook is read here, not edited: docu convert it to .xlsx and edit that")),
        }
    }
}

/// Keeps the items an address list names (and what is inside them).
pub fn filter_outline(o: Outline, addrs: &[String]) -> Outline {
    if addrs.is_empty() {
        return o;
    }
    let keep = |addr: &str| {
        addrs.iter().any(|a| {
            addr == a || addr.starts_with(&format!("{a}.")) || {
                if let (Some(n), Some((x, y))) = (addr.strip_prefix('p').and_then(|n| n.parse::<usize>().ok()), a.strip_prefix('p').and_then(|r| r.split_once('-'))) {
                    matches!((x.parse::<usize>(), y.parse::<usize>()), (Ok(x), Ok(y)) if n >= x && n <= y)
                } else {
                    false
                }
            }
        })
    };
    Outline { items: o.items.into_iter().filter(|it| keep(&it.addr) || it.place.as_deref().map(|p| keep(p)).unwrap_or(false)).collect() }
}

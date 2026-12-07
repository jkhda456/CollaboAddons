//! docu: office documents on the command line, edited in place and in part.

mod doc;
mod biff;
mod blank;
mod cfb;
mod chart_edit;
mod csv;
mod convert;
mod dml;
mod docx;
mod emf;
mod formula;
mod hwp;
mod model;
mod numfmt;
mod odf;
mod odp;
mod ods;
mod odt;
mod opc;
mod ppt;
mod ppt_pptx;
mod picture;
mod pptx;
#[cfg(feature = "render")]
mod render;
mod props;
mod rtf;
mod text;
#[cfg(feature = "render")]
mod web;
mod word97;
mod word97_docx;
mod xls;
mod xlsx;
mod xlsx_ops;
mod xlsb;
mod xml;
mod zip;

use doc::AnyDoc;
use props::Props;
use serde_json::json;
use std::io::{Read, Write};
use text::Finder;

#[derive(Debug)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

pub fn err(s: impl Into<String>) -> Error {
    Error(s.into())
}

const VERSION: &str = env!("CARGO_PKG_VERSION");

const USAGE: &str = "\
docu — read, edit, create and render Word, Excel, PowerPoint, OpenDocument, Hangul, RTF and CSV
files (docx xlsx pptx, old doc xls ppt, odt ods odp, hwp hwpx, rtf, csv tsv; xlsb read) in place,
changing only what you name.

usage: docu COMMAND FILE [ARGS] [OPTIONS]      (also c-docu, collabo-docu)

read
  info FILE                      format, parts, counts
  read FILE [ADDR...] [--runs]   the content with an address for each piece; --runs shows each
                                 run's formatting; --json for the same as data
  text FILE                      plain text
  find FILE PATTERN [--look]     where text occurs: address, character range, context; --look
                                 adds what it looks like there (and the shape it is in)
  look FILE [ADDR...]            the style: with no ADDR the file's at a glance (theme colors and
                                 fonts, layouts, the text and shape looks most used, Word's styles,
                                 cell formats, with where); with ADDR each thing's effective look
                                 as `style` properties (font=... size=... color=accent1 ...)
  html FILE [ADDR...] [--css]    slides, a Word document or a cell range as HTML and CSS to edit: shapes
                                 placed absolutely, the theme as var(--accent1) var(--font-major),
                                 looks as classes named after their shapes; -o OUT.html (pictures
                                 in OUT_media/), --css the style sheet alone
  layout PAGE.html [W H]         where each box of a page goes, as a browser lays it out (check a
                                 page before insert --html; --json)

edit (in place; -o OUT writes a copy instead, --dry-run writes nothing)
  replace FILE OLD NEW           replace text wherever it is (across runs), keeping its formatting
                                 --in ADDR  --nth N  --expect N  -i -w --regex ($1 in NEW)
  set FILE ADDR TEXT             the whole text of a paragraph, shape, cell or range; a cell
                                 takes numbers, TRUE, dates, =formulas; a range \"a|b;c|d\"
  style FILE ADDR PROP...        formatting: bold color=red size=14pt align=center fill=#FFF2CC
                                 --match TEXT (--nth N) styles only that text; --like SRC gives
                                 ADDR the look SRC has (a shape, paragraph or cell)
  insert FILE ADDR TEXT [PROP..] new paragraph(s) after ADDR (--before), one per line, --like SRC
                                 in SRC's look; a row address (t1.r2, Sheet1!3:3, B:B) inserts
                                 rows/columns
  insert FILE ADDR --html PAGE   a page (an .html file, - or the markup) laid out as a browser does
                                 (flexbox, grid, …) and made into the document's own objects:
                                 shapes on slide s5 (s5.sh2: in that shape's box; x= y= w= h=),
                                 Word paragraphs, lists, tables after p7, cells from Sheet1!B2;
                                 data-ph=\"title\" fills a placeholder, data-like=\"s3.sh4\" copies a
                                 shape, data-group groups; several <section class=\"slide\">: slides
  set FILE SLIDE --html PAGE     the slide's shapes replaced by the page's (docu html, edited, back)
  delete FILE ADDR...            paragraphs, characters (p3[0:5]), tables, rows, shapes, slides,
                                 rows/columns of a sheet (Sheet1!4:6), cell contents
  table FILE ADDR ROWS           new Word table after paragraph ADDR: \"a|b;c|d\" or a CSV file
  image FILE ADDR IMAGE [PROP..] a picture (PNG, JPEG, GIF, BMP, TIFF, EMF): after a paragraph,
                                 on a slide (s2), at a cell (Sheet1!B3); w= h= x= y= alt= name=;
                                 on a picture shape (s2.sh4) or with --replace (Word), swaps it
  textbox FILE SLIDE TEXT [PROP] a text box on a slide: x= y= w= h= size= color= ...;
                                 --like SHAPE: a copy of that shape with TEXT (its fill, outline,
                                 shadow, text looks)
  copy FILE SHAPE... SLIDE [x= y=]  shapes onto a slide as they look (s3.sh4-7, 's3.sh[card-01]';
                                 pictures, charts, tables too); x= y= moves them together
  chart FILE ADDR [title T|data TABLE]  a chart's series and the cells they read; its title;
                                 its data (Word, PowerPoint): \"Category|S1|S2;Q1|10|12;Q2|11|14\"
                                 (in a workbook, set the cells: the chart follows)
  slide FILE list|add [AFTER] [--layout NAME] [--title T]|dup N|delete N|move N TO|hide N|show N
  sheet FILE list|add NAME [AFTER]|rename OLD NEW|delete NAME|hide NAME|show NAME
  recalc FILE                    recalculate every formula of a workbook (edits do this too)
  batch FILE [SCRIPT]            several edits, one per line (or -e 'CMD ARGS' ...), saved once

make
  new FILE.docx|xlsx|pptx|hwp|hwpx [TEXT [SUBTITLE]]   an empty document with the usual styles,
                                 a workbook with Sheet1, or a deck with a title slide (16:9)
  new FILE --like OTHER [--slides 1,4,4,9]  a deck with OTHER's theme, masters and layouts and
                                 copies of the slides named, in that order (none: no slides); a
                                 .docx with OTHER's styles, page setup, headers and footers
  convert FILE OUT               doc/odt/rtf → docx, xls/ods/xlsb/csv → xlsx, ppt/odp → pptx,
                                 hwp ↔ hwpx; any → pdf png svg html txt md json (csv from sheets)
  render FILE -o OUT.pdf|png|svg|html  lay it out as Office would: --pages 1,3-5  --ppi 96; several
                                 pages to PNG/SVG make OUT-1.png, OUT-2.png ... (or OUT-{p}.png);
                                 HTML is one file to open in a browser: the pages as they look,
                                 their text to select and search (docu html: HTML to edit)

addresses
  Word        p3  p3-7  p3[2:9] (characters 2..8)  t1  t1.r2  t1.r2.c3  t1.r2.c3.p1
              hdr1.p1  ftr1.p1  fn2.p1 (footnote 2)  en1  cmt0 (comment 0)  body
  Excel       Sheet1!B3  B3 (first sheet)  'My sheet'!A1:C9  Sheet1!B:B  Sheet1!3:5  Sheet1
  PowerPoint  s2  s2.sh3 (shape 3)  s2.sh3.p1  s2.sh3.sh1 (in a group)  s2.sh3.r1.c2 (table)
              s2.notes  s2.sh[Title 1] (by name)
              layout[NAME].sh2.p1  master.sh1.p1: text a layout or master draws on its slides
              (read and find list it; replace --in 'layout[NAME]' changes it)
  .doc        p3  hdr.p1  fn.p1  txbx.p2;  .ppt  s1.sh2.p1  s1.notes;  .xls  as Excel
  .hwp .hwpx  as Word: p3  t1.r2.c3  hdr1.p1  ftr1.p1  fn1.p1  en1.p1  field[NAME]
  .odt .ods .odp  as Word, Excel and PowerPoint (comments cmt1, endnotes en1)
  .rtf as Word (p3, t1.r2.c3, hdr1.p1, fn1.p1);  .csv .tsv as one sheet named after the file
Colors: #RRGGBB, names (red, navy), or the theme's: accent1-6 tx1 tx2 bg1 bg2 (in HTML pages
var(--accent1) …, which stay theme colors).
Text: \\t is a tab. Setting one paragraph, \\n is a line break and a blank line (\\n\\n) starts
another paragraph; inserting, or setting a shape, cell or notes, each line is a paragraph.

`docu help style` lists the properties; `docu help formulas` the functions.";

struct Args {
    pos: Vec<String>,
    flags: Vec<(String, Option<String>)>,
}

const VALUE_FLAGS: &[&str] = &["-o", "--out", "--in", "--nth", "--expect", "--match", "-e", "--pages", "--dpi", "--format", "--sheet", "--like", "--count", "--layout", "--title", "--ppi", "--slides", "--html"];
const BOOL_FLAGS: &[&str] = &["--force", "-f", "--replace", "--regex", "-r", "-i", "--ignore-case", "-w", "--word", "--json", "--dry-run", "-n", "--before", "--after", "--runs", "--look", "--all", "--header", "--plain", "-q", "--quiet", "--help", "-h", "--formulas", "--typst", "--css"];

impl Args {
    fn parse(v: &[String]) -> Result<Args> {
        let mut pos = Vec::new();
        let mut flags = Vec::new();
        let mut i = 0;
        let mut only_pos = false;
        while i < v.len() {
            let a = &v[i];
            i += 1;
            if only_pos || !a.starts_with('-') || a == "-" || a.parse::<f64>().is_ok() {
                pos.push(a.clone());
                continue;
            }
            if a == "--" {
                only_pos = true;
                continue;
            }
            let (name, inline) = match a.split_once('=') {
                Some((n, v)) if n.starts_with("--") => (n.to_string(), Some(v.to_string())),
                _ => (a.clone(), None),
            };
            if VALUE_FLAGS.contains(&name.as_str()) {
                let val = match inline {
                    Some(v) => v,
                    None => {
                        let v2 = v.get(i).cloned().ok_or_else(|| err(format!("{name} needs a value")))?;
                        i += 1;
                        v2
                    }
                };
                flags.push((name, Some(val)));
            } else if BOOL_FLAGS.contains(&name.as_str()) {
                flags.push((name, None));
            } else {
                return Err(err(format!("unknown option {a} (docu help)")));
            }
        }
        Ok(Args { pos, flags })
    }
    fn has(&self, names: &[&str]) -> bool {
        self.flags.iter().any(|(n, _)| names.contains(&n.as_str()))
    }
    fn get(&self, names: &[&str]) -> Option<&str> {
        self.flags.iter().rev().find(|(n, _)| names.contains(&n.as_str())).and_then(|(_, v)| v.as_deref())
    }
    fn all(&self, names: &[&str]) -> Vec<String> {
        self.flags.iter().filter(|(n, _)| names.contains(&n.as_str())).filter_map(|(_, v)| v.clone()).collect()
    }
    fn num(&self, names: &[&str]) -> Result<Option<usize>> {
        self.get(names).map(|v| v.parse().map_err(|_| err(format!("{} needs a number", names[0])))).transpose()
    }
    fn need(&self, i: usize, what: &str) -> Result<&str> {
        self.pos.get(i).map(|s| s.as_str()).ok_or_else(|| err(format!("missing {what}")))
    }
}

fn finder(a: &Args, pattern: &str) -> Result<Finder> {
    let regex = a.has(&["--regex", "-r"]);
    let pat = if regex { pattern.to_string() } else { text::unescape(pattern) };
    Finder::new(&pat, regex, a.has(&["-i", "--ignore-case"]), a.has(&["-w", "--word"]))
}

/// What a command did to the document, for the report.
struct Outcome {
    lines: Vec<String>,
    json: serde_json::Value,
    changed: bool,
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let code = match run(&argv) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("docu: {e}");
            1
        }
    };
    let _ = std::io::stdout().flush();
    std::process::exit(code);
}

fn run(argv: &[String]) -> Result<i32> {
    let Some(cmd) = argv.first() else {
        println!("{USAGE}");
        return Ok(2);
    };
    let rest = &argv[1..];
    match cmd.as_str() {
        "help" | "-h" | "--help" => {
            match rest.first().map(|s| s.as_str()) {
                Some("style") | Some("props") | Some("properties") => println!("{}", props::HELP),
                Some("formulas") | Some("functions") | Some("formula") => {
                    let mut names: Vec<&str> = xlsx::KNOWN_FUNCTIONS.iter().copied().collect();
                    names.sort();
                    println!("Formulas are recalculated on save (and by `docu recalc`). Functions:\n{}", names.join(" "));
                }
                _ => println!("{USAGE}"),
            }
            return Ok(0);
        }
        "version" | "--version" | "-V" => {
            println!("docu {VERSION} (c-docu, collabo-docu)");
            return Ok(0);
        }
        _ => {}
    }
    let a = Args::parse(rest)?;
    if a.has(&["--help", "-h"]) {
        println!("{USAGE}");
        return Ok(0);
    }
    let file = a.need(0, "FILE")?.to_string();
    // Where each box of a page goes (for checking the layout against a browser).
    #[cfg(feature = "render")]
    if cmd == "layout" {
        let w = a.pos.get(1).and_then(|v| v.parse().ok()).unwrap_or(1280.0);
        let h = a.pos.get(2).and_then(|v| v.parse().ok()).unwrap_or(720.0);
        print!("{}", web::layout_report(&file, w, h, a.has(&["--json"]))?);
        return Ok(0);
    }
    match cmd.as_str() {
        "new" | "create" if a.get(&["--like"]).is_some() => {
            if std::path::Path::new(&file).exists() && !a.has(&["--force", "-f"]) {
                return Err(err(format!("{file} exists (--force replaces it)")));
            }
            let reference = a.get(&["--like"]).unwrap();
            let ext = |f: &str| f.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
            let family = |e: &str| match e {
                "pptx" | "pptm" | "potx" | "potm" | "ppsx" => "pptx",
                "docx" | "docm" | "dotx" | "dotm" => "docx",
                e => if e.is_empty() { "?" } else { "other" },
            };
            if family(&ext(&file)) != family(&ext(reference)) || family(&ext(&file)) == "other" {
                return Err(err(format!("new --like makes a .pptx like a .pptx, a .docx like a .docx ({file} like {reference})")));
            }
            let mut d = AnyDoc::open(reference)?;
            let line = match &mut d {
                AnyDoc::Pptx(p) => {
                    let order = match a.get(&["--slides"]) {
                        Some(list) => parse_list(list)?,
                        None => Vec::new(),
                    };
                    p.keep_slides(&order.iter().map(|n| n - 1).collect::<Vec<_>>())?;
                    let o = p.outline(false, &[])?;
                    let slides: Vec<String> = o.items.iter().filter(|i| i.kind == "slide").map(|i| format!("{} {}{}", i.addr, i.style.clone().unwrap_or_default(), if i.extra.iter().any(|(k, _)| k == "hidden") { " (hidden)" } else { "" })).collect();
                    if slides.is_empty() {
                        "no slides; add them with docu slide FILE add --layout NAME".to_string()
                    } else {
                        slides.join(", ")
                    }
                }
                AnyDoc::Docx(x) => {
                    if a.get(&["--slides"]).is_some() {
                        return Err(err("--slides is for presentations"));
                    }
                    x.clear_body()?;
                    "its styles, page setup, headers and footers; no text".to_string()
                }
                _ => return Err(err("new --like takes a .pptx or a .docx")),
            };
            if let Some(t) = a.pos.get(1) {
                if let AnyDoc::Docx(_) = &d {
                    d.set("p1", t)?;
                }
            }
            write_atomic(&file, &d.save()?)?;
            println!("created {file} like {reference}: {line}");
            return Ok(0);
        }
        "new" | "create" => {
            if std::path::Path::new(&file).exists() && !a.has(&["--force", "-f"]) {
                return Err(err(format!("{file} exists (--force replaces it)")));
            }
            let bytes = blank::new(&file)?;
            // Optional content: paragraphs, cells ("a|b;c|d") or the title slide's title.
            let mut d = AnyDoc::from_bytes(bytes, &file)?;
            if let Some(t) = a.pos.get(1) {
                match &mut d {
                    AnyDoc::Docx(_) => {
                        d.set("p1", t)?;
                    }
                    AnyDoc::Xlsx(_) => {
                        d.set("A1", t)?;
                    }
                    AnyDoc::Pptx(_) => {
                        d.set("s1.sh1", t)?;
                        if let Some(sub) = a.pos.get(2) {
                            d.set("s1.sh2", sub)?;
                        }
                    }
                    AnyDoc::Hwp(_) => {
                        d.set("p1", t)?;
                        if let Some(more) = a.pos.get(2) {
                            d.insert("p1", true, more, None, 1)?;
                        }
                    }
                    _ => {}
                }
            }
            write_atomic(&file, &d.save()?)?;
            println!("created {file}");
            return Ok(0);
        }
        "info" => {
            let d = AnyDoc::open(&file)?;
            let o = d.outline(false, &[])?;
            let mut counts: Vec<(String, usize)> = Vec::new();
            for it in &o.items {
                match counts.iter_mut().find(|(k, _)| *k == it.kind) {
                    Some((_, n)) => *n += 1,
                    None => counts.push((it.kind.clone(), 1)),
                }
            }
            if a.has(&["--json"]) {
                let c: serde_json::Map<String, serde_json::Value> = counts.iter().map(|(k, n)| (k.clone(), json!(n))).collect();
                println!("{}", json!({"file": file, "format": d.kind(), "counts": c}));
            } else {
                println!("{file}: {}", d.kind());
                for (k, n) in counts {
                    println!("  {k}: {n}");
                }
            }
            Ok(0)
        }
        "html" => {
            #[cfg(feature = "render")]
            {
                let d = AnyDoc::open(&file)?;
                let addrs: Vec<String> = a.pos[1..].to_vec();
                let fonts = render::world::Fonts::discover();
                let out = a.get(&["-o", "--out"]);
                // Pictures beside the page when it is written to a file.
                let media = out.map(|o| {
                    let stem = std::path::Path::new(o).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "page".into());
                    let dir = std::path::Path::new(o).parent().map(|d| d.to_path_buf()).unwrap_or_default().join(format!("{stem}_media"));
                    (dir, format!("{stem}_media"))
                });
                let opts = render::html_out::Options { media, css_only: a.has(&["--css"]) };
                let html = match &d {
                    AnyDoc::Pptx(p) => render::html_out::pptx(p, &file, &addrs, &fonts, &opts)?,
                    AnyDoc::Docx(x) => render::html_out::docx(x, &file, &addrs, &fonts, &opts)?,
                    AnyDoc::Xlsx(x) => render::html_out::xlsx(x, &file, &addrs, &opts)?,
                    _ => return Err(err(format!("docu html writes .pptx, .docx and .xlsx files as HTML to edit; a page to look at, from any format: docu render {file} -o OUT.html"))),
                };
                match out {
                    Some(o) => {
                        write_atomic(o, html.as_bytes())?;
                        println!("wrote {o}");
                    }
                    None => print!("{html}"),
                }
                return Ok(0);
            }
            #[cfg(not(feature = "render"))]
            return Err(err("this docu was built without the render feature"));
        }
        "look" | "looks" => {
            let d = AnyDoc::open(&file)?;
            return look(&d, &file, &a, a.pos.len() == 1);
        }
        "read" | "cat" | "show" if a.has(&["--look"]) => {
            let d = AnyDoc::open(&file)?;
            look(&d, &file, &a, false)
        }
        "read" | "cat" | "show" => {
            let d = AnyDoc::open(&file)?;
            let mut o = d.outline(a.has(&["--runs"]), &a.pos[1..])?;
            if let (AnyDoc::Pptx(p), false) = (&d, a.has(&["--plain"])) {
                o.items.extend(p.backdrop_outline(&a.pos[1..]).items);
            }
            if a.has(&["--json"]) {
                println!("{}", serde_json::to_string_pretty(&o.json()).unwrap());
            } else {
                let mut s = String::new();
                if a.has(&["--plain"]) {
                    o.plain(&mut s);
                } else {
                    o.print(&mut s);
                }
                print!("{s}");
            }
            Ok(0)
        }
        "text" => {
            let d = AnyDoc::open(&file)?;
            print!("{}", d.plain()?);
            Ok(0)
        }
        "find" | "grep" | "search" => {
            let d = AnyDoc::open(&file)?;
            let f = finder(&a, a.need(1, "PATTERN")?)?;
            let scope = a.get(&["--in"]);
            let on_backdrop = matches!(&d, AnyDoc::Pptx(_)) && scope.map(pptx::is_backdrop).unwrap_or(false);
            let ms = if on_backdrop { Vec::new() } else { d.find(&f, scope, a.has(&["--formulas"]))? };
            // What layouts and masters write on the slides.
            let back = match &d {
                AnyDoc::Pptx(p) if scope.is_none() || on_backdrop => p.find_backdrop(&f, scope)?,
                _ => Vec::new(),
            };
            let total = ms.len() + back.len();
            let back_line = |(m, on): &(model::Match, String)| format!("{}[{}:{}] {}  (shows on {on})", m.addr, m.start, m.end, m.context);
            if a.has(&["--look"]) {
                find_looks(&d, &ms, &a)?;
                if !a.has(&["--json"]) {
                    back.iter().for_each(|b| println!("{}", back_line(b)));
                }
            } else if a.has(&["--json"]) {
                let one = |m: &model::Match| json!({"addr": m.addr, "start": m.start, "end": m.end, "text": m.text, "context": m.context});
                let mut v: Vec<_> = ms.iter().map(one).collect();
                v.extend(back.iter().map(|(m, on)| {
                    let mut j = one(m);
                    j["shows on"] = json!(on);
                    j
                }));
                println!("{}", serde_json::to_string_pretty(&v).unwrap());
            } else {
                for m in &ms {
                    println!("{}[{}:{}] {}", m.addr, m.start, m.end, m.context);
                }
                back.iter().for_each(|b| println!("{}", back_line(b)));
                if !a.has(&["-q", "--quiet"]) {
                    eprintln!("{total} match{}", if total == 1 { "" } else { "es" });
                }
            }
            Ok(if total == 0 { 1 } else { 0 })
        }
        "render" | "export" | "print" => {
            #[cfg(feature = "render")]
            {
                let d = AnyDoc::open(&file)?;
                let out = match a.get(&["-o", "--out"]) {
                    Some(o) => o.to_string(),
                    None => {
                        let stem = file.rsplit_once('.').map(|(s, _)| s).unwrap_or(&file);
                        format!("{stem}.{}", a.pos.get(1).map(|s| s.as_str()).unwrap_or("pdf"))
                    }
                };
                let opts = render::Options {
                    pages: a.get(&["--pages"]).map(render::parse_pages).transpose()?,
                    ppi: a.get(&["--ppi", "--dpi"]).map(|v| v.parse::<f64>().map_err(|_| err("--ppi needs a number"))).transpose()?.unwrap_or(96.0),
                    keep_typst: a.has(&["--typst"]),
                    title: base_name(&file),
                };
                let (written, warnings) = render::render(&d, &out, &opts)?;
                for w in &warnings {
                    eprintln!("warning: {w}");
                }
                if a.has(&["--json"]) {
                    println!("{}", json!({"written": written, "warnings": warnings}));
                } else {
                    for w in &written {
                        println!("wrote {w}");
                    }
                }
                return Ok(0);
            }
            #[cfg(not(feature = "render"))]
            return Err(err("this docu was built without rendering"));
        }
        "convert" | "save-as" => {
            let d = AnyDoc::open(&file)?;
            let out = a.need(1, "OUT")?.to_string();
            let ext = out.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
            let bytes: Vec<u8> = match (&d, ext.as_str()) {
                (AnyDoc::Xls(x), "xlsx") => convert::xls_to_xlsx(x)?,
                (AnyDoc::Doc(x), "docx") => convert::doc_to_docx(x)?,
                (AnyDoc::Ppt(x), "pptx") => ppt_pptx::ppt_to_pptx(x)?,
                (AnyDoc::Hwp(x), "hwp" | "hwpx") => x.convert(&ext)?,
                (AnyDoc::Ods(x), "xlsx") => x.to_xlsx()?,
                (AnyDoc::Odt(x), "docx") => x.to_docx()?,
                (AnyDoc::Odp(x), "pptx") => x.to_pptx()?,
                (AnyDoc::Csv(x), "xlsx") => x.to_xlsx()?,
                (AnyDoc::Rtf(x), "docx") => x.to_docx()?,
                (AnyDoc::Xlsb(x), "xlsx") => x.to_xlsx()?,
                // Hancom's Hancell (.cell, 2014 on) and Hanshow (.show, 2010 on) files are OOXML.
                (AnyDoc::Xlsx(_), "xlsx" | "xlsm" | "cell") | (AnyDoc::Docx(_), "docx" | "docm") | (AnyDoc::Pptx(_), "pptx" | "pptm" | "show") => std::fs::read(&file).map_err(|e| err(e.to_string()))?,
                (_, "txt") => d.plain()?.into_bytes(),
                (_, "md" | "markdown") => convert::markdown(&d)?.into_bytes(),
                (_, "csv") => convert::csv(&d, a.get(&["--sheet"]))?.into_bytes(),
                (_, "json") => serde_json::to_string_pretty(&d.outline(false, &[])?.json()).unwrap().into_bytes(),
                #[cfg(feature = "render")]
                (_, "pdf" | "png" | "svg" | "html" | "htm") => {
                    let opts = render::Options { pages: a.get(&["--pages"]).map(render::parse_pages).transpose()?, ppi: 96.0, keep_typst: false, title: base_name(&file) };
                    let (written, _) = render::render(&d, &out, &opts)?;
                    for w in written {
                        println!("wrote {w}");
                    }
                    return Ok(0);
                }
                (_, e) => return Err(err(format!("cannot convert a {} to .{e} (doc/odt/rtf→docx, xls/ods/xlsb/csv→xlsx, ppt/odp→pptx, hwp↔hwpx; any → pdf, png, svg, html, txt, md, csv, json)", d.kind()))),
            };
            write_atomic(&out, &bytes)?;
            println!("wrote {out}");
            Ok(0)
        }
        "batch" | "edit" => {
            let mut d = AnyDoc::open(&file)?;
            let mut lines: Vec<String> = a.all(&["-e"]);
            if let Some(script) = a.pos.get(1) {
                let src = if script == "-" {
                    let mut s = String::new();
                    std::io::stdin().read_to_string(&mut s).map_err(|e| err(e.to_string()))?;
                    s
                } else {
                    std::fs::read_to_string(script).map_err(|e| err(format!("{script}: {e}")))?
                };
                lines.extend(src.lines().map(str::to_string));
            } else if lines.is_empty() {
                let mut s = String::new();
                std::io::stdin().read_to_string(&mut s).map_err(|e| err(e.to_string()))?;
                lines.extend(s.lines().map(str::to_string));
            }
            let mut changed = false;
            let mut report = Vec::new();
            for (n, line) in lines.iter().enumerate() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                let words = split_words(line).map_err(|e| err(format!("line {}: {e}", n + 1)))?;
                let (c, r) = words.split_first().unwrap();
                let mut full = vec![file.clone()];
                full.extend(r.iter().cloned());
                let sub = Args::parse(&full).map_err(|e| err(format!("line {}: {e}", n + 1)))?;
                let o = edit(&mut d, c, &sub).map_err(|e| err(format!("line {} ({c}): {e}", n + 1)))?;
                changed |= o.changed;
                for l in o.lines {
                    report.push(format!("{c}: {l}"));
                }
            }
            finish(&mut d, &a, &file, changed, report, json!(null))
        }
        c => {
            let mut d = AnyDoc::open(&file)?;
            let o = edit(&mut d, c, &a)?;
            finish(&mut d, &a, &file, o.changed, o.lines, o.json)
        }
    }
}

/// `docu look`: with no address the document's style at a glance (`summary`), else each thing the
/// addresses name with its look.
fn look(d: &AnyDoc, file: &str, a: &Args, summary: bool) -> Result<i32> {
    #[cfg(feature = "render")]
    {
        if summary {
            let (text, j) = render::look::summary(d, file)?;
            if a.has(&["--json"]) {
                println!("{}", serde_json::to_string_pretty(&j).unwrap());
            } else {
                print!("{text}");
            }
            return Ok(0);
        }
        let o = render::look::outline(d, &a.pos[1..])?;
        if a.has(&["--json"]) {
            println!("{}", serde_json::to_string_pretty(&o.json()).unwrap());
        } else {
            let mut s = String::new();
            o.print(&mut s);
            print!("{s}");
        }
        Ok(0)
    }
    #[cfg(not(feature = "render"))]
    {
        let _ = (d, file, a, summary);
        Err(err("this docu was built without rendering, which looks need"))
    }
}

/// `find --look`: each match with its paragraph's look, how the matched text differs from it,
/// and the look of the shape (or cell) it is in.
fn find_looks(d: &AnyDoc, ms: &[model::Match], a: &Args) -> Result<()> {
    #[cfg(feature = "render")]
    {
        let mut addrs: Vec<String> = Vec::new();
        for m in ms {
            let a = m.addr.split('[').next().unwrap_or(&m.addr).to_string();
            // A slide's shape (s4.sh9 for s4.sh9.p1 and s4.sh9.r1.c2.p1), so its look shows too.
            if let AnyDoc::Pptx(_) = d {
                let segs: Vec<&str> = a.split('.').enumerate().take_while(|(i, s)| *i == 0 || s.starts_with("sh")).map(|(_, s)| s).collect();
                let shape = segs.join(".");
                if segs.len() > 1 && !addrs.contains(&shape) {
                    addrs.push(shape);
                }
            }
            if !addrs.contains(&a) {
                addrs.push(a);
            }
        }
        let o = if addrs.is_empty() { model::Outline::default() } else { render::look::outline(d, &addrs)? };
        let item = |addr: &str| o.items.iter().find(|it| it.addr == addr);
        // The container a paragraph is in: its shape, cell or table (the nearest item above it
        // that has a look of its own).
        let container = |addr: &str| -> Option<&model::Item> {
            let mut cur = addr.to_string();
            while let Some((head, _)) = cur.rsplit_once('.') {
                cur = head.to_string();
                if let Some(it) = item(&cur).filter(|it| !it.look.is_empty() || !it.info.is_empty()) {
                    return Some(it);
                }
            }
            None
        };
        let mut out = Vec::new();
        for m in ms {
            let pa = m.addr.split('[').next().unwrap_or(&m.addr);
            let it = item(pa);
            // The runs the match falls in that look otherwise than the paragraph.
            let differs: Vec<String> = it
                .map(|it| it.runs.iter().filter(|r| r.start < m.end && r.start + r.text.chars().count() > m.start).flat_map(|r| r.props.clone()).collect())
                .unwrap_or_default();
            let c = container(pa);
            if a.has(&["--json"]) {
                out.push(json!({"addr": m.addr, "start": m.start, "end": m.end, "text": m.text, "context": m.context,
                    "look": it.map(|i| i.look.clone()).unwrap_or_default(), "match": differs,
                    "in": c.map(|c| json!({"addr": c.addr, "kind": c.kind, "look": c.look, "info": c.info}))}));
                continue;
            }
            println!("{}[{}:{}] {}", m.addr, m.start, m.end, m.context);
            if let Some(it) = it.filter(|i| !i.look.is_empty()) {
                println!("    look: {}", it.look.join(" "));
            }
            if !differs.is_empty() {
                println!("    match: {}", differs.join(" "));
            }
            if let Some(c) = c {
                let mut line = format!("    in {}", c.addr);
                if let Some(p) = &c.place {
                    line.push_str(&format!(" <{p}>"));
                }
                for (k, v) in &c.extra {
                    if k == "name" || k == "box" {
                        line.push_str(&format!(" {{{k}={v}}}"));
                    }
                }
                line.push_str(&format!(": {}", c.look.join(" ")));
                if !c.info.is_empty() {
                    line.push_str(&format!("  | {}", c.info.join(" ")));
                }
                println!("{line}");
            }
        }
        if a.has(&["--json"]) {
            println!("{}", serde_json::to_string_pretty(&out).unwrap());
        } else if !a.has(&["-q", "--quiet"]) {
            eprintln!("{} match{}", ms.len(), if ms.len() == 1 { "" } else { "es" });
        }
        Ok(())
    }
    #[cfg(not(feature = "render"))]
    {
        let _ = (d, ms, a);
        Err(err("this docu was built without rendering, which looks need"))
    }
}

fn finish(d: &mut AnyDoc, a: &Args, file: &str, changed: bool, mut lines: Vec<String>, j: serde_json::Value) -> Result<i32> {
    let out = a.get(&["-o", "--out"]).unwrap_or(file).to_string();
    let dry = a.has(&["--dry-run", "-n"]);
    if changed && !dry {
        let bytes = d.save()?;
        write_atomic(&out, &bytes)?;
    }
    lines.extend(d.warnings().into_iter().map(|w| format!("warning: {w}")));
    if a.has(&["--json"]) {
        println!("{}", json!({"changed": changed, "saved": if changed && !dry { Some(&out) } else { None }, "result": j, "report": lines}));
    } else if !a.has(&["-q", "--quiet"]) {
        for l in &lines {
            println!("{l}");
        }
        if changed {
            if dry {
                println!("(dry run: {out} not written)");
            } else {
                println!("saved {out}");
            }
        }
    }
    Ok(0)
}

fn write_atomic(path: &str, bytes: &[u8]) -> Result<()> {
    let p = std::path::Path::new(path);
    let dir = p.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(std::path::Path::new("."));
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "out".into());
    let tmp = dir.join(format!(".{name}.docu-{}", std::process::id()));
    std::fs::write(&tmp, bytes).map_err(|e| err(format!("{}: {e}", tmp.display())))?;
    if let Ok(meta) = std::fs::metadata(path) {
        let _ = std::fs::set_permissions(&tmp, meta.permissions());
    }
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        err(format!("{path}: {e}"))
    })
}

/// A file's name without its folders.
#[cfg(feature = "render")]
fn base_name(path: &str) -> String {
    std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string())
}

/// Counts of addresses: `p2, p5 (x2)`.
fn summarize(addrs: &[String]) -> String {
    let mut out: Vec<(String, usize)> = Vec::new();
    for a in addrs {
        match out.iter_mut().find(|(x, _)| x == a) {
            Some((_, n)) => *n += 1,
            None => out.push((a.clone(), 1)),
        }
    }
    out.iter().map(|(a, n)| if *n > 1 { format!("{a} (x{n})") } else { a.clone() }).collect::<Vec<_>>().join(", ")
}

/// One editing command on an open document.
fn edit(d: &mut AnyDoc, cmd: &str, a: &Args) -> Result<Outcome> {
    match cmd {
        "replace" | "sub" | "s" => {
            let old = a.need(1, "OLD text")?;
            let new = a.need(2, "NEW text")?;
            let f = finder(a, old)?;
            let done = d.replace(&f, new, a.get(&["--in"]), a.num(&["--nth"])?, a.has(&["--formulas"]))?;
            // What was not changed though it reads the same: fields, and text a layout or master
            // draws on the slides.
            let mut notes = Vec::new();
            if !d.left().is_empty() {
                notes.push(format!("left as it is in {}: a field there (a slide or page number, a date) shows its own text; `set` writes text in its place", summarize(d.left())));
            }
            if let (AnyDoc::Pptx(p), None) = (&*d, a.get(&["--in"])) {
                let hits = p.find_backdrop(&f, None)?;
                let mut ids: Vec<(String, &str)> = Vec::new();
                for (m, on) in &hits {
                    let id = m.addr.find(".sh").map(|i| m.addr[..i].to_string()).unwrap_or_else(|| m.addr.clone());
                    if !ids.iter().any(|(x, _)| *x == id) {
                        ids.push((id, on));
                    }
                }
                for (id, on) in ids {
                    notes.push(format!("not changed in {id}, which draws it on {on}: add --in '{id}' to change it there"));
                }
            }
            let tail = if notes.is_empty() { String::new() } else { format!("; {}", notes.join("; ")) };
            if let Some(n) = a.num(&["--expect"])? {
                if done.len() != n {
                    return Err(err(format!("expected {n} matches of {old:?}, found {} (nothing written){tail}", done.len())));
                }
            }
            if done.is_empty() {
                return Err(err(format!("no match for {old:?} (nothing written){tail}")));
            }
            let mut lines = vec![format!("replaced {} occurrence{} in {}", done.len(), if done.len() == 1 { "" } else { "s" }, summarize(&done))];
            let mut j = json!({"replaced": done.len(), "where": done});
            if !notes.is_empty() {
                j["notes"] = json!(notes);
            }
            lines.extend(notes);
            Ok(Outcome { lines, json: j, changed: true })
        }
        "set" if a.get(&["--html"]).is_some() => html_insert(d, a, true),
        "set" => {
            let addr = a.need(1, "ADDR")?;
            let value = a.need(2, "TEXT")?;
            let at = d.set(addr, value)?;
            Ok(Outcome { lines: vec![format!("set {at}")], json: json!({"set": at}), changed: true })
        }
        "style" | "format" if a.get(&["--like"]).is_some() && shape_to_shape(d, a)? => {
            // One slide shape like another: its fill, outline and body, and each paragraph like
            // the source's at its place (the last one's for more).
            let addr = a.need(1, "ADDR")?.to_string();
            let src = a.get(&["--like"]).unwrap().to_string();
            let AnyDoc::Pptx(p) = &*d else { unreachable!() };
            let targets: Vec<String> = p.outline(true, &[addr.clone()])?.items.iter().filter(|i| i.kind == "p").map(|i| i.addr.clone()).collect();
            let src_paras: Vec<String> = p.outline(true, &[src.clone()])?.items.iter().filter(|i| i.kind == "p").map(|i| i.addr.clone()).collect();
            let mut shape_words = like_args(d, a, Some(&addr))?;
            shape_words.retain(|w| !props::CHAR_KEYS.contains(&props::canon(w.split('=').next().unwrap_or(""))) && !props::PARA_KEYS.contains(&props::canon(w.split('=').next().unwrap_or(""))));
            shape_words.extend(a.pos[2..].iter().cloned());
            let mut done = Vec::new();
            if !shape_words.is_empty() {
                done.extend(d.style(&addr, &Props::parse(&shape_words)?, None)?);
            }
            for (k, t) in targets.iter().enumerate() {
                let Some(s) = src_paras.get(k).or(src_paras.last()) else { break };
                let mut words = like_words(d, s, t)?;
                words.extend(a.pos[2..].iter().cloned());
                d.style(t, &Props::parse(&words)?, None)?;
                done.push(t.clone());
            }
            Ok(Outcome { lines: vec![format!("styled {} like {src}", summarize(&done))], json: json!({"styled": done, "like": src}), changed: true })
        }
        "style" | "format" if a.get(&["--like"]).is_some() && matches!(d, AnyDoc::Xlsx(_)) => {
            // Cells like a cell: its format record itself (then any properties given on top).
            let addr = a.need(1, "ADDR")?;
            let src = a.get(&["--like"]).unwrap();
            let AnyDoc::Xlsx(x) = d else { unreachable!() };
            let mut done = x.copy_style(src, addr)?;
            if a.pos.len() > 2 {
                done.extend(x.style(addr, &Props::parse(&a.pos[2..])?, None)?);
            }
            Ok(Outcome { lines: vec![format!("styled {} like {src}", done.join(", "))], json: json!({"styled": done, "like": src}), changed: true })
        }
        "style" | "format" => {
            let addr = a.need(1, "ADDR")?;
            let mut words = like_args(d, a, Some(addr))?;
            words.extend(a.pos[2..].iter().cloned());
            let props = Props::parse(&words)?;
            if props.keys.is_empty() {
                return Err(err(format!("style needs properties (or --like ADDR)\n{}", props::HELP)));
            }
            let m = a.get(&["--match"]).map(|t| finder(a, t)).transpose()?;
            let nth = a.num(&["--nth"])?;
            let done = d.style(addr, &props, m.as_ref().map(|f| (f, nth)))?;
            Ok(Outcome { lines: vec![format!("styled {}", summarize(&done))], json: json!({"styled": done}), changed: true })
        }
        "insert" | "add" if a.get(&["--html"]).is_some() => html_insert(d, a, false),
        "insert" | "add" => {
            let addr = a.need(1, "ADDR")?;
            let t = a.need(2, "TEXT")?;
            let mut words: Vec<String> = like_args(d, a, Some(addr))?.into_iter().filter(|w| {
                let k = w.split('=').next().unwrap_or("");
                props::CHAR_KEYS.contains(&props::canon(k)) || props::PARA_KEYS.contains(&props::canon(k))
            }).collect();
            words.extend(a.pos.iter().skip(3).cloned());
            let props = if words.is_empty() { None } else { Some(Props::parse(&words)?) };
            let done = d.insert(addr, !a.has(&["--before"]), t, props.as_ref(), a.num(&["--count"])?.unwrap_or(1))?;
            Ok(Outcome { lines: vec![format!("inserted {}", done.join(", "))], json: json!({"inserted": done}), changed: true })
        }
        "delete" | "del" | "rm" => {
            if a.pos.len() < 2 {
                return Err(err("missing ADDR"));
            }
            let mut lines = Vec::new();
            // Last first, so the numbers of the others stay right.
            let mut addrs: Vec<&String> = a.pos[1..].iter().collect();
            addrs.sort_by_key(|s| std::cmp::Reverse(sort_key(s)));
            for addr in addrs {
                lines.push(d.delete(addr)?);
            }
            Ok(Outcome { lines, json: json!(null), changed: true })
        }
        "sheet" | "sheets" => {
            let op = a.pos.get(1).map(|s| s.as_str()).unwrap_or("list");
            match d {
                AnyDoc::Xlsx(x) => {
                    let name = a.pos.get(2).cloned();
                    let need = |w: &str| name.clone().ok_or_else(|| err(format!("sheet {op} needs {w}")));
                    let line = match op {
                        "list" | "ls" => {
                            let lines: Vec<String> = x.sheets.iter().enumerate().map(|(i, s)| format!("{} {}{}", i + 1, s.name, if s.hidden { " (hidden)" } else if s.doc.is_none() { " (chart)" } else { "" })).collect();
                            return Ok(Outcome { lines, json: json!(x.sheet_names()), changed: false });
                        }
                        "add" | "new" => {
                            let n = need("a NAME")?;
                            let after = a.pos.get(3).and_then(|s| x.sheet_index(s));
                            let i = x.add_sheet(&n, after)?;
                            format!("added sheet {n} (position {})", i + 1)
                        }
                        "rename" | "mv" => {
                            let n = need("OLD NEW")?;
                            let new = a.pos.get(3).ok_or_else(|| err("sheet rename needs OLD NEW"))?;
                            x.rename_sheet(&n, new)?;
                            format!("renamed {n} to {new}")
                        }
                        "delete" | "del" | "rm" => {
                            let n = need("a NAME")?;
                            x.delete_sheet(&n)?;
                            format!("deleted sheet {n}")
                        }
                        "hide" | "show" | "unhide" => {
                            let n = need("a NAME")?;
                            x.set_sheet_hidden(&n, op == "hide")?;
                            format!("{} sheet {n}", if op == "hide" { "hid" } else { "showed" })
                        }
                        _ => return Err(err("sheet list|add NAME|rename OLD NEW|delete NAME|hide NAME|show NAME")),
                    };
                    Ok(Outcome { lines: vec![line], json: json!(null), changed: true })
                }
                AnyDoc::Ods(x) => {
                    let name = a.pos.get(2).cloned();
                    let need = |w: &str| name.clone().ok_or_else(|| err(format!("sheet {op} needs {w}")));
                    let line = match op {
                        "list" | "ls" => {
                            let lines: Vec<String> = x.sheet_names().iter().enumerate().map(|(i, s)| format!("{} {s}", i + 1)).collect();
                            return Ok(Outcome { lines, json: json!(x.sheet_names()), changed: false });
                        }
                        "add" | "new" => {
                            let n = need("a NAME")?;
                            let after = a.pos.get(3).and_then(|s| x.sheet_index(s));
                            let i = x.add_sheet(&n, after)?;
                            format!("added sheet {n} (position {})", i + 1)
                        }
                        "rename" | "mv" => {
                            let n = need("OLD NEW")?;
                            let new = a.pos.get(3).ok_or_else(|| err("sheet rename needs OLD NEW"))?;
                            x.rename_sheet(&n, new)?;
                            format!("renamed {n} to {new}")
                        }
                        "delete" | "del" | "rm" => {
                            let n = need("a NAME")?;
                            x.delete_sheet(&n)?;
                            format!("deleted sheet {n}")
                        }
                        "hide" | "show" | "unhide" => {
                            let n = need("a NAME")?;
                            x.set_sheet_hidden(&n, op == "hide")?;
                            format!("{} sheet {n}", if op == "hide" { "hid" } else { "showed" })
                        }
                        _ => return Err(err("sheet list|add NAME|rename OLD NEW|delete NAME|hide NAME|show NAME")),
                    };
                    Ok(Outcome { lines: vec![line], json: json!(null), changed: true })
                }
                _ => Err(err("sheet is for workbooks")),
            }
        }
        "slide" | "slides" if matches!(d, AnyDoc::Odp(_)) => {
            let AnyDoc::Odp(p) = d else { unreachable!() };
            let op = a.pos.get(1).map(|s| s.as_str()).unwrap_or("list");
            let num = |i: usize, what: &str| -> Result<usize> {
                let s = a.pos.get(i).ok_or_else(|| err(format!("slide {op} needs {what}")))?;
                let n: usize = s.trim_start_matches('s').parse().map_err(|_| err(format!("{s:?} is not a slide number")))?;
                if n == 0 || n > p.slide_count() {
                    return Err(err(format!("there are {} slides", p.slide_count())));
                }
                Ok(n - 1)
            };
            let line = match op {
                "list" | "ls" => return Ok(Outcome { lines: p.list(), json: json!(null), changed: false }),
                "dup" | "duplicate" | "copy" => format!("added slide s{} (a copy)", p.duplicate_slide(num(2, "N")?)? + 1),
                "delete" | "del" | "rm" => {
                    let i = num(2, "N")?;
                    p.delete_slide(i)?;
                    format!("deleted slide s{}", i + 1)
                }
                "move" | "mv" => {
                    let from = num(2, "N TO")?;
                    let to = num(3, "N TO")?;
                    p.move_slide(from, to)?;
                    format!("moved slide s{} to s{}", from + 1, to + 1)
                }
                _ => return Err(err("slide list|dup N|delete N|move N TO (in .odp files; add and hide: convert to .pptx)")),
            };
            Ok(Outcome { lines: vec![line], json: json!(null), changed: true })
        }
        "slide" | "slides" => {
            let AnyDoc::Pptx(p) = d else { return Err(err("slide is for presentations")) };
            let op = a.pos.get(1).map(|s| s.as_str()).unwrap_or("list");
            let num = |i: usize, what: &str| -> Result<usize> {
                let s = a.pos.get(i).ok_or_else(|| err(format!("slide {op} needs {what}")))?;
                let n: usize = s.trim_start_matches('s').parse().map_err(|_| err(format!("{s:?} is not a slide number")))?;
                if n == 0 || n > p.slide_count() {
                    return Err(err(format!("there are {} slides", p.slide_count())));
                }
                Ok(n - 1)
            };
            let line = match op {
                "list" | "ls" => {
                    let o = p.outline(false, &[])?;
                    let lines: Vec<String> = o.items.iter().filter(|i| i.kind == "slide").map(|i| format!("{} {}{}", i.addr, i.style.clone().unwrap_or_default(), if i.extra.iter().any(|(k, _)| k == "hidden") { " (hidden)" } else { "" })).collect();
                    return Ok(Outcome { lines, json: json!(null), changed: false });
                }
                "add" | "new" => {
                    let after = if a.pos.len() > 2 && a.pos[2].trim_start_matches('s').parse::<usize>().is_ok() { Some(num(2, "N")?) } else { None };
                    let layout = a.get(&["--layout"]);
                    let title = a.get(&["--title"]);
                    let i = p.add_slide(layout, after, title)?;
                    format!("added slide s{}", i + 1)
                }
                "dup" | "duplicate" | "copy" => {
                    let i = p.duplicate_slide(num(2, "N")?)?;
                    format!("added slide s{} (a copy)", i + 1)
                }
                "delete" | "del" | "rm" => {
                    let i = num(2, "N")?;
                    p.delete_slide(i)?;
                    format!("deleted slide s{}", i + 1)
                }
                "move" | "mv" => {
                    let from = num(2, "N TO")?;
                    let to = num(3, "N TO")?;
                    p.move_slide(from, to)?;
                    format!("moved slide s{} to s{}", from + 1, to + 1)
                }
                "hide" | "show" => {
                    let i = num(2, "N")?;
                    p.set_hidden(i, op == "hide");
                    format!("{} slide s{}", if op == "hide" { "hid" } else { "showed" }, i + 1)
                }
                _ => return Err(err("slide list|add [AFTER] [--layout NAME] [--title T]|dup N|delete N|move N TO|hide N|show N")),
            };
            Ok(Outcome { lines: vec![line], json: json!(null), changed: true })
        }
        "image" | "picture" | "img" => {
            let addr = a.need(1, "ADDR")?;
            let path = a.need(2, "IMAGE")?;
            let img = picture::Image::load(path)?;
            let props = Props::parse(&a.pos[3..])?;
            let line = match d {
                AnyDoc::Docx(x) => x.insert_image(addr, !a.has(&["--before"]), &img, &props, a.has(&["--replace"]), a.num(&["--nth"])?)?,
                AnyDoc::Pptx(x) => x.insert_image(addr, &img, &props)?,
                AnyDoc::Xlsx(x) => x.insert_image(addr, &img, &props)?,
                AnyDoc::Hwp(x) => x.insert_image(addr, !a.has(&["--before"]), &img, &props)?,
                _ => return Err(err(format!("pictures go in .docx, .pptx, .xlsx, .hwp and .hwpx files (docu convert this {} first)", d.kind()))),
            };
            Ok(Outcome { lines: vec![line], json: json!(null), changed: true })
        }
        "chart" | "charts" => {
            // docu chart FILE ADDR [title TEXT | title none | data TABLE]  (--nth N: which chart)
            let addr = a.need(1, "ADDR (a paragraph, a slide or shape, a sheet)")?;
            let parts = chart_edit::charts_at(d, addr)?;
            if parts.is_empty() {
                return Err(err(format!("no chart at {addr}")));
            }
            let nth = a.num(&["--nth"])?.unwrap_or(1);
            let part = parts.get(nth - 1).ok_or_else(|| err(format!("{addr} has {} chart{}", parts.len(), if parts.len() == 1 { "" } else { "s" })))?.clone();
            match a.pos.get(2).map(|s| s.as_str()) {
                None | Some("show") => {
                    let pkg = chart_edit::pkg_of(d).unwrap();
                    let info = chart_edit::info(pkg, &part)?;
                    let mut lines: Vec<String> = Vec::new();
                    if parts.len() > 1 {
                        lines.push(format!("chart {nth} of {} at {addr} (--nth N for another)", parts.len()));
                    }
                    lines.extend(info.print().lines().map(str::to_string));
                    Ok(Outcome { lines, json: info.json(), changed: false })
                }
                Some("title") => {
                    let t = a.need(3, "TITLE (or none)")?;
                    let t = text::unescape(t);
                    chart_edit::set_title(d, &part, if t == "none" { None } else { Some(&t) })?;
                    Ok(Outcome { lines: vec![format!("set the title of {part}")], json: json!({"chart": part}), changed: true })
                }
                Some("data") => {
                    let spec = a.need(3, "TABLE (\"Category|S1|S2;Q1|1|2\" or a CSV file)")?;
                    let rows: Vec<Vec<String>> = if std::path::Path::new(spec).is_file() {
                        read_csv(&std::fs::read_to_string(spec).map_err(|e| err(e.to_string()))?)
                    } else {
                        spec.split(';').map(|r| r.split('|').map(|c| text::unescape(c.trim())).collect()).collect()
                    };
                    let line = chart_edit::set_data(d, &part, &rows)?;
                    Ok(Outcome { lines: vec![format!("set the data: {line}")], json: json!({"chart": part}), changed: true })
                }
                Some(other) => Err(err(format!("chart FILE ADDR [show | title TEXT | title none | data \"Category|S1;Q1|1\"], not {other:?}"))),
            }
        }
        "textbox" => {
            let AnyDoc::Pptx(p) = d else { return Err(err("textbox is for presentations")) };
            let s = a.need(1, "SLIDE")?;
            let n: usize = s.trim_start_matches('s').parse().map_err(|_| err(format!("{s:?} is not a slide")))?;
            if n == 0 || n > p.slide_count() {
                return Err(err(format!("there are {} slides", p.slide_count())));
            }
            let t = a.need(2, "TEXT")?;
            let props = Props::parse(&a.pos[3..])?;
            if let Some(src) = a.get(&["--like"]) {
                let addr = textbox_like(p, n - 1, src, t, &props)?;
                return Ok(Outcome { lines: vec![format!("added {addr} (like {src})")], json: json!({"shape": addr}), changed: true });
            }
            let addr = p.add_textbox(n - 1, t, &props)?;
            Ok(Outcome { lines: vec![format!("added {addr}")], json: json!({"shape": addr}), changed: true })
        }
        "copy" | "cp" => {
            let AnyDoc::Pptx(p) = d else { return Err(err("copy puts shapes on a slide, in presentations (a whole slide: docu slide FILE dup N)")) };
            let (props, addrs): (Vec<String>, Vec<String>) = a.pos[1..].iter().cloned().partition(|w| w.contains('=') && !w.contains("sh["));
            if addrs.len() < 2 {
                return Err(err("copy FILE SHAPE... SLIDE [x= y=]: the shapes (s3.sh4, s3.sh4-7, 's3.sh[card-01]') and the slide they go on"));
            }
            let props = Props::parse(&props)?;
            props.only(&["x", "y"], "copy (style the copies afterwards)")?;
            let dest_word = addrs.last().unwrap();
            let dest: usize = dest_word.trim_start_matches('s').parse().map_err(|_| err(format!("{dest_word:?} is not a slide (s5)")))?;
            if dest == 0 || dest > p.slide_count() {
                return Err(err(format!("there are {} slides", p.slide_count())));
            }
            let lines = copy_shapes(p, &addrs[..addrs.len() - 1], dest - 1, &props)?;
            Ok(Outcome { lines, json: json!(null), changed: true })
        }
        "recalc" => {
            let (n, w) = d.recalc()?;
            let mut lines = vec![format!("recalculated {n} formula{}", if n == 1 { "" } else { "s" })];
            lines.extend(w.into_iter().map(|x| format!("warning: {x}")));
            Ok(Outcome { lines, json: json!({"recalculated": n}), changed: true })
        }
        "table" => {
            let addr = a.need(1, "ADDR")?;
            let spec = a.need(2, "ROWS")?;
            let rows: Vec<Vec<String>> = if std::path::Path::new(spec).is_file() {
                read_csv(&std::fs::read_to_string(spec).map_err(|e| err(e.to_string()))?)
            } else {
                spec.split(';').map(|r| r.split('|').map(|c| text::unescape(c.trim())).collect()).collect()
            };
            let t = d.insert_table(addr, !a.has(&["--before"]), &rows, a.has(&["--header"]))?;
            Ok(Outcome { lines: vec![format!("inserted table {t}")], json: json!({"table": t}), changed: true })
        }
        _ => Err(err(format!("unknown command {cmd:?} (docu help)"))),
    }
}

/// `--like ADDR`: that thing's look as property words for `style`/`insert` on `target`.
/// `insert FILE ADDR --html PAGE`: a page laid out as a browser would, made into the document's
/// own objects (shapes on a slide); `set FILE SLIDE --html PAGE`: the slide's shapes replaced by
/// the page's. A page with several `<section class="slide">` makes one slide of each.
#[cfg(feature = "render")]
fn html_insert(d: &mut AnyDoc, a: &Args, replace_slide: bool) -> Result<Outcome> {
    let addr = a.need(1, "ADDR")?.to_string();
    let src_arg = a.get(&["--html"]).unwrap();
    let props = Props::parse(&a.pos[2..])?;
    let (src, base) = web::read_source(src_arg)?;
    let fonts = render::world::Fonts::discover();
    match d {
        AnyDoc::Pptx(p) => {
            let dom = web::html::parse(&src);
            let sections = web::slide_sections(&dom);
            let mut lines = Vec::new();
            let mut first_slide = None;
            let pages: Vec<web::html::Dom> = if sections.is_empty() { vec![dom.clone()] } else { sections.iter().map(|&s| web::only_section(&dom, &sections, s)).collect() };
            for (k, page_dom) in pages.into_iter().enumerate() {
                // Later sections: new slides after the last, in the section's layout.
                let target = if k == 0 {
                    addr.clone()
                } else {
                    let prev = first_slide.unwrap_or(0) + k - 1;
                    let layout = dom.attr(sections[k], "data-layout").map(|s| s.to_string()).or_else(|| p.layout_name(prev));
                    let at_i = p.add_slide(layout.as_deref(), Some(prev), None)?;
                    lines.push(format!("added slide s{}", at_i + 1));
                    format!("s{}", at_i + 1)
                };
                let (si, placed_lines) = place_page(p, &target, page_dom, &base, &props, &fonts, replace_slide && k == 0, a.has(&["--replace"]))?;
                if k == 0 {
                    first_slide = Some(si);
                }
                lines.extend(placed_lines);
            }
            Ok(Outcome { json: json!({"placed": lines}), lines, changed: true })
        }
        AnyDoc::Docx(x) => {
            if replace_slide {
                return Err(err("set --html is for slides; for Word, insert --html after a paragraph and delete the old ones"));
            }
            let theme = render::look::docx_web_theme(x);
            let width = x.text_width_twips() as f32 / 15.0;
            let page = {
                let b2 = base.clone();
                let images = move |s: &str| web::image_bytes(s, &b2).and_then(|b| web::natural_px(&b));
                let setup = web::Setup { root_pt: theme.size_pt, theme, width, height: width * 1.414, extra_css: String::new(), fonts: &fonts, images: &images };
                web::prepare(&src, &base, &setup)
            };
            let done = web::to_docx::insert(x, &addr, !a.has(&["--before"]), &page)?;
            let mut lines = vec![format!("inserted {}", done.addrs.join(", "))];
            for w in done.warnings {
                lines.push(format!("warning: {w}"));
            }
            Ok(Outcome { json: json!({"inserted": done.addrs}), lines, changed: true })
        }
        AnyDoc::Xlsx(x) => {
            if replace_slide {
                return Err(err("set --html is for slides; for a sheet, insert --html at a cell"));
            }
            let theme = render::look::xlsx_web_theme(x);
            let page = {
                let b2 = base.clone();
                let images = move |s: &str| web::image_bytes(s, &b2).and_then(|b| web::natural_px(&b));
                let setup = web::Setup { root_pt: 11.0, theme, width: 1600.0, height: 900.0, extra_css: String::new(), fonts: &fonts, images: &images };
                web::prepare(&src, &base, &setup)
            };
            let done = web::to_xlsx::insert(x, &addr, &page)?;
            let mut lines = vec![format!("inserted {}", done.join(", "))];
            for w in &page.warnings {
                lines.push(format!("warning: {w}"));
            }
            Ok(Outcome { json: json!({"inserted": done}), lines, changed: true })
        }
        _ => Err(err("--html is for .pptx, .docx and .xlsx files")),
    }
}

/// One page onto slide (or shape box) `addr`: the lines to print.
#[cfg(feature = "render")]
#[allow(clippy::too_many_arguments)]
fn place_page(p: &mut pptx::Pptx, addr: &str, dom: web::html::Dom, base: &std::path::Path, props: &Props, fonts: &render::world::Fonts, replace_slide: bool, replace_shape: bool) -> Result<(usize, Vec<String>)> {
    let (sw, sh) = p.slide_size();
    let (si, mut region, replace) = match p.resolve(addr)? {
        pptx::Target::Slide(si) => (si, web::to_pptx::Region { x: 0, y: 0, w: sw, h: sh, slide: true }, None),
        pptx::Target::Shape(si, loc) => {
            if replace_slide {
                return Err(err(format!("set --html replaces a slide's shapes: give a slide (s{})", si + 1)));
            }
            let (x, y, w, h) = p.geometry(si, &loc).ok_or_else(|| err(format!("{addr} has no size to lay the page out in")))?;
            // An empty placeholder gives its place to the page.
            let empty = loc.placeholder.is_some() && text::at(&p.slides[si].doc.root, &loc.path).descendants().iter().filter(|e| e.local() == "t").all(|t| t.text().trim().is_empty());
            (si, web::to_pptx::Region { x, y, w, h, slide: false }, if empty || replace_shape { Some(addr.to_string()) } else { None })
        }
        _ => return Err(err(format!("{addr}: a page goes on a slide (s2) or into a shape's box (s2.sh3)"))),
    };
    if props.x.is_some() || props.y.is_some() || props.width.is_some() || props.height.is_some() {
        let whole = region.slide;
        region.slide = false;
        region.x = props.x.map(dml::emu).unwrap_or(region.x);
        region.y = props.y.map(dml::emu).unwrap_or(region.y);
        region.w = props.width.map(dml::emu).unwrap_or(if whole { sw - region.x } else { region.w });
        region.h = props.height.map(dml::emu).unwrap_or(if whole { sh - region.y } else { region.h });
    }
    // The shapes there before (set --html removes them): marked, as ids may repeat.
    if replace_slide {
        for s in pptx::Pptx::shapes(&p.slides[si].doc).iter().filter(|s| !s.id.contains('.')) {
            text::at_mut(&mut p.slides[si].doc.root, &s.path).set_plain("docu-old", "1");
        }
    }
    let theme = render::look::web_theme(p, si);
    let page = {
        let pkg = &p.pkg;
        let b2 = base.to_path_buf();
        let images = move |s: &str| {
            let part = s.trim_start_matches('/');
            let bytes = if pkg.has(part) { pkg.zip.read(part).ok() } else { None }.or_else(|| web::image_bytes(s, &b2))?;
            web::natural_px(&bytes)
        };
        let setup = web::Setup {
            theme,
            root_pt: 18.0,
            width: region.w as f32 / 9525.0,
            height: region.h as f32 / 9525.0,
            extra_css: "html, body { height: 100% }\n[data-ph], [data-from] { display: none !important }\n".into(),
            fonts,
            images: &images,
        };
        web::prepare_dom(dom, base, &setup)
    };
    let placed = web::to_pptx::place(p, si, &page, region, fonts)?;
    let mut lines = placed.lines;
    if let Some(old_addr) = replace {
        p.delete(&old_addr)?;
        lines.push(format!("{old_addr}: replaced by the page"));
    }
    if replace_slide {
        // Old shapes out (the placeholders the page filled stay), and what only they used.
        let doomed: Vec<String> = pptx::Pptx::shapes(&p.slides[si].doc).iter().filter(|s| !s.id.contains('.')).filter(|s| text::at(&p.slides[si].doc.root, &s.path).attr("docu-old").is_some()).map(|s| format!("s{}.{}", si + 1, s.id)).collect();
        for a2 in doomed.iter().rev() {
            p.delete(a2)?;
        }
        for s in pptx::Pptx::shapes(&p.slides[si].doc).iter().filter(|s| !s.id.contains('.')) {
            text::at_mut(&mut p.slides[si].doc.root, &s.path).remove_attr(xml::NONE, "docu-old");
        }
        p.tidy_slide_rels(si);
        lines.insert(0, format!("s{}: {} old shape{} removed", si + 1, doomed.len(), if doomed.len() == 1 { "" } else { "s" }));
    }
    for w in placed.warnings {
        lines.push(format!("warning: {w}"));
    }
    Ok((si, lines))
}

#[cfg(not(feature = "render"))]
fn html_insert(_d: &mut AnyDoc, _a: &Args, _replace: bool) -> Result<Outcome> {
    Err(err("this docu was built without layout (the render feature)"))
}

fn like_args(d: &AnyDoc, a: &Args, target: Option<&str>) -> Result<Vec<String>> {
    let Some(src) = a.get(&["--like"]) else { return Ok(Vec::new()) };
    #[cfg(feature = "render")]
    {
        let l = render::look::like_props(d, src, target)?;
        Ok(render::look::args(&l))
    }
    #[cfg(not(feature = "render"))]
    {
        let _ = (d, src, target);
        Err(err("this docu was built without rendering, which --like needs"))
    }
}

/// Whether `style ADDR --like SRC` names two shapes of a presentation.
fn shape_to_shape(d: &AnyDoc, a: &Args) -> Result<bool> {
    let AnyDoc::Pptx(p) = d else { return Ok(false) };
    let (Some(t), Some(s)) = (a.pos.get(1), a.get(&["--like"])) else { return Ok(false) };
    Ok(matches!(p.resolve(t)?, pptx::Target::Shape(..)) && matches!(p.resolve(s)?, pptx::Target::Shape(..)))
}

/// The look of `src` as property words for `style` on `target`.
fn like_words(d: &AnyDoc, src: &str, target: &str) -> Result<Vec<String>> {
    #[cfg(feature = "render")]
    {
        Ok(render::look::args(&render::look::like_props(d, src, Some(target))?))
    }
    #[cfg(not(feature = "render"))]
    {
        let _ = (d, src, target);
        Err(err("this docu was built without rendering, which --like needs"))
    }
}

/// Numbers and ranges: "1,4,4,11", "1-3,7".
fn parse_list(s: &str) -> Result<Vec<usize>> {
    let mut v = Vec::new();
    for part in s.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let part = part.trim_start_matches('s');
        let bad = || err(format!("bad slide list {s:?} (1,4,4,11 or 1-3,7)"));
        match part.split_once('-') {
            Some((x, y)) => {
                let (x, y): (usize, usize) = (x.trim().parse().map_err(|_| bad())?, y.trim().trim_start_matches('s').parse().map_err(|_| bad())?);
                if x == 0 || y < x {
                    return Err(bad());
                }
                v.extend(x..=y);
            }
            None => {
                let n: usize = part.parse().map_err(|_| bad())?;
                if n == 0 {
                    return Err(bad());
                }
                v.push(n);
            }
        }
    }
    Ok(v)
}

/// `docu copy`: shapes (s3.sh4, ranges s3.sh4-7, by name) onto slide `dest`, where they were or
/// moved together so the first's top-left corner is at x=, y=.
fn copy_shapes(p: &mut pptx::Pptx, srcs: &[String], dest: usize, props: &Props) -> Result<Vec<String>> {
    #[cfg(feature = "render")]
    {
        // Ranges of shapes: s3.sh4-7.
        let mut addrs: Vec<String> = Vec::new();
        for s in srcs {
            match s.rsplit_once(".sh").map(|(head, tail)| (head, tail.split_once('-'))) {
                Some((head, Some((x, y)))) if !s.contains('[') => {
                    let (x, y): (usize, usize) = (x.parse().map_err(|_| err(format!("bad range {s:?}")))?, y.trim_start_matches("sh").parse().map_err(|_| err(format!("bad range {s:?}")))?);
                    addrs.extend((x..=y).map(|k| format!("{head}.sh{k}")));
                }
                _ => addrs.push(s.clone()),
            }
        }
        let mut items: Vec<(usize, String, xml::Element)> = Vec::new();
        for addr in &addrs {
            match p.resolve(addr)? {
                pptx::Target::Shape(si, loc) => items.push((si, format!("s{}.{}", si + 1, loc.id), render::look::standalone(p, si, &loc)?)),
                _ => return Err(err(format!("{addr} is not a shape (copy takes shapes: s3.sh4; a slide: docu slide FILE dup N)"))),
            }
        }
        if props.x.is_some() || props.y.is_some() {
            let origins: Vec<(i64, i64)> = items.iter().filter_map(|(_, _, e)| render::look::origin(e)).collect();
            let (mx, my) = (origins.iter().map(|o| o.0).min().unwrap_or(0), origins.iter().map(|o| o.1).min().unwrap_or(0));
            let dx = props.x.map(|x| dml::emu(x) - mx).unwrap_or(0);
            let dy = props.y.map(|y| dml::emu(y) - my).unwrap_or(0);
            for (_, _, e) in items.iter_mut() {
                render::look::shift(e, dx, dy);
            }
        }
        let mut lines = Vec::new();
        // Shapes from one slide at a time (their pictures and links come with them).
        let mut i = 0;
        while i < items.len() {
            let si = items[i].0;
            let mut j = i;
            while j < items.len() && items[j].0 == si {
                j += 1;
            }
            let group: Vec<(usize, String, xml::Element)> = items[i..j].to_vec();
            let names: Vec<String> = group.iter().map(|g| g.1.clone()).collect();
            let new = p.paste_shapes(si, group.into_iter().map(|g| g.2).collect(), dest)?;
            for (o, n) in names.iter().zip(&new) {
                lines.push(format!("copied {o} to {n}"));
            }
            i = j;
        }
        Ok(lines)
    }
    #[cfg(not(feature = "render"))]
    {
        let _ = (p, srcs, dest, props);
        Err(err("this docu was built without rendering, which copy needs"))
    }
}

/// `textbox SLIDE TEXT --like SHAPE`: a copy of the shape with the text (each line a paragraph
/// in the look of the one at its place), where x= y= w= h= put it.
fn textbox_like(p: &mut pptx::Pptx, si: usize, src: &str, text_in: &str, props: &Props) -> Result<String> {
    #[cfg(feature = "render")]
    {
        let (from, mut el) = match p.resolve(src)? {
            pptx::Target::Shape(s, loc) => (s, render::look::standalone(p, s, &loc)?),
            _ => return Err(err(format!("--like {src}: a shape (s3.sh4) for a text box"))),
        };
        let tb = el.child_mut(xml::P, "txBody").ok_or_else(|| err(format!("{src} holds no text")))?;
        pptx::set_body_text(tb, &text::unescape(text_in));
        let addr = p.paste_shapes(from, vec![el], si)?.remove(0);
        if !props.keys.is_empty() {
            p.style(&addr, props, None)?;
        }
        Ok(addr)
    }
    #[cfg(not(feature = "render"))]
    {
        let _ = (p, si, src, text_in, props);
        Err(err("this docu was built without rendering, which --like needs"))
    }
}

/// Sorts addresses so that later ones (in document order) come last: story, then numbers.
fn sort_key(a: &str) -> (String, Vec<usize>) {
    let mut story = String::new();
    let mut nums = Vec::new();
    for part in a.split('.') {
        let digits: String = part.chars().skip_while(|c| !c.is_ascii_digit()).take_while(|c| c.is_ascii_digit()).collect();
        let head: String = part.chars().take_while(|c| !c.is_ascii_digit()).collect();
        if matches!(head.as_str(), "hdr" | "ftr" | "fn" | "en" | "cmt") && nums.is_empty() {
            story = part.to_string();
            continue;
        }
        nums.push(digits.parse().unwrap_or(0));
    }
    (story, nums)
}

fn read_csv(s: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match (c, quoted) {
            ('"', true) if it.peek() == Some(&'"') => {
                cell.push('"');
                it.next();
            }
            ('"', true) => quoted = false,
            ('"', false) if cell.is_empty() => quoted = true,
            (',', false) => row.push(std::mem::take(&mut cell)),
            ('\r', false) => {}
            ('\n', false) => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            (c, _) => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}

/// Splits a batch line like a shell: quotes ('…', "…"), backslash escapes outside single
/// quotes (`\"`, `\\`; `\n` and `\t` are kept for the commands to read).
fn split_words(line: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_word = false;
    let mut it = line.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\'' => {
                in_word = true;
                loop {
                    match it.next() {
                        Some('\'') => break,
                        Some(c) => cur.push(c),
                        None => return Err(err("unterminated '")),
                    }
                }
            }
            '"' => {
                in_word = true;
                loop {
                    match it.next() {
                        Some('"') => break,
                        Some('\\') => match it.next() {
                            Some(c @ ('"' | '\\' | '$' | '`')) => cur.push(c),
                            Some(c) => {
                                cur.push('\\');
                                cur.push(c);
                            }
                            None => return Err(err("unterminated \"")),
                        },
                        Some(c) => cur.push(c),
                        None => return Err(err("unterminated \"")),
                    }
                }
            }
            '\\' => {
                in_word = true;
                match it.next() {
                    Some(c @ (' ' | '"' | '\'' | '\\')) => cur.push(c),
                    Some(c) => {
                        cur.push('\\');
                        cur.push(c);
                    }
                    None => {}
                }
            }
            c if c.is_whitespace() => {
                if in_word {
                    out.push(std::mem::take(&mut cur));
                    in_word = false;
                }
            }
            c => {
                in_word = true;
                cur.push(c);
            }
        }
    }
    if in_word {
        out.push(cur);
    }
    Ok(out)
}

//! Rich Text Format (.rtf), edited in part: the file is read as tokens, each character of a
//! paragraph knows the bytes it came from (a text run, `\'hh` code page bytes, `\uN` with its
//! fallback, `\tab`), and an edit splices only those bytes — control words, groups and everything
//! it does not name stay as written. New text is written as RTF wants it (`\{`, `\uN?`, `\tab`);
//! a look is a group around the text (`{\b …}`), a paragraph's look set at its start and undone
//! after its end. Stories: the body, headers and footers (`hdr1`, `ftr1`), footnotes (`fn1`).

use crate::model::{Item, Match, Outline, RunInfo};
use crate::props::{Color, Props, Vert};
use crate::text::{self, Finder};
use crate::{err, Result};
use std::fmt::Write as _;

mod to_docx;

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Open,
    Close,
    /// A control word, its parameter, and whether a space ended it (part of the token).
    Word(String, Option<i32>, bool),
    /// A control symbol (`\~`, `\{`), not `\'`.
    Sym(u8),
    /// `\'hh`.
    Hex(u8),
    Text,
}

#[derive(Clone, Debug)]
struct T {
    tok: Tok,
    start: usize,
    end: usize,
}

fn tokenize(s: &[u8]) -> Vec<T> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let st = i;
        match s[i] {
            b'{' => {
                i += 1;
                out.push(T { tok: Tok::Open, start: st, end: i });
            }
            b'}' => {
                i += 1;
                out.push(T { tok: Tok::Close, start: st, end: i });
            }
            b'\\' => {
                i += 1;
                let Some(&c) = s.get(i) else { break };
                if c.is_ascii_alphabetic() {
                    let ns = i;
                    while i < s.len() && s[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    let name = String::from_utf8_lossy(&s[ns..i]).into_owned();
                    let ps = i;
                    if i < s.len() && s[i] == b'-' {
                        i += 1;
                    }
                    while i < s.len() && s[i].is_ascii_digit() {
                        i += 1;
                    }
                    let arg = std::str::from_utf8(&s[ps..i]).ok().and_then(|a| a.parse::<i32>().ok());
                    let space = i < s.len() && s[i] == b' ';
                    if space {
                        i += 1;
                    }
                    out.push(T { tok: Tok::Word(name, arg, space), start: st, end: i });
                } else if c == b'\'' {
                    let h = s.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok()).unwrap_or(b'?');
                    i = (i + 3).min(s.len());
                    out.push(T { tok: Tok::Hex(h), start: st, end: i });
                } else if c == b'\r' || c == b'\n' {
                    // `\` + line end: a paragraph mark.
                    i += 1;
                    out.push(T { tok: Tok::Word("par".into(), None, false), start: st, end: i });
                } else {
                    i += 1;
                    out.push(T { tok: Tok::Sym(c), start: st, end: i });
                }
            }
            b'\r' | b'\n' => {
                // Line ends are not text in RTF: a token of their own (skipped).
                while i < s.len() && (s[i] == b'\r' || s[i] == b'\n') {
                    i += 1;
                }
                out.push(T { tok: Tok::Sym(b'\n'), start: st, end: i });
            }
            _ => {
                while i < s.len() && !matches!(s[i], b'{' | b'}' | b'\\' | b'\r' | b'\n') {
                    i += 1;
                }
                out.push(T { tok: Tok::Text, start: st, end: i });
            }
        }
    }
    out
}

/// Character formatting in effect.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cf {
    pub b: bool,
    pub i: bool,
    pub ul: u8,
    pub strike: bool,
    pub fs: i32,
    pub f: i32,
    pub cf: i32,
    pub hl: i32,
    pub sup: i8,
    pub caps: bool,
    pub hidden: bool,
}

/// Paragraph formatting in effect.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pf {
    pub align: u8,
    pub li: i32,
    pub ri: i32,
    pub fi: i32,
    pub sb: i32,
    pub sa: i32,
    pub sl: i32,
    pub slmult: bool,
    pub intbl: bool,
    pub page_break: bool,
}

#[derive(Clone, Debug)]
pub struct Ch {
    pub c: char,
    /// The byte ranges of the source it came from (a `\u` and its fallback: two or more).
    spans: Vec<(usize, usize)>,
    pub cf: Cf,
    /// The innermost group (index of its `{` token).
    group: usize,
    uc: i32,
    /// An object (a picture): shown, not edited inside.
    pub atom: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Para {
    pub story: usize,
    pub chars: Vec<Ch>,
    pub pf: Pf,
    /// The byte range of the token ending the paragraph (`\par`, `\cell`); None at the end.
    end: Option<(usize, usize)>,
    end_kind: &'static str,
    /// Where text for an empty paragraph goes (before its end), and the state there.
    insert_at: usize,
    insert_uc: i32,
    /// The table cell: (table, row, column).
    pub cell: Option<(usize, usize, usize)>,
    /// Where the paragraph begins (after the previous one's end).
    begin: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Table {
    pub rows: usize,
    pub cols: usize,
    /// Cell right edges (twips) of the first row.
    pub widths: Vec<i32>,
}

pub struct Rtf {
    src: Vec<u8>,
    pub paras: Vec<Para>,
    pub stories: Vec<(String, String)>,
    pub tables: Vec<Table>,
    pub fonts: Vec<(i32, String, Option<&'static encoding_rs::Encoding>)>,
    pub colors: Vec<Option<String>>,
    pub pictures: Vec<(String, Vec<u8>, i32, i32)>,
    pub kind: &'static str,
    pub warnings: Vec<String>,
}

fn codepage(n: i32) -> Option<&'static encoding_rs::Encoding> {
    use encoding_rs::*;
    Some(match n {
        949 => EUC_KR,
        932 => SHIFT_JIS,
        936 => GBK,
        950 => BIG5,
        1250 => WINDOWS_1250,
        1251 => WINDOWS_1251,
        1252 => WINDOWS_1252,
        1253 => WINDOWS_1253,
        1254 => WINDOWS_1254,
        1255 => WINDOWS_1255,
        1256 => WINDOWS_1256,
        1257 => WINDOWS_1257,
        1258 => WINDOWS_1258,
        874 => WINDOWS_874,
        65001 => UTF_8,
        _ => return None,
    })
}

fn charset_cp(cs: i32) -> Option<i32> {
    Some(match cs {
        129 | 130 => 949,
        128 => 932,
        134 => 936,
        136 => 950,
        238 => 1250,
        204 => 1251,
        0 => 1252,
        161 => 1253,
        162 => 1254,
        177 => 1255,
        178 => 1256,
        186 => 1257,
        222 => 874,
        _ => return None,
    })
}

/// Destinations whose text is not the document's.
fn skipped(name: &str) -> bool {
    matches!(
        name,
        "fonttbl" | "colortbl" | "stylesheet" | "info" | "listtable" | "listoverridetable" | "rsidtbl" | "generator" | "xmlnstbl" | "themedata" | "colorschememapping" | "datastore"
            | "latentstyles" | "fldinst" | "pntext" | "pntxta" | "pntxtb" | "listtext" | "bkmkstart" | "bkmkend" | "object" | "objdata" | "filetbl" | "revtbl" | "pgdsctbl"
            | "mmathPr" | "shp" | "shpinst" | "shptxt" | "nonshppict" | "blipuid" | "picprop" | "template" | "userprops" | "docvar" | "atnid" | "atnauthor" | "annotation"
            | "atrfstart" | "atrfend" | "xe" | "tc" | "pn" | "protusertbl" | "background" | "passwordhash" | "falt" | "panose" | "fname" | "upr" | "ud"
    )
}

struct Group {
    cf: Cf,
    pf: Pf,
    uc: i32,
    story: usize,
    skip: bool,
    open: usize,
    /// A `\pict` being read: its hex.
    pict: bool,
}

impl Rtf {
    pub fn open(data: Vec<u8>) -> Result<Rtf> {
        if !data.starts_with(b"{\\rtf") {
            return Err(err("not RTF"));
        }
        let mut r = Rtf { src: data, paras: Vec::new(), stories: Vec::new(), tables: Vec::new(), fonts: Vec::new(), colors: Vec::new(), pictures: Vec::new(), kind: "rtf", warnings: Vec::new() };
        r.scan();
        Ok(r)
    }

    /// Reads the tokens: paragraphs and their characters, stories, tables, fonts, colours.
    fn scan(&mut self) {
        let toks = tokenize(&self.src);
        let s = &self.src;
        self.paras.clear();
        self.stories.clear();
        self.tables.clear();
        self.fonts.clear();
        self.colors.clear();
        self.pictures.clear();
        let mut ansi = codepage(1252);
        let mut deff = 0;
        // Font table and colour table first (they may come after use in odd files).
        {
            let mut depth = 0;
            let mut in_font: Option<usize> = None;
            let mut in_color: Option<usize> = None;
            let mut fid = 0;
            let mut fcs = None;
            let mut fname = String::new();
            let mut color = (0, 0, 0, false);
            for t in &toks {
                match &t.tok {
                    Tok::Open => depth += 1,
                    Tok::Close => {
                        if in_font == Some(depth) {
                            in_font = None;
                        } else if in_font.is_some() && depth == in_font.unwrap() + 1 && !fname.is_empty() {
                            self.fonts.push((fid, fname.trim_end_matches(';').trim().to_string(), fcs.and_then(charset_cp).and_then(codepage)));
                            fname.clear();
                            fcs = None;
                        }
                        if in_color == Some(depth) {
                            in_color = None;
                        }
                        depth -= 1;
                    }
                    Tok::Word(w, a, _) => match w.as_str() {
                        "ansicpg" => ansi = a.and_then(codepage).or(ansi),
                        "deff" => deff = a.unwrap_or(0),
                        "fonttbl" => in_font = Some(depth),
                        "colortbl" => {
                            in_color = Some(depth);
                            color = (0, 0, 0, false);
                        }
                        "f" if in_font.is_some() => {
                            if !fname.is_empty() {
                                self.fonts.push((fid, fname.trim_end_matches(';').trim().to_string(), fcs.and_then(charset_cp).and_then(codepage)));
                                fname.clear();
                                fcs = None;
                            }
                            fid = a.unwrap_or(0);
                        }
                        "fcharset" if in_font.is_some() => fcs = *a,
                        "red" if in_color.is_some() => color = (a.unwrap_or(0), color.1, color.2, true),
                        "green" if in_color.is_some() => color = (color.0, a.unwrap_or(0), color.2, true),
                        "blue" if in_color.is_some() => color = (color.0, color.1, a.unwrap_or(0), true),
                        _ => {}
                    },
                    Tok::Text if in_font.is_some() && depth == in_font.unwrap() + 1 => {
                        fname.push_str(&String::from_utf8_lossy(&s[t.start..t.end]));
                    }
                    Tok::Text if in_color == Some(depth) => {
                        for b in &s[t.start..t.end] {
                            if *b == b';' {
                                self.colors.push(if color.3 { Some(format!("{:02X}{:02X}{:02X}", color.0, color.1, color.2)) } else { None });
                                color = (0, 0, 0, false);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        let font_cp = |fonts: &[(i32, String, Option<&'static encoding_rs::Encoding>)], f: i32| fonts.iter().find(|x| x.0 == f).and_then(|x| x.2);
        let mut stack: Vec<Group> = vec![Group { cf: Cf { fs: 24, f: deff, ..Default::default() }, pf: Pf::default(), uc: 1, story: 0, skip: false, open: 0, pict: false }];
        // What the outer story was doing when a header, footer or note began.
        let mut story_stack: Vec<(Vec<Ch>, usize)> = Vec::new();
        let mut paras: Vec<Para> = Vec::new();
        let mut cur: Vec<Ch> = Vec::new();
        let mut begin = 0usize;
        let mut pending_skip = 0i32; // fallback characters still to skip after \u
        let mut skip_owner: Option<usize> = None; // the char a fallback belongs to
        let mut dbcs: Vec<(u8, usize, usize)> = Vec::new(); // pending lead bytes of \'hh pairs
        let mut star = false;
        let mut stories: Vec<(String, String)> = Vec::new();
        let mut counts = (0, 0, 0, 0); // hdr, ftr, fn, en
        let mut table: Option<usize> = None;
        let mut row = 0usize;
        let mut col = 0usize;
        let mut first_row_widths: Vec<i32> = Vec::new();
        let mut pict_hex = String::new();
        let mut pict_kind = String::new();
        let mut pict_size = (0, 0);
        let mut row_has_cells = false;
        macro_rules! flush_dbcs {
            ($g:expr) => {
                if !dbcs.is_empty() {
                    let bytes: Vec<u8> = dbcs.iter().map(|x| x.0).collect();
                    let enc = font_cp(&self.fonts, $g.cf.f).or(ansi).unwrap_or(encoding_rs::WINDOWS_1252);
                    let (text, _) = enc.decode_without_bom_handling(&bytes);
                    let chars: Vec<char> = text.chars().collect();
                    // Each decoded character takes the bytes it came from (a pair for a DBCS).
                    let mut bi = 0;
                    for c in chars {
                        let n = enc.encode(&c.to_string()).0.len().max(1);
                        let spans: Vec<(usize, usize)> = dbcs[bi..(bi + n).min(dbcs.len())].iter().map(|x| (x.1, x.2)).collect();
                        bi += n;
                        if spans.is_empty() {
                            break;
                        }
                        cur.push(Ch { c, spans, cf: $g.cf.clone(), group: $g.open, uc: $g.uc, atom: None });
                    }
                    dbcs.clear();
                }
            };
        }
        for (k, t) in toks.iter().enumerate() {
            let g_skip = stack.last().map(|g| g.skip).unwrap_or(false);
            match &t.tok {
                Tok::Open => {
                    let top = stack.last().unwrap();
                    let g = Group { cf: top.cf.clone(), pf: top.pf.clone(), uc: top.uc, story: top.story, skip: top.skip, open: k, pict: false };
                    stack.push(g);
                    star = false;
                }
                Tok::Close => {
                    {
                        let top = stack.last().unwrap();
                        flush_dbcs!(top);
                    }
                    if stack.len() > 1 {
                        let g = stack.pop().unwrap();
                        if g.pict && !pict_hex.is_empty() {
                            let bytes: Vec<u8> = (0..pict_hex.len() / 2).filter_map(|i| u8::from_str_radix(&pict_hex[i * 2..i * 2 + 2], 16).ok()).collect();
                            let n = self.pictures.len() + 1;
                            self.pictures.push((pict_kind.clone(), bytes, pict_size.0, pict_size.1));
                            if !g_skip_parent(&stack) {
                                cur.push(Ch { c: '\u{FFFC}', spans: Vec::new(), cf: stack.last().unwrap().cf.clone(), group: stack.last().unwrap().open, uc: 1, atom: Some(format!("[image {n}]")) });
                            }
                            pict_hex.clear();
                        }
                        // A story's group ends: its last paragraph, and back to the outer story.
                        if g.story != stack.last().unwrap().story {
                            if !cur.is_empty() {
                                paras.push(Para { story: g.story, chars: std::mem::take(&mut cur), pf: g.pf.clone(), end: None, end_kind: "", insert_at: t.start, insert_uc: g.uc, cell: None, begin });
                            }
                            if let Some((c, b)) = story_stack.pop() {
                                cur = c;
                                begin = b;
                            }
                            let id = &stories[g.story - 1].0;
                            if id.starts_with("fn") || id.starts_with("en") {
                                let top = stack.last().unwrap();
                                cur.push(Ch { c: '\u{FFFC}', spans: Vec::new(), cf: top.cf.clone(), group: top.open, uc: top.uc, atom: Some(format!("[^{id}]")) });
                            }
                        }
                    }
                    pending_skip = 0;
                }
                Tok::Word(w, a, _) => {
                    {
                        let top = stack.last().unwrap();
                        flush_dbcs!(top);
                    }
                    let a = *a;
                    let on = a.map(|v| v != 0).unwrap_or(true);
                    if star && !matches!(w.as_str(), "shppict" | "footnote" | "header" | "headerl" | "headerr" | "headerf" | "footer" | "footerl" | "footerr" | "footerf") {
                        // An unknown \* destination: skipped.
                        stack.last_mut().unwrap().skip = true;
                        star = false;
                    }
                    if skipped(w) {
                        stack.last_mut().unwrap().skip = true;
                        continue;
                    }
                    let g = stack.last_mut().unwrap();
                    match w.as_str() {
                        "header" | "headerl" | "headerr" | "headerf" | "footer" | "footerl" | "footerr" | "footerf" | "footnote" => {
                            star = false;
                            let (pre, label) = if w.starts_with("header") {
                                counts.0 += 1;
                                ("hdr", format!("hdr{}", counts.0))
                            } else if w.starts_with("footer") {
                                counts.1 += 1;
                                ("ftr", format!("ftr{}", counts.1))
                            } else {
                                counts.2 += 1;
                                ("fn", format!("fn{}", counts.2))
                            };
                            let what = match w.as_str() {
                                "headerl" | "footerl" => " (left pages)",
                                "headerr" | "footerr" => " (right pages)",
                                "headerf" | "footerf" => " (first page)",
                                _ => "",
                            };
                            let word = match pre {
                                "hdr" => "header",
                                "ftr" => "footer",
                                _ => "footnote",
                            };
                            stories.push((label, format!("{word}{what}")));
                            // The outer story's paragraph waits until the group ends.
                            story_stack.push((std::mem::take(&mut cur), begin));
                            g.story = stories.len();
                            begin = t.end;
                        }
                        "ftnalt" => {
                            if let Some(l) = stories.last_mut() {
                                counts.2 -= 1;
                                counts.3 += 1;
                                l.0 = format!("en{}", counts.3);
                                l.1 = "endnote".into();
                            }
                        }
                        "pict" => {
                            g.pict = true;
                            pict_kind = "png".into();
                            pict_size = (0, 0);
                        }
                        "pngblip" => pict_kind = "png".into(),
                        "jpegblip" => pict_kind = "jpeg".into(),
                        "emfblip" => pict_kind = "emf".into(),
                        "wmetafile" => pict_kind = "wmf".into(),
                        "picwgoal" => pict_size.0 = a.unwrap_or(0),
                        "pichgoal" => pict_size.1 = a.unwrap_or(0),
                        "uc" => g.uc = a.unwrap_or(1),
                        "plain" => {
                            let f = g.cf.f;
                            g.cf = Cf { fs: 24, f, ..Default::default() };
                            g.cf.f = deff;
                        }
                        "b" => g.cf.b = on,
                        "i" => g.cf.i = on,
                        "ul" => g.cf.ul = if on { 1 } else { 0 },
                        "uldb" => g.cf.ul = 2,
                        "ulw" | "uld" | "uldash" | "ulwave" | "ulth" => g.cf.ul = 1,
                        "ulnone" => g.cf.ul = 0,
                        "strike" | "striked" => g.cf.strike = on,
                        "fs" => g.cf.fs = a.unwrap_or(24),
                        "f" => g.cf.f = a.unwrap_or(0),
                        "cf" => g.cf.cf = a.unwrap_or(0),
                        "highlight" | "cb" | "chcbpat" => g.cf.hl = a.unwrap_or(0),
                        "super" => g.cf.sup = 1,
                        "sub" => g.cf.sup = -1,
                        "nosupersub" => g.cf.sup = 0,
                        "caps" => g.cf.caps = on,
                        "v" => g.cf.hidden = on,
                        "pard" => g.pf = Pf::default(),
                        "ql" => g.pf.align = 0,
                        "qc" => g.pf.align = 1,
                        "qr" => g.pf.align = 2,
                        "qj" | "qd" => g.pf.align = 3,
                        "li" => g.pf.li = a.unwrap_or(0),
                        "ri" => g.pf.ri = a.unwrap_or(0),
                        "fi" => g.pf.fi = a.unwrap_or(0),
                        "sb" => g.pf.sb = a.unwrap_or(0),
                        "sa" => g.pf.sa = a.unwrap_or(0),
                        "sl" => g.pf.sl = a.unwrap_or(0),
                        "slmult" => g.pf.slmult = on,
                        "pagebb" => g.pf.page_break = true,
                        "intbl" => g.pf.intbl = true,
                        "trowd" => {
                            if table.is_none() {
                                self.tables.push(Table::default());
                                table = Some(self.tables.len() - 1);
                                row = 0;
                                first_row_widths.clear();
                            }
                            col = 0;
                            row_has_cells = false;
                        }
                        "cellx" => {
                            if let Some(ti) = table {
                                if row == 0 {
                                    first_row_widths.push(a.unwrap_or(0));
                                    self.tables[ti].widths = first_row_widths.clone();
                                }
                            }
                        }
                        "u" if !g.skip => {
                            let v = a.unwrap_or(0);
                            let v = if v < 0 { (v + 65536) as u32 } else { v as u32 };
                            let c = char::from_u32(v).unwrap_or('\u{FFFD}');
                            // Surrogate pairs come as two \u.
                            if (0xDC00..0xE000).contains(&v) {
                                if let Some(last) = cur.last_mut() {
                                    if (0xD800..0xDC00).contains(&(last.c as u32)) {
                                        let hi = last.c as u32;
                                        last.c = char::from_u32(0x10000 + ((hi - 0xD800) << 10) + (v - 0xDC00)).unwrap_or('\u{FFFD}');
                                        last.spans.push((t.start, t.end));
                                        pending_skip = g.uc;
                                        skip_owner = Some(cur.len() - 1);
                                        continue;
                                    }
                                }
                            }
                            cur.push(Ch { c: if (0xD800..0xDC00).contains(&v) { char::from_u32(v).unwrap_or('\u{FFFD}') } else { c }, spans: vec![(t.start, t.end)], cf: g.cf.clone(), group: g.open, uc: g.uc, atom: None });
                            if (0xD800..0xDC00).contains(&v) {
                                // Keep the high half as a placeholder char until the low comes.
                                cur.last_mut().unwrap().c = unsafe_hi(v);
                            }
                            pending_skip = g.uc;
                            skip_owner = Some(cur.len() - 1);
                        }
                        "tab" | "line" | "emdash" | "endash" | "bullet" | "lquote" | "rquote" | "ldblquote" | "rdblquote" | "emspace" | "enspace" | "qmspace" | "zwj" | "zwnj" | "ltrmark" | "rtlmark"
                            if !g.skip =>
                        {
                            let c = match w.as_str() {
                                "tab" => '\t',
                                "line" => '\n',
                                "emdash" => '—',
                                "endash" => '–',
                                "bullet" => '•',
                                "lquote" => '‘',
                                "rquote" => '’',
                                "ldblquote" => '“',
                                "rdblquote" => '”',
                                "emspace" => '\u{2003}',
                                "enspace" => '\u{2002}',
                                "qmspace" => '\u{2005}',
                                "zwj" => '\u{200D}',
                                "zwnj" => '\u{200C}',
                                "ltrmark" => '\u{200E}',
                                _ => '\u{200F}',
                            };
                            cur.push(Ch { c, spans: vec![(t.start, t.end)], cf: g.cf.clone(), group: g.open, uc: g.uc, atom: None });
                            pending_skip = 0;
                        }
                        "par" | "sect" | "page" | "cell" | "nestcell" | "row" | "nestrow" if !g.skip => {
                            let story = g.story;
                            let uc = g.uc;
                            let pf = g.pf.clone();
                            let kind = match w.as_str() {
                                "cell" | "nestcell" => "cell",
                                "row" | "nestrow" => "row",
                                _ => "par",
                            };
                            if kind == "row" {
                                if let Some(ti) = table {
                                    if row_has_cells {
                                        row += 1;
                                        self.tables[ti].rows = row;
                                    }
                                    col = 0;
                                    row_has_cells = false;
                                }
                                begin = t.end;
                                continue;
                            }
                            let cell = if pf.intbl { table.map(|ti| (ti, row, col)) } else { None };
                            if !pf.intbl && table.is_some() {
                                table = None;
                            }
                            paras.push(Para { story, chars: std::mem::take(&mut cur), pf: pf.clone(), end: Some((t.start, t.end)), end_kind: kind, insert_at: t.start, insert_uc: uc, cell, begin });
                            begin = t.end;
                            if kind == "cell" {
                                if let Some(ti) = table {
                                    col += 1;
                                    row_has_cells = true;
                                    self.tables[ti].cols = self.tables[ti].cols.max(col);
                                }
                            }
                            pending_skip = 0;
                        }
                        _ => {}
                    }
                }
                Tok::Sym(c) => {
                    if *c == b'\n' {
                        continue;
                    }
                    {
                        let top = stack.last().unwrap();
                        flush_dbcs!(top);
                    }
                    if *c == b'*' {
                        star = true;
                        continue;
                    }
                    if g_skip {
                        continue;
                    }
                    let g = stack.last().unwrap();
                    let ch = match c {
                        b'~' => '\u{00A0}',
                        b'-' => '\u{00AD}',
                        b'_' => '\u{2011}',
                        b'\\' => '\\',
                        b'{' => '{',
                        b'}' => '}',
                        _ => continue,
                    };
                    if pending_skip > 0 {
                        pending_skip -= 1;
                        if let Some(o) = skip_owner {
                            if let Some(ch) = cur.get_mut(o) {
                                ch.spans.push((t.start, t.end));
                            }
                        }
                        continue;
                    }
                    cur.push(Ch { c: ch, spans: vec![(t.start, t.end)], cf: g.cf.clone(), group: g.open, uc: g.uc, atom: None });
                }
                Tok::Hex(h) => {
                    if g_skip {
                        if stack.last().map(|g| g.pict).unwrap_or(false) {
                            let _ = write!(pict_hex, "{h:02x}");
                        }
                        continue;
                    }
                    if pending_skip > 0 {
                        pending_skip -= 1;
                        if let Some(o) = skip_owner {
                            if let Some(ch) = cur.get_mut(o) {
                                ch.spans.push((t.start, t.end));
                            }
                        }
                        continue;
                    }
                    dbcs.push((*h, t.start, t.end));
                }
                Tok::Text => {
                    let top = stack.last().unwrap();
                    if top.pict {
                        pict_hex.extend(s[t.start..t.end].iter().filter(|b| b.is_ascii_hexdigit()).map(|b| *b as char));
                        continue;
                    }
                    if g_skip {
                        continue;
                    }
                    flush_dbcs!(top);
                    let g = stack.last().unwrap();
                    let bytes = &s[t.start..t.end];
                    let enc = font_cp(&self.fonts, g.cf.f).or(ansi).unwrap_or(encoding_rs::WINDOWS_1252);
                    // Text runs are ASCII in well-formed RTF; other bytes decode by the code page.
                    let mut pos = t.start;
                    let text: String = if bytes.is_ascii() { String::from_utf8_lossy(bytes).into_owned() } else { enc.decode_without_bom_handling(bytes).0.into_owned() };
                    for c in text.chars() {
                        let n = if bytes.is_ascii() { 1 } else { enc.encode(&c.to_string()).0.len().max(1) };
                        let span = (pos, (pos + n).min(t.end));
                        pos = span.1;
                        if pending_skip > 0 {
                            pending_skip -= 1;
                            if let Some(o) = skip_owner {
                                if let Some(ch) = cur.get_mut(o) {
                                    ch.spans.push(span);
                                }
                            }
                            continue;
                        }
                        cur.push(Ch { c, spans: vec![span], cf: g.cf.clone(), group: g.open, uc: g.uc, atom: None });
                    }
                }
            }
        }
        if !cur.is_empty() {
            let at = self.src.iter().rposition(|b| *b == b'}').unwrap_or(self.src.len());
            paras.push(Para { story: 0, chars: cur, pf: Pf::default(), end: None, end_kind: "", insert_at: at, insert_uc: 1, cell: None, begin });
        }
        // Fix up high surrogate placeholders left alone.
        for p in &mut paras {
            for ch in &mut p.chars {
                if (0xE000..0xE400).contains(&(ch.c as u32)) && ch.spans.len() == 1 && self.src[ch.spans[0].0..].starts_with(b"\\u") {
                    ch.c = '\u{FFFD}';
                }
            }
        }
        self.paras = paras;
        self.stories = stories;
    }

    pub fn text_of(p: &Para) -> String {
        p.chars.iter().map(|c| c.c).collect()
    }

    fn display(p: &Para) -> String {
        p.chars.iter().map(|c| c.atom.clone().unwrap_or_else(|| c.c.to_string())).collect()
    }

    /// Paragraph addresses: body `p1`…, stories `hdr1.p1`.
    fn addrs(&self) -> Vec<String> {
        let mut counts = vec![0usize; self.stories.len() + 1];
        self.paras
            .iter()
            .map(|p| {
                counts[p.story] += 1;
                if p.story == 0 {
                    format!("p{}", counts[0])
                } else {
                    format!("{}.p{}", self.stories[p.story - 1].0, counts[p.story])
                }
            })
            .collect()
    }

    /// The paragraphs an address names, and a character range.
    fn select(&self, addr: &str) -> Result<(Vec<usize>, Option<(usize, usize)>)> {
        let a = addr.trim();
        let (base, range) = match a.find('[') {
            Some(i) if a.ends_with(']') => {
                let inner = &a[i + 1..a.len() - 1];
                let (x, y) = inner.split_once(':').ok_or_else(|| err(format!("bad range in {addr:?}")))?;
                let x: usize = if x.trim().is_empty() { 0 } else { x.trim().parse().map_err(|_| err(format!("bad range in {addr:?}")))? };
                let y: usize = if y.trim().is_empty() { usize::MAX } else { y.trim().parse().map_err(|_| err(format!("bad range in {addr:?}")))? };
                (&a[..i], Some((x, y)))
            }
            _ => (a, None),
        };
        let addrs = self.addrs();
        if base == "body" {
            return Ok(((0..self.paras.len()).filter(|&i| self.paras[i].story == 0).collect(), None));
        }
        if let Some(si) = self.stories.iter().position(|(id, _)| id == base) {
            return Ok(((0..self.paras.len()).filter(|&i| self.paras[i].story == si + 1).collect(), range));
        }
        // Tables: t1, t1.r2, t1.r2.c3
        if let Some(rest) = base.strip_prefix('t') {
            let mut it = rest.split('.');
            if let Ok(tn) = it.next().unwrap_or("").parse::<usize>() {
                let ti = tn.checked_sub(1).filter(|&t| t < self.tables.len()).ok_or_else(|| err(format!("no table {base} (there are {})", self.tables.len())))?;
                let r = it.next().map(|x| x.trim_start_matches('r').parse::<usize>().map_err(|_| err(format!("bad address {addr:?}")))).transpose()?;
                let c = it.next().map(|x| x.trim_start_matches('c').parse::<usize>().map_err(|_| err(format!("bad address {addr:?}")))).transpose()?;
                let list: Vec<usize> = (0..self.paras.len())
                    .filter(|&i| match self.paras[i].cell {
                        Some((t, rr, cc)) => t == ti && r.map(|r| rr + 1 == r).unwrap_or(true) && c.map(|c| cc + 1 == c).unwrap_or(true),
                        None => false,
                    })
                    .collect();
                if list.is_empty() {
                    return Err(err(format!("no {base}")));
                }
                return Ok((list, range));
            }
        }
        if let Some(i) = addrs.iter().position(|x| x == base) {
            return Ok((vec![i], range));
        }
        if let Some(rest) = base.strip_prefix('p') {
            if let Some((x, y)) = rest.split_once('-') {
                if let (Ok(x), Ok(y)) = (x.parse::<usize>(), y.parse::<usize>()) {
                    let body: Vec<usize> = (0..self.paras.len()).filter(|&i| self.paras[i].story == 0).collect();
                    if x >= 1 && y >= x && y <= body.len() {
                        return Ok((body[x - 1..y].to_vec(), None));
                    }
                }
            }
        }
        Err(err(format!("no {base} (p3, p3-7, p3[2:9], t1.r2.c3, hdr1.p1, fn1.p1)")))
    }

    // ── reading ──────────────────────────────────────────────────────────────────────────────

    pub fn outline(&self, runs: bool, filter: &[String]) -> Result<Outline> {
        let addrs = self.addrs();
        let mut items = Vec::new();
        let mut shown_story = vec![false; self.stories.len() + 1];
        let mut shown_table = vec![false; self.tables.len()];
        for (i, p) in self.paras.iter().enumerate() {
            if p.story > 0 && !shown_story[p.story] {
                shown_story[p.story] = true;
                let (id, label) = &self.stories[p.story - 1];
                items.push(Item { addr: id.clone(), kind: "story".into(), text: label.clone(), ..Default::default() });
            }
            if let Some((t, r, c)) = p.cell {
                if !shown_table[t] {
                    shown_table[t] = true;
                    items.push(Item { addr: format!("t{}", t + 1), kind: "table".into(), text: format!("{} rows x {} columns", self.tables[t].rows.max(r + 1), self.tables[t].cols), ..Default::default() });
                }
                let _ = (r, c);
            }
            let mut it = Item { addr: addrs[i].clone(), kind: "p".into(), text: Self::display(p), depth: if p.story > 0 || p.cell.is_some() { 1 } else { 0 }, ..Default::default() };
            if let Some((t, r, c)) = p.cell {
                it.place = Some(format!("t{}.r{}.c{}", t + 1, r + 1, c + 1));
            }
            if runs {
                it.runs = self.runs_of(p);
            }
            items.push(it);
        }
        Ok(crate::doc::filter_outline(Outline { items }, filter))
    }

    fn runs_of(&self, p: &Para) -> Vec<RunInfo> {
        let mut out: Vec<RunInfo> = Vec::new();
        let mut last: Option<&Cf> = None;
        for (k, ch) in p.chars.iter().enumerate() {
            if last != Some(&ch.cf) {
                out.push(RunInfo { text: String::new(), props: self.cf_props(&ch.cf), start: k, index: 0 });
                last = Some(&ch.cf);
            }
            out.last_mut().unwrap().text.push_str(&ch.atom.clone().unwrap_or_else(|| ch.c.to_string()));
        }
        out
    }

    fn cf_props(&self, cf: &Cf) -> Vec<String> {
        let mut v = Vec::new();
        if cf.b {
            v.push("bold".into());
        }
        if cf.i {
            v.push("italic".into());
        }
        if cf.ul > 0 {
            v.push(if cf.ul == 2 { "underline=double".into() } else { "underline".into() });
        }
        if cf.strike {
            v.push("strike".into());
        }
        if cf.sup > 0 {
            v.push("super".into());
        } else if cf.sup < 0 {
            v.push("sub".into());
        }
        v.push(format!("size={}pt", cf.fs as f64 / 2.0));
        if let Some(Some(c)) = self.colors.get(cf.cf as usize).filter(|_| cf.cf > 0) {
            v.push(format!("color={c}"));
        }
        if let Some(f) = self.fonts.iter().find(|f| f.0 == cf.f && !f.1.is_empty()) {
            v.push(format!("font={:?}", f.1));
        }
        v
    }

    pub fn plain(&self) -> String {
        let mut s = String::new();
        if let Ok(o) = self.outline(false, &[]) {
            o.plain(&mut s);
        }
        s
    }

    pub fn find(&self, f: &Finder, scope: Option<&str>) -> Result<Vec<Match>> {
        let (list, range) = match scope {
            Some(s) => self.select(s)?,
            None => ((0..self.paras.len()).collect(), None),
        };
        let addrs = self.addrs();
        let mut out = Vec::new();
        for i in list {
            let t = Self::text_of(&self.paras[i]);
            for (a, b, _) in f.find(&t, None) {
                if let Some((x, y)) = range {
                    if a < x || b > y {
                        continue;
                    }
                }
                out.push(Match { addr: addrs[i].clone(), start: a, end: b, text: t.chars().skip(a).take(b - a).collect(), context: text::escape_line(&t) });
            }
        }
        Ok(out)
    }

    // ── editing ──────────────────────────────────────────────────────────────────────────────

    /// RTF for text: escapes, `\tab`, `\line`, `\uN` with `uc` fallback characters. `after_word`:
    /// the text follows a control word with no space after it.
    fn encode(t: &str, uc: i32, after_word: bool) -> String {
        let mut out = String::new();
        let mut need_space = after_word;
        for c in t.chars() {
            match c {
                '\\' | '{' | '}' => {
                    out.push('\\');
                    out.push(c);
                    need_space = false;
                }
                '\t' => {
                    out.push_str("\\tab");
                    need_space = true;
                }
                '\n' => {
                    out.push_str("\\line");
                    need_space = true;
                }
                c if (' '..='~').contains(&c) => {
                    if need_space {
                        out.push(' ');
                    }
                    out.push(c);
                    need_space = false;
                }
                c => {
                    let mut units = [0u16; 2];
                    for u in c.encode_utf16(&mut units) {
                        let v = *u as i32;
                        let v = if v > 32767 { v - 65536 } else { v };
                        let _ = write!(out, "\\u{v}");
                        for _ in 0..uc.max(0) {
                            out.push('?');
                        }
                        if uc <= 0 {
                            need_space = true;
                            continue;
                        }
                        need_space = false;
                    }
                }
            }
        }
        if need_space && !out.is_empty() {
            out.push(' ');
        }
        out
    }

    /// Whether the byte before `pos` ends a control word written without a space after it.
    fn after_word(&self, pos: usize) -> bool {
        tokenize(&self.src[..pos]).last().map(|t| matches!(t.tok, Tok::Word(_, _, false)) && t.end == pos && !self.src[..pos].ends_with(b"\r") && !self.src[..pos].ends_with(b"\n")).unwrap_or(false)
    }

    /// Applies byte splices (position, removed length, inserted bytes), last first; reads the
    /// file again.
    fn splice(&mut self, mut edits: Vec<(usize, usize, Vec<u8>)>) {
        edits.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
        for (at, len, ins) in edits {
            self.src.splice(at..at + len, ins);
        }
        self.scan();
    }

    /// Replaces characters [a, b) of paragraph `pi` by `with`.
    fn replace_chars(&mut self, pi: usize, a: usize, b: usize, with: &str) -> Result<()> {
        let p = &self.paras[pi];
        let n = p.chars.len();
        let (a, b) = (a.min(n), b.min(n).max(a.min(n)));
        let mut edits: Vec<(usize, usize, Vec<u8>)> = Vec::new();
        for ch in &p.chars[a..b] {
            if ch.atom.is_some() {
                return Err(err("the range takes in a picture; leave it out (or delete the picture's paragraph)"));
            }
            for &(s, e) in &ch.spans {
                edits.push((s, e - s, Vec::new()));
            }
        }
        if !with.is_empty() {
            let (pos, uc) = if b > a || a < n {
                let ch = &p.chars[a.min(n - 1)];
                if a < n {
                    (ch.spans.first().map(|x| x.0).unwrap_or(p.insert_at), ch.uc)
                } else {
                    (ch.spans.iter().map(|x| x.1).max().unwrap_or(p.insert_at), ch.uc)
                }
            } else if n > 0 {
                let ch = &p.chars[n - 1];
                (ch.spans.iter().map(|x| x.1).max().unwrap_or(p.insert_at), ch.uc)
            } else {
                (p.insert_at, p.insert_uc)
            };
            let enc = Self::encode(with, uc, self.after_word(pos));
            edits.push((pos, 0, enc.into_bytes()));
        }
        self.splice(edits);
        Ok(())
    }

    pub fn replace(&mut self, f: &Finder, with: &str, scope: Option<&str>, nth: Option<usize>) -> Result<Vec<String>> {
        let (list, range) = match scope {
            Some(s) => self.select(s)?,
            None => ((0..self.paras.len()).collect(), None),
        };
        let addrs = self.addrs();
        let mut done = Vec::new();
        let mut count = 0;
        let mut plan: Vec<(usize, usize, usize, String)> = Vec::new();
        for i in list {
            let t = Self::text_of(&self.paras[i]);
            for (a, b, rep) in f.find(&t, Some(with)) {
                if let Some((x, y)) = range {
                    if a < x || b > y {
                        continue;
                    }
                }
                count += 1;
                if nth.map(|k| k == count).unwrap_or(true) {
                    plan.push((i, a, b, rep));
                    done.push(addrs[i].clone());
                }
            }
        }
        // Last first: earlier positions stay right (paragraph indices do not change).
        for (i, a, b, rep) in plan.into_iter().rev() {
            self.replace_chars(i, a, b, &rep)?;
        }
        Ok(done)
    }

    pub fn set_text(&mut self, addr: &str, value: &str) -> Result<String> {
        let value = text::unescape(value);
        let (list, range) = self.select(addr)?;
        if let Some((a, b)) = range {
            self.replace_chars(list[0], a, b, &value)?;
            return Ok(addr.to_string());
        }
        // A cell or a paragraph: the first paragraph takes the text, the others are emptied.
        let parts: Vec<String> = if self.paras[list[0]].cell.is_some() { value.split('\n').map(str::to_string).collect() } else { value.split("\n\n").map(str::to_string).collect() };
        for &i in list[1..].iter().rev() {
            let n = self.paras[i].chars.len();
            self.replace_chars(i, 0, n, "")?;
            self.drop_paragraph(i);
        }
        let n = self.paras[list[0]].chars.len();
        self.replace_chars(list[0], 0, n, &parts[0])?;
        if parts.len() > 1 {
            self.add_after(list[0], &parts[1..].iter().map(String::as_str).collect::<Vec<_>>())?;
        }
        Ok(addr.to_string())
    }

    /// Removes an emptied paragraph's mark (a `\par`), joining it to the next.
    fn drop_paragraph(&mut self, i: usize) {
        if let (Some((s, e)), "par") = (self.paras[i].end, self.paras[i].end_kind) {
            self.splice(vec![(s, e - s, Vec::new())]);
        }
    }

    /// New paragraphs after paragraph `i`, with its look.
    fn add_after(&mut self, i: usize, texts: &[&str]) -> Result<usize> {
        let p = self.paras[i].clone();
        let uc = p.chars.last().map(|c| c.uc).unwrap_or(p.insert_uc);
        let mut ins = String::new();
        let (pos, before_mark) = match (p.end, p.end_kind) {
            (Some((_, e)), "par") => (e, false),
            (Some((s, _)), _) => (s, true),
            (None, _) => (p.insert_at, true),
        };
        for t in texts {
            if before_mark {
                ins.push_str("\\par ");
                ins.push_str(&Self::encode(t, uc, true));
            } else {
                ins.push_str(&Self::encode(t, uc, self.after_word(pos) && ins.is_empty()));
                ins.push_str("\\par ");
            }
        }
        if before_mark && !ins.is_empty() && self.after_word(pos) {
            ins.insert(0, ' ');
        }
        self.splice(vec![(pos, 0, ins.into_bytes())]);
        Ok(texts.len())
    }

    pub fn insert(&mut self, addr: &str, after: bool, value: &str, props: Option<&Props>) -> Result<Vec<String>> {
        let value = text::unescape(value);
        let (list, range) = self.select(addr)?;
        if range.is_some() {
            return Err(err("insert goes after a paragraph"));
        }
        let lines = text::lines_of(&value);
        let i = if after { *list.last().unwrap() } else { list[0] };
        let made: Vec<usize>;
        if after {
            let n = self.add_after(i, &lines)?;
            made = (i + 1..i + 1 + n).collect();
        } else {
            // Before: the paragraph's text moves into a new paragraph after it; it takes the new.
            let old: String = Self::text_of(&self.paras[i]);
            let n = self.paras[i].chars.len();
            self.replace_chars(i, 0, n, lines[0])?;
            let mut rest: Vec<&str> = lines[1..].to_vec();
            rest.push(&old);
            self.add_after(i, &rest)?;
            made = (i..i + lines.len()).collect();
        }
        let addrs = self.addrs();
        let out: Vec<String> = made.iter().filter_map(|&k| addrs.get(k).cloned()).collect();
        if let Some(pr) = props {
            for a in &out {
                self.style(a, pr, None)?;
            }
        }
        Ok(out)
    }

    pub fn delete(&mut self, addr: &str) -> Result<String> {
        let (list, range) = self.select(addr)?;
        if let Some((a, b)) = range {
            self.replace_chars(list[0], a, b, "")?;
            return Ok(format!("deleted {addr}"));
        }
        for &i in list.iter().rev() {
            let n = self.paras[i].chars.len();
            if self.paras[i].chars.iter().any(|c| c.atom.is_some()) {
                // A picture's paragraph: its text and mark go, the picture's group with it.
                self.replace_chars(i, 0, n, "").ok();
            } else {
                self.replace_chars(i, 0, n, "")?;
            }
            self.drop_paragraph(i);
        }
        Ok(format!("deleted {addr}"))
    }

    /// The colour table's index for a colour (added when missing).
    fn color_index(&mut self, hex: &str) -> usize {
        if let Some(i) = self.colors.iter().position(|c| c.as_deref() == Some(hex)) {
            return i;
        }
        let (r, g, b) = (u8::from_str_radix(&hex[0..2], 16).unwrap_or(0), u8::from_str_radix(&hex[2..4], 16).unwrap_or(0), u8::from_str_radix(&hex[4..6], 16).unwrap_or(0));
        let entry = format!("\\red{r}\\green{g}\\blue{b};");
        let toks = tokenize(&self.src);
        if let Some(k) = toks.iter().position(|t| matches!(&t.tok, Tok::Word(w, _, _) if w == "colortbl")) {
            // Before the table's closing brace.
            let mut depth = 0;
            let mut close = None;
            for t in &toks[k..] {
                match t.tok {
                    Tok::Open => depth += 1,
                    Tok::Close if depth == 0 => {
                        close = Some(t.start);
                        break;
                    }
                    Tok::Close => depth -= 1,
                    _ => {}
                }
            }
            if let Some(at) = close {
                let n = self.colors.len();
                self.splice(vec![(at, 0, entry.into_bytes())]);
                return n.max(1);
            }
        }
        // No colour table: one after the font table (or the header's first group).
        let at = toks.iter().find(|t| matches!(&t.tok, Tok::Word(w, _, _) if w == "fonttbl")).map(|_| {
            let mut depth = 0;
            let mut end = 0;
            let start = toks.iter().position(|t| matches!(&t.tok, Tok::Word(w, _, _) if w == "fonttbl")).unwrap();
            for t in &toks[start..] {
                match t.tok {
                    Tok::Open => depth += 1,
                    Tok::Close if depth == 0 => {
                        end = t.end;
                        break;
                    }
                    Tok::Close => depth -= 1,
                    _ => {}
                }
            }
            end
        });
        let at = at.unwrap_or_else(|| self.src.iter().position(|b| *b == b' ' || *b == b'{').map(|i| i.max(5)).unwrap_or(5));
        self.splice(vec![(at, 0, format!("{{\\colortbl;{entry}}}").into_bytes())]);
        1
    }

    fn font_index(&mut self, name: &str) -> i32 {
        if let Some(f) = self.fonts.iter().find(|f| f.1.eq_ignore_ascii_case(name)) {
            return f.0;
        }
        let id = self.fonts.iter().map(|f| f.0).max().unwrap_or(-1) + 1;
        let toks = tokenize(&self.src);
        let entry = format!("{{\\f{id}\\fnil\\fcharset1 {};}}", name.replace(['\\', '{', '}', ';'], ""));
        if let Some(k) = toks.iter().position(|t| matches!(&t.tok, Tok::Word(w, _, _) if w == "fonttbl")) {
            let mut depth = 0;
            for t in &toks[k..] {
                match t.tok {
                    Tok::Open => depth += 1,
                    Tok::Close if depth == 0 => {
                        let at = t.start;
                        self.splice(vec![(at, 0, entry.into_bytes())]);
                        return id;
                    }
                    Tok::Close => depth -= 1,
                    _ => {}
                }
            }
        }
        let at = self.src.iter().position(|b| *b == b'{').map(|_| 6.min(self.src.len())).unwrap_or(0);
        let at = self.src[at..].iter().position(|b| *b == b'{' || *b == b'\\').map(|i| at + i).unwrap_or(at);
        self.splice(vec![(at, 0, format!("{{\\fonttbl{entry}}}").into_bytes())]);
        id
    }

    pub fn style(&mut self, addr: &str, props: &Props, matching: Option<(&Finder, Option<usize>)>) -> Result<Vec<String>> {
        props.only(&["bold", "italic", "underline", "strike", "size", "color", "highlight", "bg", "super", "sub", "baseline", "font", "caps", "hidden", "align", "indent", "indent.right", "indent.first", "indent.hanging", "before", "after"], "RTF")?;
        // Character control words.
        let mut cw = String::new();
        if let Some(b) = props.bold {
            cw.push_str(if b { "\\b" } else { "\\b0" });
        }
        if let Some(i) = props.italic {
            cw.push_str(if i { "\\i" } else { "\\i0" });
        }
        if let Some(u) = &props.underline {
            cw.push_str(match u.as_str() {
                "none" | "false" => "\\ulnone",
                "double" => "\\uldb",
                "wave" | "wavy" => "\\ulwave",
                "dotted" => "\\uld",
                _ => "\\ul",
            });
        }
        if let Some(s) = props.strike {
            cw.push_str(if s { "\\strike" } else { "\\strike0" });
        }
        if let Some(sz) = props.size {
            let _ = write!(cw, "\\fs{}", (sz * 2.0).round() as i32);
        }
        if let Some(c) = props.caps {
            cw.push_str(if c { "\\caps" } else { "\\caps0" });
        }
        if let Some(h) = props.hidden {
            cw.push_str(if h { "\\v" } else { "\\v0" });
        }
        match props.vert {
            Some(Vert::Super) => cw.push_str("\\super"),
            Some(Vert::Sub) => cw.push_str("\\sub"),
            Some(Vert::Baseline) => cw.push_str("\\nosupersub"),
            None => {}
        }
        if let Some(Color::Rgb(h)) = &props.color {
            let i = self.color_index(h);
            let _ = write!(cw, "\\cf{i}");
        }
        if let Some(Color::Rgb(h)) = props.highlight.as_ref().or(props.shade.as_ref()) {
            let i = self.color_index(h);
            let _ = write!(cw, "\\highlight{i}\\cb{i}");
        }
        if let Some(f) = &props.font {
            let i = self.font_index(f);
            let _ = write!(cw, "\\f{i}");
        }
        // Paragraph control words.
        let mut pw = String::new();
        if let Some(a) = &props.align {
            pw.push_str(match a.as_str() {
                "center" | "centre" => "\\qc",
                "right" | "end" => "\\qr",
                "justify" | "both" | "distribute" => "\\qj",
                _ => "\\ql",
            });
        }
        let twip = |x: f64| (x * 20.0).round() as i32;
        if let Some(x) = props.indent_left {
            let _ = write!(pw, "\\li{}", twip(x));
        }
        if let Some(x) = props.indent_right {
            let _ = write!(pw, "\\ri{}", twip(x));
        }
        if let Some(x) = props.indent_first {
            let _ = write!(pw, "\\fi{}", twip(x));
        }
        if let Some(x) = props.indent_hanging {
            let _ = write!(pw, "\\fi{}", -twip(x));
        }
        if let Some(x) = props.space_before {
            let _ = write!(pw, "\\sb{}", twip(x));
        }
        if let Some(x) = props.space_after {
            let _ = write!(pw, "\\sa{}", twip(x));
        }
        let (list, range) = self.select(addr)?;
        let addrs = self.addrs();
        let mut done = Vec::new();
        let mut spans_all: Vec<(usize, usize, usize)> = Vec::new();
        let mut count = 0;
        for &i in &list {
            let t = Self::text_of(&self.paras[i]);
            let n = t.chars().count();
            match matching {
                Some((f, nth)) => {
                    for (a, b, _) in f.find(&t, None) {
                        count += 1;
                        if nth.map(|k| k == count).unwrap_or(true) {
                            spans_all.push((i, a, b));
                        }
                    }
                }
                None => {
                    let (a, b) = range.map(|(a, b)| (a.min(n), b.min(n))).unwrap_or((0, n));
                    spans_all.push((i, a, b));
                }
            }
        }
        if spans_all.is_empty() {
            return Err(err("no text matched"));
        }
        let mut edits: Vec<(usize, usize, Vec<u8>)> = Vec::new();
        if !cw.is_empty() {
            for &(i, a, b) in &spans_all {
                let p = &self.paras[i];
                // Runs of characters in one group, next to each other in the file.
                let mut k = a;
                while k < b {
                    let g = p.chars[k].group;
                    let start = p.chars[k].spans.first().map(|x| x.0).unwrap_or(0);
                    let mut j = k;
                    while j + 1 < b && p.chars[j + 1].group == g && p.chars[j + 1].atom.is_none() {
                        j += 1;
                    }
                    let end = p.chars[j].spans.iter().map(|x| x.1).max().unwrap_or(start);
                    edits.push((start, 0, format!("{{{cw} ").into_bytes()));
                    edits.push((end, 0, b"}".to_vec()));
                    k = j + 1;
                }
            }
        }
        if !pw.is_empty() {
            for &i in &list {
                let p = &self.paras[i];
                // At the start of its text (after a \pard there), and undone after its mark.
                let at = p.chars.first().and_then(|c| c.spans.first().map(|x| x.0)).unwrap_or(p.insert_at);
                edits.push((at, 0, format!("{pw} ").into_bytes()));
                if let (Some((_, e)), "par") = (p.end, p.end_kind) {
                    let o = &p.pf;
                    let undo = format!(
                        "{}\\li{}\\ri{}\\fi{}\\sb{}\\sa{} ",
                        ["\\ql", "\\qc", "\\qr", "\\qj"][o.align.min(3) as usize],
                        o.li,
                        o.ri,
                        o.fi,
                        o.sb,
                        o.sa
                    );
                    edits.push((e, 0, undo.into_bytes()));
                }
            }
        }
        for &(i, _, _) in &spans_all {
            if !done.contains(&addrs[i]) {
                done.push(addrs[i].clone());
            }
        }
        for &i in &list {
            if !pw.is_empty() && !done.contains(&addrs[i]) {
                done.push(addrs[i].clone());
            }
        }
        // Opening braces after closing ones at the same position: "}" then "{".
        edits.sort_by(|x, y| y.0.cmp(&x.0).then_with(|| (x.2 == b"}").cmp(&(y.2 == b"}"))));
        for (at, len, ins) in edits {
            self.src.splice(at..at + len, ins);
        }
        self.scan();
        Ok(done)
    }

    pub fn save(&mut self) -> Result<Vec<u8>> {
        Ok(self.src.clone())
    }
}

fn g_skip_parent(stack: &[Group]) -> bool {
    stack.last().map(|g| g.skip && !g.pict).unwrap_or(false)
}

/// A high surrogate kept as a private-use placeholder until its low half comes.
fn unsafe_hi(v: u32) -> char {
    char::from_u32(0xE000 + (v - 0xD800)).unwrap_or('\u{FFFD}')
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = "{\\rtf1\\ansi\\ansicpg949\\deff0{\\fonttbl{\\f0\\fswiss Arial;}{\\f1\\fnil\\fcharset129 Gulim;}}{\\colortbl;\\red255\\green0\\blue0;}\n\\pard The {\\b quick} fox.\\par\n\\pard\\qc {\\f1 \\'c7\\'d1\\'b1\\'db} \\u54620?\\u44544? end\\par\n}";

    #[test]
    fn reads() {
        let r = Rtf::open(DOC.as_bytes().to_vec()).unwrap();
        assert_eq!(Rtf::text_of(&r.paras[0]), "The quick fox.");
        assert_eq!(Rtf::text_of(&r.paras[1]), "한글 한글 end");
        assert!(r.paras[0].chars[4].cf.b);
    }

    #[test]
    fn edits_in_place() {
        let mut r = Rtf::open(DOC.as_bytes().to_vec()).unwrap();
        r.replace_chars(0, 4, 9, "slow").unwrap();
        let s = String::from_utf8(r.src.clone()).unwrap();
        assert!(s.contains("The {\\b slow} fox."), "{s}");
        r.replace_chars(1, 3, 5, "글자").unwrap();
        assert_eq!(Rtf::text_of(&r.paras[1]), "한글 글자 end");
        let s = String::from_utf8(r.src.clone()).unwrap();
        assert!(s.contains("\\u-20992?\\u-14448?"), "{s}");
    }

    #[test]
    fn styles_wrap_runs() {
        let mut r = Rtf::open(DOC.as_bytes().to_vec()).unwrap();
        let mut p = Props::default();
        p.italic = Some(true);
        p.keys.push("italic".into());
        r.style("p1[0:3]", &p, None).unwrap();
        let s = String::from_utf8(r.src.clone()).unwrap();
        assert!(s.contains("{\\i The} {\\b quick}"), "{s}");
        assert!(r.paras[0].chars[0].cf.i && !r.paras[0].chars[4].cf.i);
    }
}

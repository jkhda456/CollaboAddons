//! Text measured with the fonts docu renders with (the document's fonts or their metric-compatible
//! stand-ins: Carlito for Calibri, Liberation for Arial and Times, Nanum for Korean …), and lines
//! broken as browsers break them: at spaces, between Chinese, Japanese and Korean characters
//! (`word-break: keep-all` keeps Korean words whole), never before closing punctuation.

use crate::render::office;
use crate::render::world::Fonts;
use std::cell::RefCell;
use std::collections::HashMap;
use typst::text::{FontStretch, FontStyle, FontVariant, FontWeight};

pub struct Measurer<'a> {
    pub fonts: &'a Fonts,
    stacks: RefCell<HashMap<(String, String, u16, bool), Vec<usize>>>,
    adv: RefCell<HashMap<(usize, char), Option<f32>>>,
    lines: RefCell<HashMap<(String, String, u16, bool), (f32, f32, f32)>>,
}

impl<'a> Measurer<'a> {
    pub fn new(fonts: &'a Fonts) -> Measurer<'a> {
        Measurer { fonts, stacks: RefCell::new(HashMap::new()), adv: RefCell::new(HashMap::new()), lines: RefCell::new(HashMap::new()) }
    }

    /// Font indices to try, in order, for a Latin and an East Asian family.
    fn stack(&self, latin: &str, ea: &str, weight: u16, italic: bool) -> Vec<usize> {
        let key = (latin.to_string(), ea.to_string(), weight, italic);
        if let Some(v) = self.stacks.borrow().get(&key) {
            return v.clone();
        }
        let names = office::font_stack(self.fonts, latin, if ea.is_empty() { None } else { Some(ea) });
        let variant = FontVariant::new(if italic { FontStyle::Italic } else { FontStyle::Normal }, FontWeight::from_number(weight), FontStretch::NORMAL);
        let mut out = Vec::new();
        for n in names {
            if let Some(i) = self.fonts.book().select(&n.to_lowercase(), variant) {
                if !out.contains(&i) {
                    out.push(i);
                }
            }
        }
        self.stacks.borrow_mut().insert(key, out.clone());
        out
    }

    /// `line-height: normal` at `size` px, as browsers take it: the primary font's ascent,
    /// descent and line gap, each rounded.
    pub fn normal_line(&self, latin: &str, ea: &str, weight: u16, italic: bool, size: f32) -> f32 {
        let key = (latin.to_string(), ea.to_string(), weight, italic);
        let cached = self.lines.borrow().get(&key).copied();
        let m = match cached {
            Some(m) => m,
            None => {
                let m = self
                    .stack(latin, ea, weight, italic)
                    .first()
                    .and_then(|&i| self.fonts.font(i))
                    .and_then(|f| {
                        let face = ttf_parser::Face::parse(f.data(), f.index()).ok()?;
                        let u = face.units_per_em() as f32;
                        Some((face.ascender() as f32 / u, -(face.descender() as f32) / u, face.line_gap() as f32 / u))
                    })
                    .unwrap_or((0.9, 0.25, 0.0));
                self.lines.borrow_mut().insert(key, m);
                m
            }
        };
        (m.0 * size).round() + (m.1 * size).round() + (m.2 * size).round()
    }

    /// The advance of `c` in em.
    pub fn advance(&self, latin: &str, ea: &str, weight: u16, italic: bool, c: char) -> f32 {
        if c == '\u{200b}' || c == '\u{ad}' || c == '\u{200c}' || c == '\u{200d}' {
            return 0.0;
        }
        let stack = self.stack(latin, ea, weight, italic);
        for i in stack {
            let key = (i, c);
            let cached = self.adv.borrow().get(&key).copied();
            let v = match cached {
                Some(v) => v,
                None => {
                    let v = self.fonts.font(i).and_then(|f| {
                        let face = ttf_parser::Face::parse(f.data(), f.index()).ok()?;
                        let g = face.glyph_index(c)?;
                        let a = face.glyph_hor_advance(g)? as f32;
                        Some(a / face.units_per_em() as f32)
                    });
                    self.adv.borrow_mut().insert(key, v);
                    v
                }
            };
            if let Some(v) = v {
                return v;
            }
        }
        fallback_advance(c)
    }
}

/// Without a font: a typical width.
pub fn fallback_advance(c: char) -> f32 {
    if is_wide(c) {
        1.0
    } else if c == ' ' {
        0.25
    } else if c.is_ascii_uppercase() || c == 'm' || c == 'w' {
        0.65
    } else if matches!(c, 'i' | 'l' | 'j' | '.' | ',' | '\'' | '|' | '!' | ':' | ';') {
        0.25
    } else {
        0.5
    }
}

pub fn is_hangul(c: char) -> bool {
    matches!(c as u32, 0xAC00..=0xD7A3 | 0x1100..=0x11FF | 0x3130..=0x318F)
}

/// Characters set full-width (CJK), between which lines may break.
pub fn is_wide(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x115F | 0x2E80..=0x303E | 0x3041..=0x33FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xA000..=0xA4CF |
        0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x20000..=0x2FFFD | 0x30000..=0x3FFFD)
}

/// No line starts with these.
fn no_break_before(c: char) -> bool {
    matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}' | '%' | '\'' | '"' | '’' | '”' | '…' | '、' | '。' | '，' | '．' | '）' | '」' | '』' | '】' | '〉' | '》' | '〕' | '！' | '？' | '：' | '；' | 'ー' | 'ゃ' | 'ゅ' | 'ょ' | 'っ' | 'ャ' | 'ュ' | 'ョ' | 'ッ' | '々' | '~' | '·')
}

/// No line ends with these.
fn no_break_after(c: char) -> bool {
    matches!(c, '(' | '[' | '{' | '‘' | '“' | '（' | '「' | '『' | '【' | '〈' | '《' | '〔' | '$' | '₩' | '#')
}

/// One character as line breaking sees it.
#[derive(Clone, Debug)]
pub struct Atom {
    pub w: f32,
    /// A collapsible space (hangs at the end of a line).
    pub space: bool,
    /// A line may break after it.
    pub brk: bool,
    /// The line ends after it (`<br>`, a newline kept by `white-space`).
    pub forced: bool,
    /// The height of the line it sits on.
    pub lh: f32,
    /// Which inline item it belongs to.
    pub item: usize,
}

/// Break opportunities between characters `a` and `b`.
pub fn can_break(a: char, b: char, keep_all: bool) -> bool {
    if no_break_before(b) || no_break_after(a) {
        return false;
    }
    if a == ' ' || a == '\u{200b}' || a == '\t' {
        return true;
    }
    if b == ' ' {
        return false;
    }
    let wa = is_wide(a) && !(keep_all && is_hangul(a));
    let wb = is_wide(b) && !(keep_all && is_hangul(b));
    if wa || wb {
        return true;
    }
    // After a hyphen or a dash before a letter.
    (a == '-' || a == '–' || a == '—' || a == '/') && b.is_alphanumeric()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub start: usize,
    pub end: usize,
    pub width: f32,
    pub height: f32,
}

/// Lines of `atoms` filling `width` (f32::INFINITY: no wrapping but forced breaks).
pub fn break_lines(atoms: &[Atom], width: f32, strut: f32) -> Vec<Line> {
    let mut lines = Vec::new();
    let n = atoms.len();
    let mut start = 0;
    let line_of = |s: usize, e: usize| -> Line {
        // Trailing collapsible spaces do not count.
        let mut ee = e;
        while ee > s && atoms[ee - 1].space {
            ee -= 1;
        }
        let w: f32 = atoms[s..ee].iter().map(|a| a.w).sum();
        let h = atoms[s..e].iter().filter(|a| !a.forced || e - s == 1).map(|a| a.lh).fold(strut, f32::max);
        Line { start: s, end: e, width: w, height: h }
    };
    while start < n {
        // Leading collapsible spaces of a wrapped line vanish.
        if !lines.is_empty() {
            while start < n && atoms[start].space && !atoms[start].forced {
                start += 1;
            }
            if start >= n {
                break;
            }
        }
        let mut w = 0.0f32;
        let mut last_brk: Option<usize> = None;
        let mut i = start;
        let mut end = n;
        while i < n {
            let a = &atoms[i];
            if a.forced {
                end = i + 1;
                break;
            }
            if !a.space && w + a.w > width + 0.01 && i > start {
                if let Some(b) = last_brk {
                    end = b;
                    break;
                }
            }
            w += a.w;
            if a.brk {
                last_brk = Some(i + 1);
            }
            i += 1;
        }
        if i >= n {
            end = n;
        }
        lines.push(line_of(start, end));
        start = end;
    }
    lines
}

/// The widest word (min-content) and the widest unwrapped line (max-content).
pub fn intrinsic(atoms: &[Atom], strut: f32) -> (f32, f32) {
    let mut min = 0.0f32;
    let mut seg = 0.0f32;
    let mut trailing = 0.0f32;
    for a in atoms {
        if a.space {
            trailing += a.w;
        } else {
            seg += trailing + a.w;
            trailing = 0.0;
        }
        if a.brk || a.forced {
            min = min.max(seg);
            seg = 0.0;
            trailing = 0.0;
        }
    }
    min = min.max(seg);
    let max = break_lines(atoms, f32::INFINITY, strut).iter().map(|l| l.width).fold(0.0, f32::max);
    (min, max.max(min))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn atoms(s: &str, keep_all: bool) -> Vec<Atom> {
        let cs: Vec<char> = s.chars().collect();
        cs.iter()
            .enumerate()
            .map(|(i, &c)| Atom { w: if is_wide(c) { 10.0 } else if c == ' ' { 2.5 } else { 5.0 }, space: c == ' ', brk: cs.get(i + 1).map(|&n| can_break(c, n, keep_all)).unwrap_or(true), forced: c == '\n', lh: 12.0, item: 0 })
            .collect()
    }

    #[test]
    fn breaks_at_spaces_and_between_cjk() {
        let a = atoms("aaaa bbbb cccc", false);
        let l = break_lines(&a, 45.0, 12.0);
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].width, 42.5);
        let k = atoms("가나다라마바", false);
        assert_eq!(break_lines(&k, 35.0, 12.0).len(), 2);
        let keep = atoms("가나다 라마바", true);
        let l = break_lines(&keep, 45.0, 12.0);
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].width, 30.0);
        let (min, max) = intrinsic(&keep, 12.0);
        assert_eq!((min, max), (30.0, 62.5));
    }

    #[test]
    fn forced_and_punctuation() {
        let a = atoms("ab\ncd", false);
        assert_eq!(break_lines(&a, 1000.0, 12.0).len(), 2);
        assert!(!can_break('가', '.', false));
        assert!(!can_break('(', '가', false));
        assert!(can_break('가', '나', false));
        assert!(!can_break('가', '나', true));
    }
}

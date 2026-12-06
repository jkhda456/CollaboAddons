//! CSS syntax: tokens (CSS Syntax 3, as browsers read them), style sheets (rules, `@media`,
//! `@supports`, `@layer`), declarations with `!important`, and selectors (type, class, id,
//! attribute, the four combinators, `:first-child` … `:nth-of-type()`, `:not()` `:is()` `:where()`,
//! `::before`/`::after`) with their specificity.

use super::html::Dom;

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Ident(String),
    Function(String),
    At(String),
    Hash(String),
    Str(String),
    Url(String),
    Num(f64),
    Pct(f64),
    Dim(f64, String),
    Delim(char),
    Ws,
    Colon,
    Semi,
    Comma,
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
}

impl Tok {
    pub fn ident(&self) -> Option<&str> {
        match self {
            Tok::Ident(s) => Some(s),
            _ => None,
        }
    }
    pub fn is_ident(&self, s: &str) -> bool {
        matches!(self, Tok::Ident(x) if x.eq_ignore_ascii_case(s))
    }
}

pub fn tokenize(s: &str) -> Vec<Tok> {
    let c: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let n = c.len();
    let is_name_start = |ch: char| ch.is_alphabetic() || ch == '_' || !ch.is_ascii();
    let is_name = |ch: char| ch.is_alphanumeric() || ch == '_' || ch == '-' || !ch.is_ascii();
    while i < n {
        let ch = c[i];
        // Comments.
        if ch == '/' && i + 1 < n && c[i + 1] == '*' {
            i += 2;
            while i + 1 < n && !(c[i] == '*' && c[i + 1] == '/') {
                i += 1;
            }
            i = (i + 2).min(n);
            continue;
        }
        if ch.is_whitespace() {
            while i < n && c[i].is_whitespace() {
                i += 1;
            }
            out.push(Tok::Ws);
            continue;
        }
        if ch == '"' || ch == '\'' {
            let q = ch;
            i += 1;
            let mut v = String::new();
            while i < n && c[i] != q {
                if c[i] == '\\' && i + 1 < n {
                    let (e, used) = escape(&c, i + 1);
                    if let Some(e) = e {
                        v.push(e);
                    }
                    i += 1 + used;
                    continue;
                }
                if c[i] == '\n' {
                    break;
                }
                v.push(c[i]);
                i += 1;
            }
            i += 1;
            out.push(Tok::Str(v));
            continue;
        }
        // Numbers.
        let starts_number = ch.is_ascii_digit()
            || (ch == '.' && i + 1 < n && c[i + 1].is_ascii_digit())
            || ((ch == '+' || ch == '-') && i + 1 < n && (c[i + 1].is_ascii_digit() || (c[i + 1] == '.' && i + 2 < n && c[i + 2].is_ascii_digit())));
        if starts_number {
            let start = i;
            if ch == '+' || ch == '-' {
                i += 1;
            }
            while i < n && c[i].is_ascii_digit() {
                i += 1;
            }
            if i + 1 < n && c[i] == '.' && c[i + 1].is_ascii_digit() {
                i += 1;
                while i < n && c[i].is_ascii_digit() {
                    i += 1;
                }
            }
            if i + 1 < n && (c[i] == 'e' || c[i] == 'E') && (c[i + 1].is_ascii_digit() || ((c[i + 1] == '-' || c[i + 1] == '+') && i + 2 < n && c[i + 2].is_ascii_digit())) {
                i += 2;
                while i < n && c[i].is_ascii_digit() {
                    i += 1;
                }
            }
            let v: f64 = c[start..i].iter().collect::<String>().parse().unwrap_or(0.0);
            if i < n && c[i] == '%' {
                i += 1;
                out.push(Tok::Pct(v));
            } else if i < n && (is_name_start(c[i]) || (c[i] == '-' && i + 1 < n && is_name_start(c[i + 1]))) {
                let us = i;
                while i < n && is_name(c[i]) {
                    i += 1;
                }
                out.push(Tok::Dim(v, c[us..i].iter().collect::<String>().to_ascii_lowercase()));
            } else {
                out.push(Tok::Num(v));
            }
            continue;
        }
        // Identifiers, functions, url().
        let starts_ident = is_name_start(ch) || (ch == '-' && i + 1 < n && (is_name_start(c[i + 1]) || c[i + 1] == '-')) || (ch == '\\' && i + 1 < n);
        if starts_ident {
            let mut v = String::new();
            while i < n && (is_name(c[i]) || c[i] == '\\') {
                if c[i] == '\\' && i + 1 < n {
                    let (e, used) = escape(&c, i + 1);
                    if let Some(e) = e {
                        v.push(e);
                    }
                    i += 1 + used;
                    continue;
                }
                v.push(c[i]);
                i += 1;
            }
            if i < n && c[i] == '(' {
                i += 1;
                if v.eq_ignore_ascii_case("url") {
                    let mut j = i;
                    while j < n && c[j].is_whitespace() {
                        j += 1;
                    }
                    if j < n && c[j] != '"' && c[j] != '\'' {
                        let mut u = String::new();
                        while j < n && c[j] != ')' {
                            u.push(c[j]);
                            j += 1;
                        }
                        i = (j + 1).min(n);
                        out.push(Tok::Url(u.trim().to_string()));
                        continue;
                    }
                }
                out.push(Tok::Function(v.to_ascii_lowercase()));
            } else {
                out.push(Tok::Ident(v));
            }
            continue;
        }
        i += 1;
        out.push(match ch {
            '#' => {
                let mut v = String::new();
                while i < n && is_name(c[i]) {
                    v.push(c[i]);
                    i += 1;
                }
                if v.is_empty() {
                    Tok::Delim('#')
                } else {
                    Tok::Hash(v)
                }
            }
            '@' => {
                let mut v = String::new();
                while i < n && is_name(c[i]) {
                    v.push(c[i]);
                    i += 1;
                }
                Tok::At(v.to_ascii_lowercase())
            }
            ':' => Tok::Colon,
            ';' => Tok::Semi,
            ',' => Tok::Comma,
            '(' => Tok::LParen,
            ')' => Tok::RParen,
            '[' => Tok::LBracket,
            ']' => Tok::RBracket,
            '{' => Tok::LBrace,
            '}' => Tok::RBrace,
            '<' if c.get(i..).map(|r| r.starts_with(&['!', '-', '-'])).unwrap_or(false) => {
                i += 3;
                Tok::Ws
            }
            other => Tok::Delim(other),
        });
    }
    out
}

/// A backslash escape at `c[i..]`: (the character, how many chars it used).
fn escape(c: &[char], i: usize) -> (Option<char>, usize) {
    let mut j = i;
    let mut hex = String::new();
    while j < c.len() && hex.len() < 6 && c[j].is_ascii_hexdigit() {
        hex.push(c[j]);
        j += 1;
    }
    if !hex.is_empty() {
        if j < c.len() && c[j].is_whitespace() {
            j += 1;
        }
        let v = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32).unwrap_or('\u{FFFD}');
        return (Some(v), j - i);
    }
    if c[i] == '\n' {
        return (None, 1);
    }
    (Some(c[i]), 1)
}

// ── Style sheets ─────────────────────────────────────────────────────────────────────────────

#[derive(Clone, Debug)]
pub struct Decl {
    pub name: String,
    pub value: Vec<Tok>,
    pub important: bool,
}

#[derive(Clone, Debug)]
pub struct Rule {
    pub selectors: Vec<Selector>,
    pub decls: Vec<Decl>,
}

#[derive(Clone, Debug, Default)]
pub struct Sheet {
    pub rules: Vec<Rule>,
}

/// What `@media` queries are answered against.
#[derive(Clone, Copy, Debug)]
pub struct Media {
    pub width: f64,
    pub height: f64,
}

pub fn parse_sheet(src: &str, media: Media) -> Sheet {
    let toks = tokenize(src);
    let mut sheet = Sheet::default();
    let mut p = 0;
    parse_rules(&toks, &mut p, false, media, &mut sheet);
    sheet
}

fn skip_ws(t: &[Tok], p: &mut usize) {
    while *p < t.len() && t[*p] == Tok::Ws {
        *p += 1;
    }
}

/// The tokens of a `{}` block from just after `{` to the matching `}` (consumed).
fn block<'a>(t: &'a [Tok], p: &mut usize) -> &'a [Tok] {
    let start = *p;
    let mut depth = 0;
    while *p < t.len() {
        match t[*p] {
            Tok::LBrace => depth += 1,
            Tok::RBrace => {
                if depth == 0 {
                    let b = &t[start..*p];
                    *p += 1;
                    return b;
                }
                depth -= 1;
            }
            _ => {}
        }
        *p += 1;
    }
    &t[start..]
}

fn parse_rules(t: &[Tok], p: &mut usize, nested: bool, media: Media, sheet: &mut Sheet) {
    loop {
        skip_ws(t, p);
        if *p >= t.len() {
            return;
        }
        match &t[*p] {
            Tok::RBrace if nested => {
                *p += 1;
                return;
            }
            Tok::At(name) => {
                let name = name.clone();
                *p += 1;
                let start = *p;
                while *p < t.len() && !matches!(t[*p], Tok::LBrace | Tok::Semi) {
                    *p += 1;
                }
                let prelude = &t[start..*p];
                if *p < t.len() && t[*p] == Tok::Semi {
                    *p += 1;
                    continue;
                }
                *p += 1;
                let body = block(t, p);
                let keep = match name.as_str() {
                    "media" => media_matches(prelude, media),
                    "supports" | "layer" | "container" | "scope" | "document" => true,
                    _ => false, // @font-face, @keyframes, @page, @counter-style …
                };
                if keep {
                    let mut q = 0;
                    parse_rules(body, &mut q, false, media, sheet);
                }
            }
            _ => {
                let start = *p;
                while *p < t.len() && t[*p] != Tok::LBrace {
                    *p += 1;
                }
                let prelude = &t[start..*p];
                if *p >= t.len() {
                    return;
                }
                *p += 1;
                let body = block(t, p);
                let selectors = parse_selector_list(prelude);
                if selectors.is_empty() {
                    continue;
                }
                let (decls, nested_rules) = parse_block(body);
                sheet.rules.push(Rule { selectors: selectors.clone(), decls });
                // Nested rules (`& .x {}`, `.y {}` inside a rule): relative to each parent.
                for (pre, b) in nested_rules {
                    let mut sub = Sheet::default();
                    let mut q = 0;
                    let mut text_toks: Vec<Tok> = Vec::new();
                    text_toks.extend(pre.iter().cloned());
                    text_toks.push(Tok::LBrace);
                    text_toks.extend(b.iter().cloned());
                    text_toks.push(Tok::RBrace);
                    parse_rules(&text_toks, &mut q, false, media, &mut sub);
                    for r in sub.rules {
                        let mut sels = Vec::new();
                        for parent in &selectors {
                            for s in &r.selectors {
                                sels.push(nest(parent, s, &pre));
                            }
                        }
                        sheet.rules.push(Rule { selectors: sels, decls: r.decls });
                    }
                }
            }
        }
    }
}

/// A nested selector under its parent: `&` stands for the parent, else a descendant.
fn nest(parent: &Selector, child: &Selector, prelude: &[Tok]) -> Selector {
    let has_amp = prelude.iter().any(|t| *t == Tok::Delim('&'));
    let mut parts = parent.parts.clone();
    let mut cparts = child.parts.clone();
    if has_amp {
        // The child's first compound is `&` itself (parsed as a universal compound): merge it.
        if let Some(first) = cparts.first() {
            let (c, comb) = first.clone();
            if let Some(last) = parts.last_mut() {
                last.0.classes.extend(c.classes);
                last.0.pseudos.extend(c.pseudos);
                last.0.attrs.extend(c.attrs);
                if c.id.is_some() {
                    last.0.id = c.id;
                }
                last.1 = comb;
            }
            cparts.remove(0);
        }
    } else if let Some(last) = parts.last_mut() {
        last.1 = Comb::Descendant;
    }
    parts.extend(cparts);
    let spec = (parent.spec.0 + child.spec.0, parent.spec.1 + child.spec.1, parent.spec.2 + child.spec.2);
    Selector { parts, spec, pseudo_element: child.pseudo_element.clone() }
}

fn media_matches(prelude: &[Tok], m: Media) -> bool {
    // A comma-separated list: any query matching.
    let mut queries: Vec<Vec<Tok>> = vec![Vec::new()];
    for t in prelude {
        if *t == Tok::Comma {
            queries.push(Vec::new());
        } else {
            queries.last_mut().unwrap().push(t.clone());
        }
    }
    queries.iter().any(|q| query_matches(q, m))
}

fn query_matches(q: &[Tok], m: Media) -> bool {
    let toks: Vec<&Tok> = q.iter().filter(|t| **t != Tok::Ws).collect();
    if toks.is_empty() {
        return true;
    }
    let mut negate = false;
    let mut i = 0;
    let mut ok = true;
    while i < toks.len() {
        match toks[i] {
            Tok::Ident(w) => {
                let w = w.to_ascii_lowercase();
                match w.as_str() {
                    "not" => negate = true,
                    "only" | "and" => {}
                    "screen" | "all" => {}
                    "print" | "speech" => ok = false,
                    _ => ok = false,
                }
                i += 1;
            }
            Tok::LParen => {
                let mut j = i + 1;
                let mut inner: Vec<&Tok> = Vec::new();
                while j < toks.len() && *toks[j] != Tok::RParen {
                    inner.push(toks[j]);
                    j += 1;
                }
                i = j + 1;
                ok &= feature_matches(&inner, m);
            }
            _ => i += 1,
        }
    }
    ok != negate
}

fn feature_matches(f: &[&Tok], m: Media) -> bool {
    let name = match f.first() {
        Some(Tok::Ident(n)) => n.to_ascii_lowercase(),
        _ => return true,
    };
    let val = f.iter().skip(1).find(|t| !matches!(t, Tok::Colon));
    let px = |t: Option<&&Tok>| -> Option<f64> {
        match t {
            Some(Tok::Dim(v, u)) => Some(match u.as_str() {
                "em" | "rem" => v * 16.0,
                "pt" => v * 96.0 / 72.0,
                "cm" => v * 96.0 / 2.54,
                "mm" => v * 96.0 / 25.4,
                "in" => v * 96.0,
                _ => *v,
            }),
            Some(Tok::Num(v)) => Some(*v),
            _ => None,
        }
    };
    match name.as_str() {
        "min-width" => px(val).map(|v| m.width >= v).unwrap_or(true),
        "max-width" => px(val).map(|v| m.width <= v).unwrap_or(true),
        "min-height" => px(val).map(|v| m.height >= v).unwrap_or(true),
        "max-height" => px(val).map(|v| m.height <= v).unwrap_or(true),
        "orientation" => match val {
            Some(Tok::Ident(o)) => (o == "landscape") == (m.width >= m.height),
            _ => true,
        },
        "prefers-color-scheme" => matches!(val, Some(Tok::Ident(o)) if o == "light"),
        "prefers-reduced-motion" => true,
        "hover" | "pointer" | "any-hover" | "any-pointer" => true,
        _ => true,
    }
}

/// Declarations of a block, and rules nested in it (prelude, body).
pub fn parse_block(t: &[Tok]) -> (Vec<Decl>, Vec<(Vec<Tok>, Vec<Tok>)>) {
    let mut decls = Vec::new();
    let mut nested = Vec::new();
    let mut p = 0;
    while p < t.len() {
        skip_ws(t, &mut p);
        if p >= t.len() {
            break;
        }
        if t[p] == Tok::Semi {
            p += 1;
            continue;
        }
        // A declaration is an identifier and a colon; anything else up to a block is a nested rule.
        let start = p;
        let mut q = p;
        let mut is_decl = false;
        if let Tok::Ident(_) = &t[q] {
            q += 1;
            while q < t.len() && t[q] == Tok::Ws {
                q += 1;
            }
            if q < t.len() && t[q] == Tok::Colon {
                // `a:hover {` is a rule: look for `{` before `;`.
                let mut r = q;
                let mut depth = 0;
                is_decl = true;
                while r < t.len() {
                    match t[r] {
                        Tok::LParen => depth += 1,
                        Tok::RParen => depth -= 1,
                        Tok::Semi if depth == 0 => break,
                        Tok::LBrace if depth == 0 => {
                            // Custom properties may hold braces; others with `{` are rules.
                            if !t[start].ident().map(|s| s.starts_with("--")).unwrap_or(false) {
                                is_decl = false;
                            }
                            break;
                        }
                        _ => {}
                    }
                    r += 1;
                }
            }
        }
        if is_decl {
            let name = t[start].ident().unwrap().to_string();
            p = q + 1;
            let vs = p;
            let mut depth = 0;
            while p < t.len() {
                match t[p] {
                    Tok::LParen | Tok::LBracket | Tok::LBrace | Tok::Function(_) => depth += 1,
                    Tok::RParen | Tok::RBracket | Tok::RBrace => depth -= 1,
                    Tok::Semi if depth <= 0 => break,
                    _ => {}
                }
                p += 1;
            }
            let mut value: Vec<Tok> = t[vs..p].to_vec();
            p += 1;
            let mut important = false;
            // Trailing `! important`.
            while value.last() == Some(&Tok::Ws) {
                value.pop();
            }
            if let Some(pos) = value.iter().rposition(|x| *x == Tok::Delim('!')) {
                if value[pos + 1..].iter().filter(|x| **x != Tok::Ws).map(|x| x.is_ident("important")).eq([true]) {
                    important = true;
                    value.truncate(pos);
                }
            }
            while value.last() == Some(&Tok::Ws) {
                value.pop();
            }
            while value.first() == Some(&Tok::Ws) {
                value.remove(0);
            }
            let lname = if name.starts_with("--") { name } else { name.to_ascii_lowercase() };
            decls.push(Decl { name: lname, value, important });
        } else {
            let ps = p;
            while p < t.len() && t[p] != Tok::LBrace && t[p] != Tok::Semi {
                p += 1;
            }
            if p >= t.len() || t[p] == Tok::Semi {
                p += 1;
                continue;
            }
            let prelude = t[ps..p].to_vec();
            p += 1;
            let body = block(t, &mut p).to_vec();
            nested.push((prelude, body));
        }
    }
    (decls, nested)
}

/// A `style="..."` attribute.
pub fn parse_inline(s: &str) -> Vec<Decl> {
    parse_block(&tokenize(s)).0
}

// ── Selectors ────────────────────────────────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq)]
pub enum Comb {
    /// The last compound (no combinator after it).
    None,
    Descendant,
    Child,
    Next,
    Later,
}

#[derive(Clone, Debug, Default)]
pub struct Compound {
    pub tag: Option<String>,
    pub id: Option<String>,
    pub classes: Vec<String>,
    pub attrs: Vec<AttrSel>,
    pub pseudos: Vec<Pseudo>,
}

#[derive(Clone, Debug)]
pub struct AttrSel {
    pub name: String,
    /// "", "=", "~=", "|=", "^=", "$=", "*="
    pub op: String,
    pub value: String,
    pub ci: bool,
}

#[derive(Clone, Debug)]
pub enum Pseudo {
    Nth { a: i64, b: i64, last: bool, of_type: bool },
    Only { of_type: bool },
    Root,
    Empty,
    Not(Vec<Selector>),
    Is(Vec<Selector>),
    Has(Vec<Selector>),
    Link,
    Never,
    Always,
}

#[derive(Clone, Debug)]
pub struct Selector {
    /// Compounds left to right, each with the combinator that follows it.
    pub parts: Vec<(Compound, Comb)>,
    pub spec: (u32, u32, u32),
    pub pseudo_element: Option<String>,
}

pub fn parse_selector_list(t: &[Tok]) -> Vec<Selector> {
    let mut out = Vec::new();
    for part in split_commas(t) {
        if let Some(s) = parse_selector(&part) {
            out.push(s);
        } else {
            // A selector list with an invalid selector is dropped as a whole (as in browsers).
            return Vec::new();
        }
    }
    out
}

fn split_commas(t: &[Tok]) -> Vec<Vec<Tok>> {
    let mut parts: Vec<Vec<Tok>> = vec![Vec::new()];
    let mut depth = 0;
    for x in t {
        match x {
            Tok::LParen | Tok::Function(_) => depth += 1,
            Tok::RParen => depth -= 1,
            _ => {}
        }
        if *x == Tok::Comma && depth == 0 {
            parts.push(Vec::new());
        } else {
            parts.last_mut().unwrap().push(x.clone());
        }
    }
    parts.into_iter().filter(|p| p.iter().any(|x| *x != Tok::Ws)).collect()
}

fn parse_selector(t: &[Tok]) -> Option<Selector> {
    let mut parts: Vec<(Compound, Comb)> = Vec::new();
    let mut cur = Compound::default();
    let mut have = false;
    let mut spec = (0u32, 0u32, 0u32);
    let mut pseudo_element = None;
    let mut pending: Option<Comb> = None;
    let mut i = 0;
    // Leading/trailing whitespace is not a combinator.
    let t: Vec<Tok> = {
        let mut v = t.to_vec();
        while v.first() == Some(&Tok::Ws) {
            v.remove(0);
        }
        while v.last() == Some(&Tok::Ws) {
            v.pop();
        }
        v
    };
    // A relative selector (`> p` in :has(), nesting) starts with a combinator: keep it as `&`.
    while i < t.len() {
        let tok = &t[i];
        let comb = match tok {
            Tok::Ws => Some(Comb::Descendant),
            Tok::Delim('>') => Some(Comb::Child),
            Tok::Delim('+') => Some(Comb::Next),
            Tok::Delim('~') => Some(Comb::Later),
            _ => None,
        };
        if let Some(c) = comb {
            // Combine whitespace with a following combinator.
            if pending.is_none() || pending == Some(Comb::Descendant) {
                pending = Some(c);
            }
            i += 1;
            continue;
        }
        if let Some(c) = pending.take() {
            parts.push((std::mem::take(&mut cur), c));
            have = false;
        }
        match tok {
            Tok::Ident(n) => {
                cur.tag = Some(n.to_ascii_lowercase());
                spec.2 += 1;
                have = true;
            }
            Tok::Delim('*') | Tok::Delim('&') => have = true,
            Tok::Hash(h) => {
                cur.id = Some(h.clone());
                spec.0 += 1;
                have = true;
            }
            Tok::Delim('.') => {
                i += 1;
                cur.classes.push(t.get(i)?.ident()?.to_string());
                spec.1 += 1;
                have = true;
            }
            Tok::LBracket => {
                let mut j = i + 1;
                let mut inner = Vec::new();
                while j < t.len() && t[j] != Tok::RBracket {
                    if t[j] != Tok::Ws {
                        inner.push(t[j].clone());
                    }
                    j += 1;
                }
                i = j;
                let name = inner.first()?.ident()?.to_ascii_lowercase();
                let mut op = String::new();
                let mut k = 1;
                while k < inner.len() {
                    if let Tok::Delim(d) = inner[k] {
                        op.push(d);
                        k += 1;
                    } else {
                        break;
                    }
                }
                let value = match inner.get(k) {
                    Some(Tok::Ident(v)) | Some(Tok::Str(v)) => v.clone(),
                    Some(Tok::Num(v)) => crate::render::look::num(*v),
                    _ => String::new(),
                };
                let ci = inner.get(k + 1).map(|x| x.is_ident("i")).unwrap_or(false);
                cur.attrs.push(AttrSel { name, op, value, ci });
                spec.1 += 1;
                have = true;
            }
            Tok::Colon => {
                i += 1;
                let double = t.get(i) == Some(&Tok::Colon);
                if double {
                    i += 1;
                }
                match t.get(i)? {
                    Tok::Ident(n) => {
                        let n = n.to_ascii_lowercase();
                        if double || matches!(n.as_str(), "before" | "after" | "first-line" | "first-letter") {
                            pseudo_element = Some(n);
                            spec.2 += 1;
                        } else {
                            let ps = match n.as_str() {
                                "first-child" => Pseudo::Nth { a: 0, b: 1, last: false, of_type: false },
                                "last-child" => Pseudo::Nth { a: 0, b: 1, last: true, of_type: false },
                                "first-of-type" => Pseudo::Nth { a: 0, b: 1, last: false, of_type: true },
                                "last-of-type" => Pseudo::Nth { a: 0, b: 1, last: true, of_type: true },
                                "only-child" => Pseudo::Only { of_type: false },
                                "only-of-type" => Pseudo::Only { of_type: true },
                                "root" => Pseudo::Root,
                                "empty" => Pseudo::Empty,
                                "link" | "any-link" => Pseudo::Link,
                                "hover" | "focus" | "active" | "visited" | "focus-visible" | "focus-within" | "checked" | "disabled" | "target" | "placeholder-shown" | "invalid" => Pseudo::Never,
                                "enabled" | "defined" | "scope" => Pseudo::Always,
                                _ => Pseudo::Never,
                            };
                            cur.pseudos.push(ps);
                            spec.1 += 1;
                        }
                    }
                    Tok::Function(f) => {
                        let f = f.clone();
                        let mut j = i + 1;
                        let mut depth = 0;
                        let mut inner = Vec::new();
                        while j < t.len() {
                            match &t[j] {
                                Tok::LParen | Tok::Function(_) => depth += 1,
                                Tok::RParen => {
                                    if depth == 0 {
                                        break;
                                    }
                                    depth -= 1;
                                }
                                _ => {}
                            }
                            inner.push(t[j].clone());
                            j += 1;
                        }
                        i = j;
                        match f.as_str() {
                            "not" | "is" | "matches" | "where" | "has" | "-webkit-any" => {
                                let list = parse_selector_list(&inner);
                                let max = list.iter().map(|s| s.spec).max().unwrap_or((0, 0, 0));
                                if f != "where" {
                                    spec.0 += max.0;
                                    spec.1 += max.1;
                                    spec.2 += max.2;
                                }
                                cur.pseudos.push(match f.as_str() {
                                    "not" => Pseudo::Not(list),
                                    "has" => Pseudo::Has(list),
                                    _ => Pseudo::Is(list),
                                });
                            }
                            "nth-child" | "nth-last-child" | "nth-of-type" | "nth-last-of-type" => {
                                let (a, b) = parse_nth(&inner)?;
                                cur.pseudos.push(Pseudo::Nth { a, b, last: f.contains("last"), of_type: f.contains("of-type") });
                                spec.1 += 1;
                            }
                            "lang" | "dir" => {
                                cur.pseudos.push(Pseudo::Always);
                                spec.1 += 1;
                            }
                            _ => cur.pseudos.push(Pseudo::Never),
                        }
                    }
                    _ => return None,
                }
                have = true;
            }
            _ => return None,
        }
        i += 1;
    }
    if !have && parts.is_empty() {
        return None;
    }
    parts.push((cur, Comb::None));
    Some(Selector { parts, spec, pseudo_element })
}

/// `an+b`, `odd`, `even`, `3`, `-n+3`.
fn parse_nth(t: &[Tok]) -> Option<(i64, i64)> {
    let s: String = t
        .iter()
        .map(|x| match x {
            Tok::Ident(v) => v.to_ascii_lowercase(),
            Tok::Num(v) => {
                if *v >= 0.0 && matches!(x, Tok::Num(_)) {
                    format!("{}", *v as i64)
                } else {
                    format!("{}", *v as i64)
                }
            }
            Tok::Dim(v, u) => format!("{}{}", *v as i64, u),
            Tok::Delim(c) => c.to_string(),
            Tok::Ws => String::new(),
            _ => " ".into(),
        })
        .collect();
    let s = s.trim();
    // `of S` is not supported: take the an+b part.
    let s = s.split(" of ").next().unwrap_or(s);
    match s {
        "odd" => return Some((2, 1)),
        "even" => return Some((2, 0)),
        _ => {}
    }
    if let Some(np) = s.find('n') {
        let a_s = &s[..np];
        let a = match a_s {
            "" | "+" => 1,
            "-" => -1,
            x => x.parse().ok()?,
        };
        let rest = s[np + 1..].replace(' ', "");
        let b = if rest.is_empty() { 0 } else { rest.trim_start_matches('+').parse().ok()? };
        Some((a, b))
    } else {
        Some((0, s.trim_start_matches('+').parse().ok()?))
    }
}

// ── Matching ─────────────────────────────────────────────────────────────────────────────────

pub fn matches(sel: &Selector, dom: &Dom, el: usize) -> bool {
    match_from(&sel.parts, sel.parts.len() - 1, dom, el)
}

fn match_from(parts: &[(Compound, Comb)], k: usize, dom: &Dom, el: usize) -> bool {
    if !compound_matches(&parts[k].0, dom, el) {
        return false;
    }
    if k == 0 {
        return true;
    }
    let comb = &parts[k - 1].1;
    match comb {
        Comb::Child => parent_el(dom, el).map(|p| match_from(parts, k - 1, dom, p)).unwrap_or(false),
        Comb::Descendant => {
            let mut p = parent_el(dom, el);
            while let Some(x) = p {
                if match_from(parts, k - 1, dom, x) {
                    return true;
                }
                p = parent_el(dom, x);
            }
            false
        }
        Comb::Next => prev_el(dom, el).map(|p| match_from(parts, k - 1, dom, p)).unwrap_or(false),
        Comb::Later => {
            let mut p = prev_el(dom, el);
            while let Some(x) = p {
                if match_from(parts, k - 1, dom, x) {
                    return true;
                }
                p = prev_el(dom, x);
            }
            false
        }
        Comb::None => true,
    }
}

fn parent_el(dom: &Dom, el: usize) -> Option<usize> {
    dom.nodes[el].parent.filter(|&p| dom.is_element(p))
}

fn prev_el(dom: &Dom, el: usize) -> Option<usize> {
    let p = dom.nodes[el].parent?;
    let sibs = &dom.nodes[p].children;
    let pos = sibs.iter().position(|&s| s == el)?;
    sibs[..pos].iter().rev().copied().find(|&s| dom.is_element(s))
}

fn compound_matches(c: &Compound, dom: &Dom, el: usize) -> bool {
    let Some(tag) = dom.tag(el) else { return false };
    if let Some(t) = &c.tag {
        if t != tag {
            return false;
        }
    }
    if let Some(id) = &c.id {
        if dom.attr(el, "id") != Some(id.as_str()) {
            return false;
        }
    }
    for cl in &c.classes {
        if !dom.classes(el).any(|x| x == cl) {
            return false;
        }
    }
    for a in &c.attrs {
        let Some(v) = dom.attr(el, &a.name) else { return false };
        let (v, want) = if a.ci { (v.to_lowercase(), a.value.to_lowercase()) } else { (v.to_string(), a.value.clone()) };
        let ok = match a.op.as_str() {
            "" => true,
            "=" => v == want,
            "~=" => v.split_ascii_whitespace().any(|w| w == want),
            "|=" => v == want || v.starts_with(&format!("{want}-")),
            "^=" => !want.is_empty() && v.starts_with(&want),
            "$=" => !want.is_empty() && v.ends_with(&want),
            "*=" => !want.is_empty() && v.contains(&want),
            _ => false,
        };
        if !ok {
            return false;
        }
    }
    for p in &c.pseudos {
        let ok = match p {
            Pseudo::Nth { a, b, last, of_type } => {
                let Some(parent) = dom.nodes[el].parent else { return false };
                let sibs: Vec<usize> = dom.elements(parent).filter(|&s| !*of_type || dom.tag(s) == Some(tag)).collect();
                let pos = sibs.iter().position(|&s| s == el).unwrap_or(0);
                let idx = if *last { sibs.len() - pos } else { pos + 1 } as i64;
                if *a == 0 {
                    idx == *b
                } else {
                    (idx - b) % a == 0 && (idx - b) / a >= 0
                }
            }
            Pseudo::Only { of_type } => {
                let Some(parent) = dom.nodes[el].parent else { return false };
                dom.elements(parent).filter(|&s| !*of_type || dom.tag(s) == Some(tag)).count() == 1
            }
            Pseudo::Root => dom.nodes[el].parent.map(|p| !dom.is_element(p)).unwrap_or(true) && tag == "html",
            Pseudo::Empty => dom.nodes[el].children.iter().all(|&c| dom.text(c).map(|t| t.is_empty()).unwrap_or(false)),
            Pseudo::Not(list) => !list.iter().any(|s| matches(s, dom, el)),
            Pseudo::Is(list) => list.iter().any(|s| matches(s, dom, el)),
            Pseudo::Has(list) => {
                // Descendants (relative selectors starting with `>` are treated as descendants too).
                let mut stack: Vec<usize> = dom.nodes[el].children.clone();
                let mut found = false;
                while let Some(n) = stack.pop() {
                    if dom.is_element(n) && list.iter().any(|s| matches(s, dom, n)) {
                        found = true;
                        break;
                    }
                    stack.extend(dom.nodes[n].children.iter().copied());
                }
                found
            }
            Pseudo::Link => tag == "a" && dom.attr(el, "href").is_some(),
            Pseudo::Never => false,
            Pseudo::Always => true,
        };
        if !ok {
            return false;
        }
    }
    true
}

/// Tokens back to text (for messages and custom properties).
pub fn to_text(t: &[Tok]) -> String {
    let mut s = String::new();
    for x in t {
        match x {
            Tok::Ident(v) => s.push_str(v),
            Tok::Function(f) => {
                s.push_str(f);
                s.push('(');
            }
            Tok::At(v) => {
                s.push('@');
                s.push_str(v);
            }
            Tok::Hash(h) => {
                s.push('#');
                s.push_str(h);
            }
            Tok::Str(v) => {
                s.push('"');
                s.push_str(&v.replace('"', "\\\""));
                s.push('"');
            }
            Tok::Url(u) => {
                s.push_str("url(");
                s.push_str(u);
                s.push(')');
            }
            Tok::Num(v) => s.push_str(&crate::render::look::num(*v)),
            Tok::Pct(v) => {
                s.push_str(&crate::render::look::num(*v));
                s.push('%');
            }
            Tok::Dim(v, u) => {
                s.push_str(&crate::render::look::num(*v));
                s.push_str(u);
            }
            Tok::Delim(c) => s.push(*c),
            Tok::Ws => s.push(' '),
            Tok::Colon => s.push(':'),
            Tok::Semi => s.push(';'),
            Tok::Comma => s.push(','),
            Tok::LParen => s.push('('),
            Tok::RParen => s.push(')'),
            Tok::LBracket => s.push('['),
            Tok::RBracket => s.push(']'),
            Tok::LBrace => s.push('{'),
            Tok::RBrace => s.push('}'),
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::html;

    const M: Media = Media { width: 1280.0, height: 720.0 };

    #[test]
    fn tokens() {
        let t = tokenize("a{margin:-1.5em 10px 50%;color:#fff!important}");
        assert!(t.contains(&Tok::Dim(-1.5, "em".into())));
        assert!(t.contains(&Tok::Pct(50.0)));
        assert!(t.contains(&Tok::Hash("fff".into())));
        assert_eq!(tokenize("url( a b.png )"), vec![Tok::Url("a b.png".into())]);
        assert_eq!(tokenize("calc(100% - 2px)")[0], Tok::Function("calc".into()));
    }

    #[test]
    fn sheets_and_important() {
        let s = parse_sheet("/* c */ p, .x > b { color: red; margin: 0 !important } @media print { p { color: blue } } @media (min-width: 600px) { q { top: 1px } }", M);
        assert_eq!(s.rules.len(), 2);
        assert_eq!(s.rules[0].selectors.len(), 2);
        assert!(s.rules[0].decls[1].important);
        assert_eq!(s.rules[1].selectors[0].parts[0].0.tag.as_deref(), Some("q"));
    }

    #[test]
    fn nesting() {
        let s = parse_sheet(".card { padding: 4px; h3 { margin: 0 } &.wide { width: 10px } }", M);
        assert_eq!(s.rules.len(), 3);
        let d = html::parse("<div class='card wide'><h3>x</h3></div>");
        let div = d.find(0, "div").unwrap();
        let h3 = d.find(0, "h3").unwrap();
        assert!(matches(&s.rules[1].selectors[0], &d, h3));
        assert!(matches(&s.rules[2].selectors[0], &d, div));
    }

    #[test]
    fn selectors_match() {
        let d = html::parse("<ul id=l><li class='a b'>1</li><li data-k='v x'>2</li><li>3</li></ul><p>x</p>");
        let lis = d.find_all(0, "li");
        let sel = |s: &str| parse_selector_list(&tokenize(s));
        let m = |s: &str, e: usize| sel(s).iter().any(|x| matches(x, &d, e));
        assert!(m("#l > li.a.b", lis[0]));
        assert!(!m("#l > li.a.c", lis[0]));
        assert!(m("li:nth-child(2n+1)", lis[2]));
        assert!(!m("li:nth-child(odd)", lis[1]));
        assert!(m("li:last-child", lis[2]));
        assert!(m("li + li", lis[1]));
        assert!(!m("li + li", lis[0]));
        assert!(m("[data-k~=x]", lis[1]));
        assert!(m("li:not(.a)", lis[2]));
        assert!(m("ul ~ p", d.find(0, "p").unwrap()));
        assert!(m("ul:has(.a)", d.find(0, "ul").unwrap()));
        assert_eq!(sel("#l li.a:hover")[0].spec, (1, 2, 1));
        assert_eq!(sel("li::before")[0].pseudo_element.as_deref(), Some("before"));
    }
}

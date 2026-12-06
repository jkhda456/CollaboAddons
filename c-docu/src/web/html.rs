//! HTML as browsers take it, forgivingly: tags closed by what follows them (`<p>`, `<li>`, `<td>`),
//! void elements, entities, raw `<style>` and `<script>` text, implied `<html>`/`<body>`. A tree of
//! elements and text that the style and layout code walks.

#[derive(Clone, Debug)]
pub enum Kind {
    Document,
    Element { tag: String, attrs: Vec<(String, String)> },
    Text(String),
}

#[derive(Clone, Debug)]
pub struct Node {
    pub kind: Kind,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
}

#[derive(Clone, Debug)]
pub struct Dom {
    pub nodes: Vec<Node>,
}

const VOID: &[&str] = &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"];
const RAW: &[&str] = &["script", "style", "textarea", "title", "xmp"];
/// Start tags that close an open `<p>`.
const CLOSES_P: &[&str] = &[
    "address", "article", "aside", "blockquote", "center", "details", "dialog", "dir", "div", "dl", "fieldset", "figcaption", "figure", "footer", "form", "h1", "h2", "h3", "h4", "h5", "h6",
    "header", "hgroup", "hr", "main", "menu", "nav", "ol", "p", "pre", "section", "table", "ul", "search",
];

impl Dom {
    pub fn tag(&self, i: usize) -> Option<&str> {
        match &self.nodes[i].kind {
            Kind::Element { tag, .. } => Some(tag),
            _ => None,
        }
    }
    pub fn attr(&self, i: usize, name: &str) -> Option<&str> {
        match &self.nodes[i].kind {
            Kind::Element { attrs, .. } => attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str()),
            _ => None,
        }
    }
    pub fn text(&self, i: usize) -> Option<&str> {
        match &self.nodes[i].kind {
            Kind::Text(t) => Some(t),
            _ => None,
        }
    }
    pub fn is_element(&self, i: usize) -> bool {
        matches!(self.nodes[i].kind, Kind::Element { .. })
    }
    /// Element children only.
    pub fn elements(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        self.nodes[i].children.iter().copied().filter(move |&c| self.is_element(c))
    }
    /// The first element named `tag` in document order.
    pub fn find(&self, from: usize, tag: &str) -> Option<usize> {
        let mut stack = vec![from];
        while let Some(i) = stack.pop() {
            if self.tag(i) == Some(tag) {
                return Some(i);
            }
            for &c in self.nodes[i].children.iter().rev() {
                stack.push(c);
            }
        }
        None
    }
    pub fn find_all(&self, from: usize, tag: &str) -> Vec<usize> {
        let mut out = Vec::new();
        let mut stack = vec![from];
        while let Some(i) = stack.pop() {
            if self.tag(i) == Some(tag) {
                out.push(i);
            }
            for &c in self.nodes[i].children.iter().rev() {
                stack.push(c);
            }
        }
        out
    }
    /// All the text under a node.
    pub fn text_content(&self, i: usize) -> String {
        let mut s = String::new();
        let mut stack = vec![i];
        while let Some(n) = stack.pop() {
            if let Kind::Text(t) = &self.nodes[n].kind {
                s.push_str(t);
            }
            for &c in self.nodes[n].children.iter().rev() {
                stack.push(c);
            }
        }
        s
    }
    pub fn classes(&self, i: usize) -> impl Iterator<Item = &str> {
        self.attr(i, "class").unwrap_or("").split_ascii_whitespace()
    }
    /// Index among the parent's element children (0-based), and their count.
    pub fn element_index(&self, i: usize) -> (usize, usize) {
        match self.nodes[i].parent {
            Some(p) => {
                let sibs: Vec<usize> = self.elements(p).collect();
                (sibs.iter().position(|&s| s == i).unwrap_or(0), sibs.len())
            }
            None => (0, 1),
        }
    }
    fn push(&mut self, parent: usize, kind: Kind) -> usize {
        let i = self.nodes.len();
        self.nodes.push(Node { kind, parent: Some(parent), children: Vec::new() });
        self.nodes[parent].children.push(i);
        i
    }
    /// The `<body>` (or the document when there is none: a fragment).
    pub fn body(&self) -> usize {
        self.find(0, "body").unwrap_or(0)
    }
}

pub fn parse(src: &str) -> Dom {
    let mut dom = Dom { nodes: vec![Node { kind: Kind::Document, parent: None, children: Vec::new() }] };
    let mut stack: Vec<usize> = vec![0];
    let b = src.as_bytes();
    let mut i = 0;
    let mut text = String::new();
    let flush = |dom: &mut Dom, stack: &Vec<usize>, text: &mut String| {
        if !text.is_empty() {
            let parent = *stack.last().unwrap();
            // Merge with a preceding text node.
            if let Some(&last) = dom.nodes[parent].children.last() {
                if let Kind::Text(t) = &mut dom.nodes[last].kind {
                    t.push_str(&decode(text));
                    text.clear();
                    return;
                }
            }
            let t = decode(text);
            dom.push(parent, Kind::Text(t));
            text.clear();
        }
    };
    while i < b.len() {
        if b[i] != b'<' {
            let start = i;
            while i < b.len() && b[i] != b'<' {
                i += 1;
            }
            text.push_str(&src[start..i]);
            continue;
        }
        // Comments, doctype, CDATA, processing instructions.
        if src[i..].starts_with("<!--") {
            flush(&mut dom, &stack, &mut text);
            i = src[i + 4..].find("-->").map(|e| i + 4 + e + 3).unwrap_or(b.len());
            continue;
        }
        if src[i..].starts_with("<![CDATA[") {
            let end = src[i + 9..].find("]]>").map(|e| i + 9 + e).unwrap_or(b.len());
            text.push_str(&src[i + 9..end].replace('&', "&amp;").replace('<', "&lt;"));
            i = (end + 3).min(b.len());
            continue;
        }
        if src[i..].starts_with("<!") || src[i..].starts_with("<?") {
            flush(&mut dom, &stack, &mut text);
            i = src[i..].find('>').map(|e| i + e + 1).unwrap_or(b.len());
            continue;
        }
        // End tag.
        if src[i..].starts_with("</") {
            let start = i + 2;
            let mut j = start;
            while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'-' || b[j] == b':') {
                j += 1;
            }
            if j == start {
                text.push('<');
                i += 1;
                continue;
            }
            flush(&mut dom, &stack, &mut text);
            let name = src[start..j].to_ascii_lowercase();
            i = src[j..].find('>').map(|e| j + e + 1).unwrap_or(b.len());
            if name == "br" {
                let parent = *stack.last().unwrap();
                dom.push(parent, Kind::Element { tag: "br".into(), attrs: Vec::new() });
                continue;
            }
            if name == "p" && !stack.iter().any(|&s| dom.tag(s) == Some("p")) {
                // </p> with no <p>: an empty paragraph, as browsers make.
                let parent = *stack.last().unwrap();
                dom.push(parent, Kind::Element { tag: "p".into(), attrs: Vec::new() });
                continue;
            }
            if let Some(pos) = stack.iter().rposition(|&s| dom.tag(s) == Some(name.as_str())) {
                if pos > 0 {
                    stack.truncate(pos);
                }
            }
            continue;
        }
        // Start tag.
        let tag_start = i;
        let start = i + 1;
        let mut j = start;
        while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'-' || b[j] == b':' || b[j] == b'_') {
            j += 1;
        }
        if j == start || !b[start].is_ascii_alphabetic() {
            text.push('<');
            i += 1;
            continue;
        }
        flush(&mut dom, &stack, &mut text);
        let name = src[start..j].to_ascii_lowercase();
        let (attrs, end, self_closing) = parse_attrs(src, j);
        i = end;
        // Implied end tags.
        let open = |dom: &Dom, stack: &Vec<usize>, t: &str| stack.iter().rposition(|&s| dom.tag(s) == Some(t));
        if CLOSES_P.contains(&name.as_str()) {
            if let Some(pos) = open(&dom, &stack, "p") {
                // Only when no table cell or list item lies between (their p stays open there).
                if !stack[pos..].iter().any(|&s| matches!(dom.tag(s), Some("td" | "th" | "li" | "button"))) {
                    stack.truncate(pos);
                }
            }
        }
        match name.as_str() {
            "li" => close_until(&dom, &mut stack, &["li"], &["ul", "ol", "menu", "dir"]),
            "dt" | "dd" => close_until(&dom, &mut stack, &["dt", "dd"], &["dl"]),
            "tr" => close_until(&dom, &mut stack, &["tr", "td", "th"], &["table", "thead", "tbody", "tfoot"]),
            "td" | "th" => close_until(&dom, &mut stack, &["td", "th"], &["tr", "table"]),
            "thead" | "tbody" | "tfoot" => close_until(&dom, &mut stack, &["thead", "tbody", "tfoot", "tr", "td", "th"], &["table"]),
            "option" => close_until(&dom, &mut stack, &["option"], &["select", "datalist"]),
            "html" | "body" | "head" => {
                // Merge attributes into an existing one; never nest.
                if let Some(&e) = stack.iter().find(|&&s| dom.tag(s) == Some(name.as_str())) {
                    if let Kind::Element { attrs: a, .. } = &mut dom.nodes[e].kind {
                        for (k, v) in attrs {
                            if !a.iter().any(|(k2, _)| *k2 == k) {
                                a.push((k, v));
                            }
                        }
                    }
                    continue;
                }
                if name == "body" {
                    if let Some(pos) = open(&dom, &stack, "head") {
                        stack.truncate(pos);
                    }
                }
            }
            _ => {}
        }
        let parent = *stack.last().unwrap();
        // An inline <svg>: kept as its source (drawn as a picture), case and all.
        if name == "svg" && !self_closing {
            let lower = src[i..].to_ascii_lowercase();
            let end = lower.find("</svg").map(|e| i + e).unwrap_or(b.len());
            let close = src[end..].find('>').map(|e| end + e + 1).unwrap_or(b.len());
            let mut attrs = attrs;
            attrs.push(("__raw".into(), src[tag_start..close].to_string()));
            dom.push(parent, Kind::Element { tag: name, attrs });
            i = close;
            continue;
        }
        let el = dom.push(parent, Kind::Element { tag: name.clone(), attrs });
        if RAW.contains(&name.as_str()) && !self_closing {
            let close = format!("</{name}");
            let lower = src[i..].to_ascii_lowercase();
            let end = lower.find(&close).map(|e| i + e).unwrap_or(b.len());
            let raw = &src[i..end];
            if !raw.is_empty() {
                let t = if name == "textarea" || name == "title" { decode(raw) } else { raw.to_string() };
                dom.push(el, Kind::Text(t));
            }
            i = src[end..].find('>').map(|e| end + e + 1).unwrap_or(b.len());
            continue;
        }
        if !VOID.contains(&name.as_str()) && !self_closing {
            stack.push(el);
        }
    }
    flush(&mut dom, &stack, &mut text);
    implied(&mut dom);
    dom
}

const HEAD_TAGS: &[&str] = &["head", "title", "style", "link", "meta", "base", "script", "noscript", "template"];

/// The document as browsers build it: one `<html>` with a `<head>` and a `<body>` (a fragment's
/// style sheets in the head, the rest in the body).
fn implied(dom: &mut Dom) {
    let top: Vec<usize> = dom.nodes[0].children.clone();
    let html = top.iter().copied().find(|&c| dom.tag(c) == Some("html"));
    let html = match html {
        Some(h) => h,
        None => {
            let h = dom.nodes.len();
            dom.nodes.push(Node { kind: Kind::Element { tag: "html".into(), attrs: Vec::new() }, parent: Some(0), children: Vec::new() });
            for c in top {
                if dom.text(c).map(|t| t.trim().is_empty()).unwrap_or(false) {
                    continue;
                }
                dom.nodes[c].parent = Some(h);
                dom.nodes[h].children.push(c);
            }
            dom.nodes[0].children = vec![h];
            h
        }
    };
    let kids: Vec<usize> = dom.nodes[html].children.clone();
    let head = kids.iter().copied().find(|&c| dom.tag(c) == Some("head"));
    let body = kids.iter().copied().find(|&c| dom.tag(c) == Some("body"));
    let mut new_head = Vec::new();
    let mut new_body = Vec::new();
    for c in kids {
        if Some(c) == head || Some(c) == body {
            continue;
        }
        if dom.text(c).map(|t| t.trim().is_empty()).unwrap_or(false) {
            continue;
        }
        if body.is_none() && dom.tag(c).map(|t| HEAD_TAGS.contains(&t)).unwrap_or(false) && new_body.is_empty() {
            new_head.push(c);
        } else {
            new_body.push(c);
        }
    }
    let head = head.unwrap_or_else(|| {
        let h = dom.nodes.len();
        dom.nodes.push(Node { kind: Kind::Element { tag: "head".into(), attrs: Vec::new() }, parent: Some(html), children: Vec::new() });
        h
    });
    let body = body.unwrap_or_else(|| {
        let b = dom.nodes.len();
        dom.nodes.push(Node { kind: Kind::Element { tag: "body".into(), attrs: Vec::new() }, parent: Some(html), children: Vec::new() });
        b
    });
    for c in new_head {
        dom.nodes[c].parent = Some(head);
        dom.nodes[head].children.push(c);
    }
    // Stray content around an explicit body goes into it, in place.
    let mut body_kids = Vec::new();
    let existing = std::mem::take(&mut dom.nodes[body].children);
    let mut placed = false;
    for c in new_body {
        let before_body = dom.nodes[html].children.iter().position(|&x| x == c).unwrap_or(0) < dom.nodes[html].children.iter().position(|&x| x == body).unwrap_or(usize::MAX);
        if !before_body && !placed {
            body_kids.extend(existing.iter().copied());
            placed = true;
        }
        dom.nodes[c].parent = Some(body);
        body_kids.push(c);
    }
    if !placed {
        body_kids.extend(existing);
    }
    dom.nodes[body].children = body_kids;
    dom.nodes[html].children = vec![head, body];
}

/// Closes the outermost open element named in `names` (and what is inside it), looking no
/// further out than a `scope` element.
fn close_until(dom: &Dom, stack: &mut Vec<usize>, names: &[&str], scope: &[&str]) {
    let mut found = None;
    for pos in (1..stack.len()).rev() {
        let t = dom.tag(stack[pos]).unwrap_or("");
        if scope.contains(&t) {
            break;
        }
        if names.contains(&t) {
            found = Some(pos);
        }
    }
    if let Some(pos) = found {
        stack.truncate(pos);
    }
}

/// Attributes from `at` to the tag's `>`: (attributes, index after `>`, self-closing).
fn parse_attrs(src: &str, mut i: usize) -> (Vec<(String, String)>, usize, bool) {
    let b = src.as_bytes();
    let mut attrs: Vec<(String, String)> = Vec::new();
    let mut self_closing = false;
    loop {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() {
            return (attrs, i, self_closing);
        }
        if b[i] == b'>' {
            return (attrs, i + 1, self_closing);
        }
        if b[i] == b'/' {
            self_closing = true;
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' && b[i] != b'>' && !(b[i] == b'/' && b.get(i + 1) == Some(&b'>')) {
            i += 1;
        }
        let name = src[start..i].to_ascii_lowercase();
        if name.is_empty() {
            i += 1;
            continue;
        }
        self_closing = false;
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let q = b[i];
                let vs = i + 1;
                let mut j = vs;
                while j < b.len() && b[j] != q {
                    j += 1;
                }
                value = decode(&src[vs..j]);
                i = (j + 1).min(b.len());
            } else {
                let vs = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                    i += 1;
                }
                value = decode(&src[vs..i]);
            }
        }
        if !attrs.iter().any(|(k, _)| *k == name) {
            attrs.push((name, value));
        }
    }
}

/// Character references: `&amp;`, `&#38;`, `&#x26;`, and the named ones documents use.
pub fn decode(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find('&') {
        out.push_str(&rest[..p]);
        rest = &rest[p..];
        let end = rest[1..].find(|c: char| !(c.is_ascii_alphanumeric() || c == '#')).map(|e| e + 1).unwrap_or(rest.len());
        let name = &rest[1..end];
        let has_semi = rest[end..].starts_with(';');
        let ch: Option<String> = if let Some(num) = name.strip_prefix('#') {
            let v = if let Some(h) = num.strip_prefix('x').or_else(|| num.strip_prefix('X')) { u32::from_str_radix(h, 16).ok() } else { num.parse().ok() };
            v.map(|v| char::from_u32(v).unwrap_or('\u{FFFD}').to_string())
        } else {
            entity(name).map(|c| c.to_string())
        };
        match ch {
            Some(c) if !name.is_empty() => {
                out.push_str(&c);
                rest = &rest[end + usize::from(has_semi)..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn entity(name: &str) -> Option<&'static str> {
    Some(match name {
        "amp" | "AMP" => "&",
        "lt" | "LT" => "<",
        "gt" | "GT" => ">",
        "quot" | "QUOT" => "\"",
        "apos" => "'",
        "nbsp" => "\u{a0}",
        "ensp" => "\u{2002}",
        "emsp" => "\u{2003}",
        "thinsp" => "\u{2009}",
        "zwj" => "\u{200d}",
        "zwnj" => "\u{200c}",
        "shy" => "\u{ad}",
        "copy" => "©",
        "reg" => "®",
        "trade" => "™",
        "hellip" => "…",
        "mdash" => "—",
        "ndash" => "–",
        "lsquo" => "‘",
        "rsquo" => "’",
        "ldquo" => "“",
        "rdquo" => "”",
        "sbquo" => "‚",
        "bdquo" => "„",
        "laquo" => "«",
        "raquo" => "»",
        "lsaquo" => "‹",
        "rsaquo" => "›",
        "bull" => "•",
        "middot" => "·",
        "times" => "×",
        "divide" => "÷",
        "deg" => "°",
        "plusmn" => "±",
        "minus" => "−",
        "le" => "≤",
        "ge" => "≥",
        "ne" => "≠",
        "asymp" => "≈",
        "infin" => "∞",
        "larr" => "←",
        "rarr" => "→",
        "uarr" => "↑",
        "darr" => "↓",
        "harr" => "↔",
        "lArr" => "⇐",
        "rArr" => "⇒",
        "check" => "✓",
        "cross" => "✗",
        "star" => "☆",
        "starf" => "★",
        "hearts" => "♥",
        "euro" => "€",
        "yen" => "¥",
        "pound" => "£",
        "cent" => "¢",
        "won" => "₩",
        "sect" => "§",
        "para" => "¶",
        "dagger" => "†",
        "Dagger" => "‡",
        "permil" => "‰",
        "prime" => "′",
        "Prime" => "″",
        "frac12" => "½",
        "frac14" => "¼",
        "frac34" => "¾",
        "sup1" => "¹",
        "sup2" => "²",
        "sup3" => "³",
        "micro" => "µ",
        "alpha" => "α",
        "beta" => "β",
        "gamma" => "γ",
        "delta" => "δ",
        "pi" => "π",
        "sigma" => "σ",
        "Omega" => "Ω",
        "iexcl" => "¡",
        "iquest" => "¿",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outline(d: &Dom, i: usize, out: &mut String) {
        match &d.nodes[i].kind {
            Kind::Element { tag, .. } => {
                out.push('<');
                out.push_str(tag);
                out.push('>');
                for &c in &d.nodes[i].children {
                    outline(d, c, out);
                }
                out.push_str("</");
                out.push_str(tag);
                out.push('>');
            }
            Kind::Text(t) => out.push_str(t),
            Kind::Document => {
                for &c in &d.nodes[i].children {
                    outline(d, c, out);
                }
            }
        }
    }

    fn tree(s: &str) -> String {
        let d = parse(s);
        let mut o = String::new();
        for &c in &d.nodes[d.body()].children {
            outline(&d, c, &mut o);
        }
        o
    }

    #[test]
    fn implied_end_tags() {
        assert_eq!(tree("<p>a<p>b<div>c</div>"), "<p>a</p><p>b</p><div>c</div>");
        assert_eq!(tree("<ul><li>a<li>b</ul>"), "<ul><li>a</li><li>b</li></ul>");
        assert_eq!(tree("<table><tr><td>1<td>2<tr><td>3</table>"), "<table><tr><td>1</td><td>2</td></tr><tr><td>3</td></tr></table>");
        assert_eq!(tree("a<br>b<img src=x>c"), "a<br></br>b<img></img>c");
    }

    #[test]
    fn raw_text_and_entities() {
        let d = parse("<style>p > a { color: red }</style><p title='a &amp; b'>&lt;&#x41;&#66;&nbsp;&bogus; &amp</p>");
        assert_eq!(d.tag(d.nodes[d.find(0, "style").unwrap()].parent.unwrap()), Some("head"));
        let st = d.find(0, "style").unwrap();
        assert_eq!(d.text_content(st), "p > a { color: red }");
        let p = d.find(0, "p").unwrap();
        assert_eq!(d.attr(p, "title"), Some("a & b"));
        assert_eq!(d.text_content(p), "<AB\u{a0}&bogus; &");
    }
}

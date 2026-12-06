//! Computed style: the cascade (the browser's own style sheet, docu's theme sheet, the page's
//! sheets and `style` attributes, `!important`), inheritance, custom properties and `var()`,
//! `calc()`/`min()`/`max()`/`clamp()`, units (px pt cm mm in em rem ex ch vw vh %), shorthands
//! (margin, padding, border, border-radius, background, font, flex, gap, grid-*, place-*, inset,
//! list-style, text-decoration) and colors (all CSS names, #hex, rgb(), hsl(), color-mix(),
//! currentColor, and the document's theme colors as `var(--accent1)`).

use super::css::{self, Decl, Media, Sheet, Tok};
use super::html::{Dom, Kind};
use std::collections::HashMap;

// ── Values ───────────────────────────────────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq)]
pub enum Calc {
    Px(f32),
    Pct(f32),
    Num(f32),
    Add(Box<Calc>, Box<Calc>),
    Sub(Box<Calc>, Box<Calc>),
    Mul(Box<Calc>, Box<Calc>),
    Div(Box<Calc>, Box<Calc>),
    Min(Vec<Calc>),
    Max(Vec<Calc>),
    Clamp(Box<Calc>, Box<Calc>, Box<Calc>),
}

impl Calc {
    pub fn eval(&self, basis: f32) -> f32 {
        match self {
            Calc::Px(v) | Calc::Num(v) => *v,
            Calc::Pct(p) => basis * p / 100.0,
            Calc::Add(a, b) => a.eval(basis) + b.eval(basis),
            Calc::Sub(a, b) => a.eval(basis) - b.eval(basis),
            Calc::Mul(a, b) => a.eval(basis) * b.eval(basis),
            Calc::Div(a, b) => {
                let d = b.eval(basis);
                if d == 0.0 {
                    0.0
                } else {
                    a.eval(basis) / d
                }
            }
            Calc::Min(v) => v.iter().map(|x| x.eval(basis)).fold(f32::INFINITY, f32::min),
            Calc::Max(v) => v.iter().map(|x| x.eval(basis)).fold(f32::NEG_INFINITY, f32::max),
            Calc::Clamp(a, b, c) => b.eval(basis).max(a.eval(basis)).min(c.eval(basis)).max(a.eval(basis)),
        }
    }
    fn has_pct(&self) -> bool {
        match self {
            Calc::Pct(_) => true,
            Calc::Px(_) | Calc::Num(_) => false,
            Calc::Add(a, b) | Calc::Sub(a, b) | Calc::Mul(a, b) | Calc::Div(a, b) => a.has_pct() || b.has_pct(),
            Calc::Min(v) | Calc::Max(v) => v.iter().any(|x| x.has_pct()),
            Calc::Clamp(a, b, c) => a.has_pct() || b.has_pct() || c.has_pct(),
        }
    }
}

/// A length as layout takes it.
#[derive(Clone, Debug, PartialEq)]
pub enum Len {
    Auto,
    Px(f32),
    Pct(f32),
    Calc(std::rc::Rc<Calc>),
    /// min-content, max-content, fit-content (taken as auto, sized by content).
    Content,
    /// `none` (max-width/max-height).
    None,
}

impl Len {
    pub fn px_or(&self, basis: f32, auto: f32) -> f32 {
        match self {
            Len::Px(v) => *v,
            Len::Pct(p) => basis * p / 100.0,
            Len::Calc(c) => c.eval(basis),
            _ => auto,
        }
    }
    pub fn is_auto(&self) -> bool {
        matches!(self, Len::Auto | Len::Content | Len::None)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: f32,
    /// A theme color (`accent1`, `tx1` …): written as a reference where the format has them.
    pub scheme: Option<String>,
    /// DrawingML modifiers on a theme color (`lumMod`, `lumOff`, in thousandths of a percent).
    pub mods: Vec<(String, i32)>,
    pub current: bool,
}

impl Color {
    pub const TRANSPARENT: Color = Color { r: 0, g: 0, b: 0, a: 0.0, scheme: None, mods: Vec::new(), current: false };
    pub fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color { r, g, b, a: 1.0, scheme: None, mods: Vec::new(), current: false }
    }
    pub fn black() -> Color {
        Color::rgb(0, 0, 0)
    }
    pub fn hex(&self) -> String {
        format!("{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }
    pub fn visible(&self) -> bool {
        self.a > 0.001
    }
    pub fn current_color() -> Color {
        Color { current: true, ..Color::black() }
    }
    pub fn with_alpha(&self, a: f32) -> Color {
        Color { a: self.a * a, ..self.clone() }
    }
    pub fn css(&self) -> String {
        if self.a >= 0.999 {
            format!("#{}", self.hex())
        } else {
            format!("rgba({}, {}, {}, {})", self.r, self.g, self.b, crate::render::look::num(self.a as f64))
        }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Border {
    pub width: f32,
    /// none hidden solid dashed dotted double groove ridge inset outset
    pub style: String,
    pub color: Option<Color>,
}

impl Border {
    pub fn visible(&self) -> bool {
        self.width > 0.0 && !matches!(self.style.as_str(), "none" | "hidden" | "") && self.color.as_ref().map(|c| c.visible()).unwrap_or(true)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shadow {
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Color,
    pub inset: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Image {
    Url(String),
    /// angle in degrees (CSS: 180 = to bottom), stops (color, position 0..1 or none)
    Linear(f32, Vec<(Color, Option<f32>)>),
    Radial(Vec<(Color, Option<f32>)>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Display {
    None,
    Contents,
    Block,
    Inline,
    InlineBlock,
    Flex,
    InlineFlex,
    Grid,
    InlineGrid,
    ListItem,
    Table,
    InlineTable,
    TableRowGroup,
    TableHeaderGroup,
    TableFooterGroup,
    TableRow,
    TableCell,
    TableCaption,
    TableColumn,
    TableColumnGroup,
}

impl Display {
    pub fn is_inline_level(&self) -> bool {
        matches!(self, Display::Inline | Display::InlineBlock | Display::InlineFlex | Display::InlineGrid | Display::InlineTable)
    }
    /// The block-level equivalent (flex and grid items, floated and absolute boxes).
    pub fn blockify(self) -> Display {
        match self {
            Display::Inline | Display::InlineBlock => Display::Block,
            Display::InlineFlex => Display::Flex,
            Display::InlineGrid => Display::Grid,
            Display::InlineTable => Display::Table,
            Display::TableRowGroup | Display::TableHeaderGroup | Display::TableFooterGroup | Display::TableRow | Display::TableCell | Display::TableCaption => Display::Block,
            d => d,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Position {
    Static,
    Relative,
    Absolute,
    Fixed,
    Sticky,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Track {
    Len(Len),
    Fr(f32),
    Auto,
    MinContent,
    MaxContent,
    FitContent(Len),
    MinMax(Box<Track>, Box<Track>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum TrackItem {
    One(Track),
    /// repeat(N | auto-fill | auto-fit, tracks); 0 = auto-fill, -1 = auto-fit
    Repeat(i32, Vec<Track>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum GridLine {
    Auto,
    Line(i16),
    Span(u16),
    Named(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LineHeight {
    Normal,
    Number(f32),
    Px(f32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub display: Display,
    pub position: Position,
    /// top right bottom left
    pub inset: [Len; 4],
    pub z_index: Option<i32>,
    pub float: String,
    pub clear: String,
    pub border_box: bool,
    pub width: Len,
    pub height: Len,
    pub min_width: Len,
    pub min_height: Len,
    pub max_width: Len,
    pub max_height: Len,
    pub aspect_ratio: Option<f32>,
    pub margin: [Len; 4],
    pub padding: [Len; 4],
    pub border: [Border; 4],
    /// top-left, top-right, bottom-right, bottom-left: (horizontal, vertical)
    pub radius: [(Len, Len); 4],
    pub overflow_hidden: bool,
    pub flex_direction: String,
    pub flex_wrap: String,
    pub justify_content: String,
    pub align_items: String,
    pub align_self: String,
    pub align_content: String,
    pub justify_items: String,
    pub justify_self: String,
    pub flex_grow: f32,
    pub flex_shrink: f32,
    pub flex_basis: Len,
    pub order: i32,
    pub row_gap: Len,
    pub column_gap: Len,
    pub grid_template_columns: Vec<TrackItem>,
    pub grid_template_rows: Vec<TrackItem>,
    pub grid_auto_columns: Vec<Track>,
    pub grid_auto_rows: Vec<Track>,
    pub grid_auto_flow_column: bool,
    pub grid_auto_flow_dense: bool,
    pub grid_template_areas: Vec<Vec<String>>,
    /// row start, row end, column start, column end
    pub grid_lines: [GridLine; 4],
    pub background_color: Color,
    pub background_image: Vec<Image>,
    pub background_size: String,
    pub background_position: String,
    pub background_repeat: String,
    pub opacity: f32,
    pub box_shadow: Vec<Shadow>,
    pub rotate: f32,
    pub scale: (f32, f32),
    pub translate: (Len, Len),
    pub object_fit: String,
    pub object_position: String,
    pub content: Option<Vec<String>>,
    // inherited
    pub visibility_hidden: bool,
    pub color: Color,
    pub font_family: Vec<String>,
    pub font_size: f32,
    pub font_weight: u16,
    pub italic: bool,
    pub small_caps: bool,
    pub line_height: LineHeight,
    /// start left right center justify end
    pub text_align: String,
    pub text_indent: Len,
    pub letter_spacing: f32,
    pub word_spacing: f32,
    pub text_transform: String,
    pub white_space: String,
    pub keep_all: bool,
    pub list_style_type: String,
    pub list_style_inside: bool,
    pub text_shadow: Vec<Shadow>,
    pub vertical_writing: bool,
    pub rtl: bool,
    pub border_collapse: bool,
    pub border_spacing: f32,
    // not inherited, propagated to inline content by layout
    pub text_decoration: Vec<String>,
    pub text_decoration_color: Option<Color>,
    pub text_decoration_style: String,
    pub vertical_align: String,
    /// `break-before: page` (a new page in a Word document).
    pub break_before: bool,
}

impl Style {
    pub fn initial() -> Style {
        let b = Border { width: 3.0, style: "none".into(), color: None };
        Style {
            display: Display::Inline,
            position: Position::Static,
            inset: [Len::Auto, Len::Auto, Len::Auto, Len::Auto],
            z_index: None,
            float: "none".into(),
            clear: "none".into(),
            border_box: false,
            width: Len::Auto,
            height: Len::Auto,
            min_width: Len::Auto,
            min_height: Len::Auto,
            max_width: Len::None,
            max_height: Len::None,
            aspect_ratio: None,
            margin: [Len::Px(0.0), Len::Px(0.0), Len::Px(0.0), Len::Px(0.0)],
            padding: [Len::Px(0.0), Len::Px(0.0), Len::Px(0.0), Len::Px(0.0)],
            border: [b.clone(), b.clone(), b.clone(), b],
            radius: [(Len::Px(0.0), Len::Px(0.0)), (Len::Px(0.0), Len::Px(0.0)), (Len::Px(0.0), Len::Px(0.0)), (Len::Px(0.0), Len::Px(0.0))],
            overflow_hidden: false,
            flex_direction: "row".into(),
            flex_wrap: "nowrap".into(),
            justify_content: "normal".into(),
            align_items: "normal".into(),
            align_self: "auto".into(),
            align_content: "normal".into(),
            justify_items: "normal".into(),
            justify_self: "auto".into(),
            flex_grow: 0.0,
            flex_shrink: 1.0,
            flex_basis: Len::Auto,
            order: 0,
            row_gap: Len::Px(0.0),
            column_gap: Len::Px(0.0),
            grid_template_columns: Vec::new(),
            grid_template_rows: Vec::new(),
            grid_auto_columns: Vec::new(),
            grid_auto_rows: Vec::new(),
            grid_auto_flow_column: false,
            grid_auto_flow_dense: false,
            grid_template_areas: Vec::new(),
            grid_lines: [GridLine::Auto, GridLine::Auto, GridLine::Auto, GridLine::Auto],
            background_color: Color::TRANSPARENT,
            background_image: Vec::new(),
            background_size: "auto".into(),
            background_position: "0% 0%".into(),
            background_repeat: "repeat".into(),
            opacity: 1.0,
            box_shadow: Vec::new(),
            rotate: 0.0,
            scale: (1.0, 1.0),
            translate: (Len::Px(0.0), Len::Px(0.0)),
            object_fit: "fill".into(),
            object_position: "50% 50%".into(),
            content: None,
            visibility_hidden: false,
            color: Color::black(),
            font_family: vec!["sans-serif".into()],
            font_size: 16.0,
            font_weight: 400,
            italic: false,
            small_caps: false,
            line_height: LineHeight::Normal,
            text_align: "start".into(),
            text_indent: Len::Px(0.0),
            letter_spacing: 0.0,
            word_spacing: 0.0,
            text_transform: "none".into(),
            white_space: "normal".into(),
            keep_all: false,
            list_style_type: "disc".into(),
            list_style_inside: false,
            text_shadow: Vec::new(),
            vertical_writing: false,
            rtl: false,
            border_collapse: false,
            border_spacing: 0.0,
            text_decoration: Vec::new(),
            text_decoration_color: None,
            text_decoration_style: "solid".into(),
            vertical_align: "baseline".into(),
            break_before: false,
        }
    }

    /// The initial style with the inherited properties taken from `p`.
    fn inheriting(p: &Style) -> Style {
        Style {
            visibility_hidden: p.visibility_hidden,
            color: p.color.clone(),
            font_family: p.font_family.clone(),
            font_size: p.font_size,
            font_weight: p.font_weight,
            italic: p.italic,
            small_caps: p.small_caps,
            line_height: p.line_height,
            text_align: p.text_align.clone(),
            text_indent: p.text_indent.clone(),
            letter_spacing: p.letter_spacing,
            word_spacing: p.word_spacing,
            text_transform: p.text_transform.clone(),
            white_space: p.white_space.clone(),
            keep_all: p.keep_all,
            list_style_type: p.list_style_type.clone(),
            list_style_inside: p.list_style_inside,
            text_shadow: p.text_shadow.clone(),
            vertical_writing: p.vertical_writing,
            rtl: p.rtl,
            border_collapse: p.border_collapse,
            border_spacing: p.border_spacing,
            ..Style::initial()
        }
    }

    pub fn bold(&self) -> bool {
        self.font_weight >= 600
    }

    /// The line height in px.
    pub fn line_px(&self) -> f32 {
        match self.line_height {
            LineHeight::Normal => self.font_size * 1.2,
            LineHeight::Number(n) => self.font_size * n,
            LineHeight::Px(p) => p,
        }
    }

    pub fn is_positioned_out(&self) -> bool {
        matches!(self.position, Position::Absolute | Position::Fixed)
    }
}

// ── The theme (what docu's own sheet says) ────────────────────────────────────────────────────

/// The document's theme: color names → hex, the heading and body fonts.
#[derive(Clone, Debug, Default)]
pub struct Theme {
    pub colors: Vec<(String, String)>,
    pub major: String,
    pub minor: String,
    /// Their East Asian (Korean) fonts.
    pub major_ea: String,
    pub minor_ea: String,
    /// Default text: size in pt, color (a theme name or #hex).
    pub size_pt: f32,
    pub text_color: String,
}

impl Theme {
    pub fn color(&self, name: &str) -> Option<&str> {
        self.colors.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
    /// The sheet docu puts under the page's: theme variables, body text as the document's.
    pub fn sheet(&self, root_font_pt: f32) -> String {
        let mut s = String::from(":root {");
        for (k, v) in &self.colors {
            s.push_str(&format!(" --{k}: #{v};"));
        }
        if !self.major.is_empty() {
            s.push_str(&format!(" --font-major: {};", quote_family(&self.major)));
        }
        if !self.minor.is_empty() {
            s.push_str(&format!(" --font-minor: {};", quote_family(&self.minor)));
        }
        s.push_str(" }\n");
        let color = if self.text_color.is_empty() {
            String::new()
        } else if self.text_color.starts_with('#') {
            format!(" color: {};", self.text_color)
        } else {
            format!(" color: var(--{});", self.text_color)
        };
        let font = if self.minor.is_empty() { String::new() } else { " font-family: var(--font-minor);".to_string() };
        s.push_str(&format!("html {{ font-size: {}pt;{color}{font} }}\nhtml, body {{ margin: 0; padding: 0 }}\n", crate::render::look::num(root_font_pt as f64)));
        s
    }
}

pub fn quote_family(f: &str) -> String {
    if f.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') && !f.is_empty() && !f.starts_with(|c: char| c.is_ascii_digit()) {
        f.to_string()
    } else {
        format!("'{}'", f.replace('\'', "\\'"))
    }
}

/// The browser's style sheet for HTML (after WebKit's html.css), what docu lays out.
pub const UA: &str = r#"
html, address, blockquote, body, dd, div, dl, dt, fieldset, form, frame, frameset, h1, h2, h3, h4, h5, h6, noframes, ol, p, ul, center, dir, hr, menu, pre, article, aside, footer, header, hgroup, main, nav, section, figure, figcaption, details, summary, search, legend { display: block }
head, link, meta, script, style, title, template, noscript, datalist, param, base, area { display: none }
[hidden] { display: none }
body { margin: 8px }
p { margin-top: 1em; margin-bottom: 1em }
blockquote { margin: 1em 40px }
figure { margin: 1em 40px }
center { text-align: center }
hr { margin: 0.5em auto; border-style: inset; border-width: 1px; color: gray; border-color: #808080; overflow: hidden }
h1, h2, h3, h4, h5, h6 { font-weight: bold }
h1 { font-size: 2em; margin-top: 0.67em; margin-bottom: 0.67em }
h2 { font-size: 1.5em; margin-top: 0.83em; margin-bottom: 0.83em }
h3 { font-size: 1.17em; margin-top: 1em; margin-bottom: 1em }
h4 { margin-top: 1.33em; margin-bottom: 1.33em }
h5 { font-size: 0.83em; margin-top: 1.67em; margin-bottom: 1.67em }
h6 { font-size: 0.67em; margin-top: 2.33em; margin-bottom: 2.33em }
table { display: table; border-collapse: separate; border-spacing: 2px; box-sizing: border-box; text-indent: 0 }
thead { display: table-header-group; vertical-align: middle }
tbody { display: table-row-group; vertical-align: middle }
tfoot { display: table-footer-group; vertical-align: middle }
tr { display: table-row; vertical-align: inherit }
td, th { display: table-cell; vertical-align: inherit; padding: 1px }
th { font-weight: bold; text-align: center }
caption { display: table-caption; text-align: center }
col { display: table-column }
colgroup { display: table-column-group }
ul, menu, dir { display: block; list-style-type: disc; margin-top: 1em; margin-bottom: 1em; padding-left: 40px }
ol { display: block; list-style-type: decimal; margin-top: 1em; margin-bottom: 1em; padding-left: 40px }
li { display: list-item }
ul ul, ol ul, ul ol, ol ol, ul menu, ol menu, menu ul, menu ol, ul dl, ol dl, dl ul, dl ol, dl dl { margin-top: 0; margin-bottom: 0 }
ol ul, ul ul, menu ul { list-style-type: circle }
ol ol ul, ol ul ul, ul ol ul, ul ul ul { list-style-type: square }
dd { display: block; margin-left: 40px }
dl { display: block; margin-top: 1em; margin-bottom: 1em }
dt { display: block }
pre, xmp, plaintext, listing, code, kbd, samp, tt { font-family: monospace }
pre { white-space: pre; margin-top: 1em; margin-bottom: 1em }
pre, code, kbd, samp, tt { font-size: 0.8125em }
pre code { font-size: 1em }
u, ins { text-decoration: underline }
strong, b { font-weight: bolder }
i, cite, em, var, address, dfn { font-style: italic }
mark { background-color: yellow; color: black }
big { font-size: larger }
small { font-size: smaller }
s, strike, del { text-decoration: line-through }
sub { vertical-align: sub; font-size: smaller }
sup { vertical-align: super; font-size: smaller }
a:link, a:any-link { color: #0000EE; text-decoration: underline }
img, svg, video, canvas, iframe, object, embed { display: inline-block }
input, button, select, textarea { display: inline-block }
q::before { content: "\201C" }
q::after { content: "\201D" }
abbr[title] { text-decoration: underline dotted }
nobr { white-space: nowrap }
"#;

// ── The cascade ──────────────────────────────────────────────────────────────────────────────

/// The computed styles of a page: per element, and for `::before`/`::after`.
pub struct Styles {
    pub of: Vec<Option<Style>>,
    /// The properties the page itself set on each element (its sheets and style attribute).
    pub author: Vec<Vec<String>>,
    pub before: HashMap<usize, Style>,
    pub after: HashMap<usize, Style>,
    pub warnings: Vec<String>,
}

struct Ctx<'a> {
    theme: &'a Theme,
    font_size: f32,
    parent_font_size: f32,
    root_font_size: f32,
    vw: f32,
    vh: f32,
}

#[derive(Clone)]
struct Matched<'a> {
    key: (u8, (u32, u32, u32), usize),
    author: bool,
    decl: &'a Decl,
}

/// Style every element of `dom` with `sheets` (in cascade order: browser, docu, page).
pub fn compute(dom: &Dom, ua: &Sheet, docu: &Sheet, page: &[Sheet], theme: &Theme, media: Media) -> Styles {
    let mut st = Styles { of: vec![None; dom.nodes.len()], author: vec![Vec::new(); dom.nodes.len()], before: HashMap::new(), after: HashMap::new(), warnings: Vec::new() };
    let mut customs: Vec<HashMap<String, Vec<Tok>>> = vec![HashMap::new(); dom.nodes.len()];
    let mut root_font = 16.0;
    // Inline style declarations, parsed once.
    let inline: Vec<Vec<Decl>> = (0..dom.nodes.len()).map(|i| dom.attr(i, "style").map(css::parse_inline).unwrap_or_default()).collect();
    // Document order: parents before children.
    let mut order = Vec::new();
    let mut stack = vec![0usize];
    while let Some(i) = stack.pop() {
        order.push(i);
        for &c in dom.nodes[i].children.iter().rev() {
            stack.push(c);
        }
    }
    for &i in &order {
        if !dom.is_element(i) {
            continue;
        }
        let parent = dom.nodes[i].parent.filter(|&p| dom.is_element(p));
        let pstyle = parent.and_then(|p| st.of[p].clone());
        let pcustom = parent.map(|p| customs[p].clone()).unwrap_or_default();
        for pe in [None, Some("before"), Some("after")] {
            let mut matched: Vec<Matched> = Vec::new();
            let mut n = 0usize;
            for (origin, sheets) in [(0u8, std::slice::from_ref(ua)), (1u8, std::slice::from_ref(docu)), (2u8, page)] {
                for sheet in sheets {
                    for rule in &sheet.rules {
                        let mut best: Option<(u32, u32, u32)> = None;
                        for sel in &rule.selectors {
                            if sel.pseudo_element.as_deref() != pe {
                                continue;
                            }
                            if css::matches(sel, dom, i) {
                                best = Some(best.map(|b| b.max(sel.spec)).unwrap_or(sel.spec));
                            }
                        }
                        if let Some(spec) = best {
                            for d in &rule.decls {
                                n += 1;
                                let level = if d.important { 5 - origin } else { origin };
                                matched.push(Matched { key: (level, spec, n), author: origin == 2, decl: d });
                            }
                        }
                    }
                }
            }
            if pe.is_none() {
                for d in &inline[i] {
                    n += 1;
                    let level = if d.important { 4 } else { 2 };
                    matched.push(Matched { key: (level, (1000, 0, 0), n), author: true, decl: d });
                }
            } else if matched.is_empty() {
                continue;
            }
            matched.sort_by(|a, b| a.key.cmp(&b.key));
            // Custom properties.
            let base_custom = if pe.is_none() { pcustom.clone() } else { customs[i].clone() };
            let mut custom = base_custom;
            for m in &matched {
                if m.decl.name.starts_with("--") {
                    custom.insert(m.decl.name.clone(), m.decl.value.clone());
                }
            }
            let parent_style = if pe.is_none() { pstyle.clone() } else { st.of[i].clone() };
            let inherit_from = parent_style.clone().unwrap_or_else(|| {
                let mut s = Style::initial();
                s.font_size = 16.0;
                s
            });
            let mut s = if parent_style.is_some() { Style::inheriting(&inherit_from) } else { Style::initial() };
            let mut ctx = Ctx { theme, font_size: inherit_from.font_size, parent_font_size: inherit_from.font_size, root_font_size: root_font, vw: media.width as f32, vh: media.height as f32 };
            // Substitute var() and split by pass: font first (em), then everything.
            let mut decls: Vec<(String, Vec<Tok>)> = Vec::new();
            for m in &matched {
                if m.decl.name.starts_with("--") {
                    continue;
                }
                let v = substitute(&m.decl.value, &custom, theme, 0);
                decls.push((m.decl.name.clone(), v));
            }
            for (name, v) in &decls {
                if name == "font-size" || name == "font" {
                    apply(&mut s, name, v, &inherit_from, &mut ctx, &mut st.warnings);
                }
            }
            ctx.font_size = s.font_size;
            if parent.is_none() && pe.is_none() {
                root_font = s.font_size;
                ctx.root_font_size = root_font;
            }
            for (name, v) in &decls {
                if name != "font-size" {
                    apply(&mut s, name, v, &inherit_from, &mut ctx, &mut st.warnings);
                }
            }
            resolve_current(&mut s);
            // Flex and grid items, floats and absolutely positioned boxes are block-level.
            let blockify = s.float != "none" || s.is_positioned_out() || parent_style.as_ref().map(|p| matches!(p.display, Display::Flex | Display::InlineFlex | Display::Grid | Display::InlineGrid)).unwrap_or(false) && pe.is_none();
            if blockify {
                s.display = s.display.blockify();
            }
            match pe {
                None => {
                    st.author[i] = matched.iter().filter(|m| m.author && !m.decl.name.starts_with("--")).map(|m| m.decl.name.clone()).collect();
                    st.of[i] = Some(s);
                    customs[i] = custom;
                }
                Some("before") => {
                    if s.content.is_some() {
                        st.before.insert(i, s);
                    }
                }
                _ => {
                    if s.content.is_some() {
                        st.after.insert(i, s);
                    }
                }
            }
        }
    }
    let _ = Kind::Document;
    st
}

/// var(--x, fallback) substituted; theme colors stay theme colors.
fn substitute(v: &[Tok], custom: &HashMap<String, Vec<Tok>>, theme: &Theme, depth: usize) -> Vec<Tok> {
    if depth > 20 || !v.iter().any(|t| matches!(t, Tok::Function(f) if f == "var")) {
        return v.to_vec();
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i < v.len() {
        if let Tok::Function(f) = &v[i] {
            if f == "var" {
                // Find the matching paren.
                let mut j = i + 1;
                let mut depth_p = 0;
                while j < v.len() {
                    match &v[j] {
                        Tok::LParen | Tok::Function(_) => depth_p += 1,
                        Tok::RParen => {
                            if depth_p == 0 {
                                break;
                            }
                            depth_p -= 1;
                        }
                        _ => {}
                    }
                    j += 1;
                }
                let inner = &v[i + 1..j.min(v.len())];
                let name = inner.iter().find_map(|t| t.ident().filter(|s| s.starts_with("--"))).unwrap_or("").to_string();
                let fallback: Vec<Tok> = match inner.iter().position(|t| *t == Tok::Comma) {
                    Some(c) => inner[c + 1..].iter().skip_while(|t| **t == Tok::Ws).cloned().collect(),
                    None => Vec::new(),
                };
                let key = name.trim_start_matches("--");
                let theme_hex = theme.color(key);
                let value = custom.get(&name).cloned();
                // A theme color variable that still holds the theme's value is the theme color.
                let is_theme = match (&theme_hex, &value) {
                    (Some(h), Some(val)) => {
                        let txt = css::to_text(val).trim().trim_start_matches('#').to_ascii_uppercase();
                        txt == h.to_ascii_uppercase() || txt == key.to_ascii_uppercase()
                    }
                    (Some(_), None) => true,
                    _ => false,
                };
                if is_theme {
                    out.push(Tok::Ident(key.to_string()));
                } else if name == "--font-major" && value.is_none() && !theme.major.is_empty() {
                    out.push(Tok::Str(theme.major.clone()));
                } else if name == "--font-minor" && value.is_none() && !theme.minor.is_empty() {
                    out.push(Tok::Str(theme.minor.clone()));
                } else {
                    match value {
                        Some(val) => out.extend(substitute(&val, custom, theme, depth + 1)),
                        None => out.extend(substitute(&fallback, custom, theme, depth + 1)),
                    }
                }
                i = j + 1;
                continue;
            }
        }
        out.push(v[i].clone());
        i += 1;
    }
    out
}

fn resolve_current(s: &mut Style) {
    let c = s.color.clone();
    for b in s.border.iter_mut() {
        if b.color.as_ref().map(|x| x.current).unwrap_or(true) {
            b.color = Some(c.clone());
        }
    }
    if s.background_color.current {
        s.background_color = c.clone();
    }
    for sh in s.box_shadow.iter_mut().chain(s.text_shadow.iter_mut()) {
        if sh.color.current {
            sh.color = c.clone();
        }
    }
    if s.text_decoration_color.as_ref().map(|x| x.current).unwrap_or(false) {
        s.text_decoration_color = Some(c);
    }
}

// ── Values from tokens ───────────────────────────────────────────────────────────────────────

/// Tokens split at top-level whitespace (function arguments kept together).
fn words(v: &[Tok]) -> Vec<Vec<Tok>> {
    let mut out: Vec<Vec<Tok>> = Vec::new();
    let mut cur = Vec::new();
    let mut depth = 0;
    for t in v {
        match t {
            Tok::Function(_) | Tok::LParen => depth += 1,
            Tok::RParen => depth -= 1,
            _ => {}
        }
        if depth == 0 && (*t == Tok::Ws) {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            continue;
        }
        if depth == 0 && *t == Tok::Delim('/') {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            out.push(vec![Tok::Delim('/')]);
            continue;
        }
        cur.push(t.clone());
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Tokens split at top-level commas.
fn commas(v: &[Tok]) -> Vec<Vec<Tok>> {
    let mut out: Vec<Vec<Tok>> = vec![Vec::new()];
    let mut depth = 0;
    for t in v {
        match t {
            Tok::Function(_) | Tok::LParen => depth += 1,
            Tok::RParen => depth -= 1,
            _ => {}
        }
        if depth == 0 && *t == Tok::Comma {
            out.push(Vec::new());
            continue;
        }
        out.last_mut().unwrap().push(t.clone());
    }
    out.into_iter()
        .map(|mut w| {
            while w.first() == Some(&Tok::Ws) {
                w.remove(0);
            }
            while w.last() == Some(&Tok::Ws) {
                w.pop();
            }
            w
        })
        .collect()
}

/// The arguments of a function token at v[0]: the tokens up to its `)`.
fn func_args(v: &[Tok]) -> &[Tok] {
    let mut depth = 0;
    for (j, t) in v.iter().enumerate().skip(1) {
        match t {
            Tok::Function(_) | Tok::LParen => depth += 1,
            Tok::RParen => {
                if depth == 0 {
                    return &v[1..j];
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    &v[1..]
}

fn unit_px(v: f32, unit: &str, c: &Ctx, for_font: bool) -> Option<f32> {
    let em = if for_font { c.parent_font_size } else { c.font_size };
    Some(match unit {
        "px" => v,
        "pt" => v * 96.0 / 72.0,
        "pc" => v * 16.0,
        "in" => v * 96.0,
        "cm" => v * 96.0 / 2.54,
        "mm" => v * 96.0 / 25.4,
        "q" => v * 96.0 / 101.6,
        "em" => v * em,
        "rem" => v * c.root_font_size,
        "ex" | "ch" | "cap" => v * em * 0.5,
        "ic" => v * em,
        "lh" => v * em * 1.2,
        "rlh" => v * c.root_font_size * 1.2,
        "vw" | "svw" | "lvw" | "dvw" | "vi" => v * c.vw / 100.0,
        "vh" | "svh" | "lvh" | "dvh" | "vb" => v * c.vh / 100.0,
        "vmin" => v * c.vw.min(c.vh) / 100.0,
        "vmax" => v * c.vw.max(c.vh) / 100.0,
        _ => return None,
    })
}

/// A length, percentage or calc() (one word).
fn length(w: &[Tok], c: &Ctx, for_font: bool) -> Option<Len> {
    match w {
        [Tok::Dim(v, u)] => unit_px(*v as f32, u, c, for_font).map(Len::Px),
        [Tok::Num(v)] if *v == 0.0 => Some(Len::Px(0.0)),
        [Tok::Pct(p)] => Some(if for_font { Len::Px(c.parent_font_size * *p as f32 / 100.0) } else { Len::Pct(*p as f32) }),
        [Tok::Ident(k)] => match k.to_ascii_lowercase().as_str() {
            "auto" => Some(Len::Auto),
            "none" => Some(Len::None),
            "min-content" | "max-content" | "fit-content" | "-webkit-fit-content" | "stretch" | "-webkit-fill-available" => Some(Len::Content),
            _ => None,
        },
        [Tok::Function(f), ..] if matches!(f.as_str(), "calc" | "min" | "max" | "clamp" | "-webkit-calc") => {
            let e = calc_fn(w, c, for_font)?;
            if e.has_pct() {
                Some(Len::Calc(std::rc::Rc::new(e)))
            } else {
                Some(Len::Px(e.eval(0.0)))
            }
        }
        [Tok::Function(f), ..] if f == "fit-content" => Some(Len::Content),
        _ => None,
    }
}

fn calc_fn(w: &[Tok], c: &Ctx, for_font: bool) -> Option<Calc> {
    let Tok::Function(f) = &w[0] else { return None };
    let args = func_args(w);
    match f.as_str() {
        "calc" | "-webkit-calc" => calc_sum(args, c, for_font),
        "min" | "max" => {
            let v: Option<Vec<Calc>> = commas(args).iter().map(|a| calc_sum(a, c, for_font)).collect();
            let v = v?;
            Some(if f == "min" { Calc::Min(v) } else { Calc::Max(v) })
        }
        "clamp" => {
            let v: Option<Vec<Calc>> = commas(args).iter().map(|a| calc_sum(a, c, for_font)).collect();
            let mut v = v?;
            if v.len() != 3 {
                return None;
            }
            let hi = v.pop()?;
            let mid = v.pop()?;
            let lo = v.pop()?;
            Some(Calc::Clamp(Box::new(lo), Box::new(mid), Box::new(hi)))
        }
        _ => None,
    }
}

/// `a + b - c`, `a * 2`, nested parentheses and functions.
fn calc_sum(t: &[Tok], c: &Ctx, ff: bool) -> Option<Calc> {
    let t: Vec<Tok> = t.to_vec();
    let mut p = 0;
    let r = calc_add(&t, &mut p, c, ff)?;
    Some(r)
}

fn cskip(t: &[Tok], p: &mut usize) {
    while *p < t.len() && t[*p] == Tok::Ws {
        *p += 1;
    }
}

fn calc_add(t: &[Tok], p: &mut usize, c: &Ctx, ff: bool) -> Option<Calc> {
    let mut left = calc_mul(t, p, c, ff)?;
    loop {
        cskip(t, p);
        match t.get(*p) {
            Some(Tok::Delim('+')) => {
                *p += 1;
                let r = calc_mul(t, p, c, ff)?;
                left = Calc::Add(Box::new(left), Box::new(r));
            }
            Some(Tok::Delim('-')) => {
                *p += 1;
                let r = calc_mul(t, p, c, ff)?;
                left = Calc::Sub(Box::new(left), Box::new(r));
            }
            // `100% -20px` tokenizes the sign into the number: a subtraction all the same.
            Some(Tok::Dim(v, _)) | Some(Tok::Num(v)) | Some(Tok::Pct(v)) if *v < 0.0 && *p > 0 && t[*p - 1] == Tok::Ws => {
                let r = calc_mul(t, p, c, ff)?;
                left = Calc::Add(Box::new(left), Box::new(r));
            }
            _ => return Some(left),
        }
    }
}

fn calc_mul(t: &[Tok], p: &mut usize, c: &Ctx, ff: bool) -> Option<Calc> {
    let mut left = calc_atom(t, p, c, ff)?;
    loop {
        cskip(t, p);
        match t.get(*p) {
            Some(Tok::Delim('*')) => {
                *p += 1;
                let r = calc_atom(t, p, c, ff)?;
                left = Calc::Mul(Box::new(left), Box::new(r));
            }
            Some(Tok::Delim('/')) => {
                *p += 1;
                let r = calc_atom(t, p, c, ff)?;
                left = Calc::Div(Box::new(left), Box::new(r));
            }
            _ => return Some(left),
        }
    }
}

fn calc_atom(t: &[Tok], p: &mut usize, c: &Ctx, ff: bool) -> Option<Calc> {
    cskip(t, p);
    let tok = t.get(*p)?.clone();
    *p += 1;
    match tok {
        Tok::Num(v) => Some(Calc::Num(v as f32)),
        Tok::Dim(v, u) => unit_px(v as f32, &u, c, ff).map(Calc::Px),
        Tok::Pct(v) => Some(if ff { Calc::Px(c.parent_font_size * v as f32 / 100.0) } else { Calc::Pct(v as f32) }),
        Tok::LParen => {
            let r = calc_add(t, p, c, ff)?;
            cskip(t, p);
            if t.get(*p) == Some(&Tok::RParen) {
                *p += 1;
            }
            Some(r)
        }
        Tok::Function(_) => {
            // Find its end, evaluate it as a nested function.
            let start = *p - 1;
            let mut depth = 0;
            let mut j = *p;
            while j < t.len() {
                match t[j] {
                    Tok::LParen | Tok::Function(_) => depth += 1,
                    Tok::RParen => {
                        if depth == 0 {
                            break;
                        }
                        depth -= 1;
                    }
                    _ => {}
                }
                j += 1;
            }
            *p = j + 1;
            calc_fn(&t[start..=j.min(t.len() - 1)], c, ff)
        }
        Tok::Ident(k) if k == "infinity" => Some(Calc::Num(1e9)),
        _ => None,
    }
}

fn number(w: &[Tok]) -> Option<f32> {
    match w {
        [Tok::Num(v)] => Some(*v as f32),
        _ => None,
    }
}

fn ident(w: &[Tok]) -> Option<String> {
    match w {
        [Tok::Ident(s)] => Some(s.to_ascii_lowercase()),
        _ => None,
    }
}

fn angle(w: &[Tok]) -> Option<f32> {
    match w {
        [Tok::Dim(v, u)] => Some(match u.as_str() {
            "deg" => *v as f32,
            "rad" => (*v as f32).to_degrees(),
            "grad" => *v as f32 * 0.9,
            "turn" => *v as f32 * 360.0,
            _ => return None,
        }),
        [Tok::Num(v)] if *v == 0.0 => Some(0.0),
        _ => None,
    }
}

/// The CSS named colors (all 148), hex.
fn css_named(name: &str) -> Option<u32> {
    Some(match name {
        "aliceblue" => 0xF0F8FF,
        "antiquewhite" => 0xFAEBD7,
        "aqua" | "cyan" => 0x00FFFF,
        "aquamarine" => 0x7FFFD4,
        "azure" => 0xF0FFFF,
        "beige" => 0xF5F5DC,
        "bisque" => 0xFFE4C4,
        "black" => 0x000000,
        "blanchedalmond" => 0xFFEBCD,
        "blue" => 0x0000FF,
        "blueviolet" => 0x8A2BE2,
        "brown" => 0xA52A2A,
        "burlywood" => 0xDEB887,
        "cadetblue" => 0x5F9EA0,
        "chartreuse" => 0x7FFF00,
        "chocolate" => 0xD2691E,
        "coral" => 0xFF7F50,
        "cornflowerblue" => 0x6495ED,
        "cornsilk" => 0xFFF8DC,
        "crimson" => 0xDC143C,
        "darkblue" => 0x00008B,
        "darkcyan" => 0x008B8B,
        "darkgoldenrod" => 0xB8860B,
        "darkgray" | "darkgrey" => 0xA9A9A9,
        "darkgreen" => 0x006400,
        "darkkhaki" => 0xBDB76B,
        "darkmagenta" => 0x8B008B,
        "darkolivegreen" => 0x556B2F,
        "darkorange" => 0xFF8C00,
        "darkorchid" => 0x9932CC,
        "darkred" => 0x8B0000,
        "darksalmon" => 0xE9967A,
        "darkseagreen" => 0x8FBC8F,
        "darkslateblue" => 0x483D8B,
        "darkslategray" | "darkslategrey" => 0x2F4F4F,
        "darkturquoise" => 0x00CED1,
        "darkviolet" => 0x9400D3,
        "deeppink" => 0xFF1493,
        "deepskyblue" => 0x00BFFF,
        "dimgray" | "dimgrey" => 0x696969,
        "dodgerblue" => 0x1E90FF,
        "firebrick" => 0xB22222,
        "floralwhite" => 0xFFFAF0,
        "forestgreen" => 0x228B22,
        "fuchsia" | "magenta" => 0xFF00FF,
        "gainsboro" => 0xDCDCDC,
        "ghostwhite" => 0xF8F8FF,
        "gold" => 0xFFD700,
        "goldenrod" => 0xDAA520,
        "gray" | "grey" => 0x808080,
        "green" => 0x008000,
        "greenyellow" => 0xADFF2F,
        "honeydew" => 0xF0FFF0,
        "hotpink" => 0xFF69B4,
        "indianred" => 0xCD5C5C,
        "indigo" => 0x4B0082,
        "ivory" => 0xFFFFF0,
        "khaki" => 0xF0E68C,
        "lavender" => 0xE6E6FA,
        "lavenderblush" => 0xFFF0F5,
        "lawngreen" => 0x7CFC00,
        "lemonchiffon" => 0xFFFACD,
        "lightblue" => 0xADD8E6,
        "lightcoral" => 0xF08080,
        "lightcyan" => 0xE0FFFF,
        "lightgoldenrodyellow" => 0xFAFAD2,
        "lightgray" | "lightgrey" => 0xD3D3D3,
        "lightgreen" => 0x90EE90,
        "lightpink" => 0xFFB6C1,
        "lightsalmon" => 0xFFA07A,
        "lightseagreen" => 0x20B2AA,
        "lightskyblue" => 0x87CEFA,
        "lightslategray" | "lightslategrey" => 0x778899,
        "lightsteelblue" => 0xB0C4DE,
        "lightyellow" => 0xFFFFE0,
        "lime" => 0x00FF00,
        "limegreen" => 0x32CD32,
        "linen" => 0xFAF0E6,
        "maroon" => 0x800000,
        "mediumaquamarine" => 0x66CDAA,
        "mediumblue" => 0x0000CD,
        "mediumorchid" => 0xBA55D3,
        "mediumpurple" => 0x9370DB,
        "mediumseagreen" => 0x3CB371,
        "mediumslateblue" => 0x7B68EE,
        "mediumspringgreen" => 0x00FA9A,
        "mediumturquoise" => 0x48D1CC,
        "mediumvioletred" => 0xC71585,
        "midnightblue" => 0x191970,
        "mintcream" => 0xF5FFFA,
        "mistyrose" => 0xFFE4E1,
        "moccasin" => 0xFFE4B5,
        "navajowhite" => 0xFFDEAD,
        "navy" => 0x000080,
        "oldlace" => 0xFDF5E6,
        "olive" => 0x808000,
        "olivedrab" => 0x6B8E23,
        "orange" => 0xFFA500,
        "orangered" => 0xFF4500,
        "orchid" => 0xDA70D6,
        "palegoldenrod" => 0xEEE8AA,
        "palegreen" => 0x98FB98,
        "paleturquoise" => 0xAFEEEE,
        "palevioletred" => 0xDB7093,
        "papayawhip" => 0xFFEFD5,
        "peachpuff" => 0xFFDAB9,
        "peru" => 0xCD853F,
        "pink" => 0xFFC0CB,
        "plum" => 0xDDA0DD,
        "powderblue" => 0xB0E0E6,
        "purple" => 0x800080,
        "rebeccapurple" => 0x663399,
        "red" => 0xFF0000,
        "rosybrown" => 0xBC8F8F,
        "royalblue" => 0x4169E1,
        "saddlebrown" => 0x8B4513,
        "salmon" => 0xFA8072,
        "sandybrown" => 0xF4A460,
        "seagreen" => 0x2E8B57,
        "seashell" => 0xFFF5EE,
        "sienna" => 0xA0522D,
        "silver" => 0xC0C0C0,
        "skyblue" => 0x87CEEB,
        "slateblue" => 0x6A5ACD,
        "slategray" | "slategrey" => 0x708090,
        "snow" => 0xFFFAFA,
        "springgreen" => 0x00FF7F,
        "steelblue" => 0x4682B4,
        "tan" => 0xD2B48C,
        "teal" => 0x008080,
        "thistle" => 0xD8BFD8,
        "tomato" => 0xFF6347,
        "turquoise" => 0x40E0D0,
        "violet" => 0xEE82EE,
        "wheat" => 0xF5DEB3,
        "white" => 0xFFFFFF,
        "whitesmoke" => 0xF5F5F5,
        "yellow" => 0xFFFF00,
        "yellowgreen" => 0x9ACD32,
        // System colors, as a light page shows them.
        "canvas" | "field" | "buttonface" => 0xFFFFFF,
        "canvastext" | "fieldtext" | "buttontext" => 0x000000,
        "linktext" => 0x0000EE,
        "graytext" => 0x808080,
        "highlight" => 0x3390FF,
        _ => return None,
    })
}

fn hex_color(h: &str) -> Option<Color> {
    let d: Vec<u8> = h.chars().map(|c| c.to_digit(16).map(|v| v as u8)).collect::<Option<Vec<u8>>>()?;
    let (r, g, b, a) = match d.len() {
        3 => (d[0] * 17, d[1] * 17, d[2] * 17, 255),
        4 => (d[0] * 17, d[1] * 17, d[2] * 17, d[3] * 17),
        6 => (d[0] * 16 + d[1], d[2] * 16 + d[3], d[4] * 16 + d[5], 255),
        8 => (d[0] * 16 + d[1], d[2] * 16 + d[3], d[4] * 16 + d[5], d[6] * 16 + d[7]),
        _ => return None,
    };
    Some(Color { a: a as f32 / 255.0, ..Color::rgb(r, g, b) })
}

pub fn color(w: &[Tok], theme: &Theme) -> Option<Color> {
    match w {
        [Tok::Hash(h)] => hex_color(h),
        [Tok::Ident(n)] => {
            let n = n.to_ascii_lowercase();
            match n.as_str() {
                "transparent" => return Some(Color::TRANSPARENT),
                "currentcolor" => return Some(Color::current_color()),
                _ => {}
            }
            if let Some(v) = css_named(&n) {
                return Some(Color::rgb((v >> 16) as u8, (v >> 8) as u8, v as u8));
            }
            let canon = crate::props::scheme_color(&n)?;
            let hex = theme.color(canon).map(|s| s.to_string()).or_else(|| theme.color(&n).map(|s| s.to_string()))?;
            let mut c = hex_color(&hex)?;
            c.scheme = Some(canon.to_string());
            Some(c)
        }
        [Tok::Function(f), ..] => {
            let args = func_args(w);
            match f.as_str() {
                "rgb" | "rgba" => {
                    let parts = color_args(args);
                    if parts.len() < 3 {
                        return None;
                    }
                    let ch = |t: &Tok| -> Option<u8> {
                        match t {
                            Tok::Num(v) => Some(v.round().clamp(0.0, 255.0) as u8),
                            Tok::Pct(v) => Some((v * 2.55).round().clamp(0.0, 255.0) as u8),
                            Tok::Ident(n) if n == "none" => Some(0),
                            _ => None,
                        }
                    };
                    let a = parts.get(3).map(alpha).unwrap_or(Some(1.0))?;
                    Some(Color { a, ..Color::rgb(ch(&parts[0])?, ch(&parts[1])?, ch(&parts[2])?) })
                }
                "hsl" | "hsla" => {
                    let parts = color_args(args);
                    if parts.len() < 3 {
                        return None;
                    }
                    let h = match &parts[0] {
                        Tok::Num(v) => *v as f32,
                        t => angle(std::slice::from_ref(t))?,
                    };
                    let pc = |t: &Tok| match t {
                        Tok::Pct(v) | Tok::Num(v) => Some(*v as f32 / 100.0),
                        _ => None,
                    };
                    let (s, l) = (pc(&parts[1])?, pc(&parts[2])?);
                    let a = parts.get(3).map(alpha).unwrap_or(Some(1.0))?;
                    let (r, g, b) = hsl(h, s, l);
                    Some(Color { a, ..Color::rgb(r, g, b) })
                }
                "color-mix" => color_mix(args, theme),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Function arguments as values: commas, spaces and `/` dropped.
fn color_args(args: &[Tok]) -> Vec<Tok> {
    args.iter().filter(|t| !matches!(t, Tok::Ws | Tok::Comma | Tok::Delim('/'))).cloned().collect()
}

fn alpha(t: &Tok) -> Option<f32> {
    match t {
        Tok::Num(v) => Some((*v as f32).clamp(0.0, 1.0)),
        Tok::Pct(v) => Some((*v as f32 / 100.0).clamp(0.0, 1.0)),
        _ => None,
    }
}

fn hsl(h: f32, s: f32, l: f32) -> (u8, u8, u8) {
    let h = ((h % 360.0) + 360.0) % 360.0 / 360.0;
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let f = |t: f32| {
        let t = if t < 0.0 {
            t + 1.0
        } else if t > 1.0 {
            t - 1.0
        } else {
            t
        };
        let v = if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        };
        (v * 255.0).round().clamp(0.0, 255.0) as u8
    };
    (f(h + 1.0 / 3.0), f(h), f(h - 1.0 / 3.0))
}

/// color-mix(in srgb, A p%, B q%): mixed; a theme color with white or black stays the theme
/// color, lightened or darkened (as PowerPoint's "Lighter 40%").
fn color_mix(args: &[Tok], theme: &Theme) -> Option<Color> {
    let parts = commas(args);
    if parts.len() < 3 {
        return None;
    }
    let one = |p: &[Tok]| -> Option<(Color, Option<f32>)> {
        let ws = words(p);
        let mut c = None;
        let mut pct = None;
        for w in &ws {
            if let [Tok::Pct(v)] = w.as_slice() {
                pct = Some(*v as f32 / 100.0);
            } else {
                c = color(w, theme);
            }
        }
        Some((c?, pct))
    };
    let (a, pa) = one(&parts[1])?;
    let (b, pb) = one(&parts[2])?;
    let wa = match (pa, pb) {
        (Some(x), _) => x,
        (None, Some(y)) => 1.0 - y,
        _ => 0.5,
    };
    let mix = |x: u8, y: u8| (x as f32 * wa + y as f32 * (1.0 - wa)).round() as u8;
    let mut out = Color { a: a.a * wa + b.a * (1.0 - wa), ..Color::rgb(mix(a.r, b.r), mix(a.g, b.g), mix(a.b, b.b)) };
    let is = |c: &Color, v: u8| c.scheme.is_none() && c.r == v && c.g == v && c.b == v;
    if let Some(s) = &a.scheme {
        if is(&b, 255) {
            out.scheme = Some(s.clone());
            out.mods = vec![("lumMod".into(), (wa * 100000.0).round() as i32), ("lumOff".into(), ((1.0 - wa) * 100000.0).round() as i32)];
        } else if is(&b, 0) {
            out.scheme = Some(s.clone());
            out.mods = vec![("lumMod".into(), (wa * 100000.0).round() as i32)];
        }
    }
    Some(out)
}

fn shadows(v: &[Tok], c: &Ctx) -> Vec<Shadow> {
    let mut out = Vec::new();
    for part in commas(v) {
        let mut lens = Vec::new();
        let mut col = None;
        let mut inset = false;
        for w in words(&part) {
            if w.len() == 1 && w[0].is_ident("inset") {
                inset = true;
            } else if let Some(Len::Px(px)) = length(&w, c, false) {
                lens.push(px);
            } else if let Some(cc) = color(&w, c.theme) {
                col = Some(cc);
            }
        }
        if lens.len() >= 2 {
            out.push(Shadow { x: lens[0], y: lens[1], blur: lens.get(2).copied().unwrap_or(0.0), spread: lens.get(3).copied().unwrap_or(0.0), color: col.unwrap_or_else(Color::current_color), inset });
        }
    }
    out
}

fn gradient_stops(parts: &[Vec<Tok>], theme: &Theme) -> Vec<(Color, Option<f32>)> {
    let mut stops = Vec::new();
    for p in parts {
        let mut col = None;
        let mut pos = Vec::new();
        for w in words(p) {
            if let [Tok::Pct(v)] = w.as_slice() {
                pos.push(*v as f32 / 100.0);
            } else if let Some(cc) = color(&w, theme) {
                col = Some(cc);
            }
        }
        if let Some(cc) = col {
            if pos.is_empty() {
                stops.push((cc, None));
            } else {
                for p in pos {
                    stops.push((cc.clone(), Some(p)));
                }
            }
        }
    }
    stops
}

fn image(w: &[Tok], theme: &Theme) -> Option<Image> {
    match w {
        [Tok::Url(u)] => Some(Image::Url(u.clone())),
        [Tok::Function(f), ..] if f == "url" => {
            let args = func_args(w);
            args.iter().find_map(|t| if let Tok::Str(s) = t { Some(Image::Url(s.clone())) } else { None })
        }
        [Tok::Function(f), ..] if f.ends_with("linear-gradient") => {
            let parts = commas(func_args(w));
            let mut deg = 180.0;
            let mut skip = 0;
            if let Some(first) = parts.first() {
                let ws = words(first);
                if let Some(a) = ws.first().and_then(|x| angle(x)) {
                    deg = a;
                    skip = 1;
                } else if ws.first().map(|x| x.len() == 1 && x[0].is_ident("to")).unwrap_or(false) {
                    let dirs: Vec<String> = ws[1..].iter().filter_map(|x| ident(x)).collect();
                    let has = |d: &str| dirs.iter().any(|x| x == d);
                    deg = match (has("top"), has("bottom"), has("left"), has("right")) {
                        (true, _, false, false) => 0.0,
                        (_, true, false, false) => 180.0,
                        (false, false, true, _) => 270.0,
                        (false, false, _, true) => 90.0,
                        (true, _, true, _) => 315.0,
                        (true, _, _, true) => 45.0,
                        (_, true, true, _) => 225.0,
                        (_, true, _, true) => 135.0,
                        _ => 180.0,
                    };
                    skip = 1;
                }
            }
            let stops = gradient_stops(&parts[skip..], theme);
            if stops.len() < 2 {
                return None;
            }
            Some(Image::Linear(deg, stops))
        }
        [Tok::Function(f), ..] if f.ends_with("radial-gradient") => {
            let parts = commas(func_args(w));
            let skip = usize::from(parts.first().map(|p| words(p).iter().all(|x| color(x, theme).is_none())).unwrap_or(false));
            let stops = gradient_stops(&parts[skip..], theme);
            if stops.len() < 2 {
                return None;
            }
            Some(Image::Radial(stops))
        }
        _ => None,
    }
}

/// 1 to 4 values to top, right, bottom, left.
fn four<T: Clone>(v: Vec<T>) -> Option<[T; 4]> {
    Some(match v.len() {
        1 => [v[0].clone(), v[0].clone(), v[0].clone(), v[0].clone()],
        2 => [v[0].clone(), v[1].clone(), v[0].clone(), v[1].clone()],
        3 => [v[0].clone(), v[1].clone(), v[2].clone(), v[1].clone()],
        4 => [v[0].clone(), v[1].clone(), v[2].clone(), v[3].clone()],
        _ => return None,
    })
}

fn border_width(w: &[Tok], c: &Ctx) -> Option<f32> {
    match ident(w).as_deref() {
        Some("thin") => Some(1.0),
        Some("medium") => Some(3.0),
        Some("thick") => Some(5.0),
        _ => match length(w, c, false)? {
            Len::Px(v) => Some(v),
            _ => None,
        },
    }
}

const BORDER_STYLES: &[&str] = &["none", "hidden", "dotted", "dashed", "solid", "double", "groove", "ridge", "inset", "outset"];

/// `1px solid red` in any order.
fn border_parts(v: &[Tok], c: &Ctx) -> (Option<f32>, Option<String>, Option<Color>) {
    let (mut wd, mut st, mut col) = (None, None, None);
    for w in words(v) {
        if let Some(s) = ident(&w).filter(|s| BORDER_STYLES.contains(&s.as_str())) {
            st = Some(s);
        } else if let Some(x) = border_width(&w, c) {
            wd = Some(x);
        } else if let Some(cc) = color(&w, c.theme) {
            col = Some(cc);
        }
    }
    (wd, st, col)
}

fn track(w: &[Tok], c: &Ctx) -> Option<Track> {
    match w {
        [Tok::Dim(v, u)] if u == "fr" => Some(Track::Fr(*v as f32)),
        [Tok::Ident(k)] => match k.to_ascii_lowercase().as_str() {
            "auto" => Some(Track::Auto),
            "min-content" => Some(Track::MinContent),
            "max-content" => Some(Track::MaxContent),
            _ => None,
        },
        [Tok::Function(f), ..] if f == "minmax" => {
            let a = commas(func_args(w));
            if a.len() != 2 {
                return None;
            }
            Some(Track::MinMax(Box::new(track(&a[0], c)?), Box::new(track(&a[1], c)?)))
        }
        [Tok::Function(f), ..] if f == "fit-content" => Some(Track::FitContent(length(func_args(w), c, false)?)),
        _ => length(w, c, false).map(Track::Len),
    }
}

fn track_list(v: &[Tok], c: &Ctx) -> Option<Vec<TrackItem>> {
    let mut out = Vec::new();
    for w in words(v) {
        if let [Tok::Function(f), ..] = w.as_slice() {
            if f == "repeat" {
                let a = commas(func_args(&w));
                if a.len() < 2 {
                    return None;
                }
                let count = match a[0].as_slice() {
                    [Tok::Num(n)] => *n as i32,
                    [Tok::Ident(k)] if k == "auto-fill" => 0,
                    [Tok::Ident(k)] if k == "auto-fit" => -1,
                    _ => return None,
                };
                // The repeated tracks (named lines dropped).
                let inner: Vec<Tok> = a[1..].join(&Tok::Comma);
                let ts: Option<Vec<Track>> = words(&inner).iter().filter(|x| !matches!(x.first(), Some(Tok::LBracket))).map(|x| track(x, c)).collect();
                out.push(TrackItem::Repeat(count, ts?));
                continue;
            }
        }
        if matches!(w.first(), Some(Tok::LBracket)) {
            continue; // [line-names]
        }
        out.push(TrackItem::One(track(&w, c)?));
    }
    Some(out)
}

fn grid_line(v: &[Tok]) -> GridLine {
    let ws = words(v);
    let mut span = false;
    let mut n: Option<i32> = None;
    let mut name = None;
    for w in &ws {
        match w.as_slice() {
            [Tok::Ident(k)] if k.eq_ignore_ascii_case("span") => span = true,
            [Tok::Ident(k)] if k.eq_ignore_ascii_case("auto") => {}
            [Tok::Ident(k)] => name = Some(k.clone()),
            [Tok::Num(x)] => n = Some(*x as i32),
            _ => {}
        }
    }
    if span {
        return GridLine::Span(n.unwrap_or(1).max(1) as u16);
    }
    if let Some(x) = n {
        return GridLine::Line(x as i16);
    }
    if let Some(nm) = name {
        return GridLine::Named(nm);
    }
    GridLine::Auto
}

fn font_family(v: &[Tok]) -> Vec<String> {
    commas(v)
        .iter()
        .filter_map(|p| {
            let s: String = p
                .iter()
                .filter_map(|t| match t {
                    Tok::Str(s) => Some(s.clone()),
                    Tok::Ident(s) => Some(s.clone()),
                    Tok::Ws => Some(" ".into()),
                    _ => None,
                })
                .collect();
            let s = s.trim().to_string();
            (!s.is_empty()).then_some(s)
        })
        .collect()
}

fn font_size(w: &[Tok], c: &Ctx) -> Option<f32> {
    let named = |k: &str| -> Option<f32> {
        Some(match k {
            "xx-small" => 9.0,
            "x-small" => 10.0,
            "small" => 13.0,
            "medium" => 16.0,
            "large" => 18.0,
            "x-large" => 24.0,
            "xx-large" => 32.0,
            "xxx-large" => 48.0,
            "smaller" => c.parent_font_size / 1.2,
            "larger" => c.parent_font_size * 1.2,
            _ => return None,
        })
    };
    if let Some(k) = ident(w) {
        return named(&k);
    }
    match length(w, c, true)? {
        Len::Px(v) => Some(v),
        Len::Calc(e) => Some(e.eval(c.parent_font_size)),
        _ => None,
    }
}

fn font_weight(w: &[Tok], parent: u16) -> Option<u16> {
    match w {
        [Tok::Num(v)] => Some((*v as u16).clamp(1, 1000)),
        [Tok::Ident(k)] => Some(match k.to_ascii_lowercase().as_str() {
            "normal" => 400,
            "bold" => 700,
            "bolder" => {
                if parent < 350 {
                    400
                } else if parent < 550 {
                    700
                } else {
                    900
                }
            }
            "lighter" => {
                if parent < 550 {
                    100
                } else if parent < 750 {
                    400
                } else {
                    700
                }
            }
            _ => return None,
        }),
        _ => None,
    }
}

fn set_edges(dst: &mut [Len; 4], v: &[Tok], c: &Ctx) -> bool {
    let ls: Option<Vec<Len>> = words(v).iter().map(|w| length(w, c, false)).collect();
    match ls.and_then(four) {
        Some(x) => {
            *dst = x;
            true
        }
        None => false,
    }
}

/// One declaration onto a style (shorthands set each part).
fn apply(s: &mut Style, name: &str, v: &[Tok], parent: &Style, c: &mut Ctx, warn: &mut Vec<String>) {
    if v.is_empty() {
        return;
    }
    // CSS-wide keywords.
    if let Some(k) = ident(v) {
        if matches!(k.as_str(), "inherit" | "initial" | "unset" | "revert" | "revert-layer") {
            let from = if k == "inherit" || (k == "unset" && is_inherited(name)) { parent.clone() } else { Style::initial() };
            copy_prop(s, name, &from);
            return;
        }
    }
    let ws = words(v);
    let w0 = ws.first().cloned().unwrap_or_default();
    let ok = match name {
        "display" => {
            let ks: Vec<String> = ws.iter().filter_map(|w| ident(w)).collect();
            let has = |x: &str| ks.iter().any(|k| k == x);
            s.display = if has("none") {
                Display::None
            } else if has("contents") {
                Display::Contents
            } else if has("flex") || has("-webkit-flex") || has("-webkit-box") {
                if has("inline") {
                    Display::InlineFlex
                } else {
                    Display::Flex
                }
            } else if has("inline-flex") || has("-webkit-inline-flex") {
                Display::InlineFlex
            } else if has("grid") {
                if has("inline") {
                    Display::InlineGrid
                } else {
                    Display::Grid
                }
            } else if has("inline-grid") {
                Display::InlineGrid
            } else if has("list-item") {
                Display::ListItem
            } else if has("inline-block") || has("flow-root") && has("inline") {
                Display::InlineBlock
            } else if has("table") {
                Display::Table
            } else if has("inline-table") {
                Display::InlineTable
            } else if has("table-row-group") {
                Display::TableRowGroup
            } else if has("table-header-group") {
                Display::TableHeaderGroup
            } else if has("table-footer-group") {
                Display::TableFooterGroup
            } else if has("table-row") {
                Display::TableRow
            } else if has("table-cell") {
                Display::TableCell
            } else if has("table-caption") {
                Display::TableCaption
            } else if has("table-column") {
                Display::TableColumn
            } else if has("table-column-group") {
                Display::TableColumnGroup
            } else if has("block") || has("flow-root") || has("flow") || has("run-in") {
                Display::Block
            } else if has("inline") || has("ruby") {
                Display::Inline
            } else {
                return;
            };
            true
        }
        "position" => {
            s.position = match ident(v).as_deref() {
                Some("static") => Position::Static,
                Some("relative") => Position::Relative,
                Some("absolute") => Position::Absolute,
                Some("fixed") => Position::Fixed,
                Some("sticky") | Some("-webkit-sticky") => Position::Sticky,
                _ => return,
            };
            true
        }
        "top" | "right" | "bottom" | "left" => {
            let k = ["top", "right", "bottom", "left"].iter().position(|x| *x == name).unwrap();
            length(v, c, false).map(|l| s.inset[k] = l).is_some()
        }
        "inset" => set_edges(&mut s.inset, v, c),
        "inset-inline" | "inset-block" => logical_pair(&mut s.inset, name.ends_with("inline"), v, c),
        "inset-inline-start" => length(v, c, false).map(|l| s.inset[3] = l).is_some(),
        "inset-inline-end" => length(v, c, false).map(|l| s.inset[1] = l).is_some(),
        "inset-block-start" => length(v, c, false).map(|l| s.inset[0] = l).is_some(),
        "inset-block-end" => length(v, c, false).map(|l| s.inset[2] = l).is_some(),
        "z-index" => {
            s.z_index = number(v).map(|n| n as i32);
            true
        }
        "float" => {
            s.float = ident(v).unwrap_or_else(|| "none".into());
            if s.float == "inline-start" {
                s.float = "left".into();
            } else if s.float == "inline-end" {
                s.float = "right".into();
            }
            true
        }
        "clear" => {
            s.clear = ident(v).unwrap_or_else(|| "none".into());
            true
        }
        "box-sizing" => {
            s.border_box = ident(v).as_deref() == Some("border-box");
            true
        }
        "width" | "inline-size" => length(v, c, false).map(|l| s.width = l).is_some(),
        "height" | "block-size" => length(v, c, false).map(|l| s.height = l).is_some(),
        "min-width" | "min-inline-size" => length(v, c, false).map(|l| s.min_width = l).is_some(),
        "min-height" | "min-block-size" => length(v, c, false).map(|l| s.min_height = l).is_some(),
        "max-width" | "max-inline-size" => length(v, c, false).map(|l| s.max_width = l).is_some(),
        "max-height" | "max-block-size" => length(v, c, false).map(|l| s.max_height = l).is_some(),
        "aspect-ratio" => {
            let nums: Vec<f32> = ws.iter().filter_map(|w| number(w)).collect();
            s.aspect_ratio = match nums.as_slice() {
                [a, b] if *b > 0.0 => Some(a / b),
                [a] => Some(*a),
                _ => None,
            };
            true
        }
        "margin" => set_edges(&mut s.margin, v, c),
        "padding" => set_edges(&mut s.padding, v, c),
        "margin-top" | "margin-right" | "margin-bottom" | "margin-left" | "padding-top" | "padding-right" | "padding-bottom" | "padding-left" => {
            let k = ["top", "right", "bottom", "left"].iter().position(|x| name.ends_with(x)).unwrap();
            match length(v, c, false) {
                Some(l) => {
                    if name.starts_with("margin") {
                        s.margin[k] = l;
                    } else {
                        s.padding[k] = l;
                    }
                    true
                }
                None => false,
            }
        }
        "margin-inline" | "margin-block" => logical_pair(&mut s.margin, name.ends_with("inline"), v, c),
        "padding-inline" | "padding-block" => logical_pair(&mut s.padding, name.ends_with("inline"), v, c),
        "margin-inline-start" | "margin-inline-end" | "margin-block-start" | "margin-block-end" | "padding-inline-start" | "padding-inline-end" | "padding-block-start" | "padding-block-end" => {
            let k = logical_edge(name);
            match length(v, c, false) {
                Some(l) => {
                    if name.starts_with("margin") {
                        s.margin[k] = l;
                    } else {
                        s.padding[k] = l;
                    }
                    true
                }
                None => false,
            }
        }
        "border" | "border-top" | "border-right" | "border-bottom" | "border-left" | "border-inline" | "border-block" | "border-inline-start" | "border-inline-end" | "border-block-start" | "border-block-end" => {
            let (wd, st, col) = border_parts(v, c);
            let edges: Vec<usize> = match name {
                "border" => vec![0, 1, 2, 3],
                "border-top" | "border-block-start" => vec![0],
                "border-right" | "border-inline-end" => vec![1],
                "border-bottom" | "border-block-end" => vec![2],
                "border-left" | "border-inline-start" => vec![3],
                "border-inline" => vec![1, 3],
                _ => vec![0, 2],
            };
            for k in edges {
                s.border[k] = Border { width: wd.unwrap_or(3.0), style: st.clone().unwrap_or_else(|| "none".into()), color: col.clone() };
            }
            true
        }
        "border-width" | "border-style" | "border-color" => {
            match name {
                "border-width" => {
                    let x: Option<Vec<f32>> = ws.iter().map(|w| border_width(w, c)).collect();
                    match x.and_then(four) {
                        Some(x) => {
                            for k in 0..4 {
                                s.border[k].width = x[k];
                            }
                        }
                        None => return,
                    }
                }
                "border-style" => {
                    let x: Option<Vec<String>> = ws.iter().map(|w| ident(w)).collect();
                    match x.and_then(four) {
                        Some(x) => {
                            for k in 0..4 {
                                s.border[k].style = x[k].clone();
                            }
                        }
                        None => return,
                    }
                }
                _ => {
                    let x: Option<Vec<Color>> = ws.iter().map(|w| color(w, c.theme)).collect();
                    match x.and_then(four) {
                        Some(x) => {
                            for k in 0..4 {
                                s.border[k].color = Some(x[k].clone());
                            }
                        }
                        None => return,
                    }
                }
            }
            true
        }
        n if n.starts_with("border-") && (n.ends_with("-width") || n.ends_with("-style") || n.ends_with("-color")) && !n.contains("radius") => {
            let mid = &n[7..n.rfind('-').unwrap()];
            let k = match mid {
                "top" | "block-start" => vec![0],
                "right" | "inline-end" => vec![1],
                "bottom" | "block-end" => vec![2],
                "left" | "inline-start" => vec![3],
                "inline" => vec![1, 3],
                "block" => vec![0, 2],
                _ => return,
            };
            for k in k {
                if n.ends_with("-width") {
                    match border_width(&w0, c) {
                        Some(x) => s.border[k].width = x,
                        None => return,
                    }
                } else if n.ends_with("-style") {
                    s.border[k].style = ident(&w0).unwrap_or_default();
                } else {
                    match color(&w0, c.theme) {
                        Some(x) => s.border[k].color = Some(x),
                        None => return,
                    }
                }
            }
            true
        }
        "border-radius" => {
            // h1 h2 h3 h4 [/ v1 v2 v3 v4]
            let slash = ws.iter().position(|w| w.as_slice() == [Tok::Delim('/')]);
            let (hs, vs) = match slash {
                Some(p) => (&ws[..p], &ws[p + 1..]),
                None => (&ws[..], &ws[..]),
            };
            let h: Option<Vec<Len>> = hs.iter().map(|w| length(w, c, false)).collect();
            let vv: Option<Vec<Len>> = vs.iter().map(|w| length(w, c, false)).collect();
            match (h.and_then(four), vv.and_then(four)) {
                (Some(h), Some(vv)) => {
                    for k in 0..4 {
                        s.radius[k] = (h[k].clone(), vv[k].clone());
                    }
                    true
                }
                _ => false,
            }
        }
        "border-top-left-radius" | "border-top-right-radius" | "border-bottom-right-radius" | "border-bottom-left-radius" | "border-start-start-radius" | "border-start-end-radius" | "border-end-end-radius" | "border-end-start-radius" => {
            let k = match name {
                "border-top-left-radius" | "border-start-start-radius" => 0,
                "border-top-right-radius" | "border-start-end-radius" => 1,
                "border-bottom-right-radius" | "border-end-end-radius" => 2,
                _ => 3,
            };
            let ls: Option<Vec<Len>> = ws.iter().map(|w| length(w, c, false)).collect();
            match ls {
                Some(l) if !l.is_empty() => {
                    s.radius[k] = (l[0].clone(), l.get(1).cloned().unwrap_or_else(|| l[0].clone()));
                    true
                }
                _ => false,
            }
        }
        "overflow" | "overflow-x" | "overflow-y" | "overflow-clip-margin" => {
            s.overflow_hidden = ws.iter().any(|w| matches!(ident(w).as_deref(), Some("hidden" | "clip" | "auto" | "scroll")));
            true
        }
        "flex-direction" => ident(v).map(|x| s.flex_direction = x).is_some(),
        "flex-wrap" => ident(v).map(|x| s.flex_wrap = x).is_some(),
        "flex-flow" => {
            for w in &ws {
                match ident(w).as_deref() {
                    Some(x @ ("row" | "row-reverse" | "column" | "column-reverse")) => s.flex_direction = x.into(),
                    Some(x @ ("wrap" | "nowrap" | "wrap-reverse")) => s.flex_wrap = x.into(),
                    _ => {}
                }
            }
            true
        }
        "justify-content" => align_word(v).map(|x| s.justify_content = x).is_some(),
        "align-items" => align_word(v).map(|x| s.align_items = x).is_some(),
        "align-self" => align_word(v).map(|x| s.align_self = x).is_some(),
        "align-content" => align_word(v).map(|x| s.align_content = x).is_some(),
        "justify-items" => align_word(v).map(|x| s.justify_items = x).is_some(),
        "justify-self" => align_word(v).map(|x| s.justify_self = x).is_some(),
        "place-items" | "place-content" | "place-self" => {
            let a = align_word(&ws.first().cloned().unwrap_or_default());
            let b = ws.get(1).and_then(|w| align_word(w)).or_else(|| a.clone());
            match (a, b) {
                (Some(a), Some(b)) => {
                    match name {
                        "place-items" => {
                            s.align_items = a;
                            s.justify_items = b;
                        }
                        "place-content" => {
                            s.align_content = a;
                            s.justify_content = b;
                        }
                        _ => {
                            s.align_self = a;
                            s.justify_self = b;
                        }
                    }
                    true
                }
                _ => false,
            }
        }
        "flex-grow" => number(v).map(|x| s.flex_grow = x).is_some(),
        "flex-shrink" => number(v).map(|x| s.flex_shrink = x).is_some(),
        "flex-basis" => length(v, c, false).map(|l| s.flex_basis = l).is_some(),
        "flex" => {
            match ident(v).as_deref() {
                Some("none") => {
                    s.flex_grow = 0.0;
                    s.flex_shrink = 0.0;
                    s.flex_basis = Len::Auto;
                }
                Some("auto") => {
                    s.flex_grow = 1.0;
                    s.flex_shrink = 1.0;
                    s.flex_basis = Len::Auto;
                }
                Some("initial") => {
                    s.flex_grow = 0.0;
                    s.flex_shrink = 1.0;
                    s.flex_basis = Len::Auto;
                }
                _ => {
                    let nums: Vec<f32> = ws.iter().filter_map(|w| number(w)).collect();
                    let basis = ws.iter().find(|w| number(w).is_none()).and_then(|w| length(w, c, false));
                    s.flex_grow = nums.first().copied().unwrap_or(1.0);
                    s.flex_shrink = nums.get(1).copied().unwrap_or(1.0);
                    // `flex: 1` is `1 1 0%`.
                    s.flex_basis = basis.unwrap_or(Len::Pct(0.0));
                    if nums.len() == 3 {
                        s.flex_basis = Len::Px(nums[2]);
                    }
                }
            }
            true
        }
        "order" => number(v).map(|x| s.order = x as i32).is_some(),
        "gap" | "grid-gap" => {
            let ls: Option<Vec<Len>> = ws.iter().map(|w| if ident(w).as_deref() == Some("normal") { Some(Len::Px(0.0)) } else { length(w, c, false) }).collect();
            match ls {
                Some(l) if !l.is_empty() => {
                    s.row_gap = l[0].clone();
                    s.column_gap = l.get(1).cloned().unwrap_or_else(|| l[0].clone());
                    true
                }
                _ => false,
            }
        }
        "row-gap" | "grid-row-gap" => length(v, c, false).or_else(|| (ident(v).as_deref() == Some("normal")).then_some(Len::Px(0.0))).map(|l| s.row_gap = l).is_some(),
        "column-gap" | "grid-column-gap" => length(v, c, false).or_else(|| (ident(v).as_deref() == Some("normal")).then_some(Len::Px(0.0))).map(|l| s.column_gap = l).is_some(),
        "grid-template-columns" => {
            if ident(v).as_deref() == Some("none") {
                s.grid_template_columns.clear();
                true
            } else {
                track_list(v, c).map(|t| s.grid_template_columns = t).is_some()
            }
        }
        "grid-template-rows" => {
            if ident(v).as_deref() == Some("none") {
                s.grid_template_rows.clear();
                true
            } else {
                track_list(v, c).map(|t| s.grid_template_rows = t).is_some()
            }
        }
        "grid-template-areas" => {
            s.grid_template_areas = v.iter().filter_map(|t| if let Tok::Str(x) = t { Some(x.split_whitespace().map(|w| w.to_string()).collect()) } else { None }).collect();
            true
        }
        "grid-template" => {
            // `rows / columns`, or areas strings with row sizes.
            if let Some(p) = ws.iter().position(|w| w.as_slice() == [Tok::Delim('/')]) {
                let rows: Vec<Tok> = ws[..p].iter().filter(|w| !matches!(w.as_slice(), [Tok::Str(_)])).cloned().collect::<Vec<_>>().join(&Tok::Ws);
                let cols: Vec<Tok> = ws[p + 1..].to_vec().join(&Tok::Ws);
                let areas: Vec<Vec<String>> = v.iter().filter_map(|t| if let Tok::Str(x) = t { Some(x.split_whitespace().map(|w| w.to_string()).collect()) } else { None }).collect();
                if !areas.is_empty() {
                    s.grid_template_areas = areas;
                }
                if let Some(r) = track_list(&rows, c) {
                    s.grid_template_rows = r;
                }
                if let Some(cc) = track_list(&cols, c) {
                    s.grid_template_columns = cc;
                }
            }
            true
        }
        "grid-auto-columns" | "grid-auto-rows" => {
            let t: Option<Vec<Track>> = ws.iter().map(|w| track(w, c)).collect();
            match t {
                Some(t) => {
                    if name == "grid-auto-columns" {
                        s.grid_auto_columns = t;
                    } else {
                        s.grid_auto_rows = t;
                    }
                    true
                }
                None => false,
            }
        }
        "grid-auto-flow" => {
            let ks: Vec<String> = ws.iter().filter_map(|w| ident(w)).collect();
            s.grid_auto_flow_column = ks.iter().any(|k| k == "column");
            s.grid_auto_flow_dense = ks.iter().any(|k| k == "dense");
            true
        }
        "grid-row" | "grid-column" => {
            let k = if name == "grid-row" { 0 } else { 2 };
            let parts: Vec<Vec<Tok>> = split_slash(v);
            s.grid_lines[k] = grid_line(&parts[0]);
            s.grid_lines[k + 1] = parts.get(1).map(|p| grid_line(p)).unwrap_or_else(|| match &s.grid_lines[k] {
                GridLine::Named(n) => GridLine::Named(n.clone()),
                _ => GridLine::Auto,
            });
            true
        }
        "grid-row-start" => {
            s.grid_lines[0] = grid_line(v);
            true
        }
        "grid-row-end" => {
            s.grid_lines[1] = grid_line(v);
            true
        }
        "grid-column-start" => {
            s.grid_lines[2] = grid_line(v);
            true
        }
        "grid-column-end" => {
            s.grid_lines[3] = grid_line(v);
            true
        }
        "grid-area" => {
            let parts: Vec<Vec<Tok>> = split_slash(v);
            if parts.len() == 1 {
                if let Some(n) = ident(&parts[0]).filter(|n| n != "auto") {
                    // Named: resolved against the container's areas in layout.
                    let nm = match &parts[0][0] {
                        Tok::Ident(x) => x.clone(),
                        _ => n,
                    };
                    s.grid_lines = [GridLine::Named(nm.clone()), GridLine::Named(nm.clone()), GridLine::Named(nm.clone()), GridLine::Named(nm)];
                    return;
                }
            }
            let g: Vec<GridLine> = parts.iter().map(|p| grid_line(p)).collect();
            s.grid_lines[0] = g.first().cloned().unwrap_or(GridLine::Auto);
            s.grid_lines[2] = g.get(1).cloned().unwrap_or(GridLine::Auto);
            s.grid_lines[1] = g.get(2).cloned().unwrap_or(GridLine::Auto);
            s.grid_lines[3] = g.get(3).cloned().unwrap_or(GridLine::Auto);
            true
        }
        "background-color" => color(v, c.theme).map(|x| s.background_color = x).is_some(),
        "background-image" => {
            s.background_image = commas(v).iter().filter_map(|p| image(p, c.theme)).collect();
            true
        }
        "background" => {
            // The last layer's color; every layer's image.
            let layers = commas(v);
            s.background_color = Color::TRANSPARENT;
            s.background_image.clear();
            for (li, layer) in layers.iter().enumerate() {
                let lw = words(layer);
                let mut k = 0;
                while k < lw.len() {
                    let w = &lw[k];
                    if let Some(img) = image(w, c.theme) {
                        s.background_image.push(img);
                    } else if let Some(col) = color(w, c.theme).filter(|_| li == layers.len() - 1) {
                        s.background_color = col;
                    } else if w.as_slice() == [Tok::Delim('/')] {
                        if let Some(sz) = lw.get(k + 1) {
                            s.background_size = css::to_text(sz);
                            k += 1;
                        }
                    } else if let Some(id) = ident(w) {
                        match id.as_str() {
                            "no-repeat" | "repeat" | "repeat-x" | "repeat-y" | "space" | "round" => s.background_repeat = id,
                            "cover" | "contain" => s.background_size = id,
                            "center" | "top" | "bottom" | "left" | "right" => s.background_position = id,
                            _ => {}
                        }
                    }
                    k += 1;
                }
            }
            true
        }
        "background-size" => {
            s.background_size = css::to_text(v);
            true
        }
        "background-position" => {
            s.background_position = css::to_text(v);
            true
        }
        "background-repeat" => {
            s.background_repeat = css::to_text(v);
            true
        }
        "opacity" => match v {
            [Tok::Num(x)] => {
                s.opacity = (*x as f32).clamp(0.0, 1.0);
                true
            }
            [Tok::Pct(x)] => {
                s.opacity = (*x as f32 / 100.0).clamp(0.0, 1.0);
                true
            }
            _ => false,
        },
        "box-shadow" => {
            s.box_shadow = if ident(v).as_deref() == Some("none") { Vec::new() } else { shadows(v, c) };
            true
        }
        "text-shadow" => {
            s.text_shadow = if ident(v).as_deref() == Some("none") { Vec::new() } else { shadows(v, c) };
            true
        }
        "transform" => {
            s.rotate = 0.0;
            s.scale = (1.0, 1.0);
            s.translate = (Len::Px(0.0), Len::Px(0.0));
            for w in &ws {
                if let [Tok::Function(f), ..] = w.as_slice() {
                    let args: Vec<Vec<Tok>> = commas(func_args(w)).into_iter().flat_map(|a| words(&a)).collect();
                    match f.as_str() {
                        "rotate" | "rotatez" => s.rotate += args.first().and_then(|a| angle(a)).unwrap_or(0.0),
                        "scale" => {
                            let n: Vec<f32> = args.iter().filter_map(|a| number(a).or_else(|| if let [Tok::Pct(p)] = a.as_slice() { Some(*p as f32 / 100.0) } else { None })).collect();
                            if let Some(&x) = n.first() {
                                s.scale = (s.scale.0 * x, s.scale.1 * n.get(1).copied().unwrap_or(x));
                            }
                        }
                        "scalex" => s.scale.0 *= args.first().and_then(|a| number(a)).unwrap_or(1.0),
                        "scaley" => s.scale.1 *= args.first().and_then(|a| number(a)).unwrap_or(1.0),
                        "translate" => {
                            s.translate = (args.first().and_then(|a| length(a, c, false)).unwrap_or(Len::Px(0.0)), args.get(1).and_then(|a| length(a, c, false)).unwrap_or(Len::Px(0.0)));
                        }
                        "translatex" => s.translate.0 = args.first().and_then(|a| length(a, c, false)).unwrap_or(Len::Px(0.0)),
                        "translatey" => s.translate.1 = args.first().and_then(|a| length(a, c, false)).unwrap_or(Len::Px(0.0)),
                        _ => {}
                    }
                }
            }
            true
        }
        "rotate" => angle(v).map(|a| s.rotate = a).is_some(),
        "translate" => {
            s.translate = (ws.first().and_then(|a| length(a, c, false)).unwrap_or(Len::Px(0.0)), ws.get(1).and_then(|a| length(a, c, false)).unwrap_or(Len::Px(0.0)));
            true
        }
        "scale" => {
            let n: Vec<f32> = ws.iter().filter_map(|a| number(a)).collect();
            if let Some(&x) = n.first() {
                s.scale = (x, n.get(1).copied().unwrap_or(x));
            }
            true
        }
        "object-fit" => ident(v).map(|x| s.object_fit = x).is_some(),
        "object-position" => {
            s.object_position = css::to_text(v);
            true
        }
        "content" => {
            let mut parts = Vec::new();
            let mut none = false;
            for t in v {
                match t {
                    Tok::Str(x) => parts.push(x.clone()),
                    Tok::Ident(k) if k == "none" || k == "normal" => none = true,
                    Tok::Ident(k) if k == "open-quote" => parts.push("\u{201C}".into()),
                    Tok::Ident(k) if k == "close-quote" => parts.push("\u{201D}".into()),
                    _ => {}
                }
            }
            s.content = if none { None } else { Some(parts) };
            true
        }
        "visibility" => {
            s.visibility_hidden = matches!(ident(v).as_deref(), Some("hidden" | "collapse"));
            true
        }
        "color" => color(v, c.theme).map(|x| s.color = if x.current { parent.color.clone() } else { x }).is_some(),
        "font-family" => {
            s.font_family = font_family(v);
            true
        }
        "font-size" => font_size(v, c).map(|x| s.font_size = x).is_some(),
        "font-weight" => font_weight(v, parent.font_weight).map(|x| s.font_weight = x).is_some(),
        "font-style" => {
            s.italic = matches!(ident(&w0).as_deref(), Some("italic" | "oblique"));
            true
        }
        "font-variant" | "font-variant-caps" => {
            s.small_caps = ws.iter().any(|w| matches!(ident(w).as_deref(), Some("small-caps" | "all-small-caps")));
            true
        }
        "font" => {
            // [style] [variant] [weight] size[/line-height] family
            let mut k = 0;
            let mut style_set = (false, false, 400u16);
            while k < ws.len() {
                if let Some(id) = ident(&ws[k]) {
                    match id.as_str() {
                        "italic" | "oblique" => style_set.0 = true,
                        "small-caps" => style_set.1 = true,
                        "bold" | "bolder" | "lighter" => style_set.2 = font_weight(&ws[k], parent.font_weight).unwrap_or(700),
                        "normal" => {}
                        _ => break,
                    }
                    k += 1;
                } else if let Some(n) = number(&ws[k]) {
                    style_set.2 = n as u16;
                    k += 1;
                } else {
                    break;
                }
            }
            let Some(sz) = ws.get(k).and_then(|w| font_size(w, c)) else { return };
            s.italic = style_set.0;
            s.small_caps = style_set.1;
            s.font_weight = style_set.2;
            s.font_size = sz;
            c.font_size = sz;
            k += 1;
            s.line_height = LineHeight::Normal;
            if ws.get(k).map(|w| w.as_slice() == [Tok::Delim('/')]).unwrap_or(false) {
                if let Some(lh) = ws.get(k + 1).and_then(|w| line_height(w, c)) {
                    s.line_height = lh;
                }
                k += 2;
            }
            let rest: Vec<Tok> = ws[k.min(ws.len())..].to_vec().join(&Tok::Ws);
            let fam = font_family(&rest);
            if !fam.is_empty() {
                s.font_family = fam;
            }
            true
        }
        "line-height" => line_height(v, c).map(|x| s.line_height = x).is_some(),
        "text-align" => ident(v).map(|x| s.text_align = if x == "-webkit-center" { "center".into() } else { x }).is_some(),
        "text-indent" => length(&w0, c, false).map(|l| s.text_indent = l).is_some(),
        "letter-spacing" => {
            s.letter_spacing = match length(v, c, false) {
                Some(Len::Px(x)) => x,
                _ => 0.0,
            };
            true
        }
        "word-spacing" => {
            s.word_spacing = match length(v, c, false) {
                Some(Len::Px(x)) => x,
                _ => 0.0,
            };
            true
        }
        "text-transform" => ident(v).map(|x| s.text_transform = x).is_some(),
        "white-space" | "white-space-collapse" | "text-wrap" | "text-wrap-mode" => {
            let ks: Vec<String> = ws.iter().filter_map(|w| ident(w)).collect();
            let k = ks.join(" ");
            s.white_space = match (name, k.as_str()) {
                ("text-wrap" | "text-wrap-mode", "nowrap") => "nowrap".into(),
                ("text-wrap" | "text-wrap-mode", _) => {
                    if s.white_space == "nowrap" {
                        "normal".into()
                    } else {
                        s.white_space.clone()
                    }
                }
                ("white-space-collapse", "preserve") => "pre-wrap".into(),
                ("white-space-collapse", "preserve-breaks") => "pre-line".into(),
                ("white-space-collapse", _) => "normal".into(),
                (_, x) => x.to_string(),
            };
            true
        }
        "break-before" | "page-break-before" => {
            s.break_before = matches!(ident(v).as_deref(), Some("page" | "always" | "left" | "right" | "recto" | "verso"));
            true
        }
        "break-after" | "page-break-after" => true,
        "border-collapse" => {
            s.border_collapse = ident(v).as_deref() == Some("collapse");
            true
        }
        "border-spacing" => match length(&w0, c, false) {
            Some(Len::Px(x)) => {
                s.border_spacing = x;
                true
            }
            _ => false,
        },
        "word-break" => {
            s.keep_all = ident(v).as_deref() == Some("keep-all");
            true
        }
        "overflow-wrap" | "word-wrap" | "text-overflow" | "hyphens" | "line-break" | "text-rendering" | "-webkit-font-smoothing" | "font-feature-settings" | "font-kerning" | "cursor" | "pointer-events" | "user-select" | "transition" | "animation" | "will-change" | "outline" | "outline-offset" | "resize" | "appearance" | "-webkit-appearance" | "list-style-image" | "table-layout" | "caption-side" | "empty-cells" | "quotes" | "counter-reset" | "counter-increment" | "isolation" | "mix-blend-mode" | "filter" | "backdrop-filter" | "clip-path" | "mask" | "contain" | "content-visibility" | "scroll-behavior" | "tab-size" | "unicode-bidi" | "font-display" | "src" | "font-stretch" | "zoom" | "text-size-adjust" | "-webkit-text-size-adjust" | "accent-color" | "caret-color" | "color-scheme" | "print-color-adjust" | "-webkit-print-color-adjust" | "page-break-inside" | "break-inside" | "orphans" | "widows" => true,
        "list-style-type" => {
            s.list_style_type = match v {
                [Tok::Str(x)] => format!("\"{x}"),
                _ => ident(v).unwrap_or_else(|| "disc".into()),
            };
            true
        }
        "list-style-position" => {
            s.list_style_inside = ident(v).as_deref() == Some("inside");
            true
        }
        "list-style" => {
            for w in &ws {
                match w.as_slice() {
                    [Tok::Str(x)] => s.list_style_type = format!("\"{x}"),
                    _ => match ident(w).as_deref() {
                        Some("inside") => s.list_style_inside = true,
                        Some("outside") => s.list_style_inside = false,
                        Some(x) => s.list_style_type = x.to_string(),
                        None => {}
                    },
                }
            }
            true
        }
        "text-decoration" | "text-decoration-line" | "-webkit-text-decoration" => {
            s.text_decoration.clear();
            for w in &ws {
                match ident(w).as_deref() {
                    Some(x @ ("underline" | "overline" | "line-through")) => s.text_decoration.push(x.to_string()),
                    Some(x @ ("solid" | "double" | "dotted" | "dashed" | "wavy")) if name == "text-decoration" => s.text_decoration_style = x.to_string(),
                    _ => {
                        if name == "text-decoration" {
                            if let Some(cc) = color(w, c.theme) {
                                s.text_decoration_color = Some(cc);
                            }
                        }
                    }
                }
            }
            true
        }
        "text-decoration-color" => color(v, c.theme).map(|x| s.text_decoration_color = Some(x)).is_some(),
        "text-decoration-style" => ident(v).map(|x| s.text_decoration_style = x).is_some(),
        "vertical-align" => {
            s.vertical_align = match v {
                [Tok::Dim(..)] | [Tok::Pct(_)] => {
                    let px = length(v, c, false).map(|l| l.px_or(s.line_px(), 0.0)).unwrap_or(0.0);
                    if px > 0.0 {
                        "super".into()
                    } else if px < 0.0 {
                        "sub".into()
                    } else {
                        "baseline".into()
                    }
                }
                _ => ident(v).unwrap_or_else(|| "baseline".into()),
            };
            true
        }
        "writing-mode" | "-webkit-writing-mode" => {
            s.vertical_writing = matches!(ident(v).as_deref(), Some("vertical-rl" | "vertical-lr" | "tb-rl" | "tb" | "sideways-rl" | "sideways-lr"));
            true
        }
        "direction" => {
            s.rtl = ident(v).as_deref() == Some("rtl");
            true
        }
        _ => {
            if !name.starts_with('-') {
                warn.push(format!("unknown property {name} (ignored)"));
            }
            return;
        }
    };
    if !ok {
        warn.push(format!("could not read {name}: {}", css::to_text(v)));
    }
}

fn split_slash(v: &[Tok]) -> Vec<Vec<Tok>> {
    let mut out: Vec<Vec<Tok>> = vec![Vec::new()];
    for t in v {
        if *t == Tok::Delim('/') {
            out.push(Vec::new());
        } else {
            out.last_mut().unwrap().push(t.clone());
        }
    }
    out
}

fn logical_edge(name: &str) -> usize {
    if name.ends_with("inline-start") {
        3
    } else if name.ends_with("inline-end") {
        1
    } else if name.ends_with("block-start") {
        0
    } else {
        2
    }
}

fn logical_pair(dst: &mut [Len; 4], inline: bool, v: &[Tok], c: &Ctx) -> bool {
    let ls: Option<Vec<Len>> = words(v).iter().map(|w| length(w, c, false)).collect();
    match ls {
        Some(l) if !l.is_empty() => {
            let a = l[0].clone();
            let b = l.get(1).cloned().unwrap_or_else(|| a.clone());
            if inline {
                dst[3] = a;
                dst[1] = b;
            } else {
                dst[0] = a;
                dst[2] = b;
            }
            true
        }
        _ => false,
    }
}

fn align_word(v: &[Tok]) -> Option<String> {
    // `safe center`, `first baseline`: the keyword that matters.
    let ks: Vec<String> = words(v).iter().filter_map(|w| ident(w)).collect();
    ks.into_iter().rfind(|k| !matches!(k.as_str(), "safe" | "unsafe" | "first" | "last" | "legacy"))
}

fn line_height(w: &[Tok], c: &Ctx) -> Option<LineHeight> {
    match w {
        [Tok::Num(n)] => Some(LineHeight::Number(*n as f32)),
        [Tok::Ident(k)] if k == "normal" => Some(LineHeight::Normal),
        [Tok::Pct(p)] => Some(LineHeight::Px(c.font_size * *p as f32 / 100.0)),
        _ => match length(w, c, false)? {
            Len::Px(v) => Some(LineHeight::Px(v)),
            Len::Calc(e) => Some(LineHeight::Px(e.eval(c.font_size))),
            _ => None,
        },
    }
}

fn is_inherited(name: &str) -> bool {
    matches!(
        name,
        "color" | "font" | "font-family" | "font-size" | "font-weight" | "font-style" | "font-variant" | "line-height" | "text-align" | "text-indent" | "letter-spacing" | "word-spacing" | "text-transform" | "white-space" | "word-break" | "list-style" | "list-style-type" | "list-style-position" | "visibility" | "text-shadow" | "writing-mode" | "direction" | "border-collapse" | "border-spacing"
    )
}

/// `inherit`/`initial`: the property (or a shorthand's parts) from `from`.
fn copy_prop(s: &mut Style, name: &str, from: &Style) {
    match name {
        "color" => s.color = from.color.clone(),
        "font-family" => s.font_family = from.font_family.clone(),
        "font-size" => s.font_size = from.font_size,
        "font-weight" => s.font_weight = from.font_weight,
        "font-style" => s.italic = from.italic,
        "font" => {
            s.font_family = from.font_family.clone();
            s.font_size = from.font_size;
            s.font_weight = from.font_weight;
            s.italic = from.italic;
            s.line_height = from.line_height;
        }
        "line-height" => s.line_height = from.line_height,
        "text-align" => s.text_align = from.text_align.clone(),
        "background" | "background-color" => {
            s.background_color = from.background_color.clone();
            if name == "background" {
                s.background_image = from.background_image.clone();
            }
        }
        "margin" => s.margin = from.margin.clone(),
        "padding" => s.padding = from.padding.clone(),
        "border" => s.border = from.border.clone(),
        "width" => s.width = from.width.clone(),
        "height" => s.height = from.height.clone(),
        "display" => s.display = from.display,
        "white-space" => s.white_space = from.white_space.clone(),
        "text-decoration" => s.text_decoration = from.text_decoration.clone(),
        "letter-spacing" => s.letter_spacing = from.letter_spacing,
        "text-transform" => s.text_transform = from.text_transform.clone(),
        "list-style-type" | "list-style" => s.list_style_type = from.list_style_type.clone(),
        "border-radius" => s.radius = from.radius.clone(),
        "box-shadow" => s.box_shadow = from.box_shadow.clone(),
        "opacity" => s.opacity = from.opacity,
        "visibility" => s.visibility_hidden = from.visibility_hidden,
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::html;

    fn theme() -> Theme {
        Theme { colors: vec![("accent1".into(), "0E8FA3".into()), ("tx1".into(), "1F2937".into())], major: "Pretendard".into(), minor: "Malgun Gothic".into(), size_pt: 18.0, text_color: "tx1".into(), ..Default::default() }
    }

    fn styles(page: &str) -> (html::Dom, Styles) {
        let dom = html::parse(page);
        let m = Media { width: 1280.0, height: 720.0 };
        let t = theme();
        let ua = css::parse_sheet(UA, m);
        let docu = css::parse_sheet(&t.sheet(18.0), m);
        let page_sheets: Vec<Sheet> = dom.find_all(0, "style").iter().map(|&s| css::parse_sheet(&dom.text_content(s), m)).collect();
        let st = compute(&dom, &ua, &docu, &page_sheets, &t, m);
        (dom, st)
    }

    #[test]
    fn cascade_inherit_and_units() {
        let (d, st) = styles("<style>.a { color: red !important } p { margin: 1em 2em; font-size: 2em } #x { color: blue }</style><body><div class=a><p id=x style='padding: 10px 5%'>t</p></div>");
        let p = d.find(0, "p").unwrap();
        let s = st.of[p].as_ref().unwrap();
        // 18pt root = 24px; 2em = 48px.
        assert!((s.font_size - 48.0).abs() < 0.01);
        assert_eq!(s.margin[0], Len::Px(48.0));
        assert_eq!(s.margin[1], Len::Px(96.0));
        assert_eq!(s.padding[1], Len::Pct(5.0));
        assert_eq!(s.color, Color::rgb(0, 0, 255));
        let div = d.find(0, "div").unwrap();
        assert_eq!(st.of[div].as_ref().unwrap().color, Color::rgb(255, 0, 0));
        assert_eq!(st.of[div].as_ref().unwrap().font_family, vec!["Malgun Gothic".to_string()]);
    }

    #[test]
    fn theme_colors_and_vars() {
        let (d, st) = styles("<style>:root { --gap: 12px; --brand: var(--accent1) } .c { background: var(--brand); border-left: 4px solid var(--tx1); gap: var(--gap); color: color-mix(in srgb, var(--accent1) 40%, white) }</style><div class=c>x</div>");
        let c = d.find(0, "div").unwrap();
        let s = st.of[c].as_ref().unwrap();
        assert_eq!(s.background_color.scheme.as_deref(), Some("accent1"));
        assert_eq!(s.border[3].color.as_ref().unwrap().scheme.as_deref(), Some("tx1"));
        assert_eq!(s.border[3].width, 4.0);
        assert_eq!(s.row_gap, Len::Px(12.0));
        assert_eq!(s.color.scheme.as_deref(), Some("accent1"));
        assert_eq!(s.color.mods, vec![("lumMod".to_string(), 40000), ("lumOff".to_string(), 60000)]);
    }

    #[test]
    fn calc_and_shorthands() {
        let (d, st) = styles("<div style='width: calc(100% - 2 * 20px); flex: 1; border-radius: 8px 50%; font: italic bold 12pt/1.5 Georgia, serif; grid-template-columns: repeat(3, minmax(0, 1fr)) 200px'>x</div>");
        let c = d.find(0, "div").unwrap();
        let s = st.of[c].as_ref().unwrap();
        match &s.width {
            Len::Calc(e) => assert!((e.eval(1000.0) - 960.0).abs() < 0.01),
            other => panic!("{other:?}"),
        }
        assert_eq!((s.flex_grow, s.flex_shrink, s.flex_basis.clone()), (1.0, 1.0, Len::Pct(0.0)));
        assert_eq!(s.radius[1].0, Len::Pct(50.0));
        assert!(s.italic && s.bold());
        assert!((s.font_size - 16.0).abs() < 0.01);
        assert_eq!(s.line_height, LineHeight::Number(1.5));
        assert_eq!(s.font_family, vec!["Georgia".to_string(), "serif".to_string()]);
        assert_eq!(s.grid_template_columns.len(), 2);
    }

    #[test]
    fn colors() {
        let t = theme();
        let c = |s: &str| color(&css::tokenize(s), &t).unwrap();
        assert_eq!(c("#f80"), Color::rgb(255, 136, 0));
        assert_eq!(c("rgb(10 20 30 / 50%)").a, 0.5);
        assert_eq!(c("rgba(10,20,30,.25)").a, 0.25);
        assert_eq!(c("hsl(120, 100%, 25%)"), Color::rgb(0, 128, 0));
        assert_eq!(c("rebeccapurple"), Color::rgb(102, 51, 153));
        assert_eq!(c("accent1").scheme.as_deref(), Some("accent1"));
    }
}

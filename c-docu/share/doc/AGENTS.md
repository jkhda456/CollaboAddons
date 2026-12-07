# docu in this sandbox — a guide for agents

`docu` (also `c-docu`, `collabo-docu`) reads, edits and renders Word, Excel, PowerPoint, OpenDocument and
Hangul (한글) files from the command line: `.docx`, `.xlsx`, `.pptx`, the older binary `.doc`,
`.xls`, `.ppt` (templates and macro files — `.dotx`, `.xlsm`, `.pptm`, … — too), `.odt`, `.ods`,
`.odp` (templates, and the flat `.fodt`, `.fods`, `.fodp`), `.hwp`, `.hwpx` (HWP 3 and `.hml` read),
`.rtf`, delimited text (`.csv`, `.tsv`) and, to read and convert, Excel's binary `.xlsb`. Hancom's
`.cell` and `.show` (Hancell 2014 on, Hanshow 2010 on) are OOXML inside and open as `.xlsx`/`.pptx`.
Use it instead of writing Python for documents.

What makes it different from rebuilding a file: **edits are partial**. `docu` changes only the
text, run, cell, paragraph or style you name and copies everything else through untouched — other
parts byte for byte, the XML it did not touch as it was written. Comments, tracked changes, macros,
charts, custom XML, unknown extensions all survive. So: edit the user's file in place; do not
re-create it.

`docu help` lists the commands; `docu help style` the formatting properties; `docu help
formulas` the spreadsheet functions.

## The loop: read, edit, check

```sh
docu read report.docx                 # every paragraph, table cell, header, footnote — with an address
docu find report.docx "2023"          # where a text occurs: p3[47:51] …the lazy dog in [2023].
docu replace report.docx 2023 2024    # in place; keeps each run's formatting
docu read report.docx p3 --runs       # check: the runs and their formatting
docu render report.docx -o check.png  # look at it (one PNG per page: check-1.png, check-2.png …)
```

1. **Read first.** `docu read FILE` prints the structure with addresses; pass addresses to see
   part of it (`docu read report.docx p3-8 t1`, `docu read book.xlsx 'Sales!A1:F20'`,
   `docu read deck.pptx s2`). `--runs` shows each run's formatting; `--json` gives the same as
   data; `docu text FILE` plain text; `docu info FILE` the format and counts.
2. **Edit with the narrowest command**: `replace` for text (it finds text across runs and keeps
   their formatting), `style ... --match TEXT` for the look of some words, `set` for a whole
   paragraph or cell, `insert`/`delete` for structure.
3. **Check**: read the address again; `render` and look at the page when the layout matters.
   `--dry-run` shows what an edit would do without writing; `--expect N` makes `replace` fail
   (and write nothing) unless it finds exactly N matches; `-o OUT` writes a copy instead.
4. **Addresses move** after `insert` and `delete` (p5 becomes p6). Read again before the next
   structural edit, or put the edits in one `batch` (each line sees the previous ones' result).

Every edit prints what it did (`replaced 3 occurrences in p3, p9, t1.r2.c1`) and `saved FILE`.
Errors say what was wrong and write nothing.

## Making more in a document's own style

Most new pages and paragraphs should look like ones the document already has. Read the style
first, then make the new content from the existing look — do not guess fonts, sizes and colors.

```sh
docu look deck.pptx                    # the style at a glance: slide size, theme colors and fonts,
                                       # layouts (which slides use them, their placeholders,
                                       # background), the text looks and shape looks most used, with where
docu look deck.pptx s4                 # one slide: every shape and paragraph with its look
docu find deck.pptx "CVE" --look       # where a text is, what it looks like there, the shape it is in
docu look report.docx                  # Word: page setup, the styles in use and what each looks
                                       # like, formatting on top of them; docu look report.docx p7
docu look book.xlsx                    # Excel: sheets, column widths, cell formats and their ranges
```

A look is printed as `docu style` properties — `font='Malgun Gothic' size=38pt bold color=tx2
align=center line=1.05` — the effective values, through placeholders, layouts, masters, the
theme and Word's styles, so what you read is what the page shows. `color=accent1`, `tx1`, `tx2`,
`bg1`, `bg2`, … are the theme's colors (the summary prints their values); `style` takes them too.
After `|` comes what `style` cannot set (a shape's geometry, shadow, gradient, insets): copy the
shape to get those. `r2 @13 "12%" bold` under a paragraph is a run that looks otherwise.

Then make the new things from the old ones:

```sh
docu slide deck.pptx dup 4                       # a page like slide 4 (after it), then set its text:
docu batch deck.pptx -e 'set s5.sh1 08' -e 'set s5.sh3 "Title line\nsecond line"' -e 'image s5.sh6 new.png'
docu new talk.pptx --like deck.pptx --slides 1,4,4,11   # a new deck: deck.pptx's theme, masters and
                                                 # layouts, copies of slides 1, 4, 4, 11 (in that order;
                                                 # no --slides: no slides). Unused pictures are left out.
docu slide deck.pptx add 3 --layout GRID         # a page from a layout (look shows the layouts)
docu copy deck.pptx s3.sh4-7 s12 x=17cm y=2.5cm  # shapes from another slide, as they look (a card and
                                                 # its texts; pictures, tables, charts too), moved together
docu textbox deck.pptx s12 "New caption" --like s4.sh9 x=2cm y=17cm   # a text box like that one
docu style deck.pptx s12.sh5 --like s4.sh3       # a shape (and each of its paragraphs) like another
docu style deck.pptx s12.sh5.p2 --like s4.sh3.p2 # a paragraph like another
docu insert report.docx p14 "Risks" --like p7    # Word: a paragraph in p7's style (and its formatting)
docu new memo.docx --like report.docx "Title"    # Word: styles, page setup, headers and footers, no text
docu style book.xlsx 'Q2!A1:F1' --like 'Q1!A1'   # Excel: the cells get A1's cell format, exactly
```

- Copying a placeholder (a title, a layout's text box) makes it a plain shape that keeps its
  position and its whole look, whatever the layout of the slide it goes on.
- `--like` takes the look of a paragraph (and its text), a shape (its fill, outline, body and first
  paragraph), a table cell, an Excel cell; in Word, a paragraph's style and the formatting on top
  of it. Properties after it override: `style FILE ADDR --like SRC color=accent2`.
- New lines `set` into a paragraph take the look most of its text has (a caption's text, not its
  leading `▲`); restyle a part with `--match`.
- Check the new page with `docu render FILE -o check.png --pages N` and look at it.

## Laying out with HTML and CSS

Placing shapes by coordinates is error-prone. Describe a page the way a web page is written —
flexbox, grid, padding, gaps — and `docu` lays it out as a browser does (its layout is checked
against Chromium's) and makes the document's own objects: shapes, text boxes, pictures and tables
on a slide; paragraphs, lists and tables in Word; cells in Excel. The reverse works too: slides,
Word documents and cell ranges come out as HTML and CSS to read and build on.

```sh
docu html deck.pptx s4                # slide 4 as HTML: a 1280×720-px <section class="slide">, each
                                      # shape absolutely placed (left/top/width/height px), its look as
                                      # CSS; repeated looks as classes named after the shapes (.card,
                                      # .card-title-text); the theme as variables
docu html deck.pptx --css             # the deck's style sheet alone (theme variables, classes)
docu html deck.pptx s4 -o s4.html     # to a file (pictures in s4_media/) — open it in a browser
docu layout page.html                 # where every box of a page goes (1280×720 px; W H to change)
docu insert deck.pptx s5 --html page.html      # the page laid out on slide 5 (the whole slide)
docu insert deck.pptx s5.sh2 --html part.html  # … in a shape's box (an empty placeholder makes way)
docu insert deck.pptx s5 --html part.html x=2cm y=4cm w=20cm h=10cm   # … in that region
docu set deck.pptx s5 --html s5.html   # replace the slide's shapes with the page's (html, edit, back)
docu insert report.docx p7 --html part.html     # Word: paragraphs, lists, tables after p7
docu insert book.xlsx 'Sheet1!B2' --html t.html # Excel: the page's tables from B2 on
```

A page for a slide:

```html
<style>
  body { padding: 120px 64px 48px; box-sizing: border-box; display: grid;
         grid-template-columns: repeat(3, 1fr); gap: 24px }
  .card { background: var(--bg1); border-radius: 12px; padding: 24px;
          box-shadow: 0 8px 24px rgba(15, 52, 66, .16); border-top: 6px solid var(--accent1);
          display: flex; flex-direction: column; gap: 8px }
  .card h3 { margin: 0; font-size: 24px; color: var(--tx2) }
  .card p  { margin: 0; font-size: 16px; line-height: 1.5; color: var(--accent6) }
  .tag { margin-top: auto; align-self: flex-start; padding: 4px 12px; border-radius: 999px;
         background: color-mix(in srgb, var(--accent1) 15%, white); color: var(--accent1) }
</style>
<h1 data-ph="title">Three things</h1>
<div class="card"><h3>Layout</h3><p>Flexbox and grid place the boxes.</p><span class="tag">flex</span></div>
<div class="card"><h3>Theme</h3><p>var(--accent1) stays the theme's color.</p><span class="tag">theme</span></div>
<div class="card" data-like="s3.sh4">A copy of that shape, with this text</div>
```

- **The page is the slide**: the body is the slide's area (1280 × 720 px on a 16:9 slide; 1 px =
  1/96 in; a shape or region given: its box); `html` and `body` are 100% high, with no margin.
  Text starts as PowerPoint's (18pt, the theme's body font, `tx1`); rem is 18pt.
- **The theme**: `var(--accent1)` … `var(--accent6)`, `--tx1 --bg1 --tx2 --bg2 --dk1 --lt1 --dk2
  --lt2 --hlink` are kept as the theme's colors (they change with the theme), lighter and darker
  ones as `color-mix(in srgb, var(--accent1) 20%, white)` (`black`); `var(--font-major)`,
  `var(--font-minor)` as the theme's fonts. `docu html FILE --css` prints their values.
- **What becomes what**: a box with a background, border or shadow → a shape (`border-radius` →
  rounded corners or an ellipse, a border on one side → a thin bar, `linear-gradient` → a gradient,
  `box-shadow`, `opacity`, `transform: rotate()`); text flowing down a box → one text box (padding →
  insets, margins → spacing, `line-height`, `text-align`, lists → bullets and numbers, `<b> <i> <u>
  <s> <sup> <sub> <a href>` and spans → runs); a filled box keeps its plain text inside its own
  shape (a card and its heading and text are one shape); `<img>` (files, `data:` URLs, the deck's own
  `ppt/media/…`), inline `<svg>` → pictures (`object-fit: cover` → cropped); `<table>` → a table.
- **Attributes**: `data-ph="title"` (`subtitle`, `body`, a placeholder idx) puts the element's text in
  the slide's placeholder (the layout's look; only CSS you set on it applies; it takes no room in
  the page); `data-like="s3.sh4"` makes the box a copy of that shape (its exact look, whatever CSS
  can't say) with the box's text; `data-group` groups the box's shapes; `id` or `data-name` names
  the shape (`s5.sh[hero]`; otherwise its first class and a number: `s5.sh[card 2]`). `docu html` marks the
  layout's own drawings `data-from="layout"` (left out when read back) and inherited backgrounds
  `data-bg-from`.
- **Several slides**: a page with two or more `<section class="slide" data-layout="GRID">` makes
  one slide of each (the first on the slide named, the rest new slides after it, in their layouts).
- **CSS that works**: selectors (type, `.class`, `#id`, `[attr]`, descendant, `>`, `+`, `~`,
  `:first-child`, `:last-child`, `:nth-child()`, `:not()`, `:is()`, `:has()`, `::before`/`::after`
  with `content`), the cascade with `!important`, nesting, custom properties and `var()`, `calc()`
  `min()` `max()` `clamp()`, px pt cm mm in em rem % vw vh; `display` block, inline, inline-block,
  flex, grid, table, list-item, none, contents; flexbox (direction, wrap, justify-content,
  align-items/self/content, gap, grow, shrink, basis, order); grid (template columns and rows with
  `fr`, `repeat(auto-fill, minmax())`, areas, spans, auto-flow); `position` relative, absolute,
  fixed with insets and `z-index`; margins (auto, collapsing), padding, borders, `box-sizing`,
  width/height/min/max, `aspect-ratio`; fonts (`font` shorthand, weight, style, size), `line-height`,
  `letter-spacing`, `text-indent`, `text-transform`, `text-decoration`, `white-space`, `word-break:
  keep-all` (Korean words whole), `vertical-align`; backgrounds (colors, gradients, `url()`),
  `border-radius`, `box-shadow`, `text-shadow`, `opacity`, `transform`, `object-fit`, `@media`.
  Not: floats wrapping text around them, web fonts, animations, filters, JavaScript.
- **Check**: `docu layout page.html` shows each box before you insert; `insert --html` prints each
  shape it made with its address and box; `docu render deck.pptx -o check.png --pages 5`.
- **Reuse a slide**: `docu html deck.pptx s4 > s4.html`, change the text or the grid, then `docu set
  deck.pptx s9 --html s4.html` (or `insert` onto a new slide): the classes and variables are the deck's.
- **Word**: `<h1>`–`<h6>` take the document's Heading styles, `class="Quote"` (any Word style's id
  or name) that style, `<ul>`/`<ol>` Word lists, tables Word tables (colspan, rowspan, cell colors,
  borders, widths across the text width, header rows), pictures inline, `break-before: page` a page
  break; what the page's CSS sets is direct formatting over the style, the rest is the style's.
  `docu html report.docx [p3-20]` writes the body with each Word style as a class.
- **Excel**: values as typed (numbers, dates, `=formulas` in the sheet's own addresses), formats
  from CSS (font, color, `background` → fill, borders, alignment), `data-numfmt="#,##0"`,
  colspan/rowspan → merged cells, column widths from the layout. `docu html book.xlsx
  'Sheet1!A1:F20'` (no range: the first sheet's used range) writes the cells with their formats.

## Addresses

| | |
|---|---|
| Word | `p3` (paragraph 3 of the body), `p3-7`, `p3[2:9]` (characters 2..8 of p3), `t1` (table 1), `t1.r2`, `t1.r2.c3`, `t1.r2.c3.p2`, `hdr1.p1` / `ftr1.p1` (headers, footers), `fn2.p1` (footnote 2), `en1` (endnotes), `cmt0` (comment 0), `body` |
| Excel | `Sheet1!B3`, `B3` (first sheet), `'My sheet'!A1:C9`, `Sheet1!B:B` (columns), `Sheet1!3:5` (rows), `Sheet1` (its used range) |
| PowerPoint | `s2` (slide 2), `s2.sh3` (shape 3), `s2.sh3.p1` (its paragraph 1), `s2.sh3.sh1` (in a group), `s2.sh3.r1.c2` (table cell), `s2.notes`, `s2.sh[Title 1]` (a shape by name) |
| .doc | `p3`, `hdr.p1` (headers and footers), `fn.p1`, `en.p1`, `txbx.p2` (text boxes), `cmt.p1` |
| .ppt | `s1.sh2.p1`, `s1.notes`, `s1.text` |
| .xls | as Excel |
| .odt / .ods / .odp | as Word / Excel / PowerPoint (comments `cmt1`, endnotes `en1`) |
| .rtf | as Word: `p3`, `p3[2:9]`, `t1.r2.c3`, `hdr1.p1`, `ftr1.p1`, `fn1.p1` |
| .csv, .tsv | one sheet named after the file: `B3`, `data!A1:C9`, `3:5`, `C:C` |
| .hwp, .hwpx | as Word: `p3`, `p3[2:9]`, `t1.r2.c3`, `t1.r2.c3.p2`, `hdr1.p1`, `ftr1.p1`, `fn1.p1`, `en1.p1`; form fields `field[성명]`, `field[성명#2]` |

Text in `read` output: `\n` is a line break inside a paragraph, `\t` a tab, `[^fn1]` a footnote
reference, `[image]`, `[chart]`, `[text box]` objects. Text you pass: `\t` is a tab. When you set
**one paragraph**, `\n` is a line break and a blank line (`\n\n`) starts another paragraph; when you
**insert**, or set a whole shape, cell or notes, each line becomes a paragraph.

## Editing

```sh
docu replace FILE OLD NEW [--in ADDR] [--nth N] [--expect N] [-i] [-w] [--regex]
docu set FILE ADDR TEXT
docu style FILE ADDR PROP... [--match TEXT [--nth N]]
docu insert FILE ADDR TEXT [PROP...] [--before]
docu delete FILE ADDR...
docu table FILE ADDR "a|b|c;1|2|3" [--header]       # Word: a table after paragraph ADDR (or a CSV file)
docu image FILE ADDR picture.png [w=8cm] [alt=...]   # Word paragraph, slide, or cell
docu batch FILE script.txt                           # or: docu batch FILE -e 'replace a b' -e 'style p1 bold'
```

- `replace` works everywhere text is: body, tables, headers, footers, footnotes, text boxes,
  slides, notes, a workbook's cells (`--formulas` to replace in formulas too). Comments are
  left alone unless you name them: `--in cmt0` (`--in cmt` in a .doc).
  `--regex` takes Rust regex syntax; `$1` in NEW is a group. `-i` ignores case, `-w` matches
  whole words. `--in p3-9` (or `--in Sheet2`, `--in s4`) limits it.
- `style` properties (`docu help style`; `docu look FILE ADDR` prints a thing's in this form):
  - characters: `bold italic underline[=double|wave|none] strike color=red|#C00000 size=14pt
    font=NAME "font.ea=맑은 고딕" highlight=yellow bg=#FFF2CC super sub caps link=URL clear`
  - paragraphs: `align=center|right|justify style="Heading 1" indent=1cm indent.first=0.5cm
    before=6pt after=12pt line=1.5|exact:14pt keepnext pagebreak list=bullet|number|none level=2`
  - cells and shapes: `fill=#DDEBF7 numfmt="#,##0.00" valign=middle wrap border="single 1pt black"
    border.bottom=... colwidth=18 rowheight=24pt x= y= w= h= rotate=90 line=COLOR name= alt=`
  - colors: `#C00000`, `red`, or the theme's `accent1` … `accent6`, `tx1`, `tx2`, `bg1`, `bg2`
    (PowerPoint keeps them as theme colors; Word and Excel get the theme's value)
  - `=false` turns a flag off (`bold=false`); lengths take `pt cm mm in`.
  - `--match "lazy dog"` styles only that text (every occurrence in ADDR, or `--nth 2`);
    `p3[4:9]` styles characters 4..8.
- `insert` adds paragraphs after ADDR (before with `--before`) with ADDR's paragraph look (after a
  heading, Word's next style: Normal; inside a list, the list continues — `list=none` to leave
  it). Properties after the text style the new paragraphs: `docu insert f.docx p2 "Risks" style="Heading 2"`.
  A row address inserts rows: `docu insert f.docx t1.r2 "a|b|c"`, `docu insert book.xlsx
  'Sales!5:5' "x|1|2"` (rows after row 5; `--count 3` for more), columns with `Sales!C:C`.
- `delete` removes paragraphs, character ranges (`p3[0:6]`), tables, rows, shapes, slides, sheet
  rows/columns (`Sales!4:6`, `Sales!C:C`), cell contents (`Sales!B3:B9`).

## Excel

```sh
docu read book.xlsx 'Sales!A1:F12'           # values as shown, {=formula}, {value=raw}
docu set book.xlsx 'Sales!B3' 1250           # numbers, TRUE/FALSE, 2024-10-16 (a date), text
docu set book.xlsx 'Sales!D3' '=SUM(B3:C3)'  # a formula
docu set book.xlsx 'Sales!A1' 'Item|Q1|Q2;Rent|300|310'   # a block from A1: | between cells, ; between rows
docu style book.xlsx 'Sales!B2:D9' numfmt='#,##0' bold fill=#DDEBF7
docu style book.xlsx 'Sales!A:A' colwidth=24
docu sheet book.xlsx list|add NAME|rename OLD NEW|delete NAME|hide NAME|show NAME
```

- **Formulas are recalculated on save**: every cell that depends on what you changed gets its new
  value written into the file, so readers that do not calculate (and `docu read`) see the right
  numbers; Excel also recalculates on open. `docu recalc FILE` recalculates everything.
  Around 200 functions are known (`docu help formulas`); a formula using another keeps its old
  cached value and `docu` warns.
- Inserting or deleting rows and columns moves formulas, merged cells, conditional formats, data
  validation, defined names, tables, charts' ranges and pictures as Excel does.
- Number formats show as Excel shows them (`1,250.00`, `25.6%`, `2024-10-16`); `{value=...}` is
  the stored number.

## PowerPoint

```sh
docu read deck.pptx s2                       # shapes: placeholder type, name, box (x,y w×h cm)
docu look deck.pptx s2                       # and what each looks like (fill, fonts, colors …)
docu set deck.pptx s2.sh2 "First point
Second point"                                # a whole body: one paragraph per line
docu style deck.pptx s2.sh2.p2 level=2       # indent a bullet
docu slide deck.pptx add --layout "Title and Content" --title "Next steps"   # after the last
docu slide deck.pptx add 3 --layout "Title Only"   # after slide 3
docu slide deck.pptx dup 2 | delete 4 | move 5 2 | hide 3 | list
docu textbox deck.pptx s3 "Draft" x=2cm y=1cm w=6cm h=1.5cm size=24pt color=red
docu image deck.pptx s3 chart.png x=15cm y=4cm w=12cm   # a picture; on a picture shape: replace it
docu set deck.pptx s2.notes "Speaker notes here"
```

New slides take their layout's placeholders; fill them with `set s4.sh1 ...`, `set s4.sh2 ...`
(read the slide to see which is which).

## Charts

```sh
docu chart deck.pptx s3.sh4                  # kind, title, categories, series and the cells they read
docu chart deck.pptx s3.sh4 data "Quarter|Sales|Cost;Q1|8|5;Q2|3|2;Q3|9|4"
docu chart deck.pptx s3.sh4 title "Sales and cost"     # or: title none
docu chart report.docx p12                   # Word: the paragraph holding the chart
docu chart book.xlsx Dashboard --nth 2       # Excel: a sheet's charts, in order
```

`data` takes a table: the first row names the series (its first cell is the categories'
heading), each other row is a category and its values — the same table `docu chart` prints on
its `data:` line, so read it, change it, give it back. Series are added or removed to match (a
new one looks like the last). The chart's embedded data sheet (what PowerPoint's and Word's *Edit
Data* opens) is rewritten to match. In a workbook a chart shows cells: change them with `docu
set`, and its cached values follow on save; `docu chart` shows which cells it reads.

## Word specifics

- Lists: `style FILE p4-7 list=bullet` (or `number`; `level=2` nests), `list=none` ends one.
- Headings: `style=Heading1` or the style's name, `"Heading 1"` (`docu read` shows each
  paragraph's style in brackets).
- Tables: `docu table FILE p5 "Item|Cost;Servers|20k" --header`; `style FILE t1.r1 fill=#DDEBF7
  bold`; `insert FILE t1.r3 "Travel|5k"` adds a row like row 3.
- Pictures: `docu image FILE p3 photo.jpg w=10cm align=center` (a new paragraph after p3);
  `docu image FILE p8 new.png --replace` swaps the picture in p8, keeping its width.
- Tracked changes: `read` shows the text as it reads with changes accepted; edits are not tracked.

## The old formats (.doc, .xls, .ppt)

They are edited in place in their own binary format: `replace`, `set`, `style` (characters:
bold, italic, underline, size, color, highlight …), `insert` and `delete` of paragraphs in .doc;
`set`/`replace`/`delete` of cells (formulas recalculated) in .xls; `replace`, `set`, character
`style` and `delete` in .ppt. For anything more (tables, pictures, new slides, rows), convert and
work on the new file:

```sh
docu convert old.doc new.docx      # also xls → xlsx, ppt → pptx
```

## OpenDocument (.odt, .ods, .odp)

LibreOffice's and other ODF files are edited in part as Office files are: only the XML part an
edit goes to changes (`content.xml`, or `styles.xml` for a header), and in it only what the edit
names; a new look is an automatic style derived from the one in place.

```sh
docu read report.odt                  # p1 [Title] … t1 (table) … hdr1 / ftr1 / fn1 / cmt1 stories
docu replace report.odt 2023 2024     # body, tables, lists, text boxes, headers, notes
docu style report.odt p3 bold color=#C00000 --match "net profit"
docu style report.odt p2 style="Heading 2"      # a heading's style makes it a heading (text:h)
docu insert report.odt p7 "Next item"           # in a list: a new list item
docu table report.odt p5 "Item|Cost;Rent|300" --header
docu set book.ods 'Sheet1!B2' 1500              # formulas recalculated, shown text by the cells' number styles
docu set book.ods 'Sheet1!D2' '=SUM(B2:C2)'     # Excel's syntax here; OpenFormula in the file
docu style book.ods 'Sheet1!B2:D9' numfmt='#,##0' fill=#DDEBF7 bold
docu sheet book.ods list|add|rename|delete|hide|show
docu set deck.odp s2.sh2 "First
Second"                                          # a shape's text, one paragraph (list item) per line
docu slide deck.odp list|dup N|delete N|move N TO
docu convert report.odt report.docx              # ods → xlsx, odp → pptx; rendering goes this way too
```

Not yet in ODF itself (convert to the Office format for them): inserting or deleting sheet rows
and columns, pictures, charts, adding or hiding slides, comments' and tracked changes' editing.

## RTF, CSV, XLSB

```sh
docu read letter.rtf                         # p1 …, tables t1.r2.c3, hdr1, ftr1, fn1
docu replace letter.rtf 2025 2026            # only those bytes of the file change
docu style letter.rtf p2 bold --match "중요"  # a group {\b …} around the text
docu insert letter.rtf p3 "새 문단"            # with p3's look
docu convert letter.rtf letter.docx          # rendering goes this way too
docu read data.csv                           # data!A1 … (the sheet is named after the file)
docu set data.csv C2 3100                    # other rows stay as written; UTF-8 (BOM) or CP949 kept
docu insert data.csv 3:3 "이영희|기획|3800"   # rows (and columns: C:C); delete 4:4, B:B
docu convert data.csv data.xlsx              # numbers typed; a leading = stays text
docu read book.xlsb                          # values, formulas, formats; not edited in place:
docu convert book.xlsb book.xlsx             # convert, then edit the .xlsx
```

A CSV has no formatting (`style` says so); RTF lists' numbers, comments and shapes are kept in the
file but not shown or edited.

## Hangul documents (.hwp, .hwpx)

`docu` works on Hangul's files through rhwp (an HWP/HWPX engine): the paragraphs of the body in
order (those in table cells and text boxes too, with `<t1.r2.c3>` or `<text box>` after the
address), tables, headers and footers (`hdr1`, `ftr1`), footnotes and endnotes (`fn1`, `en1`).

```sh
docu read 보고서.hwp                         # p1 [바탕글]: …   t1 (table) …   field[성명] <p7>: …
docu replace 보고서.hwp 2025년 2026년         # body, cells, headers, notes; keeps each run's look
docu set 보고서.hwp t1.r2.c3 "첫 줄
둘째 줄"                                     # a cell: one paragraph per line
docu set 보고서.hwp 'field[성명]' 홍길동        # a click-here field (누름틀)
docu style 보고서.hwp p3 bold color=#C00000 size=14pt --match "핵심"
docu style 보고서.hwp p3 align=center line=1.6 before=6pt
docu insert 보고서.hwp p3 "새 문단"            # after p3, with its look
docu insert 보고서.hwp t1.r2 "가|나|다"         # a table row after row 2
docu table 보고서.hwp p5 "항목|금액;인건비|300" --header
docu image 보고서.hwp p2 도장.png w=2cm
docu render 보고서.hwp -o check.png           # rhwp's layout: lines and pages break as in Hangul
docu convert 보고서.hwp 보고서.hwpx            # and back; also .pdf .png .svg .md .txt .json
docu new 공문.hwpx "제목" "본문"               # an empty A4 document with Hangul's styles
```

- An edit lays out what it changed again, as Hangul's editor does, and the file is written in its
  own format (`.hwp` stays HWP 5, `.hwpx` OWPML). Unlike the Office formats, a Hangul document is
  written anew by rhwp from what it read: in a `.hwp` every stream but the document's body and
  DocInfo comes through byte for byte; in a `.hwpx` the XML parts are written again (same content,
  not the same bytes).
- Form fields: `docu read FILE` lists them after the paragraphs as `field[NAME] <p7>: value`; a
  paragraph holding fields shows `{fields=NAME,...}`. Repeated names: `field[NAME#2]` for the
  second. `docu read FILE 'field[NAME]'` shows only those.
- Styles: characters (`bold italic underline strike color size font super sub highlight`),
  paragraphs (`align indent indent.first before after line keepnext pagebreak`). Hangul's named
  styles (바탕글, 개요 1, …) show in brackets; they are not switched yet.
- Old Hangul (옛한글) characters stored in Hangul's private-use area show as Unicode jamo.
- A distribution document (배포용 문서) is read and rendered but not edited; password-protected
  and DRM-protected files are refused. HWP 3 files are saved as HWP 5, as Hangul does.
- Not (yet): editing tables inside headers or notes (they are listed, `{read-only}`), memos,
  equations, charts' data, changing cell borders and fills.

## Making documents

```sh
docu new report.docx "Quarterly Plan"            # styles Title, Heading 1-4, List Paragraph, Table Grid…
docu style report.docx p1 style=Title
docu insert report.docx p1 "Goals" style="Heading 1"
docu insert report.docx p2 "Ship 2.0
Hire two engineers" list=bullet
docu new book.xlsx && docu set book.xlsx A1 "Item|Qty|Price;Apple|3|1.5"
docu new deck.pptx "Launch Review" "October 2026"   # 16:9, a title slide; layouts: Title Slide,
                                                    # Title and Content, Section Header,
                                                    # Two Content, Title Only, Blank
```

`docu new` refuses to overwrite a file (`--force` replaces it).

## Rendering and converting

```sh
docu render report.docx -o report.pdf
docu render deck.pptx -o slides.png --pages 2-4 --ppi 96    # slides-2.png … (or 'p{p}.png')
docu render book.xlsx -o sheets.png                          # one page per sheet with content
docu render deck.pptx -o deck.html     # one file for a browser: the pages as they look, from any format
docu convert report.docx report.md     # Markdown (headings, lists, tables); also .txt .json
docu convert book.xlsx sales.csv --sheet Sales
```

Rendering lays the document out the way Office does — fonts, spacing, tables, headers and footers,
footnotes, lists, shapes, pictures, charts — with metric-compatible fonts when Office's are not
there (Carlito for Calibri, Caladea for Cambria, Liberation for Arial/Times New Roman/Courier New,
Nanum for Korean), so line breaks fall where Office puts them. Look at the PNGs to check layout;
do not promise pixel-identical output to Office. Warnings name what was not drawn exactly.

`render -o OUT.html` is for people to look at: every page drawn as in the PDF, pictures inside the
file, its text selectable and searchable, page N at `OUT.html#pN`, each page a sheet when printed.
To change a slide or a page as HTML, use `docu html` (above) instead.

### When a render shows something `read` or `find` does not

The file is fine; look at what the text is before searching its XML:

- `layout[NAME].sh2.p1 … (shows on s3-4)`: a layout (or `master`) draws it on those slides. `read`
  lists such text after the slides, `find` with the matches; change it, for all its slides, with
  `docu replace FILE OLD NEW --in 'layout[NAME]'`.
- `{field=slide number}`, `{field=date, drawn as …}`, Word's `{field=PAGE}`: worked out when the page is
  drawn. `replace` leaves fields as they are and says so; `set ADDR TEXT` puts text in their place.
- `{hidden}`, `{off the slide}`: in the file, not drawn.
- Words in a picture (a screenshot, a logo) are not text: `find` cannot see them; `docu image FILE
  s4.sh6 NEW.png` swaps the picture. A picture's `{alt=…}` is not drawn.
- Each line of a title is often its own paragraph: search for one line's words.
- An old image: `render` names the files it wrote (`slides-04.png`) — open those.

## Pitfalls

- Quote addresses with `!` or spaces for the shell: `'Sales!B3'`, `'s2.sh[Title 1]'`.
- `set` replaces the whole text of its target — for part of a paragraph use `replace` or
  `p3[a:b]`; `set` on a cell range writes the block starting at its first cell.
- A replace that finds nothing fails and writes nothing; check with `docu find` first.
- `replace` does not touch formulas unless `--formulas`; numbers in cells are numbers, not text
  (`set` them).
- Merged cells are addressed by their top-left cell.
- Files with a password (encrypted) cannot be opened.
- Hangul addresses count paragraphs in cells too (like Word's): `p12` may be in `t1`; read first.

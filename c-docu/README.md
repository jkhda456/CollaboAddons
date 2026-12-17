# c-docu add-on

`docu` (also `c-docu`, `collabo-docu`) in the sandbox: office documents on the command line, written for
agents so that they do not reach for Python to change a Word, Excel, PowerPoint or Hangul file. It
reads, edits, creates, converts and renders `.docx`, `.xlsx`, `.pptx` (and their template and macro
variants), the older binary `.doc`, `.xls`, `.ppt`, OpenDocument's `.odt`, `.ods`, `.odp` (and their
templates and flat XML forms), Hangul's `.hwp` and `.hwpx` (through rhwp, below), `.rtf`, and
delimited text (`.csv`, `.tsv`); Excel's binary `.xlsb` is read and converted.

The point is **partial editing**. `docu` does not load a document into a model and write a new
file from it: it changes the text, run, cell, paragraph, style or record an edit names and copies
everything else through as it was — the other parts of a package byte for byte (their compressed
bytes), the XML it did not touch as it was written (attribute order, prefixes, whitespace,
unknown elements and extensions), the records of a binary file it did not change. Comments,
tracked changes, macros, charts, custom XML, signatures' other parts survive an edit.

```
$ docu read report.docx p3 --runs
p3: The quick brown fox jumps over the lazy dog in 2023.
    r1 @0 "The "
    r2 @4 "quick" bold
    r3 @9 " brown fox jumps over the lazy dog in 2023."
$ docu replace report.docx 2023 2024
replaced 8 occurrences in p1, p3, p6, p8, p16, p18, hdr1.p1, fn1.p1
saved report.docx
$ docu style report.docx p3 bold color=#C00000 --match "lazy dog"
styled p3
saved report.docx
$ docu set book.xlsx 'Summary!B2' 1500        # dependent formulas recalculated on save
$ docu render deck.pptx -o slides.png         # slides-1.png, slides-2.png
$ docu render deck.pptx -o deck.html          # one file for a browser: the pages as they look
$ docu look deck.pptx s4.sh3                  # what it looks like, as style properties
  s4.sh3 <title 104> {name=Text 1} {box=1.9,7.8 11.1x3.7cm}
      look: fill=none valign=top  | inset=0,0,0,0pt
    s4.sh3.p1: LLM 서버 상태,
        look: line=1.05 font='Malgun Gothic' size=38pt bold color=tx1
$ docu new talk.pptx --like deck.pptx --slides 1,4,4,11   # a deck from another deck's design
$ docu copy talk.pptx s3.sh4-7 s2 x=17cm y=2.5cm           # shapes as they look, onto a slide
$ docu html deck.pptx s3 > s3.html            # a slide as HTML/CSS: shapes placed, looks as classes
$ docu insert talk.pptx s4 --html cards.html  # a page laid out (flexbox, grid) into shapes
s4.sh2: placeholder "Three things"
s4.sh3 card 1: text "Layout / Flexbox and grid place the boxes." at 1.7,4.0cm 9.7x13.6cm
s4.sh4 card 1 top: border at 1.7,4.0cm 9.7x0.2cm
…
```

| In the guest | What |
|---|---|
| `/usr/bin/docu`, `/usr/bin/c-docu`, `/usr/bin/collabo-docu` | the program, one binary under three names (51 MB of wasm; rhwp is 17 MB of it) |
| `/usr/share/docu/fonts` | fonts for rendering: metric-compatible stand-ins for Office's (Carlito for Calibri, Caladea for Cambria, Liberation Sans/Serif/Mono for Arial, Times New Roman, Courier New), Nanum Gothic and Myeongjo (Korean), Droid Sans Fallback (Chinese characters — Hanja, Kanji, Hanzi — and kana), DejaVu Sans and Mono |
| `/usr/share/doc/docu/AGENTS.md` | the guide for agents: the read–edit–check loop, addresses, every command, per-format notes, pitfalls |
| `/etc/codex/skills/office-docs/SKILL.md`, `/root/.agent/skills/office-docs/SKILL.md`, `/root/.claude/skills/office-docs/SKILL.md` | the guide as a skill, for Codex, agent and Claude Code |

The add-on is 75 MB, so the runtime does not come with it (`addons/README.md`): the launcher's setup
wizard proposes to download it, `./launcher --addons get c-docu` does.

## Turning it on

```json
"addons": {"c-docu": true}
```

or `--addon c-docu` on the engine's command line, `./launcher --addons enable c-docu` in a runtime. It
has no settings. Documents in a mounted folder (`--mount`) are edited where they are.

## What it does

`docu help` has the reference; the guide (`share/doc/AGENTS.md`) the details.

- **read**: `info`, `read [ADDR...] [--runs] [--json]` (every paragraph, cell, shape, header,
  footnote, comment with its address), `text`, `find` (`--look`: what the text looks like there).
- **style**: `look` (`.pptx`, `.docx`, `.xlsx`) — with no address the file's style at a glance
  (theme colors and fonts; a deck's layouts with the slides using them, their placeholders and
  backgrounds; the text and shape looks most used; Word's styles in use and the formatting on top
  of them; cell formats and their ranges, column widths), with addresses each thing's effective look
  (through placeholders, layouts, masters, the theme, Word's style chain) as `style` properties.
- **edit in place**: `replace` (text across runs, keeping their formatting; regex, case, whole
  word, `--in`, `--nth`, `--expect`), `set`, `style` (characters, paragraphs, cells, shapes;
  `--match` for part of a paragraph), `insert` (paragraphs, table rows, sheet rows/columns),
  `delete`, `table`, `image` (insert or replace pictures), `chart` (a chart's data and title;
  the embedded data sheet kept in step; a workbook's charts follow its cells), `textbox`, `slide`
  (add/dup/delete/move/hide), `sheet` (add/rename/delete/hide), `recalc`, `batch`.
- **HTML and CSS**: `insert --html` lays a page out as a browser does (its own CSS engine: the
  cascade, selectors, custom properties, `calc()`, units; block flow with margin collapsing,
  flexbox, grid, absolute positioning and tables through Taffy; lines broken with the fonts'
  metrics) and makes it the document's objects — shapes, text boxes, pictures, tables and groups on
  a slide (theme colors and fonts kept as the theme's, `data-ph` placeholders, `data-like` copies of
  shapes, several sections as several slides), Word paragraphs in the document's styles with lists,
  tables and pictures, or a sheet's cells with their formats and merges; `set --html` replaces a
  slide's shapes; `html` writes slides (shapes placed absolutely, layout drawings, looks as classes
  named after the shapes, the theme as variables), a Word body (styles as classes) or a cell range
  as HTML and CSS; `layout` shows where a page's boxes go.
- **make**: `new` (docx with Word's usual styles and lists, xlsx, pptx with a theme, master and
  six layouts; `--like OTHER` a deck with another's theme, masters, layouts and the slides
  `--slides` names, or a document with another's styles, page setup, headers and footers), `copy`
  (shapes onto a slide as they look: placeholders made plain shapes with their look written on
  them, group members in slide coordinates, pictures, links and charts related from the new
  slide), `--like ADDR` on `style`, `insert` and `textbox` (one thing's look given to another;
  Excel cells get the cell format itself), `convert` (doc → docx, xls → xlsx, ppt → pptx; any → PDF, PNG, SVG, HTML,
  Markdown, text, CSV, JSON), `render` (PDF, PNG, SVG, HTML).

Addresses: Word `p3`, `p3[2:9]`, `t1.r2.c3`, `hdr1.p1`, `fn1.p1`, `cmt0`; Excel `Sheet1!B3`,
`Sheet1!A1:C9`, `Sheet1!3:5`, `Sheet1!B:B`; PowerPoint `s2.sh3.p1`, `s2.sh3.r1.c2`,
`s2.sh[Title 1]`, `s2.notes`; `.doc` stories `hdr.p1`, `fn.p1`, `txbx.p2`.

## How it works

One Rust crate (`src/`, about 55,000 lines), no Office or LibreOffice code:

| | |
|---|---|
| `zip.rs`, `opc.rs`, `xml.rs` | the package: zip entries copied raw unless changed; parts, relationships, content types; a lossless XML tree (each element keeps its source text until changed; namespaces resolved, Strict OOXML read as Transitional) |
| `text.rs` | text across runs (Word, DrawingML and SpreadsheetML rich text share it): segments, finding and replacing over run boundaries, splitting runs to style part of one, keeping `xml:space` right |
| `docx.rs` | Word: stories (body, headers, footers, footnotes, endnotes, comments, text boxes and their `mc:Fallback` copies), addresses, edits, tables, lists (numbering definitions reused or made), styles' next style |
| `xlsx.rs`, `xlsx_ops.rs`, `formula.rs`, `numfmt.rs` | Excel: cells, shared strings (forked when a shared one changes), styles (cell formats derived and shared), number formats as Excel shows them, a formula parser and evaluator (~200 functions) that recalculates what an edit changes and writes the cached values; rows/columns inserted and deleted with every reference moved (formulas, names, merges, conditional formats, validation, tables, drawings, charts) |
| `pptx.rs`, `dml.rs` | PowerPoint: shapes, groups, tables, placeholders inherited from layouts and masters, slides added from layouts, duplicated, moved, deleted (with the pictures and charts only they used), kept and reordered for `new --like`; shapes pasted from other slides (new ids, their relationships brought along); theme colors written as theme colors |
| `chart_edit.rs` | charts' data: series, categories and the cells they read; new data written into the cached values and the embedded workbook (and its table), series added and removed; a workbook's charts brought up to date with its cells on save |
| `emf.rs` | Windows metafiles (EMF, WMF) as SVG for rendering: a GDI player (objects, saved states, window/viewport and world transforms, map modes) drawing lines, shapes, polygons, Béziers, paths, text (with the fonts' character sets: Shift-JIS, CP949, GBK, Big5, …) and bitmaps; EMF+ records skipped (dual files' GDI records are drawn) |
| `picture.rs`, `blank.rs` | pictures (PNG, JPEG, GIF, BMP, TIFF, EMF, WMF sizes and resolutions) inserted or swapped; new documents |
| `cfb.rs` | OLE2 compound files: read, and written back keeping every stream and directory entry |
| `word97.rs`, `word97_docx.rs` | `.doc`: the piece table; edits written as Word's own fast saves (new text and formatting pages appended, the piece table rewritten, every story's positions moved); character and paragraph properties, styles, lists, sections, tables, headers, footnotes and pictures read for conversion |
| `xls.rs`, `biff.rs`, `convert.rs` | `.xls`: BIFF8 records, the shared string table and cell blocks rebuilt, formulas decompiled, compiled and recalculated; conversion to `.xlsx` |
| `ppt.rs`, `ppt_pptx.rs` | `.ppt`: the record tree, persist directory and user edits remapped on save, text and its style runs edited; conversion to `.pptx` (shapes, pictures, text with the masters' styles) |
| `odf.rs`, `odt.rs`, `ods.rs`, `odp.rs` | OpenDocument: the package (zip or flat XML); paragraphs' mixed content edited in place (text directly in the paragraph and in spans, `text:s` spaces, tabs, breaks, fields; what is written encoded as ODF keeps whitespace); a look as an automatic style derived from the one in place and reused when equal; tables' repeated rows and cells split only where written; OpenFormula to and from Excel's syntax for the evaluator, number styles to and from format codes for the shown text; text (body, lists, tables, sections, text boxes, page styles' headers and footers, notes, comments), spreadsheets (cells, formulas, styles, sheets), presentations (slides, shapes, groups, tables, notes) |
| `odt/to_docx.rs`, `ods/to_xlsx.rs`, `odp/to_pptx.rs` | OpenDocument as Office files, for `convert` and rendering: styles resolved into direct formatting, lists' numbering, tables with merges, pictures, notes, page size and margins, headers and footers; cells' fonts, fills, borders, formats, widths; slides' shapes where they are, bullets, tables, pictures |
| `rtf.rs`, `rtf/to_docx.rs` | RTF: tokens with their bytes; each character knows the bytes it came from (text, `\'hh` in the font's or document's code page, `\uN` and its fallback); edits splice only those, new text written as RTF wants it, looks as groups, a paragraph's look undone after its mark; headers, footers, footnotes, tables; conversion to `.docx` |
| `csv.rs` | delimited text as a one-sheet workbook: rows parsed with their source text, untouched rows written back as they were; delimiter sniffed, line ends, BOM and CP949 kept |
| `xlsb.rs` | Excel's binary workbooks: BIFF12 records (cells, shared strings, formats, fonts, fills, merges, widths), formulas' tokens written out (shared and array formulas, 3-D references, names); conversion to `.xlsx` |
| `hwp.rs`, `render/hwp.rs` | Hangul documents through [rhwp](https://github.com/edwardkim/rhwp) 0.9.1 (MIT), an HWP/HWPX engine in Rust: its model read into docu's addresses (body paragraphs in document order with those of cells, text boxes and captions; tables; headers, footers, footnotes, endnotes as stories; click-here fields as `field[NAME]`), edits through its editing calls (which lay out again what changed, as Hangul's editor does), the file written by its serializer in its own format; pages drawn by its layout as SVG, PNG through resvg with docu's fonts, PDF through its svg2pdf |
| `render/look.rs` | looks: the renderer's style chains (PowerPoint's list styles through the presentation's defaults, master text styles, master and layout placeholders, the shape; Word's document defaults, table, paragraph, numbering and character styles) said as `style` properties; slides' backgrounds, shapes' fills, outlines, effects and bodies; summaries grouped by look; standalone copies of shapes (placeholders baked) for `copy` and `--like` |
| `web/` | HTML and CSS: a forgiving HTML parser (implied end tags and `<html>`/`<body>`, entities, raw `<style>`, inline `<svg>`), CSS tokens, rules, `@media`, nesting and selectors with specificity, the cascade over a browser's style sheet (after WebKit's `html.css`), the document's theme sheet and the page's, computed values (custom properties, `calc()`, units, shorthands, all CSS color forms, theme colors kept as references); boxes laid out by [Taffy](https://github.com/DioxusLabs/taffy) 0.16 (MIT: block, flexbox, grid, absolute positioning) with inline text broken into lines by the fonts docu renders with (Chinese, Japanese and Korean breaks, `keep-all`), tables as grids of cells; the layout made into slide shapes (`to_pptx.rs`), Word paragraphs and tables (`to_docx.rs`) or cells (`to_xlsx.rs`). The layout is checked against Chromium's on three pages (67 boxes, within 1.5 px) |
| `render/html_out.rs` | slides, Word bodies and cell ranges as HTML and CSS: shapes absolutely placed through groups, layouts and masters, their looks (fills, gradients, outlines, rounded corners, shadows, geometry as `clip-path`, text bodies as padding and paragraphs, bullets as nested lists) as CSS, repeated looks as classes |
| `render/page_html.rs` | `render -o OUT.html`, from every format: each page as inline SVG (Typst's, rhwp's for Hangul) with its text over it, transparent, to select and search; letters, clips and pictures defined once for all pages; links; no scripts (a content security policy); a sheet per page in print |
| `render/` | rendering: the document as Typst source, laid out and drawn by the Typst library (0.15.1, as in the typst add-on): Word's line metrics (OS/2 ascent and descent), spacing, tabs, lists, tables, headers and footers, footnotes, floating shapes; PowerPoint's placeholders, text styles, autofit, preset shapes (LibreOffice's `presetShapeDefinitions.xml`); Excel's column widths, number formats, fills, borders, merges; charts (bar, column, line, area, pie, doughnut, scatter, radar, combinations; Excel's axis scaling); `.doc`/`.xls`/`.ppt` through their conversions |

## How it is built

`build.sh` (stages, each skipped when up to date; `FORCE=fetch,fonts,src,host,cross,cpio`,
`JOBS=N`; `HOST=1` also builds docu natively for the checks, `ONLY_HOST=1` only that, `TEST=1`
runs the unit tests natively):

- **fetch** — what `sources.lock` names (fonts, LibreOffice's preset shape definitions), checked
  by sha256, into `build/dl`.
- **fonts** — `build/fonts` from the downloads.
- **src** — the crate copied to `build/src`; crates whose `wasm32` cfgs mean "a browser" narrowed
  to wasm that is not Linux (parking_lot_core, time, chrono's clock, rhwp's canvas and font
  loading) and `patches/crates` applied (fontdb reads font files instead of mapping them: the guest
  has no `mmap`; rhwp downloads no web fonts, so it links no HTTP client and no ring, and prints
  its layout diagnostics only with `DOCU_RHWP_DEBUG` set; rhwp-svg2pdf hashes lengths as 64-bit
  numbers, so a PDF's font subsets are named in the guest as natively), through `[patch.crates-io]`.
  libc is the guest's (`python/libc-wasm32`, the platform's ILP32 musl ABI) in place of crates.io's,
  by cargo's `paths` override (`python/rust-guest.sh`), whatever version the lock file names.
- **host** (`HOST=1`) — the same sources, patches and libc built natively (`build/host/debug/docu`),
  which `tests/` runs.
- **cross** — `docu` for `wasm32-unknown-linux-musl` with the guest's Rust toolchain
  (`python/build-rust-toolchain.sh`), release, `panic=abort`, no LTO; again from the start (its
  target directory emptied) when the guest's std was built again.
- **cpio** — `out/c-docu.cpio`, `out/c-docu.json`, `out/licenses/` (the fonts' licenses,
  `crates.txt`: every crate linked in with its license).

Natively, for development and the checks (clang-19 as the linker; rhwp adds a few minutes):

```sh
ONLY_HOST=1 ./build.sh          # build/host/debug/docu, as the checks want it
DOCU_FONT_PATH=build/fonts DOCU_SYSTEM_FONTS=0 build/host/debug/docu render f.docx -o f.png
```

`DOCU_FONT_PATH` adds font folders; `DOCU_SYSTEM_FONTS=0` leaves out the system's (so a render
uses what the guest has).

## Checks

`tests/run.sh` (`--host` for the native checks only):

- `test_host.py` — the native build: that edits are partial (a replace in a `.docx` changes only
  `word/document.xml`, and only inside the paragraph; a cell set leaves the shared strings and
  styles alone; a slide edit changes only that slide), formulas recalculated, rows inserted with
  references moved, the old formats edited, new documents, conversions, rendering; when
  LibreOffice is there (`DOCU_SOFFICE`, `soffice` on `PATH`, `~/.local/bin/soffice`), that it
  opens what docu wrote and sees the edits (`.xlsx`, `.doc`, `.xls`, `.ppt`); looks (a deck's,
  a document's, a workbook's summary; shapes' and paragraphs' looks through layouts and masters;
  `find --look`), theme colors, and what is made from them: `new --like` (slides copied, repeated,
  reordered; no picture or relationship left dangling), `copy` (group members, pictures,
  placeholders), `textbox`/`style`/`insert --like`, Excel's format copied as it is; HTML: the
  layout of three pages against the boxes headless Chromium gave them (flexbox, grid with areas
  and `auto-fill`, absolute boxes, Korean wrapping with and without `keep-all`, pseudo-elements,
  `calc()`, margin collapsing, tables, lists), a page made into a slide (theme colors, a
  placeholder, a group, an SVG, a picture, a table), a slide written out as HTML and read back onto
  another with the same shapes and text, HTML into Word (heading styles, lists, a merged table, a
  picture, a link) and into a sheet (values, formats, merges), Word and Excel written out as HTML,
  and LibreOffice opening what was made.
- `test_hwp.py` — Hangul documents, natively, on Hangul's own files (`tests/samples.lock`:
  hwplib's, hwpxlib's and pyhwp's samples at fixed commits, downloaded into `build/dl/samples`):
  reading (tables, headers, notes, text boxes, fields, old Hangul), edits in the body, cells,
  headers, notes, text boxes and fields, that a `.hwp` keeps every other stream byte for byte,
  new tables, pictures and documents, hwp ↔ hwpx, Markdown, PNG/PDF/SVG, distribution and
  password-protected files refused; when pyhwp's `hwp5txt` is there (`DOCU_HWP5TXT`), that an
  independent reader sees the edits.
- `test_odf.py` — OpenDocument, natively, on LibreOffice's saves of the fixtures (`tests/odf`): reading,
  that edits are partial (one part, inside one paragraph), edits of every kind, recalculation, sheets
  and slides, conversion and rendering; when LibreOffice is there, that it reads the edits.
- `test_text.py` — RTF (LibreOffice's save, `tests/legacy/report.rtf`): edits change only their bytes;
  CSV/TSV row-by-row with CP949 kept; `.xlsb` (calamine's samples, MIT) read — formulas compared
  with the text the samples hold — and converted; `.cell` opened as `.xlsx`; LibreOffice's reading.
- `test_guest.py` — in the guest (the runtime in `dist/runtime`, `COLLABO_RUNTIME`, `DOCU_ENGINE`,
  `DOCU_KERNEL`, `DOCU_CPIO`): what the add-on installs, and `tests/edits.sh` — 161 commands
  over all the formats, reading, editing, making, converting and rendering — run in the guest
  and natively: the same output and the same files, byte for byte.

`tests/fixtures.py` makes the test documents as Office writes them (runs split mid-word, rsids,
fields, hyperlinks, text boxes with fallbacks, footnotes, comments, tracked changes, merged
cells, shared formulas, a theme, a master and layouts); `tests/legacy` holds LibreOffice's
`.doc`, `.xls` and `.ppt` saves of them, `tests/odf` its `.odt`, `.ods`, `.odp`, `.fodt`, `.fods`.

## Not there (yet)

- Rendering is close to Office's but not identical: text does not flow around floating shapes
  (they stand beside their paragraph), metafiles are drawn without clipping and EMF+-only ones
  not at all, SmartArt only from its saved drawing, no equations' layout, 3-D charts drawn flat.
- Editing: chart formatting (colors, axes) is not edited, only data and titles; comments and
  tracked changes (read as accepted text) are not edited;
  `.doc`/`.xls`/`.ppt` take text, character formatting and cells — convert them for more.
- HTML: no floats with text flowing around them, web fonts, filters or animations; a picture in
  the middle of a line of text is left out (give it its own line or a flex row); `inline-block`
  boxes among text become text; in Word, side-by-side boxes (flex, grid) come out one after
  another; `docu html` is for `.pptx`, `.docx` and `.xlsx` (`render -o OUT.html`, to look at, is for
  every format; a Hangul document's letters there are drawn with the reader's fonts).
- SmartArt's and charts' text is drawn but not found by `find`; a layout's or master's own text is read
  and replaced (`--in 'layout[NAME]'`), not otherwise edited.
- Looks: `look` and `--like` read `.pptx`, `.docx` and `.xlsx` (convert the others first); a table
  style's own cell fills and text in PowerPoint are not part of a cell's look; `copy` does not copy
  between files, nor SmartArt or OLE objects (duplicate their slide).
- Hangul documents are not edited in part as the Office formats are: rhwp writes the file anew
  from its model (a `.hwp` keeps every stream but the body's and DocInfo byte for byte and gains
  rhwp's small `RhwpLineSegTags` stream; a `.hwpx` has its XML parts written again). Not edited
  there yet: tables inside headers and notes, memos, equations, chart data, cell borders and fills,
  named styles.
- RTF: list numbers, comments, shapes and fields' instructions are kept but not shown or edited;
  `.xlsb` is not edited in place (converted); CSV has no formatting.
- OpenDocument: no sheet rows or columns inserted or deleted, no pictures or charts edited, no
  slides added or hidden, comments and tracked changes not edited (convert to the Office format for
  those); rendering goes through the Office conversion (text boxes follow their anchors, master
  pages' shapes are not drawn).
- Encrypted (password-protected) files are refused.

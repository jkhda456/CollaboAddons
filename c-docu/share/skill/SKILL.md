---
name: office-docs
description: Read, edit, create, convert and render Word, Excel, PowerPoint, OpenDocument, Hangul, RTF and CSV files (.docx .xlsx .pptx, old .doc .xls .ppt, .odt .ods .odp, .hwp .hwpx, .rtf, .csv .tsv; .xlsb read) with the `docu` command (also `c-docu`) - change text, formatting, cells, formulas, tables, lists, pictures, slides and sheets in place without rewriting the rest of the file, read a document's style (theme, layouts, looks) and make new pages, slides, decks and paragraphs in it, lay out slides, Word content and tables from HTML/CSS (flexbox, grid) and read documents as HTML/CSS, make new documents, export PDF/PNG/HTML/Markdown/CSV. Use whenever a task involves an office document; do not write Python for it.
---

# Office documents with docu

`docu` (also `c-docu`) edits office files **in part**: only what you name changes; every other part, run and
setting stays as it was (comments, tracked changes, macros, charts survive). Edit the user's
file in place; never re-create it from scratch. Full guide: `/usr/share/doc/docu/AGENTS.md` —
read it before the first larger task. `docu help`, `docu help style`, `docu help formulas`.

## Steps

1. **Read with addresses**: `docu read FILE` (or `docu read FILE p3-9 t1`, `'Sheet1!A1:F20'`,
   `s2`). `--runs` shows formatting, `--json` data. `docu find FILE TEXT` locates text
   (`--look`: and what it looks like there).
   **Read the style before making anything new**: `docu look FILE` (theme colors and fonts, layouts,
   the looks most used and where; Word's styles; cell formats), `docu look FILE s4` / `p7` (each
   shape's and paragraph's look as `style` properties: `font=... size=38pt bold color=accent1`).
2. **Edit with the narrowest command**:
   - text: `docu replace FILE OLD NEW` (keeps formatting; `--in ADDR`, `--nth N`, `--expect N`,
     `-i`, `-w`, `--regex`)
   - look of some words: `docu style FILE p3 bold color=#C00000 --match "net profit"`
   - whole paragraph/cell/shape: `docu set FILE ADDR TEXT`
   - structure: `docu insert FILE ADDR TEXT [style="Heading 2"|list=bullet]`, `docu delete FILE ADDR`
   - Word tables: `docu table FILE p5 "a|b;1|2" --header`; pictures: `docu image FILE ADDR pic.png w=8cm`
   - Excel: `docu set FILE 'Sheet1!B3' 1250`, `'=SUM(B2:B9)'`, blocks `"a|b;c|d"`;
     `docu style FILE 'Sheet1!B2:D9' numfmt='#,##0' fill=#DDEBF7`; rows `docu insert FILE 'Sheet1!5:5' "x|1|2"`;
     `docu sheet FILE add|rename|delete ...` — formulas are recalculated on save
   - PowerPoint: `docu set FILE s2.sh2 "line 1\nline 2"` (one paragraph per line),
     `docu slide FILE add --layout "Title and Content" --title T`, `dup|delete|move|hide`,
     `docu textbox FILE s3 TEXT x= y= w= h=`, `docu set FILE s2.notes TEXT`
   - charts: `docu chart FILE s2.sh4` (or a Word paragraph, an Excel sheet) shows the data;
     `docu chart FILE s2.sh4 data "Quarter|Sales|Cost;Q1|8|5;Q2|3|2"`, `... title "T"`;
     in Excel set the cells the chart reads (it follows on save)
   - Hangul (.hwp, .hwpx): as Word — `replace`, `set FILE t1.r2.c3 TEXT`, `style`, `insert`,
     `delete`, `table`, `image`; form fields (누름틀): `docu read FILE` lists `field[NAME]` at the
     end, `docu set FILE 'field[성명]' 홍길동` fills one (`field[NAME#2]`: the second of that name)
   - OpenDocument (.odt, .ods, .odp; flat .fodt .fods): as Word, Excel and PowerPoint — the same
     addresses and commands (formulas recalculated in .ods); `docu convert x.odt x.docx` (ods → xlsx,
     odp → pptx) for what is not edited there yet
   - RTF: as Word (`p3`, `t1.r2.c3`, `hdr1.p1`, `fn1.p1`) — edited in its own bytes; CSV/TSV: one sheet
     named after the file (`set data.csv B3 12`, `insert data.csv 3:3 "a|b"`), encoding and quoting kept;
     `.xlsb`: read, `docu convert book.xlsb book.xlsx` to edit
   - **new content in the document's own style** (don't guess fonts and colors): `docu slide FILE
     dup 4` then `set`; `docu new talk.pptx --like deck.pptx --slides 1,4,4,11` (a deck from another
     deck's design and slides); `docu copy FILE s3.sh4-7 s12 x=17cm y=2.5cm` (shapes as they look);
     `docu textbox FILE s12 TEXT --like s4.sh9`; `docu style FILE ADDR --like SRC`; `docu insert
     report.docx p14 TEXT --like p7`; `docu new memo.docx --like report.docx`; `docu style book.xlsx
     'Q2!A1:F1' --like 'Q1!A1'`
   - **layout with HTML and CSS** (relative positions instead of coordinates): `docu html deck.pptx
     s4` reads a slide as HTML/CSS (shapes placed, looks as classes, the theme as `var(--accent1)`);
     write a page with flexbox/grid, `var(--accent1)`, `<h1 data-ph="title">`, `data-like="s3.sh4"`,
     then `docu insert deck.pptx s5 --html page.html` (`set ... --html` replaces a slide's shapes;
     Word: `docu insert report.docx p7 --html part.html`; Excel: `docu insert book.xlsx
     'Sheet1!B2' --html table.html`); `docu layout page.html` shows where each box goes
   - several edits at once: `docu batch FILE -e 'replace a b' -e 'style p1 bold'`
3. **Check**: `docu read FILE ADDR` again; for layout, `docu render FILE -o check.png` and look at
   the pages. `--dry-run` previews; `-o OUT` writes a copy.
4. Tell the user what changed (the command prints where), and the file's path.

## Notes

- Addresses: Word and Hangul `p3`, `p3[2:9]`, `t1.r2.c3`, `hdr1.p1`, `fn1.p1`; Excel `Sheet1!B3`,
  `Sheet1!3:5`, `Sheet1!B:B`; PowerPoint `s2.sh3.p1`, `s2.sh[Title 1]`, `s2.notes`.
  They move after insert/delete — read again (or use one `batch`).
- Quote shell specials: `'Sheet1!B3'`, `'s2.sh[Title 1]'`, `numfmt='#,##0'`.
- New files: `docu new report.docx "Title"`, `docu new book.xlsx`, `docu new deck.pptx "Title" "Subtitle"`,
  `docu new 보고서.hwpx "제목"` (or `.hwp`); `docu convert a.hwp a.hwpx` (and back).
- Old formats edit in place (text, characters' style, cells); for more, `docu convert old.doc new.docx`
  (`xls → xlsx`, `ppt → pptx`, and `odt → docx`, `ods → xlsx`, `odp → pptx`). Also `docu convert FILE out.md|.txt|.csv|.json|.pdf`.
- `docu render FILE -o out.pdf|png|svg|html [--pages 2-3]` lays it out as Office does (metric-compatible
  fonts, Korean included); Hangul documents as Hangul does (rhwp's layout). `.html`: one file for a
  browser, the pages as they look, from any format.
- A render and `read` differ? Layouts' text is at `layout[NAME]…` (`replace … --in 'layout[NAME]'`);
  `{field=…}` (slide and page numbers, dates) is worked out when drawn — `set` writes over it; `{hidden}`
  is not drawn; words in pictures are not text. Don't unzip the file for it.

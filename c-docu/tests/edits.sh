#!/bin/sh
# The same edits in the guest and natively (test_guest.py compares what they write, byte for
# byte): run in a folder holding report.docx, book.xlsx, deck.pptx (tests/fixtures.py), report.doc,
# book.xls, deck.ppt (tests/legacy), the OpenDocument saves (tests/odf), pic.png and the Hangul samples (tests/samples.lock; their part
# is left out without them); DOCU names the program (default: docu).
# Each command's output goes to log.txt; files are edited in place or written as out-*.
set -u
D="${DOCU:-docu}"
run() {
    echo "\$ docu $*" >> log.txt
    "$D" "$@" >> log.txt 2>&1
    echo "exit $?" >> log.txt
}

# Word
run read report.docx
run read report.docx p3 t1.r2 hdr1 fn1 --runs
run find report.docx 2023
run replace report.docx 2023 2024 --expect 8
run replace report.docx "Kim Chulsoo" "박영희"
run style report.docx p3 bold color=#C00000 --match "lazy dog"
run style report.docx p2 style="Heading 2"
run insert report.docx p3 "A new paragraph.

And another one." align=justify
run insert report.docx p5 "First item" list=bullet
run table report.docx p6 "Item|Q1|Q2;Rent|300|310" --header
run image report.docx p1 pic.png w=3cm alt=Logo
run set report.docx t2.r3.c3 "+2%"
run delete report.docx p4[0:2]
run replace report.docx nothing-like-this x
run read report.docx --json
run text report.docx

# Excel
run read book.xlsx 'Summary!A1:E7'
run set book.xlsx 'Summary!B2' 1500
run set book.xlsx 'Summary!G1' 'Year|Amount;2024|=B2*2'
run style book.xlsx 'Summary!B2:D4' numfmt='#,##0' fill=#DDEBF7 bold
run insert book.xlsx 'Summary!3:3' 'Rent|300|300'
run delete book.xlsx 'Summary!C:C'
run sheet book.xlsx add Notes
run sheet book.xlsx rename Data Raw
run image book.xlsx 'Summary!H2' pic.png w=2cm
run read book.xlsx
run recalc book.xlsx

# PowerPoint
run read deck.pptx
run replace deck.pptx 2023 2024
run style deck.pptx s2.sh2.p1 italic --match grew
run image deck.pptx s2.sh5 pic.png
run set deck.pptx s2.notes "Notes changed"
run slide deck.pptx add --layout "Title and Content" --title "Next steps"
run set deck.pptx s3.sh2 "Hire
Ship
Sell"
run style deck.pptx s3.sh2.p2 level=2
run slide deck.pptx dup 1
run slide deck.pptx move 4 2
run textbox deck.pptx s1 "Draft" x=1cm y=1cm w=4cm h=1.5cm size=20pt color=red
run read deck.pptx 's3.sh[Title 1]'
run read deck.pptx

# Charts (a deck with one made by fixtures.py)
run chart charts.pptx s1.sh2
run chart charts.pptx s1.sh2 data "Quarter|Sales|Cost;Q1|8|5;Q2|3|2;Q3|9|4"
run chart charts.pptx s1.sh2 title "Sales and cost"
run chart charts.pptx s1.sh2
run render charts.pptx -o out-chart.png --ppi 48

# Looks, and new content in a document's own style
run look deck.pptx
run look deck.pptx s4
run find deck.pptx grew --look
run look report.docx
run look report.docx p1-5 --json
run look book.xlsx
run new out-like.pptx --like deck.pptx --slides 4,4,1
run copy out-like.pptx s1.sh4.sh1 s1.sh5 s1.sh1 s3 x=1cm y=1cm
run textbox out-like.pptx s3 "Callout" --like s1.sh4.sh1 x=2cm y=14cm
run style out-like.pptx s3.sh1 --like s1.sh1
run style out-like.pptx s2.sh1.p1 color=accent2
run insert out-like.pptx s2.sh2.p1 "Added like the first" --like s2.sh2.p1
run look out-like.pptx s3
run render out-like.pptx -o out-like.png --ppi 32 --pages 3
run insert report.docx p3 "Background" --like p3
run new out-memo.docx --like report.docx "Memo"
run read out-memo.docx
run style book.xlsx 'Raw!A1:B1' --like 'Summary!A1'
run look book.xlsx 'Raw!A1:B2'

# HTML and CSS: pages laid out into slides, Word paragraphs and cells; documents written as HTML
cat > page.html <<'HTML'
<style>
  body { padding: 120px 48px 32px; box-sizing: border-box; display: grid; grid-template-columns: 2fr 1fr; gap: 24px }
  .card { background: var(--bg1); border-radius: 12px; padding: 16px 20px; box-shadow: 0 4px 12px rgba(0,0,0,.25); border-left: 6px solid var(--accent1) }
  .card h2 { margin: 0 0 6px; font-size: 22px; color: var(--accent1) } .card p { margin: 0; line-height: 1.4 }
  .side { display: flex; flex-direction: column; gap: 12px } .pill { align-self: flex-start; padding: 4px 12px; border-radius: 999px; background: color-mix(in srgb, var(--accent2) 25%, white) }
  table { border-collapse: collapse } td { border: 1px solid var(--accent1); padding: 4px 8px }
</style>
<h1 data-ph="title">Made from <b>HTML</b></h1>
<div class="card"><h2>Layout</h2><p>Grid and flexbox place the boxes; the text wraps as a browser wraps it.</p><ul><li>one</li><li>two</li></ul></div>
<div class="side" data-group id="side"><span class="pill">theme colors</span><img src="pic.png" style="width: 80px"><table><tr><td>a</td><td>1</td></tr></table></div>
HTML
cat > frag.html <<'HTML'
<h2>From HTML</h2><p>Text with <b>bold</b>, <i>italic</i> and <span style="color: var(--accent2)">a theme color</span>.</p>
<ol><li>first</li><li>second</li></ol>
<table style="border-collapse: collapse"><tr><th style="background: #DDEEFF">K</th><th>V</th></tr><tr><td colspan="2">merged</td></tr></table>
HTML
cat > cells.html <<'HTML'
<table><tr><th style="background: #0E8FA3; color: white">Item</th><th>Amount</th></tr><tr><td>Rent</td><td data-numfmt="#,##0">1500</td></tr><tr><td colspan="2">=F3*2</td></tr></table>
HTML
run layout page.html 1280 720
run new out-html.pptx --like deck.pptx --slides 4
run insert out-html.pptx s1 --html page.html
run read out-html.pptx s1
run html out-html.pptx s1
run html deck.pptx --css
"$D" html deck.pptx s4 > out-s4.html
run set out-html.pptx s1 --html out-s4.html
run read out-html.pptx s1
run render out-html.pptx -o out-html.png --ppi 32
run insert report.docx p2 --html frag.html
run html report.docx p1-8
run insert book.xlsx 'Raw!E2' --html cells.html
run html book.xlsx 'Raw!E2:F4'

# The old formats
run read report.doc
run replace report.doc 2023 2025
run style report.doc p3 italic --match fox
run insert report.doc p3 "Inserted in a .doc."
run read report.doc
run read book.xls
run set book.xls 'Summary!B2' 999
run replace book.xls Revenue Sales
run read book.xls
run read deck.ppt
run replace deck.ppt 2023 2025
run style deck.ppt s1.sh1.p1 color=blue
run read deck.ppt

# New documents
run new new.docx "Plan"
run insert new.docx p1 "Goals" style="Heading 1"
run new new.xlsx
run set new.xlsx A1 "a|b;1|=A2+1"
run new new.pptx "Deck" "Sub"
run read new.xlsx

# OpenDocument
run read report.odt
run replace report.odt 2023 2024 --expect 8
run style report.odt p3 bold color=#C00000 --match "lazy dog"
run insert report.odt p3 "A new paragraph.
And another one." align=center
run set report.odt t1.r2.c2 "1,300"
run table report.odt p8 "Item|Q1;Rent|300" --header
run read report.odt p1-9 --runs
run set book.ods 'Summary!B2' 1500
run style book.ods 'Summary!B2:C2' numfmt='#,##0' fill=#DDEBF7 bold
run read book.ods 'Summary!A1:D4'
run set deck.odp s2.sh2 "Hire
Ship"
run slide deck.odp dup 1
run read deck.odp
run replace report.fodt 2023 2024
run set book.fods 'Summary!B2' 1500
run convert report.odt out-odt.docx
run convert book.ods out-ods.xlsx
run convert deck.odp out-odp.pptx
run render report.odt -o out-odt.png --ppi 48 --pages 1
run render book.ods -o out-ods.pdf
run render deck.odp -o out-odp.svg --pages 2

# RTF, delimited text, binary workbooks
run read report.rtf
run replace report.rtf 2023 2024 --expect 8
run style report.rtf p3 bold color=#C00000 --match "lazy dog"
run insert report.rtf p3 "A new paragraph.
And {braces} 한글."
run set report.rtf t1.r2.c2 "1,300"
run read report.rtf p1-6 --runs
run convert report.rtf out-rtf.docx
run render report.rtf -o out-rtf.png --ppi 48 --pages 1
printf 'name,dept,pay\r\nKim,"Sales, 1",3000\r\n' > out-staff.csv
run set out-staff.csv C2 3100
run insert out-staff.csv 2:2 "Lee|Dev|4200"
run read out-staff.csv
run convert out-staff.csv out-staff.xlsx
if [ -f shared_formulas.xlsb ]; then
run read shared_formulas.xlsb 'Sheet1!A1:H4'
run convert shared_formulas.xlsb out-xlsb.xlsx
run render merge_cells.xlsb -o out-xlsb.png
fi

# Hangul (when the samples are here: tests/samples.lock)
if [ -f sample-5017.hwp ]; then
run read sample-5017.hwp
run replace sample-5017.hwp "예제 파일" "시험 문서"
run set sample-5017.hwp t1.r2.c2 "첫 줄
둘째 줄"
run style sample-5017.hwp p1 bold color=red --match 시험
run insert sample-5017.hwp p1 "새 문단"
run insert sample-5017.hwp t3.r1 "가|나"
run read sample-5017.hwp p1-3 t1 --runs
run set fields.hwp 'field[필드1]' 홍길동
run read fields.hwp 'field[필드1]'
run replace header-footer.hwp 개요 요약 --in hdr1
run table table.hwpx p7 "항목|금액;인건비|300" --header
run read table.hwpx
run new out-new.hwpx "제목" "본문"
run convert sample-5017.hwp out-5017.hwpx
run convert sample-5017.hwp out-5017.md
run render sample-5017.hwp -o out-hwp.png --ppi 48
run render table.hwpx -o out-hwpx.svg
run render sample-5017.hwp -o out-hwp.pdf --pages 1
run render header-footer.hwp -o out-hwp.html
run render table.hwpx -o out-hwpx.html
fi

# Converting and rendering
run convert report.doc out-report.docx
run convert book.xls out-book.xlsx
run convert deck.ppt out-deck.pptx
run convert report.docx out-report.md
run convert book.xlsx out-summary.csv --sheet Summary
run render report.docx -o out-report.png --ppi 48
run render book.xlsx -o out-book.pdf
run render deck.pptx -o out-deck.svg --pages 2
run render deck.pptx -o out-deck2.pdf --pages 2
run render deck.pptx -o out-deck.html
run render report.docx -o out-report.html
run render book.xlsx -o out-book.html
run convert report.odt out-odt.html
run render report.doc -o out-doc.png --ppi 48
run render deck.ppt -o out-ppt.png --ppi 48 --pages 1
run render out-report.docx -o out-report2.pdf

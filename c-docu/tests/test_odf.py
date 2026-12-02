#!/usr/bin/env python3
"""OpenDocument files (.odt, .ods, .odp and the flat .fodt, .fods) in docu built natively, on
LibreOffice's saves of the test documents (tests/odf): reading with addresses, that edits are
partial (only the part edited changes, and in it only what the edit names), edits of every kind,
formulas recalculated, sheets and slides, conversion to the Office formats, rendering; when
LibreOffice is there, that it opens what docu wrote and sees the edits. Run by tests/run.sh.
"""
import os
import shutil
import sys
import zipfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from common import HOST, T, check, host, lo_convert, png, png_pixels, skip, soffice, summary, workdir  # noqa: E402


def entries(path):
    with zipfile.ZipFile(path) as z:
        return {i.filename: z.read(i) for i in z.infolist()}


def changed(a, b):
    x, y = entries(a), entries(b)
    return sorted(n for n in set(x) | set(y) if x.get(n) != y.get(n))


def main():
    if not os.path.exists(HOST):
        print(f"missing {HOST} (HOST=1 ./build.sh)", file=sys.stderr)
        return 1
    w = workdir("docu-odf-")
    src = os.path.join(T, "odf")
    for n in os.listdir(src):
        shutil.copyfile(os.path.join(src, n), os.path.join(w, n))
    orig = os.path.join(w, "orig")
    shutil.copytree(src, orig)
    o = lambda n: os.path.join(orig, n)  # noqa: E731
    f = lambda n: os.path.join(w, n)  # noqa: E731
    run = lambda *a: host(list(a), w)  # noqa: E731

    # ── text ─────────────────────────────────────────────────────────────────────────────────
    st, out = run("read", "report.odt")
    check("odt read", st == 0 and "p1 [Title]: Annual Report 2023" in out and "p2 [Heading 1] {level=1}: Introduction" in out and "<t1.r2.c3>: +8%" in out
          and "fn1.p1 [Footnote]:  Source: 2023 filings." in out and "hdr1.p1: ACME Corp — Confidential 2023" in out and "cmt1.p1: Check the 2023 numbers." in out
          and "<text box>: Boxed 2023 note" in out and "p18 [List Paragraph] {list=1}: First point" in out, out)
    st, out = run("replace", "report.odt", "lazy dog", "sleepy cat")
    check("odt replace", st == 0 and "replaced 1 occurrence in p3" in out, out)
    check("odt replace: only content.xml changes", changed(o("report.odt"), f("report.odt")) == ["content.xml"], changed(o("report.odt"), f("report.odt")))
    a, b = entries(o("report.odt"))["content.xml"].decode(), entries(f("report.odt"))["content.xml"].decode()
    i = 0
    while a[i] == b[i]:
        i += 1
    j = 0
    while a[-1 - j] == b[-1 - j]:
        j += 1
    check("odt replace: only inside the paragraph", "<text:p" not in a[i:len(a) - j] and "</text:p>" not in a[i:len(a) - j], a[i - 40:len(a) - j + 40])
    st, out = run("style", "report.odt", "p3", "bold", "color=#C00000", "--match", "sleepy cat")
    st2, out2 = run("read", "report.odt", "p3", "--runs")
    check("odt style --match", st == 0 and '"sleepy cat" bold color=C00000' in out2 and '"quick" bold' in out2, out + out2)
    st, out = run("replace", "report.odt", "2023", "2024", "--expect", "8")
    check("odt replace across stories", st == 0 and "hdr1.p1" in out and "fn1.p1" in out and "p15" in out, out)
    check("odt replace: header in styles.xml", changed(o("report.odt"), f("report.odt")) == ["content.xml", "styles.xml"], changed(o("report.odt"), f("report.odt")))
    st, out = run("insert", "report.odt", "p3", "A new paragraph.\nAnd another one.", "align=center")
    st2, out2 = run("read", "report.odt", "p4-5")
    check("odt insert", st == 0 and "inserted p4, p5" in out and "p4: A new paragraph." in out2 and "p5: And another one." in out2, out + out2)
    st, out = run("set", "report.odt", "t1.r2.c2", "1,300")
    st2, out2 = run("read", "report.odt", "t1.r2.c2")
    check("odt set a cell", st == 0 and "<t1.r2.c2>: 1,300" in out2, out + out2)
    st, out = run("insert", "report.odt", "p21", "Third point")
    st2, out2 = run("read", "report.odt", "p20-22")
    check("odt insert a list item", st == 0 and "p22 [List Paragraph] {list=1}: Third point" in out2, out + out2)
    st, out = run("delete", "report.odt", "p7[0:5]")
    st2, out2 = run("read", "report.odt", "p7")
    check("odt delete characters", st == 0 and "p7: \\tKim" in out2, out + out2)
    st, out = run("table", "report.odt", "p8", "Item|Q1;Rent|300", "--header")
    st2, out2 = run("read", "report.odt", "t1")
    check("odt new table", st == 0 and "t1 (table): 2 rows x 2 columns" in out2 and "<t1.r2.c2>: 300" in out2, out + out2)
    st, out = run("style", "report.odt", "p2", "style=Heading 2")
    st2, out2 = run("read", "report.odt", "p2")
    check("odt paragraph style", st == 0 and "p2 [Heading 2] {level=2}: Introduction" in out2, out + out2)
    st, out = run("replace", "report.fodt", "2023", "2024", "--expect", "8")
    st2, out2 = run("read", "report.fodt", "p1")
    check("fodt (flat) edited", st == 0 and "Annual Report 2024" in out2, out + out2)

    # ── spreadsheets ─────────────────────────────────────────────────────────────────────────
    st, out = run("read", "book.ods", "Summary!A1:D4")
    check("ods read", st == 0 and "Summary!D2 {=SUM(B2:C2)} {value=2550.5}: 2,550.50" in out and "Summary!B4 {=B2-B3} {value=500}: 500.00" in out, out)
    st, out = run("set", "book.ods", "Summary!B2", "1500")
    st2, out2 = run("read", "book.ods", "Summary!B2:D4")
    check("ods set: formulas recalculated", st == 0 and "Summary!D2 {=SUM(B2:C2)} {value=2850.5}: 2,850.50" in out2 and "Summary!D4 {=SUM(B4:C4)} {value=1340.5}: 1,340.50" in out2, out + out2)
    check("ods set: only content.xml changes", changed(o("book.ods"), f("book.ods")) == ["content.xml"], changed(o("book.ods"), f("book.ods")))
    st, out = run("set", "book.ods", "Summary!G1", "Year|Amount;2024|=B2*2")
    st2, out2 = run("read", "book.ods", "Summary!G1:H2")
    check("ods set a block with a formula", st == 0 and "Summary!H2 {=B2*2}: 3000" in out2, out + out2)
    st, out = run("style", "book.ods", "Summary!B2:C2", "numfmt=#,##0", "fill=#DDEBF7", "bold")
    st2, out2 = run("read", "book.ods", "Summary!C2", "--runs")
    check("ods style: number format shown", st == 0 and "Summary!C2 {value=1350.5}: 1,351" in out2 and "bold" in out2, out + out2)
    st, out = run("set", "book.ods", "Summary!A9", "2025-03-01")
    st2, out2 = run("read", "book.ods", "Summary!A9")
    check("ods set a date", st == 0 and "Summary!A9 {value=45717}: 2025-03-01" in out2, out + out2)
    st, out = run("sheet", "book.ods", "rename", "Data", "Raw")
    st2, out2 = run("read", "book.ods", "Summary!B7")
    check("ods sheet rename moves references", st == 0 and "Raw" in out2 and "{value=84}" not in out2 and ": 84" in out2, out + out2)
    st, out = run("sheet", "book.ods", "add", "Notes")
    st2, out2 = run("sheet", "book.ods", "list")
    check("ods sheet add", st == 0 and "Notes" in out2, out + out2)
    st, out = run("replace", "book.ods", "2023", "2024")
    check("ods replace in text cells", st == 0 and "Summary!E4" in out and "Summary!B6" in out, out)
    st, out = run("convert", "book.ods", "out-book.csv", "--sheet", "Summary")
    check("ods → CSV", st == 0 and open(f("out-book.csv"), encoding="utf-8").read().startswith("Item,Q1,Q2,Total,Note"), out)
    st, out = run("set", "book.fods", "Summary!B2", "1500")
    st2, out2 = run("read", "book.fods", "Summary!D2")
    check("fods (flat) edited and recalculated", st == 0 and "{value=2850.5}" in out2, out + out2)

    # ── presentations ────────────────────────────────────────────────────────────────────────
    st, out = run("read", "deck.odp")
    check("odp read", st == 0 and "s2.sh2.p2 {level=2}: Driven by new markets" in out and "s2.sh3.r2.c2.p1: $1.2M" in out and "s2.sh4.sh1.p1: Up 8% in 2023" in out
          and "s2.notes: Mention the 2023 market entry." in out, out)
    st, out = run("replace", "deck.odp", "2023", "2024")
    check("odp replace", st == 0 and "s2.notes.p1" in out and "s2.sh3.r1.c2.p1" in out, out)
    check("odp replace: only content.xml changes", changed(o("deck.odp"), f("deck.odp")) == ["content.xml"], changed(o("deck.odp"), f("deck.odp")))
    st, out = run("set", "deck.odp", "s2.sh2", "Hire\nShip\nSell")
    st2, out2 = run("read", "deck.odp", "s2.sh2")
    check("odp set a list shape", st == 0 and "s2.sh2.p3: Sell" in out2 and "Driven" not in out2, out + out2)
    st, out = run("set", "deck.odp", "s2.sh3.r2.c2", "$1.5M")
    st2, out2 = run("read", "deck.odp", "s2.sh3")
    check("odp set a table cell", st == 0 and "s2.sh3.r2.c2.p1: $1.5M" in out2, out + out2)
    st, out = run("style", "deck.odp", "s2.sh1.p1", "italic", "--match", "Highlights")
    st2, out2 = run("read", "deck.odp", "s2.sh1.p1", "--runs")
    check("odp style --match", st == 0 and '"Highlights" italic' in out2, out + out2)
    st, out = run("slide", "deck.odp", "dup", "1")
    st2, out2 = run("slide", "deck.odp", "move", "3", "1")
    st3, out3 = run("read", "deck.odp", "s1.sh1")
    check("odp slides dup and move", st == 0 and st2 == 0 and "Highlights of 2024" in out3, out + out2 + out3)

    # ── converting and rendering ─────────────────────────────────────────────────────────────
    for name, ext, want in (("report.odt", "docx", "Annual Report 2024"), ("book.ods", "xlsx", "2,850.50"), ("deck.odp", "pptx", "Highlights of 2024")):
        st, out = run("convert", name, f"out-{name}.{ext}")
        st2, out2 = run("read", f"out-{name}.{ext}")
        check(f"{name} → .{ext}", st == 0 and st2 == 0 and want in out2, out + out2[:600])
    for name in ("report.odt", "book.ods", "deck.odp"):
        st, out = run("render", name, "-o", f"page-{name}.png", "--pages", "1", "--ppi", "48")
        ok = st == 0 and os.path.exists(f(f"page-{name}.png"))
        if ok:
            _, _, rows = png_pixels(f(f"page-{name}.png"))
            ok = sum(1 for r in rows for p in r if sum(p) < 600) > 300
        check(f"{name} rendered", ok, out)
    st, out = run("render", "report.odt", "-o", "report.pdf")
    check("odt → PDF", st == 0 and open(f("report.pdf"), "rb").read(5) == b"%PDF-", out)

    # ── LibreOffice reads what docu wrote ────────────────────────────────────────────────────
    if soffice():
        lo = os.path.join(w, "lo")
        os.mkdir(lo)
        txt = lo_convert(f("report.odt"), "txt:Text", lo)
        t = open(txt, encoding="utf-8-sig").read() if txt else ""
        check("LibreOffice: the odt edits", "A new paragraph." in t and "sleepy cat" in t and "Rent\t300" in t and "Third point" in t and "1,300" in t, t[:800])
        x = lo_convert(f("book.ods"), "xlsx", lo)
        st, out = host(["read", x, "Summary!B2:D2", "Summary!H2", "--runs"], w) if x else (1, "no xlsx")
        check("LibreOffice: the ods edits", st == 0 and "{value=2850.5}" in out and "numfmt=#,##0" in out and "Summary!H2 {=B2*2}" in out, out)
        x = lo_convert(f("deck.odp"), "pptx", lo)
        st, out = host(["read", x], w) if x else (1, "no pptx")
        check("LibreOffice: the odp edits", st == 0 and "s1.sh2.p3: Sell" in out and "$1.5M" in out and "Highlights of 2024" in out, out[:1500])
    else:
        skip("LibreOffice checks", "no soffice")
    return summary()


if __name__ == "__main__":
    sys.exit(main())

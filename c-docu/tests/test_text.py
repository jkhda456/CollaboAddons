#!/usr/bin/env python3
"""RTF, delimited text and Excel's binary workbooks in docu built natively: an RTF LibreOffice wrote (tests/legacy/report.rtf)
read with addresses and edited in place (only the bytes of what changes: the rest of the file as
it was), new text written as RTF wants it, looks as groups; CSV/TSV files as one-sheet workbooks
edited row by row (other rows as they were; delimiter, quoting, line ends and the CP949 encoding
kept); conversion and rendering; LibreOffice's reading of the RTF edits when it is there. Run by
tests/run.sh.
"""
import os
import shutil
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from common import HOST, T, check, host, hwp_samples, lo_convert, png_pixels, skip, soffice, summary, workdir  # noqa: E402


def main():
    if not os.path.exists(HOST):
        print(f"missing {HOST} (HOST=1 ./build.sh)", file=sys.stderr)
        return 1
    w = workdir("docu-text-")
    shutil.copyfile(os.path.join(T, "legacy", "report.rtf"), os.path.join(w, "report.rtf"))
    f = lambda n: os.path.join(w, n)  # noqa: E731
    run = lambda *a: host(list(a), w)  # noqa: E731
    orig = open(f("report.rtf"), "rb").read()

    # ── RTF ──────────────────────────────────────────────────────────────────────────────────
    st, out = run("read", "report.rtf")
    check("rtf read", st == 0 and "p3: The quick brown fox jumps over the lazy dog in 2023." in out and "<t1.r2.c3>: +8%" in out
          and "hdr1.p1: ACME Corp — Confidential 2023" in out and "fn1.p1:  Source: 2023 filings." in out and "p16: 한국어 문단입니다." in out
          and "p4: Visit our site for more.[^fn1]" in out, out)
    st, out = run("replace", "report.rtf", "lazy dog", "sleepy cat")
    new = open(f("report.rtf"), "rb").read()
    i = orig.find(b"lazy dog")
    check("rtf replace: only those bytes", st == 0 and new == orig[:i] + b"sleepy cat" + orig[i + 8:], out)
    st, out = run("replace", "report.rtf", "2023", "2024", "--expect", "8")
    check("rtf replace across stories", st == 0 and "hdr1.p1" in out and "fn1.p1" in out, out)
    st, out = run("style", "report.rtf", "p3", "bold", "color=#C00000", "--match", "sleepy cat")
    st2, out2 = run("read", "report.rtf", "p3", "--runs")
    check("rtf style --match", st == 0 and '"sleepy cat" bold' in out2 and "color=C00000" in out2 and '"quick" bold' in out2, out + out2)
    st, out = run("insert", "report.rtf", "p3", "A new paragraph.\nAnd {braces} 한글.")
    st2, out2 = run("read", "report.rtf", "p4-5")
    check("rtf insert (escapes, Unicode)", st == 0 and "p4: A new paragraph." in out2 and "p5: And {braces} 한글." in out2, out + out2)
    st, out = run("set", "report.rtf", "t1.r2.c2", "1,300")
    st2, out2 = run("read", "report.rtf", "t1.r2.c2")
    check("rtf set a cell", st == 0 and "<t1.r2.c2>: 1,300" in out2, out + out2)
    st, out = run("delete", "report.rtf", "p7[0:5]")
    st2, out2 = run("read", "report.rtf", "p7")
    check("rtf delete characters", st == 0 and "p7: \\tKim" in out2, out + out2)
    st, out = run("style", "report.rtf", "p4", "align=center")
    st2, out2 = run("read", "report.rtf", "p4-5")
    check("rtf paragraph look", st == 0 and "styled p4" in out, out + out2)
    st, out = run("convert", "report.rtf", "out-rtf.docx")
    st2, out2 = run("read", "out-rtf.docx")
    check("rtf → docx", st == 0 and "sleepy cat" in out2 and "<t1.r2.c2>: 1,300" in out2 and "fn1" in out2, out + out2[:800])
    st, out = run("render", "report.rtf", "-o", "rtf.png", "--pages", "1", "--ppi", "48")
    ok = st == 0 and os.path.exists(f("rtf.png"))
    if ok:
        _, _, rows = png_pixels(f("rtf.png"))
        ok = sum(1 for r in rows for p in r if sum(p) < 600) > 300
    check("rtf rendered", ok, out)
    if soffice():
        lo = os.path.join(w, "lo")
        os.mkdir(lo)
        txt = lo_convert(f("report.rtf"), "txt:Text", lo)
        t = open(txt, encoding="utf-8-sig").read() if txt else ""
        check("LibreOffice: the rtf edits", "sleepy cat" in t and "A new paragraph." in t and "And {braces} 한글." in t and "1,300" in t and "Annual Report 2024" in t, t[:800])
    else:
        skip("LibreOffice: the rtf edits", "no soffice")

    # ── delimited text ───────────────────────────────────────────────────────────────────────
    src = "이름,부서,급여\r\n홍길동,\"영업, 1팀\",3000\r\n김철수,개발,4200\r\n"
    open(f("staff.csv"), "wb").write(src.encode("cp949"))
    st, out = run("read", "staff.csv")
    check("csv read (CP949)", st == 0 and "staff!B2: 영업, 1팀" in out and "staff!C3: 4200" in out, out)
    st, out = run("set", "staff.csv", "C3", "4500")
    got = open(f("staff.csv"), "rb").read().decode("cp949")
    check("csv set: the other rows as they were", st == 0 and got == src.replace("4200", "4500"), repr(got))
    st, out = run("insert", "staff.csv", "3:3", "이영희|기획, 2팀|3800")
    got = open(f("staff.csv"), "rb").read().decode("cp949")
    check("csv insert a row (quoted as needed)", st == 0 and got.endswith("4500\r\n이영희,\"기획, 2팀\",3800\r\n"), repr(got))
    st, out = run("replace", "staff.csv", "개발", "연구")
    check("csv replace", st == 0 and "staff!B3" in out, out)
    st, out = run("delete", "staff.csv", "B:B")
    got = open(f("staff.csv"), "rb").read().decode("cp949")
    check("csv delete a column", st == 0 and got.splitlines()[0] == "이름,급여", repr(got))
    st, out = run("style", "staff.csv", "A1", "bold")
    check("csv has no formatting", st != 0 and "no formatting" in out, out)
    open(f("data.tsv"), "w").write("a\tb\n1\t2\n")
    st, out = run("set", "data.tsv", "B2", "x y")
    check("tsv", st == 0 and open(f("data.tsv")).read() == "a\tb\n1\tx y\n", open(f("data.tsv")).read())
    st, out = run("convert", "staff.csv", "staff.xlsx")
    st2, out2 = run("read", "staff.xlsx", "staff!A1:B4")
    st3, out3 = run("read", "staff.xlsx", "staff!B2", "--json")
    check("csv → xlsx (numbers as numbers)", st == 0 and "staff!B2: 3000" in out2 and '"text": "3000"' in out3, out + out2 + out3)
    st, out = run("render", "staff.csv", "-o", "staff.png")
    check("csv rendered", st == 0 and os.path.exists(f("staff.png")), out)

    # ── Excel binary workbooks (calamine's samples, tests/samples.lock) ─────────────────────
    if hwp_samples(w):
        st, out = run("read", "formula_values.xlsb")
        check("xlsb read: formulas and their values", st == 0 and "formula_vals!A1 {=1+2}: 3" in out and '{=CONCAT("A","b")}: Ab' in out, out)
        st, out = run("read", "shared_formulas.xlsb", "Sheet1!G2:G4")
        check("xlsb shared formulas", "Sheet1!G3 {=A2-$A$1}: 1" in out and "Sheet1!G4 {=A3-$A$1}: 2" in out, out)
        # Column C holds the text of column B's formula.
        st, out = run("read", "formula_sheet_names.xlsb")
        formulas, texts = {}, {}
        for line in out.splitlines():
            line = line.strip()
            if line.startswith("Sheet1!B") and "{=" in line:
                formulas[line.split()[0][8:]] = line[line.index("{=") + 1:line.index("}:")]
            elif line.startswith("Sheet1!C") and ": =" in line:
                texts[line.split()[0][8:].rstrip(":")] = line.split(": ", 1)[1]
        same = [k for k in texts if formulas.get(k) == texts[k]]
        check("xlsb formulas' sheet names as Excel writes them", len(texts) >= 10 and len(same) == len(texts), (formulas, texts))
        st, out = run("read", "date.xlsb")
        check("xlsb number formats", "Sheet1!A1 {value=44197}: 2021-01-01" in out, out)
        st, out = run("read", "merge_cells.xlsb")
        check("xlsb merged cells", "{merged=A1:B1 A2:A4 B2:D4}" in out, out)
        st, out = run("set", "shared_formulas.xlsb", "A1", "5")
        check("xlsb not edited in place", st != 0 and "docu convert it to .xlsx" in out, out)
        st, out = run("convert", "shared_formulas.xlsb", "sf.xlsx")
        st2, out2 = run("read", "sf.xlsx", "Sheet1!G3")
        check("xlsb → xlsx", st == 0 and "Sheet1!G3 {=A2-$A$1}: 1" in out2, out + out2)
        st, out = run("render", "merge_cells.xlsb", "-o", "xlsb.png")
        check("xlsb rendered", st == 0 and os.path.exists(f("xlsb.png")), out)
        if soffice():
            lo = os.path.join(w, "lo2")
            os.mkdir(lo)
            c = lo_convert(f("sf.xlsx"), "csv", lo)
            t = open(c, encoding="utf-8").read() if c else ""
            check("LibreOffice: the converted xlsb", t.splitlines()[:2] == ["1,4,3,TRUE,120,2,,TRUE", "2,8,,TRUE,119,4,0,TRUE"], t[:300])
    else:
        skip("xlsb", "the samples could not be downloaded")

    # ── Hancom Office's OOXML files (.cell, .show) open as what they are ─────────────────────
    st, out = run("new", "book.xlsx")
    shutil.copyfile(f("book.xlsx"), f("book.cell"))
    st, out = run("set", "book.cell", "A1", "한셀")
    st2, out2 = run("read", "book.cell")
    check(".cell (Hancell 2014+) as xlsx", st == 0 and "Sheet1!A1: 한셀" in out2, out + out2)
    return summary()


if __name__ == "__main__":
    sys.exit(main())

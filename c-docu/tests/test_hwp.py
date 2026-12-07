#!/usr/bin/env python3
"""Hangul documents (.hwp, .hwpx) in docu built natively: reading Hangul's own files (tests/
samples.lock: hwplib's, hwpxlib's and pyhwp's samples), edits in the body, cells, headers and notes,
form fields, new tables and pictures, what an edit keeps (the other streams of a .hwp byte for
byte), conversion, new documents, rendering, and the files docu refuses. When pyhwp's hwp5txt is
there (DOCU_HWP5TXT, or on PATH), an independent reader sees the edits. Run by tests/run.sh.
"""
import os
import re
import shutil
import subprocess
import sys
import zipfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from common import HOST, cfb_streams, check, host, hwp_samples, png, png_pixels, skip, summary, workdir  # noqa: E402


def hwp5txt():
    for p in (os.environ.get("DOCU_HWP5TXT"), shutil.which("hwp5txt")):
        if p and os.path.exists(p):
            return p
    return None


def main():
    if not os.path.exists(HOST):
        print(f"missing {HOST} (HOST=1 ./build.sh)", file=sys.stderr)
        return 1
    w = workdir("docu-hwp-")
    if not hwp_samples(w):
        skip("Hangul documents", "the samples could not be downloaded")
        return summary()
    orig = os.path.join(w, "orig")
    os.mkdir(orig)
    for n in os.listdir(w):
        if os.path.isfile(os.path.join(w, n)):
            shutil.copyfile(os.path.join(w, n), os.path.join(orig, n))
    o = lambda n: os.path.join(orig, n)  # noqa: E731
    f = lambda n: os.path.join(w, n)  # noqa: E731
    run = lambda *a: host(list(a), w)  # noqa: E731

    # ── reading ──────────────────────────────────────────────────────────────────────────────
    st, out = run("read", "sample-5017.hwp")
    check("hwp read: paragraphs with styles", st == 0 and "p1 [바탕글]: 한글 2005 예제 파일입니다." in out, out)
    check("hwp read: tables and their cells", "t1 (table): 2 rows x 2 columns" in out and "<t1.r2.c2>: B10" in out
          and "<t1.r2.c2>: B11" in out and "<t2.r1.c1>: table2" in out, out)
    check("hwp read: old Hangul shown as jamo", "ᄒᆞᆫ글 워드 프로세서" in out, out)
    st, out = run("info", "sample-5017.hwp")
    check("hwp info", st == 0 and "sample-5017.hwp: hwp" in out and "table: 3" in out, out)
    st, out = run("read", "header-footer.hwp")
    check("hwp read: headers and footers", "hdr1 (story): header (every page)" in out and "hdr1.p1 [머리말]: 개요1" in out
          and "ftr1 (story): footer (odd pages)" in out, out)
    st, out = run("read", "notes.hwp")
    check("hwp read: footnotes and endnotes", "fn1 (story): footnote 1" in out and "en1.p1 [미주]:   sssd" in out, out)
    st, out = run("read", "textboxes.hwp")
    check("hwp read: text boxes", "<text box>: ABC" in out and "<text box>: 123" in out, out)
    st, out = run("read", "table.hwpx")
    check("hwpx read", st == 0 and "t1 (table): 3 rows x 3 columns" in out and "<t1.r3.c2>: 4" in out, out)
    st, out = run("read", "sample-5017.hwp", "p1", "--runs")
    check("hwp read --runs", 'r2 @3 "2005" bold size=20pt font="바탕"' in out, out)
    st, out = run("find", "sample-5017.hwp", "B1")
    check("hwp find", st == 0 and "p10[0:2] [B1]0" in out and "p11[0:2] [B1]1" in out, out)

    # ── editing: what a .hwp keeps ────────────────────────────────────────────────────────────
    st, out = run("replace", "sample-5017.hwp", "예제 파일", "시험 문서")
    check("hwp replace", st == 0 and "replaced 1 occurrence in p1" in out, out)
    a, b = cfb_streams(o("sample-5017.hwp")), cfb_streams(f("sample-5017.hwp"))
    changed = sorted(k for k in set(a) | set(b) if a.get(k) != b.get(k))
    check("hwp replace: the other streams byte for byte", set(changed) <= {"BodyText/Section0", "DocInfo", "RhwpLineSegTags"}
          and "BodyText/Section0" in changed and all(k in b for k in a), changed)
    st, out = run("read", "sample-5017.hwp", "p1", "--runs")
    # The new text takes the look of the text it replaces, run by run.
    check("hwp replace keeps the runs", 'r2 @3 "2005" bold' in out and 'r4 @8 "시험" italic' in out and "시험 문서입니다." in out, out)
    st, out = run("set", "sample-5017.hwp", "t1.r2.c2", "첫 줄\n둘째 줄\n셋째")
    st2, out2 = run("read", "sample-5017.hwp", "t1")
    check("hwp set a cell (one paragraph a line)", st == 0 and "<t1.r2.c2>: 첫 줄" in out2 and "<t1.r2.c2>: 셋째" in out2
          and "B10" not in out2 and "<t1.r2.c1>: A1" in out2, out + out2)
    st, out = run("style", "sample-5017.hwp", "p1", "bold", "color=red", "size=14pt", "--match", "시험")
    st2, out2 = run("read", "sample-5017.hwp", "p1", "--runs")
    check("hwp style --match", st == 0 and '"시험" bold italic size=14pt color=FF0000' in out2, out + out2)
    st, out = run("insert", "sample-5017.hwp", "p1", "새 문단 하나\n새 문단 둘")
    st2, out2 = run("read", "sample-5017.hwp", "p1-4")
    check("hwp insert", st == 0 and "inserted p2, p3" in out and "p2 [바탕글]: 새 문단 하나" in out2 and "p3 [바탕글]: 새 문단 둘" in out2, out + out2)
    st, out = run("delete", "sample-5017.hwp", "p2")
    st2, out2 = run("read", "sample-5017.hwp", "p2")
    check("hwp delete a paragraph", st == 0 and "p2 [바탕글]: 새 문단 둘" in out2, out + out2)
    st, out = run("style", "sample-5017.hwp", "p2", "align=center")
    check("hwp style a paragraph", st == 0 and "styled p2" in out, out)
    st, out = run("insert", "sample-5017.hwp", "t3.r1", "가|나")
    st2, out2 = run("read", "sample-5017.hwp", "t3")
    check("hwp insert a table row", st == 0 and "t3 (table): 3 rows x 2 columns" in out2 and "<t3.r2.c1>: 가" in out2, out + out2)
    st, out = run("replace", "header-footer.hwp", "개요", "요약", "--in", "hdr1")
    st2, out2 = run("read", "header-footer.hwp", "hdr1")
    check("hwp replace in a header", st == 0 and "hdr1.p1 [머리말]: 요약1" in out2, out + out2)
    st, out = run("replace", "notes.hwp", "sssd", "미주 본문")
    st2, out2 = run("read", "notes.hwp", "en1")
    check("hwp replace in an endnote", st == 0 and "미주 본문" in out2, out + out2)
    st, out = run("set", "textboxes.hwp", "p3", "글상자 하나")
    st2, out2 = run("read", "textboxes.hwp")
    check("hwp set in a text box", st == 0 and "<text box>: 글상자 하나" in out2, out + out2)
    st, out = run("replace", "header-footer.hwp", "x", "y", "--in", "hdr9")
    check("hwp: a missing story is named", st != 0 and "no hdr9: the document has 1 headers" in out, out)

    # ── form fields (누름틀) ───────────────────────────────────────────────────────────────────
    st, out = run("read", "fields.hwp")
    check("hwp fields listed", "field[필드1] (field) <p1>" in out and "field[필드2#3] (field) <p11>" in out and "{fields=필드1}" in out, out)
    st, out = run("set", "fields.hwp", "field[필드1]", "홍길동")
    st2, out2 = run("set", "fields.hwp", "field[필드2#3]", "서울시 강남구")
    st3, out3 = run("read", "fields.hwp", "field[필드1]", "field[필드2#3]")
    check("hwp set fields", st == 0 and st2 == 0 and "field[필드1] (field) <p1>: 홍길동" in out3
          and "field[필드2#3] (field) <p11>: 서울시 강남구" in out3 and "field[필드1#2] (field) <p5>\n" in out3, out + out2 + out3)
    st, out = run("set", "fields.hwp", "field[없는것]", "x")
    check("hwp a missing field fails", st != 0 and "field[없는것]" in out, out)

    # ── new tables, pictures, documents ──────────────────────────────────────────────────────
    st, out = run("table", "table.hwp", "p12", "항목|금액;인건비|300", "--header")
    st2, out2 = run("read", "table.hwp", "t2")
    check("hwp new table", st == 0 and "inserted table t2" in out and "t2 (table): 2 rows x 2 columns" in out2
          and "<t2.r2.c2>: 300" in out2, out + out2)
    png(f("pic.png"), 40, 20, (40, 90, 200))
    st, out = run("image", "table.hwp", "p1", "pic.png", "w=2cm")
    st2, out2 = run("read", "table.hwp", "p12")
    check("hwp picture (a paragraph of its own after p1 and its table's cells)", st == 0 and "inserted a picture in p12" in out
          and "p12 [바탕글] {objects=image}" in out2, out + out2)
    st, out = run("new", "new.hwpx", "제목", "본문 첫 줄")
    st2, out2 = run("read", "new.hwpx")
    check("hwpx new", st == 0 and "p1 [바탕글]: 제목" in out2 and "p2 [바탕글]: 본문 첫 줄" in out2, out + out2)
    with zipfile.ZipFile(f("new.hwpx")) as z:
        check("hwpx new: a package Hangul reads", z.read("mimetype") == b"application/hwp+zip" and "Contents/section0.xml" in z.namelist(), z.namelist())
    st, out = run("new", "new.hwp", "Hello")
    st2, out2 = run("text", "new.hwp")
    check("hwp new", st == 0 and out2.strip() == "Hello", out + out2)

    # ── converting, rendering ────────────────────────────────────────────────────────────────
    st, out = run("convert", "sample-5017.hwp", "out.hwpx")
    st2, out2 = run("convert", "out.hwpx", "out.hwp")
    t1, t2 = run("text", "sample-5017.hwp")[1], run("text", "out.hwp")[1]
    check("hwp → hwpx → hwp keeps the text", st == 0 and st2 == 0 and t1 == t2 and "시험 문서" in t2, (out, out2))
    st, out = run("convert", "sample-5017.hwp", "out.md")
    md = open(f("out.md"), encoding="utf-8").read() if st == 0 else ""
    check("hwp → Markdown (tables)", "| A0 | B0 |" in md, md[:500])
    st, out = run("render", "sample-5017.hwp", "-o", "page.png", "--ppi", "48")
    pages = sorted(n for n in os.listdir(w) if n.startswith("page-") and n.endswith(".png"))
    ok = st == 0 and len(pages) == 2
    if ok:
        wd, ht, rows = png_pixels(f(pages[0]))
        # The title line (about 14 % down the page) is drawn: text, not only boxes and pictures.
        title = rows[int(ht * 0.12):int(ht * 0.15)]
        inked = sum(1 for r in title for p in r if sum(p) < 600)
        ok = wd > 300 and ht > 400 and inked > 100
    check("hwp render PNG (pages with text)", ok, out + str(pages))
    st, out = run("render", "sample-5017.hwp", "-o", "doc.pdf")
    check("hwp render PDF", st == 0 and open(f("doc.pdf"), "rb").read(5) == b"%PDF-", out)
    st, out = run("render", "table.hwpx", "-o", "t.svg")
    check("hwpx render SVG", st == 0 and "<svg" in open(f("t.svg"), encoding="utf-8").read(400), out)
    st, out = run("render", "sample-5017.hwp", "-o", "doc.html")
    page = open(f("doc.html"), encoding="utf-8").read() if st == 0 else ""
    ids = re.findall(r' id="([^"]+)"', page)
    check("hwp render HTML (pages, text to select, ids of their own)", st == 0 and page.count("<section ") >= 2 and "시험 문서입니다" in re.sub(r"</?tspan[^>]*>", "", page) and len(ids) == len(set(ids)), out)
    check("no engine diagnostics on the output", "CONVERGENCE" not in out and "LAYOUT_" not in out, out)

    # ── refused ──────────────────────────────────────────────────────────────────────────────
    st, out = run("read", "distribution.hwp")
    check("hwp distribution document read", st == 0 and "입찰공고" in out, out[:300])
    st, out = run("replace", "distribution.hwp", "입찰", "x")
    check("hwp distribution document not edited", st != 0 and "read-only" in out, out)
    st, out = run("read", "password-12345.hwp")
    check("hwp password-protected refused", st != 0 and "password-protected" in out, out)

    # ── an independent reader ────────────────────────────────────────────────────────────────
    h5 = hwp5txt()
    if h5:
        p = subprocess.run([h5, f("sample-5017.hwp")], capture_output=True, text=True, timeout=120)
        check("pyhwp reads the edited .hwp", p.returncode == 0 and "한글 2005 시험 문서입니다." in p.stdout and "새 문단 둘" in p.stdout, p.stderr[-800:])
        p = subprocess.run([h5, f("fields.hwp")], capture_output=True, text=True, timeout=120)
        check("pyhwp reads the filled fields", p.returncode == 0 and "필드1 : 홍길동" in p.stdout, p.stdout[:400] + p.stderr[-400:])
        p = subprocess.run([h5, f("new.hwp")], capture_output=True, text=True, timeout=120)
        check("pyhwp reads a new .hwp", p.returncode == 0 and "Hello" in p.stdout, p.stderr[-800:])
    else:
        skip("pyhwp cross-check", "no hwp5txt (DOCU_HWP5TXT)")
    return summary()


if __name__ == "__main__":
    sys.exit(main())

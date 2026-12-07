#!/usr/bin/env python3
"""docu built natively: that edits are partial (the package's other parts kept byte for byte, the
edited part changed only where the edit is), that what it writes opens in LibreOffice with the
change (when LibreOffice is there), the old binary formats, conversions and rendering. Run by
tests/run.sh; see common.py for the environment variables.
"""
import csv
import io
import os
import json
import re
import struct
import zlib
import shutil
import sys
import zipfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from common import (HOST, check, emf, fixtures, host, lo_convert, png_pixels, skip, soffice,  # noqa: E402
                    summary, workdir, zip_entries)


def read_member(path, name):
    with zipfile.ZipFile(path) as z:
        return z.read(name).decode()


def changed_parts(before, after):
    a, b = zip_entries(before), zip_entries(after)
    return sorted(n for n in set(a) | set(b) if a.get(n) != b.get(n))


def only_within(old, new, tag):
    """Whether old and new XML differ only inside one element `tag` of old (by its text)."""
    i = 0
    while i < min(len(old), len(new)) and old[i] == new[i]:
        i += 1
    j = 0
    while j < min(len(old), len(new)) - i and old[-1 - j] == new[-1 - j]:
        j += 1
    start = old.rfind(f"<{tag}", 0, i + 1)
    end = old.find(f"</{tag}>", len(old) - j - 1)
    if start < 0 or end < 0:
        return False
    return old.find(f"</{tag}>", start) == end


def rezip(src, dst, change):
    """A copy of a package with some parts changed: change is {name: function of its text}."""
    with zipfile.ZipFile(src) as a, zipfile.ZipFile(dst, "w", zipfile.ZIP_DEFLATED) as b:
        for n in a.namelist():
            data = a.read(n)
            b.writestr(n, change[n](data.decode()).encode() if n in change else data)


def html_text(path):
    """The text over the pages of `docu render -o x.html`, one string a page."""
    t = open(path, encoding="utf-8").read()
    pages = []
    for sec in re.findall(r'<section class="page.*?</section>', t, re.S):
        g = sec[sec.rindex('<g class="text">'):]
        lines = [re.sub(r"<[^>]*>", "", x) for x in re.findall(r"<text .*?</text>", g, re.S)]
        pages.append("\n".join(lines).replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", '"').replace("&amp;", "&"))
    return t, pages


def shown(w, f):
    """That `read` and `find` say what a render shows: slide and page numbers, text a layout draws,
    hidden shapes; and that an edit there changes both or says it did not."""
    sp = ('<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="{name}"{hid}/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="{x}" y="6000000"/>'
          '<a:ext cx="3000000" cy="400000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr/><a:lstStyle/>'
          '<a:p>{p}</a:p></p:txBody></p:sp>')
    num = '<a:r><a:rPr lang="en-US"/><a:t>No. </a:t></a:r><a:fld id="{{B6F15528-21DE-4FAA-801E-634DDDAF4B2B}}" type="slidenum"><a:rPr lang="en-US"/><a:t>57</a:t></a:fld>'.replace("{{", "{").replace("}}", "}")

    def add(*shapes):
        return lambda t: t.replace("</p:spTree>", "".join(shapes) + "</p:spTree>")
    run = "<a:r><a:rPr lang=\"en-US\"/><a:t>%s</a:t></a:r>"
    rezip(f("deck.pptx"), f("sh.pptx"), {
        "ppt/slides/slide1.xml": add(sp.format(id=90, name="num", hid="", x=100000, p=num)),
        "ppt/slides/slide2.xml": add(sp.format(id=90, name="num", hid="", x=100000, p=num), sp.format(id=91, name="ghost", hid=' hidden="1"', x=100000, p=run % "Unseen words"),
                                     sp.format(id=92, name="aside", hid="", x=20000000, p=run % "Parked")),
        "ppt/slideLayouts/slideLayout2.xml": add(sp.format(id=90, name="band", hid="", x=4000000, p=run % "Layout band 2023")),
    })
    shutil.copyfile(f("sh.pptx"), f("sh0.pptx"))
    st, out = host(["read", "sh.pptx"], w)
    check("read: a slide number as it shows", st == 0 and "p1 {field=slide number}: No. 1\n" in out and "p1 {field=slide number}: No. 2\n" in out and "57" not in out, out)
    check("read: hidden shapes and ones off the slide say so", "{name=ghost} {hidden}" in out and "{name=aside} {off the slide}" in out, out)
    check("read: what a layout draws on its slides", re.search(r"layout\[Title and Content\] \(layout\) \{shows on=s2[^}]*\}\n  layout\[Title and Content\]\.sh\d+\.p1: Layout band 2023", out), out)
    st, out = host(["find", "sh.pptx", "Layout band"], w)
    check("find: in what a layout draws", st == 0 and "layout[Title and Content].sh" in out and "(shows on s2" in out and "1 match" in out, out)
    st, out = host(["render", "sh.pptx", "-o", "sh.html"], w)
    t, pages = html_text(f("sh.html"))
    check("a render shows what read says", st == 0 and "No. 1" in pages[0] and "No. 2" in pages[1] and "Layout band 2023" in pages[1] and "Unseen" not in t, pages[:2])
    st, out = host(["set", "sh.pptx", "s1.notes" if "s1.notes" in out else "s1.sh1.p1", "Other"], w)
    check("slides not edited keep the number they hold", st == 0 and changed_parts(f("sh0.pptx"), f("sh.pptx")) == ["ppt/slides/slide1.xml"], changed_parts(f("sh0.pptx"), f("sh.pptx")))
    st, out = host(["replace", "sh.pptx", "2", "8", "--in", "s2.sh[num]"], w)
    check("replace: a field is left, and said so", st != 0 and "no match" in out and "left as it is in s2.sh" in out, out)
    st, out = host(["replace", "sh.pptx", "2023", "2024"], w)
    check("replace: text a layout draws is named", st == 0 and "not changed in layout[Title and Content]" in out, out)
    st, out = host(["replace", "sh.pptx", "2023", "2025", "--in", "layout[Title and Content]"], w)
    check("replace --in a layout", st == 0 and "Layout band 2025" in read_member(f("sh.pptx"), "ppt/slideLayouts/slideLayout2.xml"), out)
    st, out = host(["set", "sh.pptx", "s2.sh[num].p1", "Two"], w)
    xml = read_member(f("sh.pptx"), "ppt/slides/slide2.xml")
    st2, out2 = host(["render", "sh.pptx", "-o", "sh.html"], w)
    check("set over a field: text in its place", st == 0 and "slidenum" not in xml and ">Two<" in xml and "Two" in html_text(f("sh.html"))[1][1], out + xml[-900:])
    st, out = host(["slide", "sh.pptx", "dup", "1"], w)
    st, out = host(["slide", "sh.pptx", "hide", "2"], w)
    st, out = host(["slide", "sh.pptx", "list"], w)
    st2, out2 = host(["read", "sh.pptx", "s2"], w)
    check("slide list: hidden slides; a copy's own number", st == 0 and "s2 " in out and "(hidden)" in out and "slide number}: No. 2\n" in out2, out + out2)
    # Word: page numbers.
    shutil.copyfile(f("report.docx"), f("sh.docx"))
    st, out = host(["read", "sh.docx", "p6", "ftr1"], w)
    check("read: a page number is a field", "p6 {field=PAGE}" in out and "ftr1.p1 {field=PAGE}: Page 1" in out, out)
    st, out = host(["replace", "sh.docx", "1", "99", "--in", "ftr1.p1"], w)
    check("replace: a page number is left, and said so", st != 0 and "left as it is in ftr1.p1" in out, out)
    for addr, text, part in (("ftr1.p1", "Footer text", "word/footer1.xml"), ("p6", "Plain words", "word/document.xml")):
        st, out = host(["set", "sh.docx", addr, text], w)
        xml = read_member(f("sh.docx"), part)
        check(f"set over a page number ({addr}): text in its place", st == 0 and text in xml and " PAGE " not in xml, out)
    st, out = host(["render", "sh.docx", "-o", "sh.html"], w)
    page = html_text(f("sh.html"))[1][0].splitlines()
    check("a render shows the text set there", "Footer text" in page and "Plain words" in page, page)
    for d in ("sh.pptx", "sh.docx"):
        check(f"{d}: a sound package", not package_problems(f(d)), package_problems(f(d)))


def rendered_html(w, f):
    """`render -o x.html`: one file to look at, from every format."""
    for src, words in (("report.docx", ["Annual Report", "sleepy cat"]), ("book.xlsx", ["Revenue"]), ("deck.pptx", ["Quarterly"]), ("report.doc", ["sleepy cat"]),
                       ("book.xls", ["Revenue"]), ("deck.ppt", ["Key points"])):
        st, out = host(["render", src, "-o", f"rh-{src}.html"], w)
        if st != 0:
            check(f"render {src} as HTML", False, out)
            continue
        t, pages = html_text(f(f"rh-{src}.html"))
        ids = re.findall(r' id="([^"]+)"', t)
        check(f"render {src} as HTML: one page file, its text to select", t.startswith("<!DOCTYPE html>") and pages and all(x in "\n".join(pages) for x in words)
              and len(ids) == len(set(ids)) and "<script" not in t and not re.search(r'(href|src)="(?!data:|#|https?:|mailto:)', t), (words, "\n".join(pages)[:500]))
    st, out = host(["render", "deck.pptx", "-o", "rh.html", "--pages", "2"], w)
    t, pages = html_text(f("rh.html"))
    check("render as HTML: --pages", st == 0 and len(pages) == 1 and 'id="p2"' in t, out)
    st, out = host(["convert", "report.docx", "rc.html"], w)
    check("convert to HTML", st == 0 and html_text(f("rc.html"))[1], out)
    rezip(f("report.docx"), f("js.docx"), {"word/_rels/document.xml.rels": lambda t: t.replace("https://example.com/", "javascript:alert(1)")})
    st, out = host(["render", "js.docx", "-o", "js.html"], w)
    t, _ = html_text(f("js.html"))
    check("render as HTML: no script from a document's links", st == 0 and "javascript" not in t and "default-src 'none'" in t, out)
    st, out = host(["render", "deck.pptx", "-o", "rp.pdf", "--pages", "2"], w)
    check("render PDF: --pages", st == 0 and open(f("rp.pdf"), "rb").read(5) == b"%PDF-", out)
    st, out = host(["render", "deck.pptx", "-o", "rp2.pdf", "--pages", "99"], w)
    check("render PDF: no such pages", st != 0 and "no such pages" in out and not os.path.exists(f("rp2.pdf")), out)


def package_problems(path):
    """Relationships to parts the package lacks, and content type overrides for them."""
    import posixpath
    bad = []
    with zipfile.ZipFile(path) as z:
        names = set(z.namelist())
        for n in names:
            if not n.endswith(".rels"):
                continue
            src = n.replace("_rels/", "")[:-len(".rels")]
            for target, mode in re.findall(r'Target="([^"]+)"(?:\s+TargetMode="(\w+)")?', z.read(n).decode()):
                if mode == "External":
                    continue
                part = target[1:] if target.startswith("/") else posixpath.normpath(posixpath.join(posixpath.dirname(src), target))
                if part not in names:
                    bad.append(f"{n} -> {target}")
    return bad


def looks(w, o, f):
    """docu look, find --look, theme colors, and making things like others: new --like, copy,
    textbox/style/insert --like."""
    for n in ("deck.pptx", "report.docx", "book.xlsx"):
        shutil.copyfile(o(n), f("lk-" + n))
    st, out = host(["look", "lk-deck.pptx"], w)
    check("look: a deck's style at a glance",
          st == 0 and "Title and Content: s2; title, body 1" in out and "accent1=#4472C4" in out
          and "shape fill=accent1 valign=middle | geom=roundRect — s2.sh4.sh1 Rectangle 6" in out
          and "font='Calibri Light' font.ea='맑은 고딕' size=44pt bold color=tx1 — s1.sh1.p1" in out, out)
    st, out = host(["look", "lk-deck.pptx", "s2.sh2"], w)
    check("look: a shape's paragraphs through the layout and master, and a run that differs",
          st == 0 and "indent=18pt indent.hanging=18pt before=10pt line=0.9 bullet=• font=Calibri" in out
          and 'r2 @13 "8%" bold' in out and "level=2 indent=54pt" in out, out)
    st, out = host(["find", "lk-deck.pptx", "8%", "--look", "--in", "s2.sh2"], w)
    check("find --look: the look, how the match differs, the shape it is in",
          st == 0 and "match: bold" in out and "in s2.sh2 <body 1>" in out and "size=28pt" in out, out)
    st, out = host(["look", "lk-report.docx"], w)
    check("look: a document's styles and the formatting on top of them",
          st == 0 and '"heading 1": before=12pt line=1.08 keepnext keeplines font=\'Calibri Light\' size=16pt color=#2F5496 — p2' in out
          and 'bold — p3[4:9] "quick"' in out and "page: A4 portrait" in out, out)
    st, out = host(["look", "lk-book.xlsx"], w)
    check("look: a workbook's cell formats and where", st == 0 and "numfmt=#,##0.00 — Summary!B2:D4" in out and "bold — Summary!A1:E1" in out, out)
    # Theme colors: a reference in PowerPoint, the theme's value in Word.
    st, out = host(["style", "lk-deck.pptx", "s2.sh1", "color=accent2"], w)
    check("style color=accent2: a theme color in a slide", st == 0 and '<a:schemeClr val="accent2"/>' in read_member(f("lk-deck.pptx"), "ppt/slides/slide2.xml"), out)
    st, out = host(["style", "lk-report.docx", "p3", "color=accent1", "--match", "fox"], w)
    check("style color=accent1 in Word: the theme's value", st == 0 and 'w:val="4472C4"' in read_member(f("lk-report.docx"), "word/document.xml"), out)
    # A deck from another's design and slides; unused pictures left out.
    st, out = host(["new", "lk-new.pptx", "--like", "lk-deck.pptx", "--slides", "2,2,1"], w)
    st2, out2 = host(["read", "lk-new.pptx"], w)
    with zipfile.ZipFile(f("lk-new.pptx")) as z:
        media = [n for n in z.namelist() if "/media/" in n]
    check("new --like --slides: copies in that order", st == 0 and "s1 Title and Content, s2 Title and Content, s3 Title Slide" in out
          and "s2.sh1.p1: Highlights of 2023" in out2 and not package_problems(f("lk-new.pptx")) and len(media) == 1, (out, out2, package_problems(f("lk-new.pptx")), media))
    st, out = host(["new", "lk-none.pptx", "--like", "lk-deck.pptx"], w)
    with zipfile.ZipFile(f("lk-none.pptx")) as z:
        media = [n for n in z.namelist() if "/media/" in n]
    check("new --like without slides: the design only, no pictures", st == 0 and "no slides" in out and not media and not package_problems(f("lk-none.pptx")), (out, media))
    st, out = host(["slide", "lk-new.pptx", "delete", "2"], w)
    st, out = host(["slide", "lk-new.pptx", "delete", "1"], w)
    with zipfile.ZipFile(f("lk-new.pptx")) as z:
        media = [n for n in z.namelist() if "/media/" in n]
    check("slide delete: the pictures only it used go", st == 0 and not media and not package_problems(f("lk-new.pptx")), (out, media))
    # Shapes copied onto another slide: a group member, a picture (its relationship), a
    # placeholder (made a plain shape with its look).
    st, out = host(["copy", "lk-deck.pptx", "s2.sh4.sh1", "s2.sh5", "s2.sh1", "s1", "x=1cm", "y=1cm"], w)
    st2, out2 = host(["look", "lk-deck.pptx", "s1"], w)
    slide1 = read_member(f("lk-deck.pptx"), "ppt/slides/slide1.xml")
    rels1 = read_member(f("lk-deck.pptx"), "ppt/slides/_rels/slide1.xml.rels")
    check("copy: shapes onto another slide as they look",
          st == 0 and "copied s2.sh5 to s1.sh4" in out and "s1.sh3 {name=Rectangle 6} {box=19.5,12.1" in out2 and "fill=accent1" in out2
          and "s1.sh5 {name=Title 1} {box=1.0," in out2 and "(picture) {name=Picture 7} {box=26.4,1.0" in out2
          and "{alt=red square}" in out2 and "media/" in rels1 and "s1.sh5 {name=Title 1}" in out2 and "size=44pt color=accent2" in out2
          and slide1.count("<p:ph ") == 2 and not package_problems(f("lk-deck.pptx")), (out, out2, rels1))
    st, out = host(["textbox", "lk-deck.pptx", "s1", "Callout", "--like", "s2.sh4.sh1", "x=20cm", "y=1cm"], w)
    st2, out2 = host(["look", "lk-deck.pptx", "s1.sh6"], w)
    check("textbox --like: a copy of the shape with the text", st == 0 and "s1.sh6.p1: Callout" in out2 and "fill=accent1 valign=middle" in out2 and "{box=20.0,1.0" in out2, out + out2)
    st, out = host(["style", "lk-deck.pptx", "s1.sh1", "--like", "s2.sh1"], w)
    st2, out2 = host(["look", "lk-deck.pptx", "s1.sh1.p1", "s2.sh1.p1"], w)
    lks = re.findall(r"look: (.*)", out2)
    check("style --like: a shape's paragraphs like another's", st == 0 and len(lks) == 2 and lks[0] == lks[1], out + out2)
    st, out = host(["insert", "lk-report.docx", "p5", "Results", "--like", "p2"], w)
    st2, out2 = host(["read", "lk-report.docx", "p6"], w)
    check("insert --like: a paragraph in another's style", st == 0 and "p6 [heading 1]: Results" in out2, out + out2)
    st, out = host(["style", "lk-book.xlsx", "Data!A1:B1", "--like", "Summary!A1"], w)
    sheet2 = read_member(f("lk-book.xlsx"), "xl/worksheets/sheet2.xml")
    s_a1 = re.search(r'<c r="A1"[^>]* s="(\d+)"', read_member(f("lk-book.xlsx"), "xl/worksheets/sheet1.xml"))
    check("style --like in a workbook: the cell format itself", st == 0 and s_a1 and sheet2.count(f's="{s_a1.group(1)}"') == 2, (out, sheet2[:600]))
    st, out = host(["new", "lk-memo.docx", "--like", "lk-report.docx", "Memo"], w)
    st2, out2 = host(["read", "lk-memo.docx"], w)
    check("new --like for Word: styles, page and headers, no text", st == 0 and out2.startswith("p1: Memo") and "hdr1.p1:" in out2 and "fox" not in out2
          and not package_problems(f("lk-memo.docx")), out + out2)
    lo = soffice() and os.path.join(w, "lo-looks")
    if lo:
        os.makedirs(lo, exist_ok=True)
        t = lo_convert(f("lk-deck.pptx"), "txt:Text", lo) or lo_convert(f("lk-deck.pptx"), "pdf", lo)
        check("LibreOffice opens a deck with copied shapes", t is not None, t)
    else:
        skip("LibreOffice opens a deck with copied shapes", "no soffice")

# Pages laid out in headless Chromium (139, the fonts docu renders with): each [id] element's
# border box. docu's layout must put the same boxes in the same places (within 1.5 px; a table's
# columns and runs of inline text, which Chromium measures in whole pixels, left out).
LAYOUT_PAGES = {
    "flex-grid-abs.html": (r"""<!DOCTYPE html><html><head><style>
body { margin: 0; font-family: 'Liberation Sans'; font-size: 16px }
.row { display: flex; gap: 20px; padding: 10px }
.row > div { flex: 1; background: #eee; padding: 8px; border: 2px solid #333 }
.grid { display: grid; grid-template-columns: 200px 1fr 2fr; gap: 10px 16px; margin: 12px 24px }
.grid > div { background: #ddf; min-height: 30px }
.abs { position: relative; height: 100px; margin: 0 40px }
.abs > span { position: absolute; right: 10px; bottom: 5px; width: 50px; height: 20px; background: red }
h1 { margin: 20px 0 } p { margin: 10px 0 }
.center { display: flex; justify-content: center; align-items: center; height: 80px; background: #cfc }
</style></head><body>
<h1 id="h1">Heading one</h1>
<div class="row" id="row"><div id="a">Alpha beta gamma delta</div><div id="b">Short</div><div id="c" style="flex:2">A much longer text that should wrap onto more than one line when the column is narrow enough to need it.</div></div>
<div class="grid" id="grid"><div id="g1">one</div><div id="g2">two two two</div><div id="g3">three</div><div id="g4" style="grid-column: span 2">span two</div><div id="g5">five</div></div>
<p id="p1">A paragraph of plain text that is long enough to wrap across the whole width of the page at sixteen pixels, which takes quite a few words to manage, so here are some more words to be sure.</p>
<div class="abs" id="abs"><span id="dot"></span></div>
<div class="center" id="center"><span id="badge" style="padding: 4px 12px; background: #fff; display:inline-block">Centered</span></div>
<ul id="ul"><li id="li1">First item</li><li id="li2">Second item with more words</li></ul>
</body></html>
""", {"h1": [0, 20, 1280, 37], "row": [0, 77, 1280, 76], "a": [10, 87, 310, 56], "b": [340, 87, 310, 56], "c": [670, 87, 600, 56], "grid": [24, 165, 1232, 70], "g1": [24, 165, 200, 30], "g2": [240, 165, 333.3, 30], "g3": [589.3, 165, 666.7, 30], "g4": [24, 205, 549.3, 30], "g5": [589.3, 205, 666.7, 30], "p1": [0, 247, 1280, 36], "abs": [40, 293, 1200, 100], "dot": [1180, 368, 50, 20], "center": [0, 393, 1280, 80], "badge": [595, 420, 90, 26], "ul": [0, 489, 1280, 36], "li1": [40, 489, 1240, 18], "li2": [40, 507, 1240, 18]}),
    "korean-areas.html": (r"""<!DOCTYPE html><html><head><style>
:root { --gap: 16px; --pad: calc(var(--gap) * 1.5) }
body { margin: 0; font: 15px/1.4 'NanumGothic', sans-serif }
.hero { display: grid; grid-template-areas: "title title" "text pic"; grid-template-columns: 1fr 320px; gap: var(--gap); padding: var(--pad) }
.hero h2 { grid-area: title; margin: 0; font-size: 28px; letter-spacing: -0.5px }
.hero p { grid-area: text; margin: 0 }
.hero img { grid-area: pic; width: 100% }
.cards { display: grid; grid-template-columns: repeat(auto-fill, minmax(220px, 1fr)); gap: 12px; margin: 0 24px }
.card { border: 1px solid #ccc; border-radius: 8px; padding: 12px 14px; display: flex; flex-direction: column; justify-content: space-between; min-height: 110px; box-sizing: border-box }
.card h3 { margin: 0 0 6px; font-size: 17px }
.card .meta { font-size: 12px; color: #666 }
.ka { word-break: keep-all; width: 300px; margin: 10px 24px }
.wrapflex { display: flex; flex-wrap: wrap; gap: 8px; width: 420px; margin: 10px 24px }
.wrapflex span { padding: 4px 10px; background: #eef; border-radius: 12px }
.pseudo li::before { content: "✓ "; color: green }
.pseudo { list-style: none; padding-left: 24px }
.calc { width: calc(50% - 2 * 24px); margin-left: 24px; height: 40px; background: #fee }
.mc { margin: 30px 0 } .mc2 { margin: 20px 0 10px }
</style></head><body>
<section class="hero" id="hero"><h2 id="ht">새로운 기능 소개 — 문서를 자동으로 만들기</h2><p id="hp">에이전트가 HTML과 CSS로 레이아웃을 설명하면 docu가 슬라이드의 도형으로 바꿉니다. 상대적인 위치를 쓰기 때문에 좌표를 직접 계산할 필요가 없습니다. Flexbox와 Grid를 그대로 씁니다.</p><img id="hi" src="pic.png"></section>
<div class="cards" id="cards">
 <div class="card" id="k1"><h3 id="k1h">문서 읽기</h3><div class="meta" id="k1m">read, find, look</div></div>
 <div class="card" id="k2"><h3 id="k2h">스타일 보기와 같은 스타일로 만들기</h3><div class="meta">look --like copy</div></div>
 <div class="card" id="k3"><h3>렌더링</h3><div class="meta" id="k3m">PDF PNG SVG 로 내보내기와 미리보기</div></div>
 <div class="card" id="k4"><h3>변환</h3><div class="meta">doc → docx, hwp ↔ hwpx</div></div>
 <div class="card" id="k5"><h3>HTML</h3><div class="meta">in and out</div></div>
</div>
<p class="ka" id="ka">한국어 문장은 단어 단위로 줄을 바꿀 때 더 읽기 쉽습니다. keep-all을 쓰면 어절이 잘리지 않습니다.</p>
<p class="ka" id="kn" style="word-break: normal">한국어 문장은 단어 단위로 줄을 바꿀 때 더 읽기 쉽습니다. normal은 음절 사이에서도 줄을 바꿉니다.</p>
<div class="wrapflex" id="wf"><span id="t1">HTML</span><span>CSS</span><span id="t3">Flexbox</span><span>Grid</span><span>absolute</span><span id="t6">calc()</span><span>var()</span><span id="t8">::before</span></div>
<ul class="pseudo" id="ps"><li id="ps1">첫째 항목</li><li id="ps2">둘째 항목은 조금 더 깁니다</li></ul>
<div class="calc" id="calc"></div>
<div class="mc" id="mc1">margin collapse a</div><div class="mc2" id="mc2">margin collapse b</div>
</body></html>
""", {"hero": [0, 0, 1280, 283.2], "ht": [24, 24, 1232, 39.2], "hp": [24, 79.2, 896, 180], "hi": [936, 79.2, 320, 180], "cards": [24, 283.2, 1232, 110], "k1": [24, 283.2, 236.8, 110], "k1h": [39, 296.2, 206.8, 23.8], "k1m": [39, 363.4, 206.8, 16.8], "k2": [272.8, 283.2, 236.8, 110], "k2h": [287.8, 296.2, 206.8, 47.6], "k3": [521.6, 283.2, 236.8, 110], "k3m": [536.6, 363.4, 206.8, 16.8], "k4": [770.4, 283.2, 236.8, 110], "k5": [1019.2, 283.2, 236.8, 110], "ka": [24, 403.2, 300, 63], "kn": [24, 476.2, 300, 63], "wf": [24, 549.2, 420, 66], "t1": [24, 549.2, 61, 29], "t3": [147, 549.2, 74, 29], "t6": [373, 549.2, 56, 29], "ps": [0, 630.2, 1280, 42], "ps1": [24, 630.2, 1256, 21], "ps2": [24, 651.2, 1256, 21], "calc": [24, 687.2, 592, 40], "mc1": [0, 757.2, 1280, 21], "mc2": [0, 808.2, 1280, 21]}),
    "tables-lists.html": (r"""<!DOCTYPE html><html><head><style>
body { margin: 0; font: 14px 'Liberation Sans' }
table { margin: 10px 20px; border-collapse: collapse }
td, th { border: 1px solid #999; padding: 6px 10px }
.t2 { width: 600px; border-collapse: separate; border-spacing: 4px }
.mixed { margin: 10px 20px; width: 500px; line-height: 1.5 }
.mixed b { font-size: 20px } .mixed small { font-size: 10px }
pre { margin: 10px 20px; font: 13px 'Liberation Mono' }
.stack { position: relative; width: 400px; height: 150px; margin: 10px 20px; border: 3px solid #000 }
.stack .a { position: absolute; inset: 10px 20px auto auto; width: 30%; height: 40px }
.stack .b { position: absolute; left: 50%; top: 50%; width: 100px; height: 50px; margin: -25px 0 0 -50px }
.stack .c { position: absolute; bottom: 0; left: 0; right: 0; height: 20px }
.col { display: flex; flex-direction: column; height: 200px; width: 200px; margin: 10px 20px; gap: 5px }
.col div { flex: 1 1 0 } .col .fixed { flex: 0 0 30px }
.aspect { width: 160px; aspect-ratio: 16 / 9; margin: 0 20px }
.indent { text-indent: 2em; width: 300px; margin: 10px 20px }
ol ol { list-style: lower-alpha }
.bb { box-sizing: border-box; width: 200px; padding: 20px; border: 5px solid; margin: 5px 20px }
.maxw { max-width: 300px; margin: 5px auto }
</style></head><body>
<table id="tb"><tr><th id="th1">Name</th><th>Value</th><th id="th3">Notes</th></tr>
<tr><td id="c1">alpha</td><td id="c2" rowspan="2">1,234</td><td>first row with a longer note</td></tr>
<tr><td id="c4">beta</td><td id="c6">second</td></tr>
<tr><td colspan="2" id="c7">spanning two columns</td><td id="c9">end</td></tr></table>
<table class="t2" id="tb2"><tr><td id="d1">short</td><td id="d2">a little longer content here</td></tr><tr><td id="d3">x</td><td id="d4">y</td></tr></table>
<p class="mixed" id="mx">Mixed <b id="mb">bigger bold</b> and <small>small</small> text on lines that wrap because the paragraph is narrow enough for that to happen twice.</p>
<pre id="pre">line one
    indented line two
line three</pre>
<div class="stack" id="st"><div class="a" id="sa"></div><div class="b" id="sb"></div><div class="c" id="sc"></div></div>
<div class="col" id="col"><div id="c_1">a</div><div class="fixed" id="c_2">b</div><div id="c_3">c</div></div>
<div class="aspect" id="asp"></div>
<p class="indent" id="ind">Indented first line of a paragraph that wraps onto a second line.</p>
<ol id="ol"><li id="o1">one<ol><li id="o1a">nested a</li><li>nested b</li></ol></li><li id="o2">two</li></ol>
<div class="bb" id="bb">box</div>
<div class="maxw" id="mw">centered by auto margins</div>
</body></html>
""", {"tb2": [20, 137, 600, 72], "d1": [24, 141, 131.8, 30], "d2": [159.8, 141, 456.2, 30], "d3": [24, 175, 131.8, 30], "d4": [159.8, 175, 456.2, 30], "pre": [20, 280, 1240, 45], "st": [20, 335, 406, 156], "sa": [283, 348, 120, 40], "sb": [173, 388, 100, 50], "sc": [23, 468, 400, 20], "col": [20, 501, 200, 200], "c_1": [20, 501, 200, 80], "c_2": [20, 586, 200, 30], "c_3": [20, 621, 200, 80], "asp": [20, 711, 160, 90], "ind": [20, 811, 300, 32], "ol": [0, 857, 1280, 64], "o1": [40, 857, 1240, 48], "o1a": [80, 873, 1200, 16], "o2": [40, 905, 1240, 16], "bb": [20, 935, 200, 66], "mw": [490, 1006, 300, 16]}),
}


def png(w, h, rgb=(128, 64, 32)):
    raw = b"".join(b"\x00" + bytes(rgb) * w for _ in range(h))
    def chunk(t, d):
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")


def html(w, o, f):
    """HTML and CSS in and out: layout as Chromium's, pages made into slides, Word paragraphs and
    sheet cells, and documents written out as HTML."""
    with open(f("pic.png"), "wb") as fh:
        fh.write(png(320, 180))
    # The layout engine against the browser.
    for name, (page, want) in LAYOUT_PAGES.items():
        with open(f(name), "w", encoding="utf-8") as fh:
            fh.write(page)
        st, out = host(["layout", name, "1280", "720", "--json"], w)
        got = {r["id"]: [r["x"], r["y"], r["w"], r["h"]] for r in json.loads(out)} if st == 0 else {}
        bad = [(k, v, got.get(k)) for k, v in want.items() if got.get(k) is None or max(abs(a - b) for a, b in zip(v, got[k])) > 1.5]
        check(f"layout as Chromium lays out {name} ({len(want)} boxes)", st == 0 and not bad, bad or out)
    # A page into a slide: shapes, theme colors, a placeholder, a group, a picture, a table.
    shutil.copyfile(o("deck.pptx"), f("ht-deck.pptx"))
    host(["slide", "ht-deck.pptx", "add"], w)
    page = """<style>
      body { padding: 140px 60px 40px; box-sizing: border-box; display: grid; grid-template-columns: 1fr 1fr 300px; gap: 24px }
      .card { background: var(--bg1); border-radius: 12px; padding: 20px; box-shadow: 0 6px 18px rgba(0,0,0,.2); border-top: 5px solid var(--accent1) }
      .card h3 { margin: 0 0 8px; font-size: 24px; color: var(--accent1) } .card p { margin: 0; font-size: 16px }
      ul { margin: 0; padding-left: 24px } table { border-collapse: collapse } td { border: 1px solid var(--accent2); padding: 4px 8px }
    </style>
    <h1 data-ph="title">From <b>HTML</b></h1>
    <div class="card"><h3>Layout</h3><p>Flexbox and grid, no coordinates.</p></div>
    <div class="card" data-group id="list-card"><ul><li>One</li><li>Two</li></ul><svg width="40" height="40" viewBox="0 0 10 10"><circle cx="5" cy="5" r="4" fill="red"/></svg></div>
    <div><img src="pic.png" style="width: 100%; border-radius: 8px"><table><tr><td>a</td><td>1</td></tr><tr><td>b</td><td>2</td></tr></table></div>"""
    with open(f("ht-page.html"), "w", encoding="utf-8") as fh:
        fh.write(page)
    st, out = host(["insert", "ht-deck.pptx", "s3", "--html", "ht-page.html"], w)
    with zipfile.ZipFile(f("ht-deck.pptx")) as z:
        slide = next((z.read(n).decode() for n in z.namelist() if re.match(r"ppt/slides/slide\d+\.xml$", n) and b"list-card" in z.read(n)), "")
    st2, out2 = host(["read", "ht-deck.pptx", "s3"], w)
    check("insert --html: a page made into shapes on a slide",
          st == 0 and "placeholder \"From HTML\"" in out and "card 1: text" in out and "list-card: group of" in out and "table 2x2" in out
          and '<a:schemeClr val="accent1"/>' in slide and 'prst="roundRect"' in slide and "<a:outerShdw" in slide and "<a:buChar" in slide
          and "svgBlip" in slide and "<p:grpSp>" in slide and "<a:tbl>" in slide and "From HTML" in out2 and not package_problems(f("ht-deck.pptx")), (out, out2))
    # A slide out as HTML, and back onto a slide of a copy: the same shapes and text.
    st, out = host(["html", "ht-deck.pptx", "s2"], w)
    check("html: a slide as positioned HTML with the theme's variables",
          st == 0 and 'class="slide" data-addr="s2"' in out and 'data-addr="s2.sh1"' in out and "--accent1: #4472C4;" in out
          and "var(--font-minor)" in out and 'data-ph="title"' in out, out[:2000])
    with open(f("ht-s2.html"), "w", encoding="utf-8") as fh:
        fh.write(out)
    st, out = host(["new", "ht-rt.pptx", "--like", "ht-deck.pptx", "--slides", "2"], w)
    st, out = host(["set", "ht-rt.pptx", "s1", "--html", "ht-s2.html"], w)
    _, la = host(["read", "ht-deck.pptx", "s2"], w)
    _, lb = host(["read", "ht-rt.pptx", "s1"], w)
    shapes = lambda t, s: len(re.findall(rf"^  {s}\.sh\d+ ", t, re.M))  # noqa: E731
    texts = lambda t: re.findall(r"\.p\d+(?: \{[^}]*\})*: (.*)", t)  # noqa: E731
    check("set --html: a slide written out and read back keeps its shapes and text",
          st == 0 and texts(la) == texts(lb) and shapes(la, "s2") == shapes(lb, "s1") and "{level=2}" in lb and "(group)" in lb and not package_problems(f("ht-rt.pptx")), (out, la, lb))
    st, out = host(["html", "ht-deck.pptx", "--css"], w)
    check("html --css: the deck's style sheet alone", st == 0 and out.startswith("/*") and "<section" not in out and ":root" in out, out[:500])
    # Word: styles by tag and class, lists, a table, a picture; and the document out as HTML.
    shutil.copyfile(o("report.docx"), f("ht-report.docx"))
    frag = """<h2>Findings</h2><p>Plain <b>bold</b> and <a href="https://example.com">a link</a>.</p>
    <ul><li>first</li><li>second</li></ul>
    <table style="border-collapse: collapse"><tr><th style="background: var(--accent1); color: white">K</th><th>V</th></tr><tr><td colspan="2">both</td></tr></table>
    <p style="text-align: center"><img src="pic.png" width="160"></p>"""
    with open(f("ht-frag.html"), "w", encoding="utf-8") as fh:
        fh.write(frag)
    st, out = host(["insert", "ht-report.docx", "p2", "--html", "ht-frag.html"], w)
    st2, out2 = host(["read", "ht-report.docx"], w)
    doc = read_member(f("ht-report.docx"), "word/document.xml")
    check("insert --html into Word: headings in their styles, lists, a table, a picture",
          st == 0 and "[heading 2]: Findings" in out2 and out2.count("{list=") >= 2 and "(table)" in out2 and "w:gridSpan" in doc and 'w:themeColor="accent1"' in doc
          and "<w:hyperlink" in doc and "[image]" in out2 and not package_problems(f("ht-report.docx")), (out, out2))
    st, out = host(["html", "ht-report.docx"], w)
    check("html: a Word document with its styles as classes", st == 0 and 'class="Heading2"' in out and ".Heading1 {" in out and "<li " in out and "<table" in out, out[:1500])
    # Excel: a table at a cell; and a range out as HTML.
    shutil.copyfile(o("book.xlsx"), f("ht-book.xlsx"))
    tbl = """<table><tr><th style="background: #0E8FA3; color: white">Q</th><th>Sum</th></tr>
    <tr><td>1</td><td data-numfmt="#,##0.0">1234.5</td></tr><tr><td colspan="2" style="border-top: 2px solid black">=H3*2</td></tr></table>"""
    with open(f("ht-table.html"), "w", encoding="utf-8") as fh:
        fh.write(tbl)
    st, out = host(["insert", "ht-book.xlsx", "Summary!H2", "--html", "ht-table.html"], w)
    st2, out2 = host(["read", "ht-book.xlsx", "Summary!H2:I4"], w)
    check("insert --html into a sheet: values, formats, merges",
          st == 0 and "inserted Summary!H2:I4" in out and "Summary!I3 {value=1234.5}: 1,234.5" in out2 and "{=H3*2}" in out2 and not package_problems(f("ht-book.xlsx")), (out, out2))
    st, out = host(["html", "ht-book.xlsx", "Summary!H2:I4"], w)
    check("html: a range as a table with its cell formats", st == 0 and 'data-numfmt="#,##0.0"' in out and "background: #0E8FA3" in out and 'colspan="2"' in out, out[-1500:])
    lo = soffice() and os.path.join(w, "lo-html")
    if lo:
        os.makedirs(lo, exist_ok=True)
        for n in ("ht-deck.pptx", "ht-report.docx", "ht-book.xlsx"):
            t = lo_convert(f(n), "pdf", lo)
            check(f"LibreOffice opens {n} made from HTML", t is not None, t)
    else:
        skip("LibreOffice opens the documents made from HTML", "no soffice")


def main():
    if not os.path.exists(HOST):
        print(f"missing {HOST} (cargo build --target-dir build/host)", file=sys.stderr)
        return 1
    w = workdir("docu-host-")
    fixtures(w)
    orig = os.path.join(w, "orig")
    os.mkdir(orig)
    for n in os.listdir(w):
        if os.path.isfile(os.path.join(w, n)):
            shutil.copyfile(os.path.join(w, n), os.path.join(orig, n))
    o = lambda n: os.path.join(orig, n)  # noqa: E731
    f = lambda n: os.path.join(w, n)  # noqa: E731

    # ── Word: partial edits ────────────────────────────────────────────────────────────────
    st, out = host(["replace", "report.docx", "lazy dog", "sleepy cat"], w)
    check("docx replace", st == 0 and "replaced 1 occurrence in p3" in out, out)
    check("docx replace: only document.xml changes", changed_parts(o("report.docx"), f("report.docx")) == ["word/document.xml"],
          changed_parts(o("report.docx"), f("report.docx")))
    old, new = read_member(o("report.docx"), "word/document.xml"), read_member(f("report.docx"), "word/document.xml")
    check("docx replace: only inside the paragraph", only_within(old, new, "w:p"))
    shutil.copyfile(f("report.docx"), f("step1.docx"))
    st, out = host(["style", "report.docx", "p3", "bold", "color=#C00000", "--match", "brown fox"], w)
    check("docx style --match", st == 0 and "styled p3" in out, out)
    check("docx style: styles.xml kept", changed_parts(f("step1.docx"), f("report.docx")) == ["word/document.xml"])
    st, out = host(["read", "report.docx", "p3", "--runs"], w)
    check("docx style: a run of its own", re.search(r'"brown fox" bold color=C00000', out) is not None, out)
    st, out = host(["replace", "report.docx", "Revenue", "Sales", "--in", "hdr1"], w)
    check("replace --in with no match fails", st != 0 and "nothing written" in out, out)
    st, out = host(["replace", "report.docx", "2023", "2024", "--expect", "3"], w)
    check("replace --expect fails on a count mismatch", st != 0 and "expected 3" in out, out)
    st, out = host(["replace", "report.docx", "2023", "2024", "--expect", "8"], w)
    check("replace across stories", st == 0 and "hdr1.p1" in out and "fn1.p1" in out, out)
    st, out = host(["insert", "report.docx", "p2", "Overview", "style=Heading 2"], w)
    st2, out2 = host(["read", "report.docx", "p3"], w)
    check("docx insert with a style", st == 0 and "[heading 2]: Overview" in out2, out + out2)
    st, out = host(["insert", "report.docx", "p3", "One\n\nTwo"], w)
    check("insert: one paragraph per line, blank lines dropped", st == 0 and "inserted p4, p5" in out, out)
    st, out = host(["style", "report.docx", "p4-5", "list=number"], w)
    st2, out2 = host(["read", "report.docx", "p4-5"], w)
    check("docx list=number", st == 0 and out2.count("{list=") == 2, out + out2)
    st, out = host(["table", "report.docx", "p5", "A|B;1|2", "--header"], w)
    check("docx table", st == 0 and "inserted table t1" in out, out)
    st, out = host(["image", "report.docx", "p1", "pic.png", "w=2cm", "alt=Logo"], w)
    check("docx image", st == 0 and "inserted a picture (2.0x1.0cm) in p2" in out, out)
    names = zipfile.ZipFile(f("report.docx")).namelist()
    check("docx image: a media part", any(n.startswith("word/media/image") for n in names), names)
    st, out = host(["set", "report.docx", "t2.r3.c3", "x"], w)
    check("docx set in a merged cell warns", st == 0 and "vertical merge" in out, out)

    # ── Excel ──────────────────────────────────────────────────────────────────────────────
    st, out = host(["set", "book.xlsx", "Summary!B2", "1500"], w)
    check("xlsx set", st == 0, out)
    parts = changed_parts(o("book.xlsx"), f("book.xlsx"))
    check("xlsx set: the sheet, the workbook (recalc flags), no shared strings", "xl/worksheets/sheet1.xml" in parts
          and "xl/sharedStrings.xml" not in parts and "xl/styles.xml" not in parts, parts)
    st, out = host(["read", "book.xlsx", "Summary!D2"], w)
    check("xlsx: formulas recalculated on save", "{value=2850.5}" in out, out)
    st, out = host(["style", "book.xlsx", "Summary!B2:C4", "numfmt=#,##0", "bold"], w)
    st2, out2 = host(["read", "book.xlsx", "Summary!B2"], w)
    check("xlsx style numfmt", st == 0 and out2.rstrip().endswith(": 1,500"), out + out2)
    # A row between Revenue (2) and Cost (3): Profit's =B2-B3 becomes =B2-B4 on row 5.
    st, out = host(["insert", "book.xlsx", "Summary!2:2", "Rent|300|300"], w)
    st2, out2 = host(["read", "book.xlsx", "Summary!A3:B5"], w)
    check("xlsx insert rows moves formulas", st == 0 and "Summary!A3: Rent" in out2 and "{=B2-B4}" in out2, out + out2)
    st, out = host(["set", "book.xlsx", "Summary!G1", "Year|Amount;2024|=B2*2"], w)
    st2, out2 = host(["read", "book.xlsx", "Summary!H2"], w)
    check("xlsx set a block with a formula", st == 0 and "{=B2*2}" in out2 and "3000" in out2, out + out2)
    if soffice():
        lo = os.path.join(w, "lo")
        os.mkdir(lo)
        c = lo_convert(f("book.xlsx"), "csv", lo)
        rows = list(csv.reader(io.open(c, encoding="utf-8", errors="replace"))) if c else []
        check("LibreOffice opens the xlsx with the edits", any(r[:1] == ["Rent"] for r in rows) and any("3000" in "".join(r) for r in rows), rows[:8])
    else:
        skip("LibreOffice checks", "no soffice")

    # ── PowerPoint ─────────────────────────────────────────────────────────────────────────
    st, out = host(["replace", "deck.pptx", "Highlights", "Key points"], w)
    check("pptx replace: only the slide changes", st == 0 and changed_parts(o("deck.pptx"), f("deck.pptx")) == ["ppt/slides/slide2.xml"],
          changed_parts(o("deck.pptx"), f("deck.pptx")))
    st, out = host(["slide", "deck.pptx", "add", "--layout", "Title and Content", "--title", "Next"], w)
    st2, out2 = host(["read", "deck.pptx", "s3"], w)
    check("pptx slide add", st == 0 and "s3.sh1.p1: Next" in out2, out + out2)
    st, out = host(["set", "deck.pptx", "s3.sh2", "A\nB\nC"], w)
    st2, out2 = host(["read", "deck.pptx", "s3.sh2"], w)
    check("pptx set a body: a paragraph per line", st == 0 and "s3.sh2.p3: C" in out2, out + out2)
    st, out = host(["image", "deck.pptx", "s2.sh5", "pic.png"], w)
    st2, out2 = host(["read", "deck.pptx", "s2.sh5"], w)
    check("pptx replace a picture, fitted in its box", st == 0 and "2.8x1.4cm" in out2, out + out2)
    st, out = host(["read", "deck.pptx", "s2.sh[Title 1]"], w)
    check("pptx shape by name", st == 0 and "Key points" in out, out)

    # ── looks, and new content in a document's own style ───────────────────────────────────
    looks(w, o, f)
    html(w, o, f)

    # ── charts ─────────────────────────────────────────────────────────────────────────────
    st, out = host(["chart", "charts.pptx", "s1.sh2"], w)
    check("chart: show", st == 0 and 'series 1 "Sales": 4.3 | 2.5 | 3.5' in out and "(Sheet1!$B$2:$B$4)" in out, out)
    st, out = host(["chart", "charts.pptx", "s1.sh2", "data", "Quarter|Sales|Cost;Q1|8|5;Q2|3|2;Q3|9|4;Q4|7|3"], w)
    check("chart: new data, its data sheet too", st == 0 and "2 series × 4 categories" in out and "data sheet" in out, out)
    st, out = host(["chart", "charts.pptx", "s1.sh2", "title", "Sales and cost"], w)
    st2, out2 = host(["chart", "charts.pptx", "s1.sh2"], w)
    check("chart: title", st == 0 and 'title "Sales and cost"' in out2 and 'series 2 "Cost": 5 | 2 | 4 | 3   (Sheet1!$C$2:$C$5)' in out2, out + out2)
    changed = changed_parts(o("charts.pptx"), f("charts.pptx"))
    check("chart edit: only the chart and its workbook change", changed == ["ppt/charts/chart1.xml", "ppt/embeddings/Microsoft_Excel_Worksheet.xlsx"], changed)
    with zipfile.ZipFile(f("charts.pptx")) as z:
        emb = z.read("ppt/embeddings/Microsoft_Excel_Worksheet.xlsx")
    with open(f("emb.xlsx"), "wb") as e:
        e.write(emb)
    st, out = host(["read", "emb.xlsx"], w)
    table = read_member(f("emb.xlsx"), "xl/tables/table1.xml")
    check("chart: the data sheet and its table", "Sheet1!C5: 3" in out and 'ref="A1:C5"' in table and 'name="Cost"' in table, out + table)
    if soffice():
        lo = os.path.join(w, "lo3")
        os.mkdir(lo)
        p = lo_convert(f("charts.pptx"), "odp", lo)
        content = read_member(p, "Object 1/content.xml") if p and "Object 1/content.xml" in zipfile.ZipFile(p).namelist() else ""
        check("LibreOffice reads the edited chart", "Cost" in content and "Q4" in content, content[:300] or p)

    # ── the old formats ────────────────────────────────────────────────────────────────────
    st, out = host(["replace", "report.doc", "lazy dog", "sleepy cat"], w)
    check(".doc replace", st == 0 and "p3" in out, out)
    st, out = host(["insert", "report.doc", "p3", "Inserted paragraph."], w)
    st2, out2 = host(["read", "report.doc", "p3-4"], w)
    check(".doc insert", st == 0 and "p4: Inserted paragraph." in out2 and "sleepy cat" in out2, out + out2)
    st, out = host(["set", "book.xls", "Summary!B2", "1500"], w)
    st2, out2 = host(["read", "book.xls", "Summary!D2"], w)
    check(".xls set recalculates", st == 0 and "2850.5" in out2.replace(",", ""), out + out2)
    st, out = host(["replace", "deck.ppt", "Highlights", "Key points"], w)
    st2, out2 = host(["read", "deck.ppt", "s2"], w)
    check(".ppt replace", st == 0 and "Key points of 2023" in out2, out + out2)
    if soffice():
        lo = os.path.join(w, "lo2")
        os.mkdir(lo)
        t = lo_convert(f("report.doc"), "txt:Text (encoded):UTF8", lo)
        text = open(t, encoding="utf-8", errors="replace").read() if t else ""
        check("LibreOffice reads the edited .doc", "sleepy cat" in text and "Inserted paragraph." in text, text[:600])
        c = lo_convert(f("book.xls"), "csv", lo)
        text = open(c, encoding="utf-8", errors="replace").read() if c else ""
        check("LibreOffice reads the edited .xls", "1500" in text.replace(",", ""), text[:400])
        p = lo_convert(f("deck.ppt"), "pptx", lo)
        text = read_member(p, "ppt/slides/slide2.xml") if p else ""
        check("LibreOffice reads the edited .ppt", "Key points" in text, text[:400])

    # ── new, convert, render ───────────────────────────────────────────────────────────────
    for name, text in (("n.docx", "Plan"), ("n.xlsx", "1"), ("n.pptx", "Deck")):
        st, out = host(["new", name, text], w)
        st2, out2 = host(["read", name], w)
        check(f"new {name}", st == 0 and (text in out2), out + out2)
    st, out = host(["new", "n.docx"], w)
    check("new refuses to overwrite", st != 0 and "--force" in out, out)
    for src, dst, want in (("report.doc", "c.docx", "sleepy cat"), ("book.xls", "c.xlsx", "Revenue"), ("deck.ppt", "c.pptx", "Key points"),
                           ("report.docx", "c.md", "# Annual Report"), ("book.xlsx", "c.csv", "Rent")):
        st, out = host(["convert", src, dst], w)
        st2, out2 = (0, open(f(dst), encoding="utf-8").read()) if dst.endswith((".md", ".csv")) else host(["text", dst], w)
        check(f"convert {src} → {dst}", st == 0 and want in out2, out + out2[:500])
    for src in ("report.docx", "book.xlsx", "deck.pptx", "report.doc", "book.xls", "deck.ppt"):
        st, out = host(["render", src, "-o", f"r-{src}.png", "--ppi", "30"], w)
        pages = [n for n in os.listdir(w) if n.startswith(f"r-{src}") and n.endswith(".png")]
        check(f"render {src}", st == 0 and pages and all(os.path.getsize(f(n)) > 200 for n in pages), out)
    # A metafile picture is drawn (as SVG): its rectangle in its brush's color.
    emf(f("box.emf"))
    host(["new", "m.docx"], w)
    st, out = host(["image", "m.docx", "p1", "box.emf"], w)
    st2, out2 = host(["render", "m.docx", "-o", "m.png", "--ppi", "96"], w)
    wpx, hpx, rows = png_pixels(f("m.png"))
    green = sum(1 for r in rows for px in r if abs(px[0] - 0x20) < 8 and abs(px[1] - 0xA0) < 8 and abs(px[2] - 0x40) < 8)
    check("an EMF picture is drawn", st == 0 and st2 == 0 and "2.6x2.6cm" in out and 5000 < green < 8000, (out, out2, green))
    st, out = host(["render", "report.docx", "-o", "r.pdf"], w)
    check("render PDF", st == 0 and open(f("r.pdf"), "rb").read(5) == b"%PDF-", out)
    rendered_html(w, f)
    w2 = workdir("docu-shown-")
    fixtures(w2)
    shown(w2, lambda n: os.path.join(w2, n))
    return summary()


if __name__ == "__main__":
    sys.exit(main())

#!/usr/bin/env python3
"""Writes the sample books of the macOS scenarios into a folder (standard library only, so it runs on a stock Mac):

  make-samples.py OUTDIR

* `Café ñoño 日本語 ☕ book.epub`: non-ASCII name with spaces, 3 chapters, a footnote (ZEBRAFOOT), an image, own CSS
* `case-collision.epub`: two chapters whose names differ only in case (one file on APFS's default case-insensitive volume)
* `Comic Ünï.cbz`, `tale.fb2`, `plain.md`, `Hörbuch ☕/Teil 1.wav`, `Teil 2.wav` (an audiobook folder)
"""
import math
import os
import struct
import sys
import wave
import zipfile
import zlib

out = sys.argv[1]
os.makedirs(out, exist_ok=True)


def png(rgb, size=(300, 450)):
    w, h = size
    row = b"\x00" + bytes(rgb) * w
    raw = row * h

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)

    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")


CONT = ('<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">'
        '<rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>')


def epub(path, title, author, chapters, extra=(), manifest_extra=""):
    items = "".join(f'<item id="c{i}" href="{h}" media-type="application/xhtml+xml"/>' for i, (h, _) in enumerate(chapters))
    spine = "".join(f'<itemref idref="c{i}"/>' for i in range(len(chapters)))
    uid = "urn:uuid:%08x-0000-4000-8000-000000000000" % (zlib.crc32(title.encode()) & 0xFFFFFFFF)
    opf = ('<?xml version="1.0" encoding="utf-8"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">'
           f'<metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">{uid}</dc:identifier><dc:title>{title}</dc:title>'
           f'<dc:creator>{author}</dc:creator><dc:language>en</dc:language></metadata><manifest>{items}{manifest_extra}'
           f'<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/></manifest><spine>{spine}</spine></package>')
    nav = ('<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">'
           '<head><title>nav</title></head><body><nav epub:type="toc"><ol>'
           + "".join(f'<li><a href="{h}">Chapter {i + 1}</a></li>' for i, (h, _) in enumerate(chapters)) + '</ol></nav></body></html>')
    with zipfile.ZipFile(path, "w") as z:
        z.writestr("mimetype", "application/epub+zip", zipfile.ZIP_STORED)
        z.writestr("META-INF/container.xml", CONT)
        z.writestr("OEBPS/content.opf", opf)
        z.writestr("OEBPS/nav.xhtml", nav)
        for h, body in chapters:
            z.writestr("OEBPS/" + h, '<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml" '
                       'xmlns:epub="http://www.idpf.org/2007/ops"><head><title>t</title><link rel="stylesheet" href="s.css"/></head>'
                       f"<body>{body}</body></html>")
        for n, data in extra:
            z.writestr("OEBPS/" + n, data)


PARA = "Paragraph {p} of chapter {c}: the quick brown fox jumps over the lazy dog while readers admire the café and the naïve jalapeño crêpe. "


def body(c, n=30):
    return f"<h1>Chapter {c}</h1>" + "".join(f"<p>{PARA.format(p=p, c=c) * 3}</p>" for p in range(1, n))


note = ('<p>Footnote reference<a epub:type="noteref" href="#fn1" id="r1">1</a> in the text, and an image: '
        '<img src="img.png" alt="red square"/></p><aside epub:type="footnote" id="fn1"><p>The footnote body says ZEBRAFOOT.</p></aside>')
epub(os.path.join(out, "Café ñoño 日本語 ☕ book.epub"), "Café ñoño 日本語", "Zoë Müller",
     [("c1.xhtml", body(1) + note), ("c2.xhtml", body(2)), ("c3.xhtml", body(3))],
     extra=[("img.png", png((200, 0, 0))), ("s.css", "p{text-indent:1em} h1{color:#aa0000}")],
     manifest_extra='<item id="img" href="img.png" media-type="image/png"/><item id="css" href="s.css" media-type="text/css"/>')
epub(os.path.join(out, "case-collision.epub"), "Case Collision", "Cas E",
     [("Text/Ch.xhtml", "<h1>UPPER</h1><p>This is the upper-case chapter file.</p>"),
      ("text/ch.xhtml", "<h1>lower</h1><p>This is the lower-case chapter file.</p>")],
     extra=[("Text/s.css", ""), ("text/s.css", "")])
with zipfile.ZipFile(os.path.join(out, "Comic Ünï.cbz"), "w") as z:
    for i, c in enumerate([(50, 80, 170), (170, 80, 50), (50, 170, 80)], 1):
        z.writestr(f"page{i:02d}.png", png(c))
with open(os.path.join(out, "tale.fb2"), "w", encoding="utf-8") as f:
    f.write('<?xml version="1.0" encoding="utf-8"?><FictionBook xmlns="http://www.gribuser.ru/xml/fictionbook/2.0"><description><title-info>'
            '<genre>prose</genre><author><first-name>Fyodor</first-name><last-name>Test</last-name></author><book-title>FB2 Tale</book-title>'
            '<lang>en</lang></title-info></description><body><section><title><p>One</p></title>'
            + "".join(f"<p>Sentence number {i} of the FB2 tale about a long journey.</p>" for i in range(60)) + "</section></body></FictionBook>")
with open(os.path.join(out, "plain.md"), "w", encoding="utf-8") as f:
    f.write('---\ntitle: "Markdown Mac"\nauthor: "Mark Down"\nlanguage: en\n---\n'
            + "".join(f"# Chapter {c}\n\n" + "".join(f"Paragraph {p} of chapter {c} about functionality.\n\n" for p in range(1, 25)) for c in (1, 2)))
ab = os.path.join(out, "Hörbuch ☕")
os.makedirs(ab, exist_ok=True)
for n in (1, 2):
    w = wave.open(os.path.join(ab, f"Teil {n}.wav"), "wb")
    w.setnchannels(1)
    w.setsampwidth(2)
    w.setframerate(22050)
    w.writeframes(b"".join(struct.pack("<h", int(3000 * math.sin(2 * math.pi * (300 + 100 * n) * i / 22050))) for i in range(22050 * 3)))
    w.close()

# the two Markdown books the Linux UI scenarios start from (ui-tests.sh): the scenarios that begin with `@S@/ui` import this folder
ui = os.path.join(out, "ui")
os.makedirs(ui, exist_ok=True)
for fn, title, author in (("book.md", "UI Test Book", "Test Author"), ("second.md", "Second Book", "Other Author")):
    with open(os.path.join(ui, fn), "w", encoding="utf-8") as f:
        f.write(f'---\ntitle: "{title}"\nauthor: "{author}"\nlanguage: en\n---\n')
        for c in (1, 2, 3):
            f.write(f"# Chapter {c}\n\n")
            for p in range(1, 26):
                f.write(f"Paragraph {p} of chapter {c} talks about functionality, readers and the world around them in plain words.\n\n")

# a small text PDF (hand written objects, Helvetica, 4 pages with a title and an author) for the PDF reader scenarios
pdfdir = os.path.join(out, "pdf")
os.makedirs(pdfdir, exist_ok=True)


def make_pdf(path, pages):
    objs = []

    def add(b):
        objs.append(b)
        return len(objs)

    add(b"")  # catalog placeholder (1)
    add(b"")  # pages placeholder (2)
    font = add(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>")
    info = add(b"<< /Title (The Fox Papers) /Author (Ada Reader) >>")
    kids = []
    for i, lines in enumerate(pages):
        txt = "BT /F1 18 Tf 72 720 Td 22 TL " + " ".join(f"({ln}) Tj T*" for ln in lines) + " ET"
        c = add(f"<< /Length {len(txt)} >>\nstream\n{txt}\nendstream".encode())
        p = add(f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {c} 0 R /Resources << /Font << /F1 {font} 0 R >> >> >>".encode())
        kids.append(p)
    objs[0] = b"<< /Type /Catalog /Pages 2 0 R >>"
    objs[1] = f"<< /Type /Pages /Kids [{' '.join(f'{k} 0 R' for k in kids)}] /Count {len(kids)} >>".encode()
    data = b"%PDF-1.4\n"
    offs = []
    for i, o in enumerate(objs, 1):
        offs.append(len(data))
        data += f"{i} 0 obj\n".encode() + o + b"\nendobj\n"
    xref = len(data)
    data += f"xref\n0 {len(objs) + 1}\n0000000000 65535 f \n".encode() + b"".join(f"{o:010d} 00000 n \n".encode() for o in offs)
    data += f"trailer\n<< /Size {len(objs) + 1} /Root 1 0 R /Info {info} 0 R >>\nstartxref\n{xref}\n%%EOF\n".encode()
    open(path, "wb").write(data)


make_pdf(os.path.join(pdfdir, "story.pdf"), [[f"Page {n}: the quick brown fox jumps over the lazy dog", "Foxes are quick and the dog is lazy"] for n in range(1, 5)])

# generated books of the repository's own makers (standard library only): a vertical Japanese book, the page-marks book
import subprocess

_b = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
for _dir, _script, _args, _name in (("vertical", "make-vertical-epubs.py", ["synthetic"], "vertical.epub"), ("pagemarks", "make-pagemarks-epub.py", [], "pagemarks.epub")):
    os.makedirs(os.path.join(out, _dir), exist_ok=True)
    subprocess.run([sys.executable, os.path.join(_b, _script)] + _args + [os.path.join(out, _dir, _name)], check=False)

# one-book folders (the library import takes folders): the Unicode book, the comic
import shutil

for _d, _f in (("cafe", "Café ñoño 日本語 ☕ book.epub"), ("comic", "Comic Ünï.cbz")):
    os.makedirs(os.path.join(out, _d), exist_ok=True)
    shutil.copy(os.path.join(out, _f), os.path.join(out, _d, _f))

# a book whose first page is a picture (640 x 400), for the image viewer
os.makedirs(os.path.join(out, "picture"), exist_ok=True)
epub(os.path.join(out, "picture", "Picture Book.epub"), "Picture Book", "Pia Cture",
     [("c1.xhtml", '<h1>The Picture</h1><p><img src="fig.png" alt="a blue figure"/></p><p>Words under the picture.</p>')],
     extra=[("fig.png", png((30, 60, 200), (640, 400))), ("s.css", "")],
     manifest_extra='<item id="fig" href="fig.png" media-type="image/png"/>')

# a big book (about 2000 contents entries) for the sidebar and the opening page
os.makedirs(os.path.join(out, "bigbook"), exist_ok=True)
subprocess.run([sys.executable, os.path.join(_b, "make-big-epub.py"), os.path.join(out, "bigbook", "big.epub"), "2000"], check=False)

# a tiny en_US Hunspell dictionary that knows the words of the generated test books (the editor's spelling scenarios point BOOKX_HUNSPELL at it)
hun = os.path.join(out, "hunspell")
os.makedirs(hun, exist_ok=True)
_words = "Paragraph of chapter Chapter talks about functionality readers and the world around them in plain words quick brown fox Contents".split()
with open(os.path.join(hun, "en_US.aff"), "w") as f:
    f.write("SET UTF-8\n")
with open(os.path.join(hun, "en_US.dic"), "w") as f:
    f.write(f"{len(_words)}\n" + "\n".join(_words) + "\n")

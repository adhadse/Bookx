#!/usr/bin/env python3
"""Writes the sample books of the port scenarios (standard library plus one bookx-cli call for MOBI/KEPUB).

  fixtures.py --cli BOOKX_CLI OUTDIR

OUTDIR/
  Every book sits in a folder of its own (the dev command library:import= takes folders):
  plain/plain.epub       "UI Test Book" (3 chapters, the word "functionality"); second/second.epub "Second Book"
  rich/rich.epub         footnote (aside + noteref), an image, a nested contents list, an anchor to jump to
  fb2/story.fb2          "Solaris Imported" by Stan Lem
  mobi/plain.mobi, kepub/plain.kepub.epub   made from plain.epub by bookx-cli convert
  saga/Saga v01.cbz      a four page comic with generated PNG pages
  audio/Tale/*.wav       two short sine waves (an audiobook folder)
  unicode/, reserved/, casetwins/   a book with a Unicode file name; books titled CON and NUL.epub by NUL and aux.;
                         an EPUB with two entries that differ only in case
  pagemarks/pagemarks.epub  the book's-own-style test book of build-aux/make-pagemarks-epub.py (issue 120)
  rtl/rtl.epub           Arabic and Hebrew, page-progression-direction rtl
  fixed/picture.epub     a fixed-layout (pre-paginated) book of two pictures
  vertical/vertical.epub a Japanese book in vertical lines (build-aux/make-vertical-epubs.py)
  drm/locked.epub        an EPUB with an encryption.xml (copy protection: marked, not opened)
  pdf/story.pdf          a six page PDF with text (Helvetica)
  csv/goodreads.csv      a Goodreads export for the trackers preview
  clippings/My Clippings.txt   a Kindle clippings file with highlights of "UI Test Book"
"""
import argparse
import math
import shutil
import struct
import subprocess
import sys
import wave
import zipfile
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
VERSION = "v3"
CONTAINER = (
    '<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">'
    '<rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>'
)


def png(w: int, h: int, rgb: tuple[int, int, int]) -> bytes:
    raw = b"".join(b"\x00" + bytes(rgb) * w for _ in range(h))

    def chunk(t: bytes, d: bytes) -> bytes:
        c = struct.pack(">I", len(d)) + t + d
        return c + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)

    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")


def epub(path: Path, title: str, author: str, files: dict[str, str | bytes], spine: list[str], nav: str | None = None) -> None:
    items = ""
    for name in files:
        if name.endswith(".xhtml"):
            props = ' properties="nav"' if name == nav else ""
            items += f'<item id="{name.replace(".", "_").replace("/", "_")}" href="{name}" media-type="application/xhtml+xml"{props}/>'
        elif name.endswith(".png"):
            props = ' properties="cover-image"' if name == "cover.png" else ""
            items += f'<item id="{name.replace(".", "_")}" href="{name}" media-type="image/png"{props}/>'
        elif name.endswith(".css"):
            items += f'<item id="{name.replace(".", "_")}" href="{name}" media-type="text/css"/>'
    refs = "".join(f'<itemref idref="{s.replace(".", "_").replace("/", "_")}"/>' for s in spine)
    opf = (
        '<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">'
        '<metadata xmlns:dc="http://purl.org/dc/elements/1.1/">'
        f'<dc:identifier id="id">urn:uuid:{abs(hash(title)) % 10**8:08d}-test</dc:identifier><dc:title>{title}</dc:title>'
        f'<dc:creator>{author}</dc:creator><dc:language>en</dc:language><meta property="dcterms:modified">2026-01-01T00:00:00Z</meta></metadata>'
        f"<manifest>{items}</manifest><spine>{refs}</spine></package>"
    )
    path.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(path, "w") as z:
        z.writestr("mimetype", "application/epub+zip", zipfile.ZIP_STORED)
        z.writestr("META-INF/container.xml", CONTAINER, zipfile.ZIP_DEFLATED)
        z.writestr("OEBPS/content.opf", opf, zipfile.ZIP_DEFLATED)
        for name, data in files.items():
            z.writestr("OEBPS/" + name, data, zipfile.ZIP_DEFLATED)


def xhtml(title: str, body: str) -> str:
    return (
        '<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">'
        f"<head><title>{title}</title></head><body>{body}</body></html>"
    )


def paragraphs(chapter: int, n: int = 25) -> str:
    return "".join(
        f"<p>Paragraph {p} of chapter {chapter} talks about functionality, readers and the world around them in plain words.</p>"
        for p in range(1, n + 1)
    )


def plain(path: Path, title: str, author: str) -> None:
    files: dict[str, str | bytes] = {"nav.xhtml": xhtml("Contents", '<nav epub:type="toc"><ol>' + "".join(f'<li><a href="c{c}.xhtml">Chapter {c}</a></li>' for c in (1, 2, 3)) + "</ol></nav>")}
    for c in (1, 2, 3):
        files[f"c{c}.xhtml"] = xhtml(f"Chapter {c}", f"<h1>Chapter {c}</h1>{paragraphs(c)}")
    files["style.css"] = "p { margin: 0 0 .5em }\n.unused { color: blue }\nh1 { font-family: Georgia, serif; font-style: normal }\n"
    epub(path, title, author, files, ["c1.xhtml", "c2.xhtml", "c3.xhtml"], nav="nav.xhtml")


def rich(path: Path) -> None:
    ch1 = (
        "<h1>Rich Chapter</h1>"
        '<p id="top">The footnote marker sits here<a epub:type="noteref" href="#fn1" id="r1">1</a> in the middle of a sentence '
        "that is long enough to wrap onto a second line of the reader page when the window is narrow.</p>"
        '<p><img src="pic.png" alt="A blue picture" width="120" height="90"/></p>'
        + "".join(f"<p>Filler paragraph {i} of the rich book with some words in it.</p>" for i in range(1, 40))
        + '<aside epub:type="footnote" id="fn1"><p>This is the footnote text.</p></aside>'
        '<p id="end">The last paragraph of the rich chapter.</p>'
    )
    files = {
        "nav.xhtml": xhtml("Contents", '<nav epub:type="toc"><ol><li><a href="c1.xhtml">Rich Chapter</a></li><li><a href="c2.xhtml">Second part</a><ol><li><a href="c2.xhtml#sub">A subsection</a></li></ol></li></ol></nav>'),
        "c1.xhtml": xhtml("Rich", ch1),
        "c2.xhtml": xhtml("Second", '<h1>Second part</h1><p>Intro.</p><h2 id="sub">A subsection</h2><p>Text of the subsection with the unique word zyzzyva.</p>'),
        "pic.png": png(120, 90, (30, 90, 200)),
        "cover.png": png(200, 300, (180, 60, 40)),
    }
    epub(path, "Rich Book", "Rita Rich", files, ["c1.xhtml", "c2.xhtml"], nav="nav.xhtml")


def fb2(path: Path) -> None:
    path.write_text(
        '<?xml version="1.0" encoding="utf-8"?>\n<FictionBook xmlns="http://www.gribuser.ru/xml/fictionbook/2.0"><description><title-info>'
        "<author><first-name>Stan</first-name><last-name>Lem</last-name></author>"
        "<book-title>Solaris Imported</book-title><lang>en</lang></title-info></description>"
        "<body><section><title><p>Arrival</p></title><p>The ocean was alive.</p></section></body></FictionBook>",
        encoding="utf-8",
    )


def cbz(path: Path, pages: int = 4) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(path, "w") as z:
        for i in range(pages):
            z.writestr(f"{i + 1:03}.png", png(400, 600, (40 + 50 * i, 120, 200 - 40 * i)), zipfile.ZIP_STORED)
        z.writestr("ComicInfo.xml", '<?xml version="1.0"?><ComicInfo><Title>Saga One</Title><Series>Saga</Series><Number>1</Number></ComicInfo>')


def wav(path: Path, seconds: float, hz: float) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with wave.open(str(path), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(22050)
        n = int(22050 * seconds)
        w.writeframes(b"".join(struct.pack("<h", int(6000 * math.sin(2 * math.pi * hz * i / 22050))) for i in range(n)))


def case_dup(path: Path) -> None:
    """Two entries whose names differ only in case: what a case-insensitive disk cannot hold side by side."""
    path.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(path, "w") as z:
        z.writestr("mimetype", "application/epub+zip", zipfile.ZIP_STORED)
        z.writestr("META-INF/container.xml", CONTAINER)
        z.writestr(
            "OEBPS/content.opf",
            '<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/">'
            '<dc:identifier id="id">case-dup</dc:identifier><dc:title>Case Twins</dc:title><dc:creator>Cass Twin</dc:creator><dc:language>en</dc:language></metadata>'
            '<manifest><item id="a" href="Text.xhtml" media-type="application/xhtml+xml"/><item id="b" href="text.xhtml" media-type="application/xhtml+xml"/></manifest>'
            '<spine><itemref idref="a"/><itemref idref="b"/></spine></package>',
        )
        z.writestr("OEBPS/Text.xhtml", xhtml("A", "<p>Upper case entry text ALPHA.</p>"))
        z.writestr("OEBPS/text.xhtml", xhtml("B", "<p>Lower case entry text BRAVO.</p>"))


def patch_epub(path: Path, edit) -> None:
    """Rewrites the OPF of an EPUB (`edit` gets and returns its text)."""
    tmp = path.with_suffix(".tmp")
    with zipfile.ZipFile(path) as zin, zipfile.ZipFile(tmp, "w") as zout:
        for i in zin.infolist():
            data = zin.read(i.filename)
            if i.filename == "OEBPS/content.opf":
                data = edit(data.decode("utf-8")).encode("utf-8")
            zout.writestr(i, data, zipfile.ZIP_STORED if i.filename == "mimetype" else zipfile.ZIP_DEFLATED)
    tmp.replace(path)


def rtl(path: Path) -> None:
    ar = "هذا نص تجريبي طويل للقراءة من اليمين إلى اليسار، ويجب أن تنتقل الصفحات في هذا الكتاب من اليسار إلى اليمين كما في الكتب العربية."
    he = "זהו טקסט ניסיון ארוך לקריאה מימין לשמאל, והדפים בספר הזה מתהפכים בכיוון ההפוך כמו בספרים בעברית."
    body = "".join(f"<p>{i}. {ar if i % 2 else he}</p>" for i in range(1, 60))
    page = (
        '<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml" dir="rtl" lang="ar"><head><title>c</title></head>'
        f'<body dir="rtl"><h1>الفصل الأول</h1>{body}</body></html>'
    )
    epub(path, "Right To Left Book", "Rtl Author", {"c1.xhtml": page}, ["c1.xhtml"])
    patch_epub(path, lambda t: t.replace("<spine>", '<spine page-progression-direction="rtl">').replace("<dc:language>en<", "<dc:language>ar<"))


def fixed(path: Path) -> None:
    files: dict[str, str | bytes] = {"i1.png": png(400, 300, (200, 60, 60)), "i2.png": png(300, 400, (60, 160, 90))}
    for n in (1, 2):
        files[f"p{n}.xhtml"] = (
            '<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml"><head><title>p</title>'
            f'<meta name="viewport" content="width=400, height=300"/></head><body><img src="i{n}.png" alt="page {n}"/></body></html>'
        )
    epub(path, "Picture Book", "Fixed Author", files, ["p1.xhtml", "p2.xhtml"])
    patch_epub(path, lambda t: t.replace("</metadata>", '<meta property="rendition:layout">pre-paginated</meta></metadata>'))


def drm(path: Path) -> None:
    plain(path, "Locked Tale", "Closed Writer")
    tmp = path.with_suffix(".tmp")
    with zipfile.ZipFile(path) as zin, zipfile.ZipFile(tmp, "w") as zout:
        for i in zin.infolist():
            zout.writestr(i, zin.read(i.filename), zipfile.ZIP_STORED if i.filename == "mimetype" else zipfile.ZIP_DEFLATED)
        zout.writestr(
            "META-INF/encryption.xml",
            '<?xml version="1.0"?><encryption xmlns="urn:oasis:names:tc:opendocument:xmlns:container" xmlns:enc="http://www.w3.org/2001/04/xmlenc#">'
            '<enc:EncryptedData><enc:EncryptionMethod Algorithm="http://www.w3.org/2001/04/xmlenc#aes128-cbc"/>'
            '<enc:CipherData><enc:CipherReference URI="OEBPS/c1.xhtml"/></enc:CipherData></enc:EncryptedData></encryption>',
        )
    tmp.replace(path)


def pdf(path: Path, pages: int = 6) -> None:
    """A small text PDF: one Helvetica line per page, the fox sentence on every page."""
    objs: list[bytes] = [b"<< /Type /Catalog /Pages 2 0 R >>"]
    kids = " ".join(f"{3 + 2 * i} 0 R" for i in range(pages))
    objs.append(f"<< /Type /Pages /Kids [{kids}] /Count {pages} >>".encode())
    font = 3 + 2 * pages
    for i in range(pages):
        objs.append(f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 420 560] /Contents {4 + 2 * i} 0 R /Resources << /Font << /F1 {font} 0 R >> >> >>".encode())
        text = f"BT /F1 20 Tf 40 480 Td (Page {i + 1} of the test PDF) Tj 0 -40 Td /F1 14 Tf (The quick brown fox jumps over the lazy dog.) Tj 0 -24 Td (Second line of page {i + 1} with a lazy dog.) Tj ET"
        objs.append(f"<< /Length {len(text)} >>\nstream\n{text}\nendstream".encode())
    objs.append(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>")
    out = bytearray(b"%PDF-1.4\n")
    offs = []
    for n, o in enumerate(objs, 1):
        offs.append(len(out))
        out += f"{n} 0 obj\n".encode() + o + b"\nendobj\n"
    xref = len(out)
    out += f"xref\n0 {len(objs) + 1}\n0000000000 65535 f \n".encode()
    for o in offs:
        out += f"{o:010} 00000 n \n".encode()
    out += f"trailer\n<< /Size {len(objs) + 1} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n".encode()
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(bytes(out))


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--cli", required=True)
    ap.add_argument("out")
    a = ap.parse_args()
    out = Path(a.out)
    if (out / ".done").exists() and (out / ".done").read_text() == VERSION:
        return 0
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True)
    plain(out / "plain" / "plain.epub", "UI Test Book", "Test Author")
    plain(out / "second" / "second.epub", "Second Book", "Other Author")
    rich(out / "rich" / "rich.epub")
    (out / "fb2").mkdir()
    fb2(out / "fb2" / "story.fb2")
    cbz(out / "saga" / "Saga v01.cbz")
    wav(out / "audio" / "Tale" / "01 One.wav", 3.0, 440)
    wav(out / "audio" / "Tale" / "02 Two.wav", 3.0, 660)
    # the weird names
    plain(out / "unicode" / "Ünïcode Bøøk 日本語.epub", "Ünïcode Bøøk 日本語", "Zoë Müller")
    plain(out / "reserved" / "reserved.epub", "CON", "NUL")
    plain(out / "reserved" / "reserved2.epub", "NUL.epub", "aux.")
    case_dup(out / "casetwins" / "case-twins.epub")
    (out / "pagemarks").mkdir()
    subprocess.run([sys.executable, str(HERE.parent / "make-pagemarks-epub.py"), str(out / "pagemarks" / "pagemarks.epub")], check=True)
    rtl(out / "rtl" / "rtl.epub")
    fixed(out / "fixed" / "picture.epub")
    drm(out / "drm" / "locked.epub")
    pdf(out / "pdf" / "story.pdf")
    (out / "vertical").mkdir()
    vt = HERE.parent / "make-vertical-epubs.py"
    if vt.exists():
        subprocess.run([sys.executable, str(vt), "synthetic", str(out / "vertical" / "vertical.epub")], check=True)
    (out / "csv").mkdir()
    (out / "csv" / "goodreads.csv").write_text(
        'Book Id,Title,Author,ISBN13,My Rating,Date Read,Bookshelves,Exclusive Shelf\n1,UI Test Book,Test Author,"=""9780441172719""",5,2021/03/14,"favorites, sci-fi",read\n'
        '2,Second Book,Other Author,"=""""",0,,classics,to-read\n3,Not Mine,Nobody,,4,,,read\n',
        encoding="utf-8",
    )
    (out / "clippings").mkdir()
    (out / "clippings" / "My Clippings.txt").write_text(
        "UI Test Book (Test Author)\n- Your Highlight on page 1 | location 10-12 | Added on Monday, March 1, 2021 10:00:00 AM\n\n"
        "Paragraph 3 of chapter 1 talks about functionality\n==========\n"
        "UI Test Book (Test Author)\n- Your Highlight on page 2 | location 20-22 | Added on Monday, March 1, 2021 10:05:00 AM\n\n"
        "readers and the world around them\n==========\n",
        encoding="utf-8",
    )
    for name in ("mobi/plain.mobi", "kepub/plain.kepub.epub"):
        (out / name).parent.mkdir()
        r = subprocess.run([a.cli, "convert", str(out / "plain" / "plain.epub"), str(out / name)], capture_output=True, text=True)
        if r.returncode != 0:
            print(f"fixtures: could not make {name}: {r.stderr.strip()[:200]}", file=sys.stderr)
    (out / ".done").write_text(VERSION)
    return 0


if __name__ == "__main__":
    sys.exit(main())

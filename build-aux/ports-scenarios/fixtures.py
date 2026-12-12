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


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--cli", required=True)
    ap.add_argument("out")
    a = ap.parse_args()
    out = Path(a.out)
    if (out / ".done").exists():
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
    for name in ("mobi/plain.mobi", "kepub/plain.kepub.epub"):
        (out / name).parent.mkdir()
        r = subprocess.run([a.cli, "convert", str(out / "plain" / "plain.epub"), str(out / name)], capture_output=True, text=True)
        if r.returncode != 0:
            print(f"fixtures: could not make {name}: {r.stderr.strip()[:200]}", file=sys.stderr)
    (out / ".done").write_text("ok")
    return 0


if __name__ == "__main__":
    sys.exit(main())

#!/usr/bin/env python3
"""Writes a small EPUB for the book's-own-style tests (issue 120): print page markers, coloured note references,
a table and a box centred with `margin: auto`, and a dark colour scheme.

  build-aux/make-pagemarks-epub.py OUT.epub

The markup is what such books have: XHTML with self-closing `<span class="pbm"/>` markers, a floated `span.pnum` page number
(`float: right`), a `::before` bar, `::after` with attr(), `@media (prefers-color-scheme: dark)`. The text is Lorem ipsum;
the words NOTEREF, RED and PALE mark what the tests look for (build-aux/ui-tests.sh: style_* scenarios). Standard library only.
"""
import sys
import zipfile

LOREM = ("Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore "
         "magna aliqua. Ut enim ad minim veniam, quis nostrud exercitation ullamco laboris.")

CSS = """p { margin: 0; text-indent: 1.2em; text-align: justify }
span.pnum { float: right; clear: right; font-size: 0.7em; color: #86681F; border-left: 1px solid #C9A44A; padding-left: 0.35em }
span.pbm::before { content: "|"; color: #C9A44A }
a.nref { color: #1F3263; font-weight: bold }
span.wide { color: #cc0000 }
span.pale { color: #ffee88 }
.lbl::after { content: " (" attr(data-n) ")" }
table { border-collapse: collapse; margin: 1em auto }
div.box { width: 12em; margin: 0 auto }
@media (prefers-color-scheme: dark) {
  a.nref { color: #9DB2E6 }
  span.pnum { color: #E0C060 }
  span.wide { color: #ff8080 }
}
"""

CONTAINER = ('<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">'
             '<rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>')

OPF = ('<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">'
       '<metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">pagemarks-test</dc:identifier>'
       '<dc:title>Page Marks</dc:title><dc:creator>Mark Author</dc:creator><dc:language>en</dc:language></metadata>'
       '<manifest><item id="c1" href="c1.xhtml" media-type="application/xhtml+xml"/>'
       '<item id="css" href="s.css" media-type="text/css"/></manifest><spine><itemref idref="c1"/></spine></package>')


def chapter():
    h = ('<?xml version="1.0" encoding="UTF-8"?>\n<!DOCTYPE html>\n<html xmlns="http://www.w3.org/1999/xhtml" '
         'xmlns:epub="http://www.idpf.org/2007/ops"><head><title>c</title>'
         '<link rel="stylesheet" type="text/css" href="s.css"/></head><body>')
    h += '<h1>Page Marks</h1>'
    h += (f'<p>{LOREM} Here the page changes mid-sentence:<span aria-hidden="true" class="pbm"/>'
          '<span class="pnum" epub:type="pagebreak" id="p12" role="doc-pagebreak">12</span> and the sentence goes on after '
          f'the marker. {LOREM}<a class="nref" epub:type="noteref" href="#n1">NOTEREF</a> A <span class="wide">RED</span> '
          'word and a <span class="pale">PALE</span> word. Word<span aria-hidden="true" class="pbm"/>'
          f'<span class="pnum" id="p13">13</span>break inside. {LOREM}</p>')
    h += f'<p>{LOREM} {LOREM} <span class="lbl" data-n="7">LABEL</span> tail text of the paragraph.</p>'
    h += '<table><tr><th>Lorem</th><th>Ipsum</th></tr><tr><td>Dolor</td><td>42</td></tr></table>'
    h += ('<div class="box"><p>A narrow box of twelve em, centred by margin auto, with enough words in it to need several '
          'lines of text.</p></div>')
    h += '<p>Plain paragraph after the box, as wide as the column and with enough words to wrap onto a second line for sure.</p>'
    h += f'<p>{LOREM} {LOREM} {LOREM}</p><aside id="n1"><p>Note.</p></aside></body></html>'
    return h


def main(out):
    with zipfile.ZipFile(out, "w") as z:
        z.writestr(zipfile.ZipInfo("mimetype"), "application/epub+zip", compress_type=zipfile.ZIP_STORED)
        z.writestr("META-INF/container.xml", CONTAINER, compress_type=zipfile.ZIP_DEFLATED)
        z.writestr("OEBPS/content.opf", OPF, compress_type=zipfile.ZIP_DEFLATED)
        z.writestr("OEBPS/s.css", CSS, compress_type=zipfile.ZIP_DEFLATED)
        z.writestr("OEBPS/c1.xhtml", chapter(), compress_type=zipfile.ZIP_DEFLATED)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    main(sys.argv[1])

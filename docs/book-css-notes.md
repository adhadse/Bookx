# The book's own CSS: what the reader draws

Status: living | Last reviewed: 2026-12-05 | Owner: @adhadse

The reader draws the text itself (`bookx-text` computes styles, `bookx-core::html` turns a chapter and its style sheets into a `Doc`, `src/ui/canvas.rs`
lays it out with Pango). It does not run a browser engine, so CSS is a list of supported things. The user-facing version is *Reading → The book's own style*
in the wiki; this is the maintainer's version.

## Reading the markup

`util::parse_html_document` reads content documents with html5ever. An XHTML document (XML declaration or the XHTML namespace in its first 4 KB) first has
its empty-element tags expanded (`<span/>` to `<span></span>`, void elements, comments, CDATA, quoted values, `<script>` and `<style>` text left alone), because
HTML ignores the slash of a non-void element (issue #120). Text that is not well formed XML is still read, by the forgiving HTML parser.

## Properties (`bookx-text::css`)

`font-family`, `font-size`, `font-weight`, `font-style`, `font-variant` (small caps), `font`, `color`, `background-color` (page colour of `body`), `text-align`,
`text-indent`, `margin*`, `padding*`, `line-height`, `text-decoration`, `display`, `page-break-*`, `hyphens`, `float`, `width`, `max-width`, `writing-mode`,
`text-orientation`, `text-combine-upright`, `content` (only on `::before` / `::after`). Selectors: type, class, id, attribute, combinators, `:first-child` and
the structural pseudo-classes, `:not()`, `::first-letter`, `::before`, `::after`. `@media` knows `screen`, `all`, `min/max-width`, `prefers-color-scheme`.
Colours: `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb()`/`rgba()` (comma and space syntax), `hsl()`/`hsla()`, the 148 names, `transparent`, `currentColor`.

## What reaches the screen

| CSS | Result | Where |
|---|---|---|
| bold, italic, underline, strike, small caps, monospace, font, size | `doc::Style` flags, Pango markup | `html::apply_diff`, `canvas::markup_part` |
| `color` | `Style.color`, `Style.color_dark`, `Style.accent`; painted by the rule in `src/book_colors.rs` | below |
| `::before`, `::after` + `content` | an inline run with `Style.generated`; in positions, not in exports/word counts | `html::push_generated`, `cascade::generated` |
| `float` on short inline text | `Style.float`; a margin note beside its line (`canvas::MarginNote`, `src/marginals.rs`) | below |
| `margin: auto` on a table | the rows are centred (`Align::Center`) | `html::walk` |
| `width` / `max-width` + `margin: auto` on a block | `BlockCss.box_width` and the auto flags; `src/block_box.rs` places the paragraph | |
| float on an image, `::first-letter` float | floated picture, drop cap | older, `Zone`/`FloatBox` |

### Colours

`ColorSource::Book` (Original colours) paints every colour; a link keeps the link colour unless the book colours it (`Style.accent`). `Accents` (Theme colours)
paints a colour only when an element set it itself (not the inherited colour of `html`/`body`) and its WCAG contrast with the page is at least 4.5 (2.0 for a run
without a letter or digit). `Reader` (Custom colours) paints none. The scheme of `@media (prefers-color-scheme)` is the page: luminance under 0.179 is dark
(Dark, Black, a dark custom page), everything else (Light, Sepia) is light. A book with such rules is read twice (`html::merge_dark`); the second read only
contributes `color_dark`. Changing between a light and a dark page lays the chapter out again (`CanvasStyle::page_is_dark`).

### Margin notes

A text run is marginal when its element is not a block, floats left or right, the run is 1 to 16 characters, the page is horizontal and the paragraph is not laid
out in two pieces (a drop cap or float). Its text stays in the paragraph, set at 1 pt and nearly transparent (the offsets of highlights do not move, as with the
drop cap); `canvas::margin_notes` finds the line it stands in after the line breaking (the range travels with the links through the Knuth-Plass edits) and the
draw code puts the text beside that line in the margin of its column, kept on the page.

## Not done

See `docs/enhancements.md` id 33: real tables, `clear`, borders and backgrounds of generated content, block pseudo-elements, `counter()`, floated blocks, long
floated text, two floats on one line, vertical text.

## Tests

`bookx-core::util::xhtml_tests`, `bookx-core::html` (`css_tests`, `block_css_tests`), `bookx-text` (`css::values`, `css::sheet`, `css::cascade`, `css::selector`),
`src/book_colors.rs`, `src/marginals.rs`, `src/block_box.rs`, `canvas::colour_tests`; budget `a_chapter_with_page_markers_and_the_books_style_parses_fast`; Broadway
scenarios `style_accent_colors`, `style_generated_content`, `style_marginal_numbers`, `style_auto_margins`, `book_colors` (book from
`build-aux/make-pagemarks-epub.py`); wiki picture `reader-book-style` (scene `_wiki_reader_bookstyle`).

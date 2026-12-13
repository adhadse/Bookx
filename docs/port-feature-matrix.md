# Feature matrix: what is tested where

Internal note, not the wiki. **Generated** from `build-aux/feature-matrix.toml` by `build-aux/gen-feature-matrix.py`; do not edit
by hand. `build-aux/check-feature-matrix.py` (run by `build-aux/lint-checks.sh`) fails when this file is stale, when a test named in the
matrix does not exist, when a section of the public wiki is not mapped to a feature, or when the number of UNTESTED cells goes up.

221 features in 20 areas, three platforms. How the platforms are tested: [Windows VM](port-windows-vm.md) (TOML scenarios in `build-aux/ports-scenarios/`), [real Mac and Tart VM](port-macos-real.md) (`build-aux/ports-scenarios-macos/`), [unit tests on Windows and macOS](port-tests.md) (the `ports` workflow runs every crate's tests and the app's unit tests), [audio](port-audio.md), [OS integration](port-os-integration.md); Linux has `build-aux/ui-tests*.sh` (Broadway), `build-aux/session/` (real GNOME Shell) and `cargo test`.

## Legend

| Cell | Meaning |
|---|---|
| auto | a test of that platform runs unattended on the real build and decides pass or fail. For a GUI feature that is a UI scenario (Linux: `ui`/`session`; Windows: a `ports-scenarios` file; macOS: a `.scn` file or a part of `run.sh`); for a GTK-free feature (the CLI, servers, backup, conversion) a Rust test, which the `ports` workflow runs on Windows and macOS too |
| unit | only Rust unit tests of the logic behind a GUI feature: the widgets are not exercised on that platform |
| semi | the checks pass and a person looks at a screenshot, or it was checked once by hand and the note says where |
| manual | needs a person (hardware, a screen reader, a real service); nothing runs it |
| n/a (reason) | cannot exist on that platform by design |
| **UNTESTED** | expected on that platform and nothing covers it: this is the work list |

## Totals

| Platform | auto | unit | semi | manual | na | untested |
|---|---|---|---|---|---|---|
| Linux | 215 | 3 | 1 | 0 | 2 | 0 |
| Windows | 101 | 80 | 8 | 9 | 8 | 15 |
| macOS | 104 | 79 | 11 | 5 | 7 | 15 |

## How to add a feature

1. Add a `[[feature]]` to `build-aux/feature-matrix.toml`: a stable `id` (`area.name`), the `area`, a `title` (name and one line), `src` (code path) and `wiki` (the `page.md#section` list it documents; a new `##` section of `wiki/docs` must be named by some feature, or the check fails).
2. Name the tests per platform: `ui`/`session` (Linux scenarios; `prefix*` is allowed), `cargo` (`crate/module`, runs on all three), `win` (file in `build-aux/ports-scenarios/scenarios/`), `mac` (`.scn` file or a `run.sh` part), `smoke`; or `by_hand` (`semi:`/`manual:` plus where); or `na` with the reason when the feature cannot exist there. Nothing named means UNTESTED, which is allowed only while the baseline (`build-aux/feature-matrix-baseline.json`) has room: it may only go down.
3. Run `build-aux/gen-feature-matrix.py` and commit the result, then `build-aux/check-feature-matrix.py`. After you add tests, run `build-aux/check-feature-matrix.py --update-baseline` to lower the baseline.

Not shipped (planned, partial or decided against) features are listed at the end and are not tested on purpose.

## Features by area

### Library

Browsing, selecting, organising and checking the catalogue.

| Feature | Linux | Windows | macOS |
|---|---|---|---|
| `library.start`: Start, quit and the library window shows (the app starts, draws its window and ends cleanly) | auto | auto | auto |
| `library.import`: Add books: files, folders, drag and drop, many formats at once, with covers and metadata | auto | auto | auto |
| `library.open`: Open a book from the library, from the command line (--doc) and with Open With | auto | auto | auto |
| `library.sidebar`: Sidebar destinations, filters and customising which entries show | auto | unit | unit |
| `library.views`: Grid, details, table and cards views, grouping, sorting, columns, continue-reading banner | auto | semi | unit |
| `library.selection`: Selecting books: click, range, select mode, bulk actions header | auto | **UNTESTED** | **UNTESTED** |
| `library.book-menu`: The book menu: open, edit, convert, send, remove, copy citation and more per book | auto | **UNTESTED** | **UNTESTED** |
| `library.main-menu`: The main menu of the library window (preferences, health, shortcuts, about, report) | auto | **UNTESTED** | **UNTESTED** |
| `library.health`: Library Health: check, repair, trash, history and undo, tidy, provenance, snapshots | auto | unit | auto |
| `library.lock`: Locking and read-only: a second instance opens read-only, a stale lock is taken over | auto | auto | auto |
| `library.fixity`: File integrity: checksums of the book files and a drift check against the catalogue | auto | unit | unit |
| `library.attention`: Needs attention: books with missing metadata, duplicates, weak covers, and the weak filter | auto | unit | unit |
| `library.favourites`: Favourites, star ratings and tags | auto | unit | unit |
| `library.search`: Library search box: text, field queries, filters, chips, search placeholder | auto | auto | auto |
| `library.custom-columns`: Custom columns: text, number, rating, date, yes/no, list columns, shown in table and editable | auto | unit | unit |
| `library.replace-fields`: Search and replace in book fields (many books at once, one undo step) | auto | unit | unit |
| `library.marks`: Marking books (marks column and mark filter) | auto | **UNTESTED** | **UNTESTED** |
| `library.related`: Related books and notes in the details panel and quick view | auto | unit | unit |
| `library.tag-tree`: Tags as a tree (hierarchical tags, sidebar tree) | auto | unit | unit |
| `library.series`: Series: series view, order, series number, next volume | auto | unit | unit |
| `library.works`: Editions and formats of one work: group editions, link, prefer, per-book formats | auto | unit | unit |
| `library.authors`: Authors: people view, merged spellings and pen names, rename with aliases | auto | unit | unit |
| `library.drm`: Copy protection: books with DRM are marked and not opened, never removed | auto | unit | unit |
| `library.trackers`: Reading trackers (Hardcover, status shelves) and their preview | auto | unit | unit |
| `library.audiobooks-view`: Audiobooks in the library: badges, filters, rows, empty state | auto | **UNTESTED** | **UNTESTED** |
| `library.saved-searches`: Saved searches and virtual libraries | auto | unit | unit |
| `library.shelves`: Shelves, collections and tags (create, add, reorder, send a shelf to a device) | auto | unit | unit |
| `library.multi-library`: Several libraries: switcher, registry, open another folder | auto | unit | unit |
| `library.jobs`: Background jobs panel (progress, cancel, finished list) | auto | unit | unit |
| `library.citations`: Export citations (BibTeX, RIS, CSL style bibliography) from the library or the CLI | auto | unit | unit |
| `library.duplicates`: Duplicates: find and merge books that are the same | auto | unit | unit |
| `library.watched-folder`: Watched folder (inbox) and the text index (full text of the books) | auto | auto | auto |
| `library.catalogue`: The catalogue: SQLite database, schema migrations with a safe copy, JSON export of everything | auto | auto | auto |
| `library.calibre-import`: Import a Calibre library (metadata.db) with a report; detect Calibre's library folder | auto | auto | auto |
| `library.calibre-export`: Export the library as a Calibre library | auto | auto | auto |
| `library.small-covers`: Small and oddly shaped covers: list and fix | auto | auto | auto |
| `library.remove-undo`: Removing books goes to the trash and every removal can be undone with a toast | auto | unit | unit |
| `library.covers`: Covers in the grid: extraction, caching, dominant colour tiles | auto | auto | auto |
| `library.scale`: Large libraries (20k and 100k books) stay responsive | auto | **UNTESTED** | **UNTESTED** |
| `library.notes-view`: Notes & Highlights window in the library (list, filter, edit, open the passage, export) | auto | unit | unit |
| `library.add-isbn`: Add a book by ISBN and an empty record; add another format to a book | auto | unit | unit |
| `library.archive-import`: ZIP and RAR archives with several books: pick which to add | auto | auto | auto |

<details><summary>Tests and sources of this area</summary>

- `library.start` (source: src/app.rs, src/ui/library.rs)
    - Linux: `ui:import`, `ui:clean_library`
    - Windows: `win:start_quit`, `win:startup_time`, `win:display_theme`, `smoke:reader`
    - macOS: `mac:start`, `smoke:reader`
- `library.import` (source: src/library_add.rs, src/import.rs, src/ui/library.rs)
    - Linux: `cargo:bookx/import`, `cargo:bookx/library_add`, `ui:import_formats`, `ui:import`, `ui:lib9_import_dialog`, `ui:lib9_paste_drop`, `ui:cat_import_format`, `ui:cat_import_format_separate`
    - Windows: `cargo:bookx/import`, `cargo:bookx/library_add`, `win:import_formats`, `win:import_mobi_kepub`, `win:casing_extract`, `win:unicode_long_paths`, `win:reserved_names`, by hand: drag a book from Explorer (scenario touch_print_hardware)
    - macOS: `cargo:bookx/import`, `cargo:bookx/library_add`, `mac:@open`, by hand: Finder drag onto the window and the Dock icon, native Add Books panel (docs/port-macos-real.md §6)
- `library.open` (source: src/launch.rs, src/app.rs)
    - Linux: `cargo:bookx/launch`, `ui:launch_forward_doc`, `ui:launch_forward_open_with`, `session:library_open_book`
    - Windows: `cargo:bookx/launch`, `win:file_types`, `win:open_while_running`
    - macOS: `cargo:bookx/launch`, `mac:@open`, by hand: Finder Open With into the running instance (docs/port-macos-real.md §6)
- `library.sidebar` (source: src/ui/library_sidebar.rs)
    - Linux: `cargo:bookx/library_nav`, `ui:sidebar_views`, `ui:sidebar_filter_search`, `ui:lib10_sidebar_customize`, `ui:lib10_sidebar_hidden_view_and_reset`, `session:library_sidebar`
    - Windows: `cargo:bookx/library_nav`
    - macOS: `cargo:bookx/library_nav`
- `library.views` (source: src/ui/library.rs, src/grid_columns.rs, src/card_layout.rs)
    - Linux: `cargo:bookx/grid_columns`, `cargo:bookx/grid_fill`, `ui:lib9_table_sort`, `ui:lib9_table_columns_900x600`, `ui:lib9_cards`, `ui:lib9_group_authors`, `ui:lib9_group_remember`, `ui:lib9_details_toggle`, `ui:lib8_view_options`, `ui:grid_reflow_1400x900`, `ui:details_panel`, `ui:details_narrow`, `ui:continue_banner`, `ui:banner_session`, `ui:banner_ladder`, `ui:lib9_grid_clamp`, `ui:lib9_grid_empty_click`, `session:library_tiles_reflow`, `session:library_hero_light`
    - Windows: `cargo:bookx/grid_columns`, `cargo:bookx/grid_fill`, `win:cover_display`
    - macOS: `cargo:bookx/grid_columns`, `cargo:bookx/grid_fill`
- `library.selection` (source: src/ui/library.rs)
    - Linux: `ui:selection_clicks`, `ui:lib8_selection_header`, `ui:lib12_shelf_send`, `session:library_selection_clicks`
- `library.book-menu` (source: src/ui/library.rs)
    - Linux: `ui:lib9_book_menu`, `ui:lib8_menus`, `ui:lib9_citation`, `session:library_context_menu`
- `library.main-menu` (source: src/ui/library.rs)
    - Linux: `ui:lib8_menus`, `ui:lib10_standard_keys`, `session:header_menus`, `session:library_standard_keys`
- `library.health` (source: src/ui/health.rs, src/library_health.rs)
    - Linux: `cargo:bookx-store/health`, `cargo:bookx/library_health`, `cargo:bookx-cli/library_health`, `ui:health_check`, `ui:health_tabs`, `ui:health_trash`, `ui:health_undo_empty`, `ui:health_tidy`, `ui:health_provenance`, `ui:health_auto_snapshots`, `ui:health_auto_off`, `ui:health_buttons`, `ui:health_layout`, `ui:health_layout_template`, `ui:health_layout_linked`, `ui:health_inbox`, `ui:health_sync_warning`, `ui:lib9_trash_undo`
    - Windows: `cargo:bookx-store/health`, `cargo:bookx/library_health`, `cargo:bookx-cli/library_health`
    - macOS: `cargo:bookx-store/health`, `cargo:bookx/library_health`, `cargo:bookx-cli/library_health`, `mac:@cli`
- `library.lock` (source: crates/bookx-store/src/guard.rs)
    - Linux: `cargo:bookx-store/guard`, `ui:health_readonly`, `ui:health_stale_lock`, `ui:health_stale_lock_same_pid`
    - Windows: `cargo:bookx-store/guard`, `win:library_lock`
    - macOS: `cargo:bookx-store/guard`, `mac:@lock`
- `library.fixity` (source: crates/bookx-core/src/fixity.rs)
    - Linux: `cargo:bookx-core/fixity`, `cargo:bookx-cli/library_health`, `ui:health_check`
    - Windows: `cargo:bookx-core/fixity`, `cargo:bookx-cli/library_health`
    - macOS: `cargo:bookx-core/fixity`, `cargo:bookx-cli/library_health`
- `library.attention` (source: src/needs_attention.rs, src/health_attention.rs)
    - Linux: `cargo:bookx/needs_attention`, `cargo:bookx/health_attention`, `ui:health_attention`, `ui:health_attention_none`, `ui:health_attention_dups`, `ui:lib11_attention_select`, `ui:meta_attention`, `ui:meta_weak_filter`
    - Windows: `cargo:bookx/needs_attention`, `cargo:bookx/health_attention`
    - macOS: `cargo:bookx/needs_attention`, `cargo:bookx/health_attention`
- `library.favourites` (source: src/tags.rs)
    - Linux: `cargo:bookx/tags`, `ui:favourites_rating_tags`, `session:library_favourites_light`
    - Windows: `cargo:bookx/tags`
    - macOS: `cargo:bookx/tags`
- `library.search` (source: src/ui/library.rs, crates/bookx-core/src/query.rs)
    - Linux: `cargo:bookx-core/query`, `ui:lib8_search_placeholder`, `ui:search_persists`, `ui:fulltext_search`, `session:library_filter_light`
    - Windows: `cargo:bookx-core/query`, `win:search_fulltext`
    - macOS: `cargo:bookx-core/query`, `mac:library_search`, `mac:@cli`
- `library.custom-columns` (source: src/ui/custom_columns.rs, src/library_custom.rs)
    - Linux: `cargo:bookx-core/custom_columns`, `cargo:bookx-store/custom_columns`, `cargo:bookx/library_custom`, `ui:lib12_custom_columns`, `session:custom_columns_dialog`
    - Windows: `cargo:bookx-core/custom_columns`, `cargo:bookx-store/custom_columns`, `cargo:bookx/library_custom`
    - macOS: `cargo:bookx-core/custom_columns`, `cargo:bookx-store/custom_columns`, `cargo:bookx/library_custom`
- `library.replace-fields` (source: src/ui/replace_fields.rs, crates/bookx-core/src/replace.rs)
    - Linux: `cargo:bookx-core/replace`, `cargo:bookx-cli/more`, `ui:lib12_records_replace_marks`
    - Windows: `cargo:bookx-core/replace`, `cargo:bookx-cli/more`
    - macOS: `cargo:bookx-core/replace`, `cargo:bookx-cli/more`
- `library.marks` (source: src/ui/library.rs)
    - Linux: `ui:lib12_records_replace_marks`
- `library.related` (source: src/library_related.rs)
    - Linux: `cargo:bookx/library_related`, `ui:lib12_quickview_notes`
    - Windows: `cargo:bookx/library_related`
    - macOS: `cargo:bookx/library_related`
- `library.tag-tree` (source: src/library_tagtree.rs)
    - Linux: `cargo:bookx/library_tagtree`, `ui:lib12_tag_tree`
    - Windows: `cargo:bookx/library_tagtree`
    - macOS: `cargo:bookx/library_tagtree`
- `library.series` (source: src/series_view.rs)
    - Linux: `cargo:bookx/series_view`, `ui:meta_series`, `ui:meta_series_number`
    - Windows: `cargo:bookx/series_view`
    - macOS: `cargo:bookx/series_view`
- `library.works` (source: src/works.rs, src/work_groups.rs, src/ui/library_works.rs, src/book_formats.rs)
    - Linux: `cargo:bookx/works`, `cargo:bookx/work_groups`, `cargo:bookx/book_formats`, `cargo:bookx-store/formats_aliases`, `cargo:bookx-core/formats_merge`, `ui:works_*`, `ui:meta_works`, `ui:cat_formats`, `ui:cat_formats_remove`, `ui:works_row_activate`, `session:works_editions_light_wide`
    - Windows: `cargo:bookx/works`, `cargo:bookx/work_groups`, `cargo:bookx/book_formats`, `cargo:bookx-store/formats_aliases`, `cargo:bookx-core/formats_merge`
    - macOS: `cargo:bookx/works`, `cargo:bookx/work_groups`, `cargo:bookx/book_formats`, `cargo:bookx-store/formats_aliases`, `cargo:bookx-core/formats_merge`
- `library.authors` (source: src/authors_view.rs, src/ui/authors.rs)
    - Linux: `cargo:bookx/authors_view`, `cargo:bookx-sources/library_tools`, `ui:cat_authors`
    - Windows: `cargo:bookx/authors_view`, `cargo:bookx-sources/library_tools`
    - macOS: `cargo:bookx/authors_view`, `cargo:bookx-sources/library_tools`
- `library.drm` (source: crates/bookx-core/src/drm.rs)
    - Linux: `cargo:bookx-core/drm`, `ui:cat_drm`
    - Windows: `cargo:bookx-core/drm`
    - macOS: `cargo:bookx-core/drm`
- `library.trackers` (source: src/tracker_sync.rs, src/hardcover_sync.rs, src/ui/trackers.rs)
    - Linux: `cargo:bookx/tracker_sync`, `cargo:bookx/hardcover_sync`, `cargo:bookx-sources/hardcover`, `ui:cat_trackers`, `ui:win9_trackers_preview`
    - Windows: `cargo:bookx/tracker_sync`, `cargo:bookx/hardcover_sync`, `cargo:bookx-sources/hardcover`
    - macOS: `cargo:bookx/tracker_sync`, `cargo:bookx/hardcover_sync`, `cargo:bookx-sources/hardcover`
- `library.audiobooks-view` (source: src/ui/audiobooks.rs)
    - Linux: `ui:cat_audiobooks`, `ui:win9_audiobooks_rows`, `ui:win9_audiobooks_empty`, `ui:audio_badge_corner`, `ui:audio_badge_corner_rtl`
- `library.saved-searches` (source: src/saved_searches.rs, src/ui/saved.rs)
    - Linux: `cargo:bookx/saved_searches`, `ui:saved_searches`, `ui:lib9_saved_and_tips`, `ui:win8_saved_undo`
    - Windows: `cargo:bookx/saved_searches`
    - macOS: `cargo:bookx/saved_searches`
- `library.shelves` (source: src/shelves.rs, src/ui/shelves.rs)
    - Linux: `cargo:bookx/shelves`, `cargo:bookx-store/store`, `ui:shelves`, `ui:lib9_shelves`, `ui:lib12_shelf_send`
    - Windows: `cargo:bookx/shelves`, `cargo:bookx-store/store`
    - macOS: `cargo:bookx/shelves`, `cargo:bookx-store/store`
- `library.multi-library` (source: src/libraries.rs, src/ui/library_switcher.rs)
    - Linux: `cargo:bookx/libraries`, `cargo:bookx-store/store`, `ui:library_switcher`
    - Windows: `cargo:bookx/libraries`, `cargo:bookx-store/store`
    - macOS: `cargo:bookx/libraries`, `cargo:bookx-store/store`
- `library.jobs` (source: src/jobs.rs, src/ui/jobs.rs)
    - Linux: `cargo:bookx/jobs`, `ui:jobs_panel`, `ui:jobs_layout`, `ui:lib9_jobs`, `ui:lib9_jobs_button_idle`, `ui:device_ui_job`, `session:library_jobs_light`
    - Windows: `cargo:bookx/jobs`
    - macOS: `cargo:bookx/jobs`
- `library.citations` (source: src/ui/citations.rs, crates/bookx-sources/src/citation.rs)
    - Linux: `cargo:bookx-sources/citation`, `ui:win8_citations_window`, `ui:pain_citations`, `ui:copy_with_citation`, `ui:lib9_citation`
    - Windows: `cargo:bookx-sources/citation`
    - macOS: `cargo:bookx-sources/citation`
- `library.duplicates` (source: src/duplicates.rs, src/ui/duplicates.rs)
    - Linux: `cargo:bookx/duplicates`, `cargo:bookx-sources/dedup`, `ui:duplicates`, `ui:health_attention_dups`
    - Windows: `cargo:bookx/duplicates`, `cargo:bookx-sources/dedup`
    - macOS: `cargo:bookx/duplicates`, `cargo:bookx-sources/dedup`
- `library.watched-folder` (source: crates/bookx-core/src/inbox.rs, src/fulltext.rs, src/ui/folder_watch.rs, src/ui/index_status.rs)
    - Linux: `cargo:bookx-core/inbox`, `cargo:bookx/fulltext`, `cargo:bookx-store/search`, `ui:lib12_inbox_watch_and_index`, `ui:health_inbox`, `ui:fulltext_search`
    - Windows: `cargo:bookx-core/inbox`, `cargo:bookx/fulltext`, `cargo:bookx-store/search`, `win:search_fulltext`
    - macOS: `cargo:bookx-core/inbox`, `cargo:bookx/fulltext`, `cargo:bookx-store/search`, `mac:library_search`
- `library.catalogue` (source: crates/bookx-store/src/store.rs)
    - Linux: `cargo:bookx-store/migration_safety`, `cargo:bookx-store/store`, `cargo:bookx-store/catalog`, `ui:migrate_json`
    - Windows: `cargo:bookx-store/migration_safety`, `cargo:bookx-store/store`, `cargo:bookx-store/catalog`, `win:import_formats`
    - macOS: `cargo:bookx-store/migration_safety`, `cargo:bookx-store/store`, `cargo:bookx-store/catalog`, `mac:@cli`
- `library.calibre-import` (source: src/ui/calibre_import.rs, crates/bookx-store/src/calibre.rs, src/os_paths.rs)
    - Linux: `cargo:bookx-store/calibre`, `cargo:bookx/os_paths`, `ui:lib10_calibre_import`, `ui:health_calibre`, `ui:health_calibre_link`
    - Windows: `cargo:bookx-store/calibre`, `cargo:bookx/os_paths`
    - macOS: `cargo:bookx-store/calibre`, `cargo:bookx/os_paths`, `mac:@calibre`
- `library.calibre-export` (source: src/ui/calibre_export.rs, crates/bookx-store/src/calibre_export.rs)
    - Linux: `cargo:bookx-store/calibre_export`, `ui:calibre_export`
    - Windows: `cargo:bookx-store/calibre_export`
    - macOS: `cargo:bookx-store/calibre_export`, `mac:@calibre`
- `library.small-covers` (source: crates/bookx-sources/src/cover_quality.rs)
    - Linux: `cargo:bookx-sources/cover_quality`, `cargo:bookx-cli/more`
    - Windows: `cargo:bookx-sources/cover_quality`, `cargo:bookx-cli/more`
    - macOS: `cargo:bookx-sources/cover_quality`, `cargo:bookx-cli/more`
- `library.remove-undo` (source: src/remove_undo.rs)
    - Linux: `cargo:bookx/remove_undo`, `ui:toast_undo_roundtrip`, `ui:lib10_catalogue_remove_undo`, `ui:health_trash`
    - Windows: `cargo:bookx/remove_undo`
    - macOS: `cargo:bookx/remove_undo`
- `library.covers` (source: src/library_cover.rs, src/cover_color.rs, src/ui/covers.rs)
    - Linux: `cargo:bookx/cover_color`, `cargo:bookx/library_cover`, `ui:import_formats`
    - Windows: `cargo:bookx/cover_color`, `cargo:bookx/library_cover`, `win:cover_display`, `win:import_formats`, by hand: cover_display screenshot
    - macOS: `cargo:bookx/cover_color`, `cargo:bookx/library_cover`, `mac:start`, by hand: Retina covers (docs/port-macos-real.md §2)
- `library.scale` (source: crates/bookx-store, src/ui/library.rs)
    - Linux: `cargo:bookx-store/perf_budgets`, `ui:scale_grid_20k`, `ui:scale_library_100k`, `ui:grid_stalls_2000`, `session:library_scroll_20k`, `session:library_stalls_2000`
- `library.notes-view` (source: src/notes_view.rs, src/ui/notes.rs)
    - Linux: `cargo:bookx/notes_view`, `cargo:bookx-lookup/notes_query`, `ui:notes`, `ui:notes_window`, `ui:notes_edit_export`, `ui:notes_open_passage`, `ui:lib8_notes_selection`, `ui:lib8_notes_empty`, `ui:lib9_notes_edit_dialog`, `ui:lib9_notes_menus_900x600`, `session:library_notes_light_wide`
    - Windows: `cargo:bookx/notes_view`, `cargo:bookx-lookup/notes_query`
    - macOS: `cargo:bookx/notes_view`, `cargo:bookx-lookup/notes_query`
- `library.add-isbn` (source: src/ui/import_isbn.rs, crates/bookx-core/src/empty.rs)
    - Linux: `cargo:bookx-core/empty`, `cargo:bookx-cli/more`, `ui:lib9_import_dialog`, `ui:cat_import_format`
    - Windows: `cargo:bookx-core/empty`, `cargo:bookx-cli/more`
    - macOS: `cargo:bookx-core/empty`, `cargo:bookx-cli/more`
- `library.archive-import` (source: crates/bookx-core/src/archive_books.rs)
    - Linux: `cargo:bookx-core/archive_books`, `cargo:bookx-formats/evil_rar`
    - Windows: `cargo:bookx-core/archive_books`, `cargo:bookx-formats/evil_rar`
    - macOS: `cargo:bookx-core/archive_books`, `cargo:bookx-formats/evil_rar`

</details>

### Reader

Opening a book, pages, text, themes, footnotes, focus.

| Feature | Linux | Windows | macOS |
|---|---|---|---|
| `reader.open-turn`: Open a book in the reader, lay out pages, turn pages with keys, mouse, wheel and taps, go to a chapter | auto | auto | auto |
| `reader.layout`: Layout modes: two pages, single page, scroll; margins; line height; Knuth-Plass breaking; hyphenation | auto | auto | auto |
| `reader.menu`: The reader menu and the Appearance popover (font, size, spacing, theme, layout) | auto | **UNTESTED** | **UNTESTED** |
| `reader.sidebar`: Reader sidebar: contents, bookmarks, notes, search, go to, back and forward, images, book map | auto | auto | auto |
| `reader.book-map`: Book map: overview of the book with thumbnails and the reading position | auto | unit | unit |
| `reader.themes`: Themes (light, sepia, dark, your own) and colours; themes follow the system scheme | auto | auto | auto |
| `reader.book-style`: The book's own style: CSS colours, generated content, floats, page markers, accent colours, margin notes | auto | auto | unit |
| `reader.footer`: The footer: pages left, time, percent, chapter, configurable items and presets | auto | unit | unit |
| `reader.selection`: Selecting text: mouse drag, handles, keyboard selection, selection popover (colours, note, copy, look up) | auto | unit | semi |
| `reader.typography`: Typography settings: hyphenation, justification, ligatures, optimal line breaking, page numbering | auto | unit | unit |
| `reader.footnotes`: Footnotes: popup of the note, link hints, links between chapters, bookx:// and web links | auto | auto | auto |
| `reader.focus`: Reader focus: hide the interface, bars that fade, focus while playing and speed reading | auto | auto | unit |
| `reader.speed-reading`: Speed reading (RSVP): words one at a time, speed, keys, not at the same time as read aloud | auto | unit | unit |
| `reader.ruler`: Reading ruler: a bar that follows the line, with keyboard and touch | auto | unit | unit |
| `reader.profiles`: Per-book looks and reading profiles (a book remembers its theme, font and layout) | auto | unit | unit |
| `reader.position`: Reading position and reading goals are kept across restarts | auto | auto | auto |
| `reader.jump-history`: Back and forward through places jumped to, jump buttons | auto | unit | unit |
| `reader.big-books`: Very large books open fast (first page quickly, the rest in the background) | auto | auto | **UNTESTED** |
| `reader.errors`: A book that cannot be opened shows a clear page instead of crashing | auto | unit | unit |
| `reader.links-images`: Pictures open in an image viewer with alt text; image alt in page text | auto | auto | unit |
| `reader.fixed-rtl`: Fixed-layout books and right-to-left text | auto | **UNTESTED** | **UNTESTED** |
| `reader.page-numbers`: Printed page labels from the EPUB page list in the footer and in Go to | auto | unit | unit |
| `reader.theme-editor`: Your own reader themes: editor, import and export | auto | unit | unit |
| `reader.fonts`: Font family of the reader: system fonts, the book's own fonts, per-book font choice | auto | auto | semi |
| `reader.style-tweaks`: Style tweaks: your own CSS on top of the book, per book or for all books | auto | unit | unit |

<details><summary>Tests and sources of this area</summary>

- `reader.open-turn` (source: src/ui/reader.rs, crates/bookx-text)
    - Linux: `cargo:bookx-text/pipeline`, `cargo:bookx-text/linebreak`, `ui:margins_single_scroll`, `ui:reader_budget`, `ui:reader_jump_buttons`, `ui:tap_zones`, `ui:page_turn_animation`, `ui:auto_turn_timer`, `ui:remote_page_turner_keys`, `session:reader_page_turn`, `session:new_reader_keys`
    - Windows: `cargo:bookx-text/pipeline`, `cargo:bookx-text/linebreak`, `win:reader_open_turn`, `win:reader_layout_fonts`, `smoke:reader`
    - macOS: `cargo:bookx-text/pipeline`, `cargo:bookx-text/linebreak`, `mac:reader_book`, `smoke:reader`, by hand: arrow keys and space turn pages in the Tart VM (docs/port-macos-real.md §6)
- `reader.layout` (source: crates/bookx-text, src/ui/reader.rs)
    - Linux: `cargo:bookx-text/typography`, `cargo:bookx-text/hyphenate`, `cargo:bookx-text/paragraph`, `ui:hyphenation`, `ui:optimal_breaks`, `ui:margins_single_scroll`, `ui:style_tweaks`, `ui:text_appearance_tweaks`, `ui:reader_narrow_600x600`
    - Windows: `cargo:bookx-text/typography`, `cargo:bookx-text/hyphenate`, `cargo:bookx-text/paragraph`, `win:reader_layout_fonts`
    - macOS: `cargo:bookx-text/typography`, `cargo:bookx-text/hyphenate`, `cargo:bookx-text/paragraph`, `mac:reader_book`
- `reader.menu` (source: src/ui/reader_menu.rs, src/ui/reader_settings_extra.rs)
    - Linux: `ui:reader_menu_structure`, `ui:reader_text_popover`, `ui:text_appearance_tweaks`, `ui:reader_new_keys`, `session:header_menus`
- `reader.sidebar` (source: src/ui/reader_side.rs, src/ui/reader_goto.rs, src/ui/reader_search.rs, src/jump_history.rs)
    - Linux: `cargo:bookx/jump_history`, `cargo:bookx/goto`, `cargo:bookx/toc_fold`, `cargo:bookx-lookup/search`, `ui:side_perf`, `ui:side_notes`, `ui:side_a11y`, `ui:reader_goto`, `ui:goto_live_hint`, `ui:toc_collapse`, `ui:search_options`, `ui:search_no_results_page`, `ui:image_viewer`, `ui:skim_preview`, `session:reader_sidebar_toggle`, `session:reader_goto_keys`
    - Windows: `cargo:bookx/jump_history`, `cargo:bookx/goto`, `cargo:bookx/toc_fold`, `cargo:bookx-lookup/search`, `win:reader_footnote_image`, `win:reader_open_turn`
    - macOS: `cargo:bookx/jump_history`, `cargo:bookx/goto`, `cargo:bookx/toc_fold`, `cargo:bookx-lookup/search`, `mac:reader_book`
- `reader.book-map` (source: src/ui/reader_map.rs, src/ui/map_thumbs.rs, crates/bookx-lookup/src/bookmap.rs)
    - Linux: `cargo:bookx-lookup/bookmap`, `cargo:bookx-lookup/mapview`, `cargo:bookx-lookup/thumbs`, `cargo:bookx/map_thumb_disk`, `ui:book_map`, `ui:win9_book_map`, `ui:map_thumb_faithful`, `ui:map_thumb_perf`, `session:book_map_wheel_drag`, `session:book_map_look`
    - Windows: `cargo:bookx-lookup/bookmap`, `cargo:bookx-lookup/mapview`, `cargo:bookx-lookup/thumbs`, `cargo:bookx/map_thumb_disk`
    - macOS: `cargo:bookx-lookup/bookmap`, `cargo:bookx-lookup/mapview`, `cargo:bookx-lookup/thumbs`, `cargo:bookx/map_thumb_disk`
- `reader.themes` (source: src/reader_themes.rs, src/ui/reader_theme_editor.rs)
    - Linux: `cargo:bookx/reader_themes`, `cargo:bookx/book_colors`, `ui:reader_themes`, `ui:book_colors`, `ui:style_accent_colors`, `session:theme_change`, `session:library_look_dark`
    - Windows: `cargo:bookx/reader_themes`, `cargo:bookx/book_colors`, `win:display_theme`, `win:reader_open_turn`
    - macOS: `cargo:bookx/reader_themes`, `cargo:bookx/book_colors`, `mac:reader_book`, by hand: dark/light switch while a window is open (docs/port-macos-real.md §6)
- `reader.book-style` (source: crates/bookx-text/src/css, src/marginals.rs)
    - Linux: `cargo:bookx-text/css_robustness`, `cargo:bookx/marginals`, `ui:book_styles`, `ui:style_generated_content`, `ui:style_marginal_numbers`, `ui:style_auto_margins`, `ui:drop_cap_and_float`, `ui:book_looks`
    - Windows: `cargo:bookx-text/css_robustness`, `cargo:bookx/marginals`, `win:book_own_style`
    - macOS: `cargo:bookx-text/css_robustness`, `cargo:bookx/marginals`
- `reader.footer` (source: src/ui/reader_footer.rs, src/footer_stats.rs)
    - Linux: `cargo:bookx/footer_stats`, `ui:footer_config`, `ui:footer_popover`, `ui:footer_live`, `ui:footer_dialog`, `ui:ltr_footer`, `ui:rtl_footer`, `ui:status_line`, `session:reader_footer_popover`
    - Windows: `cargo:bookx/footer_stats`
    - macOS: `cargo:bookx/footer_stats`
- `reader.selection` (source: src/ui/sel_handles.rs, src/selection_handles.rs)
    - Linux: `cargo:bookx/selection_handles`, `ui:selection_handles`, `ui:selection_handles_columns`, `ui:selection_handles_vertical`, `ui:selection_popover_dialogs`, `ui:selection_popover_narrow`, `ui:keyboard_selection`, `ui:keyboard_selection_extended_after_popover`, `ui:popover_dismiss`, `session:reader_selection_handles`, `session:reader_selection_popover_under_dialog`
    - Windows: `cargo:bookx/selection_handles`
    - macOS: `cargo:bookx/selection_handles`, by hand: mouse drag selects text, toolbar shows (docs/port-macos-real.md §6)
- `reader.typography` (source: crates/bookx-text/src/typography.rs)
    - Linux: `cargo:bookx-text/typography`, `cargo:bookx/tweaks`, `ui:hyphenation`, `ui:optimal_breaks`, `ui:style_tweaks`
    - Windows: `cargo:bookx-text/typography`, `cargo:bookx/tweaks`
    - macOS: `cargo:bookx-text/typography`, `cargo:bookx/tweaks`
- `reader.footnotes` (source: src/footnotes.rs, src/links.rs)
    - Linux: `cargo:bookx/footnotes`, `cargo:bookx/links`, `ui:footnote_popup`, `ui:link_hints`, `ui:uri_links`
    - Windows: `cargo:bookx/footnotes`, `cargo:bookx/links`, `win:reader_footnote_image`
    - macOS: `cargo:bookx/footnotes`, `cargo:bookx/links`, `mac:reader_book`
- `reader.focus` (source: src/chrome_visibility.rs)
    - Linux: `cargo:bookx/chrome_visibility`, `ui:chrome_fades`, `ui:chrome_stays_with_dropdown`, `ui:chrome_stays_with_read_aloud`, `ui:reader_focus_playing`, `ui:reader_focus_speed_reading`, `ui:reader_esc_order`, `session:reader_focus_real`
    - Windows: `cargo:bookx/chrome_visibility`, `win:reader_chrome`
    - macOS: `cargo:bookx/chrome_visibility`
- `reader.speed-reading` (source: src/ui/rsvp.rs, crates/bookx-lookup/src/rsvp.rs)
    - Linux: `cargo:bookx-lookup/rsvp`, `cargo:bookx/rsvp_view`, `ui:speed_reading`, `ui:speed_reading_page`, `ui:speed_reading_keys`, `ui:speed_reading_vs_read_aloud`, `session:speed_reading_real`
    - Windows: `cargo:bookx-lookup/rsvp`, `cargo:bookx/rsvp_view`
    - macOS: `cargo:bookx-lookup/rsvp`, `cargo:bookx/rsvp_view`
- `reader.ruler` (source: src/reading_ruler.rs, src/ui/reading_ruler.rs)
    - Linux: `cargo:bookx/reading_ruler`, `ui:pain_ruler`, `ui:ruler_touch`, `session:reading_ruler_keys`
    - Windows: `cargo:bookx/reading_ruler`
    - macOS: `cargo:bookx/reading_ruler`
- `reader.profiles` (source: src/reading_profiles.rs, src/look_sync.rs)
    - Linux: `cargo:bookx/reading_profiles`, `cargo:bookx/look_sync`, `cargo:bookx-serve/look_repair`, `ui:book_looks`, `ui:profiles_migrate`
    - Windows: `cargo:bookx/reading_profiles`, `cargo:bookx/look_sync`, `cargo:bookx-serve/look_repair`
    - macOS: `cargo:bookx/reading_profiles`, `cargo:bookx/look_sync`, `cargo:bookx-serve/look_repair`
- `reader.position` (source: src/goals.rs, src/reading_stats.rs)
    - Linux: `cargo:bookx/goals`, `cargo:bookx/reading_stats`, `ui:reading_goals`, `ui:reading_stats`
    - Windows: `cargo:bookx/goals`, `cargo:bookx/reading_stats`, `win:annotations_persist`
    - macOS: `cargo:bookx/goals`, `cargo:bookx/reading_stats`, `mac:reader_restart`
- `reader.jump-history` (source: src/jump_history.rs)
    - Linux: `cargo:bookx/jump_history`, `ui:reader_jump_buttons`, `ui:reader_goto`
    - Windows: `cargo:bookx/jump_history`
    - macOS: `cargo:bookx/jump_history`
- `reader.big-books` (source: src/ui/reader.rs)
    - Linux: `ui:big_book_reader`, `ui:big_book_window`, `ui:big_book_opening_page`, `ui:reader_budget`, `session:big_book_reader_session`
    - Windows: `win:memory_footprint`
- `reader.errors` (source: src/ui/reader.rs)
    - Linux: `cargo:bookx-core/evil_epub`, `cargo:bookx-formats/evil_inputs`, `ui:reader_open_error`, `ui:audio_unplayable`
    - Windows: `cargo:bookx-core/evil_epub`, `cargo:bookx-formats/evil_inputs`
    - macOS: `cargo:bookx-core/evil_epub`, `cargo:bookx-formats/evil_inputs`
- `reader.links-images` (source: src/image_view.rs, src/ui/image_viewer.rs)
    - Linux: `cargo:bookx/image_view`, `ui:image_viewer`, `ui:image_alt_in_page_text`
    - Windows: `cargo:bookx/image_view`, `win:reader_footnote_image`
    - macOS: `cargo:bookx/image_view`
- `reader.fixed-rtl` (source: crates/bookx-text, src/ui/reader.rs)
    - Linux: `ui:fixed_layout`, `ui:rtl_text`, `ui:rtl_book`, `ui:rtl_footer`, `ui:ltr_book_tap`, `session:a11y_rtl_keys`
- `reader.page-numbers` (source: src/page_list.rs, crates/bookx-text/src/pages.rs)
    - Linux: `cargo:bookx/page_list`, `cargo:bookx-text/pages`, `ui:reader_goto`, `ui:footer_config`
    - Windows: `cargo:bookx/page_list`, `cargo:bookx-text/pages`
    - macOS: `cargo:bookx/page_list`, `cargo:bookx-text/pages`
- `reader.theme-editor` (source: src/ui/reader_theme_editor.rs, src/reader_themes.rs)
    - Linux: `cargo:bookx/reader_themes`, `ui:reader_themes`
    - Windows: `cargo:bookx/reader_themes`
    - macOS: `cargo:bookx/reader_themes`
- `reader.fonts` (source: src/ui/reader_fonts.rs, src/tweaks.rs)
    - Linux: `cargo:bookx/tweaks`, `ui:book_looks`, `ui:text_appearance_tweaks`, `ui:style_tweaks`
    - Windows: `cargo:bookx/tweaks`, `win:reader_layout_fonts`, by hand: font fallback and CJK shaping by eye (docs/port-windows-macos.md §5)
    - macOS: `cargo:bookx/tweaks`, by hand: CJK and glyph fallback against another reader (docs/port-macos-real.md §7)
- `reader.style-tweaks` (source: src/tweaks.rs, src/ui/reader_style.rs)
    - Linux: `cargo:bookx/tweaks`, `ui:style_tweaks`, `ui:book_styles`, `ui:book_looks`
    - Windows: `cargo:bookx/tweaks`
    - macOS: `cargo:bookx/tweaks`

</details>

### Annotations and highlights

| Feature | Linux | Windows | macOS |
|---|---|---|---|
| `annotations.highlights`: Highlights in colours and styles, notes and bookmarks in the reader; adjust handles; note tooltips | auto | auto | auto |
| `annotations.anchoring`: Highlights stay where their text is (anchored by text, repaired after the book changes) | auto | unit | unit |
| `annotations.history`: History and restore of highlights, notes and bookmarks (journal in the catalogue) | auto | auto | auto |
| `annotations.device-colours`: Colours and styles from your e-reader are kept (highlights repair) | auto | auto | auto |
| `annotations.import`: Import highlights from KOReader, Kindle clippings, Kobo and other files | auto | unit | unit |
| `annotations.export`: Export annotations: Markdown, HTML, JSON, CSV, Readwise, Anki, and as a file next to the book | auto | unit | unit |
| `annotations.side-notes`: Notes in the reader sidebar and a note per highlight | auto | unit | unit |

<details><summary>Tests and sources of this area</summary>

- `annotations.highlights` (source: crates/bookx-text/src/highlight.rs, src/ui/annotations.rs)
    - Linux: `cargo:bookx-text/highlight`, `cargo:bookx-core/annotation_journal`, `ui:highlights`, `ui:highlight_styles`, `ui:highlight_adjust_handles`, `ui:note_tooltip`, `ui:note_hover_and_touch`, `ui:popover_note_from_highlight`, `ui:popover_without_note`, `ui:undo_remove_highlight`, `ui:undo_remove_bookmark`, `session:highlight_and_note`
    - Windows: `cargo:bookx-text/highlight`, `cargo:bookx-core/annotation_journal`, `win:annotations_persist`
    - macOS: `cargo:bookx-text/highlight`, `cargo:bookx-core/annotation_journal`, `mac:reader_book`, `mac:reader_restart`, by hand: selection toolbar with colours, note and copy in the VM (docs/port-macos-real.md §6)
- `annotations.anchoring` (source: crates/bookx-core/src/anchor.rs, src/highlight_repair.rs)
    - Linux: `cargo:bookx-core/anchor`, `cargo:bookx-core/anchor_text`, `cargo:bookx/highlight_repair`, `ui:hl_anchor`, `ui:hl_repair`, `ui:hl_colors`, `session:highlight_import_anchor`, `session:highlight_colors_painted`
    - Windows: `cargo:bookx-core/anchor`, `cargo:bookx-core/anchor_text`, `cargo:bookx/highlight_repair`
    - macOS: `cargo:bookx-core/anchor`, `cargo:bookx-core/anchor_text`, `cargo:bookx/highlight_repair`
- `annotations.history` (source: src/annotation_history.rs, src/ui/annotation_history.rs)
    - Linux: `cargo:bookx-store/annotation_history`, `cargo:bookx-store/annotation_history_migration`, `cargo:bookx/annotation_history`, `ui:annotation_history_restore_after_device_delete`
    - Windows: `cargo:bookx-store/annotation_history`, `cargo:bookx-store/annotation_history_migration`, `cargo:bookx/annotation_history`
    - macOS: `cargo:bookx-store/annotation_history`, `cargo:bookx-store/annotation_history_migration`, `cargo:bookx/annotation_history`
- `annotations.device-colours` (source: src/highlight_repair.rs, crates/bookx-cli/src/highlights.rs)
    - Linux: `cargo:bookx-cli/highlights`, `cargo:bookx-serve/highlight_looks`, `ui:koreader_annotations_colours`
    - Windows: `cargo:bookx-cli/highlights`, `cargo:bookx-serve/highlight_looks`
    - macOS: `cargo:bookx-cli/highlights`, `cargo:bookx-serve/highlight_looks`
- `annotations.import` (source: src/annotation_import.rs)
    - Linux: `cargo:bookx/annotation_import`, `ui:annotations_import`, `ui:annotations_import_devices`
    - Windows: `cargo:bookx/annotation_import`
    - macOS: `cargo:bookx/annotation_import`
- `annotations.export` (source: src/annotation_export.rs, crates/bookx-lookup/src/export.rs)
    - Linux: `cargo:bookx/annotation_export`, `cargo:bookx-lookup/export`, `cargo:bookx-lookup/anki`, `cargo:bookx/send_notes`, `cargo:bookx/readwise_sync`, `ui:annotations_export`, `ui:notes_readwise_job`, `ui:send_with_notes`
    - Windows: `cargo:bookx/annotation_export`, `cargo:bookx-lookup/export`, `cargo:bookx-lookup/anki`, `cargo:bookx/send_notes`, `cargo:bookx/readwise_sync`
    - macOS: `cargo:bookx/annotation_export`, `cargo:bookx-lookup/export`, `cargo:bookx-lookup/anki`, `cargo:bookx/send_notes`, `cargo:bookx/readwise_sync`
- `annotations.side-notes` (source: src/side_notes.rs, src/ui/note_row.rs)
    - Linux: `cargo:bookx/side_notes`, `ui:side_notes`, `ui:notes_check_geometry`
    - Windows: `cargo:bookx/side_notes`
    - macOS: `cargo:bookx/side_notes`

</details>

### Dictionaries, vocabulary and statistics

| Feature | Linux | Windows | macOS |
|---|---|---|---|
| `lookup.dictionaries`: Dictionaries (StarDict): automatic download, install, order, lookup popup, default on, offline behaviour | auto | unit | semi |
| `lookup.wikipedia-translate`: Wikipedia and translation lookups with pictures, order of web sites, history, offline messages | auto | unit | unit |
| `lookup.vocabulary`: Vocabulary: words saved from lookups, list with filters, glossary import/export, remove with undo, marks in text | auto | unit | unit |
| `lookup.own-terms`: My own words and definitions: user terms and phrases, scopes, shown in lookups | auto | unit | unit |
| `lookup.statistics`: Reading statistics: time, pages, streaks, per book and per day; empty state | auto | unit | unit |

<details><summary>Tests and sources of this area</summary>

- `lookup.dictionaries` (source: src/dictionaries.rs, src/dict_install.rs, src/dict_auto.rs, src/ui/dict_settings.rs, crates/bookx-lookup/src/stardict.rs)
    - Linux: `cargo:bookx/dict_install`, `cargo:bookx/dictionaries`, `cargo:bookx/dict_auto`, `cargo:bookx/dict_catalog`, `cargo:bookx-lookup/evil_stardict`, `cargo:bookx-lookup/dictset`, `ui:dictionary`, `ui:dictionary_button`, `ui:dictionary_missing`, `ui:dict_*`, `session:lookup_dictionary`, `session:lookup_dictionary_download`
    - Windows: `cargo:bookx/dict_install`, `cargo:bookx/dictionaries`, `cargo:bookx/dict_auto`, `cargo:bookx/dict_catalog`, `cargo:bookx-lookup/evil_stardict`, `cargo:bookx-lookup/dictset`
    - macOS: `cargo:bookx/dict_install`, `cargo:bookx/dictionaries`, `cargo:bookx/dict_auto`, `cargo:bookx/dict_catalog`, `cargo:bookx-lookup/evil_stardict`, `cargo:bookx-lookup/dictset`, by hand: dictionary button in the selection toolbar (docs/port-macos-real.md §6)
- `lookup.wikipedia-translate` (source: crates/bookx-sources/src/wikipedia.rs, src/ui/lookup_settings.rs, src/web.rs)
    - Linux: `cargo:bookx-sources/wikipedia`, `cargo:bookx/lookup_prefs`, `ui:wiki_image`, `ui:wiki_image_cached`, `ui:wiki_image_offline`, `ui:wiki_image_missing`, `ui:sources_priority_ui`, `ui:pain_offline`, `session:lookup_wikipedia`, `session:lookup_translate`, `session:lookup_wikipedia_image`, `session:lookup_wikipedia_image_net`
    - Windows: `cargo:bookx-sources/wikipedia`, `cargo:bookx/lookup_prefs`
    - macOS: `cargo:bookx-sources/wikipedia`, `cargo:bookx/lookup_prefs`
- `lookup.vocabulary` (source: src/vocabulary.rs, src/ui/vocab_list.rs, crates/bookx-lookup/src/vocab.rs)
    - Linux: `cargo:bookx-lookup/vocab`, `cargo:bookx/vocabulary`, `cargo:bookx/vocab_marks`, `ui:vocabulary`, `ui:vocab_*`, `ui:win8_vocab_placeholders`, `ui:win9_vocab_remove_undo`, `ui:win9_vocab_header`, `session:vocab_words_page`
    - Windows: `cargo:bookx-lookup/vocab`, `cargo:bookx/vocabulary`, `cargo:bookx/vocab_marks`
    - macOS: `cargo:bookx-lookup/vocab`, `cargo:bookx/vocabulary`, `cargo:bookx/vocab_marks`
- `lookup.own-terms` (source: src/ui/vocab_own.rs, crates/bookx-lookup/src/own.rs)
    - Linux: `cargo:bookx-lookup/own`, `ui:vocab_own_*`, `session:vocab_own_light_wide`, `session:vocab_own_in_lookup`, `session:vocab_own_keyboard`
    - Windows: `cargo:bookx-lookup/own`
    - macOS: `cargo:bookx-lookup/own`
- `lookup.statistics` (source: src/reading_stats.rs, src/ui/stats.rs, crates/bookx-lookup/src/stats.rs, crates/bookx-store/src/stats.rs)
    - Linux: `cargo:bookx-lookup/stats`, `cargo:bookx-store/stats_migration`, `cargo:bookx/reading_stats`, `ui:reading_stats`, `ui:win8_stats_empty`
    - Windows: `cargo:bookx-lookup/stats`, `cargo:bookx-store/stats_migration`, `cargo:bookx/reading_stats`
    - macOS: `cargo:bookx-lookup/stats`, `cargo:bookx-store/stats_migration`, `cargo:bookx/reading_stats`

</details>

### PDF, comics and vertical text

| Feature | Linux | Windows | macOS |
|---|---|---|---|
| `formats-read.pdf`: PDF reading: open, navigate, outline, select and highlight, search, crop and invert, password, scanned, reflow, bookmarks | auto | unit | unit |
| `formats-read.comics`: Comics and manga (CBZ, CBR, CBT): single, two-page and webtoon layouts, reading direction, smart zoom, guided panels, thumbnails, memory | auto | auto | auto |
| `formats-read.vertical`: Vertical writing (Japanese, Chinese): layout, chapters, scrolling, read aloud, Aozora | auto | unit | unit |
| `formats-read.fb2`: FB2, MOBI, AZW3, DOCX, RTF and other formats read through the format readers | auto | auto | auto |
| `formats-read.comic-settings`: Comic settings page: reading direction, fit, smart zoom defaults, e-ink, per-book memory | auto | unit | unit |

<details><summary>Tests and sources of this area</summary>

- `formats-read.pdf` (source: crates/bookx-pdf, src/pdf.rs, src/ui/reader_pdf.rs)
    - Linux: `cargo:bookx-pdf`, `cargo:bookx-formats/pdf`, `ui:pdf_*`, `ui:pdf_menu_narrow`, `session:pdf_reading`
    - Windows: `cargo:bookx-pdf`, `cargo:bookx-formats/pdf`
    - macOS: `cargo:bookx-pdf`, `cargo:bookx-formats/pdf`
- `formats-read.comics` (source: crates/bookx-comic, src/comic.rs, src/ui/reader_comic.rs)
    - Linux: `cargo:bookx-comic`, `cargo:bookx/comic`, `ui:comic_*`, `ui:comic_menu_and_look`, `session:comic_smart_zoom`, `session:comic_manga`, `session:comic_modes_input`, `session:comic_dark_and_light`
    - Windows: `cargo:bookx-comic`, `cargo:bookx/comic`, `win:comic_reader`
    - macOS: `cargo:bookx-comic`, `cargo:bookx/comic`, `mac:comic`
- `formats-read.vertical` (source: crates/bookx-text/src/vertical.rs)
    - Linux: `cargo:bookx-text/pipeline`, `ui:vertical_*`, `session:vertical_reading`, `session:vertical_aozora`
    - Windows: `cargo:bookx-text/pipeline`
    - macOS: `cargo:bookx-text/pipeline`
- `formats-read.fb2` (source: crates/bookx-formats)
    - Linux: `cargo:bookx-formats/readers`, `ui:import_formats`
    - Windows: `cargo:bookx-formats/readers`, `win:fb2_reader`, `win:import_mobi_kepub`
    - macOS: `cargo:bookx-formats/readers`, `mac:@cli`, `mac:@convert`
- `formats-read.comic-settings` (source: src/ui/comic_settings.rs, crates/bookx-comic/src/settings.rs)
    - Linux: `cargo:bookx-comic`, `ui:comic_prefs`, `ui:comic_look`, `ui:comic_memory`, `ui:comic_fit`, `ui:comic_ignore_info_and_library_direction`
    - Windows: `cargo:bookx-comic`
    - macOS: `cargo:bookx-comic`

</details>

### Audiobooks

| Feature | Linux | Windows | macOS |
|---|---|---|---|
| `audiobooks.add`: Adding an audiobook: folder, zip, single file; tags, chapters and cover; filters | auto | auto | auto |
| `audiobooks.player`: The player: play, pause, seek, chapters, speed, sleep timer, bookmarks, resume, finished, cover banner | auto | auto | auto |
| `audiobooks.mini-player`: Mini player bar that follows you through the app (dock, editor, close, replay) | auto | unit | unit |
| `audiobooks.media-keys`: Keyboard and media keys, MPRIS (desktop media controls) | auto | n/a (MPRIS is a D-Bus service of Linux desktops; no media-key...) | n/a (MPRIS is a D-Bus service of Linux desktops; Now Playing...) |
| `audiobooks.statistics`: Listening statistics and import of state from other apps | auto | auto | auto |
| `audiobooks.link`: An audiobook for an e-book you own: link them and switch between reading and listening | auto | auto | auto |
| `audiobooks.cli`: Audiobooks from the command line: library add, audiobooks list, audiobooks progress | auto | auto | auto |
| `audiobooks.audio-output`: Sound output: PipeWire/Pulse/ALSA players on Linux, WASAPI and CoreAudio through cpal on Windows and macOS (bookx-cli audio-check) | auto | auto | auto |
| `audiobooks.formats`: Audio formats: MP3 (ID3v2), M4A/M4B (chapters), Ogg/Opus/Vorbis, FLAC, WAV; hostile tags are limited | auto | auto | auto |

<details><summary>Tests and sources of this area</summary>

- `audiobooks.add` (source: crates/bookx-audiobooks, crates/bookx-audio/src/scan.rs)
    - Linux: `cargo:bookx-audiobooks`, `cargo:bookx-audio/scan`, `cargo:bookx-audio/evil_tags`, `cargo:bookx-cli/library_add_audio`, `ui:audio_import`, `ui:audio_filters`, `ui:audio_state_import`
    - Windows: `cargo:bookx-audiobooks`, `cargo:bookx-audio/scan`, `cargo:bookx-audio/evil_tags`, `cargo:bookx-cli/library_add_audio`, `win:audiobook_player`
    - macOS: `cargo:bookx-audiobooks`, `cargo:bookx-audio/scan`, `cargo:bookx-audio/evil_tags`, `cargo:bookx-cli/library_add_audio`, `mac:audiobook`
- `audiobooks.player` (source: src/ui/audiobook_player.rs, crates/bookx-audio/src/player.rs)
    - Linux: `cargo:bookx-audio/player`, `cargo:bookx-audio/stretch`, `cargo:bookx-audio/decode`, `cargo:bookx/audiobook`, `ui:audio_player`, `ui:audio_speed`, `ui:audio_sleep`, `ui:audio_bookmarks`, `ui:audio_bookmark_undo`, `ui:audio_resume`, `ui:audio_finish`, `ui:audio_one_place`, `ui:audio_play_not_read`, `ui:audio_banner_cover`, `ui:book_banner_labels`, `ui:audio_player_centred_1024x900`, `ui:audio_player_scale_900x600`, `ui:audio_narrow_900x600`, `ui:audio_a11y_icons`, `session:audiobook_keys`, `session:audiobook_dark_small`
    - Windows: `cargo:bookx-audio/player`, `cargo:bookx-audio/stretch`, `cargo:bookx-audio/decode`, `cargo:bookx/audiobook`, `win:audiobook_player`, by hand: real speakers and headphones (touch_print_hardware)
    - macOS: `cargo:bookx-audio/player`, `cargo:bookx-audio/stretch`, `cargo:bookx-audio/decode`, `cargo:bookx/audiobook`, `mac:audiobook`, by hand: real speakers and AirPods (docs/port-macos-real.md §7)
- `audiobooks.mini-player` (source: src/mini_player.rs, src/ui/mini_player.rs)
    - Linux: `cargo:bookx/mini_player`, `ui:audio_mini_*`
    - Windows: `cargo:bookx/mini_player`
    - macOS: `cargo:bookx/mini_player`
- `audiobooks.media-keys` (source: src/mpris.rs)
    - Linux: `cargo:bookx/mpris`, `session:audiobook_mpris`
    - Windows: n/a, MPRIS is a D-Bus service of Linux desktops; no media-key integration is implemented (the app starts without a session bus)
    - macOS: n/a, MPRIS is a D-Bus service of Linux desktops; Now Playing is not implemented
- `audiobooks.statistics` (source: crates/bookx-audiobooks/src/stats.rs)
    - Linux: `cargo:bookx-audiobooks/stats`, `cargo:bookx-store/listen`, `ui:audio_stats`, `ui:audio_stats_import`, `ui:audio_state_tables`
    - Windows: `cargo:bookx-audiobooks/stats`, `cargo:bookx-store/listen`
    - macOS: `cargo:bookx-audiobooks/stats`, `cargo:bookx-store/listen`
- `audiobooks.link` (source: src/audiobook_link.rs, crates/bookx-audio/src/link.rs)
    - Linux: `cargo:bookx/audiobook_link`, `cargo:bookx-audio/link`, `ui:abs_linked`
    - Windows: `cargo:bookx/audiobook_link`, `cargo:bookx-audio/link`
    - macOS: `cargo:bookx/audiobook_link`, `cargo:bookx-audio/link`
- `audiobooks.cli` (source: crates/bookx-cli/src/audiobooks.rs)
    - Linux: `cargo:bookx-cli/audiobooks`, `cargo:bookx-cli/library_add_audio`
    - Windows: `cargo:bookx-cli/audiobooks`, `cargo:bookx-cli/library_add_audio`
    - macOS: `cargo:bookx-cli/audiobooks`, `cargo:bookx-cli/library_add_audio`
- `audiobooks.audio-output` (source: crates/bookx-audio/src/output.rs, crates/bookx-audio/src/native.rs, crates/bookx-cli/src/audio_check.rs)
    - Linux: `cargo:bookx-cli/audio_check`, `cargo:bookx-audio/command`, by hand: pacat/pw-cat latency on a real sound card (docs/remaining.md PLAT-3)
    - Windows: `cargo:bookx-cli/audio_check`, `cargo:bookx-audio/command`, `win:audio_check`, `smoke:audio`, by hand: listen to the two tones on a real PC (docs/port-windows-vm.md §6)
    - macOS: `cargo:bookx-cli/audio_check`, `cargo:bookx-audio/command`, `mac:@audio-check`, `smoke:audio`, by hand: two tones on the real output at low volume (docs/port-macos-real.md §2)
- `audiobooks.formats` (source: crates/bookx-audio)
    - Linux: `cargo:bookx-audio/evil_tags`, `cargo:bookx-audio/id3`, `cargo:bookx-audio/mp4`, `cargo:bookx-audio/ogg`, `cargo:bookx-audio/vorbis`, `cargo:bookx-audio/decode`, `ui:audio_unplayable`, `ui:audio_import`
    - Windows: `cargo:bookx-audio/evil_tags`, `cargo:bookx-audio/id3`, `cargo:bookx-audio/mp4`, `cargo:bookx-audio/ogg`, `cargo:bookx-audio/vorbis`, `cargo:bookx-audio/decode`, `win:audiobook_player`
    - macOS: `cargo:bookx-audio/evil_tags`, `cargo:bookx-audio/id3`, `cargo:bookx-audio/mp4`, `cargo:bookx-audio/ogg`, `cargo:bookx-audio/vorbis`, `cargo:bookx-audio/decode`, `mac:audiobook`

</details>

### Read aloud

| Feature | Linux | Windows | macOS |
|---|---|---|---|
| `readaloud.player-card`: Read aloud: the player card (play, pause, skip, speed, chapters, sleep timer), drag, restore, many books | auto | auto | auto |
| `readaloud.voices`: Voices: Kokoro and Piper (ONNX Runtime, espeak-ng), download of the first voice, model catalogue, installed packs, offline install | auto | auto | auto |
| `readaloud.server`: A voice server (OpenAI-compatible, XTTS v2, Fish Speech) as the voice | auto | auto | auto |
| `readaloud.save-audio`: Save as audio: a chapter or the book as a WAV (and later) file | auto | unit | auto |
| `readaloud.narration`: Narrating a book into the EPUB (media overlays), play it back with highlighting; the editor adds and removes narration | auto | unit | unit |
| `readaloud.settings`: Read aloud settings: engine, voice, cache, limits (Preferences, Text to Speech) | auto | unit | unit |

<details><summary>Tests and sources of this area</summary>

- `readaloud.player-card` (source: src/tts_player.rs, src/ui/tts_player.rs, src/ui/reader_tts.rs)
    - Linux: `cargo:bookx/tts_player`, `cargo:bookx/tts`, `cargo:bookx/card_layout`, `cargo:bookx-tts`, `ui:tts_read_aloud`, `ui:tts_controls`, `ui:tts_sleep`, `ui:tts_player_card`, `ui:tts_player_drag`, `ui:tts_player_seek_chapter`, `ui:tts_chapters`, `ui:tts_multi_book`, `ui:cards_*`, `session:read_aloud_flow`, `session:tts_player_card_real`, `session:cards_drag_real`, `session:cards_restore_real`, `session:tts_two_books_real`, `session:reader_read_aloud_stays`, `session:cards_no_overlap_real`
    - Windows: `cargo:bookx/tts_player`, `cargo:bookx/tts`, `cargo:bookx/card_layout`, `cargo:bookx-tts`, `win:read_aloud_mock`
    - macOS: `cargo:bookx/tts_player`, `cargo:bookx/tts`, `cargo:bookx/card_layout`, `cargo:bookx-tts`, `mac:readaloud`
- `readaloud.voices` (source: crates/bookx-tts, src/voice_download.rs, src/ui/tts_settings.rs)
    - Linux: `cargo:bookx-tts/runtime_catalog`, `cargo:bookx-tts/offline`, `cargo:bookx/voice_download`, `ui:tts_prep_*`, `ui:tts_installed_pack`, `ui:tts_no_pack`, `ui:tts_needs_espeak`, `ui:tts_migrates_speechd`, `ui:tts_settings_page`, `session:voice_download_background_real`
    - Windows: `cargo:bookx-tts/runtime_catalog`, `cargo:bookx-tts/offline`, `cargo:bookx/voice_download`, `win:runtime_download`, `smoke:runtime`, by hand: read aloud with a real voice (docs/port-windows-vm.md §6)
    - macOS: `cargo:bookx-tts/runtime_catalog`, `cargo:bookx-tts/offline`, `cargo:bookx/voice_download`, `mac:@runtime`, `smoke:runtime`, by hand: a real voice download (docs/port-macos-real.md §8)
- `readaloud.server` (source: crates/bookx-tts/src/server.rs)
    - Linux: `cargo:bookx-tts/live`, `cargo:bookx-tts/server`, `ui:tts_server`
    - Windows: `cargo:bookx-tts/live`, `cargo:bookx-tts/server`
    - macOS: `cargo:bookx-tts/live`, `cargo:bookx-tts/server`
- `readaloud.save-audio` (source: src/tts_export.rs, crates/bookx-tts/src/export.rs)
    - Linux: `cargo:bookx/tts_export`, `cargo:bookx-tts/export`, `ui:tts_save_audio`
    - Windows: `cargo:bookx/tts_export`, `cargo:bookx-tts/export`
    - macOS: `cargo:bookx/tts_export`, `cargo:bookx-tts/export`, `mac:readaloud`
- `readaloud.narration` (source: src/narration.rs, src/overlay_play.rs, crates/bookx-editing/src/media_overlay_narrate.rs)
    - Linux: `cargo:bookx-editing/media_overlay`, `cargo:bookx-editing/media_overlay_narrate`, `cargo:bookx/narration`, `cargo:bookx/overlay_play`, `ui:editor_narration`, `ui:reader_narration`, `ui:editor_narration_background`
    - Windows: `cargo:bookx-editing/media_overlay`, `cargo:bookx-editing/media_overlay_narrate`, `cargo:bookx/narration`, `cargo:bookx/overlay_play`
    - macOS: `cargo:bookx-editing/media_overlay`, `cargo:bookx-editing/media_overlay_narrate`, `cargo:bookx/narration`, `cargo:bookx/overlay_play`
- `readaloud.settings` (source: src/ui/tts_settings.rs)
    - Linux: `cargo:bookx-tts/offline`, `ui:tts_settings_page`
    - Windows: `cargo:bookx-tts/offline`
    - macOS: `cargo:bookx-tts/offline`

</details>

### Book editor

| Feature | Linux | Windows | macOS |
|---|---|---|---|
| `editor.open-save`: Open a book in the editor (from the library or `bookx-cli edit`), edit text, save into the EPUB, tabs, foreign-file banner | auto | auto | auto |
| `editor.code-view`: The code view: syntax highlighting, marks column, pairs, hidden characters, navigation, rename, format, hints, insert, context menu | auto | manual | auto |
| `editor.completion-snippets`: Completion and snippets: tag, attribute and class completion, snippet engine and files, Tab | auto | unit | unit |
| `editor.preferences`: Editor preferences: code font, tab width, colour scheme and own schemes, spell underlines, keys | auto | unit | unit |
| `editor.files`: Files and tabs: rename and bulk rename with link repair, new file and templates, merge by dragging, reorder, file list extras | auto | unit | unit |
| `editor.search`: Editor search and replace: find bar, modes (text, regex, function, fuzzy), scopes, saved searches, search in tags | auto | unit | unit |
| `editor.tags`: Tag actions and the markup menu: wrap, unwrap, rename tag, insert hyperlink, image, table | auto | unit | unit |
| `editor.check`: Checking the book: the validator, the Problems panel, jump to next problem, compact list | auto | unit | auto |
| `editor.toc`: Table of contents: generate, edit, move, nest, drag and drop, mark as TOC | auto | unit | auto |
| `editor.spelling`: Spelling: check panel, live underlines, Hunspell dictionaries per OS, user words, import of dictionaries | auto | manual | manual |
| `editor.reports`: Reports: words, characters, classes, files, links, images, styles; open from a row | auto | unit | unit |
| `editor.special-chars`: Special characters: search by name, recent, insert | auto | unit | unit |
| `editor.preview`: Preview: live rendering with synchronised scrolling, click selects the source, reload, pick, colours | auto | unit | unit |
| `editor.split-merge`: Splitting a file at the cursor or at headings, merging with the next file | auto | unit | unit |
| `editor.checkpoints-compare`: Checkpoints (create, restore, compare) and compare with another book, revert buttons | auto | unit | unit |
| `editor.live-css`: Live CSS: edit the style and see the page change at once | auto | unit | unit |
| `editor.tools.fix-clean`: Tools, Fix & Clean: reformat markup, smarten punctuation, fix HTML, upgrade to EPUB 3, fix problems automatically | auto | unit | unit |
| `editor.tools.styles`: Tools, Styles: transform styles and HTML rule builders, remove unused CSS, filter style information | auto | unit | unit |
| `editor.tools.media-fonts`: Tools, Media and Fonts: delete unused media, manage and embed fonts, set cover, compress images, shrink fonts, external resources | auto | manual | manual |
| `editor.tools.structure-access`: Tools, Structure and Accessibility: semantics, accessibility metadata, check accessibility, jacket page, inline contents page, arrange files | auto | unit | unit |
| `editor.tools.links`: Tools, Links: check external links, repair broken links, move files to a folder | auto | unit | unit |
| `editor.tools.plugins`: Tools, Plugins: transforms and actions of plugins in the editor, trust sheet, safe mode | auto | unit | unit |
| `editor.book-menu`: The Book menu: properties, metadata, convert, export, preferences, window features | auto | unit | unit |
| `editor.window`: Editor window: panels, sidebar names, small windows (900 px), banner, dialogs density | auto | **UNTESTED** | **UNTESTED** |

<details><summary>Tests and sources of this area</summary>

- `editor.open-save` (source: src/ui/editor/mod.rs, src/editor_state.rs)
    - Linux: `cargo:bookx/editor_state`, `cargo:bookx-editing/pipeline`, `ui:editor_view`, `ui:editor_tabs`, `ui:editor_files_multi`, `ui:editor_foreign_banner`, `ui:editor_x_edit_cli`, `ui:editor_x_open_with`, `ui:editor_banner`, `ui:editor_struct_foreign`, `session:editor_edit_and_replace`
    - Windows: `cargo:bookx/editor_state`, `cargo:bookx-editing/pipeline`, `win:editor_open_save`
    - macOS: `cargo:bookx/editor_state`, `cargo:bookx-editing/pipeline`, `mac:editor`
- `editor.code-view` (source: src/ui/editor/codeview.rs, src/ui/syntax.rs, src/editor_marks.rs)
    - Linux: `cargo:bookx-editing/code_format`, `cargo:bookx-editing/code_marks`, `cargo:bookx-editing/code_nav`, `cargo:bookx-editing/code_style`, `cargo:bookx/editor_marks`, `ui:editor_code_*`, `ui:editor_syntax_normal_file`, `ui:editor_live_marks`, `ui:editor_live_pairs`, `ui:editor_live_hidden`, `ui:editor_marks_append`, `ui:editor_code_ctrl_hover`, `ui:editor_markup_menu`, `ui:editor_goto_mark`, `ui:editor_code_im_commit`, `session:editor_code_ctrl_click`, `session:editor_code_context_menu`, `session:editor_code_format_keys`, `session:editor_code_marks_visual`, `session:editor_code_tag_keys`, `session:editor_ctrl_hover`, `session:editor_alt_x`
    - Windows: `cargo:bookx-editing/code_format`, `cargo:bookx-editing/code_marks`, `cargo:bookx-editing/code_nav`, `cargo:bookx-editing/code_style`, `cargo:bookx/editor_marks`, by hand: Japanese IME composition (scenario ime_input)
    - macOS: `cargo:bookx-editing/code_format`, `cargo:bookx-editing/code_marks`, `cargo:bookx-editing/code_nav`, `cargo:bookx-editing/code_style`, `cargo:bookx/editor_marks`, `mac:editor`, by hand: syntax highlighting needs the GtkSourceView data (docs/port-macos-real.md §2)
- `editor.completion-snippets` (source: src/editor_complete.rs, src/editor_snippets.rs, src/ui/editor/completion.rs, src/ui/editor/snippets.rs)
    - Linux: `cargo:bookx/editor_complete`, `cargo:bookx/editor_snippets`, `ui:editor_code_complete`, `ui:editor_completion_debounce`, `ui:editor_snippet_engine`, `ui:editor_snippet_files`, `ui:editor_snippet_form`, `ui:editor_live_complete`, `ui:editor_live_snippets`, `session:editor_code_complete_keys`, `session:editor_snippet_tab`, `session:editor_completion_vulkan`
    - Windows: `cargo:bookx/editor_complete`, `cargo:bookx/editor_snippets`
    - macOS: `cargo:bookx/editor_complete`, `cargo:bookx/editor_snippets`
- `editor.preferences` (source: src/editor_prefs.rs, src/ui/editor/prefs_page.rs)
    - Linux: `cargo:bookx/editor_prefs`, `cargo:bookx/editor_keymap`, `ui:editor_prefs_live`, `ui:editor_prefs_persist`, `ui:editor_keys_registry`, `ui:editor10_sidebar_key_and_prefs`, `ui:editor_colors`, `ui:editor_live_a11y_spelling`, `session:editor_prefs_page`, `session:editor_rebind_real_keys`
    - Windows: `cargo:bookx/editor_prefs`, `cargo:bookx/editor_keymap`
    - macOS: `cargo:bookx/editor_prefs`, `cargo:bookx/editor_keymap`
- `editor.files` (source: crates/bookx-editing/src/files.rs, src/ui/editor/files.rs)
    - Linux: `cargo:bookx-editing/files`, `cargo:bookx-editing/fonts_images_integration`, `ui:editor_rename_refs`, `ui:editor_x_files`, `ui:editor_struct_merge_drag`, `ui:editor_palette`, `session:editor_file_drag_merge`, `session:editor_file_drag_reorder`, `session:editor_palette_keys`
    - Windows: `cargo:bookx-editing/files`, `cargo:bookx-editing/fonts_images_integration`
    - macOS: `cargo:bookx-editing/files`, `cargo:bookx-editing/fonts_images_integration`
- `editor.search` (source: src/editor_search.rs, src/ui/editor/search_bar.rs)
    - Linux: `cargo:bookx/editor_search`, `cargo:bookx/editor_search_modes`, `cargo:bookx/editor_search_fn`, `cargo:bookx/editor_search_fuzzy`, `cargo:bookx/editor_search_saved`, `cargo:bookx-editing/tag_search`, `cargo:bookx-editing/fuzzy`, `ui:editor_search_context`, `ui:editor_search_bar`, `ui:editor_search_markup_tag`, `ui:editor_saved_searches`, `ui:editor_function_mode`, `ui:editor_fuzzy_mode`, `ui:editor_fn_functions`, `ui:editor_find_rows`, `session:editor_search_bar_session`
    - Windows: `cargo:bookx/editor_search`, `cargo:bookx/editor_search_modes`, `cargo:bookx/editor_search_fn`, `cargo:bookx/editor_search_fuzzy`, `cargo:bookx/editor_search_saved`, `cargo:bookx-editing/tag_search`, `cargo:bookx-editing/fuzzy`
    - macOS: `cargo:bookx/editor_search`, `cargo:bookx/editor_search_modes`, `cargo:bookx/editor_search_fn`, `cargo:bookx/editor_search_fuzzy`, `cargo:bookx/editor_search_saved`, `cargo:bookx-editing/tag_search`, `cargo:bookx-editing/fuzzy`
- `editor.tags` (source: crates/bookx-editing/src/tags.rs, src/ui/editor/tags.rs)
    - Linux: `cargo:bookx-editing/markup`, `cargo:bookx-editing/links_property`, `ui:editor_tags`, `ui:editor_x_links`, `ui:editor_code_insert`, `ui:editor_markup_menu`, `session:editor_markup_menu_fits_1280`, `session:editor_code_insert_dialogs`
    - Windows: `cargo:bookx-editing/markup`, `cargo:bookx-editing/links_property`
    - macOS: `cargo:bookx-editing/markup`, `cargo:bookx-editing/links_property`
- `editor.check` (source: crates/bookx-editing/src/validate.rs, src/ui/editor/check_panel.rs)
    - Linux: `cargo:bookx-editing/validate_integration`, `cargo:bookx-editing/epubveri_oracle`, `cargo:bookx-editing/robustness`, `ui:editor_check`, `ui:editor_problems`, `ui:editor_problems_compact`, `session:editor_problems_open`
    - Windows: `cargo:bookx-editing/validate_integration`, `cargo:bookx-editing/epubveri_oracle`, `cargo:bookx-editing/robustness`
    - macOS: `cargo:bookx-editing/validate_integration`, `cargo:bookx-editing/epubveri_oracle`, `cargo:bookx-editing/robustness`, `mac:editor`
- `editor.toc` (source: crates/bookx-editing/src/toc_gen.rs, src/ui/editor/toc_tab.rs)
    - Linux: `cargo:bookx-editing/toc_gen`, `cargo:bookx-editing/toc_ops`, `ui:editor_toc`, `ui:editor_struct_toc`, `session:editor_toc_drag`
    - Windows: `cargo:bookx-editing/toc_gen`, `cargo:bookx-editing/toc_ops`
    - macOS: `cargo:bookx-editing/toc_gen`, `cargo:bookx-editing/toc_ops`, `mac:editor`
- `editor.spelling` (source: crates/bookx-editing/src/spell.rs, src/editor_spell.rs, src/editor_spell_dicts.rs)
    - Linux: `cargo:bookx-editing/spell_integration`, `cargo:bookx/editor_spell`, `cargo:bookx/editor_spell_dicts`, `cargo:bookx-editing/spell_user`, `cargo:bookx/os_paths`, `ui:editor_spelling`, `ui:editor_live_spell`, `ui:editor_live_spellpanel`, `ui:editor_live_spellpanel_scope`, `ui:editor_live_spelldicts`, `ui:editor_spell_undo`
    - Windows: `cargo:bookx-editing/spell_integration`, `cargo:bookx/editor_spell`, `cargo:bookx/editor_spell_dicts`, `cargo:bookx-editing/spell_user`, `cargo:bookx/os_paths`, by hand: a dictionary dropped into share/hunspell (docs/port-os-integration.md §6)
    - macOS: `cargo:bookx-editing/spell_integration`, `cargo:bookx/editor_spell`, `cargo:bookx/editor_spell_dicts`, `cargo:bookx-editing/spell_user`, `cargo:bookx/os_paths`, by hand: Hunspell dictionary in ~/Library/Spelling (docs/port-os-integration.md §6)
- `editor.reports` (source: crates/bookx-editing/src/reports.rs, src/ui/editor/reports.rs)
    - Linux: `cargo:bookx-editing/reports`, `cargo:bookx-editing/css_compare_reports`, `ui:editor_reports`, `session:editor_reports_double_click`
    - Windows: `cargo:bookx-editing/reports`, `cargo:bookx-editing/css_compare_reports`
    - macOS: `cargo:bookx-editing/reports`, `cargo:bookx-editing/css_compare_reports`
- `editor.special-chars` (source: src/editor_chars.rs, src/ui/editor/special_chars.rs, crates/bookx-editing/src/charinfo.rs)
    - Linux: `cargo:bookx/editor_chars`, `cargo:bookx-editing/charinfo`, `ui:editor_chars`, `ui:editor_chars_narrow`
    - Windows: `cargo:bookx/editor_chars`, `cargo:bookx-editing/charinfo`
    - macOS: `cargo:bookx/editor_chars`, `cargo:bookx-editing/charinfo`
- `editor.preview` (source: src/ui/editor/preview.rs, crates/bookx-editing/src/preview_map.rs)
    - Linux: `cargo:bookx-editing/preview_map`, `cargo:bookx-editing/scroll_sync`, `ui:editor_pv_*`, `ui:editor_scroll_sync`, `ui:editor_scroll_sync_old`, `ui:editor11_preview_colours`, `ui:editor_preview_head_900`, `session:editor_preview_click`, `session:editor_scroll_sync_wheel`
    - Windows: `cargo:bookx-editing/preview_map`, `cargo:bookx-editing/scroll_sync`
    - macOS: `cargo:bookx-editing/preview_map`, `cargo:bookx-editing/scroll_sync`
- `editor.split-merge` (source: crates/bookx-editing/src/split_merge.rs, src/ui/editor/split.rs)
    - Linux: `cargo:bookx-editing/split_merge_integration`, `ui:editor_split_merge`, `ui:editor_split_cursor`, `ui:editor_split_pick`, `ui:editor_split_dialog`, `session:editor_split_at_cursor`
    - Windows: `cargo:bookx-editing/split_merge_integration`
    - macOS: `cargo:bookx-editing/split_merge_integration`
- `editor.checkpoints-compare` (source: crates/bookx-editing/src/checkpoints.rs, crates/bookx-editing/src/compare.rs)
    - Linux: `cargo:bookx-editing/checkpoints`, `cargo:bookx-editing/compare`, `ui:editor_checkpoints`, `ui:editor_checkpoint_rows`, `ui:editor_checkpoints_dialog`, `ui:editor_compare`, `ui:editor_revert_buttons`, `ui:editor_revert_enabled`
    - Windows: `cargo:bookx-editing/checkpoints`, `cargo:bookx-editing/compare`
    - macOS: `cargo:bookx-editing/checkpoints`, `cargo:bookx-editing/compare`
- `editor.live-css` (source: crates/bookx-editing/src/live_css.rs, src/ui/editor/live_css.rs)
    - Linux: `cargo:bookx-editing/live_css`, `ui:editor_live_css`
    - Windows: `cargo:bookx-editing/live_css`
    - macOS: `cargo:bookx-editing/live_css`
- `editor.tools.fix-clean` (source: crates/bookx-editing/src/fixes.rs, src/editor_tools.rs, src/ui/editor/tools.rs)
    - Linux: `cargo:bookx-editing/fixes`, `cargo:bookx-editing/upgrade`, `cargo:bookx-editing/pipeline`, `cargo:bookx/editor_tools`, `cargo:bookx-cli/more`, `ui:editor_tools`, `ui:editor_x_text`, `ui:editor_x_dialogs`, `ui:editor_delete_rules`, `ui:editor_header_menus`, `session:editor_tools_smoke_1280`, `session:editor_tools_smoke_900`
    - Windows: `cargo:bookx-editing/fixes`, `cargo:bookx-editing/upgrade`, `cargo:bookx-editing/pipeline`, `cargo:bookx/editor_tools`, `cargo:bookx-cli/more`
    - macOS: `cargo:bookx-editing/fixes`, `cargo:bookx-editing/upgrade`, `cargo:bookx-editing/pipeline`, `cargo:bookx/editor_tools`, `cargo:bookx-cli/more`
- `editor.tools.styles` (source: crates/bookx-editing/src/transform_css.rs, transform_html.rs, filter_styles.rs)
    - Linux: `cargo:bookx-editing/transform_css`, `cargo:bookx-editing/transform_html`, `cargo:bookx-editing/filter_styles`, `ui:editor_x_styles`
    - Windows: `cargo:bookx-editing/transform_css`, `cargo:bookx-editing/transform_html`, `cargo:bookx-editing/filter_styles`
    - macOS: `cargo:bookx-editing/transform_css`, `cargo:bookx-editing/transform_html`, `cargo:bookx-editing/filter_styles`
- `editor.tools.media-fonts` (source: crates/bookx-editing/src/fonts_manage.rs, images.rs, cover.rs, src/ui/editor/fonts_manager.rs)
    - Linux: `cargo:bookx-editing/fonts_images_integration`, `cargo:bookx-editing/fonts_manage`, `cargo:bookx-editing/cover`, `cargo:bookx-editing/images`, `cargo:bookx-editing/font_layout`, `ui:editor_x_media`, `ui:editor_x_embed_dialog`, `ui:editor_struct_fonts`, `ui:editor_struct_cover`, `ui:editor_fonts_empty`, `ui:editor_cover_dialog`
    - Windows: `cargo:bookx-editing/fonts_images_integration`, `cargo:bookx-editing/fonts_manage`, `cargo:bookx-editing/cover`, `cargo:bookx-editing/images`, `cargo:bookx-editing/font_layout`, by hand: embedding system fonts (font discovery differs per OS)
    - macOS: `cargo:bookx-editing/fonts_images_integration`, `cargo:bookx-editing/fonts_manage`, `cargo:bookx-editing/cover`, `cargo:bookx-editing/images`, `cargo:bookx-editing/font_layout`, by hand: embedding system fonts
- `editor.tools.structure-access` (source: crates/bookx-editing/src/accessibility.rs, jacket.rs, a11y_meta.rs, inline_toc.rs)
    - Linux: `cargo:bookx-editing/accessibility`, `cargo:bookx-editing/jacket`, `cargo:bookx-editing/a11y_meta`, `cargo:bookx-editing/inline_toc`, `cargo:bookx-editing/semantics`, `ui:editor_x_access`, `ui:editor_struct_a11y`, `ui:editor_struct_jacket`, `ui:editor_struct_html`, `ui:editor_a11y_sets`, `ui:editor_struct_dialogs`, `session:editor_struct_dialogs_1280`, `session:editor_struct_dialogs_900`
    - Windows: `cargo:bookx-editing/accessibility`, `cargo:bookx-editing/jacket`, `cargo:bookx-editing/a11y_meta`, `cargo:bookx-editing/inline_toc`, `cargo:bookx-editing/semantics`
    - macOS: `cargo:bookx-editing/accessibility`, `cargo:bookx-editing/jacket`, `cargo:bookx-editing/a11y_meta`, `cargo:bookx-editing/inline_toc`, `cargo:bookx-editing/semantics`
- `editor.tools.links` (source: crates/bookx-editing/src/links.rs)
    - Linux: `cargo:bookx-editing/links_property`, `ui:editor_x_links`, `ui:editor_links_progress`
    - Windows: `cargo:bookx-editing/links_property`
    - macOS: `cargo:bookx-editing/links_property`
- `editor.tools.plugins` (source: src/ui/editor/plugin_host.rs, src/ui/plugin_trust.rs)
    - Linux: `cargo:bookx-plugin/editor_plugin`, `ui:editor_plugin_trim`, `ui:editor_plugin_off`, `ui:editor_plugin_trust_sheet`, `ui:editor_plugin_safe_mode`, `session:plugin_trust_sheet`
    - Windows: `cargo:bookx-plugin/editor_plugin`
    - macOS: `cargo:bookx-plugin/editor_plugin`
- `editor.book-menu` (source: src/ui/editor/mod.rs)
    - Linux: `cargo:bookx/editor_structure`, `ui:editor_book_menu_enabled`, `ui:editor_x_window`, `ui:editor_header_menus`, `ui:editor_toast_undo`
    - Windows: `cargo:bookx/editor_structure`
    - macOS: `cargo:bookx/editor_structure`
- `editor.window` (source: src/ui/editor/mod.rs)
    - Linux: `ui:editor_main_900`, `ui:editor_panels_one`, `ui:editor_sidebar_names`, `ui:editor_dialog_density_900`, `ui:editor_view`, `ui:big_book_editor`, `session:editor_code_dialogs_small`, `session:big_book_editor_session`, `session:dialog_close_keys`

</details>

### Metadata and covers

| Feature | Linux | Windows | macOS |
|---|---|---|---|
| `metadata.edit`: Edit metadata: title, authors, series, tags, language, identifiers, description, rating; edit dialog | auto | auto | auto |
| `metadata.fetch`: Fetch Metadata from Open Library, Google Books, Wikidata, Hardcover: one book, many books, new books automatically | auto | auto | auto |
| `metadata.sources-priority`: Metadata sources: which source wins per field, author name order | auto | unit | unit |
| `metadata.preflight`: Check before sending or converting: warns about missing title, author, cover, unreadable names for a device | auto | unit | unit |
| `metadata.provenance`: Metadata provenance: who set each field, tidy and undo | auto | auto | auto |
| `metadata.identifiers`: ISBN and identifier handling, filename guessing, name tidy | auto | auto | auto |
| `metadata.covers`: Covers: set, crop, generate from title, fetch; the library shows them | auto | auto | auto |

<details><summary>Tests and sources of this area</summary>

- `metadata.edit` (source: src/ui/meta_edit.rs, src/ui/metadata.rs, crates/bookx-core/src/opf.rs)
    - Linux: `cargo:bookx-core/opf`, `cargo:bookx-cli/more`, `ui:meta_editor_provenance`, `ui:meta_bulk_provenance`, `ui:meta_tidy_provenance`, `ui:meta_series`
    - Windows: `cargo:bookx-core/opf`, `cargo:bookx-cli/more`, `win:metadata_offline`
    - macOS: `cargo:bookx-core/opf`, `cargo:bookx-cli/more`, `mac:convert_meta`
- `metadata.fetch` (source: src/metadata_fetch.rs, src/bulk_fetch.rs, crates/bookx-sources/src/sources.rs)
    - Linux: `cargo:bookx-sources/metadata_lookup`, `cargo:bookx-sources/offline`, `cargo:bookx/metadata_fetch`, `cargo:bookx/bulk_fetch`, `cargo:bookx/source_priority`, `ui:fetch_metadata`, `ui:meta_bulk_review`, `ui:meta_bulk_apply`, `ui:meta_bulk_undo`, `ui:meta_auto`, `ui:meta_fetch_health`, `ui:cat_fetch_import`, `ui:cat_cache`, `ui:meta_preflight`
    - Windows: `cargo:bookx-sources/metadata_lookup`, `cargo:bookx-sources/offline`, `cargo:bookx/metadata_fetch`, `cargo:bookx/bulk_fetch`, `cargo:bookx/source_priority`, `win:metadata_offline`
    - macOS: `cargo:bookx-sources/metadata_lookup`, `cargo:bookx-sources/offline`, `cargo:bookx/metadata_fetch`, `cargo:bookx/bulk_fetch`, `cargo:bookx/source_priority`, `mac:convert_meta`
- `metadata.sources-priority` (source: src/source_priority.rs, src/ui/source_settings.rs)
    - Linux: `cargo:bookx/source_priority`, `cargo:bookx-sources/aliases`, `ui:sources_priority_ui`
    - Windows: `cargo:bookx/source_priority`, `cargo:bookx-sources/aliases`
    - macOS: `cargo:bookx/source_priority`, `cargo:bookx-sources/aliases`
- `metadata.preflight` (source: src/preflight.rs, src/ui/preflight.rs)
    - Linux: `cargo:bookx/preflight`, `ui:meta_preflight`, `ui:meta_preflight_gate`, `ui:meta_preflight_device`
    - Windows: `cargo:bookx/preflight`
    - macOS: `cargo:bookx/preflight`
- `metadata.provenance` (source: crates/bookx-store/src/provenance.rs)
    - Linux: `cargo:bookx-store/extras`, `ui:meta_tidy_provenance`, `ui:meta_editor_provenance`, `ui:meta_bulk_provenance`, `ui:health_provenance`, `ui:patches_provenance`
    - Windows: `cargo:bookx-store/extras`
    - macOS: `cargo:bookx-store/extras`
- `metadata.identifiers` (source: crates/bookx-sources/src/isbn.rs, identifiers.rs, filename.rs, tidy.rs)
    - Linux: `cargo:bookx-sources/isbn`, `cargo:bookx-sources/identifiers`, `cargo:bookx-sources/filename`, `cargo:bookx-sources/tidy`, `cargo:bookx-sources/template`, `ui:lib9_import_dialog`
    - Windows: `cargo:bookx-sources/isbn`, `cargo:bookx-sources/identifiers`, `cargo:bookx-sources/filename`, `cargo:bookx-sources/tidy`, `cargo:bookx-sources/template`
    - macOS: `cargo:bookx-sources/isbn`, `cargo:bookx-sources/identifiers`, `cargo:bookx-sources/filename`, `cargo:bookx-sources/tidy`, `cargo:bookx-sources/template`
- `metadata.covers` (source: crates/bookx-sources/src/cover.rs, crates/bookx-editing/src/cover.rs)
    - Linux: `cargo:bookx-sources/cover`, `cargo:bookx-editing/cover`
    - Windows: `cargo:bookx-sources/cover`, `cargo:bookx-editing/cover`, `win:cover_display`
    - macOS: `cargo:bookx-sources/cover`, `cargo:bookx-editing/cover`

</details>

### Conversion and formats

| Feature | Linux | Windows | macOS |
|---|---|---|---|
| `convert.input-formats`: Input formats: EPUB, FB2/FBZ, MOBI/AZW/AZW3/AZW4/PRC, DOCX, ODT, RTF, TXT/Markdown, HTML(Z), PDB/PML, RB, SNB, TCR, LRF, LIT, CHM, CBZ/CBR/CBT/CBC, DJVU, PDF | auto | auto | auto |
| `convert.output-formats`: Output formats (Convert To): EPUB, KEPUB, AZW3, MOBI, FB2, DOCX, RTF, HTML(Z), Markdown, TXT(Z), PDB, PMLZ, RB, SNB, OEB, ZIP | auto | auto | auto |
| `convert.options`: Conversion options: presets, device profiles, smarten punctuation, unwrap lines, auto contents, split large files, remove unused CSS | auto | auto | auto |
| `convert.dialog`: Convert from the library: Convert To menu and the Conversion Options page, queued in jobs | auto | auto | auto |
| `convert.report`: Conversion report: what changed and what was lost, how well each format converts | auto | auto | auto |
| `convert.cli`: Convert from the command line (`bookx-cli convert`, `presets`) | auto | auto | auto |

<details><summary>Tests and sources of this area</summary>

- `convert.input-formats` (source: crates/bookx-formats, `bookx-cli formats`)
    - Linux: `cargo:bookx-formats/readers`, `cargo:bookx-formats/evil_inputs`, `cargo:bookx-formats/evil_rar`, `cargo:bookx-formats/evil_djvu`, `cargo:bookx-convert/roundtrip`, `ui:import_formats`, `ui:convert_formats`, `ui:convert_more_formats`
    - Windows: `cargo:bookx-formats/readers`, `cargo:bookx-formats/evil_inputs`, `cargo:bookx-formats/evil_rar`, `cargo:bookx-formats/evil_djvu`, `cargo:bookx-convert/roundtrip`, `win:import_formats`, `win:import_mobi_kepub`, `win:fb2_reader`
    - macOS: `cargo:bookx-formats/readers`, `cargo:bookx-formats/evil_inputs`, `cargo:bookx-formats/evil_rar`, `cargo:bookx-formats/evil_djvu`, `cargo:bookx-convert/roundtrip`, `mac:@cli`, `mac:@convert`
- `convert.output-formats` (source: crates/bookx-convert/src/writers)
    - Linux: `cargo:bookx-convert/epub_writer`, `cargo:bookx-convert/kepub`, `cargo:bookx-convert/mobi`, `cargo:bookx-convert/docx`, `cargo:bookx-convert/rtf`, `cargo:bookx-convert/flat_formats`, `cargo:bookx-convert/new_formats`, `cargo:bookx-convert/pdb`, `cargo:bookx-convert/rb_snb`, `cargo:bookx-convert/roundtrip`, `cargo:bookx-convert/parity`, `ui:convert_formats`, `ui:convert_more_formats`
    - Windows: `cargo:bookx-convert/epub_writer`, `cargo:bookx-convert/kepub`, `cargo:bookx-convert/mobi`, `cargo:bookx-convert/docx`, `cargo:bookx-convert/rtf`, `cargo:bookx-convert/flat_formats`, `cargo:bookx-convert/new_formats`, `cargo:bookx-convert/pdb`, `cargo:bookx-convert/rb_snb`, `cargo:bookx-convert/roundtrip`, `cargo:bookx-convert/parity`, `win:convert_cli`
    - macOS: `cargo:bookx-convert/epub_writer`, `cargo:bookx-convert/kepub`, `cargo:bookx-convert/mobi`, `cargo:bookx-convert/docx`, `cargo:bookx-convert/rtf`, `cargo:bookx-convert/flat_formats`, `cargo:bookx-convert/new_formats`, `cargo:bookx-convert/pdb`, `cargo:bookx-convert/rb_snb`, `cargo:bookx-convert/roundtrip`, `cargo:bookx-convert/parity`, `mac:@convert`
- `convert.options` (source: crates/bookx-convert/src/options.rs, src/ui/convert_options.rs)
    - Linux: `cargo:bookx-convert/pipeline`, `cargo:bookx/convert_prefs`, `ui:convert_options`, `ui:convert_formats`
    - Windows: `cargo:bookx-convert/pipeline`, `cargo:bookx/convert_prefs`, `win:convert_dialog`
    - macOS: `cargo:bookx-convert/pipeline`, `cargo:bookx/convert_prefs`, `mac:convert_meta`
- `convert.dialog` (source: src/ui/convert_options.rs, crates/bookx-convert/src/queue.rs)
    - Linux: `cargo:bookx-convert/regressions`, `ui:convert_options`, `ui:convert_formats`
    - Windows: `cargo:bookx-convert/regressions`, `win:convert_dialog`
    - macOS: `cargo:bookx-convert/regressions`, `mac:convert_meta`
- `convert.report` (source: crates/bookx-convert/src/report.rs)
    - Linux: `cargo:bookx-convert/report`, `ui:meta_conversion_report`
    - Windows: `cargo:bookx-convert/report`
    - macOS: `cargo:bookx-convert/report`
- `convert.cli` (source: crates/bookx-cli)
    - Linux: `cargo:bookx-cli/cli`
    - Windows: `cargo:bookx-cli/cli`, `win:convert_cli`
    - macOS: `cargo:bookx-cli/cli`, `mac:@convert`

</details>

### Devices and sync

| Feature | Linux | Windows | macOS |
|---|---|---|---|
| `sync.devices-window`: The Devices button and window: detected e-readers, other drives, books on the device, folder on the device, options | auto | n/a (Detection of mounts is by /proc/mounts, udisks and GVfs,...) | n/a (Detection of mounts is by /proc/mounts, udisks and GVfs,...) |
| `sync.send-to-device`: Send to device: books to Kobo, Kindle, generic and Boox readers with conversion and notes; file names the device can store | auto | auto | auto |
| `sync.device-recognition`: How Bookx recognises a device (vendor, model, file system, folder layout), device names and default folders | auto | n/a (udisks and sysfs identification are Linux only) | n/a (udisks and sysfs identification are Linux only) |
| `sync.mtp`: Phones and Android e-readers over MTP (GVfs) | auto | n/a (MTP goes through GVfs, a Linux desktop service) | n/a (MTP goes through GVfs, a Linux desktop service) |
| `sync.webdav-folders`: Cloud folders (WebDAV) as a device | auto | auto | auto |
| `sync.device-sync`: Syncing progress, highlights and notes with a device (KOReader on USB or by wire); automatic sync when connected | auto | auto | auto |
| `sync.kosync`: Reading progress sync with KOReader (KOSync server and client): account, what syncs, activity, auto-sync, live updates | auto | auto | auto |
| `sync.koreader-annotations`: KOReader highlights, notes and bookmarks sync (per-highlight, conflicts, live, device ahead banner, History) | auto | auto | auto |
| `sync.email`: Send by e-mail and to a Kindle: SMTP settings, send a book | auto | auto | auto |
| `sync.hardcover-readwise`: Hardcover, Readwise and Anki sync/export of reading state and highlights | auto | auto | auto |

<details><summary>Tests and sources of this area</summary>

- `sync.devices-window` (source: src/ui/devices.rs, src/devices.rs, crates/bookx-serve/src/devices.rs)
    - Linux: `cargo:bookx-serve/devices_integration`, `cargo:bookx-serve/device_zoo`, `cargo:bookx/devices`, `cargo:bookx-serve/identity`, `ui:device_*`, `ui:devwin_icons`, `ui:devwin_dav_check`, `ui:device_ui`, `ui:device_button`, `session:devices_folder_typed`, `session:devices_folder_top_level`, `session:device_window_a11y`, `session:device_banner_a11y`
    - Windows: n/a, Detection of mounts is by /proc/mounts, udisks and GVfs, which only Linux has; Windows and macOS only offer plain folders and drives by path
    - macOS: n/a, Detection of mounts is by /proc/mounts, udisks and GVfs, which only Linux has; macOS only offers plain folders by path
- `sync.send-to-device` (source: crates/bookx-serve/src/devices.rs, src/send_notes.rs)
    - Linux: `cargo:bookx-serve/devices_integration`, `cargo:bookx-serve/device_zoo`, `cargo:bookx-serve/kobo_snapshot`, `cargo:bookx-cli/device_check`, `ui:send_to_device`, `ui:send_with_notes`, `ui:device_round_checks`
    - Windows: `cargo:bookx-serve/devices_integration`, `cargo:bookx-serve/device_zoo`, `cargo:bookx-serve/kobo_snapshot`, `cargo:bookx-cli/device_check`, `win:usb_reader`
    - macOS: `cargo:bookx-serve/devices_integration`, `cargo:bookx-serve/device_zoo`, `cargo:bookx-serve/kobo_snapshot`, `cargo:bookx-cli/device_check`, by hand: send to a real e-reader (docs/port-macos-real.md §7)
- `sync.device-recognition` (source: crates/bookx-serve/src/identity.rs, device_names.rs, src/ui/device_scan.rs)
    - Linux: `cargo:bookx-serve/identity`, `cargo:bookx-serve/device_zoo`, `ui:device_scan_stall`, `ui:device_others`, `ui:device_card`, `ui:device_folder`, `ui:device_options`, `ui:device_grid`
    - Windows: n/a, udisks and sysfs identification are Linux only
    - macOS: n/a, udisks and sysfs identification are Linux only
- `sync.mtp` (source: crates/bookx-serve/src/mtp.rs)
    - Linux: `cargo:bookx-serve/mtp`
    - Windows: n/a, MTP goes through GVfs, a Linux desktop service
    - macOS: n/a, MTP goes through GVfs, a Linux desktop service
- `sync.webdav-folders` (source: crates/bookx-serve/src/webdav.rs)
    - Linux: `cargo:bookx-serve/server_integration`, `ui:devwin_dav_check`
    - Windows: `cargo:bookx-serve/server_integration`
    - macOS: `cargo:bookx-serve/server_integration`
- `sync.device-sync` (source: src/device_sync.rs, src/ui/sync_window.rs)
    - Linux: `cargo:bookx/device_sync`, `cargo:bookx-serve/syncplan`, `cargo:bookx-serve/sync_rule`, `ui:device_sync_ui`, `ui:device_auto_sync`, `ui:sync_menu`, `ui:sync_notes_default`, `ui:sync_restart`
    - Windows: `cargo:bookx/device_sync`, `cargo:bookx-serve/syncplan`, `cargo:bookx-serve/sync_rule`
    - macOS: `cargo:bookx/device_sync`, `cargo:bookx-serve/syncplan`, `cargo:bookx-serve/sync_rule`
- `sync.kosync` (source: crates/bookx-serve/src/kosync.rs, kosync_client.rs, src/kosync_sync.rs)
    - Linux: `cargo:bookx-serve/koreader_annotations`, `cargo:bookx-serve/server_integration`, `cargo:bookx/kosync_sync`, `cargo:bookx/kosync_queue`, `cargo:bookx-cli/cli`, `ui:sharing_kosync`, `ui:sync_prefs_ia`, `ui:sync_prefs_live`, `ui:sync_account_ui`, `ui:sync_account_needs_server`, `ui:sync_stepper`, `ui:sync_qr_code`, `ui:koreader_annotations_sync_states`, `ui:accounts_screen`, `ui:win11_sync_rows_one_window`, `ui:koreader_device_names`, `session:sync_activity_window`, `session:live_sync_highlight`, `session:live_sync_ahead_banner`
    - Windows: `cargo:bookx-serve/koreader_annotations`, `cargo:bookx-serve/server_integration`, `cargo:bookx/kosync_sync`, `cargo:bookx/kosync_queue`, `cargo:bookx-cli/cli`, `win:serve_content`
    - macOS: `cargo:bookx-serve/koreader_annotations`, `cargo:bookx-serve/server_integration`, `cargo:bookx/kosync_sync`, `cargo:bookx/kosync_queue`, `cargo:bookx-cli/cli`
- `sync.koreader-annotations` (source: crates/bookx-serve/src/annotation_sync.rs, src/annotation_sync.rs, koreader-plugin/)
    - Linux: `cargo:bookx-serve/koreader_annotations`, `cargo:bookx/annotation_sync`, `cargo:bookx/annotation_sync_ui`, `cargo:bookx/bookmark_sync`, `cargo:bookx/sync_live`, `ui:koreader_annotations`, `ui:koreader_annotations_conflicts`, `ui:koreader_annotations_refused`, `ui:koreader_annotations_ui`, `ui:koreader_annotations_bookmarks`, `ui:koreader_annotations_activity`, `ui:koreader_annotations_live_reader`, `ui:koreader_annotations_live_burst`, `ui:koreader_annotations_live_conflict`, `ui:koreader_annotations_live_ahead`
    - Windows: `cargo:bookx-serve/koreader_annotations`, `cargo:bookx/annotation_sync`, `cargo:bookx/annotation_sync_ui`, `cargo:bookx/bookmark_sync`, `cargo:bookx/sync_live`
    - macOS: `cargo:bookx-serve/koreader_annotations`, `cargo:bookx/annotation_sync`, `cargo:bookx/annotation_sync_ui`, `cargo:bookx/bookmark_sync`, `cargo:bookx/sync_live`
- `sync.email` (source: crates/bookx-serve/src/mail.rs, src/emailing.rs)
    - Linux: `cargo:bookx-serve/smtp_send`, `cargo:bookx/emailing`, `ui:email_book`
    - Windows: `cargo:bookx-serve/smtp_send`, `cargo:bookx/emailing`
    - macOS: `cargo:bookx-serve/smtp_send`, `cargo:bookx/emailing`
- `sync.hardcover-readwise` (source: src/hardcover_sync.rs, src/readwise_sync.rs, crates/bookx-lookup/src/anki.rs)
    - Linux: `cargo:bookx/readwise_sync`, `cargo:bookx/hardcover_sync`, `cargo:bookx-lookup/anki`, `ui:notes_readwise_job`, `ui:cat_trackers`
    - Windows: `cargo:bookx/readwise_sync`, `cargo:bookx/hardcover_sync`, `cargo:bookx-lookup/anki`
    - macOS: `cargo:bookx/readwise_sync`, `cargo:bookx/hardcover_sync`, `cargo:bookx-lookup/anki`

</details>

### Servers (OPDS, content, Audiobookshelf, mail)

| Feature | Linux | Windows | macOS |
|---|---|---|---|
| `serve.content-server`: The content server: web page, download, covers, accounts, read-only, trusted proxy (`bookx-cli serve`, Preferences, Sync) | auto | auto | auto |
| `serve.opds-server`: OPDS server: an OPDS feed and web client for e-readers and reading apps | auto | auto | auto |
| `serve.opds-client`: Online catalogues (OPDS client): browse, sign in, download, add a catalogue, remove with undo | auto | auto | auto |
| `serve.pwa`: The web client (installable web app with reading) of the content server | auto | auto | auto |
| `serve.audiobookshelf`: Audiobookshelf-compatible server: login, libraries, items, playback sessions, progress, bookmarks, covers, Socket.IO, downloads, accounts and tokens, linked e-books | auto | auto | auto |
| `serve.reverse-proxy`: Behind a reverse proxy: sub-path, trusted proxies, Host header, WebSocket, streaming, HTTPS, public URL (nginx, Caddy, Traefik, HAProxy, Apache) | auto | auto | auto |
| `serve.qr-sharing`: QR code for the server address (phones scan to connect) | auto | auto | auto |
| `serve.firewall`: Port and firewall hints for the servers | auto | n/a (the hint reads firewall-cmd, which only Linux...) | n/a (the hint reads firewall-cmd, which only Linux...) |
| `serve.accounts`: Per-user accounts and guest collections of the content server (tags decide what an account sees) | auto | auto | auto |
| `serve.kobo-sync`: Kobo-native endpoints of the content server (library sync snapshot) | auto | auto | auto |
| `serve.streaming`: Streaming of large files with ranges and zip streaming | auto | auto | auto |

<details><summary>Tests and sources of this area</summary>

- `serve.content-server` (source: crates/bookx-serve/src/server.rs, routes.rs, src/sharing.rs)
    - Linux: `cargo:bookx-serve/server_integration`, `cargo:bookx-serve/hardening`, `cargo:bookx-serve/evil_wire`, `cargo:bookx-serve/tls`, `cargo:bookx-serve/streaming`, `cargo:bookx-serve/network_coexist`, `cargo:bookx/sharing`, `ui:sharing`, `ui:sharing_lan`, `ui:sharing_https`, `ui:sharing_https_files`, `ui:sharing_proxy`, `ui:sync_proxy_settings`, `ui:accounts_win11_fit`
    - Windows: `cargo:bookx-serve/server_integration`, `cargo:bookx-serve/hardening`, `cargo:bookx-serve/evil_wire`, `cargo:bookx-serve/tls`, `cargo:bookx-serve/streaming`, `cargo:bookx-serve/network_coexist`, `cargo:bookx/sharing`, `win:serve_content`, `win:serve_opds_open`
    - macOS: `cargo:bookx-serve/server_integration`, `cargo:bookx-serve/hardening`, `cargo:bookx-serve/evil_wire`, `cargo:bookx-serve/tls`, `cargo:bookx-serve/streaming`, `cargo:bookx-serve/network_coexist`, `cargo:bookx/sharing`, `mac:@serve`
- `serve.opds-server` (source: crates/bookx-serve/src/opds.rs)
    - Linux: `cargo:bookx-serve/server_integration`, `cargo:bookx-serve/evil_range`, `ui:sharing`
    - Windows: `cargo:bookx-serve/server_integration`, `cargo:bookx-serve/evil_range`, `win:serve_opds_open`, `win:serve_content`
    - macOS: `cargo:bookx-serve/server_integration`, `cargo:bookx-serve/evil_range`, `mac:@serve`
- `serve.opds-client` (source: src/opds_browse.rs, src/ui/opds.rs, crates/bookx-serve/src/opds_client.rs)
    - Linux: `cargo:bookx/opds_browse`, `cargo:bookx-serve/opds_client`, `ui:opds_browse`, `ui:opds_errors`, `ui:opds_sign_in`, `ui:win8_opds_add`, `ui:opds_win9`, `ui:lib10_catalogues_page`, `ui:lib10_catalogue_remove_undo`
    - Windows: `cargo:bookx/opds_browse`, `cargo:bookx-serve/opds_client`, `win:opds_client_local`
    - macOS: `cargo:bookx/opds_browse`, `cargo:bookx-serve/opds_client`
- `serve.pwa` (source: crates/bookx-serve/src/pwa.rs, crates/bookx-serve/src/pwa/)
    - Linux: `cargo:bookx-serve/server_integration`
    - Windows: `cargo:bookx-serve/server_integration`, `win:serve_content`
    - macOS: `cargo:bookx-serve/server_integration`
- `serve.audiobookshelf` (source: crates/bookx-serve/src/abs/, src/ui/abs_share.rs, crates/bookx-cli/src/abs_cmd.rs)
    - Linux: `cargo:bookx-serve/abs_auth`, `cargo:bookx-serve/abs_catalogue`, `cargo:bookx-serve/abs_conformance`, `cargo:bookx-serve/abs_play`, `cargo:bookx-serve/abs_progress`, `cargo:bookx-serve/abs_socket`, `cargo:bookx-serve/abs_ebook`, `cargo:bookx-serve/abs_stats`, `cargo:bookx-serve/evil_abs`, `cargo:bookx-cli/abs_cli`, `cargo:bookx-cli/abs_external`, `ui:abs_prefs`, `ui:abs_first_run`, `ui:abs_linked`, `ui:secrets_migrate`
    - Windows: `cargo:bookx-serve/abs_auth`, `cargo:bookx-serve/abs_catalogue`, `cargo:bookx-serve/abs_conformance`, `cargo:bookx-serve/abs_play`, `cargo:bookx-serve/abs_progress`, `cargo:bookx-serve/abs_socket`, `cargo:bookx-serve/abs_ebook`, `cargo:bookx-serve/abs_stats`, `cargo:bookx-serve/evil_abs`, `cargo:bookx-cli/abs_cli`, `cargo:bookx-cli/abs_external`, `win:serve_content`
    - macOS: `cargo:bookx-serve/abs_auth`, `cargo:bookx-serve/abs_catalogue`, `cargo:bookx-serve/abs_conformance`, `cargo:bookx-serve/abs_play`, `cargo:bookx-serve/abs_progress`, `cargo:bookx-serve/abs_socket`, `cargo:bookx-serve/abs_ebook`, `cargo:bookx-serve/abs_stats`, `cargo:bookx-serve/evil_abs`, `cargo:bookx-cli/abs_cli`, `cargo:bookx-cli/abs_external`, `mac:@serve`
- `serve.reverse-proxy` (source: crates/bookx-serve/src/hostguard.rs, net.rs, ws.rs, src/ui/proxy_settings.rs)
    - Linux: `cargo:bookx-serve/network_proxy`, `cargo:bookx-serve/network_proxy_streaming`, `cargo:bookx-serve/network_real_proxy`, `cargo:bookx-serve/network_coexist`, `cargo:bookx-mcp/behind_proxy`, `ui:sharing_proxy`, `ui:sync_proxy_settings`, `ui:abs_prefs`, by hand: real nginx, Caddy, Traefik, HAProxy, Apache in build-aux/proxy-tests.sh (not part of ui-tests)
    - Windows: `cargo:bookx-serve/network_proxy`, `cargo:bookx-serve/network_proxy_streaming`, `cargo:bookx-serve/network_real_proxy`, `cargo:bookx-serve/network_coexist`, `cargo:bookx-mcp/behind_proxy`
    - macOS: `cargo:bookx-serve/network_proxy`, `cargo:bookx-serve/network_proxy_streaming`, `cargo:bookx-serve/network_real_proxy`, `cargo:bookx-serve/network_coexist`, `cargo:bookx-mcp/behind_proxy`
- `serve.qr-sharing` (source: crates/bookx-serve/src/qr.rs, src/ui/qr_dialog.rs)
    - Linux: `cargo:bookx-serve/server_integration`, `ui:sync_qr_code`
    - Windows: `cargo:bookx-serve/server_integration`
    - macOS: `cargo:bookx-serve/server_integration`
- `serve.firewall` (source: src/sharing.rs)
    - Linux: `ui:sharing_lan`
    - Windows: n/a, the hint reads firewall-cmd, which only Linux distributions have
    - macOS: n/a, the hint reads firewall-cmd, which only Linux distributions have
- `serve.accounts` (source: crates/bookx-serve/src/accounts.rs, src/ui/accounts.rs, src/account_model.rs)
    - Linux: `cargo:bookx-serve/abs_auth`, `cargo:bookx-serve/server_integration`, `cargo:bookx/account_model`, `ui:accounts_screen`, `ui:sync_account_ui`
    - Windows: `cargo:bookx-serve/abs_auth`, `cargo:bookx-serve/server_integration`, `cargo:bookx/account_model`
    - macOS: `cargo:bookx-serve/abs_auth`, `cargo:bookx-serve/server_integration`, `cargo:bookx/account_model`
- `serve.kobo-sync` (source: crates/bookx-serve/src/kobo.rs)
    - Linux: `cargo:bookx-serve/kobo_snapshot`
    - Windows: `cargo:bookx-serve/kobo_snapshot`
    - macOS: `cargo:bookx-serve/kobo_snapshot`
- `serve.streaming` (source: crates/bookx-serve/src/stream.rs, zipstream.rs)
    - Linux: `cargo:bookx-serve/streaming`, `cargo:bookx-serve/evil_range`, `cargo:bookx-serve/streaming_memory`
    - Windows: `cargo:bookx-serve/streaming`, `cargo:bookx-serve/evil_range`, `cargo:bookx-serve/streaming_memory`
    - macOS: `cargo:bookx-serve/streaming`, `cargo:bookx-serve/evil_range`, `cargo:bookx-serve/streaming_memory`

</details>

### Backup and restore

| Feature | Linux | Windows | macOS |
|---|---|---|---|
| `backup.destinations`: Backup places: folder, drive, network share, cloud-drive folder, WebDAV; several at once; what each place copies; first copy waits; retention | auto | auto | auto |
| `backup.incremental`: Making backups: incremental content-addressed repository (new files only), catalogue and notes journal, how big, verify after write | auto | auto | auto |
| `backup.encryption`: Encrypting copies, change the passphrase, passwords in the secret store | auto | auto | auto |
| `backup.restore`: Restoring: whole library, only missing files, into a new folder, on a new computer, from the catalogue snapshot | auto | auto | auto |
| `backup.check-clean`: Checking and cleaning a place: verify (deep), garbage collection, locks taken over | auto | auto | auto |
| `backup.webdav`: WebDAV destination (Nextcloud): address check, wrong password, backup and restore | auto | auto | auto |
| `backup.places-detection`: Detecting places to back up to (mounted drives, GVfs shares, cloud folders) | auto | n/a (Detection reads /proc/mounts and GVfs mounts, a Linux...) | n/a (Detection reads /proc/mounts and GVfs mounts, a Linux...) |
| `backup.catalogue-snapshots`: Catalogue snapshots in .bookx-backups (library backup/snapshots/restore) and automatic snapshots | auto | auto | auto |

<details><summary>Tests and sources of this area</summary>

- `backup.destinations` (source: crates/bookx-backup, src/backups.rs, src/ui/backup.rs)
    - Linux: `cargo:bookx-backup`, `cargo:bookx/backups`, `ui:backup_destinations`, `ui:backup_scope_explanation`, `ui:backup_estimate_and_banner`, `ui:backup_old_place_waits`, `ui:backup_place_dialog`, `ui:backup_webdav_place_dialog`, `ui:backup_places_a11y`, `ui:backup_remove`, `ui:backup_on_exit`, `ui:backup_cancel`, by hand: real WebDAV, Nextcloud, NAS and cloud drives (docs/remaining.md DATA-6)
    - Windows: `cargo:bookx-backup`, `cargo:bookx/backups`, `win:backup_restore`, `win:webdav_backup`, by hand: a real network share and cloud drive
    - macOS: `cargo:bookx-backup`, `cargo:bookx/backups`, `mac:@backup`, by hand: a real network share and cloud drive
- `backup.incremental` (source: crates/bookx-backup/src/repo)
    - Linux: `cargo:bookx-backup/repo`, `cargo:bookx-cli/backup_repo`, `cargo:bookx-cli/backup`, `ui:backup_incremental`, `ui:backup_catalogue_only`, `ui:backup_journal`, `ui:health_backup_restore`
    - Windows: `cargo:bookx-backup/repo`, `cargo:bookx-cli/backup_repo`, `cargo:bookx-cli/backup`, `win:backup_restore`
    - macOS: `cargo:bookx-backup/repo`, `cargo:bookx-cli/backup_repo`, `cargo:bookx-cli/backup`, `mac:@backup`
- `backup.encryption` (source: crates/bookx-backup/src/crypto.rs, src/ui/backup.rs)
    - Linux: `cargo:bookx-backup/repo_rekey`, `cargo:bookx-backup/evil_backup`, `ui:backup_restore_encrypted`, `ui:backup_change_passphrase`, `ui:backup_change_passphrase_refused`
    - Windows: `cargo:bookx-backup/repo_rekey`, `cargo:bookx-backup/evil_backup`
    - macOS: `cargo:bookx-backup/repo_rekey`, `cargo:bookx-backup/evil_backup`, `mac:@backup`
- `backup.restore` (source: src/ui/backup.rs, crates/bookx-backup/src/repo)
    - Linux: `cargo:bookx-backup/repo`, `cargo:bookx-cli/backup_repo`, `ui:backup_restore_from_destination`, `ui:backup_restore_new_folder`, `ui:backup_restore_dialog`, `ui:backup_restore_missing_only`, `ui:health_backup_restore`
    - Windows: `cargo:bookx-backup/repo`, `cargo:bookx-cli/backup_repo`, `win:backup_restore`
    - macOS: `cargo:bookx-backup/repo`, `cargo:bookx-cli/backup_repo`, `mac:@backup`
- `backup.check-clean` (source: crates/bookx-backup/src/repo, crates/bookx-cli/src/backup.rs)
    - Linux: `cargo:bookx-backup/repo_lock`, `cargo:bookx-cli/backup_repo`, `ui:backup_check_and_clean`, `ui:backup_busy_place_and_take_over`, `ui:backup_old_lock_is_taken_over_by_itself`
    - Windows: `cargo:bookx-backup/repo_lock`, `cargo:bookx-cli/backup_repo`, `win:backup_restore`
    - macOS: `cargo:bookx-backup/repo_lock`, `cargo:bookx-cli/backup_repo`, `mac:@backup`
- `backup.webdav` (source: crates/bookx-backup/src/target.rs)
    - Linux: `cargo:bookx-backup/repo`, `ui:backup_webdav`, `ui:backup_webdav_wrong_password`
    - Windows: `cargo:bookx-backup/repo`, `win:webdav_backup`
    - macOS: `cargo:bookx-backup/repo`, `mac:@backup`
- `backup.places-detection` (source: crates/bookx-backup/src/places.rs)
    - Linux: `cargo:bookx-backup/places`
    - Windows: n/a, Detection reads /proc/mounts and GVfs mounts, a Linux desktop feature: other places are chosen by path
    - macOS: n/a, Detection reads /proc/mounts and GVfs mounts, a Linux desktop feature: other places are chosen by path
- `backup.catalogue-snapshots` (source: crates/bookx-cli/src/libtools.rs)
    - Linux: `cargo:bookx-cli/library_health`, `cargo:bookx-cli/cli`, `ui:health_auto_snapshots`, `ui:health_backup_restore`
    - Windows: `cargo:bookx-cli/library_health`, `cargo:bookx-cli/cli`, `win:backup_restore`
    - macOS: `cargo:bookx-cli/library_health`, `cargo:bookx-cli/cli`, `mac:@backup`

</details>

### News and web

| Feature | Linux | Windows | macOS |
|---|---|---|---|
| `news.subscriptions`: News subscriptions: recipes, schedule, prune, failures, OPML import, recipe editor, sites with a login | auto | auto | auto |
| `news.add-from-web`: Add from the Web: a page or article as an EPUB (readability), read later | auto | auto | auto |
| `news.wallabag`: Import from Wallabag | auto | auto | auto |

<details><summary>Tests and sources of this area</summary>

- `news.subscriptions` (source: src/news.rs, src/news_recipe_form.rs, src/ui/news.rs, crates/bookx-sources/src/recipe.rs)
    - Linux: `cargo:bookx-sources/news_recipe`, `cargo:bookx/news`, `cargo:bookx/news_sites`, `cargo:bookx/news_recipe_form`, `ui:news_basic`, `ui:news_scheduler`, `ui:news_prune`, `ui:news_failure`, `ui:news_opml`, `ui:news_recipes_editor`, `ui:news_sites_accounts`, `ui:news_recipes_win11_fit`, `session:news_dialog`
    - Windows: `cargo:bookx-sources/news_recipe`, `cargo:bookx/news`, `cargo:bookx/news_sites`, `cargo:bookx/news_recipe_form`
    - macOS: `cargo:bookx-sources/news_recipe`, `cargo:bookx/news`, `cargo:bookx/news_sites`, `cargo:bookx/news_recipe_form`
- `news.add-from-web` (source: src/web_import.rs, crates/bookx-sources/src/readability.rs)
    - Linux: `cargo:bookx-sources/read_later`, `cargo:bookx/web_import`, `ui:add_from_web`
    - Windows: `cargo:bookx-sources/read_later`, `cargo:bookx/web_import`
    - macOS: `cargo:bookx-sources/read_later`, `cargo:bookx/web_import`
- `news.wallabag` (source: src/ui/wallabag.rs, crates/bookx-sources/src/wallabag.rs)
    - Linux: `cargo:bookx-sources/wallabag_live`, `ui:wallabag_import`
    - Windows: `cargo:bookx-sources/wallabag_live`
    - macOS: `cargo:bookx-sources/wallabag_live`

</details>

### Plugins and patches

| Feature | Linux | Windows | macOS |
|---|---|---|---|
| `plugins.wasm`: WebAssembly plugins: metadata sources, readers, writers, transforms, device drivers; enable and trust; sandbox limits | auto | auto | auto |
| `plugins.patches`: Patches: TOML regex/CSS rules applied when books are imported, converted or opened; dry run, apply earlier or later | auto | auto | auto |
| `plugins.cli`: Run a plugin action over the library from the command line (`bookx-cli plugin run`) | auto | auto | auto |

<details><summary>Tests and sources of this area</summary>

- `plugins.wasm` (source: crates/bookx-plugin, src/plugins.rs)
    - Linux: `cargo:bookx-plugin/sandbox`, `cargo:bookx-plugin/manager`, `cargo:bookx-plugin/adapters`, `cargo:bookx-plugin/abi_compat`, `cargo:bookx-plugin/evil_plugin`, `cargo:bookx-plugin/leaks`, `cargo:bookx-plugin/concurrency`, `cargo:bookx/plugins`, `ui:plugin_source`, `ui:plugin_writer`, `ui:plugin_transform`, `ui:plugin_device`
    - Windows: `cargo:bookx-plugin/sandbox`, `cargo:bookx-plugin/manager`, `cargo:bookx-plugin/adapters`, `cargo:bookx-plugin/abi_compat`, `cargo:bookx-plugin/evil_plugin`, `cargo:bookx-plugin/leaks`, `cargo:bookx-plugin/concurrency`, `cargo:bookx/plugins`
    - macOS: `cargo:bookx-plugin/sandbox`, `cargo:bookx-plugin/manager`, `cargo:bookx-plugin/adapters`, `cargo:bookx-plugin/abi_compat`, `cargo:bookx-plugin/evil_plugin`, `cargo:bookx-plugin/leaks`, `cargo:bookx-plugin/concurrency`, `cargo:bookx/plugins`
- `plugins.patches` (source: crates/bookx-plugin/src/patch.rs)
    - Linux: `cargo:bookx-plugin/example_plugin`, `ui:patches_manage`, `ui:patches_convert`, `ui:patches_import`, `ui:patches_open`
    - Windows: `cargo:bookx-plugin/example_plugin`
    - macOS: `cargo:bookx-plugin/example_plugin`
- `plugins.cli` (source: crates/bookx-cli/src/extras.rs)
    - Linux: `cargo:bookx-cli/extras`, `cargo:bookx-plugin/batch`
    - Windows: `cargo:bookx-cli/extras`, `cargo:bookx-plugin/batch`
    - macOS: `cargo:bookx-cli/extras`, `cargo:bookx-plugin/batch`

</details>

### AI assistants (MCP)

| Feature | Linux | Windows | macOS |
|---|---|---|---|
| `mcp.server`: MCP server for AI assistants: stdio and HTTP with bearer token; tools, resources, prompts; read-only by default, writes behind --allow-write with undo | auto | auto | auto |
| `mcp.settings`: MCP page in Preferences: switch, port, token, may change the library, ready-made settings for Claude, Cursor, opencode | auto | **UNTESTED** | **UNTESTED** |

<details><summary>Tests and sources of this area</summary>

- `mcp.server` (source: crates/bookx-mcp, crates/bookx-cli/src/mcp.rs)
    - Linux: `cargo:bookx-mcp/protocol`, `cargo:bookx-mcp/http`, `cargo:bookx-mcp/subscribe`, `cargo:bookx-cli/mcp`
    - Windows: `cargo:bookx-mcp/protocol`, `cargo:bookx-mcp/http`, `cargo:bookx-mcp/subscribe`, `cargo:bookx-cli/mcp`
    - macOS: `cargo:bookx-mcp/protocol`, `cargo:bookx-mcp/http`, `cargo:bookx-mcp/subscribe`, `cargo:bookx-cli/mcp`
- `mcp.settings` (source: src/mcp_host.rs, src/ui/mcp_settings.rs)
    - Linux: `ui:mcp_settings_page`

</details>

### Command line (bookx-cli)

| Feature | Linux | Windows | macOS |
|---|---|---|---|
| `cli.formats`: bookx-cli formats: list input and output formats | auto | auto | auto |
| `cli.convert`: bookx-cli convert (options --preset --device --epub-version --smarten --unwrap-lines --auto-toc --split-large-html --title --author --series --tag --cover --jobs --report) | auto | auto | auto |
| `cli.meta`: bookx-cli meta show / meta set and inspect | auto | auto | auto |
| `cli.check-search`: bookx-cli check and search (Calibre-style query language) | auto | auto | auto |
| `cli.library`: bookx-cli library: add, list, info, remove, export, dump, columns, replace, backup, snapshots, restore, check, import-calibre, export-calibre, layout, trash, history, undo, tidy, inbox, formats, add-format, remove-format, merge-formats, authors, rename-author, cite, fixity, covers | auto | auto | auto |
| `cli.backup`: bookx-cli backup: plan, run, journal, list, restore, verify, gc | auto | auto | auto |
| `cli.serve`: bookx-cli serve (options --bind --port --user --read-only --kosync --allow-host --account --trusted-proxy --public-prefix --public-url --tls-cert --tls-key --abs --abs-linked --abs-max-streams ...) | auto | auto | auto |
| `cli.highlights`: bookx-cli highlights repair | auto | auto | auto |
| `cli.audiobooks`: bookx-cli audiobooks list / progress and abs tokens list / revoke | auto | auto | auto |
| `cli.catalog`: bookx-cli catalog (CSV/JSON of chosen columns), polish, fonts, saved-search, fetch-news | auto | auto | auto |
| `cli.edit`: bookx-cli edit: open a book in the editor at a file and text | auto | **UNTESTED** | **UNTESTED** |
| `cli.mcp`: bookx-cli mcp (stdio, --http) | auto | auto | auto |
| `cli.audio-check`: bookx-cli audio-check: play a tone through read aloud and the audiobook player | auto | auto | auto |
| `cli.device-check`: bookx-cli device-check: validate the folder layout of a mounted e-reader | auto | auto | auto |
| `cli.integrate`: bookx-cli integrate windows-reg / macos-plist: file types and Open With for the portable builds | n/a (Linux registers file types through the .desktop file and...) | auto | auto |
| `cli.deep-check`: Deep Check (KOReader as an engine): what it checks, engine download, status, uninstall | auto | n/a (Deep Check needs KOReader's Linux build and Unix process...) | auto |

<details><summary>Tests and sources of this area</summary>

- `cli.formats` (source: crates/bookx-cli)
    - Linux: `cargo:bookx-cli/cli`
    - Windows: `cargo:bookx-cli/cli`, `win:convert_cli`
    - macOS: `cargo:bookx-cli/cli`, `mac:@cli`
- `cli.convert` (source: crates/bookx-cli/src/lib.rs)
    - Linux: `cargo:bookx-cli/cli`, `cargo:bookx-cli/more`
    - Windows: `cargo:bookx-cli/cli`, `cargo:bookx-cli/more`, `win:convert_cli`
    - macOS: `cargo:bookx-cli/cli`, `cargo:bookx-cli/more`, `mac:@convert`
- `cli.meta` (source: crates/bookx-cli/src/lib.rs)
    - Linux: `cargo:bookx-cli/cli`
    - Windows: `cargo:bookx-cli/cli`, `win:metadata_offline`
    - macOS: `cargo:bookx-cli/cli`, `mac:@cli`
- `cli.check-search` (source: crates/bookx-cli/src/lib.rs)
    - Linux: `cargo:bookx-cli/cli`, `cargo:bookx-core/query`
    - Windows: `cargo:bookx-cli/cli`, `cargo:bookx-core/query`
    - macOS: `cargo:bookx-cli/cli`, `cargo:bookx-core/query`, `mac:@cli`
- `cli.library` (source: crates/bookx-cli/src/libtools.rs, add.rs, columns.rs, replace.rs)
    - Linux: `cargo:bookx-cli/cli`, `cargo:bookx-cli/more`, `cargo:bookx-cli/library_health`, `cargo:bookx-cli/library_add_audio`, `cargo:bookx-cli/catalogue`
    - Windows: `cargo:bookx-cli/cli`, `cargo:bookx-cli/more`, `cargo:bookx-cli/library_health`, `cargo:bookx-cli/library_add_audio`, `cargo:bookx-cli/catalogue`, `win:import_formats`, `win:backup_restore`
    - macOS: `cargo:bookx-cli/cli`, `cargo:bookx-cli/more`, `cargo:bookx-cli/library_health`, `cargo:bookx-cli/library_add_audio`, `cargo:bookx-cli/catalogue`, `mac:@cli`, `mac:@calibre`
- `cli.backup` (source: crates/bookx-cli/src/backup.rs)
    - Linux: `cargo:bookx-cli/backup_repo`, `cargo:bookx-cli/backup`
    - Windows: `cargo:bookx-cli/backup_repo`, `cargo:bookx-cli/backup`, `win:backup_restore`, `win:webdav_backup`
    - macOS: `cargo:bookx-cli/backup_repo`, `cargo:bookx-cli/backup`, `mac:@backup`
- `cli.serve` (source: crates/bookx-cli/src/main.rs)
    - Linux: `cargo:bookx-cli/cli`, `cargo:bookx-serve/server_integration`
    - Windows: `cargo:bookx-cli/cli`, `cargo:bookx-serve/server_integration`, `win:serve_content`
    - macOS: `cargo:bookx-cli/cli`, `cargo:bookx-serve/server_integration`, `mac:@serve`
- `cli.highlights` (source: crates/bookx-cli/src/highlights.rs)
    - Linux: `cargo:bookx-cli/highlights`
    - Windows: `cargo:bookx-cli/highlights`
    - macOS: `cargo:bookx-cli/highlights`
- `cli.audiobooks` (source: crates/bookx-cli/src/audiobooks.rs, abs_cmd.rs)
    - Linux: `cargo:bookx-cli/audiobooks`, `cargo:bookx-cli/abs_cli`
    - Windows: `cargo:bookx-cli/audiobooks`, `cargo:bookx-cli/abs_cli`
    - macOS: `cargo:bookx-cli/audiobooks`, `cargo:bookx-cli/abs_cli`
- `cli.catalog` (source: crates/bookx-cli/src/extras.rs)
    - Linux: `cargo:bookx-cli/extras`, `cargo:bookx-cli/catalogue`
    - Windows: `cargo:bookx-cli/extras`, `cargo:bookx-cli/catalogue`
    - macOS: `cargo:bookx-cli/extras`, `cargo:bookx-cli/catalogue`
- `cli.edit` (source: crates/bookx-cli/src/lib.rs)
    - Linux: `ui:editor_x_edit_cli`
- `cli.mcp` (source: crates/bookx-cli/src/mcp.rs)
    - Linux: `cargo:bookx-cli/mcp`
    - Windows: `cargo:bookx-cli/mcp`
    - macOS: `cargo:bookx-cli/mcp`
- `cli.audio-check` (source: crates/bookx-cli/src/audio_check.rs)
    - Linux: `cargo:bookx-cli/audio_check`
    - Windows: `cargo:bookx-cli/audio_check`, `win:audio_check`, `smoke:audio`
    - macOS: `cargo:bookx-cli/audio_check`, `mac:@audio-check`, `smoke:audio`
- `cli.device-check` (source: crates/bookx-cli/src/device_check.rs)
    - Linux: `cargo:bookx-cli/device_check`
    - Windows: `cargo:bookx-cli/device_check`
    - macOS: `cargo:bookx-cli/device_check`
- `cli.integrate` (source: crates/bookx-cli/src/integrate.rs)
    - Linux: n/a, Linux registers file types through the .desktop file and MIME package
    - Windows: `cargo:bookx-cli/integrate`, `win:file_types`, `smoke:filetypes`
    - macOS: `cargo:bookx-cli/integrate`, `mac:@bundle`, `smoke:filetypes`
- `cli.deep-check` (source: crates/bookx-cli/src/deep.rs, crates/bookx-probe)
    - Linux: `cargo:bookx-cli/deep_check`, `cargo:bookx-probe`, `ui:editor_check`
    - Windows: n/a, Deep Check needs KOReader's Linux build and Unix process isolation; the app says it is unavailable
    - macOS: `cargo:bookx-cli/deep_check`

</details>

### Preferences, shortcuts, palette, language

| Feature | Linux | Windows | macOS |
|---|---|---|---|
| `prefs.window`: Preferences window: 12 pages, live apply, page switching keys, no Save button | auto | **UNTESTED** | semi |
| `prefs.search`: Search in Preferences: find a page or a choice of a drop-down | auto | **UNTESTED** | **UNTESTED** |
| `prefs.shortcuts`: Keyboard shortcuts: tables for library, reader, audiobook player, editor; rebind, reset, export and import; shortcuts window | auto | unit | semi |
| `prefs.palette`: Command palette: search every action of the library, reader and editor with its keys | auto | unit | unit |
| `prefs.language`: Interface language: translations (de, es, fr, hi, ...), plurals, language picker, applied after restart | auto | unit | unit |
| `prefs.settings-backup`: Settings Backup: export and import preferences as JSON (never passwords) with a preview of the changes | auto | unit | unit |
| `prefs.profile-folders`: Where settings and data are stored per OS (XDG on Linux, Application Support on macOS, AppData on Windows) | unit | auto | unit |
| `prefs.theme-scheme`: Colour scheme: follow system, light, dark (libadwaita) and the system's high contrast | auto | semi | semi |

<details><summary>Tests and sources of this area</summary>

- `prefs.window` (source: src/ui/preferences.rs)
    - Linux: `ui:prefs_sidebar`, `ui:sync_prefs_ia`, `session:editor_prefs_page`, `session:secrets_prompt_from_preferences`
    - macOS: by hand: Cmd+, opens Preferences (docs/port-macos-real.md §6)
- `prefs.search` (source: src/ui/preferences.rs)
    - Linux: `ui:prefs_search`, `session:a11y_prefs_search`
- `prefs.shortcuts` (source: src/shortcuts.rs, src/ui/shortcuts_dialog.rs)
    - Linux: `cargo:bookx/shortcuts`, `cargo:bookx/editor_keymap`, `ui:shortcuts_rebind`, `ui:shortcuts_files`, `ui:shortcuts_loaded`, `ui:lib10_standard_keys`, `ui:editor_keys_registry`, `session:shortcuts_real_keys`, `session:editor_rebind_real_keys`, `session:library_standard_keys`
    - Windows: `cargo:bookx/shortcuts`, `cargo:bookx/editor_keymap`
    - macOS: `cargo:bookx/shortcuts`, `cargo:bookx/editor_keymap`, by hand: Cmd replaces Ctrl: Cmd+Q, Cmd+, Cmd+F, Cmd+O, Cmd+M (docs/port-macos-real.md §6)
- `prefs.palette` (source: src/palette.rs, src/ui/palette.rs)
    - Linux: `cargo:bookx/palette`, `ui:palette_library`, `ui:palette_reader`, `ui:vocab_palette_and_prefs`, `ui:editor_palette`, `ui:report_menu_palette`, `session:a11y_palette_keys`, `session:editor_palette_keys`
    - Windows: `cargo:bookx/palette`
    - macOS: `cargo:bookx/palette`
- `prefs.language` (source: src/i18n.rs, src/ui/language_settings.rs, po/)
    - Linux: `cargo:bookx/i18n`, `ui:i18n_french_hindi`, `ui:i18n_plurals_de_es`, `ui:library_subtitle_translated`, `ui:language`
    - Windows: `cargo:bookx/i18n`
    - macOS: `cargo:bookx/i18n`
- `prefs.settings-backup` (source: src/settings_io.rs, src/ui/settings_io.rs)
    - Linux: `cargo:bookx/settings_io`, `session:settings_backup_dialogs`
    - Windows: `cargo:bookx/settings_io`
    - macOS: `cargo:bookx/settings_io`
- `prefs.profile-folders` (source: src/config.rs, src/os_paths.rs)
    - Linux: `cargo:bookx/os_paths`, `cargo:bookx/config`
    - Windows: `cargo:bookx/os_paths`, `cargo:bookx/config`, `win:user_profile`, `win:unicode_long_paths`
    - macOS: `cargo:bookx/os_paths`, `cargo:bookx/config`
- `prefs.theme-scheme` (source: src/ui/preferences.rs, src/style.css)
    - Linux: `session:library_look_light`, `session:library_look_dark`, `session:a11y_high_contrast`
    - Windows: `win:display_theme`
    - macOS: by hand: the open window follows the system dark/light switch live (docs/port-macos-real.md §6)

</details>

### Accessibility, e-ink and touch

| Feature | Linux | Windows | macOS |
|---|---|---|---|
| `access.screen-reader`: Screen reader support: accessible names, roles, announcements (Orca on Linux, Narrator/NVDA, VoiceOver) | auto | manual | manual |
| `access.keyboard-only`: Reading and selecting with the keyboard only; focus order; Esc order; dialogs close with Esc | auto | **UNTESTED** | **UNTESTED** |
| `access.scale-motion`: Contrast, motion and size: text scale, reduced motion, windows at 900 px and 1.5x scale | auto | semi | semi |
| `access.eink`: E-ink mode and touch: black on white, no animation, bars stay, wide tap zones, touch gestures, large controls, comics on e-ink | auto | manual | manual |
| `access.night-schedule`: Night schedule: switch to a dark theme by time of day | auto | **UNTESTED** | **UNTESTED** |
| `access.dyslexia-fonts`: Reading aids: OpenDyslexic option, word and letter spacing, bold, contrast tweaks | auto | unit | unit |

<details><summary>Tests and sources of this area</summary>

- `access.screen-reader` (source: src/a11y.rs)
    - Linux: `cargo:bookx/a11y`, `ui:a11y_audit_library`, `ui:a11y_audit_windows`, `ui:a11y_audit_editor_problems`, `ui:a11y_audit_reader`, `ui:page_text_for_readers`, `ui:pdf_a11y_audit`, `ui:comic_a11y`, `ui:vocab_a11y`, `ui:editor_pv_a11y`, `session:a11y_names`, `session:a11y_page_text`, `session:a11y_orca`
    - Windows: `cargo:bookx/a11y`, by hand: Narrator and NVDA read the library and the reader (scenario screen_reader)
    - macOS: `cargo:bookx/a11y`, by hand: VoiceOver on the library and the reader (docs/port-macos-real.md §7)
- `access.keyboard-only` (source: src/ui/reader.rs)
    - Linux: `ui:keyboard_selection`, `ui:reader_esc_order`, `ui:win8_ctrl_w`, `session:a11y_keyboard_only`, `session:dialog_close_keys`
- `access.scale-motion` (source: src/style.css)
    - Linux: `ui:win11_scale_library`, `ui:win11_scale_reader`, `ui:win11_scale_editor`, `ui:win9_scale_dialogs`, `ui:audio_mini_scale_900x600`
    - Windows: `win:display_theme`
    - macOS: by hand: Retina scale 2 reported and drawn (docs/port-macos-real.md §2)
- `access.eink` (source: src/eink.rs, src/gestures.rs)
    - Linux: `cargo:bookx/eink`, `cargo:bookx/gestures`, `ui:eink_mode`, `ui:touch_gestures`, `ui:tap_zones`, `ui:cards_layout_eink`, `ui:comic_eink`
    - Windows: `cargo:bookx/eink`, `cargo:bookx/gestures`, by hand: touch screen and pen (scenario touch_print_hardware)
    - macOS: `cargo:bookx/eink`, `cargo:bookx/gestures`, by hand: trackpad pinch and swipe cannot be sent over VNC (docs/port-macos-real.md §6)
- `access.night-schedule` (source: src/ui/reader.rs)
    - Linux: `ui:night_schedule`
- `access.dyslexia-fonts` (source: crates/bookx-text/src/aids.rs, src/aids_prefs.rs)
    - Linux: `cargo:bookx/aids_prefs`, `cargo:bookx-text/typography`, `ui:text_appearance_tweaks`, `ui:style_tweaks`
    - Windows: `cargo:bookx/aids_prefs`, `cargo:bookx-text/typography`
    - macOS: `cargo:bookx/aids_prefs`, `cargo:bookx-text/typography`

</details>

### System: install, diagnostics, privacy, secrets, integration

| Feature | Linux | Windows | macOS |
|---|---|---|---|
| `platform.install-linux`: Install: Flatpak, deb, rpm, tarball; verify (cosign, SHA256SUMS); sandbox permissions; update; uninstall; build from source | semi | n/a (Flatpak, deb and rpm are Linux packages; the Windows...) | n/a (Flatpak, deb and rpm are Linux packages; the macOS build...) |
| `platform.install-bundle`: The Windows zip and the macOS app bundle: self-contained, no Homebrew, signature, no link outside the bundle | n/a (Linux has packages instead of a bundle) | semi | auto |
| `platform.file-types`: Open With and double click: .desktop MIME types on Linux, per-user registry keys on Windows, Info.plist document types on macOS; bookx:// links | auto | auto | auto |
| `platform.single-instance`: A second launch forwards the files to the running instance | auto | semi | auto |
| `platform.diagnostics`: Copy Diagnostics: system, file system and free space of the library disk, no personal data (home, user, paths hidden on every OS) | auto | auto | auto |
| `platform.report-problem`: Report a problem dialog: summary, opt-in details, privacy, crash on start report, old version notice | auto | auto | auto |
| `platform.debug-log`: Debug log and stall watcher (what the app was doing when it was slow) | unit | semi | unit |
| `platform.safe-mode`: Safe mode: start without plugins, patches, network and servers | auto | unit | unit |
| `platform.privacy-offline`: Offline mode and the list of everything Bookx can connect to; BOOKX_OFFLINE | auto | auto | auto |
| `platform.secrets`: Passwords in the system store (Secret Service, Credential Manager, Keychain) or a master-password vault; migration of old plaintext | auto | manual | semi |
| `platform.update`: Update behaviour: no self-update, no phone-home; new versions come from GitHub Releases or the package manager | unit | unit | unit |
| `platform.integrity-problems`: A book that did not import, library check reports missing files, something looks wrong after a metadata or layout change (troubleshooting flows) | auto | unit | unit |
| `platform.window`: Window behaviour: native window buttons, full screen, minimise, header bars, dialogs fit small windows | auto | semi | auto |
| `platform.gpu-rendering`: GPU rendering and page-turn smoothness (GL/Vulkan/ngl renderers, fractional scaling) | auto | manual | manual |
| `platform.ime`: Input methods (IME) in the search box, notes and the editor | auto | manual | semi |
| `platform.file-dialogs`: Native file dialogs, paste and drag and drop of books from the file manager | auto | manual | semi |
| `devtools.dev-hooks`: Developer hooks (BOOKX_DEV_SCRIPT, reader:*, library:*, editor:*): the test infrastructure itself | auto | auto | auto |
| `platform.perf-budgets`: Performance budgets of the hot paths (release builds) | auto | semi | semi |

<details><summary>Tests and sources of this area</summary>

- `platform.install-linux` (source: packaging/, build-aux/flatpak.sh, build-aux/distro-matrix.sh)
    - Linux: by hand: install and start of the .deb, .rpm and tarball in build-aux/distro-matrix.sh; the Flatpak GUI by hand (docs/remaining.md REL-4)
    - Windows: n/a, Flatpak, deb and rpm are Linux packages; the Windows build is a zip (docs/port-windows-macos.md)
    - macOS: n/a, Flatpak, deb and rpm are Linux packages; the macOS build is an app bundle (docs/port-windows-macos.md)
- `platform.install-bundle` (source: build-aux/windows-bundle.sh, build-aux/macos-bundle.sh)
    - Linux: n/a, Linux has packages instead of a bundle
    - Windows: `win:installer_defender`, `win:start_quit`, by hand: SmartScreen, Defender, install under Program Files (scenario installer_defender)
    - macOS: `mac:@bundle`, by hand: quarantined copy and Open Anyway in the VM (docs/port-macos-real.md §5); notarization is not done
- `platform.file-types` (source: data/com.adhadse.Bookx.desktop, crates/bookx-cli/src/integrate.rs, src/launch.rs)
    - Linux: `cargo:bookx/desktop_integration`, `cargo:bookx-cli/integrate`, `cargo:bookx/launch`, `ui:launch_forward_doc`, `ui:launch_forward_open_with`, `ui:uri_links`
    - Windows: `cargo:bookx/desktop_integration`, `cargo:bookx-cli/integrate`, `cargo:bookx/launch`, `win:file_types`, `win:open_while_running`, `smoke:filetypes`
    - macOS: `cargo:bookx/desktop_integration`, `cargo:bookx-cli/integrate`, `cargo:bookx/launch`, `mac:@open`, `mac:@bundle`, `smoke:filetypes`
- `platform.single-instance` (source: src/launch.rs)
    - Linux: `ui:launch_forward_doc`, `ui:launch_forward_open_with`
    - Windows: `win:open_while_running`
    - macOS: `mac:@open`
- `platform.diagnostics` (source: src/diagnostics.rs, src/diag_*.rs)
    - Linux: `cargo:bookx/diagnostics`, `cargo:bookx/diag_pii`, `cargo:bookx/diag_system`, `cargo:bookx/diag_facts`, `ui:diagnostics`
    - Windows: `cargo:bookx/diagnostics`, `cargo:bookx/diag_pii`, `cargo:bookx/diag_system`, `cargo:bookx/diag_facts`, `win:diagnostics`, `win:user_profile`
    - macOS: `cargo:bookx/diagnostics`, `cargo:bookx/diag_pii`, `cargo:bookx/diag_system`, `cargo:bookx/diag_facts`, `mac:report`
- `platform.report-problem` (source: src/report.rs, src/ui/report_dialog.rs)
    - Linux: `cargo:bookx/report`, `cargo:bookx/triage`, `ui:report_menu_palette`, `ui:report_privacy`, `ui:report_toggles`, `ui:report_crash_start`, `ui:report_privacy_crash_hook`, `ui:report_old_beta_version`, `ui:report_old_seen_setting`, `ui:report_stable_no_notice`, `ui:report_dialog_fit_win11`, `ui:report_summary_entry_and_optins`, `ui:report_privacy_titles_optin`, `session:report_problem_dialog`
    - Windows: `cargo:bookx/report`, `cargo:bookx/triage`, `win:diagnostics`
    - macOS: `cargo:bookx/report`, `cargo:bookx/triage`, `mac:report`
- `platform.debug-log` (source: src/debug_log.rs, src/applog.rs, src/diag_stall.rs, src/ui/stall_watch.rs)
    - Linux: `cargo:bookx/debug_log`, `cargo:bookx/diag_stall`, `cargo:bookx/applog`
    - Windows: `cargo:bookx/debug_log`, `cargo:bookx/diag_stall`, `cargo:bookx/applog`, `win:startup_time`
    - macOS: `cargo:bookx/debug_log`, `cargo:bookx/diag_stall`, `cargo:bookx/applog`
- `platform.safe-mode` (source: src/safe_mode.rs)
    - Linux: `cargo:bookx/safe_mode`, `ui:editor_plugin_safe_mode`, `session:safe_mode_start`
    - Windows: `cargo:bookx/safe_mode`
    - macOS: `cargo:bookx/safe_mode`
- `platform.privacy-offline` (source: src/privacy.rs, src/ui/privacy_settings.rs)
    - Linux: `cargo:bookx/privacy`, `cargo:bookx-sources/offline`, `ui:pain_offline`, `ui:dict_offline`, `ui:tts_prep_offline`
    - Windows: `cargo:bookx/privacy`, `cargo:bookx-sources/offline`, `win:metadata_offline`
    - macOS: `cargo:bookx/privacy`, `cargo:bookx-sources/offline`, `mac:convert_meta`
- `platform.secrets` (source: crates/bookx-secrets, src/secrets.rs, src/ui/secrets_unlock.rs)
    - Linux: `cargo:bookx-secrets/evil_vault`, `cargo:bookx/secrets`, `ui:secrets_*`, `ui:secrets_in_keyring`, `ui:secrets_no_keyring`, `ui:secrets_migrate`, `session:secrets_create_dialog`, `session:secrets_unlock_dialog`
    - Windows: `cargo:bookx-secrets/evil_vault`, `cargo:bookx/secrets`, by hand: Credential Manager (docs/port-windows-macos.md §3 says not exercised)
    - macOS: `cargo:bookx-secrets/evil_vault`, `cargo:bookx/secrets`, by hand: login keychain store and read back after a restart in the Tart VM (docs/port-macos-real.md §6)
- `platform.update` (source: src/version.rs, docs/release-plan.md)
    - Linux: `cargo:bookx/release_consistency`, `cargo:bookx/version`
    - Windows: `cargo:bookx/release_consistency`, `cargo:bookx/version`
    - macOS: `cargo:bookx/release_consistency`, `cargo:bookx/version`
- `platform.integrity-problems` (source: src/library_health.rs)
    - Linux: `cargo:bookx-cli/library_health`, `ui:health_check`, `ui:health_undo_empty`
    - Windows: `cargo:bookx-cli/library_health`
    - macOS: `cargo:bookx-cli/library_health`
- `platform.window` (source: src/ui/library.rs, src/shortcuts.rs)
    - Linux: `ui:win11_scale_library`, `ui:reader_narrow_600x600`
    - Windows: by hand: display_theme screenshot
    - macOS: `mac:start`, by hand: green button = full screen, yellow = minimise (docs/port-macos-real.md §6)
- `platform.gpu-rendering` (source: src/main.rs)
    - Linux: `session:editor_completion_vulkan`
    - Windows: `win:gpu_rendering`
    - macOS: by hand: GL renderer on a real GPU, 120 Hz (docs/port-macos-real.md §8)
- `platform.ime` (source: src/ui/library.rs)
    - Linux: `ui:editor_code_im_commit`
    - Windows: `win:ime_input`
    - macOS: by hand: Pinyin typed into the library search in the VM (docs/port-macos-real.md §6)
- `platform.file-dialogs` (source: src/ui/library.rs)
    - Linux: `ui:lib9_paste_drop`, `ui:lib9_import_dialog`
    - Windows: `win:touch_print_hardware`
    - macOS: by hand: native Add Books panel and Finder drag in the VM (docs/port-macos-real.md §6)
- `devtools.dev-hooks` (source: src/devtools.rs, _developer/docs.md)
    - Linux: `cargo:bookx/devtools`, `ui:import`
    - Windows: `cargo:bookx/devtools`, `win:reader_open_turn`
    - macOS: `cargo:bookx/devtools`, `mac:start`
- `platform.perf-budgets` (source: crates/*/tests/perf_budgets.rs)
    - Linux: `cargo:bookx-store/perf_budgets`, `cargo:bookx-text/perf_budgets`
    - Windows: by hand: startup_time and memory_footprint measure the app (scenario files)
    - macOS: by hand: start-up and memory measured by hand on the M4 (docs/port-macos-real.md §2)

</details>

## UNTESTED, by platform, in priority order

Priority is the order of the areas above (library and reading first). Run the item's platform with the scenario runner of that platform: Windows `build-aux/ports-scenarios/run.py` ([how](port-windows-vm.md)), macOS `build-aux/ports-scenarios-macos/run.sh` ([how](port-macos-real.md)), Linux `build-aux/ui-tests.sh`.

### Linux: 0 untested

None.

### Windows: 15 untested

1. `library.selection`: Selecting books: click, range, select mode, bulk actions header
2. `library.book-menu`: The book menu: open, edit, convert, send, remove, copy citation and more per book
3. `library.main-menu`: The main menu of the library window (preferences, health, shortcuts, about, report)
4. `library.marks`: Marking books (marks column and mark filter)
5. `library.audiobooks-view`: Audiobooks in the library: badges, filters, rows, empty state
6. `library.scale`: Large libraries (20k and 100k books) stay responsive
7. `reader.menu`: The reader menu and the Appearance popover (font, size, spacing, theme, layout)
8. `reader.fixed-rtl`: Fixed-layout books and right-to-left text
9. `editor.window`: Editor window: panels, sidebar names, small windows (900 px), banner, dialogs density
10. `mcp.settings`: MCP page in Preferences: switch, port, token, may change the library, ready-made settings for Claude, Cursor, opencode
11. `cli.edit`: bookx-cli edit: open a book in the editor at a file and text
12. `prefs.window`: Preferences window: 12 pages, live apply, page switching keys, no Save button
13. `prefs.search`: Search in Preferences: find a page or a choice of a drop-down
14. `access.keyboard-only`: Reading and selecting with the keyboard only; focus order; Esc order; dialogs close with Esc
15. `access.night-schedule`: Night schedule: switch to a dark theme by time of day

### macOS: 15 untested

1. `library.selection`: Selecting books: click, range, select mode, bulk actions header
2. `library.book-menu`: The book menu: open, edit, convert, send, remove, copy citation and more per book
3. `library.main-menu`: The main menu of the library window (preferences, health, shortcuts, about, report)
4. `library.marks`: Marking books (marks column and mark filter)
5. `library.audiobooks-view`: Audiobooks in the library: badges, filters, rows, empty state
6. `library.scale`: Large libraries (20k and 100k books) stay responsive
7. `reader.menu`: The reader menu and the Appearance popover (font, size, spacing, theme, layout)
8. `reader.big-books`: Very large books open fast (first page quickly, the rest in the background)
9. `reader.fixed-rtl`: Fixed-layout books and right-to-left text
10. `editor.window`: Editor window: panels, sidebar names, small windows (900 px), banner, dialogs density
11. `mcp.settings`: MCP page in Preferences: switch, port, token, may change the library, ready-made settings for Claude, Cursor, opencode
12. `cli.edit`: bookx-cli edit: open a book in the editor at a file and text
13. `prefs.search`: Search in Preferences: find a page or a choice of a drop-down
14. `access.keyboard-only`: Reading and selecting with the keyboard only; focus order; Esc order; dialogs close with Esc
15. `access.night-schedule`: Night schedule: switch to a dark theme by time of day

## Unit-only: the logic has Rust tests, the widgets are not exercised on that platform

These are the next candidates for a Windows or macOS scenario, in priority order (a GUI feature that only a unit test covers). The Linux scenario in brackets is the one to port: its dev script (`build-aux/ui-tests*.sh`) usually runs unchanged in `build-aux/ports-scenarios/scenarios/*.toml` or a `.scn` file.

### Windows: 80 unit-only

1. `library.sidebar`: Sidebar destinations, filters and customising which entries show [Linux: sidebar_views, sidebar_filter_search, lib10_sidebar_customize]
2. `library.health`: Library Health: check, repair, trash, history and undo, tidy, provenance, snapshots [Linux: health_check, health_tabs, health_trash]
3. `library.fixity`: File integrity: checksums of the book files and a drift check against the catalogue [Linux: health_check]
4. `library.attention`: Needs attention: books with missing metadata, duplicates, weak covers, and the weak filter [Linux: health_attention, health_attention_none, health_attention_dups]
5. `library.favourites`: Favourites, star ratings and tags [Linux: favourites_rating_tags]
6. `library.custom-columns`: Custom columns: text, number, rating, date, yes/no, list columns, shown in table and editable [Linux: lib12_custom_columns]
7. `library.replace-fields`: Search and replace in book fields (many books at once, one undo step) [Linux: lib12_records_replace_marks]
8. `library.related`: Related books and notes in the details panel and quick view [Linux: lib12_quickview_notes]
9. `library.tag-tree`: Tags as a tree (hierarchical tags, sidebar tree) [Linux: lib12_tag_tree]
10. `library.series`: Series: series view, order, series number, next volume [Linux: meta_series, meta_series_number]
11. `library.works`: Editions and formats of one work: group editions, link, prefer, per-book formats [Linux: works_*, meta_works, cat_formats]
12. `library.authors`: Authors: people view, merged spellings and pen names, rename with aliases [Linux: cat_authors]
13. `library.drm`: Copy protection: books with DRM are marked and not opened, never removed [Linux: cat_drm]
14. `library.trackers`: Reading trackers (Hardcover, status shelves) and their preview [Linux: cat_trackers, win9_trackers_preview]
15. `library.saved-searches`: Saved searches and virtual libraries [Linux: saved_searches, lib9_saved_and_tips, win8_saved_undo]
16. `library.shelves`: Shelves, collections and tags (create, add, reorder, send a shelf to a device) [Linux: shelves, lib9_shelves, lib12_shelf_send]
17. `library.multi-library`: Several libraries: switcher, registry, open another folder [Linux: library_switcher]
18. `library.jobs`: Background jobs panel (progress, cancel, finished list) [Linux: jobs_panel, jobs_layout, lib9_jobs]
19. `library.citations`: Export citations (BibTeX, RIS, CSL style bibliography) from the library or the CLI [Linux: win8_citations_window, pain_citations, copy_with_citation]
20. `library.duplicates`: Duplicates: find and merge books that are the same [Linux: duplicates, health_attention_dups]
21. `library.remove-undo`: Removing books goes to the trash and every removal can be undone with a toast [Linux: toast_undo_roundtrip, lib10_catalogue_remove_undo, health_trash]
22. `library.notes-view`: Notes & Highlights window in the library (list, filter, edit, open the passage, export) [Linux: notes, notes_window, notes_edit_export]
23. `reader.book-map`: Book map: overview of the book with thumbnails and the reading position [Linux: book_map, win9_book_map, map_thumb_faithful]
24. `reader.footer`: The footer: pages left, time, percent, chapter, configurable items and presets [Linux: footer_config, footer_popover, footer_live]
25. `reader.selection`: Selecting text: mouse drag, handles, keyboard selection, selection popover (colours, note, copy, look up) [Linux: selection_handles, selection_handles_columns, selection_handles_vertical]
26. `reader.typography`: Typography settings: hyphenation, justification, ligatures, optimal line breaking, page numbering [Linux: hyphenation, optimal_breaks, style_tweaks]
27. `reader.speed-reading`: Speed reading (RSVP): words one at a time, speed, keys, not at the same time as read aloud [Linux: speed_reading, speed_reading_page, speed_reading_keys]
28. `reader.ruler`: Reading ruler: a bar that follows the line, with keyboard and touch [Linux: pain_ruler, ruler_touch]
29. `reader.profiles`: Per-book looks and reading profiles (a book remembers its theme, font and layout) [Linux: book_looks, profiles_migrate]
30. `reader.jump-history`: Back and forward through places jumped to, jump buttons [Linux: reader_jump_buttons, reader_goto]
31. `reader.errors`: A book that cannot be opened shows a clear page instead of crashing [Linux: reader_open_error, audio_unplayable]
32. `annotations.anchoring`: Highlights stay where their text is (anchored by text, repaired after the book changes) [Linux: hl_anchor, hl_repair, hl_colors]
33. `annotations.import`: Import highlights from KOReader, Kindle clippings, Kobo and other files [Linux: annotations_import, annotations_import_devices]
34. `annotations.export`: Export annotations: Markdown, HTML, JSON, CSV, Readwise, Anki, and as a file next to the book [Linux: annotations_export, notes_readwise_job, send_with_notes]
35. `annotations.side-notes`: Notes in the reader sidebar and a note per highlight [Linux: side_notes, notes_check_geometry]
36. `lookup.dictionaries`: Dictionaries (StarDict): automatic download, install, order, lookup popup, default on, offline behaviour [Linux: dictionary, dictionary_button, dictionary_missing]
37. `lookup.wikipedia-translate`: Wikipedia and translation lookups with pictures, order of web sites, history, offline messages [Linux: wiki_image, wiki_image_cached, wiki_image_offline]
38. `lookup.vocabulary`: Vocabulary: words saved from lookups, list with filters, glossary import/export, remove with undo, marks in text [Linux: vocabulary, vocab_*, win8_vocab_placeholders]
39. `lookup.own-terms`: My own words and definitions: user terms and phrases, scopes, shown in lookups [Linux: vocab_own_*]
40. `lookup.statistics`: Reading statistics: time, pages, streaks, per book and per day; empty state [Linux: reading_stats, win8_stats_empty]
41. `formats-read.pdf`: PDF reading: open, navigate, outline, select and highlight, search, crop and invert, password, scanned, reflow, bookmarks [Linux: pdf_*, pdf_menu_narrow]
42. `formats-read.vertical`: Vertical writing (Japanese, Chinese): layout, chapters, scrolling, read aloud, Aozora [Linux: vertical_*]
43. `audiobooks.mini-player`: Mini player bar that follows you through the app (dock, editor, close, replay) [Linux: audio_mini_*]
44. `readaloud.save-audio`: Save as audio: a chapter or the book as a WAV (and later) file [Linux: tts_save_audio]
45. `readaloud.narration`: Narrating a book into the EPUB (media overlays), play it back with highlighting; the editor adds and removes narration [Linux: editor_narration, reader_narration, editor_narration_background]
46. `readaloud.settings`: Read aloud settings: engine, voice, cache, limits (Preferences, Text to Speech) [Linux: tts_settings_page]
47. `editor.completion-snippets`: Completion and snippets: tag, attribute and class completion, snippet engine and files, Tab [Linux: editor_code_complete, editor_completion_debounce, editor_snippet_engine]
48. `editor.preferences`: Editor preferences: code font, tab width, colour scheme and own schemes, spell underlines, keys [Linux: editor_prefs_live, editor_prefs_persist, editor_keys_registry]
49. `editor.files`: Files and tabs: rename and bulk rename with link repair, new file and templates, merge by dragging, reorder, file list extras [Linux: editor_rename_refs, editor_x_files, editor_struct_merge_drag]
50. `editor.search`: Editor search and replace: find bar, modes (text, regex, function, fuzzy), scopes, saved searches, search in tags [Linux: editor_search_context, editor_search_bar, editor_search_markup_tag]
51. `editor.tags`: Tag actions and the markup menu: wrap, unwrap, rename tag, insert hyperlink, image, table [Linux: editor_tags, editor_x_links, editor_code_insert]
52. `editor.check`: Checking the book: the validator, the Problems panel, jump to next problem, compact list [Linux: editor_check, editor_problems, editor_problems_compact]
53. `editor.toc`: Table of contents: generate, edit, move, nest, drag and drop, mark as TOC [Linux: editor_toc, editor_struct_toc]
54. `editor.reports`: Reports: words, characters, classes, files, links, images, styles; open from a row [Linux: editor_reports]
55. `editor.special-chars`: Special characters: search by name, recent, insert [Linux: editor_chars, editor_chars_narrow]
56. `editor.preview`: Preview: live rendering with synchronised scrolling, click selects the source, reload, pick, colours [Linux: editor_pv_*, editor_scroll_sync, editor_scroll_sync_old]
57. `editor.split-merge`: Splitting a file at the cursor or at headings, merging with the next file [Linux: editor_split_merge, editor_split_cursor, editor_split_pick]
58. `editor.checkpoints-compare`: Checkpoints (create, restore, compare) and compare with another book, revert buttons [Linux: editor_checkpoints, editor_checkpoint_rows, editor_checkpoints_dialog]
59. `editor.live-css`: Live CSS: edit the style and see the page change at once [Linux: editor_live_css]
60. `editor.tools.fix-clean`: Tools, Fix & Clean: reformat markup, smarten punctuation, fix HTML, upgrade to EPUB 3, fix problems automatically [Linux: editor_tools, editor_x_text, editor_x_dialogs]
61. `editor.tools.styles`: Tools, Styles: transform styles and HTML rule builders, remove unused CSS, filter style information [Linux: editor_x_styles]
62. `editor.tools.structure-access`: Tools, Structure and Accessibility: semantics, accessibility metadata, check accessibility, jacket page, inline contents page, arrange files [Linux: editor_x_access, editor_struct_a11y, editor_struct_jacket]
63. `editor.tools.links`: Tools, Links: check external links, repair broken links, move files to a folder [Linux: editor_x_links, editor_links_progress]
64. `editor.tools.plugins`: Tools, Plugins: transforms and actions of plugins in the editor, trust sheet, safe mode [Linux: editor_plugin_trim, editor_plugin_off, editor_plugin_trust_sheet]
65. `editor.book-menu`: The Book menu: properties, metadata, convert, export, preferences, window features [Linux: editor_book_menu_enabled, editor_x_window, editor_header_menus]
66. `metadata.sources-priority`: Metadata sources: which source wins per field, author name order [Linux: sources_priority_ui]
67. `metadata.preflight`: Check before sending or converting: warns about missing title, author, cover, unreadable names for a device [Linux: meta_preflight, meta_preflight_gate, meta_preflight_device]
68. `prefs.shortcuts`: Keyboard shortcuts: tables for library, reader, audiobook player, editor; rebind, reset, export and import; shortcuts window [Linux: shortcuts_rebind, shortcuts_files, shortcuts_loaded]
69. `prefs.palette`: Command palette: search every action of the library, reader and editor with its keys [Linux: palette_library, palette_reader, vocab_palette_and_prefs]
70. `prefs.language`: Interface language: translations (de, es, fr, hi, ...), plurals, language picker, applied after restart [Linux: i18n_french_hindi, i18n_plurals_de_es, library_subtitle_translated]
71. `prefs.settings-backup`: Settings Backup: export and import preferences as JSON (never passwords) with a preview of the changes
72. `platform.safe-mode`: Safe mode: start without plugins, patches, network and servers [Linux: editor_plugin_safe_mode]
73. `platform.update`: Update behaviour: no self-update, no phone-home; new versions come from GitHub Releases or the package manager
74. `platform.integrity-problems`: A book that did not import, library check reports missing files, something looks wrong after a metadata or layout change (troubleshooting flows) [Linux: health_check, health_undo_empty]
75. `library.add-isbn`: Add a book by ISBN and an empty record; add another format to a book [Linux: lib9_import_dialog, cat_import_format]
76. `reader.page-numbers`: Printed page labels from the EPUB page list in the footer and in Go to [Linux: reader_goto, footer_config]
77. `reader.theme-editor`: Your own reader themes: editor, import and export [Linux: reader_themes]
78. `access.dyslexia-fonts`: Reading aids: OpenDyslexic option, word and letter spacing, bold, contrast tweaks [Linux: text_appearance_tweaks, style_tweaks]
79. `reader.style-tweaks`: Style tweaks: your own CSS on top of the book, per book or for all books [Linux: style_tweaks, book_styles, book_looks]
80. `formats-read.comic-settings`: Comic settings page: reading direction, fit, smart zoom defaults, e-ink, per-book memory [Linux: comic_prefs, comic_look, comic_memory]

### macOS: 79 unit-only

1. `library.sidebar`: Sidebar destinations, filters and customising which entries show [Linux: sidebar_views, sidebar_filter_search, lib10_sidebar_customize]
2. `library.views`: Grid, details, table and cards views, grouping, sorting, columns, continue-reading banner [Linux: lib9_table_sort, lib9_table_columns_900x600, lib9_cards]
3. `library.fixity`: File integrity: checksums of the book files and a drift check against the catalogue [Linux: health_check]
4. `library.attention`: Needs attention: books with missing metadata, duplicates, weak covers, and the weak filter [Linux: health_attention, health_attention_none, health_attention_dups]
5. `library.favourites`: Favourites, star ratings and tags [Linux: favourites_rating_tags]
6. `library.custom-columns`: Custom columns: text, number, rating, date, yes/no, list columns, shown in table and editable [Linux: lib12_custom_columns]
7. `library.replace-fields`: Search and replace in book fields (many books at once, one undo step) [Linux: lib12_records_replace_marks]
8. `library.related`: Related books and notes in the details panel and quick view [Linux: lib12_quickview_notes]
9. `library.tag-tree`: Tags as a tree (hierarchical tags, sidebar tree) [Linux: lib12_tag_tree]
10. `library.series`: Series: series view, order, series number, next volume [Linux: meta_series, meta_series_number]
11. `library.works`: Editions and formats of one work: group editions, link, prefer, per-book formats [Linux: works_*, meta_works, cat_formats]
12. `library.authors`: Authors: people view, merged spellings and pen names, rename with aliases [Linux: cat_authors]
13. `library.drm`: Copy protection: books with DRM are marked and not opened, never removed [Linux: cat_drm]
14. `library.trackers`: Reading trackers (Hardcover, status shelves) and their preview [Linux: cat_trackers, win9_trackers_preview]
15. `library.saved-searches`: Saved searches and virtual libraries [Linux: saved_searches, lib9_saved_and_tips, win8_saved_undo]
16. `library.shelves`: Shelves, collections and tags (create, add, reorder, send a shelf to a device) [Linux: shelves, lib9_shelves, lib12_shelf_send]
17. `library.multi-library`: Several libraries: switcher, registry, open another folder [Linux: library_switcher]
18. `library.jobs`: Background jobs panel (progress, cancel, finished list) [Linux: jobs_panel, jobs_layout, lib9_jobs]
19. `library.citations`: Export citations (BibTeX, RIS, CSL style bibliography) from the library or the CLI [Linux: win8_citations_window, pain_citations, copy_with_citation]
20. `library.duplicates`: Duplicates: find and merge books that are the same [Linux: duplicates, health_attention_dups]
21. `library.remove-undo`: Removing books goes to the trash and every removal can be undone with a toast [Linux: toast_undo_roundtrip, lib10_catalogue_remove_undo, health_trash]
22. `library.notes-view`: Notes & Highlights window in the library (list, filter, edit, open the passage, export) [Linux: notes, notes_window, notes_edit_export]
23. `reader.book-map`: Book map: overview of the book with thumbnails and the reading position [Linux: book_map, win9_book_map, map_thumb_faithful]
24. `reader.book-style`: The book's own style: CSS colours, generated content, floats, page markers, accent colours, margin notes [Linux: book_styles, style_generated_content, style_marginal_numbers]
25. `reader.footer`: The footer: pages left, time, percent, chapter, configurable items and presets [Linux: footer_config, footer_popover, footer_live]
26. `reader.typography`: Typography settings: hyphenation, justification, ligatures, optimal line breaking, page numbering [Linux: hyphenation, optimal_breaks, style_tweaks]
27. `reader.focus`: Reader focus: hide the interface, bars that fade, focus while playing and speed reading [Linux: chrome_fades, chrome_stays_with_dropdown, chrome_stays_with_read_aloud]
28. `reader.speed-reading`: Speed reading (RSVP): words one at a time, speed, keys, not at the same time as read aloud [Linux: speed_reading, speed_reading_page, speed_reading_keys]
29. `reader.ruler`: Reading ruler: a bar that follows the line, with keyboard and touch [Linux: pain_ruler, ruler_touch]
30. `reader.profiles`: Per-book looks and reading profiles (a book remembers its theme, font and layout) [Linux: book_looks, profiles_migrate]
31. `reader.jump-history`: Back and forward through places jumped to, jump buttons [Linux: reader_jump_buttons, reader_goto]
32. `reader.errors`: A book that cannot be opened shows a clear page instead of crashing [Linux: reader_open_error, audio_unplayable]
33. `reader.links-images`: Pictures open in an image viewer with alt text; image alt in page text [Linux: image_viewer, image_alt_in_page_text]
34. `annotations.anchoring`: Highlights stay where their text is (anchored by text, repaired after the book changes) [Linux: hl_anchor, hl_repair, hl_colors]
35. `annotations.import`: Import highlights from KOReader, Kindle clippings, Kobo and other files [Linux: annotations_import, annotations_import_devices]
36. `annotations.export`: Export annotations: Markdown, HTML, JSON, CSV, Readwise, Anki, and as a file next to the book [Linux: annotations_export, notes_readwise_job, send_with_notes]
37. `annotations.side-notes`: Notes in the reader sidebar and a note per highlight [Linux: side_notes, notes_check_geometry]
38. `lookup.wikipedia-translate`: Wikipedia and translation lookups with pictures, order of web sites, history, offline messages [Linux: wiki_image, wiki_image_cached, wiki_image_offline]
39. `lookup.vocabulary`: Vocabulary: words saved from lookups, list with filters, glossary import/export, remove with undo, marks in text [Linux: vocabulary, vocab_*, win8_vocab_placeholders]
40. `lookup.own-terms`: My own words and definitions: user terms and phrases, scopes, shown in lookups [Linux: vocab_own_*]
41. `lookup.statistics`: Reading statistics: time, pages, streaks, per book and per day; empty state [Linux: reading_stats, win8_stats_empty]
42. `formats-read.pdf`: PDF reading: open, navigate, outline, select and highlight, search, crop and invert, password, scanned, reflow, bookmarks [Linux: pdf_*, pdf_menu_narrow]
43. `formats-read.vertical`: Vertical writing (Japanese, Chinese): layout, chapters, scrolling, read aloud, Aozora [Linux: vertical_*]
44. `audiobooks.mini-player`: Mini player bar that follows you through the app (dock, editor, close, replay) [Linux: audio_mini_*]
45. `readaloud.narration`: Narrating a book into the EPUB (media overlays), play it back with highlighting; the editor adds and removes narration [Linux: editor_narration, reader_narration, editor_narration_background]
46. `readaloud.settings`: Read aloud settings: engine, voice, cache, limits (Preferences, Text to Speech) [Linux: tts_settings_page]
47. `editor.completion-snippets`: Completion and snippets: tag, attribute and class completion, snippet engine and files, Tab [Linux: editor_code_complete, editor_completion_debounce, editor_snippet_engine]
48. `editor.preferences`: Editor preferences: code font, tab width, colour scheme and own schemes, spell underlines, keys [Linux: editor_prefs_live, editor_prefs_persist, editor_keys_registry]
49. `editor.files`: Files and tabs: rename and bulk rename with link repair, new file and templates, merge by dragging, reorder, file list extras [Linux: editor_rename_refs, editor_x_files, editor_struct_merge_drag]
50. `editor.search`: Editor search and replace: find bar, modes (text, regex, function, fuzzy), scopes, saved searches, search in tags [Linux: editor_search_context, editor_search_bar, editor_search_markup_tag]
51. `editor.tags`: Tag actions and the markup menu: wrap, unwrap, rename tag, insert hyperlink, image, table [Linux: editor_tags, editor_x_links, editor_code_insert]
52. `editor.reports`: Reports: words, characters, classes, files, links, images, styles; open from a row [Linux: editor_reports]
53. `editor.special-chars`: Special characters: search by name, recent, insert [Linux: editor_chars, editor_chars_narrow]
54. `editor.preview`: Preview: live rendering with synchronised scrolling, click selects the source, reload, pick, colours [Linux: editor_pv_*, editor_scroll_sync, editor_scroll_sync_old]
55. `editor.split-merge`: Splitting a file at the cursor or at headings, merging with the next file [Linux: editor_split_merge, editor_split_cursor, editor_split_pick]
56. `editor.checkpoints-compare`: Checkpoints (create, restore, compare) and compare with another book, revert buttons [Linux: editor_checkpoints, editor_checkpoint_rows, editor_checkpoints_dialog]
57. `editor.live-css`: Live CSS: edit the style and see the page change at once [Linux: editor_live_css]
58. `editor.tools.fix-clean`: Tools, Fix & Clean: reformat markup, smarten punctuation, fix HTML, upgrade to EPUB 3, fix problems automatically [Linux: editor_tools, editor_x_text, editor_x_dialogs]
59. `editor.tools.styles`: Tools, Styles: transform styles and HTML rule builders, remove unused CSS, filter style information [Linux: editor_x_styles]
60. `editor.tools.structure-access`: Tools, Structure and Accessibility: semantics, accessibility metadata, check accessibility, jacket page, inline contents page, arrange files [Linux: editor_x_access, editor_struct_a11y, editor_struct_jacket]
61. `editor.tools.links`: Tools, Links: check external links, repair broken links, move files to a folder [Linux: editor_x_links, editor_links_progress]
62. `editor.tools.plugins`: Tools, Plugins: transforms and actions of plugins in the editor, trust sheet, safe mode [Linux: editor_plugin_trim, editor_plugin_off, editor_plugin_trust_sheet]
63. `editor.book-menu`: The Book menu: properties, metadata, convert, export, preferences, window features [Linux: editor_book_menu_enabled, editor_x_window, editor_header_menus]
64. `metadata.sources-priority`: Metadata sources: which source wins per field, author name order [Linux: sources_priority_ui]
65. `metadata.preflight`: Check before sending or converting: warns about missing title, author, cover, unreadable names for a device [Linux: meta_preflight, meta_preflight_gate, meta_preflight_device]
66. `prefs.palette`: Command palette: search every action of the library, reader and editor with its keys [Linux: palette_library, palette_reader, vocab_palette_and_prefs]
67. `prefs.language`: Interface language: translations (de, es, fr, hi, ...), plurals, language picker, applied after restart [Linux: i18n_french_hindi, i18n_plurals_de_es, library_subtitle_translated]
68. `prefs.settings-backup`: Settings Backup: export and import preferences as JSON (never passwords) with a preview of the changes
69. `prefs.profile-folders`: Where settings and data are stored per OS (XDG on Linux, Application Support on macOS, AppData on Windows)
70. `platform.debug-log`: Debug log and stall watcher (what the app was doing when it was slow)
71. `platform.safe-mode`: Safe mode: start without plugins, patches, network and servers [Linux: editor_plugin_safe_mode]
72. `platform.update`: Update behaviour: no self-update, no phone-home; new versions come from GitHub Releases or the package manager
73. `platform.integrity-problems`: A book that did not import, library check reports missing files, something looks wrong after a metadata or layout change (troubleshooting flows) [Linux: health_check, health_undo_empty]
74. `library.add-isbn`: Add a book by ISBN and an empty record; add another format to a book [Linux: lib9_import_dialog, cat_import_format]
75. `reader.page-numbers`: Printed page labels from the EPUB page list in the footer and in Go to [Linux: reader_goto, footer_config]
76. `reader.theme-editor`: Your own reader themes: editor, import and export [Linux: reader_themes]
77. `access.dyslexia-fonts`: Reading aids: OpenDyslexic option, word and letter spacing, bold, contrast tweaks [Linux: text_appearance_tweaks, style_tweaks]
78. `reader.style-tweaks`: Style tweaks: your own CSS on top of the book, per book or for all books [Linux: style_tweaks, book_styles, book_looks]
79. `formats-read.comic-settings`: Comic settings page: reading direction, fit, smart zoom defaults, e-ink, per-book memory [Linux: comic_prefs, comic_look, comic_memory]

### Linux: 3 unit-only

1. `prefs.profile-folders`: Where settings and data are stored per OS (XDG on Linux, Application Support on macOS, AppData on Windows)
2. `platform.debug-log`: Debug log and stall watcher (what the app was doing when it was slow)
3. `platform.update`: Update behaviour: no self-update, no phone-home; new versions come from GitHub Releases or the package manager

## Not shipped

Planned, partial or decided against (`docs/remaining.md`, `docs/roadmap-status.md`, README non-goals). Not in the tables: nothing to test yet.

- `planned.pdf-output`: PDF output (C7) and LRF output (docs/roadmap-status.md C7)
- `planned.remote-http-control`: Remote control of the reader over HTTP (R61, P21) (docs/remaining.md UX-11)
- `planned.fixed-layout-spreads`: Fixed-layout spreads, positioned text, real table layout, hanging punctuation, SMIL (R1, R18, R46, R51) (docs/remaining.md UX-1)
- `planned.cover-flow`: Bookshelf and cover-flow view, interactive cover crop, tag drag and drop (L17, L18) (docs/remaining.md UX-7)
- `planned.highlight-text-edit`: Editing the text of a highlight and an automatic last-position bookmark (R31, F6) (docs/remaining.md ANN-3)
- `planned.stats-export`: Statistics calendar export, half-star ratings, typed identifier editor (docs/remaining.md UX-8)
- `planned.editor-extras`: Editor: per-family preview fonts, plugin panels, CSS transforms in the UI (docs/remaining.md UX-9)
- `planned.tts-extras`: MP3/OGG export of read aloud, Kokoro Japanese and Chinese, Opus playback (docs/remaining.md UX-10)
- `planned.formats-extras`: OCR hook, KF8 flows, DOCX contents fields (docs/remaining.md UX-11)
- `planned.account-shelves`: Per-user accounts that see shelves instead of tags; multi-device library sync (docs/remaining.md DEV-8, DEV-9)
- `planned.direct-mtp`: Direct USB MTP (without GVfs), Kindle native reading state, FTP/SSH (docs/remaining.md DEV-10)
- `planned.packages`: AUR, Homebrew, winget, Scoop, MSYS2 packages; AppImage; aarch64; man pages and shell completions (docs/remaining.md REL-2, REL-10, REL-12, PLAT-5)
- `planned.signing`: Apple Developer ID and notarization, Microsoft signing, installer or MSIX with default-app prompt (docs/remaining.md PLAT-6)
- `planned.plugin-signatures`: Plugin signature verification (G10) (docs/remaining.md DATA-8)
- `planned.mnemonics`: Access keys (underscore mnemonics) for the menus (docs/remaining.md UX-6)
- `planned.calibre-wireless`: Calibre wireless device protocol, DRM removal, a project cloud service (non-goals) (README.md Non-goals)

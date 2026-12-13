"""A Calibre library folder with N books (EPUB rows only, no files) for the importer: make_scale_calibre.py DIR N
(the same generator as build-aux/ui-tests-scale.sh)."""
import os, sqlite3, sys, random
d, n = sys.argv[1], int(sys.argv[2])
random.seed(7)
os.makedirs(d, exist_ok=True)
c = sqlite3.connect(d + "/metadata.db")
c.executescript("""
CREATE TABLE books(id INTEGER PRIMARY KEY, title TEXT, sort TEXT, timestamp TEXT, last_modified TEXT, pubdate TEXT, series_index REAL, author_sort TEXT, path TEXT, has_cover INTEGER);
CREATE TABLE data(id INTEGER PRIMARY KEY, book INTEGER, format TEXT, uncompressed_size INTEGER, name TEXT);
CREATE TABLE authors(id INTEGER PRIMARY KEY, name TEXT);
CREATE TABLE books_authors_link(id INTEGER PRIMARY KEY, book INTEGER, author INTEGER);
CREATE TABLE tags(id INTEGER PRIMARY KEY, name TEXT);
CREATE TABLE books_tags_link(id INTEGER PRIMARY KEY, book INTEGER, tag INTEGER);
CREATE TABLE series(id INTEGER PRIMARY KEY, name TEXT);
CREATE TABLE books_series_link(id INTEGER PRIMARY KEY, book INTEGER, series INTEGER);
CREATE TABLE publishers(id INTEGER PRIMARY KEY, name TEXT);
CREATE TABLE books_publishers_link(id INTEGER PRIMARY KEY, book INTEGER, publisher INTEGER);
CREATE TABLE comments(id INTEGER PRIMARY KEY, book INTEGER, text TEXT);
CREATE TABLE languages(id INTEGER PRIMARY KEY, lang_code TEXT);
CREATE TABLE books_languages_link(id INTEGER PRIMARY KEY, book INTEGER, lang_code INTEGER, item_order INTEGER);
CREATE TABLE ratings(id INTEGER PRIMARY KEY, rating INTEGER);
CREATE TABLE books_ratings_link(id INTEGER PRIMARY KEY, book INTEGER, rating INTEGER);
CREATE TABLE identifiers(id INTEGER PRIMARY KEY, book INTEGER, type TEXT, val TEXT);
""")
syl = "ba ko ri mu sen tal dor vi lan pe ru mar ni sol ka the gro fan wel zi".split()
w = lambda: "".join(random.choice(syl) for _ in range(random.randint(2, 3))).capitalize()
authors = [f"{w()} {w()}" for _ in range(max(n // 8, 1))]
c.executemany("INSERT INTO authors VALUES(?,?)", [(i + 1, a) for i, a in enumerate(authors)])
for i in range(1, n + 1):
    t = f"{w()} {w()} {i}"
    a = random.randrange(len(authors))
    c.execute("INSERT INTO books VALUES(?,?,?,?,?,?,?,?,?,0)", (i, t, t, "2020-01-01 00:00:00+00:00", "2020-01-01 00:00:00+00:00", "0101-01-01 00:00:00+00:00", 1.0, authors[a], f"x/{i}"))
    c.execute("INSERT INTO data VALUES(?,?,?,?,?)", (i, i, "EPUB", 1000, f"b{i}"))
    c.execute("INSERT INTO books_authors_link VALUES(?,?,?)", (i, i, a + 1))
# a real Calibre database indexes its link tables by book; without them the importer scans a table per book
for tbl in ("data", "books_authors_link", "books_tags_link", "books_series_link", "books_publishers_link", "books_languages_link", "books_ratings_link", "comments", "identifiers"):
    c.execute(f"CREATE INDEX {tbl}_book ON {tbl}(book)")
c.commit()

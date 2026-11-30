#!/usr/bin/env python3
"""Makes a few audiobooks for the wiki screenshots (never committed, always generated): folders of three short MP3
chapters with ID3 tags (title, author, narrator) and a cover, so the library shows audiobooks with their badge and the
player has a title, a narrator and chapters. The audio is silence (ffmpeg's anullsrc), no recording of anything.

  make-wiki-audiobooks.py OUTDIR [COUNT]

Titles are public-domain works; the covers are the Standard Ebooks covers that build-aux/make-wiki-books.py caches in
~/.cache/bookx-wiki-covers (a drawn cover without them). Needs ffmpeg. Narrator: "A. Reader" (made up).
"""
import os
import pwd
import subprocess
import sys
import tempfile

from PIL import Image, ImageDraw

BOOKS = [
    ("Treasure Island", "Robert Louis Stevenson", "robert-louis-stevenson_treasure-island.jpg", (190, 120, 30)),
    ("Frankenstein", "Mary Shelley", "mary-shelley_frankenstein.jpg", (45, 60, 55)),
    ("The Time Machine", "H. G. Wells", "h-g-wells_the-time-machine.jpg", (20, 110, 120)),
    ("Dracula", "Bram Stoker", "bram-stoker_dracula.jpg", (120, 20, 30)),
]
CHAPTERS = [("The Old Sea Dog", 20), ("The Black Spot", 30), ("The Voyage", 25)]
NARRATOR = "A. Reader"
COVERS = os.environ.get("BOOKX_WIKI_COVERS") or os.path.join(pwd.getpwuid(os.getuid()).pw_dir, ".cache", "bookx-wiki-covers")


def cover(name, colour, path):
    src = os.path.join(COVERS, name)
    if os.path.exists(src):
        Image.open(src).convert("RGB").resize((400, 600)).save(path, quality=88)
        return
    img = Image.new("RGB", (400, 600), colour)
    ImageDraw.Draw(img).rectangle((20, 20, 380, 580), outline=(255, 255, 255), width=4)
    img.save(path, quality=88)


def main(out, count=len(BOOKS)):
    os.makedirs(out, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        for title, author, cover_name, colour in BOOKS[:count]:
            folder = os.path.join(out, title)
            os.makedirs(folder, exist_ok=True)
            jpg = os.path.join(tmp, "cover.jpg")
            cover(cover_name, colour, jpg)
            for n, (chapter, secs) in enumerate(CHAPTERS, 1):
                dest = os.path.join(folder, f"{n:02d} - {chapter}.mp3")
                subprocess.run(["ffmpeg", "-nostdin", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "anullsrc=r=22050:cl=mono",
                                "-i", jpg, "-t", str(secs), "-map", "0:a", "-map", "1:v", "-c:a", "libmp3lame", "-b:a", "16k",
                                "-c:v", "copy", "-id3v2_version", "3", "-disposition:v", "attached_pic",
                                "-metadata", f"title={chapter}", "-metadata", f"album={title}", "-metadata", f"artist={author}",
                                "-metadata", f"composer={NARRATOR}", "-metadata", f"track={n}/{len(CHAPTERS)}", dest], check=True)
    return 0


if __name__ == "__main__":
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    sys.exit(main(sys.argv[1], int(sys.argv[2]) if len(sys.argv) > 2 else len(BOOKS)))

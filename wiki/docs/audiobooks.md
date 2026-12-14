# Audiobooks

Bookx keeps audiobooks in the library next to your e-books and plays them itself: chapters, speed, a sleep timer,
bookmarks with notes, and media keys. It plays DRM-free audio only; protected audiobooks (Audible's AAX and the like)
are not supported and never will be.

## Adding an audiobook

Click the **+** button at the top of the sidebar and choose **Add Audiobook**. It asks for a folder or a file:

| You have | Choose | What Bookx does |
|---|---|---|
| A folder of chapters (`01 - The Gate.mp3`, `02 - …`) | **Choose Folder** | Reads every audio file in it (also in sub-folders such as `CD1`, `CD2`), puts them in natural order (`Chapter 2` before `Chapter 10`) and makes one book |
| A single `.m4b` (or one long `.mp3`) | **Choose File** | Reads its chapters from the file |
| A `.zip` of chapters | **Choose File** | Unpacks the audio into Bookx's data folder (`~/.config/bookx/audiobooks/unpacked`) and makes one book |

Dragging a folder of audio, or an audio file or zip, onto the library window does the same.

<figure markdown="1">
![The Add menu of the library with Add Audiobook](assets/library-add-menu-light.png#only-light)
![The Add menu of the library with Add Audiobook](assets/library-add-menu-dark.png#only-dark)
<figcaption markdown="1">The **+** menu of the library: *Add Audiobook* asks for a folder or a file.</figcaption>
</figure>

The audio **stays where it is**: the library keeps a link, like the *Linked* folder layout. If you move the folder, open
the book's details and the audio shows as missing; move it back, or add it again. (Zips are the exception: their audio
is unpacked into Bookx's own folder.)

Formats: **MP3, M4B and M4A (AAC and ALAC), OGG Vorbis, FLAC, WAV**. **Opus** files are recognised and listed, but Bookx
cannot play them yet; the player says so. Files that are not audio (or are damaged) are skipped.

What Bookx reads from the files (tags, no network):

* title, author, **narrator** (the narrator or composer tag), series and series number, language, description;
* **chapters**: the chapter marks of an M4B (Nero `chpl` atoms and QuickTime chapter tracks), ID3 chapter frames of an
  MP3, `CHAPTERnnn` comments of an Ogg or FLAC file; without marks every file is one chapter;
* the **cover**: the picture inside the file, else a `cover.jpg`/`folder.png` in the folder.

The book in the library has a small headphones badge in the top corner of its cover (next to the star of a favourite, and away from the selection check mark in the bottom corner), the tag *Audiobook*, the format (`m4b`, `mp3`, …)
as a format of the book, and the length and narrator in the details panel. An audiobook is also a normal catalogue
entry: you can edit its metadata, add it to shelves, fetch metadata, and so on.

### Listening in other apps

Bookx can also serve your audiobooks to Audiobookshelf apps on your phone: see [Audiobookshelf apps](audiobookshelf.md).

<figure markdown="1">
![Diagram: Audiobookshelf apps reach the Bookx server on your computer, which reads your audiobooks](assets/abs-overview-light.png#only-light)
![Diagram: Audiobookshelf apps reach the Bookx server on your computer, which reads your audiobooks](assets/abs-overview-dark.png#only-dark)
<figcaption markdown="1">Diagram: how an app on a phone reaches your audiobooks. See [Audiobookshelf apps](audiobookshelf.md) for the steps.</figcaption>
</figure>

### From the command line

`bookx-cli library add` takes the same things: a folder of chapters, an audio file or a zip, and makes the same book (see
[Command line](command-line.md#library)). It is handy for adding a whole shelf of audiobooks on a server without the window.

<figure markdown="1">
![A terminal: bookx-cli library add with an audiobook folder and an M4B file, and its output](assets/cli-library-add-audio-light.png#only-light)
![A terminal: bookx-cli library add with an audiobook folder and an M4B file, and its output](assets/cli-library-add-audio-dark.png#only-dark)
<figcaption markdown="1">Adding a folder of chapters and an M4B from the command line (real output of the real command).</figcaption>
</figure>

## Finding audiobooks

* The sidebar has an **Audiobooks** entry (it appears when you have one) with the number of books.
* `audiobook:yes` in the search box finds them (and e-books that have a linked audiobook, see below).
* `format:m4b`, `format:mp3` and so on find them by format; the *Formats* group of the sidebar lists the formats too.

<figure markdown="1">
![The library with the Audiobooks entry of the sidebar selected, showing the audiobook with its headphones badge and progress](assets/audiobook-library-light.png#only-light)
![The library with the Audiobooks entry of the sidebar selected, showing the audiobook with its headphones badge and progress](assets/audiobook-library-dark.png#only-dark)
<figcaption markdown="1">The **Audiobooks** entry of the sidebar (or `audiobook:yes`) lists only audiobooks; the headphones badge and the percentage show where you are.</figcaption>
</figure>

## The player

<figure markdown="1">
![The audiobook player](assets/audiobook-player-light.png#only-light)
![The audiobook player](assets/audiobook-player-dark.png#only-dark)
<figcaption markdown="1">The player: chapter, position, −15 and +30 buttons, speed, sleep timer and volume.</figcaption>
</figure>


Open an audiobook (double-click, **Play**, or **Play in Bookx** in the details panel) and the player opens over the
library, with its content in the middle of the window. Press the back arrow to return to the library: the audiobook
keeps playing in the [mini player](#mini-player). The **Close** button (the cross next to the back arrow) stops
playback, saves your place and returns to the library.

* the **cover**, the title, the author and narrator, the current **chapter** and *Chapter 3 of 12*;
* a **seek bar** for the whole book with the time listened and the time left;
* a line like *42 % · 3 h 12 min left* (the time left follows the speed you chose);
* **previous chapter**, **back 15 s**, **play/pause**, **forward 30 s**, **next chapter**. Previous chapter goes to the start
  of the chapter you are in, or to the chapter before when you are in its first three seconds;
* **speed** from 0.5× to 3× with presets; the pitch of the voice stays the same;
* a **sleep timer**: off, 5, 10, 15, 30, 45 minutes, 1 hour, or **end of chapter**. The remaining time shows next to the
  clock button. When it ends, playback stops (the end-of-chapter timer stops exactly at the chapter's end);
* a **volume** slider;
* **Chapters** (list icon in the header): all chapters with their length; pick one to jump there;
* **Bookmarks** (bookmark icon): type an optional note and press *Add* to keep the current position; pick a bookmark to
  jump to it, or delete it.

### Mini player

Press the **back arrow** of the player (or ++escape++ or ++ctrl+m++) to keep listening while you do something else.
The player closes into a slim bar at the bottom of the window and the audio does not stop. The bar takes its own row
under the page, so nothing is covered; it stays there while you move through the library (Home, Notes & Highlights,
Online Catalogues, shelves and so on), open another book to read, or work in the book editor, which has the same bar at
the bottom of its window.

<figure markdown="1">
![The library with the mini player bar along the bottom of the window](assets/audiobook-mini-bar-light.png#only-light)
![The library with the mini player bar along the bottom of the window](assets/audiobook-mini-bar-dark.png#only-dark)
<figcaption markdown="1">The mini player: the bar at the bottom of the library with the cover, title, chapter, buttons, speed, volume and Close.</figcaption>
</figure>

From left to right the bar shows:

* the **cover**, the **title** and the **author and chapter**;
* **previous chapter**, **back 15 s**, **play/pause**, **forward 30 s**, **next chapter**, with the time listened on
  one side and the time left on the other (the two seek buttons show the same icons as in the player; their tooltips
  say 15 and 30 seconds);
* the **speed** (a menu of presets) and a **volume** slider;
* **Close**, which stops playback, saves your place and removes the bar.

**Click anywhere on the bar** that is not one of its buttons, the progress line or the sliders (the cover, the title,
the empty space, the times) to bring the full player back on the same place. The bar can also be reached with the
keyboard: with the focus on the bar itself, ++enter++ or ++space++ opens the player.

Along the top edge of the bar runs a thin **progress line** for the whole book. Click or drag it to jump. With the
keyboard, put the focus on it: ++left++ and ++right++ move by 15 seconds, ++page-up++ and ++page-down++ by a minute and
++space++ plays or pauses.

<figure markdown="1">
![The mini player bar close up: cover, title, chapter, time listened, transport buttons, time left, speed, volume and Close](assets/audiobook-mini-bar-detail-light.png#only-light)
![The mini player bar close up: cover, title, chapter, time listened, transport buttons, time left, speed, volume and Close](assets/audiobook-mini-bar-detail-dark.png#only-dark)
<figcaption markdown="1">The bar close up, with the thin progress line along its top edge.</figcaption>
</figure>

On narrow windows, or with large text, the bar drops what it can spare, in this order: volume, speed, the times,
previous and next chapter, back and forward. Play/pause and **Close** always stay, and the bar itself always opens the
player. The bar is hidden while the full player is open in the main window.

<figure markdown="1">
![The mini player bar on a narrow window: cover, title, transport buttons and Close](assets/audiobook-mini-narrow-light.png#only-light)
![The mini player bar on a narrow window: cover, title, transport buttons and Close](assets/audiobook-mini-narrow-dark.png#only-dark)
<figcaption markdown="1">On a narrow window the bar drops the speed, the volume and the times; play/pause and Close stay.</figcaption>
</figure>

Good to know:

* Bookx never minimises by itself: it happens when you press the back arrow, ++escape++ or ++ctrl+m++ in the player.
* Choosing **Play** on the book that is in the bar opens its full player. Choosing another audiobook replaces the one
  in the bar (the first one's place is saved).
* If the book is removed from the library, or its audio files go missing, the bar closes with a message.
* Media keys, the sleep timer, bookmarks and the listening statistics work the same in the bar and in the full player:
  they are two views of one session.
* The bar stays visible in a fullscreen reader.

<figure markdown="1">
![The book editor with the mini player bar along the bottom of its window](assets/audiobook-mini-editor-light.png#only-light)
![The book editor with the mini player bar along the bottom of its window](assets/audiobook-mini-editor-dark.png#only-dark)
<figcaption markdown="1">The book editor has the same bar at the bottom of its window.</figcaption>
</figure>

### Keyboard and media keys

| Key | Action |
|---|---|
| ++space++ | play / pause |
| ++left++ / ++right++ | back 15 s / forward 15 s (with ++shift++ 30 s) |
| ++page-up++ / ++page-down++ | previous / next chapter |
| ++escape++ / ++ctrl+m++ | minimise to the mini player (playback goes on); the back arrow does the same |

Bookx registers as a media player with the desktop (MPRIS): the **play/pause**, **next** and **previous** keys of your
keyboard, the GNOME shell media controls and `playerctl` work while the player is open. Next and previous move by
chapter. This is a Linux feature: on Windows and macOS there are no media keys or system media controls, only the player's
own buttons and shortcuts.

<figure markdown="1">
![The audiobook player](assets/audiobook-player-light.png#only-light)
![The audiobook player](assets/audiobook-player-dark.png#only-dark)
<figcaption markdown="1">The keys press the buttons of the player: play/pause, back and forward, previous and next chapter.</figcaption>
</figure>

### Resuming

Bookx remembers the place, the speed and the bookmarks of every audiobook. Opening a book again continues about two
seconds before where you stopped, at the speed you used. A book that was played to the end starts again from the
beginning. The place is also the *progress* of the book in the library: the percentage under the cover, *Continue
reading* on the home page, and the *Read* status of the book (finished at 98 %).

<figure markdown="1">
![The details panel of a started audiobook with Continue and its progress bar](assets/audiobook-resume-light.png#only-light)
![The details panel of a started audiobook with Continue and its progress bar](assets/audiobook-resume-dark.png#only-dark)
<figcaption markdown="1">The details panel of an audiobook you started: the progress bar and **Continue**, which resumes at the saved place.</figcaption>
</figure>

The saved state is in `~/.config/bookx/audiobooks/` (one small file per book).

## Listening statistics

Click the **Library** button in the header bar (next to *View options*) and choose *Reading Statistics*; its **Listening** group shows time listened today, in the last 7 days and in total, the audiobooks
finished this year, and the audiobooks you listened to most. Listening is counted by the clock (an hour at 2× is an
hour); it is kept apart from reading time.

<figure markdown="1">
![The Listening group of the Reading Statistics window](assets/audiobook-stats-light.png#only-light)
![The Listening group of the Reading Statistics window](assets/audiobook-stats-dark.png#only-dark)
<figcaption markdown="1">The **Listening** group of *Reading Statistics*: today, last 7 days, total, finished this year and the books listened to most.</figcaption>
</figure>

## An audiobook for an e-book you own

An audiobook that is linked to a book (**Library** menu → *Audiobooks*, see [the library](library.md#audiobooks)) also plays in
Bookx: select the book and use **Play in Bookx** in the details panel. Its place and bookmarks are kept separately from
your reading place in the e-book.

The details panel also has **Continue in Audiobook**, which starts the audio at the place where you stopped reading, and
**Continue Reading**, which opens the e-book where you stopped listening. Chapters with the same title in the book and
the audio line the two up; elsewhere Bookx uses the same share of the text and of the audio, so the place can be off by a
few paragraphs or minutes. The two places are not kept in step by themselves: choose the row when you switch.

## What it does not do

* No protected audiobooks, no Audible account, no streaming.
* *Send to device* and *Export* of an audiobook use the small generated page that stands for it in the library, not the
  audio; copy the audio files yourself.
* No Opus playback yet.
* Files whose header claims a sample rate below 4 kHz or above 768 kHz, or more than 32 channels, are not played (no
  real recording has them, and a damaged or hostile header could otherwise make the player use gigabytes of memory).
* The player has been tested with generated audio and a silent output, not yet listened to on a real sound card.
* No sync of the listening place to other devices or a server (the reading sync of Bookx is for e-books).
* The sleep timer does not fade the volume out; the sound stops.
* On Linux, sound goes through `pacat` (PulseAudio/PipeWire), `pw-cat` or `aplay`, like read aloud does. If none is
  installed, the player shows an error when you press play. On Windows and macOS Bookx plays through the system's own
  sound output (the default device; there is no device picker) and needs no player program.

## Questions and answers

??? question "How do I add an audiobook?"
    Click **+** at the top of the sidebar → *Add Audiobook*, then *Choose Folder* (chapters as separate files) or
    *Choose File* (an `.m4b`, a long `.mp3` or a `.zip`). You can also drag the folder or file onto the library.

??? question "How do I play it?"
    Double-click the audiobook, or select it and press *Play* (for a linked e-book, *Play in Bookx* in the details
    panel). The back arrow returns to the library and the audiobook keeps playing in the mini player; *Close* in the
    player stops it and saves your place.

??? question "How do I set a sleep timer or change the speed?"
    Both are in the player: the speed button (0.5× to 3×) and the clock button (5 minutes to 1 hour, or end of chapter).

??? question "How do I add a bookmark?"
    Open the bookmark icon in the player's header, type an optional note and press *Add*. Pick a bookmark to jump back.

??? question "I already have the audiobook of an e-book. How do I connect them?"
    **Library** menu (next to *View options*) → *Audiobooks*. Bookx pairs audio it finds next to your books; untick wrong
    pairs and press *Link Selected*.

??? question "How do I find only the audiobooks?"
    Click **Audiobooks** in the sidebar or type `audiobook:yes` in the search bar.

??? question "Can I send an audiobook to my e-reader?"
    No: an e-reader receives only the small page that stands for it. Copy the audio files yourself.

# GTK report draft: `gtk_accessible_announce()` crashes with the test accessibility backend

Status: draft for the owner to file at <https://gitlab.gnome.org/GNOME/gtk/-/issues> | Internal note, not for the wiki |
Context: [port-windows-a11y.md](port-windows-a11y.md), bug 49 in [bugs.md](bugs.md)

Searched on 2026-12-14: no issue with this crash found (queries: announce, GtkTestATContext, win32 a11y crash). Check again before filing.

## Title

`gtk_accessible_announce()` segfaults when the AT context is `GtkTestATContext` (no `announce` vfunc, no NULL check)

## Description

`gtk_at_context_announce()` calls the `announce` vfunc of the context class without checking it:

```c
void
gtk_at_context_announce (GtkATContext *self, const char *message, GtkAccessibleAnnouncementPriority priority)
{
  if (!self->realized)
    return;

  GTK_AT_CONTEXT_GET_CLASS (self)->announce (self, message, priority);   /* NULL for GtkTestATContext */
}
```

Only `GtkAtSpiContext` (`gtkatspicontext.c`: `context_class->announce = gtk_at_spi_context_announce`) and the AccessKit
context set it. `GtkTestATContext` does not, and `gtk_at_context_create()` falls back to it ("so we can get debugging
data") when no other backend is compiled in: on **Windows and macOS builds without `-Daccesskit=enabled`** (MSYS2's
`mingw-w64-ucrt-x86_64-gtk4` 4.24.2, Homebrew's gtk4), and with `GTK_A11Y=test` on Linux. Any application that calls
`gtk_accessible_announce()` (public API since 4.14) on a widget whose context is realized then crashes with a call through
a NULL pointer.

Same code in 4.24.2 and `main` (checked 2026-12-14).

## Steps to reproduce (plain GTK, Linux, GTK 4.24.2)

`docs/gtk-announce-repro.py` (12 lines): a window, then `win.announce("hello", Gtk.AccessibleAnnouncementPriority.MEDIUM)`
after 500 ms.

```
$ GTK_A11Y=test python3 gtk-announce-repro.py
announcing
Segmentation fault (core dumped)
$ GTK_A11Y=none python3 gtk-announce-repro.py
announcing
survived
```

(A toplevel's context is realized when the window is shown; contexts of children are realized only by a backend that
walks the tree, so a child widget crashes only where the backend realizes it: it does on Windows.)

## Backtrace (Windows 11, MSYS2 UCRT64 GTK 4.24.2, gdb 17)

```
#0  0x0000000000000000 in ?? ()
#1  0x00007ff9a2cf69e5 in ?? () from libgtk-4-1.dll        <- gtk_at_context_announce
#2  bookx::ui::page_area::PageArea::announce ()             <- gtk_accessible_announce
```

## Suggested fix

Either guard the call:

```c
  GtkATContextClass *klass = GTK_AT_CONTEXT_GET_CLASS (self);
  if (klass->announce)
    klass->announce (self, message, priority);
```

or give `GtkTestATContext` an `announce` that does nothing (or emits a signal like its other `update-*` methods). The
other vfuncs the base class calls without a check (`child_change`, `bounds_change`, `update_*`) are worth the same look.

## Related request for the Windows packagers

The reason a Windows application meets the test backend at all: MSYS2's GTK 4 is built without AccessKit
(`gtk_at_context_create()` lists `accesskit` only `#ifdef HAVE_ACCESSKIT`; `GTK_A11Y=help` on the packaged DLL prints
"accesskit - Disabled during GTK build"), and GTK has no other UI Automation backend. So no screen reader can see a GTK 4
window from MSYS2. Enabling `-Daccesskit=enabled` needs an `accesskit-c` package matching GTK's wrap (0.18 for 4.22+).

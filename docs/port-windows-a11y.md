# Accessibility on Windows: the crash, the cause, what is possible

Status: crash fixed (bug 49), screen reader support on Windows **not possible with the current GTK build** | Internal note, not for the wiki |
Follows [port-windows-vm.md](port-windows-vm.md) | Upstream draft: [gtk-win32-a11y-report.md](gtk-win32-a11y-report.md)

## 1. Summary

1. The access violation was **not** in a "UI Automation backend" and not in our text interface. GTK 4.24.2 from MSYS2 has no
   UI Automation backend at all. Its only Windows accessibility backend is the *test* backend, a fallback that does nothing
   useful for a screen reader (`GTK_A11Y=help` in the bundle: "accesskit - Disabled during GTK build, atspi - Not available on this
   platform, test, none").
2. The crash is a call through a NULL function pointer: `gtk_accessible_announce()` (we call it when a word is selected by
   keyboard and when a vocabulary word is saved) ends in `gtk_at_context_announce()`, which calls the `announce` vfunc of the
   context class **without a NULL check**; `GtkTestATContext` leaves it NULL. A GTK bug (same in `main`), triggered by our call.
3. **Fix (ours):** `PageArea::say` (`src/ui/page_area.rs`) announces only through a context of an allow-listed type
   (`GtkAtSpiContext`, `GtkAccessKitContext`; pure function `a11y::context_can_announce`) and does nothing when the backend is
   off. It also avoids `gtk4-rs`'s `at_context()`, which panics on NULL (`GTK_A11Y=none`). The same crash would have hit
   macOS (Homebrew's GTK has no AccessKit either); not verified there (no Mac used).
4. **Default stays off on Windows** (`GTK_A11Y=none`, `BOOKX_WIN_A11Y=1` or `GTK_A11Y` of the user switches it): with the test
   backend a screen reader sees nothing, so switching it on only costs work. Measured with UI Automation (section 4): the Bookx
   window has **0 descendants** with accessibility on or off; a classic dialog (`winver`) has 9.
5. **Real screen reader support needs a GTK built with `-Daccesskit=enabled`** (GTK >= 4.18, `accesskit-c`): AccessKit is
   GTK's UI Automation / NSAccessibility bridge. MSYS2's package does not enable it. See section 6.

## 2. Reproduction (before the fix)

Bundle of ports run 49163316862 (GTK 4.24.2), Windows 11 VM:

```bash
SCEN_ENV='BOOKX_WIN_A11Y=1' build-aux/winvm/vm.sh scenarios --only reader_select_notes_map,lookup_dict_vocab --show
# both: exit code 3221225477 (0xC0000005); the last line is the `handles:` output before `reader:ksel=word+`, resp. `vocab_dialog: saved`
```

(`SCEN_ENV='NAME=VALUE ...'` puts variables into the job that runs the runner; added to `vm.sh` for this.) The scenario
`a11y_backend_selection_vocab` is the short form: select two words by keyboard, save a vocabulary word, with `BOOKX_WIN_A11Y=1`.

## 3. Debugger and backtrace

No admin rights needed: the MSYS2 base archive (`msys2-base-x86_64-latest.sfx.exe`) unpacks to `C:\msys64`, then
`pacman -S mingw-w64-ucrt-x86_64-gdb` (the VM has internet; the same pacman gives GTK 4.24.2, the version of the bundle).
The runner starts a `.cmd` that wraps the app in gdb (batch mode, `run`, `bt`, `x/24a $rsp`, `thread apply all bt`):

```
#0  0x0000000000000000 in ?? ()
#1  0x00007ff9a2cf69e5 in ?? () from C:/bookx/Bookx/bin/libgtk-4-1.dll      gtk_at_context_announce
#2  0x00007ff6d4611817 in <bookx::ui::page_area::PageArea as gtk4::auto::accessible::AccessibleExt>::announce ()
#3  0x00007ff6d3df0291 in <bookx::ui::reader::Reader as ...SimpleComponent>::update ()      Input::KeySelect
#4  ... glib main loop ...
```

The same with `lookup_dict_vocab` ends in `Reader::vocab_say`. `rsp` held the return address into `libgtk-4-1.dll`, the
signature of a call through NULL. The DLL has no symbols (stripped), so frame 1 was identified from the source:
`gtk_accessible_announce` -> `gtk_at_context_announce` -> `GTK_AT_CONTEXT_GET_CLASS (self)->announce`, the only vfunc call in
that path; `gtkatspicontext.c` is the only place in 4.24.2 that assigns `announce` (plus AccessKit's).

Why Windows and not Linux: the page widget's context is **realized** on Windows (so `gtk_at_context_announce` does not return
early). On Linux/Broadway with `GTK_A11Y=test` the widget's context stays unrealized, so the Bookx scenarios do not crash there.
A toplevel's context is realized: `docs/gtk-announce-repro.py` (plain GTK, `GTK_A11Y=test`) segfaults on Linux too.

## 4. Evidence: what a screen reader sees

`build-aux/winvm/uia-dump.ps1` starts Bookx and dumps the UI Automation tree of its window (System.Windows.Automation):

| Run | Result |
|---|---|
| Bookx, default (`GTK_A11Y=none`) | 1 top-level element `Window 'Bookx' class='gdkSurfaceToplevel'`, **0 descendants** |
| Bookx, `BOOKX_WIN_A11Y=1` (GTK test backend) | the same: **0 descendants** |
| `winver.exe` (control, to prove the script sees children) | 1 window, 9 descendants |

So Narrator and NVDA only get the window handle and its title. This did not change with the fix, and cannot change without
a UI Automation provider in GTK.

## 5. Tests

- `a11y::tests::only_contexts_that_implement_announce_are_asked_to` (pure part).
- Windows VM scenario `a11y_backend_selection_vocab` (`build-aux/ports-scenarios/`): crashed with 0xC0000005 before the fix, passes after.
- Linux Broadway scenarios `a11y_backend_test_select_vocab` and `a11y_backend_none_select_vocab` (`GTK_A11Y=test` / `none`): the
  same actions, no crash (they pass without the fix too, see above; they guard the `GTK_A11Y=none` path, where the bindings' `at_context()` would panic).

## 6. What is left, and how to test accessibility on Windows

- **Real support**: build GTK with AccessKit for the bundle. GTK's meson option is `-Daccesskit=enabled`; it needs
  `accesskit-c` (0.18 for GTK 4.22/4.24; MSYS2 has no such package, so it has to be built from source in CI, a Rust cdylib),
  or ask MSYS2 to enable it (`mingw-w64-gtk4` PKGBUILD). Then the default would be `GTK_A11Y=accesskit` (GTK picks AccessKit
  by itself when it is the only real backend), and `PageArea`'s `GtkAccessibleText` would be exercised by UIA for the first time.
  Unknown until tried: AccessKit's text support for a custom `GtkAccessibleText`, our `Document` role, the reader's caret and selection.
- **Recipe to test it**: put the bundle in the VM (`vm.sh setup`), run `uia-dump.ps1 -A11y 1` (expect descendants: library list,
  buttons with names), then start Narrator (`narrator.exe`, Win+Ctrl+Enter) and look at its caption / Narrator Home, or Inspect.exe
  (Windows SDK) on the window; the VM's virtual sound device carries the speech but nobody hears it. A person with NVDA on a real PC is
  still needed for judging the reading.
- **Not verified**: Narrator and NVDA themselves (nothing to read); macOS (the same fix applies, VoiceOver untried); whether
  other unchecked GTK vfuncs of the test context would crash (the complete scenario set ran with `BOOKX_WIN_A11Y=1`, section 7).

## 7. Full scenario run with accessibility on

Bundle of ports run 49214939820 (this branch), `SCEN_ENV='BOOKX_WIN_A11Y=1' vm.sh scenarios --audio --user`, all scenarios with
GTK's test backend on: 59 pass, 7 semi, 0 fail (after the new scenario's own expectation on `vocab_marks` was dropped: its
hook printed nothing there, the app had not crashed; the corrected scenario passes), 6 manual-only. Before the fix the two
scenarios `reader_select_notes_map` and `lookup_dict_vocab` died with 0xC0000005 in the same setting.

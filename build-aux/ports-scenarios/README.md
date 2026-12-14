# Port scenarios

Platform-neutral feature scenarios for the Windows and macOS bundles (and Linux): the same files run in the Windows VM
(`build-aux/winvm/`, [docs/port-windows-vm.md](../../docs/port-windows-vm.md)), can run on a macOS runner, and run on
a Linux desktop. They are **not** part of `build-aux/ui-tests.sh` (Broadway, Linux only); they test a *built bundle* with
the real GTK backend of its platform.

```bash
python3 build-aux/ports-scenarios/run.py --exe PATH/bookx --cli PATH/bookx-cli --work /some/dir --out /some/results
#   --list                 what there is (name, mode, title)
#   --only a,b             just these
#   --show                 print everything the programs said
#   --no-net               skip the scenarios that need the internet (also NET=0 style CI)
#   --audio                the machine has an audio output (a virtual one is fine)
#   --user                 the account has a non-ASCII name (scenario `user_profile`)
#   --ordered              the priority order of order.txt (core reading and library first)
#   --watch                a visible run (implies --ordered): a pause after each GUI step (--pause S, default 1.5),
#                          every wait stretched (--slow F), the scenario name on screen and a screenshot every four
#                          seconds into OUT/watch (Windows: build-aux/winvm/watch.ps1); `vm.sh watch` starts it
#   --wipe-profile         delete the per-user app folders before every scenario (disposable machines only: the
#                          `directories` crate ignores XDG_* on Windows and macOS, so scenarios are serial there)
```

Python 3.11+ and nothing else (`tomllib`). Exit code = number of failed scenarios; `results.json` in `--out` has every check.

## A scenario

One TOML file in `scenarios/`:

```toml
title = "what it shows"
mode  = "automated"          # automated | semi (a person looks at a screenshot) | manual-only (never run; `why` says why)
os    = ["windows"]          # default: all three
needs = ["net", "audio", "user", "python"]   # skipped when the runner was not told the machine has it
lib   = "{work}/awkward name/library"        # optional: library folder (or "default" = the app's own default)

[[step]]
gui    = "library:import={fix}/plain,wait:2500,read:1,wait:3500,reader:dump,wait:600,quit"  # BOOKX_DEV_SCRIPT
expect = ["^labels: 1 of \\d+"]        # regular expressions that must match the program's stdout+stderr
reject = ["panicked", "CRITICAL"]      # ... and must not
exit   = 0
files  = ["{shots}/x.png"]             # must exist (and not be empty)
```

Step kinds: `gui` (the app with a dev script; optional `args`, `env`, `timeout`), `cli` (bookx-cli arguments), `run` (any
program as an argv list), `open_with = [ProgID, file]` + `gui` (Windows: the registered "open" command line of a ProgID with
`%1` replaced, what a double click starts), `mkdir`, `copy = [src, dst]`, `write = [file, text]`, `sleep`, and checks
only (`http = [[url, regex], [url, regex, "POST", body]]`, `files`, `files_absent`, `file_contains = [[file, regex]]`).
`fullshot = FILE` (Windows) takes a screenshot of the whole screen: the real window with its frame
(`build-aux/winvm/screenshot.ps1`; the `screens` scenario uses it for the wiki pictures; `{tag}` is `$PORTS_TAG`, the
display scale of the run). `env = {NAME = "@unset"}` removes a variable the runner sets by default; every scenario starts
with `BOOKX_NO_FORWARD=1` so a second instance on purpose does not hand its work to the first (Windows single instance,
`src/single_instance.rs`); `file_rejects = [[file, regex]]` fails when the file matches. `watch = false` in a scenario
file keeps `--watch` from adding pauses to its dev scripts.
`background = "name"` starts a program and goes on (`settle` seconds); a later step `kill = "name"` ends it hard
(`taskkill /F` on Windows, SIGKILL elsewhere) or `wait = "name"` waits for it; `expect` on those steps is matched
against the background program's output.

Placeholders: `{exe}` `{cli}` `{work}` (this scenario's folder) `{lib}` `{fix}` (the sample books) `{shots}` (screenshots) `{bundle}`
(the folder above `bin/`) `{py}` `{ports}` `{port:FILE}` (the port a server wrote to FILE). Paths always use `/`.

Rules that keep them portable: a dev command that prints something needs a `wait:` before `quit`/`close:` (commands run
asynchronously); never assume font-dependent numbers (page counts: `\d+`); a scenario starts from an empty library and an
empty profile; no scenario relies on another.

## Fixtures

`fixtures.py` writes the sample books (EPUB, FB2, CBZ, MOBI and KEPUB via `bookx-cli convert`, WAV audiobook folder, an
EPUB with a footnote, picture and nested contents, the issue 120 style book, books with Unicode and Windows device names,
an EPUB with entries that differ only in case). Each book is in a folder of its own because `library:import=` takes
folders.

## Adding one

Copy a similar file, change the dev script and the checks, run it with `--only NAME --show`, tighten the regular
expressions to what the output really says. Add it to the table in docs/port-windows-vm.md.

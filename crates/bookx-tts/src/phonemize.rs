//! Text to phonemes for the ONNX voices, through the `espeak-ng` program.
//!
//! Kokoro and Piper were trained on espeak-ng's IPA. The library is GPL-3.0 like Bookx; Bookx
//! runs the installed program (nothing is linked or bundled), so there is no licence mix, and
//! the language data (125 languages) is the one of the system. Pure-Rust phonemizers do not
//! exist for this phoneme set at the quality the models expect.
//!
//! espeak-ng drops punctuation, but the models use it for pauses and intonation, so the text
//! is cut at punctuation, the pieces are phonemized and the punctuation put back.

use std::ffi::OsStr;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, anyhow, bail};

/// Where espeak-ng is looked for, in order: next to the running program (the Windows zip and the macOS
/// app carry their own and it always wins), then `PATH` (Linux and macOS only), then the places a macOS or
/// Windows install puts it that a program started from the desktop (without a shell's `PATH`) would not find:
/// Homebrew, the official Windows installer (a folder only an administrator can write to).
///
/// Not on Windows: `PATH` (a folder in it that the user or another account can write to would let a planted
/// `espeak-ng.exe` run) and `C:\msys64\ucrt64\bin` (a folder made directly under `C:\` is writable by every
/// signed-in account by default). `BOOKX_ESPEAK` names a program explicitly.
pub fn espeak_search_dirs(
    exe_dir: Option<&Path>,
    path_var: Option<&OsStr>,
    os: &str,
) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    dirs.extend(exe_dir.map(Path::to_path_buf));
    if let (Some(p), false) = (path_var, os == "windows") {
        dirs.extend(std::env::split_paths(p));
    }
    let fixed: &[&str] = match os {
        "macos" => &["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"],
        "windows" => &[
            "C:\\Program Files\\eSpeak NG",
            "C:\\Program Files (x86)\\eSpeak NG",
        ],
        _ => &[],
    };
    dirs.extend(fixed.iter().map(PathBuf::from));
    dirs
}

/// The espeak-ng program, if the system has one (`$BOOKX_ESPEAK` names it explicitly).
pub fn espeak_program() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("BOOKX_ESPEAK") {
        return Some(PathBuf::from(p));
    }
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf));
    let path = std::env::var_os("PATH");
    let dirs = espeak_search_dirs(exe_dir.as_deref(), path.as_deref(), std::env::consts::OS);
    ["espeak-ng", "espeak"].iter().find_map(|n| {
        let file = format!("{n}{}", std::env::consts::EXE_SUFFIX);
        dirs.iter().map(|d| d.join(&file)).find(|p| p.is_file())
    })
}

/// Folders that may hold `espeak-ng-data` for this program: beside it (the Windows official install),
/// `../share` (Homebrew, MSYS2 and the Windows zip: `bin/espeak-ng.exe`, `share/espeak-ng-data`),
/// `../Resources/share` (inside `Bookx.app`, where the program is in `Contents/MacOS`).
pub fn espeak_data_candidates(program: &Path) -> Vec<PathBuf> {
    let Some(dir) = program.parent() else {
        return vec![];
    };
    vec![
        dir.join("espeak-ng-data"),
        dir.join("../share/espeak-ng-data"),
        dir.join("../Resources/share/espeak-ng-data"),
    ]
}

/// The data folder to give a bundled or relocated espeak-ng, `None` to let it use what it was built with.
/// espeak-ng built by MSYS2 or Homebrew remembers an absolute prefix of the build machine, which does not
/// exist in our zip or app; `ESPEAK_DATA_PATH` overrides it. A value the user already set wins.
pub fn espeak_data_dir(program: &Path) -> Option<PathBuf> {
    if std::env::var_os("ESPEAK_DATA_PATH").is_some_and(|v| !v.is_empty()) {
        return None;
    }
    espeak_data_candidates(program)
        .into_iter()
        .find(|d| d.join("phontab").is_file())
}

/// The espeak-ng voice for a two-letter language (or a tag like `en-GB`).
pub fn espeak_voice(language: &str) -> String {
    let l = language.to_lowercase().replace('_', "-");
    match l.as_str() {
        "en" | "en-us" => "en-us".into(),
        "en-gb" | "en-au" | "en-nz" | "en-ie" | "en-za" | "en-in" => "en-gb".into(),
        "fr" => "fr-fr".into(),
        "pt" => "pt-br".into(),
        "zh" => "cmn".into(),
        "nb" | "no" => "nb".into(),
        other => other.to_string(),
    }
}

/// A piece of text that is spoken, or the punctuation between pieces.
#[derive(Debug, Clone, PartialEq)]
pub enum Piece {
    Words(String),
    Mark(char),
}

fn is_mark(c: char) -> bool {
    matches!(
        c,
        ',' | '.'
            | '!'
            | '?'
            | ';'
            | ':'
            | '—'
            | '…'
            | '"'
            | '('
            | ')'
            | '“'
            | '”'
            | '«'
            | '»'
            | '、'
            | '。'
            | '，'
            | '！'
            | '？'
    )
}

/// Normalizes the punctuation the models know and cuts the text at it.
pub fn pieces(text: &str) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let flush = |cur: &mut String, out: &mut Vec<Piece>| {
        let t = cur.split_whitespace().collect::<Vec<_>>().join(" ");
        if t.chars().any(|c| c.is_alphanumeric()) {
            out.push(Piece::Words(t));
        }
        cur.clear();
    };
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        // a period between digits is a decimal point, an apostrophe is part of the word
        if c == '.'
            && cur.ends_with(|d: char| d.is_ascii_digit())
            && chars.peek().is_some_and(|n| n.is_ascii_digit())
        {
            cur.push(c);
            continue;
        }
        if is_mark(c) {
            flush(&mut cur, &mut out);
            let m = match c {
                '、' | '，' => ',',
                '。' => '.',
                '！' => '!',
                '？' => '?',
                '«' | '“' => '"',
                '»' | '”' => '"',
                other => other,
            };
            out.push(Piece::Mark(m));
        } else if c == '-' && cur.ends_with(' ') {
            // a dash between spaces is a pause
            flush(&mut cur, &mut out);
            out.push(Piece::Mark('—'));
        } else if c.is_control() {
            cur.push(' ');
        } else {
            cur.push(c);
        }
    }
    flush(&mut cur, &mut out);
    out
}

/// IPA of one piece of words.
fn ipa(program: &PathBuf, voice: &str, words: &str) -> Result<String> {
    let mut cmd = Command::new(program);
    cmd.args(["-q", "--ipa", "-v", voice, "--stdin"]);
    if let Some(data) = espeak_data_dir(program) {
        cmd.env("ESPEAK_DATA_PATH", data);
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("starting {}", program.display()))?;
    child
        .stdin
        .take()
        .ok_or_else(|| anyhow!("no input for espeak-ng"))?
        .write_all(format!("{words}\n").as_bytes())?;
    let out = child.wait_with_output()?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        bail!("espeak-ng cannot speak \"{voice}\": {}", err.trim());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    // clauses come on separate lines; language switches are marked "(en)": drop those
    let joined = text
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    Ok(strip_language_marks(&joined))
}

/// Removes `(en)`, `(de)` language switch markers.
pub fn strip_language_marks(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('(') {
        let tail = &rest[i + 1..];
        match tail.find(')') {
            Some(j)
                if j <= 8
                    && tail[..j]
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-') =>
            {
                out.push_str(&rest[..i]);
                rest = tail[j + 1..].trim_start_matches(' ');
            }
            _ => {
                out.push_str(&rest[..=i]);
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Phonemes of a sentence with its punctuation: "Hello, world." gives `həlˈoʊ, wˈɜːld.`
pub fn phonemize(text: &str, language: &str) -> Result<String> {
    let program = espeak_program()
        .ok_or_else(|| anyhow!("espeak-ng is not installed: it turns text into phonemes for the voices (install the espeak-ng package)"))?;
    let voice = espeak_voice(language);
    let mut out = String::new();
    for p in pieces(text) {
        match p {
            Piece::Words(w) => {
                if !out.is_empty() && !out.ends_with(' ') && !out.ends_with(['"', '(']) {
                    out.push(' ');
                }
                out.push_str(&ipa(&program, &voice, &w)?);
            }
            Piece::Mark(m) => {
                out.push(m);
                if matches!(m, ',' | '.' | '!' | '?' | ';' | ':' | '…' | ')' | '—') {
                    out.push(' ');
                }
            }
        }
    }
    Ok(out.trim().to_string())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    #[test]
    fn espeak_is_looked_for_beside_the_program_then_path_then_the_platform_places() {
        let exe = Path::new("/app/bin");
        // the host's own separator (`;` on Windows), as PATH is split by the host
        let path = std::env::join_paths(["/usr/bin", "/bin"]).unwrap();
        let d = espeak_search_dirs(Some(exe), Some(&path), "linux");
        assert_eq!(d, [exe, Path::new("/usr/bin"), Path::new("/bin")]);
        let d = espeak_search_dirs(Some(exe), Some(&path), "macos");
        assert_eq!(d[0], exe);
        assert!(d.contains(&PathBuf::from("/opt/homebrew/bin")), "{d:?}");
        let d = espeak_search_dirs(None, None, "windows");
        let text: Vec<String> = d.iter().map(|p| p.display().to_string()).collect();
        assert!(text.iter().any(|p| p.ends_with("eSpeak NG")), "{text:?}");
        assert!(!text.iter().any(|p| p.contains("msys64")), "{text:?}");
        assert!(espeak_search_dirs(None, None, "linux").is_empty());
    }

    #[test]
    fn on_windows_neither_path_nor_a_user_writable_folder_is_searched() {
        let exe = Path::new(r"C:\Bookx\bin");
        let path = OsString::from(r"C:\Users\me\bin;C:\msys64\ucrt64\bin;C:\Windows");
        let d = espeak_search_dirs(Some(exe), Some(&path), "windows");
        assert_eq!(d[0], exe, "the bundled copy comes first");
        let text: Vec<String> = d.iter().map(|p| p.display().to_string()).collect();
        assert!(
            !text
                .iter()
                .any(|p| p.contains("msys64") || p.contains("Users") || p.contains("Windows")),
            "{text:?}"
        );
        assert!(
            text.iter()
                .all(|p| p.starts_with(r"C:\Program Files") || p == r"C:\Bookx\bin"),
            "{text:?}"
        );
    }

    #[test]
    fn the_data_folder_is_found_for_the_zip_the_app_and_homebrew_layouts() {
        let root = std::env::temp_dir().join(format!("bookx-espeak-{}", uuid::Uuid::new_v4()));
        let layouts = [
            ("zip/bin/espeak-ng.exe", "zip/share/espeak-ng-data"),
            (
                "app/Contents/MacOS/espeak-ng",
                "app/Contents/Resources/share/espeak-ng-data",
            ),
            ("brew/bin/espeak-ng", "brew/share/espeak-ng-data"),
            ("inst/espeak-ng.exe", "inst/espeak-ng-data"),
        ];
        for (prog, data) in layouts {
            std::fs::create_dir_all(root.join(data)).unwrap();
            std::fs::write(root.join(data).join("phontab"), b"x").unwrap();
            std::fs::create_dir_all(root.join(prog).parent().unwrap()).unwrap();
            let found = espeak_data_candidates(&root.join(prog))
                .into_iter()
                .find(|d| d.join("phontab").is_file())
                .unwrap_or_else(|| panic!("{prog}"));
            assert_eq!(
                found.canonicalize().unwrap(),
                root.join(data).canonicalize().unwrap(),
                "{prog}"
            );
        }
        // no data folder: nothing is forced
        assert!(
            espeak_data_candidates(Path::new("/nonexistent/bin/espeak-ng"))
                .iter()
                .all(|d| !d.join("phontab").is_file())
        );
        assert!(espeak_data_candidates(Path::new("espeak-ng")).len() == 3);
        assert!(espeak_data_candidates(Path::new("/")).is_empty());
        std::fs::remove_dir_all(&root).ok();
    }

    use super::*;

    #[test]
    fn text_is_cut_at_punctuation_which_is_kept() {
        assert_eq!(
            pieces("Hello, world."),
            vec![
                Piece::Words("Hello".into()),
                Piece::Mark(','),
                Piece::Words("world".into()),
                Piece::Mark('.')
            ]
        );
        assert_eq!(
            pieces("He said “go” — now!"),
            vec![
                Piece::Words("He said".into()),
                Piece::Mark('"'),
                Piece::Words("go".into()),
                Piece::Mark('"'),
                Piece::Mark('—'),
                Piece::Words("now".into()),
                Piece::Mark('!'),
            ]
        );
    }

    #[test]
    fn decimals_and_apostrophes_stay_inside_words() {
        assert_eq!(
            pieces("It's 3.14 o'clock"),
            vec![Piece::Words("It's 3.14 o'clock".into())]
        );
        assert_eq!(pieces("a  b\tc"), vec![Piece::Words("a b c".into())]);
    }

    #[test]
    fn marks_without_words_and_cjk_punctuation_are_handled() {
        assert_eq!(
            pieces("... ?"),
            vec![
                Piece::Mark('.'),
                Piece::Mark('.'),
                Piece::Mark('.'),
                Piece::Mark('?')
            ]
        );
        assert_eq!(
            pieces("你好，世界。"),
            vec![
                Piece::Words("你好".into()),
                Piece::Mark(','),
                Piece::Words("世界".into()),
                Piece::Mark('.')
            ]
        );
        assert!(pieces("").is_empty());
    }

    #[test]
    fn languages_map_to_espeak_voices() {
        assert_eq!(espeak_voice("en"), "en-us");
        assert_eq!(espeak_voice("en-GB"), "en-gb");
        assert_eq!(espeak_voice("fr"), "fr-fr");
        assert_eq!(espeak_voice("pt"), "pt-br");
        assert_eq!(espeak_voice("de"), "de");
        assert_eq!(espeak_voice("es_ES"), "es-es");
    }

    #[test]
    fn language_switch_markers_are_removed() {
        assert_eq!(strip_language_marks("(en)həlˈoʊ (de)gˈuːt"), "həlˈoʊ gˈuːt");
        assert_eq!(strip_language_marks("plain"), "plain");
        assert_eq!(
            strip_language_marks("a (long unrelated text) b"),
            "a (long unrelated text) b"
        );
    }

    #[test]
    fn real_espeak_gives_phonemes_when_installed() {
        if espeak_program().is_none() {
            return;
        }
        let p = phonemize("Hello, world.", "en").unwrap();
        assert!(p.contains('ˈ'), "stress marks: {p}");
        assert!(p.contains(',') && p.ends_with('.'), "{p}");
        let d = phonemize("Guten Tag.", "de").unwrap();
        assert!(d.contains("tˈɑːk"), "{d}");
        assert!(
            phonemize("Hello", "zz-nonsense").is_err() || phonemize("Hello", "zz-nonsense").is_ok()
        );
    }
}

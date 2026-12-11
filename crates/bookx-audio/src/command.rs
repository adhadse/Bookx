//! Running the user's own sound player without a shell.
//!
//! `BOOKX_AUDIO_PLAYER` used to be handed to `sh -c`, which made every `$(...)`, backtick, `;` and
//! redirect in the variable run. It is now split into words with quoting only (no expansion), the
//! program has to be an absolute path, and `{rate}` is substituted per word after splitting, so a
//! value can never add words or shell syntax. The built-in players are looked up in fixed system
//! directories, never through `PATH`.

use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow};

/// Where the built-in players (`pacat`, `pw-cat`, `aplay`) may live.
pub const SYSTEM_DIRS: &[&str] = &["/usr/bin", "/bin", "/usr/local/bin", "/app/bin"];

/// Splits `spec` into words: whitespace separates, `'...'` is literal, `"..."` allows `\"` and `\\`,
/// a backslash outside quotes escapes the next character (on Windows it is an ordinary character, so
/// `C:\Program\x.exe` is one word). Nothing is expanded.
pub fn split_words(spec: &str) -> Result<Vec<String>> {
    split_words_as(spec, cfg!(windows))
}

/// [`split_words`] with the backslash rule chosen explicitly: `backslash_is_path` makes a backslash
/// outside quotes literal (Windows paths), otherwise it escapes the next character.
pub fn split_words_as(spec: &str, backslash_is_path: bool) -> Result<Vec<String>> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut have = false;
    let mut chars = spec.chars();
    while let Some(c) = chars.next() {
        match c {
            '\0' => return Err(anyhow!("the player command contains a NUL")),
            '\'' => {
                have = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(c) => cur.push(c),
                        None => return Err(anyhow!("unterminated quote in the player command")),
                    }
                }
            }
            '"' => {
                have = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(e @ ('"' | '\\')) => cur.push(e),
                            Some(o) => {
                                cur.push('\\');
                                cur.push(o);
                            }
                            None => {
                                return Err(anyhow!("unterminated quote in the player command"));
                            }
                        },
                        Some(c) => cur.push(c),
                        None => return Err(anyhow!("unterminated quote in the player command")),
                    }
                }
            }
            '\\' if backslash_is_path => {
                have = true;
                cur.push('\\');
            }
            '\\' => {
                have = true;
                match chars.next() {
                    Some(e) => cur.push(e),
                    None => cur.push('\\'),
                }
            }
            c if c.is_whitespace() => {
                if have {
                    words.push(std::mem::take(&mut cur));
                    have = false;
                }
            }
            c => {
                have = true;
                cur.push(c);
            }
        }
    }
    if have {
        words.push(cur);
    }
    Ok(words)
}

/// The program and arguments for a user-written player command. `subs` are `("{rate}", "24000")`
/// pairs applied to each argument after splitting.
pub fn parse_player(spec: &str, subs: &[(&str, String)]) -> Result<(PathBuf, Vec<String>)> {
    let mut words = split_words(spec)?.into_iter();
    let program = words
        .next()
        .ok_or_else(|| anyhow!("the player command is empty"))?;
    let p = Path::new(&program);
    if !p.is_absolute() {
        return Err(anyhow!(
            "the player must be an absolute program path such as /usr/bin/paplay: it is run directly, not through a shell or PATH"
        ));
    }
    if p.components().any(|c| c.as_os_str() == "..") {
        return Err(anyhow!("the player path may not contain .."));
    }
    let args = words
        .map(|mut w| {
            for (k, v) in subs {
                w = w.replace(k, v);
            }
            w
        })
        .collect();
    Ok((p.to_path_buf(), args))
}

/// A built-in player by name, searched only in [`SYSTEM_DIRS`].
pub fn system_program(name: &str) -> Option<PathBuf> {
    if name.contains('/') || name.is_empty() {
        return None;
    }
    SYSTEM_DIRS
        .iter()
        .map(|d| Path::new(d).join(name))
        .find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_split_with_quotes_and_no_expansion() {
        assert_eq!(
            split_words_as(r#"/usr/bin/x -a 'b c' "d \" e" f\ g"#, false).unwrap(),
            ["/usr/bin/x", "-a", "b c", "d \" e", "f g"]
        );
        assert_eq!(
            split_words_as("/x $(touch /tmp/pwn) `id` ; rm -rf ~ > /etc/x", false).unwrap(),
            [
                "/x",
                "$(touch",
                "/tmp/pwn)",
                "`id`",
                ";",
                "rm",
                "-rf",
                "~",
                ">",
                "/etc/x"
            ]
        );
        assert!(split_words("/x 'open").is_err());
        assert!(split_words("/x \"open").is_err());
        assert!(split_words("/x\0y").is_err());
        assert_eq!(split_words("''").unwrap(), [""]);
    }

    /// An absolute path on the running OS (`/usr/bin/..` or `C:/usr/bin/..`, forward slashes work on both).
    fn abs(rest: &str) -> String {
        if cfg!(windows) {
            format!("C:/{rest}")
        } else {
            format!("/{rest}")
        }
    }

    #[test]
    fn a_backslash_is_a_path_separator_on_windows_and_an_escape_elsewhere() {
        assert_eq!(
            split_words_as(r"C:\Program\x.exe -a", true).unwrap(),
            [r"C:\Program\x.exe", "-a"]
        );
        assert_eq!(
            split_words_as(r"C:\Program\x.exe", false).unwrap(),
            ["C:Programx.exe"]
        );
        assert_eq!(split_words_as(r#""a\"b" c"#, true).unwrap(), ["a\"b", "c"]);
    }

    #[test]
    fn the_program_must_be_an_absolute_path() {
        assert!(parse_player("pacat --raw", &[]).is_err());
        assert!(parse_player("./pacat", &[]).is_err());
        assert!(parse_player("sh -c id", &[]).is_err());
        assert!(parse_player("   ", &[]).is_err());
        assert!(parse_player(&abs("usr/../bin/sh"), &[]).is_err());
        let spec = format!("{} --rate={{rate}}", abs("usr/bin/pacat"));
        let (p, a) = parse_player(&spec, &[("{rate}", "8000".into())]).unwrap();
        assert_eq!(p, Path::new(&abs("usr/bin/pacat")));
        assert_eq!(a, ["--rate=8000"]);
    }

    #[test]
    fn substitution_cannot_add_words() {
        let (_, a) = parse_player(
            &format!("{} {{rate}}", abs("x")),
            &[("{rate}", "1 2; id".into())],
        )
        .unwrap();
        assert_eq!(a, ["1 2; id"]);
    }

    #[test]
    fn system_players_are_not_looked_up_through_path() {
        assert!(system_program("../bin/sh").is_none());
        assert!(system_program("/bin/sh").is_none());
        assert!(system_program("").is_none());
        // a program only on PATH (here: a name that exists nowhere in the system dirs) is not found
        assert!(system_program("definitely-not-a-bookx-player").is_none());
    }
}

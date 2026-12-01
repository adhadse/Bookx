//! `bookx-cli abs tokens`: the logins of the apps of the Audiobookshelf-compatible server, listed and ended from the
//! command line (the same list the app shows under *Accounts and apps*). A token's secret is never shown: only its id,
//! account, kind, what the app called itself, and when it was made, last used and expires.

use std::io::Write;
use std::path::Path;

use anyhow::{Result, bail};
use bookx_core::contracts::{TokenKind, TokenRecord, TokenState, TokenStore};
use clap::Subcommand;
use serde_json::json;

#[derive(Subcommand, Debug)]
pub enum AbsCmd {
    /// The logins of the apps
    #[command(subcommand)]
    Tokens(TokensCmd),
}

#[derive(Subcommand, Debug)]
pub enum TokensCmd {
    /// List the live logins (access, refresh and never-expiring tokens), newest first
    List {
        /// Only this account
        #[arg(long)]
        user: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// End a login: one token (`revoke ID`), every login of an account (`--user NAME`) or all of them (`--all`)
    Revoke {
        /// The id shown by `list` (a login is a family of tokens: `revoke FAMILY` ends all of them)
        id: Option<String>,
        #[arg(long, conflicts_with_all = ["id", "all"])]
        user: Option<String>,
        #[arg(long, conflicts_with = "id")]
        all: bool,
    },
}

fn time(ms: i64) -> String {
    if ms <= 0 {
        return "-".into();
    }
    chrono::DateTime::from_timestamp_millis(ms)
        .map_or_else(|| "?".into(), |t| t.format("%Y-%m-%d %H:%M").to_string())
}

fn row_json(t: &TokenRecord) -> serde_json::Value {
    json!({
        "id": t.id, "user": t.user, "kind": t.kind.as_str(), "device": t.device,
        "created_ms": t.created_ms, "last_used_ms": t.last_used_ms, "expires_ms": t.expires_ms
    })
}

/// The family part of a token id (`family/n`), or the whole id.
fn family(id: &str) -> &str {
    id.split('/').next().unwrap_or(id)
}

pub fn run(cmd: AbsCmd, root: &Path, out: &mut dyn Write) -> Result<i32> {
    if !bookx_store::has_library(root) {
        bail!(
            "no library at {} (add books first, or pass --library)",
            root.display()
        );
    }
    let store = bookx_store::open_library(root)?.store;
    let AbsCmd::Tokens(cmd) = cmd;
    match cmd {
        TokensCmd::List { user, json } => {
            let list = store.list(user.as_deref());
            if json {
                writeln!(
                    out,
                    "{}",
                    serde_json::to_string_pretty(&list.iter().map(row_json).collect::<Vec<_>>())?
                )?;
            } else if list.is_empty() {
                writeln!(out, "No app is logged in.")?;
            } else {
                writeln!(
                    out,
                    "{:<28} {:<14} {:<9} {:<16} {:<16} {:<16} DEVICE",
                    "ID", "ACCOUNT", "KIND", "CREATED", "LAST USED", "EXPIRES"
                )?;
                for t in &list {
                    writeln!(
                        out,
                        "{:<28} {:<14} {:<9} {:<16} {:<16} {:<16} {}",
                        t.id,
                        t.user,
                        t.kind.as_str(),
                        time(t.created_ms),
                        time(t.last_used_ms),
                        if t.kind == TokenKind::Legacy {
                            "never".into()
                        } else {
                            time(t.expires_ms)
                        },
                        t.device
                    )?;
                }
            }
            Ok(0)
        }
        TokensCmd::Revoke { id, user, all } => {
            let n = match (id, user, all) {
                (Some(id), None, false) => {
                    if id.contains('/') {
                        let live = store.list(None).iter().any(|t| t.id == id);
                        usize::from(live && store.set_state(&id, TokenState::Revoked)?)
                    } else {
                        store.revoke_family(family(&id))?
                    }
                }
                (None, Some(u), false) => store.revoke_user(&u)?,
                (None, None, true) => {
                    let mut users: Vec<String> =
                        store.list(None).into_iter().map(|t| t.user).collect();
                    users.sort();
                    users.dedup();
                    let mut n = 0;
                    for u in users {
                        n += store.revoke_user(&u)?;
                    }
                    n
                }
                _ => bail!("say what to end: a token id, --user NAME or --all"),
            };
            if n == 0 {
                writeln!(out, "Nothing was ended: no such live login.")?;
                return Ok(1);
            }
            writeln!(out, "Ended {n} token{}.", if n == 1 { "" } else { "s" })?;
            Ok(0)
        }
    }
}

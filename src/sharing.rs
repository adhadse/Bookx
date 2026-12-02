//! Sharing the library over the network (roadmap P4/P10/P12): OPDS catalogue, a small web page
//! and KOReader progress sync, served by `bookx-serve`. No GTK in here, so it is unit tested.

use crate::i18n::tr;
use crate::i18n::trf;
use std::net::UdpSocket;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Result, bail};
use bookx_serve::kosync::{JsonFileStore, KoSync};
use bookx_serve::server::{LibraryProvider, LibrarySnapshot, ServerConfig, User};
use serde::{Deserialize, Serialize};

/// Shortest password accepted when other devices may connect.
pub const MIN_PASSWORD: usize = 6;
/// Name used for the single sharing account.
pub const USER: &str = "bookx";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShareSettings {
    pub port: u16,
    /// Let other devices on the network connect (otherwise only this computer can).
    pub lan: bool,
    pub password: String,
    /// Also serve KOReader's progress-sync endpoints.
    pub kosync: bool,
    /// Also take highlights, notes and bookmarks from the Bookx plugin of KOReader (on by default;
    /// it only matters while the server runs with `kosync`, because it uses the same accounts).
    pub annotations: bool,
    /// While reading, offer to jump when an e-reader reports a position further along (on by
    /// default). Nothing ever moves the page by itself.
    pub offer_jump: bool,
    /// The Bookx plugin was copied to a KOReader device or folder from the Sync page.
    pub plugin_copied: bool,
    /// Serve HTTPS instead of HTTP.
    pub https: bool,
    /// PEM certificate chain for HTTPS; empty together with `key_file` means a self-signed
    /// certificate that Bookx makes (and keeps) itself.
    pub cert_file: String,
    /// PEM private key for HTTPS.
    pub key_file: String,
    /// The server was on when Bookx last ran: it is started again at launch. Set only by the
    /// switches (see [`ShareSettings::remember`]), never by a failed start or by closing the app.
    pub running: bool,
    /// Extra host names the server answers to, besides IP addresses, `localhost` and `.local`
    /// names (the public name behind a reverse proxy). Typed as a list, see
    /// [`bookx_serve::hostguard::parse_host_list`].
    pub allowed_hosts: String,
    /// Reverse proxies (addresses or networks) whose `X-Forwarded-For` is believed by the
    /// failed-login limit; see [`bookx_serve::net::parse_proxy_list`].
    pub trusted_proxies: String,
    /// The sub-path a reverse proxy publishes the server under, such as `/books`.
    pub public_prefix: String,
    /// The address people reach the server at through the proxy, such as `https://books.example.com`
    /// (scheme and host, no path). Empty: derived from the first allowed host name when a trusted
    /// proxy is set. The windows and QR codes then show this address first.
    pub public_url: String,
    /// Extra logins of the library server with the collections each may see (the settings file
    /// holds the Argon2id hash, never the password). No screen edits them yet.
    pub accounts: Vec<SharedAccount>,
    /// Collections (tags) a visitor without a login may read; empty means a login is always needed.
    pub guest_collections: Vec<String>,
    /// Also speak the Audiobookshelf-compatible API, so Audiobookshelf apps can use the audiobooks.
    pub abs: bool,
    /// Accounts (`bookx` and the names of `accounts`) that may get a token that never expires, for apps
    /// that cannot refresh a login.
    pub abs_legacy: Vec<String>,
    /// Also show the audiobooks that are linked to an e-book (not only the imported ones), with the e-book, and
    /// let the reader's place and the listening place follow each other.
    pub abs_linked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedAccount {
    pub name: String,
    pub hash: String,
    pub collections: Vec<String>,
}

impl Default for ShareSettings {
    fn default() -> Self {
        Self {
            port: 8080,
            lan: false,
            password: String::new(),
            kosync: false,
            annotations: true,
            offer_jump: true,
            plugin_copied: false,
            https: false,
            cert_file: String::new(),
            key_file: String::new(),
            running: false,
            allowed_hosts: String::new(),
            trusted_proxies: String::new(),
            public_prefix: String::new(),
            public_url: String::new(),
            accounts: Vec::new(),
            guest_collections: Vec::new(),
            abs: false,
            abs_legacy: Vec::new(),
            abs_linked: false,
        }
    }
}

impl ShareSettings {
    /// Why these settings cannot be used, if they cannot.
    pub fn problem(&self) -> Option<String> {
        if self.lan && self.password.chars().count() < MIN_PASSWORD {
            return Some(trf(
                "Set a password of at least {} characters before letting other devices connect.",
                &[&MIN_PASSWORD],
            ));
        }
        if self.lan && self.password.contains(':') {
            return Some(tr("The password must not contain a colon."));
        }
        if self.https && (self.cert_file.trim().is_empty() != self.key_file.trim().is_empty()) {
            return Some(tr(
                "Choose both a certificate file and a key file, or neither to use a self-signed certificate.",
            ));
        }
        if self.abs && !self.has_login() {
            return Some(tr(
                "Set a password (or add an account) before switching on the Audiobookshelf-compatible server.",
            ));
        }
        if let Some(p) = self.proxy_problem() {
            return Some(p);
        }
        None
    }

    /// Whether anybody can log in to the server (the library password, or an account).
    pub fn has_login(&self) -> bool {
        !self.password.is_empty() || self.accounts.iter().any(|a| !a.name.is_empty())
    }

    /// The names an Audiobookshelf app can log in with: `bookx` (the library password) and the accounts.
    pub fn abs_account_names(&self) -> Vec<String> {
        let mut v = Vec::new();
        if !self.password.is_empty() {
            v.push(USER.to_string());
        }
        for a in &self.accounts {
            if !a.name.is_empty() && !v.contains(&a.name) {
                v.push(a.name.clone());
            }
        }
        v
    }

    /// Whether `name` may get a token that never expires.
    pub fn abs_legacy_allowed(&self, name: &str) -> bool {
        self.abs_legacy.iter().any(|n| n == name)
    }

    /// Allows or forbids older apps' tokens for `name`; true when the setting changed.
    pub fn set_abs_legacy(&mut self, name: &str, allow: bool) -> bool {
        let has = self.abs_legacy_allowed(name);
        match (allow, has) {
            (true, false) => self.abs_legacy.push(name.to_string()),
            (false, true) => self.abs_legacy.retain(|n| n != name),
            _ => return false,
        }
        true
    }

    /// Why the reverse-proxy fields (host names, trusted proxies, sub-path) are not usable.
    pub fn proxy_problem(&self) -> Option<String> {
        if let Err(bad) = bookx_serve::hostguard::parse_host_list(&self.allowed_hosts) {
            return Some(trf(
                "“{}” is not a host name. Use names such as books.example.com, separated by commas.",
                &[&bad],
            ));
        }
        if let Err(bad) = bookx_serve::net::parse_proxy_list(&self.trusted_proxies) {
            return Some(trf(
                "“{}” is not an address of a proxy. Use an IP address or a network such as 10.0.0.0/8.",
                &[&bad],
            ));
        }
        if bookx_serve::server::clean_public_prefix(&self.public_prefix).is_none() {
            return Some(tr(
                "The sub-path must be a plain path such as /books (letters, digits, - and _), and not start with a name Bookx uses itself (bookx, opds, api, app, ...).",
            ));
        }
        if !self.public_url.trim().is_empty() && clean_public_url(&self.public_url).is_none() {
            return Some(trf(
                "“{}” is not a public address. Use the scheme and name only, such as https://books.example.com.",
                &[&self.public_url.trim()],
            ));
        }
        None
    }

    /// `https://books.example.com`: the address of the proxy as typed, or (with a trusted proxy and
    /// an allowed host name) the first host name over HTTPS. `None` when nothing says there is one.
    pub fn public_origin(&self) -> Option<String> {
        if let Some(o) = clean_public_url(&self.public_url) {
            return Some(o);
        }
        if self.trusted_proxies.trim().is_empty() {
            return None;
        }
        let host = bookx_serve::hostguard::parse_host_list(&self.allowed_hosts)
            .ok()?
            .into_iter()
            .next()?;
        let host = if host.contains(':') {
            format!("[{host}]")
        } else {
            host
        };
        Some(format!("https://{host}"))
    }

    /// The public address with the sub-path, no trailing slash: what other devices should type.
    pub fn public_base(&self) -> Option<String> {
        let origin = self.public_origin()?;
        let prefix =
            bookx_serve::server::clean_public_prefix(&self.public_prefix).unwrap_or_default();
        Some(format!("{origin}{prefix}"))
    }

    /// Notes what the user asked of the server, to be saved. Switching off is always remembered;
    /// switching on only once it started (`started`), so a busy port keeps the earlier wish and the
    /// next launch tries again. Returns whether the setting changed (the config needs saving).
    pub fn remember(&mut self, on: bool, started: bool) -> bool {
        let want = if on { started || self.running } else { false };
        let changed = self.running != want;
        self.running = want;
        changed
    }

    /// Whether the server is started again at launch.
    pub fn restore_at_launch(&self) -> bool {
        self.running && self.problem().is_none()
    }

    /// True when the certificate comes from files the user chose (otherwise Bookx makes one).
    pub fn own_certificate(&self) -> bool {
        !self.cert_file.trim().is_empty() && !self.key_file.trim().is_empty()
    }

    /// Address to bind: this computer only, or all interfaces.
    pub fn bind(&self) -> &'static str {
        if self.lan { "0.0.0.0" } else { "127.0.0.1" }
    }
}

/// A library provider for the server that follows the library database, so books added in the
/// app show up without restarting the server, and big libraries are not re-read per request.
pub fn provider(root: PathBuf) -> LibraryProvider {
    let watcher = bookx_store::CatalogWatcher::new(&root);
    Arc::new(move || LibrarySnapshot {
        root: root.clone(),
        books: watcher.books(),
    })
}

/// Builds the server configuration. `data_dir` holds the KOReader sync store.
pub fn server_config(
    settings: &ShareSettings,
    library: LibraryProvider,
    data_dir: &Path,
) -> Result<ServerConfig> {
    if let Some(p) = settings.problem() {
        bail!(p);
    }
    let mut cfg = ServerConfig::new(library);
    cfg.bind = settings.bind().to_string();
    cfg.port = settings.port;
    cfg.title = tr("Bookx Library");
    cfg.allowed_hosts.extend(
        bookx_serve::hostguard::parse_host_list(&settings.allowed_hosts).unwrap_or_default(),
    );
    // the name on the public address is a name of this server
    if let Some(o) = settings.public_origin() {
        if let Some(h) = url::Url::parse(&o)
            .ok()
            .and_then(|u| u.host_str().map(str::to_string))
        {
            cfg.allowed_hosts
                .extend(bookx_serve::hostguard::parse_host_list(&h).unwrap_or_default());
        }
    }
    cfg.limits.trusted_proxies =
        bookx_serve::net::parse_proxy_list(&settings.trusted_proxies).unwrap_or_default();
    cfg.public_prefix =
        bookx_serve::server::clean_public_prefix(&settings.public_prefix).unwrap_or_default();
    cfg.accounts = settings
        .accounts
        .iter()
        .filter(|a| bookx_serve::keyhash::is_hashed(&a.hash) && !a.name.is_empty())
        .map(|a| bookx_serve::accounts::Account {
            name: a.name.clone(),
            hash: a.hash.clone(),
            collections: a.collections.clone(),
        })
        .collect();
    if !settings.guest_collections.is_empty() {
        cfg.guest = Some(settings.guest_collections.clone());
    }
    if settings.lan || !settings.password.is_empty() {
        cfg.users = vec![User {
            name: USER.into(),
            password: settings.password.clone(),
        }];
    }
    if settings.https {
        cfg.tls = Some(tls_for(settings, data_dir)?);
    }
    if settings.kosync {
        let store = JsonFileStore::open(&data_dir.join("kosync.json"))?;
        let log = Arc::new(bookx_serve::activity::ActivityLog::open(&activity_path(
            data_dir,
        ))?);
        let ko = KoSync::new(Box::new(store), true).with_activity(log.clone());
        ko.on_change(Some(crate::sync_bus::server_listener()));
        cfg.kosync = Some(Arc::new(ko));
        if settings.annotations {
            let ann = bookx_serve::annotation_sync::AnnotationSync::open(
                &data_dir.join("koreader-annotations.json"),
            )?
            .with_activity(log);
            ann.on_change(Some(crate::sync_bus::server_listener()));
            cfg.annotations = Some(Arc::new(ann));
        }
    }
    Ok(cfg)
}

/// The file of the sync activity (devices that connected and what they sent).
pub fn activity_path(data_dir: &Path) -> PathBuf {
    data_dir.join("sync-activity.json")
}

/// Folder inside the data folder where the self-signed certificate is kept.
pub fn tls_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("tls")
}

/// Names the self-signed certificate is valid for: this computer's names and, when other devices
/// may connect, its LAN address.
fn certificate_names(settings: &ShareSettings) -> Vec<String> {
    let mut names = Vec::new();
    if let Ok(h) = std::env::var("HOSTNAME") {
        names.push(h);
    }
    if settings.lan {
        if let Some(ip) = lan_address() {
            names.push(ip.to_string());
        }
    }
    names
}

/// Makes a new self-signed certificate and key in the data folder (replacing an earlier one).
/// Returns the paths of the two files.
pub fn generate_certificate(
    settings: &ShareSettings,
    data_dir: &Path,
) -> Result<(PathBuf, PathBuf)> {
    bookx_serve::cert::write_self_signed(&tls_dir(data_dir), &certificate_names(settings))
}

/// The TLS configuration for `settings`: the chosen files, else the self-signed pair in the data
/// folder (made on first use, kept afterwards so clients that trusted it keep working).
pub fn tls_for(
    settings: &ShareSettings,
    data_dir: &Path,
) -> Result<Arc<bookx_serve::server::TlsConfig>> {
    if settings.own_certificate() {
        let (c, k) = (
            PathBuf::from(settings.cert_file.trim()),
            PathBuf::from(settings.key_file.trim()),
        );
        return bookx_serve::net::tls_config(&c, &k)
            .map_err(|e| anyhow::anyhow!("The certificate cannot be used: {e:#}"));
    }
    let dir = tls_dir(data_dir);
    let (c, k) = (
        dir.join(bookx_serve::cert::CERT_FILE),
        dir.join(bookx_serve::cert::KEY_FILE),
    );
    if c.is_file() && k.is_file() {
        if let Ok(cfg) = bookx_serve::net::tls_config(&c, &k) {
            return Ok(cfg);
        }
    }
    let (c, k) = generate_certificate(settings, data_dir)?;
    bookx_serve::net::tls_config(&c, &k)
}

/// Makes the Audiobookshelf-compatible API of the server: tokens and listening places live in the
/// library's database (a second connection of this process), the audiobooks follow the catalogue.
/// `audio_data` is where the scan cache of audiobooks is kept.
pub fn attach_abs(
    settings: &ShareSettings,
    root: &Path,
    audio_data: &Path,
) -> Result<Arc<bookx_serve::abs::AbsConfig>> {
    let store = Arc::new(bookx_store::SqliteStore::open(
        &bookx_store::library_db_path(root),
    )?);
    let secret = bookx_serve::abs::ids::load_or_create_secret(&root.join(".bookx-abs-secret"))
        .map_err(|e| anyhow::anyhow!("cannot keep the id secret in the library folder: {e}"))?;
    let mut abs = bookx_serve::abs::AbsConfig::new(store.clone(), secret);
    let names = settings.abs_account_names();
    abs.legacy_accounts = settings
        .abs_legacy
        .iter()
        .filter(|n| names.contains(n))
        .cloned()
        .collect();
    abs.listen = Some(store.clone());
    abs.playlists = Some(store.clone());
    abs.ebook_places = store;
    let watcher = Arc::new(bookx_store::CatalogWatcher::new(root));
    let (w_build, w_ver) = (watcher.clone(), watcher);
    let (lib_root, data) = (root.to_path_buf(), audio_data.to_path_buf());
    let linked = settings.abs_linked;
    let cache = Arc::new(bookx_audiobooks::abs_model::CatalogueCache::new(
        Box::new(move || {
            bookx_audiobooks::abs_model::catalogue_of(&lib_root, &w_build.books(), &data, !linked)
        }),
        Box::new(move || w_ver.version()),
        std::time::Duration::from_secs(30),
    ));
    abs.audio = Some(Arc::new(move || cache.get()));
    abs.on_request = Some(Arc::new(record_abs_request));
    Ok(Arc::new(abs))
}

/// What the diagnostic recorder keeps of a request of the Audiobookshelf-compatible API: the class of the
/// route and the status, never an id, a token, a title or an address. Logins, failures and rejected files
/// only: a page of a library is not worth a line.
/// Which requests the diagnostic recorder keeps: logins and refreshes, every refusal (401, 403) with its reason, failures of
/// the server, and files, downloads, sessions and covers that were not served. A page of the library is not worth a line.
pub fn abs_request_is_kept(class: &str, status: u16, why: &str) -> bool {
    matches!(class, "login" | "refresh")
        || status >= 500
        || status == 429
        || status == 401
        || status == 403
        || (matches!(class, "file" | "download" | "session" | "cover") && status >= 400)
        || !why.is_empty()
}

pub fn record_abs_request(class: &'static str, status: u16, why: &'static str) {
    if class == "login" {
        note_login((200..300).contains(&status));
    }
    if !abs_request_is_kept(class, status, why) {
        return;
    }
    let mut t = crate::trace::event(crate::trace::Area::Abs, class);
    t.num("http", u64::from(status));
    if !why.is_empty() {
        t.word("why", why);
    }
    match status {
        200..=399 => t.ok(),
        401 | 403 => t.fail_class(crate::trace::ErrorClass::Unauthorized),
        404 => t.fail_class(crate::trace::ErrorClass::Missing),
        _ => t.fail_class(crate::trace::ErrorClass::Status),
    }
}

/// What the *Password* row of the Audiobookshelf group says and offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasswordRow {
    pub subtitle: String,
    /// There is a password to show and copy.
    pub has_password: bool,
}

/// The state of the library password for the Audiobookshelf page: set, still to be made when the
/// server is switched on, or (cannot normally happen) missing while the server is on.
pub fn password_row(s: &ShareSettings, server_on: bool) -> PasswordRow {
    if !s.password.is_empty() {
        PasswordRow {
            subtitle: tr("The library password. Change it here or under Advanced."),
            has_password: true,
        }
    } else if server_on {
        PasswordRow {
            subtitle: tr("There is no library password yet: set one under Advanced."),
            has_password: false,
        }
    } else {
        PasswordRow {
            subtitle: tr("Bookx makes one when you switch the server on."),
            has_password: false,
        }
    }
}

/// The user names an app can log in with, as the two lines of the page: the one for the library
/// password (`bookx`, only when there is a password) and the other logins (library accounts).
pub fn login_names(s: &ShareSettings) -> (Option<String>, Vec<String>) {
    let main = (!s.password.is_empty()).then(|| USER.to_string());
    let others = s
        .abs_account_names()
        .into_iter()
        .filter(|n| n != USER)
        .collect();
    (main, others)
}

/// The result of asking the server for its own `/ping` through the address shown to the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PingCheck {
    /// It answered `{"success":true}`.
    Answers,
    /// It is there but did not answer like an Audiobookshelf server (this text is what it said).
    Odd(String),
    /// Nothing answered (the reason).
    Unreachable(String),
}

/// `GET /ping` of `base` (`http://host:port`). A server with HTTPS is only reached with TCP, its
/// certificate is not checked here. Blocks for at most `timeout`.
pub fn ping_check(base: &str, timeout: std::time::Duration) -> PingCheck {
    use std::io::{Read, Write};
    let (tls, rest) = match base.strip_prefix("https://") {
        Some(r) => (true, r),
        None => (false, base.strip_prefix("http://").unwrap_or(base)),
    };
    let hostport = rest.trim_end_matches('/');
    let Some(addr) = std::net::ToSocketAddrs::to_socket_addrs(&hostport)
        .ok()
        .and_then(|mut a| a.next())
    else {
        return PingCheck::Unreachable(tr("the address cannot be read"));
    };
    let addr = connect_target(
        addr,
        lan_override(std::env::var("BOOKX_LAN_ADDRESS").ok().as_deref()),
    );
    let mut s = match std::net::TcpStream::connect_timeout(&addr, timeout) {
        Ok(s) => s,
        Err(e) => return PingCheck::Unreachable(e.to_string()),
    };
    if tls {
        return PingCheck::Answers;
    }
    let _ = s.set_read_timeout(Some(timeout));
    let _ = s.set_write_timeout(Some(timeout));
    let host = hostport.to_string();
    if s.write_all(
        format!("GET /ping HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").as_bytes(),
    )
    .is_err()
    {
        return PingCheck::Unreachable(tr("it did not take the request"));
    }
    let mut buf = Vec::new();
    let _ = s.take(4096).read_to_end(&mut buf);
    let text = String::from_utf8_lossy(&buf);
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let status = head.split_whitespace().nth(1).unwrap_or("");
    if status == "200" && body.contains("\"success\":true") {
        PingCheck::Answers
    } else {
        PingCheck::Odd(format!("HTTP {status}"))
    }
}

/// The line the page shows for a [`PingCheck`].
pub fn ping_text(c: &PingCheck, base: &str) -> String {
    match c {
        PingCheck::Answers => trf(
            "The server answers at {}. An app on the same network can use this address.",
            &[&base],
        ),
        PingCheck::Odd(what) => trf(
            "Something answers at {} but not like the server ({}).",
            &[&base, what],
        ),
        PingCheck::Unreachable(why) => trf("Nothing answers at {}: {}.", &[&base, why]),
    }
}

/// `Some(message)` when the machine's firewall (firewalld, the default of Fedora) is running and does not list
/// the port: other devices then cannot connect although the server runs. Nothing is said when the firewall
/// cannot be asked (no firewalld, a Flatpak sandbox).
pub fn firewall_hint(port: u16) -> Option<String> {
    let cmd = std::path::Path::new("/usr/bin/firewall-cmd");
    if !cmd.is_file() {
        return None;
    }
    let run = |args: &[&str]| {
        std::process::Command::new(cmd)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .ok()
    };
    let state = run(&["--state"]).filter(|o| o.status.success())?;
    let running = String::from_utf8_lossy(&state.stdout).trim() == "running";
    let open = run(&[&format!("--query-port={port}/tcp")])
        .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "yes");
    firewall_message(running, open, port)
}

/// The decision of [`firewall_hint`], from what the firewall said.
pub fn firewall_message(running: bool, port_open: Option<bool>, port: u16) -> Option<String> {
    (running && port_open == Some(false)).then(|| {
        trf(
            "The firewall of this computer (firewalld) is on and does not list port {}: other devices may not connect. To allow it: sudo firewall-cmd --add-port={}/tcp (until the next restart) or add --permanent and reload.",
            &[&port, &port],
        )
    })
}

/// The last login an app tried (when and whether it worked), for the page: the first thing to look at when
/// an app cannot connect. Kept in memory only; no name, address or password.
static LAST_LOGIN: std::sync::Mutex<Option<(i64, bool)>> = std::sync::Mutex::new(None);

fn note_login(ok: bool) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
    *LAST_LOGIN.lock().unwrap_or_else(|e| e.into_inner()) = Some((now, ok));
}

pub fn last_login() -> Option<(i64, bool)> {
    *LAST_LOGIN.lock().unwrap_or_else(|e| e.into_inner())
}

/// "No app has tried to log in yet." / "An app logged in at 14:02." / "An app tried to log in at 14:02 and was refused:
/// the user name or the password is wrong."
pub fn last_login_text(l: Option<(i64, bool)>) -> String {
    use chrono::TimeZone;
    let Some((t, ok)) = l else {
        return tr("No app has tried to log in yet.");
    };
    let at = chrono::Local
        .timestamp_opt(t, 0)
        .single()
        .map(|d| d.format("%H:%M").to_string())
        .unwrap_or_default();
    if ok {
        trf("An app logged in at {}.", &[&at])
    } else {
        trf(
            "An app tried to log in at {} and was refused: the user name or the password is wrong.",
            &[&at],
        )
    }
}

/// The address to type into an Audiobookshelf app: the last address (the public one behind a proxy,
/// else the one on the local network); behind a sub-path it ends in the sub-path.
pub fn abs_url(urls: &[String]) -> Option<String> {
    urls.last().map(|u| u.trim_end_matches('/').to_string())
}

/// The running server, if any.
#[derive(Default)]
pub struct Sharing {
    abs: Option<Arc<bookx_serve::abs::AbsConfig>>,
    handle: Option<bookx_serve::server::ServerHandle>,
    annotations: Option<Arc<bookx_serve::annotation_sync::AnnotationSync>>,
    activity: Option<Arc<bookx_serve::activity::ActivityLog>>,
    settings: Option<ShareSettings>,
}

impl Sharing {
    pub fn running(&self) -> bool {
        self.handle.is_some()
    }

    /// Starts (or restarts with new settings) the server for the library in `root`. Returns the
    /// addresses to show.
    pub fn start(
        &mut self,
        settings: &ShareSettings,
        root: &Path,
        data_dir: &Path,
    ) -> Result<Vec<String>> {
        let audio_data = crate::audiobook::data_dir().unwrap_or_else(|| data_dir.to_path_buf());
        self.start_in(settings, root, data_dir, &audio_data)
    }

    /// [`Sharing::start`] with the folder of the audiobook scan cache named.
    pub fn start_in(
        &mut self,
        settings: &ShareSettings,
        root: &Path,
        data_dir: &Path,
        audio_data: &Path,
    ) -> Result<Vec<String>> {
        self.stop();
        let mut cfg = server_config(settings, provider(root.to_path_buf()), data_dir)?;
        let abs = if settings.abs {
            let a = attach_abs(settings, root, audio_data)?;
            cfg.abs = Some(a.clone());
            Some(a)
        } else {
            None
        };
        let annotations = cfg.annotations.clone();
        let activity = cfg.kosync.as_ref().and_then(|k| k.activity());
        let handle = bookx_serve::server::Server::start(cfg).map_err(|e| {
            anyhow::anyhow!("Could not start sharing on port {}: {e:#}", settings.port)
        })?;
        let urls = urls(settings, handle.addr().port());
        self.handle = Some(handle);
        self.abs = abs;
        self.annotations = annotations;
        self.activity = activity;
        self.settings = Some(settings.clone());
        Ok(urls)
    }

    pub fn stop(&mut self) {
        if let Some(h) = self.handle.take() {
            h.shutdown();
        }
        self.settings = None;
        self.annotations = None;
        self.activity = None;
        self.abs = None;
    }

    /// The Audiobookshelf-compatible API of the running server, when it is on.
    pub fn abs(&self) -> Option<Arc<bookx_serve::abs::AbsConfig>> {
        self.abs.clone()
    }

    /// The logins of apps that are live (newest first); empty while the API is off.
    pub fn abs_tokens(&self) -> Vec<bookx_core::contracts::TokenRecord> {
        self.abs
            .as_ref()
            .map_or_else(Vec::new, |a| a.tokens.list(None))
    }

    /// Ends one token (and with it that device's login when it is a refresh token).
    pub fn abs_revoke(&self, token: &bookx_core::contracts::TokenRecord) -> bool {
        match &self.abs {
            Some(a) => match token.kind {
                bookx_core::contracts::TokenKind::Legacy => a
                    .tokens
                    .set_state(&token.id, bookx_core::contracts::TokenState::Revoked)
                    .unwrap_or(false),
                _ => a.tokens.revoke_family(token.family()).unwrap_or(0) > 0,
            },
            None => false,
        }
    }

    /// Ends every login of an account ("log out everywhere"); returns how many tokens ended.
    pub fn abs_revoke_user(&self, user: &str) -> usize {
        self.abs
            .as_ref()
            .map_or(0, |a| a.tokens.revoke_user(user).unwrap_or(0))
    }

    /// A token that never expires for an older app, to be shown once. `None` unless the account is allowed.
    pub fn abs_mint(&self, user: &str, label: &str) -> Option<String> {
        bookx_serve::abs::auth::mint_legacy(self.abs.as_ref()?, user, label)
    }

    /// The KOReader annotation store of the running server, when it serves one.
    pub fn annotations(&self) -> Option<Arc<bookx_serve::annotation_sync::AnnotationSync>> {
        self.annotations.clone()
    }

    /// The activity log of the running server (devices and what they sent), when it is on.
    pub fn activity(&self) -> Option<Arc<bookx_serve::activity::ActivityLog>> {
        self.activity.clone()
    }

    /// Addresses of the running server.
    pub fn urls(&self) -> Vec<String> {
        match (&self.handle, &self.settings) {
            (Some(h), Some(s)) => urls(s, h.addr().port()),
            _ => Vec::new(),
        }
    }
}

/// The address to type into KOReader's custom sync server (and the Bookx plugin), from the
/// addresses of the running server (the last one is the one on the local network when there is
/// one). It ends in `/bookx`: reading progress (KOSync protocol) and annotations share it; the
/// server has no other mount.
pub fn kosync_url(urls: &[String]) -> Option<String> {
    urls.last().map(|u| {
        format!(
            "{}{}",
            u.trim_end_matches('/'),
            bookx_serve::server::SYNC_PREFIX
        )
    })
}

/// Addresses to show the user: always this computer, plus this machine's LAN address when
/// other devices may connect.
pub fn urls(settings: &ShareSettings, actual_port: u16) -> Vec<String> {
    let scheme = if settings.https { "https" } else { "http" };
    let mut v = vec![format!("{scheme}://127.0.0.1:{actual_port}/")];
    if settings.lan {
        if let Some(ip) = lan_address() {
            v.push(format!("{scheme}://{ip}:{actual_port}/"));
        }
    }
    // the last address is the one to give to other devices: the public one when a proxy has one
    if let Some(b) = settings.public_base() {
        v.push(format!("{b}/"));
    }
    v
}

pub use bookx_serve::server::clean_public_url;

/// Lines for an address row: with a public address first and the others after it, else the plain list.
pub fn address_lines(settings: &ShareSettings, urls: &[String]) -> Vec<String> {
    match (settings.public_base(), urls.split_last()) {
        (Some(_), Some((public, rest))) => {
            let mut v = vec![public.clone()];
            v.extend(rest.iter().map(|u| trf("On this network: {}", &[u])));
            v
        }
        _ => urls.to_vec(),
    }
}

/// The address of the interface used for outgoing traffic. Nothing is sent: connecting a UDP
/// socket only asks the OS which route it would take.
fn lan_address() -> Option<std::net::IpAddr> {
    if let Some(ip) = lan_override(std::env::var("BOOKX_LAN_ADDRESS").ok().as_deref()) {
        return Some(ip);
    }
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    let ip = s.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
}

/// `BOOKX_LAN_ADDRESS=192.168.1.20` names the address shown instead of the real one: the wiki pictures
/// must not show the address of the machine that took them. Anything that is not an IP address is ignored.
fn lan_override(value: Option<&str>) -> Option<std::net::IpAddr> {
    value?.trim().parse().ok()
}

/// With `BOOKX_LAN_ADDRESS` set the shown address is made up, so the connection check asks this computer instead.
fn connect_target(
    addr: std::net::SocketAddr,
    shown: Option<std::net::IpAddr>,
) -> std::net::SocketAddr {
    match shown {
        Some(ip) if ip == addr.ip() => (std::net::Ipv4Addr::LOCALHOST, addr.port()).into(),
        _ => addr,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_connection_check_of_a_made_up_address_asks_this_computer() {
        use super::connect_target;
        let a: std::net::SocketAddr = "192.168.1.20:8080".parse().unwrap();
        let shown = Some("192.168.1.20".parse().unwrap());
        assert_eq!(connect_target(a, shown).to_string(), "127.0.0.1:8080");
        assert_eq!(connect_target(a, None), a);
        let other: std::net::SocketAddr = "10.0.0.5:8080".parse().unwrap();
        assert_eq!(connect_target(other, shown), other);
    }

    #[test]
    fn the_shown_lan_address_can_be_overridden_for_pictures() {
        use super::lan_override;
        assert_eq!(
            lan_override(Some(" 192.168.1.20 ")),
            Some("192.168.1.20".parse().unwrap())
        );
        assert_eq!(lan_override(Some("not an address")), None);
        assert_eq!(lan_override(None), None);
    }

    #[test]
    fn offering_to_jump_is_on_by_default_and_for_a_settings_file_that_has_not_heard_of_it() {
        assert!(ShareSettings::default().offer_jump);
        let old: ShareSettings = serde_json::from_str(r#"{"port":8080,"kosync":true}"#).unwrap();
        assert!(old.offer_jump);
        let off: ShareSettings = serde_json::from_str(r#"{"offer_jump":false}"#).unwrap();
        assert!(!off.offer_jump);
    }

    #[test]
    fn the_server_wish_survives_a_failed_start_and_is_cleared_only_by_switching_off() {
        let mut s = super::ShareSettings::default();
        assert!(!s.restore_at_launch());
        assert!(s.remember(true, true), "on and started: remembered");
        assert!(s.restore_at_launch());
        assert!(!s.remember(true, false), "a failed restart keeps the wish");
        assert!(s.running);
        assert!(s.remember(false, true), "switching off forgets it");
        assert!(!s.restore_at_launch());
        assert!(
            !s.remember(true, false),
            "a first start that fails is not remembered"
        );
        assert!(!s.running);
    }

    #[test]
    fn a_server_that_cannot_start_with_these_settings_is_not_restored() {
        let s = super::ShareSettings {
            running: true,
            lan: true,
            ..Default::default()
        };
        assert!(!s.restore_at_launch(), "network access without a password");
    }

    use super::*;

    #[test]
    fn the_koreader_address_and_explanation() {
        assert_eq!(kosync_url(&[]), None);
        let urls = vec![
            "http://127.0.0.1:8080/".to_string(),
            "http://192.168.1.5:8080/".to_string(),
        ];
        assert_eq!(
            kosync_url(&urls).as_deref(),
            Some("http://192.168.1.5:8080/bookx")
        );
        assert_eq!(
            kosync_url(&urls[..1]).as_deref(),
            Some("http://127.0.0.1:8080/bookx")
        );
    }

    use bookx_serve::server::Server;
    use std::io::{Read, Write};
    use std::net::TcpStream;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "bookx-share-{tag}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn library_with_book(root: &Path, title: &str) {
        let md = crate::core::opf::Metadata {
            title: title.into(),
            authors: vec!["Ann".into()],
            ..Default::default()
        };
        let ch = crate::core::convert::Chapter {
            title: "One".into(),
            body: "<p>text</p>".into(),
        };
        let epub = root.join(format!("{title}.epub"));
        std::fs::write(
            &epub,
            crate::core::convert::create_epub(&md, &[ch], None)
                .to_bytes()
                .unwrap(),
        )
        .unwrap();
        let mut lib = bookx_store::open_library(&root.join("lib"))
            .unwrap()
            .library;
        lib.add_path(&epub, true).unwrap();
        lib.save().unwrap();
    }

    fn get(addr: &str, path: &str, auth: Option<&str>) -> (u16, String) {
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        let a = auth
            .map(|a| format!("Authorization: Basic {a}\r\n"))
            .unwrap_or_default();
        // a server that answers early (and closes) may reset the connection under load
        let _ = write!(
            s,
            "GET {path} HTTP/1.1\r\nHost: x\r\n{a}Connection: close\r\n\r\n"
        );
        let mut buf = String::new();
        let _ = s.read_to_string(&mut buf);
        let code = buf
            .split_whitespace()
            .nth(1)
            .and_then(|c| c.parse().ok())
            .unwrap_or(0);
        (code, buf)
    }

    #[test]
    fn accounts_and_guest_reach_the_server_config_and_plain_passwords_do_not() {
        let lib: bookx_serve::server::LibraryProvider =
            std::sync::Arc::new(bookx_serve::server::LibrarySnapshot::default);
        let good = bookx_serve::accounts::Account::new("kid", "pw", &["kids".into()]);
        let s = ShareSettings {
            accounts: vec![
                SharedAccount {
                    name: good.name.clone(),
                    hash: good.hash.clone(),
                    collections: good.collections.clone(),
                },
                // a hand-written plain password in the file is not a login
                SharedAccount {
                    name: "plain".into(),
                    hash: "secret".into(),
                    collections: vec![],
                },
            ],
            guest_collections: vec!["kids".into()],
            ..ShareSettings::default()
        };
        let cfg = server_config(&s, lib, std::path::Path::new("/nonexistent")).unwrap();
        assert_eq!(cfg.accounts.len(), 1);
        assert_eq!(cfg.guest.as_deref(), Some(&["kids".to_string()][..]));
        let json = serde_json::to_string(&s).unwrap();
        assert!(!json.contains("\"pw\""));
    }

    #[test]
    fn defaults_are_private() {
        let s = ShareSettings::default();
        assert!(!s.lan && !s.kosync);
        assert_eq!(s.bind(), "127.0.0.1");
        assert!(s.problem().is_none());
    }

    /// Highlights, notes and bookmarks sync is on by default (deliberate: it is what the Bookx
    /// plugin needs), and it is independent of the server: nothing listens until the server is
    /// started, and with Bookx sync on the annotation store is there.
    #[test]
    fn annotation_sync_is_on_by_default_and_independent_of_the_server() {
        let s = ShareSettings::default();
        assert!(s.annotations, "the switch is on by default");
        assert!(!s.kosync && !s.lan, "but nothing is shared by default");
        assert!(
            !Sharing::default().running(),
            "nothing listens until the server is started"
        );
        // an old config without the key gets the default; an explicit choice is kept
        let old: ShareSettings = serde_json::from_str(r#"{"port": 9000}"#).unwrap();
        assert!(old.annotations);
        let off: ShareSettings = serde_json::from_str(r#"{"annotations": false}"#).unwrap();
        assert!(!off.annotations);
        let dir = tmp("annotdefault");
        let prov = provider(dir.join("lib"));
        // server without Bookx sync: no accounts, so no annotation store
        let plain = server_config(&s, prov.clone(), &dir).unwrap();
        assert!(plain.annotations.is_none() && plain.kosync.is_none());
        // with Bookx sync on, annotation sync is available without touching the switch
        let sync = ShareSettings {
            kosync: true,
            ..Default::default()
        };
        let c = server_config(&sync, prov, &dir).unwrap();
        assert!(c.kosync.is_some() && c.annotations.is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn old_configs_without_sharing_settings_load() {
        let s: ShareSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(s, ShareSettings::default());
        let s: ShareSettings = serde_json::from_str(r#"{"port": 9000}"#).unwrap();
        assert_eq!(s.port, 9000);
    }

    #[test]
    fn letting_the_network_in_needs_a_proper_password() {
        let mut s = ShareSettings {
            lan: true,
            ..Default::default()
        };
        assert!(s.problem().unwrap().contains("password"));
        s.password = "short".into();
        assert!(s.problem().is_some());
        s.password = "six-ch".into();
        assert!(s.problem().is_none());
        assert_eq!(s.bind(), "0.0.0.0");
        s.password = "has:colon".into();
        assert!(s.problem().unwrap().contains("colon"));
        // a short password is fine while only this computer can connect
        s.lan = false;
        s.password = "x".into();
        assert!(s.problem().is_none());
    }

    #[test]
    fn config_refuses_bad_settings_and_sets_up_the_account() {
        let dir = tmp("cfg");
        let prov = provider(dir.join("lib"));
        let bad = ShareSettings {
            lan: true,
            ..Default::default()
        };
        assert!(server_config(&bad, prov.clone(), &dir).is_err());

        let local = server_config(&ShareSettings::default(), prov.clone(), &dir).unwrap();
        assert!(local.users.is_empty());
        assert_eq!(local.bind, "127.0.0.1");
        assert!(local.kosync.is_none());

        let lan = ShareSettings {
            lan: true,
            password: "secret1".into(),
            kosync: true,
            port: 9191,
            ..Default::default()
        };
        let c = server_config(&lan, prov, &dir).unwrap();
        assert_eq!(c.bind, "0.0.0.0");
        assert_eq!(c.port, 9191);
        assert_eq!(c.users.len(), 1);
        assert_eq!(c.users[0].name, USER);
        assert!(c.kosync.is_some());
        assert!(dir.join("kosync.json").exists() || c.kosync.is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn provider_follows_the_catalogue_on_disk() {
        let dir = tmp("prov");
        library_with_book(&dir, "First");
        let prov = provider(dir.join("lib"));
        assert_eq!(prov().books.len(), 1);
        // unchanged file: served from the cache
        assert_eq!(prov().books.len(), 1);
        // a book added later shows up without restarting anything
        let mut lib = bookx_store::open_library(&dir.join("lib")).unwrap().library;
        let md = crate::core::opf::Metadata {
            title: "Second".into(),
            authors: vec!["Bob".into()],
            ..Default::default()
        };
        let ch = crate::core::convert::Chapter {
            title: "One".into(),
            body: "<p>more text</p>".into(),
        };
        let p = dir.join("second.epub");
        std::fs::write(
            &p,
            crate::core::convert::create_epub(&md, &[ch], None)
                .to_bytes()
                .unwrap(),
        )
        .unwrap();
        lib.add_path(&p, true).unwrap();
        lib.save().unwrap();
        assert_eq!(prov().books.len(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn provider_of_a_missing_library_is_empty_not_a_crash() {
        let dir = tmp("missing");
        let prov = provider(dir.join("nope"));
        let snap = prov();
        assert!(snap.books.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn urls_always_include_localhost_and_the_lan_only_when_shared() {
        let local = urls(&ShareSettings::default(), 8123);
        assert_eq!(local, vec!["http://127.0.0.1:8123/"]);
        let lan = ShareSettings {
            lan: true,
            password: "secret1".into(),
            ..Default::default()
        };
        let v = urls(&lan, 8123);
        assert_eq!(v[0], "http://127.0.0.1:8123/");
        assert!(v.iter().all(|u| u.ends_with(":8123/")));
    }

    fn proxied(public: &str, hosts: &str, proxies: &str, prefix: &str) -> ShareSettings {
        ShareSettings {
            public_url: public.into(),
            allowed_hosts: hosts.into(),
            trusted_proxies: proxies.into(),
            public_prefix: prefix.into(),
            ..Default::default()
        }
    }

    #[test]
    fn without_a_proxy_nothing_about_the_addresses_changes() {
        let s = ShareSettings::default();
        assert_eq!(s.public_origin(), None);
        assert_eq!(s.public_base(), None);
        let u = urls(&s, 8123);
        assert_eq!(u, vec!["http://127.0.0.1:8123/"]);
        assert_eq!(address_lines(&s, &u), u);
        assert_eq!(kosync_url(&u).unwrap(), "http://127.0.0.1:8123/bookx");
        assert_eq!(abs_url(&u).unwrap(), "http://127.0.0.1:8123");
        // a host name alone (a LAN alias, no proxy) or a prefix alone does not invent an address
        assert_eq!(proxied("", "nas.fritz.box", "", "").public_base(), None);
        assert_eq!(proxied("", "", "", "/books").public_base(), None);
        assert_eq!(proxied("", "", "127.0.0.1", "/books").public_base(), None);
    }

    #[test]
    fn a_public_address_comes_last_with_the_prefix_and_feeds_the_other_addresses() {
        let s = proxied("https://books.example.com", "", "", "/books");
        assert_eq!(s.public_base().unwrap(), "https://books.example.com/books");
        let u = urls(&s, 8123);
        assert_eq!(
            u,
            vec!["http://127.0.0.1:8123/", "https://books.example.com/books/"]
        );
        // the local address stays first (the app talks to it), the public one is what is shown to others
        assert_eq!(
            kosync_url(&u).unwrap(),
            "https://books.example.com/books/bookx"
        );
        assert_eq!(abs_url(&u).unwrap(), "https://books.example.com/books");
        let lines = address_lines(&s, &u);
        assert_eq!(lines[0], "https://books.example.com/books/");
        assert!(lines[1].contains("http://127.0.0.1:8123/"), "{lines:?}");
    }

    #[test]
    fn the_public_address_is_derived_from_a_trusted_proxy_and_a_host_name() {
        let s = proxied("", "Books.Example.com:443, nas", "10.0.0.0/8", "");
        assert_eq!(s.public_origin().unwrap(), "https://books.example.com");
        assert_eq!(s.public_base().unwrap(), "https://books.example.com");
        // an explicit address wins, with its port
        let s = proxied("http://nas.lan:8081/", "books.example.com", "127.0.0.1", "");
        assert_eq!(s.public_origin().unwrap(), "http://nas.lan:8081");
    }

    #[test]
    fn a_bad_public_address_is_a_problem_with_the_text_named() {
        let bad = proxied("books.example.com", "", "", "");
        assert!(bad.problem().unwrap().contains("books.example.com"));
        assert!(
            proxied("https://books.example.com", "", "", "/books")
                .problem()
                .is_none()
        );
    }

    #[test]
    fn the_public_address_is_saved_with_the_settings_and_old_files_still_load() {
        let s = proxied("https://books.example.com", "", "", "");
        let back: ShareSettings =
            serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.public_url, "https://books.example.com");
        let old: ShareSettings = serde_json::from_str(r#"{"port":8080}"#).unwrap();
        assert_eq!(old.public_url, "");
    }

    #[test]
    fn the_controller_starts_restarts_and_stops() {
        let dir = tmp("ctl");
        library_with_book(&dir, "Ctl");
        let root = dir.join("lib");
        let mut sh = Sharing::default();
        assert!(!sh.running() && sh.urls().is_empty());
        let settings = ShareSettings {
            port: 0,
            ..Default::default()
        };
        let urls = sh.start(&settings, &root, &dir).unwrap();
        assert!(sh.running());
        assert_eq!(sh.urls(), urls);
        let addr = urls[0]
            .trim_start_matches("http://")
            .trim_end_matches('/')
            .to_string();
        assert_eq!(get(&addr, "/", None).0, 200);
        // restarting replaces the server
        let again = sh.start(&settings, &root, &dir).unwrap();
        assert!(sh.running());
        assert_eq!(again.len(), 1);
        let addr2 = again[0]
            .trim_start_matches("http://")
            .trim_end_matches('/')
            .to_string();
        assert_eq!(
            get(&addr2, "/", None).0,
            200,
            "the restarted server answers"
        );
        sh.stop();
        assert!(!sh.running() && sh.urls().is_empty());
        assert!(
            TcpStream::connect(&addr).is_err(),
            "port still open after stop"
        );
        // stopping twice is harmless
        sh.stop();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_controller_reports_a_busy_port_and_bad_settings() {
        let dir = tmp("busy");
        let holder = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = holder.local_addr().unwrap().port();
        let mut sh = Sharing::default();
        let err = sh
            .start(
                &ShareSettings {
                    port,
                    ..Default::default()
                },
                &dir.join("lib"),
                &dir,
            )
            .unwrap_err();
        assert!(format!("{err:#}").contains(&port.to_string()), "{err:#}");
        assert!(!sh.running());
        let err = sh
            .start(
                &ShareSettings {
                    lan: true,
                    ..Default::default()
                },
                &dir.join("lib"),
                &dir,
            )
            .unwrap_err();
        assert!(format!("{err:#}").contains("password"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_real_server_serves_the_library_and_enforces_the_password() {
        let dir = tmp("serve");
        library_with_book(&dir, "Served");
        let settings = ShareSettings {
            port: 0,
            password: "secret1".into(),
            ..Default::default()
        };
        let cfg = server_config(&settings, provider(dir.join("lib")), &dir).unwrap();
        let h = Server::start(cfg).unwrap();
        let addr = h.addr().to_string();
        assert_eq!(get(&addr, "/opds", None).0, 401);
        // base64("bookx:secret1")
        let ok = "Ym9va3g6c2VjcmV0MQ==";
        let (code, body) = get(&addr, "/", Some(ok));
        assert_eq!(code, 200);
        assert!(body.contains("Served"), "{body}");
        assert_eq!(get(&addr, "/opds", Some(ok)).0, 200);
        h.shutdown();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn https_settings_are_checked_and_old_files_still_load() {
        let s: ShareSettings = serde_json::from_str(r#"{"port": 9000}"#).unwrap();
        assert!(!s.https && !s.own_certificate());
        let mut s = ShareSettings {
            https: true,
            cert_file: "/x/c.pem".into(),
            ..Default::default()
        };
        assert!(
            s.problem()
                .unwrap()
                .contains("both a certificate file and a key")
        );
        s.key_file = "/x/k.pem".into();
        assert!(s.problem().is_none() && s.own_certificate());
        s.cert_file.clear();
        s.key_file.clear();
        assert!(
            s.problem().is_none(),
            "no files means a self-signed certificate"
        );
        assert_eq!(urls(&s, 8443)[0], "https://127.0.0.1:8443/");
        s.https = false;
        assert_eq!(urls(&s, 8080)[0], "http://127.0.0.1:8080/");
    }

    #[test]
    fn the_self_signed_certificate_is_made_once_and_kept() {
        let d = tmp("tlsgen");
        let s = ShareSettings {
            https: true,
            ..Default::default()
        };
        tls_for(&s, &d).unwrap();
        let cert = tls_dir(&d).join(bookx_serve::cert::CERT_FILE);
        let first = std::fs::read(&cert).unwrap();
        tls_for(&s, &d).unwrap();
        assert_eq!(std::fs::read(&cert).unwrap(), first, "reused, not remade");
        generate_certificate(&s, &d).unwrap();
        assert_ne!(
            std::fs::read(&cert).unwrap(),
            first,
            "regenerating replaces it"
        );
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn chosen_certificate_files_must_work() {
        let d = tmp("tlsfiles");
        let mut s = ShareSettings {
            https: true,
            cert_file: d.join("no.pem").display().to_string(),
            key_file: d.join("no.key").display().to_string(),
            ..Default::default()
        };
        let e = tls_for(&s, &d).unwrap_err().to_string();
        assert!(e.contains("cannot be used"), "{e}");
        let (c, k) = bookx_serve::cert::write_self_signed(&d.join("own"), &[]).unwrap();
        s.cert_file = c.display().to_string();
        s.key_file = k.display().to_string();
        assert!(tls_for(&s, &d).is_ok());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_real_tls_client_gets_the_catalogue_from_a_started_share() {
        use rustls::pki_types::{CertificateDer, ServerName, pem::PemObject};
        let d = tmp("tlsrun");
        let root = tmp("tlsrun-lib");
        library_with_book(&root, "Over Tls");
        let s = ShareSettings {
            port: 0,
            https: true,
            ..Default::default()
        };
        let mut sh = Sharing::default();
        let urls = sh.start(&s, &root.join("lib"), &d).unwrap();
        assert!(urls[0].starts_with("https://127.0.0.1:"), "{urls:?}");
        let port: u16 = urls[0]
            .trim_end_matches('/')
            .rsplit(':')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let pem = std::fs::read(tls_dir(&d).join(bookx_serve::cert::CERT_FILE)).unwrap();
        let cert = CertificateDer::from_pem_slice(&pem).unwrap();
        let mut roots = rustls::RootCertStore::empty();
        roots.add(cert).unwrap();
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let cfg = Arc::new(
            rustls::ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_root_certificates(roots)
                .with_no_client_auth(),
        );
        let tcp = TcpStream::connect(("127.0.0.1", port)).unwrap();
        tcp.set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        let conn = rustls::ClientConnection::new(
            cfg,
            ServerName::try_from("localhost".to_string()).unwrap(),
        )
        .unwrap();
        let mut tls = rustls::StreamOwned::new(conn, tcp);
        write!(
            tls,
            "GET /opds HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut body = Vec::new();
        let _ = tls.read_to_end(&mut body);
        let text = String::from_utf8_lossy(&body);
        assert!(text.starts_with("HTTP/1.1 200"), "{text}");
        assert!(text.contains("<feed"), "{text}");
        // plain HTTP to the same port gets no catalogue
        let (code, plain) = get(&format!("127.0.0.1:{port}"), "/opds", None);
        assert!(code != 200 && !plain.contains("<feed"), "{plain}");
        sh.stop();
        let _ = std::fs::remove_dir_all(d);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_audiobookshelf_server_is_off_by_default_and_needs_a_login() {
        let d = ShareSettings::default();
        assert!(!d.abs && d.abs_legacy.is_empty());
        let old: ShareSettings = serde_json::from_str(r#"{"port":8080,"kosync":true}"#).unwrap();
        assert!(!old.abs, "a settings file of an older Bookx leaves it off");
        let mut s = ShareSettings {
            abs: true,
            ..Default::default()
        };
        assert!(s.problem().unwrap().contains("Audiobookshelf"));
        s.password = "secret1".into();
        assert!(s.problem().is_none());
        assert_eq!(s.abs_account_names(), vec!["bookx"]);
        s.password.clear();
        s.accounts.push(SharedAccount {
            name: "kid".into(),
            hash: String::new(),
            collections: vec![],
        });
        assert!(s.problem().is_none(), "an account is a login too");
        s.password = "secret1".into();
        s.accounts.push(SharedAccount {
            name: "bookx".into(),
            hash: String::new(),
            collections: vec![],
        });
        s.accounts.push(SharedAccount {
            name: String::new(),
            hash: String::new(),
            collections: vec![],
        });
        assert_eq!(s.abs_account_names(), vec!["bookx", "kid"]);
    }

    #[test]
    fn older_app_tokens_are_allowed_per_account() {
        let mut s = ShareSettings::default();
        assert!(!s.abs_legacy_allowed("bookx"));
        assert!(s.set_abs_legacy("bookx", true));
        assert!(
            !s.set_abs_legacy("bookx", true),
            "no change the second time"
        );
        assert!(s.abs_legacy_allowed("bookx") && !s.abs_legacy_allowed("kid"));
        assert!(s.set_abs_legacy("bookx", false));
        assert!(!s.set_abs_legacy("bookx", false));
        assert!(s.abs_legacy.is_empty());
    }

    #[test]
    fn the_address_for_an_audiobookshelf_app_has_no_path() {
        assert_eq!(abs_url(&[]), None);
        let urls = vec![
            "http://127.0.0.1:8080/".to_string(),
            "http://192.168.1.5:8080/".to_string(),
        ];
        assert_eq!(abs_url(&urls).as_deref(), Some("http://192.168.1.5:8080"));
        assert_eq!(
            abs_url(&urls[..1]).as_deref(),
            Some("http://127.0.0.1:8080")
        );
    }

    fn http(
        addr: std::net::SocketAddr,
        method: &str,
        path: &str,
        auth: &str,
        body: &str,
    ) -> (u16, String) {
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        write!(
            s,
            "{method} {path} HTTP/1.1\r\nHost: x\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut buf = String::new();
        let _ = s.read_to_string(&mut buf);
        let code = buf
            .split_whitespace()
            .nth(1)
            .and_then(|c| c.parse().ok())
            .unwrap_or(0);
        let body = buf
            .split_once("\r\n\r\n")
            .map(|(_, b)| b.to_string())
            .unwrap_or_default();
        (code, body)
    }

    #[test]
    fn the_app_serves_audiobooks_to_an_audiobookshelf_app_and_shares_the_place_with_the_player() {
        use bookx_core::contracts::ListenStore;
        let dir = tmp("abs-end-to-end");
        let root = dir.join("lib");
        let data = dir.join("data");
        let book = dir.join("A Tale");
        std::fs::create_dir_all(&book).unwrap();
        for i in 1..=2 {
            std::fs::write(
                book.join(format!("0{i}.wav")),
                bookx_audio::testgen::wav_silence(8000, 20_000),
            )
            .unwrap();
        }
        let id = {
            let mut o = bookx_store::open_library(&root).unwrap();
            let id = bookx_audiobooks::import_now(&mut o.library, &book, &data).unwrap();
            o.library.save().unwrap();
            id
        };
        let settings = ShareSettings {
            port: 0,
            password: "secret1".into(),
            abs: true,
            abs_legacy: vec!["bookx".into()],
            ..Default::default()
        };
        let mut sh = Sharing::default();
        let urls = sh.start_in(&settings, &root, &data, &data).unwrap();
        let port: u16 = urls[0]
            .rsplit(':')
            .next()
            .unwrap()
            .trim_end_matches('/')
            .parse()
            .unwrap();
        let addr: std::net::SocketAddr = ([127, 0, 0, 1], port).into();
        assert!(sh.abs().is_some());
        // status needs no login, then log in as the library user
        assert_eq!(http(addr, "GET", "/status", "", "").0, 200);
        let (code, body) = http(
            addr,
            "POST",
            "/login",
            "x-return-tokens: true\r\n",
            r#"{"username":"bookx","password":"secret1"}"#,
        );
        assert_eq!(code, 200, "{body}");
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        let tok = v["user"]["accessToken"].as_str().unwrap().to_string();
        let auth = format!("Authorization: Bearer {tok}\r\n");
        let lib = serde_json::from_str::<serde_json::Value>(
            &http(addr, "GET", "/api/libraries", &auth, "").1,
        )
        .unwrap()["libraries"][0]["id"]
            .as_str()
            .unwrap()
            .to_string();
        let items: serde_json::Value = serde_json::from_str(
            &http(
                addr,
                "GET",
                &format!("/api/libraries/{lib}/items?minified=1"),
                &auth,
                "",
            )
            .1,
        )
        .unwrap();
        assert_eq!(items["total"], 1);
        assert_eq!(items["results"][0]["media"]["metadata"]["title"], "A Tale");
        let item = items["results"][0]["id"].as_str().unwrap().to_string();
        let full: serde_json::Value = serde_json::from_str(
            &http(
                addr,
                "GET",
                &format!("/api/items/{item}?expanded=1"),
                &auth,
                "",
            )
            .1,
        )
        .unwrap();
        assert_eq!(full["media"]["tracks"].as_array().unwrap().len(), 2);
        let url = full["media"]["tracks"][0]["contentUrl"]
            .as_str()
            .unwrap()
            .to_string();
        let (code, bytes) = http(
            addr,
            "GET",
            &url,
            &format!("{auth}Range: bytes=0-3\r\n"),
            "",
        );
        assert_eq!((code, bytes.len()), (206, 4));
        assert!(bytes.starts_with("RIFF"));
        // the phone moves the place; the player's row (user "") has it
        let (code, _) = http(
            addr,
            "PATCH",
            &format!("/api/me/progress/{item}"),
            &auth,
            r#"{"currentTime":12.5}"#,
        );
        assert_eq!(code, 200);
        let store = bookx_store::SqliteStore::open(&bookx_store::library_db_path(&root)).unwrap();
        assert_eq!(store.state("", id).unwrap().position_ms, 12_500);
        // tokens: logged in, one token for an older app made on request, only hashes in the table
        assert!(!sh.abs_tokens().is_empty());
        let t = sh.abs_mint("bookx", "scenario").unwrap();
        assert_eq!(
            http(
                addr,
                "GET",
                "/api/me",
                &format!("Authorization: Bearer {t}\r\n"),
                ""
            )
            .0,
            200
        );
        assert!(sh.abs_mint("nobody", "x").is_none());
        let rec = sh
            .abs_tokens()
            .into_iter()
            .find(|r| r.kind == bookx_core::contracts::TokenKind::Legacy)
            .unwrap();
        assert!(sh.abs_revoke(&rec));
        assert_eq!(
            http(
                addr,
                "GET",
                "/api/me",
                &format!("Authorization: Bearer {t}\r\n"),
                ""
            )
            .0,
            401
        );
        assert!(sh.abs_revoke_user("bookx") >= 1);
        assert_eq!(
            http(addr, "GET", "/api/me", &auth, "").0,
            401,
            "log out everywhere"
        );
        // the tokens are not in the settings file or the library as text
        let db_bytes = std::fs::read(bookx_store::library_db_path(&root)).unwrap();
        assert!(!String::from_utf8_lossy(&db_bytes).contains(&tok));
        sh.stop();
        assert!(sh.abs().is_none() && sh.abs_tokens().is_empty());
        // off: the routes do not exist
        let off = ShareSettings {
            abs: false,
            ..settings.clone()
        };
        sh.start_in(&off, &root, &data, &data).unwrap();
        let urls = sh.urls();
        let port: u16 = urls[0]
            .rsplit(':')
            .next()
            .unwrap()
            .trim_end_matches('/')
            .parse()
            .unwrap();
        assert_eq!(
            http(([127, 0, 0, 1], port).into(), "GET", "/status", "", "").0,
            401
        );
        sh.stop();
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn what_the_recorder_keeps_of_a_request_is_a_class_and_a_status() {
        // no panic, nothing for a page of the library, a line for a failed login
        record_abs_request("catalogue", 200, "");
        record_abs_request("login", 401, "");
        record_abs_request("file", 404, "");
        record_abs_request("file", 200, "");
        record_abs_request("progress", 500, "");
        record_abs_request("me", 401, "no-token");
    }

    #[test]
    fn a_refusal_is_kept_with_its_reason_and_a_normal_page_is_not() {
        assert!(!abs_request_is_kept("catalogue", 200, ""));
        assert!(!abs_request_is_kept("me", 200, ""));
        assert!(!abs_request_is_kept("cover", 200, ""));
        // every refusal, whatever the route, and the ones that say why even when the status is 200 (a repeated refresh)
        assert!(abs_request_is_kept("me", 401, "expired-token"));
        assert!(abs_request_is_kept("catalogue", 403, ""));
        assert!(abs_request_is_kept("cover", 404, ""));
        assert!(abs_request_is_kept(
            "refresh",
            200,
            "refresh-repeated-within-grace"
        ));
        assert!(abs_request_is_kept("login", 200, ""));
        assert!(abs_request_is_kept("progress", 500, ""));
        // the words a request can carry are the ones of the server, none is a token or a name
        for w in bookx_serve::abs::WHYS {
            assert!(w.chars().all(|c| c.is_ascii_lowercase() || c == '-'), "{w}");
        }
    }

    #[test]
    fn the_password_row_says_what_state_the_password_is_in() {
        let mut s = ShareSettings::default();
        let off = password_row(&s, false);
        assert!(!off.has_password && off.subtitle.contains("makes one when you switch"));
        let on_without = password_row(&s, true);
        assert!(!on_without.has_password && on_without.subtitle.contains("Advanced"));
        s.password = "abc123def".into();
        for on in [false, true] {
            let r = password_row(&s, on);
            assert!(r.has_password && r.subtitle.contains("library password"));
            assert!(
                !r.subtitle.contains("abc123"),
                "the text never holds the password"
            );
        }
    }

    #[test]
    fn the_names_an_app_can_use_are_listed_without_the_password() {
        let mut s = ShareSettings::default();
        assert_eq!(login_names(&s), (None, vec![]));
        s.password = "secret1".into();
        assert_eq!(login_names(&s), (Some("bookx".into()), vec![]));
        for n in ["alice", "kids", "bookx"] {
            s.accounts.push(SharedAccount {
                name: n.into(),
                hash: String::new(),
                collections: vec![],
            });
        }
        assert_eq!(
            login_names(&s),
            (Some("bookx".into()), vec!["alice".into(), "kids".into()])
        );
        s.password.clear();
        assert_eq!(
            login_names(&s).0,
            None,
            "no library password: no bookx login"
        );
    }

    #[test]
    fn switching_the_server_on_always_leaves_a_library_password_and_a_login() {
        // the settings the switch writes (ui::abs_share::enable) must be startable
        let mut s = ShareSettings {
            abs: true,
            lan: true,
            ..Default::default()
        };
        assert!(s.problem().is_some(), "without a password it is refused");
        s.password = uuid::Uuid::new_v4().simple().to_string()[..12].to_string();
        assert!(s.problem().is_none() && s.has_login());
        assert!(s.password.chars().count() >= MIN_PASSWORD);
        // a password that is too short is refused when the network may connect, so it cannot be cleared away
        s.password = "abc".into();
        assert!(s.problem().is_some());
        s.password.clear();
        assert!(s.problem().is_some());
    }

    #[test]
    fn the_ping_check_tells_an_answering_server_from_nothing_and_from_something_else() {
        use std::io::{Read, Write};
        let serve = |reply: &'static str| {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = l.local_addr().unwrap().port();
            std::thread::spawn(move || {
                if let Ok((mut c, _)) = l.accept() {
                    let mut b = [0u8; 512];
                    let _ = c.read(&mut b);
                    let _ = c.write_all(reply.as_bytes());
                }
            });
            format!("http://127.0.0.1:{port}")
        };
        let t = std::time::Duration::from_secs(3);
        let ok = serve("HTTP/1.1 200 OK\r\nContent-Length: 16\r\n\r\n{\"success\":true}");
        assert_eq!(ping_check(&ok, t), PingCheck::Answers);
        let odd = serve("HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
        assert!(matches!(ping_check(&odd, t), PingCheck::Odd(w) if w == "HTTP 404"));
        let html = serve("HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\n<html>");
        assert!(matches!(ping_check(&html, t), PingCheck::Odd(_)));
        // a port nobody listens on
        let free = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        assert!(matches!(
            ping_check(&format!("http://127.0.0.1:{free}"), t),
            PingCheck::Unreachable(_)
        ));
        assert!(matches!(
            ping_check("http://not a host", t),
            PingCheck::Unreachable(_)
        ));
        assert!(ping_text(&PingCheck::Answers, "http://x:1").contains("answers at http://x:1"));
        assert!(
            ping_text(&PingCheck::Unreachable("refused".into()), "http://x:1").contains("refused")
        );
        assert!(ping_text(&PingCheck::Odd("HTTP 404".into()), "http://x:1").contains("HTTP 404"));
    }

    #[test]
    fn the_firewall_is_only_mentioned_when_it_is_on_and_the_port_is_not_listed() {
        assert!(
            firewall_message(true, Some(false), 8080)
                .unwrap()
                .contains("8080")
        );
        assert!(
            firewall_message(true, Some(false), 8080)
                .unwrap()
                .contains("firewall-cmd")
        );
        assert!(firewall_message(true, Some(true), 8080).is_none());
        assert!(
            firewall_message(true, None, 8080).is_none(),
            "could not be asked"
        );
        assert!(firewall_message(false, Some(false), 8080).is_none());
        // asking the real one never panics, whatever this machine has
        let _ = firewall_hint(8080);
    }

    #[test]
    fn the_last_login_line_says_what_happened_without_a_name() {
        assert_eq!(last_login_text(None), "No app has tried to log in yet.");
        assert!(last_login_text(Some((1_800_000_000, true))).starts_with("An app logged in at "));
        let bad = last_login_text(Some((1_800_000_000, false)));
        assert!(bad.contains("refused") && bad.contains("user name or the password"));
        record_abs_request("login", 401, "");
        assert_eq!(last_login().map(|l| l.1), Some(false));
        record_abs_request("login", 200, "");
        assert_eq!(last_login().map(|l| l.1), Some(true));
        record_abs_request("catalogue", 401, "");
        assert_eq!(last_login().map(|l| l.1), Some(true), "only logins count");
    }
}

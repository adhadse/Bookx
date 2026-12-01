//! Real reverse proxies (nginx, Caddy, HAProxy, Traefik, Apache httpd) in front of the server with
//! every service on, started from the configurations in `docs/reverse-proxy/` (the same files the
//! wiki shows). Opt in with `REAL_PROXIES=1` (`build-aux/proxy-tests.sh` does, and pulls the
//! images); without it, without `NET` network (`NET=0`), a local binary or podman with the image,
//! each test says "skipped" and passes.
//!
//! The configuration files are used as written; only the example values are replaced (the port,
//! the backend address, the sub-path of a test). A replacement that finds nothing fails the test,
//! so a documented configuration cannot drift away from what is tested.

mod support;

use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use support::client::Target;
use support::*;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Nginx,
    Caddy,
    Haproxy,
    Traefik,
    Apache,
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Root,
    Subpath,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Nginx => "nginx",
            Kind::Caddy => "caddy",
            Kind::Haproxy => "haproxy",
            Kind::Traefik => "traefik",
            Kind::Apache => "apache",
        }
    }
    fn image(self) -> &'static str {
        match self {
            Kind::Nginx => "docker.io/library/nginx:alpine",
            Kind::Caddy => "docker.io/library/caddy:2",
            Kind::Haproxy => "docker.io/library/haproxy:lts-alpine",
            Kind::Traefik => "docker.io/library/traefik:v3",
            Kind::Apache => "",
        }
    }
    fn binary(self) -> &'static str {
        match self {
            Kind::Nginx => "nginx",
            Kind::Caddy => "caddy",
            Kind::Haproxy => "haproxy",
            Kind::Traefik => "traefik",
            Kind::Apache => "httpd",
        }
    }
    fn websocket(self) -> bool {
        self != Kind::Apache
    }
}

fn enabled() -> bool {
    std::env::var("REAL_PROXIES").is_ok_and(|v| v == "1")
        && std::env::var("NET").map_or(true, |v| v != "0")
}

fn on_path(bin: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(bin).is_file()))
        || (bin == "httpd" && Path::new("/usr/sbin/httpd").is_file())
}

fn podman_args() -> Vec<String> {
    let mut v = Vec::new();
    if let Ok(r) = std::env::var("BOOKX_PODMAN_ROOT") {
        v.extend([
            "--root".into(),
            format!("{r}/root"),
            "--runroot".into(),
            format!("{r}/run"),
        ]);
    }
    v
}

fn podman_has(image: &str) -> bool {
    on_path("podman")
        && Command::new("podman")
            .args(podman_args())
            .args(["image", "exists", image])
            .status()
            .is_ok_and(|s| s.success())
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

struct Certs {
    dir: PathBuf,
    client: Arc<rustls::ClientConfig>,
}

fn certs(base: &Path) -> Certs {
    let dir = base.join("certs");
    std::fs::create_dir_all(&dir).unwrap();
    let cert = rcgen::generate_simple_self_signed(vec!["bookx.lan".to_string()]).unwrap();
    std::fs::write(dir.join("bookx.lan.crt"), cert.cert.pem()).unwrap();
    std::fs::write(dir.join("bookx.lan.key"), cert.signing_key.serialize_pem()).unwrap();
    std::fs::write(
        dir.join("bookx.pem"),
        format!("{}{}", cert.cert.pem(), cert.signing_key.serialize_pem()),
    )
    .unwrap();
    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert.cert.der().clone()).unwrap();
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let client = Arc::new(
        rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth(),
    );
    Certs { dir, client }
}

/// Replaces `from` by `to` in `text`; the example must be there.
fn swap(text: &str, from: &str, to: &str, file: &str) -> String {
    assert!(
        text.contains(from),
        "{file} no longer contains {from:?}: update the test or the file"
    );
    text.replace(from, to)
}

fn doc(name: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/reverse-proxy")
        .join(name);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

struct Real {
    port: u16,
    child: Option<Child>,
    container: Option<String>,
}

impl Drop for Real {
    fn drop(&mut self) {
        if let Some(c) = &mut self.child {
            let _ = c.kill();
            let _ = c.wait();
        }
        if let Some(n) = &self.container {
            let _ = Command::new("podman")
                .args(podman_args())
                .args(["rm", "-f", "-t", "0", n])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

/// Starts `kind` with the documented configuration of `mode` in front of `backend`. `None` when
/// neither a local binary nor the image is there. The certificate folder and the folder with the
/// configuration are used at the same path on the host and in a container.
fn start(kind: Kind, mode: Mode, backend: SocketAddr, base: &Path, certs: &Certs) -> Option<Real> {
    let local = on_path(kind.binary());
    let image = kind.image();
    if !local && (kind == Kind::Apache || !podman_has(image)) {
        eprintln!("skipped: no {} and no {image}", kind.binary());
        return None;
    }
    let port = free_port();
    let m = if mode == Mode::Root {
        "root"
    } else {
        "subpath"
    };
    let conf = base.join(format!("conf-{}-{port}", kind.name()));
    std::fs::create_dir_all(&conf).unwrap();
    let (be, cdir, cf) = (
        backend.to_string(),
        certs.dir.display().to_string(),
        conf.display().to_string(),
    );
    // the program and its arguments (the same on the host and in a container)
    let argv: Vec<String> = match kind {
        Kind::Nginx => {
            let f = format!("nginx-{m}.conf");
            let t = swap(&doc(&f), "127.0.0.1:8080", &be, &f);
            let t = swap(&t, "listen 443 ssl", &format!("listen {port} ssl"), &f);
            let t = swap(&t, "/etc/ssl/bookx", &cdir, &f);
            std::fs::write(conf.join("bookx.conf"), t).unwrap();
            let main = format!(
                "worker_processes 1;\nerror_log /dev/stderr warn;\npid {cf}/nginx.pid;\nevents {{}}\nhttp {{\n  access_log off;\n  client_body_temp_path {cf}/body;\n  proxy_temp_path {cf}/proxy;\n  include {cf}/bookx.conf;\n}}\n"
            );
            std::fs::write(conf.join("nginx.conf"), main).unwrap();
            vec![
                "nginx".into(),
                "-c".into(),
                format!("{cf}/nginx.conf"),
                "-g".into(),
                "daemon off;".into(),
            ]
        }
        Kind::Caddy => {
            let f = format!("caddy-{m}.Caddyfile");
            let t = swap(&doc(&f), "127.0.0.1:8080", &be, &f);
            let t = swap(&t, "bookx.lan {", &format!("bookx.lan:{port} {{"), &f);
            let t = swap(&t, "/etc/ssl/bookx", &cdir, &f);
            let t = format!("{{\n  auto_https disable_redirects\n  admin off\n}}\n{t}");
            std::fs::write(conf.join("Caddyfile"), t).unwrap();
            vec![
                "caddy".into(),
                "run".into(),
                "--config".into(),
                format!("{cf}/Caddyfile"),
                "--adapter".into(),
                "caddyfile".into(),
            ]
        }
        Kind::Haproxy => {
            let f = format!("haproxy-{m}.cfg");
            let t = swap(&doc(&f), "127.0.0.1:8080", &be, &f);
            let t = swap(&t, "bind :443", &format!("bind :{port}"), &f);
            let t = swap(&t, "/etc/ssl/bookx", &cdir, &f);
            std::fs::write(conf.join("haproxy.cfg"), t).unwrap();
            vec!["haproxy".into(), "-f".into(), format!("{cf}/haproxy.cfg")]
        }
        Kind::Traefik => {
            let (fs, fd) = ("traefik-static.yml".to_string(), format!("traefik-{m}.yml"));
            let dynamic = swap(&doc(&fd), "127.0.0.1:8080", &be, &fd);
            let dynamic = swap(&dynamic, "/etc/ssl/bookx", &cdir, &fd);
            let stat = swap(&doc(&fs), "\":443\"", &format!("\":{port}\""), &fs);
            let stat = swap(
                &stat,
                "/etc/traefik/dynamic.yml",
                &format!("{cf}/dynamic.yml"),
                &fs,
            );
            std::fs::write(conf.join("dynamic.yml"), dynamic).unwrap();
            std::fs::write(conf.join("traefik.yml"), stat).unwrap();
            vec!["traefik".into(), format!("--configFile={cf}/traefik.yml")]
        }
        Kind::Apache => {
            let f = format!("apache-{m}.conf");
            let t = swap(&doc(&f), "127.0.0.1:8080", &be, &f);
            let t = swap(&t, "*:443", &format!("*:{port}"), &f);
            std::fs::write(conf.join("bookx.conf"), t).unwrap();
            let main = format!(
                "ServerRoot \"/etc/httpd\"\nPidFile {cf}/httpd.pid\nDefaultRuntimeDir {cf}/run\nListen 127.0.0.1:{port}\nLoadModule mpm_event_module modules/mod_mpm_event.so\nLoadModule unixd_module modules/mod_unixd.so\nLoadModule authz_core_module modules/mod_authz_core.so\nLoadModule proxy_module modules/mod_proxy.so\nLoadModule proxy_http_module modules/mod_proxy_http.so\nLoadModule headers_module modules/mod_headers.so\nLoadModule alias_module modules/mod_alias.so\nErrorLog {cf}/error.log\nLogLevel warn\nInclude {cf}/bookx.conf\n"
            );
            std::fs::create_dir_all(conf.join("run")).unwrap();
            std::fs::write(conf.join("httpd.conf"), main).unwrap();
            let bin = if on_path_dir("httpd") {
                "httpd"
            } else {
                "/usr/sbin/httpd"
            };
            vec![
                bin.into(),
                "-f".into(),
                format!("{cf}/httpd.conf"),
                "-DFOREGROUND".into(),
            ]
        }
    };
    let mut real = Real {
        port,
        child: None,
        container: None,
    };
    if local {
        let mut cmd = Command::new(&argv[0]);
        cmd.args(&argv[1..])
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        real.child = Some(cmd.spawn().expect("the proxy starts"));
    } else {
        let name = format!(
            "bookx-proxy-{}-{}",
            kind.name(),
            uuid::Uuid::new_v4().simple()
        );
        let mut cmd = Command::new("podman");
        cmd.args(podman_args()).args([
            "run",
            "-d",
            "--rm",
            "--network=host",
            "--security-opt",
            "label=disable",
            "--name",
            &name,
        ]);
        cmd.arg("-v").arg(format!("{cdir}:{cdir}:ro"));
        cmd.arg("-v").arg(format!("{cf}:{cf}"));
        cmd.arg(image).args(&argv);
        let out = cmd.output().expect("podman runs");
        assert!(
            out.status.success(),
            "podman: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        real.container = Some(name);
    }
    // wait until it listens
    let addr: SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
    let end = Instant::now() + Duration::from_secs(30);
    while Instant::now() < end {
        if TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_ok() {
            std::thread::sleep(Duration::from_millis(200));
            return Some(real);
        }
        if let Some(c) = &mut real.child {
            if let Ok(Some(st)) = c.try_wait() {
                let mut err = String::new();
                if let Some(mut e) = c.stderr.take() {
                    use std::io::Read;
                    let _ = e.read_to_string(&mut err);
                }
                panic!("{} exited ({st}) before listening: {err}", kind.name());
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let logs = real.container.as_ref().map(|n| {
        Command::new("podman")
            .args(podman_args())
            .args(["logs", n])
            .output()
            .map(|o| {
                String::from_utf8_lossy(&o.stderr).into_owned()
                    + &String::from_utf8_lossy(&o.stdout)
            })
            .unwrap_or_default()
    });
    panic!("{} did not listen on {addr}: {logs:?}", kind.name());
}

fn on_path_dir(bin: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(bin).is_file()))
}

fn scratch(tag: &str) -> PathBuf {
    let tmp = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let d = tmp.join(format!("bookx-real-{tag}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run(kind: Kind, mode: Mode) {
    if !enabled() {
        eprintln!("skipped: set REAL_PROXIES=1 (and not NET=0) to run the real proxies");
        return;
    }
    let base = scratch(kind.name());
    let c = certs(&base);
    let stack = Stack::with(Opts {
        trusted_proxies: "127.0.0.1".into(),
        allowed_hosts: vec!["bookx.lan".into()],
        big: 64 * 1024 * 1024,
        ..Opts::default()
    });
    let Some(real) = start(kind, mode, stack.addr(), &base, &c) else {
        std::fs::remove_dir_all(&base).ok();
        return;
    };
    let prefix = if mode == Mode::Root { "" } else { "/books" };
    let addr: SocketAddr = format!("127.0.0.1:{}", real.port).parse().unwrap();
    // Apache is tested without its TLS module: plain HTTP in front, the header says https
    let t = if kind == Kind::Apache {
        Target::plain(addr, "bookx.lan", prefix)
    } else {
        Target::tls(addr, "bookx.lan", prefix, c.client.clone(), "bookx.lan")
    };

    // every service, through the real proxy
    let creds = setup(&t);
    let replies = exercise(&t, &creds, prefix);
    for (svc, r) in &replies {
        let all = r.everything();
        for bad in [
            stack.addr().to_string(),
            stack.dir.display().to_string(),
            "bookx-net-".to_string(),
        ] {
            assert!(!all.contains(&bad), "{svc} leaks {bad}: {all}");
        }
    }

    // forged forwarding headers from a client change nothing the proxy does not set itself
    let forged = [
        ("Authorization", creds.basic.as_str()),
        ("X-Forwarded-Prefix", "/evil"),
        ("X-Forwarded-Host", "evil.example.net"),
        ("Forwarded", "for=6.6.6.6;host=evil.example.net"),
    ];
    let r = t.get("/", &forged);
    assert!(
        r.status == 200 || r.status == 403,
        "{} {}",
        r.status,
        r.text()
    );
    assert!(!r.text().contains("evil"), "{}", r.text());
    assert!(!r.everything().contains("/evil"));

    // a large file streams with Range and validators (Bookx's 64 MB sparse book)
    let h = [
        ("Authorization", creds.basic.as_str()),
        ("Range", "bytes=60000000-60000099"),
    ];
    let r = t.get("/download/3.epub", &h);
    assert_eq!(r.status, 206, "{:?}", r.headers);
    assert_eq!(r.body.len(), 100);
    let whole = t.get(
        "/download/3.epub",
        &[("Authorization", creds.basic.as_str())],
    );
    assert_eq!(whole.status, 200);
    assert_eq!(whole.body.len(), 64 * 1024 * 1024);
    // dot segments and encoded slashes do not reach files
    for p in [
        "/download/..%2f..%2f..%2fetc%2fpasswd",
        "/download/../../../etc/passwd",
    ] {
        let r = t.get(p, &[("Authorization", creds.basic.as_str())]);
        assert!(!r.text().contains("root:"), "{p}");
        assert_ne!(r.status, 200, "{p}");
    }
    // Bookx's own body limit answers through the proxy
    let big = vec![b'a'; 1024 * 1024 + 1];
    // (proxies differ in what they say when Bookx answers before the whole body is sent)
    let st = t.send("POST", "/bookx/users/create", &[], &big).status;
    assert!(matches!(st, 413 | 502 | 503), "{st}");

    // the Audiobookshelf Socket.IO endpoint of Bookx itself: the upgrade passes the real proxy and Bookx answers 101,
    // and the polling transport (which the Python client starts with) works as well
    if kind.websocket() {
        let mut c = t.conn();
        c.send_request(
            "GET",
            "/socket.io/?EIO=4&transport=websocket",
            &[
                ("Connection", "Upgrade"),
                ("Upgrade", "websocket"),
                ("Sec-WebSocket-Version", "13"),
                ("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ=="),
            ],
            b"",
        );
        let r = c.read_reply(true).expect("an answer");
        assert_eq!(r.status, 101, "{:?}", r.headers);
        assert_eq!(
            r.header("sec-websocket-accept"),
            Some("s3pPLMBiTxaQ9kYGzzhZRbK+xOo=")
        );
    }
    let r = t.get("/socket.io/?EIO=4&transport=polling", &[]);
    assert_eq!(r.status, 200, "{}", r.text());
    assert!(r.text().starts_with("0{"), "{}", r.text());

    // WebSocket (Upgrade) through the same configuration, to a tiny echo server
    if kind.websocket() {
        let echo = echo_upgrade_server();
        let ws = start(kind, mode, echo, &base, &c).expect("second instance");
        let wsaddr: SocketAddr = format!("127.0.0.1:{}", ws.port).parse().unwrap();
        let wt = Target::tls(wsaddr, "bookx.lan", prefix, c.client.clone(), "bookx.lan");
        assert_eq!(
            upgrade_echo(&wt, "/socket.io/?EIO=4&transport=websocket"),
            "hello through the proxy"
        );
    }
    drop(real);
    std::fs::remove_dir_all(&base).ok();
}

macro_rules! real {
    ($name:ident, $kind:expr, $mode:expr) => {
        #[test]
        fn $name() {
            run($kind, $mode);
        }
    };
}

real!(nginx_at_the_root, Kind::Nginx, Mode::Root);
real!(nginx_under_a_subpath, Kind::Nginx, Mode::Subpath);
real!(caddy_at_the_root, Kind::Caddy, Mode::Root);
real!(caddy_under_a_subpath, Kind::Caddy, Mode::Subpath);
real!(haproxy_at_the_root, Kind::Haproxy, Mode::Root);
real!(haproxy_under_a_subpath, Kind::Haproxy, Mode::Subpath);
real!(traefik_at_the_root, Kind::Traefik, Mode::Root);
real!(traefik_under_a_subpath, Kind::Traefik, Mode::Subpath);
real!(apache_at_the_root, Kind::Apache, Mode::Root);
real!(apache_under_a_subpath, Kind::Apache, Mode::Subpath);

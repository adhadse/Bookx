//! The table of every route the servers answer, with the service that owns it, the methods and the
//! login. It is the single source of `docs/network-services.md` and of the route table on the wiki
//! page about reverse proxies: the tests below fail when a route appears in the code and not here,
//! or the other way round, or when a document is out of date (`BOOKX_BLESS=1 cargo test -p
//! bookx-serve routes` rewrites the documents).

/// One service of the listener (or of its own listener).
pub struct Service {
    pub id: &'static str,
    pub name: &'static str,
    /// Where it listens by default.
    pub listener: &'static str,
    /// What is on by default.
    pub default: &'static str,
    /// How it is switched on.
    pub switch: &'static str,
    /// How a client logs in.
    pub auth: &'static str,
}

pub const SERVICES: &[Service] = &[
    Service {
        id: "web",
        name: "Library pages: web page, downloads, covers, health check",
        listener: "library server, port 8080",
        default: "off; loopback only when on",
        switch: "app: Preferences → Sync; `bookx-cli serve`",
        auth: "HTTP Basic (library password, accounts, guest collections)",
    },
    Service {
        id: "opds",
        name: "OPDS catalogue",
        listener: "library server, port 8080",
        default: "with the library server",
        switch: "with the library server",
        auth: "HTTP Basic",
    },
    Service {
        id: "pwa",
        name: "Installable web client",
        listener: "library server, port 8080",
        default: "with the library server",
        switch: "with the library server",
        auth: "HTTP Basic for the page; the script, style, manifest and icon are public",
    },
    Service {
        id: "kosync",
        name: "KOReader progress sync (KOSync)",
        listener: "library server, port 8080, under `/bookx`",
        default: "off",
        switch: "app: Preferences → Sync → KOReader; `bookx-cli serve --kosync FILE`",
        auth: "`x-auth-user` and `x-auth-key` headers (own accounts)",
    },
    Service {
        id: "annotations",
        name: "KOReader highlights and notes (Bookx plugin)",
        listener: "library server, port 8080, under `/bookx`",
        default: "on with KOSync (app only)",
        switch: "app: Preferences → Sync → highlights and notes",
        auth: "same as KOSync",
    },
    Service {
        id: "abs",
        name: "Audiobookshelf-compatible API",
        listener: "library server, port 8080, at the root and under `/audiobookshelf`",
        default: "off",
        switch: "app: Preferences → Sync → Audiobookshelf; `bookx-cli serve --abs`",
        auth: "`Authorization: Bearer` access token from `POST /login`",
    },
    Service {
        id: "abs_live",
        name: "Audiobookshelf live updates (Socket.IO over WebSocket or long polling)",
        listener: "library server, port 8080, at `/socket.io/` (also under `/audiobookshelf`)",
        default: "with the Audiobookshelf-compatible API",
        switch: "with the Audiobookshelf-compatible API",
        auth: "the access token, sent as the first message of the socket (within 10 seconds)",
    },
    Service {
        id: "mcp",
        name: "MCP server for AI assistants",
        listener: "its own listener, you choose the port",
        default: "off",
        switch: "`bookx-cli mcp --http ADDR:PORT`",
        auth: "`Authorization: Bearer` token",
    },
];

/// A route: `path` uses `{x}` for one segment, `{..}` for several.
pub struct Route {
    pub service: &'static str,
    /// Comma separated; `GET` includes `HEAD`.
    pub methods: &'static str,
    pub path: &'static str,
    /// `none`, `basic`, `kosync`, `bearer`, `public`
    pub auth: &'static str,
}

macro_rules! r {
    ($service:expr, $methods:expr, $path:expr, $auth:expr $(,)?) => {
        Route {
            service: $service,
            methods: $methods,
            path: $path,
            auth: $auth,
        }
    };
}

pub const ROUTES: &[Route] = &[
    r!("web", "GET", "/", "basic"),
    r!("web", "GET", "/healthcheck", "none"),
    r!("web", "GET", "/download/{id}.epub", "basic"),
    r!("web", "GET", "/cover/{id}", "basic"),
    r!("web", "GET", "/cover/{id}/thumbnail", "basic"),
    r!("opds", "GET", "/opds", "basic"),
    r!("opds", "GET", "/opds/opensearch.xml", "basic"),
    r!("opds", "GET", "/opds/new", "basic"),
    r!("opds", "GET", "/opds/all", "basic"),
    r!("opds", "GET", "/opds/search", "basic"),
    r!("opds", "GET", "/opds/{authors|series|tags}", "basic"),
    r!("opds", "GET", "/opds/{authors|series|tags}/{name}", "basic"),
    r!("pwa", "GET", "/app", "basic"),
    r!("pwa", "GET", "/app/", "basic"),
    r!("pwa", "GET", "/app/index.html", "basic"),
    r!("pwa", "GET", "/app/app.js", "public"),
    r!("pwa", "GET", "/app/app.css", "public"),
    r!("pwa", "GET", "/app/sw.js", "public"),
    r!("pwa", "GET", "/app/manifest.webmanifest", "public"),
    r!("pwa", "GET", "/app/icon.svg", "public"),
    r!("kosync", "GET", "/bookx/info", "none"),
    r!("kosync", "GET", "/bookx/healthcheck", "none"),
    r!("kosync", "POST", "/bookx/users/create", "kosync"),
    r!("kosync", "GET", "/bookx/users/auth", "kosync"),
    r!("kosync", "PUT", "/bookx/syncs/progress", "kosync"),
    r!(
        "kosync",
        "GET",
        "/bookx/syncs/progress/{document}",
        "kosync",
    ),
    r!(
        "annotations",
        "GET,PUT",
        "/bookx/annotations/{md5}",
        "kosync",
    ),
    r!("abs", "GET", "/ping", "none"),
    r!("abs", "GET", "/status", "none"),
    r!("abs", "POST", "/login", "none"),
    r!("abs", "POST", "/auth/refresh", "refresh token"),
    r!("abs", "POST", "/logout", "none"),
    r!("abs", "GET,POST", "/api/authorize", "bearer"),
    r!("abs", "GET", "/api/me", "bearer"),
    r!("abs", "GET", "/api/libraries", "bearer"),
    r!("abs", "GET", "/api/libraries/{id}", "bearer"),
    r!("abs", "GET", "/api/libraries/{id}/items", "bearer"),
    r!("abs", "GET", "/api/libraries/{id}/{sub}", "bearer"),
    r!("abs", "GET", "/api/collections", "bearer"),
    r!("abs", "GET", "/api/collections/{id}", "bearer"),
    r!("abs", "GET", "/api/series/{id}", "bearer"),
    r!("abs", "GET,POST", "/api/playlists", "bearer"),
    r!("abs", "GET,PATCH,DELETE", "/api/playlists/{id}", "bearer"),
    r!("abs", "POST", "/api/playlists/collection/{id}", "bearer"),
    r!("abs", "POST", "/api/playlists/{id}/item", "bearer"),
    r!("abs", "DELETE", "/api/playlists/{id}/item/{item}", "bearer"),
    r!("abs", "POST", "/api/playlists/{id}/batch/add", "bearer"),
    r!("abs", "POST", "/api/playlists/{id}/batch/remove", "bearer"),
    r!("abs", "POST", "/api/items/batch/get", "bearer"),
    r!("abs", "GET", "/api/items/{id}", "bearer"),
    r!(
        "abs",
        "GET",
        "/api/items/{id}/cover",
        "public (the item id)"
    ),
    r!("abs", "GET", "/api/authors/{id}", "bearer"),
    r!("abs", "GET", "/api/authors/{id}/image", "bearer"),
    r!("abs", "GET", "/api/me/progress", "bearer"),
    r!("abs", "PATCH", "/api/me/progress/batch/update", "bearer"),
    r!("abs", "GET,PATCH,DELETE", "/api/me/progress/{id}", "bearer"),
    r!("abs", "GET", "/api/me/items-in-progress", "bearer"),
    r!("abs", "GET", "/api/me/bookmarks", "bearer"),
    r!("abs", "POST,PATCH", "/api/me/item/{id}/bookmark", "bearer"),
    r!(
        "abs",
        "DELETE",
        "/api/me/item/{id}/bookmark/{time}",
        "bearer",
    ),
    r!("abs", "GET", "/api/me/listening-stats", "bearer"),
    r!("abs", "GET", "/api/me/listening-sessions", "bearer"),
    r!("abs", "POST", "/api/session/local", "bearer"),
    r!("abs", "POST", "/api/session/local-all", "bearer"),
    r!("abs", "POST", "/api/items/{id}/play", "bearer"),
    r!("abs", "GET", "/api/session/{id}", "bearer"),
    r!("abs", "POST", "/api/session/{id}/sync", "bearer"),
    r!("abs", "POST", "/api/session/{id}/close", "bearer"),
    r!(
        "abs",
        "GET",
        "/api/items/{id}/file/{ino}",
        "bearer or ?token",
    ),
    r!(
        "abs",
        "GET",
        "/api/items/{id}/file/{ino}/download",
        "bearer or ?token",
    ),
    r!("abs", "GET", "/api/items/{id}/download", "bearer or ?token"),
    r!("abs", "GET", "/api/items/{id}/ebook", "bearer or ?token"),
    r!(
        "abs",
        "GET",
        "/api/items/{id}/ebook/{file}",
        "bearer or ?token"
    ),
    r!(
        "abs",
        "GET",
        "/public/session/{id}/track/{index}",
        "public (the session id)",
    ),
    r!("abs", "POST", "/api/libraries/{id}/scan", "bearer"),
    r!("abs", "POST", "/api/items/{id}/scan", "bearer"),
    r!(
        "abs_live",
        "GET,POST",
        "/socket.io/",
        "token in the first message",
    ),
    r!("mcp", "POST,DELETE", "/mcp", "bearer"),
];

/// The services' table as Markdown.
pub fn services_markdown() -> String {
    let mut s = String::from(
        "| Service | Listens | On by default | Switched on | Login |\n|---|---|---|---|---|\n",
    );
    for v in SERVICES {
        s.push_str(&format!(
            "| {} | {} | {} | {} | {} |\n",
            v.name, v.listener, v.default, v.switch, v.auth
        ));
    }
    s
}

/// The routes' table as Markdown.
pub fn routes_markdown() -> String {
    let mut s = String::from("| Service | Methods | Path | Login |\n|---|---|---|---|\n");
    for v in ROUTES {
        s.push_str(&format!(
            "| {} | {} | `{}` | {} |\n",
            v.service, v.methods, v.path, v.auth
        ));
    }
    s
}

/// `/api/libraries/{id}/items` and `/api/libraries/{x}/items` have the same skeleton.
#[cfg(test)]
fn skeleton(path: &str) -> String {
    path.split('/')
        .map(|seg| {
            if seg.starts_with('{') && seg.ends_with('}') {
                "{}"
            } else if seg.contains("{id}") {
                // `{id}.epub`
                "{}.epub"
            } else {
                seg
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    const ABS_SRC: &str = include_str!("abs/mod.rs");
    const KOSYNC_SRC: &str = include_str!("kosync.rs");
    const OPDS_SRC: &str = include_str!("opds.rs");
    const SERVER_SRC: &str = include_str!("server.rs");
    const PWA_SRC: &str = include_str!("pwa.rs");
    const ANN_SRC: &str = include_str!("annotation_sync.rs");

    /// The body of `fn name(` up to its closing brace at column 0 or 4 (end of the function).
    fn body_of<'a>(src: &'a str, marker: &str) -> &'a str {
        let start = src
            .find(marker)
            .unwrap_or_else(|| panic!("{marker} not found"));
        let rest = &src[start..];
        let end = rest
            .find("\n}\n")
            .or_else(|| rest.find("\n    }\n"))
            .unwrap();
        &rest[..end]
    }

    /// Every `[ "a", id, "b" ]` pattern of a function as `/a/{}/b`. Elements that are not string
    /// literals count as one variable segment; `rest @ ..` as `{..}`.
    fn patterns(body: &str, prefix: &str) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let b = body.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'[' && body[..i].ends_with(['(', ' ', ',']) {
                // find the matching ]
                let mut depth = 0;
                let mut j = i;
                while j < b.len() {
                    match b[j] {
                        b'[' => depth += 1,
                        b']' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    j += 1;
                }
                let inner = &body[i + 1..j.min(b.len())];
                // only slice patterns: they hold string literals or identifiers, never `;` or `=>`
                let unquoted = {
                    let mut o = String::new();
                    let mut q = false;
                    for c in inner.chars() {
                        if c == '"' {
                            q = !q;
                        } else if !q {
                            o.push(c);
                        }
                    }
                    o
                };
                let is_pattern = !inner.contains(';')
                    && !inner.contains("=>")
                    && !unquoted.contains('{')
                    && (!unquoted.contains('.') || unquoted.contains(".."))
                    && (inner.is_empty()
                        || inner.contains('"')
                        || unquoted
                            .trim()
                            .chars()
                            .all(|c| c.is_alphanumeric() || " _,@.".contains(c)));
                let after = body[j + 1..].trim_start();
                let used_as_pattern = after.starts_with("=>")
                    || after.starts_with("if ")
                    || after.starts_with(')')
                    || after.starts_with('|');
                if is_pattern && used_as_pattern {
                    let mut path = String::from(prefix);
                    // split on top level commas
                    let mut depth = 0;
                    let mut cur = String::new();
                    let mut parts = Vec::new();
                    for c in inner.chars() {
                        match c {
                            '(' => depth += 1,
                            ')' => depth -= 1,
                            ',' if depth == 0 => {
                                parts.push(std::mem::take(&mut cur));
                                continue;
                            }
                            _ => {}
                        }
                        cur.push(c);
                    }
                    if !cur.trim().is_empty() {
                        parts.push(cur);
                    }
                    for p in parts {
                        let p = p.trim();
                        path.push('/');
                        if p.starts_with('"')
                            && p.ends_with('"')
                            && !p[1..p.len() - 1].contains('"')
                        {
                            path.push_str(&p[1..p.len() - 1]);
                        } else if p.ends_with("..") {
                            path.push_str("{..}");
                        } else {
                            path.push_str("{}");
                        }
                    }
                    if path.is_empty() {
                        path.push('/');
                    }
                    out.insert(path);
                }
                i = j;
            }
            i += 1;
        }
        out
    }

    fn table_skeletons(service: &str) -> BTreeSet<String> {
        ROUTES
            .iter()
            .filter(|r| r.service == service)
            .map(|r| skeleton(r.path))
            .collect()
    }

    #[test]
    fn the_abs_routes_in_the_code_are_the_routes_in_the_table() {
        let code = patterns(body_of(ABS_SRC, "pub fn route(method"), "");
        assert!(code.len() > 30, "the scan found {} patterns", code.len());
        // the library screens are one variable segment in the code and a list in `LIBRARY_SUBS`
        let table = table_skeletons("abs");
        assert_eq!(
            code, table,
            "ABS routes: code (left) and ROUTES (right) differ"
        );
    }

    #[test]
    fn the_abs_methods_in_the_table_are_the_methods_the_router_accepts() {
        use crate::abs::route;
        for rt in ROUTES.iter().filter(|r| r.service == "abs") {
            let segs: Vec<String> = rt
                .path
                .split('/')
                .filter(|s| !s.is_empty())
                .map(|s| {
                    if s == "{sub}" {
                        "personalized".to_string()
                    } else if s.starts_with('{') {
                        "x1".to_string()
                    } else {
                        s.to_string()
                    }
                })
                .collect();
            let segs: Vec<&str> = segs.iter().map(String::as_str).collect();
            let listed: Vec<&str> = rt.methods.split(',').collect();
            for m in ["GET", "HEAD", "POST", "PATCH", "PUT", "DELETE"] {
                let should = listed.contains(&m) || (m == "HEAD" && listed == ["GET"]);
                // `GET /api/session/x` and a POST to the same path are different routes: only
                // the methods of this table row are checked, so a row's own methods must work
                if should {
                    assert!(
                        route(m, &segs).is_some(),
                        "{m} {} is in the table but not in the router",
                        rt.path
                    );
                }
            }
        }
    }

    #[test]
    fn the_kosync_and_opds_routes_in_the_code_are_the_routes_in_the_table() {
        let ko = patterns(
            body_of(
                KOSYNC_SRC,
                "pub fn handle(&self, req: &Request) -> Response",
            ),
            "/bookx",
        );
        let mut table = table_skeletons("kosync");
        // the info page and the annotations are served by the server and the annotation module
        table.remove("/bookx/info");
        assert_eq!(
            ko, table,
            "KOSync routes: code (left) and ROUTES (right) differ"
        );

        let opds = patterns(body_of(OPDS_SRC, "pub fn route("), "/opds");
        let mut want = table_skeletons("opds");
        // the catalogue root is `[]`
        want.remove("/opds");
        let opds: BTreeSet<String> = opds.into_iter().filter(|p| p != "/opds").collect();
        assert_eq!(
            opds, want,
            "OPDS routes: code (left) and ROUTES (right) differ"
        );
    }

    #[test]
    fn the_server_and_pwa_routes_in_the_code_are_in_the_table() {
        let server = patterns(body_of(SERVER_SRC, "fn route(cfg: &ServerConfig"), "");
        let first: BTreeSet<&str> = server
            .iter()
            .filter_map(|p| p.trim_start_matches('/').split('/').next())
            .filter(|s| !s.is_empty() && !s.starts_with('{'))
            .collect();
        assert_eq!(first, BTreeSet::from(["cover", "download", "opds"]));
        // each of those first segments is a table row, and the table has no other web route
        for rt in ROUTES.iter().filter(|r| r.service == "web") {
            let seg = rt.path.trim_start_matches('/').split('/').next().unwrap();
            assert!(
                seg.is_empty() || seg == "healthcheck" || first.contains(seg),
                "{}",
                rt.path
            );
        }
        // the web client files
        for rt in ROUTES.iter().filter(|r| r.service == "pwa") {
            assert!(
                PWA_SRC.contains(&format!("\"{}\"", rt.path)) || rt.path == "/app/",
                "{} is not in pwa.rs",
                rt.path
            );
        }
        let in_pwa = PWA_SRC
            .lines()
            .filter(|l| l.trim_start().starts_with("\"/app"))
            .count();
        assert!(in_pwa >= 5);
        // the annotation route
        assert!(ANN_SRC.contains("\"annotations\""));
        assert_eq!(
            ROUTES.iter().filter(|r| r.service == "annotations").count(),
            1
        );
    }

    #[test]
    fn every_route_belongs_to_a_known_service_and_is_unique() {
        let ids: BTreeSet<&str> = SERVICES.iter().map(|s| s.id).collect();
        let mut seen = BTreeSet::new();
        for rt in ROUTES {
            assert!(ids.contains(rt.service), "{}", rt.path);
            assert!(seen.insert((rt.service, rt.path)), "duplicate {}", rt.path);
        }
        for s in &ids {
            assert!(ROUTES.iter().any(|r| r.service == *s), "{s} has no route");
        }
    }

    /// Every route of the table is answered by the service it names (not by a 404) on a server
    /// with everything on and a login required.
    #[test]
    fn every_route_of_the_table_reaches_its_service() {
        use crate::abs::AbsConfig;
        use crate::abs::memory::MemoryTokens;
        use crate::http::Request;
        use crate::server::{LibrarySnapshot, ServerConfig, User, handle};
        use std::sync::Arc;
        let mut cfg = ServerConfig::new(Arc::new(LibrarySnapshot::default));
        cfg.users = vec![User {
            name: "u".into(),
            password: "p".into(),
        }];
        cfg.kosync = Some(Arc::new(crate::kosync::KoSync::new(
            Box::new(crate::kosync::MemoryStore::new()),
            true,
        )));
        cfg.annotations = Some(Arc::new(crate::annotation_sync::AnnotationSync::memory()));
        cfg.abs = Some(Arc::new(AbsConfig::new(
            Arc::new(MemoryTokens::new()),
            b"s".to_vec(),
        )));
        for rt in ROUTES.iter().filter(|r| r.service != "mcp") {
            let path = rt
                .path
                .replace("{id}.epub", "1.epub")
                .replace("{authors|series|tags}", "authors")
                .replace("{md5}", "0123456789abcdef0123456789abcdef")
                .replace("{sub}", "personalized")
                .replace("{name}", "Ann")
                .replace("{document}", "0123456789abcdef0123456789abcdef")
                .replace("{ino}", "x1")
                .replace("{index}", "1")
                .replace("{time}", "1")
                .replace("{id}", "x1");
            for m in rt.methods.split(',') {
                let resp = handle(
                    &cfg,
                    &Request::new(m, &path).with_header("host", "localhost"),
                );
                let by_session = rt.auth.starts_with("public (the ");
                let kind = (rt.auth != "public" && rt.auth != "none" && !by_session)
                    .then_some(resp.status);
                // a secured route says 401 (or 405 for a write), never "no such route"
                if let Some(st) = kind {
                    assert!(
                        matches!(st, 401 | 400),
                        "{m} {path} ({}): {st} {}",
                        rt.service,
                        resp.body_str()
                    );
                } else if by_session {
                    // the session id is the credential: an unknown one is 404, but never a request for a login
                    assert_ne!(resp.status, 401, "{m} {path}");
                } else if rt.service == "abs_live" {
                    // the endpoint lives in the transport (upgrade and polling), which `handle` does not see
                } else {
                    assert_ne!(resp.status, 404, "{m} {path}: {}", resp.body_str());
                }
            }
        }
    }

    /// The text between `<!-- name:begin -->` and `<!-- name:end -->`, as byte positions.
    fn block_span(doc: &str, name: &str) -> Option<(usize, usize)> {
        let b = format!("<!-- {name}:begin -->\n");
        let e = format!("<!-- {name}:end -->");
        let start = doc.find(&b)? + b.len();
        let end = doc[start..].find(&e)? + start;
        Some((start, end))
    }

    fn check_doc(path: &str, doc: &str, blocks: &[(&str, String)]) {
        let bless = std::env::var_os("BOOKX_BLESS").is_some();
        let mut new = doc.to_string();
        for (name, want) in blocks {
            let (a, b) = block_span(&new, name)
                .unwrap_or_else(|| panic!("{path} has no `<!-- {name}:begin -->` block"));
            if &new[a..b] != want {
                assert!(
                    bless,
                    "{path}: the `{name}` table is out of date; run `BOOKX_BLESS=1 cargo test -p bookx-serve routes` and commit the result"
                );
                new.replace_range(a..b, want);
            }
        }
        if bless && new != doc {
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            std::fs::write(root.join(path), new).unwrap();
        }
    }

    #[test]
    fn the_internal_document_has_the_current_tables() {
        check_doc(
            "docs/network-services.md",
            include_str!("../../../docs/network-services.md"),
            &[
                ("services", services_markdown()),
                ("routes", routes_markdown()),
            ],
        );
    }

    #[test]
    fn the_wiki_page_has_the_current_route_table() {
        check_doc(
            "wiki/docs/reverse-proxy.md",
            include_str!("../../../wiki/docs/reverse-proxy.md"),
            &[("routes", routes_markdown())],
        );
    }

    /// The configurations the wiki shows are the files the real-proxy tests start (and the files
    /// of `docs/reverse-proxy/`), word for word.
    #[test]
    fn the_wiki_shows_the_tested_proxy_configurations_unchanged() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/reverse-proxy");
        let wiki = include_str!("../../../wiki/docs/reverse-proxy.md");
        let mut n = 0;
        for e in std::fs::read_dir(&dir).unwrap() {
            let name = e.unwrap().file_name().to_string_lossy().into_owned();
            let body = std::fs::read_to_string(dir.join(&name)).unwrap();
            let marker = format!("<!-- config:{name}:begin -->\n");
            let start = wiki
                .find(&marker)
                .unwrap_or_else(|| panic!("the wiki does not show docs/reverse-proxy/{name}"))
                + marker.len();
            let end = wiki[start..]
                .find(&format!("<!-- config:{name}:end -->"))
                .unwrap()
                + start;
            let shown = &wiki[start..end];
            let inner = shown
                .split_once('\n')
                .map(|(_, rest)| rest.trim_end_matches("```\n"))
                .unwrap();
            assert_eq!(inner, body, "the wiki shows a different {name}");
            n += 1;
        }
        assert!(n >= 11, "only {n} configurations");
    }

    #[test]
    fn skeletons_ignore_variable_names() {
        assert_eq!(
            skeleton("/api/items/{id}/file/{ino}"),
            "/api/items/{}/file/{}"
        );
        assert_eq!(skeleton("/download/{id}.epub"), "/download/{}.epub");
        assert_eq!(skeleton("/opds/{authors|series|tags}"), "/opds/{}");
    }
}

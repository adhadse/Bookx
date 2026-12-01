//! The MCP HTTP server next to the library server on one machine, each on its own port, both
//! published by reverse proxies (the in-process proxy of the bookx-serve tests is reused). MCP has
//! one endpoint (`POST /mcp`), a bearer token and its own throttle.

mod common;

#[path = "../../bookx-serve/tests/support/client.rs"]
mod client;
#[path = "../../bookx-serve/tests/support/proxy.rs"]
mod proxy;

use std::sync::Arc;

use bookx_mcp::http::{HttpConfig, start};
use bookx_serve::server::{LibrarySnapshot, Server, ServerConfig};
use client::Target;
use common::*;
use proxy::{HostMode, Proxy, ProxyConfig};
use serde_json::json;

const TOKEN: &str = "0123456789abcdef0123456789abcdef";
const HOST: &str = "ai.example.com";

fn init_body() -> String {
    json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
        "protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"proxy-test","version":"1"}}})
    .to_string()
}

fn bearer(t: &str) -> String {
    format!("Bearer {t}")
}

fn mcp(f: &Fixture, tweak: impl FnOnce(&mut HttpConfig)) -> bookx_mcp::http::HttpHandle {
    let mut cfg = HttpConfig::new(TOKEN);
    tweak(&mut cfg);
    start(bookx_mcp::new_server(f.config()), cfg).unwrap()
}

#[test]
fn mcp_and_the_library_server_share_an_address_on_two_ports_behind_two_proxies() {
    let f = Fixture::new("net-two-ports");
    let m = mcp(&f, |c| {
        c.trusted_proxies = bookx_serve::net::parse_proxy_list("127.0.0.1").unwrap();
        c.allowed_hosts.push(HOST.into());
    });
    let mut scfg = ServerConfig::new(Arc::new(LibrarySnapshot::default));
    scfg.allowed_hosts.push(HOST.into());
    let lib = Server::start(scfg).unwrap();
    assert_eq!(m.addr().ip(), lib.addr().ip());
    assert_ne!(m.addr().port(), lib.addr().port());

    let pm = Proxy::start(ProxyConfig::new(m.addr()).under("/ai"));
    let pl = Proxy::start(ProxyConfig::new(lib.addr()).under("/books"));
    let ai = Target::plain(pm.addr(), HOST, "/ai");
    let books = Target::plain(pl.addr(), HOST, "/books");

    // the library server answers under its prefix, MCP under its own
    assert_eq!(books.get("/healthcheck", &[]).status, 200);
    let a = bearer(TOKEN);
    let r = ai.send(
        "POST",
        "/mcp",
        &[
            ("Authorization", &a),
            ("Content-Type", "application/json"),
            ("Accept", "application/json, text/event-stream"),
        ],
        init_body().as_bytes(),
    );
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.json()["result"]["serverInfo"]["name"], "bookx");
    let sid = r
        .header("mcp-session-id")
        .expect("session id passes the proxy")
        .to_string();
    // the session header and the token travel on
    let seen = pm.last();
    assert_eq!(seen.header("authorization"), Some(a.as_str()));
    assert_eq!(seen.target, "/mcp");
    let r = ai.send(
        "POST",
        "/mcp",
        &[
            ("Authorization", &a),
            ("Mcp-Session-Id", &sid),
            ("Mcp-Protocol-Version", "2025-06-18"),
            ("Content-Type", "application/json"),
        ],
        json!({"jsonrpc":"2.0","id":2,"method":"ping"})
            .to_string()
            .as_bytes(),
    );
    assert_eq!(r.status, 200, "{}", r.text());
    // nothing of the library server on the MCP port, nothing of MCP on the library port
    assert_eq!(ai.get("/healthcheck", &[("Authorization", &a)]).status, 404);
    assert!(matches!(
        books
            .send("POST", "/mcp", &[("Authorization", &a)], b"{}")
            .status,
        404 | 405
    ));
    // the answer shows no internal address
    let r = ai.send(
        "POST",
        "/mcp",
        &[("Authorization", &a)],
        init_body().as_bytes(),
    );
    assert!(!r.everything().contains(&m.addr().to_string()));
}

#[test]
fn a_wrong_token_is_counted_against_the_client_behind_a_trusted_proxy() {
    for (trusted, other_gets) in [(true, 200u16), (false, 429)] {
        let f = Fixture::new("net-throttle");
        let m = mcp(&f, |c| {
            if trusted {
                c.trusted_proxies = bookx_serve::net::parse_proxy_list("127.0.0.1").unwrap();
            }
            c.allowed_hosts.push(HOST.into());
        });
        let p = Proxy::start(ProxyConfig::new(m.addr()));
        let t = Target::plain(p.addr(), HOST, "");
        let bad = bearer("wrong-token-wrong-token-wrong!");
        let attacker = [
            ("Authorization", bad.as_str()),
            ("X-Forwarded-For", "203.0.113.9"),
        ];
        let mut blocked = false;
        for _ in 0..30 {
            let r = t.send("POST", "/mcp", &attacker, b"{}");
            if r.status == 429 {
                blocked = true;
                break;
            }
            assert_eq!(r.status, 401);
        }
        assert!(blocked, "trusted={trusted}: the attacker is throttled");
        let good = bearer(TOKEN);
        let other = [
            ("Authorization", good.as_str()),
            ("X-Forwarded-For", "203.0.113.10"),
            ("Content-Type", "application/json"),
        ];
        let r = t.send(
            "POST",
            "/mcp",
            &other,
            json!({"jsonrpc":"2.0","id":1,"method":"ping"})
                .to_string()
                .as_bytes(),
        );
        assert_eq!(r.status, other_gets, "trusted={trusted}: {}", r.text());
    }
}

#[test]
fn the_public_host_name_needs_allow_host_unless_the_proxy_sends_the_backend_address() {
    let f = Fixture::new("net-host");
    let m = mcp(&f, |_| {});
    let a = bearer(TOKEN);
    let ping = json!({"jsonrpc":"2.0","id":1,"method":"ping"}).to_string();
    let h = [
        ("Authorization", a.as_str()),
        ("Content-Type", "application/json"),
    ];
    let p = Proxy::start(ProxyConfig::new(m.addr()));
    assert_eq!(
        Target::plain(p.addr(), HOST, "")
            .send("POST", "/mcp", &h, ping.as_bytes())
            .status,
        403
    );
    let mut cfg = ProxyConfig::new(m.addr());
    cfg.host = HostMode::Upstream;
    let p = Proxy::start(cfg);
    assert_eq!(
        Target::plain(p.addr(), HOST, "")
            .send("POST", "/mcp", &h, ping.as_bytes())
            .status,
        200
    );
}

#[test]
fn a_kept_prefix_is_not_understood_and_a_port_in_use_says_so() {
    let f = Fixture::new("net-prefix");
    let m = mcp(&f, |c| c.allowed_hosts.push(HOST.into()));
    // the proxy keeps `/ai`: MCP has no prefix setting, only `/mcp` and `/` exist
    let p = Proxy::start(ProxyConfig::new(m.addr()));
    let t = Target::plain(p.addr(), HOST, "/ai");
    let a = bearer(TOKEN);
    assert_eq!(
        t.send("POST", "/mcp", &[("Authorization", &a)], b"{}")
            .status,
        404
    );
    // a second MCP server on the same port
    let mut cfg = HttpConfig::new(TOKEN);
    cfg.port = m.addr().port();
    let err = start(bookx_mcp::new_server(f.config()), cfg)
        .err()
        .expect("in use")
        .to_string();
    assert!(err.contains(&m.addr().port().to_string()), "{err}");
}

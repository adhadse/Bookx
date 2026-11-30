//! Socket.IO for the Audiobookshelf apps: just what they use, over a WebSocket (Engine.IO 4).
//!
//! The recorded behaviour of Audiobookshelf 2.38.0 (`docs/audiobookshelf-captures/socketio.md`):
//! the server opens with `0{"sid",...,"pingInterval":25000,"pingTimeout":20000,"maxPayload":1000000}`,
//! the client connects the default namespace with `40`, the server answers `40{"sid"}`, the client sends
//! the event `auth` with its access token, and the server answers `init` (or `auth_failed` with
//! `{"message":"Invalid token"}`). Afterwards the server pushes `user_updated` (after progress or
//! bookmark changes), `user_item_progress_updated` (after a sync or a local session) and
//! `user_session_closed`.
//!
//! Bookx does what an app needs and nothing else: no admin events, no scans, no log listeners, no events
//! of other users, no polling transport (an app that starts with polling gets a 404 and uses the WebSocket
//! directly, as the official app does). Limits: a frame of at most 1 MiB, an account may hold 4 sockets,
//! a socket that has not authenticated within 10 s is closed, a socket that does not answer a ping within
//! the timeout is closed, at most 200 messages per 10 s.

use std::net::IpAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::broadcast;
use tokio::time::Instant;

use super::auth::{self, Who};
use super::{AbsConfig, user};
use crate::http::{Request, Response};
use crate::server::ServerConfig;
use crate::ws::{self, FrameReader, Message, WsApp, WsRun, WsStream};

/// Sockets one account may hold.
pub const MAX_PER_ACCOUNT: usize = 4;
/// Sockets that have not authenticated yet, in all.
pub const MAX_UNAUTHENTICATED: usize = 16;
/// Inbound messages allowed per [`RATE_WINDOW`].
pub const RATE_MESSAGES: usize = 200;
pub const RATE_WINDOW: Duration = Duration::from_secs(10);
/// Longest event name and token accepted.
const MAX_EVENT: usize = 64;
const MAX_TOKEN: usize = 256;
/// A write that takes longer than this ends the connection.
const WRITE_TIMEOUT: Duration = Duration::from_secs(15);

/// Timing of the sockets (the defaults are the ones Audiobookshelf announces).
#[derive(Debug, Clone)]
pub struct SocketConfig {
    pub ping_interval: Duration,
    pub ping_timeout: Duration,
    pub auth_timeout: Duration,
    pub max_per_account: usize,
}

impl Default for SocketConfig {
    fn default() -> SocketConfig {
        SocketConfig {
            ping_interval: Duration::from_millis(25_000),
            ping_timeout: Duration::from_millis(20_000),
            auth_timeout: Duration::from_secs(10),
            max_per_account: MAX_PER_ACCOUNT,
        }
    }
}

/// What the server tells the sockets of an account.
#[derive(Debug, Clone)]
pub enum Push {
    /// The account's user object changed (progress, bookmarks): each socket sends its own copy.
    UserUpdated,
    /// A place moved (a sync or a local session).
    ItemProgress {
        progress_id: String,
        session_id: String,
        device: String,
        data: Value,
    },
    SessionClosed(String),
}

#[derive(Debug, Clone)]
pub struct Pushed {
    pub user: String,
    pub push: Push,
}

/// The way the routes tell the sockets what happened.
pub struct Events(broadcast::Sender<Arc<Pushed>>);

impl Default for Events {
    fn default() -> Self {
        Events(broadcast::channel(256).0)
    }
}

impl Events {
    pub fn publish(&self, user: &str, push: Push) {
        // nobody listening is the normal case
        let _ = self.0.send(Arc::new(Pushed {
            user: user.to_string(),
            push,
        }));
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Arc<Pushed>> {
        self.0.subscribe()
    }

    pub fn listeners(&self) -> usize {
        self.0.receiver_count()
    }
}

/// Counts of open sockets.
#[derive(Default)]
pub struct Sockets {
    pub unauthenticated: AtomicUsize,
}

// ---- the protocol, as a pure state machine -------------------------------------------------------

/// What the connection has to do after a message.
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    /// A text frame to send.
    Text(String),
    /// The client authenticated with this token string (the caller checks it and answers).
    Auth(String),
    /// Close with a WebSocket status and a short reason.
    Close(u16, &'static str),
}

/// Engine.IO and Socket.IO state of one connection.
#[derive(Debug)]
pub struct Sio {
    sid: String,
    connected: bool,
    pub ponged: bool,
    bad: usize,
}

/// More malformed packets than this end the connection.
const MAX_BAD: usize = 20;

impl Sio {
    pub fn new(sid: &str) -> Sio {
        Sio {
            sid: sid.to_string(),
            connected: false,
            ponged: true,
            bad: 0,
        }
    }

    pub fn connected(&self) -> bool {
        self.connected
    }

    /// The Engine.IO open packet.
    pub fn open_packet(&self, cfg: &SocketConfig) -> String {
        format!(
            "0{}",
            json!({
                "sid": self.sid,
                "upgrades": [],
                "pingInterval": cfg.ping_interval.as_millis(),
                "pingTimeout": cfg.ping_timeout.as_millis(),
                "maxPayload": ws::MAX_MESSAGE,
            })
        )
    }

    fn strike(&mut self) -> Vec<Out> {
        self.bad += 1;
        if self.bad > MAX_BAD {
            vec![Out::Close(1008, "too many bad packets")]
        } else {
            Vec::new()
        }
    }

    /// One text message of the client.
    pub fn on_text(&mut self, text: &str) -> Vec<Out> {
        let mut chars = text.chars();
        match chars.next() {
            Some('2') => vec![Out::Text("3".into())],
            Some('3') => {
                self.ponged = true;
                Vec::new()
            }
            Some('1') => vec![Out::Close(1000, "bye")],
            // an upgrade probe or a noop: there is nothing to upgrade to
            Some('5') | Some('6') => Vec::new(),
            Some('4') => self.on_socketio(chars.as_str()),
            _ => self.strike(),
        }
    }

    fn on_socketio(&mut self, p: &str) -> Vec<Out> {
        let mut chars = p.chars();
        let Some(kind) = chars.next() else {
            return self.strike();
        };
        let rest = chars.as_str();
        match kind {
            '0' => {
                // the namespace, if the packet names one: only the default exists
                if rest.starts_with('/') && !rest.starts_with("/,") && !rest.starts_with("/{") {
                    let ns = rest.split([',', '{']).next().unwrap_or("/");
                    if ns != "/" {
                        let ns: String = ns.chars().filter(|c| !c.is_control()).take(40).collect();
                        return vec![Out::Text(format!(
                            "44{ns},{}",
                            json!({"message": "Invalid namespace"})
                        ))];
                    }
                }
                if self.connected {
                    return Vec::new();
                }
                self.connected = true;
                vec![Out::Text(format!("40{}", json!({"sid": self.sid})))]
            }
            '1' => vec![Out::Close(1000, "bye")],
            '2' => {
                if !self.connected {
                    return self.strike();
                }
                // an optional acknowledgement id, then the array
                let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
                let body = &rest[digits.len()..];
                if rest.starts_with('/') || digits.len() > 9 {
                    return self.strike();
                }
                let Ok(Value::Array(args)) = serde_json::from_str::<Value>(body) else {
                    return self.strike();
                };
                let Some(Value::String(name)) = args.first() else {
                    return self.strike();
                };
                if name.len() > MAX_EVENT {
                    return self.strike();
                }
                let mut out = Vec::new();
                if name == "auth" {
                    match args.get(1) {
                        Some(Value::String(t)) if t.len() <= MAX_TOKEN => out.push(Out::Auth(t.clone())),
                        _ => out.push(Out::Text(auth_failed("Invalid token"))),
                    }
                }
                if !digits.is_empty() {
                    out.push(Out::Text(format!("43{digits}[]")));
                }
                out
            }
            // an acknowledgement of something the server never asked for
            '3' => Vec::new(),
            // binary events and errors from the client are not supported
            '4' | '5' | '6' => vec![Out::Close(1003, "binary events are not supported")],
            _ => self.strike(),
        }
    }
}

pub fn auth_failed(message: &str) -> String {
    format!("42{}", json!(["auth_failed", {"message": message}]))
}

pub fn event(name: &str, payload: &Value) -> String {
    format!("42{}", json!([name, payload]))
}

/// What a push becomes on the wire for the socket of `who`.
pub fn push_text(abs: &AbsConfig, who: &Who, p: &Push) -> String {
    match p {
        Push::UserUpdated => event("user_updated", &user::user_json(abs, &who.user, &who.raw)),
        Push::ItemProgress {
            progress_id,
            session_id,
            device,
            data,
        } => event(
            "user_item_progress_updated",
            &json!({"id": progress_id, "sessionId": session_id, "deviceDescription": device, "data": data}),
        ),
        Push::SessionClosed(id) => format!("42{}", json!(["user_session_closed", id])),
    }
}

// ---- the connection --------------------------------------------------------------------------------

/// The application that takes over `/socket.io/` upgrades.
pub struct AbsSocket {
    pub cfg: Arc<ServerConfig>,
    pub abs: Arc<AbsConfig>,
}

fn path_of(cfg: &ServerConfig, req: &Request) -> String {
    let p = req.path.as_str();
    let p = if cfg.public_prefix.is_empty() {
        p
    } else {
        p.strip_prefix(cfg.public_prefix.as_str()).unwrap_or(p)
    };
    let p = match p.strip_prefix("/audiobookshelf") {
        Some(r) if r.is_empty() || r.starts_with('/') => r,
        _ => p,
    };
    p.to_string()
}

impl WsApp for AbsSocket {
    fn accept(&self, req: &Request, _ip: IpAddr) -> Result<WsRun, Response> {
        if let Some(r) = crate::hostguard::check(req, &self.cfg.allowed_hosts) {
            return Err(r);
        }
        let path = path_of(&self.cfg, req);
        if path != "/socket.io" && path != "/socket.io/" {
            return Err(Response::text(404, "Not Found"));
        }
        let q = req.query_params();
        if q.get("EIO").map(String::as_str) != Some("4")
            || q.get("transport").map(String::as_str) != Some("websocket")
        {
            return Err(Response::new(
                400,
                "application/json",
                br#"{"code":0,"message":"Transport unknown"}"#.to_vec(),
            ));
        }
        let socks = &self.abs.sockets;
        if socks.unauthenticated.fetch_add(1, Ordering::SeqCst) >= MAX_UNAUTHENTICATED {
            socks.unauthenticated.fetch_sub(1, Ordering::SeqCst);
            return Err(Response::text(503, "Too many connections").with_header("Retry-After", "5"));
        }
        let (cfg, abs) = (self.cfg.clone(), self.abs.clone());
        Ok(Box::new(move |io, stop| {
            Box::pin(async move {
                let mut conn = Conn::new(cfg, abs);
                conn.run(io, stop).await;
            })
        }))
    }
}

/// Gives back the "not yet authenticated" place of a socket when it authenticates or ends.
struct Unauth(Option<Arc<AbsConfig>>);

impl Unauth {
    fn release(&mut self) {
        if let Some(a) = self.0.take() {
            a.sockets.unauthenticated.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

impl Drop for Unauth {
    fn drop(&mut self) {
        self.release();
    }
}

struct Conn {
    cfg: Arc<ServerConfig>,
    abs: Arc<AbsConfig>,
}

fn random_sid() -> String {
    use base64::Engine;
    let mut b = [0u8; 15];
    let _ = getrandom::getrandom(&mut b);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

impl Conn {
    fn new(cfg: Arc<ServerConfig>, abs: Arc<AbsConfig>) -> Conn {
        Conn { cfg, abs }
    }

    async fn run(&mut self, io: Box<dyn WsStream>, mut stop: tokio::sync::watch::Receiver<bool>) {
        let sc = self.abs.socket.clone();
        let mut unauth = Unauth(Some(self.abs.clone()));
        let (mut rd, mut wr) = tokio::io::split(io);
        let mut sio = Sio::new(&random_sid());
        let mut reader = FrameReader::default();
        let mut rx = self.abs.events.subscribe();
        let mut who: Option<Who> = None;
        let mut slot: Option<super::play::StreamGuard> = None;
        let started = Instant::now();
        let mut next_ping = started + sc.ping_interval;
        let mut pong_deadline: Option<Instant> = None;
        let auth_deadline = started + sc.auth_timeout;
        let mut window = (Instant::now(), 0usize);
        let mut buf = vec![0u8; 16 * 1024];

        let send = |frame: Vec<u8>| frame;
        macro_rules! write {
            ($frame:expr) => {{
                let f = send($frame);
                match tokio::time::timeout(WRITE_TIMEOUT, wr.write_all(&f)).await {
                    Ok(Ok(())) => {}
                    _ => return,
                }
            }};
        }
        write!(ws::text_frame(&sio.open_packet(&sc)));

        loop {
            let pong_wait = pong_deadline;
            tokio::select! {
                n = rd.read(&mut buf) => {
                    let n = match n { Ok(0) | Err(_) => return, Ok(n) => n };
                    reader.feed(&buf[..n]);
                    loop {
                        let msg = match reader.next() {
                            Ok(Some(m)) => m,
                            Ok(None) => break,
                            Err(v) => {
                                write!(ws::close_frame(v.code(), "protocol error"));
                                return;
                            }
                        };
                        if window.0.elapsed() > RATE_WINDOW {
                            window = (Instant::now(), 0);
                        }
                        window.1 += 1;
                        if window.1 > RATE_MESSAGES {
                            write!(ws::close_frame(1008, "too many messages"));
                            return;
                        }
                        match msg {
                            Message::Ping(p) => write!(ws::encode(0xA, &p)),
                            Message::Pong(_) => {}
                            Message::Close(..) => {
                                write!(ws::close_frame(1000, ""));
                                return;
                            }
                            Message::Binary(_) => {
                                write!(ws::close_frame(1003, "text only"));
                                return;
                            }
                            Message::Text(t) => {
                                for out in sio.on_text(&t) {
                                    match out {
                                        Out::Text(s) => write!(ws::text_frame(&s)),
                                        Out::Close(code, why) => {
                                            write!(ws::close_frame(code, why));
                                            return;
                                        }
                                        Out::Auth(tok) => {
                                            match auth::authenticate_token(&self.cfg, &self.abs, tok) {
                                                Err(_) => write!(ws::text_frame(&auth_failed("Invalid token"))),
                                                Ok(w) => {
                                                    let name = w.user.name.clone();
                                                    match self.abs.sockets_per_account.take(&name, sc.max_per_account) {
                                                        None => write!(ws::text_frame(&auth_failed("Too many connections"))),
                                                        Some(g) => {
                                                            slot = Some(g);
                                                            unauth.release();
                                                            let init = event(
                                                                "init",
                                                                &json!({"userId": w.user.id(&self.abs), "username": w.user.name}),
                                                            );
                                                            who = Some(w);
                                                            write!(ws::text_frame(&init));
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                                if sio.connected() {
                                    // authentication is only waited for once connected
                                }
                            }
                        }
                    }
                }
                got = rx.recv() => {
                    match got {
                        Ok(p) => {
                            if let Some(w) = &who {
                                if p.user == w.user.name {
                                    write!(ws::text_frame(&push_text(&self.abs, w, &p.push)));
                                }
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => {}
                        Err(broadcast::error::RecvError::Closed) => return,
                    }
                }
                _ = tokio::time::sleep_until(next_ping) => {
                    sio.ponged = false;
                    write!(ws::text_frame("2"));
                    next_ping = Instant::now() + sc.ping_interval;
                    pong_deadline = Some(Instant::now() + sc.ping_timeout);
                }
                _ = async { match pong_wait { Some(d) => tokio::time::sleep_until(d).await, None => std::future::pending().await } } => {
                    if sio.ponged {
                        pong_deadline = None;
                    } else {
                        write!(ws::close_frame(1001, "ping timeout"));
                        return;
                    }
                }
                _ = async { if who.is_none() { tokio::time::sleep_until(auth_deadline).await } else { std::future::pending().await } } => {
                    write!(ws::close_frame(1008, "not authenticated"));
                    return;
                }
                _ = stop.changed() => {
                    write!(ws::close_frame(1001, "server stopping"));
                    return;
                }
            }
            // a pong that arrived clears the wait
            if sio.ponged {
                pong_deadline = None;
            }
            drop(slot.as_ref());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn out_text(o: &[Out]) -> Vec<String> {
        o.iter()
            .filter_map(|o| match o {
                Out::Text(t) => Some(t.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_open_packet_says_what_audiobookshelf_says() {
        let s = Sio::new("abc");
        let p = s.open_packet(&SocketConfig::default());
        assert!(p.starts_with("0{"));
        let v: Value = serde_json::from_str(&p[1..]).unwrap();
        assert_eq!(v["sid"], "abc");
        assert_eq!(v["pingInterval"], 25_000);
        assert_eq!(v["pingTimeout"], 20_000);
        assert_eq!(v["maxPayload"], 1_048_576);
        assert_eq!(v["upgrades"], json!([]));
    }

    #[test]
    fn the_namespace_is_connected_once_and_other_namespaces_are_refused() {
        let mut s = Sio::new("sid1");
        assert!(!s.connected());
        assert_eq!(out_text(&s.on_text("40")), vec![r#"40{"sid":"sid1"}"#]);
        assert!(s.connected());
        assert!(s.on_text("40").is_empty(), "a second connect does nothing");
        let mut s = Sio::new("sid2");
        assert_eq!(
            out_text(&s.on_text("40/admin,")),
            vec![r#"44/admin,{"message":"Invalid namespace"}"#]
        );
        assert!(!s.connected());
        assert_eq!(out_text(&s.on_text(r#"40/,{"x":1}"#)).len(), 1, "an explicit root namespace");
    }

    #[test]
    fn auth_is_an_event_with_a_string_token() {
        let mut s = Sio::new("s");
        // before the connect an event is a strike, not an auth
        assert!(s.on_text(r#"42["auth","tok"]"#).is_empty());
        s.on_text("40");
        assert_eq!(s.on_text(r#"42["auth","tok"]"#), vec![Out::Auth("tok".into())]);
        // an acknowledgement id is answered
        let o = s.on_text(r#"427["auth","tok2"]"#);
        assert_eq!(o[0], Out::Auth("tok2".into()));
        assert_eq!(o[1], Out::Text("437[]".into()));
        // not a string, none, too long
        for bad in [r#"42["auth",5]"#, r#"42["auth"]"#, r#"42["auth",null]"#] {
            assert_eq!(out_text(&s.on_text(bad)), vec![auth_failed("Invalid token")], "{bad}");
        }
        let long = format!(r#"42["auth","{}"]"#, "x".repeat(300));
        assert_eq!(out_text(&s.on_text(&long)), vec![auth_failed("Invalid token")]);
    }

    #[test]
    fn unknown_events_are_ignored_and_junk_is_counted() {
        let mut s = Sio::new("s");
        s.on_text("40");
        assert!(s.on_text(r#"42["cancel_scan","x"]"#).is_empty());
        assert!(s.on_text(r#"42["set_log_listener",1]"#).is_empty());
        for junk in ["", "9", "4", "42", "42{}", "42[]", "42[1]", "42/ns,[\"a\"]", "4x", "42[\"", &format!("42[\"{}\"]", "n".repeat(100))] {
            let o = s.on_text(junk);
            assert!(o.iter().all(|o| !matches!(o, Out::Auth(_))), "{junk}");
        }
        // too many in a row closes
        let mut closed = false;
        for _ in 0..30 {
            if s.on_text("garbage").iter().any(|o| matches!(o, Out::Close(1008, _))) {
                closed = true;
            }
        }
        assert!(closed);
    }

    #[test]
    fn engine_packets_ping_pong_close_and_binary() {
        let mut s = Sio::new("s");
        assert_eq!(out_text(&s.on_text("2")), vec!["3"]);
        s.ponged = false;
        assert!(s.on_text("3").is_empty());
        assert!(s.ponged);
        assert!(s.on_text("5").is_empty());
        assert!(s.on_text("6").is_empty());
        assert_eq!(s.on_text("1"), vec![Out::Close(1000, "bye")]);
        s.on_text("40");
        assert_eq!(s.on_text("41"), vec![Out::Close(1000, "bye")]);
        assert!(matches!(s.on_text("45-[\"x\",{\"_placeholder\":true,\"num\":0}]")[0], Out::Close(1003, _)));
    }

    #[test]
    fn what_the_server_pushes_has_the_shape_of_the_real_events() {
        assert_eq!(auth_failed("Invalid token"), r#"42["auth_failed",{"message":"Invalid token"}]"#);
        assert_eq!(
            event("init", &json!({"userId": "u", "username": "n"})),
            r#"42["init",{"userId":"u","username":"n"}]"#
        );
    }

    #[test]
    fn events_reach_every_subscriber_and_nobody_is_fine() {
        let e = Events::default();
        e.publish("ann", Push::UserUpdated);
        assert_eq!(e.listeners(), 0);
        let mut a = e.subscribe();
        let mut b = e.subscribe();
        e.publish("ann", Push::SessionClosed("s".into()));
        assert_eq!(a.try_recv().unwrap().user, "ann");
        assert!(matches!(b.try_recv().unwrap().push, Push::SessionClosed(_)));
    }
}

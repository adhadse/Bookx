//! Replays the exchanges recorded from a real Audiobookshelf 2.38.0 (`docs/audiobookshelf-captures/`)
//! and checks that Bookx's answer is a structural superset of the recorded one: every field a client
//! can read is there with the same JSON type. Values are not compared (ids, times and tokens differ);
//! status codes and the kind of body are.
#![allow(dead_code)]

use std::path::PathBuf;

use serde_json::Value;

#[derive(Debug, Clone)]
pub struct Capture {
    pub file: String,
    pub method: String,
    pub path: String,
    pub request_headers: Vec<(String, String)>,
    pub request_body: Value,
    pub status: u16,
    pub content_type: String,
    pub body: Value,
    pub note: String,
}

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/audiobookshelf-captures")
}

/// The recorded exchange whose file name starts with `prefix` (`"03"`).
pub fn capture(prefix: &str) -> Capture {
    let mut hits: Vec<_> = std::fs::read_dir(dir())
        .expect("the capture folder")
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with(&format!("{prefix}-"))
        })
        .collect();
    assert_eq!(hits.len(), 1, "capture {prefix}");
    let e = hits.remove(0);
    let v: Value = serde_json::from_slice(&std::fs::read(e.path()).unwrap()).unwrap();
    let req = v["request"].as_str().unwrap();
    let (method, path) = req.split_once(' ').unwrap();
    Capture {
        file: e.file_name().to_string_lossy().into_owned(),
        method: method.into(),
        path: path.into(),
        request_headers: v["request_headers"]
            .as_object()
            .map(|o| {
                o.iter()
                    .map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_string()))
                    .collect()
            })
            .unwrap_or_default(),
        request_body: v["request_body"].clone(),
        status: v["status"].as_u64().unwrap() as u16,
        content_type: v["response_headers"]["Content-Type"]
            .as_str()
            .unwrap_or("")
            .to_string(),
        body: v["response_body"].clone(),
        note: v["note"].as_str().unwrap_or("").to_string(),
    }
}

fn kind(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// What is missing or of another type in `actual` compared to `expected`. `skip` lists JSON paths
/// (`user.isOldToken`, array elements as `[]`) that Bookx leaves out on purpose.
pub fn superset(expected: &Value, actual: &Value, skip: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    walk(expected, actual, "", skip, &mut out);
    out
}

fn walk(e: &Value, a: &Value, path: &str, skip: &[&str], out: &mut Vec<String>) {
    if skip.contains(&path.trim_start_matches('.')) {
        return;
    }
    match (e, a) {
        // a recorded null may be anything in a later version, and a null may be filled in
        (Value::Null, _) => {}
        (Value::Object(eo), Value::Object(ao)) => {
            for (k, ev) in eo {
                let p = format!("{path}.{k}");
                if skip.contains(&p.trim_start_matches('.')) {
                    continue;
                }
                match ao.get(k) {
                    Some(av) => walk(ev, av, &p, skip, out),
                    None => out.push(format!("missing field {}", p.trim_start_matches('.'))),
                }
            }
        }
        (Value::Array(ea), Value::Array(aa)) => {
            if let Some(first) = ea.first() {
                for (i, av) in aa.iter().enumerate() {
                    let _ = i;
                    walk(first, av, &format!("{path}[]"), skip, out);
                }
            }
        }
        _ => {
            if kind(e) != kind(a) {
                out.push(format!(
                    "{}: expected {}, got {}",
                    path.trim_start_matches('.'),
                    kind(e),
                    kind(a)
                ));
            }
        }
    }
}

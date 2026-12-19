//! Checking a download against what the release workflow signed.
//!
//! Each release carries `SHA256SUMS` and `SHA256SUMS.sigstore.json`, a Sigstore bundle made by the
//! release workflow (keyless, see `docs/security.md` §13). An update is accepted only when
//!
//! 1. the bundle's certificate chains to Sigstore's Fulcio CA (pinned in `trust.rs`) and names this
//!    repository's release workflow for this very tag,
//! 2. the Rekor transparency log (pinned key) vouches, with a signed timestamp, that the signature was
//!    made while that short-lived certificate was valid,
//! 3. the signature over `SHA256SUMS` verifies with the certificate's key, and
//! 4. the file's SHA-256 is the one listed in `SHA256SUMS`.
//!
//! Everything is offline and independent of the JSON feed, so a swapped release page cannot pass.

use crate::UpdateError;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use ring::signature::{ECDSA_P256_SHA256_ASN1, UnparsedPublicKey};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use x509_parser::prelude::*;

const BUNDLE_V03: &str = "application/vnd.dev.sigstore.bundle.v0.3+json";
const OID_ISSUER_V1: &str = "1.3.6.1.4.1.57264.1.1";
const OID_ISSUER_V2: &str = "1.3.6.1.4.1.57264.1.8";
const OID_P256: &str = "1.2.840.10045.3.1.7";

/// Who may sign a release.
#[derive(Debug, Clone)]
pub struct Identity {
    pub repo: String,
    pub workflow_path: String,
    pub oidc_issuer: String,
}

impl Identity {
    pub fn bookx() -> Identity {
        Identity {
            repo: crate::feed::REPO.into(),
            workflow_path: ".github/workflows/release.yml".into(),
            oidc_issuer: "https://token.actions.githubusercontent.com".into(),
        }
    }

    fn san_for(&self, tag: &str) -> String {
        format!(
            "https://github.com/{}/{}@refs/tags/{tag}",
            self.repo, self.workflow_path
        )
    }
}

/// The anchors a bundle is checked against.
#[derive(Debug, Clone)]
pub struct TrustRoot {
    /// DER certificates: any order, intermediates and the root.
    pub fulcio: Vec<Vec<u8>>,
    /// (key id, SPKI DER) of the Rekor logs.
    pub rekor: Vec<(Vec<u8>, Vec<u8>)>,
    pub identity: Identity,
}

impl TrustRoot {
    pub fn production() -> TrustRoot {
        let d = |s: &str| B64.decode(s).expect("pinned trust data is valid base64");
        TrustRoot {
            fulcio: crate::trust::FULCIO_CHAIN_B64
                .iter()
                .map(|c| d(c))
                .collect(),
            rekor: vec![(
                d(crate::trust::REKOR_V1_KEY_ID_B64),
                d(crate::trust::REKOR_V1_SPKI_B64),
            )],
            identity: Identity::bookx(),
        }
    }
}

/// What a successful check proved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verified {
    pub signer: String,
    pub integrated_time: i64,
}

fn bad(msg: impl Into<String>) -> UpdateError {
    UpdateError::Verify(msg.into())
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// Reads `SHA256SUMS` (`<64 hex>  <name>` per line, an optional `*` before the name).
pub fn parse_sums(text: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for line in text.lines() {
        let line = line.trim_end();
        let Some((h, name)) = line.split_once(char::is_whitespace) else {
            continue;
        };
        let name = name.trim_start().trim_start_matches('*');
        if h.len() == 64
            && h.bytes().all(|b| b.is_ascii_hexdigit())
            && crate::feed::is_plain_file_name(name)
        {
            out.insert(name.to_string(), h.to_ascii_lowercase());
        }
    }
    out
}

fn str_at<'a>(v: &'a Value, path: &[&str]) -> Option<&'a str> {
    let mut cur = v;
    for p in path {
        cur = cur.get(*p)?;
    }
    cur.as_str()
}

/// A protobuf-JSON integer is a string; a hand-made one may be a number.
fn int_at(v: &Value, key: &str) -> Option<i64> {
    match v.get(key)? {
        Value::String(s) => s.parse().ok(),
        Value::Number(n) => n.as_i64(),
        _ => None,
    }
}

fn der_utf8(raw: &[u8]) -> Option<String> {
    // the v2 extension is a DER UTF8String; the v1 one is the bare text
    if raw.len() >= 2 && raw[0] == 0x0c && (raw[1] as usize) == raw.len() - 2 && raw[1] < 0x80 {
        return String::from_utf8(raw[2..].to_vec()).ok();
    }
    String::from_utf8(raw.to_vec()).ok()
}

fn spki_point<'a>(spki: &'a SubjectPublicKeyInfo<'_>) -> Result<&'a [u8], UpdateError> {
    let oid_ok = spki
        .algorithm
        .parameters
        .as_ref()
        .and_then(|p| p.as_oid().ok())
        .is_some_and(|o| o.to_id_string() == OID_P256);
    if !oid_ok {
        return Err(bad("the signing key is not an ECDSA P-256 key"));
    }
    Ok(spki.subject_public_key.data.as_ref())
}

/// Verifies `bundle` (the `.sigstore.json` text) as a signature over `artifact` made by the release
/// workflow for `tag`.
pub fn verify_bundle(
    bundle: &[u8],
    artifact: &[u8],
    tag: &str,
    trust: &TrustRoot,
) -> Result<Verified, UpdateError> {
    let b: Value =
        serde_json::from_slice(bundle).map_err(|_| bad("the signature file is not valid"))?;
    if str_at(&b, &["mediaType"]) != Some(BUNDLE_V03) {
        return Err(bad(
            "the signature file has a format this version does not know",
        ));
    }
    let b64 = |s: &str| {
        B64.decode(s)
            .map_err(|_| bad("the signature file is damaged"))
    };

    // the artifact
    let sig =
        b64(str_at(&b, &["messageSignature", "signature"]).ok_or_else(|| bad("no signature"))?)?;
    let digest = b64(str_at(&b, &["messageSignature", "messageDigest", "digest"])
        .ok_or_else(|| bad("no digest"))?)?;
    if str_at(&b, &["messageSignature", "messageDigest", "algorithm"]) != Some("SHA2_256") {
        return Err(bad("the signature uses an unknown digest"));
    }
    let actual = Sha256::digest(artifact);
    if digest.as_slice() != actual.as_slice() {
        return Err(bad("the signature is for different content"));
    }

    // the certificate
    let leaf_der = b64(
        str_at(&b, &["verificationMaterial", "certificate", "rawBytes"])
            .ok_or_else(|| bad("no certificate"))?,
    )?;
    let (rest, leaf) =
        X509Certificate::from_der(&leaf_der).map_err(|_| bad("the certificate is damaged"))?;
    if !rest.is_empty() {
        return Err(bad("the certificate is damaged"));
    }

    // the transparency log entry
    let entries = b
        .get("verificationMaterial")
        .and_then(|m| m.get("tlogEntries"))
        .and_then(Value::as_array)
        .ok_or_else(|| bad("no transparency log entry"))?;
    let entry = entries
        .iter()
        .find(|e| {
            str_at(e, &["kindVersion", "kind"]) == Some("hashedrekord")
                && e.get("inclusionPromise").is_some()
        })
        .ok_or_else(|| bad("no usable transparency log entry"))?;
    let key_id = b64(str_at(entry, &["logId", "keyId"]).ok_or_else(|| bad("no log id"))?)?;
    let (_, rekor_spki) = trust
        .rekor
        .iter()
        .find(|(id, _)| *id == key_id)
        .ok_or_else(|| bad("the log is not one this version knows"))?;
    let integrated = int_at(entry, "integratedTime").ok_or_else(|| bad("no log time"))?;
    let log_index = int_at(entry, "logIndex").ok_or_else(|| bad("no log index"))?;
    let body_b64 = str_at(entry, &["canonicalizedBody"]).ok_or_else(|| bad("no log body"))?;
    let set = b64(str_at(entry, &["inclusionPromise", "signedEntryTimestamp"])
        .ok_or_else(|| bad("no log promise"))?)?;

    // 1. the log signed (body, time, index, id)
    let payload = format!(
        r#"{{"body":"{body_b64}","integratedTime":{integrated},"logID":"{}","logIndex":{log_index}}}"#,
        hex(&key_id)
    );
    let (_, rekor_key) =
        SubjectPublicKeyInfo::from_der(rekor_spki).map_err(|_| bad("bad log key"))?;
    UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, spki_point(&rekor_key)?)
        .verify(payload.as_bytes(), &set)
        .map_err(|_| bad("the transparency log signature does not verify"))?;

    // 2. the log entry is about this file and this signature and this certificate
    let body: Value = serde_json::from_slice(&b64(body_b64)?).map_err(|_| bad("bad log body"))?;
    if str_at(&body, &["kind"]) != Some("hashedrekord") {
        return Err(bad("the log entry is of another kind"));
    }
    if str_at(&body, &["spec", "data", "hash", "algorithm"]) != Some("sha256")
        || str_at(&body, &["spec", "data", "hash", "value"]) != Some(hex(&actual).as_str())
    {
        return Err(bad("the log entry is for different content"));
    }
    if b64(str_at(&body, &["spec", "signature", "content"]).unwrap_or(""))? != sig {
        return Err(bad("the log entry holds another signature"));
    }
    let logged_cert =
        b64(str_at(&body, &["spec", "signature", "publicKey", "content"]).unwrap_or(""))?;
    if pem_to_der(&logged_cert).as_deref() != Some(leaf_der.as_slice()) {
        return Err(bad("the log entry holds another certificate"));
    }

    // 3. the certificate: made by Fulcio, valid at the logged time, for our workflow
    check_chain(&leaf, integrated, trust)?;
    let want_san = trust.identity.san_for(tag);
    let san_ok = leaf
        .subject_alternative_name()
        .ok()
        .flatten()
        .is_some_and(|ext| {
            ext.value
                .general_names
                .iter()
                .any(|g| matches!(g, GeneralName::URI(u) if *u == want_san))
        });
    if !san_ok {
        return Err(bad(
            "the signer is not this project's release workflow for this version",
        ));
    }
    let issuer_ok = leaf.extensions().iter().any(|e| {
        let oid = e.oid.to_id_string();
        (oid == OID_ISSUER_V1 || oid == OID_ISSUER_V2)
            && der_utf8(e.value).as_deref() == Some(trust.identity.oidc_issuer.as_str())
    });
    if !issuer_ok {
        return Err(bad("the signing identity was not issued by GitHub Actions"));
    }

    // 4. the signature itself
    UnparsedPublicKey::new(
        &ECDSA_P256_SHA256_ASN1,
        spki_point(&leaf.tbs_certificate.subject_pki)?,
    )
    .verify(artifact, &sig)
    .map_err(|_| bad("the signature does not verify"))?;

    Ok(Verified {
        signer: want_san,
        integrated_time: integrated,
    })
}

fn pem_to_der(pem: &[u8]) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(pem).ok()?;
    let body: String = text
        .lines()
        .filter(|l| !l.starts_with("-----"))
        .map(str::trim)
        .collect();
    B64.decode(body).ok()
}

/// Walks from the leaf to a pinned self-signed root through pinned certificates, checking each
/// signature and that every certificate was valid at `at` (Unix seconds).
fn check_chain(leaf: &X509Certificate<'_>, at: i64, trust: &TrustRoot) -> Result<(), UpdateError> {
    let cas: Vec<X509Certificate<'_>> = trust
        .fulcio
        .iter()
        .filter_map(|d| X509Certificate::from_der(d).ok().map(|(_, c)| c))
        .collect();
    let valid = |c: &X509Certificate<'_>| {
        let v = c.validity();
        v.not_before.timestamp() <= at && at <= v.not_after.timestamp()
    };
    if !valid(leaf) {
        return Err(bad(
            "the certificate was not valid when the file was signed",
        ));
    }
    let mut cur = leaf;
    for _ in 0..4 {
        let issuer = cas
            .iter()
            .find(|c| {
                c.subject() == cur.issuer() && cur.verify_signature(Some(c.public_key())).is_ok()
            })
            .ok_or_else(|| bad("the certificate does not come from Sigstore"))?;
        if !valid(issuer) {
            return Err(bad(
                "a Sigstore certificate was not valid when the file was signed",
            ));
        }
        if issuer.subject() == issuer.issuer() {
            // a root: it signs itself
            return issuer
                .verify_signature(None)
                .map_err(|_| bad("the Sigstore root does not verify"));
        }
        cur = issuer;
    }
    Err(bad("the certificate chain is too long"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUMS: &[u8] = include_bytes!("../tests/fixtures/SHA256SUMS");
    const BUNDLE: &[u8] = include_bytes!("../tests/fixtures/SHA256SUMS.sigstore.json");

    #[test]
    fn the_real_release_signature_verifies() {
        let v = verify_bundle(BUNDLE, SUMS, "v0.13.1", &TrustRoot::production()).unwrap();
        assert_eq!(
            v.signer,
            "https://github.com/adhadse/Bookx/.github/workflows/release.yml@refs/tags/v0.13.1"
        );
        assert!(v.integrated_time > 1_700_000_000);
    }

    #[test]
    fn changed_content_does_not_verify() {
        let mut s = SUMS.to_vec();
        s[0] = if s[0] == b'0' { b'1' } else { b'0' };
        let e = verify_bundle(BUNDLE, &s, "v0.13.1", &TrustRoot::production()).unwrap_err();
        assert!(matches!(e, UpdateError::Verify(_)));
        assert!(verify_bundle(BUNDLE, b"", "v0.13.1", &TrustRoot::production()).is_err());
    }

    #[test]
    fn another_tag_does_not_verify() {
        // a signature made for one release cannot vouch for another
        for tag in ["v0.13.0", "v0.14.0", "v0.13.1x", "", "main"] {
            assert!(
                verify_bundle(BUNDLE, SUMS, tag, &TrustRoot::production()).is_err(),
                "{tag}"
            );
        }
    }

    #[test]
    fn another_repository_or_workflow_does_not_verify() {
        let mut t = TrustRoot::production();
        t.identity.repo = "someone/Else".into();
        assert!(verify_bundle(BUNDLE, SUMS, "v0.13.1", &t).is_err());
        let mut t = TrustRoot::production();
        t.identity.workflow_path = ".github/workflows/ci.yml".into();
        assert!(verify_bundle(BUNDLE, SUMS, "v0.13.1", &t).is_err());
        let mut t = TrustRoot::production();
        t.identity.oidc_issuer = "https://evil.example".into();
        assert!(verify_bundle(BUNDLE, SUMS, "v0.13.1", &t).is_err());
    }

    #[test]
    fn an_unknown_log_or_ca_does_not_verify() {
        let mut t = TrustRoot::production();
        t.rekor.clear();
        assert!(verify_bundle(BUNDLE, SUMS, "v0.13.1", &t).is_err());
        let mut t = TrustRoot::production();
        t.fulcio.clear();
        assert!(verify_bundle(BUNDLE, SUMS, "v0.13.1", &t).is_err());
        let mut t = TrustRoot::production();
        // the intermediate alone is not a chain to a root
        t.fulcio.truncate(1);
        assert!(verify_bundle(BUNDLE, SUMS, "v0.13.1", &t).is_err());
    }

    fn edited(f: impl FnOnce(&mut Value)) -> Vec<u8> {
        let mut v: Value = serde_json::from_slice(BUNDLE).unwrap();
        f(&mut v);
        serde_json::to_vec(&v).unwrap()
    }

    #[test]
    fn a_tampered_bundle_does_not_verify() {
        let t = TrustRoot::production();
        // another signature
        let b = edited(|v| {
            let s = v["messageSignature"]["signature"]
                .as_str()
                .unwrap()
                .to_string();
            let mut raw = B64.decode(s).unwrap();
            let n = raw.len() - 1;
            raw[n] ^= 1;
            v["messageSignature"]["signature"] = B64.encode(raw).into();
        });
        assert!(verify_bundle(&b, SUMS, "v0.13.1", &t).is_err());
        // another log time (the log signature covers it)
        let b = edited(|v| {
            v["verificationMaterial"]["tlogEntries"][0]["integratedTime"] = "1".into();
        });
        assert!(verify_bundle(&b, SUMS, "v0.13.1", &t).is_err());
        // another log body
        let b = edited(|v| {
            v["verificationMaterial"]["tlogEntries"][0]["canonicalizedBody"] = "e30=".into();
        });
        assert!(verify_bundle(&b, SUMS, "v0.13.1", &t).is_err());
        // another certificate
        let b = edited(|v| {
            let c = v["verificationMaterial"]["certificate"]["rawBytes"]
                .as_str()
                .unwrap()
                .to_string();
            let mut raw = B64.decode(c).unwrap();
            let n = raw.len() / 2;
            raw[n] ^= 1;
            v["verificationMaterial"]["certificate"]["rawBytes"] = B64.encode(raw).into();
        });
        assert!(verify_bundle(&b, SUMS, "v0.13.1", &t).is_err());
        // no log entry at all
        let b = edited(|v| {
            v["verificationMaterial"]["tlogEntries"] = Value::Array(vec![]);
        });
        assert!(verify_bundle(&b, SUMS, "v0.13.1", &t).is_err());
    }

    #[test]
    fn junk_is_an_error_and_never_a_panic() {
        let t = TrustRoot::production();
        for b in [
            &b""[..],
            b"{}",
            b"[]",
            b"null",
            b"\xff\xfe",
            b"{\"mediaType\":1}",
        ] {
            assert!(verify_bundle(b, SUMS, "v0.13.1", &t).is_err());
        }
        let truncated = &BUNDLE[..BUNDLE.len() / 2];
        assert!(verify_bundle(truncated, SUMS, "v0.13.1", &t).is_err());
    }

    #[test]
    fn sums_are_parsed_strictly() {
        let h = "a".repeat(64);
        let text = format!(
            "{h}  bookx-1.0.0.zip\n{h} *star.tar.gz\nshort  x\n{h}  ../evil\n{} bad.zip\n\n",
            "g".repeat(64)
        );
        let m = parse_sums(&text);
        assert_eq!(m.len(), 2);
        assert_eq!(m["bookx-1.0.0.zip"], h);
        assert_eq!(m["star.tar.gz"], h);
        // the real file
        let real = parse_sums(std::str::from_utf8(SUMS).unwrap());
        assert_eq!(real.len(), 7);
        assert_eq!(real["bookx-0.13.1-linux-x86_64.tar.gz"].len(), 64);
    }

    #[test]
    fn sha256_and_hex() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}

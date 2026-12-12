//! Bounded, read-only Sun JKS v1/v2 compatibility. No Java runtime or key files.
use std::{collections::HashSet, fs::File, io::Read, path::Path};

use ring::digest::{Context, SHA1_FOR_LEGACY_USE_ONLY};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

use crate::error::{Error, Result};

mod crypto;
mod pkcs12;

const MAX_STORE: usize = 16 * 1024 * 1024;
const MAX_BLOB: usize = 1024 * 1024;
const MAX_ENTRIES: usize = 1024;
const MAX_CHAIN: usize = 64;
const KEY_OID: &[u8] = &[0x2b, 6, 1, 4, 1, 0x2a, 2, 0x11, 1, 1];

fn invalid(reason: &str) -> Error {
    Error::Config(format!("JKS: {reason}"))
}

pub struct Store {
    pub certs: Vec<Vec<u8>>,
    keys: Vec<KeyEntry>,
    kind: StoreKind,
    cert_links: Vec<pkcs12::CertLink>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StoreKind {
    Jks,
    Jceks,
    Pkcs12,
}

struct KeyEntry {
    alias: String,
    protected: Zeroizing<Vec<u8>>,
    chain: Vec<Vec<u8>>,
    plain: bool,
    key_id: Option<Vec<u8>>,
}

pub type Identity = (Vec<Vec<u8>>, Zeroizing<Vec<u8>>);

fn password_bytes(password: &str) -> Zeroizing<Vec<u8>> {
    Zeroizing::new(password.encode_utf16().flat_map(u16::to_be_bytes).collect())
}

fn sha1(parts: &[&[u8]]) -> ring::digest::Digest {
    let mut hash = Context::new(&SHA1_FOR_LEGACY_USE_ONLY);
    for part in parts {
        hash.update(part);
    }
    hash.finish()
}

struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8]> {
        let (head, tail) = self
            .0
            .split_at_checked(len)
            .ok_or_else(|| invalid("truncated input"))?;
        self.0 = tail;
        Ok(head)
    }
    fn u32(&mut self) -> Result<u32> {
        let bytes = self.take(4)?;
        Ok(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }
    fn count(&mut self, limit: usize) -> Result<usize> {
        let count = self.u32()? as usize;
        if count > limit {
            return Err(invalid("declared length/count exceeds limit"));
        }
        Ok(count)
    }
    fn blob(&mut self) -> Result<Vec<u8>> {
        let count = self.count(MAX_BLOB)?;
        Ok(self.take(count)?.to_vec())
    }
    fn utf(&mut self) -> Result<String> {
        let len = self.take(2)?;
        let len = u16::from_be_bytes([len[0], len[1]]) as usize;
        let mut input = Reader(self.take(len)?);
        let mut units = Vec::with_capacity(len);
        while !input.0.is_empty() {
            let first = input.take(1)?[0];
            let unit = match first {
                1..=0x7f => u16::from(first),
                0xc0..=0xdf => {
                    let next = input.take(1)?[0];
                    if next & 0xc0 != 0x80 {
                        return Err(invalid("invalid modified UTF-8"));
                    }
                    let unit = (u16::from(first & 0x1f) << 6) | u16::from(next & 0x3f);
                    if unit != 0 && unit < 0x80 {
                        return Err(invalid("overlong modified UTF-8"));
                    }
                    unit
                }
                0xe0..=0xef => {
                    let tail = input.take(2)?;
                    if tail.iter().any(|b| b & 0xc0 != 0x80) {
                        return Err(invalid("invalid modified UTF-8"));
                    }
                    let unit = (u16::from(first & 15) << 12)
                        | (u16::from(tail[0] & 63) << 6)
                        | u16::from(tail[1] & 63);
                    if unit < 0x800 {
                        return Err(invalid("overlong modified UTF-8"));
                    }
                    unit
                }
                _ => return Err(invalid("invalid modified UTF-8")),
            };
            units.push(unit);
        }
        String::from_utf16(&units).map_err(|_| invalid("unpaired alias surrogate"))
    }
    fn cert(&mut self, version: u32) -> Result<Vec<u8>> {
        if version == 2 && !matches!(self.utf()?.as_str(), "X.509" | "X509") {
            return Err(invalid("unsupported certificate type"));
        }
        self.blob()
    }
    fn der(&mut self, tag: u8) -> Result<&'a [u8]> {
        if self.take(1)?[0] != tag {
            return Err(invalid("malformed key DER tag"));
        }
        let first = self.take(1)?[0];
        let len = if first < 128 {
            usize::from(first)
        } else {
            let count = usize::from(first & 127);
            if count == 0 || count > 4 {
                return Err(invalid("invalid DER length"));
            }
            let bytes = self.take(count)?;
            if bytes[0] == 0 {
                return Err(invalid("noncanonical DER length"));
            }
            let len = bytes
                .iter()
                .fold(0_usize, |n, b| (n << 8) | usize::from(*b));
            if len < 128 {
                return Err(invalid("noncanonical DER length"));
            }
            len
        };
        self.take(len)
    }
    fn tlv(&mut self, tag: u8) -> Result<&'a [u8]> {
        let before = self.0;
        self.der(tag)?;
        Ok(&before[..before.len() - self.0.len()])
    }
    fn integer(&mut self, maximum: u32) -> Result<u32> {
        let bytes = self.der(2)?;
        if bytes.is_empty()
            || bytes.len() > 5
            || bytes[0] & 0x80 != 0
            || (bytes.len() > 1 && bytes[0] == 0 && bytes[1] & 0x80 == 0)
        {
            return Err(invalid("invalid bounded DER integer"));
        }
        let mut value = 0_u32;
        for byte in bytes {
            value = value
                .checked_mul(256)
                .and_then(|n| n.checked_add(u32::from(*byte)))
                .ok_or_else(|| invalid("DER integer exceeds limit"))?;
        }
        if value > maximum {
            return Err(invalid("DER integer exceeds limit"));
        }
        Ok(value)
    }
    fn end(&self) -> Result<()> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(invalid("unexpected trailing data"))
        }
    }
}

impl Store {
    pub(crate) fn load(path: &Path, password: &str) -> Result<Self> {
        Self::load_format(path, "JKS", password)
    }

    pub(crate) fn load_format(path: &Path, format: &str, password: &str) -> Result<Self> {
        let mut bytes = Zeroizing::new(Vec::new());
        File::open(path)?
            .take((MAX_STORE + 1) as u64)
            .read_to_end(&mut bytes)?;
        let kind = if format.eq_ignore_ascii_case("JKS") {
            StoreKind::Jks
        } else if format.eq_ignore_ascii_case("JCEKS") {
            StoreKind::Jceks
        } else if format.eq_ignore_ascii_case("PKCS12") {
            StoreKind::Pkcs12
        } else {
            return Err(invalid("unsupported store format"));
        };
        let result = match kind {
            StoreKind::Pkcs12 => pkcs12::parse(&bytes, password),
            StoreKind::Jks => Self::parse(&bytes, password),
            StoreKind::Jceks => Self::parse_kind(&bytes, password, kind),
        };
        result.map_err(|error| relabel(error, kind))
    }

    fn parse(bytes: &[u8], password: &str) -> Result<Self> {
        Self::parse_kind(bytes, password, StoreKind::Jks)
    }
    fn parse_kind(bytes: &[u8], password: &str, kind: StoreKind) -> Result<Self> {
        if bytes.len() > MAX_STORE {
            return Err(invalid("store exceeds 16 MiB limit"));
        }
        let mut header = Reader(bytes);
        match (kind, header.u32()?) {
            (StoreKind::Jks, 0xfeed_feed) | (StoreKind::Jceks, 0xcece_cece) => {}
            _ => return Err(invalid("store magic does not match explicit type")),
        }
        let version = header.u32()?;
        if !matches!(version, 1 | 2) {
            return Err(invalid("unsupported store version"));
        }
        let boundary = bytes
            .len()
            .checked_sub(20)
            .filter(|n| *n >= 12)
            .ok_or_else(|| invalid("missing store digest"))?;
        let (body, stored) = bytes.split_at(boundary);
        let password = password_bytes(password);
        if !bool::from(
            sha1(&[&password, b"Mighty Aphrodite", body])
                .as_ref()
                .ct_eq(stored),
        ) {
            return Err(invalid(
                "store integrity check failed (wrong store password or modified data)",
            ));
        }
        let mut input = Reader(&body[8..]);
        let count = input.count(MAX_ENTRIES)?;
        let mut aliases = HashSet::new();
        let mut store = Self {
            certs: Vec::new(),
            keys: Vec::new(),
            kind,
            cert_links: Vec::new(),
        };
        for _ in 0..count {
            let tag = input.u32()?;
            let alias = input.utf()?.to_lowercase();
            if !aliases.insert(alias.clone()) {
                return Err(invalid("duplicate alias"));
            }
            input.take(8)?; // Signed Java epoch milliseconds; never used for allocation.
            match tag {
                1 => {
                    let key = input.blob()?;
                    let count = input.count(MAX_CHAIN)?;
                    let mut chain = Vec::new();
                    for _ in 0..count {
                        chain.push(input.cert(version)?);
                    }
                    store.keys.push(KeyEntry {
                        alias,
                        protected: Zeroizing::new(key),
                        chain,
                        plain: false,
                        key_id: None,
                    });
                }
                2 => store.certs.push(input.cert(version)?),
                _ => return Err(invalid("unsupported entry type")),
            }
        }
        input.end()?;
        Ok(store)
    }

    pub(crate) fn identity(&self, password: &str) -> Result<Identity> {
        self.identity_with_alias(password, None)
    }

    pub(crate) fn identity_with_alias(
        &self,
        password: &str,
        alias: Option<&str>,
    ) -> Result<Identity> {
        self.identity_inner(password, alias)
            .map_err(|error| relabel(error, self.kind))
    }

    fn identity_inner(&self, password: &str, alias: Option<&str>) -> Result<Identity> {
        let entry = if let Some(alias) = alias {
            let alias = alias.to_lowercase();
            self.keys
                .iter()
                .find(|entry| entry.alias == alias)
                .ok_or_else(|| invalid("selected alias does not identify a private key entry"))?
        } else {
            if self.keys.len() != 1 {
                return Err(invalid(
                    "keystore requires exactly one private key entry or explicit ssl.keystore.alias",
                ));
            }
            &self.keys[0]
        };
        let KeyEntry {
            protected, chain, ..
        } = entry;
        if self.kind == StoreKind::Pkcs12 {
            return pkcs12::identity(self, entry, password);
        }
        if chain.is_empty() {
            return Err(invalid("private key has no certificate chain"));
        }
        if self.kind == StoreKind::Jceks {
            let key = crypto::jceks(protected, password)?;
            validate_private_key(&key)?;
            pkcs12::check_leaf(&key, &chain[0])?;
            return Ok((chain.clone(), key));
        }
        let mut outer = Reader(protected);
        let mut seq = Reader(outer.der(0x30)?);
        outer.end()?;
        let mut algorithm = Reader(seq.der(0x30)?);
        if algorithm.der(6)? != KEY_OID {
            return Err(invalid("unsupported private key protection algorithm"));
        }
        if !algorithm.0.is_empty() && !algorithm.der(5)?.is_empty() {
            return Err(invalid("invalid key algorithm parameters"));
        }
        algorithm.end()?;
        let encrypted = seq.der(4)?;
        seq.end()?;
        if encrypted.len() < 40 {
            return Err(invalid("truncated protected private key"));
        }
        let password = password_bytes(password);
        let salt = &encrypted[..20];
        let ciphertext = &encrypted[20..encrypted.len() - 20];
        let mut digest = sha1(&[&password, salt]);
        let mut key = Zeroizing::new(Vec::with_capacity(ciphertext.len()));
        for chunk in ciphertext.chunks(20) {
            key.extend(chunk.iter().zip(digest.as_ref()).map(|(a, b)| a ^ b));
            digest = sha1(&[&password, digest.as_ref()]);
        }
        if !bool::from(
            sha1(&[&password, &key])
                .as_ref()
                .ct_eq(&encrypted[encrypted.len() - 20..]),
        ) {
            return Err(invalid(
                "private key integrity check failed (wrong key password or modified key)",
            ));
        }
        validate_private_key(&key)?;
        pkcs12::check_leaf(&key, &chain[0])?;
        Ok((chain.clone(), key))
    }
}

fn relabel(error: Error, kind: StoreKind) -> Error {
    match error {
        Error::Config(reason) if kind != StoreKind::Jks => Error::Config(format!(
            "{}: {}",
            if kind == StoreKind::Jceks {
                "JCEKS"
            } else {
                "PKCS12"
            },
            reason.strip_prefix("JKS: ").unwrap_or(&reason)
        )),
        other => other,
    }
}
fn validate_private_key(key: &[u8]) -> Result<()> {
    // Validate outer PKCS#8 framing before passing it to the TLS backend.
    let mut pkcs8 = Reader(key);
    let mut seq = Reader(pkcs8.der(0x30)?);
    pkcs8.end()?;
    if seq.der(2)? != [0] {
        return Err(invalid("unsupported PKCS#8 version"));
    }
    seq.der(0x30)?;
    if seq.der(4)?.is_empty() {
        return Err(invalid("empty private key"));
    }
    if !seq.0.is_empty() {
        // Preserve attributes and AlgorithmIdentifier; native ASN.1 decoding
        // validates their structure without stripping RSA-PSS restrictions.
        seq.der(0xa0)?;
    }
    seq.end()?;
    openssl::pkey::PKey::private_key_from_pkcs8(key)
        .map_err(|_| invalid("invalid or unsupported native PKCS#8 private key"))?;
    Ok(())
}

pub fn pem(label: &str, bytes: &[u8]) -> Zeroizing<String> {
    use base64::Engine;
    let encoded = Zeroizing::new(base64::engine::general_purpose::STANDARD.encode(bytes));
    let mut output = Zeroizing::new(format!("-----BEGIN {label}-----\n"));
    for chunk in encoded.as_bytes().chunks(64) {
        // Base64 is ASCII; avoid fallible UTF conversion and its error payload.
        output.extend(chunk.iter().map(|b| char::from(*b)));
        output.push('\n');
    }
    output.push_str("-----END ");
    output.push_str(label);
    output.push_str("-----\n");
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::rand::SecureRandom;

    #[test]
    #[ignore = "requires test-jks.sh --algorithms-only Java oracle export"]
    fn java_key_algorithms_selection_matches_oracle() {
        use base64::Engine;
        use std::fmt::Write;
        let root = std::path::PathBuf::from(
            std::env::var_os("NATIVE_KEY_ALGORITHM_ORACLE_DIR").expect("oracle directory"),
        );
        for name in ["ed25519", "ed448", "rsa-pss", "dsa"] {
            let expected = std::fs::read_to_string(root.join(format!("{name}.sha256"))).unwrap();
            for (suffix, kind, password) in [
                ("jks", "JKS", "jks-key-password"),
                ("jceks", "JCEKS", "jks-key-password"),
                ("pkcs12", "PKCS12", "jks-key-password"),
                ("native-pkcs12", "PKCS12", "fixture-store"),
            ] {
                let encoded =
                    std::fs::read_to_string(root.join(format!("{name}.{suffix}.b64"))).unwrap();
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(encoded.lines().collect::<String>())
                    .unwrap();
                let store = if kind == "JKS" {
                    Store::parse(&bytes, "fixture-store").unwrap()
                } else if kind == "JCEKS" {
                    Store::parse_kind(&bytes, "fixture-store", StoreKind::Jceks).unwrap()
                } else {
                    pkcs12::parse(&bytes, "fixture-store").unwrap()
                };
                let (_, key) = store
                    .identity_with_alias(password, Some("identity"))
                    .unwrap();
                let actual = ring::digest::digest(&ring::digest::SHA256, &key)
                    .as_ref()
                    .iter()
                    .fold(String::new(), |mut out, byte| {
                        write!(out, "{byte:02x}").unwrap();
                        out
                    });
                assert_eq!(actual, expected.trim(), "{name}/{suffix}");
            }
        }
        let expected = std::fs::read_to_string(root.join("ed25519.sha256")).unwrap();
        for prf in ["hmacWithSHA224", "hmacWithSHA512-224", "hmacWithSHA512-256"] {
            let encoded = std::fs::read_to_string(root.join(format!("{prf}.b64"))).unwrap();
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(encoded.lines().collect::<String>())
                .unwrap();
            let mut outer = Reader(&bytes);
            let mut inner = Reader(outer.der(0x30).unwrap());
            outer.end().unwrap();
            let algorithm = inner.tlv(0x30).unwrap();
            let ciphertext = inner.der(4).unwrap();
            inner.end().unwrap();
            let key = crypto::pbe(algorithm, ciphertext, "jks-key-password").unwrap();
            validate_private_key(&key).unwrap();
            let actual = ring::digest::digest(&ring::digest::SHA256, &key)
                .as_ref()
                .iter()
                .fold(String::new(), |mut out, byte| {
                    write!(out, "{byte:02x}").unwrap();
                    out
                });
            assert_eq!(actual, expected.trim(), "{prf}");
        }
    }

    #[test]
    fn native_pkcs8_preserves_algorithms_and_accepts_attributes() {
        use openssl::{
            pkey::{Id, PKey},
            pkey_ctx::PkeyCtx,
        };
        let mut pss = PkeyCtx::new_id(Id::RSA_PSS).unwrap();
        pss.keygen_init().unwrap();
        pss.set_rsa_keygen_bits(2048).unwrap();
        let keys = [
            PKey::generate_ed25519().unwrap(),
            PKey::generate_ed448().unwrap(),
            pss.keygen().unwrap(),
        ];
        for private in keys {
            let key = Zeroizing::new(private.private_key_to_pkcs8().unwrap());
            validate_private_key(&key).unwrap();
            let decoded = PKey::private_key_from_pkcs8(&key).unwrap();
            assert_eq!(decoded.id(), private.id());
            assert!(decoded.public_eq(&private));
            let mut reader = Reader(&key);
            let mut body = Zeroizing::new(reader.der(0x30).unwrap().to_vec());
            // PKCS9 friendlyName attribute, BMPString "a"; not merely an
            // empty attributes set. TLS does not need to interpret its value.
            body.extend_from_slice(&[
                0xa0, 0x13, 0x30, 0x11, 6, 9, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 9, 20, 0x31,
                4, 0x1e, 2, 0, 0x61,
            ]);
            let length = body.len().to_be_bytes();
            let length = &length[length.iter().position(|b| *b != 0).unwrap()..];
            let mut attributes = Zeroizing::new(vec![0x30]);
            if body.len() < 128 {
                attributes.push(u8::try_from(body.len()).unwrap());
            } else {
                attributes.push(0x80 | u8::try_from(length.len()).unwrap());
                attributes.extend_from_slice(length);
            }
            attributes.extend_from_slice(&body);
            validate_private_key(&attributes).unwrap();
            attributes.push(0);
            assert!(validate_private_key(&attributes).is_err());
        }
    }

    #[test]
    fn jks_selected_key_must_match_its_actual_leaf_certificate() {
        use base64::Engine;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(
                include_str!("../tests/fixtures/kafka-jks/multi-key.b64")
                    .lines()
                    .collect::<String>(),
            )
            .unwrap();
        let mut store = Store::parse(&bytes, "alias-store-password").unwrap();
        let rsa = store
            .keys
            .iter()
            .position(|key| key.alias == "rsa-client")
            .unwrap();
        let ec = store
            .keys
            .iter()
            .position(|key| key.alias == "ec-client")
            .unwrap();
        store.keys[rsa].chain = store.keys[ec].chain.clone();
        assert!(
            store
                .identity_with_alias("rsa-key-password", Some("rsa-client"))
                .is_err()
        );
        assert!(
            store
                .identity_with_alias("ec-key-password", Some("ec-client"))
                .is_ok()
        );
    }

    #[test]
    fn openjdk_oracles_non_ascii_passwords_rsa_ec_and_aliases() {
        use base64::Engine;
        for encoded in [
            include_str!("../tests/fixtures/kafka-jks/client-unicode.b64"),
            include_str!("../tests/fixtures/kafka-jks/ec-client-unicode.b64"),
        ] {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(encoded.lines().collect::<String>())
                .unwrap();
            let store = Store::parse(&bytes, "密碼🔑").unwrap();
            assert!(Store::parse(&bytes, "wrong").is_err());
            let (chain, key) = store.identity("鍵🔐").unwrap();
            assert!(!chain.is_empty());
            assert!(!key.is_empty());
            assert!(store.identity("wrong").is_err());
            let config = krafka::auth::TlsConfig::new().with_client_cert_der(chain, key.to_vec());
            let debug = format!("{config:?}");
            assert!(!debug.contains(&*pem("PRIVATE KEY", &key)));
            assert!(!debug.contains(&format!("{:?}", key.as_slice())));
            assert!(!debug.contains("PRIVATE KEY"));
        }
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(
                include_str!("../tests/fixtures/kafka-jks/server-ca.b64")
                    .lines()
                    .collect::<String>(),
            )
            .unwrap();
        assert_eq!(
            Store::parse(&bytes, "jks-store-password")
                .unwrap()
                .certs
                .len(),
            1
        );
    }

    #[test]
    fn multi_key_selection_matches_java_private_keys_and_certificates() {
        use base64::Engine;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(
                include_str!("../tests/fixtures/kafka-jks/multi-key.b64")
                    .lines()
                    .collect::<String>(),
            )
            .unwrap();
        let store = Store::parse(&bytes, "alias-store-password").unwrap();
        let expected: serde_json::Value = serde_json::from_str(include_str!(
            "../tests/fixtures/kafka-jks/multi-key-oracle.json"
        ))
        .unwrap();
        assert!(store.identity("rsa-key-password").is_err());
        for row in expected.as_array().unwrap() {
            let alias = row["alias"].as_str().unwrap();
            let password = if alias == "rsa-client" {
                "rsa-key-password"
            } else {
                "ec-key-password"
            };
            for selection in [alias.to_owned(), alias.to_uppercase()] {
                let (chain, key) = store
                    .identity_with_alias(password, Some(&selection))
                    .unwrap();
                let hex = |bytes: &[u8]| {
                    use std::fmt::Write as _;
                    ring::digest::digest(&ring::digest::SHA256, bytes)
                        .as_ref()
                        .iter()
                        .fold(String::new(), |mut output, byte| {
                            write!(output, "{byte:02x}").unwrap();
                            output
                        })
                };
                assert_eq!(hex(&key), row["key_sha256"].as_str().unwrap());
                assert_eq!(hex(&chain[0]), row["cert_sha256"].as_str().unwrap());
                assert!(
                    store
                        .identity_with_alias("wrong", Some(&selection))
                        .is_err()
                );
            }
        }
        for alias in ["missing", "cert-only", "", "PASSWORD-SECRET-MARKER"] {
            let error = store
                .identity_with_alias("PASSWORD-SECRET-MARKER", Some(alias))
                .unwrap_err();
            assert!(!error.to_string().contains("PASSWORD-SECRET-MARKER"));
        }
        assert!(Store::parse(&bytes, "wrong").is_err());
    }

    #[test]
    fn native_store_java_formats_empty_passwords_and_selected_keys() {
        use base64::Engine;
        let cases = [
            (
                include_str!("../tests/fixtures/kafka-jks/jceks-multi.b64"),
                "format-store-password",
                "rsa-key-password",
                StoreKind::Jceks,
            ),
            (
                include_str!("../tests/fixtures/kafka-jks/jceks-unicode.b64"),
                "密碼🔑",
                "rsa-key-password",
                StoreKind::Jceks,
            ),
            (
                include_str!("../tests/fixtures/kafka-jks/jceks-empty.b64"),
                "",
                "",
                StoreKind::Jceks,
            ),
            (
                include_str!("../tests/fixtures/kafka-jks/pkcs12-multi.b64"),
                "format-store-password",
                "rsa-key-password",
                StoreKind::Pkcs12,
            ),
            (
                include_str!("../tests/fixtures/kafka-jks/pkcs12-empty.b64"),
                "",
                "",
                StoreKind::Pkcs12,
            ),
            (
                include_str!("../tests/fixtures/kafka-jks/pkcs12-legacy.b64"),
                "format-store-password",
                "rsa-key-password",
                StoreKind::Pkcs12,
            ),
        ];
        let expected: serde_json::Value = serde_json::from_str(include_str!(
            "../tests/fixtures/kafka-jks/multi-key-oracle.json"
        ))
        .unwrap();
        for (encoded, password, rsa_password, kind) in cases {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(encoded.lines().collect::<String>())
                .unwrap();
            let parse = |bytes: &[u8], password| {
                if kind == StoreKind::Pkcs12 {
                    pkcs12::parse(bytes, password)
                } else {
                    Store::parse_kind(bytes, password, kind)
                }
            };
            let store = parse(&bytes, password).unwrap();
            assert!(parse(&bytes, "wrong").is_err());
            assert!(store.identity(rsa_password).is_err());
            for row in expected.as_array().unwrap() {
                let alias = row["alias"].as_str().unwrap();
                let key_password = if alias == "rsa-client" {
                    rsa_password
                } else {
                    "ec-key-password"
                };
                let (chain, key) = store
                    .identity_with_alias(key_password, Some(&alias.to_uppercase()))
                    .unwrap();
                let mut hex = String::new();
                for byte in ring::digest::digest(&ring::digest::SHA256, &key).as_ref() {
                    use std::fmt::Write as _;
                    write!(hex, "{byte:02x}").unwrap();
                }
                assert_eq!(hex, row["key_sha256"].as_str().unwrap());
                assert!(!chain.is_empty());
                assert!(store.identity_with_alias("wrong", Some(alias)).is_err());
            }
            for alias in ["missing", "cert-only"] {
                assert!(
                    store
                        .identity_with_alias(rsa_password, Some(alias))
                        .is_err()
                );
            }
            let mut tampered = bytes.clone();
            let middle = tampered.len() / 2;
            tampered[middle] ^= 1;
            assert!(parse(&tampered, password).is_err());
            for length in 0..bytes.len() {
                assert!(parse(&bytes[..length], password).is_err());
            }
        }
    }

    #[test]
    fn native_store_pkcs12_unicode_and_empty_against_native_writer() {
        use base64::Engine;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(
                include_str!("../tests/fixtures/kafka-jks/multi-key.b64")
                    .lines()
                    .collect::<String>(),
            )
            .unwrap();
        let store = Store::parse(&bytes, "alias-store-password").unwrap();
        let (chain, key) = store
            .identity_with_alias("rsa-key-password", Some("rsa-client"))
            .unwrap();
        let private = openssl::pkey::PKey::private_key_from_pkcs8(&key).unwrap();
        let cert = openssl::x509::X509::from_der(&chain[0]).unwrap();
        for (name, password) in [
            ("empty", ""),
            ("unicode", "密碼"),
            ("surrogate", "密碼🔑"),
            ("sha224", "fixture-sha224"),
        ] {
            let mut builder = openssl::pkcs12::Pkcs12::builder();
            builder.name("native-client").pkey(&private).cert(&cert);
            if name == "sha224" {
                builder.mac_md(openssl::hash::MessageDigest::sha224());
            }
            let der = Zeroizing::new(builder.build2(password).unwrap().to_der().unwrap());
            let parsed = pkcs12::parse(&der, password).unwrap();
            let (selected, decrypted) = parsed
                .identity_with_alias(password, Some("NATIVE-CLIENT"))
                .unwrap();
            assert_eq!(decrypted.as_slice(), key.as_slice());
            assert_eq!(selected[0], chain[0]);
            assert!(pkcs12::parse(&der, "wrong").is_err());
            if let Some(path) = std::env::var_os("NATIVE_STORE_ORACLE_EXPORT_DIR") {
                let root = std::path::PathBuf::from(path);
                std::fs::create_dir_all(&root).unwrap();
                std::fs::write(
                    root.join(format!("pkcs12-native-{name}.b64")),
                    base64::engine::general_purpose::STANDARD.encode(&der) + "\n",
                )
                .unwrap();
            }
        }
    }

    fn signed(entries: &[u8], count: u32, password: &str) -> Vec<u8> {
        let mut bytes = Vec::new();
        for word in [0xfeed_feed_u32, 2, count] {
            bytes.extend(word.to_be_bytes());
        }
        bytes.extend_from_slice(entries);
        let password = password_bytes(password);
        let digest = sha1(&[&password, b"Mighty Aphrodite", &bytes]);
        bytes.extend_from_slice(digest.as_ref());
        bytes
    }
    fn certificate(alias: &str) -> Vec<u8> {
        let mut bytes = 2_u32.to_be_bytes().to_vec();
        bytes.extend(u16::try_from(alias.len()).unwrap().to_be_bytes());
        bytes.extend(alias.as_bytes());
        bytes.extend(0_u64.to_be_bytes());
        bytes.extend([0, 5]);
        bytes.extend(b"X.509");
        bytes.extend(1_u32.to_be_bytes());
        bytes.push(0);
        bytes
    }
    #[test]
    fn integrity_passwords_lengths_aliases_and_formats() {
        let entry = certificate("ca");
        for password in ["", "password", "密碼🔑"] {
            let valid = signed(&entry, 1, password);
            assert!(Store::parse(&valid, password).is_ok());
            assert!(Store::parse(&valid, "wrong").is_err());
            for end in 0..valid.len() {
                assert!(Store::parse(&valid[..end], password).is_err());
            }
            let mut changed = valid.clone();
            changed[15] ^= 1;
            assert!(Store::parse(&changed, password).is_err());
        }
        let mut duplicate = entry.clone();
        duplicate.extend(certificate("CA"));
        assert!(Store::parse(&signed(&duplicate, 2, ""), "").is_err());
        assert!(Store::parse(&signed(&[], u32::MAX, ""), "").is_err());
        let mut long = entry.clone();
        let end = long.len();
        long[end - 5..end - 1].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(Store::parse(&signed(&long, 1, ""), "").is_err());
        for magic in [0xcece_cece_u32, 0x3082_0000, 0] {
            let mut bytes = signed(&entry, 1, "");
            bytes[..4].copy_from_slice(&magic.to_be_bytes());
            assert!(Store::parse(&bytes, "").is_err());
        }
        let mut v1_entry = entry;
        // v1 omits the X.509 type string (u16 length plus five bytes).
        v1_entry.drain(16..23);
        let mut v1 = signed(&v1_entry, 1, "");
        v1[4..8].copy_from_slice(&1_u32.to_be_bytes());
        let end = v1.len() - 20;
        let hash = sha1(&[b"Mighty Aphrodite", &v1[..end]]);
        v1[end..].copy_from_slice(hash.as_ref());
        assert_eq!(Store::parse(&v1, "").unwrap().certs, vec![vec![0]]);
    }
    #[test]
    fn valid_integrity_malformed_der_and_arbitrary_inputs_never_panic() {
        for protected in [
            &[0x30, 0][..],
            &[0x30, 0x80],
            &[0x30, 0x82, 0xff, 0xff],
            &[0x30, 2, 0x30, 0],
        ] {
            let mut entry = 1_u32.to_be_bytes().to_vec();
            entry.extend([0, 1, b'x']);
            entry.extend(0_u64.to_be_bytes());
            entry.extend(u32::try_from(protected.len()).unwrap().to_be_bytes());
            entry.extend(protected);
            entry.extend(1_u32.to_be_bytes());
            entry.extend_from_slice(&certificate("c")[15..]);
            let store = Store::parse(&signed(&entry, 1, ""), "").unwrap();
            assert!(store.identity("").is_err());
        }
        for size in 0..256 {
            let mut entry = 1_u32.to_be_bytes().to_vec();
            entry.extend([0, 1, b'x']);
            entry.extend(0_u64.to_be_bytes());
            entry.extend(u32::try_from(size).unwrap().to_be_bytes());
            entry.extend(std::iter::repeat_n(0x30, size));
            entry.extend(1_u32.to_be_bytes());
            entry.extend_from_slice(&certificate("c")[15..]);
            let bytes = signed(&entry, 1, "");
            let store = Store::parse(&bytes, "").unwrap();
            assert!(store.identity("").is_err());
        }
        // Bounded randomized corpus with valid store digests reaches parser
        // paths beyond integrity validation. ring supplies the random source.
        for size in 0..512 {
            let mut bytes = vec![0; size];
            ring::rand::SystemRandom::new().fill(&mut bytes).unwrap();
            let _ = Store::parse(&signed(&bytes, 1, ""), "");
        }
    }
    #[test]
    fn modified_utf_and_der_lengths_are_checked() {
        assert_eq!(Reader(&[0, 2, 0xc0, 0x80]).utf().unwrap(), "\0");
        assert_eq!(
            Reader(&[0, 6, 0xed, 0xa0, 0xbd, 0xed, 0xb4, 0x91])
                .utf()
                .unwrap(),
            "🔑"
        );
        for bytes in [
            &[0, 1, 0][..],
            &[0, 2, 0xc1, 0x81],
            &[0, 3, 0xed, 0xa0, 0x80],
        ] {
            assert!(Reader(bytes).utf().is_err());
        }
        for bytes in [
            &[0x30, 0x80][..],
            &[0x30, 0x81, 1, 0],
            &[0x30, 0x84, 0xff, 0xff, 0xff, 0xff],
        ] {
            assert!(Reader(bytes).der(0x30).is_err());
        }
    }
}

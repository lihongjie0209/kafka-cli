//! Bounded `SafeBag` reader; mandatory MAC, deferred selected-key decryption.
use super::{
    Identity, KeyEntry, MAX_BLOB, MAX_CHAIN, MAX_ENTRIES, MAX_STORE, Reader, Store, StoreKind,
    crypto, invalid, validate_private_key,
};
use crate::error::Result;
use openssl::{pkey::PKey, x509::X509};
use std::collections::HashSet;
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

const DATA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 7, 1];
const ENCRYPTED_DATA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 7, 6];
const BAG: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 12, 10, 1];
const FRIENDLY: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 9, 20];
const KEY_ID: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 9, 21];
const X509_CERT: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 9, 22, 1];

pub(super) struct CertLink {
    alias: Option<String>,
    key_id: Option<Vec<u8>>,
}

fn content(data: &[u8]) -> Result<(&[u8], &[u8])> {
    let mut outer = Reader(data);
    let mut seq = Reader(outer.der(0x30)?);
    outer.end()?;
    let oid = seq.der(6)?;
    let explicit = seq.der(0xa0)?;
    seq.end()?;
    Ok((oid, explicit))
}
pub(super) fn parse(bytes: &[u8], password: &str) -> Result<Store> {
    if bytes.len() > MAX_STORE {
        return Err(invalid("store exceeds 16 MiB limit"));
    }
    let mut input = Reader(bytes);
    let mut pfx = Reader(input.der(0x30)?);
    input.end()?;
    if pfx.integer(3)? != 3 {
        return Err(invalid("unsupported PKCS12 version"));
    }
    let (oid, value) = content(pfx.tlv(0x30)?)?;
    if oid != DATA {
        return Err(invalid("unsupported PKCS12 outer content type"));
    }
    let mut value = Reader(value);
    let authenticated = value.der(4)?;
    value.end()?;
    if pfx.0.is_empty() {
        return Err(invalid("PKCS12 integrity MAC is required"));
    }
    let mut mac = Reader(pfx.der(0x30)?);
    pfx.end()?;
    let mut digest_info = Reader(mac.der(0x30)?);
    let digest = crypto::digest_algorithm(digest_info.tlv(0x30)?, false)?;
    let stored = digest_info.der(4)?;
    digest_info.end()?;
    let salt = mac.der(4)?;
    let iterations = if mac.0.is_empty() {
        1
    } else {
        mac.integer(crypto::MAX_ITERATIONS)?
    };
    mac.end()?;
    let expected = crypto::mac(password, salt, iterations, digest, authenticated)?;
    if !bool::from(expected.as_slice().ct_eq(stored)) {
        return Err(invalid(
            "store integrity check failed (wrong store password or modified data)",
        ));
    }
    let mut store = Store {
        certs: Vec::new(),
        keys: Vec::new(),
        kind: StoreKind::Pkcs12,
        cert_links: Vec::new(),
    };
    let mut authenticated = Reader(authenticated);
    let mut safes = Reader(authenticated.der(0x30)?);
    authenticated.end()?;
    let mut count = 0;
    let mut safe_count = 0;
    while !safes.0.is_empty() {
        safe_count += 1;
        if safe_count > MAX_ENTRIES {
            return Err(invalid("too many authenticated safes"));
        }
        let (oid, value) = content(safes.tlv(0x30)?)?;
        if oid == DATA {
            let mut value = Reader(value);
            let data = value.der(4)?;
            value.end()?;
            bags(data, &mut store, &mut count, 0)?;
        } else if oid == ENCRYPTED_DATA {
            let mut value = Reader(value);
            let mut encrypted = Reader(value.der(0x30)?);
            value.end()?;
            if encrypted.integer(0)? != 0 {
                return Err(invalid("unsupported encrypted-safe version"));
            }
            let mut info = Reader(encrypted.der(0x30)?);
            encrypted.end()?;
            if info.der(6)? != DATA {
                return Err(invalid("unsupported encrypted-safe content"));
            }
            let algorithm = info.tlv(0x30)?;
            let data = info.der(0x80)?;
            info.end()?;
            let plaintext = crypto::pbe(algorithm, data, password)?;
            if plaintext.len() > MAX_STORE {
                return Err(invalid("decrypted safe exceeds limit"));
            }
            bags(&plaintext, &mut store, &mut count, 0)?;
        } else {
            return Err(invalid("unsupported authenticated safe content"));
        }
    }
    let mut aliases = HashSet::new();
    for entry in &store.keys {
        if !aliases.insert(&entry.alias) {
            return Err(invalid("duplicate private-key alias"));
        }
    }
    Ok(store)
}

fn attributes(data: &[u8]) -> Result<CertLink> {
    let mut result = CertLink {
        alias: None,
        key_id: None,
    };
    if data.is_empty() {
        return Ok(result);
    }
    let mut outer = Reader(data);
    let mut attrs = Reader(outer.der(0x31)?);
    outer.end()?;
    let mut count = 0;
    while !attrs.0.is_empty() {
        count += 1;
        if count > 32 {
            return Err(invalid("too many bag attributes"));
        }
        let mut attr = Reader(attrs.der(0x30)?);
        let oid = attr.der(6)?;
        let mut values = Reader(attr.der(0x31)?);
        attr.end()?;
        if oid == FRIENDLY {
            if result.alias.is_some() {
                return Err(invalid("duplicate friendlyName attribute"));
            }
            let bytes = values.der(0x1e)?;
            values.end()?;
            if bytes.len() > 65_534 || bytes.len() % 2 != 0 {
                return Err(invalid("invalid friendlyName length"));
            }
            let units = bytes
                .chunks_exact(2)
                .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
                .collect::<Vec<_>>();
            result.alias = Some(
                String::from_utf16(&units)
                    .map_err(|_| invalid("unpaired friendlyName surrogate"))?
                    .to_lowercase(),
            );
        } else if oid == KEY_ID {
            if result.key_id.is_some() {
                return Err(invalid("duplicate localKeyId attribute"));
            }
            let id = values.der(4)?;
            values.end()?;
            if id.len() > 128 {
                return Err(invalid("localKeyId exceeds limit"));
            }
            result.key_id = Some(id.to_vec());
        } else {
            while !values.0.is_empty() {
                let tag = values.0[0];
                values.der(tag)?;
            }
        }
    }
    Ok(result)
}

fn bags(bytes: &[u8], store: &mut Store, count: &mut usize, depth: usize) -> Result<()> {
    if depth > 8 {
        return Err(invalid("safe-bag recursion exceeds limit"));
    }
    let mut outer = Reader(bytes);
    let mut contents = Reader(outer.der(0x30)?);
    outer.end()?;
    while !contents.0.is_empty() {
        *count += 1;
        if *count > MAX_ENTRIES {
            return Err(invalid("too many safe bags"));
        }
        let mut bag = Reader(contents.der(0x30)?);
        let oid = bag.der(6)?;
        let value = bag.der(0xa0)?;
        let attrs = attributes(bag.0)?;
        if !oid.starts_with(BAG) || oid.len() != BAG.len() + 1 {
            return Err(invalid("unsupported bag OID"));
        }
        match oid[BAG.len()] {
            1 | 2 => {
                if value.len() > MAX_BLOB {
                    return Err(invalid("private key blob exceeds limit"));
                }
                let alias = attrs
                    .alias
                    .unwrap_or_else(|| (store.keys.len() + 1).to_string());
                store.keys.push(KeyEntry {
                    alias,
                    protected: Zeroizing::new(value.to_vec()),
                    chain: Vec::new(),
                    plain: oid[BAG.len()] == 1,
                    key_id: attrs.key_id,
                });
            }
            3 => {
                let mut value = Reader(value);
                let mut cert = Reader(value.der(0x30)?);
                value.end()?;
                if cert.der(6)? != X509_CERT {
                    return Err(invalid("unsupported certificate bag type"));
                }
                let mut explicit = Reader(cert.der(0xa0)?);
                cert.end()?;
                let der = explicit.der(4)?;
                explicit.end()?;
                if der.len() > MAX_BLOB {
                    return Err(invalid("certificate exceeds limit"));
                }
                let mut framing = Reader(der);
                framing.der(0x30)?;
                framing.end()?;
                X509::from_der(der).map_err(|_| invalid("malformed certificate DER"))?;
                store.certs.push(der.to_vec());
                store.cert_links.push(attrs);
            }
            6 => bags(value, store, count, depth + 1)?,
            _ => return Err(invalid("unsupported non-TLS safe-bag type")),
        }
    }
    Ok(())
}

pub(super) fn check_leaf(key: &[u8], certificate: &[u8]) -> Result<()> {
    let key = PKey::private_key_from_pkcs8(key).map_err(|_| invalid("malformed private key"))?;
    let cert = X509::from_der(certificate).map_err(|_| invalid("malformed certificate"))?;
    let public = cert
        .public_key()
        .map_err(|_| invalid("invalid certificate public key"))?;
    if !key.public_eq(&public) {
        return Err(invalid("selected key does not match its certificate"));
    }
    Ok(())
}

fn decrypt_entry(entry: &KeyEntry, password: &str) -> Result<Zeroizing<Vec<u8>>> {
    if entry.plain {
        Ok(Zeroizing::new(entry.protected.to_vec()))
    } else {
        let mut outer = Reader(&entry.protected);
        let mut protected = Reader(outer.der(0x30)?);
        outer.end()?;
        let algorithm = protected.tlv(0x30)?;
        let encrypted = protected.der(4)?;
        protected.end()?;
        crypto::pbe(algorithm, encrypted, password)
    }
}

pub(super) fn identity(store: &Store, entry: &KeyEntry, password: &str) -> Result<Identity> {
    let key = decrypt_entry(entry, password)?;
    validate_private_key(&key)?;
    let private =
        PKey::private_key_from_pkcs8(&key).map_err(|_| invalid("malformed private key"))?;
    let certs = store
        .certs
        .iter()
        .map(|cert| X509::from_der(cert).map_err(|_| invalid("malformed certificate")))
        .collect::<Result<Vec<_>>>()?;
    let mut matches = Vec::new();
    let mut bound = Vec::new();
    for (index, (cert, link)) in certs.iter().zip(&store.cert_links).enumerate() {
        let public = cert
            .public_key()
            .map_err(|_| invalid("invalid certificate public key"))?;
        if private.public_eq(&public) {
            matches.push(index);
        }
        if entry.key_id.is_some() && entry.key_id == link.key_id
            || link.alias.as_ref() == Some(&entry.alias)
        {
            bound.push(index);
        }
    }
    if !bound.is_empty() {
        matches.retain(|index| bound.contains(index));
    }
    let mut unique = Vec::new();
    for index in matches {
        if !unique
            .iter()
            .any(|other| store.certs[*other] == store.certs[index])
        {
            unique.push(index);
        }
    }
    let matches = unique;
    if matches.len() != 1 {
        return Err(invalid(
            "selected key has missing, mismatched or ambiguous certificate",
        ));
    }
    let mut index = matches[0];
    let mut visited = HashSet::new();
    let mut chain = Vec::new();
    loop {
        if chain.len() >= MAX_CHAIN || !visited.insert(index) {
            return Err(invalid("certificate chain exceeds limit or cycles"));
        }
        chain.push(store.certs[index].clone());
        let current = &certs[index];
        let own_key = current
            .public_key()
            .map_err(|_| invalid("invalid certificate public key"))?;
        if current
            .issuer_name()
            .try_cmp(current.subject_name())
            .map_err(|_| invalid("invalid certificate name"))?
            == std::cmp::Ordering::Equal
            && current
                .verify(&own_key)
                .map_err(|_| invalid("invalid self-signature"))?
        {
            break;
        }
        let mut parent = None;
        for (candidate, cert) in certs.iter().enumerate() {
            if visited.contains(&candidate) {
                continue;
            }
            let same_name = current
                .issuer_name()
                .try_cmp(cert.subject_name())
                .map_err(|_| invalid("invalid certificate name"))?
                == std::cmp::Ordering::Equal;
            let issuer_key = cert
                .public_key()
                .map_err(|_| invalid("invalid issuer public key"))?;
            if same_name
                && current
                    .verify(&issuer_key)
                    .map_err(|_| invalid("invalid certificate signature"))?
            {
                parent = Some(candidate);
                break;
            }
        }
        if let Some(parent) = parent {
            index = parent;
        } else {
            break;
        }
    }
    Ok((chain, key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(kafka_openssl3)]
    fn legacy_store_uses_private_context_without_changing_global_provider() {
        use base64::Engine;
        let before = openssl::cipher::Cipher::fetch(None, "RC2-40-CBC", None).is_ok();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(
                include_str!("../../tests/fixtures/kafka-jks/pkcs12-legacy.b64")
                    .lines()
                    .collect::<String>(),
            )
            .unwrap();
        let store = parse(&bytes, "format-store-password").unwrap();
        assert!(
            store
                .identity_with_alias("rsa-key-password", Some("rsa-client"))
                .is_ok()
        );
        let after = openssl::cipher::Cipher::fetch(None, "RC2-40-CBC", None).is_ok();
        assert_eq!(
            before, after,
            "private store compatibility must not load global legacy ciphers"
        );
    }

    fn der(tag: u8, value: &[u8]) -> Vec<u8> {
        let mut bytes = vec![tag];
        if value.len() < 128 {
            bytes.push(u8::try_from(value.len()).unwrap());
        } else {
            let length = value.len().to_be_bytes();
            let start = length.iter().position(|byte| *byte != 0).unwrap();
            bytes.push(0x80 | u8::try_from(length.len() - start).unwrap());
            bytes.extend_from_slice(&length[start..]);
        }
        bytes.extend_from_slice(value);
        bytes
    }
    fn content_info(value: &[u8]) -> Vec<u8> {
        der(0x30, &[der(6, DATA), der(0xa0, &der(4, value))].concat())
    }
    fn sealed(safes: &[u8], declared_iterations: &[u8]) -> Vec<u8> {
        let authenticated = der(0x30, &content_info(safes));
        let salt = b"test-salt";
        let digest = crypto::mac(
            "password",
            salt,
            1,
            openssl::hash::MessageDigest::sha256(),
            &authenticated,
        )
        .unwrap();
        let algorithm = der(
            0x30,
            &[
                der(6, &[0x60, 0x86, 0x48, 1, 0x65, 3, 4, 2, 1]),
                der(5, &[]),
            ]
            .concat(),
        );
        let digest_info = der(0x30, &[algorithm, der(4, &digest)].concat());
        let mac = der(
            0x30,
            &[digest_info, der(4, salt), der(2, declared_iterations)].concat(),
        );
        der(
            0x30,
            &[der(2, &[3]), content_info(&authenticated), mac].concat(),
        )
    }
    fn bag(kind: u8, data: &[u8]) -> Vec<u8> {
        der(
            0x30,
            &[der(6, &[BAG, &[kind]].concat()), der(0xa0, data)].concat(),
        )
    }

    #[test]
    fn valid_mac_malformed_bags_and_bounded_parameters_return_errors() {
        let empty = sealed(&der(0x30, &[]), &[1]);
        assert!(parse(&empty, "password").is_ok());
        assert!(parse(&empty, "wrong").is_err());
        let mut input = Reader(&empty);
        let mut pfx = Reader(input.der(0x30).unwrap());
        let version = pfx.tlv(2).unwrap();
        let auth = pfx.tlv(0x30).unwrap();
        let no_mac = der(0x30, &[version, auth].concat());
        assert!(parse(&no_mac, "password").is_err());
        for malformed in [
            vec![0x30, 0x80],
            der(0x30, &bag(99, &[])),
            der(0x30, &bag(3, &[0x30, 0])),
        ] {
            assert!(parse(&sealed(&malformed, &[1]), "password").is_err());
        }
        let mut deep = der(0x30, &[]);
        for _ in 0..10 {
            deep = der(0x30, &bag(6, &deep));
        }
        assert!(parse(&sealed(&deep, &[1]), "password").is_err());
        let many = der(0x30, &bag(1, &[0x30, 0]).repeat(MAX_ENTRIES + 1));
        assert!(parse(&sealed(&many, &[1]), "password").is_err());
        // MacData parameters are not part of the authenticated octets. Reject
        // excessive costs before attempting native password derivation.
        let expensive = sealed(&der(0x30, &[]), &[0x0f, 0x42, 0x41]);
        let started = std::time::Instant::now();
        let error = match parse(&expensive, "password") {
            Ok(_) => panic!("excessive KDF cost accepted"),
            Err(error) => error,
        };
        assert!(error.to_string().contains("limit"));
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
        assert!(parse(&vec![0; MAX_STORE + 1], "password").is_err());
    }
}

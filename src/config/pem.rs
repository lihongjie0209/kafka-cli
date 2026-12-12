//! Bounded native PEM conversion shared by both authentication entry points.

use super::{Error, HashMap, Result, StoreMaterial};
use openssl::{pkey::PKey, x509::X509};
use std::io::Read;
use zeroize::Zeroizing;

const MAX_PEM: usize = 16 * 1024 * 1024;

fn invalid() -> Error {
    // Native parser errors may include input-dependent details. Do not forward
    // them into CLI diagnostics or retain them in the authentication error.
    Error::Config("invalid PEM TLS material or private-key password".into())
}

fn source(
    values: &HashMap<String, String>,
    inline: &str,
    paths: &[&str],
) -> Result<Option<Zeroizing<Vec<u8>>>> {
    if let Some(value) = values.get(inline) {
        if value.len() > MAX_PEM {
            return Err(invalid());
        }
        return Ok(Some(Zeroizing::new(value.as_bytes().to_vec())));
    }
    let Some(path) = paths.iter().find_map(|key| values.get(*key)) else {
        return Ok(None);
    };
    let file = std::fs::File::open(path).map_err(|_| invalid())?;
    let mut data = Zeroizing::new(Vec::new());
    file.take((MAX_PEM + 1) as u64)
        .read_to_end(&mut data)
        .map_err(|_| invalid())?;
    if data.len() > MAX_PEM {
        return Err(invalid());
    }
    Ok(Some(data))
}

pub(super) fn material(values: &HashMap<String, String>) -> Result<StoreMaterial> {
    let mut material = StoreMaterial::default();
    if let Some(ca) = values.get("ssl.ca.pem") {
        if ca.len() > MAX_PEM {
            return Err(invalid());
        }
        let certs = X509::stack_from_pem(ca.as_bytes()).map_err(|_| invalid())?;
        if certs.is_empty() || certs.len() > 1024 {
            return Err(invalid());
        }
        material.ca = Some(
            certs
                .iter()
                .map(|cert| cert.to_der().map_err(|_| invalid()))
                .collect::<Result<_>>()?,
        );
    }
    let store = values
        .get("ssl.keystore.type")
        .is_some_and(|kind| !kind.eq_ignore_ascii_case("PEM"));
    let inline = values.contains_key("ssl.certificate.pem") || values.contains_key("ssl.key.pem");
    let file_identity = !store
        && [
            "ssl.certificate.location",
            "ssl.keystore.location",
            "ssl.key.location",
            "ssl.key.password",
        ]
        .iter()
        .any(|key| values.contains_key(*key));
    if !inline && !file_identity {
        return Ok(material);
    }
    let certificate = [
        "ssl.certificate.pem",
        "ssl.certificate.location",
        "ssl.keystore.location",
    ]
    .iter()
    .any(|key| values.contains_key(*key));
    let private = ["ssl.key.pem", "ssl.key.location"]
        .iter()
        .any(|key| values.contains_key(*key));
    if certificate != private {
        return Err(Error::Config(
            "TLS certificate and private key must be configured together".into(),
        ));
    }
    let cert = source(
        values,
        "ssl.certificate.pem",
        &["ssl.certificate.location", "ssl.keystore.location"],
    )?
    .ok_or_else(invalid)?;
    let key = source(values, "ssl.key.pem", &["ssl.key.location"])?.ok_or_else(invalid)?;
    let chain = X509::stack_from_pem(&cert).map_err(|_| invalid())?;
    if chain.is_empty() || chain.len() > 64 {
        return Err(invalid());
    }
    // Explicit passphrase parsing avoids OpenSSL's interactive default callback.
    // Even unencrypted input goes through this entry point; no terminal/helper.
    let password = values
        .get("ssl.key.password")
        .map_or(&b""[..], |value| value.as_bytes());
    let private = PKey::private_key_from_pem_passphrase(&key, password).map_err(|_| invalid())?;
    let public = chain[0].public_key().map_err(|_| invalid())?;
    if !private.public_eq(&public) {
        return Err(invalid());
    }
    let key = Zeroizing::new(private.private_key_to_pkcs8().map_err(|_| invalid())?);
    material.identity = Some((
        chain
            .iter()
            .map(|cert| cert.to_der().map_err(|_| invalid()))
            .collect::<Result<_>>()?,
        key,
    ));
    Ok(material)
}

#[cfg(test)]
mod tests {
    use super::*;
    use openssl::{
        asn1::Asn1Time, hash::MessageDigest, rsa::Rsa, symm::Cipher, x509::X509NameBuilder,
    };

    #[test]
    fn public_transport_stream_supports_protocol_and_blocking_bridges() {
        fn required<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send>() {}
        required::<krafka::auth::tls::MaybeSecureStream>();
    }

    #[tokio::test]
    async fn native_transport_cannot_disable_peer_verification() {
        let config = krafka::auth::TlsConfig::insecure().with_native_openssl();
        let Err(error) = krafka::auth::tls::build_transport_connector(&config).await else {
            panic!("insecure native connector accepted");
        };
        assert!(
            error
                .to_string()
                .contains("requires certificate verification")
        );
    }

    #[tokio::test]
    async fn explicit_cipher_selection_is_not_silently_ignored_by_protocol_tls() {
        let values = HashMap::from([
            ("security.protocol".into(), "SSL".into()),
            ("ssl.cipher.suites".into(), "not-a-cipher".into()),
        ]);
        let auth = super::super::protocol_auth(&values).unwrap().unwrap();
        let Err(error) =
            krafka::auth::tls::build_transport_connector(auth.tls_config().unwrap()).await
        else {
            panic!("invalid explicit cipher list ignored");
        };
        assert!(
            error
                .to_string()
                .contains("Invalid native TLS configuration")
        );
    }

    #[test]
    fn encrypted_inline_pem_matches_native_key_and_redacts_failures() {
        let key = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
        let mut name = X509NameBuilder::new().unwrap();
        name.append_entry_by_text("CN", "synthetic-client").unwrap();
        let name = name.build();
        let mut cert = X509::builder().unwrap();
        cert.set_version(2).unwrap();
        cert.set_subject_name(&name).unwrap();
        cert.set_issuer_name(&name).unwrap();
        cert.set_pubkey(&key).unwrap();
        cert.set_not_before(&Asn1Time::days_from_now(0).unwrap())
            .unwrap();
        cert.set_not_after(&Asn1Time::days_from_now(1).unwrap())
            .unwrap();
        cert.sign(&key, MessageDigest::sha256()).unwrap();
        let cert = cert.build();
        let private = Zeroizing::new(
            key.private_key_to_pem_pkcs8_passphrase(Cipher::aes_256_cbc(), b"PRIVATE-PASSWORD")
                .unwrap(),
        );
        let mut values = HashMap::from([
            (
                "ssl.certificate.pem".into(),
                String::from_utf8(cert.to_pem().unwrap()).unwrap(),
            ),
            (
                "ssl.key.pem".into(),
                String::from_utf8(private.to_vec()).unwrap(),
            ),
            ("ssl.key.password".into(), "PRIVATE-PASSWORD".into()),
        ]);
        let converted = material(&values).unwrap();
        let (_, converted) = converted.identity.unwrap();
        assert!(
            PKey::private_key_from_pkcs8(&converted)
                .unwrap()
                .public_eq(&key)
        );
        let native = super::super::build_client_config(&values).unwrap();
        assert_eq!(
            native.get("ssl.key.pem"),
            values.get("ssl.key.pem").map(String::as_str)
        );
        assert_eq!(native.get("ssl.key.password"), Some("PRIVATE-PASSWORD"));
        assert!(!format!("{native:?}").contains("PRIVATE-PASSWORD"));
        assert!(!format!("{native:?}").contains("BEGIN ENCRYPTED PRIVATE KEY"));
        values.insert("ssl.key.password".into(), "WRONG-PRIVATE-PASSWORD".into());
        let Err(error) = material(&values) else {
            panic!("wrong password accepted");
        };
        assert!(!error.to_string().contains("PRIVATE-PASSWORD"));
        values.remove("ssl.key.password");
        values.insert(
            "ssl.key.pem".into(),
            String::from_utf8(key.private_key_to_pem_pkcs8().unwrap()).unwrap(),
        );
        assert!(material(&values).unwrap().identity.is_some());
    }
}

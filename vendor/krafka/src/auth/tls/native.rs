//! Optional native TLS backend. Contexts are per connector; no provider or
//! process environment is changed. Legacy store ciphers are unrelated to TLS.

use super::*;
use openssl::{
    hash::MessageDigest,
    pkey::PKey,
    ssl::{SslConnector, SslMethod, SslVerifyMode, SslVersion},
    x509::X509,
};

fn invalid() -> KrafkaError {
    KrafkaError::config("Invalid native TLS configuration")
}

pub(super) fn build(config: &TlsConfig) -> Result<SslConnector> {
    if !config.verify_server_cert {
        return Err(KrafkaError::config(
            "Native TLS requires certificate verification",
        ));
    }
    let mut builder = SslConnector::builder(SslMethod::tls_client()).map_err(|_| invalid())?;
    if let Some(cipher_list) = &config.native_cipher_list {
        builder
            .set_cipher_list(cipher_list)
            .map_err(|_| invalid())?;
    }
    builder
        .set_min_proto_version(Some(SslVersion::TLS1_2))
        .map_err(|_| invalid())?;
    builder.set_verify(SslVerifyMode::PEER);
    // SslConnector installs system roots by default. Replace its store so that
    // explicit CA material cannot accidentally trust an unrelated system root.
    let mut roots = openssl::x509::store::X509StoreBuilder::new().map_err(|_| invalid())?;
    if let Some(certs) = config.memory.as_ref().and_then(|m| m.ca.as_ref()) {
        if certs.is_empty() {
            return Err(invalid());
        }
        for cert in certs {
            roots
                .add_cert(X509::from_der(cert).map_err(|_| invalid())?)
                .map_err(|_| invalid())?;
        }
    } else if let Some(path) = &config.ca_cert_path {
        use std::io::Read;
        const MAX_CA: usize = 16 * 1024 * 1024;
        let file = std::fs::File::open(path).map_err(|_| invalid())?;
        let mut pem = Vec::new();
        file.take((MAX_CA + 1) as u64)
            .read_to_end(&mut pem)
            .map_err(|_| invalid())?;
        if pem.len() > MAX_CA {
            return Err(invalid());
        }
        let certs = X509::stack_from_pem(&pem).map_err(|_| invalid())?;
        if certs.is_empty() {
            return Err(invalid());
        }
        for cert in certs {
            roots.add_cert(cert).map_err(|_| invalid())?;
        }
    } else if config.use_native_roots {
        roots.set_default_paths().map_err(|_| invalid())?;
    } else {
        return Err(KrafkaError::config("Native TLS requires CA roots"));
    }
    builder.set_cert_store(roots.build());
    if let Some((chain, key)) = config.memory.as_ref().and_then(|m| m.identity.as_ref()) {
        let (leaf, rest) = chain.split_first().ok_or_else(invalid)?;
        let leaf = X509::from_der(leaf).map_err(|_| invalid())?;
        let key = PKey::private_key_from_pkcs8(key).map_err(|_| invalid())?;
        builder.set_certificate(&leaf).map_err(|_| invalid())?;
        builder.set_private_key(&key).map_err(|_| invalid())?;
        for cert in rest {
            builder
                .add_extra_chain_cert(X509::from_der(cert).map_err(|_| invalid())?)
                .map_err(|_| invalid())?;
        }
        builder.check_private_key().map_err(|_| invalid())?;
    } else if config.client_cert_path.is_some() || config.client_key_path.is_some() {
        // Native clients must use validated memory material; no interactive
        // OpenSSL password callback or plaintext conversion files.
        return Err(KrafkaError::config(
            "Native TLS identity requires in-memory material",
        ));
    }
    if !config.alpn_protocols.is_empty() {
        let mut protocols = Vec::new();
        for protocol in &config.alpn_protocols {
            let len = u8::try_from(protocol.len()).map_err(|_| invalid())?;
            if len == 0 {
                return Err(invalid());
            }
            protocols.push(len);
            protocols.extend_from_slice(protocol);
        }
        builder.set_alpn_protos(&protocols).map_err(|_| invalid())?;
    }
    Ok(builder.build())
}

pub(super) async fn connect(
    stream: TcpStream,
    hostname: &str,
    connector: &SslConnector,
) -> Result<MaybeSecureStream> {
    let host = crate::util::extract_sni_hostname(hostname)?;
    // OpenSSL ConnectConfiguration verifies DNS names and IP SANs by default.
    let ssl = connector
        .configure()
        .map_err(|_| invalid())?
        .into_ssl(host)
        .map_err(|_| invalid())?;
    let mut stream = tokio_openssl::SslStream::new(ssl, stream).map_err(|_| invalid())?;
    std::pin::Pin::new(&mut stream)
        .connect()
        .await
        .map_err(|_| {
            KrafkaError::auth("Native TLS handshake or certificate verification failed")
        })?;
    Ok(MaybeSecureStream::OpenSsl(Box::new(stream)))
}

pub(super) fn channel_binding(stream: &tokio_openssl::SslStream<TcpStream>) -> Option<Vec<u8>> {
    let cert = stream.ssl().peer_certificate()?;
    // RFC5929: use the certificate signature digest, upgrading MD5/SHA1.
    let algorithm = cert
        .signature_algorithm()
        .object()
        .nid()
        .signature_algorithms()?;
    let digest = match algorithm.digest {
        openssl::nid::Nid::MD5 | openssl::nid::Nid::SHA1 => MessageDigest::sha256(),
        nid => MessageDigest::from_nid(nid)?,
    };
    Some(cert.digest(digest).ok()?.to_vec())
}

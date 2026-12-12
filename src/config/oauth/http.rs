//! Explicit issuer settings; no environment proxy or process-wide TLS state.
use super::{Error, File, HashMap, LIMIT, Read, Result, Zeroizing};
use super::{assertion, endpoint::Endpoint};
use crate::oauth_http::{AuthMethod, HttpConfig};
use std::time::Duration;

pub(super) fn alias<'a>(
    values: &'a HashMap<String, String>,
    keys: &[&str],
) -> Result<Option<&'a str>> {
    let mut selected = None;
    for key in keys {
        if let Some(value) = values.get(*key) {
            if selected.as_ref().is_some_and(|old| old != value) {
                return Err(Error::Config("conflicting OAuth credential aliases".into()));
            }
            selected = Some(value.as_str());
        }
    }
    Ok(selected)
}

fn timeout(values: &HashMap<String, String>, key: &str, default: u64) -> Result<Duration> {
    let value = values
        .get(key)
        .map_or(Ok(default), |value| value.parse::<u64>())
        .map_err(|_| Error::Config("invalid OAuth timeout".into()))?;
    if value == 0 || value > 300_000 {
        return Err(Error::Config(
            "OAuth timeout must be between 1 and 300000 ms".into(),
        ));
    }
    Ok(Duration::from_millis(value))
}

pub(super) fn configured(
    values: &HashMap<String, String>,
    endpoint: &str,
) -> Result<(Endpoint, String)> {
    let jwt_bearer = super::jwt_bearer(values)?;
    let assertion = assertion::configured(values, jwt_bearer)?;
    let client_id = alias(
        values,
        &[
            "sasl.oauthbearer.client.credentials.client.id",
            "sasl.oauthbearer.client.id",
        ],
    )?
    .unwrap_or_default()
    .to_owned();
    let secret = Zeroizing::new(
        alias(
            values,
            &[
                "sasl.oauthbearer.client.credentials.client.secret",
                "sasl.oauthbearer.client.secret",
            ],
        )?
        .unwrap_or_default()
        .to_owned(),
    );
    let auth_method = authentication(values)?;
    let tls = tls_material(values)?;
    let config = HttpConfig {
        endpoint: endpoint.to_owned(),
        client_id: client_id.clone(),
        client_secret: secret,
        scope: values.get("sasl.oauthbearer.scope").cloned(),
        auth_method,
        timeout: timeout(values, "sasl.login.read.timeout.ms", 30_000)?,
        connect_timeout: timeout(values, "sasl.login.connect.timeout.ms", 10_000)?,
        ca_pem: tls.ca,
        client_certificate_pem: tls.certificate,
        client_key_pem: tls.key,
        cipher_list: tls.cipher_list,
    };
    let client = Endpoint::new(config, assertion, jwt_bearer)?;
    Ok((client, client_id))
}

fn authentication(values: &HashMap<String, String>) -> Result<AuthMethod> {
    let encoded = match values.get("sasl.oauthbearer.header.urlencode") {
        None => false,
        Some(value) if value.eq_ignore_ascii_case("false") => false,
        Some(value) if value.eq_ignore_ascii_case("true") => true,
        _ => {
            return Err(Error::Config(
                "OAuth header.urlencode must be true or false".into(),
            ));
        }
    };
    let location = values
        .get("sasl.oauthbearer.credentials.location")
        .map_or("header", String::as_str);
    if location.eq_ignore_ascii_case("header") {
        Ok(if encoded {
            AuthMethod::BasicUrlEncoded
        } else {
            AuthMethod::Basic
        })
    } else if location.eq_ignore_ascii_case("post") {
        Ok(AuthMethod::Post)
    } else {
        Err(Error::Config(
            "unsupported OAuth credentials location".into(),
        ))
    }
}

struct IssuerTls {
    ca: Option<Vec<u8>>,
    certificate: Option<Vec<u8>>,
    key: Option<Zeroizing<Vec<u8>>>,
    cipher_list: Option<String>,
}

fn tls_material(values: &HashMap<String, String>) -> Result<IssuerTls> {
    let tls_values = super::super::AuthProperties(
        values
            .iter()
            .filter_map(|(key, value)| {
                key.strip_prefix("sasl.oauthbearer.ssl.")
                    .map(|key| (format!("ssl.{key}"), value.clone()))
            })
            .collect(),
    );
    super::super::validate_auth_selection(&tls_values)?;
    let mut material = super::super::store_material(&tls_values)?;
    let pem = super::super::pem::material(&tls_values)?;
    material.ca = material.ca.or(pem.ca);
    material.identity = material.identity.or(pem.identity);
    let ca_pem = if let Some(certs) = material.ca {
        Some(
            certs
                .iter()
                .flat_map(|cert| crate::jks::pem("CERTIFICATE", cert).as_bytes().to_vec())
                .collect(),
        )
    } else if let Some(path) = tls_values
        .get("ssl.ca.location")
        .or_else(|| tls_values.get("ssl.truststore.location"))
    {
        let mut bytes = Vec::new();
        File::open(path)
            .and_then(|file| file.take((LIMIT + 1) as u64).read_to_end(&mut bytes))
            .map_err(|_| Error::Config("OAuth issuer CA could not be loaded".into()))?;
        if bytes.len() > LIMIT {
            return Err(Error::Config("OAuth issuer CA exceeds size limit".into()));
        }
        Some(bytes)
    } else {
        None
    };
    let (certificate, key) = match material.identity {
        Some((chain, key)) => (
            Some(
                chain
                    .iter()
                    .flat_map(|cert| crate::jks::pem("CERTIFICATE", cert).as_bytes().to_vec())
                    .collect(),
            ),
            Some(Zeroizing::new(
                crate::jks::pem("PRIVATE KEY", &key).as_bytes().to_vec(),
            )),
        ),
        None => (None, None),
    };
    Ok(IssuerTls {
        ca: ca_pem,
        certificate,
        key,
        cipher_list: tls_values.get("ssl.cipher.suites").cloned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_credential_aliases_are_accepted_conflicts_are_rejected_without_values() {
        let mut values = HashMap::from([
            ("one".into(), "PRIVATE-CREDENTIAL".into()),
            ("two".into(), "PRIVATE-CREDENTIAL".into()),
        ]);
        assert_eq!(
            alias(&values, &["one", "two"]).unwrap(),
            Some("PRIVATE-CREDENTIAL")
        );
        values.insert("two".into(), "DIFFERENT-CREDENTIAL".into());
        let error = alias(&values, &["one", "two"]).unwrap_err().to_string();
        assert!(!error.contains("PRIVATE-CREDENTIAL"));
        assert!(!error.contains("DIFFERENT-CREDENTIAL"));
    }

    #[test]
    fn issuer_timeout_is_bounded_and_invalid_input_is_not_echoed() {
        let mut values = HashMap::new();
        for value in [
            "0",
            "300001",
            "PRIVATE-INVALID-TIMEOUT",
            "18446744073709551616",
        ] {
            values.insert("timeout".into(), value.into());
            let error = timeout(&values, "timeout", 1000).unwrap_err().to_string();
            assert!(!error.contains("PRIVATE-INVALID-TIMEOUT"));
        }
        values.insert("timeout".into(), "1234".into());
        assert_eq!(
            timeout(&values, "timeout", 1000).unwrap(),
            Duration::from_millis(1234)
        );
    }

    #[test]
    fn java_boolean_case_and_raw_basic_default_are_deterministic() {
        let mut values = HashMap::new();
        assert!(matches!(
            authentication(&values).unwrap(),
            AuthMethod::Basic
        ));
        for value in ["TRUE", "true", "TrUe"] {
            values.insert("sasl.oauthbearer.header.urlencode".into(), value.into());
            assert!(matches!(
                authentication(&values).unwrap(),
                AuthMethod::BasicUrlEncoded
            ));
        }
        values.insert("sasl.oauthbearer.header.urlencode".into(), "FALSE".into());
        assert!(matches!(
            authentication(&values).unwrap(),
            AuthMethod::Basic
        ));
        values.insert(
            "sasl.oauthbearer.credentials.location".into(),
            "POST".into(),
        );
        assert!(matches!(authentication(&values).unwrap(), AuthMethod::Post));
    }
}

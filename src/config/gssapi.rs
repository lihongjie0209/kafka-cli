//! Explicit credential selection; never invoke an external ticket command.
use std::collections::HashMap;

use crate::error::{Error, Result};

#[cfg(feature = "native-gssapi")]
mod protocol;

struct Selection<'a> {
    principal: &'a str,
    keytab: Option<&'a String>,
    cache: Option<&'a String>,
    renewal: Option<bool>,
}

pub(super) fn selected(values: &HashMap<String, String>) -> bool {
    values
        .get("sasl.mechanism")
        .or_else(|| values.get("sasl.mechanisms"))
        .is_none_or(|value| value.eq_ignore_ascii_case("GSSAPI"))
        && values.get("security.protocol").is_some_and(|value| {
            value.eq_ignore_ascii_case("SASL_PLAINTEXT") || value.eq_ignore_ascii_case("SASL_SSL")
        })
}

pub(super) fn is_property(key: &str) -> bool {
    matches!(
        key,
        "sasl.kerberos.keytab"
            | "sasl.kerberos.ccache"
            | "sasl.kerberos.ccache.renew"
            | "sasl.kerberos.acquire.timeout.ms"
            | "sasl.kerberos.kinit.cmd"
    )
}

fn selection(values: &HashMap<String, String>) -> Result<Selection<'_>> {
    if values
        .get("sasl.kerberos.kinit.cmd")
        .is_some_and(|value| !value.is_empty())
    {
        return Err(Error::Config("external sasl.kerberos.kinit.cmd is not supported; use an explicit keytab or credential cache".into()));
    }
    let principal = values
        .get("sasl.kerberos.principal")
        .filter(|value| !value.is_empty())
        .ok_or_else(|| Error::Config("sasl.kerberos.principal is required".into()))?;
    let keytab = values.get("sasl.kerberos.keytab");
    let cache = values.get("sasl.kerberos.ccache");
    if keytab.is_some() == cache.is_some() || keytab.or(cache).is_some_and(String::is_empty) {
        return Err(Error::Config(
            "exactly one nonempty sasl.kerberos.keytab or sasl.kerberos.ccache is required".into(),
        ));
    }
    let renewal = values
        .get("sasl.kerberos.ccache.renew")
        .map(|value| {
            if value.eq_ignore_ascii_case("true") {
                Ok(true)
            } else if value.eq_ignore_ascii_case("false") {
                Ok(false)
            } else {
                Err(Error::Config(
                    "sasl.kerberos.ccache.renew must be true or false".into(),
                ))
            }
        })
        .transpose()?;
    if renewal.is_some() && keytab.is_some() {
        return Err(Error::Config(
            "sasl.kerberos.ccache.renew requires an explicit credential cache, not a keytab".into(),
        ));
    }
    Ok(Selection {
        principal,
        keytab,
        cache,
        renewal,
    })
}

pub(super) fn configure(
    values: &HashMap<String, String>,
    config: &mut rdkafka::ClientConfig,
) -> Result<bool> {
    if !selected(values) {
        return Ok(false);
    }
    let source = selection(values)?;
    #[cfg(not(feature = "native-gssapi"))]
    {
        let _ = (
            source.principal,
            source.keytab,
            source.cache,
            source.renewal,
            config,
        );
        Err(Error::Unsupported(
            "GSSAPI requires a binary built with native-gssapi".into(),
        ))
    }
    #[cfg(feature = "native-gssapi")]
    {
        enabled::configure(values, config, &source)?;
        Ok(true)
    }
}

pub(super) fn protocol_auth(
    values: &HashMap<String, String>,
    tls: Option<krafka::auth::TlsConfig>,
) -> Result<krafka::auth::AuthConfig> {
    let source = selection(values)?;
    #[cfg(not(feature = "native-gssapi"))]
    {
        let _ = (
            source.principal,
            source.keytab,
            source.cache,
            source.renewal,
            tls,
        );
        Err(Error::Unsupported(
            "GSSAPI requires a binary built with native-gssapi".into(),
        ))
    }
    #[cfg(feature = "native-gssapi")]
    {
        enabled::protocol_auth(values, &source, tls)
    }
}

#[cfg(feature = "native-gssapi")]
mod enabled {
    use super::{Error, HashMap, Result, Selection};
    use crate::gssapi::{AcquireRequest, Acquirer, Session, Source};
    use rdkafka::gssapi::{
        GssapiCredentialFactory, GssapiCredentialLease, GssapiCredentialProvider,
        GssapiCredentialRequest,
    };
    use std::{
        sync::{Arc, OnceLock},
        time::Duration,
    };

    struct Factory {
        template: AcquireRequest,
        pool: Arc<Acquirer>,
    }
    struct Provider(Session);

    impl GssapiCredentialFactory for Factory {
        fn create_client(&self) -> std::result::Result<Arc<dyn GssapiCredentialProvider>, String> {
            Ok(Arc::new(Provider(Session::new(
                self.template.clone(),
                self.pool.clone(),
            ))))
        }
    }
    impl GssapiCredentialProvider for Provider {
        fn acquire(
            &self,
            request: GssapiCredentialRequest<'_>,
        ) -> std::result::Result<GssapiCredentialLease, String> {
            let lease = self
                .0
                .acquire(
                    request.service_name(),
                    request.hostname(),
                    request.deadline(),
                    request.cancellation_flag(),
                )
                .map_err(|_| "native GSS credential acquisition failed".to_owned())?;
            let owner = Arc::new(lease);
            // SAFETY: the root lease pins its thread-safe MIT generation; both
            // Cyrus and this owner use the one statically linked MIT instance.
            #[expect(
                unsafe_code,
                reason = "Transfer a same-library MIT credential borrow pinned by its generation lease"
            )]
            unsafe { GssapiCredentialLease::from_owned(owner.as_raw(), owner) }
                .map_err(str::to_owned)
        }
    }

    pub(super) fn configure(
        values: &HashMap<String, String>,
        config: &mut rdkafka::ClientConfig,
        source: &Selection<'_>,
    ) -> Result<()> {
        let (factory, timeout) = factory(values, source)?;
        config.set_gssapi_credential_provider(factory, timeout);
        config.set("sasl.kerberos.kinit.cmd", "");
        Ok(())
    }

    fn factory(
        values: &HashMap<String, String>,
        source: &Selection<'_>,
    ) -> Result<(Arc<Factory>, Duration)> {
        static POOL: OnceLock<std::result::Result<Arc<Acquirer>, crate::gssapi::Error>> =
            OnceLock::new();
        let credential_source = match (source.keytab, source.cache) {
            (Some(path), None) => Source::Keytab(path.clone()),
            (None, Some(path)) => Source::Cache(path.clone()),
            _ => {
                return Err(Error::Config(
                    "invalid GSS credential source selection".into(),
                ));
            }
        };
        let mut template = AcquireRequest::new(source.principal, credential_source)
            .map_err(|_| Error::Config("invalid GSS principal or credential source".into()))?;
        if let Some(renewal) = source.renewal {
            template = template
                .with_cache_renewal(renewal)
                .map_err(|_| Error::Config("invalid GSS cache renewal source".into()))?;
        }
        let timeout = values
            .get("sasl.kerberos.acquire.timeout.ms")
            .map_or(Ok(10_000), |value| value.parse::<u64>())
            .map_err(|_| Error::Config("invalid GSS acquisition timeout".into()))?;
        if timeout == 0 || timeout > 300_000 {
            return Err(Error::Config(
                "GSS acquisition timeout must be within 1..=300000 milliseconds".into(),
            ));
        }
        let pool = POOL
            .get_or_init(|| Acquirer::new(2, 16).map(Arc::new))
            .as_ref()
            .map_err(|_| Error::Config("GSS acquisition executor unavailable".into()))?
            .clone();
        Ok((
            Arc::new(Factory { template, pool }),
            Duration::from_millis(timeout),
        ))
    }

    pub(super) fn protocol_auth(
        values: &HashMap<String, String>,
        source: &Selection<'_>,
        tls: Option<krafka::auth::TlsConfig>,
    ) -> Result<krafka::auth::AuthConfig> {
        let (factory, _) = factory(values, source)?;
        let handle = super::protocol::factory(factory.template.clone(), factory.pool.clone())?;
        let auth = tls.map_or_else(
            krafka::auth::AuthConfig::plaintext,
            krafka::auth::AuthConfig::ssl,
        );
        let service = values
            .get("sasl.kerberos.service.name")
            .map_or("kafka", String::as_str);
        Ok(auth.with_gssapi_factory(handle, service.to_owned())?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn properties() -> HashMap<String, String> {
        HashMap::from([
            ("security.protocol".into(), "SASL_PLAINTEXT".into()),
            ("sasl.mechanism".into(), "GSSAPI".into()),
            (
                "sasl.kerberos.principal".into(),
                "alice@EXAMPLE.TEST".into(),
            ),
            (
                "sasl.kerberos.keytab".into(),
                "/not-read-during-configuration".into(),
            ),
        ])
    }

    #[test]
    fn external_ticket_command_is_rejected_without_echoing_its_value() {
        let mut values = properties();
        values.insert(
            "sasl.kerberos.kinit.cmd".into(),
            "sensitive-command-sentinel".into(),
        );
        let error = configure(&values, &mut rdkafka::ClientConfig::new()).unwrap_err();
        assert!(!error.to_string().contains("sensitive-command-sentinel"));
        assert!(error.to_string().contains("external"));
    }

    #[test]
    fn both_sdk_entrypoints_reject_external_commands_before_client_creation() {
        let mut values = properties();
        values.insert(
            "sasl.kerberos.kinit.cmd".into(),
            "never-execute-this-sentinel".into(),
        );
        let native = super::super::build_client_config(&values).unwrap_err();
        let protocol = super::super::protocol_auth(&values).unwrap_err();
        for error in [native, protocol] {
            assert!(error.to_string().contains("external"));
            assert!(!error.to_string().contains("never-execute-this-sentinel"));
        }
    }

    #[test]
    fn credential_sources_are_explicit_and_mutually_exclusive() {
        let mut values = properties();
        values.insert("sasl.kerberos.ccache".into(), "FILE:/not-read".into());
        assert!(configure(&values, &mut rdkafka::ClientConfig::new()).is_err());
        values.remove("sasl.kerberos.keytab");
        values.remove("sasl.kerberos.ccache");
        assert!(configure(&values, &mut rdkafka::ClientConfig::new()).is_err());
    }

    #[test]
    fn cyrus_canonicalization_receives_the_explicit_principal() {
        assert!(!is_property("sasl.kerberos.principal"));
        assert!(is_property("sasl.kerberos.keytab"));
        assert!(is_property("sasl.kerberos.kinit.cmd"));
    }

    #[test]
    fn cache_renewal_requires_an_explicit_cache_and_a_strict_boolean() {
        let mut values = properties();
        for value in ["true", "false"] {
            values.insert("sasl.kerberos.ccache.renew".into(), value.into());
            assert!(selection(&values).is_err());
        }
        values.remove("sasl.kerberos.keytab");
        values.insert("sasl.kerberos.ccache".into(), "FILE:/not-read".into());
        for value in ["", "yes", "0", " true ", "false-extra"] {
            values.insert("sasl.kerberos.ccache.renew".into(), value.into());
            assert!(selection(&values).is_err());
        }
        for (value, expected) in [("true", true), ("FALSE", false)] {
            values.insert("sasl.kerberos.ccache.renew".into(), value.into());
            assert_eq!(selection(&values).unwrap().renewal, Some(expected));
        }
    }

    #[test]
    #[cfg(feature = "native-gssapi")]
    fn both_sdk_adapters_are_lazy_and_preserve_cyrus_principal() {
        let values = properties();
        let native = super::super::build_client_config(&values).unwrap();
        assert_eq!(
            native.get("sasl.kerberos.principal"),
            Some("alice@EXAMPLE.TEST")
        );
        assert_eq!(native.get("sasl.kerberos.kinit.cmd"), Some(""));
        assert!(super::super::protocol_auth(&values).unwrap().is_some());
    }

    #[test]
    fn non_gss_mechanisms_do_not_construct_a_credential_session() {
        let mut values = properties();
        values.insert("sasl.mechanism".into(), "PLAIN".into());
        assert!(!configure(&values, &mut rdkafka::ClientConfig::new()).unwrap());
    }

    #[test]
    fn implicit_native_gss_default_cannot_reach_external_ticket_selection() {
        let mut values = properties();
        values.remove("sasl.mechanism");
        values.remove("sasl.kerberos.principal");
        assert!(selected(&values));
        assert!(configure(&values, &mut rdkafka::ClientConfig::new()).is_err());
    }

    #[test]
    #[cfg(not(feature = "native-gssapi"))]
    fn feature_disabled_binary_rejects_explicit_gss_before_native_creation() {
        assert!(matches!(
            configure(&properties(), &mut rdkafka::ClientConfig::new()),
            Err(Error::Unsupported(_))
        ));
    }
}

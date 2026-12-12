//! Request-local HTTP owners allow rotating assertions without sharing mutable
//! native handles or borrowing private material beyond transfer cleanup.
use super::{Error, Result, assertion::Assertion, failure};
use crate::oauth_http::{AuthMethod, HttpClient, HttpConfig, HttpToken};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use zeroize::Zeroizing;

pub(super) struct Endpoint {
    config: HttpConfig,
    assertion: Option<Assertion>,
    jwt_bearer: bool,
}

impl Endpoint {
    pub(super) fn new(
        config: HttpConfig,
        assertion: Option<Assertion>,
        jwt_bearer: bool,
    ) -> Result<Self> {
        if jwt_bearer && assertion.is_none() {
            return Err(Error::Config(
                "JWT bearer requires an assertion source".into(),
            ));
        }
        let endpoint = Self {
            config,
            assertion,
            jwt_bearer,
        };
        // Validate configuration without reading/signing rotating credentials or
        // starting a transfer. The placeholder is never sent to an endpoint.
        let auth = endpoint.auth_method(Some(Zeroizing::new("validation-only".into())))?;
        HttpClient::new(endpoint.request_config(auth))
            .map_err(|_| Error::Config("invalid OAuth HTTP settings".into()))?;
        Ok(endpoint)
    }

    fn auth_method(&self, assertion: Option<Zeroizing<String>>) -> Result<AuthMethod> {
        if self.assertion.is_some() {
            let value =
                assertion.ok_or_else(|| Error::Config("OAuth assertion is required".into()))?;
            return Ok(if self.jwt_bearer {
                AuthMethod::JwtBearer(value)
            } else {
                AuthMethod::ClientAssertion(value)
            });
        }
        match &self.config.auth_method {
            AuthMethod::Basic => Ok(AuthMethod::Basic),
            AuthMethod::BasicUrlEncoded => Ok(AuthMethod::BasicUrlEncoded),
            AuthMethod::Post => Ok(AuthMethod::Post),
            _ => Err(Error::Config(
                "invalid OAuth authentication selection".into(),
            )),
        }
    }

    fn request_config(&self, auth_method: AuthMethod) -> HttpConfig {
        HttpConfig {
            endpoint: self.config.endpoint.clone(),
            client_id: self.config.client_id.clone(),
            client_secret: self.config.client_secret.clone(),
            scope: self.config.scope.clone(),
            auth_method,
            timeout: self.config.timeout,
            connect_timeout: self.config.connect_timeout,
            ca_pem: self.config.ca_pem.clone(),
            client_certificate_pem: self.config.client_certificate_pem.clone(),
            client_key_pem: self.config.client_key_pem.clone(),
            cipher_list: self.config.cipher_list.clone(),
        }
    }

    pub(super) fn fetch_token(
        &self,
        cancelled: Arc<AtomicBool>,
    ) -> std::result::Result<HttpToken, String> {
        if cancelled.load(Ordering::Acquire) {
            return Err(failure());
        }
        // Blocking file/crypto APIs cannot be forcibly interrupted mid-call.
        // The SDK worker retains this owner until they return, then checks the
        // cancellation flag before creating any HTTP transfer.
        let assertion = self.assertion.as_ref().map(Assertion::create).transpose()?;
        if cancelled.load(Ordering::Acquire) {
            return Err(failure());
        }
        let auth = self.auth_method(assertion).map_err(|_| failure())?;
        // This request's owned config (including key and assertion) outlives
        // every easy/multi handle and its cleanup, on success or failure.
        let client = HttpClient::new(self.request_config(auth)).map_err(|_| failure())?;
        client.fetch_token(cancelled).map_err(|_| failure())
    }
}

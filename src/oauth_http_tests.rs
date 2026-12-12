//! Pure configuration, form and response checks; real network tests are separate.
use super::*;

fn config(auth_method: AuthMethod) -> HttpConfig {
    HttpConfig {
        endpoint: "https://localhost/token".into(),
        client_id: "client:名".into(),
        client_secret: Zeroizing::new("SECRET +/=".into()),
        scope: Some("read write&更多".into()),
        auth_method,
        timeout: Duration::from_secs(2),
        connect_timeout: Duration::from_secs(1),
        ca_pem: None,
        client_certificate_pem: None,
        client_key_pem: None,
        cipher_list: None,
    }
}

#[test]
fn all_form_authentication_modes_preserve_values_without_concatenation_injection() {
    let basic = form(&config(AuthMethod::Basic));
    assert_eq!(
        basic.as_str(),
        "grant_type=client_credentials&scope=read+write%26%E6%9B%B4%E5%A4%9A"
    );
    assert!(!basic.contains("SECRET"));
    assert_eq!(
        basic.as_str(),
        form(&config(AuthMethod::BasicUrlEncoded)).as_str()
    );
    let post = form(&config(AuthMethod::Post));
    assert!(post.contains("client_id=client%3A%E5%90%8D&client_secret=SECRET+%2B%2F%3D"));
    let assertion = form(&config(AuthMethod::ClientAssertion(Zeroizing::new(
        "a.b+c".into(),
    ))));
    assert!(assertion.contains(
        "client_assertion_type=urn%3Aietf%3Aparams%3Aoauth%3Aclient-assertion-type%3Ajwt-bearer"
    ));
    assert!(assertion.contains("client_assertion=a.b%2Bc&client_id=client%3A%E5%90%8D"));
    let bearer = form(&config(AuthMethod::JwtBearer(Zeroizing::new(
        "a.b/c".into(),
    ))));
    assert!(bearer.starts_with(
        "grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer&assertion=a.b%2Fc"
    ));
    assert!(!bearer.contains("client_secret") && !bearer.contains("client_id"));
}

#[test]
fn response_validation_does_not_accept_empty_tokens_control_characters_or_wrong_types() {
    for input in [
        "null",
        "[]",
        "{}",
        r#"{"access_token":""}"#,
        r#"{"access_token":false}"#,
        r#"{"access_token":"a b"}"#,
        r#"{"access_token":"a\u0000b"}"#,
        r#"{"access_token":"abc","token_type":"Basic"}"#,
        r#"{"access_token":"abc","expires_in":0}"#,
        r#"{"access_token":"abc","expires_in":-1}"#,
        r#"{"access_token":"abc","expires_in":"1"}"#,
        r#"{"access_token":"abc","scope":false}"#,
        r#"{"access_token":"abc","token_type":null}"#,
    ] {
        assert_eq!(
            parse_response(input.as_bytes()).unwrap_err(),
            HttpError::InvalidResponse
        );
    }
    let oversized = format!(r#"{{"access_token":"{}"}}"#, "a".repeat(1024 * 1024 + 1));
    assert!(parse_response(oversized.as_bytes()).is_err());
}

#[test]
fn optional_expiry_and_scope_are_preserved_but_debug_never_contains_token_material() {
    let mut token = parse_response(br#"{"access_token":"ACCESS-PRIVATE","token_type":"bEaReR","expires_in":30,"scope":"read","refresh_token":"REFRESH-PRIVATE"}"#).unwrap();
    assert_eq!(token.access_token.as_str(), "ACCESS-PRIVATE");
    assert_eq!(token.expires_in, Some(30));
    assert_eq!(token.scope.as_deref(), Some("read"));
    let debug = format!("{token:?}");
    assert!(!debug.contains("ACCESS-PRIVATE") && !debug.contains("REFRESH-PRIVATE"));
    // Public callers can explicitly move the value without cloning a secret.
    assert_eq!(
        std::mem::take(&mut token.access_token).as_str(),
        "ACCESS-PRIVATE"
    );
    let no_lifetime = parse_response(br#"{"access_token":"abc"}"#).unwrap();
    assert!(no_lifetime.expires_in.is_none() && no_lifetime.scope.is_none());
}

#[test]
fn unsafe_endpoint_or_ignored_tls_configuration_is_rejected_before_native_io() {
    for endpoint in [
        "file:///tmp/token",
        "ftp://localhost/x",
        "https://user:SECRET@localhost/x",
        "https://localhost/#fragment",
        "https://localhost/\nHeader:value",
        "https:///missing",
        " https://localhost/x",
    ] {
        let mut value = config(AuthMethod::Basic);
        value.endpoint = endpoint.into();
        assert!(validate(&value).is_err());
    }
    let mut value = config(AuthMethod::Post);
    value.endpoint = "http://localhost/token".into();
    assert!(validate(&value).is_ok()); // Explicit HTTP selection, not a silent downgrade.
    value.ca_pem = Some(b"CA".to_vec());
    assert!(validate(&value).is_err());
    value.endpoint = "https://localhost/token".into();
    assert!(validate(&value).is_ok());
    value.ca_pem = Some(Vec::new());
    assert!(validate(&value).is_err());
}

#[test]
fn credential_identity_timeout_and_assertion_limits_are_checked_without_secret_errors() {
    let mut value = config(AuthMethod::Basic);
    value.client_certificate_pem = Some(b"CERT".to_vec());
    assert!(validate(&value).is_err());
    value.client_key_pem = Some(Zeroizing::new(b"KEY".to_vec()));
    assert!(validate(&value).is_ok());
    value.timeout = Duration::ZERO;
    assert!(validate(&value).is_err());
    value.timeout = Duration::from_secs(1);
    value.client_secret = Zeroizing::new("SECRET\0value".into());
    let error = validate(&value).unwrap_err();
    assert!(!format!("{error:?} {error}").contains("SECRET"));
    value.client_secret = Zeroizing::new(String::new());
    value.auth_method = AuthMethod::ClientAssertion(Zeroizing::new("a.b.c".into()));
    assert!(validate(&value).is_ok());
    value.auth_method = AuthMethod::JwtBearer(Zeroizing::new(String::new()));
    assert!(validate(&value).is_err());
    assert!(!format!("{value:?}").contains("KEY"));
}

#[test]
fn unknown_response_strings_and_nested_refresh_data_are_wiped_not_exposed_as_errors() {
    let mut json = ResponseJson(
        serde_json::json!({"refresh_token":"REFRESH-PRIVATE", "nested":[{"secret":"PRIVATE"}]}),
    );
    wipe_json(&mut json.0);
    assert_eq!(json.0, serde_json::json!({}));
    let error = parse_response(br#"{"error_description":"PRIVATE-IDP-ERROR"}"#).unwrap_err();
    assert!(!format!("{error:?} {error}").contains("PRIVATE-IDP-ERROR"));
}

#[test]
fn http_client_is_send_and_sync_without_holding_a_native_easy_handle_or_mutex() {
    fn contract<T: Send + Sync>() {}
    contract::<HttpClient>();
}

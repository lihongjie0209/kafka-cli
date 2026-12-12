//! Native assertion creation. Files are reloaded for each refresh; no helper
//! executable or plaintext private-key output is involved.
use super::{Error, HashMap, Result, Zeroizing, failure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use openssl::{
    ecdsa::EcdsaSig,
    hash::MessageDigest,
    nid::Nid,
    pkey::{Id, PKey, Private},
    rsa::Padding,
    sign::{RsaPssSaltlen, Signer},
};
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{Map, Value};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use zeroize::Zeroize;

pub(super) enum Assertion {
    File(PathBuf),
    Signed(Box<Signing>),
}

pub(super) struct Signing {
    algorithm: Algorithm,
    key: KeySource,
    passphrase: Zeroizing<String>,
    template: Option<PathBuf>,
    claims: Vec<(String, Zeroizing<String>)>,
    expires: u32,
    not_before: u32,
    jti: bool,
}

enum KeySource {
    File(PathBuf),
    Inline(Zeroizing<String>),
}

#[derive(Clone, Copy)]
enum Algorithm {
    Rs256,
    Rs384,
    Rs512,
    Ps256,
    Ps384,
    Ps512,
    Es256,
    Es384,
    Es512,
    EdDsa,
}

impl Algorithm {
    fn parse(value: &str) -> Result<Self> {
        match value {
            "RS256" => Ok(Self::Rs256),
            "RS384" => Ok(Self::Rs384),
            "RS512" => Ok(Self::Rs512),
            "PS256" => Ok(Self::Ps256),
            "PS384" => Ok(Self::Ps384),
            "PS512" => Ok(Self::Ps512),
            "ES256" => Ok(Self::Es256),
            "ES384" => Ok(Self::Es384),
            "ES512" => Ok(Self::Es512),
            "EdDSA" => Ok(Self::EdDsa),
            _ => Err(Error::Config(
                "unsupported OAuth assertion signing algorithm".into(),
            )),
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Rs256 => "RS256",
            Self::Rs384 => "RS384",
            Self::Rs512 => "RS512",
            Self::Ps256 => "PS256",
            Self::Ps384 => "PS384",
            Self::Ps512 => "PS512",
            Self::Es256 => "ES256",
            Self::Es384 => "ES384",
            Self::Es512 => "ES512",
            Self::EdDsa => "EdDSA",
        }
    }

    fn digest(self) -> Option<MessageDigest> {
        match self {
            Self::Rs256 | Self::Ps256 | Self::Es256 => Some(MessageDigest::sha256()),
            Self::Rs384 | Self::Ps384 | Self::Es384 => Some(MessageDigest::sha384()),
            Self::Rs512 | Self::Ps512 | Self::Es512 => Some(MessageDigest::sha512()),
            Self::EdDsa => None,
        }
    }

    const fn ec_width(self) -> Option<i32> {
        match self {
            Self::Es256 => Some(32),
            Self::Es384 => Some(48),
            Self::Es512 => Some(66),
            _ => None,
        }
    }

    fn validate_key(self, key: &PKey<Private>) -> std::result::Result<(), String> {
        let valid = match self {
            Self::Rs256 | Self::Rs384 | Self::Rs512 => {
                key.id() == Id::RSA && (2048..=16384).contains(&key.bits())
            }
            Self::Ps256 | Self::Ps384 | Self::Ps512 => {
                matches!(key.id(), Id::RSA | Id::RSA_PSS) && (2048..=16384).contains(&key.bits())
            }
            Self::Es256 | Self::Es384 | Self::Es512 => {
                let curve = key.ec_key().ok().and_then(|key| key.group().curve_name());
                curve
                    == Some(match self {
                        Self::Es256 => Nid::X9_62_PRIME256V1,
                        Self::Es384 => Nid::SECP384R1,
                        _ => Nid::SECP521R1,
                    })
            }
            Self::EdDsa => matches!(key.id(), Id::ED25519 | Id::ED448),
        };
        if valid { Ok(()) } else { Err(failure()) }
    }

    fn sign(
        self,
        key: &PKey<Private>,
        input: &[u8],
    ) -> std::result::Result<Zeroizing<Vec<u8>>, String> {
        self.validate_key(key)?;
        let mut signer = self
            .digest()
            .map_or_else(
                || Signer::new_without_digest(key),
                |digest| Signer::new(digest, key),
            )
            .map_err(|_| failure())?;
        if matches!(self, Self::Ps256 | Self::Ps384 | Self::Ps512) {
            signer
                .set_rsa_padding(Padding::PKCS1_PSS)
                .map_err(|_| failure())?;
            signer
                .set_rsa_pss_saltlen(RsaPssSaltlen::DIGEST_LENGTH)
                .map_err(|_| failure())?;
            signer
                .set_rsa_mgf1_md(self.digest().ok_or_else(failure)?)
                .map_err(|_| failure())?;
        }
        let signature = Zeroizing::new(signer.sign_oneshot_to_vec(input).map_err(|_| failure())?);
        if let Some(width) = self.ec_width() {
            let signature = EcdsaSig::from_der(&signature).map_err(|_| failure())?;
            let mut jose =
                Zeroizing::new(signature.r().to_vec_padded(width).map_err(|_| failure())?);
            let s = Zeroizing::new(signature.s().to_vec_padded(width).map_err(|_| failure())?);
            jose.extend_from_slice(&s);
            Ok(jose)
        } else {
            Ok(signature)
        }
    }
}

fn read(path: &Path) -> std::result::Result<Zeroizing<Vec<u8>>, String> {
    if !std::fs::metadata(path).is_ok_and(|metadata| metadata.is_file()) {
        return Err(failure());
    }
    let mut bytes = Zeroizing::new(Vec::new());
    File::open(path)
        .map_err(|_| failure())?
        .take((super::LIMIT + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| failure())?;
    if bytes.len() > super::LIMIT {
        return Err(failure());
    }
    Ok(bytes)
}

struct Json(Value);
impl Drop for Json {
    fn drop(&mut self) {
        clear(&mut self.0);
    }
}
fn clear(value: &mut Value) {
    match value {
        Value::String(value) => value.zeroize(),
        Value::Array(values) => {
            for value in values {
                clear(value);
            }
        }
        Value::Object(values) => {
            for (mut key, mut value) in std::mem::take(values) {
                key.zeroize();
                clear(&mut value);
            }
        }
        _ => {}
    }
}
fn insert(map: &mut Map<String, Value>, key: String, value: Value) {
    if let Some(mut old) = map.insert(key, value) {
        clear(&mut old);
    }
}

impl Signing {
    fn template(&self, now: i64) -> std::result::Result<(Json, Json), String> {
        let mut header = Json(Value::Object(Map::new()));
        let mut payload = Json(Value::Object(Map::new()));
        let header_map = header.0.as_object_mut().ok_or_else(failure)?;
        let payload_map = payload.0.as_object_mut().ok_or_else(failure)?;
        for (name, value) in &self.claims {
            insert(payload_map, name.clone(), Value::String(value.to_string()));
        }
        if let Some(path) = &self.template {
            let bytes = read(path)?;
            let mut template = Json(serde_json::from_slice(&bytes).map_err(|_| failure())?);
            let map = template.0.as_object_mut().ok_or_else(failure)?;
            for (name, target) in [("header", &mut *header_map), ("payload", &mut *payload_map)] {
                if let Some(value) = map.remove(name) {
                    let mut value = Json(value);
                    let object = value.0.as_object_mut().ok_or_else(failure)?;
                    for (key, value) in std::mem::take(object) {
                        insert(target, key, value);
                    }
                }
            }
        }
        // Kafka layers configured claims, file template, then dynamic fields.
        insert(
            header_map,
            "alg".into(),
            Value::String(self.algorithm.name().into()),
        );
        insert(header_map, "typ".into(), Value::String("JWT".into()));
        insert(payload_map, "iat".into(), now.into());
        insert(
            payload_map,
            "exp".into(),
            now.checked_add(i64::from(self.expires))
                .ok_or_else(failure)?
                .into(),
        );
        insert(
            payload_map,
            "nbf".into(),
            now.checked_sub(i64::from(self.not_before))
                .ok_or_else(failure)?
                .into(),
        );
        if self.jti {
            let mut random = Zeroizing::new([0u8; 16]);
            SystemRandom::new()
                .fill(&mut *random)
                .map_err(|_| failure())?;
            insert(
                payload_map,
                "jti".into(),
                Value::String(
                    uuid::Builder::from_random_bytes(*random)
                        .into_uuid()
                        .to_string(),
                ),
            );
        }
        Ok((header, payload))
    }

    fn create(&self) -> std::result::Result<Zeroizing<String>, String> {
        let bytes = match &self.key {
            KeySource::File(path) => read(path)?,
            KeySource::Inline(value) => Zeroizing::new(value.as_bytes().to_vec()),
        };
        let key = PKey::private_key_from_pem_passphrase(&bytes, self.passphrase.as_bytes())
            .map_err(|_| failure())?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|d| i64::try_from(d.as_secs()).ok())
            .ok_or_else(failure)?;
        let (header, payload) = self.template(now)?;
        let header = Zeroizing::new(serde_json::to_vec(&header.0).map_err(|_| failure())?);
        let payload = Zeroizing::new(serde_json::to_vec(&payload.0).map_err(|_| failure())?);
        let header = Zeroizing::new(URL_SAFE_NO_PAD.encode(&*header));
        let payload = Zeroizing::new(URL_SAFE_NO_PAD.encode(&*payload));
        let mut input = Zeroizing::new(format!("{}.{}", &*header, &*payload));
        let signature = self.algorithm.sign(&key, input.as_bytes())?;
        let signature = Zeroizing::new(URL_SAFE_NO_PAD.encode(&*signature));
        input.push('.');
        input.push_str(&signature);
        if input.len() > super::LIMIT {
            return Err(failure());
        }
        Ok(input)
    }
}

impl Assertion {
    pub(super) fn create(&self) -> std::result::Result<Zeroizing<String>, String> {
        match self {
            Self::Signed(settings) => settings.create(),
            Self::File(path) => {
                let bytes = read(path)?;
                let value = std::str::from_utf8(&bytes)
                    .map_err(|_| failure())?
                    .trim_ascii();
                if value.is_empty() || !value.bytes().all(|b| b.is_ascii_graphic()) {
                    return Err(failure());
                }
                Ok(Zeroizing::new(value.to_owned()))
            }
        }
    }
}

fn number(values: &HashMap<String, String>, key: &str, default: u32) -> Result<u32> {
    let value = values
        .get(key)
        .map_or(Ok(default), |value| value.parse::<u32>())
        .map_err(|_| Error::Config("invalid OAuth assertion duration".into()))?;
    if value > i32::MAX.cast_unsigned() {
        return Err(Error::Config(
            "OAuth assertion duration exceeds Java integer range".into(),
        ));
    }
    Ok(value)
}

pub(super) fn configured(
    values: &HashMap<String, String>,
    required: bool,
) -> Result<Option<Assertion>> {
    if let Some(file) = values.get("sasl.oauthbearer.assertion.file") {
        if file.is_empty() {
            return Err(Error::Config("OAuth assertion file path is empty".into()));
        }
        return Ok(Some(Assertion::File(PathBuf::from(file))));
    }
    if !required && !values.contains_key("sasl.oauthbearer.assertion.claim.iss") {
        return Ok(None);
    }
    let algorithm = Algorithm::parse(
        values
            .get("sasl.oauthbearer.assertion.algorithm")
            .map_or("RS256", String::as_str),
    )?;
    let key = match (
        values.get("sasl.oauthbearer.assertion.private.key.file"),
        values.get("sasl.oauthbearer.assertion.private.key.pem"),
    ) {
        (Some(file), None) if !file.is_empty() => KeySource::File(PathBuf::from(file)),
        (None, Some(pem)) if !pem.is_empty() && pem.len() <= super::LIMIT => {
            KeySource::Inline(Zeroizing::new(pem.clone()))
        }
        _ => {
            return Err(Error::Config(
                "configure exactly one OAuth assertion private-key source".into(),
            ));
        }
    };
    let template = super::http::alias(
        values,
        &[
            "sasl.oauthbearer.assertion.template.file",
            "sasl.oauthbearer.assertion.jwt.template.file",
        ],
    )?;
    let mut claims = Vec::new();
    for (key, name) in [
        ("sasl.oauthbearer.assertion.claim.aud", "aud"),
        ("sasl.oauthbearer.assertion.claim.iss", "iss"),
        ("sasl.oauthbearer.assertion.claim.sub", "sub"),
    ] {
        if let Some(value) = values.get(key) {
            if value.is_empty() || value.len() > 8192 {
                return Err(Error::Config("invalid OAuth assertion claim".into()));
            }
            claims.push((name.into(), Zeroizing::new(value.clone())));
        }
    }
    let jti = match values.get("sasl.oauthbearer.assertion.claim.jti.include") {
        None => false,
        Some(value) if value.eq_ignore_ascii_case("false") => false,
        Some(value) if value.eq_ignore_ascii_case("true") => true,
        _ => {
            return Err(Error::Config(
                "OAuth assertion jti.include must be true or false".into(),
            ));
        }
    };
    Ok(Some(Assertion::Signed(Box::new(Signing {
        algorithm,
        key,
        passphrase: Zeroizing::new(
            values
                .get("sasl.oauthbearer.assertion.private.key.passphrase")
                .cloned()
                .unwrap_or_default(),
        ),
        template: template.map(PathBuf::from),
        claims,
        expires: number(values, "sasl.oauthbearer.assertion.claim.exp.seconds", 300)?,
        not_before: number(values, "sasl.oauthbearer.assertion.claim.nbf.seconds", 60)?,
        jti,
    }))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use openssl::{
        bn::BigNum,
        ec::{EcGroup, EcKey},
        rsa::Rsa,
        sign::Verifier,
        symm::Cipher,
    };
    use std::io::Write;

    fn settings(algorithm: Algorithm, key: &PKey<Private>) -> Signing {
        let pem = Zeroizing::new(key.private_key_to_pem_pkcs8().unwrap());
        Signing {
            algorithm,
            key: KeySource::Inline(Zeroizing::new(std::str::from_utf8(&pem).unwrap().into())),
            passphrase: Zeroizing::new(String::new()),
            template: None,
            claims: vec![("iss".into(), Zeroizing::new("fixture-client".into()))],
            expires: 300,
            not_before: 60,
            jti: false,
        }
    }

    fn ec(curve: Nid) -> PKey<Private> {
        PKey::from_ec_key(EcKey::generate(&EcGroup::from_curve_name(curve).unwrap()).unwrap())
            .unwrap()
    }

    #[test]
    fn native_jws_signatures_verify_with_expected_algorithms_and_jose_ec_encoding() {
        let rsa = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
        let p256 = ec(Nid::X9_62_PRIME256V1);
        let p384 = ec(Nid::SECP384R1);
        let p521 = ec(Nid::SECP521R1);
        let ed25519 = PKey::generate_ed25519().unwrap();
        let ed448 = PKey::generate_ed448().unwrap();
        for (name, algorithm, key, width) in [
            ("RS256", Algorithm::Rs256, &rsa, None),
            ("RS384", Algorithm::Rs384, &rsa, None),
            ("RS512", Algorithm::Rs512, &rsa, None),
            ("PS256", Algorithm::Ps256, &rsa, None),
            ("PS384", Algorithm::Ps384, &rsa, None),
            ("PS512", Algorithm::Ps512, &rsa, None),
            ("ES256", Algorithm::Es256, &p256, Some(32)),
            ("ES384", Algorithm::Es384, &p384, Some(48)),
            ("ES512", Algorithm::Es512, &p521, Some(66)),
            ("EdDSA", Algorithm::EdDsa, &ed25519, None),
            ("EdDSA", Algorithm::EdDsa, &ed448, None),
        ] {
            let jwt = settings(algorithm, key).create().unwrap();
            let pieces: Vec<_> = jwt.split('.').collect();
            assert_eq!(pieces.len(), 3);
            let header = Zeroizing::new(URL_SAFE_NO_PAD.decode(pieces[0]).unwrap());
            let header: Value = serde_json::from_slice(&header).unwrap();
            assert_eq!(header["alg"], name);
            assert_eq!(header["typ"], "JWT");
            let signature = Zeroizing::new(URL_SAFE_NO_PAD.decode(pieces[2]).unwrap());
            let signature = if let Some(width) = width {
                assert_eq!(signature.len(), 2 * width);
                Zeroizing::new(
                    EcdsaSig::from_private_components(
                        BigNum::from_slice(&signature[..width]).unwrap(),
                        BigNum::from_slice(&signature[width..]).unwrap(),
                    )
                    .unwrap()
                    .to_der()
                    .unwrap(),
                )
            } else {
                signature
            };
            let digest = match name {
                "RS256" | "PS256" | "ES256" => Some(MessageDigest::sha256()),
                "RS384" | "PS384" | "ES384" => Some(MessageDigest::sha384()),
                "RS512" | "PS512" | "ES512" => Some(MessageDigest::sha512()),
                _ => None,
            };
            let mut verifier = digest.map_or_else(
                || Verifier::new_without_digest(key).unwrap(),
                |digest| Verifier::new(digest, key).unwrap(),
            );
            if name.starts_with("PS") {
                verifier.set_rsa_padding(Padding::PKCS1_PSS).unwrap();
                verifier
                    .set_rsa_pss_saltlen(RsaPssSaltlen::DIGEST_LENGTH)
                    .unwrap();
                verifier.set_rsa_mgf1_md(digest.unwrap()).unwrap();
            }
            let input = Zeroizing::new(format!("{}.{}", pieces[0], pieces[1]));
            assert!(
                verifier
                    .verify_oneshot(&signature, input.as_bytes())
                    .unwrap()
            );
        }
    }

    #[test]
    fn template_precedence_matches_config_then_file_then_dynamic_fields() {
        let key = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
        let mut template = tempfile::NamedTempFile::new().unwrap();
        write!(template, r#"{{"header":{{"alg":"none","typ":"bad","kid":"fixture"}},"payload":{{"iss":"from-file","exp":0,"iat":0,"nbf":0,"jti":"file-jti"}}}}"#).unwrap();
        let mut signing = settings(Algorithm::Rs256, &key);
        signing.template = Some(template.path().into());
        let (header, payload) = signing.template(1000).unwrap();
        assert_eq!(header.0["alg"], "RS256");
        assert_eq!(header.0["typ"], "JWT");
        assert_eq!(header.0["kid"], "fixture");
        assert_eq!(payload.0["iss"], "from-file");
        assert_eq!(payload.0["iat"], 1000);
        assert_eq!(payload.0["exp"], 1300);
        assert_eq!(payload.0["nbf"], 940);
        assert_eq!(payload.0["jti"], "file-jti");
        signing.jti = true;
        let (_, payload) = signing.template(1000).unwrap();
        assert_eq!(
            uuid::Uuid::parse_str(payload.0["jti"].as_str().unwrap())
                .unwrap()
                .get_version_num(),
            4
        );
        assert!(signing.template(i64::MAX).is_err());
        assert!(signing.template(i64::MIN).is_err());
    }

    #[test]
    fn encrypted_key_password_failures_and_algorithm_key_mismatches_are_safe() {
        let key = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
        let pem = Zeroizing::new(
            key.private_key_to_pem_pkcs8_passphrase(
                Cipher::aes_256_cbc(),
                b"SYNTHETIC-PRIVATE-PASSWORD",
            )
            .unwrap(),
        );
        let mut signing = settings(Algorithm::Rs256, &key);
        signing.key = KeySource::Inline(Zeroizing::new(std::str::from_utf8(&pem).unwrap().into()));
        signing.passphrase = Zeroizing::new("SYNTHETIC-PRIVATE-PASSWORD".into());
        assert!(signing.create().is_ok());
        signing.passphrase = Zeroizing::new("SYNTHETIC-WRONG-PASSWORD".into());
        assert_eq!(signing.create().unwrap_err(), failure());
        assert!(Algorithm::Es256.validate_key(&key).is_err());
        assert!(Algorithm::Es256.validate_key(&ec(Nid::SECP384R1)).is_err());
        assert!(Algorithm::parse("none").is_err());
        assert!(Algorithm::parse("PRIVATE-ALGORITHM").is_err());
    }

    #[test]
    fn file_assertion_has_official_precedence_and_reloads_without_hidden_fallback() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        writeln!(file, "first.synthetic.assertion").unwrap();
        let values = HashMap::from([
            (
                "sasl.oauthbearer.assertion.file".into(),
                file.path().to_str().unwrap().into(),
            ),
            (
                "sasl.oauthbearer.assertion.algorithm".into(),
                "ignored-invalid-algorithm".into(),
            ),
            (
                "sasl.oauthbearer.assertion.private.key.file".into(),
                "/nonexistent/ignored-key".into(),
            ),
        ]);
        let assertion = configured(&values, false).unwrap().unwrap();
        assert_eq!(&*assertion.create().unwrap(), "first.synthetic.assertion");
        file.as_file_mut().set_len(0).unwrap();
        assert!(assertion.create().is_err());
    }

    #[test]
    fn owned_template_cleanup_clears_nested_strings_and_keys() {
        let mut value =
            serde_json::json!({"PRIVATE-KEY": ["PRIVATE-VALUE", {"nested":"PRIVATE-NESTED"}]});
        clear(&mut value);
        assert_eq!(value, serde_json::json!({}));
    }
}

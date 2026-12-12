//! Standard store PBE formats; all password primitives run in native libcrypto.
use super::{Reader, invalid};
use crate::error::Result;
use openssl::{
    cipher::{Cipher, CipherRef},
    cipher_ctx::CipherCtx,
    hash::{Hasher, MessageDigest},
    pkey::PKey,
    sign::Signer,
};
use zeroize::{Zeroize, Zeroizing};

pub(super) const MAX_ITERATIONS: u32 = 1_000_000;
const PBES2: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 5, 13];
const PBKDF2: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 5, 12];
const PKCS12_PBE: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 12, 1];

fn backend(_: openssl::error::ErrorStack) -> crate::error::Error {
    invalid(
        "native store cryptography failed (wrong password, corrupt data or unavailable algorithm)",
    )
}
pub(super) fn algorithm(data: &[u8]) -> Result<(&[u8], &[u8])> {
    let mut outer = Reader(data);
    let mut inner = Reader(outer.der(0x30)?);
    outer.end()?;
    let oid = inner.der(6)?;
    Ok((oid, inner.0))
}
pub(super) fn digest_algorithm(der: &[u8], hmac: bool) -> Result<MessageDigest> {
    let (oid, params) = algorithm(der)?;
    if !params.is_empty() {
        let mut params = Reader(params);
        if !params.der(5)?.is_empty() {
            return Err(invalid("invalid digest parameters"));
        }
        params.end()?;
    }
    let digest = if hmac {
        match oid {
            [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 2, 7] => MessageDigest::sha1(),
            [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 2, 9] => MessageDigest::sha256(),
            [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 2, 10] => MessageDigest::sha384(),
            [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 2, 11] => MessageDigest::sha512(),
            _ => return Err(invalid("unsupported PBE digest")),
        }
    } else {
        match oid {
            [0x2b, 0x0e, 3, 2, 0x1a] => MessageDigest::sha1(),
            [0x60, 0x86, 0x48, 1, 0x65, 3, 4, 2, 1] => MessageDigest::sha256(),
            [0x60, 0x86, 0x48, 1, 0x65, 3, 4, 2, 2] => MessageDigest::sha384(),
            [0x60, 0x86, 0x48, 1, 0x65, 3, 4, 2, 3] => MessageDigest::sha512(),
            _ => return Err(invalid("unsupported store MAC digest")),
        }
    };
    Ok(digest)
}

// This OpenSSL API predates both supported OpenSSL branches. Password length is
// explicit, including embedded NUL; caller-owned output is always zeroized.
#[allow(unsafe_code)]
unsafe extern "C" {
    fn PKCS12_key_gen_utf8(
        pass: *const std::ffi::c_char,
        passlen: std::ffi::c_int,
        salt: *mut u8,
        saltlen: std::ffi::c_int,
        id: std::ffi::c_int,
        iterations: std::ffi::c_int,
        length: std::ffi::c_int,
        output: *mut u8,
        digest: *const openssl_sys::EVP_MD,
    ) -> std::ffi::c_int;
}
pub(super) fn p12_kdf(
    password: &str,
    salt: &[u8],
    id: i32,
    iterations: u32,
    length: usize,
    digest: MessageDigest,
) -> Result<Zeroizing<Vec<u8>>> {
    if salt.len() > 128 || iterations == 0 || iterations > MAX_ITERATIONS || length > 64 {
        return Err(invalid("PKCS12 KDF parameters exceed limits"));
    }
    if length == 0 {
        return Ok(Zeroizing::new(Vec::new()));
    }
    let passlen = i32::try_from(password.len())
        .map_err(|_| invalid("password exceeds native length limit"))?;
    let saltlen =
        i32::try_from(salt.len()).map_err(|_| invalid("salt exceeds native length limit"))?;
    let iterations = i32::try_from(iterations).map_err(|_| invalid("iteration limit"))?;
    let outputlen = i32::try_from(length).map_err(|_| invalid("key length limit"))?;
    let mut salt = salt.to_vec();
    let mut output = Zeroizing::new(vec![0; length]);
    openssl::init();
    #[allow(unsafe_code)]
    // SAFETY: all pointers borrow live buffers for this synchronous call; every
    // native length is checked, output is allocated to exactly outputlen bytes.
    let ok = unsafe {
        PKCS12_key_gen_utf8(
            password.as_ptr().cast(),
            passlen,
            salt.as_mut_ptr(),
            saltlen,
            id,
            iterations,
            outputlen,
            output.as_mut_ptr(),
            digest.as_ptr(),
        )
    };
    if ok != 1 {
        return Err(backend(openssl::error::ErrorStack::get()));
    }
    Ok(output)
}
pub(super) fn mac(
    password: &str,
    salt: &[u8],
    iterations: u32,
    digest: MessageDigest,
    data: &[u8],
) -> Result<Vec<u8>> {
    let key = p12_kdf(password, salt, 3, iterations, digest.size(), digest)?;
    let key = PKey::hmac(&key).map_err(backend)?;
    let mut signer = Signer::new(digest, &key).map_err(backend)?;
    signer.update(data).map_err(backend)?;
    signer.sign_to_vec().map_err(backend)
}

#[derive(Clone, Copy)]
enum Scheme {
    Aes128,
    Aes192,
    Aes256,
    TripleDes,
    Rc2_40,
    Rc2_128,
    Rc4_40,
    Rc4_128,
}
impl Scheme {
    const fn lengths(self) -> (usize, usize) {
        match self {
            Self::Aes128 => (16, 16),
            Self::Aes192 => (24, 16),
            Self::Aes256 => (32, 16),
            Self::TripleDes => (24, 8),
            Self::Rc2_40 => (5, 8),
            Self::Rc2_128 => (16, 8),
            Self::Rc4_40 => (5, 0),
            Self::Rc4_128 => (16, 0),
        }
    }
}
fn decrypt_with(
    cipher: &CipherRef,
    key: &[u8],
    iv: &[u8],
    data: &[u8],
) -> Result<Zeroizing<Vec<u8>>> {
    let mut ctx = CipherCtx::new().map_err(backend)?;
    ctx.decrypt_init(Some(cipher), None, None)
        .map_err(backend)?;
    ctx.set_key_length(key.len()).map_err(backend)?;
    ctx.decrypt_init(None, Some(key), if iv.is_empty() { None } else { Some(iv) })
        .map_err(backend)?;
    let mut output = Zeroizing::new(Vec::new());
    ctx.cipher_update_vec(data, &mut output).map_err(backend)?;
    ctx.cipher_final_vec(&mut output).map_err(backend)?;
    Ok(output)
}
fn decrypt(scheme: Scheme, key: &[u8], iv: &[u8], data: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    let common = match scheme {
        Scheme::Aes128 => Some(Cipher::aes_128_cbc()),
        Scheme::Aes192 => Some(Cipher::aes_192_cbc()),
        Scheme::Aes256 => Some(Cipher::aes_256_cbc()),
        Scheme::TripleDes => Some(Cipher::des_ede3_cbc()),
        _ => None,
    };
    if let Some(cipher) = common {
        return decrypt_with(cipher, key, iv, data);
    }
    #[cfg(kafka_openssl3)]
    {
        // Private context: legacy store ciphers never change process providers
        // or negotiated TLS cipher policy.
        let context = openssl::lib_ctx::LibCtx::new().map_err(backend)?;
        let _default =
            openssl::provider::Provider::load(Some(&context), "default").map_err(backend)?;
        let _legacy =
            openssl::provider::Provider::load(Some(&context), "legacy").map_err(backend)?;
        let name = match scheme {
            Scheme::Rc2_40 => "RC2-40-CBC",
            Scheme::Rc2_128 => "RC2-CBC",
            Scheme::Rc4_40 => "RC4-40",
            Scheme::Rc4_128 => "RC4",
            _ => return Err(invalid("unsupported cipher")),
        };
        let cipher = Cipher::fetch(Some(&context), name, None).map_err(backend)?;
        decrypt_with(&cipher, key, iv, data)
    }
    #[cfg(not(kafka_openssl3))]
    {
        let cipher = match scheme {
            Scheme::Rc2_40 => Cipher::rc2_40_cbc(),
            Scheme::Rc2_128 => Cipher::rc2_cbc(),
            Scheme::Rc4_40 | Scheme::Rc4_128 => Cipher::rc4(),
            _ => return Err(invalid("unsupported cipher")),
        };
        decrypt_with(cipher, key, iv, data)
    }
}

pub(super) fn pbe(
    algorithm_der: &[u8],
    ciphertext: &[u8],
    password: &str,
) -> Result<Zeroizing<Vec<u8>>> {
    let (oid, params) = algorithm(algorithm_der)?;
    let mut parameter = Reader(params);
    let mut params = Reader(parameter.der(0x30)?);
    parameter.end()?;
    if oid == PBES2 {
        let (kdf, kdfparams) = algorithm(params.tlv(0x30)?)?;
        if kdf != PBKDF2 {
            return Err(invalid("unsupported PBES2 KDF"));
        }
        let mut kdfparams = Reader(kdfparams);
        let mut derivation = Reader(kdfparams.der(0x30)?);
        kdfparams.end()?;
        let salt = derivation.der(4)?;
        if salt.len() > 128 {
            return Err(invalid("PBKDF2 salt exceeds limit"));
        }
        let iterations = derivation.integer(MAX_ITERATIONS)?;
        if iterations == 0 {
            return Err(invalid("invalid PBKDF2 iterations"));
        }
        let length = if derivation.0.first() == Some(&2) {
            Some(derivation.integer(64)? as usize)
        } else {
            None
        };
        let digest = if derivation.0.is_empty() {
            MessageDigest::sha1()
        } else {
            digest_algorithm(derivation.tlv(0x30)?, true)?
        };
        derivation.end()?;
        let (cipher, parameters) = algorithm(params.tlv(0x30)?)?;
        params.end()?;
        let scheme = match cipher {
            [0x60, 0x86, 0x48, 1, 0x65, 3, 4, 1, 2] => Scheme::Aes128,
            [0x60, 0x86, 0x48, 1, 0x65, 3, 4, 1, 22] => Scheme::Aes192,
            [0x60, 0x86, 0x48, 1, 0x65, 3, 4, 1, 42] => Scheme::Aes256,
            [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 3, 7] => Scheme::TripleDes,
            _ => return Err(invalid("unsupported PBES2 cipher")),
        };
        let mut parameters = Reader(parameters);
        let iv = parameters.der(4)?;
        parameters.end()?;
        let (keylen, ivlen) = scheme.lengths();
        if length.is_some_and(|length| length != keylen) || iv.len() != ivlen {
            return Err(invalid("invalid PBES2 key/IV length"));
        }
        let mut key = Zeroizing::new(vec![0; keylen]);
        openssl::pkcs5::pbkdf2_hmac(
            password.as_bytes(),
            salt,
            iterations as usize,
            digest,
            &mut key,
        )
        .map_err(backend)?;
        return decrypt(scheme, &key, iv, ciphertext);
    }
    if !oid.starts_with(PKCS12_PBE) || oid.len() != PKCS12_PBE.len() + 1 {
        return Err(invalid("unsupported PKCS12 PBE algorithm"));
    }
    let (scheme, two_key) = match oid[PKCS12_PBE.len()] {
        1 => (Scheme::Rc4_128, false),
        2 => (Scheme::Rc4_40, false),
        3 => (Scheme::TripleDes, false),
        4 => (Scheme::TripleDes, true),
        5 => (Scheme::Rc2_128, false),
        6 => (Scheme::Rc2_40, false),
        _ => return Err(invalid("unsupported PKCS12 PBE algorithm")),
    };
    let salt = params.der(4)?;
    let iterations = params.integer(MAX_ITERATIONS)?;
    params.end()?;
    let (keylen, ivlen) = scheme.lengths();
    let mut key = p12_kdf(
        password,
        salt,
        1,
        iterations,
        if two_key { 16 } else { keylen },
        MessageDigest::sha1(),
    )?;
    if two_key {
        let first = Zeroizing::new(key[..8].to_vec());
        key.extend_from_slice(&first);
    }
    let iv = p12_kdf(password, salt, 2, iterations, ivlen, MessageDigest::sha1())?;
    decrypt(scheme, &key, &iv, ciphertext)
}

pub(super) fn jceks(protected: &[u8], password: &str) -> Result<Zeroizing<Vec<u8>>> {
    if !password.is_ascii() {
        return Err(invalid("SunJCE private-key passwords must be ASCII"));
    }
    let mut outer = Reader(protected);
    let mut keyinfo = Reader(outer.der(0x30)?);
    outer.end()?;
    let (oid, params) = algorithm(keyinfo.tlv(0x30)?)?;
    if oid != [0x2b, 6, 1, 4, 1, 0x2a, 2, 19, 1] {
        return Err(invalid("unsupported SunJCE private-key protection"));
    }
    let mut params = Reader(params);
    let mut pbeparams = Reader(params.der(0x30)?);
    params.end()?;
    let salt = pbeparams.der(4)?;
    let iterations = pbeparams.integer(MAX_ITERATIONS)?;
    pbeparams.end()?;
    if salt.len() != 8 || iterations == 0 {
        return Err(invalid("invalid SunJCE PBE parameters"));
    }
    let encrypted = keyinfo.der(4)?;
    keyinfo.end()?;
    let mut salt = salt.to_vec();
    if salt[..4] == salt[4..] {
        salt[..4].reverse();
    }
    let mut derived = Zeroizing::new(Vec::with_capacity(32));
    for half in salt.chunks_exact(4) {
        let mut block = Zeroizing::new(half.to_vec());
        for _ in 0..iterations {
            let mut hash = Hasher::new(MessageDigest::md5()).map_err(backend)?;
            hash.update(&block).map_err(backend)?;
            hash.update(password.as_bytes()).map_err(backend)?;
            let mut digest = hash.finish().map_err(backend)?;
            block.zeroize();
            block.extend_from_slice(&digest);
            digest[..].zeroize();
        }
        derived.extend_from_slice(&block);
    }
    decrypt(Scheme::TripleDes, &derived[..24], &derived[24..], encrypted)
}

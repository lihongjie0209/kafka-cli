//! Private libcurl transfer ownership and cancellation implementation.
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use curl::{
    easy::{Auth, Easy2, Handler, List, ReadError, SslVersion, WriteError},
    multi::{Easy2Handle, Multi},
};
use zeroize::Zeroizing;

use super::{AuthMethod, HttpConfig, HttpError, encoded, form};

const BODY_LIMIT: usize = 2 * 1024 * 1024;
const HEADER_LIMIT: usize = 64 * 1024;
const POLL: Duration = Duration::from_millis(25);
// Official curl 8.21 multi.h: CURLOPTTYPE_LONG + 21; not yet in curl-sys bindings.
const QUICK_EXIT: curl_sys::CURLMoption = 21;

struct State {
    upload: Zeroizing<String>,
    offset: usize,
    response: Zeroizing<Vec<u8>>,
    headers: usize,
    limit: Option<&'static str>,
    cancelled: Arc<AtomicBool>,
}
impl Handler for State {
    fn read(&mut self, output: &mut [u8]) -> Result<usize, ReadError> {
        if self.cancelled.load(Ordering::Acquire) {
            return Err(ReadError::Abort);
        }
        let count = output
            .len()
            .min(self.upload.len().saturating_sub(self.offset));
        output[..count].copy_from_slice(&self.upload.as_bytes()[self.offset..self.offset + count]);
        self.offset += count;
        Ok(count)
    }
    fn write(&mut self, input: &[u8]) -> Result<usize, WriteError> {
        if self.cancelled.load(Ordering::Acquire) {
            return Ok(0);
        }
        if input.len() > BODY_LIMIT.saturating_sub(self.response.len()) {
            self.limit = Some("response");
            return Ok(0);
        }
        self.response.extend_from_slice(input);
        Ok(input.len())
    }
    fn header(&mut self, input: &[u8]) -> bool {
        self.headers = self.headers.saturating_add(input.len());
        if self.headers > HEADER_LIMIT {
            self.limit = Some("headers");
        }
        self.limit.is_none() && !self.cancelled.load(Ordering::Acquire)
    }
    fn progress(&mut self, _: f64, _: f64, _: f64, _: f64) -> bool {
        !self.cancelled.load(Ordering::Acquire)
    }
}

// Declaration order matters: detach and clean up the easy handle before the
// multi owner, while the borrowed configuration still owns NO_COPY key bytes.
struct Transfer<'a> {
    handle: Easy2Handle<State>,
    multi: Multi,
    _material: &'a HttpConfig,
}

#[expect(
    unsafe_code,
    reason = "checked official libcurl options missing from the Rust wrapper; borrowed key lives through easy cleanup"
)]
fn configure_tls(easy: &mut Easy2<State>, config: &HttpConfig) -> Result<(), HttpError> {
    easy.ssl_verify_peer(true)?;
    easy.ssl_verify_host(true)?;
    easy.ssl_version(SslVersion::Tlsv12)?;
    if let Some(ca) = &config.ca_pem {
        easy.ssl_cainfo_blob(ca)?;
        // CAINFO_BLOB overrides the default CA file, not an independent CAPATH.
        // Clear CAPATH so an explicit issuer CA cannot silently add system roots.
        let code = unsafe {
            curl_sys::curl_easy_setopt(
                easy.raw(),
                curl_sys::CURLOPT_CAPATH,
                std::ptr::null::<libc::c_char>(),
            )
        };
        if code != curl_sys::CURLE_OK {
            return Err(HttpError::Transport(code));
        }
    }
    if let Some(cert) = &config.client_certificate_pem {
        easy.ssl_cert_type("PEM")?;
        easy.ssl_cert_blob(cert)?;
    }
    if let Some(key) = &config.client_key_pem {
        easy.ssl_key_type("PEM")?;
        let mut blob = curl_sys::curl_blob {
            data: key.as_ptr().cast_mut().cast(),
            len: key.len(),
            flags: curl_sys::CURL_BLOB_NOCOPY,
        };
        // libcurl copies the blob descriptor, not its key data. Transfer's
        // material borrow prevents owner drop until native easy cleanup.
        let code = unsafe {
            curl_sys::curl_easy_setopt(easy.raw(), curl_sys::CURLOPT_SSLKEY_BLOB, &raw mut blob)
        };
        if code != curl_sys::CURLE_OK {
            return Err(HttpError::Transport(code));
        }
    }
    if let Some(ciphers) = &config.cipher_list {
        easy.ssl_cipher_list(ciphers)?;
    }
    Ok(())
}

#[expect(
    unsafe_code,
    reason = "checked CURLMOPT_QUICK_EXIT prevents joining an uninterruptible OS resolver during cancellation"
)]
fn multi() -> Result<Multi, HttpError> {
    let multi = Multi::new();
    // Official curl 8.21 multi.h: CURLOPTTYPE_LONG + 21. curl-sys includes
    // that source but has not exposed this particular additive option yet.
    let enabled: libc::c_long = 1;
    let code = unsafe { curl_sys::curl_multi_setopt(multi.raw(), QUICK_EXIT, enabled) };
    if code != curl_sys::CURLM_OK {
        return Err(HttpError::Configuration(
            "libcurl lacks cancellable resolver cleanup",
        ));
    }
    Ok(multi)
}

#[expect(
    unsafe_code,
    reason = "zeroizing temporary C strings avoid the wrapper's non-zeroizing credential CString; libcurl copies the option synchronously"
)]
fn credential(
    easy: &mut Easy2<State>,
    option: curl_sys::CURLoption,
    value: &str,
) -> Result<(), HttpError> {
    let mut bytes = Zeroizing::new(Vec::with_capacity(value.len() + 1));
    bytes.extend_from_slice(value.as_bytes());
    bytes.push(0);
    let code = unsafe {
        curl_sys::curl_easy_setopt(easy.raw(), option, bytes.as_ptr().cast::<libc::c_char>())
    };
    if code == curl_sys::CURLE_OK {
        Ok(())
    } else {
        Err(HttpError::Transport(code))
    }
}

fn easy(
    config: &HttpConfig,
    cancelled: Arc<AtomicBool>,
    started: Instant,
) -> Result<Easy2<State>, HttpError> {
    let upload = form(config);
    if upload.len() > 8 * 1024 * 1024 {
        return Err(HttpError::Limit("request"));
    }
    let size = u64::try_from(upload.len()).map_err(|_| HttpError::Limit("request"))?;
    let mut easy = Easy2::new(State {
        upload,
        offset: 0,
        response: Zeroizing::new(Vec::new()),
        headers: 0,
        limit: None,
        cancelled,
    });
    easy.url(&config.endpoint)?;
    easy.signal(false)?;
    easy.follow_location(false)?;
    easy.max_redirections(0)?;
    easy.proxy("")?; // Do not silently forward credentials to an environment-selected proxy.
    easy.progress(true)?;
    easy.post(true)?;
    easy.post_field_size(size)?;
    let mut headers = List::new();
    for header in [
        "Content-Type: application/x-www-form-urlencoded",
        "Accept: application/json",
        "Cache-Control: no-cache",
        "Expect:",
    ] {
        headers.append(header)?;
    }
    easy.http_headers(headers)?;
    match config.auth_method {
        AuthMethod::Basic => {
            credential(&mut easy, curl_sys::CURLOPT_USERNAME, &config.client_id)?;
            credential(&mut easy, curl_sys::CURLOPT_PASSWORD, &config.client_secret)?;
            easy.http_auth(Auth::new().basic(true))?;
        }
        AuthMethod::BasicUrlEncoded => {
            credential(
                &mut easy,
                curl_sys::CURLOPT_USERNAME,
                &encoded(&config.client_id),
            )?;
            credential(
                &mut easy,
                curl_sys::CURLOPT_PASSWORD,
                &encoded(&config.client_secret),
            )?;
            easy.http_auth(Auth::new().basic(true))?;
        }
        AuthMethod::Post | AuthMethod::ClientAssertion(_) | AuthMethod::JwtBearer(_) => {}
    }
    configure_tls(&mut easy, config)?;
    let remaining = config
        .timeout
        .checked_sub(started.elapsed())
        .filter(|value| !value.is_zero())
        .ok_or(HttpError::Timeout)?;
    easy.timeout(remaining)?;
    easy.connect_timeout(config.connect_timeout.min(remaining))?;
    Ok(easy)
}

fn check(
    config: &HttpConfig,
    cancelled: &AtomicBool,
    started: Instant,
) -> Result<Duration, HttpError> {
    if cancelled.load(Ordering::Acquire) {
        return Err(HttpError::Cancelled);
    }
    config
        .timeout
        .checked_sub(started.elapsed())
        .filter(|value| !value.is_zero())
        .ok_or(HttpError::Timeout)
}

pub(super) fn perform(
    config: &HttpConfig,
    cancelled: Arc<AtomicBool>,
    started: Instant,
) -> Result<Zeroizing<Vec<u8>>, HttpError> {
    check(config, &cancelled, started)?;
    let observer = Arc::clone(&cancelled);
    let multi = multi()?;
    let easy = easy(config, cancelled, started)?;
    let handle = multi.add2(easy)?;
    let mut transfer = Transfer {
        handle,
        multi,
        _material: config,
    };
    loop {
        check(config, &observer, started)?;
        let running = transfer.multi.perform()?;
        let mut completion = None;
        transfer.multi.messages(|message| {
            if let Some(result) = message.result_for2(&transfer.handle) {
                completion = Some(result);
            }
        });
        if let Some(result) = completion {
            check(config, &observer, started)?;
            if let Some(part) = transfer.handle.get_ref().limit {
                return Err(HttpError::Limit(part));
            }
            result?;
            let status = transfer.handle.response_code()?;
            if !(200..300).contains(&status) {
                return Err(HttpError::Status(status));
            }
            return Ok(std::mem::take(&mut transfer.handle.get_mut().response));
        }
        if running == 0 {
            return Err(HttpError::InvalidResponse);
        }
        let remaining = check(config, &observer, started)?;
        let before = Instant::now();
        let events = transfer.multi.wait(&mut [], remaining.min(POLL))?;
        if events == 0 && before.elapsed() < Duration::from_millis(1) {
            std::thread::sleep(check(config, &observer, started)?.min(Duration::from_millis(5)));
        }
    }
}

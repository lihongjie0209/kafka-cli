//! Bounded, single-attempt Trogdor HTTP/JSON transport.

use std::{
    fmt,
    io::Read,
    ops::{Deref, DerefMut},
    time::{Duration, Instant},
};

use curl::easy::{Easy, List};
use serde_json::Value;
use zeroize::{Zeroize, Zeroizing};

pub const REQUEST_LIMIT: usize = 8 * 1024 * 1024;
const RESPONSE_LIMIT: usize = 16 * 1024 * 1024;

pub struct Json(pub Value);

impl Deref for Json {
    type Target = Value;
    fn deref(&self) -> &Value {
        &self.0
    }
}
impl DerefMut for Json {
    fn deref_mut(&mut self) -> &mut Value {
        &mut self.0
    }
}
impl Drop for Json {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

fn wipe(value: &mut Value) {
    match value {
        Value::String(text) => text.zeroize(),
        Value::Array(values) => values.iter_mut().for_each(wipe),
        Value::Object(values) => {
            for (mut key, mut value) in std::mem::take(values) {
                key.zeroize();
                wipe(&mut value);
            }
        }
        _ => {}
    }
}

#[derive(Debug)]
pub enum Failure {
    Http { status: u32, category: &'static str },
    Transport { code: u32 },
    Limit(&'static str),
    Json,
    Deadline,
}

impl fmt::Display for Failure {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Http { status, category } => write!(output, "Trogdor HTTP {status} ({category})"),
            Self::Transport { code } => write!(
                output,
                "Trogdor HTTP transport failed (curl code {code}); mutation outcome may be unknown"
            ),
            Self::Limit(part) => write!(output, "Trogdor {part} exceeds bounded size limit"),
            Self::Json => output.write_str("Trogdor response is not valid bounded JSON"),
            Self::Deadline => output.write_str(
                "Trogdor total HTTP deadline exhausted; mutation outcome may be unknown",
            ),
        }
    }
}
impl std::error::Error for Failure {}
impl From<curl::Error> for Failure {
    fn from(error: curl::Error) -> Self {
        if error.is_operation_timedout() {
            Self::Deadline
        } else {
            Self::Transport { code: error.code() }
        }
    }
}

pub fn request(
    target: &str,
    method: &str,
    path: &str,
    body: Option<&Value>,
    budget: Duration,
) -> Result<Json, Failure> {
    let started = Instant::now();
    let body = Zeroizing::new(
        body.map(serde_json::to_vec)
            .transpose()
            .map_err(|_| Failure::Json)?
            .unwrap_or_default(),
    );
    if body.len() > REQUEST_LIMIT {
        return Err(Failure::Limit("request"));
    }
    let mut easy = Easy::new();
    easy.url(&format!("http://{target}{path}"))?;
    easy.signal(false)?;
    easy.path_as_is(true)?;
    easy.follow_location(false)?;
    easy.max_redirections(0)?;
    easy.custom_request(method)?;
    let mut headers = List::new();
    headers.append("Accept: application/json")?;
    headers.append("Content-Type: application/json")?;
    headers.append("Expect:")?;
    easy.http_headers(headers)?;
    if method == "POST" || method == "PUT" {
        easy.post(true)?;
        easy.post_field_size(body.len() as u64)?;
        easy.custom_request(method)?;
    }
    let remaining = budget
        .checked_sub(started.elapsed())
        .filter(|value| !value.is_zero())
        .ok_or(Failure::Deadline)?;
    easy.timeout(remaining)?;
    easy.connect_timeout(remaining)?;
    let mut response = Zeroizing::new(Vec::new());
    let (mut oversized, mut header_size) = (false, 0usize);
    let result = {
        let mut cursor = std::io::Cursor::new(body.as_slice());
        let mut transfer = easy.transfer();
        transfer.read_function(|destination| {
            cursor
                .read(destination)
                .map_err(|_| curl::easy::ReadError::Abort)
        })?;
        transfer.write_function(|bytes| {
            if bytes.len() > RESPONSE_LIMIT.saturating_sub(response.len()) {
                oversized = true;
                return Ok(0);
            }
            response.extend_from_slice(bytes);
            Ok(bytes.len())
        })?;
        transfer.header_function(|bytes| {
            header_size = header_size.saturating_add(bytes.len());
            header_size <= 64 * 1024
        })?;
        transfer.perform()
    };
    if oversized {
        return Err(Failure::Limit("response"));
    }
    if header_size > 64 * 1024 {
        return Err(Failure::Limit("headers"));
    }
    result?;
    let status = easy.response_code()?;
    if !(200..300).contains(&status) {
        let category = match status {
            301..=399 => "RedirectRefused",
            400 => "BadRequest",
            401 => "Unauthenticated",
            403 => "Forbidden",
            404 => "NotFound",
            409 => "Conflict",
            500..=599 => "ServerError",
            _ => "HttpError",
        };
        return Err(Failure::Http { status, category });
    }
    serde_json::from_slice(&response)
        .map(Json)
        .map_err(|_| Failure::Json)
}

#[cfg(test)]
#[path = "trogdor_http_tests.rs"]
mod tests;

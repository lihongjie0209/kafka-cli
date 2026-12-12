//! Bounded readers for immutable embedded charset facts.
use std::io::Read as _;

use base64::{Engine as _, engine::general_purpose::STANDARD};

pub(super) type FactResult<T> = std::result::Result<T, String>;
const MAX_FACT_BYTES: usize = 8 * 1024 * 1024;

pub(super) fn decompress(encoded: &str) -> FactResult<Vec<u8>> {
    if encoded.len() > MAX_FACT_BYTES {
        return Err("embedded charset base64 exceeds size limit".into());
    }
    let compressed = STANDARD
        .decode(encoded.trim())
        .map_err(|error| format!("invalid embedded charset base64: {error}"))?;
    let mut decoder = flate2::bufread::GzDecoder::new(compressed.as_slice());
    let mut bytes = Vec::new();
    (&mut decoder)
        .take((MAX_FACT_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("invalid embedded charset gzip: {error}"))?;
    if bytes.len() > MAX_FACT_BYTES {
        return Err("embedded charset decompression exceeds 8 MiB".into());
    }
    if !decoder.into_inner().is_empty() {
        return Err("embedded charset gzip has trailing bytes".into());
    }
    Ok(bytes)
}

pub(super) struct Cursor<'a> {
    bytes: &'a [u8],
}

impl<'a> Cursor<'a> {
    pub(super) const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    pub(super) fn integer(&mut self) -> FactResult<u32> {
        let (integer, rest) = self
            .bytes
            .split_first_chunk::<4>()
            .ok_or_else(|| "truncated embedded charset integer".to_owned())?;
        self.bytes = rest;
        Ok(u32::from_be_bytes(*integer))
    }

    pub(super) fn count(&mut self, maximum: usize) -> FactResult<usize> {
        let value = usize::try_from(self.integer()?)
            .map_err(|_| "embedded charset count does not fit platform".to_owned())?;
        if value > maximum {
            return Err(format!("embedded charset count {value} exceeds {maximum}"));
        }
        Ok(value)
    }

    pub(super) fn units(&mut self, maximum: usize) -> FactResult<Vec<u16>> {
        let length = self.count(maximum)?;
        (0..length)
            .map(|_| {
                let (unit, rest) = self
                    .bytes
                    .split_first_chunk::<2>()
                    .ok_or_else(|| "truncated embedded charset UTF16 units".to_owned())?;
                self.bytes = rest;
                Ok(u16::from_be_bytes(*unit))
            })
            .collect()
    }

    pub(super) fn finish(self) -> FactResult<()> {
        if self.bytes.is_empty() {
            Ok(())
        } else {
            Err("embedded charset table has trailing data".into())
        }
    }
}

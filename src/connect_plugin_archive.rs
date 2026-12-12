//! Bounded ZIP/JAR metadata codec; never executes or loads Java bytecode.

use std::{collections::BTreeMap, io::Read};

use crate::error::{Error, Result};

const MAX_ARCHIVE: usize = 256 * 1024 * 1024;
const MAX_ENTRY: usize = 32 * 1024 * 1024;

fn invalid(message: &str) -> Error {
    Error::Usage(format!("invalid plugin archive: {message}"))
}

fn bytes(data: &[u8], offset: usize, length: usize) -> Result<&[u8]> {
    data.get(
        offset
            ..offset
                .checked_add(length)
                .ok_or_else(|| invalid("length overflow"))?,
    )
    .ok_or_else(|| invalid("truncated input"))
}

fn u16le(data: &[u8], offset: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(
        bytes(data, offset, 2)?
            .try_into()
            .map_err(|_| invalid("u16"))?,
    ))
}

fn u32le(data: &[u8], offset: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(
        bytes(data, offset, 4)?
            .try_into()
            .map_err(|_| invalid("u32"))?,
    ))
}

fn end_record(data: &[u8]) -> Result<usize> {
    (data.len().saturating_sub(65_557)..data.len().saturating_sub(21))
        .rev()
        .find(|&at| {
            data.get(at..at + 4) == Some(b"PK\x05\x06")
                && u16le(data, at + 20)
                    .is_ok_and(|length| at + 22 + usize::from(length) == data.len())
        })
        .ok_or_else(|| invalid("missing end record"))
}

/// Read ordinary nonencrypted ZIP entries, checking boundaries, size and CRC.
pub fn read(data: &[u8]) -> Result<BTreeMap<String, Vec<u8>>> {
    if data.len() > MAX_ARCHIVE {
        return Err(invalid("archive exceeds 256 MiB"));
    }
    let end = end_record(data)?;
    let count = u16le(data, end + 10)?;
    if u16le(data, end + 4)? != 0
        || u16le(data, end + 6)? != 0
        || u16le(data, end + 8)? != count
        || count == u16::MAX
    {
        return Err(invalid("multidisk/ZIP64 archives are unsupported"));
    }
    let central_size = u32le(data, end + 12)? as usize;
    let mut cursor = u32le(data, end + 16)? as usize;
    if cursor.checked_add(central_size) != Some(end) {
        return Err(invalid("central directory boundary"));
    }
    let mut entries = BTreeMap::new();
    let mut total = 0usize;
    for _ in 0..count {
        if bytes(data, cursor, 4)? != b"PK\x01\x02" {
            return Err(invalid("central directory signature"));
        }
        let flags = u16le(data, cursor + 8)?;
        let method = u16le(data, cursor + 10)?;
        if flags & 1 != 0 || !matches!(method, 0 | 8) {
            return Err(invalid("encrypted or unsupported compression"));
        }
        let crc = u32le(data, cursor + 16)?;
        let packed = u32le(data, cursor + 20)? as usize;
        let length = u32le(data, cursor + 24)? as usize;
        total = total
            .checked_add(length)
            .ok_or_else(|| invalid("expanded size overflow"))?;
        if length > MAX_ENTRY || total > MAX_ARCHIVE {
            return Err(invalid("expanded size limit"));
        }
        let name_length = usize::from(u16le(data, cursor + 28)?);
        let name = std::str::from_utf8(bytes(data, cursor + 46, name_length)?)
            .map_err(|_| invalid("non UTF-8 entry name"))?
            .to_owned();
        if name.starts_with('/') || name.contains('\\') || name.split('/').any(|part| part == "..")
        {
            return Err(invalid("unsafe entry name"));
        }
        let local = u32le(data, cursor + 42)? as usize;
        if bytes(data, local, 4)? != b"PK\x03\x04"
            || u16le(data, local + 8)? != method
            || u16le(data, local + 6)? != flags
        {
            return Err(invalid("local header mismatch"));
        }
        if flags & 8 == 0
            && (u32le(data, local + 14)? != crc
                || u32le(data, local + 18)? as usize != packed
                || u32le(data, local + 22)? as usize != length)
        {
            return Err(invalid("local size or CRC metadata mismatch"));
        }
        let local_name_length = usize::from(u16le(data, local + 26)?);
        if bytes(data, local + 30, local_name_length)? != name.as_bytes() {
            return Err(invalid("entry name mismatch"));
        }
        let start = local + 30 + local_name_length + usize::from(u16le(data, local + 28)?);
        if start
            .checked_add(packed)
            .is_none_or(|value| value > u32le(data, end + 16).unwrap_or(0) as usize)
        {
            return Err(invalid("entry overlaps directory"));
        }
        let compressed = bytes(data, start, packed)?;
        let value = if method == 0 {
            compressed.to_vec()
        } else {
            let mut value = Vec::new();
            flate2::read::DeflateDecoder::new(compressed)
                .take((length + 1) as u64)
                .read_to_end(&mut value)?;
            value
        };
        if value.len() != length || crc32fast::hash(&value) != crc {
            return Err(invalid("size or CRC mismatch"));
        }
        if entries.insert(name, value).is_some() {
            return Err(invalid("duplicate entry"));
        }
        cursor += 46
            + name_length
            + usize::from(u16le(data, cursor + 30)?)
            + usize::from(u16le(data, cursor + 32)?);
    }
    if cursor != end {
        return Err(invalid("central directory entry count"));
    }
    Ok(entries)
}

/// Write stored ZIP entries. Callers preserve all non-service entry payloads.
pub fn write(entries: &BTreeMap<String, Vec<u8>>) -> Result<Vec<u8>> {
    let mut output = Vec::new();
    let mut directory = Vec::new();
    for (name, value) in entries {
        let name_length = u16::try_from(name.len()).map_err(|_| invalid("entry name too long"))?;
        let length = u32::try_from(value.len()).map_err(|_| invalid("entry too large"))?;
        let offset = u32::try_from(output.len()).map_err(|_| invalid("archive too large"))?;
        let crc = crc32fast::hash(value);
        output.extend_from_slice(b"PK\x03\x04");
        for n in [20u16, 0x800, 0, 0, 0] {
            output.extend_from_slice(&n.to_le_bytes());
        }
        for n in [crc, length, length] {
            output.extend_from_slice(&n.to_le_bytes());
        }
        output.extend_from_slice(&name_length.to_le_bytes());
        output.extend_from_slice(&0u16.to_le_bytes());
        output.extend_from_slice(name.as_bytes());
        output.extend_from_slice(value);
        directory.extend_from_slice(b"PK\x01\x02");
        for n in [20u16, 20, 0x800, 0, 0, 0] {
            directory.extend_from_slice(&n.to_le_bytes());
        }
        for n in [crc, length, length] {
            directory.extend_from_slice(&n.to_le_bytes());
        }
        for n in [name_length, 0, 0, 0, 0] {
            directory.extend_from_slice(&n.to_le_bytes());
        }
        directory.extend_from_slice(&0u32.to_le_bytes());
        directory.extend_from_slice(&offset.to_le_bytes());
        directory.extend_from_slice(name.as_bytes());
    }
    let offset = u32::try_from(output.len()).map_err(|_| invalid("archive too large"))?;
    let length = u32::try_from(directory.len()).map_err(|_| invalid("directory too large"))?;
    let count = u16::try_from(entries.len()).map_err(|_| invalid("too many entries"))?;
    output.extend_from_slice(&directory);
    output.extend_from_slice(b"PK\x05\x06");
    for n in [0u16, 0, count, count] {
        output.extend_from_slice(&n.to_le_bytes());
    }
    output.extend_from_slice(&length.to_le_bytes());
    output.extend_from_slice(&offset.to_le_bytes());
    output.extend_from_slice(&0u16.to_le_bytes());
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zip_roundtrip_crc_truncation_and_duplicates() {
        let entries = BTreeMap::from([
            ("a.class".into(), vec![1, 2, 3]),
            ("META-INF/services/test".into(), b"example.Test\n".to_vec()),
        ]);
        let encoded = write(&entries).unwrap();
        assert_eq!(read(&encoded).unwrap(), entries);
        for end in 0..encoded.len() {
            assert!(read(&encoded[..end]).is_err());
        }
        let mut corrupt = encoded;
        corrupt[37] ^= 1;
        assert!(read(&corrupt).is_err());
        assert!(read(&write(&BTreeMap::from([("../escape".into(), vec![])])).unwrap()).is_err());
    }
}

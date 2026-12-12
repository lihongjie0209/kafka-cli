//! Kafka message set formats v0/v1, including the historical LZ4 header checksum.

use crate::error::{Error, Result};
use std::io::Read;

const LIMIT: usize = 64 * 1024 * 1024;

#[derive(Debug)]
pub(super) struct Record {
    pub offset: i64,
    pub timestamp: Option<i64>,
    pub log_append_time: bool,
    pub magic: u8,
    pub compression: u8,
    pub crc: u32,
    pub key: Option<Vec<u8>>,
    pub value: Option<Vec<u8>>,
}

fn invalid(message: &str) -> Error {
    Error::Config(format!("legacy message: {message}"))
}

fn field<'a>(data: &'a [u8], position: &mut usize) -> Result<Option<&'a [u8]>> {
    let length = data
        .get(*position..*position + 4)
        .ok_or_else(|| invalid("truncated field length"))?;
    let length = i32::from_be_bytes(length.try_into().map_err(|_| invalid("field length"))?);
    *position += 4;
    if length == -1 {
        return Ok(None);
    }
    let length = usize::try_from(length).map_err(|_| invalid("negative field length"))?;
    let end = position
        .checked_add(length)
        .ok_or_else(|| invalid("field length overflow"))?;
    let bytes = data
        .get(*position..end)
        .ok_or_else(|| invalid("truncated field"))?;
    *position = end;
    Ok(Some(bytes))
}

fn bounded_read(reader: impl Read, limit: usize) -> Result<Vec<u8>> {
    let mut output = Vec::new();
    reader
        .take(u64::try_from(limit).unwrap_or(u64::MAX) + 1)
        .read_to_end(&mut output)?;
    if output.len() > limit {
        return Err(invalid("decompression exceeds 64 MiB budget"));
    }
    Ok(output)
}

fn snappy(data: &[u8], limit: usize) -> Result<Vec<u8>> {
    let mut output = Vec::new();
    if !data.starts_with(b"\x82SNAPPY\0") {
        return Err(invalid("missing Xerial Snappy header"));
    }
    if data.get(8..16) != Some(&[0, 0, 0, 1, 0, 0, 0, 1]) {
        return Err(invalid("unknown Snappy header version"));
    }
    let mut position = 16;
    while position < data.len() {
        let size = data
            .get(position..position + 4)
            .ok_or_else(|| invalid("truncated Snappy chunk size"))?;
        let size =
            u32::from_be_bytes(size.try_into().map_err(|_| invalid("Snappy size"))?) as usize;
        position += 4;
        let end = position
            .checked_add(size)
            .ok_or_else(|| invalid("Snappy size overflow"))?;
        let chunk = data
            .get(position..end)
            .ok_or_else(|| invalid("truncated Snappy chunk"))?;
        let length =
            snap::raw::decompress_len(chunk).map_err(|_| invalid("invalid Snappy chunk"))?;
        if length > limit.saturating_sub(output.len()) {
            return Err(invalid("Snappy decompression exceeds budget"));
        }
        output.extend_from_slice(
            &snap::raw::Decoder::new()
                .decompress_vec(chunk)
                .map_err(|_| invalid("invalid Snappy chunk"))?,
        );
        position = end;
    }
    Ok(output)
}

fn decompress(data: &[u8], magic: u8, compression: u8, limit: usize) -> Result<Vec<u8>> {
    match compression {
        1 => bounded_read(flate2::read::GzDecoder::new(data), limit),
        2 => snappy(data, limit),
        3 => {
            let mut frame = data.to_vec();
            if magic == 0 {
                // KAFKA-3160: old writers hash the frame magic as part of the descriptor.
                if frame.len() < 7 || frame[..4] != [4, 34, 77, 24] {
                    return Err(invalid("invalid legacy LZ4 header"));
                }
                let checksum = 6
                    + if frame[4] & 8 != 0 { 8 } else { 0 }
                    + if frame[4] & 1 != 0 { 4 } else { 0 };
                if frame.len() <= checksum {
                    return Err(invalid("truncated LZ4 header"));
                }
                let hash = twox_hash::XxHash32::oneshot(0, &frame[..checksum]);
                if frame[checksum] != hash.to_le_bytes()[1] {
                    return Err(invalid("legacy LZ4 header checksum mismatch"));
                }
                frame[checksum] =
                    twox_hash::XxHash32::oneshot(0, &frame[4..checksum]).to_le_bytes()[1];
            }
            bounded_read(lz4_flex::frame::FrameDecoder::new(frame.as_slice()), limit)
        }
        _ => Err(invalid("unsupported legacy compression codec")),
    }
}

pub(super) fn decode(bytes: &[u8]) -> Result<Vec<Record>> {
    let mut budget = LIMIT;
    decode_with_budget(bytes, &mut budget, 0)
}

#[expect(
    clippy::too_many_lines,
    reason = "keep legacy wire validation and offset/timestamp translation in protocol order"
)]
fn decode_with_budget(bytes: &[u8], budget: &mut usize, depth: usize) -> Result<Vec<Record>> {
    if depth > 16 {
        return Err(invalid("compressed message nesting exceeds 16"));
    }
    if bytes.len() < 26 {
        return Err(invalid("truncated message"));
    }
    let offset = i64::from_be_bytes(bytes[..8].try_into().map_err(|_| invalid("offset"))?);
    let size = i32::from_be_bytes(bytes[8..12].try_into().map_err(|_| invalid("size"))?);
    if usize::try_from(size).ok().and_then(|s| s.checked_add(12)) != Some(bytes.len()) {
        return Err(invalid("message size mismatch"));
    }
    let crc = u32::from_be_bytes(bytes[12..16].try_into().map_err(|_| invalid("CRC"))?);
    if crc32fast::hash(&bytes[16..]) != crc {
        return Err(invalid("CRC32 mismatch"));
    }
    let magic = bytes[16];
    if magic > 1 {
        return Err(invalid("unsupported magic version"));
    }
    let attributes = bytes[17];
    let compression = attributes & 7;
    let mut position = 18;
    let timestamp = if magic == 1 {
        let timestamp = bytes
            .get(position..position + 8)
            .ok_or_else(|| invalid("truncated timestamp"))?;
        position += 8;
        Some(i64::from_be_bytes(
            timestamp.try_into().map_err(|_| invalid("timestamp"))?,
        ))
    } else {
        None
    };
    let key = field(bytes, &mut position)?;
    let value = field(bytes, &mut position)?;
    if position != bytes.len() {
        return Err(invalid("trailing message data"));
    }
    if compression == 0 {
        return Ok(vec![Record {
            offset,
            timestamp,
            log_append_time: attributes & 8 != 0,
            magic,
            compression,
            crc,
            key: key.map(<[u8]>::to_vec),
            value: value.map(<[u8]>::to_vec),
        }]);
    }
    let payload = decompress(
        value.ok_or_else(|| invalid("compressed message has null value"))?,
        magic,
        compression,
        *budget,
    )?;
    *budget = budget
        .checked_sub(payload.len())
        .ok_or_else(|| invalid("decompression budget exhausted"))?;
    let mut records = Vec::new();
    let mut cursor = 0;
    while cursor < payload.len() {
        let size = payload
            .get(cursor + 8..cursor + 12)
            .ok_or_else(|| invalid("truncated inner message header"))?;
        let size = i32::from_be_bytes(size.try_into().map_err(|_| invalid("inner size"))?);
        let total = usize::try_from(size)
            .ok()
            .and_then(|s| s.checked_add(12))
            .ok_or_else(|| invalid("invalid inner size"))?;
        let end = cursor
            .checked_add(total)
            .ok_or_else(|| invalid("inner length overflow"))?;
        let inner = payload
            .get(cursor..end)
            .ok_or_else(|| invalid("truncated inner message"))?;
        records.extend(decode_with_budget(inner, budget, depth + 1)?);
        cursor = end;
    }
    if records.is_empty() {
        return Err(invalid("empty compressed message set"));
    }
    if magic == 1 {
        let last = records
            .last()
            .ok_or_else(|| invalid("missing last record"))?
            .offset;
        let adjustment = offset
            .checked_sub(last)
            .ok_or_else(|| invalid("relative offset overflow"))?;
        for record in &mut records {
            record.offset = record
                .offset
                .checked_add(adjustment)
                .ok_or_else(|| invalid("absolute offset overflow"))?;
            if attributes & 8 != 0 {
                record.timestamp = timestamp;
                record.log_append_time = true;
            }
        }
    }
    Ok(records)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snappy_declared_size_is_bounded_before_allocation() {
        let mut bytes = b"\x82SNAPPY\0\0\0\0\x01\0\0\0\x01".to_vec();
        bytes.extend_from_slice(&4_u32.to_be_bytes());
        bytes.extend_from_slice(&[0x81, 0x80, 0x80, 0x20]); // 64 MiB + 1
        assert!(
            snappy(&bytes, LIMIT)
                .unwrap_err()
                .to_string()
                .contains("budget")
        );
    }

    #[test]
    fn invalid_lengths_and_nested_compression_are_rejected_without_panics() {
        for length in 0..26 {
            assert!(decode(&vec![0; length]).is_err());
        }
        assert!(
            decode_with_budget(&[], &mut 1024, 17)
                .unwrap_err()
                .to_string()
                .contains("nesting")
        );
        for bytes in [
            vec![0xff, 0xff, 0xff, 0xfe],
            vec![0x7f, 0xff, 0xff, 0xff],
            vec![0, 0, 0, 4, 1],
        ] {
            assert!(field(&bytes, &mut 0).is_err());
        }
    }
}

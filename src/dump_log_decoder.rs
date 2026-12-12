//! Native equivalents of Kafka's four built-in tools-api decoders.
//! No class named on the command line is dynamically loaded.

use crate::error::{Error, Result};

#[derive(Clone, Copy, Default)]
pub(super) struct PayloadDecoders {
    pub key: NativeDecoder,
    pub value: NativeDecoder,
}

impl PayloadDecoders {
    pub fn new(key: Option<&str>, value: Option<&str>) -> Result<Self> {
        Ok(Self {
            key: NativeDecoder::parse(key, "key")?,
            value: NativeDecoder::parse(value, "value")?,
        })
    }
}

#[derive(Clone, Copy, Default)]
pub(super) enum NativeDecoder {
    #[default]
    String,
    Integer,
    Long,
    Bytes,
}

impl NativeDecoder {
    pub fn parse(class: Option<&str>, field: &str) -> Result<Self> {
        let Some(class) = class else {
            return Ok(Self::String);
        };
        let name = match class {
            "org.apache.kafka.tools.api.StringDecoder"
            | "kafka.serializer.StringDecoder"
            | "org.apache.kafka.common.serialization.StringDeserializer" => "string",
            "org.apache.kafka.tools.api.IntegerDecoder" | "kafka.serializer.IntegerDecoder" => {
                "int"
            }
            "org.apache.kafka.tools.api.LongDecoder" | "kafka.serializer.LongDecoder" => "long",
            "org.apache.kafka.tools.api.DefaultDecoder" | "kafka.serializer.DefaultDecoder" => {
                "bytes"
            }
            other => other,
        };
        match name.to_ascii_lowercase().as_str() {
            "string" | "stringdecoder" => Ok(Self::String),
            "int" | "integer" | "integerdecoder" => Ok(Self::Integer),
            "long" | "longdecoder" => Ok(Self::Long),
            "bytes" | "bytearray" | "defaultdecoder" => Ok(Self::Bytes),
            _ => Err(Error::Unsupported(format!(
                "custom {field} decoder class '{class}' is not supported natively; use StringDecoder, IntegerDecoder, LongDecoder or DefaultDecoder"
            ))),
        }
    }

    pub fn decode(self, bytes: Option<&[u8]>) -> Result<String> {
        let Some(bytes) = bytes else {
            return Ok("null".into());
        };
        Ok(match self {
            Self::String => java_utf8(bytes),
            // Kafka ByteBuffer.getInt/getLong consume only the prefix; trailing
            // bytes are valid. Unlike Java BufferUnderflow, short inputs return
            // a CLI error, never a Rust panic.
            Self::Integer => i32::from_be_bytes(prefix(bytes, "IntegerDecoder")?).to_string(),
            Self::Long => i64::from_be_bytes(prefix(bytes, "LongDecoder")?).to_string(),
            Self::Bytes => {
                let mut text = String::from("[");
                for (index, byte) in bytes.iter().enumerate() {
                    if index != 0 {
                        text.push_str(", ");
                    }
                    text.push_str(&i8::from_ne_bytes([*byte]).to_string());
                }
                text.push(']');
                text
            }
        })
    }
}

fn prefix<const N: usize>(bytes: &[u8], name: &str) -> Result<[u8; N]> {
    bytes
        .get(..N)
        .and_then(|prefix| prefix.try_into().ok())
        .ok_or_else(|| {
            Error::Config(format!(
                "{name} requires at least {N} bytes, got {}",
                bytes.len()
            ))
        })
}

fn java_utf8(mut bytes: &[u8]) -> String {
    let mut text = String::new();
    loop {
        match std::str::from_utf8(bytes) {
            Ok(valid) => {
                text.push_str(valid);
                return text;
            }
            Err(error) => {
                let valid = error.valid_up_to();
                text.push_str(&String::from_utf8_lossy(&bytes[..valid]));
                bytes = &bytes[valid..];
                // Java treats an encoded UTF-16 surrogate as one malformed
                // sequence; Rust's default replacement consumes one byte.
                let surrogate = bytes.first() == Some(&0xed)
                    && bytes
                        .get(1)
                        .is_some_and(|byte| (0xa0..=0xbf).contains(byte));
                let invalid_len = if surrogate {
                    if bytes.get(2).is_some_and(|byte| byte & 0xc0 == 0x80) {
                        3
                    } else {
                        2
                    }
                } else {
                    error.error_len().unwrap_or(bytes.len())
                };
                text.push('\u{fffd}');
                bytes = &bytes[invalid_len..];
            }
        }
    }
}

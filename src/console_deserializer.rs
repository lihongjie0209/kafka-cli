//! Native implementations of Kafka's built-in console deserializers.
use std::collections::BTreeMap;

use crate::error::{Error, Result};

#[path = "console_charset.rs"]
mod charset;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextEncoding {
    Jdk(usize),
    Utf8,
    Latin1,
    Ascii,
    Utf16,
    Utf16Be,
    Utf16Le,
    ShiftJis,
    Gbk,
    Other(&'static encoding_rs::Encoding),
}

impl TextEncoding {
    fn parse(name: &str) -> Result<Self> {
        if let Some(index) = charset::lookup(name) {
            return Ok(Self::Jdk(index));
        }
        let name = charset::canonical(name).ok_or_else(|| {
            Error::Config(format!("unknown deserializer character encoding: {name}"))
        })?;
        let normalized = name.replace(['-', '_'], "").to_ascii_uppercase();
        Ok(match normalized.as_str() {
            "UTF8" => Self::Utf8,
            "ISO88591" | "LATIN1" | "ISOIR100" => Self::Latin1,
            "USASCII" | "ASCII" => Self::Ascii,
            "UTF16" | "UNICODE" => Self::Utf16,
            "UTF16BE" => Self::Utf16Be,
            "UTF16LE" => Self::Utf16Le,
            "SHIFTJIS" | "SJIS" => Self::ShiftJis,
            "GBK" | "CP936" => Self::Gbk,
            _ => Self::Other(
                encoding_rs::Encoding::for_label(name.as_bytes()).ok_or_else(|| {
                    Error::Config(format!("unknown deserializer character encoding: {name}"))
                })?,
            ),
        })
    }

    fn decode(self, bytes: &[u8]) -> String {
        match self {
            Self::Jdk(index) => charset::decode(index, bytes),
            Self::Latin1 => bytes.iter().map(|&byte| char::from(byte)).collect(),
            Self::Ascii => bytes
                .iter()
                .map(|&byte| {
                    if byte < 128 {
                        char::from(byte)
                    } else {
                        '\u{fffd}'
                    }
                })
                .collect(),
            Self::Utf16 | Self::Utf16Be | Self::Utf16Le => {
                let (little, bytes) = match (self, bytes) {
                    (Self::Utf16, [0xff, 0xfe, rest @ ..]) => (true, rest),
                    (Self::Utf16, [0xfe, 0xff, rest @ ..]) => (false, rest),
                    (Self::Utf16Le, _) => (true, bytes),
                    _ => (false, bytes),
                };
                let mut units = bytes.chunks_exact(2).map(|pair| {
                    if little {
                        u16::from_le_bytes([pair[0], pair[1]])
                    } else {
                        u16::from_be_bytes([pair[0], pair[1]])
                    }
                });
                let mut text = String::new();
                let mut trailing_high = false;
                while let Some(unit) = units.next() {
                    let codepoint = if (0xd800..=0xdbff).contains(&unit) {
                        match units.next() {
                            Some(low) if (0xdc00..=0xdfff).contains(&low) => {
                                0x10000 + ((u32::from(unit) - 0xd800) << 10) + u32::from(low)
                                    - 0xdc00
                            }
                            Some(_) => 0xfffd,
                            None => {
                                trailing_high = true;
                                0xfffd
                            }
                        }
                    } else {
                        u32::from(unit)
                    };
                    text.push(char::from_u32(codepoint).unwrap_or('\u{fffd}'));
                }
                if bytes.len() % 2 != 0 && !trailing_high {
                    text.push('\u{fffd}');
                }
                text
            }
            Self::Utf8 => java_utf8(bytes),
            Self::ShiftJis => decode_java_asian(bytes, false),
            Self::Gbk => decode_java_asian(bytes, true),
            Self::Other(encoding) if encoding == encoding_rs::WINDOWS_1252 => {
                let mut text = String::new();
                for &byte in bytes {
                    if matches!(byte, 0x81 | 0x8d | 0x8f | 0x90 | 0x9d) {
                        text.push('\u{fffd}');
                    } else {
                        text.push_str(&encoding.decode_without_bom_handling(&[byte]).0);
                    }
                }
                text
            }
            Self::Other(encoding) => encoding.decode_without_bom_handling(bytes).0.into_owned(),
        }
    }
}

fn decode_java_asian(mut bytes: &[u8], gbk: bool) -> String {
    let mut output = String::new();
    let encoding = if gbk {
        encoding_rs::GBK
    } else {
        encoding_rs::SHIFT_JIS
    };
    while let Some((&first, rest)) = bytes.split_first() {
        if first < 128 {
            output.push(char::from(first));
            bytes = rest;
            continue;
        }
        if !gbk && (0xa1..=0xdf).contains(&first) {
            output.push(char::from_u32(0xff61 + u32::from(first - 0xa1)).unwrap_or('\u{fffd}'));
            bytes = rest;
            continue;
        }
        let lead = if gbk {
            (0x81..=0xfe).contains(&first)
        } else {
            (0x81..=0x9f).contains(&first) || (0xe0..=0xea).contains(&first)
        };
        let trail = rest.first().is_some_and(|&byte| {
            (0x40..=if gbk { 0xfe } else { 0xfc }).contains(&byte) && byte != 0x7f
        });
        if lead && trail {
            output.push_str(&encoding.decode_without_bom_handling(&bytes[..2]).0);
            bytes = &bytes[2..];
        } else {
            output.push('\u{fffd}');
            bytes = rest;
        }
    }
    output
}

pub fn java_utf8(mut bytes: &[u8]) -> String {
    let mut text = String::new();
    while !bytes.is_empty() {
        match std::str::from_utf8(bytes) {
            Ok(valid) => {
                text.push_str(valid);
                break;
            }
            Err(error) => {
                let (valid, rest) = bytes.split_at(error.valid_up_to());
                // valid_up_to is the UTF-8 validator's proven-valid boundary.
                if let Ok(valid) = std::str::from_utf8(valid) {
                    text.push_str(valid);
                }
                text.push('\u{fffd}');
                let surrogate = rest.first() == Some(&0xed)
                    && rest.get(1).is_some_and(|byte| (0xa0..=0xbf).contains(byte));
                let skip = if surrogate {
                    if rest.get(2).is_some_and(|byte| (0x80..=0xbf).contains(byte)) {
                        3
                    } else {
                        2
                    }
                } else {
                    error.error_len().unwrap_or(rest.len())
                };
                bytes = &rest[skip..];
            }
        }
    }
    text
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NativeDeserializer {
    #[default]
    Raw,
    Utf8String,
    Text(TextEncoding),
    Short,
    Integer,
    Long,
    Float,
    Double,
    Boolean,
    Uuid(TextEncoding),
    Bytes,
    ByteArray,
    ByteBuffer,
    Void,
    List {
        inner: &'static str,
        encoding: TextEncoding,
    },
}

impl NativeDeserializer {
    pub(crate) fn parse(class: Option<&str>, field: &str) -> Result<Self> {
        let Some(class) = class.filter(|class| !class.is_empty()) else {
            return Ok(Self::Raw);
        };
        let name = class
            .strip_prefix("org.apache.kafka.common.serialization.")
            .ok_or_else(|| {
                Error::Unsupported(format!(
                    "Java {field} deserializer class {class} cannot be loaded by the native client"
                ))
            })?;
        Ok(match name {
            "StringDeserializer" => Self::Utf8String,
            "ShortDeserializer" => Self::Short,
            "IntegerDeserializer" => Self::Integer,
            "LongDeserializer" => Self::Long,
            "FloatDeserializer" => Self::Float,
            "DoubleDeserializer" => Self::Double,
            "BooleanDeserializer" => Self::Boolean,
            "UUIDDeserializer" => Self::Uuid(TextEncoding::Utf8),
            "BytesDeserializer" => Self::Bytes,
            "ByteArrayDeserializer" => Self::ByteArray,
            "ByteBufferDeserializer" => Self::ByteBuffer,
            "VoidDeserializer" => Self::Void,
            "ListDeserializer" => Self::List {
                inner: "",
                encoding: TextEncoding::Utf8,
            },
            _ => {
                return Err(Error::Unsupported(format!(
                    "unimplemented built-in {field} deserializer: {class}"
                )));
            }
        })
    }

    pub(crate) fn configured(
        self,
        field: &str,
        properties: &BTreeMap<String, String>,
    ) -> Result<Self> {
        if matches!(self, Self::List { .. }) {
            return Self::configure_list(field, properties);
        }
        if !matches!(self, Self::Utf8String | Self::Uuid(_)) {
            return Ok(self);
        }
        // Kafka DefaultMessageFormatter strips `<field>.deserializer.` before
        // configuring its deserializer. Accept the earlier CLI spelling too.
        let component = format!("{field}.deserializer.");
        let specific = if field == "key" { "key" } else { "value" };
        let encoding = properties
            .get(&format!("{component}{specific}.deserializer.encoding"))
            .or_else(|| properties.get(&format!("{component}deserializer.encoding")))
            .or_else(|| properties.get(&format!("{component}encoding")))
            .or_else(|| properties.get("deserializer.encoding"));
        let encoding = encoding.map_or(Ok(TextEncoding::Utf8), |name| TextEncoding::parse(name))?;
        Ok(match self {
            Self::Uuid(_) => Self::Uuid(encoding),
            _ if encoding == TextEncoding::Utf8 => Self::Utf8String,
            _ => Self::Text(encoding),
        })
    }

    fn configure_list(field: &str, properties: &BTreeMap<String, String>) -> Result<Self> {
        let component = format!("{field}.deserializer.");
        let kind = if field == "key" { "key" } else { "value" };
        let property = |suffix: &str| {
            properties.get(&format!("{component}default.list.{kind}.serde.{suffix}"))
        };
        let list = property("type").ok_or_else(|| {
            Error::Config("ListDeserializer requires default.list.*.serde.type".into())
        })?;
        if !matches!(
            list.as_str(),
            "java.util.ArrayList"
                | "java.util.LinkedList"
                | "java.util.Vector"
                | "java.util.Stack"
                | "java.util.concurrent.CopyOnWriteArrayList"
        ) {
            return Err(Error::Unsupported(
                "custom Java list classes cannot execute in the native process".into(),
            ));
        }
        let serde = property("inner")
            .and_then(|value| value.strip_prefix("org.apache.kafka.common.serialization.Serdes$"))
            .ok_or_else(|| {
                Error::Config("ListDeserializer requires a built-in inner serde class".into())
            })?;
        let inner = match serde {
            "ShortSerde" => "ShortDeserializer",
            "IntegerSerde" => "IntegerDeserializer",
            "LongSerde" => "LongDeserializer",
            "FloatSerde" => "FloatDeserializer",
            "DoubleSerde" => "DoubleDeserializer",
            "StringSerde" => "StringDeserializer",
            "UUIDSerde" => "UUIDDeserializer",
            "BooleanSerde" => "BooleanDeserializer",
            "BytesSerde" => "BytesDeserializer",
            "ByteArraySerde" => "ByteArrayDeserializer",
            "ByteBufferSerde" => "ByteBufferDeserializer",
            "VoidSerde" => "VoidDeserializer",
            _ => {
                return Err(Error::Unsupported(
                    "custom or recursively configured inner list serde is not executable".into(),
                ));
            }
        };
        let encoding_name = properties
            .get(&format!("{component}{kind}.deserializer.encoding"))
            .or_else(|| properties.get(&format!("{component}deserializer.encoding")));
        let encoding =
            encoding_name.map_or(Ok(TextEncoding::Utf8), |name| TextEncoding::parse(name))?;
        Ok(Self::List { inner, encoding })
    }

    pub(crate) fn render(self, bytes: Option<&[u8]>, null_literal: &[u8]) -> Result<Vec<u8>> {
        // The official formatter substitutes its null literal *before* invoking
        // the configured deserializer, including numeric deserializers.
        let bytes = bytes.unwrap_or(null_literal);
        let text = match self {
            Self::Raw => return Ok(bytes.to_vec()),
            Self::Utf8String => java_utf8(bytes),
            Self::Text(encoding) => encoding.decode(bytes),
            Self::Short => i16::from_be_bytes(fixed(bytes)?).to_string(),
            Self::Integer => i32::from_be_bytes(fixed(bytes)?).to_string(),
            Self::Long => i64::from_be_bytes(fixed(bytes)?).to_string(),
            Self::Float => java_float(f64::from(f32::from_be_bytes(fixed(bytes)?)), format!("{:?}", f32::from_be_bytes(fixed(bytes)?))),
            Self::Double => java_float(f64::from_be_bytes(fixed(bytes)?), format!("{:?}", f64::from_be_bytes(fixed(bytes)?))),
            Self::Boolean => match bytes { [0] => "false".into(), [1] => "true".into(), _ => return Err(Error::Config("BooleanDeserializer requires one byte equal to 0 or 1".into())) },
            Self::Uuid(encoding) => java_uuid(&encoding.decode(bytes))?,
            Self::Bytes => {
                use std::fmt::Write;
                let mut text = String::new();
                for &byte in bytes {
                    if (b' '..=b'~').contains(&byte) && byte != b'\\' { text.push(char::from(byte)); }
                    else { write!(&mut text, "\\x{byte:02X}").map_err(|_| Error::Config("byte display formatting failed".into()))?; }
                }
                text
            }
            // A JVM array identity is not meaningful in this process. Preserve
            // the decoded byte values with deterministic signed-byte rendering.
            Self::ByteArray => format!("{:?}", bytes.iter().map(|&byte| i8::from_ne_bytes([byte])).collect::<Vec<_>>()),
            Self::ByteBuffer => format!("java.nio.HeapByteBuffer[pos=0 lim={} cap={}]", bytes.len(), bytes.len()),
            Self::Void => return Err(Error::Config("VoidDeserializer requires null input; the console formatter supplies a non-null literal".into())),
            Self::List { inner, encoding } => return render_list(bytes, inner, encoding),
        };
        Ok(text.into_bytes())
    }
}

fn java_uuid(input: &str) -> Result<String> {
    let invalid = || Error::Config("UUIDDeserializer: invalid UUID".into());
    if input.len() > 36 {
        return Err(invalid());
    }
    let parts: Vec<_> = input.split('-').collect();
    if parts.len() != 5 {
        return Err(invalid());
    }
    let masks = [0xffff_ffff_u64, 0xffff, 0xffff, 0xffff, 0xffff_ffff_ffff];
    let mut values = [0_u64; 5];
    for ((value, part), mask) in values.iter_mut().zip(parts).zip(masks) {
        let parsed = i64::from_str_radix(part, 16).map_err(|_| invalid())?;
        *value = u64::try_from(parsed).map_err(|_| invalid())? & mask;
    }
    Ok(format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        values[0], values[1], values[2], values[3], values[4]
    ))
}

fn render_list(mut bytes: &[u8], inner: &str, encoding: TextEncoding) -> Result<Vec<u8>> {
    fn take<'a>(bytes: &mut &'a [u8], length: usize) -> Result<&'a [u8]> {
        let (head, tail) = bytes
            .split_at_checked(length)
            .ok_or_else(|| Error::Config("ListDeserializer: truncated entry".into()))?;
        *bytes = tail;
        Ok(head)
    }
    fn integer(bytes: &mut &[u8]) -> Result<i32> {
        Ok(i32::from_be_bytes(fixed(take(bytes, 4)?)?))
    }
    let size_limit = bytes.len();
    let strategy = take(&mut bytes, 1)?[0];
    if strategy > 1 {
        return Err(Error::Config("ListDeserializer: invalid strategy".into()));
    }
    let mut decoder = NativeDeserializer::parse(
        Some(&format!("org.apache.kafka.common.serialization.{inner}")),
        "list element",
    )?;
    decoder = match decoder {
        NativeDeserializer::Utf8String => NativeDeserializer::Text(encoding),
        NativeDeserializer::Uuid(_) => NativeDeserializer::Uuid(encoding),
        other => other,
    };
    let width = match decoder {
        NativeDeserializer::Short => Some(2),
        NativeDeserializer::Integer | NativeDeserializer::Float => Some(4),
        NativeDeserializer::Long | NativeDeserializer::Double => Some(8),
        NativeDeserializer::Uuid(_) => Some(36),
        _ => None,
    };
    let mut nulls = std::collections::HashSet::new();
    if strategy == 0 {
        if width.is_none() {
            return Err(Error::Config(
                "ListDeserializer: variable-size inner type with constant strategy".into(),
            ));
        }
        let count = usize::try_from(integer(&mut bytes)?)
            .map_err(|_| Error::Config("ListDeserializer: negative null count".into()))?;
        if count > size_limit / 4 {
            return Err(Error::Config(
                "ListDeserializer: oversized null count".into(),
            ));
        }
        for _ in 0..count {
            nulls.insert(integer(&mut bytes)?);
        }
    }
    let count = usize::try_from(integer(&mut bytes)?)
        .map_err(|_| Error::Config("ListDeserializer: negative element count".into()))?;
    if count > size_limit {
        return Err(Error::Config(
            "ListDeserializer: oversized element count".into(),
        ));
    }
    let mut output = Vec::from(b"[".as_slice());
    for index in 0..count {
        if index != 0 {
            output.extend_from_slice(b", ");
        }
        let length = if strategy == 0 {
            width.unwrap_or(0)
        } else {
            integer(&mut bytes)?
        };
        if length == -1
            || nulls.contains(
                &i32::try_from(index)
                    .map_err(|_| Error::Config("ListDeserializer: index overflow".into()))?,
            )
        {
            output.extend_from_slice(b"null");
        } else {
            let length = usize::try_from(length)
                .map_err(|_| Error::Config("ListDeserializer: negative entry size".into()))?;
            output.extend_from_slice(&decoder.render(Some(take(&mut bytes, length)?), b"null")?);
        }
    }
    output.push(b']');
    Ok(output)
}

fn fixed<const N: usize>(bytes: &[u8]) -> Result<[u8; N]> {
    bytes.try_into().map_err(|_| {
        Error::Config(format!(
            "Deserializer requires exactly {N} bytes, received {}",
            bytes.len()
        ))
    })
}

fn java_float(value: f64, shortest: String) -> String {
    if value.is_nan() {
        return "NaN".into();
    }
    if value == f64::INFINITY {
        return "Infinity".into();
    }
    if value == f64::NEG_INFINITY {
        return "-Infinity".into();
    }
    // Java requires at least two significant digits in scientific notation.
    // Re-round from the binary value instead of appending a zero to Rust's
    // single-digit shortest output (e.g. MIN_VALUE is 4.9E-324, not 5.0E-324).
    let mantissa = shortest
        .split_once('e')
        .map_or(shortest.as_str(), |pair| pair.0);
    let significant: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let shortest = if value != 0.0 && significant.trim_matches('0').len() == 1 {
        format!("{value:.1e}")
    } else {
        shortest
    };
    let (mantissa, exponent) = shortest.split_once('e').unwrap_or((&shortest, "0"));
    let exponent = exponent.parse::<i32>().unwrap_or(0);
    let sign = if mantissa.starts_with('-') { "-" } else { "" };
    let unsigned = mantissa.trim_start_matches('-');
    let dot = unsigned.find('.').unwrap_or(unsigned.len());
    let digits: String = unsigned.chars().filter(|&ch| ch != '.').collect();
    let nonzero = digits.find(|ch| ch != '0').unwrap_or(0);
    let scientific =
        exponent + i32::try_from(dot).unwrap_or(0) - i32::try_from(nonzero).unwrap_or(0) - 1;
    if value != 0.0 && !(-3..7).contains(&scientific) {
        let digits = digits[nonzero..].trim_end_matches('0');
        let (first, tail) = digits.split_at(1);
        format!(
            "{sign}{first}.{}E{scientific}",
            if tail.is_empty() { "0" } else { tail }
        )
    } else if shortest.contains('e') {
        // Scientific conversion above is only a source of rounded digits.
        // Java uses plain notation for exponents -3 through 6.
        let point = i32::try_from(dot).unwrap_or(0) + exponent;
        if point <= 0 {
            format!(
                "{sign}0.{}{}",
                "0".repeat(usize::try_from(-point).unwrap_or(0)),
                digits.trim_end_matches('0')
            )
        } else if usize::try_from(point).unwrap_or(0) >= digits.len() {
            format!(
                "{sign}{}{}.0",
                digits,
                "0".repeat(usize::try_from(point).unwrap_or(0) - digits.len())
            )
        } else {
            let (left, right) = digits.split_at(usize::try_from(point).unwrap_or(0));
            format!("{sign}{left}.{right}")
        }
    } else {
        shortest
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scalar_widths_and_errors() {
        for (kind, bytes, expected) in [
            (NativeDeserializer::Short, vec![0xff, 0xfe], "-2"),
            (
                NativeDeserializer::Integer,
                i32::MIN.to_be_bytes().to_vec(),
                "-2147483648",
            ),
            (
                NativeDeserializer::Long,
                i64::MAX.to_be_bytes().to_vec(),
                "9223372036854775807",
            ),
            (NativeDeserializer::Boolean, vec![1], "true"),
        ] {
            assert_eq!(
                kind.render(Some(&bytes), b"null").unwrap(),
                expected.as_bytes()
            );
            assert!(kind.render(Some(&[]), b"null").is_err());
        }
    }

    #[test]
    fn java_float_notation_and_special_values() {
        for (value, expected) in [
            (1.0_f64, "1.0"),
            (1e7, "1.0E7"),
            (1e-4, "1.0E-4"),
            (-0.0, "-0.0"),
            (f64::INFINITY, "Infinity"),
            (f64::NAN, "NaN"),
        ] {
            assert_eq!(
                NativeDeserializer::Double
                    .render(Some(&value.to_be_bytes()), b"null")
                    .unwrap(),
                expected.as_bytes()
            );
        }
    }

    #[test]
    fn java_charset_is_not_whatwg_latin1() {
        assert_eq!(TextEncoding::Latin1.decode(&[0x80]), "\u{80}");
        assert_eq!(TextEncoding::Ascii.decode(&[0xff]), "\u{fffd}");
        assert_eq!(TextEncoding::Utf16.decode(&[0xff, 0xfe, 0x2d, 0x4e]), "中");
        assert_eq!(TextEncoding::Utf8.decode(&[0xed, 0xa0, 0x80]), "\u{fffd}");
        assert_eq!(
            TextEncoding::Utf16Be.decode(&[0xd8, 0, 0, 0x41]),
            "\u{fffd}"
        );
        assert_eq!(
            TextEncoding::ShiftJis.decode(&[0xed, 0xa0, 0x80]),
            "\u{fffd}\u{fffd}\u{fffd}"
        );
        assert_eq!(TextEncoding::Gbk.decode(&[0x80]), "\u{fffd}");
        assert_eq!(
            TextEncoding::parse("windows-1252").unwrap().decode(&[0x81]),
            "\u{fffd}"
        );
    }

    #[test]
    fn bytes_and_buffer_display() {
        assert_eq!(
            NativeDeserializer::Bytes
                .render(Some(b"a\\\0"), b"null")
                .unwrap(),
            b"a\\x5C\\x00"
        );
        assert_eq!(
            NativeDeserializer::ByteBuffer
                .render(Some(b"abc"), b"null")
                .unwrap(),
            b"java.nio.HeapByteBuffer[pos=0 lim=3 cap=3]"
        );
    }

    #[test]
    fn list_constant_and_variable_entries_are_bounded() {
        let fixed = [
            vec![0],
            1_i32.to_be_bytes().to_vec(),
            1_i32.to_be_bytes().to_vec(),
            3_i32.to_be_bytes().to_vec(),
            7_i32.to_be_bytes().to_vec(),
            9_i32.to_be_bytes().to_vec(),
        ]
        .concat();
        assert_eq!(
            render_list(&fixed, "IntegerDeserializer", TextEncoding::Utf8).unwrap(),
            b"[7, null, 9]"
        );
        let variable = [
            vec![1],
            3_i32.to_be_bytes().to_vec(),
            1_i32.to_be_bytes().to_vec(),
            b"a".to_vec(),
            (-1_i32).to_be_bytes().to_vec(),
            1_i32.to_be_bytes().to_vec(),
            b"b".to_vec(),
        ]
        .concat();
        assert_eq!(
            render_list(&variable, "StringDeserializer", TextEncoding::Utf8).unwrap(),
            b"[a, null, b]"
        );
        for size in 0..variable.len() {
            assert!(
                render_list(&variable[..size], "StringDeserializer", TextEncoding::Utf8).is_err()
            );
        }
    }

    #[test]
    #[ignore = "requires Java and KAFKA_OPERATIONS_TEST_HOME with official Kafka jars"]
    fn official_console_deserializer_oracle() {
        use base64::{Engine, engine::general_purpose::STANDARD};
        use std::fmt::Write as _;
        use std::{
            io::Write,
            process::{Command, Stdio},
        };

        let home = std::env::var("KAFKA_OPERATIONS_TEST_HOME").expect("official Kafka home");
        let directory = tempfile::tempdir().unwrap();
        let jars = format!("{home}/libs/*");
        let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/ConsoleDeserializerOracle.java");
        assert!(
            Command::new("javac")
                .args(["-cp", &jars, "-d"])
                .arg(directory.path())
                .arg(source)
                .status()
                .unwrap()
                .success()
        );
        let mut cases: Vec<(&str, &str, Vec<u8>)> = Vec::new();
        for class in [
            "ShortDeserializer",
            "IntegerDeserializer",
            "LongDeserializer",
            "FloatDeserializer",
            "DoubleDeserializer",
            "BooleanDeserializer",
            "StringDeserializer",
            "BytesDeserializer",
            "ByteArrayDeserializer",
            "ByteBufferDeserializer",
            "VoidDeserializer",
            "UUIDDeserializer",
        ] {
            for width in 0..10 {
                cases.push((
                    class,
                    "UTF-8",
                    (0..width)
                        .map(|index| u8::try_from(index * 31).unwrap())
                        .collect(),
                ));
            }
        }
        for value in [
            0.0_f64,
            -0.0,
            1.0,
            -1.25,
            1e7,
            1e-3,
            1e-4,
            f64::MAX,
            f64::MIN_POSITIVE,
            f64::from_bits(1),
            f64::from_bits(2),
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
        ] {
            cases.push(("DoubleDeserializer", "UTF-8", value.to_be_bytes().to_vec()));
        }
        for value in [
            0.0_f32,
            -0.0,
            1.0,
            -1.25,
            1e7,
            1e-3,
            1e-4,
            f32::MAX,
            f32::MIN_POSITIVE,
            f32::from_bits(1),
            f32::from_bits(2),
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NAN,
        ] {
            cases.push(("FloatDeserializer", "UTF-8", value.to_be_bytes().to_vec()));
        }
        for encoding in [
            "UTF-8",
            "ISO-8859-1",
            "US-ASCII",
            "UTF-16",
            "UTF-16BE",
            "UTF-16LE",
            "windows-1252",
            "Shift_JIS",
            "GBK",
        ] {
            for bytes in [
                vec![],
                vec![0x80, 0xff],
                vec![0xed, 0xa0],
                vec![0xed, 0xa0, 0x80],
                vec![0xff, 0xfe, 0x2d, 0x4e],
                vec![0x4e, 0x2d],
                b"ASCII".to_vec(),
                vec![0xd8, 0, 0, 0x41],
                vec![0xdc, 0, 0, 0x41],
                vec![0xd8, 0, 0xdc, 0],
                vec![0x81, 0x8d, 0x8f, 0x90, 0x9d],
            ] {
                cases.push(("StringDeserializer", encoding, bytes));
            }
        }
        cases.push((
            "UUIDDeserializer",
            "UTF-8",
            b"01234567-89ab-cdef-0123-456789abcdef".to_vec(),
        ));
        let mut bits = 0x1234_5678_9abc_def0_u64;
        for value in [
            "1-1-1-1-1",
            "+1-1-1-1-1",
            "100000000-1-1-1-1",
            "INVALID",
            "01234567-89AB-CDEF-0123-456789ABCDEF",
        ] {
            cases.push(("UUIDDeserializer", "UTF-8", value.as_bytes().to_vec()));
        }
        for value in [vec![0], vec![1], vec![2], vec![255]] {
            cases.push(("BooleanDeserializer", "UTF-8", value));
        }
        cases.push((
            "ListDeserializer",
            "UTF-8",
            [
                vec![0],
                1_i32.to_be_bytes().to_vec(),
                1_i32.to_be_bytes().to_vec(),
                3_i32.to_be_bytes().to_vec(),
                7_i32.to_be_bytes().to_vec(),
                9_i32.to_be_bytes().to_vec(),
            ]
            .concat(),
        ));
        cases.push((
            "ListDeserializer",
            "UTF-8",
            [
                vec![1],
                3_i32.to_be_bytes().to_vec(),
                1_i32.to_be_bytes().to_vec(),
                b"a".to_vec(),
                (-1_i32).to_be_bytes().to_vec(),
                1_i32.to_be_bytes().to_vec(),
                b"b".to_vec(),
            ]
            .concat(),
        ));
        for _ in 0..128 {
            bits = bits.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            cases.push(("DoubleDeserializer", "UTF-8", bits.to_be_bytes().to_vec()));
            cases.push((
                "FloatDeserializer",
                "UTF-8",
                bits.to_be_bytes()[..4].to_vec(),
            ));
        }
        let mut child = Command::new("java")
            .args([
                "-cp",
                &format!("{}:{jars}", directory.path().display()),
                "ConsoleDeserializerOracle",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut requests = String::new();
        for (class, encoding, bytes) in &cases {
            let inner = if bytes.first() == Some(&0) {
                "Integer"
            } else {
                "String"
            };
            writeln!(
                &mut requests,
                "{class}\t{encoding}\t{}\tvalue\t{inner}",
                STANDARD.encode(bytes)
            )
            .unwrap();
        }
        let writer = std::thread::spawn(move || input.write_all(requests.as_bytes()).unwrap());
        let output = child.wait_with_output().unwrap();
        writer.join().unwrap();
        assert!(output.status.success());
        let output = String::from_utf8(output.stdout).unwrap();
        let lines: Vec<_> = output.lines().collect();
        assert_eq!(lines.len(), cases.len());
        let mut differences = Vec::new();
        for ((class, encoding, bytes), expected) in cases.iter().zip(lines) {
            let mut properties =
                BTreeMap::from([("value.deserializer.encoding".into(), (*encoding).into())]);
            if *class == "ListDeserializer" {
                let inner = if bytes.first() == Some(&0) {
                    "Integer"
                } else {
                    "String"
                };
                properties.insert(
                    "value.deserializer.default.list.value.serde.type".into(),
                    "java.util.ArrayList".into(),
                );
                properties.insert(
                    "value.deserializer.default.list.value.serde.inner".into(),
                    format!("org.apache.kafka.common.serialization.Serdes${inner}Serde"),
                );
            }
            let actual = NativeDeserializer::parse(
                Some(&format!("org.apache.kafka.common.serialization.{class}")),
                "value",
            )
            .and_then(|decoder| decoder.configured("value", &properties))
            .and_then(|decoder| decoder.render(Some(bytes), b"null"))
            .map_or_else(|_| "ERROR".into(), |bytes| STANDARD.encode(bytes));
            if actual != expected {
                differences.push(format!(
                    "{class}/{encoding}/{}: native={actual} java={expected}",
                    STANDARD.encode(bytes)
                ));
            }
        }
        assert!(differences.is_empty(), "{}", differences.join("\n"));
        eprintln!(
            "official console deserializer oracle: {} cases passed",
            cases.len()
        );
    }
}

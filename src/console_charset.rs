//! Frozen public JDK Charset facts and pure Rust decoders.
use std::sync::OnceLock;

use serde::Deserialize;

#[path = "console_charset_multibyte.rs"]
mod multibyte;

#[path = "console_charset_iscii.rs"]
mod iscii;

#[path = "console_charset_autodetect.rs"]
mod autodetect;

#[cfg(test)]
#[path = "console_charset_tests.rs"]
mod tests;

#[derive(Deserialize)]
struct Catalog {
    charsets: Vec<Charset>,
}

#[derive(Deserialize)]
struct Charset {
    name: String,
    aliases: Vec<String>,
    kind: String,
    single_byte: String,
    #[serde(skip)]
    mapping: Vec<char>,
}

fn catalog() -> &'static [Charset] {
    static CATALOG: OnceLock<Vec<Charset>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let mut catalog: Catalog = serde_json::from_str(include_str!("jdk_charsets.json"))
            .expect("checked-in JDK Charset catalog is valid JSON");
        for charset in &mut catalog.charsets {
            charset.mapping = charset
                .single_byte
                .as_bytes()
                .chunks_exact(4)
                .map(|hex| {
                    let hex = std::str::from_utf8(hex).expect("generated hexadecimal mapping");
                    let codepoint =
                        u32::from_str_radix(hex, 16).expect("generated hexadecimal mapping");
                    char::from_u32(codepoint).expect("single-byte Charset mapping is scalar")
                })
                .collect();
        }
        catalog.charsets
    })
}

pub(super) fn lookup(name: &str) -> Option<usize> {
    catalog().iter().position(|charset| {
        (matches!(
            charset.kind.as_str(),
            "single_byte" | "utf32" | "cesu8" | "unicode" | "iscii" | "autodetect"
        ) || multibyte::supports(&charset.name))
            && (charset.name.eq_ignore_ascii_case(name)
                || charset
                    .aliases
                    .iter()
                    .any(|alias| alias.eq_ignore_ascii_case(name)))
    })
}

pub(super) fn canonical(name: &str) -> Option<&'static str> {
    catalog()
        .iter()
        .find(|charset| {
            charset.name.eq_ignore_ascii_case(name)
                || charset
                    .aliases
                    .iter()
                    .any(|alias| alias.eq_ignore_ascii_case(name))
        })
        .map(|charset| charset.name.as_str())
}

pub(super) fn decode(index: usize, bytes: &[u8]) -> String {
    let charset = &catalog()[index];
    match charset.kind.as_str() {
        "single_byte" => bytes
            .iter()
            .map(|&byte| charset.mapping[usize::from(byte)])
            .collect(),
        "utf32" => decode_utf32(&charset.name, bytes),
        "cesu8" => decode_cesu8(bytes),
        "multibyte" | "stateful" => multibyte::decode(&charset.name, bytes),
        "iscii" => iscii::decode(bytes),
        "autodetect" => autodetect::decode(bytes),
        "unicode" => match charset.name.as_str() {
            "UTF-8" => super::java_utf8(bytes),
            "UTF-16" => super::TextEncoding::Utf16.decode(bytes),
            "UTF-16BE" => super::TextEncoding::Utf16Be.decode(bytes),
            "UTF-16LE" => super::TextEncoding::Utf16Le.decode(bytes),
            "x-UTF-16LE-BOM" => match bytes {
                [0xfe, 0xff, rest @ ..] => super::TextEncoding::Utf16Be.decode(rest),
                [0xff, 0xfe, rest @ ..] => super::TextEncoding::Utf16Le.decode(rest),
                _ => super::TextEncoding::Utf16Le.decode(bytes),
            },
            _ => unreachable!("frozen Unicode catalog"),
        },
        _ => unreachable!("lookup returns only native decoder indices"),
    }
}

fn decode_utf32(name: &str, mut bytes: &[u8]) -> String {
    let little =
        name.contains("LE") || (name == "UTF-32" && bytes.starts_with(&[0xff, 0xfe, 0, 0]));
    let bom = if little {
        [0xff, 0xfe, 0, 0]
    } else {
        [0, 0, 0xfe, 0xff]
    };
    if bytes.starts_with(&bom) {
        bytes = &bytes[4..];
    }
    let mut units = Vec::new();
    for group in bytes.chunks(4) {
        let codepoint = <[u8; 4]>::try_from(group).map_or(0xfffd, |group| {
            if little {
                u32::from_le_bytes(group)
            } else {
                u32::from_be_bytes(group)
            }
        });
        if codepoint > 0x0010_ffff {
            units.push(0xfffd);
        } else if codepoint <= 0xffff {
            units.push(u16::try_from(codepoint).expect("BMP unit"));
        } else {
            units
                .push(0xd800 + u16::try_from((codepoint - 0x10000) >> 10).expect("high surrogate"));
            units.push(
                0xdc00 + u16::try_from((codepoint - 0x10000) & 0x3ff).expect("low surrogate"),
            );
        }
    }
    java_regex::java_utf8_from_utf16(&units)
}

fn decode_cesu8(mut bytes: &[u8]) -> String {
    let mut units = Vec::new();
    while let Some((&first, rest)) = bytes.split_first() {
        let width = match first {
            0..=0x7f => 1,
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            _ => 0,
        };
        if width == 1 {
            units.push(u16::from(first));
            bytes = rest;
            continue;
        }
        let continuation = |byte: u8| (0x80..=0xbf).contains(&byte);
        if width == 0
            || !rest
                .first()
                .is_some_and(|&byte| continuation(byte) && (first != 0xe0 || byte >= 0xa0))
        {
            units.push(0xfffd);
            bytes = rest;
            continue;
        }
        if width == 3 && !rest.get(1).is_some_and(|&byte| continuation(byte)) {
            units.push(0xfffd);
            bytes = &bytes[2..];
            continue;
        }
        let value = if width == 2 {
            (u16::from(first & 0x1f) << 6) | u16::from(rest[0] & 0x3f)
        } else {
            (u16::from(first & 0x0f) << 12)
                | (u16::from(rest[0] & 0x3f) << 6)
                | u16::from(rest[1] & 0x3f)
        };
        units.push(value);
        bytes = &bytes[width..];
    }
    java_regex::java_utf8_from_utf16(&units)
}

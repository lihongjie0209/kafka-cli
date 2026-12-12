//! Frozen public JDK Charset facts and validated native decoders.
#[path = "console_charset_autodetect.rs"]
mod autodetect;
#[path = "console_charset_catalog.rs"]
mod data_catalog;
#[path = "console_charset_facts.rs"]
mod facts;
#[path = "console_charset_iscii.rs"]
mod iscii;
#[path = "console_charset_multibyte.rs"]
mod multibyte;
pub use data_catalog::Handle;
pub(super) use data_catalog::lookup;
#[cfg(test)]
use data_catalog::{canonical, catalog};
#[cfg(test)]
#[path = "console_charset_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "console_charset_validation_tests.rs"]
mod validation_tests;

#[derive(Clone, Copy)]
enum Utf32Order {
    AutoBig,
    Big,
    Little,
}
#[derive(Clone, Copy)]
enum Utf16Order {
    AutoBig,
    Big,
    Little,
    AutoLittle,
}
enum Decoder {
    SingleByte(&'static [char]),
    Utf8,
    Utf16(Utf16Order),
    Utf32(Utf32Order),
    Cesu8,
    Tokens(&'static multibyte::Table),
    Iscii(&'static iscii::Machine),
    Autodetect(&'static autodetect::Tables),
}

pub(super) fn decode(handle: Handle, bytes: &[u8]) -> String {
    match handle.decoder() {
        Decoder::SingleByte(mapping) => bytes
            .iter()
            .map(|&byte| mapping[usize::from(byte)])
            .collect(),
        Decoder::Utf8 => super::java_utf8(bytes),
        Decoder::Utf16(order) => match order {
            Utf16Order::AutoBig => super::TextEncoding::Utf16.decode(bytes),
            Utf16Order::Big => super::TextEncoding::Utf16Be.decode(bytes),
            Utf16Order::Little => super::TextEncoding::Utf16Le.decode(bytes),
            Utf16Order::AutoLittle => match bytes {
                [0xfe, 0xff, rest @ ..] => super::TextEncoding::Utf16Be.decode(rest),
                [0xff, 0xfe, rest @ ..] => super::TextEncoding::Utf16Le.decode(rest),
                _ => super::TextEncoding::Utf16Le.decode(bytes),
            },
        },
        Decoder::Utf32(order) => decode_utf32(*order, bytes),
        Decoder::Cesu8 => decode_cesu8(bytes),
        Decoder::Tokens(table) => multibyte::decode(table, bytes),
        Decoder::Iscii(machine) => iscii::decode(machine, bytes),
        Decoder::Autodetect(tables) => autodetect::decode(tables, bytes),
    }
}

fn decode_utf32(order: Utf32Order, mut bytes: &[u8]) -> String {
    let little = matches!(order, Utf32Order::Little)
        || (matches!(order, Utf32Order::AutoBig) && bytes.starts_with(&[0xff, 0xfe, 0, 0]));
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

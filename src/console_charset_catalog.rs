//! Checked catalog loading and handles that cannot bypass decoder validation.
use std::{collections::BTreeMap, fmt, sync::OnceLock};

use super::{Decoder, Utf16Order, Utf32Order, autodetect, facts::FactResult, iscii, multibyte};
use crate::error::{Error, Result};
use serde::Deserialize;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Kind {
    SingleByte,
    Utf32,
    Cesu8,
    Unicode,
    Multibyte,
    Stateful,
    Iscii,
    Autodetect,
}

#[cfg(test)]
impl Kind {
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::SingleByte => "single_byte",
            Self::Utf32 => "utf32",
            Self::Cesu8 => "cesu8",
            Self::Unicode => "unicode",
            Self::Multibyte => "multibyte",
            Self::Stateful => "stateful",
            Self::Iscii => "iscii",
            Self::Autodetect => "autodetect",
        }
    }
}

#[derive(Deserialize)]
struct RawCatalog {
    charsets: Vec<RawCharset>,
}
#[derive(Deserialize)]
struct RawCharset {
    name: String,
    aliases: Vec<String>,
    kind: Kind,
    single_byte: String,
}

pub(super) struct Charset {
    pub(super) name: String,
    #[cfg(test)]
    pub(super) aliases: Vec<String>,
    #[cfg(test)]
    pub(super) kind: Kind,
    specification: Specification,
    mapping: Vec<char>,
    decoder: OnceLock<FactResult<Decoder>>,
}

#[derive(Clone, Copy)]
enum Specification {
    SingleByte,
    Utf8,
    Utf16(Utf16Order),
    Utf32(Utf32Order),
    Cesu8,
    Tokens,
    Iscii,
    Autodetect,
}

fn specification(kind: Kind, name: &str) -> FactResult<Specification> {
    Ok(match kind {
        Kind::SingleByte => Specification::SingleByte,
        Kind::Cesu8 if name == "CESU-8" => Specification::Cesu8,
        Kind::Multibyte | Kind::Stateful if multibyte::supports(name) => Specification::Tokens,
        Kind::Iscii if name == "x-ISCII91" => Specification::Iscii,
        Kind::Autodetect if name == "x-JISAutoDetect" => Specification::Autodetect,
        Kind::Unicode => match name {
            "UTF-8" => Specification::Utf8,
            "UTF-16" => Specification::Utf16(Utf16Order::AutoBig),
            "UTF-16BE" => Specification::Utf16(Utf16Order::Big),
            "UTF-16LE" => Specification::Utf16(Utf16Order::Little),
            "x-UTF-16LE-BOM" => Specification::Utf16(Utf16Order::AutoLittle),
            _ => return Err("unknown embedded Unicode decoder".into()),
        },
        Kind::Utf32 => Specification::Utf32(match name {
            "UTF-32" => Utf32Order::AutoBig,
            "UTF-32BE" | "X-UTF-32BE-BOM" => Utf32Order::Big,
            "UTF-32LE" | "X-UTF-32LE-BOM" => Utf32Order::Little,
            _ => return Err("unknown embedded UTF32 decoder".into()),
        }),
        _ => return Err("unknown embedded charset decoder".into()),
    })
}

pub(super) struct Catalog {
    charsets: Vec<Charset>,
    names: BTreeMap<String, usize>,
}

#[derive(Clone, Copy)]
pub struct Handle {
    index: usize,
    decoder: &'static Decoder,
}
impl fmt::Debug for Handle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("JdkCharset").field(&self.index).finish()
    }
}
impl PartialEq for Handle {
    fn eq(&self, other: &Self) -> bool {
        self.index == other.index
    }
}
impl Eq for Handle {}
impl Handle {
    pub(super) const fn decoder(self) -> &'static Decoder {
        self.decoder
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b':' | b'.' | b'+')
        })
}

fn mapping(raw: &RawCharset) -> FactResult<Vec<char>> {
    if raw.kind != Kind::SingleByte {
        return if raw.single_byte.is_empty() {
            Ok(Vec::new())
        } else {
            Err("unexpected variable-width charset mapping".into())
        };
    }
    if raw.single_byte.len() != 1024 || !raw.single_byte.is_ascii() {
        return Err("single-byte mapping must contain 256 hexadecimal units".into());
    }
    raw.single_byte
        .as_bytes()
        .chunks_exact(4)
        .map(|unit| {
            let text = std::str::from_utf8(unit)
                .map_err(|error| format!("invalid charset mapping text: {error}"))?;
            let scalar = u32::from_str_radix(text, 16)
                .map_err(|error| format!("invalid charset mapping hexadecimal: {error}"))?;
            char::from_u32(scalar)
                .ok_or_else(|| "non-scalar single-byte charset mapping".to_owned())
        })
        .collect()
}

pub(super) fn parse_catalog(text: &str) -> FactResult<Catalog> {
    if text.len() > 1024 * 1024 {
        return Err("embedded charset catalog exceeds 1 MiB".into());
    }
    let raw: RawCatalog = serde_json::from_str(text)
        .map_err(|error| format!("invalid embedded charset JSON: {error}"))?;
    if raw.charsets.is_empty() || raw.charsets.len() > 1024 {
        return Err("embedded charset catalog count out of bounds".into());
    }
    let mut charsets = Vec::new();
    let mut names = BTreeMap::new();
    for raw in raw.charsets {
        if raw.aliases.len() > 1024 {
            return Err("embedded charset alias count out of bounds".into());
        }
        for name in std::iter::once(&raw.name).chain(&raw.aliases) {
            if !valid_name(name) {
                return Err("invalid embedded Java charset name".into());
            }
            if names
                .insert(name.to_ascii_lowercase(), charsets.len())
                .is_some_and(|previous| previous != charsets.len())
            {
                return Err("duplicate embedded Java charset alias".into());
            }
        }
        if names.len() > 4096 {
            return Err("embedded charset alias total out of bounds".into());
        }
        let mapping = mapping(&raw)?;
        let specification = specification(raw.kind, &raw.name)?;
        charsets.push(Charset {
            name: raw.name,
            #[cfg(test)]
            aliases: raw.aliases,
            #[cfg(test)]
            kind: raw.kind,
            specification,
            mapping,
            decoder: OnceLock::new(),
        });
    }
    Ok(Catalog { charsets, names })
}

fn catalog_data() -> FactResult<&'static Catalog> {
    static CATALOG: OnceLock<FactResult<Catalog>> = OnceLock::new();
    CATALOG
        .get_or_init(|| parse_catalog(include_str!("jdk_charsets.json")))
        .as_ref()
        .map_err(Clone::clone)
}

#[cfg(test)]
pub(super) fn catalog() -> FactResult<&'static [Charset]> {
    Ok(&catalog_data()?.charsets)
}
#[cfg(test)]
pub(super) fn canonical(name: &str) -> FactResult<&'static str> {
    let catalog = catalog_data()?;
    catalog
        .names
        .get(&name.to_ascii_lowercase())
        .map(|&index| catalog.charsets[index].name.as_str())
        .ok_or_else(|| "unknown Java charset name".into())
}

fn build_decoder(charset: &'static Charset) -> FactResult<Decoder> {
    Ok(match charset.specification {
        Specification::SingleByte => Decoder::SingleByte(&charset.mapping),
        Specification::Cesu8 => Decoder::Cesu8,
        Specification::Tokens => Decoder::Tokens(multibyte::get(&charset.name)?),
        Specification::Iscii => Decoder::Iscii(iscii::get()?),
        Specification::Autodetect => Decoder::Autodetect(autodetect::get()?),
        Specification::Utf8 => Decoder::Utf8,
        Specification::Utf16(order) => Decoder::Utf16(order),
        Specification::Utf32(order) => Decoder::Utf32(order),
    })
}

pub fn lookup(name: &str) -> Result<Handle> {
    let catalog = catalog_data().map_err(Error::Config)?;
    let index = *catalog
        .names
        .get(&name.to_ascii_lowercase())
        .ok_or_else(|| Error::Config(format!("unknown deserializer character encoding: {name}")))?;
    let charset = &catalog.charsets[index];
    let decoder = charset
        .decoder
        .get_or_init(|| build_decoder(charset))
        .as_ref()
        .map_err(|error| {
            Error::Config(format!(
                "invalid embedded charset {}: {error}",
                charset.name
            ))
        })?;
    Ok(Handle { index, decoder })
}

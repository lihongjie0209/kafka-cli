//! Native selection among the JDK's built-in Japanese decoders.
use super::{
    facts::FactResult,
    multibyte::{self, Table},
};
use std::sync::OnceLock;

#[derive(Clone, Copy)]
enum Japanese {
    Iso2022,
    Euc,
    ShiftJis,
}
pub(super) struct Tables {
    iso: &'static Table,
    euc: &'static Table,
    sjis: &'static Table,
}
impl Tables {
    const fn table(&self, encoding: Japanese) -> &Table {
        match encoding {
            Japanese::Iso2022 => self.iso,
            Japanese::Euc => self.euc,
            Japanese::ShiftJis => self.sjis,
        }
    }
}

pub(super) fn get() -> FactResult<&'static Tables> {
    static TABLES: OnceLock<FactResult<Tables>> = OnceLock::new();
    TABLES
        .get_or_init(|| {
            Ok(Tables {
                iso: multibyte::get("ISO-2022-JP")?,
                euc: multibyte::get("EUC-JP")?,
                sjis: multibyte::get(if cfg!(target_os = "windows") {
                    "windows-31j"
                } else {
                    "Shift_JIS"
                })?,
            })
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// Exercise the Windows candidate with the unchanged selector on any test host.
#[cfg(test)]
pub(super) fn windows_tables_for_test() -> FactResult<Tables> {
    Ok(Tables {
        iso: multibyte::get("ISO-2022-JP")?,
        euc: multibyte::get("EUC-JP")?,
        sjis: multibyte::get("windows-31j")?,
    })
}

fn looks_japanese(units: &[u16]) -> bool {
    let mut hiragana = 0;
    let mut kana = 0;
    for &unit in units {
        hiragana += usize::from((0x3040..=0x309f).contains(&unit));
        kana += usize::from((0xff65..=0xff9f).contains(&unit));
    }
    hiragana > 1 || kana > 1
}

fn select(tables: &Tables, bytes: &[u8]) -> Option<Japanese> {
    if !multibyte::probe(tables.table(Japanese::Iso2022), bytes).failed {
        return Some(Japanese::Iso2022);
    }
    let euc = multibyte::probe(tables.table(Japanese::Euc), bytes);
    if euc.failed {
        return Some(Japanese::ShiftJis);
    }
    let sjis = multibyte::probe(tables.table(Japanese::ShiftJis), bytes);
    if sjis.failed || euc.consumed > sjis.consumed {
        return Some(Japanese::Euc);
    }
    if euc.consumed < sjis.consumed {
        return Some(Japanese::ShiftJis);
    }
    if euc.consumed == 0 {
        return None;
    }
    Some(if looks_japanese(&euc.units) {
        Japanese::Euc
    } else {
        Japanese::ShiftJis
    })
}

pub(super) fn decode(tables: &Tables, bytes: &[u8]) -> String {
    let plain = bytes
        .iter()
        .position(|&byte| byte >= 128 || byte == 27)
        .unwrap_or(bytes.len());
    let mut result = bytes[..plain]
        .iter()
        .map(|&byte| char::from(byte))
        .collect::<String>();
    if plain != bytes.len() {
        let bytes = &bytes[plain..];
        if let Some(encoding) = select(tables, bytes) {
            result.push_str(&multibyte::decode(tables.table(encoding), bytes));
        } else {
            result.push('\u{fffd}');
        }
    }
    result
}

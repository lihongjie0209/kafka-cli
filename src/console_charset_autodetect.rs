//! Native selection among the JDK's built-in Japanese decoders.
use super::multibyte::{self, Japanese};

fn looks_japanese(units: &[u16]) -> bool {
    let mut hiragana = 0;
    let mut kana = 0;
    for &unit in units {
        hiragana += usize::from((0x3040..=0x309f).contains(&unit));
        kana += usize::from((0xff65..=0xff9f).contains(&unit));
    }
    hiragana > 1 || kana > 1
}

fn select(bytes: &[u8]) -> Option<Japanese> {
    if !multibyte::japanese_probe(Japanese::Iso2022, bytes).failed {
        return Some(Japanese::Iso2022);
    }
    let euc = multibyte::japanese_probe(Japanese::Euc, bytes);
    if euc.failed {
        return Some(Japanese::ShiftJis);
    }
    let sjis = multibyte::japanese_probe(Japanese::ShiftJis, bytes);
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

pub(super) fn decode(bytes: &[u8]) -> String {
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
        if let Some(encoding) = select(bytes) {
            result.push_str(&multibyte::decode(encoding.name(), bytes));
        } else {
            result.push('\u{fffd}');
        }
    }
    result
}

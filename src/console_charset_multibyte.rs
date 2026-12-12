//! Pure Rust execution of frozen public `CharsetDecoder` token facts.
use std::{io::Read as _, sync::OnceLock};

use base64::{Engine as _, engine::general_purpose::STANDARD};

#[path = "console_charset_tables.rs"]
mod assets;

pub(super) struct FrozenTable {
    pub(super) name: &'static str,
    pub(super) encoded: &'static str,
    pub(super) decoded: OnceLock<Table>,
}

pub(super) struct Table {
    root: usize,
    nodes: Vec<u32>,
    pool: Vec<Vec<u16>>,
    ranges: Vec<[u32; 3]>,
}

const fn integer(bytes: &mut &[u8]) -> u32 {
    let (first, rest) = bytes
        .split_first_chunk::<4>()
        .expect("frozen charset table integer");
    *bytes = rest;
    u32::from_be_bytes(*first)
}

fn load(encoded: &str) -> Table {
    let compressed = STANDARD
        .decode(encoded.trim())
        .expect("frozen charset base64");
    let mut decoded = Vec::new();
    flate2::read::GzDecoder::new(compressed.as_slice())
        .take(8 * 1024 * 1024)
        .read_to_end(&mut decoded)
        .expect("frozen charset gzip");
    let mut bytes = decoded.as_slice();
    assert_eq!(integer(&mut bytes), 0x4a43_5332);
    let root = integer(&mut bytes) as usize;
    let nodes = integer(&mut bytes) as usize;
    let strings = integer(&mut bytes) as usize;
    let ranges = integer(&mut bytes) as usize;
    assert!(nodes <= 4096 && root < nodes && strings <= 4096 && ranges <= 4096);
    let nodes = (0..nodes * 256).map(|_| integer(&mut bytes)).collect();
    let pool = (0..strings)
        .map(|_| {
            let length = integer(&mut bytes) as usize;
            assert!(length <= 16);
            (0..length)
                .map(|_| {
                    let (unit, rest) = bytes
                        .split_first_chunk::<2>()
                        .expect("frozen charset pool unit");
                    bytes = rest;
                    u16::from_be_bytes(*unit)
                })
                .collect()
        })
        .collect();
    let ranges = (0..ranges)
        .map(|_| {
            [
                integer(&mut bytes),
                integer(&mut bytes),
                integer(&mut bytes),
            ]
        })
        .collect();
    assert!(bytes.is_empty(), "frozen charset trailing data");
    Table {
        root,
        nodes,
        pool,
        ranges,
    }
}

pub(super) fn supports(name: &str) -> bool {
    assets::TABLES.iter().any(|table| table.name == name)
}

fn append(units: &mut Vec<u16>, codepoint: u32) {
    if codepoint <= 0xffff {
        units.push(u16::try_from(codepoint).expect("BMP charset output"));
    } else if let Some(character) = char::from_u32(codepoint) {
        units.extend_from_slice(character.encode_utf16(&mut [0; 2]));
    } else {
        units.push(0xfffd);
    }
}

fn gb18030(table: &Table, bytes: &[u8]) -> (usize, u32) {
    if bytes.len() < 3 {
        return (bytes.len(), 0xfffd);
    }
    if !(0x81..=0xfe).contains(&bytes[2]) {
        return (3, 0xfffd);
    }
    if bytes.len() < 4 {
        return (3, 0xfffd);
    }
    if !(0x30..=0x39).contains(&bytes[3]) {
        return (4, 0xfffd);
    }
    let index = (((u32::from(bytes[0] - 0x81) * 10 + u32::from(bytes[1] - 0x30)) * 126
        + u32::from(bytes[2] - 0x81))
        * 10)
        + u32::from(bytes[3] - 0x30);
    let range = table.ranges[table.ranges.partition_point(|range| range[0] <= index) - 1];
    (
        4,
        if range[2] == u32::MAX {
            0xfffd
        } else {
            range[2] + index - range[0]
        },
    )
}

pub(super) fn decode(name: &str, bytes: &[u8]) -> String {
    let asset = assets::TABLES
        .iter()
        .find(|table| table.name == name)
        .expect("native multibyte catalog entry");
    let table = asset.decoded.get_or_init(|| load(asset.encoded));
    let mut units = Vec::new();
    let mut position = 0;
    while position < bytes.len() {
        let mut node = table.root;
        let mut depth = 0;
        loop {
            let Some(&byte) = bytes.get(position + depth) else {
                units.push(0xfffd);
                position = bytes.len();
                break;
            };
            let entry = table.nodes[node * 256 + usize::from(byte)];
            depth += 1;
            match entry >> 28 {
                4 => {
                    node = (entry & 0x0fff_ffff) as usize;
                }
                8 => {
                    units.push(0xfffd);
                    position += (entry as usize & 15).min(bytes.len() - position);
                    break;
                }
                2 => {
                    units.extend_from_slice(&table.pool[(entry & 0x0fff_ffff) as usize]);
                    position += depth;
                    break;
                }
                1 => {
                    let (consumed, codepoint) = gb18030(table, &bytes[position..]);
                    append(&mut units, codepoint);
                    position += consumed;
                    break;
                }
                0 => {
                    append(&mut units, entry);
                    position += depth;
                    break;
                }
                _ => unreachable!("frozen charset token tag"),
            }
        }
    }
    java_regex::java_utf8_from_utf16(&units)
}

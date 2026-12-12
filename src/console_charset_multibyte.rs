//! Execution of structurally validated public charset token facts.
use super::facts::{self, Cursor, FactResult};
use std::sync::OnceLock;
#[path = "console_charset_tables.rs"]
mod assets;
#[path = "console_charset_validate.rs"]
mod validate;

pub(super) struct FrozenTable {
    pub(super) name: &'static str,
    pub(super) encoded: &'static str,
    pub(super) decoded: OnceLock<FactResult<Table>>,
}
pub(super) struct Table {
    roots: Vec<usize>,
    nodes: Vec<u32>,
    pool: Vec<Vec<u16>>,
    ranges: Vec<[u32; 3]>,
    effects: Vec<(usize, u32)>,
}
struct Header {
    roots: Vec<usize>,
    nodes: usize,
    strings: usize,
    ranges: usize,
    effects: usize,
}

fn header(cursor: &mut Cursor<'_>) -> FactResult<Header> {
    match cursor.integer()? {
        0x4a43_5332 => Ok(Header {
            roots: vec![cursor.count(4095)?],
            nodes: cursor.count(4096)?,
            strings: cursor.count(4096)?,
            ranges: cursor.count(4096)?,
            effects: 0,
        }),
        0x4a43_5334 => {
            let states = cursor.count(512)?;
            if states == 0 {
                return Err("embedded charset has no states".into());
            }
            let nodes = cursor.count(4096)?;
            let strings = cursor.count(4096)?;
            let effects = cursor.count(65536)?;
            let roots = (0..states)
                .map(|_| cursor.count(4095))
                .collect::<FactResult<_>>()?;
            Ok(Header {
                roots,
                nodes,
                strings,
                ranges: 0,
                effects,
            })
        }
        _ => Err("unknown embedded charset table version".into()),
    }
}

pub(super) fn parse_table(name: &str, bytes: &[u8]) -> FactResult<Table> {
    let mut cursor = Cursor::new(bytes);
    let header = header(&mut cursor)?;
    let entries = header
        .nodes
        .checked_mul(256)
        .ok_or_else(|| "embedded charset node size overflow".to_owned())?;
    let nodes = (0..entries)
        .map(|_| cursor.integer())
        .collect::<FactResult<_>>()?;
    let pool = (0..header.strings)
        .map(|_| cursor.units(16))
        .collect::<FactResult<_>>()?;
    let ranges = (0..header.ranges)
        .map(|_| Ok([cursor.integer()?, cursor.integer()?, cursor.integer()?]))
        .collect::<FactResult<_>>()?;
    let effects = (0..header.effects)
        .map(|_| Ok((cursor.count(511)?, cursor.integer()?)))
        .collect::<FactResult<_>>()?;
    cursor.finish()?;
    let table = Table {
        roots: header.roots,
        nodes,
        pool,
        ranges,
        effects,
    };
    validate::table(name, &table)?;
    Ok(table)
}

pub(super) fn supports(name: &str) -> bool {
    assets::TABLES.iter().any(|table| table.name == name)
}

pub(super) fn get(name: &str) -> FactResult<&'static Table> {
    let asset = assets::TABLES
        .iter()
        .find(|table| table.name == name)
        .ok_or_else(|| "missing embedded charset token table".to_owned())?;
    asset
        .decoded
        .get_or_init(|| parse_table(asset.name, &facts::decompress(asset.encoded)?))
        .as_ref()
        .map_err(Clone::clone)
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

pub(super) fn decode(table: &Table, bytes: &[u8]) -> String {
    java_regex::java_utf8_from_utf16(&scan(table, bytes, true).units)
}

pub(super) struct Probe {
    pub(super) units: Vec<u16>,
    pub(super) consumed: usize,
    pub(super) failed: bool,
}

pub(super) fn probe(table: &Table, bytes: &[u8]) -> Probe {
    scan(table, bytes, false)
}

fn scan(table: &Table, bytes: &[u8], replace: bool) -> Probe {
    let mut units = Vec::new();
    let mut position = 0;
    let mut state = 0;
    while position < bytes.len() {
        let mut node = table.roots[state];
        let mut depth = 0;
        loop {
            let Some(&byte) = bytes.get(position + depth) else {
                if !replace {
                    return Probe {
                        units,
                        consumed: position,
                        failed: false,
                    };
                }
                units.push(0xfffd);
                position = bytes.len();
                break;
            };
            let mut entry = table.nodes[node * 256 + usize::from(byte)];
            if entry >> 28 == 6 {
                (state, entry) = table.effects[(entry & 0x0fff_ffff) as usize];
            }
            depth += 1;
            match entry >> 28 {
                3 => {
                    state = (entry & 0x0fff_ffff) as usize;
                    position += depth;
                    break;
                }
                4 => {
                    node = (entry & 0x0fff_ffff) as usize;
                }
                8 => {
                    if !replace {
                        return Probe {
                            units,
                            consumed: position,
                            failed: true,
                        };
                    }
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
    Probe {
        units,
        consumed: position,
        failed: false,
    }
}

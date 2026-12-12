//! Validated native ISCII context transitions from public JDK observations.
use super::facts::{self, Cursor, FactResult};
use std::sync::OnceLock;

pub(super) struct Machine {
    pool: Vec<Vec<u16>>,
    finish: Vec<usize>,
    transitions: Vec<(usize, usize)>,
}

pub(super) fn parse(bytes: &[u8]) -> FactResult<Machine> {
    let mut cursor = Cursor::new(bytes);
    if cursor.integer()? != 0x4a43_4653 {
        return Err("unknown embedded ISCII table version".into());
    }
    let states = cursor.count(512)?;
    let strings = cursor.count(4096)?;
    if states == 0 || strings == 0 {
        return Err("empty embedded ISCII state/string table".into());
    }
    let pool = (0..strings)
        .map(|_| cursor.units(8))
        .collect::<FactResult<_>>()?;
    let mut finish = Vec::new();
    let mut transitions = Vec::new();
    for _ in 0..states {
        let end = cursor.count(4095)?;
        if end >= strings {
            return Err("invalid embedded ISCII final output".into());
        }
        finish.push(end);
        for _ in 0..256 {
            let next = cursor.count(511)?;
            let output = cursor.count(4095)?;
            if next >= states || output >= strings {
                return Err("invalid embedded ISCII transition".into());
            }
            transitions.push((next, output));
        }
    }
    cursor.finish()?;
    Ok(Machine {
        pool,
        finish,
        transitions,
    })
}

pub(super) fn get() -> FactResult<&'static Machine> {
    static MACHINE: OnceLock<FactResult<Machine>> = OnceLock::new();
    MACHINE
        .get_or_init(|| {
            parse(&facts::decompress(include_str!(
                "charset_data/x-ISCII91.b64"
            ))?)
        })
        .as_ref()
        .map_err(Clone::clone)
}

pub(super) fn decode(machine: &Machine, bytes: &[u8]) -> String {
    let mut state = 0;
    let mut units = Vec::new();
    for &byte in bytes {
        let (next, output) = machine.transitions[state * 256 + usize::from(byte)];
        units.extend_from_slice(&machine.pool[output]);
        state = next;
    }
    units.extend_from_slice(&machine.pool[machine.finish[state]]);
    java_regex::java_utf8_from_utf16(&units)
}

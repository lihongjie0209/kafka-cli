//! Native ISCII context transitions generated through public JDK APIs.
use std::{io::Read as _, sync::OnceLock};

use base64::{Engine as _, engine::general_purpose::STANDARD};

struct Machine {
    pool: Vec<Vec<u16>>,
    finish: Vec<usize>,
    transitions: Vec<(usize, usize)>,
}

const fn integer(bytes: &mut &[u8]) -> usize {
    let (first, rest) = bytes
        .split_first_chunk::<4>()
        .expect("frozen ISCII integer");
    *bytes = rest;
    u32::from_be_bytes(*first) as usize
}

fn load() -> Machine {
    let compressed = STANDARD
        .decode(include_str!("charset_data/x-ISCII91.b64").trim())
        .expect("frozen ISCII base64");
    let mut decoded = Vec::new();
    flate2::read::GzDecoder::new(compressed.as_slice())
        .take(8 * 1024 * 1024)
        .read_to_end(&mut decoded)
        .expect("frozen ISCII gzip");
    let mut bytes = decoded.as_slice();
    assert_eq!(integer(&mut bytes), 0x4a43_4653);
    let states = integer(&mut bytes);
    let strings = integer(&mut bytes);
    assert!(states > 0 && states <= 512 && strings <= 4096);
    let pool = (0..strings)
        .map(|_| {
            let length = integer(&mut bytes);
            assert!(length <= 8);
            (0..length)
                .map(|_| {
                    let (unit, rest) = bytes.split_first_chunk::<2>().expect("frozen ISCII output");
                    bytes = rest;
                    u16::from_be_bytes(*unit)
                })
                .collect()
        })
        .collect();
    let mut finish = Vec::new();
    let mut transitions = Vec::new();
    for _ in 0..states {
        let end = integer(&mut bytes);
        assert!(end < strings);
        finish.push(end);
        for _ in 0..256 {
            let next = integer(&mut bytes);
            let output = integer(&mut bytes);
            assert!(next < states && output < strings);
            transitions.push((next, output));
        }
    }
    assert!(bytes.is_empty());
    Machine {
        pool,
        finish,
        transitions,
    }
}

pub(super) fn decode(bytes: &[u8]) -> String {
    static MACHINE: OnceLock<Machine> = OnceLock::new();
    let machine = MACHINE.get_or_init(load);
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

//! Corrupt development assets must return bounded errors before execution.
use super::{data_catalog, facts, iscii, multibyte};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::io::Write as _;

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|word| word.to_be_bytes()).collect()
}
fn token(entry: u32) -> Vec<u8> {
    let mut bytes = words(&[0x4a43_5332, 0, 1, 0, 0]);
    bytes.extend(words(&[entry]));
    bytes.extend(words(&[0; 255]));
    bytes
}
fn compressed(bytes: &[u8]) -> Vec<u8> {
    let mut writer = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    writer.write_all(bytes).unwrap();
    writer.finish().unwrap()
}

#[test]
fn catalog_rejects_bad_kind_name_mapping_and_aliases() {
    let valid = serde_json::json!({"charsets":[{"name":"TEST","aliases":["test-alias"],"kind":"single_byte","single_byte":"0041".repeat(256)}]});
    assert!(data_catalog::parse_catalog(&valid.to_string()).is_ok());
    for text in ["{", "{}", "{\"charsets\":[]}"] {
        assert!(data_catalog::parse_catalog(text).is_err());
    }
    for (field, value) in [
        ("kind", "future_kind"),
        ("kind", "unicode"),
        ("kind", "utf32"),
        ("kind", "iscii"),
        ("name", " TEST"),
        ("single_byte", ""),
        ("single_byte", "0041"),
    ] {
        let mut bad = valid.clone();
        bad["charsets"][0][field] = value.into();
        assert!(
            data_catalog::parse_catalog(&bad.to_string()).is_err(),
            "{field}/{value}"
        );
    }
    for value in ["GGGG".repeat(256), "D800".repeat(256), "0041".repeat(257)] {
        let mut bad = valid.clone();
        bad["charsets"][0]["single_byte"] = value.into();
        assert!(data_catalog::parse_catalog(&bad.to_string()).is_err());
    }
    for kind in [
        "unicode",
        "utf32",
        "iscii",
        "autodetect",
        "cesu8",
        "multibyte",
        "stateful",
    ] {
        let mut bad = valid.clone();
        bad["charsets"][0]["kind"] = kind.into();
        bad["charsets"][0]["single_byte"] = "".into();
        assert!(
            data_catalog::parse_catalog(&bad.to_string()).is_err(),
            "{kind}"
        );
    }
    let mut duplicate = valid;
    let mut second = duplicate["charsets"][0].clone();
    second["name"] = "OTHER".into();
    duplicate["charsets"].as_array_mut().unwrap().push(second);
    assert!(data_catalog::parse_catalog(&duplicate.to_string()).is_err());
    assert!(data_catalog::parse_catalog(&" ".repeat(1024 * 1024 + 1)).is_err());
}

#[test]
fn gzip_base64_crc_and_output_bounds_are_checked() {
    let payload = token(65);
    let encoded = compressed(&payload);
    assert_eq!(
        facts::decompress(&STANDARD.encode(&encoded)).unwrap(),
        payload
    );
    assert!(facts::decompress("%%%").is_err());
    let mut corrupt = encoded.clone();
    let index = corrupt.len() - 1;
    corrupt[index] ^= 1;
    assert!(facts::decompress(&STANDARD.encode(corrupt)).is_err());
    let mut trailing = encoded;
    trailing.extend_from_slice(b"junk");
    assert!(facts::decompress(&STANDARD.encode(trailing)).is_err());
    assert!(
        facts::decompress(&STANDARD.encode(compressed(&vec![0; 8 * 1024 * 1024 + 1]))).is_err()
    );
}

#[test]
fn token_versions_lengths_indices_cycles_and_zero_progress_are_errors() {
    let valid = token(65);
    assert!(multibyte::parse_table("Big5", &valid).is_ok());
    for length in 0..valid.len() {
        assert!(multibyte::parse_table("Big5", &valid[..length]).is_err());
    }
    for entry in [
        0x4000_0001,
        0x4000_0000,
        0x8000_0000,
        0x0100_0000,
        0x3000_0001,
        0x6000_0000,
        0x5000_0000,
        0x2000_0000,
    ] {
        assert!(
            multibyte::parse_table("Big5", &token(entry)).is_err(),
            "{entry:x}"
        );
    }
    assert!(multibyte::parse_table("GB18030", &token(0x1000_0000)).is_err());
    for (word, value) in [(0, 0x4a43_5333), (2, u32::MAX)] {
        let mut bad = valid.clone();
        bad[word * 4..word * 4 + 4].copy_from_slice(&value.to_be_bytes());
        assert!(multibyte::parse_table("Big5", &bad).is_err());
    }
    let mut trailing = valid;
    trailing.push(0);
    assert!(multibyte::parse_table("Big5", &trailing).is_err());
}

#[test]
fn effect_states_and_leaf_types_are_validated_before_use() {
    let mut base = words(&[0x4a43_5334, 1, 1, 0, 1, 0]);
    base.extend(words(&[0x6000_0000]));
    base.extend(words(&[0; 255]));
    for effect in [[1, 65], [0, 0x6000_0000], [0, 0x8000_0000]] {
        let mut bad = base.clone();
        bad.extend(words(&effect));
        assert!(multibyte::parse_table("ISO-2022-JP", &bad).is_err());
    }
    base.extend(words(&[0, 65]));
    let valid = multibyte::parse_table("ISO-2022-JP", &base).unwrap();
    assert_eq!(multibyte::decode(&valid, &[0]), "A");
}

fn gb_table(first: usize, second: usize, ranges: &[[u32; 3]]) -> Vec<u8> {
    let mut bytes = words(&[0x4a43_5332, 0, 2, 0, u32::try_from(ranges.len()).unwrap()]);
    let mut root = [0; 256];
    root[first] = 0x4000_0001;
    bytes.extend(words(&root));
    let mut continuation = [0; 256];
    continuation[second] = 0x1000_0000;
    bytes.extend(words(&continuation));
    for range in ranges {
        bytes.extend(words(range));
    }
    bytes
}

#[test]
fn gb_markers_require_valid_byte_paths_and_complete_safe_ranges() {
    let complete = [[0, 1_587_599, u32::MAX]];
    let valid = multibyte::parse_table("GB18030", &gb_table(0x81, 0x30, &complete)).unwrap();
    assert_eq!(
        multibyte::decode(&valid, &[0x81, 0x30, 0x81, 0x30]),
        "\u{fffd}"
    );
    for (first, second) in [(0, 0x30), (0x81, 0)] {
        assert!(multibyte::parse_table("GB18030", &gb_table(first, second, &complete)).is_err());
    }
    for range in [
        [1, 1_587_599, u32::MAX],
        [0, 1_587_600, u32::MAX],
        [0, 1_587_599, 0],
        [0, 1_587_599, u32::MAX - 1],
    ] {
        assert!(multibyte::parse_table("GB18030", &gb_table(0x81, 0x30, &[range])).is_err());
    }
    assert!(multibyte::parse_table("GB18030", &gb_table(0x81, 0x30, &[])).is_err());
}

#[test]
fn iscii_state_output_and_truncation_validation_is_bounded() {
    let mut valid = words(&[0x4a43_4653, 1, 1, 1]);
    valid.extend_from_slice(&65_u16.to_be_bytes());
    valid.extend(words(&[0]));
    for _ in 0..256 {
        valid.extend(words(&[0, 0]));
    }
    assert!(iscii::parse(&valid).is_ok());
    for length in 0..valid.len() {
        assert!(iscii::parse(&valid[..length]).is_err());
    }
    for (offset, value) in [(4, u32::MAX), (18, 1), (22, 1), (26, 1)] {
        let mut bad = valid.clone();
        bad[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
        assert!(iscii::parse(&bad).is_err());
    }
    let mut trailing = valid;
    trailing.push(0);
    assert!(iscii::parse(&trailing).is_err());
}

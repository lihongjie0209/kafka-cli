//! Frozen executable-oracle metadata image and shell command regressions.
use std::{fmt::Write as _, fs};

use base64::Engine;
use kafka_cli::{cli::MetadataShellArgs, metadata_shell};
use serde_json::Value;

fn corpus() -> Value {
    serde_json::from_str(include_str!(
        "fixtures/metadata_shell_44_official_corpus.json"
    ))
    .unwrap()
}

fn snapshot(root: &tempfile::TempDir, corpus: &Value) -> std::path::PathBuf {
    // Arbitrary filenames are legal: provenance follows data batch offsets,
    // matching the official shell's SnapshotFileReader, not the filename ID.
    let path = root.path().join("real-broker.checkpoint");
    fs::write(
        &path,
        base64::engine::general_purpose::STANDARD
            .decode(corpus["snapshot_base64"].as_str().unwrap())
            .unwrap(),
    )
    .unwrap();
    path
}

#[test]
fn native_image_and_queries_match_actual_official_shell() {
    let corpus = corpus();
    assert_queries(&corpus);
}

#[test]
fn official_generated_records_and_deltas_match_official_shell() {
    let corpus: Value = serde_json::from_str(include_str!(
        "fixtures/metadata_shell_records_official_corpus.json"
    ))
    .unwrap();
    assert_queries(&corpus);
}

#[test]
fn official_transaction_batch_boundaries_rollback_aborted_changes() {
    let corpus: Value = serde_json::from_str(include_str!(
        "fixtures/metadata_shell_batch_boundaries_official_corpus.json"
    ))
    .unwrap();
    assert_queries(&corpus);
    assert!(
        !corpus["commands"][0]["output"]
            .as_str()
            .unwrap()
            .contains("aborted.feature")
    );
    assert!(
        corpus["commands"][0]["output"]
            .as_str()
            .unwrap()
            .contains("committed.feature")
    );
}

fn assert_queries(corpus: &Value) {
    let root = tempfile::tempdir().unwrap();
    let snapshot = snapshot(&root, corpus);
    for case in corpus["commands"].as_array().unwrap() {
        let args = MetadataShellArgs {
            snapshot: snapshot.clone(),
            node: None,
            command: case["command"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap().into())
                .collect(),
        };
        let mut output = Vec::new();
        metadata_shell::run(&args, &mut std::io::empty(), &mut output).unwrap();
        assert_eq!(
            String::from_utf8(output).unwrap(),
            case["output"].as_str().unwrap(),
            "{:?}",
            args.command
        );
    }
}

#[test]
fn interactive_cd_pwd_quoted_paths_and_exit_use_one_loaded_image() {
    let corpus = corpus();
    let root = tempfile::tempdir().unwrap();
    let args = MetadataShellArgs {
        snapshot: snapshot(&root, &corpus),
        node: None,
        command: vec![],
    };
    let input = b"pwd\ncd /image\npwd\ncd topics/byName\npwd\nls\ncat 'storage44-33/name'\ncd /image/features/metadataVersion\ncd /missing\ncd\npwd\nexit\ncat /missing\n";
    let mut output = Vec::new();
    metadata_shell::run(&args, &mut input.as_slice(), &mut output).unwrap();
    assert_eq!(
        String::from_utf8(output).unwrap(),
        "/\n/image\n/image/topics/byName\n__consumer_offsets\nstorage44-33\nstorage44-33\ncd: /image/features/metadataVersion: not a directory.\ncd: /missing: no such directory.\n/\n"
    );
}

#[test]
fn interactive_paths_match_official_shell_only_handlers() {
    let oracle: Value = serde_json::from_str(include_str!(
        "fixtures/metadata_shell_interactive_official_corpus.json"
    ))
    .unwrap();
    let root = tempfile::tempdir().unwrap();
    let args = MetadataShellArgs {
        snapshot: snapshot(&root, &corpus()),
        node: None,
        command: vec![],
    };
    let input = oracle["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect::<Vec<_>>()
        .join("\n")
        + "\nexit\n";
    let mut output = Vec::new();
    metadata_shell::run(&args, &mut input.as_bytes(), &mut output).unwrap();
    assert_eq!(
        String::from_utf8(output).unwrap(),
        oracle["output"].as_str().unwrap()
    );
}

#[test]
fn node_query_is_native_tree_convenience() {
    let corpus = corpus();
    let root = tempfile::tempdir().unwrap();
    let args = MetadataShellArgs {
        snapshot: snapshot(&root, &corpus),
        node: Some("/image/features/metadataVersion".into()),
        command: vec![],
    };
    let mut output = Vec::new();
    metadata_shell::run(&args, &mut std::io::empty(), &mut output).unwrap();
    assert_eq!(output, b"Optional[4.4-IV2]\n");
}

#[test]
fn man_and_help_match_official_handlers() {
    let expected: Value = serde_json::from_str(include_str!(
        "fixtures/metadata_shell_man_official_corpus.json"
    ))
    .unwrap();
    let root = tempfile::tempdir().unwrap();
    let path = snapshot(&root, &corpus());
    for case in expected["commands"].as_array().unwrap() {
        let args = MetadataShellArgs {
            snapshot: path.clone(),
            node: None,
            command: case["command"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap().into())
                .collect(),
        };
        let mut output = Vec::new();
        metadata_shell::run(&args, &mut std::io::empty(), &mut output).unwrap();
        assert_eq!(
            String::from_utf8(output).unwrap(),
            case["output"].as_str().unwrap()
        );
    }
}

#[test]
fn default_quota_native_extension_preserves_all_distinct_entities() {
    let expected: Value = serde_json::from_str(include_str!(
        "fixtures/metadata_shell_default_quota_native_extension.json"
    ))
    .unwrap();
    // Official CLI succeeds but drops default values; native expectations are
    // explicitly an addressable extension, not claimed official output parity.
    assert_eq!(expected["official_cli_probe"]["status"], 0);
    assert_queries(&expected);
}

#[test]
fn history_matches_java_default_dedup_space_and_current_command_rules() {
    let root = tempfile::tempdir().unwrap();
    let args = MetadataShellArgs {
        snapshot: snapshot(&root, &corpus()),
        node: None,
        command: vec![],
    };
    let mut output = Vec::new();
    metadata_shell::run(
        &args,
        &mut b"pwd\npwd\n pwd\nhistory\nhistory 2\nhistory -1\nexit\n".as_slice(),
        &mut output,
    )
    .unwrap();
    assert_eq!(
        String::from_utf8(output).unwrap(),
        "/\n/\n/\n    0  pwd\n    1  history\n    1  history\n    2  history 2\n"
    );
}

#[test]
fn session_history_retains_500_entries_with_monotonic_indices() {
    let root = tempfile::tempdir().unwrap();
    let args = MetadataShellArgs {
        snapshot: snapshot(&root, &corpus()),
        node: None,
        command: vec![],
    };
    let mut input = String::new();
    for index in 0..520 {
        writeln!(input, "unknown-{index}").unwrap();
    }
    input.push_str("history\nexit\n");
    let mut output = Vec::new();
    metadata_shell::run(&args, &mut input.as_bytes(), &mut output).unwrap();
    let output = String::from_utf8(output).unwrap();
    let entries = output
        .lines()
        .filter(|line| line.starts_with(' '))
        .collect::<Vec<_>>();
    assert_eq!(entries.len(), 500);
    assert_eq!(entries[0], "   21  unknown-21");
    assert_eq!(entries[499], "  520  history");
}

#[test]
fn java_shell_unicode_whitespace_keeps_nonbreaking_space_literal() {
    let root = tempfile::tempdir().unwrap();
    let args = MetadataShellArgs {
        snapshot: snapshot(&root, &corpus()),
        node: None,
        command: vec![],
    };
    let mut output = Vec::new();
    metadata_shell::run(
        &args,
        &mut "pwd\u{a0}\ncat\u{3000}/image/features/metadataVersion\nexit\n".as_bytes(),
        &mut output,
    )
    .unwrap();
    assert_eq!(
        String::from_utf8(output).unwrap(),
        "unknown metadata shell command: pwd\u{a0}\nOptional[4.4-IV2]\n"
    );
}

#[test]
fn malformed_lengths_crc_and_missing_footer_fail_without_partial_output() {
    let corpus = corpus();
    let original = base64::engine::general_purpose::STANDARD
        .decode(corpus["snapshot_base64"].as_str().unwrap())
        .unwrap();
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("corrupt.checkpoint");
    let mut cases = vec![
        vec![],
        original[..5].to_vec(),
        original[..original.len() - 1].to_vec(),
    ];
    let mut huge = original.clone();
    huge[8..12].copy_from_slice(&i32::MAX.to_be_bytes());
    cases.push(huge);
    let mut negative = original.clone();
    negative[8..12].copy_from_slice(&(-1_i32).to_be_bytes());
    cases.push(negative);
    let mut crc = original;
    crc[30] ^= 1;
    cases.push(crc);
    for bytes in cases {
        fs::write(&path, bytes).unwrap();
        let args = MetadataShellArgs {
            snapshot: path.clone(),
            node: Some("/image".into()),
            command: vec![],
        };
        let mut output = Vec::new();
        assert!(metadata_shell::run(&args, &mut std::io::empty(), &mut output).is_err());
        assert!(output.is_empty());
    }
}

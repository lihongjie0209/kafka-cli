//! Check the shipped command's decoder help, rather than only clap's parser.

use assert_cmd::Command;

#[test]
fn dump_help_describes_the_five_implemented_native_decoders() {
    let output = Command::cargo_bin("kafka")
        .expect("kafka binary")
        .args(["dump-log", "--help"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let output = String::from_utf8(output).unwrap();
    let help = output.split_whitespace().collect::<Vec<_>>().join(" ");
    for (flag, subject) in [
        ("--offsets-decoder", "`__consumer_offsets` records"),
        ("--transaction-log-decoder", "`__transaction_state` records"),
        ("--cluster-metadata-decoder", "cluster metadata records"),
        (
            "--remote-log-metadata-decoder",
            "remote log metadata records",
        ),
        ("--share-group-state-decoder", "share group state records"),
    ] {
        assert!(
            help.contains(&format!(
                "{flag} Decode {subject} using the built-in native decoder"
            )),
            "missing native decoder description for {flag}: {help}"
        );
    }
    assert!(!help.contains("not implemented natively"));
    for field in ["key", "value"] {
        assert!(help.contains(&format!(
            "Built-in {field} decoder: `StringDecoder`, `IntegerDecoder`, `LongDecoder` or `DefaultDecoder`"
        )));
    }
}

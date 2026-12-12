// SPDX-License-Identifier: Apache-2.0
// Standalone std-only tests: no Cargo/native library build or environment mutation.
#[path = "../../vendor/sasl2-sys/build_support/target_env.rs"]
mod cyrus;
#[path = "../../vendor/krb5-src/build_support/target_env.rs"]
mod mit;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::process::Command;

type Tools = Vec<(&'static str, OsString)>;

fn select(target: &str, source: &BTreeMap<String, OsString>) -> [Tools; 2] {
    [
        mit::tool_env(target, |key| source.get(key).cloned()),
        cyrus::tool_env(target, |key| source.get(key).cloned()),
    ]
}

#[test]
fn both_musl_targets_override_plain_tools_in_child_only() {
    let original = ["CC", "AR", "RANLIB"].map(std::env::var_os);
    for target in ["x86_64-unknown-linux-musl", "aarch64-unknown-linux-musl"] {
        let mut source = BTreeMap::new();
        for name in ["CC", "AR", "RANLIB"] {
            source.insert(name.to_string(), OsString::from(format!("plain-{name}")));
            source.insert(
                format!("{name}_{}", target.replace('-', "_")),
                OsString::from(format!("target {target}/{name}")),
            );
        }
        for tools in select(target, &source) {
            let mut child = Command::new("not-executed");
            child.envs(tools);
            let actual: BTreeMap<_, _> = child
                .get_envs()
                .map(|(key, value)| (key.to_os_string(), value.unwrap().to_os_string()))
                .collect();
            for name in ["CC", "AR", "RANLIB"] {
                assert_eq!(
                    actual[&OsString::from(name)],
                    OsString::from(format!("target {target}/{name}"))
                );
            }
            assert_eq!(actual.len(), 3);
        }
    }
    assert_eq!(original, ["CC", "AR", "RANLIB"].map(std::env::var_os));
}

#[test]
fn each_missing_target_tool_keeps_its_explicit_plain_fallback() {
    let source = BTreeMap::from([
        ("CC".into(), "plain-cc".into()),
        ("CC_aarch64_unknown_linux_musl".into(), "target-cc".into()),
        ("AR".into(), "plain-ar".into()),
        ("RANLIB".into(), "plain-ranlib".into()),
    ]);
    for actual in select("aarch64-unknown-linux-musl", &source) {
        assert_eq!(
            actual,
            vec![
                ("CC", "target-cc".into()),
                ("AR", "plain-ar".into()),
                ("RANLIB", "plain-ranlib".into())
            ]
        );
    }
}

#[test]
fn raw_target_spelling_wins_over_underscore_and_plain_for_both_architectures() {
    for target in ["x86_64-unknown-linux-musl", "aarch64-unknown-linux-musl"] {
        let mut source = BTreeMap::new();
        for name in ["CC", "AR", "RANLIB"] {
            source.insert(name.into(), "plain".into());
            source.insert(
                format!("{name}_{}", target.replace('-', "_")),
                "underscore".into(),
            );
            source.insert(format!("{name}_{target}"), "raw-target".into());
        }
        for actual in select(target, &source) {
            assert_eq!(
                actual,
                vec![
                    ("CC", "raw-target".into()),
                    ("AR", "raw-target".into()),
                    ("RANLIB", "raw-target".into())
                ]
            );
        }
    }
}

#[test]
fn native_target_also_honors_target_specific_override() {
    let source = BTreeMap::from([
        ("CC".into(), "plain".into()),
        (
            "CC_x86_64_unknown_linux_gnu".into(),
            "explicit-native-target".into(),
        ),
    ]);
    for actual in select("x86_64-unknown-linux-gnu", &source) {
        assert_eq!(actual, vec![("CC", "explicit-native-target".into())]);
    }
}

#[test]
fn absent_tools_add_no_overrides_or_host_search_paths() {
    let source = BTreeMap::from([
        ("CC_x86_64_unknown_linux_gnu".into(), "wrong-target".into()),
        ("CFLAGS".into(), "-I/host/include".into()),
        ("LDFLAGS".into(), "-L/host/lib".into()),
        (
            "krb5_cv_attr_constructor_destructor".into(),
            "yes,yes".into(),
        ),
        ("ac_cv_printf_positional".into(), "yes".into()),
        ("ac_cv_gssapi_supports_spnego".into(), "yes".into()),
    ]);
    for actual in select("aarch64-unknown-linux-musl", &source) {
        assert!(actual.is_empty());
    }
}

#[test]
fn explicit_empty_target_value_does_not_silently_select_plain_tool() {
    let source = BTreeMap::from([
        ("AR".into(), "plain".into()),
        ("AR_aarch64_unknown_linux_musl".into(), OsString::new()),
    ]);
    for actual in select("aarch64-unknown-linux-musl", &source) {
        assert_eq!(actual, vec![("AR", OsString::new())]);
    }
}

#[cfg(unix)]
#[test]
fn tool_paths_preserve_non_utf8_os_strings() {
    use std::os::unix::ffi::OsStringExt;
    let value = OsString::from_vec(b"/target/ranlib-\xff".to_vec());
    let source = BTreeMap::from([("RANLIB_aarch64_unknown_linux_musl".into(), value.clone())]);
    for actual in select("aarch64-unknown-linux-musl", &source) {
        assert_eq!(actual, vec![("RANLIB", value.clone())]);
    }
}

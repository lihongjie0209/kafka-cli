// SPDX-License-Identifier: Apache-2.0
//! Select child-process tool overrides without changing the process environment.
use std::ffi::OsString;

pub fn tool_env(
    target: &str,
    mut lookup: impl FnMut(&str) -> Option<OsString>,
) -> Vec<(&'static str, OsString)> {
    let suffix = target.replace('-', "_");
    IntoIterator::into_iter(["CC", "AR", "RANLIB"])
        .filter_map(|name| {
            lookup(&format!("{name}_{target}"))
                .or_else(|| lookup(&format!("{name}_{suffix}")))
                .or_else(|| lookup(name))
                .map(|value| (name, value))
        })
        .collect()
}

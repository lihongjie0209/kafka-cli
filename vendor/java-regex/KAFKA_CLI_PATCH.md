# java_regex 0.1.0

Source: crates.io `java_regex` 0.1.0, upstream repository in Cargo.toml.
MIT/Apache-2.0 license texts and referenced documentation are retained.
Upstream examples/dev-only dependency graphs are not part of this runtime vendor.

The CLI needs errors, not silently incomplete results, when the native engine
hits its existing step/depth limits. The additive checked APIs report those
limits and preserve the original public API. Runtime code must use checked
matching/splitting. Rebase this minimal change when upgrading; run the independent
Java oracle and resource-limit regressions. Upstream's compatibility claims are
not a substitute for this project's executed acceptance evidence.

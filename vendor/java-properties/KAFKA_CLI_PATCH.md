# Java properties surrogate-pair compatibility patch

Baseline java-properties 2.0.0, MIT; LICENSE, README and complete library source
retained. Crate SHA-256:
`37bf6f484471c451f2b51eabd9e66b3fa7274550c5ec4b6c3d6070840945117f`.
No dependencies or public API signatures change. Only unescape's Unicode branch
changes: a high-surrogate escape must be followed by a low-surrogate escape;
the two Java UTF-16 units combine into one Rust Unicode scalar. Standalone low
surrogates and malformed/missing pairs return fixed, non-secret errors.

Without this patch a valid JKS non-BMP password cannot reach the CLI's native
reader through a standard Java properties file, even though the JKS password
decoder itself is correct. This is a properties escape decoder fix, not a new
password algorithm or a switch from Java properties encoding to UTF-8.

The root config unit test covers correct pairs, lone surrogates, invalid low
units and invalid hex without echoing surrounding secret markers. Three added
vendor tests cover reversed/high-high pairs, consecutive escapes, literal
backslashes, default windows-1252/Latin-1-range input and explicit UTF-8 decoding;
all 22 library tests and the doc-test pass. Java Properties can hold unpaired
UTF-16 units but Rust String cannot: these return an explicit error, never a
replacement character or a silently changed password. Java-generated
non-ASCII key/store passwords and emoji aliases also pass the real four-path
native/bundled JKS matrix. Existing embedded upstream tests are retained and run.
The functional delta is recorded in unicode-surrogates.patch.

Upgrade: verify a new upstream archive and test the Unicode decoder before
reapplying this branch. Remove this patch/override when upstream handles pairs.
Retain MIT notices, run upstream unit tests, root config/JKS tests and native/
bundled PEM/token/JKS regressions. The complete library lives in src/lib.rs;
there are no omitted test target declarations or original-manifest assets.

#!/bin/bash
# Validate the actual extracted release, including script compatibility aliases.
set -euo pipefail

archive=${1:?usage: verify-release-package.sh ARCHIVE VERSION [RUNNER]}
version=${2:?expected version required}
runner=${3:-}
verification_dir=$(mktemp -d)
trap 'rm -rf -- "$verification_dir"' EXIT
tar --extract --gzip --file "$archive" --directory "$verification_dir"
shopt -s nullglob
packages=("$verification_dir"/kafka-cli-*)
test "${#packages[@]}" -eq 1
package=${packages[0]}
test -d "$package"
test -f "$package/README.md"
test -f "$package/Cargo.toml"
test -x "$package/kafka"
sh "$package/install-aliases.sh" "$package/kafka"
aliases=("$package"/kafka-*.sh)
test "${#aliases[@]}" -eq 33
run_binary() {
    if [[ -n "$runner" ]]; then
        "$runner" "$@"
    else
        "$@"
    fi
}
test "$(run_binary "$package/kafka" --version)" = "kafka $version"
run_binary "$package/kafka" --help >/dev/null
for alias in "${aliases[@]}"; do
    test -L "$alias"
    test "$(readlink "$alias")" = kafka
    run_binary "$alias" --help >/dev/null
done

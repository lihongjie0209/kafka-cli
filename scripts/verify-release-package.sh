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
test -s "$package/LICENSE"
test -s "$package/NOTICE"
test -f "$package/THIRD_PARTY_LICENSES/inventory.json"
python3 - "$package" <<'PY'
import hashlib, json, pathlib, sys
if not __debug__:
    raise RuntimeError('license validation requires Python assertions enabled')
root = pathlib.Path(sys.argv[1]).resolve()
inventory = json.loads((root / 'THIRD_PARTY_LICENSES/inventory.json').read_text())
assert inventory['packages']
for package in inventory['packages']:
    assert package['files'], package['name']
    for entry in package['files']:
        path = (root / entry['path']).resolve()
        assert path.is_relative_to(root) and path.is_file() and path.stat().st_size > 0
        assert hashlib.sha256(path.read_bytes()).hexdigest() == entry['sha256']
for name in ['NOTICE.offline', 'APACHE-2.0.txt']:
    path = root / 'THIRD_PARTY_LICENSES/apache-kafka-schemas' / name
    assert path.is_file() and path.stat().st_size > 0
PY
test -x "$package/kafka"
sh "$package/install-aliases.sh" "$package/kafka"
aliases=("$package"/kafka-*.sh "$package"/connect-*.sh "$package"/trogdor.sh)
test "${#aliases[@]}" -eq 39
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

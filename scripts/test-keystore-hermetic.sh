#!/usr/bin/env bash
# Optional host-architecture bundled proof: a chroot with only Bash/coreutils,
# libc dependencies, encrypted fixtures and the binary. Requires root/chroot.
# No libcrypto, provider module, Java, OpenSSL command or environment override.
set -euo pipefail
binary=$(realpath "${1:?usage: test-keystore-hermetic.sh BUNDLED_BINARY}")
root=$(cd "$(dirname "$0")/.." && pwd)
[[ $(id -u) == 0 ]] || { echo 'hermetic proof requires chroot privilege' >&2; exit 2; }
fixture=$(mktemp -d)
trap 'rm -rf -- "$fixture"' EXIT
copy_dependencies() {
    local file=$1 library
    while IFS= read -r library; do
        if [[ $library == *libcrypto* || $library == *libssl* || $library == *legacy.so* ]]; then
            echo 'FAIL hermetic proof requires a bundled crypto backend' >&2; return 1
        fi
        mkdir -p "$fixture$(dirname "$library")"
        cp -L "$library" "$fixture$library"
    done < <(ldd "$file" 2>/dev/null | grep -Eo '/[^[:space:]]+' || true)
}
mkdir -p "$fixture/bin" "$fixture/tmp" "$fixture/dev" "$fixture/work/scripts" "$fixture/work/tests/fixtures"
cp "$binary" "$fixture/kafka"
copy_dependencies "$binary"
for program in bash realpath dirname mktemp base64 rm timeout grep od dd wc cat; do
    executable=$(command -v "$program")
    cp -L "$executable" "$fixture/bin/$program"
    copy_dependencies "$executable"
done
mknod "$fixture/dev/null" c 1 3
chmod 666 "$fixture/dev/null"
cp "$root/scripts/test-keystore-offline.sh" "$fixture/work/scripts/"
cp -R "$root/tests/fixtures/kafka-jks" "$fixture/work/tests/fixtures/"
chroot "$fixture" /bin/bash /work/scripts/test-keystore-offline.sh /kafka
echo 'PASS bundled store provider in isolated filesystem without legacy.so/libcrypto/Java/OpenSSL tools'

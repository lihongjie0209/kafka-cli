#!/usr/bin/env bash
# Frozen encrypted synthetic corpus. Requires Bash/coreutils, no JVM, OpenSSL
# command, Python, jq or broker. Optional trailing arguments form a runner array:
# bash scripts/test-keystore-offline.sh ./kafka qemu-aarch64 -L /sysroot
set -euo pipefail
binary=$(realpath "${1:?usage: test-keystore-offline.sh BINARY [RUNNER ...]}")
shift
# Keep the array nonempty: Bash 4.2 treats an empty array as unset under -u.
runner=("$@" "$binary")
root=$(cd "$(dirname "$0")/.." && pwd)
corpus="$root/tests/fixtures/kafka-jks"
fixture=$(mktemp -d)
trap 'rm -rf -- "$fixture"' EXIT
umask 077
base64 -d "$corpus/server-ca.b64" > "$fixture/ca.jks"
config="$fixture/client.properties"
material() {
    local name=$1 kind=$2 storepass=$3 keypass=$4 alias=$5
    store="$fixture/$name.store"
    base64 -d "$corpus/$name.b64" > "$store"
    printf 'security.protocol=SSL\nssl.truststore.type=JKS\nssl.truststore.location=%s\nssl.truststore.password=jks-store-password\nssl.keystore.type=%s\nssl.keystore.location=%s\nssl.keystore.password=%s\nssl.key.password=%s\nssl.keystore.alias=%s\n' \
        "$fixture/ca.jks" "$kind" "$store" "$storepass" "$keypass" "$alias" > "$config"
}
run() {
    timeout 90 "${runner[@]}" --bootstrap-server 127.0.0.1:1 \
        --command-config "$config" --output json consume --topic offline-store \
        --partition 0 --max-messages 0 --timeout-ms 0 > "$fixture/output" 2>&1
}
secrets_absent() {
    if grep -Eq 'PASSWORD-SECRET-MARKER|ALIAS-SECRET-MARKER|PRIVATE KEY|rsa-key-password|ec-key-password|format-store-password|alias-store-password|密碼|鍵|\\u5bc6|\\u9375' "$fixture/output"; then
        echo 'FAIL offline store credential disclosure' >&2; return 1
    fi
}
positive() {
    local label=$1
    if ! run; then echo "FAIL $label auth initialization" >&2; return 1; fi
    secrets_absent
    echo "PASS $label auth initialization"
}
negative() {
    local label=$1 expected=$2 status=0
    run || status=$?
    secrets_absent
    if ((status != 2)) || ! grep -Fq "$expected" "$fixture/output"; then
        echo "FAIL $label: expected configuration refusal, exit=$status" >&2; return 1
    fi
    echo "PASS $label configuration refusal"
}
for identity in rsa ec; do
    material multi-key JKS alias-store-password "$identity-key-password" "${identity^^}-CLIENT"
    positive "JKS-$identity"
    material jceks-multi JCEKS format-store-password "$identity-key-password" "${identity^^}-CLIENT"
    positive "JCEKS-$identity"
    material pkcs12-multi PKCS12 format-store-password "$identity-key-password" "${identity^^}-CLIENT"
    positive "PKCS12-$identity"
    material pkcs12-legacy PKCS12 format-store-password "$identity-key-password" "${identity^^}-CLIENT"
    positive "PKCS12-RC2-3DES-$identity"
done
material jceks-empty JCEKS '' '' RSA-CLIENT
positive JCEKS-empty
material jceks-unicode JCEKS '\u5bc6\u78bc\ud83d\udd11' rsa-key-password RSA-CLIENT
positive JCEKS-unicode-store
material pkcs12-empty PKCS12 '' '' RSA-CLIENT
positive PKCS12-empty
for variant in empty unicode surrogate; do
    case $variant in
        empty) password='';;
        unicode) password='\u5bc6\u78bc';;
        surrogate) password='\u5bc6\u78bc\ud83d\udd11';;
    esac
    material "pkcs12-native-$variant" PKCS12 "$password" "$password" NATIVE-CLIENT
    positive "PKCS12-native-$variant"
done
for kind in JCEKS PKCS12; do
    [[ $kind == JCEKS ]] && name=jceks-multi || name=pkcs12-legacy
    material "$name" "$kind" PASSWORD-SECRET-MARKER rsa-key-password RSA-CLIENT
    negative "$kind-wrong-MAC-password" 'store integrity check failed'
    material "$name" "$kind" format-store-password PASSWORD-SECRET-MARKER RSA-CLIENT
    negative "$kind-wrong-key-password" 'configuration error'
    for alias in ALIAS-SECRET-MARKER cert-only; do
        material "$name" "$kind" format-store-password rsa-key-password "$alias"
        [[ $alias == cert-only ]] && label=certificate-alias || label=missing-alias
        negative "$kind-$label" 'selected alias does not identify a private key entry'
    done
done
corrupt_byte() {
    local offset=$1 value octal
    value=$(od -An -tu1 -j "$offset" -N 1 "$store")
    printf -v octal '%03o' "$((value ^ 1))"
    printf '%b' "\\$octal" | dd of="$store" bs=1 seek="$offset" conv=notrunc 2>/dev/null
}
material pkcs12-legacy PKCS12 format-store-password rsa-key-password RSA-CLIENT
corrupt_byte "$(cat "$corpus/pkcs12-legacy.mac-offset")"
negative PKCS12-corrupt-MAC 'store integrity check failed'
material jceks-multi JCEKS format-store-password rsa-key-password RSA-CLIENT
corrupt_byte "$(($(wc -c < "$store") - 1))"
negative JCEKS-corrupt-MAC 'store integrity check failed'
material pkcs12-no-mac PKCS12 format-store-password rsa-key-password RSA-CLIENT
negative PKCS12-missing-MAC 'integrity MAC is required'
echo 'PASS offline stores: 14 auth initialization paths and 11 strict refusals'

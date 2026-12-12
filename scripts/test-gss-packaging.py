#!/usr/bin/env python3
"""Check native GSS source/binary notice closure without building or publishing."""
import importlib.util
import argparse
import json
from pathlib import Path
import tempfile

ROOT = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("package_native", ROOT / "scripts/package-native.py")
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--features", default="native-gssapi")
    args = parser.parse_args()
    module.required(ROOT)
    with tempfile.TemporaryDirectory(prefix="kafka-gss-license-") as directory:
        package = Path(directory)
        module.licenses(package, args.features)
        inventory = json.loads((package / "THIRD_PARTY_LICENSES/inventory.json").read_text())
        components = {row["name"]: row for row in inventory["embedded_components"]}
        assert set(components) == {"MIT Kerberos", "Cyrus SASL"}
        assert components["MIT Kerberos"]["version"] == "1.22.3"
        assert components["Cyrus SASL"]["version"] == "2.1.28"
        for row in components.values():
            for entry in row["files"]:
                path = package / entry["path"]
                assert module.digest(path) == entry["sha256"]
        copies = {row["name"]: row for row in inventory["packages"]}
        for name, relative in (("krb5-src", "krb5/NOTICE"),
                               ("krb5-src", "krb5/src/util/et/mit-sipb-copyright.h"),
                               ("krb5-src", "krb5/src/util/ss/mit-sipb-copyright.h"),
                               ("sasl2-sys", "sasl2/COPYING")):
            row = copies[name]
            source = ROOT / "vendor" / name / relative
            target = package / "THIRD_PARTY_LICENSES" / f'{name}-{row["version"]}' / relative
            assert source.read_bytes() == target.read_bytes(), "notice shortened"
        acknowledgment = (ROOT / "vendor/sasl2-sys/sasl2/COPYING").read_text()
        assert "This product includes software developed by Computing Services" in acknowledgment
        assert "This product includes software developed by Computing Services" in (ROOT / "NOTICE").read_text()
        # Missing embedded text must fail, even if the wrapper LICENSE exists.
        row = copies["krb5-src"]
        omitted = next(entry for entry in row["files"] if entry["path"].endswith("krb5/NOTICE"))
        row["files"].remove(omitted)
        try:
            module.gss_license_components(package, list(copies.values()))
        except AssertionError:
            pass
        else:
            raise AssertionError("missing MIT NOTICE silently accepted")
    print("PASS full Cyrus acknowledgment/MIT embedded notices, source requirements and missing-text rejection")


if __name__ == "__main__":
    main()

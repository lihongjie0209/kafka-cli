"""Finite owned KDC renewal cases. All source recovery/hash checks run on failure."""
import json
from pathlib import Path
import time


def run_phase(root, realm, tools, probe, run, native_case, protocol_case):
    protected = []

    def times(label, config, cache):
        output = run(label, [probe, config, "--cache-times", cache])
        rows = [json.loads(line.removeprefix("GSS_TGT_TIMES ")) for line in output.splitlines() if line.startswith("GSS_TGT_TIMES ")]
        if len(rows) != 1:
            raise AssertionError("actual root driver TGT metadata missing")
        return rows[0]

    def digest(path):
        import hashlib
        return hashlib.sha256(path.read_bytes()).hexdigest()

    def cache_config(name, cache, enabled):
        lines = (root / "alice-native.properties").read_text().splitlines()
        lines = [line for line in lines if not line.startswith("sasl.kerberos.keytab=")]
        path = root / name
        path.write_text("\n".join(lines) + f"\nsasl.kerberos.ccache=FILE:{cache}\nsasl.kerberos.ccache.renew={str(enabled).lower()}\n")
        path.chmod(0o600)
        return path

    def wait_past(timestamp):
        limit = time.monotonic() + 12
        while int(time.time()) <= timestamp:
            if time.monotonic() >= limit:
                raise AssertionError("bounded actual Kerberos timestamp predicate failed")
            time.sleep(0.01)

    def recover_all():
        failures = []
        for source, expected in protected:
            held = source.with_suffix(".temporarily-unavailable")
            if held.exists():
                if source.exists():
                    failures.append("source restore conflict")
                else:
                    held.replace(source)
            if not source.is_file() or digest(source) != expected:
                failures.append("source hash or existence changed")
        if failures:
            raise AssertionError("dedicated credential source recovery/hash failed")

    try:
        run("renew-principal-policy", [tools["kadmin.local"], "-r", realm, "-q", "modprinc -maxlife 20seconds -maxrenewlife 2minutes +allow_renewable alice@" + realm])
        source = root / "renew-source.ccache"
        run("renew-source-export", [probe, root / "alice-native.properties", "--export-file", source])
        source.chmod(0o600)
        protected.append((source, digest(source)))
        before = times("renew-source-times", root / "alice-native.properties", source)
        if before["renewable"] != 1 or before["renew_till"] <= before["end"] or before["end"] <= before["now"]:
            raise AssertionError("KDC did not issue real renewable source TGT")
        enabled = cache_config("renew-native.properties", source, True)
        # One-second TGT timestamps require observed time progress, not rc0 alone.
        wait_past(before["now"])
        renewed = root / "renewed-result.ccache"
        run("renew-result-export", [probe, enabled, "--export-file", renewed])
        after = times("renew-result-times", enabled, renewed)
        if after["end"] <= before["end"] or after["end"] <= after["now"]:
            raise AssertionError("renewal rc0 did not extend actual TGT end")
        if after["renew_till"] > before["renew_till"]:
            raise AssertionError("renewal unexpectedly extended original renewal window")
        native_case("renew-cyrus-readback", enabled.name)
        protocol_case("renew-protocol-readback", enabled.name)
        output = run("renew-generation-old-lease", [probe, enabled, "--renew-generation", root / "owned-generation"])
        if "GSS_RENEW_OLD_LEASE_SOURCE_UNAVAILABLE_OK" not in output:
            raise AssertionError("old lease/source unavailable proof missing")
        generation = [json.loads(line.removeprefix("GSS_RENEW_GENERATION_TIMES ")) for line in output.splitlines() if line.startswith("GSS_RENEW_GENERATION_TIMES ")]
        if len(generation) != 1 or generation[0]["after_end"] <= generation[0]["before_end"]:
            raise AssertionError("owned-generation renewal did not extend actual end")
        recover_all()  # Also checked in finally, never success-only.

        tgt = f"krbtgt/{realm}@{realm}"
        run("renew-kdc-deny-on", [tools["kadmin.local"], "-r", realm, "-q", "modprinc -allow_tix " + tgt])
        try:
            event_log = root / "kdc-events.log"
            count = event_log.read_text().count("TGS_REQ")
            output = run("renew-kdc-deny", [probe, enabled], expected=False)
            if 'operation: "renew_cache"' not in output or event_log.read_text().count("TGS_REQ") <= count:
                raise AssertionError("expected real KDC renewal rejection, not local/transport failure")
            native_case("renew-kdc-deny-native", enabled.name, expected=False)
        finally:
            run("renew-kdc-deny-off", [tools["kadmin.local"], "-r", realm, "-q", "modprinc +allow_tix " + tgt])

        short_profile = root / "nonrenewable-krb5.conf"
        short_profile.write_text((root / "krb5.conf").read_text().replace("renew_lifetime = 2m", "renew_lifetime = 0").replace("ticket_lifetime = 20s", "ticket_lifetime = 5s"))
        short_profile.chmod(0o600)
        short = root / "nonrenewable-source.ccache"
        run("nonrenewable-source-export", [probe, root / "alice-native.properties", "--export-file", short], extra_env={"KRB5_CONFIG": str(short_profile)})
        protected.append((short, digest(short)))
        short_times = times("nonrenewable-source-times", root / "alice-native.properties", short)
        if short_times["renewable"] != 0:
            raise AssertionError("nonrenewable source must come from actual KDC flags")
        rejected = cache_config("nonrenewable-native.properties", short, True)
        output = run("renew-nonrenewable-denied", [probe, rejected], expected=False)
        if "CacheNotRenewable" not in output:
            raise AssertionError("nonrenewable source did not fail with typed policy")
        wait_past(short_times["end"])
        expired = cache_config("expired-native.properties", short, False)
        run("expired-source-denied", [probe, expired], expected=False)
        native_case("expired-source-native-denied", expired.name, expected=False)
        return {"before": before, "after": after, "generation": generation[0], "source_sha256": protected[0][1], "expired_source_sha256": protected[1][1]}
    finally:
        # Covers driver errors, panic, signal/timeout, assertion failures and
        # success. Only this fixture's dedicated files can be renamed/restored.
        recover_all()

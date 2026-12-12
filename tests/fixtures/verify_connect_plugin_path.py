#!/usr/bin/env python3
"""Native static plugin metadata/manifest operations against real Java plugins."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile
import zipfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True)
    parser.add_argument("--kafka-home", required=True)
    parser.add_argument("--keep", action="store_true")
    args = parser.parse_args()
    temporary = tempfile.TemporaryDirectory(prefix="kafka-native-plugin-path-")
    root = Path(temporary.name)
    print("evidence directory:", root, flush=True)
    home = Path(args.kafka_home).resolve()
    binary = str(Path(args.binary).resolve())
    service = "META-INF/services/org.apache.kafka.connect.storage.Converter"

    def run(label, command, success=True):
        result = subprocess.run(list(map(str, command)), capture_output=True, text=True, timeout=45)
        (root / (label + ".stdout")).write_text(result.stdout)
        (root / (label + ".stderr")).write_text(result.stderr)
        if success:
            assert result.returncode == 0, (label, result.returncode, result.stdout, result.stderr)
        return result

    def native(label, action, *options, success=True):
        result = run(label, [binary, "--output", "json", "connect-plugin-path", action, "--metadata-only", *options], success)
        return result, json.loads(result.stdout) if result.returncode == 0 else None

    def original(label, path):
        result = run(label, ["java", "-Xmx256m", "-XX:ActiveProcessorCount=2", "-cp", str(home / "libs" / "*"),
                             "org.apache.kafka.tools.ConnectPluginPath", "list", "--plugin-location", path])
        lines = [line.split("\t") for line in result.stdout.splitlines() if line.startswith("fixture.")]
        return {line[0]: line for line in lines}

    def jar(path, entries):
        with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_DEFLATED) as archive:
            for name, value in entries.items():
                archive.writestr(name, value)

    def digest(path):
        return hashlib.sha256(path.read_bytes()).hexdigest()

    try:
        source = root / "source" / "fixture"
        source.mkdir(parents=True)
        classes = root / "classes"
        classes.mkdir()
        body = '''package fixture;
import java.util.Map;
import org.apache.kafka.connect.storage.Converter;
import org.apache.kafka.connect.components.Versioned;
import org.apache.kafka.connect.data.Schema;
import org.apache.kafka.connect.data.SchemaAndValue;
public class NAME implements Converter, Versioned {
 public NAME() { CONSTRUCTOR }
 public void configure(Map<String, ?> c, boolean key) {}
 public byte[] fromConnectData(String t, Schema s, Object v) { return null; }
 public SchemaAndValue toConnectData(String t, byte[] v) { return null; }
 public String version() { return "fixture-1"; }
}
'''
        for name, constructor in [("Good", ""), ("Throws", 'throw new IllegalStateException("fixture constructor");')]:
            (source / (name + ".java")).write_text(body.replace("NAME", name).replace("CONSTRUCTOR", constructor))
        run("compile", ["javac", "-cp", str(home / "libs" / "*"), "-d", classes, *source.glob("*.java")])
        good = (classes / "fixture" / "Good.class").read_bytes()
        plugin = root / "good.jar"
        jar(plugin, {"fixture/Good.class": good, "payload.bin": b"unchanged\x00\xff"})
        before = digest(plugin)
        _, document = native("list-before", "list", "--plugin-location", plugin)
        row = next(row for row in document["data"] if row["plugin_name"] == "fixture.Good")
        assert row["static_candidate"] and not row["has_manifest"] and row["runtime_loadable"] is None and row["plugin_version"] is None, row
        assert original("original-before", plugin)["fixture.Good"][3:7] == ["fixture-1", "converter", "true", "false"]
        native("dryrun", "sync-manifests", "--plugin-location", plugin, "--dry-run")
        assert digest(plugin) == before
        native("sync", "sync-manifests", "--plugin-location", plugin)
        after = digest(plugin)
        assert after != before
        with zipfile.ZipFile(plugin) as archive:
            assert archive.read("fixture/Good.class") == good and archive.read("payload.bin") == b"unchanged\x00\xff"
            assert "fixture.Good" in archive.read(service).decode()
        assert original("original-after", plugin)["fixture.Good"][3:7] == ["fixture-1", "converter", "true", "true"]
        native("idempotent", "sync-manifests", "--plugin-location", plugin)
        assert digest(plugin) == after
        print("PASS real plugin class, original runtime oracle, compressed JAR CRC, dryrun/idempotent manifest sync", flush=True)

        missing = root / "missing.jar"
        jar(missing, {"fixture/Good.class": good, service: b"fixture.Missing\n"})
        native("keep", "sync-manifests", "--plugin-location", missing, "--keep-not-found")
        with zipfile.ZipFile(missing) as archive:
            assert "fixture.Missing" in archive.read(service).decode()
        native("remove-missing", "sync-manifests", "--plugin-location", missing)
        with zipfile.ZipFile(missing) as archive:
            assert "fixture.Missing" not in archive.read(service).decode()
        multidir = root / "multi"
        multidir.mkdir()
        jar(multidir / "plugin.jar", {"fixture/Good.class": good})
        jar(multidir / "dependency.jar", {"resource": b"kept"})
        originals = {path.name: digest(path) for path in multidir.glob("*.jar")}
        native("multi-sync", "sync-manifests", "--plugin-location", multidir)
        assert all(digest(multidir / name) == value for name, value in originals.items())
        assert original("original-multi", multidir)["fixture.Good"][6] == "true"
        native("class-sync", "sync-manifests", "--plugin-location", classes)
        assert "fixture.Good" in (classes / service).read_text()
        assert original("original-classes", classes)["fixture.Good"][6] == "true"
        provider_root = root / "providers"
        provider_location = provider_root / "isolated-plugin"
        provider_location.mkdir(parents=True)
        jar(provider_location / "plugin.jar", {"fixture/Good.class": good})
        worker = root / "worker.properties"
        worker.write_text(f"plugin.path={provider_root}\n")
        for option, value in [("--plugin-path", provider_root), ("--worker-config", worker)]:
            _, document = native("provider-" + option, "list", option, value)
            assert [row["plugin_name"] for row in document["data"]] == ["fixture.Good"], document
        print("PASS keep/remove absent provider, multi-JAR shim and loose-class manifests with real JVM readback", flush=True)

        # Explicit metadata mode cannot claim constructor execution succeeds.
        original_classes = original("original-throwing", classes)
        assert original_classes["fixture.Throws"][5] == "false", original_classes
        _, document = native("static-throwing", "list", "--plugin-location", classes)
        throwing = next(row for row in document["data"] if row["plugin_name"] == "fixture.Throws")
        assert throwing["static_candidate"] and throwing["runtime_loadable"] is None, throwing
        code = run("requires-static-mode", [binary, "connect-plugin-path", "list", "--plugin-location", classes], success=False).returncode
        assert code != 0

        unsigned = root / "a-unsigned.jar"
        signed = root / "z-signed.jar"
        jar(unsigned, {"fixture/Good.class": good})
        jar(signed, {"fixture/Good.class": good, "META-INF/TEST.SF": b"signature marker"})
        hashes = {path: digest(path) for path in [unsigned, signed]}
        result, _ = native("signed-refused", "sync-manifests", "--plugin-location", unsigned, "--plugin-location", signed, success=False)
        assert result.returncode != 0 and all(digest(path) == value for path, value in hashes.items())
        print("PASS runtime unknown distinction, required metadata mode and all-location signed-JAR preflight zero mutation", flush=True)
        (root / "cleanup.json").write_text(json.dumps({"passed": True, "processes_started": "synchronous javac/java only", "broker_started": False}))
    finally:
        if args.keep:
            temporary._finalizer.detach()
        else:
            temporary.cleanup()


if __name__ == "__main__":
    main()

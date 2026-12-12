"""Pure selection tests; do not compile or claim target execution."""
import importlib.util
import json
from pathlib import Path
import tempfile
import unittest
import subprocess
import sys

SCRIPT = Path(__file__).resolve().parents[1] / "scripts/verify-gss-cargo-build.py"
SPEC = importlib.util.spec_from_file_location("gss_build", SCRIPT)
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)


class CargoBuildSelection(unittest.TestCase):
    def fixture(self, directory, features=None):
        root = Path(directory).resolve()
        binary = root / "release/kafka"
        build = root / "release/build"
        records = [{"reason": "compiler-artifact", "executable": str(binary),
                    "target": {"name": "kafka", "kind": ["bin"]},
                    "features": ["native-gssapi"] if features is None else features}]
        for name in ("krb5-src", "sasl2-sys"):
            records.append({"reason": "build-script-executed", "package_id": f"path+file:///vendor/{name}#0.3.4",
                            "out_dir": str(build / (name + "-selected/out"))})
            records.append({"reason": "build-script-executed", "package_id": f"path+file:///vendor/{name}#0.3.4",
                            "out_dir": str(root / "old-cache" / name / "out")})
        records.append({"reason": "build-finished", "success": True})
        messages = root / "build.jsonl"
        messages.write_text("".join(json.dumps(record) + "\n" for record in records))
        return messages, binary, build, records

    def test_selected_build_ignores_unrelated_cached_artifacts(self):
        with tempfile.TemporaryDirectory() as directory:
            messages, binary, build, _ = self.fixture(directory)
            selected, _ = MODULE.selected_outputs(messages, binary, build)
            self.assertEqual(set(selected), {"krb5-src", "sasl2-sys"})
            self.assertTrue(all(path.is_relative_to(build) for path in selected.values()))

    def test_feature_disabled_binary_is_not_gss_evidence(self):
        with tempfile.TemporaryDirectory() as directory:
            messages, binary, build, _ = self.fixture(directory, [])
            with self.assertRaises(ValueError):
                MODULE.selected_outputs(messages, binary, build)

    def test_test_executable_cannot_be_presented_as_the_cli(self):
        with tempfile.TemporaryDirectory() as directory:
            messages, binary, build, records = self.fixture(directory)
            records[0]["target"] = {"name": "sdk_test", "kind": ["test"]}
            messages.write_text("".join(json.dumps(record) + "\n" for record in records))
            with self.assertRaises(ValueError):
                MODULE.selected_outputs(messages, binary, build)

    def test_multiple_active_target_builds_are_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            messages, binary, build, records = self.fixture(directory)
            extra = dict(records[1], out_dir=str(build / "another-mit/out"))
            records.insert(-1, extra)
            messages.write_text("".join(json.dumps(record) + "\n" for record in records))
            with self.assertRaises(ValueError):
                MODULE.selected_outputs(messages, binary, build)

    def test_registry_package_ids_are_recognized(self):
        self.assertEqual(MODULE.package_name("registry+https://index/#krb5-src@0.3.4"), "krb5-src")

    def test_failed_and_truncated_build_records_are_not_acceptance_evidence(self):
        with tempfile.TemporaryDirectory() as directory:
            messages, binary, build, records = self.fixture(directory)
            for tail in ([{"reason": "build-finished", "success": False}], []):
                messages.write_text("".join(json.dumps(record) + "\n" for record in [*records[:-1], *tail]))
                with self.assertRaises(ValueError):
                    MODULE.selected_outputs(messages, binary, build)

    def test_runner_preserves_trailing_separator_and_option_tokens(self):
        args = MODULE.parse_args(["--messages", "records", "--target", "aarch64-unknown-linux-musl",
                                  "--binary", "binary", "--proof", "proof",
                                  "--runner", "/usr/bin/env", "--"])
        self.assertEqual(args.runner, ["/usr/bin/env", "--"])

    def test_optimized_verification_cannot_skip_required_assertions(self):
        root = SCRIPT.parents[1]
        for name in ("scripts/verify-gss-source.py", "scripts/build-gss-test-tools.py",
                     "tests/fixtures/verify_gss_static.py"):
            result = subprocess.run([sys.executable, "-O", str(root / name), "--help"],
                                    capture_output=True, text=True)
            self.assertNotEqual(result.returncode, 0, name)
            self.assertIn("assertions enabled", result.stderr, name)


if __name__ == "__main__":
    unittest.main()

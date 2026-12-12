#!/usr/bin/env python3
"""Std-only Rust tool selection and Python runner tests; no Cargo/C/MIT build."""
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("gss_probe", ROOT / "tests/fixtures/verify_gss_static.py")
probe = importlib.util.module_from_spec(spec)
spec.loader.exec_module(probe)


class RunnerTests(unittest.TestCase):
    def arguments(self):
        return ["--mit-root", "MIT", "--sasl-root", "SASL", "--sasl-config", "CONFIG",
                "--binary", "BINARY", "--proof", "PROOF"]

    def test_runner_is_explicit_and_preserves_qemu_option_tokens(self):
        self.assertEqual(probe.parse_args(self.arguments()).runner, [])
        args = probe.parse_args(self.arguments() + ["--runner", "qemu-aarch64-static", "-L", "sysroot with spaces"])
        self.assertEqual(args.runner, ["qemu-aarch64-static", "-L", "sysroot with spaces"])
        separated = probe.parse_args(self.arguments() + ["--runner", "env", "--"])
        self.assertEqual(separated.runner, ["env", "--"])
        self.assertFalse(args.static_link)
        self.assertTrue(probe.parse_args(self.arguments() + ["--static"]).static_link)

    def test_actual_prefix_execution_preserves_argument_and_environment(self):
        with tempfile.TemporaryDirectory(prefix="gss-runner-config-") as directory:
            target = Path(directory) / "target probe.py"
            target.write_text("import json,os,sys\nprint(json.dumps([sys.argv[1:],os.environ['GSS_CONFIG_TEST']]))\n")
            cache = "FILE:cache space; $(unexecuted)"
            value = probe.run_target_probe([sys.executable, "-I"], target, cache,
                                           env=dict(os.environ, GSS_CONFIG_TEST="passed"))
            self.assertEqual(json.loads(value), [[cache], "passed"])

    def test_no_runner_executes_target_directly(self):
        # Python is the target executable; -V is its target argument.
        output = probe.run_target_probe([], sys.executable, "-V")
        self.assertTrue(output.startswith("Python "))


def main():
    with tempfile.TemporaryDirectory(prefix="gss-wrapper-rust-config-") as directory:
        binary = Path(directory) / "tool-env-tests"
        subprocess.run(["rustc", "+1.88.0", "--edition=2018", "--test",
                        str(ROOT / "tests/fixtures/gss_build_tool_env.rs"), "-o", str(binary)],
                       check=True)
        subprocess.run([str(binary)], check=True)
    suite = unittest.defaultTestLoader.loadTestsFromTestCase(RunnerTests)
    result = unittest.TextTestRunner(verbosity=2).run(suite)
    if not result.wasSuccessful():
        raise SystemExit(1)


if __name__ == "__main__":
    main()

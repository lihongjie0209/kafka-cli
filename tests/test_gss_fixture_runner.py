"""Pure argv contracts; no broker, KDC, QEMU, environment edits or subprocesses."""
import importlib.util
from pathlib import Path
import unittest


SOURCE = Path(__file__).parent / "fixtures" / "verify_gssapi_native.py"
SPEC = importlib.util.spec_from_file_location("gss_fixture", SOURCE)
FIXTURE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(FIXTURE)
REQUIRED = ["--binary", "/tmp/kafka", "--kafka-home", "/host/kafka", "--mit-prefix", "/host/mit"]


class RunnerArguments(unittest.TestCase):
    def test_default_prefix_keeps_original_argv(self):
        args = FIXTURE.parse_args(REQUIRED)
        command = [Path("/tmp/kafka"), "--output", "json"]
        self.assertEqual(FIXTURE.runner_command(command, args.runner, {"/tmp/kafka"}),
                         ["/tmp/kafka", "--output", "json"])
        self.assertEqual(command[0], Path("/tmp/kafka"))

    def test_remainder_retains_bare_separator_and_literal_tokens(self):
        prefix = ["/path with space/qemu-aarch64", "-L", "/sysroot with space", "--", "literal $(no-shell)"]
        args = FIXTURE.parse_args([*REQUIRED, "--runner", *prefix])
        self.assertEqual(args.runner, prefix)
        self.assertEqual(FIXTURE.runner_command(["/tmp/kafka", "a b"], args.runner, {"/tmp/kafka"}),
                         prefix + ["/tmp/kafka", "a b"])
        self.assertEqual(args.runner, prefix)

    def test_all_three_target_types_are_prefixed(self):
        targets = {"/tmp/kafka", "/tmp/root probe", "/tmp/sdk probe"}
        for executable in targets:
            with self.subTest(executable=executable):
                self.assertEqual(FIXTURE.runner_command([executable, "--flag"], ["qemu", "--"], targets),
                                 ["qemu", "--", executable, "--flag"])

    def test_host_java_and_mit_tools_are_never_prefixed(self):
        targets = {"/tmp/kafka", "/tmp/root probe", "/tmp/sdk probe"}
        for executable in ("java", "/host/krb5kdc", "/host/kadmin.local", "/host/kdb5_util"):
            self.assertEqual(FIXTURE.runner_command([executable, "value"], ["qemu", "--"], targets),
                             [executable, "value"])


if __name__ == "__main__":
    unittest.main()

"""Exact-one contracts; no linking, target execution or build required."""
import importlib.util
from pathlib import Path
import unittest


SOURCE = Path(__file__).parent / "fixtures" / "verify_gss_static.py"
SPEC = importlib.util.spec_from_file_location("gss_static", SOURCE)
FIXTURE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(FIXTURE)
SYMBOL = "gss_init_sec_context"


class ExactOneSymbol(unittest.TestCase):
    def test_one_global_definition(self):
        FIXTURE.require_single_definition("00001234 T " + SYMBOL + "\n", SYMBOL, "binary")

    def test_one_local_definition_keeps_existing_behavior(self):
        FIXTURE.require_single_definition("00001234 t " + SYMBOL + "\n", SYMBOL, "binary")

    def test_stripped_zero_definitions_is_failure(self):
        with self.assertRaisesRegex(AssertionError, "observed 0.*retain the ELF symbol table"):
            FIXTURE.require_single_definition("", SYMBOL, "binary")

    def test_two_addresses_is_failure(self):
        with self.assertRaisesRegex(AssertionError, "observed 2"):
            FIXTURE.require_single_definition(f"00001234 T {SYMBOL}\n00005678 t {SYMBOL}\n", SYMBOL, "binary")

    def test_duplicate_same_address_is_still_failure(self):
        with self.assertRaisesRegex(AssertionError, "observed 2"):
            FIXTURE.require_single_definition(f"00001234 T {SYMBOL}\n00001234 t {SYMBOL}\n", SYMBOL, "binary")

    def test_suffix_or_longer_name_does_not_count(self):
        with self.assertRaisesRegex(AssertionError, "observed 0"):
            FIXTURE.require_single_definition(f"00001234 t {SYMBOL}.isra.0\n00005678 T prefix_{SYMBOL}_other\n", SYMBOL, "binary")


if __name__ == "__main__":
    unittest.main()

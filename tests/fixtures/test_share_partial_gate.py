"""Synthetic framing tests; actual integration evidence comes from real brokers."""
import importlib.util
from pathlib import Path
import struct
import unittest

spec = importlib.util.spec_from_file_location("partial_fixture", Path(__file__).parents[2] / "scripts" / "test-share-partial.py")
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)
TOPIC = bytes(range(16))


def response(parts, correlation=7):
    blocks = []
    for partition, records in parts:
        raw = struct.pack(">ih", partition, 0) + b"\0" + struct.pack(">h", 0) + b"\0" + struct.pack(">ii", 1, 0) + b"\0"
        raw += module.compact_size(len(records) + 1) + records
        raw += (b"\2" + struct.pack(">qqh", 0, 0, 1) + b"\0") if records else b"\1"
        blocks.append(raw + b"\0")
    prefix = struct.pack(">i", correlation) + b"\0" + struct.pack(">ih", 0, 0) + b"\0" + struct.pack(">i", 30000)
    topics = b"\2" + TOPIC + module.compact_size(len(blocks) + 1) + b"".join(blocks) + b"\0"
    return prefix + topics + b"\1\0"  # no endpoints, no top-level tags


def records(data):
    return {part[0]: part[3] for _, parts, _ in module.fetch_parts(data, 1)[1] for part in parts if part[4]}


def transform(gate, data, broker=1, version=1, epoch=None, connection=1, member="member", group="fixture-group"):
    if epoch is None:
        epoch = gate.sessions.get(broker, {}).get("epoch", -1) + 1
    def string(value):
        data = value.encode()
        return module.compact_size(len(data) + 1) + data
    request = struct.pack(">hhi", 78, version, 7) + bytes(3)
    request += string(group) + string(member) + struct.pack(">i", epoch)
    return gate.transform(data, 78, version, broker, (connection, request))


class PartialGateTest(unittest.TestCase):
    def test_p1_then_p2_cannot_escape_before_real_p0_acquisition(self):
        gate = module.FetchBarrier()
        self.assertEqual(records(transform(gate, response([(1, b"real-p1")]))), {})
        p2 = response([(2, b"real-p2")])
        self.assertEqual(transform(gate, p2, broker=2), p2)
        self.assertFalse(gate.opened.is_set())
        output = transform(gate, response([(0, b"real-p0"), (1, b"")], correlation=9))
        self.assertEqual(records(output), {0: b"real-p0", 1: b"real-p1"})
        self.assertEqual(struct.unpack_from(">i", output)[0], 9)
        self.assertTrue(gate.opened.is_set())
        actual_blocks = {part[0]: part[5] for _, parts, _ in module.fetch_parts(output, 1)[1] for part in parts}
        for partition in (0, 1):
            self.assertEqual(module.hashlib.sha256(actual_blocks[partition]).hexdigest(), gate.emitted[partition])
        self.assertFalse(gate.held)

    def test_p0_p1_wait_for_real_p2_and_use_later_broker1_response(self):
        gate = module.FetchBarrier()
        output = transform(gate, response([(0, b"real-p0"), (1, b"real-p1")]), version=2)
        self.assertEqual(records(output), {})
        transform(gate, response([(2, b"real-p2")]), broker=2)
        self.assertFalse(gate.opened.is_set())
        output = transform(gate, response([(0, b""), (1, b"")]), version=2)
        self.assertEqual(records(output), {0: b"real-p0", 1: b"real-p1"})
        self.assertTrue(gate.opened.is_set())

    def test_expired_and_malformed_gates_fail_instead_of_inventing_data(self):
        gate = module.FetchBarrier()
        transform(gate, response([(1, b"real-p1")]))
        gate.started -= 11
        with self.assertRaisesRegex(AssertionError, "expired"):
            transform(gate, response([(0, b"")]))
        self.assertFalse(gate.opened.is_set())
        with self.assertRaises(AssertionError):
            module.fetch_parts(response([(0, b"real-p0")])[:19], 1)
        with self.assertRaises(AssertionError):
            module.fetch_parts(response([]), 99)

    def test_session_and_error_guards_clear_staged_acquisitions(self):
        for kind in ["reset", "reconnect", "member", "final", "top", "partition", "duplicate"]:
            with self.subTest(kind=kind):
                gate = module.FetchBarrier()
                transform(gate, response([(1, b"real-p1")]))
                data = response([(0, b"")])
                kwargs = {}
                if kind == "reset": kwargs["epoch"] = 0
                if kind == "reconnect": kwargs["connection"] = 2
                if kind == "member": kwargs["member"] = "different"
                if kind == "final": kwargs["epoch"] = -1
                if kind == "top":
                    data = data[:9] + struct.pack(">h", 42) + data[11:]
                if kind == "partition":
                    raw = module.fetch_parts(data, 1)[1][0][1][0][5]
                    start = data.index(raw)
                    data = data[:start + 4] + struct.pack(">h", 5) + data[start + 6:]
                if kind == "duplicate":
                    data = response([(0, b""), (0, b"")])
                with self.assertRaises(AssertionError):
                    transform(gate, data, **kwargs)
                self.assertFalse(gate.held)
                self.assertIsNotNone(gate.error)

    def test_final_epoch_after_delivery_has_no_replayable_cache(self):
        gate = module.FetchBarrier()
        transform(gate, response([(2, b"real-p2")]), broker=2)
        transform(gate, response([(0, b"real-p0"), (1, b"real-p1")]))
        closed = response([])
        self.assertEqual(transform(gate, closed, epoch=-1), closed)
        self.assertFalse(gate.held)
        self.assertTrue(gate.sessions[1]["closed"])

    def test_fault_ack_requires_p0_in_the_same_request(self):
        gate = module.FetchBarrier()
        gate.seen = {0, 1, 2}
        gate.opened.set()
        header = struct.pack(">hhi", 79, 2, 7) + b"\0\0\0"
        # Empty group/member strings, epoch, renew flag, one topic/partition/range.
        body = b"\1\1" + struct.pack(">i", 1) + b"\0\2" + TOPIC + b"\2"
        body += struct.pack(">i", 1) + b"\2" + struct.pack(">qq", 0, 0) + b"\2\1\0\0\0\0"
        with self.assertRaisesRegex(AssertionError, "fault must share an ACK with p0"):
            module.AckTrace(gate).transform(header + body, 79, 2)


if __name__ == "__main__":
    unittest.main()

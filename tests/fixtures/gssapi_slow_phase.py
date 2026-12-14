"""Finite real TCP KDC gate, no credential payload logging or shell helper."""
import select
import socket
import threading
import time


class Gate:
    def __init__(self, target, control):
        self.target, self.control = target, control
        self.listener = socket.socket()
        self.listener.bind(("127.0.0.1", 0))
        self.listener.listen()
        self.listener.settimeout(0.1)
        self.port = self.listener.getsockname()[1]
        self.stop = threading.Event()
        self.threads = []
        self.errors = []
        self.connections = 0
        self.thread = threading.Thread(target=self.accept)
        self.thread.start()

    def accept(self):
        while not self.stop.is_set():
            try:
                client, _ = self.listener.accept()
            except socket.timeout:
                continue
            except OSError:
                if not self.stop.is_set():
                    self.errors.append("accept")
                break
            self.connections += 1
            worker = threading.Thread(target=self.forward, args=(client, self.connections == 1))
            self.threads.append(worker)
            worker.start()

    def forward(self, client, held):
        try:
            with client:
                client.settimeout(3)
                if held:
                    # Read a complete length-prefixed request, bounded and never logged.
                    def read_exact(count):
                        data = bytearray()
                        while len(data) < count:
                            chunk = client.recv(count - len(data))
                            if not chunk:
                                raise EOFError()
                            data.extend(chunk)
                        return data
                    header = read_exact(4)
                    size = int.from_bytes(header, "big")
                    if not 0 < size <= 1024 * 1024:
                        raise ValueError()
                    request = header + read_exact(size)
                    self.control.with_suffix(".entered").write_text("entered")
                    limit = time.monotonic() + 6
                    while not self.control.with_suffix(".release").exists():
                        if self.stop.wait(0.005) or time.monotonic() >= limit:
                            raise TimeoutError()
                with socket.create_connection(self.target, timeout=3) as upstream:
                    upstream.settimeout(3)
                    if held:
                        upstream.sendall(request)
                        request[:] = b"\0" * len(request)
                        self.control.with_suffix(".forwarded").write_text("forwarded")
                    limit = time.monotonic() + 12
                    while not self.stop.is_set():
                        if time.monotonic() >= limit:
                            raise TimeoutError()
                        ready, _, _ = select.select([client, upstream], [], [], 0.1)
                        for source in ready:
                            data = source.recv(65536)
                            if not data:
                                return
                            (upstream if source is client else client).sendall(data)
        except Exception as error:
            if not self.stop.is_set():
                self.errors.append(type(error).__name__)

    def close(self):
        self.stop.set()
        self.listener.close()
        self.thread.join(2)
        for worker in self.threads:
            worker.join(4)
        if self.thread.is_alive() or any(worker.is_alive() for worker in self.threads):
            raise AssertionError("owned gate thread did not exit")


def run_phase(root, kdc_port, probe, run):
    results = []
    for mode in ("deadline", "cancel"):
        control = root / ("slow-" + mode)
        gate = Gate(("127.0.0.1", kdc_port), control)
        try:
            profile = root / ("slow-" + mode + ".conf")
            profile.write_text((root / "krb5.conf").read_text().replace(
                f"kdc = 127.0.0.1:{kdc_port}", f"kdc = 127.0.0.1:{gate.port}"))
            profile.chmod(0o600)
            audit = root / "kdc-events.log"
            offset = audit.stat().st_size
            output = run("slow-" + mode, [probe, root / "alice-native.properties", "--slow-kdc-" + mode, control],
                         timeout=20, extra_env={"KRB5_CONFIG": str(profile)})
            if "GSS_SLOW_CALLER_RETURNED" not in output or "GSS_SLOW_WORKER_RECOVERED_AND_EXITED" not in output:
                raise AssertionError("actual root slow-call proof missing")
            with audit.open("rb") as log:
                log.seek(offset)
                issues = sum("AS_REQ" in line and "ISSUE:" in line for line in log.read().decode().splitlines())
            if issues != 2:
                raise AssertionError("expected exactly late plus fresh AS issues; cancelled queue must not acquire")
            results.append({"mode": mode, "as_issues": issues, "connections": gate.connections})
        finally:
            gate.close()
        if gate.errors:
            raise AssertionError("owned KDC gate errors: " + ",".join(gate.errors))
    return results

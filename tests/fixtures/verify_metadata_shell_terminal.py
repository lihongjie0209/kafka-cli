#!/usr/bin/env python3
"""Bounded real-PTY history/editing oracle; Java is used only in this fixture."""
import argparse
import base64
import errno
import fcntl
import hashlib
import json
import os
from pathlib import Path
import pty
import re
import select
import signal
import struct
import tempfile
import termios
import time

ANSI = re.compile(rb"\x1b\[[0-?]*[ -/]*[@-~]|\x1b[()][A-Z0-9]|\x1b[=>]|\x1b\][^\x07]*(?:\x07)")


def clean(data):
    return ANSI.sub(b"", data).replace(b"\r", b"").decode("utf-8", "replace")


def session(command, root, label, exercise=True, end_with_eof=False):
    pid, master = pty.fork()
    if pid == 0:
        environment = {**os.environ, "TERM": "xterm", "HOME": str(root), "LC_ALL": "C.UTF-8"}
        if label.startswith("native"):
            environment.update({"PATH": "", "JAVA_HOME": "", "PYTHONHOME": ""})
        os.execvpe(str(command[0]), list(map(str, command)), environment)
    fcntl.ioctl(master, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 100, 0, 0))
    original_termios = termios.tcgetattr(master)[:4]
    transcript = bytearray()

    def until_prompt():
        deadline, chunk = time.monotonic() + 15, bytearray()
        while time.monotonic() < deadline:
            # Native editing redraws the prompt on each key. A command is done
            # only after a real newline followed by the next input prompt.
            if chunk.rfind(b"\n") >= 0 and chunk.rfind(b">> ") > chunk.rfind(b"\n"):
                return bytes(chunk)
            if select.select([master], [], [], 0.1)[0]:
                try:
                    data = os.read(master, 65536)
                except OSError as error:
                    if error.errno == errno.EIO:
                        break
                    raise
                if not data:
                    break
                chunk.extend(data)
                transcript.extend(data)
                if b"\x1b[6n" in data:
                    os.write(master, b"\x1b[1;1R")
                assert len(transcript) < 1024 * 1024, "terminal output exceeded 1 MiB"
        raise AssertionError((label, "prompt timeout/early exit", clean(chunk)))

    outputs = []
    try:
        until_prompt()
        actions = [("pwd", b"pwd"), ("duplicate-pwd", b"pwd"),
                   ("history", b"history"), ("up-repeats-history", b"\x1bOA"),
                   ("last-two", b"history 2"), ("negative", b"history -1"),
                   ("man-cd", b"man cd"),
                   ("left-delete-edit", b"pwX\x1bOD\x1b[3~d"),
                   ("home-end-edit", b"wd\x01p\x05"),
                   ("tab-command", b"pw\t"),
                   ("unicode-completion", "cat\u3000/image/fea\tmetadataVersion".encode()),
                   ("unicode-backspace", "cat /image/features/metadataVersion\U0001f642".encode() + b"\x7f")]
        if not exercise:
            actions = []
        for name, keys in actions:
            os.write(master, keys + b"\r")
            output = clean(until_prompt())
            entries = re.findall(r"(?m)^\s*(\d+)  (.*)$", output)
            outputs.append({"action": name, "keys_hex": keys.hex(), "history_entries": entries, "output": output})
        if exercise:
            os.write(master, b"not-a-command\x03")
            interrupted = clean(until_prompt())
            assert "^C" in interrupted, interrupted
            outputs.append({"action": "ctrl-c", "keys_hex": b"not-a-command\x03".hex(), "history_entries": [], "output": interrupted})
            os.write(master, b"history 2\r")
            output = clean(until_prompt())
            entries = re.findall(r"(?m)^\s*(\d+)  (.*)$", output)
            assert entries and all("not-a-command" not in entry[1] for entry in entries), output
            outputs.append({"action": "history-after-interrupt", "keys_hex": b"history 2".hex(), "history_entries": entries, "output": output})
        os.write(master, b"\x04" if end_with_eof else b"exit\r")
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            ended, status = os.waitpid(pid, os.WNOHANG)
            if ended:
                pid = 0
                assert os.waitstatus_to_exitcode(status) == 0, (label, status)
                break
            time.sleep(0.05)
        assert pid == 0, "shell did not exit within five seconds"
        assert termios.tcgetattr(master)[:4] == original_termios, "shell failed to restore terminal modes"
        return outputs
    finally:
        (root / (label + "-terminal.raw")).write_bytes(transcript)
        (root / (label + "-terminal.txt")).write_text(clean(transcript))
        os.close(master)
        if pid:
            os.kill(pid, signal.SIGTERM)
            for _ in range(30):
                if os.waitpid(pid, os.WNOHANG)[0]:
                    break
                time.sleep(0.1)
            else:
                os.kill(pid, signal.SIGKILL)
                os.waitpid(pid, 0)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kafka-home", type=Path, required=True)
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--export-corpus", type=Path)
    args = parser.parse_args()
    root = Path(tempfile.mkdtemp(prefix="metadata-shell-terminal-"))
    corpus = json.loads(Path(__file__).with_name("metadata_shell_44_official_corpus.json").read_text())
    snapshot = root / "snapshot.checkpoint"
    snapshot.write_bytes(base64.b64decode(corpus["snapshot_base64"]))
    logging = root / "log4j2.properties"
    logging.write_text("status=OFF\nname=ShellTerminalOracle\nrootLogger.level=OFF\n")
    java = ["java", "-Xms16m", "-Xmx128m", "-XX:ActiveProcessorCount=2", "-Duser.home=" + str(root),
            "-Dlog4j2.configurationFile=" + str(logging), "-cp", str(args.kafka_home.resolve() / "libs" / "*"),
            "org.apache.kafka.shell.MetadataShell", "--snapshot", snapshot]
    oracle = session(java, root, "java")
    assert oracle[2]["history_entries"] == [("0", "pwd"), ("1", "history")], oracle[2]
    assert oracle[3]["history_entries"] == oracle[2]["history_entries"], oracle[3]
    for action in oracle[7:10]:
        assert "/\n" in action["output"] and "invalid choice" not in action["output"], action
    for action in oracle[10:12]:
        assert "Optional[4.4-IV2]" in action["output"], action
    session(java, root, "java-eof", exercise=False, end_with_eof=True)
    if args.binary:
        native = session([args.binary.resolve(), "metadata-shell", "--snapshot", snapshot], root, "native")
        assert len(native) == len(oracle) == 14, "terminal action matrix incomplete"
        for actual, expected in zip(native, oracle):
            assert actual["history_entries"] == expected["history_entries"], (actual, expected)
        assert "cd: Set the current working directory." in native[6]["output"]
        for action in native[7:10]:
            assert "/\n" in action["output"] and "unknown metadata" not in action["output"], action
        for action in native[10:12]:
            assert "Optional[4.4-IV2]" in action["output"], action
        session([args.binary.resolve(), "metadata-shell", "--snapshot", snapshot], root, "native-eof", exercise=False, end_with_eof=True)
    if args.export_corpus:
        artifacts = {name: hashlib.sha256((args.kafka_home / "libs" / name).read_bytes()).hexdigest()
                     for name in ["kafka-shell-4.4.0.jar", "kafka-metadata-4.4.0.jar"]}
        args.export_corpus.write_text(json.dumps({"oracle": "actual Kafka 4.4.0 JLine shell on a PTY",
            "source_kind": "official-executable-oracle", "oracle_artifacts": artifacts,
            "exit_and_eof_restore_verified": True, "actions": oracle}, indent=2) + "\n")
    print("PASS real-PTY shell history/editing; evidence directory:", root)


if __name__ == "__main__":
    main()

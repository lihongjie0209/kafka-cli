#!/usr/bin/env python3
"""Finite Windows public-JDK/Kafka facts; no Rust build or environment changes."""
import argparse
import base64
import hashlib
import json
from pathlib import Path
import subprocess


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def windows(path):
    return subprocess.check_output(["wslpath", "-w", str(path.resolve())], text=True).strip()


def corpus():
    # Explicit platform-distinguishing mapping, extension, malformed, ambiguity,
    # ISO-2022/EUC and record-reset boundaries, plus a bounded deterministic tail.
    cases = [b"", b"ASCII", b"ASCII\x0e\x0f"]
    payloads = [bytes.fromhex(value) for value in [
        "8160", "8161", "817c", "8191", "8192", "81ca", "8740", "8754",
        "8790", "ed40", "ed80", "eeef", "fa40", "fa5c", "fb40", "fc4b",
        "a4a2", "a4a2a4a4", "82a082a2", "8ea68ea8", "8fa2af", "1b24422422",
        "1b284241", "80", "81", "817f", "81ff", "ed", "fa", "fcfc", "ff",
        "8f", "1b", "1b24", "1b2442", "1b2849a6", "a4a21b24422422",
    ]]
    for payload in payloads:
        for prefix in [b"", b"ASCII", b"\x0e\x0f"]:
            cases.append(prefix + payload)
    for first in [0x81, 0x87, 0xed, 0xee, 0xfa, 0xfb, 0xfc]:
        for last in [0x00, 0x3f, 0x40, 0x5b, 0x60, 0x7e, 0x7f, 0x80, 0x9f, 0xfc, 0xfd, 0xff]:
            cases.extend([bytes([first, last]), bytes([first, last, 0x41])])
    seed = 0x15abcafe
    for length in range(1, 9):
        for _ in range(12):
            value = bytearray()
            for _ in range(length):
                seed = (1664525 * seed + 1013904223) & 0xffffffff
                value.append(seed >> 24)
            cases.append(bytes(value))
    # Deliberate repeated records verify independent decoder selection.
    cases.extend([bytes.fromhex("8160"), bytes.fromhex("a4a2a4a4"), b"ASCII", bytes.fromhex("8160")])
    return cases


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--java", type=Path, required=True)
    parser.add_argument("--kafka-jar", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    source = Path(__file__).resolve().parent
    java = str(args.java.resolve())
    choice = source / "JisAutoDetectChoiceOracle.java"
    kafka = source / "ConsoleDeserializerOracle.java"
    metadata = subprocess.check_output([java, windows(choice), "--metadata"], text=True)
    properties = dict(line.split("=", 1) for line in metadata.splitlines())
    assert properties["os.name"].startswith("Windows"), "must execute the actual Windows JDK"
    cases = corpus()
    encoded = [base64.b64encode(value).decode() for value in cases]
    detected = subprocess.check_output([java, windows(choice)], input="\n".join(encoded) + "\n", text=True).splitlines()
    requests = "".join(f"StringDeserializer\tx-JISAutoDetect\t{value}\tvalue\n" for value in encoded)
    decoded = subprocess.check_output([java, "--class-path", windows(args.kafka_jar), windows(kafka)], input=requests, text=True).splitlines()
    assert len(detected) == len(decoded) == len(cases)
    rows = ["# input_hex\tdetected_charset\tauto_utf16be_hex\tshift_jis_utf16be_hex\twindows_31j_utf16be_hex\tkafka_utf8_base64"]
    choices = {}
    different = 0
    for value, fact, kafka_value in zip(cases, detected, decoded):
        selected, auto, shift, windows_value = fact.split("\t")
        assert kafka_value != "ERROR"
        assert bytes.fromhex(auto).decode("utf-16-be").encode() == base64.b64decode(kafka_value)
        choices[selected] = choices.get(selected, 0) + 1
        different += shift != windows_value
        rows.append(f"{value.hex()}\t{fact}\t{kafka_value}")
    assert choices.get("windows-31j", 0) > 0 and different > 0
    args.output.mkdir(parents=True, exist_ok=True)
    facts = args.output / "facts.tsv"
    facts.write_text("\n".join(rows) + "\n")
    manifest = {"jdk": properties, "kafka_jar": args.kafka_jar.name,
                "kafka_jar_sha256": sha(args.kafka_jar), "choice_source_sha256": sha(choice),
                "kafka_source_sha256": sha(kafka), "generator_sha256": sha(Path(__file__)),
                "facts_sha256": sha(facts), "cases": len(cases), "detected": choices,
                "shift_jis_windows_31j_different_cases": different,
                "scope": "Windows Java facts only; Rust Windows binary not executed"}
    (args.output / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
    print(json.dumps(manifest, indent=2))


if __name__ == "__main__":
    main()

"""Static delivery-input checks, not a Docker build or a cross-target run."""
from pathlib import Path
import shlex
import tomllib
import unittest

ROOT = Path(__file__).resolve().parents[1]


class DeliveryInputs(unittest.TestCase):
    def test_docker_copies_all_local_patches_and_implicit_build_script(self):
        paths = []
        docker = (ROOT / "Dockerfile.release").read_text()
        for line in docker.splitlines():
            if line.startswith("COPY ") and not line.startswith("COPY --from="):
                paths.extend(ROOT / item for item in shlex.split(line)[1:-1])
        self.assertTrue(paths)
        self.assertTrue(all(path.exists() for path in paths))
        manifest = tomllib.loads((ROOT / "Cargo.toml").read_text())
        needed = [ROOT / "build.rs", ROOT / "src/lib.rs", ROOT / "src/main.rs"]
        needed.extend(ROOT / patch["path"] / "Cargo.toml"
                      for patch in manifest["patch"]["crates-io"].values())
        needed.extend(ROOT / example["path"] for example in manifest.get("example", []))
        for path in needed:
            self.assertTrue(any(path == copied or path.is_relative_to(copied)
                                for copied in paths), path.name)
        self.assertNotIn("COPY . ", docker)

    def test_docker_preserves_generated_package_licenses_and_no_runtime_python(self):
        builder, runtime = (ROOT / "Dockerfile.release").read_text().split("FROM debian:", 1)
        self.assertIn("scripts/package-native.py binary", builder)
        self.assertIn("--features bundled,native-gssapi", builder)
        self.assertIn("COPY --from=builder /image/ /opt/kafka-cli/", runtime)
        self.assertNotIn("python3", runtime)

    def test_release_build_archive_and_source_verification_request_native_gss(self):
        release = (ROOT / ".github/workflows/release.yml").read_text()
        feature_flags = [line.strip().split("--features", 1)[1].split()[0]
                         for line in release.splitlines() if "--features" in line]
        self.assertEqual(len(feature_flags), 4)
        self.assertTrue(all(value == "bundled,native-gssapi" for value in feature_flags))
        self.assertIn("scripts/verify-gss-cargo-build.py", release)

    def test_cross_gss_acceptance_uses_real_clients_not_only_help(self):
        workflow = (ROOT / ".github/workflows/ci.yml").read_text()
        cross = workflow.split("  musl-gssapi-runtime:", 1)[1].split("  native-oauth-broker-integration:", 1)[0]
        self.assertIn("needs: [musl-release, native-gssapi-integration]", cross)
        self.assertIn("qemu-aarch64-static", cross)
        for flag in ("--full-routes", "--file-cache-only", "--renew-cache-only", "--slow-kdc-only"):
            self.assertIn(flag, cross)
        self.assertIn("--runner", cross)
        self.assertIn("release/examples/gssapi_acceptance_probe", cross)
        self.assertIn("gss-host-kdc-tools", cross)

    def test_msrv_checks_all_four_feature_modes_without_updating_the_lock(self):
        workflow = (ROOT / ".github/workflows/ci.yml").read_text()
        msrv = workflow.split("  msrv-check:", 1)[1].split("  bundled-release:", 1)[0]
        self.assertIn("dtolnay/rust-toolchain@1.88", msrv)
        self.assertIn("mode: [default, native-gssapi, bundled, 'bundled,native-gssapi']", msrv)
        self.assertIn('cargo check --locked "${features[@]}" --lib --bin kafka', msrv)

    def test_zig_release_paths_preserve_symbols_for_strict_gss_proof(self):
        for name in ("ci.yml", "release.yml", "gss-diagnostics.yml"):
            workflow = (ROOT / ".github/workflows" / name).read_text()
            self.assertIn("CARGO_PROFILE_RELEASE_STRIP: none", workflow, name)


if __name__ == "__main__":
    unittest.main()

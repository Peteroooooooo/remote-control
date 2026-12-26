#!/usr/bin/env python3
"""Offline regression tests for the actual Actions steps. Requires PyYAML, Bash, Node, jq and Git."""

import hashlib
import json
import os
from pathlib import Path
import plistlib
import runpy
import shutil
import subprocess
import sys
import tempfile
import unittest

import yaml

HERE = Path(__file__).resolve().parent


def workflow(name):
    return yaml.load((HERE.parent / "workflows" / name).read_text(), Loader=yaml.BaseLoader)


CLIENT = workflow("release.yml")["jobs"]
RELAY = workflow("rc-relay-docker.yml")
CI = workflow("rcy-ci.yml")["jobs"]


def step(job, name):
    return next(s for s in job["steps"] if name in (s.get("name"), s.get("id")))


class ReleaseTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.dist = self.root / "release-dist"
        self.dist.mkdir()
        scripts = self.root / ".github/scripts"
        scripts.mkdir(parents=True)
        shutil.copy(HERE / "publish-release.mjs", scripts)
        self.output = self.root / "outputs"
        self.set_version("1.4.0-rc.1")

    def set_version(self, version):
        self.version = version
        (self.root / "Cargo.toml").write_text(f'[workspace.package]\nversion = "{version}"\n')
        (self.root / "CHANGELOG.md").write_text(f"# Changes\n\n## v{version}\n- 本次更新\n\n## v1.3.7\n- Previous\n")

    def execute(self, job, name, *, fail=False, prefix="", **env):
        config = step(job, name)
        cmd = [sys.executable, "-c"] if config.get("shell") == "python" else ["bash", "-eo", "pipefail", "-c"]
        self.output.write_text("")
        result = subprocess.run(
            [*cmd, prefix + config["run"]],
            cwd=self.root / config.get("working-directory", ".").lstrip("/"),
            env={"PATH": os.environ["PATH"], "LANG": "C.UTF-8", "GITHUB_OUTPUT": str(self.output),
                 "GITHUB_REPOSITORY": "owner/rcY", **env},
            text=True, capture_output=True,
        )
        self.assertEqual(result.returncode != 0, fail, f"{name}: {result.stdout}{result.stderr}")
        return result.stdout

    def outputs(self):
        return dict(line.split("=", 1) for line in self.output.read_text().splitlines())

    def plan(self, tag="", target="auto", fail=False):
        self.execute(CLIENT["plan"], "detect", TAG=tag, TARGET=target, fail=fail)
        return self.outputs()

    def test_jobs_and_rehearsal_guards(self):
        self.assertNotIn("needs.plan.outputs.tag", CLIENT["prepare"]["if"])
        self.assertIn("needs.plan.outputs.tag != ''", CLIENT["publish"]["if"])
        self.assertIn("needs.prepare.result == 'success'", CLIENT["publish"]["if"])
        self.assertEqual(step(CLIENT["publish"], "Publish GitHub Release")["with"]["tag_name"],
                         "${{ needs.plan.outputs.tag }}")
        self.assertIn("manifest_tag", step(CLIENT["prepare"], "Generate GitHub update manifest")["env"]["TAG"])
        self.assertNotIn("if", step(CLIENT["android"], "sign"))
        self.execute(CLIENT["android"], "Check Android signing configuration", READY="false", fail=True)
        self.execute(CLIENT["android"], "Check Android signing configuration", READY="true")
        steps = CLIENT["android"]["steps"]
        gate = step(CLIENT["android"], "Check Android signing configuration")
        self.assertNotIn("continue-on-error", gate)
        self.assertLess(steps.index(step(CLIENT["android"], "Build and validate ARM64 APK")), steps.index(gate))
        self.assertLess(steps.index(gate), steps.index(step(CLIENT["android"], "sign")))
        self.assertIn(":app:assembleDebug", str(CI["android"]))
        self.assertNotIn("ANDROID_KEYSTORE", str(CI["android"]))

    def test_android_elf_requires_aligned_loads_in_both_apks(self):
        check = runpy.run_path(str(HERE / "verify-android-elf.py"))["check_segments"]
        aligned = "  LOAD 0x001000 0x005000 0x0 0x200 0x200 R E 0x4000\n"
        self.assertEqual(check(aligned + aligned.replace("0x4000", "0x10000")), 2)
        for broken in ("", "  NOTE 0x1", aligned + aligned.replace("0x4000", "0x1000"),
                       aligned.replace("0x005000", "0x006000")):
            with self.assertRaises(ValueError):
                check(broken)
        for android in (CI["android"], CLIENT["android"]):
            self.assertIn("verify-android-elf.py", str(android["steps"]))

    def test_plans(self):
        for target in ("auto", "rcy", "pc", "android", "macos", "linux", "ios", "all"):
            with self.subTest(target=target):
                plan = self.plan(target=target)
                self.assertEqual(plan["tag"], "")
                selected = {key[6:] for key, value in plan.items() if key.startswith("build_") and value == "true"}
                if target == "all":
                    self.assertEqual(selected, {"windows", "android", "macos", "linux", "ios"})
                elif target in ("rcy", "auto"):
                    self.assertEqual(selected, {"windows", "android", "macos"})
                    self.assertNotIn("x86_64", plan["macos_targets"])
                else:
                    self.plan(f"v{self.version}", target, fail=True)
                    self.assertEqual(selected, {"windows" if target == "pc" else target})
                    self.assertEqual(plan["manifest_tag"], f"{target}-v{self.version}")
                    self.assertEqual(self.plan(plan["manifest_tag"]), {**plan, "tag": plan["manifest_tag"]})
        for bad in ("v1.4.0", "relay-v1.4.0-rc.1", "bogus"):
            self.plan(bad, fail=True)
        self.plan("android-v1.4.0-rc.1", "macos", fail=True)
        self.set_version("1.4.0-rc.99")
        self.plan(fail=True)

    def test_workspace_changelog_and_tag(self):
        for name in ("Cargo.toml", "CHANGELOG.md"):
            shutil.copy(HERE.parents[1] / name, self.root)
        plan = self.plan()
        self.assertEqual(plan["manifest_tag"], "v" + plan["version"])
        self.assertEqual(self.plan(plan["manifest_tag"])["tag"], plan["manifest_tag"])
        self.execute(CLIENT["prepare"], "Prepare release notes", VERSION=plan["version"])
        self.assertTrue((self.root / "release-notes.md").read_text().strip())

    def test_verify_publication_rejects_tampering_after_rehearsal(self):
        self.check_bundle(self.make_android_bundle("", 100400001))
        self.execute(CLIENT["prepare"], "Prepare release notes", VERSION=self.version)
        self.execute(CLIENT["publish"], "Verify prepared release")
        (self.dist / "remote-control.apk").write_bytes(b"substituted")
        self.execute(CLIENT["publish"], "Verify prepared release", fail=True)

    def make_android_bundle(self, tag, code):
        plan = self.plan(tag)
        dist = self.dist
        for name in ("remote-control.exe", "remote-control-macos-arm64.zip", "remote-control.apk"):
            (dist / name).write_bytes(b"fixture for " + name.encode())
        tag = plan["manifest_tag"]
        self.execute(CLIENT["prepare"], "Generate GitHub update manifest", TAG=tag, GITHUB_REPO="owner/rcY",
                     EXE_PATH="release-dist/remote-control.exe", APK_PATH="release-dist/remote-control.apk",
                     OUT_MANIFEST="release-dist/latest.json", UPDATE_SIGNING_KEY="")
        return dict(VERSION=self.version, TAG=tag, WINDOWS="true", ANDROID="true", MACOS="true",
                    MACOS_INTEL="false", LINUX="false", IOS="false", APK_CODE=str(code),
                    APK_SHA256=hashlib.sha256((dist / "remote-control.apk").read_bytes()).hexdigest())

    def check_bundle(self, env, fail=False):
        self.execute(CLIENT["prepare"], "Check release assets and generate checksums", fail=fail, **env)

    def test_signed_apk_metadata_rehearsal(self):
        env = self.make_android_bundle("", 100400001)
        self.check_bundle(env)
        self.execute(CLIENT["prepare"], "Prepare release notes", VERSION=self.version)
        manifest = json.loads((self.dist / "latest.json").read_text())
        self.assertEqual(set(manifest), {"android"})
        self.assertEqual(manifest["android"]["notes"], "- 本次更新")
        notes = (self.root / "release-notes.md").read_text()
        for term in ("本次更新", "Authenticode", "未经 Apple 公证"):
            self.assertIn(term, notes)
        self.assertNotIn("Previous", notes)
        self.assertEqual(len((self.dist / "SHA256SUMS").read_text().splitlines()), 4)
        self.execute(CLIENT["publish"], "Verify prepared release")
        (self.dist / "remote-control.exe").write_text("changed")
        self.execute(CLIENT["publish"], "Verify prepared release", fail=True)

    def test_stable_version(self):
        self.set_version("1.4.0")
        self.check_bundle(self.make_android_bundle("v1.4.0", 100400099))

    def test_macos_candidate_and_stable_bundle_metadata(self):
        script = HERE.parents[1] / "apps/remote-control/macos/bundle-info.sh"
        for version, build in (("1.4.0-rc.1", "1.4.0fc1"), ("1.4.0-rc.98", "1.4.0fc98"), ("1.4.0", "1.4.0")):
            info = plistlib.loads(subprocess.check_output(["bash", script, version]))
            self.assertEqual(info["CFBundleShortVersionString"], "1.4.0")
            self.assertEqual(info["CFBundleVersion"], build)
            self.assertEqual(info["RCYFullVersion"], version)
        for invalid in ("1.4.0-rc.0", "1.4.0-rc.256", "1.4.0&", "1.4.0-rc.X"):
            self.assertNotEqual(subprocess.run(["bash", script, invalid], capture_output=True).returncode, 0)

    def test_all_platform_assets(self):
        env = self.make_android_bundle("", 100400001)
        env.update(MACOS_INTEL="true", LINUX="true", IOS="true")
        for name in ("remote-control-macos-x86_64.zip", "remote-control-ios-unsigned.ipa"):
            (self.dist / name).write_bytes(b"fixture")
        for arch in ("amd64", "arm64"):
            for kind, suffix in (("headless", ".tar.gz"), ("desktop", ".deb"), ("desktop", "-legacy.deb")):
                (self.dist / f"remote-control-{kind}_{self.version}_{arch}{suffix}").write_bytes(b"fixture")
        self.check_bundle(env)
        self.execute(CLIENT["prepare"], "Prepare release notes", VERSION=self.version)
        self.assertIn("iOS", (self.root / "release-notes.md").read_text())
        self.execute(CLIENT["publish"], "Verify prepared release")

    def test_android_requires_matching_certificate_before_and_after_signing(self):
        # Exercise the workflow script with local stand-ins for the SDK tools.
        # This tests the gates and output handling, not APK cryptography.
        tools = self.root / "build-tools/fixture"
        tools.mkdir(parents=True)
        (self.root / "dist").mkdir()
        (self.root / "dist/remote-control-unsigned.apk").write_bytes(b"unsigned")
        signer = tools / "apksigner"
        signer.write_text("""#!/bin/sh
case "$1" in
  sign) printf signed > dist/remote-control.apk ;;
  verify) echo "Signer #1 certificate SHA-256 digest: $VERIFIED_DIGEST" ;;
  *) exit 1 ;;
esac
""")
        aapt = tools / "aapt"
        aapt.write_text("""#!/bin/sh
echo "package: name='com.rc.android' versionCode='100400001'"
""")
        signer.chmod(0o700)
        aapt.chmod(0o700)
        digest = hashlib.sha256(b"test-certificate").hexdigest()
        env = dict(ANDROID_HOME=str(self.root), BUILD_TOOLS_VERSION="fixture", RUNNER_TEMP=str(self.root),
                   ANDROID_KEYSTORE_B64="dGVzdA==", ANDROID_KEY_ALIAS="test", ANDROID_KEYSTORE_PASSWORD="test",
                   ANDROID_KEY_PASSWORD="test", RELEASE_CERT_SHA256=digest, VERIFIED_DIGEST=digest,
                   prefix="keytool() { printf test-certificate; }\n")
        self.execute(CLIENT["android"], "sign", **{**env, "RELEASE_CERT_SHA256": "0" * 64}, fail=True)
        self.assertFalse((self.root / "dist/remote-control.apk").exists())
        self.execute(CLIENT["android"], "sign", **{**env, "VERIFIED_DIGEST": "1" * 64}, fail=True)
        self.assertEqual(self.outputs(), {})
        self.execute(CLIENT["android"], "sign", **env)
        self.assertEqual(self.outputs(), {"apk_code": "100400001", "apk_sha256": hashlib.sha256(b"signed").hexdigest()})
        self.assertEqual(list(self.root.glob("rcy.*")), [])

    def test_wrong_or_missing_signing_outputs_and_incomplete_bundle(self):
        env = self.make_android_bundle("", 100400001)
        for bad in ({"APK_CODE": "100400099"}, {"APK_SHA256": ""}, {"APK_SHA256": "a" * 64}):
            self.check_bundle({**env, **bad}, fail=True)
        (self.dist / "remote-control-macos-arm64.zip").unlink()
        self.check_bundle(env, fail=True)

    def test_relay_is_independent(self):
        self.assertEqual(RELAY["on"]["push"]["tags"], ["relay-v*"])
        jobs = RELAY["jobs"]
        self.assertIn("needs.plan.outputs.tag != ''", jobs["merge"]["if"])
        for tag in ("v1.4.0-rc.1", "android-v1.4.0-rc.1", "relay-v1.4.0"):
            self.execute(jobs["plan"], "detect", TAG=tag, fail=True)
        self.execute(jobs["plan"], "detect", TAG="")
        self.assertEqual(self.outputs()["tag"], "")
        (self.root / "tmp/digests").mkdir(parents=True)
        for version in ("1.4.0-rc.1", "1.4.0"):
            self.set_version(version)
            tag = "relay-v" + version
            self.execute(jobs["plan"], "detect", TAG=tag)
            self.assertEqual(self.outputs()["tag"], tag)
            # Stub both commands. No registry, credentials or GitHub API access.
            args = self.execute(jobs["merge"], "Create manifest list and push",
                                prefix='docker() { echo "$@"; }\n', TAG=tag, IMAGE="registry/relay")
            self.assertIn(f"--tag registry/relay:{version}", args)
            self.assertEqual("registry/relay:latest" in args, "-rc." not in version)
            args = self.execute(jobs["merge"], "Attach Linux binaries to GitHub Release",
                                prefix='gh() { if [[ $2 == view ]]; then return 1; fi; echo "$@"; }\n',
                                TAG=tag, GITHUB_SHA="abc")
            self.assertIn(f"release create {tag}", args)
            self.assertIn("--latest=false", args)
            self.assertEqual("--prerelease" in args, "-rc." in version)

    def test_manual_publication_rejects_retagging(self):
        for job, name, prefix in (
            (CLIENT["publish"], "Check existing tag before manual publication", ""),
            (RELAY["jobs"]["plan"], "Check existing relay tag before manual publication", "relay-"),
        ):
            tag = prefix + "v" + self.version
            for sha in ("same", "other"):
                self.execute(job, name, TAG=tag, GITHUB_SHA=sha, fail=sha != "same",
                             prefix='gh() { if [[ $2 == */matching-refs/* ]]; then echo "refs/tags/$TAG"; else echo same; fi; }\n')

    def test_android_shared_changes(self):
        def git(*args):
            return subprocess.check_output(["git", *args], cwd=self.root, text=True).strip()

        git("init", "-q")
        base = git("write-tree")
        for path in ("crates/rc-proto/a", "crates/rc-viewer/b", "apps/rc-relay/c", "apps/rc-android/d",
                     "vendor/iroh/e", ".github/scripts/verify-android-elf.py", "Cargo.toml", "Cargo.lock", "README.md"):
            git("read-tree", base)
            (self.root / path).parent.mkdir(parents=True, exist_ok=True)
            (self.root / path).touch()
            git("add", path)
            self.execute(CI["android-changes"], "paths", GITHUB_EVENT_NAME="push", BASE=base, HEAD=git("write-tree"))
            self.assertEqual(self.outputs()["android"], "false" if path == "README.md" else "true", path)


if __name__ == "__main__":
    unittest.main(verbosity=2)

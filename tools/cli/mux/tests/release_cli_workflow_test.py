#!/usr/bin/env python3
"""Sanity-check release workflow runner labels, artifacts, and retry schedule."""

from __future__ import annotations

import sys
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parents[4]
RELEASE_CLI = ROOT / ".github" / "workflows" / "release-cli.yml"
RETRY = ROOT / ".github" / "workflows" / "retry-release-builds.yml"


def fail(message: str) -> None:
    print(f"FAIL: {message}", file=sys.stderr)
    raise SystemExit(1)


def load(path: Path):
    with path.open() as handle:
        data = yaml.safe_load(handle)
    if not isinstance(data, dict):
        fail(f"{path} did not parse as a mapping")
    return data


release = load(RELEASE_CLI)
jobs = release["jobs"]

linux = jobs["build"]
matrix = linux["strategy"]["matrix"]["include"]
linux_os = {(entry["os"], entry["triple"]) for entry in matrix}
expected_linux = {
    ("ubuntu-22.04", "x86_64-unknown-linux-gnu"),
    ("ubuntu-22.04-arm", "aarch64-unknown-linux-gnu"),
}
if linux_os != expected_linux:
    fail(f"linux matrix changed: {linux_os}")
if any("apple-darwin" in entry["triple"] for entry in matrix):
    fail("macOS triples should not remain in the Linux matrix")

macos = jobs["build-macos"]
if macos["runs-on"] != "macos-latest":
    fail(f"macOS runner is {macos['runs-on']!r}, expected macos-latest")

upload_names = [
    step["with"]["name"]
    for step in macos["steps"]
    if step.get("uses", "").startswith("actions/upload-artifact")
]
if upload_names != ["mux-aarch64-apple-darwin", "mux-x86_64-apple-darwin"]:
    fail(f"unexpected macOS artifact names: {upload_names}")

pack = next(step for step in macos["steps"] if step.get("name") == "Build and pack Darwin archives")
script = pack["run"]
for triple in ("aarch64-apple-darwin", "x86_64-apple-darwin"):
    if triple not in script:
        fail(f"macOS pack step missing {triple}")
if "${TAG_PREFIX}${ver}-${triple}.tar.gz" not in script:
    fail("macOS pack step does not keep mux-v<ver>-<triple>.tar.gz names")

release_needs = jobs["release"]["needs"]
if release_needs != ["verify", "build", "build-macos"]:
    fail(f"release needs {release_needs}")

retry = load(RETRY)
on_block = retry.get("on") or retry.get(True)
# PyYAML may parse the `on` key as boolean True.
if on_block is None:
    fail("retry workflow missing on: block")
cron = on_block["schedule"][0]["cron"]
if cron != "0 */2 * * *":
    fail(f"retry cron is {cron!r}")
if "workflow_dispatch" not in on_block:
    fail("retry workflow missing workflow_dispatch")
if retry["permissions"] != {"actions": "write", "contents": "read"}:
    fail(f"retry permissions {retry['permissions']}")
if retry["jobs"]["retry"]["runs-on"] != "ubuntu-latest":
    fail("retry job must run on ubuntu-latest")

print("release workflow YAML checks passed")

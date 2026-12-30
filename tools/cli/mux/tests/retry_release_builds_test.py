#!/usr/bin/env python3
"""Unit tests for Release Please retry eligibility."""

from __future__ import annotations

import importlib.util
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[4]
SCRIPT = ROOT / ".github" / "scripts" / "retry_release_builds.py"

spec = importlib.util.spec_from_file_location("retry_release_builds", SCRIPT)
mod = importlib.util.module_from_spec(spec)
assert spec.loader is not None
spec.loader.exec_module(mod)


def fail(message: str) -> None:
    print(f"FAIL: {message}", file=sys.stderr)
    raise SystemExit(1)


def run(**overrides):
    data = {
        "id": 1001,
        "name": "Release Please",
        "path": ".github/workflows/release-please.yml",
        "status": "completed",
        "conclusion": "failure",
        "run_attempt": 1,
    }
    data.update(overrides)
    return data


def cancelled_job(name: str = "Build apple-darwin", **overrides):
    data = {
        "name": name,
        "conclusion": "cancelled",
        "runner_id": 0,
        "runner_name": "",
        "steps": [],
    }
    data.update(overrides)
    return data


def success_job(name: str = "Build x86_64-unknown-linux-gnu"):
    return {
        "name": name,
        "conclusion": "success",
        "runner_id": 42,
        "runner_name": "GitHub Actions 42",
        "steps": [{"name": "Build", "conclusion": "success"}],
    }


def expect(eligible: bool, run_data, jobs, needle: str) -> None:
    got, reason = mod.evaluate_retry(run_data, jobs)
    if got != eligible:
        fail(f"expected eligible={eligible}, got {got}: {reason}")
    if needle not in reason:
        fail(f"reason {reason!r} missing {needle!r}")
    print(f"ok: {reason}")


expect(
    True,
    run(),
    [success_job(), cancelled_job()],
    "retry cancelled jobs with no runner",
)

expect(
    True,
    run(conclusion="cancelled"),
    [cancelled_job(runner_id=None, runner_name=None, steps=[])],
    "retry cancelled jobs with no runner",
)

expect(
    False,
    run(),
    [
        success_job(),
        {
            "name": "Build apple-darwin",
            "conclusion": "failure",
            "runner_id": 7,
            "runner_name": "GitHub Actions 7",
            "steps": [{"name": "Build and pack", "conclusion": "failure"}],
        },
    ],
    "real job failure",
)

expect(
    False,
    run(),
    [
        cancelled_job(),
        {
            "name": "Check tag matches Cargo.toml",
            "conclusion": "failure",
            "runner_id": 8,
            "runner_name": "GitHub Actions 8",
            "steps": [{"name": "Verify tag version", "conclusion": "failure"}],
        },
    ],
    "real job failure",
)

expect(
    False,
    run(run_attempt=6),
    [cancelled_job()],
    "run_attempt 6",
)

expect(
    True,
    run(run_attempt=5),
    [cancelled_job()],
    "retry cancelled jobs with no runner",
)

expect(
    False,
    run(conclusion="success"),
    [success_job()],
    "not failure or cancelled",
)

expect(
    False,
    run(status="in_progress", conclusion=None),
    [cancelled_job()],
    "not completed",
)

expect(
    False,
    run(),
    [
        cancelled_job(
            runner_id=99,
            runner_name="GitHub Actions 99",
            steps=[{"name": "Build and pack", "conclusion": "cancelled"}],
        )
    ],
    "no cancelled job without a runner",
)

same, reason = mod.still_same_completed_attempt(run(), run())
if not same:
    fail(f"same attempt should pass: {reason}")
print(f"ok: {reason}")

same, reason = mod.still_same_completed_attempt(run(run_attempt=1), run(run_attempt=2))
if same:
    fail("changed attempt should fail")
if "run_attempt changed" not in reason:
    fail(f"changed attempt reason: {reason}")
print(f"ok: {reason}")

same, reason = mod.still_same_completed_attempt(
    run(), run(status="in_progress", conclusion=None, run_attempt=2)
)
if same:
    fail("in-progress re-run during wait should fail")
if "no longer completed" not in reason:
    fail(f"in-progress wait reason: {reason}")
print(f"ok: {reason}")


class FakeAPI:
    def __init__(self, runs, jobs):
        self.runs = list(runs)
        self.jobs = jobs
        self.reruns = []

    def get_run(self, repo, run_id):
        if not self.runs:
            fail("get_run called too many times")
        return self.runs.pop(0)

    def list_latest_jobs(self, repo, run_id):
        return self.jobs

    def rerun_failed(self, repo, run_id):
        self.reruns.append((repo, run_id))


def with_fake_api(fake, fn):
    orig_get = mod.get_run
    orig_jobs = mod.list_latest_jobs
    orig_rerun = mod.rerun_failed
    mod.get_run = fake.get_run
    mod.list_latest_jobs = fake.list_latest_jobs
    mod.rerun_failed = fake.rerun_failed
    try:
        return fn()
    finally:
        mod.get_run = orig_get
        mod.list_latest_jobs = orig_jobs
        mod.rerun_failed = orig_rerun


slept = []
fake = FakeAPI([run(), run()], [cancelled_job()])
retried = with_fake_api(
    fake,
    lambda: mod.retry_one_run(
        "owner/repo", 1001, dry_run=True, sleeper=lambda seconds: slept.append(seconds)
    ),
)
if not retried:
    fail("eligible cancelled run should retry after wait")
if slept != [1800]:
    fail(f"expected default 1800s sleep, got {slept}")
print("ok: eligible run waits 1800s then retries")

slept = []
fake = FakeAPI([run(), run()], [cancelled_job()])
retried = with_fake_api(
    fake,
    lambda: mod.retry_one_run(
        "owner/repo", 1001, dry_run=False, sleeper=lambda seconds: slept.append(seconds)
    ),
)
if not retried:
    fail("eligible cancelled run should rerun after wait")
if fake.reruns != [("owner/repo", 1001)]:
    fail(f"rerun should use the requested repo, got {fake.reruns}")
print("ok: rerun uses the requested repository")

slept = []
fake = FakeAPI(
    [run(), run(status="in_progress", conclusion=None, run_attempt=2)],
    [cancelled_job()],
)
retried = with_fake_api(
    fake,
    lambda: mod.retry_one_run(
        "owner/repo", 1001, dry_run=True, sleeper=lambda seconds: slept.append(seconds)
    ),
)
if retried:
    fail("manual re-run during wait should skip retry")
if slept != [1800]:
    fail(f"wait should still happen before re-check, got {slept}")
print("ok: skip retry when the run is re-run during the wait")

slept = []
fake = FakeAPI(
    [run()],
    [
        {
            "name": "Build apple-darwin",
            "conclusion": "failure",
            "runner_id": 7,
            "runner_name": "GitHub Actions 7",
            "steps": [{"name": "Build and pack", "conclusion": "failure"}],
        }
    ],
)
retried = with_fake_api(
    fake,
    lambda: mod.retry_one_run(
        "owner/repo", 1001, dry_run=True, sleeper=lambda seconds: slept.append(seconds)
    ),
)
if retried:
    fail("real failure should not retry")
if slept:
    fail(f"real failure should exit before sleep, slept {slept}")
print("ok: real failure exits before sleep")

print("retry_release_builds tests passed")

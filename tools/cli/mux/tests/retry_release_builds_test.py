#!/usr/bin/env python3
"""Unit tests for Release Please retry eligibility."""

from __future__ import annotations

import importlib.util
import sys
from datetime import datetime, timedelta, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[4]
SCRIPT = ROOT / ".github" / "scripts" / "retry_release_builds.py"

spec = importlib.util.spec_from_file_location("retry_release_builds", SCRIPT)
mod = importlib.util.module_from_spec(spec)
assert spec.loader is not None
spec.loader.exec_module(mod)

NOW = datetime(2026, 12, 30, 18, 0, tzinfo=timezone.utc)


def fail(message: str) -> None:
    print(f"FAIL: {message}", file=sys.stderr)
    raise SystemExit(1)


def iso(dt: datetime) -> str:
    return dt.strftime("%Y-%m-%dT%H:%M:%SZ")


def run(**overrides):
    data = {
        "id": 1001,
        "status": "completed",
        "conclusion": "failure",
        "run_attempt": 1,
        "created_at": iso(NOW - timedelta(hours=2)),
        "updated_at": iso(NOW - timedelta(minutes=60)),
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
    got, reason = mod.evaluate_retry(run_data, jobs, NOW)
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
    [
        cancelled_job(
            runner_id=None,
            runner_name=None,
            steps=[],
        )
    ],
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
    run(updated_at=iso(NOW - timedelta(minutes=20))),
    [cancelled_job()],
    "cooldown",
)

expect(
    False,
    run(updated_at=iso(NOW - timedelta(minutes=54))),
    [cancelled_job()],
    "cooldown",
)

expect(
    True,
    run(updated_at=iso(NOW - timedelta(minutes=55))),
    [cancelled_job()],
    "retry cancelled jobs with no runner",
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

expect(
    False,
    run(created_at=iso(NOW - timedelta(hours=30))),
    [cancelled_job()],
    "created more than 24 hours ago",
)

print("retry_release_builds tests passed")

#!/usr/bin/env python3
"""Retry Release Please runs that were cancelled before a runner started.

Only runner-starved cancellations are retried. A job that actually failed,
a run still inside the cooldown window, or a run that already used its
attempt budget is left alone.
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
from datetime import datetime, timedelta, timezone
from typing import Any

WORKFLOW_FILE = "release-please.yml"
LOOKBACK = timedelta(hours=24)
COOLDOWN = timedelta(minutes=55)
MAX_ATTEMPT = 6  # retry while run_attempt < 6 (at most 5 retries)
RETRY_CONCLUSIONS = {"failure", "cancelled"}


def parse_github_time(value: str) -> datetime:
    return datetime.fromisoformat(value.replace("Z", "+00:00"))


def job_never_got_runner(job: dict[str, Any]) -> bool:
    """True when GitHub cancelled the job before assigning a runner."""
    runner_id = job.get("runner_id")
    runner_name = job.get("runner_name") or ""
    steps = job.get("steps") or []
    no_runner = runner_id in (0, None, "") or runner_name == ""
    return no_runner and len(steps) == 0


def evaluate_retry(
    run: dict[str, Any],
    jobs: list[dict[str, Any]],
    now: datetime,
    *,
    cooldown: timedelta = COOLDOWN,
    max_attempt: int = MAX_ATTEMPT,
    lookback: timedelta = LOOKBACK,
) -> tuple[bool, str]:
    """Return (eligible, reason) for one completed workflow run."""
    run_id = run.get("id", "?")
    status = run.get("status")
    conclusion = run.get("conclusion")
    attempt = int(run.get("run_attempt") or 0)

    if status != "completed":
        return False, f"run {run_id}: status is {status!r}, not completed"
    if conclusion not in RETRY_CONCLUSIONS:
        return False, f"run {run_id}: conclusion is {conclusion!r}, not failure or cancelled"

    created_raw = run.get("created_at")
    if not created_raw:
        return False, f"run {run_id}: missing created_at"
    created_at = parse_github_time(created_raw)
    if now - created_at > lookback:
        return False, f"run {run_id}: created more than {int(lookback.total_seconds() // 3600)} hours ago"

    if attempt >= max_attempt:
        return False, f"run {run_id}: run_attempt {attempt} is not < {max_attempt}"

    updated_raw = run.get("updated_at") or run.get("run_started_at")
    if not updated_raw:
        return False, f"run {run_id}: missing updated_at"
    updated_at = parse_github_time(updated_raw)
    age = now - updated_at
    if age < cooldown:
        waited = int(age.total_seconds() // 60)
        need = int(cooldown.total_seconds() // 60)
        return False, f"run {run_id}: cooldown ({waited}m elapsed, need {need}m)"

    failed = [job.get("name", "?") for job in jobs if job.get("conclusion") == "failure"]
    if failed:
        return False, f"run {run_id}: real job failure ({', '.join(failed)})"

    starved = [
        job.get("name", "?")
        for job in jobs
        if job.get("conclusion") == "cancelled" and job_never_got_runner(job)
    ]
    if not starved:
        return False, f"run {run_id}: no cancelled job without a runner"

    return True, f"run {run_id}: retry cancelled jobs with no runner ({', '.join(starved)})"


def gh_api_items(path: str, key: str) -> list[dict[str, Any]]:
    """Fetch a paginated GitHub list endpoint and return objects under key."""
    result = subprocess.run(
        ["gh", "api", "--paginate", path, "--jq", f".{key}[]"],
        check=True,
        capture_output=True,
        text=True,
    )
    items: list[dict[str, Any]] = []
    for line in result.stdout.splitlines():
        line = line.strip()
        if line:
            items.append(json.loads(line))
    return items


def list_recent_runs(repo: str) -> list[dict[str, Any]]:
    return gh_api_items(
        f"repos/{repo}/actions/workflows/{WORKFLOW_FILE}/runs?per_page=50",
        "workflow_runs",
    )


def list_latest_jobs(repo: str, run_id: int) -> list[dict[str, Any]]:
    return gh_api_items(
        f"repos/{repo}/actions/runs/{run_id}/jobs?filter=latest&per_page=100",
        "jobs",
    )


def rerun_failed(run_id: int) -> None:
    subprocess.run(["gh", "run", "rerun", str(run_id), "--failed"], check=True)


def retry_recent_runs(repo: str, now: datetime | None = None, dry_run: bool = False) -> int:
    now = now or datetime.now(timezone.utc)
    retried = 0
    runs = list_recent_runs(repo)
    if not runs:
        print("no Release Please runs found")
        return 0

    for run in runs:
        run_id = run.get("id")
        created_raw = run.get("created_at")
        if created_raw and now - parse_github_time(created_raw) > LOOKBACK:
            continue
        if run.get("status") != "completed" or run.get("conclusion") not in RETRY_CONCLUSIONS:
            print(
                f"skip run {run_id}: status={run.get('status')} conclusion={run.get('conclusion')}"
            )
            continue

        jobs = list_latest_jobs(repo, int(run_id))
        eligible, reason = evaluate_retry(run, jobs, now)
        print(reason)
        if not eligible:
            continue
        if dry_run:
            print(f"dry-run: would rerun {run_id} --failed")
        else:
            print(f"rerunning {run_id} with gh run rerun --failed")
            rerun_failed(int(run_id))
        retried += 1
    print(f"retried {retried} run(s)")
    return retried


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--decide",
        action="store_true",
        help="read {run, jobs, now} JSON from stdin and print the decision",
    )
    parser.add_argument("--dry-run", action="store_true")
    parser.add_argument("--repo", default=os.environ.get("GITHUB_REPOSITORY", ""))
    args = parser.parse_args(argv)

    if args.decide:
        payload = json.load(sys.stdin)
        now = parse_github_time(payload["now"]) if payload.get("now") else datetime.now(timezone.utc)
        eligible, reason = evaluate_retry(payload["run"], payload.get("jobs") or [], now)
        json.dump({"eligible": eligible, "reason": reason}, sys.stdout)
        sys.stdout.write("\n")
        return 0

    if not args.repo:
        print("GITHUB_REPOSITORY or --repo is required", file=sys.stderr)
        return 2
    retry_recent_runs(args.repo, dry_run=args.dry_run)
    return 0


if __name__ == "__main__":
    sys.exit(main())

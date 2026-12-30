#!/usr/bin/env python3
"""Retry a Release Please run that was cancelled before a runner started.

Eligibility is checked immediately so a real build failure exits in seconds.
An eligible run waits, then is retried only if it is still completed at the
same attempt.
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import time
from datetime import datetime, timedelta, timezone
from typing import Any

WORKFLOW_FILE = "release-please.yml"
WORKFLOW_NAME = "Release Please"
LOOKBACK = timedelta(hours=24)
MAX_ATTEMPT = 6  # retry while run_attempt < 6 (at most 5 retries)
RETRY_CONCLUSIONS = {"failure", "cancelled"}
DEFAULT_SLEEP_SECONDS = 1800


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
    *,
    max_attempt: int = MAX_ATTEMPT,
) -> tuple[bool, str]:
    """Return (eligible, reason) for one workflow run."""
    run_id = run.get("id", "?")
    status = run.get("status")
    conclusion = run.get("conclusion")
    attempt = int(run.get("run_attempt") or 0)

    if status != "completed":
        return False, f"run {run_id}: status is {status!r}, not completed"
    if conclusion not in RETRY_CONCLUSIONS:
        return False, f"run {run_id}: conclusion is {conclusion!r}, not failure or cancelled"
    if attempt >= max_attempt:
        return False, f"run {run_id}: run_attempt {attempt} is not < {max_attempt}"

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


def still_same_completed_attempt(
    original: dict[str, Any], current: dict[str, Any]
) -> tuple[bool, str]:
    """After the wait, require the same completed attempt Jim has not re-run."""
    run_id = current.get("id", original.get("id", "?"))
    if current.get("status") != "completed":
        return False, (
            f"run {run_id}: no longer completed after wait "
            f"(status is {current.get('status')!r})"
        )
    original_attempt = int(original.get("run_attempt") or 0)
    current_attempt = int(current.get("run_attempt") or 0)
    if current_attempt != original_attempt:
        return False, (
            f"run {run_id}: run_attempt changed from {original_attempt} "
            f"to {current_attempt} during wait"
        )
    return True, f"run {run_id}: still completed at attempt {current_attempt}"


def gh_api_json(path: str) -> Any:
    result = subprocess.run(
        ["gh", "api", path],
        check=True,
        capture_output=True,
        text=True,
    )
    return json.loads(result.stdout)


def gh_api_items(path: str, key: str) -> list[dict[str, Any]]:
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


def get_run(repo: str, run_id: int) -> dict[str, Any]:
    return gh_api_json(f"repos/{repo}/actions/runs/{run_id}")


def list_latest_jobs(repo: str, run_id: int) -> list[dict[str, Any]]:
    return gh_api_items(
        f"repos/{repo}/actions/runs/{run_id}/jobs?filter=latest&per_page=100",
        "jobs",
    )


def list_recent_runs(repo: str) -> list[dict[str, Any]]:
    return gh_api_items(
        f"repos/{repo}/actions/workflows/{WORKFLOW_FILE}/runs?per_page=50",
        "workflow_runs",
    )


def is_release_please_run(run: dict[str, Any]) -> bool:
    name = run.get("name") or ""
    path = run.get("path") or ""
    return name == WORKFLOW_NAME or path.endswith(WORKFLOW_FILE)


def rerun_failed(repo: str, run_id: int) -> None:
    subprocess.run(
        ["gh", "run", "rerun", str(run_id), "--failed", "--repo", repo],
        check=True,
    )


def sleep_seconds() -> int:
    raw = os.environ.get("RETRY_SLEEP_SECONDS", str(DEFAULT_SLEEP_SECONDS))
    try:
        value = int(raw)
    except ValueError as exc:
        raise SystemExit(f"RETRY_SLEEP_SECONDS must be an integer, got {raw!r}") from exc
    if value < 0:
        raise SystemExit("RETRY_SLEEP_SECONDS must be >= 0")
    return value


def retry_one_run(
    repo: str,
    run_id: int,
    *,
    dry_run: bool = False,
    sleeper=time.sleep,
) -> bool:
    run = get_run(repo, run_id)
    if not is_release_please_run(run):
        print(f"skip run {run_id}: not a {WORKFLOW_NAME} run")
        return False

    jobs = list_latest_jobs(repo, run_id)
    eligible, reason = evaluate_retry(run, jobs)
    print(reason)
    if not eligible:
        return False

    wait = sleep_seconds()
    print(f"run {run_id}: eligible; waiting {wait}s before re-check")
    if wait:
        sleeper(wait)

    current = get_run(repo, run_id)
    same, same_reason = still_same_completed_attempt(run, current)
    print(same_reason)
    if not same:
        return False

    jobs = list_latest_jobs(repo, run_id)
    eligible, reason = evaluate_retry(current, jobs)
    print(reason)
    if not eligible:
        return False

    if dry_run:
        print(f"dry-run: would rerun {run_id} --failed")
    else:
        print(f"rerunning {run_id} with gh run rerun --failed")
        rerun_failed(repo, run_id)
    return True


def retry_recent_runs(repo: str, *, dry_run: bool = False, sleeper=time.sleep) -> int:
    now = datetime.now(timezone.utc)
    retried = 0
    for run in list_recent_runs(repo):
        created_raw = run.get("created_at")
        if created_raw:
            created_at = datetime.fromisoformat(created_raw.replace("Z", "+00:00"))
            if now - created_at > LOOKBACK:
                continue
        if run.get("status") != "completed" or run.get("conclusion") not in RETRY_CONCLUSIONS:
            print(
                f"skip run {run.get('id')}: status={run.get('status')} "
                f"conclusion={run.get('conclusion')}"
            )
            continue
        if retry_one_run(repo, int(run["id"]), dry_run=dry_run, sleeper=sleeper):
            retried += 1
    print(f"retried {retried} run(s)")
    return retried


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--decide",
        action="store_true",
        help="read {run, jobs} JSON from stdin and print the decision",
    )
    parser.add_argument("--dry-run", action="store_true")
    parser.add_argument("--repo", default=os.environ.get("GITHUB_REPOSITORY", ""))
    parser.add_argument(
        "--run-id",
        default=os.environ.get("TARGET_RUN_ID", ""),
        help="Release Please run ID; empty scans recent failed or cancelled runs",
    )
    args = parser.parse_args(argv)

    if args.decide:
        payload = json.load(sys.stdin)
        eligible, reason = evaluate_retry(payload["run"], payload.get("jobs") or [])
        json.dump({"eligible": eligible, "reason": reason}, sys.stdout)
        sys.stdout.write("\n")
        return 0

    if not args.repo:
        print("GITHUB_REPOSITORY or --repo is required", file=sys.stderr)
        return 2

    run_id = str(args.run_id or "").strip()
    if run_id:
        retry_one_run(args.repo, int(run_id), dry_run=args.dry_run)
    else:
        retry_recent_runs(args.repo, dry_run=args.dry_run)
    return 0


if __name__ == "__main__":
    sys.exit(main())

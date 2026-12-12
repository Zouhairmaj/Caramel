#!/usr/bin/env python3
"""Start-up time, RAM and CPU of the Caramel server: budget and base-vs-PR check (CAR-286).

Caramel promises < 30 MB of RAM at rest and a start-up under 1 s (CLAUDE.md §4).
This script holds a pull request to that promise on a Linux CI runner:

1. Absolute budget: the PR's binary must start in under 1 s and stay under 30 MiB
   of RAM once idle (median of all rounds).
2. No regression: the base binary and the PR's binary run one after the other, in
   alternating order, ROUNDS times each. The PR fails when most rounds show it
   slower or heavier than the base by more than both a ratio and a floor (the
   floor keeps tiny absolute changes from failing on noise).

One round = a fresh, empty data folder; start the server; time until
/api/v1/health answers; stay idle IDLE_SECONDS and read the resident memory; send
a few light requests; stop it with SIGTERM and read its peak memory and CPU time
from the kernel (wait4).

The interleaved, paired comparison (alternating order, a ratio AND a floor, a
majority of pairs) follows scripts/ci/perf_smoke.py of Obscura
(https://github.com/h4ckf0r0day/obscura, Apache-2.0). This file is written for
Caramel and copies none of its code.

Usage:
    tools/ci/perf-budget.py --candidate target/release/caramel [--base caramel-base]
        [--rounds 5] [--json out.json]

Without --base, only the absolute budget is checked. PERF_OK=1 in the environment
(the `perf-ok` PR label in CI) reports a regression without failing; the absolute
budget still fails. Linux only (/proc and wait4).
"""

from __future__ import annotations

import argparse
import json
import math
import os
import signal
import socket
import statistics
import subprocess
import tempfile
import time
import urllib.error
import urllib.request
from dataclasses import asdict, dataclass
from pathlib import Path

ROUNDS = 5
IDLE_SECONDS = 3.0
START_TIMEOUT_SECONDS = 30.0
STOP_TIMEOUT_SECONDS = 10.0
LIGHT_REQUESTS = 50

# Absolute budget (CLAUDE.md §4).
BUDGET_STARTUP_MS = 1000.0
BUDGET_IDLE_RSS_KIB = 30 * 1024

# Regression limits: ratio AND absolute floor, in a majority of the paired rounds.
LIMITS = {
    # metric: (ratio limit, floor, unit)
    "startup_ms": (1.10, 25.0, "ms"),
    "idle_rss_kib": (1.15, 4 * 1024, "KiB"),  # idle RSS moves ±3 MiB between identical runs
    "peak_rss_kib": (1.15, 2 * 1024, "KiB"),
    "cpu_s": (1.10, 0.03, "s"),
}


@dataclass
class Sample:
    startup_ms: float
    idle_rss_kib: int
    peak_rss_kib: int
    cpu_s: float


def free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return int(s.getsockname()[1])


def http_ok(url: str, timeout: float = 1.0) -> bool:
    try:
        with urllib.request.urlopen(url, timeout=timeout) as response:  # noqa: S310 (local URL)
            response.read()
            return 200 <= response.status < 300
    except (urllib.error.URLError, OSError):
        return False


def rss_kib(pid: int) -> int:
    for line in Path(f"/proc/{pid}/status").read_text(encoding="utf-8").splitlines():
        if line.startswith("VmRSS:"):
            return int(line.split()[1])
    raise RuntimeError(f"no VmRSS for pid {pid}")


def run_once(binary: Path) -> Sample:
    port = free_port()
    base_url = f"http://127.0.0.1:{port}"
    with tempfile.TemporaryDirectory(prefix="caramel-perf-") as data_dir:
        env = {
            "PATH": os.environ.get("PATH", "/usr/bin:/bin"),
            "HOME": data_dir,
            "CARAMEL_DATA_DIR": data_dir,
            "CARAMEL_LISTEN_ADDR": f"127.0.0.1:{port}",
            "CARAMEL_DISABLE_WATCHER": "1",
        }
        log_path = Path(data_dir) / "server.log"
        with log_path.open("wb") as log:
            started = time.perf_counter()
            process = subprocess.Popen(  # noqa: S603 (binary chosen by the caller)
                [str(binary)], env=env, stdout=log, stderr=subprocess.STDOUT, start_new_session=True
            )
            try:
                while not http_ok(f"{base_url}/api/v1/health", timeout=0.5):
                    if process.poll() is not None:
                        raise RuntimeError(f"{binary} exited with {process.returncode} before answering:\n"
                                           + log_path.read_text(errors="replace")[-2000:])
                    if time.perf_counter() - started > START_TIMEOUT_SECONDS:
                        raise RuntimeError(f"{binary} did not answer /api/v1/health in {START_TIMEOUT_SECONDS:.0f} s")
                    time.sleep(0.005)
                startup_ms = (time.perf_counter() - started) * 1000

                time.sleep(IDLE_SECONDS)
                idle = rss_kib(process.pid)

                # A little traffic, so the peak covers serving requests and the embedded web app.
                for i in range(LIGHT_REQUESTS):
                    http_ok(f"{base_url}/api/v1/health" if i % 2 else f"{base_url}/", timeout=2.0)

                process.send_signal(signal.SIGTERM)
                deadline = time.monotonic() + STOP_TIMEOUT_SECONDS
                while True:
                    pid, status, usage = os.wait4(process.pid, os.WNOHANG)
                    if pid:
                        process.returncode = os.waitstatus_to_exitcode(status)
                        break
                    if time.monotonic() > deadline:
                        process.kill()
                        _, status, usage = os.wait4(process.pid, 0)
                        process.returncode = os.waitstatus_to_exitcode(status)
                        break
                    time.sleep(0.01)
            finally:
                # Leave nothing behind, whatever happened (children included).
                try:
                    os.killpg(process.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                if process.returncode is None:
                    process.wait()

    sample = Sample(
        startup_ms=startup_ms,
        idle_rss_kib=idle,
        peak_rss_kib=int(usage.ru_maxrss),
        cpu_s=usage.ru_utime + usage.ru_stime,
    )
    if sample.startup_ms <= 0 or sample.idle_rss_kib <= 0 or sample.peak_rss_kib <= 0 or not math.isfinite(sample.cpu_s):
        raise RuntimeError(f"{binary}: invalid measurement {sample}")
    return sample


def compare(base: list[float], candidate: list[float], ratio_limit: float, floor: float) -> dict[str, object]:
    """Paired comparison: a regression needs the median ratio and median delta over the
    limits AND a majority of rounds over both limits."""
    if not base or len(base) != len(candidate):
        raise ValueError("base and candidate need the same, non-zero number of rounds")
    ratios = [c / b if b else (math.inf if c else 1.0) for b, c in zip(base, candidate)]
    deltas = [c - b for b, c in zip(base, candidate)]
    over = sum(r > ratio_limit and d > floor for r, d in zip(ratios, deltas))
    median_ratio = float(statistics.median(ratios))
    median_delta = float(statistics.median(deltas))
    return {
        "median_ratio": median_ratio if math.isfinite(median_ratio) else None,
        "median_delta": median_delta,
        "rounds_over": over,
        "regression": median_ratio > ratio_limit and median_delta > floor and over > len(base) / 2,
    }


def budget_failures(candidate: list[Sample]) -> list[str]:
    failures = []
    startup = statistics.median(s.startup_ms for s in candidate)
    idle = statistics.median(s.idle_rss_kib for s in candidate)
    # The budget is strict (CLAUDE.md §4: start-up < 1 s, < 30 MB at rest): its value fails.
    if startup >= BUDGET_STARTUP_MS:
        failures.append(f"start-up {startup:.0f} ms is not under the {BUDGET_STARTUP_MS:.0f} ms budget")
    if idle >= BUDGET_IDLE_RSS_KIB:
        failures.append(f"idle RAM {idle / 1024:.1f} MiB is not under the {BUDGET_IDLE_RSS_KIB / 1024:.0f} MiB budget")
    return failures


def fmt(metric: str, value: float) -> str:
    if metric.endswith("_kib"):
        return f"{value / 1024:.1f} MiB"
    if metric == "cpu_s":
        return f"{value:.2f} s"
    return f"{value:.0f} ms"


def summary(base: list[Sample] | None, candidate: list[Sample], results: dict[str, dict[str, object]],
            failures: list[str], warnings: list[str]) -> str:
    lines = ["### Performance budget (start-up, RAM, CPU)", ""]
    lines.append(f"Budget: start-up < {BUDGET_STARTUP_MS:.0f} ms, idle RAM < {BUDGET_IDLE_RSS_KIB / 1024:.0f} MiB. "
                 f"{len(candidate)} rounds, medians.")
    lines.append("")
    if base:
        lines += ["| Metric | Base | This PR | Change | Rounds over the limit |", "| :--- | ---: | ---: | ---: | ---: |"]
    else:
        lines += ["| Metric | This PR |", "| :--- | ---: |"]
    for metric in LIMITS:
        c = statistics.median(getattr(s, metric) for s in candidate)
        if base:
            b = statistics.median(getattr(s, metric) for s in base)
            r = results[metric]
            ratio = r["median_ratio"]
            change = f"{(ratio - 1) * 100:+.1f} %" if isinstance(ratio, float) else "n/a"
            lines.append(f"| {metric} | {fmt(metric, b)} | {fmt(metric, c)} | {change} | {r['rounds_over']}/{len(candidate)} |")
        else:
            lines.append(f"| {metric} | {fmt(metric, c)} |")
    lines.append("")
    for f in failures:
        lines.append(f"- ❌ {f}")
    for w in warnings:
        lines.append(f"- ⚠️ {w}")
    if not failures and not warnings:
        lines.append("- ✅ Within budget, no regression.")
    return "\n".join(lines) + "\n"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--candidate", type=Path, required=True, help="the PR's caramel binary")
    parser.add_argument("--base", type=Path, help="the base branch's caramel binary")
    parser.add_argument("--rounds", type=int, default=ROUNDS)
    parser.add_argument("--json", type=Path, help="write every sample and result here")
    args = parser.parse_args()
    for binary in (args.candidate, args.base):
        if binary is not None and not os.access(binary, os.X_OK):
            parser.error(f"not an executable file: {binary}")

    base_samples: list[Sample] = []
    candidate_samples: list[Sample] = []
    # One untimed warm-up of each binary (page cache, first-run costs).
    for binary in filter(None, (args.base, args.candidate)):
        run_once(binary)
    for i in range(args.rounds):
        # Alternate who runs first, so drift on the runner hits both sides alike.
        order = [("base", args.base), ("candidate", args.candidate)] if i % 2 == 0 else \
                [("candidate", args.candidate), ("base", args.base)]
        for name, binary in order:
            if binary is None:
                continue
            sample = run_once(binary)
            (base_samples if name == "base" else candidate_samples).append(sample)
            print(f"round {i + 1} {name:9}: {sample}", flush=True)

    failures = budget_failures(candidate_samples)
    warnings: list[str] = []
    results: dict[str, dict[str, object]] = {}
    if base_samples:
        perf_ok = os.environ.get("PERF_OK") == "1"
        for metric, (ratio_limit, floor, unit) in LIMITS.items():
            r = compare([getattr(s, metric) for s in base_samples],
                        [getattr(s, metric) for s in candidate_samples], ratio_limit, floor)
            results[metric] = r
            if r["regression"]:
                message = (f"{metric} regressed by more than {(ratio_limit - 1) * 100:.0f} % and {floor:g} {unit} "
                           f"in {r['rounds_over']}/{args.rounds} rounds")
                (warnings if perf_ok else failures).append(message + (" (accepted: `perf-ok` label)" if perf_ok else ""))

    text = summary(base_samples or None, candidate_samples, results, failures, warnings)
    print(text)
    step_summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if step_summary:
        with open(step_summary, "a", encoding="utf-8") as out:
            out.write(text)
    if args.json:
        args.json.write_text(json.dumps({
            "base": [asdict(s) for s in base_samples],
            "candidate": [asdict(s) for s in candidate_samples],
            "results": results,
            "failures": failures,
            "warnings": warnings,
        }, indent=2), encoding="utf-8")
    for f in failures:
        print(f"::error::{f}")
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())

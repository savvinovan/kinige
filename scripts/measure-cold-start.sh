#!/usr/bin/env bash
# Cold start measurement (target < 1.5 s, PRD §15). The method is in the README.
# Usage:
#   scripts/measure-cold-start.sh [runs=10]
#   scripts/measure-cold-start.sh --ab <seed-data-dir> [pairs=8]
#
# One run = a new process of the release build; the time from the process start to the "page loaded" event (Rust writes
# the mark to stderr via `log` when KINIGE_TIMING=1). In `--ab` mode (KINIG-169), empty and seeded journals run strictly
# interleaved (A, B, A, B, ...) to isolate seed data cost from runner thermal or cache drift.
set -euo pipefail

cd "$(dirname "$0")/.."

SEED_DIR=""
if [ "${1:-}" = "--ab" ]; then
  SEED_DIR="${2:-}"
  [ -d "$SEED_DIR" ] || { echo "usage: $0 --ab <seed-data-dir> [pairs=8]" >&2; exit 2; }
  RUNS="${3:-8}"
else
  RUNS="${1:-10}"
fi

# The measurement runs on clean temporary directories: it neither opens nor migrates the user's real database or copy.
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
BIN="${KINIGE_BIN:-${CARGO_TARGET_DIR:-target}/release/kinige}"
[ -x "$BIN" ] || { echo "no $BIN: run scripts/build-app.sh first" >&2; exit 1; }

if command -v sysctl >/dev/null 2>&1 && command -v sw_vers >/dev/null 2>&1; then
  echo "machine: $(sysctl -n machdep.cpu.brand_string), $(sysctl -n hw.model), macOS $(sw_vers -productVersion)"
else
  echo "machine: $(uname -srm)"
fi
echo "build: release ($BIN), runs: $RUNS${SEED_DIR:+ pairs (interleaved A/B)}"

python3 - "$BIN" "$RUNS" "$TMP" "$SEED_DIR" <<'PY'
import os, shutil, statistics, subprocess, sys, time

binary, runs, tmp, seed_dir = sys.argv[1], int(sys.argv[2]), sys.argv[3], sys.argv[4]

def measure_one(data_dir: str, mirror_dir: str) -> float:
    started = time.perf_counter()
    env = {
        **os.environ,
        "KINIGE_TIMING": "1",
        "KINIGE_DATA_DIR": data_dir,
        "KINIGE_MIRROR_DIR": mirror_dir,
    }
    proc = subprocess.Popen([binary], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
    elapsed = None
    for line in proc.stderr:
        if "[kinige-timing]" in line and line.rstrip().endswith("page-loaded"):
            elapsed = (time.perf_counter() - started) * 1000
            break
    proc.kill()
    proc.wait()
    if elapsed is None:
        sys.exit("the app exited without reporting the page load")
    time.sleep(1)  # let the system release the window before the next launch
    return elapsed

if not seed_dir:
    data = os.environ.get("KINIGE_DATA_DIR", os.path.join(tmp, "data"))
    mirror = os.environ.get("KINIGE_MIRROR_DIR", os.path.join(tmp, "mirror"))
    times = []
    for i in range(runs):
        ms = measure_one(data, mirror)
        times.append(ms)
        print(f"  run {i + 1:2d}: {ms:7.1f} ms")
    print(f"first: {times[0]:.0f} ms; min {min(times):.0f}, median {statistics.median(times):.0f}, max {max(times):.0f} ms")
    print("target §15: < 1500 ms -", "met" if statistics.median(times) < 1500 else "NOT met")
else:
    empty_data = os.path.join(tmp, "empty-data")
    seeded_data = os.path.join(tmp, "seeded-data")
    shutil.copytree(seed_dir, seeded_data)
    empty_times, seeded_times = [], []
    for i in range(runs):
        a = measure_one(empty_data, os.path.join(tmp, "empty-mirror"))
        b = measure_one(seeded_data, os.path.join(tmp, "seeded-mirror"))
        empty_times.append(a)
        seeded_times.append(b)
        print(f"  pair {i + 1:2d}: empty {a:7.1f} ms | seeded {b:7.1f} ms | delta {b - a:+6.1f} ms")
    med_a, med_b = statistics.median(empty_times), statistics.median(seeded_times)
    print(f"empty  median: {med_a:.0f} ms (min {min(empty_times):.0f}, max {max(empty_times):.0f})")
    print(f"seeded median: {med_b:.0f} ms (min {min(seeded_times):.0f}, max {max(seeded_times):.0f})")
    print(f"delta (seeded - empty): {med_b - med_a:+.0f} ms")
    print("target §15: < 1500 ms -", "met" if med_b < 1500 else "NOT met")
PY

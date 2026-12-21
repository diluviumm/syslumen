#!/usr/bin/env python3
"""Fail when a benchmark regresses past a tolerance.

Compares the bench targets (parser, query, diff, insights - all criterion
harnesses run with `--output-format bencher`) with `benches/baseline.txt`
(one `name=ns` per line). A baseline entry that did not run counts as a
failure, so the gate can never pass by skipping a benchmark. The baseline is
machine-specific: rerun the benchmarks and update it on the machine whose
numbers matter.

Usage:
  for b in parser query diff insights; do cargo bench --bench $b -- --output-format bencher; done > bench.log
  python3 benches/check_regression.py bench.log

With no log file the benchmarks are run first. Exit code 1 means at least one
benchmark regressed past the tolerance (default 25%) or is missing.
"""

import argparse
import re
import subprocess
import sys
from pathlib import Path

LINE = re.compile(r"^test (.+?) \.\.\. bench:\s+([\d,]+) ns/iter")

# The criterion targets; `cargo bench` alone would also run the lib's libtest
# harness, which rejects criterion's --output-format flag.
BENCHES = ["parser", "query", "diff", "insights"]


def parse_bencher(text: str) -> dict[str, int]:
    results: dict[str, int] = {}
    for line in text.splitlines():
        match = LINE.match(line.strip())
        if match:
            results[match.group(1)] = int(match.group(2).replace(",", ""))
    return results


def load_baseline(path: Path) -> dict[str, int]:
    baseline: dict[str, int] = {}
    for line in path.read_text().splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        name, _, value = line.rpartition("=")
        baseline[name] = int(value)
    return baseline


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", nargs="?", help="bench output; omit to run the benchmarks")
    parser.add_argument("--tolerance", type=float, default=0.25)
    parser.add_argument("--baseline", default=str(Path(__file__).with_name("baseline.txt")))
    args = parser.parse_args()

    if args.log:
        text = Path(args.log).read_text()
    else:
        text = ""
        for bench in BENCHES:
            text += subprocess.run(
                [
                    "cargo",
                    "bench",
                    "--bench",
                    bench,
                    "--",
                    "--output-format",
                    "bencher",
                ],
                check=True,
                capture_output=True,
                text=True,
            ).stdout

    baseline = load_baseline(Path(args.baseline))
    results = parse_bencher(text)
    if not results:
        print("no benchmark results found", file=sys.stderr)
        return 1

    regressed = []
    missing = []
    print(f"{'benchmark':<28} {'baseline':>10} {'measured':>10} {'delta':>8}")
    for name, base in baseline.items():
        measured = results.get(name)
        if measured is None:
            missing.append(name)
            print(f"{name:<28} {base:>10} {'missing':>10} {'-':>8}")
            continue
        delta = (measured - base) / base
        flag = ""
        if delta > args.tolerance:
            flag = "  REGRESSED"
            regressed.append(name)
        print(f"{name:<28} {base:>10} {measured:>10} {delta:>+7.1%}{flag}")

    if missing:
        print(f"\n{len(missing)} baseline benchmark(s) did not run: {', '.join(missing)}")
        return 1
    if regressed:
        print(f"\n{len(regressed)} benchmark(s) regressed past {args.tolerance:.0%}")
        return 1
    print("\nall benchmarks within tolerance")
    return 0


if __name__ == "__main__":
    sys.exit(main())

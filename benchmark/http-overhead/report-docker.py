#!/usr/bin/env python3
import re
import statistics
import sys
from pathlib import Path

results = Path(sys.argv[1])
discard = int(sys.argv[2]) if len(sys.argv) > 2 else 0
servers = [
    ("axum-direct", "Axum direct"),
    ("axum-direct-st", "Axum direct (current_thread)"),
    ("axum-correlation", "Axum + correlation"),
    ("actix-direct", "Actix direct"),
    ("actix-correlation", "Actix + correlation"),
    ("nakara-core-http", "Nakara (Axum adapter)"),
    ("nakara-actix-http", "Nakara (Actix adapter)"),
    ("hyper-direct-st", "hyper direct (current_thread, no router)"),
    ("actix-noroute", "Actix direct (no router)"),
]


def rounds(name):
    return sorted(
        results.glob(f"{name}-round*-wrk.txt"),
        key=lambda path: int(re.search(r"round(\d+)", path.name).group(1)),
    )[discard:]


def parse(path):
    text = path.read_text()
    rps = float(re.search(r"Requests/sec:\s+([\d.]+)", text).group(1))
    p99 = re.search(r"99%\s+([\d.]+\w+)", text).group(1)
    errors = re.search(r"Non-2xx or 3xx responses:\s+(\d+)", text)
    rss_file = path.with_name(path.name.replace("-wrk.txt", "-rss.txt"))
    rss = 0.0
    if rss_file.exists():
        found = re.search(r"VmHWM:\s+(\d+)\s+kB", rss_file.read_text())
        rss = int(found.group(1)) / 1024 if found else 0.0
    state_file = path.with_name(path.name.replace("-wrk.txt", "-state.txt"))
    killed = state_file.exists() and "oom=true" in state_file.read_text()
    return rps, p99, rss, int(errors.group(1)) if errors else 0, killed


print("# HTTP overhead benchmark, 1 CPU and 1 GB per server\n")
print((results / "environment.txt").read_text().replace("\n", "  \n"))
print(f"Warm-up rounds discarded per server: {discard}  \n")
print("| Server | Runs (req/s) | Median req/s | p99 | Peak RSS (MiB) | Spread |")
print("|---|---|---:|---|---:|---:|")
medians = {}
problems = []
for name, label in servers:
    parsed = [parse(path) for path in rounds(name)]
    if not parsed:
        continue
    values = [item[0] for item in parsed]
    medians[name] = statistics.median(values)
    spread = (max(values) - min(values)) / medians[name] * 100
    for item in parsed:
        if item[3]:
            problems.append(f"{label}: {item[3]} non-2xx responses")
        if item[4]:
            problems.append(f"{label}: container OOM-killed")
    print(
        f"| {label} | {' / '.join(f'{v:,.0f}' for v in values)} | {medians[name]:,.0f} "
        f"| {' / '.join(item[1] for item in parsed)} "
        f"| {statistics.median(item[2] for item in parsed):.2f} | {spread:.1f}% |"
    )

print()
for name, label in [("nakara-core-http", "Nakara (Axum adapter)"), ("nakara-actix-http", "Nakara (Actix adapter)")]:
    if name not in medians:
        continue
    for other, other_label in servers[:5]:
        if other in medians:
            print(f"{label} vs {other_label}: {(medians[name] / medians[other] - 1) * 100:+.1f}%")
if "nakara-core-http" in medians and "nakara-actix-http" in medians:
    print(
        f"Nakara Actix adapter vs Axum adapter: "
        f"{(medians['nakara-actix-http'] / medians['nakara-core-http'] - 1) * 100:+.1f}%"
    )
if problems:
    print("\nProblems:", "; ".join(sorted(set(problems))))

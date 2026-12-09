#!/usr/bin/env python3
import re
import sys
from pathlib import Path

results = Path(sys.argv[1])

def metric(name):
    text = (results / f"{name}-wrk.txt").read_text()
    rps = float(re.search(r"Requests/sec:\s+([\d.]+)", text).group(1))
    latency = re.search(r"\s(\d+(?:\.\d+)?)(us|ms)\s+\d+(?:\.\d+)?%", text)
    rss = [int(value) for value in (results / f"{name}-rss-kb.txt").read_text().split()]
    binary = int((results / f"{name}-bytes.txt").read_text())
    build = float((results / f"{name}-clean-build-seconds.txt").read_text())
    return rps, max(rss, default=0), binary, build

axum = metric("axum-direct")
axum_correlation = metric("axum-correlation")
actix = metric("actix-direct")
actix_correlation = metric("actix-correlation")
nakara = metric("nakara-core-http")
nakara_actix = metric("nakara-actix-http")
delta = (nakara[0] / axum[0] - 1) * 100 if axum[0] else 0
matched_delta = (nakara[0] / axum_correlation[0] - 1) * 100 if axum_correlation[0] else 0
print("# HTTP overhead benchmark\n")
print("| Server | Requests/s | Peak RSS (MiB) | Release binary (MiB) | Clean release build (s) |")
print("|---|---:|---:|---:|---:|")
for name, values in [("Axum direct", axum), ("Axum + correlation", axum_correlation), ("Actix direct", actix), ("Actix + correlation", actix_correlation), ("Nakara core + HTTP (Axum adapter)", nakara), ("Nakara core + HTTP (Actix adapter)", nakara_actix)]:
    print(f"| {name} | {values[0]:,.2f} | {values[1] / 1024:.2f} | {values[2] / 1024 / 1024:.2f} | {values[3]:.2f} |")
print(f"\nNakara RPS difference from direct Axum: {delta:+.2f}%.")
print(f"Nakara RPS difference from Axum + correlation: {matched_delta:+.2f}%.")
print(f"Nakara RPS difference from direct Actix: {(nakara[0] / actix[0] - 1) * 100:+.2f}%.")
print(f"Nakara RPS difference from Actix + correlation: {(nakara[0] / actix_correlation[0] - 1) * 100:+.2f}%.")
print(f"Nakara (Actix adapter) RPS difference from direct Actix: {(nakara_actix[0] / actix[0] - 1) * 100:+.2f}%.")
print(f"Nakara (Actix adapter) RPS difference from Actix + correlation: {(nakara_actix[0] / actix_correlation[0] - 1) * 100:+.2f}%.")
print(f"Nakara Actix adapter vs Axum adapter: {(nakara_actix[0] / nakara[0] - 1) * 100:+.2f}%.")

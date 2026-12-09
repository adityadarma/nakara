#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
benchmark="$root/benchmark"
port="${BENCHMARK_PORT:-3201}"
threads="${BENCHMARK_WRK_THREADS:-1}"
connections="${BENCHMARK_CONNECTIONS:-32}"
duration="${BENCHMARK_DURATION:-15s}"
results="$benchmark/results/http-overhead-$(date +%Y%m%d-%H%M%S)"
target="${CARGO_TARGET_DIR:-$root/target/benchmark-http-overhead}"

command -v wrk >/dev/null || { echo "wrk is required" >&2; exit 1; }
command -v python3 >/dev/null || { echo "python3 is required" >&2; exit 1; }

mkdir -p "$results" "$target"

echo "Measuring clean release builds"
python3 "$benchmark/http-overhead/build.py" "$root" "$results"

run_server() {
  local name="$1"
  local binary="$target/release/$name"
  local samples="$results/$name-rss-kb.txt"
  : > "$samples"
  BENCHMARK_PORT="$port" "$binary" >"$results/$name-server.log" 2>&1 &
  local pid=$!
  local sampler
  cleanup() { kill "$pid" "$sampler" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; }
  trap cleanup RETURN
  for _ in $(seq 1 120); do curl -fsS "http://127.0.0.1:$port/ping" >/dev/null 2>&1 && break; sleep 0.05; done
  curl -fsS "http://127.0.0.1:$port/ping" >/dev/null || { cat "$results/$name-server.log" >&2; exit 1; }
  (while kill -0 "$pid" 2>/dev/null; do ps -o rss= -p "$pid" | tr -d ' '; sleep 0.05; done) >"$samples" &
  sampler=$!
  wrk -t"$threads" -c"$connections" -d"$duration" --latency "http://127.0.0.1:$port/ping" | tee "$results/$name-wrk.txt"
  cleanup
  trap - RETURN
}

echo "Building release binaries (incremental target: $target)"
CARGO_TARGET_DIR="$target" cargo build --release --manifest-path "$benchmark/Cargo.toml" -p nakara-http-overhead-benchmark --bins 2>&1 | tee "$results/build-incremental.log"
for binary in axum-direct axum-correlation actix-direct actix-correlation nakara-core-http nakara-actix-http; do stat -f '%z' "$target/release/$binary" >"$results/$binary-bytes.txt"; done
run_server axum-direct
run_server axum-correlation
run_server actix-direct
run_server actix-correlation
run_server nakara-core-http
run_server nakara-actix-http

python3 "$benchmark/http-overhead/report.py" "$results" | tee "$results/summary.md"
printf 'Results: %s\n' "$results"

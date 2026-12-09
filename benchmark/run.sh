#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
benchmark="$root/benchmark"
port="${BENCHMARK_PORT:-3102}"
workers="${BENCHMARK_WORKERS:-1}"
pool_size="${BENCHMARK_POOL_SIZE:-1}"
connections="${BENCHMARK_CONNECTIONS:-32}"
duration="${BENCHMARK_DURATION:-15s}"
threads="${BENCHMARK_WRK_THREADS:-1}"
results="$benchmark/results/$(date +%Y%m%d-%H%M%S)"

command -v docker >/dev/null || { echo "docker is required" >&2; exit 1; }
command -v wrk >/dev/null || { echo "wrk is required" >&2; exit 1; }

[[ "$workers" == "1" ]] || echo "Using $workers Tokio workers; default is 1."
[[ "$pool_size" == "1" ]] || echo "Using database pool size $pool_size; default is 1."

mkdir -p "$results"
docker compose -f "$benchmark/docker-compose.yml" up -d --wait

cleanup() {
  if [[ -n "${server_pid:-}" ]] && kill -0 "$server_pid" 2>/dev/null; then
    kill "$server_pid" 2>/dev/null || true
    wait "$server_pid" 2>/dev/null || true
  fi
  docker compose -f "$benchmark/docker-compose.yml" down -v >/dev/null 2>&1 || true
}
trap cleanup EXIT

(
  cd "$root"
  BENCHMARK_PORT="$port" BENCHMARK_WORKERS="$workers" BENCHMARK_POOL_SIZE="$pool_size" \
    cargo run --release --manifest-path "$benchmark/Cargo.toml" -p nakara-benchmark-server
) >"$results/server.log" 2>&1 &
server_pid=$!

for _ in $(seq 1 120); do
  curl -fsS "http://127.0.0.1:$port/ping" >/dev/null 2>&1 && break
  sleep 0.25
done
curl -fsS "http://127.0.0.1:$port/ping" >/dev/null || { cat "$results/server.log" >&2; exit 1; }

endpoints=(ping sqlite postgres mariadb redis)
if [[ -n "${S3_BUCKET:-}" && -n "${AWS_REGION:-}" ]]; then
  curl -fsS "http://127.0.0.1:$port/s3" >/dev/null
  endpoints+=(s3)
fi

for endpoint in "${endpoints[@]}"; do
  endpoint_connections="$connections"
  endpoint_duration="$duration"
  if [[ "$endpoint" == "s3" ]]; then
    endpoint_connections="${BENCHMARK_S3_CONNECTIONS:-4}"
    endpoint_duration="${BENCHMARK_S3_DURATION:-20s}"
  fi
  wrk -t"$threads" -c"$endpoint_connections" -d"$endpoint_duration" --latency \
    "http://127.0.0.1:$port/$endpoint" | tee "$results/$endpoint.txt"
done

printf 'Results: %s\n' "$results"

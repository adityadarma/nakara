#!/usr/bin/env bash
# Runs every server in its own container limited to 1 CPU and 1 GB, and `wrk`
# in a separate 1-CPU container that shares the server's network namespace
# (the servers bind 127.0.0.1). Linux binaries come from BENCHMARK_BIN_DIR,
# built in a `rust` container; see benchmark/README.md.
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
bin_dir="${BENCHMARK_BIN_DIR:?set BENCHMARK_BIN_DIR to the directory of Linux release binaries}"
rounds="${BENCHMARK_ROUNDS:-3}"
discard="${BENCHMARK_DISCARD:-0}"
connections="${BENCHMARK_CONNECTIONS:-32}"
duration="${BENCHMARK_DURATION:-15}"
wrk_threads="${BENCHMARK_WRK_THREADS:-1}"
server_cpus="${BENCHMARK_SERVER_CPUS:-1}"
server_memory="${BENCHMARK_SERVER_MEMORY:-1g}"
wrk_cpus="${BENCHMARK_WRK_CPUS:-1}"
server_image="${BENCHMARK_SERVER_IMAGE:-rust:1.100-slim}"
wrk_image="${BENCHMARK_WRK_IMAGE:-nakara-bench-wrk}"
results="$root/benchmark/results/http-overhead-docker-$(date +%Y%m%d-%H%M%S)"
if [ -n "${BENCHMARK_SERVERS:-}" ]; then read -r -a servers <<<"$BENCHMARK_SERVERS"; else servers=(axum-direct axum-correlation actix-direct actix-correlation nakara-core-http nakara-actix-http); fi

command -v docker >/dev/null || { echo "docker is required" >&2; exit 1; }
for name in "${servers[@]}"; do
  [ -x "$bin_dir/$name" ] || { echo "missing binary $bin_dir/$name" >&2; exit 1; }
done
mkdir -p "$results"
container="nakara-bench-server"
cleanup() { docker rm -f "$container" >/dev/null 2>&1 || true; }
trap cleanup EXIT

{
  echo "server: --cpus=$server_cpus --memory=$server_memory"
  echo "wrk: --cpus=$wrk_cpus, threads=$wrk_threads, connections=$connections, duration=${duration}s"
  docker info --format 'docker host: {{.NCPU}} cpus, {{.MemTotal}} bytes, {{.OperatingSystem}}, {{.Architecture}}'
} | tee "$results/environment.txt"

for round in $(seq 1 "$rounds"); do
  for name in "${servers[@]}"; do
    cleanup
    docker run -d --name "$container" --cpus="$server_cpus" --memory="$server_memory" --memory-swap="$server_memory" \
      -e BENCHMARK_PORT=3201 -v "$bin_dir/$name":/server:ro "$server_image" /server >/dev/null
    for _ in $(seq 1 100); do
      docker run --rm --network "container:$container" "$wrk_image" curl -fsS http://127.0.0.1:3201/ping >/dev/null 2>&1 && break
      sleep 0.1
    done
    docker run --rm --cpus="$wrk_cpus" --network "container:$container" "$wrk_image" \
      wrk -t"$wrk_threads" -c"$connections" -d"${duration}s" --latency http://127.0.0.1:3201/ping \
      >"$results/$name-round$round-wrk.txt" 2>&1
    docker exec "$container" grep -E '^(VmHWM|Threads)' /proc/1/status >"$results/$name-round$round-rss.txt" 2>&1 || true
    status="$(docker inspect -f '{{.State.Status}} oom={{.State.OOMKilled}}' "$container")"
    echo "round $round $name: $(awk '/Requests\/sec/ {print $2}' "$results/$name-round$round-wrk.txt") req/s ($status)"
    echo "$status" >"$results/$name-round$round-state.txt"
  done
done
cleanup
stat -f '%z' "$bin_dir"/* >/dev/null 2>&1 && for name in "${servers[@]}"; do stat -f '%z' "$bin_dir/$name" >"$results/$name-bytes.txt"; done

python3 "$root/benchmark/http-overhead/report-docker.py" "$results" "$discard" | tee "$results/summary.md"
printf 'Results: %s\n' "$results"

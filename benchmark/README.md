# Nakara benchmark

Reproducible HTTP and backend benchmark for the full Nakara facade.

## HTTP framework overhead: Nakara core + HTTP vs Axum and Actix Web

`http-overhead/` compares identical `GET /ping -> "pong"` servers. The Nakara
variant builds an `Application`, starts an `HttpKernel`, and includes its normal
request context and scoped-container middleware. The Axum variant uses the same
Axum version and Tokio runtime but has no Nakara middleware. Actix Web (4.x,
its own runtime) is measured the same way. Each framework has a `direct` server
and a `correlation` server that adds only an `x-request-id` middleware, which is
the fair counterpart of Nakara's request ID handling. `nakara-actix-http`
runs the same Nakara pipeline on the Actix adapter (`ActixAdapter`), so
`nakara-core-http` (Axum adapter) and `nakara-actix-http` differ only in the
server.

```bash
./benchmark/http-overhead/run.sh
```

It writes raw `wrk` output, sampled peak RSS, release binary sizes, isolated
clean release-build timings, and a `summary.md` to
`benchmark/results/http-overhead-<timestamp>/`. Use the same
machine, power mode, `BENCHMARK_WRK_THREADS`, `BENCHMARK_CONNECTIONS`, and
`BENCHMARK_DURATION` for every comparison. This measures steady-state routing
overhead only; it does not compare database, session, logging, or application
provider work.

## What it measures

| Endpoint | Operation |
|---|---|
| `/ping` | HTTP routing only |
| `/sqlite` | SQLite `SELECT` |
| `/postgres` | PostgreSQL Docker `SELECT` |
| `/mariadb` | MariaDB Docker `SELECT` |
| `/redis` | Redis Docker cache `GET` and JSON deserialize |
| `/s3` | AWS S3 `PUT`, `GET`, and `DELETE` under `nakara-benchmark/requests/` |

The runner starts PostgreSQL, MariaDB, and Redis with Docker Compose, waits for health checks, and removes their volumes when it exits.

## Requirements

- Rust stable
- Docker Desktop / Docker Engine
- [`wrk`](https://github.com/wg/wrk)
- `curl`

## Run

Default: exactly one Tokio worker, one connection in every database pool, and
one `wrk` thread.

```bash
./benchmark/run.sh
```

Five Tokio workers and five database connections per pool:

```bash
BENCHMARK_WORKERS=5 BENCHMARK_POOL_SIZE=5 ./benchmark/run.sh
```

The runner defaults to one `wrk` thread. This limits the load generator to one execution thread, but macOS does not offer portable CPU affinity through this script; five Tokio workers can run on different logical CPUs.

## Optional S3 benchmark

The runner never stores credentials. Export them in the invoking shell:

```bash
export AWS_ACCESS_KEY_ID='...'
export AWS_SECRET_ACCESS_KEY='...'
export AWS_REGION='ap-southeast-1'
export S3_BUCKET='your-test-bucket'
./benchmark/run.sh
```

S3 runs only when `S3_BUCKET` and `AWS_REGION` exist. It creates and removes objects only below:

```text
nakara-benchmark/requests/
```

Use a dedicated test bucket and rotate credentials that have been exposed.

## Tunables

| Variable | Default | Meaning |
|---|---:|---|
| `BENCHMARK_WORKERS` | `1` | Tokio server worker threads |
| `BENCHMARK_POOL_SIZE` | `1` | Connections in each database pool |
| `BENCHMARK_WRK_THREADS` | `1` | `wrk` load-generator threads |
| `BENCHMARK_CONNECTIONS` | `32` | Concurrent connections except S3 |
| `BENCHMARK_DURATION` | `15s` | Duration except S3 |
| `BENCHMARK_S3_CONNECTIONS` | `4` | S3 concurrent requests |
| `BENCHMARK_S3_DURATION` | `20s` | S3 duration |

Raw `wrk` reports and server logs are written to `benchmark/results/<timestamp>/`. This directory is ignored by Git.

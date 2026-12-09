use std::{
    env,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use axum::{Router, extract::State, http::StatusCode, routing::get};
use nakara::{
    cache::{Cache, RedisCache, get_json, set_json},
    database::{ConnectionConfig, Database, DatabaseDriver, connect_pool},
    redis::RedisConnectionConfig,
    storage::{S3DiskConfig, S3Storage, Storage, WriteOptions},
};
use serde_json::json;

const SQLITE_PATH: &str = "benchmark/data/benchmark.db";

#[derive(Clone)]
struct Services {
    sqlite: Database,
    postgres: Database,
    mariadb: Database,
    cache: Arc<dyn Cache>,
    s3: Option<Arc<dyn Storage>>,
    sequence: Arc<AtomicU64>,
}

fn main() {
    let workers = setting("BENCHMARK_WORKERS", 1_usize);
    let pool_size = setting("BENCHMARK_POOL_SIZE", 1_u32);
    let port = setting("BENCHMARK_PORT", 3102_u16);

    // Tokio's attribute requires a literal worker count. The runtime created
    // here preserves the same one-worker/five-worker scenarios dynamically.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(workers)
        .enable_all()
        .build()
        .expect("benchmark Tokio runtime must start");
    runtime.block_on(serve(port, pool_size));
}

async fn serve(port: u16, pool_size: u32) {
    std::fs::create_dir_all("benchmark/data").expect("benchmark data directory must exist");
    let sqlite = database(
        ConnectionConfig::new(DatabaseDriver::Sqlite)
            .database(SQLITE_PATH)
            .max_connections(pool_size),
    )
    .await;
    // SQLx's Any driver needs sslmode disabled for the local Postgres Docker
    // service. Application configs continue to use explicit connection fields.
    let postgres = database(
        ConnectionConfig::new(DatabaseDriver::Postgres)
            .url("postgres://benchmark:benchmark@127.0.0.1:15432/benchmark?sslmode=disable")
            .max_connections(pool_size),
    )
    .await;
    let mariadb = database(
        ConnectionConfig::new(DatabaseDriver::Mariadb)
            .host("127.0.0.1")
            .port(13306)
            .username("benchmark")
            .password("benchmark")
            .database("benchmark")
            .max_connections(pool_size),
    )
    .await;
    for database in [&sqlite, &postgres, &mariadb] {
        database
            .execute_trusted(
                "CREATE TABLE IF NOT EXISTS products (id INTEGER PRIMARY KEY, name VARCHAR(255) NOT NULL)",
            )
            .await
            .expect("benchmark table must exist");
        let _ = database
            .execute_trusted(
                "INSERT INTO products (id, name) VALUES (1, 'benchmark product') ON CONFLICT DO NOTHING",
            )
            .await;
        let _ = database
            .execute_trusted(
                "INSERT IGNORE INTO products (id, name) VALUES (1, 'benchmark product')",
            )
            .await;
    }

    let redis = RedisConnectionConfig::new()
        .host("127.0.0.1")
        .port(16379)
        .database(15_u32)
        .client()
        .expect("Redis benchmark client configuration must be valid");
    let cache: Arc<dyn Cache> = Arc::new(RedisCache::new(redis, "nakara-benchmark:"));
    set_json(
        cache.as_ref(),
        "product:1",
        &json!({"id": 1, "name": "benchmark product"}),
        Duration::from_secs(60),
    )
    .await
    .expect("Redis benchmark data must be written");

    let s3 = match (env::var("S3_BUCKET"), env::var("AWS_REGION")) {
        (Ok(bucket), Ok(region)) => Some(Arc::new(
            S3Storage::new(
                &S3DiskConfig::new(bucket)
                    .region(region)
                    .prefix("nakara-benchmark"),
            )
            .expect("S3 benchmark configuration must be valid"),
        ) as Arc<dyn Storage>),
        _ => None,
    };

    let services = Services {
        sqlite,
        postgres,
        mariadb,
        cache,
        s3,
        sequence: Arc::new(AtomicU64::new(0)),
    };
    let router = Router::new()
        .route("/ping", get(|| async { "pong" }))
        .route("/sqlite", get(sqlite_handler))
        .route("/postgres", get(postgres_handler))
        .route("/mariadb", get(mariadb_handler))
        .route("/redis", get(redis_handler))
        .route("/s3", get(s3_handler))
        .with_state(services);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
        .await
        .expect("benchmark port must be available");
    axum::serve(listener, router)
        .await
        .expect("benchmark server must run");
}

fn setting<T: std::str::FromStr>(name: &str, default: T) -> T {
    env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

async fn database(config: ConnectionConfig) -> Database {
    Database::new(
        connect_pool(&config)
            .await
            .expect("benchmark database connection must open"),
    )
}

async fn select(database: Database) -> &'static str {
    database
        .execute_trusted("SELECT name FROM products WHERE id = 1")
        .await
        .expect("benchmark query must succeed");
    "product"
}

async fn sqlite_handler(State(services): State<Services>) -> &'static str {
    select(services.sqlite).await
}

async fn postgres_handler(State(services): State<Services>) -> &'static str {
    select(services.postgres).await
}

async fn mariadb_handler(State(services): State<Services>) -> &'static str {
    select(services.mariadb).await
}

async fn redis_handler(State(services): State<Services>) -> &'static str {
    let value: Option<serde_json::Value> = get_json(services.cache.as_ref(), "product:1")
        .await
        .expect("Redis cache read must succeed");
    assert!(value.is_some());
    "product"
}

async fn s3_handler(
    State(services): State<Services>,
) -> Result<&'static str, (StatusCode, &'static str)> {
    let storage = services.s3.as_ref().ok_or_else(|| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "S3_BUCKET and AWS_REGION are required",
        )
    })?;
    let object = format!(
        "requests/{}.txt",
        services.sequence.fetch_add(1, Ordering::Relaxed)
    );
    storage
        .write(&object, b"benchmark".to_vec(), WriteOptions::default())
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "S3 write failed"))?;
    let contents = storage
        .read(&object)
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "S3 read failed"))?;
    storage
        .delete(&object)
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "S3 delete failed"))?;
    if contents != b"benchmark" {
        return Err((StatusCode::INTERNAL_SERVER_ERROR, "S3 content mismatch"));
    }
    Ok("object")
}

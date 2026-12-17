#![cfg(feature = "redis")]

use std::{
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use chrono::{DateTime, Utc};
use nakara_core::Container;
use nakara_schedule::{
    RedisScheduleStore, RedisScheduleStoreConfig, Schedule, ScheduleConfig, ScheduleContext,
    ScheduleFuture, ScheduleManager, ScheduledTask,
};
use redis::Client;

struct WriteAndSleep {
    file: PathBuf,
    sleep: Duration,
}

impl ScheduledTask for WriteAndSleep {
    fn name(&self) -> &'static str {
        "multi.process"
    }

    fn run<'a>(&'a self, context: ScheduleContext<'a>) -> ScheduleFuture<'a> {
        Box::pin(async move {
            let mut file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.file)?;
            writeln!(
                file,
                "{} {}",
                std::process::id(),
                context.scheduled_at.timestamp()
            )?;
            file.flush()?;
            tokio::time::sleep(self.sleep).await;
            Ok(())
        })
    }
}

/// Spawned by the parent tests as a separate OS process.
#[test]
fn process_child() {
    if std::env::var_os("NAKARA_SCHEDULE_CHILD").is_none() {
        return;
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let url = std::env::var("NAKARA_TEST_REDIS_URL").unwrap();
        let namespace = std::env::var("NAKARA_SCHEDULE_NAMESPACE").unwrap();
        let output = PathBuf::from(std::env::var_os("NAKARA_SCHEDULE_OUTPUT").unwrap());
        let sleep = Duration::from_millis(
            std::env::var("NAKARA_SCHEDULE_SLEEP_MS")
                .unwrap()
                .parse()
                .unwrap(),
        );
        let at = DateTime::parse_from_rfc3339(&std::env::var("NAKARA_SCHEDULE_AT").unwrap())
            .unwrap()
            .with_timezone(&Utc);
        let mode = std::env::var("NAKARA_SCHEDULE_MODE").unwrap();
        let mut schedule = Schedule::new(WriteAndSleep {
            file: output,
            sleep,
        });
        match mode.as_str() {
            "leader" => schedule = schedule.on_one_server(),
            "overlap" => schedule = schedule.without_overlapping(),
            other => panic!("unknown child mode {other}"),
        }
        let config = ScheduleConfig::new("redis")
            .store(
                "redis",
                RedisScheduleStoreConfig::new().namespace(namespace.clone()),
            )
            .lease_seconds(3)
            .occurrence_seconds(300);
        let store = Arc::new(RedisScheduleStore::new(
            Client::open(url).unwrap(),
            namespace,
        ));
        let report = ScheduleManager::from_parts(
            vec![schedule],
            chrono_tz::UTC,
            &config,
            store,
            Container::new(),
        )
        .unwrap()
        .run_tick(at)
        .await
        .unwrap();
        assert_eq!(report.occurrences.len(), 1);
    });
}

fn spawn(mode: &str, namespace: &str, output: &Path, at: &str, sleep_ms: u64) -> Child {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "process_child", "--nocapture"])
        .env("NAKARA_SCHEDULE_CHILD", "1")
        .env("NAKARA_SCHEDULE_MODE", mode)
        .env("NAKARA_SCHEDULE_NAMESPACE", namespace)
        .env("NAKARA_SCHEDULE_OUTPUT", output)
        .env("NAKARA_SCHEDULE_AT", at)
        .env("NAKARA_SCHEDULE_SLEEP_MS", sleep_ms.to_string())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

fn wait_for_lines(path: &Path, count: usize, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if lines(path).len() >= count {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("timed out waiting for {count} lines in {}", path.display());
}

fn lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn scratch(name: &str) -> (PathBuf, String) {
    let id = nakara_core::CorrelationId::new();
    let directory = std::env::temp_dir().join(format!("nakara-schedule-{name}-{id}"));
    std::fs::create_dir_all(&directory).unwrap();
    (
        directory.join("runs.log"),
        format!("nakara-schedule-test:{id}"),
    )
}

fn redis_available() -> bool {
    std::env::var("NAKARA_TEST_REDIS_URL").is_ok()
}

#[test]
fn two_processes_launch_one_one_server_occurrence() {
    if !redis_available() {
        return;
    }
    let (output, namespace) = scratch("leader");
    let at = "2027-01-01T00:00:00Z";
    let mut first = spawn("leader", &namespace, &output, at, 100);
    let mut second = spawn("leader", &namespace, &output, at, 100);
    assert!(first.wait().unwrap().success());
    assert!(second.wait().unwrap().success());
    assert_eq!(lines(&output).len(), 1);
    let _ = std::fs::remove_dir_all(output.parent().unwrap());
}

#[test]
fn overlap_lease_releases_normally_and_recovers_after_process_death() {
    if !redis_available() {
        return;
    }
    let (output, namespace) = scratch("overlap");
    let mut first = spawn(
        "overlap",
        &namespace,
        &output,
        "2027-01-01T00:00:00Z",
        1_000,
    );
    wait_for_lines(&output, 1, Duration::from_secs(5));
    let mut overlapping = spawn("overlap", &namespace, &output, "2027-01-01T00:01:00Z", 10);
    assert!(overlapping.wait().unwrap().success());
    assert_eq!(lines(&output).len(), 1, "overlapping process ran");
    assert!(first.wait().unwrap().success());

    let mut after_release = spawn("overlap", &namespace, &output, "2027-01-01T00:02:00Z", 10);
    assert!(after_release.wait().unwrap().success());
    assert_eq!(lines(&output).len(), 2, "normal release did not free lease");

    let mut killed = spawn(
        "overlap",
        &namespace,
        &output,
        "2027-01-01T00:03:00Z",
        30_000,
    );
    wait_for_lines(&output, 3, Duration::from_secs(5));
    killed.kill().unwrap();
    let _ = killed.wait();
    thread::sleep(Duration::from_millis(3_300));
    let mut recovered = spawn("overlap", &namespace, &output, "2027-01-01T00:04:00Z", 10);
    assert!(recovered.wait().unwrap().success());
    assert_eq!(lines(&output).len(), 4, "TTL did not recover killed lease");
    let _ = std::fs::remove_dir_all(output.parent().unwrap());
}

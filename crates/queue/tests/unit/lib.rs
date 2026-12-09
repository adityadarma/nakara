// Compiled as a child module to retain access to crate-private details.
use super::*;

struct Basic;
impl Queue for Basic {
    fn push<'a>(&'a self, _: &'a Envelope) -> QueueFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }
    fn claim<'a>(&'a self, _: Duration) -> QueueFuture<'a, Option<Claim>> {
        Box::pin(async { Ok(None) })
    }
    fn finish<'a>(&'a self, _: &'a Claim, _: Outcome) -> QueueFuture<'a, bool> {
        Box::pin(async { Ok(false) })
    }
    fn failed<'a>(&'a self) -> QueueFuture<'a, Vec<FailedJob>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn retry<'a>(&'a self, _: Option<&'a str>) -> QueueFuture<'a, usize> {
        Box::pin(async { Ok(0) })
    }
}

#[tokio::test]
async fn backend_without_stats_returns_typed_unsupported() {
    let error = Basic.stats().await.unwrap_err();
    let unsupported = error.downcast_ref::<Unsupported>().unwrap();
    assert_eq!(
        unsupported,
        &Unsupported {
            operation: "stats",
            reason: "this queue backend does not implement it",
        }
    );
}

#[test]
fn previous_envelope_format_still_parses() {
    let job: Envelope = serde_json::from_str(
        r#"{"id":"1","name":"demo","payload":{},"attempts":1,"max_attempts":3}"#,
    )
    .unwrap();
    assert_eq!(job.last_error, None);
    assert!(!job.correlation_id.as_str().is_empty());
    assert!(!serde_json::to_string(&job).unwrap().contains("last_error"));
    assert_eq!(envelope("x", &(), 0).unwrap().max_attempts, 1);
}

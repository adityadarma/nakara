// Compiled as a child module to retain access to crate-private details.
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

use nakara_core::{Config, Container, ExecutionMode, FrameworkError, Lifecycle};

use super::*;

struct UserRegistered {
    name: &'static str,
}

struct OrderPlaced;

async fn start(providers: Vec<Box<dyn Provider>>) -> Result<Lifecycle> {
    Lifecycle::start(
        ExecutionMode::Console,
        Config::default(),
        Container::new(),
        providers,
    )
    .await
}

struct Mailer {
    sent: Mutex<Vec<&'static str>>,
}

struct MailerProvider;

impl Provider for MailerProvider {
    fn name(&self) -> &'static str {
        "mailer"
    }

    fn register(&self, ctx: &mut RegisterContext<'_>) -> Result<()> {
        ctx.bind(Mailer {
            sent: Mutex::default(),
        });
        Ok(())
    }
}

#[tokio::test]
async fn provider_binds_the_emitter_with_its_listeners() {
    let count = Arc::new(AtomicUsize::new(0));
    let counted = count.clone();
    let provider = EventProvider::new().on(move |_: Arc<OrderPlaced>| {
        counted.fetch_add(1, Ordering::SeqCst);
        std::future::ready(())
    });
    let lifecycle = start(vec![Box::new(provider)]).await.unwrap();
    let emitter = lifecycle.container().resolve::<Emitter>().unwrap();
    emitter.emit(OrderPlaced).await;
    assert_eq!(count.load(Ordering::SeqCst), 1);
    lifecycle.shutdown();
}

#[tokio::test]
async fn listeners_registered_at_boot_can_use_services_of_any_provider() {
    // Listed before the provider that binds `Mailer`: `boot` runs after every
    // `register`, so the order does not matter.
    let events = EventProvider::new().listeners(|emitter, container| {
        let mailer = container.resolve::<Mailer>()?;
        emitter.on(move |event: Arc<UserRegistered>| {
            let mailer = mailer.clone();
            async move { mailer.sent.lock().unwrap().push(event.name) }
        });
        Ok(())
    });
    let lifecycle = start(vec![Box::new(events), Box::new(MailerProvider)])
        .await
        .unwrap();
    let emitter = lifecycle.container().resolve::<Emitter>().unwrap();
    emitter.emit(UserRegistered { name: "ana" }).await;
    let mailer = lifecycle.container().resolve::<Mailer>().unwrap();
    assert_eq!(*mailer.sent.lock().unwrap(), ["ana"]);
    lifecycle.shutdown();
}

#[tokio::test]
async fn on_listeners_run_before_those_registered_at_boot() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let first = seen.clone();
    let second = seen.clone();
    let provider = EventProvider::new()
        .listeners(move |emitter, _| {
            let seen = second.clone();
            emitter.on(move |_: Arc<OrderPlaced>| {
                seen.lock().unwrap().push("boot");
                std::future::ready(())
            });
            Ok(())
        })
        .on(move |_: Arc<OrderPlaced>| {
            first.lock().unwrap().push("on");
            std::future::ready(())
        });
    let lifecycle = start(vec![Box::new(provider)]).await.unwrap();
    let emitter = lifecycle.container().resolve::<Emitter>().unwrap();
    emitter.emit(OrderPlaced).await;
    assert_eq!(*seen.lock().unwrap(), ["on", "boot"]);
    lifecycle.shutdown();
}

#[tokio::test]
async fn a_failing_registrar_stops_startup() {
    let events = EventProvider::new().listeners(|_, container| {
        container.resolve::<Mailer>()?;
        Ok(())
    });
    let result = start(vec![Box::new(events)]).await;
    assert!(matches!(result, Err(FrameworkError::Configuration(_))));
}

#[tokio::test]
async fn two_event_providers_are_rejected() {
    let result = start(vec![
        Box::new(EventProvider::new()),
        Box::new(EventProvider::new()),
    ])
    .await;
    assert!(result.is_err());
}

#[test]
fn depends_on_names_the_providers_that_start_first() {
    let provider = EventProvider::new().depends_on(&["redis"]);
    assert_eq!(provider.dependencies(), ["redis"]);
}

#[cfg(feature = "scaffold")]
#[test]
fn the_provider_offers_the_generators() {
    let names: Vec<_> = EventProvider::new()
        .commands()
        .iter()
        .map(|command| command.name())
        .collect();
    assert_eq!(names, ["make:event", "make:listener"]);
}

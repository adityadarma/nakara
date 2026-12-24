// Compiled as a child module to retain access to crate-private details.
use nakara_core::{Provider, ProviderContext};

use super::*;
use crate::contract::{Body, Request, StatusCode};

fn get(uri: &str) -> HttpRequest {
    let (parts, ()) = ::http::Request::builder()
        .uri(uri)
        .body(())
        .unwrap()
        .into_parts();
    Request::new(parts, Body::new())
}

struct NeedsAuth;
impl Provider for NeedsAuth {
    fn name(&self) -> &'static str {
        "todos"
    }
    fn dependencies(&self) -> &'static [&'static str] {
        &["auth"]
    }
}

struct ChecksMode;
impl Provider for ChecksMode {
    fn name(&self) -> &'static str {
        "mode"
    }
    fn boot(&self, ctx: &ProviderContext<'_>) -> Result<()> {
        assert_eq!(ctx.mode(), ExecutionMode::Http);
        Ok(())
    }
}

#[tokio::test]
async fn missing_module_fails_before_binding_ports() {
    let app = Application::builder().build().await.unwrap();
    let result = HttpKernel::new(app)
        .provider(NeedsAuth)
        .into_application()
        .await;
    assert!(result.is_err_and(|error| error.to_string().contains("requires provider `auth`")));
}

#[tokio::test]
async fn modules_boot_in_http_mode() {
    let app = Application::builder().build().await.unwrap();
    assert!(
        HttpKernel::new(app)
            .provider(ChecksMode)
            .into_application()
            .await
            .is_ok()
    );
}

struct InitBindsValue;
struct FromInit(&'static str);
impl Provider for InitBindsValue {
    fn name(&self) -> &'static str {
        "init"
    }
    fn init<'a>(
        &'a self,
        mut ctx: nakara_core::InitContext<'a>,
    ) -> nakara_core::ProviderFuture<'a> {
        Box::pin(async move {
            assert_eq!(ctx.mode(), ExecutionMode::Http);
            ctx.bind(FromInit("ready"));
            Ok(())
        })
    }
}
struct InitRoutes;
impl Routes for InitRoutes {
    fn routes(&self, router: &mut AppRouter) {
        router.get(
            "/init",
            |crate::Inject(value): crate::Inject<FromInit>| async move { value.0 },
        );
    }
}

#[tokio::test]
async fn binds_application_and_keeps_own_values_over_base() {
    struct Value(&'static str);
    struct Reads;
    impl Provider for Reads {
        fn name(&self) -> &'static str {
            "reads"
        }
        fn register(&self, ctx: &mut nakara_core::RegisterContext<'_>) -> Result<()> {
            assert_eq!(ctx.resolve::<Application>()?.name(), "base-test");
            assert_eq!(ctx.resolve::<Value>()?.0, "own");
            assert!(ctx.contains::<u8>());
            Ok(())
        }
    }
    let app = Application::builder()
        .name("base-test")
        .build()
        .await
        .unwrap();
    let mut base = Container::new();
    base.bind(Value("base")).bind(7_u8);
    // `Reads::register` does the assertions; the router itself is unused.
    let _router = HttpKernel::new(app)
        .bind(Value("own"))
        .base_container(base)
        .provider(Reads)
        .into_application()
        .await
        .unwrap();
}

#[tokio::test]
async fn providers_bind_services_that_route_modules_read() {
    struct PlainProvider;
    struct Provided(&'static str);
    impl Provider for PlainProvider {
        fn name(&self) -> &'static str {
            "plain-provider"
        }
        fn register(&self, ctx: &mut nakara_core::RegisterContext<'_>) -> Result<()> {
            ctx.bind(Provided("provided"));
            Ok(())
        }
    }

    struct ProvidedRoutes;
    impl Routes for ProvidedRoutes {
        fn routes(&self, router: &mut AppRouter) {
            router.get(
                "/provided",
                |crate::Inject(value): crate::Inject<Provided>| async move { value.0 },
            );
        }
    }

    let app = Application::builder().build().await.unwrap();
    let application = HttpKernel::new(app)
        .provider(PlainProvider)
        .route(ProvidedRoutes)
        .into_application()
        .await
        .unwrap();
    let response = application.handle(get("/provided")).await;
    let body = response.body;
    assert_eq!(&body[..], b"provided");
    application.shutdown();
}

#[tokio::test]
async fn values_bound_in_init_reach_handlers() {
    let app = Application::builder().build().await.unwrap();
    let router = HttpKernel::new(app)
        .provider(InitBindsValue)
        .route(InitRoutes)
        .into_application()
        .await
        .unwrap();
    let response = router.handle(get("/init")).await;
    let body = response.body;
    assert_eq!(&body[..], b"ready");
}

#[tokio::test]
async fn global_middleware_sees_module_bindings_in_registration_order() {
    use crate::{HttpMiddleware, Next, contract::HeaderValue};

    async fn tag(container: Container, request: HttpRequest, next: Next) -> HttpResponse {
        let value = container.resolve::<FromInit>().unwrap().0;
        let mut response = next.run(request).await;
        response
            .headers_mut()
            .append("x-layer", HeaderValue::from_static(value));
        response
    }
    async fn outer(request: HttpRequest, next: Next) -> HttpResponse {
        let mut response = next.run(request).await;
        response
            .headers_mut()
            .append("x-layer", HeaderValue::from_static("outer"));
        response
    }
    let app = Application::builder().build().await.unwrap();
    let application = HttpKernel::new(app)
        .provider(InitBindsValue)
        .route(InitRoutes)
        .middleware(HttpMiddleware::container(tag))
        .middleware(HttpMiddleware::new(outer))
        .into_application()
        .await
        .unwrap();
    let response = application.handle(get("/init")).await;
    let layers: Vec<_> = response.headers().get_all("x-layer").iter().collect();
    // The inner middleware (registered first) finishes first.
    assert_eq!(layers, ["ready", "outer"]);

    // Global middleware also wraps unmatched routes.
    let response = application.handle(get("/missing")).await;
    assert_eq!(response.parts.status, crate::StatusCode::NOT_FOUND);
    assert_eq!(response.headers().get_all("x-layer").iter().count(), 2);
}

#[tokio::test]
async fn serve_without_adapter_fails_with_configuration_error() {
    let app = Application::builder().build().await.unwrap();
    let mut kernel = HttpKernel::new(app);
    kernel.adapter = None;
    let error = kernel.serve().await.unwrap_err();
    assert!(
        error.to_string().contains("no HTTP server adapter"),
        "{error}"
    );
}

#[tokio::test]
async fn custom_adapter_receives_the_service() {
    use std::sync::{Arc, Mutex};

    use crate::{HttpServerAdapter, HttpService, ServeFuture};

    type RecordedRequest = Option<(String, Vec<u8>)>;

    #[derive(Clone, Default)]
    struct Recording(Arc<Mutex<RecordedRequest>>);
    impl HttpServerAdapter for Recording {
        fn name(&self) -> &'static str {
            "recording"
        }
        fn serve<'a>(&'a self, address: &'a str, service: HttpService) -> ServeFuture<'a> {
            Box::pin(async move {
                let response = service.call(get("/init")).await;
                *self.0.lock().unwrap() = Some((address.to_owned(), response.body.to_vec()));
                Ok(())
            })
        }
    }

    let recording = Recording::default();
    let app = Application::builder().build().await.unwrap();
    HttpKernel::new(app)
        .server(ServerConfig::new().port(4321))
        .adapter(recording.clone())
        .provider(InitBindsValue)
        .route(InitRoutes)
        .serve()
        .await
        .unwrap();
    let seen = recording.0.lock().unwrap().clone();
    assert_eq!(seen, Some(("127.0.0.1:4321".into(), b"ready".to_vec())));
}

#[tokio::test]
async fn embedded_application_shuts_modules_down_exactly_once() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    struct ShutdownProbe(Arc<AtomicUsize>);
    impl Provider for ShutdownProbe {
        fn name(&self) -> &'static str {
            "shutdown-probe"
        }
        fn shutdown(&self, _ctx: &ProviderContext<'_>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    let calls = Arc::new(AtomicUsize::new(0));
    let app = Application::builder().build().await.unwrap();
    let application = HttpKernel::new(app)
        .provider(ShutdownProbe(calls.clone()))
        .into_application()
        .await
        .unwrap();
    application.shutdown();
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    let app = Application::builder().build().await.unwrap();
    let application = HttpKernel::new(app)
        .provider(ShutdownProbe(calls.clone()))
        .into_application()
        .await
        .unwrap();
    drop(application); // Drop is the fallback when a caller forgets explicit shutdown.
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn embedded_startup_error_cleans_every_initialized_module() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    struct Probe {
        name: &'static str,
        fail_boot: bool,
        shutdowns: Arc<AtomicUsize>,
    }
    impl Provider for Probe {
        fn name(&self) -> &'static str {
            self.name
        }
        fn boot(&self, _ctx: &ProviderContext<'_>) -> Result<()> {
            if self.fail_boot {
                return Err(FrameworkError::Startup("probe boot failed".into()));
            }
            Ok(())
        }
        fn shutdown(&self, _ctx: &ProviderContext<'_>) {
            self.shutdowns.fetch_add(1, Ordering::SeqCst);
        }
    }

    let shutdowns = Arc::new(AtomicUsize::new(0));
    let app = Application::builder().build().await.unwrap();
    let result = HttpKernel::new(app)
        .provider(Probe {
            name: "first",
            fail_boot: false,
            shutdowns: shutdowns.clone(),
        })
        .provider(Probe {
            name: "second",
            fail_boot: true,
            shutdowns: shutdowns.clone(),
        })
        .into_application()
        .await;
    assert!(result.is_err_and(|error| error.to_string().contains("probe boot failed")));
    assert_eq!(shutdowns.load(Ordering::SeqCst), 2);
}

#[test]
fn server_config_uses_defaults_for_unset_values() {
    use nakara_core::{Configuration, env};

    assert_eq!(ServerConfig::new().address(), Ok("127.0.0.1:3000".into()));
    let missing = "NAKARA_HTTP_TEST_SURELY_UNSET_VARIABLE";
    let from_env = ServerConfig::new()
        .host(env::string(missing))
        .port(env::parse(missing));
    assert_eq!(from_env, ServerConfig::new());
    assert_eq!(
        ServerConfig::new().host("0.0.0.0").port(8080).address(),
        Ok("0.0.0.0:8080".into())
    );
    assert!(ServerConfig::new().host(" ").validate().is_err());
    let invalid: std::result::Result<Option<u16>, _> =
        Err(env::EnvError::invalid("HTTP_PORT", "is invalid: bad digit"));
    assert_eq!(
        ServerConfig::new().port(invalid).validate(),
        Err("HTTP_PORT is invalid: bad digit".into())
    );
}

struct Probe;
impl Routes for Probe {
    fn routes(&self, router: &mut AppRouter) {
        router.get("/ping", || async { "pong" });
        router.post(
            "/json",
            |crate::Json(v): crate::Json<serde_json::Value>| async move { crate::Json(v) },
        );
        router.get("/params/{a}/{b}", |params: crate::RouteParams| async move {
            format!("{}-{}", params.get("a").unwrap(), params.get("b").unwrap())
        });
        router.get(
            "/two/{a}/{b}",
            |crate::Path(a): crate::Path<String>| async move { a },
        );
    }
}

struct Duplicate;
impl Routes for Duplicate {
    fn routes(&self, router: &mut AppRouter) {
        router.get("/dup", || async { "a" });
        router.get("/dup", || async { "b" });
    }
}

fn request(method: &str, uri: &str, content_type: Option<&str>, body: &'static str) -> HttpRequest {
    let mut builder = ::http::Request::builder().method(method).uri(uri);
    if let Some(content_type) = content_type {
        builder = builder.header("content-type", content_type);
    }
    let (parts, ()) = builder.body(()).unwrap().into_parts();
    Request::new(parts, Body::from(body))
}

async fn probe() -> HttpApplication {
    let app = Application::builder().build().await.unwrap();
    HttpKernel::new(app)
        .route(Probe)
        .into_application()
        .await
        .unwrap()
}

#[tokio::test]
async fn duplicate_routes_fail_startup_instead_of_panicking() {
    let app = Application::builder().build().await.unwrap();
    let result = HttpKernel::new(app)
        .route(Duplicate)
        .into_application()
        .await;
    assert!(result.is_err_and(|error| error.to_string().contains("GET /dup")));
}

#[tokio::test]
async fn head_uses_the_get_route_without_a_body() {
    let application = probe().await;
    let response = application.handle(request("HEAD", "/ping", None, "")).await;
    assert_eq!(response.parts.status, StatusCode::OK);
    assert!(response.body.is_empty());
    application.shutdown();
}

#[tokio::test]
async fn method_mismatch_lists_allowed_methods() {
    let application = probe().await;
    let response = application.handle(request("POST", "/ping", None, "")).await;
    assert_eq!(response.parts.status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(response.parts.headers["allow"], "GET, HEAD");
    application.shutdown();
}

#[tokio::test]
async fn json_requires_a_json_content_type() {
    let application = probe().await;
    for content_type in [None, Some("text/plain")] {
        let response = application
            .handle(request("POST", "/json", content_type, r#"{"a":1}"#))
            .await;
        assert_eq!(response.parts.status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }
    for content_type in [
        "application/json",
        "application/json; charset=utf-8",
        "application/problem+json",
    ] {
        let response = application
            .handle(request("POST", "/json", Some(content_type), r#"{"a":1}"#))
            .await;
        assert_eq!(response.parts.status, StatusCode::OK, "{content_type}");
    }
    application.shutdown();
}

#[tokio::test]
async fn route_params_keep_names_and_path_rejects_ambiguous_routes() {
    let application = probe().await;
    let response = application
        .handle(request("GET", "/params/x/y", None, ""))
        .await;
    assert_eq!(&response.body[..], b"x-y");
    let response = application
        .handle(request("GET", "/two/x/y", None, ""))
        .await;
    assert_eq!(response.parts.status, StatusCode::INTERNAL_SERVER_ERROR);
    application.shutdown();
}

mod groups {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::{HttpMiddleware, Next, contract::HttpResponse};

    type Log = Arc<Mutex<Vec<&'static str>>>;

    async fn record(entry: (Log, &'static str), request: HttpRequest, next: Next) -> HttpResponse {
        entry.0.lock().unwrap().push(entry.1);
        next.run(request).await
    }

    fn tag(log: &Log, name: &'static str) -> HttpMiddleware {
        HttpMiddleware::state((log.clone(), name), record)
    }

    struct Fixture(Log);
    impl Routes for Fixture {
        fn routes(&self, router: &mut AppRouter) {
            router
                .group("/api", |api| {
                    api.get("/x", || async { "x" })
                        .middleware(tag(&self.0, "route"));
                })
                .middleware(tag(&self.0, "outer1"))
                .middleware_group("web")
                .middleware(tag(&self.0, "outer2"));
        }
    }

    #[tokio::test]
    async fn groups_run_in_listed_order_between_global_and_route_middleware() {
        let log = Log::default();
        let app = Application::builder().build().await.unwrap();
        let application = HttpKernel::new(app)
            .route(Fixture(log.clone()))
            .middleware(tag(&log, "global"))
            .middleware_group("web", [tag(&log, "web1"), tag(&log, "web2")])
            .append_to_group("web", tag(&log, "web3"))
            .prepend_to_group("web", tag(&log, "web0"))
            .into_application()
            .await
            .unwrap();
        let response = application.handle(get("/api/x")).await;
        assert_eq!(response.parts.status, StatusCode::OK);
        assert_eq!(
            *log.lock().unwrap(),
            [
                "global", "outer1", "web0", "web1", "web2", "web3", "outer2", "route"
            ]
        );
        application.shutdown();
    }

    #[tokio::test]
    async fn append_creates_a_group_that_does_not_exist_yet() {
        struct One;
        impl Routes for One {
            fn routes(&self, router: &mut AppRouter) {
                router
                    .get("/one", || async { "one" })
                    .middleware_group("api");
            }
        }
        let log = Log::default();
        let app = Application::builder().build().await.unwrap();
        let application = HttpKernel::new(app)
            .route(One)
            .append_to_group("api", tag(&log, "throttle"))
            .into_application()
            .await
            .unwrap();
        application.handle(get("/one")).await;
        assert_eq!(*log.lock().unwrap(), ["throttle"]);
        application.shutdown();
    }

    #[tokio::test]
    async fn unknown_group_fails_startup_and_names_the_route() {
        struct Unknown;
        impl Routes for Unknown {
            fn routes(&self, router: &mut AppRouter) {
                router.get("/y", || async { "y" }).middleware_group("nope");
            }
        }
        let app = Application::builder().build().await.unwrap();
        let result = HttpKernel::new(app).route(Unknown).into_application().await;
        let error = result.err().expect("startup must fail").to_string();
        assert!(
            error.contains("unknown middleware group \"nope\"") && error.contains("GET /y"),
            "{error}"
        );
    }
}

#[tokio::test]
async fn http_events_are_off_unless_server_config_enables_them() {
    for (config, expected) in [
        (ServerConfig::new(), 0),
        (ServerConfig::new().events(false), 0),
        (ServerConfig::new().events(true), 2),
    ] {
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = seen.clone();
        let app = Application::builder().build().await.unwrap();
        let application = HttpKernel::new(app)
            .server(config)
            .route(Probe)
            .listen(move |event| sink.lock().unwrap().push(event.clone()))
            .into_application()
            .await
            .unwrap();
        let response = application.handle(request("GET", "/ping", None, "")).await;
        assert_eq!(response.parts.status, StatusCode::OK);
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), expected);
        if let Some(HttpEvent::Completed { status, .. }) = seen.last() {
            assert_eq!(*status, 200);
        }
    }
}

#[tokio::test]
async fn http_events_report_unmatched_routes_and_reject_invalid_switches() {
    use nakara_core::{Configuration, env};

    let app = Application::builder().build().await.unwrap();
    let application = HttpKernel::new(app)
        .server(ServerConfig::new().events(true))
        .route(Probe)
        .into_application()
        .await
        .unwrap();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = seen.clone();
    application
        .events()
        .listen(move |event| sink.lock().unwrap().push(event.clone()));
    let response = application
        .handle(request("GET", "/missing", None, ""))
        .await;
    assert_eq!(response.parts.status, StatusCode::NOT_FOUND);
    assert!(matches!(
        seen.lock().unwrap().last(),
        Some(HttpEvent::Completed { status: 404, .. })
    ));

    let invalid: std::result::Result<Option<bool>, _> = Err(env::EnvError::invalid(
        "HTTP_EVENTS",
        "is invalid: not a bool",
    ));
    assert_eq!(
        ServerConfig::new().events(invalid).validate(),
        Err("events: HTTP_EVENTS is invalid: not a bool".into())
    );
}

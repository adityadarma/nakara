// Compiled as a child module to retain access to crate-private details.
use nakara_core::Application;

use crate::{
    HttpKernel, HttpMiddleware, Next, Routes, StatusCode,
    contract::{Body, HeaderValue, HttpRequest, HttpResponse, Method, Request},
    controller,
};

fn request(method: Method, uri: &str) -> HttpRequest {
    let (parts, ()) = ::http::Request::builder()
        .method(method)
        .uri(uri)
        .body(())
        .unwrap()
        .into_parts();
    Request::new(parts, Body::new())
}

async fn tag(request: HttpRequest, next: Next) -> HttpResponse {
    let mut response = next.run(request).await;
    response
        .headers_mut()
        .append("x-layer", HeaderValue::from_static("tag"));
    response
}

async fn outer(request: HttpRequest, next: Next) -> HttpResponse {
    let mut response = next.run(request).await;
    response
        .headers_mut()
        .append("x-layer", HeaderValue::from_static("outer"));
    response
}

struct Todos;

#[controller("/todos")]
#[middleware(HttpMiddleware::new(outer))]
impl Todos {
    #[get("/")]
    async fn index() -> &'static str {
        "list"
    }

    #[post("/")]
    #[middleware(HttpMiddleware::new(tag))]
    async fn store() -> &'static str {
        "stored"
    }

    #[get("/{id}")]
    #[head("/{id}")]
    async fn show(crate::Path(id): crate::Path<i64>) -> String {
        format!("todo {id}")
    }

    fn not_a_route() {}
}

struct Root;

#[controller]
impl Root {
    #[get("/ping")]
    async fn ping() -> &'static str {
        "pong"
    }
}

async fn serve(module: impl Routes) -> crate::HttpApplication {
    let app = Application::builder().build().await.unwrap();
    HttpKernel::new(app)
        .route(module)
        .into_application()
        .await
        .unwrap()
}

fn layers(response: &HttpResponse) -> Vec<&str> {
    response
        .headers()
        .get_all("x-layer")
        .iter()
        .map(|value| value.to_str().unwrap())
        .collect()
}

#[tokio::test]
async fn routes_use_the_prefix_and_verb_of_their_attributes() {
    let application = serve(Todos).await;
    let response = application.handle(request(Method::GET, "/todos")).await;
    assert_eq!(&response.body[..], b"list");
    let response = application.handle(request(Method::POST, "/todos")).await;
    assert_eq!(&response.body[..], b"stored");
    let response = application.handle(request(Method::GET, "/todos/7")).await;
    assert_eq!(&response.body[..], b"todo 7");
    let response = application.handle(request(Method::HEAD, "/todos/7")).await;
    assert_eq!(response.parts.status, StatusCode::OK);
    let response = application.handle(request(Method::DELETE, "/todos")).await;
    assert_ne!(response.parts.status, StatusCode::OK);
}

#[tokio::test]
async fn controller_middleware_wraps_every_route_and_route_middleware_only_its_own() {
    let application = serve(Todos).await;
    let list = application.handle(request(Method::GET, "/todos")).await;
    assert_eq!(layers(&list), ["outer"]);
    // The controller's middleware is outermost, so it finishes last.
    let store = application.handle(request(Method::POST, "/todos")).await;
    assert_eq!(layers(&store), ["tag", "outer"]);
}

#[test]
fn functions_without_a_route_attribute_stay_plain_functions() {
    Todos::not_a_route();
}

#[tokio::test]
async fn controller_without_a_prefix_mounts_at_the_root() {
    let application = serve(Root).await;
    let response = application.handle(request(Method::GET, "/ping")).await;
    assert_eq!(&response.body[..], b"pong");
}

#[tokio::test]
async fn controllers_and_router_calls_share_one_router() {
    struct Mixed;
    impl Routes for Mixed {
        fn routes(&self, router: &mut crate::AppRouter) {
            Todos.routes(router);
            router.get("/plain", || async { "plain" });
        }
    }
    let application = serve(Mixed).await;
    let response = application.handle(request(Method::GET, "/plain")).await;
    assert_eq!(&response.body[..], b"plain");
    let response = application.handle(request(Method::GET, "/todos")).await;
    assert_eq!(&response.body[..], b"list");
}

#[tokio::test]
async fn unknown_middleware_group_fails_startup() {
    struct Grouped;
    #[controller("/g")]
    #[middleware_group("missing")]
    impl Grouped {
        #[get("/")]
        async fn index() -> &'static str {
            "never"
        }
    }
    let app = Application::builder().build().await.unwrap();
    let result = HttpKernel::new(app).route(Grouped).into_application().await;
    assert!(result.is_err_and(|error| error.to_string().contains("unknown middleware group")));
}

fn named(
    name: &'static str,
    run: fn(HttpRequest, Next) -> crate::dispatch::BoxFuture<HttpResponse>,
) -> HttpMiddleware {
    HttpMiddleware::new(run).named(name)
}

fn tag_layer(request: HttpRequest, next: Next) -> crate::dispatch::BoxFuture<HttpResponse> {
    Box::pin(tag(request, next))
}

fn outer_layer(request: HttpRequest, next: Next) -> crate::dispatch::BoxFuture<HttpResponse> {
    Box::pin(outer(request, next))
}

struct Skips;

#[controller("/s")]
#[middleware(named("outer", outer_layer))]
impl Skips {
    #[get("/all")]
    async fn all() -> &'static str {
        "all"
    }

    #[get("/plain")]
    #[skip_middleware("outer")]
    async fn plain() -> &'static str {
        "plain"
    }

    #[get("/tagged")]
    #[middleware(named("tag", tag_layer))]
    #[skip_middleware("tag")]
    async fn tagged() -> &'static str {
        "tagged"
    }
}

async fn serve_with_web(controller: impl Routes) -> crate::HttpApplication {
    let app = Application::builder().build().await.unwrap();
    HttpKernel::new(app)
        .middleware_group(
            "web",
            [named("tag", tag_layer), named("outer", outer_layer)],
        )
        .route(controller)
        .into_application()
        .await
        .unwrap()
}

#[tokio::test]
async fn skip_middleware_removes_a_named_middleware_from_one_route() {
    let application = serve(Skips).await;
    let all = application.handle(request(Method::GET, "/s/all")).await;
    assert_eq!(layers(&all), ["outer"]);
    let plain = application.handle(request(Method::GET, "/s/plain")).await;
    assert_eq!(&plain.body[..], b"plain");
    assert!(layers(&plain).is_empty(), "{:?}", layers(&plain));
    // A skip also removes middleware the same route adds, wherever it is written.
    let tagged = application.handle(request(Method::GET, "/s/tagged")).await;
    assert_eq!(layers(&tagged), ["outer"]);
}

struct SkipsGroupMember;

#[controller("/g")]
#[middleware_group("web")]
impl SkipsGroupMember {
    #[get("/both")]
    async fn both() -> &'static str {
        "both"
    }

    #[get("/no-tag")]
    #[skip_middleware("tag")]
    async fn no_tag() -> &'static str {
        "no tag"
    }
}

#[tokio::test]
async fn skip_middleware_removes_one_member_of_a_named_group() {
    let application = serve_with_web(SkipsGroupMember).await;
    let both = application.handle(request(Method::GET, "/g/both")).await;
    assert_eq!(layers(&both), ["outer", "tag"]);
    let no_tag = application.handle(request(Method::GET, "/g/no-tag")).await;
    assert_eq!(layers(&no_tag), ["outer"]);
}

struct SkipsOnImpl;

#[controller("/i")]
#[middleware_group("web")]
#[skip_middleware("tag")]
impl SkipsOnImpl {
    #[get("/a")]
    async fn a() -> &'static str {
        "a"
    }

    #[get("/b")]
    async fn b() -> &'static str {
        "b"
    }
}

#[tokio::test]
async fn skip_middleware_on_the_impl_applies_to_every_route() {
    let application = serve_with_web(SkipsOnImpl).await;
    for uri in ["/i/a", "/i/b"] {
        let response = application.handle(request(Method::GET, uri)).await;
        assert_eq!(layers(&response), ["outer"], "{uri}");
    }
}

async fn startup_error(controller: impl Routes) -> String {
    let app = Application::builder().build().await.unwrap();
    HttpKernel::new(app)
        .route(controller)
        .into_application()
        .await
        .err()
        .expect("startup fails")
        .to_string()
}

#[tokio::test]
async fn skipping_a_middleware_the_route_does_not_use_fails_startup() {
    struct Typo;
    #[controller("/t")]
    #[middleware(named("outer", outer_layer))]
    impl Typo {
        #[get("/")]
        #[skip_middleware("oter")]
        async fn index() -> &'static str {
            "never"
        }
    }
    let message = startup_error(Typo).await;
    assert!(message.contains("GET /t"), "{message}");
    assert!(message.contains("skips middleware \"oter\""), "{message}");
}

#[tokio::test]
async fn middleware_without_a_name_cannot_be_skipped() {
    struct Unnamed;
    #[controller("/u")]
    #[middleware(HttpMiddleware::new(outer))]
    impl Unnamed {
        #[get("/")]
        #[skip_middleware("outer")]
        async fn index() -> &'static str {
            "never"
        }
    }
    let message = startup_error(Unnamed).await;
    assert!(message.contains("skips middleware \"outer\""), "{message}");
}

#[tokio::test]
async fn global_middleware_is_not_skipped() {
    struct Global;
    #[controller("/x")]
    impl Global {
        #[get("/")]
        #[skip_middleware("outer")]
        async fn index() -> &'static str {
            "never"
        }
    }
    let app = Application::builder().build().await.unwrap();
    let result = HttpKernel::new(app)
        .middleware(named("outer", outer_layer))
        .route(Global)
        .into_application()
        .await;
    assert!(result.is_err_and(|error| error.to_string().contains("skips middleware")));
}

#[tokio::test]
async fn throttle_is_named_and_can_be_skipped() {
    struct Limited;
    #[controller("/l")]
    #[middleware(crate::throttle(1, 1))]
    impl Limited {
        #[get("/limited")]
        async fn limited() -> &'static str {
            "limited"
        }

        #[get("/free")]
        #[skip_middleware("throttle")]
        async fn free() -> &'static str {
            "free"
        }
    }
    let application = serve(Limited).await;
    let from_client = |uri| {
        let mut request = request(Method::GET, uri);
        request
            .parts
            .extensions
            .insert(crate::ClientAddress("203.0.113.7".into()));
        request
    };
    let statuses = |responses: Vec<HttpResponse>| {
        responses
            .iter()
            .map(|response| response.parts.status)
            .collect::<Vec<_>>()
    };
    let mut limited = Vec::new();
    let mut free = Vec::new();
    for _ in 0..3 {
        limited.push(application.handle(from_client("/l/limited")).await);
        free.push(application.handle(from_client("/l/free")).await);
    }
    assert_eq!(
        statuses(limited),
        [
            StatusCode::OK,
            StatusCode::TOO_MANY_REQUESTS,
            StatusCode::TOO_MANY_REQUESTS
        ]
    );
    assert_eq!(statuses(free), [StatusCode::OK; 3]);
}

struct Panicky;

#[controller("/panic")]
impl Panicky {
    #[get("/now")]
    async fn now() -> &'static str {
        panic!("secret detail: db password is hunter2");
    }

    #[get("/later")]
    async fn later() -> &'static str {
        tokio::task::yield_now().await;
        panic!("secret detail: after an await");
    }

    #[get("/ok")]
    async fn ok() -> &'static str {
        "fine"
    }
}

async fn serve_with_global(module: impl Routes) -> crate::HttpApplication {
    let app = Application::builder().build().await.unwrap();
    HttpKernel::new(app)
        .route(module)
        .middleware(HttpMiddleware::new(outer))
        .into_application()
        .await
        .unwrap()
}

#[tokio::test]
async fn a_panicking_handler_answers_500_and_the_server_keeps_serving() {
    let application = serve_with_global(Panicky).await;
    for path in ["/panic/now", "/panic/later"] {
        let response = application.handle(request(Method::GET, path)).await;
        assert_eq!(
            response.parts.status,
            StatusCode::INTERNAL_SERVER_ERROR,
            "{path}"
        );
        let body = String::from_utf8_lossy(&response.body).to_string();
        assert!(body.contains("internal server error"), "{body}");
        assert!(
            !body.contains("hunter2") && !body.contains("secret"),
            "{body}"
        );
        // The global middleware ran outside the panic and still saw the 500.
        assert_eq!(layers(&response), ["outer"], "{path}");
    }
    let response = application.handle(request(Method::GET, "/panic/ok")).await;
    assert_eq!(&response.body[..], b"fine");
}

#[tokio::test]
async fn a_panic_in_global_middleware_is_a_500_too() {
    async fn broken(_request: HttpRequest, _next: Next) -> HttpResponse {
        panic!("secret detail: in middleware");
    }
    let app = Application::builder().build().await.unwrap();
    let application = HttpKernel::new(app)
        .route(Root)
        .middleware(HttpMiddleware::new(broken))
        .into_application()
        .await
        .unwrap();
    let response = application.handle(request(Method::GET, "/ping")).await;
    assert_eq!(response.parts.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(!String::from_utf8_lossy(&response.body).contains("secret"));
}

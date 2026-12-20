// Compiled as a child module to retain access to crate-private details.
use nakara_core::Application;

use crate::{
    Controller, HttpKernel, HttpMiddleware, Next, StatusCode,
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

async fn serve(module: impl Controller) -> crate::HttpApplication {
    let app = Application::builder().build().await.unwrap();
    HttpKernel::new(app)
        .controller(module)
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
    impl Controller for Mixed {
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
    let result = HttpKernel::new(app)
        .controller(Grouped)
        .into_application()
        .await;
    assert!(result.is_err_and(|error| error.to_string().contains("unknown middleware group")));
}

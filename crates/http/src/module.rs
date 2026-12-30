use crate::{
    contract::{HttpRequest, HttpResponse, Method, StatusCode},
    dispatch::{BoxFuture, Dispatch, Endpoint, IntoResponse, RouteParams},
};
use nakara_core::Container;
use std::{
    any::Any,
    collections::HashMap,
    future::Future,
    panic::{AssertUnwindSafe, catch_unwind},
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
};

#[derive(Clone)]
pub struct Next {
    endpoint: Endpoint,
    state: Container,
}
impl Next {
    /// The application container, for middleware built with `HttpMiddleware::new`
    /// that also carries its own settings.
    pub fn container(&self) -> Container {
        self.state.clone()
    }
    pub fn run(self, request: HttpRequest) -> BoxFuture<HttpResponse> {
        (self.endpoint)(request, self.state)
    }
}
type MiddlewareFn = Arc<dyn Fn(HttpRequest, Next) -> BoxFuture<HttpResponse> + Send + Sync>;
#[derive(Clone)]
pub struct HttpMiddleware {
    run: MiddlewareFn,
    name: Option<Arc<str>>,
}
impl HttpMiddleware {
    pub fn new<F, Fut>(middleware: F) -> Self
    where
        F: Fn(HttpRequest, Next) -> Fut + Clone + Send + Sync + 'static,
        Fut: Future<Output = HttpResponse> + Send + 'static,
    {
        Self {
            run: Arc::new(move |request, next| Box::pin(middleware.clone()(request, next))),
            name: None,
        }
    }
    pub fn container<F, Fut>(middleware: F) -> Self
    where
        F: Fn(Container, HttpRequest, Next) -> Fut + Clone + Send + Sync + 'static,
        Fut: Future<Output = HttpResponse> + Send + 'static,
    {
        Self::new(move |request, next| middleware.clone()(next.state.clone(), request, next))
    }
    pub fn state<S, F, Fut>(state: S, middleware: F) -> Self
    where
        S: Clone + Send + Sync + 'static,
        F: Fn(S, HttpRequest, Next) -> Fut + Clone + Send + Sync + 'static,
        Fut: Future<Output = HttpResponse> + Send + 'static,
    {
        Self::new(move |request, next| middleware.clone()(state.clone(), request, next))
    }
    /// Names the middleware so a route can leave it out with
    /// `#[skip_middleware("name")]`. Middleware without a name cannot be
    /// skipped. `auth`, `guest`, `can`, `abilities`, `ability`, and `throttle` are
    /// named after themselves.
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = Some(Arc::from(name.into()));
        self
    }
    fn apply(&self, endpoint: Endpoint) -> Endpoint {
        let middleware = self.run.clone();
        Arc::new(move |request, state| {
            let next = Next {
                endpoint: endpoint.clone(),
                state: state.clone(),
            };
            middleware(request, next)
        })
    }
}
/// Named lists of middleware (`web`, `api`) that routes and route groups join
/// with `middleware_group`. Names are resolved when the router is compiled, so
/// a group can be extended after the routes that use it were declared.
#[derive(Clone, Default)]
pub(crate) struct MiddlewareGroups(HashMap<String, Vec<HttpMiddleware>>);
impl MiddlewareGroups {
    pub(crate) fn replace(&mut self, name: String, middleware: Vec<HttpMiddleware>) {
        self.0.insert(name, middleware);
    }
    pub(crate) fn append(&mut self, name: String, middleware: HttpMiddleware) {
        self.0.entry(name).or_default().push(middleware);
    }
    pub(crate) fn prepend(&mut self, name: String, middleware: HttpMiddleware) {
        self.0.entry(name).or_default().insert(0, middleware);
    }
}
/// One entry of a route's middleware stack, outermost first.
#[derive(Clone)]
enum Layer {
    Middleware(HttpMiddleware),
    Group(String),
    /// Removes every middleware of that name from the route's stack.
    Skip(String),
}
/// Collects the routes of every controller. It is public only because
/// `#[controller]` expands in the application's crate; applications declare
/// routes with that attribute and never call these methods.
#[doc(hidden)]
#[derive(Clone, Default)]
pub struct AppRouter {
    pub(crate) routes: Vec<RouteEntry>,
}
#[derive(Clone)]
pub(crate) struct RouteEntry {
    method: Method,
    path: String,
    handler: Endpoint,
    layers: Vec<Layer>,
}
#[derive(Clone)]
pub struct CompiledRoutes {
    routes: Arc<Vec<RouteEntry>>,
    matchers: Arc<Vec<(Method, matchit::Router<usize>)>>,
}
impl AppRouter {
    #[doc(hidden)]
    pub fn new() -> Self {
        Self::default()
    }
    #[doc(hidden)]
    pub fn get<H, A>(&mut self, path: impl Into<String>, h: H) -> Route<'_>
    where
        H: Dispatch<A>,
    {
        self.route(Method::GET, path, h)
    }
    #[doc(hidden)]
    pub fn post<H, A>(&mut self, path: impl Into<String>, h: H) -> Route<'_>
    where
        H: Dispatch<A>,
    {
        self.route(Method::POST, path, h)
    }
    #[doc(hidden)]
    pub fn put<H, A>(&mut self, path: impl Into<String>, h: H) -> Route<'_>
    where
        H: Dispatch<A>,
    {
        self.route(Method::PUT, path, h)
    }
    #[doc(hidden)]
    pub fn patch<H, A>(&mut self, path: impl Into<String>, h: H) -> Route<'_>
    where
        H: Dispatch<A>,
    {
        self.route(Method::PATCH, path, h)
    }
    #[doc(hidden)]
    pub fn delete<H, A>(&mut self, path: impl Into<String>, h: H) -> Route<'_>
    where
        H: Dispatch<A>,
    {
        self.route(Method::DELETE, path, h)
    }
    #[doc(hidden)]
    pub fn head<H, A>(&mut self, path: impl Into<String>, h: H) -> Route<'_>
    where
        H: Dispatch<A>,
    {
        self.route(Method::HEAD, path, h)
    }
    fn route<H, A>(&mut self, method: Method, path: impl Into<String>, h: H) -> Route<'_>
    where
        H: Dispatch<A>,
    {
        Route {
            parent: self,
            entry: Some(RouteEntry {
                method,
                path: path.into(),
                handler: h.endpoint(),
                layers: Vec::new(),
            }),
            middleware: Vec::new(),
        }
    }
    #[doc(hidden)]
    pub fn group(
        &mut self,
        prefix: impl Into<String>,
        routes: impl FnOnce(&mut Self),
    ) -> Group<'_> {
        let mut child = Self::new();
        routes(&mut child);
        Group {
            parent: self,
            prefix: prefix.into(),
            child: Some(child),
            middleware: Vec::new(),
        }
    }
}
pub struct Route<'a> {
    parent: &'a mut AppRouter,
    entry: Option<RouteEntry>,
    middleware: Vec<Layer>,
}
impl Route<'_> {
    /// Adds middleware. The first one added runs first.
    pub fn middleware(mut self, m: HttpMiddleware) -> Self {
        self.middleware.push(Layer::Middleware(m));
        self
    }
    /// Adds every middleware of the group `name` (see
    /// `HttpKernel::middleware_group`) at this position. An unknown name
    /// fails startup.
    pub fn middleware_group(mut self, name: impl Into<String>) -> Self {
        self.middleware.push(Layer::Group(name.into()));
        self
    }
    /// Leaves out every middleware named `name` (see `HttpMiddleware::named`),
    /// wherever it came from: the route, its group, or a named group. A name
    /// the route does not use fails startup. Global middleware cannot be left
    /// out.
    pub fn skip_middleware(mut self, name: impl Into<String>) -> Self {
        self.middleware.push(Layer::Skip(name.into()));
        self
    }
}
impl Drop for Route<'_> {
    fn drop(&mut self) {
        if let Some(mut entry) = self.entry.take() {
            entry.layers = std::mem::take(&mut self.middleware);
            self.parent.routes.push(entry)
        }
    }
}
pub struct Group<'a> {
    parent: &'a mut AppRouter,
    prefix: String,
    child: Option<AppRouter>,
    middleware: Vec<Layer>,
}
impl Group<'_> {
    /// Adds middleware around every route of the group. The first one added
    /// runs first, before the middleware of the routes inside.
    pub fn middleware(mut self, m: HttpMiddleware) -> Self {
        self.middleware.push(Layer::Middleware(m));
        self
    }
    /// Adds every middleware of the group `name` around every route of this
    /// group. An unknown name fails startup.
    pub fn middleware_group(mut self, name: impl Into<String>) -> Self {
        self.middleware.push(Layer::Group(name.into()));
        self
    }
    /// Like `Route::skip_middleware`, for every route of the group.
    pub fn skip_middleware(mut self, name: impl Into<String>) -> Self {
        self.middleware.push(Layer::Skip(name.into()));
        self
    }
}
impl Drop for Group<'_> {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            for route in &mut child.routes {
                route.path = format!("{}{}", self.prefix.trim_end_matches('/'), route.path);
                if route.path != "/" {
                    route.path = route.path.trim_end_matches('/').to_owned()
                }
                route.layers.splice(0..0, self.middleware.iter().cloned());
            }
            self.parent.routes.extend(child.routes)
        }
    }
}
/// A set of routes mounted by `HttpKernel::route`. Write one with
/// `#[controller]`, which generates `routes`.
pub trait Routes: Send + Sync + 'static {
    #[doc(hidden)]
    fn routes(&self, router: &mut AppRouter);
}
impl AppRouter {
    /// Wraps every handler in its middleware stack, resolving group names
    /// against `groups`, then builds the matchers.
    pub(crate) fn compile(self, groups: &MiddlewareGroups) -> Result<CompiledRoutes, String> {
        let mut routes = self.routes;
        for route in &mut routes {
            let mut stack = Vec::new();
            let mut skipped: Vec<String> = Vec::new();
            for layer in std::mem::take(&mut route.layers) {
                match layer {
                    Layer::Middleware(middleware) => stack.push(middleware),
                    Layer::Group(name) => {
                        let items = groups.0.get(&name).ok_or_else(|| {
                            format!(
                                "unknown middleware group \"{name}\" used by {} {}",
                                route.method, route.path
                            )
                        })?;
                        stack.extend(items.iter().cloned());
                    }
                    Layer::Skip(name) => {
                        if !skipped.contains(&name) {
                            skipped.push(name)
                        }
                    }
                }
            }
            for name in &skipped {
                let before = stack.len();
                stack.retain(|middleware| middleware.name.as_deref() != Some(name.as_str()));
                if stack.len() == before {
                    return Err(format!(
                        "{} {} skips middleware \"{name}\", which it does not use; only named middleware of the route or its groups can be skipped",
                        route.method, route.path
                    ));
                }
            }
            for middleware in stack.iter().rev() {
                route.handler = middleware.apply(route.handler.clone());
            }
        }
        let routes = Arc::new(routes);
        let mut matchers: Vec<(Method, matchit::Router<usize>)> = Vec::new();
        for (index, route) in routes.iter().enumerate() {
            let matcher = match matchers
                .iter_mut()
                .find(|(method, _)| *method == route.method)
            {
                Some((_, matcher)) => matcher,
                None => {
                    matchers.push((route.method.clone(), matchit::Router::new()));
                    &mut matchers.last_mut().expect("matcher inserted").1
                }
            };
            matcher.insert(&route.path, index).map_err(|error| {
                format!(
                    "route {} {} cannot be registered: {error}",
                    route.method, route.path
                )
            })?;
        }
        Ok(CompiledRoutes {
            routes,
            matchers: Arc::new(matchers),
        })
    }
}
/// Polls `F` and turns a panic into `Err(message)`, so the request still gets
/// an answer and the worker keeps serving. `F` is `Unpin` (a boxed future), so
/// polling it again after a panic is not possible: the result is `Ready`.
struct CatchPanic<F>(F);

impl<F: Future + Unpin> Future for CatchPanic<F> {
    type Output = Result<F::Output, String>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        match catch_unwind(AssertUnwindSafe(|| Pin::new(&mut self.0).poll(cx))) {
            Ok(Poll::Ready(output)) => Poll::Ready(Ok(output)),
            Ok(Poll::Pending) => Poll::Pending,
            Err(payload) => Poll::Ready(Err(panic_message(payload.as_ref()))),
        }
    }
}

fn panic_message(payload: &(dyn Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|message| (*message).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "a panic without a message".to_owned())
}

/// Makes `endpoint` answer a panic with the 500 of `HttpError::Internal`. The
/// panic message is logged (redacted) and never sent to the client.
fn catch_panics(endpoint: Endpoint) -> Endpoint {
    Arc::new(move |request, state| {
        let future = endpoint(request, state);
        Box::pin(async move {
            match CatchPanic(future).await {
                Ok(response) => response,
                Err(message) => {
                    crate::HttpError::internal(format!("panic: {message}")).into_response()
                }
            }
        })
    })
}

pub(crate) fn handler(
    routes: CompiledRoutes,
    container: Container,
    middleware: Vec<HttpMiddleware>,
) -> Endpoint {
    // Innermost: a panic in a handler or in route middleware becomes a 500
    // that the global middleware still sees, so an application can shape every
    // error response in one place.
    let mut endpoint: Endpoint = catch_panics(Arc::new(move |request, _| {
        let routes = routes.clone();
        let container = container.clone();
        Box::pin(async move { dispatch(&routes, request, container).await })
    }));
    for item in middleware {
        endpoint = item.apply(endpoint)
    }
    // Outermost: a panic in global middleware itself.
    catch_panics(endpoint)
}
pub(crate) async fn dispatch(
    routes: &CompiledRoutes,
    mut request: HttpRequest,
    state: Container,
) -> HttpResponse {
    let mut path = request.parts.uri.path().to_owned();
    if path != "/" {
        path = path.trim_end_matches('/').to_owned()
    }
    let head = request.parts.method == Method::HEAD;
    let matcher_for = |method: &Method| {
        routes
            .matchers
            .iter()
            .find(|(candidate, _)| candidate == method)
            .map(|(_, matcher)| matcher)
    };
    let found = matcher_for(&request.parts.method)
        .and_then(|matcher| matcher.at(&path).ok())
        .map(|found| (found, false))
        .or_else(|| {
            if head {
                matcher_for(&Method::GET)
                    .and_then(|matcher| matcher.at(&path).ok())
                    .map(|found| (found, true))
            } else {
                None
            }
        });
    if let Some((found, head_as_get)) = found {
        let route = &routes.routes[*found.value];
        request.parts.extensions.insert(RouteParams(
            found
                .params
                .iter()
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect(),
        ));
        let mut response = (route.handler)(request, state).await;
        if head_as_get {
            response.body = Default::default();
        }
        return response;
    }
    let mut allowed: Vec<String> = routes
        .matchers
        .iter()
        .filter(|(_, matcher)| matcher.at(&path).is_ok())
        .map(|(method, _)| method.to_string())
        .collect();
    if allowed.iter().any(|method| method == "GET") && !allowed.iter().any(|m| m == "HEAD") {
        allowed.push("HEAD".into());
    }
    let mut response = if allowed.is_empty() {
        let mut response = crate::HttpError::NotFound("route not found".into()).into_response();
        response.parts.status = StatusCode::NOT_FOUND;
        response
    } else {
        let mut response =
            crate::HttpError::BadRequest("method not allowed".into()).into_response();
        response.parts.status = StatusCode::METHOD_NOT_ALLOWED;
        if let Ok(value) = crate::contract::HeaderValue::from_str(&allowed.join(", ")) {
            response
                .parts
                .headers
                .insert(crate::contract::header::ALLOW, value);
        }
        response
    };
    if head {
        response.body = Default::default();
    }
    response
}
#[cfg(test)]
#[path = "../tests/unit/controller.rs"]
mod tests;

use crate::{
    contract::{HttpRequest, HttpResponse, Method, StatusCode},
    dispatch::{BoxFuture, Dispatch, Endpoint, IntoResponse, RouteParams},
};
use nakara_core::Container;
use std::{future::Future, sync::Arc};

#[derive(Clone)]
pub struct Next {
    endpoint: Endpoint,
    state: Container,
}
impl Next {
    pub fn run(self, request: HttpRequest) -> BoxFuture<HttpResponse> {
        (self.endpoint)(request, self.state)
    }
}
type MiddlewareFn = Arc<dyn Fn(HttpRequest, Next) -> BoxFuture<HttpResponse> + Send + Sync>;
#[derive(Clone)]
pub struct HttpMiddleware(MiddlewareFn);
impl HttpMiddleware {
    pub fn new<F, Fut>(middleware: F) -> Self
    where
        F: Fn(HttpRequest, Next) -> Fut + Clone + Send + Sync + 'static,
        Fut: Future<Output = HttpResponse> + Send + 'static,
    {
        Self(Arc::new(move |request, next| {
            Box::pin(middleware.clone()(request, next))
        }))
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
    fn apply(&self, endpoint: Endpoint) -> Endpoint {
        let middleware = self.0.clone();
        Arc::new(move |request, state| {
            let next = Next {
                endpoint: endpoint.clone(),
                state: state.clone(),
            };
            middleware(request, next)
        })
    }
}
#[derive(Clone, Default)]
pub struct AppRouter {
    pub(crate) routes: Vec<RouteEntry>,
}
#[derive(Clone)]
pub(crate) struct RouteEntry {
    method: Method,
    path: String,
    handler: Endpoint,
}
#[derive(Clone)]
pub struct CompiledRoutes {
    routes: Arc<Vec<RouteEntry>>,
    matchers: Arc<Vec<(Method, matchit::Router<usize>)>>,
}
impl AppRouter {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn get<H, A>(&mut self, path: impl Into<String>, h: H) -> Route<'_>
    where
        H: Dispatch<A>,
    {
        self.route(Method::GET, path, h)
    }
    pub fn post<H, A>(&mut self, path: impl Into<String>, h: H) -> Route<'_>
    where
        H: Dispatch<A>,
    {
        self.route(Method::POST, path, h)
    }
    pub fn put<H, A>(&mut self, path: impl Into<String>, h: H) -> Route<'_>
    where
        H: Dispatch<A>,
    {
        self.route(Method::PUT, path, h)
    }
    pub fn patch<H, A>(&mut self, path: impl Into<String>, h: H) -> Route<'_>
    where
        H: Dispatch<A>,
    {
        self.route(Method::PATCH, path, h)
    }
    pub fn delete<H, A>(&mut self, path: impl Into<String>, h: H) -> Route<'_>
    where
        H: Dispatch<A>,
    {
        self.route(Method::DELETE, path, h)
    }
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
            }),
            middleware: Vec::new(),
        }
    }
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
    middleware: Vec<HttpMiddleware>,
}
impl Route<'_> {
    pub fn middleware(mut self, m: HttpMiddleware) -> Self {
        self.middleware.push(m);
        self
    }
}
impl Drop for Route<'_> {
    fn drop(&mut self) {
        if let Some(mut entry) = self.entry.take() {
            for m in self.middleware.iter().rev() {
                entry.handler = m.apply(entry.handler)
            }
            self.parent.routes.push(entry)
        }
    }
}
pub struct Group<'a> {
    parent: &'a mut AppRouter,
    prefix: String,
    child: Option<AppRouter>,
    middleware: Vec<HttpMiddleware>,
}
impl Group<'_> {
    pub fn middleware(mut self, m: HttpMiddleware) -> Self {
        self.middleware.push(m);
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
                for m in self.middleware.iter().rev() {
                    route.handler = m.apply(route.handler.clone())
                }
            }
            self.parent.routes.extend(child.routes)
        }
    }
}
pub trait RouteModule: Send + Sync + 'static {
    fn routes(&self, _: &mut AppRouter) {}
}
impl AppRouter {
    pub(crate) fn compile(self) -> Result<CompiledRoutes, String> {
        let routes = Arc::new(self.routes);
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
pub(crate) fn handler(
    routes: CompiledRoutes,
    container: Container,
    middleware: Vec<HttpMiddleware>,
) -> Endpoint {
    let mut endpoint: Endpoint = Arc::new(move |request, _| {
        let routes = routes.clone();
        let container = container.clone();
        Box::pin(async move { dispatch(&routes, request, container).await })
    });
    for item in middleware {
        endpoint = item.apply(endpoint)
    }
    endpoint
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

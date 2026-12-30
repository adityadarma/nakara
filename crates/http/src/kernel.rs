use std::sync::Arc;

use nakara_core::{
    Application, Container, EventBus, ExecutionMode, FrameworkError, Lifecycle, Provider, Result,
    Setting,
};

use crate::contract::{HttpRequest, HttpResponse};
use crate::module::MiddlewareGroups;
use crate::{AppRouter, HttpEvent, HttpMiddleware, HttpServerAdapter, HttpService, Routes};

/// Address `serve` listens on. Unset values use `DEFAULT_HOST` and
/// `DEFAULT_PORT`; setters take a value or an env reader:
///
/// ```ignore
/// ServerConfig::new()
///     .host(env::string("HTTP_HOST"))
///     .port(env::parse("HTTP_PORT"))
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerConfig {
    pub host: Setting<String>,
    pub port: Setting<u16>,
    /// Calls the listeners registered with `HttpKernel::listen` for every
    /// `HttpEvent`. Off unless set to `true` (`HTTP_EVENTS`).
    pub events: Setting<bool>,
}

impl ServerConfig {
    pub const DEFAULT_HOST: &'static str = "127.0.0.1";
    pub const DEFAULT_PORT: u16 = 3000;

    /// Every value at the framework default.
    pub fn new() -> Self {
        Self::default()
    }

    pub fn host(mut self, host: impl Into<Setting<String>>) -> Self {
        self.host = host.into();
        self
    }

    pub fn port(mut self, port: impl Into<Setting<u16>>) -> Self {
        self.port = port.into();
        self
    }

    /// Turns `HttpEvent` delivery on or off. Defaults to off.
    pub fn events(mut self, enabled: impl Into<Setting<bool>>) -> Self {
        self.events = enabled.into();
        self
    }

    /// Whether `HttpEvent`s reach listeners.
    pub fn events_enabled(&self) -> std::result::Result<bool, String> {
        self.events
            .resolve(false)
            .map_err(|error| format!("events: {error}"))
    }

    /// `host:port`; fails on an invalid env value or an empty host.
    pub fn address(&self) -> std::result::Result<String, String> {
        let host = self
            .host
            .resolve(Self::DEFAULT_HOST.into())
            .map_err(|error| error.to_string())?;
        if host.trim().is_empty() {
            return Err("host must not be empty".into());
        }
        let port = self
            .port
            .resolve(Self::DEFAULT_PORT)
            .map_err(|error| error.to_string())?;
        Ok(format!("{host}:{port}"))
    }
}

impl nakara_core::Configuration for ServerConfig {
    fn validate(&self) -> std::result::Result<(), String> {
        self.events_enabled()?;
        self.address().map(|_| ())
    }

    /// `127.0.0.1:3000`.
    fn fallback() -> Option<Self> {
        Some(Self::new())
    }
}

/// A ready HTTP application together with the module lifecycle that owns
/// its resources. Keep this value alive while using clones of `service()`.
/// Call `shutdown` when embedding/testing finishes; dropping it is a safe
/// fallback and also shuts the lifecycle down exactly once.
pub struct HttpApplication {
    service: HttpService,
    lifecycle: Option<Lifecycle<dyn Provider>>,
}

impl HttpApplication {
    /// The server-neutral request pipeline, for a server adapter or for
    /// embedding (for example `AxumAdapter::router(application.service())`).
    pub fn service(&self) -> HttpService {
        self.service.clone()
    }

    /// Dispatches one buffered request through the full pipeline without a
    /// server. Intended for integration tests and embedding.
    pub async fn handle(&self, request: HttpRequest) -> HttpResponse {
        self.service.call(request).await
    }

    /// Listeners of the `HttpEvent`s of every request.
    pub fn events(&self) -> &EventBus<HttpEvent> {
        self.service.events()
    }

    pub fn container(&self) -> &Container {
        self.lifecycle
            .as_ref()
            .expect("HTTP application lifecycle has already shut down")
            .container()
    }

    /// Shuts every initialized module down in reverse dependency order.
    pub fn shutdown(mut self) {
        if let Some(lifecycle) = self.lifecycle.take() {
            lifecycle.shutdown();
        }
    }
}

impl Drop for HttpApplication {
    fn drop(&mut self) {
        if let Some(lifecycle) = self.lifecycle.take() {
            lifecycle.shutdown();
        }
    }
}

/// Composes providers and controllers into one HTTP application. Providers
/// (`nakara_core::Provider`) run through `nakara_core::Lifecycle` in
/// `ExecutionMode::Http`, with the application's configuration. Controllers
/// only map URLs and are built after every provider has booted. The server is
/// chosen with `adapter`; the default `axum` feature selects `AxumAdapter`.
pub struct HttpKernel {
    app: Application,
    server: ServerConfig,
    container: Container,
    providers: Vec<Box<dyn Provider>>,
    controllers: Vec<Box<dyn Routes>>,
    middleware: Vec<HttpMiddleware>,
    groups: MiddlewareGroups,
    adapter: Option<Arc<dyn HttpServerAdapter>>,
    events: EventBus<HttpEvent>,
}

impl HttpKernel {
    pub fn new(app: Application) -> Self {
        Self {
            app,
            server: ServerConfig::new(),
            container: Container::new(),
            providers: Vec::new(),
            controllers: Vec::new(),
            middleware: Vec::new(),
            groups: MiddlewareGroups::default(),
            adapter: default_adapter(),
            events: EventBus::new(),
        }
    }

    pub fn server(mut self, server: ServerConfig) -> Self {
        self.server = server;
        self
    }

    /// Registers a listener for the `HttpEvent`s of every request: started
    /// and completed, with status and duration. It is called only when
    /// `ServerConfig::events` is `true`, in the request task, so keep it
    /// short.
    pub fn listen(self, listener: impl Fn(&HttpEvent) + Send + Sync + 'static) -> Self {
        self.events.listen(listener);
        self
    }

    /// Selects the server that `serve` runs. Controllers and middleware do
    /// not change with the adapter.
    pub fn adapter(mut self, adapter: impl HttpServerAdapter) -> Self {
        self.adapter = Some(Arc::new(adapter));
        self
    }

    /// Changes the JSON body of every error the framework answers, in one
    /// place. The framework builds the raw body (`{"error":{"message":..}}`,
    /// or `{"message":..,"errors":{..}}` for a 422 validation failure) and
    /// `format` returns the body to send. The status stays. A browser that
    /// asks for `text/html` gets an error page and does not call `format`.
    ///
    /// ```ignore
    /// HttpKernel::new(app).error_json(|error| {
    ///     serde_json::json!({
    ///         "success": false,
    ///         "code": error.status.as_u16(),
    ///         "message": error.body.pointer("/error/message"),
    ///     })
    /// })
    /// ```
    pub fn error_json<F>(mut self, format: F) -> Self
    where
        F: Fn(&crate::ErrorInfo) -> serde_json::Value + Send + Sync + 'static,
    {
        self.container
            .bind(crate::error_page::ErrorFormatter(Arc::new(format)));
        self
    }

    /// Bind global values (such as config) to the container before modules register.
    pub fn bind<T: Send + Sync + 'static>(mut self, value: T) -> Self {
        self.container.bind(value);
        self
    }

    /// Starts from `base` (for example the console kernel's bootstrapped
    /// container); values bound with `bind` take precedence.
    pub fn base_container(mut self, base: Container) -> Self {
        let mut container = base;
        container.extend(&self.container);
        self.container = container;
        self
    }

    /// Adds a provider: a framework, third-party, or application `Provider`
    /// that binds services. Providers own no routes.
    pub fn provider(mut self, provider: impl Provider) -> Self {
        self.providers.push(Box::new(provider));
        self
    }

    pub fn providers(mut self, providers: impl IntoIterator<Item = Box<dyn Provider>>) -> Self {
        self.providers.extend(providers);
        self
    }

    /// Adds a controller. Controllers only exist in HTTP.
    pub fn route(mut self, controller: impl Routes) -> Self {
        self.controllers.push(Box::new(controller));
        self
    }

    pub fn routes(mut self, controllers: impl IntoIterator<Item = Box<dyn Routes>>) -> Self {
        self.controllers.extend(controllers);
        self
    }

    /// Applies middleware to every request, including unmatched routes. Items
    /// are declared in execution order: the last registered item is outermost.
    pub fn middleware(mut self, middleware: HttpMiddleware) -> Self {
        self.middleware.push(middleware);
        self
    }

    /// Defines the middleware group `name` (`web`, `api`), replacing any
    /// earlier definition. Routes and route groups join it with
    /// `middleware_group(name)`. Items run in the order listed, and run after
    /// the global middleware of `middleware`.
    pub fn middleware_group(
        mut self,
        name: impl Into<String>,
        items: impl IntoIterator<Item = HttpMiddleware>,
    ) -> Self {
        self.groups
            .replace(name.into(), items.into_iter().collect());
        self
    }

    /// Adds `middleware` at the end of the group `name`, creating the group
    /// when it does not exist yet.
    pub fn append_to_group(mut self, name: impl Into<String>, middleware: HttpMiddleware) -> Self {
        self.groups.append(name.into(), middleware);
        self
    }

    /// Adds `middleware` at the start of the group `name`, creating the group
    /// when it does not exist yet.
    pub fn prepend_to_group(mut self, name: impl Into<String>, middleware: HttpMiddleware) -> Self {
        self.groups.prepend(name.into(), middleware);
        self
    }

    /// Starts every provider and returns the application with its owning
    /// lifecycle, without opening a port. Useful for tests and embedding.
    pub async fn into_application(self) -> Result<HttpApplication> {
        let (lifecycle, service) = self.prepare().await?;
        Ok(HttpApplication {
            service,
            lifecycle: Some(lifecycle),
        })
    }

    pub async fn serve(mut self) -> Result<()> {
        let adapter = self.adapter.take().ok_or_else(|| {
            FrameworkError::Configuration(
                "no HTTP server adapter: enable the `axum` or `actix` feature of nakara-http (`http-axum` or `http-actix` on the `nakara` facade) or call `HttpKernel::adapter`"
                    .into(),
            )
        })?;
        let bind_address = self
            .server
            .address()
            .map_err(FrameworkError::Configuration)?;
        let name = self.app.name().to_owned();
        let application = self.into_application().await?;

        let application_name = nakara_core::telemetry::redact_text(&name);
        let address = nakara_core::telemetry::redact_url(&format!("http://{bind_address}"));
        tracing::info!(adapter = adapter.name(), application = %application_name, %address, "HTTP server listening");
        let result = adapter.serve(&bind_address, application.service()).await;

        application.shutdown();
        result.map_err(|error| {
            FrameworkError::Startup(format!("cannot serve {bind_address}: {error}"))
        })
    }

    async fn prepare(self) -> Result<(Lifecycle<dyn Provider>, HttpService)> {
        let Self {
            app,
            server,
            mut container,
            providers,
            controllers,
            middleware,
            groups,
            events,
            ..
        } = self;
        events.set_enabled(
            server
                .events_enabled()
                .map_err(FrameworkError::Configuration)?,
        );
        if !container.contains::<Application>() {
            container.bind(app.clone());
        }

        let mut router = AppRouter::new();
        for controller in &controllers {
            controller.routes(&mut router);
        }
        let routes = router
            .compile(&groups)
            .map_err(FrameworkError::Configuration)?;

        let lifecycle = Lifecycle::start(
            ExecutionMode::Http,
            app.configs().clone(),
            container,
            providers,
        )
        .await?;
        let container = lifecycle.container().clone();

        let endpoint = crate::module::handler(routes, container.clone(), middleware);
        Ok((lifecycle, HttpService::new(endpoint, container, events)))
    }
}

#[cfg(feature = "axum")]
fn default_adapter() -> Option<Arc<dyn HttpServerAdapter>> {
    Some(Arc::new(crate::AxumAdapter))
}

#[cfg(all(feature = "actix", not(feature = "axum")))]
fn default_adapter() -> Option<Arc<dyn HttpServerAdapter>> {
    Some(Arc::new(crate::ActixAdapter))
}

#[cfg(not(any(feature = "axum", feature = "actix")))]
fn default_adapter() -> Option<Arc<dyn HttpServerAdapter>> {
    None
}

#[cfg(test)]
#[path = "../tests/unit/kernel.rs"]
mod tests;

use std::{collections::HashMap, sync::Arc};

use nakara_core::Configuration;
#[cfg(feature = "session")]
use nakara_session::SessionManager;

use crate::event::Listener;
use crate::{
    AccessTokens, AuthConfig, AuthEvent, Authenticatable, BasicGuard, CredentialStore,
    DriverConfig, Guard, MemoryThrottleStore, ThrottleStore, Throttler, TokenGuard, UserProvider,
};

type GuardFactory<U> =
    Box<dyn Fn(&GuardContext<'_, U>) -> Result<Arc<dyn Guard<U>>, String> + Send + Sync>;

/// Holds every configured guard for user type `U`. One instance lives in the
/// container; request handlers use the per-request `Auth<U>` built from it.
///
/// To add application-specific helpers, declare an
/// extension trait in the application and implement it for `AuthManager<U>`
/// or `Auth<U>`.
pub struct AuthManager<U: Authenticatable> {
    default: String,
    guards: HashMap<String, Arc<dyn Guard<U>>>,
    providers: HashMap<String, Arc<dyn UserProvider<U>>>,
    guard_providers: HashMap<String, String>,
    tokens: HashMap<String, AccessTokens<U::Id>>,
    throttler: Option<Arc<Throttler>>,
    listeners: Vec<Listener<U>>,
    events: bool,
}

impl<U: Authenticatable> AuthManager<U> {
    /// Starts a manager with the built-in `token`, `session`, and `basic`
    /// driver kinds registered. `build` creates one guard per entry of
    /// `config.guards`, using the settings of its driver in `config.drivers`.
    pub fn builder(config: AuthConfig) -> AuthManagerBuilder<U> {
        AuthManagerBuilder {
            config,
            providers: HashMap::new(),
            credentials: None,
            throttle_store: None,
            #[cfg(feature = "session")]
            sessions: None,
            drivers: HashMap::new(),
            listeners: Vec::new(),
            errors: Vec::new(),
            only_provider: None,
            default_guard: None,
        }
        .extend("token", |ctx| match ctx.config() {
            DriverConfig::Token(config) => {
                TokenGuard::new(ctx.name(), ctx.credentials()?, config, ctx.provider())
            }
            _ => Err("expected a token driver config".into()),
        })
        .extend("basic", |ctx| match ctx.config() {
            DriverConfig::Basic(config) => {
                let tokens = match config.resolve()?.token_guard {
                    Some(guard) => Some(ctx.tokens_of(&guard).ok_or_else(|| {
                        format!("token_guard `{guard}` has no access tokens; call AuthManagerBuilder::credentials")
                    })?),
                    None => None,
                };
                BasicGuard::new(ctx.name(), config, ctx.provider(), tokens, ctx.throttler())
            }
            _ => Err("expected a basic driver config".into()),
        })
        .with_session_driver()
    }

    pub fn default_guard(&self) -> &str {
        &self.default
    }

    pub fn guard(&self, name: &str) -> Option<&dyn Guard<U>> {
        self.guards.get(name).map(|guard| guard.as_ref())
    }

    /// Issues, lists, and revokes the access tokens of `guard`. `None`
    /// unless `guard` uses the `token` driver.
    pub fn tokens(&self, guard: &str) -> Option<&AccessTokens<U::Id>> {
        self.tokens.get(guard)
    }

    pub fn guard_names(&self) -> impl Iterator<Item = &str> {
        self.guards.keys().map(String::as_str)
    }

    pub fn provider(&self, name: &str) -> Option<&dyn UserProvider<U>> {
        self.providers.get(name).map(Arc::as_ref)
    }

    pub(crate) fn provider_for_guard(&self, guard: &str) -> &dyn UserProvider<U> {
        let provider = &self.config_provider(guard);
        self.provider(provider).expect("guard provider registered")
    }

    fn config_provider(&self, guard: &str) -> &str {
        // Guard construction validates this mapping; store it alongside guards.
        self.guard_providers
            .get(guard)
            .expect("guard provider configured")
    }

    /// Counters behind login throttling; `None` when it is disabled.
    pub fn throttler(&self) -> Option<&Throttler> {
        self.throttler.as_deref()
    }

    /// Builds the event only when events are on and a listener exists. A
    /// listener that panics is logged and skipped, like on `EventBus`.
    pub(crate) fn emit<'a>(&self, build: impl FnOnce() -> AuthEvent<'a, U>) {
        if !self.events || self.listeners.is_empty() {
            return;
        }
        let event = build();
        for listener in &self.listeners {
            nakara_core::call_listener(|| listener(&event));
        }
    }
}

pub struct AuthManagerBuilder<U: Authenticatable> {
    config: AuthConfig,
    providers: HashMap<String, Arc<dyn UserProvider<U>>>,
    credentials: Option<Arc<dyn CredentialStore<U::Id>>>,
    throttle_store: Option<Arc<dyn ThrottleStore>>,
    #[cfg(feature = "session")]
    sessions: Option<Arc<SessionManager>>,
    drivers: HashMap<String, GuardFactory<U>>,
    listeners: Vec<Listener<U>>,
    errors: Vec<String>,
    only_provider: Option<String>,
    default_guard: Option<String>,
}

impl<U: Authenticatable> AuthManagerBuilder<U> {
    /// Returns a provider declaration from the authentication configuration.
    /// ORM integration crates use this to construct a matching runtime adapter.
    pub fn provider_config(&self, name: &str) -> Option<&crate::ProviderConfig> {
        self.config.providers.get(name)
    }

    /// Binds the runtime implementation of a provider declared in `AuthConfig`.
    pub fn provider(mut self, name: impl Into<String>, provider: Arc<dyn UserProvider<U>>) -> Self {
        self.providers.insert(name.into(), provider);
        self
    }
    /// Registers the built-in `session` driver kind.
    #[cfg(feature = "session")]
    fn with_session_driver(self) -> Self {
        self.extend("session", |ctx| match ctx.config() {
            DriverConfig::Session(config) => {
                crate::SessionGuard::new(ctx.name(), ctx.sessions()?, config, ctx.provider())
            }
            _ => Err("expected a session driver config".into()),
        })
    }

    /// Without the `session` feature a `session` guard fails in `build`
    /// with "unknown driver kind `session`".
    #[cfg(not(feature = "session"))]
    fn with_session_driver(self) -> Self {
        self
    }

    /// Access-token storage for the `token` driver.
    pub fn credentials(mut self, store: Arc<dyn CredentialStore<U::Id>>) -> Self {
        self.credentials = Some(store);
        self
    }

    /// Where failed-login counters live. Defaults to `MemoryThrottleStore`,
    /// which is per process; use a shared store when several servers run.
    pub fn throttle_store(mut self, store: Arc<dyn ThrottleStore>) -> Self {
        self.throttle_store = Some(store);
        self
    }

    /// The application's `SessionManager` (bound by `SessionProvider`), for
    /// the `session` driver.
    #[cfg(feature = "session")]
    pub fn sessions(mut self, sessions: Arc<SessionManager>) -> Self {
        self.sessions = Some(sessions);
        self
    }

    /// Registers a driver kind. Drivers
    /// configured as `DriverConfig::Custom(kind)` are built by `factory`.
    /// Registering a kind twice, including a built-in one, fails in `build`.
    pub fn extend<G, F>(mut self, kind: &str, factory: F) -> Self
    where
        G: Guard<U> + 'static,
        F: Fn(&GuardContext<'_, U>) -> Result<G, String> + Send + Sync + 'static,
    {
        if self.drivers.contains_key(kind) {
            self.errors
                .push(format!("authentication driver `{kind}` registered twice"));
            return self;
        }
        self.drivers.insert(
            kind.to_owned(),
            Box::new(move |ctx| Ok(Arc::new(factory(ctx)?) as Arc<dyn Guard<U>>)),
        );
        self
    }

    /// Adds an event listener, like `Event::listen(Login::class, ..)`.
    pub fn on(mut self, listener: impl Fn(&AuthEvent<'_, U>) + Send + Sync + 'static) -> Self {
        self.listeners.push(Box::new(listener));
        self
    }

    /// Limits this manager to the user provider `name` and the guards that
    /// use it. Needed when one application keeps two user types, such as
    /// `User` and `Admin`: each type has its own `AuthManager`, and the other
    /// provider's guards and implementation do not belong to it. Without
    /// this call a manager builds every guard of the config and needs every
    /// provider registered.
    pub fn only_provider(mut self, name: impl Into<String>) -> Self {
        self.only_provider = Some(name.into());
        self
    }

    /// The default guard of this manager, instead of `AuthConfig::guard`.
    /// A manager limited with `only_provider` falls back to its only guard
    /// when the configured default belongs to another provider; with several
    /// guards it needs this call.
    pub fn default_guard(mut self, name: impl Into<String>) -> Self {
        self.default_guard = Some(name.into());
        self
    }

    /// Validates the config and builds every guard in `AuthConfig::guards`,
    /// or only those of `only_provider`.
    pub fn build(self) -> Result<AuthManager<U>, String> {
        if let Some(error) = self.errors.into_iter().next() {
            return Err(error);
        }
        self.config.validate()?;
        let only = self.only_provider.as_deref();
        if let Some(name) = only
            && !self.config.providers.contains_key(name)
        {
            return Err(format!(
                "only_provider: `{name}` is not declared in AuthConfig::providers"
            ));
        }
        let wanted = |provider: &str| only.is_none_or(|name| name == provider);
        for name in self.config.providers.keys().filter(|name| wanted(name)) {
            if !self.providers.contains_key(name) {
                return Err(format!(
                    "authentication provider `{name}` is declared but not registered"
                ));
            }
        }
        let scoped: Vec<(&String, &crate::GuardConfig)> = self
            .config
            .guards
            .iter()
            .filter(|(_, guard)| wanted(&guard.provider))
            .collect();
        if let Some(name) = only
            && scoped.is_empty()
        {
            return Err(format!("no guard uses the provider `{name}`"));
        }
        let default = match (&self.default_guard, only) {
            (Some(name), _) => name.clone(),
            (None, None) => self.config.default_guard()?.to_owned(),
            (None, Some(name)) => {
                let configured = self.config.default_guard()?;
                match scoped.as_slice() {
                    _ if scoped.iter().any(|(guard, _)| guard.as_str() == configured) => {
                        configured.to_owned()
                    }
                    [(only_guard, _)] => (*only_guard).clone(),
                    _ => {
                        return Err(format!(
                            "the provider `{name}` has several guards and none is the default \
                             guard `{configured}`; choose one with `default_guard`"
                        ));
                    }
                }
            }
        };
        if !scoped.iter().any(|(guard, _)| **guard == default) {
            return Err(format!(
                "default guard `{default}` is not a guard of this manager"
            ));
        }
        let mut guards = HashMap::new();
        let mut guard_providers = HashMap::new();
        let mut tokens = HashMap::new();
        if let Some(store) = &self.credentials {
            for (name, guard) in &scoped {
                if let DriverConfig::Token(config) = &self.config.drivers[&guard.driver] {
                    let access = AccessTokens::new((*name).clone(), store.clone(), config)
                        .map_err(|error| format!("guard `{name}`: {error}"))?;
                    tokens.insert((*name).clone(), access);
                }
            }
        }
        let throttler = self.config.throttle.resolve()?.map(|limits| {
            let store = self
                .throttle_store
                .clone()
                .unwrap_or_else(|| Arc::new(MemoryThrottleStore::new()));
            Arc::new(Throttler::new(limits, store))
        });
        for (name, guard) in &scoped {
            // `validate` guarantees the driver exists.
            let config = &self.config.drivers[&guard.driver];
            let kind = config.kind();
            let factory = self.drivers.get(kind).ok_or_else(|| {
                format!("guard `{name}`: unknown driver kind `{kind}`; register it with AuthManagerBuilder::extend")
            })?;
            let ctx = GuardContext {
                name,
                driver: &guard.driver,
                config,
                credentials: self.credentials.as_ref(),
                tokens: &tokens,
                throttler: throttler.as_ref(),
                #[cfg(feature = "session")]
                sessions: self.sessions.as_ref(),
                provider: self
                    .providers
                    .get(&guard.provider)
                    .expect("validated provider registration"),
            };
            let guard = factory(&ctx).map_err(|error| format!("guard `{name}`: {error}"))?;
            guards.insert((*name).clone(), guard);
            guard_providers.insert((*name).clone(), self.config.guards[*name].provider.clone());
        }
        Ok(AuthManager {
            default,
            guards,
            providers: self.providers,
            guard_providers,
            tokens,
            throttler,
            listeners: self.listeners,
            events: self.config.events_enabled()?,
        })
    }
}

/// What a driver factory receives for each guard that uses it.
pub struct GuardContext<'a, U: Authenticatable> {
    name: &'a str,
    driver: &'a str,
    config: &'a DriverConfig,
    credentials: Option<&'a Arc<dyn CredentialStore<U::Id>>>,
    tokens: &'a HashMap<String, AccessTokens<U::Id>>,
    throttler: Option<&'a Arc<Throttler>>,
    #[cfg(feature = "session")]
    sessions: Option<&'a Arc<SessionManager>>,
    provider: &'a Arc<dyn UserProvider<U>>,
}

impl<'a, U: Authenticatable> GuardContext<'a, U> {
    /// Guard name, a key of `AuthConfig::guards`.
    pub fn name(&self) -> &'a str {
        self.name
    }

    /// Driver name, a key of `AuthConfig::drivers`.
    pub fn driver(&self) -> &'a str {
        self.driver
    }

    pub fn config(&self) -> &'a DriverConfig {
        self.config
    }

    pub fn provider(&self) -> Arc<dyn UserProvider<U>> {
        self.provider.clone()
    }

    pub fn credentials(&self) -> Result<Arc<dyn CredentialStore<U::Id>>, String> {
        self.credentials.cloned().ok_or_else(|| {
            "requires a CredentialStore; call AuthManagerBuilder::credentials".into()
        })
    }

    /// The access tokens of the `token` guard named `guard`; `None` when
    /// there is no such guard or no credential store.
    pub fn tokens_of(&self, guard: &str) -> Option<AccessTokens<U::Id>> {
        self.tokens.get(guard).cloned()
    }

    /// Login throttling shared by every guard; `None` when it is disabled.
    pub fn throttler(&self) -> Option<Arc<Throttler>> {
        self.throttler.cloned()
    }

    #[cfg(feature = "session")]
    pub fn sessions(&self) -> Result<Arc<SessionManager>, String> {
        self.sessions
            .cloned()
            .ok_or_else(|| "requires a SessionManager; call AuthManagerBuilder::sessions".into())
    }
}
#[cfg(test)]
#[path = "../tests/unit/manager.rs"]
mod tests;

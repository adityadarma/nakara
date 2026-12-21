use std::{collections::HashMap, sync::Arc};

use nakara_core::{Application, ApplicationKey, Configuration, Container};
use nakara_http::contract::{HeaderMap, header};

use crate::config::Resolved;
use crate::driver::cookie::CookieBody;
use crate::driver::{CookieDriver, FileStore, MemoryStore, now};
use crate::session::{Payload, State, digest, is_id, new_id};
use crate::{Session, SessionConfig, SessionDriverConfig, SessionError, SessionStore};

enum Backend {
    Store(Arc<dyn SessionStore>),
    Cookie(CookieDriver),
}

/// Builds the `SessionStore` of a driver kind this crate does not provide.
pub type StoreFactory =
    Arc<dyn Fn(&DriverContext<'_>) -> Result<Arc<dyn SessionStore>, String> + Send + Sync>;

/// What a store factory receives: the driver in use and the container, for
/// example to resolve a database connection.
pub struct DriverContext<'a> {
    name: &'a str,
    config: &'a SessionDriverConfig,
    container: &'a Container,
}

impl<'a> DriverContext<'a> {
    /// Driver name, a key of `SessionConfig::drivers`.
    pub fn name(&self) -> &'a str {
        self.name
    }

    pub fn config(&self) -> &'a SessionDriverConfig {
        self.config
    }

    pub fn container(&self) -> &'a Container {
        self.container
    }

    /// Typed application config for a custom driver. Config loaders own all
    /// environment parsing; factories only construct services.
    pub fn app_config<T: Configuration>(&self) -> Result<Arc<T>, String> {
        let app = self
            .container
            .get::<Application>()
            .ok_or("Application is not bound; build custom drivers inside a provider lifecycle")?;
        app.config::<T>().map_err(|error| error.to_string())
    }
}

/// Loads and saves sessions for the `start` middleware, using the driver
/// in use from `SessionConfig`. One instance lives in the container
/// (`SessionProvider` binds it).
pub struct SessionManager {
    driver: String,
    kind: String,
    config: Resolved,
    backend: Backend,
}

impl SessionManager {
    /// Starts a manager for `config`. The `file`, `cookie`, and `array`
    /// kinds are built in, `database` needs a `SessionDatabase` in the
    /// container, and `redis` needs its feature;
    /// register a factory for any other kind with
    /// `SessionManagerBuilder::extend`.
    pub fn builder(config: SessionConfig) -> SessionManagerBuilder {
        let builder = SessionManagerBuilder {
            config,
            factories: HashMap::new(),
            errors: Vec::new(),
            app_key: None,
        };
        let builder =
            builder.extend_arc("database", Arc::new(crate::DatabaseSessionStore::factory));
        #[cfg(feature = "redis")]
        let builder = builder.extend("redis", crate::RedisSessionStore::factory);
        builder
    }

    /// Uses `store` for every session, whatever driver `config` names; only
    /// its lifetime and cookie settings are read. For tests and for
    /// applications that build their store by hand.
    pub fn with_store(
        config: &SessionConfig,
        store: Arc<dyn SessionStore>,
    ) -> Result<Self, String> {
        Ok(Self {
            driver: "custom".into(),
            kind: "custom".into(),
            config: config.resolve()?,
            backend: Backend::Store(store),
        })
    }

    /// Name of the driver in use.
    pub fn driver(&self) -> &str {
        &self.driver
    }

    /// Kind of the driver in use: `database`, `redis`, `file`, `cookie`,
    /// `array`, a custom kind, or `custom` for `with_store`.
    pub fn kind(&self) -> &str {
        &self.kind
    }

    /// Removes sessions that expired at or before now from the driver's
    /// store (see `SessionStore::prune`), and returns how many. The cookie
    /// driver stores nothing on the server, so there is nothing to remove.
    pub async fn prune(&self) -> Result<u64, SessionError> {
        match &self.backend {
            Backend::Store(store) => store.prune(now()).await,
            Backend::Cookie(_) => Ok(0),
        }
    }

    pub fn cookie_name(&self) -> &str {
        &self.config.cookie
    }

    pub fn lifetime_seconds(&self) -> u64 {
        self.config.lifetime_seconds
    }

    pub fn absolute_lifetime_seconds(&self) -> u64 {
        self.config.absolute_lifetime_seconds
    }

    /// Whether the absolute lifetime of a stored session has run out.
    fn past_absolute(&self, payload: &Payload) -> bool {
        let limit = i64::try_from(self.config.absolute_lifetime_seconds).unwrap_or(i64::MAX);
        payload
            .created_at
            .is_some_and(|created| now() >= created.saturating_add(limit))
    }

    /// Value of the session cookie in a request's `Cookie` headers.
    pub fn cookie_value<'a>(&self, headers: &'a HeaderMap) -> Option<&'a str> {
        headers
            .get_all(header::COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .flat_map(|value| value.split(';'))
            .find_map(|item| {
                item.trim()
                    .strip_prefix(self.config.cookie.as_str())?
                    .strip_prefix('=')
            })
            .filter(|value| !value.is_empty())
    }

    /// The session named by `cookie`, or a new empty one when it is missing,
    /// unknown, expired, or tampered with. A client-chosen id is never
    /// adopted, so a new session always gets a server-generated id.
    pub async fn load(&self, cookie: Option<&str>) -> Result<Session, SessionError> {
        let mut state = State {
            id: new_id(),
            loaded: false,
            presented: cookie.is_some(),
            expires_at: None,
            replaced: Vec::new(),
            payload: Payload::default(),
            dirty: false,
        };
        let Some(value) = cookie else {
            return Ok(Session::new(state));
        };
        match &self.backend {
            Backend::Store(store) if is_id(value) => {
                if let Some(stored) = store.read(&digest(value)).await? {
                    match serde_json::from_str::<Payload>(&stored.payload) {
                        // Destroyed on save, which also clears the cookie.
                        Ok(payload) if self.past_absolute(&payload) => {
                            state.replaced.push(value.to_owned());
                        }
                        Ok(payload) => {
                            state.id = value.to_owned();
                            state.loaded = true;
                            state.expires_at = Some(stored.expires_at);
                            state.payload = payload;
                        }
                        Err(error) => {
                            let safe_error =
                                nakara_core::telemetry::redact_text(&error.to_string());
                            tracing::warn!(%safe_error, "ignoring a corrupt session payload");
                        }
                    }
                }
            }
            Backend::Store(_) => {}
            Backend::Cookie(driver) => {
                if let Some(body) = driver.open(value)
                    && !self.past_absolute(&body.payload)
                {
                    state.loaded = true;
                    state.expires_at = Some(body.expires_at);
                    state.payload = body.payload;
                }
            }
        }
        Ok(Session::new(state))
    }

    /// Persists `session` and returns the `Set-Cookie` value to send, if
    /// any. Ages flash data, destroys ids replaced by `regenerate`, removes
    /// sessions left empty, and refreshes the expiry of sessions past half
    /// their lifetime. Untouched sessions are not written.
    pub async fn save(&self, session: &Session) -> Result<Option<String>, SessionError> {
        let (id, loaded, presented, expires_at, replaced, payload, dirty) = {
            let mut state = session.state();
            let aged = state.payload.age_flash();
            let dirty = state.dirty || aged;
            state.dirty = false;
            if !state.payload.data.is_empty() {
                state.payload.created_at.get_or_insert_with(now);
            }
            (
                state.id.clone(),
                state.loaded,
                state.presented,
                state.expires_at,
                std::mem::take(&mut state.replaced),
                state.payload.clone(),
                dirty,
            )
        };
        if let Backend::Store(store) = &self.backend {
            for old in &replaced {
                store.destroy(&digest(old)).await?;
            }
        }
        if payload.data.is_empty() {
            if loaded && let Backend::Store(store) = &self.backend {
                store.destroy(&digest(&id)).await?;
            }
            // Drop a cookie that no longer names a session.
            return Ok((presented || loaded).then(|| self.set_cookie("", 0)));
        }
        let lifetime = self.config.lifetime_seconds;
        let at = now();
        // Idle expiry, capped by the absolute lifetime.
        let ceiling = payload.created_at.unwrap_or(at).saturating_add(
            i64::try_from(self.config.absolute_lifetime_seconds).unwrap_or(i64::MAX),
        );
        let target = at.saturating_add(lifetime as i64).min(ceiling);
        let refresh = expires_at.is_none_or(|stored| target - stored > (lifetime / 2) as i64);
        if !dirty && loaded && !refresh {
            return Ok(None);
        }
        let expires_at = target;
        let value = match &self.backend {
            Backend::Store(store) => {
                let json = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
                store.write(&digest(&id), &json, expires_at).await?;
                id
            }
            Backend::Cookie(driver) => driver.seal(&CookieBody {
                expires_at,
                payload,
            })?,
        };
        {
            let mut state = session.state();
            state.loaded = true;
            state.expires_at = Some(expires_at);
        }
        let max_age = u64::try_from(expires_at - at).unwrap_or(0);
        Ok(Some(self.set_cookie(&value, max_age)))
    }

    fn set_cookie(&self, value: &str, max_age: u64) -> String {
        self.cookie_with(&self.config.cookie, value, max_age)
    }

    /// A `Set-Cookie` value for another cookie of the application, with the
    /// session cookie's `Path`, `Domain`, `Secure`, `SameSite`, and
    /// `HttpOnly`. `max_age` 0 and an empty `value` clear it.
    pub fn cookie_with(&self, name: &str, value: &str, max_age: u64) -> String {
        let config = &self.config;
        let mut cookie = format!(
            "{name}={value}; Path={}; Max-Age={max_age}; HttpOnly; SameSite={}",
            config.path,
            config.same_site.as_str()
        );
        if let Some(domain) = &config.domain {
            cookie.push_str("; Domain=");
            cookie.push_str(domain);
        }
        if config.secure {
            cookie.push_str("; Secure");
        }
        cookie
    }
}

/// Collects store factories, then builds the manager.
pub struct SessionManagerBuilder {
    config: SessionConfig,
    factories: HashMap<String, StoreFactory>,
    errors: Vec<String>,
    app_key: Option<ApplicationKey>,
}

const BUILT_IN: [&str; 3] = ["file", "cookie", "array"];

impl SessionManagerBuilder {
    /// Registers the store of driver kind `kind`: the kind of a
    /// `SessionDriverConfig::Custom` driver such as `dynamodb`. To use
    /// another database library for the `database` kind, bind your own
    /// `SessionDatabaseService` instead. Registering a kind twice, or a
    /// built-in kind, fails in `build`.
    pub fn extend<F>(self, kind: &str, factory: F) -> Self
    where
        F: Fn(&DriverContext<'_>) -> Result<Arc<dyn SessionStore>, String> + Send + Sync + 'static,
    {
        self.extend_arc(kind, Arc::new(factory))
    }

    /// Supplies the application-wide `APP_KEY` for the encrypted cookie driver.
    pub fn app_key(mut self, key: ApplicationKey) -> Self {
        self.app_key = Some(key);
        self
    }

    pub(crate) fn extend_arc(mut self, kind: &str, factory: StoreFactory) -> Self {
        if BUILT_IN.contains(&kind) {
            self.errors
                .push(format!("session driver kind `{kind}` is built in"));
        } else if self.factories.insert(kind.to_owned(), factory).is_some() {
            self.errors
                .push(format!("session driver kind `{kind}` registered twice"));
        }
        self
    }

    /// Validates the config and builds the driver in use. Only that driver
    /// is built, so factories of unused kinds never run.
    pub fn build(self, container: &Container) -> Result<SessionManager, String> {
        if let Some(error) = self.errors.into_iter().next() {
            return Err(error);
        }
        self.config.validate()?;
        let resolved = self.config.resolve()?;
        let (name, driver) = self.config.current_driver()?;
        let backend = match driver {
            SessionDriverConfig::Memory => Backend::Store(Arc::new(MemoryStore::new())),
            SessionDriverConfig::File(file) => Backend::Store(Arc::new(
                FileStore::new(file.directory()?).with_fsync(file.fsync_enabled()?),
            )),
            SessionDriverConfig::Cookie(cookie) => {
                let secret = cookie.secret(self.app_key.as_ref())?;
                Backend::Cookie(CookieDriver::new(secret, &resolved.cookie))
            }
            SessionDriverConfig::Database(_)
            | SessionDriverConfig::Redis(_)
            | SessionDriverConfig::Custom(_) => {
                let kind = driver.kind();
                let factory = self.factories.get(kind).ok_or_else(|| {
                    format!(
                        "driver `{name}`: no store registered for kind `{kind}`; register one with SessionProvider::extend"
                    )
                })?;
                let ctx = DriverContext {
                    name,
                    config: driver,
                    container,
                };
                Backend::Store(factory(&ctx).map_err(|error| format!("driver `{name}`: {error}"))?)
            }
        };
        Ok(SessionManager {
            driver: name.to_owned(),
            kind: driver.kind().to_owned(),
            config: resolved,
            backend,
        })
    }
}
#[cfg(test)]
#[path = "../tests/unit/manager.rs"]
mod tests;

/// Emitted by `Auth`: `Attempting`, `Failed`, `Lockout`, `Login`,
/// `Authenticated`, and `Logout` events. Register listeners with
/// `AuthManagerBuilder::on`. Listeners run synchronously in the request;
/// spawn a task for slow work. A listener that panics is logged and skipped.
#[derive(Debug)]
pub enum AuthEvent<'a, U> {
    /// Before credentials are checked by `Auth::attempt`.
    Attempting {
        guard: &'a str,
        uid: &'a str,
        remember: bool,
    },
    /// `Auth::attempt` received wrong credentials. Not emitted when a request
    /// simply lacks a valid token or cookie.
    Failed { guard: &'a str, uid: &'a str },
    /// Login throttling refused the attempt before credentials were checked,
    /// so the user or the client is over its limit. `retry_after` is in
    /// seconds. `Failed` is not emitted for the same attempt.
    Lockout {
        guard: &'a str,
        uid: &'a str,
        retry_after: u64,
    },
    /// A credential was issued by `Auth::login` or `Auth::attempt`.
    Login {
        guard: &'a str,
        user: &'a U,
        remember: bool,
    },
    /// A request was authenticated; once per guard per request.
    Authenticated { guard: &'a str, user: &'a U },
    /// The request's credential was revoked by `Auth::logout`.
    Logout { guard: &'a str, user: &'a U },
}

impl<'a, U> AuthEvent<'a, U> {
    pub fn guard(&self) -> &'a str {
        match self {
            Self::Attempting { guard, .. }
            | Self::Failed { guard, .. }
            | Self::Lockout { guard, .. }
            | Self::Login { guard, .. }
            | Self::Authenticated { guard, .. }
            | Self::Logout { guard, .. } => guard,
        }
    }
}

pub(crate) type Listener<U> = Box<dyn Fn(&AuthEvent<'_, U>) + Send + Sync>;

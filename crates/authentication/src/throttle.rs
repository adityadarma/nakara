use std::sync::Arc;

use crate::{AuthError, config::Throttling, driver::digest};

/// The request's client address, set by the server adapter from the socket
/// and shared with the `throttle` middleware of `nakara-http`, as are the
/// counters: `ThrottleStore` and `MemoryThrottleStore` come from there. Without
/// an address only the per-account limit applies.
pub use nakara_http::{ClientAddress, MemoryThrottleStore, ThrottleStore};

/// Applies `ThrottleConfig` to a `ThrottleStore`. Custom guards can use it
/// through `GuardContext::throttler`.
pub struct Throttler {
    limits: Throttling,
    store: Arc<dyn ThrottleStore>,
}

fn fail(error: String) -> AuthError {
    AuthError::Internal(error)
}

impl Throttler {
    pub(crate) fn new(limits: Throttling, store: Arc<dyn ThrottleStore>) -> Self {
        Self { limits, store }
    }

    /// Keys are hashed, so user-supplied uids of any length cost a fixed key
    /// size. `client` is `None` without a `ClientAddress`.
    fn keys(guard: &str, uid: &str, client: Option<&ClientAddress>) -> (Option<String>, String) {
        let uid = uid.to_lowercase();
        let account = digest(&format!("account|{guard}|{uid}"));
        let client = client.map(|client| digest(&format!("client|{guard}|{uid}|{}", client.0)));
        (client, account)
    }

    /// `TooManyAttempts` while either counter is at its limit.
    pub async fn ensure(
        &self,
        guard: &str,
        uid: &str,
        client: Option<&ClientAddress>,
    ) -> Result<(), AuthError> {
        let (client_key, account_key) = Self::keys(guard, uid, client);
        let mut retry_after = 0;
        if let Some(key) = &client_key
            && let Some(hit) = self.store.attempts(key).await.map_err(fail)?
            && hit.count >= u64::from(self.limits.max_attempts)
        {
            retry_after = retry_after.max(hit.reset_in);
        }
        if let Some(hit) = self.store.attempts(&account_key).await.map_err(fail)?
            && hit.count >= u64::from(self.limits.account_max_attempts)
        {
            retry_after = retry_after.max(hit.reset_in);
        }
        if retry_after > 0 {
            return Err(AuthError::TooManyAttempts { retry_after });
        }
        Ok(())
    }

    /// Records a failed login.
    pub async fn failed(
        &self,
        guard: &str,
        uid: &str,
        client: Option<&ClientAddress>,
    ) -> Result<(), AuthError> {
        let (client_key, account_key) = Self::keys(guard, uid, client);
        if let Some(key) = &client_key {
            self.store
                .hit(key, self.limits.decay_seconds)
                .await
                .map_err(fail)?;
        }
        self.store
            .hit(&account_key, self.limits.account_decay_seconds)
            .await
            .map_err(fail)?;
        Ok(())
    }

    /// Clears the per user and client counter after a successful login. The
    /// per-account counter keeps running, so a guesser who owns one valid
    /// account cannot reset it.
    pub async fn succeeded(
        &self,
        guard: &str,
        uid: &str,
        client: Option<&ClientAddress>,
    ) -> Result<(), AuthError> {
        if let (Some(key), _) = Self::keys(guard, uid, client) {
            self.store.clear(&key).await.map_err(fail)?;
        }
        Ok(())
    }
}

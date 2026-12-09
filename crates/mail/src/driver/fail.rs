use super::{MailFuture, MailTransport};
use crate::{MailError, MailMessage};

/// Intentionally rejects all deliveries, useful for failure-path tests.
pub struct FailMailer;

impl MailTransport for FailMailer {
    fn send<'a>(&'a self, message: &'a MailMessage) -> MailFuture<'a> {
        Box::pin(async move {
            message.build()?;
            Err(MailError::transport())
        })
    }
}

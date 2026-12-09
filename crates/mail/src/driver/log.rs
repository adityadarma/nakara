use super::{MailFuture, MailTransport};
use crate::MailMessage;

/// Validates messages and logs only a delivery event, never message content.
pub struct LogMailer;

impl MailTransport for LogMailer {
    fn send<'a>(&'a self, message: &'a MailMessage) -> MailFuture<'a> {
        Box::pin(async move {
            message.build()?;
            tracing::info!("mail delivery accepted by log transport");
            Ok(())
        })
    }
}

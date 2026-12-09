use lettre::{AsyncSendmailTransport, AsyncTransport, Tokio1Executor};

use super::{MailFuture, MailTransport};
use crate::{MailError, MailMessage, SendmailConfig};

pub struct SendmailMailer(AsyncSendmailTransport<Tokio1Executor>);

impl SendmailMailer {
    pub fn new(config: &SendmailConfig) -> Result<Self, String> {
        Ok(Self(
            AsyncSendmailTransport::<Tokio1Executor>::new_with_command(config.executable()?),
        ))
    }
}

impl MailTransport for SendmailMailer {
    fn send<'a>(&'a self, message: &'a MailMessage) -> MailFuture<'a> {
        Box::pin(async move {
            self.0
                .send(message.build()?)
                .await
                .map(|_| ())
                .map_err(|_| MailError::transport())
        })
    }
}

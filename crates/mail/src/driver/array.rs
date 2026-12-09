use std::sync::Mutex;

use super::{MailFuture, MailTransport};
use crate::MailMessage;

/// In-process transport for assertions in tests; never use it for delivery.
#[derive(Default)]
pub struct ArrayMailer(Mutex<Vec<MailMessage>>);

impl ArrayMailer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn messages(&self) -> Vec<MailMessage> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

impl MailTransport for ArrayMailer {
    fn send<'a>(&'a self, message: &'a MailMessage) -> MailFuture<'a> {
        Box::pin(async move {
            message.build()?;
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(message.clone());
            Ok(())
        })
    }
}

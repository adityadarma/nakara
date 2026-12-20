//! Built-in mail transports, one file each:
//!
//! - `smtp`: `SmtpMailer` (feature `smtp`);
//! - `sendmail`: `SendmailMailer` (feature `sendmail`);
//! - `log`, `array`, `fail`: always available, no delivery client.
//!
//! Other backends implement `MailTransport` in the application and register
//! with `MailProvider::extend`.

use std::{future::Future, pin::Pin};

use crate::{MailError, MailMessage};

mod array;
mod fail;
mod log;
#[cfg(feature = "sendmail")]
mod sendmail;
#[cfg(feature = "smtp")]
mod smtp;

pub use array::ArrayMailer;
pub use fail::FailMailer;
pub use log::LogMailer;
#[cfg(feature = "sendmail")]
pub use sendmail::SendmailMailer;
#[cfg(feature = "smtp")]
pub use smtp::SmtpMailer;

pub type MailFuture<'a> = Pin<Box<dyn Future<Output = Result<(), MailError>> + Send + 'a>>;

pub trait MailTransport: Send + Sync {
    fn send<'a>(&'a self, message: &'a MailMessage) -> MailFuture<'a>;
}

#[cfg(test)]
#[path = "../../tests/unit/driver.rs"]
mod tests;

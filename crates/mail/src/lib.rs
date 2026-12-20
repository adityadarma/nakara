//! Outgoing email with named SMTP, sendmail, log, array, fail, and custom transports.

mod config;
mod driver;
mod error;
mod manager;
mod message;
mod module;

#[cfg(feature = "sendmail")]
pub use config::SendmailConfig;
pub use config::{MailConfig, MailerConfig};
#[cfg(feature = "smtp")]
pub use config::{SmtpConfig, SmtpEncryption};
#[cfg(feature = "sendmail")]
pub use driver::SendmailMailer;
#[cfg(feature = "smtp")]
pub use driver::SmtpMailer;
pub use driver::{ArrayMailer, FailMailer, LogMailer, MailFuture, MailTransport};
pub use error::{MailError, MailErrorKind};
pub use manager::{MailManager, MailManagerBuilder, MailerContext, MailerFactory};
pub use message::{MailAttachment, MailMessage};
pub use module::MailProvider;

pub mod prelude {
    pub use crate::{
        MailConfig, MailManager, MailMessage, MailProvider, MailTransport, MailerConfig,
    };
}

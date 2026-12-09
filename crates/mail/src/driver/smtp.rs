use lettre::{
    AsyncSmtpTransport, AsyncTransport, Tokio1Executor,
    transport::smtp::authentication::Credentials,
};

use super::{MailFuture, MailTransport};
use crate::{MailError, MailMessage, SmtpConfig, SmtpEncryption};

pub struct SmtpMailer(AsyncSmtpTransport<Tokio1Executor>);

impl SmtpMailer {
    pub fn new(config: &SmtpConfig) -> Result<Self, String> {
        let settings = config.settings()?;
        let mut builder = match settings.encryption {
            SmtpEncryption::Tls => AsyncSmtpTransport::<Tokio1Executor>::relay(&settings.host),
            SmtpEncryption::StartTls => {
                AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&settings.host)
            }
            SmtpEncryption::None => Ok(AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(
                &settings.host,
            )),
        }
        .map_err(|_| "invalid SMTP TLS configuration".to_owned())?
        .port(settings.port);
        if let Some((username, password)) = settings.credentials {
            builder = builder.credentials(Credentials::new(username, password));
        }
        Ok(Self(builder.build()))
    }
}

impl MailTransport for SmtpMailer {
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

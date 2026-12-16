use nakara::core::env::{self, EnvError};
use nakara::mail::MailConfig;

/// Default mailer and each chosen mailer's settings. `MAIL_MAILER` picks the
/// default. The `log` mailer does not deliver email.
pub fn mail() -> Result<MailConfig, EnvError> {
    let config = MailConfig::new(env::string("MAIL_MAILER").default("{default}"));
{drivers}
    Ok(config)
}

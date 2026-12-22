use nakara::core::env::{self, EnvError};
use nakara::mail::MailConfig;

pub fn mail() -> Result<MailConfig, EnvError> {
    Ok(MailConfig {
        default: env::string("MAIL_MAILER").default("{default}").into(),
        mailers: [
{drivers}
        ]
        .into(),
    })
}

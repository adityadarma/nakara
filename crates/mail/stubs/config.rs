use nakara::core::env::{self, EnvError};
use nakara::mail::{MailConfig, MailerConfig};

/// Configure a named transport. The log transport does not deliver email.
///
/// For real delivery, enable `mail-smtp` or `mail-sendmail` on `nakara` and
/// register the transport here, for example:
///
/// ```ignore
/// use nakara::mail::{SmtpConfig, SmtpEncryption};
///
/// .mailer(
///     "smtp",
///     SmtpConfig::new(env::string("MAIL_HOST").default("localhost"))
///         .port(env::parse("MAIL_PORT"))
///         .username(env::string("MAIL_USERNAME"))
///         .password(env::string("MAIL_PASSWORD"))
///         .encryption(env::parse::<SmtpEncryption>("MAIL_ENCRYPTION")),
/// )
/// ```
pub fn mail() -> Result<MailConfig, EnvError> {
    Ok(MailConfig::new(env::string("MAIL_MAILER").default("log"))
        .mailer("log", MailerConfig::Log)
        .mailer("array", MailerConfig::Array)
        .mailer("fail", MailerConfig::Fail))
}

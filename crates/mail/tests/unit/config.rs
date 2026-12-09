// Compiled as a child module to retain access to crate-private details.
use super::*;

#[test]
fn validates_all_named_mailers_and_never_exposes_secrets() {
    assert!(
        MailConfig::new("test")
            .mailer("test", MailerConfig::Array)
            .validate()
            .is_ok()
    );
    assert!(
        MailConfig::new("missing")
            .mailer("test", MailerConfig::Array)
            .validate()
            .is_err()
    );
    assert!(
        MailConfig::new("test")
            .mailer("test", SmtpConfig::new("localhost").username("secret-user"))
            .validate()
            .is_err()
    );
    let config = SmtpConfig::new("localhost")
        .username("user")
        .password("secret-password");
    assert!(config.validate().is_ok());
    assert!(!format!("{config:?}").contains("secret-password"));
    assert!(
        SmtpConfig::new("localhost")
            .encryption(SmtpEncryption::None)
            .username("user")
            .password("secret")
            .validate()
            .is_err()
    );
    assert!(
        SendmailConfig::new()
            .command("/usr/sbin/sendmail -t")
            .validate()
            .is_err()
    );
    assert_eq!("tls".parse::<SmtpEncryption>(), Ok(SmtpEncryption::Tls));
    assert!("invalid".parse::<SmtpEncryption>().is_err());
}

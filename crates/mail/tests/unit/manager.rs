// Compiled as a child module to retain access to crate-private details.
use super::*;

#[test]
fn builds_named_and_custom_mailers() {
    let config = MailConfig::new("test")
        .mailer("test", MailerConfig::Array)
        .mailer("sink", MailerConfig::Log)
        .mailer("other", MailerConfig::Custom("memory".into()));
    let manager = MailManager::builder(config)
        .extend("memory", |_| Ok(Arc::new(ArrayMailer::new())))
        .build(&Container::new())
        .unwrap();
    assert_eq!(manager.default_name(), "test");
    assert_eq!(manager.names(), ["other", "sink", "test"]);
    assert!(manager.mailer("missing").is_err());
}

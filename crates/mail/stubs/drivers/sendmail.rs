    let config = config.mailer(
        "sendmail",
        nakara::mail::SendmailConfig::new().command(env::string("MAIL_SENDMAIL_COMMAND")),
    );

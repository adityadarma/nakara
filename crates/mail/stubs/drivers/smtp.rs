    let config = config.mailer(
        "smtp",
        nakara::mail::SmtpConfig::new(env::string("MAIL_HOST").default("localhost"))
            .port(env::parse("MAIL_PORT"))
            .username(env::string("MAIL_USERNAME"))
            .password(env::string("MAIL_PASSWORD"))
            .encryption(env::parse::<nakara::mail::SmtpEncryption>("MAIL_ENCRYPTION")),
    );

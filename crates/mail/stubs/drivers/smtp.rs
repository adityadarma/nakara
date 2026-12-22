            (
                "smtp".into(),
                nakara::mail::MailerConfig::Smtp(nakara::mail::SmtpConfig {
                    host: env::string("MAIL_HOST").default("localhost").into(),
                    port: env::parse("MAIL_PORT").into(),
                    username: env::string("MAIL_USERNAME").into(),
                    password: env::string("MAIL_PASSWORD").into(),
                    encryption: env::parse::<nakara::mail::SmtpEncryption>("MAIL_ENCRYPTION").into(),
                }),
            ),

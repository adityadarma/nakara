            (
                "sendmail".into(),
                nakara::mail::MailerConfig::Sendmail(nakara::mail::SendmailConfig {
                    command: env::string("MAIL_SENDMAIL_COMMAND").into(),
                }),
            ),

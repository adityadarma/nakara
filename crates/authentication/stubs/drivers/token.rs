            (
                "token".into(),
                nakara::authentication::DriverConfig::Token(
                    nakara::authentication::TokenDriverConfig {
                        prefix: env::string("AUTH_TOKEN_PREFIX").into(),
                        expiry: env::parse("AUTH_TOKEN_EXPIRY").into(),
                        ..Default::default()
                    },
                ),
            ),

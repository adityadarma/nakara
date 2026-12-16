    let config = config
        .driver(
            "token",
            nakara::authentication::TokenDriverConfig::new()
                .prefix(env::string("AUTH_TOKEN_PREFIX"))
                .expiry(env::parse("AUTH_TOKEN_EXPIRY")),
        )
        .guard("api", "token", "users");

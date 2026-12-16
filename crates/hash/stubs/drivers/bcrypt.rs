    let config = config.driver(
        "bcrypt",
        nakara::hash::BcryptConfig::new().cost(env::parse("HASH_BCRYPT_COST")),
    );

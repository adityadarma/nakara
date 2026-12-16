    let config = config.driver(
        "scrypt",
        nakara::hash::ScryptConfig::new()
            .log_n(env::parse("HASH_SCRYPT_LOG_N"))
            .r(env::parse("HASH_SCRYPT_R"))
            .p(env::parse("HASH_SCRYPT_P")),
    );

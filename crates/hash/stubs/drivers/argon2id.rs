    let config = config.driver(
        "argon2id",
        nakara::hash::Argon2idConfig::new()
            .memory_kib(env::parse("HASH_MEMORY_KIB"))
            .iterations(env::parse("HASH_ITERATIONS"))
            .parallelism(env::parse("HASH_PARALLELISM")),
    );

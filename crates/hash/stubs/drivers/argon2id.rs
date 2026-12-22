            (
                "argon2id".into(),
                nakara::hash::HashDriverConfig::Argon2id(nakara::hash::Argon2idConfig {
                    memory_kib: env::parse("HASH_MEMORY_KIB").into(),
                    iterations: env::parse("HASH_ITERATIONS").into(),
                    parallelism: env::parse("HASH_PARALLELISM").into(),
                }),
            ),

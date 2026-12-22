            (
                "scrypt".into(),
                nakara::hash::HashDriverConfig::Scrypt(nakara::hash::ScryptConfig {
                    log_n: env::parse("HASH_SCRYPT_LOG_N").into(),
                    r: env::parse("HASH_SCRYPT_R").into(),
                    p: env::parse("HASH_SCRYPT_P").into(),
                }),
            ),

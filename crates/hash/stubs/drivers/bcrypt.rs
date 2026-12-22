            (
                "bcrypt".into(),
                nakara::hash::HashDriverConfig::Bcrypt(nakara::hash::BcryptConfig {
                    cost: env::parse("HASH_BCRYPT_COST").into(),
                }),
            ),

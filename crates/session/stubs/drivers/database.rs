            (
                "database".into(),
                nakara::session::SessionDriverConfig::Database(nakara::session::DatabaseDriverConfig {
                    table: env::string("SESSION_TABLE").into(),
                    ..Default::default()
                }),
            ),

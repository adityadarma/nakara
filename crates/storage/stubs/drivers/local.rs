            (
                "local".into(),
                nakara::storage::StorageDiskConfig::Local(nakara::storage::LocalDiskConfig {
                    root: env::string("STORAGE_LOCAL_ROOT").into(),
                    url: env::string("STORAGE_LOCAL_URL").into(),
                    ..Default::default()
                }),
            ),

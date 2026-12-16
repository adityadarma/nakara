    let config = config.disk(
        "local",
        nakara::storage::LocalDiskConfig::new()
            .root(env::string("STORAGE_LOCAL_ROOT"))
            .url(env::string("STORAGE_LOCAL_URL")),
    );

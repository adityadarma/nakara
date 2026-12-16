    let config = config.disk(
        "s3",
        nakara::storage::S3DiskConfig::new(env::string("STORAGE_S3_BUCKET"))
            .region(env::string("STORAGE_S3_REGION"))
            .endpoint(env::string("STORAGE_S3_ENDPOINT"))
            .prefix(env::string("STORAGE_S3_PREFIX"))
            .access_key_id(env::string("STORAGE_S3_ACCESS_KEY_ID"))
            .secret_access_key(env::string("STORAGE_S3_SECRET_ACCESS_KEY")),
    );

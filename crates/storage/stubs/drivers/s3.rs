    let config = config.disk(
        "s3",
        nakara::storage::S3DiskConfig::new(env::string("AWS_BUCKET"))
            .region(env::string("AWS_DEFAULT_REGION"))
            .endpoint(env::string("AWS_ENDPOINT"))
            .url(env::string("AWS_URL"))
            .prefix(env::string("AWS_PREFIX"))
            .force_path_style(env::parse("AWS_USE_PATH_STYLE_ENDPOINT"))
            .access_key_id(env::string("AWS_ACCESS_KEY_ID"))
            .secret_access_key(env::string("AWS_SECRET_ACCESS_KEY"))
            .session_token(env::string("AWS_SESSION_TOKEN")),
    );

            (
                "s3".into(),
                nakara::storage::StorageDiskConfig::S3(Box::new(nakara::storage::S3DiskConfig {
                    bucket: env::string("AWS_BUCKET").into(),
                    region: env::string("AWS_DEFAULT_REGION").into(),
                    endpoint: env::string("AWS_ENDPOINT").into(),
                    url: env::string("AWS_URL").into(),
                    prefix: env::string("AWS_PREFIX").into(),
                    force_path_style: env::parse("AWS_USE_PATH_STYLE_ENDPOINT").into(),
                    access_key_id: env::string("AWS_ACCESS_KEY_ID").into(),
                    secret_access_key: env::string("AWS_SECRET_ACCESS_KEY").into(),
                    session_token: env::string("AWS_SESSION_TOKEN").into(),
                    ..Default::default()
                })),
            ),

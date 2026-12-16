    let config = config
        .driver("basic", nakara::authentication::BasicDriverConfig::new())
        .guard("basic", "basic", "users");

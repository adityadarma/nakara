    let config = config
        .driver("session", nakara::authentication::SessionDriverConfig::new())
        .guard("web", "session", "users");

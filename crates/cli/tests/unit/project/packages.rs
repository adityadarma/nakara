// Compiled as a child module to retain access to crate-private details.
use super::*;

fn package(name: &str, after: &[&str]) -> Package {
    Package {
        name: name.into(),
        install: Install {
            after: after.iter().map(|a| (*a).to_owned()).collect(),
            ..Install::default()
        },
        stubs: BTreeMap::new(),
    }
}

#[test]
fn orders_by_after_then_name() {
    let ordered = order(vec![
        package("nakara-session", &["nakara-database", "nakara-redis"]),
        package("nakara-cache", &["nakara-redis"]),
        package("nakara-redis", &[]),
        package("nakara-database", &[]),
    ])
    .unwrap();
    let names: Vec<_> = ordered.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "nakara-database",
            "nakara-redis",
            "nakara-cache",
            "nakara-session"
        ]
    );
    assert!(order(vec![package("a", &["b"]), package("b", &["a"])]).is_err());
}

#[test]
fn rejects_unsafe_declarations() {
    let directory = std::env::temp_dir().join(format!("nakara-stubs-{}", std::process::id()));
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join("config.rs"), "").unwrap();
    let load_json = |text: &str| {
        let install: Install = serde_json::from_str(text).unwrap();
        load("x", &install, &directory)
    };
    let config =
        |stub: &str, name: &str| format!(r#"{{"config": {{"name": "{name}", "stub": "{stub}"}}}}"#);
    assert!(load_json(&config("config.rs", "mail")).is_ok());
    assert!(load_json(&config("../config.rs", "mail")).is_err());
    assert!(load_json(&config("/etc/hosts", "mail")).is_err());
    assert!(load_json(&config("config.rs", "../mail")).is_err());
    assert!(load_json(r#"{"files": [{"stub": "config.rs", "path": "src/lib.rs"}]}"#).is_err());
    assert!(load_json(r#"{"files": [{"stub": "config.rs", "path": "build.rs"}]}"#).is_err());
    assert!(load_json(r#"{"files": [{"stub": "config.rs", "path": "src/../x.rs"}]}"#).is_err());
    assert!(load_json(r#"{"env": ["lower=1"]}"#).is_err());
    assert!(
        load_json(r#"{"provider": {"import": "use a::B;\nfn x() {}", "entry": "B,"}}"#).is_err()
    );
    assert!(
        load_json(r#"{"provider": {"import": "use a::B;", "entry": "// nakara:providers:end,"}}"#)
            .is_err()
    );
    assert!(load_json(
            r#"{"provider": {"import": "use nakara::cache::CacheModule;", "entry": "Box::new(nakara::cache::CacheModule::new()),"}}"#
        )
        .is_ok());
    assert!(serde_json::from_str::<Install>(r#"{"providers": []}"#).is_err());
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn imported_names_cover_groups_and_aliases() {
    let mut package = package("p", &[]);
    package.install.provider = Some(ProviderStub {
        name: None,
        import: "use mail::{MailModule, Other as Alias};".into(),
        entry: "Box::new(MailModule),".into(),
    });
    assert_eq!(package.imported_names(), ["MailModule", "Alias"]);
}

fn provider(name: &str, after: &[&str], entry: &str) -> Package {
    let mut package = package(name, after);
    package.install.provider = Some(ProviderStub {
        name: Some(name.trim_start_matches("nakara-").into()),
        import: format!("use x::{};", name.replace('-', "_")),
        entry: entry.into(),
    });
    package
}

#[test]
fn renders_depends_on_from_present_after_packages() {
    let session = provider(
        "nakara-session",
        &["nakara-database", "nakara-redis"],
        "Box::new(SessionModule::new(){depends_on}),",
    );
    let graph = |names: &[&str]| Graph {
        features: BTreeMap::new(),
        packages: names
            .iter()
            .map(|name| provider(name, &[], "Box::new(M),"))
            .collect(),
    };
    let both = graph(&["nakara-database", "nakara-redis"]);
    assert_eq!(session.dependencies(&both), ["database", "redis"]);
    assert_eq!(
        session.entry(&session.dependencies(&both)).unwrap(),
        r#"Box::new(SessionModule::new().depends_on(&["database", "redis"])),"#
    );
    assert_eq!(
        session.entry(&[]).unwrap(),
        "Box::new(SessionModule::new()),"
    );
    for line in [
        "Box::new(SessionModule::new()),",
        r#"Box::new(SessionModule::new().depends_on(&["redis"])),"#,
        r#"Box::new(SessionModule::new().depends_on(&["mailer", "redis"])),"#,
    ] {
        assert!(session.is_entry(line), "{line}");
    }
    for line in [
        r#"Box::new(SessionModule::new().depends_on(&[])),"#,
        r#"Box::new(SessionModule::new().depends_on(&["redis"]).extend("x", x)),"#,
        r#"Box::new(SessionModule::new().depends_on(&[REDIS])),"#,
        "Box::new(CacheModule::new()),",
    ] {
        assert!(!session.is_entry(line), "{line}");
    }
    assert_eq!(session.dependencies(&graph(&["nakara-redis"])), ["redis"]);
}

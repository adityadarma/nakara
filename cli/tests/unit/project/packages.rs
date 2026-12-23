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
fn core_installs_first() {
    let ordered = order(vec![
        package("nakara-cache", &["nakara-redis"]),
        package("nakara-redis", &[]),
        package("nakara-core", &[]),
        package("nakara-auth", &[]),
    ])
    .unwrap();
    let names: Vec<_> = ordered.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names[0], "nakara-core");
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
            r#"{"provider": {"import": "use nakara::cache::CacheProvider;", "entry": "Box::new(nakara::cache::CacheProvider::new()),"}}"#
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
        import: "use mail::{MailProvider, Other as Alias};".into(),
        entry: "Box::new(MailProvider),".into(),
    });
    assert_eq!(package.imported_names(), ["MailProvider", "Alias"]);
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
        "Box::new(SessionProvider::new(){depends_on}),",
    );
    let graph = |names: &[&str]| Graph {
        features: BTreeMap::new(),
        bridges: BTreeMap::new(),
        packages: names
            .iter()
            .map(|name| provider(name, &[], "Box::new(M),"))
            .collect(),
    };
    let both = graph(&["nakara-database", "nakara-redis"]);
    assert_eq!(session.dependencies(&both), ["database", "redis"]);
    assert_eq!(
        session.entry(&session.dependencies(&both)).unwrap(),
        r#"Box::new(SessionProvider::new().depends_on(&["database", "redis"])),"#
    );
    assert_eq!(
        session.entry(&[]).unwrap(),
        "Box::new(SessionProvider::new()),"
    );
    for line in [
        "Box::new(SessionProvider::new()),",
        r#"Box::new(SessionProvider::new().depends_on(&["redis"])),"#,
        r#"Box::new(SessionProvider::new().depends_on(&["mailer", "redis"])),"#,
    ] {
        assert!(session.is_entry(line), "{line}");
    }
    for line in [
        r#"Box::new(SessionProvider::new().depends_on(&[])),"#,
        r#"Box::new(SessionProvider::new().depends_on(&["redis"]).extend("x", x)),"#,
        r#"Box::new(SessionProvider::new().depends_on(&[REDIS])),"#,
        "Box::new(CacheProvider::new()),",
    ] {
        assert!(!session.is_entry(line), "{line}");
    }
    assert_eq!(session.dependencies(&graph(&["nakara-redis"])), ["redis"]);
}

#[test]
fn bridges_chain_and_leave_with_their_features() {
    let features = |names: &[&str]| -> BTreeSet<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    };
    let graph = Graph {
        features: BTreeMap::new(),
        bridges: BTreeMap::from([
            ("a-b".to_owned(), vec!["a".to_owned(), "b".to_owned()]),
            ("a-b-c".to_owned(), vec!["a-b".to_owned(), "c".to_owned()]),
        ]),
        packages: Vec::new(),
    };
    let mut on = features(&["a", "c"]);
    assert!(graph.add_bridges(&mut on, &BTreeSet::new()).is_empty());
    on.insert("b".to_owned());
    assert_eq!(
        graph.add_bridges(&mut on, &BTreeSet::new()),
        ["a-b", "a-b-c"]
    );
    assert_eq!(on, features(&["a", "b", "c", "a-b", "a-b-c"]));

    // A declined bridge is skipped, and so is what depends on it.
    let mut on = features(&["a", "b", "c"]);
    let declined = features(&["a-b"]);
    assert!(graph.add_bridges(&mut on, &declined).is_empty());
    assert_eq!(graph.pending_bridges(&on), features(&["a-b", "a-b-c"]));

    let mut on = features(&["a", "b", "c", "a-b", "a-b-c"]);
    on.remove("b");
    assert_eq!(
        graph.drop_bridges(&mut on, &features(&["b"])),
        ["a-b", "a-b-c"]
    );
    assert_eq!(on, features(&["a", "c"]));
}

#[test]
fn bridges_read_their_needs_from_the_feature_definitions() {
    let features: BTreeMap<String, Vec<String>> = [
        ("view", vec!["dep:nakara-view"]),
        ("http", vec!["dep:nakara-http"]),
        ("database", vec!["dep:nakara-database"]),
        ("validation", vec!["dep:nakara-validation"]),
        (
            "view-http",
            vec!["view", "http", "nakara-view/http", "dep:nakara-view"],
        ),
        (
            "validation-database",
            vec![
                "validation",
                "http",
                "nakara-validation/database-rules",
                "nakara-database?/validation",
            ],
        ),
    ]
    .into_iter()
    .map(|(name, entries)| {
        (
            name.to_owned(),
            entries.into_iter().map(str::to_owned).collect(),
        )
    })
    .collect();
    let metadata = serde_json::json!({ "nakara": {
        "bridges": ["view-http", "validation-database"],
        "bridge-requires": { "validation-database": ["database"] },
    }});
    let bridges = read_bridges(Some(&metadata), &features).unwrap();
    assert_eq!(bridges["view-http"], ["view", "http"]);
    assert_eq!(
        bridges["validation-database"],
        ["validation", "http", "database"]
    );

    for bad in [
        serde_json::json!({ "nakara": { "bridges": ["missing"] } }),
        serde_json::json!({ "nakara": { "bridges": ["view"] } }),
        serde_json::json!({ "nakara": { "bridges": ["view-http"],
            "bridge-requires": { "validation-database": ["database"] } } }),
        serde_json::json!({ "nakara": { "bridges": ["view-http"],
            "bridge-requires": { "view-http": ["missing"] } } }),
    ] {
        assert!(read_bridges(Some(&bad), &features).is_err(), "{bad}");
    }
    assert!(read_bridges(None, &features).unwrap().is_empty());
}

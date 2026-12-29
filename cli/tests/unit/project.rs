use std::collections::BTreeMap;

use super::*;

fn framework() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .canonicalize()
        .unwrap()
}

fn scratch(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("nakara-cli-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    root
}

/// Creates a project whose profile is the one inferred from `features`;
/// `profile` only adds the feature that selects it.
fn new_project(root: &Path, name: &str, profile: Profile, features: &[&str]) -> PathBuf {
    let mut features = strings(features);
    features.extend(
        match profile {
            Profile::Http => Some("http"),
            Profile::Worker => Some("queue"),
            Profile::Scheduler => Some("schedule"),
            Profile::Console => None,
        }
        .map(str::to_owned),
    );
    let (project, inferred) = create(
        root,
        NewProject {
            name: name.into(),
            features,
            drivers: Vec::new(),
            source: NakaraSource::Path(framework()),
        },
    )
    .unwrap();
    assert_eq!(inferred, profile);
    project
}

#[test]
fn driver_choices_enable_only_their_declared_facade_features() {
    let root = scratch("drivers");
    let (_, drivers) = new_catalog(&root, &NakaraSource::Path(framework())).unwrap();
    assert!(
        drivers
            .iter()
            .any(|driver| driver.package == "session" && driver.name == "redis")
    );
    assert_eq!(
        driver_features_from_catalog(&drivers, &["session=redis".into()]).unwrap(),
        ["redis", "session"]
    );
    assert_eq!(
        driver_features_from_catalog(&drivers, &["mail=smtp".into()]).unwrap(),
        ["mail", "mail-smtp"]
    );
    assert_eq!(
        driver_features_from_catalog(&drivers, &["http=actix".into()]).unwrap(),
        ["http", "http-actix"]
    );
    assert_eq!(
        driver_features_from_catalog(&drivers, &["http=axum".into()]).unwrap(),
        ["http", "http-axum"]
    );
    assert!(driver_features_from_catalog(&drivers, &["session=missing".into()]).is_err());

    let servers: Vec<_> = drivers.iter().filter(|d| d.package == "http").collect();
    assert!(servers.iter().all(|d| d.exclusive), "{servers:?}");
    assert!(servers.iter().any(|d| d.name == "axum" && d.default));
    assert!(
        drivers
            .iter()
            .filter(|d| d.package == "database")
            .all(|d| !d.exclusive)
    );
    let error = driver_features_from_catalog(&drivers, &["http=axum".into(), "http=actix".into()])
        .unwrap_err()
        .to_string();
    assert!(error.contains("takes one driver"), "{error}");
    assert!(
        driver_features_from_catalog(&drivers, &["http=axum".into(), "http=axum".into()]).is_ok()
    );
    assert!(
        driver_features_from_catalog(
            &drivers,
            &["database=sqlite".into(), "database=postgres".into()]
        )
        .is_ok()
    );
}

#[test]
fn selected_driver_adds_its_application_dependency() {
    let root = scratch("driver-dependency");
    let (_, catalog) = new_catalog(&root, &NakaraSource::Path(framework())).unwrap();
    let selections = vec!["hash=argon2id".to_string()];
    let project = create(
        &root,
        NewProject {
            name: "demo".into(),
            features: driver_features_from_catalog(&catalog, &selections).unwrap(),
            drivers: selections,
            source: NakaraSource::Path(framework()),
        },
    )
    .unwrap()
    .0;
    let manifest = read(project.join("Cargo.toml"));
    assert!(manifest.contains("\"hash-argon2id\""), "{manifest}");
    assert!(!manifest.contains("argon2 ="), "{manifest}");
    assert!(!manifest.contains("hash-bcrypt"), "{manifest}");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn packages_without_a_chosen_driver_get_their_default_driver() {
    let root = scratch("default-driver");
    let project = new_project(&root, "demo", Profile::Http, &["database", "hash"]);
    let manifest = read(project.join("Cargo.toml"));
    assert!(manifest.contains("\"database-sqlite\""), "{manifest}");
    assert!(manifest.contains("\"hash-argon2id\""), "{manifest}");
    assert!(!manifest.contains("database-postgres"), "{manifest}");

    let chosen = new_project(
        &root,
        "chosen",
        Profile::Http,
        &["database", "database-postgres"],
    );
    let manifest = read(chosen.join("Cargo.toml"));
    assert!(manifest.contains("\"database-postgres\""), "{manifest}");
    assert!(!manifest.contains("database-sqlite"), "{manifest}");
    fs::remove_dir_all(root).unwrap();
}

/// Every file under `root` with its contents.
fn tree(root: &Path) -> BTreeMap<String, String> {
    let mut files = BTreeMap::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let relative = path.strip_prefix(root).unwrap().display().to_string();
                files.insert(relative, fs::read_to_string(&path).unwrap());
            }
        }
    }
    files
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

fn read(path: impl AsRef<Path>) -> String {
    fs::read_to_string(path).unwrap()
}

#[test]
fn new_writes_package_stubs_and_gitignore() {
    let root = scratch("new");
    let project = new_project(&root, "demo-api", Profile::Http, &["database", "session"]);
    let manifest = read(project.join("Cargo.toml"));
    assert!(manifest.contains(
        "features = [\"database\", \"database-http\", \"database-sqlite\", \"http\", \"http-axum\", \"session\"]"
    ));
    assert!(manifest.contains("profile = \"http\""));
    assert!(manifest.contains("edition = \"2024\"\n"), "{manifest}");
    assert!(!project.join(".cargo").exists());
    let ignore = read(project.join(".gitignore"));
    for line in ["/target", ".env", "*.db.migrate.lock"] {
        assert!(ignore.lines().any(|found| found == line), "{ignore}");
    }
    let providers = read(project.join("src/providers/mod.rs"));
    let database = providers.find("DatabaseProvider::new()").unwrap();
    let session = providers.find("SessionProvider::new()").unwrap();
    assert!(database < session);
    // Files come from the stubs of the crates that own them.
    let crates = framework().join("crates");
    assert_eq!(
        read(project.join("src/kernel.rs")),
        read(crates.join("http/stubs/kernel.rs"))
    );
    assert_eq!(
        read(project.join("src/database/migrations/mod.rs")),
        read(crates.join("database/stubs/migrations/mod.rs"))
    );
    // The session config holds the default driver's fragment only.
    let session = read(project.join("src/config/session.rs"));
    assert!(session.contains(".default(\"array\")"), "{session}");
    assert!(session.contains("(\"array\".into(),"), "{session}");
    assert!(!session.contains("{drivers}") && !session.contains("{default}"));
    assert!(!session.contains("//"), "{session}");
    assert!(!session.contains("FileDriverConfig"), "{session}");
    // The HTTP server reads `HTTP_*`, not the application's `APP_*`.
    let server = read(project.join("src/config/server.rs"));
    assert!(
        server.contains("HTTP_HOST") && server.contains("HTTP_PORT"),
        "{server}"
    );
    assert!(read(project.join("src/config/mod.rs")).contains("server::server,"));
    let env = read(project.join(".env.example"));
    assert!(
        env.contains("HTTP_HOST=127.0.0.1\n") && env.contains("HTTP_PORT=3000\n"),
        "{env}"
    );
    assert!(
        !env.contains("APP_HOST") && !env.contains("APP_PORT"),
        "{env}"
    );
    assert!(doctor(&project).unwrap().contains("status: ok"));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn add_matches_new_and_remove_restores_the_project() {
    let root = scratch("roundtrip");
    let expected = scratch("roundtrip-expected");
    let plain = new_project(&root, "demo", Profile::Http, &[]);
    let original = tree(&plain);
    let all = [
        "cache",
        "database",
        "queue",
        "redis",
        "session",
        "storage",
        "mail",
        "crypt",
        "authentication",
    ];
    let full = new_project(&expected, "demo", Profile::Http, &all);

    // Added out of order: files still follow install order.
    let report = add_features(
        &plain,
        &strings(&[
            "session",
            "cache",
            "authentication",
            "redis",
            "queue",
            "storage",
            "mail",
            "crypt",
            "database",
        ]),
        &[],
        false,
    )
    .unwrap();
    assert!(
        report
            .changes
            .contains(&"update src/providers/mod.rs".to_owned())
    );
    assert_eq!(tree(&plain), tree(&full));
    assert!(doctor(&plain).unwrap().contains("status: ok"));

    remove_features(&plain, &strings(&all), false).unwrap();
    assert_eq!(tree(&plain), original);
    assert!(!plain.join("src/database").exists());
    assert!(
        doctor(&plain)
            .unwrap()
            .contains("nakara features: http, http-axum\n")
    );
    fs::remove_dir_all(root).unwrap();
    fs::remove_dir_all(expected).unwrap();
}

#[test]
fn doctor_finds_missing_wiring_and_add_restores_it() {
    let root = scratch("repair");
    let project = new_project(&root, "repair", Profile::Http, &["cache"]);
    let providers = project.join("src/providers/mod.rs");
    let generated = read(&providers);
    fs::write(
        &providers,
        remove_lines(
            &generated,
            &[
                "use nakara::cache::CacheProvider;",
                "Box::new(CacheProvider::new()),",
            ],
        ),
    )
    .unwrap();
    let report = doctor(&project).unwrap();
    assert!(
        report.contains("problem: missing for nakara-cache: CacheProvider in src/providers/mod.rs")
    );
    add_features(&project, &strings(&["cache"]), &[], false).unwrap();
    assert_eq!(read(&providers), generated);
    assert!(doctor(&project).unwrap().contains("status: ok"));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn config_registry_is_one_list_and_rejects_the_old_format() {
    let root = scratch("configs");
    let project = new_project(&root, "configs", Profile::Http, &["cache", "redis"]);
    let config = project.join("src/config/mod.rs");
    // One `module::loader` line per config, in install order.
    assert!(read(&config).ends_with(
        "nakara::core::configs![\n    app::app,\n    server::server,\n    redis::redis,\n    cache::cache,\n    // nakara:configs:end\n];\n"
    ));
    let before = read(&config);
    add_features(&project, &strings(&["cache"]), &[], false).unwrap();
    assert_eq!(read(&config), before);

    fs::write(
        &config,
        "mod cache;\n// nakara:modules:end\npub fn register(builder: B) -> B {\n    // nakara:configs:end\n    builder\n}\n",
    )
    .unwrap();
    let error = add_features(&project, &strings(&["database"]), &[], false).unwrap_err();
    assert!(error.to_string().contains("old format"), "{error}");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn providers_depend_on_installed_connection_modules() {
    let root = scratch("depends");
    let full = new_project(
        &root,
        "full",
        Profile::Http,
        &["database", "redis", "cache", "queue", "session"],
    );
    let providers = read(full.join("src/providers/mod.rs"));
    for line in [
        r#"Box::new(CacheProvider::new().depends_on(&["redis"])),"#,
        r#"Box::new(QueueProvider::new().depends_on(&["database", "redis"]).source(crate::jobs::ApplicationJobs)),"#,
        r#"Box::new(SessionProvider::new().depends_on(&["database", "redis"])),"#,
    ] {
        assert!(providers.contains(line), "{line}\n{providers}");
    }

    // Only installed modules are named, because depends_on on a module
    // that is not registered fails at startup.
    let project = new_project(&root, "plain", Profile::Http, &["cache", "session"]);
    let path = project.join("src/providers/mod.rs");
    let plain = read(&path);
    assert!(plain.contains("Box::new(CacheProvider::new()),"));
    assert!(plain.contains("Box::new(SessionProvider::new()),"));
    assert!(!plain.contains(".depends_on(&["));

    // Adding redis updates the entries generated earlier; removing it
    // restores them.
    add_features(&project, &strings(&["redis"]), &[], false).unwrap();
    let with_redis = read(&path);
    assert!(with_redis.contains(r#"Box::new(CacheProvider::new().depends_on(&["redis"])),"#));
    assert!(with_redis.contains(r#"Box::new(SessionProvider::new().depends_on(&["redis"])),"#));
    assert!(doctor(&project).unwrap().contains("status: ok"));
    add_features(&project, &strings(&["database"]), &[], false).unwrap();
    assert!(
        read(&path)
            .contains(r#"Box::new(SessionProvider::new().depends_on(&["database", "redis"])),"#)
    );
    remove_features(&project, &strings(&["database", "redis"]), false).unwrap();
    assert_eq!(read(&path), plain);

    // A stale list after editing Cargo.toml by hand is reported, and any
    // `add` brings it up to date.
    fs::write(
        &path,
        plain.replace(
            "Box::new(CacheProvider::new()),",
            r#"Box::new(CacheProvider::new().depends_on(&["redis"])),"#,
        ),
    )
    .unwrap();
    assert!(
        doctor(&project)
            .unwrap()
            .contains(r#"but the enabled packages call for `Box::new(CacheProvider::new()),`"#)
    );
    add_features(&project, &strings(&["cache"]), &[], false).unwrap();
    assert_eq!(read(&path), plain);

    // A hand-edited entry is kept, with a note, when its dependencies
    // change; one still naming a removed module stops `remove`.
    let edited = plain.replace(
        "Box::new(CacheProvider::new()),",
        r#"Box::new(CacheProvider::new().extend("memcached", memcached)),"#,
    );
    fs::write(&path, &edited).unwrap();
    let report = add_features(&project, &strings(&["redis"]), &[], false).unwrap();
    assert!(
        report
            .notes
            .iter()
            .any(|note| note.contains("CacheProvider entry was edited")),
        "{:?}",
        report.notes
    );
    assert!(read(&path).contains(r#"CacheProvider::new().extend("memcached", memcached)"#));
    let pinned = read(&path).replace(
        r#"Box::new(SessionProvider::new().depends_on(&["redis"])),"#,
        r#"Box::new(SessionProvider::new().depends_on(&["redis"]).extend("x", x)),"#,
    );
    fs::write(&path, &pinned).unwrap();
    let error = remove_features(&project, &strings(&["redis"]), false).unwrap_err();
    assert!(error.to_string().contains("provider `redis`"), "{error}");
    assert_eq!(read(&path), pinned);

    // An entry split over several lines is not duplicated by a repair.
    let split = plain.replace(
        "        Box::new(CacheProvider::new()),\n",
        "        Box::new(\n            CacheProvider::new(),\n        ),\n",
    );
    fs::write(&path, &split).unwrap();
    let report = add_features(&project, &strings(&["cache"]), &[], false).unwrap();
    assert_eq!(read(&path).matches("CacheProvider::new()").count(), 1);
    assert!(
        read(&path).contains("        Box::new(\n            CacheProvider::new(),\n        ),\n")
    );
    assert!(
        report
            .notes
            .iter()
            .any(|note| note.contains("does not recognize"))
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn scheduler_profile_comes_from_schedule_package_without_http() {
    let root = scratch("scheduler-profile");
    let project = new_project(&root, "scheduler", Profile::Scheduler, &[]);
    let manifest = read(project.join("Cargo.toml"));
    assert!(manifest.contains("features = [\"schedule\"]"));
    assert!(manifest.contains("profile = \"scheduler\""));
    assert_eq!(
        read(project.join("src/kernel.rs")),
        read(framework().join("crates/schedule/stubs/kernel.rs"))
    );
    assert!(project.join("src/schedules/mod.rs").is_file());
    assert!(read(project.join("src/providers/mod.rs")).contains("ScheduleProvider::new()"));
    assert!(!manifest.contains("\"http\""));
    assert!(doctor(&project).unwrap().contains("status: ok"));

    // Removing the profile provider switches an untouched project to the
    // console profile, like worker/http profiles.
    remove_features(&project, &strings(&["schedule"]), false).unwrap();
    assert!(read(project.join("Cargo.toml")).contains("profile = \"console\""));
    assert!(!project.join("src/schedules/mod.rs").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn dry_run_writes_nothing() {
    let root = scratch("dry");
    let project = new_project(&root, "dry", Profile::Http, &[]);
    let before = tree(&project);
    let report = add_features(&project, &strings(&["cache"]), &[], true).unwrap();
    assert!(
        report
            .changes
            .contains(&"create src/config/cache.rs".to_owned())
    );
    assert_eq!(tree(&project), before);
    let report = remove_features(&project, &strings(&["http"]), true).unwrap();
    assert!(report.changes.contains(&"update src/kernel.rs".to_owned()));
    assert_eq!(tree(&project), before);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn remove_keeps_edited_files_and_refuses_hand_written_references() {
    let root = scratch("edited");
    let project = new_project(&root, "edited", Profile::Worker, &["database", "cache"]);
    // `session` names `nakara-database?/session`, a weak feature; `database`
    // alone must not bring session wiring along.
    assert!(!project.join("src/config/session.rs").exists());
    assert!(!read(project.join("src/providers/mod.rs")).contains("SessionProvider"));
    let migrations = project.join("src/database/migrations/mod.rs");
    let edited = read(&migrations).replace(
        "    // nakara:items:end",
        "    // keep\n    // nakara:items:end",
    );
    fs::write(&migrations, &edited).unwrap();

    let report = remove_features(&project, &strings(&["database", "queue"]), false).unwrap();
    assert_eq!(read(&migrations), edited);
    assert!(!project.join("src/database/mod.rs").exists());
    assert!(
        report
            .notes
            .iter()
            .any(|note| note.contains("kept src/database/migrations/mod.rs"))
    );
    // The worker profile came from nakara-queue; the unchanged kernel moves
    // to the console profile of nakara-core.
    assert_eq!(
        read(project.join("src/kernel.rs")),
        read(framework().join("crates/core/stubs/kernel.rs"))
    );
    assert!(read(project.join("Cargo.toml")).contains("profile = \"console\""));
    assert!(!read(project.join("src/lib.rs")).contains("pub mod database;"));

    let providers = project.join("src/providers/mod.rs");
    let customized = read(&providers).replace(
        "CacheProvider::new()",
        "CacheProvider::new().depends_on(&[])",
    );
    fs::write(&providers, &customized).unwrap();
    let manifest = read(project.join("Cargo.toml"));
    let error = remove_features(&project, &strings(&["cache"]), false).unwrap_err();
    assert!(error.to_string().contains("CacheProvider"));
    assert_eq!(read(project.join("Cargo.toml")), manifest);
    assert_eq!(read(&providers), customized);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn guards_dependents_profiles_and_unknown_features() {
    let root = scratch("guards");
    let http = new_project(&root, "web", Profile::Http, &["session"]);
    let error = remove_features(&http, &strings(&["http"]), false).unwrap_err();
    assert!(error.to_string().contains("`session`"), "{error}");
    let error = add_features(&http, &strings(&["mailer"]), &[], false).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("unknown Nakara feature `mailer`")
    );

    // An unchanged HTTP kernel moves to the console profile.
    remove_features(&http, &strings(&["session", "http"]), false).unwrap();
    assert!(!read(http.join("src/kernel.rs")).contains("HttpKernel"));
    assert!(read(http.join("src/modules/mod.rs")).contains("pub fn all()"));
    assert!(read(http.join("src/lib.rs")).contains("pub mod modules;"));
    assert!(doctor(&http).unwrap().contains("status: ok"));

    // An edited one is left to the developer.
    let edited = new_project(&root, "edited", Profile::Http, &[]);
    let kernel = edited.join("src/kernel.rs");
    fs::write(&kernel, read(&kernel) + "// custom\n").unwrap();
    let error = remove_features(&edited, &strings(&["http"]), false).unwrap_err();
    assert!(error.to_string().contains("`http` profile"), "{error}");

    let worker = new_project(&root, "jobs", Profile::Worker, &[]);
    let report = add_features(&worker, &strings(&["validation-http"]), &[], false).unwrap();
    assert!(report.features.contains(&"http".to_owned()));
    assert!(
        report
            .notes
            .iter()
            .any(|note| note.contains("`http` profile"))
    );
    remove_features(&worker, &strings(&["validation-http", "http"]), false).unwrap();
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn remove_reports_application_code_that_still_uses_the_feature() {
    let root = scratch("usage");
    let project = new_project(&root, "usage", Profile::Http, &["cache"]);
    fs::write(project.join("src/stats.rs"), "use nakara::cache::Cache;\n").unwrap();
    let report = remove_features(&project, &strings(&["cache"]), true).unwrap();
    assert!(
        report
            .notes
            .iter()
            .any(|note| note.contains("src/stats.rs still uses nakara::cache"))
    );
    fs::remove_dir_all(root).unwrap();
}

/// A third-party package declares its stubs exactly like official crates.
fn third_party(root: &Path, name: &str, stub: &str) -> PathBuf {
    let package = root.join(name);
    fs::create_dir_all(package.join("src")).unwrap();
    fs::create_dir_all(package.join("stubs")).unwrap();
    fs::write(package.join("src/lib.rs"), "").unwrap();
    fs::write(
        package.join("stubs/config.rs"),
        "pub fn newsletter() -> Result<(), String> {\n    Ok(())\n}\n",
    )
    .unwrap();
    fs::write(
        package.join("Cargo.toml"),
        format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[package.metadata.nakara.install]\nafter = [\"nakara-redis\"]\nconfig = {{ name = \"newsletter\", stub = \"{stub}\" }}\nprovider = {{ import = \"use {crate_name}::NewsletterProvider;\", entry = \"Box::new(NewsletterProvider),\" }}\nenv = [\"NEWSLETTER_TRANSPORT=log\"]\n",
            crate_name = name.replace('-', "_")
        ),
    )
    .unwrap();
    package
}

#[test]
fn package_add_wires_third_party_packages_and_rolls_back_bad_ones() {
    let root = scratch("third-party");
    let project = new_project(&root, "app", Profile::Http, &["redis"]);
    let mailer = third_party(&root, "nakara-mailer", "config.rs");
    let report = add_package(&project, "nakara-mailer", Some(&mailer), &[]).unwrap();
    assert!(
        report
            .changes
            .contains(&"create src/config/newsletter.rs".to_owned())
    );
    let providers = read(project.join("src/providers/mod.rs"));
    assert!(providers.contains("use nakara_mailer::NewsletterProvider;"));
    let redis = providers.find("Box::new(RedisProvider),").unwrap();
    let mail = providers.find("Box::new(NewsletterProvider),").unwrap();
    assert!(redis < mail);
    assert!(read(project.join("src/config/mod.rs")).contains("    newsletter::newsletter,\n"));
    assert!(read(project.join(".env.example")).contains("NEWSLETTER_TRANSPORT=log\n"));
    let diagnosis = doctor(&project).unwrap();
    assert!(diagnosis.contains("status: ok"), "{diagnosis}");

    let before = tree(&project);
    let escape = third_party(&root, "nakara-escape", "../../escape.rs");
    let error = add_package(&project, "nakara-escape", Some(&escape), &[]).unwrap_err();
    assert!(
        format!("{error:#}").contains("must be relative"),
        "{error:#}"
    );
    assert_eq!(tree(&project), before);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn facade_dependency_names_its_source() {
    assert_eq!(
        NakaraSource::Registry {
            version: "0.1.0".into()
        }
        .dependency(),
        "version = \"0.1.0\""
    );
    assert_eq!(
        NakaraSource::Path("/tmp/nakara".into()).dependency(),
        "path = \"/tmp/nakara\""
    );
}

fn enabled(project: &Path) -> BTreeSet<String> {
    read_features(&read(project.join("Cargo.toml"))).unwrap()
}

#[test]
fn bridges_follow_the_features_they_connect() {
    let root = scratch("bridges");
    let (offered, _) = new_catalog(&root, &NakaraSource::Path(framework())).unwrap();
    assert!(offered.contains(&"view".to_owned()));
    for bridge in [
        "view-http",
        "view-session",
        "view-authentication",
        "validation-http",
        "validation-multipart",
        "validation-session",
        "validation-database",
        "authentication-database",
        "database-http",
    ] {
        assert!(!offered.contains(&bridge.to_owned()), "{bridge} is offered");
    }

    // `new`: the HTTP profile brings `http`, so `view` connects to it.
    let web = new_project(
        &root,
        "web",
        Profile::Http,
        &["view", "validation", "database"],
    );
    let features = enabled(&web);
    for bridge in [
        "view-http",
        "validation-http",
        "validation-multipart",
        "validation-database",
        "database-http",
    ] {
        assert!(features.contains(bridge), "{bridge} missing: {features:?}");
    }
    assert!(!features.contains("authentication-database"));

    // Without `http` nothing connects to it.
    let tool = new_project(&root, "tool", Profile::Console, &["view"]);
    assert!(!enabled(&tool).contains("view-http"));

    // `add`: the connector appears when its last feature does.
    let report = add_features(&tool, &strings(&["http"]), &[], false).unwrap();
    assert!(enabled(&tool).contains("view-http"));
    assert!(
        report
            .notes
            .iter()
            .any(|note| note.contains("enabled `view-http`")),
        "{:?}",
        report.notes
    );

    // `remove`: it leaves with any feature it connects.
    let report = remove_features(&web, &strings(&["view"]), false).unwrap();
    let features = enabled(&web);
    assert!(!features.contains("view-http"));
    assert!(features.contains("validation-http"));
    assert!(
        report
            .notes
            .iter()
            .any(|note| note.contains("disabled `view-http`")),
        "{:?}",
        report.notes
    );
    remove_features(&web, &strings(&["validation"]), false).unwrap();
    let features = enabled(&web);
    for bridge in [
        "validation-http",
        "validation-multipart",
        "validation-database",
    ] {
        assert!(!features.contains(bridge), "{bridge} stayed: {features:?}");
    }
    assert!(features.contains("database") && features.contains("http"));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_connector_removed_by_hand_stays_off() {
    let root = scratch("declined-bridge");
    let project = new_project(&root, "app", Profile::Http, &["view"]);
    assert!(enabled(&project).contains("view-http"));
    remove_features(&project, &strings(&["view-http"]), false).unwrap();
    assert!(enabled(&project).contains("view"));
    add_features(&project, &strings(&["cache"]), &[], false).unwrap();
    assert!(!enabled(&project).contains("view-http"));
    fs::remove_dir_all(root).unwrap();
}

fn auth_config(project: &Path) -> String {
    read(project.join("src/config/auth.rs"))
}

#[test]
fn auth_config_follows_the_chosen_drivers() {
    let root = scratch("auth-drivers");
    let (_, declared) = new_catalog(&root, &NakaraSource::Path(framework())).unwrap();
    let create_with = |name: &str, drivers: &[&str]| {
        let drivers = strings(drivers);
        let mut features = strings(&["http", "authentication"]);
        features.extend(driver_features_from_catalog(&declared, &drivers).unwrap());
        create(
            &root,
            NewProject {
                name: name.into(),
                features,
                drivers,
                source: NakaraSource::Path(framework()),
            },
        )
        .unwrap()
        .0
    };

    let token = create_with("token-app", &[]);
    let config = auth_config(&token);
    assert!(
        config.contains("\"api\".into(),") && config.contains("driver: \"token\".into(),"),
        "{config}"
    );
    assert!(config.contains("default(\"api\")"), "{config}");
    assert!(!config.contains("session"), "{config}");

    let session = create_with("session-app", &["authentication=session"]);
    let config = auth_config(&session);
    assert!(
        config.contains("\"web\".into(),") && config.contains("driver: \"session\".into(),"),
        "{config}"
    );
    assert!(config.contains("default(\"web\")"), "{config}");
    assert!(!config.contains("TokenDriverConfig"), "{config}");
    assert!(enabled(&session).contains("session"));

    let both = create_with(
        "both-app",
        &[
            "authentication=session",
            "authentication=token",
            "authentication=basic",
        ],
    );
    let config = auth_config(&both);
    for guard in ["api", "web", "basic"] {
        assert!(
            config.contains(&format!("\"{guard}\".into(),")),
            "{guard}: {config}"
        );
    }
    // `web` (session) comes before `api` (token) whatever the install order.
    assert!(config.contains("default(\"web\")"), "{config}");

    let api_basic = create_with(
        "api-basic-app",
        &["authentication=token", "authentication=basic"],
    );
    assert!(
        auth_config(&api_basic).contains("default(\"api\")"),
        "{}",
        auth_config(&api_basic)
    );

    // `remove` deletes the generated file whichever drivers produced it.
    remove_features(&both, &strings(&["authentication"]), false).unwrap();
    assert!(!both.join("src/config/auth.rs").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn every_package_with_drivers_renders_a_config_for_each_driver() {
    let root = scratch("driver-configs");
    let project = new_project(
        &root,
        "app",
        Profile::Http,
        &[
            "authentication",
            "cache",
            "database",
            "hash",
            "mail",
            "queue",
            "redis",
            "schedule",
            "session",
            "storage",
        ],
    );
    let graph = resolve(&read(project.join("Cargo.toml")), &project).unwrap();
    let mut checked = 0;
    for package in &graph.packages {
        let install = &package.install;
        if install.drivers.is_empty() {
            continue;
        }
        let default = install.default_driver.as_deref();
        assert!(
            default.is_some_and(|name| install.drivers.contains_key(name)),
            "{} has drivers but no valid default_driver",
            package.name
        );
        // A config without `{drivers}` does not depend on the chosen driver
        // (the HTTP server config), so there is no fragment to check.
        let Some(stub) = &install.config else {
            continue;
        };
        if !package.stub(&stub.stub).contains("{drivers}") {
            continue;
        }
        for (name, driver) in &install.drivers {
            assert!(
                driver.config.is_some(),
                "{}: {name} has no config",
                package.name
            );
            let config = package.config_stub(&[name]).unwrap();
            let entry = driver.entry.as_deref().unwrap_or(name);
            assert!(
                config.contains(&format!("\"{entry}\"")),
                "{}: {name}: {config}",
                package.name
            );
            assert!(
                !config.contains("{drivers}")
                    && !config.contains("{guards}")
                    && !config.contains("{default}"),
                "{}: {name}: {config}",
                package.name
            );
            for other in install.drivers.keys().filter(|other| *other != name) {
                let other_entry = install.drivers[other].entry.as_deref().unwrap_or(other);
                if other_entry != entry {
                    assert!(
                        !config.contains(&format!("\"{other_entry}\".into()")),
                        "{}: {name} config holds {other}",
                        package.name
                    );
                }
            }
            checked += 1;
        }
    }
    assert!(checked >= 20, "only {checked} drivers checked");

    let session = graph.get("nakara-session").unwrap();
    assert!(
        session
            .env_lines(&["redis"])
            .contains(&"SESSION_DRIVER=redis".to_owned())
    );
    assert!(
        session
            .env_lines(&[])
            .contains(&"SESSION_DRIVER=array".to_owned())
    );
    let database = graph.get("nakara-database").unwrap();
    let lines = database.env_lines(&["postgres"]);
    assert!(
        lines.contains(&"DB_CONNECTION=pgsql".to_owned()),
        "{lines:?}"
    );
    assert!(lines.contains(&"DB_PORT=5432".to_owned()), "{lines:?}");
    assert!(lines.iter().all(|line| !line.starts_with("DB_PGSQL_")));
    let lines = database.env_lines(&[]);
    assert!(
        lines.contains(&"DB_DATABASE=app.db".to_owned()),
        "{lines:?}"
    );
    assert!(lines.iter().all(|line| !line.starts_with("DB_HOST=")));
    for name in database.install.drivers.keys() {
        let config = database.config_stub(&[name]).unwrap();
        for old in ["DB_PGSQL_", "DB_MYSQL_", "DB_MARIADB_", "DB_SQLITE_"] {
            assert!(!config.contains(old), "{name}: {config}");
        }
    }
    let redis = graph.get("nakara-redis").unwrap();
    let lines = redis.env_lines(&[]);
    assert!(
        lines.contains(&"REDIS_HOST=127.0.0.1".to_owned()),
        "{lines:?}"
    );
    assert!(lines.contains(&"REDIS_PORT=6379".to_owned()), "{lines:?}");
    let redis_config = redis.config_stub(&[]).unwrap();
    for old in ["REDIS_DEFAULT_", "REDIS_CACHE_"] {
        assert!(!redis_config.contains(old), "{redis_config}");
    }
    let cases: [(&str, &[&str]); 4] = [
        (
            "nakara-session",
            &[
                "SESSION_DB_",
                "SESSION_REDIS_",
                "SESSION_FILES_",
                "SESSION_COOKIE_",
            ],
        ),
        ("nakara-cache", &["CACHE_DB_", "CACHE_REDIS_"]),
        ("nakara-queue", &["QUEUE_DB_", "QUEUE_REDIS_"]),
        ("nakara-schedule", &["SCHEDULE_REDIS_", "SCHEDULE_DB_"]),
    ];
    for (package, olds) in cases {
        let package = graph.get(package).unwrap();
        for name in package.install.drivers.keys() {
            let config = package.config_stub(&[name]).unwrap();
            for old in olds {
                assert!(!config.contains(old), "{name}: {config}");
            }
        }
    }
    let storage = graph.get("nakara-storage").unwrap();
    let s3 = storage.config_stub(&["s3"]).unwrap();
    for name in [
        "AWS_BUCKET",
        "AWS_DEFAULT_REGION",
        "AWS_ACCESS_KEY_ID",
        "AWS_SECRET_ACCESS_KEY",
    ] {
        assert!(s3.contains(name), "{name}: {s3}");
    }
    assert!(!s3.contains("STORAGE_S3"), "{s3}");
    let lines = storage.env_lines(&["s3"]);
    for blank in [
        "AWS_BUCKET=",
        "AWS_ACCESS_KEY_ID=",
        "AWS_SECRET_ACCESS_KEY=",
    ] {
        assert!(lines.contains(&blank.to_owned()), "{blank}: {lines:?}");
    }
    assert!(lines.iter().all(|line| !line.starts_with("STORAGE_S3")));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn logging_is_an_optional_package_with_its_own_config_and_env() {
    let root = scratch("logging");
    let plain = new_project(&root, "quiet", Profile::Http, &[]);
    assert!(!enabled(&plain).contains("logging"));
    assert!(!plain.join("src/config/logging.rs").exists());
    assert!(!read(plain.join("src/config/mod.rs")).contains("logging::logging"));
    assert!(!read(plain.join(".env.example")).contains("LOG_"));

    add_features(&plain, &strings(&["logging"]), &[], false).unwrap();
    let config = read(plain.join("src/config/logging.rs"));
    assert!(
        config.contains("LOG_LEVEL") && config.contains("LOG_FORMAT"),
        "{config}"
    );
    assert!(!config.contains("//"), "{config}");
    assert!(read(plain.join("src/config/mod.rs")).contains("    logging::logging,\n"));
    let env = read(plain.join(".env.example"));
    assert!(
        env.contains("LOG_LEVEL=info\n")
            && env.contains("LOG_FORMAT=compact\n")
            && env.contains("LOG_COLOR=auto\n"),
        "{env}"
    );

    remove_features(&plain, &strings(&["logging"]), false).unwrap();
    assert!(!plain.join("src/config/logging.rs").exists());
    assert!(!read(plain.join("src/config/mod.rs")).contains("logging::logging"));
    assert!(!read(plain.join(".env.example")).contains("LOG_"));
    fs::remove_dir_all(root).unwrap();
}

fn set(features: &[&str]) -> BTreeSet<String> {
    features.iter().map(|feature| feature.to_string()).collect()
}

#[test]
fn the_profile_follows_http_then_queue_then_schedule() {
    assert_eq!(
        Profile::infer(&set(&["http", "queue", "schedule"])),
        Profile::Http
    );
    assert_eq!(Profile::infer(&set(&["http", "database"])), Profile::Http);
    assert_eq!(
        Profile::infer(&set(&["queue", "schedule"])),
        Profile::Worker
    );
    assert_eq!(
        Profile::infer(&set(&["queue", "database"])),
        Profile::Worker
    );
    assert_eq!(
        Profile::infer(&set(&["schedule", "cache"])),
        Profile::Scheduler
    );
    assert_eq!(
        Profile::infer(&set(&["database", "cache"])),
        Profile::Console
    );
    assert_eq!(Profile::infer(&set(&[])), Profile::Console);
}

#[test]
fn features_alone_pick_the_profile_of_a_new_project() {
    let root = scratch("infer");
    let make = |name: &str, features: &[&str]| {
        let (project, profile) = create(
            &root,
            NewProject {
                name: name.into(),
                features: strings(features),
                drivers: Vec::new(),
                source: NakaraSource::Path(framework()),
            },
        )
        .unwrap();
        (project, profile)
    };

    let (web, profile) = make("web", &["http", "database"]);
    assert_eq!(profile, Profile::Http);
    assert!(read(web.join("src/kernel.rs")).contains("HttpKernel"));
    assert!(read(web.join("Cargo.toml")).contains("profile = \"http\""));

    // No `http`, so a feature that is not HTTP never gives a server.
    let (tool, profile) = make("tool", &["database"]);
    assert_eq!(profile, Profile::Console);
    assert!(!read(tool.join("src/kernel.rs")).contains("HttpKernel"));
    assert!(read(tool.join("src/modules/mod.rs")).contains("pub fn all()"));

    let (jobs, profile) = make("jobs", &["queue", "schedule"]);
    assert_eq!(profile, Profile::Worker);
    assert!(read(jobs.join("Cargo.toml")).contains("profile = \"worker\""));

    let (clock, profile) = make("clock", &["schedule"]);
    assert_eq!(profile, Profile::Scheduler);
    assert!(read(clock.join("Cargo.toml")).contains("profile = \"scheduler\""));

    // A server driver alone enables `http` through its features.
    let (_, drivers) = new_catalog(&root, &NakaraSource::Path(framework())).unwrap();
    let selections = vec!["http=axum".to_string()];
    let (_, profile) = create(
        &root,
        NewProject {
            name: "driver-only".into(),
            features: driver_features_from_catalog(&drivers, &selections).unwrap(),
            drivers: selections,
            source: NakaraSource::Path(framework()),
        },
    )
    .unwrap();
    assert_eq!(profile, Profile::Http);
    fs::remove_dir_all(root).unwrap();
}

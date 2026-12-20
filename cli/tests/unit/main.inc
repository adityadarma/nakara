// Compiled as a child module to retain access to crate-private details.
use std::fs;

use super::*;
#[test]
fn finds_the_application_only_from_its_own_root() {
    let root = std::env::temp_dir().join(format!("nakara-cli-layout-{}", std::process::id()));
    let app = root.join("examples/full");
    fs::create_dir_all(app.join("src")).unwrap();
    fs::write(app.join("Cargo.toml"), "[package]\nname = \"app\"\n").unwrap();
    fs::write(app.join("src/main.rs"), "fn main() {}\n").unwrap();
    assert_eq!(locate_application(&app).unwrap(), app);
    // A directory that only contains an application is not one itself.
    let error = locate_application(&root).unwrap_err().to_string();
    assert!(error.contains("run from its root"), "{error}");
    fs::remove_dir_all(root).unwrap();
}
fn driver(package: &str, name: &str, features: &[&str]) -> project::DriverChoice {
    project::DriverChoice {
        package: package.into(),
        name: name.into(),
        features: features.iter().map(|feature| feature.to_string()).collect(),
        dependencies: Default::default(),
        exclusive: false,
        default: false,
    }
}

#[test]
fn feature_picker_hides_features_that_only_select_a_driver() {
    let available: Vec<String> = [
        "database",
        "database-http",
        "database-sqlite",
        "hash",
        "hash-argon2id",
        "http",
        "http-actix",
        "redis",
        "session",
        "storage",
        "storage-s3",
    ]
    .map(String::from)
    .to_vec();
    let drivers = [
        driver("database", "sqlite", &["database", "database-sqlite"]),
        driver("hash", "argon2id", &["hash", "hash-argon2id"]),
        driver("http", "actix", &["http", "http-actix"]),
        driver("session", "redis", &["session", "redis"]),
        driver("storage", "s3", &["storage", "storage-s3"]),
    ];
    assert_eq!(
        pickable_features(&available, &drivers),
        [
            "database",
            "database-http",
            "hash",
            "http",
            "redis",
            "session",
            "storage"
        ]
    );
}
#[test]
fn framework_version_matches_workspace_version() {
    let manifest =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../Cargo.toml")).unwrap();
    let manifest: toml_edit::DocumentMut = manifest.parse().unwrap();
    assert_eq!(
        manifest["workspace"]["package"]["version"].as_str(),
        Some(FRAMEWORK_VERSION)
    );
}
#[test]
fn http_server_is_picked_as_a_driver_not_as_a_feature() {
    let root = std::env::temp_dir().join(format!("nakara-cli-http-driver-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let source = NakaraSource::Path(Path::new(env!("CARGO_MANIFEST_DIR")).join(".."));
    let (available, drivers) = project::new_catalog(&root, &source).unwrap();
    let pickable = pickable_features(&available, &drivers);
    assert!(pickable.contains(&"http".to_owned()), "{pickable:?}");
    for hidden in ["http-axum", "http-actix", "database-http"] {
        assert!(!pickable.contains(&hidden.to_owned()), "{hidden} is listed");
    }
    let names: Vec<_> = drivers
        .iter()
        .filter(|driver| driver.package == "http")
        .map(|driver| driver.name.as_str())
        .collect();
    assert_eq!(names, ["actix", "axum"]);
    fs::remove_dir_all(root).unwrap();
}
#[test]
fn version_flag_accepts_short_and_long_forms() {
    for flag in ["-v", "-V", "--version"] {
        let error = Cli::try_parse_from(["nakara", flag]).err().unwrap();
        assert_eq!(
            error.kind(),
            clap::error::ErrorKind::DisplayVersion,
            "{flag}"
        );
    }
}

// Compiled as a child module to retain access to crate-private details.
use super::*;
#[test]
fn finds_application_from_its_root_or_framework_root() {
    let root = std::env::temp_dir().join(format!("nakara-cli-layout-{}", std::process::id()));
    let app = root.join("examples/app");
    fs::create_dir_all(app.join("src")).unwrap();
    fs::write(app.join("Cargo.toml"), "[package]\nname = \"app\"\n").unwrap();
    fs::write(app.join("src/main.rs"), "fn main() {}\n").unwrap();
    assert_eq!(locate_application(&root).unwrap(), app);
    assert_eq!(locate_application(&app).unwrap(), app);
    fs::remove_dir_all(root).unwrap();
}
#[test]
fn generator_creates_module_and_rejects_bad_names() {
    let root = std::env::temp_dir().join(format!("nakara-cli-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("mod.rs"),
        "use nakara::prelude::*;\n\npub fn routes() -> Vec<Box<dyn RouteModule>> {\n    vec![\n        // nakara:routes:end\n    ]\n}\n",
    )
    .unwrap();
    make_module("blog_posts", &root).unwrap();
    let module = fs::read_to_string(root.join("blog_posts/mod.rs")).unwrap();
    assert!(module.contains("pub struct BlogPostsRoutes"));
    assert!(module.contains("router.group(\"/blog_posts\""));
    assert!(!module.contains("mod controller;"));
    let files: Vec<_> = fs::read_dir(root.join("blog_posts"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(files, ["mod.rs"]);
    let registry = fs::read_to_string(root.join("mod.rs")).unwrap();
    assert!(registry.contains("pub mod blog_posts;"));
    assert!(registry.contains("Box::new(blog_posts::BlogPostsRoutes),"));
    assert!(make_module("blog_posts", &root).is_err());
    assert!(make_module("../escape", &root).is_err());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn module_generator_requires_route_registry_marker() {
    let root = std::env::temp_dir().join(format!("nakara-cli-marker-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("mod.rs"), "pub fn routes() {}\n").unwrap();
    let error = make_module("posts", &root).unwrap_err().to_string();
    assert!(error.contains("nakara:routes:end"), "{error}");
    fs::remove_dir_all(root).unwrap();
}

fn driver(package: &str, name: &str, features: &[&str]) -> project::DriverChoice {
    project::DriverChoice {
        package: package.into(),
        name: name.into(),
        features: features.iter().map(|feature| feature.to_string()).collect(),
        dependencies: Default::default(),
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
        driver("session", "redis", &["session", "redis"]),
        driver("storage", "s3", &["storage", "storage-s3"]),
    ];
    assert_eq!(
        pickable_features(&available, &drivers),
        [
            "database",
            "database-http",
            "hash",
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

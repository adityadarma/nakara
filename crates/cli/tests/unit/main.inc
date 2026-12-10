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

// Compiled as a child module to retain access to crate-private details.
use std::path::PathBuf;

use super::*;

fn args(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

const REGISTRY: &str = "use nakara::prelude::*;\n\npub fn routes() -> Vec<Box<dyn RouteModule>> {\n    vec![\n        // nakara:routes:end\n    ]\n}\n";

fn application(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("nakara-http-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("modules")).unwrap();
    fs::write(root.join("modules/mod.rs"), REGISTRY).unwrap();
    root
}

#[test]
fn module_is_created_declared_and_registered() {
    let src = application("module");
    make_module(&src, &args(&["BlogPosts"])).unwrap();
    let module = fs::read_to_string(src.join("modules/blog_posts/mod.rs")).unwrap();
    assert!(module.contains("pub struct BlogPostsRoutes;"), "{module}");
    assert!(module.contains("router.group(\"/blog_posts\""), "{module}");
    let files: Vec<_> = fs::read_dir(src.join("modules/blog_posts"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(files, ["mod.rs"]);
    let registry = fs::read_to_string(src.join("modules/mod.rs")).unwrap();
    assert!(registry.contains("pub mod blog_posts;"), "{registry}");
    assert!(
        registry.contains(
            "        Box::new(blog_posts::BlogPostsRoutes),\n        // nakara:routes:end"
        ),
        "{registry}"
    );
    fs::remove_dir_all(src).unwrap();
}

#[test]
fn module_rejects_bad_names_duplicates_and_a_missing_marker() {
    let src = application("module-errors");
    make_module(&src, &args(&["posts"])).unwrap();
    let message = |values: &[&str]| make_module(&src, &args(values)).unwrap_err().to_string();
    assert!(message(&["posts"]).contains("already exists"));
    assert!(message(&["../escape"]).contains("snake_case"));
    assert!(message(&["nakara"]).contains("snake_case"));
    assert!(message(&[]).contains("usage"));
    assert!(message(&["a", "b"]).contains("usage"));
    assert!(message(&["--force", "x"]).contains("unknown option"));

    fs::write(src.join("modules/mod.rs"), "pub fn routes() {}\n").unwrap();
    assert!(message(&["other"]).contains("nakara:routes:end"));
    assert!(!src.join("modules/other").exists());
    fs::remove_dir_all(src).unwrap();
}

#[test]
fn module_dry_run_writes_nothing() {
    let src = application("module-dry");
    make_module(&src, &args(&["posts", "--dry-run"])).unwrap();
    assert!(!src.join("modules/posts").exists());
    assert_eq!(
        fs::read_to_string(src.join("modules/mod.rs")).unwrap(),
        REGISTRY
    );
    fs::remove_dir_all(src).unwrap();
}

#[test]
fn controller_of_plain_functions_names_the_route_path() {
    let src = application("controller");
    make_module(&src, &args(&["blog"])).unwrap();
    make_controller(&src, &args(&["post", "--module", "blog", "--folder"])).unwrap();
    let source = fs::read_to_string(src.join("modules/blog/controllers/post.rs")).unwrap();
    assert!(source.contains("controllers::post::index"), "{source}");
    assert!(!source.contains("#[controller"), "{source}");
    fs::remove_dir_all(src).unwrap();
}

#[test]
fn macro_controller_is_a_struct_with_route_attributes() {
    let src = application("controller-macro");
    make_module(&src, &args(&["blog"])).unwrap();
    make_controller(
        &src,
        &args(&["post", "--module", "blog", "--folder", "--macro"]),
    )
    .unwrap();
    let source = fs::read_to_string(src.join("modules/blog/controllers/post.rs")).unwrap();
    assert!(source.contains("pub struct PostController;"), "{source}");
    assert!(source.contains("#[controller(\"/post\")]"), "{source}");
    assert!(source.contains("#[get(\"/\")]"), "{source}");
    assert!(
        source.contains("controllers::post::PostController.routes(router)"),
        "{source}"
    );
    assert!(
        fs::read_to_string(src.join("modules/blog/controllers/mod.rs"))
            .unwrap()
            .contains("pub mod post;")
    );
    fs::remove_dir_all(src).unwrap();
}

#[test]
fn controller_needs_an_existing_module_and_a_layout() {
    let src = application("controller-errors");
    let message = |values: &[&str]| {
        make_controller(&src, &args(values))
            .unwrap_err()
            .to_string()
    };
    assert!(message(&["post", "--module", "blog", "--single"]).contains("make:module blog"));
    make_module(&src, &args(&["blog"])).unwrap();
    assert!(message(&["post", "--module", "blog"]).contains("--single"));
    assert!(message(&["a", "b"]).contains("usage"));
    fs::remove_dir_all(src).unwrap();
}

#[test]
fn middleware_goes_to_src_middleware_and_is_declared_in_the_library() {
    let src = application("middleware");
    fs::write(src.join("lib.rs"), "pub mod modules;\n").unwrap();
    make_middleware(&src, &args(&["RequireJson"])).unwrap();
    let source = fs::read_to_string(src.join("middleware/require_json.rs")).unwrap();
    assert!(
        source.contains("pub fn middleware() -> HttpMiddleware"),
        "{source}"
    );
    assert!(
        source.contains("middleware::require_json::middleware()"),
        "{source}"
    );
    // The facade prelude has no `Next` or `Response`; the stub imports them.
    assert!(
        source.contains("use nakara::http::{Next, Response, contract::HttpRequest};"),
        "{source}"
    );
    assert!(
        fs::read_to_string(src.join("middleware/mod.rs"))
            .unwrap()
            .contains("pub mod require_json;")
    );
    assert!(
        fs::read_to_string(src.join("lib.rs"))
            .unwrap()
            .contains("pub mod middleware;")
    );
    let message = make_middleware(&src, &args(&["require_json"]))
        .unwrap_err()
        .to_string();
    assert!(message.contains("already exists"), "{message}");
    fs::remove_dir_all(src).unwrap();
}

#[test]
fn middleware_can_live_inside_a_module() {
    let src = application("middleware-module");
    make_module(&src, &args(&["blog"])).unwrap();
    make_middleware(&src, &args(&["--module", "blog", "--single"])).unwrap();
    assert!(src.join("modules/blog/middleware.rs").is_file());
    let message = make_middleware(&src, &args(&["audit", "--module", "blog", "--folder"]))
        .unwrap_err()
        .to_string();
    assert!(message.contains("keep using `--single`"), "{message}");
    assert!(!src.join("modules/blog/middleware").exists());

    make_module(&src, &args(&["shop"])).unwrap();
    make_middleware(&src, &args(&["audit", "--module", "shop", "--folder"])).unwrap();
    assert!(src.join("modules/shop/middleware/audit.rs").is_file());
    let message = make_middleware(&src, &args(&["--module", "shop", "--single"]))
        .unwrap_err()
        .to_string();
    assert!(message.contains("keep using `--folder`"), "{message}");
    let message = make_middleware(&src, &args(&["a", "b"]))
        .unwrap_err()
        .to_string();
    assert!(message.contains("usage"), "{message}");
    fs::remove_dir_all(src).unwrap();
}

#[test]
fn commands_run_without_the_module_lifecycle() {
    let names: Vec<_> = commands().iter().map(|command| command.name()).collect();
    assert_eq!(names, ["make:module", "make:controller", "make:middleware"]);
    assert!(commands().iter().all(|command| command.mode().is_none()));
}

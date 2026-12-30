// Compiled as a child module to retain access to crate-private details.
use std::path::PathBuf;

use super::*;

fn args(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

const REGISTRY: &str = "use nakara::prelude::*;\n\npub fn routes() -> Vec<Box<dyn Routes>> {\n    vec![\n        // nakara:routes:end\n    ]\n}\n";

const CONTROLLERS: &str = include_str!("../../stubs/controllers/mod.rs");

/// An application that has `src/controllers/mod.rs`, as `nakara new` writes it.
fn application_with_controllers(tag: &str) -> PathBuf {
    let src = application(tag);
    fs::create_dir_all(src.join("controllers")).unwrap();
    fs::write(src.join("controllers/mod.rs"), CONTROLLERS).unwrap();
    src
}

fn application(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("nakara-http-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("modules")).unwrap();
    fs::write(root.join("modules/mod.rs"), REGISTRY).unwrap();
    root
}

const KERNEL: &str = "pub fn http(app: Application) -> HttpKernel {\n    HttpKernel::new(app)\n        // nakara:routes:end\n        .providers(providers::all())\n}\n";

/// A fresh HTTP project: no `controllers/`, no `modules/`, a kernel with the
/// marker, and a library root.
fn fresh(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("nakara-http-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("kernel.rs"), KERNEL).unwrap();
    fs::write(
        root.join("lib.rs"),
        "pub mod kernel;\n// nakara:modules:end\n",
    )
    .unwrap();
    root
}

#[test]
fn the_first_controller_creates_controllers_and_routes_the_kernel() {
    let src = fresh("first-controller");
    make_controller(&src, &args(&["posts"])).unwrap();
    let registry = fs::read_to_string(src.join("controllers/mod.rs")).unwrap();
    assert!(registry.contains("pub mod posts;"), "{registry}");
    assert!(
        registry.contains("Box::new(posts::PostsController),"),
        "{registry}"
    );
    let kernel = fs::read_to_string(src.join("kernel.rs")).unwrap();
    assert!(
        kernel.contains(".routes(crate::controllers::routes())\n        // nakara:routes:end\n        .providers(providers::all())"),
        "{kernel}"
    );
    assert!(!kernel.contains("modules"), "{kernel}");
    assert!(!src.join("modules").exists());
    assert!(
        fs::read_to_string(src.join("lib.rs"))
            .unwrap()
            .contains("pub mod controllers;")
    );

    // The second one adds its entry and leaves the kernel alone.
    make_controller(&src, &args(&["users"])).unwrap();
    let after = fs::read_to_string(src.join("kernel.rs")).unwrap();
    assert_eq!(after, kernel);
    assert_eq!(after.matches(".routes(").count(), 1);
    fs::remove_dir_all(src).unwrap();
}

#[test]
fn the_first_module_creates_modules_and_routes_the_kernel() {
    let src = fresh("first-module");
    make_module(&src, &args(&["blog"])).unwrap();
    let registry = fs::read_to_string(src.join("modules/mod.rs")).unwrap();
    assert!(registry.contains("pub mod blog;"), "{registry}");
    assert!(registry.contains("pub fn routes()"), "{registry}");
    assert!(src.join("modules/blog/mod.rs").is_file());
    let kernel = fs::read_to_string(src.join("kernel.rs")).unwrap();
    assert!(
        kernel.contains(".routes(crate::modules::routes())"),
        "{kernel}"
    );
    assert!(!kernel.contains("controllers"), "{kernel}");
    assert!(!src.join("controllers").exists());
    assert!(
        fs::read_to_string(src.join("lib.rs"))
            .unwrap()
            .contains("pub mod modules;")
    );

    make_controller(&src, &args(&["--module", "blog", "--single"])).unwrap();
    assert!(
        fs::read_to_string(src.join("modules/mod.rs"))
            .unwrap()
            .contains("Box::new(blog::controller::BlogController),")
    );
    fs::remove_dir_all(src).unwrap();
}

#[test]
fn a_project_can_use_both_registries_and_the_kernel_lists_each_once() {
    let src = fresh("both");
    make_controller(&src, &args(&["health"])).unwrap();
    make_module(&src, &args(&["blog"])).unwrap();
    make_controller(&src, &args(&["--module", "blog", "--single"])).unwrap();
    make_controller(&src, &args(&["ping"])).unwrap();
    let kernel = fs::read_to_string(src.join("kernel.rs")).unwrap();
    assert_eq!(
        kernel.matches("controllers::routes()").count(),
        1,
        "{kernel}"
    );
    assert_eq!(kernel.matches("modules::routes()").count(), 1, "{kernel}");
    fs::remove_dir_all(src).unwrap();
}

#[test]
fn a_kernel_without_the_marker_is_left_alone_and_the_line_is_reported() {
    let src = fresh("no-marker");
    let kernel = "pub fn http(app: Application) -> HttpKernel {\n    HttpKernel::new(app)\n}\n";
    fs::write(src.join("kernel.rs"), kernel).unwrap();
    make_controller(&src, &args(&["posts"])).unwrap();
    assert_eq!(fs::read_to_string(src.join("kernel.rs")).unwrap(), kernel);
    assert!(src.join("controllers/posts.rs").is_file());
    fs::remove_dir_all(src).unwrap();
}

#[test]
fn a_controller_in_a_module_needs_the_module_registry() {
    let src = fresh("no-module");
    let message = make_controller(&src, &args(&["post", "--module", "blog", "--folder"]))
        .unwrap_err()
        .to_string();
    assert!(message.contains("make:module blog"), "{message}");
    assert!(!src.join("controllers").exists());
    assert!(!src.join("modules").exists());
    fs::remove_dir_all(src).unwrap();
}

#[test]
fn dry_run_creates_no_registry_and_leaves_the_kernel() {
    let src = fresh("dry");
    make_controller(&src, &args(&["posts", "--dry-run"])).unwrap();
    make_module(&src, &args(&["blog", "--dry-run"])).unwrap();
    assert!(!src.join("controllers").exists());
    assert!(!src.join("modules").exists());
    assert_eq!(fs::read_to_string(src.join("kernel.rs")).unwrap(), KERNEL);
    fs::remove_dir_all(src).unwrap();
}

#[test]
fn module_is_a_folder_declared_in_the_registry() {
    let src = application("module");
    make_module(&src, &args(&["BlogPosts"])).unwrap();
    let module = fs::read_to_string(src.join("modules/blog_posts/mod.rs")).unwrap();
    assert!(!module.contains("Routes"), "{module}");
    assert!(!module.contains("RouteModule"), "{module}");
    let files: Vec<_> = fs::read_dir(src.join("modules/blog_posts"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(files, ["mod.rs"]);
    let registry = fs::read_to_string(src.join("modules/mod.rs")).unwrap();
    assert!(registry.contains("pub mod blog_posts;"), "{registry}");
    assert!(
        !registry.contains("Box::new"),
        "a module has no controller yet: {registry}"
    );
    fs::remove_dir_all(src).unwrap();
}

#[test]
fn module_rejects_bad_names_duplicates_and_a_missing_registry() {
    let src = application("module-errors");
    make_module(&src, &args(&["posts"])).unwrap();
    let message = |values: &[&str]| make_module(&src, &args(values)).unwrap_err().to_string();
    assert!(message(&["posts"]).contains("already exists"));
    assert!(message(&["../escape"]).contains("snake_case"));
    assert!(message(&["nakara"]).contains("snake_case"));
    assert!(message(&[]).contains("usage"));
    assert!(message(&["a", "b"]).contains("usage"));
    assert!(message(&["--force", "x"]).contains("unknown option"));

    // A missing registry is not an error: the first module creates it.
    fs::remove_file(src.join("modules/mod.rs")).unwrap();
    make_module(&src, &args(&["other"])).unwrap();
    assert!(src.join("modules/other/mod.rs").is_file());
    assert!(
        fs::read_to_string(src.join("modules/mod.rs"))
            .unwrap()
            .contains("pub mod other;")
    );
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
fn controller_is_a_struct_with_route_attributes_and_is_registered() {
    let src = application("controller");
    make_module(&src, &args(&["blog"])).unwrap();
    make_controller(&src, &args(&["post", "--module", "blog", "--folder"])).unwrap();
    let source = fs::read_to_string(src.join("modules/blog/controllers/post.rs")).unwrap();
    assert!(source.contains("pub struct PostController;"), "{source}");
    assert!(source.contains("#[controller(\"/post\")]"), "{source}");
    assert!(source.contains("#[get(\"/\")]"), "{source}");
    assert!(!source.contains("RouteModule"), "{source}");
    // The registry reaches the controller from outside its module.
    assert!(
        fs::read_to_string(src.join("modules/blog/mod.rs"))
            .unwrap()
            .contains("pub mod controllers;")
    );
    assert!(
        fs::read_to_string(src.join("modules/blog/controllers/mod.rs"))
            .unwrap()
            .contains("pub mod post;")
    );
    let registry = fs::read_to_string(src.join("modules/mod.rs")).unwrap();
    assert!(
        registry.contains(
            "        Box::new(blog::controllers::post::PostController),\n        // nakara:routes:end"
        ),
        "{registry}"
    );
    // A second run registers nothing twice.
    let again = make_controller(
        &src,
        &args(&["post", "--module", "blog", "--folder", "--force"]),
    );
    again.unwrap();
    let registry = fs::read_to_string(src.join("modules/mod.rs")).unwrap();
    assert_eq!(registry.matches("PostController").count(), 1, "{registry}");
    fs::remove_dir_all(src).unwrap();
}

#[test]
fn single_controller_is_named_after_its_module() {
    let src = application("controller-single");
    make_module(&src, &args(&["blog"])).unwrap();
    make_controller(&src, &args(&["--module", "blog", "--single"])).unwrap();
    let source = fs::read_to_string(src.join("modules/blog/controller.rs")).unwrap();
    assert!(source.contains("pub struct BlogController;"), "{source}");
    assert!(
        fs::read_to_string(src.join("modules/blog/mod.rs"))
            .unwrap()
            .contains("pub mod controller;")
    );
    assert!(
        fs::read_to_string(src.join("modules/mod.rs"))
            .unwrap()
            .contains("Box::new(blog::controller::BlogController),")
    );
    fs::remove_dir_all(src).unwrap();
}

#[test]
fn controller_without_a_module_is_registered_in_the_controllers_registry() {
    let src = application_with_controllers("controller-registry");
    make_controller(&src, &args(&["PostsAdmin"])).unwrap();
    let source = fs::read_to_string(src.join("controllers/posts_admin.rs")).unwrap();
    assert!(source.contains("`controllers::routes()`"), "{source}");
    let registry = fs::read_to_string(src.join("controllers/mod.rs")).unwrap();
    assert!(registry.contains("pub mod posts_admin;"), "{registry}");
    assert!(
        registry.contains(
            "        Box::new(posts_admin::PostsAdminController),\n        // nakara:routes:end"
        ),
        "{registry}"
    );
    assert_eq!(
        fs::read_to_string(src.join("modules/mod.rs")).unwrap(),
        REGISTRY,
        "the module registry is untouched"
    );

    // A second run registers nothing twice.
    make_controller(&src, &args(&["PostsAdmin", "--force"])).unwrap();
    let registry = fs::read_to_string(src.join("controllers/mod.rs")).unwrap();
    assert_eq!(registry.matches("PostsAdminController").count(), 1);
    assert_eq!(registry.matches("pub mod posts_admin;").count(), 1);
    fs::remove_dir_all(src).unwrap();
}

#[test]
fn a_controller_in_a_module_still_goes_to_the_module_registry() {
    let src = application_with_controllers("controller-module-registry");
    make_module(&src, &args(&["blog"])).unwrap();
    make_controller(&src, &args(&["post", "--module", "blog", "--folder"])).unwrap();
    assert!(
        fs::read_to_string(src.join("modules/mod.rs"))
            .unwrap()
            .contains("Box::new(blog::controllers::post::PostController),")
    );
    assert_eq!(
        fs::read_to_string(src.join("controllers/mod.rs")).unwrap(),
        CONTROLLERS
    );
    fs::remove_dir_all(src).unwrap();
}

#[test]
fn a_controllers_registry_without_the_marker_falls_back_to_modules() {
    // `src/controllers/mod.rs` of a project made before the registry existed
    // only lists `pub mod` lines.
    let src = application("controller-legacy");
    fs::create_dir_all(src.join("controllers")).unwrap();
    fs::write(src.join("controllers/mod.rs"), "pub mod admin;\n").unwrap();
    make_controller(&src, &args(&["health"])).unwrap();
    assert!(
        fs::read_to_string(src.join("modules/mod.rs"))
            .unwrap()
            .contains("Box::new(crate::controllers::health::HealthController),")
    );
    let source = fs::read_to_string(src.join("controllers/health.rs")).unwrap();
    assert!(source.contains("`modules::routes()`"), "{source}");
    fs::remove_dir_all(src).unwrap();
}

#[test]
fn controller_without_a_module_goes_to_src_controllers() {
    let src = application("controller-plain");
    make_controller(&src, &args(&["health"])).unwrap();
    assert!(src.join("controllers/health.rs").is_file());
    assert!(
        fs::read_to_string(src.join("controllers/mod.rs"))
            .unwrap()
            .contains("Box::new(health::HealthController),")
    );
    assert_eq!(
        fs::read_to_string(src.join("modules/mod.rs")).unwrap(),
        REGISTRY,
        "the module registry is untouched"
    );
    fs::remove_dir_all(src).unwrap();
}

#[test]
fn controller_dry_run_writes_and_registers_nothing() {
    let src = application("controller-dry");
    make_module(&src, &args(&["blog"])).unwrap();
    let before = fs::read_to_string(src.join("modules/mod.rs")).unwrap();
    make_controller(
        &src,
        &args(&["post", "--module", "blog", "--folder", "--dry-run"]),
    )
    .unwrap();
    assert!(!src.join("modules/blog/controllers").exists());
    assert_eq!(
        fs::read_to_string(src.join("modules/mod.rs")).unwrap(),
        before
    );
    fs::remove_dir_all(src).unwrap();
}

#[test]
fn controller_no_longer_takes_the_macro_option() {
    let src = application("controller-macro-option");
    make_module(&src, &args(&["blog"])).unwrap();
    let message = make_controller(
        &src,
        &args(&["post", "--module", "blog", "--folder", "--macro"]),
    )
    .unwrap_err()
    .to_string();
    assert!(message.contains("unknown option `--macro`"), "{message}");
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

    fs::write(src.join("modules/mod.rs"), "pub mod blog;\n").unwrap();
    let missing = message(&["post", "--module", "blog", "--folder"]);
    assert!(missing.contains("nakara:routes:end"), "{missing}");
    assert!(!src.join("modules/blog/controllers").exists());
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
fn middleware_always_goes_to_src_middleware() {
    let src = application("middleware-module");
    make_module(&src, &args(&["blog"])).unwrap();
    for options in [
        &["audit", "--module", "blog", "--folder"][..],
        &["audit", "--module", "blog", "--single"][..],
        &["audit", "--single"][..],
    ] {
        let message = make_middleware(&src, &args(options))
            .unwrap_err()
            .to_string();
        assert!(message.contains("src/middleware/<name>.rs"), "{message}");
    }
    assert!(!src.join("modules/blog/middleware.rs").exists());
    assert!(!src.join("modules/blog/middleware").exists());
    assert!(!src.join("middleware").exists());

    make_middleware(&src, &args(&["audit"])).unwrap();
    assert!(src.join("middleware/audit.rs").is_file());
    let message = make_middleware(&src, &args(&[])).unwrap_err().to_string();
    assert!(message.contains("usage"), "{message}");
    let message = make_middleware(&src, &args(&["a", "b"]))
        .unwrap_err()
        .to_string();
    assert!(message.contains("usage"), "{message}");
    fs::remove_dir_all(src).unwrap();
}

#[test]
fn a_single_middleware_file_blocks_the_folder() {
    let src = application("middleware-file");
    fs::write(src.join("middleware.rs"), "").unwrap();
    let message = make_middleware(&src, &args(&["audit"]))
        .unwrap_err()
        .to_string();
    assert!(message.contains("src/middleware/mod.rs"), "{message}");
    assert!(!src.join("middleware").exists());
    fs::remove_dir_all(src).unwrap();
}

#[test]
fn commands_run_without_the_module_lifecycle() {
    let names: Vec<_> = commands().iter().map(|command| command.name()).collect();
    assert_eq!(names, ["make:module", "make:controller", "make:middleware"]);
    assert!(commands().iter().all(|command| command.mode().is_none()));
}

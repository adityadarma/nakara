// Compiled as a child module to retain access to crate-private details.
use std::{fs, path::PathBuf};

use super::*;

fn args(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

fn application(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("nakara-validation-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/lib.rs"), "pub mod models;\n").unwrap();
    root
}

fn run(root: &Path, values: &[&str]) -> CommandResult {
    MakeValidation.generate(&root.join("src"), &args(values))
}

fn read(root: &Path, file: &str) -> String {
    fs::read_to_string(root.join(file)).unwrap()
}

#[test]
fn the_command_runs_without_the_module_lifecycle() {
    let commands = commands();
    let names: Vec<_> = commands.iter().map(|command| command.name()).collect();
    assert_eq!(names, ["make:validation"]);
    assert!(commands.iter().all(|command| command.mode().is_none()));
}

#[test]
fn the_provider_carries_the_command() {
    use nakara_core::Provider;
    let provider = crate::ValidationProvider::new();
    assert_eq!(provider.name(), "validation");
    assert_eq!(provider.commands().len(), 1);
}

#[test]
fn a_validation_is_written_and_declared() {
    let root = application("write");
    run(&root, &["StorePost"]).unwrap();
    let file = read(&root, "src/validations/store_post.rs");
    assert!(file.contains("pub struct StorePost {"), "{file}");
    assert!(file.contains("#[derive(Deserialize, Validate)]"), "{file}");
    assert_eq!(
        read(&root, "src/validations/mod.rs"),
        "pub mod store_post;\n"
    );
    assert_eq!(
        read(&root, "src/lib.rs"),
        "pub mod models;\npub mod validations;\n"
    );

    run(&root, &["register_form"]).unwrap();
    let registry = read(&root, "src/validations/mod.rs");
    assert!(registry.contains("pub mod register_form;"), "{registry}");
    assert!(registry.contains("pub mod store_post;"), "{registry}");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn an_existing_file_needs_force_and_is_declared_once() {
    let root = application("force");
    run(&root, &["StorePost"]).unwrap();
    fs::write(root.join("src/validations/store_post.rs"), "custom").unwrap();
    let error = run(&root, &["StorePost"]).unwrap_err();
    assert!(error.to_string().contains("--force"), "{error}");
    assert_eq!(read(&root, "src/validations/store_post.rs"), "custom");

    run(&root, &["StorePost", "--force"]).unwrap();
    assert!(read(&root, "src/validations/store_post.rs").contains("pub struct StorePost"));
    let registry = read(&root, "src/validations/mod.rs");
    assert_eq!(registry.matches("pub mod store_post;").count(), 1);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_dry_run_writes_nothing() {
    let root = application("dry");
    run(&root, &["StorePost", "--dry-run"]).unwrap();
    assert!(!root.join("src/validations").exists());
    assert_eq!(read(&root, "src/lib.rs"), "pub mod models;\n");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn bad_arguments_are_refused_before_anything_is_written() {
    let root = application("args");
    assert!(
        run(&root, &["A", "B"])
            .unwrap_err()
            .to_string()
            .contains("usage")
    );
    assert!(run(&root, &[]).is_err(), "a name is required");
    assert!(run(&root, &["Bad Name"]).is_err());
    fs::write(root.join("src/validations.rs"), "").unwrap();
    let error = run(&root, &["StorePost"]).unwrap_err();
    assert!(
        error.to_string().contains("src/validations/mod.rs"),
        "{error}"
    );
    assert!(!root.join("src/validations").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_single_validation_in_a_module_takes_the_module_name() {
    let root = application("single");
    let module = root.join("src/modules/blog");
    fs::create_dir_all(&module).unwrap();
    fs::write(module.join("mod.rs"), "mod model;\n").unwrap();
    run(&root, &["--module", "blog", "--single"]).unwrap();
    assert!(read(&root, "src/modules/blog/validation.rs").contains("pub struct Blog"));
    assert!(read(&root, "src/modules/blog/mod.rs").contains("mod validation;"));
    assert!(!root.join("src/validations").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_module_needs_a_layout() {
    let root = application("layout");
    let module = root.join("src/modules/blog");
    fs::create_dir_all(&module).unwrap();
    fs::write(module.join("mod.rs"), "mod model;\n").unwrap();
    let error = run(&root, &["StorePost", "--module", "blog"]).unwrap_err();
    assert!(error.to_string().contains("--single"), "{error}");
    assert!(!module.join("validation.rs").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn single_validations_of_a_module_share_one_file() {
    let root = application("append");
    let module = root.join("src/modules/blog");
    fs::create_dir_all(&module).unwrap();
    fs::write(module.join("mod.rs"), "mod model;\n").unwrap();
    run(&root, &["--module", "blog", "--single"]).unwrap();
    run(&root, &["StorePost", "--module", "blog", "--single"]).unwrap();
    run(&root, &["UpdatePost", "--module", "blog", "--single"]).unwrap();
    let file = read(&root, "src/modules/blog/validation.rs");
    let order: Vec<_> = ["Blog {", "StorePost {", "UpdatePost {"]
        .iter()
        .map(|name| file.find(name).unwrap_or(usize::MAX))
        .collect();
    assert!(order[0] < order[1] && order[1] < order[2], "{file}");
    assert_eq!(file.matches("use nakara::validation::Validate;").count(), 1);
    assert_eq!(file.matches("use serde::Deserialize;").count(), 1);
    assert_eq!(
        read(&root, "src/modules/blog/mod.rs")
            .matches("mod validation;")
            .count(),
        1
    );

    let error = run(&root, &["StorePost", "--module", "blog", "--single"]).unwrap_err();
    assert!(
        error.to_string().contains("already defines `StorePost`"),
        "{error}"
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_validation_in_a_module_stays_in_the_module() {
    let root = application("module");
    let module = root.join("src/modules/blog");
    fs::create_dir_all(&module).unwrap();
    fs::write(module.join("mod.rs"), "mod model;\n").unwrap();
    run(&root, &["StorePost", "--module", "blog", "--folder"]).unwrap();
    assert!(read(&root, "src/modules/blog/validations/store_post.rs").contains("StorePost"));
    assert!(read(&root, "src/modules/blog/mod.rs").contains("mod validations;"));
    assert!(!root.join("src/validations").exists());
    fs::remove_dir_all(root).unwrap();
}

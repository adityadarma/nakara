// Compiled as a child module to retain access to crate-private details.
use std::{fs, path::PathBuf};

use super::*;

const REGISTRY: &str = include_str!("../../stubs/listeners/mod.rs");

fn args(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

/// An application with the `listeners` registry `nakara add events` writes.
fn application(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("nakara-events-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("src/listeners")).unwrap();
    fs::write(root.join("src/listeners/mod.rs"), REGISTRY).unwrap();
    fs::write(root.join("src/lib.rs"), "pub mod listeners;\n").unwrap();
    root
}

fn run(generate: &Generate, root: &Path, values: &[&str]) -> CommandResult {
    generate.generate(&root.join("src"), &args(values))
}

fn read(root: &Path, file: &str) -> String {
    fs::read_to_string(root.join(file)).unwrap()
}

#[test]
fn commands_run_without_the_module_lifecycle() {
    let commands = commands();
    let names: Vec<_> = commands.iter().map(|command| command.name()).collect();
    assert_eq!(names, ["make:event", "make:listener"]);
    assert!(commands.iter().all(|command| command.mode().is_none()));
}

#[test]
fn an_event_is_written_and_declared() {
    let root = application("event");
    run(&MAKE_EVENT, &root, &["UserRegistered"]).unwrap();
    let event = read(&root, "src/events/user_registered.rs");
    assert!(event.contains("pub struct UserRegistered;"), "{event}");
    assert_eq!(
        read(&root, "src/events/mod.rs"),
        "pub mod user_registered;\n"
    );
    assert!(read(&root, "src/lib.rs").contains("pub mod events;"));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_listener_is_written_declared_and_registered() {
    let root = application("listener");
    run(
        &MAKE_LISTENER,
        &root,
        &["SendWelcomeEmail", "UserRegistered"],
    )
    .unwrap();
    let listener = read(&root, "src/listeners/send_welcome_email.rs");
    assert!(
        listener.contains("pub async fn handle(event: Arc<UserRegistered>)"),
        "{listener}"
    );
    assert!(
        listener.contains("\nuse crate::events::user_registered::UserRegistered;\n"),
        "{listener}"
    );
    let registry = read(&root, "src/listeners/mod.rs");
    assert!(
        registry.contains("pub mod send_welcome_email;"),
        "{registry}"
    );
    assert!(
        registry.contains("    emitter.on(send_welcome_email::handle);\n    // nakara:items:end"),
        "{registry}"
    );

    run(&MAKE_LISTENER, &root, &["AuditTrail", "OrderPlaced"]).unwrap();
    let registry = read(&root, "src/listeners/mod.rs");
    let first = registry
        .find("emitter.on(send_welcome_email::handle);")
        .unwrap();
    let second = registry.find("emitter.on(audit_trail::handle);").unwrap();
    let marker = registry.find("// nakara:items:end").unwrap();
    assert!(first < second && second < marker, "{registry}");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn forcing_a_listener_again_registers_it_once() {
    let root = application("force");
    run(&MAKE_LISTENER, &root, &["Audit", "OrderPlaced"]).unwrap();
    run(&MAKE_LISTENER, &root, &["Audit", "OrderPlaced", "--force"]).unwrap();
    let registry = read(&root, "src/listeners/mod.rs");
    assert_eq!(registry.matches("emitter.on(audit::handle);").count(), 1);
    assert_eq!(registry.matches("pub mod audit;").count(), 1);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_listener_without_an_event_type_takes_the_unit_type() {
    let root = application("unit");
    run(&MAKE_LISTENER, &root, &["Audit"]).unwrap();
    let listener = read(&root, "src/listeners/audit.rs");
    assert!(listener.contains("Arc<()>"), "{listener}");
    assert!(!listener.contains("use crate"), "{listener}");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_listener_needs_the_registry_and_its_marker() {
    let root = application("registry");
    let registry = root.join("src/listeners/mod.rs");

    fs::write(&registry, "pub fn register() {}\n").unwrap();
    let error = run(&MAKE_LISTENER, &root, &["Audit"]).unwrap_err();
    assert!(error.to_string().contains("nakara:items:end"), "{error}");
    assert!(!root.join("src/listeners/audit.rs").exists());

    fs::remove_file(&registry).unwrap();
    let error = run(&MAKE_LISTENER, &root, &["Audit"]).unwrap_err();
    assert!(error.to_string().contains("nakara add events"), "{error}");
    assert!(!root.join("src/listeners/audit.rs").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_listener_in_a_module_gets_its_own_file_and_is_registered() {
    let root = application("module");
    let module = root.join("src/modules/blog");
    fs::create_dir_all(&module).unwrap();
    fs::write(module.join("mod.rs"), "mod model;\n").unwrap();
    run(
        &MAKE_LISTENER,
        &root,
        &["Notify", "PostPublished", "--module", "blog"],
    )
    .unwrap();
    assert!(module.join("listeners/notify.rs").is_file());
    let declared = fs::read_to_string(module.join("mod.rs")).unwrap();
    assert!(declared.contains("pub mod listeners;"), "{declared}");
    let listeners = fs::read_to_string(module.join("listeners/mod.rs")).unwrap();
    assert!(listeners.contains("pub mod notify;"), "{listeners}");
    let registry = read(&root, "src/listeners/mod.rs");
    assert!(
        registry.contains("emitter.on(crate::modules::blog::listeners::notify::handle);"),
        "{registry}"
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_listener_in_a_module_refuses_single() {
    let root = application("module-single");
    let module = root.join("src/modules/blog");
    fs::create_dir_all(&module).unwrap();
    fs::write(module.join("mod.rs"), "").unwrap();
    let error = run(
        &MAKE_LISTENER,
        &root,
        &["Notify", "--module", "blog", "--single"],
    )
    .unwrap_err();
    assert!(error.to_string().contains("--single"), "{error}");
    assert!(!module.join("listeners").exists());
    assert_eq!(read(&root, "src/listeners/mod.rs"), REGISTRY);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn an_event_in_a_module_still_takes_a_layout() {
    let root = application("event-module");
    let module = root.join("src/modules/blog");
    fs::create_dir_all(&module).unwrap();
    fs::write(module.join("mod.rs"), "").unwrap();
    run(
        &MAKE_EVENT,
        &root,
        &["PostPublished", "--module", "blog", "--single"],
    )
    .unwrap();
    assert!(module.join("event.rs").is_file());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn only_the_listener_takes_an_event_type() {
    let root = application("args");
    assert!(run(&MAKE_EVENT, &root, &["Order", "Extra"]).is_err());
    assert!(run(&MAKE_LISTENER, &root, &["A", "B", "C"]).is_err());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn dry_run_writes_and_registers_nothing() {
    let root = application("dry");
    run(&MAKE_EVENT, &root, &["OrderPlaced", "--dry-run"]).unwrap();
    run(
        &MAKE_LISTENER,
        &root,
        &["Audit", "OrderPlaced", "--dry-run"],
    )
    .unwrap();
    assert!(!root.join("src/events").exists());
    assert!(!root.join("src/listeners/audit.rs").exists());
    assert_eq!(read(&root, "src/listeners/mod.rs"), REGISTRY);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_single_file_module_of_the_same_name_is_refused() {
    let root = application("single-file");
    fs::write(root.join("src/events.rs"), "pub fn log() {}\n").unwrap();
    let error = run(&MAKE_EVENT, &root, &["OrderPlaced"]).unwrap_err();
    assert!(error.to_string().contains("src/events/mod.rs"), "{error}");
    assert!(!root.join("src/events").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_listener_imports_an_event_given_as_a_path() {
    let root = application("path");
    run(&MAKE_LISTENER, &root, &["Audit", "crate::billing::Paid"]).unwrap();
    let listener = read(&root, "src/listeners/audit.rs");
    assert!(listener.contains("use crate::billing::Paid;"), "{listener}");
    assert!(listener.contains("Arc<Paid>"), "{listener}");
    assert!(run(&MAKE_LISTENER, &root, &["Other", "crate::bad path::X"]).is_err());
    assert!(!root.join("src/listeners/other.rs").exists());
    fs::remove_dir_all(root).unwrap();
}

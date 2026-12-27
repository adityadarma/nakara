// Compiled as a child module to retain access to crate-private details.
use super::*;

fn args(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

fn application(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("nakara-core-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("src/modules/blog")).unwrap();
    fs::write(
        root.join("src/modules/blog/mod.rs"),
        "mod model;\n\nuse nakara::prelude::*;\n",
    )
    .unwrap();
    root
}

fn run(generate: &Generate, root: &Path, values: &[&str]) -> CommandResult {
    generate.generate(&root.join("src"), &args(values))
}

#[test]
fn parses_options_and_positional_arguments() {
    let request =
        Request::parse(&args(&["Post", "--module", "blog", "--folder", "--force"])).unwrap();
    assert_eq!(request.args, ["Post"]);
    assert_eq!(request.module.as_deref(), Some("blog"));
    assert_eq!(request.layout, Some(Layout::Folder));
    assert!(request.force && !request.dry_run);

    let request = Request::parse(&args(&["--module=blog", "--single", "--dry-run"])).unwrap();
    assert_eq!(request.module.as_deref(), Some("blog"));
    assert_eq!(request.layout, Some(Layout::Single));
    assert!(request.dry_run);

    for bad in [
        &["--single", "--folder"][..],
        &["--module"],
        &["--module", "--single"],
        &["--module", "a", "--module", "b"],
        &["--unknown"],
    ] {
        assert!(Request::parse(&args(bad)).is_err(), "{bad:?}");
    }
}

#[test]
fn single_writes_one_file_named_after_the_module_by_default() {
    let root = application("single");
    run(&MAKE_SERVICE, &root, &["--module", "blog", "--single"]).unwrap();
    let module = root.join("src/modules/blog");
    let source = fs::read_to_string(module.join("service.rs")).unwrap();
    assert!(source.contains("pub struct BlogService;"), "{source}");
    assert_eq!(
        fs::read_to_string(module.join("mod.rs")).unwrap(),
        "mod model;\nmod service;\n\nuse nakara::prelude::*;\n"
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn folder_writes_named_files_and_lists_them_once() {
    let root = application("folder");
    let module = root.join("src/modules/blog");
    for name in ["PostPublisher", "archive"] {
        run(
            &MAKE_SERVICE,
            &root,
            &[name, "--module", "blog", "--folder"],
        )
        .unwrap();
    }
    assert_eq!(
        fs::read_to_string(module.join("mod.rs")).unwrap(),
        "mod model;\nmod services;\n\nuse nakara::prelude::*;\n"
    );
    assert_eq!(
        fs::read_to_string(module.join("services/mod.rs")).unwrap(),
        "pub mod archive;\npub mod post_publisher;\n"
    );
    assert!(
        fs::read_to_string(module.join("services/post_publisher.rs"))
            .unwrap()
            .contains("pub struct PostPublisherService;")
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn module_requires_a_layout_a_known_module_and_a_name_for_folders() {
    let root = application("errors");
    let message = |values: &[&str]| run(&MAKE_SERVICE, &root, values).unwrap_err().to_string();
    assert!(message(&["--module", "blog"]).contains("--single"));
    assert!(message(&["--module", "missing", "--single"]).contains("not found"));
    assert!(message(&["--module", "blog", "--folder"]).contains("needs a service name"));
    assert!(message(&["--single"]).contains("only with `--module`"));
    assert!(message(&["a", "b"]).contains("usage"));
    assert!(message(&["match", "--module", "blog", "--folder"]).contains("keyword"));
    assert!(message(&["x", "--module", "../escape", "--folder"]).contains("snake_case"));
    assert!(!root.join("src/modules/blog/services").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn existing_files_are_kept_unless_forced_and_dry_run_writes_nothing() {
    let root = application("force");
    let file = root.join("src/modules/blog/service.rs");
    let single = ["--module", "blog", "--single"];

    run(
        &MAKE_SERVICE,
        &root,
        &[&single[..], &["--dry-run"]].concat(),
    )
    .unwrap();
    assert!(!file.exists());
    assert!(
        !fs::read_to_string(root.join("src/modules/blog/mod.rs"))
            .unwrap()
            .contains("mod service;")
    );

    run(&MAKE_SERVICE, &root, &single).unwrap();
    let edited = fs::read_to_string(&file).unwrap() + "\n// edited\n";
    fs::write(&file, &edited).unwrap();
    let error = run(&MAKE_SERVICE, &root, &single).unwrap_err().to_string();
    assert!(error.contains("already defines `BlogService`"), "{error}");
    assert!(error.contains("--force"), "{error}");
    assert_eq!(fs::read_to_string(&file).unwrap(), edited);

    run(&MAKE_SERVICE, &root, &[&single[..], &["--force"]].concat()).unwrap();
    assert!(
        fs::read_to_string(&file)
            .unwrap()
            .contains("pub struct BlogService;")
    );
    assert_eq!(
        fs::read_to_string(root.join("src/modules/blog/mod.rs"))
            .unwrap()
            .matches("mod service;")
            .count(),
        1
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_second_single_item_goes_below_the_first() {
    let root = application("append");
    let file = root.join("src/modules/blog/service.rs");
    run(&MAKE_SERVICE, &root, &["--module", "blog", "--single"]).unwrap();
    run(
        &MAKE_SERVICE,
        &root,
        &["Mailer", "--module", "blog", "--single"],
    )
    .unwrap();
    let source = fs::read_to_string(&file).unwrap();
    let first = source.find("pub struct BlogService;").unwrap();
    let second = source.find("pub struct MailerService;").unwrap();
    assert!(first < second, "{source}");
    assert!(source.ends_with("}\n"), "{source}");
    assert_eq!(
        source.matches("pub fn new() -> Self").count(),
        2,
        "{source}"
    );
    assert_eq!(
        fs::read_to_string(root.join("src/modules/blog/mod.rs"))
            .unwrap()
            .matches("mod service;")
            .count(),
        1
    );

    let error = run(
        &MAKE_SERVICE,
        &root,
        &["Mailer", "--module", "blog", "--single"],
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("already defines `MailerService`"), "{error}");
    assert_eq!(fs::read_to_string(&file).unwrap(), source);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn appending_merges_use_lines_and_dry_run_writes_nothing() {
    let root = application("append-use");
    let file = root.join("src/modules/blog/thing.rs");
    let target = Target {
        file: file.clone(),
        name: "thing".to_owned(),
        type_name: "Thing".to_owned(),
        path: "thing".to_owned(),
        declarations: Vec::new(),
        registry_header: "",
        append: true,
    };
    let first = "use std::sync::Arc;\n\npub struct One(Arc<u8>);\n";
    let second = "use std::collections::HashMap;\nuse std::sync::Arc;\n\n/// Two.\npub struct Two(Arc<u8>, HashMap<u8, u8>);\n";
    write(&target, first, false, false).unwrap();

    write(&target, second, false, true).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), first);

    write(&target, second, false, false).unwrap();
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "use std::sync::Arc;\nuse std::collections::HashMap;\n\npub struct One(Arc<u8>);\n\n/// Two.\npub struct Two(Arc<u8>, HashMap<u8, u8>);\n"
    );

    let without_append = Target {
        append: false,
        ..target
    };
    let error = write(&without_append, second, false, false)
        .unwrap_err()
        .to_string();
    assert!(error.contains("--force"), "{error}");
    assert!(!error.contains("already defines"), "{error}");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn top_level_items_ignore_methods_and_comments() {
    let text = "/// `struct Fake`\npub struct A;\nenum B {}\npub async fn run() {}\nfn helper() {}\nimpl A {\n    pub fn new() -> Self { A }\n}\nconst MAX: u8 = 1;\n";
    assert_eq!(top_level_items(text), ["A", "B", "run", "helper", "MAX"]);
}

#[test]
fn without_a_module_files_go_to_a_directory_per_kind() {
    let root = application("plain");
    fs::write(root.join("src/lib.rs"), "pub mod config;\n").unwrap();
    run(&MAKE_SERVICE, &root, &["PostPublisher"]).unwrap();
    run(&MAKE_SERVICE, &root, &["archive"]).unwrap();
    assert!(root.join("src/services/post_publisher.rs").is_file());
    assert_eq!(
        fs::read_to_string(root.join("src/services/mod.rs")).unwrap(),
        "pub mod archive;\npub mod post_publisher;\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("src/lib.rs")).unwrap(),
        "pub mod config;\npub mod services;\n"
    );
    assert!(
        run(&MAKE_SERVICE, &root, &[])
            .unwrap_err()
            .to_string()
            .contains("name is required")
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn declare_keeps_leading_docs_on_top_and_skips_duplicates() {
    assert_eq!(
        declare("mod a;\n\nuse x;\n", "mod b;").unwrap(),
        "mod a;\nmod b;\n\nuse x;\n"
    );
    assert_eq!(
        declare("mod a;\nmod c;\n\nuse x;\n", "mod b;").unwrap(),
        "mod a;\nmod b;\nmod c;\n\nuse x;\n"
    );
    assert_eq!(
        declare("mod b;\nmod c;\n\nuse x;\n", "mod a;").unwrap(),
        "mod a;\nmod b;\nmod c;\n\nuse x;\n"
    );
    assert_eq!(declare("use x;\n", "mod b;").unwrap(), "mod b;\n\nuse x;\n");
    assert_eq!(
        declare("//! Docs.\n\nuse x;\n", "mod b;").unwrap(),
        "//! Docs.\n\nmod b;\n\nuse x;\n"
    );
    assert_eq!(
        declare("//! Models.\n\n", "pub mod b;").unwrap(),
        "//! Models.\n\npub mod b;\n"
    );
    assert_eq!(declare("", "pub mod b;").unwrap(), "pub mod b;\n");
    assert!(declare("pub mod b;\n", "mod b;").is_none());
}

#[test]
fn names_convert_between_cases() {
    assert_eq!(snake("SendWelcomeEmail"), "send_welcome_email");
    assert_eq!(snake("send_welcome_email"), "send_welcome_email");
    assert_eq!(pascal("send_welcome_email"), "SendWelcomeEmail");
}

#[test]
fn commands_run_without_the_module_lifecycle() {
    let names: Vec<_> = commands().iter().map(|command| command.name()).collect();
    assert_eq!(names, ["make:service", "make:provider"]);
    assert!(commands().iter().all(|command| command.mode().is_none()));
}

const PROVIDERS: &str = "use nakara::core::Provider;\n// nakara:imports:end\n\npub fn all() -> Vec<Box<dyn Provider>> {\n    vec![\n        Box::new(RedisProvider),\n        // nakara:providers:end\n    ]\n}\n";

fn providers_application(tag: &str) -> PathBuf {
    let root = application(tag);
    fs::create_dir_all(root.join("src/providers")).unwrap();
    fs::write(root.join("src/providers/mod.rs"), PROVIDERS).unwrap();
    fs::write(root.join("src/lib.rs"), "pub mod providers;\n").unwrap();
    root
}

fn make_provider(root: &Path, values: &[&str]) -> CommandResult {
    MakeProvider.generate(&root.join("src"), &args(values))
}

#[test]
fn provider_is_written_declared_and_registered() {
    let root = providers_application("provider");
    make_provider(&root, &["AuditTrail"]).unwrap();
    let source = fs::read_to_string(root.join("src/providers/audit_trail.rs")).unwrap();
    assert!(
        source.contains("pub struct AuditTrailProvider;"),
        "{source}"
    );
    assert!(
        source.contains("impl Provider for AuditTrailProvider"),
        "{source}"
    );
    assert!(source.contains("\"audit_trail\""), "{source}");
    let index = fs::read_to_string(root.join("src/providers/mod.rs")).unwrap();
    assert!(index.contains("pub mod audit_trail;"), "{index}");
    let entry = index
        .find("Box::new(audit_trail::AuditTrailProvider),")
        .unwrap();
    assert!(
        index.find("Box::new(RedisProvider),").unwrap() < entry,
        "{index}"
    );
    assert!(
        entry < index.find("// nakara:providers:end").unwrap(),
        "{index}"
    );

    let message = make_provider(&root, &["audit_trail"])
        .unwrap_err()
        .to_string();
    assert!(message.contains("already exists"), "{message}");
    let again = fs::read_to_string(root.join("src/providers/mod.rs")).unwrap();
    assert_eq!(again.matches("AuditTrailProvider").count(), 1, "{again}");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn provider_takes_a_name_and_no_module_options() {
    let root = providers_application("provider-options");
    for options in [
        &["audit", "--module", "blog", "--folder"][..],
        &["audit", "--single"][..],
        &[][..],
        &["a", "b"][..],
    ] {
        assert!(make_provider(&root, options).is_err(), "{options:?}");
    }
    assert!(!root.join("src/providers/audit.rs").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn provider_needs_the_folder_layout_and_the_marker() {
    let root = providers_application("provider-layout");
    fs::write(root.join("src/providers.rs"), "").unwrap();
    let message = make_provider(&root, &["audit"]).unwrap_err().to_string();
    assert!(message.contains("src/providers/mod.rs"), "{message}");
    fs::remove_file(root.join("src/providers.rs")).unwrap();

    fs::write(root.join("src/providers/mod.rs"), "pub fn all() {}\n").unwrap();
    let message = make_provider(&root, &["audit"]).unwrap_err().to_string();
    assert!(message.contains("nakara:providers:end"), "{message}");
    assert!(!root.join("src/providers/audit.rs").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn provider_dry_run_writes_and_registers_nothing() {
    let root = providers_application("provider-dry");
    make_provider(&root, &["audit", "--dry-run"]).unwrap();
    assert!(!root.join("src/providers/audit.rs").exists());
    assert_eq!(
        fs::read_to_string(root.join("src/providers/mod.rs")).unwrap(),
        PROVIDERS
    );
    fs::remove_dir_all(root).unwrap();
}

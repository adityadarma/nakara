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
        "mod repository;\n\nuse nakara::prelude::*;\n",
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
        "mod repository;\nmod service;\n\nuse nakara::prelude::*;\n"
    );

    run(
        &MAKE_REPOSITORY,
        &root,
        &["PostArchive", "--module", "blog", "--single"],
    )
    .unwrap();
    let source = fs::read_to_string(module.join("repository.rs")).unwrap();
    assert!(source.contains("pub struct PostArchiveRepository;"));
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
        "mod repository;\nmod services;\n\nuse nakara::prelude::*;\n"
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

    run(
        &MAKE_REPOSITORY,
        &root,
        &["post", "--module", "blog", "--folder"],
    )
    .unwrap();
    assert!(module.join("repositories/post.rs").is_file());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn controller_stub_names_the_route_path() {
    let root = application("controller");
    run(
        &MAKE_CONTROLLER,
        &root,
        &["post", "--module", "blog", "--folder"],
    )
    .unwrap();
    let source = fs::read_to_string(root.join("src/modules/blog/controllers/post.rs")).unwrap();
    assert!(source.contains("controllers::post::index"), "{source}");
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
    fs::write(&file, "// edited\n").unwrap();
    let error = run(&MAKE_SERVICE, &root, &single).unwrap_err().to_string();
    assert!(error.contains("--force"), "{error}");
    assert_eq!(fs::read_to_string(&file).unwrap(), "// edited\n");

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
    assert_eq!(
        names,
        ["make:controller", "make:service", "make:repository"]
    );
    assert!(commands().iter().all(|command| command.mode().is_none()));
}

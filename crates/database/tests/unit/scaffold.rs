// Compiled as a child module to retain access to crate-private details.
use super::*;

#[test]
fn creates_and_registers_migrations_and_seeders() {
    let root = std::env::temp_dir().join(format!("nakara-db-scaffold-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let migration = make_migration("create_posts", &root.join("migrations")).unwrap();
    assert!(
        migration
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with('m')
    );
    let seeder = make_seeder("demo_posts", &root.join("seeders")).unwrap();
    assert!(seeder.exists());
    let module = migration
        .file_stem()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    // One line per entry inside the macro list; no separate `mod` lines.
    assert_eq!(
        fs::read_to_string(root.join("migrations/mod.rs")).unwrap(),
        format!(
            "//! Migrations of this application, in the order they run.\n\nnakara::database::migrations![\n    {module}::CreatePosts,\n    // nakara:items:end\n];\n"
        )
    );
    make_seeder("demo_users", &root.join("seeders")).unwrap();
    assert_eq!(
        fs::read_to_string(root.join("seeders/mod.rs")).unwrap(),
        "//! Seeders of this application, in the order `db:seed` runs them.\n\nnakara::database::database_seeders![\n    demo_posts::DemoPosts,\n    demo_users::DemoUsers,\n    // nakara:items:end\n];\n"
    );
    assert!(make_seeder("match", &root.join("seeders")).is_err());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn creates_session_and_cache_table_migrations() {
    let root = std::env::temp_dir().join(format!("nakara-db-stores-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let session = make_session_table(None, &root).unwrap();
    let source = fs::read_to_string(&session).unwrap();
    assert!(source.contains("pub struct CreateSessionsTable;"));
    assert!(source.contains("schema.create(\"sessions\""));
    assert!(source.contains("\"idx_sessions_expires_at\""));
    let cache = make_cache_table(Some("app_cache"), &root).unwrap();
    let source = fs::read_to_string(&cache).unwrap();
    assert!(source.contains("pub struct CreateAppCacheTable;"));
    assert!(source.contains("schema.drop_table(\"app_cache\")"));
    let index = fs::read_to_string(root.join("mod.rs")).unwrap();
    assert!(index.contains("::CreateSessionsTable,"));
    assert!(index.contains("::CreateAppCacheTable,"));
    let queue = make_queue_table(None, &root).unwrap();
    let source = fs::read_to_string(&queue).unwrap();
    assert!(source.contains("pub struct CreateJobsTable;"));
    assert!(source.contains("schema.create(\"jobs\""));
    assert!(
        fs::read_to_string(root.join("mod.rs"))
            .unwrap()
            .contains("::CreateJobsTable,")
    );
    assert!(make_session_table(Some("Bad-Name"), &root).is_err());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn creates_access_token_table_migration() {
    let root = std::env::temp_dir().join(format!("nakara-db-tokens-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let default = make_access_token_table(None, UserKey::Numeric, &root).unwrap();
    let source = fs::read_to_string(&default).unwrap();
    assert!(source.contains("pub struct CreateAuthAccessTokensTable;"));
    assert!(source.contains("schema.create(\"auth_access_tokens\""));
    assert!(source.contains("\"abilities\""));
    assert!(source.contains("table.foreign_id(\"user_id\");"));
    let custom = make_access_token_table(Some("api_tokens"), UserKey::Numeric, &root).unwrap();
    let source = fs::read_to_string(&custom).unwrap();
    assert!(source.contains("pub struct CreateApiTokensTable;"));
    assert!(source.contains("\"idx_api_tokens_user_id\""));
    let index = fs::read_to_string(root.join("mod.rs")).unwrap();
    assert!(index.contains("::CreateAuthAccessTokensTable,"));
    assert!(index.contains("::CreateApiTokensTable,"));
    assert!(make_access_token_table(Some("Bad-Name"), UserKey::Numeric, &root).is_err());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn access_token_user_id_follows_the_user_key() {
    let root = std::env::temp_dir().join(format!("nakara-db-token-key-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let uuid = make_access_token_table(Some("uuid_tokens"), UserKey::Uuid, &root).unwrap();
    let source = fs::read_to_string(&uuid).unwrap();
    assert!(source.contains("table.uuid(\"user_id\");"), "{source}");
    assert!(!source.contains("foreign_id"));
    let ulid = make_access_token_table(Some("ulid_tokens"), UserKey::Ulid, &root).unwrap();
    let source = fs::read_to_string(&ulid).unwrap();
    assert!(source.contains("table.ulid(\"user_id\");"), "{source}");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn migration_table_comes_from_the_name() {
    let root = std::env::temp_dir().join(format!("nakara-db-table-name-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    for (name, table) in [
        ("create_posts", "posts"),
        ("create_blog_posts_table", "blog_posts"),
        ("add_slug_to_posts", "add_slug_to_posts"),
        ("create_match", "create_match"),
    ] {
        let file = make_migration(name, &root).unwrap();
        let source = fs::read_to_string(&file).unwrap();
        assert!(
            source.contains(&format!("schema.create(\"{table}\"")),
            "{name}: {source}"
        );
        assert!(source.contains(&format!("schema.drop_table(\"{table}\")")));
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn rejects_registries_in_the_old_format() {
    let root = std::env::temp_dir().join(format!("nakara-db-old-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    fs::write(
            root.join("mod.rs"),
            "mod a;\n// nakara:modules:end\npub fn all() {\n    vec![\n        // nakara:items:end\n    ]\n}\n",
        )
        .unwrap();
    let error = make_migration("create_posts", &root).unwrap_err();
    assert!(error.to_string().contains("old registry format"));
    assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
    fs::remove_dir_all(root).unwrap();
}

fn model_application(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("nakara-db-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("src/modules/blog")).unwrap();
    fs::write(root.join("Cargo.toml"), "[package]\nname = \"app\"\n").unwrap();
    fs::write(root.join("src/modules/blog/mod.rs"), "mod service;\n").unwrap();
    root
}

fn args(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

#[test]
fn creates_models_and_lists_them_once() {
    let root = model_application("model");
    make_model(&root, &args(&["blog_post"])).unwrap();
    let source = fs::read_to_string(root.join("src/models/blog_post.rs")).unwrap();
    assert!(source.contains("#[model(table = \"blog_posts\")]"));
    assert!(source.contains("pub struct BlogPost {"));
    assert!(source.contains("BlogPost::find()"));
    make_model(&root, &args(&["author", "people"])).unwrap();
    assert_eq!(
        fs::read_to_string(root.join("src/models/mod.rs")).unwrap(),
        "//! Models of this application.\n\npub mod author;\npub mod blog_post;\n"
    );
    // An existing model is never overwritten and is not listed twice.
    assert!(make_model(&root, &args(&["author"])).is_err());
    make_model(&root, &args(&["author", "--force"])).unwrap();
    assert_eq!(
        fs::read_to_string(root.join("src/models/mod.rs"))
            .unwrap()
            .matches("pub mod author;")
            .count(),
        1
    );
    assert!(make_model(&root, &args(&["match"])).is_err());
    assert!(make_model(&root, &args(&[])).is_err());
    // The crate root gets `pub mod models;` once it exists.
    fs::write(root.join("src/lib.rs"), "pub mod config;\n").unwrap();
    make_model(&root, &args(&["tag"])).unwrap();
    make_model(&root, &args(&["label"])).unwrap();
    assert_eq!(
        fs::read_to_string(root.join("src/lib.rs")).unwrap(),
        "pub mod config;\npub mod models;\n"
    );
    assert!(make_model(&root, &args(&["post", "--single"])).is_err());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn creates_models_inside_a_module() {
    let root = model_application("module-model");
    let module = root.join("src/modules/blog");
    make_model(&root, &args(&["blog_post", "--module", "blog"])).unwrap();
    make_model(
        &root,
        &args(&["post_comment", "comments", "--module", "blog"]),
    )
    .unwrap();
    let source = fs::read_to_string(module.join("models/post_comment.rs")).unwrap();
    assert!(source.contains("pub struct PostComment {"));
    assert!(source.contains("#[model(table = \"comments\")]"));
    let source = fs::read_to_string(module.join("models/blog_post.rs")).unwrap();
    assert!(source.contains("#[model(table = \"blog_posts\")]"));
    assert_eq!(
        fs::read_to_string(module.join("mod.rs")).unwrap(),
        "mod models;\nmod service;\n"
    );
    assert_eq!(
        fs::read_to_string(module.join("models/mod.rs")).unwrap(),
        "pub mod blog_post;\npub mod post_comment;\n"
    );
    assert!(!module.join("model.rs").exists());
    assert!(make_model(&root, &args(&["--module", "blog"])).is_err());
    assert!(make_model(&root, &args(&["x", "--module", "blog", "--single"])).is_err());
    assert!(make_model(&root, &args(&["x", "--module", "blog", "--folder"])).is_err());
    assert!(make_model(&root, &args(&["x", "--module", "missing"])).is_err());
    fs::remove_dir_all(root).unwrap();
}

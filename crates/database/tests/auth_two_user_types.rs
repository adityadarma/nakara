//! One application with two user types in two tables: each type has its own
//! `DatabaseAuthProvider`, `AuthManager` and guards.

#![cfg(all(feature = "authentication", feature = "session"))]

extern crate nakara_database as nakara;

use nakara_authentication::{
    AuthConfig, AuthManager, Authenticatable, DatabaseProviderConfig,
    SessionDriverConfig as AuthSessionDriverConfig, TokenDriverConfig,
};
use nakara_core::{Application, ExecutionMode, Lifecycle, Provider};
use nakara_database::{
    ConnectionConfig, Database, DatabaseAuthProvider, DatabaseConfig, DatabaseDriver,
    DatabaseProvider, Model,
};
use nakara_hash::Hash;
use nakara_session::{SessionConfig, SessionDriverConfig, SessionProvider};

#[derive(Clone, Debug, PartialEq, Model, Authenticatable)]
#[model(table = "it_two_users", inputs = "prefixed")]
struct User {
    id: i64,
    email: String,
    password: String,
}

#[derive(Clone, Debug, PartialEq, Model, Authenticatable)]
#[model(table = "it_two_admins", inputs = "prefixed")]
struct Admin {
    id: i64,
    email: String,
    password: String,
}

fn auth_config() -> AuthConfig {
    AuthConfig::new("web")
        .driver("session", AuthSessionDriverConfig::new())
        .driver("token", TokenDriverConfig::new())
        .provider("users", DatabaseProviderConfig::new().table("it_two_users"))
        .provider(
            "admins",
            DatabaseProviderConfig::new().table("it_two_admins"),
        )
        .guard("web", "session", "users")
        .guard("api", "token", "users")
        .guard("admin", "session", "admins")
}

fn providers() -> Vec<Box<dyn Provider>> {
    vec![
        Box::new(SessionProvider::new()),
        Box::new(DatabaseProvider::new()),
        Box::new(DatabaseAuthProvider::<User>::for_provider("users")),
        Box::new(DatabaseAuthProvider::<Admin>::for_provider("admins")),
    ]
}

async fn start() -> Lifecycle {
    let app = Application::builder()
        .config(|| {
            Ok::<_, String>(
                DatabaseConfig::new("main").connection(
                    "main",
                    ConnectionConfig::new(DatabaseDriver::Sqlite)
                        .url("sqlite::memory:")
                        .max_connections(1),
                ),
            )
        })
        .config(|| {
            Ok::<_, String>(
                SessionConfig::new("memory")
                    .driver("memory", SessionDriverConfig::Memory)
                    .secure(false),
            )
        })
        .config(|| Ok::<_, String>(auth_config()))
        .build()
        .await
        .unwrap();
    Lifecycle::start(
        ExecutionMode::Http,
        app.configs().clone(),
        nakara_core::Container::new(),
        providers(),
    )
    .await
    .unwrap()
}

async fn seed(database: &Database, hash: &Hash) {
    for table in ["it_two_users", "it_two_admins"] {
        database
            .execute_trusted(&format!(
                "CREATE TABLE {table} (id INTEGER PRIMARY KEY AUTOINCREMENT, \
                 email TEXT NOT NULL, password TEXT NOT NULL)"
            ))
            .await
            .unwrap();
    }
    let password = hash.make("secret").await.unwrap();
    for (table, email) in [
        ("it_two_users", "ada@example.com"),
        ("it_two_admins", "root@example.com"),
    ] {
        database
            .execute_trusted(&format!(
                "INSERT INTO {table} (email, password) VALUES ('{email}', '{password}')"
            ))
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn two_user_types_keep_their_own_manager_guards_and_users() {
    let lifecycle = start().await;
    let container = lifecycle.container();
    let users = container.get::<AuthManager<User>>().unwrap();
    let admins = container.get::<AuthManager<Admin>>().unwrap();

    let names = |manager: &dyn Fn() -> Vec<String>| {
        let mut names = manager();
        names.sort();
        names
    };
    assert_eq!(
        names(&|| users.guard_names().map(str::to_owned).collect()),
        ["api", "web"]
    );
    assert_eq!(users.default_guard(), "web");
    assert_eq!(
        names(&|| admins.guard_names().map(str::to_owned).collect()),
        ["admin"]
    );
    assert_eq!(
        admins.default_guard(),
        "admin",
        "the configured default `web` belongs to the other provider"
    );
    assert!(users.provider("admins").is_none());
    assert!(admins.provider("users").is_none());

    let database = container.get::<Database>().unwrap();
    let hash = container.get::<Hash>().unwrap();
    database
        .scope(async {
            seed(&database, &hash).await;

            let user = users
                .provider("users")
                .unwrap()
                .verify_credentials("ada@example.com", "secret")
                .await
                .unwrap();
            assert_eq!(user.map(|user| user.email), Some("ada@example.com".into()));

            let admin = admins
                .provider("admins")
                .unwrap()
                .verify_credentials("root@example.com", "secret")
                .await
                .unwrap();
            assert_eq!(
                admin.map(|admin| admin.email),
                Some("root@example.com".into())
            );

            // Each type finds users only in its own table.
            assert!(
                users
                    .provider("users")
                    .unwrap()
                    .verify_credentials("root@example.com", "secret")
                    .await
                    .unwrap()
                    .is_none()
            );
            assert!(
                admins
                    .provider("admins")
                    .unwrap()
                    .verify_credentials("ada@example.com", "secret")
                    .await
                    .unwrap()
                    .is_none()
            );
        })
        .await;
    lifecycle.shutdown();
}

fn command_name<U>(provider: &DatabaseAuthProvider<U>) -> &'static str
where
    U: Authenticatable + Model + Clone + Send + Sync + 'static,
    U::Id: nakara_database::SqlAuthId,
{
    let commands = provider.commands();
    assert_eq!(commands.len(), 1);
    commands[0].name()
}

#[test]
fn each_provider_has_its_own_name_and_prune_command() {
    let users = DatabaseAuthProvider::<User>::for_provider("users");
    let admins = DatabaseAuthProvider::<Admin>::for_provider("admins");
    assert_eq!(users.name(), "auth:users");
    assert_eq!(admins.name(), "auth:admins");
    assert_eq!(command_name(&users), "auth:prune-tokens:users");
    assert_eq!(command_name(&admins), "auth:prune-tokens:admins");

    let single = DatabaseAuthProvider::<User>::new();
    assert_eq!(single.name(), "auth");
    assert_eq!(single.commands()[0].name(), "auth:prune-tokens");
}

#[tokio::test]
async fn a_second_provider_without_a_name_clashes_with_the_first() {
    let app = Application::builder()
        .config(|| {
            Ok::<_, String>(DatabaseConfig::new("main").connection(
                "main",
                ConnectionConfig::new(DatabaseDriver::Sqlite).url("sqlite::memory:"),
            ))
        })
        .config(|| {
            Ok::<_, String>(
                SessionConfig::new("memory")
                    .driver("memory", SessionDriverConfig::Memory)
                    .secure(false),
            )
        })
        .config(|| Ok::<_, String>(auth_config()))
        .build()
        .await
        .unwrap();
    let error = Lifecycle::start(
        ExecutionMode::Http,
        app.configs().clone(),
        nakara_core::Container::new(),
        vec![
            Box::new(SessionProvider::new()) as Box<dyn Provider>,
            Box::new(DatabaseProvider::new()),
            Box::new(DatabaseAuthProvider::<User>::new().user_provider("users")),
            Box::new(DatabaseAuthProvider::<Admin>::new().user_provider("admins")),
        ],
    )
    .await
    .err()
    .expect("two providers named `auth` must be refused");
    assert!(error.to_string().contains("registered twice"), "{error}");
}

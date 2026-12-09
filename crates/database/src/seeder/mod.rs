use std::{future::Future, pin::Pin};

use nakara_core::Application;

use crate::{Database, DatabaseResult};

/// Future alias for application-specific SQLx seeders.
pub type DatabaseSeedFuture<'a> = Pin<Box<dyn Future<Output = DatabaseResult<()>> + Send + 'a>>;

pub trait DatabaseSeeder: Send + Sync {
    fn name(&self) -> &'static str;
    fn run<'a>(&'a self, db: &'a Database, app: &'a Application) -> DatabaseSeedFuture<'a>;
}

/// Declares SQLx seeders in their execution order.
#[macro_export]
macro_rules! database_seeders {
    ($($module:ident :: $seeder:ident),* $(,)?) => {
        $(mod $module;)*

        pub fn all() -> ::std::vec::Vec<::std::boxed::Box<dyn $crate::seeder::DatabaseSeeder>> {
            ::std::vec![$(::std::boxed::Box::new($module::$seeder)),*]
        }
    };
}

pub async fn seed_database(
    db: &Database,
    app: &Application,
    seeders: &[Box<dyn DatabaseSeeder>],
) -> DatabaseResult<()> {
    for seeder in seeders {
        seeder.run(db, app).await.map_err(|error| {
            crate::DatabaseError::Configuration(format!("seeder {} failed: {error}", seeder.name()))
        })?;
    }
    Ok(())
}

/// Runs one registered seeder by its exact name.
pub async fn seed_database_named(
    db: &Database,
    app: &Application,
    seeders: &[Box<dyn DatabaseSeeder>],
    target: &str,
) -> DatabaseResult<()> {
    let seeder = seeders
        .iter()
        .find(|seeder| seeder.name() == target)
        .ok_or_else(|| {
            crate::DatabaseError::Configuration(format!("seeder `{target}` is not registered"))
        })?;
    seeder.run(db, app).await.map_err(|error| {
        crate::DatabaseError::Configuration(format!("seeder {} failed: {error}", seeder.name()))
    })
}

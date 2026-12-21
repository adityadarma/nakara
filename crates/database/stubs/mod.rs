//! Application-owned database source, registered in `providers/mod.rs` with
//! `DatabaseProvider::source`. `make:migration` and `make:seeder` add entries
//! to the registries in `migrations/` and `seeders/`.

mod migrations;
mod seeders;

use nakara::database::{DatabaseSource, migration::Migration, seeder::DatabaseSeeder};

pub struct ApplicationDatabase;

impl DatabaseSource for ApplicationDatabase {
    fn migrations(&self) -> Vec<Box<dyn Migration>> {
        migrations::all()
    }

    fn database_seeders(&self) -> Vec<Box<dyn DatabaseSeeder>> {
        seeders::all()
    }
}

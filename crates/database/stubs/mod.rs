//! Application-owned database source, registered in `providers.rs` with
//! `DatabaseModule::source`. `make:migration` and `make:seeder` add entries
//! to the registries in `migrations/` and `seeders/`.

mod migrations;
mod seeders;

use nakara::database::{migration::Migration, seeder::DatabaseSeeder, DatabaseSource};

pub struct ApplicationDatabase;

impl DatabaseSource for ApplicationDatabase {
    fn migrations(&self) -> Vec<Box<dyn Migration>> {
        migrations::all()
    }

    fn database_seeders(&self) -> Vec<Box<dyn DatabaseSeeder>> {
        seeders::all()
    }
}

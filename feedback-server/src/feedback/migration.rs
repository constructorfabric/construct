//! The migrations of the `feedback` gear. Each lives in its own file named
//! `mYYYYMMDD_NNNNNN_<what>`, and that name is what the database records, so a later migration
//! sorts after it.

use sea_orm_migration::prelude::*;

mod m20261216_000001_create_feedback;
mod m20261216_000002_add_screenshot;
mod m20261221_000003_add_context;

pub struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![
            Box::new(m20261216_000001_create_feedback::Migration),
            Box::new(m20261216_000002_add_screenshot::Migration),
            Box::new(m20261221_000003_add_context::Migration),
        ]
    }
}

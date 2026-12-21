//! Adds the `email`, `app_version`, `system` and `page` columns: how to reach the person, if they
//! agreed to it, and where the feedback was sent from.

use sea_orm_migration::prelude::*;
use sea_orm_migration::sea_orm::ConnectionTrait;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                "ALTER TABLE feedback \
                 ADD COLUMN IF NOT EXISTS email TEXT, \
                 ADD COLUMN IF NOT EXISTS app_version TEXT, \
                 ADD COLUMN IF NOT EXISTS system TEXT, \
                 ADD COLUMN IF NOT EXISTS page TEXT;",
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                "ALTER TABLE feedback \
                 DROP COLUMN IF EXISTS email, \
                 DROP COLUMN IF EXISTS app_version, \
                 DROP COLUMN IF EXISTS system, \
                 DROP COLUMN IF EXISTS page;",
            )
            .await?;
        Ok(())
    }
}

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
                r"
CREATE TABLE feedback (
    id UUID PRIMARY KEY,
    text TEXT NOT NULL,
    liked BOOLEAN,
    name TEXT,
    source VARCHAR(16) NOT NULL CHECK (source IN ('computer', 'phone')),
    created_at TIMESTAMPTZ NOT NULL
);
",
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared("DROP TABLE IF EXISTS feedback;")
            .await?;
        Ok(())
    }
}

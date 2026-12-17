//! The `feedback` gear: keeps the feedback the apps send.

mod api;
mod entity;
mod migration;
mod odata;
mod repository;

use std::sync::{Arc, OnceLock};

use anyhow::Result;
use async_trait::async_trait;
use axum::Router;
use toolkit::api::OpenApiRegistry;
use toolkit::context::GearCtx;

use repository::FeedbackRepository;

#[toolkit::gear(name = "feedback", capabilities = [db, rest])]
#[derive(Default)]
pub struct Feedback {
    repository: OnceLock<Arc<FeedbackRepository>>,
}

#[async_trait]
impl toolkit::Gear for Feedback {
    async fn init(&self, ctx: &GearCtx) -> Result<()> {
        let repository = Arc::new(FeedbackRepository::new(ctx.db_required()?));
        self.repository
            .set(repository)
            .map_err(|_| anyhow::anyhow!("the feedback gear is already initialized"))?;
        tracing::info!("the feedback gear is ready");
        Ok(())
    }
}

impl toolkit::contracts::DatabaseCapability for Feedback {
    fn migrations(&self) -> Vec<Box<dyn sea_orm_migration::MigrationTrait>> {
        use sea_orm_migration::MigratorTrait;
        migration::Migrator::migrations()
    }
}

impl toolkit::contracts::RestApiCapability for Feedback {
    fn register_rest(
        &self,
        _ctx: &GearCtx,
        router: Router,
        openapi: &dyn OpenApiRegistry,
    ) -> Result<Router> {
        let repository = self
            .repository
            .get()
            .ok_or_else(|| anyhow::anyhow!("the feedback gear is not initialized"))?
            .clone();
        Ok(api::register_routes(router, openapi, repository))
    }
}

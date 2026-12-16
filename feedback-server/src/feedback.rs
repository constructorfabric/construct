//! The `feedback` gear: where the feedback the apps send will be kept. It has no routes and no
//! tables yet; it only claims its database, so that the service starts against Postgres.

use anyhow::Result;
use async_trait::async_trait;
use toolkit::context::GearCtx;

#[toolkit::gear(name = "feedback", capabilities = [db])]
#[derive(Default)]
pub struct Feedback;

#[async_trait]
impl toolkit::Gear for Feedback {
    async fn init(&self, _ctx: &GearCtx) -> Result<()> {
        tracing::info!("the feedback gear is ready");
        Ok(())
    }
}

impl toolkit::contracts::DatabaseCapability for Feedback {
    fn migrations(&self) -> Vec<Box<dyn sea_orm_migration::MigrationTrait>> {
        Vec::new()
    }
}

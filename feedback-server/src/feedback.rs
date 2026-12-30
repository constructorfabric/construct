//! The `feedback` gear: keeps the feedback the apps send.

mod api;
mod entity;
mod migration;
mod odata;
mod repository;
mod retention;

use std::sync::{Arc, OnceLock};

use anyhow::Result;
use async_trait::async_trait;
use axum::Router;
use tokio::time::MissedTickBehavior;
use tokio_util::sync::CancellationToken;
use toolkit::api::OpenApiRegistry;
use toolkit::context::GearCtx;
use toolkit::lifecycle::ReadySignal;

use repository::FeedbackRepository;
use retention::FeedbackConfig;

#[toolkit::gear(
    name = "feedback",
    capabilities = [db, rest, stateful],
    lifecycle(entry = "serve", stop_timeout = "30s", await_ready)
)]
#[derive(Default)]
pub struct Feedback {
    repository: OnceLock<Arc<FeedbackRepository>>,
    config: OnceLock<FeedbackConfig>,
}

impl Feedback {
    /// Removes what is past its retention period, at the start and then at each interval, until the
    /// service stops.
    pub(crate) async fn serve(
        self: Arc<Self>,
        cancel: CancellationToken,
        ready: ReadySignal,
    ) -> Result<()> {
        let (Some(repository), Some(config)) = (self.repository.get(), self.config.get()) else {
            anyhow::bail!("the feedback gear is not initialized");
        };
        let mut interval = tokio::time::interval(config.cleanup_interval());
        interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
        ready.notify();
        loop {
            tokio::select! {
                () = cancel.cancelled() => return Ok(()),
                _ = interval.tick() => {}
            }
            tokio::select! {
                () = cancel.cancelled() => return Ok(()),
                () = retention::clean_up(repository, config) => {}
            }
        }
    }
}

#[async_trait]
impl toolkit::Gear for Feedback {
    async fn init(&self, ctx: &GearCtx) -> Result<()> {
        let config: FeedbackConfig = ctx.config_or_default()?;
        config.validate()?;
        let repository = Arc::new(FeedbackRepository::new(ctx.db_required()?.into()));
        self.repository
            .set(repository)
            .map_err(|_| anyhow::anyhow!("the feedback gear is already initialized"))?;
        self.config
            .set(config)
            .map_err(|_| anyhow::anyhow!("the feedback gear is already initialized"))?;
        tracing::info!(?config, "the feedback gear is ready");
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

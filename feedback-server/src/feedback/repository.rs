//! Where the feedback is kept.

use sea_orm::ActiveValue::Set;
use sea_orm::EntityTrait;
use time::OffsetDateTime;
use toolkit_db::secure::SecureInsertExt;
use toolkit_db::{DBProvider, DbError};
use toolkit_security::AccessScope;
use uuid::Uuid;

use super::entity::{self, Entity};

/// Who sent a feedback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Computer,
    Phone,
}

impl Source {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Computer => "computer",
            Self::Phone => "phone",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "computer" => Some(Self::Computer),
            "phone" => Some(Self::Phone),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct NewFeedback {
    pub text: String,
    pub liked: Option<bool>,
    pub name: Option<String>,
    pub source: Source,
}

pub struct FeedbackRepository {
    db: DBProvider<DbError>,
}

impl FeedbackRepository {
    pub const fn new(db: DBProvider<DbError>) -> Self {
        Self { db }
    }

    pub async fn insert(&self, feedback: NewFeedback) -> anyhow::Result<Uuid> {
        let id = Uuid::new_v4();
        let row = entity::ActiveModel {
            id: Set(id),
            text: Set(feedback.text),
            liked: Set(feedback.liked),
            name: Set(feedback.name),
            source: Set(feedback.source.as_str().to_owned()),
            created_at: Set(OffsetDateTime::now_utc()),
        };
        let conn = self.db.conn()?;
        // Anyone may send feedback, so no scope applies to the table.
        Entity::insert(row)
            .secure()
            .scope_unchecked(&AccessScope::allow_all())?
            .exec(&conn)
            .await?;
        Ok(id)
    }
}

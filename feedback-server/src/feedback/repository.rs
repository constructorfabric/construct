//! Where the feedback is kept.

use sea_orm::ActiveValue::Set;
use sea_orm::sea_query::Expr;
use sea_orm::{ColumnTrait, Condition, EntityTrait};
use time::OffsetDateTime;
use toolkit_db::odata::{LimitCfg, paginate_odata};
use toolkit_db::secure::{SecureDeleteExt, SecureEntityExt, SecureInsertExt, SecureUpdateExt};
use toolkit_db::{DBProvider, DbError};
use toolkit_odata::{ODataQuery, Page, SortDir};
use toolkit_security::AccessScope;
use uuid::Uuid;

use super::entity::{self, Column, Entity, summary};
use super::odata::{FeedbackFilterField, FeedbackODataMapper};

/// The page sizes of a list: 25 unless asked, 200 at most.
const PAGE_SIZES: LimitCfg = LimitCfg {
    default: 25,
    max: 200,
};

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
    /// The PNG of the screenshot, already checked.
    pub screenshot: Option<Vec<u8>>,
    pub email: Option<String>,
    pub app_version: Option<String>,
    pub system: Option<String>,
    pub page: Option<String>,
}

/// A feedback as a list gives it: everything but the screenshot.
pub type ListedFeedback = summary::Model;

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
            screenshot: Set(feedback.screenshot),
            email: Set(feedback.email),
            app_version: Set(feedback.app_version),
            system: Set(feedback.system),
            page: Set(feedback.page),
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

    /// The screenshot kept with a feedback; `None` when there is no such feedback or it has none.
    pub async fn screenshot(&self, id: Uuid) -> anyhow::Result<Option<Vec<u8>>> {
        let conn = self.db.conn()?;
        // Only the admin route reads it, and feedback belongs to no tenant.
        let row = Entity::find_by_id(id)
            .secure()
            .scope_with(&AccessScope::allow_all())
            .one(&conn)
            .await?;
        Ok(row.and_then(|row| row.screenshot))
    }

    /// Removes the screenshots of the feedback sent before `before`; gives how many there were.
    pub async fn remove_screenshots_before(&self, before: OffsetDateTime) -> anyhow::Result<u64> {
        let conn = self.db.conn()?;
        // The period is the same for all the feedback, which belongs to no tenant.
        let result = Entity::update_many()
            .secure()
            .scope_with(&AccessScope::allow_all())
            .filter(
                Condition::all()
                    .add(Column::CreatedAt.lt(before))
                    .add(Column::Screenshot.is_not_null()),
            )
            .col_expr(Column::Screenshot, Expr::value(None::<Vec<u8>>))
            .exec(&conn)
            .await?;
        Ok(result.rows_affected)
    }

    /// Removes the name and the email of the feedback sent before `before`; gives how many had one.
    pub async fn remove_contacts_before(&self, before: OffsetDateTime) -> anyhow::Result<u64> {
        let conn = self.db.conn()?;
        // The period is the same for all the feedback, which belongs to no tenant.
        let result = Entity::update_many()
            .secure()
            .scope_with(&AccessScope::allow_all())
            .filter(
                Condition::all().add(Column::CreatedAt.lt(before)).add(
                    Condition::any()
                        .add(Column::Name.is_not_null())
                        .add(Column::Email.is_not_null()),
                ),
            )
            .col_expr(Column::Name, Expr::value(None::<String>))
            .col_expr(Column::Email, Expr::value(None::<String>))
            .exec(&conn)
            .await?;
        Ok(result.rows_affected)
    }

    /// Deletes the feedback sent before `before`; gives how many there were.
    pub async fn delete_before(&self, before: OffsetDateTime) -> anyhow::Result<u64> {
        let conn = self.db.conn()?;
        // The period is the same for all the feedback, which belongs to no tenant.
        let result = Entity::delete_many()
            .secure()
            .scope_with(&AccessScope::allow_all())
            .filter(Condition::all().add(Column::CreatedAt.lt(before)))
            .exec(&conn)
            .await?;
        Ok(result.rows_affected)
    }

    /// One page of the feedback, newest first unless the query orders it otherwise.
    pub async fn list(
        &self,
        query: &ODataQuery,
    ) -> Result<Page<ListedFeedback>, toolkit_odata::Error> {
        let conn = self
            .db
            .conn()
            .map_err(|e| toolkit_odata::Error::Db(e.to_string()))?;
        // Only the admin route reads the list, and feedback belongs to no tenant.
        let select = summary::Entity::find()
            .secure()
            .scope_with(&AccessScope::allow_all());
        let page = paginate_odata::<FeedbackFilterField, FeedbackODataMapper, _, _, _, _>(
            select,
            &conn,
            query,
            ("id", SortDir::Desc),
            PAGE_SIZES,
            |row| row,
        )
        .await?;
        Ok(page)
    }
}

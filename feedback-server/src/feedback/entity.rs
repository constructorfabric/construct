use sea_orm::entity::prelude::*;
use time::OffsetDateTime;
use toolkit_db_macros::Scopable;

// Feedback comes from anyone running the apps and belongs to no tenant.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Scopable)]
#[sea_orm(table_name = "feedback")]
#[secure(unrestricted)]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    pub text: String,
    /// `true` for a like, `false` for a dislike, `NULL` for neither.
    pub liked: Option<bool>,
    pub name: Option<String>,
    /// `computer` or `phone`.
    pub source: String,
    pub created_at: OffsetDateTime,
    /// The PNG of the screenshot sent with the feedback, if any.
    pub screenshot: Option<Vec<u8>>,
    /// Where the person may be reached about the feedback, if they agreed to it.
    pub email: Option<String>,
    /// The version of the app that sent it.
    pub app_version: Option<String>,
    /// The system the app ran on.
    pub system: Option<String>,
    /// The page of the app the person was on.
    pub page: Option<String>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}

/// The `feedback` table without its screenshot: what a list reads, so that a page does not load
/// up to 10 MB of image per row.
pub mod summary {
    use sea_orm::entity::prelude::*;
    use time::OffsetDateTime;
    use toolkit_db_macros::Scopable;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "feedback")]
    #[secure(unrestricted)]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub id: Uuid,
        pub text: String,
        pub liked: Option<bool>,
        pub name: Option<String>,
        pub source: String,
        pub created_at: OffsetDateTime,
        pub email: Option<String>,
        pub app_version: Option<String>,
        pub system: Option<String>,
        pub page: Option<String>,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

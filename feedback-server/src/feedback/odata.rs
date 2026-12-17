//! What a list of the feedback can be filtered and ordered by, and the column of each field.

use toolkit_db::odata::sea_orm_filter::{FieldToColumn, ODataFieldMapping};
use toolkit_odata_macros::ODataFilterable;

use super::entity::summary::{Column, Entity, Model};

/// The fields of a feedback a list can be filtered by (`$filter`) and ordered by (`$orderby`).
#[derive(ODataFilterable)]
#[allow(dead_code)]
pub struct FeedbackQuery {
    #[odata(filter(kind = "Uuid"))]
    pub id: uuid::Uuid,
    #[odata(filter(kind = "DateTimeUtc"))]
    pub created_at: time::OffsetDateTime,
    // `name` and `liked` can be NULL, which the cursor of a page cannot hold: filter-only.
    #[odata(filter(kind = "String", orderable = false))]
    pub name: String,
    #[odata(filter(kind = "Bool", orderable = false))]
    pub liked: bool,
    #[odata(filter(kind = "String"))]
    pub source: String,
}

pub use FeedbackQueryFilterField as FeedbackFilterField;

pub struct FeedbackODataMapper;

impl FieldToColumn<FeedbackFilterField> for FeedbackODataMapper {
    type Column = Column;

    fn map_field(field: FeedbackFilterField) -> Column {
        match field {
            FeedbackFilterField::Id => Column::Id,
            FeedbackFilterField::CreatedAt => Column::CreatedAt,
            FeedbackFilterField::Name => Column::Name,
            FeedbackFilterField::Liked => Column::Liked,
            FeedbackFilterField::Source => Column::Source,
        }
    }
}

impl ODataFieldMapping<FeedbackFilterField> for FeedbackODataMapper {
    type Entity = Entity;

    fn extract_cursor_value(model: &Model, field: FeedbackFilterField) -> sea_orm::Value {
        match field {
            FeedbackFilterField::Id => sea_orm::Value::Uuid(Some(model.id)),
            FeedbackFilterField::CreatedAt => {
                sea_orm::Value::TimeDateTimeWithTimeZone(Some(model.created_at))
            }
            FeedbackFilterField::Name => sea_orm::Value::String(model.name.clone()),
            FeedbackFilterField::Liked => sea_orm::Value::Bool(model.liked),
            FeedbackFilterField::Source => sea_orm::Value::String(Some(model.source.clone())),
        }
    }
}

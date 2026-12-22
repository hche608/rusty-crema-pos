use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "shift_notes")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    pub session_id: String,
    pub author_id: String,
    pub priority: String,
    #[sea_orm(column_type = "Text")]
    pub content: String,
    pub acknowledged_by: Option<String>,
    pub acknowledged_at: Option<String>,
    pub created_at: String,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::pos_sessions::Entity",
        from = "Column::SessionId",
        to = "super::pos_sessions::Column::Id"
    )]
    PosSession,
    #[sea_orm(
        belongs_to = "super::staff_users::Entity",
        from = "Column::AuthorId",
        to = "super::staff_users::Column::Id"
    )]
    Author,
}

impl Related<super::pos_sessions::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::PosSession.def()
    }
}

impl Related<super::staff_users::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Author.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

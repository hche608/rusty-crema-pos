use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "cash_drawer_movements")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    pub session_id: String,
    pub actor_id: String,
    pub movement_type: String,
    pub amount_cents: i64,
    #[sea_orm(column_type = "Text")]
    pub reason: String,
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
        from = "Column::ActorId",
        to = "super::staff_users::Column::Id"
    )]
    Actor,
}

impl Related<super::pos_sessions::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::PosSession.def()
    }
}

impl Related<super::staff_users::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Actor.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

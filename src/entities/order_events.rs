use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "order_events")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    #[sea_orm(unique)]
    pub idempotency_key: String,
    pub order_id: String,
    pub session_id: String,
    pub session_seq: i64,
    pub event_type: String,
    pub amount_delta_cents: i64,
    pub business_date: String,
    pub actor_id: String,
    pub prev_event_hash: String,
    pub event_hash: String,
    #[sea_orm(column_type = "Text", nullable)]
    pub reason: Option<String>,
    pub created_at: String,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::orders::Entity",
        from = "Column::OrderId",
        to = "super::orders::Column::Id"
    )]
    Order,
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

impl Related<super::orders::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Order.def()
    }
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

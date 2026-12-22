use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "orders")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    #[sea_orm(unique)]
    pub client_order_id: String,
    pub order_no: i64,
    pub service_type: String,
    pub table_number: Option<String>,
    pub session_id: String,
    pub actor_id: String,
    pub customer_id: Option<String>,
    pub business_date: String,
    pub order_status: String,
    pub fulfillment_status: String,
    pub gross_amount_cents: i64,
    pub discount_amount_cents: i64,
    pub adjustment_amount_cents: i64,
    pub refunded_amount_cents: i64,
    pub net_amount_cents: i64,
    pub tax_amount_cents: i64,
    pub tip_amount_cents: i64,
    pub paid_at: String,
    pub brewing_started_at: Option<String>,
    pub ready_at: Option<String>,
    pub version: i64,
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
    #[sea_orm(
        belongs_to = "super::customers::Entity",
        from = "Column::CustomerId",
        to = "super::customers::Column::Id"
    )]
    Customer,
    #[sea_orm(has_many = "super::order_items::Entity")]
    OrderItems,
    #[sea_orm(has_many = "super::order_payments::Entity")]
    OrderPayments,
    #[sea_orm(has_many = "super::order_events::Entity")]
    OrderEvents,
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

impl Related<super::customers::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Customer.def()
    }
}

impl Related<super::order_items::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::OrderItems.def()
    }
}

impl Related<super::order_payments::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::OrderPayments.def()
    }
}

impl Related<super::order_events::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::OrderEvents.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

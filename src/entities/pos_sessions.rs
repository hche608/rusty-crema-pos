use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "pos_sessions")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    pub terminal_id: String,
    pub cashier_id: String,
    pub business_date: String,
    #[sea_orm(column_type = "Text")]
    pub config_snapshot_json: String,
    #[sea_orm(column_type = "Text")]
    pub checklist_snapshot_json: String,
    pub opening_cash_cents: i64,
    pub expected_cash_cents: i64,
    pub counted_cash_cents: Option<i64>,
    pub variance_cents: Option<i64>,
    pub status: String,
    pub opened_at: String,
    pub closed_at: Option<String>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::pos_terminals::Entity",
        from = "Column::TerminalId",
        to = "super::pos_terminals::Column::Id"
    )]
    PosTerminal,
    #[sea_orm(
        belongs_to = "super::staff_users::Entity",
        from = "Column::CashierId",
        to = "super::staff_users::Column::Id"
    )]
    Cashier,
    #[sea_orm(has_many = "super::orders::Entity")]
    Orders,
    #[sea_orm(has_many = "super::order_events::Entity")]
    OrderEvents,
    #[sea_orm(has_many = "super::shift_notes::Entity")]
    ShiftNotes,
    #[sea_orm(has_many = "super::cash_drawer_movements::Entity")]
    CashDrawerMovements,
}

impl Related<super::pos_terminals::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::PosTerminal.def()
    }
}

impl Related<super::staff_users::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Cashier.def()
    }
}

impl Related<super::orders::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Orders.def()
    }
}

impl Related<super::order_events::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::OrderEvents.def()
    }
}

impl Related<super::shift_notes::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::ShiftNotes.def()
    }
}

impl Related<super::cash_drawer_movements::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::CashDrawerMovements.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

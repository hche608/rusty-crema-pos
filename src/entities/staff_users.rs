use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "staff_users")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    pub name: String,
    pub pin_hash: String,
    pub role: String,
    pub hourly_rate_cents: i64,
    pub archived_at: Option<String>,
    pub created_at: String,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(has_many = "super::pos_sessions::Entity")]
    PosSessions,
    #[sea_orm(has_many = "super::orders::Entity")]
    Orders,
    #[sea_orm(has_many = "super::order_events::Entity")]
    OrderEvents,
    #[sea_orm(has_many = "super::staff_time_entries::Entity")]
    StaffTimeEntries,
    #[sea_orm(has_many = "super::shift_notes::Entity")]
    ShiftNotes,
    #[sea_orm(has_many = "super::cash_drawer_movements::Entity")]
    CashDrawerMovements,
    #[sea_orm(has_many = "super::waste_logs::Entity")]
    WasteLogs,
    #[sea_orm(has_many = "super::audit_logs::Entity")]
    AuditLogs,
}

impl Related<super::pos_sessions::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::PosSessions.def()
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

impl Related<super::staff_time_entries::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::StaffTimeEntries.def()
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

impl Related<super::waste_logs::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::WasteLogs.def()
    }
}

impl Related<super::audit_logs::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::AuditLogs.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

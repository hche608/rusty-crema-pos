use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "inventory_items")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    #[sea_orm(unique)]
    pub name: String,
    pub unit: String,
    pub current_qty: i64,
    pub par_level_qty: i64,
    pub last_counted_at: String,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(has_many = "super::inventory_consumption_rules::Entity")]
    InventoryConsumptionRules,
}

impl Related<super::inventory_consumption_rules::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::InventoryConsumptionRules.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

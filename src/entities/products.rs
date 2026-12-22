use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "products")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    pub name: String,
    pub product_type: String,
    pub base_price_cents: i64,
    pub estimated_cost_cents: i64,
    pub tax_rate_bps: i64,
    pub prep_station: String,
    pub daily_stock_remaining: Option<i64>,
    #[sea_orm(unique)]
    pub barcode: Option<String>,
    #[sea_orm(column_type = "Text", nullable)]
    pub recipe_guide_markdown: Option<String>,
    pub is_sold_out: bool,
    pub archived_at: Option<String>,
    pub created_at: String,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(has_many = "super::product_modifier_groups::Entity")]
    ProductModifierGroups,
    #[sea_orm(has_many = "super::combo_slots::Entity")]
    ComboSlots,
    #[sea_orm(has_many = "super::order_items::Entity")]
    OrderItems,
    #[sea_orm(has_many = "super::waste_logs::Entity")]
    WasteLogs,
}

impl Related<super::product_modifier_groups::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::ProductModifierGroups.def()
    }
}

impl Related<super::combo_slots::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::ComboSlots.def()
    }
}

impl Related<super::order_items::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::OrderItems.def()
    }
}

impl Related<super::waste_logs::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::WasteLogs.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

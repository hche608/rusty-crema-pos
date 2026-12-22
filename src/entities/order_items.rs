use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "order_items")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    pub order_id: String,
    pub parent_combo_item_id: Option<String>,
    pub product_id: String,
    pub product_name_snapshot: String,
    pub effective_prep_station: String,
    pub dining_option: String,
    pub course_no: i64,
    pub fire_status: String,
    pub fired_at: Option<String>,
    pub unit_price_cents: i64,
    pub allocated_discount_cents: i64,
    pub net_line_amount_cents: i64,
    pub cost_snapshot_cents: i64,
    pub tax_rate_bps: i64,
    pub tax_amount_cents: i64,
    pub quantity: i64,
    pub printed_quantity: i64,
    pub prepared_quantity: i64,
    pub refunded_quantity: i64,
    pub allergy_alert: Option<String>,
    #[sea_orm(column_type = "Text", nullable)]
    pub kitchen_note: Option<String>,
    #[sea_orm(column_type = "Text")]
    pub modifiers_snapshot_json: String,
    pub customization_signature: String,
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
        belongs_to = "super::products::Entity",
        from = "Column::ProductId",
        to = "super::products::Column::Id"
    )]
    Product,
}

impl Related<super::orders::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Order.def()
    }
}

impl Related<super::products::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Product.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

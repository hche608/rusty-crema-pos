use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "combo_slots")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    pub combo_product_id: String,
    pub slot_name: String,
    pub required_qty: i64,
    #[sea_orm(column_type = "Text")]
    pub candidate_items_json: String,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::products::Entity",
        from = "Column::ComboProductId",
        to = "super::products::Column::Id"
    )]
    ComboProduct,
}

impl Related<super::products::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::ComboProduct.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

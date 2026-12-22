use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "product_modifier_groups")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    pub product_id: String,
    pub group_id: String,
    pub sort_order: i64,
    #[sea_orm(column_type = "Text")]
    pub disabled_modifier_ids_json: String,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::products::Entity",
        from = "Column::ProductId",
        to = "super::products::Column::Id"
    )]
    Product,
    #[sea_orm(
        belongs_to = "super::modifier_groups::Entity",
        from = "Column::GroupId",
        to = "super::modifier_groups::Column::Id"
    )]
    ModifierGroup,
}

impl Related<super::products::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Product.def()
    }
}

impl Related<super::modifier_groups::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::ModifierGroup.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

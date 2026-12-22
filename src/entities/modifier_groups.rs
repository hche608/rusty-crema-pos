use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "modifier_groups")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    pub name: String,
    pub min_select: i64,
    pub max_select: i64,
    pub archived_at: Option<String>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(has_many = "super::modifiers::Entity")]
    Modifiers,
    #[sea_orm(has_many = "super::product_modifier_groups::Entity")]
    ProductModifierGroups,
}

impl Related<super::modifiers::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Modifiers.def()
    }
}

impl Related<super::product_modifier_groups::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::ProductModifierGroups.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

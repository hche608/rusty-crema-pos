use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "modifiers")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    pub group_id: String,
    pub name: String,
    pub price_delta_cents: i64,
    pub estimated_cost_cents: i64,
    pub override_prep_station: Option<String>,
    pub is_sold_out: bool,
    pub archived_at: Option<String>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::modifier_groups::Entity",
        from = "Column::GroupId",
        to = "super::modifier_groups::Column::Id"
    )]
    ModifierGroup,
}

impl Related<super::modifier_groups::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::ModifierGroup.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

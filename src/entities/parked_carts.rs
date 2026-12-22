use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "parked_carts")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    pub cart_tag: String,
    pub terminal_id: String,
    pub customer_id: Option<String>,
    #[sea_orm(column_type = "Text")]
    pub items_snapshot_json: String,
    pub status: String,
    pub version: i64,
    pub expires_at: String,
    pub updated_at: String,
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
        belongs_to = "super::customers::Entity",
        from = "Column::CustomerId",
        to = "super::customers::Column::Id"
    )]
    Customer,
}

impl Related<super::pos_terminals::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::PosTerminal.def()
    }
}

impl Related<super::customers::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Customer.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

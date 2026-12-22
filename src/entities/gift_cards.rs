use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "gift_cards")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    #[sea_orm(unique)]
    pub card_no: String,
    pub initial_balance_cents: i64,
    pub current_balance_cents: i64,
    pub status: String,
    pub expires_at: Option<String>,
    pub created_at: String,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(has_many = "super::gift_card_transactions::Entity")]
    GiftCardTransactions,
}

impl Related<super::gift_card_transactions::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::GiftCardTransactions.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

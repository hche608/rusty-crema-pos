use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "pos_terminals")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    pub name: String,
    pub default_station: String,
    pub printer_device_uri: Option<String>,
    pub drawer_port_uri: Option<String>,
    pub created_at: String,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(has_many = "super::pos_sessions::Entity")]
    PosSessions,
    #[sea_orm(has_many = "super::parked_carts::Entity")]
    ParkedCarts,
}

impl Related<super::pos_sessions::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::PosSessions.def()
    }
}

impl Related<super::parked_carts::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::ParkedCarts.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

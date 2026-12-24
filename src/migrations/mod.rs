use sea_orm_migration::prelude::*;

pub mod m20261223_000001_init_core_schema;
pub mod m20261224_000002_audit_hardening;

pub struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![
            Box::new(m20261223_000001_init_core_schema::Migration),
            Box::new(m20261224_000002_audit_hardening::Migration),
        ]
    }
}

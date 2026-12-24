use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_index(
                Index::create()
                    .name("idx_order_payments_id_unique")
                    .table(OrderPayments::Table)
                    .col(OrderPayments::Id)
                    .unique()
                    .if_not_exists()
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .name("idx_order_payments_order_id")
                    .table(OrderPayments::Table)
                    .col(OrderPayments::OrderId)
                    .if_not_exists()
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .name("idx_sync_outbox_status_created")
                    .table(SyncOutbox::Table)
                    .col(SyncOutbox::Status)
                    .col(SyncOutbox::CreatedAt)
                    .if_not_exists()
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_index(
                Index::drop()
                    .name("idx_sync_outbox_status_created")
                    .table(SyncOutbox::Table)
                    .to_owned(),
            )
            .await?;
        manager
            .drop_index(
                Index::drop()
                    .name("idx_order_payments_order_id")
                    .table(OrderPayments::Table)
                    .to_owned(),
            )
            .await?;
        manager
            .drop_index(
                Index::drop()
                    .name("idx_order_payments_id_unique")
                    .table(OrderPayments::Table)
                    .to_owned(),
            )
            .await
    }
}

#[derive(DeriveIden)]
enum OrderPayments {
    Table,
    Id,
    OrderId,
}

#[derive(DeriveIden)]
enum SyncOutbox {
    Table,
    Status,
    CreatedAt,
}

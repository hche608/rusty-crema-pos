use sea_orm_migration::{prelude::*, schema::*};

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // 1. Global store configuration (single-row table)
        manager
            .create_table(
                Table::create()
                    .table(StoreSettings::Table)
                    .if_not_exists()
                    .col(string(StoreSettings::Id).primary_key())
                    .col(string(StoreSettings::StoreName))
                    .col(string(StoreSettings::Timezone))
                    .col(string(StoreSettings::BusinessDayCutoffTime))
                    .col(string(StoreSettings::TaxMode))
                    .col(big_integer(StoreSettings::DefaultTaxRateBps))
                    .col(big_integer(StoreSettings::CashRoundingCents))
                    .col(string(StoreSettings::DeploymentMode))
                    .col(string(StoreSettings::UpdatedAt))
                    .to_owned(),
            )
            .await?;

        // 2. Staff users (OWNER / MANAGER / BARISTA)
        manager
            .create_table(
                Table::create()
                    .table(StaffUsers::Table)
                    .if_not_exists()
                    .col(string(StaffUsers::Id).primary_key())
                    .col(string(StaffUsers::Name))
                    .col(string(StaffUsers::PinHash))
                    .col(string(StaffUsers::Role))
                    .col(big_integer(StaffUsers::HourlyRateCents))
                    .col(string_null(StaffUsers::ArchivedAt))
                    .col(string(StaffUsers::CreatedAt))
                    .to_owned(),
            )
            .await?;

        // 3. POS terminals
        manager
            .create_table(
                Table::create()
                    .table(PosTerminals::Table)
                    .if_not_exists()
                    .col(string(PosTerminals::Id).primary_key())
                    .col(string(PosTerminals::Name))
                    .col(string(PosTerminals::DefaultStation))
                    .col(string_null(PosTerminals::PrinterDeviceUri))
                    .col(string_null(PosTerminals::DrawerPortUri))
                    .col(string(PosTerminals::CreatedAt))
                    .to_owned(),
            )
            .await?;

        // 4. Products (SINGLE / COMBO across BAR / CABINET / KITCHEN)
        manager
            .create_table(
                Table::create()
                    .table(Products::Table)
                    .if_not_exists()
                    .col(string(Products::Id).primary_key())
                    .col(string(Products::Name))
                    .col(string(Products::ProductType))
                    .col(big_integer(Products::BasePriceCents))
                    .col(big_integer(Products::EstimatedCostCents))
                    .col(big_integer(Products::TaxRateBps))
                    .col(string(Products::PrepStation))
                    .col(big_integer_null(Products::DailyStockRemaining))
                    .col(string_null(Products::Barcode))
                    .col(text_null(Products::RecipeGuideMarkdown))
                    .col(boolean(Products::IsSoldOut).default(false))
                    .col(string_null(Products::ArchivedAt))
                    .col(string(Products::CreatedAt))
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .name("idx_products_barcode_active")
                    .table(Products::Table)
                    .col(Products::Barcode)
                    .unique()
                    .to_owned(),
            )
            .await?;

        // 5. Modifier groups
        manager
            .create_table(
                Table::create()
                    .table(ModifierGroups::Table)
                    .if_not_exists()
                    .col(string(ModifierGroups::Id).primary_key())
                    .col(string(ModifierGroups::Name))
                    .col(big_integer(ModifierGroups::MinSelect))
                    .col(big_integer(ModifierGroups::MaxSelect))
                    .col(string_null(ModifierGroups::ArchivedAt))
                    .to_owned(),
            )
            .await?;

        // 6. Modifiers
        manager
            .create_table(
                Table::create()
                    .table(Modifiers::Table)
                    .if_not_exists()
                    .col(string(Modifiers::Id).primary_key())
                    .col(string(Modifiers::GroupId))
                    .col(string(Modifiers::Name))
                    .col(big_integer(Modifiers::PriceDeltaCents))
                    .col(big_integer(Modifiers::EstimatedCostCents))
                    .col(string_null(Modifiers::OverridePrepStation))
                    .col(boolean(Modifiers::IsSoldOut).default(false))
                    .col(string_null(Modifiers::ArchivedAt))
                    .foreign_key(
                        ForeignKey::create()
                            .from(Modifiers::Table, Modifiers::GroupId)
                            .to(ModifierGroups::Table, ModifierGroups::Id),
                    )
                    .to_owned(),
            )
            .await?;

        // 7. Product <-> ModifierGroup mapping
        manager
            .create_table(
                Table::create()
                    .table(ProductModifierGroups::Table)
                    .if_not_exists()
                    .col(string(ProductModifierGroups::Id).primary_key())
                    .col(string(ProductModifierGroups::ProductId))
                    .col(string(ProductModifierGroups::GroupId))
                    .col(big_integer(ProductModifierGroups::SortOrder).default(0))
                    .col(text(ProductModifierGroups::DisabledModifierIdsJson))
                    .foreign_key(
                        ForeignKey::create()
                            .from(ProductModifierGroups::Table, ProductModifierGroups::ProductId)
                            .to(Products::Table, Products::Id),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .from(ProductModifierGroups::Table, ProductModifierGroups::GroupId)
                            .to(ModifierGroups::Table, ModifierGroups::Id),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .name("idx_product_modifier_groups_unique")
                    .table(ProductModifierGroups::Table)
                    .col(ProductModifierGroups::ProductId)
                    .col(ProductModifierGroups::GroupId)
                    .unique()
                    .to_owned(),
            )
            .await?;

        // 8. Combo slots
        manager
            .create_table(
                Table::create()
                    .table(ComboSlots::Table)
                    .if_not_exists()
                    .col(string(ComboSlots::Id).primary_key())
                    .col(string(ComboSlots::ComboProductId))
                    .col(string(ComboSlots::SlotName))
                    .col(big_integer(ComboSlots::RequiredQty))
                    .col(text(ComboSlots::CandidateItemsJson))
                    .foreign_key(
                        ForeignKey::create()
                            .from(ComboSlots::Table, ComboSlots::ComboProductId)
                            .to(Products::Table, Products::Id),
                    )
                    .to_owned(),
            )
            .await?;

        // 9. Barcode nomenclature rules
        manager
            .create_table(
                Table::create()
                    .table(BarcodeRules::Table)
                    .if_not_exists()
                    .col(string(BarcodeRules::Id).primary_key())
                    .col(string(BarcodeRules::PrefixPattern))
                    .col(string(BarcodeRules::TargetAction))
                    .col(big_integer(BarcodeRules::Priority))
                    .to_owned(),
            )
            .await?;

        // 10. Customers (loyalty & stamp balance)
        manager
            .create_table(
                Table::create()
                    .table(Customers::Table)
                    .if_not_exists()
                    .col(string(Customers::Id).primary_key())
                    .col(string(Customers::PhoneOrCode).unique_key())
                    .col(string_null(Customers::DisplayName))
                    .col(big_integer(Customers::StampBalance).default(0))
                    .col(big_integer(Customers::TotalOrders).default(0))
                    .col(string(Customers::CreatedAt))
                    .to_owned(),
            )
            .await?;

        // 11. POS sessions (shift-anchored business_date)
        manager
            .create_table(
                Table::create()
                    .table(PosSessions::Table)
                    .if_not_exists()
                    .col(string(PosSessions::Id).primary_key())
                    .col(string(PosSessions::TerminalId))
                    .col(string(PosSessions::CashierId))
                    .col(string(PosSessions::BusinessDate))
                    .col(text(PosSessions::ConfigSnapshotJson))
                    .col(text(PosSessions::ChecklistSnapshotJson))
                    .col(big_integer(PosSessions::OpeningCashCents))
                    .col(big_integer(PosSessions::ExpectedCashCents))
                    .col(big_integer_null(PosSessions::CountedCashCents))
                    .col(big_integer_null(PosSessions::VarianceCents))
                    .col(string(PosSessions::Status))
                    .col(string(PosSessions::OpenedAt))
                    .col(string_null(PosSessions::ClosedAt))
                    .foreign_key(
                        ForeignKey::create()
                            .from(PosSessions::Table, PosSessions::TerminalId)
                            .to(PosTerminals::Table, PosTerminals::Id),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .from(PosSessions::Table, PosSessions::CashierId)
                            .to(StaffUsers::Table, StaffUsers::Id),
                    )
                    .to_owned(),
            )
            .await?;

        // 12. Parked carts (optimistic lock version)
        manager
            .create_table(
                Table::create()
                    .table(ParkedCarts::Table)
                    .if_not_exists()
                    .col(string(ParkedCarts::Id).primary_key())
                    .col(string(ParkedCarts::CartTag))
                    .col(string(ParkedCarts::TerminalId))
                    .col(string_null(ParkedCarts::CustomerId))
                    .col(text(ParkedCarts::ItemsSnapshotJson))
                    .col(string(ParkedCarts::Status))
                    .col(big_integer(ParkedCarts::Version).default(1))
                    .col(string(ParkedCarts::ExpiresAt))
                    .col(string(ParkedCarts::UpdatedAt))
                    .foreign_key(
                        ForeignKey::create()
                            .from(ParkedCarts::Table, ParkedCarts::TerminalId)
                            .to(PosTerminals::Table, PosTerminals::Id),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .from(ParkedCarts::Table, ParkedCarts::CustomerId)
                            .to(Customers::Table, Customers::Id),
                    )
                    .to_owned(),
            )
            .await?;

        // 13. Immutable orders
        manager
            .create_table(
                Table::create()
                    .table(Orders::Table)
                    .if_not_exists()
                    .col(string(Orders::Id).primary_key())
                    .col(string(Orders::ClientOrderId).unique_key())
                    .col(big_integer(Orders::OrderNo))
                    .col(string(Orders::ServiceType))
                    .col(string_null(Orders::TableNumber))
                    .col(string(Orders::SessionId))
                    .col(string(Orders::ActorId))
                    .col(string_null(Orders::CustomerId))
                    .col(string(Orders::BusinessDate))
                    .col(string(Orders::OrderStatus))
                    .col(string(Orders::FulfillmentStatus))
                    .col(big_integer(Orders::GrossAmountCents))
                    .col(big_integer(Orders::DiscountAmountCents))
                    .col(big_integer(Orders::AdjustmentAmountCents).default(0))
                    .col(big_integer(Orders::RefundedAmountCents).default(0))
                    .col(big_integer(Orders::NetAmountCents))
                    .col(big_integer(Orders::TaxAmountCents))
                    .col(big_integer(Orders::TipAmountCents).default(0))
                    .col(string(Orders::PaidAt))
                    .col(string_null(Orders::BrewingStartedAt))
                    .col(string_null(Orders::ReadyAt))
                    .col(big_integer(Orders::Version).default(1))
                    .foreign_key(
                        ForeignKey::create()
                            .from(Orders::Table, Orders::SessionId)
                            .to(PosSessions::Table, PosSessions::Id),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .from(Orders::Table, Orders::ActorId)
                            .to(StaffUsers::Table, StaffUsers::Id),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .from(Orders::Table, Orders::CustomerId)
                            .to(Customers::Table, Customers::Id),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .name("idx_orders_business_date")
                    .table(Orders::Table)
                    .col(Orders::BusinessDate)
                    .to_owned(),
            )
            .await?;

        // 14. Order items (immutable line snapshots with printed_quantity deduplication)
        manager
            .create_table(
                Table::create()
                    .table(OrderItems::Table)
                    .if_not_exists()
                    .col(string(OrderItems::Id).primary_key())
                    .col(string(OrderItems::OrderId))
                    .col(string_null(OrderItems::ParentComboItemId))
                    .col(string(OrderItems::ProductId))
                    .col(string(OrderItems::ProductNameSnapshot))
                    .col(string(OrderItems::EffectivePrepStation))
                    .col(string(OrderItems::DiningOption))
                    .col(big_integer(OrderItems::CourseNo).default(1))
                    .col(string(OrderItems::FireStatus))
                    .col(string_null(OrderItems::FiredAt))
                    .col(big_integer(OrderItems::UnitPriceCents))
                    .col(big_integer(OrderItems::AllocatedDiscountCents).default(0))
                    .col(big_integer(OrderItems::NetLineAmountCents))
                    .col(big_integer(OrderItems::CostSnapshotCents))
                    .col(big_integer(OrderItems::TaxRateBps))
                    .col(big_integer(OrderItems::TaxAmountCents))
                    .col(big_integer(OrderItems::Quantity))
                    .col(big_integer(OrderItems::PrintedQuantity).default(0))
                    .col(big_integer(OrderItems::PreparedQuantity).default(0))
                    .col(big_integer(OrderItems::RefundedQuantity).default(0))
                    .col(string_null(OrderItems::AllergyAlert))
                    .col(text_null(OrderItems::KitchenNote))
                    .col(text(OrderItems::ModifiersSnapshotJson))
                    .col(string(OrderItems::CustomizationSignature))
                    .foreign_key(
                        ForeignKey::create()
                            .from(OrderItems::Table, OrderItems::OrderId)
                            .to(Orders::Table, Orders::Id),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .from(OrderItems::Table, OrderItems::ProductId)
                            .to(Products::Table, Products::Id),
                    )
                    .to_owned(),
            )
            .await?;

        // 15. Order payments (split tender, tips, cash rounding, parent refund link)
        manager
            .create_table(
                Table::create()
                    .table(OrderPayments::Table)
                    .if_not_exists()
                    .col(string(OrderPayments::Id).primary_key())
                    .col(string(OrderPayments::OrderId))
                    .col(string(OrderPayments::PaymentMethod))
                    .col(big_integer(OrderPayments::AmountCents))
                    .col(big_integer(OrderPayments::TipAmountCents).default(0))
                    .col(big_integer(OrderPayments::RoundingAdjustmentCents).default(0))
                    .col(string_null(OrderPayments::ExternalRefNo))
                    .col(string_null(OrderPayments::ParentPaymentId))
                    .col(string(OrderPayments::CreatedAt))
                    .foreign_key(
                        ForeignKey::create()
                            .from(OrderPayments::Table, OrderPayments::OrderId)
                            .to(Orders::Table, Orders::Id),
                    )
                    .to_owned(),
            )
            .await?;

        // 16. Order events (session-scoped SHA-256 hash chain)
        manager
            .create_table(
                Table::create()
                    .table(OrderEvents::Table)
                    .if_not_exists()
                    .col(string(OrderEvents::Id).primary_key())
                    .col(string(OrderEvents::IdempotencyKey).unique_key())
                    .col(string(OrderEvents::OrderId))
                    .col(string(OrderEvents::SessionId))
                    .col(big_integer(OrderEvents::SessionSeq))
                    .col(string(OrderEvents::EventType))
                    .col(big_integer(OrderEvents::AmountDeltaCents))
                    .col(string(OrderEvents::BusinessDate))
                    .col(string(OrderEvents::ActorId))
                    .col(string(OrderEvents::PrevEventHash))
                    .col(string(OrderEvents::EventHash))
                    .col(text_null(OrderEvents::Reason))
                    .col(string(OrderEvents::CreatedAt))
                    .foreign_key(
                        ForeignKey::create()
                            .from(OrderEvents::Table, OrderEvents::OrderId)
                            .to(Orders::Table, Orders::Id),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .from(OrderEvents::Table, OrderEvents::SessionId)
                            .to(PosSessions::Table, PosSessions::Id),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .from(OrderEvents::Table, OrderEvents::ActorId)
                            .to(StaffUsers::Table, StaffUsers::Id),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .name("idx_order_events_session_seq")
                    .table(OrderEvents::Table)
                    .col(OrderEvents::SessionId)
                    .col(OrderEvents::SessionSeq)
                    .unique()
                    .to_owned(),
            )
            .await?;

        // 17. Print jobs compensation queue
        manager
            .create_table(
                Table::create()
                    .table(PrintJobs::Table)
                    .if_not_exists()
                    .col(string(PrintJobs::Id).primary_key())
                    .col(string_null(PrintJobs::OrderId))
                    .col(string(PrintJobs::JobType))
                    .col(string(PrintJobs::Station))
                    .col(text(PrintJobs::PayloadJson))
                    .col(string(PrintJobs::Status))
                    .col(big_integer(PrintJobs::RetryCount).default(0))
                    .col(string_null(PrintJobs::LastError))
                    .col(string(PrintJobs::CreatedAt))
                    .to_owned(),
            )
            .await?;

        // 18. Transactional sync outbox
        manager
            .create_table(
                Table::create()
                    .table(SyncOutbox::Table)
                    .if_not_exists()
                    .col(big_integer(SyncOutbox::Id).auto_increment().primary_key())
                    .col(string(SyncOutbox::AggregateType))
                    .col(string(SyncOutbox::AggregateId))
                    .col(text(SyncOutbox::EventPayloadJson))
                    .col(big_integer(SyncOutbox::RetryCount).default(0))
                    .col(string_null(SyncOutbox::SyncedAt))
                    .col(string(SyncOutbox::CreatedAt))
                    .to_owned(),
            )
            .await?;

        // 19. Staff timeclock entries
        manager
            .create_table(
                Table::create()
                    .table(StaffTimeEntries::Table)
                    .if_not_exists()
                    .col(string(StaffTimeEntries::Id).primary_key())
                    .col(string(StaffTimeEntries::StaffId))
                    .col(string(StaffTimeEntries::BusinessDate))
                    .col(string(StaffTimeEntries::ClockInAt))
                    .col(string_null(StaffTimeEntries::ClockOutAt))
                    .col(big_integer(StaffTimeEntries::BreakMinutes).default(0))
                    .col(boolean(StaffTimeEntries::AutoClosed).default(false))
                    .foreign_key(
                        ForeignKey::create()
                            .from(StaffTimeEntries::Table, StaffTimeEntries::StaffId)
                            .to(StaffUsers::Table, StaffUsers::Id),
                    )
                    .to_owned(),
            )
            .await?;

        // 20. Inventory items (par-level stock)
        manager
            .create_table(
                Table::create()
                    .table(InventoryItems::Table)
                    .if_not_exists()
                    .col(string(InventoryItems::Id).primary_key())
                    .col(string(InventoryItems::Name).unique_key())
                    .col(string(InventoryItems::Unit))
                    .col(big_integer(InventoryItems::CurrentQty))
                    .col(big_integer(InventoryItems::ParLevelQty))
                    .col(string(InventoryItems::LastCountedAt))
                    .to_owned(),
            )
            .await?;

        // 21. Inventory consumption rules
        manager
            .create_table(
                Table::create()
                    .table(InventoryConsumptionRules::Table)
                    .if_not_exists()
                    .col(string(InventoryConsumptionRules::Id).primary_key())
                    .col(string(InventoryConsumptionRules::TriggerType))
                    .col(string(InventoryConsumptionRules::TargetId))
                    .col(string(InventoryConsumptionRules::InventoryItemId))
                    .col(big_integer(InventoryConsumptionRules::ConsumeQty))
                    .foreign_key(
                        ForeignKey::create()
                            .from(
                                InventoryConsumptionRules::Table,
                                InventoryConsumptionRules::InventoryItemId,
                            )
                            .to(InventoryItems::Table, InventoryItems::Id),
                    )
                    .to_owned(),
            )
            .await?;

        // 22. Shift handover notes
        manager
            .create_table(
                Table::create()
                    .table(ShiftNotes::Table)
                    .if_not_exists()
                    .col(string(ShiftNotes::Id).primary_key())
                    .col(string(ShiftNotes::SessionId))
                    .col(string(ShiftNotes::AuthorId))
                    .col(string(ShiftNotes::Priority))
                    .col(text(ShiftNotes::Content))
                    .col(string_null(ShiftNotes::AcknowledgedBy))
                    .col(string_null(ShiftNotes::AcknowledgedAt))
                    .col(string(ShiftNotes::CreatedAt))
                    .foreign_key(
                        ForeignKey::create()
                            .from(ShiftNotes::Table, ShiftNotes::SessionId)
                            .to(PosSessions::Table, PosSessions::Id),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .from(ShiftNotes::Table, ShiftNotes::AuthorId)
                            .to(StaffUsers::Table, StaffUsers::Id),
                    )
                    .to_owned(),
            )
            .await?;

        // 23. Cash drawer movements (petty cash / float drops)
        manager
            .create_table(
                Table::create()
                    .table(CashDrawerMovements::Table)
                    .if_not_exists()
                    .col(string(CashDrawerMovements::Id).primary_key())
                    .col(string(CashDrawerMovements::SessionId))
                    .col(string(CashDrawerMovements::ActorId))
                    .col(string(CashDrawerMovements::MovementType))
                    .col(big_integer(CashDrawerMovements::AmountCents))
                    .col(text(CashDrawerMovements::Reason))
                    .col(string(CashDrawerMovements::CreatedAt))
                    .foreign_key(
                        ForeignKey::create()
                            .from(CashDrawerMovements::Table, CashDrawerMovements::SessionId)
                            .to(PosSessions::Table, PosSessions::Id),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .from(CashDrawerMovements::Table, CashDrawerMovements::ActorId)
                            .to(StaffUsers::Table, StaffUsers::Id),
                    )
                    .to_owned(),
            )
            .await?;

        // 24. Gift cards (prepaid liability ledger)
        manager
            .create_table(
                Table::create()
                    .table(GiftCards::Table)
                    .if_not_exists()
                    .col(string(GiftCards::Id).primary_key())
                    .col(string(GiftCards::CardNo).unique_key())
                    .col(big_integer(GiftCards::InitialBalanceCents))
                    .col(big_integer(GiftCards::CurrentBalanceCents))
                    .col(string(GiftCards::Status))
                    .col(string_null(GiftCards::ExpiresAt))
                    .col(string(GiftCards::CreatedAt))
                    .to_owned(),
            )
            .await?;

        // 25. Gift card transactions
        manager
            .create_table(
                Table::create()
                    .table(GiftCardTransactions::Table)
                    .if_not_exists()
                    .col(string(GiftCardTransactions::Id).primary_key())
                    .col(string(GiftCardTransactions::GiftCardId))
                    .col(string_null(GiftCardTransactions::OrderId))
                    .col(string(GiftCardTransactions::TxType))
                    .col(big_integer(GiftCardTransactions::AmountDeltaCents))
                    .col(big_integer(GiftCardTransactions::BalanceAfterCents))
                    .col(string(GiftCardTransactions::CreatedAt))
                    .foreign_key(
                        ForeignKey::create()
                            .from(
                                GiftCardTransactions::Table,
                                GiftCardTransactions::GiftCardId,
                            )
                            .to(GiftCards::Table, GiftCards::Id),
                    )
                    .to_owned(),
            )
            .await?;

        // 26. Waste logs
        manager
            .create_table(
                Table::create()
                    .table(WasteLogs::Table)
                    .if_not_exists()
                    .col(string(WasteLogs::Id).primary_key())
                    .col(string(WasteLogs::BusinessDate))
                    .col(string(WasteLogs::WasteType))
                    .col(string(WasteLogs::ProductId))
                    .col(big_integer(WasteLogs::Quantity))
                    .col(big_integer(WasteLogs::EstimatedCostCents))
                    .col(string(WasteLogs::ActorId))
                    .col(text_null(WasteLogs::Reason))
                    .col(string(WasteLogs::CreatedAt))
                    .foreign_key(
                        ForeignKey::create()
                            .from(WasteLogs::Table, WasteLogs::ProductId)
                            .to(Products::Table, Products::Id),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .from(WasteLogs::Table, WasteLogs::ActorId)
                            .to(StaffUsers::Table, StaffUsers::Id),
                    )
                    .to_owned(),
            )
            .await?;

        // 27. Daily atomic pickup number sequences
        manager
            .create_table(
                Table::create()
                    .table(DailySequences::Table)
                    .if_not_exists()
                    .col(string(DailySequences::BusinessDate).primary_key())
                    .col(big_integer(DailySequences::LastSeq).default(0))
                    .to_owned(),
            )
            .await?;

        // 28. Append-only security & override audit logs
        manager
            .create_table(
                Table::create()
                    .table(AuditLogs::Table)
                    .if_not_exists()
                    .col(string(AuditLogs::Id).primary_key())
                    .col(string(AuditLogs::ActorId))
                    .col(string_null(AuditLogs::ApproverId))
                    .col(string(AuditLogs::ActionType))
                    .col(text(AuditLogs::PayloadJson))
                    .col(string(AuditLogs::CreatedAt))
                    .foreign_key(
                        ForeignKey::create()
                            .from(AuditLogs::Table, AuditLogs::ActorId)
                            .to(StaffUsers::Table, StaffUsers::Id),
                    )
                    .to_owned(),
            )
            .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let tables = [
            AuditLogs::Table.into_iden(),
            DailySequences::Table.into_iden(),
            WasteLogs::Table.into_iden(),
            GiftCardTransactions::Table.into_iden(),
            GiftCards::Table.into_iden(),
            CashDrawerMovements::Table.into_iden(),
            ShiftNotes::Table.into_iden(),
            InventoryConsumptionRules::Table.into_iden(),
            InventoryItems::Table.into_iden(),
            StaffTimeEntries::Table.into_iden(),
            SyncOutbox::Table.into_iden(),
            PrintJobs::Table.into_iden(),
            OrderEvents::Table.into_iden(),
            OrderPayments::Table.into_iden(),
            OrderItems::Table.into_iden(),
            Orders::Table.into_iden(),
            ParkedCarts::Table.into_iden(),
            PosSessions::Table.into_iden(),
            Customers::Table.into_iden(),
            BarcodeRules::Table.into_iden(),
            ComboSlots::Table.into_iden(),
            ProductModifierGroups::Table.into_iden(),
            Modifiers::Table.into_iden(),
            ModifierGroups::Table.into_iden(),
            Products::Table.into_iden(),
            PosTerminals::Table.into_iden(),
            StaffUsers::Table.into_iden(),
            StoreSettings::Table.into_iden(),
        ];

        for table in tables {
            manager
                .drop_table(Table::drop().table(table).if_exists().to_owned())
                .await?;
        }
        Ok(())
    }
}

#[derive(DeriveIden)]
enum StoreSettings {
    Table,
    Id,
    StoreName,
    Timezone,
    BusinessDayCutoffTime,
    TaxMode,
    DefaultTaxRateBps,
    CashRoundingCents,
    DeploymentMode,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum StaffUsers {
    Table,
    Id,
    Name,
    PinHash,
    Role,
    HourlyRateCents,
    ArchivedAt,
    CreatedAt,
}

#[derive(DeriveIden)]
enum PosTerminals {
    Table,
    Id,
    Name,
    DefaultStation,
    PrinterDeviceUri,
    DrawerPortUri,
    CreatedAt,
}

#[derive(DeriveIden)]
enum Products {
    Table,
    Id,
    Name,
    ProductType,
    BasePriceCents,
    EstimatedCostCents,
    TaxRateBps,
    PrepStation,
    DailyStockRemaining,
    Barcode,
    RecipeGuideMarkdown,
    IsSoldOut,
    ArchivedAt,
    CreatedAt,
}

#[derive(DeriveIden)]
enum ModifierGroups {
    Table,
    Id,
    Name,
    MinSelect,
    MaxSelect,
    ArchivedAt,
}

#[derive(DeriveIden)]
enum Modifiers {
    Table,
    Id,
    GroupId,
    Name,
    PriceDeltaCents,
    EstimatedCostCents,
    OverridePrepStation,
    IsSoldOut,
    ArchivedAt,
}

#[derive(DeriveIden)]
enum ProductModifierGroups {
    Table,
    Id,
    ProductId,
    GroupId,
    SortOrder,
    DisabledModifierIdsJson,
}

#[derive(DeriveIden)]
enum ComboSlots {
    Table,
    Id,
    ComboProductId,
    SlotName,
    RequiredQty,
    CandidateItemsJson,
}

#[derive(DeriveIden)]
enum BarcodeRules {
    Table,
    Id,
    PrefixPattern,
    TargetAction,
    Priority,
}

#[derive(DeriveIden)]
enum Customers {
    Table,
    Id,
    PhoneOrCode,
    DisplayName,
    StampBalance,
    TotalOrders,
    CreatedAt,
}

#[derive(DeriveIden)]
enum PosSessions {
    Table,
    Id,
    TerminalId,
    CashierId,
    BusinessDate,
    ConfigSnapshotJson,
    ChecklistSnapshotJson,
    OpeningCashCents,
    ExpectedCashCents,
    CountedCashCents,
    VarianceCents,
    Status,
    OpenedAt,
    ClosedAt,
}

#[derive(DeriveIden)]
enum ParkedCarts {
    Table,
    Id,
    CartTag,
    TerminalId,
    CustomerId,
    ItemsSnapshotJson,
    Status,
    Version,
    ExpiresAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum Orders {
    Table,
    Id,
    ClientOrderId,
    OrderNo,
    ServiceType,
    TableNumber,
    SessionId,
    ActorId,
    CustomerId,
    BusinessDate,
    OrderStatus,
    FulfillmentStatus,
    GrossAmountCents,
    DiscountAmountCents,
    AdjustmentAmountCents,
    RefundedAmountCents,
    NetAmountCents,
    TaxAmountCents,
    TipAmountCents,
    PaidAt,
    BrewingStartedAt,
    ReadyAt,
    Version,
}

#[derive(DeriveIden)]
enum OrderItems {
    Table,
    Id,
    OrderId,
    ParentComboItemId,
    ProductId,
    ProductNameSnapshot,
    EffectivePrepStation,
    DiningOption,
    CourseNo,
    FireStatus,
    FiredAt,
    UnitPriceCents,
    AllocatedDiscountCents,
    NetLineAmountCents,
    CostSnapshotCents,
    TaxRateBps,
    TaxAmountCents,
    Quantity,
    PrintedQuantity,
    PreparedQuantity,
    RefundedQuantity,
    AllergyAlert,
    KitchenNote,
    ModifiersSnapshotJson,
    CustomizationSignature,
}

#[derive(DeriveIden)]
enum OrderPayments {
    Table,
    Id,
    OrderId,
    PaymentMethod,
    AmountCents,
    TipAmountCents,
    RoundingAdjustmentCents,
    ExternalRefNo,
    ParentPaymentId,
    CreatedAt,
}

#[derive(DeriveIden)]
enum OrderEvents {
    Table,
    Id,
    IdempotencyKey,
    OrderId,
    SessionId,
    SessionSeq,
    EventType,
    AmountDeltaCents,
    BusinessDate,
    ActorId,
    PrevEventHash,
    EventHash,
    Reason,
    CreatedAt,
}

#[derive(DeriveIden)]
enum PrintJobs {
    Table,
    Id,
    OrderId,
    JobType,
    Station,
    PayloadJson,
    Status,
    RetryCount,
    LastError,
    CreatedAt,
}

#[derive(DeriveIden)]
enum SyncOutbox {
    Table,
    Id,
    AggregateType,
    AggregateId,
    EventPayloadJson,
    RetryCount,
    SyncedAt,
    CreatedAt,
}

#[derive(DeriveIden)]
enum StaffTimeEntries {
    Table,
    Id,
    StaffId,
    BusinessDate,
    ClockInAt,
    ClockOutAt,
    BreakMinutes,
    AutoClosed,
}

#[derive(DeriveIden)]
enum InventoryItems {
    Table,
    Id,
    Name,
    Unit,
    CurrentQty,
    ParLevelQty,
    LastCountedAt,
}

#[derive(DeriveIden)]
enum InventoryConsumptionRules {
    Table,
    Id,
    TriggerType,
    TargetId,
    InventoryItemId,
    ConsumeQty,
}

#[derive(DeriveIden)]
enum ShiftNotes {
    Table,
    Id,
    SessionId,
    AuthorId,
    Priority,
    Content,
    AcknowledgedBy,
    AcknowledgedAt,
    CreatedAt,
}

#[derive(DeriveIden)]
enum CashDrawerMovements {
    Table,
    Id,
    SessionId,
    ActorId,
    MovementType,
    AmountCents,
    Reason,
    CreatedAt,
}

#[derive(DeriveIden)]
enum GiftCards {
    Table,
    Id,
    CardNo,
    InitialBalanceCents,
    CurrentBalanceCents,
    Status,
    ExpiresAt,
    CreatedAt,
}

#[derive(DeriveIden)]
enum GiftCardTransactions {
    Table,
    Id,
    GiftCardId,
    OrderId,
    TxType,
    AmountDeltaCents,
    BalanceAfterCents,
    CreatedAt,
}

#[derive(DeriveIden)]
enum WasteLogs {
    Table,
    Id,
    BusinessDate,
    WasteType,
    ProductId,
    Quantity,
    EstimatedCostCents,
    ActorId,
    Reason,
    CreatedAt,
}

#[derive(DeriveIden)]
enum DailySequences {
    Table,
    BusinessDate,
    LastSeq,
}

#[derive(DeriveIden)]
enum AuditLogs {
    Table,
    Id,
    ActorId,
    ApproverId,
    ActionType,
    PayloadJson,
    CreatedAt,
}

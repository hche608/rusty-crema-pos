# AGENTS.md — CremaPOS Engineering Contract & CI Gates

## 1. Mission & Architecture Boundaries
`crema-pos` is a local-first boutique coffee shop POS system supporting Bar (`BAR`), Cabinet (`CABINET`), and Kitchen (`KITCHEN`) workflows, adaptive to both `SINGLE_STATION` (one terminal + one thermal printer) and `MULTI_STATION` deployments.

### Domain Module Isolation (White-Box Boundaries)
Each domain under `src/` owns its database writes and exposes only typed domain service methods (`pub(crate)` / `pub`) to HTTP handlers in `src/api/`:
- `src/shared/` — Strong NewTypes (`Cents`, `TaxBps`, `ClientOrderId`, `IdempotencyKey`), timezone business-date cutoff calculation, discount/tax/combo proportional allocators, and session-scoped SHA-256 hash chain helpers.
- `src/catalog/` — Products, modifiers, combos, barcode rules, dead-end prevention validator, sold-out flags, and daily cabinet batch stock.
- `src/order/` — `parked_carts` drafts (optimistic lock `version`), immutable `orders` & `order_items` snapshots, `OrderEdit` (pre-completion spec/modifier upgrades only), cumulative-ratio partial refunds, and idempotency enforcement.
- `src/kds/` — Multi-station queues, item-level bump (`prepared_quantity`), course Hold/Fire pacing, Expo aggregator, and WebSocket broadcast.
- `src/hardware/` — `Printer`, `CashDrawer`, and `PaymentTerminal` traits, ESC/POS renderer (including `SINGLE_STATION` merged partition tickets, `HELD` course isolation, and `printed_quantity` incremental delta printing), and retry worker.
- `src/operations/` — Staff PIN auth (`OWNER`/`MANAGER`/`BARISTA`), timeclock (`staff_time_entries`), par-level inventory & consumption rules, SOP checklists, shift notes, and `waste_logs`.
- `src/session/` — `pos_sessions` lifecycle, session-anchored `business_date`, petty cash movements, pre-close guards (`IN_PROGRESS` blocks close; abandoned carts auto-expire), and append-only `audit_logs`.
- `src/loyalty/` — Customer stamp cards, "usual order" `customization_signature` lookup, and prepaid `gift_cards` + `gift_card_transactions`.
- `src/report/` — In-memory time-bucket aggregation (no dialect-specific SQL date functions), Menu Engineering 4-quadrant matrix, per-station SLA metrics, loss-prevention radar, Z-Report verification, and Xero/MYOB CSV export.

### Readability & File/Function Modularity Constraints
To keep every module scannable and maintainable under RDD white-box governance:
1. **Max 200 Lines per Source/Test File**: Every hand-written `.rs` file in `src/` and `tests/` MUST NOT exceed **200 lines** (excluding `src/entities/*` and `src/migrations/*`).
2. **Max 45 Lines per Function**: Every `fn` / `async fn` body MUST NOT exceed **45 lines**. Decompose complex workflows into focused private helpers or sibling submodules (`error.rs`, `models.rs`, `service.rs`, `guards.rs`).
3. **Thin `mod.rs` Entrypoints**: Domain `mod.rs` files MUST ONLY contain `//!` doc comments, `pub mod` declarations, and `pub use` re-exports—never inline business logic or large structs.

## 2. Non-Negotiable Coding & Database Rules
1. **Zero Floating-Point Money**: All monetary values and tips MUST be `i64` cents (`Cents`); tax rates MUST be `i64` basis points (`TaxBps`, e.g., `1500` = 15.00%). Clippy `float_arithmetic` is denied.
2. **No `unwrap()` / `expect()` / `panic!()` in Production Code**: Propagate typed domain errors mapped cleanly to HTTP status codes (`200/201`, `400`, `401`, `403`, `404`, `409`, `422`).
3. **Cross-Database SQLite + PostgreSQL Portability**:
   - Generate UUIDv7 keys in Rust application code.
   - Store timestamps as UTC ISO-8601 strings; compute time buckets in Rust memory after fetching by `business_date`.
   - Cast `SUM(...)` aggregations via `COALESCE(CAST(SUM(col) AS BIGINT), 0)` to avoid PostgreSQL `NUMERIC` decoding mismatches.
   - Never use `SELECT ... FOR UPDATE`; use atomic conditional updates (`UPDATE ... WHERE id = ? AND version = ?` or `daily_stock_remaining >= ?`).
4. **Financial & Operational Invariants**:
   - `net_sales == gross_sales - discounts + adjustments - refunds`
   - Gift card issuance is a liability (`Gift Card Liability`), recognized as revenue only upon redemption.
   - Tips (`tip_amount_cents`) are excluded from `net_sales` and GST tax.
   - Refunds never automatically restore `daily_stock_remaining` or `inventory_items`.
   - `order_events` hash chain is scoped per `session_id` with monotonic `session_seq`.

## 3. Zero-Fake Testing & CI Gate Requirements
1. **No Database/Service Mocks**: Never use `mockall` or fake repositories in `tests/`. All BDD and simulation tests MUST run against real file-backed SQLite (WAL + foreign keys enabled) through the compiled `axum::Router`. Only hardware peripherals use fault-injectable `FakePrinter` / `FakeDrawer`.
2. **Mandatory Invariant Check**: Every integration test must call `app.assert_system_invariants().await` before exiting.
3. **100% Requirement Traceability**: Every `REQ-*` ID listed in `scripts/check_req_coverage.sh` (37 requirements across `POS`, `KDS`, `SYS`, `SEC`, `OPS`, `ADM`, `RPT`, `SIM`) must have a corresponding `#[tokio::test]` in `tests/`.
4. **CI Pipeline**:
   ```bash
   cargo fmt --check && cargo clippy --all-targets -- -D warnings
   ./scripts/check_code_structure.sh
   ./scripts/check_req_coverage.sh
   cargo test --test '*'
   cargo mutants --package crema-pos --in-place --minimum-test-timeout 10
   ```

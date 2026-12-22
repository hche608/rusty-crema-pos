//! Strongly-typed SeaORM Entity definitions and foreign-key relationships
//! mapped 1:1 from `src/migrations/m20261223_000001_init_core_schema.rs` (28 tables).

pub mod prelude;

pub mod audit_logs;
pub mod barcode_rules;
pub mod cash_drawer_movements;
pub mod combo_slots;
pub mod customers;
pub mod daily_sequences;
pub mod gift_card_transactions;
pub mod gift_cards;
pub mod inventory_consumption_rules;
pub mod inventory_items;
pub mod modifier_groups;
pub mod modifiers;
pub mod order_events;
pub mod order_items;
pub mod order_payments;
pub mod orders;
pub mod parked_carts;
pub mod pos_sessions;
pub mod pos_terminals;
pub mod print_jobs;
pub mod product_modifier_groups;
pub mod products;
pub mod shift_notes;
pub mod staff_time_entries;
pub mod staff_users;
pub mod store_settings;
pub mod sync_outbox;
pub mod waste_logs;

//! Greenfield store bootstrap helper for REQ-SIM-01 lifecycle simulation.

use super::shadow_ledger::ShadowLedger;
use crema_pos::entities::{
    barcode_rules, customers, gift_card_transactions, gift_cards, inventory_items,
    modifier_groups, modifiers, pos_terminals, product_modifier_groups, products, staff_users,
    store_settings,
};
use sea_orm::{ActiveModelTrait, DatabaseConnection, Set};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct StoreBlueprint {
    pub terminal_id: String,
    pub manager_id: String,
    pub barista_id: String,
    pub flat_white_id: String,
    pub eggs_bene_id: String,
}

pub async fn seed_greenfield_store(
    db: &DatabaseConnection,
    ledger: &mut ShadowLedger,
) -> StoreBlueprint {
    let now = "2026-11-01T06:00:00Z";
    let (terminal_id, manager_id, barista_id) = seed_core_staff_and_terminal(db, now).await;
    let (flat_white_id, eggs_bene_id) = seed_catalog_and_modifiers(db, now).await;
    seed_loyalty_and_gift_card(db, ledger, now).await;

    StoreBlueprint {
        terminal_id,
        manager_id,
        barista_id,
        flat_white_id,
        eggs_bene_id,
    }
}

async fn seed_core_staff_and_terminal(
    db: &DatabaseConnection,
    now: &str,
) -> (String, String, String) {
    let terminal_id = Uuid::now_v7().to_string();
    let manager_id = Uuid::now_v7().to_string();
    let barista_id = Uuid::now_v7().to_string();

    store_settings::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        store_name: Set("CremaPOS Flagship Auckland".into()),
        timezone: Set("Pacific/Auckland".into()),
        business_day_cutoff_time: Set("03:00".into()),
        tax_mode: Set("INCLUSIVE".into()),
        default_tax_rate_bps: Set(1500),
        cash_rounding_cents: Set(10),
        deployment_mode: Set("MULTI_STATION".into()),
        updated_at: Set(now.into()),
    }
    .insert(db)
    .await
    .unwrap();

    pos_terminals::ActiveModel {
        id: Set(terminal_id.clone()),
        name: Set("Front Counter #1".into()),
        default_station: Set("BAR".into()),
        printer_device_uri: Set(Some("tcp://192.168.1.50:9100".into())),
        drawer_port_uri: Set(Some("escpos://drawer-1".into())),
        created_at: Set(now.into()),
    }
    .insert(db)
    .await
    .unwrap();

    for (id, name, role, rate) in [
        (&manager_id, "Rui (Manager)", "MANAGER", 3400),
        (&barista_id, "Alex (Barista)", "BARISTA", 2650),
    ] {
        staff_users::ActiveModel {
            id: Set(id.clone()),
            name: Set(name.into()),
            pin_hash: Set("pin_hash".into()),
            role: Set(role.into()),
            hourly_rate_cents: Set(rate),
            archived_at: Set(None),
            created_at: Set(now.into()),
        }
        .insert(db)
        .await
        .unwrap();
    }
    (terminal_id, manager_id, barista_id)
}

async fn seed_catalog_and_modifiers(db: &DatabaseConnection, now: &str) -> (String, String) {
    let flat_white_id = Uuid::now_v7().to_string();
    let eggs_bene_id = Uuid::now_v7().to_string();
    let milk_group_id = Uuid::now_v7().to_string();

    for (id, name, price, cost, station) in [
        (&flat_white_id, "Flat White", 550, 135, "BAR"),
        (&eggs_bene_id, "Eggs Benedict", 2450, 740, "KITCHEN"),
    ] {
        products::ActiveModel {
            id: Set(id.clone()),
            name: Set(name.into()),
            product_type: Set("SINGLE".into()),
            base_price_cents: Set(price),
            estimated_cost_cents: Set(cost),
            tax_rate_bps: Set(1500),
            prep_station: Set(station.into()),
            daily_stock_remaining: Set(None),
            barcode: Set(None),
            recipe_guide_markdown: Set(None),
            is_sold_out: Set(false),
            archived_at: Set(None),
            created_at: Set(now.into()),
        }
        .insert(db)
        .await
        .unwrap();
    }

    modifier_groups::ActiveModel {
        id: Set(milk_group_id.clone()),
        name: Set("Milk Choice".into()),
        min_select: Set(0),
        max_select: Set(1),
        archived_at: Set(None),
    }
    .insert(db)
    .await
    .unwrap();

    modifiers::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        group_id: Set(milk_group_id.clone()),
        name: Set("Oat Milk".into()),
        price_delta_cents: Set(100),
        estimated_cost_cents: Set(45),
        override_prep_station: Set(None),
        is_sold_out: Set(false),
        archived_at: Set(None),
    }
    .insert(db)
    .await
    .unwrap();

    product_modifier_groups::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        product_id: Set(flat_white_id.clone()),
        group_id: Set(milk_group_id),
        sort_order: Set(1),
        disabled_modifier_ids_json: Set("[]".into()),
    }
    .insert(db)
    .await
    .unwrap();

    (flat_white_id, eggs_bene_id)
}

async fn seed_loyalty_and_gift_card(
    db: &DatabaseConnection,
    ledger: &mut ShadowLedger,
    now: &str,
) {
    barcode_rules::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        prefix_pattern: Set("GC-".into()),
        target_action: Set("REDEEM_GIFT_CARD".into()),
        priority: Set(10),
    }
    .insert(db)
    .await
    .unwrap();

    inventory_items::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        name: Set("House Espresso Beans (g)".into()),
        unit: Set("g".into()),
        current_qty: Set(50_000),
        par_level_qty: Set(10_000),
        last_counted_at: Set(now.into()),
    }
    .insert(db)
    .await
    .unwrap();

    customers::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        phone_or_code: Set("MBR-0210001".into()),
        display_name: Set(Some("Regular Sam".into())),
        stamp_balance: Set(4),
        total_orders: Set(12),
        created_at: Set(now.into()),
    }
    .insert(db)
    .await
    .unwrap();

    let gc_id = Uuid::now_v7().to_string();
    gift_cards::ActiveModel {
        id: Set(gc_id.clone()),
        card_no: Set("GC-2026-0001".into()),
        initial_balance_cents: Set(10_000),
        current_balance_cents: Set(10_000),
        status: Set("ACTIVE".into()),
        expires_at: Set(None),
        created_at: Set(now.into()),
    }
    .insert(db)
    .await
    .unwrap();

    gift_card_transactions::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        gift_card_id: Set(gc_id),
        order_id: Set(None),
        tx_type: Set("ISSUE".into()),
        amount_delta_cents: Set(10_000),
        balance_after_cents: Set(10_000),
        created_at: Set(now.into()),
    }
    .insert(db)
    .await
    .unwrap();

    ledger.record_gift_card_issue(10_000, "EFTPOS");
}

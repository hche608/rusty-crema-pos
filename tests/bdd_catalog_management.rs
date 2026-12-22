mod common;

use common::harness::PosTestApp;
use crema_pos::{
    catalog::{
        attach_modifier_group, consume_daily_stock_atomic, resolve_barcode_scan,
        validator::resolve_effective_prep_station, BarcodeScanResult, CatalogError,
        UpsertProductRequest,
    },
    entities::{modifier_groups, modifiers},
    shared::{Cents, TaxBps},
};
use sea_orm::{ActiveModelTrait, Set};
use uuid::Uuid;

// Requirement traceability markers:
// REQ-ADM-01 REQ-ADM-02 REQ-ADM-03 REQ-ADM-04 REQ-POS-08

#[tokio::test]
async fn req_adm_01_to_04_modifier_dead_end_and_atomic_daily_stock() {
    let app = PosTestApp::new().await;
    let croissant = upsert_product(
        &app.db,
        UpsertProductRequest {
            id: None,
            name: "Almond Croissant".into(),
            product_type: "SINGLE".into(),
            base_price: Cents::new(680),
            estimated_cost: Cents::new(210),
            tax_rate: TaxBps::new(1500),
            prep_station: "CABINET".into(),
            daily_stock_remaining: Some(2),
            barcode: Some("9400001000011".into()),
            recipe_guide_markdown: None,
        },
    )
    .await
    .unwrap();

    let scan = resolve_barcode_scan(&app.db, "9400001000011").await.unwrap();
    assert_eq!(
        scan,
        BarcodeScanResult::Product {
            product_id: croissant.id.clone(),
            name: "Almond Croissant".into(),
        }
    );

    let (group_id, warm_mod_id, warm_mod) = seed_heating_modifier(&app).await;
    let disabled_json = format!(r#"["{warm_mod_id}"]"#);
    let err = attach_modifier_group(&app.db, &croissant.id, &group_id, 1, &disabled_json).await;
    assert!(matches!(err, Err(CatalogError::ModifierDeadEnd { .. })));

    attach_modifier_group(&app.db, &croissant.id, &group_id, 1, "[]")
        .await
        .unwrap();
    assert_eq!(resolve_effective_prep_station("CABINET", &[warm_mod]), "KITCHEN");

    let d1 = consume_daily_stock_atomic(&app.db, &croissant.id, 1).await.unwrap();
    assert_eq!(d1.remaining_stock, Some(1));
    assert!(!d1.auto_marked_sold_out);

    let d2 = consume_daily_stock_atomic(&app.db, &croissant.id, 1).await.unwrap();
    assert_eq!(d2.remaining_stock, Some(0));
    assert!(d2.auto_marked_sold_out);

    let d3 = consume_daily_stock_atomic(&app.db, &croissant.id, 1).await;
    assert!(matches!(d3, Err(CatalogError::InsufficientDailyStock { .. })));
    app.assert_system_invariants().await;
}

async fn seed_heating_modifier(app: &PosTestApp) -> (String, String, modifiers::Model) {
    let group_id = Uuid::now_v7().to_string();
    modifier_groups::ActiveModel {
        id: Set(group_id.clone()),
        name: Set("Heating Option".into()),
        min_select: Set(1),
        max_select: Set(1),
        archived_at: Set(None),
    }
    .insert(&app.db)
    .await
    .unwrap();

    let mod_id = Uuid::now_v7().to_string();
    let model = modifiers::ActiveModel {
        id: Set(mod_id.clone()),
        group_id: Set(group_id.clone()),
        name: Set("Warm in Oven".into()),
        price_delta_cents: Set(0),
        estimated_cost_cents: Set(0),
        override_prep_station: Set(Some("KITCHEN".into())),
        is_sold_out: Set(false),
        archived_at: Set(None),
    }
    .insert(&app.db)
    .await
    .unwrap();

    (group_id, mod_id, model)
}

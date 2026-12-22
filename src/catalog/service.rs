use super::{
    error::CatalogError,
    models::{BarcodeScanResult, StockDeductionResult, UpsertProductRequest},
    validator::validate_modifier_group_selection,
};
use crate::entities::{
    barcode_rules, modifier_groups, modifiers, product_modifier_groups, products,
};
use chrono::Utc;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait,
    PaginatorTrait, QueryFilter, QueryOrder, Set, TransactionTrait,
};
use sea_orm::sea_query::Expr;
use uuid::Uuid;

pub async fn upsert_product(
    db: &DatabaseConnection,
    req: UpsertProductRequest,
) -> Result<products::Model, CatalogError> {
    let now = Utc::now().to_rfc3339();
    let sold_out = req.daily_stock_remaining.is_some_and(|qty| qty <= 0);
    if let Some(id) = req.id {
        let existing = products::Entity::find_by_id(id.clone())
            .one(db)
            .await?
            .ok_or(CatalogError::ProductNotFound(id))?;
        let mut active: products::ActiveModel = existing.into();
        active.name = Set(req.name);
        active.product_type = Set(req.product_type);
        active.base_price_cents = Set(req.base_price.as_i64());
        active.estimated_cost_cents = Set(req.estimated_cost.as_i64());
        active.tax_rate_bps = Set(req.tax_rate.0);
        active.prep_station = Set(req.prep_station);
        active.daily_stock_remaining = Set(req.daily_stock_remaining);
        active.barcode = Set(req.barcode);
        active.recipe_guide_markdown = Set(req.recipe_guide_markdown);
        active.is_sold_out = Set(sold_out);
        return Ok(active.update(db).await?);
    }

    Ok(products::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        name: Set(req.name),
        product_type: Set(req.product_type),
        base_price_cents: Set(req.base_price.as_i64()),
        estimated_cost_cents: Set(req.estimated_cost.as_i64()),
        tax_rate_bps: Set(req.tax_rate.0),
        prep_station: Set(req.prep_station),
        daily_stock_remaining: Set(req.daily_stock_remaining),
        barcode: Set(req.barcode),
        recipe_guide_markdown: Set(req.recipe_guide_markdown),
        is_sold_out: Set(sold_out),
        archived_at: Set(None),
        created_at: Set(now),
    }
    .insert(db)
    .await?)
}

pub async fn attach_modifier_group(
    db: &DatabaseConnection,
    product_id: &str,
    group_id: &str,
    sort_order: i64,
    disabled_modifier_ids_json: &str,
) -> Result<product_modifier_groups::Model, CatalogError> {
    let group = modifier_groups::Entity::find_by_id(group_id.to_string())
        .one(db)
        .await?
        .filter(|g| g.archived_at.is_none())
        .ok_or_else(|| CatalogError::ModifierGroupNotFound(group_id.to_string()))?;

    let mods = modifiers::Entity::find()
        .filter(modifiers::Column::GroupId.eq(group_id))
        .all(db)
        .await?;
    validate_modifier_group_selection(&group, &mods, disabled_modifier_ids_json)?;

    Ok(product_modifier_groups::ActiveModel {
        id: Set(Uuid::now_v7().to_string()),
        product_id: Set(product_id.to_string()),
        group_id: Set(group_id.to_string()),
        sort_order: Set(sort_order),
        disabled_modifier_ids_json: Set(disabled_modifier_ids_json.to_string()),
    }
    .insert(db)
    .await?)
}

pub async fn set_product_sold_out(
    db: &DatabaseConnection,
    product_id: &str,
    is_sold_out: bool,
) -> Result<products::Model, CatalogError> {
    let product = products::Entity::find_by_id(product_id.to_string())
        .one(db)
        .await?
        .ok_or_else(|| CatalogError::ProductNotFound(product_id.to_string()))?;
    let mut active: products::ActiveModel = product.into();
    active.is_sold_out = Set(is_sold_out);
    Ok(active.update(db).await?)
}

/// Atomically deducts `qty` from `products.daily_stock_remaining` using a single conditional
/// SQL `UPDATE ... WHERE id = ? AND daily_stock_remaining >= ?` (portable across SQLite & PG).
pub async fn consume_daily_stock_atomic(
    db: &DatabaseConnection,
    product_id: &str,
    qty: i64,
) -> Result<StockDeductionResult, CatalogError> {
    let txn = db.begin().await?;
    let product = products::Entity::find_by_id(product_id.to_string())
        .one(&txn)
        .await?
        .filter(|p| p.archived_at.is_none())
        .ok_or_else(|| CatalogError::ProductNotFound(product_id.to_string()))?;

    if product.daily_stock_remaining.is_none() {
        if product.is_sold_out {
            return Err(CatalogError::InsufficientDailyStock { product_id: product_id.into(), requested: qty });
        }
        txn.commit().await?;
        return Ok(StockDeductionResult { product_id: product_id.into(), remaining_stock: None, auto_marked_sold_out: false });
    }

    let updated = apply_atomic_stock_decrement(&txn, product_id, qty).await?;
    txn.commit().await?;
    Ok(updated)
}

async fn apply_atomic_stock_decrement<C: ConnectionTrait>(
    conn: &C,
    product_id: &str,
    qty: i64,
) -> Result<StockDeductionResult, CatalogError> {
    let res = products::Entity::update_many()
        .col_expr(
            products::Column::DailyStockRemaining,
            Expr::col(products::Column::DailyStockRemaining).sub(qty),
        )
        .filter(products::Column::Id.eq(product_id))
        .filter(products::Column::IsSoldOut.eq(false))
        .filter(products::Column::DailyStockRemaining.gte(qty))
        .exec(conn)
        .await?;

    if res.rows_affected == 0 {
        return Err(CatalogError::InsufficientDailyStock {
            product_id: product_id.to_string(),
            requested: qty,
        });
    }

    let after = products::Entity::find_by_id(product_id.to_string())
        .one(conn)
        .await?
        .ok_or_else(|| CatalogError::ProductNotFound(product_id.to_string()))?;

    let mut auto_marked_sold_out = false;
    if after.daily_stock_remaining == Some(0) {
        let mut active: products::ActiveModel = after.clone().into();
        active.is_sold_out = Set(true);
        active.update(conn).await?;
        auto_marked_sold_out = true;
    }

    Ok(StockDeductionResult {
        product_id: product_id.to_string(),
        remaining_stock: after.daily_stock_remaining,
        auto_marked_sold_out,
    })
}

pub async fn resolve_barcode_scan(
    db: &DatabaseConnection,
    raw_code: &str,
) -> Result<BarcodeScanResult, CatalogError> {
    if let Some(prod) = products::Entity::find()
        .filter(products::Column::Barcode.eq(raw_code))
        .filter(products::Column::ArchivedAt.is_none())
        .one(db)
        .await?
    {
        return Ok(BarcodeScanResult::Product { product_id: prod.id, name: prod.name });
    }

    let rules = barcode_rules::Entity::find()
        .order_by_asc(barcode_rules::Column::Priority)
        .all(db)
        .await?;
    for rule in rules {
        if raw_code.starts_with(&rule.prefix_pattern) {
            return Ok(BarcodeScanResult::ActionRule {
                action: rule.target_action,
                raw_code: raw_code.to_string(),
            });
        }
    }
    Err(CatalogError::BarcodeNotFound(raw_code.to_string()))
}

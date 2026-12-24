use super::error::ReportError;
use super::models::{MenuEngineeringItem, MenuEngineeringResponse, MenuQuadrant};
use crate::entities::{order_items, orders, products};
use crate::shared::Cents;
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};
use std::collections::HashMap;

pub async fn build_menu_engineering_matrix(
    db: &DatabaseConnection,
    business_date: &str,
) -> Result<MenuEngineeringResponse, ReportError> {
    let day_orders = orders::Entity::find()
        .filter(orders::Column::BusinessDate.eq(business_date))
        .filter(orders::Column::Status.ne("VOIDED"))
        .all(db)
        .await?;
    let order_ids: Vec<String> = day_orders.into_iter().map(|o| o.id).collect();
    if order_ids.is_empty() {
        return Ok(empty_matrix(business_date));
    }

    let items = order_items::Entity::find()
        .filter(order_items::Column::OrderId.is_in(order_ids))
        .all(db)
        .await?;
    let cost_map: HashMap<String, i64> = products::Entity::find()
        .all(db)
        .await?
        .into_iter()
        .map(|p| (p.id, p.unit_cost))
        .collect();

    let agg = aggregate_product_margins(items, &cost_map);
    if agg.is_empty() {
        return Ok(empty_matrix(business_date));
    }
    Ok(classify_quadrants(business_date, agg))
}

fn empty_matrix(business_date: &str) -> MenuEngineeringResponse {
    MenuEngineeringResponse {
        business_date: business_date.to_string(),
        average_popularity_threshold: 0,
        average_margin_threshold: Cents(0),
        items: Vec::new(),
    }
}

fn aggregate_product_margins(
    items: Vec<order_items::Model>,
    cost_map: &HashMap<String, i64>,
) -> HashMap<String, (String, i64, i64)> {
    let mut agg: HashMap<String, (String, i64, i64)> = HashMap::new();
    for it in items {
        let sold_qty = it.quantity - it.refunded_quantity;
        if sold_qty <= 0 {
            continue;
        }
        let unit_cost = cost_map.get(&it.product_id).copied().unwrap_or(0);
        let net_rev = it.net_line_total
            - (it.net_line_total * it.refunded_quantity / it.quantity.max(1));
        let cm = net_rev - unit_cost * sold_qty;
        let entry = agg
            .entry(it.product_id)
            .or_insert_with(|| (it.product_name_snapshot, 0, 0));
        entry.1 += sold_qty;
        entry.2 += cm;
    }
    agg
}

fn classify_quadrants(
    business_date: &str,
    agg: HashMap<String, (String, i64, i64)>,
) -> MenuEngineeringResponse {
    let count = agg.len() as i64;
    let total_qty: i64 = agg.values().map(|(_, q, _)| *q).sum();
    let total_cm: i64 = agg.values().map(|(_, _, m)| *m).sum();
    let avg_qty = total_qty / count;
    let avg_unit_cm = total_cm / total_qty.max(1);

    let mut matrix: Vec<MenuEngineeringItem> = agg
        .into_iter()
        .map(|(product_id, (product_name, quantity_sold, contribution_margin))| {
            let unit_margin = contribution_margin / quantity_sold.max(1);
            let quadrant = match (quantity_sold >= avg_qty, unit_margin >= avg_unit_cm) {
                (true, true) => MenuQuadrant::Star,
                (true, false) => MenuQuadrant::Plowhorse,
                (false, true) => MenuQuadrant::Puzzle,
                (false, false) => MenuQuadrant::Dog,
            };
            MenuEngineeringItem {
                product_id,
                product_name,
                quantity_sold,
                contribution_margin: Cents(contribution_margin),
                quadrant,
            }
        })
        .collect();
    matrix.sort_by(|a, b| a.product_id.cmp(&b.product_id));

    MenuEngineeringResponse {
        business_date: business_date.to_string(),
        average_popularity_threshold: avg_qty,
        average_margin_threshold: Cents(avg_unit_cm),
        items: matrix,
    }
}

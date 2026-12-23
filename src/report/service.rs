use super::{
    error::ReportError,
    models::{HourlySalesBucket, MenuEngineeringItem, MenuQuadrant, ZReportSummary},
};
use crate::{
    entities::{order_items, order_payments, orders, pos_sessions},
    shared::Cents,
};
use chrono::{DateTime, Timelike, Utc};
use chrono_tz::Tz;
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};
use std::collections::{BTreeMap, HashMap};

/// Fetches orders by `business_date` and aggregates hourly buckets in Rust memory
/// using the store's local `timezone_str` (zero dialect-specific SQL date functions).
pub async fn build_hourly_sales_buckets(
    db: &DatabaseConnection,
    business_date: &str,
    timezone_str: &str,
) -> Result<Vec<HourlySalesBucket>, ReportError> {
    let tz: Tz = timezone_str
        .parse()
        .map_err(|_| ReportError::InvalidTimezone(timezone_str.to_string()))?;

    let day_orders = orders::Entity::find()
        .filter(orders::Column::BusinessDate.eq(business_date))
        .all(db)
        .await?;

    let mut buckets: BTreeMap<u32, (i64, i64)> = BTreeMap::new();
    for ord in day_orders {
        let parsed = DateTime::parse_from_rfc3339(&ord.paid_at)
            .map_err(|_| ReportError::InvalidOrderTimestamp {
                order_id: ord.id.clone(),
                raw: ord.paid_at.clone(),
            })?
            .with_timezone(&Utc);
        let entry = buckets.entry(parsed.with_timezone(&tz).hour()).or_insert((0, 0));
        entry.0 += 1;
        entry.1 += ord.net_amount_cents;
    }

    Ok(buckets
        .into_iter()
        .map(|(local_hour, (order_count, net))| HourlySalesBucket {
            local_hour,
            order_count,
            net_sales: Cents::new(net),
        })
        .collect())
}

/// Computes the 4-quadrant Menu Engineering matrix (`Star`, `Plowhorse`, `Puzzle`, `Dog`)
/// across all items sold on `business_date` using integer arithmetic.
pub async fn build_menu_engineering_matrix(
    db: &DatabaseConnection,
    business_date: &str,
) -> Result<Vec<MenuEngineeringItem>, ReportError> {
    let day_orders = orders::Entity::find()
        .filter(orders::Column::BusinessDate.eq(business_date))
        .all(db)
        .await?;
    let order_ids: Vec<String> = day_orders.into_iter().map(|o| o.id).collect();
    if order_ids.is_empty() {
        return Ok(Vec::new());
    }

    let items = order_items::Entity::find()
        .filter(order_items::Column::OrderId.is_in(order_ids))
        .all(db)
        .await?;

    let mut agg: HashMap<String, (String, i64, i64, i64)> = HashMap::new();
    for it in items {
        let active_qty = (it.quantity - it.refunded_quantity).max(0);
        if active_qty == 0 {
            continue;
        }
        let e = agg
            .entry(it.product_id.clone())
            .or_insert_with(|| (it.product_name_snapshot.clone(), 0, 0, 0));
        e.1 += active_qty;
        e.2 += it.net_line_amount_cents;
        e.3 += it.cost_snapshot_cents * active_qty;
    }
    Ok(classify_menu_quadrants(agg))
}

fn classify_menu_quadrants(
    agg: HashMap<String, (String, i64, i64, i64)>,
) -> Vec<MenuEngineeringItem> {
    let count = agg.len() as i64;
    if count == 0 {
        return Vec::new();
    }
    let avg_units = agg.values().map(|v| v.1).sum::<i64>() / count;
    let avg_unit_margin = agg.values().map(|v| (v.2 - v.3) / v.1.max(1)).sum::<i64>() / count;

    let mut out: Vec<MenuEngineeringItem> = agg
        .into_iter()
        .map(|(product_id, (product_name, units, rev, cogs))| {
            let margin = rev - cogs;
            let unit_margin = margin / units.max(1);
            let quadrant = match (units >= avg_units, unit_margin >= avg_unit_margin) {
                (true, true) => MenuQuadrant::Star,
                (true, false) => MenuQuadrant::Plowhorse,
                (false, true) => MenuQuadrant::Puzzle,
                (false, false) => MenuQuadrant::Dog,
            };
            MenuEngineeringItem {
                product_id,
                product_name,
                units_sold: units,
                total_net_revenue: Cents::new(rev),
                total_cogs: Cents::new(cogs),
                total_margin: Cents::new(margin),
                unit_margin: Cents::new(unit_margin),
                quadrant,
            }
        })
        .collect();
    out.sort_by(|a, b| a.product_name.cmp(&b.product_name));
    out
}

/// Generates and verifies a daily Z-Report for `business_date`.
pub async fn generate_z_report(
    db: &DatabaseConnection,
    business_date: &str,
) -> Result<ZReportSummary, ReportError> {
    let day_orders = orders::Entity::find()
        .filter(orders::Column::BusinessDate.eq(business_date))
        .all(db)
        .await?;

    let (gross, discount, adj, refunded, net, tax, tips, order_ids) =
        summarize_orders(business_date, &day_orders)?;
    let tender_breakdown = load_tender_breakdown(db, &order_ids).await?;
    let (expected_cash, counted_cash) = load_session_cash_totals(db, business_date).await?;

    Ok(ZReportSummary {
        business_date: business_date.to_string(),
        valid_order_count: day_orders.len() as i64,
        gross_sales: Cents::new(gross),
        discount_total: Cents::new(discount),
        adjustment_total: Cents::new(adj),
        refunded_total: Cents::new(refunded),
        net_sales: Cents::new(net),
        tax_collected: Cents::new(tax),
        tips_collected: Cents::new(tips),
        tender_breakdown,
        expected_drawer_cash: Cents::new(expected_cash),
        counted_drawer_cash: Cents::new(counted_cash),
        cash_variance: Cents::new(counted_cash - expected_cash),
    })
}

#[allow(clippy::type_complexity)]
fn summarize_orders(
    business_date: &str,
    day_orders: &[orders::Model],
) -> Result<(i64, i64, i64, i64, i64, i64, i64, Vec<String>), ReportError> {
    let (mut gross, mut discount, mut adj, mut refunded, mut net, mut tax, mut tips) =
        (0, 0, 0, 0, 0, 0, 0);
    let mut ids = Vec::with_capacity(day_orders.len());
    for o in day_orders {
        ids.push(o.id.clone());
        gross += o.gross_amount_cents;
        discount += o.discount_amount_cents;
        adj += o.adjustment_amount_cents;
        refunded += o.refunded_amount_cents;
        net += o.net_amount_cents;
        tax += o.tax_amount_cents;
        tips += o.tip_amount_cents;
    }
    if net != gross - discount + adj - refunded {
        return Err(ReportError::LedgerIdentityMismatch {
            business_date: business_date.to_string(),
            net,
            gross,
            discount,
            adjustment: adj,
            refunded,
        });
    }
    Ok((gross, discount, adj, refunded, net, tax, tips, ids))
}

async fn load_tender_breakdown(
    db: &DatabaseConnection,
    order_ids: &[String],
) -> Result<BTreeMap<String, Cents>, ReportError> {
    let mut map = BTreeMap::new();
    if order_ids.is_empty() {
        return Ok(map);
    }
    let payments = order_payments::Entity::find()
        .filter(order_payments::Column::OrderId.is_in(order_ids.to_vec()))
        .all(db)
        .await?;
    for p in payments {
        let entry = map.entry(p.payment_method).or_insert(Cents::ZERO);
        *entry = *entry + Cents::new(p.amount_cents - p.rounding_adjustment_cents);
    }
    Ok(map)
}

async fn load_session_cash_totals(
    db: &DatabaseConnection,
    business_date: &str,
) -> Result<(i64, i64), ReportError> {
    let sessions = pos_sessions::Entity::find()
        .filter(pos_sessions::Column::BusinessDate.eq(business_date))
        .all(db)
        .await?;
    let expected = sessions.iter().map(|s| s.expected_cash_cents).sum();
    let counted = sessions
        .iter()
        .map(|s| s.counted_cash_cents.unwrap_or(s.expected_cash_cents))
        .sum();
    Ok((expected, counted))
}

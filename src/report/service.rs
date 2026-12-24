use super::error::ReportError;
use super::models::{
    HourlyBucketDto, HourlySalesResponse, MenuEngineeringItem, MenuEngineeringResponse,
    MenuQuadrant, ZReportVerification,
};
use crate::entities::{
    cash_drawer_movements, gift_card_ledger, order_items, order_payments, orders, pos_sessions,
    products,
};
use crate::shared::{resolve_business_date, Cents};
use chrono::{DateTime, Timelike, Utc};
use chrono_tz::Tz;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter, Statement,
};
use std::collections::HashMap;

pub async fn build_hourly_sales_buckets(
    db: &DatabaseConnection,
    business_date: &str,
    timezone_str: &str,
) -> Result<HourlySalesResponse, ReportError> {
    let tz: Tz = timezone_str
        .parse()
        .map_err(|_| ReportError::InvalidTimezone(timezone_str.to_string()))?;

    let day_orders = orders::Entity::find()
        .filter(orders::Column::BusinessDate.eq(business_date))
        .filter(orders::Column::Status.ne("VOIDED"))
        .all(db)
        .await?;

    let mut counts = [0i64; 24];
    let mut nets = [0i64; 24];
    let mut taxes = [0i64; 24];

    for ord in day_orders {
        let utc_dt = DateTime::parse_from_rfc3339(&ord.paid_at)
            .map_err(|_| ReportError::InvalidTimestamp {
                order_id: ord.id.clone(),
                raw: ord.paid_at.clone(),
            })?
            .with_timezone(&Utc);
        let hour = utc_dt.with_timezone(&tz).hour() as usize;
        counts[hour] += 1;
        nets[hour] += ord.net_total - ord.refunded_total;
        taxes[hour] += ord.tax_total;
    }

    let buckets = (0..24)
        .map(|h| HourlyBucketDto {
            hour: h as u32,
            order_count: counts[h],
            net_sales: Cents(nets[h]),
            tax_total: Cents(taxes[h]),
        })
        .collect();

    Ok(HourlySalesResponse {
        business_date: business_date.to_string(),
        timezone: timezone_str.to_string(),
        buckets,
    })
}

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
        return Ok(MenuEngineeringResponse {
            business_date: business_date.to_string(),
            average_popularity_threshold: 0,
            average_margin_threshold: Cents(0),
            items: Vec::new(),
        });
    }

    let items = order_items::Entity::find()
        .filter(order_items::Column::OrderId.is_in(order_ids))
        .all(db)
        .await?;
    let all_products = products::Entity::find().all(db).await?;
    let cost_map: HashMap<String, i64> = all_products
        .into_iter()
        .map(|p| (p.id, p.unit_cost))
        .collect();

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

    let count = agg.len() as i64;
    if count == 0 {
        return Ok(MenuEngineeringResponse {
            business_date: business_date.to_string(),
            average_popularity_threshold: 0,
            average_margin_threshold: Cents(0),
            items: Vec::new(),
        });
    }

    let total_qty: i64 = agg.values().map(|(_, q, _)| *q).sum();
    let total_cm: i64 = agg.values().map(|(_, _, m)| *m).sum();
    let avg_qty = total_qty / count;
    let avg_unit_cm = total_cm / total_qty.max(1);

    let mut matrix: Vec<MenuEngineeringItem> = agg
        .into_iter()
        .map(|(product_id, (product_name, quantity_sold, contribution_margin))| {
            let unit_margin = contribution_margin / quantity_sold.max(1);
            let high_pop = quantity_sold >= avg_qty;
            let high_margin = unit_margin >= avg_unit_cm;
            let quadrant = match (high_pop, high_margin) {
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

    Ok(MenuEngineeringResponse {
        business_date: business_date.to_string(),
        average_popularity_threshold: avg_qty,
        average_margin_threshold: Cents(avg_unit_cm),
        items: matrix,
    })
}

pub async fn build_z_report_verification(
    db: &DatabaseConnection,
    session_id: &str,
    timezone_str: &str,
    cutoff_time_str: &str,
) -> Result<ZReportVerification, ReportError> {
    let sess = pos_sessions::Entity::find_by_id(session_id)
        .one(db)
        .await?
        .ok_or_else(|| ReportError::SessionNotFound(session_id.to_string()))?;

    let backend = db.get_database_backend();
    let order_sql = "SELECT COALESCE(SUM(gross_total), 0) AS gross_sum, \
                     COALESCE(SUM(discount_total), 0) AS disc_sum, \
                     COALESCE(SUM(tax_total), 0) AS tax_sum, \
                     COALESCE(SUM(net_total - refunded_total), 0) AS net_sum \
                     FROM orders WHERE session_id = $1 AND status != 'VOIDED'";
    let order_row = db
        .query_one(Statement::from_sql_and_values(
            backend,
            order_sql,
            [session_id.into()],
        ))
        .await?
        .unwrap();
    let gross_sales: i64 = order_row.try_get("", "gross_sum")?;
    let discount_total: i64 = order_row.try_get("", "disc_sum")?;
    let tax_total: i64 = order_row.try_get("", "tax_sum")?;
    let net_sales: i64 = order_row.try_get("", "net_sum")?;

    let cash_sql = "SELECT COALESCE(SUM(op.amount), 0) AS cash_sum \
                    FROM order_payments op INNER JOIN orders o ON op.order_id = o.id \
                    WHERE o.session_id = $1 AND o.status != 'VOIDED' AND op.payment_method = 'CASH'";
    let cash_row = db
        .query_one(Statement::from_sql_and_values(
            backend,
            cash_sql,
            [session_id.into()],
        ))
        .await?
        .unwrap();
    let cash_sales_net: i64 = cash_row.try_get("", "cash_sum")?;

    let movements = cash_drawer_movements::Entity::find()
        .filter(cash_drawer_movements::Column::SessionId.eq(session_id))
        .all(db)
        .await?;
    let drawer_net: i64 = movements
        .into_iter()
        .map(|m| match m.movement_type.as_str() {
            "PAID_IN" => m.amount,
            "PAID_OUT" | "SAFE_DROP" | "CASH_REFUND" => -m.amount,
            _ => 0,
        })
        .sum();

    let gc_issues = gift_card_ledger::Entity::find()
        .filter(gift_card_ledger::Column::EntryType.eq("ISSUE"))
        .all(db)
        .await?;
    let mut gc_deferred = 0i64;
    for entry in gc_issues {
        if let Ok(dt) = DateTime::parse_from_rfc3339(&entry.created_at) {
            if let Ok(bdate) =
                resolve_business_date(dt.with_timezone(&Utc), timezone_str, cutoff_time_str)
            {
                if bdate == sess.business_date {
                    gc_deferred += entry.delta_amount;
                }
            }
        }
    }

    let expected_cash = sess.opening_float + cash_sales_net + drawer_net;
    Ok(ZReportVerification {
        session_id: sess.id,
        business_date: sess.business_date,
        gross_sales: Cents(gross_sales),
        discount_total: Cents(discount_total),
        net_sales: Cents(net_sales),
        tax_total: Cents(tax_total),
        gift_card_deferred_liability: Cents(gc_deferred),
        expected_cash: Cents(expected_cash),
        actual_cash: sess.actual_cash.map(Cents),
        cash_variance: sess.cash_variance.map(Cents),
    })
}

#[allow(dead_code)]
fn _touch_payments(_: Option<order_payments::Model>) {}

use super::error::ReportError;
use super::models::{HourlyBucketDto, HourlySalesResponse, ZReportVerification};
use crate::entities::{cash_drawer_movements, gift_card_ledger, orders, pos_sessions};
use crate::shared::{resolve_business_date, Cents};
use chrono::{DateTime, Timelike, Utc};
use chrono_tz::Tz;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter, Statement,
};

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

    let (gross_sales, discount_total, tax_total, net_sales) =
        query_session_order_sums(db, session_id).await?;
    let cash_sales_net = query_session_cash_sum(db, session_id).await?;
    let drawer_net = query_drawer_movements_net(db, session_id).await?;
    let gc_deferred =
        query_gift_card_deferred(db, &sess.business_date, timezone_str, cutoff_time_str).await?;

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

async fn query_session_order_sums<C: ConnectionTrait>(
    conn: &C,
    session_id: &str,
) -> Result<(i64, i64, i64, i64), ReportError> {
    let sql = "SELECT COALESCE(SUM(gross_total), 0) AS gross_sum, \
               COALESCE(SUM(discount_total), 0) AS disc_sum, \
               COALESCE(SUM(tax_total), 0) AS tax_sum, \
               COALESCE(SUM(net_total - refunded_total), 0) AS net_sum \
               FROM orders WHERE session_id = $1 AND status != 'VOIDED'";
    let row = conn
        .query_one(Statement::from_sql_and_values(
            conn.get_database_backend(),
            sql,
            [session_id.into()],
        ))
        .await?
        .unwrap();
    Ok((
        row.try_get("", "gross_sum")?,
        row.try_get("", "disc_sum")?,
        row.try_get("", "tax_sum")?,
        row.try_get("", "net_sum")?,
    ))
}

async fn query_session_cash_sum<C: ConnectionTrait>(
    conn: &C,
    session_id: &str,
) -> Result<i64, ReportError> {
    let sql = "SELECT COALESCE(SUM(op.amount), 0) AS cash_sum \
               FROM order_payments op INNER JOIN orders o ON op.order_id = o.id \
               WHERE o.session_id = $1 AND o.status != 'VOIDED' AND op.payment_method = 'CASH'";
    let row = conn
        .query_one(Statement::from_sql_and_values(
            conn.get_database_backend(),
            sql,
            [session_id.into()],
        ))
        .await?
        .unwrap();
    Ok(row.try_get("", "cash_sum")?)
}

async fn query_drawer_movements_net<C: ConnectionTrait>(
    conn: &C,
    session_id: &str,
) -> Result<i64, ReportError> {
    let movements = cash_drawer_movements::Entity::find()
        .filter(cash_drawer_movements::Column::SessionId.eq(session_id))
        .all(conn)
        .await?;
    Ok(movements
        .into_iter()
        .map(|m| match m.movement_type.as_str() {
            "PAID_IN" => m.amount,
            "PAID_OUT" | "SAFE_DROP" | "CASH_REFUND" => -m.amount,
            _ => 0,
        })
        .sum())
}

async fn query_gift_card_deferred<C: ConnectionTrait>(
    conn: &C,
    business_date: &str,
    timezone_str: &str,
    cutoff_time_str: &str,
) -> Result<i64, ReportError> {
    let gc_issues = gift_card_ledger::Entity::find()
        .filter(gift_card_ledger::Column::EntryType.eq("ISSUE"))
        .all(conn)
        .await?;
    let mut gc_deferred = 0i64;
    for entry in gc_issues {
        if let Ok(dt) = DateTime::parse_from_rfc3339(&entry.created_at) {
            if let Ok(bdate) =
                resolve_business_date(dt.with_timezone(&Utc), timezone_str, cutoff_time_str)
            {
                if bdate == business_date {
                    gc_deferred += entry.delta_amount;
                }
            }
        }
    }
    Ok(gc_deferred)
}

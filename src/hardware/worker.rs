use super::{
    error::HardwareError,
    escpos::{render_prep_tickets, DeploymentMode, PrepTicketPlan},
    traits::Printer,
};
use crate::entities::{order_items, orders, print_jobs, store_settings};
use chrono::Utc;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter,
    Set, TransactionTrait,
};
use serde_json::json;
use uuid::Uuid;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RetryWorkerStats {
    pub attempted: u64,
    pub printed: u64,
    pub failed: u64,
}

/// Atomically claims unprinted `FIRED` item deltas (`printed_quantity = quantity`),
/// enqueues `print_jobs` rows, and attempts immediate printer dispatch (falling back to
/// `FAILED` in `print_jobs` on offline printer faults without rolling back the order).
pub async fn dispatch_incremental_prep_tickets(
    db: &DatabaseConnection,
    printer: &dyn Printer,
    order_id: &str,
) -> Result<Vec<print_jobs::Model>, HardwareError> {
    let txn = db.begin().await?;
    let order = orders::Entity::find_by_id(order_id.to_string())
        .one(&txn)
        .await?
        .ok_or_else(|| HardwareError::OrderNotFound(order_id.to_string()))?;

    let items = order_items::Entity::find()
        .filter(order_items::Column::OrderId.eq(order_id))
        .all(&txn)
        .await?;

    let mode = store_settings::Entity::find()
        .one(&txn)
        .await?
        .map_or(DeploymentMode::MultiStation, |s| {
            DeploymentMode::from_db_str(&s.deployment_mode)
        });

    let plans = render_prep_tickets(&order, &items, mode);
    if plans.is_empty() {
        txn.commit().await?;
        return Ok(Vec::new());
    }

    mark_items_printed(&txn, &items).await?;
    let jobs = enqueue_plan_jobs(&txn, order_id, &plans).await?;
    txn.commit().await?;

    let mut finalized = Vec::with_capacity(jobs.len());
    for job in jobs {
        finalized.push(attempt_single_print_job(db, printer, job).await?);
    }
    Ok(finalized)
}

/// Retries all `PENDING` or `FAILED` jobs in the `print_jobs` compensation queue.
pub async fn retry_pending_print_jobs(
    db: &DatabaseConnection,
    printer: &dyn Printer,
    max_retries: i64,
) -> Result<RetryWorkerStats, HardwareError> {
    let pending = print_jobs::Entity::find()
        .filter(print_jobs::Column::Status.is_in(["PENDING", "FAILED"]))
        .filter(print_jobs::Column::RetryCount.lt(max_retries))
        .all(db)
        .await?;

    let mut stats = RetryWorkerStats::default();
    for job in pending {
        stats.attempted += 1;
        let updated = attempt_single_print_job(db, printer, job).await?;
        if updated.status == "PRINTED" {
            stats.printed += 1;
        } else {
            stats.failed += 1;
        }
    }
    Ok(stats)
}

async fn mark_items_printed<C: ConnectionTrait>(
    conn: &C,
    items: &[order_items::Model],
) -> Result<(), HardwareError> {
    for item in items {
        if item.fire_status == "FIRED" && item.printed_quantity < item.quantity {
            let full_qty = item.quantity;
            let mut active: order_items::ActiveModel = item.clone().into();
            active.printed_quantity = Set(full_qty);
            active.update(conn).await?;
        }
    }
    Ok(())
}

async fn enqueue_plan_jobs<C: ConnectionTrait>(
    conn: &C,
    order_id: &str,
    plans: &[PrepTicketPlan],
) -> Result<Vec<print_jobs::Model>, HardwareError> {
    let now = Utc::now().to_rfc3339();
    let mut created = Vec::with_capacity(plans.len());
    for plan in plans {
        let job = print_jobs::ActiveModel {
            id: Set(Uuid::now_v7().to_string()),
            order_id: Set(Some(order_id.to_string())),
            job_type: Set("PREP_TICKET".to_string()),
            station: Set(plan.target_station.clone()),
            payload_json: Set(json!({ "text": plan.payload }).to_string()),
            status: Set("PENDING".to_string()),
            retry_count: Set(0),
            last_error: Set(None),
            created_at: Set(now.clone()),
        }
        .insert(conn)
        .await?;
        created.push(job);
    }
    Ok(created)
}

async fn attempt_single_print_job(
    db: &DatabaseConnection,
    printer: &dyn Printer,
    job: print_jobs::Model,
) -> Result<print_jobs::Model, HardwareError> {
    let text = serde_json::from_str::<serde_json::Value>(&job.payload_json)
        .ok()
        .and_then(|v| v.get("text").and_then(|t| t.as_str()).map(str::to_string))
        .unwrap_or_else(|| job.payload_json.clone());

    let next_retry = job.retry_count + 1;
    let station = job.station.clone();
    let mut active: print_jobs::ActiveModel = job.into();
    match printer.print_ticket(&station, &text).await {
        Ok(()) => {
            active.status = Set("PRINTED".to_string());
            active.last_error = Set(None);
        }
        Err(err) => {
            active.status = Set("FAILED".to_string());
            active.retry_count = Set(next_retry);
            active.last_error = Set(Some(err.to_string()));
        }
    }
    Ok(active.update(db).await?)
}

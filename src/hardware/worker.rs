use super::error::HardwareError;
use super::escpos::render_station_tickets;
use super::traits::Printer;
use crate::entities::{order_items, orders, print_jobs, store_config};
use chrono::Utc;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, Set,
    TransactionTrait,
};
use std::collections::BTreeMap;
use uuid::Uuid;

const MAX_PRINT_RETRIES: i64 = 3;

pub async fn dispatch_incremental_prep_tickets(
    db: &DatabaseConnection,
    printer: &dyn Printer,
    order_id: &str,
) -> Result<Vec<String>, HardwareError> {
    let txn = db.begin().await?;
    let ord = orders::Entity::find_by_id(order_id)
        .one(&txn)
        .await?
        .ok_or_else(|| HardwareError::OrderNotFound(order_id.to_string()))?;
    let cfg = store_config::Entity::find_by_id(1)
        .one(&txn)
        .await?
        .ok_or(HardwareError::StoreConfigMissing)?;
    let items = order_items::Entity::find()
        .filter(order_items::Column::OrderId.eq(order_id))
        .all(&txn)
        .await?;

    let tickets = render_station_tickets(&ord, &items, &cfg.station_mode);
    if tickets.is_empty() {
        txn.commit().await?;
        return Ok(Vec::new());
    }

    let mut delta_by_item: BTreeMap<String, i64> = BTreeMap::new();
    for t in &tickets {
        for (item_id, qty) in &t.item_deltas {
            *delta_by_item.entry(item_id.clone()).or_insert(0) += qty;
        }
    }
    for it in items {
        if let Some(d) = delta_by_item.get(&it.id) {
            let next_printed = it.printed_quantity + d;
            let mut active: order_items::ActiveModel = it.into();
            active.printed_quantity = Set(next_printed);
            active.update(&txn).await?;
        }
    }

    let now = Utc::now().to_rfc3339();
    let mut job_ids = Vec::new();
    for t in tickets {
        let job_id = Uuid::new_v4().to_string();
        let (status, retry_count, last_error) = match printer.print_ticket(&t.payload).await {
            Ok(()) => ("SENT".to_string(), 0, None),
            Err(err) => ("FAILED".to_string(), 1, Some(err.to_string())),
        };
        print_jobs::ActiveModel {
            id: Set(job_id.clone()),
            order_id: Set(order_id.to_string()),
            station: Set(t.station),
            payload_escpos: Set(t.payload),
            status: Set(status),
            retry_count: Set(retry_count),
            last_error: Set(last_error),
            created_at: Set(now.clone()),
        }
        .insert(&txn)
        .await?;
        job_ids.push(job_id);
    }

    txn.commit().await?;
    Ok(job_ids)
}

pub async fn retry_pending_print_jobs(
    db: &DatabaseConnection,
    printer: &dyn Printer,
) -> Result<usize, HardwareError> {
    let jobs = print_jobs::Entity::find()
        .filter(print_jobs::Column::Status.is_in(["PENDING", "FAILED"]))
        .filter(print_jobs::Column::RetryCount.lt(MAX_PRINT_RETRIES))
        .all(db)
        .await?;

    let mut succeeded = 0usize;
    for job in jobs {
        let attempts = job.retry_count + 1;
        match printer.print_ticket(&job.payload_escpos).await {
            Ok(()) => {
                let mut active: print_jobs::ActiveModel = job.into();
                active.status = Set("SENT".to_string());
                active.retry_count = Set(attempts);
                active.last_error = Set(None);
                active.update(db).await?;
                succeeded += 1;
            }
            Err(err) => {
                let next_status = if attempts >= MAX_PRINT_RETRIES {
                    "DEAD_LETTER"
                } else {
                    "FAILED"
                };
                let mut active: print_jobs::ActiveModel = job.into();
                active.status = Set(next_status.to_string());
                active.retry_count = Set(attempts);
                active.last_error = Set(Some(err.to_string()));
                active.update(db).await?;
            }
        }
    }
    Ok(succeeded)
}

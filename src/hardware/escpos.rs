//! ESC/POS prep-ticket planner supporting:
//! 1. `HELD` course isolation (never prints items whose `fire_status == "HELD"`).
//! 2. Incremental `printed_quantity` delta printing (`delta = quantity - printed_quantity`).
//! 3. `SINGLE_STATION` merged partitioned tickets vs. `MULTI_STATION` per-station tickets.

use crate::entities::{order_items, orders};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeploymentMode {
    SingleStation,
    MultiStation,
}

impl DeploymentMode {
    pub fn from_db_str(raw: &str) -> Self {
        if raw == "SINGLE_STATION" {
            Self::SingleStation
        } else {
            Self::MultiStation
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketLine {
    pub item_id: String,
    pub station: String,
    pub delta_qty: i64,
    pub product_name: String,
    pub dining_option: String,
    pub allergy_alert: Option<String>,
    pub kitchen_note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrepTicketPlan {
    pub target_station: String,
    pub payload: String,
    pub lines: Vec<TicketLine>,
}

/// Builds incremental ESC/POS prep tickets for unprinted `FIRED` items on `order`.
pub fn render_prep_tickets(
    order: &orders::Model,
    items: &[order_items::Model],
    mode: DeploymentMode,
) -> Vec<PrepTicketPlan> {
    let mut by_station: BTreeMap<String, Vec<TicketLine>> = BTreeMap::new();

    for item in items {
        let delta = item.quantity - item.printed_quantity;
        if item.fire_status != "FIRED" || delta <= 0 {
            continue;
        }
        by_station
            .entry(item.effective_prep_station.clone())
            .or_default()
            .push(TicketLine {
                item_id: item.id.clone(),
                station: item.effective_prep_station.clone(),
                delta_qty: delta,
                product_name: item.product_name_snapshot.clone(),
                dining_option: item.dining_option.clone(),
                allergy_alert: item.allergy_alert.clone(),
                kitchen_note: item.kitchen_note.clone(),
            });
    }

    if by_station.is_empty() {
        return Vec::new();
    }

    match mode {
        DeploymentMode::SingleStation => vec![build_merged_single_station_ticket(order, by_station)],
        DeploymentMode::MultiStation => by_station
            .into_iter()
            .map(|(station, lines)| build_station_ticket(order, &station, lines))
            .collect(),
    }
}

fn build_merged_single_station_ticket(
    order: &orders::Model,
    by_station: BTreeMap<String, Vec<TicketLine>>,
) -> PrepTicketPlan {
    let mut out = format!(
        "=== ORDER #{} ({}) [SINGLE_STATION] ===\n",
        order.order_no, order.service_type
    );
    let mut all_lines = Vec::new();
    for (station, lines) in by_station {
        out.push_str(&format!("--- [{station} PARTITION] ---\n"));
        for line in &lines {
            append_formatted_line(&mut out, line);
        }
        all_lines.extend(lines);
    }
    PrepTicketPlan {
        target_station: "COMBINED".to_string(),
        payload: out,
        lines: all_lines,
    }
}

fn build_station_ticket(
    order: &orders::Model,
    station: &str,
    lines: Vec<TicketLine>,
) -> PrepTicketPlan {
    let mut out = format!(
        "=== ORDER #{} ({}) [{station}] ===\n",
        order.order_no, order.service_type
    );
    for line in &lines {
        append_formatted_line(&mut out, line);
    }
    PrepTicketPlan {
        target_station: station.to_string(),
        payload: out,
        lines,
    }
}

fn append_formatted_line(buf: &mut String, line: &TicketLine) {
    buf.push_str(&format!(
        "{}x {} [{}]\n",
        line.delta_qty, line.product_name, line.dining_option
    ));
    if let Some(allergy) = &line.allergy_alert {
        buf.push_str(&format!("  !! ALLERGY: {allergy} !!\n"));
    }
    if let Some(note) = &line.kitchen_note {
        buf.push_str(&format!("  NOTE: {note}\n"));
    }
}

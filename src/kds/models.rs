use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StationQueueItem {
    pub item_id: String,
    pub product_name: String,
    pub dining_option: String,
    pub course_no: i64,
    pub fire_status: String,
    pub quantity: i64,
    pub prepared_quantity: i64,
    pub allergy_alert: Option<String>,
    pub kitchen_note: Option<String>,
    pub modifiers_snapshot_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StationTicketGroup {
    pub order_id: String,
    pub order_no: i64,
    pub service_type: String,
    pub table_number: Option<String>,
    pub fulfillment_status: String,
    pub paid_at: String,
    pub items: Vec<StationQueueItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BumpItemResult {
    pub item_id: String,
    pub prepared_quantity: i64,
    pub quantity: i64,
    pub order_completed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FireCourseResult {
    pub order_id: String,
    pub course_no: i64,
    pub fired_item_count: u64,
}

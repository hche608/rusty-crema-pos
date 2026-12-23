use crate::{
    catalog::CatalogError, hardware::HardwareError, kds::KdsError, loyalty::LoyaltyError,
    operations::OperationsError, order::OrderError, report::ReportError, session::SessionError,
};
use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
}

impl ApiError {
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self { status, code, message: message.into() }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = Json(json!({ "error": { "code": self.code, "message": self.message } }));
        (self.status, body).into_response()
    }
}

impl From<SessionError> for ApiError {
    fn from(err: SessionError) -> Self {
        let (status, code) = match &err {
            SessionError::SessionNotFound(_) => (StatusCode::NOT_FOUND, "SESSION_NOT_FOUND"),
            SessionError::SessionAlreadyOpen(_)
            | SessionError::SessionAlreadyClosed(_)
            | SessionError::InProgressOrdersBlockClose { .. } => (StatusCode::CONFLICT, "SESSION_CONFLICT"),
            SessionError::StoreNotConfigured
            | SessionError::InvalidBusinessDate(_)
            | SessionError::InvalidDrawerAmount => (StatusCode::UNPROCESSABLE_ENTITY, "SESSION_INVALID"),
            SessionError::Database(_) => (StatusCode::INTERNAL_SERVER_ERROR, "DB_ERROR"),
        };
        Self::new(status, code, err.to_string())
    }
}

impl From<CatalogError> for ApiError {
    fn from(err: CatalogError) -> Self {
        let (status, code) = match &err {
            CatalogError::ProductNotFound(_)
            | CatalogError::ModifierGroupNotFound(_)
            | CatalogError::BarcodeNotFound(_) => (StatusCode::NOT_FOUND, "CATALOG_NOT_FOUND"),
            CatalogError::InsufficientDailyStock { .. } => (StatusCode::CONFLICT, "INSUFFICIENT_STOCK"),
            CatalogError::ModifierDeadEnd { .. } | CatalogError::InvalidGroupBounds { .. } => {
                (StatusCode::UNPROCESSABLE_ENTITY, "CATALOG_VALIDATION")
            }
            CatalogError::Database(_) => (StatusCode::INTERNAL_SERVER_ERROR, "DB_ERROR"),
        };
        Self::new(status, code, err.to_string())
    }
}

impl From<OrderError> for ApiError {
    fn from(err: OrderError) -> Self {
        let (status, code) = match &err {
            OrderError::ParkedCartNotFound(_)
            | OrderError::OrderNotFound(_)
            | OrderError::OrderItemNotFound(_) => (StatusCode::NOT_FOUND, "ORDER_NOT_FOUND"),
            OrderError::ParkedCartVersionConflict(_)
            | OrderError::SessionNotOpen(_)
            | OrderError::OrderEditAfterPreparation(_) => (StatusCode::CONFLICT, "ORDER_CONFLICT"),
            OrderError::NegativeOrderEditDelta
            | OrderError::PaymentMismatch { .. }
            | OrderError::RefundExceedsBalance { .. }
            | OrderError::Validation(_) => (StatusCode::UNPROCESSABLE_ENTITY, "ORDER_INVALID"),
            OrderError::Database(_) => (StatusCode::INTERNAL_SERVER_ERROR, "DB_ERROR"),
        };
        Self::new(status, code, err.to_string())
    }
}

impl From<KdsError> for ApiError {
    fn from(err: KdsError) -> Self {
        let (status, code) = match &err {
            KdsError::OrderNotFound(_) | KdsError::OrderItemNotFound(_) => (StatusCode::NOT_FOUND, "KDS_NOT_FOUND"),
            KdsError::ItemStillHeld(_) => (StatusCode::CONFLICT, "KDS_ITEM_HELD"),
            KdsError::InvalidBumpQuantity { .. } => (StatusCode::UNPROCESSABLE_ENTITY, "KDS_INVALID_BUMP"),
            KdsError::Database(_) => (StatusCode::INTERNAL_SERVER_ERROR, "DB_ERROR"),
        };
        Self::new(status, code, err.to_string())
    }
}

impl From<HardwareError> for ApiError {
    fn from(err: HardwareError) -> Self {
        let (status, code) = match &err {
            HardwareError::OrderNotFound(_) => (StatusCode::NOT_FOUND, "HW_ORDER_NOT_FOUND"),
            HardwareError::PrinterOffline(_)
            | HardwareError::DrawerFault(_)
            | HardwareError::TerminalFault(_) => (StatusCode::BAD_GATEWAY, "HW_DEVICE_FAULT"),
            HardwareError::Database(_) => (StatusCode::INTERNAL_SERVER_ERROR, "DB_ERROR"),
        };
        Self::new(status, code, err.to_string())
    }
}

impl From<ReportError> for ApiError {
    fn from(err: ReportError) -> Self {
        let (status, code) = match &err {
            ReportError::InvalidTimezone(_) | ReportError::InvalidOrderTimestamp { .. } => {
                (StatusCode::UNPROCESSABLE_ENTITY, "REPORT_INVALID_INPUT")
            }
            ReportError::LedgerIdentityMismatch { .. } => (StatusCode::CONFLICT, "REPORT_LEDGER_MISMATCH"),
            ReportError::Database(_) => (StatusCode::INTERNAL_SERVER_ERROR, "DB_ERROR"),
        };
        Self::new(status, code, err.to_string())
    }
}

impl From<LoyaltyError> for ApiError {
    fn from(err: LoyaltyError) -> Self {
        let (status, code) = match &err {
            LoyaltyError::GiftCardNotFound(_) | LoyaltyError::CustomerNotFound(_) => {
                (StatusCode::NOT_FOUND, "LOYALTY_NOT_FOUND")
            }
            LoyaltyError::GiftCardAlreadyExists(_)
            | LoyaltyError::GiftCardInactive(_, _)
            | LoyaltyError::InsufficientGiftCardBalance { .. }
            | LoyaltyError::InsufficientStamps { .. } => (StatusCode::CONFLICT, "LOYALTY_CONFLICT"),
            LoyaltyError::Validation(_) => (StatusCode::UNPROCESSABLE_ENTITY, "LOYALTY_INVALID"),
            LoyaltyError::Database(_) => (StatusCode::INTERNAL_SERVER_ERROR, "DB_ERROR"),
        };
        Self::new(status, code, err.to_string())
    }
}

impl From<OperationsError> for ApiError {
    fn from(err: OperationsError) -> Self {
        let (status, code) = match &err {
            OperationsError::InvalidPin => (StatusCode::UNAUTHORIZED, "OPS_INVALID_PIN"),
            OperationsError::StaffNotFound(_) | OperationsError::InventoryItemNotFound(_) => {
                (StatusCode::NOT_FOUND, "OPS_NOT_FOUND")
            }
            OperationsError::AlreadyClockedIn(_)
            | OperationsError::NotClockedIn(_)
            | OperationsError::InsufficientInventoryStock { .. } => {
                (StatusCode::CONFLICT, "OPS_CONFLICT")
            }
            OperationsError::Validation(_) => (StatusCode::UNPROCESSABLE_ENTITY, "OPS_INVALID"),
            OperationsError::Database(_) => (StatusCode::INTERNAL_SERVER_ERROR, "DB_ERROR"),
        };
        Self::new(status, code, err.to_string())
    }
}

use super::error::ApiError;
use super::state::AppState;
use crate::entities::staff_users;
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

#[derive(Debug, Clone)]
pub struct StaffAuth {
    pub staff_id: String,
    pub role: String,
}

#[derive(Debug, Clone)]
pub struct ManagerAuth {
    pub staff_id: String,
}

impl FromRequestParts<AppState> for StaffAuth {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let staff_id = parts
            .headers
            .get("x-staff-id")
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                ApiError::unauthorized("UNAUTHORIZED", "Missing X-Staff-Id header")
            })?;

        let user = staff_users::Entity::find_by_id(staff_id)
            .filter(staff_users::Column::IsActive.eq(true))
            .one(&state.db)
            .await
            .map_err(|e| ApiError::internal("AUTH_DB_ERROR", e.to_string()))?
            .ok_or_else(|| {
                ApiError::unauthorized("UNAUTHORIZED", "Invalid or inactive staff credentials")
            })?;

        Ok(Self {
            staff_id: user.id,
            role: user.role,
        })
    }
}

impl FromRequestParts<AppState> for ManagerAuth {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let staff = StaffAuth::from_request_parts(parts, state).await?;
        if staff.role != "MANAGER" && staff.role != "SUPERVISOR" {
            return Err(ApiError::forbidden(
                "FORBIDDEN",
                "Supervisor or Manager role required",
            ));
        }
        Ok(Self {
            staff_id: staff.staff_id,
        })
    }
}

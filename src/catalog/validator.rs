//! Dead-end prevention validator ensuring required modifier groups always retain
//! at least `min_select` un-archived, non-disabled, and non-sold-out options.

use super::error::CatalogError;
use crate::entities::{modifier_groups, modifiers};
use std::collections::HashSet;

/// Validates that a modifier group has valid selection bounds (`0 <= min_select <= max_select`)
/// and that the count of active, enabled, and in-stock modifiers is `>= min_select`.
pub fn validate_modifier_group_selection(
    group: &modifier_groups::Model,
    group_modifiers: &[modifiers::Model],
    disabled_modifier_ids_json: &str,
) -> Result<(), CatalogError> {
    if group.min_select < 0 || group.max_select < group.min_select {
        return Err(CatalogError::InvalidGroupBounds {
            min_select: group.min_select,
            max_select: group.max_select,
        });
    }

    let disabled: HashSet<String> = serde_json::from_str::<Vec<String>>(disabled_modifier_ids_json)
        .unwrap_or_default()
        .into_iter()
        .collect();

    let available = group_modifiers
        .iter()
        .filter(|m| m.archived_at.is_none() && !m.is_sold_out && !disabled.contains(&m.id))
        .count() as i64;

    if available < group.min_select {
        return Err(CatalogError::ModifierDeadEnd {
            group_name: group.name.clone(),
            min_select: group.min_select,
            available,
        });
    }

    Ok(())
}

/// Resolves the effective prep station for an item given its base station and chosen modifiers.
/// If any selected modifier specifies `override_prep_station` (e.g. warming a cabinet pastry
/// in the kitchen oven), the last override takes precedence.
pub fn resolve_effective_prep_station(
    base_station: &str,
    selected_modifiers: &[modifiers::Model],
) -> String {
    selected_modifiers
        .iter()
        .rev()
        .find_map(|m| m.override_prep_station.clone())
        .unwrap_or_else(|| base_station.to_string())
}

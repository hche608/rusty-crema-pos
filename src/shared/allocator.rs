use super::money::Cents;

/// Allocates `total_amount` proportionally across positive integer `weights` using floor division,
/// assigning any integer truncation remainder to the line with the largest weight
/// (ties broken by earliest index) so `sum(result) == total_amount`.
pub fn allocate_by_weight(total_amount: Cents, weights: &[i64]) -> Vec<Cents> {
    if weights.is_empty() {
        return Vec::new();
    }
    let total_weight: i64 = weights.iter().copied().filter(|&w| w > 0).sum();
    if total_weight <= 0 || total_amount.0 == 0 {
        return vec![Cents::ZERO; weights.len()];
    }

    let mut allocated = Vec::with_capacity(weights.len());
    let mut distributed = 0_i64;
    let mut max_idx = 0_usize;
    let mut max_weight = i64::MIN;

    for (idx, &w) in weights.iter().enumerate() {
        if w > max_weight {
            max_weight = w;
            max_idx = idx;
        }
        let share = if w > 0 { (total_amount.0 * w) / total_weight } else { 0 };
        distributed += share;
        allocated.push(Cents::new(share));
    }

    let remainder = total_amount.0 - distributed;
    allocated[max_idx] = Cents::new(allocated[max_idx].0 + remainder);
    allocated
}

/// Allocates a combo's net selling price across child items weighted by each child's standalone
/// list price (`child_list_prices`), assigning any rounding penny remainder to the highest-priced child.
pub fn allocate_combo_children(combo_net_price: Cents, child_list_prices: &[Cents]) -> Vec<Cents> {
    let weights: Vec<i64> = child_list_prices.iter().map(Cents::as_i64).collect();
    allocate_by_weight(combo_net_price, &weights)
}

/// Computes the exact incremental refund delta (`Cents`) for a line item under cumulative-ratio
/// partial refunding so multiple partial refunds never drift by rounding pennies:
/// `target_cumulative = round_half_up(line_net * new_cumulative_refunded_qty / total_qty)`
/// `delta = target_cumulative - already_refunded_cents`
pub const fn compute_cumulative_refund(
    line_net: Cents,
    total_qty: i64,
    new_cumulative_refunded_qty: i64,
    already_refunded: Cents,
) -> Cents {
    if total_qty <= 0 || new_cumulative_refunded_qty <= 0 {
        return Cents::ZERO;
    }
    let clamped_qty = if new_cumulative_refunded_qty > total_qty {
        total_qty
    } else {
        new_cumulative_refunded_qty
    };
    let numerator = line_net.0 * clamped_qty;
    let half = total_qty / 2;
    let target_cumulative = if numerator >= 0 {
        (numerator + half) / total_qty
    } else {
        (numerator - half) / total_qty
    };
    let delta = target_cumulative - already_refunded.0;
    if delta > 0 { Cents::new(delta) } else { Cents::ZERO }
}

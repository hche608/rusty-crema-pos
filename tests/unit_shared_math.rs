use chrono::{TimeZone, Utc};
use crema_pos::shared::{
    allocate_by_weight, allocate_combo_children, compute_cumulative_refund, compute_event_hash,
    resolve_business_date, Cents, TaxBps,
};

#[test]
fn allocate_by_weight_assigns_remainder_to_largest_line() {
    // $1.00 (100 cents) discount split across [550, 680, 2450] (sum = 3680)
    let shares = allocate_by_weight(Cents::new(100), &[550, 680, 2450]);
    let sum: i64 = shares.iter().map(Cents::as_i64).sum();
    assert_eq!(sum, 100);
    // Floor shares: 14, 18, 66 -> remainder 2 goes to index 2 (2450) -> 68
    assert_eq!(shares, vec![Cents::new(14), Cents::new(18), Cents::new(68)]);
}

#[test]
fn allocate_combo_children_preserves_exact_combo_selling_price() {
    // Combo sold at $11.50 (1150 cents) containing Coffee ($5.50) + Croissant ($6.80)
    let parts = allocate_combo_children(Cents::new(1150), &[Cents::new(550), Cents::new(680)]);
    assert_eq!(parts[0].as_i64() + parts[1].as_i64(), 1150);
    assert_eq!(parts, vec![Cents::new(514), Cents::new(636)]);
}

#[test]
fn cumulative_partial_refund_eliminates_multi_step_penny_drift() {
    // 3 cups totaling $10.00 (1000 cents), refunded 1 cup at a time:
    // Step 1 (1/3): round(1000 * 1 / 3) = 333 -> delta 333
    // Step 2 (2/3): round(1000 * 2 / 3) = 667 -> delta 334
    // Step 3 (3/3): round(1000 * 3 / 3) = 1000 -> delta 333 (exact sum = 1000)
    let line_net = Cents::new(1000);
    let r1 = compute_cumulative_refund(line_net, 3, 1, Cents::ZERO);
    let r2 = compute_cumulative_refund(line_net, 3, 2, r1);
    let r3 = compute_cumulative_refund(line_net, 3, 3, r1 + r2);

    assert_eq!(r1, Cents::new(333));
    assert_eq!(r2, Cents::new(334));
    assert_eq!(r3, Cents::new(333));
    assert_eq!(r1 + r2 + r3, line_net);
}

#[test]
fn tax_cutoff_and_hash_chain_primitives_are_deterministic() {
    let gst = TaxBps::new(1500).extract_inclusive_tax(Cents::new(1150));
    assert_eq!(gst, Cents::new(150));

    let dt = Utc.with_ymd_and_hms(2026, 12, 22, 13, 0, 0).unwrap();
    assert_eq!(
        resolve_business_date(dt, "Pacific/Auckland", "03:00").unwrap(),
        "2026-12-22"
    );

    let h1 = compute_event_hash("sess-1", 1, "idem-1", "ORDER_PAID", 1150, "GENESIS");
    let h2 = compute_event_hash("sess-1", 1, "idem-1", "ORDER_PAID", 1150, "GENESIS");
    assert_eq!(h1, h2);
    assert_eq!(h1.len(), 64);
}

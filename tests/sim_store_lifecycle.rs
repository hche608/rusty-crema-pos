mod common;

use common::{
    blueprint::{seed_greenfield_store, StoreBlueprint},
    harness::PosTestApp,
    shadow_ledger::ShadowLedger,
    shift_runner::{run_single_shift, ShiftKind},
};
use crema_pos::entities::orders;
use rand::{rngs::StdRng, SeedableRng};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

pub struct StoreLifecycleSimulator {
    pub app: PosTestApp,
    pub ledger: ShadowLedger,
    pub rng: StdRng,
    pub blueprint: Option<StoreBlueprint>,
    pub frozen_z_reports: Vec<(String, i64, String)>,
}

impl StoreLifecycleSimulator {
    pub async fn new(seed: u64) -> Self {
        Self {
            app: PosTestApp::new().await,
            ledger: ShadowLedger::default(),
            rng: StdRng::seed_from_u64(seed),
            blueprint: None,
            frozen_z_reports: Vec::new(),
        }
    }

    pub async fn run_30_day_lifecycle(&mut self) {
        let bp = seed_greenfield_store(&self.app.db, &mut self.ledger).await;
        self.blueprint = Some(bp.clone());

        for day in 1..=30_u8 {
            let date = format!("2026-11-{day:02}");
            let _ = run_single_shift(&self.app.db, &mut self.ledger, &mut self.rng, &bp, &date, ShiftKind::Morning).await;
            let (_, tail) = run_single_shift(&self.app.db, &mut self.ledger, &mut self.rng, &bp, &date, ShiftKind::Evening).await;
            let net = self.ledger.daily_snapshots.get(&date).map(|s| s.net_sales_cents).unwrap_or(0);
            self.frozen_z_reports.push((date, net, tail));
        }
    }
}

#[tokio::test]
async fn sim_30_day_store_lifecycle_and_shadow_reconciliation() {
    // Requirement traceability markers:
    // REQ-SIM-01 REQ-SIM-02 REQ-SIM-03
    let mut sim = StoreLifecycleSimulator::new(20_261_223).await;
    sim.run_30_day_lifecycle().await;

    assert_eq!(sim.frozen_z_reports.len(), 30);
    assert_eq!(sim.ledger.session_event_hashes.len(), 60);

    for (date, frozen_net, _) in &sim.frozen_z_reports {
        let current = sim.ledger.daily_snapshots.get(date).map(|s| s.net_sales_cents).unwrap_or(-1);
        assert_eq!(*frozen_net, current);
    }

    let db_orders = orders::Entity::find().all(&sim.app.db).await.unwrap();
    assert_eq!(db_orders.len() as i64, sim.ledger.valid_order_count);
    let db_net: i64 = db_orders.iter().map(|o| o.net_amount_cents).sum();
    assert_eq!(db_net, sim.ledger.expected_net_sales_cents());

    let day15_db: i64 = orders::Entity::find()
        .filter(orders::Column::BusinessDate.eq("2026-11-15"))
        .all(&sim.app.db)
        .await
        .unwrap()
        .iter()
        .map(|o| o.net_amount_cents)
        .sum();
    assert_eq!(day15_db, sim.ledger.daily_snapshots["2026-11-15"].net_sales_cents);

    sim.app.assert_system_invariants().await;
}

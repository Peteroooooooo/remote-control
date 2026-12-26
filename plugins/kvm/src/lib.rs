//! Latency gate for shared input. Missing samples suspend input immediately.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Default)]
pub struct Latency {
    pub active: bool,
    slow_ticks: u8,
}

impl Latency {
    pub fn sample(&mut self, rtt_ms: Option<f64>, limit: f64) -> bool {
        match rtt_ms {
            Some(ms) if ms > 0.0 && ms < limit => {
                self.active = true;
                self.slow_ticks = 0;
            }
            Some(ms) if self.active && ms > 0.0 && ms <= 2.0 * limit => {
                self.slow_ticks += 1;
                self.active = self.slow_ticks < 4;
            }
            _ => *self = Self::default(),
        }
        self.active
    }
}

#[test]
fn latency_gate_rejects_loss_and_sustained_jitter() {
    let mut gate = Latency::default();
    assert!(!gate.sample(Some(3.0), 3.0));
    assert!(gate.sample(Some(2.0), 3.0));
    for _ in 0..3 {
        assert!(gate.sample(Some(4.0), 3.0));
    }
    assert!(!gate.sample(Some(4.0), 3.0));
    assert!(gate.sample(Some(2.0), 3.0));
    assert!(!gate.sample(None, 3.0));
}

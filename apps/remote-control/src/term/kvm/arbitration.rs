//! A legacy controller cannot tell us whether it also auto-connects. Its
//! authenticated inbound session wins over our automatic dial to that peer.
//! Publish both leases independently of the highest-ranked diagnostic, since
//! the host can be a service and the controller a separate lobby process.
use super::EndpointId;
use std::{collections::BTreeSet, sync::LazyLock, time::Duration};
use tokio::sync::watch;

#[derive(Clone, Default, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct Links {
    legacy: BTreeSet<EndpointId>,
    automatic: BTreeSet<EndpointId>,
}

impl Links {
    pub(crate) fn add(&mut self, other: &Self) {
        self.legacy.extend(&other.legacy);
        self.automatic.extend(&other.automatic);
    }

    pub(crate) fn valid(&self) -> bool {
        self.legacy.len() <= 64 && self.automatic.len() <= 64
    }
}

#[derive(Default)]
struct State {
    local: Links,
    other: Links,
    generation: u64,
}

impl State {
    fn legacy(&self, id: EndpointId) -> bool {
        self.local.legacy.contains(&id) || self.other.legacy.contains(&id)
    }

    fn automatic(&self, id: EndpointId) -> bool {
        self.local.automatic.contains(&id) || self.other.automatic.contains(&id)
    }
}

static STATE: LazyLock<watch::Sender<State>> = LazyLock::new(|| watch::channel(State::default()).0);

pub(crate) fn local() -> Links {
    STATE.borrow().local.clone()
}

pub(crate) fn remote(links: Links) {
    STATE.send_modify(|state| {
        state.other = links;
        state.generation = state.generation.wrapping_add(1);
    });
}

pub(super) fn legacy(id: EndpointId) -> bool {
    STATE.borrow().legacy(id)
}

pub(super) async fn wait_legacy(id: EndpointId, present: bool) {
    let mut rx = STATE.subscribe();
    let _ = rx.wait_for(|state| state.legacy(id) == present).await;
}

// Admission allows one incoming KVM and the manager owns one automatic dial.
pub(super) enum Lease {
    Incoming(EndpointId),
    Automatic(EndpointId),
}

impl Lease {
    pub(super) fn register(self) -> Self {
        self.publish(true);
        self
    }

    fn publish(&self, active: bool) {
        STATE.send_modify(|state| {
            let (peers, id) = match self {
                Self::Incoming(id) => (&mut state.local.legacy, id),
                Self::Automatic(id) => (&mut state.local.automatic, id),
            };
            if active {
                peers.insert(*id);
            } else {
                peers.remove(id);
            }
        });
        crate::rcy::scenes::wake();
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.publish(false);
    }
}

// Ask for a fresh IPC snapshot before READY. An existing automatic session
// retains its lease until the hook, injector and clipboard have all stopped.
pub(super) async fn drained(id: EndpointId, ipc: bool) -> bool {
    let mut rx = STATE.subscribe();
    let generation = rx.borrow().generation;
    crate::rcy::scenes::wake();
    let ready =
        rx.wait_for(|state| (!ipc || state.generation != generation) && !state.automatic(id));
    if tokio::time::timeout(Duration::from_secs(3), ready)
        .await
        .is_ok()
    {
        return true;
    }
    // A missing IPC endpoint must not prevent a standalone v1 connection.
    !STATE.borrow().automatic(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn legacy_inbound_waits_for_local_teardown_and_wakes_the_dialer_on_drop() {
        let _serial = super::super::TEST_SESSIONS.lock().await;
        let id = iroh::SecretKey::generate().public();
        let other = iroh::SecretKey::generate().public();
        let outbound = Lease::Automatic(id).register();
        let inbound = Lease::Incoming(id).register();
        assert!(legacy(id) && !legacy(other));
        let wait = drained(id, false);
        tokio::pin!(wait);
        assert!(
            tokio::time::timeout(Duration::from_millis(10), &mut wait)
                .await
                .is_err()
        );
        drop(outbound);
        assert!(wait.await);
        drop(inbound);
        assert!(!legacy(id));
    }

    #[test]
    fn service_and_lobby_report_directions_independently_of_runtime_rank() {
        let id = iroh::SecretKey::generate().public();
        let mut state = State::default();
        state.local.automatic.insert(id);
        state.other.add(&Links {
            legacy: [id].into(),
            ..Links::default()
        });
        assert!(state.legacy(id) && state.automatic(id));
        assert!(state.other.valid());
        state.other = Links::default();
        assert!(!state.legacy(id) && state.automatic(id));
    }
}

//! Map host display IDs to per-device restore slots. A partial snapshot
//! must not discard a saved display that the host could not recreate.
use rc_proto::proto::{MAX_REMEMBERED_VDISPLAYS, VdisplayMemoryEntry, VdisplayMemoryEvent, VdisplaySpec};

pub fn apply_vdisplay_memory_event(
    owned: &mut Vec<VdisplayMemoryEntry>,
    remembered: &mut Vec<VdisplaySpec>,
    remember_on: bool,
    event: VdisplayMemoryEvent,
) -> bool {
    match event {
        VdisplayMemoryEvent::Snapshot(entries) => {
            for entry in entries {
                if let Some(existing) = owned.iter_mut().find(|e| e.id.eq_ignore_ascii_case(&entry.id)) {
                    *existing = entry;
                } else if owned.len() < 64 {
                    owned.push(entry);
                }
            }
            false
        }
        VdisplayMemoryEvent::Created { id, spec } => {
            if let Some(existing) = owned.iter_mut().find(|e| e.id.eq_ignore_ascii_case(&id)) {
                existing.spec = spec;
                return false;
            }
            if owned.len() >= 64 {
                return false;
            }
            // A manual retry may fill a missing remembered slot, even at the four-slot limit.
            let before = remembered.len();
            let mut saved_index = None;
            if remember_on {
                saved_index = remembered
                    .iter()
                    .enumerate()
                    .filter(|(i, s)| {
                        (s.width, s.height, s.hz) == (spec.width, spec.height, spec.hz)
                            && !owned.iter().any(|e| e.saved_index == Some(*i as u8))
                    })
                    .min_by_key(|(_, s)| s.dpi_percent != spec.dpi_percent)
                    .map(|(i, _)| i as u8);
                if saved_index.is_none() && before < MAX_REMEMBERED_VDISPLAYS {
                    saved_index = Some(before as u8);
                    remembered.push(spec);
                }
            }
            owned.push(VdisplayMemoryEntry { id, spec, saved_index });
            remembered.len() != before
        }
        VdisplayMemoryEvent::Closed { id } => {
            let Some(pos) = owned.iter().position(|e| e.id.eq_ignore_ascii_case(&id)) else {
                return false;
            };
            let removed = owned.remove(pos);
            if !remember_on {
                return false;
            }
            let Some(rm_idx) = removed.saved_index.map(usize::from).filter(|&i| i < remembered.len()) else {
                return false;
            };
            remembered.remove(rm_idx);
            for e in owned.iter_mut() {
                if let Some(si) = &mut e.saved_index
                    && usize::from(*si) > rm_idx
                {
                    *si -= 1;
                }
            }
            true
        }
    }
}

pub fn apply_toggle_remember_vdisplays(
    owned: &mut [VdisplayMemoryEntry],
    remembered: &mut Vec<VdisplaySpec>,
    next_on: bool,
) {
    if next_on {
        *remembered = owned.iter().take(MAX_REMEMBERED_VDISPLAYS).map(|e| e.spec).collect();
        for (i, e) in owned.iter_mut().enumerate() {
            e.saved_index = (i < MAX_REMEMBERED_VDISPLAYS).then_some(i as u8);
        }
    }
}

/// A recreated virtual screen may have a different id on the next dial.
/// Update the saved slot as well as the current device's per-id map.
pub fn apply_confirmed_dpi(owned: &mut [VdisplayMemoryEntry], remembered: &mut [VdisplaySpec], id: &str, dpi: u16) {
    let Some(entry) = owned.iter_mut().find(|e| e.id.eq_ignore_ascii_case(id)) else {
        return;
    };
    entry.spec.dpi_percent = dpi;
    if let Some(slot) = entry.saved_index.and_then(|i| remembered.get_mut(usize::from(i))) {
        slot.dpi_percent = dpi;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_restore_and_dpi_follow_the_owned_slot() {
        let a = VdisplaySpec {
            width: 1920,
            height: 1080,
            hz: 90,
            dpi_percent: 125,
        };
        let b = VdisplaySpec {
            width: 2560,
            height: 1440,
            hz: 120,
            dpi_percent: 175,
        };
        let mut remembered = vec![a, b];
        let mut owned = Vec::new();
        assert!(!apply_vdisplay_memory_event(
            &mut owned,
            &mut remembered,
            true,
            VdisplayMemoryEvent::Snapshot(vec![VdisplayMemoryEntry {
                id: "new-id".into(),
                spec: b,
                saved_index: Some(1)
            },])
        ));
        apply_confirmed_dpi(&mut owned, &mut remembered, "NEW-ID", 200);
        assert_eq!(remembered, [a, VdisplaySpec { dpi_percent: 200, ..b }]);
        assert!(apply_vdisplay_memory_event(
            &mut owned,
            &mut remembered,
            true,
            VdisplayMemoryEvent::Closed { id: "new-id".into() }
        ));
        assert_eq!(remembered, [a]);
        assert!(!apply_vdisplay_memory_event(
            &mut owned,
            &mut remembered,
            false,
            VdisplayMemoryEvent::Created {
                id: "temporary".into(),
                spec: b
            }
        ));
        assert_eq!(remembered, [a]);
        apply_toggle_remember_vdisplays(&mut owned, &mut remembered, true);
        assert_eq!(remembered, [b]);
        assert_eq!(owned[0].saved_index, Some(0));
    }
}

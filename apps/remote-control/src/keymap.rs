//! Physical Set-1 keys as shown to the user and resolved for an existing viewer session.
#![allow(dead_code)]

use std::collections::BTreeMap;

use crate::i18n::tr;

pub type KeyMap = BTreeMap<u16, u16>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyboardTarget { Mac, Windows, Linux }

#[derive(Clone, Copy, Debug)]
pub struct KeyCap {
    pub scan: u16,
    pub label: &'static str,
    pub row: u8,
    pub x: f32,
    pub w: f32,
}

pub const LAYOUT_COLS: f32 = 16.0;
pub const LAYOUT_ROWS: u8 = 6;

const fn cap(row: u8, x: f32, w: f32, (scan, label): (u16, &'static str)) -> KeyCap {
    KeyCap { scan, label, row, x, w }
}

const fn layout(target: KeyboardTarget) -> [KeyCap; 81] {
    let mac = matches!(target, KeyboardTarget::Mac);
    let mods = if mac {
        // mac/inject.rs interprets wire Ctrl as Command, and wire Win as Control.
        [(0xE05B, "Ctrl"), (0x38, "Opt"), (0x1D, "Cmd"), (0xE01D, "Cmd"), (0xE038, "Opt"), (0xE05C, "Ctrl")]
    } else {
        let meta = if matches!(target, KeyboardTarget::Linux) { "Super" } else { "Win" };
        [(0x1D, "Ctrl"), (0xE05B, meta), (0x38, "Alt"), (0xE038, "Alt"), (0xE05C, meta), (0xE01D, "Ctrl")]
    };
    [
        cap(0, 0.0, 1.0, (0x01, "Esc")),
        cap(0, 1.5, 1.0, (0x3B, "F1")),
        cap(0, 2.5, 1.0, (0x3C, "F2")),
        cap(0, 3.5, 1.0, (0x3D, "F3")),
        cap(0, 4.5, 1.0, (0x3E, "F4")),
        cap(0, 5.75, 1.0, (0x3F, "F5")),
        cap(0, 6.75, 1.0, (0x40, "F6")),
        cap(0, 7.75, 1.0, (0x41, "F7")),
        cap(0, 8.75, 1.0, (0x42, "F8")),
        cap(0, 10.0, 1.0, (0x43, "F9")),
        cap(0, 11.0, 1.0, (0x44, "F10")),
        cap(0, 12.0, 1.0, (0x57, "F11")),
        cap(0, 13.0, 1.0, (0x58, "F12")),
        cap(0, 15.0, 1.0, (0xE053, "Del")),

        cap(1, 0.0, 1.0, (0x29, "`")),
        cap(1, 1.0, 1.0, (0x02, "1")),
        cap(1, 2.0, 1.0, (0x03, "2")),
        cap(1, 3.0, 1.0, (0x04, "3")),
        cap(1, 4.0, 1.0, (0x05, "4")),
        cap(1, 5.0, 1.0, (0x06, "5")),
        cap(1, 6.0, 1.0, (0x07, "6")),
        cap(1, 7.0, 1.0, (0x08, "7")),
        cap(1, 8.0, 1.0, (0x09, "8")),
        cap(1, 9.0, 1.0, (0x0A, "9")),
        cap(1, 10.0, 1.0, (0x0B, "0")),
        cap(1, 11.0, 1.0, (0x0C, "-")),
        cap(1, 12.0, 1.0, (0x0D, "=")),
        cap(1, 13.0, 3.0, (0x0E, if mac { "Delete" } else { "Backspace" })),

        cap(2, 0.0, 1.5, (0x0F, "Tab")),
        cap(2, 1.5, 1.0, (0x10, "Q")),
        cap(2, 2.5, 1.0, (0x11, "W")),
        cap(2, 3.5, 1.0, (0x12, "E")),
        cap(2, 4.5, 1.0, (0x13, "R")),
        cap(2, 5.5, 1.0, (0x14, "T")),
        cap(2, 6.5, 1.0, (0x15, "Y")),
        cap(2, 7.5, 1.0, (0x16, "U")),
        cap(2, 8.5, 1.0, (0x17, "I")),
        cap(2, 9.5, 1.0, (0x18, "O")),
        cap(2, 10.5, 1.0, (0x19, "P")),
        cap(2, 11.5, 1.0, (0x1A, "[")),
        cap(2, 12.5, 1.0, (0x1B, "]")),
        cap(2, 13.5, 1.5, (0x2B, "\\")),
        cap(2, 15.0, 1.0, (0xE047, "Home")),

        cap(3, 0.0, 1.75, (0x3A, "Caps")),
        cap(3, 1.75, 1.0, (0x1E, "A")),
        cap(3, 2.75, 1.0, (0x1F, "S")),
        cap(3, 3.75, 1.0, (0x20, "D")),
        cap(3, 4.75, 1.0, (0x21, "F")),
        cap(3, 5.75, 1.0, (0x22, "G")),
        cap(3, 6.75, 1.0, (0x23, "H")),
        cap(3, 7.75, 1.0, (0x24, "J")),
        cap(3, 8.75, 1.0, (0x25, "K")),
        cap(3, 9.75, 1.0, (0x26, "L")),
        cap(3, 10.75, 1.0, (0x27, ";")),
        cap(3, 11.75, 1.0, (0x28, "'")),
        cap(3, 12.75, 2.25, (0x1C, if mac { "Return" } else { "Enter" })),
        cap(3, 15.0, 1.0, (0xE049, "PgUp")),

        cap(4, 0.0, 2.25, (0x2A, "Shift")),
        cap(4, 2.25, 1.0, (0x2C, "Z")),
        cap(4, 3.25, 1.0, (0x2D, "X")),
        cap(4, 4.25, 1.0, (0x2E, "C")),
        cap(4, 5.25, 1.0, (0x2F, "V")),
        cap(4, 6.25, 1.0, (0x30, "B")),
        cap(4, 7.25, 1.0, (0x31, "N")),
        cap(4, 8.25, 1.0, (0x32, "M")),
        cap(4, 9.25, 1.0, (0x33, ",")),
        cap(4, 10.25, 1.0, (0x34, ".")),
        cap(4, 11.25, 1.0, (0x35, "/")),
        cap(4, 12.25, 1.75, (0x36, "Shift")),
        cap(4, 14.0, 1.0, (0xE048, "↑")),
        cap(4, 15.0, 1.0, (0xE051, "PgDn")),

        cap(5, 0.0, 1.25, mods[0]),
        cap(5, 1.25, 1.25, mods[1]),
        cap(5, 2.5, 1.25, mods[2]),
        cap(5, 3.75, 6.0, (0x39, "Space")),
        cap(5, 9.75, 1.25, mods[3]),
        cap(5, 11.0, 1.0, mods[4]),
        cap(5, 12.0, 1.0, mods[5]),
        cap(5, 13.0, 1.0, (0xE04B, "←")),
        cap(5, 14.0, 1.0, (0xE050, "↓")),
        cap(5, 15.0, 1.0, (0xE04D, "→")),
    ]
}

pub fn layout_for(target: KeyboardTarget) -> &'static [KeyCap] {
    const MAC: &[KeyCap] = &layout(KeyboardTarget::Mac);
    const WINDOWS: &[KeyCap] = &layout(KeyboardTarget::Windows);
    const LINUX: &[KeyCap] = &layout(KeyboardTarget::Linux);
    match target {
        KeyboardTarget::Mac => MAC,
        KeyboardTarget::Windows => WINDOWS,
        KeyboardTarget::Linux => LINUX,
    }
}

pub fn local_scan_name(scan: u16) -> String {
    #[cfg(windows)]
    let local = KeyboardTarget::Windows;
    #[cfg(target_os = "macos")]
    let local = KeyboardTarget::Mac;
    #[cfg(target_os = "linux")]
    let local = KeyboardTarget::Linux;
    target_scan_name(scan, local)
}

pub fn target_scan_name(scan: u16, target: KeyboardTarget) -> String {
    let mac = target == KeyboardTarget::Mac;
    let name = match scan {
        0x1D | 0xE01D | 0xE05B | 0xE05C | 0x38 | 0xE038 | 0x2A | 0x36 => {
            let side = if matches!(scan, 0x1D | 0xE05B | 0x38 | 0x2A) { tr("左", "Left") } else { tr("右", "Right") };
            let key = match scan {
                0x1D | 0xE01D => if mac { "Command" } else { "Ctrl" },
                0xE05B | 0xE05C => match target {
                    KeyboardTarget::Mac => "Control",
                    KeyboardTarget::Windows => "Win",
                    KeyboardTarget::Linux => "Super",
                },
                0x38 | 0xE038 => if mac { "Option" } else { "Alt" },
                _ => "Shift",
            };
            return format!("{side} {key}");
        }
        0x37 | 0x47..=0x53 | 0xE01C | 0xE035 => {
            let key = match scan {
                0x37 => "*",
                0xE01C => "Enter",
                0xE035 => "/",
                _ => ["7", "8", "9", "-", "4", "5", "6", "+", "1", "2", "3", "0", "."][usize::from(scan - 0x47)],
            };
            return format!("{} {key}", tr("小键盘", "Keypad"));
        }
        0x3A => "Caps Lock",
        0xE045 => "Num Lock",
        0x46 => if mac { "F14" } else { "Scroll Lock" },
        0x45 => if mac { "Keypad Clear" } else { "Pause" },
        0xE037 => if mac { "F13" } else { "Print Screen" },
        0xE052 => if mac { "Help" } else { "Insert" },
        0x64..=0x6B => return format!("F{}", 13 + scan - 0x64),
        0xE04F => "End",
        0xE053 if mac => tr("向前删除", "Forward Delete"),
        0xE053 => "Delete",
        0xE049 => tr("上一页", "Page Up"),
        0xE051 => tr("下一页", "Page Down"),
        0xE04B => tr("向左", "Left"),
        0xE04D => tr("向右", "Right"),
        0xE048 => tr("向上", "Up"),
        0xE050 => tr("向下", "Down"),
        _ => match layout_for(target).iter().find(|k| k.scan == scan) {
            Some(key) => key.label,
            None => return format!("0x{scan:04X}"),
        },
    };
    name.to_owned()
}

pub fn resolve_wire_scan(src: u16, custom: &KeyMap, swap_ctrl_win: bool) -> u16 {
    custom.get(&src).copied().unwrap_or_else(|| {
        if swap_ctrl_win { crate::keys::swap_ctrl_cmd_scan(src) } else { src }
    })
}

pub fn remapped_lock_mask(custom: &KeyMap) -> u8 {
    fn bit(scan: u16) -> u8 {
        match scan { 0x3A => 1, 0xE045 => 2, 0x46 => 4, _ => 0 }
    }
    custom.iter().filter(|(src, dst)| src != dst)
        .fold(0, |mask, (&src, &dst)| mask | bit(src) | bit(dst))
}

#[derive(Default)]
pub struct KeyRemapLatch {
    held: KeyMap,
    snapshot: Option<(KeyMap, bool, u8)>,
}

impl KeyRemapLatch {
    /// Repeats keep their mapped destination. Distinct sources sharing a destination
    /// send its first down and last up only. Returns `(wire_scan, latched_lock_mask)`.
    pub fn key_event(&mut self, src: u16, down: bool, load_rules: impl FnOnce() -> (KeyMap, bool)) -> (Option<u16>, u8) {
        if down {
            if let Some(&dst) = self.held.get(&src) {
                return (Some(dst), self.snapshot.as_ref().map_or(0, |s| s.2));
            }
            let (rules, swap, lock_mask) = self.snapshot.get_or_insert_with(|| {
                let (rules, swap) = load_rules();
                let mask = remapped_lock_mask(&rules);
                (rules, swap, mask)
            });
            let dst = resolve_wire_scan(src, rules, *swap);
            let mask = *lock_mask;
            let already_down = self.held.values().any(|&held_dst| held_dst == dst);
            self.held.insert(src, dst);
            ((!already_down).then_some(dst), mask)
        } else {
            let mask = self.snapshot.as_ref().map_or(0, |s| s.2);
            let Some(dst) = self.held.remove(&src) else { return (None, mask); };
            if self.held.is_empty() {
                self.snapshot = None;
            }
            ((!self.held.values().any(|&held_dst| held_dst == dst)).then_some(dst), mask)
        }
    }

    pub fn drain_unique_dsts(&mut self) -> Vec<u16> {
        let mut dsts: Vec<_> = self.held.values().copied().collect();
        dsts.sort_unstable();
        dsts.dedup();
        self.clear();
        dsts
    }

    pub fn clear(&mut self) {
        self.held.clear();
        self.snapshot = None;
    }

    pub fn is_empty(&self) -> bool { self.held.is_empty() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use KeyboardTarget::{Linux, Mac, Windows};

    #[test]
    fn explicit_destinations_are_final_even_when_swap_is_enabled() {
        let map = KeyMap::from([(0x1E, 0x1D), (0x1D, 0x20), (0xE01D, 0xE01D)]);
        assert_eq!(resolve_wire_scan(0x1E, &map, true), 0x1D);
        assert_eq!(resolve_wire_scan(0x1D, &map, true), 0x20);
        assert_eq!(resolve_wire_scan(0xE01D, &map, true), 0xE01D);
        assert_eq!(resolve_wire_scan(0xE05B, &map, true), 0x1D);
        assert_eq!(resolve_wire_scan(0xE05B, &map, false), 0xE05B);
    }

    #[test]
    fn shared_destination_repeats_but_releases_only_its_last_owner() {
        let map = KeyMap::from([(0x1E, 0x2A), (0x30, 0x2A)]);
        let ev = |l: &mut KeyRemapLatch, src, down| l.key_event(src, down, || (map.clone(), false)).0;
        for releases in [[0x1E, 0x2A, 0x30], [0x30, 0x1E, 0x2A]] {
            let mut latch = KeyRemapLatch::default();
            assert_eq!(ev(&mut latch, 0x1E, true), Some(0x2A));
            assert_eq!(ev(&mut latch, 0x2A, true), None); // Unmapped physical Shift.
            assert_eq!(ev(&mut latch, 0x30, true), None);
            assert_eq!(ev(&mut latch, 0x30, true), Some(0x2A));
            assert_eq!(ev(&mut latch, 0x20, false), None);
            assert_eq!(ev(&mut latch, releases[0], false), None);
            assert_eq!(ev(&mut latch, releases[1], false), None);
            assert_eq!(ev(&mut latch, releases[2], false), Some(0x2A));
            assert_eq!(ev(&mut latch, releases[2], false), None);
            assert!(latch.is_empty());
        }
    }

    #[test]
    fn overlapping_keys_keep_the_first_rules_and_swap_until_the_last_up() {
        let old = KeyMap::from([(0x1E, 0x20), (0x30, 0x31), (0x3A, 0x2A)]);
        let new = KeyMap::from([(0x1E, 0x25), (0x30, 0x32)]);
        let mut latch = KeyRemapLatch::default();
        assert_eq!(latch.key_event(0x1D, false, || (new.clone(), false)), (None, 0));
        assert_eq!(latch.key_event(0x1E, true, || (old.clone(), true)), (Some(0x20), 1));
        assert_eq!(latch.key_event(0x1E, true, || (new.clone(), false)), (Some(0x20), 1));
        assert_eq!(latch.key_event(0x30, true, || (new.clone(), false)), (Some(0x31), 1));
        assert_eq!(latch.key_event(0x3A, true, || (new.clone(), false)), (Some(0x2A), 1));
        assert_eq!(latch.key_event(0x1E, false, || (new.clone(), false)), (Some(0x20), 1));
        assert_eq!(latch.key_event(0x1D, true, || (new.clone(), false)), (Some(0xE05B), 1));
        assert_eq!(latch.key_event(0x30, false, || (new.clone(), false)), (Some(0x31), 1));
        assert_eq!(latch.key_event(0x1D, false, || (new.clone(), false)), (Some(0xE05B), 1));
        // Final release of remapped Caps Lock still carries latched lock mask.
        assert_eq!(latch.key_event(0x3A, false, || (new.clone(), false)), (Some(0x2A), 1));
        assert_eq!(latch.key_event(0x30, true, || (new.clone(), false)), (Some(0x32), 0));
        assert_eq!(latch.key_event(0x1D, true, || (old.clone(), true)), (Some(0x1D), 0));
    }

    #[test]
    fn draining_one_latch_deduplicates_destinations_without_touching_its_sibling() {
        let map = KeyMap::from([(0x10, 0x20), (0x11, 0x20)]);
        let mut a = KeyRemapLatch::default();
        let mut b = KeyRemapLatch::default();
        assert_eq!(a.key_event(0x10, true, || (map.clone(), false)).0, Some(0x20));
        assert_eq!(a.key_event(0x11, true, || (map.clone(), false)).0, None);
        assert_eq!(a.key_event(0x12, true, || (map.clone(), false)).0, Some(0x12));
        assert_eq!(b.key_event(0x11, true, || (map.clone(), false)).0, Some(0x20));
        assert_eq!(a.drain_unique_dsts(), [0x12, 0x20]);
        assert!(a.is_empty());
        assert!(a.drain_unique_dsts().is_empty());
        assert!(!b.is_empty());
        assert_eq!(a.key_event(0x11, false, || (KeyMap::new(), true)).0, None);
        assert_eq!(a.key_event(0x11, true, || (KeyMap::new(), true)).0, Some(0x11));
        b.clear();
        assert!(b.is_empty());
        assert_eq!(b.key_event(0x11, false, || (map.clone(), false)).0, None);
        assert_eq!(b.key_event(0x11, true, || (KeyMap::new(), false)).0, Some(0x11));
    }

    #[test]
    fn lock_mask_includes_either_end_of_nonidentity_rules_only() {
        let mut map = KeyMap::from([(0x3A, 0x3A), (0x46, 0x46), (0xE045, 0xE045), (0x45, 0x20)]);
        assert_eq!(remapped_lock_mask(&map), 0);
        for (lock, bit) in [(0x3A, 1), (0xE045, 2), (0x46, 4)] {
            assert_eq!(remapped_lock_mask(&KeyMap::from([(lock, 0x20)])), bit);
            assert_eq!(remapped_lock_mask(&KeyMap::from([(0x20, lock)])), bit);
        }
        map.extend([(0x3A, 0xE045), (0x20, 0x46)]);
        assert_eq!(remapped_lock_mask(&map), 7);
    }

    #[test]
    fn every_layout_has_six_equal_width_rows_and_unique_click_targets() {
        for target in [Mac, Windows, Linux] {
            let keys = layout_for(target);
            let mut seen = std::collections::BTreeSet::new();
            for key in keys {
                assert!(seen.insert(key.scan), "duplicate {target:?} {key:?}");
                assert!(key.row < LAYOUT_ROWS);
                assert!(key.w > 0.0 && !key.label.is_empty());
                assert!(!key.label.contains(['⌘', '⌥', '⌃', '⌦']));
            }
            for row in 0..LAYOUT_ROWS {
                let mut end = 0.0;
                let mut keys = keys.iter().filter(|k| k.row == row).peekable();
                assert_eq!(keys.peek().unwrap().x, 0.0);
                for k in keys {
                    assert!(k.x >= end, "{target:?} row {row}: {k:?}");
                    end = k.x + k.w;
                }
                assert_eq!(end, LAYOUT_COLS);
            }
            let func: Vec<_> = keys.iter().filter(|k| k.row == 0).map(|k| k.scan).collect();
            assert_eq!(func, [0x01, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x41, 0x42, 0x43, 0x44, 0x57, 0x58, 0xE053]);
        }
    }

    #[test]
    fn keyboard_legends_follow_target_modifier_order_and_wire_semantics() {
        for target in [Mac, Windows, Linux] {
            let keys = layout_for(target);
            let bottom: Vec<_> = keys.iter().filter(|k| k.row == 5).take(7).map(|k| (k.scan, k.label)).collect();
            if target == Mac {
                assert_eq!(bottom, [(0xE05B, "Ctrl"), (0x38, "Opt"), (0x1D, "Cmd"), (0x39, "Space"),
                    (0xE01D, "Cmd"), (0xE038, "Opt"), (0xE05C, "Ctrl")]);
            } else {
                let meta = if target == Windows { "Win" } else { "Super" };
                assert_eq!(bottom, [(0x1D, "Ctrl"), (0xE05B, meta), (0x38, "Alt"), (0x39, "Space"),
                    (0xE038, "Alt"), (0xE05C, meta), (0xE01D, "Ctrl")]);
            }
            for (scan, pc, mac) in [(0x0E, "Backspace", "Delete"), (0x1C, "Enter", "Return"), (0xE053, "Del", "Del")] {
                let key = keys.iter().find(|k| k.scan == scan).unwrap();
                assert_eq!(key.label, if target == Mac { mac } else { pc });
            }
        }
    }

    #[test]
    fn names_distinguish_sides_targets_and_unknown_scans() {
        for (scan, target, zh, en) in [
            (0x1D, Mac, "左 Command", "Left Command"), (0xE01D, Mac, "右 Command", "Right Command"),
            (0xE05B, Mac, "左 Control", "Left Control"), (0xE05C, Mac, "右 Control", "Right Control"),
            (0xE038, Mac, "右 Option", "Right Option"), (0x1D, Windows, "左 Ctrl", "Left Ctrl"),
            (0xE05C, Windows, "右 Win", "Right Win"), (0x38, Windows, "左 Alt", "Left Alt"),
            (0xE05B, Linux, "左 Super", "Left Super"), (0x36, Linux, "右 Shift", "Right Shift"),
            (0xE048, Mac, "向上", "Up"), (0xE053, Mac, "向前删除", "Forward Delete"),
            (0x45, Mac, "Keypad Clear", "Keypad Clear"), (0x45, Windows, "Pause", "Pause"),
            (0x65, Mac, "F14", "F14"), (0x46, Mac, "F14", "F14"),
            (0x47, Windows, "小键盘 7", "Keypad 7"), (0xE01C, Linux, "小键盘 Enter", "Keypad Enter"),
        ] {
            assert_eq!(target_scan_name(scan, target), tr(zh, en));
        }
        for (scan, name) in [(0x3A, "Caps Lock"), (0x01, "Esc"), (0x1E, "A"), (0x58, "F12"), (0xAB, "0x00AB")] {
            assert_eq!(local_scan_name(scan), name);
        }
    }
}

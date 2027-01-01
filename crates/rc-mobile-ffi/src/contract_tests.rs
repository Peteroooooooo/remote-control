use super::tests::dispatch;
use super::*;

#[test]
fn stream_info_patch_reports_the_current_software_encoder_flag() {
    type Patch = (u32, Vec<u8>);
    extern "C" fn capture(ctx: *mut c_void, domain: u32, ptr: *const c_char, len: usize) {
        // Both pointers are valid for this synchronous callback.
        unsafe { *ctx.cast::<Patch>() = (domain, std::slice::from_raw_parts(ptr.cast::<u8>(), len).to_vec()) };
    }
    let mut patch = Patch::default();
    let cb = FfiCallback::new(RcCallbacksV2 {
        ctx: std::ptr::from_mut(&mut patch).cast(),
        on_state_patch: Some(capture),
        ..Default::default()
    });
    for software in [true, false] {
        cb.on_stream_info(7, 1280, 720, "H.264", 30, 4000, software);
        assert_eq!(patch.0, RC_DOMAIN_STREAM_INFO);
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&patch.1).unwrap(), json!({
            "token": 7, "width": 1280, "height": 720, "encoder": "H.264",
            "fps": 30, "max_kbps": 4000, "software_encoder": software
        }));
    }
}

#[test]
fn dock_layout_rpc_draws_the_same_silhouette_in_both_fits() {
    let query = |fit, format, pixels, w| {
        dispatch(
            &json!({
                "op":"dock_icon_layout","width":w,"height":2,"canvas":100,
                "format":format,"fit":fit,"pixels":pixels
            })
            .to_string(),
        )
    };
    let rgba = json!([
        [0, 0, 0, 0],
        [244, 3, 2, 255],
        [0, 0, 0, 0],
        [244, 3, 2, 255]
    ]);
    let argb = json!([
        [0, 0, 0, 0],
        [255, 244, 3, 2],
        [0, 0, 0, 0],
        [255, 244, 3, 2]
    ]);
    let tight = query("tight", "rgba", rgba.clone(), 2);
    assert_eq!(tight["crop"], json!({"x":1,"y":0,"w":1,"h":2}));
    assert_eq!(tight["dest"], json!([25.0, 0.0, 50.0, 100.0]));
    let optical = query("optical", "argb", argb, 2);
    assert_eq!(optical["pixels"], rgba);
    assert_eq!(optical["crop"], tight["crop"]);
    assert_eq!(optical["dest"], json!([29.0, 7.0, 42.0, 84.0]));
    assert_eq!(query("tight", "rgba", rgba, 3)["ok"], false);
}

#[test]
fn property_updates_share_history_and_report_snap_guides() {
    let mut editors = editor::Editors::default();
    let mut edit = |action| {
        editors.command(
            serde_json::from_value(json!({
                "op":"vkbm_edit","token":3,"action":action
            }))
            .unwrap(),
        )
    };
    let opened = edit(json!({"kind":"open","controls":[]}));
    assert_eq!(
        (opened["can_undo"].as_bool(), opened["can_redo"].as_bool()),
        (Some(false), Some(false))
    );
    let original = edit(json!({"kind":"add","control":"key"}))["controls"][0].clone();
    let mut updated = original.clone();
    updated["binding"] = json!({"keys":[30],"mouse":null,"label":"跳"});
    updated["sectors"][1] = json!({"keys":[48],"label":"B"});
    updated["rate_hz"] = json!(11);
    updated["haptic"] = json!("strong");
    updated["trigger"] = json!("turbo");
    let after = edit(json!({"kind":"update","control":updated}));
    assert_eq!(after["controls"][0]["binding"], updated["binding"]);
    assert_eq!(after["controls"][0]["sectors"][1]["label"], "B");
    assert_eq!(after["controls"][0]["rate_hz"], 11);
    assert_eq!(after["controls"][0]["haptic"], "strong");
    assert_eq!(after["controls"][0]["trigger"], "turbo");
    let undone = edit(json!({"kind":"undo"}));
    assert_eq!(undone["controls"][0], original);
    assert_eq!(undone["can_redo"], true);
    assert_eq!(edit(json!({"kind":"redo"}))["controls"], after["controls"]);
    let moved = edit(json!({"kind":"move","id":"key1","position":[50.5,70],"size_dp":[800,400]}));
    assert_eq!(moved["guides"], json!({"x":50.0,"y":null}));
    assert_eq!(moved["controls"][0]["position"], json!([50.0, 70.0]));
    assert_eq!(edit(json!({"kind":"close"}))["can_undo"], false);
}

#[test]
fn orientation_histories_survive_switch_and_snap_preview_does_not_commit() {
    let mut editors = editor::Editors::default();
    let mut edit = |portrait, action| {
        editors.command(serde_json::from_value(json!({
            "op":"vkbm_edit","token":3,"portrait":portrait,"action":action
        })).unwrap())
    };
    let snap = json!({"kind":"snapshot"});
    let open = json!({"kind":"open","controls":[]});
    edit(false, open.clone());
    edit(false, json!({"kind":"add","control":"key"}));
    let cloned = edit(false, json!({"kind":"clone"}));
    let land = edit(false, json!({"kind":"undo"}));
    assert_eq!(land["selection"], "key1");
    assert_eq!(land["can_redo"], true);

    edit(true, open);
    edit(true, json!({"kind":"add","control":"wheel"}));
    let port = edit(true, snap.clone());
    assert_eq!(port["selection"], "wheel1");
    assert_eq!(edit(false, snap.clone()), land);
    let mut drag = json!({"kind":"snap_preview","id":"key1","position":[50.5,70],"size_dp":[800,400]});
    let preview = edit(false, drag.clone());
    assert_eq!(preview, json!({"ok":true,"position":[50.0,70.0],"guides":{"x":50.0,"y":null},
        "can_undo":true,"can_redo":true}));
    assert_eq!(edit(false, snap.clone()), land);
    assert_eq!(edit(false, json!({"kind":"redo"})), cloned);
    assert_eq!(edit(false, json!({"kind":"undo"})), land);
    drag["kind"] = json!("move");
    let moved = edit(false, drag);
    assert_eq!(moved["controls"][0]["position"], preview["position"]);
    assert_eq!(moved["guides"], preview["guides"]);
    assert_eq!(moved["can_redo"], false);
    assert_eq!(edit(false, json!({"kind":"undo"}))["controls"], land["controls"]);
    assert_eq!(edit(true, snap.clone()), port);
    edit(false, json!({"kind":"close"}));
    assert_eq!(edit(false, snap.clone())["ok"], false);
    assert_eq!(edit(true, snap), port);
}

#[test]
fn editor_timeline_restores_the_current_selection_and_both_directions() {
    let mut editors = editor::Editors::default();
    let mut edit = |portrait, action| editors.command(serde_json::from_value(json!({
        "op":"vkbm_edit","token":1,"portrait":portrait,"action":action
    })).unwrap());
    let open = json!({"kind":"open","controls":[]});
    let port = edit(true, open.clone());
    edit(false, open);
    let first = edit(false, json!({"kind":"add","control":"key"}));
    let last = edit(false, json!({"kind":"clone"}));
    edit(false, json!({"kind":"undo"}));
    let current = edit(false, json!({"kind":"select","id":null}));
    let timeline = edit(false, json!({"kind":"export"}))["timeline"].clone();
    assert_eq!(timeline["index"], 1);
    let restore = |mut t: serde_json::Value| { t["kind"] = json!("restore"); t };
    edit(false, json!({"kind":"close"}));
    assert_eq!(edit(false, restore(timeline.clone())), current);
    assert_eq!(edit(false, json!({"kind":"undo"}))["controls"], json!([]));
    assert_eq!(edit(false, json!({"kind":"redo"})), current);
    assert_eq!(edit(false, json!({"kind":"redo"})), last);
    for (history, index) in [
        (json!([]), 0), (timeline["history"].clone(), 3),
        (json!(vec![&timeline["history"][0]; 12]), 0),
        (json!([{"controls":vec![&first["controls"][0]; 25],"selection":null}]), 0),
        (json!([{"controls":[],"selection":"gone"}]), 0),
    ] {
        assert_eq!(edit(false, json!({"kind":"restore","history":history,"index":index}))["ok"], false);
        assert_eq!(edit(false, json!({"kind":"snapshot"})), last);
    }
    assert_eq!(edit(true, json!({"kind":"snapshot"})), port);
}

#[test]
fn release_armed_is_silent_and_leaves_owned_modifiers_alone() {
    let mut i = input::Input::default();
    i.command(serde_json::from_value(json!({"op":"modifier_setup","token":1,
        "lock_window_ms":100000,"meta_taps_start":false})).unwrap());
    let mut action = |a| {
        i.command(serde_json::from_value(json!({"op":"modifier_action","token":1,"action":a})).unwrap())
    };
    action(json!({"kind":"lock","key":"shift"}));
    for key in ["meta", "ctrl", "alt"] {
        let p = action(json!({"kind":"press","key":key}));
        let a = action(json!({"kind":"release","key":key,"gesture":p["gesture"],"cancelled":false}));
        assert_eq!(a["states"][key], "armed");
        if key == "meta" {
            assert_eq!(action(json!({"kind":"begin_chord","consume_one_shots":true}))["edges"],
                       json!([["meta",true]]));
        }
    }
    let held = action(json!({"kind":"press","key":"alt"}));
    assert_eq!(action(json!({"kind":"release_armed"})), json!({"ok":true,"any_active":true,"edges":[],
        "states":{"ctrl":"off","alt":"armed","meta":"armed","shift":"locked",
            "right_ctrl":"off","right_alt":"off","right_shift":"off","right_meta":"off"}}));
    assert_eq!(action(json!({"kind":"end_chord"}))["edges"], json!([["meta",false]]));
    assert_eq!(action(json!({"kind":"begin_chord","consume_one_shots":false}))["edges"], json!([["alt",true]]));
    assert_eq!(action(json!({"kind":"release_armed"}))["edges"], json!([]));
    assert_eq!(action(json!({"kind":"release","key":"alt","gesture":held["gesture"],"cancelled":false}))["edges"],
               json!([["alt",false]]));
    assert_eq!(action(json!({"kind":"release_all"}))["edges"], json!([["shift",false]]));
}

#[test]
fn invalidate_retires_only_pending_probe_not_owner_or_dismissal() {
    let mut i = input::Input::default();
    let invalidate = || serde_json::from_value(json!({"op":"auto_ime_invalidate","token":1})).unwrap();
    i.command(serde_json::from_value(json!({"op":"auto_ime_setup","token":1,"enabled":true,"bar_open":false})).unwrap());
    i.probe(1, 0.3, 0.4);
    assert_eq!(i.target(1, 42).unwrap()["opened_bar"], true);
    i.probe(2, 0., 0.);
    assert_eq!(i.command(invalidate()), json!({"ok":true}));
    assert!(i.target(2, 0).is_none());
    i.probe(3, 0., 0.);
    assert_eq!(i.target(3, 0), Some(json!({"open":false,"close_bar":true})));
    i.probe(4, 0., 0.);
    assert_eq!(i.target(4, 42).unwrap()["field"], 42);
    i.command(serde_json::from_value(json!({"op":"auto_ime_dismiss","token":1})).unwrap());
    i.probe(5, 0., 0.);
    i.command(invalidate());
    assert!(i.target(5, 13).is_none());
    i.probe(6, 0., 0.);
    assert!(i.target(6, 42).is_none());
    i.probe(7, 0., 0.);
    assert_eq!(i.target(7, 13).unwrap()["field"], 13);
}

mod live_geometry {
    use super::*;
    use rc_mobile::input::virtual_kbm as vk;
    use rc_proto::proto::TouchPhase::{self, Down, Move, Up};
    use serde_json::Value;
    use surface::Event;

    pub(super) fn config() -> Value {
        let mut stick = vk::Control::new("stick", vk::Kind::Stick, vk::Point(15., 80.));
        stick.free_stick = true;
        let mut key = vk::Control::new("key", vk::Kind::Key, vk::Point(50., 50.));
        key.trigger = vk::Trigger::Turbo;
        json!({
            "mode":"direct","density":1,"slop":8,"pinch_slop":0,"jitter_seed":1,
            "view":{"size":{"x":1000,"y":600},"video":{"x":1000,"y":600},"zoom":1,
                    "pan":{"x":0,"y":0},"ime_lift_y":0,"cursor":{"x":0.5,"y":0.5},"precision_hover":false},
            "vkbm_rect":{"x":100,"y":0,"width":900,"height":600},
            "profile":{"id":"p","camera":"passthrough","sensitivity":1,"blank_left":false,
                       "landscape":[stick,key],"portrait":[]}
        })
    }

    fn bind(cfg: &Value) -> Result<surface::Surface, i32> {
        surface::Surface::new(serde_json::from_value(cfg.clone()).unwrap())
    }

    fn update(s: &mut surface::Surface, cfg: &Value, send: &mut dyn FnMut(Event)) -> Result<(), i32> {
        let op = json!({"op":"input_surface_view","token":1,"view":cfg["view"],"vkbm_rect":cfg["vkbm_rect"]});
        let surface::Bind::InputSurfaceView { view, vkbm_rect, .. } = serde_json::from_value(op).unwrap()
            else { unreachable!() };
        s.update_view(view, vkbm_rect, send)
    }

    fn touch(s: &mut surface::Surface, phase: TouchPhase, x: f32, y: f32, ms: i64) -> Vec<Event> {
        let point = TouchContact { id: 0, phase, x: (x * 65535. / 1000.).round() as u16,
                                   y: (y * 65535. / 600.).round() as u16 };
        let mut events = vec![];
        s.touch(&TouchFrame::new(vec![point]).unwrap(), ms, &mut |e| events.push(e)).unwrap();
        events
    }

    fn tap_at(s: &mut surface::Surface, x: f32, y: f32, ms: i64, expected: (f32, f32)) {
        assert!(touch(s, Down, x, y, ms).is_empty());
        let out = touch(s, Up, x, y, ms + 1);
        let [Event::Down(0, Some(_)), Event::Confirmed(at)] = &out[..] else { panic!("expected direct tap") };
        assert!((at.x - expected.0).abs() < 0.00002 && (at.y - expected.1).abs() < 0.00002, "{at:?}");
    }

    #[test]
    fn free_stick_is_local_but_direct_touch_uses_the_full_canvas() {
        for density in [1, 2] {
            let mut cfg = config();
            cfg["density"] = json!(density);
            let mut s = bind(&cfg).unwrap();
            assert!(touch(&mut s, Down, 480., 400., 1).is_empty());
            let p = &s.snapshot()["stick"]["center"];
            // Input is quantized to a 16-bit full-canvas fraction before conversion to local pixels.
            assert!((p[0].as_f64().unwrap() - 380. * density as f64).abs() < 0.02);
            assert!((p[1].as_f64().unwrap() - 400. * density as f64).abs() < 0.02);
            assert!(matches!(touch(&mut s, Move, 510., 400., 2)[..], [Event::Key(0x20, true)]));
            assert!(matches!(touch(&mut s, Up, 510., 400., 3)[..], [Event::Key(0x20, false)]));
            tap_at(&mut s, 480., 100., 4, (0.48, 1. / 6.));
        }
    }

    #[test]
    fn inset_shift_does_not_move_a_stationary_fps_finger() {
        for density in [1, 2] {
            for blank_left in [false, true] {
                let mut cfg = config();
                cfg["density"] = json!(density);
                cfg["profile"]["camera"] = json!("fps");
                cfg["profile"]["blank_left"] = json!(blank_left);
                let mut s = bind(&cfg).unwrap();
                assert!(touch(&mut s, Down, 600., 100., 0).is_empty());
                cfg["vkbm_rect"] = json!({"x":120,"y":10,"width":880,"height":590});
                update(&mut s, &cfg, &mut |_| panic!("view update emitted input")).unwrap();
                assert!(touch(&mut s, Move, 600., 100., 1).is_empty(), "stationary finger emitted input");
                assert!(matches!(touch(&mut s, Move, 800., 100., 2)[..],
                                 [Event::Delta(x, 0)] if x == 200 * density));
                assert!(touch(&mut s, Up, 800., 100., 3).is_empty());
            }
        }
    }

    #[test]
    fn inset_shift_rebases_active_stick_and_wheel_centers_not_their_offsets() {
        for (kind, field) in [(vk::Kind::Stick, "stick"), (vk::Kind::Wheel, "wheel")] {
            let mut cfg = config();
            cfg["density"] = json!(2);
            cfg["profile"]["landscape"] = json!([vk::Control::new(field, kind, vk::Point(50., 50.))]);
            let mut s = bind(&cfg).unwrap();
            touch(&mut s, Down, 550., 300., 0);
            touch(&mut s, Move, 580., 300., 1);
            let mut expected = s.snapshot()[field].clone();
            assert_eq!(expected["center"], json!([900., 600.]));
            expected["center"] = json!([860., 580.]);
            cfg["vkbm_rect"] = json!({"x":120,"y":10,"width":880,"height":590});
            update(&mut s, &cfg, &mut |_| panic!("view update emitted input")).unwrap();
            assert_eq!(s.snapshot()[field], expected);
            assert!(touch(&mut s, Move, 580., 300., 2).is_empty());
            assert_eq!(s.snapshot()[field], expected);
        }
    }

    #[test]
    fn mapping_bounds_apply_to_down_not_to_an_owned_stick_drag() {
        let mut s = bind(&config()).unwrap();
        tap_at(&mut s, 50., 400., 1, (0.05, 2. / 3.));
        assert!(touch(&mut s, Down, 150., 400., 3).is_empty());
        assert!(s.snapshot()["stick"].is_object());
        assert!(matches!(touch(&mut s, Move, 50., 400., 4)[..], [Event::Key(0x1e, true)]));
        assert!(matches!(touch(&mut s, Up, 50., 400., 5)[..], [Event::Key(0x1e, false)]));
        assert!(s.snapshot()["stick"].is_null());
    }

    #[test]
    fn view_update_preserves_turbo_and_uses_both_new_coordinate_spaces() {
        let mut cfg = config();
        let mut s = bind(&cfg).unwrap();
        assert!(matches!(touch(&mut s, Down, 550., 300., 0)[..], [Event::Key(0x39, true)]));
        let mut silent = |_| panic!("unexpected input before the turbo deadline");
        let deadline = s.tick(0, &mut silent).unwrap().next_deadline_ms;
        cfg["view"]["zoom"] = json!(2);
        cfg["view"]["pan"] = json!({"x":50,"y":20});
        cfg["view"]["ime_lift_y"] = json!(-80);
        cfg["vkbm_rect"] = json!({"x":400,"y":100,"width":600,"height":440});
        update(&mut s, &cfg, &mut silent).unwrap();
        assert_eq!(s.snapshot()["pressed_ids"], json!(["key"]));
        let frame = s.tick(1, &mut silent).unwrap();
        assert_eq!((frame.viewport_scale, frame.viewport_pan_x, frame.viewport_pan_y), (2., 50., 20.));
        assert_eq!(frame.next_deadline_ms, deadline);
        assert!(deadline > 1);
        let mut pulse = vec![];
        let next = s.tick(deadline, &mut |e| pulse.push(e)).unwrap().next_deadline_ms;
        s.tick(next, &mut |e| pulse.push(e)).unwrap();
        assert!(matches!(pulse[..], [Event::Key(0x39, false), Event::Key(0x39, true)]));
        assert!(matches!(touch(&mut s, Up, 550., 300., next+1)[..], [Event::Key(0x39, false)]));
        assert!(matches!(touch(&mut s, Down, 700., 320., next+2)[..], [Event::Key(0x39, true)]));
        assert!(matches!(touch(&mut s, Up, 700., 320., next+3)[..], [Event::Key(0x39, false)]));
        tap_at(&mut s, 800., 120., next+4, (0.625, 0.4));
    }

    #[test]
    fn android_frame_keeps_blank_and_control_cues_distinct_across_view_updates() {
        let mut cfg = config();
        cfg["profile"]["camera"] = json!("fps");
        cfg["profile"]["landscape"][1]["haptic"] = json!("light");
        let mut s = bind(&cfg).unwrap();
        touch(&mut s, Down, 800., 100., 0);
        assert_eq!(s.tick(0, &mut |_| {}).unwrap().haptics_cue, 4);
        touch(&mut s, Up, 800., 100., 1);
        assert!(matches!(touch(&mut s, Down, 550., 300., 2)[..], [Event::Key(0x39, true)]));
        let frame = s.tick(2, &mut |_| {}).unwrap();
        assert_eq!(frame.haptics_cue, 1);
        assert_eq!(s.snapshot()["hold_cue"], false);
        cfg["view"]["ime_lift_y"] = json!(-40);
        cfg["vkbm_rect"]["x"] = json!(110);
        update(&mut s, &cfg, &mut |_| panic!("presentation stole held input")).unwrap();
        assert_eq!(s.tick(3, &mut |_| {}).unwrap().next_deadline_ms, frame.next_deadline_ms);
        assert_eq!(s.snapshot()["pressed_ids"], json!(["key"]));
        assert!(matches!(touch(&mut s, TouchPhase::Cancel, 0., 0., 4)[..], [Event::Key(0x39, false)]));
        assert_eq!(s.tick(5, &mut |_| {}).unwrap().next_deadline_ms, 0);
    }

    #[test]
    fn invalid_geometry_does_not_change_the_bound_surface() {
        let cfg = config();
        let mut s = bind(&cfg).unwrap();
        assert!(matches!(touch(&mut s, Down, 550., 300., 0)[..], [Event::Key(0x39, true)]));
        for (field, value) in [
            ("/vkbm_rect/width", 0.), ("/vkbm_rect/height", -1.), ("/vkbm_rect/x", 1e39),
            ("/vkbm_rect/y", -1e39), ("/view/zoom", 7.), ("/view/video/y", 0.), ("/view/pan/x", 1e39),
        ] {
            let mut invalid = cfg.clone();
            invalid["view"]["zoom"] = json!(3);
            invalid["vkbm_rect"]["x"] = json!(300);
            *invalid.pointer_mut(field).unwrap() = json!(value);
            assert_eq!(bind(&invalid).err(), Some(RC_ERR_INVALID_ARG), "{field}");
            assert_eq!(update(&mut s, &invalid, &mut |_| panic!("invalid update emitted input")),
                       Err(RC_ERR_INVALID_ARG), "{field}");
            assert_eq!(s.snapshot()["pressed_ids"], json!(["key"]));
        }
        assert_eq!(s.tick(1, &mut |_| panic!("unexpected event")).unwrap().viewport_scale, 1.);
        assert!(matches!(touch(&mut s, Up, 550., 300., 2)[..], [Event::Key(0x39, false)]));
        assert!(matches!(touch(&mut s, Down, 550., 300., 3)[..], [Event::Key(0x39, true)]));
    }

    #[test]
    fn rotation_retires_only_old_layout_bindings() {
        let mut cfg = config();
        let mut s = bind(&cfg).unwrap();
        assert!(matches!(touch(&mut s, Down, 550., 300., 0)[..], [Event::Key(0x39, true)]));
        cfg["vkbm_rect"] = json!({"x":0,"y":0,"width":400,"height":600});
        let mut edges = vec![];
        update(&mut s, &cfg, &mut |e| edges.push(e)).unwrap();
        assert!(matches!(edges[..], [Event::Key(0x39, false)]));
        assert_eq!(s.snapshot()["pressed_ids"], json!([]));
        assert_eq!(s.tick(100, &mut |_| panic!("stale turbo")).unwrap().next_deadline_ms, 0);
        assert!(touch(&mut s, Up, 550., 300., 101).is_empty());
    }
}

#[test]
fn surface_snapshot_exports_live_toggle_stick_and_wheel_pixels() {
    use rc_mobile::input::virtual_kbm::{Control, Kind, Point, Trigger};
    use rc_proto::proto::TouchPhase::{Down, Move, Up};
    let mut key = Control::new("key", Kind::Key, Point(20., 40.));
    key.trigger = Trigger::Toggle;
    let stick = Control::new("stick", Kind::Stick, Point(40., 40.));
    let wheel = Control::new("wheel", Kind::Wheel, Point(80., 40.));
    let mut s = surface::Surface::new(serde_json::from_value(json!({
        "mode":"direct","density":2,"slop":8,"pinch_slop":0,"testing":true,
        "profile":{"id":"p","camera":"passthrough","sensitivity":1,"blank_left":false,"landscape":[key,stick,wheel],"portrait":[]},
        "view":{"size":{"x":1020,"y":510},"video":{"x":1020,"y":510},"zoom":1,"pan":{"x":0,"y":0},
            "ime_lift_y":0,"cursor":{"x":0.5,"y":0.5},"precision_hover":false}
    })).unwrap()).unwrap();
    let touch = |s: &mut surface::Surface, phase, x: u16, y: u16, ms| {
        let frame = TouchFrame::new(vec![TouchContact { id: 0, phase, x: x*257, y: y*257 }]).unwrap();
        s.touch(&frame, ms, &mut |_| panic!("preview sent input")).unwrap();
    };
    touch(&mut s, Down, 51, 102, 0);
    touch(&mut s, Up, 51, 102, 1);
    assert_eq!(s.snapshot()["toggled_ids"], json!(["key"]));
    touch(&mut s, Down, 102, 102, 2);
    touch(&mut s, Move, 105, 102, 3);
    assert_eq!(s.snapshot()["stick"], json!({"center":[816.0,408.0],"knob":[24.0,0.0]}));
    touch(&mut s, Up, 105, 102, 4);
    assert_eq!(s.snapshot()["stick"], serde_json::Value::Null);
    touch(&mut s, Down, 204, 102, 5);
    s.tick(145, &mut |_| panic!("preview sent input")).unwrap();
    touch(&mut s, Move, 204, 92, 146);
    assert_eq!(s.snapshot()["wheel"], json!({"id":"wheel","center":[1632.0,408.0],"sector":0,"locked":false}));
    touch(&mut s, Up, 204, 92, 147);
    assert_eq!(s.snapshot()["wheel"], serde_json::Value::Null);
    touch(&mut s, Down, 204, 102, 148);
    touch(&mut s, Up, 204, 102, 149);
    assert_eq!(s.snapshot()["wheel"]["locked"], true);
    s.cancel(&mut |_| {});
    assert_eq!(s.snapshot()["toggled_ids"], json!([]));
}

#[test]
fn one_tap_payload_owns_its_anchor_and_dismissal_reset_is_explicit() {
    use rc_mobile::input::keyboard::ImePoint;
    let seq = 27u32.to_le_bytes();
    let bytes = [seq, 0.25f32.to_le_bytes(), 0.75f32.to_le_bytes()].concat();
    assert_eq!(input::tap_payload(RC_IME_TAP_UP, &seq), Some((27, None)));
    assert!(input::tap_payload(RC_IME_PROBE, &seq).is_none());
    assert!(input::tap_payload(RC_IME_TAP_UP, &bytes[..9]).is_none());
    assert!(
        input::tap_payload(RC_IME_TAP_UP, &[seq, f32::NAN.to_le_bytes(), seq].concat()).is_none()
    );
    let (n, Some(p)) = input::tap_payload(RC_IME_TAP_UP, &bytes).unwrap() else {
        panic!()
    };
    assert_eq!(p, ImePoint { x: 0.25, y: 0.75 });
    let mut i = input::Input::default();
    let setup = |clear| {
        serde_json::from_value(json!({"op":"auto_ime_setup","token":1,"bar_open":false,"enabled":true,"clear_dismissed":clear})).unwrap()
    };
    i.command(setup(false));
    i.probe(n, p.x, p.y);
    assert_eq!(
        i.target(n, 5).unwrap(),
        json!({"open":true,"field":5,"x":0.25,"y":0.75,"opened_bar":true})
    );
    i.command(serde_json::from_value(json!({"op":"auto_ime_dismiss","token":1})).unwrap());
    i.command(setup(false));
    i.probe(28, 0., 0.);
    assert!(i.target(28, 5).is_none());
    i.command(setup(true));
    i.probe(29, 0., 0.);
    assert!(i.target(29, 5).is_some());
    i.probe(30, 0., 0.);
    i.command(setup(false));
    assert!(i.target(30, 7).is_none());
    i.probe(31, 0., 0.);
    i.command(serde_json::from_value(json!({"op":"auto_ime_setup","token":1,"bar_open":true,"enabled":true})).unwrap());
    assert!(i.target(31, 7).is_some());
}

#[test]
fn modifier_responses_distinguish_identical_wire_edges() {
    let mut i = input::Input::default();
    let setup = i.command(
        serde_json::from_value(
            json!({"op":"modifier_setup","token":1,"lock_window_ms":380,"meta_taps_start":false}),
        )
        .unwrap(),
    );
    assert_eq!(
        setup["states"],
        json!({"ctrl":"off","alt":"off","shift":"off","meta":"off",
            "right_ctrl":"off","right_alt":"off","right_shift":"off","right_meta":"off"})
    );
    let mut action = |a| {
        i.command(
            serde_json::from_value(json!({"op":"modifier_action","token":1,"action":a})).unwrap(),
        )
    };
    assert_eq!(setup["any_active"], false);
    let p = action(json!({"kind":"press","key":"ctrl"}));
    assert_eq!(p["states"]["ctrl"], "off");
    assert_eq!(p["any_active"], true);
    let held = action(json!({"kind":"snapshot"}));
    assert_eq!(held["wire_down"], json!([]));
    assert_eq!(held["any_active"], true);
    let a = action(json!({"kind":"release","key":"ctrl","gesture":p["gesture"],"cancelled":false}));
    assert_eq!(a["edges"], json!([]));
    assert_eq!(a["states"]["ctrl"], "armed");
    assert_eq!(a["any_active"], true);
    let locked = action(json!({"kind":"lock","key":"ctrl"}));
    assert_eq!(locked["states"]["ctrl"], "locked");
    assert_eq!(locked["any_active"], true);
    let all = action(json!({"kind":"release_all"}));
    assert_eq!(all["states"], setup["states"]);
    assert_eq!(all["any_active"], false);
    let p = action(json!({"kind":"press","key":"ctrl"}));
    action(json!({"kind":"release","key":"ctrl","gesture":p["gesture"],"cancelled":false}));
    let snap = json!({"kind":"snapshot"});
    assert_eq!(action(snap.clone())["wire_down"], json!([]));
    action(json!({"kind":"lock","key":"shift"}));
    assert_eq!(action(snap.clone())["wire_down"], json!(["shift"]));
    let before = action(snap.clone())["states"].clone();
    let begin = action(json!({"kind":"begin_chord","consume_one_shots":true}));
    assert_eq!(begin["edges"], json!([["ctrl",true]]));
    assert_eq!(begin["any_active"], true);
    let down = action(snap.clone());
    assert_eq!(down["states"], before);
    assert_eq!(down["wire_down"], json!(["ctrl","shift"]));
    let end = action(json!({"kind":"end_chord"}));
    assert_eq!(end["edges"], json!([["ctrl",false]]));
    assert_eq!(end["any_active"], true); // Shift still locked.
    assert_eq!(action(snap)["wire_down"], json!(["shift"]));
    assert_eq!(action(json!({"kind":"release_armed"}))["any_active"], true);
}

#[test]
fn remote_input_requires_foreground_and_connected() {
    let mut core = SessionCore::default();
    assert!(!core.input_available(true));
    core.connected = true;
    assert!(!core.input_available(false));
    assert!(core.input_available(true));
    core.connected = false;
    assert!(!core.input_available(true));
}

#[test]
fn raw_mouse_promotes_a_held_ctrl_only_for_button_down_or_scroll_on_the_selected_axis() {
    for (kind, dx, dy, promotes) in [
        (RC_MOUSE_BUTTON_DOWN, 0, 0, true),
        (RC_MOUSE_WHEEL_V, 0, -1, true),
        (RC_MOUSE_WHEEL_H, 1, 0, true),
        (RC_MOUSE_WHEEL_V, 1, 0, false),
        (RC_MOUSE_WHEEL_H, 0, -1, false),
        (RC_MOUSE_BUTTON_UP, 1, 1, false),
        (RC_MOUSE_MOVE, 1, 1, false),
        (RC_MOUSE_DELTA, 1, 1, false),
        (u8::MAX, 1, 1, false),
    ] {
        let mut input = input::Input::default();
        input.command(serde_json::from_value(json!({"op":"modifier_setup","token":1,
            "lock_window_ms":100000,"meta_taps_start":false})).unwrap());
        let action = |i: &mut input::Input, a| i.command(serde_json::from_value(
            json!({"op":"modifier_action","token":1,"action":a})
        ).unwrap());
        let gesture = action(&mut input, json!({"kind":"press","key":"ctrl"}))["gesture"].clone();
        let mut edges = vec![];
        for _ in 0..2 {
            promote_mouse_modifiers(&mut input, kind, dx, dy, |s, d| edges.push((s, d)));
        }
        let release = action(&mut input, json!({"kind":"release","key":"ctrl","gesture":gesture,"cancelled":false}));
        if promotes {
            assert_eq!(edges, [(0x1d, true)], "kind={kind}");
            assert_eq!(release["edges"], json!([["ctrl", false]]));
        } else {
            assert!(edges.is_empty(), "kind={kind}");
            assert_eq!(release["edges"], json!([]));
            assert_eq!(release["states"]["ctrl"], "armed");
        }
    }
}

#[test]
fn eight_modifiers_promote_independently_and_only_left_meta_taps_start() {
    fn action(i: &mut input::Input, a: serde_json::Value) -> serde_json::Value {
        i.command(serde_json::from_value(json!({"op":"modifier_action","token":1,"action":a})).unwrap())
    }
    let mut i = input::Input::default();
    i.command(serde_json::from_value(json!({"op":"modifier_setup","token":1,"lock_window_ms":100000,"meta_taps_start":true})).unwrap());
    for (key, edges, state) in [("meta", json!([["meta",true],["meta",false]]), "off"),
        ("right_meta", json!([]), "armed")] {
        let g = action(&mut i, json!({"kind":"press","key":key}))["gesture"].clone();
        let released = action(&mut i, json!({"kind":"release","key":key,"gesture":g,"cancelled":false}));
        assert_eq!(released["edges"], edges);
        assert_eq!(released["states"][key], state);
    }
    action(&mut i, json!({"kind":"release_armed"}));
    let keys = ["ctrl","alt","shift","meta","right_ctrl","right_alt","right_shift","right_meta"];
    let mut fingers = Vec::new();
    for key in keys {
        fingers.push(action(&mut i, json!({"kind":"press","key":key}))["gesture"].clone());
    }
    let mut wire = Vec::new();
    i.promote_pointer_modifiers(|s,d| wire.push((s,d)));
    assert_eq!(wire, [0x1d,0x38,0x2a,0xe05b,0xe01d,0xe038,0x36,0xe05c].map(|s|(s,true)));
    assert_eq!(action(&mut i, json!({"kind":"snapshot"}))["wire_down"], json!(keys));
    for (n,(key, gesture)) in keys.into_iter().zip(fingers).enumerate() {
        let released = action(&mut i, json!({"kind":"release","key":key,"gesture":gesture,"cancelled":false}));
        assert_eq!(released["edges"], json!([[key,false]]));
        assert_eq!(released["states"][key], "off");
        if n < 4 { assert_eq!(released["states"][keys[n+4]], "armed"); }
        assert_eq!(i.shift_down(), n < 6);
    }
}

#[test]
fn mapped_haptics_and_each_turbo_deadline_come_from_the_surface() {
    use rc_mobile::input::virtual_kbm::{Control, Haptic, Kind, Point, Trigger};
    use rc_proto::proto::TouchPhase::Down;
    let pulses = |seed: u64, level: Haptic, cue: u8| {
        let mut button = Control::new("key", Kind::Key, Point(50.,50.));
        button.rate_hz = 10;
        button.trigger = Trigger::Turbo;
        button.haptic = level;
        let mut s = surface::Surface::new(serde_json::from_value(json!({
            "mode":"direct","density":1,"slop":8,"pinch_slop":0,"testing":true,"jitter_seed":seed,
            "profile":{"id":"p","camera":"fps","sensitivity":1,"blank_left":false,"landscape":[button],"portrait":[]},
            "view":{"size":{"x":800,"y":400},"video":{"x":800,"y":400},"zoom":1,"pan":{"x":0,"y":0},
                "ime_lift_y":0,"cursor":{"x":0.5,"y":0.5},"precision_hover":false}
        })).unwrap()).unwrap();
        let blank = TouchContact { id:0, phase:Down, x:1000, y:1000 };
        let key = TouchContact { id:1, phase:Down, x:32768, y:32768 };
        let mut silent = |_| panic!("preview emitted a wire event");
        s.touch(&TouchFrame::new(vec![blank]).unwrap(), 0, &mut silent).unwrap();
        assert_eq!(s.tick(0, &mut silent).unwrap().haptics_cue, 4);
        s.touch(&TouchFrame::new(vec![TouchContact {phase:rc_proto::proto::TouchPhase::Up,..blank}, key]).unwrap(), 1, &mut silent).unwrap();
        let mut now = 1;
        let mut intervals = Vec::new();
        for _ in 0..24 {
            let down = s.tick(now, &mut silent).unwrap();
            assert_eq!(down.haptics_cue, cue);
            let up = s.tick(down.next_deadline_ms, &mut silent).unwrap();
            let hold = down.next_deadline_ms - now;
            let gap = up.next_deadline_ms - down.next_deadline_ms;
            assert!((36..=48).contains(&hold) && (49..=67).contains(&gap), "{hold}/{gap}");
            assert_eq!(up.haptics_cue, 0);
            intervals.push((hold,gap));
            now = up.next_deadline_ms;
        }
        intervals
    };
    let a = pulses(0, Haptic::Light, 1);
    assert!(a.windows(2).any(|w| w[0].0 != w[1].0));
    assert!(a.windows(2).any(|w| w[0].1 != w[1].1));
    assert_eq!(pulses(0, Haptic::Medium, 2), a);
    assert_ne!(pulses(1, Haptic::Strong, 3), a);
    assert_eq!(pulses(0, Haptic::Off, 0), a);
}

#[test]
fn preview_is_local_even_on_blank_space_and_snapshot_tracks_live_state() {
    use rc_mobile::input::virtual_kbm as vk;
    use rc_proto::proto::TouchPhase::{Down, Up};
    let fire = vk::Control::new("fire", vk::Kind::FireAim, vk::Point(50., 50.));
    let cfg = |testing| {
        serde_json::from_value(json!({
        "testing":testing,"mode":"direct","density":1,"slop":8,"pinch_slop":0,
        "profile":{"id":"p","camera":"passthrough","sensitivity":1,"blank_left":false,"landscape":[fire],"portrait":[]},
        "view":{"size":{"x":800,"y":400},"video":{"x":800,"y":400},"zoom":1,"pan":{"x":0,"y":0},
            "ime_lift_y":0,"cursor":{"x":0.5,"y":0.5},"precision_hover":false}
    })).unwrap()
    };
    let frame = |x, y, phase| TouchFrame::new(vec![TouchContact { id: 0, phase, x, y }]).unwrap();
    let mut s = surface::Surface::new(cfg(true)).unwrap();
    let mut silent = |_| panic!("preview sent an event");
    s.touch(&frame(32767, 32767, Down), 10, &mut silent)
        .unwrap();
    assert_eq!(s.snapshot()["pressed_ids"], json!(["fire"]));
    assert_eq!(s.snapshot()["is_aiming_or_firing"], true);
    assert_ne!(s.tick(11, &mut silent).unwrap().haptics_cue, 0);
    s.touch(&frame(32767, 32767, Up), 20, &mut silent).unwrap();
    assert_eq!(s.snapshot()["pressed_ids"], json!([]));
    assert_eq!(s.snapshot()["is_aiming_or_firing"], false);
    s.touch(&frame(8000, 8000, Down), 30, &mut silent).unwrap();
    s.tick(340, &mut silent).unwrap();
    s.touch(&frame(8000, 8000, Up), 341, &mut silent).unwrap();
    s.cursor_action(350, surface::CursorAction::Toggle, &mut silent)
        .unwrap();
    assert_eq!(s.snapshot()["effective_cursor_unlocked"], true);
    s.cancel(&mut silent);

    let mut real = surface::Surface::new(cfg(false)).unwrap();
    real.touch(&frame(8000, 8000, Down), 3, &mut |_| {})
        .unwrap();
    real.tick(303, &mut |_| {}).unwrap();
    let hold = real.snapshot()["hold"].clone();
    assert!((hold["x"].as_f64().unwrap() - 8000. * 800. / 65535.).abs() < 0.001);
    assert!((hold["y"].as_f64().unwrap() - 8000. * 400. / 65535.).abs() < 0.001);
    real.touch(&frame(8000, 8000, Up), 304, &mut |_| {})
        .unwrap();
    assert!(real.snapshot()["hold"].is_null());
}

#[test]
fn confirmed_tap_replaces_ordinary_up_with_single_ticketed_ime_tap_up() {
    use rc_proto::proto::TouchPhase::{Down, Up};

    #[derive(Debug, PartialEq)]
    enum Rec {
        Move(u16, u16),
        Button(u8, bool),
        ImeTapUp(u32),
    }
    #[derive(Default)]
    struct Log(Vec<Rec>);
    impl surface::WireSink for Log {
        fn mouse_move(&mut self, x: u16, y: u16) { self.0.push(Rec::Move(x, y)); }
        fn mouse_button(&mut self, b: u8, d: bool) { self.0.push(Rec::Button(b, d)); }
        fn ime_tap_up(&mut self, seq: u32) { self.0.push(Rec::ImeTapUp(seq)); }
        fn key(&mut self, _: u16, _: bool) {}
        fn wheel(&mut self, _: i16, _: bool) {}
        fn mouse_delta(&mut self, _: i16, _: i16) {}
        fn release_input(&mut self) {}
        fn pen(&mut self, _: rc_mobile::input::gesture::Pen) {}
    }

    let frame = |x, y, phase| TouchFrame::new(vec![TouchContact { id: 0, phase, x, y }]).unwrap();
    for mode in ["direct", "trackpad"] {
        for (auto_ime, probe_blocked) in [(true, false), (false, false), (true, true)] {
            let cfg: surface::Config = serde_json::from_value(json!({
                "mode": mode, "probe_blocked": probe_blocked, "density": 1, "slop": 8, "pinch_slop": 0, "profile": null,
                "view": {"size":{"x":800,"y":400},"video":{"x":800,"y":400},"zoom":1,"pan":{"x":0,"y":0},
                         "ime_lift_y":0,"cursor":{"x":0.5,"y":0.5},"precision_hover":false}
            })).unwrap();
            let mut s = surface::Surface::new(cfg).unwrap();
            let mut input = input::Input::default();
            input.command(serde_json::from_value(json!({
                "op":"auto_ime_setup","token":1,"enabled":auto_ime,"bar_open":false
            })).unwrap());

            input.probe(77, 0.1, 0.2); // Last sequence allocated by the native multitouch adapter.
            assert_eq!(s.probe_blocked, probe_blocked);
            let mut log = Log::default();
            let mut ui = Vec::new();
            s.touch(&frame(32767, 32767, Down), 1, &mut |e| e.send(&mut log, 1, &mut input, probe_blocked, &mut ui)).unwrap();
            s.touch(&frame(32767, 32767, Up), 51, &mut |e| e.send(&mut log, 1, &mut input, probe_blocked, &mut ui)).unwrap();
            s.tick(250, &mut |e| e.send(&mut log, 1, &mut input, probe_blocked, &mut ui)).unwrap();

            let downs = log.0.iter().filter(|r| matches!(r, Rec::Button(0, true))).count();
            let ups = log.0.iter().filter(|r| matches!(r, Rec::Button(0, false))).count();
            let tickets: Vec<u32> = log.0.iter().filter_map(|r| match r { Rec::ImeTapUp(n) => Some(*n), _ => None }).collect();
            assert_eq!(downs, 1, "mode={mode} auto_ime={auto_ime}");
            assert_eq!(ui.len(), 1);
            assert_eq!(ui[0]["op"], "confirmed_tap");
            if auto_ime && !probe_blocked {
                assert_eq!(ups, 0, "mode={mode} must not send ordinary up alongside ime_tap_up");
                assert_eq!(tickets.len(), 1, "mode={mode} must emit exactly one ime_tap_up");
                assert_eq!(tickets, vec![78]);
                assert_eq!(ui[0]["seq"], tickets[0]);
                let opened = input.target(tickets[0], 42).expect("anchor recorded in AutoImePolicy");
                assert_eq!(opened["open"], true);
                assert_eq!(opened["field"], 42);
                assert!((opened["x"].as_f64().unwrap() - 0.5).abs() < 0.01);
                assert!((opened["y"].as_f64().unwrap() - 0.5).abs() < 0.01);
            } else {
                assert!(ui[0]["seq"].is_null());
                assert_eq!(ups, 1, "mode={mode} must send one ordinary up when auto_ime is off");
                assert!(tickets.is_empty(), "mode={mode} must emit 0 ime_tap_up when auto_ime is off");
            }
        }
    }
}

mod pointer_order {
    use super::*;
    use rc_proto::proto::TouchPhase::{Down, Move, Up};
    use std::cell::RefCell;

    #[derive(Debug, PartialEq)]
    enum Edge { Retire, Confirmed, PinchEnded, RightClick, Key(u16, bool), Move, Button(u8, bool), Wheel(bool) }

    struct Log<'a>(&'a RefCell<Vec<Edge>>);
    impl surface::WireSink for Log<'_> {
        fn mouse_move(&mut self, _: u16, _: u16) { self.0.borrow_mut().push(Edge::Move); }
        fn mouse_button(&mut self, b: u8, d: bool) { self.0.borrow_mut().push(Edge::Button(b, d)); }
        fn key(&mut self, s: u16, d: bool) { self.0.borrow_mut().push(Edge::Key(s, d)); }
        fn wheel(&mut self, units: i16, h: bool) {
            assert_ne!(units, 0);
            self.0.borrow_mut().push(Edge::Wheel(h));
        }
        fn ime_tap_up(&mut self, _: u32) { panic!("Auto-IME disabled"); }
        fn mouse_delta(&mut self, _: i16, _: i16) { panic!("unexpected relative motion"); }
        fn release_input(&mut self) { panic!("unexpected release"); }
        fn pen(&mut self, _: rc_mobile::input::gesture::Pen) { panic!("unexpected pen"); }
    }

    fn bound(mode: &str) -> surface::Surface {
        surface::Surface::new(serde_json::from_value(json!({
            "mode":mode,"density":1,"slop":8,"pinch_slop":0,"profile":null,
            "view":{"size":{"x":800,"y":400},"video":{"x":800,"y":400},"zoom":2,"pan":{"x":0,"y":0},
                "ime_lift_y":0,"cursor":{"x":0.5,"y":0.5},"precision_hover":false}
        })).unwrap()).unwrap()
    }

    #[test]
    fn view_updates_require_an_input_ready_bound_session() {
        let cfg = live_geometry::config();
        let v = serde_json::from_value(cfg["view"].clone()).unwrap();
        let core = Mutex::new(SessionCore::default());
        let trace = RefCell::default();
        let update = |current: bool, foreground: bool| surface::route_with(
            1, None, |s, send| s.update_view(v, None, send),
            || input_guard(current.then(|| core.lock().unwrap()), foreground),
            &mut Log(&trace), |_| panic!("geometry update emitted a patch"),
        );
        assert_eq!(update(false, true), Err(RC_ERR_STALE_TOKEN));
        core.lock().unwrap().surface = Some(bound("direct"));
        core.lock().unwrap().connected = true;
        assert_eq!(update(true, false), Err(RC_ERR_REJECTED));
        assert_eq!(update(true, true), Ok(()));
        core.lock().unwrap().connected = false;
        assert_eq!(update(true, true), Err(RC_ERR_REJECTED));
        core.lock().unwrap().connected = true;
        core.lock().unwrap().surface = None;
        assert_eq!(update(true, true), Err(RC_ERR_REJECTED));
        assert!(trace.borrow().is_empty());
    }

    #[test]
    fn only_input_ready_unbound_session_returns_native_tick() {
        let core = Mutex::new(SessionCore::default());
        let trace = RefCell::default();
        let native = RcFrameEffects { viewport_scale: 1., ..Default::default() };
        let tick = |current: bool, foreground: bool| surface::route_with(
            1, Some(native), |s, send| s.tick(42, send),
            || input_guard(current.then(|| core.lock().unwrap()), foreground),
            &mut Log(&trace), |_| panic!("idle tick emitted a patch"),
        );
        assert_eq!(tick(false, true), Err(RC_ERR_STALE_TOKEN));
        core.lock().unwrap().connected = true;
        assert_eq!(tick(true, false), Err(RC_ERR_REJECTED));
        assert_eq!(tick(true, true), Ok(native));
        core.lock().unwrap().surface = Some(bound("direct"));
        assert_eq!(tick(true, true), Ok(RcFrameEffects { viewport_scale: 2., ..native }));
        core.lock().unwrap().connected = false;
        assert_eq!(tick(true, true), Err(RC_ERR_REJECTED));
        assert!(trace.borrow().is_empty());
    }

    struct Case { core: Mutex<SessionCore>, trace: RefCell<Vec<Edge>>, gesture: u64 }

    impl Case {
        fn new(mode: &str) -> Self {
            let mut core = SessionCore { surface: Some(bound(mode)), ..Default::default() };
            for cmd in [
                json!({"op":"auto_ime_setup","token":1,"enabled":false,"bar_open":false}),
                json!({"op":"modifier_setup","token":1,"lock_window_ms":100000,"meta_taps_start":false}),
            ] {
                assert_eq!(core.input.command(serde_json::from_value(cmd).unwrap())["ok"], true);
            }
            let pressed = core.input.command(serde_json::from_value(json!({
                "op":"modifier_action","token":1,"action":{"kind":"press","key":"ctrl"}
            })).unwrap());
            Self { core: Mutex::new(core), trace: RefCell::default(), gesture: pressed["gesture"].as_u64().unwrap() }
        }
        fn route<T>(&self, f: impl FnOnce(&mut surface::Surface, &mut dyn FnMut(surface::Event)) -> Result<T,i32>,
                    mut on_retire: impl FnMut()) -> Result<T,i32> {
            surface::route_with(1, None, f, || Ok(self.core.lock().unwrap()), &mut Log(&self.trace), |p| {
                assert!(self.core.try_lock().is_ok(), "platform callback ran inside the session lock");
                assert_eq!(p["token"], 1);
                match p["op"].as_str() {
                    Some("retire_preedit") => {
                        self.trace.borrow_mut().push(Edge::Retire);
                        on_retire();
                    }
                    Some("click_feedback") => {
                        assert_eq!(p["button"], 1);
                        for coord in ["x", "y"] {
                            assert!((p[coord].as_f64().unwrap() - 0.5).abs() < 0.0001);
                        }
                        self.trace.borrow_mut().push(Edge::RightClick);
                    }
                    Some("confirmed_tap") => self.trace.borrow_mut().push(Edge::Confirmed),
                    Some("pinch_ended") => self.trace.borrow_mut().push(Edge::PinchEnded),
                    _ => panic!("unexpected input patch: {p}"),
                }
            })
        }
        fn touch(&self, phase: rc_proto::proto::TouchPhase, points: &[(u16,u16)], ms: i64) {
            let frame = TouchFrame::new(points.iter().enumerate().map(|(id, &(x,y))|
                TouchContact { id:id as u8, x, y, phase }).collect()).unwrap();
            self.route(|s, send| s.touch(&frame, ms, send), || {}).unwrap();
        }
        fn release(&self) -> serde_json::Value {
            self.core.lock().unwrap().input.command(serde_json::from_value(json!({
                "op":"modifier_action","token":1,"action":{
                    "kind":"release","key":"ctrl","gesture":self.gesture,"cancelled":false}
            })).unwrap())["edges"].clone()
        }
    }

    fn gesture(mode: &str, drag: bool, expected: &[Edge]) {
        let c = Case::new(mode);
        let start = [(32767,32767)];
        let end = if drag { [(40000,32767)] } else { start };
        c.touch(Down, &start, 1);
        if drag { c.touch(Move, &end, 17); }
        c.touch(Up, &end, 51);
        c.route(|s, send| s.tick(250, send), || {}).unwrap();
        assert_eq!(c.trace.borrow().as_slice(), expected);
        assert_eq!(c.release(), if drag { json!([]) } else { json!([["ctrl",false]]) });
    }

    const TAP: &[Edge] = &[Edge::Retire, Edge::Key(0x1d,true), Edge::Move,
        Edge::Button(0,true), Edge::Button(0,false), Edge::Confirmed];
    #[test] fn direct_tap() { gesture("direct", false, TAP); }
    #[test] fn direct_pan() { gesture("direct", true, &[]); }
    #[test] fn trackpad_tap() { gesture("trackpad", false, TAP); }
    #[test] fn trackpad_move() { gesture("trackpad", true, &[Edge::Move]); }

    #[test]
    fn two_fingers_right_click_after_retire_and_pulse_once() {
        for mode in ["direct", "trackpad"] {
            let c = Case::new(mode);
            let points = [(16000,32768),(49535,32768)];
            c.touch(Down, &points, 0);
            c.touch(Up, &points, 30);
            let tick = |ms| c.route(|s, send| s.tick(ms, send), || {}).unwrap();
            assert_eq!(tick(32).haptics_cue, 5);
            assert_eq!(tick(48).haptics_cue, 0);
            assert_eq!(*c.trace.borrow(), [Edge::Retire, Edge::Key(0x1d,true), Edge::Move,
                Edge::Button(1,true), Edge::Button(1,false), Edge::RightClick]);
        }
    }

    #[test]
    fn long_press_pulses_only_on_arm_but_right_clicks_on_lift() {
        for (mode, arm) in [("direct", 300), ("trackpad", 500)] {
            let c = Case::new(mode);
            let tick = |ms| c.route(|s, send| s.tick(ms, send), || {}).unwrap().haptics_cue;
            c.touch(Down, &[(32768,32768)], 0);
            let snapshot = || c.route(|s, _| Ok(s.snapshot()), || {}).unwrap();
            assert_eq!(snapshot()["pending_hold"][1], arm);
            assert_eq!(tick(arm - 1), 0);
            assert_eq!(tick(arm), 2);
            assert_eq!(snapshot()["hold_cue"], true);
            assert!(snapshot()["pending_hold"].is_null());
            assert!(c.trace.borrow().is_empty());
            c.touch(Up, &[(32768,32768)], arm + 1);
            assert_eq!(tick(arm + 1), 0);
            assert_eq!(snapshot()["hold_cue"], false);
            assert_eq!(*c.trace.borrow(), [Edge::Retire, Edge::Key(0x1d,true), Edge::Move,
                Edge::Button(1,true), Edge::Button(1,false), Edge::RightClick]);
        }
    }

    #[test]
    fn pinch_end_is_a_single_ui_event_only_after_a_recognized_pinch() {
        for mode in ["direct", "trackpad"] {
            for cancel in [false, true] {
                let c = Case::new(mode);
                c.touch(Down, &[(18000,32000),(46000,32000)], 0);
                c.touch(Move, &[(16000,32000),(48000,32000)], 16);
                assert!(c.trace.borrow().is_empty());
                if cancel {
                    c.touch(rc_proto::proto::TouchPhase::Cancel, &[(16000,32000),(48000,32000)], 20);
                } else {
                    c.touch(Up, &[(16000,32000),(48000,32000)], 20);
                }
                let fx = c.route(|s, send| s.tick(40, send), || {}).unwrap();
                assert!(fx.viewport_scale > 1.0, "mode={mode} should zoom local viewport");
                assert_eq!(*c.trace.borrow(), [Edge::PinchEnded]);
            }
        }
    }

    #[test]
    fn direct_drag_projects_live_finger_dp_and_clears_on_lift_or_cancel() {
        for finish in [Up, rc_proto::proto::TouchPhase::Cancel] {
            let c = Case::new("direct");
            let snapshot = || c.route(|s, _| Ok(s.snapshot()), || {}).unwrap();
            c.touch(Down, &[(32767,32767)], 0);
            c.route(|s, send| s.tick(300, send), || {}).unwrap();
            assert!(!snapshot()["hold"].is_null());
            assert!(snapshot()["direct_drag"].is_null());
            for (x, y, ms) in [(40000,32000,316),(44000,36000,332)] {
                c.touch(Move, &[(x,y)], ms);
                let p = &snapshot()["direct_drag"];
                assert!((p["x"].as_f64().unwrap() - f64::from(x)*800./65535.).abs() < 0.001);
                assert!((p["y"].as_f64().unwrap() - f64::from(y)*400./65535.).abs() < 0.001);
                assert!(snapshot()["hold"].is_null());
            }
            c.touch(finish, &[(44000,36000)], 333);
            assert!(snapshot()["direct_drag"].is_null());
            assert_eq!(c.trace.borrow().last(), Some(&Edge::Button(0,false)));
        }
        let c = Case::new("trackpad");
        c.touch(Down, &[(32000,32000)], 0);
        c.touch(Up, &[(32000,32000)], 10);
        c.touch(Down, &[(32000,32000)], 50);
        c.touch(Move, &[(42000,32000)], 60);
        assert!(c.trace.borrow().contains(&Edge::Button(0,true)));
        assert!(c.route(|s, _| Ok(s.snapshot()), || {}).unwrap()["direct_drag"].is_null());
    }

    #[test]
    fn trackpad_drag_releases_on_lift_without_extra_brake_up() {
        let c = Case::new("trackpad");
        let a = [(32000,32000)];
        let b = [(34000,32000)];
        c.touch(Down, &a, 0);
        c.touch(Up, &a, 10);
        c.touch(Down, &a, 20);
        c.touch(Move, &b, 40);
        c.touch(Up, &b, 50);
        assert_eq!(*c.trace.borrow(), [Edge::Retire, Edge::Key(0x1d,true), Edge::Move, Edge::Button(0,true), Edge::Move, Edge::Button(0,false)]);
        c.trace.borrow_mut().clear();
        for _ in 0..2 { c.route(|s, send| { s.brake(send); Ok(()) }, || {}).unwrap(); }
        assert_eq!(c.route(|s, send| s.tick(400, send), || {}).unwrap().next_deadline_ms, 0);
        assert!(c.trace.borrow().is_empty());
    }

    #[test]
    fn trackpad_swipes_send_complete_scan_code_chords_in_reverse_release_order() {
        let cases: &[(usize, i32, i32, &[u16])] = &[
            (3,0,-6000,&[0xE05B, 0x0F]), (3,0,6000,&[0xE05B, 0x20]),
            (3,5000,0,&[0x38, 0x0F]), (3,-5000,0,&[0x38, 0x2A, 0x0F]),
            (4,-5000,0,&[0x1D, 0xE05B, 0xE04D]), (4,5000,0,&[0x1D, 0xE05B, 0xE04B]),
        ];
        for &(n, dx, dy, codes) in cases {
            let c = Case::new("trackpad");
            let points = |dx,dy| (0..n).map(|i| ((18000 + i as i32 * 3000 + dx) as u16,
                                                   (24000 + dy) as u16)).collect::<Vec<_>>();
            c.touch(Down, &points(0,0), 0);
            c.touch(Move, &points(dx,dy), 16);
            assert_eq!(c.route(|s, send| s.tick(16, send), || {}).unwrap().haptics_cue, 5);
            c.touch(Move, &points(dx*2,dy*2), 32);
            c.touch(Up, &points(dx*2,dy*2), 48);
            let edges: Vec<_> = codes.iter().map(|&k| Edge::Key(k,true))
                .chain(codes.iter().rev().map(|&k| Edge::Key(k,false))).collect();
            assert_eq!(*c.trace.borrow(), edges);
        }
    }

    #[test]
    fn wheel_promotes_once_without_retiring_preedit() {
        let c = Case::new("trackpad");
        let snapshot = || c.core.lock().unwrap().input.command(serde_json::from_value(json!({
            "op":"modifier_action","token":1,"action":{"kind":"snapshot"}
        })).unwrap());
        assert_eq!(snapshot()["wire_down"], json!([]));
        c.touch(Down, &[(10000,20000),(20000,20000)], 0);
        c.touch(Move, &[(10000,17500),(20000,17500)], 16);
        c.touch(Move, &[(10000,15000),(20000,15000)], 32);
        assert_eq!(c.trace.borrow().as_slice(), &[Edge::Key(0x1d,true), Edge::Wheel(false), Edge::Wheel(false)]);
        assert_eq!(snapshot()["states"]["ctrl"], "armed");
        assert_eq!(snapshot()["wire_down"], json!(["ctrl"]));
        assert_eq!(c.release(), json!([["ctrl",false]]));
        assert_eq!(snapshot()["wire_down"], json!([]));
    }

    #[test]
    fn reentrant_input_cannot_overtake_the_click_or_end_an_unrelated_key_chord() {
        let c = Case::new("direct");
        let cmd = |a| c.core.lock().unwrap().input.command(serde_json::from_value(json!({
            "op":"modifier_action","token":1,"action":a
        })).unwrap());
        let alt = cmd(json!({"kind":"press","key":"alt"}));
        cmd(json!({"kind":"release","key":"alt","gesture":alt["gesture"],"cancelled":false}));
        // An active companion key owns its one-shot Alt. A pointer must not send Alt-up.
        assert_eq!(cmd(json!({"kind":"begin_chord","consume_one_shots":true}))["edges"],
                   json!([["ctrl",true],["alt",true]]));
        c.touch(Down, &[(32767,32767)], 1);
        let up = TouchFrame::new(vec![TouchContact { id:0, x:32767, y:32767, phase:Up }]).unwrap();
        c.route(|s, send| s.touch(&up, 51, send), || {
            c.route(|_, send| { send(surface::Event::Key(0x20,true)); Ok(()) }, || {}).unwrap();
            assert_eq!(c.trace.borrow().as_slice(), &[Edge::Retire]);
        }).unwrap();
        assert_eq!(c.trace.borrow().as_slice(), &[Edge::Retire, Edge::Move, Edge::Button(0,true),
            Edge::Button(0,false), Edge::Key(0x20,true), Edge::Confirmed]);
        assert_eq!(cmd(json!({"kind":"end_chord"}))["edges"], json!([["alt",false]]));
        assert_eq!(c.release(), json!([["ctrl",false]]));
    }

    #[test]
    fn callback_rebind_cancels_old_click_before_any_wire_edge() {
        let c = Case::new("direct");
        c.touch(Down, &[(32767,32767)], 1);
        let up = TouchFrame::new(vec![TouchContact { id:0, x:32767, y:32767, phase:Up }]).unwrap();
        let status = c.route(|s, send| s.touch(&up, 51, send), || {
            c.core.lock().unwrap().surface = Some(bound("direct"));
        });
        assert_eq!(status, Err(RC_ERR_REJECTED));
        assert_eq!(c.trace.borrow().as_slice(), &[Edge::Retire]);
        assert_eq!(c.release(), json!([]));
    }
}

fn preview_open(level: rc_mobile::input::virtual_kbm::Haptic) -> serde_json::Value {
    use rc_mobile::input::virtual_kbm as vk;
    let mut key = vk::Control::new("key", vk::Kind::Key, vk::Point(50., 50.));
    key.haptic = level;
    key.trigger = vk::Trigger::Turbo;
    json!({"kind":"open","profile":{"id":"local","camera":"fps","sensitivity":1,"blank_left":false,
        "landscape":[key],"portrait":[]},"viewport":{"width_px":800,"height_px":400,"density":2,
        "portrait":false},"jitter_seed":42})
}

fn preview_touch(phase: &str, x: f32, ms: i64) -> serde_json::Value {
    json!({"kind":"touch","contacts":[{"id":31,"phase":phase,"x_px":x,"y_px":200}],"now_ms":ms})
}

#[test]
fn preview_reducer_returns_only_local_effects_and_owns_its_deadlines() {
    use rc_mobile::input::virtual_kbm::Haptic::*;
    // This is the whole preview dependency graph: local UI ownership, no session or sink.
    let mut drafts = editor::Drafts::default();
    let mut call = |action| drafts.command(None, serde_json::from_value(json!({
        "op":"vkbm_preview","token":0,"action":action
    })).unwrap());
    let tick = |ms:i64| json!({"kind":"tick","now_ms":ms});
    for (level, cue) in [(Off,0), (Light,1), (Medium,2), (Strong,3)] {
        assert_eq!(call(preview_open(level)), json!({"ok":true}));
        assert_eq!(call(preview_touch("down", 400., 5))["ok"], true);
        assert_eq!(call(json!({"kind":"snapshot"}))["snapshot"]["pressed_ids"], json!(["key"]));
        let pulse = call(tick(5));
        assert_eq!(pulse["haptics_cue"], cue);
        let deadline = pulse["next_deadline_ms"].as_i64().unwrap();
        assert!(deadline > 5);
        let off = call(tick(deadline));
        assert_eq!(off["haptics_cue"], 0);
        let next = off["next_deadline_ms"].as_i64().unwrap();
        assert!(next > deadline);
        assert_eq!(call(tick(next))["haptics_cue"], cue);
        assert_eq!(call(preview_touch("move", 405., next))["ok"], true);
        assert_eq!(call(preview_touch("up", 405., next))["ok"], true);
        let end = call(tick(next));
        assert_eq!(end["snapshot"]["pressed_ids"], json!([]));
        assert_eq!(end["next_deadline_ms"], 0);
        assert_eq!(end["haptics_cue"], 0);
        assert_eq!(call(tick(next-1))["ok"], false);
        assert_eq!(call(preview_touch("down", 20., next))["ok"], true);
        assert_eq!(call(tick(next))["haptics_cue"], 4);
        assert_eq!(call(preview_touch("cancel", 20., next))["ok"], true);
        assert_eq!(call(tick(next))["next_deadline_ms"], 0);
        assert_eq!(call(json!({"kind":"cursor_toggle","now_ms":next}))["ok"], true);
        assert_eq!(call(tick(next))["snapshot"]["effective_cursor_unlocked"], true);
        assert_eq!(call(json!({"kind":"close"}))["ok"], true);
        assert_eq!(call(tick(next))["ok"], false);
    }
}

#[test]
fn wave4_c_dispatch_and_patch_contract() {
    use serde_json::Value;
    use std::{ffi::CString, time::{SystemTime, UNIX_EPOCH}};
    let _guard = tests::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let call = |v:Value| dispatch(&v.to_string());
    call(json!({"op":"shutdown"}));
    static LOG: Mutex<Vec<(u32,Value)>> = Mutex::new(Vec::new());
    const A: &str = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
    const B: &str = "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c";
    fn connect(token:u64, id:&str) -> Value {
        dispatch(&json!({"op":"connect","token":token,"id":id,"fit_w":800,"fit_h":600,"fps":30,
            "relay_only":false,"relay_tcp":true,"screen_w":800,"screen_h":600,"screen_hz":60,"watch_windows":0}).to_string())
    }
    fn session(token:u64, event:Value)->Value {
        dispatch(&json!({"op":"ui_session","token":token,"event":event}).to_string())
    }
    fn preview(token:u64, action:Value) -> Value {
        dispatch(&json!({"op":"vkbm_preview","token":token,"action":action}).to_string())
    }
    fn exercise_preview(token:u64) -> Value {
        let open = preview(token, preview_open(rc_mobile::input::virtual_kbm::Haptic::Strong));
        let down = preview(token, preview_touch("down", 400., 1));
        let tick = preview(token, json!({"kind":"tick","now_ms":1}));
        json!([open["ok"],down["ok"],tick["ok"],tick["snapshot"]["pressed_ids"],tick["haptics_cue"],
            tick["next_deadline_ms"].as_i64().is_some_and(|ms| ms>1)])
    }
    fn record(k:&str,v:Value){ LOG.lock().unwrap().push((0,json!({"k":k,"v":v}))); }
    extern "C" fn collect(_: *mut c_void, domain:u32, ptr:*const c_char, len:usize) {
        let p:Value=serde_json::from_slice(unsafe{slice::from_raw_parts(ptr.cast::<u8>(),len)}).unwrap();
        LOG.lock().unwrap().push((domain,p.clone()));
        // Real connect/overlap/leave, reentrant before either ready channel opens: no target is dialed.
        if domain != RC_DOMAIN_VDISPLAY || p["op"]!="pref" {return;}
        let cb=with_runtime(|rt|rt.callback).unwrap();
        match p["token"].as_u64() {
            Some(101) => {
                let edit = |action: Value| dispatch(&json!({"op":"vkbm_edit","token":101,"action":action}).to_string());
                // Current generation, before connection or any host lock report.
                record("local_open", edit(json!({"kind":"open","controls":[]})));
                record("before_consent", json!(rc_feed_key(101, 0x20, 1)));
                cb.on_session_state(101,"connected","");
                record("local_add", edit(json!({"kind":"add","control":"key"})));
                record("unknown_lock", json!(rc_feed_key(101, 0x20, 1)));
                record("unknown_preview", exercise_preview(101));
                cb.on_monitors(101,r#"[{"id":"a","index":0,"name":"Twin"},{"id":"b","index":1,"name":"Twin"}]"#,0);
                cb.on_windows(101,r#"[{"hwnd":18446744073709551615}]"#);
                record("resolve",session(101,json!({"action":"resolve_display","id":"b"})));
                record("full",session(101,json!({"action":"fullscreen","hwnd":"18446744073709551615"})));
                record("page",session(101,json!({"action":"open_page","page":"audio"})));
                for (k,stage,v) in [("preview1","preview",39),("preview2","preview",42),("finish","finish",0),("late","dispose",0)] {
                    record(k,session(101,json!({"action":"edit","control":"volume","stage":stage,"value":v})));
                }
                {
                    let mut c = cb.core.lock().unwrap();
                    c.token = 101;
                    c.connected = true;
                    c.surface = Some(surface::Surface::new(serde_json::from_value(live_geometry::config()).unwrap()).unwrap());
                    c.input.command(serde_json::from_value(json!({"op":"modifier_setup","token":101,"lock_window_ms":380,"meta_taps_start":false})).unwrap());
                    c.input.command(serde_json::from_value(json!({"op":"modifier_action","token":101,"action":{"kind":"lock","key":"ctrl"}})).unwrap());
                }
                cb.on_lock_state(101,true,false);
                {
                    let mut c = cb.core.lock().unwrap();
                    let active = json!([
                        c.surface.is_some(),
                        c.input_available(true),
                        c.input.modifiers_down(),
                        c.input.command(serde_json::from_value(json!({"op":"set_gyro","token":101,"mode":"mouse","sensitivity":1})).unwrap())["ok"],
                        input_guard(Some(c), true).is_ok(),
                    ]);
                    record("locked_active", active);
                }
                record("locked_edit", edit(json!({"kind":"undo"})));
                record("locked_preview", exercise_preview(101));
                let rejected: Vec<_> = [
                    json!({"op":"set_gyro","mode":"mouse","sensitivity":1}),
                    json!({"op":"ime_transition","intent":"open_direct"}),
                    json!({"op":"modifier_setup","lock_window_ms":380,"meta_taps_start":false}),
                    json!({"op":"modifier_action","action":{"kind":"snapshot"}}),
                    json!({"op":"auto_ime_setup","enabled":true,"bar_open":false}),
                    json!({"op":"auto_ime_dismiss"}), json!({"op":"auto_ime_invalidate"}),
                ].into_iter().map(|mut req| {
                    req["token"] = json!(101);
                    dispatch(&req.to_string())
                }).collect();
                record("locked_commands", json!(rejected));
                record("locked_remote", json!([
                    rc_feed_key(101,0x20,1), rc_feed_mouse(101,RC_MOUSE_MOVE,1,1,0,0,0,0),
                    rc_feed_stylus(101,1,1,1,0,0,0,0,0),
                    unsafe { rc_feed_touch(101, std::ptr::null(), 0, 0) },
                    unsafe { rc_feed_text(101,b"a".as_ptr(),1) },
                    rc_feed_gamepad(101,0,1,0,0,0,0,0,0,0), rc_feed_gyro(101,0.,0.,0.,0.01,0),
                    unsafe { rc_ime_event(101,RC_IME_COMMIT_TEXT,b"a".as_ptr(),1) },
                ]));
                record("cannot_unlock",session(101,json!({"action":"unlock_view","saved":{"kind":"pin","automatic":true}})));
                cb.on_session_state(101,"disconnected","");
                record("disconnected_edit", edit(json!({"kind":"redo"})));
                record("connect_b",connect(102,B));
            }
            Some(102) => {
                record("new_preview", preview(102, json!({"kind":"snapshot"})));
                record("stale_preview", preview(101, json!({"kind":"cursor_toggle","now_ms":2})));
                record("new_draft", dispatch(r#"{"op":"vkbm_edit","token":102,"action":{"kind":"snapshot"}}"#));
                cb.on_session_state(102,"waiting_consent","");
                cb.on_privacy_screen_state(102,true,"",false,true);
                cb.on_lock_state(102,true,true);
                cb.on_session_state(101,"error","LATE-A");
                cb.on_lock_state(101,false,false);
                cb.on_monitors(101,"[]",-1);
                record("old",session(101,json!({"action":"hub"})));
                record("late_leave",dispatch(r#"{"op":"ui_disconnect","token":101}"#));
                record("b",dispatch(r#"{"op":"ui_snapshot"}"#));
                record("vault",session(102,json!({"action":"unlock_view","saved":{"kind":"pin","automatic":false}})));
                record("exit",dispatch(r#"{"op":"ui_disconnect","token":102}"#));
            }
            _=>{}
        }
    }
    let temp=std::env::temp_dir().join(format!("rc-wave4-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir_all(&temp).unwrap();
    let config=CString::new(json!({"platform":"android","files_dir":temp,"device_name":"fixture","audio_allowed":false}).to_string()).unwrap();
    let init=|| unsafe {rc_init(config.as_ptr(),RcCallbacksV2{on_state_patch:Some(collect),..Default::default()})};
    let logs=||LOG.lock().unwrap().clone();
    LOG.lock().unwrap().clear();
    assert_eq!(init(),RC_OK);
    let initial=json!({"layer":"devices","visibility":"foreground","session":null});
    assert!(logs().contains(&(RC_DOMAIN_UI,json!({"op":"ui","view":initial}))));
    assert_eq!(call(json!({"op":"ui_snapshot"})),json!({"ok":true,"view":initial,"rows":[]}));
    assert!(logs().iter().any(|(d,p)|*d==RC_DOMAIN_UI&&p["op"]=="mobile_prefs"&&p["migrated"]==false));
    let migrate=json!({"op":"migrate_mobile_prefs","source":"android","peers":[],"values":{"rc_settings":{"touch_mode":"direct"}}});
    assert_eq!(call(migrate.clone()),json!({"ok":true}));
    assert_eq!(call(json!({"op":"set_mobile_pref","setting":{"show_stats_hud":true}})),json!({"ok":true}));
    assert_eq!(call(json!({"op":"set_mobile_pref","setting":{"scroll_speed_pct":70}})),json!({"ok":true}));
    assert_eq!(call(json!({"op":"set_mobile_stream","peer":B,"overrides":{"fps":60,"relay_only":false,"relay_tcp":true}})),json!({"ok":true}));
    assert_eq!(call(json!({"op":"set_relay_tcp","relay_tcp":true})),json!({"ok":true}));
    assert_eq!(call(json!({"op":"get_mobile_stream","peer":B}))["stream"]["fps"],60);
    let guide=||call(json!({"op":"guide_decision","guide":"fullscreen_touch","legacy_settings":true}));
    assert_eq!(guide()["decision"],"mark_seen");
    assert_eq!(guide()["decision"],"already_seen");
    assert_eq!(call(json!({"op":"guide_replay"})),json!({"ok":true}));
    assert_eq!(guide()["decision"],"show");
    assert_eq!(call(json!({"op":"guide_seen","guide":"fullscreen_touch"})),json!({"ok":true}));
    assert_eq!(guide()["decision"],"already_seen");
    let mut prefs=call(json!({"op":"get_mobile_prefs"}));
    assert_eq!(prefs["prefs"]["touch_mode"],"direct");
    assert_eq!(prefs["prefs"]["show_stats_hud"],true);
    assert_eq!(prefs["prefs"]["scroll_speed_pct"],70);
    assert_eq!(prefs["prefs"]["trackpad_sensitivity_pct"],100);
    assert_eq!(prefs["migrated"],true);
    assert!(logs().contains(&(RC_DOMAIN_UI,json!({"op":"mobile_prefs","prefs":prefs["prefs"],"migrated":true}))));
    // An isolated surface consumes synthetic frames locally. No session or wire sink is installed.
    let mut cfg = live_geometry::config();
    cfg["mode"] = json!("trackpad");
    cfg["profile"] = Value::Null;
    with_runtime(|rt| rt.callback.core.lock().unwrap().surface =
        Some(surface::Surface::new(serde_json::from_value(cfg).unwrap()).unwrap())).unwrap();
    let mut shifts = Vec::new();
    for (i, (value, expected)) in [(0,50), (100,100), (600,500)].into_iter().enumerate() {
        assert_eq!(call(json!({"op":"set_mobile_pref","setting":{"trackpad_sensitivity_pct":value}})), json!({"ok":true}));
        let prefs = call(json!({"op":"get_mobile_prefs"}));
        assert_eq!(prefs["prefs"]["trackpad_sensitivity_pct"], expected);
        assert_eq!(prefs["prefs"]["scroll_speed_pct"], 70);
        shifts.push(with_runtime(|rt| {
            let mut core = rt.callback.core.lock().unwrap();
            let s = core.surface.as_mut().unwrap();
            s.cursor(0.5, 0.5);
            for (idx, (phase, x)) in [(rc_proto::proto::TouchPhase::Down, 12000),
                (rc_proto::proto::TouchPhase::Move, 13000), (rc_proto::proto::TouchPhase::Up, 13000)].into_iter().enumerate() {
                let frame = TouchFrame::new(vec![TouchContact { id: 0, phase, x, y: 32000 }]).unwrap();
                s.touch(&frame, (i as i64 * 100) + idx as i64 * 16, &mut |e| assert!(matches!(e, surface::Event::Move(..)))).unwrap();
            }
            s.snapshot()["cursor"]["x"].as_f64().unwrap() - 0.5
        }).unwrap());
    }
    assert!(shifts[1] > 0.);
    assert!((shifts[0] / shifts[1] - 0.5).abs() < 1e-5);
    assert!((shifts[2] / shifts[1] - 5.0).abs() < 1e-5);
    with_runtime(|rt| rt.callback.core.lock().unwrap().surface = None).unwrap();
    prefs["prefs"]["trackpad_sensitivity_pct"] = json!(500); // Expected persisted snapshot after restart.
    let offline = |action: Value| call(json!({"op":"vkbm_edit","token":0,"action":action}));
    assert_eq!(offline(json!({"kind":"open","controls":[]}))["ok"], true);
    let draft = offline(json!({"kind":"add","control":"wheel"}));
    assert_eq!(draft["selection"], "wheel1");
    let local_feedback = json!([true,true,true,["key"],3,true]);
    assert_eq!(exercise_preview(0), local_feedback);
    assert_eq!(connect(101,A)["ok"],false); // B replaced A; B itself left before activation.
    let log=logs();
    let event=|k:&str| log.iter().find(|(d,p)|*d==0 && p["k"]==k).unwrap().1["v"].clone();
    assert_eq!(event("local_open")["ok"], true);
    assert_eq!(event("local_add")["selection"], "key1");
    assert_eq!(event("locked_edit")["can_redo"], true);
    assert_eq!(event("disconnected_edit")["selection"], "key1");
    assert_eq!(event("new_draft")["error"], "editor not open");
    assert_eq!(event("unknown_preview"), local_feedback);
    assert_eq!(event("locked_preview"), local_feedback);
    assert_eq!(event("new_preview")["error"], "preview not open");
    assert_eq!(event("stale_preview")["error"], "stale token");
    assert_eq!(preview(0,json!({"kind":"snapshot"}))["snapshot"]["pressed_ids"], json!(["key"]));
    assert_eq!(preview(0,json!({"kind":"close"}))["ok"], true);
    // This reentrant fixture never installs a wire session. UI phase callbacks
    // alone must not make *any* of these remote inputs available.
    let cfg = live_geometry::config();
    assert_eq!(call(json!({"op":"input_surface_view","token":101,"view":cfg["view"]})),
               json!({"ok":false,"status":RC_ERR_STALE_TOKEN}));
    assert_eq!(event("before_consent"), RC_ERR_STALE_TOKEN);
    assert_eq!(event("unknown_lock"), RC_ERR_STALE_TOKEN);
    assert_eq!(event("locked_commands"), json!(vec![json!({"ok":false,"error":"stale token"}); 7]));
    assert_eq!(event("locked_remote"), json!(vec![RC_ERR_STALE_TOKEN; 8]));
    assert_eq!(offline(json!({"kind":"snapshot"})), draft);
    assert_eq!(call(json!({"op":"vkbm_edit","token":101,"action":{"kind":"close"}}))["ok"], false);
    assert_eq!(event("resolve"),json!({"ok":true,"index":1}));
    assert_eq!(event("full")["view"]["session"]["hwnd"],"18446744073709551615");
    assert_eq!(event("full")["view"]["layer"],"fullscreen");
    assert_eq!(event("page")["view"]["session"]["page"],"audio");
    assert_eq!(event("preview2"),json!({"ok":true,"preview":42}));
    assert_eq!(event("finish"),json!({"ok":true,"commit":42}));
    assert_eq!(event("late"),json!({"ok":true,"commit":null}));
    assert_eq!(event("old"),json!({"ok":false,"error":"stale token"}));
    assert_eq!(event("late_leave"),event("old"));
    assert!(log.iter().any(|(d,p)| *d==RC_DOMAIN_SECURITY && p["token"]==101 && p["op"]=="lock_state" && p["locked"]==true && p["can_unlock"]==false));
    assert_eq!(event("locked_active"), json!([true, true, true, true, true]));
    assert_eq!(event("cannot_unlock"),json!({"ok":true,"unlock":"locked_unavailable","saved":null}));
    assert_eq!(event("vault"),json!({"ok":true,"unlock":"locked","saved":{"kind":"pin","automatic":false}}));
    let bs=&event("b")["view"]["session"];
    assert_eq!((bs["peer_id"].as_str(),bs["token"].as_u64(),bs["phase"].as_str()),(Some(B),Some(102),Some("waiting_consent")));
    assert_eq!(bs["privacy"],json!({"allowed":false,"mode":"physical"}));
    assert_eq!(bs["display"],Value::Null);
    assert_eq!(event("exit"),json!({"ok":true}));
    let b_start=log.iter().position(|(d,p)|*d==RC_DOMAIN_VDISPLAY && p["token"]==102).unwrap();
    assert!(log[b_start..].iter().all(|(d,p)|*d==0 || p["token"]!=101));
    let cb=with_runtime(|rt|rt.callback).unwrap();
    let mut jobs=(1..=4).map(|n|json!({"job_id":n.to_string(),"updated_at_ms":n,"phase":"Completed","can_cancel":false,"can_retry":false})).collect::<Vec<_>>();
    let paths=[temp.join("a (1).jpg"),temp.join("b.png")];
    for (i,p) in paths.iter().enumerate(){std::fs::write(p,[i as u8]).unwrap();}
    jobs[3]["saved_file_paths"]=json!(paths);
    cb.on_file_transfers_updated(&serde_json::to_string(&jobs).unwrap());
    let transfer=logs().into_iter().rev().find(|(d,p)|*d==RC_DOMAIN_FILES&&p["op"]=="transfers").unwrap().1;
    assert_eq!(transfer["rows"],json!([["job","4"],["job","3"],["job","2"],["job","1"]]));
    let batch:Value=serde_json::from_str(transfer["data"].as_str().unwrap()).unwrap();
    assert_eq!(batch[3]["saved_file_paths"],json!(paths));
    assert_eq!(call(json!({"op":"ui_hide_job","id":"4"}))["rows"],json!([["job","3"],["job","2"],["job","1"]]));
    assert_eq!(call(json!({"op":"ui_file_texts","texts":[{"id":"4","updated_at_ms":5}]}))["rows"][0],json!(["text","4"]));
    jobs[3].as_object_mut().unwrap().remove("saved_file_paths"); jobs[3]["phase"]=json!("Reconnecting");
    cb.on_file_transfers_updated(&serde_json::to_string(&jobs).unwrap());
    assert_eq!(call(json!({"op":"ui_snapshot"}))["rows"],json!([["job","4"],["text","4"],["job","3"],["job","2"],["job","1"]]));
    drop(cb);
    assert_eq!(call(json!({"op":"shutdown"}))["ok"],true);
    LOG.lock().unwrap().clear();
    assert_eq!(init(),RC_OK);
    assert!(logs().contains(&(RC_DOMAIN_UI,json!({"op":"mobile_prefs","prefs":prefs["prefs"],"migrated":true}))));
    assert_eq!(call(json!({"op":"get_mobile_prefs"})),prefs);
    assert_eq!(guide()["decision"],"already_seen");
    let stream = call(json!({"op":"get_mobile_stream","peer":B}));
    assert_eq!(stream["stream"]["relay_tcp"], true);
    assert_eq!(stream["stream"]["relay_only"], false);
    assert_eq!(call(json!({"op":"get_mobile_stream","peer":A}))["stream"]["relay_tcp"], false);
    assert_eq!(call(json!({"op":"set_mobile_stream","peer":B,"overrides":null}))["ok"],true);
    assert_eq!(call(json!({"op":"get_mobile_stream","peer":B}))["stream"]["fps"],0);
    assert_eq!(call(json!({"op":"clear_mobile_prefs"}))["ok"],true);
    assert_eq!(call(migrate)["ok"],true);
    assert_eq!(call(json!({"op":"get_mobile_prefs"}))["prefs"]["touch_mode"],"trackpad");
    assert_eq!(call(json!({"op":"shutdown"}))["ok"],true);
    std::fs::remove_dir_all(temp).unwrap();
}

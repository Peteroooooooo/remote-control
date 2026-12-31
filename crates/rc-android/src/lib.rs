//! Thin JNI adapter over `rc-mobile-ffi` for the Android controller app
//! (`com.rc.android.nativebridge.RcNative`).

#[cfg(target_os = "android")]
mod aaudio;
#[cfg(all(test, not(target_os = "android")))]
#[path = "aaudio/ring.rs"]
mod aaudio_ring;

use std::{
    cell::RefCell,
    ffi::{CStr, CString, c_char, c_void},
    ptr::NonNull,
    slice,
    sync::{
        Arc, OnceLock, RwLock, Weak,
        atomic::{AtomicU64, Ordering},
    },
};

use jni::{
    JNIEnv, JavaVM,
    objects::{GlobalRef, JByteArray, JClass, JFloatArray, JIntArray, JLongArray, JMethodID, JObject, JString, JValue},
    signature::{Primitive, ReturnType},
    sys::{jboolean, jfloat, jint, jlong, jstring},
};
use rc_mobile::ffi_common::{i16c, u16c};
use rc_mobile_ffi::{
    RC_ERR_INVALID_ARG, RC_OK, RcCallbacksV2, RcFrameEffects, RcTouchContact, RcVideoFrameMeta, rc_dispatch_json,
    rc_feed_gamepad, rc_feed_gyro, rc_feed_key, rc_feed_mouse, rc_feed_stylus, rc_feed_text, rc_feed_touch,
    rc_ime_event, rc_init, rc_report_media, rc_send_clipboard, rc_string_free, rc_tick_frame,
};
use rc_proto::proto::MAX_TOUCH_CONTACTS;

/// One for the process: a recreated ViewModel only swaps the object it calls.
static CALLBACK: OnceLock<Arc<JniCallback>> = OnceLock::new();

struct JniCallback {
    vm: JavaVM,
    generation: AtomicU64,
    binding: RwLock<Arc<Binding>>,
}

struct Binding {
    obj: GlobalRef,
    // IDs are valid while this class remains loaded, including across a concurrent rebind.
    _class: GlobalRef,
    state_patch: JMethodID,
    binary: JMethodID,
    cursor_pos: JMethodID,
    video: JMethodID,
    #[cfg(target_os = "android")]
    audio_route: JMethodID,
}

impl Binding {
    fn new(env: &mut JNIEnv<'_>, obj: JObject<'_>) -> jni::errors::Result<Self> {
        let class = env.get_object_class(&obj)?;
        Ok(Self {
            state_patch: env.get_method_id(&class, "onStatePatch", "(ILjava/lang/String;)V")?,
            binary: env.get_method_id(&class, "onBinary", "(JILjava/lang/String;[B)V")?,
            cursor_pos: env.get_method_id(&class, "onCursorPos", "(JFFZ)V")?,
            video: env.get_method_id(&class, "onVideoFrame", "(JIZIIJIILjava/nio/ByteBuffer;)V")?,
            #[cfg(target_os = "android")]
            audio_route: env.get_method_id(&class, "onAudioRouteChanged", "()V")?,
            _class: env.new_global_ref(class)?,
            obj: env.new_global_ref(obj)?,
        })
    }
}

thread_local! {
    static LOCAL_BINDING: RefCell<(u64, Weak<Binding>)> = const { RefCell::new((0, Weak::new())) };
}

impl JniCallback {
    fn with_binding<F: FnOnce(&mut JNIEnv<'_>, &Binding)>(&self, f: F) {
        // Stays attached until the thread exits: attaching and detaching on every
        // callback would repeatedly register the video worker with ART.
        let Ok(mut env) = self.vm.attach_current_thread_as_daemon() else {
            return;
        };
        let binding = LOCAL_BINDING.with(|cache| {
            let mut cache = cache.borrow_mut();
            if cache.0 == self.generation.load(Ordering::Acquire)
                && let Some(b) = cache.1.upgrade()
            {
                return b;
            }
            let b = self.binding.read().unwrap_or_else(|e| e.into_inner());
            *cache = (self.generation.load(Ordering::Relaxed), Arc::downgrade(&b));
            Arc::clone(&b)
        });
        // The thread never returns to Java, so the callback's local references
        // are freed with this frame instead.
        let _ = env.with_local_frame(16, |env| -> jni::errors::Result<()> {
            f(env, &binding);
            if env.exception_check().unwrap_or(false) {
                let _ = env.exception_describe();
                let _ = env.exception_clear();
            }
            Ok(())
        });
    }
}

extern "C" fn cb_state_patch(_ctx: *mut c_void, domain_id: u32, json_ptr: *const c_char, len: usize) {
    let Some(cb) = CALLBACK.get() else { return };
    if json_ptr.is_null() {
        return;
    }
    let bytes = unsafe { slice::from_raw_parts(json_ptr.cast::<u8>(), len) };
    let Ok(json) = std::str::from_utf8(bytes) else { return };
    cb.with_binding(|env, b| {
        if let Ok(js) = env.new_string(json) {
            // SAFETY: Binding::new resolved this exact signature on b.obj's class.
            let _ = unsafe {
                env.call_method_unchecked(
                    b.obj.as_obj(),
                    b.state_patch,
                    ReturnType::Primitive(Primitive::Void),
                    &[JValue::Int(domain_id as jint), JValue::Object(&js)].map(|v| v.as_jni()),
                )
            };
        }
    });
}

extern "C" fn cb_binary(
    _ctx: *mut c_void,
    token: u64,
    kind: u32,
    meta_json: *const c_char,
    ptr: *const u8,
    len: usize,
) {
    let Some(cb) = CALLBACK.get() else { return };
    let meta = if meta_json.is_null() {
        ""
    } else {
        unsafe { CStr::from_ptr(meta_json) }.to_str().unwrap_or("")
    };
    let data = if len == 0 || ptr.is_null() {
        &[]
    } else {
        unsafe { slice::from_raw_parts(ptr, len) }
    };
    cb.with_binding(|env, b| {
        if let (Ok(m), Ok(arr)) = (env.new_string(meta), env.byte_array_from_slice(data)) {
            // SAFETY: Binding::new resolved this exact signature on b.obj's class.
            let _ = unsafe {
                env.call_method_unchecked(
                    b.obj.as_obj(),
                    b.binary,
                    ReturnType::Primitive(Primitive::Void),
                    &[
                        JValue::Long(token as jlong),
                        JValue::Int(kind as jint),
                        JValue::Object(&m),
                        JValue::Object(&arr),
                    ]
                    .map(|v| v.as_jni()),
                )
            };
        }
    });
}

extern "C" fn cb_cursor_pos(_ctx: *mut c_void, token: u64, x_norm: f32, y_norm: f32, visible: u8) {
    let Some(cb) = CALLBACK.get() else { return };
    cb.with_binding(|env, b| {
        // SAFETY: Binding::new resolved this exact signature on b.obj's class.
        let _ = unsafe {
            env.call_method_unchecked(
                b.obj.as_obj(),
                b.cursor_pos,
                ReturnType::Primitive(Primitive::Void),
                &[
                    JValue::Long(token as jlong),
                    JValue::Float(x_norm as jfloat),
                    JValue::Float(y_norm as jfloat),
                    JValue::Bool(visible),
                ]
                .map(|v| v.as_jni()),
            )
        };
    });
}

extern "C" fn cb_video_frame(
    _ctx: *mut c_void,
    token: u64,
    meta: *const RcVideoFrameMeta,
    data: *const u8,
    len: usize,
) {
    let Some(cb) = CALLBACK.get() else { return };
    if meta.is_null() {
        return;
    }
    let m = unsafe { *meta };
    let buf_ptr = if len == 0 || data.is_null() {
        NonNull::<u8>::dangling().as_ptr()
    } else {
        data as *mut u8
    };
    cb.with_binding(|env, b| {
        // SAFETY: Kotlin only reads this slice, synchronously, before the callback returns.
        if let Ok(arr) = unsafe { env.new_direct_byte_buffer(buf_ptr, len) } {
            // SAFETY: Binding::new resolved this exact signature on b.obj's class.
            let _ = unsafe {
                env.call_method_unchecked(
                    b.obj.as_obj(),
                    b.video,
                    ReturnType::Primitive(Primitive::Void),
                    &[
                        JValue::Long(token as jlong),
                        JValue::Int(m.codec),
                        JValue::Bool(m.key),
                        JValue::Int(m.width),
                        JValue::Int(m.height),
                        JValue::Long(m.host_us),
                        JValue::Int(m.epoch as jint),
                        JValue::Int(m.frame as jint),
                        JValue::Object(&arr),
                    ]
                    .map(|v| v.as_jni()),
                )
            };
        }
    });
}

#[cfg(target_os = "android")]
fn on_audio_route_changed() {
    let Some(cb) = CALLBACK.get() else { return };
    cb.with_binding(|env, b| {
        // Binding::new resolved this no-argument void method on b.obj's class.
        let _ = unsafe { env.call_method_unchecked(b.obj.as_obj(), b.audio_route, ReturnType::Primitive(Primitive::Void), &[]) };
    });
}

fn jstr(env: &mut JNIEnv<'_>, s: JString<'_>) -> String {
    env.get_string(&s).map(String::from).unwrap_or_default()
}

fn to_jstring(env: &mut JNIEnv<'_>, s: &str) -> jstring {
    env.new_string(s)
        .map(|js| js.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

/// Lets iroh read the system DNS servers (`LinkProperties.getDnsServers()`)
/// through the application context. Once per process; leaked global ref.
fn install_dns_context(env: &mut JNIEnv<'_>, vm: &JavaVM, app_context: &JObject<'_>) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    #[cfg(target_os = "android")]
    ONCE.call_once(|| {
        let Ok(ctx) = env.new_global_ref(app_context) else {
            log::warn!("no global ref for the application context: system DNS unavailable");
            return;
        };
        let raw_ctx = ctx.as_obj().as_raw().cast::<c_void>();
        std::mem::forget(ctx);
        // SAFETY: the VM lives as long as the process, and the context is a
        // global ref that is never deleted.
        unsafe { iroh::dns::install_android_jni_context(vm.get_java_vm_pointer().cast(), raw_ctx) };
    });
    #[cfg(not(target_os = "android"))]
    let _ = (&ONCE, env, vm, app_context);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rc_android_nativebridge_RcNative_nativeInit(
    mut env: JNIEnv<'_>,
    _cls: JClass<'_>,
    app_context: JObject<'_>,
    files_dir: JString<'_>,
    device_name: JString<'_>,
    lang: JString<'_>,
    callback: JObject<'_>,
) -> jstring {
    #[cfg(target_os = "android")]
    {
        let (level, filter) = if cfg!(debug_assertions) {
            (log::LevelFilter::Info, "info,iroh=warn,iroh_relay=warn,noq_proto=warn,noq=warn")
        } else {
            (log::LevelFilter::Info, "warn,rc_android=info,rc_mobile=info,rc_viewer=info")
        };
        android_logger::init_once(
            android_logger::Config::default()
                .with_max_level(level)
                .with_filter(android_logger::FilterBuilder::new().parse(filter).build())
                .with_tag("rc-android"),
        );
    }

    let dir = jstr(&mut env, files_dir);
    let name = jstr(&mut env, device_name);
    let lang = jstr(&mut env, lang);
    let Ok(vm) = env.get_java_vm() else {
        return to_jstring(&mut env, "failed to acquire JavaVM");
    };
    install_dns_context(&mut env, &vm, &app_context);
    let binding = match Binding::new(&mut env, callback) {
        Ok(b) => Arc::new(b),
        Err(_) if env.exception_check().unwrap_or(true) => return std::ptr::null_mut(),
        Err(e) => return to_jstring(&mut env, &format!("failed to bind callback: {e}")),
    };
    let cb = CALLBACK.get_or_init(|| {
        #[cfg(target_os = "android")]
        rc_mobile::set_audio_sink_factory(Arc::new(|| Box::new(aaudio::Sink::default())));
        Arc::new(JniCallback {
            vm,
            binding: RwLock::new(binding.clone()),
            generation: AtomicU64::new(0),
        })
    });
    {
        let mut slot = cb.binding.write().unwrap_or_else(|e| e.into_inner());
        *slot = binding;
        cb.generation.fetch_add(1, Ordering::Release);
    }

    let cfg = serde_json::json!({
        "platform": "android",
        "files_dir": dir,
        "device_name": name,
        "lang": lang,
        "audio_allowed": true,
    })
    .to_string();
    let Ok(c_cfg) = CString::new(cfg) else {
        return to_jstring(&mut env, "invalid init config");
    };
    let callbacks = RcCallbacksV2 {
        ctx: std::ptr::null_mut(),
        on_state_patch: Some(cb_state_patch),
        on_binary: Some(cb_binary),
        on_cursor_pos: Some(cb_cursor_pos),
        on_video_frame: Some(cb_video_frame),
        on_audio_pcm: None,
    };
    let rc = unsafe { rc_init(c_cfg.as_ptr(), callbacks) };
    if rc == RC_OK {
        to_jstring(&mut env, "")
    } else {
        to_jstring(&mut env, &format!("rc_init failed ({rc})"))
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rc_android_nativebridge_RcNative_dispatchJson(
    mut env: JNIEnv<'_>,
    _cls: JClass<'_>,
    req_json: JString<'_>,
) -> jstring {
    let raw = jstr(&mut env, req_json);
    let Ok(c_req) = CString::new(raw) else {
        return to_jstring(&mut env, r#"{"ok":false,"error":"interior nul"}"#);
    };
    let ptr = unsafe { rc_dispatch_json(c_req.as_ptr()) };
    if ptr.is_null() {
        return to_jstring(&mut env, r#"{"ok":false,"error":"null response"}"#);
    }
    let resp = unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned();
    unsafe { rc_string_free(ptr) };
    to_jstring(&mut env, &resp)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rc_android_nativebridge_RcNative_nativeFeedGyro(
    _env: JNIEnv<'_>, _cls: JClass<'_>, token: jlong, gx: jfloat, gy: jfloat, gz: jfloat,
    dt: jfloat, rotation: jint,
) -> jint {
    rc_feed_gyro(token as u64, gx, gy, gz, dt, rotation as u8)
}

// Insets and cursor placement can change each display frame; use the same shared math
// without allocating JSON on Android's layout thread. Android already supplies bottom insets.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rc_android_nativebridge_RcNative_imeLift(
    _env: *mut jni::sys::JNIEnv, _cls: jni::sys::jclass, x: jfloat, y: jfloat, height: jfloat, bottom: jint,
    margin: jfloat, has_bar: jboolean, left: jfloat, top: jfloat, right: jfloat, bar_bottom: jfloat,
) -> jfloat {
    use rc_mobile::input::keyboard::{ImePoint, ImeRect, ime_lift};
    let bar = (has_bar != 0).then_some(ImeRect { left, top, right, bottom: bar_bottom });
    ime_lift(ImePoint { x, y }, height, 0., bottom as f32, margin, bar)
}

#[test]
fn android_ime_insets_and_floating_bar() {
    let shift = |x, y, bottom, bar: Option<[f32; 4]>| {
        let [l,t,r,b] = bar.unwrap_or_default();
        Java_com_rc_android_nativebridge_RcNative_imeLift(std::ptr::null_mut(),std::ptr::null_mut(),
            x,y,1000.,bottom,20.,bar.is_some().into(),l,t,r,b)
    };
    let top = Some([0., 0., 200., 70.]);
    let moved = Some([40., 65., 180., 110.]);
    assert_eq!(990. + shift(100.,990.,500,top), 480.);
    assert_eq!(shift(100.,350.,500,top), 0.);
    assert_eq!(shift(100.,990.,0,top), 0.);
    assert_eq!(shift(100.,990.,0,None), 0.);
    assert_eq!(10. + shift(100.,10.,500,top), 90.);
    assert_eq!(100. + shift(100.,100.,0,moved), 130.);
    assert_eq!(shift(200.,100.,0,moved), 0.);
    assert_eq!(shift(100.,12.,0,moved), 0.);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rc_android_nativebridge_RcNative_dockIconLayout(
    mut env: JNIEnv<'_>, _cls: JClass<'_>, argb: JIntArray<'_>, w: jint, h: jint,
    canvas: jint, rects: JFloatArray<'_>,
) -> jboolean {
    use jni::objects::ReleaseMode;
    use rc_mobile::media::dock_icon::{Fit, layout};

    // Kotlin owns this scratch array exclusively for the duration of the synchronous call.
    let Ok(mut colors) = (unsafe { env.get_array_elements(&argb, ReleaseMode::CopyBack) }) else {
        return 0;
    };
    let mut rgba: Vec<_> = colors.iter().map(|v| {
        let [a, r, g, b] = v.to_be_bytes();
        [r, g, b, a]
    }).collect();
    let Some(icon) = layout(&mut rgba, w as usize, h as usize, canvas as u16, Fit::Tight) else {
        return 0;
    };
    for (dst, [r, g, b, a]) in colors.iter_mut().zip(rgba) {
        *dst = i32::from_be_bytes([a, r, g, b]);
    }
    let c = icon.crop;
    let [x, y, dw, dh] = icon.dest;
    let rect = [c.x as f32, c.y as f32, c.w as f32, c.h as f32, x, y, x + dw, y + dh];
    env.set_float_array_region(&rects, 0, &rect).is_ok().into()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rc_android_nativebridge_RcNative_nativeFeedTouch(
    env: JNIEnv<'_>,
    _cls: JClass<'_>,
    token: jlong,
    words: JIntArray<'_>,
    now_ms: jlong,
) -> jint {
    let Ok(len) = env.get_array_length(&words) else {
        return RC_ERR_INVALID_ARG;
    };
    let mut buf = [0i32; MAX_TOUCH_CONTACTS * 4];
    let Some(words_buf) = buf.get_mut(..len as usize) else {
        return RC_ERR_INVALID_ARG;
    };
    if !words_buf.len().is_multiple_of(4) || env.get_int_array_region(&words, 0, words_buf).is_err()
    {
        return RC_ERR_INVALID_ARG;
    }
    let mut contacts = [RcTouchContact { id: 0, phase: 0, x: 0, y: 0 }; MAX_TOUCH_CONTACTS];
    let count = words_buf.len() / 4;
    for (dst, v) in contacts[..count].iter_mut().zip(words_buf.chunks_exact(4)) {
        let (Ok(id), Ok(phase), Ok(x), Ok(y)) = (
            u8::try_from(v[0]),
            u8::try_from(v[1]),
            u16::try_from(v[2]),
            u16::try_from(v[3]),
        ) else {
            return RC_ERR_INVALID_ARG;
        };
        *dst = RcTouchContact { id, phase, x, y };
    }
    unsafe { rc_feed_touch(token as u64, contacts.as_ptr(), count, now_ms) }
}

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_com_rc_android_nativebridge_RcNative_nativeFeedStylus(
    _env: JNIEnv<'_>,
    _cls: JClass<'_>,
    token: jlong,
    phase: jint,
    x: jint,
    y: jint,
    pressure: jint,
    tilt_x: jint,
    tilt_y: jint,
    flags: jint,
    now_ms: jlong,
) -> jint {
    if !matches!(phase, 1..=4 | 0x81..=0x84) {
        return RC_ERR_INVALID_ARG;
    }
    rc_feed_stylus(
        token as u64,
        phase as u8,
        u16c(x),
        u16c(y),
        pressure.clamp(0, 1024) as u16,
        tilt_x.clamp(-90, 90) as i8,
        tilt_y.clamp(-90, 90) as i8,
        flags.clamp(0, 255) as u8,
        now_ms,
    )
}

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_com_rc_android_nativebridge_RcNative_nativeFeedMouse(
    _env: JNIEnv<'_>,
    _cls: JClass<'_>,
    token: jlong,
    kind: jint,
    x: jint,
    y: jint,
    buttons: jint,
    dx: jint,
    dy: jint,
    now_ms: jlong,
) -> jint {
    rc_feed_mouse(
        token as u64,
        kind.clamp(0, 255) as u8,
        u16c(x),
        u16c(y),
        buttons.clamp(0, 255) as u8,
        i16c(dx),
        i16c(dy),
        now_ms,
    )
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rc_android_nativebridge_RcNative_nativeFeedKey(
    _env: JNIEnv<'_>,
    _cls: JClass<'_>,
    token: jlong,
    scan: jint,
    down: jboolean,
) -> jint {
    rc_feed_key(token as u64, u16c(scan), u8::from(down != 0))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rc_android_nativebridge_RcNative_nativeFeedText(
    mut env: JNIEnv<'_>,
    _cls: JClass<'_>,
    token: jlong,
    text: JString<'_>,
) -> jint {
    let s = jstr(&mut env, text);
    unsafe { rc_feed_text(token as u64, s.as_ptr(), s.len()) }
}

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_com_rc_android_nativebridge_RcNative_nativeFeedGamepad(
    _env: JNIEnv<'_>,
    _cls: JClass<'_>,
    token: jlong,
    slot: jint,
    active_mask: jint,
    buttons: jint,
    lt: jint,
    rt: jint,
    lx: jint,
    ly: jint,
    rx: jint,
    ry: jint,
) -> jint {
    // The Android producer always supplies a real four-slot bitmap, never the legacy sentinel.
    if !(0..=0x0f).contains(&active_mask) {
        return RC_ERR_INVALID_ARG;
    }
    rc_feed_gamepad(
        token as u64,
        slot.clamp(0, 3) as u8,
        active_mask as u8,
        buttons.clamp(0, u16::MAX as i32) as u16,
        lt.clamp(0, 255) as u8,
        rt.clamp(0, 255) as u8,
        i16c(lx),
        i16c(ly),
        i16c(rx),
        i16c(ry),
    )
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rc_android_nativebridge_RcNative_nativeTickFrame(
    env: JNIEnv<'_>,
    _cls: JClass<'_>,
    token: jlong,
    now_ms: jlong,
    out_floats: JFloatArray<'_>,
    out_longs: JLongArray<'_>,
) -> jint {
    if env.get_array_length(&out_floats).unwrap_or(0) < 3
        || env.get_array_length(&out_longs).unwrap_or(0) < 3
    {
        return RC_ERR_INVALID_ARG;
    }
    let mut effects = RcFrameEffects::default();
    let status = unsafe { rc_tick_frame(token as u64, now_ms, &mut effects) };
    if status != RC_OK {
        return status;
    }
    let floats = [effects.viewport_scale, effects.viewport_pan_x, effects.viewport_pan_y];
    let longs = [i64::from(effects.haptics_cue), i64::from(effects.wants_vsync), effects.next_deadline_ms];
    if env.set_float_array_region(&out_floats, 0, &floats).is_err()
        || env.set_long_array_region(&out_longs, 0, &longs).is_err()
    {
        return RC_ERR_INVALID_ARG;
    }
    RC_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rc_android_nativebridge_RcNative_nativeImeEvent(
    env: JNIEnv<'_>,
    _cls: JClass<'_>,
    token: jlong,
    kind: jint,
    payload: JByteArray<'_>,
) -> jint {
    let Ok(bytes) = env.convert_byte_array(payload) else {
        return RC_ERR_INVALID_ARG;
    };
    unsafe { rc_ime_event(token as u64, kind.clamp(0, 255) as u8, bytes.as_ptr(), bytes.len()) }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rc_android_nativebridge_RcNative_nativeSendClipboard(
    env: JNIEnv<'_>,
    _cls: JClass<'_>,
    token: jlong,
    mime_kind: jint,
    data: JByteArray<'_>,
    manual: jboolean,
) -> jint {
    let Ok(bytes) = env.convert_byte_array(data) else {
        return RC_ERR_INVALID_ARG;
    };
    unsafe {
        rc_send_clipboard(
            token as u64,
            mime_kind.clamp(0, 255) as u8,
            bytes.as_ptr(),
            bytes.len(),
            u8::from(manual != 0),
        )
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rc_android_nativebridge_RcNative_nativeReportMedia(
    _env: JNIEnv<'_>,
    _cls: JClass<'_>,
    token: jlong,
    kind: jint,
    pts_or_rate: jlong,
    w: jint,
    h: jint,
) -> jint {
    rc_report_media(token as u64, kind.clamp(0, 255) as u8, pts_or_rate, w, h)
}

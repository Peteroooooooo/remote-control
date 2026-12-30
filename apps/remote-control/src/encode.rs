//! H.264 and HEVC encoding with the GPU vendor's Media Foundation encoder
//! (NVIDIA NVENC, Intel Quick Sync, AMD AMF all ship one). These are
//! asynchronous MFTs: they ask for input and announce output through events.
//! We keep one frame in flight and wait for its output, which is the lowest
//! latency.

use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, LUID, WAIT_OBJECT_0, WAIT_TIMEOUT},
        Graphics::{
            Direct3D11::{ID3D11Device, ID3D11Texture2D},
            Dxgi::{CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory4},
        },
        Media::MediaFoundation::*,
        System::Threading::{CreateEventW, SetEvent, WaitForSingleObject},
    },
    core::{GUID, Interface, PCWSTR},
};
use windows_core::{Ref, implement};

use crate::mf::{self, Codec, pack};

mod cpu;
pub(crate) use cpu::UnsupportedFormat;

pub struct Encoded {
    /// Annex B, with the parameter sets in front of key frames.
    pub data: Vec<u8>,
    pub key: bool,
    /// The quantiser the encoder reports for this frame, if it does.
    pub qp: Option<u32>,
    /// Zero bytes the encoder padded the frame with, already removed.
    pub padding: usize,
}

struct EventHandle(HANDLE);

// Kernel handles may be used from any thread.
unsafe impl Send for EventHandle {}
unsafe impl Sync for EventHandle {}

impl Drop for EventHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

struct EventSlot {
    ev: EventHandle,
    result: Mutex<Option<IMFAsyncResult>>,
}

// `IMFAsyncResult` is a free-threaded Media Foundation object produced on the
// multithreaded callback queue and transferred under `Mutex` to the encoder thread.
unsafe impl Send for EventSlot {}
unsafe impl Sync for EventSlot {}

#[implement(IMFAsyncCallback)]
struct EventCallback {
    slot: Arc<EventSlot>,
}

impl IMFAsyncCallback_Impl for EventCallback_Impl {
    fn GetParameters(&self, pdwflags: *mut u32, pdwqueue: *mut u32) -> windows_core::Result<()> {
        unsafe {
            if !pdwflags.is_null() {
                *pdwflags = 0;
            }
            if !pdwqueue.is_null() {
                *pdwqueue = MFASYNC_CALLBACK_QUEUE_MULTITHREADED;
            }
        }
        Ok(())
    }

    fn Invoke(&self, pasyncresult: Ref<IMFAsyncResult>) -> windows_core::Result<()> {
        if let Some(res) = pasyncresult.as_ref() {
            *self.slot.result.lock().unwrap() = Some(res.clone());
        }
        unsafe {
            let _ = SetEvent(self.slot.ev.0);
        }
        Ok(())
    }
}

// An asynchronous MFT can still return an older key while a newer request
// is pending. Only a key at or after the failed input can satisfy that retry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeyRequest {
    Idle,
    Pending,
    RetryFrom(i64),
}

impl KeyRequest {
    fn forced(&mut self, pts: i64, result: Result<()>) {
        match result {
            Ok(()) => *self = Self::Idle,
            Err(err) if *self == Self::Pending => {
                crate::log!("ForceKeyFrame failed; retrying on next input: {err:#}");
                *self = Self::RetryFrom(pts);
            }
            Err(_) => {} // Keep the first failed timestamp across retries.
        }
    }

    fn on_key(&mut self, pts: Option<i64>) {
        if let Self::RetryFrom(from) = *self && pts.is_some_and(|t| t >= from) {
            *self = Self::Idle;
        }
    }
}

struct MfEncoder {
    mft: IMFTransform,
    events: IMFMediaEventGenerator,
    event_slot: Arc<EventSlot>,
    event_cb: IMFAsyncCallback,
    event_pending: bool,
    codec: ICodecAPI,
    _mgr: IMFDXGIDeviceManager,
    credits: u32,
    ready: std::collections::VecDeque<Encoded>,
    fps: u32,
    vbv_frames: f64,
    is_intel: bool,
    preferred_input: Option<(u32, u32)>,
    index: i64,
    key_next: KeyRequest,
    rate_changed: bool,
    /// Per frame given to the encoder and not yet out: (key frame asked for,
    /// bitrate changed just before it).
    inputs: std::collections::VecDeque<(bool, bool)>,
}

/// Synchronous CPU software H.264 Media Foundation encoder (Windows built-in
/// `H264 Encoder MFT`), used only as a last-resort fallback when no hardware
/// encoder works on any GPU adapter.
struct SwMfEncoder {
    mft: IMFTransform,
    codec: Option<ICodecAPI>,
    provides_samples: bool,
    out_buf_size: u32,
    width: u32,
    height: u32,
    fps: u32,
    index: i64,
    key_next: KeyRequest,
}

enum Backend {
    Mf(MfEncoder),
    Qsv(Box<crate::qsv::QsvEncoder>),
    Nvenc(Box<crate::nvenc::NvencEncoder>),
    SwMf(SwMfEncoder),
    OpenH264(Box<cpu::CpuEncoder>),
}

pub struct Encoder {
    backend: Backend,
    normalizer: BitstreamNormalizer,    pub name: String,
    pub format: Codec,
    /// Takes AYUV and encodes 4:4:4 (see `EncOptions::yuv444`).
    pub yuv444: bool,
    // Cleared only by this instance's first verified HEVC random-access picture.
    pending_444: bool,
    pub bitrate: u32,
    /// The encoder answered a bitrate change with a key frame nobody asked
    /// for (Intel Quick Sync MFT does). Bitrate changes are then expensive: a
    /// key frame costs several normal frames' worth of quality.
    pub rekeys_on_rate_change: bool,
}

/// Hardware encoders for `codec` on the adapter with `luid`, best first.
fn find_encoders(luid: LUID, codec: Codec) -> Result<Vec<IMFActivate>> {
    let enumerate = |filter| mf::find_mfts(
        MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
        MFVideoFormat_NV12, codec.subtype(), filter,
    );
    let list = enumerate(Some(luid))?;
    if !list.is_empty() { return Ok(list); }

    crate::log!("{} hardware MFT enumeration empty for LUID {luid:?}; checking global candidates", codec.name());
    let vendor = unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory1()?;
        let adapter: IDXGIAdapter1 = factory.EnumAdapterByLuid(luid).context("resolve hardware encoder adapter LUID")?;
        adapter.GetDesc1()?.VendorId
    };
    let mut global = enumerate(None)?;
    let total = global.len();
    global.retain(|a| mf::matches_vendor(a, vendor));
    crate::log!("{} global hardware MFTs: {} of {total} match vendor {vendor:#06x}", codec.name(), global.len());
    Ok(global)
}

/// Synchronous software H.264 encoders (Windows built-in Microsoft H264 Encoder MFT).
fn find_software_h264_encoders() -> Result<Vec<IMFActivate>> {
    mf::find_mfts(
        MFT_CATEGORY_VIDEO_ENCODER,
        MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER,
        MFVideoFormat_NV12,
        MFVideoFormat_H264,
        None,
    )
}

/// The name of the hardware encoder for `codec` on that adapter, if it has one.
pub fn encoder_name(luid: LUID, codec: Codec) -> Option<String> {
    static NAMES: std::sync::Mutex<Vec<(LUID, Codec, Option<String>)>> = std::sync::Mutex::new(Vec::new());
    if let Some((_, _, name)) = NAMES.lock().unwrap().iter().find(|(id, c, _)| *id == luid && *c == codec) {
        return name.clone();
    }
    let name = if crate::qsv::is_available(luid) {
        Some(format!("Intel QSV {} (oneVPL)", codec.name()))
    } else if crate::nvenc::is_available(luid) {
        Some(format!("NVIDIA NVENC {}", codec.name()))
    } else {
        mf::init_thread().ok()?;
        find_encoders(luid, codec).ok()?.first().map(mf::friendly_name)
    };
    let mut names = NAMES.lock().unwrap();
    if !names.iter().any(|(id, c, _)| *id == luid && *c == codec) { names.push((luid, codec, name.clone())); }
    name
}

/// Settings that can be tried per machine.
#[derive(Clone, Copy, Debug)]
pub struct EncOptions {
    pub codec: Codec,
    /// Quality-versus-speed, 0 (fastest) to 100 (best quality); `None` picks
    /// a balanced preset automatically based on the GPU vendor and frame rate.
    pub speed: Option<u32>,
    /// Rate buffer, in frames' worth of bits; `None` picks it per encoder
    /// (`default_vbv_frames`).
    pub vbv_frames: Option<f64>,
    /// Set the temporal layer count to one explicitly (Chromium does this
    /// for Intel encoders).
    pub layers_hint: bool,
    /// Tell the encoder this is desktop streaming (Chromium does this for Intel).
    pub scenario_hint: bool,
    /// HEVC only: full colour resolution (Main 4:4:4 profile, AYUV input)
    /// instead of 4:2:0 (NV12), so coloured text stays sharp.
    pub yuv444: bool,
    /// Allow activating Media Foundation HEVC on Intel GPUs (only for `enc-test`;
    /// production paths forbid it because Intel's MF HEVC MFT hangs/poisons).
    pub allow_untrusted_hevc: bool,
}

impl Default for EncOptions {
    fn default() -> Self {
        EncOptions {
            codec: Codec::H264,
            speed: None,
            vbv_frames: None,
            layers_hint: true,
            scenario_hint: true,
            yuv444: false,
            allow_untrusted_hevc: false,
        }
    }
}

/// Legacy Intel Quick Sync MFTs (used when oneVPL is unavailable, e.g. Haswell)
/// clamp/truncate the encoded bitstream when `CODECAPI_AVEncCommonBufferSize`
/// is too small (at 10 Mbps / 30 fps, 0.75–2 frames hard-truncates full-screen
/// scene changes at 84 KB, leaving the bottom half corrupted until a keyframe).
/// Half a second of buffer with a 250 KB floor prevents truncation across low
/// and high bitrates while keeping key frames ~60–85 KB and eliminating idle
/// CBR filler padding. NVIDIA/AMD keep one frame.
const INTEL_MF_MIN_VBV_BITS: u32 = 2_000_000;

fn default_vbv_frames(encoder: &str, fps: u32) -> f64 {
    if encoder.contains("Intel") {
        (fps.max(1) as f64 * 0.5).max(15.0)
    } else {
        1.0
    }
}

/// Auto quality-vs-speed preset when `EncOptions::speed` is `None`.
/// At <= 60 fps every hardware encoder has plenty of frame budget for a balanced
/// preset (noticeably cleaner text/motion at low-to-medium WAN/relay bitrates).
/// Above 60 fps Intel integrated GPUs drop back to fastest (0) to protect frame
/// pacing, while discrete GPUs (NVIDIA/AMD) keep a moderate quality preset.
fn default_speed(encoder: &str, fps: u32) -> u32 {
    if encoder.contains("Intel") {
        if fps <= 60 { 50 } else { 0 }
    } else if fps <= 60 {
        50
    } else if fps <= 100 {
        33
    } else {
        20
    }
}

impl Encoder {
    pub fn new(
        device: &ID3D11Device,
        luid: LUID,
        width: u32,
        height: u32,
        fps: u32,
        bitrate: u32,
        opts: EncOptions,
    ) -> Result<Encoder> {
        Encoder::new_with(device, luid, width, height, fps, bitrate, opts, &[])
    }

    /// `extra`: codec API settings applied before the media types (enc-test).
    #[allow(clippy::too_many_arguments)]
    pub fn new_with(
        device: &ID3D11Device,
        luid: LUID,
        width: u32,
        height: u32,
        fps: u32,
        bitrate: u32,
        opts: EncOptions,
        extra: &[(&'static str, GUID, u64)],
    ) -> Result<Encoder> {
        if opts.yuv444 && opts.codec != Codec::Hevc { bail!("4:4:4 is HEVC only"); }
        if extra.is_empty() && crate::qsv::is_available(luid) {
            match crate::qsv::QsvEncoder::try_new(device, luid, width, height, fps, bitrate, opts) {
                Ok(qsv) => {
                    let name = qsv.name.clone();
                    let format = qsv.format;
                    let bitrate = qsv.bitrate;
                    let yuv444 = opts.yuv444 && qsv.yuv444();
                    return Ok(Encoder {
                        backend: Backend::Qsv(Box::new(qsv)),
                        normalizer: BitstreamNormalizer::new(format, &[]),
                        name,
                        format,
                        yuv444,
                        pending_444: yuv444,
                        bitrate,
                        rekeys_on_rate_change: false,
                    });
                }
                Err(e) => {
                    crate::log!("oneVPL QSV {} unavailable ({e:#}); falling back to Media Foundation", opts.codec.name());
                }
            }
        }
        if extra.is_empty() && crate::nvenc::is_available(luid) {
            match crate::nvenc::NvencEncoder::try_new(device, luid, width, height, fps, bitrate, opts) {
                Ok(nvenc) => {
                    let name = nvenc.name.clone();
                    let format = nvenc.format;
                    let bitrate = nvenc.bitrate;
                    let yuv444 = opts.yuv444 && nvenc.yuv444();
                    return Ok(Encoder {
                        backend: Backend::Nvenc(Box::new(nvenc)),
                        normalizer: BitstreamNormalizer::new(format, &[]),
                        name,
                        format,
                        yuv444,
                        pending_444: yuv444,
                        bitrate,
                        rekeys_on_rate_change: false,
                    });
                }
                Err(e) => {
                    crate::log!("NVENC {} unavailable ({e:#}); falling back to Media Foundation", opts.codec.name());
                }
            }
        }
        mf::init_thread()?;
        let list = find_encoders(luid, opts.codec)?;
        if list.is_empty() { bail!("no hardware {} encoder on this graphics adapter", opts.codec.name()); }
        let trusted_only = opts.codec == Codec::Hevc && !opts.allow_untrusted_hevc;
        if trusted_only && crate::qsv::is_intel_adapter(luid) {
            bail!("refusing untrusted Intel Media Foundation HEVC MFT");
        }
        let mut last_error = None;
        for act in list {
            let name = mf::friendly_name(&act);
            if trusted_only && name.contains("Intel") { continue; }
            match Self::activate_mf(&act, &name, device, width, height, fps, bitrate, opts, extra) {
                Ok(encoder) => return Ok(encoder),
                Err(err) => {
                    let err = err.context(format!("hardware {} encoder {name}", opts.codec.name()));
                    crate::log!("MFT initialization failed: {err:#}");
                    let _ = unsafe { act.ShutdownObject() };
                    last_error = Some(err);
                }
            }
        }
        Err(last_error.unwrap_or_else(|| anyhow::anyhow!("refusing untrusted Intel Media Foundation HEVC MFT")))
    }

    #[allow(clippy::too_many_arguments)]
    fn activate_mf(
        act: &IMFActivate, name: &str, device: &ID3D11Device, width: u32, height: u32,
        fps: u32, bitrate: u32, opts: EncOptions, extra: &[(&'static str, GUID, u64)],
    ) -> Result<Encoder> {
        let vbv_frames = opts.vbv_frames.unwrap_or_else(|| default_vbv_frames(name, fps));
        let intel_default_vbv = opts.vbv_frames.is_none() && name.contains("Intel");
        unsafe {
            let mft: IMFTransform = act.ActivateObject().context("ActivateObject")?;
            let attrs = mft.GetAttributes()?;
            if attrs.GetUINT32(&MF_TRANSFORM_ASYNC).unwrap_or(0) != 0 {
                attrs.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)?;
            }
            let _ = attrs.SetUINT32(&MF_LOW_LATENCY, 1);
            let events: IMFMediaEventGenerator = mft.cast().context("encoder is not asynchronous")?;
            let mgr = mf::attach_device(&mft, device)?;
            let codec: ICodecAPI = mft.cast().context("no ICodecAPI")?;
            // Not every encoder takes every setting; the essential ones are the
            // rate control mode, the bitrate and low latency.
            mf::set_u32(&codec, &CODECAPI_AVEncCommonRateControlMode, eAVEncCommonRateControlMode_CBR.0 as u32)
                .context("rate control mode")?;
            mf::set_u32(&codec, &CODECAPI_AVEncCommonMeanBitRate, bitrate).context("bitrate")?;
            mf::set_bool(&codec, &CODECAPI_AVLowLatencyMode, true).context("low latency mode")?;
            // A small rate buffer keeps every frame near its share of the
            // bitrate. With the default (often a second's worth) one frame
            // after a still period can be hundreds of kilobytes, which a slow
            // link needs a long time to carry.
            match mf::set_u32(&codec, &CODECAPI_AVEncCommonBufferSize, vbv_bits(bitrate, fps, vbv_frames, intel_default_vbv)) {
                Ok(()) => crate::log!("encoder rate buffer: {vbv_frames} frame(s)"),
                Err(e) => crate::log!("encoder ignores the rate buffer size: {e}"),
            }
            let _ = mf::set_u32(&codec, &CODECAPI_AVEncMPVDefaultBPictureCount, 0);
            let _ = mf::set_u32(&codec, &CODECAPI_AVEncMPVGOPSize, u16::MAX as u32);
            let hint = |on: bool, key, v: u32| match on {
                false => "not set",
                true if mf::set_u32(&codec, key, v).is_ok() => "taken",
                true => "ignored",
            };
            let layers = hint(opts.layers_hint, &CODECAPI_AVEncVideoTemporalLayerCount, 1);
            let scenario =
                hint(opts.scenario_hint, &CODECAPI_AVScenarioInfo, eAVScenarioInfo_DisplayRemoting.0 as u32);
            crate::log!("encoder hints: one temporal layer {layers}, desktop streaming {scenario}");
            let speed = opts.speed.unwrap_or_else(|| default_speed(name, fps)).min(100);
            match mf::set_u32(&codec, &CODECAPI_AVEncCommonQualityVsSpeed, speed) {
                Ok(()) => crate::log!("encoder quality-vs-speed set to {speed}"),
                Err(e) => crate::log!("encoder ignores quality-vs-speed: {e}"),
            }
            for (n, key, v) in extra {
                let r = if *v > u32::MAX as u64 || *key == CODECAPI_AVEncVideoEncodeFrameTypeQP {
                    mf::set_u64(&codec, key, *v)
                } else {
                    mf::set_u32(&codec, key, *v as u32)
                };
                crate::log!("encoder setting {n} = {v}: {}", r.map_or_else(|e| format!("refused ({e})"), |_| "taken".into()));
            }

            let out = mf::create_media_type()?;
            out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            out.SetGUID(&MF_MT_SUBTYPE, &opts.codec.subtype())?;
            out.SetUINT32(&MF_MT_AVG_BITRATE, bitrate)?;
            out.SetUINT64(&MF_MT_FRAME_SIZE, pack(width, height))?;
            out.SetUINT64(&MF_MT_FRAME_RATE, pack(fps, 1))?;
            out.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
            out.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            let yuv444 = opts.yuv444;
            let profile = match opts.codec {
                Codec::H264 => eAVEncH264VProfile_High.0 as u32,
                Codec::Hevc if yuv444 => eAVEncH265VProfile_Main_444_8.0 as u32,
                Codec::Hevc => eAVEncH265VProfile_Main_420_8.0 as u32,
            };
            out.SetUINT32(&MF_MT_MPEG2_PROFILE, profile)?;
            out.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
            out.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
            let _ = out.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32);
            let _ = out.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32);
            mft.SetOutputType(0, &out, 0).context("SetOutputType")?;

            let format = if yuv444 { MFVideoFormat_AYUV } else { MFVideoFormat_NV12 };
            let input = (0..)
                .map_while(|i| mft.GetInputAvailableType(0, i).ok())
                .find(|t| mf::subtype(t) == Some(format))
                .with_context(|| format!("encoder does not take {}", if yuv444 { "AYUV" } else { "NV12" }))?;
            input.SetUINT64(&MF_MT_FRAME_SIZE, pack(width, height))?;
            input.SetUINT64(&MF_MT_FRAME_RATE, pack(fps, 1))?;
            mft.SetInputType(0, &input, 0).context("SetInputType")?;

            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0).context("BEGIN_STREAMING")?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0).context("START_OF_STREAM")?;
            let normalizer = mft_normalizer(&mft, opts.codec);
            let ev = CreateEventW(None, false, false, PCWSTR::null()).context("CreateEventW")?;
            let event_slot = Arc::new(EventSlot { ev: EventHandle(ev), result: Mutex::new(None) });
            let event_cb: IMFAsyncCallback = EventCallback { slot: event_slot.clone() }.into();
            let is_intel = name.contains("Intel");
            let mf_enc = MfEncoder {
                mft,
                events,
                event_slot,
                event_cb,
                event_pending: false,
                codec,
                _mgr: mgr,
                credits: 0,
                ready: Default::default(),
                fps,
                vbv_frames,
                is_intel,
                preferred_input: intel_mf_preferred_input_size(is_intel, yuv444, width, height),
                index: 0,
                key_next: KeyRequest::Pending,
                rate_changed: false,
                inputs: Default::default(),
            };
            Ok(Encoder {
                backend: Backend::Mf(mf_enc),
                normalizer,
                name: name.to_owned(),
                format: opts.codec,
                yuv444,
                pending_444: yuv444,
                bitrate,
                rekeys_on_rate_change: false,
            })
        }
    }

    /// Windows Server can provide Media Foundation without an H.264 encoder.
    /// Prefer a native synchronous MFT, then use the built-in CPU codec.
    pub fn new_software(width: u32, height: u32, fps: u32, bitrate: u32) -> Result<Encoder> {
        mf::init_thread()?;
        let list = find_software_h264_encoders().unwrap_or_else(|e| {
            crate::log!("software H.264 enumeration failed: {e:#}");
            Vec::new()
        });
        Self::from_software_mfts(&list, width, height, fps, bitrate)
    }

    pub(crate) fn from_software_mfts(
        list: &[IMFActivate], width: u32, height: u32, fps: u32, bitrate: u32,
    ) -> Result<Encoder> {
        let native = list.iter().find_map(|act| {
            let name = mf::friendly_name(act);
            match unsafe { act.ActivateObject::<IMFTransform>() } {
                Ok(mft) => Some((mft, format!("{name} (software)"))),
                Err(e) => {
                    crate::log!("cannot activate software H.264 encoder {name}: {e}");
                    None
                }
            }
        });
        let Some((mft, name)) = native else {
            crate::log!("no active software H.264 MFT; using OpenH264");
            return Ok(Encoder {
                normalizer: BitstreamNormalizer::new(Codec::H264, &[]),
                backend: Backend::OpenH264(Box::new(cpu::CpuEncoder::new(width, height, fps)?)),
                name: "OpenH264 (software)".into(),
                format: Codec::H264,
                yuv444: false,
                pending_444: false,
                bitrate,
                rekeys_on_rate_change: false,
            });
        };
        unsafe {
            let codec: Option<ICodecAPI> = mft.cast().ok();
            if let Some(c) = codec.as_ref() {
                let _ = mf::set_u32(c, &CODECAPI_AVEncCommonRateControlMode, eAVEncCommonRateControlMode_CBR.0 as u32);
                let _ = mf::set_u32(c, &CODECAPI_AVEncCommonMeanBitRate, bitrate);
                let _ = mf::set_bool(c, &CODECAPI_AVLowLatencyMode, true);
                let _ = mf::set_u32(c, &CODECAPI_AVEncMPVDefaultBPictureCount, 0);
                let _ = mf::set_u32(c, &CODECAPI_AVEncMPVGOPSize, u16::MAX as u32);
                let _ = mf::set_u32(c, &CODECAPI_AVEncCommonQualityVsSpeed, 0);
                let threads = (std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4) / 2).max(1) as u32;
                let _ = mf::set_u32(c, &CODECAPI_AVEncNumWorkerThreads, threads);
            }

            let out = mf::create_media_type()?;
            out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            out.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            out.SetUINT32(&MF_MT_AVG_BITRATE, bitrate)?;
            out.SetUINT64(&MF_MT_FRAME_SIZE, pack(width, height))?;
            out.SetUINT64(&MF_MT_FRAME_RATE, pack(fps.max(1), 1))?;
            out.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
            out.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            out.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Main.0 as u32)?;
            let _ = out.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32);
            let _ = out.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32);
            let _ = out.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32);
            let _ = out.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32);
            mft.SetOutputType(0, &out, 0).context("SetOutputType (software H.264)")?;

            let input = (0..)
                .map_while(|i| mft.GetInputAvailableType(0, i).ok())
                .find(|t| mf::subtype(t) == Some(MFVideoFormat_NV12))
                .context("software H.264 encoder does not accept NV12")?;
            input.SetUINT64(&MF_MT_FRAME_SIZE, pack(width, height))?;
            input.SetUINT64(&MF_MT_FRAME_RATE, pack(fps.max(1), 1))?;
            input.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
            input.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            let _ = input.SetUINT32(&MF_MT_DEFAULT_STRIDE, width);
            mft.SetInputType(0, &input, 0).context("SetInputType (software H.264)")?;

            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;

            let info = mft.GetOutputStreamInfo(0).context("GetOutputStreamInfo (software H.264)")?;
            let provides_samples = (info.dwFlags
                & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0 as u32))
                != 0;
            let out_buf_size = info.cbSize.max(512 * 1024);
            let normalizer = mft_normalizer(&mft, Codec::H264);

            Ok(Encoder {
                normalizer,
                backend: Backend::SwMf(SwMfEncoder {
                    mft,
                    codec,
                    provides_samples,
                    out_buf_size,
                    width,
                    height,
                    fps: fps.max(1),
                    index: 0,
                    key_next: KeyRequest::Pending,
                }),
                name,
                format: Codec::H264,
                yuv444: false,
                pending_444: false,
                bitrate,
                rekeys_on_rate_change: false,
            })
        }
    }

    /// Takes effect from the next frame (if the encoder honours it; see P1-2).
    pub fn set_bitrate(&mut self, bps: u32) {
        match &mut self.backend {
            Backend::OpenH264(cpu) => {
                if cpu.set_bitrate(self.bitrate, bps) {
                    self.bitrate = bps;
                }
            }
            Backend::Qsv(q) => {
                q.set_bitrate(bps);
                self.bitrate = q.bitrate;
            }
            Backend::Nvenc(n) => {
                n.set_bitrate(bps);
                self.bitrate = n.bitrate;
            }
            Backend::Mf(m) => {
                if mf::set_u32(&m.codec, &CODECAPI_AVEncCommonMeanBitRate, bps).is_ok() {
                    self.bitrate = bps;
                    m.rate_changed = true;
                    // The rate buffer is in frames at the bitrate: one frame at a
                    // 2 Mbps start would hold a link grown to 30 Mbps to ~4 KB a frame.
                    // Intel's is half a second or more (`default_vbv_frames`).
                    if !m.is_intel {
                        let _ = mf::set_u32(
                            &m.codec,
                            &CODECAPI_AVEncCommonBufferSize,
                            vbv_bits(bps, m.fps, m.vbv_frames, false),
                        );
                    }
                }
            }
            Backend::SwMf(s) => {
                if let Some(c) = s.codec.as_ref()
                    && mf::set_u32(c, &CODECAPI_AVEncCommonMeanBitRate, bps).is_ok()
                {
                    self.bitrate = bps;
                }
            }
        }
    }

    pub fn request_key(&mut self) {
        match &mut self.backend {
            Backend::OpenH264(cpu) => cpu.request_key(),
            Backend::Qsv(q) => q.request_key(),
            Backend::Nvenc(n) => n.request_key(),
            Backend::Mf(m) => m.key_next = KeyRequest::Pending,
            Backend::SwMf(s) => s.key_next = KeyRequest::Pending,
        }
    }

    /// For enc-test experiments with Media Foundation settings.
    pub fn codec_api(&self) -> Option<&ICodecAPI> {
        match &self.backend {
            Backend::Mf(m) => Some(&m.codec),
            Backend::SwMf(s) => s.codec.as_ref(),
            Backend::Qsv(_) | Backend::Nvenc(_) | Backend::OpenH264(_) => None,
        }
    }

    /// The highest bitrate `set_bitrate` can give this encoder, if it has one
    /// (QSV: the rate it was made with). None: any.
    pub fn max_bitrate(&self) -> Option<u32> {
        match &self.backend {
            Backend::Qsv(q) => Some(q.max_bitrate()),
            Backend::Nvenc(_) | Backend::Mf(_) | Backend::SwMf(_) | Backend::OpenH264(_) => None,
        }
    }

    /// Preferred input texture dimensions (16-aligned for QSV zero-copy,
    /// 16-aligned width for Intel hardware NV12 MFT when `width % 16 != 0`, `None` otherwise).
    pub fn preferred_input_size(&self) -> Option<(u32, u32)> {
        match &self.backend {
            Backend::Qsv(q) => Some(q.aligned_size()),
            Backend::Mf(m) => m.preferred_input,
            Backend::Nvenc(_) | Backend::SwMf(_) | Backend::OpenH264(_) => None,
        }
    }

    /// Intel oneVPL (QSV) rather than a Media Foundation encoder.
    pub fn is_qsv(&self) -> bool {
        matches!(self.backend, Backend::Qsv(_))
    }

    /// Synchronous CPU encoder receiving packed NV12.
    pub fn is_software(&self) -> bool {
        matches!(self.backend, Backend::SwMf(_) | Backend::OpenH264(_))
    }

    /// Whether the encoder holds an accepted input frame or ready output frame
    /// waiting to be drained via `poll_output` without submitting another input.
    pub fn has_pending_output(&self) -> bool {
        match &self.backend {
            Backend::Mf(m) => m.has_pending_output(),
            Backend::Qsv(_) | Backend::Nvenc(_) | Backend::SwMf(_) | Backend::OpenH264(_) => false,
        }
    }

    /// Waits up to `timeout` for an already-accepted frame to finish encoding
    /// (async Media Foundation MFTs) without submitting a new input frame.
    pub fn poll_output(&mut self, timeout: Duration) -> Result<Option<Encoded>> {
        let output = match &mut self.backend {
            Backend::Mf(m) => m.poll_output(timeout, &mut self.normalizer, &mut self.rekeys_on_rate_change)?,
            Backend::Qsv(_) | Backend::Nvenc(_) | Backend::SwMf(_) | Backend::OpenH264(_) => None,
        };
        self.check_output(output)
    }

    /// Encodes one NV12 (AYUV if `yuv444`) frame and waits up to `timeout` for the result.
    /// `None` means the encoder has not produced it yet; it comes with a later call.
    pub fn encode(&mut self, nv12: &ID3D11Texture2D, timeout: Duration) -> Result<Option<Encoded>> {
        let output = match &mut self.backend {
            Backend::Qsv(q) => q.encode(nv12, timeout, &mut self.normalizer, &mut self.rekeys_on_rate_change)?,
            Backend::Nvenc(n) => n.encode(nv12, timeout, &mut self.normalizer, &mut self.rekeys_on_rate_change)?,
            Backend::Mf(m) => m.encode(nv12, timeout, &mut self.normalizer, &mut self.rekeys_on_rate_change)?,
            Backend::SwMf(_) | Backend::OpenH264(_) => bail!("software H.264 encoder requires CPU NV12 bytes via encode_nv12"),
        };
        self.check_output(output)
    }

    fn check_output(&mut self, output: Option<Encoded>) -> Result<Option<Encoded>> {
        if self.pending_444 && let Some(frame) = &output {
            verify_444_keyframe(frame).with_context(|| self.name.clone())?;
            self.pending_444 = false;
        }
        Ok(output)
    }

    /// Drive a single static test picture to output, draining accepted MF input before resubmitting.
    pub fn encode_test_picture(&mut self, tex: &ID3D11Texture2D, timeout: Duration) -> Result<Encoded> {
        let deadline = Instant::now() + timeout;
        loop {
            let rem = deadline.saturating_duration_since(Instant::now());
            if rem.is_zero() { bail!("{}: no output within {timeout:?}", self.name); }
            let wait = if matches!(self.backend, Backend::Qsv(_) | Backend::Nvenc(_)) { rem } else { rem.min(Duration::from_millis(200)) };
            let output = if self.has_pending_output() { self.poll_output(wait)? } else { self.encode(tex, wait)? };
            if let Some(frame) = output { return Ok(frame); }
        }
    }

    /// Encodes one tightly-packed NV12 CPU frame (`width * height * 3 / 2` bytes)
    /// using the synchronous software H.264 encoder backend.
    pub fn encode_nv12(&mut self, nv12_packed: &[u8]) -> Result<Option<Encoded>> {
        match &mut self.backend {
            Backend::OpenH264(cpu) => cpu.encode(nv12_packed, self.bitrate, &mut self.normalizer),
            Backend::SwMf(s) => s.encode(nv12_packed, &mut self.normalizer),
            _ => bail!("encode_nv12 is only supported on the software H.264 backend"),
        }
    }

    pub(crate) fn encode_nv12_sample(&mut self, sample: IMFSample) -> Result<Option<Encoded>> {
        match &mut self.backend {
            Backend::OpenH264(cpu) => {
                let (pts, duration) = cpu.sample_time();
                unsafe {
                    sample.SetSampleTime(pts)?;
                    sample.SetSampleDuration(duration)?;
                }
                mf::with_sample_bytes(&sample, |bytes| cpu.encode(bytes, self.bitrate, &mut self.normalizer))?
            }
            Backend::SwMf(s) => s.submit(sample, &mut self.normalizer),
            _ => bail!("CPU NV12 input requires the software H.264 backend"),
        }
    }
}

fn verify_444_keyframe(frame: &Encoded) -> Result<()> {
    let chroma = mf::hevc_chroma_format(&frame.data);
    let slice = mf::nal_units(&frame.data).filter(|n| n.len() >= 3)
        .map(|n| Codec::Hevc.nal_type(n[0])).find(|&t| t <= 31);
    anyhow::ensure!(frame.key && matches!(slice, Some(16..=21)) && chroma == Some(3),
        "first HEVC 4:4:4 output is not a verified keyframe (slice={slice:?}, SPS chroma_format_idc={chroma:?})");
    Ok(())
}

impl MfEncoder {
    fn has_pending_output(&self) -> bool {
        !self.inputs.is_empty() || !self.ready.is_empty()
    }

    fn poll_output(&mut self, timeout: Duration, norm: &mut BitstreamNormalizer, rekeys_on_rate_change: &mut bool) -> Result<Option<Encoded>> {
        if let Some(frame) = self.ready.pop_front() {
            return Ok(Some(frame));
        }
        let deadline = Instant::now() + timeout;
        while self.ready.is_empty() {
            if !self.pump(Some(deadline), norm, rekeys_on_rate_change)? {
                break;
            }
        }
        Ok(self.ready.pop_front())
    }

    fn encode(
        &mut self,
        nv12: &ID3D11Texture2D,
        timeout: Duration,
        norm: &mut BitstreamNormalizer,
        rekeys_on_rate_change: &mut bool,
    ) -> Result<Option<Encoded>> {
        let deadline = Instant::now() + timeout;
        while self.credits == 0 {
            if !self.pump(Some(deadline), norm, rekeys_on_rate_change)? {
                return Ok(self.ready.pop_front());
            }
        }
        let dur = 10_000_000 / self.fps as i64;
        let sample = mf::sample_from_texture(nv12, self.index * dur, dur)?;
        let force = (self.key_next != KeyRequest::Idle)
            .then(|| mf::set_u32(&self.codec, &CODECAPI_AVEncVideoForceKeyFrame, 1));
        loop {
            match unsafe { self.mft.ProcessInput(0, &sample, 0) } {
                Ok(()) => break,
                // Some encoders (Intel after a bitrate change) take back input
                // requests they already made; wait for a fresh one.
                Err(e) if e.code() == MF_E_NOTACCEPTING => {
                    self.credits = 0;
                    while self.credits == 0 {
                        if !self.pump(Some(deadline), norm, rekeys_on_rate_change)? {
                            return Ok(self.ready.pop_front());
                        }
                    }
                }
                Err(e) => return Err(e).context("ProcessInput"),
            }
        }
        let asked = force.is_some();
        if let Some(result) = force {
            self.key_next.forced(self.index * dur, result);
        }
        self.index += 1;
        self.credits -= 1;
        self.inputs.push_back((asked, std::mem::take(&mut self.rate_changed)));
        while self.ready.is_empty() {
            if !self.pump(Some(deadline), norm, rekeys_on_rate_change)? {
                break;
            }
        }
        Ok(self.ready.pop_front())
    }

    /// Handles one event. With a deadline, waits for it via `BeginGetEvent`;
    /// returns false when the deadline passed without an event.
    fn pump(&mut self, deadline: Option<Instant>, norm: &mut BitstreamNormalizer, rekeys_on_rate_change: &mut bool) -> Result<bool> {
        if !self.event_pending {
            match unsafe { self.events.GetEvent(MF_EVENT_FLAG_NO_WAIT) } {
                Ok(ev) => return self.handle_event(&ev, norm, rekeys_on_rate_change),
                Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => {
                    if deadline.is_none_or(|d| Instant::now() >= d) {
                        return Ok(false);
                    }
                    unsafe { self.events.BeginGetEvent(&self.event_cb, None::<&windows::core::IUnknown>) }
                        .context("BeginGetEvent")?;
                    self.event_pending = true;
                }
                Err(e) => return Err(e).context("GetEvent"),
            }
        }

        let wait_ms = match deadline {
            None => 0,
            Some(d) => {
                let rem = d.saturating_duration_since(Instant::now());
                if rem.is_zero() {
                    0
                } else {
                    rem.as_micros().div_ceil(1000).min(u32::MAX as u128 - 1) as u32
                }
            }
        };
        let wait = unsafe { WaitForSingleObject(self.event_slot.ev.0, wait_ms) };
        if wait == WAIT_TIMEOUT {
            return Ok(false);
        }
        if wait != WAIT_OBJECT_0 {
            bail!("WaitForSingleObject on encoder event failed: {wait:?}");
        }
        let res = self.event_slot.result.lock().unwrap().take().context("encoder callback signaled without result")?;
        self.event_pending = false;
        let ev = unsafe { self.events.EndGetEvent(&res) }.context("EndGetEvent")?;
        self.handle_event(&ev, norm, rekeys_on_rate_change)
    }

    fn handle_event(&mut self, ev: &IMFMediaEvent, norm: &mut BitstreamNormalizer, rekeys_on_rate_change: &mut bool) -> Result<bool> {
        let t = unsafe { ev.GetType()? };
        if t == METransformNeedInput.0 as u32 {
            self.credits += 1;
        } else if t == METransformHaveOutput.0 as u32 {
            self.pull(norm, rekeys_on_rate_change)?;
        } else if t == MEError.0 as u32 {
            // Intel sends this, with a status that says success, after a
            // bitrate change it cannot take. The frame in flight never
            // comes out and the encoder asks for no more input (or the
            // next ProcessInput fails with E_FAIL): it is dead.
            let hr = unsafe { ev.GetStatus()? };
            bail!("encoder error event (status {hr:?})");
        }
        Ok(true)
    }

    fn pull(&mut self, norm: &mut BitstreamNormalizer, rekeys_on_rate_change: &mut bool) -> Result<()> {
        unsafe {
            let mut buf = [MFT_OUTPUT_DATA_BUFFER { dwStreamID: 0, ..Default::default() }];
            let mut status = 0u32;
            let r = self.mft.ProcessOutput(0, &mut buf, &mut status);
            let sample = std::mem::ManuallyDrop::take(&mut buf[0].pSample);
            drop(std::mem::ManuallyDrop::take(&mut buf[0].pEvents));
            match r {
                Ok(()) => {}
                Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                    let t = self.mft.GetOutputAvailableType(0, 0)?;
                    self.mft.SetOutputType(0, &t, 0)?;
                    *norm = mft_normalizer(&self.mft, norm.codec);
                    return Ok(());
                }
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()),
                Err(e) => return Err(e).context("ProcessOutput"),
            }
            let sample = sample.context("encoder gave no sample")?;
            let qp = sample.GetUINT64(&MFSampleExtension_VideoEncodeQP).ok().map(|q| (q & 0xffff) as u32);
            let frame = norm.frame(mf::bytes_from_sample(&sample)?, qp);
            let (asked, after_change) = self.inputs.pop_front().unwrap_or_default();
            if frame.key && !asked && after_change && !*rekeys_on_rate_change {
                *rekeys_on_rate_change = true;
                crate::log!("encoder starts a key frame on every bitrate change; changing the bitrate rarely from now on");
            }
            if frame.key { self.key_next.on_key(sample.GetSampleTime().ok()); }
            self.ready.push_back(frame);
            Ok(())
        }
    }
}

impl SwMfEncoder {
    fn encode(&mut self, nv12_packed: &[u8], norm: &mut BitstreamNormalizer) -> Result<Option<Encoded>> {
        let expected = (self.width as usize) * (self.height as usize) * 3 / 2;
        if nv12_packed.len() < expected {
            bail!("NV12 buffer too small: got {}, need {expected}", nv12_packed.len());
        }
        self.submit(mf::sample_from_bytes(&nv12_packed[..expected], 0)?, norm)
    }

    fn submit(&mut self, sample: IMFSample, norm: &mut BitstreamNormalizer) -> Result<Option<Encoded>> {
        let dur = 10_000_000 / self.fps as i64;
        unsafe {
            sample.SetSampleTime(self.index * dur)?;
            sample.SetSampleDuration(dur)?;
        }
        let force = self.codec.as_ref().filter(|_| self.key_next != KeyRequest::Idle)
            .map(|c| mf::set_u32(c, &CODECAPI_AVEncVideoForceKeyFrame, 1));
        let first = match unsafe { self.mft.ProcessInput(0, &sample, 0) } {
            Ok(()) => None,
            Err(e) if e.code() == MF_E_NOTACCEPTING => {
                let first = self.pull(norm)?;
                unsafe { self.mft.ProcessInput(0, &sample, 0) }.context("ProcessInput (software H.264)")?;
                first
            }
            Err(e) => return Err(e).context("ProcessInput (software H.264)"),
        };
        if let Some(result) = force {
            self.key_next.forced(self.index * dur, result);
        }
        self.index += 1;
        if first.is_some() { return Ok(first); }
        self.pull(norm)
    }

    fn pull(&mut self, norm: &mut BitstreamNormalizer) -> Result<Option<Encoded>> {
        loop {
            unsafe {
                let alloc_sample = if self.provides_samples {
                    None
                } else {
                    let s = mf::create_sample()?;
                    let b = mf::create_memory_buffer(self.out_buf_size)?;
                    s.AddBuffer(&b)?;
                    Some(s)
                };
                let mut buf = [MFT_OUTPUT_DATA_BUFFER {
                    dwStreamID: 0,
                    pSample: std::mem::ManuallyDrop::new(alloc_sample),
                    ..Default::default()
                }];
                let mut status = 0u32;
                let r = self.mft.ProcessOutput(0, &mut buf, &mut status);
                let sample = std::mem::ManuallyDrop::take(&mut buf[0].pSample);
                drop(std::mem::ManuallyDrop::take(&mut buf[0].pEvents));
                match r {
                    Ok(()) => {
                        let sample = sample.context("software H.264 encoder gave no sample")?;
                        let frame = norm.frame(mf::bytes_from_sample(&sample)?, None);
                        if frame.key { self.key_next.on_key(sample.GetSampleTime().ok()); }
                        return Ok(Some(frame));
                    }
                    Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                        let t = self.mft.GetOutputAvailableType(0, 0)?;
                        self.mft.SetOutputType(0, &t, 0)?;
                        *norm = mft_normalizer(&self.mft, Codec::H264);
                        let info = self.mft.GetOutputStreamInfo(0)?;
                        self.out_buf_size = self.out_buf_size.max(info.cbSize);
                        continue;
                    }
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(None),
                    Err(e) => return Err(e).context("ProcessOutput (software H.264)"),
                }
            }
        }
    }
}

impl Drop for SwMfEncoder {
    fn drop(&mut self) {
        unsafe {
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            if let Ok(s) = self.mft.cast::<IMFShutdown>() {
                let _ = s.Shutdown();
            }
        }
    }
}

impl Drop for MfEncoder {
    fn drop(&mut self) {
        unsafe {
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, 0);
            if let Ok(s) = self.mft.cast::<IMFShutdown>() {
                let _ = s.Shutdown();
            }
        }
    }
}

fn vbv_bits(bitrate: u32, fps: u32, frames: f64, intel_default: bool) -> u32 {
    let min = if intel_default { INTEL_MF_MIN_VBV_BITS as f64 } else { 8_000.0 };
    (bitrate as f64 / fps.max(1) as f64 * frames).max(min) as u32
}

// Parameter sets belong to one output configuration, never to a device or codec globally.
pub(crate) struct BitstreamNormalizer {
    codec: Codec,
    sets: [Vec<Vec<u8>>; 3],
}

impl BitstreamNormalizer {
    fn is_valid_set(codec: Codec, nal: &[u8]) -> bool {
        let hevc = codec == Codec::Hevc;
        nal.len() >= if hevc { 3 } else { 2 } && nal[0] & 0x80 == 0 && (!hevc || nal[1] & 7 != 0)
    }

    fn new(codec: Codec, header: &[u8]) -> Self {
        let base = if codec == Codec::Hevc { 32 } else { 7 };
        let mut norm = Self { codec, sets: Default::default() };
        for nal in mf::nal_units(header).filter(|n| !n.is_empty()) {
            let t = codec.nal_type(nal[0]);
            if codec.is_stream_header(t) && Self::is_valid_set(codec, nal) {
                let slot = &mut norm.sets[usize::from(t - base)];
                if !slot.iter().any(|s| s.as_slice() == nal) {
                    slot.push(nal.to_vec());
                }
            }
        }
        norm
    }

    pub(crate) fn frame(&mut self, mut data: Vec<u8>, qp: Option<u32>) -> Encoded {
        let original_len = data.len();
        while data.last() == Some(&0) { data.pop(); }
        let codec = self.codec;
        mf::strip_filler_nalus(&mut data, codec);
        let padding = original_len - data.len();
        let key = mf::has_idr(&data, codec);
        let (base, count, aud) = if codec == Codec::Hevc { (32, 3, 35) } else { (7, 2, 9) };
        let mut seen_slots = 0u8;
        let mut max_slot = 0usize;
        let mut body = false;
        let mut misordered = false;
        let mut any_header = false;
        let mut invalid_header = false;
        let mut all_known = true;
        for nal in mf::nal_units(&data).filter(|n| !n.is_empty()) {
            let t = codec.nal_type(nal[0]);
            if codec.is_stream_header(t) {
                any_header = true;
                let slot = usize::from(t - base);
                misordered |= body || slot < max_slot;
                max_slot = max_slot.max(slot);
                if Self::is_valid_set(codec, nal) {
                    seen_slots |= 1 << slot;
                    if !self.sets[slot].iter().any(|s| s.as_slice() == nal) {
                        all_known = false;
                    }
                } else {
                    invalid_header = true;
                    all_known = false;
                }
            } else if t != aud {
                body = true;
            }
        }
        if (key || !all_known) && seen_slots != 0 {
            for (i, slot) in self.sets[..count].iter_mut().enumerate() {
                if seen_slots & (1 << i) != 0 { slot.clear(); }
            }
            for nal in mf::nal_units(&data).filter(|n| !n.is_empty()) {
                let t = codec.nal_type(nal[0]);
                if codec.is_stream_header(t) && Self::is_valid_set(codec, nal) {
                    let slot = &mut self.sets[usize::from(t - base)];
                    if !slot.iter().any(|s| s.as_slice() == nal) {
                        slot.push(nal.to_vec());
                    }
                }
            }
        }
        let sets = &self.sets[..count];
        let missing_inline = seen_slots != (1u8 << count) - 1;
        let complete = key
            && sets.iter().all(|s| !s.is_empty())
            && (missing_inline || misordered || invalid_header);
        // Omit identical RepeatPPS on inter pictures, but deliver real midstream changes.
        if complete || (!key && body && any_header && all_known) {
            let extra: usize = if complete {
                sets.iter().flatten().map(|s| 4 + s.len()).sum()
            } else {
                0
            };
            let mut out = Vec::with_capacity(data.len() + extra);
            let mut insert = complete;
            for nal in mf::nal_units(&data).filter(|n| !n.is_empty()) {
                let t = codec.nal_type(nal[0]);
                if codec.is_stream_header(t) { continue; }
                if insert && t != aud {
                    for set in sets.iter().flatten() {
                        out.extend_from_slice(&[0, 0, 0, 1]);
                        out.extend_from_slice(set);
                    }
                    insert = false;
                }
                out.extend_from_slice(&[0, 0, 0, 1]);
                out.extend_from_slice(nal);
            }
            data = out;
        }
        Encoded { data, key, qp, padding }
    }
}

fn mft_normalizer(mft: &IMFTransform, codec: Codec) -> BitstreamNormalizer {
    let header = unsafe { (|| -> windows_core::Result<Vec<u8>> {
        let t = mft.GetOutputCurrentType(0)?;
        let mut v = vec![0; t.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER)? as usize];
        t.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut v, None)?;
        Ok(v)
    })() };
    BitstreamNormalizer::new(codec, &header.unwrap_or_default())
}

/// Intel hardware NV12 MFT on some drivers (e.g. UHD 620) misreads unaligned
/// widths such as 1366x768 as all-zero; pad width only to a 16-pixel multiple
/// while leaving 16-aligned widths (1280x720, 1920x1080, 2560x1440, ...) as None.
fn intel_mf_preferred_input_size(is_intel: bool, yuv444: bool, width: u32, height: u32) -> Option<(u32, u32)> {
    if is_intel && !yuv444 && width % 16 != 0 {
        Some((width.next_multiple_of(16), height))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{INTEL_MF_MIN_VBV_BITS, default_speed, default_vbv_frames, vbv_bits};

    #[test]
    fn hevc444_output_requires_both_sps_and_random_access_slice() {
        let mut frame = super::Encoded { data: vec![0,0,1,0x42,1,1,4,8,0,0,3,0,0x9e,8,0,0,3,0,0,0x1e,0x90,4],
            key: true, qp: None, padding: 0 };
        let slice = frame.data.len();
        assert!(super::verify_444_keyframe(&frame).is_err()); // header only
        frame.data.extend_from_slice(&[0,0,1,0x26,1,0x80]);
        assert!(super::verify_444_keyframe(&frame).is_ok());
        frame.key = false;
        assert!(super::verify_444_keyframe(&frame).is_err());
        frame.key = true;
        frame.data[slice + 3] = 2; // inter slice mislabeled as a keyframe
        assert!(super::verify_444_keyframe(&frame).is_err());
        frame.data = vec![0,0,1,0x42,1,1,1,0x60,0,0,3,0,0x90,0,0,3,0,0,3,0,0x1e,0xa0, 0,0,1,0x26,1,0x80];
        assert!(super::verify_444_keyframe(&frame).is_err()); // real 420 SPS, IDR
    }

    #[test]
    fn failed_force_retries_until_success_or_matching_key() {
        use super::KeyRequest;
        let mut request = KeyRequest::Pending;
        request.forced(100, Err(anyhow::anyhow!("force failed")));
        request.forced(200, Err(anyhow::anyhow!("retry failed")));
        request.on_key(Some(99));
        assert_eq!(request, KeyRequest::RetryFrom(100));
        request.on_key(Some(100));
        assert_eq!(request, KeyRequest::Idle);
        request = KeyRequest::Pending;
        request.on_key(Some(200));
        assert_eq!(request, KeyRequest::Pending);
        request.forced(300, Err(anyhow::anyhow!("force failed")));
        request.forced(400, Ok(()));
        assert_eq!(request, KeyRequest::Idle);
    }

    #[test]
    fn keyframes_learn_inline_sets_and_replace_partial_headers_after_aud() {
        use super::{BitstreamNormalizer, Codec};
        for (codec, first, aud, sei, idr) in [
            (Codec::H264, vec![0x67, 0x68], 9, 6, 0x65),
            (Codec::Hevc, vec![64, 66, 68], 70, 78, 38),
        ] {
            let mut norm = BitstreamNormalizer::new(codec, &[]);
            let mut frame = vec![0, 0, 1, idr, 1, 2];
            frame = norm.frame(frame, None).data;
            assert!(norm.sets.iter().all(Vec::is_empty));
            assert_eq!(frame, [0, 0, 1, idr, 1, 2]);
            for generation in [3, 4] {
                let header: Vec<_> = first.iter().flat_map(|&h| [0, 0, 0, 1, h, 1, generation]).collect();
                let full = [header.as_slice(), &[0, 0, 1, idr, 1, 2]].concat();
                frame = full.clone();
                frame = norm.frame(frame, None).data;
                assert_eq!(frame, full);
                assert_eq!(
                    norm.frame(vec![0, 0, 1, idr, 1, 2], None).data,
                    [header.as_slice(), &[0, 0, 0, 1, idr, 1, 2]].concat()
                );
                frame = vec![0, 0, 1, aud, 1, 9, 0, 0, 1, first[0], 1, 8, 0, 0, 1, sei, 1, 7, 0, 0, 1, idr, 1, 6];
                frame = norm.frame(frame, None).data;
                let mut expected_header: Vec<u8> = vec![0, 0, 0, 1, first[0], 1, 8];
                for &h in &first[1..] {
                    expected_header.extend_from_slice(&[0, 0, 0, 1, h, 1, generation]);
                }
                assert_eq!(frame, [&[0, 0, 0, 1, aud, 1, 9][..], &expected_header, &[0, 0, 0, 1, sei, 1, 7, 0, 0, 0, 1, idr, 1, 6]].concat());
            }
        }
    }

    #[test]
    fn repeat_pps_changes_and_idr_completion() {
        for (codec, sets, p, idr, filler) in [
            (super::Codec::H264, &[0x67, 0x68][..], 0x41, 0x65, 12),
            (super::Codec::Hevc, &[64, 66, 68][..], 2, 40, 76),
        ] {
            let n = |t, v| [0, 0, 0, 1, t, 1, v];
            let header: Vec<_> = sets.iter().flat_map(|&t| n(t, 7)).collect();
            let pps = *sets.last().unwrap();
            let mut norm = super::BitstreamNormalizer::new(codec, &header);
            let repeat = [n(pps, 7), n(p, 9), n(filler, 0x80)].concat();
            let frame = norm.frame([&repeat[..], &[0, 0]].concat(), Some(18));
            assert!(!frame.key);
            assert_eq!((frame.data.as_slice(), frame.padding, frame.qp), (&n(p, 9)[..], 9, Some(18)));

            let changed = [n(pps, 8), n(p, 9)].concat();
            assert_eq!(norm.frame(changed.clone(), None).data, changed);
            let frame = norm.frame(n(idr, 9).to_vec(), None);
            let mut updated = header.clone();
            *updated.last_mut().unwrap() = 8;
            assert!(frame.key);
            assert_eq!(frame.data, [updated.as_slice(), &n(idr, 9)].concat());
            // A new configuration cannot inherit the old SPS/PPS.
            let mut fresh = super::BitstreamNormalizer::new(codec, &n(pps, 8));
            assert_eq!(fresh.frame(n(idr, 9).to_vec(), None).data, n(idr, 9));
        }
    }

    #[test]
    fn non_idr_i_and_normal_p_keep_original_buffer() {
        for (codec, data) in [
            (super::Codec::H264, vec![0, 0, 1, 0x41, 0xb8]), // non-IDR I slice (slice_type=2)
            (super::Codec::H264, vec![0, 0, 1, 0x41, 0xe0]), // P
            (super::Codec::Hevc, vec![0, 0, 1, 42, 1, 0x80]), // CRA, not IDR
            (super::Codec::Hevc, vec![0, 0, 1, 2, 1, 0x80]),
        ] {
            let expected = data.clone();
            let (ptr, cap) = (data.as_ptr(), data.capacity());
            let frame = super::BitstreamNormalizer::new(codec, &[]).frame(data, None);
            assert!(!frame.key);
            assert_eq!(frame.padding, 0);
            assert_eq!((frame.data.as_ptr(), frame.data.capacity()), (ptr, cap));
            assert_eq!(frame.data, expected);
        }
    }

    #[test]
    fn reordered_or_late_sets_move_before_slice_once() {
        let mut n = super::BitstreamNormalizer::new(super::Codec::H264, &[]);
        let data = vec![0,0,1,0x68,2, 0,0,1,0x65,7, 0,0,1,0x67,3, 0,0,1,0x68,4];
        let frame = n.frame(data, None);
        assert!(frame.key);
        assert_eq!(frame.data, [0,0,0,1,0x67,3, 0,0,0,1,0x68,2, 0,0,0,1,0x68,4, 0,0,0,1,0x65,7]);
        let truncated = vec![0,0,1,0x68, 0,0,1,0x65,5];
        assert_eq!(n.frame(truncated, None).data, [0,0,0,1,0x67,3, 0,0,0,1,0x68,2, 0,0,0,1,0x68,4, 0,0,0,1,0x65,5]);
        let reversed = vec![0,0,1,0x68,6, 0,0,1,0x67,5, 0,0,1,0x65,8];
        assert_eq!(n.frame(reversed, None).data, [0,0,0,1,0x67,5, 0,0,0,1,0x68,6, 0,0,0,1,0x65,8]);
    }

    #[test]
    fn multi_pps_keyframes_are_preserved_and_cached_across_repeat_pps() {
        for (codec, prefix, pps, p, idr) in [
            (super::Codec::H264, &[0x67][..], 0x68, 0x41, 0x65),
            (super::Codec::Hevc, &[64, 66][..], 68, 2, 38),
        ] {
            let n = |t, v| [0, 0, 0, 1, t, 1, v];
            let mut header: Vec<u8> = prefix.iter().flat_map(|&t| n(t, 1)).collect();
            header.extend_from_slice(&n(pps, 2));
            header.extend_from_slice(&n(pps, 3));
            let keyframe = [header.as_slice(), &n(idr, 9)].concat();
            let mut norm = super::BitstreamNormalizer::new(codec, &[]);
            let input = keyframe.clone();
            let (ptr, cap) = (input.as_ptr(), input.capacity());
            let first = norm.frame(input, None);
            assert!(first.key);
            assert_eq!(first.data, keyframe);
            assert_eq!((first.data.as_ptr(), first.data.capacity()), (ptr, cap));

            // RepeatPPS on an inter frame strips the redundant PPS without erasing the second PPS.
            let repeat = [n(pps, 2), n(p, 5)].concat();
            assert_eq!(norm.frame(repeat, None).data, n(p, 5));

            // Subsequent headerless IDR gets the full multi-PPS set back in order.
            let completed = norm.frame(n(idr, 10).to_vec(), None);
            assert!(completed.key);
            assert_eq!(completed.data, [header.as_slice(), &n(idr, 10)].concat());
        }
    }

    #[test]
    fn default_speed_balances_quality_and_high_refresh() {
        assert_eq!(default_speed("Intel Quick Sync Video H.264 Encoder MFT", 60), 50);
        assert_eq!(default_speed("Intel Quick Sync Video H.264 Encoder MFT", 120), 0);
        assert_eq!(default_speed("NVIDIA H.264 Encoder MFT", 60), 50);
        assert_eq!(default_speed("NVIDIA H.264 Encoder MFT", 90), 33);
        assert_eq!(default_speed("NVIDIA H.264 Encoder MFT", 144), 20);
    }

    #[test]
    fn intel_mf_vbv_avoids_legacy_truncation_floor() {
        let intel = "Intel® Quick Sync Video H.264 Encoder MFT";
        assert_eq!(default_vbv_frames(intel, 30), 15.0);
        assert_eq!(default_vbv_frames(intel, 60), 30.0);
        assert_eq!(default_vbv_frames("NVIDIA H.264 Encoder MFT", 60), 1.0);
        // Low bitrate still respects the 250 KB (2 Mbit) floor on Intel MF.
        assert_eq!(vbv_bits(2_000_000, 30, default_vbv_frames(intel, 30), true), INTEL_MF_MIN_VBV_BITS);
        // Normal bitrate scales to half a second of buffer.
        assert_eq!(vbv_bits(10_000_000, 30, default_vbv_frames(intel, 30), true), 5_000_000);
        // Explicit override or non-Intel stays unfloored.
        assert_eq!(vbv_bits(10_000_000, 30, 1.0, false), 333_333);
    }

    #[test]
    fn issue11_missing_h264_mft_still_supports_rate_changes_and_key_requests() -> anyhow::Result<()> {
        use crate::mf::{Codec, nal_types};
        let mut enc = super::Encoder::from_software_mfts(&[], 320, 180, 30, 2_000_000)?;
        assert!(enc.is_software());
        assert_eq!(enc.format, Codec::H264);
        assert!(!enc.has_pending_output());
        enc.request_key();
        enc.set_bitrate(750_000);
        let mut nv12 = vec![128; 320 * 180 * 3 / 2];
        assert!(enc.encode_nv12(&nv12[..nv12.len() - 1]).is_err());
        for (index, rate) in [750_000, 1_500_000, 600_000, 1_000_000].into_iter().enumerate() {
            enc.set_bitrate(rate);
            assert_eq!(enc.bitrate, rate);
            if index == 3 { enc.request_key(); }
            nv12[0] = 64 + index as u8;
            let frame = enc.encode_nv12(&nv12)?.expect("synchronous OpenH264 frame");
            let nals = nal_types(&frame.data, Codec::H264);
            assert_eq!(frame.key, index == 0 || index == 3, "{nals:?}");
            if frame.key {
                assert!(nals.contains(&7) && nals.contains(&8) && nals.contains(&5));
            } else {
                assert!(nals.contains(&1));
            }
        }
        Ok(())
    }

    #[test]
    fn software_h264_encoder_produces_valid_annex_b_frames() {
        let mut enc = super::Encoder::new_software(320, 180, 30, 1_000_000)
            .expect("a software H.264 encoder should initialize");
        assert_eq!(enc.format, crate::mf::Codec::H264);
        assert!(enc.name.contains("software"));
        let mut nv12 = vec![128u8; 320 * 180 * 3 / 2];
        let mut got_key = false;
        let mut got_frames = 0usize;
        for i in 0..10u8 {
            // Vary luma slightly each frame so encoder emits real slices.
            nv12[..320 * 180].fill(64u8.wrapping_add(i * 12));
            if let Some(frame) = enc.encode_nv12(&nv12).expect("software encode frame") {
                assert!(!frame.data.is_empty());
                let nals = crate::mf::nal_types(&frame.data, crate::mf::Codec::H264);
                assert!(!nals.is_empty(), "expected H.264 NAL units");
                if frame.key {
                    assert!(nals.contains(&7), "key frame must include SPS");
                    assert!(nals.contains(&8), "key frame must include PPS");
                    got_key = true;
                }
                got_frames += 1;
            }
        }
        assert!(got_key, "software H.264 MFT should emit at least one key frame");
        assert!(got_frames >= 2, "software H.264 MFT should emit multiple frames");
        assert!(!enc.has_pending_output(), "software H.264 MFT never reports async pending output");
        assert!(
            enc.poll_output(std::time::Duration::from_millis(10)).expect("poll_output").is_none(),
            "software H.264 MFT poll_output should return Ok(None)"
        );
    }

    #[test]
    fn intel_mf_preferred_input_size_pads_only_unaligned_nv12_width() {
        use super::intel_mf_preferred_input_size as pref;
        // Intel hardware NV12 MFT with width % 16 != 0 -> pad width only.
        assert_eq!(pref(true, false, 1366, 768), Some((1376, 768)));
        assert_eq!(pref(true, false, 1366, 766), Some((1376, 766)));
        // 16-aligned widths (including 1920x1080 whose height is not 16-aligned) stay None.
        assert_eq!(pref(true, false, 1280, 720), None);
        assert_eq!(pref(true, false, 1920, 1080), None);
        assert_eq!(pref(true, false, 2560, 1440), None);
        assert_eq!(pref(true, false, 3840, 2160), None);
        // AYUV (4:4:4) and non-Intel MFTs are never touched.
        assert_eq!(pref(true, true, 1366, 768), None);
        assert_eq!(pref(false, false, 1366, 768), None);
    }
}

//! Windows.Graphics.Capture (WGC) of one display, with the pointer left out
//! of the image. DXGI duplication draws the pointer into the image while a
//! window is dragged, and the viewer, which shows a pointer of its own, then
//! shows two (observed on a 120 Hz laptop, 2026-11-19); WGC with cursor capture off never does.
//!
//! WGC does not start as SYSTEM (0x80070424) and cannot see the Winlogon
//! desktop (lock, login and UAC screens). So the service's helper (SYSTEM)
//! runs `remote-control capture-agent` as the console user, which captures
//! and hands every frame over in textures shared on the graphics card,
//! guarded by a shared D3D11.4 fence when available (with a keyed-mutex
//! fallback). On
//! Winlogon the helper duplicates with DXGI as before (`capture`).
//!
//! Measured on a laptop (2880x1920, 120 Hz, 2026-11-19) with an animated
//! square, from drawn to in the helper's hands: DXGI 114.6 fps, median 8.5 ms,
//! p99 16.8; WGC through the agent 119.4 fps, median 12.1 ms, p99 18.2, and
//! about 34 ms of CPU per second more for both processes together.

use std::{
    io::{BufRead, BufReader, Read, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use windows::{
    Foundation::{TimeSpan, TypedEventHandler},
    Graphics::{
        Capture::{Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession},
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
    },
    Win32::{
        Foundation::{CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, GENERIC_ALL, HANDLE, HWND, S_OK, WAIT_OBJECT_0, WAIT_TIMEOUT},
        Graphics::{
            Direct3D11::{
                D3D11_BIND_UNORDERED_ACCESS, D3D11_CPU_ACCESS_READ, D3D11_FENCE_FLAG_SHARED, D3D11_MAP_READ,
                D3D11_MAPPED_SUBRESOURCE, D3D11_RESOURCE_MISC_SHARED, D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX,
                D3D11_RESOURCE_MISC_SHARED_NTHANDLE, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
                ID3D11ComputeShader, ID3D11Device1, ID3D11Device5, ID3D11DeviceContext4, ID3D11Fence,
                ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11UnorderedAccessView,
            },
            Dxgi::{
                Common::{
                    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT,
                    DXGI_FORMAT_R32_UINT, DXGI_SAMPLE_DESC,
                },
                CreateDXGIFactory1, DXGI_ERROR_NOT_FOUND, DXGI_SHARED_RESOURCE_READ,
                DXGI_SHARED_RESOURCE_WRITE, IDXGIDevice, IDXGIFactory1, IDXGIKeyedMutex, IDXGIOutput1,
                IDXGIResource1,
            },
            Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFOEXW},
        },
        System::{
            Performance::QueryPerformanceCounter,
            Threading::{CreateEventW, GetCurrentProcess, SetEvent, WaitForSingleObject},
            WinRT::{
                Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
                Graphics::Capture::IGraphicsCaptureItemInterop,
                RO_INIT_MULTITHREADED, RoInitialize,
            },
        },
    },
    core::{Interface, PCWSTR, s},
};

use crate::{capture::Grab, gpu::Gpu, log, term_proc};

fn qpc() -> i64 {
    let mut v = 0;
    unsafe {
        let _ = QueryPerformanceCounter(&mut v);
    }
    v
}

/// An event handle, closed when the last owner goes.
struct Event(HANDLE);

// Kernel handles may be used from any thread.
unsafe impl Send for Event {}
unsafe impl Sync for Event {}

impl Drop for Event {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

#[derive(Debug)]
pub(crate) struct Unavailable;

impl std::fmt::Display for Unavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("WGC unavailable")
    }
}

fn empty_item() -> anyhow::Error {
    anyhow!("WGC item has zero size").context(Unavailable)
}

const STABILIZE_HLSL: &str = r#"
Texture2D<float4> snapshot : register(t0);
Texture2D<float4> live : register(t1);
RWTexture2D<uint> bad : register(u0);
groupshared uint failed;

void check(uint3 p, uint i, bool require_opaque) {
    if (i == 0) failed = 0;
    GroupMemoryBarrierWithGroupSync();
    uint w, h;
    snapshot.GetDimensions(w, h);
    if (p.x < w && p.y < h) {
        float4 v = snapshot[p.xy];
        // A composed SDR monitor is opaque; a partly cleared tile can
        // otherwise look unchanged on both reads while DWM is mid-clear.
        if ((require_opaque && v.a < 1.0) || any(v != live[p.xy])) {
            InterlockedOr(failed, 1);
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (i == 0 && failed != 0) InterlockedOr(bad[uint2(0, 0)], 1);
}

[numthreads(16, 16, 1)]
void main_opaque(uint3 p : SV_DispatchThreadID, uint i : SV_GroupIndex) {
    check(p, i, true);
}

[numthreads(16, 16, 1)]
void main_diff(uint3 p : SV_DispatchThreadID, uint i : SV_GroupIndex) {
    check(p, i, false);
}
"#;

/// Paravirtualized (Hyper-V GPU-P) WGC frames can still be mid-write by DWM
/// when `FrameArrived` fires because cross-process implicit WDDM sync is not
/// serialized across the host vGPU bridge. Hold the same `Direct3D11CaptureFrame`
/// open, snapshot it to a private texture, and verify on-GPU that the live WGC
/// surface matches before handing the snapshot downstream. Bare-metal GPUs
/// never instantiate this type.
struct FrameStabilizer {
    snapshot: ID3D11Texture2D,
    snapshot_srv: ID3D11ShaderResourceView,
    shader: ID3D11ComputeShader,
    flag: ID3D11Texture2D,
    flag_uav: ID3D11UnorderedAccessView,
    readback: ID3D11Texture2D,
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
    head_start: Duration,
    verify_gap: Duration,
    retried_frames: std::cell::Cell<u64>,
    dropped: std::cell::Cell<u64>,
    consecutive_drops: std::cell::Cell<u32>,
}

const GPUP_HEAD_START: Duration = Duration::from_micros(2600);
const GPUP_VERIFY_GAP: Duration = Duration::from_micros(1700);
const GPUP_MAX_ATTEMPTS: u32 = 3;
const GPUP_MAX_CONSECUTIVE_DROPS: u32 = 30;

enum StabilizeOutcome<'a> {
    Stable(&'a ID3D11Texture2D),
    Unstable,
    Mismatch,
}

fn should_log_count(n: u64) -> bool {
    n.is_power_of_two() || n % 100 == 0
}

impl FrameStabilizer {
    fn new(gpu: &Gpu, width: u32, height: u32, fp16: bool, require_opaque: bool) -> Result<Self> {
        Self::with_delays(gpu, width, height, fp16, require_opaque, GPUP_HEAD_START, GPUP_VERIFY_GAP)
    }

    fn with_delays(
        gpu: &Gpu,
        width: u32,
        height: u32,
        fp16: bool,
        require_opaque: bool,
        head_start: Duration,
        verify_gap: Duration,
    ) -> Result<Self> {
        let (snapshot, format) = if fp16 {
            (crate::capture::fp16_texture(gpu, width, height, 0)?, DXGI_FORMAT_R16G16B16A16_FLOAT)
        } else {
            (crate::capture::bgra_texture(gpu, width, height, 0)?, DXGI_FORMAT_B8G8R8A8_UNORM)
        };
        let mut snapshot_srv = None;
        unsafe { gpu.device.CreateShaderResourceView(&snapshot, None, Some(&mut snapshot_srv))? };
        let snapshot_srv = snapshot_srv.context("WGC stabilizer snapshot SRV")?;

        let entry = if require_opaque { s!("main_opaque") } else { s!("main_diff") };
        let bytes = crate::gpu::compile_hlsl(STABILIZE_HLSL, entry, s!("cs_5_0"))?;
        let mut shader = None;
        unsafe { gpu.device.CreateComputeShader(&bytes, None, Some(&mut shader))? };
        let shader = shader.context("WGC stabilizer compute shader")?;

        let desc = D3D11_TEXTURE2D_DESC {
            Width: 1,
            Height: 1,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R32_UINT,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BindFlags: D3D11_BIND_UNORDERED_ACCESS.0 as u32,
            ..Default::default()
        };
        let mut flag = None;
        let mut flag_uav = None;
        let mut readback = None;
        unsafe {
            gpu.device.CreateTexture2D(&desc, None, Some(&mut flag))?;
            let flag = flag.context("WGC stabilizer flag texture")?;
            gpu.device.CreateUnorderedAccessView(&flag, None, Some(&mut flag_uav))?;
            let staging = D3D11_TEXTURE2D_DESC {
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                ..desc
            };
            gpu.device.CreateTexture2D(&staging, None, Some(&mut readback))?;
            Ok(Self {
                snapshot,
                snapshot_srv,
                shader,
                flag,
                flag_uav: flag_uav.context("WGC stabilizer flag UAV")?,
                readback: readback.context("WGC stabilizer readback")?,
                width,
                height,
                format,
                head_start,
                verify_gap,
                retried_frames: std::cell::Cell::new(0),
                dropped: std::cell::Cell::new(0),
                consecutive_drops: std::cell::Cell::new(0),
            })
        }
    }

    fn matches(&self, gpu: &Gpu, live_srv: &ID3D11ShaderResourceView) -> Result<bool> {
        let c = &gpu.ctx;
        unsafe {
            c.ClearUnorderedAccessViewUint(&self.flag_uav, &[0; 4]);
            c.CSSetShader(&self.shader, None);
            c.CSSetShaderResources(0, Some(&[Some(self.snapshot_srv.clone()), Some(live_srv.clone())]));
            c.CSSetUnorderedAccessViews(0, 1, Some(&Some(self.flag_uav.clone())), None);
            c.Dispatch(self.width.div_ceil(16), self.height.div_ceil(16), 1);
            // Always unbind the live WGC surface view before returning so `frame.Close()`
            // never races with a lingering SRV binding.
            c.CSSetShaderResources(0, Some(&[None, None]));
            c.CSSetUnorderedAccessViews(0, 1, Some(&None), None);
            c.CSSetShader(None, None);
            c.CopyResource(&self.readback, &self.flag);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            c.Map(&self.readback, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            let bad = *map.pData.cast::<u32>();
            c.Unmap(&self.readback, 0);
            Ok(bad == 0)
        }
    }

    fn stabilize(&self, gpu: &Gpu, src: &ID3D11Texture2D, received: Instant) -> Result<StabilizeOutcome<'_>> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { src.GetDesc(&mut desc) };
        if desc.Format != self.format
            || desc.Width != self.width
            || desc.Height != self.height
            || desc.ArraySize != 1
            || desc.MipLevels != 1
            || desc.SampleDesc.Count != 1
        {
            return Ok(StabilizeOutcome::Mismatch);
        }
        let mut live_srv = None;
        unsafe { gpu.device.CreateShaderResourceView(src, None, Some(&mut live_srv))? };
        let live_srv = live_srv.context("WGC live surface SRV")?;

        if let Some(wait) = self.head_start.checked_sub(received.elapsed()) {
            std::thread::sleep(wait);
        }
        for attempt in 0..GPUP_MAX_ATTEMPTS {
            unsafe {
                gpu.ctx.CopyResource(&self.snapshot, src);
                gpu.ctx.Flush();
            }
            if !self.verify_gap.is_zero() {
                std::thread::sleep(self.verify_gap);
            }
            if self.matches(gpu, &live_srv)? {
                self.consecutive_drops.set(0);
                if attempt > 0 {
                    let n = self.retried_frames.get() + 1;
                    self.retried_frames.set(n);
                    if should_log_count(n) {
                        log!("wgc: paravirtualized frame stabilized after {attempt} retry(s) (retried_frames={n})");
                    }
                }
                return Ok(StabilizeOutcome::Stable(&self.snapshot));
            }
        }
        let n = self.dropped.get() + 1;
        self.dropped.set(n);
        let consec = self.consecutive_drops.get() + 1;
        self.consecutive_drops.set(consec);
        if should_log_count(n) {
            log!("wgc: dropped unstable paravirtualized frame after {GPUP_MAX_ATTEMPTS} attempts (total dropped={n}, consecutive={consec})");
        }
        if consec >= GPUP_MAX_CONSECUTIVE_DROPS {
            self.consecutive_drops.set(0);
            return Ok(StabilizeOutcome::Mismatch);
        }
        Ok(StabilizeOutcome::Unstable)
    }
}

pub struct Wgc {
    item: GraphicsCaptureItem,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    /// Set by WGC when a frame arrives or the captured item closes.
    arrived: Arc<Event>,
    closed: Arc<AtomicBool>,
    closed_token: i64,
    stabilizer: Option<FrameStabilizer>,
    pub width: u32,
    pub height: u32,
    pub fp16: bool,
}

/// `MinUpdateInterval` in 100 ns ticks for WGC. At or above the display's
/// native refresh rate, leave throttling off (`0`) so DWM VSync jitter never
/// halves the frame rate; when down-sampling or throttling below refresh,
/// use 85% of the frame interval to match `pipeline_core::frame_min_gap`.
fn wgc_min_update_interval_ticks(fps: u32, refresh_hz: u32) -> i64 {
    let fps = fps.max(1);
    if refresh_hz > 0 && fps >= refresh_hz {
        0
    } else {
        (8_500_000u64 / u64::from(fps)) as i64
    }
}

impl Wgc {
    pub(crate) fn set_target_fps(&self, fps: u32, refresh_hz: u32) {
        use windows::Win32::Foundation::{E_NOINTERFACE, E_NOTIMPL};
        let duration = wgc_min_update_interval_ticks(fps, refresh_hz);
        if let Err(e) = self.session.SetMinUpdateInterval(TimeSpan { Duration: duration })
            && !matches!(e.code(), E_NOINTERFACE | E_NOTIMPL)
        {
            // Optional capture-side hint; software Pace still enforces target fps.
            log!("wgc: SetMinUpdateInterval({fps} fps, {refresh_hz} Hz) ignored: {e}");
        }
    }
    /// Captures `monitor` onto `gpu`'s device. Fails where WGC cannot leave
    /// the pointer out or capture without its yellow border (Windows 10):
    /// DXGI then. When `want_fp16` is true (HDR display), creates an FP16 scRGB
    /// frame pool with seamless fallback to BGRA8 if unsupported.
    pub fn start(gpu: &Gpu, monitor: HMONITOR, want_fp16: bool) -> Result<Wgc> {
        let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().context("WGC")?;
        let item: GraphicsCaptureItem = unsafe { interop.CreateForMonitor(monitor) }.context("CreateForMonitor")?;
        Self::start_item(gpu, item, want_fp16, false)
    }

    /// Captures a single top-level window `hwnd` onto `gpu`'s device via WGC
    /// (`CreateForWindow`), leaving the cursor and yellow border out.
    pub fn start_window(gpu: &Gpu, hwnd: HWND) -> Result<Wgc> {
        let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().context("WGC")?;
        let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(hwnd) }.context("CreateForWindow")?;
        Self::start_item(gpu, item, false, true)
    }

    fn start_item(gpu: &Gpu, item: GraphicsCaptureItem, want_fp16: bool, is_window: bool) -> Result<Wgc> {
        let size = item.Size().context("item-size")?;
        if size.Width <= 0 || size.Height <= 0 {
            return Err(empty_item());
        }
        let dxgi: IDXGIDevice = gpu.device.cast().context("DXGI-device")?;
        let d3d: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }
            .context("D3D-device")?.cast().context("D3D-device")?;
        let pool_buffers = if gpu.is_paravirtualized { 3 } else { 2 };
        let (pool, fp16) = if want_fp16 {
            match Direct3D11CaptureFramePool::CreateFreeThreaded(
                &d3d,
                DirectXPixelFormat::R16G16B16A16Float,
                pool_buffers,
                size,
            ) {
                Ok(p) => (p, true),
                Err(e) if crate::capture::needs_recheck(e.code()) => return Err(e).context("frame-pool-fp16"),
                Err(_) => (
                    Direct3D11CaptureFramePool::CreateFreeThreaded(
                        &d3d,
                        DirectXPixelFormat::B8G8R8A8UIntNormalized,
                        pool_buffers,
                        size,
                    ).context("frame-pool-bgra")?,
                    false,
                ),
            }
        } else {
            (
                Direct3D11CaptureFramePool::CreateFreeThreaded(
                    &d3d,
                    DirectXPixelFormat::B8G8R8A8UIntNormalized,
                    pool_buffers,
                    size,
                ).context("frame-pool-bgra")?,
                false,
            )
        };
        let session = pool.CreateCaptureSession(&item).context("CreateCaptureSession")?;
        let _ = session.SetIsCursorCaptureEnabled(false);
        let _ = session.SetIsBorderRequired(false);
        let _ = session.SetIncludeSecondaryWindows(true);

        let ev = unsafe { CreateEventW(None, false, false, PCWSTR::null()) }.context("CreateEventW")?;
        let arrived = Arc::new(Event(ev));
        let a = arrived.clone();
        pool.FrameArrived(&TypedEventHandler::new(move |_, _| {
            unsafe {
                let _ = SetEvent(a.0);
            }
            Ok(())
        })).context("FrameArrived")?;
        let closed = Arc::new(AtomicBool::new(false));
        let c = closed.clone();
        let a_closed = arrived.clone();
        let closed_token = item.Closed(&TypedEventHandler::new(move |_, _| {
            c.store(true, Ordering::SeqCst);
            unsafe {
                let _ = SetEvent(a_closed.0);
            }
            Ok(())
        })).context("Closed")?;
        let width = size.Width as u32;
        let height = size.Height as u32;
        let stabilizer = if gpu.is_paravirtualized {
            let require_opaque = !fp16 && !is_window;
            match FrameStabilizer::new(gpu, width, height, fp16, require_opaque) {
                Ok(s) => {
                    log!(
                        "wgc: paravirtualized GPU ({}) detected; enabling same-frame stability check ({width}x{height}, {}, opaque={require_opaque})",
                        gpu.name,
                        if fp16 { "FP16" } else { "BGRA8" },
                    );
                    Some(s)
                }
                Err(e) => {
                    log!("wgc: paravirtualized stability check unavailable ({e:#}); continuing without it");
                    None
                }
            }
        } else {
            None
        };
        if let Err(e) = session.StartCapture() {
            let _ = item.RemoveClosed(closed_token);
            return Err(e).context("StartCapture");
        }
        Ok(Wgc {
            item,
            pool,
            session,
            arrived,
            closed,
            closed_token,
            stabilizer,
            width,
            height,
            fp16,
        })
    }

    /// The newest waiting frame; older ones go back.
    fn newest(&self) -> Result<Option<Direct3D11CaptureFrame>> {
        let mut last: Option<Direct3D11CaptureFrame> = None;
        loop {
            match self.pool.TryGetNextFrame() {
                Ok(f) => if let Some(old) = last.replace(f) { let _ = old.Close(); },
                // windows-rs represents a successful null frame as Error::empty().
                Err(e) if e.code() == S_OK => return Ok(last),
                Err(e) => return Err(e.into()),
            }
        }
    }

    /// Waits up to `timeout_ms` for a new frame and passes its texture to `on_frame`.
    fn grab_with(&self, gpu: &Gpu, timeout_ms: u32, on_frame: impl FnOnce(&ID3D11Texture2D) -> Result<()>) -> Result<Grab> {
        if self.closed.load(Ordering::SeqCst) {
            return Ok(Grab::Lost);
        }
        let mut f = self.newest()?;
        if f.is_none() {
            if unsafe { WaitForSingleObject(self.arrived.0, timeout_ms) } != WAIT_OBJECT_0 {
                return Ok(if self.closed.load(Ordering::SeqCst) { Grab::Lost } else { Grab::Timeout });
            }
            if self.closed.load(Ordering::SeqCst) {
                return Ok(Grab::Lost);
            }
            f = self.newest()?;
        }
        let Some(frame) = f else { return Ok(Grab::Timeout) };
        let received = Instant::now();
        let at = qpc();
        let s = frame.ContentSize()?;
        if (s.Width as u32, s.Height as u32) != (self.width, self.height) {
            let _ = frame.Close();
            return Ok(Grab::Lost);
        }
        if let Some(stab) = &self.stabilizer {
            let stabilized = (|| -> Result<StabilizeOutcome<'_>> {
                let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
                let tex: ID3D11Texture2D = unsafe { access.GetInterface()? };
                stab.stabilize(gpu, &tex, received)
            })();
            // Release the WGC pool buffer before downstream copy/ring work since
            // `on_frame` consumes our private `snapshot` texture.
            let _ = frame.Close();
            return match stabilized? {
                StabilizeOutcome::Stable(snapshot) => {
                    on_frame(snapshot)?;
                    Ok(Grab::New { present_qpc: at })
                }
                StabilizeOutcome::Unstable => Ok(Grab::Timeout),
                StabilizeOutcome::Mismatch => Ok(Grab::Lost),
            };
        }
        let r = (|| {
            let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
            let tex: ID3D11Texture2D = unsafe { access.GetInterface()? };
            on_frame(&tex)?;
            Ok(Grab::New { present_qpc: at })
        })();
        let _ = frame.Close();
        r
    }

    /// Waits up to `timeout_ms` for a new frame and copies it into `image`.
    pub fn grab(&self, gpu: &Gpu, image: &ID3D11Texture2D, timeout_ms: u32) -> Result<Grab> {
        self.grab_with(gpu, timeout_ms, |tex| {
            unsafe { gpu.ctx.CopyResource(image, tex); gpu.ctx.Flush() };
            Ok(())
        })
    }
}

impl Drop for Wgc {
    fn drop(&mut self) {
        let _ = self.item.RemoveClosed(self.closed_token);
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

// ---- the agent: the console user's process, for the service's helper ----

/// Shared textures in the ring: one being filled, one being read, one spare.
const RING: usize = 3;
/// How long the helper waits for the agent's textures.
const START_WAIT: Duration = Duration::from_secs(2);

/// A restricted capture cannot fall back to DXGI. Let it use the remaining
/// access budget, never a fresh wait for each retarget or process restart.
pub(crate) fn start_deadline(now: Instant, deadline: Instant, restricted: bool) -> Instant {
    let wait = if restricted { Duration::from_secs(5) } else { START_WAIT };
    deadline.min(now + wait)
}

/// Agent -> helper, 24 bytes each: kind, slot, two values.
const TEXTURE: u32 = 1; // a: the shared handle in the agent, b: width | height << 32
const FRAME: u32 = 2; // a: when it was captured (QPC)
const RESIZED: u32 = 3; // the display changed size; the agent ends
const FAILED: u32 = 4; // a: HRESULT bits or zero; b: 1 for an empty WGC item
const FENCES: u32 = 5; // a: producer fence handle, b: consumer fence handle

/// How long the agent waits for a frame before looking for a new target.
const COMMAND_POLL_MS: u32 = 30;

#[derive(Clone, Copy)]
struct Msg {
    kind: u32,
    slot: u32,
    a: u64,
    b: u64,
}

fn agent_failure(e: &anyhow::Error, start: Instant) -> Msg {
    let msg = Msg::failed(e);
    // Only our static stage, not a device name, HWND, command or error text.
    let stage = e.downcast_ref::<&'static str>().copied().unwrap_or("capture");
    eprintln!("stage={stage} HRESULT=0x{:08X} elapsed={}ms", msg.a, start.elapsed().as_millis());
    msg
}

impl Msg {
    fn failed(e: &anyhow::Error) -> Self {
        let a = e.downcast_ref::<windows::core::Error>().map_or(0, |e| e.code().0 as u32 as u64);
        Self { kind: FAILED, slot: 0, a, b: e.is::<Unavailable>() as u64 }
    }

    fn failure(self) -> anyhow::Error {
        if self.a == 0 {
            return if self.b == 1 { empty_item() } else { anyhow!("the capture agent could not capture the target") };
        }
        windows::core::Error::from_hresult(windows::core::HRESULT(self.a as i32)).into()
    }

    fn write(&self, out: &mut impl Write) -> std::io::Result<()> {
        let mut v = [0u8; 24];
        v[0..4].copy_from_slice(&self.kind.to_le_bytes());
        v[4..8].copy_from_slice(&self.slot.to_le_bytes());
        v[8..16].copy_from_slice(&self.a.to_le_bytes());
        v[16..24].copy_from_slice(&self.b.to_le_bytes());
        out.write_all(&v)?;
        out.flush()
    }

    fn read(r: &mut impl Read) -> Option<Msg> {
        let mut v = [0u8; 24];
        r.read_exact(&mut v).ok()?;
        Some(Msg {
            kind: u32::from_le_bytes(v[0..4].try_into().unwrap()),
            slot: u32::from_le_bytes(v[4..8].try_into().unwrap()),
            a: u64::from_le_bytes(v[8..16].try_into().unwrap()),
            b: u64::from_le_bytes(v[16..24].try_into().unwrap()),
        })
    }
}

fn release(km: &IDXGIKeyedMutex, key: u64) {
    let hr = unsafe { (Interface::vtable(km).ReleaseSync)(Interface::as_raw(km), key) };
    if hr != S_OK {
        log!("wgc: keyed-mutex ReleaseSync({key}) failed HRESULT=0x{:08X}", hr.0 as u32);
    }
}

/// Takes the keyed mutex at `key`. Its WAIT_TIMEOUT is a success code: only
/// S_OK means it is ours.
fn acquire(km: &IDXGIKeyedMutex, key: u64, ms: u32) -> windows::core::HRESULT {
    let hr = unsafe { (Interface::vtable(km).AcquireSync)(Interface::as_raw(km), key, ms) };
    if hr != S_OK && hr.0 as u32 != WAIT_TIMEOUT.0 {
        log!("wgc: keyed-mutex AcquireSync({key}) failed HRESULT=0x{:08X}", hr.0 as u32);
    }
    hr
}

fn signal(ctx: &ID3D11DeviceContext4, fence: &ID3D11Fence, value: u64, side: &str) -> Result<()> {
    let result = unsafe { ctx.Signal(fence, value) };
    if let Err(e) = &result {
        log!("wgc: {side} fence Signal({value}) failed: {e}");
    }
    result.with_context(|| format!("WGC {side} fence Signal({value})"))
}

fn wait(ctx: &ID3D11DeviceContext4, fence: &ID3D11Fence, value: u64, side: &str) -> Result<()> {
    let result = unsafe { ctx.Wait(fence, value) };
    if let Err(e) = &result {
        log!("wgc: {side} fence Wait({value}) failed: {e}");
    }
    result.with_context(|| format!("WGC {side} fence Wait({value})"))
}

fn attached_monitor(output: &IDXGIOutput1, expected: &str) -> Result<HMONITOR> {
    let desc = unsafe { output.GetDesc() }.context("output-desc")?;
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if !desc.AttachedToDesktop.as_bool() || desc.Monitor.is_invalid()
        || !unsafe { GetMonitorInfoW(desc.Monitor, &mut info.monitorInfo) }.as_bool()
        || !expected.encode_utf16().eq(info.szDevice.iter().copied().take_while(|&c| c != 0)) {
        return Err(windows::core::Error::from_hresult(DXGI_ERROR_NOT_FOUND)).context("output-detached");
    }
    Ok(desc.Monitor)
}

/// The display named `device` (`\\.\DISPLAY1`). `gpu` is kept when it is
/// already on that display's adapter, else replaced by a device on it.
fn find_output(device: &str, gpu: &mut Option<Gpu>) -> Result<IDXGIOutput1> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        let mut i = 0;
        loop {
            let adapter = factory.EnumAdapters1(i).context("find-output")?;
            i += 1;
            let mut j = 0;
            loop {
                let output = match adapter.EnumOutputs(j) {
                    Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                    output => output?,
                };
                j += 1;
                let output: IDXGIOutput1 = output.cast()?;
                let desc = output.GetDesc().context("output-desc")?;
                if desc.AttachedToDesktop.as_bool() && !desc.Monitor.is_invalid()
                    && device.encode_utf16().eq(desc.DeviceName.iter().copied().take_while(|&c| c != 0)) {
                    let luid = adapter.GetDesc1()?.AdapterLuid;
                    let same = gpu.as_ref().is_some_and(|g| {
                        g.luid.LowPart == luid.LowPart
                            && g.luid.HighPart == luid.HighPart
                            && g.device.GetDeviceRemovedReason().is_ok()
                    });
                    if !same {
                        *gpu = Some(Gpu::new(adapter).context("create-gpu")?);
                    }
                    return Ok(output);
                }
            }
        }
    }
}

/// Starts WGC on `target`: a display (`\\.\DISPLAY1`) or `window:<hwnd>|<display>`.
fn open_target(target: &str, gpu: &mut Option<Gpu>) -> Result<Wgc> {
    if let Some(rest) = target.strip_prefix("window:") {
        let (hwnd_str, disp) = rest.split_once('|').context("invalid window target")?;
        let hwnd_raw: u64 = hwnd_str.parse().context("invalid window hwnd")?;
        find_output(disp, gpu)?;
        Wgc::start_window(gpu.as_ref().expect("set by find_output"), HWND(hwnd_raw as usize as *mut _))
    } else {
        let output = find_output(target, gpu)?;
        let hdr_info = crate::hdr::query_display_hdr(target, &output);
        let monitor = attached_monitor(&output, target)?;
        Wgc::start(gpu.as_ref().expect("set by find_output"), monitor, hdr_info.hdr_enabled)
    }
}

#[derive(Debug, PartialEq, Eq)]
enum AgentCmd {
    Open(String),
    Fps(u32, u32),
    Pause,
    Resume,
}

fn parse_agent_cmd(line: &str) -> Option<AgentCmd> {
    let trimmed = line.trim();
    if trimmed == "pause" {
        Some(AgentCmd::Pause)
    } else if trimmed == "resume" {
        Some(AgentCmd::Resume)
    } else {
        if let Some(value) = trimmed.strip_prefix("fps ") {
            let mut parts = value.split_whitespace();
            let fps = parts.next()?.parse::<u32>().ok().filter(|fps| (1..=1000).contains(fps))?;
            let refresh_hz = match parts.next() {
                Some(r) => r.parse::<u32>().ok().filter(|r| *r <= 1000)?,
                None => 0,
            };
            if parts.next().is_some() {
                return None;
            }
            return Some(AgentCmd::Fps(fps, refresh_hz));
        }
        trimmed.strip_prefix("open ").map(|t| AgentCmd::Open(t.trim().to_string()))
    }
}

fn drain_agent_cmds(cmds: impl IntoIterator<Item = AgentCmd>) -> (Option<String>, bool, Option<(u32, u32)>) {
    let mut fps = None;
    let mut open_next: Option<String> = None;
    let mut paused = false;
    for cmd in cmds {
        match cmd {
            AgentCmd::Open(t) => {
                open_next = Some(t);
                paused = false;
            }
            AgentCmd::Fps(f, r) => fps = Some((f, r)),
            AgentCmd::Pause => paused = true,
            AgentCmd::Resume => paused = false,
        }
    }
    (open_next, paused, fps)
}

/// `remote-control capture-agent <target>`, started by the helper as the
/// console user: captures the target into the shared ring and tells the
/// helper about each frame on stdout. A line `open <target>` on stdin moves
/// it to another display or window (new ring textures follow), so switching
/// displays skips starting a process and a graphics device. `pause` / `resume`
/// stop and restart WGC capture while keeping the process, device and ring
/// textures alive. Ends when the helper closes stdin.
pub fn serve(first: &str) -> Result<()> {
    // stdout carries the frames.
    crate::stats::QUIET.store(true, std::sync::atomic::Ordering::Relaxed);
    let _boost = crate::pipeline::StreamingBoost::enter();
    let start = Instant::now();
    if let Err(e) = unsafe { RoInitialize(RO_INIT_MULTITHREADED) } {
        let e = anyhow::Error::new(e).context("RoInitialize");
        let _ = agent_failure(&e, start).write(&mut std::io::stdout().lock());
        return Err(e);
    }
    let (cmd_tx, cmd_rx) = mpsc::channel::<AgentCmd>();
    std::thread::spawn(move || {
        for line in BufReader::new(std::io::stdin()).lines().map_while(Result::ok) {
            if let Some(cmd) = parse_agent_cmd(&line)
                && cmd_tx.send(cmd).is_err()
            {
                break;
            }
        }
        std::process::exit(0);
    });
    let mut out = std::io::stdout().lock();
    let mut gpu: Option<Gpu> = None;
    let mut target = first.to_string();
    loop {
        let start = Instant::now();
        match open_target(&target, &mut gpu)
            .and_then(|w| serve_target(&target, &mut gpu, w, &mut out, &cmd_rx))
        {
            Ok(Some(next)) => target = next,
            Ok(None) => return Ok(()),
            Err(e) => {
                let _ = agent_failure(&e, start).write(&mut out);
                return Err(e);
            }
        }
    }
}

/// Owns a DXGI shared NT handle in the capture-agent process so switching
/// targets (`retarget`) or exiting closes the handle instead of leaking VRAM.
struct SharedHandle(HANDLE);

impl Drop for SharedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

struct ProducerFences {
    prod: ID3D11Fence,
    cons: ID3D11Fence,
    prod_handle: SharedHandle,
    cons_handle: SharedHandle,
    ctx4: ID3D11DeviceContext4,
    slot_seq: [u64; RING],
    next_seq: u64,
}

impl ProducerFences {
    fn new(gpu: &Gpu) -> Result<Option<Self>> {
        let Ok(dev5) = gpu.device.cast::<ID3D11Device5>() else { return Ok(None) };
        let Ok(ctx4) = gpu.ctx.cast::<ID3D11DeviceContext4>() else { return Ok(None) };
        let mut prod: Option<ID3D11Fence> = None;
        let mut cons: Option<ID3D11Fence> = None;
        unsafe {
            dev5.CreateFence(0, D3D11_FENCE_FLAG_SHARED, &mut prod)?;
            dev5.CreateFence(0, D3D11_FENCE_FLAG_SHARED, &mut cons)?;
        }
        let Some(prod) = prod else { return Ok(None) };
        let Some(cons) = cons else { return Ok(None) };
        let prod_handle = SharedHandle(unsafe { prod.CreateSharedHandle(None, GENERIC_ALL.0, PCWSTR::null())? });
        let cons_handle = SharedHandle(unsafe { cons.CreateSharedHandle(None, GENERIC_ALL.0, PCWSTR::null())? });
        Ok(Some(Self {
            prod,
            cons,
            prod_handle,
            cons_handle,
            ctx4,
            slot_seq: [0; RING],
            next_seq: 1,
        }))
    }
}

fn ring_texture_flags(fenced: bool) -> u32 {
    let sharing = if fenced { D3D11_RESOURCE_MISC_SHARED } else { D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX };
    (D3D11_RESOURCE_MISC_SHARED_NTHANDLE | sharing).0 as u32
}

/// Streams one target until the helper names another (returned) or the
/// capture or the helper is gone (`None`).
fn serve_target(
    target: &str,
    gpu: &mut Option<Gpu>,
    wgc: Wgc,
    out: &mut impl Write,
    cmds: &mpsc::Receiver<AgentCmd>,
) -> Result<Option<String>> {
    let (w, h, fp16) = (wgc.width, wgc.height, wgc.fp16);
    let orig_luid = gpu.as_ref().expect("set by open_target").luid;
    let mut ring = Vec::with_capacity(RING);
    let mut fences = {
        let g = gpu.as_ref().expect("set by open_target");
        match ProducerFences::new(g) {
            Ok(f) => f,
            Err(e) => {
                log!("wgc: shared fence setup unavailable; using keyed mutex ring: {e:#}");
                None
            }
        }
    };
    if let Some(f) = &fences {
        Msg { kind: FENCES, slot: 0, a: f.prod_handle.0.0 as u64, b: f.cons_handle.0.0 as u64 }.write(out)?;
    }
    {
        let g = gpu.as_ref().expect("set by open_target");
        let misc = ring_texture_flags(fences.is_some());
        for slot in 0..RING {
            let t = if fp16 {
                crate::capture::fp16_texture(g, w, h, misc).context("shared-texture-fp16")?
            } else {
                crate::capture::bgra_texture(g, w, h, misc).context("shared-texture-bgra")?
            };
            let access = DXGI_SHARED_RESOURCE_READ.0 | DXGI_SHARED_RESOURCE_WRITE.0;
            let shared_h = unsafe { t.cast::<IDXGIResource1>().context("shared-resource")?
                .CreateSharedHandle(None, access, PCWSTR::null()).context("CreateSharedHandle")? };
            let shared = SharedHandle(shared_h);
            let size = w as u64 | (h as u64) << 32;
            Msg { kind: TEXTURE, slot: slot as u32, a: shared.0.0 as u64, b: size }.write(out)?;
            let km = if fences.is_none() { Some(t.cast::<IDXGIKeyedMutex>().context("shared-mutex")?) } else { None };
            ring.push((t, km, shared));
        }
    }
    let mut wgc = Some(wgc);
    let mut fps = None;
    let mut next = 0;
    loop {
        let (open_next, paused, update) = drain_agent_cmds(cmds.try_iter());
        if let Some((f, r)) = update {
            fps = Some((f, r));
            if !paused && let Some(wgc) = &wgc { wgc.set_target_fps(f, r); }
        }
        if let Some(t) = open_next {
            return Ok(Some(t));
        }
        if paused {
            // Drop the WGC session and 2-slot frame pool so DWM capture stops
            // completely and resuming onto a static desktop gets a fresh live
            // frame instead of stale frames left in the pool.
            drop(wgc.take());
            loop {
                match cmds.recv() {
                    Ok(AgentCmd::Pause) => {}
                    Ok(AgentCmd::Fps(f, r)) => fps = Some((f, r)),
                    Ok(AgentCmd::Open(next)) => return Ok(Some(next)),
                    Ok(AgentCmd::Resume) => {
                        let new_wgc = open_target(target, gpu)?;
                        let cur_luid = gpu.as_ref().expect("set by open_target").luid;
                        let same_adapter =
                            cur_luid.LowPart == orig_luid.LowPart && cur_luid.HighPart == orig_luid.HighPart;
                        if !same_adapter || (new_wgc.width, new_wgc.height, new_wgc.fp16) != (w, h, fp16) {
                            let _ = Msg { kind: RESIZED, slot: 0, a: 0, b: 0 }.write(out);
                            return Ok(None);
                        }
                        if let Some((f, r)) = fps { new_wgc.set_target_fps(f, r); }
                        wgc = Some(new_wgc);
                        break;
                    }
                    Err(_) => return Ok(None),
                }
            }
            continue;
        }
        let g = gpu.as_ref().expect("set by open_target");
        let active = wgc.as_ref().expect("active while unpaused");
        let mut sent_slot = None;
        let mut fence_error = None;
        let at = match active.grab_with(g, COMMAND_POLL_MS, |tex| {
            if let Some(f) = fences.as_mut() {
                let completed = unsafe { f.cons.GetCompletedValue() };
                if let Some(slot) = (0..RING).map(|k| (next + k) % RING)
                    .find(|&s| f.slot_seq[s] == 0 || completed >= f.slot_seq[s])
                {
                    let seq = f.next_seq;
                    f.next_seq = f.next_seq.wrapping_add(1).max(1);
                    unsafe { g.ctx.CopyResource(&ring[slot].0, tex) };
                    if let Err(e) = signal(&f.ctx4, &f.prod, seq, "producer") {
                        fence_error = Some(e);
                    } else {
                        unsafe { g.ctx.Flush() };
                        f.slot_seq[slot] = seq;
                        sent_slot = Some((slot, seq));
                    }
                }
            } else if let Some((slot, km)) = (0..RING).map(|k| (next + k) % RING).find_map(|s| {
                let km = ring[s].1.as_ref()?;
                (acquire(km, 0, 0) == S_OK).then_some((s, km))
            })
            {
                unsafe { g.ctx.CopyResource(&ring[slot].0, tex) };
                release(km, 1);
                sent_slot = Some((slot, 0));
            }
            Ok(())
        })? {
            Grab::New { present_qpc } => present_qpc,
            Grab::Timeout => continue,
            Grab::Lost | Grab::FormatMismatch { .. } => {
                let _ = Msg { kind: RESIZED, slot: 0, a: 0, b: 0 }.write(out);
                return Ok(None);
            }
        };
        if let Some(e) = fence_error { return Err(e) }
        let Some((slot, seq)) = sent_slot else { continue };
        next = (slot + 1) % RING;
        if (Msg { kind: FRAME, slot: slot as u32, a: at as u64, b: seq }).write(out).is_err() {
            return Ok(None);
        }
    }
}

/// The helper's end: the agent process and the textures it fills.
pub struct Agent {
    /// Declared before `exec` so shared textures/KeyedMutex and fences drop before terminating the agent.
    ring: Vec<(ID3D11Texture2D, Option<IDXGIKeyedMutex>)>,
    fences: Option<FenceRing>,
    /// Its job is killed when dropped; closing its stdin ends it too.
    exec: term_proc::Exec,
    rx: mpsc::Receiver<Msg>,
    drain_ctx: windows::Win32::Graphics::Direct3D11::ID3D11DeviceContext,
    /// The slot consumed last (see `again_with`).
    last: std::cell::Cell<Option<usize>>,
    /// Reusable scratch buffer for draining `self.rx` without per-frame allocations.
    msg_buf: std::cell::RefCell<Vec<Msg>>,
    pending: std::cell::RefCell<Vec<Msg>>,
    paused: bool,
    pub width: u32,
    pub height: u32,
    pub fp16: bool,
}

struct FenceRing {
    prod: ID3D11Fence,
    cons: ID3D11Fence,
    ctx4: ID3D11DeviceContext4,
    pinned: std::cell::Cell<Option<u64>>,
}

impl FenceRing {
    fn open(gpu: &Gpu, prod: HANDLE, cons: HANDLE) -> Result<Self> {
        let dev5: ID3D11Device5 = gpu.device.cast().context("shared fence device")?;
        let open = |handle| -> Result<ID3D11Fence> {
            let mut fence = None;
            unsafe { dev5.OpenSharedFence(handle, &mut fence) }.context("OpenSharedFence")?;
            fence.context("OpenSharedFence returned no fence")
        };
        Ok(Self {
            prod: open(prod)?, cons: open(cons)?,
            ctx4: gpu.ctx.cast().context("shared fence context")?, pinned: Default::default(),
        })
    }

    fn pin(&self, seq: u64) -> Result<()> {
        wait(&self.ctx4, &self.prod, seq, "consumer")?;
        // Both timelines are ordered: release the old pin and all skipped frames, never this slot.
        if seq > 1 { signal(&self.ctx4, &self.cons, seq - 1, "consumer")?; }
        self.pinned.set(Some(seq));
        Ok(())
    }

    fn release_pin(&self) -> Result<()> {
        if let Some(seq) = self.pinned.take() { signal(&self.ctx4, &self.cons, seq, "consumer")?; }
        Ok(())
    }
}

fn recv_ring_msg(rx: &mpsc::Receiver<Msg>, deadline: Instant, stop: &AtomicBool) -> Result<Msg> {
    use std::io::{Error, ErrorKind};
    while !stop.load(Ordering::Relaxed) {
        let Some(wait) = deadline.checked_duration_since(Instant::now()) else {
            return Err(Error::from(ErrorKind::TimedOut)).context("WGC agent startup");
        };
        match rx.recv_timeout(wait.min(Duration::from_millis(100))) {
            Ok(m) => return Ok(m),
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return Err(Error::from(ErrorKind::BrokenPipe)).context("WGC agent ended"),
        }
    }
    Err(Error::from(ErrorKind::Interrupted)).context("WGC agent startup stopped")
}

fn launch_failure(e: anyhow::Error) -> anyhow::Error {
    use windows::Win32::Foundation::{ERROR_BAD_EXE_FORMAT, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
    let unavailable = e.downcast_ref::<windows::core::Error>().is_some_and(|e| {
        [ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_BAD_EXE_FORMAT].iter().any(|code| e.code() == code.to_hresult())
    }) || e.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound);
    if unavailable { e.context(Unavailable) } else { e }
}

// Each session owns a capture thread. Export the successful child-process start
// measurement without threading host/session state through the capture backend.
thread_local! {
    static START_COST: std::cell::Cell<Option<(Duration, Duration)>> = const { std::cell::Cell::new(None) };
}
pub(crate) fn take_start_cost() -> Option<(Duration, Duration)> { START_COST.take() }

impl Agent {
    pub(crate) fn set_target_fps(&mut self, fps: u32, refresh_hz: u32) -> Result<()> {
        writeln!(&self.exec.stdin, "fps {fps} {refresh_hz}")?;
        (&self.exec.stdin).flush().context("capture agent FPS update")
    }
    /// The agent on `target` (see `serve`): `prev` moved there when given and
    /// still running, else a new one. Both share the caller's start_deadline.
    pub fn open(gpu: &Gpu, target: &str, prev: Option<Agent>, deadline: Instant, stop: &AtomicBool) -> Result<Agent> {
        if let Some(p) = prev {
            match p.retarget(gpu, target, deadline, stop) {
                Err(e) if e.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == std::io::ErrorKind::BrokenPipe) =>
                    log!("capture agent: {e:#}; starting a new one"),
                result => return result,
            }
        }
        Self::start(gpu, target, deadline, stop)
    }

    /// Pauses or resumes WGC capture in the agent process while keeping the
    /// agent process, graphics device, and shared ring textures alive.
    pub fn set_paused(&mut self, paused: bool) {
        if self.paused == paused {
            return;
        }
        let cmd: &[u8] = if paused { b"pause\n" } else { b"resume\n" };
        let _ = (&self.exec.stdin).write_all(cmd).and_then(|()| (&self.exec.stdin).flush());
        self.paused = paused;
    }

    /// Moves the running agent to `target`: no new process, and its graphics
    /// device stays when the display is on the same adapter.
    fn retarget(mut self, gpu: &Gpu, target: &str, deadline: Instant, stop: &AtomicBool) -> Result<Agent> {
        let t0 = Instant::now();
        (&self.exec.stdin)
            .write_all(format!("open {target}\n").as_bytes())
            .and_then(|()| (&self.exec.stdin).flush())
            .context("the capture agent is gone")?;
        self.drain_ring()?;
        self.ring.clear();
        self.fences = None;
        self.last.set(None);
        self.pending.get_mut().clear();
        self.paused = false;
        self.receive_ring(gpu, true, deadline, stop)?;
        self.drain_ctx = gpu.ctx.clone();
        log!(
            "capture agent moved to {target} in {} ms{}",
            t0.elapsed().as_millis(),
            if self.fp16 { " (HDR FP16)" } else { "" }
        );
        Ok(self)
    }

    /// Starts the agent as the console user on `target` and opens its
    /// textures on `gpu` (the adapter that drives that display).
    fn start(gpu: &Gpu, target: &str, deadline: Instant, stop: &AtomicBool) -> Result<Agent> {
        let t0 = Instant::now();
        let exec = term_proc::self_piped(&format!("capture-agent \"{target}\"")).map_err(launch_failure)?;
        let spawned = Instant::now();
        let err = exec.stderr.try_clone()?;
        std::thread::Builder::new().name("capture-agent-err".into()).spawn(move || {
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                log!("capture agent: {line}");
            }
        })?;
        let (tx, rx) = mpsc::channel();
        let mut out = exec.stdout.try_clone()?;
        std::thread::Builder::new().name("capture-agent".into()).spawn(move || {
            while let Some(m) = Msg::read(&mut out) {
                if tx.send(m).is_err() {
                    return;
                }
            }
        })?;
        let mut a = Agent {
            exec,
            rx,
            ring: Vec::new(),
            fences: None,
            drain_ctx: gpu.ctx.clone(),
            last: std::cell::Cell::new(None),
            msg_buf: std::cell::RefCell::new(Vec::new()),
            pending: std::cell::RefCell::new(Vec::new()),
            paused: false,
            width: 0,
            height: 0,
            fp16: false,
        };
        a.receive_ring(gpu, false, deadline, stop)?;
        START_COST.set(Some((spawned - t0, spawned.elapsed())));
        log!("capture agent ready in {} ms{}", t0.elapsed().as_millis(), if a.fp16 { " (HDR FP16)" } else { "" });
        Ok(a)
    }

    fn duplicate_shared_handle(&self, raw: u64) -> Result<SharedHandle> {
        unsafe {
            let mut mine = HANDLE::default();
            let theirs = HANDLE(raw as usize as *mut _);
            DuplicateHandle(self.exec.proc.handle(), theirs, GetCurrentProcess(), &mut mine, 0, false, DUPLICATE_SAME_ACCESS)
                .context("DuplicateHandle")?;
            Ok(SharedHandle(mine))
        }
    }

    /// Opens the agent's new ring textures. `skip_old`: frames and the end of
    /// the last target may come first.
    fn receive_ring(&mut self, gpu: &Gpu, skip_old: bool, deadline: Instant, stop: &AtomicBool) -> Result<()> {
        let dev1: ID3D11Device1 = gpu.device.cast()?;
        let mut ring = Vec::new();
        let mut shared_fences = None;
        let (mut width, mut height) = (0, 0);
        while ring.len() < RING {
            let m = recv_ring_msg(&self.rx, deadline, stop)?;
            if m.kind == FAILED { return Err(m.failure()); }
            if m.kind == FENCES {
                shared_fences = Some(FenceRing::open(gpu, self.duplicate_shared_handle(m.a)?.0, self.duplicate_shared_handle(m.b)?.0)?);
                continue;
            }
            if m.kind != TEXTURE {
                if skip_old && ring.is_empty() {
                    continue;
                }
                bail!("the capture agent sent {} before its textures", m.kind);
            }
            if m.slot as usize != ring.len() {
                bail!("the capture agent sent texture {} out of order", m.slot);
            }
            let tex: ID3D11Texture2D = unsafe { dev1.OpenSharedResource1(self.duplicate_shared_handle(m.a)?.0) }
                .context("OpenSharedResource1")?;
            (width, height) = (m.b as u32, (m.b >> 32) as u32);
            let km = if shared_fences.is_none() { Some(tex.cast()?) } else { None };
            ring.push((tex, km));
        }
        let mut fp16 = false;
        if let Some((first_tex, _)) = ring.first() {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            unsafe { first_tex.GetDesc(&mut desc) };
            fp16 = desc.Format == DXGI_FORMAT_R16G16B16A16_FLOAT;
        }
        self.ring = ring;
        self.fences = shared_fences;
        (self.width, self.height, self.fp16) = (width, height, fp16);
        Ok(())
    }

    /// Returns the shared ring textures opened on the helper's D3D11 device so
    /// the pipeline can run shaders directly from them without an extra copy.
    pub fn ring_textures(&self) -> Vec<ID3D11Texture2D> {
        self.ring.iter().map(|(t, _)| t.clone()).collect()
    }

    /// Waits up to `timeout_ms` for frames and invokes `on_slot` with the newest
    /// ring slot. Shared fences use GPU-side waits/signals; old systems retain
    /// the keyed-mutex path. Fails once the agent is gone.
    pub fn grab_with(&self, gpu: &Gpu, timeout_ms: u32, mut on_slot: impl FnMut(usize)) -> Result<Grab> {
        let first = if !self.pending.borrow().is_empty() {
            self.pending.borrow_mut().remove(0)
        } else {
            match self.rx.recv_timeout(Duration::from_millis(timeout_ms as u64)) {
                Ok(m) => m,
                Err(RecvTimeoutError::Timeout) => return Ok(Grab::Timeout),
                Err(RecvTimeoutError::Disconnected) => return Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe)).context("WGC agent ended"),
            }
        };
        let mut msgs = self.msg_buf.borrow_mut();
        msgs.clear();
        msgs.push(first);
        msgs.extend(self.pending.borrow_mut().drain(..));
        msgs.extend(self.rx.try_iter());
        if let Some(m) = msgs.iter().find(|m| m.kind == FAILED) { return Err(m.failure()); }
        if msgs.iter().any(|m| m.kind == RESIZED) {
            return Ok(Grab::Lost);
        }
        let newest = msgs.iter().rposition(|m| m.kind == FRAME);
        let mut got = Grab::Timeout;
        if let Some(f) = &self.fences {
            if let Some(idx) = newest {
                let m = msgs[idx];
                let slot = m.slot as usize;
                if slot < self.ring.len() && m.b != 0 {
                    f.pin(m.b)?;
                    on_slot(slot);
                    self.last.set(Some(slot));
                    got = Grab::New { present_qpc: m.a as i64 };
                }
            }
        } else {
            for (idx, m) in msgs.iter().enumerate().filter(|(_, m)| m.kind == FRAME) {
                let slot = m.slot as usize;
                let Some((_, Some(km))) = self.ring.get(slot) else { continue };
                let hr = acquire(km, 1, 100);
                if hr.0 as u32 == WAIT_TIMEOUT.0 {
                    // The producer cannot reuse this slot until we return key 0.
                    self.pending.borrow_mut().extend_from_slice(&msgs[idx..]);
                    break;
                }
                if hr != S_OK { bail!("WGC consumer AcquireSync: {hr:?}"); }
                if Some(idx) == newest {
                    on_slot(slot);
                    got = Grab::New { present_qpc: m.a as i64 };
                    self.last.set(Some(slot));
                }
                release(km, 0);
            }
        }
        unsafe { gpu.ctx.Flush() };
        Ok(got)
    }

    /// Invokes `on_slot` again with the slot `grab_with` consumed last, if
    /// no newer frame is pending. The fence pin spans every repeat read;
    /// keyed-mutex mode must reacquire the slot each time.
    pub fn again_with(&self, gpu: &Gpu, on_slot: impl FnOnce(usize)) -> bool {
        let Some(slot) = self.last.get() else { return false };
        if self.fences.is_some() {
            let mut pending = self.pending.borrow_mut();
            pending.extend(self.rx.try_iter());
            if pending.iter().any(|m| matches!(m.kind, FRAME | RESIZED | FAILED)) {
                return false;
            }
            on_slot(slot);
            unsafe { gpu.ctx.Flush() };
            return true;
        }
        let Some((_, Some(km))) = self.ring.get(slot) else { return false };
        if acquire(km, 0, 0) != S_OK {
            return false;
        }
        on_slot(slot);
        unsafe { gpu.ctx.Flush() };
        release(km, 0);
        true
    }

    /// Waits up to `timeout_ms` for frames and copies the newest into
    /// `image`. Fails once the agent is gone.
    pub fn grab(&self, gpu: &Gpu, image: &ID3D11Texture2D, timeout_ms: u32) -> Result<Grab> {
        self.grab_with(gpu, timeout_ms, |slot| unsafe {
            gpu.ctx.CopyResource(image, &self.ring[slot].0);
        })
    }

    fn drain_ring(&self) -> Result<()> {
        let release = self.fences.as_ref().map_or(Ok(()), FenceRing::release_pin);
        unsafe { self.drain_ctx.Flush() };
        release
    }
}

impl Drop for Agent {
    fn drop(&mut self) { let _ = self.drain_ring(); }
}

#[cfg(test)]
mod tests {
    use super::{
        AgentCmd, Msg, Unavailable, drain_agent_cmds, empty_item, launch_failure, parse_agent_cmd,
        wgc_min_update_interval_ticks,
    };

    #[test]
    fn issue11_wgc_failure_preserves_hresult() {
        use windows::Win32::{
            Foundation::{E_ACCESSDENIED, E_INVALIDARG, E_OUTOFMEMORY},
            Graphics::Dxgi::DXGI_ERROR_SESSION_DISCONNECTED,
        };
        for code in [E_ACCESSDENIED, DXGI_ERROR_SESSION_DISCONNECTED, E_INVALIDARG, E_OUTOFMEMORY] {
            let mut bytes = Vec::new();
            let e = anyhow::Error::new(windows::core::Error::from_hresult(code)).context("WGC");
            Msg::failed(&e).write(&mut bytes).unwrap();
            let err = Msg::read(&mut bytes.as_slice()).unwrap().failure();
            assert_eq!(err.downcast_ref::<windows::core::Error>().unwrap().code(), code);
        }
    }

    #[test]
    fn issue11_wgc_unavailable_is_not_a_catch_all() {
        use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, E_ACCESSDENIED};
        assert!(Msg::failed(&empty_item()).failure().is::<Unavailable>());
        assert!(!Msg::failed(&anyhow::anyhow!("unknown")).failure().is::<Unavailable>());
        for (hr, expected) in [(ERROR_FILE_NOT_FOUND.to_hresult(), true), (E_ACCESSDENIED, false)] {
            let e = launch_failure(windows::core::Error::from_hresult(hr).into());
            assert_eq!(e.is::<Unavailable>(), expected);
            assert_eq!(e.downcast_ref::<windows::core::Error>().unwrap().code(), hr);
        }
    }

    #[test]
    fn shared_fence_message_roundtrips_both_handles() {
        let msg = Msg { kind: super::FENCES, slot: 0, a: 0x1234, b: 0x5678 };
        let mut bytes = Vec::new();
        msg.write(&mut bytes).unwrap();
        let decoded = Msg::read(&mut bytes.as_slice()).unwrap();
        assert_eq!((decoded.kind, decoded.a, decoded.b), (super::FENCES, msg.a, msg.b));
    }

    #[test]
    fn warp_ring_textures_open_with_the_negotiated_sync() -> anyhow::Result<()> {
        use super::*;
        let producer = Gpu::warp()?;
        let consumer: ID3D11Device1 = Gpu::warp()?.device.cast()?;
        for fenced in [false, true] {
            let tex = crate::capture::bgra_texture(&producer, 16, 16, ring_texture_flags(fenced))?;
            let resource: IDXGIResource1 = tex.cast()?;
            let handle = SharedHandle(unsafe { resource.CreateSharedHandle(
                None, DXGI_SHARED_RESOURCE_READ.0 | DXGI_SHARED_RESOURCE_WRITE.0, PCWSTR::null(),
            )? });
            let peer: ID3D11Texture2D = unsafe { consumer.OpenSharedResource1(handle.0)? };
            assert_eq!(tex.cast::<IDXGIKeyedMutex>().is_ok(), !fenced);
            assert_eq!(peer.cast::<IDXGIKeyedMutex>().is_ok(), !fenced);
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires D3D11.4 shared fences on WARP"]
    fn warp_fence_pins_newest_through_skips_until_drain() -> anyhow::Result<()> {
        use super::*;
        let producer = Gpu::warp()?;
        let consumer = Gpu::warp()?;
        let p = ProducerFences::new(&producer)?.context("WARP shared fences unavailable")?;
        assert!(FenceRing::open(&consumer, p.prod_handle.0, HANDLE::default()).is_err());
        let f = FenceRing::open(&consumer, p.prod_handle.0, p.cons_handle.0)?;
        let event = Event(unsafe { CreateEventW(None, false, false, PCWSTR::null())? });
        let completed_after = |value| -> anyhow::Result<u64> {
            unsafe {
                consumer.ctx.Flush();
                p.cons.SetEventOnCompletion(value, event.0)?;
                assert_eq!(WaitForSingleObject(event.0, 3000), WAIT_OBJECT_0);
                Ok(p.cons.GetCompletedValue())
            }
        };
        signal(&p.ctx4, &p.prod, 3, "producer")?;
        unsafe { producer.ctx.Flush() };
        f.pin(1)?;
        f.pin(3)?; // The middle frame was skipped. Slots 1 and 2, but not 3, can be reused.
        assert_eq!(completed_after(2)?, 2);
        f.release_pin()?;
        assert_eq!(completed_after(3)?, 3);
        Ok(())
    }

    #[test]
    fn ring_wait_observes_stop_before_the_startup_deadline() {
        use super::{AtomicBool, Duration, Instant, Ordering, mpsc, recv_ring_msg};
        let (_agent, rx) = mpsc::channel();
        let stop = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(30));
                stop.store(true, Ordering::Relaxed);
            });
            let before = Instant::now();
            let err = recv_ring_msg(&rx, before + super::START_WAIT, &stop).err().unwrap();
            assert_eq!(err.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::Interrupted);
            assert!(before.elapsed() < Duration::from_millis(500));
        });
    }

    #[test]
    fn ring_wait_preserves_deadline_and_broken_pipe() {
        use super::{AtomicBool, Duration, Instant, mpsc, recv_ring_msg};
        use std::io::{Error, ErrorKind};
        let (agent, rx) = mpsc::channel();
        let stop = AtomicBool::new(false);
        let deadline = Instant::now() + Duration::from_millis(160);
        let err = recv_ring_msg(&rx, deadline, &stop).err().unwrap();
        assert_eq!(err.downcast_ref::<Error>().unwrap().kind(), ErrorKind::TimedOut);
        assert!(Instant::now() >= deadline);
        drop(agent);
        let err = recv_ring_msg(&rx, Instant::now() + super::START_WAIT, &stop).err().unwrap();
        assert_eq!(err.downcast_ref::<Error>().unwrap().kind(), ErrorKind::BrokenPipe);
    }

    #[test]
    fn parses_agent_stdin_commands() {
        assert_eq!(parse_agent_cmd("pause"), Some(AgentCmd::Pause));
        assert_eq!(parse_agent_cmd("  pause\r\n"), Some(AgentCmd::Pause));
        assert_eq!(parse_agent_cmd("resume"), Some(AgentCmd::Resume));
        assert_eq!(parse_agent_cmd("resume\r"), Some(AgentCmd::Resume));
        assert_eq!(
            parse_agent_cmd(r"open \\.\DISPLAY1"),
            Some(AgentCmd::Open(r"\\.\DISPLAY1".into()))
        );
        assert_eq!(
            parse_agent_cmd(r"open window:12345|\\.\DISPLAY2  "),
            Some(AgentCmd::Open(r"window:12345|\\.\DISPLAY2".into()))
        );
        assert_eq!(parse_agent_cmd(""), None);
        assert_eq!(parse_agent_cmd("unknown"), None);
    }

    #[test]
    fn wgc_min_update_interval_preserves_vsync_headroom() {
        // Native refresh rate: disable WGC throttling (0 ticks) so VSync jitter never halves fps.
        assert_eq!(wgc_min_update_interval_ticks(60, 60), 0);
        assert_eq!(wgc_min_update_interval_ticks(144, 144), 0);
        assert_eq!(wgc_min_update_interval_ticks(120, 60), 0);
        // Down-sampling / throttled below refresh: 85% of frame interval.
        assert_eq!(wgc_min_update_interval_ticks(60, 120), 8_500_000 / 60);
        assert_eq!(wgc_min_update_interval_ticks(5, 60), 8_500_000 / 5);
    }

    #[test]
    fn drains_agent_command_batches_in_order() {
        assert_eq!(parse_agent_cmd("fps 0"), None);
        assert_eq!(parse_agent_cmd("fps 60 120"), Some(AgentCmd::Fps(60, 120)));
        assert_eq!(parse_agent_cmd("fps 60"), Some(AgentCmd::Fps(60, 0)));
        assert_eq!(
            drain_agent_cmds([AgentCmd::Fps(12, 60), AgentCmd::Pause, AgentCmd::Fps(60, 60)]),
            (None, true, Some((60, 60)))
        );
        assert_eq!(drain_agent_cmds([]), (None, false, None));
        assert_eq!(drain_agent_cmds([AgentCmd::Pause]), (None, true, None));
        assert_eq!(drain_agent_cmds([AgentCmd::Pause, AgentCmd::Resume]), (None, false, None));
        assert_eq!(drain_agent_cmds([AgentCmd::Resume, AgentCmd::Pause]), (None, true, None));
        assert_eq!(
            drain_agent_cmds([AgentCmd::Pause, AgentCmd::Open("d2".into())]),
            (Some("d2".into()), false, None)
        );
        assert_eq!(
            drain_agent_cmds([AgentCmd::Open("d1".into()), AgentCmd::Pause, AgentCmd::Open("d2".into())]),
            (Some("d2".into()), false, None)
        );
    }

    #[test]
    fn frame_stabilizer_accepts_stable_opaque_and_rejects_cleared_sdr_frames() -> anyhow::Result<()> {
        use super::{Duration, FrameStabilizer, GPUP_MAX_CONSECUTIVE_DROPS, Gpu, Instant, StabilizeOutcome};
        let gpu = Gpu::warp()?;
        assert!(!gpu.is_paravirtualized);

        let tex = crate::capture::bgra_texture(&gpu, 32, 32, 0)?;
        let mut rtv = None;
        unsafe { gpu.device.CreateRenderTargetView(&tex, None, Some(&mut rtv))? };
        let rtv = rtv.unwrap();

        let opaque = FrameStabilizer::with_delays(&gpu, 32, 32, false, true, Duration::ZERO, Duration::ZERO)?;
        unsafe {
            gpu.ctx.ClearRenderTargetView(&rtv, &[0.2, 0.4, 0.6, 1.0]);
            gpu.ctx.Flush();
        }
        assert!(matches!(opaque.stabilize(&gpu, &tex, Instant::now())?, StabilizeOutcome::Stable(_)));
        assert_eq!((opaque.retried_frames.get(), opaque.dropped.get()), (0, 0));

        // Partly/fully cleared SDR surface (alpha < 1.0) must be rejected in opaque mode.
        unsafe {
            gpu.ctx.ClearRenderTargetView(&rtv, &[0.0, 0.0, 0.0, 0.0]);
            gpu.ctx.Flush();
        }
        assert!(matches!(opaque.stabilize(&gpu, &tex, Instant::now())?, StabilizeOutcome::Unstable));
        assert_eq!(opaque.dropped.get(), 1);

        // Consecutive unstable frames past the threshold must escalate to Mismatch (Grab::Lost)
        // so the capture session rebuilds instead of freezing forever on Grab::Timeout.
        for _ in 1..GPUP_MAX_CONSECUTIVE_DROPS - 1 {
            assert!(matches!(opaque.stabilize(&gpu, &tex, Instant::now())?, StabilizeOutcome::Unstable));
        }
        assert!(matches!(opaque.stabilize(&gpu, &tex, Instant::now())?, StabilizeOutcome::Mismatch));

        // Window capture mode (`require_opaque = false`) allows alpha < 1.0 when stable.
        let window_mode = FrameStabilizer::with_delays(&gpu, 32, 32, false, false, Duration::ZERO, Duration::ZERO)?;
        assert!(matches!(window_mode.stabilize(&gpu, &tex, Instant::now())?, StabilizeOutcome::Stable(_)));
        assert_eq!(window_mode.dropped.get(), 0);

        // Size mismatch must return Mismatch (Grab::Lost) instead of Timeout or UB CopyResource.
        let wrong_size = crate::capture::bgra_texture(&gpu, 16, 16, 0)?;
        assert!(matches!(opaque.stabilize(&gpu, &wrong_size, Instant::now())?, StabilizeOutcome::Mismatch));
        Ok(())
    }

    #[test]
    fn frame_stabilizer_supports_fp16_surfaces() -> anyhow::Result<()> {
        use super::{Duration, FrameStabilizer, Gpu, Instant, StabilizeOutcome};
        let gpu = Gpu::warp()?;
        let tex = crate::capture::fp16_texture(&gpu, 32, 32, 0)?;
        let mut rtv = None;
        unsafe { gpu.device.CreateRenderTargetView(&tex, None, Some(&mut rtv))? };
        let rtv = rtv.unwrap();
        unsafe {
            gpu.ctx.ClearRenderTargetView(&rtv, &[0.5, 1.2, 0.25, 1.0]);
            gpu.ctx.Flush();
        }
        let stab = FrameStabilizer::with_delays(&gpu, 32, 32, true, false, Duration::ZERO, Duration::ZERO)?;
        assert!(matches!(stab.stabilize(&gpu, &tex, Instant::now())?, StabilizeOutcome::Stable(_)));
        Ok(())
    }

    #[test]
    #[ignore = "requires a physical non-paravirtualized GPU"]
    fn physical_adapter_is_not_paravirtualized() -> anyhow::Result<()> {
        let gpu = super::Gpu::default_adapter()?;
        assert!(!gpu.is_paravirtualized, "physical adapter {} falsely marked paravirtualized", gpu.name);
        Ok(())
    }
}

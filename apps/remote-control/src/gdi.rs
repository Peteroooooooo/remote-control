//! Drawing for the small Win32 windows the host shows (the confirmation
//! popup, the "being controlled" bar): a back buffer, fonts in pixels at the
//! window's scaling, smooth (anti-aliased) rounded rectangles and circles,
//! text, and layered windows that are see-through outside their shape.
//! Colours come from `theme`, the lobby's palette.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    ffi::c_void,
    ptr,
};

use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, POINT, RECT, SIZE},
        Graphics::{
            DirectWrite::{
                DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_WEIGHT, DWRITE_GLYPH_RUN, DWRITE_GLYPH_RUN_DESCRIPTION,
                DWRITE_MATRIX, DWRITE_MEASURING_MODE, DWRITE_MEASURING_MODE_NATURAL,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC,
                DWRITE_STRIKETHROUGH, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_TEXT_METRICS, DWRITE_TEXTURE_CLEARTYPE_3x1, DWRITE_TRIMMING,
                DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_UNDERLINE,
                DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory,
                IDWriteInlineObject, IDWritePixelSnapping_Impl, IDWriteTextFormat,
                IDWriteTextRenderer, IDWriteTextRenderer_Impl,
            },
            Gdi::{
                AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
                BeginPaint, BitBlt, CLEARTYPE_NATURAL_QUALITY, CreateCompatibleBitmap,
                CreateCompatibleDC, CreateDIBSection, CreateFontW, CreatePen, CreateSolidBrush,
                DEFAULT_CHARSET, DIB_RGB_COLORS, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX,
                DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, EndPaint,
                FONT_QUALITY, FillRect, GdiFlush, GetStockObject, GetTextExtentPoint32W, HDC,
                HFONT, HGDIOBJ, NULL_BRUSH, NULL_PEN, PAINTSTRUCT, PS_INSIDEFRAME, RoundRect,
                SRCCOPY, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
            },
        },
        UI::{
            HiDpi::GetDpiForWindow,
            WindowsAndMessaging::{GetClientRect, ULW_ALPHA, UpdateLayeredWindow},
        },
    },
    core::{BOOL, IUnknown, PCWSTR, Ref, w},
};

/// 0x00RRGGBB as GDI wants it (0x00BBGGRR).
pub const fn rgb(c: u32) -> COLORREF {
    COLORREF(((c & 0xff) << 16) | (c & 0xff00) | ((c >> 16) & 0xff))
}

/// Window units (96 DPI) to pixels.
pub fn scale(hwnd: HWND) -> impl Fn(i32) -> i32 {
    scale_dpi(unsafe { GetDpiForWindow(hwnd) })
}

pub fn scale_dpi(dpi: u32) -> impl Fn(i32) -> i32 {
    let dpi = dpi.max(96) as i32;
    move |v| (v * dpi + if v >= 0 { 48 } else { -48 }) / 96
}

pub fn rect(l: i32, t: i32, r: i32, b: i32) -> RECT {
    RECT { left: l, top: t, right: r, bottom: b }
}

pub fn inside(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

struct Scratch {
    dc: HDC,
    bmp: HGDIOBJ,
    old_bmp: HGDIOBJ,
    bits: *mut u32,
    w: i32,
    h: i32,
    lut_gamma_key: u16,
    lut: [f32; 256],
}

impl Scratch {
    fn new(w: i32, h: i32) -> Option<Self> {
        let (w, h) = (w.max(1), h.max(1));
        unsafe {
            let dc = CreateCompatibleDC(None);
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = ptr::null_mut();
            let Ok(b) = CreateDIBSection(Some(dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
                let _ = DeleteDC(dc);
                return None;
            };
            if bits.is_null() {
                let _ = DeleteObject(HGDIOBJ(b.0));
                let _ = DeleteDC(dc);
                return None;
            }
            let bmp = HGDIOBJ(b.0);
            let old_bmp = SelectObject(dc, bmp);
            SetBkMode(dc, TRANSPARENT);
            Some(Self {
                dc,
                bmp,
                old_bmp,
                bits: bits as *mut u32,
                w,
                h,
                lut_gamma_key: 0,
                lut: [0.0; 256],
            })
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old_bmp);
            let _ = DeleteObject(self.bmp);
            let _ = DeleteDC(self.dc);
        }
    }
}

#[derive(Clone, Copy)]
struct FontSpec {
    px: i32,
    weight: i32,
}

thread_local! {
    static FONT_SPECS: RefCell<HashMap<isize, FontSpec>> = RefCell::new(HashMap::new());
    static DWRITE_CTX: RefCell<Option<Option<DWriteCtx>>> = const { RefCell::new(None) };
}

fn dw_weight(weight: i32, _glass: bool) -> i32 {
    weight.clamp(1, 999)
}

fn gamma_lut(sc_key: &mut u16, lut: &mut [f32; 256], color: COLORREF) {
    let c = color.0;
    let luma = (0.299 * (c & 0xff) as f32
        + 0.587 * ((c >> 8) & 0xff) as f32
        + 0.114 * ((c >> 16) & 0xff) as f32)
        / 255.0;
    let gamma = 1.25 - 0.67 * luma;
    let gamma_key = (gamma * 1000.0).round() as u16;
    if *sc_key != gamma_key {
        lut[0] = 0.0;
        for i in 1..256 {
            let raw = i as f32 / 255.0;
            lut[i] = if (gamma - 1.0).abs() > 0.01 { raw.powf(gamma) } else { raw };
        }
        *sc_key = gamma_key;
    }
}

struct DWriteCtx {
    factory: IDWriteFactory,
    primary_family: PCWSTR,
    renderer: IDWriteTextRenderer,
    formats: RefCell<HashMap<(i32, i32), IDWriteTextFormat>>,
    alpha_buf: RefCell<Vec<u8>>,
    lut_gamma_key: Cell<u16>,
    lut: RefCell<[f32; 256]>,
}

impl DWriteCtx {
    fn init() -> Option<Self> {
        let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()? };
        let mut primary_family = w!("Microsoft YaHei UI");
        unsafe {
            let mut collection = None;
            if factory.GetSystemFontCollection(&mut collection, false).is_ok() {
                if let Some(col) = collection {
                    let mut idx = 0u32;
                    let mut exists = BOOL(0);
                    if col.FindFamilyName(w!("Segoe UI Variable Text"), &mut idx, &mut exists).is_ok()
                        && exists.as_bool()
                    {
                        primary_family = w!("Segoe UI Variable Text");
                    }
                }
            }
        }
        let renderer: IDWriteTextRenderer = DWriteAlphaRenderer.into();
        Some(Self {
            factory,
            primary_family,
            renderer,
            formats: RefCell::new(HashMap::new()),
            alpha_buf: RefCell::new(Vec::new()),
            lut_gamma_key: Cell::new(0),
            lut: RefCell::new([0.0; 256]),
        })
    }

    fn format(&self, px: i32, weight: i32) -> Option<IDWriteTextFormat> {
        let px = px.max(1);
        let key = (px, weight);
        if let Some(f) = self.formats.borrow().get(&key) {
            return Some(f.clone());
        }
        let fmt = unsafe {
            self.factory
                .CreateTextFormat(
                    self.primary_family,
                    None,
                    DWRITE_FONT_WEIGHT(weight),
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    px as f32,
                    w!(""),
                )
                .ok()?
        };
        unsafe {
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        }
        self.formats.borrow_mut().insert(key, fmt.clone());
        Some(fmt)
    }

    fn text_width(&self, s: &str, px: i32, weight: i32) -> Option<i32> {
        let fmt = self.format(px, weight)?;
        let utf16: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            let layout = self.factory.CreateTextLayout(&utf16, &fmt, f32::MAX, f32::MAX).ok()?;
            let _ = layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics).ok()?;
            Some(metrics.widthIncludingTrailingWhitespace.ceil() as i32)
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text(
        &self,
        bits: *mut u32,
        stride: i32,
        r: &RECT,
        clip: (i32, i32, i32, i32),
        s: &str,
        px: i32,
        weight: i32,
        color: COLORREF,
        alpha: f32,
        center: bool,
        glass: bool,
    ) -> bool {
        let Some(fmt) = self.format(px, weight) else {
            return false;
        };
        let utf16: Vec<u16> = s.encode_utf16().collect();
        let rw = (r.right - r.left).max(0) as f32;
        let rh = (r.bottom - r.top).max(0) as f32;
        if rw <= 0.0 || rh <= 0.0 {
            return true;
        }
        let layout = match unsafe { self.factory.CreateTextLayout(&utf16, &fmt, rw, rh) } {
            Ok(l) => l,
            Err(_) => return false,
        };
        unsafe {
            let _ = layout.SetTextAlignment(if center {
                DWRITE_TEXT_ALIGNMENT_CENTER
            } else {
                DWRITE_TEXT_ALIGNMENT_LEADING
            });
            let _ = layout.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            if let Ok(sign) = self.factory.CreateEllipsisTrimmingSign(&fmt) {
                let trimming = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                let _ = layout.SetTrimming(&trimming, &sign);
            }
        }
        let mut lut = self.lut.borrow_mut();
        let mut key = self.lut_gamma_key.get();
        gamma_lut(&mut key, &mut lut, color);
        self.lut_gamma_key.set(key);

        let mut alpha_buf = self.alpha_buf.borrow_mut();
        let mut ctx = DwDrawCtx {
            factory: &self.factory,
            renderer: &self.renderer,
            bits,
            stride,
            clip,
            color,
            alpha,
            glass,
            lut: &lut,
            alpha_buf: &mut alpha_buf,
        };
        unsafe {
            layout
                .Draw(Some(&mut ctx as *mut DwDrawCtx<'_> as *const c_void), &self.renderer, r.left as f32, r.top as f32)
                .is_ok()
        }
    }
}

fn with_dwrite<R>(f: impl FnOnce(&DWriteCtx) -> R) -> Option<R> {
    DWRITE_CTX.with(|cell| {
        let mut guard = cell.borrow_mut();
        if guard.is_none() {
            *guard = Some(DWriteCtx::init());
        }
        guard.as_ref().and_then(|opt| opt.as_ref()).map(f)
    })
}

struct DwDrawCtx<'a> {
    factory: &'a IDWriteFactory,
    renderer: &'a IDWriteTextRenderer,
    bits: *mut u32,
    stride: i32,
    clip: (i32, i32, i32, i32),
    color: COLORREF,
    alpha: f32,
    glass: bool,
    lut: &'a [f32; 256],
    alpha_buf: &'a mut Vec<u8>,
}

#[windows_core::implement(IDWriteTextRenderer)]
struct DWriteAlphaRenderer;

impl windows::Win32::Graphics::DirectWrite::IDWritePixelSnapping_Impl for DWriteAlphaRenderer_Impl {
    fn IsPixelSnappingDisabled(&self, _ctx: *const c_void) -> windows_core::Result<BOOL> {
        Ok(BOOL(0))
    }

    fn GetCurrentTransform(&self, _ctx: *const c_void, transform: *mut DWRITE_MATRIX) -> windows_core::Result<()> {
        unsafe {
            *transform = DWRITE_MATRIX { m11: 1.0, m12: 0.0, m21: 0.0, m22: 1.0, dx: 0.0, dy: 0.0 };
        }
        Ok(())
    }

    fn GetPixelsPerDip(&self, _ctx: *const c_void) -> windows_core::Result<f32> {
        Ok(1.0)
    }
}

impl IDWriteTextRenderer_Impl for DWriteAlphaRenderer_Impl {
    fn DrawGlyphRun(
        &self,
        clientdrawingcontext: *const c_void,
        baselineoriginx: f32,
        baselineoriginy: f32,
        _measuringmode: DWRITE_MEASURING_MODE,
        glyphrun: *const DWRITE_GLYPH_RUN,
        _glyphrundescription: *const DWRITE_GLYPH_RUN_DESCRIPTION,
        _clientdrawingeffect: Ref<IUnknown>,
    ) -> windows_core::Result<()> {
        if clientdrawingcontext.is_null() || glyphrun.is_null() {
            return Ok(());
        }
        unsafe {
            let ctx = &mut *(clientdrawingcontext as *mut DwDrawCtx<'_>);
            let analysis = ctx.factory.CreateGlyphRunAnalysis(
                glyphrun,
                1.0,
                None,
                DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC,
                DWRITE_MEASURING_MODE_NATURAL,
                baselineoriginx,
                baselineoriginy,
            )?;
            let bounds = analysis.GetAlphaTextureBounds(DWRITE_TEXTURE_CLEARTYPE_3x1)?;
            let tw = bounds.right - bounds.left;
            let th = bounds.bottom - bounds.top;
            if tw <= 0 || th <= 0 {
                return Ok(());
            }
            let (cl, ct, cr, cb) = ctx.clip;
            let ix0 = bounds.left.max(cl);
            let iy0 = bounds.top.max(ct);
            let ix1 = bounds.right.min(cr);
            let iy1 = bounds.bottom.min(cb);
            if ix0 >= ix1 || iy0 >= iy1 {
                return Ok(());
            }
            let needed = (tw * th * 3) as usize;
            if ctx.alpha_buf.len() < needed {
                ctx.alpha_buf.resize(needed, 0);
            }
            analysis.CreateAlphaTexture(DWRITE_TEXTURE_CLEARTYPE_3x1, &bounds, &mut ctx.alpha_buf[..needed])?;
            for y in iy0..iy1 {
                let sy = (y - bounds.top) as usize;
                let drow = ctx.bits.add((y * ctx.stride) as usize);
                for x in ix0..ix1 {
                    let sx = (x - bounds.left) as usize;
                    let idx = (sy * tw as usize + sx) * 3;
                    let r = ctx.alpha_buf[idx] as u32;
                    let g = ctx.alpha_buf[idx + 1] as u32;
                    let b = ctx.alpha_buf[idx + 2] as u32;
                    let cov = ((r + g + b + 1) / 3).min(255) as usize;
                    if cov != 0 {
                        let a = ctx.lut[cov] * ctx.alpha;
                        if a > 0.0 {
                            let d = &mut *drow.add(x as usize);
                            *d = if ctx.glass { blend_over(*d, ctx.color, a) } else { blend(*d, ctx.color, a) };
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn DrawUnderline(
        &self,
        _clientdrawingcontext: *const c_void,
        _baselineoriginx: f32,
        _baselineoriginy: f32,
        _underline: *const DWRITE_UNDERLINE,
        _clientdrawingeffect: Ref<IUnknown>,
    ) -> windows_core::Result<()> {
        Ok(())
    }

    fn DrawStrikethrough(
        &self,
        _clientdrawingcontext: *const c_void,
        _baselineoriginx: f32,
        _baselineoriginy: f32,
        _strikethrough: *const DWRITE_STRIKETHROUGH,
        _clientdrawingeffect: Ref<IUnknown>,
    ) -> windows_core::Result<()> {
        Ok(())
    }

    fn DrawInlineObject(
        &self,
        clientdrawingcontext: *const c_void,
        originx: f32,
        originy: f32,
        inlineobject: Ref<IDWriteInlineObject>,
        issideways: BOOL,
        isrighttoleft: BOOL,
        _clientdrawingeffect: Ref<IUnknown>,
    ) -> windows_core::Result<()> {
        if clientdrawingcontext.is_null() {
            return Ok(());
        }
        if let Some(obj) = inlineobject.as_ref() {
            unsafe {
                let ctx = &*(clientdrawingcontext as *const DwDrawCtx<'_>);
                let _ = obj.Draw(
                    Some(clientdrawingcontext),
                    ctx.renderer,
                    originx,
                    originy,
                    issideways.as_bool(),
                    isrighttoleft.as_bool(),
                    None,
                );
            }
        }
        Ok(())
    }
}

/// Paints into a back buffer the size of the client area and copies it to
/// the window when dropped (no flicker). An off-screen one (`offscreen`)
/// goes to a layered window instead (`present_layered_with`). A glass one
/// (`begin_glass`) keeps premultiplied per-pixel alpha for DWM Acrylic windows.
pub struct Canvas {
    /// The window being painted (`begin`): copied there when dropped.
    paint: Option<(HWND, PAINTSTRUCT, HDC)>,
    pub dc: HDC,
    bmp: HGDIOBJ,
    old_bmp: HGDIOBJ,
    pub size: RECT,
    /// Backing DIBSection width in pixels (>= `size.right.max(1)`).
    stride: i32,
    /// Backing DIBSection height in pixels (>= `size.bottom.max(1)`).
    cap_h: i32,
    fonts: Vec<HFONT>,
    /// The back buffer's pixels (0x00RRGGBB opaque, or premultiplied 0xAARRGGBB
    /// when `glass` is true, rows top-down); null if the buffer is a plain bitmap.
    bits: *mut u32,
    /// Premultiplied-alpha mode for DWM Acrylic / extended-frame windows.
    glass: bool,
    /// Active horizontal clip range `[x0, x1)` in canvas pixels, if any.
    clip_x: Cell<Option<(i32, i32)>>,
    /// Reusable grayscale mask surface for crisp alpha-composited text fallback.
    scratch: RefCell<Option<Scratch>>,
}

/// Reusable offscreen glass surface keeping its DIBSection, DC, and text scratch
/// buffer alive across frames to avoid per-frame GDI allocations.
pub struct GlassSurface {
    canvas: Option<Canvas>,
}

impl Default for GlassSurface {
    fn default() -> Self {
        Self::new()
    }
}

impl GlassSurface {
    pub fn new() -> Self {
        Self { canvas: None }
    }

    /// Ensures the backing DIBSection is at least `(w, h)`, sets logical size to `(w, h)`,
    /// and clears the active `(w, h)` pixel region to transparent zero.
    pub fn begin(&mut self, w: i32, h: i32) -> &mut Canvas {
        let (w, h) = (w.max(1), h.max(1));
        let need_realloc = match self.canvas.as_ref() {
            Some(c) => c.bits.is_null() || c.stride < w || c.cap_h < h,
            None => true,
        };
        if need_realloc {
            let old_scratch = self.canvas.as_mut().and_then(|c| c.scratch.borrow_mut().take());
            let (alloc_w, alloc_h) = match self.canvas.as_ref() {
                Some(c) => (c.stride.max(w), c.cap_h.max(h)),
                None => (w, h),
            };
            let c = Canvas::offscreen_glass(alloc_w, alloc_h);
            if old_scratch.is_some() {
                *c.scratch.borrow_mut() = old_scratch;
            }
            self.canvas = Some(c);
        }
        let c = self.canvas.as_mut().unwrap();
        c.size = RECT { left: 0, top: 0, right: w, bottom: h };
        c.glass = true;
        if !c.fonts.is_empty() {
            FONT_SPECS.with(|m| {
                let mut map = m.borrow_mut();
                unsafe {
                    for f in c.fonts.drain(..) {
                        map.remove(&(f.0 as isize));
                        let _ = DeleteObject(HGDIOBJ(f.0));
                    }
                }
            });
        }
        c.clip_x.set(None);
        c.clear_transparent();
        c
    }
}

thread_local! {
    static GLASS_POOL: RefCell<Option<GlassSurface>> = const { RefCell::new(None) };
}

/// Borrows a thread-local cached offscreen glass `Canvas` of at least `(w, h)`,
/// cleared to transparent zero, avoiding per-frame DIBSection + Scratch allocations.
/// Falls back to a fresh `Canvas::offscreen_glass` if invoked re-entrantly.
pub fn with_glass_canvas<R>(w: i32, h: i32, f: impl FnOnce(&Canvas) -> R) -> R {
    GLASS_POOL.with(|cell| {
        if let Ok(mut guard) = cell.try_borrow_mut() {
            let surf = guard.get_or_insert_with(GlassSurface::new);
            let c = surf.begin(w, h);
            f(c)
        } else {
            let c = Canvas::offscreen_glass(w, h);
            f(&c)
        }
    })
}

impl Canvas {
    /// Paints the top `height` pixels of the window's client area.
    pub fn begin_top(hwnd: HWND, bg: COLORREF, height: i32) -> Canvas {
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let win = BeginPaint(hwnd, &mut ps);
            let mut size = RECT::default();
            let _ = GetClientRect(hwnd, &mut size);
            size.bottom = size.bottom.min(height);
            let mut c = Canvas::buffer(Some(win), size);
            c.paint = Some((hwnd, ps, win));
            c.fill(&size, bg);
            c
        }
    }

    /// Paints a DWM Acrylic / extended-frame window with premultiplied per-pixel alpha,
    /// seeded with a translucent `(tint, alpha)` wash so the system backdrop blurs through.
    pub fn begin_glass(hwnd: HWND, tint: COLORREF, alpha: f32) -> Canvas {
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let win = BeginPaint(hwnd, &mut ps);
            let mut size = RECT::default();
            let _ = GetClientRect(hwnd, &mut size);
            let mut c = Canvas::buffer(Some(win), size);
            c.paint = Some((hwnd, ps, win));
            c.glass = true;
            c.clear_glass(tint, alpha);
            c
        }
    }

    fn clear_glass(&self, tint: COLORREF, alpha: f32) {
        if self.bits.is_null() {
            return;
        }
        let px = premul_pixel(tint, alpha);
        let (w, h, stride) = (self.size.right.max(1), self.size.bottom.max(1), self.stride.max(1));
        unsafe {
            if stride == w {
                std::slice::from_raw_parts_mut(self.bits, (w * h) as usize).fill(px);
            } else {
                for y in 0..h {
                    std::slice::from_raw_parts_mut(self.bits.add((y * stride) as usize), w as usize).fill(px);
                }
            }
        }
    }

    /// Clears the active `(size.right, size.bottom)` pixel region to transparent zero.
    pub fn clear_transparent(&self) {
        if self.bits.is_null() {
            return;
        }
        let (w, h, stride) = (self.size.right.max(1), self.size.bottom.max(1), self.stride.max(1));
        unsafe {
            if stride == w {
                ptr::write_bytes(self.bits, 0, (w * h) as usize);
            } else {
                for y in 0..h {
                    ptr::write_bytes(self.bits.add((y * stride) as usize), 0, w as usize);
                }
            }
        }
    }

    /// Clears a clipped sub-rectangle to transparent zero so an overlapping higher-depth card
    /// never lets underlying card text bleed through.
    pub fn clear_rect(&self, r: &RECT) {
        if self.bits.is_null() {
            return;
        }
        let x0 = r.left.max(0).min(self.size.right);
        let x1 = r.right.max(0).min(self.size.right);
        let y0 = r.top.max(0).min(self.size.bottom);
        let y1 = r.bottom.max(0).min(self.size.bottom);
        let len = (x1 - x0).max(0) as usize;
        if len == 0 || y0 >= y1 {
            return;
        }
        let stride = self.stride.max(1);
        unsafe {
            for y in y0..y1 {
                ptr::write_bytes(self.bits.add((y * stride + x0) as usize), 0, len);
            }
        }
    }

    pub fn is_glass(&self) -> bool {
        self.glass
    }

    /// A buffer `w` × `h` pixels not tied to a window, filled with `bg`.
    pub fn offscreen(w: i32, h: i32, bg: COLORREF) -> Canvas {
        let size = RECT { left: 0, top: 0, right: w, bottom: h };
        let c = Canvas::buffer(None, size);
        c.fill(&size, bg);
        c
    }

    /// Exports logical rows of the top-down DIB without padding or GDI's unspecified alpha.
    pub fn copy_bgrx_opaque(&self, out: &mut Vec<u8>) -> bool {
        unsafe {
            let _ = GdiFlush();
            if self.bits.is_null() { return false; }
            let (w, h) = (self.size.right as usize, self.size.bottom as usize);
            out.resize(w * h * 4, 0);
            for y in 0..h {
                let row = std::slice::from_raw_parts(self.bits.add(y * self.stride as usize), w);
                for (dst, pixel) in out[y*w*4..(y+1)*w*4].chunks_exact_mut(4).zip(row) {
                    dst.copy_from_slice(&(pixel | 0xff00_0000).to_le_bytes());
                }
            }
        }
        true
    }

    /// A fully transparent premultiplied-alpha offscreen buffer (`w` × `h`) for
    /// foreground controls composited via `UpdateLayeredWindow` over GPU Liquid Glass.
    pub fn offscreen_glass(w: i32, h: i32) -> Canvas {
        let size = RECT { left: 0, top: 0, right: w.max(1), bottom: h.max(1) };
        let mut c = Canvas::buffer(None, size);
        c.glass = true;
        c.clear_transparent();
        c
    }

    /// Borrows a thread-local cached offscreen glass `Canvas` of `(w, h)` cleared
    /// to transparent zero, avoiding per-frame DIBSection + Scratch allocations.
    pub fn with_cached_offscreen_glass<R>(w: i32, h: i32, f: impl FnOnce(&Canvas) -> R) -> R {
        with_glass_canvas(w, h, f)
    }

    fn buffer(win: Option<HDC>, size: RECT) -> Canvas {
        unsafe {
            let (w, h) = (size.right.max(1), size.bottom.max(1));
            let dc = CreateCompatibleDC(win);
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = ptr::null_mut();
            let (bmp, bits) = match CreateDIBSection(Some(dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(b) if !bits.is_null() => (HGDIOBJ(b.0), bits as *mut u32),
                _ => (HGDIOBJ(CreateCompatibleBitmap(win.unwrap_or(dc), w, h).0), ptr::null_mut()),
            };
            let old_bmp = SelectObject(dc, bmp);
            SetBkMode(dc, TRANSPARENT);
            Canvas {
                paint: None,
                dc,
                bmp,
                old_bmp,
                size,
                stride: w,
                cap_h: h,
                fonts: Vec::new(),
                bits,
                glass: false,
                clip_x: Cell::new(None),
                scratch: RefCell::new(None),
            }
        }
    }

    /// Runs `f` with drawing clipped horizontally to `[x0, x1)` (intersected
    /// with any active outer clip range) and restores the previous clip after.
    pub fn with_clip_x<R>(&self, x0: i32, x1: i32, f: impl FnOnce() -> R) -> R {
        struct Reset<'a>(&'a Cell<Option<(i32, i32)>>, Option<(i32, i32)>);
        impl Drop for Reset<'_> {
            fn drop(&mut self) {
                self.0.set(self.1);
            }
        }
        let prev = self.clip_x.get();
        let next = match prev {
            Some((px0, px1)) => (px0.max(x0), px1.min(x1)),
            None => (x0, x1),
        };
        self.clip_x.set(Some(next));
        let _reset = Reset(&self.clip_x, prev);
        f()
    }

    #[inline(always)]
    fn clip_x_bounds(&self, x0: i32, x1: i32) -> (i32, i32) {
        let w = self.size.right.max(1);
        let (mut l, mut r) = (x0.max(0), x1.min(w));
        if let Some((cl, cr)) = self.clip_x.get() {
            l = l.max(cl);
            r = r.min(cr);
        }
        (l, r)
    }

    /// How wide `s` is in `font`, in pixels.
    pub fn text_width(&self, s: &str, font: HFONT) -> i32 {
        if s.is_empty() {
            return 0;
        }
        let spec = FONT_SPECS.with(|m| m.borrow().get(&(font.0 as isize)).copied());
        if let Some(spec) = spec {
            let weight = dw_weight(spec.weight, self.glass);
            if let Some(Some(w)) = with_dwrite(|dw| dw.text_width(s, spec.px, weight)) {
                return w;
            }
        }
        unsafe {
            let old = SelectObject(self.dc, HGDIOBJ(font.0));
            let buf: Vec<u16> = s.encode_utf16().collect();
            let mut sz = SIZE::default();
            let _ = GetTextExtentPoint32W(self.dc, &buf, &mut sz);
            SelectObject(self.dc, old);
            sz.cx
        }
    }

    /// Shows the buffer as the layered window `hwnd` at (`x`, `y`) on the
    /// screen, with each pixel worked out by `pixel(x, y, rgb)` from the
    /// buffer's colour (0..=255 each): it gives the colour already multiplied
    /// by the opacity, and the opacity (0..=1). Fully clear pixels let the
    /// mouse through. For layers (a shadow, an edge) that are not in the buffer.
    pub fn present_layered_with(&self, hwnd: HWND, x: i32, y: i32, pixel: impl Fn(f32, f32, [f32; 3]) -> ([f32; 3], f32)) {
        if self.bits.is_null() {
            return;
        }
        let (w, h, stride) = (self.size.right.max(1), self.size.bottom.max(1), self.stride.max(1));
        unsafe {
            let _ = GdiFlush();
            for py in 0..h {
                for px in 0..w {
                    let p = &mut *self.bits.add((py * stride + px) as usize);
                    let v = *p;
                    let rgb = [(v >> 16 & 0xff) as f32, (v >> 8 & 0xff) as f32, (v & 0xff) as f32];
                    let ([r, g, b], a) = pixel(px as f32 + 0.5, py as f32 + 0.5, rgb);
                    let a = a.clamp(0.0, 1.0) * 255.0;
                    // Premultiplied, as UpdateLayeredWindow wants it: no
                    // channel above the opacity.
                    let ch = |c: f32| c.clamp(0.0, a).round() as u32;
                    *p = ((a.round() as u32) << 24) | (ch(r) << 16) | (ch(g) << 8) | ch(b);
                }
            }
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let (pos, size, src) = (POINT { x, y }, SIZE { cx: w, cy: h }, POINT::default());
            let _ = UpdateLayeredWindow(hwnd, None, Some(&pos), Some(&size), Some(self.dc), Some(&src), COLORREF(0), Some(&blend), ULW_ALPHA);
        }
    }

    /// Presents a premultiplied-alpha glass buffer (`Canvas::offscreen_glass`) via
    /// `UpdateLayeredWindow`, clipped cleanly to a rounded rect of `radius` pixels.
    /// When `hit_floor` is true, pixels inside the shape keep alpha >= 1/255 so clicks
    /// route to `hwnd`, while pixels outside stay 0 for click-through.
    pub fn present_layered_glass(&self, hwnd: HWND, x: i32, y: i32, radius: f32, hit_floor: bool) {
        let (w, h) = (self.size.right.max(1), self.size.bottom.max(1));
        let full = [(rect(0, 0, w, h), radius)];
        self.present_layered_glass_rects(hwnd, x, y, &full, &[], hit_floor);
    }

    /// Clips the cards to their rounded outlines, preserving transparent click bridges.
    pub fn present_layered_glass_rects(
        &self,
        hwnd: HWND,
        x: i32,
        y: i32,
        rects: &[(RECT, f32)],
        bridges: &[RECT],
        hit_floor: bool,
    ) {
        if self.bits.is_null() {
            return;
        }
        let (w, h, stride) = (self.size.right.max(1), self.size.bottom.max(1), self.stride.max(1));
        struct ShapeFast {
            b: [f32; 4],
            r: f32,
            // Integer bounding box for fast rejection
            il: i32,
            it: i32,
            ir: i32,
            ib: i32,
            // Inner guaranteed-solid cross boxes (skip SDF sqrt on ~95% of pixels!)
            in_l: i32,
            in_r: i32,
            in_t: i32,
            in_b: i32,
        }
        let shapes: Vec<ShapeFast> = rects
            .iter()
            .map(|(rc, rad)| {
                let rw = (rc.right - rc.left).max(1) as f32;
                let rh = (rc.bottom - rc.top).max(1) as f32;
                let r = rad.min(rw * 0.5).min(rh * 0.5).max(0.0);
                let ri = r.ceil() as i32 + 1;
                ShapeFast {
                    b: [rc.left as f32, rc.top as f32, rc.right as f32, rc.bottom as f32],
                    r,
                    il: rc.left - 1,
                    it: rc.top - 1,
                    ir: rc.right + 1,
                    ib: rc.bottom + 1,
                    in_l: rc.left + ri,
                    in_r: rc.right - ri,
                    in_t: rc.top + ri,
                    in_b: rc.bottom - ri,
                }
            })
            .collect();
        unsafe {
            let _ = GdiFlush();
            for py in 0..h {
                let row_ptr = self.bits.add((py * stride) as usize);
                let mut row_l = w;
                let mut row_r = 0;
                for s in &shapes {
                    if py >= s.it && py < s.ib {
                        row_l = row_l.min(s.il.max(0));
                        row_r = row_r.max(s.ir.min(w));
                    }
                }
                if row_l >= row_r {
                    ptr::write_bytes(row_ptr, 0, w as usize);
                    continue;
                }
                if row_l > 0 {
                    ptr::write_bytes(row_ptr, 0, row_l as usize);
                }
                if row_r < w {
                    ptr::write_bytes(row_ptr.add(row_r as usize), 0, (w - row_r) as usize);
                }
                let fy = py as f32 + 0.5;
                let mut px = row_l;
                while px < row_r {
                    let mut solid_end = px;
                    for s in &shapes {
                        if py >= s.it && py < s.ib {
                            let (sl, sr) = if py >= s.in_t && py < s.in_b {
                                (s.il + 1, s.ir - 1)
                            } else if py >= s.it + 1 && py < s.ib - 1 {
                                (s.in_l, s.in_r)
                            } else {
                                continue;
                            };
                            if sl < sr && px >= sl && px < sr {
                                solid_end = solid_end.max(sr.min(row_r));
                            }
                        }
                    }
                    if solid_end > px {
                        if hit_floor {
                            let slice = std::slice::from_raw_parts_mut(
                                row_ptr.add(px as usize),
                                (solid_end - px) as usize,
                            );
                            for p in slice {
                                if (*p >> 24) == 0 {
                                    *p = 0x0100_0000;
                                }
                            }
                        }
                        px = solid_end;
                        continue;
                    }
                    let mut cov = 0.0f32;
                    let fx = px as f32 + 0.5;
                    for s in &shapes {
                        if px < s.il || px >= s.ir || py < s.it || py >= s.ib {
                            continue;
                        }
                        let c = coverage(s.b, s.r, fx, fy);
                        if c > cov {
                            cov = c;
                            if cov >= 1.0 {
                                break;
                            }
                        }
                    }
                    let p = &mut *row_ptr.add(px as usize);
                    if cov <= 0.0 {
                        *p = 0;
                    } else if cov < 1.0 {
                        let v = *p;
                        if v != 0 {
                            let a = (((v >> 24) & 0xff) as f32 * cov).round() as u32;
                            let red = (((v >> 16) & 0xff) as f32 * cov).round().min(a as f32) as u32;
                            let grn = (((v >> 8) & 0xff) as f32 * cov).round().min(a as f32) as u32;
                            let blu = ((v & 0xff) as f32 * cov).round().min(a as f32) as u32;
                            let mut out = (a << 24) | (red << 16) | (grn << 8) | blu;
                            if hit_floor && cov >= 0.5 && (out >> 24) == 0 {
                                out = 0x0100_0000;
                            }
                            *p = out;
                        } else if hit_floor && cov >= 0.5 {
                            *p = 0x0100_0000;
                        }
                    } else if hit_floor && (*p >> 24) == 0 {
                        *p = 0x0100_0000;
                    }
                    px += 1;
                }
            }
            // 3) Stamp invisible 1/255-alpha hit-test bridges across card gaps.
            if hit_floor && !bridges.is_empty() {
                for br in bridges {
                    let (x0, x1) = (br.left.max(0), br.right.min(w));
                    let (y0, y1) = (br.top.max(0), br.bottom.min(h));
                    for py in y0..y1 {
                        let row_ptr = self.bits.add((py * stride) as usize);
                        for px in x0..x1 {
                            let p = &mut *row_ptr.add(px as usize);
                            if (*p >> 24) == 0 {
                                *p = 0x0100_0000;
                            }
                        }
                    }
                }
            }
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let (pos, size, src) = (POINT { x, y }, SIZE { cx: w, cy: h }, POINT::default());
            let _ = UpdateLayeredWindow(
                hwnd,
                None,
                Some(&pos),
                Some(&size),
                Some(self.dc),
                Some(&src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
        }
    }

    /// A Microsoft YaHei UI font `px` pixels high; freed with the canvas.
    pub fn font(&mut self, px: i32, bold: bool) -> HFONT {
        self.font_weight(px, if bold { 700 } else { 400 })
    }

    /// The same at a given weight (600: semibold).
    /// Always uses `CLEARTYPE_NATURAL_QUALITY` so `Microsoft YaHei UI` at 11–14px
    /// keeps symmetric vertical + horizontal anti-aliasing instead of falling back
    /// to 1-bit monochrome bitmaps under `ANTIALIASED_QUALITY`; `text_alpha`
    /// averages the RGB channels into grayscale coverage so glass windows stay
    /// crisp with zero color fringing.
    pub fn font_weight(&mut self, px: i32, weight: i32) -> HFONT {
        let f = unsafe {
            CreateFontW(
                -px,
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                Default::default(),
                Default::default(),
                FONT_QUALITY(CLEARTYPE_NATURAL_QUALITY as u8),
                0,
                w!("Microsoft YaHei UI"),
            )
        };
        FONT_SPECS.with(|m| {
            m.borrow_mut().insert(f.0 as isize, FontSpec { px: px.max(1), weight });
        });
        self.fonts.push(f);
        f
    }

    /// Medium-weight (`FW_MEDIUM = 500`) Microsoft YaHei UI font `px` pixels high.
    pub fn font_medium(&mut self, px: i32) -> HFONT {
        self.font_weight(px, 500)
    }

    pub fn fill(&self, r: &RECT, color: COLORREF) {
        if self.glass {
            self.fill_alpha(r, color, 1.0);
            return;
        }
        unsafe {
            let b = CreateSolidBrush(color);
            FillRect(self.dc, r, b);
            let _ = DeleteObject(HGDIOBJ(b.0));
        }
    }

    /// Fills `r` with `(color, alpha)`, preserving premultiplied alpha in glass mode.
    pub fn fill_alpha(&self, r: &RECT, color: COLORREF, alpha: f32) {
        if self.bits.is_null() {
            if alpha > 0.5 {
                unsafe {
                    let b = CreateSolidBrush(color);
                    FillRect(self.dc, r, b);
                    let _ = DeleteObject(HGDIOBJ(b.0));
                }
            }
            return;
        }
        let a = alpha.clamp(0.0, 1.0);
        if a <= 0.0 {
            return;
        }
        let _ = unsafe { GdiFlush() };
        let (h, stride) = (self.size.bottom.max(1), self.stride.max(1));
        let (x0, x1) = self.clip_x_bounds(r.left, r.right);
        let (y0, y1) = (r.top.max(0), r.bottom.min(h));
        for y in y0..y1 {
            for x in x0..x1 {
                let p = unsafe { &mut *self.bits.add((y * stride + x) as usize) };
                *p = if self.glass { blend_over(*p, color, a) } else { blend(*p, color, a) };
            }
        }
    }

    /// A rounded rectangle, filled and/or with an outline `(color, width)`
    /// inside its edge.
    pub fn round(&self, r: &RECT, radius: i32, fill: Option<COLORREF>, outline: Option<(COLORREF, i32)>) {
        self.round_alpha(r, radius, fill.map(|c| (c, 1.0)), outline.map(|(c, w)| (c, 1.0, w)));
    }

    /// A rounded rectangle with explicit fill/outline opacities (0..=1).
    pub fn round_alpha(
        &self,
        r: &RECT,
        radius: i32,
        fill: Option<(COLORREF, f32)>,
        outline: Option<(COLORREF, f32, i32)>,
    ) {
        let [l, t, rr, b] = [r.left, r.top, r.right, r.bottom].map(|v| v as f32);
        self.shape_alpha([l, t, rr, b], radius as f32, fill, outline);
    }

    /// A circle covering the pixels `cx - radius ..= cx + radius`.
    pub fn circle(&self, cx: i32, cy: i32, radius: i32, fill: Option<COLORREF>, outline: Option<(COLORREF, i32)>) {
        self.circle_alpha(cx, cy, radius, fill.map(|c| (c, 1.0)), outline.map(|(c, w)| (c, 1.0, w)));
    }

    /// A circle with explicit fill/outline opacities (0..=1).
    pub fn circle_alpha(
        &self,
        cx: i32,
        cy: i32,
        radius: i32,
        fill: Option<(COLORREF, f32)>,
        outline: Option<(COLORREF, f32, i32)>,
    ) {
        let [x, y, r] = [cx, cy, radius].map(|v| v as f32);
        self.circle_alpha_at(x + 0.5, y + 0.5, r + 0.5, fill, outline);
    }

    /// Circle centered on geometric coordinates (including half-pixel centers).
    pub fn circle_alpha_at(
        &self, x: f32, y: f32, r: f32,
        fill: Option<(COLORREF, f32)>, outline: Option<(COLORREF, f32, i32)>,
    ) {
        self.shape_alpha([x - r, y - r, x + r, y + r], r, fill, outline);
    }

    /// A smooth line `width` pixels wide with round ends, through the points
    /// in turn (pixel coordinates, fractions allowed).
    pub fn lines(&self, points: &[(f32, f32)], width: f32, color: COLORREF) {
        self.lines_alpha(points, width, color, 1.0);
    }

    /// Same as `lines`, with explicit opacity (0..=1).
    pub fn lines_alpha(&self, points: &[(f32, f32)], width: f32, color: COLORREF, alpha: f32) {
        if self.bits.is_null() || points.len() < 2 || alpha <= 0.0 {
            return;
        }
        self.flush();
        self.aa_polyline(points, width, color, alpha);
    }

    /// Flushes pending GDI draws once before a batch of direct pixel-buffer icon primitives.
    pub fn flush(&self) {
        unsafe {
            let _ = GdiFlush();
        }
    }

    #[inline(always)]
    fn blend_px(&self, p: &mut u32, color: COLORREF, a: f32) {
        *p = if self.glass { blend_over(*p, color, a) } else { blend(*p, color, a) };
    }

    /// Anti-aliased single line segment with round caps (zero Vec allocation).
    pub fn aa_segment(&self, a: (f32, f32), b: (f32, f32), width: f32, color: COLORREF, alpha: f32) {
        if self.bits.is_null() || width <= 0.0 || alpha <= 0.0 {
            return;
        }
        let alpha = alpha.clamp(0.0, 1.0);
        let (h, stride) = (self.size.bottom.max(1), self.stride.max(1));
        let half = width * 0.5;
        let pad = half + 1.0;
        let (x0, x1) = self.clip_x_bounds((a.0.min(b.0) - pad).floor() as i32, (a.0.max(b.0) + pad).ceil() as i32);
        let y0 = (a.1.min(b.1) - pad).floor().max(0.0) as i32;
        let y1 = (a.1.max(b.1) + pad).ceil().min(h as f32) as i32;
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len_sq = dx * dx + dy * dy;
        let inv_len_sq = if len_sq > 1e-12 { 1.0 / len_sq } else { 0.0 };
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let row = unsafe { self.bits.add((y * stride) as usize) };
            for x in x0..x1 {
                let px = x as f32 + 0.5;
                let k = (((px - a.0) * dx + (py - a.1) * dy) * inv_len_sq).clamp(0.0, 1.0);
                let d = (px - a.0 - k * dx).hypot(py - a.1 - k * dy);
                let cov = (half + 0.5 - d).clamp(0.0, 1.0);
                if cov > 0.0 {
                    let p = unsafe { &mut *row.add(x as usize) };
                    self.blend_px(p, color, cov * alpha);
                }
            }
        }
    }

    /// Anti-aliased polyline with round caps and minimum-distance joint union (no double-blend).
    pub fn aa_polyline(&self, points: &[(f32, f32)], width: f32, color: COLORREF, alpha: f32) {
        if self.bits.is_null() || points.len() < 2 || width <= 0.0 || alpha <= 0.0 {
            return;
        }
        if points.len() == 2 {
            self.aa_segment(points[0], points[1], width, color, alpha);
            return;
        }
        let alpha = alpha.clamp(0.0, 1.0);
        let (h, stride) = (self.size.bottom.max(1), self.stride.max(1));
        let half = width * 0.5;
        let pad = half + 1.0;
        let (mut min_x, mut max_x) = (f32::MAX, f32::MIN);
        let (mut min_y, mut max_y) = (f32::MAX, f32::MIN);
        for &(px, py) in points {
            min_x = min_x.min(px);
            max_x = max_x.max(px);
            min_y = min_y.min(py);
            max_y = max_y.max(py);
        }
        let (x0, x1) = self.clip_x_bounds((min_x - pad).floor() as i32, (max_x + pad).ceil() as i32);
        let y0 = (min_y - pad).floor().max(0.0) as i32;
        let y1 = (max_y + pad).ceil().min(h as f32) as i32;
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let row = unsafe { self.bits.add((y * stride) as usize) };
            for x in x0..x1 {
                let px = x as f32 + 0.5;
                let mut d = f32::MAX;
                for seg in points.windows(2) {
                    let sd = segment_distance(seg[0], seg[1], px, py);
                    if sd < d {
                        d = sd;
                    }
                }
                let cov = (half + 0.5 - d).clamp(0.0, 1.0);
                if cov > 0.0 {
                    let p = unsafe { &mut *row.add(x as usize) };
                    self.blend_px(p, color, cov * alpha);
                }
            }
        }
    }

    /// Anti-aliased filled simple polygon with optional SDF outward `expand` (pixels).
    pub fn aa_polygon_fill(&self, points: &[(f32, f32)], expand: f32, color: COLORREF, alpha: f32) {
        if self.bits.is_null() || points.len() < 3 || alpha <= 0.0 {
            return;
        }
        self.flush();
        let alpha = alpha.clamp(0.0, 1.0);
        let (h, stride) = (self.size.bottom.max(1), self.stride.max(1));
        let pad = expand.max(0.0) + 1.0;
        let (mut min_x, mut max_x) = (f32::MAX, f32::MIN);
        let (mut min_y, mut max_y) = (f32::MAX, f32::MIN);
        for &(px, py) in points {
            min_x = min_x.min(px);
            max_x = max_x.max(px);
            min_y = min_y.min(py);
            max_y = max_y.max(py);
        }
        let (x0, x1) = self.clip_x_bounds((min_x - pad).floor() as i32, (max_x + pad).ceil() as i32);
        let y0 = (min_y - pad).floor().max(0.0) as i32;
        let y1 = (max_y + pad).ceil().min(h as f32) as i32;
        let n = points.len();
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let row = unsafe { self.bits.add((y * stride) as usize) };
            for x in x0..x1 {
                let px = x as f32 + 0.5;
                let mut d = f32::MAX;
                let mut inside = false;
                for i in 0..n {
                    let a = points[i];
                    let b = points[(i + 1) % n];
                    d = d.min(segment_distance(a, b, px, py));
                    if ((a.1 > py) != (b.1 > py)) && (px < (b.0 - a.0) * (py - a.1) / (b.1 - a.1) + a.0) {
                        inside = !inside;
                    }
                }
                let sd = if inside { -d } else { d } - expand;
                let cov = (0.5 - sd).clamp(0.0, 1.0);
                if cov > 0.0 {
                    let p = unsafe { &mut *row.add(x as usize) };
                    self.blend_px(p, color, cov * alpha);
                }
            }
        }
    }

    /// Anti-aliased filled disc at fractional center/radius.
    pub fn aa_disc(&self, cx: f32, cy: f32, radius: f32, color: COLORREF, alpha: f32) {
        if self.bits.is_null() || radius <= 0.0 || alpha <= 0.0 {
            return;
        }
        let alpha = alpha.clamp(0.0, 1.0);
        let (h, stride) = (self.size.bottom.max(1), self.stride.max(1));
        let pad = radius + 1.0;
        let (x0, x1) = self.clip_x_bounds((cx - pad).floor() as i32, (cx + pad).ceil() as i32);
        let y0 = (cy - pad).floor().max(0.0) as i32;
        let y1 = (cy + pad).ceil().min(h as f32) as i32;
        for y in y0..y1 {
            let dy = y as f32 + 0.5 - cy;
            let row = unsafe { self.bits.add((y * stride) as usize) };
            for x in x0..x1 {
                let dx = x as f32 + 0.5 - cx;
                let d = dx.hypot(dy);
                let cov = (radius + 0.5 - d).clamp(0.0, 1.0);
                if cov > 0.0 {
                    let p = unsafe { &mut *row.add(x as usize) };
                    self.blend_px(p, color, cov * alpha);
                }
            }
        }
    }

    /// Anti-aliased circle stroke ring at fractional center, radius, and stroke width.
    pub fn aa_circle_ring(&self, cx: f32, cy: f32, radius: f32, width: f32, color: COLORREF, alpha: f32) {
        if self.bits.is_null() || radius <= 0.0 || width <= 0.0 || alpha <= 0.0 {
            return;
        }
        let alpha = alpha.clamp(0.0, 1.0);
        let (h, stride) = (self.size.bottom.max(1), self.stride.max(1));
        let half = width * 0.5;
        let pad = radius + half + 1.0;
        let (x0, x1) = self.clip_x_bounds((cx - pad).floor() as i32, (cx + pad).ceil() as i32);
        let y0 = (cy - pad).floor().max(0.0) as i32;
        let y1 = (cy + pad).ceil().min(h as f32) as i32;
        for y in y0..y1 {
            let dy = y as f32 + 0.5 - cy;
            let row = unsafe { self.bits.add((y * stride) as usize) };
            for x in x0..x1 {
                let dx = x as f32 + 0.5 - cx;
                let d = (dx.hypot(dy) - radius).abs();
                let cov = (half + 0.5 - d).clamp(0.0, 1.0);
                if cov > 0.0 {
                    let p = unsafe { &mut *row.add(x as usize) };
                    self.blend_px(p, color, cov * alpha);
                }
            }
        }
    }

    /// Anti-aliased circular arc stroke from `start_rad` by signed `sweep_rad` with round caps.
    #[allow(clippy::too_many_arguments)]
    pub fn aa_arc(
        &self,
        cx: f32,
        cy: f32,
        radius: f32,
        start_rad: f32,
        sweep_rad: f32,
        width: f32,
        color: COLORREF,
        alpha: f32,
    ) {
        if self.bits.is_null() || radius <= 0.0 || width <= 0.0 || alpha <= 0.0 {
            return;
        }
        let abs_sweep = sweep_rad.abs();
        if abs_sweep >= std::f32::consts::TAU - 1e-4 {
            self.aa_circle_ring(cx, cy, radius, width, color, alpha);
            return;
        }
        if abs_sweep < 1e-5 {
            let (sy, sx) = start_rad.sin_cos();
            self.aa_disc(cx + radius * sx, cy + radius * sy, width * 0.5, color, alpha);
            return;
        }
        let alpha = alpha.clamp(0.0, 1.0);
        let (h, stride) = (self.size.bottom.max(1), self.stride.max(1));
        let half = width * 0.5;
        let pad = radius + half + 1.0;
        let (x0, x1) = self.clip_x_bounds((cx - pad).floor() as i32, (cx + pad).ceil() as i32);
        let y0 = (cy - pad).floor().max(0.0) as i32;
        let y1 = (cy + pad).ceil().min(h as f32) as i32;
        let mid = start_rad + sweep_rad * 0.5;
        let (sm, cm) = mid.sin_cos();
        let (sa, ca) = (abs_sweep * 0.5).sin_cos();
        let (ex, ey) = (radius * ca, radius * sa);
        for y in y0..y1 {
            let dy = y as f32 + 0.5 - cy;
            let row = unsafe { self.bits.add((y * stride) as usize) };
            for x in x0..x1 {
                let dx = x as f32 + 0.5 - cx;
                let rx = dx * cm + dy * sm;
                let ry = (-dx * sm + dy * cm).abs();
                let d = if rx * sa >= ry * ca {
                    (rx.hypot(ry) - radius).abs()
                } else {
                    (rx - ex).hypot(ry - ey)
                };
                let cov = (half + 0.5 - d).clamp(0.0, 1.0);
                if cov > 0.0 {
                    let p = unsafe { &mut *row.add(x as usize) };
                    self.blend_px(p, color, cov * alpha);
                }
            }
        }
    }

    /// Anti-aliased rounded-rectangle outline at fractional bounds, corner radius, and stroke width.
    pub fn aa_round_rect_stroke(
        &self,
        bounds: [f32; 4],
        radius: f32,
        width: f32,
        color: COLORREF,
        alpha: f32,
    ) {
        if self.bits.is_null() || width <= 0.0 || alpha <= 0.0 {
            return;
        }
        let [l, t, r, b] = bounds;
        let (hw, hh) = ((r - l) * 0.5, (b - t) * 0.5);
        if hw <= 0.0 || hh <= 0.0 {
            return;
        }
        let alpha = alpha.clamp(0.0, 1.0);
        let (h, stride) = (self.size.bottom.max(1), self.stride.max(1));
        let rad = radius.clamp(0.0, hw.min(hh));
        let (cx, cy) = ((l + r) * 0.5, (t + b) * 0.5);
        let (bx, by) = (hw - rad, hh - rad);
        let half = width * 0.5;
        let pad = half + 1.0;
        let (x0, x1) = self.clip_x_bounds((l - pad).floor() as i32, (r + pad).ceil() as i32);
        let y0 = (t - pad).floor().max(0.0) as i32;
        let y1 = (b + pad).ceil().min(h as f32) as i32;
        for y in y0..y1 {
            let qy = (y as f32 + 0.5 - cy).abs() - by;
            let row = unsafe { self.bits.add((y * stride) as usize) };
            for x in x0..x1 {
                let qx = (x as f32 + 0.5 - cx).abs() - bx;
                let sdf = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - rad;
                let cov = (half + 0.5 - sdf.abs()).clamp(0.0, 1.0);
                if cov > 0.0 {
                    let p = unsafe { &mut *row.add(x as usize) };
                    self.blend_px(p, color, cov * alpha);
                }
            }
        }
    }

    /// Anti-aliased filled rounded rectangle at fractional bounds and corner radius.
    pub fn aa_round_rect_fill(
        &self,
        bounds: [f32; 4],
        radius: f32,
        color: COLORREF,
        alpha: f32,
    ) {
        if self.bits.is_null() || alpha <= 0.0 {
            return;
        }
        let [l, t, r, b] = bounds;
        if r <= l || b <= t {
            return;
        }
        let alpha = alpha.clamp(0.0, 1.0);
        let (h, stride) = (self.size.bottom.max(1), self.stride.max(1));
        let (x0, x1) = self.clip_x_bounds((l - 1.0).floor() as i32, (r + 1.0).ceil() as i32);
        let y0 = (t - 1.0).floor().max(0.0) as i32;
        let y1 = (b + 1.0).ceil().min(h as f32) as i32;
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let row = unsafe { self.bits.add((y * stride) as usize) };
            for x in x0..x1 {
                let cov = coverage(bounds, radius, x as f32 + 0.5, py);
                if cov > 0.0 {
                    let p = unsafe { &mut *row.add(x as usize) };
                    self.blend_px(p, color, cov * alpha);
                }
            }
        }
    }

    /// Quadratic Bezier curve stroke with SDF round caps (stack-sampled, zero heap allocation).
    pub fn aa_quad(
        &self,
        p0: (f32, f32),
        p1: (f32, f32),
        p2: (f32, f32),
        width: f32,
        color: COLORREF,
        alpha: f32,
    ) {
        if self.bits.is_null() || width <= 0.0 || alpha <= 0.0 {
            return;
        }
        const STEPS: usize = 16;
        let mut pts = [(0.0f32, 0.0f32); STEPS + 1];
        for (i, slot) in pts.iter_mut().enumerate() {
            let t = i as f32 / STEPS as f32;
            let u = 1.0 - t;
            let x = u * u * p0.0 + 2.0 * u * t * p1.0 + t * t * p2.0;
            let y = u * u * p0.1 + 2.0 * u * t * p1.1 + t * t * p2.1;
            *slot = (x, y);
        }
        self.aa_polyline(&pts, width, color, alpha);
    }

    /// Blends a rounded rectangle (`[left, top, right, bottom]` in pixels)
    /// into the back buffer, its edge smoothed over one pixel.
    fn shape_alpha(
        &self,
        [l, t, r, b]: [f32; 4],
        radius: f32,
        fill: Option<(COLORREF, f32)>,
        outline: Option<(COLORREF, f32, i32)>,
    ) {
        if self.bits.is_null() {
            self.gdi_shape(
                [l, t, r, b].map(|v| v as i32),
                radius as i32,
                fill.map(|(c, _)| c),
                outline.map(|(c, _, w)| (c, w)),
            );
            return;
        }
        // Let GDI finish what it has drawn so far before writing pixels.
        let _ = unsafe { GdiFlush() };
        let (h, stride) = (self.size.bottom.max(1), self.stride.max(1));
        let (x0, x1) = self.clip_x_bounds(l.floor() as i32, r.ceil() as i32);
        let (y0, y1) = ((t.floor() as i32).max(0), (b.ceil() as i32).min(h));
        for y in y0..y1 {
            for x in x0..x1 {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let outer = coverage([l, t, r, b], radius, px, py);
                if outer <= 0.0 {
                    continue;
                }
                // Safety: x and y are inside the buffer, which is w x h with row pitch `stride`.
                let p = unsafe { &mut *self.bits.add((y * stride + x) as usize) };
                if let Some((c, fa)) = fill {
                    let a = outer * fa.clamp(0.0, 1.0);
                    if a > 0.0 {
                        *p = if self.glass { blend_over(*p, c, a) } else { blend(*p, c, a) };
                    }
                }
                if let Some((c, oa, width)) = outline {
                    let s = width as f32;
                    let inner = coverage([l + s, t + s, r - s, b - s], (radius - s).max(0.0), px, py);
                    let a = (outer - inner).max(0.0) * oa.clamp(0.0, 1.0);
                    if a > 0.0 {
                        *p = if self.glass { blend_over(*p, c, a) } else { blend(*p, c, a) };
                    }
                }
            }
        }
    }

    /// The same with GDI's own (jagged) rounded rectangle, for a back buffer
    /// without pixel access.
    fn gdi_shape(&self, [l, t, r, b]: [i32; 4], radius: i32, fill: Option<COLORREF>, outline: Option<(COLORREF, i32)>) {
        unsafe {
            let brush = fill.map(|c| CreateSolidBrush(c));
            let pen = outline.map(|(c, w)| CreatePen(PS_INSIDEFRAME, w, c));
            let ob = SelectObject(self.dc, brush.map_or(GetStockObject(NULL_BRUSH), |b| HGDIOBJ(b.0)));
            let op = SelectObject(self.dc, pen.map_or(GetStockObject(NULL_PEN), |p| HGDIOBJ(p.0)));
            let _ = RoundRect(self.dc, l, t, r, b, radius * 2, radius * 2);
            SelectObject(self.dc, ob);
            SelectObject(self.dc, op);
            if let Some(b) = brush {
                let _ = DeleteObject(HGDIOBJ(b.0));
            }
            if let Some(p) = pen {
                let _ = DeleteObject(HGDIOBJ(p.0));
            }
        }
    }

    /// One line in `r`, vertically centred; `center` for horizontally too.
    pub fn text(&self, r: &RECT, s: &str, font: HFONT, color: COLORREF, center: bool) {
        if self.glass || !self.bits.is_null() {
            self.text_alpha(r, s, font, color, 1.0, center);
            return;
        }
        unsafe {
            let old = SelectObject(self.dc, HGDIOBJ(font.0));
            SetTextColor(self.dc, color);
            let mut buf: Vec<u16> = s.encode_utf16().collect();
            let mut r = *r;
            let h = if center { DT_CENTER } else { DT_LEFT };
            DrawTextW(self.dc, &mut buf, &mut r, h | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
            SelectObject(self.dc, old);
        }
    }

    /// Draws one line of anti-aliased text with DirectWrite grayscale coverage
    /// (zero color fringing, subpixel positioning) and premultiplied alpha
    /// compositing in glass mode. Falls back to GDI `DrawTextW` if DirectWrite
    /// is unavailable.
    pub fn text_alpha(&self, r: &RECT, s: &str, font: HFONT, color: COLORREF, alpha: f32, center: bool) {
        if s.is_empty() || alpha <= 0.0 {
            return;
        }
        if self.bits.is_null() {
            unsafe {
                let old = SelectObject(self.dc, HGDIOBJ(font.0));
                SetTextColor(self.dc, color);
                let mut buf: Vec<u16> = s.encode_utf16().collect();
                let mut r = *r;
                let h = if center { DT_CENTER } else { DT_LEFT };
                DrawTextW(self.dc, &mut buf, &mut r, h | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
                SelectObject(self.dc, old);
            }
            return;
        }
        let h = self.size.bottom.max(1);
        let (x0, x1) = self.clip_x_bounds(r.left, r.right);
        let (y0, y1) = (r.top.max(0), r.bottom.min(h));
        let (rw, rh) = (x1 - x0, y1 - y0);
        if rw <= 0 || rh <= 0 {
            return;
        }
        let alpha = alpha.clamp(0.0, 1.0);
        let stride = self.stride.max(1);

        let spec = FONT_SPECS.with(|m| m.borrow().get(&(font.0 as isize)).copied());
        if let Some(spec) = spec {
            let weight = dw_weight(spec.weight, self.glass);
            let _ = unsafe { GdiFlush() };
            if with_dwrite(|dw| {
                dw.draw_text(
                    self.bits,
                    stride,
                    r,
                    (x0, y0, x1, y1),
                    s,
                    spec.px,
                    weight,
                    color,
                    alpha,
                    center,
                    self.glass,
                )
            }) == Some(true)
            {
                return;
            }
        }

        let mut guard = self.scratch.borrow_mut();
        let need_new = guard.as_ref().is_none_or(|sc| sc.w < rw || sc.h < rh);
        if need_new {
            let (nw, nh) = match guard.as_ref() {
                Some(sc) => (sc.w.max(rw), sc.h.max(rh)),
                None => (rw.max(256), rh.max(48)),
            };
            *guard = Scratch::new(nw, nh);
        }
        let Some(sc) = guard.as_mut() else {
            return;
        };
        unsafe {
            for y in 0..rh {
                ptr::write_bytes(sc.bits.add((y * sc.w) as usize), 0, rw as usize);
            }
            let old = SelectObject(sc.dc, HGDIOBJ(font.0));
            SetTextColor(sc.dc, COLORREF(0x00ff_ffff));
            let mut buf: Vec<u16> = s.encode_utf16().collect();
            let mut local = RECT { left: r.left - x0, top: r.top - y0, right: r.right - x0, bottom: r.bottom - y0 };
            let align = if center { DT_CENTER } else { DT_LEFT };
            DrawTextW(sc.dc, &mut buf, &mut local, align | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
            SelectObject(sc.dc, old);
            let _ = GdiFlush();
            gamma_lut(&mut sc.lut_gamma_key, &mut sc.lut, color);
            let lut = &sc.lut;
            for y in 0..rh {
                let srow = sc.bits.add((y * sc.w) as usize);
                let drow = self.bits.add(((y0 + y) * stride + x0) as usize);
                for x in 0..rw {
                    let g = ((*srow.add(x as usize) >> 8) & 0xff) as usize;
                    if g != 0 {
                        let a = lut[g] * alpha;
                        if a > 0.0 {
                            let d = &mut *drow.add(x as usize);
                            *d = if self.glass { blend_over(*d, color, a) } else { blend(*d, color, a) };
                        }
                    }
                }
            }
        }
    }
}

/// CSS `ease-out`: cubic-bezier(0, 0, .58, 1).
pub fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let curve = |u: f32, p1: f32, p2: f32| {
        3.0 * (1.0 - u) * (1.0 - u) * u * p1 + 3.0 * (1.0 - u) * u * u * p2 + u * u * u
    };
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..20 {
        let mid = (lo + hi) / 2.0;
        if curve(mid, 0.0, 0.58) < t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    curve((lo + hi) / 2.0, 0.0, 1.0)
}

/// Error function (Abramowitz & Stegun 7.1.26, within 2e-7) for Gaussian blur falloff.
fn erf(x: f32) -> f32 {
    let (s, x) = (x.signum(), x.abs());
    let t = 1.0 / (1.0 + 0.327_591_1 * x);
    let poly = ((((1.061_405_4 * t - 1.453_152) * t + 1.421_413_7) * t - 0.284_496_74) * t + 0.254_829_6) * t;
    s * (1.0 - poly * (-x * x).exp())
}

fn blurred(v: f32, a: f32, b: f32, sigma: f32) -> f32 {
    let k = 1.0 / (sigma * std::f32::consts::SQRT_2);
    0.5 * (erf((v - a) * k) - erf((v - b) * k))
}

impl Canvas {
    /// Composites a solid rounded card, a 1px hairline border, and a Gaussian drop shadow
    /// into a `WS_EX_LAYERED` window.
    #[allow(clippy::too_many_arguments)]
    pub fn present_card_layered(
        &self,
        hwnd: HWND,
        at: (i32, i32),
        card: [f32; 4],
        radius: f32,
        k: f32,
        edge: ([f32; 3], f32),
        shadow: (f32, f32, f32),
        opacity: f32,
    ) {
        let (w, h) = (self.size.right.max(1), self.size.bottom.max(1));
        let outer = [card[0] - k, card[1] - k, card[2] + k, card[3] + k];
        let (r_in, r_out) = (radius * k, (radius + 1.0) * k);
        let (shadow_a, down, blur) = shadow;
        let sigma = blur / 2.0 * k;
        let (sl, sr) = (card[0] + 12.0 * k, card[2] - 12.0 * k);
        let (st, sb) = (card[1] + (12.0 + down) * k, card[3] + (down - 12.0) * k);
        let fx: Vec<f32> = (0..w).map(|x| blurred(x as f32 + 0.5, sl, sr, sigma)).collect();
        let fy: Vec<f32> = (0..h).map(|y| blurred(y as f32 + 0.5, st, sb, sigma)).collect();
        let (edge_col, edge_a) = edge;
        self.present_layered_with(hwnd, at.0, at.1, |x, y, rgb| {
            let inside = coverage(card, r_in, x, y);
            let ring = (coverage(outer, r_out, x, y) - inside).max(0.0) * edge_a;
            let sh = shadow_a * fx[x as usize] * fy[y as usize];
            let col: [f32; 3] = std::array::from_fn(|i| (rgb[i] * inside + edge_col[i] * ring * (1.0 - inside)) * opacity);
            let a = inside + (ring + sh * (1.0 - ring)) * (1.0 - inside);
            (col, a * opacity)
        });
    }
}

/// How much of the pixel centred at (x, y) a rounded rectangle covers, 0..=1.
pub fn coverage([l, t, r, b]: [f32; 4], radius: f32, x: f32, y: f32) -> f32 {
    let (hw, hh) = ((r - l) / 2.0, (b - t) / 2.0);
    if hw <= 0.0 || hh <= 0.0 {
        return 0.0;
    }
    let radius = radius.clamp(0.0, hw.min(hh));
    let qx = (x - (l + r) / 2.0).abs() - (hw - radius);
    let qy = (y - (t + b) / 2.0).abs() - (hh - radius);
    let distance = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius;
    (0.5 - distance).clamp(0.0, 1.0)
}

fn segment_distance((ax, ay): (f32, f32), (bx, by): (f32, f32), x: f32, y: f32) -> f32 {
    let (dx, dy) = (bx - ax, by - ay);
    let len = dx * dx + dy * dy;
    let k = if len > 0.0 { (((x - ax) * dx + (y - ay) * dy) / len).clamp(0.0, 1.0) } else { 0.0 };
    (x - ax - k * dx).hypot(y - ay - k * dy)
}

fn premul_pixel(color: COLORREF, alpha: f32) -> u32 {
    let a = alpha.clamp(0.0, 1.0);
    let a255 = (a * 255.0).round();
    let c = color.0;
    let sr = (c & 0xff) as f32;
    let sg = ((c >> 8) & 0xff) as f32;
    let sb = ((c >> 16) & 0xff) as f32;
    let ch = |v: f32| (v * a).clamp(0.0, a255).round() as u32;
    ((a255 as u32) << 24) | (ch(sr) << 16) | (ch(sg) << 8) | ch(sb)
}

/// Premultiplied Porter-Duff SOURCE_OVER: `(color, a)` over premultiplied `dst` (0xAARRGGBB).
fn blend_over(dst: u32, color: COLORREF, a: f32) -> u32 {
    let sa = a.clamp(0.0, 1.0);
    let inv = 1.0 - sa;
    let da = ((dst >> 24) & 0xff) as f32 / 255.0;
    let dr = ((dst >> 16) & 0xff) as f32;
    let dg = ((dst >> 8) & 0xff) as f32;
    let db = (dst & 0xff) as f32;
    let c = color.0;
    let sr = (c & 0xff) as f32;
    let sg = ((c >> 8) & 0xff) as f32;
    let sb = ((c >> 16) & 0xff) as f32;
    let oa = (sa + da * inv).clamp(0.0, 1.0);
    let oa255 = (oa * 255.0).round();
    let ch = |s: f32, d: f32| (s * sa + d * inv).clamp(0.0, oa255).round() as u32;
    ((oa255 as u32) << 24) | (ch(sr, dr) << 16) | (ch(sg, dg) << 8) | ch(sb, db)
}

/// `color` over the buffer pixel `dst` (0x00RRGGBB) with opacity `a`.
fn blend(dst: u32, color: COLORREF, a: f32) -> u32 {
    let c = color.0;
    let src = [c & 0xff, (c >> 8) & 0xff, (c >> 16) & 0xff];
    let old = [(dst >> 16) & 0xff, (dst >> 8) & 0xff, dst & 0xff];
    let mix = |s: u32, d: u32| (d as f32 + (s as f32 - d as f32) * a).round() as u32;
    (mix(src[0], old[0]) << 16) | (mix(src[1], old[1]) << 8) | mix(src[2], old[2])
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            let s = self.size;
            if let Some((_, _, win)) = &self.paint {
                let _ = GdiFlush();
                let _ = BitBlt(*win, 0, 0, s.right, s.bottom, Some(self.dc), 0, 0, SRCCOPY);
            }
            SelectObject(self.dc, self.old_bmp);
            let _ = DeleteObject(self.bmp);
            let _ = DeleteDC(self.dc);
            if !self.fonts.is_empty() {
                FONT_SPECS.with(|m| {
                    let mut map = m.borrow_mut();
                    for f in self.fonts.drain(..) {
                        map.remove(&(f.0 as isize));
                        let _ = DeleteObject(HGDIOBJ(f.0));
                    }
                });
            }
            if let Some((hwnd, ps, _)) = &self.paint {
                let _ = EndPaint(*hwnd, ps);
            }
        }
    }
}

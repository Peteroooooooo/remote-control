//! macOS viewer: H.264 / HEVC decoding with VideoToolbox. The host sends
//! Annex B with the parameter sets in front of key frames; a new set starts a
//! new decompression session. Pictures come out as BGRA IOSurfaces, which
//! the window shows as they are.

use std::{ffi::c_void, sync::Mutex};

use anyhow::{Result, bail};

use crate::{macmedia::*, mf};

/// A decoded picture (a retained `CVPixelBuffer`, IOSurface-backed BGRA).
pub struct Picture(pub Cf);

impl Picture {
    pub fn pixel_buffer(&self) -> CVPixelBufferRef {
        self.0.ptr() as CVPixelBufferRef
    }
}

struct Slot {
    out: Mutex<Option<Result<Cf, OSStatus>>>,
}

unsafe extern "C" fn on_picture(
    refcon: *mut c_void,
    _frame: *mut c_void,
    status: OSStatus,
    _flags: u32,
    image: CVPixelBufferRef,
    _pts: CMTime,
    _duration: CMTime,
) {
    let slot = unsafe { &*(refcon as *const Slot) };
    let r = if status != 0 || image.is_null() { Err(status) } else { Ok(Cf::retain(image as CFTypeRef)) };
    *slot.out.lock().unwrap() = Some(r);
}

struct Session {
    session: VTDecompressionSessionRef,
    format: Cf,
    slot: *mut Slot,
    hevc: bool,
    params: Vec<Vec<u8>>,
}

impl Drop for Session {
    fn drop(&mut self) {
        unsafe {
            VTDecompressionSessionWaitForAsynchronousFrames(self.session);
            VTDecompressionSessionInvalidate(self.session);
            CFRelease(self.session as CFTypeRef);
            drop(Box::from_raw(self.slot));
        }
    }
}

#[derive(Default)]
pub struct Decoder {
    s: Option<Session>,
}

unsafe impl Send for Decoder {}

fn is_param_set(t: u8, hevc: bool) -> bool {
    if hevc { matches!(t, 32..=34) } else { matches!(t, 7 | 8) }
}

/// Access unit delimiters and filler: nothing to decode.
fn skip(t: u8, hevc: bool) -> bool {
    if hevc { matches!(t, 35 | 38) } else { matches!(t, 9 | 12) }
}

impl Session {
    fn new(params: Vec<Vec<u8>>, hevc: bool) -> Result<Session> {
        let ptrs: Vec<*const u8> = params.iter().map(|p| p.as_ptr()).collect();
        let sizes: Vec<usize> = params.iter().map(|p| p.len()).collect();
        let mut fmt: CMFormatDescriptionRef = std::ptr::null_mut();
        let st = unsafe {
            if hevc {
                CMVideoFormatDescriptionCreateFromHEVCParameterSets(
                    std::ptr::null(),
                    params.len(),
                    ptrs.as_ptr(),
                    sizes.as_ptr(),
                    4,
                    std::ptr::null(),
                    &mut fmt,
                )
            } else {
                CMVideoFormatDescriptionCreateFromH264ParameterSets(std::ptr::null(), params.len(), ptrs.as_ptr(), sizes.as_ptr(), 4, &mut fmt)
            }
        };
        if st != 0 || fmt.is_null() {
            bail!("the stream's parameter sets were not accepted ({st})");
        }
        let format = Cf(fmt as CFTypeRef);
        let attrs = Dict::new();
        let pf = cf_i32(kCVPixelFormatType_32BGRA as i32);
        let io = Dict::new();
        unsafe {
            attrs.set(kCVPixelBufferPixelFormatTypeKey, pf.ptr());
            attrs.set(kCVPixelBufferIOSurfacePropertiesKey, io.ptr());
            attrs.set(kCVPixelBufferMetalCompatibilityKey, cf_bool(true));
        }
        let slot = Box::into_raw(Box::new(Slot { out: Mutex::new(None) }));
        let cb = VTDecompressionOutputCallbackRecord { callback: on_picture, refcon: slot as *mut c_void };
        let mut session: VTDecompressionSessionRef = std::ptr::null_mut();
        let st = unsafe {
            VTDecompressionSessionCreate(std::ptr::null(), fmt, std::ptr::null(), attrs.ptr(), &cb, &mut session)
        };
        if st != 0 || session.is_null() {
            drop(unsafe { Box::from_raw(slot) });
            bail!("VideoToolbox could not start decoding {} ({st})", if hevc { "HEVC" } else { "H.264" });
        }
        unsafe { VTSessionSetProperty(session, kVTDecompressionPropertyKey_RealTime, cf_bool(true)) };
        let dims = unsafe { CMVideoFormatDescriptionGetDimensions(fmt) };
        crate::log!("decoding {}x{} {} with VideoToolbox", dims.width, dims.height, if hevc { "HEVC" } else { "H.264" });
        Ok(Session { session, format, slot, hevc, params })
    }
}

impl Decoder {
    /// One frame (Annex B). `Ok(None)`: nothing to show yet (no key frame
    /// seen, or the decoder held it back): ask the host for a key frame.
    pub fn decode(&mut self, data: &[u8], hevc: bool, key: bool) -> Result<Option<Picture>> {
        let codec = if hevc { mf::Codec::Hevc } else { mf::Codec::H264 };
        let mut params = Vec::new();
        let mut avcc = Vec::with_capacity(data.len() + 16);
        for nal in mf::nal_units(data) {
            if nal.is_empty() {
                continue;
            }
            let t = codec.nal_type(nal[0]);
            if is_param_set(t, hevc) {
                params.push(nal.to_vec());
            } else if !skip(t, hevc) {
                avcc.extend_from_slice(&(nal.len() as u32).to_be_bytes());
                avcc.extend_from_slice(nal);
            }
        }
        if !params.is_empty() && self.s.as_ref().is_none_or(|s| s.params != params || s.hevc != hevc) {
            self.s = None;
            self.s = Some(Session::new(params, hevc)?);
        }
        let Some(s) = self.s.as_ref() else {
            return Ok(None);
        };
        if s.hevc != hevc {
            self.s = None;
            return Ok(None);
        }
        if avcc.is_empty() {
            return Ok(None);
        }
        let _ = key;
        unsafe {
            let mut bb: CMBlockBufferRef = std::ptr::null_mut();
            let st = CMBlockBufferCreateWithMemoryBlock(
                std::ptr::null(),
                std::ptr::null_mut(),
                avcc.len(),
                std::ptr::null(),
                std::ptr::null(),
                0,
                avcc.len(),
                0,
                &mut bb,
            );
            if st != 0 || bb.is_null() {
                bail!("CMBlockBufferCreateWithMemoryBlock: {st}");
            }
            let bb = Cf(bb as CFTypeRef);
            let st = CMBlockBufferReplaceDataBytes(avcc.as_ptr() as *const c_void, bb.ptr() as CMBlockBufferRef, 0, avcc.len());
            if st != 0 {
                bail!("CMBlockBufferReplaceDataBytes: {st}");
            }
            let mut sb: CMSampleBufferRef = std::ptr::null_mut();
            let size = avcc.len();
            let st = CMSampleBufferCreateReady(
                std::ptr::null(),
                bb.ptr() as CMBlockBufferRef,
                s.format.ptr() as CMFormatDescriptionRef,
                1,
                0,
                std::ptr::null(),
                1,
                &size,
                &mut sb,
            );
            if st != 0 || sb.is_null() {
                bail!("CMSampleBufferCreateReady: {st}");
            }
            let sb = Cf(sb as CFTypeRef);
            *(*s.slot).out.lock().unwrap() = None;
            let mut info = 0u32;
            // Flags 0: decode now, on this thread (one frame in, one out).
            let st = VTDecompressionSessionDecodeFrame(s.session, sb.ptr() as CMSampleBufferRef, 0, std::ptr::null_mut(), &mut info);
            if st != 0 {
                // -12909 (bad data) and the like: start again at the next key frame.
                self.s = None;
                bail!("VideoToolbox could not decode a frame ({st})");
            }
            match (*s.slot).out.lock().unwrap().take() {
                Some(Ok(pb)) => Ok(Some(Picture(pb))),
                Some(Err(st)) => {
                    self.s = None;
                    bail!("VideoToolbox could not decode a frame ({st})")
                }
                None => Ok(None),
            }
        }
    }
}

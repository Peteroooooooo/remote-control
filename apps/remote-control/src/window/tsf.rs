//! Minimal Text Services Framework (TSF) host for the viewer picture HWND.
//!
//! Enables TSF-only text input (e.g. Win11 Win+H voice typing and WeChat Voice
//! IME) without UIA or IMM32. Commits are delivered via `on_commit` only while
//! the host is active.

use std::cell::RefCell;
use std::mem::ManuallyDrop;
use std::rc::{Rc, Weak};

use windows::Win32::Foundation::{
    E_NOTIMPL, FALSE, HWND, POINT, RECT, RPC_E_CHANGED_MODE, TRUE,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize, FORMATETC, IDataObject,
};
use windows::Win32::UI::TextServices::{
    CLSID_TF_ThreadMgr, ITextStoreACP, ITextStoreACP_Impl, ITextStoreACPSink,
    ITfCompositionView, ITfContext, ITfContextOwnerCompositionSink,
    ITfContextOwnerCompositionSink_Impl, ITfDocumentMgr, ITfRange, ITfThreadMgr,
    TEXT_STORE_LOCK_FLAGS, TEXT_STORE_TEXT_CHANGE_FLAGS, TF_POPF_ALL, TS_AE_END, TS_ATTRVAL,
    TS_E_NOLOCK, TS_E_NOOBJECT,
    TS_E_SYNCHRONOUS, TS_IAS_NOQUERY, TS_IAS_QUERYONLY, TS_LF_READ, TS_LF_READWRITE, TS_LF_SYNC,
    TS_RT_PLAIN, TS_RUNINFO, TS_S_ASYNC, TS_SELECTION_ACP, TS_SELECTIONSTYLE, TS_SS_NOHIDDENTEXT,
    TS_STATUS, TS_TEXTCHANGE,
};
use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
use windows_core::{
    BOOL, Error, GUID, HRESULT, IUnknown, Interface, PCWSTR, PWSTR, Ref, Result, implement,
};

const MAX_BUF_LEN: usize = 256;
const VIEW_COOKIE: u32 = 1;

struct ThreadTsf {
    thread_mgr: ManuallyDrop<ITfThreadMgr>,
    client_id: u32,
    com_init: bool,
}

impl ThreadTsf {
    fn get_or_init() -> Option<Rc<Self>> {
        THREAD_TSF.with(|cell| {
            if let Some(existing) = cell.borrow().upgrade() {
                return Some(existing);
            }
            let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            let com_init = if hr.is_ok() {
                true
            } else if hr == RPC_E_CHANGED_MODE {
                false
            } else {
                return None;
            };
            let thread_mgr: ITfThreadMgr = match unsafe {
                CoCreateInstance(&CLSID_TF_ThreadMgr, None, CLSCTX_INPROC_SERVER)
            } {
                Ok(tm) => tm,
                Err(_) => {
                    if com_init {
                        unsafe { CoUninitialize() };
                    }
                    return None;
                }
            };
            let client_id = match unsafe { thread_mgr.Activate() } {
                Ok(id) => id,
                Err(_) => {
                    drop(thread_mgr);
                    if com_init {
                        unsafe { CoUninitialize() };
                    }
                    return None;
                }
            };
            let rc = Rc::new(Self {
                thread_mgr: ManuallyDrop::new(thread_mgr),
                client_id,
                com_init,
            });
            *cell.borrow_mut() = Rc::downgrade(&rc);
            Some(rc)
        })
    }
}

impl Drop for ThreadTsf {
    fn drop(&mut self) {
        unsafe {
            let _ = self.thread_mgr.Deactivate();
            ManuallyDrop::drop(&mut self.thread_mgr);
            if self.com_init {
                CoUninitialize();
            }
        }
    }
}

thread_local! {
    static THREAD_TSF: RefCell<Weak<ThreadTsf>> = const { RefCell::new(Weak::new()) };
}

struct StoreState {
    hwnd: HWND,
    sink: Option<ITextStoreACPSink>,
    lock_flags: u32,
    pending_lock_flags: u32,
    active: bool,
    composing: bool,
    buf: Vec<u16>,
    committed_end: usize,
    sel_start: usize,
    sel_end: usize,
}

impl StoreState {
    fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            sink: None,
            lock_flags: 0,
            pending_lock_flags: 0,
            active: false,
            composing: false,
            buf: Vec::new(),
            committed_end: 0,
            sel_start: 0,
            sel_end: 0,
        }
    }

    fn reset(&mut self) -> Option<(ITextStoreACPSink, TS_TEXTCHANGE)> {
        let old_len = self.buf.len();
        self.buf.clear();
        self.committed_end = 0;
        self.composing = false;
        self.sel_start = 0;
        self.sel_end = 0;
        if old_len > 0 {
            self.sink.clone().map(|sink| {
                (
                    sink,
                    TS_TEXTCHANGE {
                        acpStart: 0,
                        acpOldEnd: old_len as i32,
                        acpNewEnd: 0,
                    },
                )
            })
        } else {
            None
        }
    }

    fn trim_rolling(&mut self) -> Option<(ITextStoreACPSink, TS_TEXTCHANGE)> {
        if !self.composing && self.buf.len() > MAX_BUF_LEN {
            let mut drop_n = self.buf.len() - MAX_BUF_LEN;
            if drop_n < self.buf.len() && (0xDC00..=0xDFFF).contains(&self.buf[drop_n]) {
                drop_n += 1;
            }
            self.buf.drain(0..drop_n);
            self.committed_end = self.committed_end.saturating_sub(drop_n);
            self.sel_start = self.sel_start.saturating_sub(drop_n);
            self.sel_end = self.sel_end.saturating_sub(drop_n);
            return self.sink.clone().map(|sink| {
                (
                    sink,
                    TS_TEXTCHANGE {
                        acpStart: 0,
                        acpOldEnd: drop_n as i32,
                        acpNewEnd: 0,
                    },
                )
            });
        }
        None
    }

    fn splice_text(&mut self, s: usize, e: usize, slice: &[u16]) -> usize {
        if s < self.committed_end {
            let old_in = e.min(self.committed_end) - s;
            self.committed_end = self.committed_end - old_in + slice.len();
        }
        self.buf.splice(s..e, slice.iter().copied());
        let new_end = s + slice.len();
        self.sel_start = new_end;
        self.sel_end = new_end;
        new_end
    }

    fn clamp_range(&self, start: i32, end: i32) -> (usize, usize) {
        let len = self.buf.len();
        let s = (start.max(0) as usize).min(len);
        let e = if end < 0 { len } else { (end as usize).min(len) };
        if e < s { (s, s) } else { (s, e) }
    }
}

#[implement(ITextStoreACP, ITfContextOwnerCompositionSink)]
struct TextStore {
    state: Rc<RefCell<StoreState>>,
    on_commit: RefCell<Box<dyn FnMut(String)>>,
}

impl TextStore {
    fn flush(&self) {
        let text = {
            let mut st = self.state.borrow_mut();
            if st.composing || st.buf.len() <= st.committed_end {
                return;
            }
            let committed = if st.active {
                let s = String::from_utf16_lossy(&st.buf[st.committed_end..]);
                (!s.is_empty()).then_some(s)
            } else {
                None
            };
            st.committed_end = st.buf.len();
            committed
        };
        if let Some(text) = text {
            if let Ok(mut cb) = self.on_commit.try_borrow_mut() {
                cb(text);
            }
        }
    }
}

impl ITextStoreACP_Impl for TextStore_Impl {
    fn AdviseSink(&self, _riid: *const GUID, punk: Ref<'_, IUnknown>, _dwmask: u32) -> Result<()> {
        let sink: ITextStoreACPSink = punk.ok()?.cast()?;
        self.state.borrow_mut().sink = Some(sink);
        Ok(())
    }

    fn UnadviseSink(&self, _punk: Ref<'_, IUnknown>) -> Result<()> {
        self.state.borrow_mut().sink = None;
        Ok(())
    }

    fn RequestLock(&self, dwlockflags: u32) -> Result<HRESULT> {
        let (sink, busy) = {
            let mut st = self.state.borrow_mut();
            if st.lock_flags != 0 {
                if (dwlockflags & TS_LF_SYNC) == 0 {
                    st.pending_lock_flags |= dwlockflags;
                }
                (None, true)
            } else {
                st.lock_flags = dwlockflags;
                (st.sink.clone(), false)
            }
        };
        if busy {
            return Ok(if (dwlockflags & TS_LF_SYNC) != 0 {
                TS_E_SYNCHRONOUS
            } else {
                TS_S_ASYNC
            });
        }
        let hr = if let Some(sink) = sink {
            unsafe { sink.OnLockGranted(TEXT_STORE_LOCK_FLAGS(dwlockflags)) }
        } else {
            Ok(())
        };
        loop {
            let next = {
                let mut st = self.state.borrow_mut();
                let flags = st.pending_lock_flags;
                st.pending_lock_flags = 0;
                if flags != 0 {
                    if let Some(sink) = st.sink.clone() {
                        st.lock_flags = flags;
                        Some((flags, sink))
                    } else {
                        st.lock_flags = 0;
                        None
                    }
                } else {
                    st.lock_flags = 0;
                    None
                }
            };
            let Some((flags, sink)) = next else {
                break;
            };
            let _ = unsafe { sink.OnLockGranted(TEXT_STORE_LOCK_FLAGS(flags)) };
        }
        self.flush();
        let trim_change = self.state.borrow_mut().trim_rolling();
        if let Some((sink, change)) = trim_change {
            let _ = unsafe { sink.OnTextChange(TEXT_STORE_TEXT_CHANGE_FLAGS(0), &change) };
        }
        Ok(match hr {
            Ok(()) => HRESULT(0),
            Err(e) => e.code(),
        })
    }

    fn GetStatus(&self) -> Result<TS_STATUS> {
        Ok(TS_STATUS {
            dwDynamicFlags: 0,
            dwStaticFlags: TS_SS_NOHIDDENTEXT,
        })
    }

    fn QueryInsert(
        &self,
        acpteststart: i32,
        acptestend: i32,
        _cch: u32,
        pacpresultstart: *mut i32,
        pacpresultend: *mut i32,
    ) -> Result<()> {
        let (s, e) = self.state.borrow().clamp_range(acpteststart, acptestend);
        unsafe {
            if !pacpresultstart.is_null() {
                *pacpresultstart = s as i32;
            }
            if !pacpresultend.is_null() {
                *pacpresultend = e as i32;
            }
        }
        Ok(())
    }

    fn GetSelection(
        &self,
        ulindex: u32,
        ulcount: u32,
        pselection: *mut TS_SELECTION_ACP,
        pcfetched: *mut u32,
    ) -> Result<()> {
        let st = self.state.borrow();
        if st.lock_flags == 0 {
            return Err(Error::from_hresult(TS_E_NOLOCK));
        }
        if ulcount == 0 || pselection.is_null() || (ulindex != 0 && ulindex != u32::MAX) {
            unsafe {
                if !pcfetched.is_null() {
                    *pcfetched = 0;
                }
            }
            return Ok(());
        }
        unsafe {
            *pselection = TS_SELECTION_ACP {
                acpStart: st.sel_start as i32,
                acpEnd: st.sel_end as i32,
                style: TS_SELECTIONSTYLE {
                    ase: TS_AE_END,
                    fInterimChar: FALSE,
                },
            };
            if !pcfetched.is_null() {
                *pcfetched = 1;
            }
        }
        Ok(())
    }

    fn SetSelection(&self, ulcount: u32, pselection: *const TS_SELECTION_ACP) -> Result<()> {
        let mut st = self.state.borrow_mut();
        if (st.lock_flags & TS_LF_READWRITE.0) != TS_LF_READWRITE.0 {
            return Err(Error::from_hresult(TS_E_NOLOCK));
        }
        if ulcount > 0 && !pselection.is_null() {
            let sel = unsafe { *pselection };
            let (s, e) = st.clamp_range(sel.acpStart, sel.acpEnd);
            st.sel_start = s;
            st.sel_end = e;
        }
        Ok(())
    }

    fn GetText(
        &self,
        acpstart: i32,
        acpend: i32,
        pchplain: PWSTR,
        cchplainreq: u32,
        pcchplainret: *mut u32,
        prginfo: *mut TS_RUNINFO,
        cruninforeq: u32,
        pcruninforet: *mut u32,
        pacpnext: *mut i32,
    ) -> Result<()> {
        let st = self.state.borrow();
        if (st.lock_flags & TS_LF_READ.0) == 0 {
            return Err(Error::from_hresult(TS_E_NOLOCK));
        }
        let (s, e) = st.clamp_range(acpstart, acpend);
        let copy_len = (e - s).min(cchplainreq as usize);
        unsafe {
            if !pchplain.is_null() && copy_len > 0 {
                std::ptr::copy_nonoverlapping(st.buf[s..s + copy_len].as_ptr(), pchplain.0, copy_len);
            }
            if !pcchplainret.is_null() {
                *pcchplainret = copy_len as u32;
            }
            if !prginfo.is_null() && cruninforeq > 0 && copy_len > 0 {
                *prginfo = TS_RUNINFO {
                    uCount: copy_len as u32,
                    r#type: TS_RT_PLAIN,
                };
                if !pcruninforet.is_null() {
                    *pcruninforet = 1;
                }
            } else if !pcruninforet.is_null() {
                *pcruninforet = 0;
            }
            if !pacpnext.is_null() {
                *pacpnext = (s + copy_len) as i32;
            }
        }
        Ok(())
    }

    fn SetText(
        &self,
        _dwflags: u32,
        acpstart: i32,
        acpend: i32,
        pchtext: &PCWSTR,
        cch: u32,
    ) -> Result<TS_TEXTCHANGE> {
        let mut st = self.state.borrow_mut();
        if (st.lock_flags & TS_LF_READWRITE.0) != TS_LF_READWRITE.0 {
            return Err(Error::from_hresult(TS_E_NOLOCK));
        }
        let (s, e) = st.clamp_range(acpstart, acpend);
        let slice = if pchtext.is_null() || cch == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(pchtext.0, cch as usize) }
        };
        let new_end = st.splice_text(s, e, slice);
        Ok(TS_TEXTCHANGE {
            acpStart: s as i32,
            acpOldEnd: e as i32,
            acpNewEnd: new_end as i32,
        })
    }

    fn GetFormattedText(&self, _acpstart: i32, _acpend: i32) -> Result<IDataObject> {
        Err(Error::from_hresult(E_NOTIMPL))
    }

    fn GetEmbedded(&self, _acppos: i32, _rguidservice: *const GUID, _riid: *const GUID) -> Result<IUnknown> {
        Err(Error::from_hresult(TS_E_NOOBJECT))
    }

    fn QueryInsertEmbedded(&self, _pguidservice: *const GUID, _pformatetc: *const FORMATETC) -> Result<BOOL> {
        Ok(FALSE)
    }

    fn InsertEmbedded(
        &self,
        _dwflags: u32,
        _acpstart: i32,
        _acpend: i32,
        _pdataobject: Ref<'_, IDataObject>,
    ) -> Result<TS_TEXTCHANGE> {
        Err(Error::from_hresult(E_NOTIMPL))
    }

    fn InsertTextAtSelection(
        &self,
        dwflags: u32,
        pchtext: &PCWSTR,
        cch: u32,
        pacpstart: *mut i32,
        pacpend: *mut i32,
        pchange: *mut TS_TEXTCHANGE,
    ) -> Result<()> {
        let mut st = self.state.borrow_mut();
        if (st.lock_flags & TS_LF_READWRITE.0) != TS_LF_READWRITE.0 {
            return Err(Error::from_hresult(TS_E_NOLOCK));
        }
        let (s, e) = (st.sel_start, st.sel_end);
        if (dwflags & TS_IAS_QUERYONLY) != 0 {
            unsafe {
                if !pacpstart.is_null() {
                    *pacpstart = s as i32;
                }
                if !pacpend.is_null() {
                    *pacpend = e as i32;
                }
            }
            return Ok(());
        }
        let slice = if pchtext.is_null() || cch == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(pchtext.0, cch as usize) }
        };
        let new_end = st.splice_text(s, e, slice);
        unsafe {
            if (dwflags & TS_IAS_NOQUERY) == 0 {
                if !pacpstart.is_null() {
                    *pacpstart = s as i32;
                }
                if !pacpend.is_null() {
                    *pacpend = new_end as i32;
                }
            }
            if !pchange.is_null() {
                *pchange = TS_TEXTCHANGE {
                    acpStart: s as i32,
                    acpOldEnd: e as i32,
                    acpNewEnd: new_end as i32,
                };
            }
        }
        Ok(())
    }

    fn InsertEmbeddedAtSelection(
        &self,
        _dwflags: u32,
        _pdataobject: Ref<'_, IDataObject>,
        _pacpstart: *mut i32,
        _pacpend: *mut i32,
        _pchange: *mut TS_TEXTCHANGE,
    ) -> Result<()> {
        Err(Error::from_hresult(E_NOTIMPL))
    }

    fn RequestSupportedAttrs(&self, _dwflags: u32, _cfilterattrs: u32, _pafilterattrs: *const GUID) -> Result<()> {
        Ok(())
    }

    fn RequestAttrsAtPosition(&self, _acppos: i32, _cfilterattrs: u32, _pafilterattrs: *const GUID, _dwflags: u32) -> Result<()> {
        Ok(())
    }

    fn RequestAttrsTransitioningAtPosition(&self, _acppos: i32, _cfilterattrs: u32, _pafilterattrs: *const GUID, _dwflags: u32) -> Result<()> {
        Ok(())
    }

    fn FindNextAttrTransition(
        &self,
        _acpstart: i32,
        _acphalt: i32,
        _cfilterattrs: u32,
        _pafilterattrs: *const GUID,
        _dwflags: u32,
        pacpnext: *mut i32,
        pffound: *mut BOOL,
        plfoundoffset: *mut i32,
    ) -> Result<()> {
        unsafe {
            if !pacpnext.is_null() {
                *pacpnext = 0;
            }
            if !pffound.is_null() {
                *pffound = FALSE;
            }
            if !plfoundoffset.is_null() {
                *plfoundoffset = 0;
            }
        }
        Ok(())
    }

    fn RetrieveRequestedAttrs(&self, _ulcount: u32, _paattrvals: *mut TS_ATTRVAL, pcfetched: *mut u32) -> Result<()> {
        unsafe {
            if !pcfetched.is_null() {
                *pcfetched = 0;
            }
        }
        Ok(())
    }

    fn GetEndACP(&self) -> Result<i32> {
        Ok(self.state.borrow().buf.len() as i32)
    }

    fn GetActiveView(&self) -> Result<u32> {
        Ok(VIEW_COOKIE)
    }

    fn GetACPFromPoint(&self, _vcview: u32, _ptscreen: *const POINT, _dwflags: u32) -> Result<i32> {
        Ok(self.state.borrow().sel_end as i32)
    }

    fn GetTextExt(&self, _vcview: u32, _acpstart: i32, _acpend: i32, prc: *mut RECT, pfclipped: *mut BOOL) -> Result<()> {
        let hwnd = self.state.borrow().hwnd;
        let mut r = RECT::default();
        let _ = unsafe { GetWindowRect(hwnd, &mut r) };
        unsafe {
            if !prc.is_null() {
                *prc = RECT {
                    left: r.left + 16,
                    top: r.top + 16,
                    right: r.left + 32,
                    bottom: r.top + 36,
                };
            }
            if !pfclipped.is_null() {
                *pfclipped = FALSE;
            }
        }
        Ok(())
    }

    fn GetScreenExt(&self, _vcview: u32) -> Result<RECT> {
        let hwnd = self.state.borrow().hwnd;
        let mut r = RECT::default();
        let _ = unsafe { GetWindowRect(hwnd, &mut r) };
        Ok(r)
    }

    fn GetWnd(&self, _vcview: u32) -> Result<HWND> {
        Ok(self.state.borrow().hwnd)
    }
}

impl ITfContextOwnerCompositionSink_Impl for TextStore_Impl {
    fn OnStartComposition(&self, _pcomposition: Ref<'_, ITfCompositionView>) -> Result<BOOL> {
        self.state.borrow_mut().composing = true;
        Ok(TRUE)
    }

    fn OnUpdateComposition(
        &self,
        _pcomposition: Ref<'_, ITfCompositionView>,
        _prangenew: Ref<'_, ITfRange>,
    ) -> Result<()> {
        Ok(())
    }

    fn OnEndComposition(&self, _pcomposition: Ref<'_, ITfCompositionView>) -> Result<()> {
        self.state.borrow_mut().composing = false;
        self.flush();
        Ok(())
    }
}

pub(crate) struct TsfHost {
    doc_mgr: ITfDocumentMgr,
    state: Rc<RefCell<StoreState>>,
    hwnd: HWND,
    thread: Rc<ThreadTsf>,
}

impl TsfHost {
    pub(crate) fn new(hwnd: HWND, on_commit: Box<dyn FnMut(String)>) -> Option<Self> {
        let thread = ThreadTsf::get_or_init()?;
        let doc_mgr = unsafe { thread.thread_mgr.CreateDocumentMgr().ok()? };
        let state = Rc::new(RefCell::new(StoreState::new(hwnd)));
        let store: IUnknown = ITextStoreACP::from(TextStore {
            state: Rc::clone(&state),
            on_commit: RefCell::new(on_commit),
        })
        .into();
        let mut ctx: Option<ITfContext> = None;
        let mut edit_cookie = 0u32;
        unsafe {
            doc_mgr
                .CreateContext(thread.client_id, 0, Some(&store), &mut ctx, &mut edit_cookie)
                .ok()?;
            doc_mgr.Push(&ctx?).ok()?;
            if let Err(e) = thread.thread_mgr.AssociateFocus(hwnd, Some(&doc_mgr)) {
                if !e.code().is_ok() {
                    let _ = doc_mgr.Pop(TF_POPF_ALL);
                    return None;
                }
            }
        }
        Some(Self {
            doc_mgr,
            state,
            hwnd,
            thread,
        })
    }

    pub(crate) fn set_active(&self, active: bool) {
        if active {
            self.state.borrow_mut().active = true;
            unsafe {
                let _ = self.thread.thread_mgr.SetFocus(&self.doc_mgr);
            }
        } else {
            self.state.borrow_mut().active = false;
            unsafe {
                if self.thread.thread_mgr.GetFocus().ok().as_ref() == Some(&self.doc_mgr) {
                    let _ = self
                        .thread
                        .thread_mgr
                        .SetFocus(Option::<&ITfDocumentMgr>::None);
                }
            }
            self.reset();
        }
    }

    pub(crate) fn reset(&self) {
        let change = self.state.borrow_mut().reset();
        if let Some((sink, change)) = change {
            let _ = unsafe { sink.OnTextChange(TEXT_STORE_TEXT_CHANGE_FLAGS(0), &change) };
        }
    }
}

impl Drop for TsfHost {
    fn drop(&mut self) {
        self.state.borrow_mut().active = false;
        unsafe {
            let _ = self.doc_mgr.Pop(TF_POPF_ALL);
            let _ = self
                .thread
                .thread_mgr
                .AssociateFocus(self.hwnd, Option::<&ITfDocumentMgr>::None);
        }
    }
}

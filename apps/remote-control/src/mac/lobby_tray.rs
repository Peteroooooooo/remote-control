//! macOS: the lobby's item in the menu bar (the Windows tray icon), while it
//! runs: its menu opens the window or quits. Closing the window only hides
//! it. A second lobby started asks this one to show its window (over a
//! local socket, `pipe.rs`).

use std::{
    cell::RefCell,
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use objc2::{
    MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, NSObject},
    sel,
};
use objc2_app_kit::{NSImage, NSMenu, NSMenuItem, NSStatusBar, NSStatusItem, NSVariableStatusItemLength};
use objc2_foundation::NSString;

use crate::i18n::tr;

/// The running lobby answers "show" here.
const SHOW_PIPE: &str = "remote-control-lobby-show";

static QUITTING: AtomicBool = AtomicBool::new(false);
/// Set when `show()` is requested (including before the window exists).
static WANT_VISIBLE: AtomicBool = AtomicBool::new(false);

struct Handlers {
    shown: Box<dyn Fn() + Send + Sync>,
    quit: Box<dyn Fn() + Send + Sync>,
}

static HANDLERS: OnceLock<Handlers> = OnceLock::new();

/// What the window host does for us on the main thread.
#[derive(Clone, Copy, Debug)]
pub enum Cmd {
    Show,
    Hide,
}

static HOST: OnceLock<Box<dyn Fn(Cmd) + Send + Sync>> = OnceLock::new();

/// The window host: how to show and hide the window from any thread.
pub(crate) fn set_host(f: impl Fn(Cmd) + Send + Sync + 'static) {
    let _ = HOST.set(Box::new(f));
}

fn tell_host(c: Cmd) {
    if let Some(h) = HOST.get() {
        h(c);
    }
}

pub fn want_visible() -> bool {
    WANT_VISIBLE.load(Ordering::SeqCst)
}

/// Shows the lobby window in front, and tells the backend.
pub fn show() {
    WANT_VISIBLE.store(true, Ordering::SeqCst);
    tell_host(Cmd::Show);
    if let Some(hs) = HANDLERS.get() {
        (hs.shown)();
    }
}

/// Hides the lobby window (the menu bar item stays).
pub fn hide() {
    WANT_VISIBLE.store(false, Ordering::SeqCst);
    tell_host(Cmd::Hide);
}

/// Quits the lobby (the menu's 退出, or ⌘Q): sessions end with a reason first.
pub fn quit() {
    if QUITTING.swap(true, Ordering::SeqCst) {
        return;
    }
    tell_host(Cmd::Hide);
    match HANDLERS.get() {
        Some(hs) => (hs.quit)(),
        None => std::process::exit(0),
    }
}

/// Asks the lobby already running to show its window; false if there is none
/// or it is shutting down.
pub fn open_running() -> bool {
    crate::pipe::call(SHOW_PIPE, "show", Duration::from_millis(500)).is_ok_and(|a| a == "ok")
}

/// Answers other lobbies, and keeps the handlers for the menu bar item
/// (`install`, on the main thread, once the window host runs).
pub fn spawn(shown: impl Fn() + Send + Sync + 'static, quit: impl Fn() + Send + Sync + 'static) {
    let _ = HANDLERS.set(Handlers { shown: Box::new(shown), quit: Box::new(quit) });
    let _ = std::thread::Builder::new().name("lobby-show".into()).spawn(|| {
        let r = crate::pipe::serve(SHOW_PIPE, crate::pipe::Access::Owner, |req| {
            if req.trim() != "show" || QUITTING.load(Ordering::SeqCst) {
                return "no".into();
            }
            show();
            "ok".into()
        });
        crate::log!("lobby show socket: {r:?}");
    });
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RcLobbyTrayTarget"]
    struct Target;

    impl Target {
        #[unsafe(method(openLobby:))]
        fn open_lobby(&self, _sender: Option<&AnyObject>) {
            show();
        }

        #[unsafe(method(quitLobby:))]
        fn quit_lobby(&self, _sender: Option<&AnyObject>) {
            std::thread::spawn(quit);
        }
    }
);

impl Target {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

struct Item {
    _item: Retained<NSStatusItem>,
    _target: Retained<Target>,
}

thread_local! {
    static ITEM: RefCell<Option<Item>> = const { RefCell::new(None) };
}

/// Puts the item in the menu bar (main thread; once). Not in the preview.
pub(crate) fn install(mtm: MainThreadMarker) {
    if HANDLERS.get().is_none() || ITEM.with(|i| i.borrow().is_some()) {
        return;
    }
    let target = Target::new(mtm);
    let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
    if let Some(button) = item.button(mtm) {
        let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            &NSString::from_str("display.2"),
            Some(&NSString::from_str("Remote Control")),
        );
        match image {
            Some(img) => {
                img.setTemplate(true);
                button.setImage(Some(&img));
            }
            None => button.setTitle(&NSString::from_str("RC")),
        }
        button.setToolTip(Some(&NSString::from_str("Remote Control")));
    }
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("Remote Control"));
    let entry = |title: &str, action, key: &str| {
        let it = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(title), Some(action), &NSString::from_str(key))
        };
        unsafe { it.setTarget(Some(&target)) };
        it
    };
    menu.addItem(&entry(tr("打开 Remote Control", "Open Remote Control"), sel!(openLobby:), ""));
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    menu.addItem(&entry(tr("退出", "Quit"), sel!(quitLobby:), ""));
    item.setMenu(Some(&menu));
    ITEM.with(|i| *i.borrow_mut() = Some(Item { _item: item, _target: target }));
}

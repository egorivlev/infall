//! What Tauri has no way to for leaving and quitting (docs/specs/desktop.md, "Leaving with
//! something typed"): on macOS, being asked before the app ends, and an open question that does
//! not hold up a log-out; on Linux and Windows, a question whose safe answer is the default; on
//! each, bringing that question to the front.

/// macOS: the Dock's "Quit", and every other request to quit that does not come through the
/// app's menu, is an Apple event that ends in AppKit asking the app's delegate
/// `applicationShouldTerminate:`. tao's delegate does not have that method, and without it the
/// app is ended with nothing left to say. So it is given one.
#[cfg(target_os = "macos")]
mod asked {
    use std::ffi::{CStr, c_char, c_void};
    use std::sync::OnceLock;

    type Id = *const c_void;

    /// `NSApplicationTerminateReply`.
    const CANCEL: usize = 0;
    const NOW: usize = 1;
    /// SAFETY: `to` is an object or null, and `message` one that takes one `BOOL`.
    unsafe fn tell(to: Id, message: &CStr, yes: bool) {
        type WithBool = unsafe extern "C" fn(Id, Id, i8);
        unsafe {
            let send = std::mem::transmute::<unsafe extern "C" fn(), WithBool>(objc_msgSend);
            send(to, sel_registerName(message.as_ptr()), i8::from(yes));
        }
    }

    /// The question open over `window` (an `NSWindow`) does not keep the app from ending: by
    /// itself AppKit refuses every request to quit while there is one, a log-out's too, before
    /// anybody is asked. On the main thread.
    pub fn question_lets_end(window: *mut c_void) {
        // SAFETY: `window` is the main window's own NSWindow, on its own thread; a message to
        // null, when no question is open, does nothing.
        unsafe {
            let sheet = ask(window, c"attachedSheet");
            tell(sheet, c"setPreventsApplicationTerminationWhenModal:", false);
        }
    }

    /// Brings the app, `window` (an `NSWindow`) and the question over it to the front: from
    /// behind other apps, hidden or minimised. On the main thread.
    pub fn forward(window: *mut c_void) {
        type WithObject = unsafe extern "C" fn(Id, Id, Id);
        // SAFETY: as above; these take the sender, which may be null.
        unsafe {
            let send = std::mem::transmute::<unsafe extern "C" fn(), WithObject>(objc_msgSend);
            let to = |object, message: &CStr| {
                send(object, sel_registerName(message.as_ptr()), std::ptr::null());
            };
            let app = ask(
                objc_getClass(c"NSApplication".as_ptr()),
                c"sharedApplication",
            );
            to(app, c"unhide:");
            to(window, c"deminiaturize:");
            tell(app, c"activateIgnoringOtherApps:", true);
            to(window, c"makeKeyAndOrderFront:");
        }
    }

    /// `kAEQuitReason`: there only when the system quits everything, to log out, restart or shut
    /// down.
    const REASON: u32 = u32::from_be_bytes(*b"why?");

    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> Id;
        fn sel_registerName(name: *const c_char) -> Id;
        fn object_getClass(object: Id) -> Id;
        fn class_addMethod(
            class: Id,
            selector: Id,
            does: extern "C" fn(Id, Id, Id) -> usize,
            types: *const c_char,
        ) -> u8;
        fn objc_msgSend();
    }

    static ENDS: OnceLock<Box<dyn Fn() -> bool + Send + Sync>> = OnceLock::new();

    /// SAFETY: `to` is an object or null, and `message` one that takes nothing and returns an
    /// object.
    unsafe fn ask(to: Id, message: &CStr) -> Id {
        type Plain = unsafe extern "C" fn(Id, Id) -> Id;
        unsafe {
            let send = std::mem::transmute::<unsafe extern "C" fn(), Plain>(objc_msgSend);
            send(to, sel_registerName(message.as_ptr()))
        }
    }

    /// Whether the system itself is quitting everything.
    fn by_the_system() -> bool {
        type WithCode = unsafe extern "C" fn(Id, Id, u32) -> Id;
        // SAFETY: both methods are NSAppleEventManager's and NSAppleEventDescriptor's own, with
        // these arguments; a message to null (no event is being handled) returns null.
        unsafe {
            let class = objc_getClass(c"NSAppleEventManager".as_ptr());
            let manager = ask(class, c"sharedAppleEventManager");
            let event = ask(manager, c"currentAppleEvent");
            let send = std::mem::transmute::<unsafe extern "C" fn(), WithCode>(objc_msgSend);
            let of = |kind: &CStr| !send(event, sel_registerName(kind.as_ptr()), REASON).is_null();
            of(c"attributeDescriptorForKeyword:") || of(c"paramDescriptorForKeyword:")
        }
    }

    extern "C" fn should_terminate(_this: Id, _message: Id, _app: Id) -> usize {
        // Never in the way of logging out or shutting down.
        let ends = || by_the_system() || ENDS.get().is_none_or(|ends| ends());
        // Nothing may unwind into AppKit.
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(ends)) {
            Ok(false) => CANCEL,
            _ => NOW,
        }
    }

    /// From now on `ends` is asked whether the app may end at once; when it may not, `ends` sees
    /// to it itself. Once, on the main thread.
    pub fn asks_first(ends: impl Fn() -> bool + Send + Sync + 'static) {
        if ENDS.set(Box::new(ends)).is_err() {
            return;
        }
        type WithObject = unsafe extern "C" fn(Id, Id, Id);
        // SAFETY: NSApplication and its delegate are there, since the event loop runs. The
        // method is added to the delegate's own class with the signature AppKit calls it with
        // (`NSUInteger (id, SEL, NSApplication *)`), and not when it has one. AppKit looks at
        // what a delegate can do when it is set, so it is set again.
        unsafe {
            let class = objc_getClass(c"NSApplication".as_ptr());
            let app = ask(class, c"sharedApplication");
            let delegate = ask(app, c"delegate");
            if delegate.is_null() {
                return;
            }
            let method = sel_registerName(c"applicationShouldTerminate:".as_ptr());
            let class = object_getClass(delegate);
            class_addMethod(class, method, should_terminate, c"Q@:@".as_ptr());
            let send = std::mem::transmute::<unsafe extern "C" fn(), WithObject>(objc_msgSend);
            send(app, sel_registerName(c"setDelegate:".as_ptr()), delegate);
        }
    }
}
#[cfg(target_os = "macos")]
pub use asked::{asks_first, forward, question_lets_end};

/// Linux: a GTK dialog of the app's own. rfd's has no window it belongs to and no default
/// button, cannot be brought to the front, and gives the same answer for its second button as
/// for Esc.
#[cfg(target_os = "linux")]
mod on_gtk {
    use std::cell::RefCell;
    use std::sync::mpsc::Sender;

    use gtk::prelude::*;
    use gtk::{ButtonsType, DialogFlags, MessageDialog, MessageType, ResponseType};

    use crate::leaving::Question;
    use crate::question::goes_on_gtk;

    thread_local! {
        /// The question that is open. GTK lives on one thread.
        static OPEN: RefCell<Option<MessageDialog>> = const { RefCell::new(None) };
    }

    /// Asks `question` over `window`; `answer` hears whether to go on, or is dropped when the
    /// question goes with its window. On GTK's thread; returns at once.
    pub fn asks(
        window: Option<&gtk::ApplicationWindow>,
        question: &Question,
        answer: Sender<bool>,
    ) {
        let flags = DialogFlags::MODAL | DialogFlags::DESTROY_WITH_PARENT;
        let kind = (MessageType::Warning, ButtonsType::None);
        let dialog = MessageDialog::new(window, flags, kind.0, kind.1, &question.title);
        dialog.set_title("Infall");
        dialog.set_secondary_text(Some(&question.text));
        dialog.add_button(question.stay, ResponseType::Cancel);
        dialog.add_button(&question.go, ResponseType::Accept);
        // What Enter presses. Esc and closing it give other answers, which stay.
        dialog.set_default_response(ResponseType::Cancel);
        dialog.connect_response(move |dialog, said| {
            let _ = answer.send(goes_on_gtk(said));
            OPEN.with(|open| open.borrow_mut().take());
            // SAFETY: nothing uses the dialog after this.
            unsafe { dialog.destroy() };
        });
        OPEN.with(|open| *open.borrow_mut() = Some(dialog.clone()));
        dialog.present();
    }

    /// Brings the open question to the front, if there is one. On GTK's thread.
    pub fn forward() {
        let open = OPEN.with(|open| open.borrow().clone());
        if let Some(dialog) = open {
            dialog.present();
        }
    }
}
#[cfg(target_os = "linux")]
pub use on_gtk::{asks, forward};

/// Windows: asks `text` over the window `over` (its handle; 0 for none), with "OK" and
/// "Cancel"; whether it was "OK". "Cancel" is what Enter and Esc press.
#[cfg(windows)]
pub fn asks(over: isize, title: &str, text: &str) -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(over: isize, text: *const u16, title: *const u16, kind: u32) -> i32;
    }
    const OK_CANCEL: u32 = 0x1;
    const WARNING: u32 = 0x30;
    const SECOND_IS_DEFAULT: u32 = 0x100;
    const TO_FRONT: u32 = 0x1_0000;
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (title, text) = (wide(title), wide(text));
    let kind = OK_CANCEL | WARNING | SECOND_IS_DEFAULT | TO_FRONT;
    // SAFETY: both texts end in a NUL and outlive the call.
    let answer = unsafe { MessageBoxW(over, text.as_ptr(), title.as_ptr(), kind) };
    crate::question::goes_on_windows(answer)
}

/// Windows: brings `window` (its handle) or the question over it to the front.
#[cfg(windows)]
pub fn forward(window: isize) {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetLastActivePopup(window: isize) -> isize;
        fn SetForegroundWindow(window: isize) -> i32;
    }
    // SAFETY: both take any handle, and do nothing with one that is no window.
    unsafe {
        SetForegroundWindow(GetLastActivePopup(window));
    }
}

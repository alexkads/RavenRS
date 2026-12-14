//! Lets an app answer when macOS asks it to quit: Cmd+Q, Quit in the app's menu or in the Dock,
//! and the end of the session. AppKit asks the application's delegate, which is winit's, and
//! winit 0.30 does not answer, so the process ends without asking anyone. This adds the answer to
//! that delegate.
//!
//! It goes away with a winit that tells an app it was asked to quit.

/// What to tell macOS when it asks whether the app may quit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    /// Quit now. The process ends, and nothing after the event loop runs.
    Quit,
    /// Stay open. At the end of a session, this stops it too.
    Stay,
    /// Wait for [`reply`], which must come: until then macOS only runs the event loop.
    Later,
}

/// Calls `ask` on the main thread each time macOS asks the app to quit. A second call replaces
/// the first. Off macOS it does nothing.
///
/// # Errors
///
/// Off the main thread, before winit's event loop exists, or if winit answers by itself.
pub fn listen(ask: impl Fn() -> Reply + 'static) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        delegate::listen(ask)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = ask;
        Ok(())
    }
}

/// Gives the answer that a [`Reply::Later`] left for later. `false` if macOS is not waiting for
/// one, and always off macOS.
pub fn reply(quit: bool) -> bool {
    #[cfg(target_os = "macos")]
    {
        delegate::reply(quit)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = quit;
        false
    }
}

#[cfg(target_os = "macos")]
mod delegate {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
    use objc2::{MainThreadMarker, ffi, sel};
    use objc2_app_kit::{NSApplication, NSApplicationTerminateReply};

    use super::Reply;

    thread_local! {
        static ASK: RefCell<Option<Rc<dyn Fn() -> Reply>>> = const { RefCell::new(None) };
        /// macOS waits for [`reply`].
        static WAITING: Cell<bool> = const { Cell::new(false) };
    }

    type ShouldTerminate =
        extern "C-unwind" fn(&AnyObject, Sel, *const AnyObject) -> NSApplicationTerminateReply;

    extern "C-unwind" fn should_terminate(
        _delegate: &AnyObject,
        _selector: Sel,
        _app: *const AnyObject,
    ) -> NSApplicationTerminateReply {
        answer()
    }

    fn answer() -> NSApplicationTerminateReply {
        // Asked again while the first answer is still to come, which settles both.
        if WAITING.get() {
            return NSApplicationTerminateReply::TerminateCancel;
        }
        // Cloned out, so that `ask` may call `listen`.
        let ask = ASK.with_borrow(Clone::clone);
        match ask.map_or(Reply::Quit, |ask| ask()) {
            Reply::Quit => NSApplicationTerminateReply::TerminateNow,
            Reply::Stay => NSApplicationTerminateReply::TerminateCancel,
            Reply::Later => {
                WAITING.set(true);
                NSApplicationTerminateReply::TerminateLater
            }
        }
    }

    /// Makes the objects of `class` answer `applicationShouldTerminate:`. `false` if they did
    /// already.
    fn teach(class: &AnyClass) -> bool {
        let function: ShouldTerminate = should_terminate;
        // SAFETY: `should_terminate` has the signature AppKit documents for this selector, which
        // the types spell: an `NSUInteger` from the object, the selector and an object. The class
        // is registered and lives as long as the program, and a method it already has is kept.
        #[allow(unsafe_code)]
        unsafe {
            ffi::class_addMethod(
                std::ptr::from_ref(class).cast_mut(),
                sel!(applicationShouldTerminate:),
                std::mem::transmute::<ShouldTerminate, Imp>(function),
                c"Q@:@".as_ptr(),
            )
        }
        .as_bool()
    }

    /// See [`crate::listen`].
    pub(super) fn listen(ask: impl Fn() -> Reply + 'static) -> Result<(), String> {
        let thread = MainThreadMarker::new().ok_or("only the main thread can answer macOS")?;
        let app = NSApplication::sharedApplication(thread);
        let delegate = app.delegate().ok_or("the event loop does not exist yet")?;
        let listening = ASK.with_borrow(Option::is_some);
        let object: &AnyObject = delegate.as_ref();
        if !listening && !teach(object.class()) {
            return Err("the delegate of the application answers by itself".to_owned());
        }
        ASK.set(Some(Rc::new(ask)));
        Ok(())
    }

    /// See [`crate::reply`].
    pub(super) fn reply(quit: bool) -> bool {
        let Some(thread) = MainThreadMarker::new() else { return false };
        if !WAITING.replace(false) {
            return false;
        }
        NSApplication::sharedApplication(thread).replyToApplicationShouldTerminate(quit);
        true
    }

    #[cfg(test)]
    mod tests {
        #![allow(clippy::expect_used, reason = "tests fail loudly")]

        use objc2::rc::Retained;
        use objc2::runtime::{ClassBuilder, NSObject};
        use objc2::{ClassType as _, msg_send};

        use super::*;

        fn ask_with(reply: Reply) -> NSApplicationTerminateReply {
            ASK.set(Some(Rc::new(move || reply)));
            answer()
        }

        #[test]
        fn macos_hears_the_reply_of_the_app() {
            assert_eq!(answer(), NSApplicationTerminateReply::TerminateNow, "nobody listens");
            assert_eq!(ask_with(Reply::Quit), NSApplicationTerminateReply::TerminateNow);
            assert_eq!(ask_with(Reply::Stay), NSApplicationTerminateReply::TerminateCancel);
            assert_eq!(ask_with(Reply::Later), NSApplicationTerminateReply::TerminateLater);
            assert_eq!(
                ask_with(Reply::Quit),
                NSApplicationTerminateReply::TerminateCancel,
                "one question at a time"
            );
        }

        #[test]
        fn a_class_learns_to_answer_once() {
            let class =
                ClassBuilder::new(c"RavenRSQuitTest", NSObject::class()).expect("a new name").register();
            let selector = sel!(applicationShouldTerminate:);
            assert!(class.instance_method(selector).is_none());
            assert!(teach(class));
            assert!(!teach(class), "a method already there is kept");

            ASK.set(Some(Rc::new(|| Reply::Stay)));
            // SAFETY: `new` of a class that only inherits from `NSObject`, and the method above.
            #[allow(unsafe_code)]
            let reply: NSApplicationTerminateReply = unsafe {
                let delegate: Retained<AnyObject> = msg_send![class, new];
                msg_send![&*delegate, applicationShouldTerminate: std::ptr::null::<AnyObject>()]
            };
            assert_eq!(reply, NSApplicationTerminateReply::TerminateCancel);
        }

        #[test]
        fn only_the_main_thread_listens_and_replies() {
            assert!(listen(|| Reply::Quit).is_err(), "tests run on threads of their own");
            WAITING.set(true);
            assert!(!super::reply(true));
        }
    }
}

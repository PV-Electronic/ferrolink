//! Question 11: files opened through Finder arrive as an "open documents" Apple event.
//! winit 0.30.13 owns the NSApplication delegate and does not implement it, so we register our
//! own Apple event handler. It must be registered in `NSApplicationWillFinishLaunching`
//! (after AppKit installed its default handler), and the observer must exist BEFORE the winit
//! event loop runs.
#![allow(unsafe_code)]

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::{define_class, msg_send, sel, AnyThread};
use objc2_foundation::{
    NSAppleEventDescriptor, NSAppleEventManager, NSNotification, NSNotificationCenter, NSString,
};

/// Apple event four-character codes.
const CORE_EVENT_CLASS: u32 = u32::from_be_bytes(*b"aevt");
const OPEN_DOCUMENTS: u32 = u32::from_be_bytes(*b"odoc");
const DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");

type Wake = Box<dyn Fn() + Send + Sync>;

static FILES: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static WAKE: OnceLock<Wake> = OnceLock::new();

define_class!(
    // SAFETY: NSObject has no subclassing requirements and this class does not implement Drop.
    #[unsafe(super(NSObject))]
    #[name = "FerroLinkOpenHandler"]
    struct Handler;

    impl Handler {
        #[unsafe(method(willFinishLaunching:))]
        fn will_finish_launching(&self, _notification: &NSNotification) {
            let manager = NSAppleEventManager::sharedAppleEventManager();
            // SAFETY: the selector exists on `self` with the signature the manager expects,
            // and `self` is leaked, so it outlives the registration.
            unsafe {
                manager.setEventHandler_andSelector_forEventClass_andEventID(
                    self,
                    sel!(openDocuments:withReply:),
                    CORE_EVENT_CLASS,
                    OPEN_DOCUMENTS,
                );
            }
        }

        #[unsafe(method(openDocuments:withReply:))]
        fn open_documents(
            &self,
            event: &NSAppleEventDescriptor,
            _reply: &NSAppleEventDescriptor,
        ) {
            let paths = paths(event);
            if let Ok(mut files) = FILES.lock() {
                files.extend(paths);
            }
            if let Some(wake) = WAKE.get() {
                wake();
            }
        }
    }
);

fn paths(event: &NSAppleEventDescriptor) -> Vec<PathBuf> {
    let Some(list) = event.paramDescriptorForKeyword(DIRECT_OBJECT) else {
        return Vec::new();
    };
    // AppleEvent lists are 1-based.
    (1..=list.numberOfItems())
        .filter_map(|index| list.descriptorAtIndex(index)?.fileURLValue()?.path())
        .map(|path| PathBuf::from(path.to_string()))
        .collect()
}

/// Call once on the main thread BEFORE the winit/eframe event loop runs (`run_app` /
/// `run_native`). `wake` runs on the main thread when files arrived (send an `EventLoopProxy` event or `request_repaint`).
pub fn install_open_handler(wake: impl Fn() + Send + Sync + 'static) {
    if WAKE.set(Box::new(wake)).is_err() {
        return;
    }
    // SAFETY: `init` is NSObject's designated initializer; `Handler` adds no ivars.
    let handler: Retained<Handler> = unsafe { msg_send![Handler::alloc(), init] };
    let name = NSString::from_str("NSApplicationWillFinishLaunchingNotification");
    // SAFETY: the selector exists and takes one NSNotification.
    unsafe {
        NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
            &handler,
            sel!(willFinishLaunching:),
            Some(&name),
            None,
        );
    }
    // The notification center and the event manager do not retain the handler.
    std::mem::forget(handler);
}

/// Returns and clears the files received so far.
pub fn take_opened_files() -> Vec<PathBuf> {
    FILES
        .lock()
        .map(|mut files| std::mem::take(&mut *files))
        .unwrap_or_default()
}

//! Owned by T-027: files opened through Finder ("open documents" Apple event).
//!
//! Second `unsafe` module of `ferrolink-ui` (approved by the owner, spike S1 question 11).
#![allow(unsafe_code)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, Sel};
use objc2::{define_class, msg_send, sel, AnyThread, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSMenu, NSMenuItem};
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
            // and `self` is leaked by `install_open_handler`, so it outlives the registration.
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
        fn open_documents(&self, event: &NSAppleEventDescriptor, _reply: &NSAppleEventDescriptor) {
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

/// Extracts the file paths from an `odoc` event (direct object is a list of file URLs).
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

/// Call once on the main thread BEFORE the winit/eframe event loop runs. `wake` runs on the
/// main thread when files arrived. Later calls are ignored.
pub(crate) fn install_open_handler(wake: impl Fn() + Send + Sync + 'static) {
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

/// Returns and clears the files received so far. Never blocks.
pub(crate) fn take_opened_files() -> Vec<PathBuf> {
    FILES
        .lock()
        .map(|mut files| std::mem::take(&mut *files))
        .unwrap_or_default()
}

// ---- Main menu: "Settings..." in the app menu and "New Connection" in a File menu ----

static NEW_REQUESTED: AtomicBool = AtomicBool::new(false);
static SETTINGS_REQUESTED: AtomicBool = AtomicBool::new(false);
static MENU_WAKE: OnceLock<Wake> = OnceLock::new();

define_class!(
    // SAFETY: NSObject has no subclassing requirements and this class does not implement Drop.
    #[unsafe(super(NSObject))]
    #[name = "FerroLinkMenuTarget"]
    struct MenuTarget;

    impl MenuTarget {
        #[unsafe(method(newConnection:))]
        fn new_connection(&self, _sender: Option<&AnyObject>) {
            NEW_REQUESTED.store(true, Ordering::SeqCst);
            wake_menu();
        }

        #[unsafe(method(openSettings:))]
        fn open_settings(&self, _sender: Option<&AnyObject>) {
            SETTINGS_REQUESTED.store(true, Ordering::SeqCst);
            wake_menu();
        }
    }
);

fn wake_menu() {
    if let Some(wake) = MENU_WAKE.get() {
        wake();
    }
}

/// Adds "Settings..." (Cmd+,) after "About" in the app menu and a File menu with "New
/// Connection" (Cmd+N) to the main menu that winit built. Call once on the main thread after the
/// window exists. `wake` runs on the main thread when an item was chosen. Does nothing when the
/// main menu does not exist yet.
pub(crate) fn install_menu(wake: impl Fn() + Send + Sync + 'static) {
    if MENU_WAKE.set(Box::new(wake)).is_err() {
        return;
    }
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    let Some(main_menu) = app.mainMenu() else {
        return;
    };
    // SAFETY: `init` is NSObject's designated initializer; `MenuTarget` adds no ivars.
    let target: Retained<MenuTarget> = unsafe { msg_send![MenuTarget::alloc(), init] };
    let target_object: &AnyObject = &target;

    let item = |title: &str, action: Sel, key: &str| -> Retained<NSMenuItem> {
        // SAFETY: `action` is a selector that `MenuTarget` implements with one argument.
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str(title),
                Some(action),
                &NSString::from_str(key),
            )
        };
        // SAFETY: the target is leaked below, so it outlives the menu item.
        unsafe { item.setTarget(Some(target_object)) };
        item
    };

    // App menu (the first item): About, separator, Settings..., separator, the rest.
    if let Some(app_menu) = main_menu.itemAtIndex(0).and_then(|first| first.submenu()) {
        app_menu.insertItem_atIndex(&item("Settings\u{2026}", sel!(openSettings:), ","), 2);
        app_menu.insertItem_atIndex(&NSMenuItem::separatorItem(mtm), 3);
    }

    // File menu right after the app menu.
    let file_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("File"));
    file_menu.addItem(&item("New Connection", sel!(newConnection:), "n"));
    // SAFETY: an empty title and no action are valid; the title shown comes from the submenu.
    let file_item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str("File"),
            None,
            &NSString::from_str(""),
        )
    };
    file_item.setSubmenu(Some(&file_menu));
    main_menu.insertItem_atIndex(&file_item, 1);

    // The menu items do not retain the target.
    std::mem::forget(target);
}

/// Which menu items were chosen since the last call: (New Connection, Settings).
pub(crate) fn take_menu_requests() -> (bool, bool) {
    (
        NEW_REQUESTED.swap(false, Ordering::SeqCst),
        SETTINGS_REQUESTED.swap(false, Ordering::SeqCst),
    )
}

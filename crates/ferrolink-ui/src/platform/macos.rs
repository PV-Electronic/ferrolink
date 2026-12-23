//! Owned by T-027: files opened through Finder ("open documents" Apple event).
//!
//! Second `unsafe` module of `ferrolink-ui` (approved by the owner, spike S1 question 11).
#![allow(unsafe_code)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::{Mutex, OnceLock};

use objc2::ffi::class_addMethod;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Imp, NSObject, Sel};
use objc2::{define_class, msg_send, sel, AnyThread, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationOptions, NSButton, NSImage, NSLayoutAttribute, NSMenu,
    NSMenuItem, NSRunningApplication, NSStackView, NSTitlebarAccessoryViewController, NSView,
};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

use objc2_foundation::{
    NSAppleEventDescriptor, NSAppleEventManager, NSArray, NSData, NSNotification,
    NSNotificationCenter, NSSize, NSString,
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
            // A poisoned lock still holds a valid list: keep the files instead of dropping them.
            FILES
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .extend(paths);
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
    std::mem::take(
        &mut *FILES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    )
}

// ---- Main menu: "Settings..." in the app menu and "New Connection" in a File menu ----

static NEW_REQUESTED: AtomicBool = AtomicBool::new(false);
static SETTINGS_REQUESTED: AtomicBool = AtomicBool::new(false);
static ABOUT_REQUESTED: AtomicBool = AtomicBool::new(false);
static CREDENTIALS_REQUESTED: AtomicBool = AtomicBool::new(false);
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

        #[unsafe(method(showAbout:))]
        fn show_about(&self, _sender: Option<&AnyObject>) {
            ABOUT_REQUESTED.store(true, Ordering::SeqCst);
            wake_menu();
        }

        #[unsafe(method(openSettings:))]
        fn open_settings(&self, _sender: Option<&AnyObject>) {
            SETTINGS_REQUESTED.store(true, Ordering::SeqCst);
            wake_menu();
        }

        #[unsafe(method(openCredentials:))]
        fn open_credentials(&self, _sender: Option<&AnyObject>) {
            CREDENTIALS_REQUESTED.store(true, Ordering::SeqCst);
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

    // App menu (the first item): About, separator, Settings..., Credentials..., separator, the rest.
    if let Some(app_menu) = main_menu.itemAtIndex(0).and_then(|first| first.submenu()) {
        // The system's About panel is replaced by our page.
        if let Some(about) = app_menu.itemAtIndex(0) {
            // SAFETY: `MenuTarget` implements the selector and is leaked below.
            unsafe {
                about.setTarget(Some(target_object));
                about.setAction(Some(sel!(showAbout:)));
            }
        }
        app_menu.insertItem_atIndex(&item("Settings\u{2026}", sel!(openSettings:), ","), 2);
        app_menu.insertItem_atIndex(&item("Credentials\u{2026}", sel!(openCredentials:), ""), 3);
        app_menu.insertItem_atIndex(&NSMenuItem::separatorItem(mtm), 4);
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

/// Which menu items were chosen since the last call: (New Connection, Settings, About,
/// Credentials).
pub(crate) fn take_menu_requests() -> (bool, bool, bool, bool) {
    (
        NEW_REQUESTED.swap(false, Ordering::SeqCst),
        SETTINGS_REQUESTED.swap(false, Ordering::SeqCst),
        ABOUT_REQUESTED.swap(false, Ordering::SeqCst),
        CREDENTIALS_REQUESTED.swap(false, Ordering::SeqCst),
    )
}

// ---- Session window: title bar buttons for the security details and the action panel ----

static PANEL_TOGGLE: AtomicBool = AtomicBool::new(false);
static DETAILS_REQUESTED: AtomicBool = AtomicBool::new(false);
static PANEL_WAKE: OnceLock<Wake> = OnceLock::new();
static DISCONNECT_REQUESTED: AtomicBool = AtomicBool::new(false);
/// The Dock menu, built once and never released.
static DOCK_MENU: AtomicPtr<NSMenu> = AtomicPtr::new(std::ptr::null_mut());

define_class!(
    // SAFETY: NSObject has no subclassing requirements and this class does not implement Drop.
    #[unsafe(super(NSObject))]
    #[name = "FerroLinkPanelTarget"]
    struct PanelTarget;

    impl PanelTarget {
        #[unsafe(method(togglePanel:))]
        fn toggle_panel(&self, _sender: Option<&AnyObject>) {
            PANEL_TOGGLE.store(true, Ordering::SeqCst);
            wake_panel();
        }

        #[unsafe(method(disconnect:))]
        fn disconnect(&self, _sender: Option<&AnyObject>) {
            DISCONNECT_REQUESTED.store(true, Ordering::SeqCst);
            wake_panel();
        }

        #[unsafe(method(showDetails:))]
        fn show_details(&self, _sender: Option<&AnyObject>) {
            DETAILS_REQUESTED.store(true, Ordering::SeqCst);
            wake_panel();
        }
    }
);

fn wake_panel() {
    if let Some(wake) = PANEL_WAKE.get() {
        wake();
    }
}

/// Puts the "Security details" and action panel buttons at the right end of `window`'s title
/// bar. Call once on the main thread; later calls are ignored. `wake` runs on the main thread
/// after a click.
pub(crate) fn install_title_buttons(
    window: &winit::window::Window,
    wake: impl Fn() + Send + Sync + 'static,
) {
    if PANEL_WAKE.set(Box::new(wake)).is_err() {
        return;
    }
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let Ok(RawWindowHandle::AppKit(handle)) = window.window_handle().map(|h| h.as_raw()) else {
        return;
    };
    // SAFETY: winit hands out a pointer to the NSView of a window that is alive here.
    let view: &NSView = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
    let Some(ns_window) = view.window() else {
        return;
    };
    // SAFETY: `init` is NSObject's designated initializer; `PanelTarget` adds no ivars.
    let target: Retained<PanelTarget> = unsafe { msg_send![PanelTarget::alloc(), init] };
    let button = |symbol: &str, label: &str, action: Sel| {
        let label = NSString::from_str(label);
        let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            &NSString::from_str(symbol),
            Some(&label),
        )?;
        // SAFETY: `PanelTarget` implements the selector with one argument and is leaked below.
        let button = unsafe {
            NSButton::buttonWithImage_target_action(&image, Some(&target), Some(action), mtm)
        };
        button.setToolTip(Some(&label));
        button.setBordered(false);
        Some(button)
    };
    // One container for both: two separate title bar accessories showed only one of them.
    let buttons: Vec<Retained<NSButton>> = [
        button("info.circle", "Security details", sel!(showDetails:)),
        button(
            "menubar.rectangle",
            "Hide or show the action panel",
            sel!(togglePanel:),
        ),
    ]
    .into_iter()
    .flatten()
    .collect();
    let views: Vec<&NSView> = buttons.iter().map(|b| -> &NSView { b }).collect();
    let stack = NSStackView::stackViewWithViews(&NSArray::from_slice(&views), mtm);
    stack.setFrameSize(NSSize::new(84.0, 28.0));
    let controller = NSTitlebarAccessoryViewController::new(mtm);
    controller.setView(&stack);
    controller.setLayoutAttribute(NSLayoutAttribute::Trailing);
    ns_window.addTitlebarAccessoryViewController(&controller);
    install_dock_menu(mtm, &target);
    // The buttons and the menu item do not retain their target.
    std::mem::forget(target);
}

/// Whether the action panel button was clicked since the last call.
pub(crate) fn take_panel_toggle() -> bool {
    PANEL_TOGGLE.swap(false, Ordering::SeqCst)
}

/// Whether the security details button was clicked since the last call.
pub(crate) fn take_details_request() -> bool {
    DETAILS_REQUESTED.swap(false, Ordering::SeqCst)
}

/// Replaces the Dock icon of this process with the PNG in `png`. Call on the main thread.
pub(crate) fn set_dock_icon(png: &[u8]) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let data = NSData::with_bytes(png);
    let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) else {
        return;
    };
    // SAFETY: the image is a valid NSImage; AppKit retains it.
    unsafe { NSApplication::sharedApplication(mtm).setApplicationIconImage(Some(&image)) };
}

/// Answers AppKit's question for the Dock menu.
extern "C-unwind" fn dock_menu(_this: &AnyObject, _cmd: Sel, _app: &AnyObject) -> *mut NSMenu {
    DOCK_MENU.load(Ordering::SeqCst)
}

/// Adds "Disconnect" to the Dock icon's right-click menu. winit owns the application delegate,
/// so the method is added to its class.
fn install_dock_menu(mtm: MainThreadMarker, target: &PanelTarget) {
    let app = NSApplication::sharedApplication(mtm);
    // SAFETY: `delegate` returns an object or nil.
    let delegate: Option<Retained<AnyObject>> = unsafe { msg_send![&*app, delegate] };
    let Some(delegate) = delegate else {
        return;
    };
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(""));
    // SAFETY: `PanelTarget` implements the selector with one argument and is leaked.
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str("Disconnect"),
            Some(sel!(disconnect:)),
            &NSString::from_str(""),
        )
    };
    let target: &AnyObject = target;
    // SAFETY: the target is leaked, so it outlives the item.
    unsafe { item.setTarget(Some(target)) };
    menu.addItem(&item);
    DOCK_MENU.store(Retained::into_raw(menu), Ordering::SeqCst);
    let class: *const AnyClass = delegate.class();
    type DockMenu = extern "C-unwind" fn(&AnyObject, Sel, &AnyObject) -> *mut NSMenu;
    // SAFETY: the function has the signature of `applicationDockMenu:` and the type string
    // says so (object result; self, selector and one object). Adding fails if the class has
    // the method already, which changes nothing.
    unsafe {
        let imp: Imp = std::mem::transmute::<DockMenu, Imp>(dock_menu);
        class_addMethod(
            class.cast_mut(),
            sel!(applicationDockMenu:),
            imp,
            c"@@:@".as_ptr(),
        );
    }
}

/// Whether "Disconnect" was chosen in the Dock menu since the last call.
pub(crate) fn take_disconnect_request() -> bool {
    DISCONNECT_REQUESTED.swap(false, Ordering::SeqCst)
}

/// Writes `text` on this process's Dock icon.
pub(crate) fn set_dock_badge(text: &str) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    NSApplication::sharedApplication(mtm)
        .dockTile()
        .setBadgeLabel(Some(&NSString::from_str(text)));
}

/// Brings the windows of another FerroLink process to the front.
pub(crate) fn activate_process(pid: u32) {
    let Ok(pid) = i32::try_from(pid) else {
        return;
    };
    if let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid) {
        app.activateWithOptions(NSApplicationActivationOptions::ActivateAllWindows);
    }
}

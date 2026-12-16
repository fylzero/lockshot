//! The OS-specific bits: screen-recording permission, the pointer position in
//! the coordinate space xcap reports monitors in, and lifting the capture
//! overlay above the macOS menu bar.

use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionStatus {
    /// "granted", "denied", or "not-required" where the OS has no such gate.
    pub screen: &'static str,
    pub os: &'static str,
    /// Linux sessions under Wayland, where global hotkeys cannot be grabbed.
    pub wayland: bool,
    /// Scrolling Capture's control of the mouse: "granted", "denied" (macOS
    /// Accessibility is off), "unsupported" (Wayland) or "not-required".
    pub input: &'static str,
}

pub fn os_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "linux"
    }
}

pub fn is_wayland() -> bool {
    cfg!(target_os = "linux")
        && (std::env::var_os("WAYLAND_DISPLAY").is_some()
            || std::env::var("XDG_SESSION_TYPE").is_ok_and(|v| v.eq_ignore_ascii_case("wayland")))
}

pub fn permission_status() -> PermissionStatus {
    PermissionStatus {
        screen: screen_permission(),
        os: os_name(),
        wayland: is_wayland(),
        input: input_permission(),
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::c_void;

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct CGPoint {
        pub x: f64,
        pub y: f64,
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        pub fn CGPreflightScreenCaptureAccess() -> bool;
        pub fn CGRequestScreenCaptureAccess() -> bool;
    }

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        pub fn AXIsProcessTrusted() -> bool;
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        pub fn CGEventCreate(source: *const c_void) -> *mut c_void;
        pub fn CGEventSourceCreate(state_id: i32) -> *mut c_void;
        pub fn CGEventSourceSetLocalEventsSuppressionInterval(source: *const c_void, seconds: f64);
        pub fn CGEventCreateMouseEvent(
            source: *const c_void,
            mouse_type: u32,
            position: CGPoint,
            button: u32,
        ) -> *mut c_void;
        pub fn CGEventSetIntegerValueField(event: *mut c_void, field: u32, value: i64);
        pub fn CGEventPost(tap: u32, event: *mut c_void);
        pub fn CGEventGetLocation(event: *mut c_void) -> CGPoint;
        pub fn CGWarpMouseCursorPosition(point: CGPoint) -> i32;
        pub fn CGAssociateMouseAndMouseCursorPosition(connected: u32) -> i32;
        pub fn CGEventSourceKeyState(state: i32, key: u16) -> bool;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        pub fn CFRelease(cf: *const c_void);
    }
}

/**
 * macOS: keep the mouse from moving the pointer, clicking or scrolling
 * while Scrolling Capture runs, whichever app is active. Unhooking the
 * pointer from the mouse (CGAssociateMouseAndMouseCursorPosition) only
 * lasts while Lockshot is the active app, and the run makes the app it
 * scrolls active. So an event tap drops the mouse's own events for the run
 * and puts the pointer back where Lockshot holds it, letting through the
 * moves and scrolls Lockshot posts itself through enigo. The tap runs on its own thread;
 * macOS turns it off by itself if Lockshot stops answering, and removes it
 * when Lockshot quits, so the mouse can never stay stuck.
 */
#[cfg(target_os = "macos")]
mod mouse_block {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, AtomicI64, AtomicPtr, Ordering};
    use std::sync::Mutex;

    type Ref = *const c_void;
    type Callback = extern "C" fn(Ref, u32, Ref, *mut c_void) -> Ref;

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventTapCreate(
            tap: u32,
            place: u32,
            options: u32,
            events: u64,
            callback: Callback,
            info: *mut c_void,
        ) -> Ref;
        fn CGEventTapEnable(tap: Ref, enable: bool);
        fn CGEventGetIntegerValueField(event: Ref, field: u32) -> i64;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        static kCFRunLoopCommonModes: Ref;
        fn CFMachPortCreateRunLoopSource(allocator: Ref, port: Ref, order: isize) -> Ref;
        fn CFMachPortInvalidate(port: Ref);
        fn CFRunLoopGetCurrent() -> Ref;
        fn CFRunLoopAddSource(run_loop: Ref, source: Ref, mode: Ref);
        fn CFRunLoopRun();
        fn CFRunLoopStop(run_loop: Ref);
    }

    /// kCGHIDEventTap, kCGSessionEventTap, kCGHeadInsertEventTap, kCGEventTapOptionDefault.
    const HID_TAP: u32 = 0;
    const SESSION_TAP: u32 = 1;
    const HEAD: u32 = 0;
    const FILTER: u32 = 0;
    /// kCGEventSourceUserData: enigo and move_pointer mark every event they
    /// post with enigo::EVENT_MARKER here, so Lockshot's own get through.
    pub const USER_DATA: u32 = 42;
    /// The mouse's buttons, moves, drags and scroll wheel.
    const BUTTONS: [u32; 6] = [1, 2, 3, 4, 25, 26];
    const MOVES: [u32; 4] = [5, 6, 7, 27];
    const SCROLL: u32 = 22;
    /// Sent when macOS turned the tap off, for being slow or for input.
    const DISABLED_BY_TIMEOUT: u32 = 0xFFFF_FFFE;
    const DISABLED_BY_INPUT: u32 = 0xFFFF_FFFF;

    static ON: AtomicBool = AtomicBool::new(false);
    /// Where the pointer is held, as x and y in points packed into one value.
    static POINT: AtomicI64 = AtomicI64::new(0);
    static TAP: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
    static RUN_LOOP: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
    /// Start and stop one at a time.
    static GUARD: Mutex<()> = Mutex::new(());

    fn pack(x: i32, y: i32) -> i64 {
        ((x as i64) << 32) | (y as u32 as i64)
    }

    fn held() -> super::mac::CGPoint {
        let v = POINT.load(Ordering::SeqCst);
        super::mac::CGPoint {
            x: (v >> 32) as i32 as f64,
            y: v as i32 as f64,
        }
    }

    extern "C" fn filter(_proxy: Ref, kind: u32, event: Ref, _info: *mut c_void) -> Ref {
        if kind == DISABLED_BY_TIMEOUT || kind == DISABLED_BY_INPUT {
            let tap = TAP.load(Ordering::SeqCst);
            if ON.load(Ordering::SeqCst) && !tap.is_null() {
                unsafe { CGEventTapEnable(tap, true) };
            }
            return event;
        }
        if !ON.load(Ordering::SeqCst)
            || unsafe { CGEventGetIntegerValueField(event, USER_DATA) }
                == enigo::EVENT_MARKER as i64
        {
            return event;
        }
        if MOVES.contains(&kind) {
            unsafe { super::mac::CGWarpMouseCursorPosition(held()) };
            return std::ptr::null();
        }
        if BUTTONS.contains(&kind) || kind == SCROLL {
            return std::ptr::null();
        }
        event
    }

    /// Update the held position immediately, before warping/moving the cursor,
    /// so any hardware mouse event that arrives mid-move snaps to the new spot
    /// instead of fighting back to the previous one.
    pub fn set_point(x: i32, y: i32) {
        POINT.store(pack(x, y), Ordering::SeqCst);
    }

    /// Hold the pointer at `(x, y)`, starting the tap if it is not running.
    /// Returns whether the tap is running.
    pub fn start(x: i32, y: i32) -> bool {
        set_point(x, y);
        let _guard = GUARD.lock().unwrap();
        if ON.load(Ordering::SeqCst) {
            return true;
        }
        let mask = BUTTONS
            .iter()
            .chain(&MOVES)
            .chain(&[SCROLL])
            .fold(0u64, |mask, kind| mask | (1 << kind));
        /*
         * Prefer kCGHIDEventTap, and fall back to kCGSessionEventTap if HID
         * requires Input Monitoring on newer macOS releases while Accessibility
         * is already granted.
         */
        let mut tap =
            unsafe { CGEventTapCreate(HID_TAP, HEAD, FILTER, mask, filter, std::ptr::null_mut()) };
        if tap.is_null() {
            tap = unsafe {
                CGEventTapCreate(
                    SESSION_TAP,
                    HEAD,
                    FILTER,
                    mask,
                    filter,
                    std::ptr::null_mut(),
                )
            };
        }
        if tap.is_null() {
            return false;
        }
        TAP.store(tap as *mut c_void, Ordering::SeqCst);
        ON.store(true, Ordering::SeqCst);
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let port = tap as usize;
        std::thread::spawn(move || unsafe {
            let tap = port as Ref;
            let source = CFMachPortCreateRunLoopSource(std::ptr::null(), tap, 0);
            let run_loop = CFRunLoopGetCurrent();
            CFRunLoopAddSource(run_loop, source, kCFRunLoopCommonModes);
            CGEventTapEnable(tap, true);
            RUN_LOOP.store(run_loop as *mut c_void, Ordering::SeqCst);
            let _ = ready_tx.send(());
            CFRunLoopRun();
            CGEventTapEnable(tap, false);
            CFMachPortInvalidate(tap);
            super::mac::CFRelease(source);
            super::mac::CFRelease(tap);
        });
        /* Wait for the run loop, so a stop right after this finds it. */
        let _ = ready_rx.recv_timeout(std::time::Duration::from_secs(1));
        true
    }

    /// Give the mouse back. Safe to call when not running.
    pub fn stop() {
        let _guard = GUARD.lock().unwrap();
        if !ON.swap(false, Ordering::SeqCst) {
            return;
        }
        TAP.store(std::ptr::null_mut(), Ordering::SeqCst);
        let run_loop = RUN_LOOP.swap(std::ptr::null_mut(), Ordering::SeqCst);
        if !run_loop.is_null() {
            unsafe { CFRunLoopStop(run_loop) };
        }
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn packs_negative_points() {
            for (x, y) in [(0, 0), (-1440, 900), (3000, -25)] {
                super::POINT.store(super::pack(x, y), std::sync::atomic::Ordering::SeqCst);
                let p = super::held();
                assert_eq!((p.x as i32, p.y as i32), (x, y));
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn screen_permission() -> &'static str {
    if unsafe { mac::CGPreflightScreenCaptureAccess() } {
        "granted"
    } else {
        "denied"
    }
}

#[cfg(not(target_os = "macos"))]
fn screen_permission() -> &'static str {
    "not-required"
}

/**
 * Whether Scrolling Capture may move the pointer and scroll. macOS asks for
 * Accessibility access before an app can send input to others; Wayland does
 * not let apps do it at all.
 */
#[cfg(target_os = "macos")]
pub fn input_permission() -> &'static str {
    if unsafe { mac::AXIsProcessTrusted() } {
        "granted"
    } else {
        "denied"
    }
}

#[cfg(not(target_os = "macos"))]
pub fn input_permission() -> &'static str {
    if is_wayland() {
        "unsupported"
    } else {
        "not-required"
    }
}

/// Show macOS's Accessibility prompt, which also adds Lockshot to the list
/// in System Settings. Silent once the user has answered it.
#[cfg(target_os = "macos")]
pub fn request_input_permission() {
    let settings = enigo::Settings {
        open_prompt_to_get_permissions: true,
        ..Default::default()
    };
    let _ = enigo::Enigo::new(&settings);
}

#[cfg(not(target_os = "macos"))]
pub fn request_input_permission() {}

/// Windows: put the pointer at a point in physical pixels on the virtual
/// desktop. enigo's own move only knows the primary display.
#[cfg(target_os = "windows")]
pub fn set_cursor(x: i32, y: i32) {
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::SetCursorPos(x, y);
    }
}

/// macOS: move the pointer deterministically to `(x, y)` in global points.
/// Updates the event tap's held point first so incoming hardware jitter never
/// snaps the pointer back, warps synchronously (avoiding enigo's inverted-delta
/// HID MouseMoved), and optionally posts a zero-delta MouseMoved so the app
/// updates hover state cleanly (for example when parking on the border).
#[cfg(target_os = "macos")]
pub fn move_pointer(x: i32, y: i32, notify: bool) {
    /// kCGEventSourceStatePrivate, kCGEventMouseMoved, kCGHIDEventTap.
    const SOURCE_PRIVATE: i32 = -1;
    const MOUSE_MOVED: u32 = 5;
    const HID_TAP: u32 = 0;

    mouse_block::set_point(x, y);
    let pt = mac::CGPoint {
        x: x as f64,
        y: y as f64,
    };
    unsafe {
        mac::CGWarpMouseCursorPosition(pt);
        if notify {
            let source = mac::CGEventSourceCreate(SOURCE_PRIVATE);
            if !source.is_null() {
                mac::CGEventSourceSetLocalEventsSuppressionInterval(source, 0.0);
            }
            let event = mac::CGEventCreateMouseEvent(source, MOUSE_MOVED, pt, 0);
            if !event.is_null() {
                mac::CGEventSetIntegerValueField(
                    event,
                    mouse_block::USER_DATA,
                    enigo::EVENT_MARKER as i64,
                );
                mac::CGEventPost(HID_TAP, event);
                mac::CFRelease(event as *const _);
            }
            if !source.is_null() {
                mac::CFRelease(source as *const _);
            }
        }
    }
}

/**
 * Scrolling Capture: hold the pointer at `(x, y)` so moving the mouse does
 * nothing until unlock_pointer; call it again to hold it somewhere else.
 * Lockshot's own moves and scroll events still go through. macOS drops the
 * mouse's own events (see mouse_block), and also unhooks the pointer from
 * the mouse while Lockshot is the active app. Windows pins it to that spot,
 * but lets go by itself on Ctrl+Alt+Del or an app switch, so call this
 * again before every scroll. Returns whether the pointer is locked; Linux
 * does not lock it.
 */
#[cfg(target_os = "macos")]
pub fn lock_pointer(x: i32, y: i32) -> bool {
    let blocked = mouse_block::start(x, y);
    unsafe {
        mac::CGWarpMouseCursorPosition(mac::CGPoint {
            x: x as f64,
            y: y as f64,
        });
        if blocked {
            mac::CGAssociateMouseAndMouseCursorPosition(0);
        }
    }
    blocked
}

#[cfg(target_os = "windows")]
pub fn lock_pointer(x: i32, y: i32) -> bool {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::ClipCursor;
    let rect = RECT {
        left: x,
        top: y,
        right: x + 1,
        bottom: y + 1,
    };
    unsafe { ClipCursor(Some(&rect as *const RECT)).is_ok() }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn lock_pointer(_x: i32, _y: i32) -> bool {
    false
}

/// Whether Esc is held down right now, whichever app has the keyboard.
#[cfg(target_os = "macos")]
pub fn escape_down() -> bool {
    /// kCGEventSourceStateHIDSystemState, and the Esc key code.
    const HID_SYSTEM_STATE: i32 = 1;
    const ESCAPE: u16 = 0x35;
    unsafe { mac::CGEventSourceKeyState(HID_SYSTEM_STATE, ESCAPE) }
}

#[cfg(target_os = "windows")]
pub fn escape_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};
    unsafe { GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000 != 0 }
}

/// Linux relies on the Esc hotkey alone.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn escape_down() -> bool {
    false
}

/// Give the mouse back after lock_pointer. Safe to call when not locked.
#[cfg(target_os = "macos")]
pub fn unlock_pointer() {
    mouse_block::stop();
    unsafe {
        mac::CGAssociateMouseAndMouseCursorPosition(1);
    }
}

#[cfg(target_os = "windows")]
pub fn unlock_pointer() {
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::ClipCursor(None);
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn unlock_pointer() {}

/// Whether a capture would see other apps' windows rather than just the
/// wallpaper, which is what macOS hands back without the permission.
pub fn can_capture() -> bool {
    screen_permission() != "denied"
}

/**
 * Ask macOS for Screen Recording access. The first call shows the system
 * prompt and adds Lockshot to the list in System Settings; after that macOS
 * stays silent and the user has to flip the switch there.
 */
#[cfg(target_os = "macos")]
pub fn request_screen_permission() -> bool {
    unsafe { mac::CGRequestScreenCaptureAccess() }
}

#[cfg(not(target_os = "macos"))]
pub fn request_screen_permission() -> bool {
    true
}

/// The pointer in the units xcap uses for monitor bounds: points on macOS,
/// physical pixels elsewhere.
#[cfg(target_os = "macos")]
pub fn cursor_point(_app: &tauri::AppHandle) -> Option<(i32, i32)> {
    unsafe {
        let event = mac::CGEventCreate(std::ptr::null());
        if event.is_null() {
            return None;
        }
        let point = mac::CGEventGetLocation(event);
        mac::CFRelease(event as *const _);
        Some((point.x.round() as i32, point.y.round() as i32))
    }
}

#[cfg(not(target_os = "macos"))]
pub fn cursor_point(app: &tauri::AppHandle) -> Option<(i32, i32)> {
    app.cursor_position()
        .ok()
        .map(|p| (p.x.round() as i32, p.y.round() as i32))
}

/**
 * Put a capture overlay exactly over its display and lift it above the menu
 * bar and Dock. Floating windows (what always-on-top gives) sit below the
 * menu bar, so the overlay would leave a strip of live screen at the top that
 * could not be selected.
 *
 * The frame is set in one go from the display's own NSScreen, after raising
 * the window level and bypassing AppKit's `constrainFrameRect:toScreen:` for
 * overlay windows (otherwise macOS can clamp a newly created or moved overlay
 * below the menu bar / MacBook notch, squishing the frozen screenshot inside
 * it). Waits for the main thread so the frame is applied before `overlay-start`
 * reaches the page. `bounds` (points, top-left origin) is only used if no
 * NSScreen matches the display.
 */
#[cfg(target_os = "macos")]
mod mac_overlay_frame {
    use std::collections::HashSet;
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicPtr, Ordering};
    use std::sync::{Mutex, Once, OnceLock};

    use objc2::ffi::{
        class_addMethod, class_getInstanceMethod, method_getImplementation, method_getTypeEncoding,
        method_setImplementation, object_getClass,
    };
    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
    use objc2::sel;
    use objc2_foundation::NSRect;

    static OVERLAYS: OnceLock<Mutex<HashSet<usize>>> = OnceLock::new();
    static ORIG_CONSTRAIN_IMP: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
    static HOOK_ONCE: Once = Once::new();

    fn overlays() -> &'static Mutex<HashSet<usize>> {
        OVERLAYS.get_or_init(|| Mutex::new(HashSet::new()))
    }

    unsafe extern "C" fn overlay_constrain_frame_rect(
        this: *mut AnyObject,
        cmd: Sel,
        frame_rect: NSRect,
        screen: *mut AnyObject,
    ) -> NSRect {
        if overlays()
            .lock()
            .is_ok_and(|set| set.contains(&(this as usize)))
        {
            return frame_rect;
        }
        let orig_ptr = ORIG_CONSTRAIN_IMP.load(Ordering::Acquire);
        if orig_ptr.is_null() {
            return frame_rect;
        }
        let orig: unsafe extern "C" fn(*mut AnyObject, Sel, NSRect, *mut AnyObject) -> NSRect =
            std::mem::transmute(orig_ptr);
        orig(this, cmd, frame_rect, screen)
    }

    /// Allow `ns_window` to occupy the full `NSScreen.frame` (including over
    /// the menu bar and MacBook notch) without affecting non-overlay windows.
    pub unsafe fn allow_unconstrained(ns_window: *mut AnyObject) {
        if ns_window.is_null() {
            return;
        }
        if let Ok(mut set) = overlays().lock() {
            set.insert(ns_window as usize);
        }
        HOOK_ONCE.call_once(|| {
            let cls = object_getClass(ns_window.cast_const());
            if cls.is_null() {
                return;
            }
            let selector = sel!(constrainFrameRect:toScreen:);
            let method = class_getInstanceMethod(cls, selector);
            if method.is_null() {
                return;
            }
            let Some(orig) = method_getImplementation(method) else {
                return;
            };
            ORIG_CONSTRAIN_IMP.store(orig as *mut c_void, Ordering::Release);
            let replacement: Imp = std::mem::transmute(
                overlay_constrain_frame_rect
                    as unsafe extern "C" fn(*mut AnyObject, Sel, NSRect, *mut AnyObject) -> NSRect,
            );
            let types = method_getTypeEncoding(method);
            let added = class_addMethod(cls as *mut AnyClass, selector, replacement, types);
            if !added.as_bool() {
                let _ = method_setImplementation(method, replacement);
            }
        });
    }
}

#[cfg(target_os = "macos")]
pub fn place_overlay(window: &tauri::WebviewWindow, display_id: u32, bounds: (i32, i32, u32, u32)) {
    use std::sync::mpsc;
    use std::time::Duration;

    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSScreen, NSWindowAnimationBehavior};
    use objc2_foundation::{NSNumber, NSPoint, NSRect, NSSize, NSString};

    /// NSScreenSaverWindowLevel
    const LEVEL: isize = 1000;
    /// NSWindowCollectionBehaviorCanJoinAllSpaces | Stationary | FullScreenAuxiliary
    const OVERLAY_BEHAVIOR: usize = (1 << 0) | (1 << 4) | (1 << 8);

    let apply = move |target: &tauri::WebviewWindow, mtm: MainThreadMarker| {
        let Ok(ns_window) = target.ns_window() else {
            return;
        };
        let ns_window = ns_window as *mut AnyObject;
        if ns_window.is_null() {
            return;
        }
        let screens = NSScreen::screens(mtm);
        let key = NSString::from_str("NSScreenNumber");
        let matched = screens.iter().find(|screen| {
            screen
                .deviceDescription()
                .objectForKey(&key)
                .and_then(|number| number.downcast::<NSNumber>().ok())
                .is_some_and(|number| number.unsignedIntValue() == display_id)
        });
        let frame = match matched {
            Some(screen) => screen.frame(),
            None => {
                /* AppKit puts the origin at the bottom-left of the first screen. */
                let Some(primary) = screens.iter().next() else {
                    return;
                };
                let (x, y, width, height) = bounds;
                let flip = primary.frame().size.height;
                NSRect::new(
                    NSPoint::new(x as f64, flip - y as f64 - height as f64),
                    NSSize::new(width as f64, height as f64),
                )
            }
        };
        unsafe {
            mac_overlay_frame::allow_unconstrained(ns_window);
            /* Disable macOS's default window open/close zoom animation so the
            full-screen frozen overlay appears and disappears cleanly in place. */
            let _: () = msg_send![ns_window, setAnimationBehavior: NSWindowAnimationBehavior::None];
            let behavior: usize = msg_send![ns_window, collectionBehavior];
            let _: () = msg_send![ns_window, setCollectionBehavior: behavior | OVERLAY_BEHAVIOR];
            /* Raise the level before setting the frame so AppKit never clamps below the menu bar. */
            let _: () = msg_send![ns_window, setLevel: LEVEL];
            let _: () = msg_send![ns_window, setFrame: frame, display: true];
        }
    };

    /*
     * Captures run on a worker thread, and AppKit aborts the app if a window
     * is touched off the main thread. If we're already on the main thread, run
     * inline so we never deadlock; otherwise hop over and wait so the frame is
     * settled before `overlay-start` or `overlayRefit` continues.
     */
    if let Some(mtm) = MainThreadMarker::new() {
        apply(window, mtm);
        return;
    }
    let (tx, rx) = mpsc::channel();
    let target = window.clone();
    if window
        .run_on_main_thread(move || {
            if let Some(mtm) = MainThreadMarker::new() {
                apply(&target, mtm);
            }
            let _ = tx.send(());
        })
        .is_ok()
    {
        let _ = rx.recv_timeout(Duration::from_secs(2));
    }
}

/// Place a Scrolling Capture border strip using global CoreGraphics points
/// converted to AppKit coordinates, so it always lines up with `rest_spot`
/// across multi-monitor and mixed-DPI layouts.
#[cfg(target_os = "macos")]
pub fn place_frame_strip(window: &tauri::WebviewWindow, x: i32, y: i32, width: i32, height: i32) {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSScreen, NSWindowAnimationBehavior};
    use objc2_foundation::{NSPoint, NSRect, NSSize};

    let target = window.clone();
    let _ = window.run_on_main_thread(move || {
        let Ok(ns_window) = target.ns_window() else {
            return;
        };
        let ns_window = ns_window as *mut AnyObject;
        if ns_window.is_null() {
            return;
        }
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let screens = NSScreen::screens(mtm);
        let Some(primary) = screens.iter().next() else {
            return;
        };
        let flip = primary.frame().size.height;
        let frame = NSRect::new(
            NSPoint::new(x as f64, flip - y as f64 - height as f64),
            NSSize::new(width as f64, height as f64),
        );
        unsafe {
            let _: () = msg_send![ns_window, setAnimationBehavior: NSWindowAnimationBehavior::None];
            let _: () = msg_send![ns_window, setFrame: frame, display: true];
        }
    });
}

/// Pointer position inside an overlay window, in CSS pixels from its top-left.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct OverlayPointer {
    pub x: f64,
    pub y: f64,
}

/// Which cursor the capture overlay displays while active.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayCursor {
    Crosshair,
    Camera,
    Scroll,
}

/// Pure check for whether a global AppKit point (bottom-left origin) falls
/// inside an overlay frame, converting to CSS pixels from the frame's top-left.
/// `screen_above` / `screen_right` are whether another display sits directly
/// above or to the right of this frame.
#[cfg(any(target_os = "macos", test))]
fn point_in_frame(
    mouse: (f64, f64),
    frame: (f64, f64, f64, f64),
    screen_above: bool,
    screen_right: bool,
) -> Option<OverlayPointer> {
    let (mx, my) = mouse;
    let (fx, fy, fw, fh) = frame;
    if fw <= 0.0 || fh <= 0.0 {
        return None;
    }
    let in_x = mx >= fx && mx < fx + fw;
    let in_y = my >= fy && my < fy + fh;
    /*
     * When the pointer is pushed against the outer top or right edge of the
     * desktop (for instance right after clicking the tray icon in the menu
     * bar), macOS can report mouse.y == fy + fh or mouse.x == fx + fw.
     * Count those outer edges as inside unless another display sits there.
     */
    let at_top_edge = !screen_above && (my - (fy + fh)).abs() < 0.5;
    let at_right_edge = !screen_right && (mx - (fx + fw)).abs() < 0.5;
    let matches_x = in_x || at_right_edge;
    let matches_y = in_y || at_top_edge;
    if !(matches_x && matches_y) {
        return None;
    }
    Some(OverlayPointer {
        x: (mx - fx).clamp(0.0, fw),
        y: (fy + fh - my).clamp(0.0, fh),
    })
}

#[cfg(target_os = "macos")]
mod mac_cursor {
    use std::ffi::{c_char, c_void};
    use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU8, Ordering};
    use std::sync::Once;

    use objc2::ffi::{class_getInstanceMethod, method_getImplementation, method_setImplementation};
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, Bool, Imp, Sel};
    use objc2::{class, define_class, msg_send, sel, AnyThread, DefinedClass, MainThreadMarker};
    use objc2_app_kit::{NSImage, NSScreen};
    use objc2_foundation::{NSData, NSNumber, NSPoint, NSRect, NSSize, NSString};

    use super::{point_in_frame, OverlayCursor, OverlayPointer};

    const CAMERA_CURSOR_PNG: &[u8] = include_bytes!("../../src/assets/camera-cursor-2x.png");
    const SCROLL_CURSOR_PNG: &[u8] = include_bytes!("../../src/assets/scroll-cursor-2x.png");
    const CURSOR_CROSSHAIR: u8 = 0;
    const CURSOR_CAMERA: u8 = 1;
    const CURSOR_SCROLL: u8 = 2;

    static ACTIVE_CURSOR: AtomicU8 = AtomicU8::new(CURSOR_CROSSHAIR);
    static OVERLAY_ACTIVE: AtomicBool = AtomicBool::new(false);
    static CAMERA_CURSOR: AtomicPtr<AnyObject> = AtomicPtr::new(std::ptr::null_mut());
    static SCROLL_CURSOR: AtomicPtr<AnyObject> = AtomicPtr::new(std::ptr::null_mut());
    static ORIG_SET_IMP: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
    static HOOK_ONCE: Once = Once::new();

    const RTLD_DEFAULT: *mut c_void = -2isize as *mut c_void;

    extern "C" {
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }

    pub fn set_kind(kind: OverlayCursor) {
        let value = match kind {
            OverlayCursor::Crosshair => CURSOR_CROSSHAIR,
            OverlayCursor::Camera => CURSOR_CAMERA,
            OverlayCursor::Scroll => CURSOR_SCROLL,
        };
        ACTIVE_CURSOR.store(value, Ordering::Relaxed);
    }

    /// Tell WindowServer whether Lockshot may hold the cursor while it is an
    /// accessory app or while focus is transitioning from the app behind the
    /// overlay. Without this, WindowServer resets the cursor to the background
    /// app's arrow on mouse movement, causing rapid flicker.
    pub unsafe fn set_background_cursor(enable: bool) {
        type CgsDefaultConn = unsafe extern "C" fn() -> u32;
        type CgsSetProp = unsafe extern "C" fn(u32, u32, *const c_void, *const c_void) -> i32;

        let get_conn = dlsym(RTLD_DEFAULT, c"_CGSDefaultConnection".as_ptr());
        let set_prop = dlsym(RTLD_DEFAULT, c"CGSSetConnectionProperty".as_ptr());
        if get_conn.is_null() || set_prop.is_null() {
            return;
        }
        let get_conn: CgsDefaultConn = std::mem::transmute(get_conn);
        let set_prop: CgsSetProp = std::mem::transmute(set_prop);
        let cid = get_conn();
        if cid == 0 {
            return;
        }
        let key = NSString::from_str("SetsCursorInBackground");
        let value = NSNumber::new_bool(enable);
        let _ = set_prop(
            cid,
            cid,
            (&*key as *const NSString).cast(),
            (&*value as *const NSNumber).cast(),
        );
    }

    /// Build an image-backed 32x32pt NSCursor once and keep it for the
    /// lifetime of the app.
    unsafe fn image_cursor(
        cache: &AtomicPtr<AnyObject>,
        png: &[u8],
        hotspot: (f64, f64),
        fallback_sel: Sel,
    ) -> *mut AnyObject {
        let cached = cache.load(Ordering::Relaxed);
        if !cached.is_null() {
            return cached;
        }
        let data = NSData::with_bytes(png);
        let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) else {
            return msg_send![class!(NSCursor), performSelector: fallback_sel];
        };
        image.setSize(NSSize::new(32.0, 32.0));
        let alloc: *mut AnyObject = msg_send![class!(NSCursor), alloc];
        let cursor: *mut AnyObject = msg_send![
            alloc,
            initWithImage: &*image,
            hotSpot: NSPoint::new(hotspot.0, hotspot.1)
        ];
        if cursor.is_null() {
            return msg_send![class!(NSCursor), performSelector: fallback_sel];
        }
        cache.store(cursor, Ordering::Relaxed);
        cursor
    }

    pub(super) unsafe fn camera_cursor() -> *mut AnyObject {
        image_cursor(
            &CAMERA_CURSOR,
            CAMERA_CURSOR_PNG,
            (16.0, 17.0),
            sel!(pointingHandCursor),
        )
    }

    pub(super) unsafe fn scroll_cursor() -> *mut AnyObject {
        image_cursor(
            &SCROLL_CURSOR,
            SCROLL_CURSOR_PNG,
            (16.0, 16.0),
            sel!(crosshairCursor),
        )
    }

    unsafe fn active_cursor_object() -> *mut AnyObject {
        match ACTIVE_CURSOR.load(Ordering::Relaxed) {
            CURSOR_CAMERA => camera_cursor(),
            CURSOR_SCROLL => scroll_cursor(),
            _ => msg_send![class!(NSCursor), crosshairCursor],
        }
    }

    /*
     * While a capture overlay is visible on screen, WebKit and AppKit cursor
     * updates can call `-[NSCursor set]` or `-[NSCursor _reallySet]` with
     * `arrowCursor` asynchronously on mouse movement, causing the pointer to
     * flicker rapidly between the overlay cursor and the arrow. Redirecting
     * `_reallySet` (which `set`, `push`, `pop`, `forceSet`, and internal AppKit
     * cursor updates all route through) to the active overlay cursor only while
     * `OVERLAY_ACTIVE` is true eliminates in-process cursor fighting without
     * affecting the rest of the app.
     */
    unsafe extern "C" fn overlay_cursor_really_set(this: *mut AnyObject, cmd: Sel) {
        let orig_ptr = ORIG_SET_IMP.load(Ordering::Acquire);
        if orig_ptr.is_null() {
            return;
        }
        let orig: unsafe extern "C" fn(*mut AnyObject, Sel) = std::mem::transmute(orig_ptr);
        let target = if OVERLAY_ACTIVE.load(Ordering::Relaxed) {
            let desired = active_cursor_object();
            if !desired.is_null() {
                desired
            } else {
                this
            }
        } else {
            this
        };
        orig(target, cmd);
    }

    fn ensure_cursor_hook() {
        HOOK_ONCE.call_once(|| unsafe {
            let cls = class!(NSCursor);
            let mut method = class_getInstanceMethod(cls, sel!(_reallySet));
            if method.is_null() {
                method = class_getInstanceMethod(cls, sel!(set));
            }
            if method.is_null() {
                return;
            }
            let Some(orig) = method_getImplementation(method) else {
                return;
            };
            ORIG_SET_IMP.store(orig as *mut c_void, Ordering::Release);
            let replacement: Imp = std::mem::transmute(
                overlay_cursor_really_set as unsafe extern "C" fn(*mut AnyObject, Sel),
            );
            let _ = method_setImplementation(method, replacement);
        });
    }

    pub unsafe fn begin_overlay() {
        ensure_cursor_hook();
        OVERLAY_ACTIVE.store(true, Ordering::SeqCst);
        set_background_cursor(true);
    }

    pub fn clear_overlay_flag() -> bool {
        OVERLAY_ACTIVE.swap(false, Ordering::SeqCst)
    }

    pub unsafe fn apply_cursor() {
        let cursor = active_cursor_object();
        if !cursor.is_null() {
            let _: () = msg_send![cursor, set];
        }
    }

    pub unsafe fn apply_cursor_if_needed() {
        let desired = active_cursor_object();
        if desired.is_null() {
            return;
        }
        let current: *mut AnyObject = msg_send![class!(NSCursor), currentCursor];
        if current != desired {
            let _: () = msg_send![desired, set];
        }
    }

    pub unsafe fn reset_arrow() {
        set_background_cursor(false);
        let cursor: *mut AnyObject = msg_send![class!(NSCursor), arrowCursor];
        if !cursor.is_null() {
            let _: () = msg_send![cursor, set];
        }
    }

    pub unsafe fn is_overlay_active(ns_window: *mut AnyObject) -> bool {
        if ns_window.is_null() {
            return false;
        }
        let visible: Bool = msg_send![ns_window, isVisible];
        if !visible.as_bool() {
            return false;
        }
        let alpha: f64 = msg_send![ns_window, alphaValue];
        alpha > 0.01
    }

    unsafe fn adjacent_screens(frame: NSRect) -> (bool, bool) {
        let Some(mtm) = MainThreadMarker::new() else {
            return (false, false);
        };
        let top = frame.origin.y + frame.size.height;
        let right = frame.origin.x + frame.size.width;
        let mut above = false;
        let mut to_right = false;
        for screen in NSScreen::screens(mtm).iter() {
            let s = screen.frame();
            if s.origin.y >= top - 0.5
                && s.origin.x < right
                && s.origin.x + s.size.width > frame.origin.x
            {
                above = true;
            }
            if s.origin.x >= right - 0.5
                && s.origin.y < top
                && s.origin.y + s.size.height > frame.origin.y
            {
                to_right = true;
            }
        }
        (above, to_right)
    }

    /// Pointer position inside `ns_window` (CSS pixels from its top-left), using
    /// AppKit points on both sides so mixed-DPI multi-monitor setups match.
    pub unsafe fn pointer_in_window(ns_window: *mut AnyObject) -> Option<OverlayPointer> {
        if ns_window.is_null() {
            return None;
        }
        let mouse: NSPoint = msg_send![class!(NSEvent), mouseLocation];
        let frame: NSRect = msg_send![ns_window, frame];
        let (screen_above, screen_right) = adjacent_screens(frame);
        point_in_frame(
            (mouse.x, mouse.y),
            (
                frame.origin.x,
                frame.origin.y,
                frame.size.width,
                frame.size.height,
            ),
            screen_above,
            screen_right,
        )
    }

    unsafe fn ensure_first_responder(ns_window: *mut AnyObject, view: *mut AnyObject) {
        if view.is_null() {
            return;
        }
        let current: *mut AnyObject = msg_send![ns_window, firstResponder];
        if current != view {
            let _: Bool = msg_send![ns_window, makeFirstResponder: view];
        }
    }

    /// Activate Lockshot, make this overlay key with its webview as first
    /// responder, and apply the active overlay cursor.
    pub unsafe fn focus_overlay(ns_window: *mut AnyObject, view: *mut AnyObject) {
        if ns_window.is_null() {
            return;
        }
        if !app_is_active() {
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            if !app.is_null() {
                let _: () = msg_send![app, activateIgnoringOtherApps: true];
            }
        }
        let is_key: Bool = msg_send![ns_window, isKeyWindow];
        if !is_key.as_bool() {
            let _: () = msg_send![
                ns_window,
                makeKeyAndOrderFront: std::ptr::null_mut::<AnyObject>()
            ];
        }
        ensure_first_responder(ns_window, view);
        apply_cursor();
    }

    unsafe fn app_is_active() -> bool {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        if app.is_null() {
            return false;
        }
        let active: Bool = msg_send![app, isActive];
        active.as_bool()
    }

    struct CrosshairIvars {
        window: *mut AnyObject,
        view: *mut AnyObject,
    }

    /*
     * Keeps the active overlay cursor over a capture overlay's webview from the
     * moment it appears and across mouse moves, display switches and delayed
     * app activation. `WKWebView` installs its own `WKMouseTrackingObserver`
     * with `NSTrackingCursorUpdate` (without implementing `cursorUpdate:`) and
     * deduplicates CSS cursors across reused hidden pages, so answering both
     * `cursorUpdate:` and `mouseEntered:` / `mouseMoved:` here keeps the
     * overlay cursor from snapping back to an arrow when the mouse moves.
     */
    define_class!(
        #[unsafe(super(objc2::runtime::NSObject))]
        #[name = "LockshotCrosshair"]
        #[ivars = CrosshairIvars]
        struct CrosshairOwner;

        impl CrosshairOwner {
            #[unsafe(method(cursorUpdate:))]
            fn cursor_update(&self, _event: *mut AnyObject) {
                unsafe {
                    if is_overlay_active(self.ivars().window) {
                        apply_cursor();
                    }
                }
            }

            #[unsafe(method(mouseEntered:))]
            fn mouse_entered(&self, _event: *mut AnyObject) {
                unsafe {
                    let CrosshairIvars { window, view } = *self.ivars();
                    if !is_overlay_active(window) {
                        return;
                    }
                    let buttons: usize = msg_send![class!(NSEvent), pressedMouseButtons];
                    let is_key: Bool = msg_send![window, isKeyWindow];
                    if buttons == 0 && (!app_is_active() || !is_key.as_bool()) {
                        focus_overlay(window, view);
                    } else {
                        apply_cursor();
                    }
                }
            }

            #[unsafe(method(mouseMoved:))]
            fn mouse_moved(&self, _event: *mut AnyObject) {
                unsafe {
                    let CrosshairIvars { window, view } = *self.ivars();
                    if !is_overlay_active(window) {
                        return;
                    }
                    let buttons: usize = msg_send![class!(NSEvent), pressedMouseButtons];
                    let is_key: Bool = msg_send![window, isKeyWindow];
                    if buttons == 0 && !is_key.as_bool() {
                        focus_overlay(window, view);
                    } else {
                        apply_cursor_if_needed();
                    }
                }
            }

            #[unsafe(method(mouseExited:))]
            fn mouse_exited(&self, _event: *mut AnyObject) {}

            #[unsafe(method(windowDidBecomeKey:))]
            fn window_did_become_key(&self, _note: *mut AnyObject) {
                unsafe {
                    let CrosshairIvars { window, .. } = *self.ivars();
                    if is_overlay_active(window) && pointer_in_window(window).is_some() {
                        apply_cursor();
                    }
                }
            }

            #[unsafe(method(applicationDidBecomeActive:))]
            fn application_did_become_active(&self, _note: *mut AnyObject) {
                unsafe {
                    let CrosshairIvars { window, view } = *self.ivars();
                    if is_overlay_active(window) && pointer_in_window(window).is_some() {
                        let is_key: Bool = msg_send![window, isKeyWindow];
                        if !is_key.as_bool() {
                            let _: () = msg_send![
                                window,
                                makeKeyAndOrderFront: std::ptr::null_mut::<AnyObject>()
                            ];
                        }
                        ensure_first_responder(window, view);
                        apply_cursor();
                    }
                }
            }
        }
    );

    pub unsafe fn install(ns_window: *mut AnyObject, view: *mut AnyObject) {
        if ns_window.is_null() || view.is_null() {
            return;
        }
        /* Disable legacy WindowServer cursor rects so nothing on the overlay window reverts to arrow. */
        let _: () = msg_send![ns_window, disableCursorRects];
        let _: () = msg_send![ns_window, discardCursorRects];
        /*
         * AppKit does not support NSTrackingActiveAlways with
         * NSTrackingCursorUpdate (NSTrackingArea.h), so split them into two
         * valid tracking areas:
         * 1. Cursor updates whenever Lockshot is active, on any display.
         * 2. Enter/exit/move always, so moving the mouse over an overlay
         *    enforces the overlay cursor and finishes activating if needed.
         */
        /// NSTrackingCursorUpdate | NSTrackingActiveInActiveApp | NSTrackingInVisibleRect
        const CURSOR_OPTIONS: usize = 0x04 | 0x40 | 0x200;
        /// NSTrackingMouseEnteredAndExited | NSTrackingMouseMoved | NSTrackingActiveAlways
        /// | NSTrackingInVisibleRect | NSTrackingEnabledDuringMouseDrag
        const MOVE_OPTIONS: usize = 0x01 | 0x02 | 0x80 | 0x200 | 0x400;

        /* Overlays live for the lifetime of the app; tracking areas do not retain their owner. */
        let this = CrosshairOwner::alloc().set_ivars(CrosshairIvars {
            window: ns_window,
            view,
        });
        let owner: Retained<CrosshairOwner> = msg_send![super(this), init];
        let owner = Retained::into_raw(owner) as *mut AnyObject;

        for options in [CURSOR_OPTIONS, MOVE_OPTIONS] {
            let area: *mut AnyObject = msg_send![class!(NSTrackingArea), alloc];
            let area: *mut AnyObject = msg_send![
                area,
                initWithRect: NSRect::ZERO,
                options: options,
                owner: owner,
                userInfo: std::ptr::null_mut::<AnyObject>()
            ];
            if !area.is_null() {
                let _: () = msg_send![view, addTrackingArea: area];
                let _: () = msg_send![area, release];
            }
        }

        let center: *mut AnyObject = msg_send![class!(NSNotificationCenter), defaultCenter];
        if !center.is_null() {
            let key_name = NSString::from_str("NSWindowDidBecomeKeyNotification");
            let _: () = msg_send![
                center,
                addObserver: owner,
                selector: sel!(windowDidBecomeKey:),
                name: &*key_name,
                object: ns_window
            ];
            let active_name = NSString::from_str("NSApplicationDidBecomeActiveNotification");
            let _: () = msg_send![
                center,
                addObserver: owner,
                selector: sel!(applicationDidBecomeActive:),
                name: &*active_name,
                object: std::ptr::null_mut::<AnyObject>()
            ];
        }
    }
}

/**
 * Show a capture overlay fully transparent before its new frame has rendered.
 * A hidden webview is not repainted by macOS, so showing it straight away
 * could flash the previous capture for a frame (issue #40). Ordering it front
 * without making it key keeps another monitor's slower overlay from stealing
 * focus from the display under the pointer.
 */
#[cfg(target_os = "macos")]
pub async fn show_overlay_hidden(window: &tauri::WebviewWindow) {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    use objc2_app_kit::NSWindowAnimationBehavior;

    let (tx, rx) = std::sync::mpsc::channel();
    let target = window.clone();
    if window
        .run_on_main_thread(move || {
            if let Ok(ns_window) = target.ns_window() {
                let ns_window = ns_window as *mut AnyObject;
                if !ns_window.is_null() {
                    unsafe {
                        let _: () = msg_send![
                            ns_window,
                            setAnimationBehavior: NSWindowAnimationBehavior::None
                        ];
                        let _: () = msg_send![ns_window, setIgnoresMouseEvents: false];
                        let _: () = msg_send![ns_window, setAlphaValue: 0.0_f64];
                        let _: () = msg_send![ns_window, orderFrontRegardless];
                    }
                }
            }
            let _ = tx.send(());
        })
        .is_ok()
    {
        let _ = tauri::async_runtime::spawn_blocking(move || rx.recv()).await;
    }
}

/**
 * Make a capture overlay opaque once its new frame has rendered. If the
 * pointer is over this overlay, activate Lockshot, focus this overlay and its
 * webview, apply the active overlay cursor immediately, and return the pointer
 * position in CSS pixels.
 */
#[cfg(target_os = "macos")]
pub async fn reveal_overlay(window: &tauri::WebviewWindow) -> Option<OverlayPointer> {
    use objc2::msg_send;
    use objc2::runtime::{AnyObject, Bool};

    let (tx, rx) = std::sync::mpsc::channel();
    if window
        .with_webview(move |webview| {
            let point = unsafe {
                let view = webview.inner() as *mut AnyObject;
                let ns_window = webview.ns_window() as *mut AnyObject;
                if ns_window.is_null() {
                    None
                } else {
                    let visible: Bool = msg_send![ns_window, isVisible];
                    if !visible.as_bool() {
                        None
                    } else {
                        let _: () = msg_send![ns_window, setIgnoresMouseEvents: false];
                        let _: () = msg_send![ns_window, setAlphaValue: 1.0_f64];
                        mac_cursor::begin_overlay();
                        if let Some(point) = mac_cursor::pointer_in_window(ns_window) {
                            mac_cursor::focus_overlay(ns_window, view);
                            Some(point)
                        } else {
                            None
                        }
                    }
                }
            };
            let _ = tx.send(point);
        })
        .is_ok()
    {
        tauri::async_runtime::spawn_blocking(move || rx.recv().ok().flatten())
            .await
            .ok()
            .flatten()
    } else {
        None
    }
}

/// Choose which native cursor the capture overlays apply while active.
#[cfg(target_os = "macos")]
pub fn set_overlay_cursor(kind: OverlayCursor) {
    mac_cursor::set_kind(kind);
}

/// Keep the active overlay cursor over a capture overlay from the moment it
/// appears and as the mouse moves. Call once per overlay when it is created.
#[cfg(target_os = "macos")]
pub fn crosshair_over(window: &tauri::WebviewWindow) {
    use objc2::runtime::AnyObject;

    let _ = window.with_webview(|webview| unsafe {
        let view = webview.inner() as *mut AnyObject;
        let ns_window = webview.ns_window() as *mut AnyObject;
        mac_cursor::install(ns_window, view);
    });
}

/// Release the overlay cursor lock and restore the default arrow cursor after
/// hiding capture overlays so the capture cursor never lingers.
#[cfg(target_os = "macos")]
pub fn end_overlay_cursor(app: &tauri::AppHandle, restore: bool) {
    let was_active = mac_cursor::clear_overlay_flag();
    if restore || was_active {
        let _ = app.run_on_main_thread(|| unsafe {
            mac_cursor::reset_arrow();
        });
    }
}

#[cfg(not(target_os = "macos"))]
pub async fn show_overlay_hidden(window: &tauri::WebviewWindow) {
    let _ = window.show();
}

#[cfg(not(target_os = "macos"))]
pub async fn reveal_overlay(_window: &tauri::WebviewWindow) -> Option<OverlayPointer> {
    None
}

#[cfg(not(target_os = "macos"))]
pub fn set_overlay_cursor(_kind: OverlayCursor) {}

#[cfg(not(target_os = "macos"))]
pub fn crosshair_over(_window: &tauri::WebviewWindow) {}

#[cfg(not(target_os = "macos"))]
pub fn end_overlay_cursor(_app: &tauri::AppHandle, _restore: bool) {}

/**
 * Let the main window follow the user between Spaces: when it is shown it
 * moves to the Space they are on, instead of macOS switching them to the
 * Space it was last on. Set once; must run on the main thread.
 */
#[cfg(target_os = "macos")]
pub fn follow_active_space(window: &tauri::WebviewWindow) {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;

    /// NSWindowCollectionBehaviorMoveToActiveSpace
    const MOVE_TO_ACTIVE_SPACE: usize = 1 << 1;
    let Ok(ns_window) = window.ns_window() else {
        return;
    };
    let ns_window = ns_window as *mut AnyObject;
    if ns_window.is_null() {
        return;
    }
    unsafe {
        let behavior: usize = msg_send![ns_window, collectionBehavior];
        let _: () = msg_send![ns_window, setCollectionBehavior: behavior | MOVE_TO_ACTIVE_SPACE];
    }
}

#[cfg(not(target_os = "macos"))]
pub fn follow_active_space(_window: &tauri::WebviewWindow) {}

/**
 * macOS: drag the main window from its real `LeftMouseDown` event instead of
 * Tauri/tao's `data-tauri-drag-region`.
 *
 * `data-tauri-drag-region` invokes `start_dragging` asynchronously over WebKit
 * IPC, and tao passes whatever `NSApp.currentEvent` happens to be sitting on
 * the run loop into `-[NSWindow performWindowDragWithEvent:]`. Right after a
 * screenshot or Cmd+Tabbing back to Lockshot, `currentEvent` can be an
 * activation/focus event (`AppKitDefined`, `FlagsChanged`, or macOS's `0x15`
 * event where tao synthesizes a click with screen coordinates instead of
 * window-local ones), causing AppKit to snap the window's top-left corner to
 * the cursor (issue #53).
 *
 * Recording each real `LeftMouseDown` on `main` synchronously on the main
 * thread guarantees `performWindowDragWithEvent:` only ever sees a live,
 * verified press belonging to `main` (and does nothing if the button is
 * already back up).
 */
#[cfg(target_os = "macos")]
mod mac_window_drag {
    use std::cell::RefCell;
    use std::ptr::NonNull;
    use std::time::{Duration, Instant};

    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send, MainThreadMarker, Message};
    use objc2_app_kit::{NSEvent, NSEventMask, NSEventType, NSScreen, NSWindow};
    use objc2_foundation::{NSPoint, NSRect};
    use tauri::{AppHandle, WebviewWindow};

    struct MainPress {
        event: Retained<NSEvent>,
        window_num: isize,
        frame: NSRect,
        at: Instant,
        is_child: bool,
    }

    struct ChildDrag {
        app: AppHandle,
        main: Retained<NSWindow>,
        start_mouse: NSPoint,
        start_frame: NSRect,
        local_monitor: Option<Retained<AnyObject>>,
        global_monitor: Option<Retained<AnyObject>>,
    }

    thread_local! {
        static MONITOR: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
        static LAST_PRESS: RefCell<Option<MainPress>> = const { RefCell::new(None) };
        static CHILD_DRAG: RefCell<Option<ChildDrag>> = const { RefCell::new(None) };
    }

    fn end_child_drag() {
        let Some(drag) = CHILD_DRAG.with(|slot| slot.borrow_mut().take()) else {
            return;
        };
        // SAFETY: called on the main thread with live monitor handles from NSEvent.
        unsafe {
            if let Some(m) = drag.local_monitor {
                let _: () = msg_send![class!(NSEvent), removeMonitor: &*m];
            }
            if let Some(m) = drag.global_monitor {
                let _: () = msg_send![class!(NSEvent), removeMonitor: &*m];
            }
            let closed_hand: *mut AnyObject = msg_send![class!(NSCursor), closedHandCursor];
            let current: *mut AnyObject = msg_send![class!(NSCursor), currentCursor];
            if !closed_hand.is_null() && current == closed_hand {
                let arrow: *mut AnyObject = msg_send![class!(NSCursor), arrowCursor];
                if !arrow.is_null() {
                    let _: () = msg_send![arrow, set];
                }
            }
        }
        crate::toolbar::update(&drag.app);
    }

    fn step_child_drag() {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        if NSEvent::pressedMouseButtons() & 1 == 0 {
            end_child_drag();
            return;
        }
        let state = CHILD_DRAG.with(|slot| {
            slot.borrow()
                .as_ref()
                .map(|drag| (drag.main.clone(), drag.start_mouse, drag.start_frame))
        });
        let Some((main, start_mouse, start_frame)) = state else {
            return;
        };
        let cur = NSEvent::mouseLocation();
        let mut origin = NSPoint::new(
            start_frame.origin.x + (cur.x - start_mouse.x),
            start_frame.origin.y + (cur.y - start_mouse.y),
        );
        /* Keep the editor's top edge below the menu bar on the pointer's screen. */
        for screen in NSScreen::screens(mtm) {
            let f = screen.frame();
            if cur.x >= f.origin.x
                && cur.x <= f.origin.x + f.size.width
                && cur.y >= f.origin.y
                && cur.y <= f.origin.y + f.size.height
            {
                let vis = screen.visibleFrame();
                let max_y = vis.origin.y + vis.size.height - start_frame.size.height;
                if origin.y > max_y {
                    origin.y = max_y;
                }
                break;
            }
        }
        main.setFrameOrigin(origin);
    }

    fn same_rect(a: NSRect, b: NSRect) -> bool {
        (a.origin.x - b.origin.x).abs() < 1.0
            && (a.origin.y - b.origin.y).abs() < 1.0
            && (a.size.width - b.size.width).abs() < 1.0
            && (a.size.height - b.size.height).abs() < 1.0
    }

    pub fn install(window: &WebviewWindow) {
        let target = window.clone();
        let _ = window.run_on_main_thread(move || {
            if MONITOR.with(|m| m.borrow().is_some()) {
                return;
            }
            let Ok(ptr) = target.ns_window() else {
                return;
            };
            let Some(main_window) = (unsafe { Retained::retain(ptr as *mut NSWindow) }) else {
                return;
            };
            let handler = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
                let event_ref = unsafe { event.as_ref() };
                if event_ref.r#type() == NSEventType::LeftMouseDown {
                    let main_num = main_window.windowNumber();
                    let event_num = event_ref.windowNumber();
                    if main_num > 0 && event_num == main_num {
                        let frame = main_window.frame();
                        LAST_PRESS.with(|slot| {
                            *slot.borrow_mut() = Some(MainPress {
                                event: event_ref.retain(),
                                window_num: event_num,
                                frame,
                                at: Instant::now(),
                                is_child: false,
                            });
                        });
                    } else if event_num > 0 {
                        /* Also record presses on child panels (e.g. the floating top bar)
                        so dragging the floating bar drags the editor and all panels together. */
                        let event_win: *mut AnyObject = unsafe { msg_send![event_ref, window] };
                        if !event_win.is_null() {
                            let parent: *mut AnyObject =
                                unsafe { msg_send![&*event_win, parentWindow] };
                            let main_ptr = (&*main_window as *const NSWindow) as *mut AnyObject;
                            if parent == main_ptr {
                                let child = unsafe { &*(event_win as *const NSWindow) };
                                let frame = child.frame();
                                LAST_PRESS.with(|slot| {
                                    *slot.borrow_mut() = Some(MainPress {
                                        event: event_ref.retain(),
                                        window_num: event_num,
                                        frame,
                                        at: Instant::now(),
                                        is_child: true,
                                    });
                                });
                            }
                        }
                    }
                }
                event.as_ptr()
            });
            if let Some(monitor) = unsafe {
                NSEvent::addLocalMonitorForEventsMatchingMask_handler(
                    NSEventMask::LeftMouseDown,
                    &handler,
                )
            } {
                MONITOR.with(|m| *m.borrow_mut() = Some(monitor));
            }
        });
    }

    pub fn start(app: &AppHandle, main: &WebviewWindow, caller: &WebviewWindow) {
        let app_handle = app.clone();
        let main_target = main.clone();
        let caller_target = caller.clone();
        let _ = main.run_on_main_thread(move || {
            if NSEvent::pressedMouseButtons() & 1 == 0 {
                LAST_PRESS.with(|slot| *slot.borrow_mut() = None);
                return;
            }
            if main_target.is_fullscreen().unwrap_or(false) {
                return;
            }
            let (Ok(main_ptr), Ok(caller_ptr)) =
                (main_target.ns_window(), caller_target.ns_window())
            else {
                return;
            };
            let (Some(main_ns), Some(caller_ns)) = (
                unsafe { Retained::retain(main_ptr as *mut NSWindow) },
                unsafe { Retained::retain(caller_ptr as *mut NSWindow) },
            ) else {
                return;
            };
            if !main_ns.isVisible() {
                return;
            }
            let Some(press) = LAST_PRESS.with(|slot| slot.borrow_mut().take()) else {
                return;
            };
            let caller_frame = caller_ns.frame();
            let caller_num = caller_ns.windowNumber();
            if caller_num <= 0
                || press.at.elapsed() > Duration::from_secs(5)
                || press.window_num != caller_num
                || !same_rect(press.frame, caller_frame)
            {
                return;
            }
            let loc = press.event.locationInWindow();
            if loc.x < 0.0
                || loc.y < 0.0
                || loc.x > caller_frame.size.width
                || loc.y > caller_frame.size.height
            {
                return;
            }
            if !press.is_child {
                main_ns.performWindowDragWithEvent(&press.event);
                crate::toolbar::update(&app_handle);
                return;
            }
            /*
             * Dragging from the floating top bar: track LeftMouseDragged/Up
             * non-blockingly via NSEvent monitors so the main run loop flushes
             * every frame live at 120Hz (blocking inside run_on_main_thread
             * defers CoreAnimation commits until mouse-up).
             */
            end_child_drag();
            // SAFETY: running on the main thread; show closed-hand while dragging the bar.
            unsafe {
                let closed_hand: *mut AnyObject = msg_send![class!(NSCursor), closedHandCursor];
                if !closed_hand.is_null() {
                    let _: () = msg_send![closed_hand, set];
                }
            }
            let start_mouse = NSEvent::mouseLocation();
            let start_frame = main_ns.frame();

            let local_handler = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
                let event_ref = unsafe { event.as_ref() };
                match event_ref.r#type() {
                    NSEventType::LeftMouseDragged => {
                        step_child_drag();
                        std::ptr::null_mut()
                    }
                    NSEventType::LeftMouseUp => {
                        end_child_drag();
                        event.as_ptr()
                    }
                    _ => event.as_ptr(),
                }
            });
            let global_handler = RcBlock::new(move |event: NonNull<NSEvent>| {
                let event_ref = unsafe { event.as_ref() };
                match event_ref.r#type() {
                    NSEventType::LeftMouseDragged => step_child_drag(),
                    NSEventType::LeftMouseUp => end_child_drag(),
                    _ => {}
                }
            });
            let mask = NSEventMask::LeftMouseDragged | NSEventMask::LeftMouseUp;
            let local_monitor = unsafe {
                NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &local_handler)
            };
            let global_monitor =
                NSEvent::addGlobalMonitorForEventsMatchingMask_handler(mask, &global_handler);
            CHILD_DRAG.with(|slot| {
                *slot.borrow_mut() = Some(ChildDrag {
                    app: app_handle,
                    main: main_ns,
                    start_mouse,
                    start_frame,
                    local_monitor,
                    global_monitor,
                });
            });
        });
    }
}

/// Start recording real left-mouse presses on the main window (macOS).
#[cfg(target_os = "macos")]
pub fn install_window_drag(window: &tauri::WebviewWindow) {
    mac_window_drag::install(window);
}

#[cfg(not(target_os = "macos"))]
pub fn install_window_drag(_window: &tauri::WebviewWindow) {}

/// Begin dragging the main window from a verified `LeftMouseDown` event on `main` or a child panel.
#[cfg(target_os = "macos")]
pub fn start_window_drag(
    app: &tauri::AppHandle,
    main: &tauri::WebviewWindow,
    caller: &tauri::WebviewWindow,
) {
    mac_window_drag::start(app, main, caller);
}

#[cfg(not(target_os = "macos"))]
pub fn start_window_drag(
    _app: &tauri::AppHandle,
    main: &tauri::WebviewWindow,
    _caller: &tauri::WebviewWindow,
) {
    let _ = main.start_dragging();
}

/**
 * Windows: a hidden window stays on the virtual desktop it was last shown
 * on, and showing it switches the user over there. Move it to the desktop
 * of the window in front (the app they captured, or the one they were in)
 * first. Leaves it alone when it is already on the current desktop or that
 * desktop cannot be told. Must run on the main thread, where COM is set up.
 */
#[cfg(target_os = "windows")]
pub fn move_to_current_desktop(window: &tauri::WebviewWindow) {
    use windows::core::GUID;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
    use windows::Win32::UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager};
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

    let Ok(handle) = window.hwnd() else {
        return;
    };
    let hwnd = HWND(handle.0 as _);
    unsafe {
        let Ok(manager) =
            CoCreateInstance::<_, IVirtualDesktopManager>(&VirtualDesktopManager, None, CLSCTX_ALL)
        else {
            return;
        };
        if manager
            .IsWindowOnCurrentVirtualDesktop(hwnd)
            .map_or(true, |on| on.as_bool())
        {
            return;
        }
        let front = GetForegroundWindow();
        if front.is_invalid() || front == hwnd {
            return;
        }
        match manager.GetWindowDesktopId(front) {
            Ok(desktop) if desktop != GUID::zeroed() => {
                let _ = manager.MoveWindowToDesktop(hwnd, &desktop);
            }
            _ => {}
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn move_to_current_desktop(_window: &tauri::WebviewWindow) {}

/**
 * Put the app icon back on the Dock after switching from menu-bar-only to a
 * regular app. Bundled builds get it from the .app; an unbundled dev binary
 * only has the icon Tauri set at launch, which macOS drops while the app is
 * an accessory. Must run on the main thread.
 */
#[cfg(target_os = "macos")]
pub fn restore_dock_icon() {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};

    // The macOS squircle icon, the same one the bundled .app shows.
    let bytes: &[u8] = include_bytes!("../icons/icon.icns");
    unsafe {
        let data: *mut AnyObject = msg_send![
            class!(NSData),
            dataWithBytes: bytes.as_ptr() as *const std::ffi::c_void,
            length: bytes.len()
        ];
        if data.is_null() {
            return;
        }
        let image: *mut AnyObject = msg_send![class!(NSImage), alloc];
        let image: *mut AnyObject = msg_send![image, initWithData: data];
        if image.is_null() {
            return;
        }
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let _: () = msg_send![app, setApplicationIconImage: image];
    }
}

/**
 * Bring Lockshot from menu-bar-only (`Accessory`) to `Regular` in a way
 * macOS's Dock / Cmd+Tab switcher actually registers before `show` activates
 * the window.
 *
 * A capture's overlay activates Lockshot while it is an accessory, and
 * `[NSApp deactivate]` alone does not hand frontmost ownership to another
 * process. So Dock adds the newly-Regular process at the far right of Cmd+Tab
 * and never sees a `OtherApp -> Lockshot` activation afterward.
 *
 * When already `Regular`, runs `show` immediately on the main thread. When
 * `Accessory`, yields/activates Dock (falling back to the app that was
 * frontmost before the capture) until Lockshot is genuinely no longer
 * frontmost, switches to `Regular`, lets Dock register the foreground
 * process, and then shows and activates the editor window.
 */
#[cfg(target_os = "macos")]
mod mac_activation {
    use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use objc2::runtime::{AnyObject, Bool, Sel};
    use objc2::{class, msg_send};
    use objc2_foundation::NSString;
    use tauri::AppHandle;

    /// NSApplicationActivationPolicyRegular
    const REGULAR: isize = 0;
    /// NSApplicationActivateIgnoringOtherApps
    const IGNORING_OTHER_APPS: usize = 1 << 1;

    static GENERATION: AtomicU64 = AtomicU64::new(0);
    static PREV_APP_PID: AtomicI32 = AtomicI32::new(0);

    pub fn cancel() {
        GENERATION.fetch_add(1, Ordering::SeqCst);
    }

    fn frontmost_pid() -> i32 {
        unsafe {
            let ws: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
            if ws.is_null() {
                return 0;
            }
            let front: *mut AnyObject = msg_send![ws, frontmostApplication];
            if front.is_null() {
                return 0;
            }
            msg_send![front, processIdentifier]
        }
    }

    pub fn remember_frontmost() {
        let my_pid = std::process::id() as i32;
        let pid = frontmost_pid();
        if pid > 0 && pid != my_pid {
            PREV_APP_PID.store(pid, Ordering::SeqCst);
        }
    }

    fn policy_and_active() -> (isize, bool) {
        unsafe {
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            if app.is_null() {
                return (REGULAR, false);
            }
            let policy: isize = msg_send![app, activationPolicy];
            let active: Bool = msg_send![app, isActive];
            (policy, active.as_bool())
        }
    }

    fn yield_and_activate(target: *mut AnyObject) -> bool {
        if target.is_null() {
            return false;
        }
        unsafe {
            let ns_app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            if !ns_app.is_null() {
                let responds: Bool = msg_send![
                    ns_app,
                    respondsToSelector: Sel::register(c"yieldActivationToApplication:")
                ];
                if responds.as_bool() {
                    let _: () = msg_send![ns_app, yieldActivationToApplication: target];
                }
            }
            let ok: Bool = msg_send![target, activateWithOptions: IGNORING_OTHER_APPS];
            ok.as_bool()
        }
    }

    fn hand_off_to_dock() -> bool {
        unsafe {
            let bid = NSString::from_str("com.apple.dock");
            let apps: *mut AnyObject = msg_send![
                class!(NSRunningApplication),
                runningApplicationsWithBundleIdentifier: &*bid
            ];
            if apps.is_null() {
                return false;
            }
            let count: usize = msg_send![apps, count];
            if count == 0 {
                return false;
            }
            let dock: *mut AnyObject = msg_send![apps, objectAtIndex: 0usize];
            yield_and_activate(dock)
        }
    }

    fn hand_off_to_prev() -> bool {
        let prev_pid = PREV_APP_PID.load(Ordering::SeqCst);
        let my_pid = std::process::id() as i32;
        if prev_pid <= 0 || prev_pid == my_pid {
            return false;
        }
        unsafe {
            let prev: *mut AnyObject = msg_send![
                class!(NSRunningApplication),
                runningApplicationWithProcessIdentifier: prev_pid
            ];
            yield_and_activate(prev)
        }
    }

    fn is_still_frontmost() -> bool {
        let my_pid = std::process::id() as i32;
        let active = unsafe {
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            if app.is_null() {
                false
            } else {
                let active: Bool = msg_send![app, isActive];
                active.as_bool()
            }
        };
        active || frontmost_pid() == my_pid
    }

    fn set_regular_now() {
        unsafe {
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            if !app.is_null() {
                let _: Bool = msg_send![app, setActivationPolicy: REGULAR];
            }
        }
        if cfg!(debug_assertions) {
            super::restore_dock_icon();
        }
    }

    pub(super) fn activate_self_now() {
        unsafe {
            let current: *mut AnyObject =
                msg_send![class!(NSRunningApplication), currentApplication];
            if !current.is_null() {
                let _: Bool = msg_send![current, activateWithOptions: IGNORING_OTHER_APPS];
            }
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            if !app.is_null() {
                let _: () = msg_send![app, activateIgnoringOtherApps: true];
            }
        }
    }

    fn wait_until_not_frontmost(bg: &AppHandle, gen: u64, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if GENERATION.load(Ordering::SeqCst) != gen {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
            let (tx, rx) = mpsc::channel();
            if bg
                .run_on_main_thread(move || {
                    let _ = tx.send(is_still_frontmost());
                })
                .is_err()
            {
                return false;
            }
            if rx.recv_timeout(Duration::from_millis(100)).ok() == Some(false) {
                return true;
            }
        }
        false
    }

    pub fn promote_then<F>(app: &AppHandle, show: F)
    where
        F: FnOnce() + Send + 'static,
    {
        let gen = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            if GENERATION.load(Ordering::SeqCst) != gen {
                return;
            }
            remember_frontmost();
            let (policy, active) = policy_and_active();
            let my_pid = std::process::id() as i32;
            let front = frontmost_pid();
            let need_handoff = active || front == my_pid;
            if policy == REGULAR {
                show();
                return;
            }
            if need_handoff {
                let _ = hand_off_to_dock();
            } else {
                set_regular_now();
            }
            let bg = handle.clone();
            std::thread::spawn(move || {
                if need_handoff {
                    let stepped_back =
                        wait_until_not_frontmost(&bg, gen, Duration::from_millis(80));
                    if !stepped_back && GENERATION.load(Ordering::SeqCst) == gen {
                        let (tx, rx) = mpsc::channel();
                        if bg
                            .run_on_main_thread(move || {
                                let ok = hand_off_to_prev();
                                let _ = tx.send(ok);
                            })
                            .is_ok()
                            && rx.recv_timeout(Duration::from_millis(100)).ok() == Some(true)
                        {
                            let _ = wait_until_not_frontmost(&bg, gen, Duration::from_millis(160));
                        }
                    }
                    if GENERATION.load(Ordering::SeqCst) != gen {
                        return;
                    }
                    /* Now inactive: promote to Regular so Dock adds it before we reactivate. */
                    let (tx, rx) = mpsc::channel();
                    if bg
                        .run_on_main_thread(move || {
                            if GENERATION.load(Ordering::SeqCst) == gen {
                                set_regular_now();
                            }
                            let _ = tx.send(());
                        })
                        .is_err()
                    {
                        return;
                    }
                    let _ = rx.recv_timeout(Duration::from_millis(100));
                }
                /* Let Dock finish registering the Regular process before activating it. */
                std::thread::sleep(Duration::from_millis(120));
                if GENERATION.load(Ordering::SeqCst) != gen {
                    return;
                }
                let _ = bg.run_on_main_thread(move || {
                    if GENERATION.load(Ordering::SeqCst) != gen {
                        return;
                    }
                    show();
                    activate_self_now();
                });
            });
        });
    }
}

/// Remember the currently frontmost non-Lockshot app before an overlay steals focus (macOS).
#[cfg(target_os = "macos")]
pub fn remember_frontmost_app() {
    mac_activation::remember_frontmost();
}

#[cfg(not(target_os = "macos"))]
pub fn remember_frontmost_app() {}

/// Cancel any in-flight `promote_to_regular_then` handoff (e.g. on `hide_main`).
#[cfg(target_os = "macos")]
pub fn cancel_show_main() {
    mac_activation::cancel();
}

#[cfg(not(target_os = "macos"))]
pub fn cancel_show_main() {}

/// Ensure the app is a `Regular` app (waiting for macOS Dock/WindowServer when
/// transitioning from `Accessory`), then run `show` on the main thread.
#[cfg(target_os = "macos")]
pub fn promote_to_regular_then<F>(app: &tauri::AppHandle, show: F)
where
    F: FnOnce() + Send + 'static,
{
    mac_activation::promote_then(app, show);
}

#[cfg(not(target_os = "macos"))]
pub fn promote_to_regular_then<F>(app: &tauri::AppHandle, show: F)
where
    F: FnOnce() + Send + 'static,
{
    let _ = app.run_on_main_thread(show);
}

/**
 * Order the main window onto the screen fully transparent on macOS so WebKit
 * lays out, resizes, and paints the new screenshot before the user sees it
 * (issue #69). Must be called on the main thread.
 */
#[cfg(target_os = "macos")]
pub fn show_main_hidden(window: &tauri::WebviewWindow) {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;

    if let Ok(ptr) = window.ns_window() {
        let ns_window = ptr as *mut AnyObject;
        if !ns_window.is_null() {
            unsafe {
                let _: () = msg_send![ns_window, setAlphaValue: 0.0_f64];
                let _: () = msg_send![ns_window, orderFrontRegardless];
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub fn show_main_hidden(_window: &tauri::WebviewWindow) {}

/// Make the main window opaque, bring it to the front, and focus it once its
/// capture frame has rendered. Must be called on the main thread.
#[cfg(target_os = "macos")]
pub fn reveal_main_window(window: &tauri::WebviewWindow) {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;

    if let Ok(ptr) = window.ns_window() {
        let ns_window = ptr as *mut AnyObject;
        if !ns_window.is_null() {
            unsafe {
                let _: () = msg_send![ns_window, setAlphaValue: 1.0_f64];
                let _: () = msg_send![ns_window, invalidateShadow];
            }
        }
    }
    let _ = window.show();
    let _ = window.set_focus();
    mac_activation::activate_self_now();
}

#[cfg(not(target_os = "macos"))]
pub fn reveal_main_window(window: &tauri::WebviewWindow) {
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
}

/// Restore full opacity on the main window (for normal shows and after hiding
/// so an earlier deferred capture reveal can never leave it invisible).
/// Must be called on the main thread.
#[cfg(target_os = "macos")]
pub fn ensure_main_opaque(window: &tauri::WebviewWindow) {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;

    if let Ok(ptr) = window.ns_window() {
        let ns_window = ptr as *mut AnyObject;
        if !ns_window.is_null() {
            unsafe {
                let _: () = msg_send![ns_window, setAlphaValue: 1.0_f64];
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub fn ensure_main_opaque(_window: &tauri::WebviewWindow) {}

/**
 * Give an unbundled dev binary its proper name in Cmd+Tab, the Dock and
 * Activity Monitor. LaunchServices names it after the executable file and
 * does not reliably read the Info.plist Tauri embeds, so the app switcher
 * shows "lockshot" or "exec". Bundled builds get the name from the .app.
 * Uses the same private LaunchServices call as Chromium's SetProcessName,
 * looked up at runtime so nothing private is linked.
 */
#[cfg(all(target_os = "macos", debug_assertions))]
pub fn set_dev_display_name(name: &str) {
    use std::ffi::{c_char, c_int, c_void, CString};

    type CFTypeRef = *const c_void;
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFStringCreateWithCString(
            alloc: CFTypeRef,
            s: *const c_char,
            encoding: u32,
        ) -> CFTypeRef;
        fn CFRelease(cf: CFTypeRef);
    }
    extern "C" {
        fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }
    const RTLD_LAZY: c_int = 1;
    const UTF8: u32 = 0x0800_0100;
    /// kLSDefaultSessionID
    const SESSION: c_int = -2;

    unsafe {
        let path = c"/System/Library/Frameworks/CoreServices.framework/CoreServices";
        let lib = dlopen(path.as_ptr(), RTLD_LAZY);
        if lib.is_null() {
            return;
        }
        let get_asn = dlsym(lib, c"_LSGetCurrentApplicationASN".as_ptr());
        let set_item = dlsym(lib, c"_LSSetApplicationInformationItem".as_ptr());
        let key = dlsym(lib, c"_kLSDisplayNameKey".as_ptr()) as *const CFTypeRef;
        if get_asn.is_null() || set_item.is_null() || key.is_null() {
            return;
        }
        let get_asn: extern "C" fn() -> CFTypeRef = std::mem::transmute(get_asn);
        let set_item: extern "C" fn(c_int, CFTypeRef, CFTypeRef, CFTypeRef, *mut CFTypeRef) -> i32 =
            std::mem::transmute(set_item);
        let asn = get_asn();
        let Ok(cname) = CString::new(name) else {
            return;
        };
        let value = CFStringCreateWithCString(std::ptr::null(), cname.as_ptr(), UTF8);
        if asn.is_null() || value.is_null() {
            return;
        }
        set_item(SESSION, asn, *key, value, std::ptr::null_mut());
        CFRelease(value);
    }
}

/// The page in the OS settings for each thing the setup guide points at.
pub fn settings_url(target: &str) -> Option<&'static str> {
    match (os_name(), target) {
        ("macos", "screen-recording") => {
            Some("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture")
        }
        ("macos", "accessibility") => {
            Some("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
        }
        ("macos", "keyboard-shortcuts") => {
            Some("x-apple.systempreferences:com.apple.preference.keyboard?Shortcuts")
        }
        ("windows", "keyboard-shortcuts") => Some("ms-settings:easeofaccess-keyboard"),
        ("windows", "screen-recording") => Some("ms-settings:privacy-graphicscaptureprogrammatic"),
        _ => None,
    }
}

/// Run with --ignored and LOCKSHOT_MOVER set to a program that posts a
/// mouse move to the x and y it is given: while held, a move from another
/// process (as the mouse's own are) must not move the pointer, and
/// Lockshot's own must.
#[cfg(all(test, target_os = "macos"))]
mod lock_check {
    #[test]
    #[ignore]
    fn holds_the_pointer_against_other_moves() {
        use enigo::{Coordinate, Enigo, Mouse, Settings};
        let mover = std::env::var("LOCKSHOT_MOVER").expect("LOCKSHOT_MOVER");
        let at = |s: &str| {
            std::thread::sleep(std::time::Duration::from_millis(300));
            let p = unsafe {
                let e = super::mac::CGEventCreate(std::ptr::null());
                let p = super::mac::CGEventGetLocation(e);
                super::mac::CFRelease(e as *const _);
                p
            };
            eprintln!("{s}: pointer at {:.0}, {:.0}", p.x, p.y);
            (p.x.round() as i32, p.y.round() as i32)
        };
        assert!(super::lock_pointer(400, 400), "not locked");
        let held = at("held");
        std::process::Command::new(&mover)
            .args(["900", "700"])
            .status()
            .unwrap();
        let after_other = at("after another process moved it");
        let mut enigo = Enigo::new(&Settings::default()).unwrap();
        enigo.move_mouse(600, 500, Coordinate::Abs).unwrap();
        let after_own = at("after Lockshot moved it");
        super::lock_pointer(600, 500);
        std::thread::sleep(std::time::Duration::from_millis(1500));
        super::unlock_pointer();
        std::process::Command::new(&mover)
            .args(["700", "450"])
            .status()
            .unwrap();
        let freed = at("after unlock, another process moved it");
        assert_eq!(held, (400, 400));
        assert_eq!(after_other, (400, 400));
        assert_eq!(after_own, (600, 500));
        assert_eq!(freed, (700, 450));
    }
}

#[cfg(test)]
mod overlay_pointer_tests {
    use super::{point_in_frame, OverlayPointer};

    #[test]
    fn converts_bottom_left_appkit_point_to_top_left_css_pixels() {
        let p = point_in_frame((200.0, 700.0), (0.0, 0.0, 1512.0, 982.0), false, false);
        assert_eq!(p, Some(OverlayPointer { x: 200.0, y: 282.0 }));
    }

    #[test]
    fn matches_secondary_displays_with_negative_or_offset_origins() {
        let left = (-1920.0, 0.0, 1920.0, 1080.0);
        let right = (0.0, 0.0, 1512.0, 982.0);
        assert_eq!(
            point_in_frame((-100.0, 100.0), left, false, true),
            Some(OverlayPointer {
                x: 1820.0,
                y: 980.0
            })
        );
        assert_eq!(point_in_frame((-100.0, 100.0), right, false, false), None);
        /* Shared edge belongs only to the display whose origin starts there. */
        assert_eq!(point_in_frame((0.0, 100.0), left, false, true), None);
        assert_eq!(
            point_in_frame((0.0, 100.0), right, false, false),
            Some(OverlayPointer { x: 0.0, y: 882.0 })
        );
    }

    #[test]
    fn includes_outer_edges_unless_another_screen_sits_there() {
        let frame = (0.0, 0.0, 1512.0, 982.0);
        assert_eq!(
            point_in_frame((1400.0, 982.0), frame, false, false),
            Some(OverlayPointer { x: 1400.0, y: 0.0 })
        );
        assert_eq!(point_in_frame((1400.0, 982.0), frame, true, false), None);
        assert_eq!(
            point_in_frame((1512.0, 500.0), frame, false, false),
            Some(OverlayPointer {
                x: 1512.0,
                y: 482.0
            })
        );
        assert_eq!(point_in_frame((1512.0, 500.0), frame, false, true), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn builds_custom_overlay_cursors_from_embedded_pngs() {
        let camera = unsafe { super::mac_cursor::camera_cursor() };
        assert!(!camera.is_null());
        let scroll = unsafe { super::mac_cursor::scroll_cursor() };
        assert!(!scroll.is_null());
        assert_ne!(camera, scroll);
    }
}

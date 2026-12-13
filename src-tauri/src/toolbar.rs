//! The editor's panels floating in windows of their own beside the editor
//! window (macOS): the tool column just left of it and the file icon just
//! right of it, both centered top to bottom, and the zoom bar just below it,
//! centered left to right.
//!
//! Each floats while the editor shows a capture and there is room for it on
//! that screen. It goes back inside the editor when the editor is maximized,
//! full screen, minimized or hidden, or too near the screen's edge on that
//! side. The page in the editor draws a panel itself whenever this says it
//! isn't floating.
//!
//! Each window is a child of the editor's, so macOS moves it along with the
//! editor in the same frame; resizing the editor re-centers it. They never
//! take the keyboard, so shortcuts keep going to the editor, and they take the
//! first click even while Lockshot is in the background.

use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

/// The event telling the editor which panels float (the rest sit inside it).
const FLOATING_EVENT: &str = "panel-floating";
/// Minimum room between a floating panel and the screen edge before it docks inside the editor.
const EDGE_MARGIN: f64 = 12.0;
/// The space between a panel and the editor window.
const GAP: f64 = 12.0;
/// The floating file icon's menu window. Its page counts the space the menu
/// leaves beside the icon into its anchor.
const MENU_LABEL: &str = "filemenu";
/// The pointer over a floating window, in its page's points.
#[cfg(target_os = "macos")]
const POINTER_EVENT: &str = "panel-pointer";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Panel {
    /// The tool column, left of the editor.
    Tools,
    /// The zoom bar, below the editor.
    Zoom,
    /// The draggable file icon, right of the editor.
    File,
}

impl Panel {
    const ALL: [Panel; 3] = [Panel::Tools, Panel::Zoom, Panel::File];

    fn index(self) -> usize {
        self as usize
    }

    /// Its window's label, which also tells the page which panel to draw.
    fn label(self) -> &'static str {
        match self {
            Panel::Tools => "toolbar",
            Panel::Zoom => "zoombar",
            Panel::File => "filebar",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Panel::Tools => "Lockshot Tools",
            Panel::Zoom => "Lockshot Zoom",
            Panel::File => "Lockshot File",
        }
    }
}

/// Which panels float, as the editor's page gets it.
#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct Floating {
    tools: bool,
    zoom: bool,
    file: bool,
}

impl Floating {
    fn of(panels: &[Layout; 3]) -> Floating {
        Floating {
            tools: panels[Panel::Tools.index()].floating,
            zoom: panels[Panel::Zoom.index()].floating,
            file: panels[Panel::File.index()].floating,
        }
    }
}

#[derive(Default)]
pub struct ToolbarState(Mutex<State>);

#[derive(Default)]
struct State {
    /// The editor is showing a capture, so it has panels to show.
    wanted: bool,
    panels: [Layout; 3],
    /// The floating file icon's menu, while open: its window's size, and
    /// where the menu's right middle is in it, in points.
    menu: Option<MenuLayout>,
    /// Where the menu's window was last put, while it shows.
    menu_shown: Option<Shown>,
}

#[derive(Clone, Copy, Deserialize)]
pub struct MenuLayout {
    size: (f64, f64),
    anchor: (f64, f64),
}

#[derive(Default, Clone, Copy)]
struct Layout {
    floating: bool,
    /// The panel's size, and the size its page needs with any menu open,
    /// shadows and padding included, in points.
    island: (f64, f64),
    content: (f64, f64),
    /// Where the panel sits in its window, from the window's top left. Menus
    /// open over the editor, so a menu of the file icon's grows its window to
    /// the left and up, around the icon.
    origin: (f64, f64),
    /// Where the window was last put, relative to the editor's top left, and
    /// its size, while it is showing. macOS carries it along with the editor,
    /// so while this holds there is nothing to move.
    shown: Option<Shown>,
}

#[derive(Clone, Copy)]
struct Shown {
    offset: (f64, f64),
    size: (f64, f64),
}

impl Shown {
    fn same(&self, other: &Shown) -> bool {
        let near = |a: f64, b: f64| (a - b).abs() < 0.5;
        near(self.offset.0, other.offset.0)
            && near(self.offset.1, other.offset.1)
            && near(self.size.0, other.size.0)
            && near(self.size.1, other.size.1)
    }
}

/// Whether the editor wants its panels (it is showing a capture). Returns
/// which of them float.
#[tauri::command]
pub fn toolbar_want(app: AppHandle, want: bool) -> Floating {
    {
        let state = app.state::<ToolbarState>();
        state.0.lock().unwrap().wanted = want;
    }
    update(&app)
}

/// A floating panel's page measured itself: the panel, and all it needs with
/// a menu open.
#[tauri::command]
pub fn toolbar_layout(
    app: AppHandle,
    panel: Panel,
    island: (f64, f64),
    content: (f64, f64),
    origin: (f64, f64),
) {
    {
        let state = app.state::<ToolbarState>();
        let mut state = state.0.lock().unwrap();
        let layout = &mut state.panels[panel.index()];
        layout.island = island;
        layout.content = content;
        layout.origin = origin;
    }
    update(&app);
}

/// The floating file icon's menu opened (its page measured it) or closed (None).
#[tauri::command]
pub fn file_menu_layout(app: AppHandle, layout: Option<MenuLayout>) {
    {
        let state = app.state::<ToolbarState>();
        state.0.lock().unwrap().menu = layout;
    }
    update(&app);
}

/// Float each panel beside the editor or bring it back inside, after anything
/// that could change which: the editor moving, resizing, showing or hiding,
/// or a page asking. Returns which float.
pub fn update(app: &AppHandle) -> Floating {
    let Some(state) = app.try_state::<ToolbarState>() else {
        return Floating::default();
    };
    let (wanted, layouts) = {
        let state = state.0.lock().unwrap();
        (state.wanted, state.panels)
    };
    let main = app.get_webview_window("main");
    let mut next = layouts;
    for panel in Panel::ALL {
        let layout = &mut next[panel.index()];
        let (floating, shown) = update_panel(app, main.as_ref(), panel, wanted, layout);
        layout.floating = floating;
        layout.shown = shown;
    }

    let floating = Floating::of(&next);
    let was = Floating::of(&layouts);
    {
        let mut state = state.0.lock().unwrap();
        for panel in Panel::ALL {
            let i = panel.index();
            state.panels[i].floating = next[i].floating;
            state.panels[i].shown = next[i].shown;
        }
    }
    let menu = {
        let state = state.0.lock().unwrap();
        (state.menu, state.menu_shown)
    };
    let menu_shown = update_menu(app, main.as_ref(), wanted, &next[Panel::File.index()], menu);
    state.0.lock().unwrap().menu_shown = menu_shown;
    LAYOUT_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if menu_shown.is_some() || next.iter().any(|layout| layout.shown.is_some()) {
        follow_pointer(app);
    } else {
        stop_following(app);
    }
    if floating != was {
        let _ = app.emit_to("main", FLOATING_EVENT, floating);
    }
    floating
}

fn hide_panel(app: &AppHandle, label: &str, window: &WebviewWindow, was_shown: bool) {
    #[cfg(target_os = "macos")]
    if was_shown {
        let _ = app.emit_to(label, POINTER_EVENT, (-1i32, -1i32));
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (app, label, was_shown);
    let _ = window.hide();
}

/**
 * Show the floating file icon's menu just left of the icon's paper, centered
 * on it, or hide it: when it's closed, or the icon isn't floating. Its window
 * is built along with the icon's, so its page is ready by the first click.
 * Returns where it now sits.
 */
fn update_menu(
    app: &AppHandle,
    main: Option<&WebviewWindow>,
    wanted: bool,
    file: &Layout,
    (menu, was): (Option<MenuLayout>, Option<Shown>),
) -> Option<Shown> {
    if !(wanted && cfg!(target_os = "macos")) {
        if let Some(window) = app.get_webview_window(MENU_LABEL) {
            hide_panel(app, MENU_LABEL, &window, was.is_some());
        }
        return None;
    }
    let window = build(app, MENU_LABEL, "Lockshot File Menu")?;
    let main = main?;
    let spot = match (menu, file.shown) {
        (Some(menu), Some(icon)) if file.floating => editor_at(main).map(|editor| {
            /* The paper's top left on screen: the icon window's, plus where the paper sits in it. */
            let paper = (
                editor.0 + icon.offset.0 + file.origin.0,
                editor.1 + icon.offset.1 + file.origin.1,
            );
            let x = paper.0 - menu.anchor.0;
            let y = paper.1 + file.island.1 / 2.0 - menu.anchor.1;
            (
                (x, y),
                Shown {
                    offset: (x - editor.0, y - editor.1),
                    size: menu.size,
                },
            )
        }),
        _ => None,
    };
    match spot {
        Some((at, next)) => {
            if !was.is_some_and(|was| was.same(&next)) {
                set_frame(&window, at, next.size);
                if was.is_none() {
                    let _ = window.show();
                    attach(main, &window);
                }
            }
            Some(next)
        }
        None => {
            hide_panel(app, MENU_LABEL, &window, was.is_some());
            None
        }
    }
}

/// Active pointer-follower generation; 0 means stopped.
static FOLLOW_TOKEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Bumped whenever floating panels open, hide, move or resize so stationary pointers re-evaluate.
static LAYOUT_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Whether we currently hold the open-hand cursor for the floating file icon.
#[cfg(target_os = "macos")]
static FILE_CURSOR_ACTIVE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

fn stop_following(app: &AppHandle) {
    FOLLOW_TOKEN.store(0, std::sync::atomic::Ordering::Release);
    #[cfg(target_os = "macos")]
    if FILE_CURSOR_ACTIVE.load(std::sync::atomic::Ordering::Acquire) {
        let _ = app.run_on_main_thread(|| update_file_cursor(false));
    }
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

/**
 * Show the open-hand (grab) cursor while hovering the floating file icon, and
 * restore the arrow when leaving it. WebKit doesn't apply CSS cursors in
 * non-key windows, so AppKit sets the cursor directly to highlight drag
 * capability (issue #55).
 */
#[cfg(target_os = "macos")]
fn update_file_cursor(over_file: bool) {
    use std::sync::atomic::Ordering;

    use objc2::runtime::{AnyObject, Bool};
    use objc2::{class, msg_send};
    use objc2_app_kit::NSEvent;

    // SAFETY: called on the main thread from `follow_pointer` / `stop_following`.
    unsafe {
        let ns_app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let active: Bool = if ns_app.is_null() {
            Bool::NO
        } else {
            msg_send![ns_app, isActive]
        };
        if !active.as_bool() {
            FILE_CURSOR_ACTIVE.store(false, Ordering::Release);
            return;
        }
        /* Don't fight AppKit's drag cursor while a mouse button is held down. */
        if NSEvent::pressedMouseButtons() != 0 {
            return;
        }
        let open_hand: *mut AnyObject = msg_send![class!(NSCursor), openHandCursor];
        let current: *mut AnyObject = msg_send![class!(NSCursor), currentCursor];
        if over_file {
            if !open_hand.is_null() && current != open_hand {
                let _: () = msg_send![open_hand, set];
            }
            FILE_CURSOR_ACTIVE.store(true, Ordering::Release);
        } else if FILE_CURSOR_ACTIVE.swap(false, Ordering::AcqRel)
            && !open_hand.is_null()
            && current == open_hand
        {
            let arrow: *mut AnyObject = msg_send![class!(NSCursor), arrowCursor];
            if !arrow.is_null() {
                let _: () = msg_send![arrow, set];
            }
        }
    }
}

/**
 * Tell each floating window's page where the pointer is, while any shows.
 * They never take the keyboard, and WebKit's native hover and mouse tracking
 * are broken/flickery in non-key transparent child windows, so AppKit is the
 * single source of truth for pointer coordinates (src/pointerHover.ts).
 */
#[cfg(target_os = "macos")]
fn follow_pointer(app: &AppHandle) {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSEvent, NSWindow};

    /* Already running: the existing thread will pick up the bumped LAYOUT_GEN. */
    if FOLLOW_TOKEN.load(Ordering::Acquire) != 0 {
        return;
    }
    static NEXT_TOKEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
    if FOLLOW_TOKEN
        .compare_exchange(0, token, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }

    let app = app.clone();
    std::thread::spawn(move || {
        let in_flight = Arc::new(AtomicBool::new(false));
        let last_sent = Arc::new(Mutex::new([None::<(i32, i32)>; 4]));
        let mut last_tick: Option<(i32, i32, u64)> = None;

        while FOLLOW_TOKEN.load(Ordering::Acquire) == token {
            std::thread::sleep(std::time::Duration::from_millis(10));
            if FOLLOW_TOKEN.load(Ordering::Acquire) != token {
                break;
            }
            let mouse = NSEvent::mouseLocation();
            let gen = LAYOUT_GEN.load(Ordering::Relaxed);
            let tick = (mouse.x.round() as i32, mouse.y.round() as i32, gen);
            if last_tick == Some(tick) {
                continue;
            }
            if in_flight.swap(true, Ordering::AcqRel) {
                continue;
            }
            last_tick = Some(tick);

            let app_main = app.clone();
            let in_flight_main = Arc::clone(&in_flight);
            let last_sent_main = Arc::clone(&last_sent);
            let dispatched = app.run_on_main_thread(move || {
                struct Reset(Arc<AtomicBool>);
                impl Drop for Reset {
                    fn drop(&mut self) {
                        self.0.store(false, Ordering::Release);
                    }
                }
                let _reset = Reset(in_flight_main);

                let Some(mtm) = MainThreadMarker::new() else {
                    return;
                };
                let mouse = NSEvent::mouseLocation();
                let top = NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(mouse, 0, mtm);
                let (visible, file_rect) = showing(&app_main);
                let all_labels = [
                    Panel::Tools.label(),
                    Panel::Zoom.label(),
                    Panel::File.label(),
                    MENU_LABEL,
                ];
                let mut sent = last_sent_main.lock().unwrap();
                let mut over_file = false;
                for (idx, &label) in all_labels.iter().enumerate() {
                    if !visible.contains(&label) {
                        sent[idx] = None;
                        continue;
                    }
                    let Some(window) = app_main.get_webview_window(label) else {
                        sent[idx] = None;
                        continue;
                    };
                    let Ok(ptr) = window.ns_window() else {
                        continue;
                    };
                    if ptr.is_null() {
                        continue;
                    }
                    // SAFETY: live NSWindow owned by Tauri, accessed on the main thread.
                    let ns_window = unsafe { &*(ptr as *const NSWindow) };
                    let frame = ns_window.frame();
                    let lx = (mouse.x - frame.origin.x).round() as i32;
                    let ly = ((frame.origin.y + frame.size.height) - mouse.y).round() as i32;
                    let inside = lx >= 0
                        && ly >= 0
                        && (lx as f64) < frame.size.width
                        && (ly as f64) < frame.size.height;
                    let next = if inside {
                        let num = ns_window.windowNumber();
                        /*
                         * If `top` equals what sits below this window, the pointer is over a
                         * transparent gap of ours (like the bridge to the Format submenu), not
                         * covered by another window in front of us.
                         */
                        let occluded = top != num
                            && top
                                != NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(
                                    mouse, num, mtm,
                                );
                        if occluded {
                            (-1, -1)
                        } else {
                            if label == Panel::File.label() {
                                if let Some(((ox, oy), (iw, ih))) = file_rect {
                                    let (x, y) = (lx as f64, ly as f64);
                                    if x >= ox && x < ox + iw && y >= oy && y < oy + ih {
                                        over_file = true;
                                    }
                                }
                            }
                            (lx, ly)
                        }
                    } else {
                        (-1, -1)
                    };
                    if sent[idx] != Some(next) {
                        sent[idx] = Some(next);
                        let _ = app_main.emit_to(label, POINTER_EVENT, next);
                    }
                }
                update_file_cursor(over_file);
            });
            if dispatched.is_err() {
                in_flight.store(false, Ordering::Release);
                break;
            }
        }
    });
}

#[cfg(not(target_os = "macos"))]
fn follow_pointer(_app: &AppHandle) {}

#[cfg(target_os = "macos")]
type FileRect = ((f64, f64), (f64, f64));

/// The floating windows showing now, by label, plus the file icon's own rect
/// `(origin, size)` inside `filebar` when it is showing.
#[cfg(target_os = "macos")]
fn showing(app: &AppHandle) -> (Vec<&'static str>, Option<FileRect>) {
    let Some(state) = app.try_state::<ToolbarState>() else {
        return (Vec::new(), None);
    };
    let state = state.0.lock().unwrap();
    let mut labels: Vec<&'static str> = Panel::ALL
        .into_iter()
        .filter(|panel| state.panels[panel.index()].shown.is_some())
        .map(Panel::label)
        .collect();
    if state.menu_shown.is_some() {
        labels.push(MENU_LABEL);
    }
    let file = &state.panels[Panel::File.index()];
    let file_rect = file.shown.map(|_| (file.origin, file.island));
    (labels, file_rect)
}

/// The editor window's top left, in points.
fn editor_at(main: &WebviewWindow) -> Option<(f64, f64)> {
    let scale = main.scale_factor().ok()?;
    let at = main.outer_position().ok()?.to_logical::<f64>(scale);
    Some((at.x, at.y))
}

/// Show, move or hide one panel's window. Returns whether it floats, and
/// where it now sits if it does.
fn update_panel(
    app: &AppHandle,
    main: Option<&WebviewWindow>,
    panel: Panel,
    wanted: bool,
    layout: &Layout,
) -> (bool, Option<Shown>) {
    let mac = cfg!(target_os = "macos");
    let spot = match main {
        Some(main) if mac && wanted => place(main, panel, layout),
        _ => None,
    };
    let floating = spot.is_some() && layout.island.0 > 0.0;

    if !(wanted && mac) {
        if let Some(window) = app.get_webview_window(panel.label()) {
            hide_panel(app, panel.label(), &window, layout.shown.is_some());
        }
        return (false, None);
    }
    /* Built ahead of floating, so its page can measure the panel first. */
    let (Some(window), Some(main)) = (build(app, panel.label(), panel.title()), main) else {
        return (false, None);
    };
    match spot {
        Some(spot) if floating => {
            /* The window's top left, the panel being `origin` into it. */
            let (x, y) = (spot.x - layout.origin.0, spot.y - layout.origin.1);
            let next = Shown {
                offset: (x - spot.editor.0, y - spot.editor.1),
                size: layout.content,
            };
            /*
             * Moving the editor carries the panel with it, inside macOS and in
             * step. Setting its position again on every move only dragged it a
             * frame behind, so leave it be unless it has to sit somewhere else
             * on the editor.
             */
            if !layout.shown.is_some_and(|was| was.same(&next)) {
                set_frame(&window, (x, y), next.size);
                if layout.shown.is_none() {
                    let _ = window.show();
                    attach(main, &window);
                }
            }
            (true, Some(next))
        }
        _ => {
            hide_panel(app, panel.label(), &window, layout.shown.is_some());
            (false, None)
        }
    }
}

/**
 * Where a panel goes, in points, or None when it belongs inside the editor.
 * The tools go just left of the editor and the file icon just right of it,
 * centered top to bottom, if they fit between it and the screen's edge on
 * that side; the zoom bar goes just below it, centered left to right, if it
 * fits above the screen's bottom edge. Each is kept on the screen along the
 * other direction.
 */
fn place(main: &WebviewWindow, panel: Panel, layout: &Layout) -> Option<Spot> {
    let (width, height) = layout.island;
    if width <= 0.0 || height <= 0.0 {
        /* Not measured yet: it can't float until its page has. */
        return Some(Spot {
            x: 0.0,
            y: 0.0,
            editor: (0.0, 0.0),
        });
    }
    if !main.is_visible().ok()?
        || main.is_minimized().ok()?
        || main.is_fullscreen().ok()?
        || main.is_maximized().ok()?
    {
        return None;
    }
    let scale = main.scale_factor().ok()?;
    let at = main.outer_position().ok()?.to_logical::<f64>(scale);
    let size = main.outer_size().ok()?.to_logical::<f64>(scale);
    let monitor = main.current_monitor().ok()??;
    /* `monitor.work_area()` is scaled by the monitor's own scale factor, which
    can differ from `main.scale_factor()` while crossing mixed-DPI screens. */
    let monitor_scale = monitor.scale_factor();
    let area = monitor.work_area();
    let left = area.position.x as f64 / monitor_scale;
    let top = area.position.y as f64 / monitor_scale;
    let right = left + area.size.width as f64 / monitor_scale;
    let bottom = top + area.size.height as f64 / monitor_scale;

    let (x, y) = match panel {
        Panel::Tools => {
            let x = at.x - GAP - width;
            if x - EDGE_MARGIN < left || height > bottom - top {
                return None;
            }
            (
                x,
                (at.y + (size.height - height) / 2.0).clamp(top, bottom - height),
            )
        }
        Panel::Zoom => {
            let y = at.y + size.height + GAP;
            if y + height + EDGE_MARGIN > bottom || width > right - left {
                return None;
            }
            (
                (at.x + (size.width - width) / 2.0).clamp(left, right - width),
                y,
            )
        }
        Panel::File => {
            let x = at.x + size.width + GAP;
            if x + width + EDGE_MARGIN > right || height > bottom - top {
                return None;
            }
            (
                x,
                (at.y + (size.height - height) / 2.0).clamp(top, bottom - height),
            )
        }
    };
    Some(Spot {
        x,
        y,
        editor: (at.x, at.y),
    })
}

/// Where a panel goes, in points, and the editor's top left it was worked out from.
struct Spot {
    x: f64,
    y: f64,
    editor: (f64, f64),
}

/**
 * Put a panel's window at `at` (its top left, in points) and make it `size`,
 * in one go. Resizing and then moving, what Tauri's set_size and
 * set_position do, keeps the bottom-left corner fixed while resizing, so the
 * file icon jumped right for a moment whenever its menu grew the window to
 * the left (see also platform::place_overlay).
 */
#[cfg(target_os = "macos")]
fn set_frame(window: &WebviewWindow, at: (f64, f64), size: (f64, f64)) {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSScreen;
    use objc2_foundation::{NSPoint, NSRect, NSSize};

    let Ok(ns_window) = window.ns_window() else {
        return;
    };
    let ns_window = ns_window as usize;
    let _ = window.run_on_main_thread(move || {
        let ns_window = ns_window as *mut AnyObject;
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        if ns_window.is_null() {
            return;
        }
        /* AppKit puts the origin at the bottom left of the first screen. */
        let Some(primary) = NSScreen::screens(mtm).iter().next() else {
            return;
        };
        let flip = primary.frame().size.height;
        let frame = NSRect::new(
            NSPoint::new(at.0, flip - at.1 - size.1),
            NSSize::new(size.0, size.1),
        );
        // SAFETY: the live NSWindow behind a Tauri window, on the main thread.
        unsafe {
            let _: () = msg_send![ns_window, setFrame: frame, display: true];
        }
    });
}

#[cfg(not(target_os = "macos"))]
fn set_frame(window: &WebviewWindow, at: (f64, f64), size: (f64, f64)) {
    let _ = window.set_size(tauri::LogicalSize::new(size.0, size.1));
    let _ = window.set_position(tauri::LogicalPosition::new(at.0, at.1));
}

/**
 * Make a panel a child of the editor's window again. macOS moves a child
 * window with its parent, in the same frame, but hiding a child detaches it,
 * so every show has to attach it anew.
 */
#[cfg(target_os = "macos")]
fn attach(main: &WebviewWindow, window: &WebviewWindow) {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;

    /// NSWindowAbove
    const ABOVE: isize = 1;
    let (Ok(parent), Ok(child)) = (main.ns_window(), window.ns_window()) else {
        return;
    };
    let (parent, child) = (parent as usize, child as usize);
    /* Queued after the show, on the main thread, where AppKit wants it. */
    let _ = window.run_on_main_thread(move || {
        let (parent, child) = (parent as *mut AnyObject, child as *mut AnyObject);
        if parent.is_null() || child.is_null() {
            return;
        }
        // SAFETY: both are the live NSWindows behind Tauri windows, touched
        // only on the main thread.
        unsafe {
            let current: *mut AnyObject = msg_send![child, parentWindow];
            if current != parent {
                let _: () = msg_send![parent, addChildWindow: child, ordered: ABOVE];
            }
        }
    });
}

#[cfg(not(target_os = "macos"))]
fn attach(_main: &WebviewWindow, _window: &WebviewWindow) {}

/// A floating window, built the first time it's needed: a panel's, or the file icon's menu's.
fn build(app: &AppHandle, label: &str, title: &str) -> Option<WebviewWindow> {
    if let Some(window) = app.get_webview_window(label) {
        return Some(window);
    }
    let main = app.get_webview_window("main")?;
    let built = tauri::WebviewWindowBuilder::new(
        app,
        label,
        tauri::WebviewUrl::App("index.html".into()),
    )
    .title(title)
    .inner_size(80.0, 80.0)
    .decorations(false)
    .transparent(true)
    /* The page draws the panel's own shadow; a window shadow would outline the clear padding. */
    .shadow(false)
    .resizable(false)
    .skip_taskbar(true)
    .visible(false)
    /* Shortcuts and typing stay with the editor. */
    .focused(false)
    .focusable(false)
    .accept_first_mouse(true)
    .parent(&main)
    .and_then(|builder| builder.build());
    match built {
        Ok(window) => Some(window),
        Err(err) => {
            eprintln!("Lockshot: could not open the floating window {label}: {err}");
            None
        }
    }
}

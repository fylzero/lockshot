//! The editor's panels floating in windows of their own beside the editor
//! window (macOS): the tool column just left of it and the file icon just
//! right of it, both centered top to bottom, the zoom bar just below it and
//! the top bar just above it, both centered left to right.
//!
//! Each floats while the editor shows a capture and there is room for it on
//! that screen. It goes back inside the editor when the editor is maximized,
//! full screen, minimized or hidden, or too near the screen's edge on that
//! side. The page in the editor draws a panel itself whenever this says it
//! isn't floating.
//!
//! Each window is a child of the editor's, so macOS moves it along with the
//! editor in the same frame; resizing the editor re-centers it. They never
//! take the keyboard (except briefly while renaming a tab in the top bar), so
//! shortcuts keep going to the editor, and they take the first click even
//! while Lockshot is in the background.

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
    /// The slim floating tab/utility bar, above the editor.
    Top,
}

impl Panel {
    const ALL: [Panel; 4] = [Panel::Tools, Panel::Zoom, Panel::File, Panel::Top];

    fn index(self) -> usize {
        self as usize
    }

    /// Its window's label, which also tells the page which panel to draw.
    fn label(self) -> &'static str {
        match self {
            Panel::Tools => "toolbar",
            Panel::Zoom => "zoombar",
            Panel::File => "filebar",
            Panel::Top => "topbar",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Panel::Tools => "Lockshot Tools",
            Panel::Zoom => "Lockshot Zoom",
            Panel::File => "Lockshot File",
            Panel::Top => "Lockshot Top Bar",
        }
    }
}

/// Which panels float, as the editor's page gets it.
#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct Floating {
    tools: bool,
    zoom: bool,
    file: bool,
    top: bool,
}

impl Floating {
    fn of(panels: &[Layout; 4]) -> Floating {
        Floating {
            tools: panels[Panel::Tools.index()].floating,
            zoom: panels[Panel::Zoom.index()].floating,
            file: panels[Panel::File.index()].floating,
            top: panels[Panel::Top.index()].floating,
        }
    }
}

#[derive(Default)]
pub struct ToolbarState(Mutex<State>);

#[derive(Default)]
struct State {
    /// The editor is showing a capture, so it has tools/zoom/file panels to show.
    wanted_editor: bool,
    /// The window wants the floating top bar (captures, Settings, Change Log).
    wanted_top: bool,
    panels: [Layout; 4],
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

/// A rectangle `(origin, size)` inside a floating window, in top-left logical points.
type PanelRect = ((f64, f64), (f64, f64));

#[cfg(any(target_os = "macos", test))]
fn rect_contains(((ox, oy), (w, h)): PanelRect, x: f64, y: f64) -> bool {
    x >= ox && x < ox + w && y >= oy && y < oy + h
}

#[cfg(any(target_os = "macos", test))]
fn point_in_any_rect(rects: &[PanelRect], x: f64, y: f64) -> bool {
    rects.iter().any(|&rect| rect_contains(rect, x, y))
}

#[derive(Default, Clone)]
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
    /// Interactive sub-rects inside the window (the panel island and any open
    /// menus). Outside these, the floating window ignores mouse events so its
    /// transparent shadow padding overlapping the editor never steals clicks or
    /// cursor updates (issue #64).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    hit_rects: Vec<PanelRect>,
    /// Optional sub-rect `(origin, size)` inside the window that shows an
    /// open-hand cursor on hover (e.g. the floating top bar's drag handle).
    drag_handle: Option<PanelRect>,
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

/// Minimum space (left, top, right, bottom) in logical points between the
/// editor window and the work area edges for every floating panel to sit
/// outside the editor. Uses measured sizes once available, with safe fallbacks
/// before the first capture.
pub fn floating_insets(app: &AppHandle) -> (f64, f64, f64, f64) {
    if !cfg!(target_os = "macos") {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let state = app.try_state::<ToolbarState>();
    let layouts = state.map(|s| s.0.lock().unwrap().panels.clone());
    let island = |panel: Panel, fallback: (f64, f64)| -> (f64, f64) {
        layouts
            .as_ref()
            .map(|p| p[panel.index()].island)
            .filter(|&(w, h)| w > 0.0 && h > 0.0)
            .unwrap_or(fallback)
    };
    let top_origin_y = layouts
        .as_ref()
        .map(|p| p[Panel::Top.index()].origin.1)
        .filter(|&y| y > 0.0)
        .unwrap_or(24.0);

    let left = island(Panel::Tools, (52.0, 340.0)).0 + GAP + EDGE_MARGIN;
    let right = island(Panel::File, (64.0, 72.0)).0 + GAP + EDGE_MARGIN;
    let top = island(Panel::Top, (360.0, 40.0)).1 + GAP + EDGE_MARGIN.max(top_origin_y);
    let bottom = island(Panel::Zoom, (240.0, 40.0)).1 + GAP + EDGE_MARGIN;
    (left, top, right, bottom)
}

/// Mark editor panels and the floating top bar as wanted before `show_main`
/// runs for a new capture, so `toolbar::update` never briefly un-hides traffic
/// lights while the page switches from `/idle` to `/editor/<id>`.
pub fn prepare_capture(app: &AppHandle) {
    if let Some(state) = app.try_state::<ToolbarState>() {
        let mut s = state.0.lock().unwrap();
        s.wanted_editor = true;
        s.wanted_top = true;
    }
    if let Some(main) = app.get_webview_window("main") {
        set_traffic_lights_hidden(&main, true);
    }
}

/// Whether the editor wants its side/bottom panels (`want`, while showing a
/// capture) and the floating top bar (`top`, for captures, Settings and Change
/// Log). Returns which of them float.
#[tauri::command]
pub fn toolbar_want(app: AppHandle, want: bool, top: Option<bool>) -> Floating {
    {
        let state = app.state::<ToolbarState>();
        let mut s = state.0.lock().unwrap();
        s.wanted_editor = want;
        s.wanted_top = top.unwrap_or(want);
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
    hit_rects: Option<Vec<PanelRect>>,
    drag_handle: Option<PanelRect>,
) {
    if island.0 <= 0.0 || island.1 <= 0.0 {
        return;
    }
    let hit_rects = hit_rects
        .filter(|rects| !rects.is_empty())
        .unwrap_or_else(|| vec![(origin, island)]);
    {
        let state = app.state::<ToolbarState>();
        let mut state = state.0.lock().unwrap();
        let layout = &mut state.panels[panel.index()];
        layout.island = island;
        layout.content = content;
        layout.origin = origin;
        layout.hit_rects = hit_rects;
        layout.drag_handle = drag_handle;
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

/// Allow the floating top bar to take keyboard focus while renaming a tab,
/// then drop focusability again so editor shortcuts keep going to main.
#[tauri::command]
pub fn topbar_editing(app: AppHandle, editing: bool, refocus_main: bool) {
    if let Some(topbar) = app.get_webview_window(Panel::Top.label()) {
        let _ = topbar.set_focusable(editing);
        if editing {
            let _ = topbar.set_focus();
        }
    }
    if !editing && refocus_main {
        if let Some(main) = app.get_webview_window("main") {
            let _ = main.set_focus();
        }
    }
}

/// Run `f` immediately when already on the macOS main thread, or dispatch it
/// onto the main thread otherwise. Avoiding redundant `dispatch_async` calls
/// keeps panel framing/attachment atomic during `performWindowDragWithEvent:`.
#[cfg(target_os = "macos")]
fn on_main_sync_or_async(
    window: &WebviewWindow,
    f: impl FnOnce(objc2::MainThreadMarker) + Send + 'static,
) {
    if let Some(mtm) = objc2::MainThreadMarker::new() {
        f(mtm);
    } else {
        let _ = window.run_on_main_thread(move || {
            if let Some(mtm) = objc2::MainThreadMarker::new() {
                f(mtm);
            }
        });
    }
}

/// Hide macOS's standard window buttons (close/minimize/zoom) whenever the slim
/// top bar is active (captures, Settings, Change Log — whether floating or
/// docked inside), and show them on Home/Onboarding where the full tab bar shows.
#[cfg(target_os = "macos")]
pub fn set_traffic_lights_hidden(main: &WebviewWindow, hidden: bool) {
    use objc2::msg_send;
    use objc2::runtime::{AnyObject, Bool};

    let target = main.clone();
    on_main_sync_or_async(main, move |_mtm| {
        let Ok(ptr) = target.ns_window() else {
            return;
        };
        if ptr.is_null() {
            return;
        }
        // SAFETY: live NSWindow owned by Tauri, touched only on the main thread.
        unsafe {
            let ns_window = &*(ptr as *const AnyObject);
            // NSWindowCloseButton = 0, NSWindowMiniaturizeButton = 1, NSWindowZoomButton = 2
            for kind in 0usize..3 {
                let button: *mut AnyObject = msg_send![ns_window, standardWindowButton: kind];
                if !button.is_null() {
                    let currently: Bool = msg_send![&*button, isHidden];
                    if currently.as_bool() != hidden {
                        let _: () = msg_send![&*button, setHidden: Bool::new(hidden)];
                    }
                }
            }
        }
    });
}

#[cfg(not(target_os = "macos"))]
pub fn set_traffic_lights_hidden(_main: &WebviewWindow, _hidden: bool) {}

/// Float each panel beside the editor or bring it back inside, after anything
/// that could change which: the editor moving, resizing, showing or hiding,
/// or a page asking. Returns which float.
pub fn update(app: &AppHandle) -> Floating {
    let Some(state) = app.try_state::<ToolbarState>() else {
        return Floating::default();
    };
    let (wanted_editor, wanted_top, layouts) = {
        let state = state.0.lock().unwrap();
        (state.wanted_editor, state.wanted_top, state.panels.clone())
    };
    let main = app.get_webview_window("main");
    let mut next = layouts.clone();
    for panel in Panel::ALL {
        let layout = &mut next[panel.index()];
        let panel_wanted = if panel == Panel::Top {
            wanted_top
        } else {
            wanted_editor
        };
        let (floating, shown) = update_panel(app, main.as_ref(), panel, panel_wanted, layout);
        layout.floating = floating;
        layout.shown = shown;
    }

    let floating = Floating::of(&next);
    let was = Floating::of(&layouts);
    if let Some(main) = main.as_ref() {
        set_traffic_lights_hidden(main, wanted_top);
    }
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
    let menu_shown = update_menu(
        app,
        main.as_ref(),
        wanted_editor,
        &next[Panel::File.index()],
        menu,
    );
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
    #[cfg(target_os = "macos")]
    if label != MENU_LABEL {
        let _ = window.set_ignore_cursor_events(true);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (app, label, was_shown);
    if label == Panel::Top.label() {
        let _ = window.set_focusable(false);
    }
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
                    order_front(&window);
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
/// Whether we currently hold the open-hand cursor for a draggable floating handle
/// (the file icon or the top bar's drag handle).
#[cfg(target_os = "macos")]
static HAND_CURSOR_ACTIVE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

fn stop_following(app: &AppHandle) {
    FOLLOW_TOKEN.store(0, std::sync::atomic::Ordering::Release);
    #[cfg(target_os = "macos")]
    if HAND_CURSOR_ACTIVE.load(std::sync::atomic::Ordering::Acquire) {
        let _ = app.run_on_main_thread(|| update_hand_cursor(false));
    }
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

/**
 * Show the open-hand (grab) cursor while hovering a draggable handle in a
 * floating panel (the file icon or the top bar's drag grip), and restore the
 * arrow when leaving it. WebKit doesn't apply CSS cursors in non-key windows,
 * so AppKit sets the cursor directly to highlight drag capability (issue #55).
 */
#[cfg(target_os = "macos")]
fn update_hand_cursor(over_handle: bool) {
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
            HAND_CURSOR_ACTIVE.store(false, Ordering::Release);
            return;
        }
        /* Don't fight AppKit's drag cursor while a mouse button is held down. */
        if NSEvent::pressedMouseButtons() != 0 {
            return;
        }
        let open_hand: *mut AnyObject = msg_send![class!(NSCursor), openHandCursor];
        let current: *mut AnyObject = msg_send![class!(NSCursor), currentCursor];
        if over_handle {
            if !open_hand.is_null() && current != open_hand {
                let _: () = msg_send![open_hand, set];
            }
            HAND_CURSOR_ACTIVE.store(true, Ordering::Release);
        } else if HAND_CURSOR_ACTIVE.swap(false, Ordering::AcqRel)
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
        let last_sent = Arc::new(Mutex::new([None::<(i32, i32)>; 5]));
        let mut last_tick: Option<(i32, i32, u64, bool)> = None;
        let mut first = true;

        while FOLLOW_TOKEN.load(Ordering::Acquire) == token {
            if !first {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            first = false;
            if FOLLOW_TOKEN.load(Ordering::Acquire) != token {
                break;
            }
            let mouse = NSEvent::mouseLocation();
            let gen = LAYOUT_GEN.load(Ordering::Relaxed);
            let buttons_pressed = NSEvent::pressedMouseButtons() != 0;
            let tick = (
                mouse.x.round() as i32,
                mouse.y.round() as i32,
                gen,
                buttons_pressed,
            );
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
                let buttons_pressed = NSEvent::pressedMouseButtons() != 0;
                let top = NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(mouse, 0, mtm);
                let showing = showing(&app_main);
                let mut sent = last_sent_main.lock().unwrap();
                let mut over_hand = false;

                for panel in Panel::ALL {
                    let idx = panel.index();
                    let label = panel.label();
                    let Some(hit_rects) = showing.panels[idx].as_deref() else {
                        sent[idx] = None;
                        continue;
                    };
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
                    let lx_f = mouse.x - frame.origin.x;
                    let ly_f = (frame.origin.y + frame.size.height) - mouse.y;
                    let lx = lx_f.round() as i32;
                    let ly = ly_f.round() as i32;
                    let inside = lx >= 0
                        && ly >= 0
                        && (lx as f64) < frame.size.width
                        && (ly as f64) < frame.size.height;
                    let occluded = if inside {
                        let num = ns_window.windowNumber();
                        /*
                         * When `ns_window` ignores mouse events or the pointer is over a
                         * transparent pixel, `top` equals what sits below this window rather
                         * than another window in front of it.
                         */
                        top != num
                            && top
                                != NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(
                                    mouse, num, mtm,
                                )
                    } else {
                        false
                    };
                    let interactive =
                        inside && !occluded && point_in_any_rect(hit_rects, lx_f, ly_f);
                    /*
                     * Keep click-through state frozen while a mouse button is held down so
                     * dragging an annotation off the editor edge never activates a panel and
                     * dragging the zoom slider or file icon never loses tracking if the
                     * pointer drifts outside the pill.
                     */
                    if !buttons_pressed {
                        let want_ignore = !interactive;
                        if ns_window.ignoresMouseEvents() != want_ignore {
                            ns_window.setIgnoresMouseEvents(want_ignore);
                        }
                    }
                    let next = if interactive && !ns_window.ignoresMouseEvents() {
                        let hit_rect = match panel {
                            Panel::File => showing.file_rect,
                            Panel::Top => showing.top_drag_rect,
                            _ => None,
                        };
                        if let Some(rect) = hit_rect {
                            if rect_contains(rect, lx_f, ly_f) {
                                over_hand = true;
                            }
                        }
                        (lx, ly)
                    } else {
                        (-1, -1)
                    };
                    if sent[idx] != Some(next) {
                        sent[idx] = Some(next);
                        let _ = app_main.emit_to(label, POINTER_EVENT, next);
                    }
                }

                let menu_idx = Panel::ALL.len();
                if !showing.menu {
                    sent[menu_idx] = None;
                } else if let Some(window) = app_main.get_webview_window(MENU_LABEL) {
                    if let Ok(ptr) = window.ns_window() {
                        if !ptr.is_null() {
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
                                let occluded = top != num
                                    && top
                                        != NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(
                                            mouse, num, mtm,
                                        );
                                if occluded { (-1, -1) } else { (lx, ly) }
                            } else {
                                (-1, -1)
                            };
                            if sent[menu_idx] != Some(next) {
                                sent[menu_idx] = Some(next);
                                let _ = app_main.emit_to(MENU_LABEL, POINTER_EVENT, next);
                            }
                        }
                    }
                } else {
                    sent[menu_idx] = None;
                }

                update_hand_cursor(over_hand);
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
struct Showing {
    panels: [Option<Vec<PanelRect>>; 4],
    menu: bool,
    file_rect: Option<PanelRect>,
    top_drag_rect: Option<PanelRect>,
}

/// The floating windows showing now, with each panel's interactive hit rects
/// and the draggable handle rects inside `filebar` and `topbar`.
#[cfg(target_os = "macos")]
fn showing(app: &AppHandle) -> Showing {
    let Some(state) = app.try_state::<ToolbarState>() else {
        return Showing {
            panels: [None, None, None, None],
            menu: false,
            file_rect: None,
            top_drag_rect: None,
        };
    };
    let state = state.0.lock().unwrap();
    let panels = Panel::ALL.map(|panel| {
        let layout = &state.panels[panel.index()];
        layout.shown.map(|_| {
            if layout.hit_rects.is_empty() {
                vec![(layout.origin, layout.island)]
            } else {
                layout.hit_rects.clone()
            }
        })
    });
    let file = &state.panels[Panel::File.index()];
    let file_rect = file.shown.map(|_| (file.origin, file.island));
    let top = &state.panels[Panel::Top.index()];
    let top_drag_rect = top.shown.and(top.drag_handle);
    Showing {
        panels,
        menu: state.menu_shown.is_some(),
        file_rect,
        top_drag_rect,
    }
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
            let in_sync = layout.shown.is_some_and(|was| was.same(&next))
                && panel_matches(main, &window, (x, y), next.size);
            if !in_sync {
                set_frame(&window, (x, y), next.size);
                order_front(&window);
                attach(main, &window);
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
        || crate::is_capture_reveal_pending()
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
        Panel::Top => {
            let y = at.y - GAP - height;
            /* Keep the transparent shadow padding above the pill below the menu bar too,
            so macOS never clamps the child window downward over the editor. */
            if y - EDGE_MARGIN.max(layout.origin.1) < top || width > right - left {
                return None;
            }
            (
                (at.x + (size.width - width) / 2.0).clamp(left, right - width),
                y,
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
    use objc2_app_kit::NSScreen;
    use objc2_foundation::{NSPoint, NSRect, NSSize};

    let Ok(ns_window) = window.ns_window() else {
        return;
    };
    let ns_window = ns_window as usize;
    on_main_sync_or_async(window, move |mtm| {
        let ns_window = ns_window as *mut AnyObject;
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

/// Show a floating panel without disturbing the main window's key/drag state.
#[cfg(target_os = "macos")]
fn order_front(window: &WebviewWindow) {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;

    let Ok(ns_window) = window.ns_window() else {
        return;
    };
    let ns_window = ns_window as usize;
    on_main_sync_or_async(window, move |_mtm| {
        let ns_window = ns_window as *mut AnyObject;
        if ns_window.is_null() {
            return;
        }
        // SAFETY: live NSWindow on the main thread.
        unsafe {
            let _: () = msg_send![ns_window, orderFront: std::ptr::null::<AnyObject>()];
        }
    });
}

#[cfg(not(target_os = "macos"))]
fn order_front(window: &WebviewWindow) {
    let _ = window.show();
}

/// True when `window` is visible, still attached as a child of `main`, and
/// sitting at the exact expected `(at, size)` frame.
#[cfg(target_os = "macos")]
fn panel_matches(
    main: &WebviewWindow,
    window: &WebviewWindow,
    at: (f64, f64),
    size: (f64, f64),
) -> bool {
    use objc2::msg_send;
    use objc2::runtime::{AnyObject, Bool};
    use objc2_app_kit::{NSScreen, NSWindow};

    let Some(mtm) = objc2::MainThreadMarker::new() else {
        return true;
    };
    let (Ok(parent), Ok(child)) = (main.ns_window(), window.ns_window()) else {
        return false;
    };
    if parent.is_null() || child.is_null() {
        return false;
    }
    let Some(primary) = NSScreen::screens(mtm).iter().next() else {
        return false;
    };
    let flip = primary.frame().size.height;
    let expected_y = flip - at.1 - size.1;
    // SAFETY: live NSWindows inspected on the main thread.
    unsafe {
        let child_obj = child as *mut AnyObject;
        let visible: Bool = msg_send![child_obj, isVisible];
        if !visible.as_bool() {
            return false;
        }
        let current_parent: *mut AnyObject = msg_send![child_obj, parentWindow];
        if current_parent != parent as *mut AnyObject {
            return false;
        }
        let frame = (&*(child as *const NSWindow)).frame();
        (frame.origin.x - at.0).abs() < 1.0
            && (frame.origin.y - expected_y).abs() < 1.0
            && (frame.size.width - size.0).abs() < 1.0
            && (frame.size.height - size.1).abs() < 1.0
    }
}

#[cfg(not(target_os = "macos"))]
fn panel_matches(
    _main: &WebviewWindow,
    _window: &WebviewWindow,
    _at: (f64, f64),
    _size: (f64, f64),
) -> bool {
    true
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
    on_main_sync_or_async(window, move |_mtm| {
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
        Ok(window) => {
            // Start floating panels click-through until `follow_pointer` places
            // the cursor over their island or an open menu, so transparent shadow
            // padding overlapping the editor never steals clicks (issue #64).
            #[cfg(target_os = "macos")]
            if label != MENU_LABEL {
                let _ = window.set_ignore_cursor_events(true);
            }
            Some(window)
        }
        Err(err) => {
            eprintln!("Lockshot: could not open the floating window {label}: {err}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_rects_exclude_shadow_padding_overlapping_editor() {
        // Floating Tools panel: PAD = 36, island = 44x320, GAP = 12.
        // The window extends 24pt over the left edge of the editor (lx = 92..116).
        let island: PanelRect = ((36.0, 36.0), (44.0, 320.0));
        let rects = [island];

        // Inside the visible tool island: interactive.
        assert!(point_in_any_rect(&rects, 36.0, 36.0));
        assert!(point_in_any_rect(&rects, 58.0, 180.0));
        assert!(point_in_any_rect(&rects, 79.9, 355.9));

        // Outer shadow padding and the 12pt gap between toolbar and editor: click-through.
        assert!(!point_in_any_rect(&rects, 20.0, 180.0));
        assert!(!point_in_any_rect(&rects, 80.0, 180.0));
        assert!(!point_in_any_rect(&rects, 86.0, 180.0));

        // Left edge of the editor overlapped by the 24pt right shadow padding: click-through.
        assert!(!point_in_any_rect(&rects, 92.0, 180.0));
        assert!(!point_in_any_rect(&rects, 100.0, 180.0));
        assert!(!point_in_any_rect(&rects, 115.0, 180.0));
    }

    #[test]
    fn hit_rects_include_open_menu_but_not_menu_shadow() {
        let island: PanelRect = ((36.0, 36.0), (44.0, 320.0));
        // An open menu beside the tool island, overlapping the editor.
        let menu: PanelRect = ((88.0, 72.0), (176.0, 140.0));
        let rects = [island, menu];

        // Clicking inside the open menu hits the panel.
        assert!(point_in_any_rect(&rects, 120.0, 110.0));
        // Clicking in the transparent shadow below/right of the menu passes through.
        assert!(!point_in_any_rect(&rects, 120.0, 220.0));
        assert!(!point_in_any_rect(&rects, 270.0, 110.0));
    }
}

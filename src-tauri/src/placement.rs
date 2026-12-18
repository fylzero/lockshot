//! Where the main window opens: on the virtual desktop the user is on, and
//! on the screen they captured on (or the one picked in Settings), instead
//! of wherever it was last shown.

use tauri::{AppHandle, Manager, Monitor, WebviewWindow};

use crate::commands::AppState;
use crate::platform;

/// A rect in the units window placement takes on this platform: points on
/// macOS, physical pixels elsewhere. The same units `cursor_point` uses.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Where a capture came from on screen, used to position and size the editor.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CaptureOrigin {
    /// Selected region or captured window in native screen units, if any.
    pub area: Option<Rect>,
    /// True when the capture is a full display (Capture Screen or a click in
    /// Capture Area).
    pub full_screen: bool,
}

/// Minimum main window size from `tauri.conf.json`, in logical pixels.
const MIN_WINDOW_W: f64 = 760.0;
const MIN_WINDOW_H: f64 = 532.0;
/// Maximum fraction of the work area a full-screen capture window occupies,
/// so it clearly reads as a capture rather than the live screen itself.
const FULL_SCREEN_MAX_FRACTION: f64 = 0.82;
/// Extra breathing room beyond the floating panels' minimum insets on macOS.
const FLOATING_BREATHING: f64 = 24.0;

impl Rect {
    fn contains(&self, (px, py): (f64, f64)) -> bool {
        px >= self.x && py >= self.y && px < self.x + self.width && py < self.y + self.height
    }

    fn center(&self) -> (f64, f64) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }
}

/// macOS places windows in points, so physical values from Tauri are scaled
/// back down; everywhere else they are used as they are.
fn native(value: f64, scale: f64) -> f64 {
    if cfg!(target_os = "macos") {
        value / scale
    } else {
        value
    }
}

fn monitor_rect(monitor: &Monitor) -> Rect {
    let scale = monitor.scale_factor();
    let (pos, size) = (monitor.position(), monitor.size());
    Rect {
        x: native(pos.x as f64, scale),
        y: native(pos.y as f64, scale),
        width: native(size.width as f64, scale),
        height: native(size.height as f64, scale),
    }
}

/// The part of a screen not covered by the menu bar, Dock or taskbar.
fn work_rect(monitor: &Monitor) -> Rect {
    let scale = monitor.scale_factor();
    let area = monitor.work_area();
    Rect {
        x: native(area.position.x as f64, scale),
        y: native(area.position.y as f64, scale),
        width: native(area.size.width as f64, scale),
        height: native(area.size.height as f64, scale),
    }
}

/**
 * A name for each screen, as Settings lists them. Two screens of the same
 * model share a name, so the second gets " (2)" and so on, in the order the
 * system lists them.
 */
fn labels(names: &[String]) -> Vec<String> {
    names
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let repeat = names[..index].iter().filter(|other| *other == name).count();
            if repeat == 0 {
                name.clone()
            } else {
                format!("{name} ({})", repeat + 1)
            }
        })
        .collect()
}

fn monitor_names(monitors: &[Monitor]) -> Vec<String> {
    let names: Vec<String> = monitors
        .iter()
        .enumerate()
        .map(|(index, m)| {
            m.name()
                .filter(|name| !name.trim().is_empty())
                .cloned()
                .unwrap_or_else(|| format!("Screen {}", index + 1))
        })
        .collect();
    labels(&names)
}

/// The connected screens, by the names Settings shows and saves.
pub fn screen_names(app: &AppHandle) -> Vec<String> {
    app.available_monitors()
        .map(|monitors| monitor_names(&monitors))
        .unwrap_or_default()
}

/// The screen the window should open on: the one picked in Settings if it
/// is connected, else the one containing `origin.area` (if any), else the one
/// under the pointer, else the primary one.
fn target_monitor_for(app: &AppHandle, origin: CaptureOrigin) -> Option<Monitor> {
    let monitors = app.available_monitors().ok()?;
    let locked = app
        .try_state::<AppState>()
        .map(|state| state.settings.lock().unwrap().editor_screen.clone())
        .unwrap_or_default();
    if !locked.is_empty() {
        let names = monitor_names(&monitors);
        if let Some(index) = names.iter().position(|name| *name == locked) {
            return monitors.into_iter().nth(index);
        }
    }
    if let Some(area) = origin.area {
        let center = area.center();
        if let Some(index) = monitors
            .iter()
            .position(|m| monitor_rect(m).contains(center))
        {
            return monitors.into_iter().nth(index);
        }
    }
    let point = platform::cursor_point(app).map(|(x, y)| (x as f64, y as f64));
    if let Some(point) = point {
        if let Some(index) = monitors
            .iter()
            .position(|m| monitor_rect(m).contains(point))
        {
            return monitors.into_iter().nth(index);
        }
    }
    app.primary_monitor().ok().flatten()
}

/**
 * Where to put a window of `size` (native units) so it is centred on
 * `area`, shrunk to fit if the screen is smaller than the window.
 */
fn centred(area: Rect, width: f64, height: f64) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect {
        x: area.x + (area.width - width) / 2.0,
        y: area.y + (area.height - height) / 2.0,
        width,
        height,
    }
}

fn editor_position(app: &AppHandle) -> String {
    app.try_state::<AppState>()
        .map(|state| state.settings.lock().unwrap().editor_position.clone())
        .unwrap_or_else(|| "center".into())
}

/**
 * Set the main window's outer frame in native units. On macOS this uses a
 * single AppKit `setFrame:display:` call on the main thread so resizing and
 * moving happen in the same frame without a jump.
 */
#[cfg(target_os = "macos")]
fn set_window_frame(window: &WebviewWindow, rect: Rect, _frame_w: f64, _frame_h: f64) {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSScreen;
    use objc2_foundation::{NSPoint, NSRect, NSSize};

    let Ok(ptr) = window.ns_window() else {
        return;
    };
    let ns_window = ptr as usize;
    let apply = move |mtm: MainThreadMarker| {
        let ns_window = ns_window as *mut AnyObject;
        if ns_window.is_null() {
            return;
        }
        let Some(primary) = NSScreen::screens(mtm).iter().next() else {
            return;
        };
        let flip = primary.frame().size.height;
        let frame = NSRect::new(
            NSPoint::new(rect.x, flip - rect.y - rect.height),
            NSSize::new(rect.width, rect.height),
        );
        // SAFETY: live NSWindow owned by Tauri, updated on the main thread.
        unsafe {
            let _: () = msg_send![ns_window, setFrame: frame, display: true];
        }
    };
    if let Some(mtm) = MainThreadMarker::new() {
        apply(mtm);
    } else {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        if window
            .run_on_main_thread(move || {
                if let Some(mtm) = MainThreadMarker::new() {
                    apply(mtm);
                }
                let _ = tx.send(());
            })
            .is_ok()
        {
            let _ = rx.recv_timeout(std::time::Duration::from_millis(500));
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn set_window_frame(window: &WebviewWindow, rect: Rect, frame_w: f64, frame_h: f64) {
    let content_w = (rect.width - frame_w).max(1.0);
    let content_h = (rect.height - frame_h).max(1.0);
    let _ = window.set_size(tauri::PhysicalSize::new(
        content_w.round() as u32,
        content_h.round() as u32,
    ));
    let _ = window.set_position(tauri::PhysicalPosition::new(
        rect.x.round() as i32,
        rect.y.round() as i32,
    ));
}

/**
 * Where to put a window of `width` × `height` (native units, frame included)
 * centered over `target`, shrunk to `area` if bigger and slid back onto
 * `area` if it would hang off an edge.
 */
fn over_area(area: Rect, target: Rect, width: f64, height: f64) -> Rect {
    resized(area, target, width, height)
}

/**
 * Size and center the editor window for a full-screen capture so it is
 * slimmed down (never maximized) and leaves room for all floating panels on
 * macOS, preserving the screenshot's aspect ratio where possible.
 */
#[allow(clippy::too_many_arguments)]
fn full_screen_rect(
    area: Rect,
    image_w: f64,
    image_h: f64,
    frame_w: f64,
    frame_h: f64,
    insets: (f64, f64, f64, f64),
    min_w: f64,
    min_h: f64,
) -> Rect {
    let (il, it, ir, ib) = insets;
    let has_insets = il > 0.0 || it > 0.0 || ir > 0.0 || ib > 0.0;
    let strict_w = (area.width - il - ir).max(0.0);
    let strict_h = (area.height - it - ib).max(0.0);

    let max_w = if has_insets {
        strict_w.min(area.width * FULL_SCREEN_MAX_FRACTION)
    } else {
        area.width * FULL_SCREEN_MAX_FRACTION
    };
    let max_h = if has_insets {
        strict_h.min(area.height * FULL_SCREEN_MAX_FRACTION)
    } else {
        area.height * FULL_SCREEN_MAX_FRACTION
    };
    let comfort_w = if has_insets {
        (strict_w - FLOATING_BREATHING * 2.0)
            .max(min_w.min(strict_w))
            .min(max_w)
    } else {
        max_w
    };
    let comfort_h = if has_insets {
        (strict_h - FLOATING_BREATHING * 2.0)
            .max(min_h.min(strict_h))
            .min(max_h)
    } else {
        max_h
    };

    let avail_content_w = (comfort_w - frame_w).max(1.0);
    let avail_content_h = (comfort_h - frame_h).max(1.0);
    let (fitted_w, fitted_h) = if image_w > 0.0 && image_h > 0.0 {
        let scale = (avail_content_w / image_w)
            .min(avail_content_h / image_h)
            .min(1.0);
        (image_w * scale + frame_w, image_h * scale + frame_h)
    } else {
        (comfort_w, comfort_h)
    };

    let cap_w = if has_insets && strict_w >= min_w {
        strict_w
    } else {
        area.width
    };
    let cap_h = if has_insets && strict_h >= min_h {
        strict_h
    } else {
        area.height
    };
    let width = fitted_w.clamp(min_w.min(cap_w), cap_w);
    let height = fitted_h.clamp(min_h.min(cap_h), cap_h);

    let mut rect = centred(area, width, height);
    if has_insets && width <= strict_w {
        rect.x = rect.x.clamp(area.x + il, area.x + area.width - ir - width);
    }
    if has_insets && height <= strict_h {
        rect.y = rect
            .y
            .clamp(area.y + it, area.y + area.height - ib - height);
    }
    rect
}

/**
 * Move the main window to the target screen, keeping its size, unless it is
 * already there (then the user's own placement stays). Run before showing.
 */
pub fn place_main(app: &AppHandle, window: &WebviewWindow) {
    place_main_with_mode(app, window, CaptureOrigin::default(), "last");
}

/**
 * Position the main window for an incoming capture according to the user's
 * `editorPosition` setting, before the window is revealed.
 */
pub fn place_main_for_capture(app: &AppHandle, window: &WebviewWindow, origin: CaptureOrigin) {
    let mode = editor_position(app);
    place_main_with_mode(app, window, origin, &mode);
}

fn place_main_with_mode(
    app: &AppHandle,
    window: &WebviewWindow,
    origin: CaptureOrigin,
    mode: &str,
) {
    if window.is_fullscreen().unwrap_or(false) {
        return;
    }
    let Some(monitor) = target_monitor_for(app, origin) else {
        return;
    };
    let (Ok(pos), Ok(outer), Ok(inner)) = (
        window.outer_position(),
        window.outer_size(),
        window.inner_size(),
    ) else {
        return;
    };
    let scale = window.scale_factor().unwrap_or(1.0);
    let current = Rect {
        x: native(pos.x as f64, scale),
        y: native(pos.y as f64, scale),
        width: native(outer.width as f64, scale),
        height: native(outer.height as f64, scale),
    };
    let frame_w = native(outer.width.saturating_sub(inner.width) as f64, scale);
    let frame_h = native(outer.height.saturating_sub(inner.height) as f64, scale);

    let same_monitor = monitor_rect(&monitor).contains(current.center());
    if same_monitor && mode == "last" && !origin.full_screen {
        return;
    }
    let maximized = window.is_maximized().unwrap_or(false);
    if maximized {
        let _ = window.unmaximize();
    }
    /*
     * Keep the window the same size on screen: in points on macOS, and on
     * other systems scaled from this screen's pixel density to the new one.
     */
    let ratio = if cfg!(target_os = "macos") || same_monitor {
        1.0
    } else {
        monitor.scale_factor() / scale
    };
    let work = work_rect(&monitor);
    let (w, h) = (current.width * ratio, current.height * ratio);
    let next = match mode {
        "capture" if !origin.full_screen => match origin.area {
            Some(cap) if monitor_rect(&monitor).contains(cap.center()) => {
                over_area(work, cap, w, h)
            }
            _ => centred(work, w, h),
        },
        "last" if same_monitor => resized(work, current, w, h),
        _ => centred(work, w, h),
    };
    set_window_frame(window, next, frame_w, frame_h);
    if maximized && !origin.full_screen {
        let _ = window.maximize();
    }
}

/**
 * Where to put a window of `width` × `height` (native units, frame included)
 * that was at `current`: centred where it was, shrunk to the screen if it is
 * bigger, and slid back onto the screen if it would hang off an edge.
 */
fn resized(area: Rect, current: Rect, width: f64, height: f64) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    let (cx, cy) = current.center();
    Rect {
        x: (cx - width / 2.0).clamp(area.x, area.x + area.width - width),
        y: (cy - height / 2.0).clamp(area.y, area.y + area.height - height),
        width,
        height,
    }
}

/**
 * Size and position the main window for a capture that just opened.
 * `width` × `height` are logical pixels of content. A full-screen window, or a
 * maximized one off macOS (except for full-screen captures, which unmaximize
 * and slim down so they don't mimic the live screen), is left alone.
 */
/// Returns `true` when the window's outer size changed.
pub fn size_main(
    app: &AppHandle,
    window: &WebviewWindow,
    width: f64,
    height: f64,
    capture_id: Option<&str>,
) -> bool {
    if window.is_fullscreen().unwrap_or(false) {
        return false;
    }
    let origin = capture_id
        .map(|id| crate::capture::origin_of(app, id))
        .unwrap_or_default();
    if origin.full_screen {
        if window.is_maximized().unwrap_or(false) {
            let _ = window.unmaximize();
        }
    } else if !cfg!(target_os = "macos") && window.is_maximized().unwrap_or(false) {
        /* macOS calls a window that fills the screen "zoomed"; that is not a choice to keep. */
        return false;
    }
    let Some(monitor) = window
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| target_monitor_for(app, origin))
    else {
        return false;
    };
    let (Ok(pos), Ok(outer), Ok(inner)) = (
        window.outer_position(),
        window.outer_size(),
        window.inner_size(),
    ) else {
        return false;
    };
    let scale = window.scale_factor().unwrap_or(1.0);
    let current = Rect {
        x: native(pos.x as f64, scale),
        y: native(pos.y as f64, scale),
        width: native(outer.width as f64, scale),
        height: native(outer.height as f64, scale),
    };
    /* The title bar and borders, which the content does not get. */
    let frame_w = native(outer.width.saturating_sub(inner.width) as f64, scale);
    let frame_h = native(outer.height.saturating_sub(inner.height) as f64, scale);
    /* Logical pixels are points on macOS and scaled pixels elsewhere. */
    let to_native = if cfg!(target_os = "macos") {
        1.0
    } else {
        scale
    };
    let work = work_rect(&monitor);
    let next = if origin.full_screen {
        let insets = crate::toolbar::floating_insets(app);
        full_screen_rect(
            work,
            width * to_native,
            height * to_native,
            frame_w,
            frame_h,
            insets,
            MIN_WINDOW_W * to_native,
            MIN_WINDOW_H * to_native,
        )
    } else {
        let want_w = width * to_native + frame_w;
        let want_h = height * to_native + frame_h;
        match editor_position(app).as_str() {
            "capture" => match origin.area {
                Some(cap) if monitor_rect(&monitor).contains(cap.center()) => {
                    over_area(work, cap, want_w, want_h)
                }
                _ => centred(work, want_w, want_h),
            },
            "last" => resized(work, current, want_w, want_h),
            _ => centred(work, want_w, want_h),
        }
    };
    let size_changed =
        (next.width - current.width).abs() >= 0.5 || (next.height - current.height).abs() >= 0.5;
    set_window_frame(window, next, frame_w, frame_h);
    size_changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_screens_that_share_a_name() {
        let names = ["DELL", "Built-in", "DELL", "DELL"].map(String::from);
        assert_eq!(
            labels(&names),
            ["DELL", "Built-in", "DELL (2)", "DELL (3)"].map(String::from)
        );
    }

    #[test]
    fn resizes_around_the_window_and_stays_on_screen() {
        let area = Rect {
            x: 0.0,
            y: 25.0,
            width: 1600.0,
            height: 900.0,
        };
        let current = Rect {
            x: 400.0,
            y: 200.0,
            width: 800.0,
            height: 600.0,
        };
        /* Grows around its centre while there is room. */
        assert_eq!(
            resized(area, current, 1000.0, 600.0),
            Rect {
                x: 300.0,
                y: 200.0,
                width: 1000.0,
                height: 600.0
            }
        );
        /* Slides back on screen rather than hang off the bottom. */
        let low = Rect {
            y: 300.0,
            ..current
        };
        assert_eq!(
            resized(area, low, 800.0, 800.0),
            Rect {
                x: 400.0,
                y: 125.0,
                width: 800.0,
                height: 800.0
            }
        );
        /* Never bigger than the screen. */
        assert_eq!(resized(area, current, 3000.0, 2000.0), area);
    }

    #[test]
    fn centres_and_shrinks_to_fit() {
        let area = Rect {
            x: 1000.0,
            y: 25.0,
            width: 1600.0,
            height: 900.0,
        };
        assert_eq!(
            centred(area, 1200.0, 800.0),
            Rect {
                x: 1200.0,
                y: 75.0,
                width: 1200.0,
                height: 800.0
            }
        );
        assert_eq!(
            centred(area, 2000.0, 1000.0),
            Rect {
                x: 1000.0,
                y: 25.0,
                width: 1600.0,
                height: 900.0
            }
        );
    }

    #[test]
    fn places_over_captured_area_and_clamps_to_work_area() {
        let work = Rect {
            x: 0.0,
            y: 25.0,
            width: 1600.0,
            height: 900.0,
        };
        /* Exact match when the capture is at least as big as the window. */
        let cap = Rect {
            x: 300.0,
            y: 200.0,
            width: 800.0,
            height: 600.0,
        };
        assert_eq!(over_area(work, cap, 800.0, 600.0), cap);
        /* Small capture near the top-left corner slides onto the work area. */
        let corner = Rect {
            x: 10.0,
            y: 30.0,
            width: 100.0,
            height: 80.0,
        };
        assert_eq!(
            over_area(work, corner, 760.0, 532.0),
            Rect {
                x: 0.0,
                y: 25.0,
                width: 760.0,
                height: 532.0,
            }
        );
    }

    #[test]
    fn full_screen_rect_leaves_room_for_all_floating_bars() {
        let work = Rect {
            x: 0.0,
            y: 25.0,
            width: 1440.0,
            height: 830.0,
        };
        let insets = (76.0, 76.0, 88.0, 64.0);
        let rect = full_screen_rect(work, 1440.0, 900.0, 0.0, 0.0, insets, 760.0, 532.0);
        assert!(rect.width < work.width);
        assert!(rect.height < work.height);
        assert!(rect.x >= work.x + insets.0);
        assert!(rect.y >= work.y + insets.1);
        assert!(rect.x + rect.width <= work.x + work.width - insets.2);
        assert!(rect.y + rect.height <= work.y + work.height - insets.3);
        /* Aspect ratio is preserved (16:10). */
        let ratio = rect.width / rect.height;
        assert!((ratio - 1440.0 / 900.0).abs() < 0.05, "ratio={ratio}");
    }

    #[test]
    fn full_screen_rect_without_floating_insets_scales_down_and_centers() {
        let work = Rect {
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1040.0,
        };
        let rect = full_screen_rect(
            work,
            1920.0,
            1080.0,
            0.0,
            32.0,
            (0.0, 0.0, 0.0, 0.0),
            760.0,
            532.0,
        );
        assert!(rect.width <= work.width * FULL_SCREEN_MAX_FRACTION + 1.0);
        assert!(rect.height <= work.height * FULL_SCREEN_MAX_FRACTION + 1.0);
        assert!(((rect.x + rect.width / 2.0) - 960.0).abs() < 1.0);
        assert!(((rect.y + rect.height / 2.0) - 520.0).abs() < 1.0);
    }
}

//! Scrolling Capture: select part of the screen, and Lockshot scrolls it a
//! page at a time, saving a screenshot of that area after each scroll, until
//! the content stops moving. Meant for long chat threads (Slack, Discord, Teams) and
//! other pages whose lists are virtualized, so the full history is never in
//! the page source at once.
//!
//! The area is either dragged out, or a window picked by clicking the part
//! of it that scrolls. The scroll is a real scroll-wheel event sent with
//! the pointer at that spot (the middle of a dragged area), so it reaches
//! the pane under it whether or not the window has keyboard focus. In a
//! dragged area, if nothing under the middle scrolls (the area takes in a
//! still window or a header too), other spots are tried until one does; a
//! clicked spot is kept to, so the scroll never wanders to another pane.
//!
//! The pointer only visits the area to scroll. Straight after each scroll
//! it moves onto the border Lockshot draws around the area and waits there
//! while the page is captured, so nothing in the pages shows the hover look
//! (a highlighted row, a message's action bar, a tooltip). Scrolling by
//! dragging the scroll bar instead would not need the visit, but scroll
//! bars are too often hidden until hovered (macOS, Slack, Discord), and a
//! dragged thumb moves by amounts that change as a virtualized list loads.
//!
//! The window under the scroll spot is brought to the front first: the app
//! picked, rather than whatever covered part of it, or Lockshot's own
//! window, which comes forward when the selection overlay closes. If
//! another app covers the spot later, the window is brought back. Pages are
//! read off that window alone when the system allows (macOS, Windows), so
//! a window or notice that pops up in front of it never lands in them;
//! otherwise off the screen.
//!
//! Every run goes to its own folder of numbered files, and the pages are
//! joined into one long image as they come in (see stitch.rs); on macOS the
//! text can be read off them too (see ocr.rs). Esc, the Stop button, or
//! moving the mouse ends it early.

use std::io::Cursor;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use chrono::Local;
use enigo::{Axis, Enigo, Mouse};
use image::RgbaImage;
use tauri::{AppHandle, Manager};

use crate::commands::AppState;
use crate::settings::{self, Settings};
use crate::stitch::{Pane, Stitcher};
use crate::{export, frame, hotkeys, ocr, platform, quick_save, window_list};

static RUNNING: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);
static SKIP_TEXT: AtomicBool = AtomicBool::new(false);

/// The action the temporary Esc hotkey runs while a capture is going.
pub const STOP_ACTION: &str = "scroll-stop";
const STOP_KEY: &str = "Escape";

/// How far the pointer may drift from where Lockshot put it before the run
/// counts the mouse as moved by the user, in the units xcap uses.
const POINTER_SLACK: i32 = 24;
/// After a scroll that changed nothing, wait this much longer and try once
/// more: virtualized lists often load the next batch only after a pause.
const STALL_WAIT: Duration = Duration::from_millis(1500);
/// Aim to scroll this share of the scrolling pane, so pages keep a healthy
/// overlap even with sticky headers or minor scroll overshoot.
const PAGE_SHARE: f64 = 0.65;
/// Give a window brought to the front this long to get there.
const RAISE_WAIT: Duration = Duration::from_millis(300);
/// Leave the pointer on the scroll spot this long after a scroll before
/// moving it away: the OS routes a wheel event to whatever is under the
/// pointer when it processes the event, not when it was posted.
#[cfg(target_os = "macos")]
const SCROLL_LANDS: Duration = Duration::from_millis(30);
#[cfg(not(target_os = "macos"))]
const SCROLL_LANDS: Duration = Duration::from_millis(60);
/// Give a hover look (a row highlight, an action bar) at least this long to
/// fade once the pointer has moved off the area, before capturing.
const HOVER_FADES: Duration = Duration::from_millis(200);
/// Keep the resting spot this far from the display's edges, where macOS
/// shows a hidden menu bar or Dock and runs hot corners.
const EDGE_MARGIN: i32 = 8;

pub fn is_running() -> bool {
    RUNNING.load(Ordering::SeqCst)
}

/// Esc, the Stop button, or a second press of the hotkey.
pub fn stop() {
    debug_log("stop requested");
    STOP.store(true, Ordering::SeqCst);
    /* Give the mouse back at once, not after the files are written. */
    platform::unlock_pointer();
}

/// The Skip button on the Saving notice: stop reading the text and keep
/// what was read so far.
pub fn skip_text() {
    debug_log("skip reading the text");
    SKIP_TEXT.store(true, Ordering::SeqCst);
}

/// The area to scroll and capture, in the units xcap reports displays in
/// (points on macOS, physical pixels elsewhere).
pub struct Target {
    /// The display's top-left corner on the desktop, to find it again.
    pub display: (i32, i32),
    /// The area, relative to the display.
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    /// Where the user clicked to pick a window, relative to the display:
    /// scroll there and only there. None for a dragged area.
    pub spot: Option<(u32, u32)>,
    /// The window under the scroll spot, if any.
    pub window: Option<Window>,
}

/// The window being scrolled: its id, and its bounds relative to the
/// display (it may reach past the display's edges).
pub struct Window {
    pub id: u32,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Where in the area to try scrolling, as fractions of its width and
/// height: the middle first, then the middle of each side's half, then the
/// quarters, until one of them moves the content.
const SPOTS: [(f64, f64); 9] = [
    (0.5, 0.5),
    (0.5, 0.75),
    (0.5, 0.25),
    (0.25, 0.5),
    (0.75, 0.5),
    (0.25, 0.75),
    (0.75, 0.75),
    (0.25, 0.25),
    (0.75, 0.25),
];

impl Target {
    /// The spots to try scrolling at, on the desktop, best first.
    fn spots(&self) -> Vec<(i32, i32)> {
        if let Some((x, y)) = self.spot {
            return vec![(self.display.0 + x as i32, self.display.1 + y as i32)];
        }
        SPOTS
            .iter()
            .map(|&(fx, fy)| {
                (
                    self.display.0 + self.x as i32 + (self.width as f64 * fx).round() as i32,
                    self.display.1 + self.y as i32 + (self.height as f64 * fy).round() as i32,
                )
            })
            .collect()
    }

    /**
     * Where the pointer waits while a page is captured, on the desktop: in
     * the middle of one side of the border frame.rs draws just outside the
     * area. That border is Lockshot's own window, so no app under it sees
     * the pointer and shows a hover look or a tooltip that could reach into
     * the area. None when every side is against the display's edge (the
     * whole screen), where the pointer has to stay on the scroll spot.
     */
    fn rest_spot(&self, display_width: u32, display_height: u32) -> Option<(i32, i32)> {
        let (x, y) = (self.x as i32, self.y as i32);
        let (w, h) = (self.width as i32, self.height as i32);
        let (dw, dh) = (display_width as i32, display_height as i32);
        let half = frame::THICKNESS / 2;
        let fits = |px: i32, py: i32| {
            (EDGE_MARGIN..dw - EDGE_MARGIN).contains(&px)
                && (EDGE_MARGIN..dh - EDGE_MARGIN).contains(&py)
        };
        /* Right first: the side a list's scroll bar is on, so the shortest trip. */
        [
            (x + w + half, y + h / 2),
            (x - 1 - half, y + h / 2),
            (x + w / 2, y + h + half),
            (x + w / 2, y - 1 - half),
        ]
        .into_iter()
        .find(|&(px, py)| fits(px, py))
        .map(|(px, py)| (self.display.0 + px, self.display.1 + py))
    }
}

/// Start the run on its own thread. Returns at once.
pub fn start(app: &AppHandle, target: Target) -> Result<(), String> {
    if RUNNING.swap(true, Ordering::SeqCst) {
        return Err("A scrolling capture is already running.".into());
    }
    STOP.store(false, Ordering::SeqCst);
    SKIP_TEXT.store(false, Ordering::SeqCst);
    let app = app.clone();
    std::thread::spawn(move || {
        /* Give the mouse back however the run ends, even on a panic. */
        let _unlock = UnlockOnDrop;
        let esc = hotkeys::register_extra(&app, STOP_ACTION, STOP_KEY)
            .inspect_err(|err| debug_log(&format!("Esc hotkey not registered: {err}")))
            .is_ok();
        /*
         * The Esc hotkey does not always get through (it did not on macOS
         * with the pointer locked), so also watch the key itself.
         */
        std::thread::spawn(|| {
            while RUNNING.load(Ordering::SeqCst) {
                if platform::escape_down() {
                    debug_log("Esc is down: stopping");
                    stop();
                }
                std::thread::sleep(Duration::from_millis(15));
            }
        });
        let outcome = run(&app, &target);
        if esc {
            hotkeys::unregister_extra(&app, STOP_KEY);
        }
        frame::hide(&app);
        quick_save::set_avoid(&app, None);
        RUNNING.store(false, Ordering::SeqCst);
        match outcome {
            Ok(done) => quick_save::show_scroll_done(
                &app,
                done.dir.display().to_string(),
                done.title,
                done.pages,
                done.thumbnail,
                done.note,
            ),
            Err(err) => quick_save::show_error(&app, err),
        }
    });
    Ok(())
}

struct UnlockOnDrop;

impl Drop for UnlockOnDrop {
    fn drop(&mut self) {
        platform::unlock_pointer();
    }
}

struct Done {
    dir: PathBuf,
    /// What was saved, such as "Saved 12 pages and a long image".
    title: String,
    pages: u32,
    thumbnail: Option<RgbaImage>,
    note: String,
}

/// Moves the pointer, holds it where it was put, and sends scroll-wheel steps.
struct Pointer {
    enigo: Enigo,
    /// Whether the pointer is held still between moves (macOS, Windows).
    locked: bool,
    /// Where Lockshot last put the pointer, to tell when the user moves it.
    at: Option<(i32, i32)>,
}

impl Pointer {
    fn new() -> Result<Self, String> {
        let settings = enigo::Settings {
            open_prompt_to_get_permissions: false,
            ..Default::default()
        };
        let enigo = Enigo::new(&settings)
            .map_err(|err| format!("Lockshot could not control the mouse to scroll: {err}"))?;
        Ok(Self {
            enigo,
            locked: false,
            at: None,
        })
    }

    /// Put the pointer at `point` and hold it there; on Linux, which does
    /// not hold it, just move it. Returns whether it is held.
    fn hold(&mut self, point: (i32, i32)) -> bool {
        self.move_to(point, true);
        self.locked = platform::lock_pointer(point.0, point.1);
        self.at = Some(point);
        self.locked
    }

    /**
     * Move the held pointer to `point`, then keep it held there. On macOS,
     * `platform::move_pointer` updates the event tap's held point before
     * warping so hardware jitter never snaps it back, and only posts a
     * zero-delta MouseMoved when `notify` is true (e.g. parking on the border
     * to clear hover without triggering hover at the scroll spot). On Windows,
     * ClipCursor must be released for the move and re-applied after.
     */
    fn go(&mut self, point: (i32, i32), notify: bool) {
        #[cfg(target_os = "macos")]
        {
            platform::move_pointer(point.0, point.1, notify);
            self.at = Some(point);
        }
        #[cfg(not(target_os = "macos"))]
        {
            if self.locked && cfg!(target_os = "windows") {
                platform::unlock_pointer();
            }
            self.move_to(point, notify);
            if self.locked && !STOP.load(Ordering::SeqCst) {
                platform::lock_pointer(point.0, point.1);
            }
            self.at = Some(point);
        }
    }

    /// Whether the pointer is now away from where Lockshot put it: the
    /// user took the mouse back. Never while it is held: then the mouse is
    /// meant to do nothing, and the next move puts the pointer back anyway.
    fn moved_by_user(&self, app: &AppHandle) -> bool {
        if self.locked {
            return false;
        }
        let (Some((px, py)), Some((x, y))) = (self.at, platform::cursor_point(app)) else {
            return false;
        };
        (x - px).abs() > POINTER_SLACK || (y - py).abs() > POINTER_SLACK
    }

    fn move_to(&mut self, (x, y): (i32, i32), notify: bool) {
        #[cfg(target_os = "macos")]
        platform::move_pointer(x, y, notify);
        #[cfg(target_os = "windows")]
        {
            let _ = notify;
            platform::set_cursor(x, y);
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            let _ = notify;
            let _ = self.enigo.move_mouse(x, y, enigo::Coordinate::Abs);
        }
    }

    /// Scroll by `amount` units: positive moves the content up (towards the
    /// end), negative down. Points on macOS, wheel notches elsewhere.
    fn scroll(&mut self, amount: i32) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        let result = self.enigo.smooth_scroll(amount, Axis::Vertical);
        #[cfg(not(target_os = "macos"))]
        let result = self.enigo.scroll(amount, Axis::Vertical);
        result.map_err(|err| format!("Could not scroll: {err}"))
    }
}

/// Scroll step sizes, in the units Pointer::scroll takes.
struct Step {
    amount: f64,
    min: f64,
    max: f64,
    /// How many image pixels one unit moved the content last time, to
    /// tell the true shift from look-alikes on content that repeats.
    px_per_unit: Option<f64>,
}

impl Step {
    /// `scale`: image pixels per point of the area (2 on Retina).
    fn new(area_height: f64, scale: f64) -> Self {
        if cfg!(target_os = "macos") {
            /* Pixel scrolling: start conservatively so even a smaller
            scrolling pane inside a tall window keeps generous overlap on the
            first probe scroll. */
            Step {
                amount: (area_height * 0.25).clamp(40.0, 240.0),
                min: 20.0,
                max: 8000.0,
                px_per_unit: Some(scale),
            }
        } else {
            /* Wheel notches, about three lines each. */
            Step {
                amount: 3.0,
                min: 1.0,
                max: 60.0,
                px_per_unit: None,
            }
        }
    }

    /// Roughly how far the next step should move the content, in image pixels.
    fn expected(&self) -> Option<usize> {
        self.px_per_unit
            .map(|r| (r * self.units() as f64).round() as usize)
    }

    fn units(&self) -> i32 {
        self.amount.round().max(1.0) as i32
    }

    /// The last step moved the content `moved` image pixels in a pane about
    /// `pane` pixels tall: aim the next one at most of the pane.
    fn adjust(&mut self, moved: usize, pane: usize) {
        if moved == 0 {
            return;
        }
        self.px_per_unit = Some(moved as f64 / self.units() as f64);
        let wanted = pane as f64 * PAGE_SHARE;
        /* Change gently, in case a measurement was off or near the end. */
        let factor = (wanted / moved as f64).clamp(0.25, 2.0);
        self.amount = (self.amount * factor).clamp(self.min, self.max);
    }

    /// The content changed but no overlap was found, so the step may have
    /// skipped past part of it. Go smaller.
    fn shrink(&mut self) {
        self.amount = (self.amount / 2.0).max(self.min);
    }
}

fn run(app: &AppHandle, target: &Target) -> Result<Done, String> {
    let settings = app.state::<AppState>().settings.lock().unwrap().clone();
    let monitor = find_display(target.display)?;
    let spots = target.spots();
    let mut spot = 0;
    let mut point = spots[0];
    let display_width = monitor.width().map_err(|err| err.to_string())?;
    let display_height = monitor.height().map_err(|err| err.to_string())?;
    frame::show(
        app,
        frame::Area {
            x: target.display.0 + target.x as i32,
            y: target.display.1 + target.y as i32,
            width: target.width as i32,
            height: target.height as i32,
        },
        frame::Area {
            x: target.display.0,
            y: target.display.1,
            width: display_width as i32,
            height: display_height as i32,
        },
    );
    let rest = target.rest_spot(display_width, display_height);
    debug_log(&format!("scroll at {point:?}, rest at {rest:?}"));
    let mut pointer = Pointer::new()?;
    let up = settings.scroll_direction == "up";
    let direction = if up { -1 } else { 1 };
    let delay = Duration::from_millis(settings.scroll_delay_ms as u64);
    /* With the pointer moved off, also give the hover look time to go. */
    let settle = if rest.is_some() {
        delay.max(SCROLL_LANDS + HOVER_FADES)
    } else {
        delay
    };
    let max_pages = settings.scroll_max_pages.max(1);

    /* Hold the pointer off the area until the run ends, visiting the
    scroll spot only to scroll; on Linux moving the mouse stops the run
    instead. */
    let locked = pointer.hold(rest.unwrap_or(point));
    if let Some(window) = &target.window {
        window_list::bring_to_front(window.id);
    }

    /* The area is read off the screen, so let the overlay go and the
    window come forward first. */
    std::thread::sleep(Duration::from_millis(250).max(settle).max(RAISE_WAIT));
    let screen = capture_screen(app, &monitor, target)?;
    let source = Source::pick(target, &screen);
    /* Every page from the same source, so they compare exactly. */
    let first = match source {
        Source::Screen => screen,
        Source::Window { .. } => capture(app, &monitor, target, &source)?,
    };

    let dir = output_dir(app, &settings)?;
    let keep_pages = settings.scroll_output != "image";
    let mut writer = Writer::new(dir.clone(), &settings, max_pages, keep_pages);
    /* The text is read off the joined rows, so the stitcher runs whenever
    either is wanted. */
    let keep_image = settings.scroll_output != "pages";
    let reader = (settings.scroll_text && ocr::available()).then(|| ocr::Reader::start(up));
    let mut stitcher = Stitcher::new(
        dir.clone(),
        &settings.format,
        settings.jpeg_quality,
        up,
        keep_image,
        reader,
    );
    let mut thumb_first = Some(first.clone());
    let mut last_frame = Frame::new(&first);
    writer.save(&first)?;
    quick_save::show_scroll_progress(app, writer.pages, &first, locked);
    let mut last = first;

    let scale = last.height() as f64 / target.height.max(1) as f64;
    let mut step = Step::new(target.height as f64, scale);
    let mut stalls = 0;
    /* Whether anything has scrolled yet: until then a scroll that moves
    nothing means the spot is wrong, not that the end was reached. */
    let mut scrolled = false;
    let note;
    loop {
        if STOP.load(Ordering::SeqCst) {
            note = "Stopped".to_string();
            break;
        }
        if writer.pages >= max_pages {
            note = format!("Stopped at the {max_pages}-page limit");
            break;
        }
        /* The user took the mouse back: treat it as Stop. */
        if pointer.moved_by_user(app) {
            note = "Stopped".to_string();
            break;
        }
        /* Another app came up over the spot: bring the window back, or
        the scroll would go to that app. */
        if let Some(window) = &target.window {
            if window_list::frontmost_at(point.0 as f64, point.1 as f64) != Some(window.id) {
                debug_log("something covers the scroll spot: bringing the window back");
                window_list::bring_to_front(window.id);
                sleep_unless_stopped(RAISE_WAIT);
            }
        }
        pointer.go(point, false);
        pointer.scroll(step.units() * direction)?;
        let started = Instant::now();
        if let Some(rest) = rest {
            sleep_unless_stopped(SCROLL_LANDS);
            pointer.go(rest, true);
        }
        let wait = if stalls > 0 {
            settle + STALL_WAIT
        } else {
            settle
        };
        sleep_unless_stopped(wait.saturating_sub(started.elapsed()));
        if STOP.load(Ordering::SeqCst) {
            note = "Stopped".to_string();
            break;
        }

        let next = capture(app, &monitor, target, &source)?;
        if next.dimensions() != last.dimensions() {
            note = "Stopped because the display changed".to_string();
            break;
        }
        let frame = Frame::new(&next);
        let change = compare(&last_frame, &frame, up, step.expected());
        debug_log(&format!(
            "scrolled {} units: {}",
            step.units(),
            match &change {
                Change::Moved(s) => format!("moved {} px in a {} px pane", s.moved, s.pane),
                Change::Changed => "changed, no overlap found".into(),
                Change::Same => "nothing moved".into(),
            }
        ));
        if matches!(change, Change::Same) {
            if !scrolled && spot + 1 < spots.len() {
                spot += 1;
                point = spots[spot];
                debug_log(&format!("nothing scrolled there: trying spot {spot}"));
                continue;
            }
            if !scrolled {
                /* No spot moved anything: one last, longer try at the first. */
                point = spots[0];
            }
            stalls += 1;
            if stalls >= 2 {
                note = if !scrolled && target.spot.is_some() {
                    "Nothing scrolled where you clicked".to_string()
                } else if !scrolled {
                    "Nothing in the area scrolled".to_string()
                } else if up {
                    "Reached the top".to_string()
                } else {
                    "Reached the end".to_string()
                };
                break;
            }
            continue;
        }
        stalls = 0;
        scrolled = true;
        let pane = match &change {
            Change::Moved(shift) => {
                step.adjust(shift.moved, shift.pane);
                let width = next.width();
                stitcher.set_columns(
                    (width * shift.strips.start as u32 / STRIPS)
                        ..(width * shift.strips.end as u32 / STRIPS),
                );
                Some(Pane {
                    moved: shift.moved,
                    top: shift.top,
                    bottom: shift.top + shift.pane,
                })
            }
            _ => {
                step.shrink();
                None
            }
        };
        stitcher.add(&last, &next, pane)?;
        debug_log(&format!(
            "page {} saved, next step {} units",
            writer.pages + 1,
            step.units()
        ));
        writer.save(&next)?;
        quick_save::show_scroll_progress(app, writer.pages, &next, locked);
        last_frame = frame;
        last = next;
    }

    /*
     * Joining the long image and reading the text can take a while: say it
     * stopped, and give back the mouse and the screen, straight away.
     */
    platform::unlock_pointer();
    frame::hide(app);
    quick_save::set_avoid(app, None);
    quick_save::show_scroll_saving(app, writer.pages, &last, &note, "Saving…", false);

    let mut saved = Vec::new();
    if keep_pages {
        saved.push(if writer.pages == 1 {
            "1 page".to_string()
        } else {
            format!("{} pages", writer.pages)
        });
    }
    let pages = writer.pages;
    let (files, text) = stitcher.finish(
        &last,
        &mut |stage, skippable| {
            quick_save::show_scroll_saving(app, pages, &last, &note, &stage, skippable)
        },
        &|| SKIP_TEXT.load(Ordering::SeqCst),
    )?;
    match files.len() {
        0 => {}
        1 => saved.push("a long image".to_string()),
        n => saved.push(format!("a long image in {n} parts")),
    }
    /* Skipped before anything was read: there is no text to save. */
    if let Some(text) = text.filter(|t| t.whole || !t.empty) {
        let path = writer.dir.join("Text.txt");
        std::fs::write(&path, text.text)
            .map_err(|err| format!("Could not write {}: {err}", path.display()))?;
        saved.push(
            if text.whole {
                "the text"
            } else {
                "part of the text"
            }
            .to_string(),
        );
    }

    /* Read top to bottom: when scrolling up, the last page is the top. */
    if up {
        if keep_pages {
            writer.reverse()?;
        }
        thumb_first = Some(last);
    }
    Ok(Done {
        dir: writer.dir,
        title: format!("Saved {}", join_and(&saved)),
        pages: writer.pages,
        thumbnail: thumb_first,
        note,
    })
}

/// "a", "a and b", "a, b and c".
fn join_and(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// Each step of a run, in dev builds, for tuning on real apps: printed,
/// and appended to lockshot-scrolling.log in the temp folder.
fn debug_log(line: &str) {
    if cfg!(debug_assertions) {
        use std::io::Write;
        eprintln!("[scrolling] {line}");
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(std::env::temp_dir().join("lockshot-scrolling.log"))
        {
            let _ = writeln!(file, "{line}");
        }
    }
}

fn sleep_unless_stopped(total: Duration) {
    let until = Instant::now() + total;
    while Instant::now() < until && !STOP.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(25).min(until - Instant::now()));
    }
}

fn find_display((x, y): (i32, i32)) -> Result<xcap::Monitor, String> {
    xcap::Monitor::all()
        .map_err(|err| err.to_string())?
        .into_iter()
        .find(|m| m.x().ok() == Some(x) && m.y().ok() == Some(y))
        .ok_or_else(|| "That display is no longer available.".to_string())
}

/// Where each page is read from.
enum Source {
    /// The area of the screen, with the progress notice moved off it.
    Screen,
    /// The window alone, cut to the area: `crop` is x, y, width, height
    /// in the window image's pixels.
    Window {
        window: xcap::Window,
        crop: (u32, u32, u32, u32),
    },
}

/// Below this mean grey difference, the window's own image cut to the area
/// counts as the same picture as the screen there.
const SAME_PICTURE: f64 = 2.0;

impl Source {
    /**
     * Read pages off the window when it can be captured on its own and the
     * area lies inside it, so windows that come up in front never spoil
     * them. Checked against `screen`, the area captured off the screen
     * just now with the window in front: the cut must line up with it
     * exactly, which also catches window images with frames or borders
     * trimmed differently from their bounds (Windows).
     */
    fn pick(target: &Target, screen: &RgbaImage) -> Source {
        if cfg!(target_os = "linux") {
            /* X11 reads window pixels off the screen anyway. */
            return Source::Screen;
        }
        let Some(w) = &target.window else {
            return Source::Screen;
        };
        let inside = target.x as f64 >= w.x - 0.5
            && target.y as f64 >= w.y - 0.5
            && (target.x + target.width) as f64 <= w.x + w.width + 0.5
            && (target.y + target.height) as f64 <= w.y + w.height + 0.5;
        if !inside {
            debug_log("area reaches past the window: reading the screen");
            return Source::Screen;
        }
        let found = window_list::find(w.id).and_then(|window| {
            let image = window.capture_image().map_err(|err| err.to_string())?;
            Ok((window, image))
        });
        let (window, image) = match found {
            Ok(found) => found,
            Err(err) => {
                debug_log(&format!("window not captured ({err}): reading the screen"));
                return Source::Screen;
            }
        };
        let scale = image.width() as f64 / w.width.max(1.0);
        let crop = (
            ((target.x as f64 - w.x) * scale).round().max(0.0) as u32,
            ((target.y as f64 - w.y) * scale).round().max(0.0) as u32,
            screen.width(),
            screen.height(),
        );
        let source = Source::Window { window, crop };
        let fits = match source.cut(&image) {
            Some(cut) => {
                let off = misfit(
                    &Frame::new(screen),
                    &Frame::new(&cut),
                    0,
                    0..cut.height() as usize,
                    0..cut.width() as usize,
                );
                debug_log(&format!("window image cut to the area differs by {off:.2}"));
                off < SAME_PICTURE
            }
            None => false,
        };
        if fits {
            debug_log("reading pages off the window");
            source
        } else {
            debug_log("window image does not line up: reading the screen");
            Source::Screen
        }
    }

    /// The area out of a capture of the window, or None if it no longer
    /// holds it (the window shrank).
    fn cut(&self, image: &RgbaImage) -> Option<RgbaImage> {
        let Source::Window {
            crop: (x, y, w, h), ..
        } = *self
        else {
            return None;
        };
        (x + w <= image.width() && y + h <= image.height())
            .then(|| image::imageops::crop_imm(image, x, y, w, h).to_image())
    }
}

/// The selected area as it is now.
fn capture(
    app: &AppHandle,
    monitor: &xcap::Monitor,
    target: &Target,
    source: &Source,
) -> Result<RgbaImage, String> {
    if let Source::Window { window, .. } = source {
        let image = window
            .capture_image()
            .map_err(|err| format!("Could not capture the window: {err}"))?;
        return source
            .cut(&image)
            .ok_or_else(|| "The window got smaller than the area being captured.".to_string());
    }
    capture_screen(app, monitor, target)
}

/// The selected area as it is on screen now, with the toast out of the way.
fn capture_screen(
    app: &AppHandle,
    monitor: &xcap::Monitor,
    target: &Target,
) -> Result<RgbaImage, String> {
    if quick_save::park_if_covering(app) {
        std::thread::sleep(Duration::from_millis(120));
    }
    let image = monitor
        .capture_region(target.x, target.y, target.width, target.height)
        .map_err(|err| format!("Could not capture the screen: {err}"))?;
    if image.width() < 2 || image.height() < 2 {
        return Err("The selected area could not be captured.".into());
    }
    Ok(image)
}

/// A new folder for this run, named from the file name template.
fn output_dir(app: &AppHandle, settings: &Settings) -> Result<PathBuf, String> {
    let parent = settings::resolved_quick_save_dir(app, settings);
    let stem = quick_save::file_stem(&settings.filename_template, Local::now(), 0, 0);
    let dir = unique_dir(&parent, &format!("{stem} Scrolling"));
    std::fs::create_dir_all(&dir)
        .map_err(|err| format!("Could not create {}: {err}", dir.display()))?;
    Ok(dir)
}

fn unique_dir(parent: &Path, name: &str) -> PathBuf {
    let first = parent.join(name);
    if !first.exists() {
        return first;
    }
    (2..)
        .map(|n| parent.join(format!("{name} {n}")))
        .find(|p| !p.exists())
        .expect("an unused folder name")
}

/// Writes the pages as 001.png, 002.png… in the default format.
struct Writer {
    dir: PathBuf,
    format: String,
    quality: u8,
    digits: usize,
    pages: u32,
    /// Write the pages, or only count them (just the long image is kept).
    keep: bool,
}

impl Writer {
    fn new(dir: PathBuf, settings: &Settings, max_pages: u32, keep: bool) -> Self {
        Self {
            keep,
            dir,
            format: settings.format.clone(),
            quality: settings.jpeg_quality,
            digits: max_pages.to_string().len().max(3),
            pages: 0,
        }
    }

    fn path(&self, page: u32, prefix: &str) -> PathBuf {
        let ext = export::extension(&self.format);
        self.dir
            .join(format!("{prefix}{page:0width$}.{ext}", width = self.digits))
    }

    fn save(&mut self, image: &RgbaImage) -> Result<(), String> {
        if !self.keep {
            self.pages += 1;
            return Ok(());
        }
        let mut png = Vec::new();
        image
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .map_err(|err| format!("Could not encode the capture: {err}"))?;
        let path = self.path(self.pages + 1, "");
        export::write(&png, &self.format, self.quality, &path)?;
        self.pages += 1;
        Ok(())
    }

    /// Renumber so the first file is the last page taken.
    fn reverse(&self) -> Result<(), String> {
        let rename = |from: &Path, to: &Path| {
            std::fs::rename(from, to).map_err(|err| format!("Could not rename a page: {err}"))
        };
        for page in 1..=self.pages {
            rename(&self.path(page, ""), &self.path(page, "."))?;
        }
        for page in 1..=self.pages {
            rename(&self.path(page, "."), &self.path(self.pages + 1 - page, ""))?;
        }
        Ok(())
    }
}

/// The area is compared in this many vertical strips so narrow sidebars and
/// overlay scrollbars can be isolated without throwing away the content pane.
const STRIPS: u32 = 16;

/**
 * A captured page's rows, hashed separately in vertical strips alongside a
 * grayscale buffer. Comparing whole rows hides movement whenever a sidebar,
 * scrollbar or fixed chrome sits beside the scrolling pane; combining strip
 * hashes with grayscale pixel matching also tolerates subpixel font smoothing,
 * translucent backdrops and fading scrollbars.
 */
struct Frame {
    strips: Vec<Vec<Row>>,
    /// The page in grey, to locate and verify shifts directly on pixels even
    /// when subtle noise breaks exact row hashes.
    grey: Vec<u8>,
    width: usize,
    height: usize,
}

impl Frame {
    fn new(image: &RgbaImage) -> Self {
        let width = image.width();
        let strips = (0..STRIPS)
            .map(|i| {
                let x0 = width * i / STRIPS;
                let x1 = (width * (i + 1) / STRIPS).max(x0 + 1).min(width);
                (0..image.height()).map(|y| row(image, y, x0, x1)).collect()
            })
            .collect();
        let grey = image
            .pixels()
            .map(|p| ((p[0] as u32 * 77 + p[1] as u32 * 150 + p[2] as u32 * 29) >> 8) as u8)
            .collect();
        Frame {
            strips,
            grey,
            width: width as usize,
            height: image.height() as usize,
        }
    }
}

/// Horizontal pixel range of strip `i` within an image of `width` pixels.
fn strip_range(width: usize, i: usize) -> Range<usize> {
    let strips = STRIPS as usize;
    let x0 = width * i / strips;
    let x1 = (width * (i + 1) / strips).max(x0 + 1).min(width);
    x0..x1
}

/// Mean absolute grey difference between `older[y_old]` and `newer[y_new]`
/// across `columns`, striding by `stride` pixels.
fn row_grey_diff(
    older: &Frame,
    newer: &Frame,
    y_old: usize,
    y_new: usize,
    columns: Range<usize>,
    stride: usize,
) -> f64 {
    let cols = columns.start..columns.end.min(older.width).min(newer.width);
    if cols.is_empty() {
        return 0.0;
    }
    let stride = stride.max(1);
    let a = &newer.grey[y_new * newer.width..];
    let b = &older.grey[y_old * older.width..];
    let mut total = 0u64;
    let mut count = 0u64;
    let mut x = cols.start;
    while x < cols.end {
        total += a[x].abs_diff(b[x]) as u64;
        count += 1;
        x += stride;
    }
    total as f64 / count.max(1) as f64
}

/// How badly `after` matches `before` with the content moved up `moved`
/// rows: the mean grey difference between `after[y]` and `before[y +
/// moved]` over `rows` and `columns` of `after`. 0 is a perfect match.
fn misfit(
    before: &Frame,
    after: &Frame,
    moved: usize,
    rows: Range<usize>,
    columns: Range<usize>,
) -> f64 {
    let height = before.height.min(after.height);
    let rows = rows.start..rows.end.min(height.saturating_sub(moved));
    let columns = columns.start..columns.end.min(before.width).min(after.width);
    if rows.is_empty() || columns.is_empty() {
        return f64::MAX;
    }
    let mut total = 0u64;
    for y in rows.clone() {
        let a = &after.grey[y * after.width..][columns.clone()];
        let b = &before.grey[(y + moved) * before.width..][columns.clone()];
        total += a
            .iter()
            .zip(b)
            .map(|(p, q)| p.abs_diff(*q) as u64)
            .sum::<u64>();
    }
    total as f64 / (rows.len() * columns.len()) as f64
}

/// Below this mean grey difference two pages count as the same picture.
/// Identical captures can still differ faintly (smoothing, a fading
/// scroll bar), which is enough to throw the exact row hashes.
const STILL_NOISE: f64 = 1.0;
/// Mean grey difference within a strip above which a row counts as changed.
const STILL_ROW_THRESH: f64 = 2.0;
/// Maximum strip grey error for a row to count as matching at a candidate shift.
const MATCH_ROW_THRESH: f64 = 5.0;
/// Strip grey error above which a row is clearly mismatched (fixed chrome or wrong offset).
const BAD_ROW_THRESH: f64 = 11.0;

/// A row of a strip: its hash, and whether it is one flat colour (blank
/// rows match anywhere, so they are no use for finding the scroll).
#[derive(Clone, Copy, PartialEq, Eq)]
struct Row {
    hash: u64,
    flat: bool,
}

fn row(image: &RgbaImage, y: u32, x0: u32, x1: u32) -> Row {
    let width = image.width() as usize;
    let raw = image.as_raw();
    let start = (y as usize * width + x0 as usize) * 4;
    let end = (y as usize * width + x1 as usize) * 4;
    let pixels = &raw[start..end];
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in pixels {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    let (pixels4, _) = pixels.as_chunks::<4>();
    let flat = pixels4.iter().all(|p| p == &pixels4[0]);
    Row { hash, flat }
}

/// What a scroll did to the area.
enum Change {
    /// The content moved by a measurable amount.
    Moved(Shift),
    /// Much of it changed, but no overlap was found: the step may have
    /// skipped past some content, or the app swapped in new messages.
    Changed,
    /// Nothing moved; at most a caret blinked or a badge changed.
    Same,
}

/// Compare two pages. `up`: the scroll was towards the top, so the
/// content moved down the window.
fn compare(before: &Frame, after: &Frame, up: bool, expected: Option<usize>) -> Change {
    /* Measured as content moving up from `older` to `newer`. */
    let (older, newer) = if up { (after, before) } else { (before, after) };
    if let Some(shift) = find_shift(older, newer, expected) {
        return Change::Moved(shift);
    }
    if misfit(before, after, 0, 0..after.height, 0..after.width) < STILL_NOISE {
        return Change::Same;
    }
    /*
     * Check whether a substantial region genuinely changed in grayscale (not
     * just 1-bit pixel noise or a blinking caret).
     */
    let height = before.height.min(after.height);
    let width = before.width.min(after.width);
    let strips = before.strips.len().min(after.strips.len());
    let (mut compared, mut differing) = (0usize, 0usize);
    for s in 0..strips {
        let cols = strip_range(width, s);
        let stride = if cols.len() > 32 { 2 } else { 1 };
        for y in 0..height {
            if before.strips[s][y].flat && after.strips[s][y].flat {
                continue;
            }
            compared += 1;
            if row_grey_diff(before, after, y, y, cols.clone(), stride) > STILL_ROW_THRESH {
                differing += 1;
            }
        }
    }
    if compared >= 8 && differing * 4 >= compared {
        Change::Changed
    } else {
        Change::Same
    }
}

struct Shift {
    /// How far the content moved, in image pixels.
    moved: usize,
    /// Where the moving pane starts, in rows from the top.
    top: usize,
    /// The strips that moved: the pane's columns, in `STRIPS`ths of the width.
    strips: Range<usize>,
    /// Distance from `top` to the last verified row of the moving pane (`top + pane == bottom`).
    pane: usize,
}

struct CandidateEval {
    moved: usize,
    ov_top: usize,
    ov_bottom: usize,
    agree_strips: Vec<usize>,
    strong_rows: usize,
    mean_shift_e: f64,
    coverage: f64,
}

/// Compact 32-sample horizontal grayscale signature of a row across `xs`.
const SIG_COLS: usize = 32;

fn row_signature(frame: &Frame, y: usize, xs: &[usize; SIG_COLS]) -> [u8; SIG_COLS] {
    let row = &frame.grey[y * frame.width..];
    let mut sig = [0u8; SIG_COLS];
    for (dst, &x) in sig.iter_mut().zip(xs) {
        *dst = row[x];
    }
    sig
}

fn sig_diff(a: &[u8; SIG_COLS], b: &[u8; SIG_COLS]) -> u32 {
    a.iter().zip(b).map(|(p, q)| p.abs_diff(*q) as u32).sum()
}

fn sig_contrast(sig: &[u8; SIG_COLS]) -> u8 {
    let (mut lo, mut hi) = (255u8, 0u8);
    for &v in sig {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    hi - lo
}

/// Evaluate one candidate vertical offset `d` on the grayscale pixels,
/// isolating the strips that agree (dropping fading scrollbars/floating
/// overlays) and extracting the contiguous scrolling overlap `[ov_top..=ov_bottom]`
/// without ever bleeding into static headers or footers.
fn evaluate_shift(
    older: &Frame,
    newer: &Frame,
    moving: &[usize],
    strip_still: &[Vec<f64>],
    active_top: usize,
    active_bottom: usize,
    d: usize,
) -> Option<CandidateEval> {
    let height = older.height.min(newer.height);
    let width = older.width.min(newer.width);
    if d == 0 || d >= height {
        return None;
    }
    let overlap_end = active_bottom.saturating_sub(d);
    if overlap_end < active_top {
        return None;
    }

    /*
     * 1. Pick the moving strips that actually agree at offset `d`: a fading
     * overlay scrollbar on the rightmost strip has high shift error and is
     * cleanly dropped here, while requiring at least two-thirds of the moving
     * strips to agree prevents a single scrollbar or repeating column from
     * winning over the real content.
     */
    let mut agree_strips = Vec::with_capacity(moving.len());
    for &s in moving {
        let cols = strip_range(width, s);
        let stride = if cols.len() > 32 { 2 } else { 1 };
        let (mut s_shift, mut s_still, mut count) = (0.0, 0.0, 0usize);
        let mut y = active_top;
        while y <= overlap_end {
            let st = strip_still[s][y];
            if st > STILL_ROW_THRESH {
                s_shift += row_grey_diff(older, newer, y + d, y, cols.clone(), stride);
                s_still += st;
                count += 1;
            }
            y += 2;
        }
        if count >= 4 {
            let mean_sh = s_shift / count as f64;
            let mean_st = s_still / count as f64;
            if mean_sh < mean_st * 0.55 && mean_sh <= 10.0 {
                agree_strips.push(s);
            }
        }
    }
    let min_agree = (moving.len() * 2).div_ceil(3).max(1);
    if agree_strips.len() < min_agree {
        return None;
    }

    /*
     * 2. Per-row worst-strip error across the agreeing strips. Using the max
     * across agreeing strips catches even a short line of text on one side of
     * a wide pane while rejecting any row where fixed chrome or a wrong
     * harmonic disagrees in even one strip.
     */
    let overlap_len = height - d;
    let strip_cols: Vec<(usize, Range<usize>, usize)> = agree_strips
        .iter()
        .map(|&s| {
            let cols = strip_range(width, s);
            let stride = if cols.len() > 32 { 2 } else { 1 };
            (s, cols, stride)
        })
        .collect();

    let mut still_max = vec![0.0f64; height];
    for y in 0..height {
        let mut m = 0.0f64;
        for &(s, _, _) in &strip_cols {
            m = m.max(strip_still[s][y]);
        }
        still_max[y] = m;
    }

    let mut shift_max = vec![0.0f64; overlap_len];
    let mut shift_mean = vec![0.0f64; overlap_len];
    let mut still_mean = vec![0.0f64; overlap_len];
    for y in 0..overlap_len {
        let mut sh_max = 0.0f64;
        let mut sh_sum = 0.0f64;
        let mut st_sum = 0.0f64;
        for &(s, ref cols, stride) in &strip_cols {
            let sh = row_grey_diff(older, newer, y + d, y, cols.clone(), stride);
            sh_max = sh_max.max(sh);
            sh_sum += sh;
            st_sum += strip_still[s][y];
        }
        let n = strip_cols.len() as f64;
        shift_max[y] = sh_max;
        shift_mean[y] = sh_sum / n;
        still_mean[y] = st_sum / n;
    }

    let is_changed = |y: usize| still_max[y] > STILL_ROW_THRESH;
    let is_good = |y: usize| shift_max[y] <= MATCH_ROW_THRESH;
    let is_strong = |y: usize| is_good(y) && is_changed(y) && shift_max[y] < still_max[y] * 0.6;
    let is_bad = |y: usize| shift_max[y] > BAD_ROW_THRESH;

    /*
     * 3. Find the contiguous non-BAD overlap band with the most STRONG rows,
     * tolerating up to 2 BAD rows inside the band (e.g. a 1px caret/divider)
     * so an isolated coincidental match in a fixed header or footer can never
     * expand the pane across static chrome.
     */
    const MAX_GAP: usize = 2;
    let (mut best_run, mut best_strong) = (None::<(usize, usize)>, 0usize);
    let mut y = 0;
    while y < overlap_len {
        if is_bad(y) {
            y += 1;
            continue;
        }
        let run_start = y;
        let mut run_end = y;
        let mut strong = 0usize;
        let mut gap = 0usize;
        while y < overlap_len {
            if is_bad(y) {
                gap += 1;
                if gap > MAX_GAP {
                    break;
                }
            } else {
                gap = 0;
                run_end = y;
                if is_strong(y) {
                    strong += 1;
                }
            }
            y += 1;
        }
        if strong > best_strong {
            best_strong = strong;
            best_run = Some((run_start, run_end));
        }
    }
    let (run_start, run_end) = best_run?;

    /*
     * 4. Trim leading/trailing rows that stayed identical in place (fixed
     * header/footer padding). At the bottom, also keep blank rows whose
     * source row `y + d` changed in place (proving `y + d` is inside the
     * scrolling pane, not a static footer).
     */
    let ov_top = (run_start..=run_end).find(|&y| is_changed(y))?;
    let ov_bottom = (ov_top..=run_end)
        .rev()
        .find(|&y| is_changed(y) || still_max[y + d] > STILL_ROW_THRESH)?;

    let mut strong_rows = 0usize;
    let mut changed_rows = 0usize;
    let mut good_changed = 0usize;
    let mut sum_shift = 0.0f64;
    let mut sum_still = 0.0f64;
    for y in ov_top..=ov_bottom {
        if is_changed(y) {
            changed_rows += 1;
            sum_shift += shift_mean[y];
            sum_still += still_mean[y];
            if is_good(y) {
                good_changed += 1;
                if is_strong(y) {
                    strong_rows += 1;
                }
            }
        }
    }
    let min_strong = if height < 64 { 4 } else { 8 };
    if strong_rows < min_strong || changed_rows == 0 {
        return None;
    }
    let mean_shift_e = sum_shift / changed_rows as f64;
    let mean_still_e = sum_still / changed_rows as f64;
    let coverage = good_changed as f64 / changed_rows as f64;
    if mean_shift_e >= mean_still_e * 0.45 || mean_shift_e > 6.0 || coverage < 0.70 {
        return None;
    }
    Some(CandidateEval {
        moved: d,
        ov_top,
        ov_bottom,
        agree_strips,
        strong_rows,
        mean_shift_e,
        coverage,
    })
}

/**
 * How far the content moved up from `older` to `newer`: the offset `d` where
 * `newer[y]` matches `older[y + d]` over the scrolling pane.
 *
 * Combines fast changed-row hash voting with a coarse-to-fine grayscale
 * signature search so both pixel-exact renders and noisy/subpixel/scrollbar
 * captures produce the right candidate offsets, then verifies candidates
 * directly on the grayscale pixels to determine the exact shift and pane
 * bounds without bleeding into fixed headers, footers or sidebars.
 */
fn find_shift(older: &Frame, newer: &Frame, expected: Option<usize>) -> Option<Shift> {
    use std::collections::{BTreeSet, HashMap};

    let height = older.height.min(newer.height);
    let width = older.width.min(newer.width);
    let num_strips = older.strips.len().min(newer.strips.len());
    if height < 16 || width < 4 || num_strips == 0 {
        return None;
    }

    /* 1. Per-strip in-place grayscale differences: pick strips that actually changed. */
    let mut strip_still: Vec<Vec<f64>> = Vec::with_capacity(num_strips);
    let mut changed_counts = Vec::with_capacity(num_strips);
    for s in 0..num_strips {
        let cols = strip_range(width, s);
        let stride = if cols.len() > 32 { 2 } else { 1 };
        let mut diffs = Vec::with_capacity(height);
        let mut changed = 0usize;
        for y in 0..height {
            let d = row_grey_diff(older, newer, y, y, cols.clone(), stride);
            if d > STILL_ROW_THRESH {
                changed += 1;
            }
            diffs.push(d);
        }
        changed_counts.push(changed);
        strip_still.push(diffs);
    }
    let max_changed = changed_counts.iter().copied().max().unwrap_or(0);
    if max_changed < 8 {
        return None;
    }
    let moving: Vec<usize> = (0..num_strips)
        .filter(|&s| changed_counts[s] >= 8 && changed_counts[s] * 4 >= max_changed)
        .collect();
    if moving.is_empty() {
        return None;
    }

    let row_changed: Vec<bool> = (0..height)
        .map(|y| moving.iter().any(|&s| strip_still[s][y] > STILL_ROW_THRESH))
        .collect();
    let active_top = row_changed.iter().position(|&c| c)?;
    let active_bottom = row_changed.iter().rposition(|&c| c)?;
    let active_span = active_bottom.saturating_sub(active_top);
    if active_span < 8 {
        return None;
    }
    let max_d = active_span.saturating_sub(6).max(1);

    let mut candidates: BTreeSet<usize> = BTreeSet::new();

    /* 2A. Candidate source 1: exact row-hash voting on changed, non-flat rows only. */
    let mut votes = vec![0usize; height];
    let mut positions: Vec<HashMap<u64, Vec<usize>>> = Vec::with_capacity(moving.len());
    for &s in &moving {
        let mut at: HashMap<u64, Vec<usize>> = HashMap::new();
        for (y, r) in older.strips[s]
            .iter()
            .enumerate()
            .take(active_bottom + 1)
            .skip(active_top)
        {
            if !r.flat {
                at.entry(r.hash).or_default().push(y);
            }
        }
        at.retain(|_, list| list.len() <= 64);
        for (y, r) in newer.strips[s]
            .iter()
            .enumerate()
            .take(active_bottom + 1)
            .skip(active_top)
        {
            if r.flat || *r == older.strips[s][y] {
                continue;
            }
            for &from in at.get(&r.hash).map(Vec::as_slice).unwrap_or(&[]) {
                if from > y {
                    votes[from - y] += 1;
                }
            }
        }
        positions.push(at);
    }
    let mut counted = vec![0usize; height + 1];
    for y in 0..height {
        let add = if y >= active_top && y <= active_bottom {
            moving
                .iter()
                .zip(&positions)
                .filter(|(&s, at)| {
                    let r = newer.strips[s][y];
                    !r.flat && r != older.strips[s][y] && at.contains_key(&r.hash)
                })
                .count()
        } else {
            0
        };
        counted[y + 1] = counted[y] + add;
    }
    let mut by_votes: Vec<(usize, usize)> = (1..=max_d)
        .filter(|&d| votes[d] >= 4)
        .map(|d| (d, votes[d]))
        .collect();
    by_votes.sort_by_key(|&(_, v)| std::cmp::Reverse(v));
    for &(d, _) in by_votes.iter().take(10) {
        candidates.insert(d);
    }
    let mut by_ratio: Vec<(usize, f64)> = (1..=max_d)
        .filter(|&d| votes[d] >= 6)
        .map(|d| {
            let denom =
                counted[(active_bottom + 1).saturating_sub(d)].saturating_sub(counted[active_top]);
            (d, votes[d] as f64 / denom.max(1) as f64)
        })
        .collect();
    by_ratio.sort_by(|a, b| b.1.total_cmp(&a.1));
    for &(d, _) in by_ratio.iter().take(10) {
        candidates.insert(d);
    }

    /* 2B. Candidate source 2: coarse-to-fine grayscale signature search. */
    let moving_xs: Vec<usize> = moving.iter().flat_map(|&s| strip_range(width, s)).collect();
    if !moving_xs.is_empty() {
        let mut xs = [0usize; SIG_COLS];
        for (i, dst) in xs.iter_mut().enumerate() {
            *dst = moving_xs[i * moving_xs.len() / SIG_COLS];
        }
        let older_sig: Vec<[u8; SIG_COLS]> = (active_top..=active_bottom)
            .map(|y| row_signature(older, y, &xs))
            .collect();
        let newer_sig: Vec<[u8; SIG_COLS]> = (active_top..=active_bottom)
            .map(|y| row_signature(newer, y, &xs))
            .collect();
        let mut probes: Vec<usize> = (active_top..=active_bottom)
            .filter(|&y| row_changed[y] && sig_contrast(&newer_sig[y - active_top]) >= 4)
            .collect();
        if probes.len() > 80 {
            let step = probes.len() as f64 / 80.0;
            probes = (0..80)
                .map(|i| probes[(i as f64 * step) as usize])
                .collect();
        }
        /*
         * Build 4-row vertically smoothed signatures for the coarse scan so
         * sharp 1px text edges widen into a 5–7px basin that stepping by 3
         * can never hop over, then refine each coarse peak on the raw 1px
         * signatures.
         */
        let smooth = |sigs: &[[u8; SIG_COLS]]| -> Vec<[u8; SIG_COLS]> {
            if sigs.len() < 4 {
                return sigs.to_vec();
            }
            (0..sigs.len())
                .map(|i| {
                    let end = (i + 4).min(sigs.len());
                    let n = (end - i) as u32;
                    let mut out = [0u8; SIG_COLS];
                    for c in 0..SIG_COLS {
                        let sum: u32 = (i..end).map(|r| sigs[r][c] as u32).sum();
                        out[c] = (sum / n) as u8;
                    }
                    out
                })
                .collect()
        };
        let older_smooth = smooth(&older_sig);
        let newer_smooth = smooth(&newer_sig);
        let sig_score = |d: usize, old: &[[u8; SIG_COLS]], new: &[[u8; SIG_COLS]]| -> Option<f64> {
            let (mut err, mut still, mut count) = (0u64, 0u64, 0u64);
            for &y in &probes {
                if y + d > active_bottom {
                    break;
                }
                let idx = y - active_top;
                err += sig_diff(&new[idx], &old[idx + d]) as u64;
                still += sig_diff(&new[idx], &old[idx]) as u64;
                count += 1;
            }
            if count < 4 {
                return None;
            }
            let mean_err = err as f64 / (count * SIG_COLS as u64) as f64;
            let mean_still = still as f64 / (count * SIG_COLS as u64) as f64;
            if mean_err < mean_still * 0.85 {
                Some(mean_err)
            } else {
                None
            }
        };

        let mut coarse: Vec<(usize, f64)> = (1..=max_d)
            .step_by(3)
            .filter_map(|d| sig_score(d, &older_smooth, &newer_smooth).map(|e| (d, e)))
            .collect();
        coarse.sort_by(|a, b| a.1.total_cmp(&b.1));
        let mut seeds: Vec<usize> = coarse.iter().take(16).map(|&(d, _)| d).collect();
        if let Some(e) = expected.filter(|&e| e >= 1 && e <= max_d) {
            seeds.push(e);
        }
        for seed in seeds {
            let lo = seed.saturating_sub(3).max(1);
            let hi = (seed + 3).min(max_d);
            if let Some((best_d, _)) = (lo..=hi)
                .filter_map(|d| sig_score(d, &older_sig, &newer_sig).map(|e| (d, e)))
                .min_by(|a, b| a.1.total_cmp(&b.1))
            {
                candidates.insert(best_d);
            }
        }
    }

    if let Some(e) = expected.filter(|&e| e >= 1 && e <= max_d) {
        candidates.insert(e);
    }

    /* 3. Verify every candidate on the full grayscale pixels. */
    let evals: Vec<CandidateEval> = candidates
        .into_iter()
        .filter_map(|d| {
            evaluate_shift(
                older,
                newer,
                &moving,
                &strip_still,
                active_top,
                active_bottom,
                d,
            )
        })
        .collect();
    if evals.is_empty() {
        return None;
    }

    let best_strips = evals
        .iter()
        .map(|e| e.agree_strips.len())
        .max()
        .unwrap_or(0);
    let top_strips: Vec<&CandidateEval> = evals
        .iter()
        .filter(|e| e.agree_strips.len() == best_strips)
        .collect();
    let best_err = top_strips
        .iter()
        .map(|e| e.mean_shift_e)
        .fold(f64::MAX, f64::min);
    let best_cov = top_strips.iter().map(|e| e.coverage).fold(0.0, f64::max);
    let err_cap = (best_err * 1.35 + 0.5).min(6.0);
    let cov_floor = best_cov * 0.92;
    let near_best: Vec<&CandidateEval> = top_strips
        .into_iter()
        .filter(|e| e.mean_shift_e <= err_cap && e.coverage >= cov_floor)
        .collect();

    let winner = match expected {
        Some(exp) => near_best
            .into_iter()
            .min_by_key(|e| e.moved.abs_diff(exp))?,
        None => near_best.into_iter().max_by_key(|e| e.strong_rows)?,
    };

    debug_log(&format!(
        "  shift {} px (expected {expected:?}), err {:.2}, {:.0}% coverage, pane {}..={}, {} strips",
        winner.moved,
        winner.mean_shift_e,
        winner.coverage * 100.0,
        winner.ov_top,
        winner.ov_bottom + winner.moved,
        winner.agree_strips.len(),
    ));

    Some(Shift {
        moved: winner.moved,
        top: winner.ov_top,
        strips: winner.agree_strips[0]..winner.agree_strips[winner.agree_strips.len() - 1] + 1,
        pane: winner.ov_bottom - winner.ov_top + winner.moved,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page of text lines down the left side, blank on the right, with a
    /// static sidebar strip on the far left, like a chat app.
    fn page(height: u32, offset: u32) -> RgbaImage {
        RgbaImage::from_fn(800, height, |x, y| {
            if x < 100 {
                /* Sidebar: does not scroll. */
                let v = ((y * 13 + x) % 200) as u8;
                return image::Rgba([v, 40, 90, 255]);
            }
            let line = y + offset;
            if x > 400 || line.is_multiple_of(7) {
                image::Rgba([255, 255, 255, 255])
            } else {
                let v = ((line * 31 + x * (line % 5 + 1)) % 251) as u8;
                image::Rgba([v, v.wrapping_mul(3), 255 - v, 255])
            }
        })
    }

    #[test]
    fn finds_how_far_the_content_scrolled() {
        let before = Frame::new(&page(400, 0));
        let after = Frame::new(&page(400, 120));
        match compare(&before, &after, false, None) {
            Change::Moved(shift) => {
                assert_eq!(shift.moved, 120);
                assert!(shift.pane >= 380, "{}", shift.pane);
            }
            _ => panic!("expected a move"),
        }
        /* Scrolling up: the earlier page is further down the content. */
        match compare(&after, &before, true, None) {
            Change::Moved(shift) => assert_eq!(shift.moved, 120),
            _ => panic!("expected a move up"),
        }
    }

    /// Like page(), but the right part of every line is the same text, so
    /// that strip repeats every 7 rows.
    fn repeating_page(height: u32, offset: u32) -> RgbaImage {
        let mut image = page(height, offset);
        for (x, y, p) in image.enumerate_pixels_mut() {
            let line = y + offset;
            if (200..400).contains(&x) && !line.is_multiple_of(7) {
                let v = ((line % 7) * 30 + x % 17) as u8;
                *p = image::Rgba([v, v, 255 - v, 255]);
            }
        }
        image
    }

    #[test]
    fn repeating_text_does_not_fool_it() {
        let before = Frame::new(&repeating_page(400, 0));
        let after = Frame::new(&repeating_page(400, 90));
        match compare(&before, &after, false, Some(84)) {
            Change::Moved(shift) => assert_eq!(shift.moved, 90),
            _ => panic!("expected a move"),
        }
    }

    #[test]
    fn spots_start_in_the_middle_and_stay_inside() {
        let target = Target {
            display: (100, 50),
            x: 200,
            y: 100,
            width: 400,
            height: 800,
            spot: None,
            window: None,
        };
        let spots = target.spots();
        assert_eq!(spots[0], (500, 550));
        assert_eq!(spots[1], (500, 750));
        for (x, y) in spots {
            assert!((300..700).contains(&x) && (150..950).contains(&y));
        }
    }

    #[test]
    fn a_clicked_spot_is_the_only_one() {
        let target = Target {
            display: (100, 50),
            x: 200,
            y: 100,
            width: 400,
            height: 800,
            spot: Some((520, 300)),
            window: None,
        };
        assert_eq!(target.spots(), vec![(620, 350)]);
    }

    #[test]
    fn the_pointer_rests_on_the_border_outside_the_area() {
        let mut target = Target {
            display: (100, 50),
            x: 200,
            y: 100,
            width: 400,
            height: 800,
            spot: None,
            window: None,
        };
        /* The right side's border, halfway down, on the desktop. */
        assert_eq!(target.rest_spot(1920, 1080), Some((100 + 602, 50 + 500)));
        /* Against the right edge: the left side. */
        target.x = 1520;
        assert_eq!(target.rest_spot(1920, 1080), Some((100 + 1517, 50 + 500)));
        /* The whole display: nowhere off the area. */
        let whole = Target {
            display: (0, 0),
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            spot: None,
            window: None,
        };
        assert_eq!(whole.rest_spot(1920, 1080), None);
        /* A border only a few points from the display's edge is skipped
        (hot corners, a hidden Dock or menu bar). */
        let full_width = Target {
            display: (0, 0),
            x: 0,
            y: 3,
            width: 1920,
            height: 1000,
            spot: None,
            window: None,
        };
        assert_eq!(full_width.rest_spot(1920, 1080), Some((960, 1005)));
    }

    /// The end of a list of look-alike rows (a GitHub runs page): the last
    /// scroll moved nothing, but faint noise made every row hash differ,
    /// and the rows lined up at a false offset that was stitched on again.
    #[test]
    fn faint_noise_on_a_page_that_did_not_move_is_not_a_scroll() {
        let page = repeating_page(400, 0);
        let mut noisy = page.clone();
        for (x, y, p) in noisy.enumerate_pixels_mut() {
            if (x + y) % 3 == 0 {
                p[2] ^= 1;
            }
        }
        let (a, b) = (Frame::new(&page), Frame::new(&noisy));
        assert!(matches!(compare(&a, &b, false, Some(84)), Change::Same));
        assert!(matches!(compare(&a, &b, true, Some(84)), Change::Same));
        /* The pixel check still keeps a real move on look-alike rows. */
        let moved = Frame::new(&repeating_page(400, 90));
        match compare(&a, &moved, false, Some(84)) {
            Change::Moved(shift) => assert_eq!(shift.moved, 90),
            _ => panic!("expected a move"),
        }
    }

    #[test]
    fn same_pages_are_unchanged() {
        let a = Frame::new(&page(300, 0));
        assert!(matches!(compare(&a, &a, false, None), Change::Same));
        assert!(matches!(compare(&a, &a, true, None), Change::Same));
    }

    #[test]
    fn a_jump_with_no_overlap_still_counts_as_changed() {
        let a = Frame::new(&page(300, 0));
        let b = Frame::new(&page(300, 5000));
        assert!(matches!(compare(&a, &b, false, None), Change::Changed));
    }

    #[test]
    fn step_aims_at_most_of_the_pane() {
        let mut step = Step {
            amount: 100.0,
            min: 1.0,
            max: 10_000.0,
            px_per_unit: None,
        };
        /* 100 units moved 400 px in a 1000 px pane: aim for 650 px. */
        step.adjust(400, 1000);
        assert_eq!(step.units(), 163);
        /* A far bigger jump is taken in steps of at most 2×. */
        step.adjust(10, 1000);
        assert_eq!(step.units(), 325);
        step.shrink();
        assert_eq!(step.units(), 163);
    }

    /// A realistic browser/chat window: tall fixed header (200px), static left
    /// sidebar (120px), fixed bottom composer (120px), scrolling pane (560px)
    /// with sparse lines and optional fading overlay scrollbar + subpixel noise.
    fn browser_window(offset: u32, scrollbar_y: Option<u32>, subpixel_jitter: i16) -> RgbaImage {
        const W: u32 = 960;
        const H: u32 = 1000;
        const HEADER: u32 = 200;
        const FOOTER_START: u32 = 880;
        const SIDEBAR: u32 = 120;
        RgbaImage::from_fn(W, H, |x, y| {
            /* Fixed header: tabs + address bar + sticky navbar (non-flat). */
            if y < HEADER {
                let v = ((x * 7 + y * 13) % 210 + 20) as u8;
                return image::Rgba([v, v.wrapping_add(15), 220, 255]);
            }
            /* Fixed footer: composer / status bar (non-flat). */
            if y >= FOOTER_START {
                let v = ((x * 11 + y * 5) % 190 + 30) as u8;
                return image::Rgba([200, v, v.wrapping_add(10), 255]);
            }
            /* Static left sidebar. */
            if x < SIDEBAR {
                let v = ((y * 17 + x * 3) % 180 + 30) as u8;
                return image::Rgba([45, v, 80, 255]);
            }
            /* Fading macOS overlay scrollbar along the far right edge. */
            if let Some(sb_y) = scrollbar_y {
                if (W - 14..W - 4).contains(&x) && (sb_y..sb_y + 160).contains(&y) {
                    return image::Rgba([140, 140, 145, 255]);
                }
            }
            /* Scrolling content with generous line spacing (sparse rows). */
            let doc_y = (y - HEADER) + offset;
            let block = doc_y / 28;
            let in_line = doc_y % 28;
            if in_line >= 14 || x > 760 {
                image::Rgba([255, 255, 255, 255])
            } else {
                let base = ((block * 53 + in_line * 19 + x * ((block % 7) + 1)) % 220 + 15) as i16;
                let jitter = if (x + y) % 2 == 0 {
                    subpixel_jitter
                } else {
                    -subpixel_jitter
                };
                let r = (base + jitter).clamp(0, 255) as u8;
                let g = ((base * 3 % 230) + jitter).clamp(0, 255) as u8;
                let b = (240 - base + jitter).clamp(0, 255) as u8;
                image::Rgba([r, g, b, 255])
            }
        })
    }

    #[test]
    fn finds_shift_with_tall_fixed_chrome_and_70_percent_scroll() {
        /* 560px scrolling pane scrolled by 392px (70%): only 168px overlap while
        the fixed header alone is 200px of dense non-flat pixels. */
        let a = Frame::new(&browser_window(0, None, 0));
        let b = Frame::new(&browser_window(392, None, 0));
        match compare(&a, &b, false, Some(390)) {
            Change::Moved(shift) => {
                assert_eq!(shift.moved, 392);
                assert!(
                    shift.top >= 200,
                    "bled into fixed header: top={}",
                    shift.top
                );
                let bottom = shift.top + shift.pane;
                assert!(bottom < 880, "bled into fixed footer: bottom={bottom}");
            }
            _ => panic!("expected a move with tall fixed chrome"),
        }
    }

    #[test]
    fn finds_shift_with_subpixel_noise_and_fading_scrollbar() {
        /* Every text pixel differs by +/-2 (breaking all exact row hashes) and
        an overlay scrollbar shifts along the right edge. */
        let a = Frame::new(&browser_window(0, Some(220), 0));
        let b = Frame::new(&browser_window(340, Some(480), 2));
        match compare(&a, &b, false, Some(350)) {
            Change::Moved(shift) => {
                assert_eq!(shift.moved, 340);
                assert!(shift.top >= 200, "top={}", shift.top);
                assert!(
                    shift.top + shift.pane < 880,
                    "bottom={}",
                    shift.top + shift.pane
                );
            }
            _ => panic!("expected a move despite subpixel noise and overlay scrollbar"),
        }
    }

    #[test]
    fn stitches_realistic_browser_window_end_to_end() {
        let dir =
            std::env::temp_dir().join(format!("lockshot-browser-stitch-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let offsets = [0u32, 340, 710, 1080, 1215];
        for up in [false, true] {
            let ordered: Vec<u32> = if up {
                offsets.iter().rev().copied().collect()
            } else {
                offsets.to_vec()
            };
            let pages: Vec<RgbaImage> = ordered
                .iter()
                .enumerate()
                .map(|(i, &o)| {
                    browser_window(o, Some(210 + i as u32 * 90), if i % 2 == 0 { 0 } else { 1 })
                })
                .collect();
            let sub = dir.join(if up { "up" } else { "down" });
            std::fs::create_dir_all(&sub).unwrap();
            let mut stitcher = Stitcher::new(sub, "png", 90, up, true, None);
            for pair in pages.windows(2) {
                let (last, next) = (&pair[0], &pair[1]);
                let Change::Moved(shift) = compare(&Frame::new(last), &Frame::new(next), up, None)
                else {
                    panic!("expected every scroll step to match (up={up})");
                };
                stitcher
                    .add(
                        last,
                        next,
                        Some(Pane {
                            moved: shift.moved,
                            top: shift.top,
                            bottom: shift.top + shift.pane,
                        }),
                    )
                    .unwrap();
            }
            let (files, _) = stitcher
                .finish(pages.last().unwrap(), &mut |_, _| {}, &|| false)
                .unwrap();
            let stitched = image::open(&files[0]).unwrap().to_rgba8();
            let expected_height = 1000 + *offsets.last().unwrap();
            assert_eq!(stitched.height(), expected_height, "up={up}");
            /* Verify the stitched content matches the true document within +/-1 subpixel jitter. */
            let expected_content = browser_window(0, None, 0);
            for y in 0..200 {
                assert_eq!(
                    stitched.get_pixel(300, y),
                    expected_content.get_pixel(300, y),
                    "header mismatch at y={y} (up={up})"
                );
            }
            for y in 0..120 {
                assert_eq!(
                    stitched.get_pixel(300, expected_height - 120 + y),
                    expected_content.get_pixel(300, 880 + y),
                    "footer mismatch at y={y} (up={up})"
                );
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Run with --ignored, and LOCKSHOT_PAGE_A and LOCKSHOT_PAGE_B set to two
    /// pages of a real run, to check the comparison on real pixels.
    #[test]
    #[ignore]
    fn compare_saved_captures() {
        let open = |var: &str| {
            image::open(std::env::var(var).expect(var))
                .unwrap()
                .to_rgba8()
        };
        let (a, b) = (open("LOCKSHOT_PAGE_A"), open("LOCKSHOT_PAGE_B"));
        let differing: Vec<u32> = (0..a.height())
            .filter(|&y| {
                (0..a.width()).any(|x| {
                    let (p, q) = (a.get_pixel(x, y).0, b.get_pixel(x, y).0);
                    (0..3).any(|c| p[c].abs_diff(q[c]) > 40)
                })
            })
            .collect();
        eprintln!(
            "{} rows differ clearly, first {:?}, last {:?}",
            differing.len(),
            differing.first(),
            differing.last()
        );
        let (fa, fb) = (Frame::new(&a), Frame::new(&b));
        eprintln!(
            "misfit in place {:.3}",
            misfit(&fa, &fb, 0, 0..fa.height, 0..fa.width)
        );
        let result = match compare(&fa, &fb, false, Some(600)) {
            Change::Moved(s) => format!("moved {} px, pane {} px", s.moved, s.pane),
            Change::Changed => "changed".into(),
            Change::Same => "same".into(),
        };
        eprintln!("{result}");
    }
}

/// Run with --ignored and LOCKSHOT_LONG_IMAGE set to a tall render of a
/// chat page: it is cut into overlapping window captures (a fixed header,
/// sidebar and message box around a scrolling pane) and run through the
/// same measuring, stitching and text reading as a real run.
#[cfg(test)]
mod pipeline_tests {
    use super::*;
    use image::imageops;

    const HEADER: u32 = 60;
    const PANE: u32 = 600;
    const FOOTER: u32 = 80;
    const SIDEBAR: u32 = 160;

    fn window(doc: &RgbaImage, offset: u32) -> RgbaImage {
        let width = doc.width();
        let mut out = RgbaImage::from_pixel(
            width,
            HEADER + PANE + FOOTER,
            image::Rgba([240, 240, 245, 255]),
        );
        let pane = imageops::crop_imm(doc, 0, offset, width, PANE).to_image();
        imageops::replace(&mut out, &pane, 0, HEADER as i64);
        let sidebar = imageops::crop_imm(doc, 0, 0, SIDEBAR, PANE).to_image();
        imageops::replace(&mut out, &sidebar, 0, HEADER as i64);
        for x in 300..340 {
            out.put_pixel(x, HEADER / 2, image::Rgba([0, 0, 0, 255]));
            out.put_pixel(x, HEADER + PANE + FOOTER / 2, image::Rgba([0, 0, 0, 255]));
        }
        out
    }

    fn run_pages(doc: &RgbaImage, offsets: &[u32], up: bool) -> (RgbaImage, String) {
        let dir = std::env::temp_dir().join(format!("lockshot-pipeline-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let reader = ocr::available().then(|| ocr::Reader::start(up));
        let mut stitcher = Stitcher::new(dir.clone(), "png", 90, up, true, reader);
        let pages: Vec<RgbaImage> = offsets.iter().map(|&o| window(doc, o)).collect();
        for pair in pages.windows(2) {
            let (last, next) = (&pair[0], &pair[1]);
            let Change::Moved(shift) = compare(&Frame::new(last), &Frame::new(next), up, None)
            else {
                panic!("expected a move");
            };
            let width = next.width();
            stitcher.set_columns(
                (width * shift.strips.start as u32 / STRIPS)
                    ..(width * shift.strips.end as u32 / STRIPS),
            );
            let pane = Pane {
                moved: shift.moved,
                top: shift.top,
                bottom: shift.top + shift.pane,
            };
            stitcher.add(last, next, Some(pane)).unwrap();
        }
        let (files, text) = stitcher
            .finish(pages.last().unwrap(), &mut |_, _| {}, &|| false)
            .unwrap();
        let image = image::open(&files[0]).unwrap().to_rgba8();
        std::fs::remove_dir_all(dir).unwrap();
        (image, text.map(|t| t.text).unwrap_or_default())
    }

    #[test]
    #[ignore]
    fn stitches_and_reads_a_long_page() {
        let path = std::env::var("LOCKSHOT_LONG_IMAGE").expect("LOCKSHOT_LONG_IMAGE");
        let doc = image::open(path).unwrap().to_rgba8();
        let offsets = [0, 420, 853, 1254, 1690, 2111, 2530, 2948, 3380];
        let last = *offsets.last().unwrap();
        let expected_height = HEADER + last + PANE + FOOTER;
        let check = |image: &RgbaImage| {
            assert_eq!(image.height(), expected_height);
            /* The message column matches the page row for row. */
            let content =
                imageops::crop_imm(image, SIDEBAR, HEADER, doc.width() - SIDEBAR, last + PANE)
                    .to_image();
            let original =
                imageops::crop_imm(&doc, SIDEBAR, 0, doc.width() - SIDEBAR, last + PANE).to_image();
            assert!(
                content == original,
                "stitched content differs from the page"
            );
        };
        let (down, text) = run_pages(&doc, &offsets, false);
        check(&down);
        eprintln!("--- down ---\n{text}");
        let reversed: Vec<u32> = offsets.iter().rev().copied().collect();
        let (up, text_up) = run_pages(&doc, &reversed, true);
        check(&up);
        for (name, text) in [("down", &text), ("up", &text_up)] {
            let missing: Vec<u32> = (1..=60)
                .filter(|n| !text.contains(&format!("Message {n}:")))
                .collect();
            eprintln!(
                "{name}: {} lines, misread {missing:?}",
                text.lines().count()
            );
            assert!(missing.len() <= 2, "{name} misread {missing:?}");
        }
    }
}

#[cfg(test)]
mod source_check {
    use super::*;

    /// Run with --ignored: the frontmost window's own image, cut to a part
    /// of it, must line up with the screen there.
    #[test]
    #[ignore]
    fn the_front_window_lines_up_with_the_screen() {
        let w = &window_list::all()[0];
        let monitor = xcap::Monitor::all()
            .unwrap()
            .into_iter()
            .find(|m| {
                let (x, y) = (m.x().unwrap() as f64, m.y().unwrap() as f64);
                let (mw, mh) = (m.width().unwrap() as f64, m.height().unwrap() as f64);
                w.x >= x && w.y >= y && w.x < x + mw && w.y < y + mh
            })
            .unwrap();
        let (mx, my) = (monitor.x().unwrap(), monitor.y().unwrap());
        let window = Window {
            id: w.id,
            x: w.x - mx as f64,
            y: w.y - my as f64,
            width: w.width,
            height: w.height,
        };
        let target = Target {
            display: (mx, my),
            x: (window.x + 40.0) as u32,
            y: (window.y + 60.0) as u32,
            width: (w.width - 80.0).min(600.0) as u32,
            height: (w.height - 120.0).min(500.0) as u32,
            spot: None,
            window: Some(window),
        };
        let screen = monitor
            .capture_region(target.x, target.y, target.width, target.height)
            .unwrap();
        eprintln!("window {}", w.label);
        assert!(matches!(
            Source::pick(&target, &screen),
            Source::Window { .. }
        ));
    }
}

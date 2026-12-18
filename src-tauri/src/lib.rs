mod autostart;
mod blur;
mod capture;
mod commands;
mod corners;
mod drag_out;
mod export;
mod frame;
mod hotkeys;
#[cfg(target_os = "macos")]
mod mac_capture;
#[cfg(target_os = "macos")]
mod menu;
mod ocr;
mod placement;
mod platform;
mod quick_save;
mod scrolling;
mod settings;
mod stitch;
mod system_shortcuts;
mod toolbar;
mod tray;
mod window_list;

use std::sync::Mutex;

static PENDING_ROUTE: Mutex<Option<String>> = Mutex::new(None);

/// State of a deferred main-window reveal while a new capture loads, sizes,
/// and paints in the editor, so the window never flashes an empty background
/// before the screenshot appears (issue #69).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CaptureReveal {
    Idle,
    Preparing,
    WaitingForPaint,
    PaintReady,
}

static CAPTURE_REVEAL: Mutex<(CaptureReveal, u64)> = Mutex::new((CaptureReveal::Idle, 0));

/// True while the main window is waiting for a new capture to finish painting
/// before becoming visible (keeps floating panels hidden until reveal).
pub fn is_capture_reveal_pending() -> bool {
    CAPTURE_REVEAL.lock().unwrap().0 != CaptureReveal::Idle
}

fn cancel_capture_reveal() {
    let mut state = CAPTURE_REVEAL.lock().unwrap();
    state.0 = CaptureReveal::Idle;
    state.1 = state.1.wrapping_add(1);
}

/// The route the window was last asked to show, cleared once read.
#[tauri::command]
fn take_pending_route() -> Option<String> {
    PENDING_ROUTE.lock().unwrap().take()
}

use commands::AppState;
use tauri::{AppHandle, Emitter, Manager, WindowEvent};

/// Bring the main window forward, optionally on a route like
/// "/settings/hotkeys" or "/editor/<id>".
pub fn show_main(app: &AppHandle, route: Option<&str>) {
    show_main_then(app, route, || {});
}

/// Bring the main window forward and run `after_show` once it is shown and
/// focused on the main thread.
pub fn show_main_then(
    app: &AppHandle,
    route: Option<&str>,
    after_show: impl FnOnce() + Send + 'static,
) {
    cancel_capture_reveal();
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    /* The page may still be loading and miss the event; it asks on mount. */
    *PENDING_ROUTE.lock().unwrap() = route.map(str::to_string);
    let route = route.map(str::to_string);
    let handle = app.clone();
    platform::promote_to_regular_then(app, move || {
        if let Some(route) = route {
            let _ = window.emit("navigate", route);
        }
        let _ = window.unminimize();
        /*
         * Open where the user is: on their virtual desktop, and on the screen
         * they captured on or picked in Settings.
         */
        platform::move_to_current_desktop(&window);
        placement::place_main(&handle, &window);
        platform::ensure_main_opaque(&window);
        let _ = window.show();
        let _ = window.set_focus();
        toolbar::update(&handle);
        after_show();
    });
}

/// Bring the main window forward for a newly delivered capture without
/// flashing its empty background before the screenshot has painted (issue #69).
/// When the window is already visible, focuses it immediately; when hidden or
/// minimized, keeps it invisible (alpha 0 on macOS so WebKit still renders and
/// resizes it) until the editor calls `reveal_main` (with a safety timeout).
pub fn show_main_for_capture(app: &AppHandle, origin: placement::CaptureOrigin) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let already_visible =
        window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(false);
    if already_visible {
        if !is_capture_reveal_pending() {
            show_main(app, None);
        }
        return;
    }

    let gen = {
        let mut state = CAPTURE_REVEAL.lock().unwrap();
        state.1 = state.1.wrapping_add(1);
        state.0 = CaptureReveal::Preparing;
        state.1
    };

    /* Never leave the window stuck invisible if the frontend fails to signal. */
    let fallback_app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(1500));
        reveal_main_gen(&fallback_app, Some(gen));
    });

    let handle = app.clone();
    platform::promote_to_regular_then(app, move || {
        let _ = window.unminimize();
        platform::move_to_current_desktop(&window);
        placement::place_main_for_capture(&handle, &window, origin);

        let action = {
            let mut state = CAPTURE_REVEAL.lock().unwrap();
            if state.1 != gen {
                return;
            }
            match state.0 {
                CaptureReveal::Preparing => {
                    state.0 = CaptureReveal::WaitingForPaint;
                    CaptureReveal::WaitingForPaint
                }
                CaptureReveal::PaintReady => {
                    if cfg!(target_os = "macos") {
                        state.0 = CaptureReveal::WaitingForPaint;
                        CaptureReveal::PaintReady
                    } else {
                        state.0 = CaptureReveal::Idle;
                        CaptureReveal::Idle
                    }
                }
                _ => return,
            }
        };

        match action {
            CaptureReveal::WaitingForPaint => {
                platform::show_main_hidden(&window);
            }
            CaptureReveal::PaintReady => {
                /* On macOS, order on screen at alpha 0 briefly so WebKit
                commits the already-painted canvas before alpha becomes 1. */
                platform::show_main_hidden(&window);
                let reveal_app = handle.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    reveal_main_gen(&reveal_app, Some(gen));
                });
            }
            CaptureReveal::Idle => {
                platform::reveal_main_window(&window);
                toolbar::update(&handle);
            }
            CaptureReveal::Preparing => {}
        }
    });
}

/// Called by the editor once a newly opened capture has been sized and painted
/// into its canvas, making a deferred main window visible.
pub fn reveal_main(app: &AppHandle) {
    reveal_main_gen(app, None);
}

fn reveal_main_gen(app: &AppHandle, expected_gen: Option<u64>) {
    let should_reveal = {
        let mut state = CAPTURE_REVEAL.lock().unwrap();
        if let Some(g) = expected_gen {
            if state.1 != g {
                return;
            }
        }
        match state.0 {
            CaptureReveal::Idle => false,
            CaptureReveal::Preparing => {
                if expected_gen.is_some() {
                    state.0 = CaptureReveal::Idle;
                    true
                } else {
                    state.0 = CaptureReveal::PaintReady;
                    false
                }
            }
            CaptureReveal::PaintReady => {
                if expected_gen.is_some() {
                    state.0 = CaptureReveal::Idle;
                    true
                } else {
                    false
                }
            }
            CaptureReveal::WaitingForPaint => {
                state.0 = CaptureReveal::Idle;
                true
            }
        }
    };
    if !should_reveal {
        return;
    }
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        platform::reveal_main_window(&window);
        toolbar::update(&handle);
    });
}

/// Back to living in the tray. On macOS that also drops the Dock icon.
pub fn hide_main(app: &AppHandle) {
    cancel_capture_reveal();
    platform::cancel_show_main();
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
        let target = window.clone();
        let _ = window.run_on_main_thread(move || {
            platform::ensure_main_opaque(&target);
        });
    }
    toolbar::update(app);
    #[cfg(target_os = "macos")]
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);
}

/// `lockshot --area` / `--window` / `--scroll` / `--screen`, for desktops (Wayland) where
/// hotkeys have to be bound in the system settings instead.
fn cli_action(args: &[String]) -> Option<&'static str> {
    args.iter().skip(1).find_map(|arg| match arg.as_str() {
        "--area" => Some("area"),
        "--window" => Some("window"),
        "--scroll" => Some("scroll"),
        "--screen" => Some("screen"),
        "--open" => Some("editor"),
        _ => None,
    })
}

/// Image file paths passed on the command line (e.g. from OS file associations
/// on Windows/Linux or `lockshot photo.png`). Ignores flags unless after `--`,
/// accepts `file://` URLs, and resolves relative paths against `cwd`.
fn cli_files(args: &[String], cwd: Option<&std::path::Path>) -> Vec<std::path::PathBuf> {
    let mut after_double_dash = false;
    let mut files = Vec::new();
    for arg in args.iter().skip(1) {
        if arg.is_empty() {
            continue;
        }
        if !after_double_dash {
            if arg == "--" {
                after_double_dash = true;
                continue;
            }
            if arg.starts_with('-') {
                continue;
            }
        }
        let path = if arg.starts_with("file://") {
            match tauri::Url::parse(arg)
                .ok()
                .and_then(|u| u.to_file_path().ok())
            {
                Some(path) => path,
                None => continue,
            }
        } else {
            let p = std::path::PathBuf::from(arg);
            if p.is_relative() {
                match cwd.filter(|dir| !dir.as_os_str().is_empty()) {
                    Some(dir) => dir.join(p),
                    None => p,
                }
            } else {
                p
            }
        };
        files.push(path);
    }
    files
}

/// Run a hotkey or tray action. Captures run off the event loop so a slow
/// grab of several monitors never stalls the UI.
pub fn run_action(app: &AppHandle, action: &str) {
    let app = app.clone();
    match action {
        "area" | "window" | "scroll" | "screen" => {
            let action = action.to_string();
            tauri::async_runtime::spawn_blocking(move || {
                let result = match action.as_str() {
                    "area" => capture::start_area(&app),
                    "window" => capture::start_window(&app),
                    "scroll" => capture::start_scroll(&app),
                    _ => capture::capture_screen(&app),
                };
                if let Err(err) = result {
                    let _ = app.emit_to("main", "capture-error", err);
                }
            });
        }
        "editor" => {
            let handle = app.clone();
            show_main_then(&app, None, move || {
                let _ = handle.emit_to("main", "open-home-if-idle", ());
            });
        }
        scrolling::STOP_ACTION => scrolling::stop(),
        _ => {}
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    /*
     * macOS only: replace Tauri's default menu, whose ⌘W closes the window
     * outright, with one where ⌘W closes the active tab first.
     */
    #[cfg(target_os = "macos")]
    let builder = builder
        .menu(menu::build)
        .on_menu_event(|app, event| menu::handle_event(app, event.id().as_ref()));
    builder
        .plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            /* A second launch hands its arguments to the running copy. */
            if let Some(action) = cli_action(&args) {
                run_action(app, action);
            } else {
                let files = cli_files(&args, Some(std::path::Path::new(&cwd)));
                if !files.is_empty() {
                    capture::open_files(app, files);
                } else {
                    let handle = app.clone();
                    show_main_then(app, None, move || {
                        let _ = handle.emit_to("main", "open-home-if-idle", ());
                    });
                }
            }
        }))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(autostart::plugin())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(hotkeys::handle)
                .build(),
        )
        .register_uri_scheme_protocol("capture", capture::protocol)
        .setup(|app| {
            let handle = app.handle().clone();
            /* Spaces: the window opens on the one the user is on (macOS). */
            if let Some(main) = app.get_webview_window("main") {
                platform::follow_active_space(&main);
                platform::install_window_drag(&main);
                /* The window is see-through behind the image (Window opacity in Settings). */
                corners::round(&main);
                toolbar::set_traffic_lights_hidden(&main, true);
            }
            /*
             * A bundled build starts menu-bar-only straight away; its .app
             * supplies the name and icon. An unbundled dev binary has to
             * finish launching as a regular app first, or macOS never picks
             * up its name and icon and Cmd+Tab shows a generic "exec" entry.
             * It goes menu-bar-only on Ready (below) if no window is open.
             */
            #[cfg(all(target_os = "macos", not(debug_assertions)))]
            handle.set_activation_policy(tauri::ActivationPolicy::Accessory)?;

            let settings = settings::load(&handle);
            if let Err(err) = autostart::apply(&handle, settings.launch_at_login) {
                eprintln!("{err}");
            }
            app.manage(capture::CaptureState::default());
            app.manage(hotkeys::HotkeyState::default());
            app.manage(quick_save::ToastState::default());
            app.manage(toolbar::ToolbarState::default());
            let errors = hotkeys::register_all(&handle, &settings.hotkeys);
            tray::build(&handle, &settings)?;
            /* Build the capture overlays ahead of time so area capture opens instantly. */
            let warm = handle.clone();
            let warm_text = settings.scroll_text;
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(800));
                capture::prewarm(&warm);
                quick_save::prewarm(&warm);
                /* Slow only the first time a new build reads text. */
                if warm_text {
                    ocr::warm_up();
                }
            });

            let first_run = !settings.onboarded;
            app.manage(AppState {
                settings: Mutex::new(settings),
                hotkey_errors: Mutex::new(errors.clone()),
            });
            /* First launch, or a hotkey that could not be claimed, needs the window. */
            let args: Vec<String> = std::env::args().collect();
            let files = cli_files(&args, None);
            if let Some(action) = cli_action(&args) {
                run_action(&handle, action);
            } else if !files.is_empty() {
                capture::open_files(&handle, files);
            } else if first_run {
                show_main(&handle, Some("/"));
            } else if !errors.is_empty() {
                show_main(&handle, Some("/settings/hotkeys"));
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main" {
                match event {
                    WindowEvent::CloseRequested { api, .. } => {
                        api.prevent_close();
                        hide_main(window.app_handle());
                    }
                    /* The floating tools follow the editor, or come inside when there's no room. */
                    WindowEvent::Moved(_)
                    | WindowEvent::Resized(_)
                    | WindowEvent::ScaleFactorChanged { .. } => {
                        toolbar::update(window.app_handle());
                    }
                    _ => {}
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::bootstrap,
            commands::update_settings,
            blur::set_window_blur,
            commands::set_hotkey,
            commands::reset_hotkeys,
            commands::pause_hotkeys,
            commands::validate_hotkey,
            commands::capture,
            commands::open_image,
            commands::finish_area,
            commands::finish_window,
            commands::finish_scroll,
            commands::scroll_stop,
            commands::scroll_skip_text,
            commands::overlay_pending,
            commands::overlay_refit,
            commands::overlay_show,
            commands::overlay_reveal,
            commands::cancel_area,
            commands::pending_captures,
            commands::release_capture,
            commands::save_image,
            commands::arm_drag,
            commands::drag_file,
            commands::start_drag,
            commands::set_drag_handle,
            commands::reveal_path,
            commands::reveal_settings_file,
            commands::open_folder,
            commands::settings_json,
            commands::apply_settings_json,
            commands::import_settings_json,
            commands::export_settings_json,
            commands::screens,
            commands::size_main_window,
            commands::place_main_window,
            commands::start_window_drag,
            commands::permission_status,
            commands::request_screen_permission,
            commands::request_input_permission,
            commands::open_system_settings,
            commands::system_screenshot_shortcuts,
            commands::reregister_hotkeys,
            commands::set_system_screenshot_shortcuts,
            commands::hide_main,
            commands::reveal_main,
            toolbar::toolbar_want,
            toolbar::toolbar_layout,
            toolbar::file_menu_layout,
            toolbar::topbar_editing,
            commands::toast_pending,
            commands::toast_dismiss,
            commands::toast_edit,
            take_pending_route,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Lockshot")
        .run(|_app, event| match event {
            /* Closing the last window must not quit a tray app. */
            tauri::RunEvent::ExitRequested { api, code, .. } if code.is_none() => {
                api.prevent_exit();
            }
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Opened { urls } => {
                let files: Vec<std::path::PathBuf> = urls
                    .into_iter()
                    .filter_map(|url| url.to_file_path().ok())
                    .collect();
                if !files.is_empty() {
                    capture::open_files(_app, files);
                }
            }
            #[cfg(all(target_os = "macos", debug_assertions))]
            tauri::RunEvent::Ready => {
                platform::set_dev_display_name(&_app.package_info().name);
                let visible = _app
                    .get_webview_window("main")
                    .and_then(|w| w.is_visible().ok())
                    .unwrap_or(false);
                if !visible {
                    let _ = _app.set_activation_policy(tauri::ActivationPolicy::Accessory);
                }
            }
            _ => {}
        });
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{cli_action, cli_files};

    #[test]
    fn parses_cli_files_and_ignores_flags() {
        let args: Vec<String> = [
            "lockshot",
            "-psn_0_12345",
            "--unknown",
            "photo.png",
            "--",
            "-dashed.jpg",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let cwd = Path::new("/tmp/shots");
        assert_eq!(
            cli_files(&args, Some(cwd)),
            vec![
                PathBuf::from("/tmp/shots/photo.png"),
                PathBuf::from("/tmp/shots/-dashed.jpg"),
            ]
        );
        assert_eq!(cli_action(&args), None);
    }

    #[test]
    fn parses_file_urls_in_cli_args() {
        let expected = std::env::temp_dir().join("my screenshot.png");
        let url = tauri::Url::from_file_path(&expected).unwrap().to_string();
        assert!(url.contains("my%20screenshot.png"));
        let args = vec!["lockshot".into(), url, "".into()];
        let files = cli_files(&args, None);
        assert_eq!(files, vec![expected]);
    }
}

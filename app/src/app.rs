//! The tray icon, the window and the commands it can call.

use crate::engine::{self, Engine, Status};
use crate::win;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, WebviewWindowBuilder};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_notification::NotificationExt;
use watchdog_core::advice::{verdict, Verdict};
use watchdog_core::changes::with_names;
use watchdog_core::compare::{batches, best};
use watchdog_core::store::Store;
use watchdog_core::watch::Flight;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetPriorityClass, BELOW_NORMAL_PRIORITY_CLASS};

/// One line in the list of flights.
#[derive(Serialize)]
struct Row {
    id: i64,
    aircraft: String,
    minutes: f32,
    stutters: usize,
    rate: f32,
    headline: String,
}

#[derive(Serialize)]
struct Overview {
    /// How many settings are being ignored.
    ignored: usize,
    status: Status,
    allowed: bool,
    autostart: bool,
    version: String,
    flights: Vec<Row>,
    batches: serde_json::Value,
    best: serde_json::Value,
}

#[derive(Serialize)]
struct Detail {
    flight: Flight,
    verdict: Verdict,
    rate: f32,
}

type Shared = Arc<Engine>;

/// Whether the permission was given but Windows hasn't been signed out of yet.
struct Granted(AtomicBool);

#[tauri::command(async)]
fn overview(app: AppHandle, engine: State<'_, Shared>) -> Overview {
    let flights = engine.flights.lock().unwrap();
    let (entries, ignored) = {
        let store = engine.store.lock().unwrap();
        (store.entries(), store.ignored().len())
    };
    let batches = with_names(batches(&flights, &entries));
    let best = with_names(best(&flights, &entries));
    Overview {
        ignored,
        status: engine.status.lock().unwrap().clone(),
        allowed: win::can_time_frames(),
        autostart: app.autolaunch().is_enabled().unwrap_or(false),
        version: app.package_info().version.to_string(),
        flights: flights.iter().rev().map(|f| Row { id: f.id, aircraft: f.aircraft.clone(), minutes: f.minutes, stutters: f.counted().count(), rate: f.rate(), headline: verdict(f).headline }).collect(),
        batches,
        best,
    }
}

#[tauri::command(async)]
fn status(engine: State<'_, Shared>) -> Status {
    engine.status.lock().unwrap().clone()
}

#[tauri::command(async)]
fn flight(engine: State<'_, Shared>, id: i64) -> Option<Detail> {
    let flights = engine.flights.lock().unwrap();
    let f = flights.iter().find(|f| f.id == id)?.clone();
    Some(Detail { verdict: verdict(&f), rate: f.rate(), flight: f })
}

#[tauri::command(async)]
fn note(app: AppHandle, engine: State<'_, Shared>, text: String) -> Result<(), String> {
    let text: String = text.trim().chars().take(300).collect();
    if text.is_empty() {
        return Ok(());
    }
    engine.store.lock().unwrap().note(win::unix_ms(), &text).map_err(|e| format!("Couldn't save the note: {e}"))?;
    let _ = app.emit("changed", ());
    Ok(())
}

#[tauri::command(async)]
fn delete_note(app: AppHandle, engine: State<'_, Shared>, at: i64) {
    let _ = engine.store.lock().unwrap().delete_note(at);
    let _ = app.emit("changed", ());
}

#[tauri::command(async)]
fn ignore(app: AppHandle, engine: State<'_, Shared>, group: String, key: String) {
    let _ = engine.store.lock().unwrap().ignore(&group, &key);
    let _ = app.emit("changed", ());
}

#[tauri::command(async)]
fn ignore_nothing(app: AppHandle, engine: State<'_, Shared>) {
    let _ = engine.store.lock().unwrap().ignore_nothing();
    let _ = app.emit("changed", ());
}

#[tauri::command(async)]
fn allow(granted: State<'_, Granted>) -> Result<(), String> {
    win::allow_timing()?;
    granted.0.store(true, Ordering::Relaxed);
    Ok(())
}

#[tauri::command(async)]
fn granted(granted: State<'_, Granted>) -> bool {
    granted.0.load(Ordering::Relaxed)
}

#[tauri::command(async)]
fn autostart(app: AppHandle, on: bool) -> Result<(), String> {
    let auto = app.autolaunch();
    if on { auto.enable() } else { auto.disable() }.map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn open_folder(engine: State<'_, Shared>) {
    let dir = engine.store.lock().unwrap().dir().to_path_buf();
    let _ = std::process::Command::new("explorer.exe").arg(dir).spawn();
}

fn show(app: &AppHandle) {
    if let Some(engine) = app.try_state::<Shared>() {
        engine.look.store(true, Ordering::Relaxed);
    }
    let app = app.clone();
    // Windows can lock up if a window is made from inside one of its own events.
    std::thread::spawn(move || {
        let window = app.get_webview_window("main").or_else(|| WebviewWindowBuilder::from_config(&app, &app.config().app.windows[0]).ok()?.build().ok());
        if let Some(w) = window {
            let _ = w.show();
            let _ = w.unminimize();
            let _ = w.set_focus();
        }
    });
}

/// `--check report.json [pid]` tries everything once, writes what it found, and leaves.
fn check(args: &[String]) -> bool {
    let Some(i) = args.iter().position(|a| a == "--check") else { return false };
    let folder = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.to_path_buf())).unwrap_or_default();
    let report = engine::check(&engine::tools(&folder), args.get(i + 2).and_then(|p| p.parse().ok()));
    let path = args.get(i + 1).map_or("check.json", String::as_str);
    std::fs::write(path, serde_json::to_vec_pretty(&report).unwrap()).expect("write the report");
    true
}

pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    if check(&args) {
        return;
    }
    let quiet = args.iter().any(|a| a == "--minimized");
    // Flying comes first.
    unsafe { SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS) };

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show(app)))
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec!["--minimized"])))
        .plugin(tauri_plugin_notification::init())
        .invoke_handler(tauri::generate_handler![overview, status, flight, note, delete_note, ignore, ignore_nothing, allow, granted, autostart, open_folder])
        .setup(move |app| {
            let handle = app.handle().clone();
            let folder = app.path().app_local_data_dir()?.join("history");
            let first_run = !folder.exists();
            let engine = Engine::new(Store::open(folder)?);
            app.manage(engine.clone());
            app.manage(Granted(AtomicBool::new(false)));
            if first_run {
                // It only helps if it's running. The switch is on the Settings page.
                let _ = app.autolaunch().enable();
            }

            let menu = Menu::with_items(
                app,
                &[
                    &MenuItem::with_id(app, "open", "Open Stutter Watchdog", true, None::<&str>)?,
                    &PredefinedMenuItem::separator(app)?,
                    &MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?,
                ],
            )?;
            TrayIconBuilder::with_id("main")
                .icon(Image::from_bytes(include_bytes!("../icons/32x32.png"))?)
                .tooltip("Stutter Watchdog")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, e| match e.id().as_ref() {
                    "open" => show(app),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, e| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                        show(tray.app_handle());
                    }
                })
                .build(app)?;

            let tools = engine::tools(&app.path().resource_dir()?);
            std::thread::spawn(move || {
                let news = handle.clone();
                engine.run(
                    &tools,
                    |f| {
                        let v = verdict(f);
                        let _ = handle.notification().builder().title(&v.headline).body(&v.detail).show();
                        if let Some(tray) = handle.tray_by_id("main") {
                            let _ = tray.set_tooltip(Some(format!("Last flight: {}", v.headline)));
                        }
                    },
                    || {
                        let _ = news.emit("changed", ());
                    },
                );
                FINISHED.store(true, Ordering::Release);
            });
            if !quiet {
                show(app.handle());
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("start Stutter Watchdog");

    app.run(|app, event| match event {
        // Closing the window leaves the watchdog in the tray. Quit gives an exit code.
        RunEvent::ExitRequested { api, code: None, .. } => api.prevent_exit(),
        RunEvent::Exit => {
            // Let it save the flight and stop Windows recording.
            app.state::<Shared>().quit.store(true, Ordering::Relaxed);
            for _ in 0..50 {
                if FINISHED.load(Ordering::Acquire) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
        _ => {}
    });
}

static FINISHED: AtomicBool = AtomicBool::new(false);

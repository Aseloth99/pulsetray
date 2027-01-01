mod adl;
mod admin;
mod apps;
mod appdetail;
mod alerts;
mod autostart;
mod battery;
mod batteryreport;
mod cli;
#[cfg(test)]
mod cli_exe_tests;
mod connections;
mod control;
mod cpulimit;
mod csvlog;
mod datausage;
mod diagnose;
mod diskhealth;
mod dnsnames;
mod extsensors;
mod fileusers;
mod fps;
mod fpsaccess;
mod fullscreen;
mod gpusensors;
mod hardware;
mod history;
mod hud;
mod lhm;
mod levelzero;
mod lhmsetup;
mod longhist;
mod metrics;
mod opening;
mod pdh;
mod quick;
mod ping;
mod pingstate;
#[cfg(test)]
mod kit_tests;
mod procs;
mod sensortask;
mod settle;
mod shell;
mod smu;
mod smuhelper;
mod toast;
mod trayicon;
mod usage;
mod wifi;
mod wifiaccess;

// What it shares with the other apps is in crates/app-kit, and what needs Tauri in crates/app-shell.
use app_kit::{remote_notice, tektik, updatestate, updater};
use app_shell::taskbar::{self, Mouse, Place};
use app_shell::{start, update};
use hardware::Hardware;
use history::{History, HistoryDto, TopAppsDto};
use metrics::{Features, Metrics, Sampler};
use pingstate::{PingSnapshot, PingState, PingStatus};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, PhysicalSize, State, WebviewWindow,
    WindowEvent,
};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

const MARGIN: f64 = 8.0;
/// After placing the popup: when to look whether it is there (`look_again`). Longer than the few placements of one step.
const LOOK_AGAIN: [Duration; 2] = [Duration::from_millis(180), Duration::from_millis(600)];
const DEFAULT_W: u32 = 564;
/// Popup height before the UI has measured its content (logical pixels).
const DEFAULT_H: u32 = 744;
/// Ignore a tray click that arrives right after a blur-hide, otherwise
/// clicking the tray icon while the popup is open would hide and instantly re-show it.
const REOPEN_GUARD_MS: u64 = 250;
/// A popup that can be seen for less than this does not close because the focus went elsewhere: the taskbar the icon was
/// clicked on (Windows' own or another program's) or whatever stood in front may take it back once more. That was over
/// before the popup was revealed, so it looked as if it had never opened (see `opening`).
const OPENING_MS: u64 = 250;
/// A freshly shown popup stays invisible (cloaked) while its page re-measures the tiles, so it never visibly changes
/// size right after it appears. If the page doesn't report back in this time it is revealed anyway.
const SETTLE_MAX: Duration = Duration::from_millis(250);
/// Showing the desktop gauge can move the keyboard focus for a moment; a blur of the popup this soon after it is not
/// "the user clicked elsewhere".
const HUD_FOCUS_GUARD_MS: u64 = 700;
/// Hidden this long, the web view is asked to give its memory back (reopening it right away stays instant).
const TRIM_AFTER: Duration = Duration::from_secs(60);
/// The pointer on the tray icon keeps the web views awake this long (see `warm_up`).
const WARM_FOR_MS: u64 = 20_000;
const IDENTIFIER: &str = "com.pulsetray.app";

app_kit::app! {
    name: "PulseTray",
    version: env!("CARGO_PKG_VERSION"),
    identifier: IDENTIFIER,
    folder: IDENTIFIER,
    // (the id its notifications carry)
    shortcut_id: IDENTIFIER,
    env: "PULSETRAY",
    events: "pt",
    // (the language setting lives in the page's own storage: the install's boxes follow Windows)
    language: || "auto".into(),
    removal_note: shell::removal_note,
}

/// The right-click menu is a small window of its own (the native Windows menu can't follow the app's look).
const MENU_LABEL: &str = "traymenu";
/// Menu window size before the UI has measured its content (logical pixels).
const MENU_DEFAULT_W: u32 = 196;
const MENU_DEFAULT_H: u32 = 236;
/// Transparent frame around the menu card (room for its shadow), logical pixels. Must match `.shell` in menu/+page.svelte.
const MENU_PAD: f64 = 12.0;

struct AppState {
    latest: Mutex<Metrics>,
    hardware: Mutex<Option<Hardware>>,
    last_blur_hide: AtomicU64,
    /// When the popup was opened last (ms since epoch); 0 = not yet.
    opened_at: AtomicU64,
    /// Since when it can be seen (it is shown cloaked first, see `revealing`).
    seen_at: AtomicU64,
    /// A mouse button was still down then (the click that opened it).
    opened_pressed: AtomicBool,
    /// The opening under way, step by step (see `opening.rs`); taken when the popup can be seen.
    opening: Mutex<Option<opening::Opening>>,
    /// The popup was shown cloaked while its page re-measures the layout: this show's token (ms) until `popup_settled`
    /// (or `SETTLE_MAX`) reveals it; 0 = nothing pending.
    revealing: AtomicU64,
    /// A popup blur before this time (ms since epoch) is ignored: the desktop gauge was just shown (see `apply_hud`).
    blur_guard_until: AtomicU64,
    /// Requested popup width in logical pixels (the UI asks for more room in advanced mode).
    popup_width: AtomicU32,
    /// Height that fits the tiles on screen (the UI measures its content and reports it).
    popup_height: AtomicU32,
    /// "Install updates automatically" setting, pushed from the UI (default on): download in the background and
    /// install at a quiet moment. Off = an update is only offered (pill, tray menu, update screen).
    auto_update: AtomicBool,
    /// "Check for Updates Automatically" setting, pushed from the UI (default on): off = no periodic background check, and
    /// the automatic install (above) waits for the check too. The manual "Check" always works.
    auto_check: AtomicBool,
    /// UI language ("tr" / "en"), pushed from the UI; picks the announcement text.
    lang: Mutex<String>,
    /// Latest announcement from the server (the UI asks for it when it loads and also gets an event).
    notice: Mutex<Option<remote_notice::Notice>>,
    /// The update on offer and what is happening to it (app-shell's update): one download at a time, shared by the
    /// periodic check, the automatic mode, the update screen and the tray menu.
    update: update::Updates,
    /// The "PulseTray was updated" notification has been asked for.
    update_announced: AtomicBool,
    /// What the page has heard about the update (shell.rs).
    said: shell::LastSaid,
    /// `%APPDATA%\<identifier>`
    dir: PathBuf,
    app: OnceLock<AppHandle>,
    /// Pinned popup: stays open when it loses focus and can be dragged.
    pinned: AtomicBool,
    /// The user dragged the popup to a size of their own (remembered); it then stops auto-fitting the content.
    custom_size: AtomicBool,
    /// The next `set_popup_height` must resize the window even if the number is unchanged (the window was dragged
    /// to another size in between, so the remembered number no longer describes it).
    refit_height: AtomicBool,
    /// The size of the user's own (pinned or dragged; logical) while the update screen hugs its content instead
    /// (`fit_update_view`). It comes back when that screen is left or the popup is shown again.
    update_view_saved: Mutex<Option<LogicalSize<f64>>>,
    /// When the user pressed an edge grip (ms since epoch; 0 = not resizing). Dragging an edge takes focus away
    /// from the popup for a moment, which must not count as "clicked elsewhere".
    resizing_since: AtomicU64,
    /// Where the user left a pinned popup, so hiding and showing it again doesn't move it.
    pinned_pos: Mutex<Option<PhysicalPosition<i32>>>,
    /// Where `place_popup` last put the popup: a window still there has not been moved by the user, so a size change
    /// places it by the same rule again (next to the tray icon) instead of keeping a corner.
    auto_pos: Mutex<Option<PhysicalPosition<i32>>>,
    /// Tray icon centre (physical px) the popup was last anchored to, so a resize can re-place it.
    anchor: Mutex<Option<(f64, f64)>>,
    /// The work area of the screen `anchor` was on then: on a screen that looks different now the spot says nothing.
    anchor_area: Mutex<Option<Rect4>>,
    /// The last click was not where Windows says its icon is: another program draws the taskbar.
    foreign_bar: AtomicBool,
    /// The WebView2 runtime has been told to give memory back (popup hidden for a while).
    trimmed: AtomicBool,
    /// Until when (ms, `now_ms`) the web views stay awake because the pointer was on the tray icon (`warm_up`).
    warm_until: AtomicU64,
    /// The readings for the tray icon's text, and whether the pointer is on the icon (`hover_tray`).
    tray_tip: Mutex<String>,
    /// Counts the popup's placements: only the last one is looked at again.
    place_turn: AtomicU64,
    tray_hover: AtomicBool,
    /// Which tiles are on screen right now (pushed from the UI); only those are measured.
    features: Mutex<Features>,
    /// Latency targets, "gateway" or hosts / IPv4 addresses (pushed from the UI).
    ping_targets: Mutex<Vec<String>>,
    /// Latency test: running / last run / graphs.
    ping: Mutex<PingState>,
    /// The popup's UI has loaded and told us its width (the first automatic show waits for this, otherwise the
    /// popup opens at the default width and, in Advanced mode, in a single column).
    ui_ready: AtomicBool,
    /// Right-click menu window size in logical pixels (the menu page measures itself and reports it).
    menu_width: AtomicU32,
    menu_height: AtomicU32,
    /// Where the menu was opened (the pointer, physical px): a size report that arrives while it is open re-places it.
    menu_cursor: Mutex<Option<(f64, f64)>>,
    /// The menu's web view has been told to give memory back (menu hidden for a while).
    menu_trimmed: AtomicBool,
    /// Chart history, also recorded while the popup is closed (see history.rs).
    history: Mutex<History>,
    /// The minutes on disk behind the History page (see longhist.rs).
    long: Mutex<longhist::LongHistory>,
    /// The Apps page is open (`apps_watch`).
    apps_open: AtomicBool,
    /// What the tray icon shows (trayicon::Mode as u8): the logo, or a live CPU / GPU / RAM number.
    tray_mode: AtomicU8,
    /// Desktop mini gauge settings (pushed from the main window; the tray menu toggles `on`).
    hud: Mutex<hud::HudConfig>,
    /// The gauge is hidden right now because a full-screen app is in front.
    hud_fs_hidden: AtomicBool,
    /// Where the gauge was dragged to; the sampler loop saves it to hud.json when it changes.
    hud_pos: Mutex<Option<hud::Place>>,
    hud_pos_dirty: AtomicBool,
    /// Which alerts are on (Settings > Alerts; all off by default), pushed from the UI.
    alerts: Mutex<alerts::AlertConfig>,
    /// The last battery report (powercfg takes a second or two; the history changes slowly).
    battery_report: Mutex<Option<(Instant, batteryreport::BatteryHistory)>>,
    /// The data usage page is reading Windows' records for the days before (datausage.rs `fill_in`).
    data_fill: AtomicBool,
    /// Settings > General > CSV Log (csvlog.rs).
    csv_log: Mutex<csvlog::Config>,
    /// FPS of the app in front for the mini gauge (a trace session, only while the gauge shows FPS).
    fps: Mutex<fps::FpsMeter>,
}

type AppStateRef<'a> = State<'a, Arc<AppState>>;

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn popup_visible(app: &AppHandle) -> bool {
    app.get_webview_window("main")
        .is_some_and(|w| w.is_visible().unwrap_or(false))
}

// ------------------------------------------------------------------ simple state commands

#[tauri::command]
fn get_metrics(state: AppStateRef<'_>) -> Metrics {
    state.latest.lock().unwrap().clone()
}

/// The charts' last `secs` seconds; with `since` (the UI's newest sample) only what it missed while the popup
/// was closed. The popup asks whenever it opens.
#[tauri::command]
fn get_history(state: AppStateRef<'_>, since: Option<u64>, secs: Option<u64>) -> HistoryDto {
    state.history.lock().unwrap().snapshot(since, secs.unwrap_or(180))
}

/// Paths and icons of the apps in the "Top apps" list: (name, a few of its pids) per app the UI has no icon for yet.
#[tauri::command]
async fn app_infos(apps: Vec<(String, Vec<u32>)>) -> Vec<apps::AppInfo> {
    // Off the main thread: reading icons out of exe files takes a few milliseconds each.
    tauri::async_runtime::spawn_blocking(move || apps::infos(&apps)).await.unwrap_or_default()
}

/// "Open file location" in the app list's menu.
#[tauri::command]
fn reveal_app(pids: Vec<u32>) -> bool {
    apps::reveal(&pids)
}

/// "End task" in the app list's menu (after the user confirmed it).
#[tauri::command]
fn end_app(name: String, pids: Vec<u32>) -> apps::EndResult {
    apps::end(&name, &pids)
}

/// The app list's menu: the current priority and CPU-core selection of the selected app (read from its first
/// process that can be opened).
#[tauri::command]
fn proc_control_info(name: String, pids: Vec<u32>) -> control::ControlInfo {
    control::info(&name, &pids)
}

/// "Set priority" in the app list's menu: Low / Below normal / Normal / Above normal / High. REALTIME is never
/// offered. Elevated / protected processes come back as "denied" (needs admin); nothing ever panics.
#[tauri::command]
fn set_proc_priority(name: String, pids: Vec<u32>, priority: String) -> control::ControlResult {
    control::set_priority(&name, &pids, &priority)
}

/// "Set CPU cores" in the app list's menu: `cores` is the chosen logical processors (by index); an empty list
/// means all cores.
#[tauri::command]
fn set_proc_affinity(name: String, pids: Vec<u32>, cores: Vec<u32>) -> control::ControlResult {
    control::set_affinity(&name, &pids, &cores)
}

/// Tray icon: "logo", a live "cpu" / "gpu" / "ram" percentage or a "cputemp" / "gputemp" temperature (Settings >
/// Appearance).
#[tauri::command]
fn set_tray_icon(state: AppStateRef<'_>, mode: String) {
    state.tray_mode.store(trayicon::Mode::parse(&mode).as_u8(), Ordering::Relaxed);
}

/// Settings > General > "Sensor Support": the values Windows does not give (CPU temperature and power, the GPUs'
/// sensors, drive temperatures) are read from LibreHardwareMonitor while it runs (lhm.rs). The host is always
/// this PC; only the port is a setting (anything that is no port is the default one). Off: its thread ends.
#[tauri::command]
fn set_sensors(enabled: bool, port: u32) {
    lhm::configure(enabled, sensor_port(port));
}

fn sensor_port(port: u32) -> u16 {
    u16::try_from(port).ok().filter(|p| *p != 0).unwrap_or(lhm::DEFAULT_PORT)
}

/// What sensor support finds (lhmsetup.rs): "service" (PulseTray's invisible LibreHardwareMonitor), "legacy" (the
/// old visible one: offer the switch), "reachable" (someone else's that answers: just read it) or "missing"
/// (offer to download and set it up).
#[tauri::command]
async fn sensors_state(port: u32) -> Result<lhmsetup::Setup, String> {
    let port = sensor_port(port);
    tauri::async_runtime::spawn_blocking(move || lhmsetup::state(port)).await.map_err(|e| e.to_string())
}

/// How long the popup stays open without focus while Windows shows its administrator prompt, and after it.
const PROMPT_GUARD_MS: u64 = 10 * 60 * 1000;
const PROMPT_SETTLE_MS: u64 = 1500;

/// Windows' administrator prompt takes the focus away: the popup must not close for it, or the answer to what the
/// user just asked for (started, declined, failed) would be shown to nobody.
fn hold_popup_for_prompt(app: &AppHandle) -> impl Fn(bool) + Send + 'static {
    let state = app.state::<Arc<AppState>>().inner().clone();
    move |asking| {
        let hold = if asking { PROMPT_GUARD_MS } else { PROMPT_SETTLE_MS };
        state.blur_guard_until.store(now_ms() + hold, Ordering::Relaxed);
    }
}

/// "Install Sensor Support" (also "Switch to Invisible Mode" and "Repair"), after the user confirmed it: the
/// pinned release from GitHub, checked, then one step with administrator rights (Windows asks) that sets it up to
/// run invisibly from the next boot on and starts it now (lhmsetup.rs). An error is a short code ("network",
/// "checksum", "declined" ...).
#[tauri::command]
async fn sensors_install(app: AppHandle, port: u32) -> Result<(), String> {
    let hold = hold_popup_for_prompt(&app);
    let port = sensor_port(port);
    tauri::async_runtime::spawn_blocking(move || lhmsetup::install(port, hold))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.code().to_string())
}

/// "Remove" after switching sensor support off: what PulseTray set up goes again (one administrator prompt when
/// something runs elevated). LibreHardwareMonitor that PulseTray did not set up is never touched.
#[tauri::command]
async fn sensors_remove(app: AppHandle) -> Result<(), String> {
    let hold = hold_popup_for_prompt(&app);
    tauri::async_runtime::spawn_blocking(move || lhmsetup::remove(hold))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.code().to_string())
}

/// Whether PulseTray runs as administrator, or could with a "Yes" to Windows.
#[tauri::command]
fn admin_rights() -> admin::Rights {
    admin::rights()
}

/// "Restart as Administrator": Windows asks; on "Yes" this PulseTray ends and the new one, which waits for that, shows its
/// panel. "declined" and any other error leave everything as it was.
#[tauri::command]
async fn restart_as_admin(window: WebviewWindow) -> Result<(), String> {
    if admin::rights() != admin::Rights::Can {
        return Err("cannot".into());
    }
    let app = window.app_handle().clone();
    let owner = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    let hold = hold_popup_for_prompt(&app);
    // (a start at sign-in stays in the tray; this one was asked for)
    let args: Vec<String> = std::env::args().skip(1).filter(|a| a != "--minimized").collect();
    let args = settle::restart_args(&args, std::process::id());
    tauri::async_runtime::spawn_blocking(move || admin::elevated(&args, owner, &hold, None)).await.map_err(|e| e.to_string())??;
    app.exit(0);
    Ok(())
}

/// Whether this account may count frames: "has", "soon" (from the next sign-in on) or "ask".
#[tauri::command]
async fn fps_access() -> fpsaccess::Access {
    fpsaccess::state()
}

/// "Give Permission for Good": Windows asks once, then the account may count frames for good. "declined" and any other error leave
/// everything as it was.
#[tauri::command]
async fn allow_fps(window: WebviewWindow) -> Result<fpsaccess::Access, String> {
    let owner = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    let hold = hold_popup_for_prompt(window.app_handle());
    tauri::async_runtime::spawn_blocking(move || fpsaccess::allow(owner, &hold).map(|()| fpsaccess::state())).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn get_hardware(state: AppStateRef<'_>) -> Option<Hardware> {
    state.hardware.lock().unwrap().clone()
}

/// Who used the most CPU / memory / disk / GPU at chart time `t` (the charts' "who caused this peak?" readout).
#[tauri::command]
fn top_apps_at(state: AppStateRef<'_>, t: u64, kind: String) -> Option<TopAppsDto> {
    state.history.lock().unwrap().tops_at(t, &kind)
}

/// The History page: the last "6h", "24h", "7d" or "30d". `offset_min` = the local clock minus UTC.
#[tauri::command]
async fn long_history(app: AppHandle, range: String, offset_min: i64) -> Result<longhist::View, String> {
    let (minutes, step) = longhist::range(&range).ok_or("range")?;
    let state = app.state::<Arc<AppState>>().inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = {
            let mut h = state.long.lock().unwrap();
            h.flush();
            h.folder()
        };
        let dir = dir.ok_or("folder")?;
        Ok(longhist::view(&dir, now_ms(), minutes, step, offset_min.clamp(-1080, 1080)))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// A click on a moment of the History page: who used the PC from `from_ms` up to `to_ms`.
#[tauri::command]
async fn long_history_apps(app: AppHandle, from_ms: u64, to_ms: u64) -> Result<longhist::Moment, String> {
    let state = app.state::<Arc<AppState>>().inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        // whatever can be clicked is on the page, and what is on the page was read from disk
        let dir = state.long.lock().unwrap().folder();
        let mut moment = longhist::moment(&dir.ok_or("folder")?, from_ms, to_ms);
        let running: Vec<(u32, String)> = procs::list_now().unwrap_or_default().into_iter().map(|p| (p.0, p.3)).collect();
        longhist::mark_running(&mut moment, &running);
        Ok(moment)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Settings > General > Keep History.
#[tauri::command]
fn set_long_history(state: AppStateRef<'_>, on: bool) {
    state.long.lock().unwrap().set_on(on);
}

#[tauri::command]
fn clear_long_history(state: AppStateRef<'_>) {
    state.long.lock().unwrap().clear();
}

/// The Apps page is on screen: the sampler lists every app and sends them ("apps-all").
#[tauri::command]
fn apps_watch(state: AppStateRef<'_>, on: bool) {
    state.apps_open.store(on, Ordering::Relaxed);
}

#[tauri::command]
async fn app_detail(name: String, pids: Vec<u32>) -> Result<appdetail::Detail, String> {
    tauri::async_runtime::spawn_blocking(move || appdetail::read(&name, &pids)).await.map_err(|e| e.to_string())
}

/// The Apps page's "Files" tab: which programs have these files or folders open. A newer question (a higher `number`)
/// ends an older one; an error is a short code (`fileusers::Fail`).
#[tauri::command]
async fn file_users(paths: Vec<String>, number: u64) -> Result<fileusers::Users, String> {
    tauri::async_runtime::spawn_blocking(move || fileusers::who(&paths, number))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.code().to_string())
}

/// The page was left: a folder still being searched is let go.
#[tauri::command]
fn file_users_stop(number: u64) {
    fileusers::stop(number);
}

/// The files or the path on the clipboard, read only when the user pastes.
#[tauri::command]
async fn file_users_copied() -> Vec<String> {
    tauri::async_runtime::spawn_blocking(fileusers::copied).await.unwrap_or_default()
}

/// "Choose a File…" / "Choose a Folder…": Windows' own window. The popup stays open meanwhile.
#[tauri::command]
async fn file_users_choose(window: WebviewWindow, folder: bool, title: String) -> Result<Option<String>, String> {
    let hold = hold_popup_for_prompt(window.app_handle());
    #[cfg(windows)]
    let owner = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    #[cfg(not(windows))]
    let owner = 0;
    hold(true);
    let chosen = tauri::async_runtime::spawn_blocking(move || fileusers::choose(owner, folder, &title)).await;
    hold(false);
    let _ = window.set_focus();
    chosen.map_err(|e| e.to_string())?
}

/// "Go to Its Window" of a program that holds a file.
#[tauri::command]
fn file_users_show(name: String, pids: Vec<u32>, files: Vec<String>) -> bool {
    fileusers::show_window(&name, &pids, &files)
}

#[tauri::command]
async fn connections_list() -> Result<Vec<connections::Connection>, String> {
    tauri::async_runtime::spawn_blocking(connections::list).await.map_err(|e| e.to_string())
}

#[tauri::command]
fn set_alerts(state: AppStateRef<'_>, config: alerts::AlertConfig) {
    *state.alerts.lock().unwrap() = config.sanitized();
}

/// Settings > General > CSV Log: on or off, and the seconds between rows.
#[tauri::command]
fn set_csv_log(state: AppStateRef<'_>, config: csvlog::Config) {
    *state.csv_log.lock().unwrap() = config.sanitized();
}

/// "Open Folder" next to the CSV log: Documents\PulseTray Logs in Explorer (made first if it isn't there yet).
#[tauri::command]
fn open_csv_folder() -> bool {
    let Some(dir) = csvlog::folder() else { return false };
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    admin::explorer(&format!("\"{}\"", dir.display()))
}

/// Battery history page: Windows' battery report, at most every 10 minutes unless `force`.
/// Errors: "no_battery" (a PC without one) or powercfg's own message.
/// The data usage page's daily chart: the last 31 days, the finished ones as PulseTray counted them (or from
/// Windows' records, for days it did not), today as the Network tile counts it. `reading`: Windows' records for
/// days not read yet are being read; a "data-usage" event follows when they are.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DataDays {
    days: Vec<datausage::Day>,
    reading: bool,
}

/// Async: the files are read off the UI's thread.
#[tauri::command]
async fn data_usage_days(app: AppHandle) -> DataDays {
    let Ok(dir) = app.path().app_data_dir() else { return DataDays { days: Vec::new(), reading: false } };
    let state = app.state::<Arc<AppState>>().inner().clone();
    let today = {
        let m = state.latest.lock().unwrap();
        (m.net_today_down, m.net_today_up)
    };
    let read = {
        let dir = dir.clone();
        tauri::async_runtime::spawn_blocking(move || (datausage::needs_fill_in(&dir), usage::load_past(&dir)))
    };
    let (reading, past) = read.await.unwrap_or_default();
    if reading && !state.data_fill.swap(true, Ordering::SeqCst) {
        let (app, dir) = (app.clone(), dir.clone());
        std::thread::spawn(move || {
            datausage::fill_in(&dir);
            if let Some(s) = app.try_state::<Arc<AppState>>() {
                s.data_fill.store(false, Ordering::SeqCst);
            }
            let _ = app.emit("data-usage", ());
        });
    }
    DataDays { days: datausage::days(&datausage::dates(), &past, today), reading }
}

/// The data usage page's app list: what each app moved over the network in `range` ("hour", "today", "month"),
/// from Windows' own records.
#[tauri::command]
async fn data_usage_apps(app: AppHandle, range: String) -> Result<datausage::AppsUsage, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || datausage::apps(&range, &dir)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn battery_history(app: AppHandle, force: bool) -> Result<batteryreport::BatteryHistory, String> {
    let state = app.state::<Arc<AppState>>().inner().clone();
    if !force {
        if let Some((at, h)) = state.battery_report.lock().unwrap().as_ref() {
            if at.elapsed() < Duration::from_secs(600) {
                return Ok(h.clone());
            }
        }
    }
    let h = tauri::async_runtime::spawn_blocking(|| batteryreport::generate(14).and_then(|x| batteryreport::parse(&x)))
        .await
        .map_err(|e| e.to_string())??;
    *state.battery_report.lock().unwrap() = Some((Instant::now(), h.clone()));
    Ok(h)
}

/// A click on a notification that is still on screen opens the popup.
fn open_from_toast(app: &AppHandle) {
    let h = app.clone();
    let _ = app.run_on_main_thread(move || show_popup(&h, None));
}

#[tauri::command]
fn set_features(
    state: AppStateRef<'_>,
    processes: bool,
    gpu: bool,
    npu: Option<bool>,
    battery: bool,
    wifi: bool,
    ping: bool,
) {
    let npu = npu.unwrap_or(false);
    *state.features.lock().unwrap() = Features { processes, gpu, npu, battery, wifi, ping, alerts: false, log: false, all_apps: false, history: false };
}

#[tauri::command]
fn set_auto_update(state: AppStateRef<'_>, enabled: bool) {
    state.auto_update.store(enabled, Ordering::Relaxed);
}

#[tauri::command]
fn set_auto_check(state: AppStateRef<'_>, enabled: bool) {
    state.auto_check.store(enabled, Ordering::Relaxed);
}

#[tauri::command]
fn get_notice(state: AppStateRef<'_>) -> Option<remote_notice::Notice> {
    state.notice.lock().unwrap().clone()
}

/// Opens a link from an announcement or the help line in the default browser. Only https links on
/// macik.com.tr are accepted (the same rule as for update downloads).
#[tauri::command]
async fn open_site(url: String) -> bool {
    if !updater::validate_url(&url) {
        return false;
    }
    admin::open_address(url.trim())
}

/// The Wi-Fi tile's "Open Location Settings": Windows' Settings > Privacy & security > Location, where "Let desktop apps
/// access your location" lets the network name and signal through (wifiaccess.rs). A fixed address; nothing comes from
/// the page. PulseTray itself never asks for the permission.
#[tauri::command]
async fn open_location_settings() -> bool {
    admin::open_address("ms-settings:privacy-location")
}

/// The pages of Windows' Settings that "Why Is It Slow?" offers. A fixed list: the page only names one of them.
fn windows_page(page: &str) -> Option<&'static str> {
    Some(match page {
        "storage" => "ms-settings:storagesense",
        "power" => "ms-settings:powersleep",
        "update" => "ms-settings:windowsupdate",
        _ => return None,
    })
}

#[tauri::command]
async fn open_windows_page(page: String) -> bool {
    windows_page(&page).is_some_and(admin::open_address)
}

/// The measurement in progress: a new one, or leaving the page, ends the one before.
static DIAGNOSE_RUN: AtomicU64 = AtomicU64::new(0);

/// "Why Is It Slow?": measures for a few seconds and says what holds the PC back (diagnose.rs). "stopped" when another
/// measurement took over or the page was left.
#[tauri::command]
async fn diagnose(app: AppHandle, seconds: u32) -> Result<diagnose::Report, String> {
    let run = DIAGNOSE_RUN.fetch_add(1, Ordering::SeqCst) + 1;
    let state = app.state::<Arc<AppState>>().inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let hardware = || state.hardware.lock().unwrap().clone();
        diagnose::run(seconds.clamp(1, 60), hardware, |wait| {
            let until = Instant::now() + wait;
            while DIAGNOSE_RUN.load(Ordering::SeqCst) == run {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return true;
                }
                std::thread::sleep(left.min(Duration::from_millis(100)));
            }
            false
        })
    })
    .await
    .map_err(|e| e.to_string())?
    .ok_or_else(|| "stopped".to_string())
}

#[tauri::command]
fn diagnose_stop() {
    DIAGNOSE_RUN.fetch_add(1, Ordering::SeqCst);
}

/// The measurement ended while the popup was closed: a Windows notification with the result (the UI hands over the text
/// in its language); a click on it opens the popup, which then shows it.
#[tauri::command]
async fn diagnose_done(app: AppHandle, title: String, body: String) -> bool {
    if popup_visible(&app) {
        return false;
    }
    notify_from_ui(app, title, body).await
}

#[tauri::command]
fn hide_popup(window: WebviewWindow) {
    let _ = window.hide();
    set_cloak(&window, false);
}

#[tauri::command]
fn quit_app(app: AppHandle) {
    app.exit(0);
}

/// The UI language, pushed from the UI (picks the announcement text).
#[tauri::command]
fn set_language(state: AppStateRef<'_>, lang: String) {
    let tr = lang.to_lowercase().starts_with("tr");
    *state.lang.lock().unwrap() = if tr { "tr".into() } else { "en".into() };
    app_kit::lang::set_turkish(tr);
}

// ------------------------------------------------------------------ start at login

#[tauri::command]
fn autostart_get(app: AppHandle) -> bool {
    autostart::is_enabled(&app.config().identifier)
}

/// Returns the state afterwards (false if the registry refused).
#[tauri::command]
fn autostart_set(app: AppHandle, enabled: bool) -> Result<bool, String> {
    autostart::set_enabled(&app.config().identifier, enabled)
}

// ------------------------------------------------------------------ latency test

/// What the UI receives after every tick: the test status plus the newest samples.
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct PingEvent {
    status: PingStatus,
    samples: Vec<ping::PingSample>,
}

fn emit_ping(app: &AppHandle, state: &AppState, samples: Vec<ping::PingSample>) {
    let status = state.ping.lock().unwrap().status(Instant::now());
    let _ = app.emit("ping", &PingEvent { status, samples });
}

#[tauri::command]
fn set_ping_targets(app: AppHandle, state: AppStateRef<'_>, targets: Vec<String>) {
    // Hostnames / IPv4 only, a handful at most; anything else could never be resolved anyway.
    let mut clean: Vec<String> = Vec::new();
    for t in targets.into_iter().map(|t| t.trim().to_lowercase()) {
        let ok = !t.is_empty()
            && t.len() <= 253
            && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
        if ok && !clean.contains(&t) && clean.len() < 6 {
            clean.push(t);
        }
    }
    state.ping.lock().unwrap().sync_targets(&clean);
    *state.ping_targets.lock().unwrap() = clean;
    emit_ping(&app, &state, Vec::new());
}

/// Start a latency test: `secs` = 60 / 300 / ..., `None` = until stopped. Previous graphs are cleared.
/// Refuses while a full-screen app is in the foreground (the test must never disturb a game).
#[tauri::command]
fn ping_start(app: AppHandle, state: AppStateRef<'_>, secs: Option<u64>) -> Result<(), String> {
    if fullscreen::is_fullscreen_app() {
        return Err("fullscreen".into());
    }
    let targets = state.ping_targets.lock().unwrap().clone();
    {
        let mut p = state.ping.lock().unwrap();
        p.sync_targets(&targets);
        p.start(Instant::now(), secs.map(|s| s.clamp(5, 24 * 3600)));
    }
    emit_ping(&app, &state, Vec::new());
    Ok(())
}

#[tauri::command]
fn ping_stop(app: AppHandle, state: AppStateRef<'_>) {
    state.ping.lock().unwrap().end("stopped", updater::now_secs());
    emit_ping(&app, &state, Vec::new());
}

/// "Continuous" mode (advanced view): measure whenever the popup is open.
#[tauri::command]
fn set_ping_continuous(app: AppHandle, state: AppStateRef<'_>, on: bool) {
    state.ping.lock().unwrap().set_continuous(on, updater::now_secs());
    emit_ping(&app, &state, Vec::new());
}

#[tauri::command]
fn get_ping_state(state: AppStateRef<'_>) -> PingSnapshot {
    let targets = state.ping_targets.lock().unwrap().clone();
    let mut p = state.ping.lock().unwrap();
    p.sync_targets(&targets);
    p.snapshot(Instant::now())
}

/// Pings run only when there is a reason: a user-started test (even with the popup closed), or
/// continuous mode while the popup is open. Never while a full-screen app is in front.
fn spawn_ping_thread(app: AppHandle, state: Arc<AppState>) {
    std::thread::spawn(move || loop {
        if state.ping.lock().unwrap().expire(Instant::now(), updater::now_secs()) {
            emit_ping(&app, &state, Vec::new());
        }
        let enabled = state.features.lock().unwrap().ping;
        let (running, continuous) = {
            let p = state.ping.lock().unwrap();
            (p.is_running(), p.continuous)
        };
        if !enabled || !(running || (continuous && popup_visible(&app))) {
            state.ping.lock().unwrap().paused = false;
            std::thread::sleep(Duration::from_millis(500));
            continue;
        }
        if fullscreen::is_fullscreen_app() {
            let changed = {
                let mut p = state.ping.lock().unwrap();
                let was_paused = p.paused;
                if running {
                    // A test never runs over a game: it ends here and says why.
                    p.end("fullscreen", updater::now_secs());
                    p.paused = false;
                    true
                } else {
                    // Continuous mode just waits until the full-screen app is gone.
                    p.paused = true;
                    !was_paused
                }
            };
            if changed {
                emit_ping(&app, &state, Vec::new());
            }
            std::thread::sleep(Duration::from_secs(2));
            continue;
        }
        let was_paused = std::mem::replace(&mut state.ping.lock().unwrap().paused, false);
        if was_paused {
            emit_ping(&app, &state, Vec::new());
        }

        let started = Instant::now();
        let targets = state.ping_targets.lock().unwrap().clone();
        let samples = ping::ping_all(&targets);
        state.ping.lock().unwrap().record(&samples);
        emit_ping(&app, &state, samples);
        if let Some(rest) = Duration::from_millis(1000).checked_sub(started.elapsed()) {
            std::thread::sleep(rest);
        }
    });
}

// ------------------------------------------------------------------ popup window

/// Pinned popups are resized by the user; this restores a remembered size (clamped to the screen).
#[tauri::command]
fn resize_popup(window: WebviewWindow, state: AppStateRef<'_>, width: f64, height: f64) {
    resize_popup_to(&window, &state, width, height);
}

/// The update screen is as tall as its content (`height`, logical). A popup without a size of the user's own simply
/// fits it (`set_popup_height`). One with such a size (pinned or dragged) used to keep it: the short screen then sat
/// at the top of a big, empty window. Now that size is put aside, the window takes the content's height (same
/// width), and the size comes back when the screen is left (`leave_update_view`) or at the next show.
#[tauri::command]
fn fit_update_view(window: WebviewWindow, state: AppStateRef<'_>, height: u32) {
    if !size_is_fixed(&state) {
        set_popup_height(window, state, height);
        return;
    }
    if is_resizing(&state) || !window.is_visible().unwrap_or(false) {
        return;
    }
    let (Ok(now), Ok(scale)) = (window.outer_size(), window.scale_factor()) else { return };
    let now: LogicalSize<f64> = now.to_logical(scale);
    // Only the first fit puts the size aside: the later ones (the notes arrive, the progress line) see the update size.
    let _ = state.update_view_saved.lock().unwrap().get_or_insert(now);
    resize_popup_to(&window, &state, now.width, height.clamp(240, 1400) as f64);
}

/// The update screen was left: the size of the user's own that `fit_update_view` put aside comes back.
#[tauri::command]
fn leave_update_view(window: WebviewWindow, state: AppStateRef<'_>) {
    // Copy the value out: holding the lock across window calls could deadlock against the main thread.
    let saved = state.update_view_saved.lock().unwrap().take();
    if let Some(s) = saved {
        resize_popup_to(&window, &state, s.width, s.height);
    }
}

fn resize_popup_to(window: &WebviewWindow, state: &AppState, width: f64, height: f64) {
    // Not while the user drags an edge: a size set by the page now would fight the drag.
    if !size_is_fixed(state) || is_resizing(state) {
        return;
    }
    let (mut w, mut h) = (width.max(240.0), height.max(320.0));
    if let Ok(Some(mon)) = window.current_monitor() {
        let scale = mon.scale_factor();
        w = w.min(mon.size().width as f64 / scale);
        h = h.min(mon.size().height as f64 / scale);
    }
    let size = LogicalSize::new(w, h);
    // The size follows the mode (classic / advanced) or a fit, not the user's hand: the window must not end up
    // floating mid-screen because its top-left corner stayed put while the bottom or right edge moved. So the new
    // position is worked out first and the window is moved and resized together (`move_and_resize`).
    let Some((pos, old)) = window.outer_position().ok().zip(window.outer_size().ok()) else {
        let _ = window.set_size(size);
        return;
    };
    // Still where the app put it (next to the tray icon): place it by the same rule for the new size.
    let auto = *state.auto_pos.lock().unwrap();
    let anchor = *state.anchor.lock().unwrap();
    if let (Some(auto), Some(anchor)) = (auto, anchor) {
        if (auto.x - pos.x).abs() <= 4 && (auto.y - pos.y).abs() <= 4 {
            place_popup(window, state, anchor, PopupSize::Exactly(size));
            return;
        }
    }
    let new: PhysicalSize<u32> = size.to_physical(window.scale_factor().unwrap_or(1.0));
    let centre = (pos.x as f64 + old.width as f64 / 2.0, pos.y as f64 + old.height as f64 / 2.0);
    let Ok(Some(mon)) = window.app_handle().monitor_from_point(centre.0, centre.1) else {
        let _ = window.set_size(size);
        return;
    };
    let wa = mon.work_area();
    let area = (wa.position.x, wa.position.y, wa.position.x + wa.size.width as i32, wa.position.y + wa.size.height as i32);
    let tol = ((MARGIN + 16.0) * mon.scale_factor()).round() as i32;
    let anchor_below = state.anchor.lock().unwrap().is_none_or(|(_, ay)| ay > (area.1 + area.3) as f64 / 2.0);
    let want = keep_edges(
        area,
        (pos.x, pos.y),
        (old.width as i32, old.height as i32),
        (new.width as i32, new.height as i32),
        tol,
        anchor_below,
    );
    move_and_resize(window, PhysicalPosition::new(want.0, want.1), new, mon.scale_factor());
}

/// Top-left corner for a window that changes from the `old` to the `new` size (all physical pixels, `area` =
/// left, top, right, bottom of the work area). A window that sat against the right or bottom edge of the screen
/// (within `tol`) keeps that edge, so the popup next to the tray stays next to the tray when it gets smaller or
/// larger; any other window keeps its top-left corner. Always inside the work area afterwards.
/// When both opposite edges are close, the bottom one wins if `anchor_below` (the tray is at the bottom), the left
/// and top ones otherwise.
fn keep_edges(
    area: (i32, i32, i32, i32),
    pos: (i32, i32),
    old: (i32, i32),
    new: (i32, i32),
    tol: i32,
    anchor_below: bool,
) -> (i32, i32) {
    let axis = |lo: i32, hi: i32, p: i32, o: i32, n: i32, prefer_high: bool| {
        let near_lo = p - lo <= tol;
        let near_hi = hi - (p + o) <= tol;
        let start = if near_hi && (!near_lo || prefer_high) { p + o - n } else { p };
        start.clamp(lo, (hi - n).max(lo))
    };
    (
        axis(area.0, area.2, pos.0, old.0, new.0, false),
        axis(area.1, area.3, pos.1, old.1, new.1, anchor_below),
    )
}

/// A pinned popup, or one the user has resized, keeps its size instead of fitting the content.
fn size_is_fixed(state: &AppState) -> bool {
    state.pinned.load(Ordering::Relaxed) || state.custom_size.load(Ordering::Relaxed)
}

/// While an edge drag runs (`start_resize`) the popup must not close when the focus moves. A drag whose end is never
/// seen expires after a minute.
fn is_resizing(state: &AppState) -> bool {
    let since = state.resizing_since.load(Ordering::Relaxed);
    since != 0 && now_ms().saturating_sub(since) < 60_000
}

/// Is the primary mouse button held down right now (whatever window the pointer is over)?
#[cfg(windows)]
fn primary_button_down() -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetAsyncKeyState(vkey: i32) -> i16;
        fn GetSystemMetrics(index: i32) -> i32;
    }
    const VK_LBUTTON: i32 = 0x01;
    const VK_RBUTTON: i32 = 0x02;
    const SM_SWAPBUTTON: i32 = 23;
    // GetAsyncKeyState reads the physical buttons: with swapped buttons the primary one is the right one.
    unsafe {
        let key = if GetSystemMetrics(SM_SWAPBUTTON) != 0 { VK_RBUTTON } else { VK_LBUTTON };
        GetAsyncKeyState(key) < 0
    }
}

#[cfg(not(windows))]
fn primary_button_down() -> bool {
    false
}

/// A press on the header of a pinned popup: move the window with the system's own move loop. This is what
/// `data-tauri-drag-region` asks tao for as well, but tao hands the cursor position to WM_NCLBUTTONDOWN as a pointer
/// instead of packed coordinates, and here the window then did not move at all (the same message posted by hand with
/// packed coordinates moves it).
#[tauri::command]
fn start_move(window: WebviewWindow) {
    #[cfg(windows)]
    {
        #[repr(C)]
        struct Point {
            x: i32,
            y: i32,
        }
        #[link(name = "user32")]
        unsafe extern "system" {
            fn GetCursorPos(p: *mut Point) -> i32;
            fn ReleaseCapture() -> i32;
            fn PostMessageW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> i32;
        }
        const WM_NCLBUTTONDOWN: u32 = 0x00A1;
        const HTCAPTION: usize = 2;
        let Ok(hwnd) = window.hwnd() else { return };
        let mut p = Point { x: 0, y: 0 };
        unsafe {
            if GetCursorPos(&mut p) == 0 {
                return;
            }
            // lParam of a non-client mouse message: x in the low word, y in the high word (16-bit, signed).
            let packed = (((p.y as i16) as u16 as isize) << 16) | ((p.x as i16) as u16 as isize);
            ReleaseCapture();
            PostMessageW(hwnd.0 as isize, WM_NCLBUTTONDOWN, HTCAPTION, packed);
        }
    }
    #[cfg(not(windows))]
    let _ = window.start_dragging();
}

/// An edge grip was pressed: start the resize here, in one step. The page used to send two calls (a "resizing" flag and
/// the drag itself); Windows shuffles the focus as the size loop starts, that often won the race, and the popup closed
/// (as "clicked elsewhere") instead of resizing. The flag now goes up first and stays up until the mouse button is
/// released; then the focus comes back and the page is told (`resize-ended`).
#[tauri::command]
fn start_resize(app: AppHandle, window: WebviewWindow, state: AppStateRef<'_>, dir: String) {
    use tauri_runtime::ResizeDirection as D;
    let direction = match dir.as_str() {
        "North" => D::North,
        "South" => D::South,
        "East" => D::East,
        "West" => D::West,
        "NorthEast" => D::NorthEast,
        "NorthWest" => D::NorthWest,
        "SouthEast" => D::SouthEast,
        "SouthWest" => D::SouthWest,
        _ => return,
    };
    let token = now_ms().max(1);
    state.resizing_since.store(token, Ordering::Relaxed);
    let as_webview: &tauri::Webview = window.as_ref();
    if as_webview.window().start_resize_dragging(direction).is_err() {
        state.resizing_since.store(0, Ordering::Relaxed);
        return;
    }
    let st = app.state::<Arc<AppState>>().inner().clone();
    std::thread::spawn(move || {
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(120) {
            std::thread::sleep(Duration::from_millis(40));
            if st.resizing_since.load(Ordering::Relaxed) != token {
                return; // another resize took over
            }
            if !primary_button_down() {
                break;
            }
        }
        if st.resizing_since.compare_exchange(token, 0, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
            let _ = app.emit("resize-ended", ());
            if window.is_visible().unwrap_or(false) {
                // Take focus back so that a later click elsewhere still closes the popup.
                let _ = window.set_focus();
            }
        }
    });
}

/// Tells Rust whether the user has a remembered size for the current mode (see `size_is_fixed`).
#[tauri::command]
fn set_custom_size(state: AppStateRef<'_>, custom: bool) {
    if state.custom_size.swap(custom, Ordering::Relaxed) && !custom {
        state.refit_height.store(true, Ordering::Relaxed);
    }
}

/// The popup is as tall as its content (no empty strip under the tiles); a resized popup keeps the user's size.
#[tauri::command]
fn set_popup_height(window: WebviewWindow, state: AppStateRef<'_>, height: u32) {
    let height = height.clamp(240, 1400);
    let unchanged = state.popup_height.swap(height, Ordering::Relaxed) == height;
    if size_is_fixed(&state) || !window.is_visible().unwrap_or(false) {
        return;
    }
    if is_resizing(&state) {
        // The user is dragging an edge: a refit now would fight the drag. If the drag ends without a size of the
        // user's own (a plain click on a grip), the next measurement fits the content again.
        state.refit_height.store(true, Ordering::Relaxed);
        return;
    }
    if unchanged && !state.refit_height.swap(false, Ordering::Relaxed) {
        return;
    }
    state.refit_height.store(false, Ordering::Relaxed);
    let anchor = *state.anchor.lock().unwrap();
    if let Some(a) = anchor {
        place_popup(&window, &state, a, PopupSize::Fit);
    }
}

#[tauri::command]
fn set_popup_width(window: WebviewWindow, state: AppStateRef<'_>, width: u32) {
    state.popup_width.store(width.clamp(320, 1200), Ordering::Relaxed);
    state.ui_ready.store(true, Ordering::Relaxed);
    if !window.is_visible().unwrap_or(false) {
        return;
    }
    // A popup sized by the user keeps its width; the default only matters again when that size is reset.
    if size_is_fixed(&state) || is_resizing(&state) {
        return;
    }
    // Copy the value out: holding the lock across window calls could deadlock against the main thread.
    let anchor = *state.anchor.lock().unwrap();
    if let Some(a) = anchor {
        place_popup(&window, &state, a, PopupSize::Fit);
    }
}

/// Pinned = stays open, can be dragged and resized. Unpinning snaps back to the tray corner.
#[tauri::command]
fn set_pinned(window: WebviewWindow, state: AppStateRef<'_>, pinned: bool) {
    let was = state.pinned.swap(pinned, Ordering::Relaxed);
    // Resizing works pinned or not; pinning only adds dragging and staying open.
    let _ = window.set_resizable(true);
    let _ = window.set_min_size(Some(LogicalSize::new(240.0, 320.0)));
    if pinned {
        // Only a spot the user can see is worth remembering: a hidden window (the UI restores the pinned
        // setting at start-up) reports a meaningless position, and the popup would later open there.
        if window.is_visible().unwrap_or(false) {
            if let Ok(p) = window.outer_position() {
                *state.pinned_pos.lock().unwrap() = Some(p);
            }
        }
    } else if was && window.is_visible().unwrap_or(false) {
        let anchor = *state.anchor.lock().unwrap();
        if let Some(a) = anchor {
            place_popup(&window, &state, a, if size_is_fixed(&state) { PopupSize::Keep } else { PopupSize::Fit });
        }
    }
}

/// Where the popup belongs after a click on the icon: over the icon. The taskbar tells the icon's place; there is none for
/// one in the hidden-icons flyout, it is somewhere else when another program draws the taskbar (its button was clicked,
/// not Windows'), and it may be an old one (nobody waits for the taskbar here). Then the pointer says where. A key
/// (`by_key`) says nothing about the pointer.
fn click_anchor(icon: Option<Place>, pointer: Option<(f64, f64)>, by_key: bool) -> Option<(f64, f64)> {
    match over_icon(icon, pointer) {
        Some(false) if !by_key => pointer,
        Some(_) => icon.map(middle),
        None => pointer.or(icon.map(middle)),
    }
}

/// left, top, right, bottom in physical pixels
type Rect4 = [f64; 4];

/// The screen and its work area at a point of the desktop.
fn screen_at(app: &AppHandle, (x, y): (f64, f64)) -> Option<(Rect4, Rect4, f64)> {
    let m = app.monitor_from_point(x, y).ok().flatten()?;
    let wa = m.work_area();
    let rect = |x: i32, y: i32, w: u32, h: u32| [x as f64, y as f64, x as f64 + w as f64, y as f64 + h as f64];
    Some((rect(m.position().x, m.position().y, m.size().width, m.size().height), rect(wa.position.x, wa.position.y, wa.size.width, wa.size.height), m.scale_factor()))
}

/// Can the icon be at this point (of a screen and its work area)? Windows says where its own icon is, also when another
/// program has put its bar in the taskbar's place and the hidden one lies somewhere else: the popup then opened at the top
/// of the screen. Only a point in the strip a taskbar keeps for itself counts; a taskbar that hides by itself keeps none,
/// there the lower edge does.
fn in_the_bar((x, y): (f64, f64), screen: Rect4, work: Rect4, scale: f64) -> bool {
    let within = |r: Rect4| x >= r[0] && x < r[2] && y >= r[1] && y < r[3];
    within(screen) && (!within(work) || (work == screen && y >= screen[3] - 80.0 * scale))
}

/// The icon's place as the taskbar tells it, if an icon can be there.
fn told_place(app: &AppHandle) -> Option<(f64, f64)> {
    let at = taskbar::place(PLACE_PATIENCE).map(middle)?;
    if screen_at(app, at).is_some_and(|(screen, work, scale)| in_the_bar(at, screen, work, scale)) {
        return Some(at);
    }
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Ordering::Relaxed) {
        let app = app.clone();
        std::thread::spawn(move || {
            if let Ok(dir) = app.path().app_data_dir() {
                app_kit::log::tagged(&dir, "popup", &format!("the icon is said to be at {:.0},{:.0}, where no taskbar is: not believed", at.0, at.1));
            }
        });
    }
    None
}

/// The spot of the last click on the icon (or where the popup last belonged), while its screen looks as it did then.
fn remembered_spot(app: &AppHandle, state: &AppState) -> Option<(f64, f64)> {
    let at = (*state.anchor.lock().unwrap())?;
    let area = *state.anchor_area.lock().unwrap();
    screen_at(app, at).filter(|s| Some(s.1) == area).map(|_| at)
}

/// The icon was clicked here: the popup belongs here, also when it is opened from the menu.
fn remember_spot(app: &AppHandle, state: &AppState, at: (f64, f64)) {
    *state.anchor_area.lock().unwrap() = screen_at(app, at).map(|s| s.1);
    *state.anchor.lock().unwrap() = Some(at);
}

/// Was the pointer over the icon Windows knows of? (None: one of the two is not known.)
fn over_icon(icon: Option<Place>, pointer: Option<(f64, f64)>) -> Option<bool> {
    let (p, at) = (icon?, pointer?);
    let (x, y) = middle(p);
    Some((at.0 - x).abs() <= (p[2] - p[0]) as f64 && (at.1 - y).abs() <= (p[3] - p[1]) as f64)
}

fn middle(p: Place) -> (f64, f64) {
    ((p[0] + p[2]) as f64 / 2.0, (p[1] + p[3]) as f64 / 2.0)
}

/// The icon's place for whoever has no click to go by (a shortcut, the menu). A taskbar that does not answer at once is
/// not waited for: the last known place does.
const PLACE_PATIENCE: Duration = Duration::from_millis(120);

/// Enter or Space is down: the icon was chosen with the keyboard.
fn key_pressed() -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_RETURN, VK_SPACE};
        [VK_RETURN, VK_SPACE].iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } < 0)
    }
    #[cfg(not(windows))]
    false
}

/// Bottom-right corner of the primary monitor's work area: where the tray almost always is.
fn primary_corner(app: &AppHandle) -> Option<(f64, f64)> {
    let mon = app.primary_monitor().ok().flatten()?;
    let wa = mon.work_area();
    Some((
        wa.position.x as f64 + wa.size.width as f64 - 1.0,
        wa.position.y as f64 + wa.size.height as f64 - 1.0,
    ))
}

/// Place the popup next to the tray icon, clamped to the monitor work area (which already excludes the
/// taskbar, wherever it is docked). `anchor` is the icon centre when the user clicked it; otherwise
/// (hotkey, menu, second launch) the icon's current rectangle, the last known spot, the primary
/// monitor's bottom-right corner and finally the cursor are tried in that order. With another program's taskbar the
/// last known spot (a click on that one) comes first.
fn position_popup(window: &WebviewWindow, state: &AppState, anchor: Option<(f64, f64)>, keep_size: bool) {
    let app = window.app_handle();
    let from_tray = || told_place(app);
    let remembered = || remembered_spot(app, state);
    let foreign = || state.foreign_bar.load(Ordering::Relaxed).then(remembered).flatten();
    let cursor = || window.cursor_position().ok().map(|p| (p.x, p.y));
    let Some(anchor) = anchor
        .or_else(foreign)
        .or_else(from_tray)
        .or_else(remembered)
        .or_else(|| primary_corner(app))
        .or_else(cursor)
    else {
        return;
    };
    place_popup(window, state, anchor, if keep_size { PopupSize::Keep } else { PopupSize::Fit });
}

/// The size `place_popup` gives the window.
#[derive(Clone, Copy)]
enum PopupSize {
    /// What the content asked for (`popup_width` x `popup_height`), shrunk to small work areas.
    Fit,
    /// The size it has now (a pinned popup keeps what the user chose).
    Keep,
    /// This size (a pinned popup that follows the mode or a fit).
    Exactly(LogicalSize<f64>),
}

fn place_popup(window: &WebviewWindow, state: &AppState, anchor: (f64, f64), size: PopupSize) {
    let app = window.app_handle();
    // The screen the icon was on may be gone or smaller now (another resolution, a remote session that came back): the
    // popup then stood where it was and took no new size either. The corner by the tray is right on any screen.
    let on = |(x, y): (f64, f64)| app.monitor_from_point(x, y).ok().flatten().map(|m| (m, (x, y)));
    let Some((mon, (ax, ay))) = on(anchor).or_else(|| on(primary_corner(app)?)) else {
        return;
    };
    remember_spot(app, state, (ax, ay));
    // Everything is computed with the *target* monitor's scale: the window may still sit on another one.
    let scale = mon.scale_factor();
    let margin = MARGIN * scale;
    let wa = mon.work_area();
    let (left, top) = (wa.position.x as f64, wa.position.y as f64);
    let (right, bottom) = (left + wa.size.width as f64, top + wa.size.height as f64);

    let (w, h) = match size {
        PopupSize::Keep => match window.outer_size() {
            Ok(s) => (s.width as f64, s.height as f64),
            Err(_) => return,
        },
        PopupSize::Exactly(s) => (s.width * scale, s.height * scale),
        PopupSize::Fit => {
            // Requested size, shrunk to fit small work areas (e.g. 1366x768 laptops).
            let want_w = state.popup_width.load(Ordering::Relaxed) as f64 * scale;
            let want_h = state.popup_height.load(Ordering::Relaxed) as f64 * scale;
            (
                want_w.min(wa.size.width as f64 - 2.0 * margin),
                want_h.min(wa.size.height as f64 - 2.0 * margin),
            )
        }
    };
    let x = (ax - w / 2.0).clamp(left + margin, (right - w - margin).max(left + margin));
    let y = if ay > (top + bottom) / 2.0 { bottom - h - margin } else { top + margin }.max(top + margin);
    let pos = PhysicalPosition::new(x.round() as i32, y.round() as i32);

    *state.auto_pos.lock().unwrap() = Some(pos);
    if let PopupSize::Keep = size {
        let _ = window.set_position(pos);
        return;
    }
    let size = PhysicalSize::new(w.round().max(1.0) as u32, h.round().max(1.0) as u32);
    move_and_resize(window, pos, size, scale);
    look_again(window, state, pos, size, scale);
}

/// A popup was seen with its new size at its old place, high up on the screen (Dec 2026, in a remote session). Whatever
/// moved it back: twice after the last placement we look whether it stands where it was put, and put it there once more.
fn look_again(window: &WebviewWindow, state: &AppState, pos: PhysicalPosition<i32>, size: PhysicalSize<u32>, scale: f64) {
    let turn = state.place_turn.fetch_add(1, Ordering::SeqCst) + 1;
    let window = window.clone();
    std::thread::spawn(move || {
        let app = window.app_handle().clone();
        let state = app.state::<Arc<AppState>>();
        let started = Instant::now();
        let ours = || {
            state.place_turn.load(Ordering::SeqCst) == turn
                && !state.pinned.load(Ordering::Relaxed)
                && !is_resizing(&state)
                && window.is_visible().unwrap_or(false)
        };
        for after in LOOK_AGAIN {
            std::thread::sleep(after.saturating_sub(started.elapsed()));
            let (Ok(p), Ok(s)) = (window.outer_position(), window.outer_size()) else { return };
            if !ours() {
                return;
            }
            if stands((p.x, p.y, s.width, s.height), (pos.x, pos.y, size.width, size.height)) {
                continue;
            }
            let was = format!(
                "the popup stood at {},{} {}x{} instead of {},{} {}x{} ({} ms after it was put there)",
                p.x, p.y, s.width, s.height, pos.x, pos.y, size.width, size.height, after.as_millis()
            );
            if let Ok(dir) = app.path().app_data_dir() {
                app_kit::log::tagged(&dir, "popup", &was);
            }
            move_and_resize(&window, pos, size, scale);
        }
    });
}

/// Is the window where it was put? Windows rounds by a pixel here and there.
fn stands(is: (i32, i32, u32, u32), put: (i32, i32, u32, u32)) -> bool {
    is.0.abs_diff(put.0) <= 2 && is.1.abs_diff(put.1) <= 2 && is.2.abs_diff(put.2) <= 2 && is.3.abs_diff(put.3) <= 2
}

/// Moves and resizes the window in one `SetWindowPos`. As two calls (a move, then a resize) Windows can compose a
/// frame in between: the popup sits at its new top with the old height (the card jumps up or down by the change),
/// and the webview has to follow two changes instead of one. One call is only right when the window already has
/// the target monitor's scale: arriving on a monitor with another scale makes Windows rescale the window
/// (WM_DPICHANGED), so then it moves there first, is sized in that monitor's pixels and the position is settled.
fn move_and_resize(window: &WebviewWindow, pos: PhysicalPosition<i32>, size: PhysicalSize<u32>, target_scale: f64) {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::Graphics::Gdi::InvalidateRgn;
        use windows::Win32::UI::WindowsAndMessaging::{
            SetWindowPos, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOZORDER,
        };
        let same_scale = window.scale_factor().is_ok_and(|s| (s - target_scale).abs() < 1e-6);
        if let (true, Ok(h)) = (same_scale, window.hwnd()) {
            let hwnd = HWND(h.0 as *mut std::ffi::c_void);
            // The same flags tao uses for its own moves and resizes (never activates, never changes the z-order).
            // The window is undecorated, so its outer size is its inner size (tao's set_size gives the same).
            let flags = SWP_ASYNCWINDOWPOS | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE;
            let (w, h) = (size.width as i32, size.height as i32);
            if unsafe { SetWindowPos(hwnd, None, pos.x, pos.y, w, h, flags) }.is_ok() {
                // Like tao after its own SetWindowPos: the whole client area is repainted.
                let _ = unsafe { InvalidateRgn(hwnd, None, false) };
                return;
            }
        }
    }
    #[cfg(not(windows))]
    let _ = target_scale;
    let _ = window.set_position(pos);
    let _ = window.set_size(size);
    let _ = window.set_position(pos);
}

fn on_a_monitor(app: &AppHandle, p: &PhysicalPosition<i32>) -> bool {
    app.monitor_from_point(p.x as f64 + 24.0, p.y as f64 + 24.0)
        .ok()
        .flatten()
        .is_some()
}

/// While a window stays hidden its WebView2 runtime can give memory back: the view is marked invisible and the
/// low memory target is requested; showing the window undoes both first. A runtime too old to know the
/// setting simply ignores the request.
fn set_webview_trim(window: &WebviewWindow, trim: bool) {
    #[cfg(windows)]
    {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
        };
        use windows::core::Interface;
        let _ = window.with_webview(move |wv| unsafe {
            let controller = wv.controller();
            let _ = controller.SetIsVisible(!trim);
            if let Ok(core) = controller.CoreWebView2() {
                if let Ok(core19) = core.cast::<ICoreWebView2_19>() {
                    let level = if trim {
                        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
                    } else {
                        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
                    };
                    let _ = core19.SetMemoryUsageTargetLevel(level);
                }
            }
        });
    }
    #[cfg(not(windows))]
    let _ = (window, trim);
}

/// Takes the pages nobody is touching out of the working sets of this process and of the WebView2 processes it
/// started. They stay in memory as cached pages and come back on their first use, but while the popup is hidden
/// Task Manager shows what is really needed (a few MB) instead of what the popup left behind (100+ MB).
fn trim_working_sets() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
        use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_SET_QUOTA};
        let Some(list) = procs::list_now() else { return };
        let me = std::process::id();
        for pid in procs::web_views(&list, me).into_iter().chain([me]) {
            if let Ok(h) = OpenProcess(PROCESS_SET_QUOTA | PROCESS_QUERY_INFORMATION, false, pid) {
                let _ = EmptyWorkingSet(h);
                let _ = CloseHandle(h);
            }
        }
    }
}

fn trim_webview(app: &AppHandle, trim: bool) {
    let state = app.state::<Arc<AppState>>();
    if state.trimmed.swap(trim, Ordering::SeqCst) == trim {
        return;
    }
    if let Some(w) = app.get_webview_window("main") {
        set_webview_trim(&w, trim);
    }
    if trim {
        // A moment later, once the page has let go of what it was drawing; not if the popup came back meanwhile.
        let st = state.inner().clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(3));
            if st.trimmed.load(Ordering::SeqCst) {
                trim_working_sets();
            }
        });
    }
}

/// The pointer is on the tray icon, so a click may follow. A popup (or menu) hidden for a while has given its memory
/// back (`trim_webview`), and on a busy PC Windows may have handed those pages to other programs: a click then waited
/// while the web view paged everything back in, and the popup opened late now and then. Waking the web views now,
/// while the hand is still on its way to the button, lets the click find them ready. Cheap when they are awake already
/// (the pointer moving over the icon calls this many times). The sampler leaves them awake for `WARM_FOR_MS`.
fn warm_up(app: &AppHandle) {
    let state = app.state::<Arc<AppState>>();
    state.warm_until.store(now_ms() + WARM_FOR_MS, Ordering::Relaxed);
    if state.trimmed.load(Ordering::Relaxed) {
        trim_webview(app, false);
    }
    if state.menu_trimmed.load(Ordering::Relaxed) {
        trim_menu(app, false);
    }
}

/// Whether the pointer was on the tray icon a moment ago (see `warm_up`).
fn warm(state: &AppState) -> bool {
    now_ms() < state.warm_until.load(Ordering::Relaxed)
}

/// Same for the right-click menu window, which is hidden almost all of the time.
fn trim_menu(app: &AppHandle, trim: bool) {
    let state = app.state::<Arc<AppState>>();
    if state.menu_trimmed.swap(trim, Ordering::SeqCst) == trim {
        return;
    }
    if let Some(w) = app.get_webview_window(MENU_LABEL) {
        set_webview_trim(&w, trim);
    }
}

fn show_popup(app: &AppHandle, anchor: Option<(f64, f64)>) {
    open_popup(app, anchor, Instant::now());
}

/// `clicked`: when the user asked for it.
fn open_popup(app: &AppHandle, anchor: Option<(f64, f64)>, clicked: Instant) {
    let Some(w) = app.get_webview_window("main") else { return };
    let state = app.state::<Arc<AppState>>();
    let mut steps = opening::Opening::new(clicked);
    trim_webview(app, false);
    quick::web_views();
    steps.step("awake");
    // Hidden while the update screen hugged its content: every visit starts on the main view, so the size of the
    // user's own comes back before the window is placed and shown (the page's `leave_update_view` then finds nothing).
    let saved = state.update_view_saved.lock().unwrap().take();
    if let Some(s) = saved {
        let _ = w.set_size(s);
    }
    let pinned = state.pinned.load(Ordering::Relaxed);
    // A pinned popup reappears exactly where the user left it (if that spot still exists).
    let remembered = if pinned { *state.pinned_pos.lock().unwrap() } else { None };
    match remembered.filter(|p| on_a_monitor(app, p)) {
        Some(pos) => {
            let _ = w.set_position(pos);
        }
        None => position_popup(&w, &state, anchor, size_is_fixed(&state)),
    }
    steps.step("placed");
    // The page re-measures its tiles on every visit and the window follows (height, sometimes the column count): that
    // used to be visible as a quick resize right after the popup appeared. So the window is shown cloaked (invisible
    // but rendering) and revealed once the page reports `popup_settled`, or after `SETTLE_MAX`. A popup the user
    // sized (or pinned) never refits, and before the UI has loaded nobody could answer: those show straight away.
    let settle = cfg!(windows) && state.ui_ready.load(Ordering::Relaxed) && !size_is_fixed(&state);
    let token = now_ms().max(1);
    if settle {
        state.revealing.store(token, Ordering::SeqCst);
        set_cloak(&w, true);
    } else {
        state.revealing.store(0, Ordering::SeqCst);
        set_cloak(&w, false);
    }
    state.opened_pressed.store(button_pressed(), Ordering::SeqCst);
    state.opened_at.store(now_ms(), Ordering::SeqCst);
    state.seen_at.store(now_ms(), Ordering::SeqCst);
    let _ = w.show();
    steps.step("shown");
    let _ = w.set_focus();
    steps.step("focused");
    // The location switch may have changed while the popup was closed (its Wi-Fi tile offers Windows' settings for it):
    // the next Wi-Fi read asks the registry anew.
    wifiaccess::recheck();
    // The UI starts every visit on the main view and re-measures its layout.
    let _ = app.emit("popup-shown", ());
    steps.step("told");
    *state.opening.lock().unwrap() = Some(steps);
    if !settle {
        note_opening(app, "visible");
    }
    if settle {
        let app = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(SETTLE_MAX);
            finish_reveal(&app, token, "waited");
        });
    }
}

/// Cloak / uncloak a window with DWM: it stays shown and keeps rendering, but nothing of it is displayed.
fn set_cloak(w: &WebviewWindow, cloak: bool) {
    #[cfg(windows)]
    {
        #[link(name = "dwmapi")]
        unsafe extern "system" {
            fn DwmSetWindowAttribute(hwnd: isize, attr: u32, value: *const std::ffi::c_void, size: u32) -> i32;
        }
        const DWMWA_CLOAK: u32 = 13;
        if let Ok(h) = w.hwnd() {
            let value: i32 = cloak as i32;
            unsafe {
                DwmSetWindowAttribute(h.0 as isize, DWMWA_CLOAK, &value as *const i32 as *const std::ffi::c_void, 4);
            }
        }
    }
    #[cfg(not(windows))]
    let _ = (w, cloak);
}

/// Ends the pending reveal of the show that has `token` (a later show has its own token and is left alone).
fn finish_reveal(app: &AppHandle, token: u64, how: &'static str) {
    let state = app.state::<Arc<AppState>>();
    // (before `revealing` says that it is over: whoever asks in between must not take it for an old one)
    if state.revealing.load(Ordering::SeqCst) == token {
        state.seen_at.store(now_ms(), Ordering::SeqCst);
    }
    if state.revealing.compare_exchange(token, 0, Ordering::SeqCst, Ordering::SeqCst).is_err() {
        return;
    }
    if let Some(w) = app.get_webview_window("main") {
        set_cloak(&w, false);
        note_opening(app, how);
        if w.is_visible().unwrap_or(false) {
            let _ = w.set_focus();
        }
    }
}

/// The page has measured its tiles after a show: the window already has its final size, show it.
#[tauri::command]
fn popup_settled(app: AppHandle, state: AppStateRef<'_>) {
    let token = state.revealing.load(Ordering::SeqCst);
    if token != 0 {
        finish_reveal(&app, token, "measured");
    }
}

/// The popup can be seen now (`how`: its page had measured, or the wait was over): was it late?
fn note_opening(app: &AppHandle, how: &'static str) {
    let Some(mut steps) = app.state::<Arc<AppState>>().opening.lock().unwrap().take() else { return };
    steps.step(how);
    if let Some(line) = steps.late() {
        let app = app.clone();
        std::thread::spawn(move || {
            if let Ok(dir) = app.path().app_data_dir() {
                app_kit::log::tagged(&dir, "popup", &line);
            }
        });
    }
}

/// What a click on the icon does.
#[derive(Debug, PartialEq)]
enum Toggle {
    Open,
    Close,
    /// The popup stays as it is.
    Nothing,
}

/// `seen` / `blurred`: for how long (ms) the popup can be seen / how long ago it closed by losing the focus. `double`:
/// Windows' double-click time. The second click of a double click (or of an impatient hand) belongs to the first one: it
/// used to close the popup that had just been opened and was not even revealed yet.
fn toggle_for(visible: bool, seen: u64, blurred: u64, double: u64) -> Toggle {
    match visible {
        true if seen < double => Toggle::Nothing,
        true => Toggle::Close,
        false if blurred < REOPEN_GUARD_MS => Toggle::Nothing,
        false => Toggle::Open,
    }
}

fn double_click_ms() -> u64 {
    #[cfg(windows)]
    return unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime() } as u64;
    #[cfg(not(windows))]
    500
}

/// For how long (ms) the popup can be seen; 0 while it is being opened, however long that takes on a busy PC.
fn seen_for(state: &AppState) -> u64 {
    match state.revealing.load(Ordering::SeqCst) {
        0 => now_ms().saturating_sub(state.seen_at.load(Ordering::SeqCst)),
        _ => 0,
    }
}

fn toggle_popup(app: &AppHandle, anchor: Option<(f64, f64)>, clicked: Instant) {
    let Some(w) = app.get_webview_window("main") else { return };
    let state = app.state::<Arc<AppState>>();
    let blurred = now_ms().saturating_sub(state.last_blur_hide.load(Ordering::SeqCst));
    match toggle_for(w.is_visible().unwrap_or(false), seen_for(&state), blurred, double_click_ms()) {
        Toggle::Nothing => {}
        Toggle::Close => {
            let _ = w.hide();
        }
        Toggle::Open => {
            open_popup(app, anchor, clicked);
        }
    }
}

/// A click tells whether the taskbar the user sees is Windows' own.
fn note_bar(app: &AppHandle, icon: Option<Place>, pointer: Option<(f64, f64)>, by_key: bool) {
    if let Some(over) = over_icon(icon, pointer).filter(|_| !by_key) {
        app.state::<Arc<AppState>>().foreign_bar.store(!over, Ordering::Relaxed);
    }
}

/// The icon was clicked, or the pointer is on it (`taskbar`).
fn icon_event(app: &AppHandle, e: taskbar::Event) {
    match e.mouse {
        Mouse::Left => {
            let by_key = key_pressed();
            let icon = if by_key || e.at.is_none() { taskbar::place(PLACE_PATIENCE) } else { taskbar::last_place() };
            note_bar(app, icon, e.at, by_key);
            toggle_popup(app, click_anchor(icon, e.at, by_key), e.when);
        }
        Mouse::Right => {
            let icon = taskbar::last_place();
            note_bar(app, icon, e.at, key_pressed());
            if let Some(at) = e.at.or(icon.map(middle)) {
                // what the menu opens (the popup, its settings) belongs to the icon that was clicked
                let state = app.state::<Arc<AppState>>();
                if let Some(at) = click_anchor(icon, e.at, false).filter(|_| !popup_visible(app)) {
                    remember_spot(app, &state, at);
                }
                show_menu(app, at);
            }
        }
        // The pointer came onto the icon: a click may follow, wake the web views for it.
        Mouse::Over => {
            warm_up(app);
            if !app.state::<Arc<AppState>>().tray_hover.load(Ordering::SeqCst) {
                hover_tray(app, true);
            }
        }
    }
}

/// The popup lost the focus. True: it was opened a moment ago and nobody clicked elsewhere, so it stays, and asks for the
/// focus once more when things have settled (it closes when it loses the focus, so it has to have it).
fn opening(app: &AppHandle, state: &AppState) -> bool {
    let token = state.opened_at.load(Ordering::SeqCst);
    let since = seen_for(state);
    if since >= OPENING_MS || (button_pressed() && !state.opened_pressed.load(Ordering::SeqCst)) {
        return false;
    }
    note_blur(app, since);
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(OPENING_MS - since));
        let Some(w) = app.get_webview_window("main") else { return };
        let same = app.state::<Arc<AppState>>().opened_at.load(Ordering::SeqCst) == token;
        if same && w.is_visible().unwrap_or(false) {
            let _ = w.set_focus();
        }
    });
    true
}

/// Which program took the focus from a popup that had just been opened (PulseTray's own log on this PC, the first few times).
fn note_blur(app: &AppHandle, since: u64) {
    static TIMES: AtomicU32 = AtomicU32::new(0);
    if TIMES.fetch_add(1, Ordering::Relaxed) >= 10 {
        return;
    }
    let app = app.clone();
    // (a moment later: the next window is not in front yet while this one is told)
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(15));
        let who = front_program().unwrap_or_else(|| "?".into());
        if let Ok(dir) = app.path().app_data_dir() {
            app_kit::log::tagged(&dir, "popup", &format!("the focus went to {who} after {since} ms on screen; the popup stays"));
        }
    });
}

/// The file name of the program whose window is in front.
fn front_program() -> Option<String> {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid)) };
        procs::list_now()?.into_iter().find(|p| p.0 == pid).map(|p| p.3)
    }
    #[cfg(not(windows))]
    None
}

/// Is a mouse button held down right now? (A click elsewhere takes the focus while the button goes down.)
fn button_pressed() -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON};
        [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } < 0)
    }
    #[cfg(not(windows))]
    false
}

// ------------------------------------------------------------------ right-click menu

/// How far the menu card keeps away from the screen edge / taskbar (logical pixels).
const MENU_GAP: f64 = 8.0;

fn menu_visible(app: &AppHandle) -> bool {
    app.get_webview_window(MENU_LABEL)
        .is_some_and(|w| w.is_visible().unwrap_or(false))
}

/// Top-left corner (physical px) of the menu window so that the card opens next to the pointer like a native tray
/// menu: above the pointer when it is in the lower half of the monitor, below it otherwise, and always inside the
/// work area (which excludes the taskbar). The window has a transparent frame of `pad` around the card; the card
/// itself keeps `gap` from the edge, so up to `pad - gap` of the frame may overhang.
fn menu_origin(
    (cx, cy): (f64, f64),
    (w, h): (f64, f64),
    pad: f64,
    gap: f64,
    (left, top, right, bottom): (f64, f64, f64, f64),
) -> (f64, f64) {
    let slack = (pad - gap).max(0.0);
    let x = (cx - pad).clamp(left - slack, (right - w + slack).max(left - slack));
    let y = if cy > (top + bottom) / 2.0 { cy - h + pad } else { cy - pad };
    (x, y.clamp(top - slack, (bottom - h + slack).max(top - slack)))
}

fn place_menu(window: &WebviewWindow, state: &AppState, (cx, cy): (f64, f64)) {
    let app = window.app_handle();
    let Some(mon) = app
        .monitor_from_point(cx, cy)
        .ok()
        .flatten()
        .or_else(|| app.primary_monitor().ok().flatten())
    else {
        return;
    };
    let scale = mon.scale_factor();
    let w = (state.menu_width.load(Ordering::Relaxed) as f64 * scale).round().max(1.0);
    let h = (state.menu_height.load(Ordering::Relaxed) as f64 * scale).round().max(1.0);
    let wa = mon.work_area();
    let (left, top) = (wa.position.x as f64, wa.position.y as f64);
    let work = (left, top, left + wa.size.width as f64, top + wa.size.height as f64);
    let (x, y) = menu_origin((cx, cy), (w, h), MENU_PAD * scale, MENU_GAP * scale, work);
    let pos = PhysicalPosition::new(x.round() as i32, y.round() as i32);
    // Same order as the popup: move first (so the window is on the target monitor), size it in physical pixels, settle.
    let _ = window.set_position(pos);
    let _ = window.set_size(PhysicalSize::new(w as u32, h as u32));
    let _ = window.set_position(pos);
}

/// Right-click on the tray icon: the menu opens at the pointer.
fn show_menu(app: &AppHandle, cursor: (f64, f64)) {
    let Some(w) = app.get_webview_window(MENU_LABEL) else { return };
    let state = app.state::<Arc<AppState>>();
    trim_menu(app, false);
    quick::web_views();
    *state.menu_cursor.lock().unwrap() = Some(cursor);
    place_menu(&w, &state, cursor);
    let _ = w.show();
    let _ = w.set_focus();
    // The page re-reads language, theme and the update offer every time it is shown.
    let _ = app.emit_to(MENU_LABEL, "menu-shown", ());
}

/// The menu page reports how big its card is (logical px, shadow frame included). The size changes when an update
/// entry appears; if that is reported while the menu is open (the offer was read after it was placed), it is placed again.
#[tauri::command]
fn set_menu_size(app: AppHandle, state: AppStateRef<'_>, width: u32, height: u32) {
    let (w, h) = (width.clamp(120, 600), height.clamp(60, 600));
    let (old_w, old_h) = (state.menu_width.swap(w, Ordering::Relaxed), state.menu_height.swap(h, Ordering::Relaxed));
    if (old_w, old_h) == (w, h) {
        return;
    }
    let cursor = *state.menu_cursor.lock().unwrap();
    if let (Some(cursor), Some(win)) = (cursor, app.get_webview_window(MENU_LABEL)) {
        if win.is_visible().unwrap_or(false) {
            place_menu(&win, &state, cursor);
        }
    }
}

/// What the menu page asks for every time it is shown.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MenuState {
    /// The panel is open and stays open (a pinned panel): the first entry then says "Hide" instead of "Show". An
    /// unpinned panel closes by itself the moment the menu takes the focus, so it never counts as open here.
    popup_open: bool,
}

#[tauri::command]
fn tray_menu_state(app: AppHandle, state: AppStateRef<'_>) -> MenuState {
    MenuState { popup_open: popup_visible(&app) && state.pinned.load(Ordering::Relaxed) }
}

/// The theme behind a "theme:<mode>" menu entry (anything else is not a theme choice).
fn theme_from_menu_id(id: &str) -> Option<&'static str> {
    match id {
        "theme:system" => Some("system"),
        "theme:dark" => Some("dark"),
        "theme:light" => Some("light"),
        _ => None,
    }
}

/// A menu entry was chosen: close the menu, then do it. Only the menu window may ask for this.
#[tauri::command]
fn tray_menu_action(app: AppHandle, window: WebviewWindow, id: String) {
    if window.label() != MENU_LABEL {
        return;
    }
    let _ = window.hide();
    match id.as_str() {
        "show" => show_popup(&app, None),
        // Only offered while a pinned panel is open.
        "hide" => {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.hide();
            }
        }
        "settings" => {
            show_popup(&app, None);
            let _ = app.emit("open-settings", ());
        }
        // "Why Is It Slow?": the popup opens on that page and starts measuring.
        "diagnose" => {
            show_popup(&app, None);
            let _ = app.emit("open-diagnose", ());
        }
        // "Update · vX": the popup opens on the update screen (version, notes, the Update button). Nothing is
        // installed by the click itself.
        "update" => {
            show_popup(&app, None);
            let _ = app.emit("open-update", ());
        }
        "quit" => app.exit(0),
        // The Theme entry's choices: the main window owns the settings (like for the mini gauge): it records the theme,
        // which puts it on every window.
        other if theme_from_menu_id(other).is_some() => {
            let _ = app.emit_to("main", "theme-chosen", theme_from_menu_id(other));
        }
        "hud" => {
            let state = app.state::<Arc<AppState>>();
            let on = {
                let mut cfg = state.hud.lock().unwrap();
                cfg.on = !cfg.on;
                cfg.on
            };
            apply_hud(&app, &state);
            // The main window owns the settings: it records the new state.
            let _ = app.emit_to("main", "hud-toggled", on);
        }
        _ => {}
    }
}

// ------------------------------------------------------------------ desktop mini gauge

fn hud_visible(app: &AppHandle) -> bool {
    app.get_webview_window(hud::LABEL).is_some_and(|w| w.is_visible().unwrap_or(false))
}

/// Settings from the main window (the only writer of the settings).
#[tauri::command]
fn set_hud(app: AppHandle, state: AppStateRef<'_>, config: hud::HudConfig) {
    *state.hud.lock().unwrap() = config.sanitized();
    apply_hud(&app, &state);
}

/// The gauge page asks for its settings when it loads.
#[tauri::command]
fn get_hud(state: AppStateRef<'_>) -> hud::HudConfig {
    state.hud.lock().unwrap().clone()
}

/// A click on the gauge: small, or open again. The main window owns the settings and records it.
#[tauri::command]
fn hud_switch(app: AppHandle, state: AppStateRef<'_>, compact: bool) {
    state.hud.lock().unwrap().compact = compact;
    apply_hud(&app, &state);
    let _ = app.emit_to("main", "hud-compact", compact);
}

/// The corner of the gauge that holds still when its size changes, (right, bottom): the page draws its card there, so
/// that the card does not jump while the window follows.
#[tauri::command]
fn hud_corner(window: WebviewWindow, state: AppStateRef<'_>) -> (bool, bool) {
    held_corner(&window, &state)
}

fn held_corner(w: &WebviewWindow, state: &AppState) -> (bool, bool) {
    let Some(mut here) = hud_place(w, state) else { return (false, false) };
    // a place from an older version's file knows no size, so no corner either: now it does
    if let (0, Ok(size)) = (here.w, w.outer_size()) {
        here = here.resized((size.width, size.height), &work_areas(w.app_handle()));
        if let Some(kept) = state.hud_pos.lock().unwrap().as_mut().filter(|k| k.w == 0) {
            *kept = here;
        }
    }
    (here.right, here.bottom)
}

/// Where the gauge is: the kept place while the window still stands there, else (it was never moved) worked out anew.
fn hud_place(w: &WebviewWindow, state: &AppState) -> Option<hud::Place> {
    let (Ok(at), Ok(size)) = (w.outer_position(), w.outer_size()) else { return None };
    let kept = *state.hud_pos.lock().unwrap();
    Some(match kept {
        Some(p) if (p.x, p.y) == (at.x, at.y) => p,
        _ => hud::Place::new(hud::Pos { x: at.x, y: at.y }, (size.width, size.height), &work_areas(w.app_handle())),
    })
}

/// The gauge page measures its card and reports it (logical pixels).
#[tauri::command]
fn set_hud_size(window: WebviewWindow, state: AppStateRef<'_>, width: f64, height: f64) {
    if window.label() != hud::LABEL || !(width > 0.0 && height > 0.0) {
        return;
    }
    let scale = window.scale_factor().unwrap_or(1.0);
    let want = PhysicalSize::new((width.ceil() * scale).round() as u32, (height.ceil() * scale).round() as u32);
    if window.inner_size().is_ok_and(|old| old == want) {
        return;
    }
    // Its corner holds still, and a gauge at the edge of the screen does not grow out of it.
    let Some(here) = hud_place(&window, &state) else { return };
    let there = here.resized((want.width, want.height), &work_areas(window.app_handle()));
    {
        // (kept before the window moves: its `Moved` then finds the place it knows, and does not take it for a drag)
        let mut kept = state.hud_pos.lock().unwrap();
        if kept.is_some_and(|k| (k.x, k.y) == (here.x, here.y)) {
            *kept = Some(there);
            state.hud_pos_dirty.store(true, Ordering::Relaxed);
        }
    }
    put_hud(&window, there);
}

/// Place and size in one step: done one after the other, the card stood in the wrong place for a moment.
fn put_hud(w: &WebviewWindow, to: hud::Place) {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOZORDER, SetWindowPos};
        let Ok(h) = w.hwnd() else { return };
        let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
        let _ = unsafe { SetWindowPos(HWND(h.0), None, to.x, to.y, to.w as i32, to.h as i32, flags) };
    }
    #[cfg(not(windows))]
    {
        let _ = w.set_size(PhysicalSize::new(to.w, to.h));
        let _ = w.set_position(PhysicalPosition::new(to.x, to.y));
    }
}

fn work_areas(app: &AppHandle) -> Vec<hud::Area> {
    let area = |m: &tauri::Monitor| {
        let wa = m.work_area();
        (wa.position.x, wa.position.y, wa.size.width, wa.size.height)
    };
    app.available_monitors().unwrap_or_default().iter().map(area).collect()
}

/// Show / hide the gauge for the current settings and full-screen state; push the settings to its page.
fn apply_hud(app: &AppHandle, state: &AppState) {
    let cfg = state.hud.lock().unwrap().clone();
    let Some(w) = app.get_webview_window(hud::LABEL) else { return };
    let shown = w.is_visible().unwrap_or(false);
    let tell_corner = || app.emit_to(hud::LABEL, "hud-corner", held_corner(&w, state));
    if shown {
        let _ = tell_corner();
    }
    let _ = app.emit_to(hud::LABEL, "hud-config", &cfg);
    let _ = w.set_ignore_cursor_events(cfg.locked);
    let want = cfg.on && !(cfg.hide_fullscreen && state.hud_fs_hidden.load(Ordering::Relaxed));
    if want && !shown {
        place_hud(app, state, &w);
        let _ = tell_corner();
        // Showing the gauge (its web view can take the keyboard focus) must not close the popup the switch was
        // clicked in: ignore the popup's blur for a moment and give it the focus back.
        let popup = app.get_webview_window("main").filter(|p| p.is_visible().unwrap_or(false));
        if popup.is_some() {
            state.blur_guard_until.store(now_ms() + HUD_FOCUS_GUARD_MS, Ordering::Relaxed);
        }
        let _ = w.show();
        if let Some(p) = popup {
            let _ = p.set_focus();
        }
    } else if !want && shown {
        let _ = w.hide();
    }
    // tao rewrites the extended style from its own flags on every change (click-through, show): put it back.
    make_tool_window(&w);
}

/// Each monitor's work area and scale (per mille), in a fixed order: changes when a monitor is added or removed, the
/// displays are extended / duplicated, or a resolution, scale or taskbar changes.
fn monitor_layout(app: &AppHandle) -> Vec<(i32, i32, u32, u32, u64)> {
    let mut v: Vec<(i32, i32, u32, u32, u64)> = app
        .available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|m| {
            let wa = m.work_area();
            (wa.position.x, wa.position.y, wa.size.width, wa.size.height, (m.scale_factor() * 1000.0).round() as u64)
        })
        .collect();
    v.sort_unstable();
    v
}

/// The screens are others than a moment ago, and the popup is open.
fn follow_screen(app: &AppHandle, state: &AppState) {
    let Some(w) = app.get_webview_window("main") else { return };
    let gone = || w.outer_position().is_ok_and(|p| !on_a_monitor(app, &p));
    if is_resizing(state) || (state.pinned.load(Ordering::Relaxed) && !gone()) {
        return;
    }
    position_popup(&w, state, None, size_is_fixed(state));
}

/// Where the user left it (if that spot is still on a monitor), else the top-right corner of the primary screen.
fn place_hud(app: &AppHandle, state: &AppState, w: &WebviewWindow) {
    let size = w.outer_size().map(|s| (s.width, s.height)).unwrap_or((200, 120));
    let areas = work_areas(app);
    // (the page may not have measured itself yet: the place is kept for the size the window has now, corner and all)
    let saved = {
        let mut kept = state.hud_pos.lock().unwrap();
        if let Some(p) = kept.as_mut().filter(|p| p.w != 0 && (p.w, p.h) != size) {
            *p = p.resized(size, &areas);
        }
        *kept
    };
    let pos = match saved.map(|p| p.pos()) {
        Some(p) if hud::on_screen(p, size, &areas) => p,
        _ => {
            let Ok(Some(mon)) = app.primary_monitor() else { return };
            let wa = mon.work_area();
            let margin = (16.0 * mon.scale_factor()).round() as i32;
            hud::default_pos((wa.position.x, wa.position.y, wa.size.width, wa.size.height), size, margin)
        }
    };
    let _ = w.set_position(PhysicalPosition::new(pos.x, pos.y));
}

/// The gauge is "always on top", yet once it was found under ordinary windows until it was switched off and on
/// (seen over a remote-desktop session). Windows can drop a window's topmost mark (a display or session change,
/// another program clearing it). Checked every few seconds while it is shown: if the mark is gone, or an ordinary
/// (not topmost) visible window lies above it and overlaps it, it is put back on top without taking the focus.
/// Topmost windows above it (menus, tooltips, other overlays) are left alone.
#[cfg(windows)]
fn keep_hud_on_top(w: &WebviewWindow) {
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindow, GetWindowLongPtrW, GetWindowRect, IsIconic, IsWindowVisible, SetWindowPos, GWL_EXSTYLE,
        GW_HWNDPREV, HWND_TOPMOST, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE,
        WS_EX_TOPMOST,
    };
    let Ok(h) = w.hwnd() else { return };
    let hwnd = HWND(h.0);
    let topmost = |h: HWND| unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) } & WS_EX_TOPMOST.0 as isize != 0;
    let covered = || -> bool {
        let mut me = RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut me) }.is_err() {
            return false;
        }
        let mut cur = unsafe { GetWindow(hwnd, GW_HWNDPREV) };
        let mut guard = 0;
        while let Ok(o) = cur {
            if o.is_invalid() || guard > 4096 {
                break;
            }
            guard += 1;
            let shown = unsafe { IsWindowVisible(o).as_bool() && !IsIconic(o).as_bool() };
            if shown && !topmost(o) {
                let mut r = RECT::default();
                if unsafe { GetWindowRect(o, &mut r) }.is_ok()
                    && r.left < me.right
                    && me.left < r.right
                    && r.top < me.bottom
                    && me.top < r.bottom
                {
                    let mut cloaked = 0u32;
                    let _ = unsafe { DwmGetWindowAttribute(o, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut _, 4) };
                    if cloaked == 0 {
                        return true;
                    }
                }
            }
            cur = unsafe { GetWindow(o, GW_HWNDPREV) };
        }
        false
    };
    if !topmost(hwnd) || covered() {
        // Asynchronous: this runs on the sampling thread and must not wait for the window's own thread.
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS;
        let _ = unsafe { SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags) };
    }
}

#[cfg(not(windows))]
fn keep_hud_on_top(_w: &WebviewWindow) {}

/// Keeps the gauge out of Alt+Tab (a tool window). It never takes focus either: `"focusable": false` in
/// tauri.conf.json, which tao keeps as WS_EX_NOACTIVATE; a bit set here directly would be lost on its next restyle.
fn make_tool_window(w: &WebviewWindow) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_TOOLWINDOW};
    if let Ok(h) = w.hwnd() {
        let hwnd = HWND(h.0 as *mut std::ffi::c_void);
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            if ex & WS_EX_TOOLWINDOW.0 as isize == 0 {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_TOOLWINDOW.0 as isize);
            }
        }
    }
}

// ------------------------------------------------------------------ global hotkey

fn hotkey() -> Shortcut {
    Shortcut::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyP)
}

/// Enable / disable the Ctrl+Alt+P shortcut. Returns whether it is registered afterwards
/// (false = another app already owns the combination).
#[tauri::command]
fn set_hotkey_enabled(app: AppHandle, enabled: bool) -> bool {
    let shortcuts = app.global_shortcut();
    let hk = hotkey();
    if enabled {
        if !shortcuts.is_registered(hk) {
            let _ = shortcuts.register(hk);
        }
    } else {
        let _ = shortcuts.unregister(hk);
    }
    shortcuts.is_registered(hk)
}

// ------------------------------------------------------------------ self-update
//
// app-shell's `update`: the periodic check only OFFERS an update (pill in the popup, entry in the tray menu, the update
// screen); the download starts when the user presses "Update" or, with "Install updates automatically" on, by itself in
// the background; the install replaces the exe and restarts the app quietly. What PulseTray says to it is in shell.rs.

/// The update on offer (None = up to date, or nothing asked yet): the popup, Settings and the tray menu read it.
#[tauri::command]
fn get_update_offer(state: AppStateRef<'_>) -> Option<updater::Offer> {
    state.update.offer()
}

/// idle / downloading / ready / installing / failed (+ error).
#[tauri::command]
fn get_update_phase(state: AppStateRef<'_>) -> updatestate::Phase {
    state.update.phase()
}

/// Right after an update the new version tells the user so (the app itself starts hidden in the tray): a Windows
/// notification. The UI hands over the text in its language. Works once and only for a start that came from an
/// update (`--updated <old version>`); returns whether it was shown.
#[tauri::command]
async fn announce_update(app: AppHandle, title: String, body: String) -> bool {
    if title.trim().is_empty() || body.trim().is_empty() {
        return false;
    }
    let state = app.state::<Arc<AppState>>().inner().clone();
    if state.update.updated_from.is_empty() || state.update_announced.swap(true, Ordering::SeqCst) {
        return false;
    }
    notify_from_ui(app, title, body).await
}

/// A Windows notification with a text the UI wrote; a click on it opens the popup. Returns whether it was shown.
async fn notify_from_ui(app: AppHandle, title: String, body: String) -> bool {
    let clip = |s: String, n: usize| s.trim().chars().take(n).collect::<String>();
    let (title, body) = (clip(title, 100), clip(body, 250));
    if title.is_empty() || body.is_empty() {
        return false;
    }
    let data_dir = app.path().app_data_dir().ok();
    let h = app.clone();
    let shown = tauri::async_runtime::spawn_blocking(move || {
        toast::Toaster::new(&toast::app_id(&h), data_dir).show(&title, &body, {
            let h = h.clone();
            move || open_from_toast(&h)
        })
    })
    .await;
    match shown {
        Ok(Ok(())) => true,
        Ok(Err(e)) => {
            eprintln!("[notification] {e}");
            false
        }
        Err(_) => false,
    }
}

// ------------------------------------------------------------------ tray tooltip

/// "1.5 KB/s" / "1,5 KB/sn" (format.ts `rate`).
fn fmt_rate(b: f64, lang: &str) -> String {
    const U: [&str; 4] = ["B", "KB", "MB", "GB"];
    let (mut v, mut i) = (b, 0);
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    let n = if i == 0 { format!("{v:.0}") } else { format!("{v:.1}") };
    if lang == "tr" { format!("{} {}/sn", n.replace('.', ","), U[i]) } else { format!("{n} {}/s", U[i]) }
}

/// A whole-number percentage the way the language writes it: "41%" in English, "%41" in Turkish (format.ts `percent`).
fn fmt_percent(v: f64, lang: &str) -> String {
    if lang == "tr" { format!("%{v:.0}") } else { format!("{v:.0}%") }
}

/// The readings stand in the icon's text only while the pointer is on it. Whatever lists the tray's icons (Windows'
/// settings, another taskbar, a screen reader) takes that text for the program's name.
fn hover_tray(app: &AppHandle, on: bool) {
    let state = app.state::<Arc<AppState>>();
    state.tray_hover.store(on, Ordering::SeqCst);
    let tip = if on { state.tray_tip.lock().unwrap().clone() } else { String::new() };
    taskbar::tip(if tip.is_empty() { "PulseTray" } else { &tip });
}

/// The tray icon's tooltip, in the app's language (the words of the popup's tiles: "İşlemci", "Pil").
fn tooltip(m: &Metrics, lang: &str) -> String {
    let tr = lang == "tr";
    let mem = if m.mem_total > 0 { m.mem_used as f64 / m.mem_total as f64 * 100.0 } else { 0.0 };
    let mut s = format!(
        "PulseTray\n{} {}  RAM {}\n↓ {}  ↑ {}",
        if tr { "İşlemci" } else { "CPU" },
        fmt_percent(m.cpu_usage as f64, lang),
        fmt_percent(mem, lang),
        fmt_rate(m.net_down, lang),
        fmt_rate(m.net_up, lang)
    );
    if m.battery.present {
        s.push_str(&format!("\n{} {}", if tr { "Pil" } else { "Battery" }, fmt_percent(m.battery.percent as f64, lang)));
    }
    s
}

/// The tooltip's line for a temperature in the tray icon (the square alone doesn't say it is °C, not %).
fn tray_temp_line(mode: trayicon::Mode, m: &Metrics, lang: &str) -> Option<String> {
    let tr = lang == "tr";
    let (what, v) = match mode {
        trayicon::Mode::CpuTemp => (if tr { "İşlemci" } else { "CPU" }, tray_value(mode, m)?),
        trayicon::Mode::GpuTemp => (if tr { "Ekran kartı" } else { "GPU" }, tray_value(mode, m)?),
        _ => return None,
    };
    Some(format!("{what} {} °C", v.round() as i64))
}

/// The reading behind the tray icon's number in `mode` (None: the logo, or no value yet, e.g. no GPU, or no
/// temperature sensor); it is smoothed (trayicon::Smoother) before it is drawn.
fn tray_value(mode: trayicon::Mode, m: &Metrics) -> Option<f64> {
    // The GPU with the most dedicated memory, like the GPU tile (the dGPU over the iGPU).
    let gpu = || m.gpus.iter().max_by_key(|g| g.vram_total);
    let v = match mode {
        trayicon::Mode::Logo => return None,
        trayicon::Mode::Cpu => (m.cpu_cores > 0).then_some(m.cpu_usage as f64)?,
        trayicon::Mode::Ram => (m.mem_total > 0).then(|| m.mem_used as f64 / m.mem_total as f64 * 100.0)?,
        trayicon::Mode::Gpu => gpu().map(|g| g.usage as f64)?,
        // Temperatures as the tiles show them: measured, or nothing (the logo).
        trayicon::Mode::CpuTemp => return m.cpu_temp_c.filter(|t| t.is_finite() && *t > 0.0).map(|t| t as f64),
        trayicon::Mode::GpuTemp => return gpu()?.sensors.temp_c.filter(|t| t.is_finite() && *t > 0.0).map(|t| t as f64),
    };
    Some(v.clamp(0.0, 100.0))
}

/// The temperature alert's threshold for the part the tray icon shows (its square turns amber and red towards it).
fn tray_alert_at(mode: trayicon::Mode, alerts: &alerts::AlertConfig) -> u32 {
    match mode {
        trayicon::Mode::GpuTemp => alerts.gpu_temp as u32,
        _ => alerts::CPU_TEMP as u32,
    }
}

// ------------------------------------------------------------------ app

/// Puts the calling thread ahead of ordinary programs (Task Manager does the same with its whole process).
fn raise_thread() {
    #[cfg(windows)]
    {
        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Sensor Support's SMU helper (`--sensor-smu`, smuhelper.rs): a copy of PulseTray that runs as SYSTEM, reads the
    // CPU's PM table and never returns; nothing of the app below runs in it.
    if let Some(code) = smuhelper::from_env() {
        std::process::exit(code);
    }
    // Command line (`--cli`, cli.rs): answers and exits before anything else. No unattended install, no hand-over to
    // a running PulseTray, no update probation, no Tauri, no window: it only reads the system's numbers.
    if let Some(code) = cli::from_env() {
        std::process::exit(code);
    }
    // The step with administrator rights behind "Give Permission for Good" (`--allow-fps`, fpsaccess.rs): adds the account to a group
    // of Windows and ends.
    if let Some(code) = fpsaccess::from_env() {
        std::process::exit(code);
    }
    // Unattended install: an exe named "...Katılımsız..." installs itself for this user and starts the installed copy; `--kaldir`
    // removes the installed copy. Before everything else: the update probation and the single instance must not
    // count or catch these short-lived processes.
    if let Some(code) = tektik::handle() {
        std::process::exit(code);
    }
    start::begin();
    admin::prepare();
    start::wait_for_previous_instance();
    settle::wait_for_its_web_views();
    let context = tauri::generate_context!();
    // The first starts after an update are on probation: a new version that keeps dying is rolled back.
    if updater::startup_guard(&context.config().identifier) {
        return;
    }

    quick::begin();

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_popup(app, None);
        }))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if shortcut == &hotkey() && event.state() == ShortcutState::Pressed {
                        toggle_popup(app, None, Instant::now());
                    }
                })
                .build(),
        )
        .invoke_handler(tauri::generate_handler![
            get_metrics,
            get_history,
            get_hardware,
            top_apps_at,
            long_history,
            long_history_apps,
            set_long_history,
            clear_long_history,
            apps_watch,
            app_detail,
            connections_list,
            file_users,
            file_users_stop,
            file_users_copied,
            file_users_choose,
            file_users_show,
            battery_history,
            diagnose,
            diagnose_stop,
            diagnose_done,
            open_windows_page,
            data_usage_days,
            data_usage_apps,
            set_csv_log,
            open_csv_folder,
            set_alerts,
            set_popup_width,
            set_popup_height,
            popup_settled,
            set_custom_size,
            start_resize,
            start_move,
            set_features,
            set_ping_targets,
            ping_start,
            ping_stop,
            set_ping_continuous,
            get_ping_state,
            resize_popup,
            fit_update_view,
            leave_update_view,
            set_auto_update,
            set_auto_check,
            get_notice,
            open_site,
            open_location_settings,
            set_pinned,
            set_hotkey_enabled,
            set_language,
            autostart_get,
            autostart_set,
            update::check_update_now,
            get_update_offer,
            get_update_phase,
            update::start_update,
            update::cancel_update,
            update::decline_update,
            announce_update,
            hide_popup,
            quit_app,
            set_menu_size,
            tray_menu_action,
            tray_menu_state,
            app_infos,
            reveal_app,
            end_app,
            proc_control_info,
            set_proc_priority,
            set_proc_affinity,
            admin_rights,
            restart_as_admin,
            fps_access,
            allow_fps,
            set_tray_icon,
            set_hud,
            get_hud,
            hud_switch,
            hud_corner,
            set_hud_size,
            set_sensors,
            sensors_state,
            sensors_install,
            sensors_remove
        ])
        .setup(|app| {
            // An old GitHub download still named "PulseTray-1.0.25-portable.exe" (Windows lists startup apps by that name):
            // it becomes PulseTray.exe once and restarts from there; the start-at-login entry follows (settle.rs).
            #[cfg(windows)]
            if let Some(exe) = settle::settle_at_start(&app.config().identifier) {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                const DETACHED_PROCESS: u32 = 0x0000_0008;
                let args: Vec<String> = std::env::args().skip(1).collect();
                let spawned = std::process::Command::new(&exe)
                    .args(settle::restart_args(&args, std::process::id()))
                    .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS)
                    .spawn();
                if spawned.is_ok() {
                    std::process::exit(0);
                }
            }
            let dir = app.path().app_data_dir().unwrap_or_else(|_| std::env::temp_dir().join("PulseTray"));
            if let Err(e) = admin::let_ordinary_starts_in(&app.config().identifier) {
                app_kit::log::tagged(&dir, "admin", &format!("an ordinary start may run next to this one: {e}"));
            }
            let state = Arc::new(AppState {
                latest: Mutex::new(Metrics::default()),
                hardware: Mutex::new(None),
                last_blur_hide: AtomicU64::new(0),
                opened_at: AtomicU64::new(0),
                seen_at: AtomicU64::new(0),
                opened_pressed: AtomicBool::new(false),
                opening: Mutex::new(None),
                revealing: AtomicU64::new(0),
                blur_guard_until: AtomicU64::new(0),
                popup_width: AtomicU32::new(DEFAULT_W),
                popup_height: AtomicU32::new(DEFAULT_H),
                auto_update: AtomicBool::new(true),
                auto_check: AtomicBool::new(true),
                lang: Mutex::new("en".into()),
                notice: Mutex::new(None),
                // (`--updated <old version>`: this start comes from an update, the notification is still to be shown)
                update: update::Updates::restore(&dir, &dir),
                update_announced: AtomicBool::new(false),
                said: Default::default(),
                dir,
                app: OnceLock::from(app.handle().clone()),
                pinned: AtomicBool::new(false),
                custom_size: AtomicBool::new(false),
                refit_height: AtomicBool::new(false),
                update_view_saved: Mutex::new(None),
                resizing_since: AtomicU64::new(0),
                pinned_pos: Mutex::new(None),
                auto_pos: Mutex::new(None),
                anchor: Mutex::new(None),
                anchor_area: Mutex::new(None),
                foreign_bar: AtomicBool::new(false),
                trimmed: AtomicBool::new(false),
                warm_until: AtomicU64::new(0),
                tray_tip: Mutex::default(),
                place_turn: AtomicU64::new(0),
                tray_hover: AtomicBool::new(false),
                features: Mutex::new(Features::default()),
                ping_targets: Mutex::new(vec![ping::GATEWAY.into(), "1.1.1.1".into(), "8.8.8.8".into()]),
                ping: Mutex::new(PingState::default()),
                ui_ready: AtomicBool::new(false),
                menu_width: AtomicU32::new(MENU_DEFAULT_W),
                menu_height: AtomicU32::new(MENU_DEFAULT_H),
                menu_cursor: Mutex::new(None),
                menu_trimmed: AtomicBool::new(false),
                history: Mutex::new(History::default()),
                long: Mutex::new(longhist::LongHistory::new(app.path().app_data_dir().ok().as_deref())),
                apps_open: AtomicBool::new(false),
                tray_mode: AtomicU8::new(trayicon::Mode::Logo.as_u8()),
                hud: Mutex::new(hud::HudConfig::default()),
                hud_fs_hidden: AtomicBool::new(false),
                hud_pos: Mutex::new(hud::load_pos(app.path().app_data_dir().ok().as_deref())),
                hud_pos_dirty: AtomicBool::new(false),
                alerts: Mutex::new(alerts::AlertConfig::default()),
                battery_report: Mutex::new(None),
                data_fill: AtomicBool::new(false),
                csv_log: Mutex::new(csvlog::Config::default()),
                // one session name per app identifier: a test build must not stop the installed copy's
                fps: Mutex::new(fps::FpsMeter::new(format!("PulseTray FPS ({})", app.config().identifier))),
            });
            app_shell::manage(app.handle(), &state);

            // The windows are created only now (`"create": false` in tauri.conf.json): a page that loads before the
            // state above is managed would have its start-up commands (popup width, pinned, features...) rejected.
            for cfg in app.config().app.windows.clone() {
                if let Err(e) = admin::with_patience(Duration::from_secs(8), || app_shell::window::make(app.handle(), &cfg)) {
                    // better an ordinary PulseTray than none
                    let exe = std::env::current_exe().ok().filter(|_| admin::rights() == admin::Rights::Admin);
                    let args = settle::restart_args(&[], std::process::id());
                    if exe.is_some_and(|exe| admin::start_ordinary(&exe, &args).is_ok()) {
                        std::process::exit(0);
                    }
                    return Err(e.into());
                }
            }

            // Ctrl+Alt+P. If another app owns it the registration just fails; Settings shows that.
            let _ = app.global_shortcut().register(hotkey());

            // Popup window events.
            let window = app.get_webview_window("main").expect("main window");
            {
                let w = window.clone();
                let st = state.clone();
                window.on_window_event(move |e| match e {
                    // Hide when it loses focus (unless pinned).
                    WindowEvent::Focused(false) => {
                        if st.pinned.load(Ordering::Relaxed) || is_resizing(&st) {
                            return;
                        }
                        // The desktop gauge was just shown from the popup's own Settings: that moves the focus, the
                        // user did not click elsewhere.
                        if now_ms() < st.blur_guard_until.load(Ordering::Relaxed) {
                            return;
                        }
                        if w.is_visible().unwrap_or(false) && !opening(w.app_handle(), &st) {
                            st.last_blur_hide.store(now_ms(), Ordering::Relaxed);
                            let _ = w.hide();
                        }
                    }
                    // Alt+F4 / a close request must only hide the popup: it is the app's only window,
                    // and closing it would quit the app together with its tray icon.
                    WindowEvent::CloseRequested { api, .. } => {
                        api.prevent_close();
                        let _ = w.hide();
                    }
                    // Remember where a pinned popup was dragged to.
                    WindowEvent::Moved(pos) => {
                        if st.pinned.load(Ordering::Relaxed) && w.is_visible().unwrap_or(false) {
                            *st.pinned_pos.lock().unwrap() = Some(*pos);
                        }
                    }
                    _ => {}
                });
            }

            // Desktop mini gauge: a tool window that never takes focus; remembers where it was dragged to.
            if let Some(hud_window) = app.get_webview_window(hud::LABEL) {
                make_tool_window(&hud_window);
                let st = state.clone();
                let app_handle = app.handle().clone();
                let w = hud_window.clone();
                hud_window.on_window_event(move |e| match e {
                    WindowEvent::Moved(pos) => {
                        let known = st.hud_pos.lock().unwrap().is_some_and(|p| (p.x, p.y) == (pos.x, pos.y));
                        if !known && w.is_visible().unwrap_or(false) {
                            let Some(place) = hud_place(&w, &st) else { return };
                            let before = st.hud_pos.lock().unwrap().replace(place);
                            st.hud_pos_dirty.store(true, Ordering::Relaxed);
                            // the page draws at the corner that holds still
                            if before.is_none_or(|b| (b.right, b.bottom) != (place.right, place.bottom)) {
                                let _ = w.emit_to(hud::LABEL, "hud-corner", (place.right, place.bottom));
                            }
                        }
                    }
                    // Alt+F4 on the gauge switches it off (the main window records that).
                    WindowEvent::CloseRequested { api, .. } => {
                        api.prevent_close();
                        st.hud.lock().unwrap().on = false;
                        let _ = w.hide();
                        let _ = app_handle.emit_to("main", "hud-toggled", false);
                    }
                    _ => {}
                });
            }
            // The main page sends the gauge settings as soon as it loads, and it can load while the later windows
            // are still being built (creating a web view pumps messages, so its `set_hud` runs in between): the
            // settings were stored but there was no gauge window to show yet, and it only appeared after a switch
            // off/on. Apply them now that every window exists.
            apply_hud(app.handle(), &state);

            // Right-click menu window: closes when it loses focus, like any menu.
            let menu_window = app.get_webview_window(MENU_LABEL).expect("menu window");
            {
                let w = menu_window.clone();
                menu_window.on_window_event(move |e| match e {
                    WindowEvent::Focused(false) => {
                        let _ = w.hide();
                    }
                    WindowEvent::CloseRequested { api, .. } => {
                        api.prevent_close();
                        let _ = w.hide();
                    }
                    _ => {}
                });
            }

            // Tray icon: left click = the popup, right click = the menu window.
            let tray = TrayIconBuilder::with_id("main")
                .icon(app.default_window_icon().expect("app icon").clone())
                .tooltip("PulseTray")
                // (only if `taskbar` below could not take the icon over)
                .on_tray_icon_event(|tray, event| {
                    let (mouse, at) = match event {
                        TrayIconEvent::Click { button, button_state: MouseButtonState::Up, position, .. } => match button {
                            MouseButton::Left => (Mouse::Left, position),
                            MouseButton::Right => (Mouse::Right, position),
                            _ => return,
                        },
                        TrayIconEvent::Enter { position, .. } | TrayIconEvent::Move { position, .. } => (Mouse::Over, position),
                        _ => return,
                    };
                    icon_event(tray.app_handle(), taskbar::Event { mouse, when: Instant::now(), at: Some((at.x, at.y)) });
                })
                .build(app)?;
            let logo_px = app.default_window_icon().map(|i| (i.rgba().to_vec(), i.width())).unwrap_or_default();
            taskbar::take_over(app.handle(), &tray, logo_px, "PulseTray", icon_event)?;

            let handle = app.handle().clone();
            let logo = app.default_window_icon().map(|i| i.clone().to_owned());

            // A manual launch shows the panel once so a first-time user sees something happen; an
            // autostart launch (--minimized) and an update restart stay quietly in the tray.
            if !std::env::args().any(|a| a == "--minimized") {
                let handle = handle.clone();
                let state = state.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(900));
                    // Wait (at most 5 s) until the UI has reported its width, so the popup opens at the right size.
                    let waited = Instant::now();
                    while !state.ui_ready.load(Ordering::Relaxed) && waited.elapsed() < Duration::from_secs(5) {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    show_popup(&handle, None);
                });
            }

            // Static hardware facts (WMI is slow, so off the sampler thread).
            {
                let handle = handle.clone();
                let state = state.clone();
                std::thread::spawn(move || {
                    let hw = hardware::load();
                    *state.hardware.lock().unwrap() = Some(hw.clone());
                    let _ = handle.emit("hardware", &hw);
                });
            }

            let data_dir = app.path().app_data_dir().ok();
            // Sensor support: the password of PulseTray's own LibreHardwareMonitor (if it has one) and the hooks
            // the sensor thread uses (nothing runs until the setting switches it on).
            lhmsetup::init(data_dir.clone());
            // A package an earlier run left in %TEMP% (quit while it was waiting or downloading) goes now.
            std::thread::spawn(updater::remove_stale_download);
            // What the last update left behind (the previous version) is kept until this one has run for a minute.
            start::confirm_after_a_minute();
            update::spawn_loop(&handle);
            spawn_ping_thread(handle.clone(), state.clone());

            // Sampler loop: every second while the popup is visible, every 2 s otherwise (the charts' history
            // keeps going in the tray; the expensive parts, like the process list, only run on screen).
            let hud_dir = data_dir.clone();
            let alert_dir = data_dir.clone();
            // At 100 % CPU a tick must not queue behind the busy programs: it needs some 15 ms a second. The event loop too,
            // which every tick asks things (is the popup open, the tray icon).
            raise_thread();
            std::thread::spawn(move || {
                raise_thread();
                let mut sampler = Sampler::new(data_dir);
                let mut alert_engine = alerts::Engine::new(alert_dir.clone());
                alert_engine.has_window = Some(diagnose::has_window);
                let mut toaster = toast::Toaster::new(&toast::app_id(&handle), alert_dir);
                // Alerts that came up while a game / full-screen video was in front: sent when it is gone.
                let mut held: Vec<alerts::Alert> = Vec::new();
                // `Instant` counts from boot on Windows: right after a fast start "now minus a minute" does not exist.
                let long_ago = Instant::now().checked_sub(Duration::from_secs(60)).unwrap_or_else(Instant::now);
                let (mut last_tip, mut last_tip_text) = (long_ago, String::new());
                // When the popup was last seen hidden, to let the web view give memory back after a quiet spell.
                let mut hidden_since: Option<Instant> = None;
                let mut menu_hidden_since: Option<Instant> = None;
                // What the tray icon shows now: mode and number (None = the logo).
                let mut drawn: (trayicon::Mode, Option<u32>, u32) = (trayicon::Mode::Logo, None, 0);
                // Calms the per-reading jitter of that number (a light moving average), and when the last reading was.
                let mut tray_smooth = trayicon::Smoother::new();
                // Documents\PulseTray Logs, looked up again whenever a file is opened
                let mut csv = csvlog::Logger::new(None);
                let mut last_tick: Option<Instant> = None;
                let mut loops: u64 = 0;
                // The screens as the mini gauge last saw them (see `monitor_layout`).
                let mut hud_layout: Option<Vec<(i32, i32, u32, u32, u64)>> = None;
                let mut popup_layout = None;
                std::thread::sleep(Duration::from_millis(500));
                loop {
                    loops += 1;
                    // The interval counts from here: a slow measurement (a busy PC) must not stretch the tick, or the
                    // charts get a gap (2 s while hidden + a few seconds of measuring broke the line).
                    let tick_start = Instant::now();
                    let visible = popup_visible(&handle);
                    // Mini gauge: hide it while a full-screen app (game, video, presentation) is in front.
                    let hud_cfg = state.hud.lock().unwrap().clone();
                    if hud_cfg.on && hud_cfg.hide_fullscreen {
                        if loops % 2 == 0 {
                            let fs = fullscreen::is_fullscreen_app();
                            if state.hud_fs_hidden.swap(fs, Ordering::Relaxed) != fs {
                                apply_hud(&handle, &state);
                            }
                        }
                    } else if state.hud_fs_hidden.swap(false, Ordering::Relaxed) {
                        apply_hud(&handle, &state);
                    }
                    // Safety net: switched on, no full-screen app in front, yet not on screen — show it.
                    if hud_cfg.on && !state.hud_fs_hidden.load(Ordering::Relaxed) && !hud_visible(&handle) {
                        apply_hud(&handle, &state);
                    }
                    let hud_shown = hud_cfg.on && hud_visible(&handle);
                    // Safety net: shown, but pushed under ordinary windows (the topmost mark lost) — back on top.
                    if hud_shown && loops.is_multiple_of(3) {
                        if let Some(w) = handle.get_webview_window(hud::LABEL) {
                            keep_hud_on_top(&w);
                            // The screens changed (a monitor added or removed, "Extend" / "Duplicate", resolution or
                            // scale): place the gauge again, so it never stays off screen or half outside a work area.
                            let layout = monitor_layout(&handle);
                            if hud_layout.as_ref().is_some_and(|l| *l != layout) {
                                place_hud(&handle, &state, &w);
                            }
                            hud_layout = Some(layout);
                        }
                    } else if !hud_shown {
                        hud_layout = None;
                    }
                    // The same for an open popup: it goes to the tray's corner of the screen as it is now. A pinned one
                    // stays where the user left it, as long as that is on a screen.
                    if visible {
                        let layout = monitor_layout(&handle);
                        if popup_layout.as_ref().is_some_and(|l| *l != layout) {
                            follow_screen(&handle, &state);
                        }
                        popup_layout = Some(layout);
                    } else {
                        popup_layout = None;
                    }
                    if state.hud_pos_dirty.swap(false, Ordering::Relaxed) {
                        if let Some(pos) = *state.hud_pos.lock().unwrap() {
                            hud::save_pos(hud_dir.as_ref(), pos);
                        }
                    }
                    // The pointer was on the tray icon a moment ago: the web views stay awake for the click that may
                    // follow, and the quiet spell before the next trim starts over.
                    let warmed = warm(&state);
                    if visible {
                        hidden_since = None;
                        // Normally show_popup has done this already; this also repairs the (tiny) race with a trim.
                        trim_webview(&handle, false);
                    } else if warmed {
                        hidden_since = Some(Instant::now());
                    } else if hidden_since.get_or_insert_with(Instant::now).elapsed() >= TRIM_AFTER && !popup_visible(&handle) {
                        trim_webview(&handle, true);
                    }
                    if menu_visible(&handle) {
                        menu_hidden_since = None;
                        trim_menu(&handle, false);
                    } else if warmed {
                        menu_hidden_since = Some(Instant::now());
                    } else if menu_hidden_since.get_or_insert_with(Instant::now).elapsed() >= TRIM_AFTER
                        && !menu_visible(&handle)
                    {
                        trim_menu(&handle, true);
                    }
                    let mut features = *state.features.lock().unwrap();
                    let tray_mode = trayicon::Mode::from_u8(state.tray_mode.load(Ordering::Relaxed));
                    // A GPU number in the tray (or on the mini gauge: load or VRAM) needs the GPU counters even when the
                    // GPU tile is off.
                    features.gpu |= matches!(tray_mode, trayicon::Mode::Gpu | trayicon::Mode::GpuTemp)
                        || (hud_shown && (hud_cfg.shows("gpu") || hud_cfg.shows("vram")));
                    let alert_cfg = state.alerts.lock().unwrap().clone();
                    features.alerts = alert_cfg.any();
                    // The CSV log has columns for the GPUs and what limits the CPU: read them in the tray too.
                    let log_cfg = *state.csv_log.lock().unwrap();
                    features.log = log_cfg.on;
                    features.all_apps = visible && state.apps_open.load(Ordering::Relaxed);
                    // the Apps page has a GPU column
                    features.gpu |= log_cfg.on || features.all_apps;
                    features.history = state.long.lock().unwrap().wanted();
                    // The temperature alert needs the GPU sensors in the background too.
                    features.gpu |= alert_cfg.temp;
                    // Sensor support (LibreHardwareMonitor) is asked more often while the popup shows its values.
                    lhm::set_foreground(visible);
                    let mut m = sampler.sample(visible, features);
                    // Drive temperatures Windows does not give, from sensor support (matched to the drives by model).
                    if !m.sensors.sensors.drives.is_empty() {
                        let drives: Vec<(u32, String)> = state
                            .hardware
                            .lock()
                            .unwrap()
                            .as_ref()
                            .map(|h| h.drives.iter().filter_map(|d| Some((d.index?, d.model.clone()))).collect())
                            .unwrap_or_default();
                        metrics::fill_drive_temps(&mut m.disk_health, &drives, &m.sensors.sensors.drives);
                    }
                    // FPS on the mini gauge: the trace session runs only while the gauge shows it.
                    {
                        let want_fps = hud_shown && hud_cfg.shows("fps");
                        let mut meter = state.fps.lock().unwrap();
                        meter.set_running(want_fps);
                        if want_fps {
                            m.fps = Some(meter.read());
                        }
                    }
                    if hud_shown && hud_cfg.shows("disk") {
                        m.sys_drive = metrics::system_drive_space();
                    }
                    if alert_cfg.any() {
                        let drives = state.hardware.lock().unwrap().as_ref().map(|h| h.drives.clone()).unwrap_or_default();
                        held.extend(alert_engine.check(&alert_cfg, &m, &drives, Instant::now()));
                        // Not over a game or a full-screen video: kept until it is gone (Windows would bury them anyway).
                        if !held.is_empty() && !fullscreen::is_fullscreen_app() {
                            for a in held.drain(..) {
                                let h = handle.clone();
                                let _ = toaster.show(&a.title, &a.body, move || open_from_toast(&h));
                            }
                        }
                    } else {
                        held.clear();
                    }
                    let dt = last_tick.map_or(0.0, |t| tick_start.duration_since(t).as_secs_f64());
                    last_tick = Some(tick_start);
                    let want = (
                        tray_mode,
                        tray_smooth.push(tray_mode, tray_value(tray_mode, &m), dt),
                        tray_alert_at(tray_mode, &alert_cfg),
                    );
                    if want != drawn {
                        let icon = match want {
                            (mode, Some(v), alert_at) if mode != trayicon::Mode::Logo => {
                                let size = trayicon::icon_size();
                                let bg = trayicon::square_color(mode, v, alert_at);
                                trayicon::render(mode, v, size, bg).map(|px| tauri::image::Image::new_owned(px, size, size))
                            }
                            _ => logo.clone(),
                        };
                        if let Some(icon) = icon {
                            taskbar::picture(icon.rgba().to_vec(), icon.width());
                        }
                        drawn = want;
                    }
                    // Leaving the icon is not always reported (a touch, a pointer that jumped away).
                    if state.tray_hover.load(Ordering::SeqCst) && !taskbar::pointer_on_it() {
                        hover_tray(&handle, false);
                    }
                    // The tooltip only needs to be roughly current: refresh it every ~5 s, and only on change.
                    if last_tip.elapsed() >= Duration::from_secs(5) {
                        // (a language switch changes the text, so it shows at the next refresh)
                        let lang = state.lang.lock().unwrap().clone();
                        let mut tip = tooltip(&m, &lang);
                        if let Some(t) = tray_temp_line(tray_mode, &m, &lang) {
                            tip.push('\n');
                            tip.push_str(&t);
                        }
                        if tip != last_tip_text {
                            *state.tray_tip.lock().unwrap() = tip.clone();
                            if state.tray_hover.load(Ordering::SeqCst) {
                                taskbar::tip(&tip);
                            }
                            last_tip_text = tip;
                        }
                        last_tip = Instant::now();
                    }
                    if log_cfg.on || csv.is_open() {
                        let (date, time) = csvlog::local_now();
                        csv.tick(log_cfg, &m, &state.lang.lock().unwrap(), &date, &time, Instant::now());
                    }
                    state.history.lock().unwrap().push(&m);
                    state.long.lock().unwrap().push(&m);
                    if let Some(all) = m.all_apps.take() {
                        let _ = handle.emit("apps-all", &all);
                    }
                    if visible {
                        let _ = handle.emit("metrics", &m);
                    } else if hud_shown {
                        // Only the gauge: the hidden popup page doesn't need to redraw its charts.
                        let _ = handle.emit_to(hud::LABEL, "metrics", &m);
                    }
                    *state.latest.lock().unwrap() = m;

                    // Slower tick while hidden, but wake as soon as the popup opens so it fills in quickly.
                    // The mini gauge keeps the 1 s pace (without the popup's costly extras like the process list).
                    let interval = Duration::from_millis(if visible || hud_shown { 1000 } else { 2000 });
                    while tick_start.elapsed() < interval {
                        std::thread::sleep(Duration::from_millis(150));
                        if popup_visible(&handle) != visible {
                            break;
                        }
                    }
                }
            });
            Ok(())
        })
        .build(context)
        .expect("error while running PulseTray");

    // The last send happens when the app quits (tray menu, Settings, update restart): at most 2 s of waiting.
    app.run(|handle, event| {
        if let tauri::RunEvent::Exit = event {
            // An ETW session outlives the process that started it: stop the FPS one first.
            if let Some(state) = handle.try_state::<Arc<AppState>>() {
                state.fps.lock().unwrap().close();
                state.long.lock().unwrap().flush();
            }
            // The next PulseTray takes over after an update; otherwise nothing reads the sensors any more.
            if !start::exiting_for_update() {
                lhmsetup::stop_sensors();
            }
            start::confirm_on_exit();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_on_another_programs_taskbar_counts_where_the_pointer_is() {
        let icon = Some([2214, 1393, 2246, 1425]);
        assert_eq!(click_anchor(icon, Some((2225.0, 1410.0)), false), Some((2230.0, 1409.0)), "over Windows' own icon: its middle");
        assert_eq!(click_anchor(icon, Some((900.0, 30.0)), false), Some((900.0, 30.0)), "a bar at the top");
        assert_eq!(click_anchor(icon, Some((900.0, 30.0)), true), Some((2230.0, 1409.0)), "with the keyboard the pointer is anywhere");
        assert_eq!(click_anchor(None, Some((900.0, 1400.0)), false), Some((900.0, 1400.0)));
        assert_eq!(click_anchor(icon, None, false), Some((2230.0, 1409.0)), "Windows did not say where the pointer is");
        assert_eq!(click_anchor(None, None, false), None, "then the usual corner");
        assert_eq!((over_icon(icon, Some((2225.0, 1410.0))), over_icon(icon, Some((900.0, 30.0))), over_icon(None, Some((1.0, 1.0)))), (Some(true), Some(false), None));
    }

    #[test]
    fn a_place_where_no_taskbar_is_is_not_believed() {
        let screen = [0.0, 0.0, 2880.0, 1800.0];
        let below = [0.0, 0.0, 2880.0, 1716.0];
        assert!(in_the_bar((2300.0, 1760.0), screen, below, 1.75), "the usual one");
        assert!(!in_the_bar((2870.0, 20.0), screen, below, 1.75), "a hidden taskbar at the top, another program's at the bottom");
        assert!(!in_the_bar((2300.0, 1820.0), screen, below, 1.75), "below the screen");
        assert!(in_the_bar((900.0, 20.0), screen, [0.0, 60.0, 2880.0, 1800.0], 1.75), "a taskbar at the top");
        assert!(in_the_bar((30.0, 1500.0), screen, [70.0, 0.0, 2880.0, 1800.0], 1.75), "at the left");
        // it hides by itself: only the lower edge
        assert!(in_the_bar((2300.0, 1780.0), screen, screen, 1.75));
        assert!(!in_the_bar((2300.0, 20.0), screen, screen, 1.75));
        // a screen left of the primary one
        assert!(in_the_bar((-500.0, 1060.0), [-1920.0, 0.0, 0.0, 1080.0], [-1920.0, 0.0, 0.0, 1040.0], 1.0));
    }

    #[test]
    fn a_second_click_does_not_close_what_the_first_one_opened() {
        use Toggle::*;
        const LONG_AGO: u64 = 60_000;
        assert_eq!(toggle_for(false, LONG_AGO, LONG_AGO, 500), Open);
        assert_eq!(toggle_for(true, 120, LONG_AGO, 500), Nothing, "a double click");
        assert_eq!(toggle_for(true, 499, LONG_AGO, 500), Nothing, "an impatient hand");
        assert_eq!(toggle_for(true, 500, LONG_AGO, 500), Close);
        assert_eq!(toggle_for(true, LONG_AGO, LONG_AGO, 500), Close);
        assert_eq!(toggle_for(false, LONG_AGO, 100, 500), Nothing, "the press took the focus and closed it already");
        assert_eq!(toggle_for(false, 700, 300, 500), Open);
        assert_eq!(toggle_for(true, 0, LONG_AGO, 500), Nothing, "still opening, however long that takes");
    }

    /// `taskbar` stands on tray-icon's own message and its counting.
    #[test]
    fn tray_icon_is_the_version_that_was_looked_at() {
        let lock = include_str!("../Cargo.lock").replace('\r', "");
        assert!(lock.contains("name = \"tray-icon\"\nversion = \"0.27.0\""), "look at WM_USER_TRAYICON in the new one, then change this line");
        let src = include_str!("lib.rs");
        for waits in [["tray.", "set_icon("], ["tray.", "set_tooltip("], ["t.", "rect()"]] {
            assert!(!src.contains(&waits.concat()), "{waits:?} waits for the taskbar on the main thread");
        }
    }

    #[test]
    fn a_window_stands_where_it_was_put() {
        let put = (1862, 630, 736, 744);
        assert!(stands(put, put) && stands((1861, 632, 735, 744), put));
        assert!(!stands((1698, 8, 736, 744), put), "the new size at the old place");
        assert!(!stands((1862, 630, 1064, 744), put));
    }

    const AREA: (i32, i32, i32, i32) = (0, 0, 1920, 1040);

    #[test]
    fn a_popup_at_the_bottom_right_corner_keeps_its_corner_when_it_shrinks() {
        // Advanced 736x980 against the bottom right (8 px margin) becomes classic 564x700.
        let pos = (1920 - 736 - 8, 1040 - 980 - 8);
        assert_eq!(keep_edges(AREA, pos, (736, 980), (564, 700), 24, true), (1920 - 564 - 8, 1040 - 700 - 8));
        // ... and back: it grows to the top left, not off the screen.
        let pos = (1920 - 564 - 8, 1040 - 700 - 8);
        assert_eq!(keep_edges(AREA, pos, (564, 700), (736, 980), 24, true), (1920 - 736 - 8, 1040 - 980 - 8));
    }

    #[test]
    fn a_popup_in_the_middle_keeps_its_top_left_corner() {
        assert_eq!(keep_edges(AREA, (400, 100), (736, 800), (564, 600), 24, true), (400, 100));
    }

    #[test]
    fn only_the_edge_that_was_close_is_kept() {
        // Against the bottom only: x stays, the bottom edge stays.
        assert_eq!(keep_edges(AREA, (400, 1040 - 800 - 8), (736, 800), (564, 600), 24, true), (400, 1040 - 600 - 8));
        // Against the right only: y stays.
        assert_eq!(keep_edges(AREA, (1920 - 736 - 8, 100), (736, 800), (564, 600), 24, true), (1920 - 564 - 8, 100));
    }

    #[test]
    fn a_popup_at_the_top_of_the_screen_stays_at_the_top() {
        // The taskbar is at the top: the popup hangs below it and keeps its top edge.
        assert_eq!(keep_edges(AREA, (1920 - 736 - 8, 8), (736, 800), (564, 600), 24, false), (1920 - 564 - 8, 8));
        // As tall as the screen: both edges are close, the tray decides.
        assert_eq!(keep_edges(AREA, (100, 8), (500, 1024), (500, 600), 24, false), (100, 8));
        assert_eq!(keep_edges(AREA, (100, 8), (500, 1024), (500, 600), 24, true), (100, 1040 - 600 - 8));
    }

    #[test]
    fn a_resized_popup_never_leaves_the_work_area() {
        // Grows in the middle of the screen: pulled back in at the bottom / right.
        assert_eq!(keep_edges(AREA, (1400, 600), (400, 300), (736, 980), 24, true), (1920 - 736, 1040 - 980));
        // Bigger than the work area: starts at its top left.
        assert_eq!(keep_edges(AREA, (300, 300), (400, 300), (3000, 2000), 24, true), (0, 0));
        // A second monitor to the left of the primary one (negative coordinates).
        let left = (-1920, 0, 0, 1040);
        assert_eq!(keep_edges(left, (-736 - 8, 100), (736, 700), (564, 500), 24, true), (-564 - 8, 100));
    }

    const WORK: (f64, f64, f64, f64) = (0.0, 0.0, 1920.0, 1040.0); // 1080p with a 40 px taskbar at the bottom

    #[test]
    fn menu_opens_above_the_pointer_when_the_taskbar_is_at_the_bottom() {
        // Pointer on the taskbar: the card sits right above it.
        let (x, y) = menu_origin((800.0, 1060.0), (196.0, 156.0), 12.0, 8.0, WORK);
        assert_eq!(x, 788.0);
        assert_eq!(y, 1040.0 - 156.0 + 4.0); // card bottom = work-area bottom - gap
    }

    #[test]
    fn menu_stays_on_screen_near_the_right_edge() {
        let (x, _) = menu_origin((1900.0, 1060.0), (196.0, 156.0), 12.0, 8.0, WORK);
        assert_eq!(x, 1920.0 - 196.0 + 4.0); // card right edge = screen edge - gap
    }

    #[test]
    fn menu_opens_below_the_pointer_when_the_taskbar_is_at_the_top() {
        let work = (0.0, 40.0, 1920.0, 1080.0);
        let (_, y) = menu_origin((1000.0, 20.0), (196.0, 156.0), 12.0, 8.0, work);
        assert_eq!(y, 40.0 - 4.0); // card top = work-area top + gap
    }

    #[test]
    fn menu_follows_the_pointer_when_there_is_room() {
        let (x, y) = menu_origin((600.0, 300.0), (196.0, 156.0), 12.0, 8.0, WORK);
        assert_eq!((x, y), (588.0, 288.0)); // the card's top-left corner is at the pointer
    }

    #[test]
    fn menu_larger_than_the_work_area_does_not_panic() {
        let (x, y) = menu_origin((10.0, 10.0), (4000.0, 3000.0), 12.0, 8.0, WORK);
        assert_eq!((x, y), (-4.0, -4.0));
    }

    #[test]
    fn only_the_three_themes_are_menu_choices() {
        assert_eq!(theme_from_menu_id("theme:system"), Some("system"));
        assert_eq!(theme_from_menu_id("theme:dark"), Some("dark"));
        assert_eq!(theme_from_menu_id("theme:light"), Some("light"));
        for other in ["theme", "theme:", "theme:blue", "show", "hide", "quit", "language:tr", ""] {
            assert_eq!(theme_from_menu_id(other), None, "{other}");
        }
    }

    #[test]
    fn tooltip_formats_rates_and_battery() {
        assert_eq!(fmt_rate(512.0, "en"), "512 B/s");
        assert_eq!(fmt_rate(1536.0, "en"), "1.5 KB/s");
        assert_eq!(fmt_rate(1536.0, "tr"), "1,5 KB/sn");
        assert_eq!(fmt_rate(5.0 * 1024.0 * 1024.0, "en"), "5.0 MB/s");
        let m = Metrics { cpu_usage: 12.4, mem_used: 5, mem_total: 10, ..Default::default() };
        let t = tooltip(&m, "en");
        assert!(t.contains("CPU 12%") && t.contains("RAM 50%") && !t.contains("Battery"), "{t}");
    }

    #[test]
    fn the_tray_shows_measured_temperatures_or_the_logo() {
        use trayicon::Mode;
        let mut m = Metrics { cpu_cores: 12, cpu_temp_c: Some(61.4), ..Default::default() };
        assert_eq!(tray_value(Mode::CpuTemp, &m), Some(61.4f32 as f64));
        m.cpu_temp_c = None;
        assert_eq!(tray_value(Mode::CpuTemp, &m), None, "no sensor: the logo, not a guess");
        m.cpu_temp_c = Some(f32::NAN);
        assert_eq!(tray_value(Mode::CpuTemp, &m), None);
        // the main GPU (the most dedicated memory), like the GPU tile
        let gpu = |vram: u64, temp: Option<f32>| {
            let mut g = metrics::GpuNow { vram_total: vram, ..Default::default() };
            g.sensors.temp_c = temp;
            g
        };
        m.gpus = vec![gpu(512 << 20, Some(48.0)), gpu(12 << 30, Some(71.0))];
        assert_eq!(tray_value(Mode::GpuTemp, &m), Some(71.0));
        m.gpus = vec![gpu(512 << 20, Some(48.0)), gpu(12 << 30, None)];
        assert_eq!(tray_value(Mode::GpuTemp, &m), None, "the main GPU's sensor, not another card's");
        m.gpus.clear();
        assert_eq!(tray_value(Mode::GpuTemp, &m), None);
        // the square warms up towards the alert's own threshold
        let cfg = alerts::AlertConfig { gpu_temp: 80, ..Default::default() };
        assert_eq!(tray_alert_at(Mode::GpuTemp, &cfg), 80);
        assert_eq!(tray_alert_at(Mode::CpuTemp, &cfg), 90);
        // the tooltip says what the number is
        m.cpu_temp_c = Some(61.6);
        assert_eq!(tray_temp_line(Mode::CpuTemp, &m, "tr").as_deref(), Some("İşlemci 62 °C"));
        assert_eq!(tray_temp_line(Mode::CpuTemp, &m, "en").as_deref(), Some("CPU 62 °C"));
        assert_eq!(tray_temp_line(Mode::Cpu, &m, "en"), None);
        assert_eq!(tray_temp_line(Mode::GpuTemp, &m, "en"), None, "no GPU: no line");
        m.cpu_temp_c = None;
        assert_eq!(tray_temp_line(Mode::CpuTemp, &m, "en"), None);
    }

    #[test]
    fn the_tooltip_follows_the_app_language() {
        let mut m = Metrics { cpu_usage: 41.0, mem_used: 5, mem_total: 10, ..Default::default() };
        m.battery.present = true;
        m.battery.percent = 80;
        assert_eq!(tooltip(&m, "en"), "PulseTray\nCPU 41%  RAM 50%\n↓ 0 B/s  ↑ 0 B/s\nBattery 80%");
        assert_eq!(tooltip(&m, "tr"), "PulseTray\nİşlemci %41  RAM %50\n↓ 0 B/sn  ↑ 0 B/sn\nPil %80");
        // any other language code reads as English, like the rest of the backend texts
        assert_eq!(tooltip(&m, ""), tooltip(&m, "en"));
        // the shell cuts a tooltip at 127 UTF-16 units: the longest one stays far below
        m.net_down = 999.9 * 1024.0 * 1024.0 * 1024.0;
        m.net_up = m.net_down;
        m.cpu_usage = 100.0;
        assert!(tooltip(&m, "tr").encode_utf16().count() < 100);
    }

    #[test]
    fn instant_subtraction_near_boot_does_not_panic() {
        // What the sampler thread does at start-up; on a machine up for under a minute the naive
        // `Instant::now() - 60 s` would panic (and release builds abort on panic).
        let _ = Instant::now().checked_sub(Duration::from_secs(60 * 60 * 24 * 365 * 100)).unwrap_or_else(Instant::now);
    }

    #[test]
    fn a_number_that_is_no_port_means_the_default_sensor_port() {
        assert_eq!(sensor_port(8085), 8085);
        assert_eq!(sensor_port(1), 1);
        assert_eq!(sensor_port(65_535), 65_535);
        for bad in [0, 65_536, 808_500, u32::MAX] {
            assert_eq!(sensor_port(bad), lhm::DEFAULT_PORT, "{bad}");
        }
    }
}

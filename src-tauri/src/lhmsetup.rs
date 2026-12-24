//! Sensor support: getting LibreHardwareMonitor (LHM) to run invisibly when the user switches it on.
//!
//! The feature is optional and off by default; PulseTray never needs LHM. Every step here follows a click in the
//! app, and the one that needs administrator rights is a single, fixed PowerShell script (`script`) that Windows
//! asks about once.
//!
//! **How it runs.** LHM reads its sensors through a kernel driver and therefore needs administrator rights, and
//! version 0.9.6 has no way to hide both its window and its tray icon: started minimized it is either a taskbar
//! button or a tray icon. So it is not started in the user's session at all. It is installed into
//! `%ProgramFiles%\PulseTray Sensors` and started by a scheduled task that runs as SYSTEM: such a task runs in
//! session 0, where nothing is shown to anyone, and it needs no prompt at the next start. PulseTray starts it when it
//! starts itself and stops it when it quits (sensortask.rs): nothing runs, and nothing takes from a laptop's battery,
//! while PulseTray does not. (Set-ups of 1.0.28 and earlier started at boot.)
//!
//! **Why that is safe.**
//!   * Nothing that runs elevated or as SYSTEM comes from a folder the user can write to: the task starts the exe
//!     in `%ProgramFiles%` (only administrators can write there; `safe_service_dir` refuses any other place), the
//!     script runs from memory after its SHA-256 was checked (`bootstrap`), and it checks the downloaded package
//!     again after copying it into that folder, before unpacking it. The tools it calls come from System32 by
//!     their full path, and only PowerShell's own modules can load.
//!   * The install folder is readable by SYSTEM and administrators only: LHM's settings file in it holds the
//!     password of its sensor page.
//!   * LHM 0.9.6 cannot listen on this PC only (it only accepts one of the PC's network addresses and falls back to
//!     all of them), so its web server is protected by its own HTTP authentication instead, with a random
//!     password that PulseTray generates and keeps encrypted for the user (DPAPI, `protect`). Without it nobody on
//!     the network, and no web page in a browser on this PC, can read the sensors or use LHM's fan control
//!     (`/Sensor?action=Set`). The firewall is never touched.
//!   * Before the task is set up, the script makes sure the PawnIO driver (2.0 or newer) is there, running its
//!     installer (visible, `-install`, exactly as LHM does) from the copy inside the checked LHM package when it
//!     is not: otherwise LHM would ask about it in a
//!     message box that nobody in session 0 can answer, and never start its web server.
//!
//! **Earlier versions** put LHM into `%LOCALAPPDATA%\LibreHardwareMonitor` and started it with an administrator
//! prompt, visible with its tray icon. Such a set-up is recognised by the settings file PulseTray wrote
//! (`is_legacy_config`) and switched over with one click ("switch to invisible mode"): the script stops that
//! process (by its exact path), and PulseTray deletes its own old folder afterwards. An LHM anywhere else, or one
//! in that folder that PulseTray did not set up, is never touched: it is read when it answers, that is all.
//!
//! **The CPU's own limiters.** On a Ryzen whose PM table PulseTray knows (smu.rs `known_cpu`), the same step also
//! puts a copy of PulseTray next to LHM (`PulseTraySensors.exe`, checked against the SHA-256 of the running exe after
//! it was copied there) with PawnIO's signed RyzenSMU module, taken out of the checked LHM package, and a second
//! task that starts it as SYSTEM (`helper_task_xml`; smuhelper.rs says what it does). It is optional: when
//! any part of it fails, LHM is set up as before and the helper's task is removed.
//!
//! **Switching the feature off** offers to remove it all again: the tasks, the folder, and the PawnIO driver when
//! this set-up installed it.

use crate::lhm::{self, Install};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The one release that is ever downloaded: its address, size and SHA-256.
pub const RELEASE_URL: &str = "https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/releases/download/v0.9.6/LibreHardwareMonitor.zip";
pub const RELEASE_SIZE: u64 = 6_632_626;
pub const RELEASE_SHA256: &str = "086d9f1b5a99e643edc2cfaaac16051685b551e4c5ac0b32a57c58c0e529c001";

/// Where earlier versions put it (under `%LOCALAPPDATA%`).
const LEGACY_FOLDER: &str = "LibreHardwareMonitor";
const EXE: &str = "LibreHardwareMonitor.exe";
const CONFIG: &str = "LibreHardwareMonitor.config";
/// The install folder under `%ProgramFiles%`, and the scheduled task that starts it (the script spells both out
/// itself, see `SCRIPT`).
pub const SERVICE_FOLDER: &str = "PulseTray Sensors";
pub const TASK_NAME: &str = "PulseTray Sensors";
/// The SMU helper's task (smuhelper.rs).
pub const HELPER_TASK: &str = "PulseTray Sensors SMU";
/// PulseTray's own record (in its data folder): the secret (encrypted) and how far LHM's password moved on.
const STATE_FILE: &str = "sensors.json";
/// The keys PulseTray's settings file for the old, visible set-up started with, in this order (LHM keeps the order
/// of the keys it read when it saves the file again).
const LEGACY_KEYS: [&str; 5] = ["listenerPort", "runWebServerMenuItem", "startMinMenuItem", "minTrayMenuItem", "minCloseMenuItem"];
/// How long the elevated step may take (the download is done before it; PawnIO's set-up is the slow part).
const ELEVATED_LIMIT: Duration = Duration::from_secs(10 * 60);

/// What switching the feature on finds.
#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Setup {
    /// An LHM that is not PulseTray's answers on the port: just read it.
    Reachable,
    /// PulseTray's old, visible LHM: read it, and offer to switch it to the invisible one.
    Legacy,
    /// PulseTray's invisible LHM is installed: just read it (PulseTray starts it).
    Service,
    /// Nothing: offer to download and set it up.
    Missing,
}

/// The old visible set-up first (switching it over is what is offered, even when the new one is there too: a
/// switch that did not finish is finished by doing it again), then PulseTray's invisible one, then any LHM that
/// answers.
pub fn decide(service: bool, legacy: bool, reachable: bool) -> Setup {
    if legacy {
        Setup::Legacy
    } else if service {
        Setup::Service
    } else if reachable {
        Setup::Reachable
    } else {
        Setup::Missing
    }
}

/// The set-up as the sensor thread reports it (the same order as `decide`).
pub fn install_kind(service: bool, legacy: bool) -> Install {
    if legacy {
        Install::Legacy
    } else if service {
        Install::Service
    } else {
        Install::None
    }
}

#[derive(Debug, PartialEq)]
pub enum SetupErr {
    /// Another set-up is still running.
    Busy,
    /// No `%ProgramFiles%` that is safe to use, no data folder, or not Windows.
    Unsupported,
    /// The download did not arrive (no internet, the server, a time limit).
    Network(String),
    /// The downloaded file is not the expected one (it has been deleted).
    Checksum,
    /// The install folder is there but is not PulseTray's: never touched.
    Exists,
    /// The package does not hold what LHM needs.
    Package(String),
    /// Writing to disk failed.
    Write(String),
    /// The user said no to Windows' administrator prompt.
    Declined,
    /// The PawnIO driver could not be set up (nothing was installed then).
    Driver,
    /// Anything else of the elevated step (its exit code or Windows' error).
    Failed(String),
}

impl SetupErr {
    /// What the UI is told (it has one text per code).
    pub fn code(&self) -> &'static str {
        match self {
            SetupErr::Busy => "busy",
            SetupErr::Unsupported => "unsupported",
            SetupErr::Network(_) => "network",
            SetupErr::Checksum => "checksum",
            SetupErr::Exists => "exists",
            SetupErr::Package(_) => "package",
            SetupErr::Write(_) => "write",
            SetupErr::Declined => "declined",
            SetupErr::Driver => "driver",
            SetupErr::Failed(_) => "failed",
        }
    }
}

impl From<std::io::Error> for SetupErr {
    fn from(e: std::io::Error) -> Self {
        SetupErr::Write(e.to_string())
    }
}

// ---------------------------------------------------------------- places

/// Compares paths the way Windows does: case and the kind of slash do not matter, a trailing one neither.
fn norm_path(p: &Path) -> PathBuf {
    PathBuf::from(p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase())
}

/// An absolute local path without `..` (`C:\...`): never a share (`\\server\...`), never relative.
fn plain_absolute(p: &Path) -> bool {
    let s = p.to_string_lossy();
    let drive = s.len() >= 3 && s.as_bytes()[0].is_ascii_alphabetic() && &s[1..3] == ":\\";
    drive && !s.contains('/') && !p.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir))
}

/// `<Program Files>\PulseTray Sensors`, when that is a place only administrators can write to: an absolute local
/// path that is not inside any folder the user can write to (`user_dirs`: the profile, AppData, temp, Public,
/// ProgramData), nor holds one of them.
pub fn safe_service_dir(program_files: &Path, user_dirs: &[PathBuf]) -> Result<PathBuf, SetupErr> {
    if !plain_absolute(program_files) || norm_path(program_files).components().count() < 2 {
        return Err(SetupErr::Unsupported);
    }
    let dir = program_files.join(SERVICE_FOLDER);
    let me = norm_path(&dir);
    for u in user_dirs.iter().filter(|u| !u.as_os_str().is_empty()) {
        let u = norm_path(u);
        if me.starts_with(&u) || u.starts_with(&me) {
            return Err(SetupErr::Unsupported);
        }
    }
    Ok(dir)
}

/// The folders a normal user can write to, from the environment (only used to refuse; the install folder itself
/// comes from Windows' known folder, not from the environment).
fn user_dirs() -> Vec<PathBuf> {
    ["LOCALAPPDATA", "APPDATA", "TEMP", "TMP", "USERPROFILE", "PUBLIC", "ProgramData", "ALLUSERSPROFILE"]
        .iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .chain(std::iter::once(std::env::temp_dir()))
        .collect()
}

/// `%ProgramFiles%` as Windows knows it (FOLDERID_ProgramFiles: from the system, not from the environment).
#[cfg(windows)]
fn program_files() -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(PathBuf::from)
    }
}

#[cfg(not(windows))]
fn program_files() -> Option<PathBuf> {
    None
}

/// Where the invisible LHM lives (None when that place is not safe, see `safe_service_dir`).
pub fn service_dir() -> Option<PathBuf> {
    safe_service_dir(&program_files()?, &user_dirs()).ok()
}

/// `%LOCALAPPDATA%\LibreHardwareMonitor`: where earlier versions put it.
pub fn legacy_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()).map(|base| PathBuf::from(base).join(LEGACY_FOLDER))
}

/// The keys of an LHM settings file, in their order.
fn config_keys(xml: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(i) = rest.find("<add ") {
        rest = &rest[i + 5..];
        let end = rest.find('>').unwrap_or(rest.len());
        let tag = &rest[..end];
        if let Some(k) = tag.find("key=\"") {
            let v = &tag[k + 5..];
            if let Some(q) = v.find('"') {
                out.push(&v[..q]);
            }
        }
        rest = &rest[end..];
    }
    out
}

/// Did PulseTray write this settings file (the old, visible set-up)? LHM keeps the keys it read in their order
/// when it saves, so the file still starts with the five keys PulseTray wrote, in PulseTray's order; a file the
/// user's own LHM made starts differently.
pub fn is_legacy_config(xml: &str) -> bool {
    config_keys(xml).iter().take(LEGACY_KEYS.len()).copied().eq(LEGACY_KEYS.iter().copied())
}

/// PulseTray's old set-up is in this folder: the program and PulseTray's settings file (or LHM's backup of it).
pub fn legacy_present(dir: &Path) -> bool {
    if !dir.join(EXE).is_file() {
        return false;
    }
    [CONFIG.to_string(), format!("{CONFIG}.backup")].iter().any(|name| {
        let mut text = String::new();
        std::fs::File::open(dir.join(name)).and_then(|f| f.take(1024 * 1024).read_to_string(&mut text)).is_ok() && is_legacy_config(&text)
    })
}

// ---------------------------------------------------------------- PulseTray's own record

static DATA_DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
/// This PulseTray version already set the SMU helper up (`State::smu`): it is not offered again (smu.rs `judge`).
static SMU_TRIED: AtomicBool = AtomicBool::new(false);
/// PulseTray's own set-up on this PC still reads the graphics cards (`State::no_gpu` is off).
static READS_GPUS: AtomicBool = AtomicBool::new(false);
/// The tasks of PulseTray's own set-up run only while PulseTray does (`State::on_demand`).
static ON_DEMAND: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// The elevated step was started with this secret: whether it finished is not known yet.
    Pending,
    Service,
}

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub mode: Mode,
    pub port: u16,
    pub secret: String,
    pub step: u32,
    /// The PulseTray version that last set Sensor Support up with the SMU helper (an attempt, whatever came of it).
    pub smu: Option<String>,
    /// LHM leaves the graphics cards alone (a PC with a battery, see `reads_gpus`).
    pub no_gpu: bool,
    /// PulseTray starts and stops the tasks itself (sensortask.rs); earlier set-ups start at boot.
    pub on_demand: bool,
    /// Windows refused that on this PC: the next set-up starts at boot again.
    pub at_boot: bool,
}

/// The file as it is stored: the secret only encrypted.
#[derive(Serialize, Deserialize)]
struct Stored {
    v: u32,
    mode: Mode,
    port: u16,
    /// DPAPI (this user), base64.
    secret: String,
    step: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    smu: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    no_gpu: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    on_demand: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    at_boot: bool,
}

pub fn encode_state(s: &State, protect: impl Fn(&[u8]) -> Option<Vec<u8>>) -> Option<String> {
    use base64::Engine;
    let blob = protect(s.secret.as_bytes())?;
    let stored = Stored { v: 1, mode: s.mode, port: s.port, secret: base64::engine::general_purpose::STANDARD.encode(blob), step: s.step, smu: s.smu.clone(), no_gpu: s.no_gpu, on_demand: s.on_demand, at_boot: s.at_boot };
    serde_json::to_string_pretty(&stored).ok()
}

pub fn decode_state(text: &str, unprotect: impl Fn(&[u8]) -> Option<Vec<u8>>) -> Option<State> {
    use base64::Engine;
    let stored: Stored = serde_json::from_str(text).ok()?;
    let blob = base64::engine::general_purpose::STANDARD.decode(stored.secret).ok()?;
    let secret = String::from_utf8(unprotect(&blob)?).ok()?;
    valid_secret(&secret).then_some(State { mode: stored.mode, port: stored.port, secret, step: stored.step, smu: stored.smu, no_gpu: stored.no_gpu, on_demand: stored.on_demand, at_boot: stored.at_boot })
}

/// 64 lower-case hex digits (32 random bytes): the only thing ever written as LHM's password.
pub fn valid_secret(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Encrypts for this Windows user (DPAPI), with PulseTray's own entropy.
#[cfg(windows)]
pub fn protect(data: &[u8]) -> Option<Vec<u8>> {
    dpapi(data, true)
}

#[cfg(windows)]
pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
    dpapi(data, false)
}

#[cfg(windows)]
fn dpapi(data: &[u8], encrypt: bool) -> Option<Vec<u8>> {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData};
    const ENTROPY: &[u8] = b"PulseTray sensor support";
    let input = CRYPT_INTEGER_BLOB { cbData: u32::try_from(data.len()).ok()?, pbData: data.as_ptr() as *mut u8 };
    let entropy = CRYPT_INTEGER_BLOB { cbData: ENTROPY.len() as u32, pbData: ENTROPY.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        let done = if encrypt {
            CryptProtectData(&input, windows::core::PCWSTR::null(), Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        } else {
            CryptUnprotectData(&input, None, Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        };
        if done.is_err() || out.pbData.is_null() {
            return None;
        }
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData as *mut _)));
        Some(v)
    }
}

#[cfg(not(windows))]
pub fn protect(_data: &[u8]) -> Option<Vec<u8>> {
    None
}

#[cfg(not(windows))]
pub fn unprotect(_data: &[u8]) -> Option<Vec<u8>> {
    None
}

/// A fresh password: 32 bytes from Windows' random number generator, as hex.
#[cfg(windows)]
fn new_secret() -> Result<String, SetupErr> {
    use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
    let mut buf = [0u8; 32];
    let status = unsafe { BCryptGenRandom(None, &mut buf, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    if status.is_err() {
        return Err(SetupErr::Failed("random".into()));
    }
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(not(windows))]
fn new_secret() -> Result<String, SetupErr> {
    Err(SetupErr::Unsupported)
}

fn state_path() -> Option<PathBuf> {
    DATA_DIR.get().cloned().flatten().map(|d| d.join(STATE_FILE))
}

pub fn load_state() -> Option<State> {
    decode_state(&std::fs::read_to_string(state_path()?).ok()?, unprotect)
}

fn save_state(s: &State) -> Result<(), SetupErr> {
    let path = state_path().ok_or(SetupErr::Unsupported)?;
    let text = encode_state(s, protect).ok_or_else(|| SetupErr::Write("protect".into()))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // written next to it and moved over it: never a half-written record
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

/// Puts the record back as it was before a step that did not work (None: there was none).
fn restore_state(before: Option<String>) {
    let Some(path) = state_path() else { return };
    let _ = match before {
        Some(text) => std::fs::write(&path, text),
        None => std::fs::remove_file(&path),
    };
}

/// LHM's password moved on (see lhm.rs): kept for the next start of PulseTray.
pub fn remember_step(step: u32) {
    if let Some(mut s) = load_state().filter(|s| s.step != step) {
        s.step = step;
        let _ = save_state(&s);
    }
}

/// At start-up: where PulseTray keeps its record, and the sensor thread's hooks and password.
pub fn init(data_dir: Option<PathBuf>) {
    let _ = DATA_DIR.set(data_dir);
    lhm::set_hooks(installed, remember_step, start_sensors, stop_sensors);
    let state = load_state();
    SMU_TRIED.store(state.as_ref().is_some_and(|s| tried_now(s.smu.as_deref())), Ordering::Relaxed);
    READS_GPUS.store(state.as_ref().is_some_and(|s| !s.no_gpu), Ordering::Relaxed);
    ON_DEMAND.store(state.as_ref().is_some_and(|s| s.on_demand), Ordering::Relaxed);
    lhm::set_auth(state.map(|s| lhm::Auth { secret: s.secret, step: s.step }));
}

/// Starts PulseTray's own set-up, which only runs while PulseTray does; true when it will answer soon.
fn start_sensors() -> bool {
    if !ON_DEMAND.load(Ordering::Relaxed) || !service_installed() {
        return false;
    }
    crate::sensortask::on_session_end(stop_sensors);
    match crate::sensortask::start() {
        crate::sensortask::Started::Yes => true,
        crate::sensortask::Started::Failed => false,
        crate::sensortask::Started::Refused => {
            // "Repair" then makes tasks that start at boot, as earlier versions did
            if let Some(mut s) = load_state().filter(|s| !s.at_boot) {
                s.at_boot = true;
                let _ = save_state(&s);
            }
            false
        }
    }
}

/// Nothing reads the sensors any more (PulseTray quits, the feature was switched off, the session ends).
pub fn stop_sensors() {
    if ON_DEMAND.load(Ordering::Relaxed) {
        crate::sensortask::stop();
    }
}

/// Should LHM read the graphics cards? Not on a PC with a battery: it asks NVIDIA's and AMD's driver every second,
/// and a laptop's second card, which Windows switches off while nothing uses it, then never sleeps and empties the
/// battery. PulseTray reads the cards itself there, only while they work (metrics.rs `worth_probing`). On a desktop
/// nothing sleeps, and LHM adds the fan's real speed.
pub fn reads_gpus(battery: bool) -> bool {
    !battery
}

/// PulseTray's own set-up keeps this laptop's graphics card awake: setting it up again ends that.
pub fn keeps_gpu_awake(battery: bool) -> bool {
    !reads_gpus(battery) && READS_GPUS.load(Ordering::Relaxed)
}

/// Did this very PulseTray version set the SMU helper up?
pub fn tried_now(recorded: Option<&str>) -> bool {
    recorded == Some(env!("CARGO_PKG_VERSION"))
}

/// This PulseTray version already set the SMU helper up (whether it then started or not).
pub fn smu_tried() -> bool {
    SMU_TRIED.load(Ordering::Relaxed)
}

// ---------------------------------------------------------------- what this PC has

/// Is a process running from exactly this exe (a running LHM keeps its folder from being deleted)?
fn running_from(exe: &Path) -> bool {
    let want = norm_path(exe);
    crate::procs::list_now().unwrap_or_default().iter().any(|(pid, _, _, name)| {
        name.to_ascii_lowercase().trim_end_matches(".exe") == "librehardwaremonitor"
            && crate::apps::exe_path(*pid).is_some_and(|p| norm_path(Path::new(&p)) == want)
    })
}

/// Is something there? The install folder is closed to users: "access denied" means it is.
fn present(p: &Path) -> bool {
    match std::fs::metadata(p) {
        Ok(_) => true,
        Err(e) => e.kind() == std::io::ErrorKind::PermissionDenied,
    }
}

fn service_installed() -> bool {
    load_state().is_some() && service_dir().is_some_and(|d| present(&d))
}

/// After a switch to the invisible set-up: the old folder goes once its process is gone (PulseTray's own folder,
/// checked again; a deletion that fails is tried again later).
fn finish_legacy(dir: &Path) {
    let exe = dir.join(EXE);
    let until = Instant::now() + Duration::from_secs(10);
    while running_from(&exe) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(250));
    }
    if legacy_present(dir) && !running_from(&exe) {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Which set-up this PC has (the sensor thread asks every half minute). A switch whose old folder could not be
/// deleted yet is finished here.
pub fn installed() -> Install {
    let service = service_installed();
    let legacy = legacy_dir().filter(|d| legacy_present(d));
    if let Some(dir) = legacy.as_ref().filter(|d| service && !running_from(&d.join(EXE))) {
        let _ = std::fs::remove_dir_all(dir);
        return install_kind(service, legacy_present(dir));
    }
    install_kind(service, legacy.is_some())
}

/// Which of the cases this PC is in right now (one short question to the port, a few looks at the disk).
pub fn state(port: u16) -> Setup {
    let legacy = legacy_dir().is_some_and(|d| legacy_present(&d));
    decide(service_installed(), legacy, lhm::answers(port))
}

// ---------------------------------------------------------------- the package

/// SHA-256 of a file, as lower-case hex.
pub fn sha256_of(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// The file must be exactly the expected one. Anything else is deleted on the spot and nothing is unpacked.
pub fn verify(path: &Path, sha256: &str) -> Result<(), SetupErr> {
    let ok = sha256_of(path).is_ok_and(|got| got.eq_ignore_ascii_case(sha256.trim()));
    if !ok {
        let _ = std::fs::remove_file(path);
        return Err(SetupErr::Checksum);
    }
    Ok(())
}

/// The release, straight into `dest` (https only, also after GitHub's redirect; never more than `max` bytes).
fn download(url: &str, dest: &Path, max: u64) -> Result<(), SetupErr> {
    let net = |e: &dyn std::fmt::Display| SetupErr::Network(e.to_string());
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_recv_body(Some(Duration::from_secs(5 * 60)))
        .max_redirects(5)
        .user_agent("PulseTray")
        .build()
        .into();
    let mut resp = agent.get(url).call().map_err(|e| net(&e))?;
    if resp.status().as_u16() != 200 {
        return Err(SetupErr::Network(format!("HTTP {}", resp.status().as_u16())));
    }
    let mut file = std::fs::File::create(dest)?;
    let mut reader = resp.body_mut().with_config().limit(max).reader();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf).map_err(|e| net(&e))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])?;
    }
    file.flush()?;
    Ok(())
}

// ---------------------------------------------------------------- what the elevated step writes

fn xml_attr(v: &str) -> String {
    v.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;")
}

/// LHM's settings for the invisible set-up: its web server on `port` with HTTP authentication (user `pulsetray`,
/// the secret as password); started minimized without a tray icon (in session 0 nothing would show anyway, and a
/// tray icon would only make LHM try for seconds to add one); the sensor groups no tile uses are off (network
/// adapters, memory modules, power supplies, batteries, external fan controllers and power meters: less to read,
/// and no serial or USB devices are opened). `gpus`: see `reads_gpus`. No `listenerIp`: LHM accepts none of this PC only.
pub fn service_config_xml(port: u16, secret: &str, gpus: bool) -> String {
    let add = |key: &str, value: &str| format!("    <add key=\"{key}\" value=\"{}\" />\r\n", xml_attr(value));
    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n<configuration>\r\n  <appSettings>\r\n");
    xml += &add("listenerPort", &port.to_string());
    xml += &add("runWebServerMenuItem", "true");
    xml += &add("authenticationEnabled", "true");
    xml += &add("authenticationUserName", lhm::USER);
    xml += &add("authenticationPassword", secret);
    for (key, on) in [
        ("startMinMenuItem", true),
        ("minTrayMenuItem", false),
        ("minCloseMenuItem", false),
        ("gpuMenuItem", gpus),
        ("nicMenuItem", false),
        ("ramMenuItem", false),
        ("psuMenuItem", false),
        ("batteryMenuItem", false),
        ("fanControllerMenuItem", false),
        ("powerMonitorMenuItem", false),
    ] {
        xml += &add(key, if on { "true" } else { "false" });
    }
    xml += "  </appSettings>\r\n</configuration>\r\n";
    xml
}

/// Who may do what with the tasks: SYSTEM and administrators everything, whoever is signed in at this PC may look at
/// them, start them and stop them (generic read and execute). What they run and as whom stays out of reach.
const TASK_ACCESS: &str = "D:(A;;FA;;;SY)(A;;FA;;;BA)(A;;GRGX;;;IU)";

/// The scheduled task: as SYSTEM (session 0: no window, no tray icon, no prompt), with no time limit, on battery too,
/// one instance, restarted if it fails to start. No trigger: PulseTray starts it (`at_boot`: Windows does, for a PC
/// where that was refused). `@DIR@` is filled in by the script with the folder it installed to.
pub fn task_xml(at_boot: bool) -> String {
    task_xml_for(TASK_NAME, "Starts LibreHardwareMonitor without a window for PulseTray's sensor support, while PulseTray runs.", EXE, "", at_boot)
}

/// The SMU helper's task: the same settings, its own exe with its one argument.
pub fn helper_task_xml(at_boot: bool) -> String {
    task_xml_for(
        HELPER_TASK,
        "Reads the CPU's power management table for PulseTray's sensor support (no window, read only).",
        crate::smuhelper::EXE_NAME,
        crate::smuhelper::FLAG,
        at_boot,
    )
}

fn task_xml_for(uri: &str, description: &str, exe: &str, arguments: &str, at_boot: bool) -> String {
    let (access, triggers) = if at_boot {
        (String::new(), "<Triggers>\n    <BootTrigger>\n      <Enabled>true</Enabled>\n    </BootTrigger>\n  </Triggers>")
    } else {
        (format!("\n    <SecurityDescriptor>{TASK_ACCESS}</SecurityDescriptor>"), "<Triggers />")
    };
    let arguments = if arguments.is_empty() { String::new() } else { format!("\n      <Arguments>{arguments}</Arguments>") };
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Author>PulseTray</Author>
    <Description>{description}</Description>
    <URI>\{uri}</URI>{access}
  </RegistrationInfo>
  {triggers}
  <Principals>
    <Principal id="Author">
      <UserId>S-1-5-18</UserId>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>false</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <IdleSettings>
      <StopOnIdleEnd>false</StopOnIdleEnd>
      <RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>5</Priority>
    <RestartOnFailure>
      <Interval>PT1M</Interval>
      <Count>3</Count>
    </RestartOnFailure>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>"@DIR@\{exe}"</Command>{arguments}
      <WorkingDirectory>@DIR@</WorkingDirectory>
    </Exec>
  </Actions>
</Task>
"#
    )
}

// ---------------------------------------------------------------- the elevated step

/// What the elevated step does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    /// Install (or repair, or switch the old set-up over): everything below, idempotent.
    Install,
    /// Remove the task, the folder and PawnIO when this set-up installed it.
    Remove,
}

/// The values one run of the script gets.
pub struct Plan<'a> {
    pub action: Action,
    /// The downloaded package (Install): checked again by the script after copying it to `%ProgramFiles%`.
    pub zip: Option<&'a Path>,
    /// The exe of PulseTray's old visible set-up, to be stopped (by this exact path).
    pub legacy: Option<&'a Path>,
    pub port: u16,
    /// LHM's password (Install).
    pub secret: &'a str,
    /// The running PulseTray exe to copy as the SMU helper (Install, on a CPU whose table PulseTray knows), and its
    /// SHA-256: the copy is checked against it where only administrators can write.
    pub helper: Option<&'a Path>,
    pub helper_sha: &'a str,
    /// LHM reads the graphics cards too (Install; `reads_gpus`).
    pub gpus: bool,
    /// The tasks start at boot instead of with PulseTray (Install; `State::at_boot`).
    pub at_boot: bool,
}

/// The script that needs administrator rights. Fixed text; the values go in as base64 (nothing in them can
/// change the script), and they are checked first: absolute local paths, the old exe by its exact name, a real
/// port, a password of 64 hex digits, the helper's SHA-256 as 64 hex digits.
const SCRIPT: &str = r#"# PulseTray sensor support: the one step that needs administrator rights (see lhmsetup.rs).
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
function Text64([string]$s) { [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($s)) }
$action = '@ACTION@'
$zip = Text64 '@ZIP@'
$legacy = Text64 '@LEGACY@'
$sha = '@SHA@'
$helperFrom = Text64 '@HELPER@'
$helperSha = '@HELPERSHA@'
$name = 'PulseTray Sensors'
$helperTask = 'PulseTray Sensors SMU'
$sys = [Environment]::SystemDirectory
$pf = [Environment]::GetFolderPath('ProgramFiles')
if (-not $pf -or $pf.StartsWith('\\') -or -not [IO.Path]::IsPathRooted($pf)) { exit 17 }
$dir = Join-Path $pf $name
$new = "$dir.new"
$old = "$dir.old"
$pkg = "$dir.zip"
$exe = Join-Path $dir 'LibreHardwareMonitor.exe'
$helperExe = Join-Path $dir 'PulseTraySensors.exe'
$markName = 'pulsetray-sensors.txt'

# A tool of Windows by its full path; its errors are its exit code.
function Run-Tool([string]$file, [string[]]$arguments) {
  $ErrorActionPreference = 'Continue'
  & (Join-Path $sys $file) @arguments 2>&1 | Out-Null
  $LASTEXITCODE
}
# Stops LibreHardwareMonitor (or the SMU helper) running from exactly this path (and nothing else). One that runs as
# SYSTEM can only be ended with the debug privilege administrators have (switched on for this process only).
function Stop-From([string]$path, [string]$image = 'LibreHardwareMonitor.exe') {
  if (-not $path) { return }
  try { [Diagnostics.Process]::EnterDebugMode() } catch { }
  $found = ([wmisearcher]"SELECT ProcessId, ExecutablePath FROM Win32_Process WHERE Name = '$image'").Get()
  foreach ($p in $found) {
    if ($p.ExecutablePath -and ($p.ExecutablePath -eq $path)) {
      try { $proc = [Diagnostics.Process]::GetProcessById([int]$p.ProcessId); $proc.Kill(); [void]$proc.WaitForExit(15000) } catch { }
    }
  }
}
function PawnIO-Version {
  foreach ($view in 'Registry64', 'Registry32') {
    $k = [Microsoft.Win32.RegistryKey]::OpenBaseKey('LocalMachine', $view).OpenSubKey('SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\PawnIO')
    if ($k) {
      $v = $null
      $ok = [Version]::TryParse([string]$k.GetValue('DisplayVersion'), [ref]$v)
      $k.Close()
      if ($ok) { return $v }
    }
  }
  return $null
}
function Ours([string]$d) { Test-Path -LiteralPath (Join-Path $d $markName) }
function PawnIO-Ours([string]$d) { (Ours $d) -and ((Get-Content -LiteralPath (Join-Path $d $markName) -Raw) -match 'pawnio=1') }
function Clean { foreach ($p in $new, $pkg) { if (Test-Path -LiteralPath $p) { Remove-Item -LiteralPath $p -Recurse -Force -ErrorAction SilentlyContinue } } }
function SHA256-Of([string]$p) { -join ([Security.Cryptography.SHA256]::Create().ComputeHash([IO.File]::ReadAllBytes($p)) | ForEach-Object { $_.ToString('x2') }) }
# Copies a stream into a new file; both are closed whatever happens (an open file could not be cleaned up).
function Save-Stream($res, [string]$path) {
  try {
    $out = [IO.File]::Create($path)
    try { $res.CopyTo($out) } finally { $out.Close() }
  } finally { $res.Close() }
}
# Gives up: what was installed before stays and runs again. The helper's task goes with its exe: never one without
# the other.
function Fail([int]$code) {
  Clean
  if ((Test-Path -LiteralPath $exe) -and (Ours $dir)) {
    Run-Tool 'schtasks.exe' @('/Run', '/TN', $name) | Out-Null
  }
  if ((Test-Path -LiteralPath $helperExe) -and (Ours $dir)) {
    Run-Tool 'schtasks.exe' @('/Run', '/TN', $helperTask) | Out-Null
  } else {
    Run-Tool 'schtasks.exe' @('/Delete', '/TN', $helperTask, '/F') | Out-Null
  }
  exit $code
}

try {
  if ((Test-Path -LiteralPath $dir) -and -not (Ours $dir)) { exit 13 }
  if ((Test-Path -LiteralPath $old) -and (Ours $old)) { Remove-Item -LiteralPath $old -Recurse -Force -ErrorAction SilentlyContinue }
  Clean
  Run-Tool 'schtasks.exe' @('/End', '/TN', $name) | Out-Null
  Run-Tool 'schtasks.exe' @('/End', '/TN', $helperTask) | Out-Null
  Stop-From $exe
  Stop-From $helperExe 'PulseTraySensors.exe'
  Stop-From $legacy

  if ($action -eq 'remove') {
    if (Test-Path -LiteralPath $dir) { Rename-Item -LiteralPath $dir -NewName "$name.old" }
    Run-Tool 'schtasks.exe' @('/Delete', '/TN', $name, '/F') | Out-Null
    Run-Tool 'schtasks.exe' @('/Delete', '/TN', $helperTask, '/F') | Out-Null
    if (Test-Path -LiteralPath $old) {
      $setup = Join-Path $old 'PawnIO_setup.exe'
      if ((PawnIO-Ours $old) -and (Test-Path -LiteralPath $setup)) { Start-Process -FilePath $setup -ArgumentList '-uninstall' -Wait }
      Remove-Item -LiteralPath $old -Recurse -Force -ErrorAction SilentlyContinue
    }
    exit 0
  }
  if ($action -ne 'install') { exit 17 }

  # Prepared next to the final folder, readable by SYSTEM and administrators only: the settings file holds the
  # password of the sensor page.
  New-Item -ItemType Directory -Path $new | Out-Null
  if ((Run-Tool 'icacls.exe' @($new, '/inheritance:r', '/grant:r', '*S-1-5-18:(OI)(CI)F', '*S-1-5-32-544:(OI)(CI)F')) -ne 0) { Fail 18 }
  # The package is checked again here, after it was copied to a place only administrators can write to.
  Copy-Item -LiteralPath $zip -Destination $pkg
  $hash = SHA256-Of $pkg
  if ($hash -ne $sha) { Fail 11 }
  Add-Type -AssemblyName System.IO.Compression.FileSystem
  [IO.Compression.ZipFile]::ExtractToDirectory($pkg, $new)
  Remove-Item -LiteralPath $pkg -Force
  foreach ($f in 'LibreHardwareMonitor.exe', 'LibreHardwareMonitorLib.dll', 'Aga.Controls.dll', 'OxyPlot.dll', 'OxyPlot.WindowsForms.dll') {
    if (-not (Test-Path -LiteralPath (Join-Path $new $f))) { Fail 12 }
  }
  [IO.File]::WriteAllBytes((Join-Path $new 'LibreHardwareMonitor.config'), [Convert]::FromBase64String('@CONFIG@'))

  # PawnIO 2 or newer: without it LibreHardwareMonitor asks about it in a window nobody in session 0 can see.
  $pawn = 0
  if (PawnIO-Ours $dir) {
    $pawn = 1
    $kept = Join-Path $dir 'PawnIO_setup.exe'
    if (Test-Path -LiteralPath $kept) { Copy-Item -LiteralPath $kept -Destination $new }
  }
  $v = PawnIO-Version
  if (-not $v -or $v -lt [Version]'2.0.0.0') {
    $asm = [Reflection.Assembly]::ReflectionOnlyLoad([IO.File]::ReadAllBytes((Join-Path $new 'LibreHardwareMonitor.exe')))
    $res = $asm.GetManifestResourceStream('LibreHardwareMonitor.Resources.PawnIO_setup.exe')
    if (-not $res) { Fail 14 }
    $setup = Join-Path $new 'PawnIO_setup.exe'
    Save-Stream $res $setup
    # Visible, with -install only, as LibreHardwareMonitor itself runs it: no silent switch is documented, and a
    # hidden installer that waits for a click would hang until the time limit.
    Start-Process -FilePath $setup -ArgumentList '-install' -Wait
    $v = PawnIO-Version
    if (-not $v -or $v -lt [Version]'2.0.0.0') { Fail 15 }
    $pawn = 1
  }
  [IO.File]::WriteAllText((Join-Path $new $markName), "PulseTray sensor support`r`npawnio=$pawn`r`n")

  # The CPU's own limiters (smuhelper.rs), optional: PawnIO's signed RyzenSMU module from the checked package, and a
  # copy of PulseTray that is checked here, where only administrators can write, before anything runs it.
  $smu = 0
  $helperNew = Join-Path $new 'PulseTraySensors.exe'
  $moduleNew = Join-Path $new 'RyzenSMU.bin'
  if ($helperFrom) {
    try {
      $lib = [Reflection.Assembly]::ReflectionOnlyLoad([IO.File]::ReadAllBytes((Join-Path $new 'LibreHardwareMonitorLib.dll')))
      $res = $lib.GetManifestResourceStream('LibreHardwareMonitor.Resources.PawnIo.RyzenSMU.bin')
      if ($res) {
        Save-Stream $res $moduleNew
        Copy-Item -LiteralPath $helperFrom -Destination $helperNew
        if ((SHA256-Of $helperNew) -eq $helperSha) { $smu = 1 }
      }
    } catch { $smu = 0 }
    if ($smu -ne 1) { foreach ($p in $helperNew, $moduleNew) { if (Test-Path -LiteralPath $p) { Remove-Item -LiteralPath $p -Force -ErrorAction SilentlyContinue } } }
  }

  # The task first (the old folder still runs if it cannot be made), then the folder in one step.
  $xml = (Text64 '@TASK@').Replace('@DIR@', [Security.SecurityElement]::Escape($dir))
  $xmlPath = Join-Path $new 'task.xml'
  [IO.File]::WriteAllText($xmlPath, $xml, [Text.Encoding]::Unicode)
  if ((Run-Tool 'schtasks.exe' @('/Create', '/TN', $name, '/XML', $xmlPath, '/F')) -ne 0) { Fail 16 }
  Remove-Item -LiteralPath $xmlPath -Force
  if ($smu -eq 1) {
    $xml = (Text64 '@HELPERTASK@').Replace('@DIR@', [Security.SecurityElement]::Escape($dir))
    [IO.File]::WriteAllText($xmlPath, $xml, [Text.Encoding]::Unicode)
    if ((Run-Tool 'schtasks.exe' @('/Create', '/TN', $helperTask, '/XML', $xmlPath, '/F')) -ne 0) { $smu = 0 }
    Remove-Item -LiteralPath $xmlPath -Force
  }
  if ($smu -ne 1) {
    Run-Tool 'schtasks.exe' @('/Delete', '/TN', $helperTask, '/F') | Out-Null
    foreach ($p in $helperNew, $moduleNew) { if (Test-Path -LiteralPath $p) { Remove-Item -LiteralPath $p -Force -ErrorAction SilentlyContinue } }
  }
  if (Test-Path -LiteralPath $dir) { Rename-Item -LiteralPath $dir -NewName "$name.old" }
  try { Rename-Item -LiteralPath $new -NewName $name }
  catch { if (Test-Path -LiteralPath $old) { Rename-Item -LiteralPath $old -NewName $name }; Fail 19 }
  if (Test-Path -LiteralPath $old) { Remove-Item -LiteralPath $old -Recurse -Force -ErrorAction SilentlyContinue }
  Run-Tool 'schtasks.exe' @('/Run', '/TN', $name) | Out-Null
  if ($smu -eq 1) { Run-Tool 'schtasks.exe' @('/Run', '/TN', $helperTask) | Out-Null }
  exit 0
} catch { Fail 19 }
"#;

fn b64(s: &str) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(s.as_bytes())
}

/// Is this the exe of the old visible set-up (`...\LibreHardwareMonitor\LibreHardwareMonitor.exe`)?
fn legacy_exe_ok(p: &Path) -> bool {
    let name_is = |s: Option<&std::ffi::OsStr>, want: &str| s.is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(want));
    plain_absolute(p) && name_is(p.file_name(), EXE) && name_is(p.parent().and_then(Path::file_name), LEGACY_FOLDER)
}

/// The script for one run, or why the values are refused.
pub fn script(plan: &Plan) -> Result<String, SetupErr> {
    let bad = |why: &str| SetupErr::Failed(format!("refused: {why}"));
    let text = |p: &Path| p.to_str().map(str::to_string).ok_or_else(|| bad("a path that is not text"));
    let legacy = match plan.legacy {
        Some(p) if !legacy_exe_ok(p) => return Err(bad("legacy")),
        Some(p) => text(p)?,
        None => String::new(),
    };
    let helper = match (plan.action, plan.helper) {
        (Action::Install, Some(p)) => {
            let exe = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"));
            if !plain_absolute(p) || !exe {
                return Err(bad("helper path"));
            }
            if !valid_secret(plan.helper_sha) {
                return Err(bad("helper hash"));
            }
            text(p)?
        }
        _ => String::new(),
    };
    let helper_sha = if helper.is_empty() { "" } else { plan.helper_sha };
    let (action, zip, config) = match plan.action {
        Action::Install => {
            let zip = plan.zip.ok_or_else(|| bad("no package"))?;
            if !plain_absolute(zip) {
                return Err(bad("package path"));
            }
            if plan.port == 0 {
                return Err(bad("port"));
            }
            if !valid_secret(plan.secret) {
                return Err(bad("secret"));
            }
            ("install", text(zip)?, service_config_xml(plan.port, plan.secret, plan.gpus))
        }
        Action::Remove => ("remove", String::new(), String::new()),
    };
    Ok(SCRIPT
        .replace("@ACTION@", action)
        .replace("@ZIP@", &b64(&zip))
        .replace("@LEGACY@", &b64(&legacy))
        .replace("@SHA@", RELEASE_SHA256)
        .replace("@HELPERSHA@", helper_sha)
        .replace("@HELPERTASK@", &b64(&helper_task_xml(plan.at_boot)))
        .replace("@HELPER@", &b64(&helper))
        .replace("@CONFIG@", &b64(&config))
        .replace("@TASK@", &b64(&task_xml(plan.at_boot))))
}

/// The command line that runs the script file: a few fixed lines (as -EncodedCommand) that read the file, check
/// its SHA-256 against the one it was written with, and run what was checked, from memory (a file changed in
/// between is refused, exit code 90). Only PowerShell's own modules can load.
pub fn bootstrap(script_path: &Path, script: &[u8]) -> Result<String, SetupErr> {
    use base64::Engine;
    let path = script_path.to_str().filter(|_| plain_absolute(script_path)).ok_or_else(|| SetupErr::Failed("refused: script path".into()))?;
    let hash: String = Sha256::digest(script).iter().map(|b| format!("{b:02x}")).collect();
    let command = format!(
        "$env:PSModulePath = [IO.Path]::Combine($PSHOME, 'Modules'); $ProgressPreference = 'SilentlyContinue'; \
         $p = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{}')); $b = [IO.File]::ReadAllBytes($p); \
         $h = -join ([Security.Cryptography.SHA256]::Create().ComputeHash($b) | ForEach-Object {{ $_.ToString('x2') }}); \
         if ($h -ne '{hash}') {{ exit 90 }}; & ([ScriptBlock]::Create([Text.Encoding]::UTF8.GetString($b)))",
        b64(path)
    );
    let utf16: Vec<u8> = command.encode_utf16().flat_map(u16::to_le_bytes).collect();
    Ok(format!(
        "-NoProfile -NonInteractive -ExecutionPolicy Bypass -WindowStyle Hidden -EncodedCommand {}",
        base64::engine::general_purpose::STANDARD.encode(utf16)
    ))
}

/// The script's exit code -> what the UI is told.
pub fn exit_result(code: u32) -> Result<(), SetupErr> {
    match code {
        0 => Ok(()),
        11 => Err(SetupErr::Checksum),
        12 => Err(SetupErr::Package("a file LHM needs is missing".into())),
        13 => Err(SetupErr::Exists),
        14 | 15 => Err(SetupErr::Driver),
        other => Err(SetupErr::Failed(format!("exit code {other}"))),
    }
}

/// Windows' error when the elevated start did not happen: "cancelled by the user" (1223) is a "No" to the
/// administrator prompt.
pub fn start_error(last_error: u32) -> SetupErr {
    const ERROR_CANCELLED: u32 = 1223;
    if last_error == ERROR_CANCELLED { SetupErr::Declined } else { SetupErr::Failed(format!("ShellExecuteEx error {last_error}")) }
}

/// Runs PowerShell (from System32) with administrator rights and waits for it: Windows shows its prompt first.
#[cfg(windows)]
fn run_elevated(arguments: &str, around_prompt: &dyn Fn(bool)) -> Result<u32, SetupErr> {
    use windows::Win32::Foundation::{CloseHandle, GetLastError, WAIT_OBJECT_0};
    use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
    use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
    use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    use windows::core::{PCWSTR, w};
    let mut sys = [0u16; 260];
    let n = unsafe { GetSystemDirectoryW(Some(&mut sys)) } as usize;
    if n == 0 || n >= sys.len() {
        return Err(SetupErr::Unsupported);
    }
    let exe = PathBuf::from(String::from_utf16_lossy(&sys[..n])).join("WindowsPowerShell").join("v1.0").join("powershell.exe");
    let wide = |s: &std::ffi::OsStr| -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        s.encode_wide().chain(std::iter::once(0)).collect()
    };
    let (file, params) = (wide(exe.as_os_str()), wide(std::ffi::OsStr::new(arguments)));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    around_prompt(true);
    let started = unsafe { ShellExecuteExW(&mut info) };
    let last = unsafe { GetLastError() }.0;
    around_prompt(false);
    if started.is_err() || info.hProcess.is_invalid() {
        return Err(start_error(last));
    }
    let mut code = 1u32;
    unsafe {
        let waited = WaitForSingleObject(info.hProcess, ELEVATED_LIMIT.as_millis() as u32);
        let read = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        if waited != WAIT_OBJECT_0 || read.is_err() {
            return Err(SetupErr::Failed("the elevated step did not finish".into()));
        }
    }
    Ok(code)
}

#[cfg(not(windows))]
fn run_elevated(_arguments: &str, _around_prompt: &dyn Fn(bool)) -> Result<u32, SetupErr> {
    Err(SetupErr::Unsupported)
}

/// Writes the script, runs it elevated, deletes it again.
fn elevate(plan: &Plan, around_prompt: &dyn Fn(bool)) -> Result<(), SetupErr> {
    let text = script(plan)?;
    let path = std::env::temp_dir().join(format!("pulsetray-sensors-{}.ps1", std::process::id()));
    std::fs::write(&path, text.as_bytes())?;
    let ran = bootstrap(&path, text.as_bytes()).and_then(|args| run_elevated(&args, around_prompt));
    let _ = std::fs::remove_file(&path);
    exit_result(ran?)
}

// ---------------------------------------------------------------- the steps the UI asks for

/// One set-up step at a time (a second click while the first one downloads).
static RUNNING: AtomicBool = AtomicBool::new(false);

struct Running;

impl Running {
    fn claim() -> Result<Self, SetupErr> {
        if RUNNING.swap(true, Ordering::SeqCst) {
            return Err(SetupErr::Busy);
        }
        Ok(Running)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.store(false, Ordering::SeqCst);
    }
}

/// "Download and Install" (also "Switch to Invisible Mode" and "Repair"): download and check the pinned release,
/// then the one elevated step. PulseTray's old visible set-up, when there is one, is stopped by that step and its
/// folder deleted afterwards. `around_prompt(true / false)` is called right before and after Windows'
/// administrator prompt (the popup must not close for it).
pub fn install(port: u16, around_prompt: impl Fn(bool)) -> Result<(), SetupErr> {
    let _running = Running::claim()?;
    service_dir().ok_or(SetupErr::Unsupported)?;
    let before = state_path().ok_or(SetupErr::Unsupported).map(|p| std::fs::read_to_string(p).ok())?;
    let legacy = legacy_dir().filter(|d| legacy_present(d));
    let legacy_exe = legacy.as_ref().map(|d| d.join(EXE));
    let zip_path = std::env::temp_dir().join(format!("pulsetray-lhm-{}.zip", std::process::id()));
    let fetched = download(RELEASE_URL, &zip_path, RELEASE_SIZE).and_then(|()| verify(&zip_path, RELEASE_SHA256));
    if let Err(e) = fetched {
        let _ = std::fs::remove_file(&zip_path);
        return Err(e);
    }
    let secret = new_secret()?;
    // The SMU helper (smuhelper.rs) only where PulseTray knows the CPU's table: this very exe, by its hash.
    let helper = std::env::current_exe().ok().filter(|p| crate::smu::known_cpu() && plain_absolute(p));
    let helper_sha = helper.as_deref().and_then(|p| sha256_of(p).ok()).unwrap_or_default();
    let helper = helper.filter(|_| valid_secret(&helper_sha));
    // Recorded before the prompt: whatever happens next, the password of what may get installed is known.
    let smu = helper.as_ref().map(|_| env!("CARGO_PKG_VERSION").to_string());
    let gpus = reads_gpus(crate::metrics::has_battery());
    let at_boot = load_state().is_some_and(|s| s.at_boot);
    let mut state = State { mode: Mode::Pending, port, secret: secret.clone(), step: 0, smu, no_gpu: !gpus, on_demand: !at_boot, at_boot };
    let done = save_state(&state).and_then(|()| {
        let plan = Plan {
            action: Action::Install,
            zip: Some(&zip_path),
            legacy: legacy_exe.as_deref(),
            port,
            secret: &secret,
            helper: helper.as_deref(),
            helper_sha: &helper_sha,
            gpus,
            at_boot,
        };
        elevate(&plan, &around_prompt)
    });
    let _ = std::fs::remove_file(&zip_path);
    if let Err(e) = done {
        // the step changes nothing unless it succeeds: the record of what was there before stays
        restore_state(before);
        return Err(e);
    }
    state.mode = Mode::Service;
    let _ = save_state(&state);
    SMU_TRIED.store(tried_now(state.smu.as_deref()), Ordering::Relaxed);
    READS_GPUS.store(gpus, Ordering::Relaxed);
    ON_DEMAND.store(!at_boot, Ordering::Relaxed);
    if !at_boot {
        crate::sensortask::on_session_end(stop_sensors);
    }
    lhm::set_auth(Some(lhm::Auth { secret, step: 0 }));
    if let Some(dir) = legacy {
        finish_legacy(&dir);
    }
    lhm::refresh_install();
    lhm::expect_soon();
    Ok(())
}

/// "Remove" when the feature is switched off: the elevated step for the invisible set-up (and for an old visible
/// one that still runs: it runs elevated, so only that can stop it); an old one that does not run is just deleted.
pub fn remove(around_prompt: impl Fn(bool)) -> Result<(), SetupErr> {
    let _running = Running::claim()?;
    let service = service_dir().is_some_and(|d| present(&d));
    let legacy = legacy_dir().filter(|d| legacy_present(d));
    let legacy_exe = legacy.as_ref().map(|d| d.join(EXE)).filter(|exe| running_from(exe));
    if service || legacy_exe.is_some() {
        let plan = Plan { action: Action::Remove, zip: None, legacy: legacy_exe.as_deref(), port: 0, secret: "", helper: None, helper_sha: "", gpus: false, at_boot: false };
        elevate(&plan, &around_prompt)?;
    }
    if let Some(dir) = legacy {
        finish_legacy(&dir);
    }
    restore_state(None);
    READS_GPUS.store(false, Ordering::Relaxed);
    ON_DEMAND.store(false, Ordering::Relaxed);
    lhm::set_auth(None);
    lhm::refresh_install();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh, empty folder for one test.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pulsetray-lhmsetup-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        dir
    }

    #[test]
    fn what_switching_on_finds_and_what_is_reported() {
        assert_eq!(decide(false, false, false), Setup::Missing);
        assert_eq!(decide(false, false, true), Setup::Reachable, "someone else's LHM: just read it");
        assert_eq!(decide(true, false, false), Setup::Service, "ours, not answering yet: PulseTray starts it");
        assert_eq!(decide(true, false, true), Setup::Service);
        assert_eq!(decide(false, true, true), Setup::Legacy, "the old visible one: read it and offer the switch");
        assert_eq!(decide(false, true, false), Setup::Legacy);
        assert_eq!(decide(true, true, true), Setup::Legacy, "a switch that did not finish is offered again");
        let texts: Vec<String> = [Setup::Reachable, Setup::Legacy, Setup::Service, Setup::Missing].iter().map(|s| serde_json::to_string(s).expect("a text")).collect();
        assert_eq!(texts, ["\"reachable\"", "\"legacy\"", "\"service\"", "\"missing\""]);
        assert_eq!(install_kind(false, false), Install::None);
        assert_eq!(install_kind(true, false), Install::Service);
        assert_eq!(install_kind(false, true), Install::Legacy);
        assert_eq!(install_kind(true, true), Install::Legacy);
    }

    // ---- the old visible set-up

    /// The settings file earlier versions wrote.
    fn old_config(port: u16) -> String {
        let add = |key: &str, value: &str| format!("    <add key=\"{key}\" value=\"{value}\" />\r\n");
        let mut xml = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n<configuration>\r\n  <appSettings>\r\n");
        xml += &add("listenerPort", &port.to_string());
        for key in ["runWebServerMenuItem", "startMinMenuItem", "minTrayMenuItem", "minCloseMenuItem"] {
            xml += &add(key, "true");
        }
        xml += "  </appSettings>\r\n</configuration>\r\n";
        xml
    }

    #[test]
    fn pulsetrays_old_settings_file_is_recognised_also_after_lhm_saved_it() {
        assert!(is_legacy_config(&old_config(8085)));
        assert!(is_legacy_config(&old_config(9000)));
        // LHM saves the keys it read first, then its own, without line breaks of ours
        let saved = "<?xml version=\"1.0\" encoding=\"utf-8\"?><configuration><appSettings><add key=\"listenerPort\" value=\"8085\" /><add key=\"runWebServerMenuItem\" value=\"true\" /><add key=\"startMinMenuItem\" value=\"true\" /><add key=\"minTrayMenuItem\" value=\"true\" /><add key=\"minCloseMenuItem\" value=\"true\" /><add key=\"mainForm.Location.X\" value=\"100\" /><add key=\"listenerIp\" value=\"+\" /></appSettings></configuration>";
        assert!(is_legacy_config(saved));
        // the user's own LHM: its keys come in another order
        let own = "<configuration><appSettings><add key=\"mainForm.Location.X\" value=\"10\" /><add key=\"listenerPort\" value=\"8085\" /><add key=\"runWebServerMenuItem\" value=\"true\" /><add key=\"startMinMenuItem\" value=\"true\" /><add key=\"minTrayMenuItem\" value=\"true\" /><add key=\"minCloseMenuItem\" value=\"true\" /></appSettings></configuration>";
        assert!(!is_legacy_config(own));
        for not in ["", "<configuration/>", "<add key=\"listenerPort\" />", &service_config_xml(8085, &"a".repeat(64), true)] {
            assert!(!is_legacy_config(not), "{not:?}");
        }
        assert_eq!(config_keys("<add key=\"a\" value=\"1\"/><add value=\"x\" key=\"b\" /><add/>"), ["a", "b"]);
    }

    #[test]
    fn the_old_set_up_is_the_program_with_pulsetrays_settings_file() {
        let dir = scratch("legacy");
        assert!(!legacy_present(&dir), "an empty folder");
        std::fs::write(dir.join(CONFIG), old_config(8085)).expect("the settings");
        assert!(!legacy_present(&dir), "no program");
        std::fs::write(dir.join(EXE), b"MZ").expect("the program");
        assert!(legacy_present(&dir));
        // LHM was busy saving: only its backup is there
        std::fs::rename(dir.join(CONFIG), dir.join(format!("{CONFIG}.backup"))).expect("moved");
        assert!(legacy_present(&dir));
        // the user's own settings: not PulseTray's, never touched
        std::fs::remove_file(dir.join(format!("{CONFIG}.backup"))).expect("removed");
        std::fs::write(dir.join(CONFIG), "<configuration><appSettings><add key=\"theme\" value=\"dark\" /></appSettings></configuration>").expect("the user's");
        assert!(!legacy_present(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ---- places

    fn dirs(list: &[&str]) -> Vec<PathBuf> {
        list.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn the_install_folder_must_be_one_only_administrators_can_write_to() {
        let users = dirs(&[r"C:\Users\Öğrenci", r"C:\Users\Öğrenci\AppData\Local", r"C:\Users\Öğrenci\AppData\Roaming", r"C:\Users\Öğrenci\AppData\Local\Temp", r"C:\Users\Public", r"C:\ProgramData"]);
        assert_eq!(safe_service_dir(Path::new(r"C:\Program Files"), &users), Ok(PathBuf::from(r"C:\Program Files\PulseTray Sensors")));
        assert_eq!(safe_service_dir(Path::new(r"D:\Programs"), &users), Ok(PathBuf::from(r"D:\Programs\PulseTray Sensors")));
        for bad in [
            r"C:\Users\Öğrenci\AppData\Local\Programs",
            r"c:\users\öğrenci\appdata\local\programs",
            r"C:/Users/Öğrenci/AppData/Local/Programs",
            r"C:\ProgramData",
            r"C:\Users\Public\Programs",
            r"C:\Users\Öğrenci",
            r"\\server\share\Program Files",
            r"Program Files",
            r"C:\Program Files\..\Users\Öğrenci",
            r"C:\",
            "",
        ] {
            assert!(safe_service_dir(Path::new(bad), &users).is_err(), "{bad:?}");
        }
        // a user folder inside the install folder would be just as bad (a profile on C:\ itself)
        assert!(safe_service_dir(Path::new(r"C:\Program Files"), &dirs(&[r"C:\Program Files\PulseTray Sensors\x"])).is_err());
        assert!(safe_service_dir(Path::new(r"C:\Program Files"), &dirs(&[r"C:\Program"])).is_ok(), "a name that only starts the same is another folder");
        assert!(safe_service_dir(Path::new(r"C:\Program Files"), &dirs(&[""])).is_ok(), "an empty variable is no folder");
    }

    #[test]
    fn this_pcs_install_folder_comes_from_windows_and_is_safe() {
        // read-only: only asks Windows where Program Files is
        let dir = service_dir().expect("Program Files on this PC");
        assert!(dir.ends_with(SERVICE_FOLDER));
        assert!(!user_dirs().iter().any(|u| !u.as_os_str().is_empty() && norm_path(&dir).starts_with(norm_path(u))));
    }

    // ---- the record

    fn fake_protect(b: &[u8]) -> Option<Vec<u8>> {
        Some(b.iter().rev().map(|x| x ^ 0x5a).collect())
    }

    fn fake_unprotect(b: &[u8]) -> Option<Vec<u8>> {
        Some(b.iter().map(|x| x ^ 0x5a).rev().collect())
    }

    #[test]
    fn the_record_keeps_the_secret_only_encrypted() {
        let secret = "0123456789abcdef".repeat(4);
        let s = State { mode: Mode::Service, port: 8085, secret: secret.clone(), step: 7, smu: None, no_gpu: false, on_demand: false, at_boot: false };
        let text = encode_state(&s, fake_protect).expect("encoded");
        assert!(!text.contains(&secret), "{text}");
        assert!(text.contains("\"mode\": \"service\"") && text.contains("\"step\": 7"));
        assert_eq!(decode_state(&text, fake_unprotect), Some(s.clone()));
        // what cannot be decrypted (another user, another PC) or is no secret of ours is no record
        assert_eq!(decode_state(&text, |_| None), None);
        assert_eq!(decode_state(&text, |b| Some(b.to_vec())), None);
        assert_eq!(decode_state("{}", fake_unprotect), None);
        assert_eq!(decode_state("not json", fake_unprotect), None);
        assert_eq!(encode_state(&s, |_| None), None, "nothing is written in the clear when encryption fails");
        let pending = State { mode: Mode::Pending, ..s.clone() };
        assert_eq!(decode_state(&encode_state(&pending, fake_protect).expect("encoded"), fake_unprotect).map(|s| s.mode), Some(Mode::Pending));
        // the version that set the SMU helper up: kept, and a record from before it still reads
        assert!(!text.contains("smu"), "no field while there was no attempt");
        let tried = State { smu: Some("1.0.28".into()), ..s };
        assert_eq!(decode_state(&encode_state(&tried, fake_protect).expect("encoded"), fake_unprotect), Some(tried.clone()));
    }

    #[test]
    fn the_smu_update_is_offered_once_per_pulsetray_version() {
        assert!(tried_now(Some(env!("CARGO_PKG_VERSION"))));
        assert!(!tried_now(Some("0.0.1")), "an attempt of an older version: the new one may try again");
        assert!(!tried_now(None));
        // recorded with every set-up that included the helper, and only then
        let src = include_str!("lhmsetup.rs");
        assert!(src.contains("let smu = helper.as_ref().map(|_| env!(\"CARGO_PKG_VERSION\").to_string());"));
    }

    #[test]
    fn dpapi_round_trips_for_this_user() {
        let secret = new_secret().expect("random");
        assert!(valid_secret(&secret));
        assert_ne!(secret, new_secret().expect("random"), "two passwords are never the same");
        let blob = protect(secret.as_bytes()).expect("encrypted");
        assert!(!blob.windows(secret.len()).any(|w| w == secret.as_bytes()));
        assert_eq!(unprotect(&blob).as_deref(), Some(secret.as_bytes()));
        let mut broken = blob.clone();
        let last = broken.len() - 1;
        broken[last] ^= 1;
        assert_eq!(unprotect(&broken), None);
    }

    #[test]
    fn only_64_hex_digits_are_a_secret() {
        assert!(valid_secret(&"0a".repeat(32)));
        for bad in ["", "abc", &"0A".repeat(32), &"g".repeat(64), &"a".repeat(63), &"a".repeat(65), &format!("{}'", "a".repeat(63))] {
            assert!(!valid_secret(bad), "{bad:?}");
        }
    }

    #[test]
    fn a_laptops_second_graphics_card_may_sleep() {
        assert!(reads_gpus(false) && !reads_gpus(true));
        let secret = "cd".repeat(32);
        assert!(service_config_xml(8085, &secret, reads_gpus(true)).contains("<add key=\"gpuMenuItem\" value=\"false\" />"));
        // A record of an earlier version says nothing about it: LHM reads the cards there.
        let own = State { mode: Mode::Service, port: 8085, secret, step: 0, smu: None, no_gpu: true, on_demand: true, at_boot: false };
        let text = encode_state(&own, |b| Some(b.to_vec())).expect("text");
        assert_eq!(decode_state(&text, |b| Some(b.to_vec())), Some(own.clone()));
        let old = encode_state(&State { no_gpu: false, on_demand: false, ..own.clone() }, |b| Some(b.to_vec())).expect("text");
        assert!(!old.contains("no_gpu") && !decode_state(&old, |b| Some(b.to_vec())).expect("a state").no_gpu);
    }

    // ---- what the elevated step writes

    #[test]
    fn lhms_settings_turn_the_web_server_on_with_a_password_and_no_window_or_tray_icon() {
        let secret = "ab".repeat(32);
        let xml = service_config_xml(8085, &secret, true);
        assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"utf-8\"?>"));
        assert!(xml.contains("<configuration>") && xml.contains("<appSettings>") && xml.trim_end().ends_with("</configuration>"));
        for line in [
            "<add key=\"listenerPort\" value=\"8085\" />",
            "<add key=\"runWebServerMenuItem\" value=\"true\" />",
            "<add key=\"authenticationEnabled\" value=\"true\" />",
            "<add key=\"authenticationUserName\" value=\"pulsetray\" />",
            &format!("<add key=\"authenticationPassword\" value=\"{secret}\" />"),
            "<add key=\"startMinMenuItem\" value=\"true\" />",
            "<add key=\"minTrayMenuItem\" value=\"false\" />",
            "<add key=\"gpuMenuItem\" value=\"true\" />",
            "<add key=\"nicMenuItem\" value=\"false\" />",
            "<add key=\"fanControllerMenuItem\" value=\"false\" />",
        ] {
            assert_eq!(xml.matches(line).count(), 1, "{line}");
        }
        // LHM reads "true" exactly, and a key twice would stop it from starting
        let keys = config_keys(&xml);
        let unique: std::collections::HashSet<&str> = keys.iter().copied().collect();
        assert_eq!(unique.len(), keys.len());
        assert!(!xml.contains("\"True\""));
        assert!(!xml.contains("listenerIp"), "LHM cannot listen on this PC only: no address is written");
        assert!(!keys.contains(&"cpuMenuItem") && !keys.contains(&"hddMenuItem"), "what the tiles use stays on (the default)");
        assert!(service_config_xml(9000, &secret, true).contains("<add key=\"listenerPort\" value=\"9000\" />"));
        assert!(!is_legacy_config(&xml), "never mistaken for the old set-up");
    }

    #[test]
    fn the_task_starts_with_pulsetray_and_at_boot_only_where_that_was_refused() {
        for (own, boot) in [(task_xml(false), task_xml(true)), (helper_task_xml(false), helper_task_xml(true))] {
            assert!(own.contains("<Triggers />") && !own.contains("Trigger>"), "nothing starts it but PulseTray");
            assert!(own.contains("<SecurityDescriptor>D:(A;;FA;;;SY)(A;;FA;;;BA)(A;;GRGX;;;IU)</SecurityDescriptor>"));
            assert!(own.contains("<AllowStartOnDemand>true</AllowStartOnDemand>"));
            assert!(boot.contains("<BootTrigger>\n      <Enabled>true</Enabled>") && !boot.contains("SecurityDescriptor"));
        }
        // nobody but SYSTEM and administrators may write: what runs as SYSTEM cannot be changed
        assert!(!TASK_ACCESS.contains("GA") && !TASK_ACCESS.contains("GW") && TASK_ACCESS.matches("FA;;;").count() == 2);
        let zip = Path::new(r"C:\x\p.zip");
        let secret = "0123456789abcdef".repeat(4);
        let s = script(&Plan { at_boot: true, ..plan(zip, None, &secret) }).expect("a script");
        assert!(s.contains(&b64(&task_xml(true))) && s.contains(&b64(&helper_task_xml(true))));
    }

    #[test]
    fn the_task_runs_as_system_without_a_time_limit() {
        let xml = task_xml(false);
        let doc = xml.replace("encoding=\"UTF-16\"", "encoding=\"UTF-8\"");
        let mut reader = quick_xml::Reader::from_str(&doc);
        let mut depth = 0i32;
        loop {
            match reader.read_event().expect("well-formed XML") {
                quick_xml::events::Event::Start(_) => depth += 1,
                quick_xml::events::Event::End(_) => depth -= 1,
                quick_xml::events::Event::Eof => break,
                _ => {}
            }
        }
        assert_eq!(depth, 0);
        for part in [
            "<UserId>S-1-5-18</UserId>",
            "<RunLevel>HighestAvailable</RunLevel>",
            "<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>",
            "<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>",
            "<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>",
            "<MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>",
            "<Command>\"@DIR@\\LibreHardwareMonitor.exe\"</Command>",
            "<WorkingDirectory>@DIR@</WorkingDirectory>",
            "<URI>\\PulseTray Sensors</URI>",
        ] {
            assert!(xml.contains(part), "{part}");
        }
        assert!(!xml.contains("<Arguments>"), "LHM is started with no arguments at all");
        assert!(!xml.contains("LogonTrigger") && !xml.contains("<GroupId>"), "not in a user's session");
    }

    fn plan<'a>(zip: &'a Path, legacy: Option<&'a Path>, secret: &'a str) -> Plan<'a> {
        Plan { action: Action::Install, zip: Some(zip), legacy, port: 8085, secret, helper: None, helper_sha: "", gpus: true, at_boot: false }
    }

    /// The base64 value a script line carries.
    fn value_of<'a>(script: &'a str, var: &str) -> &'a str {
        let line = script.lines().find(|l| l.starts_with(&format!("${var} = Text64 '"))).expect(var);
        line.split('\'').nth(1).expect("a value")
    }

    fn unb64(s: &str) -> String {
        use base64::Engine;
        String::from_utf8(base64::engine::general_purpose::STANDARD.decode(s).expect("base64")).expect("text")
    }

    #[test]
    fn the_script_carries_the_checked_values_as_base64_only() {
        let secret = "cd".repeat(32);
        let zip = Path::new(r"C:\Users\Öğrenci D'Arc\AppData\Local\Temp\pulsetray-lhm-1.zip");
        let legacy = Path::new(r"C:\Users\Öğrenci D'Arc\AppData\Local\LibreHardwareMonitor\LibreHardwareMonitor.exe");
        let s = script(&plan(zip, Some(legacy), &secret)).expect("a script");
        for token in ["@ACTION@", "@ZIP@", "@LEGACY@", "@SHA@", "@CONFIG@", "@TASK@", "@HELPER@", "@HELPERSHA@", "@HELPERTASK@"] {
            assert!(!s.contains(token), "{token} filled in");
        }
        assert!(s.contains("$action = 'install'"));
        assert!(s.contains(&format!("$sha = '{RELEASE_SHA256}'")));
        assert_eq!(unb64(value_of(&s, "zip")), zip.to_str().expect("text"));
        assert_eq!(unb64(value_of(&s, "legacy")), legacy.to_str().expect("text"));
        // a quote in a user name, the secret, the paths: none of it is in the script as text
        assert!(!s.contains("D'Arc") && !s.contains("Öğrenci") && !s.contains(&secret));
        let config = s.lines().find(|l| l.contains("[Convert]::FromBase64String('") && l.contains("LibreHardwareMonitor.config")).expect("the settings line");
        let config64 = config.split("FromBase64String('").nth(1).and_then(|r| r.split('\'').next()).expect("base64");
        assert_eq!(unb64(config64), service_config_xml(8085, &secret, true));
        let task64 = s.lines().find(|l| l.contains("$xml = (Text64 '")).and_then(|l| l.split('\'').nth(1)).expect("the task line");
        assert_eq!(unb64(task64), task_xml(false));
        // nothing but the six places changes between runs
        let other = script(&plan(Path::new(r"D:\t.zip"), None, &"ef".repeat(32))).expect("a script");
        let differ: Vec<(&str, &str)> = s.lines().zip(other.lines()).filter(|(a, b)| a != b).collect();
        assert_eq!(differ.len(), 3, "zip, legacy, settings: {differ:?}");
        assert_eq!(s.lines().count(), other.lines().count());
    }

    #[test]
    fn the_smu_helper_is_a_checked_copy_of_pulsetray_with_its_own_task() {
        let secret = "cd".repeat(32);
        let sha = "ab".repeat(32);
        let exe = Path::new(r"C:\Users\Öğrenci\AppData\Local\PulseTray\PulseTray.exe");
        let zip = Path::new(r"C:\Temp\x.zip");
        let s = script(&Plan { helper: Some(exe), helper_sha: &sha, ..plan(zip, None, &secret) }).expect("a script");
        assert_eq!(unb64(value_of(&s, "helperFrom")), exe.to_str().expect("text"));
        assert!(s.contains(&format!("$helperSha = '{sha}'")) && !s.contains("Öğrenci"));
        let tasks: Vec<String> = s.lines().filter(|l| l.contains("$xml = (Text64 '")).map(|l| unb64(l.split('\'').nth(1).expect("base64"))).collect();
        assert_eq!(tasks, [task_xml(false), helper_task_xml(false)]);
        // without a helper (another CPU): nothing is copied and an old helper task goes
        let none = script(&plan(zip, None, &secret)).expect("a script");
        assert_eq!(unb64(value_of(&none, "helperFrom")), "");
        assert!(none.contains("$helperSha = ''"));
        assert!(none.contains("if ($smu -ne 1) {\n    Run-Tool 'schtasks.exe' @('/Delete', '/TN', $helperTask, '/F')"));
        // the order: module and copy into the closed folder, the copy checked there, its task only when it matched,
        // started only after the folder is in place
        let at = |part: &str| s.find(part).unwrap_or_else(|| panic!("{part}"));
        assert!(at("'*S-1-5-18:(OI)(CI)F'") < at("Copy-Item -LiteralPath $helperFrom -Destination $helperNew"));
        assert!(at("GetManifestResourceStream('LibreHardwareMonitor.Resources.PawnIo.RyzenSMU.bin')") < at("Copy-Item -LiteralPath $helperFrom"));
        assert!(at("Copy-Item -LiteralPath $helperFrom") < at("if ((SHA256-Of $helperNew) -eq $helperSha) { $smu = 1 }"));
        assert!(at("if ((SHA256-Of $helperNew) -eq $helperSha) { $smu = 1 }") < at("@('/Create', '/TN', $helperTask"));
        assert!(at("@('/Create', '/TN', $helperTask") < at("Rename-Item -LiteralPath $new -NewName $name"));
        assert!(at("Rename-Item -LiteralPath $new -NewName $name") < at("if ($smu -eq 1) { Run-Tool 'schtasks.exe' @('/Run', '/TN', $helperTask)"));
        // a copy that doesn't match is deleted again, never run; the helper is optional (no Fail for it)
        assert!(s.contains("if ($smu -ne 1) { foreach ($p in $helperNew, $moduleNew) {"));
        let helper_part = &s[at("$smu = 0")..at("# The task first")];
        assert!(!helper_part.contains("Fail "), "LHM is set up as before when the helper can't be");
        // it is stopped by its exact path and its task removed with everything else
        assert!(s.contains("Stop-From $helperExe 'PulseTraySensors.exe'"));
        assert!(s.contains("Run-Tool 'schtasks.exe' @('/End', '/TN', $helperTask)"));
        assert!(s.contains("Run-Tool 'schtasks.exe' @('/Delete', '/TN', $helperTask, '/F') | Out-Null\n    if (Test-Path -LiteralPath $old)"), "on removal");
        assert!(s.contains("$helperExe = Join-Path $dir 'PulseTraySensors.exe'") && crate::smuhelper::EXE_NAME == "PulseTraySensors.exe");
        assert!(s.contains("$moduleNew = Join-Path $new 'RyzenSMU.bin'") && crate::smuhelper::MODULE_NAME == "RyzenSMU.bin");
        assert!(s.contains(&format!("$helperTask = '{HELPER_TASK}'")));
    }

    #[test]
    fn the_helpers_task_is_lhms_with_its_own_exe_and_switch() {
        let xml = helper_task_xml(false);
        for part in [
            "<UserId>S-1-5-18</UserId>",
            "<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>",
            "<MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>",
            "<Command>\"@DIR@\\PulseTraySensors.exe\"</Command>\n      <Arguments>--sensor-smu</Arguments>",
            "<WorkingDirectory>@DIR@</WorkingDirectory>",
            "<URI>\\PulseTray Sensors SMU</URI>",
        ] {
            assert!(xml.contains(part), "{part}");
        }
        // everything but the name, the description and the action is LHM's
        let lhm = task_xml(false);
        let without = xml.replace("\n      <Arguments>--sensor-smu</Arguments>", "");
        assert_eq!(without.lines().count(), lhm.lines().count(), "the one <Arguments> line");
        let differ: Vec<(&str, &str)> = lhm.lines().zip(without.lines()).filter(|(a, b)| a != b).collect();
        assert_eq!(differ.len(), 3, "{differ:?}");
    }

    #[test]
    fn values_that_are_not_what_they_should_be_are_refused() {
        let secret = "cd".repeat(32);
        let zip = Path::new(r"C:\Temp\pulsetray-lhm-1.zip");
        assert!(script(&plan(zip, None, &secret)).is_ok());
        for bad_secret in ["", "x", &"CD".repeat(32), &format!("{}'", "c".repeat(63))] {
            assert!(script(&plan(zip, None, bad_secret)).is_err(), "{bad_secret:?}");
        }
        for bad_zip in [r"pulsetray-lhm-1.zip", r"\\server\share\x.zip", r"C:\Temp\..\x.zip", "C:/Temp/x.zip"] {
            assert!(script(&plan(Path::new(bad_zip), None, &secret)).is_err(), "{bad_zip:?}");
        }
        assert!(script(&Plan { zip: None, ..plan(zip, None, &secret) }).is_err());
        assert!(script(&Plan { port: 0, ..plan(zip, None, &secret) }).is_err());
        // the helper: an absolute local exe, with a full hash
        let sha = "ab".repeat(32);
        let helper = |p: &'static str, h: &str| script(&Plan { helper: Some(Path::new(p)), helper_sha: h, ..plan(zip, None, &secret) }).map(|_| ());
        assert!(helper(r"C:\Users\x\AppData\Local\PulseTray\PulseTray.exe", &sha).is_ok());
        for bad in [r"PulseTray.exe", r"\\server\share\PulseTray.exe", r"C:\x\..\PulseTray.exe", r"C:\x\PulseTray.ps1", "C:/x/PulseTray.exe"] {
            assert!(helper(bad, &sha).is_err(), "{bad:?}");
        }
        for bad in ["", "x", &"AB".repeat(32), &format!("{}'", "a".repeat(63))] {
            assert!(helper(r"C:\x\PulseTray.exe", bad).is_err(), "{bad:?}");
        }
        // only the old set-up's exe may be stopped: never another program, never another LHM
        for bad_legacy in [
            r"C:\Windows\System32\svchost.exe",
            r"C:\Tools\LibreHardwareMonitor.exe",
            r"C:\Users\x\AppData\Local\LibreHardwareMonitor\Other.exe",
            r"LibreHardwareMonitor\LibreHardwareMonitor.exe",
            r"C:\Users\x\AppData\Local\LibreHardwareMonitor\..\LibreHardwareMonitor\LibreHardwareMonitor.exe",
        ] {
            assert!(script(&plan(zip, Some(Path::new(bad_legacy)), &secret)).is_err(), "{bad_legacy:?}");
        }
        assert!(script(&plan(zip, Some(Path::new(r"c:\users\x\appdata\local\librehardwaremonitor\librehardwaremonitor.exe")), &secret)).is_ok());
        // removing needs neither a package nor a password
        let rm = script(&Plan { action: Action::Remove, zip: None, legacy: None, port: 0, secret: "", helper: Some(Path::new(r"C:\x\PulseTray.exe")), helper_sha: "", gpus: false, at_boot: false })
            .expect("a script");
        assert_eq!(unb64(value_of(&rm, "helperFrom")), "", "removing copies nothing");
        assert!(rm.contains("$action = 'remove'"));
        assert_eq!(unb64(value_of(&rm, "zip")), "");
    }

    #[test]
    fn the_script_only_does_what_it_says() {
        let s = script(&plan(Path::new(r"C:\Temp\x.zip"), None, &"cd".repeat(32))).expect("a script");
        // Windows' own tools by their full path; nothing that can be reached through a writable folder
        assert!(s.contains("& (Join-Path $sys $file) @arguments"));
        for call in ["Run-Tool 'schtasks.exe'", "Run-Tool 'icacls.exe'"] {
            assert!(s.contains(call), "{call}");
        }
        assert!(!s.contains("Invoke-Expression") && !s.contains("iex ") && !s.contains("Invoke-WebRequest") && !s.contains("DownloadFile"));
        assert!(!s.to_lowercase().contains("netsh") && !s.contains("Set-NetFirewall") && !s.contains("New-NetFirewall"), "the firewall is never touched");
        assert!(!s.contains("Set-ItemProperty") && !s.contains("New-ItemProperty"), "no registry writes of its own");
        // stops LHM only by its exact path
        assert!(s.contains("$p.ExecutablePath -eq $path"));
        assert!(s.contains("[Diagnostics.Process]::EnterDebugMode()"), "a SYSTEM process can be ended too");
        assert!(!s.contains("taskkill") && !s.contains("Stop-Process -Name"));
        // the package is checked where only administrators can write, before it is unpacked
        let copy = s.find("Copy-Item -LiteralPath $zip -Destination $pkg").expect("copied");
        let check = s.find("if ($hash -ne $sha) { Fail 11 }").expect("checked");
        let unpack = s.find("ExtractToDirectory($pkg, $new)").expect("unpacked");
        assert!(copy < check && check < unpack);
        // the folder is closed to users before anything goes into it
        assert!(s.find("'*S-1-5-18:(OI)(CI)F'").expect("acl") < copy);
        // PawnIO only from the checked package, silently, and LHM's task only after it is there
        assert!(s.contains("-ArgumentList '-install' -Wait") && s.contains("-ArgumentList '-uninstall' -Wait"));
        assert!(!s.contains("-silent") && !s.contains("PawnIO_setup.exe' -WindowStyle"));
        assert!(s.find("Fail 15").expect("pawnio") < s.find("'/Create'").expect("task"));
        // a folder that is not PulseTray's is never changed
        assert!(s.contains("if ((Test-Path -LiteralPath $dir) -and -not (Ours $dir)) { exit 13 }"));
        // giving up: the helper's task never outlives its exe; copied streams are closed whatever happens
        let fail = &s[s.find("function Fail(").expect("Fail")..s.find("\ntry {").expect("the body")];
        assert!(fail.contains("Run-Tool 'schtasks.exe' @('/Delete', '/TN', $helperTask, '/F')"), "{fail}");
        assert!(s.contains("try { $res.CopyTo($out) } finally { $out.Close() }"));
        assert_eq!(s.matches("$res.CopyTo(").count(), 1, "only through Save-Stream");
        assert_eq!(s.matches("Save-Stream $res ").count(), 2, "PawnIO's set-up and the RyzenSMU module");
    }

    #[test]
    fn the_command_line_checks_the_script_before_it_runs_it() {
        use base64::Engine;
        let script = b"exit 0";
        let path = Path::new(r"C:\Users\Öğrenci\AppData\Local\Temp\pulsetray-sensors-1.ps1");
        let args = bootstrap(path, script).expect("a command line");
        assert!(args.starts_with("-NoProfile -NonInteractive -ExecutionPolicy Bypass -WindowStyle Hidden -EncodedCommand "));
        let encoded = args.rsplit(' ').next().expect("the command");
        let raw = base64::engine::general_purpose::STANDARD.decode(encoded).expect("base64");
        let units: Vec<u16> = raw.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let command = String::from_utf16(&units).expect("UTF-16");
        let hash: String = Sha256::digest(script).iter().map(|b| format!("{b:02x}")).collect();
        assert!(command.starts_with("$env:PSModulePath = [IO.Path]::Combine($PSHOME, 'Modules');"), "only PowerShell's own modules");
        assert!(command.contains(&format!("if ($h -ne '{hash}') {{ exit 90 }}")));
        assert!(command.contains(&b64(path.to_str().expect("text"))) && !command.contains("Öğrenci"));
        assert!(args.len() < 2048, "short: the script itself is in the file");
        assert!(bootstrap(Path::new("relative.ps1"), script).is_err());
    }

    #[test]
    fn every_exit_code_and_a_declined_prompt_has_a_code_for_the_ui() {
        assert_eq!(exit_result(0), Ok(()));
        assert_eq!(exit_result(11), Err(SetupErr::Checksum));
        assert!(matches!(exit_result(12), Err(SetupErr::Package(_))));
        assert_eq!(exit_result(13), Err(SetupErr::Exists));
        assert_eq!(exit_result(14), Err(SetupErr::Driver));
        assert_eq!(exit_result(15), Err(SetupErr::Driver));
        for other in [1, 16, 17, 18, 19, 90, 259] {
            assert!(matches!(exit_result(other), Err(SetupErr::Failed(_))), "{other}");
        }
        assert_eq!(start_error(1223), SetupErr::Declined);
        assert!(matches!(start_error(2), SetupErr::Failed(_)));
        let all = [
            SetupErr::Busy,
            SetupErr::Unsupported,
            SetupErr::Network("x".into()),
            SetupErr::Checksum,
            SetupErr::Exists,
            SetupErr::Package("x".into()),
            SetupErr::Write("x".into()),
            SetupErr::Declined,
            SetupErr::Driver,
            SetupErr::Failed("x".into()),
        ];
        let codes: Vec<&str> = all.iter().map(SetupErr::code).collect();
        assert_eq!(codes, ["busy", "unsupported", "network", "checksum", "exists", "package", "write", "declined", "driver", "failed"]);
        assert_eq!(SetupErr::from(std::io::Error::other("disk full")).code(), "write");
        // the claim is given once and comes back when its holder is done
        let first = Running::claim().expect("free");
        assert_eq!(Running::claim().err(), Some(SetupErr::Busy));
        drop(first);
        assert!(Running::claim().is_ok());
    }

    // ---- the package

    #[test]
    fn the_pinned_release_is_one_https_address_on_github_with_a_full_hash() {
        assert!(RELEASE_URL.starts_with("https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/releases/download/v0.9.6/"));
        assert!(RELEASE_URL.ends_with("/LibreHardwareMonitor.zip"));
        assert_eq!(RELEASE_SIZE, 6_632_626);
        assert_eq!(RELEASE_SHA256.len(), 64);
        assert!(RELEASE_SHA256.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
    }

    #[test]
    fn a_matching_sha256_passes_and_the_file_stays() {
        let dir = scratch("sha-ok");
        let file = dir.join("package.zip");
        std::fs::write(&file, b"abc").expect("a file");
        // the well-known SHA-256 of "abc"
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(sha256_of(&file).expect("a hash"), abc);
        assert_eq!(verify(&file, abc), Ok(()));
        assert_eq!(verify(&file, &abc.to_uppercase()), Ok(()), "hex in capitals is the same hash");
        assert!(file.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_wrong_sha256_fails_and_the_file_is_deleted() {
        let dir = scratch("sha-bad");
        let file = dir.join("package.zip");
        // one byte off, a truncated hash, no hash, the pinned hash for other content
        for wrong in ["ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ae", "ba7816bf", "", RELEASE_SHA256] {
            std::fs::write(&file, b"abc").expect("a file");
            assert_eq!(verify(&file, wrong), Err(SetupErr::Checksum), "{wrong:?}");
            assert!(!file.exists(), "deleted on the spot: {wrong:?}");
        }
        assert_eq!(verify(&dir.join("missing.zip"), RELEASE_SHA256), Err(SetupErr::Checksum), "no file is no match either");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

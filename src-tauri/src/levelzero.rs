#![allow(unsafe_op_in_unsafe_fn)]
//! Intel graphics (Arc cards and integrated GPUs): why the card runs below its full clock, from oneAPI Level Zero's
//! System Resource Management ("Sysman"). `ze_loader.dll` comes with Intel's graphics driver; it is loaded on first
//! use and never needed: without it (any PC without an Intel GPU driver) the answer is simply "not known".
//!
//! `zesFrequencyGetState` reports, per frequency domain, `throttleReasons`: "the reasons that the frequency is being
//! limited by the hardware" (`ZES_FREQ_THROTTLE_REASON_FLAG_*`, zes_api.h). Only the GPU core's domains count (not the
//! memory's or media's).
//!
//! **Crash guard.** Level Zero runs a good deal of the driver's code inside PulseTray. Before its first call of a run
//! (`zesInit` and the device list) a marker file goes into PulseTray's data folder, and it is removed when that
//! came back. A marker of a PulseTray that is not running any more means the call never came back (it crashed in
//! it): Level Zero is then switched off for good on this PC (`levelzero.off`; the cards' `limit_source` is "off",
//! which Settings and the command line show).

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};

/// `ZES_FREQ_THROTTLE_REASON_FLAG_*` and the names PulseTray shows for them (the same words as NVIDIA's, gpusensors.rs).
/// `SW_RANGE` (1 << 5: "throttled due to software supplied frequency range", a clock range someone set) is a
/// setting, not a limit, like NVML's applications clocks: left out.
const ZE_LIMITS: [(u32, &str); 9] = [
    (1 << 0, "power"),      // AVE_PWR_CAP: average power excursion (PL1)
    (1 << 1, "power"),      // BURST_PWR_CAP: burst power excursion (PL2)
    (1 << 9, "power"),      // POWER: power constraints
    (1 << 2, "current"),    // CURRENT_LIMIT: current excursion (PL4)
    (1 << 3, "thermal"),    // THERMAL_LIMIT: thermal excursion (T > TjMax)
    (1 << 8, "thermal"),    // THERMAL: thermal conditions
    (1 << 7, "voltage"),    // VOLTAGE: voltage excursion
    (1 << 4, "powerBrake"), // PSU_ALERT: the power supply asserts
    (1 << 6, "dependency"), // HW_RANGE: a sub block that has a lower frequency
];

/// The limit reasons of a `throttleReasons` mask, each named once (unknown bits are left out, not guessed).
pub fn ze_limit_reasons(mask: u32) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for (bit, name) in ZE_LIMITS {
        if mask & bit != 0 && !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

type H = *mut c_void;

const ZES_STRUCTURE_TYPE_PCI_PROPERTIES: u32 = 0x2;
const ZES_STRUCTURE_TYPE_FREQ_PROPERTIES: u32 = 0x9;
const ZES_STRUCTURE_TYPE_FREQ_STATE: u32 = 0x1b;
const ZES_FREQ_DOMAIN_GPU: u32 = 0;
const ZES_INIT_FLAG_GPU_ONLY: u32 = 1;

#[repr(C)]
#[derive(Default)]
struct PciAddress {
    domain: u32,
    bus: u32,
    device: u32,
    function: u32,
}

#[repr(C)]
#[derive(Default)]
struct PciSpeed {
    generation: i32,
    width: i32,
    max_bandwidth: i64,
}

/// `zes_pci_properties_t`.
#[repr(C)]
struct PciProps {
    stype: u32,
    next: *mut c_void,
    address: PciAddress,
    max_speed: PciSpeed,
    have_bandwidth_counters: u8,
    have_packet_counters: u8,
    have_replay_counters: u8,
}

/// `zes_freq_properties_t`.
#[repr(C)]
struct FreqProps {
    stype: u32,
    next: *mut c_void,
    kind: u32,
    on_subdevice: u8,
    subdevice_id: u32,
    can_control: u8,
    is_throttle_event_supported: u8,
    min: f64,
    max: f64,
}

/// `zes_freq_state_t`.
#[repr(C)]
struct FreqState {
    stype: u32,
    next: *const c_void,
    current_voltage: f64,
    request: f64,
    tdp: f64,
    efficient: f64,
    actual: f64,
    throttle_reasons: u32,
}

type FnInit = unsafe extern "C" fn(u32) -> u32;
type FnDrivers = unsafe extern "C" fn(*mut u32, *mut H) -> u32;
type FnDevices = unsafe extern "C" fn(H, *mut u32, *mut H) -> u32;
type FnPci = unsafe extern "C" fn(H, *mut PciProps) -> u32;
type FnFreqs = unsafe extern "C" fn(H, *mut u32, *mut H) -> u32;
type FnFreqProps = unsafe extern "C" fn(H, *mut FreqProps) -> u32;
type FnFreqState = unsafe extern "C" fn(H, *mut FreqState) -> u32;

struct Ze {
    state: FnFreqState,
    /// Per card: its PCI address (bus, device, function) and its GPU frequency domains.
    cards: Vec<((u32, u32, u32), Vec<H>)>,
}

// Level Zero handles are thread-safe to use; they are only used under the mutex below.
unsafe impl Send for Ze {}

unsafe fn sym<T: Copy>(lib: HMODULE, name: &[u8]) -> Option<T> {
    let p = GetProcAddress(lib, windows::core::PCSTR(name.as_ptr()))?;
    Some(std::mem::transmute_copy::<_, T>(&p))
}

/// A count-then-fill list call (`zes*Get` / `zesDeviceEnum*`), capped at `max`.
unsafe fn list(call: impl Fn(*mut u32, *mut H) -> u32, max: u32) -> Vec<H> {
    let mut n = 0u32;
    if call(&mut n, std::ptr::null_mut()) != 0 || n == 0 {
        return Vec::new();
    }
    let mut n = n.min(max);
    let mut out: Vec<H> = vec![std::ptr::null_mut(); n as usize];
    if call(&mut n, out.as_mut_ptr()) != 0 {
        return Vec::new();
    }
    out.truncate(n as usize);
    out
}

fn load() -> Option<Ze> {
    unsafe {
        let wide: Vec<u16> = "ze_loader.dll".encode_utf16().chain(std::iter::once(0)).collect();
        // Stays loaded for the rest of the run (the handles live in it). From System32 only, where Intel's driver
        // puts it: never a file of that name from the current folder or PATH.
        let lib = LoadLibraryExW(PCWSTR(wide.as_ptr()), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        // zesInit (Level Zero 1.5+); an older loader has no Sysman of its own to start: nothing then.
        let init: FnInit = sym(lib, b"zesInit\0")?;
        let drivers: FnDrivers = sym(lib, b"zesDriverGet\0")?;
        let devices: FnDevices = sym(lib, b"zesDeviceGet\0")?;
        let pci: FnPci = sym(lib, b"zesDevicePciGetProperties\0")?;
        let freqs: FnFreqs = sym(lib, b"zesDeviceEnumFrequencyDomains\0")?;
        let freq_props: FnFreqProps = sym(lib, b"zesFrequencyGetProperties\0")?;
        let state: FnFreqState = sym(lib, b"zesFrequencyGetState\0")?;
        if init(ZES_INIT_FLAG_GPU_ONLY) != 0 {
            return None;
        }
        let mut cards = Vec::new();
        for d in list(|n, h| drivers(n, h), 8) {
            for dev in list(|n, h| devices(d, n, h), 16) {
                let mut p = PciProps { stype: ZES_STRUCTURE_TYPE_PCI_PROPERTIES, next: std::ptr::null_mut(), address: PciAddress::default(), max_speed: PciSpeed::default(), have_bandwidth_counters: 0, have_packet_counters: 0, have_replay_counters: 0 };
                if pci(dev, &mut p) != 0 {
                    continue;
                }
                let gpu: Vec<H> = list(|n, h| freqs(dev, n, h), 16)
                    .into_iter()
                    .filter(|f| {
                        let mut fp = FreqProps { stype: ZES_STRUCTURE_TYPE_FREQ_PROPERTIES, next: std::ptr::null_mut(), kind: u32::MAX, on_subdevice: 0, subdevice_id: 0, can_control: 0, is_throttle_event_supported: 0, min: 0.0, max: 0.0 };
                        freq_props(*f, &mut fp) == 0 && fp.kind == ZES_FREQ_DOMAIN_GPU
                    })
                    .collect();
                if !gpu.is_empty() {
                    cards.push(((p.address.bus, p.address.device, p.address.function), gpu));
                }
            }
        }
        Some(Ze { state, cards })
    }
}

struct Slot {
    ze: Option<Ze>,
    retry_at: Option<Instant>,
}

static ZE: Mutex<Slot> = Mutex::new(Slot { ze: None, retry_at: None });
const RETRY: Duration = Duration::from_secs(60);

/// The guard's files (see the module documentation): `levelzero.<pid>.pending` while a run's first calls are under
/// way, `levelzero.off` once Level Zero is switched off on this PC.
const OFF_FILE: &str = "levelzero.off";

fn pending_name(pid: u32) -> String {
    format!("levelzero.{pid}.pending")
}

fn pending_pid(name: &str) -> Option<u32> {
    name.strip_prefix("levelzero.")?.strip_suffix(".pending")?.parse().ok()
}

/// Level Zero was switched off on this PC (this run found it so).
static OFF: AtomicBool = AtomicBool::new(false);

/// Before a run's first calls into Level Zero (in `dir`, PulseTray's data folder; None: no guard): false when it
/// is switched off, or now gets switched off because a PulseTray that is gone (`alive` says which pids still run)
/// left its marker. Otherwise this run's marker (`pid`) is written and the calls may go ahead.
pub fn guard_enter(dir: Option<&Path>, pid: u32, alive: impl Fn(u32) -> bool) -> bool {
    let Some(dir) = dir else { return true };
    if dir.join(OFF_FILE).exists() {
        return false;
    }
    let crashed = std::fs::read_dir(dir).into_iter().flatten().flatten().any(|e| {
        let name = e.file_name().to_string_lossy().into_owned();
        pending_pid(&name).is_some_and(|p| p != pid && !alive(p))
    });
    if crashed {
        let _ = std::fs::write(dir.join(OFF_FILE), "Level Zero did not come back from its first call: switched off on this PC.\r\n");
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if pending_pid(&e.file_name().to_string_lossy()).is_some_and(|p| !alive(p)) {
                let _ = std::fs::remove_file(e.path());
            }
        }
        return false;
    }
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(dir.join(pending_name(pid)), "");
    true
}

/// The calls came back (with or without a Level Zero to use): the marker goes.
pub fn guard_leave(dir: Option<&Path>, pid: u32) {
    if let Some(dir) = dir {
        let _ = std::fs::remove_file(dir.join(pending_name(pid)));
    }
}

/// Level Zero is switched off on this PC (after it crashed PulseTray once).
pub fn switched_off() -> bool {
    OFF.load(Ordering::Relaxed)
}

/// PulseTray's data folder (`%APPDATA%\com.pulsetray.app`, the app's and the command line's alike).
#[cfg(windows)]
fn data_dir() -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_RoamingAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_RoamingAppData, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(|d| PathBuf::from(d).join(crate::tektik::APP_ID))
    }
}

#[cfg(not(windows))]
fn data_dir() -> Option<PathBuf> {
    None
}

/// Is a process with this id running?
#[cfg(windows)]
fn alive(pid: u32) -> bool {
    use windows::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        let mut code = 0u32;
        let running = GetExitCodeProcess(h, &mut code).is_ok() && code == STILL_ACTIVE.0 as u32;
        let _ = CloseHandle(h);
        running
    }
}

#[cfg(not(windows))]
fn alive(_pid: u32) -> bool {
    false
}

/// `load` inside the guard.
fn guarded_load() -> Option<Ze> {
    let dir = data_dir();
    let pid = std::process::id();
    if !guard_enter(dir.as_deref(), pid, alive) {
        OFF.store(true, Ordering::Relaxed);
        return None;
    }
    let ze = load();
    guard_leave(dir.as_deref(), pid);
    ze
}

/// Why the Intel GPU at this PCI address runs below its full clock: Some(reasons) (empty = nothing limits it), None
/// without Level Zero Sysman or a card it knows.
pub fn limit_reasons(pci: (u32, u32, u32)) -> Option<Vec<&'static str>> {
    let mut slot = ZE.lock().ok()?;
    if slot.ze.is_none() {
        if switched_off() || slot.retry_at.is_some_and(|t| Instant::now() < t) {
            return None;
        }
        slot.ze = guarded_load();
        if slot.ze.is_none() {
            slot.retry_at = Some(Instant::now() + RETRY);
            return None;
        }
    }
    let ze = slot.ze.as_ref()?;
    let (_, domains) = ze.cards.iter().find(|(p, _)| *p == pci)?;
    let mut mask = 0u32;
    let mut read = false;
    for f in domains {
        let mut s = FreqState { stype: ZES_STRUCTURE_TYPE_FREQ_STATE, next: std::ptr::null(), current_voltage: 0.0, request: 0.0, tdp: 0.0, efficient: 0.0, actual: 0.0, throttle_reasons: 0 };
        if unsafe { (ze.state)(*f, &mut s) } == 0 {
            mask |= s.throttle_reasons;
            read = true;
        }
    }
    read.then(|| ze_limit_reasons(mask))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sysman_throttle_flags_get_nvidias_words() {
        assert_eq!(ze_limit_reasons(0), Vec::<&str>::new());
        assert_eq!(ze_limit_reasons(1 << 0), ["power"], "PL1");
        assert_eq!(ze_limit_reasons(1 << 1 | 1 << 0 | 1 << 9), ["power"], "PL1, PL2 and power: named once");
        assert_eq!(ze_limit_reasons(1 << 2), ["current"]);
        assert_eq!(ze_limit_reasons(1 << 3 | 1 << 8), ["thermal"]);
        assert_eq!(ze_limit_reasons(1 << 4), ["powerBrake"], "the power supply asserts");
        assert_eq!(ze_limit_reasons(1 << 6), ["dependency"]);
        assert_eq!(ze_limit_reasons(1 << 7), ["voltage"]);
        assert_eq!(ze_limit_reasons(1 << 5), Vec::<&str>::new(), "a software clock range is a setting");
        assert_eq!(ze_limit_reasons(1 << 0 | 1 << 3 | 1 << 20), ["power", "thermal"], "unknown bits left out");
    }

    #[test]
    fn a_first_call_that_never_came_back_switches_level_zero_off_for_good() {
        let dir = std::env::temp_dir().join(format!("pt_levelzero_guard_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let d = Some(dir.as_path());
        let nobody = |_: u32| false;
        // a normal run: the marker is there only while the calls are under way
        assert!(guard_enter(d, 100, nobody));
        assert!(dir.join("levelzero.100.pending").exists());
        guard_leave(d, 100);
        assert!(!dir.join("levelzero.100.pending").exists());
        assert!(guard_enter(d, 101, nobody), "the next run goes ahead");
        // another PulseTray (the command line next to the app) in its first calls right now: not a crash
        assert!(guard_enter(d, 102, |p| p == 101));
        guard_leave(d, 102);
        // 101 never came back and is gone: off, for this run and every later one
        assert!(!guard_enter(d, 103, nobody));
        assert!(dir.join(OFF_FILE).exists());
        assert!(!dir.join("levelzero.101.pending").exists(), "the evidence is used up");
        assert!(!guard_enter(d, 104, nobody), "off stays off");
        assert!(!dir.join("levelzero.104.pending").exists(), "no call, no marker");
        // without a data folder there is no guard
        assert!(guard_enter(None, 1, nobody));
        assert_eq!(pending_pid("levelzero.42.pending"), Some(42));
        for other in ["levelzero.off", "levelzero..pending", "levelzero.x.pending", "ze.42.pending"] {
            assert_eq!(pending_pid(other), None, "{other}");
        }
        let _ = std::fs::remove_dir_all(&dir);
        // the library comes from System32 only, and the guard is around the first calls
        let src = include_str!("levelzero.rs");
        let code = &src[..src.find("#[cfg(test)]").expect("tests")];
        assert!(code.contains("LoadLibraryExW(PCWSTR(wide.as_ptr()), None, LOAD_LIBRARY_SEARCH_SYSTEM32)"));
        assert!(!code.contains("LoadLibraryW("));
        assert!(code.contains("slot.ze = guarded_load();"));
        let adl = include_str!("adl.rs");
        assert!(adl.contains("LOAD_LIBRARY_SEARCH_SYSTEM32") && !adl.contains("LoadLibraryW("));
    }

    #[test]
    fn the_structs_have_the_c_layout() {
        assert_eq!(std::mem::size_of::<PciProps>(), 56);
        assert_eq!(std::mem::size_of::<FreqProps>(), 48);
        assert_eq!(std::mem::offset_of!(FreqProps, min), 32);
        assert_eq!(std::mem::size_of::<FreqState>(), 64);
        assert_eq!(std::mem::offset_of!(FreqState, throttle_reasons), 56);
    }

    #[test]
    #[ignore = "reads this machine's Intel GPUs through Level Zero (read-only): run with --ignored --nocapture"]
    fn live_level_zero() {
        match load() {
            None => println!("no Level Zero Sysman here (ze_loader.dll missing or no Intel GPU)"),
            Some(z) => {
                for (pci, d) in &z.cards {
                    println!("{pci:?}: {} GPU domains", d.len());
                }
            }
        }
    }
}

#![allow(unsafe_op_in_unsafe_fn)]
//! AMD graphics: why the card runs below its full clock, from AMD's display library (ADL, `atiadlxx.dll`, installed
//! with every AMD graphics driver; loaded on first use, never needed).
//!
//! ADL's performance log ("PMLog", `ADL2_New_QueryPMLogData_Get`) has a throttler status sensor,
//! `ADL_PMLOG_THROTTLER_STATUS` (35): "a bit map of GPU throttle information; if a bit is set, the bit represented
//! type of throttling occurred in the last metrics sampling period". The ADL SDK names its bits in
//! `ADL_THROTTLE_NOTIFICATION`: power (1 << 0), thermal (1 << 1), current (1 << 2). Only those are read; any other
//! bit has no published meaning and is left out. A driver that doesn't report the sensor gives nothing: no reason is
//! ever worked out from temperatures or power instead.
//!
//! Only separate cards are asked. For the graphics built into a processor the same field doesn't hold what its names
//! say: a Ryzen 5 7520U's reported "thermal" at 54 °C while running at its full 1.9 GHz, and a Ryzen 9600X's stays 0
//! with the chip held at its power limit. (The firmware of those chips has a mask of its own, in which bit 1 is a power
//! limit; that the driver hands that one on is likely, not known.) So there it says nothing.
//!
//! ADL lists every adapter several times (once per display output); the card is found by its PCI address, the same
//! one Windows gives its LUID (gpusensors.rs `pci_address`).

use std::ffi::c_void;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::Win32::System::Memory::{GetProcessHeap, HeapAlloc, HEAP_ZERO_MEMORY};

/// `ADL_PMLOG_THROTTLER_STATUS`, and the bits `ADL_THROTTLE_NOTIFICATION` names (ADL SDK 18, adl_defines.h).
pub const PMLOG_THROTTLER_STATUS: usize = 35;
const ADL_THROTTLE: [(u32, &str); 3] = [(1 << 0, "power"), (1 << 1, "thermal"), (1 << 2, "current")];
/// `ADL2_Adapter_ASICFamilyType_Get`'s flags: a separate card, graphics built into a chipset or a processor.
const ADL_ASIC_DISCRETE: i32 = 1 << 0;
const ADL_ASIC_INTEGRATED: i32 = 1 << 1;
const ADL_ASIC_FUSION: i32 = 1 << 5;
const ADL_PMLOG_MAX_SENSORS: usize = 256;
const ADL_MAX_PATH: usize = 256;

/// The limit reasons of a throttler status value (bits without a published meaning are left out, not guessed).
pub fn adl_limit_reasons(bits: u32) -> Vec<&'static str> {
    ADL_THROTTLE.iter().filter(|(b, _)| bits & b != 0).map(|(_, n)| *n).collect()
}

/// Is this a separate card? `types` are the flags ADL gives, `valids` which of them it knows; anything but a clear yes
/// is a no (see the top of this file).
fn separate_card(types: i32, valids: i32) -> bool {
    let known = types & valids;
    known & ADL_ASIC_DISCRETE != 0 && known & (ADL_ASIC_INTEGRATED | ADL_ASIC_FUSION) == 0
}

/// `AdapterInfo` of adl_structures.h, Windows layout (1572 bytes).
#[repr(C)]
struct AdapterInfo {
    size: i32,
    index: i32,
    udid: [u8; ADL_MAX_PATH],
    bus: i32,
    device: i32,
    function: i32,
    vendor: i32,
    name: [u8; ADL_MAX_PATH],
    display: [u8; ADL_MAX_PATH],
    present: i32,
    exist: i32,
    driver_path: [u8; ADL_MAX_PATH],
    driver_path_ext: [u8; ADL_MAX_PATH],
    pnp: [u8; ADL_MAX_PATH],
    os_display_index: i32,
}

const _: () = assert!(std::mem::size_of::<AdapterInfo>() == 1572);

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SingleSensor {
    supported: i32,
    value: i32,
}

/// `ADLPMLogDataOutput`.
#[repr(C)]
struct PmLog {
    size: i32,
    sensors: [SingleSensor; ADL_PMLOG_MAX_SENSORS],
}

/// The throttler status of one PMLog answer: None when the driver doesn't report the sensor.
fn throttler_status(log: &PmLog) -> Option<u32> {
    let s = log.sensors.get(PMLOG_THROTTLER_STATUS)?;
    (s.supported != 0).then_some(s.value as u32)
}

type Malloc = unsafe extern "system" fn(i32) -> *mut c_void;
type FnCreate = unsafe extern "system" fn(Malloc, i32, *mut *mut c_void) -> i32;
type FnCount = unsafe extern "system" fn(*mut c_void, *mut i32) -> i32;
type FnInfo = unsafe extern "system" fn(*mut c_void, *mut AdapterInfo, i32) -> i32;
type FnFamily = unsafe extern "system" fn(*mut c_void, i32, *mut i32, *mut i32) -> i32;
type FnPmLog = unsafe extern "system" fn(*mut c_void, i32, *mut PmLog) -> i32;
type FnDestroy = unsafe extern "system" fn(*mut c_void) -> i32;

/// ADL hands out memory it allocates through this (none of the calls used here keep any).
unsafe extern "system" fn adl_alloc(size: i32) -> *mut c_void {
    match GetProcessHeap() {
        Ok(heap) if size > 0 => HeapAlloc(heap, HEAP_ZERO_MEMORY, size as usize),
        _ => std::ptr::null_mut(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Card {
    /// ADL's adapter index.
    index: i32,
    /// PCI bus / device / function.
    pci: (u32, u32, u32),
    /// A separate card (`separate_card`): only its throttler status means what it says.
    separate: bool,
}

struct Adl {
    ctx: *mut c_void,
    pmlog: FnPmLog,
    /// One entry per card, those with a screen on them first.
    adapters: Vec<Card>,
}

// The context is only used under the mutex below.
unsafe impl Send for Adl {}

unsafe fn sym<T: Copy>(lib: HMODULE, name: &[u8]) -> Option<T> {
    let p = GetProcAddress(lib, windows::core::PCSTR(name.as_ptr()))?;
    Some(std::mem::transmute_copy::<_, T>(&p))
}

fn load() -> Option<Adl> {
    unsafe {
        let wide: Vec<u16> = "atiadlxx.dll".encode_utf16().chain(std::iter::once(0)).collect();
        // The library stays loaded for the rest of the run (the context lives in it). From System32 only, where AMD's
        // driver puts it: never a file of that name from the current folder or PATH.
        let lib = LoadLibraryExW(PCWSTR(wide.as_ptr()), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let create: FnCreate = sym(lib, b"ADL2_Main_Control_Create\0")?;
        let count: FnCount = sym(lib, b"ADL2_Adapter_NumberOfAdapters_Get\0")?;
        let info: FnInfo = sym(lib, b"ADL2_Adapter_AdapterInfo_Get\0")?;
        let pmlog: FnPmLog = sym(lib, b"ADL2_New_QueryPMLogData_Get\0")?;
        let destroy: FnDestroy = sym(lib, b"ADL2_Main_Control_Destroy\0")?;
        let family: Option<FnFamily> = sym(lib, b"ADL2_Adapter_ASICFamilyType_Get\0");
        let mut ctx: *mut c_void = std::ptr::null_mut();
        if create(adl_alloc, 1, &mut ctx) != 0 || ctx.is_null() {
            return None;
        }
        // a context that is not kept (no adapters, a failed list) is given back: load() is tried again every minute
        let give_up = |ctx: *mut c_void| {
            destroy(ctx);
            None
        };
        let mut n = 0i32;
        if count(ctx, &mut n) != 0 || !(1..=64).contains(&n) {
            return give_up(ctx);
        }
        let mut list: Vec<AdapterInfo> = (0..n).map(|_| std::mem::zeroed()).collect();
        for a in list.iter_mut() {
            a.size = std::mem::size_of::<AdapterInfo>() as i32;
        }
        let bytes = (std::mem::size_of::<AdapterInfo>() * list.len()) as i32;
        if info(ctx, list.as_mut_ptr(), bytes) != 0 {
            return give_up(ctx);
        }
        // A card without a screen on it counts too: over Remote Desktop none has one ("present" is 0 for all), and the
        // list is read once.
        list.sort_by_key(|a| a.present == 0);
        let mut adapters: Vec<Card> = Vec::new();
        for a in &list {
            let pci = (a.bus as u32, a.device as u32, a.function as u32);
            if !adapters.iter().any(|c| c.pci == pci) {
                let (mut types, mut valids) = (0i32, 0i32);
                let read = family.is_some_and(|f| f(ctx, a.index, &mut types, &mut valids) == 0);
                adapters.push(Card { index: a.index, pci, separate: read && separate_card(types, valids) });
            }
        }
        Some(Adl { ctx, pmlog, adapters })
    }
}

struct Slot {
    adl: Option<Adl>,
    retry_at: Option<Instant>,
}

static ADL: Mutex<Slot> = Mutex::new(Slot { adl: None, retry_at: None });
/// A PC without ADL is not asked again for this long (a driver may be installed meanwhile).
const RETRY: Duration = Duration::from_secs(60);

/// Why the AMD card at this PCI address runs below its full clock: Some(reasons) (empty = nothing limits it) when
/// the driver reports its throttler status, None when it doesn't (or there is no ADL, or it is a processor's built-in
/// graphics).
pub fn limit_reasons(pci: (u32, u32, u32)) -> Option<Vec<&'static str>> {
    let mut slot = ADL.lock().ok()?;
    if slot.adl.is_none() {
        if slot.retry_at.is_some_and(|t| Instant::now() < t) {
            return None;
        }
        slot.adl = load();
        if slot.adl.is_none() {
            slot.retry_at = Some(Instant::now() + RETRY);
            return None;
        }
    }
    let adl = slot.adl.as_ref()?;
    let card = adl.adapters.iter().find(|c| c.pci == pci).filter(|c| c.separate)?;
    let mut log: Box<PmLog> = Box::new(PmLog { size: std::mem::size_of::<PmLog>() as i32, sensors: [SingleSensor::default(); ADL_PMLOG_MAX_SENSORS] });
    if unsafe { (adl.pmlog)(adl.ctx, card.index, &mut *log) } != 0 {
        return None;
    }
    throttler_status(&log).map(adl_limit_reasons)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(status: Option<i32>) -> PmLog {
        let mut l = PmLog { size: 0, sensors: [SingleSensor::default(); ADL_PMLOG_MAX_SENSORS] };
        if let Some(v) = status {
            l.sensors[PMLOG_THROTTLER_STATUS] = SingleSensor { supported: 1, value: v };
        }
        // other sensors around it (what the Radeon iGPU of a Ryzen 9600X reports: clocks, SoC power, activity ...)
        l.sensors[1] = SingleSensor { supported: 1, value: 600 };
        l.sensors[23] = SingleSensor { supported: 1, value: 77 };
        l
    }

    #[test]
    fn the_throttle_bits_adl_names_are_the_reasons() {
        assert_eq!(adl_limit_reasons(0), Vec::<&str>::new());
        assert_eq!(adl_limit_reasons(1), ["power"]);
        assert_eq!(adl_limit_reasons(2), ["thermal"]);
        assert_eq!(adl_limit_reasons(4), ["current"]);
        assert_eq!(adl_limit_reasons(7), ["power", "thermal", "current"]);
        assert_eq!(adl_limit_reasons(0x10 | 0x8000_0000), Vec::<&str>::new(), "bits without a published meaning");
        assert_eq!(adl_limit_reasons(0x1 | 0x100), ["power"]);
    }

    #[test]
    fn a_driver_without_the_status_sensor_gives_nothing() {
        assert_eq!(throttler_status(&log(None)), None, "no reason made up from power or temperature");
        assert_eq!(throttler_status(&log(Some(0))), Some(0), "reported: nothing limits it (this PC's iGPU at idle)");
        assert_eq!(throttler_status(&log(Some(3))).map(adl_limit_reasons), Some(vec!["power", "thermal"]));
        assert_eq!(throttler_status(&log(Some(-1))).map(adl_limit_reasons), Some(vec!["power", "thermal", "current"]));
    }

    #[test]
    fn only_a_separate_card_is_asked() {
        assert!(separate_card(ADL_ASIC_DISCRETE, 0xff));
        assert!(separate_card(ADL_ASIC_DISCRETE | 1 << 2, 0xff), "a workstation card");
        assert!(!separate_card(ADL_ASIC_INTEGRATED, 0xff), "a processor's built-in graphics (this PC's Radeon)");
        assert!(!separate_card(ADL_ASIC_FUSION, 0xff));
        assert!(!separate_card(ADL_ASIC_DISCRETE | ADL_ASIC_FUSION, 0xff));
        assert!(!separate_card(0, 0), "a driver that doesn't say");
        assert!(!separate_card(ADL_ASIC_DISCRETE, ADL_ASIC_INTEGRATED), "a flag it doesn't know");
    }

    #[test]
    #[ignore = "reads this machine's AMD adapters through ADL (read-only): run with --ignored --nocapture"]
    fn live_adl() {
        let a = load().expect("ADL (an AMD driver)");
        println!("adapters {:?}", a.adapters);
        for c in &a.adapters {
            println!("{:?}: {:?}", c.pci, limit_reasons(c.pci));
        }
        // the raw log for a while (ADL_SECONDS): what the status does under a load given from outside
        let secs: u64 = std::env::var("ADL_SECONDS").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
        for _ in 0..secs * 2 {
            for c in &a.adapters {
                let mut log = PmLog { size: std::mem::size_of::<PmLog>() as i32, sensors: [SingleSensor::default(); ADL_PMLOG_MAX_SENSORS] };
                if unsafe { (a.pmlog)(a.ctx, c.index, &mut log) } == 0 {
                    let on: Vec<String> = log.sensors.iter().enumerate().filter(|(_, s)| s.supported != 0).map(|(i, s)| format!("{i}={}", s.value)).collect();
                    println!("{:?} status {:#x} | {}", c.pci, throttler_status(&log).unwrap_or(u32::MAX), on.join(" "));
                }
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }
}

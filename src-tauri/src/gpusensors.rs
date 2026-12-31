#![allow(unsafe_op_in_unsafe_fn)]
//! GPU clocks / temperature / fan / power.
//!
//! * Windows' own WDDM perf interface (D3DKMT, what Task Manager uses): temperature, fan, memory and
//!   core clock. Works for any driver that implements it; integrated GPUs often leave fields at 0.
//! * NVIDIA's NVML (nvml.dll ships with the driver): adds power draw / power limit, why the card holds its clock
//!   back (`limit_reasons`) and fills gaps.
//! * Why an AMD card holds its clock back: AMD's ADL (adl.rs, separate cards only); an Intel one: Level Zero Sysman (levelzero.rs). Both
//!   only where the driver reports it; nothing is ever worked out from temperatures or power.
//!
//! Every value is optional; a field that a driver doesn't report simply stays None and the UI hides it.

use serde::Serialize;
use std::ffi::{c_char, c_void};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Wdk::Graphics::Direct3D::{
    D3DKMTCloseAdapter, D3DKMTOpenAdapterFromLuid, D3DKMTQueryAdapterInfo, D3DKMT_ADAPTERADDRESS,
    D3DKMT_ADAPTER_PERFDATA,
    D3DKMT_CLOSEADAPTER, D3DKMT_NODE_PERFDATA, D3DKMT_OPENADAPTERFROMLUID, D3DKMT_QUERYADAPTERINFO,
    D3DKMT_SEGMENTSIZEINFO, KMTQAITYPE_ADAPTERADDRESS, KMTQAITYPE_ADAPTERPERFDATA, KMTQAITYPE_GETSEGMENTSIZE,
    KMTQAITYPE_NODEPERFDATA,
};
use windows::Win32::Foundation::{FreeLibrary, HMODULE, LUID};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};

#[derive(Serialize, Clone, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GpuSensors {
    pub temp_c: Option<f32>,
    pub core_mhz: Option<u32>,
    pub mem_mhz: Option<u32>,
    pub fan_rpm: Option<u32>,
    pub fan_pct: Option<u32>,
    pub power_w: Option<f32>,
    pub power_limit_w: Option<f32>,
    /// Why the card runs below its full clock right now, as its driver reports it (NVIDIA: `nvml_limit_reasons`,
    /// AMD: adl.rs, Intel: levelzero.rs): "power", "current", "thermal", "voltage", "hwThermal", "hwSlowdown",
    /// "powerBrake", "dependency"; empty = nothing limits it. `None` = not known (a driver that doesn't say).
    pub limit_reasons: Option<Vec<&'static str>>,
    /// "driver" with `limit_reasons`, None without; "off" (Intel) when Level Zero is switched off on this PC after
    /// it crashed PulseTray once (levelzero.rs).
    pub limit_source: Option<&'static str>,
}

/// NVML's clock event ("throttle") reason bits that are a limit worth showing, and their names. The others are not:
/// 0x1 GPU idle, 0x2 applications clocks setting, 0x10 sync boost, 0x100 display clock setting.
const NVML_LIMITS: [(u64, &str); 5] = [
    (0x4, "power"),       // SwPowerCap: the card is at its power limit
    (0x20, "thermal"),    // SwThermalSlowdown: the driver lowers the clock because the card is too hot
    (0x40, "hwThermal"),  // HwThermalSlowdown: the card's own thermal protection
    (0x8, "hwSlowdown"),  // HwSlowdown: the hardware slows itself down (heat or power)
    (0x80, "powerBrake"), // HwPowerBrakeSlowdown: an external power brake (the power supply / the system)
];

/// HwSlowdown is also set whenever the card's thermal protection or the power brake slows it down (NVML: "this is
/// an indicator of" those): with either of them it is the same event and is not named twice.
const HW_SLOWDOWN: u64 = 0x8;
const HW_SLOWDOWN_CAUSES: u64 = 0x40 | 0x80;

/// The limit reasons of an NVML clock event reason mask (bits NVML does not document are left out, not guessed).
pub fn nvml_limit_reasons(mask: u64) -> Vec<&'static str> {
    let mask = if mask & HW_SLOWDOWN_CAUSES != 0 { mask & !HW_SLOWDOWN } else { mask };
    NVML_LIMITS.iter().filter(|(bit, _)| mask & bit != 0).map(|(_, name)| *name).collect()
}

/// `luid_0x00000000_0x000145a3` -> LUID
fn parse_luid(s: &str) -> Option<LUID> {
    let mut it = s.strip_prefix("luid_")?.split('_');
    let high = u32::from_str_radix(it.next()?.trim_start_matches("0x"), 16).ok()?;
    let low = u32::from_str_radix(it.next()?.trim_start_matches("0x"), 16).ok()?;
    Some(LUID { LowPart: low, HighPart: high as i32 })
}

unsafe fn query<T>(adapter: u32, kind: windows::Wdk::Graphics::Direct3D::KMTQUERYADAPTERINFOTYPE, data: &mut T) -> bool {
    let mut q = D3DKMT_QUERYADAPTERINFO {
        hAdapter: adapter,
        Type: kind,
        pPrivateDriverData: data as *mut T as *mut c_void,
        PrivateDriverDataSize: std::mem::size_of::<T>() as u32,
    };
    D3DKMTQueryAdapterInfo(&mut q).0 >= 0
}

/// PCI location (bus, device, function) of an adapter. Windows can list one physical card under several
/// LUIDs (virtual display drivers, game-streaming tools); they all share this address.
pub fn pci_address(luid: &str) -> Option<(u32, u32, u32)> {
    let l = parse_luid(luid)?;
    unsafe {
        let mut open = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: l, hAdapter: 0 };
        if D3DKMTOpenAdapterFromLuid(&mut open).0 < 0 {
            return None;
        }
        let mut a: D3DKMT_ADAPTERADDRESS = std::mem::zeroed();
        let ok = query(open.hAdapter, KMTQAITYPE_ADAPTERADDRESS, &mut a);
        let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: open.hAdapter });
        ok.then_some((a.BusNumber, a.DeviceNumber, a.FunctionNumber))
    }
}

/// An adapter's memory sizes as Task Manager shows them: (dedicated, shared) bytes. For an NPU, whose size DXGI
/// can't tell (it lists graphics adapters only).
pub fn segment_sizes(luid: &str) -> Option<(u64, u64)> {
    let l = parse_luid(luid)?;
    unsafe {
        let mut open = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: l, hAdapter: 0 };
        if D3DKMTOpenAdapterFromLuid(&mut open).0 < 0 {
            return None;
        }
        let mut seg: D3DKMT_SEGMENTSIZEINFO = std::mem::zeroed();
        let ok = query(open.hAdapter, KMTQAITYPE_GETSEGMENTSIZE, &mut seg);
        let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: open.hAdapter });
        ok.then_some((seg.DedicatedVideoMemorySize, seg.SharedSystemMemorySize))
    }
}

fn from_wddm(luid: &str) -> GpuSensors {
    let mut out = GpuSensors::default();
    let Some(l) = parse_luid(luid) else { return out };
    unsafe {
        let mut open = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: l, hAdapter: 0 };
        if D3DKMTOpenAdapterFromLuid(&mut open).0 < 0 {
            return out;
        }
        let mut perf: D3DKMT_ADAPTER_PERFDATA = std::mem::zeroed();
        if query(open.hAdapter, KMTQAITYPE_ADAPTERPERFDATA, &mut perf) {
            // Temperature is in tenths of a degree Celsius, frequencies in Hz.
            if perf.Temperature > 0 && perf.Temperature < 2000 {
                out.temp_c = Some(perf.Temperature as f32 / 10.0);
            }
            if perf.MemoryFrequency > 0 {
                out.mem_mhz = Some((perf.MemoryFrequency / 1_000_000) as u32);
            }
            if perf.FanRPM > 0 {
                out.fan_rpm = Some(perf.FanRPM);
            }
        }
        // Node 0 is the 3D / graphics engine on every driver I know of.
        let mut node: D3DKMT_NODE_PERFDATA = std::mem::zeroed();
        node.NodeOrdinal = 0;
        if query(open.hAdapter, KMTQAITYPE_NODEPERFDATA, &mut node) && node.Frequency > 0 {
            out.core_mhz = Some((node.Frequency / 1_000_000) as u32);
        }
        let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: open.hAdapter });
    }
    out
}

// ---------------------------------------------------------------- NVML (NVIDIA)

type Dev = *mut c_void;
type FnInit = unsafe extern "C" fn() -> i32;
type FnCount = unsafe extern "C" fn(*mut u32) -> i32;
type FnHandle = unsafe extern "C" fn(u32, *mut Dev) -> i32;
type FnName = unsafe extern "C" fn(Dev, *mut c_char, u32) -> i32;
type FnTemp = unsafe extern "C" fn(Dev, i32, *mut u32) -> i32;
type FnU32 = unsafe extern "C" fn(Dev, *mut u32) -> i32;
type FnClock = unsafe extern "C" fn(Dev, i32, *mut u32) -> i32;
type FnU64 = unsafe extern "C" fn(Dev, *mut u64) -> i32;
type FnShutdown = unsafe extern "C" fn() -> i32;

struct Nvml {
    lib: HMODULE,
    shutdown: Option<FnShutdown>,
    count: FnCount,
    handle: FnHandle,
    name: FnName,
    temp: FnTemp,
    power: FnU32,
    limit: FnU32,
    fan: FnU32,
    clock: FnClock,
    /// nvmlDeviceGetCurrentClocksEventReasons (drivers from 2023 on) or its older name
    /// nvmlDeviceGetCurrentClocksThrottleReasons; optional: a driver without either still gives everything else.
    reasons: Option<FnU64>,
}

// The library handle and function pointers are process-wide and thread-safe to call (NVML is).
unsafe impl Send for Nvml {}
unsafe impl Sync for Nvml {}

unsafe fn sym<T: Copy>(lib: HMODULE, name: &[u8]) -> Option<T> {
    let p = GetProcAddress(lib, windows::core::PCSTR(name.as_ptr()))?;
    Some(std::mem::transmute_copy::<_, T>(&p))
}

fn load_nvml() -> Option<Nvml> {
    unsafe {
        let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
        // (from Windows' own folder, never from the one PulseTray lies in; old drivers put it next to nvidia-smi)
        let from = |p: &str, how| LoadLibraryExW(PCWSTR(wide(p).as_ptr()), None, how).ok();
        let lib = from("nvml.dll", LOAD_LIBRARY_SEARCH_SYSTEM32).or_else(|| from("C:\\Program Files\\NVIDIA Corporation\\NVSMI\\nvml.dll", LOAD_WITH_ALTERED_SEARCH_PATH))?;
        let init: FnInit = sym(lib, b"nvmlInit_v2\0")?;
        if init() != 0 {
            let _ = FreeLibrary(lib);
            return None;
        }
        Some(Nvml {
            lib,
            shutdown: sym(lib, b"nvmlShutdown\0"),
            count: sym(lib, b"nvmlDeviceGetCount_v2\0")?,
            handle: sym(lib, b"nvmlDeviceGetHandleByIndex_v2\0")?,
            name: sym(lib, b"nvmlDeviceGetName\0")?,
            temp: sym(lib, b"nvmlDeviceGetTemperature\0")?,
            power: sym(lib, b"nvmlDeviceGetPowerUsage\0")?,
            limit: sym(lib, b"nvmlDeviceGetPowerManagementLimit\0")?,
            fan: sym(lib, b"nvmlDeviceGetFanSpeed\0")?,
            clock: sym(lib, b"nvmlDeviceGetClockInfo\0")?,
            reasons: sym(lib, b"nvmlDeviceGetCurrentClocksEventReasons\0")
                .or_else(|| sym(lib, b"nvmlDeviceGetCurrentClocksThrottleReasons\0")),
        })
    }
}

impl Nvml {
    fn unload(self) {
        unsafe {
            if let Some(shutdown) = self.shutdown {
                shutdown();
            }
            let _ = FreeLibrary(self.lib);
        }
    }
}

/// NVML is loaded on first use. A driver installed or reset while the program runs leaves the loaded library
/// out of step with it and every call fails: such a library is unloaded and loaded afresh, not more often
/// than `NVML_RETRY`.
struct NvmlSlot {
    nvml: Option<Nvml>,
    retry_at: Option<Instant>,
}

static NVML: Mutex<NvmlSlot> = Mutex::new(NvmlSlot { nvml: None, retry_at: None });
const NVML_RETRY: Duration = Duration::from_secs(15);

/// NVML return codes that mean the library (not this one query) is broken: not initialised, driver not loaded,
/// GPU lost, library / driver version mismatch, unknown.
fn nvml_is_broken(rc: i32) -> bool {
    matches!(rc, 1 | 9 | 15 | 18 | 999)
}

fn norm(s: &str) -> String {
    s.to_lowercase().replace("nvidia", "").replace("geforce", "").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Which NVML device belongs to this DXGI adapter? NVML and DXGI enumerate in different orders, so
/// without a shared id the only safe link is the name, and only when it is unambiguous.
/// `dxgi_nvidia` = every NVIDIA adapter name DXGI reported, `nvml` = every device name NVML reported.
pub fn pick_device(gpu_name: &str, dxgi_nvidia: &[String], nvml: &[String]) -> Option<usize> {
    // One NVIDIA card on each side: nothing to confuse.
    if dxgi_nvidia.len() == 1 && nvml.len() == 1 {
        return Some(0);
    }
    let me = norm(gpu_name);
    if me.is_empty() {
        return None;
    }
    // Two identical cards cannot be told apart by name: better no NVML data than the wrong card's.
    if dxgi_nvidia.iter().filter(|n| norm(n) == me).count() != 1 {
        return None;
    }
    let mut hits = nvml.iter().enumerate().filter(|(_, n)| norm(n) == me).map(|(i, _)| i);
    match (hits.next(), hits.next()) {
        (Some(i), None) => Some(i),
        _ => None,
    }
}

fn from_nvml(gpu_name: &str, dxgi_nvidia: &[String]) -> Option<GpuSensors> {
    let mut slot = NVML.lock().ok()?;
    if slot.nvml.is_none() {
        if slot.retry_at.is_some_and(|t| Instant::now() < t) {
            return None;
        }
        slot.nvml = load_nvml();
        if slot.nvml.is_none() {
            slot.retry_at = Some(Instant::now() + NVML_RETRY);
            return None;
        }
    }
    match query_nvml(slot.nvml.as_ref()?, gpu_name, dxgi_nvidia) {
        Ok(sensors) => sensors,
        Err(()) => {
            if let Some(n) = slot.nvml.take() {
                n.unload();
            }
            slot.retry_at = Some(Instant::now() + NVML_RETRY);
            None
        }
    }
}

/// `Err` = the library itself is broken (see `NvmlSlot`), `Ok(None)` = it works but has nothing for this adapter.
fn query_nvml(n: &Nvml, gpu_name: &str, dxgi_nvidia: &[String]) -> Result<Option<GpuSensors>, ()> {
    unsafe {
        let mut count = 0u32;
        let rc = (n.count)(&mut count);
        // The caller only asks for an NVIDIA adapter, so a library that sees no device at all is out of step too.
        if rc != 0 || count == 0 {
            return Err(());
        }
        let mut devs: Vec<Dev> = Vec::new();
        let mut names: Vec<String> = Vec::new();
        for i in 0..count.min(16) {
            let mut dev: Dev = std::ptr::null_mut();
            let rc = (n.handle)(i, &mut dev);
            if nvml_is_broken(rc) {
                return Err(());
            }
            if rc != 0 {
                continue;
            }
            let mut buf = [0 as c_char; 96];
            let name = if (n.name)(dev, buf.as_mut_ptr(), buf.len() as u32) == 0 {
                std::ffi::CStr::from_ptr(buf.as_ptr()).to_string_lossy().to_string()
            } else {
                String::new()
            };
            devs.push(dev);
            names.push(name);
        }
        let Some(pick) = pick_device(gpu_name, dxgi_nvidia, &names) else { return Ok(None) };
        let dev = devs[pick];

        let mut s = GpuSensors::default();
        let mut v = 0u32;
        let rc = (n.temp)(dev, 0, &mut v);
        if nvml_is_broken(rc) {
            return Err(());
        }
        if rc == 0 {
            s.temp_c = Some(v as f32);
        }
        if (n.power)(dev, &mut v) == 0 {
            s.power_w = Some(v as f32 / 1000.0);
        }
        if (n.limit)(dev, &mut v) == 0 {
            s.power_limit_w = Some(v as f32 / 1000.0);
        }
        if (n.fan)(dev, &mut v) == 0 {
            s.fan_pct = Some(v);
        }
        if (n.clock)(dev, 0, &mut v) == 0 {
            s.core_mhz = Some(v);
        }
        if (n.clock)(dev, 2, &mut v) == 0 {
            s.mem_mhz = Some(v);
        }
        if let Some(reasons) = n.reasons {
            let mut mask = 0u64;
            if reasons(dev, &mut mask) == 0 {
                s.limit_reasons = Some(nvml_limit_reasons(mask));
            }
        }
        Ok(Some(s))
    }
}

/// Which driver interface tells why a card of this name holds its clock back.
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Vendor {
    Nvidia,
    Amd,
    Intel,
    Other,
}

pub fn vendor_of(name: &str) -> Vendor {
    let n = name.to_lowercase();
    if n.contains("nvidia") {
        Vendor::Nvidia
    } else if n.contains("radeon") || n.starts_with("amd") || n.contains(" amd ") {
        Vendor::Amd
    } else if n.contains("intel") {
        Vendor::Intel
    } else {
        Vendor::Other
    }
}

/// Merge what WDDM and (for NVIDIA) NVML know about one adapter; AMD's and Intel's limit reasons from their drivers.
pub fn read(luid: &str, name: &str, dxgi_nvidia: &[String]) -> GpuSensors {
    let mut s = from_wddm(luid);
    match vendor_of(name) {
        Vendor::Amd => s.limit_reasons = pci_address(luid).and_then(crate::adl::limit_reasons),
        Vendor::Intel => s.limit_reasons = pci_address(luid).and_then(crate::levelzero::limit_reasons),
        _ => {}
    }
    if vendor_of(name) == Vendor::Nvidia {
        if let Some(n) = from_nvml(name, dxgi_nvidia) {
            // NVML is authoritative for NVIDIA; keep WDDM values only where NVML had none.
            s = GpuSensors {
                temp_c: n.temp_c.or(s.temp_c),
                core_mhz: n.core_mhz.or(s.core_mhz),
                mem_mhz: n.mem_mhz.or(s.mem_mhz),
                fan_rpm: s.fan_rpm,
                fan_pct: n.fan_pct,
                power_w: n.power_w,
                power_limit_w: n.power_limit_w,
                limit_reasons: n.limit_reasons,
                limit_source: None,
            };
        }
    }
    s.limit_source = s.limit_reasons.as_ref().map(|_| "driver");
    // Level Zero switched off on this PC after it crashed PulseTray once (levelzero.rs): said, not left blank
    if vendor_of(name) == Vendor::Intel && s.limit_reasons.is_none() && crate::levelzero::switched_off() {
        s.limit_source = Some("off");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_vendor_picks_the_driver_interface() {
        assert_eq!(vendor_of("NVIDIA GeForce RTX 4070"), Vendor::Nvidia);
        assert_eq!(vendor_of("AMD Radeon(TM) Graphics"), Vendor::Amd);
        assert_eq!(vendor_of("AMD Radeon RX 7900 XTX"), Vendor::Amd);
        assert_eq!(vendor_of("Radeon RX 580 Series"), Vendor::Amd);
        assert_eq!(vendor_of("Intel(R) Arc(TM) A770 Graphics"), Vendor::Intel);
        assert_eq!(vendor_of("Intel(R) UHD Graphics 770"), Vendor::Intel);
        assert_eq!(vendor_of("Microsoft Basic Render Driver"), Vendor::Other);
        assert_eq!(vendor_of("Parsec Virtual Display Adapter"), Vendor::Other);
    }

    #[test]
    fn single_card_matches_even_if_the_names_differ() {
        assert_eq!(pick_device("NVIDIA GeForce RTX 3060 Laptop GPU", &v(&["NVIDIA GeForce RTX 3060 Laptop GPU"]), &v(&["NVIDIA GeForce RTX 3060 Laptop GPU"])), Some(0));
        assert_eq!(pick_device("NVIDIA GeForce RTX 3060", &v(&["NVIDIA GeForce RTX 3060"]), &v(&["something else"])), Some(0));
    }

    #[test]
    fn two_different_cards_match_by_name() {
        let dxgi = v(&["NVIDIA GeForce RTX 4090", "NVIDIA GeForce RTX 3060"]);
        let nvml = v(&["NVIDIA GeForce RTX 3060", "NVIDIA GeForce RTX 4090"]); // other order than DXGI
        assert_eq!(pick_device("NVIDIA GeForce RTX 4090", &dxgi, &nvml), Some(1));
        assert_eq!(pick_device("NVIDIA GeForce RTX 3060", &dxgi, &nvml), Some(0));
    }

    #[test]
    fn two_identical_cards_get_no_nvml_data_rather_than_the_wrong_cards() {
        let two = v(&["NVIDIA GeForce RTX 3060", "NVIDIA GeForce RTX 3060"]);
        assert_eq!(pick_device("NVIDIA GeForce RTX 3060", &two, &two), None);
    }

    #[test]
    fn empty_or_unknown_names_never_match() {
        let dxgi = v(&["NVIDIA GeForce RTX 4090", "NVIDIA GeForce RTX 3060"]);
        assert_eq!(pick_device("NVIDIA GeForce RTX 4090", &dxgi, &v(&["", ""])), None);
        assert_eq!(pick_device("", &dxgi, &v(&["NVIDIA GeForce RTX 4090", "NVIDIA GeForce RTX 3060"])), None);
    }

    #[test]
    fn only_codes_that_mean_a_broken_library_cause_a_reload() {
        for rc in [1, 9, 15, 18, 999] {
            assert!(nvml_is_broken(rc), "{rc}");
        }
        // 0 = fine, 2 = bad argument, 3 = not supported on this card, 6 = timeout: this one query, not the library
        for rc in [0, 2, 3, 6] {
            assert!(!nvml_is_broken(rc), "{rc}");
        }
    }

    #[test]
    fn only_documented_limit_bits_are_named() {
        assert_eq!(nvml_limit_reasons(0), Vec::<&str>::new());
        // idle, applications clocks, sync boost, display clock: not limits worth showing
        assert_eq!(nvml_limit_reasons(0x1 | 0x2 | 0x10 | 0x100), Vec::<&str>::new());
        assert_eq!(nvml_limit_reasons(0x4), ["power"]);
        assert_eq!(nvml_limit_reasons(0x1 | 0x4 | 0x20), ["power", "thermal"]);
        assert_eq!(nvml_limit_reasons(0x8 | 0x40 | 0x80), ["hwThermal", "powerBrake"]);
        // HwSlowdown alone is named; with its cause (thermal protection, power brake) it is the same event, once
        assert_eq!(nvml_limit_reasons(0x8), ["hwSlowdown"]);
        assert_eq!(nvml_limit_reasons(0x8 | 0x40), ["hwThermal"]);
        assert_eq!(nvml_limit_reasons(0x8 | 0x80), ["powerBrake"]);
        assert_eq!(nvml_limit_reasons(0x4 | 0x8), ["power", "hwSlowdown"], "a power cap is no cause of HwSlowdown");
        // an undocumented bit (NVML's "unknown" is the top one) is not guessed at
        assert_eq!(nvml_limit_reasons(1 << 63 | 0x200), Vec::<&str>::new());
    }

    #[test]
    #[ignore = "diagnostic: run with --ignored --nocapture"]
    fn live_gpu_sensors() {
        let all: Vec<String> = crate::hardware::dxgi_gpus().into_iter().map(|g| g.name).collect();
        for g in crate::hardware::dxgi_gpus() {
            println!("{} ({})
   {:?}", g.name, g.luid, read(&g.luid, &g.name, &all));
        }
    }
}

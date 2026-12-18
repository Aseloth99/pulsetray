#![allow(unsafe_op_in_unsafe_fn)]
//! CPU temperature and power from a monitoring tool that is already running: MSI Afterburner or HWiNFO.
//!
//! Windows has no driver-free, admin-free way to read the CPU die sensor (the ACPI thermal zone is a board
//! constant on most desktops) and the energy meter exists on Intel only. Both tools read them with their own
//! driver and publish the readings in shared memory for other programs, so PulseTray only has to read that
//! memory: no driver, no admin rights, and nothing happens when neither tool runs. HWiNFO needs "Shared Memory
//! Support" switched on in its settings.

use windows::core::PCWSTR;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Memory::{
    MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, VirtualQuery, FILE_MAP_READ, MEMORY_BASIC_INFORMATION,
};

/// What one tool says about the CPU.
#[derive(Default, Debug, PartialEq, Clone, Copy)]
pub struct Reading {
    pub temp: Option<f32>,
    pub power: Option<f32>,
    /// The CPU's limiters as the tool measures them (HWiNFO only, see `hwinfo_limiters`).
    pub limiters: Option<crate::cpulimit::Limiters>,
}

/// Plausible CPU temperature in °C (anything else is a dead sensor or garbage).
fn plausible_temp(t: f32) -> Option<f32> {
    (t.is_finite() && (10.0..130.0).contains(&t)).then_some(t)
}

/// Plausible CPU package power in W.
fn plausible_power(w: f32) -> Option<f32> {
    (w.is_finite() && (0.5..700.0).contains(&w)).then_some(w)
}

fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o.checked_add(4)?)?.try_into().ok()?))
}

fn f32_at(b: &[u8], o: usize) -> Option<f32> {
    Some(f32::from_le_bytes(b.get(o..o.checked_add(4)?)?.try_into().ok()?))
}

fn f64_at(b: &[u8], o: usize) -> Option<f64> {
    Some(f64::from_le_bytes(b.get(o..o.checked_add(8)?)?.try_into().ok()?))
}

/// A zero-terminated ANSI string in a fixed-size field, lower-cased.
fn text_at(b: &[u8], o: usize, len: usize) -> Option<String> {
    let field = b.get(o..o.checked_add(len)?)?;
    let end = field.iter().position(|&c| c == 0).unwrap_or(len);
    Some(String::from_utf8_lossy(&field[..end]).to_lowercase())
}

// ---------------------------------------------------------------- MSI Afterburner ("MAHMSharedMemory")

const MAHM_SIGNATURES: [u32; 2] = [0x4D41_484D, 0x4D48_414D]; // 'MAHM' (the other order, in case); a closed tool writes 0xDEAD
const MAHM_NAME_LEN: usize = 260; // MAX_PATH
/// An entry is five MAX_PATH strings (name, unit, localized name, localized unit, format), then the value.
const MAHM_DATA: usize = 5 * MAHM_NAME_LEN;

/// Temperature: the hottest "CPU temperature" / "CPU1 temperature" ... entry; power: "CPU power" (Afterburner's
/// hardware monitor names).
pub fn parse_afterburner(b: &[u8]) -> Reading {
    let mut out = Reading::default();
    if !u32_at(b, 0).is_some_and(|s| MAHM_SIGNATURES.contains(&s)) {
        return out;
    }
    let (Some(header), Some(count), Some(size)) = (u32_at(b, 8), u32_at(b, 12), u32_at(b, 16)) else { return out };
    let (header, count, size) = (header as usize, count as usize, size as usize);
    if size < MAHM_DATA + 4 || count > 4096 {
        return out;
    }
    for i in 0..count {
        let Some(at) = i.checked_mul(size).and_then(|o| header.checked_add(o)) else { break };
        let (Some(name), Some(value)) = (text_at(b, at, MAHM_NAME_LEN), f32_at(b, at + MAHM_DATA)) else { break };
        if name.starts_with("cpu") && name.ends_with(" temperature") {
            out.temp = plausible_temp(value).into_iter().chain(out.temp).reduce(f32::max);
        } else if name == "cpu power" {
            out.power = plausible_power(value).or(out.power);
        }
    }
    out
}

// ---------------------------------------------------------------- HWiNFO ("Global\HWiNFO_SENS_SM2")

const HWINFO_SIGNATURE: u32 = 0x5369_5748; // "HWiS"; a closed HWiNFO writes "DEAD"
const HWINFO_TEMP: u32 = 1; // SENSOR_TYPE_TEMP
const HWINFO_POWER: u32 = 5; // SENSOR_TYPE_POWER
/// Reading element: type, sensor index, reading id (3 x u32), two 128-byte labels, a 16-byte unit, then the value (f64).
const HWINFO_SENSOR_INDEX: usize = 4;
const HWINFO_LABEL: usize = 12;
/// Sensor element: id and instance (2 x u32), then its original name (128 bytes). The header: last poll time
/// (`__time64_t`, seconds) @12, the sensor table (offset, element size, count) @20, the readings' @32, HWiNFO's
/// polling period in ms @44 (where the header is that long).
const HWINFO_SENSOR_NAME: usize = 8;
/// A table HWiNFO last polled longer ago than this (or three of its polling periods, if longer) is no reading: it
/// stopped polling (hung, paused), and its last numbers must not stay on screen.
const HWINFO_STALE_SECS: i64 = 10;
const HWINFO_LABEL_LEN: usize = 128;
const HWINFO_VALUE: usize = 284;

/// Label substrings of the CPU die temperature, best first (Intel package, AMD Tctl/Tdie, ...).
const HWINFO_TEMP_LABELS: [&str; 5] = ["cpu package", "tctl/tdie", "cpu die (average)", "cpu tctl", "cpu die"];
/// Label substrings of the CPU package power, best first.
const HWINFO_POWER_LABELS: [&str; 2] = ["cpu package power", "cpu ppt"];

/// The best-labelled reading of one type: lowest rank in `labels` wins.
fn hwinfo_best(b: &[u8], (offset, size, count): (usize, usize, usize), kind: u32, labels: &[&str], ok: fn(f32) -> Option<f32>) -> Option<f32> {
    (0..count)
        .filter_map(|i| {
            let at = offset.checked_add(i.checked_mul(size)?)?;
            if u32_at(b, at)? != kind {
                return None;
            }
            let label = text_at(b, at + HWINFO_LABEL, HWINFO_LABEL_LEN)?;
            let rank = labels.iter().position(|k| label.contains(k))?;
            Some((rank, ok(f64_at(b, at + HWINFO_VALUE)? as f32)?))
        })
        .min_by_key(|(rank, _)| *rank)
        .map(|(_, v)| v)
}

/// The sensors (indices into the sensor table) that are the CPU's: HWiNFO names them "CPU [#0]: <model>" and
/// "CPU [#0]: <model>: Enhanced" / ": Performance Limit Reasons" / ...; a GPU's or a board's are not.
fn hwinfo_cpu_sensors(b: &[u8]) -> Vec<u32> {
    let (Some(offset), Some(size), Some(count)) = (u32_at(b, 20), u32_at(b, 24), u32_at(b, 28)) else { return Vec::new() };
    let (offset, size, count) = (offset as usize, size as usize, (count as usize).min(4096));
    if size < HWINFO_SENSOR_NAME + HWINFO_LABEL_LEN {
        return Vec::new();
    }
    (0..count)
        .filter_map(|i| {
            let at = offset.checked_add(i.checked_mul(size)?)?;
            text_at(b, at + HWINFO_SENSOR_NAME, HWINFO_LABEL_LEN)?.trim_start().starts_with("cpu [").then_some(i as u32)
        })
        .collect()
}

/// Did HWiNFO poll lately (`now`: seconds since 1970, as its poll time)?
fn hwinfo_fresh(b: &[u8], now: i64) -> bool {
    let Some(poll) = b.get(12..20).and_then(|s| s.try_into().ok()).map(i64::from_le_bytes) else { return false };
    let header_has_period = u32_at(b, 20).is_some_and(|o| o >= 48);
    let period_ms = u32_at(b, 44).filter(|p| header_has_period && (100..=60_000).contains(p)).unwrap_or(0);
    let limit = HWINFO_STALE_SECS.max(3 * period_ms as i64 / 1000);
    (now - limit..=now + limit).contains(&poll)
}

fn unix_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

pub fn parse_hwinfo(b: &[u8]) -> Reading {
    parse_hwinfo_at(b, unix_now())
}

fn parse_hwinfo_at(b: &[u8], now: i64) -> Reading {
    if u32_at(b, 0) != Some(HWINFO_SIGNATURE) || !hwinfo_fresh(b, now) {
        return Reading::default();
    }
    let (Some(offset), Some(size), Some(count)) = (u32_at(b, 32), u32_at(b, 36), u32_at(b, 40)) else { return Reading::default() };
    let table = (offset as usize, size as usize, count as usize);
    if table.1 < HWINFO_VALUE + 8 || table.2 > 65_536 {
        return Reading::default();
    }
    let temp = hwinfo_best(b, table, HWINFO_TEMP, &HWINFO_TEMP_LABELS, plausible_temp);
    Reading {
        temp,
        power: hwinfo_best(b, table, HWINFO_POWER, &HWINFO_POWER_LABELS, plausible_power),
        limiters: hwinfo_limiters(b, table, temp),
    }
}

/// The readings of the sensors in `sensors`: (its original label, lower-cased and trimmed; its value).
fn hwinfo_rows(b: &[u8], (offset, size, count): (usize, usize, usize), sensors: &[u32]) -> Vec<(String, f64)> {
    (0..count)
        .map_while(|i| {
            let at = offset.checked_add(i.checked_mul(size)?)?;
            let sensor = u32_at(b, at + HWINFO_SENSOR_INDEX)?;
            Some((sensor, text_at(b, at + HWINFO_LABEL, HWINFO_LABEL_LEN)?.trim().to_string(), f64_at(b, at + HWINFO_VALUE)?))
        })
        .filter(|(sensor, _, v)| v.is_finite() && sensors.contains(sensor))
        .map(|(_, label, v)| (label, v))
        .collect()
}

/// HWiNFO's own names of what it reads from the CPU (its original labels; a user's renamed label is the other one):
/// AMD's limiter shares from the SMU's PM table, in % of each limit, and the matching values.
const HWINFO_SHARES: [(&str, &str); 4] = [("cpu ppt limit", "cpu ppt"), ("cpu tdc limit", "cpu tdc"), ("cpu edc limit", "cpu edc"), ("thermal limit", "")];
/// Yes / No status readings (1 = Yes) and what they mean: Intel's throttle reasons ("Package/Ring Power Limit
/// Exceeded", "Core Thermal Throttling", "IA: Package-Level RAPL/PBM PL1", ...), AMD's "Thermal Throttling (HTC)" /
/// "(PROCHOT CPU)". A label part is matched, so the per-core and the package readings all count.
const HWINFO_FLAGS: [(&str, &str); 9] = [
    ("power limit exceeded", "power"),
    ("rapl/pbm pl1", "power"),
    ("rapl/pbm pl2", "power"),
    ("thermal throttling", "thermal"),
    ("critical temperature", "thermal"),
    ("thermal event", "thermal"),
    ("prochot", "thermal"),
    ("electrical design point", "current"),
    ("iccmax", "current"),
];

/// The CPU's limiters from HWiNFO's table: AMD's shares ("smu"), or only status bits ("msr"), from the CPU's own
/// sensors only (a GPU's "Thermal Throttling" is not the CPU's). None when neither kind of reading is there (HWiNFO
/// without its CPU sensors, an older version, another CPU).
fn hwinfo_limiters(b: &[u8], table: (usize, usize, usize), temp: Option<f32>) -> Option<crate::cpulimit::Limiters> {
    use crate::cpulimit::{Limiters, Pair};
    let rows = hwinfo_rows(b, table, &hwinfo_cpu_sensors(b));
    let get = |label: &str| rows.iter().find(|(l, _)| l == label).map(|(_, v)| *v as f32);
    let share = |i: usize| {
        let (pct, value) = HWINFO_SHARES[i];
        Pair::share(get(pct), if value.is_empty() { temp } else { get(value) })
    };
    let mut l = Limiters { ppt: share(0), tdc: share(1), edc: share(2), thm: share(3), origin: "hwinfo", ..Limiters::default() };
    let mut flags = false;
    for (label, v) in &rows {
        let Some((_, kind)) = HWINFO_FLAGS.iter().find(|(k, _)| label.contains(k)) else { continue };
        // a Yes / No reading is 0 or 1; anything else with such a name is no status bit
        if *v != 0.0 && *v != 1.0 {
            continue;
        }
        flags = true;
        let on = *v == 1.0;
        match *kind {
            "power" => l.power_flag |= on,
            "thermal" => l.thermal_flag |= on,
            _ => l.current_flag |= on,
        }
    }
    l.source = if l.has_pairs() { "smu" } else { "msr" };
    (l.has_pairs() || flags).then_some(l)
}

// ---------------------------------------------------------------- reading the shared memory

/// Map a named shared-memory section read-only, hand its bytes to `parse`, unmap again. The section outlives
/// the tool that made it as long as someone holds it open, so it is never kept: stale numbers would stay.
fn with_mapping(name: &str, parse: fn(&[u8]) -> Reading) -> Option<Reading> {
    unsafe {
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let handle = OpenFileMappingW(FILE_MAP_READ.0, false, PCWSTR(wide.as_ptr())).ok()?;
        let view = MapViewOfFile(handle, FILE_MAP_READ, 0, 0, 0);
        let mut result = None;
        if !view.Value.is_null() {
            let mut info: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
            if VirtualQuery(Some(view.Value), &mut info, std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) != 0 {
                result = Some(parse(std::slice::from_raw_parts(view.Value as *const u8, info.RegionSize)));
            }
            let _ = UnmapViewOfFile(view);
        }
        let _ = CloseHandle(handle);
        result
    }
}

/// The CPU readings with the tool each came from (value, source name).
#[derive(Default, Debug, PartialEq)]
pub struct Cpu {
    pub temp: Option<(f32, &'static str)>,
    pub power: Option<(f32, &'static str)>,
    /// What HWiNFO measures of the CPU's limiters (Afterburner reads none).
    pub limiters: Option<crate::cpulimit::Limiters>,
}

/// Afterburner first; HWiNFO for what Afterburner did not give, and for the CPU's limiters (only it has them).
pub fn cpu() -> Cpu {
    let ab = with_mapping("MAHMSharedMemory", parse_afterburner).unwrap_or_default();
    let hw = with_mapping("Global\\HWiNFO_SENS_SM2", parse_hwinfo).unwrap_or_default();
    Cpu {
        temp: ab.temp.map(|t| (t, "afterburner")).or(hw.temp.map(|t| (t, "hwinfo"))),
        power: ab.power.map(|w| (w, "afterburner")).or(hw.power.map(|w| (w, "hwinfo"))),
        limiters: hw.limiters,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put32(b: &mut [u8], o: usize, v: u32) {
        b[o..o + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn text(b: &mut [u8], o: usize, s: &str) {
        b[o..o + s.len()].copy_from_slice(s.as_bytes());
    }

    /// An Afterburner block: 40-byte header (64-bit time_t) and entries of 1316 bytes, like the real ones.
    fn afterburner(entries: &[(&str, f32)]) -> Vec<u8> {
        let size = MAHM_DATA + 16;
        let mut b = vec![0u8; 40 + entries.len() * size];
        put32(&mut b, 0, MAHM_SIGNATURES[0]);
        put32(&mut b, 4, 0x0002_0001);
        put32(&mut b, 8, 40);
        put32(&mut b, 12, entries.len() as u32);
        put32(&mut b, 16, size as u32);
        for (i, (name, v)) in entries.iter().enumerate() {
            let at = 40 + i * size;
            text(&mut b, at, name);
            b[at + MAHM_DATA..at + MAHM_DATA + 4].copy_from_slice(&v.to_le_bytes());
        }
        b
    }

    /// A HWiNFO block polled just now, all readings of one CPU sensor.
    fn hwinfo(readings: &[(u32, &str, f64)]) -> Vec<u8> {
        let all: Vec<(u32, u32, &str, f64)> = readings.iter().map(|(k, l, v)| (0, *k, *l, *v)).collect();
        hwinfo_with(&["CPU [#0]: AMD Ryzen 5 9600X: Enhanced"], &all, unix_now())
    }

    /// A HWiNFO block like the real ones: 48-byte header (polling period 2000 ms), sensor elements of 264 bytes,
    /// reading elements of 316 bytes; readings are (sensor index, type, label, value).
    fn hwinfo_with(sensors: &[&str], readings: &[(u32, u32, &str, f64)], poll: i64) -> Vec<u8> {
        let (ssize, size) = (264, 316);
        let rd = 48 + sensors.len() * ssize;
        let mut b = vec![0u8; rd + readings.len() * size];
        put32(&mut b, 0, HWINFO_SIGNATURE);
        b[12..20].copy_from_slice(&poll.to_le_bytes());
        put32(&mut b, 20, 48);
        put32(&mut b, 24, ssize as u32);
        put32(&mut b, 28, sensors.len() as u32);
        put32(&mut b, 32, rd as u32);
        put32(&mut b, 36, size as u32);
        put32(&mut b, 40, readings.len() as u32);
        put32(&mut b, 44, 2000);
        for (i, name) in sensors.iter().enumerate() {
            text(&mut b, 48 + i * ssize + HWINFO_SENSOR_NAME, name);
        }
        for (i, (sensor, kind, label, v)) in readings.iter().enumerate() {
            let at = rd + i * size;
            put32(&mut b, at, *kind);
            put32(&mut b, at + HWINFO_SENSOR_INDEX, *sensor);
            text(&mut b, at + HWINFO_LABEL, label);
            b[at + HWINFO_VALUE..at + HWINFO_VALUE + 8].copy_from_slice(&v.to_le_bytes());
        }
        b
    }

    #[test]
    fn hwinfo_limits_come_from_the_cpus_own_sensors_only() {
        use crate::cpulimit::reasons_of;
        let sensors = ["System: MSI MAG B650", "CPU [#0]: Intel Core i7-14700K: Performance Limit Reasons", "GPU [#0]: NVIDIA GeForce RTX 4070"];
        let now = 1_800_000_000;
        // the GPU's throttling and the board's "thermal limit" say nothing about the CPU
        let gpu_only = hwinfo_with(&sensors, &[(2, 0, "Thermal Throttling", 1.0), (2, 0, "Power Limit Exceeded", 1.0), (0, 7, "Thermal Limit", 95.0)], now);
        assert_eq!(parse_hwinfo_at(&gpu_only, now).limiters, None);
        let both = hwinfo_with(&sensors, &[(2, 0, "Thermal Throttling", 1.0), (1, 0, "Package/Ring Power Limit Exceeded", 1.0), (1, 0, "Core Thermal Throttling", 0.0)], now);
        let l = parse_hwinfo_at(&both, now).limiters.expect("the CPU's bits");
        assert_eq!(reasons_of(&l), ["power"], "not thermal: that was the GPU's");
        // an older HWiNFO without a sensor table: no limiters rather than anybody's
        let mut no_table = both.clone();
        put32(&mut no_table, 28, 0);
        assert_eq!(parse_hwinfo_at(&no_table, now).limiters, None);
    }

    #[test]
    fn hwinfo_that_stopped_polling_gives_nothing() {
        let now = 1_800_000_000;
        let at = |poll: i64| parse_hwinfo_at(&hwinfo_with(&["CPU [#0]: AMD Ryzen 5 9600X"], &[(0, 1, "CPU (Tctl/Tdie)", 64.0)], poll), now).temp;
        assert_eq!(at(now - 2), Some(64.0));
        assert_eq!(at(now - 10), Some(64.0), "within 10 s");
        assert_eq!(at(now - 11), None, "stale: HWiNFO hung or paused");
        assert_eq!(at(now + 60), None, "from the future");
        assert_eq!(at(0), None, "never polled");
        // a long polling period (10 s): three of them
        let mut slow = hwinfo_with(&["CPU [#0]: AMD Ryzen 5 9600X"], &[(0, 1, "CPU (Tctl/Tdie)", 64.0)], now - 25);
        put32(&mut slow, 44, 10_000);
        assert_eq!(parse_hwinfo_at(&slow, now).temp, Some(64.0));
        put32(&mut slow, 44, 10_000_000);
        assert_eq!(parse_hwinfo_at(&slow, now).temp, None, "a nonsense period is not believed");
    }

    #[test]
    fn afterburner_cpu_readings_are_found_among_the_others() {
        let b = afterburner(&[("GPU temperature", 54.0), ("CPU usage", 91.0), ("CPU temperature", 71.0), ("CPU power", 88.1)]);
        assert_eq!(parse_afterburner(&b), Reading { temp: Some(71.0), power: Some(88.1), limiters: None });
        // Several cores: the hottest.
        let b = afterburner(&[("CPU1 temperature", 60.0), ("CPU2 temperature", 66.5), ("GPU temperature", 90.0)]);
        assert_eq!(parse_afterburner(&b), Reading { temp: Some(66.5), power: None, limiters: None });
        assert_eq!(parse_afterburner(&afterburner(&[("GPU power", 51.5)])), Reading::default(), "only the CPU's power");
    }

    #[test]
    fn afterburner_dead_or_nonsense_readings_are_ignored() {
        assert_eq!(parse_afterburner(&afterburner(&[("CPU temperature", 0.0), ("CPU power", 0.0)])), Reading::default(), "0 = not read");
        assert_eq!(parse_afterburner(&afterburner(&[("CPU temperature", f32::NAN)])), Reading::default());
        let mut closed = afterburner(&[("CPU temperature", 71.0)]);
        put32(&mut closed, 0, 0xDEAD);
        assert_eq!(parse_afterburner(&closed), Reading::default(), "the tool was closed");
    }

    #[test]
    fn hwinfo_picks_the_cpu_readings_by_label_and_type() {
        let b = hwinfo(&[
            (1, "Core 0", 80.0),
            (5, "CPU Package Power", 88.0),
            (1, "CPU (Tctl/Tdie)", 69.5),
            (1, "CPU Die (average)", 66.0),
            (5, "GPU Power", 51.0),
            (1, "GPU Temperature", 54.0),
        ]);
        assert_eq!(parse_hwinfo(&b), Reading { temp: Some(69.5), power: Some(88.0), limiters: None }, "Tctl/Tdie ranks above the die average");
        let intel = hwinfo(&[(1, "CPU Package", 58.0), (1, "CPU Die (average)", 55.0), (5, "CPU Package Power", 45.5)]);
        assert_eq!(parse_hwinfo(&intel), Reading { temp: Some(58.0), power: Some(45.5), limiters: None });
        // A reading of the wrong type with a fitting label does not count.
        assert_eq!(parse_hwinfo(&hwinfo(&[(5, "CPU Package", 58.0), (1, "CPU PPT", 45.0)])), Reading::default());
        let mut closed = hwinfo(&[(1, "CPU Package", 58.0)]);
        put32(&mut closed, 0, 0x4441_4544);
        assert_eq!(parse_hwinfo(&closed), Reading::default());
    }

    #[test]
    fn hwinfo_gives_amds_limiters_as_shares_of_each_limit() {
        use crate::cpulimit::{reasons_of, Pair};
        // HWiNFO's "Enhanced" CPU sensor on a Ryzen at its PPT (the type of a share is "usage", 7; of a current 4)
        let b = hwinfo(&[
            (1, "CPU (Tctl/Tdie)", 64.0),
            (5, "CPU Package Power", 87.9),
            (5, "CPU PPT", 87.6),
            (4, "CPU TDC", 61.0),
            (4, "CPU EDC", 90.0),
            (7, "CPU PPT Limit", 99.5),
            (7, "CPU TDC Limit", 81.3),
            (7, "CPU EDC Limit", 60.0),
            (7, "CPU PPT FAST Limit", 99.5),
            (7, "Thermal Limit", 67.4),
            (0, "Thermal Throttling (HTC)", 0.0),
            (0, "Thermal Throttling (PROCHOT CPU)", 0.0),
        ]);
        let r = parse_hwinfo(&b);
        let l = r.limiters.expect("limiters");
        assert_eq!((l.source, l.origin), ("smu", "hwinfo"));
        assert_eq!(l.ppt, Pair::share(Some(99.5), Some(87.6)));
        assert!((l.ppt.unwrap().limit.unwrap() - 88.04).abs() < 0.01, "the limit follows from the value and its share");
        assert!((l.tdc.unwrap().limit.unwrap() - 75.03).abs() < 0.01);
        assert!((l.edc.unwrap().limit.unwrap() - 150.0).abs() < 0.01);
        assert!((l.thm.unwrap().limit.unwrap() - 94.96).abs() < 0.01, "the thermal share against the CPU temperature");
        assert_eq!(reasons_of(&l), ["power"]);
        assert!(!l.thermal_flag);
        assert_eq!((r.temp, r.power), (Some(64.0), Some(87.9)), "the readings PulseTray had are unchanged");
    }

    #[test]
    fn hwinfo_gives_intels_throttle_reasons_as_status_bits() {
        use crate::cpulimit::reasons_of;
        let b = hwinfo(&[
            (1, "CPU Package", 98.0),
            (0, "Core Thermal Throttling", 1.0),
            (0, "Core Critical Temperature", 0.0),
            (0, "Core Power Limit Exceeded", 0.0),
            (0, "Package/Ring Thermal Throttling", 0.0),
            (0, "Package/Ring Power Limit Exceeded", 1.0),
            (0, "IA: Package-Level RAPL/PBM PL1", 1.0),
            (0, "IA: Electrical Design Point/Other (ICCmax,PL4,SVID,DDR RAPL)", 0.0),
            (5, "PL1 Power Limit (Static)", 125.0),
        ]);
        let l = parse_hwinfo(&b).limiters.expect("status bits");
        assert_eq!((l.source, l.origin), ("msr", "hwinfo"));
        assert_eq!(reasons_of(&l), ["power", "thermal"]);
        // all No: read, nothing set
        let calm = hwinfo(&[(0, "Core Thermal Throttling", 0.0), (0, "Package/Ring Power Limit Exceeded", 0.0)]);
        let l = parse_hwinfo(&calm).limiters.unwrap();
        assert_eq!((reasons_of(&l), l.source), (vec![], "msr"));
        // a reading named like a status bit but holding another number is none
        assert_eq!(parse_hwinfo(&hwinfo(&[(5, "PL1 Power Limit Exceeded Time", 12.5)])).limiters, None);
        // HWiNFO without any of them
        assert_eq!(parse_hwinfo(&hwinfo(&[(1, "CPU Package", 58.0)])).limiters, None);
    }

    #[test]
    fn truncated_or_lying_blocks_do_not_panic() {
        let good = afterburner(&[("CPU temperature", 71.0)]);
        for n in [0, 3, 19, 40, 500, 1343] {
            // 1343: the value (bytes 1340..1344) is cut in half
            assert_eq!(parse_afterburner(&good[..n]), Reading::default(), "{n} bytes");
        }
        let good = hwinfo(&[(1, "CPU Package", 58.0)]);
        for n in [0, 3, 15, 41, 100, 335, 600] {
            // 600: the value (bytes 596..604) is cut short
            assert_eq!(parse_hwinfo(&good[..n]), Reading::default(), "{n} bytes");
        }
        let mut huge = afterburner(&[("CPU temperature", 71.0)]);
        put32(&mut huge, 12, u32::MAX);
        assert_eq!(parse_afterburner(&huge), Reading::default());
        put32(&mut huge, 12, 1);
        put32(&mut huge, 8, u32::MAX);
        assert_eq!(parse_afterburner(&huge), Reading::default(), "a header offset past the end");
    }

    #[test]
    #[ignore = "needs Afterburner or HWiNFO running: run with --ignored --nocapture"]
    fn live_cpu_readings() {
        let c = cpu();
        println!("{c:?}");
        assert!(c.temp.is_some());
    }
}

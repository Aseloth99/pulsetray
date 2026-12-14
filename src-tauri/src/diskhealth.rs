#![allow(unsafe_op_in_unsafe_fn)]
//! Disk health without admin rights.
//!
//! * Temperature: `IOCTL_STORAGE_QUERY_PROPERTY` / StorageDeviceTemperatureProperty (NVMe and most SATA drives;
//!   USB bridges usually don't answer). Includes the drive's own warning / critical thresholds.
//! * NVMe: the SMART / health information log page (`StorageDeviceProtocolSpecificProperty`, log page 2) —
//!   what Windows' own "Drive health" uses: critical warning bits, wear (percentage used), available spare,
//!   data written, power-on hours, unsafe shutdowns, media errors; and the drive's thermal management: how long it
//!   ran above its warning / critical temperature, and how often and how long it slowed itself down to cool off
//!   (two levels, TMT1 light and TMT2 heavy). Whether it does so *now* is told by comparing two reads
//!   (`mark_throttling`).
//!
//! The device is opened with no access rights (enough for these queries), so it works for a normal user.

use serde::Serialize;
use std::ffi::c_void;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;

const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
const STORAGE_DEVICE_TEMPERATURE_PROPERTY: u32 = 52;
const STORAGE_DEVICE_PROTOCOL_SPECIFIC_PROPERTY: u32 = 50;
const PROTOCOL_TYPE_NVME: u32 = 3;
const NVME_DATA_TYPE_LOG_PAGE: u32 = 2;
const NVME_LOG_PAGE_HEALTH_INFO: u32 = 2;
/// STORAGE_PROPERTY_QUERY header (PropertyId, QueryType) + STORAGE_PROTOCOL_SPECIFIC_DATA (40 bytes).
const PROTOCOL_HEADER: usize = 8 + 40;
const HEALTH_LOG_LEN: usize = 512;
/// Highest \\.\PhysicalDriveN probed.
const MAX_DRIVES: u32 = 16;

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NvmeHealth {
    /// Critical warning bits (spare low, temperature, reliability degraded, read-only, backup failed).
    pub critical_warning: u8,
    pub spare_pct: u8,
    pub spare_threshold_pct: u8,
    /// Wear: the vendor's estimate of life used (may exceed 100).
    pub used_pct: u8,
    pub read_bytes: f64,
    pub written_bytes: f64,
    pub power_cycles: u64,
    pub power_on_hours: u64,
    pub unsafe_shutdowns: u64,
    pub media_errors: u64,
    /// Minutes the drive has spent at or above its warning / critical composite temperature (lifetime).
    pub warn_temp_minutes: Option<u32>,
    pub crit_temp_minutes: Option<u32>,
    /// Thermal management (lifetime): how often the drive started to slow itself down to cool off, and for how
    /// many seconds in all, at the light (TMT1) and the heavy (TMT2) level. 0 on drives that don't do it.
    /// Each of these six is `None` when the drive doesn't report it: a log too short to have it, all ones (u32::MAX)
    /// or, for a time, a placeholder (`tmt_time`).
    pub tmt1_count: Option<u32>,
    pub tmt2_count: Option<u32>,
    pub tmt1_secs: Option<u32>,
    pub tmt2_secs: Option<u32>,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DiskHealth {
    /// \\.\PhysicalDriveN (matches `DriveStatic::index`).
    pub index: u32,
    pub temp_c: Option<i16>,
    pub warn_c: Option<i16>,
    pub crit_c: Option<i16>,
    pub nvme: Option<NvmeHealth>,
    /// "good", "warn", "bad", or "" when only the temperature is known.
    pub status: String,
    /// Is the drive slowing itself down because of heat (`mark_throttling`)? "heavy" (TMT2) / "light" (TMT1) since the
    /// previous read, "none"; `None` = not known: no NVMe thermal management data, or no recent read to compare with.
    pub throttle: Option<&'static str>,
}

fn le(bytes: &[u8]) -> u128 {
    bytes.iter().rev().fold(0u128, |acc, b| (acc << 8) | *b as u128)
}

/// STORAGE_TEMPERATURE_DATA_DESCRIPTOR -> (current, warning threshold, critical threshold), all °C.
/// The current value is the first valid sensor: on NVMe that is the composite temperature, the one drive tools
/// (CrystalDiskInfo, Windows' "Drive health") show; the other entries are individual sensors.
pub fn parse_temperature(buf: &[u8]) -> Option<(i16, Option<i16>, Option<i16>)> {
    if buf.len() < 24 {
        return None;
    }
    let critical = i16::from_le_bytes([buf[8], buf[9]]);
    let warning = i16::from_le_bytes([buf[10], buf[11]]);
    let count = u16::from_le_bytes([buf[12], buf[13]]) as usize;
    let current = (0..count)
        .map(|i| 24 + 16 * i)
        .take_while(|off| off + 4 <= buf.len())
        .map(|off| i16::from_le_bytes([buf[off + 2], buf[off + 3]]))
        .find(|t| (-60..=150).contains(t) && *t != 0)?;
    let threshold = |v: i16| (v > 0 && v < 200).then_some(v);
    Some((current, threshold(warning), threshold(critical)))
}

/// NVME_HEALTH_INFO_LOG (512 bytes) -> the fields shown. Data units are 1000 × 512 bytes.
pub fn parse_nvme_log(log: &[u8]) -> Option<(NvmeHealth, Option<i16>)> {
    if log.len() < 176 {
        return None;
    }
    let kelvin = u16::from_le_bytes([log[1], log[2]]);
    let temp = (kelvin > 200 && kelvin < 450).then(|| kelvin as i16 - 273);
    let units = |r: std::ops::Range<usize>| le(&log[r]) as f64 * 512_000.0;
    let count = |r: std::ops::Range<usize>| le(&log[r]).min(u64::MAX as u128) as u64;
    // The thermal fields (NVMe 1.2 and later) sit past the counters; a shorter log simply has none.
    let dword = |at: usize| log.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let (tmt1_count, tmt2_count) = (reported(dword(216)), reported(dword(220)));
    Some((
        NvmeHealth {
            critical_warning: log[0],
            spare_pct: log[3],
            spare_threshold_pct: log[4],
            used_pct: log[5],
            read_bytes: units(32..48),
            written_bytes: units(48..64),
            power_cycles: count(112..128),
            power_on_hours: count(128..144),
            unsafe_shutdowns: count(144..160),
            media_errors: count(160..176),
            warn_temp_minutes: reported(dword(192)),
            crit_temp_minutes: reported(dword(196)),
            tmt1_count,
            tmt2_count,
            tmt1_secs: tmt_time(dword(224), dword(216)),
            tmt2_secs: tmt_time(dword(228), dword(220)),
        },
        temp,
    ))
}

/// A thermal field as read, `None` when it isn't there or is all ones (u32::MAX: "not reported", never a count).
fn reported(v: Option<u32>) -> Option<u32> {
    v.filter(|v| *v != u32::MAX)
}

/// A thermal-management total time as read (`secs`, next to its level's transition count as read), or `None`: not
/// there, all ones (u32::MAX), or 65535 next to no counted transition, a placeholder (the NVMe drive of the dev
/// machine reports 65535 s at the heavy level, which it has never entered: 18 hours of heavy throttling that never
/// happened). A real time that large comes with transitions; a count of all ones is none.
fn tmt_time(secs: Option<u32>, transitions: Option<u32>) -> Option<u32> {
    let secs = reported(secs)?;
    let counted = transitions.is_some_and(|n| n > 0 && n != u32::MAX);
    (counted || secs != 0xFFFF).then_some(secs)
}

/// Did the drive slow itself down because of heat between two reads of its log? "heavy" when its second thermal
/// management level (TMT2) was on (its time or its count grew), "light" for the first level (TMT1), else "none".
/// `None` when the two reads can't be compared: a counter went back or the power cycles differ (another drive in
/// the slot, or the drive was powered off and on in between, e.g. by sleep).
pub fn throttle_between(prev: &NvmeHealth, now: &NvmeHealth) -> Option<&'static str> {
    // a field that is not reported in either read (`reported`, `tmt_time`) is left out of the comparison
    let grew = |a: Option<u32>, b: Option<u32>| matches!((a, b), (Some(a), Some(b)) if b > a);
    let both = |a: Option<u32>, b: Option<u32>| a.is_some() && b.is_some();
    let pairs = [
        (prev.tmt1_count, now.tmt1_count),
        (prev.tmt2_count, now.tmt2_count),
        (prev.tmt1_secs, now.tmt1_secs),
        (prev.tmt2_secs, now.tmt2_secs),
    ];
    // nothing to compare: the drive reports none of them
    if !pairs.iter().any(|&(a, b)| both(a, b)) {
        return None;
    }
    let back = pairs.iter().any(|&(a, b)| grew(b, a));
    if back || now.power_cycles != prev.power_cycles {
        return None;
    }
    Some(if grew(prev.tmt2_secs, now.tmt2_secs) || grew(prev.tmt2_count, now.tmt2_count) {
        "heavy"
    } else if grew(prev.tmt1_secs, now.tmt1_secs) || grew(prev.tmt1_count, now.tmt1_count) {
        "light"
    } else {
        "none"
    })
}

/// Fills in `throttle` of a fresh read from the read before it (`prev`; `None` when there is none recent enough to
/// tell "now" from "some time ago"). Drives are matched by their number.
pub fn mark_throttling(fresh: &mut [DiskHealth], prev: Option<&[DiskHealth]>) {
    for h in fresh.iter_mut() {
        let before = prev.and_then(|p| p.iter().find(|o| o.index == h.index)).and_then(|o| o.nvme.as_ref());
        h.throttle = match (before, &h.nvme) {
            (Some(b), Some(n)) => throttle_between(b, n),
            _ => None,
        };
    }
}

/// Overall verdict, the way drive tools phrase it: "bad" when the drive itself raises a critical warning or is
/// worn out, "warn" when it is getting there (≥ 80 % wear, spare near its threshold, media errors, too hot).
pub fn verdict(h: &DiskHealth) -> &'static str {
    let hot = matches!((h.temp_c, h.crit_c), (Some(t), Some(c)) if t >= c);
    let warm = matches!((h.temp_c, h.warn_c), (Some(t), Some(w)) if t >= w);
    match &h.nvme {
        Some(n) => {
            if n.critical_warning != 0 || n.used_pct >= 100 || hot {
                "bad"
            } else if n.used_pct >= 80
                || n.media_errors > 0
                || (n.spare_threshold_pct > 0 && n.spare_pct < n.spare_threshold_pct.saturating_add(10))
                || warm
            {
                "warn"
            } else {
                "good"
            }
        }
        None if hot => "bad",
        None if warm => "warn",
        None => "",
    }
}

unsafe fn query(h: HANDLE, input: &[u8], out_len: usize) -> Option<Vec<u8>> {
    let mut buf = vec![0u8; out_len.max(input.len())];
    buf[..input.len()].copy_from_slice(input);
    let mut returned = 0u32;
    DeviceIoControl(
        h,
        IOCTL_STORAGE_QUERY_PROPERTY,
        Some(buf.as_ptr() as *const c_void),
        input.len() as u32,
        Some(buf.as_mut_ptr() as *mut c_void),
        buf.len() as u32,
        Some(&mut returned),
        None,
    )
    .ok()?;
    buf.truncate(returned as usize);
    Some(buf)
}

/// The NVMe SMART / health information log (512 bytes), or `None` for a drive that isn't NVMe (or doesn't answer).
unsafe fn health_log(h: HANDLE) -> Option<Vec<u8>> {
    let mut p = Vec::with_capacity(PROTOCOL_HEADER + HEALTH_LOG_LEN);
    p.extend_from_slice(&STORAGE_DEVICE_PROTOCOL_SPECIFIC_PROPERTY.to_le_bytes());
    p.extend_from_slice(&0u32.to_le_bytes());
    for v in [PROTOCOL_TYPE_NVME, NVME_DATA_TYPE_LOG_PAGE, NVME_LOG_PAGE_HEALTH_INFO, 0, 40, HEALTH_LOG_LEN as u32, 0, 0] {
        p.extend_from_slice(&v.to_le_bytes());
    }
    p.extend_from_slice(&[0u8; 8]);
    p.resize(PROTOCOL_HEADER + HEALTH_LOG_LEN, 0);
    let buf = query(h, &p, p.len())?;
    (buf.len() >= PROTOCOL_HEADER + HEALTH_LOG_LEN).then(|| buf[PROTOCOL_HEADER..PROTOCOL_HEADER + HEALTH_LOG_LEN].to_vec())
}

unsafe fn read_handle(h: HANDLE, index: u32) -> Option<DiskHealth> {
    let mut out = DiskHealth { index, ..Default::default() };
    let mut q = Vec::with_capacity(12);
    q.extend_from_slice(&STORAGE_DEVICE_TEMPERATURE_PROPERTY.to_le_bytes());
    q.extend_from_slice(&0u32.to_le_bytes()); // PropertyStandardQuery
    q.extend_from_slice(&[0u8; 4]);
    if let Some((t, w, c)) = query(h, &q, 1024).as_deref().and_then(parse_temperature) {
        out.temp_c = Some(t);
        out.warn_c = w;
        out.crit_c = c;
    }

    if let Some((n, t)) = health_log(h).as_deref().and_then(parse_nvme_log) {
        if out.temp_c.is_none() {
            out.temp_c = t;
        }
        out.nvme = Some(n);
    }
    if out.temp_c.is_none() && out.nvme.is_none() {
        return None;
    }
    out.status = verdict(&out).to_string();
    Some(out)
}

/// Every physical drive that reports a temperature or NVMe health (others are left out).
pub fn read_all() -> Vec<DiskHealth> {
    let mut out = Vec::new();
    for index in 0..MAX_DRIVES {
        let path: Vec<u16> = format!("\\\\.\\PhysicalDrive{index}").encode_utf16().chain(Some(0)).collect();
        unsafe {
            let Ok(h) = CreateFileW(
                PCWSTR(path.as_ptr()),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            ) else {
                continue;
            };
            if let Some(h_info) = read_handle(h, index) {
                out.push(h_info);
            }
            let _ = CloseHandle(h);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// StorageDeviceTemperatureProperty as returned by the Samsung 990 PRO on the dev machine (trimmed to 3 infos).
    fn temp_sample() -> Vec<u8> {
        let mut b = hex("280000002800000055005200030000000000000000000000");
        for (i, t) in [(0u16, 47i16), (1, 47), (2, 54)] {
            let mut info = vec![0u8; 16];
            info[0..2].copy_from_slice(&i.to_le_bytes());
            info[2..4].copy_from_slice(&t.to_le_bytes());
            info[4..6].copy_from_slice(&(-274i16).to_le_bytes());
            b.extend(info);
        }
        b
    }

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    fn nvme_log(critical: u8, spare: u8, thr: u8, used: u8, media: u64) -> Vec<u8> {
        let mut log = vec![0u8; 512];
        log[0] = critical;
        log[1..3].copy_from_slice(&(46u16 + 273).to_le_bytes());
        log[3] = spare;
        log[4] = thr;
        log[5] = used;
        log[48..56].copy_from_slice(&105_312_500u64.to_le_bytes()); // data units written
        log[112..120].copy_from_slice(&1330u64.to_le_bytes());
        log[128..136].copy_from_slice(&7035u64.to_le_bytes());
        log[144..152].copy_from_slice(&160u64.to_le_bytes());
        log[160..168].copy_from_slice(&media.to_le_bytes());
        log
    }

    /// A health log with the thermal fields: warning / critical minutes, TMT1 / TMT2 counts and seconds.
    fn thermal_log(warn_min: u32, crit_min: u32, counts: (u32, u32), secs: (u32, u32)) -> Vec<u8> {
        let mut log = nvme_log(0, 100, 10, 2, 0);
        for (at, v) in [(192, warn_min), (196, crit_min), (216, counts.0), (220, counts.1), (224, secs.0), (228, secs.1)] {
            log[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
        log
    }

    fn nvme_of(log: &[u8]) -> NvmeHealth {
        parse_nvme_log(log).unwrap().0
    }

    fn drive(index: u32, n: Option<NvmeHealth>) -> DiskHealth {
        DiskHealth { index, temp_c: Some(50), nvme: n, ..Default::default() }
    }

    #[test]
    fn thermal_management_fields_are_read_at_their_nvme_offsets() {
        let n = nvme_of(&thermal_log(12, 1, (7, 2), (3600, 45)));
        assert_eq!((n.warn_temp_minutes, n.crit_temp_minutes), (Some(12), Some(1)));
        assert_eq!((n.tmt1_count, n.tmt2_count, n.tmt1_secs, n.tmt2_secs), (Some(7), Some(2), Some(3600), Some(45)));
        // the fields before them are unchanged
        assert_eq!((n.power_cycles, n.power_on_hours, n.unsafe_shutdowns), (1330, 7035, 160));
        // a log that ends before the thermal fields still gives the rest; the thermal fields are not reported
        let short = &nvme_log(0, 100, 10, 2, 0)[..180];
        let n = nvme_of(short);
        assert_eq!(n.power_on_hours, 7035);
        assert_eq!((n.warn_temp_minutes, n.crit_temp_minutes, n.tmt1_count, n.tmt2_count), (None, None, None, None));
        assert_eq!((n.tmt1_secs, n.tmt2_secs), (None, None));
        // one that ends inside them has the ones before its end
        let n = nvme_of(&thermal_log(12, 1, (7, 2), (3600, 45))[..224]);
        assert_eq!((n.tmt2_count, n.tmt1_secs), (Some(2), None));
    }

    #[test]
    fn an_all_ones_time_without_transitions_is_a_placeholder() {
        // what the dev machine's drive reports: 355 s light, 65535 s heavy, no transitions counted
        let n = nvme_of(&thermal_log(0, 0, (0, 0), (355, 0xFFFF)));
        assert_eq!((n.tmt1_secs, n.tmt2_secs), (Some(355), None));
        assert_eq!(nvme_of(&thermal_log(0, 0, (0, 0), (u32::MAX, 0))).tmt1_secs, None);
        // with transitions it is a real (if long) time
        assert_eq!(nvme_of(&thermal_log(0, 0, (0, 3), (0, 0xFFFF))).tmt2_secs, Some(0xFFFF));
        // a count of all ones is no transition: 65535 next to it is still a placeholder
        assert_eq!(nvme_of(&thermal_log(0, 0, (0, u32::MAX), (0, 0xFFFF))).tmt2_secs, None);
        // all ones is never a time, transitions or not
        assert_eq!(nvme_of(&thermal_log(0, 0, (5, 0), (u32::MAX, 0))).tmt1_secs, None);
        // a placeholder never reads as a slowdown, and the other level is still compared
        let a = nvme_of(&thermal_log(0, 0, (0, 0), (355, 0xFFFF)));
        assert_eq!(throttle_between(&a, &nvme_of(&thermal_log(0, 0, (0, 0), (355, 0xFFFF)))), Some("none"));
        assert_eq!(throttle_between(&a, &nvme_of(&thermal_log(0, 0, (0, 0), (390, 0xFFFF)))), Some("light"));
    }

    #[test]
    fn all_ones_is_not_reported_in_any_thermal_field() {
        let n = nvme_of(&thermal_log(u32::MAX, u32::MAX, (u32::MAX, u32::MAX), (u32::MAX, u32::MAX)));
        assert_eq!((n.warn_temp_minutes, n.crit_temp_minutes, n.tmt1_count, n.tmt2_count), (None, None, None, None));
        assert_eq!((n.tmt1_secs, n.tmt2_secs), (None, None));
        // the fields around them are read as before
        assert_eq!((n.power_cycles, n.power_on_hours), (1330, 7035));
        // one such field leaves the others as read
        let n = nvme_of(&thermal_log(u32::MAX, 3, (u32::MAX, 2), (100, 45)));
        assert_eq!((n.warn_temp_minutes, n.crit_temp_minutes, n.tmt1_count, n.tmt2_count), (None, Some(3), None, Some(2)));
        assert_eq!((n.tmt1_secs, n.tmt2_secs), (Some(100), Some(45)));
        // a drive that reports none of them can't say whether it slowed down
        let none = nvme_of(&thermal_log(u32::MAX, u32::MAX, (u32::MAX, u32::MAX), (u32::MAX, u32::MAX)));
        assert_eq!(throttle_between(&none, &none.clone()), None);
        // the reported ones are still compared: a count of all ones neither grows nor goes back
        let a = nvme_of(&thermal_log(0, 0, (u32::MAX, u32::MAX), (100, 0)));
        assert_eq!(throttle_between(&a, &nvme_of(&thermal_log(0, 0, (4, u32::MAX), (100, 0)))), Some("none"));
        assert_eq!(throttle_between(&a, &nvme_of(&thermal_log(0, 0, (u32::MAX, u32::MAX), (130, 0)))), Some("light"));
    }

    #[test]
    fn throttling_now_is_a_counter_that_grew_since_the_previous_read() {
        let base = nvme_of(&thermal_log(0, 0, (4, 1), (100, 10)));
        let same = nvme_of(&thermal_log(0, 0, (4, 1), (100, 10)));
        assert_eq!(throttle_between(&base, &same), Some("none"));
        assert_eq!(throttle_between(&base, &nvme_of(&thermal_log(0, 0, (4, 1), (130, 10)))), Some("light"), "TMT1 time grew");
        assert_eq!(throttle_between(&base, &nvme_of(&thermal_log(0, 0, (5, 1), (100, 10)))), Some("light"), "TMT1 started again");
        assert_eq!(throttle_between(&base, &nvme_of(&thermal_log(0, 0, (5, 1), (140, 12)))), Some("heavy"), "TMT2 wins");
        assert_eq!(throttle_between(&base, &nvme_of(&thermal_log(0, 0, (4, 2), (100, 10)))), Some("heavy"));
        // the warning-temperature minutes alone are no slowdown
        assert_eq!(throttle_between(&base, &nvme_of(&thermal_log(5, 0, (4, 1), (100, 10)))), Some("none"));
    }

    #[test]
    fn reads_that_cant_be_compared_tell_nothing() {
        let base = nvme_of(&thermal_log(0, 0, (4, 1), (100, 10)));
        // a counter went back: another drive, or a reset
        assert_eq!(throttle_between(&base, &nvme_of(&thermal_log(0, 0, (0, 0), (0, 0)))), None);
        // powered off and on in between (sleep): the counters may have grown at any time since
        let mut cycled = nvme_of(&thermal_log(0, 0, (5, 1), (200, 10)));
        cycled.power_cycles += 1;
        assert_eq!(throttle_between(&base, &cycled), None);
    }

    #[test]
    fn every_drive_is_compared_with_its_own_previous_read() {
        let cool = nvme_of(&thermal_log(0, 0, (4, 1), (100, 10)));
        let hot = nvme_of(&thermal_log(0, 0, (4, 1), (125, 10)));
        let prev = vec![drive(0, Some(cool.clone())), drive(1, Some(cool.clone())), drive(3, None)];
        let mut fresh = vec![drive(1, Some(hot.clone())), drive(0, Some(cool.clone())), drive(2, Some(hot.clone())), drive(3, None)];
        mark_throttling(&mut fresh, Some(&prev));
        let got: Vec<_> = fresh.iter().map(|h| (h.index, h.throttle)).collect();
        assert_eq!(got, vec![(1, Some("light")), (0, Some("none")), (2, None), (3, None)], "new drive / no NVMe: not known");
        // no recent read to compare with: nothing is known yet
        mark_throttling(&mut fresh, None);
        assert!(fresh.iter().all(|h| h.throttle.is_none()));
    }

    #[test]
    fn temperature_is_the_composite_sensor_with_the_thresholds() {
        assert_eq!(parse_temperature(&temp_sample()), Some((47, Some(82), Some(85))));
        assert_eq!(parse_temperature(&[0u8; 10]), None);
        // a drive that reports nothing usable
        let mut empty = temp_sample();
        for i in 0..3 {
            empty[24 + 16 * i + 2] = 0;
            empty[24 + 16 * i + 3] = 0;
        }
        assert_eq!(parse_temperature(&empty), None);
    }

    #[test]
    fn nvme_log_fields() {
        let (n, t) = parse_nvme_log(&nvme_log(0, 100, 10, 2, 0)).unwrap();
        assert_eq!(t, Some(46));
        assert_eq!((n.spare_pct, n.spare_threshold_pct, n.used_pct), (100, 10, 2));
        assert_eq!((n.power_cycles, n.power_on_hours, n.unsafe_shutdowns, n.media_errors), (1330, 7035, 160, 0));
        assert!((n.written_bytes / 1e12 - 53.92).abs() < 0.01, "{}", n.written_bytes);
    }

    #[test]
    fn verdicts() {
        let with = |log: Vec<u8>, temp: Option<i16>| {
            let (n, _) = parse_nvme_log(&log).unwrap();
            DiskHealth { index: 0, temp_c: temp, warn_c: Some(82), crit_c: Some(85), nvme: Some(n), ..Default::default() }
        };
        assert_eq!(verdict(&with(nvme_log(0, 100, 10, 2, 0), Some(46))), "good");
        assert_eq!(verdict(&with(nvme_log(0, 100, 10, 85, 0), Some(46))), "warn", "worn");
        assert_eq!(verdict(&with(nvme_log(0, 100, 10, 2, 3), Some(46))), "warn", "media errors");
        assert_eq!(verdict(&with(nvme_log(0, 15, 10, 2, 0), Some(46))), "warn", "spare near threshold");
        assert_eq!(verdict(&with(nvme_log(0, 100, 10, 2, 0), Some(83))), "warn", "above the warning temperature");
        assert_eq!(verdict(&with(nvme_log(0x04, 100, 10, 2, 0), Some(46))), "bad", "reliability degraded");
        assert_eq!(verdict(&with(nvme_log(0, 100, 10, 100, 0), Some(46))), "bad", "worn out");
        let sata = DiskHealth { temp_c: Some(40), warn_c: Some(60), crit_c: Some(70), ..Default::default() };
        assert_eq!(verdict(&sata), "", "temperature alone says nothing about wear");
    }

    #[test]
    #[ignore = "reads the real drives of this machine"]
    fn live_read() {
        for d in read_all() {
            println!("{d:?}");
        }
        // the thermal part of each NVMe log as raw bytes (176..232), to check the fields against the drive
        for index in 0..MAX_DRIVES {
            let path: Vec<u16> = format!("\\\\.\\PhysicalDrive{index}").encode_utf16().chain(Some(0)).collect();
            unsafe {
                let Ok(h) = CreateFileW(PCWSTR(path.as_ptr()), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, None) else {
                    continue;
                };
                if let Some(log) = health_log(h) {
                    let hex: Vec<String> = log[176..232].chunks(4).map(|c| c.iter().map(|b| format!("{b:02x}")).collect()).collect();
                    println!("drive {index} log[176..232] by 4 bytes: {}", hex.join(" "));
                }
                let _ = CloseHandle(h);
            }
        }
    }
}

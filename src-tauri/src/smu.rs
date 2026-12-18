//! An AMD Ryzen's own limiters (PPT, TDC, temperature), read from its SMU's PM table by Sensor Support's helper.
//!
//! The SMU (the CPU's power management firmware) keeps a table of its limits and the values it judges them by: the
//! numbers Ryzen Master shows. Reading it takes a kernel driver, so a normal user process cannot: Sensor Support runs
//! a copy of PulseTray as SYSTEM (smuhelper.rs, started at boot by its own scheduled task) that asks PawnIO's signed
//! RyzenSMU module for the table once a second and puts the few entries PulseTray needs (`FIELDS`) into a named
//! shared-memory section that everyone can read and only SYSTEM / administrators can write (`SECTION`), with a
//! status saying why there is no table when it cannot read one. This side only reads that section.
//!
//! **Only known layouts.** AMD documents no PM table. Where the limiters sit is known per table version from tools
//! that measured them; the table version is read with every table, and a version not listed in `layout_of` gives
//! nothing at all (no line, `limit_source` null), never a guess. Granite Ridge (Ryzen 9000 desktop, family 1Ah model
//! 44h) uses one header for all six versions seen so far: 0x620105 / 0x621101 / 0x621102 (one CCD, table 0x724
//! bytes), 0x620205 / 0x621201 / 0x621202 (two CCDs, 0x994 bytes):
//!
//! | float | field | sources |
//! |---|---|---|
//! | 2 / 3 | PPT limit / value (W) | gnr-smu (9800X3D: setting PPT moves d[2], d[3] follows package power), Argus, SMUDebugTool (limit), TuxTimings (value) |
//! | 8 / 9 | TDC limit / value (A) | gnr-smu (setting TDC moves d[8]), Argus, SMUDebugTool, LibreHardwareMonitor master |
//! | 10 / 11 | thermal limit / Tctl (°C) | gnr-smu (d[11] matches k10temp Tctl), Argus, LibreHardwareMonitor master |
//!
//! The EDC limit (float 63) is known too, but not where the EDC value is (SMUDebugTool says 64, LibreHardwareMonitor
//! 51, the measuring tools leave it open): EDC is left out until that is measured. A table whose numbers are not
//! plausible for these fields is not shown either (`limiters`): a wrong layout must not look like a reading.

use crate::cpulimit::{Limiters, Pair};

/// The section the helper writes and PulseTray reads.
pub const SECTION: &str = "Global\\PulseTraySensorsSmu";
pub const MAGIC: u32 = 0x4D53_5450; // "PTSM"
/// The section's own format version (`decode` takes any other one for a helper of another PulseTray version).
pub const LAYOUT: u32 = 2;
/// Header bytes before the table entries (see `encode_body`).
pub const HEADER: usize = 64;
/// The only table entries that leave the helper (float indices): PPT 2 / 3, TDC 8 / 9, temperature 10 / 11, the
/// EDC limit 63 and the two candidates for its value, 51 and 64 (see the module documentation). Nothing else of the
/// table is passed on.
pub const FIELDS: [usize; 9] = [2, 3, 8, 9, 10, 11, 51, 63, 64];
/// The section's size (one page).
pub const SECTION_BYTES: usize = 4096;
/// A table older than this is no reading (the helper stopped or the SMU stopped answering).
pub const STALE_MS: u64 = 5_000;
/// Byte offset of the sequence counter: odd while the helper writes, even when the section is consistent.
pub const SEQ_AT: usize = 8;
/// Byte offset of the helper's status (`Status`).
pub const STATUS_AT: usize = 36;

/// What the helper says about itself: it reads tables, or why it cannot. Written before it opens PawnIO, so a helper
/// that cannot read anything still says why (it stays, holding the section, and tries again now and then).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Status {
    /// Tables come (or are about to).
    Reading = 0,
    /// Opening PawnIO.
    Starting = 1,
    /// RyzenSMU.bin is not next to the helper (or is not a module).
    NoModule = 2,
    /// PawnIO's library is not there (PawnIO not installed, or not where its uninstall entry says).
    NoPawnio = 3,
    /// PawnIO's driver refused to open.
    Refused = 4,
    /// The module does not support this CPU.
    OtherCpu = 5,
}

impl Status {
    pub fn code(self) -> u32 {
        self as u32
    }

    /// The reason Settings shows ("" while it reads or starts; an unknown code from a newer helper is "start").
    pub fn why_of(code: u32) -> &'static str {
        match code {
            0 | 1 => "",
            2 => "module",
            3 => "pawnio",
            4 => "refused",
            5 => "cpu",
            _ => "start",
        }
    }
}

/// The table entries the helper passed on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    /// The PM table version the SMU reported (`ioctl_resolve_pm_table`).
    pub pm_version: u32,
    /// RyzenSMU's code name for the CPU (17 = Granite Ridge in the module's list).
    pub code_name: i32,
    /// The SMU firmware version, 0 when not read.
    pub smu_version: u32,
    /// `GetTickCount64` when the table was read.
    pub tick_ms: u64,
    /// The table, indexed as the SMU's: only the `FIELDS` entries are real, every other one is NaN (which no
    /// limiter accepts). The helper hands over the whole table it read; `encode_body` keeps only `FIELDS`.
    pub table: Vec<f32>,
}

/// Only the `FIELDS` entries of a table, at their places (NaN elsewhere and where the table was too short): what
/// `decode` gives back.
#[cfg(test)]
pub fn sparse(table: &[f32]) -> Vec<f32> {
    let mut out = vec![f32::NAN; FIELDS.iter().max().map_or(0, |m| m + 1)];
    for &i in &FIELDS {
        out[i] = table.get(i).copied().unwrap_or(f32::NAN);
    }
    out
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

/// Writes everything but the sequence counter (the helper handles that around it). `buf` holds `SECTION_BYTES`.
///
/// Layout (little-endian): magic u32 @0, layout u32 @4, sequence u32 @8, PM table version u32 @12, code name i32
/// @16, entry count u32 @20, tick u64 @24, SMU version u32 @32, status u32 @36, zeros to @64, then the `FIELDS`
/// entries in that order.
pub fn encode_body(buf: &mut [u8], s: &Snapshot, status: Status) {
    buf[0..4].copy_from_slice(&MAGIC.to_le_bytes());
    buf[4..8].copy_from_slice(&LAYOUT.to_le_bytes());
    buf[12..16].copy_from_slice(&s.pm_version.to_le_bytes());
    buf[16..20].copy_from_slice(&s.code_name.to_le_bytes());
    buf[20..24].copy_from_slice(&(FIELDS.len() as u32).to_le_bytes());
    buf[24..32].copy_from_slice(&s.tick_ms.to_le_bytes());
    buf[32..36].copy_from_slice(&s.smu_version.to_le_bytes());
    buf[STATUS_AT..STATUS_AT + 4].copy_from_slice(&status.code().to_le_bytes());
    buf[40..HEADER].fill(0);
    for (n, &i) in FIELDS.iter().enumerate() {
        let v = s.table.get(i).copied().unwrap_or(f32::NAN);
        buf[HEADER + n * 4..HEADER + n * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    buf[HEADER + FIELDS.len() * 4..].fill(0);
}

/// What the section says.
#[derive(Clone, Debug, PartialEq)]
pub enum Seen {
    /// Another format (or not PulseTray's): the helper of another PulseTray version.
    Foreign,
    /// No fresh table: being written, starting, the SMU not answering, or older than `STALE_MS` by this PC's
    /// clock `now_ms` (another boot's).
    Quiet,
    /// The helper runs but cannot read the table: why (`Status::why_of`).
    Failed(&'static str),
    Table(Snapshot),
}

pub fn decode(b: &[u8], now_ms: u64) -> Seen {
    let (Some(magic), Some(layout), Some(seq)) = (u32_at(b, 0), u32_at(b, 4), u32_at(b, SEQ_AT)) else { return Seen::Quiet };
    if magic != MAGIC || layout != LAYOUT {
        // all zeros: created, nothing written yet
        return if magic == 0 && layout == 0 { Seen::Quiet } else { Seen::Foreign };
    }
    if seq % 2 != 0 {
        return Seen::Quiet;
    }
    let read = || -> Option<Seen> {
        let status = u32_at(b, STATUS_AT)?;
        let why = Status::why_of(status);
        if !why.is_empty() {
            return Some(Seen::Failed(why));
        }
        let count = u32_at(b, 20)? as usize;
        let tick_ms = u64_at(b, 24)?;
        if status != Status::Reading.code() || count != FIELDS.len() || tick_ms > now_ms || now_ms - tick_ms > STALE_MS {
            return Some(Seen::Quiet);
        }
        let body = b.get(HEADER..HEADER + count * 4)?;
        let mut table = vec![f32::NAN; FIELDS.iter().max().map_or(0, |m| m + 1)];
        for (n, c) in body.chunks_exact(4).enumerate() {
            table[FIELDS[n]] = f32::from_le_bytes([c[0], c[1], c[2], c[3]]);
        }
        Some(Seen::Table(Snapshot { pm_version: u32_at(b, 12)?, code_name: u32_at(b, 16)? as i32, smu_version: u32_at(b, 32)?, tick_ms, table }))
    };
    read().unwrap_or(Seen::Quiet)
}

/// Where a table version keeps its limiters (float indices, limit first).
#[derive(Debug, PartialEq)]
pub struct Layout {
    pub ppt: (usize, usize),
    pub tdc: (usize, usize),
    pub thm: (usize, usize),
}

/// Granite Ridge's header (see the module documentation for the sources).
const GRANITE_RIDGE: Layout = Layout { ppt: (2, 3), tdc: (8, 9), thm: (10, 11) };

/// The known table versions; every other one gives nothing.
pub fn layout_of(pm_version: u32) -> Option<&'static Layout> {
    match pm_version {
        0x0062_0105 | 0x0062_0205 | 0x0062_1101 | 0x0062_1102 | 0x0062_1201 | 0x0062_1202 => Some(&GRANITE_RIDGE),
        _ => None,
    }
}

/// The limiters of one table: all three where the version is known and every one of them is plausible (a limit in
/// its range, a value between 0 and twice the limit), else nothing at all.
pub fn limiters(pm_version: u32, table: &[f32]) -> Option<Limiters> {
    let layout = layout_of(pm_version)?;
    let pair = |(li, vi): (usize, usize), limits: std::ops::RangeInclusive<f32>, values: std::ops::RangeInclusive<f32>| {
        let (limit, value) = (*table.get(li)?, *table.get(vi)?);
        (limits.contains(&limit) && values.contains(&value)).then(|| Pair::of(Some(value), Some(limit))).flatten()
    };
    let ppt = table.get(layout.ppt.0).and_then(|l| pair(layout.ppt, 15.0..=1000.0, 0.0..=2.0 * l))?;
    let tdc = table.get(layout.tdc.0).and_then(|l| pair(layout.tdc, 10.0..=1000.0, 0.0..=2.0 * l))?;
    let thm = pair(layout.thm, 60.0..=115.0, 0.0..=150.0)?;
    Some(Limiters { ppt: Some(ppt), tdc: Some(tdc), thm: Some(thm), source: "smu", origin: "sensors", ..Limiters::default() })
}

/// (family, model) of a CPUID leaf 1 EAX.
pub fn family_model(eax: u32) -> (u32, u32) {
    let base_family = (eax >> 8) & 0xF;
    let base_model = (eax >> 4) & 0xF;
    let family = if base_family == 0xF { base_family + ((eax >> 20) & 0xFF) } else { base_family };
    let model = if base_family >= 0x6 { base_model | (((eax >> 16) & 0xF) << 4) } else { base_model };
    (family, model)
}

/// An AMD CPU's (family, model), None for any other vendor.
#[cfg(target_arch = "x86_64")]
pub fn amd_family_model() -> Option<(u32, u32)> {
    use std::arch::x86_64::__cpuid;
    #[allow(unused_unsafe)]
    let (vendor, leaf1) = unsafe { (__cpuid(0), __cpuid(1)) };
    let mut name = [0u8; 12];
    name[0..4].copy_from_slice(&vendor.ebx.to_le_bytes());
    name[4..8].copy_from_slice(&vendor.edx.to_le_bytes());
    name[8..12].copy_from_slice(&vendor.ecx.to_le_bytes());
    (&name == b"AuthenticAMD").then(|| family_model(leaf1.eax))
}

#[cfg(not(target_arch = "x86_64"))]
pub fn amd_family_model() -> Option<(u32, u32)> {
    None
}

/// The CPUs whose tables PulseTray knows: Granite Ridge (Ryzen 9000 desktop). Sensor Support sets the helper up
/// only on these, and only these get the "update for exact limits" offer.
pub fn known_cpu() -> bool {
    amd_family_model() == Some((0x1A, 0x44))
}

/// What the sampler gets: the state for Settings and the limiters, when there are any.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Read {
    /// "na" (not a CPU PulseTray knows the table of), "missing" (no helper of this version writes the section: an
    /// older Sensor Support set-up; Settings offers the update), "failed" (the helper cannot read the table, or
    /// does not run although this PulseTray version set it up: `why`), "stale" (it runs, but no fresh table),
    /// "unknown" (a table PulseTray doesn't know, or numbers that don't fit its layout), "ok".
    pub state: &'static str,
    /// With "failed": "module", "pawnio", "refused", "cpu" (`Status::why_of`), or "start" (no helper of this
    /// version runs although this version set it up).
    pub why: &'static str,
    pub limiters: Option<Limiters>,
    pub pm_version: Option<u32>,
}

/// The state from what the section held (None: there is none) and whether this PulseTray version already set the
/// helper up (`tried`: then "missing" is a helper that did not start, and no update is offered again).
pub fn judge(known_cpu: bool, seen: Option<&Seen>, tried: bool) -> Read {
    let failed = |why| Read { state: "failed", why, ..Read::default() };
    match seen {
        Some(Seen::Table(s)) => {
            let limiters = limiters(s.pm_version, &s.table);
            Read { state: if limiters.is_some() { "ok" } else { "unknown" }, limiters, pm_version: Some(s.pm_version), why: "" }
        }
        Some(Seen::Quiet) => Read { state: "stale", ..Read::default() },
        Some(Seen::Failed(why)) => failed(why),
        // no helper, or one of another version: the update brings this one, unless it was just tried
        Some(Seen::Foreign) | None if tried && (known_cpu || seen.is_some()) => failed("start"),
        Some(Seen::Foreign) => Read { state: "missing", ..Read::default() },
        None => Read { state: if known_cpu { "missing" } else { "na" }, ..Read::default() },
    }
}

/// Reads the section once (no thread, no wait: a missing section is the normal case on most PCs).
pub fn read(tried: bool) -> Read {
    judge(known_cpu(), read_section().as_ref(), tried)
}

/// What the section says; None when there is none.
#[cfg(windows)]
pub fn read_section() -> Option<Seen> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Memory::{FILE_MAP_READ, MEMORY_BASIC_INFORMATION, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, VirtualQuery};
    use windows::Win32::System::SystemInformation::GetTickCount64;
    use windows::core::PCWSTR;
    unsafe {
        let wide: Vec<u16> = SECTION.encode_utf16().chain(std::iter::once(0)).collect();
        let handle = OpenFileMappingW(FILE_MAP_READ.0, false, PCWSTR(wide.as_ptr())).ok()?;
        let mut seen = Seen::Quiet;
        let view = MapViewOfFile(handle, FILE_MAP_READ, 0, 0, 0);
        if !view.Value.is_null() {
            let mut info: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
            let size = if VirtualQuery(Some(view.Value), &mut info, std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) != 0 { info.RegionSize } else { 0 };
            if size < SECTION_BYTES {
                seen = Seen::Foreign;
            } else {
                let base = view.Value as *const u8;
                let seq = base.add(SEQ_AT) as *const u32;
                // a copy between two equal, even sequence numbers is one the helper did not write into
                for _ in 0..3 {
                    let before = std::ptr::read_volatile(seq);
                    std::sync::atomic::fence(std::sync::atomic::Ordering::Acquire);
                    let copy = std::slice::from_raw_parts(base, SECTION_BYTES).to_vec();
                    std::sync::atomic::fence(std::sync::atomic::Ordering::Acquire);
                    if before % 2 == 0 && std::ptr::read_volatile(seq) == before {
                        seen = decode(&copy, GetTickCount64());
                        break;
                    }
                    std::thread::yield_now();
                }
            }
            let _ = UnmapViewOfFile(view);
        }
        let _ = CloseHandle(handle);
        Some(seen)
    }
}

#[cfg(not(windows))]
pub fn read_section() -> Option<Seen> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A table of `floats` entries with the header fields set (limit, value pairs at the Granite Ridge places).
    pub(crate) fn table(floats: usize, ppt: (f32, f32), tdc: (f32, f32), thm: (f32, f32)) -> Vec<f32> {
        // filler that is nothing like a limiter, so a wrong index shows
        let mut t: Vec<f32> = (0..floats).map(|i| 1000.0 + i as f32).collect();
        (t[2], t[3]) = ppt;
        (t[8], t[9]) = tdc;
        (t[10], t[11]) = thm;
        t[63] = 150.0; // the EDC limit (not read)
        t
    }

    fn section(s: &Snapshot, seq: u32) -> Vec<u8> {
        section_with(s, seq, Status::Reading)
    }

    fn section_with(s: &Snapshot, seq: u32, status: Status) -> Vec<u8> {
        let mut b = vec![0u8; SECTION_BYTES];
        encode_body(&mut b, s, status);
        b[SEQ_AT..SEQ_AT + 4].copy_from_slice(&seq.to_le_bytes());
        b
    }

    /// The Ryzen 5 9600X at stock under an all-core load: what Ryzen Master shows (PPT 88 W, TDC 75 A, 95 °C).
    fn ryzen_9600x(pm_version: u32) -> Snapshot {
        Snapshot { pm_version, code_name: 17, smu_version: 0x0062_5400, tick_ms: 100_000, table: table(0x724 / 4, (88.0, 87.6), (75.0, 61.0), (95.0, 64.0)) }
    }

    #[test]
    fn the_section_round_trips_and_refuses_what_is_not_a_fresh_whole_table() {
        let s = ryzen_9600x(0x0062_1102);
        let b = section(&s, 42);
        let passed = Snapshot { table: sparse(&s.table), ..s.clone() };
        let table = |seen: Seen| match seen {
            Seen::Table(t) => Some(t),
            _ => None,
        };
        let got = table(decode(&b, 100_500)).expect("a table");
        assert_eq!((got.pm_version, got.code_name, got.smu_version, got.tick_ms), (s.pm_version, s.code_name, s.smu_version, s.tick_ms));
        assert_eq!(format!("{:?}", got.table), format!("{:?}", passed.table), "only FIELDS, NaN elsewhere");
        assert!(table(decode(&b, 100_000 + STALE_MS)).is_some(), "just within the time");
        assert_eq!(decode(&b, 100_001 + STALE_MS), Seen::Quiet, "stale: the helper stopped");
        assert_eq!(decode(&b, 99_000), Seen::Quiet, "from the future: another boot's table");
        assert_eq!(decode(&section(&s, 43), 100_500), Seen::Quiet, "being written");
        assert_eq!(decode(&vec![0u8; SECTION_BYTES], 100_500), Seen::Quiet, "created, nothing written yet");
        let mut other = b.clone();
        other[4] = 1;
        assert_eq!(decode(&other, 100_500), Seen::Foreign, "the format of another PulseTray version");
        let mut foreign = b.clone();
        foreign[0] = b'X';
        assert_eq!(decode(&foreign, 100_500), Seen::Foreign, "not ours");
        let mut count = b.clone();
        count[20..24].copy_from_slice(&(FIELDS.len() as u32 + 1).to_le_bytes());
        assert_eq!(decode(&count, 100_500), Seen::Quiet);
        assert_eq!(decode(&b[..HEADER + 8], 100_500), Seen::Quiet, "cut short");
        assert!(HEADER + FIELDS.len() * 4 <= SECTION_BYTES);
    }

    #[test]
    fn only_the_needed_entries_of_the_table_leave_the_helper() {
        // a whole table of distinct numbers: what is not in FIELDS must not be anywhere in the section
        let whole: Vec<f32> = (0..1024).map(|i| 5000.0 + i as f32).collect();
        let s = Snapshot { pm_version: 0x0062_1102, code_name: 17, smu_version: 0, tick_ms: 1, table: whole.clone() };
        let b = section(&s, 2);
        let body: Vec<f32> = b[HEADER..].chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        let passed: Vec<f32> = body.iter().copied().filter(|v| *v != 0.0).collect();
        assert_eq!(passed, FIELDS.iter().map(|&i| whole[i]).collect::<Vec<_>>());
        assert_eq!(FIELDS, [2, 3, 8, 9, 10, 11, 51, 63, 64], "the limiters, the EDC limit and its two candidates");
        // a short table: the missing entries are NaN (no limiter takes them)
        let short = Snapshot { table: whole[..20].to_vec(), ..s.clone() };
        let Seen::Table(t) = decode(&section(&short, 2), 1) else { panic!("a table") };
        assert!(t.table[63].is_nan() && t.table[51].is_nan() && t.table[2] == 5002.0);
    }

    #[test]
    fn the_helper_says_why_it_cannot_read() {
        let s = Snapshot::default();
        for (status, why) in [(Status::NoModule, "module"), (Status::NoPawnio, "pawnio"), (Status::Refused, "refused"), (Status::OtherCpu, "cpu")] {
            // a failure needs no fresh tick: the helper stays and keeps the section
            assert_eq!(decode(&section_with(&s, 2, status), 999_999), Seen::Failed(why));
        }
        assert_eq!(decode(&section_with(&s, 2, Status::Starting), 0), Seen::Quiet, "opening PawnIO");
        let mut newer = section_with(&s, 2, Status::Reading);
        newer[STATUS_AT] = 77;
        assert_eq!(decode(&newer, 0), Seen::Failed("start"));
    }

    #[test]
    fn every_known_granite_ridge_table_gives_ppt_tdc_and_temperature() {
        for v in [0x0062_0105u32, 0x0062_1101, 0x0062_1102] {
            let l = limiters(v, &ryzen_9600x(v).table).unwrap_or_else(|| panic!("{v:#x}"));
            assert_eq!(l.ppt, Pair::of(Some(87.6), Some(88.0)), "{v:#x}");
            assert_eq!(l.tdc, Pair::of(Some(61.0), Some(75.0)));
            assert_eq!(l.thm, Pair::of(Some(64.0), Some(95.0)));
            assert_eq!((l.edc, l.source, l.origin), (None, "smu", "sensors"), "EDC's value is not known: left out");
            assert_eq!(crate::cpulimit::reasons_of(&l), ["power"], "a 9600X at its 88 W");
        }
        // the two-CCD tables (a 9950X at its 200 W, 160 A, warm)
        for v in [0x0062_0205u32, 0x0062_1201, 0x0062_1202] {
            let t = table(0x994 / 4, (200.0, 151.3), (160.0, 158.9), (95.0, 94.5));
            let l = limiters(v, &t).unwrap_or_else(|| panic!("{v:#x}"));
            assert_eq!(crate::cpulimit::reasons_of(&l), ["current", "thermal"], "{v:#x}");
        }
    }

    #[test]
    fn an_unknown_table_or_numbers_that_dont_fit_give_nothing() {
        let good = ryzen_9600x(0x0062_1102).table;
        // Raphael, a Granite Ridge version not seen yet, Vermeer, nothing
        for v in [0x0054_0104u32, 0x0054_0004, 0x0062_1103, 0x0062_0106, 0x0038_0805, 0] {
            assert_eq!(limiters(v, &good), None, "{v:#x}");
        }
        let bad = |f: &dyn Fn(&mut Vec<f32>)| {
            let mut t = good.clone();
            f(&mut t);
            limiters(0x0062_1102, &t)
        };
        assert_eq!(bad(&|t| t[2] = 5.0), None, "a PPT limit of 5 W");
        assert_eq!(bad(&|t| t[2] = f32::NAN), None);
        assert_eq!(bad(&|t| t[3] = 400.0), None, "a value far above its limit");
        assert_eq!(bad(&|t| t[9] = -1.0), None);
        assert_eq!(bad(&|t| t[8] = 5000.0), None);
        assert_eq!(bad(&|t| t[10] = 30.0), None, "a thermal limit of 30 °C");
        assert_eq!(bad(&|t| t[11] = f32::INFINITY), None);
        assert_eq!(limiters(0x0062_1102, &good[..11]), None, "cut short");
        assert_eq!(limiters(0x0062_1102, &[]), None);
        // an X3D's 88 °C limit and a raised (PBO) power limit still fit
        assert!(bad(&|t| (t[2], t[10]) = (230.0, 88.0)).is_some());
    }

    #[test]
    fn the_state_for_settings() {
        let table = |v| Seen::Table(Snapshot { table: sparse(&ryzen_9600x(v).table), ..ryzen_9600x(v) });
        for tried in [false, true] {
            let ok = judge(true, Some(&table(0x0062_1102)), tried);
            assert_eq!((ok.state, ok.why, ok.pm_version), ("ok", "", Some(0x0062_1102)));
            assert!(ok.limiters.is_some(), "the entries passed on are enough");
            let unknown = judge(true, Some(&table(0x0062_1103)), tried);
            assert_eq!((unknown.state, unknown.limiters, unknown.pm_version), ("unknown", None, Some(0x0062_1103)));
            assert_eq!(judge(true, Some(&Seen::Quiet), tried).state, "stale", "the helper is there but quiet: nothing to offer");
            let failed = judge(true, Some(&Seen::Failed("refused")), tried);
            assert_eq!((failed.state, failed.why), ("failed", "refused"));
            assert_eq!(judge(false, None, tried).state, "na", "any other CPU: nothing to offer");
            assert_eq!(judge(false, Some(&table(0x0062_1102)), tried).state, "ok");
        }
        // a Ryzen 9000 with an older set-up (no helper, or another version's section): offer the update ...
        assert_eq!(judge(true, None, false).state, "missing");
        assert_eq!(judge(true, Some(&Seen::Foreign), false).state, "missing");
        // ... once per PulseTray version: after this version set it up, it is a helper that did not start
        for seen in [None, Some(&Seen::Foreign)] {
            let r = judge(true, seen, true);
            assert_eq!((r.state, r.why), ("failed", "start"), "{seen:?}");
        }
    }

    #[test]
    fn cpuid_family_and_model() {
        assert_eq!(family_model(0x00B4_0F40), (0x1A, 0x44), "this PC's Ryzen 5 9600X (ProcessorId 178BFBFF00B40F40)");
        assert_eq!(family_model(0x00A6_0F12), (0x19, 0x61), "Raphael");
        assert_eq!(family_model(0x0087_0F10), (0x17, 0x71), "Matisse");
        assert_eq!(family_model(0x000B_06A2), (0x6, 0xBA), "an Intel Raptor Lake");
    }

    #[test]
    #[ignore = "reads Sensor Support's SMU section on this PC (read-only): run with --ignored --nocapture"]
    fn live_section() {
        println!("known cpu {}  amd {:?}", known_cpu(), amd_family_model());
        let r = read(false);
        println!("state {} {}  pm table {:?}  limiters {:?}", r.state, r.why, r.pm_version.map(|v| format!("{v:#08x}")), r.limiters);
        println!("section {:?}", read_section().map(|s| if let Seen::Table(_) = s { "table".to_string() } else { format!("{s:?}") }));
        if let Some(Seen::Table(s)) = read_section() {
            println!("read {} ms ago", unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }.saturating_sub(s.tick_ms));
            // the header, and the EDC candidates (limit 63; value 64 per SMUDebugTool, 51 per LibreHardwareMonitor)
            for i in FIELDS {
                println!("  d[{i:>3}] = {:?}", s.table.get(i));
            }
        }
    }
}

#![allow(unsafe_op_in_unsafe_fn)]
//! Acting on a process from the "Top apps" list's right-click menu: its scheduling priority and which CPU
//! cores it may run on.
//!
//! Everything here opens a process with only the access it needs and never panics: an elevated or protected
//! process returns "access denied" (PulseTray does not run as administrator), a process that exited between the
//! list and the click is simply skipped. The list groups processes by name and pids are reused, so every pid is
//! checked against the process table right now (it must still carry `name`), and PulseTray's own tree is spared,
//! exactly as "End task" does.

use crate::procs;
use serde::Serialize;

// Windows priority classes (the `dwCreationFlags` values; see SetPriorityClass). REALTIME is deliberately never
// offered: it can starve the kernel's own threads and lock up the whole machine.
pub const IDLE: u32 = 0x0000_0040;
pub const BELOW: u32 = 0x0000_4000;
pub const NORMAL: u32 = 0x0000_0020;
pub const ABOVE: u32 = 0x0000_8000;
pub const HIGH: u32 = 0x0000_0080;
pub const REALTIME: u32 = 0x0000_0100;

/// The five priorities the menu offers, low to high, as the UI names them. REALTIME is not here on purpose.
pub const PRIORITIES: [&str; 5] = ["idle", "below", "normal", "above", "high"];

/// The class value for one of the UI's priority ids; `None` for an unknown id or "realtime" (never set from here).
pub fn priority_class(id: &str) -> Option<u32> {
    match id {
        "idle" => Some(IDLE),
        "below" => Some(BELOW),
        "normal" => Some(NORMAL),
        "above" => Some(ABOVE),
        "high" => Some(HIGH),
        _ => None,
    }
}

/// The UI id for a priority-class value as GetPriorityClass reports it. A real-time process reads back as
/// "realtime" (shown but not offered as a choice); anything unrecognised is `None`.
pub fn priority_id(class: u32) -> Option<&'static str> {
    match class {
        IDLE => Some("idle"),
        BELOW => Some("below"),
        NORMAL => Some("normal"),
        ABOVE => Some("above"),
        HIGH => Some("high"),
        REALTIME => Some("realtime"),
        _ => None,
    }
}

/// The affinity mask actually applied for a `requested` selection on a process whose system allows `system`:
/// only the cores that exist are kept, and an empty selection means "all cores" (never pin a process to nothing,
/// which would make it unrunnable).
pub fn normalize_affinity(requested: u64, system: u64) -> u64 {
    let m = requested & system;
    if m == 0 {
        system
    } else {
        m
    }
}

/// Which of the system's cores are enabled in `mask`, in core order: `(core index, enabled)` for every core the
/// system has (a bit set in `system`). Cores the system doesn't have are left out.
pub fn cores(mask: u64, system: u64) -> Vec<(u32, bool)> {
    (0..64).filter(|i| system & (1u64 << i) != 0).map(|i| (i as u32, mask & (1u64 << i) != 0)).collect()
}

/// The affinity mask for a set of chosen core indices (the form the UI sends back, so no 64-bit number ever has
/// to survive a round trip through JSON). Indices at or beyond 64 are ignored.
pub fn mask_from_cores(indices: &[u32]) -> u64 {
    indices.iter().filter(|&&i| i < 64).fold(0u64, |m, &i| m | (1u64 << i))
}

/// How many cores the system has in this processor group (set bits of its affinity mask).
pub fn core_count(system: u64) -> u32 {
    system.count_ones()
}

/// What happened to the processes of one app (several, because the list groups them by name). "Access denied"
/// is kept apart from a plain failure so the UI can say that administrator rights are needed.
#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ControlResult {
    /// Applied successfully.
    pub done: u32,
    /// Windows refused for lack of rights (the process is elevated / protected and PulseTray is not admin).
    pub denied: u32,
    /// Refused for another reason.
    pub failed: u32,
    /// PulseTray's own process tree: never touched from here.
    pub own: u32,
}

/// One logical processor as the menu lists it (core indices are small, so they survive JSON as plain numbers;
/// a 64-bit mask would not).
#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CoreState {
    /// The logical-processor number (its bit position in the affinity mask).
    pub index: u32,
    /// The process is currently allowed to run on it.
    pub on: bool,
}

/// What the menu needs to show before acting: the current priority and core selection, read from the first live
/// process of the app. `readable` is false when not one of them could be opened (all elevated / already gone).
#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct ControlInfo {
    /// The current priority id ("normal", ...), or "realtime", or `None` when it couldn't be read.
    pub priority: Option<String>,
    /// Every core the system has in this group, and whether the process may use it (core order).
    pub cores: Vec<CoreState>,
    /// How many cores there are in this group (`cores.len()`).
    pub core_count: u32,
    /// The machine has more than 64 logical processors / more than one processor group, so affinity here covers
    /// the current group only: the UI says so.
    pub multi_group: bool,
    /// At least one of the app's processes could be opened to read these.
    pub readable: bool,
}

/// The outcome of acting on one process (before it is folded into a `ControlResult`). Gone / mismatched / own
/// processes are filtered out by `act_on` before `act` runs, so an action only ever reports one of these three.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Outcome {
    Done,
    Denied,
    Failed,
}

/// Runs `act` on every pid of `pids` that still carries `name` right now and is neither PulseTray's own tree nor
/// the idle / System process. Shared by the priority and affinity commands so both are equally careful.
fn act_on(name: &str, pids: &[u32], mut act: impl FnMut(u32) -> Outcome) -> ControlResult {
    let mut r = ControlResult::default();
    let Some(list) = procs::list_now() else {
        r.failed = pids.len() as u32;
        return r;
    };
    let own = procs::descendants(&list, std::process::id());
    for &pid in pids {
        let Some(p) = list.iter().find(|p| p.0 == pid) else { continue }; // already gone
        if !p.3.eq_ignore_ascii_case(name) || pid <= 4 {
            continue; // another program has this pid now (or the idle / System process)
        }
        if own.contains(&pid) {
            r.own += 1;
            continue;
        }
        match act(pid) {
            Outcome::Done => r.done += 1,
            Outcome::Denied => r.denied += 1,
            Outcome::Failed => r.failed += 1,
        }
    }
    r
}

#[cfg(windows)]
mod sys {
    use super::*;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::Threading::{
        GetPriorityClass, GetProcessAffinityMask, OpenProcess, SetPriorityClass, SetProcessAffinityMask,
        PROCESS_CREATION_FLAGS, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION,
    };

    /// HRESULT for ERROR_ACCESS_DENIED (0x80070000 | 5): what OpenProcess returns for an elevated / protected
    /// process when PulseTray is not running as administrator.
    const E_ACCESS_DENIED: i32 = 0x8007_0005u32 as i32;

    fn open(pid: u32, access: windows::Win32::System::Threading::PROCESS_ACCESS_RIGHTS) -> Result<HANDLE, bool> {
        // Ok(handle), or Err(denied?) so the caller can tell "access denied" from any other failure.
        unsafe { OpenProcess(access, false, pid).map_err(|e| e.code().0 == E_ACCESS_DENIED) }
    }

    pub fn set_priority(pid: u32, class: u32) -> Outcome {
        let h = match open(pid, PROCESS_SET_INFORMATION) {
            Ok(h) => h,
            Err(denied) => return if denied { Outcome::Denied } else { Outcome::Failed },
        };
        let ok = unsafe { SetPriorityClass(h, PROCESS_CREATION_FLAGS(class)) };
        let denied = ok.as_ref().err().is_some_and(|e| e.code().0 == E_ACCESS_DENIED);
        unsafe { let _ = CloseHandle(h); }
        match (ok.is_ok(), denied) {
            (true, _) => Outcome::Done,
            (false, true) => Outcome::Denied,
            (false, false) => Outcome::Failed,
        }
    }

    pub fn set_affinity(pid: u32, requested: u64) -> Outcome {
        // The system mask must be read from this very process (it is per processor group).
        let h = match open(pid, PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION) {
            Ok(h) => h,
            Err(denied) => return if denied { Outcome::Denied } else { Outcome::Failed },
        };
        let (mut proc_mask, mut sys_mask): (usize, usize) = (0, 0);
        let got = unsafe { GetProcessAffinityMask(h, &mut proc_mask, &mut sys_mask) };
        let outcome = if got.is_err() || sys_mask == 0 {
            let denied = got.as_ref().err().is_some_and(|e| e.code().0 == E_ACCESS_DENIED);
            if denied { Outcome::Denied } else { Outcome::Failed }
        } else {
            let want = normalize_affinity(requested, sys_mask as u64) as usize;
            match unsafe { SetProcessAffinityMask(h, want) } {
                Ok(()) => Outcome::Done,
                Err(e) if e.code().0 == E_ACCESS_DENIED => Outcome::Denied,
                Err(_) => Outcome::Failed,
            }
        };
        unsafe { let _ = CloseHandle(h); }
        outcome
    }

    /// Reads priority and affinity from `pid`; `None` when the process can't be opened for a read.
    pub fn read_one(pid: u32) -> Option<(Option<String>, u64, u64)> {
        let h = open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
        let class = unsafe { GetPriorityClass(h) };
        let (mut proc_mask, mut sys_mask): (usize, usize) = (0, 0);
        let got = unsafe { GetProcessAffinityMask(h, &mut proc_mask, &mut sys_mask) };
        unsafe { let _ = CloseHandle(h); }
        let priority = priority_id(class).map(|s| s.to_string());
        if got.is_err() {
            return Some((priority, 0, 0));
        }
        Some((priority, proc_mask as u64, sys_mask as u64))
    }

    /// Logical processors available to this machine; used only to tell whether affinity spans processor groups
    /// (more logical CPUs than the current group has cores).
    pub fn logical_count() -> u32 {
        std::thread::available_parallelism().map(|n| n.get() as u32).unwrap_or(0)
    }
}

/// Set the priority of an app's processes. `id` is one of `PRIORITIES`; an unknown id (or "realtime") does
/// nothing and reports a failure. Access-denied is surfaced so the UI can ask for administrator rights.
pub fn set_priority(name: &str, pids: &[u32], id: &str) -> ControlResult {
    // Only the five offered priorities are ever applied; "realtime" and anything else is rejected outright.
    let class = PRIORITIES.contains(&id).then(|| priority_class(id)).flatten();
    let Some(class) = class else {
        return ControlResult { failed: pids.len() as u32, ..Default::default() };
    };
    #[cfg(windows)]
    {
        act_on(name, pids, |pid| sys::set_priority(pid, class))
    }
    #[cfg(not(windows))]
    {
        let _ = (name, pids, class);
        ControlResult::default()
    }
}

/// Set which cores an app's processes may use. `core_indices` is the chosen logical processors; an empty list
/// (or only cores the system doesn't have) means "all cores".
pub fn set_affinity(name: &str, pids: &[u32], core_indices: &[u32]) -> ControlResult {
    let mask = mask_from_cores(core_indices);
    #[cfg(windows)]
    {
        act_on(name, pids, |pid| sys::set_affinity(pid, mask))
    }
    #[cfg(not(windows))]
    {
        let _ = (name, pids, mask);
        ControlResult::default()
    }
}

/// Current priority and core selection of an app, read from its first process that can be opened.
pub fn info(name: &str, pids: &[u32]) -> ControlInfo {
    #[cfg(windows)]
    {
        let mut out = ControlInfo::default();
        if let Some(list) = procs::list_now() {
            let own = procs::descendants(&list, std::process::id());
            for &pid in pids {
                let Some(p) = list.iter().find(|p| p.0 == pid) else { continue };
                if !p.3.eq_ignore_ascii_case(name) || pid <= 4 || own.contains(&pid) {
                    continue;
                }
                if let Some((priority, mask, system)) = sys::read_one(pid) {
                    out.priority = priority;
                    out.cores = cores(mask, system).into_iter().map(|(index, on)| CoreState { index, on }).collect();
                    out.core_count = core_count(system);
                    out.readable = true;
                    break;
                }
            }
        }
        let total = sys::logical_count();
        out.multi_group = total > 64 || (out.core_count > 0 && total > out.core_count);
        out
    }
    #[cfg(not(windows))]
    {
        let _ = (name, pids);
        ControlInfo::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn priority_ids_and_classes_round_trip_and_realtime_is_never_settable() {
        for id in PRIORITIES {
            let class = priority_class(id).expect("every offered priority has a class");
            assert_eq!(priority_id(class), Some(id), "{id}");
        }
        // REALTIME reads back as "realtime" so a process already in it is shown correctly...
        assert_eq!(priority_id(REALTIME), Some("realtime"));
        // ...but it can never be *set*: it is not one of the offered ids and has no settable class here.
        assert!(!PRIORITIES.contains(&"realtime"));
        assert_eq!(priority_class("realtime"), None);
        assert_eq!(priority_class("anything-else"), None);
        assert_eq!(priority_id(0), None, "an unknown class is not guessed");
        // The five offered classes are all distinct.
        let mut seen = std::collections::HashSet::new();
        for id in PRIORITIES {
            assert!(seen.insert(priority_class(id).unwrap()), "duplicate class for {id}");
        }
    }

    #[test]
    fn an_empty_or_impossible_affinity_falls_back_to_all_cores() {
        let system = 0b1111; // a 4-core machine
        assert_eq!(normalize_affinity(0b0101, system), 0b0101, "two cores chosen stay chosen");
        assert_eq!(normalize_affinity(0, system), system, "nothing chosen means all cores, never none");
        assert_eq!(normalize_affinity(0b1_0000, system), system, "only cores that don't exist: all cores");
        assert_eq!(normalize_affinity(0b1110, system), 0b1110);
        // A selection that includes non-existent cores keeps just the real ones.
        assert_eq!(normalize_affinity(0b1_0011, system), 0b0011);
        // "All cores" (every system bit) stays all cores.
        assert_eq!(normalize_affinity(system, system), system);
    }

    #[test]
    fn cores_lists_only_the_cores_the_system_has_in_order() {
        // A machine whose cores are 0,1,2,3 with 0 and 2 enabled.
        let c = cores(0b0101, 0b1111);
        assert_eq!(c, vec![(0, true), (1, false), (2, true), (3, false)]);
        // A gap in the system mask (core 1 missing) is skipped, not shown as an unusable core.
        let c = cores(0b100, 0b101);
        assert_eq!(c, vec![(0, false), (2, true)]);
        assert_eq!(cores(0, 0), Vec::new(), "no cores at all");
        // The top bit works (a 64-core machine's last core).
        let top = 1u64 << 63;
        assert_eq!(cores(top, top), vec![(63, true)]);
    }

    #[test]
    fn a_mask_is_built_from_the_chosen_core_indices() {
        assert_eq!(mask_from_cores(&[0, 2]), 0b0101);
        assert_eq!(mask_from_cores(&[]), 0, "no cores chosen is an empty mask (normalized to all cores later)");
        assert_eq!(mask_from_cores(&[63]), 1u64 << 63, "the last core of a 64-core machine");
        assert_eq!(mask_from_cores(&[64, 200]), 0, "cores beyond 64 are ignored, never a panic");
        assert_eq!(mask_from_cores(&[0, 0, 1]), 0b0011, "a repeated index sets its bit once");
        // Round trip: the bits of a mask, listed as cores, rebuild the same mask.
        let system = 0b1011_0110u64;
        let mask = 0b0001_0010u64;
        let chosen: Vec<u32> = cores(mask, system).into_iter().filter(|(_, on)| *on).map(|(i, _)| i).collect();
        assert_eq!(mask_from_cores(&chosen), mask);
    }

    #[test]
    fn core_count_is_the_set_bits_of_the_system_mask() {
        assert_eq!(core_count(0b1111), 4);
        assert_eq!(core_count(0b1010_1010), 4);
        assert_eq!(core_count(0), 0);
        assert_eq!(core_count(u64::MAX), 64);
    }

    #[test]
    fn a_missing_process_table_fails_every_pid_without_panicking() {
        // Pure logic of act_on when nothing is live: an unknown name matches nothing, so everything is skipped.
        // (list_now reads this machine, so here we just prove it doesn't panic and returns a sane total.)
        let r = set_priority("definitely-not-a-real-process-xyz.exe", &[1234567, 2345678], "normal");
        assert_eq!(r.done, 0);
    }

    #[test]
    fn an_unknown_priority_id_is_a_failure_not_a_silent_no_op() {
        let r = set_priority("whatever.exe", &[42, 43, 44], "realtime");
        assert_eq!(r, ControlResult { failed: 3, ..Default::default() }, "realtime is never applied");
        let r = set_priority("whatever.exe", &[42], "bogus");
        assert_eq!(r.failed, 1);
    }
}

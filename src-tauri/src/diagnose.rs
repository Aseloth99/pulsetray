//! "Why is it slow?": measures the PC for a few seconds and says what holds it back, from what was measured only.
//!
//! Two parts: `measure` takes the readings (the app's own sampler in its command line form, a few extra counters, and
//! what Windows says about power and pending restarts); `judge` turns them into findings, without touching the PC, so
//! every rule is tested on made-up readings. A finding names its kind (`id`), how bad it is (`level`), its numbers and
//! the apps behind it; the wording is the reader's job (i18n.ts in the popup, the field names on the command line).
//!
//! The rules prefer silence: a busy part that does not slow anything down (a GPU a game uses fully, a fast drive that is
//! busy but answers at once) is a note at most, and with nothing wrong the list is empty.

use crate::hardware::Hardware;
use crate::metrics::{Features, Metrics, ProcInfo, Sampler};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// How bad a finding is: the reason ("bad"), a likely one ("warn"), or good to know ("info").
pub const BAD: &str = "bad";
pub const WARN: &str = "warn";
pub const INFO: &str = "info";

const GB: f64 = (1u64 << 30) as f64;

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AppShare {
    pub name: String,
    pub pids: Vec<u32>,
    /// Its part of the finding: CPU / GPU %, bytes of memory, or disk bytes per second.
    pub value: f64,
    /// Part of Windows with a known job ("defender", "update", ...), see `job_of`.
    pub job: Option<&'static str>,
    /// It (or the program that started it) has a window on the desktop.
    pub window: bool,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub id: &'static str,
    pub level: &'static str,
    /// The measured number and what it is measured against; which ones depends on `id` (see `judge`).
    pub value: f64,
    pub of: f64,
    /// What it is about: a drive letter, a disk or a GPU by name.
    pub what: String,
    pub apps: Vec<AppShare>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    /// How long was measured.
    pub seconds: f64,
    pub ts_ms: u64,
    /// Worst first.
    pub findings: Vec<Finding>,
    /// The averages the verdict rests on, for the "measured" line.
    pub cpu: f64,
    pub mem_used_pct: f64,
    pub disk: f64,
    pub gpu: Option<f64>,
}

#[derive(Clone, Debug, Default)]
pub struct AppFact {
    pub name: String,
    pub pids: Vec<u32>,
    pub cpu: f64,
    pub mem: f64,
    pub disk: f64,
    pub gpu: f64,
    pub window: bool,
}

#[derive(Clone, Debug, Default)]
pub struct DiskFact {
    pub letters: String,
    pub active: f64,
    /// How long one read or write took on average (ms); None: no counter, or nothing was read or written.
    pub latency_ms: Option<f64>,
    pub hdd: bool,
}

#[derive(Clone, Debug, Default)]
pub struct GpuFact {
    pub name: String,
    pub usage: f64,
    pub vram_used: f64,
    pub vram_total: f64,
}

/// Averages over the measured time (unless a field says otherwise).
#[derive(Clone, Debug, Default)]
pub struct Facts {
    pub seconds: f64,
    pub cores: usize,
    pub cpu: f64,
    /// Time spent on device interrupts and their deferred work (%): a few percent at most on a healthy PC.
    pub interrupts: Option<f64>,
    pub cpu_temp: Option<f64>,
    /// A limiter said "heat" (cpulimit.rs).
    pub cpu_thermal: bool,
    /// Windows' "% Performance Limit", when it is under 100.
    pub cpu_limit_pct: Option<f64>,
    pub mem_total: f64,
    pub mem_available: f64,
    pub commit_used: f64,
    pub commit_limit: f64,
    /// Pages read back from disk per second.
    pub pages_in: Option<f64>,
    pub disks: Vec<DiskFact>,
    /// The Windows drive: letter, size, free bytes.
    pub system_drive: Option<(String, f64, f64)>,
    /// Drives whose health verdict is not good: model, verdict ("warn" / "bad").
    pub health: Vec<(String, &'static str)>,
    pub gpus: Vec<GpuFact>,
    pub apps: Vec<AppFact>,
    pub battery_saver: bool,
    pub power_saver_plan: bool,
    pub uptime_days: f64,
    pub restart_pending: bool,
}

/// What a well-known program is there for. Only parts of Windows (and sync tools) people wonder about.
pub fn job_of(name: &str) -> Option<&'static str> {
    let n = name.to_ascii_lowercase();
    let n = n.trim_end_matches(".exe");
    Some(match n {
        "msmpeng" | "mpdefendercoreservice" | "mssense" | "nissrv" | "mpcmdrun" => "defender",
        "tiworker" | "trustedinstaller" | "mousocoreworker" | "wuauclt" | "wuaucltcore" | "dismhost" => "update",
        "searchindexer" | "searchprotocolhost" | "searchfilterhost" => "indexing",
        "compattelrunner" => "compat",
        "vmmem" | "vmmemwsl" | "vmwp" => "vm",
        "system" => "kernel",
        "memory compression" | "memcompression" => "compression",
        "dwm" => "desktop",
        "wmiprvse" => "wmi",
        "defrag" | "dfrgui" => "optimize",
        "onedrive" | "dropbox" | "googledrivefs" => "sync",
        "svchost" | "services" => "service",
        _ => return None,
    })
}

fn share(a: &AppFact, value: f64) -> AppShare {
    AppShare { name: a.name.clone(), pids: a.pids.clone(), value, job: job_of(&a.name), window: a.window }
}

/// The (at most three) apps with the most of `of`, those with at least `least`.
fn top(apps: &[AppFact], of: fn(&AppFact) -> f64, least: f64) -> Vec<AppShare> {
    let mut list: Vec<&AppFact> = apps.iter().filter(|a| of(a) >= least).collect();
    list.sort_by(|a, b| of(b).total_cmp(&of(a)));
    list.into_iter().take(3).map(|a| share(a, of(a))).collect()
}

/// The findings, worst first (within a level in the order the rules are written: what slows most first).
pub fn judge(f: &Facts) -> Vec<Finding> {
    let mut out: Vec<Finding> = Vec::new();
    let mut add = |id, level, value: f64, of: f64, what: &str, apps: Vec<AppShare>| {
        out.push(Finding { id, level, value, of, what: what.to_string(), apps });
    };

    // --- memory: hardly any left. Reading pages back from disk all the time makes it the reason.
    if f.mem_total > 0.0 {
        let left = f.mem_available / f.mem_total * 100.0;
        let paging = f.pages_in.is_some_and(|p| p >= 1000.0);
        // the share alone says little on a big PC: 12 GB left of 64 is plenty, however busy the drive is reading
        let tight = (left < 5.0 && f.mem_available < 3.0 * GB) || f.mem_available < 0.5 * GB;
        if tight || (left < 10.0 && f.mem_available < 4.0 * GB) || (left < 20.0 && f.mem_available < 6.5 * GB && paging) {
            let level = if tight || paging { BAD } else { WARN };
            // value: left (bytes), of: installed
            add("memory", level, f.mem_available, f.mem_total, if paging { "paging" } else { "" }, top(&f.apps, |a| a.mem, 0.3 * GB));
        }
        if f.commit_limit > 0.0 && f.commit_used >= f.commit_limit * 0.9 {
            add("commit", if f.commit_used >= f.commit_limit * 0.97 { BAD } else { WARN }, f.commit_used, f.commit_limit, "", vec![]);
        }
    }

    // --- processor
    let full = f.cpu >= 70.0;
    if full {
        add("cpu", if f.cpu >= 90.0 { BAD } else { WARN }, f.cpu, 100.0, "", top(&f.apps, |a| a.cpu, 3.0));
    }
    if f.cpu_thermal || f.cpu_temp.is_some_and(|t| t >= 95.0) {
        // value: °C (0: not known)
        add("heat", if f.cpu_thermal { BAD } else { WARN }, f.cpu_temp.unwrap_or(0.0), 0.0, "", vec![]);
    }
    if let Some(pct) = f.cpu_limit_pct.filter(|p| *p < 95.0 && !f.cpu_thermal) {
        add("limited", if pct < 80.0 { WARN } else { INFO }, pct, 100.0, "", vec![]);
    }
    if let Some(i) = f.interrupts.filter(|i| *i >= 8.0) {
        add("interrupts", if i >= 20.0 { BAD } else { WARN }, i, 100.0, "", vec![]);
    }

    // --- drives: busy all the time and slow to answer
    for d in &f.disks {
        if d.active < 80.0 {
            continue;
        }
        let slow = d.latency_ms.is_some_and(|l| l >= 40.0);
        let level = if d.active >= 90.0 && (d.hdd || slow) { BAD } else { WARN };
        // value: active %, of: ms per request (0: not known)
        add("disk", level, d.active, d.latency_ms.unwrap_or(0.0), &d.letters, top(&f.apps, |a| a.disk, 1e6));
    }
    if let Some((letter, total, free)) = &f.system_drive {
        let pct = if *total > 0.0 { free / total * 100.0 } else { 100.0 };
        if *free < 5.0 * GB || (pct < 10.0 && *free < 20.0 * GB) {
            add("space", if *free < 5.0 * GB { BAD } else { WARN }, *free, *total, letter, vec![]);
        }
        if f.disks.iter().any(|d| d.hdd && d.letters.split_whitespace().any(|l| l.eq_ignore_ascii_case(letter))) {
            add("hdd", WARN, 0.0, 0.0, letter, vec![]);
        }
    }
    for (model, verdict) in &f.health {
        add("health", if *verdict == "bad" { BAD } else { WARN }, 0.0, 0.0, model, vec![]);
    }

    // --- graphics
    for g in &f.gpus {
        if g.vram_total >= GB && g.vram_used >= g.vram_total * 0.95 {
            add("vram", WARN, g.vram_used, g.vram_total, &g.name, top(&f.apps, |a| a.gpu, 5.0));
        } else if g.usage >= 95.0 {
            add("gpu", INFO, g.usage, 100.0, &g.name, top(&f.apps, |a| a.gpu, 5.0));
        }
    }

    // --- power settings that slow the PC on purpose
    if f.battery_saver {
        add("saver", WARN, 0.0, 0.0, "", vec![]);
    }
    if f.power_saver_plan {
        add("plan", WARN, 0.0, 0.0, "", vec![]);
    }

    // --- one app at work although the processor as a whole is not full: a core or more without a window (something that
    // got stuck, or a job in the background), or a quarter of the processor
    if !full && f.cores > 0 {
        let cores = |a: &AppFact| a.cpu * f.cores as f64 / 100.0;
        let mut busy: Vec<&AppFact> =
            f.apps.iter().filter(|a| a.cpu >= 25.0 || (!a.window && cores(a) >= 0.9)).collect();
        busy.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
        for a in busy.into_iter().take(2) {
            let level = if !a.window && job_of(&a.name).is_none() && (cores(a) >= 2.0 || a.cpu >= 25.0) { WARN } else { INFO };
            // value: cores' worth of work, of: how many there are
            add("app", level, cores(a), f.cores as f64, "", vec![share(a, a.cpu)]);
        }
    }

    // --- good to know
    if f.restart_pending {
        add("restart", INFO, 0.0, 0.0, "", vec![]);
    }
    if f.uptime_days >= 14.0 {
        add("uptime", INFO, f.uptime_days.floor(), 0.0, "", vec![]);
    }

    let rank = |l: &str| match l {
        BAD => 0,
        WARN => 1,
        _ => 2,
    };
    out.sort_by_key(|x| rank(x.level)); // stable: keeps the order above within a level
    out
}

// ------------------------------------------------------------------------------------------------- measuring

/// Sums per app over the samples.
#[derive(Default)]
struct Sum {
    pids: Vec<u32>,
    cpu: f64,
    mem: f64,
    disk: f64,
    gpu: f64,
}

/// Averages per app: the lists of a sample hold every app (`Sampler::for_cli`), so an app missing from a sample used
/// nothing in it. Memory is the last reading (it does not average with the time before the app started).
fn average_apps(samples: &[Metrics], windows: &dyn Fn(&[u32]) -> bool) -> Vec<AppFact> {
    let n = samples.len().max(1) as f64;
    let mut sums: HashMap<String, Sum> = HashMap::new();
    for (i, m) in samples.iter().enumerate() {
        let last = i + 1 == samples.len();
        let mut seen: HashSet<&str> = HashSet::new();
        for p in m.top_cpu.iter().chain(&m.top_mem).chain(&m.top_disk).chain(&m.top_gpu) {
            if !seen.insert(&p.name) {
                continue;
            }
            let ProcInfo { name, cpu, mem, disk, gpu, pids, .. } = p;
            let s = sums.entry(name.clone()).or_default();
            s.cpu += *cpu as f64;
            s.disk += *disk;
            s.gpu += *gpu as f64;
            if last {
                s.mem = *mem as f64;
                s.pids = pids.clone();
            }
        }
    }
    sums.into_iter()
        .filter(|(_, s)| !s.pids.is_empty()) // gone by the end: nothing the user could still act on
        .map(|(name, s)| AppFact {
            window: windows(&s.pids),
            name,
            pids: s.pids,
            cpu: s.cpu / n,
            mem: s.mem,
            disk: s.disk / n,
            gpu: s.gpu / n,
        })
        .collect()
}

fn mean(values: impl Iterator<Item = f64>) -> Option<f64> {
    let (mut n, mut sum) = (0u32, 0.0);
    for v in values.filter(|v| v.is_finite()) {
        n += 1;
        sum += v;
    }
    (n > 0).then(|| sum / n as f64)
}

/// What the extra counters gave, one entry per sample.
#[derive(Default)]
struct Extra {
    pages_in: Vec<f64>,
    interrupts: Vec<f64>,
    /// Disk number -> ms per request, samples with requests only.
    latency: HashMap<u32, Vec<f64>>,
}

/// The facts from the samples; everything asked of Windows directly comes in ready-made.
fn facts(samples: &[Metrics], extra: &Extra, hw: Option<&Hardware>, seconds: f64, system: &str, windows: &dyn Fn(&[u32]) -> bool) -> Facts {
    let Some(last) = samples.last() else { return Facts::default() };
    let avg = |of: &dyn Fn(&Metrics) -> f64| mean(samples.iter().map(of)).unwrap_or(0.0);
    let media = |index: u32| hw.and_then(|h| h.drives.iter().find(|d| d.index == Some(index))).map(|d| d.media.as_str()).unwrap_or("");
    let model = |index: u32| {
        hw.and_then(|h| h.drives.iter().find(|d| d.index == Some(index))).map(|d| d.model.clone()).filter(|m| !m.is_empty()).unwrap_or_else(|| format!("Disk {index}"))
    };
    Facts {
        seconds,
        cores: last.cpu_cores,
        cpu: avg(&|m| m.cpu_usage as f64),
        interrupts: mean(extra.interrupts.iter().copied()),
        cpu_temp: mean(samples.iter().filter_map(|m| m.cpu_temp_c).map(f64::from)),
        // most of the time, not one short peak
        cpu_thermal: samples.iter().filter(|m| m.cpu_limit_reasons.as_ref().is_some_and(|r| r.contains(&"thermal"))).count() * 2 > samples.len(),
        cpu_limit_pct: mean(samples.iter().filter_map(|m| m.cpu_limit.as_ref()).filter(|l| !l.reasons.is_empty()).map(|l| l.pct as f64)),
        mem_total: last.mem_total as f64,
        mem_available: avg(&|m| m.mem_available as f64),
        commit_used: last.commit_used as f64,
        commit_limit: last.commit_limit as f64,
        pages_in: mean(extra.pages_in.iter().copied()),
        disks: last
            .phys_disks
            .iter()
            .map(|d| DiskFact {
                letters: if d.letters.is_empty() { model(d.index) } else { d.letters.clone() },
                active: mean(samples.iter().filter_map(|m| m.phys_disks.iter().find(|x| x.index == d.index)).map(|x| x.active as f64)).unwrap_or(0.0),
                latency_ms: extra.latency.get(&d.index).and_then(|l| mean(l.iter().copied())),
                hdd: media(d.index) == "HDD",
            })
            .collect(),
        system_drive: last
            .disks
            .iter()
            .find(|d| d.mount.trim_end_matches(['\\', '/']).eq_ignore_ascii_case(system))
            .map(|d| (system.to_string(), d.total as f64, d.total.saturating_sub(d.used) as f64)),
        health: last
            .disk_health
            .iter()
            .filter_map(|h| {
                // wear and errors only (as in the alerts): heat passes
                let v = crate::diskhealth::verdict(&crate::diskhealth::DiskHealth { temp_c: None, ..h.clone() });
                matches!(v, "warn" | "bad").then(|| (model(h.index), v))
            })
            .collect(),
        gpus: last
            .gpus
            .iter()
            .map(|g| GpuFact {
                name: g.name.clone(),
                usage: mean(samples.iter().filter_map(|m| m.gpus.iter().find(|x| x.luid == g.luid)).map(|x| x.usage as f64)).unwrap_or(0.0),
                vram_used: g.vram_used as f64,
                vram_total: g.vram_total as f64,
            })
            .collect(),
        apps: average_apps(samples, windows),
        battery_saver: false,
        power_saver_plan: false,
        uptime_days: last.uptime_secs as f64 / 86400.0,
        restart_pending: false,
    }
}

/// Measures for about `seconds` (one reading per second) and judges. `keep_on` is asked between the readings; when it
/// says no, the result is None.
pub fn run(seconds: u32, hw: impl FnOnce() -> Option<Hardware>, mut keep_on: impl FnMut(Duration) -> bool) -> Option<Report> {
    let features = Features { processes: true, gpu: true, battery: true, alerts: true, ..Features::default() };
    let mut sampler = Sampler::for_cli();
    let counters = win::Counters::open();
    sampler.sample(true, features); // the baseline the first rates are measured from
    let started = Instant::now();
    let (mut samples, mut extra) = (Vec::new(), Extra::default());
    for i in 1..=seconds.max(1) {
        let next = started + Duration::from_secs(i as u64);
        if !keep_on(next.saturating_duration_since(Instant::now())) {
            return None;
        }
        samples.push(sampler.sample(true, features));
        if let Some(c) = &counters {
            c.read(&mut extra);
        }
    }
    let measured = started.elapsed().as_secs_f64();
    let shown = win::windowed_pids();
    let list = crate::procs::list_now().unwrap_or_default();
    let has_window = |pids: &[u32]| with_window(pids, &shown, &list);
    let mut f = facts(&samples, &extra, hw().as_ref(), measured, &win::system_drive(), &has_window);
    (f.battery_saver, f.power_saver_plan, f.restart_pending) = (win::battery_saver(), win::power_saver_plan(), win::restart_pending());
    Some(Report {
        seconds: f.seconds,
        ts_ms: samples.last().map_or(0, |m| m.ts_ms),
        cpu: f.cpu,
        mem_used_pct: if f.mem_total > 0.0 { (1.0 - f.mem_available / f.mem_total) * 100.0 } else { 0.0 },
        disk: f.disks.iter().map(|d| d.active).fold(0.0, f64::max),
        gpu: f.gpus.iter().map(|g| g.usage).reduce(f64::max),
        findings: judge(&f),
    })
}

/// Do these processes (or the program that started them) have a window right now?
pub fn has_window(pids: &[u32]) -> bool {
    with_window(pids, &win::windowed_pids(), &crate::procs::list_now().unwrap_or_default())
}

/// Whether one of the processes, or a program further up that started it, has a window: a compiler started from a
/// terminal belongs to the terminal's window. The shell and the system's own starters don't count as parents.
fn with_window(pids: &[u32], shown: &HashSet<u32>, list: &[(u32, u32, i64, String)]) -> bool {
    let by_pid: HashMap<u32, &(u32, u32, i64, String)> = list.iter().map(|p| (p.0, p)).collect();
    pids.iter().any(|&start| {
        let mut pid = start;
        for step in 0..12 {
            let Some(p) = by_pid.get(&pid) else { return shown.contains(&pid) };
            let name = p.3.to_ascii_lowercase();
            if step > 0 && matches!(name.as_str(), "explorer.exe" | "services.exe" | "svchost.exe" | "winlogon.exe" | "userinit.exe" | "wininit.exe" | "sihost.exe" | "taskeng.exe") {
                return false;
            }
            if shown.contains(&pid) {
                return true;
            }
            // a parent that started later is a reused pid, not the parent
            match by_pid.get(&p.1) {
                Some(parent) if parent.2 <= p.2 && p.1 != pid => pid = p.1,
                _ => return false,
            }
        }
        false
    })
}

#[cfg(windows)]
mod win {
    use super::Extra;
    use std::collections::HashSet;
    use windows::core::{w, BOOL, PCWSTR};
    use windows::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows::Win32::System::Performance::{
        PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterValue, PdhOpenQueryW,
        PDH_FMT_COUNTERVALUE, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumChildWindows, EnumWindows, GetWindowLongW, GetWindowRect, GetWindowTextLengthW, GetWindowThreadProcessId,
        IsWindowVisible, GWL_EXSTYLE, WS_EX_TOOLWINDOW,
    };

    /// Counters only this measurement needs, on a query of their own.
    pub struct Counters {
        query: PDH_HQUERY,
        pages_in: Option<PDH_HCOUNTER>,
        interrupt: Option<PDH_HCOUNTER>,
        dpc: Option<PDH_HCOUNTER>,
        latency: Option<PDH_HCOUNTER>,
        transfers: Option<PDH_HCOUNTER>,
    }

    impl Counters {
        pub fn open() -> Option<Self> {
            unsafe {
                let mut query = PDH_HQUERY::default();
                if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
                    return None;
                }
                let add = |path: PCWSTR| {
                    let mut c = PDH_HCOUNTER::default();
                    (PdhAddEnglishCounterW(query, path, 0, &mut c) == 0).then_some(c)
                };
                let c = Self {
                    query,
                    pages_in: add(w!("\\Memory\\Pages Input/sec")),
                    interrupt: add(w!("\\Processor Information(_Total)\\% Interrupt Time")),
                    dpc: add(w!("\\Processor Information(_Total)\\% DPC Time")),
                    latency: add(w!("\\PhysicalDisk(*)\\Avg. Disk sec/Transfer")),
                    transfers: add(w!("\\PhysicalDisk(*)\\Disk Transfers/sec")),
                };
                PdhCollectQueryData(query);
                Some(c)
            }
        }

        fn value(c: Option<PDH_HCOUNTER>) -> Option<f64> {
            let mut v = PDH_FMT_COUNTERVALUE::default();
            unsafe {
                (PdhGetFormattedCounterValue(c?, PDH_FMT_DOUBLE, None, &mut v) == 0 && v.CStatus <= 1).then(|| v.Anonymous.doubleValue)
            }
        }

        pub(super) fn read(&self, out: &mut Extra) {
            unsafe { PdhCollectQueryData(self.query) };
            out.pages_in.extend(Self::value(self.pages_in));
            if let (Some(i), Some(d)) = (Self::value(self.interrupt), Self::value(self.dpc)) {
                out.interrupts.push(i + d);
            }
            let (Some(latency), Some(transfers)) = (self.latency, self.transfers) else { return };
            let (latency, transfers) = unsafe { (crate::pdh::read_array(latency), crate::pdh::read_array(transfers)) };
            for (name, secs) in latency {
                // "0 C:", "1 D: E:", "_Total"; a second with only a stray request says nothing about the drive
                let Some(index) = name.split(' ').next().and_then(|n| n.parse::<u32>().ok()) else { continue };
                if transfers.iter().any(|(n, v)| *n == name && *v >= 5.0) {
                    out.latency.entry(index).or_default().push(secs * 1000.0);
                }
            }
        }
    }

    impl Drop for Counters {
        fn drop(&mut self) {
            unsafe { PdhCloseQuery(self.query) };
        }
    }

    /// The processes with a window a person could see (minimized ones too), Store apps by their own process.
    pub fn windowed_pids() -> HashSet<u32> {
        unsafe extern "system" fn child(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let pids = unsafe { &mut *(lparam.0 as *mut HashSet<u32>) };
            let mut pid = 0u32;
            unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
            pids.insert(pid);
            BOOL(1)
        }
        unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> BOOL {
            unsafe {
                if !IsWindowVisible(hwnd).as_bool() || GetWindowTextLengthW(hwnd) == 0 {
                    return BOOL(1);
                }
                if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0 {
                    return BOOL(1);
                }
                let mut cloaked = 0u32;
                let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut _, 4);
                let mut r = RECT::default();
                if cloaked != 0 || GetWindowRect(hwnd, &mut r).is_err() || r.right - r.left < 2 || r.bottom - r.top < 2 {
                    return BOOL(1);
                }
                let _ = child(hwnd, lparam);
                // A Store app's frame belongs to ApplicationFrameHost, the app itself is a child window of it.
                let _ = EnumChildWindows(Some(hwnd), Some(child), lparam);
            }
            BOOL(1)
        }
        let mut pids: HashSet<u32> = HashSet::new();
        let _ = unsafe { EnumWindows(Some(visit), LPARAM(&mut pids as *mut _ as isize)) };
        pids
    }

    /// "C:"
    pub fn system_drive() -> String {
        std::env::var("SystemDrive").ok().filter(|d| d.len() == 2).unwrap_or_else(|| "C:".into())
    }

    pub fn battery_saver() -> bool {
        use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
        let mut s = SYSTEM_POWER_STATUS::default();
        unsafe { GetSystemPowerStatus(&mut s) }.is_ok() && s.SystemStatusFlag == 1
    }

    /// The active power plan is Windows' "Power saver".
    pub fn power_saver_plan() -> bool {
        use windows::core::GUID;
        use windows::Win32::Foundation::{LocalFree, HLOCAL};
        use windows::Win32::System::Power::PowerGetActiveScheme;
        const POWER_SAVER: GUID = GUID::from_u128(0xa1841308_3541_4fab_bc81_f71556f20b4a);
        let mut scheme: *mut GUID = std::ptr::null_mut();
        unsafe {
            if PowerGetActiveScheme(None, &mut scheme).0 != 0 || scheme.is_null() {
                return false;
            }
            let on = *scheme == POWER_SAVER;
            let _ = LocalFree(Some(HLOCAL(scheme.cast())));
            on
        }
    }

    /// Windows Update waits for a restart.
    pub fn restart_pending() -> bool {
        use windows::Win32::System::Registry::{RegCloseKey, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ};
        let mut key = HKEY::default();
        unsafe {
            let path = w!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\WindowsUpdate\\Auto Update\\RebootRequired");
            if RegOpenKeyExW(HKEY_LOCAL_MACHINE, path, None, KEY_READ, &mut key).0 != 0 {
                return false;
            }
            let _ = RegCloseKey(key);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn healthy() -> Facts {
        Facts {
            seconds: 5.0,
            cores: 12,
            cpu: 12.0,
            interrupts: Some(0.4),
            cpu_temp: Some(55.0),
            mem_total: 32.0 * GB,
            mem_available: 18.0 * GB,
            commit_used: 20.0 * GB,
            commit_limit: 48.0 * GB,
            pages_in: Some(30.0),
            disks: vec![DiskFact { letters: "C:".into(), active: 3.0, latency_ms: Some(0.3), hdd: false }],
            system_drive: Some(("C:".into(), 930.0 * GB, 300.0 * GB)),
            gpus: vec![GpuFact { name: "RTX".into(), usage: 10.0, vram_used: 2.0 * GB, vram_total: 12.0 * GB }],
            apps: vec![app("chrome.exe", 4.0, true)],
            uptime_days: 1.0,
            ..Facts::default()
        }
    }

    fn app(name: &str, cpu: f64, window: bool) -> AppFact {
        AppFact { name: name.into(), pids: vec![7], cpu, mem: 0.5 * GB, disk: 0.0, gpu: 0.0, window }
    }

    fn ids(f: &Facts) -> Vec<(&'static str, &'static str)> {
        judge(f).iter().map(|x| (x.id, x.level)).collect()
    }

    #[test]
    fn a_healthy_pc_has_no_findings_and_no_readings_make_none() {
        assert!(ids(&healthy()).is_empty());
        assert!(ids(&Facts::default()).is_empty());
    }

    #[test]
    fn a_hidden_app_that_got_stuck_is_named() {
        // Lumina, December 2026: four cores at work without a window, the processor as a whole at 35 %.
        let mut f = healthy();
        f.cpu = 35.0;
        f.apps.push(app("Lumina.exe", 33.0, false));
        let found = judge(&f);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].id, found[0].level), ("app", WARN));
        assert!((found[0].value - 3.96).abs() < 0.01 && found[0].of == 12.0);
        assert_eq!((found[0].apps[0].name.as_str(), found[0].apps[0].window), ("Lumina.exe", false));

        // one core in the background is a note; the same with a window open is nobody's business
        f.apps[1] = app("backup.exe", 8.0, false);
        assert_eq!(ids(&f), [("app", INFO)]);
        f.apps[1] = app("render.exe", 8.0, true);
        assert!(ids(&f).is_empty());
        // Windows' own work is a note even when it is much
        f.apps[1] = app("MsMpEng.exe", 30.0, false);
        let found = judge(&f);
        assert_eq!((found[0].level, found[0].apps[0].job), (INFO, Some("defender")));
    }

    #[test]
    fn a_full_processor_names_the_apps_once() {
        let mut f = healthy();
        f.cpu = 96.0;
        f.apps = vec![app("a.exe", 50.0, false), app("b.exe", 30.0, true), app("c.exe", 10.0, true), app("d.exe", 5.0, true), app("e.exe", 1.0, true)];
        let found = judge(&f);
        assert_eq!(found.len(), 1, "the hidden app is not listed a second time");
        assert_eq!((found[0].id, found[0].level), ("cpu", BAD));
        assert_eq!(found[0].apps.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["a.exe", "b.exe", "c.exe"]);
        f.cpu = 75.0;
        assert_eq!(ids(&f), [("cpu", WARN)]);
    }

    #[test]
    fn memory_is_judged_by_what_is_left_and_by_reading_it_back_from_disk() {
        let mut f = healthy();
        f.mem_available = 3.0 * GB; // 9 %
        assert_eq!(ids(&f), [("memory", WARN)]);
        f.pages_in = Some(4000.0);
        assert_eq!(ids(&f), [("memory", BAD)]);
        assert_eq!(judge(&f)[0].what, "paging");
        f.mem_available = 6.0 * GB; // 19 %, but read back all the time
        assert_eq!(ids(&f), [("memory", BAD)]);
        f.mem_available = 12.0 * GB; // plenty: starting a program reads pages too
        assert!(ids(&f).is_empty());
        // a PC with 64 GB: 12 GB left is plenty, also while something reads a lot
        (f.mem_total, f.mem_available) = (64.0 * GB, 12.0 * GB);
        assert!(ids(&f).is_empty());
        f.mem_available = 5.0 * GB; // under a tenth, and read back all the time
        assert_eq!(ids(&f), [("memory", BAD)]);
        (f.mem_total, f.mem_available) = (32.0 * GB, 12.0 * GB);
        f.commit_used = 44.0 * GB;
        assert_eq!(ids(&f), [("commit", WARN)]);
        f.commit_used = 47.5 * GB;
        assert_eq!(ids(&f), [("commit", BAD)]);
    }

    #[test]
    fn a_busy_drive_is_the_reason_only_when_it_answers_slowly() {
        let mut f = healthy();
        f.disks[0].active = 98.0;
        assert_eq!(ids(&f), [("disk", WARN)]);
        f.disks[0].latency_ms = Some(120.0);
        assert_eq!(ids(&f), [("disk", BAD)]);
        f.disks[0] = DiskFact { letters: "C: D:".into(), active: 95.0, latency_ms: None, hdd: true };
        assert_eq!(ids(&f), [("disk", BAD), ("hdd", WARN)]);
        f.disks[0].letters = "E:".into();
        f.disks[0].active = 5.0;
        assert!(ids(&f).is_empty(), "a hard disk for data is fine");
    }

    #[test]
    fn space_health_heat_and_power_settings() {
        let mut f = healthy();
        f.system_drive = Some(("C:".into(), 930.0 * GB, 80.0 * GB)); // 9 % but plenty
        assert!(ids(&f).is_empty());
        f.system_drive = Some(("C:".into(), 238.0 * GB, 12.0 * GB));
        assert_eq!(ids(&f), [("space", WARN)]);
        f.system_drive = Some(("C:".into(), 238.0 * GB, 2.0 * GB));
        f.health = vec![("Samsung".into(), "warn")];
        f.cpu_thermal = true;
        f.cpu_limit_pct = Some(60.0); // the same heat: said once
        f.battery_saver = true;
        f.restart_pending = true;
        f.uptime_days = 20.4;
        assert_eq!(
            ids(&f),
            [("heat", BAD), ("space", BAD), ("health", WARN), ("saver", WARN), ("restart", INFO), ("uptime", INFO)]
        );
        let mut f = healthy();
        f.cpu_limit_pct = Some(45.0);
        f.power_saver_plan = true;
        f.interrupts = Some(12.0);
        assert_eq!(ids(&f), [("limited", WARN), ("interrupts", WARN), ("plan", WARN)]);
    }

    #[test]
    fn a_game_using_the_whole_card_is_no_problem_but_full_graphics_memory_is() {
        let mut f = healthy();
        f.gpus[0].usage = 99.0;
        assert_eq!(ids(&f), [("gpu", INFO)]);
        f.gpus[0].vram_used = 11.8 * GB;
        assert_eq!(ids(&f), [("vram", WARN)]);
        f.gpus[0] = GpuFact { name: "UHD".into(), usage: 3.0, vram_used: 0.12 * GB, vram_total: 0.125 * GB };
        assert!(ids(&f).is_empty(), "an integrated card's small reserve is always full");
    }

    #[test]
    fn a_window_of_the_program_that_started_it_counts() {
        let p = |pid, parent, t, name: &str| (pid, parent, t, name.to_string());
        let list = [
            p(4, 0, 0, "System"), p(10, 4, 1, "explorer.exe"), p(20, 10, 2, "WindowsTerminal.exe"), p(21, 20, 3, "pwsh.exe"),
            p(22, 21, 4, "rustc.exe"), p(30, 10, 5, "Lumina.exe"), p(40, 41, 6, "orphan.exe"), p(41, 20, 9, "reused.exe"),
        ];
        let shown = HashSet::from([10, 20, 41]);
        assert!(with_window(&[22], &shown, &list), "the terminal's window");
        assert!(!with_window(&[30], &shown, &list), "the desktop is not its window");
        assert!(with_window(&[30, 20], &shown, &list), "one of the group is enough");
        assert!(!with_window(&[40], &shown, &list), "the parent's pid was given to a newer process");
        assert!(with_window(&[10], &shown, &list));
        assert!(!with_window(&[99], &shown, &list));
    }

    #[test]
    fn samples_are_averaged_per_app() {
        let proc = |name: &str, cpu: f32, mem: u64, pid: u32| ProcInfo { name: name.into(), cpu, mem, disk: 10.0, pids: vec![pid], count: 1, ..Default::default() };
        let a = Metrics { cpu_cores: 8, cpu_usage: 40.0, top_cpu: vec![proc("a.exe", 30.0, 5, 1), proc("gone.exe", 50.0, 5, 2)], ..Default::default() };
        let mut b = a.clone();
        b.cpu_usage = 20.0;
        b.top_cpu = vec![proc("a.exe", 10.0, 9, 1)];
        b.top_mem = b.top_cpu.clone();
        let f = facts(&[a, b], &Extra { pages_in: vec![10.0, f64::NAN, 30.0], ..Default::default() }, None, 2.0, "C:", &|_| false);
        assert_eq!((f.cpu, f.cores, f.pages_in), (30.0, 8, Some(20.0)));
        assert_eq!(f.apps.len(), 1, "an app that ended meanwhile is left out");
        assert_eq!((f.apps[0].cpu, f.apps[0].mem, f.apps[0].disk), (20.0, 9.0, 10.0), "listed twice, counted once");
        assert!(facts(&[], &Extra::default(), None, 0.0, "C:", &|_| false).apps.is_empty());
    }

    /// The whole way on this PC (reads only).
    #[test]
    fn a_real_measurement_comes_back() {
        let r = run(1, || None, |wait| {
            std::thread::sleep(wait);
            true
        })
        .unwrap();
        assert!(r.seconds >= 0.9 && r.mem_used_pct > 0.0 && r.mem_used_pct < 100.0, "{r:?}");
        println!("{}", serde_json::to_string_pretty(&r).unwrap());
        assert!(run(5, || None, |_| false).is_none(), "stopped when asked to");
    }
}

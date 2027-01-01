//! `PulseTray.exe --cli <command>`: this PC's numbers for scripts and AI agents, without a window (the output
//! contract is in app-kit's cli_io.rs).
//!
//! `run()` hands over to `from_env` before anything else, so a command line run never reaches Tauri: no window, no
//! web view, no tray icon, no single-instance hand-over to a PulseTray that is already open (it is not contacted at
//! all), no unattended install (app-kit's tektik), no update check, no autostart, no toasts. Sensor support
//! (LibreHardwareMonitor, its SYSTEM task, PawnIO) is never started. Nothing is written: the sampler runs without a
//! data folder (`Sampler::for_cli`). The measuring itself is the app's own (metrics.rs).

use app_kit::cli_io::{self, App, CliError, Command, Context, Fields, Opt};
use crate::hardware::{self, Hardware};
use crate::metrics::{Features, Metrics, ProcInfo, Sampler};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::time::{Duration, Instant};

const PROGRAM: &str = "PulseTray.exe";

/// Everything a tile can show.
const ALL: Features = Features { processes: true, gpu: true, npu: true, battery: true, wifi: true, ping: false, alerts: false, log: false, all_apps: false, history: false };

/// How long a snapshot waits for the drive models and the Windows version (WMI, read alongside the measuring).
const HARDWARE_WAIT: Duration = Duration::from_secs(2);

/// Is this a command line run? Only with `--cli` as the very first argument: everything else starts the app.
pub fn requested(args: &[OsString]) -> bool {
    args.get(1).is_some_and(|a| a == "--cli")
}

/// The first thing `run()` does: `Some(exit code)` for a command line run (the caller exits with it), `None` to start
/// the app as usual.
pub fn from_env() -> Option<i32> {
    let args: Vec<OsString> = std::env::args_os().collect();
    if !requested(&args) {
        return None;
    }
    let rest: Vec<String> = args[2..].iter().map(|a| a.to_string_lossy().into_owned()).collect();
    Some(cli_io::main(&rest, &app()))
}

pub fn app() -> App {
    App {
        name: "PulseTray",
        version: env!("CARGO_PKG_VERSION"),
        program: PROGRAM,
        description: "PulseTray's numbers for scripts and AI agents: CPU, GPU, NPU, memory, disks (with drive \
temperatures), network, battery and the busiest apps, without opening a window. It only reads: nothing on the PC is \
changed.",
        commands: vec![
            Command {
                options: vec![
                    Opt::number("--interval", "SECONDS", "Time between the two readings that loads and speeds are measured over.", 0.2, 60.0, 0.5),
                    Opt::integer("--top", "N", "How many apps each top list shows (0 = none).", 0, 100, 5),
                ],
                examples: vec![
                    format!("{PROGRAM} --cli snapshot"),
                    format!("{PROGRAM} --cli snapshot --interval 1 --top 10 --result C:\\Temp\\pc.json"),
                ],
                result: "Fields: time, interval_s, cpu (with limit {percent, flags, reasons}, limit_reasons, \
limit_source, limiters), memory, gpus (with limit_reasons, limit_source, asleep), gpus_disabled, npus, disks {read_bytes_per_s, write_bytes_per_s, active_percent, volumes, drives (with \
temperature_c, thermal_throttle)}, network {down_bytes_per_s, up_bytes_per_s, adapter, wifi (with \
location_permission_needed)}, battery, system, top_processes {cpu, ram, disk, gpu, npu}. Unknown values are null.",
                ..Command::new(
                    "snapshot",
                    "Everything PulseTray measures, right now: CPU, GPUs, NPUs, memory, disks with drive temperatures, \
network, battery, system counts and the busiest apps.",
                    snapshot,
                )
            },
            Command {
                options: vec![
                    Opt::number("--interval", "SECONDS", "Time between two samples (each sample's loads and speeds cover it).", 0.2, 3600.0, 1.0),
                    Opt::integer("--count", "N", "How many samples (0 = until stopped).", 0, 1_000_000, 10),
                    Opt::integer("--top", "N", "How many apps each top list in a sample shows (0 = none).", 0, 100, 3),
                ],
                examples: vec![
                    format!("{PROGRAM} --cli watch --interval 2 --count 30"),
                    format!("{PROGRAM} --cli watch --count 0 --top 0"),
                ],
                result: "Fields: samples, interval_s, duration_s, summary {cpu_percent, memory_percent, gpu_percent, \
cpu_temperature_c, disk_read_bytes_per_s, disk_write_bytes_per_s, net_down_bytes_per_s, net_up_bytes_per_s: each \
{min, avg, max} or null}. Every sample is a progress line {\"event\":\"progress\",\"stage\":\"sample\",\"index\":1,\
\"count\":N,...} with the same fields as snapshot (drive models and the Windows version are null until Windows has \
answered, usually from the first sample on). If nothing reads the output any more, watch stops with the error \
output_closed (exit code 1); with a finite --count and --result FILE it runs to its end.",
                ..Command::new(
                    "watch",
                    "Measure again and again: one JSON line per sample with the same fields as snapshot, then a summary \
(min, average, max).",
                    watch,
                )
            },
            Command {
                options: vec![
                    Opt::choice("--sort", "KEY", "What to sort by.", &["cpu", "ram", "disk", "gpu"], "cpu"),
                    Opt::integer("--top", "N", "How many apps to list (0 = all).", 0, 100_000, 10),
                    Opt::number("--interval", "SECONDS", "Time the CPU, disk and GPU loads are measured over.", 0.2, 60.0, 0.5),
                ],
                examples: vec![format!("{PROGRAM} --cli processes"), format!("{PROGRAM} --cli processes --sort ram --top 5")],
                result: "Fields: time, interval_s, sort, total (apps), process_count, processes [{name, count, pids, \
cpu_percent, ram_bytes, disk_bytes_per_s, disk_read_bytes_per_s, disk_write_bytes_per_s, gpu_percent, npu_percent}], \
busiest first.",
                ..Command::new(
                    "processes",
                    "The apps using the most CPU, memory, disk or GPU right now, grouped by program name like \
PulseTray's top-apps lists.",
                    processes,
                )
            },
            Command {
                options: vec![Opt::integer("--seconds", "N", "How long to measure.", 1, 60, 5)],
                examples: vec![format!("{PROGRAM} --cli diagnose"), format!("{PROGRAM} --cli diagnose --seconds 15")],
                result: "Fields: time, seconds, cpu_percent, memory_percent, disk_active_percent (the busiest drive), \
gpu_percent (the busiest card, null without one), findings [{id, level, value, of, about, apps [{name, pids, value, job, \
has_window}]}], worst first; [] = nothing holds the PC back. level: bad (the reason), warn (a likely one), info (good \
to know).",
                ..Command::new(
                    "diagnose",
                    "Why is this PC slow? Measures for a few seconds and lists what holds it back, with the apps behind it.",
                    diagnose,
                )
            },
        ],
        notes: vec![
            "diagnose: value and of by id: memory (bytes available / installed; about paging = Windows keeps reading \
memory back from the drive), commit (bytes committed / the limit), cpu (load % / 100), heat (degrees C, 0 = not known), \
limited (% of full performance allowed / 100), interrupts (% of CPU time spent on devices / 100), disk (active % / ms \
per request, 0 = not known; about = drive letters), hdd (Windows is on a hard disk), space (bytes free / size of the \
Windows drive), health (a drive reports wear or errors; about = model), gpu (load % / 100), vram (bytes used / total), \
saver (battery saver is on), plan (the Power saver plan is active), app (one busy app: CPU cores' worth of work / \
cores), restart (Windows Update waits for a restart), uptime (days). An app's value is CPU % (cpu, app), bytes \
(memory), bytes per second (disk) or GPU % (gpu, vram); job names parts of Windows with a known task (defender, update, \
indexing, vm, kernel ...); has_window false = neither it nor the program that started it has a window.",
            "Loads and speeds are rates, so every command reads twice, --interval seconds apart (snapshot and processes: \
0.5 s by default; watch: the time between samples). A snapshot takes about a second.",
            "Percentages are 0-100. An app's cpu_percent is its share of the whole CPU (all cores together), as in Task \
Manager; ram_bytes is its private working set (Task Manager's Memory column); gpu_percent is its busiest GPU engine.",
            "Apps are grouped by program name, like PulseTray's lists: count is how many processes the group has, pids \
lists them.",
            "Temperatures and power come from Windows, the drives, the GPU driver, and MSI Afterburner or HWiNFO when one \
of them runs; temperature_source and power_source say which (acpi is a Windows thermal zone, not always the CPU's own \
sensor). PulseTray's optional Sensor Support (LibreHardwareMonitor) is not used here and never started, so a value \
only it can read is null.",
            "Limits: cpu.limit is Windows' processor power management: percent is the share of full performance the \
CPU may use (100 = not limited), flags the raw Performance Limit Flags, reasons names them while percent is below 100: \
thermal, power (held within the hardware's power limits), dependency (tied to another device's voltage or clock), \
other (a bit without a known meaning), policy (no flag: the power plan's maximum processor state or battery saver). \
Microsoft does not document the flag bits for this counter; the names follow its processor power management's limit \
reasons. cpu.limit_reasons says why the CPU runs below full speed, only from a measured source, never estimated; \
limit_source names it: smu (an AMD Ryzen's own limiters from its firmware's PM table, as a running HWiNFO reads them; \
limiters has each one's value, limit and percent: ppt in W, tdc and edc in A, temperature in degrees C), msr (the \
CPU's throttle status bits, from a running HWiNFO), os (only Windows' counters, and they show a limit). Reasons: \
power (PPT at 97 % of its limit or more, or a power limit status bit), current (TDC or EDC at 97 % or more), thermal \
(within 1 degree C of the thermal limit, or a thermal status bit), os (cpu.limit shows a limit). [] = the source \
shows no limit reached; null (with limit_source null) = nothing measures it here: Ryzen CPUs keep themselves at their \
power limit without telling Windows (cpu.limit reads 100 there), and the limiters need HWiNFO (or, in the app, \
Sensor Support: its SMU helper on a Ryzen 9000, which the command line does not read). gpus[].limit_reasons lists why a \
card runs below full clock, as its driver reports it (limit_source driver): NVIDIA (NVML), AMD (ADL's throttler \
status, separate cards only: for graphics built into a processor it does not hold what its names say, so it is null) \
and Intel (Level Zero Sysman); power, current, thermal, voltage, hwThermal, \
hwSlowdown, powerBrake, dependency; [] = nothing limits it; null = the driver doesn't say. An Intel card's \
limit_source off (limit_reasons null): Level Zero is switched off on this PC because its first call once never came \
back (PulseTray crashed in it); the file levelzero.off in PulseTray's data folder (%APPDATA%\\com.pulsetray.app) \
says so, and deleting it lets PulseTray try again. gpus[].asleep: Windows cut the card's power because nothing uses \
it (a laptop's second card); its sensors are null then, and PulseTray does not wake it. gpus_disabled: the names of \
cards that are in the PC but switched off in Windows (Device Manager).",
            "A drive's thermal_throttle (NVMe) says whether it slowed itself down because of heat since PulseTray's \
previous health read: heavy, light or none. It needs two reads to compare: drive health is read at most every 30 s \
and two reads more than 75 s apart are not compared, so a snapshot, the first 30 s of a watch and a watch slower \
than one sample per 75 s give null. nvme has the lifetime totals: \
warning_temperature_minutes, critical_temperature_minutes, thermal_throttle_light_count / _heavy_count and \
thermal_throttle_light_s / _heavy_s (each null where the drive doesn't report it: a shorter log, all ones, or a \
time of 65535 with no transitions, a placeholder).",
            "null means unknown, or not reported by this PC.",
            "Nothing is changed or sent: the command line only reads, writes no settings, shows no window, tray icon or \
notification, and works next to a running PulseTray without contacting it.",
            "To stop, press Ctrl+C in the terminal or end the process. The result then reports cancelled; watch adds the \
samples and the summary so far. A second Ctrl+C ends the process at once.",
            "The exe has no console of its own: in cmd.exe use start /wait, or pipe the output, so the shell waits for \
the result.",
        ],
    }
}

// ------------------------------------------------------------------------------------------------- measuring

/// The app's sampler in its command line form. The first reading is only a baseline: loads and speeds are rates.
struct Probe {
    sampler: Sampler,
    features: Features,
}

impl Probe {
    fn start(features: Features) -> Self {
        let mut sampler = Sampler::for_cli();
        sampler.sample(true, features);
        Self { sampler, features }
    }

    fn read(&mut self) -> Metrics {
        self.sampler.sample(true, self.features)
    }
}

/// The drive models and the Windows version (hardware.rs, WMI: up to a second or two), read on a thread of its own
/// while the sampler measures.
struct HardwareLater {
    rx: Option<Receiver<Hardware>>,
    hw: Option<Hardware>,
}

impl HardwareLater {
    fn start() -> Self {
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new().name("cli-hardware".into()).spawn(move || {
            let _ = tx.send(hardware::load());
        });
        Self { rx: spawned.ok().map(|_| rx), hw: None }
    }

    /// Waits up to `wait` for the answer (Ctrl+C ends the wait); `None` if it has not come.
    fn get(&mut self, ctx: &Context, wait: Duration) -> Result<Option<&Hardware>, CliError> {
        let until = Instant::now() + wait;
        while self.hw.is_none() {
            let Some(rx) = &self.rx else { break };
            match rx.recv_timeout(until.saturating_duration_since(Instant::now()).min(Duration::from_millis(25))) {
                Ok(hw) => {
                    self.hw = Some(hw);
                    self.rx = None;
                }
                Err(RecvTimeoutError::Timeout) => {
                    ctx.check()?;
                    if Instant::now() >= until {
                        break;
                    }
                }
                Err(RecvTimeoutError::Disconnected) => self.rx = None,
            }
        }
        Ok(self.hw.as_ref())
    }

    /// The answer if it has come; never waits.
    fn try_get(&mut self) -> Option<&Hardware> {
        match self.rx.as_ref().map(Receiver::try_recv) {
            Some(Ok(hw)) => {
                self.hw = Some(hw);
                self.rx = None;
            }
            Some(Err(TryRecvError::Disconnected)) => self.rx = None,
            Some(Err(TryRecvError::Empty)) | None => {}
        }
        self.hw.as_ref()
    }
}

fn seconds(s: f64) -> Duration {
    Duration::from_secs_f64(s)
}

// ------------------------------------------------------------------------------------------------- commands

fn snapshot(ctx: &Context) -> Result<Fields, CliError> {
    let interval = ctx.number("interval");
    let top = ctx.integer("top") as usize;
    ctx.check()?;
    let mut hardware = HardwareLater::start();
    let mut probe = Probe::start(ALL);
    ctx.sleep(seconds(interval))?;
    let m = probe.read();
    let hw = hardware.get(ctx, HARDWARE_WAIT)?;
    ctx.check()?;
    ctx.finishing();
    let mut out = Fields::new().with("time", iso_utc(m.ts_ms)).with("interval_s", interval);
    out.extend(sample_fields(&m, hw, top));
    Ok(out)
}

fn watch(ctx: &Context) -> Result<Fields, CliError> {
    let interval = ctx.number("interval");
    let count = ctx.integer("count");
    let top = ctx.integer("top") as usize;
    ctx.check()?;
    let stopped = |e: CliError, taken: u64, summary: &Summary| {
        e.with("samples", taken).with("interval_s", interval).with("summary", summary.to_json())
    };
    // Nobody reads the samples (the reader closed the pipe, or there is neither stdout nor a console): an endless
    // watch would measure on unseen until the PC shuts down, so it stops, before it starts if there is no reader at
    // all. A finite one with a result file still has a reader for its summary and runs to its end.
    let needs_reader = count == 0 || !ctx.has_result_file();
    let mut summary = Summary::default();
    if needs_reader && !ctx.output_alive() {
        return Err(stopped(output_closed(), 0, &summary));
    }
    let started = Instant::now();
    let mut hardware = HardwareLater::start();
    let mut probe = Probe::start(ALL);
    let mut taken: u64 = 0;
    let mut next = Instant::now() + seconds(interval);
    while count == 0 || taken < count {
        if needs_reader && !ctx.output_alive() {
            return Err(stopped(output_closed(), taken, &summary));
        }
        if let Err(e) = ctx.sleep_until(next) {
            return Err(stopped(e, taken, &summary));
        }
        let m = probe.read();
        // The drive models and the Windows version come in once WMI has answered (usually before the first sample:
        // it has the whole first interval); a sample never waits for them.
        let hw = hardware.try_get();
        taken += 1;
        summary.add(&m);
        let mut line = Fields::new()
            .with("stage", "sample")
            .with("index", taken)
            .with("count", count)
            .with("time", iso_utc(m.ts_ms));
        line.extend(sample_fields(&m, hw, top));
        ctx.progress(line);
        // Keep the cadence; after a slow reading (a busy PC) start over rather than catch up in a burst.
        next += seconds(interval);
        let now = Instant::now();
        if next < now {
            next = now + seconds(interval);
        }
    }
    ctx.finishing();
    Ok(Fields::new()
        .with("samples", taken)
        .with("interval_s", interval)
        .with("duration_s", round(started.elapsed().as_secs_f64(), 1))
        .with("summary", summary.to_json()))
}

fn output_closed() -> CliError {
    CliError::job(
        "output_closed",
        "Nothing reads the output any more (the pipe was closed, or there is no stdout or console), so watch stopped. \
With a finite --count and --result FILE it runs to its end without a reader.",
    )
}

fn processes(ctx: &Context) -> Result<Fields, CliError> {
    let sort = ctx.text("sort").to_string();
    let top = ctx.integer("top") as usize;
    let interval = ctx.number("interval");
    ctx.check()?;
    let mut probe = Probe::start(Features { processes: true, ..Features::default() });
    ctx.sleep(seconds(interval))?;
    let m = probe.read();
    ctx.check()?;
    ctx.finishing();
    let list = by_key(&m, &sort);
    let shown = if top == 0 { list.len() } else { top.min(list.len()) };
    Ok(Fields::new()
        .with("time", iso_utc(m.ts_ms))
        .with("interval_s", interval)
        .with("sort", sort)
        .with("total", list.len())
        .with("process_count", list.iter().map(|p| p.count as u64).sum::<u64>())
        .with("processes", list[..shown].iter().map(proc_json).collect::<Vec<_>>()))
}

fn diagnose(ctx: &Context) -> Result<Fields, CliError> {
    let seconds = ctx.integer("seconds") as u32;
    ctx.check()?;
    let mut hardware = HardwareLater::start();
    let mut stopped = None;
    let r = crate::diagnose::run(
        seconds,
        || hardware.get(ctx, HARDWARE_WAIT).ok().flatten().cloned(),
        |wait| ctx.sleep(wait).map_err(|e| stopped = Some(e)).is_ok(),
    );
    if let Some(e) = stopped {
        return Err(e);
    }
    ctx.check()?;
    ctx.finishing();
    let r = r.ok_or_else(|| CliError::job("no_measurement", "Nothing could be measured."))?;
    let findings: Vec<Value> = r.findings.iter().map(finding_json).collect();
    Ok(Fields::new()
        .with("time", iso_utc(r.ts_ms))
        .with("seconds", round(r.seconds, 1))
        .with("cpu_percent", r1(r.cpu))
        .with("memory_percent", r1(r.mem_used_pct))
        .with("disk_active_percent", r1(r.disk))
        .with("gpu_percent", r.gpu.map_or(Value::Null, r1))
        .with("findings", findings))
}

fn finding_json(f: &crate::diagnose::Finding) -> Value {
    let apps: Vec<Value> = f
        .apps
        .iter()
        .map(|a| json!({ "name": a.name, "pids": a.pids, "value": r1(a.value), "job": a.job, "has_window": a.window }))
        .collect();
    json!({ "id": f.id, "level": f.level, "value": r1(f.value), "of": r1(f.of), "about": text(&f.what), "apps": apps })
}

/// The app list sorted by `key` (the sampler sorts each list itself, busiest first).
fn by_key<'m>(m: &'m Metrics, key: &str) -> &'m [ProcInfo] {
    match key {
        "ram" => &m.top_mem,
        "disk" => &m.top_disk,
        "gpu" => &m.top_gpu,
        _ => &m.top_cpu,
    }
}

// ------------------------------------------------------------------------------------------------- JSON

fn round(v: f64, places: i32) -> Value {
    if !v.is_finite() {
        return Value::Null;
    }
    let f = 10f64.powi(places);
    json!((v * f).round() / f)
}

fn r1(v: f64) -> Value {
    round(v, 1)
}

fn opt1(v: Option<f32>) -> Value {
    v.map_or(Value::Null, |v| r1(v as f64))
}

/// Bytes or bytes per second: a whole number, never negative.
fn uint(v: f64) -> Value {
    if v.is_finite() { json!(v.max(0.0).round() as u64) } else { Value::Null }
}

fn percent_of(part: u64, total: u64) -> Value {
    if total == 0 { Value::Null } else { r1(part as f64 * 100.0 / total as f64) }
}

/// Empty text (not reported) becomes null.
fn text(s: &str) -> Value {
    if s.is_empty() { Value::Null } else { json!(s) }
}

/// Zero (not reported) becomes null.
fn nonzero(v: u64) -> Value {
    if v == 0 { Value::Null } else { json!(v) }
}

/// 2026-12-14T09:30:00.123Z
pub fn iso_utc(ms: u64) -> String {
    let secs = (ms / 1000) as i64;
    let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil date from days since 1970-01-01 (H. Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60,
        ms % 1000
    )
}

/// The fields of one measurement: the snapshot result and every watch sample.
fn sample_fields(m: &Metrics, hw: Option<&Hardware>, top: usize) -> Fields {
    Fields::new()
        .with("cpu", cpu_json(m))
        .with("memory", memory_json(m))
        .with("gpus", m.gpus.iter().map(gpu_json).collect::<Vec<_>>())
        .with("gpus_disabled", m.gpus_off.clone())
        .with("npus", m.npus.iter().map(npu_json).collect::<Vec<_>>())
        .with("disks", disks_json(m, hw))
        .with("network", network_json(m))
        .with("battery", battery_json(m))
        .with("system", system_json(m, hw))
        .with("top_processes", tops_json(m, top))
}

fn cpu_json(m: &Metrics) -> Value {
    json!({
        "name": text(&m.cpu_name),
        "logical_processors": m.cpu_cores,
        "cores": m.cpu_physical,
        "usage_percent": r1(m.cpu_usage as f64),
        "per_processor_percent": m.cpu_per_core.iter().map(|v| r1(*v as f64)).collect::<Vec<_>>(),
        "frequency_mhz": nonzero(m.cpu_freq_mhz),
        "per_processor_mhz": m.cpu_core_mhz,
        "temperature_c": opt1(m.cpu_temp_c),
        "temperature_source": text(m.cpu_temp_src),
        "power_w": opt1(m.cpu_power_w),
        "power_source": text(m.cpu_power_src),
        "limit": m.cpu_limit.as_ref().map_or(Value::Null, |l| {
            json!({ "percent": r1(l.pct as f64), "flags": l.flags, "reasons": l.reasons })
        }),
        "limit_reasons": m.cpu_limit_reasons,
        "limit_source": m.cpu_limit_source,
        "limiters": m.cpu_limiters.as_ref().map_or(Value::Null, limiters_json),
    })
}

/// The CPU's measured limiters: value, limit and share of each (a tool may give only the share).
fn limiters_json(l: &crate::cpulimit::Limiters) -> Value {
    let pair = |p: Option<crate::cpulimit::Pair>, unit: &str| {
        p.map_or(Value::Null, |p| {
            let mut m = serde_json::Map::new();
            m.insert(format!("value_{unit}"), opt1(p.value));
            m.insert(format!("limit_{unit}"), opt1(p.limit));
            m.insert("percent".into(), r1(p.pct as f64));
            Value::Object(m)
        })
    };
    json!({
        "ppt": pair(l.ppt, "w"),
        "tdc": pair(l.tdc, "a"),
        "edc": pair(l.edc, "a"),
        "temperature": pair(l.thm, "c"),
        "power_limit_status": l.power_flag,
        "thermal_status": l.thermal_flag,
        "current_limit_status": l.current_flag,
        "tool": l.origin,
    })
}

fn memory_json(m: &Metrics) -> Value {
    json!({
        "total_bytes": m.mem_total,
        "used_bytes": m.mem_used,
        "available_bytes": m.mem_available,
        "usage_percent": percent_of(m.mem_used, m.mem_total),
        "cached_bytes": nonzero(m.mem_cached),
        "modified_bytes": nonzero(m.mem_modified),
        "committed_bytes": nonzero(m.commit_used),
        "commit_limit_bytes": nonzero(m.commit_limit),
        "page_file_total_bytes": m.swap_total,
        "page_file_used_bytes": m.swap_used,
    })
}

fn gpu_json(g: &crate::metrics::GpuNow) -> Value {
    let s = &g.sensors;
    json!({
        "name": g.name,
        "usage_percent": r1(g.usage as f64),
        "dedicated_used_bytes": g.vram_used,
        "dedicated_total_bytes": g.vram_total,
        "shared_used_bytes": g.shared_used,
        "shared_total_bytes": g.shared_total,
        "asleep": g.asleep,
        "temperature_c": opt1(s.temp_c),
        "core_clock_mhz": s.core_mhz,
        "memory_clock_mhz": s.mem_mhz,
        "fan_rpm": s.fan_rpm,
        "fan_percent": s.fan_pct,
        "power_w": opt1(s.power_w),
        "power_limit_w": opt1(s.power_limit_w),
        "limit_reasons": s.limit_reasons,
        "limit_source": s.limit_source,
    })
}

fn npu_json(n: &crate::metrics::NpuNow) -> Value {
    json!({
        "name": n.name,
        "usage_percent": r1(n.usage as f64),
        "dedicated_used_bytes": n.dedicated_used,
        "dedicated_total_bytes": n.dedicated_total,
        "shared_used_bytes": n.shared_used,
        "shared_total_bytes": n.shared_total,
    })
}

fn disks_json(m: &Metrics, hw: Option<&Hardware>) -> Value {
    let volumes: Vec<Value> = m
        .disks
        .iter()
        .map(|d| {
            json!({
                "mount": d.mount,
                "name": text(&d.name),
                "file_system": text(&d.fs),
                "kind": text(&d.kind),
                "total_bytes": d.total,
                "used_bytes": d.used,
                "free_bytes": d.total.saturating_sub(d.used),
                "usage_percent": percent_of(d.used, d.total),
            })
        })
        .collect();
    // One entry per physical drive (\\.\PhysicalDriveN = Windows' disk number): its activity, its health and, once
    // WMI has answered, its model.
    let drives_hw = hw.map(|h| h.drives.as_slice()).unwrap_or_default();
    let mut indexes: Vec<u32> = m
        .phys_disks
        .iter()
        .map(|p| p.index)
        .chain(m.disk_health.iter().map(|h| h.index))
        .chain(drives_hw.iter().filter_map(|d| d.index))
        .collect();
    indexes.sort_unstable();
    indexes.dedup();
    let drives: Vec<Value> = indexes
        .into_iter()
        .map(|index| {
            let act = m.phys_disks.iter().find(|p| p.index == index);
            let health = m.disk_health.iter().find(|h| h.index == index);
            let model = drives_hw.iter().find(|d| d.index == Some(index));
            let nvme = health.and_then(|h| h.nvme.as_ref()).map(|n| {
                json!({
                    "wear_percent": n.used_pct,
                    "spare_percent": n.spare_pct,
                    "spare_threshold_percent": n.spare_threshold_pct,
                    "critical_warning": n.critical_warning,
                    "power_on_hours": n.power_on_hours,
                    "power_cycles": n.power_cycles,
                    "unsafe_shutdowns": n.unsafe_shutdowns,
                    "media_errors": n.media_errors,
                    "read_bytes": uint(n.read_bytes),
                    "written_bytes": uint(n.written_bytes),
                    "warning_temperature_minutes": n.warn_temp_minutes,
                    "critical_temperature_minutes": n.crit_temp_minutes,
                    "thermal_throttle_light_count": n.tmt1_count,
                    "thermal_throttle_heavy_count": n.tmt2_count,
                    "thermal_throttle_light_s": n.tmt1_secs,
                    "thermal_throttle_heavy_s": n.tmt2_secs,
                })
            });
            json!({
                "index": index,
                "model": model.map_or(Value::Null, |d| text(&d.model)),
                "bus": model.map_or(Value::Null, |d| text(&d.bus)),
                "media": model.map_or(Value::Null, |d| text(&d.media)),
                "size_bytes": model.map_or(Value::Null, |d| nonzero(d.size)),
                "letters": act.map_or(Value::Null, |a| text(&a.letters)),
                "active_percent": act.map_or(Value::Null, |a| r1(a.active as f64)),
                "read_bytes_per_s": act.map_or(Value::Null, |a| uint(a.read)),
                "write_bytes_per_s": act.map_or(Value::Null, |a| uint(a.write)),
                "temperature_c": health.and_then(|h| h.temp_c),
                "temperature_warning_c": health.and_then(|h| h.warn_c),
                "temperature_critical_c": health.and_then(|h| h.crit_c),
                "health": health.map_or(Value::Null, |h| text(&h.status)),
                "thermal_throttle": health.and_then(|h| h.throttle),
                "nvme": nvme,
            })
        })
        .collect();
    json!({
        "read_bytes_per_s": uint(m.disk_read),
        "write_bytes_per_s": uint(m.disk_write),
        "active_percent": r1(m.disk_active as f64),
        "volumes": volumes,
        "drives": drives,
    })
}

fn network_json(m: &Metrics) -> Value {
    let adapter = m.net_adapter.as_ref().map(|a| json!({ "name": a.name, "ipv4": text(&a.ip), "mac": text(&a.mac) }));
    let wifi = m.wifi.as_ref().map(|w| {
        json!({
            "connected": w.connected,
            "adapter": text(&w.adapter),
            "radio_off": w.radio_off,
            "ssid": if w.connected { text(&w.ssid) } else { Value::Null },
            "signal_percent": if w.connected && !w.location_needed { json!(w.signal) } else { Value::Null },
            "receive_mbps": if w.connected { nonzero(w.rx_mbps as u64) } else { Value::Null },
            "transmit_mbps": if w.connected { nonzero(w.tx_mbps as u64) } else { Value::Null },
            "standard": if w.connected { text(&w.standard) } else { Value::Null },
            // Windows 11 24H2+: the name, signal and networks around need location access for desktop apps (off here)
            "location_permission_needed": w.location_needed,
        })
    });
    json!({
        "down_bytes_per_s": uint(m.net_down),
        "up_bytes_per_s": uint(m.net_up),
        "since_boot_down_bytes": m.net_boot_down,
        "since_boot_up_bytes": m.net_boot_up,
        "adapter": adapter,
        "wifi": wifi,
    })
}

fn battery_json(m: &Metrics) -> Value {
    let b = &m.battery;
    if !b.present {
        return json!({ "present": false });
    }
    let d = b.detail.clone().unwrap_or_default();
    let health = if d.design_mwh > 0 && d.full_mwh > 0 { r1(d.full_mwh as f64 * 100.0 / d.design_mwh as f64) } else { Value::Null };
    json!({
        "present": true,
        "percent": b.percent,
        "charging": b.charging,
        "plugged_in": b.plugged,
        "remaining_s": b.remaining_secs,
        "design_capacity_mwh": nonzero(d.design_mwh as u64),
        "full_capacity_mwh": nonzero(d.full_mwh as u64),
        "current_capacity_mwh": nonzero(d.current_mwh as u64),
        "health_percent": health,
        "cycles": nonzero(d.cycles as u64),
        "rate_mw": if b.detail.is_some() { json!(d.rate_mw) } else { Value::Null },
        "voltage_mv": nonzero(d.voltage_mv as u64),
    })
}

fn system_json(m: &Metrics, hw: Option<&Hardware>) -> Value {
    json!({
        "processes": nonzero(m.process_count as u64),
        "threads": nonzero(m.thread_count as u64),
        "handles": nonzero(m.handle_count as u64),
        "uptime_s": m.uptime_secs,
        "boot_time": if m.boot_time > 0 { json!(iso_utc(m.boot_time * 1000)) } else { Value::Null },
        "os": hw.map_or(Value::Null, |h| text(&h.os)),
        "os_build": hw.map_or(Value::Null, |h| text(&h.os_build)),
    })
}

fn proc_json(p: &ProcInfo) -> Value {
    json!({
        "name": p.name,
        "count": p.count,
        "pids": p.pids,
        "cpu_percent": r1(p.cpu as f64),
        "ram_bytes": p.mem,
        "disk_bytes_per_s": uint(p.disk),
        "disk_read_bytes_per_s": uint(p.disk_read),
        "disk_write_bytes_per_s": uint(p.disk_write),
        "gpu_percent": r1(p.gpu as f64),
        "npu_percent": r1(p.npu as f64),
    })
}

/// The busiest apps per resource; an app that uses none of it is left out (memory: every app uses some).
fn tops_json(m: &Metrics, top: usize) -> Value {
    let pick = |list: &[ProcInfo], used: fn(&ProcInfo) -> bool| -> Vec<Value> {
        list.iter().filter(|p| used(p)).take(top).map(proc_json).collect()
    };
    json!({
        "cpu": pick(&m.top_cpu, |p| p.cpu > 0.0),
        "ram": pick(&m.top_mem, |p| p.mem > 0),
        "disk": pick(&m.top_disk, |p| p.disk > 0.0),
        "gpu": pick(&m.top_gpu, |p| p.gpu > 0.0),
        "npu": pick(&m.top_npu, |p| p.npu > 0.0),
    })
}

/// min / average / max of one value over the samples of `watch`.
#[derive(Default, Clone, Copy)]
struct Stat {
    n: u64,
    min: f64,
    max: f64,
    sum: f64,
}

impl Stat {
    fn add(&mut self, v: f64) {
        if !v.is_finite() {
            return;
        }
        if self.n == 0 {
            (self.min, self.max) = (v, v);
        }
        self.n += 1;
        self.min = self.min.min(v);
        self.max = self.max.max(v);
        self.sum += v;
    }

    fn to_json(self) -> Value {
        if self.n == 0 {
            return Value::Null;
        }
        json!({ "min": r1(self.min), "avg": r1(self.sum / self.n as f64), "max": r1(self.max) })
    }
}

#[derive(Default)]
struct Summary {
    cpu: Stat,
    memory: Stat,
    gpu: Stat,
    cpu_temp: Stat,
    disk_read: Stat,
    disk_write: Stat,
    net_down: Stat,
    net_up: Stat,
}

impl Summary {
    fn add(&mut self, m: &Metrics) {
        self.cpu.add(m.cpu_usage as f64);
        if m.mem_total > 0 {
            self.memory.add(m.mem_used as f64 * 100.0 / m.mem_total as f64);
        }
        // The busiest GPU of the sample.
        if let Some(g) = m.gpus.iter().map(|g| g.usage as f64).reduce(f64::max) {
            self.gpu.add(g);
        }
        if let Some(t) = m.cpu_temp_c {
            self.cpu_temp.add(t as f64);
        }
        self.disk_read.add(m.disk_read);
        self.disk_write.add(m.disk_write);
        self.net_down.add(m.net_down);
        self.net_up.add(m.net_up);
    }

    fn to_json(&self) -> Value {
        // Speeds as whole bytes per second.
        let whole = |s: Stat| {
            if s.n == 0 {
                Value::Null
            } else {
                json!({ "min": uint(s.min), "avg": uint(s.sum / s.n as f64), "max": uint(s.max) })
            }
        };
        json!({
            "cpu_percent": self.cpu.to_json(),
            "memory_percent": self.memory.to_json(),
            "gpu_percent": self.gpu.to_json(),
            "cpu_temperature_c": self.cpu_temp.to_json(),
            "disk_read_bytes_per_s": whole(self.disk_read),
            "disk_write_bytes_per_s": whole(self.disk_write),
            "net_down_bytes_per_s": whole(self.net_down),
            "net_up_bytes_per_s": whole(self.net_up),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_kit::cli_io::{Collected, Interrupts, RunState};
    use crate::diskhealth::{DiskHealth, NvmeHealth};
    use crate::hardware::DriveStatic;
    use crate::metrics::{Battery, DiskInfo, GpuNow};
    use crate::pdh::PhysDisk;
    use std::sync::Mutex;

    fn run(args: &[&str]) -> (i32, Vec<String>, Vec<Value>) {
        let out = Collected::new();
        let argv: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let code = cli_io::run(&argv, &app(), &out, &Interrupts::new(), &Mutex::new(RunState::default()));
        (code, out.lines(), out.objects())
    }

    fn os(v: &[&str]) -> Vec<OsString> {
        v.iter().map(OsString::from).collect()
    }

    #[test]
    fn only_a_leading_cli_flag_makes_a_command_line_run() {
        assert!(requested(&os(&["PulseTray.exe", "--cli", "snapshot"])));
        assert!(requested(&os(&["PulseTray.exe", "--cli"])));
        assert!(!requested(&os(&["PulseTray.exe"])));
        assert!(!requested(&os(&["PulseTray.exe", "--wait-pid", "12", "--cli"])));
        assert!(!requested(&os(&["PulseTray.exe", "--CLI"])));
        assert!(!requested(&os(&["PulseTray.exe", "--kaldir"])));
    }

    /// The source of `run()` up to its first `tauri::Builder`, so a command line run provably returns first.
    fn run_body() -> &'static str {
        let lib = include_str!("lib.rs");
        let start = lib.find("\npub fn run() {").expect("run() in lib.rs");
        &lib[start + 1..]
    }

    #[test]
    fn the_command_line_branch_is_the_first_thing_run_does() {
        let body = run_body();
        let first = body
            .lines()
            .skip(1)
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with("//"))
            .expect("a first statement");
        // Sensor Support's SMU helper (smuhelper.rs) comes first: a SYSTEM process that must not touch the command
        // line's or the app's things either; then the --cli branch.
        assert_eq!(first, "if let Some(code) = smuhelper::from_env() {", "the helper's branch must open run()");
        let helper_at = body.find("smuhelper::from_env()").unwrap();
        assert!(body[helper_at..].lines().nth(1).unwrap().trim() == "std::process::exit(code);");
        let second = body[helper_at..]
            .lines()
            .skip(3)
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with("//"))
            .expect("a second statement");
        assert_eq!(second, "if let Some(code) = cli::from_env() {", "then the --cli branch");
        let cli_at = body.find(" cli::from_env()").unwrap();
        for later in [
            "tektik::handle()",
            "wait_for_previous_instance()",
            "updater::startup_guard(",
            "tauri::generate_context!()",
            "tauri::Builder::default()",
            "tauri_plugin_single_instance::init",
        ] {
            let at = body.find(later).unwrap_or_else(|| panic!("{later} in run()"));
            assert!(cli_at < at, "{later} runs before the --cli branch");
        }
        // ... and it leaves the process right away.
        assert!(body[cli_at..].lines().nth(1).unwrap().trim() == "std::process::exit(code);");
    }

    /// A source check of cli.rs only (outside its tests; the shared cli_io.rs has its own): it names neither Tauri, the tray, the install,
    /// update, toast nor sensor-support modules, a process start, a registry write or a network call. The sampler they
    /// call (metrics.rs) is the app's own and not covered here; that a run makes no window, loads no WebView2 and
    /// starts no process is checked on the built exe (cli_exe_tests.rs).
    #[test]
    fn the_cli_sources_name_no_window_tray_install_update_sensor_support_registry_or_network_code() {
        for (file, source) in [("cli.rs", include_str!("cli.rs"))] {
            let code = source.split("\n#[cfg(test)]\nmod tests").next().unwrap();
            assert!(code.len() < source.len(), "{file}: the tests module was found");
            for forbidden in [
                "tauri", "webview", "tektik::", "autostart::", "updater::", "lhm::", "lhmsetup::", "toast::",
                "trayicon::", "hud::", "alerts::", "ping::", "remote_notice::", "usage::", "process::Command",
                "RegSetValue", "RegCreateKey", "ureq", "TcpStream", "UdpSocket",
            ] {
                assert!(!code.contains(forbidden), "{file} uses {forbidden}");
            }
        }
    }

    #[test]
    fn iso_times_are_utc_with_milliseconds() {
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso_utc(951_782_400_123), "2000-02-29T00:00:00.123Z");
        assert_eq!(iso_utc(1_797_240_645_007), "2026-12-14T09:30:45.007Z");
        assert_eq!(iso_utc(4_107_542_399_999), "2100-02-28T23:59:59.999Z");
    }

    fn app_entry(name: &str, cpu: f32, mem: u64, disk: f64, gpu: f32, pids: &[u32]) -> ProcInfo {
        ProcInfo { name: name.into(), cpu, mem, disk, disk_read: disk / 2.0, disk_write: disk / 2.0, gpu, npu: 0.0, count: pids.len() as u32, pids: pids.to_vec() }
    }

    fn fake() -> Metrics {
        let apps = [
            app_entry("busy.exe", 42.25, 100 << 20, 0.0, 0.0, &[10, 11]),
            app_entry("disk.exe", 1.0, 50 << 20, 2048.4, 0.0, &[20]),
            app_entry("game.exe", 0.0, 900 << 20, 0.0, 77.7, &[30]),
        ];
        let sorted = |key: fn(&ProcInfo) -> f64| {
            let mut v = apps.to_vec();
            v.sort_by(|a, b| key(b).total_cmp(&key(a)));
            v
        };
        Metrics {
            ts_ms: 1_797_243_045_007,
            cpu_name: "Test CPU".into(),
            cpu_cores: 4,
            cpu_physical: 2,
            cpu_usage: 12.34,
            cpu_per_core: vec![10.04, 20.06, f32::NAN, 0.0],
            cpu_freq_mhz: 3200,
            cpu_temp_c: Some(55.56),
            cpu_temp_src: "acpi",
            mem_total: 16 << 30,
            mem_used: 4 << 30,
            mem_available: 12 << 30,
            net_down: 1234.6,
            net_up: f64::NAN,
            disk_read: 4096.0,
            disks: vec![DiskInfo { name: "OS".into(), mount: "C:\\".into(), fs: "NTFS".into(), kind: "SSD".into(), total: 1000, used: 250 }],
            phys_disks: vec![PhysDisk { index: 0, letters: "C:".into(), active: 3.33, read: 4096.0, write: 0.0 }],
            disk_health: vec![
                DiskHealth { index: 0, temp_c: Some(41), warn_c: Some(70), crit_c: Some(80), nvme: Some(NvmeHealth { used_pct: 3, power_on_hours: 1200, ..Default::default() }), status: "good".into(), throttle: None },
                DiskHealth { index: 2, temp_c: Some(30), status: String::new(), ..Default::default() },
            ],
            gpus: vec![GpuNow { name: "Test GPU".into(), usage: 77.77, vram_total: 8 << 30, ..Default::default() }],
            battery: Battery { present: false, ..Default::default() },
            top_cpu: sorted(|p| p.cpu as f64),
            top_mem: sorted(|p| p.mem as f64),
            top_disk: sorted(|p| p.disk),
            top_gpu: sorted(|p| p.gpu as f64),
            process_count: 4,
            boot_time: 1_797_200_000,
            uptime_secs: 43_045,
            ..Default::default()
        }
    }

    #[test]
    fn a_measurement_becomes_snake_case_json_with_units_and_nulls() {
        let hw = Hardware {
            os: "Windows 11 Pro".into(),
            drives: vec![DriveStatic { model: "Fast NVMe".into(), size: 1 << 40, media: "SSD".into(), bus: "NVMe".into(), index: Some(0) }],
            ..Default::default()
        };
        let f = sample_fields(&fake(), Some(&hw), 2);
        assert_eq!(f.keys(), ["cpu", "memory", "gpus", "gpus_disabled", "npus", "disks", "network", "battery", "system", "top_processes"]);
        let v = f.into_value();
        assert_eq!((&v["gpus"][0]["asleep"], &v["gpus_disabled"]), (&json!(false), &json!([])));
        assert_eq!(v["cpu"]["usage_percent"], 12.3);
        assert_eq!(v["cpu"]["per_processor_percent"], json!([10.0, 20.1, null, 0.0]));
        assert_eq!(v["cpu"]["temperature_c"], 55.6);
        assert_eq!(v["cpu"]["temperature_source"], "acpi");
        assert_eq!(v["cpu"]["power_w"], Value::Null);
        assert_eq!(v["cpu"]["power_source"], Value::Null);
        assert_eq!(v["memory"]["usage_percent"], 25.0);
        assert_eq!(v["memory"]["committed_bytes"], Value::Null);
        assert_eq!(v["memory"]["modified_bytes"], Value::Null);
        assert_eq!(v["gpus"][0]["usage_percent"], 77.8);
        assert_eq!(v["gpus"][0]["temperature_c"], Value::Null);
        assert_eq!(v["npus"], json!([]));
        assert_eq!(v["network"]["down_bytes_per_s"], 1235);
        assert_eq!(v["network"]["up_bytes_per_s"], Value::Null);
        assert_eq!(v["disks"]["volumes"][0]["free_bytes"], 750);
        assert_eq!(v["disks"]["volumes"][0]["usage_percent"], 25.0);
        let drives = v["disks"]["drives"].as_array().unwrap();
        assert_eq!(drives.len(), 2, "drives 0 and 2");
        assert_eq!(drives[0]["model"], "Fast NVMe");
        assert_eq!(drives[0]["letters"], "C:");
        assert_eq!(drives[0]["temperature_c"], 41);
        assert_eq!(drives[0]["health"], "good");
        assert_eq!(drives[0]["nvme"]["wear_percent"], 3);
        assert_eq!(drives[0]["nvme"]["power_on_hours"], 1200);
        assert_eq!((drives[1]["index"].as_u64(), drives[1]["model"].is_null(), drives[1]["temperature_c"].as_i64()), (Some(2), true, Some(30)));
        assert_eq!(drives[1]["health"], Value::Null);
        // limits: a CPU / card that reports none, a drive with no two reads to compare yet
        assert_eq!(v["cpu"]["limit"], Value::Null, "no Performance Limit counters");
        assert_eq!(v["gpus"][0]["limit_reasons"], Value::Null, "not an NVIDIA card");
        assert_eq!(drives[0]["thermal_throttle"], Value::Null);
        assert_eq!(drives[0]["nvme"]["thermal_throttle_heavy_s"], Value::Null, "not read: none");
        assert_eq!(v["battery"], json!({ "present": false }));
        assert_eq!(v["system"]["os"], "Windows 11 Pro");
        assert_eq!(v["system"]["boot_time"], "2026-12-13T22:13:20.000Z");
        assert_eq!(v["system"]["threads"], Value::Null);
        // Top lists: at most `top`, busiest first, apps without load on that resource left out.
        let names = |key: &str| v["top_processes"][key].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(names("cpu"), ["busy.exe", "disk.exe"]);
        assert_eq!(names("ram"), ["game.exe", "busy.exe"]);
        assert_eq!(names("disk"), ["disk.exe"]);
        assert_eq!(names("gpu"), ["game.exe"]);
        assert_eq!(names("npu"), Vec::<String>::new());
        let busy = &v["top_processes"]["cpu"][0];
        assert_eq!(busy["pids"], json!([10, 11]));
        assert_eq!(busy["count"], 2);
        assert_eq!(busy["cpu_percent"], 42.3);
        assert_eq!(busy["ram_bytes"], 100 << 20);
        assert_eq!(v["top_processes"]["disk"][0]["disk_bytes_per_s"], 2048);
        // Without WMI's answer the drive models and the Windows version are null, nothing else changes.
        let bare = sample_fields(&fake(), None, 0).into_value();
        assert_eq!(bare["disks"]["drives"][0]["model"], Value::Null);
        assert_eq!(bare["system"]["os"], Value::Null);
        assert_eq!(bare["top_processes"]["ram"], json!([]));
    }

    #[test]
    fn limits_and_thermal_throttling_are_reported_additively() {
        use crate::pdh::CpuLimit;
        let mut m = fake();
        m.cpu_limit = Some(CpuLimit { pct: 100.0, flags: 0, reasons: vec![] });
        assert_eq!(cpu_json(&m)["limit"], json!({ "percent": 100.0, "flags": 0, "reasons": [] }), "known, not limited");
        m.cpu_limit = Some(CpuLimit { pct: 84.96, flags: 1, reasons: vec!["thermal"] });
        assert_eq!(cpu_json(&m)["limit"], json!({ "percent": 85.0, "flags": 1, "reasons": ["thermal"] }));
        // the measured reasons (cpulimit.rs): null = nothing measures it, [] = measured and nothing reached
        let cpu = cpu_json(&m);
        assert_eq!((&cpu["limit_reasons"], &cpu["limit_source"], &cpu["limiters"]), (&Value::Null, &Value::Null, &Value::Null));
        use crate::cpulimit::{Limiters, Pair};
        let smu = Limiters {
            ppt: Pair::of(Some(87.6), Some(88.0)),
            tdc: Pair::of(Some(61.0), Some(75.0)),
            edc: Pair::share(Some(60.0), None),
            source: "smu",
            origin: "hwinfo",
            ..Limiters::default()
        };
        (m.cpu_limit_reasons, m.cpu_limit_source, m.cpu_limiters) = (Some(vec!["power"]), Some("smu"), Some(smu));
        let cpu = cpu_json(&m);
        assert_eq!((&cpu["limit_reasons"], &cpu["limit_source"]), (&json!(["power"]), &json!("smu")));
        let l = &cpu["limiters"];
        assert_eq!(l["ppt"], json!({ "value_w": 87.6, "limit_w": 88.0, "percent": 99.5 }));
        assert_eq!(l["tdc"], json!({ "value_a": 61.0, "limit_a": 75.0, "percent": 81.3 }));
        assert_eq!(l["edc"], json!({ "value_a": null, "limit_a": null, "percent": 60.0 }), "a share alone");
        assert_eq!(l["temperature"], Value::Null);
        assert_eq!((&l["thermal_status"], &l["tool"]), (&json!(false), &json!("hwinfo")));
        (m.cpu_limit_reasons, m.cpu_limit_source, m.cpu_limiters) = (Some(vec!["os"]), Some("os"), None);
        let cpu = cpu_json(&m);
        assert_eq!((&cpu["limit_reasons"], &cpu["limit_source"], &cpu["limiters"]), (&json!(["os"]), &json!("os"), &Value::Null));
        m.gpus[0].sensors.limit_reasons = Some(vec![]);
        m.gpus[0].sensors.limit_source = Some("driver");
        assert_eq!(gpu_json(&m.gpus[0])["limit_reasons"], json!([]), "a card whose driver says nothing limits it");
        assert_eq!(gpu_json(&m.gpus[0])["limit_source"], "driver");
        m.gpus[0].sensors.limit_reasons = Some(vec!["power", "current"]);
        assert_eq!(gpu_json(&m.gpus[0])["limit_reasons"], json!(["power", "current"]));
        m.disk_health[0].throttle = Some("light");
        if let Some(n) = m.disk_health[0].nvme.as_mut() {
            (n.warn_temp_minutes, n.crit_temp_minutes, n.tmt1_count, n.tmt2_count) = (Some(12), Some(1), Some(7), None);
            (n.tmt1_secs, n.tmt2_secs) = (Some(3600), None);
        }
        let d = &disks_json(&m, None)["drives"][0];
        assert_eq!(d["thermal_throttle"], "light");
        let n = &d["nvme"];
        assert_eq!((n["warning_temperature_minutes"].as_u64(), n["critical_temperature_minutes"].as_u64()), (Some(12), Some(1)));
        assert_eq!(n["thermal_throttle_light_count"], 7);
        assert_eq!(n["thermal_throttle_heavy_count"], Value::Null, "all ones in the log: not reported");
        assert_eq!(n["thermal_throttle_light_s"], 3600);
        assert_eq!(n["thermal_throttle_heavy_s"], Value::Null, "a placeholder the drive put there is not reported");
        // the keys that were there before are all still there
        let cpu = cpu_json(&m);
        for k in ["name", "usage_percent", "frequency_mhz", "temperature_c", "power_w", "power_source"] {
            assert!(cpu.get(k).is_some(), "cpu.{k}");
        }
        for k in ["wear_percent", "media_errors", "written_bytes"] {
            assert!(n.get(k).is_some(), "nvme.{k}");
        }
    }

    #[test]
    fn a_battery_reports_its_health_and_unknowns_as_null() {
        let mut m = fake();
        m.battery = Battery {
            present: true,
            percent: 80,
            charging: true,
            plugged: true,
            remaining_secs: None,
            detail: Some(crate::battery::BatteryDetail { design_mwh: 50_000, full_mwh: 45_000, current_mwh: 36_000, cycles: 0, rate_mw: 12_000, voltage_mv: 12_100 }),
        };
        let b = battery_json(&m);
        assert_eq!(b["health_percent"], 90.0);
        assert_eq!(b["cycles"], Value::Null);
        assert_eq!(b["remaining_s"], Value::Null);
        assert_eq!(b["rate_mw"], 12_000);
        assert_eq!(b["plugged_in"], true);
    }

    #[test]
    fn the_watch_summary_has_min_avg_max_and_null_for_missing_values() {
        let mut s = Summary::default();
        let mut m = fake();
        s.add(&m);
        m.cpu_usage = 50.0;
        m.cpu_temp_c = None;
        m.net_down = 3000.0;
        s.add(&m);
        let v = s.to_json();
        assert_eq!(v["cpu_percent"], json!({ "min": 12.3, "avg": 31.2, "max": 50.0 }));
        assert_eq!(v["cpu_temperature_c"], json!({ "min": 55.6, "avg": 55.6, "max": 55.6 }));
        assert_eq!(v["net_down_bytes_per_s"], json!({ "min": 1235, "avg": 2117, "max": 3000 }));
        assert_eq!(v["net_up_bytes_per_s"], Value::Null, "NaN readings are skipped");
        assert_eq!(v["gpu_percent"]["max"], 77.8);
        assert_eq!(Summary::default().to_json()["cpu_percent"], Value::Null);
    }

    #[test]
    fn diagnose_measures_and_lists_findings() {
        let (code, raw, lines) = run(&["diagnose", "--seconds", "1"]);
        assert_eq!(code, 0, "{raw:?}");
        let r = lines.last().unwrap();
        assert!(r["seconds"].as_f64().unwrap() >= 0.9);
        assert!(r["memory_percent"].as_f64().unwrap() > 0.0);
        for f in r["findings"].as_array().unwrap() {
            assert!(["bad", "warn", "info"].contains(&f["level"].as_str().unwrap()), "{f}");
            assert!(f["id"].is_string() && f["apps"].is_array(), "{f}");
        }
        let f = crate::diagnose::Finding {
            id: "app",
            level: "warn",
            value: 3.96,
            of: 12.0,
            what: String::new(),
            apps: vec![crate::diagnose::AppShare { name: "x.exe".into(), pids: vec![3], value: 33.04, job: None, window: false }],
        };
        assert_eq!(
            finding_json(&f),
            json!({"id": "app", "level": "warn", "value": 4.0, "of": 12.0, "about": null,
                "apps": [{"name": "x.exe", "pids": [3], "value": 33.0, "job": null, "has_window": false}]})
        );
    }

    #[test]
    fn help_describes_the_commands() {
        let (code, _, lines) = run(&["help"]);
        assert_eq!(code, 0);
        let h = &lines[0];
        assert_eq!(h["app"], "PulseTray");
        assert_eq!(h["version"], env!("CARGO_PKG_VERSION"));
        let names: Vec<&str> = h["commands"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["snapshot", "watch", "processes", "diagnose", "help", "version"]);
        for c in h["commands"].as_array().unwrap() {
            assert!(!c["examples"].as_array().unwrap().is_empty(), "{c}");
        }
        assert_eq!(h["commands"][2]["options"][0]["choices"], json!(["cpu", "ram", "disk", "gpu"]));
        assert!(h["notes"].as_array().unwrap().len() >= 5);
    }

    #[test]
    fn option_values_are_checked_before_anything_is_measured() {
        for (args, code) in [
            (&["snapshot", "--interval", "0"][..], "invalid_value"),
            (&["snapshot", "--interval", "61"][..], "invalid_value"),
            (&["snapshot", "--top", "-1"][..], "invalid_value"),
            (&["watch", "--count", "x"][..], "invalid_value"),
            (&["processes", "--sort", "name"][..], "invalid_value"),
            (&["processes", "extra"][..], "too_many_arguments"),
            (&["snapshot", "--pid", "4"][..], "unknown_option"),
            (&["kill"][..], "unknown_command"),
        ] {
            let t0 = Instant::now();
            let (exit, _, lines) = run(args);
            assert_eq!(exit, 2, "{args:?}");
            assert_eq!(lines.len(), 1);
            assert_eq!(lines[0]["error"]["code"], code, "{args:?}");
            // Measuring takes at least its 0.5 s interval (plus the sampler's start); a usage error answers in
            // microseconds, so this leaves room for a busy test machine.
            assert!(t0.elapsed() < Duration::from_millis(500), "{args:?} measured something ({:?})", t0.elapsed());
        }
    }

    // ----------------------------------------------------------------------------- this PC (no Tauri anywhere)

    #[test]
    fn the_cli_sampler_measures_everything_on_its_second_call() {
        let mut s = Sampler::for_cli();
        s.sample(true, ALL);
        std::thread::sleep(Duration::from_millis(300));
        let m = s.sample(true, ALL);
        assert!(m.procs_sampled, "the process list is read on every call");
        assert!(m.top_mem.len() > 10, "every app is kept, not the app's top 10 ({})", m.top_mem.len());
        assert!(m.top_mem.windows(2).all(|w| w[0].mem >= w[1].mem));
        assert!(m.process_count > 0 && m.mem_total > 0 && !m.disks.is_empty());
    }

    #[test]
    fn snapshot_runs_in_process_without_any_app_around_it() {
        let t0 = Instant::now();
        let (code, raw, lines) = run(&["snapshot", "--interval", "0.2", "--top", "3"]);
        assert_eq!(code, 0, "{raw:?}");
        assert_eq!(lines.len(), 1);
        let r = &lines[0];
        assert!(raw[0].starts_with("{\"ok\":true,\"command\":\"snapshot\",\"time\":"), "{}", raw[0]);
        assert_eq!(r["interval_s"], 0.2);
        let usage = r["cpu"]["usage_percent"].as_f64().expect("a CPU load");
        assert!((0.0..=100.0).contains(&usage));
        assert!(r["memory"]["total_bytes"].as_u64().unwrap() > 0);
        assert!(!r["disks"]["volumes"].as_array().unwrap().is_empty());
        let ram = r["top_processes"]["ram"].as_array().unwrap();
        assert!(!ram.is_empty() && ram.len() <= 3);
        assert!(r["system"]["processes"].as_u64().unwrap() > 0);
        assert!(t0.elapsed() < Duration::from_secs(15), "{:?}", t0.elapsed());
    }

    #[test]
    #[ignore = "reads this machine: run with --ignored --nocapture"]
    fn live_limits_in_a_snapshot() {
        let (code, raw, lines) = run(&["snapshot", "--interval", "0.5", "--top", "0"]);
        assert_eq!(code, 0, "{raw:?}");
        let r = &lines[0];
        println!("cpu.limit = {}", r["cpu"]["limit"]);
        println!(
            "cpu.limit_reasons = {} ({})  limiters = {}  power_w = {}",
            r["cpu"]["limit_reasons"], r["cpu"]["limit_source"], r["cpu"]["limiters"], r["cpu"]["power_w"]
        );
        for g in r["gpus"].as_array().unwrap() {
            println!("gpu {} limit_reasons = {} ({})", g["name"], g["limit_reasons"], g["limit_source"]);
        }
        for d in r["disks"]["drives"].as_array().unwrap() {
            println!("drive {} thermal_throttle = {} nvme = {}", d["index"], d["thermal_throttle"], d["nvme"]);
        }
        assert!(r["cpu"]["limit"]["percent"].is_number(), "this PC has the Performance Limit counters");
    }

    #[test]
    fn processes_are_sorted_and_cut_to_top() {
        let (code, _, lines) = run(&["processes", "--sort", "ram", "--top", "5", "--interval", "0.2"]);
        assert_eq!(code, 0);
        let r = &lines[0];
        let list = r["processes"].as_array().unwrap();
        assert_eq!(list.len(), 5);
        assert!(r["total"].as_u64().unwrap() >= 5);
        let ram: Vec<u64> = list.iter().map(|p| p["ram_bytes"].as_u64().unwrap()).collect();
        assert!(ram.windows(2).all(|w| w[0] >= w[1]), "{ram:?}");
        assert!(list.iter().all(|p| !p["pids"].as_array().unwrap().is_empty()));
        let (_, _, all) = run(&["processes", "--top", "0", "--interval", "0.2"]);
        assert_eq!(all[0]["processes"].as_array().unwrap().len() as u64, all[0]["total"].as_u64().unwrap());
    }

    #[test]
    fn watch_writes_one_progress_line_per_sample_then_the_summary() {
        let (code, raw, lines) = run(&["watch", "--interval", "0.2", "--count", "3", "--top", "1"]);
        assert_eq!(code, 0, "{raw:?}");
        assert_eq!(lines.len(), 4);
        for (i, l) in lines[..3].iter().enumerate() {
            assert!(raw[i].starts_with("{\"event\":\"progress\",\"stage\":\"sample\","), "{}", raw[i]);
            assert_eq!(l["index"], i as u64 + 1);
            assert_eq!(l["count"], 3);
            assert!(l["cpu"]["usage_percent"].is_number());
        }
        let r = &lines[3];
        assert_eq!(r["samples"], 3);
        assert!(r["summary"]["cpu_percent"]["max"].is_number());
        assert!(r["duration_s"].as_f64().unwrap() >= 0.6);
    }

    #[test]
    fn ctrl_c_ends_an_endless_watch_with_the_samples_so_far() {
        let out = Collected::new();
        let interrupts = Interrupts::new();
        let argv: Vec<String> = ["watch", "--interval", "0.2", "--count", "0"].iter().map(|s| s.to_string()).collect();
        let code = std::thread::scope(|s| {
            // Ctrl+C once the first sample is out (not after a fixed time: a slow PC may need longer for it).
            s.spawn(|| {
                let until = Instant::now() + Duration::from_secs(30);
                while out.lines().is_empty() && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(10));
                }
                interrupts.interrupt();
            });
            cli_io::run(&argv, &app(), &out, &interrupts, &Mutex::new(RunState::default()))
        });
        let lines = out.objects();
        let r = lines.last().unwrap();
        assert_eq!(code, 1);
        assert_eq!(r["error"]["code"], "cancelled");
        let samples = r["samples"].as_u64().unwrap();
        assert!(samples >= 1, "{r}");
        assert_eq!(samples as usize, lines.len() - 1);
        assert!(r["summary"]["cpu_percent"].is_object());
    }

    fn watch_with(out: &Collected, args: &[&str]) -> (i32, Vec<Value>) {
        let argv: Vec<String> = ["watch", "--interval", "0.2", "--top", "0"].iter().chain(args).map(|s| s.to_string()).collect();
        let code = cli_io::run(&argv, &app(), out, &Interrupts::new(), &Mutex::new(RunState::default()));
        (code, out.objects())
    }

    #[test]
    fn an_endless_watch_stops_when_nobody_reads_its_output() {
        // The reader goes away after two samples.
        let out = Collected::closing_after(2);
        let (code, lines) = watch_with(&out, &["--count", "0"]);
        assert_eq!(code, 1);
        let r = lines.last().unwrap();
        assert_eq!(r["error"]["code"], "output_closed", "{r}");
        assert_eq!(r["samples"], 2);
        assert_eq!(lines.len(), 3, "no sample after the reader left");
        assert!(r["summary"]["cpu_percent"].is_object());
        // No reader at all from the start (no stdout, no console): it stops before measuring; the result file
        // still says why.
        let dir = std::env::temp_dir().join(format!("pulsetray-cli-closed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("r.json");
        let t0 = Instant::now();
        let (code, lines) = watch_with(&Collected::closing_after(0), &["--count", "0", "--result", file.to_str().unwrap()]);
        assert_eq!((code, lines.len()), (1, 1));
        assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", t0.elapsed());
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!((saved["error"]["code"].as_str(), saved["samples"].as_u64()), (Some("output_closed"), Some(0)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_finite_watch_without_a_reader_runs_to_its_end_only_with_a_result_file() {
        // Without a result file nobody would ever see it: it stops.
        let (code, lines) = watch_with(&Collected::closing_after(1), &["--count", "4"]);
        assert_eq!(code, 1);
        assert_eq!(lines.last().unwrap()["error"]["code"], "output_closed");
        assert_eq!(lines.last().unwrap()["samples"], 1);
        // With one, the summary has a reader: every sample is taken and the file holds the result.
        let dir = std::env::temp_dir().join(format!("pulsetray-cli-finite-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("r.json");
        let (code, lines) = watch_with(&Collected::closing_after(1), &["--count", "3", "--result", file.to_str().unwrap()]);
        assert_eq!(code, 0);
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!((saved["ok"].as_bool(), saved["samples"].as_u64()), (Some(true), Some(3)));
        assert_eq!(lines.len(), 4);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

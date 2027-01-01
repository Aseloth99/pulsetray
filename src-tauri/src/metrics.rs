use crate::battery::{self, BatteryDetail};
use crate::diskhealth::{self, DiskHealth};
use crate::gpusensors::{self, GpuSensors};
use crate::hardware::{self, GpuStatic, NpuStatic};
use crate::pdh::{CpuLimit, Pdh, PhysDisk};
use crate::procs::ProcTable;
use crate::usage::{Counters, UsageStore};
use crate::wifi::{self, WifiInfo};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use sysinfo::{
    CpuRefreshKind, DiskKind, DiskRefreshKind, Disks, MemoryRefreshKind, Networks, RefreshKind, System,
};

#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct DiskInfo {
    pub name: String,
    pub mount: String,
    pub fs: String,
    /// "SSD", "HDD" or "".
    pub kind: String,
    pub total: u64,
    pub used: u64,
}

#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Battery {
    pub present: bool,
    pub percent: u8,
    pub charging: bool,
    pub plugged: bool,
    /// Remaining seconds, if Windows can estimate it.
    pub remaining_secs: Option<u32>,
    pub detail: Option<BatteryDetail>,
}

#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct GpuNow {
    pub luid: String,
    pub name: String,
    pub usage: f32,
    pub vram_used: u64,
    pub vram_total: u64,
    pub shared_used: u64,
    pub shared_total: u64,
    /// Windows cut its power because nothing uses it (a laptop's second card): no reading is missing, there is none.
    pub asleep: bool,
    /// Clocks / temperature / fan / power, whatever the driver reports.
    pub sensors: GpuSensors,
}

/// An NPU right now (see `hardware::NpuStatic`): its load (busiest engine, like a GPU's) and memory in use.
#[derive(Serialize, Clone, Default, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NpuNow {
    pub luid: String,
    pub name: String,
    pub usage: f32,
    pub dedicated_used: u64,
    pub dedicated_total: u64,
    pub shared_used: u64,
    pub shared_total: u64,
}

#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct NetAdapterNow {
    pub name: String,
    pub ip: String,
    pub mac: String,
}

#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct ProcInfo {
    pub name: String,
    pub cpu: f32,
    pub mem: u64,
    /// Disk I/O in bytes per second (read + write).
    pub disk: f64,
    /// Of `disk`: bytes read / written per second.
    pub disk_read: f64,
    pub disk_write: f64,
    pub gpu: f32,
    /// Load on the NPU (0 on a PC without one).
    pub npu: f32,
    pub count: u32,
    /// Every process of this name (the list groups them), for "open file location" / "end task".
    pub pids: Vec<u32>,
}

/// The GPU app list of one adapter (`luid` as in `gpus`): what the app list's per-GPU tabs show.
#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct AdapterProcs {
    pub luid: String,
    pub procs: Vec<ProcInfo>,
}

/// How many apps each "top apps" list carries: the tile shows 5 (3 in the classic view) and more when its
/// column has room to spare.
const TOP_APPS: usize = 10;

#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Metrics {
    /// When this sample was taken (ms since the epoch): the charts are drawn against it.
    pub ts_ms: u64,
    // CPU
    pub cpu_name: String,
    pub cpu_cores: usize,
    pub cpu_physical: usize,
    pub cpu_usage: f32,
    pub cpu_per_core: Vec<f32>,
    /// Clock of every logical processor (MHz), same order as `cpu_per_core`; empty while the popup is closed.
    pub cpu_core_mhz: Vec<u32>,
    pub cpu_freq_mhz: u64,
    pub cpu_temp_c: Option<f32>,
    pub cpu_power_w: Option<f32>,
    /// Where the CPU temperature / power came from: "acpi" / "meter" (Windows), "afterburner" / "hwinfo" (a
    /// monitoring tool that is running), "lhm" (sensor support, lhm.rs), "" = none.
    pub cpu_temp_src: &'static str,
    pub cpu_power_src: &'static str,
    /// How far Windows lets the CPU run and why not further (pdh.rs `CpuLimit`; its `reasons` are empty while nothing
    /// limits it); `None` where Windows has no such counters.
    pub cpu_limit: Option<CpuLimit>,
    /// Why the CPU runs below full speed, from a measured source only (cpulimit.rs): "power", "current", "thermal",
    /// "os"; empty: the source shows no limit reached; None: nothing measures it on this PC.
    pub cpu_limit_reasons: Option<Vec<&'static str>>,
    /// Where `cpu_limit_reasons` comes from: "smu" (the AMD firmware's limiters), "msr" (the CPU's throttle status
    /// bits), "os" (Windows' counters); None with it.
    pub cpu_limit_source: Option<&'static str>,
    /// The measured limiters themselves (value / limit of PPT, TDC, EDC, temperature), for the tooltip.
    pub cpu_limiters: Option<crate::cpulimit::Limiters>,
    // Memory
    pub mem_total: u64,
    pub mem_used: u64,
    pub mem_available: u64,
    pub mem_cached: u64,
    /// Changed memory waiting to be written to disk (0 when the counter is missing). Not part of `mem_used`.
    pub mem_modified: u64,
    pub commit_used: u64,
    pub commit_limit: u64,
    pub swap_total: u64,
    pub swap_used: u64,
    // Network (rates in bytes/s, totals in bytes)
    pub net_down: f64,
    pub net_up: f64,
    pub net_boot_down: u64,
    pub net_boot_up: u64,
    pub net_session_down: u64,
    pub net_session_up: u64,
    pub net_today_down: u64,
    pub net_today_up: u64,
    pub net_adapter: Option<NetAdapterNow>,
    // Disk
    pub disk_read: f64,
    pub disk_write: f64,
    pub disk_active: f32,
    pub disks: Vec<DiskInfo>,
    /// Activity of every physical disk (what `disk_active` / `disk_read` / `disk_write` add up); empty where
    /// Windows has no per-disk counters.
    pub phys_disks: Vec<PhysDisk>,
    /// Temperature / wear per physical drive (see diskhealth.rs); refreshed every 30 s while on screen.
    pub disk_health: Vec<DiskHealth>,
    // GPU / battery / Wi-Fi / processes / system
    pub gpus: Vec<GpuNow>,
    /// `gpus` was read in this very sample, sensors included (the History page counts only such readings).
    #[serde(skip)]
    pub gpus_fresh: bool,
    /// `gpus` is an old reading (nothing asked for the GPUs lately): the charts leave it out.
    #[serde(skip)]
    pub gpus_stale: bool,
    /// Graphics cards that are in the PC but switched off in Windows (hardware.rs `disabled_gpus`), by name.
    pub gpus_off: Vec<String>,
    /// The NPUs (empty on a PC without one: the NPU tile is not shown then).
    pub npus: Vec<NpuNow>,
    pub battery: Battery,
    pub wifi: Option<WifiInfo>,
    /// Is there a Wi-Fi adapter at all? Known even while the Wi-Fi tile is off and `wifi` is not read.
    pub wifi_present: bool,
    /// Frames per second of the app in front; only while the mini gauge shows FPS (see fps.rs).
    pub fps: Option<crate::fps::FpsReading>,
    pub top_cpu: Vec<ProcInfo>,
    pub top_mem: Vec<ProcInfo>,
    pub top_disk: Vec<ProcInfo>,
    pub top_gpu: Vec<ProcInfo>,
    /// `top_gpu` per adapter, in the order of `gpus`; only with two or more GPUs (empty otherwise).
    pub top_gpu_by_adapter: Vec<AdapterProcs>,
    /// The apps using the NPU, busiest first (only apps with some load; empty without an NPU).
    pub top_npu: Vec<ProcInfo>,
    /// The top lists were measured in this sample (they cover the time since the previous measurement).
    #[serde(skip)]
    pub procs_sampled: bool,
    /// ... and the per-app GPU load in them is current (the GPU counters only run while something shows them).
    #[serde(skip)]
    pub procs_gpu_fresh: bool,
    pub process_count: u32,
    pub thread_count: u32,
    pub handle_count: u32,
    pub uptime_secs: u64,
    /// When the PC was started (unix seconds; 0 = not known): the "since boot" network totals count from then.
    pub boot_time: u64,
    /// Sensor support (lhm.rs): whether it runs and which set-up this PC has. Its readings are not here: they
    /// fill the gaps of the values above (CPU temperature and power, the GPUs' sensors, the drives' temperatures).
    pub sensors: crate::lhm::Report,
    /// The drive Windows is on; only while the mini gauge shows the disk (filled in by the sampler loop).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sys_drive: Option<DriveSpace>,
    /// Every app, busiest first; only while the Apps page is open (it gets the list in an event of its own).
    #[serde(skip)]
    pub all_apps: Option<Vec<ProcInfo>>,
}

/// What the UI currently shows. Everything that isn't on screen is simply not measured:
/// the process list, GPU counters and battery IOCTLs are the expensive parts.
#[derive(Clone, Copy, Default)]
pub struct Features {
    pub processes: bool,
    pub gpu: bool,
    /// The NPU tile is on screen (its load comes from the same counters as the GPU's).
    pub npu: bool,
    pub battery: bool,
    pub wifi: bool,
    pub ping: bool,
    /// An alert is switched on: drive space, commit and drive health are also read while the popup is closed.
    pub alerts: bool,
    /// The CSV log is on (csvlog.rs): what limits the CPU is also read while the popup is closed.
    pub log: bool,
    /// The Apps page is open: every app, on every tick (`Metrics::all_apps`).
    pub all_apps: bool,
    /// The history is kept (longhist.rs): the GPUs are read every 10 s even when nothing shows them.
    pub history: bool,
}

/// A GPU reading older than this is not drawn as if it were now.
const GPUS_STALE: Duration = Duration::from_secs(15);

/// Slower-changing / costlier values, refreshed on their own cadence and reused in between.
#[derive(Default)]
struct Cache {
    disks: Vec<DiskInfo>,
    disk_health: Vec<DiskHealth>,
    disk_health_read: bool,
    /// When `disk_health` was read: the next read tells from it whether a drive slows down because of heat now.
    disk_health_at: Option<Instant>,
    disk_read: f64,
    disk_write: f64,
    disk_active: f32,
    phys_disks: Vec<PhysDisk>,
    cpu_freq: u64,
    /// Task Manager's CPU load (total and per logical processor), when the counters exist.
    cpu_busy: Option<f32>,
    core_busy: Vec<f32>,
    core_mhz: Vec<u32>,
    /// Page file (total, in use), bytes.
    pagefile: Option<(u64, u64)>,
    /// The modified page list, bytes (None: no counter, `mem_used` stays sysinfo's).
    mem_modified: Option<u64>,
    cpu_temp: Option<f32>,
    cpu_power: Option<f32>,
    cpu_temp_src: &'static str,
    cpu_power_src: &'static str,
    cpu_limit: Option<CpuLimit>,
    /// The CPU's limiters from Sensor Support and HWiNFO together (cpulimit.rs `merge`).
    cpu_limiters: Option<crate::cpulimit::Limiters>,
    gpus: Vec<GpuNow>,
    /// When `gpus` was last read with its sensors, and whether that was in this sample.
    gpus_at: Option<Instant>,
    gpus_fresh: bool,
    npus: Vec<NpuNow>,
    /// The last answer of LibreHardwareMonitor (copied every tick, see lhm.rs).
    sensors: crate::lhm::Report,
    gpu_pids: HashMap<u32, f32>,
    /// The same per listed adapter (see `adapter_pids`); empty with fewer than two GPUs.
    gpu_adapter_pids: Vec<(String, HashMap<u32, f32>)>,
    /// Per-process load on the NPUs (read with the GPU counters).
    npu_pids: HashMap<u32, f32>,
    battery_detail: Option<BatteryDetail>,
    wifi: Option<WifiInfo>,
    wifi_present: bool,
    wifi_probed: bool,
    perf: (u32, u32, u32, u64, u64, u64),
    top_cpu: Vec<ProcInfo>,
    top_mem: Vec<ProcInfo>,
    top_disk: Vec<ProcInfo>,
    top_gpu: Vec<ProcInfo>,
    top_gpu_by_adapter: Vec<AdapterProcs>,
    top_npu: Vec<ProcInfo>,
    procs_sampled: bool,
    procs_gpu_fresh: bool,
    all_apps: Option<Vec<ProcInfo>>,
    /// When the per-process GPU loads were last read.
    gpu_pids_at: Option<Instant>,
}

pub struct Sampler {
    sys: System,
    networks: Networks,
    disks: Disks,
    pdh: Option<Pdh>,
    gpus: Vec<GpuStatic>,
    /// Cards that are switched off in Windows; asked again together with `gpus`.
    gpus_off: Vec<String>,
    /// The cards' places in the device tree by LUID (see `hardware::asleep`).
    gpu_devices: Vec<(String, u32)>,
    /// NPUs ("Neural processors"); listed again together with the GPUs (see `gpu_list_stale`).
    npus: Vec<NpuStatic>,
    usage: UsageStore,
    /// When the PC was started (unix seconds), read once: "now minus the uptime" wobbles by a second between readings.
    boot_time: u64,
    session: (u64, u64),
    last: Instant,
    last_save: Instant,
    /// When the disk I/O counters were last refreshed (they only refresh while the popup is open).
    last_disk: Instant,
    /// Per-process CPU / memory / disk (one system call, see procs.rs).
    procs: ProcTable,
    /// Every NVIDIA adapter name DXGI reported (NVML devices are matched against it).
    nvidia_names: Vec<String>,
    /// The adapter LUIDs the GPU counters listed on the previous read (see `gpu_list_stale`).
    counter_luids: Option<HashSet<String>>,
    /// Earliest moment the adapter list may be read again, and how long to wait after a read that changed nothing.
    gpu_relist_at: Instant,
    gpu_relist_wait: Duration,
    cpu_temp_filter: StaticSensor,
    tick: u64,
    cache: Cache,
    physical_cores: usize,
    /// The command line (cli.rs, `for_cli`): every rate-based part (processes, GPU counters, PDH, disk I/O) is
    /// measured on every call, as if each tick were the one the slow parts run on, so two calls are enough for every
    /// rate. What asks the drives themselves goes by the clock instead (`CLI_STORAGE_EVERY`, `CLI_HEALTH_EVERY`).
    every_tick: bool,
    /// How many apps each top list keeps (`TOP_APPS`; the command line keeps them all).
    top_apps: usize,
    /// The command line only: when volume capacity and drive health were last read (`None`: not yet).
    cli_storage_at: Option<Instant>,
    cli_health_at: Option<Instant>,
    /// The app reads volume capacity and drive health in the background (see `Slow`).
    slow_volumes: Slow<Vec<DiskInfo>>,
    slow_health: Slow<Vec<DiskHealth>>,
}

/// The command line reads volume capacity and file systems at most this often, the app's on-screen cadence: a
/// `watch` every 0.2 s must not ask every drive five times a second. The first call always reads them.
const CLI_STORAGE_EVERY: Duration = Duration::from_secs(15);
/// The same for drive temperature and wear (an IOCTL to every physical drive).
const CLI_HEALTH_EVERY: Duration = Duration::from_secs(30);

/// Is a part read by the clock due (never read, or `every` has passed)? If so, its time is now.
fn due(at: &mut Option<Instant>, every: Duration) -> bool {
    let now = Instant::now();
    if at.is_some_and(|t| now.saturating_duration_since(t) < every) {
        return false;
    }
    *at = Some(now);
    true
}

/// A reading that can take seconds (a sleeping hard disk that has to spin up, a network drive that is gone, a busy
/// drive): made on a thread of its own, so a tick never waits for it. One at a time; the answer is picked up by a
/// later tick.
struct Slow<T>(Option<std::sync::mpsc::Receiver<T>>);

impl<T: Send + 'static> Slow<T> {
    fn start(&mut self, read: impl FnOnce() -> T + Send + 'static) {
        if self.0.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        if std::thread::Builder::new().spawn(move || drop(tx.send(read()))).is_ok() {
            self.0 = Some(rx);
        }
    }

    /// The answer, once. A reading that died without one makes room for the next.
    fn take(&mut self) -> Option<T> {
        let answer = self.0.as_ref()?.try_recv();
        if !matches!(answer, Err(std::sync::mpsc::TryRecvError::Empty)) {
            self.0 = None;
        }
        answer.ok()
    }
}

/// The volumes with their size and file system, one per mount point.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DriveSpace {
    pub name: String,
    pub free: u64,
    pub total: u64,
}

/// "C:"
pub fn system_drive() -> String {
    std::env::var("SystemDrive").ok().filter(|d| d.len() == 2).unwrap_or_else(|| "C:".into())
}

/// Free space of the system drive only: a few microseconds, and no other drive is woken for it.
pub fn system_drive_space() -> Option<DriveSpace> {
    use windows::{Win32::Storage::FileSystem::GetDiskFreeSpaceExW, core::HSTRING};
    let name = system_drive();
    let (mut free, mut total) = (0, 0);
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(format!("{name}\\")), Some(&mut free), Some(&mut total), None) }.ok()?;
    (total > 0).then_some(DriveSpace { name, free, total })
}

fn volumes(list: &Disks) -> Vec<DiskInfo> {
    let mut out: Vec<DiskInfo> = Vec::new();
    for d in list.list() {
        let mount = d.mount_point().to_string_lossy().to_string();
        let total = d.total_space();
        if total == 0 || out.iter().any(|x| x.mount == mount) {
            continue;
        }
        out.push(DiskInfo {
            name: d.name().to_string_lossy().to_string(),
            mount,
            fs: d.file_system().to_string_lossy().to_string(),
            kind: match d.kind() {
                DiskKind::SSD => "SSD",
                DiskKind::HDD => "HDD",
                _ => "",
            }
            .to_string(),
            total,
            used: total.saturating_sub(d.available_space()),
        });
    }
    out
}

/// Two drive health reads further apart than this are not compared: a drive's thermal-management time that grew
/// between them may have grown long ago, not "now". Reads are 30 s apart on screen and 60 s in the background (with
/// the alerts on), so those are compared; a popup opened again after a longer pause starts over instead of showing a
/// slowdown from minutes ago.
const HEALTH_COMPARE_MAX: Duration = Duration::from_secs(75);

/// Reads every drive's health, and tells from the previous read (when it is recent) which drives slowed themselves
/// down because of heat in between (diskhealth.rs `mark_throttling`).
fn refresh_health(c: &mut Cache) {
    keep_health(c, diskhealth::read_all());
}

fn keep_health(c: &mut Cache, mut fresh: Vec<DiskHealth>) {
    let recent = c.disk_health_at.is_some_and(|t| t.elapsed() <= HEALTH_COMPARE_MAX);
    diskhealth::mark_throttling(&mut fresh, recent.then_some(c.disk_health.as_slice()));
    c.disk_health = fresh;
    c.disk_health_read = true;
    c.disk_health_at = Some(Instant::now());
}

/// Disk I/O counted over a span this long is not shown as a rate. The app refreshes the counters only while the
/// popup is open, so after a long gap a first reading would squeeze minutes of I/O into a few seconds. The command
/// line refreshes them on every call: its span is always exact (`watch --interval 10`), so it is never stale.
fn disk_span_stale(dt: f64, every_tick: bool) -> bool {
    !every_tick && dt > 5.0
}

/// ACPI thermal zones on some desktop boards are constants (a fixed 27.8 °C, say). A real CPU sensor never
/// reports the exact same value for minutes while the PC is in use, so after a long unchanged run the
/// reading is dropped for the rest of the session instead of showing a fake temperature.
struct StaticSensor {
    last: f32,
    run: u32,
    dead: bool,
}

impl StaticSensor {
    /// Visible seconds of an identical reading before it is judged to be a constant.
    const LIMIT: u32 = 300;

    fn new() -> Self {
        Self { last: f32::NAN, run: 0, dead: false }
    }

    fn filter(&mut self, v: Option<f32>) -> Option<f32> {
        if self.dead {
            return None;
        }
        let v = v?;
        if v == self.last {
            self.run += 1;
        } else {
            self.last = v;
            self.run = 0;
        }
        if self.run >= Self::LIMIT {
            self.dead = true;
            return None;
        }
        Some(v)
    }
}

/// The adapter list (LUIDs) is read from DXGI once at start-up, but a card gets a new LUID when its driver is
/// installed or reset while the PC runs, and adapters come and go (virtual displays, an eGPU). The counters
/// then name LUIDs the list does not know, and the card reads 0 % / 0 B until the program is restarted.
/// The list is stale when the counters' LUID set changed since the last read (`seen` = None on the first
/// one) or when a listed card has no counters at all (`all_listed` = false).
fn gpu_list_stale(seen: Option<&HashSet<String>>, now: &HashSet<String>, all_listed: bool) -> bool {
    seen.is_some_and(|s| s != now) || !all_listed
}

/// Does every adapter of the list have counters (under its own LUID or an alias)?
fn all_have_counters(gpus: &[GpuStatic], ids: &HashSet<String>) -> bool {
    gpus.iter().all(|g| ids.contains(&g.luid) || g.alias_luids.iter().any(|a| ids.contains(a)))
}

fn nvidia_names_of(gpus: &[GpuStatic]) -> Vec<String> {
    gpus.iter().filter(|g| g.name.to_lowercase().contains("nvidia")).map(|g| g.name.clone()).collect()
}

/// A re-read that finds the same list is repeated less and less often (an adapter that never gets counters
/// must not keep a sleeping laptop dGPU busy); one that finds a new list is checked again after the minimum.
const GPU_RELIST_MIN: Duration = Duration::from_secs(30);
const GPU_RELIST_MAX: Duration = Duration::from_secs(600);

/// Read the adapter list from DXGI again (see `gpu_list_stale`): the new list (None if it is the same, or empty
/// because the driver is still coming up; `off`: a card was switched off, so an empty list is the truth) and how long to
/// wait before the next re-read.
fn relist_gpus(current: &[GpuStatic], wait: Duration, off: bool) -> (Option<Vec<GpuStatic>>, Duration) {
    let fresh = hardware::dxgi_gpus();
    let same = fresh.iter().map(|g| &g.luid).eq(current.iter().map(|g| &g.luid));
    let wait = if same { (wait * 2).min(GPU_RELIST_MAX) } else { GPU_RELIST_MIN };
    (if same || (fresh.is_empty() && !off) { None } else { Some(fresh) }, wait)
}

/// The CPU temperature and where it comes from. A running Afterburner / HWiNFO first (read every tick), then
/// LibreHardwareMonitor (asked every few seconds): all three know the real die temperature. Windows' own ACPI
/// zone is only the fallback.
fn pick_cpu_temp(ext: Option<(f32, &'static str)>, lhm: Option<f32>, win: Option<f32>) -> (Option<f32>, &'static str) {
    match (ext, lhm) {
        (Some((t, src)), _) => (Some(t), src),
        (None, Some(t)) => (Some(t), "lhm"),
        (None, None) => (win, if win.is_some() { "acpi" } else { "" }),
    }
}

/// The CPU package power and where it comes from: a running Afterburner / HWiNFO, then Windows' own energy meter
/// (Intel), then sensor support (LibreHardwareMonitor: AMD too) only where neither has one. All of them read the
/// same package counter, so one value is shown, never two.
fn pick_cpu_power(ext: Option<(f32, &'static str)>, meter: Option<f32>, lhm: Option<f32>) -> (Option<f32>, &'static str) {
    match (ext, meter, lhm) {
        (Some((w, src)), _, _) => (Some(w), src),
        (None, Some(w), _) => (Some(w), "meter"),
        (None, None, Some(w)) => (Some(w), "lhm"),
        (None, None, None) => (None, ""),
    }
}

/// LibreHardwareMonitor's GPU readings fill what the driver did not give for the same card (the driver's own
/// values stay), and each reading is marked with the adapter it was matched to (see `lhm::match_gpus`).
fn fill_gpu_sensors(gpus: &mut [GpuNow], sensors: &mut crate::lhm::Sensors) {
    if sensors.gpus.is_empty() {
        return;
    }
    let app: Vec<String> = gpus.iter().map(|g| g.name.clone()).collect();
    let theirs: Vec<String> = sensors.gpus.iter().map(|g| g.name.clone()).collect();
    for (g, hit) in gpus.iter_mut().zip(crate::lhm::match_gpus(&app, &theirs)) {
        let Some(r) = hit.and_then(|i| sensors.gpus.get_mut(i)) else { continue };
        r.luid = Some(g.luid.clone());
        let s = &mut g.sensors;
        s.temp_c = s.temp_c.or(r.temp_c);
        // a fan the driver gives as a share already shows: no second reading of the same fan
        if s.fan_pct.is_none() {
            s.fan_rpm = s.fan_rpm.or(r.fan_rpm);
        }
        s.power_w = s.power_w.or(r.power_w);
        s.core_mhz = s.core_mhz.or(r.core_mhz);
        s.mem_mhz = s.mem_mhz.or(r.mem_mhz);
    }
}

/// Drive temperatures from LibreHardwareMonitor where Windows gave none: matched by model (`lhm::match_drives`,
/// never guessed) to the app's drives (`drives`: physical index, model). A drive Windows reads keeps its own
/// value; a drive Windows does not answer for at all (a USB bridge) gets an entry with the temperature alone.
pub fn fill_drive_temps(health: &mut Vec<DiskHealth>, drives: &[(u32, String)], lhm: &[crate::lhm::DriveReading]) {
    if lhm.is_empty() || drives.is_empty() {
        return;
    }
    let app: Vec<String> = drives.iter().map(|(_, m)| m.clone()).collect();
    let theirs: Vec<String> = lhm.iter().map(|d| d.name.clone()).collect();
    let round = |v: Option<f32>| v.filter(|t| t.is_finite()).map(|t| t.round() as i16);
    let mut added = false;
    for ((index, _), hit) in drives.iter().zip(crate::lhm::match_drives(&app, &theirs)) {
        let Some(r) = hit.and_then(|i| lhm.get(i)) else { continue };
        match health.iter_mut().find(|h| h.index == *index) {
            Some(h) if h.temp_c.is_none() => {
                h.temp_c = round(Some(r.temp_c));
                h.warn_c = h.warn_c.or(round(r.warn_c));
                h.crit_c = h.crit_c.or(round(r.crit_c));
            }
            Some(_) => {}
            None => {
                health.push(DiskHealth {
                    index: *index,
                    temp_c: round(Some(r.temp_c)),
                    warn_c: round(r.warn_c),
                    crit_c: round(r.crit_c),
                    nvme: None,
                    status: String::new(),
                    throttle: None,
                });
                added = true;
            }
        }
    }
    if added {
        health.sort_by_key(|h| h.index);
    }
}

/// Reading a GPU's sensors (NVML, D3DKMT) can wake a sleeping laptop dGPU and keep it awake, which costs
/// battery. An adapter with no load and nothing allocated is idle, so leave it alone until it has work.
/// Has Windows cut this card's power? With more than one adapter for a card all of them have to sleep.
fn asleep(devices: &[(String, u32)], g: &GpuStatic) -> bool {
    let mut of_card = devices.iter().filter(|(l, _)| *l == g.luid || g.alias_luids.contains(l)).peekable();
    of_card.peek().is_some() && of_card.all(|(_, inst)| hardware::asleep(*inst))
}

fn worth_probing(usage: f32, dedicated_used: u64) -> bool {
    usage > 0.0 || dedicated_used > 0
}

/// The per-process loads from the counters' per-adapter list, split into GPU work (every adapter that is not an
/// NPU, also ones the GPU list doesn't know yet) and NPU work; each is the busiest engine the process uses there
/// (see `pdh::engine_loads`). Task Manager keeps the two apart too: an app running a model on the NPU isn't busy
/// on the GPU.
fn split_pids(by_adapter: &crate::pdh::AdapterPids, npus: &[NpuStatic]) -> (HashMap<u32, f32>, HashMap<u32, f32>) {
    let (mut gpu, mut npu): (HashMap<u32, f32>, HashMap<u32, f32>) = (HashMap::new(), HashMap::new());
    for (luid, pids) in by_adapter {
        let into = if npus.iter().any(|n| &n.luid == luid) { &mut npu } else { &mut gpu };
        for (&pid, &v) in pids {
            let e = into.entry(pid).or_default();
            *e = e.max(v);
        }
    }
    (gpu, npu)
}

/// The NPUs with what the counters say about them (no counters yet: 0 % and nothing in use).
fn npus_now(npus: &[NpuStatic], counters: &HashMap<String, crate::pdh::GpuCounters>) -> Vec<NpuNow> {
    npus.iter()
        .map(|n| {
            let k = counters.get(&n.luid).copied().unwrap_or_default();
            NpuNow {
                luid: n.luid.clone(),
                name: n.name.clone(),
                usage: k.usage,
                dedicated_used: k.dedicated_used,
                dedicated_total: n.dedicated_total,
                shared_used: k.shared_used,
                shared_total: n.shared_total,
            }
        })
        .collect()
}

/// The apps that use the NPU, busiest first, at most `keep` (like every top list); the ones that don't are left out.
fn npu_tops(all: &[ProcInfo], keep: usize) -> Vec<ProcInfo> {
    let mut v: Vec<ProcInfo> = all.iter().filter(|p| p.npu > 0.0).cloned().collect();
    v.sort_by(|a, b| b.npu.total_cmp(&a.npu));
    v.truncate(keep);
    v
}

/// Virtual / non-physical interfaces would double count traffic (WSL, VMs, VPN taps, Bluetooth PAN).
fn is_virtual(name: &str) -> bool {
    let n = name.to_lowercase();
    [
        "loopback", "vethernet", "hyper-v", "virtualbox", "vmware", "wsl", "bluetooth", "tap-", "pseudo",
        "miniport", "isatap", "teredo", "nordlynx", "wireguard", "wintun", "openvpn", "tailscale",
        "zerotier", "anyconnect", "warp", "vpn",
    ]
    .iter()
    .any(|k| n.contains(k))
}

/// Filter drivers (the Windows filtering platform, traffic shaping such as cFosSpeed, packet capture, QoS) are
/// listed as interfaces of their own, "<adapter>-<filter name>-0000", with the adapter's own counters. Counted
/// next to the adapter, the same traffic came out two or three times too high (speed, today, this session).
fn is_filter_layer(name: &str, all: &[&str]) -> bool {
    let b = name.as_bytes();
    if b.len() < 6 || b[b.len() - 5] != b'-' || !b[b.len() - 4..].iter().all(u8::is_ascii_digit) {
        return false;
    }
    let base = &name[..name.len() - 5];
    all.iter().any(|a| *a != name && base.len() > a.len() && base.starts_with(a) && base.as_bytes()[a.len()] == b'-')
}

impl Sampler {
    pub fn new(data_dir: Option<PathBuf>) -> Self {
        let sys = System::new_with_specifics(
            RefreshKind::nothing()
                .with_cpu(CpuRefreshKind::everything())
                .with_memory(MemoryRefreshKind::everything()),
        );
        let npus = hardware::npus();
        let gpus = hardware::without_npus(hardware::dxgi_gpus(), &npus);
        let nvidia_names = nvidia_names_of(&gpus);
        // The NPU tile (and its place in Settings) is known before the first counter read.
        let disks = Disks::new_with_refreshed_list_specifics(DiskRefreshKind::everything());
        let cache = Cache { npus: npus_now(&npus, &HashMap::new()), disks: volumes(&disks), ..Cache::default() };
        Self {
            sys,
            networks: Networks::new_with_refreshed_list(),
            disks,
            pdh: Pdh::new(),
            gpus,
            gpus_off: hardware::disabled_gpus(),
            gpu_devices: hardware::gpu_devices(),
            npus,
            usage: UsageStore::load(data_dir),
            boot_time: System::boot_time(),
            session: (0, 0),
            last: Instant::now(),
            last_save: Instant::now(),
            last_disk: Instant::now(),
            procs: ProcTable::default(),
            nvidia_names,
            counter_luids: None,
            gpu_relist_at: Instant::now(),
            gpu_relist_wait: GPU_RELIST_MIN,
            cpu_temp_filter: StaticSensor::new(),
            tick: 0,
            cache,
            physical_cores: System::physical_core_count().unwrap_or(0),
            every_tick: false,
            top_apps: TOP_APPS,
            cli_storage_at: None,
            cli_health_at: None,
            slow_volumes: Slow(None),
            slow_health: Slow(None),
        }
    }

    /// For the command line (cli.rs): no data folder (nothing is written, today's network total is not kept), every
    /// rate-based part measured on every call (a rate then spans exactly the time between two calls), volume capacity
    /// and drive health on the first call and then by the clock, and every app in the top lists. Called with
    /// `visible` = true.
    pub fn for_cli() -> Self {
        Self { every_tick: true, top_apps: usize::MAX, ..Self::new(None) }
    }

    /// `visible` = popup is open. Hidden, only what the charts' history and the tray tooltip need is measured
    /// (no process list, Wi-Fi or system counters).
    pub fn sample(&mut self, visible: bool, f: Features) -> Metrics {
        self.tick += 1;
        let tick = self.tick;
        let now = Instant::now();
        let dt = now.duration_since(self.last).as_secs_f64().max(0.001);
        self.last = now;

        self.sys.refresh_memory();
        // Re-listing the interfaces is the costly part; counters alone are enough between re-lists.
        self.networks.refresh(tick % 30 == 1);

        // --- network (always: tooltip + daily totals)
        let (mut rx, mut tx, mut boot_rx, mut boot_tx) = (0u64, 0u64, 0u64, 0u64);
        // What Windows has counted per adapter: kept with today's totals (usage.rs).
        let mut counted = Counters { boot_time: self.boot_time, ..Default::default() };
        let mut best: Option<(u64, NetAdapterNow)> = None;
        let names: Vec<&str> = self.networks.keys().map(|n| n.as_str()).collect();
        for (name, data) in self.networks.iter() {
            if is_virtual(name) || is_filter_layer(name, &names) {
                continue;
            }
            rx += data.received();
            tx += data.transmitted();
            boot_rx += data.total_received();
            boot_tx += data.total_transmitted();
            counted.adapters.insert(name.clone(), (data.total_received(), data.total_transmitted()));
            if visible {
                if let Some(ip) = data.ip_networks().iter().find(|n| n.addr.is_ipv4()) {
                    // Lifetime traffic keeps the choice stable (per-tick traffic would flip between near-ties).
                    let score = data.total_received().saturating_add(data.total_transmitted()).max(1);
                    if best.as_ref().is_none_or(|(s, _)| score > *s) {
                        best = Some((
                            score,
                            NetAdapterNow {
                                name: name.clone(),
                                ip: ip.addr.to_string(),
                                mac: data.mac_address().to_string(),
                            },
                        ));
                    }
                }
            }
        }
        self.session.0 += rx;
        self.session.1 += tx;
        self.usage.record(rx, tx, counted);
        if self.last_save.elapsed() > Duration::from_secs(30) {
            self.usage.save();
            self.last_save = Instant::now();
        }

        self.sample_details(tick, f, visible);
        // sysinfo's own CPU counter visits the cores one after the other and waits for its turn on each: on a PC at 100 %
        // that took 3 to 4 seconds a tick, and the charts got gaps. Windows' counters (pdh.rs) answer in under a
        // millisecond, so it only stands in where they are missing (their first reading has no rate yet: two ticks).
        let counted_by_windows = self.cache.cpu_busy.is_some() && self.cache.core_busy.len() == self.sys.cpus().len();
        if !counted_by_windows && (self.pdh.is_none() || tick > 2) {
            self.sys.refresh_cpu_usage();
        }
        let procs_sampled = std::mem::take(&mut self.cache.procs_sampled);
        let all_apps = self.cache.all_apps.take();

        let cpus = self.sys.cpus();
        let c = &self.cache;
        let per_core = if c.core_busy.len() == cpus.len() {
            c.core_busy.clone()
        } else {
            cpus.iter().map(|c| c.cpu_usage()).collect()
        };
        let core_mhz = if c.core_mhz.len() == per_core.len() { c.core_mhz.clone() } else { Vec::new() };
        let (swap_total, swap_used) = c.pagefile.unwrap_or_else(|| (self.sys.total_swap(), self.sys.used_swap()));
        let mut gpus = c.gpus.clone();
        let mut sensors = c.sensors.clone();
        fill_gpu_sensors(&mut gpus, &mut sensors.sensors);
        let (cpu_limit_reasons, cpu_limit_source) = crate::cpulimit::decide(
            c.cpu_limiters.as_ref(),
            c.cpu_limit.as_ref().map(|l| !l.reasons.is_empty()),
        );
        Metrics {
            ts_ms: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0),
            cpu_name: cpus.first().map(|c| c.brand().trim().to_string()).unwrap_or_default(),
            cpu_cores: cpus.len(),
            cpu_physical: if self.physical_cores > 0 { self.physical_cores } else { cpus.len() },
            cpu_usage: c.cpu_busy.unwrap_or_else(|| self.sys.global_cpu_usage()),
            cpu_per_core: per_core,
            cpu_core_mhz: core_mhz,
            cpu_freq_mhz: c.cpu_freq,
            cpu_temp_c: c.cpu_temp,
            cpu_power_w: c.cpu_power,
            cpu_temp_src: c.cpu_temp_src,
            cpu_power_src: c.cpu_power_src,
            cpu_limit: c.cpu_limit.clone(),
            cpu_limit_reasons,
            cpu_limit_source,
            cpu_limiters: c.cpu_limiters.filter(|_| cpu_limit_source.is_some_and(|s| s != "os")),
            mem_total: self.sys.total_memory(),
            mem_used: match c.mem_modified {
                Some(modified) => ram_in_use(self.sys.total_memory(), self.sys.available_memory(), modified),
                None => self.sys.used_memory(),
            },
            mem_available: self.sys.available_memory(),
            mem_cached: c.perf.5,
            mem_modified: c.mem_modified.unwrap_or(0),
            commit_used: c.perf.3,
            commit_limit: c.perf.4,
            swap_total,
            swap_used,
            net_down: rx as f64 / dt,
            net_up: tx as f64 / dt,
            net_boot_down: boot_rx,
            net_boot_up: boot_tx,
            net_session_down: self.session.0,
            net_session_up: self.session.1,
            net_today_down: self.usage.today.rx,
            net_today_up: self.usage.today.tx,
            net_adapter: best.map(|(_, a)| a),
            disk_read: c.disk_read,
            disk_write: c.disk_write,
            disk_active: c.disk_active,
            disks: c.disks.clone(),
            phys_disks: c.phys_disks.clone(),
            disk_health: c.disk_health.clone(),
            gpus,
            gpus_fresh: c.gpus_fresh,
            gpus_stale: c.gpus_at.is_some_and(|t| t.elapsed() > GPUS_STALE),
            gpus_off: self.gpus_off.clone(),
            npus: c.npus.clone(),
            battery: read_battery(c.battery_detail.clone()),
            wifi: c.wifi.clone(),
            wifi_present: c.wifi_present,
            fps: None, // filled in by the sampler loop when the gauge shows it
            sys_drive: None,
            top_cpu: c.top_cpu.clone(),
            top_mem: c.top_mem.clone(),
            top_disk: c.top_disk.clone(),
            top_gpu: c.top_gpu.clone(),
            top_gpu_by_adapter: c.top_gpu_by_adapter.clone(),
            top_npu: c.top_npu.clone(),
            procs_sampled,
            procs_gpu_fresh: procs_sampled && c.procs_gpu_fresh,
            process_count: c.perf.0,
            thread_count: c.perf.1,
            handle_count: c.perf.2,
            uptime_secs: System::uptime(),
            boot_time: self.boot_time,
            sensors,
            all_apps,
        }
    }

    /// Visible: everything on screen. Hidden (one tick every 2 s): only what the charts' history needs.
    fn sample_details(&mut self, tick: u64, f: Features, visible: bool) {
        // The disk counters span the time since the last refresh. Divide by that span, and show nothing for a
        // long gap (a first reading would otherwise be minutes of I/O squeezed into a few seconds).
        let disk_dt = self.last_disk.elapsed().as_secs_f64().max(0.001);
        self.last_disk = Instant::now();
        let every = self.every_tick;
        let disk_stale = disk_span_stale(disk_dt, every);
        // Disk I/O every tick; capacity and file systems every 15 s on screen (every minute in the background when
        // the "drive almost full" alert is on). The command line: on its first call, then every 15 s.
        let storage = if every {
            due(&mut self.cli_storage_at, CLI_STORAGE_EVERY)
        } else {
            (visible && tick % 15 == 1) || (!visible && f.alerts && tick % 30 == 1)
        };
        let io = DiskRefreshKind::nothing().with_io_usage();
        if every {
            self.disks.refresh_specifics(true, if storage { io.with_storage() } else { io });
            if storage {
                self.cache.disks = volumes(&self.disks);
            }
        } else {
            self.disks.refresh_specifics(true, io);
            if storage || self.cache.disks.is_empty() {
                self.slow_volumes.start(|| volumes(&Disks::new_with_refreshed_list_specifics(DiskRefreshKind::everything())));
            }
            if let Some(list) = self.slow_volumes.take() {
                self.cache.disks = list;
            }
            // a drive that was pulled out goes at once, not with the next reading of the volumes
            let there: HashSet<String> = self.disks.list().iter().map(|d| d.mount_point().to_string_lossy().into_owned()).collect();
            self.cache.disks.retain(|d| there.contains(&d.mount));
            if let Some(health) = self.slow_health.take() {
                keep_health(&mut self.cache, health);
            }
        }
        let (rd, wr) = self.disks.list().iter().fold((0u64, 0u64), |(r, w), d| {
            let u = d.usage();
            (r + u.read_bytes, w + u.written_bytes)
        });
        let c = &mut self.cache;
        c.disk_read = if disk_stale { 0.0 } else { rd as f64 / disk_dt };
        c.disk_write = if disk_stale { 0.0 } else { wr as f64 / disk_dt };

        if let Some(p) = &self.pdh {
            p.collect();
            c.cpu_busy = p.cpu_busy();
            c.mem_modified = p.mem_modified();
            c.core_busy = p.core_busy();
            c.disk_active = p.disk_active();
            c.phys_disks = p.physical_disks();
            if let Some(mhz) = p.cpu_mhz() {
                c.cpu_freq = mhz;
            }
            c.core_mhz = if visible { p.core_mhz() } else { Vec::new() };
            // Only the open popup (and the command line, which samples as visible) shows it.
            c.cpu_limit = if visible || f.log { p.cpu_limit() } else { None };
        }
        let (win_temp, win_power) = match &self.pdh {
            Some(p) => (self.cpu_temp_filter.filter(p.cpu_temp_c()), p.cpu_power_w()),
            None => (None, None),
        };
        // A running Afterburner / HWiNFO knows the real die temperature and package power (AMD gives Windows
        // neither), and so does LibreHardwareMonitor. The ACPI zone is no CPU sensor (often the board's, sometimes
        // a constant), so it only stands in when none of them reads one; the Intel energy meter is the same
        // package counter the tools read, so it comes before sensor support.
        let ext = crate::extsensors::cpu();
        c.sensors = crate::lhm::report();
        (c.cpu_temp, c.cpu_temp_src) = pick_cpu_temp(ext.temp, c.sensors.sensors.cpu_temp_c, win_temp);
        (c.cpu_power, c.cpu_power_src) = pick_cpu_power(ext.power, win_power, c.sensors.sensors.cpu_power_w);
        // The CPU firmware's limiters: measured by Sensor Support (its SMU helper first, then what LHM names) or
        // HWiNFO, or not at all (cpulimit.rs). The helper's section is only read while the feature is on.
        let tried = crate::lhmsetup::smu_tried();
        let smu = if c.sensors.status == crate::lhm::Status::Off { crate::smu::Read::default() } else { crate::smu::read(tried) };
        (c.sensors.smu, c.sensors.smu_why, c.sensors.smu_tried) = (smu.state, smu.why, tried && !smu.state.is_empty());
        c.sensors.gpu_awake = c.sensors.install == crate::lhm::Install::Service && crate::lhmsetup::keeps_gpu_awake(has_battery());
        c.cpu_limiters = crate::cpulimit::merge(crate::cpulimit::merge(smu.limiters, c.sensors.sensors.cpu_limits), ext.limiters);
        // Every tick: the memory chart's page-file line is part of the history.
        c.pagefile = crate::procs::pagefile();
        if c.cpu_freq == 0 {
            let cpus = self.sys.cpus();
            c.cpu_freq = if cpus.is_empty() {
                0
            } else {
                cpus.iter().map(|c| c.frequency()).sum::<u64>() / cpus.len() as u64
            };
        }

        // Hidden ticks are 2 s apart already; on screen the slow parts run every other (1 s) tick.
        let every2 = !visible || tick % 2 == 0 || every;

        // GPU counters (hundreds of PDH instances): only if something shows them (per-app GPU: on screen only). The
        // NPU's load is in the same counters.
        let npu = f.npu && !self.npus.is_empty();
        let for_history = f.history && tick % if visible { 10 } else { 5 } == 0;
        let gpu = f.gpu || for_history;
        c.gpus_fresh = false;
        if ((f.gpu || npu || (visible && f.processes)) && every2) || for_history {
            if let Some(p) = &self.pdh {
                p.collect_gpu();
                let (counters, pids, by_adapter) = p.gpus();
                // Without an NPU every adapter is a GPU (the usual case: nothing to split).
                let (pids, npu_pids) =
                    if self.npus.is_empty() { (pids, HashMap::new()) } else { split_pids(&by_adapter, &self.npus) };
                if gpu || npu {
                    let ids: HashSet<String> = counters.keys().cloned().collect();
                    let stale = gpu_list_stale(self.counter_luids.as_ref(), &ids, all_have_counters(&self.gpus, &ids));
                    if !stale {
                        self.counter_luids = Some(ids);
                    } else if Instant::now() >= self.gpu_relist_at {
                        self.gpus_off = hardware::disabled_gpus();
                        self.gpu_devices = hardware::gpu_devices();
                        let (fresh, wait) = relist_gpus(&self.gpus, self.gpu_relist_wait, !self.gpus_off.is_empty());
                        self.gpu_relist_wait = wait;
                        self.gpu_relist_at = Instant::now() + wait;
                        // An NPU whose driver came after start-up shows up the same way (new LUIDs).
                        let npus = hardware::npus();
                        if npus != self.npus {
                            self.gpus = hardware::without_npus(std::mem::take(&mut self.gpus), &npus);
                            self.npus = npus;
                        }
                        if let Some(fresh) = fresh {
                            let fresh = hardware::without_npus(fresh, &self.npus);
                            self.nvidia_names = nvidia_names_of(&fresh);
                            self.gpus = fresh;
                        }
                        self.counter_luids = Some(ids);
                    }
                }
                c.gpu_pids = pids;
                c.npu_pids = npu_pids;
                c.npus = npus_now(&self.npus, &counters);
                c.gpu_adapter_pids = adapter_pids(&self.gpus, &by_adapter);
                c.gpu_pids_at = Some(Instant::now());
                if gpu {
                    c.gpus_fresh = true;
                    c.gpus_at = c.gpu_pids_at;
                }
                c.gpus = self
                    .gpus
                    .iter()
                    .map(|g| {
                        let mut k = counters.get(&g.luid).copied().unwrap_or_default();
                        for a in &g.alias_luids {
                            if let Some(o) = counters.get(a) {
                                k.usage = k.usage.max(o.usage);
                                k.dedicated_used = k.dedicated_used.max(o.dedicated_used);
                                k.shared_used = k.shared_used.max(o.shared_used);
                            }
                        }
                        GpuNow {
                            luid: g.luid.clone(),
                            name: g.name.clone(),
                            usage: k.usage,
                            vram_used: k.dedicated_used,
                            vram_total: g.vram_total,
                            shared_used: k.shared_used,
                            shared_total: g.shared_total,
                            asleep: gpu && !worth_probing(k.usage, k.dedicated_used) && asleep(&self.gpu_devices, g),
                            sensors: if gpu && worth_probing(k.usage, k.dedicated_used) {
                                gpusensors::read(&g.luid, &g.name, &self.nvidia_names)
                            } else {
                                GpuSensors::default()
                            },
                        }
                    })
                    .collect();
            }
        } else if c.gpus.is_empty() && !self.gpus.is_empty() {
            // The static part is known right away so the tile can appear before the first counter read.
            c.gpus = self
                .gpus
                .iter()
                .map(|g| GpuNow {
                    luid: g.luid.clone(),
                    name: g.name.clone(),
                    vram_total: g.vram_total,
                    shared_total: g.shared_total,
                    ..Default::default()
                })
                .collect();
        }

        if f.battery && every2 {
            c.battery_detail = battery::read();
        }
        // Process list: every 3rd tick, also in the tray (3 s apart on screen, 6 s hidden). Besides the "top apps"
        // tile it tells the charts who caused a peak, and the alerts which app hogs the CPU. One system call
        // (procs.rs); the first reading only sets the baseline.
        if tick % 3 == 0 || every || f.all_apps {
            let cores = self.sys.cpus().len().max(1);
            let keep = self.top_apps;
            if let Some(list) = self.procs.sample(cores) {
                // Per-app GPU loads are only as fresh as the last GPU counter read.
                let gpu_fresh = c.gpu_pids_at.is_some_and(|t| t.elapsed() < Duration::from_secs(5));
                // Process times are busy-time shares of the whole CPU, the same measure as the CPU tile.
                let mut agg: HashMap<String, ProcInfo> = HashMap::new();
                for p in list {
                    let e = agg.entry(p.name.clone()).or_insert_with(|| ProcInfo { name: p.name.clone(), ..Default::default() });
                    e.cpu = (e.cpu + p.cpu).min(100.0);
                    e.mem += p.mem;
                    e.disk += p.disk;
                    e.disk_read += p.read;
                    e.disk_write += p.write;
                    if gpu_fresh {
                        e.gpu += c.gpu_pids.get(&p.pid).copied().unwrap_or(0.0);
                        e.npu = (e.npu + c.npu_pids.get(&p.pid).copied().unwrap_or(0.0)).min(100.0);
                    }
                    e.count += 1;
                    e.pids.push(p.pid);
                }
                let mut all: Vec<ProcInfo> = agg.into_values().collect();
                if gpu_fresh {
                    assign_guest_gpu(&mut all, c.gpu_pids.get(&0).copied().unwrap_or(0.0));
                }
                let top = |key: fn(&ProcInfo) -> f64, keep: usize| {
                    let mut v = all.clone();
                    v.sort_by(|a, b| key(b).total_cmp(&key(a)));
                    v.truncate(keep);
                    v
                };
                c.top_cpu = top(|p| p.cpu as f64, keep);
                c.top_mem = top(|p| p.mem as f64, keep);
                c.top_disk = top(|p| p.disk, keep);
                c.top_gpu = top(|p| p.gpu as f64, keep);
                c.top_gpu_by_adapter = if gpu_fresh { adapter_tops(&all, &c.gpu_adapter_pids) } else { Vec::new() };
                c.top_npu = if gpu_fresh && !self.npus.is_empty() { npu_tops(&all, keep) } else { Vec::new() };
                c.all_apps = f.all_apps.then(|| top(|p| p.cpu as f64 * 1e12 + p.mem as f64, usize::MAX));
                c.procs_sampled = true;
                c.procs_gpu_fresh = gpu_fresh;
            }
        }
        // Commit charge and drive health: on screen, or for the alerts in the background (every 10 s / minute).
        if !visible && f.alerts {
            if tick % 5 == 1 || c.perf.0 == 0 {
                c.perf = perf_info();
            }
            if tick % 30 == 3 || !c.disk_health_read {
                self.slow_health.start(diskhealth::read_all);
            }
        }
        if !visible {
            return;
        }
        // Drive temperature / wear changes slowly: once on the first visible tick, then every 30 s (the command line:
        // on its first call, then every 30 s by the clock).
        if every {
            if due(&mut self.cli_health_at, CLI_HEALTH_EVERY) {
                refresh_health(c);
            }
        } else if tick % 30 == 3 || !c.disk_health_read {
            self.slow_health.start(diskhealth::read_all);
        }
        if f.wifi && (tick % 2 == 0 || every) {
            c.wifi = wifi::read();
            c.wifi_present = c.wifi.is_some();
            c.wifi_probed = true;
        } else if !f.wifi && (!c.wifi_probed || tick % 30 == 3) {
            // The tile is off, so `wifi` is not read, but Settings must still know whether the hardware is there. Only
            // the adapters are listed: the connection details need the location permission on Windows 11 24H2 and later
            // (wifiaccess.rs), and asking for them without it makes Windows show its location prompt.
            c.wifi_present = wifi::present();
            c.wifi_probed = true;
        }
        if tick % 5 == 1 || c.perf.0 == 0 || every {
            c.perf = perf_info();
        }
    }
}

/// RAM in use the way Task Manager counts it: everything that is neither available (standby + free) nor on the
/// modified list. "Total - available" alone also counts the modified list, which holds changed pages no process
/// has mapped any more (a big file being written, shared memory just released) until they reach the disk; with
/// many gigabytes there the two figures drift far apart (44 GB here against Task Manager's 24.5 GB).
pub(crate) fn ram_in_use(total: u64, available: u64, modified: u64) -> u64 {
    total.saturating_sub(available).saturating_sub(modified)
}

#[cfg(windows)]
fn perf_info() -> (u32, u32, u32, u64, u64, u64) {
    use windows::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
    let mut p = PERFORMANCE_INFORMATION::default();
    let size = std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32;
    if unsafe { GetPerformanceInfo(&mut p, size) }.is_err() {
        return (0, 0, 0, 0, 0, 0);
    }
    let page = p.PageSize as u64;
    (
        p.ProcessCount,
        p.ThreadCount,
        p.HandleCount,
        p.CommitTotal as u64 * page,
        p.CommitLimit as u64 * page,
        p.SystemCache as u64 * page,
    )
}

#[cfg(not(windows))]
fn perf_info() -> (u32, u32, u32, u64, u64, u64) {
    (0, 0, 0, 0, 0, 0)
}

/// Some drivers report the rate as a magnitude only. Charging is positive and running on the battery is
/// negative by definition, so force the sign from the system power state (plugged-in idle: keep as is).
fn normalize_rate(rate: i32, charging: bool, plugged: bool) -> i32 {
    if charging {
        rate.saturating_abs()
    } else if !plugged {
        -rate.saturating_abs()
    } else {
        rate
    }
}

/// Does this PC run on a battery (a laptop)?
pub fn has_battery() -> bool {
    read_battery(None).present
}

#[cfg(windows)]
fn read_battery(detail: Option<BatteryDetail>) -> Battery {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut s = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut s) }.is_err() {
        return Battery::default();
    }
    // BatteryFlag: 128 = no system battery, 255 = unknown.
    let present = s.BatteryFlag != 128 && s.BatteryFlag != 255 && s.BatteryLifePercent != 255;
    let (charging, plugged) = (s.BatteryFlag & 8 != 0, s.ACLineStatus == 1);
    let mut detail = detail;
    if let Some(d) = detail.as_mut() {
        d.rate_mw = normalize_rate(d.rate_mw, charging, plugged);
    }
    Battery {
        present,
        percent: if present { s.BatteryLifePercent.min(100) } else { 0 },
        charging,
        plugged,
        remaining_secs: (s.BatteryLifeTime != u32::MAX).then_some(s.BatteryLifeTime),
        detail: if present { detail } else { None },
    }
}

#[cfg(not(windows))]
fn read_battery(_detail: Option<BatteryDetail>) -> Battery {
    Battery::default()
}

/// GPU work Windows cannot tie to a process is reported under pid 0: that is what a WSL 2 / Hyper-V guest using
/// the card (CUDA in Linux, say) looks like, and nothing in the process list owned it, so a card at 75 % showed
/// an app list with 0.1 %. The guest's CPU and memory are already charged to its host process (`vmmem`, or the
/// `vmwp.exe` worker where there is none), so its GPU load goes there too. Without any such process the load
/// stays unassigned: better no row than a wrong one. Returns whether a host was found.
fn assign_guest_gpu(all: &mut [ProcInfo], load: f32) -> bool {
    if load.is_nan() || load <= 0.0 {
        return false;
    }
    let lower = |p: &ProcInfo| p.name.to_ascii_lowercase();
    // vmmem, vmmemWSL, vmmemCmZygote...: the biggest one if there are several VMs.
    let host = all
        .iter()
        .enumerate()
        .filter(|(_, p)| lower(p).starts_with("vmmem"))
        .max_by_key(|(_, p)| p.mem)
        .map(|(i, _)| i)
        .or_else(|| all.iter().position(|p| lower(p) == "vmwp.exe"));
    let Some(i) = host else { return false };
    all[i].gpu = (all[i].gpu + load).min(100.0);
    true
}

/// The per-process GPU loads of every listed adapter, in the list's order (only with two or more adapters: one
/// needs no tabs). A card's alias LUIDs (the same card listed twice, a virtual display folded into it) count the
/// way they do for its usage: the busier reading. LUIDs no listed adapter owns are left out here; they still
/// count in the all-GPU list.
fn adapter_pids(gpus: &[GpuStatic], by_luid: &crate::pdh::AdapterPids) -> Vec<(String, HashMap<u32, f32>)> {
    if gpus.len() < 2 {
        return Vec::new();
    }
    gpus.iter()
        .map(|g| {
            let mut pids = by_luid.get(&g.luid).cloned().unwrap_or_default();
            for (pid, v) in g.alias_luids.iter().filter_map(|a| by_luid.get(a)).flatten() {
                let e = pids.entry(*pid).or_default();
                *e = e.max(*v);
            }
            (g.luid.clone(), pids)
        })
        .collect()
}

/// `top_gpu` of each adapter: the same apps (grouped by name like every list) with only their load on that
/// adapter, the adapter's guest work (pid 0) going to the VM host the way it does in `top_gpu`.
fn adapter_tops(all: &[ProcInfo], adapters: &[(String, HashMap<u32, f32>)]) -> Vec<AdapterProcs> {
    adapters
        .iter()
        .map(|(luid, loads)| {
            let mut v: Vec<ProcInfo> = all
                .iter()
                .map(|p| ProcInfo { gpu: p.pids.iter().map(|pid| loads.get(pid).copied().unwrap_or(0.0)).sum(), ..p.clone() })
                .collect();
            assign_guest_gpu(&mut v, loads.get(&0).copied().unwrap_or(0.0));
            v.sort_by(|a, b| b.gpu.total_cmp(&a.gpu));
            v.truncate(TOP_APPS);
            AdapterProcs { luid: luid.clone(), procs: v }
        })
        .collect()
}

#[cfg(test)]
mod bench {
    use super::*;

    #[test]
    #[ignore = "reads this machine's processes: run with --ignored --nocapture"]
    fn live_top_apps_are_recorded_while_hidden() {
        let mut s = Sampler::new(None);
        let mut h = crate::history::History::default();
        let mut last = 0;
        for _ in 0..7 {
            let m = s.sample(false, Features::default());
            last = m.ts_ms;
            h.push(&m);
            std::thread::sleep(Duration::from_millis(400));
        }
        let cpu = h.tops_at(last, "cpu").expect("a process measurement covers the newest sample");
        println!("cpu {:?}\nmem {:?}", cpu.apps, h.tops_at(last, "mem").map(|d| d.apps));
        assert!(!cpu.apps.is_empty() && cpu.apps.len() <= 3);
        assert!(h.tops_at(last, "gpu").is_none(), "no GPU counters ran: no GPU names");
    }

    #[test]
    #[ignore = "needs a GPU and the Windows counters: run with --ignored --nocapture"]
    fn live_a_card_that_got_a_new_luid_is_found_again() {
        let mut s = Sampler::new(None);
        let f = Features { gpu: true, ..Features::default() };
        for _ in 0..3 {
            s.sample(false, f);
            std::thread::sleep(Duration::from_millis(300));
        }
        let real: Vec<String> = s.gpus.iter().map(|g| g.luid.clone()).collect();
        assert!(!real.is_empty(), "this machine lists no GPU");
        // What a driver update does to a running program: the saved LUIDs no longer exist.
        for (i, g) in s.gpus.iter_mut().enumerate() {
            g.luid = format!("luid_0x00000000_0x0bad{i:04x}");
        }
        s.gpu_relist_at = Instant::now();
        let m = s.sample(false, f);
        assert_eq!(s.gpus.iter().map(|g| g.luid.clone()).collect::<Vec<_>>(), real, "the list is read again");
        for g in &m.gpus {
            println!("{}  usage {:.0} %  vram {} MB / {} MB", g.name, g.usage, g.vram_used >> 20, g.vram_total >> 20);
        }
        // Nothing changed now: the next reads must not read the list again before the back-off is over.
        let at = s.gpu_relist_at;
        s.sample(false, f);
        assert_eq!(s.gpu_relist_at, at);
    }

    #[test]
    #[ignore = "needs a busy GPU and the Windows counters: run with --ignored --nocapture"]
    fn live_the_app_list_explains_a_busy_card() {
        let mut s = Sampler::new(None);
        let f = Features { processes: true, gpu: true, ..Features::default() };
        let (mut busy, mut explained, mut worst) = (0, 0, 0.0f32);
        for i in 0..16 {
            let m = s.sample(true, f);
            std::thread::sleep(Duration::from_millis(1000));
            let card = m.gpus.iter().map(|g| g.usage).fold(0.0, f32::max);
            let top = m.top_gpu.first();
            println!(
                "t{i:02} card {card:5.1} %  top apps {:?}",
                m.top_gpu.iter().take(3).map(|p| format!("{} {:.1}", p.name, p.gpu)).collect::<Vec<_>>()
            );
            if i < 4 || !m.procs_gpu_fresh {
                continue; // counters and the process list need a first reading to diff against
            }
            if card >= 20.0 {
                busy += 1;
                let seen = top.map_or(0.0, |p| p.gpu);
                worst = worst.max(card - seen);
                if seen >= card * 0.5 {
                    explained += 1;
                }
            }
        }
        println!("busy samples {busy}, explained {explained}, largest gap {worst:.1} points");
        assert!(busy == 0 || explained == busy, "the list left a busy card unexplained in {} of {busy} samples", busy - explained);
    }

    #[test]
    #[ignore = "needs the Windows GPU counters: run with --ignored --nocapture"]
    fn live_each_gpu_has_its_own_app_list() {
        let mut s = Sampler::new(None);
        let f = Features { processes: true, gpu: true, ..Features::default() };
        let mut m = s.sample(true, f);
        for _ in 0..7 {
            std::thread::sleep(Duration::from_millis(1000));
            m = s.sample(true, f);
        }
        let all = m.top_gpu.iter().take(3).map(|p| format!("{} {:.1}", p.name, p.gpu)).collect::<Vec<_>>();
        println!("all GPUs: {all:?}");
        for a in &m.top_gpu_by_adapter {
            let name = m.gpus.iter().find(|g| g.luid == a.luid).map_or("?", |g| g.name.as_str());
            let top = a.procs.iter().take(3).map(|p| format!("{} {:.1}", p.name, p.gpu)).collect::<Vec<_>>();
            println!("{name} ({}): {top:?}", a.luid);
        }
        let tabs: Vec<&str> = m.top_gpu_by_adapter.iter().map(|a| a.luid.as_str()).collect();
        if m.gpus.len() >= 2 {
            assert_eq!(tabs, m.gpus.iter().map(|g| g.luid.as_str()).collect::<Vec<_>>(), "one list per GPU tab");
        } else {
            assert!(tabs.is_empty());
        }
    }

    #[test]
    #[ignore = "writes this machine's readings to the file named by PULSETRAY_DUMP, for comparing with other tools"]
    fn live_dump_readings() {
        let path = std::env::var("PULSETRAY_DUMP").expect("PULSETRAY_DUMP names the output file");
        let secs: usize = std::env::var("PULSETRAY_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(15);
        let mut s = Sampler::new(None);
        let all = Features { processes: true, gpu: true, npu: true, battery: true, wifi: true, ping: false, alerts: true, ..Default::default() };
        let mut m = s.sample(true, all);
        let mut series = Vec::new();
        for _ in 0..secs {
            std::thread::sleep(Duration::from_millis(1000));
            m = s.sample(true, all);
            series.push(serde_json::json!({
                "ts": m.ts_ms, "cpu": m.cpu_usage, "perCore": m.cpu_per_core, "memUsed": m.mem_used, "down": m.net_down,
                "up": m.net_up, "read": m.disk_read, "write": m.disk_write, "active": m.disk_active,
                "gpu": m.gpus.iter().map(|g| g.usage).collect::<Vec<_>>(),
                "topCpu": m.top_cpu.iter().take(6).map(|p| serde_json::json!([p.name, p.cpu])).collect::<Vec<_>>(),
            }));
        }
        let out = serde_json::json!({ "last": m, "series": series });
        std::fs::write(path, serde_json::to_string_pretty(&out).unwrap()).unwrap();
    }

    #[test]
    #[ignore = "prints the interfaces sysinfo lists: run with --ignored --nocapture"]
    fn live_list_networks() {
        let n = Networks::new_with_refreshed_list();
        for (name, d) in n.iter() {
            println!("{:<60} virtual={:<5} rx {:>16} tx {:>16} mac {} ips {:?}", name, is_virtual(name), d.total_received(), d.total_transmitted(), d.mac_address(), d.ip_networks().iter().map(|i| i.addr.to_string()).collect::<Vec<_>>());
        }
    }

    /// What a tick waits for on a busy PC: this process is held to two cores that six spinning threads fill, so the
    /// rest of the PC stays free. `cargo test --release --lib -- --ignored --nocapture starved_parts`
    #[test]
    #[ignore = "timing benchmark: run with --ignored --nocapture"]
    fn starved_parts() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessAffinityMask};
        let all = Features { processes: true, gpu: true, npu: true, battery: true, wifi: true, ping: true, alerts: true, ..Default::default() };
        let mut s = Sampler::new(None);
        s.sample(true, all);
        let _ = unsafe { SetProcessAffinityMask(GetCurrentProcess(), 0b1100) };
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        for busy in [false, true] {
            if busy {
                for _ in 0..6 {
                    let stop = stop.clone();
                    std::thread::spawn(move || while !stop.load(Ordering::Relaxed) { std::hint::spin_loop() });
                }
            }
            let mut run = |name: &str, n: u32, f: &mut dyn FnMut(&mut Sampler)| {
                let (mut worst, mut sum) = (Duration::ZERO, Duration::ZERO);
                for _ in 0..n {
                    let t = Instant::now();
                    f(&mut s);
                    let d = t.elapsed();
                    worst = worst.max(d);
                    sum += d;
                    std::thread::sleep(Duration::from_millis(30));
                }
                println!("{} {name:<24} avg {:>8.1} ms  worst {:>8.1} ms", if busy { "BUSY" } else { "free" }, sum.as_secs_f64() * 1e3 / n as f64, worst.as_secs_f64() * 1e3);
            };
            run("sample visible/all", 8, &mut |s| { s.sample(true, all); });
            run("sample hidden", 8, &mut |s| { s.sample(false, Features { gpu: true, battery: true, ..Default::default() }); });
            run("cpu+mem", 4, &mut |s| { s.sys.refresh_cpu_usage(); s.sys.refresh_memory(); });
            run("networks(relist)", 4, &mut |s| s.networks.refresh(true));
            run("networks", 4, &mut |s| s.networks.refresh(false));
            run("disks io", 4, &mut |s| s.disks.refresh_specifics(true, DiskRefreshKind::nothing().with_io_usage()));
            run("disks io+storage", 4, &mut |s| s.disks.refresh_specifics(true, DiskRefreshKind::nothing().with_io_usage().with_storage()));
            run("pdh collect", 4, &mut |s| { if let Some(p) = &s.pdh { p.collect(); } });
            run("pdh gpu", 4, &mut |s| { if let Some(p) = &s.pdh { p.collect_gpu(); let _ = p.gpus(); } });
            run("gpu sensors", 4, &mut |s| { for g in s.gpus.clone() { let _ = gpusensors::read(&g.luid, &g.name, &s.nvidia_names); } });
            run("battery", 4, &mut |_| { let _ = battery::read(); });
            run("procs", 4, &mut |s| { let _ = s.procs.sample(12); });
            run("disk health", 4, &mut |s| refresh_health(&mut s.cache));
            run("wifi", 4, &mut |_| { let _ = wifi::present(); });
            run("lhm+ext+smu", 4, &mut |_| { let _ = crate::extsensors::cpu(); let _ = crate::lhm::report(); });
        }
        stop.store(true, Ordering::Relaxed);
    }

    #[test]
    #[ignore = "timing benchmark: run with --ignored --nocapture"]
    fn sample_cost() {
        let mut s = Sampler::new(None);
        let all = Features { processes: true, gpu: true, npu: true, battery: true, wifi: true, ping: true, alerts: true, ..Default::default() };
        let none = Features::default();
        for (name, vis, f) in [
            ("hidden/no tiles", false, none),
            ("hidden/all", false, all),
            ("visible/no tiles", true, none),
            ("visible/all", true, all),
        ] {
            let (mut worst, mut sum) = (Duration::ZERO, Duration::ZERO);
            for _ in 0..12 {
                let t = Instant::now();
                s.sample(vis, f);
                let d = t.elapsed();
                worst = worst.max(d);
                sum += d;
                std::thread::sleep(Duration::from_millis(100));
            }
            let avg = sum / 12;
            println!("{name:<18} avg {:>6.2} ms   worst {:>6.2} ms", avg.as_secs_f64() * 1e3, worst.as_secs_f64() * 1e3);
        }
        let time = |name: &str, f: &mut dyn FnMut()| {
            let t = Instant::now();
            for _ in 0..10 {
                f();
                std::thread::sleep(Duration::from_millis(20));
            }
            let total = t.elapsed();
            println!("  part {name:<22} ~{:>6.2} ms (incl. sleeps)", total.as_secs_f64() * 100.0 - 20.0);
        };
        time("refresh_cpu_usage", &mut || s.sys.refresh_cpu_usage());
        time("procs.sample", &mut || {
            let _ = s.procs.sample(12);
        });
        time("refresh_memory", &mut || s.sys.refresh_memory());
        time("networks.refresh(false)", &mut || s.networks.refresh(false));
        time("System::uptime", &mut || {
            let _ = System::uptime();
        });
        time("cpus()+brand+per_core", &mut || {
            let c = s.sys.cpus();
            let _: Vec<f32> = c.iter().map(|x| x.cpu_usage()).collect();
        });
        time("read_battery", &mut || {
            let _ = read_battery(None);
        });
        time("perf_info", &mut || {
            let _ = perf_info();
        });
        let t = Instant::now();
        let r = crate::ping::ping_all(&["gateway".into(), "1.1.1.1".into(), "8.8.8.8".into()]);
        println!("ping x3 (parallel)  {:>6.1} ms  {:?}", t.elapsed().as_secs_f64() * 1e3, r.iter().map(|x| x.rtt).collect::<Vec<_>>());
    }
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn ram_in_use_leaves_the_modified_list_out_like_task_manager() {
        const GIB: u64 = 1 << 30;
        // The reported case: 61.4 GB, 17.2 GB available, ~19.7 GB waiting to be written -> Task Manager's 24.5 GB.
        let (total, available, modified) = (61_400 * GIB / 1000, 17_200 * GIB / 1000, 19_700 * GIB / 1000);
        assert_eq!(ram_in_use(total, available, modified), total - available - modified);
        assert_eq!(ram_in_use(total, available, modified) / (GIB / 10), 245);
        // Nothing on the list: the old "total - available".
        assert_eq!(ram_in_use(16 * GIB, 6 * GIB, 0), 10 * GIB);
        // The three numbers are read at slightly different moments: never wrap below zero.
        assert_eq!(ram_in_use(8 * GIB, 7 * GIB, 2 * GIB), 0);
        assert_eq!(ram_in_use(8 * GIB, 9 * GIB, 0), 0);
    }

    #[test]
    fn a_constant_temperature_sensor_is_dropped_but_a_live_one_is_kept() {
        let mut s = StaticSensor::new();
        for i in 0..StaticSensor::LIMIT * 2 {
            // wobbles by a tenth of a degree: a real sensor
            let v = 41.0 + (i % 3) as f32 * 0.1;
            assert_eq!(s.filter(Some(v)), Some(v));
        }
        let mut s = StaticSensor::new();
        let mut shown = 0;
        for _ in 0..StaticSensor::LIMIT * 2 {
            if s.filter(Some(27.85)).is_some() {
                shown += 1;
            }
        }
        assert_eq!(shown, StaticSensor::LIMIT, "shown until the run is long enough, never again afterwards");
        assert_eq!(s.filter(Some(55.0)), None, "once judged constant it stays off for the session");
        assert_eq!(StaticSensor::new().filter(None), None);
    }

    #[test]
    fn idle_gpus_are_not_probed() {
        assert!(!worth_probing(0.0, 0), "no load, nothing allocated: a sleeping dGPU must be left alone");
        assert!(worth_probing(3.5, 0));
        assert!(worth_probing(0.0, 120 * 1024 * 1024));
    }

    #[test]
    fn a_card_that_comes_back_under_a_new_luid_makes_the_list_stale() {
        let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<HashSet<String>>();
        let igpu = "luid_0x00000000_0x00014f9a";
        let dgpu = "luid_0x00000000_0x00014c2b";
        let gpus = vec![
            GpuStatic { luid: igpu.into(), ..Default::default() },
            GpuStatic { luid: dgpu.into(), ..Default::default() },
        ];
        let before = ids(&[igpu, dgpu, "luid_0x00000000_0x00014fbf"]); // the last one: a software adapter DXGI leaves out
        assert!(!gpu_list_stale(None, &before, all_have_counters(&gpus, &before)), "first read, everything matches");
        assert!(!gpu_list_stale(Some(&before), &before, all_have_counters(&gpus, &before)), "nothing changed");

        // The driver was installed: the card is listed under a new LUID, the integrated one is untouched.
        let after = ids(&[igpu, "luid_0x00000000_0x0fe650bb", "luid_0x00000000_0x00014fbf"]);
        assert!(!all_have_counters(&gpus, &after), "the saved dGPU has no counters any more");
        assert!(gpu_list_stale(Some(&before), &after, all_have_counters(&gpus, &after)));
        assert!(gpu_list_stale(None, &after, all_have_counters(&gpus, &after)), "started with an outdated list");

        // A new adapter appears (eGPU, virtual display) while the known ones keep their counters.
        let plus = ids(&[igpu, dgpu, "luid_0x00000000_0x0fe650bb"]);
        assert!(all_have_counters(&gpus, &plus));
        assert!(gpu_list_stale(Some(&before), &plus, true));

        // The same card under two LUIDs is covered through its alias.
        let aliased = vec![GpuStatic { luid: dgpu.into(), alias_luids: vec!["luid_0x00000000_0x0000aaaa".into()], ..Default::default() }];
        assert!(all_have_counters(&aliased, &ids(&["luid_0x00000000_0x0000aaaa"])));
        assert!(all_have_counters(&[], &ids(&[])), "no adapters: nothing to be out of date");
    }

    #[test]
    fn nvidia_cards_are_picked_by_name() {
        let gpus = vec![
            GpuStatic { name: "NVIDIA GeForce RTX 4070".into(), ..Default::default() },
            GpuStatic { name: "AMD Radeon(TM) Graphics".into(), ..Default::default() },
        ];
        assert_eq!(nvidia_names_of(&gpus), vec!["NVIDIA GeForce RTX 4070".to_string()]);
    }

    #[test]
    fn rate_sign_follows_the_power_state() {
        assert_eq!(normalize_rate(-21_700, true, true), 21_700, "charging is positive even if the driver says negative");
        assert_eq!(normalize_rate(8_500, false, false), -8_500, "on battery is negative even if the driver says positive");
        assert_eq!(normalize_rate(-8_500, false, false), -8_500);
        assert_eq!(normalize_rate(300, false, true), 300, "plugged in and idle: leave it alone");
        assert_eq!(normalize_rate(i32::MIN, false, false), -i32::MAX, "no overflow on the most negative value");
    }

    #[test]
    fn filter_layers_of_an_adapter_are_not_counted_again() {
        // The interfaces of the user's PC: the card, two filter drivers on it, virtual adapters.
        let all = [
            "VMware Network Adapter VMnet8",
            "Ethernet-WFP Native MAC Layer LightWeight Filter-0000",
            "vEthernet (WSL)",
            "Ethernet-cFosSpeed for faster Internet with Traffic Shaping-0000",
            "Ethernet",
            "Wi-Fi",
            "Wi-Fi-QoS Packet Scheduler-0001",
        ];
        for n in [all[1], all[3], all[6]] {
            assert!(is_filter_layer(n, &all), "{n}");
        }
        for n in [all[0], all[2], all[4], all[5]] {
            assert!(!is_filter_layer(n, &all), "{n}");
        }
        // A suffix alone is not enough: there must be an adapter it is a layer of.
        assert!(!is_filter_layer("Ethernet-Foo-0000", &["Ethernet-Foo-0000"]));
        assert!(!is_filter_layer("Docker-Net-0000", &["Ethernet", "Wi-Fi"]));
        assert!(!is_filter_layer("Ethernet 2", &["Ethernet", "Ethernet 2"]));
        assert!(!is_filter_layer("Ethernet-1234", &["Ethernet", "Ethernet-1234"]), "no filter name between");
        assert!(!is_filter_layer("", &[]) && !is_filter_layer("-0000", &["-0000"]) && !is_filter_layer("ab", &["a"]));
        // Another adapter whose name merely starts the same way is not its parent.
        assert!(!is_filter_layer("Ethernet2-WFP-0000", &["Ethernet", "Ethernet2-WFP-0000"]));
    }

    #[test]
    fn virtual_adapters_are_not_counted() {
        for n in ["vEthernet (WSL)", "NordLynx", "Cloudflare WARP", "Hyper-V Virtual Ethernet Adapter", "Bluetooth Device (Personal Area Network)", "OpenVPN TAP-Windows6", "Tailscale", "Loopback Pseudo-Interface 1"] {
            assert!(is_virtual(n), "{n}");
        }
        for n in ["Ethernet", "Wi-Fi", "Realtek USB GbE Family Controller", "MediaTek Wi-Fi 6 MT7921 Wireless LAN Card", "Intel(R) Ethernet Connection (7) I219-V"] {
            assert!(!is_virtual(n), "{n}");
        }
    }

    #[test]
    fn the_cpu_temperature_comes_from_the_best_source_that_has_one() {
        assert_eq!(pick_cpu_temp(Some((71.0, "afterburner")), Some(70.0), Some(27.8)), (Some(71.0), "afterburner"));
        assert_eq!(pick_cpu_temp(Some((69.5, "hwinfo")), None, None), (Some(69.5), "hwinfo"));
        assert_eq!(pick_cpu_temp(None, Some(70.0), Some(27.8)), (Some(70.0), "lhm"), "LibreHardwareMonitor before the ACPI zone");
        // LibreHardwareMonitor is not running: exactly what there was before it
        assert_eq!(pick_cpu_temp(None, None, Some(48.0)), (Some(48.0), "acpi"));
        assert_eq!(pick_cpu_temp(None, None, None), (None, ""));
    }

    #[test]
    fn lhm_fills_only_what_the_gpu_driver_left_empty() {
        use crate::lhm::{GpuReading, Sensors};
        let gpu = |luid: &str, name: &str, temp_c: Option<f32>, fan_rpm: Option<u32>| GpuNow {
            luid: luid.into(),
            name: name.into(),
            sensors: GpuSensors { temp_c, fan_rpm, fan_pct: Some(40), ..Default::default() },
            ..Default::default()
        };
        let reading = |name: &str, temp_c: f32, fan_rpm: u32| GpuReading {
            name: name.into(),
            temp_c: Some(temp_c),
            fan_rpm: Some(fan_rpm),
            ..Default::default()
        };
        // the driver knows the NVIDIA card's temperature (not its fan speed) and nothing about the integrated GPU
        let mut gpus = vec![gpu("luid_a", "AMD Radeon(TM) Graphics", None, None), gpu("luid_b", "NVIDIA GeForce RTX 3060", Some(55.0), None)];
        let mut sensors = Sensors {
            gpus: vec![reading("NVIDIA GeForce RTX 3060", 54.0, 1400), reading("AMD Radeon(TM) Graphics", 47.0, 0), reading("Some Other Card", 30.0, 900)],
            ..Default::default()
        };
        fill_gpu_sensors(&mut gpus, &mut sensors);
        assert_eq!((gpus[0].sensors.temp_c, gpus[0].sensors.fan_rpm), (Some(47.0), None), "the driver gives a fan share: no second fan reading");
        assert_eq!((gpus[1].sensors.temp_c, gpus[1].sensors.fan_rpm), (Some(55.0), None), "the driver's own temperature stays");
        assert_eq!(gpus[1].sensors.fan_pct, Some(40), "nothing else is touched");
        let linked: Vec<Option<&str>> = sensors.gpus.iter().map(|g| g.luid.as_deref()).collect();
        assert_eq!(linked, vec![Some("luid_b"), Some("luid_a"), None], "a card the app does not list stays unlinked");

        // LibreHardwareMonitor absent (no readings): the GPUs are exactly what the driver gave
        let mut alone = vec![gpu("luid_b", "NVIDIA GeForce RTX 3060", Some(55.0), None)];
        fill_gpu_sensors(&mut alone, &mut Sensors::default());
        assert_eq!((alone[0].sensors.temp_c, alone[0].sensors.fan_rpm), (Some(55.0), None));
        // no GPU in the app's list: nothing to fill, nothing linked
        let mut orphan = Sensors { gpus: vec![reading("NVIDIA GeForce RTX 3060", 54.0, 1400)], ..Default::default() };
        fill_gpu_sensors(&mut [], &mut orphan);
        assert_eq!(orphan.gpus[0].luid, None);
    }

    #[test]
    fn lhm_fills_a_cards_power_clocks_and_fan_only_where_the_driver_has_none() {
        use crate::lhm::{GpuReading, Sensors};
        // an AMD card: the driver gives the load and the temperature, nothing else
        let mut gpus = vec![GpuNow {
            luid: "luid_a".into(),
            name: "AMD Radeon RX 7800 XT".into(),
            sensors: GpuSensors { temp_c: Some(61.0), core_mhz: Some(2100), ..Default::default() },
            ..Default::default()
        }];
        let mut sensors = Sensors {
            gpus: vec![GpuReading {
                name: "AMD Radeon RX 7800 XT".into(),
                temp_c: Some(60.0),
                fan_rpm: Some(1200),
                power_w: Some(212.0),
                core_mhz: Some(2090),
                mem_mhz: Some(2425),
                luid: None,
            }],
            ..Default::default()
        };
        fill_gpu_sensors(&mut gpus, &mut sensors);
        let s = &gpus[0].sensors;
        assert_eq!((s.temp_c, s.core_mhz), (Some(61.0), Some(2100)), "the driver's own values stay");
        assert_eq!((s.power_w, s.mem_mhz, s.fan_rpm, s.fan_pct), (Some(212.0), Some(2425), Some(1200), None));
        assert_eq!(s.power_limit_w, None, "a limit LHM does not know is not made up");
    }

    #[test]
    fn the_cpu_power_comes_from_one_source_and_sensor_support_only_fills_the_gap() {
        assert_eq!(pick_cpu_power(Some((61.0, "hwinfo")), Some(60.0), Some(59.0)), (Some(61.0), "hwinfo"));
        assert_eq!(pick_cpu_power(None, Some(38.7), Some(39.0)), (Some(38.7), "meter"), "Windows' own (Intel) meter first");
        assert_eq!(pick_cpu_power(None, None, Some(88.1)), (Some(88.1), "lhm"), "AMD: only sensor support has it");
        assert_eq!(pick_cpu_power(None, None, None), (None, ""));
    }

    fn health(index: u32, temp_c: Option<i16>) -> DiskHealth {
        DiskHealth { index, temp_c, warn_c: None, crit_c: None, nvme: None, status: if temp_c.is_some() { "good".into() } else { String::new() }, throttle: None }
    }

    fn lhm_drive(name: &str, temp_c: f32, warn: Option<f32>, crit: Option<f32>) -> crate::lhm::DriveReading {
        crate::lhm::DriveReading { name: name.into(), temp_c, warn_c: warn, crit_c: crit }
    }

    #[test]
    fn lhm_fills_drive_temperatures_only_where_windows_has_none() {
        let drives = vec![(0, "Samsung SSD 990 PRO with Heatsink 2TB".to_string()), (1, "ST2000DM008-2FR102".to_string()), (2, "SanDisk Portable SSD".to_string())];
        let lhm = vec![
            lhm_drive("SanDisk Portable SSD", 45.4, None, None),
            lhm_drive("ST2000DM008-2FR102", 38.0, Some(60.0), Some(70.0)),
            lhm_drive("Samsung SSD 990 PRO with Heatsink 2TB", 52.0, Some(81.0), Some(84.0)),
        ];
        // Windows reads the NVMe drive, answers for the SATA drive without a temperature, and not at all for the USB one
        let mut h = vec![health(0, Some(51)), health(1, None)];
        fill_drive_temps(&mut h, &drives, &lhm);
        let got: Vec<_> = h.iter().map(|x| (x.index, x.temp_c, x.warn_c, x.crit_c)).collect();
        assert_eq!(got, vec![(0, Some(51), None, None), (1, Some(38), Some(60), Some(70)), (2, Some(45), None, None)], "Windows' own reading stays; the others are filled, in drive order");
        assert_eq!(h[2].status, "", "only the temperature is known of the USB drive");
        // nothing from LHM, or no hardware list yet: nothing changes
        let mut same = vec![health(1, None)];
        fill_drive_temps(&mut same, &drives, &[]);
        fill_drive_temps(&mut same, &[], &lhm);
        assert_eq!(same, vec![health(1, None)]);
        // two identical drives: neither gets a temperature that may be the other's
        let twins = vec![(0, "Samsung SSD 870 EVO 1TB".to_string()), (1, "Samsung SSD 870 EVO 1TB".to_string())];
        let mut h = Vec::new();
        fill_drive_temps(&mut h, &twins, &[lhm_drive("Samsung SSD 870 EVO 1TB", 30.0, None, None), lhm_drive("Samsung SSD 870 EVO 1TB", 31.0, None, None)]);
        assert!(h.is_empty());
    }
}

//! Sensor support: what Windows does not give, read from LibreHardwareMonitor (LHM) while it runs.
//!
//! Windows gives a normal user no CPU die temperature on many PCs (see extsensors.rs), no CPU package power on AMD,
//! often no temperature or power of a graphics card that is not NVIDIA's, and no temperature of drives behind some
//! controllers: reading them takes a kernel driver. LHM has one and publishes its whole sensor tree on a web server
//! of its own, so PulseTray only has to ask it: `GET http://127.0.0.1:<port>/data.json`.
//!
//! Nothing read here gets a tile of its own: each value only fills a gap in the tile it belongs to (metrics.rs),
//! and only where the app's own sources have nothing.
//!
//! * The host is always this PC (127.0.0.1); only the port is a setting.
//! * The LHM that PulseTray sets up (lhmsetup.rs) only answers with a password (HTTP Basic). LHM keeps that
//!   password in a curious way: every time it saves its settings it stores the SHA-256 of the password it was
//!   started with, and the next start takes that text as the password. The password after `k` saves is therefore
//!   SHA-256 applied `k` times to the one PulseTray generated (`password`); when the current one is refused, the
//!   next ones are tried (`Thread::ask`).
//! * An LHM someone started themselves (no password) is read just the same.
//! * The asking happens on a thread of its own with short time limits, never on the sampler's tick: a slow or
//!   absent LHM cannot hold up the numbers on screen. The sampler only copies the last answer (`report`).
//! * LHM not answering is the normal case on most PCs: the thread then asks rarely (`ABSENT`) and says nothing.
//! * Switched off in Settings, the thread does not run at all.
//!
//! The tree is LHM's own display tree: nested `Children`, every node with a `Text`; a sensor has `Value` / `Min` /
//! `Max` as display texts ("45,0 °C" with the decimal sign of the Windows language, "1200 RPM", "65,3 W") and, in
//! newer versions, `Type`, `SensorId` and `RawValue`; a hardware node has `HardwareId` (newer versions) and an
//! `ImageURL` naming its icon. Every field may be missing: what cannot be understood is skipped.

use serde::Serialize;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const DEFAULT_PORT: u16 = 8085;
/// The user name of the sensor page PulseTray sets up (the password is the secret, see lhmsetup.rs).
pub const USER: &str = "pulsetray";

/// Between two questions while LHM answers: popup open / popup closed (the charts' history and the temperature
/// alert still want the numbers then, but not as often).
const FAST: Duration = Duration::from_secs(2);
const SLOW: Duration = Duration::from_secs(6);
/// Between two questions while LHM does not answer.
const ABSENT: Duration = Duration::from_secs(15);
/// Failed questions in a row before readings that were there are given up (one slow answer is not "gone").
const MISSES: u32 = 3;
/// Readings older than this are not shown as current (the thread should have replaced them long before).
const STALE: Duration = Duration::from_secs(30);
/// Time limits of one question: connecting (a closed port on Windows otherwise takes two seconds to say no) and
/// the whole exchange.
const CONNECT_TIMEOUT: Duration = Duration::from_millis(500);
const TIMEOUT: Duration = Duration::from_millis(1000);
/// LHM's tree is some tens of kilobytes; whatever else listens on the port is not read to its end.
const MAX_BODY: u64 = 4 * 1024 * 1024;
/// How many later passwords are tried when the current one is refused: LHM saves its settings about once per
/// restart of the PC, so this covers years of restarts while PulseTray was not running. Each try is one request to
/// this PC (about a millisecond); a refused search is not repeated until the password changes.
const CHAIN_MAX: u32 = 4096;
/// How often the thread looks again at which set-up this PC has (a few file checks, see lhmsetup.rs).
const INSTALL_EVERY: Duration = Duration::from_secs(30);

const MAX_DEPTH: usize = 12;
const MAX_NODES: usize = 20_000;
const MAX_NAME: usize = 48;
/// Longest list of each kind that is passed on.
const MAX_LIST: usize = 16;
const MAX_GPUS: usize = 8;

// ---------------------------------------------------------------- what is read

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GpuReading {
    pub name: String,
    pub temp_c: Option<f32>,
    /// The fastest of the card's fans (0 = they stand still, as they do on an idle card).
    pub fan_rpm: Option<u32>,
    /// The whole card ("GPU Package" and the like), never one rail of it.
    pub power_w: Option<f32>,
    pub core_mhz: Option<u32>,
    pub mem_mhz: Option<u32>,
    /// Which adapter of the app's own GPU list this is (set by the sampler, see `match_gpus`); None = no safe match.
    pub luid: Option<String>,
}

/// One drive: its own (composite) temperature and the limits it reports for itself.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DriveReading {
    pub name: String,
    pub temp_c: f32,
    pub warn_c: Option<f32>,
    pub crit_c: Option<f32>,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Sensors {
    /// The package (Intel) / Tctl-Tdie (AMD) temperature, or the hottest core where there is no such sensor.
    pub cpu_temp_c: Option<f32>,
    /// The package power ("CPU Package" on Intel, "Package" on AMD); several sockets add up.
    pub cpu_power_w: Option<f32>,
    pub gpus: Vec<GpuReading>,
    /// One temperature per drive.
    pub drives: Vec<DriveReading>,
    /// The motherboard's name (the System tile's fallback where Windows names none).
    pub board: Option<String>,
    /// The CPU firmware's limiters (AMD's PM table: PPT, TDC, EDC, thermal limit), where this LHM's table layout for
    /// the CPU names both a value and its limit (see `cpu_limiters`).
    pub cpu_limits: Option<crate::cpulimit::Limiters>,
}

impl Sensors {
    const fn empty() -> Self {
        Self { cpu_temp_c: None, cpu_power_w: None, gpus: Vec::new(), drives: Vec::new(), board: None, cpu_limits: None }
    }
}

#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Switched off in Settings.
    #[default]
    Off,
    /// Switched on, the first answer is still to come.
    Waiting,
    /// LHM does not answer (not running, its web server is off, another port).
    Unavailable,
    /// LHM answers but refuses the password (its settings were changed elsewhere): Settings offers to repair.
    Denied,
    Ok,
}

/// Which LibreHardwareMonitor set-up this PC has (lhmsetup.rs decides; Settings and the "switch to invisible mode"
/// offer show it).
#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Install {
    /// None of PulseTray's (an LHM the user runs themselves may still answer).
    #[default]
    None,
    /// The visible one earlier versions put in `%LOCALAPPDATA%` (tray icon, started with an administrator prompt).
    Legacy,
    /// The invisible one: `%ProgramFiles%`, started by a scheduled task, while PulseTray runs.
    Service,
}

/// What the UI gets with every sample. The readings themselves are not sent: they are already in the tiles' own
/// values (metrics.rs), so only the state and the one fact no other value carries go out.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub status: Status,
    pub install: Install,
    /// The motherboard's name as LHM reads it.
    pub board: Option<String>,
    /// The CPU's own limiters through Sensor Support's SMU helper (smu.rs `Read::state`): "na", "missing" (a Ryzen
    /// 9000 whose set-up predates the helper: Settings offers the update), "stale", "unknown", "ok"; "" while the
    /// feature is off; "failed" with `smu_why`. Filled in by the sampler.
    pub smu: &'static str,
    /// Why the SMU helper reads nothing (smu.rs `Read::why`): "module", "pawnio", "refused", "cpu", "start".
    #[serde(skip_serializing_if = "str::is_empty")]
    pub smu_why: &'static str,
    /// This PulseTray version set the helper up already: no update is offered again.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub smu_tried: bool,
    /// PulseTray's own set-up of an earlier version keeps this laptop's graphics card awake (lhmsetup.rs
    /// `keeps_gpu_awake`): the update is offered. Filled in by the sampler.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub gpu_awake: bool,
    #[serde(skip)]
    pub sensors: Sensors,
}

// ---------------------------------------------------------------- reading a display value

#[derive(Clone, Copy, PartialEq, Debug)]
enum Unit {
    None,
    Celsius,
    Fahrenheit,
    Rpm,
    Watt,
    Mhz,
    Amp,
}

/// "45,0 °C" / "45.0 °C" / "113,0 °F" / "1200 RPM" / "65,3 W" / "4200 MHz" / "45.5" -> the number and its unit.
/// None for a text that is no number ("-", "") or carries a unit that is not read here (V, %, GB ...).
fn parse_display(s: &str) -> Option<(f32, Unit)> {
    let s = s.trim();
    let is_number_part = |c: char| c.is_ascii_digit() || c.is_whitespace() || matches!(c, '.' | ',' | '-' | '+' | '\'' | '\u{2212}');
    let cut = s.find(|c: char| !is_number_part(c)).unwrap_or(s.len());
    let (number, unit) = s.split_at(cut);
    let unit = unit.trim();
    let unit = if unit.is_empty() {
        Unit::None
    } else {
        // Only the letters count: the degree sign comes in several spellings (and breaks first in a wrong encoding).
        let unit = unit.to_lowercase();
        let letters: String = unit.chars().filter(char::is_ascii_alphanumeric).collect();
        match letters.as_str() {
            "c" => Unit::Celsius,
            "f" => Unit::Fahrenheit,
            "rpm" => Unit::Rpm,
            "w" => Unit::Watt,
            "mhz" => Unit::Mhz,
            "a" => Unit::Amp,
            // the one-character forms of the two units
            "" if unit.contains('\u{2103}') => Unit::Celsius,
            "" if unit.contains('\u{2109}') => Unit::Fahrenheit,
            _ => return None,
        }
    };
    Some((parse_number(number, matches!(unit, Unit::Rpm | Unit::Mhz))?, unit))
}

/// A number written in any Windows language: decimal comma or point, spaces / apostrophes between thousands.
/// `whole`: the value has no decimals (fan speeds), so a lone separator before three digits groups thousands.
fn parse_number(raw: &str, whole: bool) -> Option<f32> {
    let mut t: String = raw
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '\'')
        .map(|c| if c == '\u{2212}' { '-' } else { c })
        .collect();
    if !t.bytes().any(|b| b.is_ascii_digit()) {
        return None;
    }
    let dots = t.matches('.').count();
    let commas = t.matches(',').count();
    let decimals = |t: &str, sep: char| t.rsplit(sep).next().map_or(0, str::len);
    match (dots, commas) {
        (0, 0) => {}
        (1, 0) => {
            if whole && decimals(&t, '.') == 3 {
                t = t.replace('.', "");
            }
        }
        (0, 1) => {
            t = if whole && decimals(&t, ',') == 3 { t.replace(',', "") } else { t.replace(',', ".") };
        }
        // Several of one kind can only be grouping.
        (_, 0) => t = t.replace('.', ""),
        (0, _) => t = t.replace(',', ""),
        // Both: the one written last is the decimal sign (it must be the only one of its kind).
        _ => {
            let comma_last = t.rfind(',') > t.rfind('.');
            let (decimal, group, count) = if comma_last { (',', '.', commas) } else { ('.', ',', dots) };
            if count != 1 {
                return None;
            }
            t = t.replace(group, "").replace(decimal, ".");
        }
    }
    t.parse::<f32>().ok().filter(|v| v.is_finite())
}

fn value_of(v: Option<&Value>) -> Option<(f32, Unit)> {
    match v? {
        Value::String(s) => parse_display(s),
        Value::Number(n) => n.as_f64().map(|f| f as f32).filter(|f| f.is_finite()).map(|f| (f, Unit::None)),
        _ => None,
    }
}

// ---------------------------------------------------------------- walking the tree

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Cpu,
    Gpu,
    Drive,
    Other,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum What {
    Temp,
    Fan,
    Power,
    Clock,
    /// Amperes (a CPU's TDC / EDC).
    Current,
}

/// The hardware an identifier belongs to, by its first part: "/amdcpu/0", "/gpu-nvidia/0/temperature/0", "/nvme/1".
fn kind_of_id(id: &str) -> Option<Kind> {
    let first = id.trim_start_matches('/').split('/').next().unwrap_or("").to_ascii_lowercase();
    if first.is_empty() {
        None
    } else if first.contains("cpu") {
        Some(Kind::Cpu)
    } else if first.starts_with("gpu") {
        Some(Kind::Gpu)
    } else if matches!(first.as_str(), "nvme" | "hdd" | "ssd" | "storage" | "disk") {
        Some(Kind::Drive)
    } else {
        Some(Kind::Other)
    }
}

/// The same from a hardware node's icon (versions without `HardwareId`), for the hardware that matters here: CPU,
/// GPU, drive, and the motherboard with its sensor chip. Everything else (memory, battery, power supply; and the
/// icons of the groups inside a hardware node, some of which are shared with hardware) is found by its place in
/// the tree instead, see `owner`.
fn kind_of_icon(url: &str) -> Option<Kind> {
    let file = url.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
    match file.as_str() {
        "cpu.png" => Some(Kind::Cpu),
        "nvidia.png" | "ati.png" | "amd.png" | "intel.png" | "gpu.png" => Some(Kind::Gpu),
        "hdd.png" | "ssd.png" | "nvme.png" => Some(Kind::Drive),
        "mainboard.png" | "chip.png" => Some(Kind::Other),
        _ => None,
    }
}

/// Is this hardware node the motherboard itself (not its sensor chip)?
fn is_board(obj: &Map<String, Value>) -> bool {
    let id = text_of(obj, "HardwareId").map(|h| h.trim_start_matches('/').split('/').next().unwrap_or("").to_ascii_lowercase());
    match id {
        Some(first) => first == "motherboard" || first == "mainboard",
        None => text_of(obj, "ImageURL").is_some_and(|u| u.to_ascii_lowercase().ends_with("/mainboard.png")),
    }
}

/// A node on the way down to a sensor.
struct Frame {
    id: usize,
    text: String,
    /// Some = a hardware node.
    kind: Option<Kind>,
}

/// One reading with the hardware it belongs to.
struct Raw {
    hw: usize,
    hw_name: String,
    kind: Kind,
    what: What,
    name: String,
    value: f32,
}

#[derive(Default)]
struct Walked {
    raw: Vec<Raw>,
    board: Option<String>,
    seen: usize,
}

/// A name as it is shown: one line, no control characters, not endless.
fn clean(s: &str) -> String {
    let words: Vec<&str> = s.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect();
    words.join(" ").chars().take(MAX_NAME).collect()
}

fn text_of(obj: &Map<String, Value>, key: &str) -> Option<String> {
    obj.get(key).and_then(Value::as_str).map(str::to_string)
}

/// What a node reads, if it is a reading of a kind used here: `Type` decides where it is given (newer versions),
/// then the sensor's identifier, then the unit of the value. Temperatures come back in °C.
fn reading(obj: &Map<String, Value>) -> Option<(What, f32)> {
    let by_type = obj.get("Type").and_then(Value::as_str).map(|t| match t.to_ascii_lowercase().as_str() {
        "temperature" => Some(What::Temp),
        "fan" => Some(What::Fan),
        "power" => Some(What::Power),
        "clock" => Some(What::Clock),
        "current" => Some(What::Current),
        _ => None,
    });
    let by_id = obj.get("SensorId").and_then(Value::as_str).map(|id| {
        let id = id.to_ascii_lowercase();
        if id.contains("/temperature/") {
            Some(What::Temp)
        } else if id.contains("/fan/") {
            Some(What::Fan)
        } else if id.contains("/power/") {
            Some(What::Power)
        } else if id.contains("/clock/") {
            Some(What::Clock)
        } else if id.contains("/current/") {
            Some(What::Current)
        } else {
            None
        }
    });
    // Some(None): the node says what it is, and it is something else (a voltage, a load ...).
    let declared = by_type.or(by_id);
    if declared == Some(None) {
        return None;
    }
    let (number, unit) = value_of(obj.get("Value")).or_else(|| value_of(obj.get("RawValue")))?;
    let natural = match unit {
        Unit::Celsius | Unit::Fahrenheit => Some(What::Temp),
        Unit::Rpm => Some(What::Fan),
        Unit::Watt => Some(What::Power),
        Unit::Mhz => Some(What::Clock),
        Unit::Amp => Some(What::Current),
        Unit::None => None,
    };
    let what = match (declared.flatten(), natural) {
        // a unit that does not fit what the node says it is: something is off, better nothing
        (Some(d), Some(n)) if d != n => return None,
        (Some(d), _) => d,
        (None, Some(n)) => n,
        (None, None) => return None,
    };
    let value = if what == What::Temp && unit == Unit::Fahrenheit { (number - 32.0) * 5.0 / 9.0 } else { number };
    Some((what, value))
}

/// The hardware a sensor at the end of `stack` belongs to: (node, name, kind if the tree says it).
fn owner(stack: &[Frame]) -> (usize, String, Option<Kind>) {
    if let Some(i) = stack.iter().rposition(|f| f.kind.is_some()) {
        // A motherboard's sensor chip is a hardware node inside the motherboard's: the board names the group.
        let mut top = i;
        if stack[i].kind == Some(Kind::Other) {
            while top > 0 && stack[top - 1].kind == Some(Kind::Other) {
                top -= 1;
            }
        }
        let name = if stack[top].text.is_empty() { &stack[i].text } else { &stack[top].text };
        return (stack[i].id, name.clone(), stack[i].kind);
    }
    // No node says it is hardware: by LHM's layout it is the one above the sensor's group.
    match stack.len() {
        0 => (0, String::new(), None),
        1 => (stack[0].id, stack[0].text.clone(), None),
        n => (stack[n - 2].id, stack[n - 2].text.clone(), None),
    }
}

fn walk(node: &Value, stack: &mut Vec<Frame>, out: &mut Walked) {
    let Some(obj) = node.as_object() else { return };
    if stack.len() >= MAX_DEPTH || out.seen >= MAX_NODES {
        return;
    }
    out.seen += 1;
    let id = out.seen;
    let text = clean(&text_of(obj, "Text").unwrap_or_default());
    let children = obj.get("Children").and_then(Value::as_array).filter(|c| !c.is_empty());
    let hardware = text_of(obj, "HardwareId")
        .and_then(|h| kind_of_id(&h))
        .or_else(|| text_of(obj, "ImageURL").and_then(|u| kind_of_icon(&u)));
    if hardware.is_some() && out.board.is_none() && !text.is_empty() && is_board(obj) {
        out.board = Some(text.clone());
    }
    let leaf = hardware.is_none() && (children.is_none() || obj.contains_key("SensorId") || obj.contains_key("Type"));
    if let Some((what, value)) = leaf.then(|| reading(obj)).flatten() {
        let (hw, hw_name, kind) = owner(stack);
        let kind = kind
            .or_else(|| text_of(obj, "SensorId").and_then(|s| kind_of_id(&s)))
            .unwrap_or(Kind::Other);
        out.raw.push(Raw { hw, hw_name, kind, what, name: text.clone(), value });
    }
    let Some(children) = children else { return };
    stack.push(Frame { id, text, kind: hardware });
    for child in children {
        walk(child, stack, out);
    }
    stack.pop();
}

// ---------------------------------------------------------------- from the readings to the compact model

/// A temperature a sensor in a PC can really have (0, 127.5 or -55 is an input nothing is connected to).
fn plausible_temp(t: f32) -> bool {
    t.is_finite() && t > 1.0 && t < 125.0
}

fn plausible_rpm(v: f32) -> Option<u32> {
    (v.is_finite() && (0.0..=25_000.0).contains(&v)).then_some(v.round() as u32)
}

/// A power a CPU or graphics card draws (0 W is what a counter reads before its first interval: no reading yet).
fn plausible_power(w: f32) -> bool {
    w.is_finite() && w > 0.0 && w < 1500.0
}

fn plausible_mhz(v: f32) -> Option<u32> {
    (v.is_finite() && (1.0..=20_000.0).contains(&v)).then_some(v.round() as u32)
}

/// LHM lists limits and other facts among the temperatures (a drive's "Warning Temperature", a memory module's
/// "Thermal Sensor High Limit" and "Temperature Sensor Resolution", a core's "Distance to TjMax"): those are no
/// readings of how warm something is right now.
fn is_fact(name: &str) -> bool {
    let n = name.to_lowercase();
    ["limit", "warning", "critical", "resolution", "distance", "tjmax"].iter().any(|k| n.contains(k))
}

/// How good a CPU temperature sensor stands for "the CPU": lower is better.
fn cpu_rank(name: &str) -> u8 {
    let n = name.to_lowercase();
    if n.contains("average") {
        3
    } else if n.contains("max") {
        1
    } else if n.contains("package") || ((n.contains("tctl") || n.contains("tdie")) && !n.contains("ccd")) {
        0
    } else if n.contains("core") || n.contains("ccd") {
        2
    } else {
        4
    }
}

fn words(name: &str) -> Vec<String> {
    name.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// Which power sensor of a CPU is the whole package: Intel's "CPU Package", AMD's "Package" (lower is better).
/// A part of the package (cores, graphics, memory, the platform, the SoC rail, an SVI2 estimate) never stands
/// in for it: a CPU without a package sensor has no power here.
fn cpu_power_rank(name: &str) -> Option<u8> {
    let w = words(name);
    let parts = ["core", "cores", "graphics", "gpu", "memory", "dram", "platform", "psys", "soc", "svi2", "ia", "uncore", "tfn", "smu"];
    if w.iter().any(|x| parts.contains(&x.as_str())) {
        return None;
    }
    match w.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["package"] | ["cpu", "package"] => Some(0),
        _ if w.iter().any(|x| x == "package") => Some(1),
        _ => None,
    }
}

/// Which power sensor of a graphics card is the whole card (lower is better): NVIDIA's and AMD's "GPU Package",
/// otherwise a total / board / PPT reading. A rail ("GPU Core", "GPU SoC", "GPU Memory") is no card power.
fn gpu_power_rank(name: &str) -> Option<u8> {
    let w = words(name);
    let w: Vec<&str> = w.iter().map(String::as_str).filter(|x| *x != "gpu").collect();
    match w.as_slice() {
        ["package"] => Some(0),
        ["total"] | ["board"] | ["board", "power"] | ["total", "board", "power"] | ["power"] | ["ppt"] | ["total", "power"] => Some(1),
        _ => None,
    }
}

fn hottest(values: impl Iterator<Item = f32>) -> Option<f32> {
    values.reduce(f32::max)
}

fn build(walked: Walked) -> Sensors {
    let Walked { raw, board, .. } = walked;
    let mut out = Sensors { board, ..Sensors::default() };
    let temp_ok = |r: &&Raw| r.what == What::Temp && !is_fact(&r.name) && plausible_temp(r.value);

    // CPU temperature: the best kind of sensor there is; of several of that kind (cores, two sockets) the hottest.
    let cpu: Vec<(u8, f32)> = raw.iter().filter(|r| r.kind == Kind::Cpu).filter(temp_ok).map(|r| (cpu_rank(&r.name), r.value)).collect();
    if let Some(best) = cpu.iter().map(|(rank, _)| *rank).min() {
        out.cpu_temp_c = hottest(cpu.iter().filter(|(rank, _)| *rank == best).map(|(_, v)| *v));
    }

    // CPU power: the package sensor of every CPU (two sockets draw twice).
    let mut cpu_nodes: Vec<usize> = Vec::new();
    for r in raw.iter().filter(|r| r.kind == Kind::Cpu) {
        if !cpu_nodes.contains(&r.hw) {
            cpu_nodes.push(r.hw);
        }
    }
    let packages: Vec<f32> = cpu_nodes
        .iter()
        .filter_map(|hw| {
            raw.iter()
                .filter(|r| r.hw == *hw && r.kind == Kind::Cpu && r.what == What::Power && plausible_power(r.value))
                .filter_map(|r| cpu_power_rank(&r.name).map(|rank| (rank, r.value)))
                .min_by_key(|(rank, _)| *rank)
                .map(|(_, v)| v)
        })
        .collect();
    if !packages.is_empty() {
        out.cpu_power_w = Some(packages.iter().sum());
    }
    out.cpu_limits = cpu_nodes.first().and_then(|hw| cpu_limiters(&raw, *hw, out.cpu_temp_c));

    // GPUs and drives: one entry per hardware node, in the tree's order.
    let mut nodes: Vec<(usize, Kind)> = Vec::new();
    for r in &raw {
        if matches!(r.kind, Kind::Gpu | Kind::Drive) && !nodes.contains(&(r.hw, r.kind)) {
            nodes.push((r.hw, r.kind));
        }
    }
    for (hw, kind) in nodes {
        let of_node = || raw.iter().filter(move |r| r.hw == hw && r.kind == kind);
        let temps: Vec<(String, f32)> = of_node().filter(temp_ok).map(|r| (r.name.to_lowercase(), r.value)).collect();
        let name = of_node().next().map(|r| r.hw_name.clone()).unwrap_or_default();
        if kind == Kind::Gpu {
            let is_spot = |n: &str| n.contains("hot spot") || n.contains("hotspot");
            let hot_spot = hottest(temps.iter().filter(|(n, _)| is_spot(n)).map(|(_, v)| *v));
            let core = hottest(temps.iter().filter(|(n, _)| n == "gpu core" || n == "core" || n == "gpu" || n == "gpu temperature").map(|(_, v)| *v));
            // A voltage regulator's temperature ("GPU VR SoC", "GPU VR VDDC") is not the card's: a card with nothing
            // else has no temperature here.
            let is_vr = |n: &str| n.split_whitespace().any(|w| w == "vr" || w == "vrm");
            let other = hottest(temps.iter().filter(|(n, _)| !is_spot(n) && !is_vr(n)).map(|(_, v)| *v));
            let fan_rpm = of_node().filter(|r| r.what == What::Fan).filter_map(|r| plausible_rpm(r.value)).max();
            let power_w = of_node()
                .filter(|r| r.what == What::Power && plausible_power(r.value))
                .filter_map(|r| gpu_power_rank(&r.name).map(|rank| (rank, r.value)))
                .min_by_key(|(rank, _)| *rank)
                .map(|(_, v)| v);
            let clock = |names: &[&str]| {
                of_node()
                    .filter(|r| r.what == What::Clock && names.contains(&r.name.to_lowercase().as_str()))
                    .find_map(|r| plausible_mhz(r.value))
            };
            let core_mhz = clock(&["gpu core", "core", "gpu clock"]);
            let mem_mhz = clock(&["gpu memory", "memory", "gpu memory clock"]);
            let temp_c = core.or(other).or(hot_spot);
            let any = temp_c.is_some() || fan_rpm.is_some() || power_w.is_some() || core_mhz.is_some() || mem_mhz.is_some();
            if any && out.gpus.len() < MAX_GPUS {
                out.gpus.push(GpuReading { name, temp_c, fan_rpm, power_w, core_mhz, mem_mhz, luid: None });
            }
        } else {
            // "Temperature" is the drive's own (composite) reading; numbered ones are single sensors inside it.
            let own = temps.iter().find(|(n, _)| n == "temperature" || n.contains("composite")).map(|(_, v)| *v);
            // the limits the drive reports for itself (shown as facts among its temperatures)
            let limit = |key: &str| {
                of_node()
                    .filter(|r| r.what == What::Temp && plausible_temp(r.value))
                    .find(|r| {
                        let n = r.name.to_lowercase();
                        n.contains(key) && n.contains("temperature")
                    })
                    .map(|r| r.value)
            };
            if let Some(temp_c) = own.or_else(|| hottest(temps.iter().map(|(_, v)| *v))) {
                // a drive is shown by its name: one without is not listed
                if out.drives.len() < MAX_LIST && !name.is_empty() {
                    out.drives.push(DriveReading { name, temp_c, warn_c: limit("warning"), crit_c: limit("critical") });
                }
            }
        }
    }
    out
}

/// The CPU firmware's limiters of one CPU node, as LHM names the readings of AMD's PM table: "CPU PPT" with
/// "CPU PPT Limit" (W), "TDC" with "TDC Limit" and "EDC" with "EDC Limit" (A), the "Package" temperature (or the
/// CPU's own) with "CPU Temperature Limit". A limiter counts only with both its value and its limit: LHM 0.9.6 has
/// limits in no table layout (its Zen 4 one gives "CPU PPT" / "TDC" / "EDC" values alone, Zen 5 gives none); later
/// versions name them for Zen 5 (table version 0x00621202). None without a single pair.
fn cpu_limiters(raw: &[Raw], hw: usize, cpu_temp: Option<f32>) -> Option<crate::cpulimit::Limiters> {
    use crate::cpulimit::{Limiters, Pair};
    let find = |what: What, name: &str| {
        raw.iter()
            .find(|r| r.hw == hw && r.kind == Kind::Cpu && r.what == what && r.name.eq_ignore_ascii_case(name) && r.value.is_finite())
            .map(|r| r.value)
    };
    let temp = find(What::Temp, "package").filter(|t| plausible_temp(*t)).or(cpu_temp);
    let l = Limiters {
        ppt: Pair::of(find(What::Power, "cpu ppt"), find(What::Power, "cpu ppt limit")),
        tdc: Pair::of(find(What::Current, "tdc"), find(What::Current, "tdc limit")),
        edc: Pair::of(find(What::Current, "edc"), find(What::Current, "edc limit")),
        thm: Pair::of(temp, find(What::Temp, "cpu temperature limit").filter(|t| plausible_temp(*t))),
        source: "smu",
        origin: "lhm",
        ..Limiters::default()
    };
    l.has_pairs().then_some(l)
}

/// LHM's `data.json` -> the compact model. None when the text is not LHM's tree at all (another program answers
/// on the port); a tree without a single reading used here is an empty model.
pub fn parse(json: &str) -> Option<Sensors> {
    let root: Value = serde_json::from_str(json).ok()?;
    root.as_object()?.get("Children")?.as_array()?;
    let mut walked = Walked::default();
    walk(&root, &mut Vec::new(), &mut walked);
    Some(build(walked))
}

// ---------------------------------------------------------------- which of the app's GPUs / drives is which

fn norm_gpu(s: &str) -> String {
    let s = s.to_lowercase().replace("(r)", " ").replace("(tm)", " ");
    s.split_whitespace().filter(|w| !matches!(*w, "nvidia" | "amd" | "ati" | "intel")).collect::<Vec<_>>().join(" ")
}

/// A drive's model as both sides name it: Windows may add the bus ("... SCSI Disk Device", "NVMe ...").
fn norm_drive(s: &str) -> String {
    words(s)
        .into_iter()
        .filter(|w| !matches!(w.as_str(), "nvme" | "ata" | "scsi" | "sata" | "usb" | "disk" | "device"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// For every item of the app's list (`app`): which of LHM's (`lhm`) it is. The two lists come in different orders,
/// so the only safe link is the name, and only when it is unambiguous: two identical items get no match rather
/// than each other's reading (the same rule as NVML, see gpusensors.rs). One item on each side needs no name.
fn match_by(app: &[String], lhm: &[String], norm: fn(&str) -> String) -> Vec<Option<usize>> {
    if app.len() == 1 && lhm.len() == 1 {
        return vec![Some(0)];
    }
    app.iter()
        .map(|name| {
            let me = norm(name);
            if me.is_empty() || app.iter().filter(|n| norm(n) == me).count() != 1 {
                return None;
            }
            let mut hits = lhm.iter().enumerate().filter(|(_, n)| norm(n) == me).map(|(i, _)| i);
            match (hits.next(), hits.next()) {
                (Some(i), None) => Some(i),
                _ => None,
            }
        })
        .collect()
}

/// GPUs: the app's names as DXGI gives them.
pub fn match_gpus(app: &[String], lhm: &[String]) -> Vec<Option<usize>> {
    match_by(app, lhm, norm_gpu)
}

/// Drives: the app's models as Windows names them (hardware.rs).
pub fn match_drives(app: &[String], lhm: &[String]) -> Vec<Option<usize>> {
    match_by(app, lhm, norm_drive)
}

// ---------------------------------------------------------------- the password

/// The password LHM accepts after it saved its settings `step` times (see the module notes): SHA-256 as lower-case
/// hex, applied `step` times to the secret.
pub fn password(secret: &str, step: u32) -> String {
    let mut p = secret.to_string();
    for _ in 0..step {
        p = next_password(&p);
    }
    p
}

fn next_password(p: &str) -> String {
    Sha256::digest(p.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// The secret of the sensor page PulseTray set up, and how many of LHM's saves it has followed.
#[derive(Clone, Debug, PartialEq)]
pub struct Auth {
    pub secret: String,
    pub step: u32,
}

// ---------------------------------------------------------------- asking LHM (a thread of its own)

struct Shared {
    status: Status,
    sensors: Sensors,
    at: Option<Instant>,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared { status: Status::Off, sensors: Sensors::empty(), at: None });
/// The setting as it was last applied: (on, port).
static CONFIG: Mutex<(bool, u16)> = Mutex::new((false, DEFAULT_PORT));
/// Counts every change of the setting: a thread only lives (and only writes) while it is its own number.
static GENERATION: AtomicU64 = AtomicU64::new(0);
static PORT: AtomicU16 = AtomicU16::new(DEFAULT_PORT);
/// The popup is open.
static FOREGROUND: AtomicBool = AtomicBool::new(false);
/// The popup was just opened: ask now rather than at the end of a long wait.
static KICK: AtomicBool = AtomicBool::new(false);
/// LHM was just started from here (lhmsetup.rs): until then it is expected to answer any moment.
static EXPECTED_UNTIL: Mutex<Option<Instant>> = Mutex::new(None);
/// How long a freshly started LHM is given (the admin prompt, its own start-up, perhaps its driver's set-up).
const EXPECTED_FOR: Duration = Duration::from_secs(120);
/// The password of PulseTray's own LHM (None: no such LHM, nothing is sent).
static AUTH: Mutex<Option<Auth>> = Mutex::new(None);
/// Which set-up this PC has, as last looked at.
static INSTALL: Mutex<Install> = Mutex::new(Install::None);
/// Looks at the disk for the set-up (lhmsetup.rs, given at start-up; none in the tests) ...
static INSTALL_PROBE: Mutex<Option<fn() -> Install>> = Mutex::new(None);
/// ... and keeps the password's step when it moved on.
static STEP_SAVER: Mutex<Option<fn(u32)>> = Mutex::new(None);
/// PulseTray's own LHM runs only while it is read: (start it, stop it), given by lhmsetup.rs.
static POWER: Mutex<Option<(fn() -> bool, fn())>> = Mutex::new(None);
/// How long after a start (or a failed one) it is started again when it still does not answer.
const START_AGAIN: Duration = Duration::from_secs(5 * 60);
/// How long one that was started has until it counts as missing (it needs a few seconds).
const STARTS_WITHIN: Duration = Duration::from_secs(30);

/// A lock that a panic elsewhere has poisoned still holds usable data (plain values, written in one go).
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Write the shared state, unless the setting has changed since `generation` (None = the setting itself writes).
fn publish(generation: Option<u64>, status: Status, sensors: Sensors) {
    let mut s = lock(&SHARED);
    if generation.is_some_and(|g| g != GENERATION.load(Ordering::SeqCst)) {
        return;
    }
    *s = Shared { status, sensors, at: Some(Instant::now()) };
}

/// Settings > "Sensor Support" and its port. On: the thread starts; off: it ends and the readings go.
pub fn configure(enabled: bool, port: u16) {
    let port = if port == 0 { DEFAULT_PORT } else { port };
    let mut cfg = lock(&CONFIG);
    if *cfg == (enabled, port) {
        return;
    }
    *cfg = (enabled, port);
    PORT.store(port, Ordering::SeqCst);
    // The thread of the old setting (if any) sees the new number and ends.
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    if !enabled {
        publish(None, Status::Off, Sensors::default());
        let power = *lock(&POWER);
        if let Some((_, stop)) = power {
            std::thread::spawn(stop);
        }
        return;
    }
    publish(None, Status::Waiting, Sensors::default());
    let started = std::thread::Builder::new().name("lhm".into()).spawn(move || run(generation));
    if started.is_err() {
        *cfg = (false, port);
        publish(None, Status::Off, Sensors::default());
    }
}

/// The password of PulseTray's own LHM (after a set-up, or read back at start-up); None after a removal.
pub fn set_auth(auth: Option<Auth>) {
    *lock(&AUTH) = auth;
    KICK.store(true, Ordering::Relaxed);
}

pub fn auth() -> Option<Auth> {
    lock(&AUTH).clone()
}

/// How the set-up is found on disk, how a moved-on password step is kept, and how LHM starts and stops (lhmsetup.rs).
pub fn set_hooks(probe: fn() -> Install, saver: fn(u32), start: fn() -> bool, stop: fn()) {
    *lock(&INSTALL_PROBE) = Some(probe);
    *lock(&STEP_SAVER) = Some(saver);
    *lock(&POWER) = Some((start, stop));
}

/// Looks at the set-up again now (after a set-up step), not only at the thread's next round.
pub fn refresh_install() {
    let probe = *lock(&INSTALL_PROBE);
    if let Some(probe) = probe {
        *lock(&INSTALL) = probe();
    }
}

/// The sampler says on every tick whether the popup is open (the readings are asked for more often then).
pub fn set_foreground(visible: bool) {
    if FOREGROUND.swap(visible, Ordering::Relaxed) != visible && visible {
        KICK.store(true, Ordering::Relaxed);
    }
}

/// LHM was just started: for a while it is asked often, and "not there yet" is shown as waiting, not as missing.
pub fn expect_soon() {
    *lock(&EXPECTED_UNTIL) = Some(Instant::now() + EXPECTED_FOR);
    KICK.store(true, Ordering::Relaxed);
}

fn expected() -> bool {
    lock(&EXPECTED_UNTIL).is_some_and(|t| Instant::now() < t)
}

/// Does an LHM answer on this port right now (with PulseTray's password where it has one)? One question with the
/// usual short time limits (Settings asks this when the feature is switched on; never called from the sampler).
pub fn answers(port: u16) -> bool {
    let auth = auth();
    let pass = auth.as_ref().map(|a| password(&a.secret, a.step));
    matches!(fetch(&agent(), port, pass.as_deref()), Fetched::Body(body) if parse(&body).is_some())
}

/// The last answer, for the sampler: a copy, never a network call.
pub fn report() -> Report {
    let install = *lock(&INSTALL);
    let s = lock(&SHARED);
    if s.status == Status::Ok && s.at.is_none_or(|t| t.elapsed() > STALE) {
        return Report { status: Status::Unavailable, install, ..Report::default() };
    }
    Report { status: s.status, install, board: s.sensors.board.clone(), sensors: s.sensors.clone(), ..Report::default() }
}

/// What one question's result means for what is shown.
#[derive(Debug, PartialEq)]
enum Outcome {
    /// New readings.
    Fresh,
    /// No answer this time: the readings on screen stay for now.
    Keep,
    /// No answer (again): nothing to show.
    Lost,
    /// No answer yet from an LHM that was just started.
    Starting,
}

/// Keeps count of the unanswered questions: when to give the readings up and how long to wait.
#[derive(Default)]
struct Backoff {
    misses: u32,
    have: bool,
}

impl Backoff {
    /// `expected`: LHM was just started and should answer any moment.
    fn step(&mut self, answered: bool, expected: bool) -> Outcome {
        if answered {
            self.misses = 0;
            self.have = true;
            return Outcome::Fresh;
        }
        self.misses = self.misses.saturating_add(1);
        if self.have && self.misses < MISSES {
            Outcome::Keep
        } else {
            self.have = false;
            if expected { Outcome::Starting } else { Outcome::Lost }
        }
    }

    /// How long until the next question.
    fn delay(&self, foreground: bool, expected: bool) -> Duration {
        if !self.have {
            if expected { FAST } else { ABSENT }
        } else if self.misses > 0 || foreground {
            FAST
        } else {
            SLOW
        }
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .timeout_global(Some(TIMEOUT))
        .max_redirects(0)
        // This PC itself: a proxy from the environment must not get in the way.
        .proxy(None)
        // a 401 is an answer here (the password was refused), not a failure of the request
        .http_status_as_error(false)
        .user_agent("PulseTray")
        .build()
        .into()
}

/// What one question brought.
#[derive(Debug, PartialEq)]
enum Fetched {
    Body(String),
    /// 401: the password was refused (or one is needed and none was sent).
    Denied,
    /// Anything else: no answer, another status, a body that cannot be read.
    Failed,
}

/// `Authorization: Basic ...` for PulseTray's user and this password.
fn basic(pass: &str) -> String {
    use base64::Engine;
    format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{USER}:{pass}")))
}

/// One question, with a password when there is one.
fn fetch(agent: &ureq::Agent, port: u16, pass: Option<&str>) -> Fetched {
    let url = format!("http://127.0.0.1:{port}/data.json");
    let mut req = agent.get(&url);
    if let Some(p) = pass {
        req = req.header("Authorization", basic(p));
    }
    let Ok(mut resp) = req.call() else { return Fetched::Failed };
    match resp.status().as_u16() {
        200 => resp.body_mut().with_config().limit(MAX_BODY).read_to_string().map_or(Fetched::Failed, Fetched::Body),
        401 => Fetched::Denied,
        _ => Fetched::Failed,
    }
}

/// What a question with PulseTray's password led to (see `ask`).
#[derive(Debug, PartialEq)]
enum Asked {
    Body(String),
    Denied,
    Failed,
}

/// One question; when the password is refused, the later ones of the chain are tried (at most up to `CHAIN_MAX`
/// steps past the known one, and once per secret: a refused search is not repeated every round). The step that
/// worked comes back with the body.
fn ask(get: &mut dyn FnMut(Option<&str>) -> Fetched, auth: Option<&Auth>, searched: &mut Option<String>) -> (Asked, Option<u32>) {
    let Some(a) = auth else {
        return match get(None) {
            Fetched::Body(b) => (Asked::Body(b), None),
            Fetched::Denied => (Asked::Denied, None),
            Fetched::Failed => (Asked::Failed, None),
        };
    };
    let mut pass = password(&a.secret, a.step);
    match get(Some(&pass)) {
        Fetched::Body(b) => return (Asked::Body(b), None),
        Fetched::Failed => return (Asked::Failed, None),
        Fetched::Denied => {}
    }
    if searched.as_deref() == Some(a.secret.as_str()) {
        return (Asked::Denied, None);
    }
    for k in a.step.saturating_add(1)..=a.step.saturating_add(CHAIN_MAX) {
        pass = next_password(&pass);
        match get(Some(&pass)) {
            Fetched::Body(b) => return (Asked::Body(b), Some(k)),
            Fetched::Failed => return (Asked::Failed, None),
            Fetched::Denied => {}
        }
    }
    *searched = Some(a.secret.clone());
    (Asked::Denied, None)
}

/// The password moved on: kept here and on disk (only while it is still the same secret).
fn advance(secret: &str, step: u32) {
    {
        let mut a = lock(&AUTH);
        match a.as_mut() {
            Some(a) if a.secret == secret => a.step = step,
            _ => return,
        }
    }
    let saver = *lock(&STEP_SAVER);
    if let Some(save) = saver {
        save(step);
    }
}

fn alive(generation: u64) -> bool {
    GENERATION.load(Ordering::SeqCst) == generation
}

/// Is it time to start LHM? At once the first time, then with long pauses: something may keep it from running.
fn start_is_due(since: Option<Duration>) -> bool {
    since.is_none_or(|t| t >= START_AGAIN)
}

fn run(generation: u64) {
    let agent = agent();
    let mut backoff = Backoff::default();
    let mut searched: Option<String> = None;
    let mut install_at: Option<Instant> = None;
    let mut started_at: Option<Instant> = None;
    while alive(generation) {
        let asked_at = Instant::now();
        if install_at.is_none_or(|t| t.elapsed() >= INSTALL_EVERY) {
            refresh_install();
            install_at = Some(Instant::now());
        }
        let port = PORT.load(Ordering::SeqCst);
        let auth = auth();
        let (answer, moved) = ask(&mut |pass| fetch(&agent, port, pass), auth.as_ref(), &mut searched);
        if let (Some(a), Some(step)) = (&auth, moved) {
            advance(&a.secret, step);
        }
        let (sensors, denied) = match answer {
            Asked::Body(body) => (parse(&body), false),
            Asked::Denied => (None, true),
            Asked::Failed => (None, false),
        };
        // nothing on the port: PulseTray's own LHM is started (whatever answers, even with a refusal, is left alone)
        if sensors.is_none() && !denied && !expected() && start_is_due(started_at.map(|t| t.elapsed())) {
            started_at = Some(Instant::now());
            let power = *lock(&POWER);
            if alive(generation) && power.is_some_and(|(start, _)| start()) {
                *lock(&EXPECTED_UNTIL) = Some(Instant::now() + STARTS_WITHIN);
            }
        }
        let expected = expected();
        match (backoff.step(sensors.is_some(), expected), sensors) {
            (Outcome::Fresh, Some(s)) => publish(Some(generation), Status::Ok, s),
            (Outcome::Keep, _) => {}
            (Outcome::Starting, _) => publish(Some(generation), Status::Waiting, Sensors::default()),
            _ if denied => publish(Some(generation), Status::Denied, Sensors::default()),
            _ => publish(Some(generation), Status::Unavailable, Sensors::default()),
        }
        // Wait in short steps: the thread ends soon after the setting is switched off, and a popup that opens
        // gets its numbers without waiting out a long pause (but never sooner than `FAST` after the last question).
        let mut until = asked_at + backoff.delay(FOREGROUND.load(Ordering::Relaxed), expected);
        while alive(generation) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(200));
            if KICK.swap(false, Ordering::Relaxed) {
                until = until.min(asked_at + FAST);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_silent_lhm_is_started_at_once_and_then_with_long_pauses() {
        assert!(start_is_due(None));
        assert!(!start_is_due(Some(Duration::from_secs(10))));
        assert!(!start_is_due(Some(Duration::from_secs(299))));
        assert!(start_is_due(Some(START_AGAIN)));
        const { assert!(STARTS_WITHIN.as_secs() < START_AGAIN.as_secs()) };
    }

    // ---- display values

    #[test]
    fn decimal_comma_and_decimal_point_read_the_same() {
        assert_eq!(parse_display("45,0 °C"), Some((45.0, Unit::Celsius)));
        assert_eq!(parse_display("45.0 °C"), Some((45.0, Unit::Celsius)));
        assert_eq!(parse_display("  38,5\u{a0}°C "), Some((38.5, Unit::Celsius)), "a no-break space before the unit");
        assert_eq!(parse_display("-3,5 °C"), Some((-3.5, Unit::Celsius)));
        assert_eq!(parse_display("\u{2212}3,5 °C"), Some((-3.5, Unit::Celsius)), "a typographic minus");
        assert_eq!(parse_display("113,0 °F"), Some((113.0, Unit::Fahrenheit)));
        assert_eq!(parse_display("45,0 \u{fffd}C"), Some((45.0, Unit::Celsius)), "a degree sign lost to a wrong encoding");
        assert_eq!(parse_display("45,0 ºC"), Some((45.0, Unit::Celsius)), "the ordinal sign some fonts use for it");
        assert_eq!(parse_display("45,0 \u{2103}"), Some((45.0, Unit::Celsius)), "the one-character unit");
        assert_eq!(parse_display("113 \u{2109}"), Some((113.0, Unit::Fahrenheit)));
        assert_eq!(parse_display("45.5"), Some((45.5, Unit::None)));
    }

    #[test]
    fn power_and_clock_values_are_read_with_their_units() {
        assert_eq!(parse_display("88,1 W"), Some((88.1, Unit::Watt)));
        assert_eq!(parse_display("65.3 W"), Some((65.3, Unit::Watt)));
        assert_eq!(parse_display("1.234,5 W"), Some((1234.5, Unit::Watt)));
        assert_eq!(parse_display("5281,0 MHz"), Some((5281.0, Unit::Mhz)));
        assert_eq!(parse_display("810 MHz"), Some((810.0, Unit::Mhz)));
        assert_eq!(parse_display("5.281 MHz"), Some((5281.0, Unit::Mhz)), "a clock has no decimals worth reading: grouping");
        assert_eq!(parse_display("100,0 MHz"), Some((100.0, Unit::Mhz)));
    }

    #[test]
    fn fan_speeds_are_whole_numbers_whatever_groups_the_thousands() {
        assert_eq!(parse_display("1200 RPM"), Some((1200.0, Unit::Rpm)));
        assert_eq!(parse_display("0 RPM"), Some((0.0, Unit::Rpm)));
        assert_eq!(parse_display("1.200 RPM"), Some((1200.0, Unit::Rpm)), "Turkish / German grouping");
        assert_eq!(parse_display("1,200 RPM"), Some((1200.0, Unit::Rpm)), "English grouping");
        assert_eq!(parse_display("1\u{a0}200 rpm"), Some((1200.0, Unit::Rpm)), "French grouping");
        assert_eq!(parse_display("1'200 RPM"), Some((1200.0, Unit::Rpm)), "Swiss grouping");
        assert_eq!(parse_display("1.234,5 °C").map(|v| v.0), Some(1234.5));
        assert_eq!(parse_display("1,234.5 °C").map(|v| v.0), Some(1234.5));
        // a temperature always has decimals: a lone separator is the decimal sign even before three digits
        assert_eq!(parse_display("45,125 °C").map(|v| v.0), Some(45.125));
    }

    #[test]
    fn texts_that_are_no_reading_are_refused() {
        for bad in ["", "-", "  ", "°C", "RPM", "W", "MHz", "n/a", "1.2.3,4,5 °C", "12,5 V", "35,0 %", "16,0 GB", "4,2 GHz", "abc °C", "1,5,5.2.1 RPM"] {
            assert_eq!(parse_display(bad), None, "{bad:?}");
        }
    }

    // ---- fixtures in LHM's format

    /// A sensor the way LHM 0.9.5+ writes it (`Type`, `SensorId`, `RawValue`).
    fn sensor(text: &str, value: &str, kind: &str, id: &str) -> Value {
        serde_json::json!({
            "id": 0, "Text": text, "Min": value, "Value": value, "Max": value, "SensorId": id, "Type": kind,
            "RawMin": value, "RawValue": value, "RawMax": value, "ImageURL": "images/transparent.png", "Children": []
        })
    }

    /// A sensor the way older versions write it: texts only.
    fn old_sensor(text: &str, value: &str) -> Value {
        serde_json::json!({ "id": 0, "Text": text, "Min": value, "Value": value, "Max": value, "ImageURL": "images/transparent.png", "Children": [] })
    }

    fn group(text: &str, icon: &str, children: Vec<Value>) -> Value {
        serde_json::json!({ "id": 0, "Text": text, "Min": "", "Value": "", "Max": "", "ImageURL": format!("images_icon/{icon}"), "Children": children })
    }

    fn hardware(text: &str, icon: &str, id: &str, children: Vec<Value>) -> Value {
        let mut node = group(text, icon, children);
        node["HardwareId"] = Value::String(id.into());
        node
    }

    fn tree(hardware: Vec<Value>) -> String {
        let computer = group("DESKTOP-TEST", "computer.png", hardware);
        serde_json::json!({ "id": 0, "Text": "Sensor", "Min": "Min", "Value": "Value", "Max": "Max", "ImageURL": "", "Children": [computer] }).to_string()
    }

    /// A desktop on Turkish Windows: AMD CPU, a board with its sensor chip, an NVIDIA card, an NVMe drive.
    fn desktop() -> String {
        tree(vec![
            hardware(
                "MSI MAG B550 TOMAHAWK",
                "mainboard.png",
                "/motherboard",
                vec![hardware(
                    "Nuvoton NCT6797D",
                    "chip.png",
                    "/lpc/nct6797d/0",
                    vec![
                        group("Voltages", "voltage.png", vec![sensor("Vcore", "1,312 V", "Voltage", "/lpc/nct6797d/0/voltage/0")]),
                        group(
                            "Temperatures",
                            "temperature.png",
                            vec![
                                sensor("CPU Core", "52,5 °C", "Temperature", "/lpc/nct6797d/0/temperature/0"),
                                sensor("System", "38,0 °C", "Temperature", "/lpc/nct6797d/0/temperature/1"),
                                sensor("Temperature #4", "0,0 °C", "Temperature", "/lpc/nct6797d/0/temperature/3"),
                            ],
                        ),
                        group(
                            "Fans",
                            "fan.png",
                            vec![sensor("CPU Fan", "1187 RPM", "Fan", "/lpc/nct6797d/0/fan/0"), sensor("Pump Fan", "0 RPM", "Fan", "/lpc/nct6797d/0/fan/1")],
                        ),
                        group("Controls", "control.png", vec![sensor("CPU Fan", "45,1 %", "Control", "/lpc/nct6797d/0/control/0")]),
                    ],
                )],
            ),
            hardware(
                "AMD Ryzen 5 5600X",
                "cpu.png",
                "/amdcpu/0",
                vec![
                    group("Loads", "load.png", vec![sensor("CPU Total", "12,5 %", "Load", "/amdcpu/0/load/0")]),
                    group(
                        "Temperatures",
                        "temperature.png",
                        vec![
                            sensor("Core (Tctl/Tdie)", "61,4 °C", "Temperature", "/amdcpu/0/temperature/2"),
                            sensor("CCD1 (Tdie)", "66,0 °C", "Temperature", "/amdcpu/0/temperature/3"),
                        ],
                    ),
                    group("Powers", "power.png", vec![sensor("Package", "45,0 W", "Power", "/amdcpu/0/power/0")]),
                ],
            ),
            hardware(
                "NVIDIA GeForce RTX 3060",
                "nvidia.png",
                "/gpu-nvidia/0",
                vec![
                    group("Powers", "power.png", vec![sensor("GPU Package", "112,4 W", "Power", "/gpu-nvidia/0/power/0")]),
                    group(
                        "Clocks",
                        "clock.png",
                        vec![sensor("GPU Core", "1867,0 MHz", "Clock", "/gpu-nvidia/0/clock/0"), sensor("GPU Memory", "7501,0 MHz", "Clock", "/gpu-nvidia/0/clock/4")],
                    ),
                    group(
                        "Temperatures",
                        "temperature.png",
                        vec![
                            sensor("GPU Core", "54,0 °C", "Temperature", "/gpu-nvidia/0/temperature/0"),
                            sensor("GPU Hot Spot", "63,5 °C", "Temperature", "/gpu-nvidia/0/temperature/2"),
                        ],
                    ),
                    group(
                        "Fans",
                        "fan.png",
                        vec![sensor("GPU Fan 1", "1320 RPM", "Fan", "/gpu-nvidia/0/fan/1"), sensor("GPU Fan 2", "1415 RPM", "Fan", "/gpu-nvidia/0/fan/2")],
                    ),
                ],
            ),
            hardware(
                "Samsung SSD 970 EVO Plus 1TB",
                "hdd.png",
                "/nvme/0",
                vec![group(
                    "Temperatures",
                    "temperature.png",
                    vec![
                        sensor("Temperature", "41,0 °C", "Temperature", "/nvme/0/temperature/0"),
                        sensor("Temperature 1", "41,0 °C", "Temperature", "/nvme/0/temperature/6"),
                        sensor("Temperature 2", "49,0 °C", "Temperature", "/nvme/0/temperature/7"),
                    ],
                )],
            ),
        ])
    }

    fn drive(name: &str, temp_c: f32) -> DriveReading {
        DriveReading { name: name.into(), temp_c, warn_c: None, crit_c: None }
    }

    /// A Ryzen 5 9600X under full load as a later LHM shows it (Zen 5 PM table 0x00621202 names the limits):
    /// the values Ryzen Master shows, on Turkish Windows.
    fn zen5_with_limits(ppt: &str, tdc: &str) -> String {
        tree(vec![hardware(
            "AMD Ryzen 5 9600X",
            "cpu.png",
            "/amdcpu/0",
            vec![
                group("Powers", "power.png", vec![
                    sensor("Package", "87,9 W", "Power", "/amdcpu/0/power/0"),
                    sensor("CPU PPT Limit", "88,0 W", "Power", "/amdcpu/0/power/1"),
                    sensor("CPU PPT", ppt, "Power", "/amdcpu/0/power/2"),
                    sensor("PPT Fast Limit", "88,0 W", "Power", "/amdcpu/0/power/3"),
                ]),
                group("Currents", "power.png", vec![
                    sensor("TDC Limit", "75,0 A", "Current", "/amdcpu/0/current/0"),
                    sensor("EDC Limit", "150,0 A", "Current", "/amdcpu/0/current/1"),
                    sensor("TDC", tdc, "Current", "/amdcpu/0/current/2"),
                    sensor("EDC", "90,0 A", "Current", "/amdcpu/0/current/3"),
                ]),
                group("Temperatures", "temperature.png", vec![
                    sensor("Core (Tctl/Tdie)", "64,0 °C", "Temperature", "/amdcpu/0/temperature/2"),
                    sensor("CPU Temperature Limit", "95,0 °C", "Temperature", "/amdcpu/0/temperature/4"),
                    sensor("Package", "63,5 °C", "Temperature", "/amdcpu/0/temperature/5"),
                ]),
            ],
        )])
    }

    #[test]
    fn the_cpu_firmwares_limiters_are_read_with_their_limits() {
        use crate::cpulimit::{reasons_of, Pair};
        let s = parse(&zen5_with_limits("87,6 W", "61,0 A")).expect("LHM's tree");
        let l = s.cpu_limits.expect("a table that names the limits");
        assert_eq!(l.ppt, Pair::of(Some(87.6), Some(88.0)));
        assert_eq!(l.tdc, Pair::of(Some(61.0), Some(75.0)));
        assert_eq!(l.edc, Pair::of(Some(90.0), Some(150.0)));
        assert_eq!(l.thm, Pair::of(Some(63.5), Some(95.0)), "the table's own package temperature");
        assert_eq!((l.source, l.origin), ("smu", "lhm"));
        assert_eq!(reasons_of(&l), ["power"]);
        assert_eq!(s.cpu_temp_c, Some(64.0), "the limit is no temperature of the CPU");
        assert_eq!(s.cpu_power_w, Some(87.9), "the package sensor, not the PPT reading");
        let l = parse(&zen5_with_limits("60,0 W", "74,5 A")).unwrap().cpu_limits.unwrap();
        assert_eq!(reasons_of(&l), ["current"]);
    }

    #[test]
    #[ignore = "parses a data.json saved from a running LHM (PT_LHM_JSON=path): run with --ignored --nocapture"]
    fn live_saved_tree() {
        let path = std::env::var("PT_LHM_JSON").expect("PT_LHM_JSON");
        let s = parse(&std::fs::read_to_string(path).unwrap()).expect("LHM's tree");
        println!("{s:#?}");
    }

    #[test]
    fn values_without_limits_are_no_limiters() {
        // LHM 0.9.6 on a Zen 4 (table 0x00540004): "CPU PPT", "TDC", "EDC" values, no limits
        let json = tree(vec![hardware(
            "AMD Ryzen 7 7700X",
            "cpu.png",
            "/amdcpu/0",
            vec![
                group("Powers", "power.png", vec![sensor("Package", "120,0 W", "Power", "/amdcpu/0/power/0"), sensor("CPU PPT", "119,0 W", "Power", "/amdcpu/0/power/7")]),
                group("Currents", "power.png", vec![sensor("TDC", "80,0 A", "Current", "/amdcpu/0/current/0"), sensor("EDC", "120,0 A", "Current", "/amdcpu/0/current/1")]),
                group("Temperatures", "temperature.png", vec![sensor("Core (Tctl/Tdie)", "80,0 °C", "Temperature", "/amdcpu/0/temperature/2")]),
            ],
        )]);
        let s = parse(&json).unwrap();
        assert_eq!(s.cpu_limits, None);
        assert_eq!(s.cpu_power_w, Some(120.0));
        // what LHM 0.9.6 showed on the dev PC's 9600X under load (Dec 18 2026): no table readings at all
        let here = tree(vec![hardware(
            "AMD Ryzen 5 9600X",
            "cpu.png",
            "/amdcpu/0",
            vec![
                group("Powers", "power.png", vec![
                    sensor("Package", "87,9 W", "Power", "/amdcpu/0/power/0"),
                    sensor("Core #1 (SMU)", "7,7 W", "Power", "/amdcpu/0/power/1"),
                ]),
                group("Temperatures", "temperature.png", vec![
                    sensor("Core (Tctl/Tdie)", "63,8 °C", "Temperature", "/amdcpu/0/temperature/2"),
                    sensor("CCD1 (Tdie)", "60,4 °C", "Temperature", "/amdcpu/0/temperature/3"),
                ]),
            ],
        )]);
        let s = parse(&here).unwrap();
        assert_eq!((s.cpu_limits, s.cpu_power_w, s.cpu_temp_c), (None, Some(87.9), Some(63.8)));
        assert_eq!(parse(&desktop()).unwrap().cpu_limits, None);
    }

    #[test]
    fn a_current_reading_is_understood_by_its_unit_too() {
        assert_eq!(parse_display("61,0 A"), Some((61.0, Unit::Amp)));
        // older versions: texts only, no Type or SensorId
        let json = tree(vec![hardware(
            "AMD Ryzen 5 9600X",
            "cpu.png",
            "/amdcpu/0",
            vec![group("Currents", "power.png", vec![old_sensor("TDC", "75,0 A"), old_sensor("TDC Limit", "75,0 A")])],
        )]);
        let l = parse(&json).unwrap().cpu_limits.unwrap();
        assert_eq!(l.tdc.map(|p| p.pct), Some(100.0));
    }

    #[test]
    fn a_whole_desktop_tree_with_decimal_commas() {
        let s = parse(&desktop()).expect("LHM's tree");
        assert_eq!(s.cpu_temp_c, Some(61.4), "Tctl/Tdie stands for the CPU, not the hotter CCD (nor the board's 'CPU Core')");
        assert_eq!(s.cpu_power_w, Some(45.0), "AMD's package power");
        assert_eq!(
            s.gpus,
            vec![GpuReading {
                name: "NVIDIA GeForce RTX 3060".into(),
                temp_c: Some(54.0),
                fan_rpm: Some(1415),
                power_w: Some(112.4),
                core_mhz: Some(1867),
                mem_mhz: Some(7501),
                luid: None
            }]
        );
        assert_eq!(s.drives, vec![drive("Samsung SSD 970 EVO Plus 1TB", 41.0)], "the drive's own reading, not its hottest sensor");
        assert_eq!(s.board.as_deref(), Some("MSI MAG B550 TOMAHAWK"), "the board, not its sensor chip");
    }

    #[test]
    fn the_same_tree_with_decimal_points_reads_the_same() {
        let english = desktop()
            .replace(",0 °C", ".0 °C")
            .replace(",5 °C", ".5 °C")
            .replace(",4 °C", ".4 °C")
            .replace(",0 W", ".0 W")
            .replace(",4 W", ".4 W")
            .replace(",0 MHz", ".0 MHz");
        assert!(english.contains("61.4 °C") && english.contains("112.4 W") && !english.contains("61,4"));
        assert_eq!(parse(&english), parse(&desktop()));
    }

    #[test]
    fn fahrenheit_is_converted() {
        let json = tree(vec![hardware(
            "Intel Core i7-9700K",
            "cpu.png",
            "/intelcpu/0",
            vec![group("Temperatures", "temperature.png", vec![sensor("CPU Package", "140,0 °F", "Temperature", "/intelcpu/0/temperature/8")])],
        )]);
        assert_eq!(parse(&json).and_then(|s| s.cpu_temp_c), Some(60.0));
    }

    #[test]
    fn intel_package_beats_the_cores_and_distances_are_no_temperatures() {
        let json = tree(vec![hardware(
            "Intel Core i7-9700K",
            "cpu.png",
            "/intelcpu/0",
            vec![group(
                "Temperatures",
                "temperature.png",
                vec![
                    sensor("CPU Core #1", "71,0 °C", "Temperature", "/intelcpu/0/temperature/0"),
                    sensor("CPU Core #2", "64,0 °C", "Temperature", "/intelcpu/0/temperature/1"),
                    sensor("CPU Core #1 Distance to TjMax", "29,0 °C", "Temperature", "/intelcpu/0/temperature/10"),
                    sensor("Core Max", "71,0 °C", "Temperature", "/intelcpu/0/temperature/9"),
                    sensor("Core Average", "66,0 °C", "Temperature", "/intelcpu/0/temperature/11"),
                    sensor("CPU Package", "69,0 °C", "Temperature", "/intelcpu/0/temperature/8"),
                ],
            )],
        )]);
        assert_eq!(parse(&json).and_then(|s| s.cpu_temp_c), Some(69.0));
    }

    /// An Intel desktop the way LHM 0.9.6 lists its powers: the package first or last, and its parts around it.
    #[test]
    fn intel_package_power_is_the_cpu_power_never_one_of_its_parts() {
        let powers = |list: &[(&str, &str)]| {
            let sensors = list.iter().enumerate().map(|(i, (n, v))| sensor(n, v, "Power", &format!("/intelcpu/0/power/{i}"))).collect();
            tree(vec![hardware("Intel Core i5-12400", "cpu.png", "/intelcpu/0", vec![group("Powers", "power.png", sensors)])])
        };
        let full = powers(&[("CPU Cores", "31,2 W"), ("CPU Graphics", "0,4 W"), ("CPU Memory", "1,1 W"), ("CPU Platform", "60,0 W"), ("CPU Package", "38,7 W")]);
        assert_eq!(parse(&full).and_then(|s| s.cpu_power_w), Some(38.7));
        // only the parts: no CPU power rather than a part of it
        let parts = powers(&[("CPU Cores", "31,2 W"), ("CPU Graphics", "0,4 W"), ("CPU Memory", "1,1 W")]);
        assert_eq!(parse(&parts).and_then(|s| s.cpu_power_w), None);
        // a package that has not read yet (0 W right after LHM started) is no reading either
        assert_eq!(parse(&powers(&[("CPU Package", "0,0 W")])).and_then(|s| s.cpu_power_w), None);
    }

    /// AMD the way LHM 0.9.6 lists a Ryzen 9000 (from a real PC): the package, then each core's share from the SMU.
    #[test]
    fn amd_package_power_is_the_cpu_power_and_the_cores_shares_are_not_added() {
        let mut list: Vec<Value> = vec![sensor("Package", "88,1 W", "Power", "/amdcpu/0/power/0")];
        for i in 1..=6 {
            list.push(sensor(&format!("Core #{i} (SMU)"), "8,6 W", "Power", &format!("/amdcpu/0/power/{i}")));
        }
        let clocks = vec![
            sensor("Bus Speed", "100,0 MHz", "Clock", "/amdcpu/0/clock/0"),
            sensor("Cores (Average)", "5281,0 MHz", "Clock", "/amdcpu/0/clock/1"),
        ];
        let temps = vec![sensor("Core (Tctl/Tdie)", "66,5 °C", "Temperature", "/amdcpu/0/temperature/2"), sensor("CCD1 (Tdie)", "66,4 °C", "Temperature", "/amdcpu/0/temperature/3")];
        let json = tree(vec![hardware(
            "AMD Ryzen 5 9600X",
            "cpu.png",
            "/amdcpu/0",
            vec![group("Powers", "power.png", list), group("Clocks", "clock.png", clocks), group("Temperatures", "temperature.png", temps)],
        )]);
        let s = parse(&json).expect("LHM's tree");
        assert_eq!((s.cpu_power_w, s.cpu_temp_c), (Some(88.1), Some(66.5)));
        // older Ryzen: the SVI2 estimates are parts of the package, never the package
        let svi2 = tree(vec![hardware(
            "AMD Ryzen 7 3700X",
            "cpu.png",
            "/amdcpu/0",
            vec![group(
                "Powers",
                "power.png",
                vec![sensor("Core (SVI2 TFN)", "48,0 W", "Power", "/amdcpu/0/power/1"), sensor("SoC (SVI2 TFN)", "12,0 W", "Power", "/amdcpu/0/power/2")],
            )],
        )]);
        assert_eq!(parse(&svi2).and_then(|s| s.cpu_power_w), None);
    }

    #[test]
    fn the_package_power_sensor_is_chosen_by_its_name() {
        for ok in ["Package", "CPU Package", "package", "  CPU  Package "] {
            assert_eq!(cpu_power_rank(ok), Some(0), "{ok:?}");
        }
        assert_eq!(cpu_power_rank("Package (Effective)"), Some(1), "a package reading of another flavour: second choice");
        for part in ["CPU Cores", "CPU Graphics", "CPU Memory", "CPU Platform", "Core #1 (SMU)", "Core (SVI2 TFN)", "SoC (SVI2 TFN)", "IA Cores", "Package Core", "Uncore", ""] {
            assert_eq!(cpu_power_rank(part), None, "{part:?}");
        }
        assert_eq!(gpu_power_rank("GPU Package"), Some(0));
        for ok in ["GPU Power", "Total Board Power", "GPU PPT", "GPU Total"] {
            assert_eq!(gpu_power_rank(ok), Some(1), "{ok:?}");
        }
        for rail in ["GPU Core", "GPU SoC", "GPU Memory", "GPU Fan", "GPU PCIe +12V", ""] {
            assert_eq!(gpu_power_rank(rail), None, "{rail:?}");
        }
    }

    #[test]
    fn two_sockets_draw_both_packages() {
        let socket = |n: u8, w: &str| {
            hardware(
                "Intel Xeon Gold 6230",
                "cpu.png",
                &format!("/intelcpu/{n}"),
                vec![group("Powers", "power.png", vec![sensor("CPU Package", w, "Power", &format!("/intelcpu/{n}/power/0"))])],
            )
        };
        let json = tree(vec![socket(0, "95,5 W"), socket(1, "101,0 W")]);
        assert_eq!(parse(&json).and_then(|s| s.cpu_power_w), Some(196.5));
    }

    #[test]
    fn a_rail_of_a_graphics_card_is_not_its_power() {
        // an AMD integrated GPU as LHM 0.9.6 shows it on a real PC: only rails and a regulator's temperature
        let json = tree(vec![hardware(
            "AMD Radeon(TM) Graphics",
            "ati.png",
            "/gpu-amd/0",
            vec![
                group("Powers", "power.png", vec![sensor("GPU Core", "61,0 W", "Power", "/gpu-amd/0/power/0"), sensor("GPU SoC", "12,0 W", "Power", "/gpu-amd/0/power/2")]),
                group(
                    "Clocks",
                    "clock.png",
                    vec![
                        sensor("GPU Core", "600,0 MHz", "Clock", "/gpu-amd/0/clock/0"),
                        sensor("GPU SoC", "1200,0 MHz", "Clock", "/gpu-amd/0/clock/1"),
                        sensor("GPU Memory", "3000,0 MHz", "Clock", "/gpu-amd/0/clock/2"),
                    ],
                ),
                group("Temperatures", "temperature.png", vec![sensor("GPU VR SoC", "48,0 °C", "Temperature", "/gpu-amd/0/temperature/4")]),
            ],
        )]);
        let s = parse(&json).expect("LHM's tree");
        assert_eq!(
            s.gpus,
            vec![GpuReading { name: "AMD Radeon(TM) Graphics".into(), temp_c: None, fan_rpm: None, power_w: None, core_mhz: Some(600), mem_mhz: Some(3000), luid: None }]
        );
    }

    #[test]
    fn without_a_package_sensor_the_hottest_core_stands_for_the_cpu() {
        let cores = |values: &[&str]| {
            let sensors = values.iter().enumerate().map(|(i, v)| old_sensor(&format!("CPU Core #{}", i + 1), v)).collect();
            tree(vec![group("Intel Core 2 Quad Q6600", "cpu.png", vec![group("Temperatures", "temperature.png", sensors)])])
        };
        assert_eq!(parse(&cores(&["48,0 °C", "55,0 °C", "51,0 °C"])).and_then(|s| s.cpu_temp_c), Some(55.0));
        // a dead core sensor does not count, and with no live one there is no CPU temperature
        assert_eq!(parse(&cores(&["0,0 °C", "44,0 °C"])).and_then(|s| s.cpu_temp_c), Some(44.0));
        assert_eq!(parse(&cores(&["0,0 °C", "-"])).map(|s| s.cpu_temp_c), Some(None));
    }

    #[test]
    fn an_older_tree_without_type_and_ids_is_read_by_icons_and_units() {
        let json = tree(vec![
            group(
                "ASUS PRIME B450M-A",
                "mainboard.png",
                vec![group(
                    "ITE IT8655E",
                    "chip.png",
                    vec![
                        group("Voltages", "voltage.png", vec![old_sensor("Vcore", "1.056 V")]),
                        group("Temperatures", "temperature.png", vec![old_sensor("Temperature #1", "36.0 °C")]),
                        group("Fans", "fan.png", vec![old_sensor("Fan #1", "903 RPM")]),
                    ],
                )],
            ),
            group(
                "AMD Ryzen 5 3600",
                "cpu.png",
                vec![
                    group("Temperatures", "temperature.png", vec![old_sensor("Core (Tctl/Tdie)", "48.9 °C")]),
                    group("Powers", "power.png", vec![old_sensor("Package", "61.2 W")]),
                ],
            ),
            group(
                "Radeon RX 580 Series",
                "ati.png",
                vec![
                    group("Temperatures", "temperature.png", vec![old_sensor("GPU Core", "50.0 °C")]),
                    group("Fans", "fan.png", vec![old_sensor("GPU Fan", "0 RPM")]),
                    group("Powers", "power.png", vec![old_sensor("GPU Power", "83.0 W")]),
                ],
            ),
            group("WDC WD10EZEX", "hdd.png", vec![group("Temperatures", "temperature.png", vec![old_sensor("Temperature", "33.0 °C")])]),
        ]);
        let s = parse(&json).expect("LHM's tree");
        assert_eq!((s.cpu_temp_c, s.cpu_power_w), (Some(48.9), Some(61.2)));
        assert_eq!(
            s.gpus,
            vec![GpuReading { name: "Radeon RX 580 Series".into(), temp_c: Some(50.0), fan_rpm: Some(0), power_w: Some(83.0), core_mhz: None, mem_mhz: None, luid: None }]
        );
        assert_eq!(s.drives, vec![drive("WDC WD10EZEX", 33.0)]);
        assert_eq!(s.board.as_deref(), Some("ASUS PRIME B450M-A"), "the board by its icon");
    }

    #[test]
    fn a_bare_tree_without_icons_or_ids_still_gives_the_cpu() {
        // Nothing says what is hardware: the sensor's own id says what it is.
        let bare = |text: &str, children: Vec<Value>| serde_json::json!({ "Text": text, "Children": children });
        let json = serde_json::json!({
            "Children": [bare("PC", vec![
                bare("Some CPU", vec![
                    bare("Temperatures", vec![serde_json::json!({ "Text": "CPU Package", "Value": "58,0 °C", "SensorId": "/intelcpu/0/temperature/4" })]),
                    bare("Powers", vec![serde_json::json!({ "Text": "CPU Package", "Value": 33.5, "SensorId": "/intelcpu/0/power/0" })]),
                ]),
                bare("Other", vec![bare("Temperatures", vec![
                    serde_json::json!({ "Text": "Broken", "Value": null, "Type": "Temperature" }),
                    serde_json::json!({ "Text": "No type, no unit", "Value": 50 }),
                ])]),
            ])]
        })
        .to_string();
        let s = parse(&json).expect("a tree");
        assert_eq!((s.cpu_temp_c, s.cpu_power_w), (Some(58.0), Some(33.5)), "a plain number with an id that says what it is");
        assert!(s.gpus.is_empty() && s.drives.is_empty() && s.board.is_none());
    }

    #[test]
    fn several_gpus_keep_their_own_readings_even_with_the_same_name() {
        let card = |name: &str, icon: &str, id: &str, core: &str, rpm: &str| {
            hardware(
                name,
                icon,
                id,
                vec![
                    group("Temperatures", "temperature.png", vec![sensor("GPU Core", core, "Temperature", &format!("{id}/temperature/0"))]),
                    group("Fans", "fan.png", vec![sensor("GPU Fan", rpm, "Fan", &format!("{id}/fan/0"))]),
                ],
            )
        };
        let json = tree(vec![
            card("NVIDIA GeForce RTX 3090", "nvidia.png", "/gpu-nvidia/0", "71,0 °C", "2100 RPM"),
            card("NVIDIA GeForce RTX 3090", "nvidia.png", "/gpu-nvidia/1", "64,0 °C", "1800 RPM"),
            card("AMD Radeon(TM) Graphics", "ati.png", "/gpu-amd/0", "48,0 °C", "0 RPM"),
            // an integrated GPU with loads only is no entry at all
            hardware("Intel(R) UHD Graphics 770", "intel.png", "/gpu-intel-integrated/0", vec![group("Loads", "load.png", vec![sensor("D3D 3D", "3,0 %", "Load", "/gpu-intel-integrated/0/load/0")])]),
        ]);
        let s = parse(&json).expect("LHM's tree");
        let got: Vec<(&str, Option<f32>, Option<u32>)> = s.gpus.iter().map(|g| (g.name.as_str(), g.temp_c, g.fan_rpm)).collect();
        assert_eq!(
            got,
            vec![
                ("NVIDIA GeForce RTX 3090", Some(71.0), Some(2100)),
                ("NVIDIA GeForce RTX 3090", Some(64.0), Some(1800)),
                ("AMD Radeon(TM) Graphics", Some(48.0), Some(0)),
            ]
        );
    }

    #[test]
    fn limits_and_other_facts_among_the_temperatures_are_no_readings() {
        // As LHM 0.9.6 lists them on a real PC: memory modules and drives carry their limits as "temperatures".
        let t = |name: &str, value: &str, id: &str| sensor(name, value, "Temperature", id);
        let json = tree(vec![
            hardware(
                "Corsair - CMH32GX5M2E6000Z36 (#1)",
                "ram.png",
                "/memory/dimm/1",
                vec![group(
                    "Temperatures",
                    "temperature.png",
                    vec![t("DIMM #1", "41,3 °C", "/memory/dimm/1/temperature/0"), t("Thermal Sensor High Limit", "55,0 °C", "/memory/dimm/1/temperature/3")],
                )],
            ),
            hardware(
                "Samsung SSD 990 PRO with Heatsink 2TB",
                "hdd.png",
                "/nvme/0",
                vec![group(
                    "Temperatures",
                    "temperature.png",
                    vec![
                        t("Composite Temperature", "51,0 °C", "/nvme/0/temperature/0"),
                        t("Temperature #1", "50,9 °C", "/nvme/0/temperature/1"),
                        t("Temperature #2", "59,9 °C", "/nvme/0/temperature/2"),
                        t("Warning Temperature", "81,0 °C", "/nvme/0/temperature/10"),
                        t("Critical Temperature", "84,0 °C", "/nvme/0/temperature/11"),
                    ],
                )],
            ),
            // a drive with numbered sensors only: the hottest of them, never its limits
            hardware(
                "Some NVMe",
                "hdd.png",
                "/nvme/1",
                vec![group(
                    "Temperatures",
                    "temperature.png",
                    vec![
                        t("Temperature #1", "44,0 °C", "/nvme/1/temperature/1"),
                        t("Temperature #2", "48,0 °C", "/nvme/1/temperature/2"),
                        t("Critical Temperature", "90,0 °C", "/nvme/1/temperature/11"),
                    ],
                )],
            ),
            hardware("SanDisk Portable SSD", "hdd.png", "/ssd/1", vec![group("Temperatures", "temperature.png", vec![t("Temperature", "40,0 °C", "/ssd/1/temperature/0")])]),
            // an integrated GPU that only reports its voltage regulator has no temperature of its own
            hardware("AMD Radeon(TM) Graphics", "ati.png", "/gpu-amd/0", vec![group("Temperatures", "temperature.png", vec![t("GPU VR SoC", "46,0 °C", "/gpu-amd/0/temperature/4")])]),
            hardware(
                "NVIDIA GeForce RTX 4070",
                "nvidia.png",
                "/gpu-nvidia/0",
                vec![group(
                    "Temperatures",
                    "temperature.png",
                    vec![
                        t("GPU Core", "56,0 °C", "/gpu-nvidia/0/temperature/0"),
                        t("GPU Hot Spot", "64,7 °C", "/gpu-nvidia/0/temperature/2"),
                        t("GPU Memory Junction", "66,0 °C", "/gpu-nvidia/0/temperature/3"),
                    ],
                )],
            ),
        ]);
        let s = parse(&json).expect("LHM's tree");
        assert_eq!(
            s.drives,
            vec![
                DriveReading { name: "Samsung SSD 990 PRO with Heatsink 2TB".into(), temp_c: 51.0, warn_c: Some(81.0), crit_c: Some(84.0) },
                DriveReading { name: "Some NVMe".into(), temp_c: 48.0, warn_c: None, crit_c: Some(90.0) },
                drive("SanDisk Portable SSD", 40.0),
            ],
            "each drive's own limits come along"
        );
        assert_eq!(s.gpus.iter().map(|g| (g.name.as_str(), g.temp_c)).collect::<Vec<_>>(), vec![("NVIDIA GeForce RTX 4070", Some(56.0))]);
    }

    #[test]
    fn missing_fields_and_odd_nodes_are_skipped() {
        let json = serde_json::json!({
            "Children": [
                null, 7, "text", [], {},
                { "Text": 12, "Children": "none" },
                { "Children": [{ "Children": [{ "Value": "40,0 °C" }] }] },
                { "Text": "  A\tname\nwith\u{7} breaks  ", "HardwareId": "/amdcpu/0", "Children": [
                    { "Text": "Temperatures", "Children": [
                        { "Text": "Kept", "Value": "40,0 °C" },
                        { "Text": "No value" },
                        { "Text": "Wrong unit for its type", "Value": "900 RPM", "Type": "Temperature" },
                        { "Text": "Another type", "Value": "70,0 °C", "Type": "Voltage" },
                        { "Text": "Min and Max only", "Min": "30,0 °C", "Max": "50,0 °C" },
                    ] },
                    { "Text": "Powers", "Children": [
                        { "Text": "Package", "Value": "40,0 °C", "Type": "Power" },
                        { "Text": "Package", "Value": "9000 MHz" },
                    ] },
                ] },
            ]
        })
        .to_string();
        let s = parse(&json).expect("a tree");
        assert_eq!(s.cpu_temp_c, Some(40.0));
        assert_eq!(s.cpu_power_w, None, "a power in degrees or in MHz is no power");
        assert!(s.gpus.is_empty() && s.drives.is_empty());
    }

    #[test]
    fn deep_nesting_is_followed_to_a_limit_and_never_overflows() {
        let nested = |depth: usize| {
            let mut node = serde_json::json!({ "Text": "CPU Package", "Value": "40,0 °C", "SensorId": "/intelcpu/0/temperature/0" });
            for i in 0..depth {
                node = serde_json::json!({ "Text": format!("level {i}"), "Children": [node] });
            }
            node.to_string()
        };
        assert_eq!(parse(&nested(6)).and_then(|s| s.cpu_temp_c), Some(40.0), "LHM's own depth and a little more");
        assert_eq!(parse(&nested(MAX_DEPTH + 5)).map(|s| s.cpu_temp_c), Some(None), "too deep to be LHM: not followed");
        // far deeper than the JSON reader itself accepts: refused as a whole, no stack overflow
        let absurd = format!("{}{}", r#"{"Children":["#.repeat(5000), "]}".repeat(5000));
        assert_eq!(parse(&absurd), None);
    }

    #[test]
    fn huge_trees_and_long_names_are_cut_down() {
        let drives: Vec<Value> = (0..40)
            .map(|i| hardware(&format!("Drive {i} {}", "x".repeat(200)), "hdd.png", &format!("/nvme/{i}"), vec![group("Temperatures", "temperature.png", vec![sensor("Temperature", "40,0 °C", "Temperature", &format!("/nvme/{i}/temperature/0"))])]))
            .collect();
        let s = parse(&tree(drives)).expect("LHM's tree");
        assert_eq!(s.drives.len(), MAX_LIST);
        assert_eq!(s.drives[0].name.chars().count(), MAX_NAME);
    }

    #[test]
    fn garbage_is_not_a_tree() {
        for bad in ["", "   ", "null", "[]", "42", "\"data\"", "{}", "{\"Children\": 5}", "{\"Text\": \"Sensor\"}", "<html><body>404</body></html>", "{\"Children\": [", "\u{0}\u{1}\u{2}"] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
        // LHM's tree with nothing in it that is read here: empty, not an error
        assert_eq!(parse("{\"Children\": []}"), Some(Sensors::default()));
        assert_eq!(parse(&tree(vec![])), Some(Sensors::default()));
    }

    /// The live tree of the LHM on the development PC (saved by hand, trimmed to what matters, names kept): AMD
    /// Ryzen 9000, MSI board, RTX 4070 + Radeon iGPU, an NVMe and a USB drive.
    #[test]
    fn a_real_ryzen_desktop_as_lhm_096_lists_it() {
        let s = parse(&tree(vec![
            hardware(
                "MSI B650 GAMING PLUS WIFI (MS-7E26)",
                "mainboard.png",
                "/motherboard",
                vec![hardware(
                    "Nuvoton NCT6687D",
                    "chip.png",
                    "/lpc/nct6687d/0",
                    vec![group("Temperatures", "temperature.png", vec![sensor("CPU", "66,0 °C", "Temperature", "/lpc/nct6687d/0/temperature/0")])],
                )],
            ),
            hardware(
                "AMD Ryzen 5 9600X",
                "cpu.png",
                "/amdcpu/0",
                vec![
                    group("Powers", "power.png", vec![sensor("Package", "88,1 W", "Power", "/amdcpu/0/power/0"), sensor("Core #1 (SMU)", "8,0 W", "Power", "/amdcpu/0/power/1")]),
                    group("Temperatures", "temperature.png", vec![sensor("Core (Tctl/Tdie)", "66,5 °C", "Temperature", "/amdcpu/0/temperature/2")]),
                ],
            ),
            hardware(
                "NVIDIA GeForce RTX 4070",
                "nvidia.png",
                "/gpu-nvidia/0",
                vec![
                    group("Powers", "power.png", vec![sensor("GPU Package", "16,3 W", "Power", "/gpu-nvidia/0/power/0")]),
                    group("Clocks", "clock.png", vec![sensor("GPU Core", "360,0 MHz", "Clock", "/gpu-nvidia/0/clock/0"), sensor("GPU Memory", "810,0 MHz", "Clock", "/gpu-nvidia/0/clock/4")]),
                    group("Temperatures", "temperature.png", vec![sensor("GPU Core", "42,0 °C", "Temperature", "/gpu-nvidia/0/temperature/0")]),
                    group("Fans", "fan.png", vec![sensor("GPU Fan 1", "0 RPM", "Fan", "/gpu-nvidia/0/fan/1")]),
                ],
            ),
            hardware(
                "Samsung SSD 990 PRO with Heatsink 2TB",
                "hdd.png",
                "/nvme/0",
                vec![group("Temperatures", "temperature.png", vec![sensor("Composite Temperature", "52,0 °C", "Temperature", "/nvme/0/temperature/0")])],
            ),
            hardware("SanDisk Portable SSD", "hdd.png", "/ssd/1", vec![group("Temperatures", "temperature.png", vec![sensor("Temperature", "45,0 °C", "Temperature", "/ssd/1/temperature/0")])]),
        ]))
        .expect("LHM's tree");
        assert_eq!((s.cpu_temp_c, s.cpu_power_w), (Some(66.5), Some(88.1)));
        assert_eq!(s.board.as_deref(), Some("MSI B650 GAMING PLUS WIFI (MS-7E26)"));
        let g = &s.gpus[0];
        assert_eq!((g.temp_c, g.fan_rpm, g.power_w, g.core_mhz, g.mem_mhz), (Some(42.0), Some(0), Some(16.3), Some(360), Some(810)));
        assert_eq!(s.drives.iter().map(|d| (d.name.as_str(), d.temp_c)).collect::<Vec<_>>(), vec![("Samsung SSD 990 PRO with Heatsink 2TB", 52.0), ("SanDisk Portable SSD", 45.0)]);
    }

    // ---- GPUs and drives

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn gpus_are_matched_by_name_and_never_guessed() {
        // one card on each side: the names need not even agree
        assert_eq!(match_gpus(&names(&["NVIDIA GeForce RTX 3060"]), &names(&["GeForce RTX 3060"])), vec![Some(0)]);
        // integrated + dedicated in the app, in another order (and spelling) in LHM
        let app = names(&["Intel(R) UHD Graphics 770", "NVIDIA GeForce RTX 4070"]);
        assert_eq!(match_gpus(&app, &names(&["NVIDIA GeForce RTX 4070", "Intel UHD Graphics 770"])), vec![Some(1), Some(0)]);
        // LHM has readings for the dedicated card only
        assert_eq!(match_gpus(&app, &names(&["NVIDIA GeForce RTX 4070"])), vec![None, Some(0)]);
        // two identical cards: no match rather than the other card's temperature
        let twins = names(&["NVIDIA GeForce RTX 3090", "NVIDIA GeForce RTX 3090"]);
        assert_eq!(match_gpus(&twins, &twins), vec![None, None]);
        assert_eq!(match_gpus(&names(&["NVIDIA GeForce RTX 3090", "AMD Radeon(TM) Graphics"]), &twins), vec![None, None]);
        // nothing on one side, names that say nothing
        assert_eq!(match_gpus(&app, &[]), vec![None, None]);
        assert_eq!(match_gpus(&[], &names(&["NVIDIA GeForce RTX 4070"])), Vec::<Option<usize>>::new());
        assert_eq!(match_gpus(&names(&["", "NVIDIA"]), &names(&["", "AMD"])), vec![None, None]);
    }

    #[test]
    fn drives_are_matched_by_model_and_never_guessed() {
        let app = names(&["Samsung SSD 990 PRO with Heatsink 2TB", "SanDisk Portable SSD"]);
        assert_eq!(match_drives(&app, &names(&["SanDisk Portable SSD", "Samsung SSD 990 PRO with Heatsink 2TB"])), vec![Some(1), Some(0)]);
        // the bus Windows adds to a name is no part of the model
        let windows = names(&["ST2000DM008-2FR102 SCSI Disk Device", "NVMe WD Blue SN570 1TB"]);
        assert_eq!(match_drives(&windows, &names(&["WD Blue SN570 1TB", "ST2000DM008-2FR102"])), vec![Some(1), Some(0)]);
        // LHM reads only one of two drives
        assert_eq!(match_drives(&app, &names(&["SanDisk Portable SSD"])), vec![None, Some(0)]);
        // two identical drives: neither gets the other's temperature
        let twins = names(&["Samsung SSD 870 EVO 1TB", "Samsung SSD 870 EVO 1TB"]);
        assert_eq!(match_drives(&twins, &twins), vec![None, None]);
        // one each: the same drive whatever the names
        assert_eq!(match_drives(&names(&["Generic Flash"]), &names(&["Kingston DataTraveler"])), vec![Some(0)]);
    }

    // ---- the password

    #[test]
    fn the_password_follows_lhm_saving_its_hash() {
        let secret = "a".repeat(64);
        assert_eq!(password(&secret, 0), secret, "before LHM saved its settings: the secret itself");
        // LHM's ComputeSHA256: lower-case hex of SHA-256 over the UTF-8 text
        assert_eq!(password("abc", 1), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(password("abc", 2), next_password("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"));
        assert_eq!(password(&secret, 3), password(&password(&secret, 1), 2));
        assert_eq!(basic("pw"), "Basic cHVsc2V0cmF5OnB3", "user 'pulsetray', HTTP Basic");
    }

    /// An LHM that only takes the password after `saved` saves (or no password at all).
    fn lhm_like(secret: Option<&str>, saved: u32) -> impl FnMut(Option<&str>) -> Fetched {
        let good = secret.map(|s| password(s, saved));
        move |pass| match (&good, pass) {
            (None, _) => Fetched::Body(desktop()),
            (Some(g), Some(p)) if g == p => Fetched::Body(desktop()),
            _ => Fetched::Denied,
        }
    }

    #[test]
    fn a_refused_password_is_followed_along_the_chain_and_the_new_step_comes_back() {
        let secret = "0123456789abcdef".repeat(4);
        let auth = Auth { secret: secret.clone(), step: 2 };
        let mut searched = None;
        // still the known step: no search, nothing moves
        let (got, moved) = ask(&mut lhm_like(Some(&secret), 2), Some(&auth), &mut searched);
        assert!(matches!(got, Asked::Body(_)) && moved.is_none());
        // LHM saved three times since: found, and the step moves on
        let mut asked = 0;
        let mut lhm = lhm_like(Some(&secret), 5);
        let (got, moved) = ask(&mut |p| { asked += 1; lhm(p) }, Some(&auth), &mut searched);
        assert!(matches!(got, Asked::Body(_)));
        assert_eq!((moved, asked), (Some(5), 4), "the known step, then 3, 4, 5");
        // an LHM without a password is read with or without one
        assert!(matches!(ask(&mut lhm_like(None, 0), Some(&auth), &mut searched).0, Asked::Body(_)));
        assert!(matches!(ask(&mut lhm_like(None, 0), None, &mut searched).0, Asked::Body(_)));
        // no password of ours, but one is wanted: refused, nothing is searched
        assert_eq!(ask(&mut lhm_like(Some(&secret), 0), None, &mut searched), (Asked::Denied, None));
        assert_eq!(searched, None);
    }

    #[test]
    fn a_password_that_is_nowhere_on_the_chain_is_searched_once() {
        let auth = Auth { secret: "f".repeat(64), step: 0 };
        let mut searched = None;
        let mut asked = 0u32;
        let mut other = lhm_like(Some("another secret"), 0);
        let (got, moved) = ask(&mut |p| { asked += 1; other(p) }, Some(&auth), &mut searched);
        assert_eq!((got, moved), (Asked::Denied, None));
        assert_eq!(asked, CHAIN_MAX + 1, "the known step and then the chain, once");
        assert_eq!(searched.as_deref(), Some(auth.secret.as_str()));
        // the next rounds only ask with the known step
        let mut again = 0u32;
        let mut other = lhm_like(Some("another secret"), 0);
        assert_eq!(ask(&mut |p| { again += 1; other(p) }, Some(&auth), &mut searched).0, Asked::Denied);
        assert_eq!(again, 1);
        // a failure on the way (LHM went away in the middle of the search) is no refusal
        let known = "e".repeat(64);
        let mut flaky = |p: Option<&str>| if p == Some(known.as_str()) { Fetched::Denied } else { Fetched::Failed };
        let mut fresh = None;
        assert_eq!(ask(&mut flaky, Some(&Auth { secret: known.clone(), step: 0 }), &mut fresh), (Asked::Failed, None));
        assert_eq!(fresh, None, "not marked as searched: the next round tries again");
    }

    // ---- asking

    #[test]
    fn readings_survive_a_missed_answer_or_two_and_absence_is_asked_about_rarely() {
        let mut b = Backoff::default();
        // LHM is not there: nothing to show from the first question on, and the questions are far apart
        assert_eq!(b.step(false, false), Outcome::Lost);
        assert_eq!(b.delay(true, false), ABSENT);
        assert_eq!(b.step(false, false), Outcome::Lost);
        assert_eq!(b.delay(false, false), ABSENT);
        // it starts answering: often while the popup is open, less often in the tray
        assert_eq!(b.step(true, false), Outcome::Fresh);
        assert_eq!((b.delay(true, false), b.delay(false, false)), (FAST, SLOW));
        // one slow answer: the readings stay and the next question comes soon, popup or not
        assert_eq!(b.step(false, false), Outcome::Keep);
        assert_eq!((b.delay(true, false), b.delay(false, false)), (FAST, FAST));
        assert_eq!(b.step(false, false), Outcome::Keep);
        assert_eq!(b.step(false, false), Outcome::Lost, "the third miss in a row");
        assert_eq!(b.delay(true, false), ABSENT);
        assert_eq!(b.step(true, false), Outcome::Fresh);
        assert_eq!(b.step(false, false), Outcome::Keep, "the count started over");
        // LHM was just started from here: not there yet is "starting", and it is asked often until it answers
        let mut b = Backoff::default();
        assert_eq!(b.step(false, true), Outcome::Starting);
        assert_eq!((b.delay(true, true), b.delay(false, true)), (FAST, FAST));
        assert_eq!(b.step(true, true), Outcome::Fresh);
        assert_eq!(b.delay(false, true), SLOW, "answering: the usual pace");
        // ... and when the time it was given is over without an answer, it is simply not there
        let mut b = Backoff::default();
        assert_eq!(b.step(false, true), Outcome::Starting);
        assert_eq!(b.step(false, false), Outcome::Lost);
        assert_eq!(b.delay(true, false), ABSENT);
        assert!(EXPECTED_FOR >= Duration::from_secs(60) && EXPECTED_FOR <= Duration::from_secs(180));
        // the waits themselves: never on the sampler's tick, and rare while absent
        assert!(FAST >= Duration::from_secs(2) && FAST <= Duration::from_secs(3));
        assert!(ABSENT >= Duration::from_secs(15) && TIMEOUT <= Duration::from_secs(1));
    }

    /// A one-request web server on a free port of this PC, answering like LHM (or like something else). The request
    /// it got comes back through the channel.
    fn serve_once(status: &'static str, body: String) -> (u16, std::sync::mpsc::Receiver<String>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
        let port = listener.local_addr().expect("its address").port();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut request = [0u8; 2048];
                let n = stream.read(&mut request).unwrap_or(0);
                let asked = String::from_utf8_lossy(&request[..n]).to_string();
                let body = if asked.starts_with("GET /data.json ") { body } else { "wrong request".into() };
                let head = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(body.as_bytes());
                let _ = tx.send(asked);
            }
        });
        (port, rx)
    }

    #[test]
    fn the_tree_is_fetched_from_this_pc_and_parsed() {
        let (port, _) = serve_once("200 OK", desktop());
        let Fetched::Body(body) = fetch(&agent(), port, None) else { panic!("an answer") };
        assert_eq!(parse(&body).and_then(|s| s.cpu_temp_c), Some(61.4), "the degree sign arrives as UTF-8");
    }

    #[test]
    fn the_password_goes_along_as_http_basic() {
        let (port, request) = serve_once("200 OK", desktop());
        assert!(matches!(fetch(&agent(), port, Some("secret")), Fetched::Body(_)));
        let asked = request.recv_timeout(Duration::from_secs(5)).expect("the request");
        assert!(asked.to_ascii_lowercase().contains(&format!("authorization: {}", basic("secret")).to_ascii_lowercase()), "{asked}");
        // without one, no such header
        let (port, request) = serve_once("200 OK", desktop());
        let _ = fetch(&agent(), port, None);
        assert!(!request.recv_timeout(Duration::from_secs(5)).expect("the request").to_ascii_lowercase().contains("authorization"));
    }

    #[test]
    fn anything_but_a_good_answer_is_no_answer() {
        assert_eq!(fetch(&agent(), serve_once("401 Unauthorized", "{}".into()).0, None), Fetched::Denied, "LHM with a password set");
        assert_eq!(fetch(&agent(), serve_once("404 Not Found", "nope".into()).0, None), Fetched::Failed);
        assert_eq!(fetch(&agent(), serve_once("302 Found\r\nLocation: http://example.invalid/", String::new()).0, None), Fetched::Failed, "redirects are not followed");
        // another program on the port: fetched, but not a tree
        let Fetched::Body(other) = fetch(&agent(), serve_once("200 OK", "<html>router login</html>".into()).0, None) else { panic!("a body") };
        assert_eq!(parse(&other), None);
    }

    #[test]
    fn a_closed_port_fails_fast() {
        // bind and drop: the port is free again and nothing listens on it
        let port = std::net::TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).expect("a free port").port();
        let started = Instant::now();
        assert_eq!(fetch(&agent(), port, None), Fetched::Failed);
        assert!(started.elapsed() < Duration::from_millis(1500), "took {:?}", started.elapsed());
    }

    #[test]
    fn a_server_that_never_answers_is_given_up_within_the_time_limit() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
        let port = listener.local_addr().expect("its address").port();
        // accepts the connection (the backlog does) and then says nothing
        let started = Instant::now();
        assert_eq!(fetch(&agent(), port, None), Fetched::Failed);
        assert!(started.elapsed() < Duration::from_millis(2500), "took {:?}", started.elapsed());
        drop(listener);
    }

    /// Waits (at most `limit`) until the report has this status.
    fn wait_for(status: Status, limit: Duration) -> Report {
        let started = Instant::now();
        loop {
            let r = report();
            if r.status == status || started.elapsed() > limit {
                return r;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The only test that touches the setting (it is process-wide): on, another port, off.
    #[test]
    fn switched_on_it_asks_and_switched_off_it_stops() {
        use std::io::{Read, Write};
        assert_eq!(report(), Report::default(), "off until the setting arrives");
        // a stand-in for LHM that answers every question
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
        let port = listener.local_addr().expect("its address").port();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut request = [0u8; 2048];
                let _ = stream.read(&mut request);
                let body = desktop();
                let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(body.as_bytes());
            }
        });
        set_foreground(true);
        configure(true, port);
        let on = wait_for(Status::Ok, Duration::from_secs(5));
        assert_eq!((on.status, on.sensors.cpu_temp_c, on.board.as_deref()), (Status::Ok, Some(61.4), Some("MSI MAG B550 TOMAHAWK")));
        let generation = GENERATION.load(Ordering::SeqCst);
        configure(true, port);
        assert_eq!(GENERATION.load(Ordering::SeqCst), generation, "the same setting again starts nothing");

        // another port, where nothing listens: the old readings go at once, and it says so instead of failing
        let closed = std::net::TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).expect("a free port").port();
        configure(true, closed);
        assert_ne!(report().status, Status::Ok);
        let gone = wait_for(Status::Unavailable, Duration::from_secs(5));
        assert_eq!(gone, Report { status: Status::Unavailable, ..Report::default() });

        configure(false, closed);
        assert_eq!(report(), Report::default(), "off: nothing is shown, not even as missing");
        assert_eq!(GENERATION.load(Ordering::SeqCst), generation + 2, "every change ends the thread of the setting before it");
        // port 0 is no port: the default one is meant (and with the feature off nothing is asked there)
        configure(false, 0);
        assert_eq!(*lock(&CONFIG), (false, DEFAULT_PORT));
        set_foreground(false);
    }

    #[test]
    fn the_report_sends_only_the_state_and_the_board() {
        let mut sensors = parse(&desktop()).expect("LHM's tree");
        sensors.gpus[0].luid = Some("luid_0x00000000_0x00012ab2".into());
        let board = sensors.board.clone();
        let json = serde_json::to_value(Report { status: Status::Ok, install: Install::Service, board, smu: "missing", sensors, ..Report::default() }).expect("serializable");
        assert_eq!(
            json,
            serde_json::json!({ "status": "ok", "install": "service", "board": "MSI MAG B550 TOMAHAWK", "smu": "missing" }),
            "the readings are in the tiles' own values"
        );
        for (status, text) in [(Status::Off, "off"), (Status::Waiting, "waiting"), (Status::Unavailable, "unavailable"), (Status::Denied, "denied")] {
            assert_eq!(serde_json::to_value(Report { status, ..Report::default() }).expect("serializable")["status"], text);
        }
        for (install, text) in [(Install::None, "none"), (Install::Legacy, "legacy"), (Install::Service, "service")] {
            assert_eq!(serde_json::to_value(Report { install, ..Report::default() }).expect("serializable")["install"], text);
        }
        assert_eq!(Report::default().status, Status::Off, "nothing is shown as missing before the setting arrives");
    }

    #[test]
    #[ignore = "needs LibreHardwareMonitor running with its web server on: run with --ignored --nocapture"]
    fn live_readings() {
        let Fetched::Body(body) = fetch(&agent(), DEFAULT_PORT, None) else { panic!("LHM answers on 127.0.0.1:8085") };
        let s = parse(&body).expect("LHM's tree");
        println!("{s:#?}");
        assert!(s.cpu_temp_c.is_some());
    }
}

//! Temperatures and fan speeds from LibreHardwareMonitor (LHM), while it is running.
//!
//! Windows gives a normal user no CPU die temperature (see extsensors.rs), no motherboard sensors and no fan
//! speeds: reading them takes a kernel driver. LHM has one (it runs elevated) and can publish its whole sensor
//! tree on a web server of its own (Options > Remote Web Server), so PulseTray only has to ask it:
//! `GET http://127.0.0.1:<port>/data.json`. No driver, no admin rights here, and nothing happens when LHM is not
//! running.
//!
//! * The host is always this PC (127.0.0.1); only the port is a setting.
//! * The asking happens on a thread of its own with short time limits, never on the sampler's tick: a slow or
//!   absent LHM cannot hold up the numbers on screen. The sampler only copies the last answer (`report`).
//! * LHM not answering is the normal case on most PCs: the thread then asks rarely (`ABSENT`) and says nothing.
//! * Switched off in Settings, the thread does not run at all.
//!
//! The tree is LHM's own display tree: nested `Children`, every node with a `Text`; a sensor has `Value` / `Min` /
//! `Max` as display texts ("45,0 °C" with the decimal sign of the Windows language, "1200 RPM") and, in newer
//! versions, `Type`, `SensorId` and `RawValue`; a hardware node has `HardwareId` (newer versions) and an
//! `ImageURL` naming its icon. Every field may be missing: what cannot be understood is skipped.

use serde::Serialize;
use serde_json::{Map, Value};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const DEFAULT_PORT: u16 = 8085;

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

const MAX_DEPTH: usize = 12;
const MAX_NODES: usize = 20_000;
const MAX_NAME: usize = 48;
/// Longest list of each kind that is passed on.
const MAX_LIST: usize = 16;
const MAX_GPUS: usize = 8;

// ---------------------------------------------------------------- what is read

/// One temperature (motherboard and other sensors, drives): `group` is the hardware it sits on.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Temp {
    pub name: String,
    pub group: String,
    pub temp_c: f32,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Fan {
    pub name: String,
    pub group: String,
    pub rpm: u32,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GpuReading {
    pub name: String,
    pub temp_c: Option<f32>,
    pub hot_spot_c: Option<f32>,
    /// The fastest of the card's fans (0 = they stand still, as they do on an idle card).
    pub fan_rpm: Option<u32>,
    /// Which adapter of the app's own GPU list this is (set by the sampler, see `match_gpus`); None = no safe match.
    pub luid: Option<String>,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Sensors {
    /// The package (Intel) / Tctl-Tdie (AMD) temperature, or the hottest core where there is no such sensor.
    pub cpu_temp_c: Option<f32>,
    pub gpus: Vec<GpuReading>,
    /// Motherboard and everything else that is not the CPU, a GPU or a drive.
    pub board: Vec<Temp>,
    /// One temperature per drive.
    pub drives: Vec<Temp>,
    /// The fans that turn, then a graphics card's stopped ones (they rest while it is idle). A motherboard header
    /// at 0 RPM has nothing connected and is left out, unless no fan turns at all: then all of them are listed.
    pub fans: Vec<Fan>,
}

impl Sensors {
    const fn empty() -> Self {
        Self { cpu_temp_c: None, gpus: Vec::new(), board: Vec::new(), drives: Vec::new(), fans: Vec::new() }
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
    Ok,
}

/// What the UI gets with every sample.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub status: Status,
    #[serde(flatten)]
    pub sensors: Sensors,
}

// ---------------------------------------------------------------- reading a display value

#[derive(Clone, Copy, PartialEq, Debug)]
enum Unit {
    None,
    Celsius,
    Fahrenheit,
    Rpm,
}

/// "45,0 °C" / "45.0 °C" / "113,0 °F" / "1200 RPM" / "45.5" -> the number and its unit. None for a text that is
/// no number ("-", "") or carries a unit that is not read here (V, W, %, MHz ...).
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
            // the one-character forms of the two units
            "" if unit.contains('\u{2103}') => Unit::Celsius,
            "" if unit.contains('\u{2109}') => Unit::Fahrenheit,
            _ => return None,
        }
    };
    Some((parse_number(number, unit == Unit::Rpm)?, unit))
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

/// A node on the way down to a sensor.
struct Frame {
    id: usize,
    text: String,
    /// Some = a hardware node.
    kind: Option<Kind>,
}

/// One temperature or fan speed with the hardware it belongs to.
struct Raw {
    hw: usize,
    hw_name: String,
    kind: Kind,
    what: What,
    name: String,
    value: f32,
}

/// A name as it is shown: one line, no control characters, not endless.
fn clean(s: &str) -> String {
    let words: Vec<&str> = s.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect();
    words.join(" ").chars().take(MAX_NAME).collect()
}

fn text_of(obj: &Map<String, Value>, key: &str) -> Option<String> {
    obj.get(key).and_then(Value::as_str).map(str::to_string)
}

/// Is this node a temperature or a fan speed, and what does it read? `Type` decides where it is given (newer
/// versions), then the sensor's identifier, then the unit of the value. Temperatures come back in °C.
fn reading(obj: &Map<String, Value>) -> Option<(What, f32)> {
    let by_type = obj.get("Type").and_then(Value::as_str).map(|t| match t.to_ascii_lowercase().as_str() {
        "temperature" => Some(What::Temp),
        "fan" => Some(What::Fan),
        _ => None,
    });
    let by_id = obj.get("SensorId").and_then(Value::as_str).map(|id| {
        let id = id.to_ascii_lowercase();
        if id.contains("/temperature/") {
            Some(What::Temp)
        } else if id.contains("/fan/") {
            Some(What::Fan)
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
    let what = match (declared.flatten(), unit) {
        (Some(What::Temp), Unit::Rpm) | (Some(What::Fan), Unit::Celsius | Unit::Fahrenheit) => return None,
        (Some(w), _) => w,
        (None, Unit::Celsius | Unit::Fahrenheit) => What::Temp,
        (None, Unit::Rpm) => What::Fan,
        (None, Unit::None) => return None,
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

fn walk(node: &Value, stack: &mut Vec<Frame>, seen: &mut usize, out: &mut Vec<Raw>) {
    let Some(obj) = node.as_object() else { return };
    if stack.len() >= MAX_DEPTH || *seen >= MAX_NODES {
        return;
    }
    *seen += 1;
    let id = *seen;
    let text = clean(&text_of(obj, "Text").unwrap_or_default());
    let children = obj.get("Children").and_then(Value::as_array).filter(|c| !c.is_empty());
    let hardware = text_of(obj, "HardwareId")
        .and_then(|h| kind_of_id(&h))
        .or_else(|| text_of(obj, "ImageURL").and_then(|u| kind_of_icon(&u)));
    if hardware.is_none() && (children.is_none() || obj.contains_key("SensorId") || obj.contains_key("Type")) {
        if let Some((what, value)) = reading(obj) {
            let (hw, hw_name, kind) = owner(stack);
            let kind = kind
                .or_else(|| text_of(obj, "SensorId").and_then(|s| kind_of_id(&s)))
                .unwrap_or(Kind::Other);
            out.push(Raw { hw, hw_name, kind, what, name: text.clone(), value });
        }
    }
    let Some(children) = children else { return };
    stack.push(Frame { id, text, kind: hardware });
    for child in children {
        walk(child, stack, seen, out);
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

fn hottest(values: impl Iterator<Item = f32>) -> Option<f32> {
    values.reduce(f32::max)
}

fn build(mut raw: Vec<Raw>) -> Sensors {
    let mut out = Sensors::default();
    raw.retain(|r| r.what == What::Fan || !is_fact(&r.name));

    // CPU: the best kind of sensor there is; of several of that kind (cores, two sockets) the hottest.
    let cpu: Vec<(u8, f32)> = raw
        .iter()
        .filter(|r| r.kind == Kind::Cpu && r.what == What::Temp && plausible_temp(r.value))
        .map(|r| (cpu_rank(&r.name), r.value))
        .collect();
    if let Some(best) = cpu.iter().map(|(rank, _)| *rank).min() {
        out.cpu_temp_c = hottest(cpu.iter().filter(|(rank, _)| *rank == best).map(|(_, v)| *v));
    }

    // GPUs and drives: one entry per hardware node, in the tree's order.
    let mut nodes: Vec<(usize, Kind)> = Vec::new();
    for r in &raw {
        if matches!(r.kind, Kind::Gpu | Kind::Drive) && !nodes.contains(&(r.hw, r.kind)) {
            nodes.push((r.hw, r.kind));
        }
    }
    for (hw, kind) in nodes {
        let of_node = || raw.iter().filter(move |r| r.hw == hw && r.kind == kind);
        let temps: Vec<(String, f32)> = of_node()
            .filter(|r| r.what == What::Temp && plausible_temp(r.value))
            .map(|r| (r.name.to_lowercase(), r.value))
            .collect();
        let name = of_node().next().map(|r| r.hw_name.clone()).unwrap_or_default();
        if kind == Kind::Gpu {
            let is_spot = |n: &str| n.contains("hot spot") || n.contains("hotspot");
            let hot_spot_c = hottest(temps.iter().filter(|(n, _)| is_spot(n)).map(|(_, v)| *v));
            let core = hottest(temps.iter().filter(|(n, _)| n == "gpu core" || n == "core" || n == "gpu" || n == "gpu temperature").map(|(_, v)| *v));
            // A voltage regulator's temperature ("GPU VR SoC", "GPU VR VDDC") is not the card's: a card with nothing
            // else has no temperature here.
            let is_vr = |n: &str| n.split_whitespace().any(|w| w == "vr" || w == "vrm");
            let other = hottest(temps.iter().filter(|(n, _)| !is_spot(n) && !is_vr(n)).map(|(_, v)| *v));
            let fan_rpm = of_node().filter(|r| r.what == What::Fan).filter_map(|r| plausible_rpm(r.value)).max();
            let temp_c = core.or(other).or(hot_spot_c);
            if (temp_c.is_some() || fan_rpm.is_some()) && out.gpus.len() < MAX_GPUS {
                out.gpus.push(GpuReading { name, temp_c, hot_spot_c, fan_rpm, luid: None });
            }
        } else {
            // "Temperature" is the drive's own (composite) reading; numbered ones are single sensors inside it.
            let own = temps.iter().find(|(n, _)| n == "temperature" || n.contains("composite")).map(|(_, v)| *v);
            if let Some(temp_c) = own.or_else(|| hottest(temps.iter().map(|(_, v)| *v))) {
                // a drive is shown by its name: one without is not listed
                if out.drives.len() < MAX_LIST && !name.is_empty() {
                    out.drives.push(Temp { name, group: String::new(), temp_c });
                }
            }
        }
    }

    out.board = raw
        .iter()
        .filter(|r| r.kind == Kind::Other && r.what == What::Temp && plausible_temp(r.value) && !r.name.is_empty())
        .map(|r| Temp { name: r.name.clone(), group: r.hw_name.clone(), temp_c: r.value })
        .take(MAX_LIST)
        .collect();

    let fans: Vec<(Kind, Fan)> = raw
        .iter()
        .filter(|r| r.what == What::Fan && !r.name.is_empty())
        .filter_map(|r| Some((r.kind, Fan { name: r.name.clone(), group: r.hw_name.clone(), rpm: plausible_rpm(r.value)? })))
        .collect();
    let turning = fans.iter().any(|(_, f)| f.rpm > 0);
    let (moving, still): (Vec<_>, Vec<_>) = fans.into_iter().partition(|(_, f)| f.rpm > 0);
    out.fans = moving
        .into_iter()
        .chain(still.into_iter().filter(|(kind, _)| !turning || *kind == Kind::Gpu))
        .map(|(_, f)| f)
        .take(MAX_LIST)
        .collect();
    out
}

/// LHM's `data.json` -> the compact model. None when the text is not LHM's tree at all (another program answers
/// on the port); a tree without a single temperature or fan is an empty model.
pub fn parse(json: &str) -> Option<Sensors> {
    let root: Value = serde_json::from_str(json).ok()?;
    root.as_object()?.get("Children")?.as_array()?;
    let mut raw = Vec::new();
    walk(&root, &mut Vec::new(), &mut 0, &mut raw);
    Some(build(raw))
}

// ---------------------------------------------------------------- which of the app's GPUs is which

fn norm_gpu(s: &str) -> String {
    let s = s.to_lowercase().replace("(r)", " ").replace("(tm)", " ");
    s.split_whitespace().filter(|w| !matches!(*w, "nvidia" | "amd" | "ati" | "intel")).collect::<Vec<_>>().join(" ")
}

/// For every GPU of the app's list (`app`, names as DXGI gives them): which of LHM's GPUs (`lhm`) it is. The two
/// lists come in different orders, so the only safe link is the name, and only when it is unambiguous: two
/// identical cards get no match rather than each other's temperature (the same rule as NVML, see gpusensors.rs).
pub fn match_gpus(app: &[String], lhm: &[String]) -> Vec<Option<usize>> {
    // One card on each side: nothing to confuse.
    if app.len() == 1 && lhm.len() == 1 {
        return vec![Some(0)];
    }
    app.iter()
        .map(|name| {
            let me = norm_gpu(name);
            if me.is_empty() || app.iter().filter(|n| norm_gpu(n) == me).count() != 1 {
                return None;
            }
            let mut hits = lhm.iter().enumerate().filter(|(_, n)| norm_gpu(n) == me).map(|(i, _)| i);
            match (hits.next(), hits.next()) {
                (Some(i), None) => Some(i),
                _ => None,
            }
        })
        .collect()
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
const EXPECTED_FOR: Duration = Duration::from_secs(90);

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

/// Settings > "Temperature and Fan Sensors" and its port. On: the thread starts; off: it ends and the readings go.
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
        return;
    }
    publish(None, Status::Waiting, Sensors::default());
    let started = std::thread::Builder::new().name("lhm".into()).spawn(move || run(generation));
    if started.is_err() {
        *cfg = (false, port);
        publish(None, Status::Off, Sensors::default());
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

/// Does LHM answer on this port right now? One question with the usual short time limits (Settings asks this
/// when the feature is switched on; never called from the sampler).
pub fn answers(port: u16) -> bool {
    fetch(&agent(), port).and_then(|body| parse(&body)).is_some()
}

/// The last answer, for the sampler: a copy, never a network call.
pub fn report() -> Report {
    let s = lock(&SHARED);
    if s.status == Status::Ok && s.at.is_none_or(|t| t.elapsed() > STALE) {
        return Report { status: Status::Unavailable, sensors: Sensors::default() };
    }
    Report { status: s.status, sensors: s.sensors.clone() }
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
        .user_agent("PulseTray")
        .build()
        .into()
}

/// One question. None for everything that is not a 200 with a readable body of a sane size.
fn fetch(agent: &ureq::Agent, port: u16) -> Option<String> {
    let url = format!("http://127.0.0.1:{port}/data.json");
    let mut resp = agent.get(&url).call().ok()?;
    if resp.status().as_u16() != 200 {
        return None;
    }
    resp.body_mut().with_config().limit(MAX_BODY).read_to_string().ok()
}

fn alive(generation: u64) -> bool {
    GENERATION.load(Ordering::SeqCst) == generation
}

fn run(generation: u64) {
    let agent = agent();
    let mut backoff = Backoff::default();
    while alive(generation) {
        let asked = Instant::now();
        let sensors = fetch(&agent, PORT.load(Ordering::SeqCst)).and_then(|body| parse(&body));
        let expected = expected();
        match (backoff.step(sensors.is_some(), expected), sensors) {
            (Outcome::Fresh, Some(s)) => publish(Some(generation), Status::Ok, s),
            (Outcome::Keep, _) => {}
            (Outcome::Starting, _) => publish(Some(generation), Status::Waiting, Sensors::default()),
            _ => publish(Some(generation), Status::Unavailable, Sensors::default()),
        }
        // Wait in short steps: the thread ends soon after the setting is switched off, and a popup that opens
        // gets its numbers without waiting out a long pause (but never sooner than `FAST` after the last question).
        let mut until = asked + backoff.delay(FOREGROUND.load(Ordering::Relaxed), expected);
        while alive(generation) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(200));
            if KICK.swap(false, Ordering::Relaxed) {
                until = until.min(asked + FAST);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        for bad in ["", "-", "  ", "°C", "RPM", "n/a", "1.2.3,4,5 °C", "12,5 V", "35,0 %", "4200 MHz", "65,0 W", "abc °C", "1,5,5.2.1 RPM"] {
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
                                sensor("VRM MOS", "47,5 °C", "Temperature", "/lpc/nct6797d/0/temperature/2"),
                                sensor("Temperature #4", "0,0 °C", "Temperature", "/lpc/nct6797d/0/temperature/3"),
                                sensor("Temperature #5", "127,5 °C", "Temperature", "/lpc/nct6797d/0/temperature/4"),
                                sensor("Temperature #6", "-55,0 °C", "Temperature", "/lpc/nct6797d/0/temperature/5"),
                            ],
                        ),
                        group(
                            "Fans",
                            "fan.png",
                            vec![
                                sensor("CPU Fan", "1187 RPM", "Fan", "/lpc/nct6797d/0/fan/0"),
                                sensor("Pump Fan", "0 RPM", "Fan", "/lpc/nct6797d/0/fan/1"),
                                sensor("System Fan #1", "842 RPM", "Fan", "/lpc/nct6797d/0/fan/2"),
                                sensor("System Fan #2", "0 RPM", "Fan", "/lpc/nct6797d/0/fan/3"),
                            ],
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
                        vec![
                            sensor("GPU Fan 1", "1320 RPM", "Fan", "/gpu-nvidia/0/fan/1"),
                            sensor("GPU Fan 2", "1415 RPM", "Fan", "/gpu-nvidia/0/fan/2"),
                        ],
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

    fn temp(name: &str, group: &str, temp_c: f32) -> Temp {
        Temp { name: name.into(), group: group.into(), temp_c }
    }

    fn fan(name: &str, group: &str, rpm: u32) -> Fan {
        Fan { name: name.into(), group: group.into(), rpm }
    }

    #[test]
    fn a_whole_desktop_tree_with_decimal_commas() {
        let s = parse(&desktop()).expect("LHM's tree");
        assert_eq!(s.cpu_temp_c, Some(61.4), "Tctl/Tdie stands for the CPU, not the hotter CCD");
        assert_eq!(
            s.gpus,
            vec![GpuReading { name: "NVIDIA GeForce RTX 3060".into(), temp_c: Some(54.0), hot_spot_c: Some(63.5), fan_rpm: Some(1415), luid: None }]
        );
        // the board names the group (not its sensor chip); unconnected inputs (0, 127.5, -55) are left out
        let board = "MSI MAG B550 TOMAHAWK";
        assert_eq!(s.board, vec![temp("CPU Core", board, 52.5), temp("System", board, 38.0), temp("VRM MOS", board, 47.5)]);
        assert_eq!(s.drives, vec![temp("Samsung SSD 970 EVO Plus 1TB", "", 41.0)], "the drive's own reading, not its hottest sensor");
        // headers nothing is connected to (0 RPM) are skipped; voltages, loads, powers and fan controls are no readings
        assert_eq!(
            s.fans,
            vec![
                fan("CPU Fan", board, 1187),
                fan("System Fan #1", board, 842),
                fan("GPU Fan 1", "NVIDIA GeForce RTX 3060", 1320),
                fan("GPU Fan 2", "NVIDIA GeForce RTX 3060", 1415),
            ]
        );
    }

    #[test]
    fn the_same_tree_with_decimal_points_reads_the_same() {
        let english = desktop().replace(",0 °C", ".0 °C").replace(",5 °C", ".5 °C").replace(",4 °C", ".4 °C");
        assert!(english.contains("61.4 °C") && !english.contains("61,4"));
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
                        group("Controls", "control.png", vec![old_sensor("Fan Control #1", "40.0 %")]),
                    ],
                )],
            ),
            group("AMD Ryzen 5 3600", "cpu.png", vec![group("Temperatures", "temperature.png", vec![old_sensor("Core (Tctl/Tdie)", "48.9 °C")])]),
            group(
                "Radeon RX 580 Series",
                "ati.png",
                vec![
                    group("Temperatures", "temperature.png", vec![old_sensor("GPU Core", "50.0 °C")]),
                    group("Fans", "fan.png", vec![old_sensor("GPU Fan", "0 RPM")]),
                ],
            ),
            group("WDC WD10EZEX", "hdd.png", vec![group("Temperatures", "temperature.png", vec![old_sensor("Temperature", "33.0 °C")])]),
        ]);
        let s = parse(&json).expect("LHM's tree");
        assert_eq!(s.cpu_temp_c, Some(48.9));
        assert_eq!(s.gpus, vec![GpuReading { name: "Radeon RX 580 Series".into(), temp_c: Some(50.0), hot_spot_c: None, fan_rpm: Some(0), luid: None }]);
        assert_eq!(s.board, vec![temp("Temperature #1", "ASUS PRIME B450M-A", 36.0)]);
        assert_eq!(s.drives, vec![temp("WDC WD10EZEX", "", 33.0)]);
        assert_eq!(s.fans, vec![fan("Fan #1", "ASUS PRIME B450M-A", 903), fan("GPU Fan", "Radeon RX 580 Series", 0)], "the fan that turns first, then the card's resting one");
    }

    #[test]
    fn a_bare_tree_without_icons_or_ids_still_gives_its_readings() {
        // Nothing says what is hardware: the node above a sensor's group names it, the sensor's own id says what it is.
        let bare = |text: &str, children: Vec<Value>| serde_json::json!({ "Text": text, "Children": children });
        let leaf = |text: &str, value: &str| serde_json::json!({ "Text": text, "Value": value });
        let json = serde_json::json!({
            "Children": [bare("PC", vec![
                bare("Some CPU", vec![bare("Temperatures", vec![
                    serde_json::json!({ "Text": "CPU Package", "Value": "58,0 °C", "SensorId": "/intelcpu/0/temperature/4" }),
                ])]),
                bare("Some Board", vec![bare("Temperatures", vec![leaf("System", "35,0 °C")]), bare("Fans", vec![leaf("Fan #2", "650 RPM")])]),
                // numbers instead of display texts (with `Type`), and values that are not even texts
                bare("Other", vec![bare("Temperatures", vec![
                    serde_json::json!({ "Text": "Probe", "Value": 44.5, "Type": "Temperature" }),
                    serde_json::json!({ "Text": "Broken", "Value": null, "Type": "Temperature" }),
                    serde_json::json!({ "Text": "Raw only", "RawValue": "39.0 °C", "Type": "Temperature" }),
                    serde_json::json!({ "Text": "No type, no unit", "Value": 50 }),
                ])]),
            ])]
        })
        .to_string();
        let s = parse(&json).expect("a tree");
        assert_eq!(s.cpu_temp_c, Some(58.0));
        assert_eq!(s.board, vec![temp("System", "Some Board", 35.0), temp("Probe", "Other", 44.5), temp("Raw only", "Other", 39.0)]);
        assert_eq!(s.fans, vec![fan("Fan #2", "Some Board", 650)]);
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
        let fans: Vec<(&str, u32)> = s.fans.iter().map(|f| (f.group.as_str(), f.rpm)).collect();
        assert_eq!(
            fans,
            vec![("NVIDIA GeForce RTX 3090", 2100), ("NVIDIA GeForce RTX 3090", 1800), ("AMD Radeon(TM) Graphics", 0)],
            "the fans that turn first, then a card's resting one"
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
                    vec![
                        t("DIMM #1", "41,3 °C", "/memory/dimm/1/temperature/0"),
                        t("Temperature Sensor Resolution", "0,3 °C", "/memory/dimm/1/temperature/1"),
                        t("Thermal Sensor Low Limit", "0,0 °C", "/memory/dimm/1/temperature/2"),
                        t("Thermal Sensor High Limit", "55,0 °C", "/memory/dimm/1/temperature/3"),
                        t("Thermal Sensor Critical High Limit", "85,0 °C", "/memory/dimm/1/temperature/5"),
                    ],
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
        assert_eq!(s.board, vec![temp("DIMM #1", "Corsair - CMH32GX5M2E6000Z36 (#1)", 41.3)]);
        assert_eq!(
            s.drives,
            vec![temp("Samsung SSD 990 PRO with Heatsink 2TB", "", 51.0), temp("Some NVMe", "", 48.0), temp("SanDisk Portable SSD", "", 40.0)]
        );
        assert_eq!(
            s.gpus,
            vec![GpuReading { name: "NVIDIA GeForce RTX 4070".into(), temp_c: Some(56.0), hot_spot_c: Some(64.7), fan_rpm: None, luid: None }]
        );
    }

    #[test]
    fn unconnected_board_headers_are_left_out_but_a_resting_graphics_card_is_shown() {
        // The same real PC: two fans on the board turn, six headers are empty, the card's two fans rest.
        let f = |name: &str, value: &str, id: &str| sensor(name, value, "Fan", id);
        let json = tree(vec![
            hardware(
                "MSI B650 GAMING PLUS WIFI (MS-7E26)",
                "mainboard.png",
                "/motherboard",
                vec![hardware(
                    "Nuvoton NCT6687D",
                    "chip.png",
                    "/lpc/nct6687d/0",
                    vec![group(
                        "Fans",
                        "fan.png",
                        vec![
                            f("System Fan #1", "0 RPM", "/lpc/nct6687d/0/fan/2"),
                            f("CPU Fan", "1114 RPM", "/lpc/nct6687d/0/fan/0"),
                            f("Pump Fan", "2708 RPM", "/lpc/nct6687d/0/fan/1"),
                            f("System Fan #2", "0 RPM", "/lpc/nct6687d/0/fan/3"),
                        ],
                    )],
                )],
            ),
            hardware(
                "NVIDIA GeForce RTX 4070",
                "nvidia.png",
                "/gpu-nvidia/0",
                vec![
                    group("Temperatures", "temperature.png", vec![sensor("GPU Core", "57,0 °C", "Temperature", "/gpu-nvidia/0/temperature/0")]),
                    group("Fans", "fan.png", vec![f("GPU Fan 1", "0 RPM", "/gpu-nvidia/0/fan/1"), f("GPU Fan 2", "0 RPM", "/gpu-nvidia/0/fan/2")]),
                ],
            ),
        ]);
        let s = parse(&json).expect("LHM's tree");
        let board = "MSI B650 GAMING PLUS WIFI (MS-7E26)";
        let card = "NVIDIA GeForce RTX 4070";
        assert_eq!(s.fans, vec![fan("CPU Fan", board, 1114), fan("Pump Fan", board, 2708), fan("GPU Fan 1", card, 0), fan("GPU Fan 2", card, 0)]);
        assert_eq!(s.gpus[0].fan_rpm, Some(0));
    }

    #[test]
    fn stopped_fans_are_listed_when_no_fan_turns_at_all() {
        let json = tree(vec![hardware(
            "NVIDIA GeForce RTX 4070",
            "nvidia.png",
            "/gpu-nvidia/0",
            vec![group(
                "Fans",
                "fan.png",
                vec![sensor("GPU Fan 1", "0 RPM", "Fan", "/gpu-nvidia/0/fan/1"), sensor("GPU Fan 2", "0 RPM", "Fan", "/gpu-nvidia/0/fan/2")],
            )],
        )]);
        let s = parse(&json).expect("LHM's tree");
        assert_eq!(s.fans, vec![fan("GPU Fan 1", "NVIDIA GeForce RTX 4070", 0), fan("GPU Fan 2", "NVIDIA GeForce RTX 4070", 0)]);
        assert_eq!(s.gpus.iter().map(|g| (g.temp_c, g.fan_rpm)).collect::<Vec<_>>(), vec![(None, Some(0))], "the card's fans stand still");
        // no fan turns anywhere: the board's headers are listed too (a PC whose fans all rest, or all unread)
        let quiet = tree(vec![group("Board", "mainboard.png", vec![group("Fans", "fan.png", vec![old_sensor("Fan #1", "0 RPM"), old_sensor("Fan #2", "0 RPM")])])]);
        assert_eq!(parse(&quiet).map(|s| s.fans.len()), Some(2));
        // a nonsense speed (a glitching header) is no fan
        let glitch = tree(vec![group("Board", "mainboard.png", vec![group("Fans", "fan.png", vec![old_sensor("Fan #1", "65535 RPM"), old_sensor("Fan #2", "-1 RPM")])])]);
        assert_eq!(parse(&glitch).map(|s| s.fans), Some(Vec::new()));
    }

    #[test]
    fn missing_fields_and_odd_nodes_are_skipped() {
        let json = serde_json::json!({
            "Children": [
                null, 7, "text", [], {},
                { "Text": 12, "Children": "none" },
                { "Children": [{ "Children": [{ "Value": "40,0 °C" }] }] },
                { "Text": "  A\tname\nwith\u{7} breaks  ", "ImageURL": "images_icon/mainboard.png", "Children": [
                    { "Text": "Temperatures", "Children": [
                        { "Text": "Kept", "Value": "40,0 °C" },
                        { "Text": "No value" },
                        { "Text": "Wrong unit for its type", "Value": "900 RPM", "Type": "Temperature" },
                        { "Text": "Another type", "Value": "40,0 °C", "Type": "Voltage" },
                        { "Text": "Min and Max only", "Min": "30,0 °C", "Max": "50,0 °C" },
                    ] },
                ] },
            ]
        })
        .to_string();
        let s = parse(&json).expect("a tree");
        assert_eq!(s.board, vec![temp("Kept", "A name with breaks", 40.0)], "a reading without a name is not listed either");
        assert!(s.cpu_temp_c.is_none() && s.gpus.is_empty() && s.drives.is_empty() && s.fans.is_empty());
    }

    #[test]
    fn deep_nesting_is_followed_to_a_limit_and_never_overflows() {
        let nested = |depth: usize| {
            let mut node = serde_json::json!({ "Text": "Deep", "Value": "40,0 °C" });
            for i in 0..depth {
                node = serde_json::json!({ "Text": format!("level {i}"), "Children": [node] });
            }
            node.to_string()
        };
        assert_eq!(parse(&nested(6)).map(|s| s.board.len()), Some(1), "LHM's own depth and a little more");
        assert_eq!(parse(&nested(MAX_DEPTH + 5)).map(|s| s.board.len()), Some(0), "too deep to be LHM: not followed");
        // far deeper than the JSON reader itself accepts: refused as a whole, no stack overflow
        let absurd = format!("{}{}", r#"{"Children":["#.repeat(5000), "]}".repeat(5000));
        assert_eq!(parse(&absurd), None);
    }

    #[test]
    fn huge_trees_and_long_names_are_cut_down() {
        let many: Vec<Value> = (0..200).map(|i| old_sensor(&format!("Temperature #{i}"), "40,0 °C")).collect();
        let fans: Vec<Value> = (0..200).map(|i| old_sensor(&format!("Fan #{i}"), "900 RPM")).collect();
        let long = "x".repeat(500);
        let json = tree(vec![group(&long, "mainboard.png", vec![group("Temperatures", "temperature.png", many), group("Fans", "fan.png", fans)])]);
        let s = parse(&json).expect("LHM's tree");
        assert_eq!((s.board.len(), s.fans.len()), (MAX_LIST, MAX_LIST));
        assert_eq!(s.board[0].group.chars().count(), MAX_NAME);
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

    // ---- GPUs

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

    /// A one-request web server on a free port of this PC, answering like LHM (or like something else).
    fn serve_once(status: &'static str, body: String) -> u16 {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
        let port = listener.local_addr().expect("its address").port();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut request = [0u8; 2048];
                let n = stream.read(&mut request).unwrap_or(0);
                let asked = String::from_utf8_lossy(&request[..n]).to_string();
                let body = if asked.starts_with("GET /data.json ") { body } else { "wrong request".into() };
                let head = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(body.as_bytes());
            }
        });
        port
    }

    #[test]
    fn the_tree_is_fetched_from_this_pc_and_parsed() {
        let port = serve_once("200 OK", desktop());
        let body = fetch(&agent(), port).expect("an answer");
        assert_eq!(parse(&body).and_then(|s| s.cpu_temp_c), Some(61.4), "the degree sign arrives as UTF-8");
    }

    #[test]
    fn anything_but_a_good_answer_is_no_answer() {
        assert_eq!(fetch(&agent(), serve_once("401 Unauthorized", "{}".into())), None, "LHM with a password set");
        assert_eq!(fetch(&agent(), serve_once("404 Not Found", "nope".into())), None);
        assert_eq!(fetch(&agent(), serve_once("302 Found\r\nLocation: http://example.invalid/", String::new())), None, "redirects are not followed");
        // another program on the port: fetched, but not a tree
        let other = fetch(&agent(), serve_once("200 OK", "<html>router login</html>".into()));
        assert_eq!(other.as_deref().and_then(parse), None);
    }

    #[test]
    fn a_closed_port_fails_fast() {
        // bind and drop: the port is free again and nothing listens on it
        let port = std::net::TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).expect("a free port").port();
        let started = Instant::now();
        assert_eq!(fetch(&agent(), port), None);
        assert!(started.elapsed() < Duration::from_millis(1500), "took {:?}", started.elapsed());
    }

    #[test]
    fn a_server_that_never_answers_is_given_up_within_the_time_limit() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
        let port = listener.local_addr().expect("its address").port();
        // accepts the connection (the backlog does) and then says nothing
        let started = Instant::now();
        assert_eq!(fetch(&agent(), port), None);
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
        assert_eq!((on.status, on.sensors.cpu_temp_c), (Status::Ok, Some(61.4)));
        let generation = GENERATION.load(Ordering::SeqCst);
        configure(true, port);
        assert_eq!(GENERATION.load(Ordering::SeqCst), generation, "the same setting again starts nothing");

        // another port, where nothing listens: the old readings go at once, and it says so instead of failing
        let closed = std::net::TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).expect("a free port").port();
        configure(true, closed);
        assert_ne!(report().status, Status::Ok);
        let gone = wait_for(Status::Unavailable, Duration::from_secs(5));
        assert_eq!(gone, Report { status: Status::Unavailable, sensors: Sensors::default() });

        configure(false, closed);
        assert_eq!(report(), Report::default(), "off: nothing is shown, not even as missing");
        assert_eq!(GENERATION.load(Ordering::SeqCst), generation + 2, "every change ends the thread of the setting before it");
        // port 0 is no port: the default one is meant (and with the feature off nothing is asked there)
        configure(false, 0);
        assert_eq!(*lock(&CONFIG), (false, DEFAULT_PORT));
        set_foreground(false);
    }

    #[test]
    fn the_report_is_camel_case_with_a_lowercase_status() {
        let mut sensors = parse(&desktop()).expect("LHM's tree");
        sensors.gpus[0].luid = Some("luid_0x00000000_0x00012ab2".into());
        let json = serde_json::to_value(Report { status: Status::Ok, sensors }).expect("serializable");
        assert_eq!(json["status"], "ok");
        assert_eq!(json["cpuTempC"], 61.4f32 as f64);
        assert_eq!(json["gpus"][0]["hotSpotC"], 63.5);
        assert_eq!(json["gpus"][0]["fanRpm"], 1415);
        assert_eq!(json["gpus"][0]["luid"], "luid_0x00000000_0x00012ab2");
        assert_eq!(json["board"][1], serde_json::json!({ "name": "System", "group": "MSI MAG B550 TOMAHAWK", "tempC": 38.0 }));
        assert_eq!(json["drives"][0]["tempC"], 41.0);
        assert_eq!(json["fans"][0], serde_json::json!({ "name": "CPU Fan", "group": "MSI MAG B550 TOMAHAWK", "rpm": 1187 }));
        for (status, text) in [(Status::Off, "off"), (Status::Waiting, "waiting"), (Status::Unavailable, "unavailable")] {
            assert_eq!(serde_json::to_value(Report { status, sensors: Sensors::default() }).expect("serializable")["status"], text);
        }
        assert_eq!(Report::default().status, Status::Off, "nothing is shown as missing before the setting arrives");
    }

    #[test]
    #[ignore = "needs LibreHardwareMonitor running with its web server on: run with --ignored --nocapture"]
    fn live_readings() {
        let body = fetch(&agent(), DEFAULT_PORT).expect("LHM answers on 127.0.0.1:8085");
        let s = parse(&body).expect("LHM's tree");
        println!("{s:#?}");
        assert!(s.cpu_temp_c.is_some());
    }
}

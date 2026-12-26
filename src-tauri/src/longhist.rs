//! The long history (the History page: 6 hours, 24 hours, 7 days, 30 days), kept on disk so it survives a restart.
//!
//! The charts on the tiles hold the last hour in memory (history.rs). Here every minute becomes one line: the average
//! and the highest value of each measure and the app that used the most of the CPU, memory and GPU. A day is one small
//! text file (`history\<day number>.csv`, about 150 KB), kept for `KEEP_DAYS` days, on this PC only.
//!
//! The first `KEPT` apps of every minute (the list behind a click on a moment) stand in a second file of the same day
//! (`<day number>-apps.csv`, about 300 KB): the charts of a whole month never have to read them.
//!
//! Lines are written a few at a time, before the page reads them and when the app quits. A minute without a line means
//! the PC was off or asleep, or PulseTray was not running: the page leaves it empty instead of drawing over it.

use crate::metrics::{Metrics, ProcInfo};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const FOLDER: &str = "history";
/// One day more than the longest range, which starts in the middle of a day.
const KEEP_DAYS: u64 = 32;
const DAY_MIN: u64 = 24 * 60;
/// Finished minutes wait in memory until this many are there (one write every few minutes, not every minute).
const WRITE_EVERY: usize = 5;
const GIB: u64 = 1 << 30;

/// The measures, in the order of a line's columns (each takes two: average and highest).
const KEYS: [&str; 13] =
    ["cpu", "ram", "gpu", "vram", "cpuTemp", "gpuTemp", "cpuPower", "gpuPower", "down", "up", "read", "write", "battery"];
const N: usize = KEYS.len();
/// The apps named at the end of a line: who used the most CPU (%), memory (bytes) and GPU (%).
const TOPS: [&str; 3] = ["cpu", "ram", "gpu"];
/// The lists in the apps file, `TOPS` first: also who read and wrote the most (bytes per second).
const LISTS: [&str; 4] = ["cpu", "ram", "gpu", "disk"];
/// Apps kept per list and minute, and from which value on: less than that is nobody's load.
const KEPT: usize = 5;
/// Apps written down per list and minute. Of the memory more: there the apps around the fifth place are all of a size,
/// and one that drops out of the list for some minutes would seem to have used less.
const WRITTEN: [usize; 4] = [KEPT, 8, KEPT, KEPT];
const LEAST: [f64; 4] = [0.1, 1.0, 0.1, 10_240.0];
/// Between the names and values of one list. No program's file name can hold it.
const BAR: char = '|';

#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Pair {
    avg: f64,
    max: f64,
}

type TopApp = Option<(String, f64)>;
/// Per list (`LISTS`) the apps of a minute, the busiest first.
type Lists = [Vec<(String, f64)>; 4];

/// One finished minute (`minute` = minutes since 1970).
#[derive(Clone, Debug, PartialEq)]
struct Row {
    minute: u64,
    values: [Option<Pair>; N],
    tops: [TopApp; 3],
    /// In a file of its own, read only for a moment someone clicked (empty in the rows of the charts).
    lists: Lists,
}

#[derive(Default)]
struct Sum {
    sum: f64,
    n: u32,
    max: f64,
}

impl Sum {
    fn add(&mut self, v: Option<f64>) {
        let Some(v) = v.filter(|v| v.is_finite()) else { return };
        self.max = if self.n == 0 { v } else { self.max.max(v) };
        self.sum += v;
        self.n += 1;
    }

    fn pair(&self) -> Option<Pair> {
        (self.n > 0).then(|| Pair { avg: self.sum / self.n as f64, max: self.max })
    }
}

/// The minute being measured.
#[derive(Default)]
struct Open {
    minute: u64,
    sums: [Sum; N],
    /// Per list the apps seen in this minute with the sum of their readings, and how many readings there were.
    apps: [HashMap<String, f64>; 4],
    readings: [u32; 4],
}

fn share(used: u64, total: u64) -> Option<f64> {
    (total > 0).then(|| (used as f64 / total as f64 * 100.0).min(100.0))
}

fn highest(it: impl Iterator<Item = f64>) -> Option<f64> {
    it.filter(|v| v.is_finite()).reduce(f64::max)
}

/// One sample's values in the order of `KEYS`. With several GPUs: the busiest one's load, the hottest one's
/// temperature, their power together.
fn values(m: &Metrics) -> [Option<f64>; N] {
    let gpu_mem = |g: &crate::metrics::GpuNow| {
        if g.vram_total >= GIB { share(g.vram_used, g.vram_total) } else { share(g.shared_used, g.shared_total) }
    };
    // the GPUs are not read in every sample: an old reading must not be counted again
    let gpus: &[crate::metrics::GpuNow] = if m.gpus_fresh { &m.gpus } else { &[] };
    let watts: Vec<f64> = gpus.iter().filter_map(|g| g.sensors.power_w).map(f64::from).collect();
    [
        Some(m.cpu_usage as f64),
        share(m.mem_used, m.mem_total),
        highest(gpus.iter().map(|g| g.usage as f64)),
        highest(gpus.iter().filter_map(gpu_mem)),
        m.cpu_temp_c.map(f64::from),
        highest(gpus.iter().filter_map(|g| g.sensors.temp_c).map(f64::from)),
        m.cpu_power_w.map(f64::from),
        (!watts.is_empty()).then(|| watts.iter().sum()),
        Some(m.net_down),
        Some(m.net_up),
        Some(m.disk_read),
        Some(m.disk_write),
        m.battery.present.then_some(m.battery.percent as f64),
    ]
}

impl Open {
    fn add(&mut self, m: &Metrics) {
        for (s, v) in self.sums.iter_mut().zip(values(m)) {
            s.add(v);
        }
        if !m.procs_sampled {
            return;
        }
        let mut note = |i: usize, list: &[ProcInfo], of: fn(&ProcInfo) -> f64| {
            self.readings[i] += 1;
            for p in list {
                let v = of(p);
                if v > 0.0 {
                    *self.apps[i].entry(p.name.clone()).or_default() += v;
                }
            }
        };
        note(0, &m.top_cpu, |p| p.cpu as f64);
        note(1, &m.top_mem, |p| p.mem as f64);
        if m.procs_gpu_fresh {
            note(2, &m.top_gpu, |p| p.gpu as f64);
        }
        note(3, &m.top_disk, |p| p.disk);
    }

    /// The first apps of a list, each with its average over the minute's readings.
    fn first(&self, i: usize) -> Vec<(String, f64)> {
        let n = self.readings[i].max(1) as f64;
        let mut all: Vec<(&String, f64)> = self.apps[i].iter().map(|(name, sum)| (name, sum / n)).filter(|a| a.1 >= LEAST[i]).collect();
        all.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
        all.into_iter().take(WRITTEN[i]).map(|(name, v)| (name.clone(), v)).collect()
    }

    fn row(&self) -> Option<Row> {
        if self.sums[0].n == 0 {
            return None;
        }
        let lists: Lists = std::array::from_fn(|i| self.first(i));
        // below 0.5 % nobody "used the most"
        let top = |i: usize| -> TopApp { lists[i].first().filter(|a| i == 1 || a.1 >= 0.5).cloned() };
        Some(Row { minute: self.minute, values: std::array::from_fn(|i| self.sums[i].pair()), tops: std::array::from_fn(top), lists })
    }
}

/// At most two decimals, no trailing zeros: "12.5", "0", "183422".
fn num(v: f64) -> String {
    let s = if v.abs() >= 1000.0 { format!("{v:.0}") } else { format!("{v:.2}") };
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
}

fn header() -> String {
    let mut cols = vec!["minute".to_string()];
    for k in KEYS {
        cols.push(format!("{k}.avg"));
        cols.push(format!("{k}.max"));
    }
    for t in TOPS {
        cols.push(format!("{t}.app"));
        cols.push(format!("{t}.value"));
    }
    cols.join(";")
}

/// The first line of an apps file. Its first column is not called "minute" on purpose: versions before 1.3 read every
/// file of a day and would take these lines for minutes without values.
fn apps_header() -> String {
    format!("at;{}", LISTS.join(";"))
}

/// One minute of an apps file: `29640000;chrome.exe|12.5|Code.exe|3.1;...`, None when nobody did anything.
fn apps_line(minute: u64, lists: &Lists) -> Option<String> {
    if lists.iter().all(|l| l.is_empty()) {
        return None;
    }
    let cell = |l: &Vec<(String, f64)>| {
        let parts: Vec<String> = l.iter().map(|(n, v)| format!("{}{BAR}{}", n.replace([';', BAR, '\n', '\r'], "_"), num(*v))).collect();
        parts.join("|")
    };
    Some(format!("{minute};{}", lists.iter().map(cell).collect::<Vec<_>>().join(";")))
}

fn parse_apps(line: &str, cols: &HashMap<&str, usize>) -> Option<(u64, Lists)> {
    let f: Vec<&str> = line.split(';').collect();
    let get = |name: &str| cols.get(name).and_then(|&i| f.get(i)).copied();
    let list = |i: usize| -> Vec<(String, f64)> {
        let parts: Vec<&str> = get(LISTS[i]).unwrap_or("").split(BAR).collect();
        parts
            .chunks_exact(2)
            .filter_map(|c| Some((c[0].to_string(), c[1].parse::<f64>().ok().filter(|v| v.is_finite())?)))
            .filter(|a| !a.0.is_empty())
            .collect()
    };
    Some((get("at")?.parse().ok()?, std::array::from_fn(list)))
}

impl Row {
    fn line(&self) -> String {
        let mut out = vec![self.minute.to_string()];
        for v in &self.values {
            out.push(v.map(|p| num(p.avg)).unwrap_or_default());
            out.push(v.map(|p| num(p.max)).unwrap_or_default());
        }
        for t in &self.tops {
            // a program's name can hold the separator
            out.push(t.as_ref().map(|(n, _)| n.replace([';', '\n', '\r'], "_")).unwrap_or_default());
            out.push(t.as_ref().map(|(_, v)| num(*v)).unwrap_or_default());
        }
        out.join(";")
    }

    /// `cols` = where each column stands in this file (its first line says so: a later version may know more).
    fn parse(line: &str, cols: &HashMap<&str, usize>) -> Option<Row> {
        let f: Vec<&str> = line.split(';').collect();
        let get = |name: &str| cols.get(name).and_then(|&i| f.get(i)).copied().filter(|s| !s.is_empty());
        let number = |name: String| get(&name).and_then(|s| s.parse::<f64>().ok()).filter(|v| v.is_finite());
        Some(Row {
            minute: get("minute")?.parse().ok()?,
            values: std::array::from_fn(|i| {
                let avg = number(format!("{}.avg", KEYS[i]))?;
                Some(Pair { avg, max: number(format!("{}.max", KEYS[i])).unwrap_or(avg) })
            }),
            tops: std::array::from_fn(|i| {
                Some((get(&format!("{}.app", TOPS[i]))?.to_string(), number(format!("{}.value", TOPS[i]))?))
            }),
            lists: Lists::default(),
        })
    }
}

/// The day a file belongs to: `20811.csv` and `20811-apps.csv`, or `20811-2.csv` when an update changed the columns in
/// the middle of a day.
fn day_of(file: &Path) -> Option<u64> {
    if file.extension()?.to_str()? != "csv" {
        return None;
    }
    file.file_stem()?.to_str()?.split('-').next()?.parse().ok()
}

fn files(dir: &Path) -> Vec<(u64, PathBuf)> {
    let mut out: Vec<(u64, PathBuf)> = std::fs::read_dir(dir)
        .map(|d| d.flatten().filter_map(|e| Some((day_of(&e.path())?, e.path()))).collect())
        .unwrap_or_default();
    out.sort();
    out
}

const APPS: &str = "-apps";

fn is_apps(file: &Path) -> bool {
    file.file_stem().and_then(|s| s.to_str()).is_some_and(|s| s.contains(APPS))
}

/// Calls `line` for every line below a file's first one, with where each column stands.
fn read_lines(path: &Path, mut line: impl FnMut(&str, &HashMap<&str, usize>)) {
    let Ok(bytes) = std::fs::read(path) else { return };
    let text = String::from_utf8_lossy(&bytes);
    let mut lines = text.lines();
    let Some(first) = lines.next() else { return };
    let cols: HashMap<&str, usize> = first.split(';').enumerate().map(|(i, c)| (c, i)).collect();
    lines.for_each(|l| line(l, &cols));
}

fn read_file(path: &Path, from: u64, to: u64, out: &mut BTreeMap<u64, Row>) {
    // a line cut off by a power failure does not parse and is left out
    read_lines(path, |l, cols| {
        if let Some(row) = Row::parse(l, cols).filter(|r| (from..=to).contains(&r.minute)) {
            out.insert(row.minute, row);
        }
    });
}

/// The file today's lines go to: the day's own, unless its columns (`head`) are another version's.
fn file_for(dir: &Path, day: u64, kind: &str, head: &str) -> PathBuf {
    for n in 1..100 {
        let path = dir.join(if n == 1 { format!("{day}{kind}.csv") } else { format!("{day}{kind}-{n}.csv") });
        match std::fs::read(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return path,
            Ok(b) if b.is_empty() || b.split(|&c| c == b'\n').next().is_some_and(|l| l == head.as_bytes()) => return path,
            _ => {}
        }
    }
    dir.join(format!("{day}{kind}.csv"))
}

/// Adds lines to a file that begins with `head`.
fn add_lines(path: &Path, head: &str, lines: impl Iterator<Item = String>) -> std::io::Result<()> {
    let mut text = String::new();
    lines.for_each(|l| {
        text.push_str(&l);
        text.push('\n');
    });
    if text.is_empty() {
        return Ok(());
    }
    let mut f = std::fs::OpenOptions::new().create(true).read(true).append(true).open(path)?;
    let len = f.metadata()?.len();
    if len == 0 {
        text.insert_str(0, &format!("{head}\n"));
    } else if !ends_with_newline(&mut f, len) {
        text.insert(0, '\n'); // the last line was cut off: only that one is lost
    }
    f.write_all(text.as_bytes())
}

/// Minutes kept in memory while it is not known whether they may be written.
const WAIT_MOST: usize = 60;

#[derive(Default)]
pub struct LongHistory {
    dir: Option<PathBuf>,
    /// Settings > General > Keep History. None: the page has not said yet (the app is just starting): the minutes wait
    /// in memory, nothing is written.
    on: Option<bool>,
    open: Option<Open>,
    waiting: Vec<Row>,
    /// Today's two files (see `file_for`: the minutes, their apps) and their day.
    file: Option<(u64, PathBuf, PathBuf)>,
}

impl LongHistory {
    pub fn new(data_dir: Option<&Path>) -> Self {
        Self { dir: data_dir.map(|d| d.join(FOLDER)), ..Default::default() }
    }

    /// Settings > General > Keep History. Off: nothing more is written, what is there stays until it is cleared.
    pub fn set_on(&mut self, on: bool) {
        if !on {
            self.flush(); // what was measured while it was on
            self.open = None;
            self.waiting.clear();
        }
        self.on = Some(on);
    }

    /// Whether the measurements are used at all (also while the setting is not known yet).
    pub fn wanted(&self) -> bool {
        self.on != Some(false) && self.dir.is_some()
    }

    pub fn push(&mut self, m: &Metrics) {
        if !self.wanted() || m.cpu_cores == 0 {
            return;
        }
        let minute = m.ts_ms / 60_000;
        if self.open.as_ref().is_some_and(|o| o.minute != minute) {
            self.close_minute();
            if self.waiting.len() >= WRITE_EVERY && self.on.is_some() {
                self.write();
            } else if self.waiting.len() > WAIT_MOST {
                self.waiting.remove(0);
            }
        }
        self.open.get_or_insert_with(|| Open { minute, ..Default::default() }).add(m);
    }

    fn close_minute(&mut self) {
        if let Some(row) = self.open.take().and_then(|o| o.row()) {
            self.waiting.push(row);
        }
    }

    /// Everything measured so far goes to disk (the page is about to read it, or the app quits). The minute still
    /// running is written too; its line is replaced by a later one of the same minute when read.
    pub fn flush(&mut self) {
        if self.on != Some(true) {
            return;
        }
        if let Some(row) = self.open.as_ref().and_then(|o| o.row()) {
            self.waiting.push(row);
        }
        self.write();
    }

    fn write(&mut self) {
        let Some(dir) = self.dir.clone() else { return };
        let rows = std::mem::take(&mut self.waiting);
        let mut from = 0;
        while from < rows.len() {
            let day = rows[from].minute / DAY_MIN;
            let to = rows[from..].iter().position(|r| r.minute / DAY_MIN != day).map_or(rows.len(), |n| from + n);
            // A disk that cannot be written to loses the minutes; it must not make them pile up in memory.
            let _ = self.append(&dir, day, &rows[from..to]);
            from = to;
        }
    }

    fn append(&mut self, dir: &Path, day: u64, rows: &[Row]) -> std::io::Result<()> {
        if self.file.as_ref().is_none_or(|f| f.0 != day) {
            std::fs::create_dir_all(dir)?;
            for (_, old) in files(dir).into_iter().filter(|(d, _)| d + KEEP_DAYS <= day) {
                let _ = std::fs::remove_file(old);
            }
            self.file = Some((day, file_for(dir, day, "", &header()), file_for(dir, day, APPS, &apps_header())));
        }
        let Some((_, path, apps)) = &self.file else { return Ok(()) };
        std::fs::create_dir_all(dir)?;
        // one of them that cannot be written must not cost the other its lines
        let minutes = add_lines(path, &header(), rows.iter().map(|r| r.line()));
        add_lines(apps, &apps_header(), rows.iter().filter_map(|r| apps_line(r.minute, &r.lists))).and(minutes)
    }

    /// Deletes everything recorded.
    pub fn clear(&mut self) {
        self.open = None;
        self.waiting.clear();
        self.file = None;
        if let Some(dir) = &self.dir {
            for (_, f) in files(dir) {
                let _ = std::fs::remove_file(f);
            }
        }
    }

    pub fn folder(&self) -> Option<PathBuf> {
        self.dir.clone()
    }
}

fn ends_with_newline(f: &mut std::fs::File, len: u64) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let mut last = [0u8; 1];
    f.seek(SeekFrom::Start(len - 1)).and_then(|_| f.read_exact(&mut last)).is_ok() && last[0] == b'\n'
}

// ---------------------------------------------------------------- the page's view of it

#[derive(Serialize, Default, Debug, PartialEq)]
pub struct Line {
    pub avg: Vec<Option<f64>>,
    pub max: Vec<Option<f64>>,
}

#[derive(Serialize, Debug, PartialEq, Clone)]
pub struct AppAt {
    pub name: String,
    pub value: f64,
}

/// The highest value of a measure in the range.
#[derive(Serialize, Debug, PartialEq)]
pub struct Peak {
    /// When (ms).
    pub t: u64,
    pub value: f64,
    /// Who used the most of it in that minute (CPU, memory, GPU).
    pub app: Option<String>,
}

#[derive(Serialize, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub struct View {
    /// Start of the first slot, length of a slot (ms); the slots follow each other without holes.
    pub start: u64,
    pub step: u64,
    /// Minutes recorded in each slot (0 = nothing: the PC was off or asleep, or PulseTray was not running).
    pub minutes: Vec<u16>,
    /// Per measure (`KEYS`); a measure nothing gave a value for in the range is left out.
    pub series: BTreeMap<&'static str, Line>,
    /// Who used the most CPU / memory / GPU, from each slot's busiest minute.
    pub tops: BTreeMap<&'static str, Vec<Option<AppAt>>>,
    pub peaks: BTreeMap<&'static str, Peak>,
    /// The oldest minute on disk (ms), also outside the range; None = nothing recorded yet.
    pub oldest: Option<u64>,
}

/// Range name → (minutes, minutes per slot).
pub fn range(name: &str) -> Option<(u64, u64)> {
    Some(match name {
        "6h" => (6 * 60, 1),
        "24h" => (DAY_MIN, 5),
        "7d" => (7 * DAY_MIN, 30),
        "30d" => (30 * DAY_MIN, 120),
        _ => return None,
    })
}

fn r2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// The last `minutes` before `now_ms`, `step` minutes per slot. `offset_min` = the local time zone's distance to UTC: the
/// slots begin at the local clock's round times.
pub fn view(dir: &Path, now_ms: u64, minutes: u64, step: u64, offset_min: i64) -> View {
    let step = step.max(1);
    let now = now_ms / 60_000;
    let local = |m: u64| (m as i64 + offset_min).max(0) as u64;
    let last_slot = local(now) / step;
    let count = (minutes / step).max(1);
    let first_slot = (last_slot + 1).saturating_sub(count);
    let start = (first_slot * step).saturating_add_signed(-offset_min);
    let all: Vec<(u64, PathBuf)> = files(dir).into_iter().filter(|f| !is_apps(&f.1)).collect();
    let mut rows = BTreeMap::new();
    for (day, path) in &all {
        if *day >= start / DAY_MIN && *day <= now / DAY_MIN {
            read_file(path, start, now, &mut rows);
        }
    }
    let count = count as usize;
    let slot = |m: u64| ((m - start) / step) as usize;
    let mut out = View { start: start * 60_000, step: step * 60_000, minutes: vec![0; count], ..Default::default() };
    out.oldest = all.iter().find_map(|(_, path)| {
        let mut r = BTreeMap::new();
        read_file(path, 0, u64::MAX, &mut r);
        r.keys().next().map(|m| m * 60_000)
    });
    for r in rows.values() {
        let s = slot(r.minute);
        if s < count {
            out.minutes[s] = out.minutes[s].saturating_add(1);
        }
    }
    for (i, key) in KEYS.into_iter().enumerate() {
        let mut slots: Vec<Sum> = (0..count).map(|_| Sum::default()).collect();
        let mut max: Vec<Option<f64>> = vec![None; count];
        let mut peak: Option<Peak> = None;
        for r in rows.values() {
            let (Some(p), s) = (r.values[i], slot(r.minute)) else { continue };
            if s >= count {
                continue;
            }
            slots[s].add(Some(p.avg));
            max[s] = Some(max[s].map_or(p.max, |m| m.max(p.max)));
            if peak.as_ref().is_none_or(|k| p.max > k.value) {
                let app = TOPS.iter().position(|t| *t == key).and_then(|t| r.tops[t].as_ref()).map(|(n, _)| n.clone());
                peak = Some(Peak { t: r.minute * 60_000, value: r2(p.max), app });
            }
        }
        if let Some(p) = peak {
            out.series.insert(
                key,
                Line { avg: slots.iter().map(|s| s.pair().map(|p| r2(p.avg))).collect(), max: max.into_iter().map(|m| m.map(r2)).collect() },
            );
            out.peaks.insert(key, p);
        }
    }
    for (t, key) in TOPS.into_iter().enumerate() {
        let measure = KEYS.iter().position(|k| *k == key).unwrap_or(0);
        let mut best: Vec<Option<(f64, AppAt)>> = vec![None; count];
        for r in rows.values() {
            let (Some((name, value)), Some(p), s) = (&r.tops[t], r.values[measure], slot(r.minute)) else { continue };
            if s < count && best[s].as_ref().is_none_or(|b| p.avg > b.0) {
                best[s] = Some((p.avg, AppAt { name: name.clone(), value: r2(*value) }));
            }
        }
        if best.iter().any(|b| b.is_some()) {
            out.tops.insert(key, best.into_iter().map(|b| b.map(|b| b.1)).collect());
        }
    }
    out
}

/// One app in the list of a moment.
#[derive(Serialize, Debug, PartialEq, Clone)]
pub struct Share {
    pub name: String,
    /// Over all recorded minutes of the moment (a minute it was not among the first ones counts as nothing).
    pub avg: f64,
    /// Its busiest minute, and when that was (ms).
    pub max: f64,
    pub at: u64,
    /// The app's processes right now, for its icon; empty when it does not run any more.
    pub pids: Vec<u32>,
}

#[derive(Serialize, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Moment {
    /// Minutes recorded in it.
    pub minutes: u32,
    /// Per list (`LISTS`) the apps that used the most, the busiest first; an empty list is left out.
    pub lists: BTreeMap<&'static str, Vec<Share>>,
    /// Some of its minutes are from before the lists were kept: of them only the first app is known.
    pub first_only: bool,
}

/// Longest moment asked for: a slot of the 30 days is two hours.
const LONGEST: u64 = DAY_MIN;

/// Who used the PC from `from_ms` up to (not including) `to_ms`.
pub fn moment(dir: &Path, from_ms: u64, to_ms: u64) -> Moment {
    let from = from_ms / 60_000;
    let to = to_ms.div_ceil(60_000).clamp(from + 1, from + LONGEST) - 1;
    let mut rows = BTreeMap::new();
    let mut lists: BTreeMap<u64, Lists> = BTreeMap::new();
    for (day, path) in files(dir) {
        if day < from / DAY_MIN || day > to / DAY_MIN {
            continue;
        }
        if is_apps(&path) {
            read_lines(&path, |l, cols| {
                if let Some((minute, l)) = parse_apps(l, cols).filter(|r| (from..=to).contains(&r.0)) {
                    lists.insert(minute, l);
                }
            });
        } else {
            read_file(&path, from, to, &mut rows);
        }
    }
    let mut out = Moment { minutes: rows.len() as u32, ..Default::default() };
    for (i, key) in LISTS.into_iter().enumerate() {
        let measure = KEYS.iter().position(|k| *k == key);
        // name → (sum, busiest minute's value, that minute)
        let mut apps: HashMap<&str, (f64, f64, u64)> = HashMap::new();
        let mut n = 0u32;
        for r in rows.values() {
            // a minute without a value of the measure (a GPU that was not read) is no minute of nobody
            if measure.is_some_and(|m| r.values[m].is_none()) {
                continue;
            }
            let list = match (lists.get(&r.minute), r.tops.get(i)) {
                (Some(l), _) => &l[i][..],
                (None, Some(first)) => {
                    out.first_only |= first.is_some();
                    first.as_slice()
                }
                // the disk had no "first app" before
                (None, None) => continue,
            };
            n += 1;
            for (name, v) in list {
                let a = apps.entry(name.as_str()).or_insert((0.0, f64::MIN, 0));
                a.0 += v;
                if *v > a.1 {
                    (a.1, a.2) = (*v, r.minute * 60_000);
                }
            }
        }
        let mut all: Vec<Share> = apps
            .into_iter()
            .map(|(name, (sum, max, at))| Share { name: name.to_string(), avg: r2(sum / n.max(1) as f64), max: r2(max), at, pids: Vec::new() })
            .collect();
        all.sort_by(|a, b| b.avg.total_cmp(&a.avg).then(b.max.total_cmp(&a.max)).then(a.name.cmp(&b.name)));
        all.truncate(KEPT);
        if !all.is_empty() {
            out.lists.insert(key, all);
        }
    }
    out
}

/// Fills in which of the apps run right now (`running` = pid and name of every process).
pub fn mark_running(m: &mut Moment, running: &[(u32, String)]) {
    for app in m.lists.values_mut().flatten() {
        app.pids = running.iter().filter(|p| p.1.eq_ignore_ascii_case(&app.name)).map(|p| p.0).take(4).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::GpuNow;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pt_longhist_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    /// The minutes' files, without those of the apps.
    fn days(folder: &Path) -> Vec<(u64, PathBuf)> {
        files(folder).into_iter().filter(|f| !is_apps(&f.1)).collect()
    }

    fn app(name: &str, cpu: f32, mem: u64) -> ProcInfo {
        ProcInfo { name: name.into(), cpu, mem, ..Default::default() }
    }

    fn kept(d: &Path) -> LongHistory {
        let mut h = LongHistory::new(Some(d));
        h.set_on(true);
        h
    }

    /// Minute `min` + `sec` seconds, with a CPU load and the busiest app.
    fn sample(min: u64, sec: u64, cpu: f32, top: &str) -> Metrics {
        Metrics {
            ts_ms: (min * 60 + sec) * 1000,
            cpu_cores: 8,
            cpu_usage: cpu,
            mem_total: 100,
            mem_used: 40,
            net_down: 1000.0 * cpu as f64,
            procs_sampled: true,
            top_cpu: vec![app(top, cpu, 1), app("other;x.exe", 0.1, 1)],
            top_mem: vec![app("big.exe", 0.0, 5 << 30)],
            ..Default::default()
        }
    }

    const DAY0: u64 = 20_000 * DAY_MIN;

    #[test]
    fn a_minute_keeps_its_average_its_peak_and_who_it_was() {
        let d = dir("minute");
        let mut h = kept(&d);
        h.push(&sample(DAY0, 0, 10.0, "a.exe"));
        h.push(&sample(DAY0, 20, 30.0, "b.exe"));
        h.push(&sample(DAY0, 40, 80.0, "b.exe"));
        h.push(&sample(DAY0 + 1, 0, 5.0, "a.exe"));
        h.flush();
        let v = view(&d.join(FOLDER), (DAY0 + 1) * 60_000 + 30_000, 6 * 60, 1, 0);
        assert_eq!((v.minutes.len(), v.step), (360, 60_000));
        assert_eq!(&v.minutes[357..], [0, 1, 1]);
        let cpu = &v.series["cpu"];
        assert_eq!((cpu.avg[358], cpu.max[358]), (Some(40.0), Some(80.0)));
        assert_eq!((cpu.avg[357], cpu.max[357]), (None, None), "nothing recorded: no value, not 0");
        assert_eq!(v.series["down"].avg[358], Some(40_000.0));
        assert_eq!(v.tops["cpu"][358].as_ref().unwrap().name, "b.exe");
        assert_eq!(v.tops["ram"][358], Some(AppAt { name: "big.exe".into(), value: (5u64 << 30) as f64 }));
        assert_eq!(v.peaks["cpu"], Peak { t: DAY0 * 60_000, value: 80.0, app: Some("b.exe".into()) });
        assert!(!v.series.contains_key("gpu") && !v.series.contains_key("battery"), "what this PC does not have is left out");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn it_survives_a_restart_and_goes_on_in_the_same_file() {
        let d = dir("restart");
        let mut h = kept(&d);
        h.push(&sample(DAY0 + 10, 0, 20.0, "a.exe"));
        h.flush(); // quits in the middle of the minute
        let mut h = kept(&d);
        h.push(&sample(DAY0 + 12, 0, 60.0, "c.exe"));
        h.flush();
        let folder = d.join(FOLDER);
        assert_eq!((days(&folder).len(), files(&folder).len()), (1, 2), "a day is one file, and one of its apps");
        let v = view(&folder, (DAY0 + 12) * 60_000, 6 * 60, 1, 0);
        assert_eq!(&v.minutes[356..], [0, 1, 0, 1]);
        assert_eq!(v.oldest, Some((DAY0 + 10) * 60_000));
        // The page was open during a minute: its half line and its full one are one minute.
        h.push(&sample(DAY0 + 12, 30, 100.0, "c.exe"));
        h.push(&sample(DAY0 + 13, 0, 1.0, "c.exe"));
        h.flush();
        let v = view(&folder, (DAY0 + 13) * 60_000, 6 * 60, 1, 0);
        assert_eq!(&v.minutes[355..], [0, 1, 0, 1, 1]);
        assert_eq!(v.series["cpu"].avg[358], Some(80.0));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_line_cut_off_by_a_power_failure_costs_only_that_minute() {
        let d = dir("cut");
        let mut h = kept(&d);
        h.push(&sample(DAY0, 0, 20.0, "a.exe"));
        h.flush();
        let path = days(&d.join(FOLDER))[0].1.clone();
        let mut f = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(b"288").unwrap();
        drop(f);
        let mut h = kept(&d);
        h.push(&sample(DAY0 + 2, 0, 50.0, "a.exe"));
        h.flush();
        let v = view(&d.join(FOLDER), (DAY0 + 2) * 60_000, 6 * 60, 1, 0);
        assert_eq!(&v.minutes[357..], [1, 0, 1]);
        // bytes that are no text at all do not stop the rest either
        std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(&[0, 0xff, 0xfe, b'\n']).unwrap();
        assert_eq!(view(&d.join(FOLDER), (DAY0 + 2) * 60_000, 6 * 60, 1, 0).minutes, v.minutes);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn old_days_go_and_other_columns_get_their_own_file() {
        let d = dir("days");
        let folder = d.join(FOLDER);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("19000.csv"), "minute;cpu.avg\n27360000;5\n").unwrap();
        std::fs::write(folder.join("20000.csv"), format!("minute;new.avg;cpu.avg\n{DAY0};7;33\n")).unwrap();
        std::fs::write(folder.join("notes.txt"), "mine").unwrap();
        let mut h = kept(&d);
        h.push(&sample(DAY0 + 1, 0, 20.0, "a.exe"));
        h.flush();
        let names: Vec<String> = files(&folder).iter().map(|f| f.1.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["20000-2.csv", "20000-apps.csv", "20000.csv"], "the old day is gone, the other version's file untouched");
        assert!(folder.join("notes.txt").exists());
        let v = view(&folder, (DAY0 + 1) * 60_000, 6 * 60, 1, 0);
        assert_eq!(&v.series["cpu"].avg[358..], [Some(33.0), Some(20.0)], "both are read, by column name");
        h.clear();
        assert!(files(&folder).is_empty() && folder.join("notes.txt").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn slots_start_at_the_local_clocks_round_times_and_cross_midnight() {
        let d = dir("slots");
        let mut h = kept(&d);
        for m in 0..40 {
            h.push(&sample(DAY0 - 20 + m, 0, if m == 5 { 90.0 } else { 10.0 }, if m == 5 { "peak.exe" } else { "a.exe" }));
        }
        h.flush();
        let folder = d.join(FOLDER);
        assert_eq!(days(&folder).len(), 2, "one file per day");
        let (minutes, step) = range("7d").unwrap();
        let v = view(&folder, (DAY0 + 19) * 60_000, minutes, step, 180);
        assert_eq!((v.minutes.len(), v.step), (336, 30 * 60_000));
        assert_eq!((v.start / 60_000 + 180) % 30, 0);
        assert_eq!(&v.minutes[334..], [20, 20]);
        assert_eq!(v.series["cpu"].avg[334], Some(14.0));
        assert_eq!(v.series["cpu"].max[334], Some(90.0));
        assert_eq!(v.tops["cpu"][334].as_ref().unwrap().name, "peak.exe", "the slot's busiest minute names the app");
        for r in ["6h", "24h", "7d", "30d"] {
            let (m, s) = range(r).unwrap();
            assert!((280..=360).contains(&(m / s)), "{r}: {} points", m / s);
        }
        assert_eq!(range("1y"), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn switched_off_it_writes_nothing() {
        let d = dir("off");
        let mut h = kept(&d);
        h.set_on(false);
        h.push(&sample(DAY0, 0, 20.0, "a.exe"));
        h.flush();
        assert!(!d.exists());
        assert_eq!(view(&d.join(FOLDER), DAY0 * 60_000, 60, 1, 0).oldest, None);
        let mut none = LongHistory::new(None);
        none.push(&sample(DAY0, 0, 20.0, "a.exe"));
        none.flush();
    }

    /// A minute with these apps: (name, cpu %, disk bytes per second).
    fn with_apps(min: u64, sec: u64, apps: &[(&str, f32, f64)]) -> Metrics {
        let mut m = sample(min, sec, 50.0, "x");
        m.top_cpu = apps.iter().map(|a| app(a.0, a.1, 0)).collect();
        m.top_disk = apps.iter().map(|a| ProcInfo { name: a.0.into(), disk: a.2, ..Default::default() }).collect();
        m
    }

    fn names(m: &Moment, list: &str) -> Vec<String> {
        m.lists.get(list).map(|l| l.iter().map(|a| format!("{} {}", a.name, a.avg)).collect()).unwrap_or_default()
    }

    #[test]
    fn a_moment_lists_its_first_apps_with_their_average_and_their_busiest_minute() {
        let d = dir("moment");
        let mut h = kept(&d);
        // the second reading of the minute counts as much as the first; the sixth app is not kept, nor who did nothing
        h.push(&with_apps(DAY0, 0, &[("a.exe", 40.0, 0.0), ("b;|x.exe", 20.0, 5e6), ("c", 5.0, 0.0), ("d", 4.0, 0.0), ("e", 3.0, 0.0), ("f", 2.0, 100.0)]));
        h.push(&with_apps(DAY0, 30, &[("a.exe", 20.0, 0.0), ("b;|x.exe", 20.0, 5e6), ("idle", 0.05, 0.0)]));
        h.push(&with_apps(DAY0 + 1, 0, &[("b;|x.exe", 70.0, 0.0)]));
        h.push(&with_apps(DAY0 + 2, 0, &[("late.exe", 90.0, 0.0)]));
        h.flush();
        let folder = d.join(FOLDER);
        let one = moment(&folder, DAY0 * 60_000, (DAY0 + 1) * 60_000);
        assert_eq!((one.minutes, one.first_only), (1, false));
        assert_eq!(names(&one, "cpu"), ["a.exe 30", "b__x.exe 20", "c 2.5", "d 2", "e 1.5"]);
        assert_eq!(names(&one, "disk"), ["b__x.exe 5000000"], "100 bytes per second are nobody's load");
        assert_eq!(names(&one, "ram"), [format!("big.exe {}", 5u64 << 30)]);
        assert!(!one.lists.contains_key("gpu"), "this PC measured none");
        // two minutes: the average over both, and when each app was at its highest
        let two = moment(&folder, DAY0 * 60_000, (DAY0 + 2) * 60_000);
        assert_eq!(names(&two, "cpu")[..2], ["b__x.exe 45", "a.exe 15"]);
        assert_eq!((two.lists["cpu"][0].max, two.lists["cpu"][0].at), (70.0, (DAY0 + 1) * 60_000));
        assert_eq!((two.lists["cpu"][1].max, two.lists["cpu"][1].at), (30.0, DAY0 * 60_000));
        // the charts still name the first app, and nothing is there before the recording began
        assert_eq!(view(&folder, (DAY0 + 2) * 60_000, 6 * 60, 1, 0).tops["cpu"][357].as_ref().unwrap().name, "a.exe");
        let before = moment(&folder, (DAY0 - 5) * 60_000, DAY0 * 60_000);
        assert_eq!((before.minutes, before.lists.len()), (0, 0));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_moment_from_before_the_lists_still_names_the_first_app() {
        let d = dir("moment_old");
        let folder = d.join(FOLDER);
        std::fs::create_dir_all(&folder).unwrap();
        let old = Row { minute: DAY0, tops: [Some(("game.exe".into(), 60.0)), Some(("big.exe".into(), 7.0)), None], values: [Some(Pair { avg: 70.0, max: 90.0 }); N], lists: Lists::default() };
        std::fs::write(folder.join("20000.csv"), format!("{}\n{}\n", header(), old.line())).unwrap();
        let m = moment(&folder, DAY0 * 60_000, (DAY0 + 1) * 60_000);
        assert!(m.first_only);
        assert_eq!((names(&m, "cpu"), names(&m, "disk").len(), names(&m, "gpu").len()), (vec!["game.exe 60".to_string()], 0, 0));
        // the day of the update: one minute of each kind
        let mut h = kept(&d);
        h.push(&with_apps(DAY0 + 1, 0, &[("game.exe", 20.0, 2e6), ("b.exe", 10.0, 0.0)]));
        h.flush();
        assert_eq!(days(&folder).len(), 1, "the minutes go on in the same file");
        let m = moment(&folder, DAY0 * 60_000, (DAY0 + 2) * 60_000);
        assert!(m.first_only);
        assert_eq!(names(&m, "cpu"), ["game.exe 40", "b.exe 5"]);
        assert_eq!(names(&m, "disk"), ["game.exe 2000000"], "the old minute says nothing about the disk: it is not counted");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_apps_file_is_no_minute_for_an_older_version_and_goes_with_its_day() {
        let d = dir("apps_file");
        let folder = d.join(FOLDER);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("19000-apps.csv"), "at;cpu\n27360000;a|1\n").unwrap();
        let mut h = kept(&d);
        h.push(&sample(DAY0, 0, 20.0, "a.exe"));
        h.flush();
        let apps = folder.join("20000-apps.csv");
        assert!(!folder.join("19000-apps.csv").exists() && apps.exists());
        // what 1.2 did with every file of a day (it did not know the second kind)
        let mut rows = BTreeMap::new();
        read_file(&apps, 0, u64::MAX, &mut rows);
        assert!(rows.is_empty(), "no minute without values");
        // a cut-off line and one that is no text cost only themselves
        std::fs::OpenOptions::new().append(true).open(&apps).unwrap().write_all(b"28800001;a.exe|1").unwrap();
        let mut h = kept(&d);
        h.push(&sample(DAY0 + 2, 0, 30.0, "b.exe"));
        h.flush();
        let text = std::fs::read_to_string(&apps).unwrap();
        assert_eq!(text.lines().count(), 4, "{text}");
        assert_eq!(names(&moment(&folder, (DAY0 + 2) * 60_000, (DAY0 + 3) * 60_000), "cpu"), ["b.exe 30", "other_x.exe 0.1"]);
        h.clear();
        assert!(files(&folder).is_empty(), "clearing the history takes the apps with it");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_strange_question_about_a_moment_is_harmless() {
        let d = dir("moment_odd");
        for (from, to) in [(0, 0), (u64::MAX, 0), (u64::MAX, u64::MAX), (5, 1), (0, u64::MAX)] {
            assert_eq!(moment(&d, from, to).minutes, 0);
        }
        let mut m = Moment::default();
        m.lists.insert("cpu", vec![Share { name: "Chrome.exe".into(), avg: 1.0, max: 1.0, at: 0, pids: vec![] }]);
        mark_running(&mut m, &[(7, "chrome.exe".into()), (8, "x.exe".into()), (9, "CHROME.EXE".into())]);
        assert_eq!(m.lists["cpu"][0].pids, [7, 9]);
    }

    #[test]
    fn an_old_gpu_reading_is_not_counted_again() {
        let mut m = Metrics { gpus: vec![GpuNow { usage: 90.0, ..Default::default() }], ..Default::default() };
        assert_eq!(values(&m)[2], None);
        m.gpus_fresh = true;
        assert_eq!(values(&m)[2], Some(90.0));
    }

    #[test]
    fn nothing_is_written_before_the_setting_is_known_nor_while_it_is_off() {
        let d = dir("unknown");
        let written = |d: &Path| files(&d.join(FOLDER)).len();
        let mut h = LongHistory::new(Some(&d));
        for min in 0..20 {
            h.push(&sample(DAY0 + min, 0, 10.0, "secret.exe"));
        }
        h.flush();
        assert_eq!(written(&d), 0, "still starting: only kept in memory");
        h.set_on(false);
        h.push(&sample(DAY0 + 21, 0, 10.0, "secret.exe"));
        h.flush();
        h.set_on(true);
        h.flush();
        assert_eq!(written(&d), 0, "it was off: the minutes from before are gone");
        assert!(h.wanted());

        let mut h = LongHistory::new(Some(&d));
        for min in 0..200 {
            h.push(&sample(DAY0 + min, 0, 10.0, "a.exe"));
        }
        assert!(h.waiting.len() <= WAIT_MOST + 1);
        h.set_on(true);
        h.flush();
        let v = view(&d.join(FOLDER), (DAY0 + 199) * 60_000 + 30_000, 6 * 60, 1, 0);
        assert!(v.minutes.iter().filter(|&&n| n > 0).count() >= WAIT_MOST, "it was on: the last hour is not lost");
        h.set_on(false);
        let size = |d: &Path| files(&d.join(FOLDER)).iter().map(|f| std::fs::metadata(&f.1).unwrap().len()).sum::<u64>();
        let before = size(&d);
        h.flush();
        h.flush();
        assert_eq!(size(&d), before, "off: opening the page writes nothing");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn several_gpus_count_as_the_busiest_the_hottest_and_their_power_together() {
        let gpu = |usage: f32, temp: Option<f32>, power: Option<f32>| {
            let mut g = GpuNow { usage, ..Default::default() };
            (g.sensors.temp_c, g.sensors.power_w) = (temp, power);
            g
        };
        let m = Metrics { gpus: vec![gpu(12.0, Some(71.0), Some(30.0)), gpu(88.0, None, Some(200.0))], gpus_fresh: true, ..Default::default() };
        let v = values(&m);
        let at = |k: &str| v[KEYS.iter().position(|x| *x == k).unwrap()];
        assert_eq!((at("gpu"), at("gpuTemp"), at("gpuPower"), at("vram")), (Some(88.0), Some(71.0), Some(230.0), None));
    }

    #[test]
    #[ignore = "timing: run with --release --ignored --nocapture"]
    fn a_full_month_reads_quickly() {
        let d = dir("month");
        let mut h = kept(&d);
        for m in 0..30 * DAY_MIN {
            h.push(&sample(DAY0 + m, 0, (m % 100) as f32, "chrome.exe"));
        }
        h.flush();
        let folder = d.join(FOLDER);
        let bytes: u64 = files(&folder).iter().map(|f| f.1.metadata().unwrap().len()).sum();
        for r in ["6h", "24h", "7d", "30d"] {
            let (m, s) = range(r).unwrap();
            let t = std::time::Instant::now();
            let v = view(&folder, (DAY0 + 30 * DAY_MIN - 1) * 60_000, m, s, 180);
            println!("{r}: {:.0} ms, {} slots", t.elapsed().as_secs_f64() * 1e3, v.minutes.len());
        }
        let t = std::time::Instant::now();
        let m = moment(&folder, (DAY0 + 20 * DAY_MIN) * 60_000, (DAY0 + 20 * DAY_MIN + 120) * 60_000);
        println!("two hours' apps: {:.0} ms, {} minutes", t.elapsed().as_secs_f64() * 1e3, m.minutes);
        println!("30 days = {} KB", bytes >> 10);
        let _ = std::fs::remove_dir_all(&d);
    }
}

//! Data usage (the Network tile's history page): how much each day and each app moved over the network, from the
//! records Windows keeps itself (Settings > Network & internet > Data usage). Windows keeps them per network (the
//! Ethernet, each Wi-Fi network) whether PulseTray runs or not, for 60 days and more; every network counts here.
//! The per-app numbers are Windows' own attribution: traffic it could not tie to an app (a virtual machine's, most
//! often) is listed as such instead of being spread over the apps. Nothing is estimated; read only on request.

use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Mutex;

/// How many days the daily chart covers (today included): a calendar month fits in it on any day of the month.
pub const DAYS: u32 = 31;
/// How many apps are named; the rest is summed up.
const APPS: usize = 20;
/// One day in WinRT / FILETIME units (100 ns).
const DAY_TICKS: i64 = 864_000_000_000;

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Day {
    /// Local date, "YYYY-MM-DD".
    pub date: String,
    pub rx: u64,
    pub tx: u64,
    /// "own" (PulseTray counted it), "windows" (from Windows' records, before PulseTray counted), "" (no record).
    pub src: &'static str,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// A program (an exe).
    App,
    /// A Microsoft Store app (named by its package).
    Store,
    /// Windows itself (file sharing, network control messages).
    System,
    /// Traffic Windows could not tie to an app (virtual machines such as WSL or Hyper-V, mostly).
    Unattributed,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AppUse {
    /// The exe name (without ".exe"), the Store app's name, or the part of Windows ("" for all of it / none).
    pub name: String,
    pub kind: Kind,
    /// What Windows calls it (the exe's device path, the package's family name), for the tooltip.
    pub id: String,
    /// The exe on disk, when it can be found (for the icon).
    pub path: Option<String>,
    /// `data:image/png;base64,...`
    pub icon: Option<String>,
    pub rx: u64,
    pub tx: u64,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AppsUsage {
    /// "hour", "today", "week" or "month" (the last 30 days): the period the list covers.
    pub range: String,
    /// The apps of that period, most data first.
    pub apps: Vec<AppUse>,
    /// What the apps after the first `APPS` moved together, and how many they are.
    pub rest_rx: u64,
    pub rest_tx: u64,
    pub rest_count: u32,
    /// How many networks were read.
    pub networks: u32,
}

/// What an attribution id names: its kind, the key apps are grouped by, and the name shown.
fn classify(id: &str) -> (Kind, String, String) {
    if id.is_empty() {
        return (Kind::Unattributed, String::new(), String::new());
    }
    if id.contains('\\') && !id.to_ascii_lowercase().starts_with("system\\") {
        // a program: "\device\harddiskvolume3\program files\...\chrome.exe" (Windows writes it in lower case)
        let file = id.rsplit('\\').next().unwrap_or(id);
        let name = file.strip_suffix(".exe").or_else(|| file.strip_suffix(".EXE")).unwrap_or(file);
        return (Kind::App, file.to_ascii_lowercase(), name.to_string());
    }
    if id.eq_ignore_ascii_case("system") || id.to_ascii_lowercase().starts_with("system\\") {
        let part = id.split_once('\\').map(|(_, p)| p).unwrap_or("");
        return (Kind::System, id.to_ascii_lowercase(), part.to_string());
    }
    (Kind::Store, id.to_ascii_lowercase(), store_name(id))
}

/// A readable name from a package family name: "Microsoft.YourPhone_8wekyb3d8bbwe" -> "Your Phone",
/// "9426MICRO-STARINTERNATION.MSICenter_kzh8wxbdkxb8p" -> "MSI Center".
fn store_name(family: &str) -> String {
    let package = family.split('_').next().unwrap_or(family);
    let last = package.rsplit('.').next().unwrap_or(package);
    let chars: Vec<char> = last.chars().collect();
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if i > 0 && c.is_uppercase() {
            let prev = chars[i - 1];
            let next_lower = chars.get(i + 1).is_some_and(|n| n.is_lowercase());
            // "YourPhone" -> "Your Phone"; "MSICenter" -> "MSI Center"
            if prev.is_lowercase() || (prev.is_uppercase() && next_lower) {
                out.push(' ');
            }
        }
        out.push(c);
    }
    if out.is_empty() { family.to_string() } else { out }
}

/// Rows of (attribution id, received, sent), from every network, as apps: grouped by exe name (one program can
/// run from several folders, like an updater from a new temp folder each time), most data first. The path kept for
/// a group is the one that moved the most.
fn group(rows: &[(String, u64, u64)]) -> Vec<AppUse> {
    let mut by: HashMap<(Kind, String), (AppUse, HashMap<String, u64>)> = HashMap::new();
    for (id, rx, tx) in rows {
        let (kind, key, name) = classify(id);
        let e = by.entry((kind, key)).or_insert_with(|| {
            (AppUse { name, kind, id: id.clone(), path: None, icon: None, rx: 0, tx: 0 }, HashMap::new())
        });
        e.0.rx = e.0.rx.saturating_add(*rx);
        e.0.tx = e.0.tx.saturating_add(*tx);
        let per_id = e.1.entry(id.clone()).or_default();
        *per_id = per_id.saturating_add(rx.saturating_add(*tx));
    }
    let mut apps: Vec<AppUse> = by
        .into_values()
        .filter(|(a, _)| a.rx.saturating_add(a.tx) > 0)
        .map(|(mut a, ids)| {
            if let Some((id, _)) = ids.into_iter().max_by(|x, y| x.1.cmp(&y.1).then_with(|| y.0.cmp(&x.0))) {
                a.id = id;
            }
            a
        })
        .collect();
    apps.sort_by(|a, b| (b.rx.saturating_add(b.tx)).cmp(&a.rx.saturating_add(a.tx)).then_with(|| a.name.cmp(&b.name)));
    apps
}

/// "\device\harddiskvolume3\x\y.exe" -> "C:\x\y.exe", given the drives' device names (case is ignored).
fn dos_path(nt: &str, drives: &[(String, String)]) -> Option<String> {
    let lower = nt.to_ascii_lowercase();
    drives.iter().find_map(|(letter, device)| {
        let dev = device.to_ascii_lowercase();
        let rest = lower.strip_prefix(&dev)?;
        rest.starts_with('\\').then(|| format!("{letter}{}", &nt[dev.len()..]))
    })
}

/// The reads a fill-in makes over the local midnights `m` (oldest first; the days between them): runs of days
/// that are 24 hours long go into one read of Windows' per-day buckets (which are 24 hours each); a day of a clock
/// change (23 or 25 hours) is read alone, from midnight to midnight, so no bucket straddles two days. Index ranges
/// into the days.
fn runs(m: &[i64]) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for i in 0..m.len().saturating_sub(1) {
        let whole = m[i + 1] - m[i] == DAY_TICKS;
        match out.last_mut() {
            Some((a, b)) if whole && *b == i && m[*a + 1] - m[*a] == DAY_TICKS => *b = i + 1,
            _ => out.push((i, i + 1)),
        }
    }
    out
}

/// `n` days' buckets from one read, oldest first: Windows gives one per day; should the count ever differ, the
/// newest bucket is the last day.
fn lay(n: usize, buckets: &[(u64, u64)]) -> Vec<(u64, u64)> {
    let skip = buckets.len().saturating_sub(n);
    let pad = n.saturating_sub(buckets.len());
    std::iter::repeat_n((0, 0), pad).chain(buckets[skip..].iter().copied()).collect()
}

/// What one fill-in read, put together: `reads` holds each network's days (`span`, oldest first; None where that
/// read failed). Gives each day's sum (None when a read of that day failed: it is read again next time), each
/// network's last day with data, and how far `through` may move: the day before the first one not read whole
/// (None: not at all).
#[allow(clippy::type_complexity)]
fn combine(span: &[String], reads: &[(String, Vec<Option<(u64, u64)>>)]) -> (Vec<Option<(u64, u64)>>, Vec<(String, String)>, Option<String>) {
    let mut sum: Vec<Option<(u64, u64)>> = vec![Some((0, 0)); span.len()];
    let mut seen = Vec::new();
    for (name, days) in reads {
        for (slot, day) in sum.iter_mut().zip(days.iter().chain(std::iter::repeat(&None))) {
            *slot = match (*slot, day) {
                (Some((r, t)), Some((dr, dt))) => Some((r.saturating_add(*dr), t.saturating_add(*dt))),
                _ => None,
            };
        }
        if let Some(i) = days.iter().rposition(|d| d.is_some_and(|(r, t)| r.saturating_add(t) > 0)) {
            seen.push((name.clone(), span[i].clone()));
        }
    }
    let through = match sum.iter().position(Option::is_none) {
        None => span.last().cloned(),
        Some(0) => None,
        Some(k) => Some(span[k - 1].clone()),
    };
    (sum, seen, through)
}

/// The start of a range (WinRT time), given the local midnights of the last days (newest last) and now.
fn range_start(range: &str, midnights: &[i64], now: i64) -> i64 {
    let back = |days: usize| midnights.get(midnights.len().saturating_sub(days)).copied().unwrap_or(now);
    match range {
        "hour" => now - DAY_TICKS / 24,
        "week" => back(7),
        "month" => back(30),
        _ => back(1), // today
    }
}

/// The profiles (networks) Windows keeps records for, by name.
#[cfg(windows)]
fn profiles() -> Result<Vec<(String, windows::Networking::Connectivity::ConnectionProfile)>, String> {
    use windows::Networking::Connectivity::NetworkInformation;
    let list = NetworkInformation::GetConnectionProfiles().map_err(|e| e.message())?;
    Ok((0..list.Size().unwrap_or(0))
        .filter_map(|i| list.GetAt(i).ok())
        .map(|p| (p.ProfileName().map(|n| n.to_string_lossy()).unwrap_or_default(), p))
        .collect())
}

/// What is known of the networks (`NETWORKS_FILE`): the last day each moved data, read from Windows' records up
/// to and including `through`. Reading the records costs about 80 ms per day per network (the 30-day app list over
/// a dozen remembered Wi-Fi networks would take half a minute), so the 30-day list reads only the networks that
/// moved data in that time; the days since `through` are read once, a day or so at a time.
const NETWORKS_FILE: &str = "data_networks.json";
static NETWORKS_LOCK: Mutex<()> = Mutex::new(());
static FILL: Mutex<()> = Mutex::new(());

#[derive(Serialize, serde::Deserialize, Default, Debug, Clone, PartialEq)]
struct Networks {
    /// "YYYY-MM-DD": the days up to this one were read ("" = never).
    #[serde(default)]
    through: String,
    /// Network name -> the last day it moved data.
    #[serde(default)]
    last: BTreeMap<String, String>,
}

fn load_networks(dir: &Path) -> Networks {
    crate::usage::read_json(&dir.join(NETWORKS_FILE)).unwrap_or_default()
}

/// Notes that these networks moved data on these days (a later day wins), and how far the days were read.
fn note_networks(dir: &Path, seen: &[(String, String)], through: Option<&str>) {
    let _g = NETWORKS_LOCK.lock().unwrap();
    // a file that cannot be read is left alone (a damaged one is kept aside as .bad)
    let Some(mut n) = crate::usage::read_json::<Networks>(&dir.join(NETWORKS_FILE)) else { return };
    let before = n.clone();
    for (name, date) in seen {
        let e = n.last.entry(name.clone()).or_default();
        if date > e {
            *e = date.clone();
        }
    }
    if let Some(t) = through.filter(|t| *t > n.through.as_str()) {
        n.through = t.to_string();
    }
    if n != before {
        let _ = std::fs::create_dir_all(dir);
        if let Ok(s) = serde_json::to_string(&n) {
            let _ = crate::usage::write_atomic(&dir.join(NETWORKS_FILE), s.as_bytes());
        }
    }
}

/// Which networks a 30-day read needs: those that moved data since `since` ("YYYY-MM-DD"; known up to the last
/// fill-in) and those that moved data today. Before the first fill-in, all of them.
fn networks_for(all: &[String], noted: &Networks, since: &str, today_active: &[String]) -> Vec<String> {
    if noted.through.is_empty() {
        return all.to_vec();
    }
    all.iter()
        .filter(|n| today_active.contains(n) || noted.last.get(*n).is_some_and(|d| d.as_str() >= since))
        .cloned()
        .collect()
}

/// The first day (index into `dates`, oldest first, today last) a fill-in still has to read: the day after
/// `through`; None when everything up to yesterday is read.
fn first_unread(dates: &[String], through: &str) -> Option<usize> {
    let yesterday = dates.len().checked_sub(2)?;
    let first = dates.iter().position(|d| d.as_str() > through)?;
    (first <= yesterday).then_some(first)
}

/// Whether a fill-in has days to read (the page then shows that it is reading Windows' records).
#[cfg(windows)]
pub fn needs_fill_in(dir: &Path) -> bool {
    first_unread(&dates(), &load_networks(dir).through).is_some()
}

#[cfg(not(windows))]
pub fn needs_fill_in(_dir: &Path) -> bool {
    false
}

/// Reads Windows' records for the finished days not read yet (of the last `DAYS`; all of them the first time,
/// about 2.5 s per network Windows remembers, then a day or so at a time): fills in the days PulseTray did not
/// count itself and notes which networks moved data. Reads follow local midnights (`runs`: a day of a clock change
/// is read alone). A day whose read failed for any network is not written and is read again next time.
#[cfg(windows)]
pub fn fill_in(dir: &Path) {
    use windows::Foundation::DateTime;
    use windows::Networking::Connectivity::{DataUsageGranularity, NetworkUsageStates};
    // one at a time (the page's first look and a 30-day list may ask together): the second finds it done
    let _g = FILL.lock().unwrap_or_else(|e| e.into_inner());
    let Some(days) = imp::local_midnights(DAYS) else { return };
    let dates: Vec<String> = days.iter().map(|(_, d)| d.clone()).collect();
    let Some(first) = first_unread(&dates, &load_networks(dir).through) else { return };
    let Ok(profiles) = profiles() else { return };
    let today = dates.len() - 1;
    let midnights: Vec<i64> = days.iter().map(|(t, _)| *t).collect();
    let runs = runs(&midnights[first..=today]);
    let reads: Vec<(String, Vec<Option<(u64, u64)>>)> = profiles
        .iter()
        .map(|(name, p)| {
            let mut per_day = Vec::with_capacity(today - first);
            for &(a, b) in &runs {
                let (start, end) = (DateTime { UniversalTime: midnights[first + a] }, DateTime { UniversalTime: midnights[first + b] });
                // a run of 24-hour days in one read, a day of a clock change alone (its one bucket is the day)
                let granularity = if b - a > 1 { DataUsageGranularity::PerDay } else { DataUsageGranularity::Total };
                let got = p.GetNetworkUsageAsync(start, end, granularity, NetworkUsageStates::default()).and_then(|op| op.join()).ok().map(|list| {
                    let buckets: Vec<(u64, u64)> = (0..list.Size().unwrap_or(0))
                        .filter_map(|k| list.GetAt(k).ok())
                        .map(|u| (u.BytesReceived().unwrap_or(0), u.BytesSent().unwrap_or(0)))
                        .collect();
                    if b - a > 1 { buckets } else { vec![buckets.iter().fold((0u64, 0u64), |(r, t), (dr, dt)| (r.saturating_add(*dr), t.saturating_add(*dt)))] }
                });
                per_day.extend(match got {
                    Some(buckets) => lay(b - a, &buckets).into_iter().map(Some).collect::<Vec<_>>(),
                    None => vec![None; b - a],
                });
            }
            (name.clone(), per_day)
        })
        .collect();
    let span = &dates[first..today];
    let (sum, seen, through) = combine(span, &reads);
    let finished: Vec<(String, crate::usage::PastDay)> = span
        .iter()
        .zip(&sum)
        .filter_map(|(date, s)| s.filter(|(rx, tx)| rx + tx > 0).map(|(rx, tx)| (date.clone(), crate::usage::PastDay { rx, tx, src: crate::usage::Source::Windows })))
        .collect();
    crate::usage::add_past(dir, &finished);
    note_networks(dir, &seen, through.as_deref());
}

#[cfg(not(windows))]
pub fn fill_in(_dir: &Path) {}

/// The apps of `range` from Windows' records, every network that moved data then.
#[cfg(windows)]
pub fn apps(range: &str, dir: &Path) -> Result<AppsUsage, String> {
    use windows::Foundation::DateTime;
    use windows::Networking::Connectivity::NetworkUsageStates;
    let days = imp::local_midnights(DAYS).ok_or("no local time")?;
    let midnights: Vec<i64> = days.iter().map(|(t, _)| *t).collect();
    let now = imp::now();
    let from = range_start(range, &midnights, now);
    // the first day the range touches (the hour may begin yesterday)
    let since = days.iter().rev().find(|(t, _)| *t <= from).map(|(_, d)| d.clone()).unwrap_or_else(|| days[0].1.clone());
    let today = days[days.len() - 1].1.clone();
    let all = profiles()?;
    let read = |p: &windows::Networking::Connectivity::ConnectionProfile, from: i64| -> Option<Vec<(String, u64, u64)>> {
        let (start, end) = (DateTime { UniversalTime: from }, DateTime { UniversalTime: now });
        let list = p.GetAttributedNetworkUsageAsync(start, end, NetworkUsageStates::default()).and_then(|op| op.join()).ok()?;
        Some(
            (0..list.Size().unwrap_or(0))
                .filter_map(|k| list.GetAt(k).ok())
                .map(|a| {
                    let id = a.AttributionId().map(|h| h.to_string_lossy()).unwrap_or_default();
                    (id, a.BytesReceived().unwrap_or(0), a.BytesSent().unwrap_or(0))
                })
                .collect(),
        )
    };
    let moved = |rows: &[(String, u64, u64)]| rows.iter().any(|(_, rx, tx)| rx + tx > 0);
    // Today (and the last hour) is cheap to read on every network; the longer ranges read the networks that moved
    // data in that time (today's from a read of today).
    let midnight = midnights[midnights.len() - 1];
    if from < midnight {
        // which networks moved data in the longer range: known once the finished days are read
        fill_in(dir);
    }
    let mut rows: Vec<(String, u64, u64)> = Vec::new();
    let mut active = Vec::new();
    let mut today_rows: Vec<(String, Vec<(String, u64, u64)>)> = Vec::new();
    for (name, p) in &all {
        let Some(got) = read(p, from.max(midnight).min(now)) else { continue };
        if moved(&got) {
            active.push(name.clone());
        }
        today_rows.push((name.clone(), got));
    }
    note_networks(dir, &active.iter().map(|n| (n.clone(), today.clone())).collect::<Vec<_>>(), None);
    let wanted: Vec<String> = if from >= midnight {
        for (_, got) in today_rows {
            rows.extend(got);
        }
        all.iter().map(|(n, _)| n.clone()).collect()
    } else {
        let names: Vec<String> = all.iter().map(|(n, _)| n.clone()).collect();
        let wanted = networks_for(&names, &load_networks(dir), &since, &active);
        for (_, p) in all.iter().filter(|(n, _)| wanted.contains(n)) {
            if let Some(got) = read(p, from) {
                rows.extend(got);
            }
        }
        wanted
    };
    let mut apps = group(&rows);
    let rest: Vec<AppUse> = if apps.len() > APPS { apps.split_off(APPS) } else { Vec::new() };
    let drives = imp::drive_devices();
    for a in apps.iter_mut().filter(|a| a.kind == Kind::App) {
        let Some(path) = dos_path(&a.id, &drives) else { continue };
        // Windows writes the path in lower case: the file on disk has the real one ("Discord", not "discord").
        if let Some(real) = std::fs::canonicalize(&path).ok().and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned())) {
            a.name = real;
        }
        a.icon = crate::apps::icon_of(&path);
        a.path = Some(path);
    }
    Ok(AppsUsage {
        range: range.to_string(),
        rest_rx: rest.iter().fold(0u64, |s, a| s.saturating_add(a.rx)),
        rest_tx: rest.iter().fold(0u64, |s, a| s.saturating_add(a.tx)),
        rest_count: rest.len() as u32,
        apps,
        networks: wanted.len() as u32,
    })
}

#[cfg(not(windows))]
pub fn apps(_range: &str, _dir: &Path) -> Result<AppsUsage, String> {
    Err("not supported".into())
}

/// The last `DAYS` days for the chart (oldest first, today last): the finished ones from the past-days file, today
/// from PulseTray's own count (the Network tile's "Today").
pub fn days(dates: &[String], past: &crate::usage::Past, today: (u64, u64)) -> Vec<Day> {
    let last = dates.len().saturating_sub(1);
    dates
        .iter()
        .enumerate()
        .map(|(i, date)| {
            if i == last {
                return Day { date: date.clone(), rx: today.0, tx: today.1, src: "own" };
            }
            match past.days.get(date) {
                Some(d) => Day {
                    date: date.clone(),
                    rx: d.rx,
                    tx: d.tx,
                    src: if d.src == crate::usage::Source::Own { "own" } else { "windows" },
                },
                None => Day { date: date.clone(), rx: 0, tx: 0, src: "" },
            }
        })
        .collect()
}

/// The local dates of the last `DAYS` days, oldest first, today last.
#[cfg(windows)]
pub fn dates() -> Vec<String> {
    imp::local_midnights(DAYS).map(|d| d.into_iter().map(|(_, s)| s).collect()).unwrap_or_default()
}

#[cfg(not(windows))]
pub fn dates() -> Vec<String> {
    Vec::new()
}

#[cfg(windows)]
mod imp {
    use super::DAY_TICKS;
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::Storage::FileSystem::QueryDosDeviceW;
    use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTimeAsFileTime};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime, TzSpecificLocalTimeToSystemTime};

    fn ticks(ft: FILETIME) -> i64 {
        ((ft.dwHighDateTime as u64) << 32 | ft.dwLowDateTime as u64) as i64
    }

    fn filetime(t: i64) -> FILETIME {
        FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t as u64 >> 32) as u32 }
    }

    /// Now, in WinRT time (100 ns since 1601, UTC).
    pub fn now() -> i64 {
        ticks(unsafe { GetSystemTimeAsFileTime() })
    }

    /// The local midnights that began the last `n` days (oldest first, today last), in WinRT time, with their dates.
    /// Each is converted on its own, so a day that changed to or from summer time still starts at its midnight.
    pub fn local_midnights(n: u32) -> Option<Vec<(i64, String)>> {
        let now = unsafe { GetLocalTime() };
        let today = SYSTEMTIME { wYear: now.wYear, wMonth: now.wMonth, wDay: now.wDay, ..Default::default() };
        let mut ft = FILETIME::default();
        unsafe { SystemTimeToFileTime(&today, &mut ft) }.ok()?;
        let local_today = ticks(ft);
        (0..n)
            .rev()
            .map(|back| {
                let mut day = SYSTEMTIME::default();
                unsafe { FileTimeToSystemTime(&filetime(local_today - back as i64 * DAY_TICKS), &mut day) }.ok()?;
                let mut utc = SYSTEMTIME::default();
                unsafe { TzSpecificLocalTimeToSystemTime(None, &day, &mut utc) }.ok()?;
                let mut ft = FILETIME::default();
                unsafe { SystemTimeToFileTime(&utc, &mut ft) }.ok()?;
                Some((ticks(ft), format!("{:04}-{:02}-{:02}", day.wYear, day.wMonth, day.wDay)))
            })
            .collect()
    }

    /// ("C:", "\Device\HarddiskVolume3") for every drive letter in use.
    pub fn drive_devices() -> Vec<(String, String)> {
        let mut out = Vec::new();
        for letter in b'A'..=b'Z' {
            let drive = format!("{}:", letter as char);
            let wide: Vec<u16> = drive.encode_utf16().chain(std::iter::once(0)).collect();
            let mut buf = [0u16; 512];
            let n = unsafe { QueryDosDeviceW(windows::core::PCWSTR(wide.as_ptr()), Some(&mut buf)) } as usize;
            if n == 0 {
                continue;
            }
            let end = buf[..n].iter().position(|&c| c == 0).unwrap_or(n);
            out.push((drive, String::from_utf16_lossy(&buf[..end])));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_told_apart() {
        let (k, key, name) = classify(r"\device\harddiskvolume3\program files\google\chrome\application\chrome.exe");
        assert_eq!((k, key.as_str(), name.as_str()), (Kind::App, "chrome.exe", "chrome"));
        assert_eq!(classify(""), (Kind::Unattributed, String::new(), String::new()));
        assert_eq!(classify("System"), (Kind::System, "system".into(), String::new()));
        assert_eq!(classify(r"System\SMB"), (Kind::System, r"system\smb".into(), "SMB".into()));
        assert_eq!(classify(r"System\IPv6 Control Message").2, "IPv6 Control Message");
        let (k, key, name) = classify("Microsoft.YourPhone_8wekyb3d8bbwe");
        assert_eq!((k, key.as_str(), name.as_str()), (Kind::Store, "microsoft.yourphone_8wekyb3d8bbwe", "Your Phone"));
    }

    #[test]
    fn store_names_read_well() {
        assert_eq!(store_name("AnthropicPBC.Claude_fnn82j28hfe8t"), "Claude");
        assert_eq!(store_name("9426MICRO-STARINTERNATION.MSICenter_kzh8wxbdkxb8p"), "MSI Center");
        assert_eq!(store_name("Microsoft.DesktopAppInstaller_8wekyb3d8bbwe"), "Desktop App Installer");
        assert_eq!(store_name("Microsoft.AAD.BrokerPlugin_cw5n1h2txyewy"), "Broker Plugin");
        assert_eq!(store_name("microsoft.microsoftskydrive_8wekyb3d8bbwe"), "microsoftskydrive");
        assert_eq!(store_name("NoDots"), "No Dots");
    }

    #[test]
    fn a_program_from_several_folders_is_one_app() {
        let rows = vec![
            (r"\device\harddiskvolume3\temp\a1\backgrounddownload.exe".to_string(), 100, 1),
            (r"\device\harddiskvolume3\temp\b2\backgrounddownload.exe".to_string(), 300, 2),
            (r"\device\harddiskvolume3\chrome\chrome.exe".to_string(), 1000, 50),
            ("".to_string(), 5000, 10),
            ("System".to_string(), 0, 0),
        ];
        let apps = group(&rows);
        assert_eq!(apps.len(), 3, "nothing moved by System: left out");
        assert_eq!((apps[0].kind, apps[0].rx), (Kind::Unattributed, 5000));
        assert_eq!((apps[1].name.as_str(), apps[1].rx, apps[1].tx), ("chrome", 1000, 50));
        assert_eq!((apps[2].name.as_str(), apps[2].rx, apps[2].tx), ("backgrounddownload", 400, 3));
        assert!(apps[2].id.contains(r"\b2\"), "the folder that moved the most");
    }

    #[test]
    fn device_paths_become_drive_paths() {
        let drives = vec![("C:".to_string(), r"\Device\HarddiskVolume3".to_string()), ("D:".to_string(), r"\Device\HarddiskVolume31".to_string())];
        assert_eq!(dos_path(r"\device\harddiskvolume3\windows\x.exe", &drives).as_deref(), Some(r"C:\windows\x.exe"));
        assert_eq!(dos_path(r"\device\harddiskvolume31\games\y.exe", &drives).as_deref(), Some(r"D:\games\y.exe"), "not C: by prefix");
        assert_eq!(dos_path(r"\device\harddiskvolume9\z.exe", &drives), None);
    }

    #[test]
    fn a_day_of_a_clock_change_is_read_on_its_own() {
        let h = DAY_TICKS / 24;
        // five 24-hour days
        let even: Vec<i64> = (0..6).map(|i| 1000 + i * DAY_TICKS).collect();
        assert_eq!(runs(&even), [(0, 5)]);
        // the third day is 25 hours long (the clocks went back): it alone, the rest in runs
        let mut back = even.clone();
        for t in back.iter_mut().skip(3) {
            *t += h;
        }
        assert_eq!(runs(&back), [(0, 2), (2, 3), (3, 5)]);
        // the first day is 23 hours (spring forward), the last one too
        let spring = [0, 23 * h, 23 * h + DAY_TICKS, 23 * h + 2 * DAY_TICKS, 46 * h + 2 * DAY_TICKS];
        assert_eq!(runs(&spring), [(0, 1), (1, 3), (3, 4)]);
        assert_eq!(runs(&even[..2]), [(0, 1)]);
        assert!(runs(&even[..1]).is_empty() && runs(&[]).is_empty());
        // every day is in exactly one run
        let covered: usize = runs(&back).iter().map(|(a, b)| b - a).sum();
        assert_eq!(covered, back.len() - 1);
        // the buckets of a run: one a day, newest last when the count differs
        assert_eq!(lay(3, &[(1, 2), (3, 4), (5, 6)]), [(1, 2), (3, 4), (5, 6)]);
        assert_eq!(lay(3, &[(3, 4), (5, 6)]), [(0, 0), (3, 4), (5, 6)]);
        assert_eq!(lay(3, &[(9, 9), (1, 2), (3, 4), (5, 6)]), [(1, 2), (3, 4), (5, 6)]);
        assert_eq!(lay(2, &[]), [(0, 0), (0, 0)]);
    }

    #[test]
    fn a_fill_in_writes_only_whole_days_and_moves_on_only_past_them() {
        let span: Vec<String> = ["2026-12-15", "2026-12-16", "2026-12-17"].iter().map(|s| s.to_string()).collect();
        let wifi = ("Wi-Fi".to_string(), vec![Some((1, 2)), Some((3, 4)), Some((0, 0))]);
        let lan = ("LAN".to_string(), vec![Some((10, 20)), Some((0, 0)), Some((5, 5))]);
        let (sum, seen, through) = combine(&span, &[wifi.clone(), lan.clone()]);
        assert_eq!(sum, [Some((11, 22)), Some((3, 4)), Some((5, 5))]);
        assert_eq!(seen, [("Wi-Fi".to_string(), "2026-12-16".to_string()), ("LAN".to_string(), "2026-12-17".to_string())]);
        assert_eq!(through.as_deref(), Some("2026-12-17"));
        // one network's read of the 16th failed: that day is not written, and the next fill-in reads it again
        let flaky = ("Phone".to_string(), vec![Some((7, 7)), None, Some((1, 1))]);
        let (sum, seen, through) = combine(&span, &[wifi.clone(), flaky, lan.clone()]);
        assert_eq!(sum, [Some((18, 29)), None, Some((6, 6))]);
        assert_eq!(seen[1], ("Phone".to_string(), "2026-12-17".to_string()));
        assert_eq!(through.as_deref(), Some("2026-12-15"), "only up to the last day read whole");
        let (_, _, through) = combine(&span, &[("X".to_string(), vec![None, Some((1, 1)), Some((1, 1))])]);
        assert_eq!(through, None, "nothing moves on");
        let (sum, _, _) = combine(&span, &[("short".to_string(), vec![Some((1, 1))])]);
        assert_eq!(sum, [Some((1, 1)), None, None], "a missing read is a failed one");
        let (sum, seen, through) = combine(&span, &[]);
        assert_eq!((sum, seen, through.as_deref()), (vec![Some((0, 0)); 3], vec![], Some("2026-12-17")), "no networks: nothing to read");
    }

    #[test]
    fn the_networks_file_is_written_whole_and_a_damaged_one_kept() {
        let dir = std::env::temp_dir().join(format!("pt_datausage_nets_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(NETWORKS_FILE), "{broken").unwrap();
        note_networks(&dir, &[("Wi-Fi".into(), "2026-12-17".into())], Some("2026-12-17"));
        assert_eq!(std::fs::read_to_string(dir.join(format!("{NETWORKS_FILE}.bad"))).unwrap(), "{broken");
        assert_eq!(load_networks(&dir).through, "2026-12-17");
        assert!(!dir.join(format!("{NETWORKS_FILE}.tmp")).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ranges_start_at_local_midnights() {
        let m: Vec<i64> = (0..31).map(|i| 1000 + i * DAY_TICKS).collect();
        let now = m[30] + 5;
        assert_eq!(range_start("today", &m, now), m[30]);
        assert_eq!(range_start("week", &m, now), m[24]);
        assert_eq!(range_start("month", &m, now), m[1]);
        assert_eq!(range_start("hour", &m, now), now - DAY_TICKS / 24);
        assert_eq!(range_start("bogus", &m, now), m[30], "anything else: today");
    }

    #[test]
    fn the_chart_days_take_past_days_from_the_file_and_today_from_the_tile() {
        use crate::usage::{Past, PastDay, Source};
        let dates: Vec<String> = ["2026-12-16", "2026-12-17", "2026-12-18"].iter().map(|s| s.to_string()).collect();
        let mut past = Past::default();
        past.days.insert("2026-12-16".into(), PastDay { rx: 10, tx: 1, src: Source::Windows });
        past.days.insert("2026-12-18".into(), PastDay { rx: 99, tx: 99, src: Source::Own });
        let d = days(&dates, &past, (500, 50));
        assert_eq!((d[0].rx, d[0].src), (10, "windows"));
        assert_eq!((d[1].rx, d[1].src), (0, ""), "no record: an empty day, not a guess");
        assert_eq!((d[2].rx, d[2].tx, d[2].src), (500, 50, "own"), "today: the live count");
    }

    #[test]
    fn long_reads_skip_networks_without_traffic() {
        let all: Vec<String> = ["Ethernet", "Home", "Cafe", "Phone"].iter().map(|s| s.to_string()).collect();
        assert_eq!(networks_for(&all, &Networks::default(), "2026-11-18", &[]), all, "never read: all");
        let noted = Networks {
            through: "2026-12-17".into(),
            last: BTreeMap::from([
                ("Ethernet".to_string(), "2026-12-17".to_string()),
                ("Cafe".to_string(), "2026-10-01".to_string()),
                ("Phone".to_string(), "2026-12-01".to_string()),
            ]),
        };
        assert_eq!(networks_for(&all, &noted, "2026-11-18", &[]), ["Ethernet", "Phone"]);
        assert_eq!(networks_for(&all, &noted, "2026-12-18", &["Home".to_string()]), ["Home"], "moved data today");
    }

    #[test]
    fn a_fill_in_reads_only_the_finished_days_it_has_not_read() {
        let dates: Vec<String> = ["2026-12-15", "2026-12-16", "2026-12-17", "2026-12-18"].iter().map(|s| s.to_string()).collect();
        assert_eq!(first_unread(&dates, ""), Some(0), "never read: all of them");
        assert_eq!(first_unread(&dates, "2026-12-15"), Some(1));
        assert_eq!(first_unread(&dates, "2026-12-17"), None, "up to yesterday: nothing (today is not over)");
        assert_eq!(first_unread(&dates, "2026-12-18"), None);
        assert_eq!(first_unread(&dates, "2025-01-01"), Some(0), "long ago: the whole window");
        assert_eq!(first_unread(&dates[..1], ""), None, "only today");
    }

    #[test]
    fn the_last_day_with_traffic_is_noted_per_network() {
        let dir = std::env::temp_dir().join(format!("pt_datausage_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        note_networks(&dir, &[("Ethernet".into(), "2026-12-17".into()), ("Home".into(), "2026-11-02".into())], Some("2026-12-17"));
        note_networks(&dir, &[("Ethernet".into(), "2026-12-18".into()), ("Home".into(), "2026-10-01".into())], Some("2026-12-01"));
        let n = load_networks(&dir);
        assert_eq!(n.last["Ethernet"], "2026-12-18");
        assert_eq!(n.last["Home"], "2026-11-02", "an older day does not move it back");
        assert_eq!(n.through, "2026-12-17", "nor the days read");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Live: what Windows has on this PC (read only; the notes go to a temporary folder).
    #[cfg(windows)]
    #[test]
    #[ignore = "reads this PC's data usage records (about 2.5 s per network)"]
    fn live() {
        let dir = std::env::temp_dir().join(format!("pt_datausage_live_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for pass in 0..2 {
            for range in ["hour", "today", "month"] {
                let t = std::time::Instant::now();
                let u = apps(range, &dir).unwrap();
                println!("pass {pass} {range}: {} ms, {} networks, {} apps (+{} more)", t.elapsed().as_millis(), u.networks, u.apps.len(), u.rest_count);
                for a in u.apps.iter().take(if pass == 0 { 5 } else { 0 }) {
                    println!("   {:?} {:24} in {:9.1} MB out {:8.1} MB icon={}", a.kind, a.name, a.rx as f64 / 1048576.0, a.tx as f64 / 1048576.0, a.icon.is_some());
                }
            }
            if pass == 0 {
                let t = std::time::Instant::now();
                fill_in(&dir);
                let past = crate::usage::load_past(&dir);
                println!("fill-in: {} ms, {} days, networks {:?}; again: needed {}", t.elapsed().as_millis(), past.days.len(), load_networks(&dir), needs_fill_in(&dir));
                let d = days(&dates(), &past, (0, 0));
                for x in d.iter().rev().take(4) {
                    println!("   {} {:.0} MB in {:.0} MB out ({})", x.date, x.rx as f64 / 1048576.0, x.tx as f64 / 1048576.0, x.src);
                }
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

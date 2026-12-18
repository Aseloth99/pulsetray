//! Per-day network totals, persisted so "today" survives restarts, and the days before it (the data usage page).
//!
//! "Today" is the sum of what PulseTray saw pass, plus what passed while it was closed: next to the day's totals the
//! file keeps the adapters' own counters (Windows counts every adapter since boot) and the boot time. At the next
//! start, the same boot and the same day, the difference is today's traffic that nobody was watching.
//!
//! A finished day moves to `usage_days.json` (`PAST_FILE`), kept for `KEEP_DAYS` days. Days from before PulseTray
//! counted can be filled in from Windows' own data usage records (datausage.rs); a day PulseTray counted itself
//! keeps its own numbers (the ones the Network tile showed).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use windows::Win32::System::SystemInformation::GetLocalTime;

/// The finished days: {"YYYY-MM-DD": [received, sent], ...}.
pub const PAST_FILE: &str = "usage_days.json";
/// How long finished days are kept (a little over a year: this month last year).
pub const KEEP_DAYS: usize = 400;

/// Where a past day's numbers came from.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// PulseTray counted it (the Network tile's "Today" of that day).
    Own,
    /// Windows' data usage records, for a day before PulseTray counted.
    Windows,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PastDay {
    pub rx: u64,
    pub tx: u64,
    pub src: Source,
}

#[derive(Serialize, Deserialize, Default, Debug, PartialEq)]
pub struct Past {
    pub days: BTreeMap<String, PastDay>,
}

/// The past-days file is written from the sampling thread (a day ends) and from the data usage page (filling in).
static PAST_LOCK: Mutex<()> = Mutex::new(());

pub fn load_past(dir: &Path) -> Past {
    let _g = PAST_LOCK.lock().unwrap();
    read_json(&dir.join(PAST_FILE)).unwrap_or_default()
}

/// Reads one of PulseTray's JSON files: the default when there is none; a file that is there but does not parse is
/// moved aside as `<name>.bad` (an older one is never written over) and reads as the default; None when it could not
/// be read at all (in use, no access): then nothing may be written over it.
pub fn read_json<T: serde::de::DeserializeOwned + Default>(path: &Path) -> Option<T> {
    match std::fs::read(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(T::default()),
        Err(_) => None,
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(v) => Some(v),
            Err(_) => keep_bad(path).then(T::default),
        },
    }
}

/// Moves a damaged file aside (`.bad`, else `.bad1` ... `.bad9`): false when that did not work.
fn keep_bad(path: &Path) -> bool {
    let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else { return false };
    (0..10).map(|n| path.with_file_name(if n == 0 { format!("{name}.bad") } else { format!("{name}.bad{n}") })).find(|b| !b.exists()).is_some_and(|bad| std::fs::rename(path, bad).is_ok())
}

/// Written next to it and moved over it: never a half-written file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = path.with_file_name(format!("{name}.tmp"));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// Which record of a day stays: one from the same source replaces the other; PulseTray's own count wins over
/// Windows' record unless that is clearly larger (more than 5 % and 1 MB more: the day PulseTray was set up, or a
/// day it started late, when its count is only part of the day).
pub fn keep(old: PastDay, new: PastDay) -> PastDay {
    if old.src == new.src {
        return new;
    }
    let (own, windows) = if old.src == Source::Own { (old, new) } else { (new, old) };
    let total = |d: PastDay| d.rx.saturating_add(d.tx);
    let clearly = total(own).saturating_add(total(own) / 20).saturating_add(1 << 20);
    if total(windows) > clearly { windows } else { own }
}

/// Adds days to the file (`keep` decides a day that is there already). Days beyond `KEEP_DAYS` fall off. A file
/// that cannot be read is left alone.
pub fn add_past(dir: &Path, days: &[(String, PastDay)]) {
    let _g = PAST_LOCK.lock().unwrap();
    let path = dir.join(PAST_FILE);
    let Some(mut past) = read_json::<Past>(&path) else { return };
    let before = past.days.len();
    let mut changed = false;
    for (date, d) in days {
        let next = past.days.get(date).map_or(*d, |old| keep(*old, *d));
        if past.days.get(date) != Some(&next) {
            past.days.insert(date.clone(), next);
            changed = true;
        }
    }
    while past.days.len() > KEEP_DAYS {
        let first = past.days.keys().next().cloned().unwrap_or_default();
        past.days.remove(&first);
    }
    if changed || before != past.days.len() {
        let _ = std::fs::create_dir_all(dir);
        if let Ok(s) = serde_json::to_string(&past) {
            let _ = write_atomic(&path, s.as_bytes());
        }
    }
}

/// Two readings of the boot time ("now minus the uptime") of the same boot differ by a second or so.
const BOOT_JITTER_SECS: u64 = 2;

/// What Windows itself had counted when the day's totals were last written.
#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq)]
pub struct Counters {
    /// When the PC was started (unix seconds; 0 = not known): the counters below count from then.
    pub boot_time: u64,
    /// Received and sent bytes of every adapter that counts (the same adapters as the live rates: no virtual ones,
    /// no filter layers), by adapter name.
    pub adapters: BTreeMap<String, (u64, u64)>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct DayUsage {
    pub date: String,
    pub rx: u64,
    pub tx: u64,
    /// Missing in files written by older versions (then nothing can be caught up, as before).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<Counters>,
}

pub struct UsageStore {
    path: Option<PathBuf>,
    pub today: DayUsage,
    dirty: bool,
    /// The counters the file held at start-up, until the first measurement of this run has been compared with them.
    stored: Option<Counters>,
}

pub fn today_string() -> String {
    let t = unsafe { GetLocalTime() };
    format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay)
}

/// The traffic (received, sent) that passed between the stored record and now, while nobody was measuring. None when
/// that can't be known: no boot time on either side, or the PC was restarted in between (the counters began again).
/// Per adapter: one whose counter went backwards (it was reset: disabled and enabled, driver restart) or that is new
/// since the record is left out instead of guessed.
pub fn missed(stored: &Counters, now: &Counters) -> Option<(u64, u64)> {
    if stored.boot_time == 0 || now.boot_time == 0 || stored.boot_time.abs_diff(now.boot_time) > BOOT_JITTER_SECS {
        return None;
    }
    let (mut rx, mut tx) = (0u64, 0u64);
    for (name, (now_rx, now_tx)) in &now.adapters {
        let Some((old_rx, old_tx)) = stored.adapters.get(name) else { continue };
        if now_rx < old_rx || now_tx < old_tx {
            continue;
        }
        rx = rx.saturating_add(now_rx - old_rx);
        tx = tx.saturating_add(now_tx - old_tx);
    }
    Some((rx, tx))
}

impl UsageStore {
    pub fn load(dir: Option<PathBuf>) -> Self {
        Self::load_on(dir, today_string())
    }

    fn load_on(dir: Option<PathBuf>, date: String) -> Self {
        let path = dir.map(|d| {
            let _ = std::fs::create_dir_all(&d);
            d.join("usage.json")
        });
        let stored: Option<DayUsage> = path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str(&s).ok());
        let today = match stored {
            Some(d) if d.date == date => d,
            // A record of another day (midnight has passed since): that day is over. How much of the gap belongs to
            // today is anybody's guess, so nothing is carried over.
            other => {
                if let (Some(old), Some(p)) = (other, path.as_ref()) {
                    finish_day(p, &old);
                }
                DayUsage { date, rx: 0, tx: 0, seen: None }
            }
        };
        let stored = today.seen.clone();
        Self { path, today, dirty: false, stored }
    }

    /// One measurement: `rx` / `tx` passed since the previous one, `now` is what Windows has counted in all. The
    /// first measurement of a run also brings in what passed while PulseTray was closed (see `missed`).
    pub fn record(&mut self, rx: u64, tx: u64, now: Counters) {
        self.record_on(today_string(), rx, tx, now);
    }

    fn record_on(&mut self, date: String, rx: u64, tx: u64, now: Counters) {
        let stored = self.stored.take();
        if self.today.date != date {
            // Midnight passed (while running, or between loading and the first measurement).
            if let Some(p) = self.path.as_ref() {
                finish_day(p, &self.today);
            }
            self.today = DayUsage { date, rx: 0, tx: 0, seen: None };
            self.add(rx, tx);
        } else if let Some((gap_rx, gap_tx)) = stored.as_ref().and_then(|s| missed(s, &now)) {
            // The gap ends at this very reading, so it already holds this measurement's own bytes.
            self.add(gap_rx.max(rx), gap_tx.max(tx));
        } else {
            self.add(rx, tx);
        }
        self.today.seen = Some(now);
        self.dirty = true;
    }

    fn add(&mut self, rx: u64, tx: u64) {
        self.today.rx = self.today.rx.saturating_add(rx);
        self.today.tx = self.today.tx.saturating_add(tx);
    }

    pub fn save(&mut self) {
        if !self.dirty {
            return;
        }
        if let (Some(p), Ok(s)) = (&self.path, serde_json::to_string(&self.today)) {
            let _ = write_atomic(p, s.as_bytes());
        }
        self.dirty = false;
    }
}

/// A day that is over goes to the past-days file next to `usage_file` (nothing for a day without traffic).
fn finish_day(usage_file: &Path, day: &DayUsage) {
    if day.rx == 0 && day.tx == 0 || day.date.is_empty() {
        return;
    }
    if let Some(dir) = usage_file.parent() {
        add_past(dir, &[(day.date.clone(), PastDay { rx: day.rx, tx: day.tx, src: Source::Own })]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOOT: u64 = 1_796_000_000;
    const MB: u64 = 1 << 20;

    fn counters(boot_time: u64, adapters: &[(&str, u64, u64)]) -> Counters {
        Counters { boot_time, adapters: adapters.iter().map(|(n, rx, tx)| (n.to_string(), (*rx, *tx))).collect() }
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pt_usage_{}_{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// A run that measured `rx` / `tx` on `date` and saved with the counters `seen`.
    fn earlier_run(dir: &PathBuf, date: &str, rx: u64, tx: u64, seen: Counters) {
        let mut s = UsageStore::load_on(Some(dir.clone()), date.into());
        s.record_on(date.into(), rx, tx, seen);
        s.save();
    }

    #[test]
    fn the_gap_is_the_difference_of_the_counters_of_the_same_boot() {
        let stored = counters(BOOT, &[("Ethernet", 500 * MB, 40 * MB)]);
        assert_eq!(missed(&stored, &counters(BOOT, &[("Ethernet", 800 * MB, 50 * MB)])), Some((300 * MB, 10 * MB)));
        assert_eq!(missed(&stored, &stored), Some((0, 0)), "nothing passed");
        // "now minus the uptime" is a second off now and then: still the same boot
        for boot in [BOOT - 2, BOOT - 1, BOOT + 1, BOOT + 2] {
            assert!(missed(&stored, &counters(boot, &[("Ethernet", 800 * MB, 50 * MB)])).is_some(), "{boot}");
        }
    }

    #[test]
    fn a_restart_or_an_unknown_boot_time_means_no_guess() {
        let stored = counters(BOOT, &[("Ethernet", 500 * MB, 40 * MB)]);
        let later = [("Ethernet", 800 * MB, 50 * MB)];
        assert_eq!(missed(&stored, &counters(BOOT + 3, &later)), None, "another boot (3 s is past the jitter)");
        assert_eq!(missed(&stored, &counters(BOOT - 3, &later)), None);
        assert_eq!(missed(&stored, &counters(BOOT + 3600, &later)), None, "restarted an hour later");
        assert_eq!(missed(&stored, &counters(0, &later)), None, "boot time not known now");
        assert_eq!(missed(&counters(0, &[("Ethernet", 1, 1)]), &counters(BOOT, &later)), None, "nor then");
    }

    #[test]
    fn a_counter_that_went_backwards_or_a_new_adapter_is_left_out() {
        let stored = counters(BOOT, &[("Ethernet", 500 * MB, 40 * MB), ("Wi-Fi", 100 * MB, 10 * MB)]);
        // Wi-Fi was switched off and on: its counter began again; Ethernet still counts
        let now = counters(BOOT, &[("Ethernet", 600 * MB, 45 * MB), ("Wi-Fi", 5 * MB, MB)]);
        assert_eq!(missed(&stored, &now), Some((100 * MB, 5 * MB)));
        // only one direction went backwards: that adapter is still not trusted
        let now = counters(BOOT, &[("Ethernet", 600 * MB, 30 * MB), ("Wi-Fi", 100 * MB, 10 * MB)]);
        assert_eq!(missed(&stored, &now), Some((0, 0)));
        // an adapter the record does not know (a USB adapter with 2 GB since boot) adds nothing
        let now = counters(BOOT, &[("Ethernet", 500 * MB, 40 * MB), ("USB", 2048 * MB, 9 * MB)]);
        assert_eq!(missed(&stored, &now), Some((0, 0)));
        // and one that is gone takes nothing away
        assert_eq!(missed(&stored, &counters(BOOT, &[("Wi-Fi", 130 * MB, 10 * MB)])), Some((30 * MB, 0)));
    }

    #[test]
    fn today_includes_what_passed_while_the_app_was_closed() {
        let dir = temp_dir("gap");
        earlier_run(&dir, "2026-12-08", 200 * MB, 20 * MB, counters(BOOT, &[("Ethernet", 500 * MB, 40 * MB)]));
        // closed for a while: 300 MB came, 10 MB went; the first measurement of the new run itself saw 1 MB / 0
        let mut s = UsageStore::load_on(Some(dir.clone()), "2026-12-08".into());
        assert_eq!((s.today.rx, s.today.tx), (200 * MB, 20 * MB));
        s.record_on("2026-12-08".into(), MB, 0, counters(BOOT + 1, &[("Ethernet", 800 * MB, 50 * MB)]));
        assert_eq!((s.today.rx, s.today.tx), (500 * MB, 30 * MB), "the gap, which already holds this tick's megabyte");
        // from then on only what is measured
        s.record_on("2026-12-08".into(), 2 * MB, MB, counters(BOOT, &[("Ethernet", 802 * MB, 51 * MB)]));
        assert_eq!((s.today.rx, s.today.tx), (502 * MB, 31 * MB), "the gap is added once");
        // and the file holds the newest counters together with the totals
        s.save();
        let again = UsageStore::load_on(Some(dir.clone()), "2026-12-08".into());
        assert_eq!((again.today.rx, again.today.tx), (502 * MB, 31 * MB));
        assert_eq!(again.today.seen, Some(counters(BOOT, &[("Ethernet", 802 * MB, 51 * MB)])));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_record_from_yesterday_is_not_carried_over() {
        let dir = temp_dir("midnight");
        earlier_run(&dir, "2026-12-07", 200 * MB, 20 * MB, counters(BOOT, &[("Ethernet", 500 * MB, 40 * MB)]));
        // same boot, counters went on, but midnight passed: which part is today's is not known
        let mut s = UsageStore::load_on(Some(dir.clone()), "2026-12-08".into());
        assert_eq!((s.today.rx, s.today.tx), (0, 0));
        s.record_on("2026-12-08".into(), MB, 0, counters(BOOT, &[("Ethernet", 800 * MB, 50 * MB)]));
        assert_eq!((s.today.rx, s.today.tx), (MB, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn midnight_between_loading_and_the_first_measurement_drops_the_gap_too() {
        let dir = temp_dir("edge");
        earlier_run(&dir, "2026-12-07", 200 * MB, 20 * MB, counters(BOOT, &[("Ethernet", 500 * MB, 40 * MB)]));
        let mut s = UsageStore::load_on(Some(dir.clone()), "2026-12-07".into());
        s.record_on("2026-12-08".into(), MB, MB, counters(BOOT, &[("Ethernet", 800 * MB, 50 * MB)]));
        assert_eq!((s.today.date.as_str(), s.today.rx, s.today.tx), ("2026-12-08", MB, MB));
        // midnight while running: the new day starts at what was measured, no gap from the old record
        s.record_on("2026-12-09".into(), 3 * MB, 0, counters(BOOT, &[("Ethernet", 900 * MB, 50 * MB)]));
        assert_eq!((s.today.date.as_str(), s.today.rx, s.today.tx), ("2026-12-09", 3 * MB, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn after_a_restart_of_the_pc_only_measured_traffic_counts() {
        let dir = temp_dir("reboot");
        earlier_run(&dir, "2026-12-08", 200 * MB, 20 * MB, counters(BOOT, &[("Ethernet", 500 * MB, 40 * MB)]));
        let mut s = UsageStore::load_on(Some(dir.clone()), "2026-12-08".into());
        // new boot; the counter is already past the old one (a big download before PulseTray came up)
        s.record_on("2026-12-08".into(), MB, 0, counters(BOOT + 900, &[("Ethernet", 700 * MB, 60 * MB)]));
        assert_eq!((s.today.rx, s.today.tx), (201 * MB, 20 * MB));
        // same boot, but the adapter's counter began again
        earlier_run(&dir, "2026-12-08", 0, 0, counters(BOOT, &[("Ethernet", 500 * MB, 40 * MB)]));
        let mut s = UsageStore::load_on(Some(dir.clone()), "2026-12-08".into());
        let before = s.today.rx;
        s.record_on("2026-12-08".into(), 2 * MB, MB, counters(BOOT, &[("Ethernet", 3 * MB, 2 * MB)]));
        assert_eq!(s.today.rx, before + 2 * MB, "only this tick");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_of_an_older_version_loads_and_gets_the_new_fields() {
        let dir = temp_dir("old");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("usage.json"), r#"{"date":"2026-12-08","rx":1000,"tx":200}"#).unwrap();
        let mut s = UsageStore::load_on(Some(dir.clone()), "2026-12-08".into());
        assert_eq!((s.today.rx, s.today.tx), (1000, 200), "today's totals are kept");
        assert!(s.today.seen.is_none());
        // nothing to compare with: the first measurement is just a measurement
        s.record_on("2026-12-08".into(), 10, 5, counters(BOOT, &[("Ethernet", 800 * MB, 50 * MB)]));
        assert_eq!((s.today.rx, s.today.tx), (1010, 205));
        s.save();
        let text = std::fs::read_to_string(dir.join("usage.json")).unwrap();
        assert!(text.contains("\"seen\"") && text.contains("\"boot_time\"") && text.contains("Ethernet"), "{text}");
        // a damaged file is an empty day, not a crash
        std::fs::write(dir.join("usage.json"), "{not json").unwrap();
        let s = UsageStore::load_on(Some(dir.clone()), "2026-12-08".into());
        assert_eq!((s.today.rx, s.today.tx), (0, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_finished_day_moves_to_the_past_days() {
        let dir = temp_dir("past");
        let seen = counters(BOOT, &[("Ethernet", 500 * MB, 40 * MB)]);
        // a day ends while running
        let mut s = UsageStore::load_on(Some(dir.clone()), "2026-12-08".into());
        s.record_on("2026-12-08".into(), 300 * MB, 30 * MB, seen.clone());
        s.record_on("2026-12-09".into(), MB, 0, seen.clone());
        s.save();
        let past = load_past(&dir);
        assert_eq!(past.days["2026-12-08"], PastDay { rx: 300 * MB, tx: 30 * MB, src: Source::Own });
        assert_eq!(past.days.len(), 1, "today is not a past day yet");
        // PulseTray was closed over midnight: the day in the file ends at the next start
        let mut s = UsageStore::load_on(Some(dir.clone()), "2026-12-10".into());
        assert_eq!((s.today.date.as_str(), s.today.rx), ("2026-12-10", 0));
        s.save();
        assert_eq!(load_past(&dir).days["2026-12-09"].rx, MB);
        // a day without traffic is no entry
        let _ = UsageStore::load_on(Some(dir.clone()), "2026-12-11".into());
        assert!(!load_past(&dir).days.contains_key("2026-12-10"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn windows_records_fill_gaps_and_replace_only_a_partial_own_day() {
        let dir = temp_dir("seed");
        let own = |rx| PastDay { rx, tx: MB, src: Source::Own };
        let win = |rx| PastDay { rx, tx: 2 * MB, src: Source::Windows };
        add_past(&dir, &[("2026-12-08".into(), own(100 * MB)), ("2026-12-09".into(), own(100 * MB))]);
        add_past(&dir, &[("2026-12-07".into(), win(70 * MB)), ("2026-12-08".into(), win(102 * MB)), ("2026-12-09".into(), win(999 * MB))]);
        let past = load_past(&dir);
        assert_eq!(past.days["2026-12-07"], win(70 * MB), "a gap is filled");
        assert_eq!(past.days["2026-12-08"], own(100 * MB), "PulseTray's own day stays against about the same");
        assert_eq!(past.days["2026-12-09"], win(999 * MB), "the day it was set up: Windows saw the whole day");
        // the own count of a day replaces Windows' when it is not clearly smaller (it is what the tile showed)
        add_past(&dir, &[("2026-12-07".into(), own(75 * MB))]);
        assert_eq!(load_past(&dir).days["2026-12-07"], own(75 * MB));
        add_past(&dir, &[("2026-12-09".into(), own(10 * MB))]);
        assert_eq!(load_past(&dir).days["2026-12-09"], win(999 * MB), "a late start's count, the other way round");
        assert_eq!(keep(win(5), win(7)), win(7), "a newer record of the same source");
        // only KEEP_DAYS are kept: the oldest go
        let many: Vec<(String, PastDay)> =
            (0..KEEP_DAYS + 5).map(|i| (format!("{}-{:02}-{:02}", 2024 + i / 336, 1 + i / 28 % 12, 1 + i % 28), own(i as u64))).collect();
        add_past(&dir, &many);
        let past = load_past(&dir);
        assert_eq!(past.days.len(), KEEP_DAYS);
        assert!(past.days.contains_key("2026-12-08"), "the newest stay");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_damaged_history_is_kept_aside_and_never_written_over() {
        let dir = temp_dir("bad");
        let day = |rx| PastDay { rx, tx: 1, src: Source::Own };
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(PAST_FILE), "{oops").unwrap();
        assert_eq!(load_past(&dir), Past::default(), "no history, not a crash");
        assert_eq!(std::fs::read_to_string(dir.join(format!("{PAST_FILE}.bad"))).unwrap(), "{oops", "kept aside");
        add_past(&dir, &[("2026-12-08".into(), day(5))]);
        assert_eq!(load_past(&dir).days.len(), 1);
        // a second damaged file does not replace the first one kept aside
        std::fs::write(dir.join(PAST_FILE), "{again").unwrap();
        add_past(&dir, &[("2026-12-09".into(), day(6))]);
        assert_eq!(std::fs::read_to_string(dir.join(format!("{PAST_FILE}.bad"))).unwrap(), "{oops");
        assert_eq!(std::fs::read_to_string(dir.join(format!("{PAST_FILE}.bad1"))).unwrap(), "{again");
        assert_eq!(load_past(&dir).days.keys().collect::<Vec<_>>(), ["2026-12-09"]);
        // a file that cannot be read (here: a folder in its place) is left as it is
        let locked = temp_dir("bad-locked");
        std::fs::create_dir_all(locked.join(PAST_FILE)).unwrap();
        add_past(&locked, &[("2026-12-08".into(), day(5))]);
        assert!(locked.join(PAST_FILE).is_dir());
        assert!(read_json::<Past>(&locked.join(PAST_FILE)).is_none());
        // written in one step: no temporary file stays
        assert!(!dir.join(format!("{PAST_FILE}.tmp")).exists());
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&locked);
    }

    #[test]
    fn nothing_is_written_without_a_folder_or_a_change() {
        let mut s = UsageStore::load_on(None, "2026-12-08".into());
        s.record_on("2026-12-08".into(), 5, 5, counters(BOOT, &[]));
        s.save(); // no folder: must not panic
        let dir = temp_dir("clean");
        let mut s = UsageStore::load_on(Some(dir.clone()), "2026-12-08".into());
        s.save();
        assert!(!dir.join("usage.json").exists(), "nothing measured, nothing written");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

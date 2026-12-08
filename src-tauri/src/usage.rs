//! Per-day network totals, persisted so "today" survives restarts.
//!
//! "Today" is the sum of what PulseTray saw pass, plus what passed while it was closed: next to the day's totals the
//! file keeps the adapters' own counters (Windows counts every adapter since boot) and the boot time. At the next
//! start, the same boot and the same day, the difference is today's traffic that nobody was watching.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use windows::Win32::System::SystemInformation::GetLocalTime;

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
            // A record of another day (midnight has passed since): how much of the gap belongs to today is anybody's
            // guess, so nothing is carried over.
            _ => DayUsage { date, rx: 0, tx: 0, seen: None },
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
            let _ = std::fs::write(p, s);
        }
        self.dirty = false;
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

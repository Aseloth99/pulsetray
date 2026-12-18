//! The CSV log (Settings > General): the readings written to a file every few seconds, one file a day in
//! Documents\PulseTray Logs, for a spreadsheet or to look back at what happened (overnight, during a game, before a
//! crash). Off by default; while it is off nothing is written and nothing extra is measured.
//!
//! Plain RFC 4180 CSV (commas, a dot for decimals, quotes where needed) in UTF-8 with a byte order mark, so Excel
//! shows the names right. The header is in the app's language. A value that is not measured is an empty cell, never
//! a guess. A day's file gets a new numbered name when its columns change (a GPU came or went). Logs older than
//! `KEEP_DAYS` days are deleted (only the ones PulseTray wrote: `PulseTray YYYY-MM-DD.csv` and `... (n).csv`; never
//! one dated after today, and nothing at all on a day far past the newest log: a clock set ahead clears nothing).
//! A text cell that starts like a formula gets an apostrophe in front (`text`). A file another program keeps locked
//! (Excel) is left for the next numbered name; after a failure (a full drive) the log waits `RETRY` before it tries
//! again. The folder is looked up again whenever a file is opened (Documents may move).

use crate::metrics::Metrics;
use serde::Deserialize;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long logs are kept.
pub const KEEP_DAYS: i64 = 30;
/// The intervals Settings offers, seconds (the loop ticks every 1 s with the popup open, 2 s in the tray).
pub const EVERY: [u32; 3] = [2, 5, 30];
/// The folder's name under Documents.
pub const FOLDER: &str = "PulseTray Logs";
/// How long the log waits after it could not write.
pub const RETRY: Duration = Duration::from_secs(30);

#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub on: bool,
    /// Seconds between rows (one of `EVERY`).
    pub every: u32,
}

impl Default for Config {
    fn default() -> Self {
        Config { on: false, every: 5 }
    }
}

impl Config {
    pub fn sanitized(self) -> Self {
        Config { on: self.on, every: if EVERY.contains(&self.every) { self.every } else { 5 } }
    }
}

/// One cell: quoted when it holds a comma, a quote or a line break (quotes doubled).
fn cell(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() }
}

/// A text cell (a name, never a number): one that starts like a formula (= + - @, or a tab or carriage return)
/// gets a leading apostrophe, so a spreadsheet shows it as text instead of running it.
fn text(s: &str) -> String {
    if s.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{s}") } else { s.to_string() }
}

fn line(cells: &[String]) -> String {
    let mut out = cells.iter().map(|c| cell(c)).collect::<Vec<_>>().join(",");
    out.push_str("\r\n");
    out
}

fn num(v: Option<f64>, digits: usize) -> String {
    v.filter(|v| v.is_finite()).map(|v| format!("{v:.digits$}")).unwrap_or_default()
}

/// The header for these readings in `lang` ("tr" or anything else: English). The GPUs and the battery are part of
/// it: their columns are there only when they are.
pub fn header(m: &Metrics, lang: &str) -> Vec<String> {
    let tr = lang == "tr";
    let w = |en: &str, t: &str| if tr { t.to_string() } else { en.to_string() };
    let mut h = vec![
        w("Time", "Zaman"),
        w("CPU (%)", "İşlemci (%)"),
        w("CPU clock (MHz)", "İşlemci saati (MHz)"),
        w("CPU temperature (°C)", "İşlemci sıcaklığı (°C)"),
        w("CPU power (W)", "İşlemci gücü (W)"),
        w("CPU limited by", "İşlemciyi sınırlayan"),
        w("RAM used (GB)", "Kullanılan RAM (GB)"),
        w("RAM (%)", "RAM (%)"),
        w("Committed memory (%)", "Ayrılan bellek (%)"),
    ];
    for g in &m.gpus {
        let n = text(g.name.trim());
        h.push(format!("{n} {}", w("load (%)", "yük (%)")));
        h.push(format!("{n} {}", w("temperature (°C)", "sıcaklık (°C)")));
        h.push(format!("{n} {}", w("power (W)", "güç (W)")));
        h.push(format!("{n} {}", w("clock (MHz)", "saat (MHz)")));
        h.push(format!("{n} {}", w("memory used (MB)", "kullanılan bellek (MB)")));
        h.push(format!("{n} {}", w("limited by", "sınırlayan")));
    }
    h.extend([
        w("Disk read (MB/s)", "Disk okuma (MB/s)"),
        w("Disk write (MB/s)", "Disk yazma (MB/s)"),
        w("Disk active (%)", "Disk etkin (%)"),
        w("Download (KB/s)", "İndirme (KB/s)"),
        w("Upload (KB/s)", "Yükleme (KB/s)"),
    ]);
    if m.battery.present {
        h.push(w("Battery (%)", "Pil (%)"));
        h.push(w("Battery rate (W)", "Pil akışı (W)"));
    }
    h.extend([w("FPS", "FPS"), w("1% low FPS", "%1 düşük FPS"), w("App in front", "Öndeki uygulama")]);
    h
}

/// One row, `time` first; the same columns as `header` for the same readings.
pub fn row(m: &Metrics, time: &str) -> Vec<String> {
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    let has_cpu = m.cpu_cores > 0;
    let mut r = vec![
        time.to_string(),
        num(has_cpu.then_some(m.cpu_usage as f64), 1),
        num((m.cpu_freq_mhz > 0).then_some(m.cpu_freq_mhz as f64), 0),
        num(m.cpu_temp_c.map(f64::from), 1),
        num(m.cpu_power_w.map(f64::from), 1),
        // measured limits only, as on the CPU tile: "power+thermal", "none" when the source says nothing limits it
        match (&m.cpu_limit_reasons, m.cpu_limit_source) {
            (Some(r), _) if !r.is_empty() => text(&r.join("+")),
            (Some(_), Some(_)) => "none".into(),
            _ => String::new(),
        },
        num((m.mem_total > 0).then_some(m.mem_used as f64 / GB), 2),
        num((m.mem_total > 0).then(|| m.mem_used as f64 / m.mem_total as f64 * 100.0), 1),
        num((m.commit_limit > 0).then(|| m.commit_used as f64 / m.commit_limit as f64 * 100.0), 1),
    ];
    for g in &m.gpus {
        let s = &g.sensors;
        let used = if g.vram_total >= 1 << 30 { g.vram_used } else { g.shared_used };
        r.push(num(Some(g.usage as f64), 1));
        r.push(num(s.temp_c.map(f64::from), 1));
        r.push(num(s.power_w.map(f64::from), 1));
        r.push(num(s.core_mhz.map(f64::from), 0));
        r.push(num(Some(used as f64 / MB), 0));
        r.push(match (&s.limit_reasons, s.limit_source) {
            (Some(r), _) if !r.is_empty() => text(&r.join("+")),
            (Some(_), Some(_)) => "none".into(),
            _ => String::new(),
        });
    }
    r.extend([
        num(Some(m.disk_read / MB), 2),
        num(Some(m.disk_write / MB), 2),
        num(Some(m.disk_active as f64), 1),
        num(Some(m.net_down / 1024.0), 1),
        num(Some(m.net_up / 1024.0), 1),
    ]);
    if m.battery.present {
        r.push(m.battery.percent.to_string());
        r.push(num(m.battery.detail.as_ref().map(|d| d.rate_mw as f64 / 1000.0), 1));
    }
    let fps = m.fps.as_ref().filter(|f| f.error.is_empty());
    r.push(num(fps.and_then(|f| f.fps).map(f64::from), 1));
    r.push(num(fps.and_then(|f| f.low1).map(f64::from), 1));
    r.push(fps.filter(|f| f.fps.is_some()).map(|f| text(&f.app)).unwrap_or_default());
    r
}

/// `PulseTray 2026-12-18.csv`, then `PulseTray 2026-12-18 (2).csv`...
fn file_name(date: &str, n: u32) -> String {
    if n <= 1 { format!("PulseTray {date}.csv") } else { format!("PulseTray {date} ({n}).csv") }
}

/// The date of a log PulseTray wrote, from its name; None for any other file.
fn log_date(name: &str) -> Option<&str> {
    let rest = name.strip_prefix("PulseTray ")?.strip_suffix(".csv")?;
    let (date, more) = rest.split_at_checked(10)?;
    let ok_date = date.len() == 10
        && date.bytes().enumerate().all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() });
    let ok_more = more.is_empty()
        || more.strip_prefix(" (").and_then(|m| m.strip_suffix(')')).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    (ok_date && ok_more).then_some(date)
}

/// Days since 1970-01-01 of a "YYYY-MM-DD" date (proleptic Gregorian), for the age of a log.
fn day_number(date: &str) -> Option<i64> {
    let y: i64 = date.get(0..4)?.parse().ok()?;
    let m: i64 = date.get(5..7)?.parse().ok()?;
    let d: i64 = date.get(8..10)?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // days from civil (Howard Hinnant)
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

/// The logs to delete on `today` (file names): older than `KEEP_DAYS` days. Never one dated after today, and none
/// at all when today is more than `KEEP_DAYS` days past the newest log before it (a clock set far ahead, or a long
/// pause: they wait for the next day, and a clock put right again has lost nothing).
fn expired(names: &[String], today: &str) -> Vec<String> {
    let Some(now) = day_number(today) else { return Vec::new() };
    let dated: Vec<(&String, i64)> = names.iter().filter_map(|n| Some((n, log_date(n).and_then(day_number)?))).collect();
    if dated.iter().map(|(_, d)| *d).filter(|d| *d < now).max().is_some_and(|newest| now - newest > KEEP_DAYS) {
        return Vec::new();
    }
    dated.into_iter().filter(|(_, d)| *d <= now && now - d > KEEP_DAYS).map(|(n, _)| n.clone()).collect()
}

/// A file's first line (up to 64 KiB), with its line break; Err when it can't be read (NotFound: it isn't there).
fn first_line(path: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::{BufRead, Read};
    let mut out = Vec::new();
    std::io::BufReader::new(std::fs::File::open(path)?.take(64 * 1024)).read_until(b'\n', &mut out)?;
    Ok(out)
}

/// The file of `date` whose header is `header`: the first numbered name that is free, empty (a full drive left
/// it so) or has that header, and that can be written to (Excel keeps an open CSV locked: the next name is taken).
/// Only the first line of each is read.
fn pick_file(dir: &Path, date: &str, header: &str) -> Option<PathBuf> {
    let want = format!("\u{feff}{header}");
    (1..1000).map(|n| dir.join(file_name(date, n))).find(|path| match first_line(path) {
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
        Ok(first) => {
            (first.is_empty() || first == want.as_bytes() || first == header.as_bytes())
                && std::fs::OpenOptions::new().append(true).open(path).is_ok()
        }
    })
}

/// Writes the rows; lives in the sampling loop.
pub struct Logger {
    /// A fixed folder (tests); None: Documents\PulseTray Logs, looked up whenever a file is opened.
    fixed: Option<PathBuf>,
    /// The day, header and file being written.
    open: Option<(String, String, PathBuf)>,
    last: Option<Instant>,
    /// After a failure: no new attempt before this.
    retry_at: Option<Instant>,
    /// The day the old logs were last cleared out.
    cleaned: String,
}

impl Logger {
    pub fn new(fixed: Option<PathBuf>) -> Self {
        Logger { fixed, open: None, last: None, retry_at: None, cleaned: String::new() }
    }

    /// A file is being written (turning the log off closes it at the next tick).
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// A row of `m` if logging is on and its interval has passed. `date` / `time`: local "YYYY-MM-DD" / "HH:MM:SS".
    pub fn tick(&mut self, cfg: Config, m: &Metrics, lang: &str, date: &str, time: &str, now: Instant) {
        if !cfg.on {
            (self.open, self.last, self.retry_at) = (None, None, None);
            return;
        }
        // a tick of the loop comes up to half a second early or late: the row is due a little before its time
        if self.last.is_some_and(|l| now.duration_since(l) + Duration::from_millis(500) < Duration::from_secs(cfg.every as u64)) {
            return;
        }
        if self.retry_at.is_some_and(|t| now < t) {
            return;
        }
        let head = line(&header(m, lang));
        let body = line(&row(m, time));
        // twice at most: a file that can't be written to any more (locked since) gives way to the next name
        for _ in 0..2 {
            if self.open.as_ref().is_none_or(|(d, h, _)| d != date || *h != head) {
                let Some(dir) = self.fixed.clone().or_else(folder) else { break };
                let picked = std::fs::create_dir_all(&dir).ok().and_then(|()| pick_file(&dir, date, &head));
                let Some(path) = picked else { break };
                self.open = Some((date.to_string(), head.clone(), path));
            }
            let Some((_, _, path)) = self.open.clone() else { break };
            if self.cleaned != date {
                self.cleaned = date.to_string();
                if let Some(dir) = path.parent()
                    && let Ok(rd) = std::fs::read_dir(dir)
                {
                    let names: Vec<String> = rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
                    for name in expired(&names, date) {
                        let _ = std::fs::remove_file(dir.join(name));
                    }
                }
            }
            let fresh = std::fs::metadata(&path).map(|md| md.len() == 0).unwrap_or(true);
            let mut text = String::new();
            if fresh {
                text.push('\u{feff}');
                text.push_str(&head);
            }
            text.push_str(&body);
            let file = std::fs::OpenOptions::new().create(true).append(true).open(&path);
            let written = file.and_then(|mut f| {
                f.write_all(text.as_bytes()).inspect_err(|_| {
                    // a header cut short (a full drive) would make the file useless: it is left empty, to be used again
                    if fresh {
                        let _ = f.set_len(0);
                    }
                })
            });
            if written.is_ok() {
                (self.last, self.retry_at) = (Some(now), None);
                return;
            }
            self.open = None;
        }
        self.retry_at = Some(now + RETRY);
    }
}

/// Documents\PulseTray Logs.
#[cfg(windows)]
pub fn folder() -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Documents, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Documents, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(|d| PathBuf::from(d).join(FOLDER))
    }
}

#[cfg(not(windows))]
pub fn folder() -> Option<PathBuf> {
    None
}

/// The local date and time now: ("YYYY-MM-DD", "HH:MM:SS").
#[cfg(windows)]
pub fn local_now() -> (String, String) {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    (format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay), format!("{:02}:{:02}:{:02}", t.wHour, t.wMinute, t.wSecond))
}

#[cfg(not(windows))]
pub fn local_now() -> (String, String) {
    (String::new(), String::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fps::FpsReading;
    use crate::metrics::GpuNow;

    fn sample() -> Metrics {
        let mut m = Metrics {
            cpu_cores: 12,
            cpu_usage: 37.25,
            cpu_freq_mhz: 5412,
            cpu_temp_c: Some(71.46),
            cpu_power_w: None,
            mem_total: 32 << 30,
            mem_used: 12 << 30,
            commit_limit: 100,
            commit_used: 45,
            disk_read: 3.0 * 1048576.0,
            net_down: 2048.0,
            ..Default::default()
        };
        let mut g = GpuNow { name: "NVIDIA GeForce RTX 4070".into(), usage: 99.0, vram_total: 12 << 30, vram_used: 6 << 30, ..Default::default() };
        g.sensors.temp_c = Some(66.0);
        g.sensors.limit_reasons = Some(vec!["power"]);
        g.sensors.limit_source = Some("driver");
        m.gpus = vec![g];
        m.cpu_limit_reasons = Some(vec![]);
        m.cpu_limit_source = Some("smu");
        m.fps = Some(FpsReading { fps: Some(143.9), frame_ms: Some(6.9), low1: Some(98.0), app: "game, the \"sequel\"".into(), error: String::new() });
        m
    }

    #[test]
    fn a_row_has_a_cell_for_every_column_and_leaves_the_unmeasured_empty() {
        let m = sample();
        let h = header(&m, "en");
        let r = row(&m, "21:04:05");
        assert_eq!(h.len(), r.len());
        let at = |name: &str| r[h.iter().position(|x| x == name).unwrap_or_else(|| panic!("{name}"))].clone();
        assert_eq!(at("Time"), "21:04:05");
        assert_eq!(at("CPU (%)"), "37.2");
        assert_eq!(at("CPU temperature (°C)"), "71.5");
        assert_eq!(at("CPU power (W)"), "", "not measured: empty, not 0");
        assert_eq!(at("CPU limited by"), "none", "the SMU says nothing limits it");
        assert_eq!(at("RAM used (GB)"), "12.00");
        assert_eq!(at("RAM (%)"), "37.5");
        assert_eq!(at("Committed memory (%)"), "45.0");
        assert_eq!(at("NVIDIA GeForce RTX 4070 load (%)"), "99.0");
        assert_eq!(at("NVIDIA GeForce RTX 4070 memory used (MB)"), "6144");
        assert_eq!(at("NVIDIA GeForce RTX 4070 limited by"), "power");
        assert_eq!(at("NVIDIA GeForce RTX 4070 power (W)"), "");
        assert_eq!(at("Disk read (MB/s)"), "3.00");
        assert_eq!(at("Download (KB/s)"), "2.0");
        assert_eq!(at("1% low FPS"), "98.0");
        assert!(!h.iter().any(|x| x.starts_with("Battery")), "no battery: no battery columns");
        // an unknown limit stays empty
        let mut m2 = m.clone();
        m2.cpu_limit_reasons = None;
        m2.cpu_limit_source = None;
        assert_eq!(row(&m2, "x")[5], "");
        m2.cpu_limit_reasons = Some(vec!["power", "thermal"]);
        assert_eq!(row(&m2, "x")[5], "power+thermal");
    }

    #[test]
    fn cells_are_quoted_as_csv_wants() {
        let m = sample();
        let text = line(&row(&m, "1"));
        assert!(text.ends_with(",\"game, the \"\"sequel\"\"\"\r\n"), "{text}");
        assert_eq!(cell("plain"), "plain");
        assert_eq!(cell("a\nb"), "\"a\nb\"");
    }

    #[test]
    fn a_name_that_looks_like_a_formula_stays_text() {
        for (raw, safe) in [("=cmd|' /C calc'!A0", "'=cmd|' /C calc'!A0"), ("+1", "'+1"), ("-x.exe", "'-x.exe"), ("@SUM(A1)", "'@SUM(A1)"), ("\t=1", "'\t=1"), ("game.exe", "game.exe"), ("", "")] {
            assert_eq!(text(raw), safe, "{raw:?}");
        }
        let mut m = sample();
        m.gpus[0].name = "=HYPERLINK(\"x\")".into();
        if let Some(f) = m.fps.as_mut() {
            f.app = "@evil".into();
        }
        m.battery.present = true;
        m.battery.detail = Some(crate::battery::BatteryDetail { design_mwh: 50_000, full_mwh: 45_000, current_mwh: 36_000, cycles: 0, rate_mw: -12_500, voltage_mv: 12_100 });
        let h = header(&m, "en");
        assert!(h.iter().any(|c| c.starts_with("'=HYPERLINK")), "{h:?}");
        let r = row(&m, "1");
        assert_eq!(r.last().map(String::as_str), Some("'@evil"));
        assert!(r.contains(&"-12.5".to_string()), "numbers keep their sign: {r:?}");
    }

    #[test]
    fn the_header_speaks_the_apps_language() {
        let m = sample();
        let h = header(&m, "tr");
        assert_eq!(h[0], "Zaman");
        assert!(h.contains(&"İşlemci sıcaklığı (°C)".to_string()));
        assert!(h.contains(&"NVIDIA GeForce RTX 4070 sıcaklık (°C)".to_string()));
        assert_eq!(header(&m, "de")[0], "Time");
    }

    #[test]
    fn only_pulsetrays_own_old_logs_are_cleared() {
        assert_eq!(log_date("PulseTray 2026-12-18.csv"), Some("2026-12-18"));
        assert_eq!(log_date("PulseTray 2026-12-18 (2).csv"), Some("2026-12-18"));
        for other in ["PulseTray 2026-12-18 notes.csv", "pulsetray 2026-12-18.csv", "PulseTray 2026-12-18.xlsx", "PulseTray 2026-1-18.csv", "PulseTray 2026-12-18 ().csv", "My PulseTray 2026-12-18.csv"] {
            assert_eq!(log_date(other), None, "{other}");
        }
        let names: Vec<String> = ["PulseTray 2026-11-17.csv", "PulseTray 2026-11-18.csv", "PulseTray 2026-11-10 (3).csv", "PulseTray 2025-01-01 notes.csv", "budget.csv"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(expired(&names, "2026-12-18"), ["PulseTray 2026-11-17.csv", "PulseTray 2026-11-10 (3).csv"]);
        // a log dated after today (a clock that was set ahead) is never deleted
        let ahead: Vec<String> = ["PulseTray 2030-01-01.csv", "PulseTray 2026-12-17.csv", "PulseTray 2026-10-01.csv"].iter().map(|s| s.to_string()).collect();
        assert_eq!(expired(&ahead, "2026-12-18"), ["PulseTray 2026-10-01.csv"]);
        // today far past the newest log (a clock set ahead, or a long pause): nothing this time
        assert!(expired(&ahead[1..], "2031-06-01").is_empty());
        assert!(expired(&ahead[1..], "2027-01-17").is_empty(), "31 days after the newest");
        assert_eq!(expired(&ahead[1..], "2027-01-16"), ["PulseTray 2026-10-01.csv"], "30 days after: as usual");
        assert_eq!(day_number("1970-01-01"), Some(0));
        assert_eq!(day_number("2026-03-01").unwrap() - day_number("2026-02-28").unwrap(), 1);
        assert_eq!(day_number("2024-03-01").unwrap() - day_number("2024-02-28").unwrap(), 2, "a leap year");
        assert_eq!(day_number("2026-13-01"), None);
    }

    #[test]
    fn rows_go_to_the_days_file_at_their_interval_and_a_new_column_set_gets_its_own() {
        let dir = std::env::temp_dir().join(format!("pt_csvlog_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut l = Logger::new(Some(dir.clone()));
        let cfg = Config { on: true, every: 5 };
        let m = sample();
        let t0 = Instant::now();
        l.tick(cfg, &m, "en", "2026-12-18", "10:00:00", t0);
        l.tick(cfg, &m, "en", "2026-12-18", "10:00:02", t0 + Duration::from_secs(2)); // too soon
        l.tick(cfg, &m, "en", "2026-12-18", "10:00:05", t0 + Duration::from_millis(4600)); // a tick early: due
        let file = dir.join("PulseTray 2026-12-18.csv");
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.starts_with("\u{feff}Time,CPU (%)"), "{text}");
        assert_eq!(text.lines().count(), 3, "the header and two rows");
        assert!(text.contains("\r\n10:00:05,"));
        // a restart the same day appends to the same file, without a second header
        let mut l2 = Logger::new(Some(dir.clone()));
        l2.tick(cfg, &m, "en", "2026-12-18", "11:00:00", t0);
        assert_eq!(std::fs::read_to_string(&file).unwrap().lines().count(), 4);
        // a GPU fewer: other columns, another file of the same day
        let mut m2 = m.clone();
        m2.gpus.clear();
        l2.tick(cfg, &m2, "en", "2026-12-18", "11:00:10", t0 + Duration::from_secs(10));
        let second = dir.join("PulseTray 2026-12-18 (2).csv");
        assert!(second.exists());
        assert!(!std::fs::read_to_string(&second).unwrap().contains("RTX"));
        // and back: the first file again
        l2.tick(cfg, &m, "en", "2026-12-18", "11:00:20", t0 + Duration::from_secs(20));
        assert_eq!(std::fs::read_to_string(&file).unwrap().lines().count(), 5);
        // off: nothing more is written
        l2.tick(Config { on: false, every: 5 }, &m, "en", "2026-12-18", "11:00:30", t0 + Duration::from_secs(30));
        assert_eq!(std::fs::read_to_string(&file).unwrap().lines().count(), 5);
        // the next day: its own file; a month-old log is cleared, other files are not
        std::fs::write(dir.join("PulseTray 2026-11-01.csv"), "old").unwrap();
        std::fs::write(dir.join("notes.txt"), "mine").unwrap();
        l2.tick(cfg, &m, "en", "2026-12-19", "00:00:01", t0 + Duration::from_secs(40));
        assert!(dir.join("PulseTray 2026-12-19.csv").exists());
        assert!(!dir.join("PulseTray 2026-11-01.csv").exists());
        assert!(dir.join("notes.txt").exists());
        assert!(file.exists(), "yesterday's stays");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn a_locked_file_gives_way_to_the_next_name_and_an_empty_one_is_used_again() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("pt_csvlog_lock_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (cfg, m, t0) = (Config { on: true, every: 2 }, sample(), Instant::now());
        // an empty file (a full drive left it so): used, not skipped
        let first = dir.join("PulseTray 2026-12-18.csv");
        std::fs::write(&first, "").unwrap();
        let mut l = Logger::new(Some(dir.clone()));
        l.tick(cfg, &m, "en", "2026-12-18", "10:00:00", t0);
        assert!(std::fs::read_to_string(&first).unwrap().starts_with("\u{feff}Time,"));
        assert!(!dir.join("PulseTray 2026-12-18 (2).csv").exists());
        // Excel opens it: read allowed, writing denied. The next row goes to the next name at once.
        let excel = std::fs::OpenOptions::new().read(true).write(true).share_mode(1).open(&first).unwrap();
        l.tick(cfg, &m, "en", "2026-12-18", "10:00:02", t0 + Duration::from_secs(2));
        let second = dir.join("PulseTray 2026-12-18 (2).csv");
        let text = std::fs::read_to_string(&second).unwrap();
        assert!(text.starts_with("\u{feff}Time,") && text.contains("\r\n10:00:02,"), "{text}");
        // a restart while it is still open: the locked file is skipped by its first line alone
        let mut l2 = Logger::new(Some(dir.clone()));
        l2.tick(cfg, &m, "en", "2026-12-18", "10:00:04", t0 + Duration::from_secs(4));
        assert_eq!(std::fs::read_to_string(&second).unwrap().lines().count(), 3);
        drop(excel);
        assert_eq!(std::fs::read_to_string(&first).unwrap().lines().count(), 2, "the locked file got nothing more");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn after_a_failure_it_waits_before_trying_again() {
        let base = std::env::temp_dir().join(format!("pt_csvlog_retry_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        // the folder can't be made (a file in its place)
        let dir = base.join("logs");
        std::fs::write(&dir, "in the way").unwrap();
        let (cfg, m, t0) = (Config { on: true, every: 2 }, sample(), Instant::now());
        let mut l = Logger::new(Some(dir.clone()));
        l.tick(cfg, &m, "en", "2026-12-18", "10:00:00", t0);
        assert!(!l.is_open());
        std::fs::remove_file(&dir).unwrap();
        l.tick(cfg, &m, "en", "2026-12-18", "10:00:10", t0 + Duration::from_secs(10));
        assert!(!dir.exists(), "not before RETRY");
        l.tick(cfg, &m, "en", "2026-12-18", "10:00:31", t0 + RETRY + Duration::from_secs(1));
        assert_eq!(std::fs::read_to_string(dir.join("PulseTray 2026-12-18.csv")).unwrap().lines().count(), 2);
        // the folder is looked up again whenever a file is opened: without a fixed one it is Documents' own
        let src = include_str!("csvlog.rs");
        assert!(src.contains("self.fixed.clone().or_else(folder)"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn an_unknown_interval_becomes_the_default() {
        assert_eq!(Config { on: true, every: 7 }.sanitized(), Config { on: true, every: 5 });
        assert_eq!(Config { on: true, every: 30 }.sanitized().every, 30);
    }
}

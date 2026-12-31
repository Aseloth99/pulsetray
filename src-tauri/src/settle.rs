//! The exe's name: an old GitHub download becomes `PulseTray.exe` once.
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use app_kit::updater;

/// Old GitHub downloads were saved as `PulseTray-1.0.25-portable.exe` and kept that name through every update, so the
/// file, and Windows' list of startup apps that shows it, kept naming a long-gone version. For such a name (a browser's
/// " (1)" copy suffix included): `<same folder>\PulseTray.exe`. None for any other name, which stays as the user chose it.
fn settled_path(exe: &Path) -> Option<PathBuf> {
    let name = exe.file_name()?.to_str()?.to_ascii_lowercase();
    let mut stem = name.strip_suffix(".exe")?;
    if let Some(i) = stem.rfind(" (") {
        let n = &stem[i + 2..];
        if n.len() > 1 && n.ends_with(')') && n[..n.len() - 1].bytes().all(|c| c.is_ascii_digit()) {
            stem = &stem[..i];
        }
    }
    let ver = stem.strip_prefix("pulsetray-")?.strip_suffix("-portable")?;
    let versioned = ver.starts_with(|c: char| c.is_ascii_digit()) && ver.bytes().all(|c| c.is_ascii_digit() || c == b'.');
    versioned.then(|| exe.with_file_name("PulseTray.exe"))
}

/// A versioned file name moves to `PulseTray.exe` (see `settled_path`) unless that name is taken, and the start-at-login
/// entry follows when it pointed at the old name. Returns where the exe is now; on any failure the old name stays and
/// everything works as before.
fn settle_name(exe: &Path, identifier: &str) -> PathBuf {
    let Some(target) = settled_path(exe) else { return exe.to_path_buf() };
    if target.exists() || std::fs::rename(exe, &target).is_err() {
        return exe.to_path_buf();
    }
    #[cfg(windows)]
    crate::autostart::follow_rename(identifier, exe, &target);
    #[cfg(not(windows))]
    let _ = identifier;
    target
}

/// A copy still named like an old GitHub download (see `settled_path`) takes the plain name once, at a normal start of
/// the only running instance (called from `setup`), not during an update's probation (which counts the starts of this
/// very file). A live test that keeps the build off the registry still renames
/// the file; only the start-at-login entry is left alone (`follow_rename`).
/// Returns the new path; the caller starts it (`restart_args`) and exits, so nothing keeps running from the old name.
pub fn settle_at_start(identifier: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    settled_path(&exe)?;
    if updater::on_probation(&exe) {
        return None;
    }
    let now = settle_name(&exe, identifier);
    (now != exe).then_some(now)
}

/// The same start again (from the new name, or as administrator): this process's arguments and `--wait-pid <pid>`, so the
/// single-instance guard does not hand the new start back to us. An older `--wait-pid` pair is dropped, and an update that
/// was told about once (`--updated`) is not told again.
pub fn restart_args(args: &[String], pid: u32) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len() + 2);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--wait-pid" || a == "--updated" {
            it.next();
            continue;
        }
        out.push(a.clone());
    }
    out.extend(["--wait-pid".to_string(), pid.to_string()]);
    out
}

/// The web views of the PulseTray that started this one (`--wait-pid`) end a moment after it. They hold the folder ours
/// need, and an administrator's do not come up next to an ordinary user's.
pub fn wait_for_its_web_views() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(pid) = updater::arg_value(&args, "--wait-pid").and_then(|p| p.parse().ok()) {
        wait_until_gone(pid, Duration::from_secs(8), || crate::procs::list_now().unwrap_or_default());
    }
}

/// Whether they were gone in time. `root` itself may still be there: `wait_for_previous_instance` gave it its time.
fn wait_until_gone(root: u32, limit: Duration, list: impl Fn() -> Vec<(u32, u32, i64, String)>) -> bool {
    let begun = Instant::now();
    loop {
        if crate::procs::web_views(&list(), root).is_empty() {
            return true;
        }
        if begun.elapsed() >= limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_start_waits_for_the_old_ones_web_views() {
        use std::cell::Cell;
        let rounds = &Cell::new(0);
        // ours to wait for: 11 and what it started. Not another program's (31), nor a browser opened from the panel (12).
        let list = |left: u32| {
            move || {
                let all = [(11, 10, 5, "msedgewebview2.exe"), (12, 10, 6, "chrome.exe"), (21, 11, 6, "msedgewebview2.exe"), (31, 30, 1, "msedgewebview2.exe")];
                rounds.set(rounds.get() + 1);
                let gone = rounds.get() > left;
                all.iter().filter(|p| !gone || p.0 == 12 || p.0 == 31).map(|p| (p.0, p.1, p.2, p.3.to_string())).collect::<Vec<_>>()
            }
        };
        assert!(wait_until_gone(10, Duration::from_secs(5), list(2)));
        assert_eq!(rounds.get(), 3);
        assert!(!wait_until_gone(10, Duration::ZERO, list(9)));
    }

    #[test]
    fn a_restart_from_the_new_name_keeps_the_arguments() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(restart_args(&s(&["--minimized"]), 42), s(&["--minimized", "--wait-pid", "42"]));
        assert_eq!(restart_args(&s(&[]), 7), s(&["--wait-pid", "7"]));
        assert_eq!(restart_args(&s(&["--wait-pid", "1", "--updated", "1.4.0", "--minimized"]), 9), s(&["--minimized", "--wait-pid", "9"]));
    }

    #[test]
    fn only_the_old_versioned_download_name_settles_to_pulsetray_exe() {
        let dir = Path::new(r"C:\Users\x\Downloads");
        let settled = Some(dir.join("PulseTray.exe"));
        for name in ["PulseTray-1.0.25-portable.exe", "pulsetray-1.0.9-PORTABLE.EXE", "PulseTray-1.0.25-portable (1).exe"] {
            assert_eq!(settled_path(&dir.join(name)), settled, "{name}");
        }
        for name in [
            "PulseTray.exe",
            "pulsetray.exe",
            "PulseTray (1).exe",
            "PulseTray-portable.exe",
            "PulseTray-beta-portable.exe",
            "PulseTray-1.0.25-portable (x).exe",
            "PulseTray-1.0.25.exe",
            "Monitor-1.0.25-portable.exe",
            "PulseTray-1.0.25-portable.exe.old",
        ] {
            assert_eq!(settled_path(&dir.join(name)), None, "{name}");
        }
    }

    #[test]
    fn a_versioned_exe_moves_to_the_plain_name() {
        let dir = std::env::temp_dir().join(format!("pt_settle_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("PulseTray-1.0.25-portable.exe");
        std::fs::write(&exe, b"new").unwrap();
        // A test identifier: the registry is not touched (no entry with this name exists).
        let now = settle_name(&exe, "com.pulsetray.settletest");
        assert_eq!(now, dir.join("PulseTray.exe"));
        assert_eq!(std::fs::read(&now).unwrap(), b"new");
        assert!(!exe.exists());

        // The plain name is taken (another copy lives there): nothing moves.
        let exe2 = dir.join("PulseTray-1.0.26-portable.exe");
        std::fs::write(&exe2, b"newer").unwrap();
        assert_eq!(settle_name(&exe2, "com.pulsetray.settletest"), exe2);
        assert_eq!(std::fs::read(dir.join("PulseTray.exe")).unwrap(), b"new");
        // A name the user chose stays.
        let own = dir.join("Sistem.exe");
        std::fs::write(&own, b"x").unwrap();
        assert_eq!(settle_name(&own, "com.pulsetray.settletest"), own);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

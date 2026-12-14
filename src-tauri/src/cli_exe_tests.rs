//! The command line end to end, with the built exe (Windows). These tests only run when `PT_CLI_EXE` points at a
//! built release `pulsetray.exe` (the window-subsystem build users get); otherwise each one returns at once:
//!
//!     set PT_CLI_EXE=<target dir>\release\pulsetray.exe
//!     cargo test cli_exe -- --test-threads=1 --nocapture
//!
//! Checked: ASCII JSON lines on a pipe, the exit codes and a quick exit; the `--result` file; a reader that stops
//! early (a finite watch with a result file finishes, an endless one stops); a call from a terminal writes to the
//! terminal's console; Ctrl+C in a terminal stops it cleanly, also with the
//! output redirected to a file; it runs next to an open PulseTray without touching it (that one's visible windows stay
//! as they were); a copy named "...Katılımsız..." installs nothing; the running exe shows no window, loads no WebView2
//! and starts no other process.
//!
//! Terminal checks need a console nobody sees: this test binary starts itself (CREATE_NO_WINDOW) as a helper that owns
//! a hidden console (`helper_entry`) and runs the exe in it. Nothing appears on the desktop, nothing is written to the
//! registry, and nothing goes over the network.

#![cfg(windows)]

use serde_json::{Value, json};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, HMODULE, HWND, LPARAM, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows::Win32::System::Console::{
    COORD, CONSOLE_SCREEN_BUFFER_INFO, CTRL_C_EVENT, GenerateConsoleCtrlEvent, GetConsoleCP, GetConsoleScreenBufferInfo,
    ReadConsoleOutputCharacterW, SetConsoleCtrlHandler, SetConsoleScreenBufferSize,
};
use windows::Win32::System::ProcessStatus::{EnumProcessModulesEx, GetModuleBaseNameW, LIST_MODULES_ALL};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CreateProcessW, DETACHED_PROCESS, GetExitCodeProcess, OpenProcess, PROCESS_CREATION_FLAGS,
    PROCESS_INFORMATION, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ, STARTF_USESTDHANDLES, STARTUPINFOW,
    STARTUPINFOW_FLAGS, TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetClassNameW, GetWindowThreadProcessId, IsWindowVisible};
use windows::core::{BOOL, PCWSTR, PWSTR, w};

const HELPER_MODE: &str = "PT_CLI_HELPER";
const HELPER_REPORT: &str = "PT_CLI_HELPER_REPORT";
const HELPER_ARGS: &str = "PT_CLI_HELPER_ARGS";

/// The built exe, or `None` (the test is skipped).
fn exe() -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os("PT_CLI_EXE").filter(|v| !v.is_empty())?);
    if path.is_file() {
        Some(path)
    } else {
        eprintln!("PT_CLI_EXE does not point at a file: {}", path.display());
        None
    }
}

macro_rules! exe_or_skip {
    () => {
        match exe() {
            Some(e) => e,
            None => {
                eprintln!("skipped: set PT_CLI_EXE to the built pulsetray.exe");
                return;
            }
        }
    };
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pulsetray-cli-exe-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

struct Ran {
    code: i32,
    raw: Vec<u8>,
    lines: Vec<Value>,
    seconds: f64,
}

/// Runs the exe with stdout on a pipe (the way an agent calls it), no window, stdin closed.
fn run_piped(exe: &Path, args: &[&str]) -> Ran {
    run_piped_env(exe, args, &[])
}

fn run_piped_env(exe: &Path, args: &[&str], env: &[(&str, &Path)]) -> Ran {
    let t0 = Instant::now();
    let mut cmd = Command::new(exe);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).creation_flags(CREATE_NO_WINDOW.0);
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("the exe starts");
    let text = String::from_utf8(out.stdout.clone()).expect("stdout is UTF-8");
    let lines = text.lines().map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("not JSON ({e}): {l}"))).collect();
    Ran { code: out.status.code().unwrap_or(-1), raw: out.stdout, lines, seconds: t0.elapsed().as_secs_f64() }
}

fn result_of(r: &Ran) -> &Value {
    let results: Vec<&Value> = r.lines.iter().filter(|l| l.get("ok").is_some()).collect();
    assert_eq!(results.len(), 1, "exactly one result line: {:?}", String::from_utf8_lossy(&r.raw));
    assert!(r.lines.last().unwrap().get("ok").is_some(), "the result line comes last");
    results[0]
}

// ------------------------------------------------------------------------------------------------- pipe

#[test]
fn cli_exe_version_is_one_ascii_lf_line_and_quick() {
    let exe = exe_or_skip!();
    let r = run_piped(&exe, &["--cli", "version"]);
    assert_eq!(r.code, 0);
    assert_eq!(r.raw.last(), Some(&b'\n'));
    assert!(!r.raw.contains(&b'\r'), "LF line ends only");
    assert!(r.raw.is_ascii());
    assert_eq!(r.lines.len(), 1);
    assert_eq!(r.lines[0], json!({"ok": true, "command": "version", "app": "PulseTray", "version": env!("CARGO_PKG_VERSION")}));
    // Usually a few tens of ms; the limit leaves room for a busy PC or a virus scan of a freshly built exe.
    assert!(r.seconds < 10.0, "took {:.2} s", r.seconds);
    eprintln!("version: {:.2} s", r.seconds);
}

#[test]
fn cli_exe_help_and_exit_codes() {
    let exe = exe_or_skip!();
    let r = run_piped(&exe, &["--cli", "help"]);
    assert_eq!(r.code, 0);
    let names: Vec<&str> = result_of(&r)["commands"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["snapshot", "watch", "processes", "help", "version"]);
    for (args, code, error) in [
        (&["--cli"][..], 2, "missing_command"),
        (&["--cli", "nope"][..], 2, "unknown_command"),
        (&["--cli", "snapshot", "--interval", "abc"][..], 2, "invalid_value"),
        (&["--cli", "processes", "--sort", "name"][..], 2, "invalid_value"),
        (&["--cli", "watch", "--bogus"][..], 2, "unknown_option"),
    ] {
        let r = run_piped(&exe, args);
        assert_eq!(r.code, code, "{args:?}");
        assert_eq!(result_of(&r)["error"]["code"], error, "{args:?}");
        assert!(r.seconds < 10.0, "{args:?} took {:.2} s", r.seconds);
    }
}

#[test]
fn cli_exe_snapshot_and_its_result_file() {
    let exe = exe_or_skip!();
    let dir = scratch("snapshot");
    let file = dir.join("anlık görüntü.json");
    let r = run_piped(&exe, &["--cli", "snapshot", "--top", "3", "--result", file.to_str().unwrap()]);
    assert_eq!(r.code, 0, "{}", String::from_utf8_lossy(&r.raw));
    assert!(r.raw.is_ascii());
    let res = result_of(&r);
    assert_eq!(res["command"], "snapshot");
    assert!(res["cpu"]["usage_percent"].is_number());
    assert!(res["memory"]["total_bytes"].as_u64().unwrap() > 0);
    assert!(!res["disks"]["volumes"].as_array().unwrap().is_empty());
    assert!(res["top_processes"]["ram"].as_array().unwrap().len() <= 3);
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(&saved, res, "the file holds the same result");
    assert!(r.seconds < 10.0, "took {:.2} s", r.seconds);
    eprintln!(
        "snapshot: {:.2} s, {} bytes; cpu {} %, cpu temp {} ({}), drives {}, gpus {}, os {}",
        r.seconds,
        r.raw.len(),
        res["cpu"]["usage_percent"],
        res["cpu"]["temperature_c"],
        res["cpu"]["temperature_source"],
        res["disks"]["drives"].as_array().unwrap().len(),
        res["gpus"].as_array().unwrap().len(),
        res["system"]["os"]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cli_exe_processes_sorted_by_ram() {
    let exe = exe_or_skip!();
    let r = run_piped(&exe, &["--cli", "processes", "--sort", "ram", "--top", "5"]);
    assert_eq!(r.code, 0);
    let list = result_of(&r)["processes"].as_array().unwrap().clone();
    assert_eq!(list.len(), 5);
    let ram: Vec<u64> = list.iter().map(|p| p["ram_bytes"].as_u64().unwrap()).collect();
    assert!(ram.windows(2).all(|w| w[0] >= w[1]), "{ram:?}");
    assert!(r.seconds < 10.0, "took {:.2} s", r.seconds);
}

/// Starts a watch on a pipe, reads its first line and closes the pipe (like `| Select-Object -First 1`); returns the
/// exit code (`None`: still running after `limit`, then it is ended) and how long it ran after the reader left.
fn watch_until_the_reader_leaves(exe: &Path, args: &[&str], limit: Duration) -> (Option<i32>, f64) {
    let mut child = Command::new(exe)
        .args(["--cli", "watch", "--interval", "0.3", "--top", "0"])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()
        .unwrap();
    let mut first = String::new();
    {
        use std::io::BufRead;
        let mut reader = std::io::BufReader::new(child.stdout.take().unwrap());
        reader.read_line(&mut first).unwrap();
        // The reader goes away here.
    }
    assert!(first.starts_with("{\"event\":\"progress\",\"stage\":\"sample\","), "{first}");
    let left = Instant::now();
    let code = wait_for(&mut child, limit);
    (code, left.elapsed().as_secs_f64())
}

/// A finite watch with a result file runs to its end without a reader; without one, or endless, it stops with
/// `output_closed` instead of measuring for nobody (an endless one would otherwise never end).
#[test]
fn cli_exe_when_the_reader_stops_early() {
    let exe = exe_or_skip!();
    let dir = scratch("reader");
    let file = dir.join("r.json");
    let saved = || serde_json::from_str::<Value>(&std::fs::read_to_string(&file).unwrap()).unwrap();
    // Short and finite, with --result: every sample is taken, it exits normally and the file has the summary.
    let (code, _) = watch_until_the_reader_leaves(&exe, &["--count", "4", "--result", file.to_str().unwrap()], Duration::from_secs(20));
    assert_eq!(code, Some(0), "it ran to its end and exited normally");
    assert_eq!((saved()["ok"].as_bool(), saved()["samples"].as_u64()), (Some(true), Some(4)), "{}", saved());
    // Finite without --result: nobody would ever see the rest.
    let (code, _) = watch_until_the_reader_leaves(&exe, &["--count", "50"], Duration::from_secs(20));
    assert_eq!(code, Some(1), "stopped with output_closed rather than taking 50 samples");
    // Endless: stops soon after the reader left, and says so in the result file.
    let (code, after) = watch_until_the_reader_leaves(&exe, &["--count", "0", "--result", file.to_str().unwrap()], Duration::from_secs(20));
    assert_eq!(code, Some(1), "an endless watch without a reader must end");
    let r = saved();
    assert_eq!(r["error"]["code"], "output_closed", "{r}");
    assert!(r["samples"].as_u64().unwrap() >= 1, "{r}");
    eprintln!("reader gone: endless watch ended {after:.2} s later with {} samples", r["samples"]);
    let _ = std::fs::remove_dir_all(&dir);
}

fn wait_for(child: &mut std::process::Child, limit: Duration) -> Option<i32> {
    let until = Instant::now() + limit;
    while Instant::now() < until {
        if let Some(s) = child.try_wait().unwrap() {
            return s.code();
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    None
}

// ------------------------------------------------------------------------------------------------- isolation

/// Visible windows of the given processes: (pid, class).
fn visible_windows(pids: &[u32]) -> Vec<(u32, String)> {
    windows_of(pids).into_iter().filter(|w| w.2).map(|w| (w.0, w.1)).collect()
}

/// Every top-level window of the given processes: (pid, class, visible).
fn windows_of(pids: &[u32]) -> Vec<(u32, String, bool)> {
    struct Search<'a> {
        pids: &'a [u32],
        found: Vec<(u32, String, bool)>,
    }
    unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let search = unsafe { &mut *(lparam.0 as *mut Search) };
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid as *mut u32)) };
        if search.pids.contains(&pid) {
            let mut class = [0u16; 256];
            let n = unsafe { GetClassNameW(hwnd, &mut class) }.max(0) as usize;
            let visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
            search.found.push((pid, String::from_utf16_lossy(&class[..n]), visible));
        }
        BOOL(1)
    }
    let mut search = Search { pids, found: Vec::new() };
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut search as *mut Search as isize)) };
    search.found
}

/// The DLLs loaded in a process (lowercase names).
fn modules(pid: u32) -> Vec<String> {
    let Ok(process) = (unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid) }) else { return Vec::new() };
    let mut mods = vec![HMODULE::default(); 2048];
    let mut needed = 0u32;
    let size = (mods.len() * std::mem::size_of::<HMODULE>()) as u32;
    let mut names = Vec::new();
    if unsafe { EnumProcessModulesEx(process, mods.as_mut_ptr(), size, &mut needed, LIST_MODULES_ALL) }.is_ok() {
        let count = (needed as usize / std::mem::size_of::<HMODULE>()).min(mods.len());
        for m in &mods[..count] {
            let mut buf = [0u16; 260];
            let n = unsafe { GetModuleBaseNameW(process, Some(*m), &mut buf) } as usize;
            names.push(String::from_utf16_lossy(&buf[..n]).to_lowercase());
        }
    }
    let _ = unsafe { CloseHandle(process) };
    names
}

/// Other PulseTray processes (the one the user has open, say).
fn other_pulsetrays(except: u32) -> Vec<u32> {
    crate::procs::list_now()
        .unwrap_or_default()
        .into_iter()
        .filter(|p| {
            let name = p.3.to_lowercase();
            // Not this test binary (pulsetray_lib-<hash>.exe) and its helpers.
            p.0 != except && name.starts_with("pulsetray") && !name.starts_with("pulsetray_lib") && name.ends_with(".exe")
        })
        .map(|p| p.0)
        .collect()
}

#[test]
fn cli_exe_running_shows_no_window_loads_no_webview2_starts_nothing_and_leaves_an_open_pulsetray_alone() {
    let exe = exe_or_skip!();
    let open = other_pulsetrays(std::process::id());
    let before = visible_windows(&open);
    let mut child = Command::new(&exe)
        .args(["--cli", "watch", "--interval", "0.5", "--count", "6", "--top", "0"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()
        .unwrap();
    let pid = child.id();
    let mut lines = Vec::new();
    let mut seen = None;
    {
        use std::io::BufRead;
        let reader = std::io::BufReader::new(child.stdout.take().unwrap());
        for line in reader.lines() {
            let line = line.unwrap();
            if seen.is_none() && line.contains("\"stage\":\"sample\"") {
                // Running and measuring: look at it now.
                let mods = modules(pid);
                let wins = windows_of(&[pid]);
                let kids: Vec<(u32, String)> = crate::procs::list_now()
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|p| p.1 == pid)
                    .map(|p| (p.0, p.3))
                    .collect();
                seen = Some((mods, wins, kids));
            }
            lines.push(serde_json::from_str::<Value>(&line).unwrap());
        }
    }
    assert_eq!(wait_for(&mut child, Duration::from_secs(20)), Some(0));
    let (mods, wins, kids) = seen.expect("a sample line came");
    assert!(mods.len() > 5, "modules were listed: {mods:?}");
    let web: Vec<&String> = mods.iter().filter(|m| m.contains("webview") || m.contains("msedge") || m.contains("embeddedbrowser")).collect();
    assert!(web.is_empty(), "WebView2 was loaded: {web:?}");
    assert!(wins.iter().all(|w| !w.2), "a visible window: {wins:?}");
    assert!(wins.is_empty(), "the command line created windows (even hidden): {wins:?}");
    assert!(kids.is_empty(), "the command line started processes: {kids:?}");
    assert_eq!(lines.len(), 7);
    assert_eq!(lines[6]["samples"], 6);
    // The open PulseTray was not contacted: its visible windows (panel, menu, mini gauge) are as they were.
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(visible_windows(&open), before, "an open PulseTray changed what it shows");
    eprintln!(
        "isolation: {} modules, no WebView2, no windows, no child processes; open PulseTray processes alongside: {:?}",
        mods.len(),
        open
    );
}

#[test]
fn cli_exe_a_katilimsiz_named_copy_installs_nothing() {
    let exe = exe_or_skip!();
    let dir = scratch("katilimsiz");
    let copy = dir.join("PulseTray-Katılımsız.exe");
    std::fs::copy(&exe, &copy).unwrap();
    // If the unattended install ever ran here, it would go to this sandbox (tektik.rs), not to the real folders.
    let sandbox = dir.join("kok");
    std::fs::create_dir_all(&sandbox).unwrap();
    let real = std::env::var_os("LOCALAPPDATA").map(|l| PathBuf::from(l).join("Programs").join("PulseTray"));
    let stamp = |p: &Option<PathBuf>| p.as_ref().and_then(|p| std::fs::metadata(p).ok()).and_then(|m| m.modified().ok());
    let real_before = stamp(&real);
    for args in [&["--cli", "version"][..], &["--cli", "processes", "--top", "1"][..]] {
        let r = run_piped_env(&copy, args, &[("TEKTIK_TEST_KOK", sandbox.as_path())]);
        assert_eq!(r.code, 0, "{args:?}: {}", String::from_utf8_lossy(&r.raw));
        assert_eq!(result_of(&r)["ok"], true);
    }
    std::thread::sleep(Duration::from_millis(300));
    let left: Vec<_> = std::fs::read_dir(&sandbox).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert!(left.is_empty(), "the install ran: {left:?}");
    assert_eq!(stamp(&real), real_before, "the real install folder changed");
    let still: Vec<_> = crate::procs::list_now()
        .unwrap_or_default()
        .into_iter()
        .filter(|p| p.3.to_lowercase().contains("katılımsız") || p.3.to_lowercase().contains("katilimsiz"))
        .collect();
    assert!(still.is_empty(), "a copy kept running: {still:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

// ------------------------------------------------------------------------------------------------- terminal

/// Runs `mode` in a helper (this test binary) that owns a hidden console, and returns its report.
fn helper(mode: &str, exe: &Path, args: &[&str]) -> Value {
    helper_with(mode, exe, args, CREATE_NO_WINDOW)
}

/// The same with other creation flags: `DETACHED_PROCESS` gives a helper without any console (and no window).
fn helper_with(mode: &str, exe: &Path, args: &[&str], flags: PROCESS_CREATION_FLAGS) -> Value {
    let dir = scratch(&format!("helper-{mode}"));
    let report = dir.join("report.json");
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["cli_exe_tests::helper_entry", "--exact", "--nocapture", "--test-threads=1"])
        .env(HELPER_MODE, mode)
        .env(HELPER_REPORT, &report)
        .env(HELPER_ARGS, args.join("\u{1f}"))
        .env("PT_CLI_EXE", exe)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(flags.0)
        .status()
        .unwrap();
    assert!(status.success(), "the helper failed");
    let text = std::fs::read_to_string(&report).expect("the helper wrote its report");
    let _ = std::fs::remove_dir_all(&dir);
    serde_json::from_str(&text).unwrap()
}

fn rows(report: &Value, key: &str) -> Vec<String> {
    report[key].as_array().map(|a| a.iter().filter_map(|r| r.as_str().map(String::from)).collect()).unwrap_or_default()
}

#[test]
fn cli_exe_from_a_terminal_writes_to_the_parent_console() {
    let exe = exe_or_skip!();
    let report = helper("console", &exe, &["--cli", "version"]);
    assert_eq!(report["code"], 0, "{report}");
    let json_rows: Vec<String> = rows(&report, "console").into_iter().filter(|r| r.starts_with('{')).collect();
    assert_eq!(json_rows.len(), 1, "{report}");
    let line: Value = serde_json::from_str(&json_rows[0]).unwrap();
    assert_eq!(line["command"], "version");
}

#[test]
fn cli_exe_ctrl_c_in_a_terminal_stops_cleanly() {
    let exe = exe_or_skip!();
    let report = helper("console_ctrl_c", &exe, &["--cli", "watch", "--interval", "0.3", "--count", "0", "--top", "0"]);
    assert_eq!(report["code"], 1, "{report}");
    // Without Ctrl+C an endless watch never ends (the helper gives up after 30 s); it usually stops within 0.3 s.
    assert!(report["after_ctrl_c"].as_f64().unwrap() < 10.0, "{report}");
    let results: Vec<Value> = rows(&report, "console")
        .iter()
        .filter(|r| r.starts_with("{\"ok\""))
        .map(|r| serde_json::from_str(r).unwrap())
        .collect();
    assert_eq!(results.len(), 1, "{report}");
    assert_eq!(results[0]["error"]["code"], "cancelled");
    assert!(results[0]["samples"].as_u64().unwrap() >= 1);
}

#[test]
fn cli_exe_ctrl_c_works_with_the_output_redirected_to_a_file() {
    let exe = exe_or_skip!();
    let report = helper("redirect_ctrl_c", &exe, &["--cli", "watch", "--interval", "0.3", "--count", "0", "--top", "0"]);
    assert_eq!(report["code"], 1, "{report}");
    assert_eq!(report["ascii"], true);
    assert!(report["after_ctrl_c"].as_f64().unwrap() < 10.0, "{report}");
    let lines = report["lines"].as_array().unwrap();
    let last = lines.last().unwrap();
    assert_eq!(last["error"]["code"], "cancelled");
    assert_eq!(last["samples"].as_u64().unwrap() as usize, lines.len() - 1);
}

/// Started by a scheduler or a program without a console and without redirecting it, the exe has neither stdout nor a
/// console to join: an endless watch stops at once (`output_closed`, said in the result file) instead of measuring
/// for nobody until the PC shuts down; so does a finite one without a result file; a finite one with a result file
/// runs to its end.
#[test]
fn cli_exe_without_stdout_or_console_a_watch_only_runs_for_a_result_file() {
    let exe = exe_or_skip!();
    let report = helper_with("no_output", &exe, &[], DETACHED_PROCESS);
    assert_eq!(report["helper_has_console"], false, "the scenario needs a parent without a console: {report}");
    let endless = &report["endless"];
    assert_eq!(endless["code"], 1, "{report}");
    assert_eq!(endless["file"]["error"]["code"], "output_closed", "{report}");
    assert_eq!(endless["file"]["samples"], 0, "{report}");
    assert!(endless["seconds"].as_f64().unwrap() < 10.0, "{report}");
    let unread = &report["finite_without_result"];
    assert_eq!(unread["code"], 1, "100 samples 0.3 s apart nobody sees must not be taken: {report}");
    assert!(unread["seconds"].as_f64().unwrap() < 10.0, "{report}");
    let finite = &report["finite"];
    assert_eq!(finite["code"], 0, "{report}");
    assert_eq!((finite["file"]["ok"].as_bool(), finite["file"]["samples"].as_u64()), (Some(true), Some(2)), "{report}");
}

/// Not a test of its own: the helper that `helper()` starts (in a hidden console, or without any). Does nothing in a
/// normal run.
#[test]
fn helper_entry() {
    let Ok(mode) = std::env::var(HELPER_MODE) else { return };
    let report_path = PathBuf::from(std::env::var_os(HELPER_REPORT).unwrap());
    let exe = PathBuf::from(std::env::var_os("PT_CLI_EXE").unwrap());
    let args: Vec<String> = std::env::var(HELPER_ARGS).unwrap().split('\u{1f}').map(String::from).collect();
    widen_console();
    let report = match mode.as_str() {
        // No console (DETACHED_PROCESS) and NULL standard handles for the exe: no way to any reader.
        "no_output" => {
            let folder = report_path.parent().unwrap().to_path_buf();
            let mut report = json!({ "helper_has_console": unsafe { GetConsoleCP() } != 0 });
            for (name, watch_args, with_file) in [
                ("endless", "--count 0 --interval 0.5", true),
                ("finite_without_result", "--count 100 --interval 0.3", false),
                ("finite", "--count 2 --interval 0.3", true),
            ] {
                let file = folder.join(format!("{name}.json"));
                let mut args: Vec<String> = ["--cli", "watch", "--top", "0"].iter().map(|s| s.to_string()).collect();
                args.extend(watch_args.split(' ').map(String::from));
                if with_file {
                    args.extend(["--result".to_string(), file.to_string_lossy().into_owned()]);
                }
                let t0 = Instant::now();
                let child = start(&exe, &args, STARTF_USESTDHANDLES);
                let code = child.wait(Duration::from_secs(40));
                let saved = std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
                report[name] = json!({ "code": code, "seconds": t0.elapsed().as_secs_f64(), "file": saved });
            }
            report
        }
        // Nothing redirected: the window-subsystem exe has no stdout and must join this console.
        "console" => {
            let child = start_without_handles(&exe, &args);
            let code = child.wait(Duration::from_secs(60));
            json!({ "code": code, "console": console_rows() })
        }
        // A running watch, then Ctrl+C in this console.
        "console_ctrl_c" => {
            let child = start_without_handles(&exe, &args);
            let started = poll(|| console_rows().iter().any(|r| r.contains("\"stage\":\"sample\"")));
            let sent = ctrl_c();
            let code = child.wait(Duration::from_secs(30));
            json!({ "started": started, "code": code, "after_ctrl_c": sent.elapsed().as_secs_f64(), "console": console_rows() })
        }
        // `> file` in a terminal: the lines go to the file, the console is joined for Ctrl+C only.
        "redirect_ctrl_c" => {
            let out = report_path.with_extension("jsonl");
            let file = std::fs::File::create(&out).unwrap();
            let mut child = Command::new(&exe).args(&args).stdin(Stdio::null()).stdout(file).stderr(Stdio::null()).spawn().unwrap();
            let started = poll(|| std::fs::read_to_string(&out).unwrap_or_default().contains("\"stage\":\"sample\""));
            let sent = ctrl_c();
            let code = wait_for(&mut child, Duration::from_secs(30));
            let bytes = std::fs::read(&out).unwrap();
            let lines: Vec<Value> = String::from_utf8_lossy(&bytes).lines().map(|l| serde_json::from_str(l).unwrap()).collect();
            json!({ "started": started, "code": code, "after_ctrl_c": sent.elapsed().as_secs_f64(), "ascii": bytes.is_ascii(), "lines": lines })
        }
        other => json!({ "error": format!("unknown mode {other}") }),
    };
    std::fs::write(&report_path, report.to_string()).unwrap();
}

/// Waits until `ready` (up to 30 s).
fn poll(ready: impl Fn() -> bool) -> bool {
    let until = Instant::now() + Duration::from_secs(30);
    while Instant::now() < until {
        if ready() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// Ctrl+C to every process of this (hidden) console; this helper ignores it itself.
fn ctrl_c() -> Instant {
    unsafe {
        let _ = SetConsoleCtrlHandler(None, true);
        let _ = GenerateConsoleCtrlEvent(CTRL_C_EVENT, 0);
    }
    Instant::now()
}

struct Started(PROCESS_INFORMATION);

impl Started {
    /// The exit code, or None (then the process is ended: it is our own child).
    fn wait(&self, limit: Duration) -> Option<u32> {
        let p = self.0.hProcess;
        let done = unsafe { WaitForSingleObject(p, limit.as_millis() as u32) } == WAIT_OBJECT_0;
        let code = done.then(|| {
            let mut code = 0u32;
            let _ = unsafe { GetExitCodeProcess(p, &mut code) };
            code
        });
        if !done {
            let _ = unsafe { TerminateProcess(p, 99) };
        }
        unsafe {
            let _ = CloseHandle(self.0.hThread);
            let _ = CloseHandle(p);
        }
        code
    }
}

/// CreateProcess without any standard handles and without handle inheritance: what a terminal does when it starts
/// a window-subsystem program.
fn start_without_handles(exe: &Path, args: &[String]) -> Started {
    start(exe, args, STARTUPINFOW_FLAGS(0))
}

/// `STARTF_USESTDHANDLES` (with all three left NULL): the standard handles are explicitly none at all.
fn start(exe: &Path, args: &[String], flags: STARTUPINFOW_FLAGS) -> Started {
    let quote = |s: &str| if s.contains(' ') || s.is_empty() { format!("\"{s}\"") } else { s.to_string() };
    let line = std::iter::once(quote(&exe.to_string_lossy())).chain(args.iter().map(|a| quote(a))).collect::<Vec<_>>().join(" ");
    let mut wide: Vec<u16> = line.encode_utf16().chain(Some(0)).collect();
    let si = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, dwFlags: flags, ..Default::default() };
    let mut pi = PROCESS_INFORMATION::default();
    unsafe {
        CreateProcessW(PCWSTR::null(), Some(PWSTR(wide.as_mut_ptr())), None, None, false, PROCESS_CREATION_FLAGS(0), None, PCWSTR::null(), &si, &mut pi)
    }
    .expect("the exe starts");
    Started(pi)
}

fn console_handle() -> Option<HANDLE> {
    unsafe {
        CreateFileW(
            w!("CONOUT$"),
            GENERIC_READ.0 | GENERIC_WRITE.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
    }
    .ok()
}

/// Long JSON lines stay on one row: a buffer 8000 columns wide.
fn widen_console() {
    if let Some(h) = console_handle() {
        let _ = unsafe { SetConsoleScreenBufferSize(h, COORD { X: 8000, Y: 400 }) };
        let _ = unsafe { CloseHandle(h) };
    }
}

/// The console's text up to the cursor, row by row.
fn console_rows() -> Vec<String> {
    let Some(h) = console_handle() else { return Vec::new() };
    let mut info = CONSOLE_SCREEN_BUFFER_INFO::default();
    let mut rows = Vec::new();
    if unsafe { GetConsoleScreenBufferInfo(h, &mut info) }.is_ok() {
        let width = info.dwSize.X.max(1) as usize;
        let height = info.dwCursorPosition.Y as usize + 1;
        let mut buf = vec![0u16; width * height];
        let mut read = 0u32;
        if unsafe { ReadConsoleOutputCharacterW(h, &mut buf, COORD { X: 0, Y: 0 }, &mut read) }.is_ok() {
            let text = String::from_utf16_lossy(&buf[..read as usize]);
            let chars: Vec<char> = text.chars().collect();
            rows = chars.chunks(width).map(|c| c.iter().collect::<String>().trim_end().to_string()).collect();
        }
    }
    let _ = unsafe { CloseHandle(h) };
    rows
}

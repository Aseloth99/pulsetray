//! Getting LibreHardwareMonitor (LHM) going when the user switches "Temperature and Fan Sensors" on.
//!
//! The feature is optional and off by default; PulseTray never needs LHM. Switched on, one of three things is true
//! (`decide`):
//!   * LHM already answers on the port: there is nothing to set up.
//!   * It is installed (`%LOCALAPPDATA%\LibreHardwareMonitor\LibreHardwareMonitor.exe`) but not running: the user
//!     is offered to start it. It needs administrator rights, so Windows asks (`launch`, "runas").
//!   * It is not installed: after the user confirmed it, one fixed release is downloaded from LHM's own GitHub
//!     page, checked against its known SHA-256 BEFORE anything is unpacked, unpacked next to its final place and
//!     moved there in one step, given a settings file that turns its web server on (only when it has none), and
//!     started.
//! Nothing here runs on its own: every step follows a click in Settings. Whatever fails leaves no half-written
//! install behind and comes back as a short code the UI has a text for (`SetupErr::code`).
//!
//! LHM's web server listens on every address of the PC (it has no "this PC only" choice that works), so the port
//! is kept from other devices by the Windows Firewall, which lets nothing in unless a rule says so. PulseTray
//! itself only ever asks 127.0.0.1 (lhm.rs).

use serde::Serialize;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// The one release that is ever downloaded: its address, size and SHA-256.
pub const RELEASE_URL: &str = "https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/releases/download/v0.9.6/LibreHardwareMonitor.zip";
pub const RELEASE_SIZE: u64 = 6_632_626;
pub const RELEASE_SHA256: &str = "086d9f1b5a99e643edc2cfaaac16051685b551e4c5ac0b32a57c58c0e529c001";

const FOLDER: &str = "LibreHardwareMonitor";
const EXE: &str = "LibreHardwareMonitor.exe";
const CONFIG: &str = "LibreHardwareMonitor.config";
/// What a package may unpack to (the real one: some 70 files, 20 MB).
const MAX_FILES: usize = 2000;
const MAX_UNPACKED: u64 = 512 * 1024 * 1024;

/// What switching the feature on finds.
#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Setup {
    /// LHM answers: just read.
    Reachable,
    /// Installed, not answering: offer to start it.
    Installed,
    /// Not installed: offer to download and set it up.
    Missing,
}

/// An answer on the port settles it (wherever that LHM was started from); otherwise the exe decides.
pub fn decide(reachable: bool, installed: bool) -> Setup {
    if reachable {
        Setup::Reachable
    } else if installed {
        Setup::Installed
    } else {
        Setup::Missing
    }
}

#[derive(Debug, PartialEq)]
pub enum SetupErr {
    /// Another set-up is still running.
    Busy,
    /// No `%LOCALAPPDATA%`, or not Windows.
    Unsupported,
    /// The download did not arrive (no internet, the server, a time limit).
    Network(String),
    /// The downloaded file is not the expected one (it has been deleted).
    Checksum,
    /// The install folder is there already (without the program in it): never overwritten.
    Exists,
    /// The package could not be unpacked, or the program is not in it.
    Package(String),
    /// Writing to disk failed.
    Write(String),
    /// The user said no to Windows' administrator prompt.
    Declined,
    /// Windows could not start the program.
    Launch(String),
}

impl SetupErr {
    /// What the UI is told (it has one text per code).
    pub fn code(&self) -> &'static str {
        match self {
            SetupErr::Busy => "busy",
            SetupErr::Unsupported => "unsupported",
            SetupErr::Network(_) => "network",
            SetupErr::Checksum => "checksum",
            SetupErr::Exists => "exists",
            SetupErr::Package(_) => "package",
            SetupErr::Write(_) => "write",
            SetupErr::Declined => "declined",
            SetupErr::Launch(_) => "launch",
        }
    }
}

impl From<std::io::Error> for SetupErr {
    fn from(e: std::io::Error) -> Self {
        SetupErr::Write(e.to_string())
    }
}

/// `%LOCALAPPDATA%\LibreHardwareMonitor`.
pub fn install_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()).map(|base| PathBuf::from(base).join(FOLDER))
}

fn is_installed(dir: &Path) -> bool {
    dir.join(EXE).is_file()
}

/// Which of the three cases this PC is in right now (one short question to the port, one look at the disk).
pub fn state(port: u16) -> Setup {
    decide(crate::lhm::answers(port), install_dir().is_some_and(|d| is_installed(&d)))
}

// ---------------------------------------------------------------- the package

/// SHA-256 of a file, as lower-case hex.
pub fn sha256_of(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// The file must be exactly the expected one. Anything else is deleted on the spot and nothing is unpacked.
pub fn verify(path: &Path, sha256: &str) -> Result<(), SetupErr> {
    let ok = sha256_of(path).is_ok_and(|got| got.eq_ignore_ascii_case(sha256.trim()));
    if !ok {
        let _ = std::fs::remove_file(path);
        return Err(SetupErr::Checksum);
    }
    Ok(())
}

/// The release, straight into `dest` (https only, also after GitHub's redirect; never more than `max` bytes).
fn download(url: &str, dest: &Path, max: u64) -> Result<(), SetupErr> {
    let net = |e: &dyn std::fmt::Display| SetupErr::Network(e.to_string());
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_recv_body(Some(Duration::from_secs(5 * 60)))
        .max_redirects(5)
        .user_agent("PulseTray")
        .build()
        .into();
    let mut resp = agent.get(url).call().map_err(|e| net(&e))?;
    if resp.status().as_u16() != 200 {
        return Err(SetupErr::Network(format!("HTTP {}", resp.status().as_u16())));
    }
    let mut file = std::fs::File::create(dest)?;
    let mut reader = resp.body_mut().with_config().limit(max).reader();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf).map_err(|e| net(&e))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])?;
    }
    file.flush()?;
    Ok(())
}

/// Unpack every file of the package under `into`. An entry that points outside (`..`, an absolute path) or a
/// package that is far bigger than LHM's refuses the whole package.
fn unpack(zip_path: &Path, into: &Path) -> Result<(), SetupErr> {
    let bad = |e: &dyn std::fmt::Display| SetupErr::Package(e.to_string());
    let mut archive = zip::ZipArchive::new(std::fs::File::open(zip_path)?).map_err(|e| bad(&e))?;
    if archive.len() > MAX_FILES {
        return Err(SetupErr::Package("too many files".into()));
    }
    let mut left = MAX_UNPACKED;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| bad(&e))?;
        let Some(rel) = entry.enclosed_name() else {
            return Err(SetupErr::Package("a file outside the folder".into()));
        };
        let target = into.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&target)?;
            continue;
        }
        if entry.is_symlink() {
            return Err(SetupErr::Package("a link".into()));
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut out = std::fs::File::create(&target)?;
        let written = std::io::copy(&mut (&mut entry).take(left + 1), &mut out).map_err(|e| bad(&e))?;
        if written > left {
            return Err(SetupErr::Package("too large".into()));
        }
        left -= written;
    }
    Ok(())
}

// ---------------------------------------------------------------- LHM's settings file

/// LHM's settings for a first start that suits a helper in the background: its web server on (on `port`), started
/// minimized, minimized and closed to the tray. No `listenerIp`: LHM only accepts one of the PC's own network
/// addresses there and listens on all of them otherwise, which is its default anyway.
pub fn config_xml(port: u16) -> String {
    let add = |key: &str, value: &str| format!("    <add key=\"{key}\" value=\"{value}\" />\r\n");
    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n<configuration>\r\n  <appSettings>\r\n");
    xml += &add("listenerPort", &port.to_string());
    for key in ["runWebServerMenuItem", "startMinMenuItem", "minTrayMenuItem", "minCloseMenuItem"] {
        xml += &add(key, "true");
    }
    xml += "  </appSettings>\r\n</configuration>\r\n";
    xml
}

/// Writes the settings file into `dir` unless there is one: a file that exists (the package's, the user's) is
/// never touched. True = written.
pub fn write_config_if_missing(dir: &Path, port: u16) -> std::io::Result<bool> {
    match std::fs::OpenOptions::new().write(true).create_new(true).open(dir.join(CONFIG)) {
        Ok(mut file) => file.write_all(config_xml(port).as_bytes()).map(|()| true),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(e),
    }
}

// ---------------------------------------------------------------- putting it in place

/// Where a package is unpacked before it is moved to `dest`: next to it (the same disk, so the move is one step).
fn staging_dir(dest: &Path) -> PathBuf {
    dest.with_file_name(format!("{FOLDER}.setup-{}", std::process::id()))
}

/// A checked package -> a complete install at `dest`. Everything is prepared in a folder next to `dest` and
/// moved there in one step at the very end, so `dest` either does not exist or is complete; a `dest` that exists
/// is never written to.
pub fn install_from(zip_path: &Path, dest: &Path, port: u16) -> Result<(), SetupErr> {
    if dest.exists() {
        return Err(SetupErr::Exists);
    }
    let staging = staging_dir(dest);
    // what an earlier attempt of this very process may have left
    let _ = std::fs::remove_dir_all(&staging);
    let prepared = (|| {
        std::fs::create_dir_all(&staging)?;
        unpack(zip_path, &staging)?;
        if !is_installed(&staging) {
            return Err(SetupErr::Package(format!("{EXE} is not in the package")));
        }
        write_config_if_missing(&staging, port)?;
        if dest.exists() {
            return Err(SetupErr::Exists);
        }
        std::fs::rename(&staging, dest)?;
        Ok(())
    })();
    if prepared.is_err() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    prepared
}

/// One set-up at a time (a second click while the first one downloads).
static RUNNING: AtomicBool = AtomicBool::new(false);

struct Running;

impl Running {
    fn claim() -> Result<Self, SetupErr> {
        if RUNNING.swap(true, Ordering::SeqCst) {
            return Err(SetupErr::Busy);
        }
        Ok(Running)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.store(false, Ordering::SeqCst);
    }
}

/// "Download and Set Up": download, check, unpack, put in place, start. `around_prompt(true / false)` is called
/// right before and after Windows' administrator prompt (the popup must not close for it).
pub fn install(port: u16, around_prompt: impl Fn(bool)) -> Result<(), SetupErr> {
    let _running = Running::claim()?;
    let dest = install_dir().ok_or(SetupErr::Unsupported)?;
    // Before a single byte is downloaded: a folder that is there is not ours to fill.
    if dest.exists() {
        return Err(SetupErr::Exists);
    }
    let zip_path = std::env::temp_dir().join(format!("pulsetray-lhm-{}.zip", std::process::id()));
    let placed = download(RELEASE_URL, &zip_path, RELEASE_SIZE)
        .and_then(|()| verify(&zip_path, RELEASE_SHA256))
        .and_then(|()| install_from(&zip_path, &dest, port));
    let _ = std::fs::remove_file(&zip_path);
    placed?;
    start(&dest, around_prompt)
}

/// "Start": the installed LHM, with administrator rights.
pub fn start_installed(around_prompt: impl Fn(bool)) -> Result<(), SetupErr> {
    let _running = Running::claim()?;
    let dir = install_dir().ok_or(SetupErr::Unsupported)?;
    if !is_installed(&dir) {
        return Err(SetupErr::Launch(format!("{EXE} is not there")));
    }
    start(&dir, around_prompt)
}

fn start(dir: &Path, around_prompt: impl Fn(bool)) -> Result<(), SetupErr> {
    around_prompt(true);
    let started = launch(&dir.join(EXE), dir);
    around_prompt(false);
    if started.is_ok() {
        crate::lhm::expect_soon();
    }
    started
}

/// Starts the exe elevated: Windows shows its administrator prompt and this returns once it is answered.
#[cfg(windows)]
fn launch(exe: &Path, dir: &Path) -> Result<(), SetupErr> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::GetLastError;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let wide = |p: &Path| -> Vec<u16> { p.as_os_str().encode_wide().chain(std::iter::once(0)).collect() };
    let (exe, dir) = (wide(exe), wide(dir));
    let (result, last) = unsafe {
        let r = ShellExecuteW(None, w!("runas"), PCWSTR(exe.as_ptr()), None, PCWSTR(dir.as_ptr()), SW_SHOWNORMAL);
        (r.0 as isize, GetLastError().0)
    };
    launch_result(result, last)
}

#[cfg(not(windows))]
fn launch(_exe: &Path, _dir: &Path) -> Result<(), SetupErr> {
    Err(SetupErr::Unsupported)
}

/// ShellExecute's answer: above 32 it started; "access denied" (5) or "cancelled by the user" (1223) is a "No" to
/// the administrator prompt.
fn launch_result(result: isize, last_error: u32) -> Result<(), SetupErr> {
    const SE_ERR_ACCESSDENIED: isize = 5;
    const ERROR_CANCELLED: u32 = 1223;
    if result > 32 {
        Ok(())
    } else if result == SE_ERR_ACCESSDENIED || last_error == ERROR_CANCELLED {
        Err(SetupErr::Declined)
    } else {
        Err(SetupErr::Launch(format!("ShellExecute {result}, error {last_error}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// A fresh, empty folder for one test.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pulsetray-lhmsetup-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        dir
    }

    /// A package with these files (a name ending in '/' is a folder).
    fn make_zip(path: &Path, files: &[(&str, &[u8])]) {
        let mut buf = Cursor::new(Vec::new());
        let mut w = zip::ZipWriter::new(&mut buf);
        for (name, data) in files {
            if name.ends_with('/') {
                w.add_directory(*name, zip::write::SimpleFileOptions::default()).expect("a folder entry");
            } else {
                w.start_file(*name, zip::write::SimpleFileOptions::default()).expect("a file entry");
                w.write_all(data).expect("its content");
            }
        }
        w.finish().expect("a finished zip");
        std::fs::write(path, buf.into_inner()).expect("the zip on disk");
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir).expect("a folder").flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        v.sort();
        v
    }

    #[test]
    fn three_states_and_an_answer_on_the_port_settles_it() {
        assert_eq!(decide(true, true), Setup::Reachable);
        assert_eq!(decide(true, false), Setup::Reachable, "started from somewhere else: nothing to set up");
        assert_eq!(decide(false, true), Setup::Installed);
        assert_eq!(decide(false, false), Setup::Missing);
        let texts: Vec<String> = [Setup::Reachable, Setup::Installed, Setup::Missing].iter().map(|s| serde_json::to_string(s).expect("a text")).collect();
        assert_eq!(texts, ["\"reachable\"", "\"installed\"", "\"missing\""]);
    }

    #[test]
    fn installed_means_the_exe_is_in_the_folder() {
        let dir = scratch("installed");
        assert!(!is_installed(&dir), "an empty folder is no install");
        assert!(!is_installed(&dir.join("nowhere")));
        std::fs::create_dir_all(dir.join(EXE)).expect("a folder");
        assert!(!is_installed(&dir), "a folder of that name is not the program");
        std::fs::remove_dir(dir.join(EXE)).expect("removed");
        std::fs::write(dir.join(EXE), b"MZ").expect("a file");
        assert!(is_installed(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_pinned_release_is_one_https_address_on_github_with_a_full_hash() {
        assert!(RELEASE_URL.starts_with("https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/releases/download/v0.9.6/"));
        assert!(RELEASE_URL.ends_with("/LibreHardwareMonitor.zip"));
        assert_eq!(RELEASE_SIZE, 6_632_626);
        assert_eq!(RELEASE_SHA256.len(), 64);
        assert!(RELEASE_SHA256.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
    }

    #[test]
    fn a_matching_sha256_passes_and_the_file_stays() {
        let dir = scratch("sha-ok");
        let file = dir.join("package.zip");
        std::fs::write(&file, b"abc").expect("a file");
        // the well-known SHA-256 of "abc"
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(sha256_of(&file).expect("a hash"), abc);
        assert_eq!(verify(&file, abc), Ok(()));
        assert_eq!(verify(&file, &abc.to_uppercase()), Ok(()), "hex in capitals is the same hash");
        assert!(file.exists());
        // an empty file has a hash too (and it is not that of "abc")
        std::fs::write(&file, b"").expect("emptied");
        assert_eq!(sha256_of(&file).expect("a hash"), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_wrong_sha256_fails_and_the_file_is_deleted() {
        let dir = scratch("sha-bad");
        let file = dir.join("package.zip");
        // one byte off, a truncated hash, no hash, the pinned hash for other content
        for wrong in ["ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ae", "ba7816bf", "", RELEASE_SHA256] {
            std::fs::write(&file, b"abc").expect("a file");
            assert_eq!(verify(&file, wrong), Err(SetupErr::Checksum), "{wrong:?}");
            assert!(!file.exists(), "deleted on the spot: {wrong:?}");
        }
        assert_eq!(verify(&dir.join("missing.zip"), RELEASE_SHA256), Err(SetupErr::Checksum), "no file is no match either");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_settings_file_turns_the_web_server_on_and_names_no_address() {
        let xml = config_xml(8085);
        assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"utf-8\"?>"));
        assert!(xml.contains("<configuration>") && xml.contains("<appSettings>") && xml.trim_end().ends_with("</configuration>"));
        for line in [
            "<add key=\"listenerPort\" value=\"8085\" />",
            "<add key=\"runWebServerMenuItem\" value=\"true\" />",
            "<add key=\"startMinMenuItem\" value=\"true\" />",
            "<add key=\"minTrayMenuItem\" value=\"true\" />",
            "<add key=\"minCloseMenuItem\" value=\"true\" />",
        ] {
            assert_eq!(xml.matches(line).count(), 1, "{line}");
        }
        assert_eq!(xml.matches("<add ").count(), 5);
        assert!(!xml.contains("listenerIp"), "LHM cannot listen on this PC only: no address is written");
        assert!(config_xml(9000).contains("<add key=\"listenerPort\" value=\"9000\" />"), "the port PulseTray asks");
    }

    #[test]
    fn the_settings_file_is_written_once_and_never_over_an_existing_one() {
        let dir = scratch("config");
        assert_eq!(write_config_if_missing(&dir, 8085).expect("written"), true);
        assert_eq!(std::fs::read_to_string(dir.join(CONFIG)).expect("readable"), config_xml(8085));
        // the user's own settings (another port, their window choices) stay exactly as they are
        std::fs::write(dir.join(CONFIG), "<configuration>mine</configuration>").expect("the user's file");
        assert_eq!(write_config_if_missing(&dir, 8085).expect("left alone"), false);
        assert_eq!(std::fs::read_to_string(dir.join(CONFIG)).expect("readable"), "<configuration>mine</configuration>");
        // an empty file is a file too
        std::fs::write(dir.join(CONFIG), "").expect("emptied");
        assert_eq!(write_config_if_missing(&dir, 8085).expect("left alone"), false);
        assert_eq!(std::fs::read_to_string(dir.join(CONFIG)).expect("readable"), "");
        // a folder that is not there: an error, nothing created
        assert!(write_config_if_missing(&dir.join("nowhere"), 8085).is_err());
        assert!(!dir.join("nowhere").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_package_becomes_a_complete_install_in_one_step() {
        let dir = scratch("install");
        let zip = dir.join("package.zip");
        make_zip(&zip, &[(EXE, b"MZ program"), ("LibreHardwareMonitorLib.dll", b"library"), ("de/", b""), ("de/LibreHardwareMonitor.resources.dll", b"texts")]);
        let dest = dir.join(FOLDER);
        assert_eq!(install_from(&zip, &dest, 8085), Ok(()));
        assert_eq!(names(&dest), [CONFIG, EXE, "LibreHardwareMonitorLib.dll", "de"]);
        assert_eq!(std::fs::read(dest.join(EXE)).expect("the exe"), b"MZ program");
        assert_eq!(std::fs::read(dest.join("de").join("LibreHardwareMonitor.resources.dll")).expect("a nested file"), b"texts");
        assert_eq!(std::fs::read_to_string(dest.join(CONFIG)).expect("its settings"), config_xml(8085));
        assert_eq!(names(&dir), [FOLDER, "package.zip"], "the folder it was prepared in is gone");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_settings_file_that_comes_with_the_package_is_kept() {
        let dir = scratch("own-config");
        let zip = dir.join("package.zip");
        make_zip(&zip, &[(EXE, b"MZ"), (CONFIG, b"<configuration>shipped</configuration>")]);
        let dest = dir.join(FOLDER);
        assert_eq!(install_from(&zip, &dest, 8085), Ok(()));
        assert_eq!(std::fs::read_to_string(dest.join(CONFIG)).expect("its settings"), "<configuration>shipped</configuration>");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_existing_folder_is_never_written_to() {
        let dir = scratch("exists");
        let zip = dir.join("package.zip");
        make_zip(&zip, &[(EXE, b"MZ new")]);
        let dest = dir.join(FOLDER);
        std::fs::create_dir_all(&dest).expect("the user's folder");
        std::fs::write(dest.join("notes.txt"), b"mine").expect("the user's file");
        assert_eq!(install_from(&zip, &dest, 8085), Err(SetupErr::Exists));
        assert_eq!(names(&dest), ["notes.txt"], "untouched");
        assert_eq!(names(&dir), [FOLDER, "package.zip"], "and nothing was unpacked next to it");
        // a file of that name is in the way too
        let file_dest = dir.join("a-file");
        std::fs::write(&file_dest, b"x").expect("a file");
        assert_eq!(install_from(&zip, &file_dest, 8085), Err(SetupErr::Exists));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_bad_package_leaves_nothing_behind() {
        let dir = scratch("bad");
        let dest = dir.join(FOLDER);
        let zip = dir.join("package.zip");
        // not a zip at all (an error page saved under that name)
        std::fs::write(&zip, b"<html>Not Found</html>").expect("a file");
        assert!(matches!(install_from(&zip, &dest, 8085), Err(SetupErr::Package(_))));
        // a zip without the program
        make_zip(&zip, &[("readme.txt", b"hello")]);
        assert!(matches!(install_from(&zip, &dest, 8085), Err(SetupErr::Package(_))));
        // the program only inside a sub-folder: not the layout that is expected
        make_zip(&zip, &[("LibreHardwareMonitor/LibreHardwareMonitor.exe", b"MZ")]);
        assert!(matches!(install_from(&zip, &dest, 8085), Err(SetupErr::Package(_))));
        // a file that wants out of the folder
        make_zip(&zip, &[(EXE, b"MZ"), ("../escaped.txt", b"x")]);
        assert!(matches!(install_from(&zip, &dest, 8085), Err(SetupErr::Package(_))));
        assert!(!dir.join("escaped.txt").exists() && !dir.parent().expect("a parent").join("escaped.txt").exists());
        // no package
        assert!(install_from(&dir.join("missing.zip"), &dest, 8085).is_err());
        assert_eq!(names(&dir), ["package.zip"], "no install, no half-unpacked folder");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_folder_it_is_prepared_in_sits_next_to_the_final_one() {
        let dest = Path::new("D:\\data\\local").join(FOLDER);
        let staging = staging_dir(&dest);
        assert_eq!(staging.parent(), dest.parent(), "the same disk: the move is one step");
        assert!(staging.file_name().expect("a name").to_string_lossy().starts_with("LibreHardwareMonitor.setup-"));
        assert_ne!(staging, dest);
    }

    #[test]
    fn a_declined_admin_prompt_is_told_apart_from_other_failures() {
        assert_eq!(launch_result(33, 0), Ok(()));
        assert_eq!(launch_result(42, 1223), Ok(()), "a stale error code does not undo a start");
        assert_eq!(launch_result(5, 0), Err(SetupErr::Declined));
        assert_eq!(launch_result(0, 1223), Err(SetupErr::Declined));
        assert!(matches!(launch_result(2, 2), Err(SetupErr::Launch(_))), "file not found");
        assert!(matches!(launch_result(31, 1155), Err(SetupErr::Launch(_))));
    }

    #[test]
    fn every_failure_has_a_code_for_the_ui_and_one_setup_runs_at_a_time() {
        let all = [
            SetupErr::Busy,
            SetupErr::Unsupported,
            SetupErr::Network("x".into()),
            SetupErr::Checksum,
            SetupErr::Exists,
            SetupErr::Package("x".into()),
            SetupErr::Write("x".into()),
            SetupErr::Declined,
            SetupErr::Launch("x".into()),
        ];
        let codes: Vec<&str> = all.iter().map(SetupErr::code).collect();
        assert_eq!(codes, ["busy", "unsupported", "network", "checksum", "exists", "package", "write", "declined", "launch"]);
        assert_eq!(SetupErr::from(std::io::Error::other("disk full")).code(), "write");
        // the claim is given once and comes back when its holder is done
        let first = Running::claim().expect("free");
        assert_eq!(Running::claim().err(), Some(SetupErr::Busy));
        drop(first);
        assert!(Running::claim().is_ok());
    }
}

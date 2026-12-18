#![allow(unsafe_op_in_unsafe_fn)]
//! Sensor Support's SMU helper: `PulseTraySensors.exe --sensor-smu`, a copy of PulseTray that Sensor Support's
//! set-up puts next to LibreHardwareMonitor in `%ProgramFiles%\PulseTray Sensors` and starts at boot as SYSTEM
//! with a scheduled task of its own (lhmsetup.rs). It reads an AMD Ryzen's PM table and passes the few entries
//! PulseTray needs on, unchanged, in a shared-memory section (smu.rs `FIELDS`); PulseTray itself decides what the
//! numbers mean.
//!
//! **What it does, and nothing else.**
//!   * It only runs as SYSTEM and only from that folder; anywhere else it exits at once.
//!   * It loads PawnIO's user library from PawnIO's install folder and PawnIO's signed RyzenSMU module, which the
//!     set-up took out of the checked LibreHardwareMonitor package (`RyzenSMU.bin` next to the exe). PawnIO's
//!     driver only runs signed modules; no other driver is used, nothing is installed.
//!   * It calls three of the module's functions, always the same way: `ioctl_resolve_pm_table` (the table's version
//!     and address), `ioctl_update_pm_table` (the SMU copies its table to memory) and `ioctl_read_pm_table`. No SMU
//!     command of its own, no write to any register, no setting changed. Around them it holds the `Global\Access_PCI`
//!     mutex every tool that talks to the SMU shares (LibreHardwareMonitor, HWiNFO, ZenTimings), so no two of them
//!     use the SMU's mailbox at once. When it is the first to create that mutex, everyone gets full access to it (as
//!     LibreHardwareMonitor creates it): a SYSTEM-only mutex would lock elevated tools out of it.
//!   * Once a second; nothing ever comes in from outside (the section is read-only for everyone but SYSTEM and
//!     administrators), so there is nothing a user could make it do.
//!   * The section comes first, with a status: when PawnIO or the module is missing, PawnIO refuses or the module
//!     doesn't support the CPU, the helper says so there (Settings shows why) and tries again every minute (every
//!     ten for an unsupported CPU). A second helper (the section is there already) exits at once.

use std::ffi::OsString;

/// The command-line switch (only as the first argument).
pub const FLAG: &str = "--sensor-smu";
/// The helper's file name and the module's, in Sensor Support's folder.
pub const EXE_NAME: &str = "PulseTraySensors.exe";
pub const MODULE_NAME: &str = "RyzenSMU.bin";
/// The module functions it calls (and no others).
pub const IOCTL_RESOLVE: &str = "ioctl_resolve_pm_table";
pub const IOCTL_UPDATE: &str = "ioctl_update_pm_table";
pub const IOCTL_READ: &str = "ioctl_read_pm_table";
/// One page of table: what the module reads at most (512 eight-byte cells = 1024 floats).
pub const READ_CELLS: usize = 512;
/// The mutex the SMU tools share.
pub const PCI_MUTEX: &str = "Global\\Access_PCI";
/// Everyone may read the section, only SYSTEM and administrators may change it.
pub const SECTION_SDDL: &str = "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GR;;;AU)";
/// The shared mutex, when the helper is the first to create it: everyone has full access (MUTEX_ALL_ACCESS), as
/// LibreHardwareMonitor creates it (`MutexRights.FullControl` for the world SID).
pub const MUTEX_SDDL: &str = "D:(A;;0x1F0001;;;WD)";

/// Is this process the helper? Only when the switch is the first argument.
pub fn requested(args: &[OsString]) -> bool {
    args.get(1).is_some_and(|a| a == FLAG)
}

/// The helper's run, when it was asked for (the exit code); None for every other start of PulseTray.
pub fn from_env() -> Option<i32> {
    let args: Vec<OsString> = std::env::args_os().collect();
    requested(&args).then(serve)
}

/// The table cells the module returns, as floats (each cell holds two, low half first).
pub fn cells_to_floats(cells: &[u64]) -> Vec<f32> {
    cells.iter().flat_map(|c| [f32::from_bits(*c as u32), f32::from_bits((*c >> 32) as u32)]).collect()
}

/// PawnIO's install folder from its uninstall entry, when it is a plain local path; else the default one (its
/// installer doesn't let anyone choose).
pub fn pawnio_dir(install_location: Option<&str>, program_files: &std::path::Path) -> std::path::PathBuf {
    let plain = |s: &str| {
        let b = s.as_bytes();
        b.len() >= 3 && b[0].is_ascii_alphabetic() && &s[1..3] == ":\\" && !s.contains("..") && !s.contains('/')
    };
    match install_location.map(|s| s.trim().trim_matches('"')).filter(|s| plain(s)) {
        Some(s) => std::path::PathBuf::from(s),
        None => program_files.join("PawnIO"),
    }
}

/// How long to wait before the next table: a second, longer while the SMU keeps refusing.
pub fn pause_ms(failures: u32) -> u64 {
    if failures >= 10 { 10_000 } else { 1_000 }
}

/// How long a helper that cannot read the table waits before it tries again (PawnIO may come up later at boot, or
/// be installed); a CPU the module doesn't support is asked rarely.
pub fn retry_ms(why: crate::smu::Status) -> u64 {
    if why == crate::smu::Status::OtherCpu { 600_000 } else { 60_000 }
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::c_void;
    use std::path::{Path, PathBuf};
    use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HLOCAL, HMODULE, INVALID_HANDLE_VALUE, LocalFree, WAIT_ABANDONED, WAIT_OBJECT_0};
    use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
    use windows::Win32::Security::{GetTokenInformation, IsWellKnownSid, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser, WinLocalSystemSid};
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};
    use windows::Win32::System::Memory::{CreateFileMappingW, FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, PAGE_READWRITE};
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    use windows::Win32::System::SystemInformation::GetTickCount64;
    use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcess, MUTEX_MODIFY_STATE, OpenMutexW, OpenProcessToken, ReleaseMutex, SYNCHRONIZATION_SYNCHRONIZE, WaitForSingleObject};
    use windows::core::{HRESULT, PCSTR, PCWSTR};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Does this process run as SYSTEM?
    pub fn is_system() -> bool {
        unsafe {
            let mut token = HANDLE::default();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
                return false;
            }
            let mut buf = vec![0u8; 256];
            let mut len = 0u32;
            let ok = GetTokenInformation(token, TokenUser, Some(buf.as_mut_ptr() as *mut c_void), buf.len() as u32, &mut len).is_ok();
            let _ = CloseHandle(token);
            ok && IsWellKnownSid((*(buf.as_ptr() as *const TOKEN_USER)).User.Sid, WinLocalSystemSid).as_bool()
        }
    }

    fn pawnio_location() -> Option<String> {
        unsafe {
            let key = wide(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\PawnIO");
            let name = wide("InstallLocation");
            let mut buf = [0u16; 520];
            let mut size = (buf.len() * 2) as u32;
            RegGetValueW(HKEY_LOCAL_MACHINE, PCWSTR(key.as_ptr()), PCWSTR(name.as_ptr()), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut c_void), Some(&mut size))
                .ok()
                .ok()?;
            let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            Some(String::from_utf16_lossy(&buf[..n]))
        }
    }

    type FnOpen = unsafe extern "system" fn(*mut HANDLE) -> HRESULT;
    type FnLoad = unsafe extern "system" fn(HANDLE, *const u8, usize) -> HRESULT;
    type FnExecute = unsafe extern "system" fn(HANDLE, PCSTR, *const u64, usize, *mut u64, usize, *mut usize) -> HRESULT;

    unsafe fn sym<T: Copy>(lib: HMODULE, name: &[u8]) -> Option<T> {
        let p = GetProcAddress(lib, PCSTR(name.as_ptr()))?;
        Some(std::mem::transmute_copy::<_, T>(&p))
    }

    /// One PawnIO handle with the RyzenSMU module loaded in it.
    pub struct Smu {
        handle: HANDLE,
        execute: FnExecute,
    }

    impl Smu {
        /// Err: why not (the status the section gets).
        pub fn open(dir: &Path, program_files: &Path) -> Result<Smu, crate::smu::Status> {
            use crate::smu::Status;
            let module = std::fs::read(dir.join(MODULE_NAME)).map_err(|_| Status::NoModule)?;
            if module.is_empty() || module.len() > 1 << 20 {
                return Err(Status::NoModule);
            }
            let lib_path = pawnio_dir(pawnio_location().as_deref(), program_files).join("PawnIOLib.dll");
            unsafe {
                // loaded once per process: a retry finds it loaded already
                let lib = LoadLibraryExW(PCWSTR(wide(&lib_path.to_string_lossy()).as_ptr()), None, LOAD_WITH_ALTERED_SEARCH_PATH).map_err(|_| Status::NoPawnio)?;
                let open: FnOpen = sym(lib, b"pawnio_open\0").ok_or(Status::NoPawnio)?;
                let load: FnLoad = sym(lib, b"pawnio_load\0").ok_or(Status::NoPawnio)?;
                let execute: FnExecute = sym(lib, b"pawnio_execute\0").ok_or(Status::NoPawnio)?;
                let mut handle = HANDLE::default();
                if open(&mut handle).is_err() {
                    return Err(Status::Refused);
                }
                // the module refuses to start on a CPU it doesn't know (STATUS_NOT_SUPPORTED)
                if load(handle, module.as_ptr(), module.len()).is_err() {
                    let _ = CloseHandle(handle);
                    return Err(Status::OtherCpu);
                }
                Ok(Smu { handle, execute })
            }
        }

        fn call(&self, name: &str, out: &mut [u64]) -> Result<usize, HRESULT> {
            let name = std::ffi::CString::new(name).expect("a fixed name");
            let mut written = 0usize;
            let hr = unsafe { (self.execute)(self.handle, PCSTR(name.as_ptr() as *const u8), std::ptr::null(), 0, out.as_mut_ptr(), out.len(), &mut written) };
            if hr.is_err() { Err(hr) } else { Ok(written) }
        }

        /// (PM table version, table address).
        pub fn resolve(&self) -> Result<(u32, u64), HRESULT> {
            let mut out = [0u64; 2];
            self.call(IOCTL_RESOLVE, &mut out)?;
            Ok((out[0] as u32, out[1]))
        }

        pub fn update(&self) -> Result<(), HRESULT> {
            self.call(IOCTL_UPDATE, &mut []).map(|_| ())
        }

        pub fn read(&self) -> Result<Vec<f32>, HRESULT> {
            let mut out = vec![0u64; READ_CELLS];
            let n = self.call(IOCTL_READ, &mut out)?.min(READ_CELLS);
            Ok(cells_to_floats(&out[..n]))
        }
    }

    /// The mutex the SMU tools share, held for one round of calls.
    pub struct PciLock(HANDLE);

    impl PciLock {
        /// Created with full access for everyone (`MUTEX_SDDL`) when no tool made it yet; one that exists is opened
        /// with full access, or, where its maker granted less, with just what waiting and releasing need.
        pub fn open() -> Option<PciLock> {
            Self::open_named(PCI_MUTEX)
        }

        pub fn open_named(name: &str) -> Option<PciLock> {
            unsafe {
                let name = wide(name);
                let mut sd = PSECURITY_DESCRIPTOR::default();
                if ConvertStringSecurityDescriptorToSecurityDescriptorW(PCWSTR(wide(MUTEX_SDDL).as_ptr()), SDDL_REVISION_1, &mut sd, None).is_ok() {
                    let sa = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd.0, bInheritHandle: false.into() };
                    let made = CreateMutexW(Some(&sa), false, PCWSTR(name.as_ptr()));
                    let _ = LocalFree(Some(HLOCAL(sd.0)));
                    if let Ok(h) = made {
                        return Some(PciLock(h));
                    }
                }
                OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE | MUTEX_MODIFY_STATE, false, PCWSTR(name.as_ptr()))
                    .or_else(|_| OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, PCWSTR(name.as_ptr())))
                    .ok()
                    .map(PciLock)
            }
        }

        /// The mutex's DACL as SDDL (tests).
        #[cfg(test)]
        pub fn dacl(&self) -> Option<String> {
            use windows::Win32::Security::Authorization::{ConvertSecurityDescriptorToStringSecurityDescriptorW, GetSecurityInfo, SE_KERNEL_OBJECT};
            use windows::Win32::Security::DACL_SECURITY_INFORMATION;
            unsafe {
                let mut sd = PSECURITY_DESCRIPTOR::default();
                GetSecurityInfo(self.0, SE_KERNEL_OBJECT, DACL_SECURITY_INFORMATION, None, None, None, None, Some(&mut sd)).ok().ok()?;
                let mut text = windows::core::PWSTR::null();
                let done = ConvertSecurityDescriptorToStringSecurityDescriptorW(sd, SDDL_REVISION_1, DACL_SECURITY_INFORMATION, &mut text, None);
                let _ = LocalFree(Some(HLOCAL(sd.0)));
                done.ok()?;
                let out = text.to_string().ok();
                let _ = LocalFree(Some(HLOCAL(text.0 as *mut c_void)));
                out
            }
        }

        /// Runs `f` while holding the mutex (at most 5 s of waiting for it; None when it never came free).
        pub fn with<T>(&self, f: impl FnOnce() -> T) -> Option<T> {
            unsafe {
                let w = WaitForSingleObject(self.0, 5_000);
                if w != WAIT_OBJECT_0 && w != WAIT_ABANDONED {
                    return None;
                }
                let r = f();
                let _ = ReleaseMutex(self.0);
                Some(r)
            }
        }
    }

    impl Drop for PciLock {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    /// The shared-memory section the table goes into.
    pub struct Section {
        view: *mut u8,
        seq: u32,
    }

    impl Section {
        /// None: it could not be made, or it is there already (another helper runs: this one must not write into
        /// it).
        pub fn create() -> Option<Section> {
            unsafe {
                let mut sd = PSECURITY_DESCRIPTOR::default();
                ConvertStringSecurityDescriptorToSecurityDescriptorW(PCWSTR(wide(SECTION_SDDL).as_ptr()), SDDL_REVISION_1, &mut sd, None).ok()?;
                let sa = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd.0, bInheritHandle: false.into() };
                let name = wide(crate::smu::SECTION);
                let mapping = CreateFileMappingW(INVALID_HANDLE_VALUE, Some(&sa), PAGE_READWRITE, 0, crate::smu::SECTION_BYTES as u32, PCWSTR(name.as_ptr()));
                let existed = GetLastError() == ERROR_ALREADY_EXISTS;
                let _ = LocalFree(Some(HLOCAL(sd.0)));
                // the handle stays open for the life of the process: the section lives as long as the helper
                let mapping = mapping.ok()?;
                if existed {
                    let _ = CloseHandle(mapping);
                    return None;
                }
                let view: MEMORY_MAPPED_VIEW_ADDRESS = MapViewOfFile(mapping, FILE_MAP_WRITE, 0, 0, crate::smu::SECTION_BYTES);
                (!view.Value.is_null()).then(|| Section { view: view.Value as *mut u8, seq: 0 })
            }
        }

        /// Writes one table, or (with an empty one) just the status: the sequence counter is odd while the rest
        /// changes (smu.rs reads between two even ones).
        pub fn publish(&mut self, s: &crate::smu::Snapshot, status: crate::smu::Status) {
            use std::sync::atomic::{Ordering, fence};
            unsafe {
                let seq = self.view.add(crate::smu::SEQ_AT) as *mut u32;
                self.seq = self.seq.wrapping_add(1) | 1;
                std::ptr::write_volatile(seq, self.seq);
                fence(Ordering::Release);
                let mut body = vec![0u8; crate::smu::SECTION_BYTES];
                crate::smu::encode_body(&mut body, s, status);
                for (i, b) in body.iter().enumerate() {
                    if !(crate::smu::SEQ_AT..crate::smu::SEQ_AT + 4).contains(&i) {
                        std::ptr::write_volatile(self.view.add(i), *b);
                    }
                }
                fence(Ordering::Release);
                self.seq = self.seq.wrapping_add(1);
                std::ptr::write_volatile(seq, self.seq);
            }
        }
    }

    pub fn tick_ms() -> u64 {
        unsafe { GetTickCount64() }
    }

    /// The folder the helper must run from, and where it runs from.
    pub fn folders() -> Option<(PathBuf, PathBuf)> {
        let exe = std::env::current_exe().ok()?;
        Some((crate::lhmsetup::service_dir()?, exe.parent()?.to_path_buf()))
    }
}

/// The helper's whole run (see the module documentation). Returns the exit code when it has to stop.
#[cfg(windows)]
fn serve() -> i32 {
    use win::*;
    if !is_system() {
        return 2;
    }
    let Some((service, here)) = folders() else { return 3 };
    let same = |a: &std::path::Path, b: &std::path::Path| a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase();
    if !same(&service, &here) {
        return 3;
    }
    let Some(program_files) = service.parent().map(|p| p.to_path_buf()) else { return 3 };
    // the section first: from here on the helper can say why it reads nothing
    let Some(mut section) = Section::create() else { return 8 };
    let say = |section: &mut Section, status| section.publish(&crate::smu::Snapshot::default(), status);
    say(&mut section, crate::smu::Status::Starting);
    let smu = loop {
        match Smu::open(&here, &program_files) {
            Ok(s) => break s,
            Err(why) => {
                say(&mut section, why);
                std::thread::sleep(std::time::Duration::from_millis(retry_ms(why)));
            }
        }
    };
    let Some(lock) = PciLock::open() else { return 8 };
    let mut table: Option<(u32, u64)> = None;
    let mut failures = 0u32;
    loop {
        let round = lock.with(|| -> Result<(u32, Vec<f32>), windows::core::HRESULT> {
            let (version, _) = match table {
                Some(t) => t,
                None => *table.insert(smu.resolve()?),
            };
            smu.update()?;
            Ok((version, smu.read()?))
        });
        match round {
            Some(Ok((pm_version, floats))) if !floats.is_empty() => {
                failures = 0;
                section.publish(&crate::smu::Snapshot { pm_version, code_name: 0, smu_version: 0, tick_ms: tick_ms(), table: floats }, crate::smu::Status::Reading);
            }
            _ => {
                // the table stays as it was (and turns stale for the reader); after a few misses it is looked up
                // again (after sleep the SMU may have moved it)
                failures = failures.saturating_add(1);
                if failures % 3 == 0 {
                    table = None;
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(pause_ms(failures)));
    }
}

#[cfg(not(windows))]
fn serve() -> i32 {
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_argument_makes_a_helper() {
        let os = |v: &[&str]| v.iter().map(OsString::from).collect::<Vec<_>>();
        assert!(requested(&os(&["PulseTraySensors.exe", "--sensor-smu"])));
        assert!(!requested(&os(&["PulseTray.exe"])));
        assert!(!requested(&os(&["PulseTray.exe", "--cli", "--sensor-smu"])));
        assert!(!requested(&os(&["PulseTray.exe", "--SENSOR-SMU"])));
        assert!(!requested(&os(&["PulseTray.exe", "--sensor-smu=1"])));
    }

    #[test]
    fn a_table_cell_holds_two_floats_low_half_first() {
        let cell = |a: f32, b: f32| (a.to_bits() as u64) | ((b.to_bits() as u64) << 32);
        assert_eq!(cells_to_floats(&[cell(88.0, 87.6), cell(-1.5, 0.0)]), [88.0, 87.6, -1.5, 0.0]);
        assert!(cells_to_floats(&[]).is_empty());
        assert_eq!(READ_CELLS * 2, 1024, "a page of table");
        assert!(crate::smu::FIELDS.iter().all(|&i| i < READ_CELLS * 2), "every entry passed on is in it");
    }

    #[test]
    fn pawnios_folder_comes_from_its_uninstall_entry_only_when_plain() {
        let pf = std::path::Path::new(r"C:\Program Files");
        assert_eq!(pawnio_dir(Some(r"C:\Program Files\PawnIO\"), pf), std::path::PathBuf::from(r"C:\Program Files\PawnIO\"));
        assert_eq!(pawnio_dir(Some(r#""D:\Apps\PawnIO""#), pf), std::path::PathBuf::from(r"D:\Apps\PawnIO"));
        for odd in [None, Some(""), Some(r"\\server\share\PawnIO"), Some(r"PawnIO"), Some(r"C:\x\..\PawnIO"), Some("C:/PawnIO")] {
            assert_eq!(pawnio_dir(odd, pf), pf.join("PawnIO"), "{odd:?}");
        }
    }

    #[test]
    fn it_reads_once_a_second_and_backs_off_while_the_smu_refuses() {
        assert_eq!(pause_ms(0), 1_000);
        assert_eq!(pause_ms(9), 1_000);
        assert_eq!(pause_ms(10), 10_000);
        // a helper that cannot read the table stays (it says why) and tries again
        use crate::smu::Status;
        assert_eq!(retry_ms(Status::Refused), 60_000);
        assert_eq!(retry_ms(Status::NoModule), 60_000);
        assert_eq!(retry_ms(Status::OtherCpu), 600_000);
    }

    #[cfg(windows)]
    #[test]
    fn a_mutex_it_creates_grants_everyone_full_access() {
        // a mutex of its own name (not the real one other tools use), made the way the helper makes Access_PCI
        let name = format!("Local\\PulseTray-test-mutex-{}", std::process::id());
        let made = win::PciLock::open_named(&name).expect("created");
        let dacl = made.dacl().expect("its DACL");
        assert!(dacl.contains("(A;;0x1f0001;;;WD)") || dacl.contains("(A;;0x1F0001;;;WD)"), "{dacl}");
        // one that is there already is opened (and waited for, released) like any other
        let again = win::PciLock::open_named(&name).expect("opened");
        assert_eq!(again.with(|| 7), Some(7));
        assert_eq!(made.with(|| 8), Some(8));
    }

    #[test]
    fn the_shared_mutex_is_open_to_every_tool_and_a_second_helper_stops() {
        // everyone may wait for and release it (MUTEX_ALL_ACCESS for the world SID), like LibreHardwareMonitor's
        assert_eq!(MUTEX_SDDL, "D:(A;;0x1F0001;;;WD)");
        let src = include_str!("smuhelper.rs");
        let code = &src[..src.find("#[cfg(test)]\nmod tests").expect("tests")];
        assert!(code.contains("CreateMutexW(Some(&sa)"), "never with the default (SYSTEM-only) DACL");
        assert!(code.contains("OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE | MUTEX_MODIFY_STATE"), "one made by another tool: wait and release");
        assert!(code.contains("existed {"), "the section there already: another helper runs");
        // the section is made before PawnIO is opened, so a failure has somewhere to go
        let serve = &code[code.find("fn serve() -> i32 {").expect("serve")..];
        assert!(serve.find("Section::create()").expect("section") < serve.find("Smu::open(").expect("open"));
    }

    #[test]
    fn it_only_ever_calls_three_reading_functions_of_the_module() {
        let src = include_str!("smuhelper.rs");
        let code = &src[..src.find("#[cfg(test)]\nmod tests").expect("tests")];
        let called: Vec<&str> = code.match_indices("\"ioctl_").map(|(i, _)| code[i + 1..].split('"').next().expect("a name")).collect();
        assert_eq!(called, [IOCTL_RESOLVE, IOCTL_UPDATE, IOCTL_READ]);
        assert!(!code.contains("ioctl_send_smu_command") && !code.contains("ioctl_write"), "no command, no register write");
        // the section: everyone reads, only SYSTEM and administrators write; the helper takes nothing from it
        assert_eq!(SECTION_SDDL, "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GR;;;AU)");
        assert!(!code.contains("FILE_MAP_READ"), "it never reads anything back");
    }
}

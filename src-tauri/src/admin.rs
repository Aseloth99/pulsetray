//! PulseTray started again as administrator, because the user asked for it: Windows measures the frames of a game only for
//! an administrator (or a member of "Performance Log Users"). Windows asks; on "Yes" the new PulseTray waits for this one to
//! end and takes its place. It lasts until PulseTray is closed: the next start, and the one at sign-in, are ordinary ones.
//!
//! Some things are different for a program with these rights, and are put right here: a second, ordinary start could not
//! reach it and would run next to it; what it opens (a web page, a folder) would run as administrator, and so would the
//! next version after an update, which nobody consented to; and a user without an administrator account would become
//! somebody else, with other settings, so the button is not there for him.

use serde::Serialize;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, GetLastError, HANDLE, HLOCAL, HWND, LocalFree, WAIT_OBJECT_0};
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::{
    DACL_SECURITY_INFORMATION, GetTokenInformation, PSECURITY_DESCRIPTOR, SetKernelObjectSecurity, TOKEN_ELEVATION, TOKEN_ELEVATION_TYPE, TOKEN_QUERY, TokenElevation,
    TOKEN_USER, TokenElevationType, TokenElevationTypeLimited, TokenUser,
};
use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize, IDispatch, IServiceProvider};
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::System::SystemInformation::GetWindowsDirectoryW;
use windows::Win32::System::Threading::{GetCurrentProcess, GetExitCodeProcess, OpenMutexW, OpenProcessToken, SYNCHRONIZATION_ACCESS_RIGHTS, WaitForSingleObject};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{
    IShellBrowser, IShellDispatch2, IShellFolderViewDual, IShellWindows, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, SID_STopLevelBrowser, SVGIO_BACKGROUND, SWC_DESKTOP,
    SWFO_NEEDDISPATCH, ShellExecuteExW, ShellExecuteW, ShellWindows,
};
use windows::Win32::UI::WindowsAndMessaging::{ChangeWindowMessageFilterEx, FindWindowW, MSGFLT_ALLOW, SW_SHOWNORMAL, WM_COPYDATA};
use windows::core::{BSTR, HSTRING, Interface, PCWSTR, w};

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Rights {
    /// This PulseTray runs as administrator.
    Admin,
    /// It does not, but this account may: Windows only asks "Yes" or "No".
    Can,
    /// Windows would ask for the password of another account.
    Cannot,
}

/// They do not change while we run.
pub fn rights() -> Rights {
    static RIGHTS: LazyLock<Rights> = LazyLock::new(|| {
        let (elevated, limited) = (token::<TOKEN_ELEVATION>(TokenElevation), token::<TOKEN_ELEVATION_TYPE>(TokenElevationType));
        if elevated.is_some_and(|e| e.TokenIsElevated != 0) {
            Rights::Admin
        } else if limited == Some(TokenElevationTypeLimited) && !another_profile() {
            Rights::Can
        } else {
            Rights::Cannot
        }
    });
    *RIGHTS
}

/// Windows 11's "Administrator protection": what is run as administrator belongs to a hidden account of its own, and would
/// find none of the user's settings.
fn another_profile() -> bool {
    let (mut value, mut len) = (0u32, 4u32);
    let (key, name) = (w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System"), w!("TypeOfAdminApprovalMode"));
    // SAFETY: room for one DWORD, which is all that is asked for.
    let read = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key, name, RRF_RT_REG_DWORD, None, Some((&raw mut value).cast()), Some(&mut len)) };
    read.is_ok() && value == 2
}

/// The first thing `run` does: what is different when this PulseTray runs as administrator.
pub fn prepare() {
    if rights() != Rights::Admin {
        return;
    }
    // An ordinary program could have set these for the user: another browser for our pages, or a door into them.
    for name in ["BROWSER_EXECUTABLE_FOLDER", "USER_DATA_FOLDER", "ADDITIONAL_BROWSER_ARGUMENTS", "RELEASE_CHANNEL_PREFERENCE", "RELEASE_CHANNELS", "CHANNEL_SEARCH_KIND"] {
        // SAFETY: no other thread is there yet.
        unsafe { std::env::remove_var(format!("WEBVIEW2_{name}")) };
    }
    app_kit::updater::start_with(start_ordinary);
}

/// Starts an exe as the user, not as the administrator we are.
pub fn start_ordinary(exe: &Path, args: &[String]) -> io::Result<()> {
    desktop(&exe.to_string_lossy(), &line(args)).map_err(io::Error::other)
}

/// Windows' own folder, asked of Windows: a bare name would be looked for next to PulseTray first.
pub fn windows_folder() -> PathBuf {
    let mut path = [0u16; 260];
    // SAFETY: the function gets the buffer with its size.
    let n = unsafe { GetWindowsDirectoryW(Some(&mut path)) } as usize;
    if n == 0 || n >= path.len() { r"C:\Windows".into() } else { std::ffi::OsString::from_wide(&path[..n]).into() }
}

/// Opens Explorer with these words (a folder, `/select,"file"`).
pub fn explorer(words: &str) -> bool {
    use std::os::windows::process::CommandExt;
    let exe = windows_folder().join("explorer.exe");
    if rights() == Rights::Admin {
        return desktop(&exe.to_string_lossy(), words).is_ok();
    }
    std::process::Command::new(exe).raw_arg(words).spawn().is_ok()
}

/// Tries again for a while. The web views of another PulseTray that has just ended keep the folder for a moment, and an
/// administrator's and an ordinary user's do not share it.
pub fn with_patience<T, E>(limit: Duration, mut make: impl FnMut() -> Result<T, E>) -> Result<T, E> {
    let begun = Instant::now();
    loop {
        match make() {
            Err(_) if begun.elapsed() < limit => std::thread::sleep(Duration::from_millis(250)),
            done => return done,
        }
    }
}

fn token<T: Copy + Default>(class: windows::Win32::Security::TOKEN_INFORMATION_CLASS) -> Option<T> {
    let (mut token, mut value, mut len) = (HANDLE::default(), T::default(), 0u32);
    // SAFETY: a handle we open and close here, and room for exactly one T, which is what these classes give.
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
        let got = GetTokenInformation(token, class, Some((&raw mut value).cast()), size_of::<T>() as u32, &mut len);
        let _ = CloseHandle(token);
        got.ok()?;
    }
    Some(value)
}

/// The account we run as, as text (`S-1-5-21-…`).
pub fn user_sid() -> Option<String> {
    let (mut token, mut len) = (HANDLE::default(), 0u32);
    let mut room = [0u64; 32]; // the struct and the SID behind it (at most 16 + 68 bytes), aligned
    // SAFETY: a handle we open and close here; the SID lies inside `room`.
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
        let got = GetTokenInformation(token, TokenUser, Some(room.as_mut_ptr().cast()), size_of_val(&room) as u32, &mut len);
        let _ = CloseHandle(token);
        got.ok()?;
        crate::fpsaccess::text_of((*room.as_ptr().cast::<TOKEN_USER>()).User.Sid)
    }
}

/// One argument as Windows' command line wants it.
fn quoted(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        return arg.into();
    }
    let (mut out, mut slashes) = (String::from('"'), 0);
    for c in arg.chars() {
        if c == '"' {
            // the ones before a quote count double, and the quote itself gets one
            out.push_str(&"\\".repeat(slashes + 1));
        }
        slashes = if c == '\\' { slashes + 1 } else { 0 };
        out.push(c);
    }
    out.push_str(&"\\".repeat(slashes));
    out + "\""
}

fn line(args: &[String]) -> String {
    args.iter().map(|a| quoted(a)).collect::<Vec<_>>().join(" ")
}

/// Windows asks, and on "Yes" a PulseTray with these arguments is started as administrator. `around_prompt`: before and after
/// the question. "declined" when the answer was no. With `wait` it is waited for that long, and its exit code comes back
/// (`None`: it still runs).
pub fn elevated(args: &[String], owner: isize, around_prompt: &dyn Fn(bool), wait: Option<Duration>) -> Result<Option<u32>, String> {
    let exe: Vec<u16> = std::env::current_exe().map_err(|e| e.to_string())?.as_os_str().encode_wide().chain([0]).collect();
    let params = HSTRING::from(line(args));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | if wait.is_some() { SEE_MASK_NOCLOSEPROCESS } else { 0 },
        hwnd: HWND(owner as *mut _),
        lpVerb: w!("runas"),
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    around_prompt(true);
    // SAFETY: the strings live until the call returns.
    let (started, last) = unsafe { (ShellExecuteExW(&mut info), GetLastError()) };
    around_prompt(false);
    match started {
        Ok(()) => {}
        Err(_) if last == ERROR_CANCELLED => return Err("declined".into()),
        Err(e) => return Err(e.to_string()),
    }
    let Some(limit) = wait.filter(|_| !info.hProcess.is_invalid()) else { return Ok(None) };
    let mut code = 0u32;
    // SAFETY: the handle is ours (SEE_MASK_NOCLOSEPROCESS) and closed here.
    unsafe {
        let ended = WaitForSingleObject(info.hProcess, limit.as_millis() as u32) == WAIT_OBJECT_0 && GetExitCodeProcess(info.hProcess, &mut code).is_ok();
        let _ = CloseHandle(info.hProcess);
        Ok(ended.then_some(code))
    }
}

/// The single instance's mutex and window (its names: `<identifier>-sim`, `-sic`, `-siw`) belong to an administrator when we
/// are one: an ordinary second start could neither see that we run nor tell us that it was started. It may do both from now
/// on; all it can say is "show yourself".
pub fn let_ordinary_starts_in(identifier: &str) -> windows::core::Result<()> {
    if rights() != Rights::Admin {
        return Ok(());
    }
    let (class, window) = (HSTRING::from(format!("{identifier}-sic")), HSTRING::from(format!("{identifier}-siw")));
    // SAFETY: our own window; nothing is kept.
    let heard = unsafe { FindWindowW(&class, &window).and_then(|w| ChangeWindowMessageFilterEx(w, WM_COPYDATA, MSGFLT_ALLOW, None)) };
    open_mutex_to_users(&format!("{identifier}-sim")).and(heard)
}

/// Everybody who is signed in here may open it, as if an ordinary program had made it.
fn open_mutex_to_users(name: &str) -> windows::core::Result<()> {
    const WRITE_DAC: SYNCHRONIZATION_ACCESS_RIGHTS = SYNCHRONIZATION_ACCESS_RIGHTS(0x0004_0000);
    // SAFETY: a handle and a descriptor we make and give back here.
    unsafe {
        let mutex = OpenMutexW(WRITE_DAC, false, &HSTRING::from(name))?;
        let mut sd = PSECURITY_DESCRIPTOR::default();
        // system, administrators, and the users signed in at this computer
        let made = ConvertStringSecurityDescriptorToSecurityDescriptorW(w!("D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;IU)"), SDDL_REVISION_1, &mut sd, None);
        let set = made.and_then(|()| {
            let set = SetKernelObjectSecurity(mutex, DACL_SECURITY_INFORMATION, sd);
            let _ = LocalFree(Some(HLOCAL(sd.0)));
            set
        });
        let _ = CloseHandle(mutex);
        set
    }
}

/// Opens an address (a web page, a page of Windows' Settings). As administrator we ask the desktop to do it, which runs as
/// the user: what is started from here would be an administrator as well.
pub fn open_address(address: &str) -> bool {
    if rights() == Rights::Admin {
        return desktop(address, "").is_ok();
    }
    // SAFETY: a string that lives until the call returns.
    let r = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(address), None, None, SW_SHOWNORMAL) };
    r.0 as isize > 32
}

/// What Explorer starts for us runs as the user. On a thread of its own (COM).
fn desktop(what: &str, words: &str) -> Result<(), String> {
    let (what, words) = (what.to_string(), words.to_string());
    let opened = std::thread::spawn(move || by_the_desktop(&what, &words)).join().map_err(|_| "a thread broke".to_string())?;
    opened.map_err(|e| e.to_string())
}

/// The desktop window belongs to Explorer; its object for scripts opens things there.
fn by_the_desktop(what: &str, words: &str) -> windows::core::Result<()> {
    // SAFETY: COM as documented; every object is dropped before COM is left.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let open = || {
            let all: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
            let (desktop, none, mut hwnd) = (VARIANT::from(0i32), VARIANT::default(), 0i32);
            let window: IDispatch = all.FindWindowSW(&desktop, &none, SWC_DESKTOP, &mut hwnd, SWFO_NEEDDISPATCH)?;
            let browser: IShellBrowser = window.cast::<IServiceProvider>()?.QueryService(&SID_STopLevelBrowser)?;
            let view: IDispatch = browser.QueryActiveShellView()?.GetItemObject(SVGIO_BACKGROUND)?;
            let shell: IShellDispatch2 = view.cast::<IShellFolderViewDual>()?.Application()?.cast()?;
            let words = if words.is_empty() { none.clone() } else { VARIANT::from(BSTR::from(words)) };
            shell.ShellExecute(&BSTR::from(what), &words, &none, &VARIANT::from(BSTR::from("open")), &VARIANT::from(SW_SHOWNORMAL.0))
        };
        let opened = open();
        CoUninitialize();
        opened
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_come_back_as_they_were() {
        use windows::Win32::UI::Shell::CommandLineToArgvW;
        let all = ["--wait-pid", "42", "", r"C:\Yeni klasör\", r#"a "b" c"#, r"d\e", r#"sonunda \" ters"#];
        let line = HSTRING::from(["x.exe".to_string()].into_iter().chain(all.iter().map(|a| quoted(a))).collect::<Vec<_>>().join(" "));
        let mut n = 0;
        let back: Vec<String> = unsafe {
            let list = CommandLineToArgvW(&line, &mut n);
            let back = (1..n as usize).map(|i| (*list.add(i)).to_string().unwrap()).collect();
            let _ = LocalFree(Some(HLOCAL(list.cast())));
            back
        };
        assert_eq!(back, all);
    }

    #[test]
    fn the_rights_are_known() {
        // tests run without administrator rights here, and in both ways elsewhere
        let r = rights();
        assert_eq!(serde_json::to_string(&r).unwrap(), format!("\"{}\"", format!("{r:?}").to_lowercase()));
    }

    /// What `let_ordinary_starts_in` does to the mutex, with one of our own.
    #[test]
    fn a_mutex_is_opened_to_the_users() {
        use windows::Win32::Security::Authorization::ConvertSecurityDescriptorToStringSecurityDescriptorW;
        use windows::Win32::Security::GetKernelObjectSecurity;
        use windows::Win32::System::Threading::{CreateMutexW, MUTEX_ALL_ACCESS};
        let name = format!("pulsetray-test-{}", std::process::id());
        unsafe {
            let mutex = CreateMutexW(None, true, &HSTRING::from(name.as_str())).unwrap();
            open_mutex_to_users(&name).unwrap();
            // the plugin asks for everything when it looks whether another one runs
            let _ = CloseHandle(OpenMutexW(MUTEX_ALL_ACCESS, false, &HSTRING::from(name.as_str())).unwrap());
            let (mut b, mut need) = (vec![0u8; 1024], 0);
            let sd = PSECURITY_DESCRIPTOR(b.as_mut_ptr().cast());
            GetKernelObjectSecurity(mutex, DACL_SECURITY_INFORMATION.0, Some(sd), b.len() as u32, &mut need).unwrap();
            let mut text = windows::core::PWSTR::null();
            ConvertSecurityDescriptorToStringSecurityDescriptorW(sd, SDDL_REVISION_1, DACL_SECURITY_INFORMATION, &mut text, None).unwrap();
            assert!(text.to_string().unwrap().contains(";;;IU)"), "{}", text.to_string().unwrap());
            let _ = LocalFree(Some(HLOCAL(text.0.cast())));
            let _ = CloseHandle(mutex);
        }
        assert!(open_mutex_to_users("pulsetray-test-nobody").is_err());
    }

    /// The desktop starts a program with its words, as the user; nothing is seen of it.
    #[test]
    fn the_desktop_starts_a_program_with_its_words() {
        let sign = std::env::temp_dir().join(format!("pulsetray desktop {}.txt", std::process::id()));
        let _ = std::fs::remove_file(&sign);
        let script = windows_folder().join("System32").join("wscript.exe");
        let js = sign.with_extension("js");
        std::fs::write(&js, "new ActiveXObject('Scripting.FileSystemObject').CreateTextFile(WScript.Arguments(0)).Close();").unwrap();
        // (where nobody is signed in at the screen there is no desktop to ask)
        if start_ordinary(&script, &["//B".into(), "//E:JScript".into(), js.to_string_lossy().into(), sign.to_string_lossy().into()]).is_ok() {
            let begun = Instant::now();
            while !sign.exists() && begun.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(50));
            }
            assert!(sign.exists());
        }
        let _ = (std::fs::remove_file(&js), std::fs::remove_file(&sign));
    }

    #[test]
    fn a_window_that_does_not_open_at_once_is_tried_again() {
        let mut n = 0;
        let mut third = || {
            n += 1;
            if n < 3 { Err(format!("no {n}")) } else { Ok(n) }
        };
        assert_eq!(with_patience(Duration::from_secs(5), &mut third), Ok(3));
        assert_eq!(with_patience(Duration::ZERO, || Err::<(), _>("never")), Err("never"));
    }

    #[test]
    fn windows_own_folder_is_known() {
        assert!(windows_folder().join("explorer.exe").is_file());
    }

    /// Opens a page of Windows' Settings the way an administrator's PulseTray does:
    /// `cargo test --lib admin::tests::live_desktop -- --ignored`
    #[test]
    #[ignore = "opens a window"]
    fn live_desktop() {
        desktop("ms-settings:about", "").unwrap();
    }
}

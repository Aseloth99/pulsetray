//! What the Apps page shows about one app when its row is opened: what the program calls itself, who made it, and
//! each of its processes (started when and by whom, memory, threads, the command line).

use crate::{apps, procs};
use serde::Serialize;
use std::collections::HashMap;

/// A browser can have a hundred processes: the biggest ones are listed, the rest counted.
const MOST: usize = 40;

#[derive(Serialize, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Detail {
    pub path: Option<String>,
    /// From the exe's version information: "Google Chrome", "Google LLC", "131.0.6778.86".
    pub description: String,
    pub company: String,
    pub version: String,
    /// When the first of its processes started (ms).
    pub started: Option<u64>,
    pub threads: u32,
    pub handles: u32,
    /// Biggest first, at most `MOST`.
    pub processes: Vec<One>,
    /// Processes beyond those listed.
    pub more: u32,
}

#[derive(Serialize, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub struct One {
    pub pid: u32,
    pub mem: u64,
    /// CPU time used since it started (seconds).
    pub cpu_secs: f64,
    pub threads: u32,
    /// When it started (ms).
    pub started: Option<u64>,
    /// The program that started it, as long as that one still runs.
    pub parent: String,
    /// None when Windows does not tell (protected and system processes).
    pub command: Option<String>,
}

/// Windows counts in 100 ns steps from 1601.
fn unix_ms(filetime: i64) -> Option<u64> {
    const TO_1970_MS: i64 = 11_644_473_600_000;
    u64::try_from(filetime / 10_000 - TO_1970_MS).ok()
}

/// The list on screen is up to a second old and pids are reused: only the ones that still carry `name` count.
pub fn read(name: &str, pids: &[u32]) -> Detail {
    let table = procs::table_now().unwrap_or_default();
    let by_pid: HashMap<u32, &procs::Raw> = table.iter().map(|r| (r.pid, r)).collect();
    let mut mine: Vec<&procs::Raw> =
        pids.iter().filter_map(|p| by_pid.get(p).copied()).filter(|r| r.name.eq_ignore_ascii_case(name)).collect();
    mine.sort_by(|a, b| b.mem.cmp(&a.mem).then(a.pid.cmp(&b.pid)));
    let path = mine.iter().find_map(|r| apps::exe_path(r.pid));
    let info = path.as_deref().map(version_info).unwrap_or_default();
    Detail {
        path,
        description: info.0,
        company: info.1,
        version: info.2,
        started: mine.iter().filter_map(|r| unix_ms(r.create)).min(),
        threads: mine.iter().map(|r| r.threads).sum(),
        handles: mine.iter().map(|r| r.handles).sum(),
        more: mine.len().saturating_sub(MOST) as u32,
        processes: mine
            .iter()
            .take(MOST)
            .map(|r| One {
                pid: r.pid,
                mem: r.mem,
                cpu_secs: r.cpu as f64 / 1e7,
                threads: r.threads,
                started: unix_ms(r.create),
                // a reused pid: the "parent" started after its child
                parent: by_pid.get(&r.parent).filter(|p| p.create <= r.create).map(|p| p.name.clone()).unwrap_or_default(),
                command: command_line(r.pid),
            })
            .collect(),
    }
}

/// The command line a process was started with (Windows 8.1 and later tell it without extra rights).
#[cfg(windows)]
fn command_line(pid: u32) -> Option<String> {
    use windows::Wdk::System::Threading::{NtQueryInformationProcess, PROCESSINFOCLASS};
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    const COMMAND_LINE: PROCESSINFOCLASS = PROCESSINFOCLASS(60);
    /// UNICODE_STRING: length in bytes, capacity, pointer to the text (in the same buffer).
    const HEAD: usize = 16;
    if pid <= 4 {
        return None;
    }
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buf = vec![0u64; 512];
    let mut text = None;
    for _ in 0..3 {
        let mut needed = 0u32;
        let status = unsafe {
            NtQueryInformationProcess(h, COMMAND_LINE, buf.as_mut_ptr().cast(), (buf.len() * 8) as u32, &mut needed)
        };
        if status.0 >= 0 {
            let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), buf.len() * 8) };
            let len = u16::from_le_bytes([bytes[0], bytes[1]]) as usize;
            text = bytes.get(HEAD..HEAD + len).map(|b| {
                String::from_utf16_lossy(&b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<u16>>())
            });
            break;
        }
        // At most 64 KB of text: anything bigger is no answer.
        if needed as usize <= buf.len() * 8 || needed > 80_000 {
            break;
        }
        buf = vec![0; needed as usize / 8 + 1];
    }
    let _ = unsafe { CloseHandle(h) };
    text.map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
}

#[cfg(not(windows))]
fn command_line(_pid: u32) -> Option<String> {
    None
}

/// Description, company and version from an exe's version information ("" where it has none).
#[cfg(windows)]
fn version_info(path: &str) -> (String, String, String) {
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
    let none = Default::default;
    let file = HSTRING::from(path);
    let size = unsafe { GetFileVersionInfoSizeW(&file, None) };
    if size == 0 {
        return none();
    }
    let mut buf = vec![0u64; size as usize / 8 + 1];
    if unsafe { GetFileVersionInfoW(&file, None, size, buf.as_mut_ptr().cast()) }.is_err() {
        return none();
    }
    let block = buf.as_ptr().cast::<core::ffi::c_void>();
    let end = unsafe { buf.as_ptr().add(buf.len()) };
    let ask = |what: PCWSTR| -> Option<(*const u16, usize)> {
        let (mut ptr, mut len) = (std::ptr::null_mut(), 0u32);
        let ok = unsafe { VerQueryValueW(block, what, &mut ptr, &mut len) }.as_bool();
        (ok && !ptr.is_null() && len > 0).then_some((ptr as *const u16, len as usize))
    };
    // The languages the texts come in; without the list, American English in Unicode is what most tools write.
    let mut langs: Vec<(u16, u16)> = ask(w!("\\VarFileInfo\\Translation"))
        .map(|(p, bytes)| (0..bytes / 4).map(|i| unsafe { (p.add(i * 2).read_unaligned(), p.add(i * 2 + 1).read_unaligned()) }).collect())
        .unwrap_or_default();
    langs.extend([(0x409, 0x4B0), (0x409, 0x4E4)]);
    let text = |field: &str| -> String {
        langs
            .iter()
            .find_map(|(l, c)| {
                let (p, chars) = ask(PCWSTR(HSTRING::from(format!("\\StringFileInfo\\{l:04x}{c:04x}\\{field}")).as_ptr()))?;
                // the length is what the file says, and many files count bytes there: never past the block, and only up
                // to the text's end
                let room = (end as usize).saturating_sub(p as usize) / 2;
                let s = text_of(unsafe { std::slice::from_raw_parts(p, chars.min(room)) });
                (!s.is_empty()).then_some(s)
            })
            .unwrap_or_default()
    };
    (text("FileDescription"), text("CompanyName"), text("ProductVersion"))
}

/// The text up to its terminator.
fn text_of(wide: &[u16]) -> String {
    let n = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
    String::from_utf16_lossy(&wide[..n]).trim().to_string()
}

#[cfg(not(windows))]
fn version_info(_path: &str) -> (String, String, String) {
    Default::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_text_ends_at_its_terminator() {
        let w = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        assert_eq!(text_of(&w("NVIDIA App\0\u{8}\u{38}FileVersion\0")), "NVIDIA App");
        assert_eq!(text_of(&w(" 1.2 ")), "1.2");
        assert_eq!(text_of(&w("\0x")), "");
    }

    #[test]
    fn windows_time_becomes_unix_time() {
        assert_eq!(unix_ms(116_444_736_000_000_000), Some(0));
        assert_eq!(unix_ms(116_444_736_000_000_000 + 15 * 10_000), Some(15));
        assert_eq!(unix_ms(0), None, "the System process has no start time");
    }

    #[test]
    #[cfg(windows)]
    fn this_very_process_is_described() {
        let me = std::process::id();
        let table = procs::table_now().unwrap();
        let name = table.iter().find(|r| r.pid == me).unwrap().name.clone();
        let d = read(&name.to_uppercase(), &[me, 4, 0]);
        assert_eq!(d.processes.len(), 1, "a pid with another name is not this app's");
        let p = &d.processes[0];
        assert!(p.pid == me && p.mem > 0 && p.threads > 0 && d.threads == p.threads && d.handles > 0);
        assert!(p.command.as_deref().is_some_and(|c| c.to_lowercase().contains(&name.to_lowercase().replace(".exe", ""))), "{:?}", p.command);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
        assert!(d.started.is_some_and(|t| t <= now && now - t < 3_600_000), "{:?}", d.started);
        assert!(!p.parent.is_empty(), "cargo started it");
        assert!(read("not-this.exe", &[me]).processes.is_empty());
    }

    #[test]
    #[cfg(windows)]
    fn an_exe_says_what_it_is_and_who_made_it() {
        let path = format!("{}\\explorer.exe", std::env::var("WINDIR").unwrap());
        let (what, who, version) = version_info(&path);
        assert!(!what.is_empty() && who.contains("Microsoft") && version.starts_with("10."), "{what} / {who} / {version}");
        assert_eq!(version_info("C:\\nothing\\here.exe"), Default::default());
    }
}

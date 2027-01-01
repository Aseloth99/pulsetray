//! "Who is using this file?" (the Apps page's third tab): the programs that have a file or a folder open, so that it can
//! be deleted, moved or renamed. No administrator rights needed, also not to see programs that run with them.
//!
//! Windows itself answers for one file or folder (`FileProcessIdsUsingFileInformation`, what its own Restart Manager
//! asks too): open files, running programs, loaded libraries, folders a program stands in. Each answer takes some 35 ms
//! because Windows goes through every program's open files for it, so a folder with thousands of files is sieved first.
//!
//! The sieve is an opportunistic lock (what Windows' own search indexer uses so that it is in nobody's way): Windows
//! grants it in microseconds when nobody else has the file open, and refuses it otherwise. It needs no rights to the file,
//! and a program that opens the file in that very moment is let in at once. What it cannot see is found in other ways:
//! files that are only mapped into a program's memory by going through the memory of the programs once (those PulseTray
//! may look into), libraries of the others by their extension, folders by asking Windows about each. Only with hundreds
//! of folders or libraries, too many for that, a second sieve asks for the right to delete a folder or to write to a
//! library, which Windows refuses while it is in use; the right is held for a few microseconds.
//!
//! Nothing is changed: every right is given back unused. With Windows' protection against ransomware switched on even
//! asking for one would raise its warnings, so then the second sieve is left out.

use crate::{apps, procs};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Files named per program; the rest is counted.
const SHOWN: usize = 12;
/// Up to here every item is asked about: quick enough, and it also finds programs that would let the file go.
const FEW: usize = 24;
/// Up to here the folders, and the programs and libraries, are asked about one by one, too.
const FEW_SPECIAL: usize = 250;
/// Most files and folders looked at below a folder, and the time for finding them and for the whole answer.
const MOST: usize = 60_000;
const WALK_TIME: Duration = Duration::from_secs(4);
const SIEVE_TIME: Duration = Duration::from_millis(6500);
const TIME: Duration = Duration::from_secs(9);
/// Files a program can hold without having them open: they are loaded into it.
const LOADED: [&str; 14] = ["exe", "dll", "ocx", "sys", "cpl", "scr", "drv", "pyd", "node", "mui", "ax", "acm", "winmd", "com"];

#[derive(Serialize, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Users {
    /// What was asked about, tidied up.
    pub paths: Vec<String>,
    pub folder: bool,
    pub apps: Vec<User>,
    /// Files and folders looked at (one for a file).
    pub items: u32,
    /// Of those, how many Windows gave no answer for (no permission), or the time ran out before their turn.
    pub unread: u32,
    /// Files that are only in the cloud, left alone.
    pub away: u32,
    /// The folder holds more than was looked at.
    pub more: bool,
    /// The time ran out before every program was looked at.
    pub hurried: bool,
}

#[derive(Serialize, Default, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub name: String,
    /// Only the processes that hold something of what was asked about.
    pub pids: Vec<u32>,
    /// What they hold: file names, below a folder with their folders. At most `SHOWN`.
    pub files: Vec<String>,
    pub more: u32,
    /// The title of its window, when it has one to go to.
    pub window: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fail {
    /// No full path of a file or folder.
    Path,
    Missing,
    /// It may not be looked at.
    Denied,
    /// Windows does not answer for this drive.
    Unsupported,
    /// A newer question took over, or the page was left.
    Stopped,
    /// Windows did not even tell which programs are running.
    Failed,
}

impl Fail {
    pub fn code(self) -> &'static str {
        match self {
            Fail::Path => "path",
            Fail::Missing => "missing",
            Fail::Denied => "denied",
            Fail::Unsupported => "unsupported",
            Fail::Stopped => "stopped",
            Fail::Failed => "failed",
        }
    }
}

/// The number of the newest question; an older one gives up as soon as it sees a higher one. The page numbers them:
/// here they can arrive in another order.
static ASKED: AtomicU64 = AtomicU64::new(0);

/// Ends a search that is still running (the page was left).
pub fn stop(number: u64) {
    ASKED.fetch_max(number, Ordering::Relaxed);
}

pub fn who(paths: &[String], number: u64) -> Result<Users, Fail> {
    stop(number);
    look(paths, &|| ASKED.load(Ordering::Relaxed) != number, !win::writes_are_guarded())
}

/// The first line as a full path: Explorer's "Copy as path" puts it in quotation marks, other programs write it with
/// slashes. Not a path of a device or a pipe, which can wait for ever.
pub fn tidy(text: &str) -> Option<PathBuf> {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    // a name can end in an apostrophe, a full path cannot begin with one
    let line = line.strip_prefix('\'').map_or(line, |l| l.strip_suffix('\'').unwrap_or(l)).trim_matches('"').trim();
    let line = line.strip_prefix("file:///").map_or_else(|| line.to_string(), unescaped).replace('/', "\\");
    if line.contains('\0') {
        return None;
    }
    let mut parts = Path::new(&line).components();
    let mut path = PathBuf::new();
    match parts.next()? {
        Component::Prefix(p) if matches!(p.kind(), Prefix::Disk(_)) => path.push(p.as_os_str()),
        // on every computer these names are no folders
        Component::Prefix(p) if matches!(p.kind(), Prefix::UNC(_, share) if !["pipe", "mailslot", "ipc$"].iter().any(|n| share.eq_ignore_ascii_case(n))) => {
            path.push(p.as_os_str())
        }
        _ => return None,
    }
    // "C:name" means a file in whatever folder that drive last stood in
    if !matches!(parts.next(), Some(Component::RootDir)) {
        return None;
    }
    path.push("\\");
    for part in parts {
        match part {
            Component::Normal(name) => path.push(name),
            Component::ParentDir => _ = path.pop(),
            _ => {}
        }
    }
    Some(path)
}

/// "Bir%20Klas%C3%B6r" as browsers write it.
fn unescaped(link: &str) -> String {
    let bytes = link.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let code = (bytes[i] == b'%').then(|| link.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(code.unwrap_or(bytes[i]));
        i += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8(out).unwrap_or_else(|_| link.to_string())
}

/// The path as Windows is asked about it: taken literally, so that a file called "nul" is that file (otherwise it is a
/// device every program has open) and a very long path is no problem.
fn literal(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    PathBuf::from(match text.strip_prefix("\\\\") {
        Some(net) => format!("\\\\?\\UNC\\{net}"),
        None => format!("\\\\?\\{text}"),
    })
}

/// Back to the usual way to write it, in lower case, to compare paths.
fn plain_lower(path: &Path) -> String {
    let text = path.to_string_lossy();
    match (text.strip_prefix("\\\\?\\UNC\\"), text.strip_prefix("\\\\?\\")) {
        (Some(net), _) => format!("\\\\{net}").to_lowercase(),
        (_, Some(disk)) => disk.to_lowercase(),
        _ => text.to_lowercase(),
    }
}

/// One file or folder to ask about.
struct Item {
    /// See `literal`.
    path: PathBuf,
    /// As the page shows it.
    label: String,
    dir: bool,
    /// Its content is not on this PC (OneDrive): asked about only when it was named itself, by a question that reads
    /// nothing of it.
    away: bool,
}

impl Item {
    fn new(path: PathBuf, label: String, m: &std::fs::Metadata) -> Item {
        Item { path, label, dir: m.is_dir(), away: win::is_away(m) }
    }

    fn loads(&self) -> bool {
        !self.dir && self.path.extension().and_then(|e| e.to_str()).is_some_and(|e| LOADED.iter().any(|l| l.eq_ignore_ascii_case(e)))
    }
}

fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// The items asked about (`roots`, those that exist) and, for folders, everything below them. Links are listed but not
/// followed.
fn collect(roots: &mut Vec<PathBuf>, stopped: &dyn Fn() -> bool, out: &mut Users) -> Result<Vec<Item>, Fail> {
    let mut items = Vec::new();
    let mut todo: Vec<(PathBuf, String)> = Vec::new();
    let mut failed = Fail::Missing;
    let mut there = Vec::new();
    for root in roots.iter() {
        let path = literal(root);
        match std::fs::symlink_metadata(&path) {
            Ok(m) => there.push((root.clone(), path, m)),
            Err(e) => match e.kind() {
                std::io::ErrorKind::PermissionDenied => {
                    failed = Fail::Denied;
                    out.unread += 1;
                }
                std::io::ErrorKind::InvalidInput | std::io::ErrorKind::InvalidFilename => failed = Fail::Path,
                _ => {} // of several files one may be gone by now
            },
        }
    }
    if there.is_empty() {
        return Err(failed);
    }
    *roots = there.iter().map(|t| t.0.clone()).collect();
    // two of the same name from different folders are told apart by their whole paths
    let mut names: HashMap<String, u32> = HashMap::new();
    for root in roots.iter() {
        *names.entry(name_of(root).to_lowercase()).or_default() += 1;
    }
    for (root, path, m) in there {
        let mut label = name_of(&root);
        if names[&label.to_lowercase()] > 1 || (m.is_dir() && roots.len() == 1) {
            label = root.display().to_string();
        }
        let item = Item::new(path, label, &m);
        if item.dir {
            // a drive Windows does not answer for (some network drives) is not searched in vain
            if !out.folder && win::using(&item.path) == Err(Fail::Unsupported) {
                return Err(Fail::Unsupported);
            }
            out.folder = true;
            // with one folder its own name in front of every file says nothing
            let before = if roots.len() == 1 { String::new() } else { format!("{}\\", item.label.trim_end_matches('\\')) };
            todo.push((item.path.clone(), before));
        }
        items.push(item);
    }
    let start = Instant::now();
    while let Some((dir, before)) = todo.pop() {
        if stopped() {
            return Err(Fail::Stopped);
        }
        let Ok(list) = std::fs::read_dir(&dir) else {
            out.unread += 1;
            continue;
        };
        for e in list.flatten() {
            if items.len() >= MOST || start.elapsed() > WALK_TIME {
                out.more = true;
                return Ok(items);
            }
            let Ok(m) = e.metadata() else { continue };
            let item = Item::new(e.path(), format!("{before}{}", e.file_name().to_string_lossy()), &m);
            if item.away {
                out.away += 1; // also a folder whose list of files would have to be fetched
            } else if item.dir {
                todo.push((e.path(), format!("{}\\", item.label)));
            }
            items.push(item);
        }
    }
    Ok(items)
}

/// What a sieve says about an item.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sieved {
    Free,
    /// Someone holds it.
    Held,
    /// It says nothing about this one: Windows has to be asked.
    Unclear,
}

/// Which of the items are mapped into the memory of a running program, by their place in the list, and whether there was
/// time to look at every program.
fn mapped(roots: &[PathBuf], items: &[Item], pids: &[u32], stopped: &(dyn Fn() -> bool + Sync)) -> (HashSet<usize>, bool) {
    // the roots as Windows names them in there: \Device\HarddiskVolume3\...
    let names: Vec<(String, String)> = roots.iter().filter_map(|r| Some((plain_lower(r), win::device_name(&literal(r))?.to_lowercase()))).collect();
    let below: Vec<String> = names.iter().map(|n| n.1.clone()).collect();
    let (files, all) = win::mapped_files(pids, &below, stopped);
    if files.is_empty() {
        return (HashSet::new(), all);
    }
    let name = |path: &Path| {
        let path = plain_lower(path);
        names.iter().find_map(|(root, device)| path.strip_prefix(root.as_str()).map(|rest| format!("{device}{rest}")))
    };
    (items.iter().enumerate().filter(|(_, x)| !x.dir && name(&x.path).is_some_and(|n| files.contains(&n))).map(|(i, _)| i).collect(), all)
}

/// Which of many items Windows is asked about, in the order of how likely someone holds them, and how many it was too
/// late for. `mapped`: those known to be in use.
fn choose_items(items: &[Item], roots: usize, mapped: &HashSet<usize>, may_ask_rights: bool, until: Instant, stopped: &dyn Fn() -> bool) -> Result<(Vec<usize>, u32), Fail> {
    let special = |i: &Item| !i.away && (i.dir || i.loads());
    let many = |dirs: bool| items.iter().filter(|i| special(i) && i.dir == dirs).count() > FEW_SPECIAL;
    let (many_dirs, many_loaded) = (many(true), many(false));
    let mut out: Vec<(u8, usize)> = Vec::new();
    let mut late = 0;
    for (i, item) in items.iter().enumerate() {
        if i % 64 == 0 && stopped() {
            return Err(Fail::Stopped);
        }
        if item.away && i >= roots {
            continue;
        }
        if mapped.contains(&i) || i < roots {
            out.push((0, i));
            continue;
        }
        if Instant::now() > until {
            late += 1;
            continue;
        }
        let first = if item.dir { Sieved::Unclear } else { win::try_lock(&item.path) };
        // a library can be loaded without being open: free is no answer for it
        let said = match first {
            Sieved::Held => Sieved::Held,
            Sieved::Free if !item.loads() => Sieved::Free,
            _ if special(item) && may_ask_rights && (if item.dir { many_dirs } else { many_loaded }) => win::try_right(&item.path, item.dir),
            _ => Sieved::Unclear,
        };
        match said {
            Sieved::Free => {}
            Sieved::Held => out.push((0, i)),
            Sieved::Unclear => out.push((if item.loads() { 1 } else if item.dir { 2 } else { 3 }, i)),
        }
    }
    out.sort();
    Ok((out.into_iter().map(|x| x.1).collect(), late))
}

fn look(asked: &[String], stopped: &(dyn Fn() -> bool + Sync), may_ask_rights: bool) -> Result<Users, Fail> {
    let start = Instant::now();
    let mut seen = HashSet::new();
    let mut roots: Vec<PathBuf> = asked.iter().filter_map(|p| tidy(p)).filter(|p| seen.insert(plain_lower(p))).collect();
    if roots.is_empty() {
        return Err(Fail::Path);
    }
    let mut out = Users::default();
    let items = collect(&mut roots, stopped, &mut out)?;
    out.paths = roots.iter().map(|p| p.display().to_string()).collect();
    out.items = items.len() as u32;

    // each program with its start: a process id is used again
    let before: HashMap<u32, i64> = procs::list_now().unwrap_or_default().into_iter().map(|p| (p.0, p.2)).collect();
    let queue: Vec<usize> = if items.len() <= FEW {
        (0..items.len()).filter(|&i| i < roots.len() || !items[i].away).collect()
    } else {
        let pids: Vec<u32> = before.keys().copied().collect();
        let (mapped, all) = mapped(&roots, &items, &pids, stopped);
        out.hurried = !all;
        let (queue, late) = choose_items(&items, roots.len(), &mapped, may_ask_rights, start + SIEVE_TIME, stopped)?;
        out.unread += late;
        queue
    };
    let answered = ask_all(&items, &queue, start, stopped);

    // name (lower case) → (as Windows writes it, pids, items)
    let mut found: HashMap<String, (String, HashSet<u32>, HashSet<usize>)> = HashMap::new();
    // read after the answers: a program that has started since they began is in it, one that took over the id of a
    // program that ended meanwhile is not
    let running: HashMap<u32, String> =
        procs::list_now().unwrap_or_default().into_iter().filter(|p| before.get(&p.0).is_none_or(|start| *start == p.2)).map(|p| (p.0, p.3)).collect();
    if running.is_empty() {
        return Err(Fail::Failed);
    }
    let mut note = |pid: u32, item: usize| {
        // it can have ended since
        let Some(name) = running.get(&pid) else { return };
        let app = found.entry(name.to_lowercase()).or_insert_with(|| (name.clone(), HashSet::new(), HashSet::new()));
        app.1.insert(pid);
        app.2.insert(item);
    };
    // Programs that run from the folder are known without asking about each file.
    if out.folder && items.len() > FEW {
        let at: HashMap<String, usize> = items.iter().enumerate().filter(|i| i.1.loads()).map(|(i, x)| (plain_lower(&x.path), i)).collect();
        for &pid in running.keys() {
            if let Some(&i) = apps::exe_path(pid).and_then(|p| at.get(&p.to_lowercase())) {
                note(pid, i);
            }
        }
    }
    let mut refused = 0u32;
    let mut unsupported = 0u32;
    let mut answers = 0u32;
    for (i, answer) in answered {
        match answer {
            Ok(pids) => {
                answers += 1;
                pids.into_iter().for_each(|pid| note(pid, i));
            }
            Err(Fail::Unsupported) => unsupported += 1,
            Err(Fail::Missing) => answers += 1, // gone since it was listed: nobody holds it
            Err(_) => refused += 1,
        }
    }
    if stopped() {
        return Err(Fail::Stopped);
    }
    if answers == 0 && found.is_empty() && !queue.is_empty() {
        if unsupported > 0 {
            return Err(Fail::Unsupported);
        }
        if refused as usize == queue.len() && !out.folder {
            return Err(Fail::Denied);
        }
    }
    out.unread += queue.len() as u32 - answers;
    let windows = win::titles();
    out.apps = found
        .into_values()
        .map(|(name, pids, held)| {
            let mut pids: Vec<u32> = pids.into_iter().collect();
            pids.sort_unstable();
            let mut held: Vec<usize> = held.into_iter().collect();
            // what was asked about first, then as listed on disk
            held.sort_by_key(|&i| (i >= roots.len(), items[i].label.to_lowercase()));
            let window = best_window(&windows, &pids, held.iter().map(|&i| items[i].label.as_str())).map(|w| w.title.clone());
            User {
                files: held.iter().take(SHOWN).map(|&i| items[i].label.clone()).collect(),
                more: held.len().saturating_sub(SHOWN) as u32,
                name,
                pids,
                window,
            }
        })
        .collect();
    out.apps.sort_by_cached_key(|a| (a.window.is_none(), std::cmp::Reverse(a.files.len() as u32 + a.more), a.name.to_lowercase()));
    Ok(out)
}

/// Asks Windows about the queued items, several at a time, until the time is up.
fn ask_all(items: &[Item], queue: &[usize], start: Instant, stopped: &dyn Fn() -> bool) -> Vec<(usize, Result<Vec<u32>, Fail>)> {
    if queue.len() <= 2 {
        return queue.iter().map(|&i| (i, win::using(&items[i].path))).collect();
    }
    // Half of the PC at most: it is being used for something else, too.
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(2, 8).min(queue.len());
    let next = AtomicU64::new(0);
    let over = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    let mut out = Vec::new();
                    while !over.load(Ordering::Relaxed) && start.elapsed() < TIME {
                        let Some(&i) = queue.get(next.fetch_add(1, Ordering::Relaxed) as usize) else { break };
                        out.push((i, win::using(&items[i].path)));
                    }
                    out
                })
            })
            .collect();
        while workers.iter().any(|w| !w.is_finished()) {
            if stopped() {
                over.store(true, Ordering::Relaxed);
            }
            std::thread::sleep(Duration::from_millis(8));
        }
        workers.into_iter().flat_map(|w| w.join().unwrap_or_default()).collect()
    })
}

/// A window a person can go to.
#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    pub handle: isize,
    pub pid: u32,
    pub title: String,
}

/// Of several windows the one that shows the file: its title names it.
fn best_window<'a, 'f>(all: &'a [Window], pids: &[u32], mut files: impl Iterator<Item = &'f str>) -> Option<&'a Window> {
    let own: Vec<&Window> = all.iter().filter(|w| pids.contains(&w.pid)).collect();
    files
        .find_map(|f| {
            let stem = Path::new(f).file_stem()?.to_string_lossy().to_lowercase();
            own.iter().find(|w| !stem.is_empty() && w.title.to_lowercase().contains(&stem)).copied()
        })
        .or(own.first().copied())
}

/// "Go to its window": brings the window of one of these processes to the front. `files` = what they hold.
pub fn show_window(name: &str, pids: &[u32], files: &[String]) -> bool {
    let list = procs::list_now().unwrap_or_default();
    // the list on screen can be old, and process ids are used again
    let live: Vec<u32> = pids.iter().copied().filter(|p| list.iter().any(|x| x.0 == *p && x.3.eq_ignore_ascii_case(name))).collect();
    let windows = win::titles();
    best_window(&windows, &live, files.iter().map(String::as_str)).is_some_and(|w| win::to_front(w.handle))
}

/// What was copied: files in Explorer, or a path as text.
pub fn copied() -> Vec<String> {
    win::copied().into_iter().filter(|p| tidy(p).is_some()).take(64).collect()
}

/// Windows' own window for choosing a file or a folder; None when it was cancelled, an error when it did not open.
pub fn choose(owner: isize, folder: bool, title: &str) -> Result<Option<String>, String> {
    win::choose(owner, folder, title, win::registered_chooser)
}

#[cfg(windows)]
mod win {
    use super::{Fail, Sieved, Window};
    use std::collections::HashSet;
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;
    use windows::Wdk::Storage::FileSystem::{FileProcessIdsUsingFileInformation, NtQueryInformationFile};
    use windows::Win32::Foundation::{HANDLE, HWND, LPARAM};
    use windows::Win32::UI::Shell::IFileOpenDialog;
    use windows::Win32::System::IO::{CancelIoEx, DeviceIoControl, GetOverlappedResult, IO_STATUS_BLOCK, OVERLAPPED};
    use windows::core::{BOOL, HSTRING, PCWSTR};

    const READ_ATTRIBUTES: u32 = 0x80;
    const WRITE_DATA: u32 = 0x2;
    const DELETE: u32 = 0x1_0000;
    const SHARE_ALL: u32 = 7;
    /// Also folders; a link itself, not what it points to.
    const FLAGS: u32 = 0x0200_0000 | 0x0020_0000;

    fn open(path: &Path, access: u32, flags: u32) -> std::io::Result<std::fs::File> {
        use windows::Win32::Storage::FileSystem::{FILE_TYPE_DISK, GetFileType};
        let file = std::fs::OpenOptions::new().access_mode(access).share_mode(SHARE_ALL).custom_flags(FLAGS | flags).open(path)?;
        // never a device or a pipe
        if unsafe { GetFileType(HANDLE(file.as_raw_handle())) } != FILE_TYPE_DISK {
            return Err(std::io::ErrorKind::Unsupported.into());
        }
        Ok(file)
    }

    /// The path as the memory of a program names it: \Device\HarddiskVolume3\Users\...
    pub fn device_name(path: &Path) -> Option<String> {
        use windows::Win32::Storage::FileSystem::{GetFinalPathNameByHandleW, VOLUME_NAME_NT};
        let file = open(path, READ_ATTRIBUTES, 0).ok()?;
        let mut buf = vec![0u16; 32_768];
        let n = unsafe { GetFinalPathNameByHandleW(HANDLE(file.as_raw_handle()), &mut buf, VOLUME_NAME_NT) } as usize;
        // a drive itself ends in a backslash, a folder does not
        (n > 0 && n < buf.len()).then(|| String::from_utf16_lossy(&buf[..n]))
    }

    /// The files below these folders (device names in lower case) that are mapped into the memory of the programs, in
    /// lower case. Only the list of what is mapped is read, not the memory. Programs of other users and with
    /// administrator rights do not let themselves be looked into. Also: whether the time was enough for all.
    pub fn mapped_files(pids: &[u32], below: &[String], stopped: &(dyn Fn() -> bool + Sync)) -> (HashSet<String>, bool) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let next = AtomicUsize::new(0);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
        let all = std::sync::atomic::AtomicBool::new(true);
        let files = std::thread::scope(|s| {
            let workers: Vec<_> = (0..4)
                .map(|_| {
                    s.spawn(|| {
                        let mut out = HashSet::new();
                        while let Some(&pid) = pids.get(next.fetch_add(1, Ordering::Relaxed)) {
                            if stopped() || std::time::Instant::now() > until {
                                all.store(false, Ordering::Relaxed);
                                break;
                            }
                            mapped_by(pid, below, &mut out);
                        }
                        out
                    })
                })
                .collect();
            workers.into_iter().flat_map(|w| w.join().unwrap_or_default()).collect()
        });
        (files, all.into_inner())
    }

    fn mapped_by(pid: u32, below: &[String], out: &mut HashSet<String>) {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Memory::{MEM_IMAGE, MEM_MAPPED, MEMORY_BASIC_INFORMATION, VirtualQueryEx};
        use windows::Win32::System::ProcessStatus::GetMappedFileNameW;
        use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_INFORMATION};
        if pid <= 4 {
            return;
        }
        let Ok(process) = (unsafe { OpenProcess(PROCESS_QUERY_INFORMATION, false, pid) }) else { return };
        let mut name = vec![0u16; 2048];
        let mut at = 0usize;
        loop {
            let mut m = MEMORY_BASIC_INFORMATION::default();
            if unsafe { VirtualQueryEx(process, Some(at as *const _), &mut m, size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 {
                break;
            }
            // each mapping once, at its beginning
            if (m.Type == MEM_MAPPED || m.Type == MEM_IMAGE) && m.BaseAddress == m.AllocationBase {
                let n = unsafe { GetMappedFileNameW(process, m.BaseAddress, &mut name) } as usize;
                let file = String::from_utf16_lossy(&name[..n]).to_lowercase();
                if below.iter().any(|b| file.starts_with(b.as_str())) {
                    out.insert(file);
                }
            }
            match (m.BaseAddress as usize).checked_add(m.RegionSize) {
                Some(end) if end > at => at = end,
                _ => break,
            }
        }
        let _ = unsafe { CloseHandle(process) };
    }

    /// The first sieve: is this the only one who has the file open?
    pub fn try_lock(path: &Path) -> Sieved {
        const OVERLAPPED_IO: u32 = 0x4000_0000;
        const FSCTL_REQUEST_FILTER_OPLOCK: u32 = 0x9_005C;
        const ERROR_OPLOCK_NOT_GRANTED: i32 = 300;
        const ERROR_IO_PENDING: i32 = 997;
        let file = match open(path, READ_ATTRIBUTES, OVERLAPPED_IO).map_err(|e| e.raw_os_error()) {
            Ok(f) => f,
            Err(Some(2 | 3)) => return Sieved::Free, // gone since it was listed
            Err(_) => return Sieved::Unclear,
        };
        let h = HANDLE(file.as_raw_handle());
        let mut io = OVERLAPPED::default();
        let answer = unsafe { DeviceIoControl(h, FSCTL_REQUEST_FILTER_OPLOCK, None, 0, None, 0, None, Some(&mut io)) };
        if answer.is_ok() {
            return Sieved::Unclear;
        }
        match std::io::Error::last_os_error().raw_os_error() {
            // granted: Windows keeps the request open for as long as the lock holds, so it is taken back at once
            Some(ERROR_IO_PENDING) => {
                let mut n = 0u32;
                unsafe {
                    let _ = CancelIoEx(h, Some(&io));
                    // `io` belongs to Windows until the request has ended
                    let _ = GetOverlappedResult(h, &io, &mut n, true);
                }
                Sieved::Free
            }
            Some(ERROR_OPLOCK_NOT_GRANTED) => Sieved::Held,
            _ => Sieved::Unclear,
        }
    }

    /// The second sieve, for folders and for programs and libraries: the right to delete or to write.
    pub fn try_right(path: &Path, dir: bool) -> Sieved {
        match open(path, if dir { DELETE } else { WRITE_DATA }, 0).map_err(|e| e.raw_os_error()) {
            Ok(_) | Err(Some(2 | 3)) => Sieved::Free,
            Err(Some(32 | 33)) => Sieved::Held,
            Err(_) => Sieved::Unclear,
        }
    }

    /// Offline, or fetched when opened or read.
    pub fn is_away(m: &std::fs::Metadata) -> bool {
        m.file_attributes() & (0x1000 | 0x4_0000 | 0x40_0000) != 0
    }

    /// The processes that have this file or folder open or loaded.
    pub fn using(path: &Path) -> Result<Vec<u32>, Fail> {
        const TOO_SHORT: [u32; 3] = [0xC000_0004, 0x8000_0005, 0xC000_0023];
        const ACCESS_DENIED: u32 = 0xC000_0022;
        // reading the attributes alone is no use of the file: this question does not find itself
        let file = open(path, READ_ATTRIBUTES, 0).map_err(|e| match e.raw_os_error() {
            Some(2 | 3) => Fail::Missing,
            _ if e.kind() == std::io::ErrorKind::Unsupported => Fail::Unsupported,
            _ => Fail::Denied,
        })?;
        // a count, then one number per process, each on 8 bytes
        let mut buf = vec![0u64; 512];
        for _ in 0..6 {
            let mut io = IO_STATUS_BLOCK::default();
            let status = unsafe {
                NtQueryInformationFile(
                    HANDLE(file.as_raw_handle()),
                    &mut io,
                    buf.as_mut_ptr().cast(),
                    (buf.len() * 8) as u32,
                    FileProcessIdsUsingFileInformation,
                )
            };
            if TOO_SHORT.contains(&(status.0 as u32)) {
                buf.resize(buf.len() * 4, 0);
                continue;
            }
            if status.0 < 0 {
                return Err(if status.0 as u32 == ACCESS_DENIED { Fail::Denied } else { Fail::Unsupported });
            }
            let count = (buf[0] as u32 as usize).min(buf.len() - 1);
            return Ok(buf[1..=count].iter().map(|&p| p as u32).collect());
        }
        Err(Fail::Unsupported)
    }

    /// Windows Security > Ransomware protection > Controlled folder access (also when it only takes notes).
    pub fn writes_are_guarded() -> bool {
        use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
        use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW};
        const KEY: &str = r"Microsoft\Windows Defender\Windows Defender Exploit Guard\Controlled Folder Access";
        ["SOFTWARE", r"SOFTWARE\Policies"].iter().any(|root| {
            let key = HSTRING::from(format!("{root}\\{KEY}"));
            let name = HSTRING::from("EnableControlledFolderAccess");
            let (mut value, mut size) = (0u32, 4u32);
            let r = unsafe {
                RegGetValueW(HKEY_LOCAL_MACHINE, &key, &name, RRF_RT_REG_DWORD, None, Some((&mut value as *mut u32).cast()), Some(&mut size))
            };
            // not allowed to know: better slow than a warning for every file
            if r.is_ok() { value != 0 } else { r != ERROR_FILE_NOT_FOUND }
        })
    }

    /// Every window with a title that a person can see or has minimized, the front one first.
    pub fn titles() -> Vec<Window> {
        use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
        use windows::Win32::UI::WindowsAndMessaging::{
            EnumWindows, GWL_EXSTYLE, GetWindowLongW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, WS_EX_TOOLWINDOW,
        };
        unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> BOOL {
            unsafe {
                let out = &mut *(lparam.0 as *mut Vec<Window>);
                let mut cloaked = 0u32;
                let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4);
                let tool = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0;
                if !IsWindowVisible(hwnd).as_bool() || cloaked != 0 || tool {
                    return BOOL(1);
                }
                // a window of another program answers from memory: one that hangs does not hold this up
                let mut text = [0u16; 256];
                let n = GetWindowTextW(hwnd, &mut text).max(0) as usize;
                let mut pid = 0u32;
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                if n > 0 {
                    out.push(Window { handle: hwnd.0 as isize, pid, title: String::from_utf16_lossy(&text[..n]) });
                }
                BOOL(1)
            }
        }
        let mut out: Vec<Window> = Vec::new();
        let _ = unsafe { EnumWindows(Some(visit), LPARAM(&mut out as *mut _ as isize)) };
        out
    }

    pub fn to_front(handle: isize) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::{IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindowAsync};
        let hwnd = HWND(handle as *mut _);
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindowAsync(hwnd, SW_RESTORE);
            }
            SetForegroundWindow(hwnd).as_bool()
        }
    }

    /// The list Explorer puts on the clipboard for copied files.
    pub fn files_in(list: windows::Win32::UI::Shell::HDROP) -> Vec<String> {
        use windows::Win32::UI::Shell::DragQueryFileW;
        unsafe {
            (0..DragQueryFileW(list, u32::MAX, None).min(64))
                .map(|i| {
                    let mut buf = vec![0u16; DragQueryFileW(list, i, None) as usize + 1];
                    let n = DragQueryFileW(list, i, Some(&mut buf)) as usize;
                    String::from_utf16_lossy(&buf[..n])
                })
                .collect()
        }
    }

    pub fn copied() -> Vec<String> {
        use windows::Win32::Foundation::HGLOBAL;
        use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
        use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
        use windows::Win32::UI::Shell::HDROP;
        const TEXT: u32 = 13;
        const FILES: u32 = 15;
        // another program can have it open for a moment
        if !(0..8).any(|i| {
            if i > 0 {
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            unsafe { OpenClipboard(None) }.is_ok()
        }) {
            return Vec::new();
        }
        let mut out = Vec::new();
        unsafe {
            if let Ok(h) = GetClipboardData(FILES) {
                out = files_in(HDROP(h.0));
            } else if let Ok(h) = GetClipboardData(TEXT) {
                let mem = HGLOBAL(h.0);
                let p = GlobalLock(mem) as *const u16;
                if !p.is_null() {
                    // a path, not a book
                    let units = std::slice::from_raw_parts(p, (GlobalSize(mem) / 2).min(8192));
                    let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
                    out.extend(String::from_utf16_lossy(&units[..end]).lines().filter(|l| !l.trim().is_empty()).map(str::to_string));
                    let _ = GlobalUnlock(mem);
                }
            }
            let _ = CloseClipboard();
        }
        out
    }

    type NewChooser = fn() -> windows::core::Result<IFileOpenDialog>;

    /// The one Windows hands out: its own, or that of a file manager that has taken its place.
    pub fn registered_chooser() -> windows::core::Result<IFileOpenDialog> {
        use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
        unsafe { CoCreateInstance(&windows::Win32::UI::Shell::FileOpenDialog, None, CLSCTX_INPROC_SERVER) }
    }

    pub fn choose(owner: isize, folder: bool, title: &str, new_chooser: NewChooser) -> Result<Option<String>, String> {
        const CANCELLED: i32 = 0x800704C7_u32 as i32;
        use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoTaskMemFree, CoUninitialize};
        use windows::Win32::UI::Shell::{
            FOS_DONTADDTORECENT, FOS_FORCEFILESYSTEM, FOS_NODEREFERENCELINKS, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
        };
        let title = HSTRING::from(title);
        // the dialog needs a thread of its own kind, which the callers' threads are not
        std::thread::spawn(move || unsafe {
            let ready = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            let chosen = (|| -> windows::core::Result<Option<String>> {
                let dialog = new_chooser()?;
                let mut options = dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NODEREFERENCELINKS | FOS_DONTADDTORECENT;
                if folder {
                    options |= FOS_PICKFOLDERS;
                }
                dialog.SetOptions(options)?;
                let _ = dialog.SetTitle(PCWSTR(title.as_ptr()));
                match dialog.Show(Some(HWND(owner as *mut _))) {
                    Err(e) if e.code().0 == CANCELLED => return Ok(None),
                    shown => shown?,
                }
                let text = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
                let path = text.to_string().ok();
                CoTaskMemFree(Some(text.0 as *const _));
                Ok(path)
            })();
            if ready.is_ok() {
                CoUninitialize();
            }
            chosen.map_err(|e| format!("{:08x} {}", e.code().0, e.message()))
        })
        .join()
        .unwrap_or_else(|_| Err("thread".into()))
    }
}

#[cfg(not(windows))]
mod win {
    use super::{Fail, Sieved, Window};
    use std::path::Path;

    pub fn try_lock(_: &Path) -> Sieved {
        Sieved::Unclear
    }
    pub fn try_right(_: &Path, _: bool) -> Sieved {
        Sieved::Unclear
    }
    pub fn device_name(_: &Path) -> Option<String> {
        None
    }
    pub fn mapped_files(_: &[u32], _: &[String], _: &(dyn Fn() -> bool + Sync)) -> (std::collections::HashSet<String>, bool) {
        (Default::default(), false)
    }
    pub fn is_away(_: &std::fs::Metadata) -> bool {
        false
    }
    pub fn using(_: &Path) -> Result<Vec<u32>, Fail> {
        Err(Fail::Unsupported)
    }
    pub fn writes_are_guarded() -> bool {
        false
    }
    pub fn titles() -> Vec<Window> {
        Vec::new()
    }
    pub fn to_front(_: isize) -> bool {
        false
    }
    pub fn copied() -> Vec<String> {
        Vec::new()
    }
    pub fn registered_chooser() {}
    pub fn choose(_: isize, _: bool, _: &str, _: fn()) -> Result<Option<String>, String> {
        Err("unsupported".into())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::process::CommandExt;
    use std::process::{Child, Command, Stdio};

    const NO_WINDOW: u32 = 0x0800_0000;

    /// A folder of its own, removed at the end.
    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Dir {
            let d = std::env::temp_dir().join(format!("pt_who_{name}_{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Dir(d)
        }

        fn file(&self, name: &str) -> PathBuf {
            let p = self.0.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "x").unwrap();
            p
        }

        /// More files than are asked about one by one.
        fn fill(&self) {
            (0..80).for_each(|i| drop(self.file(&format!("dolu\\{i}.txt"))));
        }

        fn who(&self) -> Users {
            ask(&self.0)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn ask(p: &Path) -> Users {
        look(&[p.display().to_string()], &|| false, true).unwrap()
    }

    /// cmd.exe that waits for a key it never gets; ended when dropped.
    struct Holder(Child);

    impl Holder {
        fn start(exe: &Path, dir: &Path, out: Stdio) -> Holder {
            let c = Command::new(exe).args(["/d", "/c", "pause"]).current_dir(dir).stdin(Stdio::piped()).stdout(out).stderr(Stdio::null()).creation_flags(NO_WINDOW).spawn().unwrap();
            std::thread::sleep(Duration::from_millis(250));
            Holder(c)
        }
    }

    impl Drop for Holder {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn cmd() -> PathBuf {
        PathBuf::from(std::env::var("ComSpec").unwrap())
    }

    fn holds(u: &Users, name: &str, pid: u32) -> Vec<String> {
        u.apps.iter().find(|a| a.name.eq_ignore_ascii_case(name) && a.pids.contains(&pid)).map(|a| a.files.clone()).unwrap_or_default()
    }

    #[test]
    fn a_path_is_understood_as_people_have_it() {
        let ok = |s: &str| tidy(s).map(|p| p.display().to_string());
        assert_eq!(ok("  \"C:\\Bir Klasör\\açık dosya.docx\"\r\n"), Some("C:\\Bir Klasör\\açık dosya.docx".into()));
        assert_eq!(ok("C:/a/b.txt"), Some("C:\\a\\b.txt".into()));
        assert_eq!(ok("\n\n\"C:\\ilk.txt\"\n\"C:\\ikinci.txt\""), Some("C:\\ilk.txt".into()));
        assert_eq!(ok("\\\\sunucu\\paylaşım\\x"), Some("\\\\sunucu\\paylaşım\\x".into()));
        assert_eq!(ok("file:///C:/Bir%20Klas%C3%B6r/100%25.txt"), Some("C:\\Bir Klasör\\100%.txt".into()));
        assert_eq!(ok("C:\\a\\100%25 'x'"), Some("C:\\a\\100%25 'x'".into()), "a name as it is on disk is not touched");
        assert_eq!(ok("'C:\\a b\\c'"), Some("C:\\a b\\c".into()));
        assert_eq!(ok("C:\\a\\.\\b\\..\\c\\"), Some("C:\\a\\c".into()));
        assert_eq!(ok("C:\\..\\.."), Some("C:\\".into()));
        for bad in ["", "  ", "rapor.docx", "..\\x", "C:rapor.docx", "\\\\.\\pipe\\x", "\\\\?\\C:\\x", "\\\\.\\C:", "https://a.b/c", "C:\\a\0b", "\\\\localhost\\pipe\\x", "\\\\localhost\\PIPE\\x", "\\\\localhost\\IPC$\\x"] {
            assert_eq!(ok(bad), None, "{bad:?}");
        }
        assert_eq!(look(&["rapor.docx".into()], &|| false, true).unwrap_err(), Fail::Path);
        assert_eq!(look(&["C:\\böyle\\bir\\dosya\\yok.txt".into()], &|| false, true).unwrap_err(), Fail::Missing);
    }

    #[test]
    fn a_file_names_who_has_it_open_and_nobody_once_it_is_closed() {
        let d = Dir::new("file");
        let f = d.file("açık dosya.txt");
        let u = ask(&f);
        assert!(u.apps.is_empty() && !u.folder && (u.items, u.unread) == (1, 0), "{u:?}");
        let h = Holder::start(&cmd(), Path::new("C:\\"), Stdio::from(std::fs::File::create(&f).unwrap()));
        let u = ask(&f);
        assert_eq!(holds(&u, "cmd.exe", h.0.id()), ["açık dosya.txt"], "{u:?}");
        assert_eq!(u.apps.len(), 1);
        drop(h);
        assert!(ask(&f).apps.is_empty());
        // also one that would let it be deleted, and this program itself
        let kept = std::fs::OpenOptions::new().read(true).share_mode(7).open(&f).unwrap();
        assert_eq!(ask(&f).apps[0].pids, [std::process::id()]);
        drop(kept);
    }

    #[test]
    fn a_big_folder_names_the_files_the_running_program_and_who_stands_in_it() {
        let d = Dir::new("folder");
        d.fill();
        let u = d.who();
        assert!(u.apps.is_empty() && u.folder && u.unread == 0 && !u.more && u.items == 82, "{u:?}");
        let held = d.file("iç\\rapor.txt");
        let one = Holder::start(&cmd(), Path::new("C:\\"), Stdio::from(std::fs::File::create(&held).unwrap()));
        std::fs::create_dir(d.0.join("durulan")).unwrap();
        let two = Holder::start(&cmd(), &d.0.join("durulan"), Stdio::null());
        let exe = d.0.join("dolu\\kopya.exe");
        std::fs::copy(cmd(), &exe).unwrap();
        let three = Holder::start(&exe, Path::new("C:\\"), Stdio::null());
        let u = d.who();
        assert_eq!(holds(&u, "cmd.exe", one.0.id()), ["durulan", "iç\\rapor.txt"], "one program, all it holds: {u:?}");
        assert_eq!((u.unread, u.more, u.away, u.hurried), (0, false, 0, false));
        assert!(holds(&u, "cmd.exe", two.0.id()).contains(&"durulan".to_string()));
        assert_eq!(holds(&u, "kopya.exe", three.0.id()), ["dolu\\kopya.exe"]);
        // where Windows guards the folders no right is asked for: the same answer
        let slow = look(&[d.0.display().to_string()], &|| false, false).unwrap();
        assert_eq!((slow.apps.len(), slow.unread), (u.apps.len(), 0), "{slow:?}");
        // the running program alone, asked about directly
        assert_eq!(holds(&ask(&exe), "kopya.exe", three.0.id()), ["kopya.exe"]);
        // and nothing was changed by looking
        assert_eq!(std::fs::read_to_string(d.0.join("dolu\\7.txt")).unwrap(), "x");
    }

    #[test]
    fn the_sieve_sees_every_open_file_and_is_in_nobodys_way() {
        let d = Dir::new("sieve");
        let f = d.file("a.txt");
        assert_eq!(win::try_lock(&f), Sieved::Free);
        let open = |access: u32, share: u32| std::fs::OpenOptions::new().access_mode(access).share_mode(share).open(&f).unwrap();
        for (access, share) in [(0x8000_0000, 7), (0x8000_0000, 1), (0x4000_0000, 0), (0x1_0000, 7)] {
            let kept = open(access, share);
            assert_eq!(win::try_lock(&f), Sieved::Held, "access {access:x}, share {share}");
            drop(kept);
            assert_eq!(win::try_lock(&f), Sieved::Free);
        }
        // another program that wants the file for itself alone, all the time, while it is being sieved
        let over = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|s| {
            s.spawn(|| {
                for _ in 0..3000 {
                    let _ = win::try_lock(&f);
                }
                over.store(true, Ordering::Relaxed);
            });
            let mut opened = 0;
            while !over.load(Ordering::Relaxed) {
                drop(open(0xC000_0000, 0));
                opened += 1;
            }
            assert!(opened > 100, "{opened}");
        });
        assert_eq!(win::try_lock(&d.0.join("yok.txt")), Sieved::Free);
    }

    #[test]
    fn hundreds_of_folders_and_libraries_are_sieved_too() {
        let d = Dir::new("special");
        for i in 0..FEW_SPECIAL + 40 {
            d.file(&format!("k{i}\\boş.dll"));
        }
        let exe = d.0.join("k7\\kopya.exe");
        std::fs::copy(cmd(), &exe).unwrap();
        let one = Holder::start(&exe, &d.0.join("k9"), Stdio::null());
        let items = collect(&mut vec![d.0.clone()], &|| false, &mut Users::default()).unwrap();
        let choose = |rights: bool, time: Duration| choose_items(&items, 1, &HashSet::new(), rights, Instant::now() + time, &|| false).unwrap();
        let (queue, late) = choose(true, TIME);
        assert_eq!(late, 0);
        let asked: Vec<&str> = queue.iter().map(|&i| items[i].label.as_str()).collect();
        assert!(asked.len() <= 4 && asked.contains(&"k9") && asked.contains(&"k7\\kopya.exe"), "{asked:?}");
        let mut held = holds(&d.who(), "kopya.exe", one.0.id());
        held.sort();
        assert_eq!(held, ["k7\\kopya.exe", "k9"]);
        assert_eq!(choose(false, TIME).0.len(), items.len(), "guarded: every one has to be asked about");
        // out of time: what was named itself is asked about, the rest is counted
        std::thread::sleep(Duration::from_millis(2));
        assert_eq!(choose(true, Duration::ZERO), (vec![0], items.len() as u32 - 1));
    }

    /// Shells leave files called "nul" behind; by its usual path that name is a device which every program has open.
    #[test]
    fn a_file_called_nul_is_a_file() {
        for many in [false, true] {
            let d = Dir::new(if many { "nul_many" } else { "nul" });
            let nul = literal(&d.0.join("nul"));
            std::fs::write(&nul, "x").unwrap();
            if many {
                d.fill();
            }
            let u = d.who();
            assert!(u.apps.is_empty() && u.unread == 0, "{u:?}");
            assert!(ask(&d.0.join("nul")).apps.is_empty());
            let kept = std::fs::File::open(&nul).unwrap();
            assert_eq!(holds(&d.who(), &own_name(), std::process::id()), ["nul"]);
            assert_eq!(holds(&ask(&d.0.join("nul")), &own_name(), std::process::id()), ["nul"]);
            drop(kept);
            std::fs::remove_file(&nul).unwrap();
        }
    }

    fn own_name() -> String {
        name_of(&std::env::current_exe().unwrap())
    }

    /// A file mapped into memory whose handle is closed is open nowhere, and still in use.
    #[test]
    fn files_only_mapped_into_memory_are_found_in_a_big_folder() {
        use windows::Win32::Foundation::{CloseHandle, HANDLE};
        use windows::Win32::System::Memory::{CreateFileMappingW, FILE_MAP_READ, MapViewOfFile, PAGE_READONLY, UnmapViewOfFile};
        let d = Dir::new("mapped");
        d.fill();
        let f = d.file("dolu\\Eşlenen.pack");
        let view = {
            let file = std::fs::File::open(&f).unwrap();
            unsafe {
                let map = CreateFileMappingW(HANDLE(std::os::windows::io::AsRawHandle::as_raw_handle(&file)), None, PAGE_READONLY, 0, 0, None).unwrap();
                let view = MapViewOfFile(map, FILE_MAP_READ, 0, 0, 0);
                CloseHandle(map).unwrap();
                view
            }
        };
        assert_eq!(win::try_lock(&f), Sieved::Free, "the first sieve does not see it");
        assert_eq!(holds(&d.who(), &own_name(), std::process::id()), ["dolu\\Eşlenen.pack"]);
        unsafe { UnmapViewOfFile(view).unwrap() };
        assert!(d.who().apps.is_empty());
    }

    #[test]
    fn equal_names_are_told_apart() {
        let d = Dir::new("same");
        let (a, b) = (d.file("bir\\aynı.txt"), d.file("iki\\aynı.txt"));
        let _kept = (std::fs::File::open(&a).unwrap(), std::fs::File::open(&b).unwrap());
        let text = |p: &Path| p.display().to_string();
        let gone = text(&d.0.join("silinmiş.txt"));
        let u = look(&[text(&a), gone, text(&b), text(&a)], &|| false, true).unwrap();
        assert_eq!(u.paths, [text(&a), text(&b)], "one that is gone does not spoil the others");
        assert_eq!(holds(&u, &own_name(), std::process::id()), [text(&a), text(&b)]);
        // a folder in a folder of the same name
        d.file("proje\\proje\\x.txt");
        let (outer, inner) = (d.0.join("proje"), d.0.join("proje\\proje"));
        let (_one, _two) = (Holder::start(&cmd(), &outer, Stdio::null()), Holder::start(&cmd(), &inner, Stdio::null()));
        let u = ask(&outer);
        assert_eq!(u.apps.iter().find(|x| x.name.eq_ignore_ascii_case("cmd.exe")).unwrap().files, [text(&outer), "proje".into()]);
    }

    #[test]
    fn the_newest_question_wins_in_whatever_order_they_arrive() {
        let d = Dir::new("order");
        let p = [d.file("a.txt").display().to_string()];
        assert!(who(&p, 10).is_ok());
        assert_eq!(who(&p, 9).unwrap_err(), Fail::Stopped);
        stop(8);
        assert!(who(&p, 11).is_ok());
        stop(12);
        assert_eq!(who(&p, 11).unwrap_err(), Fail::Stopped);
    }

    #[test]
    fn a_link_out_of_the_folder_is_not_followed() {
        let d = Dir::new("link");
        d.file("içeride\\a.txt");
        let out = Dir::new("link_out");
        let far = out.file("uzak.txt");
        let ok = Command::new(cmd()).args(["/d", "/c", "mklink", "/J"]).arg(d.0.join("köprü")).arg(&out.0).stdout(Stdio::null()).creation_flags(NO_WINDOW).status().unwrap();
        assert!(ok.success());
        let kept = std::fs::File::open(&far).unwrap();
        let u = d.who();
        assert!(u.apps.is_empty() && u.items == 4, "{u:?}");
        drop(kept);
        std::fs::remove_dir(d.0.join("köprü")).unwrap();
        assert!(far.exists());
    }

    #[test]
    fn several_files_at_once_and_a_search_that_is_given_up() {
        let d = Dir::new("many");
        let (a, b) = (d.file("a.txt"), d.file("klasör\\b.txt"));
        let kept = std::fs::File::open(&b).unwrap();
        let u = look(&[a.display().to_string(), d.0.join("klasör").display().to_string()], &|| false, true).unwrap();
        assert_eq!((u.paths.len(), u.apps[0].files.as_slice()), (2, &["klasör\\b.txt".to_string()][..]), "{u:?}");
        drop(kept);
        assert_eq!(look(&[d.0.display().to_string()], &|| true, true).unwrap_err(), Fail::Stopped);
    }

    /// Without touching the real clipboard: the list as Explorer lays it out (DROPFILES, then the paths).
    #[test]
    fn files_copied_in_explorer_are_read_with_their_full_paths() {
        use windows::Win32::Foundation::GlobalFree;
        use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
        use windows::Win32::UI::Shell::HDROP;
        let mut bytes: Vec<u8> = [20u32, 0, 0, 0, 1].iter().flat_map(|v| v.to_le_bytes()).collect();
        let long = format!("C:\\{}\\uzun.txt", "klasör\\".repeat(60).trim_end_matches('\\'));
        for p in ["C:\\Bir Klasör\\açık dosya.docx", long.as_str()] {
            bytes.extend(p.encode_utf16().chain(Some(0)).flat_map(|c| c.to_le_bytes()));
        }
        bytes.extend([0, 0]);
        unsafe {
            let mem = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).unwrap();
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), GlobalLock(mem).cast(), bytes.len());
            let _ = GlobalUnlock(mem);
            assert_eq!(win::files_in(HDROP(mem.0)), ["C:\\Bir Klasör\\açık dosya.docx".to_string(), long]);
            let _ = GlobalFree(Some(mem));
        }
    }

    /// Windows' own window for choosing, straight from its file. The registered one may be that of a file manager,
    /// which opens it on the desktop in front of the user, wherever the test runs.
    fn windows_own_chooser() -> windows::core::Result<windows::Win32::UI::Shell::IFileOpenDialog> {
        use windows::Win32::Foundation::{E_FAIL, HMODULE};
        use windows::Win32::System::Com::IClassFactory;
        use windows::Win32::System::LibraryLoader::{
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleHandleExW, GetProcAddress, LoadLibraryW,
        };
        use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog};
        use windows::core::{GUID, HRESULT, Interface, PCWSTR, s, w};
        type GetClass = unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut std::ffi::c_void) -> HRESULT;
        unsafe {
            let own = LoadLibraryW(w!("C:\\Windows\\System32\\comdlg32.dll"))?;
            let get: GetClass = std::mem::transmute(GetProcAddress(own, s!("DllGetClassObject")).ok_or(E_FAIL)?);
            let mut factory = std::ptr::null_mut();
            get(&FileOpenDialog, &IClassFactory::IID, &mut factory).ok()?;
            let dialog: IFileOpenDialog = IClassFactory::from_raw(factory).CreateInstance(None)?;
            // really Windows' own: its functions lie in that file
            let functions = *(dialog.as_raw() as *const *const u16);
            let mut whose = HMODULE::default();
            GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, PCWSTR(functions), &mut whose)?;
            if whose == own { Ok(dialog) } else { Err(E_FAIL.into()) }
        }
    }

    /// Only on the hidden desktop (`pt_secici.sh`): it opens a window.
    #[test]
    #[ignore = "opens a window"]
    fn chooser() {
        app_kit::libraries::from_windows_only(); // as in main
        let out = std::env::var("SECICI_SONUC").expect("only through pt_secici.sh");
        let folder = std::env::var("SECICI_KLASOR").is_ok();
        std::fs::write(out, format!("{:?}", win::choose(0, folder, "Deneme", windows_own_chooser))).unwrap();
    }

    #[test]
    fn the_window_whose_title_names_the_file_wins() {
        let w = |pid, title: &str| Window { handle: pid as isize, pid, title: title.into() };
        let all = [w(1, "Başka.docx - Word"), w(1, "RAPOR.docx - Word"), w(2, "Not Defteri")];
        let best = |pids: &[u32], files: &[&str]| best_window(&all, pids, files.iter().copied()).map(|w| w.title.clone());
        assert_eq!(best(&[1], &["iç\\Rapor.docx"]), Some("RAPOR.docx - Word".into()));
        assert_eq!(best(&[1], &["x.docx"]), Some("Başka.docx - Word".into()));
        assert_eq!(best(&[3], &["x"]), None);
        assert!(!show_window("böyle bir program yok.exe", &[std::process::id()], &[]), "the process id alone is not enough");
    }

    #[test]
    #[ignore = "timing: run with --ignored --nocapture"]
    fn timing() {
        for p in [r"C:\Program Files\Common Files", r"C:\Program Files", r"C:\Windows\System32\drivers", r"C:\pagefile.sys", r"\\localhost\C$\Windows\win.ini"] {
            let t = Instant::now();
            match look(&[p.to_string()], &|| false, true) {
                Ok(u) => println!("{p}: {:.2} s, {} items, {} unread, more {}, {:?}", t.elapsed().as_secs_f64(), u.items, u.unread, u.more, u.apps.iter().map(|a| format!("{} {} [{}]", a.name, a.files.len() as u32 + a.more, a.window.is_some())).collect::<Vec<_>>()),
                Err(e) => println!("{p}: {:.2} s, {e:?}", t.elapsed().as_secs_f64()),
            }
        }
    }
}

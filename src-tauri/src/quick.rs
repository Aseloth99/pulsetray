//! A click on the icon has to open the popup on a busy PC too. A program that puts itself above the others (a game, a
//! render) and keeps every core busy left nothing for an ordinary one: the click waited until Windows' own rescue for
//! starved threads, which comes after about four seconds. So PulseTray stands a step above the ordinary programs (Task
//! Manager stands two above), and so do its web views while the popup is open. They hardly use the processor.
#[cfg(windows)]
use windows::Win32::System::Threading::{
    ABOVE_NORMAL_PRIORITY_CLASS, GetCurrentProcess, GetPriorityClass, NORMAL_PRIORITY_CLASS, OpenProcess, PROCESS_CREATION_FLAGS,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION, SetPriorityClass,
};

/// At the start, on the thread the windows live on.
pub fn begin() {
    #[cfg(windows)]
    unsafe {
        // (somebody who started it with a lower priority meant it)
        if GetPriorityClass(GetCurrentProcess()) == NORMAL_PRIORITY_CLASS.0 {
            let _ = SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS);
        }
    }
    crate::raise_thread();
}

/// The class a web view process gets; `None`: it stays as it is. Chromium itself keeps the ones of hidden pages at idle
/// (it does so again when the popup closes) and its graphics process above normal: only the ordinary ones are moved.
#[cfg(windows)]
fn class_for(now: u32) -> Option<PROCESS_CREATION_FLAGS> {
    (now == NORMAL_PRIORITY_CLASS.0).then_some(ABOVE_NORMAL_PRIORITY_CLASS)
}

/// The popup (or the menu) opens: its web view processes go ahead too. The page's own process is still idle at that moment (it was
/// hidden) and becomes an ordinary one a little later, so this looks a few times.
pub fn web_views() {
    #[cfg(windows)]
    std::thread::spawn(|| {
        crate::raise_thread();
        for wait in [0u64, 40, 80, 160, 320] {
            std::thread::sleep(std::time::Duration::from_millis(wait));
            let Some(list) = crate::procs::list_now() else { return };
            for pid in crate::procs::web_views(&list, std::process::id()) {
                raise(pid);
            }
        }
    });
}

#[cfg(windows)]
fn raise(pid: u32) {
    use windows::Win32::Foundation::CloseHandle;
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return };
        if let Some(class) = class_for(GetPriorityClass(h)) {
            let _ = SetPriorityClass(h, class);
        }
        let _ = CloseHandle(h);
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, IDLE_PRIORITY_CLASS};

    #[test]
    fn only_ordinary_web_view_processes_are_moved() {
        assert_eq!(class_for(NORMAL_PRIORITY_CLASS.0), Some(ABOVE_NORMAL_PRIORITY_CLASS));
        for other in [IDLE_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, ABOVE_NORMAL_PRIORITY_CLASS] {
            assert_eq!(class_for(other.0), None, "a hidden page's process stays out of the way");
        }
    }
}

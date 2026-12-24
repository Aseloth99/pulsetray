//! Sensor support runs only while PulseTray does: its scheduled tasks (lhmsetup.rs) have no trigger of their own, and
//! their access list lets the signed-in user start and stop them, and nothing else. PulseTray starts them when nothing
//! answers on LHM's port and stops them when it quits, when the feature is switched off and when the session ends
//! (with Windows' fast start-up, programs of session 0 survive a shutdown and would run on after the next start).

use crate::lhmsetup::{HELPER_TASK, TASK_NAME};
use std::sync::Once;
use std::sync::mpsc::channel;
use std::time::Duration;

/// How long quitting (and Windows, when the session ends) waits for the tasks to stop.
const STOP_LIMIT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Started {
    Yes,
    /// Windows does not let this user start it.
    Refused,
    Failed,
}

/// Starts LHM's task, and the SMU helper's where there is one.
pub fn start() -> Started {
    on_own_thread(Duration::from_secs(15), || {
        let main = imp::run(TASK_NAME);
        let _ = imp::run(HELPER_TASK);
        main
    })
    .unwrap_or(Started::Failed)
}

/// Stops both.
pub fn stop() {
    let _ = on_own_thread(STOP_LIMIT, || {
        imp::stop(TASK_NAME);
        imp::stop(HELPER_TASK);
    });
}

/// COM on a thread of its own: the main thread must not wait for it longer than `limit`, and while Windows ends the
/// session it could not make such a call itself.
fn on_own_thread<T: Send + 'static>(limit: Duration, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = channel();
    std::thread::Builder::new().name("sensor-task".into()).spawn(move || drop(tx.send(f()))).ok()?;
    rx.recv_timeout(limit).ok()
}

/// From now on `ended` is called when Windows ends the session (sign-out, restart, shutdown). Once per process.
pub fn on_session_end(ended: fn()) {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| imp::watch_session(ended));
}

#[cfg(windows)]
mod imp {
    use super::Started;
    use std::sync::OnceLock;
    use windows::Win32::Foundation::{E_ACCESSDENIED, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::TaskScheduler::{IRegisteredTask, ITaskService, TaskScheduler};
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, RegisterClassW, WINDOW_EX_STYLE, WM_ENDSESSION, WM_QUERYENDSESSION, WNDCLASSW, WS_OVERLAPPED,
    };
    use windows::core::{BSTR, Result, w};

    /// Runs `f` with the task of this name.
    fn with_task<T>(name: &str, f: impl FnOnce(&IRegisteredTask) -> Result<T>) -> Result<T> {
        // SAFETY: COM is balanced on this thread; every interface is dropped before CoUninitialize.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            let answer = (|| {
                let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
                let none = VARIANT::default();
                service.Connect(&none, &none, &none, &none)?;
                f(&service.GetFolder(&BSTR::from("\\"))?.GetTask(&BSTR::from(name))?)
            })();
            CoUninitialize();
            answer
        }
    }

    pub fn run(name: &str) -> Started {
        // SAFETY: a live task; it takes no parameters.
        match with_task(name, |t| unsafe { t.Run(&VARIANT::default()) }.map(drop)) {
            Ok(()) => Started::Yes,
            Err(e) if e.code() == E_ACCESSDENIED => Started::Refused,
            Err(_) => Started::Failed,
        }
    }

    pub fn stop(name: &str) {
        // SAFETY: a live task; the flag must be 0.
        let _ = with_task(name, |t| unsafe { t.Stop(0) });
    }

    static ENDED: OnceLock<fn()> = OnceLock::new();

    extern "system" fn proc(window: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        match msg {
            WM_QUERYENDSESSION => LRESULT(1),
            WM_ENDSESSION => {
                if w.0 != 0
                    && let Some(f) = ENDED.get()
                {
                    f();
                }
                LRESULT(0)
            }
            // SAFETY: the very message Windows sent.
            _ => unsafe { DefWindowProcW(window, msg, w, l) },
        }
    }

    /// An invisible window (never shown; a message-only one would not hear of the session's end) with its own thread.
    pub fn watch_session(ended: fn()) {
        let _ = ENDED.set(ended);
        let _ = std::thread::Builder::new().name("session-end".into()).spawn(|| {
            // SAFETY: the class and the window belong to this thread, which runs their messages.
            unsafe {
                let Ok(module) = GetModuleHandleW(None) else { return };
                let instance = HINSTANCE(module.0);
                let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance, lpszClassName: w!("PulseTraySession"), ..Default::default() };
                if RegisterClassW(&class) == 0 {
                    return;
                }
                let window = CreateWindowExW(WINDOW_EX_STYLE(0), class.lpszClassName, w!("PulseTray"), WS_OVERLAPPED, 0, 0, 0, 0, None, None, Some(instance), None);
                if window.is_err() {
                    return;
                }
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                    DispatchMessageW(&msg);
                }
            }
        });
    }

    #[cfg(test)]
    pub fn session_message(end: bool) {
        proc(HWND::default(), WM_ENDSESSION, WPARAM(end as usize), LPARAM(0));
    }

    #[cfg(test)]
    pub fn set_ended(f: fn()) {
        let _ = ENDED.set(f);
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Started;

    pub fn run(_name: &str) -> Started {
        Started::Failed
    }

    pub fn stop(_name: &str) {}

    pub fn watch_session(_ended: fn()) {}
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn a_task_that_is_not_there_is_a_failure_not_a_refusal() {
        assert_eq!(imp::run("PulseTray no such task"), Started::Failed);
        imp::stop("PulseTray no such task");
    }

    #[test]
    fn only_a_session_that_really_ends_counts() {
        static HEARD: AtomicU32 = AtomicU32::new(0);
        imp::set_ended(|| {
            HEARD.fetch_add(1, Ordering::SeqCst);
        });
        imp::session_message(false);
        assert_eq!(HEARD.load(Ordering::SeqCst), 0, "another program refused the shutdown");
        imp::session_message(true);
        assert_eq!(HEARD.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_slow_answer_is_not_waited_for() {
        let t = std::time::Instant::now();
        assert_eq!(on_own_thread(Duration::from_millis(50), || std::thread::sleep(Duration::from_secs(3))), None);
        assert!(t.elapsed() < Duration::from_secs(2));
        assert_eq!(on_own_thread(Duration::from_secs(5), || 7), Some(7));
    }
}

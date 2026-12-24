//! The app's answers to app-shell's update (when it may go in, what the page hears) and to the unattended install.
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::Ordering;

use app_kit::updatestate::{Moment, Phase};
use app_kit::{remote_notice, updater};
use app_shell::{Shell, update::Updates};
use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::{AppState, lhm, lhmsetup, popup_visible};

#[derive(Serialize, Clone, Copy, PartialEq, Default)]
struct Progress {
    done: u64,
    /// 0 = the size is not known.
    total: u64,
}

/// What the page has heard: an event goes out only for something new.
#[derive(Default)]
pub struct Said {
    offer: Option<updater::Offer>,
    phase: Phase,
    progress: Progress,
}

pub type LastSaid = Mutex<Said>;

impl Shell for AppState {
    fn dir(&self) -> &Path {
        &self.dir
    }

    fn updates(&self) -> &Updates {
        &self.update
    }

    fn quitting(&self) -> bool {
        false
    }

    fn flag(&self, setting: &str) -> bool {
        match setting {
            "auto_update_check" => self.auto_check.load(Ordering::Relaxed),
            "auto_update_install" => self.auto_update.load(Ordering::Relaxed),
            _ => false,
        }
    }

    /// The automatic mode waits for a quiet moment: the popup closed and no latency test running. The button does not.
    fn moment(&self, popup: bool) -> Moment {
        Moment { session: false, window: popup || self.ping.lock().unwrap().is_running() }
    }

    fn quit(&self, app: &AppHandle) {
        app.exit(0);
    }

    fn window_visible(&self, app: &AppHandle) -> bool {
        popup_visible(app)
    }

    /// The announcement that came with the answer, if there is one: validated, remembered and sent to the page.
    fn update_answered(&self, app: &AppHandle) {
        let lang = self.lang.lock().unwrap().clone();
        let notice = updater::last_notice().and_then(|n| remote_notice::parse_notice(&n, &lang, updater::now_secs() as i64));
        if let Some(notice) = notice {
            *self.notice.lock().unwrap() = Some(notice.clone());
            let _ = app.emit("notice", &notice);
        }
    }

    /// The page follows through `update-offer` (the offer, or null), `update-phase` and `update-progress`.
    fn update_moved(&self) {
        let Some(app) = self.app.get() else { return };
        let up = app_shell::update::status(self as &dyn Shell, false);
        let mut said = self.said.lock().unwrap();
        if said.offer != up.offer {
            said.offer = up.offer;
            let _ = app.emit("update-offer", &said.offer);
        }
        if said.phase != up.phase {
            said.phase = up.phase;
            let _ = app.emit("update-phase", &said.phase);
        }
        let progress = Progress { done: up.done, total: up.total };
        if said.phase == Phase::Downloading && said.progress != progress {
            said.progress = progress;
            let _ = app.emit("update-progress", progress);
        }
    }

    /// The new version starts quietly in the tray (and says so in a notification).
    fn install(&self, _app: &AppHandle, pkg: &updater::Downloaded) -> Result<(), updater::UpdErr> {
        updater::install_and_relaunch(pkg, app_kit::app().version, true)
    }
}

/// "Remove PulseTray?" also says how Sensor Support goes: its uninstall needs the administrator prompt of the app.
pub fn removal_note(turkish: bool) -> String {
    if matches!(lhmsetup::installed(), lhm::Install::None) {
        return String::new();
    }
    if turkish {
        TR.into()
    } else {
        EN.into()
    }
}

const TR: &str = "\n\nSensör Desteği kurulu: onu da kaldırmak için önce PulseTray'i açıp Ayarlar > Genel'den kapatın (yönetici izni ister).";
const EN: &str = "\n\nSensor Support is installed: to remove it too, first open PulseTray and switch it off in Settings > General (asks for administrator permission).";

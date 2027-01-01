//! What this app promises to app-kit: its names and versions agree, and `run()` does things in the right order.
use std::path::Path;

use super::*;

/// The updater compares Cargo's version; the UI and the publishing script read tauri.conf.json / the exe's
/// FileVersion and package.json. If they ever disagree the same build would be "updated" to itself again and again.
#[test]
fn all_three_version_numbers_agree() {
    let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
    let pkg: serde_json::Value = serde_json::from_str(include_str!("../../package.json")).unwrap();
    assert_eq!(conf["version"].as_str(), Some(env!("CARGO_PKG_VERSION")));
    assert_eq!(pkg["version"].as_str(), Some(env!("CARGO_PKG_VERSION")));
    assert_eq!(conf["identifier"].as_str(), Some(crate::IDENTIFIER));
}

/// The shortcuts carry the id the notifications have (toast.rs), so Windows shows the app's name and icon on them.
#[test]
fn the_shortcuts_carry_the_id_of_the_notifications() {
    assert_eq!(app_kit::app().shortcut_id, IDENTIFIER);
}

/// The unattended install comes before the update probation and the single instance (which would hand a short-lived
/// install process over to a running PulseTray). What comes before it is checked in cli.rs.
#[test]
fn the_install_comes_before_the_app() {
    let src = include_str!("lib.rs");
    let body = &src[src.find("pub fn run() {").expect("run()")..];
    assert_eq!(body.lines().map(str::trim).skip_while(|l| !l.contains("tektik::handle()")).nth(1), Some("std::process::exit(code);"));
    let at = body.find("tektik::handle()").unwrap();
    for later in [
        "start::begin()",
        "start::wait_for_previous_instance()",
        "updater::startup_guard(",
        "tauri::generate_context!()",
        "tauri_plugin_single_instance::init",
    ] {
        assert!(at < body.find(later).unwrap_or_else(|| panic!("{later} in run()")), "{later} runs first");
    }
}

/// The autostart value ("Açılışta Başlat", autostart.rs) of the installed copy is recognised as ours.
#[test]
fn the_autostart_value_of_the_installed_copy_is_inside_the_install_folder() {
    let d = Path::new(r"C:\Users\İbrahim\AppData\Local\Programs\PulseTray");
    assert!(tektik::inside(&crate::autostart::run_value(&d.join("PulseTray.exe")), d));
    assert!(!tektik::inside(&crate::autostart::run_value(Path::new(r"C:\Users\İbrahim\Downloads\PulseTray.exe")), d));
}

/// A `version.dll` or `dxgi.dll` lying beside the exe (Downloads) is not taken for Windows' own.
#[test]
fn libraries_come_from_windows_only() {
    let main = include_str!("main.rs");
    let first = main[main.find("fn main() {").expect("main()")..].lines().skip(1).map(str::trim).find(|l| !l.starts_with("//"));
    assert_eq!(first, Some("app_kit::libraries::from_windows_only();"));
    assert!(include_str!("../build.rs").contains("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800"));
}

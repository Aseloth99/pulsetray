//! Whether PulseTray may ask Windows for the Wi-Fi details that sit behind the location permission.
//!
//! Since Windows 11 24H2 (build 26100) the network name, the signal and the scan results count as location data:
//! `WlanQueryInterface(wlan_intf_opcode_current_connection)`, `WlanGetAvailableNetworkList`, `WlanGetNetworkBssList`
//! and `WlanScan` answer ERROR_ACCESS_DENIED unless location access is allowed for desktop apps, and the FIRST blocked
//! call of an app makes Windows ask "Let Windows and apps access your location?"
//! (https://learn.microsoft.com/windows/win32/nativewifi/wi-fi-access-location-changes). A tray monitor must never
//! cause that prompt by itself, so wifi.rs makes those calls only when the permission is already on.
//!
//! An unpackaged app has only the global switches, read here from the registry (read only, nothing is written):
//!  - HKCU ...\CapabilityAccessManager\ConsentStore\location "Value": "Location access" / "Let apps access your location"
//!  - HKCU ...\ConsentStore\location\NonPackaged "Value": "Let desktop apps access your location"
//!  - HKLM ...\ConsentStore\location "Value": "Deny" = location switched off for the whole device
//!  - HKLM\SOFTWARE\Policies\Microsoft\Windows\LocationAndSensors "DisableLocation" = 1: switched off by policy
//!
//! Not gated, so used whatever the answer: WlanEnumInterfaces (the adapter, connected or not), the radio state
//! (wlan_intf_opcode_radio_state) and the link speed from IP Helper (GetIfEntry2).

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::System::Registry::{
    RegGetValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_ROUTINE_FLAGS, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
    RRF_SUBKEY_WOW6464KEY,
};

/// The first Windows build whose Wi-Fi APIs need the location permission (Windows 11 24H2).
pub const GATED_FROM_BUILD: u32 = 26100;

/// The answer is read again after this long (the user may change the switches while PulseTray runs), and at once when
/// the popup is shown again (`recheck`).
const RECHECK: Duration = Duration::from_secs(10);

const STORE: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\location";
const POLICY: &str = "SOFTWARE\\Policies\\Microsoft\\Windows\\LocationAndSensors";

/// The location switches as Windows stores them ("Allow", "Deny", "Prompt"; None = not set).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Consent {
    /// HKCU: location access for this user ("Let apps access your location").
    pub user: Option<String>,
    /// HKCU ...\NonPackaged: "Let desktop apps access your location" (the one that covers PulseTray).
    pub desktop_apps: Option<String>,
    /// HKLM: location services for the whole device.
    pub device: Option<String>,
    /// Group policy turned location off.
    pub policy_off: bool,
}

fn is(value: &Option<String>, want: &str) -> bool {
    value.as_deref().is_some_and(|v| v.trim().eq_ignore_ascii_case(want))
}

/// The decision: may the gated Wi-Fi calls be made? Builds before 24H2 don't gate them (the old behaviour stays); from
/// 24H2 on (and when the build can't be read) only with location access already allowed for the user and for desktop
/// apps, and not switched off for the device or by policy. A switch that was never set counts as not allowed: the
/// first call would then show the prompt.
pub fn allowed(build: Option<u32>, consent: &Consent) -> bool {
    if build.is_some_and(|b| b < GATED_FROM_BUILD) {
        return true;
    }
    is(&consent.user, "Allow") && is(&consent.desktop_apps, "Allow") && !is(&consent.device, "Deny") && !consent.policy_off
}

/// Is the build one of those that gate the calls (unknown counts as gated)?
pub fn gated(build: Option<u32>) -> bool {
    !build.is_some_and(|b| b < GATED_FROM_BUILD)
}

static LAST: Mutex<Option<(Instant, bool)>> = Mutex::new(None);

/// The cached decision for this PC (the registry is read at most every `RECHECK`, never on builds before 24H2).
pub fn may_ask() -> bool {
    let build = build();
    if !gated(build) {
        return true;
    }
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, ok)) = *last {
        if at.elapsed() < RECHECK {
            return ok;
        }
    }
    let ok = allowed(build, &read_consent());
    *last = Some((Instant::now(), ok));
    ok
}

/// The popup was shown again (perhaps after the user changed the setting): the next Wi-Fi read asks the registry anew.
pub fn recheck() {
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// A gated call answered "access denied" although the switches looked open (a switch changed a moment ago, or a rule
/// the registry doesn't show): no more such calls until the next check.
pub fn refused() {
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), false));
}

/// The Windows build number (HKLM ...\Windows NT\CurrentVersion "CurrentBuildNumber"), read once.
fn build() -> Option<u32> {
    static BUILD: OnceLock<Option<u32>> = OnceLock::new();
    *BUILD.get_or_init(|| {
        reg_sz(HKEY_LOCAL_MACHINE, "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion", "CurrentBuildNumber")
            .and_then(|s| s.trim().parse().ok())
    })
}

fn read_consent() -> Consent {
    Consent {
        user: reg_sz(HKEY_CURRENT_USER, STORE, "Value"),
        desktop_apps: reg_sz(HKEY_CURRENT_USER, &format!("{STORE}\\NonPackaged"), "Value"),
        device: reg_sz(HKEY_LOCAL_MACHINE, STORE, "Value"),
        policy_off: reg_dword(HKEY_LOCAL_MACHINE, POLICY, "DisableLocation") == Some(1),
    }
}

/// A REG_SZ value (64-bit view), or None when the key or the value isn't there. Only reads.
fn reg_sz(root: HKEY, key: &str, name: &str) -> Option<String> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let flags = REG_ROUTINE_FLAGS(RRF_RT_REG_SZ.0 | RRF_SUBKEY_WOW6464KEY.0);
    let mut size = 0u32;
    unsafe {
        if RegGetValueW(root, PCWSTR(key.as_ptr()), PCWSTR(name.as_ptr()), flags, None, None, Some(&mut size)).is_err()
            || size < 2
            || size > 64 * 1024
        {
            return None;
        }
        let mut buf = vec![0u16; (size as usize).div_ceil(2)];
        if RegGetValueW(
            root,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            flags,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
        .is_err()
        {
            return None;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..len]))
    }
}

/// A REG_DWORD value (64-bit view), or None. Only reads.
fn reg_dword(root: HKEY, key: &str, name: &str) -> Option<u32> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let flags = REG_ROUTINE_FLAGS(RRF_RT_REG_DWORD.0 | RRF_SUBKEY_WOW6464KEY.0);
    let (mut value, mut size) = (0u32, 4u32);
    let rc = unsafe {
        RegGetValueW(
            root,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            flags,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        )
    };
    rc.is_ok().then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn consent(user: Option<&str>, desktop_apps: Option<&str>, device: Option<&str>, policy_off: bool) -> Consent {
        Consent {
            user: user.map(String::from),
            desktop_apps: desktop_apps.map(String::from),
            device: device.map(String::from),
            policy_off,
        }
    }

    const BEFORE: [u32; 4] = [17763, 19045, 22631, 26099];
    const FROM: [u32; 4] = [26100, 26120, 26200, 27000];
    const VALUES: [Option<&str>; 4] = [None, Some("Allow"), Some("Deny"), Some("Prompt")];

    #[test]
    fn before_24h2_the_calls_are_not_gated_whatever_the_switches_say() {
        for b in BEFORE {
            assert!(!gated(Some(b)), "{b}");
            for user in VALUES {
                for apps in VALUES {
                    for device in VALUES {
                        for policy in [false, true] {
                            assert!(allowed(Some(b), &consent(user, apps, device, policy)), "{b} {user:?} {apps:?} {device:?} {policy}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn from_24h2_only_with_location_and_desktop_apps_allowed() {
        for b in FROM {
            assert!(gated(Some(b)), "{b}");
            for user in VALUES {
                for apps in VALUES {
                    for device in VALUES {
                        for policy in [false, true] {
                            let want = user == Some("Allow") && apps == Some("Allow") && device != Some("Deny") && !policy;
                            assert_eq!(allowed(Some(b), &consent(user, apps, device, policy)), want, "{b} {user:?} {apps:?} {device:?} {policy}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_typical_cases_by_name() {
        let b = Some(26100);
        // a fresh 24H2 PC that never answered the prompt: nothing set, so no gated call (that call would ask)
        assert!(!allowed(b, &Consent::default()));
        // the prompt answered "No", or the switch turned off in Settings
        assert!(!allowed(b, &consent(Some("Allow"), Some("Deny"), Some("Allow"), false)));
        assert!(!allowed(b, &consent(Some("Deny"), Some("Allow"), Some("Allow"), false)));
        // "Let desktop apps access your location" on, device setting absent or allowed
        assert!(allowed(b, &consent(Some("Allow"), Some("Allow"), None, false)));
        assert!(allowed(b, &consent(Some("Allow"), Some("Allow"), Some("Allow"), false)));
        // location services off for the whole device, or by policy
        assert!(!allowed(b, &consent(Some("Allow"), Some("Allow"), Some("Deny"), false)));
        assert!(!allowed(b, &consent(Some("Allow"), Some("Allow"), Some("Allow"), true)));
        // Windows writes "Allow"; any spelling of it counts, nothing else does
        assert!(allowed(b, &consent(Some("allow"), Some(" ALLOW "), None, false)));
        assert!(!allowed(b, &consent(Some("Allowed"), Some("Allow"), None, false)));
        assert!(!allowed(b, &consent(Some(""), Some("Allow"), None, false)));
    }

    #[test]
    fn an_unknown_build_counts_as_gated() {
        assert!(gated(None));
        assert!(!allowed(None, &Consent::default()));
        assert!(allowed(None, &consent(Some("Allow"), Some("Allow"), None, false)));
    }

    #[test]
    fn this_pc_answers_without_writing_anything() {
        // Reads the real switches and the build (whatever they are here); it must neither panic nor write.
        let before = read_consent();
        let b = build();
        assert!(b.is_some_and(|b| b > 10000), "the build number is readable: {b:?}");
        let _ = may_ask();
        recheck();
        let _ = may_ask();
        assert_eq!(read_consent(), before, "reading changed nothing");
    }
}

#![allow(unsafe_op_in_unsafe_fn)]
//! Wi-Fi through the WLAN API: the current connection (name, signal quality, link rates), or, when the adapter
//! isn't connected, its state and the networks it last saw (Windows' own background scan, nothing is scanned
//! here). Returns None on machines without a Wi-Fi adapter.
//!
//! From Windows 11 24H2 on, the network name, the signal and the networks around need the location permission, and
//! asking for them without it makes Windows show its location prompt. Those calls are only made when the permission is
//! already on (wifiaccess.rs); otherwise the tile gets what needs no permission: the adapter, connected or not (or the
//! radio off), and the link speed from IP Helper, with `location_needed` set.

use crate::wifiaccess;
use serde::Serialize;
use std::ffi::c_void;
use std::ptr::null_mut;
use windows::core::GUID;
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, HANDLE};
use windows::Win32::NetworkManagement::IpHelper::{ConvertInterfaceGuidToLuid, GetIfEntry2, MIB_IF_ROW2};
use windows::Win32::NetworkManagement::Ndis::NET_LUID_LH;
use windows::Win32::NetworkManagement::WiFi::{
    dot11_radio_state_off, wlan_interface_state_connected, wlan_intf_opcode_current_connection,
    wlan_intf_opcode_radio_state, WlanCloseHandle, WlanEnumInterfaces, WlanFreeMemory, WlanGetAvailableNetworkList,
    WlanOpenHandle, WlanQueryInterface, WLAN_AVAILABLE_NETWORK, WLAN_AVAILABLE_NETWORK_LIST,
    WLAN_CONNECTION_ATTRIBUTES, WLAN_INTERFACE_INFO, WLAN_INTERFACE_INFO_LIST, WLAN_RADIO_STATE,
};

#[derive(Serialize, Clone, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub struct WifiInfo {
    pub connected: bool,
    /// The adapter's name ("Intel(R) Wi-Fi 6 AX200 160MHz").
    pub adapter: String,
    /// Not connected because the radio is switched off (Windows' Wi-Fi switch, airplane mode or a hardware key).
    pub radio_off: bool,
    pub ssid: String,
    /// 0..100, as reported by the driver.
    pub signal: u32,
    pub rx_mbps: u32,
    pub tx_mbps: u32,
    pub standard: String,
    /// Not connected: the networks in reach (by name) and the strongest of them.
    pub networks: u32,
    pub best_ssid: String,
    pub best_signal: u32,
    /// Windows keeps the network name, the signal and the networks around back until location access is allowed for
    /// desktop apps (Windows 11 24H2 and later): `ssid`, `signal`, `standard` and the nearby networks are empty then,
    /// and the link rates come from IP Helper.
    pub location_needed: bool,
}

pub fn read() -> Option<WifiInfo> {
    read_with(wifiaccess::may_ask)
}

/// `may_ask` decides whether the calls behind the location permission may be made (asked only when one is due).
fn read_with(may_ask: impl Fn() -> bool) -> Option<WifiInfo> {
    unsafe {
        let (mut version, mut handle) = (0u32, HANDLE::default());
        if WlanOpenHandle(2, None, &mut version, &mut handle) != 0 {
            return None;
        }
        let out = query(handle, &may_ask);
        WlanCloseHandle(handle, None);
        out
    }
}

/// Is there a Wi-Fi adapter at all? Only lists the adapters, which needs no location permission (Settings asks this
/// while the Wi-Fi tile is off).
pub fn present() -> bool {
    unsafe {
        let (mut version, mut handle) = (0u32, HANDLE::default());
        if WlanOpenHandle(2, None, &mut version, &mut handle) != 0 {
            return false;
        }
        let mut list: *mut WLAN_INTERFACE_INFO_LIST = null_mut();
        let found = WlanEnumInterfaces(handle, None, &mut list) == 0 && !list.is_null() && (*list).dwNumberOfItems > 0;
        if !list.is_null() {
            WlanFreeMemory(list as *const c_void);
        }
        WlanCloseHandle(handle, None);
        found
    }
}

fn wide_str(w: &[u16]) -> String {
    let len = w.iter().position(|&c| c == 0).unwrap_or(w.len());
    String::from_utf16_lossy(&w[..len]).trim().to_string()
}

fn ssid_of(len: u32, bytes: &[u8; 32]) -> String {
    String::from_utf8_lossy(&bytes[..(len as usize).min(32)]).to_string()
}

fn standard(phy: i32) -> &'static str {
    match phy {
        4 => "802.11a",
        5 => "802.11b",
        6 => "802.11g",
        7 => "Wi-Fi 4 (802.11n)",
        8 => "Wi-Fi 5 (802.11ac)",
        9 => "802.11ad",
        10 => "Wi-Fi 6 (802.11ax)",
        11 => "Wi-Fi 7 (802.11be)",
        _ => "",
    }
}

/// A link speed from IP Helper (bits per second) in Mbps; 0 when unknown (Windows reports "unknown" as a huge value).
pub fn link_mbps(bps: u64) -> u32 {
    if bps >= 1_000_000_000_000 {
        return 0;
    }
    (bps / 1_000_000) as u32
}

/// The adapter's receive / transmit link speed in Mbps from IP Helper (GetIfEntry2; not behind the location
/// permission). For a Wi-Fi adapter that is the current rate of the connection.
unsafe fn link_speed(guid: &GUID) -> Option<(u32, u32)> {
    let mut luid = NET_LUID_LH::default();
    if ConvertInterfaceGuidToLuid(guid, &mut luid).is_err() {
        return None;
    }
    let mut row = MIB_IF_ROW2 { InterfaceLuid: luid, ..Default::default() };
    if GetIfEntry2(&mut row).is_err() {
        return None;
    }
    Some((link_mbps(row.ReceiveLinkSpeed), link_mbps(row.TransmitLinkSpeed)))
}

/// A connected adapter: with the location permission its connection (name, signal, rates, standard); without it (or
/// when Windows refuses the call) what needs none, with `location_needed` set. None when the query fails for another
/// reason (the next adapter, or the not-connected view, is tried then, as before).
unsafe fn connection(handle: HANDLE, info: &WLAN_INTERFACE_INFO, may_ask: &dyn Fn() -> bool) -> Option<WifiInfo> {
    let limited = || {
        let (rx_mbps, tx_mbps) = link_speed(&info.InterfaceGuid).unwrap_or((0, 0));
        WifiInfo {
            connected: true,
            adapter: wide_str(&info.strInterfaceDescription),
            rx_mbps,
            tx_mbps,
            location_needed: true,
            ..Default::default()
        }
    };
    if !may_ask() {
        return Some(limited());
    }
    let (mut size, mut data): (u32, *mut c_void) = (0, null_mut());
    let st = WlanQueryInterface(handle, &info.InterfaceGuid, wlan_intf_opcode_current_connection, None, &mut size, &mut data, None);
    if st == ERROR_ACCESS_DENIED.0 {
        wifiaccess::refused();
        return Some(limited());
    }
    if st != 0 || data.is_null() {
        return None;
    }
    let a = &(*(data as *const WLAN_CONNECTION_ATTRIBUTES)).wlanAssociationAttributes;
    let out = WifiInfo {
        connected: true,
        adapter: wide_str(&info.strInterfaceDescription),
        ssid: ssid_of(a.dot11Ssid.uSSIDLength, &a.dot11Ssid.ucSSID),
        signal: a.wlanSignalQuality.min(100),
        rx_mbps: a.ulRxRate / 1000,
        tx_mbps: a.ulTxRate / 1000,
        standard: standard(a.dot11PhyType.0).to_string(),
        ..Default::default()
    };
    WlanFreeMemory(data);
    Some(out)
}

/// The radio is off when every radio of the adapter is off in software or hardware. (Not behind the location
/// permission: only the current-connection query is.)
unsafe fn radio_off(handle: HANDLE, info: &WLAN_INTERFACE_INFO) -> bool {
    let (mut size, mut data): (u32, *mut c_void) = (0, null_mut());
    let st = WlanQueryInterface(handle, &info.InterfaceGuid, wlan_intf_opcode_radio_state, None, &mut size, &mut data, None);
    if st != 0 || data.is_null() {
        return false;
    }
    let r = &*(data as *const WLAN_RADIO_STATE);
    let n = (r.dwNumberOfPhys as usize).min(r.PhyRadioState.len());
    let off = n > 0
        && r.PhyRadioState[..n]
            .iter()
            .all(|p| p.dot11SoftwareRadioState == dot11_radio_state_off || p.dot11HardwareRadioState == dot11_radio_state_off);
    WlanFreeMemory(data);
    off
}

/// Networks in reach by name (hidden ones and the same name on several bands count once), and the strongest.
pub fn summarize(networks: &[(String, u32)]) -> (u32, String, u32) {
    let mut seen: Vec<&str> = Vec::new();
    let (mut best, mut best_signal) = (String::new(), 0u32);
    for (ssid, signal) in networks {
        if ssid.is_empty() {
            continue;
        }
        if !seen.contains(&ssid.as_str()) {
            seen.push(ssid);
        }
        if *signal > best_signal {
            best_signal = *signal;
            best = ssid.clone();
        }
    }
    (seen.len() as u32, best, best_signal.min(100))
}

/// The networks Windows last saw, or the error code of the call (ERROR_ACCESS_DENIED without the location permission).
unsafe fn nearby(handle: HANDLE, info: &WLAN_INTERFACE_INFO) -> Result<Vec<(String, u32)>, u32> {
    let mut list: *mut WLAN_AVAILABLE_NETWORK_LIST = null_mut();
    let st = WlanGetAvailableNetworkList(handle, &info.InterfaceGuid, 0, None, &mut list);
    if st != 0 || list.is_null() {
        return Err(st);
    }
    let items: &[WLAN_AVAILABLE_NETWORK] =
        std::slice::from_raw_parts((*list).Network.as_ptr(), (*list).dwNumberOfItems as usize);
    let out = items.iter().map(|n| (ssid_of(n.dot11Ssid.uSSIDLength, &n.dot11Ssid.ucSSID), n.wlanSignalQuality)).collect();
    WlanFreeMemory(list as *const c_void);
    Ok(out)
}

/// An adapter that isn't connected: radio off, or on with the networks it can see (those need the location permission).
unsafe fn not_connected(handle: HANDLE, info: &WLAN_INTERFACE_INFO, may_ask: &dyn Fn() -> bool) -> WifiInfo {
    let off = radio_off(handle, info);
    let mut out = WifiInfo { adapter: wide_str(&info.strInterfaceDescription), radio_off: off, ..Default::default() };
    if off {
        return out;
    }
    if !may_ask() {
        out.location_needed = true;
        return out;
    }
    match nearby(handle, info) {
        Ok(list) => (out.networks, out.best_ssid, out.best_signal) = summarize(&list),
        Err(st) if st == ERROR_ACCESS_DENIED.0 => {
            wifiaccess::refused();
            out.location_needed = true;
        }
        Err(_) => {}
    }
    out
}

unsafe fn query(handle: HANDLE, may_ask: &dyn Fn() -> bool) -> Option<WifiInfo> {
    let mut list: *mut WLAN_INTERFACE_INFO_LIST = null_mut();
    if WlanEnumInterfaces(handle, None, &mut list) != 0 || list.is_null() {
        return None;
    }
    let infos = std::slice::from_raw_parts((*list).InterfaceInfo.as_ptr(), (*list).dwNumberOfItems as usize);
    // A connected adapter wins (its state needs no permission); otherwise the first one, with what it can see.
    let out = infos
        .iter()
        .filter(|i| i.isState == wlan_interface_state_connected)
        .find_map(|i| connection(handle, i, may_ask))
        .or_else(|| infos.first().map(|i| not_connected(handle, i, may_ask)));
    WlanFreeMemory(list as *const c_void);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearby_networks_count_by_name_and_name_the_strongest() {
        let list = vec![
            ("Ev_5G".to_string(), 82),
            ("Ev".to_string(), 64),
            ("Ev_5G".to_string(), 90), // the same network on a second access point / band
            (String::new(), 99),       // hidden network: no name to show
            ("Komsu".to_string(), 31),
        ];
        assert_eq!(summarize(&list), (3, "Ev_5G".to_string(), 90));
        assert_eq!(summarize(&[]), (0, String::new(), 0));
    }

    #[test]
    fn link_speeds_from_ip_helper_are_mbps_and_unknown_is_zero() {
        assert_eq!(link_mbps(866_700_000), 866);
        assert_eq!(link_mbps(1_200_000_000), 1200);
        assert_eq!(link_mbps(0), 0);
        assert_eq!(link_mbps(u64::MAX), 0, "Windows' 'unknown'");
        assert_eq!(link_mbps(2_000_000_000_000), 0);
    }

    #[test]
    fn the_location_field_goes_to_the_ui_in_camel_case() {
        let v = serde_json::to_value(WifiInfo { location_needed: true, ..Default::default() }).unwrap();
        assert_eq!(v["locationNeeded"], true);
        assert_eq!(v["ssid"], "");
    }

    #[test]
    fn without_the_permission_no_gated_call_is_made() {
        // The source itself: the two gated calls sit behind `may_ask()`, and nothing scans.
        let src = include_str!("wifi.rs");
        let code = &src[..src.find("#[cfg(test)]").unwrap()];
        let gate = |name: &str| {
            let body = &code[code.find(&format!("unsafe fn {name}(")).unwrap()..];
            let body = &body[..body.find("\n}\n").unwrap()];
            let ask = body.find("may_ask()").unwrap_or(usize::MAX);
            (ask, body.to_string())
        };
        let (ask, body) = gate("connection");
        assert!(ask < body.find("wlan_intf_opcode_current_connection").unwrap(), "connection: asked before the query");
        let (ask, body) = gate("not_connected");
        assert!(ask < body.find("nearby(").unwrap(), "not_connected: asked before the list");
        assert_eq!(code.matches("wlan_intf_opcode_current_connection, None").count(), 1, "one query of the connection");
        assert_eq!(code.matches("WlanGetAvailableNetworkList(handle").count(), 1, "one call of the list (in `nearby`)");
        for never in ["WlanScan(", "WlanGetNetworkBssList(", "WlanRegisterNotification("] {
            assert!(!code.contains(never), "{never}");
        }
        // presence (Settings, while the tile is off) only lists the adapters
        let present = &code[code.find("pub fn present()").unwrap()..];
        let present = &present[..present.find("\n}\n").unwrap()];
        assert!(!present.contains("WlanQueryInterface") && !present.contains("WlanGetAvailableNetworkList"));
    }

    #[test]
    #[ignore = "needs a Wi-Fi adapter: run with --ignored --nocapture"]
    fn live_wifi() {
        println!("{:?}", read());
        println!("present: {}", present());
        // what a 24H2 PC without the location permission gets: no gated call at all
        println!("without location: {:?}", read_with(|| false));
        // the link speed by interface GUID, for every adapter that is up (the Wi-Fi one only when it is connected)
        unsafe {
            use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
            let mut table: *mut MIB_IF_TABLE2 = null_mut();
            if GetIfTable2(&mut table).is_ok() && !table.is_null() {
                let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
                for r in rows.iter().filter(|r| r.OperStatus.0 == 1 && (r.Type == 6 || r.Type == 71)) {
                    println!("{}: {:?}", wide_str(&r.Description), link_speed(&r.InterfaceGuid));
                }
                FreeMibTable(table as *const c_void);
            }
        }
    }
}

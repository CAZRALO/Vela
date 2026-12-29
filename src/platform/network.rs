use crate::ipc::{BluetoothDevice, BluetoothState, WifiNetwork, WifiState};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::process::Command;
use windows::core::{GUID, PCWSTR};
use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::Win32::Devices::Bluetooth::{
    BluetoothFindDeviceClose, BluetoothFindFirstDevice, BluetoothFindNextDevice,
    BLUETOOTH_DEVICE_INFO, BLUETOOTH_DEVICE_SEARCH_PARAMS,
};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::NetworkManagement::WiFi::{
    dot11_BSS_type_infrastructure, wlan_connection_mode_profile, wlan_interface_state_connected,
    wlan_intf_opcode_current_connection, WlanCloseHandle, WlanConnect, WlanDisconnect,
    WlanEnumInterfaces, WlanFreeMemory, WlanGetAvailableNetworkList, WlanOpenHandle,
    WlanQueryInterface, WlanScan, WlanSetProfile, DOT11_AUTH_ALGO_80211_OPEN, DOT11_SSID,
    WLAN_AVAILABLE_NETWORK_LIST, WLAN_CONNECTION_ATTRIBUTES, WLAN_CONNECTION_PARAMETERS,
    WLAN_INTERFACE_INFO_LIST, WLAN_PROFILE_USER,
};
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

const CREATE_NO_WINDOW: u32 = 0x08000000;

fn ensure_winrt() {
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
}

fn ssid_to_string(ssid: &DOT11_SSID) -> String {
    let len = (ssid.uSSIDLength as usize).min(ssid.ucSSID.len());
    String::from_utf8_lossy(&ssid.ucSSID[..len]).to_string()
}

fn get_radio_state(kind: RadioKind) -> Option<bool> {
    ensure_winrt();
    let radios = Radio::GetRadiosAsync().ok()?.get().ok()?;
    for r in radios {
        if r.Kind().ok() == Some(kind) {
            return r.State().ok().map(|s| s == RadioState::On);
        }
    }
    None
}

fn set_radio_state(kind: RadioKind, on: bool) -> bool {
    ensure_winrt();
    let Ok(op) = Radio::GetRadiosAsync() else {
        return false;
    };
    let Ok(radios) = op.get() else {
        return false;
    };
    let target = if on { RadioState::On } else { RadioState::Off };
    let mut found = false;
    for r in radios {
        if r.Kind().ok() == Some(kind) {
            if let Ok(req) = r.SetStateAsync(target) {
                let _ = req.get();
                found = true;
            }
        }
    }
    found
}

pub fn get_wifi_state() -> WifiState {
    let radio_on = get_radio_state(RadioKind::WiFi).unwrap_or(true);
    unsafe {
        let mut negotiated_version = 0u32;
        let mut handle = windows::Win32::Foundation::HANDLE::default();
        if WlanOpenHandle(2, None, &mut negotiated_version, &mut handle) != ERROR_SUCCESS.0 {
            return WifiState {
                available: false,
                radio_on,
                interface_name: String::new(),
                connected_ssid: None,
                networks: Vec::new(),
                error: Some("Wi-Fi service unavailable".to_string()),
            };
        }

        let mut iface_list_ptr: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        if WlanEnumInterfaces(handle, None, &mut iface_list_ptr) != ERROR_SUCCESS.0
            || iface_list_ptr.is_null()
        {
            let _ = WlanCloseHandle(handle, None);
            return WifiState {
                available: false,
                radio_on,
                interface_name: String::new(),
                connected_ssid: None,
                networks: Vec::new(),
                error: Some("No Wi-Fi adapter found".to_string()),
            };
        }

        let iface_count = (*iface_list_ptr).dwNumberOfItems as usize;
        if iface_count == 0 {
            WlanFreeMemory(iface_list_ptr as *const _);
            let _ = WlanCloseHandle(handle, None);
            return WifiState {
                available: false,
                radio_on,
                interface_name: String::new(),
                connected_ssid: None,
                networks: Vec::new(),
                error: Some("No Wi-Fi interface".to_string()),
            };
        }

        let first = &*(*iface_list_ptr).InterfaceInfo.as_ptr();
        let guid = first.InterfaceGuid;
        let desc_len = first
            .strInterfaceDescription
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(first.strInterfaceDescription.len());
        let interface_name = String::from_utf16_lossy(&first.strInterfaceDescription[..desc_len]);

        let mut connected_ssid: Option<String> = None;
        if first.isState == wlan_interface_state_connected {
            let mut data_size = 0u32;
            let mut data_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
            if WlanQueryInterface(
                handle,
                &guid,
                wlan_intf_opcode_current_connection,
                None,
                &mut data_size,
                &mut data_ptr,
                None,
            ) == ERROR_SUCCESS.0
                && !data_ptr.is_null()
            {
                let attrs = &*(data_ptr as *const WLAN_CONNECTION_ATTRIBUTES);
                let s = ssid_to_string(&attrs.wlanAssociationAttributes.dot11Ssid);
                if !s.is_empty() {
                    connected_ssid = Some(s);
                }
                WlanFreeMemory(data_ptr);
            }
        }

        let mut dedup: HashMap<String, WifiNetwork> = HashMap::new();
        let mut net_list_ptr: *mut WLAN_AVAILABLE_NETWORK_LIST = std::ptr::null_mut();
        if WlanGetAvailableNetworkList(handle, &guid, 0, None, &mut net_list_ptr)
            == ERROR_SUCCESS.0
            && !net_list_ptr.is_null()
        {
            let count = (*net_list_ptr).dwNumberOfItems as usize;
            let nets = std::slice::from_raw_parts((*net_list_ptr).Network.as_ptr(), count);
            for n in nets {
                let ssid = ssid_to_string(&n.dot11Ssid);
                if ssid.is_empty() {
                    continue;
                }
                let signal = n.wlanSignalQuality;
                let secured = n.bSecurityEnabled.as_bool();
                let plen = n
                    .strProfileName
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(n.strProfileName.len());
                let profile_name = String::from_utf16_lossy(&n.strProfileName[..plen])
                    .trim()
                    .to_string();
                let profile_exists = !profile_name.is_empty();
                let auth_code = n.dot11DefaultAuthAlgorithm.0;
                // 9 = DOT11_AUTH_ALGO_WPA3, 10 = DOT11_AUTH_ALGO_WPA3_SAE, 11 = OWE
                let auth_type = if !secured || n.dot11DefaultAuthAlgorithm == DOT11_AUTH_ALGO_80211_OPEN {
                    "open".to_string()
                } else if auth_code == 9 || auth_code == 10 {
                    "wpa3".to_string()
                } else {
                    "wpa2".to_string()
                };
                let connected = connected_ssid.as_deref() == Some(ssid.as_str());
                let entry = dedup.entry(ssid.clone()).or_insert(WifiNetwork {
                    ssid,
                    signal,
                    secured,
                    connected,
                    profile_exists,
                    profile_name: profile_name.clone(),
                    auth_type: auth_type.clone(),
                });
                if signal > entry.signal {
                    entry.signal = signal;
                }
                if connected {
                    entry.connected = true;
                }
                if profile_exists {
                    entry.profile_exists = true;
                    if entry.profile_name.is_empty() {
                        entry.profile_name = profile_name;
                    }
                }
                if auth_type == "wpa3" {
                    entry.auth_type = auth_type;
                }
            }
            WlanFreeMemory(net_list_ptr as *const _);
        }

        WlanFreeMemory(iface_list_ptr as *const _);
        let _ = WlanCloseHandle(handle, None);

        let mut networks: Vec<WifiNetwork> = dedup.into_values().collect();
        networks.sort_by(|a, b| {
            b.connected
                .cmp(&a.connected)
                .then(b.signal.cmp(&a.signal))
                .then(a.ssid.to_lowercase().cmp(&b.ssid.to_lowercase()))
        });

        WifiState {
            available: true,
            radio_on,
            interface_name,
            connected_ssid,
            networks,
            error: None,
        }
    }
}

fn with_primary_wlan_interface<F: FnOnce(windows::Win32::Foundation::HANDLE, &GUID) -> bool>(
    f: F,
) -> bool {
    unsafe {
        let mut negotiated_version = 0u32;
        let mut handle = windows::Win32::Foundation::HANDLE::default();
        if WlanOpenHandle(2, None, &mut negotiated_version, &mut handle) != ERROR_SUCCESS.0 {
            return false;
        }
        let mut iface_list_ptr: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        let ok = if WlanEnumInterfaces(handle, None, &mut iface_list_ptr) == ERROR_SUCCESS.0
            && !iface_list_ptr.is_null()
            && (*iface_list_ptr).dwNumberOfItems > 0
        {
            let guid = (*(*iface_list_ptr).InterfaceInfo.as_ptr()).InterfaceGuid;
            let r = f(handle, &guid);
            WlanFreeMemory(iface_list_ptr as *const _);
            r
        } else {
            false
        };
        let _ = WlanCloseHandle(handle, None);
        ok
    }
}

pub fn scan_wifi() -> bool {
    with_primary_wlan_interface(|handle, guid| unsafe {
        WlanScan(handle, guid, None, None, None) == ERROR_SUCCESS.0
    })
}

pub fn set_wifi_radio(on: bool) -> bool {
    set_radio_state(RadioKind::WiFi, on)
}

pub fn disconnect_wifi() -> bool {
    with_primary_wlan_interface(|handle, guid| unsafe {
        WlanDisconnect(handle, guid, None) == ERROR_SUCCESS.0
    })
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn validate_wifi_password(password: Option<&str>, secured: bool) -> Result<(), String> {
    if !secured {
        return Ok(());
    }
    if let Some(pw) = password {
        if !pw.is_empty() && !(8..=63).contains(&pw.len()) {
            return Err("Mật khẩu Wi-Fi phải từ 8 đến 63 ký tự".to_string());
        }
    }
    Ok(())
}

fn build_wifi_profile_xml(ssid: &str, password: Option<&str>, auth_type: &str) -> String {
    let esc_ssid = xml_escape(ssid);
    match (password, auth_type) {
        (Some(pw), "wpa3") if !pw.is_empty() => {
            let esc_pw = xml_escape(pw);
            format!(
                r#"<?xml version="1.0"?>
<WLANProfile xmlns="http://www.microsoft.com/networking/WLAN/profile/v1">
  <name>{esc_ssid}</name>
  <SSIDConfig><SSID><name>{esc_ssid}</name></SSID></SSIDConfig>
  <connectionType>ESS</connectionType>
  <connectionMode>auto</connectionMode>
  <MSM><security>
    <authEncryption><authentication>WPA3SAE</authentication><encryption>AES</encryption><useOneX>false</useOneX></authEncryption>
    <sharedKey><keyType>passPhrase</keyType><protected>false</protected><keyMaterial>{esc_pw}</keyMaterial></sharedKey>
  </security></MSM>
</WLANProfile>"#
            )
        }
        (Some(pw), _) if !pw.is_empty() => {
            let esc_pw = xml_escape(pw);
            format!(
                r#"<?xml version="1.0"?>
<WLANProfile xmlns="http://www.microsoft.com/networking/WLAN/profile/v1">
  <name>{esc_ssid}</name>
  <SSIDConfig><SSID><name>{esc_ssid}</name></SSID></SSIDConfig>
  <connectionType>ESS</connectionType>
  <connectionMode>auto</connectionMode>
  <MSM><security>
    <authEncryption><authentication>WPA2PSK</authentication><encryption>AES</encryption><useOneX>false</useOneX></authEncryption>
    <sharedKey><keyType>passPhrase</keyType><protected>false</protected><keyMaterial>{esc_pw}</keyMaterial></sharedKey>
  </security></MSM>
</WLANProfile>"#
            )
        }
        _ => format!(
            r#"<?xml version="1.0"?>
<WLANProfile xmlns="http://www.microsoft.com/networking/WLAN/profile/v1">
  <name>{esc_ssid}</name>
  <SSIDConfig><SSID><name>{esc_ssid}</name></SSID></SSIDConfig>
  <connectionType>ESS</connectionType>
  <connectionMode>auto</connectionMode>
  <MSM><security>
    <authEncryption><authentication>open</authentication><encryption>none</encryption><useOneX>false</useOneX></authEncryption>
  </security></MSM>
</WLANProfile>"#
        ),
    }
}

pub fn connect_wifi(
    ssid: &str,
    existing_profile_name: Option<&str>,
    password: Option<&str>,
    secured: bool,
    auth_type: Option<&str>,
) -> Result<(), String> {
    validate_wifi_password(password, secured)?;

    let desired_auth = auth_type.unwrap_or(if secured { "wpa2" } else { "open" });
    let has_new_pw = password.map(|p| !p.is_empty()).unwrap_or(false);
    let target_profile = if !has_new_pw {
        existing_profile_name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(ssid)
    } else {
        ssid
    };

    let mut set_err: Option<u32> = None;
    let mut connect_err: Option<u32> = None;

    let ok = with_primary_wlan_interface(|handle, guid| unsafe {
        if has_new_pw || (!secured && existing_profile_name.unwrap_or("").is_empty()) {
            let xml = build_wifi_profile_xml(ssid, password, desired_auth);
            let xml_w: Vec<u16> = OsStr::new(&xml)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let mut reason_code = 0u32;
            let mut rc = WlanSetProfile(
                handle,
                guid,
                WLAN_PROFILE_USER,
                PCWSTR(xml_w.as_ptr()),
                PCWSTR::null(),
                true,
                None,
                &mut reason_code,
            );
            // Retry with WPA2PSK if driver rejects WPA3SAE XML.
            if rc != ERROR_SUCCESS.0 && desired_auth == "wpa3" && has_new_pw {
                let fallback = build_wifi_profile_xml(ssid, password, "wpa2");
                let fb_w: Vec<u16> = OsStr::new(&fallback)
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect();
                rc = WlanSetProfile(
                    handle,
                    guid,
                    WLAN_PROFILE_USER,
                    PCWSTR(fb_w.as_ptr()),
                    PCWSTR::null(),
                    true,
                    None,
                    &mut reason_code,
                );
            }
            if rc != ERROR_SUCCESS.0 {
                set_err = Some(reason_code);
                return false;
            }
        }
        let profile_w: Vec<u16> = OsStr::new(target_profile)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let params = WLAN_CONNECTION_PARAMETERS {
            wlanConnectionMode: wlan_connection_mode_profile,
            strProfile: PCWSTR(profile_w.as_ptr()),
            pDot11Ssid: std::ptr::null_mut(),
            pDesiredBssidList: std::ptr::null_mut(),
            dot11BssType: dot11_BSS_type_infrastructure,
            dwFlags: 0,
        };
        let rc = WlanConnect(handle, guid, &params, None);
        if rc != ERROR_SUCCESS.0 {
            connect_err = Some(rc);
            return false;
        }
        true
    });

    if ok {
        return Ok(());
    }
    if let Some(reason) = set_err {
        return Err(format!("Cấu hình Wi-Fi không hợp lệ (mã lỗi {reason})"));
    }
    // Fallback via hidden netsh if profile name differs.
    let status = Command::new("netsh")
        .args(["wlan", "connect", &format!("name={target_profile}")])
        .creation_flags(CREATE_NO_WINDOW)
        .status();
    if status.map(|s| s.success()).unwrap_or(false) {
        Ok(())
    } else if let Some(rc) = connect_err {
        Err(format!("Không thể kết nối {ssid} (mã lỗi {rc})"))
    } else {
        Err(format!("Không thể kết nối tới Wi-Fi {ssid}"))
    }
}

fn classify_bt_device(cod: u32) -> &'static str {
    let major = (cod >> 8) & 0x1F;
    match major {
        0x02 => "phone",
        0x04 => "headphones",
        0x05 => {
            let minor = (cod >> 2) & 0x3F;
            if minor & 0x10 != 0 {
                "keyboard"
            } else if minor & 0x20 != 0 {
                "mouse"
            } else {
                "peripheral"
            }
        }
        0x01 => "computer",
        _ => "device",
    }
}

pub fn get_bluetooth_state() -> BluetoothState {
    let radio_opt = get_radio_state(RadioKind::Bluetooth);
    let available = radio_opt.is_some();
    let radio_on = radio_opt.unwrap_or(false);

    let mut devices = Vec::new();
    unsafe {
        let params = BLUETOOTH_DEVICE_SEARCH_PARAMS {
            dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
            fReturnAuthenticated: true.into(),
            fReturnRemembered: true.into(),
            fReturnUnknown: false.into(),
            fReturnConnected: true.into(),
            fIssueInquiry: false.into(),
            cTimeoutMultiplier: 0,
            hRadio: Default::default(),
        };
        let mut info = BLUETOOTH_DEVICE_INFO {
            dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
            ..Default::default()
        };
        if let Ok(find_handle) = BluetoothFindFirstDevice(&params, &mut info) {
            loop {
                let name_len = info
                    .szName
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(info.szName.len());
                let name = String::from_utf16_lossy(&info.szName[..name_len])
                    .trim()
                    .to_string();
                let addr_bytes = info.Address.Anonymous.rgBytes;
                let address = format!(
                    "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
                    addr_bytes[5],
                    addr_bytes[4],
                    addr_bytes[3],
                    addr_bytes[2],
                    addr_bytes[1],
                    addr_bytes[0]
                );
                let connected = info.fConnected.as_bool();
                let authenticated = info.fAuthenticated.as_bool();
                let device_type = classify_bt_device(info.ulClassofDevice).to_string();
                let is_audio = matches!(device_type.as_str(), "headphones");
                if !name.is_empty() {
                    devices.push(BluetoothDevice {
                        name,
                        address,
                        connected,
                        authenticated,
                        device_type,
                        battery_pct: None,
                        can_toggle: true,
                        is_audio,
                    });
                }
                if BluetoothFindNextDevice(find_handle, &mut info).is_err() {
                    break;
                }
            }
            let _ = BluetoothFindDeviceClose(find_handle);
        }
    }

    // Enrich classic BT devices with real battery / toggle info from peripheral hub snapshot
    // and include any paired BLE devices missed by BluetoothFindFirstDevice.
    let snap = crate::platform::peripherals::latest_snapshot();
    for p in &snap.devices {
        if !matches!(p.transport.as_str(), "bt" | "ble") {
            continue;
        }
        let p_addr = p.bt_address.as_deref().unwrap_or("");
        if let Some(existing) = devices.iter_mut().find(|d| {
            (!p_addr.is_empty() && d.address.eq_ignore_ascii_case(p_addr))
                || d.name.eq_ignore_ascii_case(&p.name)
        }) {
            if let Some(pct) = p.battery_pct {
                existing.battery_pct = Some(pct as u32);
            }
            existing.connected = existing.connected || p.connected;
            existing.can_toggle = p.can_toggle;
            existing.is_audio = p.is_audio || existing.is_audio;
            if p.kind != "generic" {
                existing.device_type = p.kind.clone();
            }
        } else if p.paired {
            devices.push(BluetoothDevice {
                name: p.name.clone(),
                address: p_addr.to_string(),
                connected: p.connected,
                authenticated: p.paired,
                device_type: p.kind.clone(),
                battery_pct: p.battery_pct.map(|v| v as u32),
                can_toggle: p.can_toggle,
                is_audio: p.is_audio,
            });
        }
    }

    devices.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    BluetoothState {
        available,
        radio_on,
        devices,
        error: None,
    }
}

pub fn set_bluetooth_radio(on: bool) -> bool {
    set_radio_state(RadioKind::Bluetooth, on)
}

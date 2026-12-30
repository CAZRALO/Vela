use crate::config::AppConfig;
use crate::ipc::{BackendEvent, PeripheralsSnapshot, PillAlert};
use crate::platform::peripheral_alert_eval::{
    AlertDeviceSnapshot, AlertEvaluationService, AlertSettings, AlertSeverity,
};
use crate::platform::peripheral_diagnostics::HardwareDiagnosticsService;
use crate::platform::peripheral_estimator::BatteryEstimatorService;
use crate::platform::peripheral_history::{
    BatteryLogEntry, ChargeSession, SqliteBatteryHistoryRepository,
};
use crate::platform::peripheral_protocols::{
    aggregate_peripherals, asus_rog_parse_response, classify_device, compx_nordic_build_query,
    compx_nordic_parse_response, corsair_parse_response, extract_bt_address_from_id,
    format_generic_fallback, hidpp_build_feature_call, hidpp_build_get_feature_index,
    hidpp_is_error, hidpp_parse_battery_status, hidpp_parse_battery_voltage,
    hidpp_parse_feature_index, hidpp_parse_name_chunk, hidpp_parse_unified_battery,
    hyperx_parse_response, is_generic_chip_manufacturer, is_generic_usb_name,
    parse_bt_address, parse_dualshock4_report, parse_dualsense_report, parse_switch_pro_report,
    qmk_parse_battery_response, razer_build_feature_report, razer_known_device,
    razer_parse_battery, razer_parse_charging, steelseries_parse_response,
    xenta_beken_parse_passive_frame, BatteryReading, ChargingKind, DeviceKind,
    RawPeripheralCandidate, TransportKind, HIDPP_FEATURE_BATTERY_STATUS,
    HIDPP_FEATURE_BATTERY_VOLTAGE, HIDPP_FEATURE_DEVICE_NAME, HIDPP_FEATURE_UNIFIED_BATTERY,
    PID_DS4_V1, PID_DS4_V2, PID_DUALSENSE, PID_DUALSENSE_EDGE, PID_SWITCH_PRO, QMK_RAW_USAGE,
    QMK_RAW_USAGE_PAGE, RAZER_CMD_CLASS_POWER, RAZER_CMD_GET_BATTERY, RAZER_CMD_GET_CHARGING,
    RAZER_REPORT_LEN, VID_ASUS, VID_COMPX, VID_CORSAIR, VID_HP_HYPERX, VID_HYPERX, VID_KEYCHRON,
    VID_LOGITECH, VID_NINTENDO, VID_RAZER, VID_SONY, VID_STEELSERIES, VID_TELINK, VID_XENTA_BEKEN,
    XENTA_BEKEN_PASSIVE_USAGE_PAGE,
};
use crate::platform::{network, pill_alerts};
use crate::windows_ui::AppEvent;
use chrono::{Duration as ChronoDuration, Local, Utc};
use std::collections::{HashMap, HashSet};
use std::ffi::{c_void, OsStr};
use std::os::windows::ffi::OsStrExt;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tao::event_loop::EventLoopProxy;
use windows::core::{GUID, PCWSTR};
use windows::Devices::Bluetooth::GenericAttributeProfile::{
    GattCharacteristicUuids, GattCommunicationStatus, GattServiceUuids,
};
use windows::Devices::Bluetooth::{BluetoothCacheMode, BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::DeviceInformation;
use windows::Gaming::Input::Gamepad;
use windows::Media::Audio::{AudioPlaybackConnection, AudioPlaybackConnectionOpenResultStatus};
use windows::Storage::Streams::DataReader;
use windows::System::Power::BatteryStatus;
use windows::Win32::Devices::Bluetooth::{
    BluetoothFindDeviceClose, BluetoothFindFirstDevice, BluetoothFindFirstRadio,
    BluetoothFindNextDevice, BluetoothFindNextRadio, BluetoothFindRadioClose,
    BluetoothGetDeviceInfo, BluetoothSetServiceState, BLUETOOTH_DEVICE_INFO,
    BLUETOOTH_DEVICE_SEARCH_PARAMS, BLUETOOTH_FIND_RADIO_PARAMS, BLUETOOTH_SERVICE_DISABLE,
    BLUETOOTH_SERVICE_ENABLE,
};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiEnumDeviceInterfaces,
    SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW, SetupDiGetDevicePropertyW,
    DIGCF_ALLCLASSES, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, HDEVINFO,
    SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W, SP_DEVINFO_DATA,
};
use windows::Win32::Devices::HumanInterfaceDevice::{
    HidD_FreePreparsedData, HidD_GetAttributes, HidD_GetFeature, HidD_GetHidGuid,
    HidD_GetManufacturerString, HidD_GetPreparsedData, HidD_GetProductString,
    HidD_GetSerialNumberString, HidD_SetFeature, HidP_GetCaps, HidP_GetUsageValue,
    HidP_GetValueCaps, HidP_Feature, HIDD_ATTRIBUTES, HIDP_CAPS, HIDP_STATUS_SUCCESS,
    HIDP_VALUE_CAPS, PHIDP_PREPARSED_DATA,
};
use windows::Win32::Devices::Properties::{
    DEVPROPTYPE, DEVPROP_TYPE_BYTE, DEVPROP_TYPE_GUID, DEVPROP_TYPE_STRING, DEVPROP_TYPE_UINT32,
    DEVPROP_TYPE_UINT64,
};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, DEVPROPKEY, ERROR_IO_PENDING, HANDLE, WAIT_OBJECT_0,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::UI::Input::XboxController::{
    XInputGetBatteryInformation, BATTERY_DEVTYPE_GAMEPAD, BATTERY_LEVEL_FULL, BATTERY_LEVEL_LOW,
    BATTERY_LEVEL_MEDIUM, BATTERY_TYPE_DISCONNECTED, BATTERY_TYPE_WIRED, XINPUT_BATTERY_INFORMATION,
};

const GENERIC_READ_ACCESS: u32 = 0x8000_0000;
const GENERIC_WRITE_ACCESS: u32 = 0x4000_0000;

const DEVPKEY_DEVICE_FRIENDLY_NAME: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0xA45C254E_DF1C_4EFD_8020_67D146A850E0),
    pid: 14,
};
const DEVPKEY_DEVICE_CONTAINER_ID: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0x8C7ED206_3F8A_4827_B3AB_AE9E1FAEFC6C),
    pid: 2,
};
const DEVPKEY_DEVICE_BUS_REPORTED_DESC: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0x540B947E_8B40_45BC_A8A2_6A0B894CBDA2),
    pid: 4,
};
const DEVPKEY_BT_DEVICE_ADDRESS: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0x2BD67D8B_8BEB_48D5_87E0_6CDA3428040A),
    pid: 1,
};
const DEVPKEY_BT_CLASS_OF_DEVICE: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0x2BD67D8B_8BEB_48D5_87E0_6CDA3428040A),
    pid: 10,
};
const DEVPKEY_BT_BATTERY: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0x104EA319_6EE2_4701_BD47_8DDBF425BBE5),
    pid: 2,
};

const UUID_AUDIO_SINK: GUID = GUID::from_u128(0x0000110B_0000_1000_8000_00805F9B34FB);
const UUID_HANDSFREE: GUID = GUID::from_u128(0x0000111E_0000_1000_8000_00805F9B34FB);
const UUID_HEADSET: GUID = GUID::from_u128(0x00001108_0000_1000_8000_00805F9B34FB);
const UUID_HID_SERVICE: GUID = GUID::from_u128(0x00001124_0000_1000_8000_00805F9B34FB);

fn ensure_winrt() {
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn utf16_bytes_to_string(buf: &[u8]) -> String {
    let mut words = Vec::with_capacity(buf.len() / 2);
    for chunk in buf.chunks_exact(2) {
        let w = u16::from_le_bytes([chunk[0], chunk[1]]);
        if w == 0 {
            break;
        }
        words.push(w);
    }
    String::from_utf16_lossy(&words).trim().to_string()
}

fn guid_bytes_to_string(buf: &[u8]) -> Option<String> {
    if buf.len() < 16 {
        return None;
    }
    let g = GUID::from_values(
        u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]),
        u16::from_le_bytes([buf[4], buf[5]]),
        u16::from_le_bytes([buf[6], buf[7]]),
        [
            buf[8], buf[9], buf[10], buf[11], buf[12], buf[13], buf[14], buf[15],
        ],
    );
    if g == GUID::zeroed() {
        return None;
    }
    Some(format!("{g:?}").to_lowercase())
}

// ============================================================================
// Global caches: latest snapshot & passive HID store (VID 0x1D57)
// ============================================================================

fn snapshot_cache() -> &'static Mutex<PeripheralsSnapshot> {
    static CACHE: OnceLock<Mutex<PeripheralsSnapshot>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(PeripheralsSnapshot::default()))
}

pub fn latest_snapshot() -> PeripheralsSnapshot {
    snapshot_cache()
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

fn diagnostics() -> &'static HardwareDiagnosticsService {
    static DIAG: OnceLock<HardwareDiagnosticsService> = OnceLock::new();
    DIAG.get_or_init(HardwareDiagnosticsService::new)
}

fn history_repo() -> &'static SqliteBatteryHistoryRepository {
    static REPO: OnceLock<SqliteBatteryHistoryRepository> = OnceLock::new();
    REPO.get_or_init(|| {
        let repo = SqliteBatteryHistoryRepository::new(None);
        let _ = repo.initialize();
        let _ = repo.prune_old_logs(30);
        repo
    })
}

#[allow(dead_code)]
pub fn diagnostics_text() -> String {
    diagnostics().export_text()
}

#[allow(dead_code)]
pub fn get_device_history(device_id: &str, hours: i64) -> Vec<BatteryLogEntry> {
    history_repo()
        .get_history(device_id, ChronoDuration::hours(hours.max(1)))
        .unwrap_or_default()
}

#[allow(dead_code)]
pub fn get_charge_sessions(device_id: &str, limit: i64) -> Vec<ChargeSession> {
    history_repo()
        .get_charge_sessions(device_id, limit.max(1))
        .unwrap_or_default()
}

struct PassiveHidStore {
    readings: HashMap<String, (BatteryReading, Instant)>,
    active_keys: HashSet<String>,
    wake_tx: Option<mpsc::Sender<()>>,
}

fn passive_store() -> &'static Mutex<PassiveHidStore> {
    static STORE: OnceLock<Mutex<PassiveHidStore>> = OnceLock::new();
    STORE.get_or_init(|| {
        Mutex::new(PassiveHidStore {
            readings: HashMap::new(),
            active_keys: HashSet::new(),
            wake_tx: None,
        })
    })
}

// ============================================================================
// Safe Handle Wrapper
// ============================================================================

struct OwnedHandle(HANDLE);

impl OwnedHandle {
    fn is_valid(&self) -> bool {
        !self.0.is_invalid() && !self.0 .0.is_null()
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if self.is_valid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

struct OwnedDevInfo(HDEVINFO);

impl Drop for OwnedDevInfo {
    fn drop(&mut self) {
        unsafe {
            let _ = SetupDiDestroyDeviceInfoList(self.0);
        }
    }
}

// ============================================================================
// SetupAPI Property Helpers
// ============================================================================

fn read_dev_prop_raw(dev_info_set: HDEVINFO, dev_info: &SP_DEVINFO_DATA, key: &DEVPROPKEY) -> Option<(DEVPROPTYPE, Vec<u8>)> {
    let mut prop_type = DEVPROPTYPE::default();
    let mut req = 0u32;
    unsafe {
        let _ = SetupDiGetDevicePropertyW(
            dev_info_set,
            dev_info,
            key,
            &mut prop_type,
            None,
            Some(&mut req),
            0,
        );
    }
    if req == 0 || req > 2048 {
        return None;
    }
    let mut buf = vec![0u8; req as usize];
    let ok = unsafe {
        SetupDiGetDevicePropertyW(
            dev_info_set,
            dev_info,
            key,
            &mut prop_type,
            Some(&mut buf),
            Some(&mut req),
            0,
        )
        .is_ok()
    };
    if !ok {
        return None;
    }
    buf.truncate(req as usize);
    Some((prop_type, buf))
}

fn read_dev_string(dev_info_set: HDEVINFO, dev_info: &SP_DEVINFO_DATA, key: &DEVPROPKEY) -> Option<String> {
    let (pt, buf) = read_dev_prop_raw(dev_info_set, dev_info, key)?;
    if pt != DEVPROP_TYPE_STRING {
        return None;
    }
    let s = utf16_bytes_to_string(&buf);
    (!s.is_empty()).then_some(s)
}

fn read_dev_container_id(dev_info_set: HDEVINFO, dev_info: &SP_DEVINFO_DATA) -> Option<String> {
    let (pt, buf) = read_dev_prop_raw(dev_info_set, dev_info, &DEVPKEY_DEVICE_CONTAINER_ID)?;
    if pt != DEVPROP_TYPE_GUID {
        return None;
    }
    guid_bytes_to_string(&buf)
}

fn read_dev_battery(dev_info_set: HDEVINFO, dev_info: &SP_DEVINFO_DATA) -> Option<u8> {
    let (pt, buf) = read_dev_prop_raw(dev_info_set, dev_info, &DEVPKEY_BT_BATTERY)?;
    if pt == DEVPROP_TYPE_BYTE && !buf.is_empty() {
        let v = buf[0];
        return (v <= 100).then_some(v);
    }
    if pt == DEVPROP_TYPE_UINT32 && buf.len() >= 4 {
        let v = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
        return Some(v.min(100) as u8);
    }
    None
}

fn read_dev_bt_address(dev_info_set: HDEVINFO, dev_info: &SP_DEVINFO_DATA) -> Option<u64> {
    let (pt, buf) = read_dev_prop_raw(dev_info_set, dev_info, &DEVPKEY_BT_DEVICE_ADDRESS)?;
    if pt == DEVPROP_TYPE_UINT64 && buf.len() >= 8 {
        let v = u64::from_le_bytes([
            buf[0], buf[1], buf[2], buf[3], buf[4], buf[5], buf[6], buf[7],
        ]);
        return (v > 0).then_some(v);
    }
    if pt == DEVPROP_TYPE_STRING {
        return parse_bt_address(&utf16_bytes_to_string(&buf));
    }
    None
}

fn read_dev_cod(dev_info_set: HDEVINFO, dev_info: &SP_DEVINFO_DATA) -> Option<u32> {
    let (pt, buf) = read_dev_prop_raw(dev_info_set, dev_info, &DEVPKEY_BT_CLASS_OF_DEVICE)?;
    if pt == DEVPROP_TYPE_UINT32 && buf.len() >= 4 {
        return Some(u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]));
    }
    None
}

// ============================================================================
// 1. SetupAPI PnP Battery Index + Bluetooth Classic/BLE Provider
// ============================================================================

#[derive(Clone, Copy)]
struct PnpBatInfo {
    battery: Option<u8>,
    cod: Option<u32>,
}

#[derive(Default)]
struct PnpBatteryIndex {
    by_container: HashMap<String, PnpBatInfo>,
    by_address: HashMap<u64, PnpBatInfo>,
    by_name: HashMap<String, PnpBatInfo>,
}

fn scan_pnp_enum(enumerator: &str, index: &mut PnpBatteryIndex) {
    let enum_w = to_wide(enumerator);
    let Ok(set) = (unsafe {
        SetupDiGetClassDevsW(
            None,
            PCWSTR(enum_w.as_ptr()),
            None,
            DIGCF_PRESENT | DIGCF_ALLCLASSES,
        )
    }) else {
        return;
    };
    let _guard = OwnedDevInfo(set);

    let mut i = 0u32;
    loop {
        let mut dev_info = SP_DEVINFO_DATA {
            cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32,
            ..Default::default()
        };
        if unsafe { SetupDiEnumDeviceInfo(set, i, &mut dev_info) }.is_err() {
            break;
        }
        i += 1;

        let battery = read_dev_battery(set, &dev_info);
        let cod = read_dev_cod(set, &dev_info);
        if battery.is_none() && cod.is_none() {
            continue;
        }
        let info = PnpBatInfo { battery, cod };
        if let Some(cid) = read_dev_container_id(set, &dev_info) {
            let entry = index.by_container.entry(cid).or_insert(info);
            if entry.battery.is_none() && info.battery.is_some() {
                entry.battery = info.battery;
            }
            if entry.cod.is_none() && info.cod.is_some() {
                entry.cod = info.cod;
            }
        }
        if let Some(addr) = read_dev_bt_address(set, &dev_info) {
            let entry = index.by_address.entry(addr).or_insert(info);
            if entry.battery.is_none() && info.battery.is_some() {
                entry.battery = info.battery;
            }
            if entry.cod.is_none() && info.cod.is_some() {
                entry.cod = info.cod;
            }
        }
        if let Some(name) = read_dev_string(set, &dev_info, &DEVPKEY_DEVICE_FRIENDLY_NAME) {
            let key = name.to_lowercase();
            let entry = index.by_name.entry(key).or_insert(info);
            if entry.battery.is_none() && info.battery.is_some() {
                entry.battery = info.battery;
            }
            if entry.cod.is_none() && info.cod.is_some() {
                entry.cod = info.cod;
            }
        }
    }
}

fn scan_pnp_battery_index() -> PnpBatteryIndex {
    let mut index = PnpBatteryIndex::default();
    for enumerator in ["BTHENUM", "BTHLEDEVICE", "BTHLE", "HID"] {
        scan_pnp_enum(enumerator, &mut index);
    }
    index
}

fn scan_bluetooth_classic_win32(pnp: &PnpBatteryIndex) -> Vec<RawPeripheralCandidate> {
    let mut results = Vec::new();
    unsafe {
        let params = BLUETOOTH_DEVICE_SEARCH_PARAMS {
            dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
            fReturnAuthenticated: true.into(),
            fReturnRemembered: true.into(),
            fReturnUnknown: false.into(),
            fReturnConnected: true.into(),
            fIssueInquiry: false.into(),
            cTimeoutMultiplier: 0,
            hRadio: HANDLE::default(),
        };
        let mut info = BLUETOOTH_DEVICE_INFO {
            dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
            ..Default::default()
        };
        if let Ok(find) = BluetoothFindFirstDevice(&params, &mut info) {
            loop {
                let len = info
                    .szName
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(info.szName.len());
                let name = String::from_utf16_lossy(&info.szName[..len])
                    .trim()
                    .to_string();
                let b = info.Address.Anonymous.rgBytes;
                let bt_addr = u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], 0, 0]);
                let connected = info.fConnected.as_bool();
                let cod = (info.ulClassofDevice != 0).then_some(info.ulClassofDevice);

                if !name.is_empty() && bt_addr > 0 {
                    let bat = pnp
                        .by_address
                        .get(&bt_addr)
                        .and_then(|x| x.battery)
                        .or_else(|| pnp.by_name.get(&name.to_lowercase()).and_then(|x| x.battery));
                    let kind = classify_device(&name, None, None, None, None, cod, None);
                    let is_audio = matches!(
                        kind,
                        DeviceKind::Headset | DeviceKind::Earbuds | DeviceKind::Speaker
                    );
                    results.push(RawPeripheralCandidate {
                        id: format!("bt:{bt_addr:012X}"),
                        container_id: None,
                        bt_address: Some(bt_addr),
                        vendor_id: None,
                        product_id: None,
                        serial: None,
                        native_name: name,
                        kind,
                        transport: TransportKind::BluetoothClassic,
                        battery_pct: if connected { bat } else { None },
                        charging: ChargingKind::Unknown,
                        voltage_mv: None,
                        connected,
                        paired: true,
                        dual_mode: false,
                        can_toggle: true,
                        is_audio,
                        provider: "Bluetooth PnP".to_string(),
                        priority: 18,
                    });
                }
                if BluetoothFindNextDevice(find, &mut info).is_err() {
                    break;
                }
            }
            let _ = BluetoothFindDeviceClose(find);
        }
    }
    results
}

fn scan_bluetooth_winrt(pnp: &PnpBatteryIndex) -> Vec<RawPeripheralCandidate> {
    ensure_winrt();
    let mut results = Vec::new();
    let mut connected_ids: HashSet<String> = HashSet::new();

    if let Ok(sel) = BluetoothDevice::GetDeviceSelectorFromConnectionStatus(BluetoothConnectionStatus::Connected) {
        if let Ok(list) = DeviceInformation::FindAllAsyncAqsFilter(&sel).and_then(|op| op.get()) {
            for dev in list {
                if let Ok(id) = dev.Id() {
                    connected_ids.insert(id.to_string().to_lowercase());
                }
            }
        }
    }
    if let Ok(sel) = BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(BluetoothConnectionStatus::Connected) {
        if let Ok(list) = DeviceInformation::FindAllAsyncAqsFilter(&sel).and_then(|op| op.get()) {
            for dev in list {
                if let Ok(id) = dev.Id() {
                    connected_ids.insert(id.to_string().to_lowercase());
                }
            }
        }
    }

    let selectors = [
        (BluetoothDevice::GetDeviceSelectorFromPairingState(true).ok(), false),
        (BluetoothLEDevice::GetDeviceSelectorFromPairingState(true).ok(), true),
    ];

    for (sel_opt, is_ble_sel) in selectors {
        let Some(sel) = sel_opt else {
            continue;
        };
        let Ok(list) = DeviceInformation::FindAllAsyncAqsFilter(&sel).and_then(|op| op.get()) else {
            continue;
        };
        for dev in list {
            let Ok(name_h) = dev.Name() else { continue };
            let name = name_h.to_string().trim().to_string();
            if name.is_empty() {
                continue;
            }
            let Ok(id_h) = dev.Id() else { continue };
            let id_str = id_h.to_string();
            let id_low = id_str.to_lowercase();
            let is_ble = is_ble_sel || id_low.contains("bluetoothle");
            let is_connected = connected_ids.contains(&id_low);
            let bt_addr = extract_bt_address_from_id(&id_str);

            let mut battery = None;
            let mut cod = None;
            if let Some(addr) = bt_addr {
                if let Some(info) = pnp.by_address.get(&addr) {
                    battery = info.battery;
                    cod = info.cod;
                }
            }
            if battery.is_none() {
                if let Some(info) = pnp.by_name.get(&name.to_lowercase()) {
                    battery = info.battery;
                    cod = cod.or(info.cod);
                }
            }

            let kind = classify_device(&name, None, None, None, None, cod, None);
            let is_audio = matches!(
                kind,
                DeviceKind::Headset | DeviceKind::Earbuds | DeviceKind::Speaker
            );
            let dev_id = match bt_addr.filter(|&a| a > 0) {
                Some(a) => format!("bt:{a:012X}"),
                None => format!("aep:{id_str}"),
            };

            results.push(RawPeripheralCandidate {
                id: dev_id,
                container_id: None,
                bt_address: bt_addr,
                vendor_id: None,
                product_id: None,
                serial: None,
                native_name: name,
                kind,
                transport: if is_ble {
                    TransportKind::BluetoothLE
                } else {
                    TransportKind::BluetoothClassic
                },
                battery_pct: if is_connected { battery } else { None },
                charging: ChargingKind::Unknown,
                voltage_mv: None,
                connected: is_connected,
                paired: true,
                dual_mode: false,
                can_toggle: bt_addr.map(|a| a > 0).unwrap_or(false),
                is_audio,
                provider: "Bluetooth PnP".to_string(),
                priority: 22,
            });
        }
    }

    results
}

// ============================================================================
// 2. BLE GATT Battery Service (0x180F / 0x2A19) with bounded timeout
// ============================================================================

fn scan_ble_gatt_bounded() -> Vec<RawPeripheralCandidate> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        ensure_winrt();
        let mut out = Vec::new();
        let Ok(sel) = BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(BluetoothConnectionStatus::Connected) else {
            let _ = tx.send(out);
            return;
        };
        let Ok(devices) = DeviceInformation::FindAllAsyncAqsFilter(&sel).and_then(|op| op.get()) else {
            let _ = tx.send(out);
            return;
        };
        let Ok(bat_svc_uuid) = GattServiceUuids::Battery() else {
            let _ = tx.send(out);
            return;
        };
        let Ok(bat_char_uuid) = GattCharacteristicUuids::BatteryLevel() else {
            let _ = tx.send(out);
            return;
        };

        for dev_info in devices {
            let Ok(id) = dev_info.Id() else { continue };
            let fallback_name = dev_info.Name().map(|s| s.to_string()).unwrap_or_default();
            let Ok(ble) = BluetoothLEDevice::FromIdAsync(&id).and_then(|op| op.get()) else {
                continue;
            };
            let Ok(svc_res) = ble
                .GetGattServicesForUuidWithCacheModeAsync(bat_svc_uuid, BluetoothCacheMode::Cached)
                .and_then(|op| op.get())
            else {
                continue;
            };
            if svc_res.Status().ok() != Some(GattCommunicationStatus::Success) {
                continue;
            }
            let Ok(svcs) = svc_res.Services() else { continue };
            let Ok(svc) = svcs.GetAt(0) else { continue };
            let Ok(char_res) = svc
                .GetCharacteristicsForUuidWithCacheModeAsync(bat_char_uuid, BluetoothCacheMode::Cached)
                .and_then(|op| op.get())
            else {
                let _ = svc.Close();
                continue;
            };
            if char_res.Status().ok() != Some(GattCommunicationStatus::Success) {
                let _ = svc.Close();
                continue;
            }
            let Ok(chars) = char_res.Characteristics() else {
                let _ = svc.Close();
                continue;
            };
            let Ok(ch) = chars.GetAt(0) else {
                let _ = svc.Close();
                continue;
            };
            let read_res = ch
                .ReadValueWithCacheModeAsync(BluetoothCacheMode::Uncached)
                .and_then(|op| op.get())
                .ok()
                .filter(|r| {
                    r.Status().ok() == Some(GattCommunicationStatus::Success)
                        && r.Value().ok().and_then(|b| b.Length().ok()).unwrap_or(0) > 0
                })
                .or_else(|| {
                    ch.ReadValueWithCacheModeAsync(BluetoothCacheMode::Cached)
                        .and_then(|op| op.get())
                        .ok()
                });
            let _ = svc.Close();

            let Some(res) = read_res else { continue };
            if res.Status().ok() != Some(GattCommunicationStatus::Success) {
                continue;
            }
            let Ok(buf) = res.Value() else { continue };
            let Ok(reader) = DataReader::FromBuffer(&buf) else { continue };
            let Ok(raw) = reader.ReadByte() else { continue };
            let pct = raw.min(100);

            let bt_addr = ble.BluetoothAddress().unwrap_or(0);
            let name = ble
                .Name()
                .map(|s| s.to_string())
                .ok()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(fallback_name);
            let kind = classify_device(&name, None, None, None, None, None, None);
            let is_audio = matches!(
                kind,
                DeviceKind::Headset | DeviceKind::Earbuds | DeviceKind::Speaker
            );
            out.push(RawPeripheralCandidate {
                id: format!("bt:{bt_addr:012X}"),
                container_id: None,
                bt_address: (bt_addr > 0).then_some(bt_addr),
                vendor_id: None,
                product_id: None,
                serial: None,
                native_name: name,
                kind,
                transport: TransportKind::BluetoothLE,
                battery_pct: Some(pct),
                charging: ChargingKind::Unknown,
                voltage_mv: None,
                connected: true,
                paired: true,
                dual_mode: false,
                can_toggle: bt_addr > 0,
                is_audio,
                provider: "BLE GATT".to_string(),
                priority: 35,
            });
        }
        let _ = tx.send(out);
    });

    rx.recv_timeout(Duration::from_millis(2500))
        .unwrap_or_default()
}

// ============================================================================
// 3. Win32 HID Enumeration & Overlapped I/O
// ============================================================================

#[derive(Clone)]
struct HidEndpoint {
    device_path: String,
    vendor_id: u16,
    product_id: u16,
    usage_page: u16,
    usage: u16,
    input_len: u16,
    output_len: u16,
    feature_len: u16,
    product_name: Option<String>,
    manufacturer: Option<String>,
    serial: Option<String>,
    container_id: Option<String>,
}

fn read_hid_string(handle: HANDLE, mode: u8) -> Option<String> {
    let mut buf = vec![0u16; 128];
    let ok = unsafe {
        match mode {
            0 => HidD_GetProductString(handle, buf.as_mut_ptr() as *mut c_void, (buf.len() * 2) as u32),
            1 => HidD_GetManufacturerString(handle, buf.as_mut_ptr() as *mut c_void, (buf.len() * 2) as u32),
            _ => HidD_GetSerialNumberString(handle, buf.as_mut_ptr() as *mut c_void, (buf.len() * 2) as u32),
        }
    };
    if !ok {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let s = String::from_utf16_lossy(&buf[..len]).trim().to_string();
    (!s.is_empty()).then_some(s)
}

fn open_hid(path: &str, access: u32, flags: u32) -> Option<OwnedHandle> {
    let w = to_wide(path);
    let h = unsafe {
        CreateFileW(
            PCWSTR(w.as_ptr()),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(flags),
            None,
        )
        .ok()?
    };
    let owned = OwnedHandle(h);
    owned.is_valid().then_some(owned)
}

fn enumerate_hid_endpoints() -> Vec<HidEndpoint> {
    let mut list = Vec::new();
    let hid_guid = unsafe { HidD_GetHidGuid() };
    let Ok(set) = (unsafe {
        SetupDiGetClassDevsW(
            Some(&hid_guid),
            None,
            None,
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    }) else {
        return list;
    };
    let _guard = OwnedDevInfo(set);

    let mut idx = 0u32;
    loop {
        let mut iface = SP_DEVICE_INTERFACE_DATA {
            cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
            ..Default::default()
        };
        if unsafe { SetupDiEnumDeviceInterfaces(set, None, &hid_guid, idx, &mut iface) }.is_err() {
            break;
        }
        idx += 1;

        let mut req_size = 0u32;
        let _ = unsafe {
            SetupDiGetDeviceInterfaceDetailW(set, &iface, None, 0, Some(&mut req_size), None)
        };
        if !(8..=4096).contains(&req_size) {
            continue;
        }

        let mut detail_buf = vec![0u8; req_size as usize];
        let detail_ptr = detail_buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
        unsafe {
            (*detail_ptr).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
        }
        let mut dev_info = SP_DEVINFO_DATA {
            cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32,
            ..Default::default()
        };
        if unsafe {
            SetupDiGetDeviceInterfaceDetailW(
                set,
                &iface,
                Some(detail_ptr),
                req_size,
                None,
                Some(&mut dev_info),
            )
        }
        .is_err()
        {
            continue;
        }

        let path_bytes = &detail_buf[4..];
        let path = utf16_bytes_to_string(path_bytes);
        if path.is_empty() {
            continue;
        }

        let container_id = read_dev_container_id(set, &dev_info);
        let bus_desc = read_dev_string(set, &dev_info, &DEVPKEY_DEVICE_BUS_REPORTED_DESC);
        let friendly_desc = read_dev_string(set, &dev_info, &DEVPKEY_DEVICE_FRIENDLY_NAME);

        // Open with access = 0 so OS-locked Mouse/Keyboard collections remain inspectable.
        let Some(handle) = open_hid(&path, 0, 0) else {
            continue;
        };

        let mut attrs = HIDD_ATTRIBUTES {
            Size: std::mem::size_of::<HIDD_ATTRIBUTES>() as u32,
            ..Default::default()
        };
        if !unsafe { HidD_GetAttributes(handle.0, &mut attrs) } {
            continue;
        }

        let mut preparsed = PHIDP_PREPARSED_DATA::default();
        if !unsafe { HidD_GetPreparsedData(handle.0, &mut preparsed) } || preparsed.0 == 0 {
            continue;
        }
        let mut caps = HIDP_CAPS::default();
        let caps_status = unsafe { HidP_GetCaps(preparsed, &mut caps) };
        let _ = unsafe { HidD_FreePreparsedData(preparsed) };
        if caps_status != HIDP_STATUS_SUCCESS {
            continue;
        }

        let mut product_name = read_hid_string(handle.0, 0);
        let needs_fallback = product_name
            .as_deref()
            .map(is_generic_usb_name)
            .unwrap_or(true);
        if needs_fallback {
            if let Some(bd) = bus_desc.filter(|b| !is_generic_usb_name(b)) {
                product_name = Some(bd);
            } else if let Some(fd) = friendly_desc.filter(|f| !is_generic_usb_name(f)) {
                product_name = Some(fd);
            }
        }

        let manufacturer = read_hid_string(handle.0, 1);
        let serial = read_hid_string(handle.0, 2);

        list.push(HidEndpoint {
            device_path: path,
            vendor_id: attrs.VendorID,
            product_id: attrs.ProductID,
            usage_page: caps.UsagePage,
            usage: caps.Usage,
            input_len: caps.InputReportByteLength,
            output_len: caps.OutputReportByteLength,
            feature_len: caps.FeatureReportByteLength,
            product_name,
            manufacturer,
            serial,
            container_id,
        });
    }

    list
}

fn hid_write_and_read(handle: HANDLE, request: &[u8], expected_len: usize, timeout_ms: u32) -> Option<Vec<u8>> {
    // Write
    let write_evt = OwnedHandle(unsafe { CreateEventW(None, true, false, None).ok()? });
    let mut ov_w = OVERLAPPED {
        hEvent: write_evt.0,
        ..Default::default()
    };
    let mut written = 0u32;
    let w_res = unsafe { WriteFile(handle, Some(request), Some(&mut written), Some(&mut ov_w)) };
    if w_res.is_err() {
        if unsafe { GetLastError() } != ERROR_IO_PENDING {
            return None;
        }
        if unsafe { WaitForSingleObject(write_evt.0, timeout_ms) } != WAIT_OBJECT_0 {
            unsafe {
                let _ = CancelIoEx(handle, None);
            }
            return None;
        }
        if unsafe { GetOverlappedResult(handle, &ov_w, &mut written, false) }.is_err() {
            return None;
        }
    }

    // Read
    hid_read_overlapped(handle, expected_len, timeout_ms)
}

fn hid_read_overlapped(handle: HANDLE, length: usize, timeout_ms: u32) -> Option<Vec<u8>> {
    if length == 0 {
        return None;
    }
    let read_evt = OwnedHandle(unsafe { CreateEventW(None, true, false, None).ok()? });
    let mut ov_r = OVERLAPPED {
        hEvent: read_evt.0,
        ..Default::default()
    };
    let mut buf = vec![0u8; length];
    let mut read = 0u32;
    let r_res = unsafe { ReadFile(handle, Some(&mut buf), Some(&mut read), Some(&mut ov_r)) };
    if r_res.is_err() {
        if unsafe { GetLastError() } != ERROR_IO_PENDING {
            return None;
        }
        if unsafe { WaitForSingleObject(read_evt.0, timeout_ms) } != WAIT_OBJECT_0 {
            unsafe {
                let _ = CancelIoEx(handle, None);
            }
            return None;
        }
        if unsafe { GetOverlappedResult(handle, &ov_r, &mut read, false) }.is_err() {
            return None;
        }
    }
    if read == 0 {
        return None;
    }
    buf.truncate(read as usize);
    Some(buf)
}

fn pad_to_len(src: &[u8], target: usize) -> Vec<u8> {
    if target == 0 || src.len() == target {
        return src.to_vec();
    }
    let mut dst = vec![0u8; target];
    let n = src.len().min(target);
    dst[..n].copy_from_slice(&src[..n]);
    dst
}

fn endpoint_key(ep: &HidEndpoint) -> String {
    let suffix = ep
        .serial
        .as_deref()
        .filter(|s| !s.is_empty())
        .or(ep.container_id.as_deref())
        .unwrap_or("0");
    format!("hid:{:04X}:{:04X}:{suffix}", ep.vendor_id, ep.product_id)
}

// ============================================================================
// 4. 2.4GHz Vendor Probes & Passive Listener (VID 0x1D57)
// ============================================================================

fn probe_logitech_hidpp(endpoints: &[HidEndpoint], out: &mut Vec<RawPeripheralCandidate>) {
    let mut seen: HashSet<(u16, Option<String>, u16)> = HashSet::new();
    for ep in endpoints {
        if ep.vendor_id != VID_LOGITECH
            || ep.usage_page < 0xFF00
            || !matches!(ep.input_len, 7 | 20 | 32 | 64)
            || !matches!(ep.output_len, 7 | 20 | 32 | 64)
        {
            continue;
        }
        if !seen.insert((ep.product_id, ep.container_id.clone(), ep.input_len)) {
            continue;
        }
        let Some(handle) = open_hid(
            &ep.device_path,
            GENERIC_READ_ACCESS | GENERIC_WRITE_ACCESS,
            FILE_FLAG_OVERLAPPED.0,
        ) else {
            continue;
        };

        let mut found_direct = false;
        for &dev_idx in &[0xFFu8, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06] {
            if dev_idx != 0xFF && found_direct {
                break;
            }
            let get_feat = |feat: u16| -> Option<u8> {
                let req = pad_to_len(&hidpp_build_get_feature_index(dev_idx, feat), ep.output_len as usize);
                let resp = hid_write_and_read(handle.0, &req, ep.input_len as usize, 180)?;
                hidpp_parse_feature_index(&resp)
            };

            let mut reading: Option<BatteryReading> = None;
            if let Some(f4) = get_feat(HIDPP_FEATURE_UNIFIED_BATTERY) {
                let req = pad_to_len(&hidpp_build_feature_call(dev_idx, f4, 0x01, 0, 0, 0), ep.output_len as usize);
                if let Some(resp) = hid_write_and_read(handle.0, &req, ep.input_len as usize, 220) {
                    reading = hidpp_parse_unified_battery(&resp);
                }
            }
            if reading.is_none() {
                if let Some(f0) = get_feat(HIDPP_FEATURE_BATTERY_STATUS) {
                    let req = pad_to_len(&hidpp_build_feature_call(dev_idx, f0, 0x00, 0, 0, 0), ep.output_len as usize);
                    if let Some(resp) = hid_write_and_read(handle.0, &req, ep.input_len as usize, 220) {
                        reading = hidpp_parse_battery_status(&resp);
                    }
                }
            }
            if reading.is_none() {
                if let Some(f1) = get_feat(HIDPP_FEATURE_BATTERY_VOLTAGE) {
                    let req = pad_to_len(&hidpp_build_feature_call(dev_idx, f1, 0x00, 0, 0, 0), ep.output_len as usize);
                    if let Some(resp) = hid_write_and_read(handle.0, &req, ep.input_len as usize, 220) {
                        reading = hidpp_parse_battery_voltage(&resp);
                    }
                }
            }

            let Some(bat) = reading else { continue };
            if dev_idx == 0xFF {
                found_direct = true;
            }

            let mut name_opt: Option<String> = None;
            if let Some(nf) = get_feat(HIDPP_FEATURE_DEVICE_NAME) {
                let req = pad_to_len(&hidpp_build_feature_call(dev_idx, nf, 0x00, 0, 0, 0), ep.output_len as usize);
                if let Some(lr) = hid_write_and_read(handle.0, &req, ep.input_len as usize, 180) {
                    if lr.len() >= 5 && !hidpp_is_error(&lr) {
                        let total = lr[4] as usize;
                        if (1..=64).contains(&total) {
                            let mut built = String::new();
                            let mut off = 0usize;
                            while off < total {
                                let creq = pad_to_len(
                                    &hidpp_build_feature_call(dev_idx, nf, 0x01, off as u8, 0, 0),
                                    ep.output_len as usize,
                                );
                                let Some(cresp) = hid_write_and_read(handle.0, &creq, ep.input_len as usize, 180) else {
                                    break;
                                };
                                let Some(chunk) = hidpp_parse_name_chunk(&cresp, off, total) else {
                                    break;
                                };
                                if chunk.is_empty() {
                                    break;
                                }
                                built.push_str(&chunk);
                                off += cresp.len().saturating_sub(4).max(1);
                            }
                            let trimmed = built.trim().to_string();
                            if !trimmed.is_empty() {
                                name_opt = Some(trimmed);
                            }
                        }
                    }
                }
            }

            let name = name_opt
                .or_else(|| ep.product_name.clone())
                .unwrap_or_else(|| format!("Logitech Wireless ({:04X})", ep.product_id));
            let kind = classify_device(&name, Some(ep.vendor_id), Some(ep.product_id), None, None, None, None);
            out.push(RawPeripheralCandidate {
                id: format!("{}:slot{dev_idx:02X}", endpoint_key(ep)),
                container_id: ep.container_id.clone(),
                bt_address: None,
                vendor_id: Some(ep.vendor_id),
                product_id: Some(ep.product_id),
                serial: ep.serial.clone(),
                native_name: name,
                kind,
                transport: TransportKind::Dongle24GHz,
                battery_pct: Some(bat.percent),
                charging: bat.charging,
                voltage_mv: bat.voltage_mv,
                connected: true,
                paired: true,
                dual_mode: false,
                can_toggle: false,
                is_audio: matches!(kind, DeviceKind::Headset | DeviceKind::Earbuds),
                provider: "Logitech HID++".to_string(),
                priority: 52,
            });
        }
    }
}

fn probe_razer(endpoints: &[HidEndpoint], out: &mut Vec<RawPeripheralCandidate>) {
    let mut seen: HashSet<(u16, Option<String>)> = HashSet::new();
    for ep in endpoints {
        if ep.vendor_id != VID_RAZER || (ep.feature_len as usize) < RAZER_REPORT_LEN {
            continue;
        }
        if !seen.insert((ep.product_id, ep.container_id.clone())) {
            continue;
        }
        let Some(handle) = open_hid(
            &ep.device_path,
            GENERIC_READ_ACCESS | GENERIC_WRITE_ACCESS,
            FILE_FLAG_OVERLAPPED.0,
        ) else {
            continue;
        };

        let known = razer_known_device(ep.product_id);
        let tx_id = known.map(|k| k.1).unwrap_or(0x1F);
        let req = razer_build_feature_report(tx_id, RAZER_CMD_CLASS_POWER, RAZER_CMD_GET_BATTERY);
        if !unsafe { HidD_SetFeature(handle.0, req.as_ptr() as *const c_void, req.len() as u32) } {
            continue;
        }
        std::thread::sleep(Duration::from_millis(25));
        let mut resp = [0u8; RAZER_REPORT_LEN];
        if !unsafe { HidD_GetFeature(handle.0, resp.as_mut_ptr() as *mut c_void, resp.len() as u32) } {
            continue;
        }
        let Some(pct) = razer_parse_battery(&resp) else {
            continue;
        };

        let mut charging = ChargingKind::Discharging;
        let chg_req = razer_build_feature_report(tx_id, RAZER_CMD_CLASS_POWER, RAZER_CMD_GET_CHARGING);
        if unsafe { HidD_SetFeature(handle.0, chg_req.as_ptr() as *const c_void, chg_req.len() as u32) } {
            std::thread::sleep(Duration::from_millis(20));
            let mut chg_resp = [0u8; RAZER_REPORT_LEN];
            if unsafe { HidD_GetFeature(handle.0, chg_resp.as_mut_ptr() as *mut c_void, chg_resp.len() as u32) } {
                let parsed = razer_parse_charging(&chg_resp);
                if parsed != ChargingKind::Unknown {
                    charging = parsed;
                }
            }
        }

        let name = known
            .map(|k| k.0.to_string())
            .or_else(|| ep.product_name.clone())
            .unwrap_or_else(|| format!("Razer Wireless ({:04X})", ep.product_id));
        let kind = known
            .map(|k| k.2)
            .filter(|&k| k != DeviceKind::Generic)
            .unwrap_or_else(|| classify_device(&name, Some(ep.vendor_id), Some(ep.product_id), None, None, None, None));

        out.push(RawPeripheralCandidate {
            id: endpoint_key(ep),
            container_id: ep.container_id.clone(),
            bt_address: None,
            vendor_id: Some(ep.vendor_id),
            product_id: Some(ep.product_id),
            serial: ep.serial.clone(),
            native_name: name,
            kind,
            transport: TransportKind::Dongle24GHz,
            battery_pct: Some(pct),
            charging,
            voltage_mv: None,
            connected: true,
            paired: true,
            dual_mode: false,
            can_toggle: false,
            is_audio: matches!(kind, DeviceKind::Headset | DeviceKind::Earbuds),
            provider: "Razer HID".to_string(),
            priority: 52,
        });
    }
}

fn push_vendor_candidate(
    ep: &HidEndpoint,
    bat: BatteryReading,
    name: String,
    provider: &str,
    out: &mut Vec<RawPeripheralCandidate>,
) {
    let kind = classify_device(
        &name,
        Some(ep.vendor_id),
        Some(ep.product_id),
        Some(ep.usage_page),
        Some(ep.usage),
        None,
        None,
    );
    out.push(RawPeripheralCandidate {
        id: endpoint_key(ep),
        container_id: ep.container_id.clone(),
        bt_address: None,
        vendor_id: Some(ep.vendor_id),
        product_id: Some(ep.product_id),
        serial: ep.serial.clone(),
        native_name: name,
        kind,
        transport: TransportKind::Dongle24GHz,
        battery_pct: Some(bat.percent),
        charging: bat.charging,
        voltage_mv: bat.voltage_mv,
        connected: true,
        paired: true,
        dual_mode: false,
        can_toggle: false,
        is_audio: matches!(kind, DeviceKind::Headset | DeviceKind::Earbuds),
        provider: provider.to_string(),
        priority: 50,
    });
}

fn probe_vendor_queries(endpoints: &[HidEndpoint], out: &mut Vec<RawPeripheralCandidate>) {
    let mut seen_ss = HashSet::new();
    let mut seen_cor = HashSet::new();
    let mut seen_hx = HashSet::new();
    let mut seen_asus = HashSet::new();
    let mut seen_compx = HashSet::new();
    let mut seen_qmk = HashSet::new();

    for ep in endpoints {
        // SteelSeries
        if ep.vendor_id == VID_STEELSERIES
            && ep.usage_page >= 0xFF00
            && ep.output_len > 0
            && ep.input_len > 0
            && seen_ss.insert((ep.product_id, ep.container_id.clone()))
        {
            if let Some(h) = open_hid(&ep.device_path, GENERIC_READ_ACCESS | GENERIC_WRITE_ACCESS, FILE_FLAG_OVERLAPPED.0) {
                let probes: [&[u8]; 3] = [&[0x00, 0xB0], &[0x00, 0xD2], &[0x06, 0x18]];
                for p in probes {
                    let req = pad_to_len(p, ep.output_len as usize);
                    if let Some(resp) = hid_write_and_read(h.0, &req, ep.input_len as usize, 200) {
                        if let Some(bat) = steelseries_parse_response(&resp) {
                            let name = ep.product_name.clone().unwrap_or_else(|| format!("SteelSeries Wireless ({:04X})", ep.product_id));
                            push_vendor_candidate(ep, bat, name, "SteelSeries HID", out);
                            break;
                        }
                    }
                }
            }
        }
        // Corsair Slipstream
        else if ep.vendor_id == VID_CORSAIR
            && ep.usage_page >= 0xFF00
            && ep.output_len >= 64
            && ep.input_len >= 64
            && seen_cor.insert((ep.product_id, ep.container_id.clone()))
        {
            if let Some(h) = open_hid(&ep.device_path, GENERIC_READ_ACCESS | GENERIC_WRITE_ACCESS, FILE_FLAG_OVERLAPPED.0) {
                let req = pad_to_len(&[0x00, 0x08, 0x02, 0x0F], ep.output_len as usize);
                if let Some(resp) = hid_write_and_read(h.0, &req, ep.input_len as usize, 200) {
                    if let Some(bat) = corsair_parse_response(&resp) {
                        let name = ep.product_name.clone().unwrap_or_else(|| format!("Corsair Slipstream ({:04X})", ep.product_id));
                        push_vendor_candidate(ep, bat, name, "Corsair Slipstream", out);
                    }
                }
            }
        }
        // HyperX
        else if (ep.vendor_id == VID_HYPERX || ep.vendor_id == VID_HP_HYPERX)
            && ep.usage_page >= 0xFF00
            && ep.output_len >= 20
            && ep.input_len >= 8
            && seen_hx.insert((ep.vendor_id, ep.product_id, ep.container_id.clone()))
        {
            if let Some(h) = open_hid(&ep.device_path, GENERIC_READ_ACCESS | GENERIC_WRITE_ACCESS, FILE_FLAG_OVERLAPPED.0) {
                let probes: [&[u8]; 2] = [&[0x06, 0xFF, 0xBB, 0x02], &[0x21, 0xFF, 0x05]];
                for p in probes {
                    let req = pad_to_len(p, ep.output_len as usize);
                    if let Some(resp) = hid_write_and_read(h.0, &req, ep.input_len as usize, 200) {
                        if let Some(bat) = hyperx_parse_response(&resp) {
                            let name = ep.product_name.clone().unwrap_or_else(|| format!("HyperX Wireless ({:04X})", ep.product_id));
                            push_vendor_candidate(ep, bat, name, "HyperX HID", out);
                            break;
                        }
                    }
                }
            }
        }
        // ASUS ROG
        else if ep.vendor_id == VID_ASUS
            && ep.usage_page >= 0xFF00
            && ep.output_len >= 64
            && ep.input_len >= 64
            && seen_asus.insert((ep.product_id, ep.container_id.clone()))
        {
            if let Some(h) = open_hid(&ep.device_path, GENERIC_READ_ACCESS | GENERIC_WRITE_ACCESS, FILE_FLAG_OVERLAPPED.0) {
                let req = pad_to_len(&[0x00, 0x12, 0x07], ep.output_len as usize);
                if let Some(resp) = hid_write_and_read(h.0, &req, ep.input_len as usize, 200) {
                    if let Some(bat) = asus_rog_parse_response(&resp) {
                        let name = ep.product_name.clone().unwrap_or_else(|| format!("ASUS ROG Wireless ({:04X})", ep.product_id));
                        push_vendor_candidate(ep, bat, name, "ASUS ROG HID", out);
                    }
                }
            }
        }
        // CompX / Nordic / Telink (AULA, VGN, VXE, ATK...)
        else if (ep.vendor_id == VID_COMPX || ep.vendor_id == VID_TELINK)
            && ep.usage_page >= 0xFF00
            && ep.output_len >= 17
            && ep.input_len >= 17
            && seen_compx.insert((ep.vendor_id, ep.product_id, ep.container_id.clone()))
        {
            if let Some(h) = open_hid(&ep.device_path, GENERIC_READ_ACCESS | GENERIC_WRITE_ACCESS, FILE_FLAG_OVERLAPPED.0) {
                let req = pad_to_len(&compx_nordic_build_query(), ep.output_len as usize);
                if let Some(resp) = hid_write_and_read(h.0, &req, ep.input_len as usize, 200) {
                    if let Some(bat) = compx_nordic_parse_response(&resp) {
                        let name = ep.product_name.clone().unwrap_or_else(|| {
                            format!("2.4G Wireless Mouse ({:04X}:{:04X})", ep.vendor_id, ep.product_id)
                        });
                        push_vendor_candidate(ep, bat, name, "CompX / Nordic HID", out);
                    }
                }
            }
        }
        // Keychron / QMK Raw HID (0xA4)
        else if (ep.vendor_id == VID_KEYCHRON
            || (ep.usage_page == QMK_RAW_USAGE_PAGE && ep.usage == QMK_RAW_USAGE))
            && ep.output_len >= 32
            && ep.input_len >= 32
            && seen_qmk.insert((ep.vendor_id, ep.product_id, ep.container_id.clone()))
        {
            if let Some(h) = open_hid(&ep.device_path, GENERIC_READ_ACCESS | GENERIC_WRITE_ACCESS, FILE_FLAG_OVERLAPPED.0) {
                let req = pad_to_len(&[0x00, 0xA4], ep.output_len as usize);
                if let Some(resp) = hid_write_and_read(h.0, &req, ep.input_len as usize, 200) {
                    let parsed = qmk_parse_battery_response(&resp);
                    let name = ep.product_name.clone().unwrap_or_else(|| {
                        format!("Keychron / QMK ({:04X}:{:04X})", ep.vendor_id, ep.product_id)
                    });
                    out.push(RawPeripheralCandidate {
                        id: endpoint_key(ep),
                        container_id: ep.container_id.clone(),
                        bt_address: None,
                        vendor_id: Some(ep.vendor_id),
                        product_id: Some(ep.product_id),
                        serial: ep.serial.clone(),
                        native_name: name,
                        kind: DeviceKind::Keyboard,
                        transport: TransportKind::Dongle24GHz,
                        battery_pct: parsed.map(|p| p.percent),
                        charging: parsed.map(|p| p.charging).unwrap_or(ChargingKind::Unknown),
                        voltage_mv: parsed.and_then(|p| p.voltage_mv),
                        connected: true,
                        paired: true,
                        dual_mode: false,
                        can_toggle: false,
                        is_audio: false,
                        provider: if parsed.is_some() {
                            "Keychron / QMK HID".to_string()
                        } else {
                            "2.4GHz USB HID".to_string()
                        },
                        priority: 50,
                    });
                }
            }
        }
    }
}

fn ensure_xenta_listener(key: String, device_path: String) {
    let should_spawn = {
        let Ok(mut store) = passive_store().lock() else {
            return;
        };
        store.active_keys.insert(key.clone())
    };
    if !should_spawn {
        return;
    }
    std::thread::spawn(move || {
        let Some(handle) = open_hid(&device_path, GENERIC_READ_ACCESS, FILE_FLAG_OVERLAPPED.0) else {
            if let Ok(mut s) = passive_store().lock() {
                s.active_keys.remove(&key);
            }
            return;
        };
        let mut misses = 0u32;
        loop {
            match hid_read_overlapped(handle.0, 5, 2500) {
                Some(report) => {
                    misses = 0;
                    if let Some(parsed) = xenta_beken_parse_passive_frame(&report) {
                        let wake = {
                            if let Ok(mut store) = passive_store().lock() {
                                let changed = store
                                    .readings
                                    .get(&key)
                                    .map(|(prev, _)| prev.percent != parsed.percent || prev.charging != parsed.charging)
                                    .unwrap_or(true);
                                store.readings.insert(key.clone(), (parsed, Instant::now()));
                                if changed { store.wake_tx.clone() } else { None }
                            } else {
                                None
                            }
                        };
                        if let Some(tx) = wake {
                            let _ = tx.send(());
                        }
                    }
                }
                None => {
                    // Check if device handle died or just timed out waiting for packet.
                    misses += 1;
                    if misses >= 24 && open_hid(&device_path, 0, 0).is_none() {
                        break;
                    }
                }
            }
        }
        if let Ok(mut s) = passive_store().lock() {
            s.active_keys.remove(&key);
        }
    });
}

fn probe_xenta_beken_passive(endpoints: &[HidEndpoint], out: &mut Vec<RawPeripheralCandidate>) {
    let mut seen: HashSet<(u16, u16, Option<String>)> = HashSet::new();
    for ep in endpoints {
        if ep.vendor_id != VID_XENTA_BEKEN
            || ep.usage_page != XENTA_BEKEN_PASSIVE_USAGE_PAGE
            || ep.input_len != 5
        {
            continue;
        }
        if !seen.insert((ep.vendor_id, ep.product_id, ep.container_id.clone())) {
            continue;
        }

        let key = endpoint_key(ep);
        ensure_xenta_listener(key.clone(), ep.device_path.clone());

        let has_cached = passive_store()
            .lock()
            .ok()
            .map(|s| s.readings.contains_key(&key))
            .unwrap_or(false);

        if !has_cached {
            // Read-only status query on sibling 0x000B feature collection prompts the dongle to flush battery packet.
            if let Some(feat_sib) = endpoints.iter().find(|s| {
                s.vendor_id == ep.vendor_id
                    && s.product_id == ep.product_id
                    && s.container_id == ep.container_id
                    && s.usage_page == 0x000B
                    && s.feature_len >= 16
            }) {
                if let Some(fh) = open_hid(&feat_sib.device_path, GENERIC_READ_ACCESS | GENERIC_WRITE_ACCESS, FILE_FLAG_OVERLAPPED.0) {
                    let mut buf = vec![0u8; feat_sib.feature_len as usize];
                    buf[0] = 0x04;
                    let _ = unsafe { HidD_GetFeature(fh.0, buf.as_mut_ptr() as *mut c_void, buf.len() as u32) };
                }
            }
            for _ in 0..5 {
                let got = passive_store()
                    .lock()
                    .ok()
                    .map(|s| s.readings.contains_key(&key))
                    .unwrap_or(false);
                if got {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }

        let cached = passive_store().lock().ok().and_then(|s| {
            s.readings
                .get(&key)
                .filter(|(_, ts)| ts.elapsed() <= Duration::from_secs(7200))
                .map(|(r, _)| *r)
        });

        let has_mouse = endpoints.iter().any(|s| {
            s.vendor_id == ep.vendor_id
                && s.product_id == ep.product_id
                && s.container_id == ep.container_id
                && s.usage_page == 0x0001
                && s.usage == 0x0002
        });
        let has_kb = endpoints.iter().any(|s| {
            s.vendor_id == ep.vendor_id
                && s.product_id == ep.product_id
                && s.container_id == ep.container_id
                && s.usage_page == 0x0001
                && s.usage == 0x0006
        });
        let kind = if has_mouse {
            DeviceKind::Mouse
        } else if has_kb {
            DeviceKind::Keyboard
        } else {
            classify_device(
                ep.product_name.as_deref().unwrap_or(""),
                Some(ep.vendor_id),
                Some(ep.product_id),
                Some(ep.usage_page),
                Some(ep.usage),
                None,
                None,
            )
        };

        let raw_name = ep.product_name.as_deref().unwrap_or("").trim();
        let raw_mfr = ep.manufacturer.as_deref().unwrap_or("").trim();
        let mfr_brand = (!is_generic_chip_manufacturer(raw_mfr)).then_some(raw_mfr);
        let name = if is_generic_usb_name(raw_name) {
            match mfr_brand {
                Some(b) => format!("{b} {}", format_generic_fallback(kind)),
                None => format_generic_fallback(kind).to_string(),
            }
        } else if let Some(b) = mfr_brand {
            if raw_name.to_lowercase().contains(&b.to_lowercase()) {
                raw_name.to_string()
            } else {
                format!("{b} {raw_name}")
            }
        } else {
            raw_name.to_string()
        };

        out.push(RawPeripheralCandidate {
            id: key,
            container_id: ep.container_id.clone(),
            bt_address: None,
            vendor_id: Some(ep.vendor_id),
            product_id: Some(ep.product_id),
            serial: ep.serial.clone(),
            native_name: name,
            kind,
            transport: TransportKind::Dongle24GHz,
            battery_pct: cached.map(|c| c.percent),
            charging: cached.map(|c| c.charging).unwrap_or(ChargingKind::Unknown),
            voltage_mv: None,
            connected: true,
            paired: true,
            dual_mode: false,
            can_toggle: false,
            is_audio: false,
            provider: "2.4GHz Passive HID".to_string(),
            priority: 50,
        });
    }
}

fn read_generic_hid_battery(device_path: &str, feature_len: u16) -> Option<u8> {
    if feature_len == 0 || feature_len > 256 {
        return None;
    }
    let handle = open_hid(device_path, GENERIC_READ_ACCESS, FILE_FLAG_OVERLAPPED.0)?;
    let mut preparsed = PHIDP_PREPARSED_DATA::default();
    if !unsafe { HidD_GetPreparsedData(handle.0, &mut preparsed) } || preparsed.0 == 0 {
        return None;
    }
    let mut result = None;
    let mut caps = HIDP_CAPS::default();
    if unsafe { HidP_GetCaps(preparsed, &mut caps) } == HIDP_STATUS_SUCCESS
        && caps.NumberFeatureValueCaps > 0
    {
        let mut count = caps.NumberFeatureValueCaps;
        let mut vcaps = vec![HIDP_VALUE_CAPS::default(); count as usize];
        if unsafe { HidP_GetValueCaps(HidP_Feature, vcaps.as_mut_ptr(), &mut count, preparsed) }
            == HIDP_STATUS_SUCCESS
        {
            for vc in vcaps.iter().take(count as usize) {
                let (umin, umax) = unsafe {
                    if vc.IsRange {
                        (vc.Anonymous.Range.UsageMin, vc.Anonymous.Range.UsageMax)
                    } else {
                        (vc.Anonymous.NotRange.Usage, vc.Anonymous.NotRange.Usage)
                    }
                };
                let is_bat_strength = vc.UsagePage == 0x0006 && umin <= 0x0020 && umax >= 0x0020;
                let is_pct_remain = vc.UsagePage == 0x0085 && umin <= 0x0066 && umax >= 0x0066;
                if !is_bat_strength && !is_pct_remain {
                    continue;
                }
                let mut report = vec![0u8; feature_len as usize];
                report[0] = vc.ReportID;
                if unsafe { HidD_GetFeature(handle.0, report.as_mut_ptr() as *mut c_void, feature_len as u32) } {
                    let target_usage = if is_bat_strength { 0x0020 } else { 0x0066 };
                    let mut val = 0u32;
                    if unsafe {
                        HidP_GetUsageValue(
                            HidP_Feature,
                            vc.UsagePage,
                            Some(vc.LinkCollection),
                            target_usage,
                            &mut val,
                            preparsed,
                            &report,
                        )
                    } == HIDP_STATUS_SUCCESS
                    {
                        let lmin = vc.LogicalMin as f64;
                        let lmax = if vc.LogicalMax > vc.LogicalMin {
                            vc.LogicalMax as f64
                        } else {
                            100.0
                        };
                        let pct = ((val as f64 - lmin) * 100.0 / (lmax - lmin).max(1.0)).round() as i32;
                        result = Some(pct.clamp(0, 100) as u8);
                        break;
                    }
                }
            }
        }
    }
    let _ = unsafe { HidD_FreePreparsedData(preparsed) };
    result
}

fn probe_generic_hid_battery(endpoints: &[HidEndpoint], out: &mut Vec<RawPeripheralCandidate>) {
    for ep in endpoints {
        if ep.feature_len == 0 || matches!(ep.usage_page, 0x01 | 0x0C) {
            continue;
        }
        if ep.container_id.is_some()
            && out.iter().any(|r| r.container_id == ep.container_id)
        {
            continue;
        }
        let Some(pct) = read_generic_hid_battery(&ep.device_path, ep.feature_len) else {
            continue;
        };
        let name = ep.product_name.clone().unwrap_or_else(|| {
            format!("HID Wireless Device ({:04X}:{:04X})", ep.vendor_id, ep.product_id)
        });
        let bat = BatteryReading {
            percent: pct,
            charging: ChargingKind::Unknown,
            voltage_mv: None,
        };
        push_vendor_candidate(ep, bat, name, "Generic HID Battery", out);
    }
}

fn scan_gamepads(endpoints: &[HidEndpoint], out: &mut Vec<RawPeripheralCandidate>) {
    // 1. Windows.Gaming.Input (ported from PeripheralHub gamepad.rs)
    let mut wgi_found = false;
    match Gamepad::Gamepads() {
        Ok(gamepads) => {
            for i in 0..gamepads.Size().unwrap_or(0) {
                let Ok(gp) = gamepads.GetAt(i) else { continue };
                let mut percent = None;
                let mut charging = ChargingKind::Unknown;

                if let Ok(report) = gp.TryGetBatteryReport() {
                    if let (Ok(full_ref), Ok(rem_ref)) = (
                        report.FullChargeCapacityInMilliwattHours(),
                        report.RemainingCapacityInMilliwattHours(),
                    ) {
                        let full = full_ref.Value().unwrap_or(0);
                        let rem = rem_ref.Value().unwrap_or(0);
                        if full > 0 {
                            let pct = ((rem as f64 * 100.0 / full as f64).round() as i32).clamp(0, 100) as u8;
                            percent = Some(pct);
                            charging = match report.Status().ok() {
                                Some(BatteryStatus::Charging) => ChargingKind::Charging,
                                Some(BatteryStatus::Discharging) => ChargingKind::Discharging,
                                Some(BatteryStatus::Idle) => {
                                    if pct >= 99 { ChargingKind::Full } else { ChargingKind::Discharging }
                                }
                                _ => ChargingKind::Unknown,
                            };
                        }
                    }
                }

                wgi_found = true;
                out.push(RawPeripheralCandidate {
                    id: format!("gamepad:wgi:{i}"),
                    container_id: None,
                    bt_address: None,
                    vendor_id: None,
                    product_id: None,
                    serial: None,
                    native_name: format!("Xbox Wireless Controller #{}", i + 1),
                    kind: DeviceKind::Gamepad,
                    transport: TransportKind::XboxWireless,
                    battery_pct: percent,
                    charging,
                    voltage_mv: None,
                    connected: true,
                    paired: true,
                    dual_mode: false,
                    can_toggle: false,
                    is_audio: false,
                    provider: "Windows.Gaming.Input".to_string(),
                    priority: 41,
                });
            }
        }
        Err(e) => {
            diagnostics().log("Gamepad Telemetry", format!("WGI Gamepad query skipped: {e}"));
        }
    }

    // 2. XInput fallback (Xbox Wireless / USB)
    if !wgi_found {
        for user in 0..4u32 {
        let mut bi = XINPUT_BATTERY_INFORMATION::default();
        if unsafe { XInputGetBatteryInformation(user, BATTERY_DEVTYPE_GAMEPAD, &mut bi) } == 0
            && bi.BatteryType != BATTERY_TYPE_DISCONNECTED
        {
            let wired = bi.BatteryType == BATTERY_TYPE_WIRED;
            let pct = if wired {
                100
            } else if bi.BatteryLevel == BATTERY_LEVEL_FULL {
                100
            } else if bi.BatteryLevel == BATTERY_LEVEL_MEDIUM {
                65
            } else if bi.BatteryLevel == BATTERY_LEVEL_LOW {
                25
            } else {
                5
            };
            out.push(RawPeripheralCandidate {
                id: format!("gamepad:xinput:{user}"),
                container_id: None,
                bt_address: None,
                vendor_id: None,
                product_id: None,
                serial: None,
                native_name: format!("Xbox Controller (Player {})", user + 1),
                kind: DeviceKind::Gamepad,
                transport: if wired {
                    TransportKind::Wired
                } else {
                    TransportKind::XboxWireless
                },
                battery_pct: Some(pct),
                charging: if wired {
                    ChargingKind::Charging
                } else {
                    ChargingKind::Discharging
                },
                voltage_mv: None,
                connected: true,
                paired: true,
                dual_mode: false,
                can_toggle: false,
                is_audio: false,
                provider: "XInput".to_string(),
                priority: 40,
            });
        }
    }
    }

    // 3. Sony DualSense / DualShock 4 / Nintendo Switch Pro over HID
    let mut seen = HashSet::new();
    for ep in endpoints {
        let is_sony = ep.vendor_id == VID_SONY
            && matches!(ep.product_id, PID_DUALSENSE | PID_DUALSENSE_EDGE | PID_DS4_V1 | PID_DS4_V2);
        let is_nintendo = ep.vendor_id == VID_NINTENDO && ep.product_id == PID_SWITCH_PRO;
        if (!is_sony && !is_nintendo) || ep.input_len == 0 {
            continue;
        }
        if !seen.insert((ep.vendor_id, ep.product_id, ep.container_id.clone())) {
            continue;
        }
        let Some(h) = open_hid(&ep.device_path, GENERIC_READ_ACCESS, FILE_FLAG_OVERLAPPED.0) else {
            continue;
        };
        let Some(report) = hid_read_overlapped(h.0, ep.input_len as usize, 220) else {
            continue;
        };
        let parsed = if is_nintendo {
            parse_switch_pro_report(&report)
        } else if matches!(ep.product_id, PID_DUALSENSE | PID_DUALSENSE_EDGE) {
            parse_dualsense_report(&report)
        } else {
            parse_dualshock4_report(&report)
        };
        let Some(bat) = parsed else { continue };
        let default_name = if is_nintendo {
            "Nintendo Switch Pro Controller"
        } else if matches!(ep.product_id, PID_DUALSENSE | PID_DUALSENSE_EDGE) {
            "Sony DualSense Controller"
        } else {
            "Sony DualShock 4 Controller"
        };
        let transport = if matches!(report[0], 0x31 | 0x11) {
            TransportKind::BluetoothClassic
        } else {
            TransportKind::Wired
        };
        out.push(RawPeripheralCandidate {
            id: format!("gamepad:{:04X}:{:04X}:{}", ep.vendor_id, ep.product_id, ep.serial.as_deref().or(ep.container_id.as_deref()).unwrap_or("0")),
            container_id: ep.container_id.clone(),
            bt_address: None,
            vendor_id: Some(ep.vendor_id),
            product_id: Some(ep.product_id),
            serial: ep.serial.clone(),
            native_name: ep.product_name.clone().unwrap_or_else(|| default_name.to_string()),
            kind: DeviceKind::Gamepad,
            transport,
            battery_pct: Some(bat.percent),
            charging: bat.charging,
            voltage_mv: None,
            connected: true,
            paired: true,
            dual_mode: false,
            can_toggle: false,
            is_audio: false,
            provider: "Gamepad HID".to_string(),
            priority: 42,
        });
    }
}

// ============================================================================
// 5. 1-Click Bluetooth Connect / Disconnect
// ============================================================================

fn try_audio_playback_connect(device_name: &str) -> bool {
    ensure_winrt();
    let Ok(sel) = AudioPlaybackConnection::GetDeviceSelector() else {
        return false;
    };
    let Ok(list) = DeviceInformation::FindAllAsyncAqsFilter(&sel).and_then(|op| op.get()) else {
        return false;
    };
    let target_low = device_name.to_lowercase();
    for info in list {
        let Ok(name_h) = info.Name() else { continue };
        let name_low = name_h.to_string().to_lowercase();
        if !name_low.contains(&target_low) && !target_low.contains(&name_low) {
            continue;
        }
        let Ok(id) = info.Id() else { continue };
        let Ok(conn) = AudioPlaybackConnection::TryCreateFromId(&id) else {
            continue;
        };
        let started = conn.StartAsync().and_then(|op| op.get()).is_ok();
        if !started {
            let _ = conn.Close();
            continue;
        }
        let opened = conn
            .OpenAsync()
            .and_then(|op| op.get())
            .ok()
            .and_then(|res| res.Status().ok())
            == Some(AudioPlaybackConnectionOpenResultStatus::Success);
        let _ = conn.Close();
        if opened {
            return true;
        }
    }
    false
}

fn toggle_win32_bt_services(bt_addr: u64, is_audio: bool, connect: bool) -> bool {
    let find_params = BLUETOOTH_FIND_RADIO_PARAMS {
        dwSize: std::mem::size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32,
    };
    let mut h_radio = HANDLE::default();
    let Ok(h_find) = (unsafe { BluetoothFindFirstRadio(&find_params, &mut h_radio) }) else {
        return false;
    };

    let mut succeeded = false;
    loop {
        if !h_radio.is_invalid() && !h_radio.0.is_null() {
            let _rg = OwnedHandle(h_radio);
            let mut dev_info = BLUETOOTH_DEVICE_INFO {
                dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
                ..Default::default()
            };
            dev_info.Address.Anonymous.ullLong = bt_addr;
            if unsafe { BluetoothGetDeviceInfo(Some(h_radio), &mut dev_info) } == 0 {
                let services: &[GUID] = if is_audio {
                    &[UUID_AUDIO_SINK, UUID_HANDSFREE, UUID_HEADSET]
                } else {
                    &[UUID_HID_SERVICE]
                };
                let flag = if connect {
                    BLUETOOTH_SERVICE_ENABLE
                } else {
                    BLUETOOTH_SERVICE_DISABLE
                };
                for &svc in services {
                    if connect {
                        // Windows 11 quirk: disable stale profile first before enabling.
                        unsafe {
                            let _ = BluetoothSetServiceState(
                                Some(h_radio),
                                &dev_info,
                                &svc,
                                BLUETOOTH_SERVICE_DISABLE,
                            );
                        }
                    }
                    let rc = unsafe {
                        BluetoothSetServiceState(Some(h_radio), &dev_info, &svc, flag)
                    };
                    if rc == 0 {
                        succeeded = true;
                    }
                }
                if succeeded {
                    break;
                }
            }
        }
        h_radio = HANDLE::default();
        if unsafe { BluetoothFindNextRadio(h_find, &mut h_radio) }.is_err() {
            break;
        }
    }
    unsafe {
        let _ = BluetoothFindRadioClose(h_find);
    }
    succeeded
}

pub fn toggle_bluetooth_device(address: &str, name: &str, is_audio: bool, connect: bool) -> Result<String, String> {
    let Some(bt_addr) = parse_bt_address(address) else {
        return Err(format!("Không tìm thấy địa chỉ Bluetooth cho {name}"));
    };
    if is_audio && connect && try_audio_playback_connect(name) {
        return Ok(format!("Đã kết nối {name}"));
    }
    if toggle_win32_bt_services(bt_addr, is_audio, connect) {
        return Ok(if connect {
            format!("Đã kết nối {name}")
        } else {
            format!("Đã ngắt kết nối {name}")
        });
    }
    Err(format!(
        "Thiết bị {name} không phản hồi. Hãy thử mở cài đặt Bluetooth Windows."
    ))
}

// ============================================================================
// 6. Unified Scan & Background Worker
// ============================================================================

pub fn apply_peripheral_overrides(
    devices: &mut [crate::ipc::PeripheralDeviceInfo],
    overrides: &HashMap<String, crate::config::PeripheralOverride>,
) {
    if overrides.is_empty() {
        return;
    }
    for dev in devices.iter_mut() {
        let ov = overrides.get(&dev.id).or_else(|| {
            dev.bt_address
                .as_deref()
                .and_then(|addr| overrides.get(&addr.to_ascii_uppercase()).or_else(|| overrides.get(addr)))
        });
        if let Some(o) = ov {
            if !o.icon.trim().is_empty() {
                dev.kind = o.icon.trim().to_ascii_lowercase();
            }
            if !o.name.trim().is_empty() {
                dev.name = o.name.trim().to_string();
                let dk = match dev.kind.as_str() {
                    "mouse" => DeviceKind::Mouse,
                    "keyboard" => DeviceKind::Keyboard,
                    "headset" => DeviceKind::Headset,
                    "earbuds" => DeviceKind::Earbuds,
                    "gamepad" => DeviceKind::Gamepad,
                    "stylus" => DeviceKind::Stylus,
                    "speaker" => DeviceKind::Speaker,
                    "phone" => DeviceKind::Phone,
                    _ => DeviceKind::Generic,
                };
                dev.compact_name =
                    crate::platform::peripheral_protocols::format_compact_dock_name(&dev.name, dk, 10);
            }
        }
    }
}

pub fn apply_overrides_to_cached(
    overrides: &HashMap<String, crate::config::PeripheralOverride>,
) -> PeripheralsSnapshot {
    let mut snap = latest_snapshot();
    apply_peripheral_overrides(&mut snap.devices, overrides);
    if let Ok(mut g) = snapshot_cache().lock() {
        *g = snap.clone();
    }
    snap
}

pub fn scan_peripherals(enable_24ghz: bool, enable_ble_gatt: bool) -> PeripheralsSnapshot {
    let mut candidates = Vec::new();

    let pnp = scan_pnp_battery_index();
    let mut bt_winrt = scan_bluetooth_winrt(&pnp);
    let bt_classic = scan_bluetooth_classic_win32(&pnp);
    let need_ble_gatt = enable_ble_gatt
        && bt_winrt
            .iter()
            .any(|d| d.connected && d.transport == TransportKind::BluetoothLE && d.battery_pct.is_none());

    candidates.append(&mut bt_winrt);
    candidates.extend(bt_classic);

    if need_ble_gatt {
        candidates.extend(scan_ble_gatt_bounded());
    }

    if enable_24ghz {
        let endpoints = enumerate_hid_endpoints();
        probe_logitech_hidpp(&endpoints, &mut candidates);
        probe_razer(&endpoints, &mut candidates);
        probe_vendor_queries(&endpoints, &mut candidates);
        probe_xenta_beken_passive(&endpoints, &mut candidates);
        scan_gamepads(&endpoints, &mut candidates);
        probe_generic_hid_battery(&endpoints, &mut candidates);
    }

    let mut devices = aggregate_peripherals(candidates);
    let repo = history_repo();
    let now_utc = Utc::now();
    let latest_map = repo.get_latest_readings_map().unwrap_or_default();
    let customizations = repo.get_all_customizations().unwrap_or_default();
    let estimator = BatteryEstimatorService;

    for dev in &mut devices {
        if dev.connected {
            if let Some(pct) = dev.battery_pct {
                let chg = ChargingKind::parse_str(&dev.charging_state);
                let mv = dev.voltage_mv.map(|v| v as i32);
                if let Err(e) = repo.record_reading(&dev.id, pct as i32, chg, mv, now_utc) {
                    diagnostics().log("BatteryHistory", format!("record_reading failed for {}: {e}", dev.id));
                }
            }
        }

        if let Some(cust) = customizations.get(&dev.id) {
            dev.last_charged_utc = cust.last_charged_utc.map(|d| d.to_rfc3339());
        }

        if dev.battery_pct.is_none() {
            if let Some(last) = latest_map.get(&dev.id) {
                dev.last_known_battery_pct = Some(last.battery_percent.clamp(0, 100) as u8);
                dev.last_known_reading_utc = Some(last.timestamp_utc.to_rfc3339());
                dev.is_battery_cached = true;
            }
        } else {
            dev.last_known_battery_pct = dev.battery_pct;
            dev.last_known_reading_utc = Some(now_utc.to_rfc3339());
            dev.is_battery_cached = false;
        }

        if dev.connected {
            let history = repo
                .get_history(&dev.id, ChronoDuration::days(7))
                .unwrap_or_default();
            let sessions = repo.get_charge_sessions(&dev.id, 10).unwrap_or_default();
            let est = estimator.estimate(
                &history,
                dev.battery_pct.map(|p| p as i32),
                ChargingKind::parse_str(&dev.charging_state),
                Some(&sessions),
                Some(now_utc),
            );
            dev.estimated_remaining_secs = est.estimated_remaining_secs;
            dev.drain_rate_per_hour = est.drain_rate_per_hour;
            dev.estimate_confidence = est.confidence.as_str().to_string();
            dev.recharge_insight = est.recharge_insight;
        }
    }

    let connected_count = devices.iter().filter(|d| d.connected).count();
    diagnostics().log(
        "Scan",
        format!("Scanned {} devices ({} connected)", devices.len(), connected_count),
    );
    let snap = PeripheralsSnapshot {
        devices,
        connected_count,
        last_scan_time: Local::now().format("%H:%M:%S").to_string(),
    };

    if let Ok(mut g) = snapshot_cache().lock() {
        *g = snap.clone();
    }
    snap
}

pub fn spawn_peripherals_worker(
    cfg: Arc<Mutex<AppConfig>>,
    proxy: EventLoopProxy<AppEvent>,
) -> mpsc::Sender<()> {
    let (tx, rx) = mpsc::channel::<()>();
    if let Ok(mut store) = passive_store().lock() {
        store.wake_tx = Some(tx.clone());
    }

    std::thread::spawn(move || {
        // Let shell windows finish creating before first hardware scan.
        std::thread::sleep(Duration::from_millis(900));
        let mut last_json = String::new();
        let mut alert_eval = AlertEvaluationService::new();

        loop {
            let (en_24g, en_ble, low_alert, overrides) = cfg
                .lock()
                .map(|c| {
                    (
                        c.enable_24ghz_hid_scan,
                        c.enable_ble_gatt_probe,
                        c.peripheral_low_battery_alert,
                        c.peripheral_overrides.clone(),
                    )
                })
                .unwrap_or_else(|_| (true, true, true, HashMap::new()));

            let mut snap = scan_peripherals(en_24g, en_ble);
            apply_peripheral_overrides(&mut snap.devices, &overrides);
            if let Ok(mut g) = snapshot_cache().lock() {
                *g = snap.clone();
            }

            if low_alert {
                let customizations = history_repo().get_all_customizations().unwrap_or_default();
                let alert_devs: Vec<AlertDeviceSnapshot> = snap
                    .devices
                    .iter()
                    .map(|dev| {
                        let cust = customizations.get(&dev.id);
                        AlertDeviceSnapshot {
                            id: dev.id.clone(),
                            name: dev.name.clone(),
                            transport: dev.transport.clone(),
                            kind: match dev.kind.as_str() {
                                "mouse" => DeviceKind::Mouse,
                                "keyboard" => DeviceKind::Keyboard,
                                "headset" => DeviceKind::Headset,
                                "earbuds" => DeviceKind::Earbuds,
                                "gamepad" => DeviceKind::Gamepad,
                                "stylus" => DeviceKind::Stylus,
                                "speaker" => DeviceKind::Speaker,
                                "phone" => DeviceKind::Phone,
                                _ => DeviceKind::Generic,
                            },
                            battery_percent: dev.battery_pct.map(|p| p as i32),
                            charging_state: ChargingKind::parse_str(&dev.charging_state),
                            connected: dev.connected,
                            notifications_enabled: cust.map(|c| c.notifications_enabled).unwrap_or(true),
                            is_hidden: cust.map(|c| c.is_hidden).unwrap_or(false),
                            custom_low_threshold: cust.and_then(|c| c.custom_low_threshold),
                            custom_critical_threshold: cust.and_then(|c| c.custom_critical_threshold),
                            snooze_until_utc: cust.and_then(|c| c.snooze_until_utc),
                        }
                    })
                    .collect();

                let events = alert_eval.evaluate(&alert_devs, &AlertSettings::default(), None);
                for ev in events {
                    let is_crit = ev.severity == AlertSeverity::Critical;
                    let tier = if is_crit { 2 } else { 1 };
                    let alert = PillAlert {
                        id: format!("lowbat_{}_{}", ev.device_id, tier),
                        kind: "notification".to_string(),
                        app_name: "Device Hub".to_string(),
                        title: if is_crit {
                            format!("Pin rất yếu: {} ({}%)", ev.device_name, ev.battery_percent)
                        } else {
                            format!("Pin yếu: {} ({}%)", ev.device_name, ev.battery_percent)
                        },
                        body: format!("Kết nối {} · Hãy cắm sạc sớm", ev.transport.to_uppercase()),
                        otp_code: None,
                        thumb_data_uri: None,
                        file_path: None,
                        timestamp: Local::now().format("%H:%M").to_string(),
                        ttl_secs: 10,
                    };
                    pill_alerts::record_alert(&alert);
                    let _ = proxy.send_event(AppEvent::Backend(BackendEvent::PillAlert { alert }));
                }
            }

            if let Ok(ser) = serde_json::to_string(&snap.devices) {
                if ser != last_json {
                    last_json = ser;
                    let _ = proxy.send_event(AppEvent::Backend(BackendEvent::Peripherals { data: snap }));
                    let bt = network::get_bluetooth_state();
                    let _ = proxy.send_event(AppEvent::Backend(BackendEvent::Bluetooth { data: bt }));
                }
            }

            match rx.recv_timeout(Duration::from_secs(15)) {
                Ok(()) => {
                    // Drain burst of duplicate refresh triggers.
                    while rx.try_recv().is_ok() {}
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
    });

    tx
}

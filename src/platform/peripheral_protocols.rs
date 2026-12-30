use crate::ipc::PeripheralDeviceInfo;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum DeviceKind {
    Generic = 0,
    Mouse = 1,
    Keyboard = 2,
    Headset = 3,
    Earbuds = 4,
    Gamepad = 5,
    Stylus = 6,
    Speaker = 7,
    Phone = 8,
}

impl DeviceKind {
    pub fn as_i32(self) -> i32 {
        self as i32
    }

    pub fn from_i32(val: i32) -> Self {
        match val {
            1 => DeviceKind::Mouse,
            2 => DeviceKind::Keyboard,
            3 => DeviceKind::Headset,
            4 => DeviceKind::Earbuds,
            5 => DeviceKind::Gamepad,
            6 => DeviceKind::Stylus,
            7 => DeviceKind::Speaker,
            8 => DeviceKind::Phone,
            _ => DeviceKind::Generic,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            DeviceKind::Mouse => "mouse",
            DeviceKind::Keyboard => "keyboard",
            DeviceKind::Headset => "headset",
            DeviceKind::Earbuds => "earbuds",
            DeviceKind::Gamepad => "gamepad",
            DeviceKind::Stylus => "stylus",
            DeviceKind::Speaker => "speaker",
            DeviceKind::Phone => "phone",
            DeviceKind::Generic => "generic",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TransportKind {
    Dongle24GHz,
    BluetoothLE,
    BluetoothClassic,
    Wired,
    XboxWireless,
    Unknown,
}

impl TransportKind {
    pub fn as_str(self) -> &'static str {
        match self {
            TransportKind::Dongle24GHz => "2.4ghz",
            TransportKind::BluetoothLE => "ble",
            TransportKind::BluetoothClassic => "bt",
            TransportKind::Wired => "wired",
            TransportKind::XboxWireless => "xbox",
            TransportKind::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[repr(i32)]
pub enum ChargingKind {
    #[default]
    Unknown = 0,
    Discharging = 1,
    Charging = 2,
    Full = 3,
}

impl ChargingKind {
    pub fn as_i32(self) -> i32 {
        self as i32
    }

    pub fn from_i32(val: i32) -> Self {
        match val {
            1 => ChargingKind::Discharging,
            2 => ChargingKind::Charging,
            3 => ChargingKind::Full,
            _ => ChargingKind::Unknown,
        }
    }

    pub fn parse_str(s: &str) -> Self {
        match s {
            "discharging" => ChargingKind::Discharging,
            "charging" => ChargingKind::Charging,
            "full" => ChargingKind::Full,
            _ => ChargingKind::Unknown,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ChargingKind::Unknown => "unknown",
            ChargingKind::Discharging => "discharging",
            ChargingKind::Charging => "charging",
            ChargingKind::Full => "full",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatteryReading {
    pub percent: u8,
    pub charging: ChargingKind,
    pub voltage_mv: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct RawPeripheralCandidate {
    pub id: String,
    pub container_id: Option<String>,
    pub bt_address: Option<u64>,
    pub vendor_id: Option<u16>,
    pub product_id: Option<u16>,
    pub serial: Option<String>,
    pub native_name: String,
    pub kind: DeviceKind,
    pub transport: TransportKind,
    pub battery_pct: Option<u8>,
    pub charging: ChargingKind,
    pub voltage_mv: Option<u32>,
    pub connected: bool,
    pub paired: bool,
    pub dual_mode: bool,
    pub can_toggle: bool,
    pub is_audio: bool,
    pub provider: String,
    pub priority: i32,
}

// ============================================================================
// Constants
// ============================================================================

pub const VID_LOGITECH: u16 = 0x046D;
pub const VID_RAZER: u16 = 0x1532;
pub const VID_STEELSERIES: u16 = 0x1038;
pub const VID_CORSAIR: u16 = 0x1B1C;
pub const VID_KEYCHRON: u16 = 0x3434;
pub const VID_XENTA_BEKEN: u16 = 0x1D57;
pub const VID_HYPERX: u16 = 0x0951;
pub const VID_HP_HYPERX: u16 = 0x03F0;
pub const VID_ASUS: u16 = 0x0B05;
pub const VID_COMPX: u16 = 0x3554;
pub const VID_TELINK: u16 = 0x248A;
pub const VID_SONY: u16 = 0x054C;
pub const VID_NINTENDO: u16 = 0x057E;

pub const QMK_RAW_USAGE_PAGE: u16 = 0xFF60;
pub const QMK_RAW_USAGE: u16 = 0x0061;
pub const XENTA_BEKEN_PASSIVE_USAGE_PAGE: u16 = 0x000A;

pub const HIDPP_REPORT_SHORT: u8 = 0x10;
pub const HIDPP_REPORT_LONG: u8 = 0x11;
pub const HIDPP_FEATURE_DEVICE_NAME: u16 = 0x0005;
pub const HIDPP_FEATURE_BATTERY_STATUS: u16 = 0x1000;
pub const HIDPP_FEATURE_BATTERY_VOLTAGE: u16 = 0x1001;
pub const HIDPP_FEATURE_UNIFIED_BATTERY: u16 = 0x1004;
pub const HIDPP_SOFTWARE_ID: u8 = 0x0A;

pub const RAZER_REPORT_LEN: usize = 90;
pub const RAZER_CMD_CLASS_POWER: u8 = 0x07;
pub const RAZER_CMD_GET_BATTERY: u8 = 0x80;
pub const RAZER_CMD_GET_CHARGING: u8 = 0x84;

pub const PID_DUALSENSE: u16 = 0x0CE6;
pub const PID_DUALSENSE_EDGE: u16 = 0x0DF2;
pub const PID_DS4_V1: u16 = 0x05C4;
pub const PID_DS4_V2: u16 = 0x09CC;
pub const PID_SWITCH_PRO: u16 = 0x2009;

// ============================================================================
// Bluetooth address helpers
// ============================================================================

pub fn format_bt_address(addr: u64) -> String {
    let bytes = addr.to_be_bytes();
    format!(
        "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
        bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7]
    )
}

pub fn parse_bt_address(s: &str) -> Option<u64> {
    let clean: String = s
        .chars()
        .filter(|c| *c != ':' && *c != '-' && !c.is_whitespace())
        .collect();
    if clean.len() != 12 {
        return None;
    }
    u64::from_str_radix(&clean, 16).ok().filter(|&v| v > 0)
}

pub fn extract_bt_address_from_id(device_id: &str) -> Option<u64> {
    if device_id.trim().is_empty() {
        return None;
    }
    for token in device_id.split(['#', '_', '-', '&', '{', '}']) {
        let clean: String = token.chars().filter(|c| *c != ':').collect();
        if clean.len() == 12 {
            if let Ok(val) = u64::from_str_radix(&clean, 16) {
                if val > 0 {
                    return Some(val);
                }
            }
        }
    }
    None
}

// ============================================================================
// Logitech HID++ 2.0 (VID 0x046D)
// ============================================================================

pub fn hidpp_build_get_feature_index(device_index: u8, feature_id: u16) -> [u8; 7] {
    [
        HIDPP_REPORT_SHORT,
        device_index,
        0x00,
        HIDPP_SOFTWARE_ID & 0x0F,
        ((feature_id >> 8) & 0xFF) as u8,
        (feature_id & 0xFF) as u8,
        0x00,
    ]
}

pub fn hidpp_build_feature_call(
    device_index: u8,
    feature_index: u8,
    function_id: u8,
    param0: u8,
    param1: u8,
    param2: u8,
) -> [u8; 7] {
    [
        HIDPP_REPORT_SHORT,
        device_index,
        feature_index,
        ((function_id & 0x0F) << 4) | (HIDPP_SOFTWARE_ID & 0x0F),
        param0,
        param1,
        param2,
    ]
}

pub fn hidpp_is_error(frame: &[u8]) -> bool {
    frame.len() >= 7 && (frame[2] == 0x8F || frame[2] == 0xFF)
}

pub fn hidpp_parse_feature_index(frame: &[u8]) -> Option<u8> {
    if frame.len() < 5 || hidpp_is_error(frame) {
        return None;
    }
    if frame[0] != HIDPP_REPORT_SHORT && frame[0] != HIDPP_REPORT_LONG {
        return None;
    }
    (frame[4] != 0).then_some(frame[4])
}

pub fn hidpp_parse_unified_battery(frame: &[u8]) -> Option<BatteryReading> {
    if frame.len() < 7 || hidpp_is_error(frame) {
        return None;
    }
    if frame[0] != HIDPP_REPORT_SHORT && frame[0] != HIDPP_REPORT_LONG {
        return None;
    }
    let percent = frame[4];
    if percent > 100 {
        return None;
    }
    let mut status_byte = if frame[6] <= 4 && matches!(frame[5], 0 | 1 | 2 | 4 | 8) {
        frame[6]
    } else {
        frame[5]
    };
    if (1..=4).contains(&frame[6]) {
        status_byte = frame[6];
    }
    let charging = match status_byte {
        1 | 2 => ChargingKind::Charging,
        3 => ChargingKind::Full,
        0 => ChargingKind::Discharging,
        _ => ChargingKind::Unknown,
    };
    Some(BatteryReading {
        percent,
        charging,
        voltage_mv: None,
    })
}

pub fn hidpp_parse_battery_status(frame: &[u8]) -> Option<BatteryReading> {
    if frame.len() < 7 || hidpp_is_error(frame) {
        return None;
    }
    if frame[0] != HIDPP_REPORT_SHORT && frame[0] != HIDPP_REPORT_LONG {
        return None;
    }
    let percent = frame[4];
    if (percent == 0 && frame[5] == 0 && frame[6] == 0) || percent > 100 {
        return None;
    }
    let charging = match frame[6] {
        1 | 2 => ChargingKind::Charging,
        3 => ChargingKind::Full,
        0 | 4 => ChargingKind::Discharging,
        _ => ChargingKind::Unknown,
    };
    Some(BatteryReading {
        percent,
        charging,
        voltage_mv: None,
    })
}

pub fn estimate_lipo_mv(mv: u32) -> u8 {
    if mv >= 4180 {
        return 100;
    }
    if mv <= 3450 {
        return 0;
    }
    if mv >= 4050 {
        return (85.0 + (mv - 4050) as f64 * 15.0 / 130.0).round() as u8;
    }
    if mv >= 3850 {
        return (50.0 + (mv - 3850) as f64 * 35.0 / 200.0).round() as u8;
    }
    if mv >= 3700 {
        return (20.0 + (mv - 3700) as f64 * 30.0 / 150.0).round() as u8;
    }
    ((mv - 3450) as f64 * 20.0 / 250.0).round() as u8
}

pub fn hidpp_parse_battery_voltage(frame: &[u8]) -> Option<BatteryReading> {
    if frame.len() < 7 || hidpp_is_error(frame) {
        return None;
    }
    if frame[0] != HIDPP_REPORT_SHORT && frame[0] != HIDPP_REPORT_LONG {
        return None;
    }
    let mv = ((frame[4] as u32) << 8) | (frame[5] as u32);
    if !(1000..=5500).contains(&mv) {
        return None;
    }
    let is_charging = (frame[6] & 0x80) != 0;
    let charging = match frame[6] & 0x07 {
        1 | 2 => ChargingKind::Charging,
        3 => ChargingKind::Full,
        _ => {
            if is_charging {
                ChargingKind::Charging
            } else {
                ChargingKind::Discharging
            }
        }
    };
    Some(BatteryReading {
        percent: estimate_lipo_mv(mv),
        charging,
        voltage_mv: Some(mv),
    })
}

pub fn hidpp_parse_name_chunk(frame: &[u8], expected_offset: usize, total_len: usize) -> Option<String> {
    if frame.len() < 6 || hidpp_is_error(frame) {
        return None;
    }
    let take = (frame.len() - 4).min(total_len.saturating_sub(expected_offset));
    if take == 0 {
        return None;
    }
    let slice = &frame[4..4 + take];
    let s = String::from_utf8_lossy(slice)
        .trim_end_matches('\0')
        .to_string();
    Some(s)
}

// ============================================================================
// Razer 90-byte Feature Report (VID 0x1532)
// ============================================================================

pub fn razer_known_device(pid: u16) -> Option<(&'static str, u8, DeviceKind)> {
    match pid {
        0x00A5 => Some(("Razer Viper V2 Pro (Wired)", 0x1F, DeviceKind::Mouse)),
        0x00A6 => Some(("Razer Viper V2 Pro (2.4GHz)", 0x1F, DeviceKind::Mouse)),
        0x00C0 => Some(("Razer Viper V3 Pro (Wired)", 0x1F, DeviceKind::Mouse)),
        0x00C1 => Some(("Razer Viper V3 Pro (2.4GHz)", 0x1F, DeviceKind::Mouse)),
        0x00B6 => Some(("Razer DeathAdder V3 Pro (Wired)", 0x1F, DeviceKind::Mouse)),
        0x00B7 => Some(("Razer DeathAdder V3 Pro (2.4GHz)", 0x1F, DeviceKind::Mouse)),
        0x007C => Some(("Razer DeathAdder V2 Pro (Wired)", 0x3F, DeviceKind::Mouse)),
        0x007D => Some(("Razer DeathAdder V2 Pro (2.4GHz)", 0x3F, DeviceKind::Mouse)),
        0x00AA => Some(("Razer Basilisk V3 Pro (Wired)", 0x1F, DeviceKind::Mouse)),
        0x00AB => Some(("Razer Basilisk V3 Pro (2.4GHz)", 0x1F, DeviceKind::Mouse)),
        0x0086 => Some(("Razer Basilisk Ultimate (Wired)", 0x1F, DeviceKind::Mouse)),
        0x0088 => Some(("Razer Basilisk Ultimate (2.4GHz)", 0x1F, DeviceKind::Mouse)),
        0x0094 => Some(("Razer Orochi V2 (2.4GHz)", 0x1F, DeviceKind::Mouse)),
        0x00AF => Some(("Razer Cobra Pro (Wired)", 0x1F, DeviceKind::Mouse)),
        0x00B0 => Some(("Razer Cobra Pro (2.4GHz)", 0x1F, DeviceKind::Mouse)),
        0x00A7 => Some(("Razer Naga V2 Pro (Wired)", 0x1F, DeviceKind::Mouse)),
        0x00A8 => Some(("Razer Naga V2 Pro (2.4GHz)", 0x1F, DeviceKind::Mouse)),
        0x00B3 => Some(("Razer HyperPolling Wireless Dongle", 0x1F, DeviceKind::Mouse)),
        0x0090 => Some(("Razer Naga Pro (2.4GHz)", 0x1F, DeviceKind::Mouse)),
        0x007A => Some(("Razer Viper Ultimate (Wired)", 0x3F, DeviceKind::Mouse)),
        0x007B => Some(("Razer Viper Ultimate (2.4GHz)", 0x3F, DeviceKind::Mouse)),
        0x008A => Some(("Razer Pro Click (2.4GHz)", 0x1F, DeviceKind::Mouse)),
        0x025A => Some(("Razer BlackWidow V3 Pro (2.4GHz)", 0x1F, DeviceKind::Keyboard)),
        0x0279 => Some(("Razer DeathStalker V2 Pro (2.4GHz)", 0x1F, DeviceKind::Keyboard)),
        0x0528 => Some(("Razer BlackShark V2 Pro (2.4GHz)", 0x1F, DeviceKind::Headset)),
        0x0555 => Some(("Razer Barracuda Pro (2.4GHz)", 0x1F, DeviceKind::Headset)),
        _ => None,
    }
}

pub fn razer_checksum(report: &[u8]) -> u8 {
    let end = report.len().min(88);
    let mut crc = 0u8;
    for &b in report.iter().take(end).skip(2) {
        crc ^= b;
    }
    crc
}

pub fn razer_build_feature_report(tx_id: u8, cmd_class: u8, cmd_id: u8) -> [u8; RAZER_REPORT_LEN] {
    let mut r = [0u8; RAZER_REPORT_LEN];
    r[1] = tx_id;
    r[5] = 0x02;
    r[6] = cmd_class;
    r[7] = cmd_id;
    r[88] = razer_checksum(&r);
    r
}

pub fn razer_parse_battery(resp: &[u8]) -> Option<u8> {
    if resp.len() < RAZER_REPORT_LEN || resp[0] != 0x02 {
        return None;
    }
    if resp[6] != RAZER_CMD_CLASS_POWER || resp[7] != RAZER_CMD_GET_BATTERY {
        return None;
    }
    let pct = ((resp[9] as f64) * 100.0 / 255.0).round() as i32;
    Some(pct.clamp(0, 100) as u8)
}

pub fn razer_parse_charging(resp: &[u8]) -> ChargingKind {
    if resp.len() < RAZER_REPORT_LEN || resp[0] != 0x02 {
        return ChargingKind::Unknown;
    }
    if resp[6] != RAZER_CMD_CLASS_POWER || resp[7] != RAZER_CMD_GET_CHARGING {
        return ChargingKind::Unknown;
    }
    if resp[9] != 0 || resp[11] != 0 {
        ChargingKind::Charging
    } else {
        ChargingKind::Discharging
    }
}

// ============================================================================
// Vendor 2.4GHz Dongle Protocols
// ============================================================================

pub fn steelseries_parse_response(data: &[u8]) -> Option<BatteryReading> {
    if data.len() < 4 {
        return None;
    }
    // Arctis Nova (0xB0)
    if data[0] == 0xB0 || data[1] == 0xB0 {
        let off = usize::from(data[0] != 0xB0);
        if data.len() <= off + 3 {
            return None;
        }
        let raw_level = data[off + 2];
        let status = data[off + 3];
        if status == 0 {
            return None;
        }
        let percent = if raw_level <= 4 {
            raw_level * 25
        } else {
            raw_level.min(100)
        };
        let charging = if status == 3 {
            ChargingKind::Charging
        } else {
            ChargingKind::Discharging
        };
        return Some(BatteryReading {
            percent,
            charging,
            voltage_mv: None,
        });
    }
    // Legacy Arctis 7/9/Pro (0x06 0x18)
    if data[0] == 0x06 && data[1] == 0x18 {
        let percent = data[2].min(100);
        let charging = if data.get(3).copied() == Some(1) {
            ChargingKind::Charging
        } else {
            ChargingKind::Discharging
        };
        return Some(BatteryReading {
            percent,
            charging,
            voltage_mv: None,
        });
    }
    // Aerox / Prime wireless mouse (0xD2 / 0x92)
    if data[0] == 0xD2 || data[1] == 0xD2 || data[0] == 0x92 {
        let off = usize::from(data[0] != 0xD2 && data[0] != 0x92);
        if data.len() <= off + 2 {
            return None;
        }
        let raw = data[off + 2];
        let charging = if (raw & 0x80) != 0 {
            ChargingKind::Charging
        } else {
            ChargingKind::Discharging
        };
        return Some(BatteryReading {
            percent: (raw & 0x7F).min(100),
            charging,
            voltage_mv: None,
        });
    }
    None
}

pub fn corsair_parse_response(data: &[u8]) -> Option<BatteryReading> {
    if data.len() < 6 {
        return None;
    }
    let start = usize::from(data[0] == 0x00);
    if data.len() < start + 6 {
        return None;
    }
    if data[start] == 0x08 && data[start + 2] == 0x0F {
        let permille = (data[start + 3] as u32) | ((data[start + 4] as u32) << 8);
        if permille > 1000 {
            return None;
        }
        let percent = ((permille as f64) / 10.0).round().clamp(0.0, 100.0) as u8;
        let charging = if data.get(start + 5).copied() == Some(1) {
            ChargingKind::Charging
        } else {
            ChargingKind::Discharging
        };
        return Some(BatteryReading {
            percent,
            charging,
            voltage_mv: None,
        });
    }
    None
}

pub fn qmk_parse_battery_response(data: &[u8]) -> Option<BatteryReading> {
    if data.len() < 5 {
        return None;
    }
    let off = usize::from(data[0] == 0x00);
    if data.len() < off + 5 || data[off] != 0xA4 {
        return None;
    }
    let percent = data[off + 1];
    if percent > 100 {
        return None;
    }
    let mv = (data[off + 2] as u32) | ((data[off + 3] as u32) << 8);
    let raw_state = data[off + 4];
    if percent == 0 && mv == 0 && raw_state == 0 {
        return None;
    }
    let voltage_mv = (2500..=5000).contains(&mv).then_some(mv);
    let charging = match raw_state {
        1 => ChargingKind::Charging,
        2 => ChargingKind::Full,
        0 => ChargingKind::Discharging,
        _ => ChargingKind::Unknown,
    };
    Some(BatteryReading {
        percent,
        charging,
        voltage_mv,
    })
}

/// Xenta / Beken / LXDDZ 2.4GHz Passive HID (VID 0x1D57, UsagePage 0x000A, 5-byte input report).
pub fn xenta_beken_parse_passive_frame(data: &[u8]) -> Option<BatteryReading> {
    if data.len() < 5 {
        return None;
    }
    if data[0] != 0x03 || data[1] != 0x8E || data[2] != 0x40 {
        return None;
    }
    let percent = data[4];
    if !(1..=100).contains(&percent) {
        return None;
    }
    let charging = if (data[3] & 0x02) != 0 {
        ChargingKind::Charging
    } else if data[3] == 0x01 {
        ChargingKind::Discharging
    } else {
        ChargingKind::Unknown
    };
    Some(BatteryReading {
        percent,
        charging,
        voltage_mv: None,
    })
}

pub fn hyperx_parse_response(data: &[u8]) -> Option<BatteryReading> {
    if data.len() >= 8 && data[0] == 0x06 && data[1] == 0xFF && data[2] == 0xBB && data[3] == 0x02 {
        let pct = data[7];
        if !(1..=100).contains(&pct) {
            return None;
        }
        let charging = if data[6] == 1 {
            ChargingKind::Charging
        } else {
            ChargingKind::Discharging
        };
        return Some(BatteryReading {
            percent: pct,
            charging,
            voltage_mv: None,
        });
    }
    if data.len() >= 5 && data[0] == 0x21 && data[1] == 0xFF && data[2] == 0x05 {
        let pct = data[4];
        if !(1..=100).contains(&pct) {
            return None;
        }
        let charging = if matches!(data[3], 0x01 | 0x0F | 0x10) {
            ChargingKind::Charging
        } else {
            ChargingKind::Discharging
        };
        return Some(BatteryReading {
            percent: pct,
            charging,
            voltage_mv: None,
        });
    }
    None
}

pub fn asus_rog_parse_response(data: &[u8]) -> Option<BatteryReading> {
    if data.len() < 5 {
        return None;
    }
    let start = usize::from(data[0] == 0x00);
    if data.len() < start + 5 || data[start] != 0x12 || data[start + 1] != 0x07 {
        return None;
    }
    let state_byte = data[start + 3];
    let pct = data[start + 4];
    if pct > 100 || (pct == 0 && state_byte == 0) {
        return None;
    }
    let charging = match state_byte {
        1 => ChargingKind::Charging,
        2 => ChargingKind::Full,
        0 => ChargingKind::Discharging,
        _ => ChargingKind::Unknown,
    };
    Some(BatteryReading {
        percent: pct,
        charging,
        voltage_mv: None,
    })
}

pub fn compx_nordic_build_query() -> [u8; 17] {
    let mut pkt = [0u8; 17];
    pkt[0] = 0x08;
    pkt[1] = 0x04;
    pkt[16] = 0x55u8.wrapping_sub(0x04);
    pkt
}

pub fn compx_nordic_parse_response(data: &[u8]) -> Option<BatteryReading> {
    if data.len() < 8 || data[0] != 0x08 || data[1] != 0x04 {
        return None;
    }
    let pct = data[6];
    if !(1..=100).contains(&pct) {
        return None;
    }
    let charging = if data[7] == 1 {
        ChargingKind::Charging
    } else {
        ChargingKind::Discharging
    };
    Some(BatteryReading {
        percent: pct,
        charging,
        voltage_mv: None,
    })
}

// ============================================================================
// Gamepads (DualSense, DualShock 4, Switch Pro)
// ============================================================================

pub fn parse_dualsense_report(report: &[u8]) -> Option<BatteryReading> {
    let status_byte = if report.len() >= 54 && report[0] == 0x01 {
        report[53]
    } else if report.len() >= 55 && report[0] == 0x31 {
        report[54]
    } else {
        return None;
    };
    let raw_level = status_byte & 0x0F;
    let raw_state = (status_byte >> 4) & 0x0F;
    let mut percent = if raw_level >= 10 {
        100
    } else {
        (raw_level * 10 + 5).min(100)
    };
    let charging = match raw_state {
        0x0 => ChargingKind::Discharging,
        0x1 => ChargingKind::Charging,
        0x2 => {
            percent = 100;
            ChargingKind::Full
        }
        _ => ChargingKind::Unknown,
    };
    Some(BatteryReading {
        percent,
        charging,
        voltage_mv: None,
    })
}

pub fn parse_dualshock4_report(report: &[u8]) -> Option<BatteryReading> {
    let status_byte = if report.len() >= 31 && report[0] == 0x01 {
        report[30]
    } else if report.len() >= 33 && report[0] == 0x11 {
        report[32]
    } else {
        return None;
    };
    let cable = (status_byte & 0x10) != 0;
    let raw_level = status_byte & 0x0F;
    let percent = if raw_level >= 10 {
        100
    } else if cable {
        (raw_level * 10).min(100)
    } else {
        (raw_level * 10 + 5).min(100)
    };
    let charging = if cable {
        if percent >= 100 {
            ChargingKind::Full
        } else {
            ChargingKind::Charging
        }
    } else {
        ChargingKind::Discharging
    };
    Some(BatteryReading {
        percent,
        charging,
        voltage_mv: None,
    })
}

pub fn parse_switch_pro_report(report: &[u8]) -> Option<BatteryReading> {
    if report.len() < 4 || !matches!(report[0], 0x21 | 0x30 | 0x3F) {
        return None;
    }
    let battery_info = report[2];
    let level_nibble = (battery_info >> 5) & 0x07;
    let charging = (battery_info & 0x10) != 0;
    let percent = match level_nibble {
        4 => 100,
        3 => 75,
        2 => 50,
        1 => 25,
        _ => 5,
    };
    Some(BatteryReading {
        percent,
        charging: if charging {
            ChargingKind::Charging
        } else {
            ChargingKind::Discharging
        },
        voltage_mv: None,
    })
}

// ============================================================================
// Device Classifier
// ============================================================================

fn contains_any(text: &str, terms: &[&str]) -> bool {
    terms.iter().any(|t| text.contains(t))
}

pub fn classify_device(
    name: &str,
    vendor_id: Option<u16>,
    product_id: Option<u16>,
    hid_usage_page: Option<u16>,
    hid_usage: Option<u16>,
    bt_cod: Option<u32>,
    aep_category: Option<&str>,
) -> DeviceKind {
    let lower = name.to_lowercase();
    if !lower.trim().is_empty()
        && contains_any(
            &lower,
            &[
                "earbud", "buds", "airpod", "liberty", "hitune", "wf-", "freebuds", "soundcore",
                "open ear", "tws",
            ],
        )
    {
        return DeviceKind::Earbuds;
    }

    if let Some(cat) = aep_category {
        let c = cat.to_lowercase();
        if c.contains("mouse") {
            return DeviceKind::Mouse;
        }
        if c.contains("keyboard") {
            return DeviceKind::Keyboard;
        }
        if c.contains("headset") || c.contains("headphone") {
            return DeviceKind::Headset;
        }
        if c.contains("earbud") || c.contains("earphone") {
            return DeviceKind::Earbuds;
        }
        if c.contains("game") || c.contains("controller") {
            return DeviceKind::Gamepad;
        }
        if c.contains("pen") || c.contains("stylus") {
            return DeviceKind::Stylus;
        }
        if c.contains("speaker") {
            return DeviceKind::Speaker;
        }
        if c.contains("phone") {
            return DeviceKind::Phone;
        }
    }

    if let Some(cod) = bt_cod.filter(|&c| c != 0) {
        let major = (cod >> 8) & 0x1F;
        let minor = (cod >> 2) & 0x3F;
        if major == 0x05 {
            if (minor & 0x20) == 0x20 {
                return DeviceKind::Mouse;
            }
            if (minor & 0x10) == 0x10 {
                return DeviceKind::Keyboard;
            }
            if minor == 0x01 || minor == 0x02 {
                return DeviceKind::Gamepad;
            }
        }
        if major == 0x04 {
            if matches!(minor, 0x01 | 0x02 | 0x06) {
                return DeviceKind::Headset;
            }
            if minor == 0x05 || minor == 0x08 {
                return DeviceKind::Speaker;
            }
        }
        if major == 0x02 {
            return DeviceKind::Phone;
        }
    }

    if hid_usage_page == Some(0x01) {
        match hid_usage {
            Some(0x02) => return DeviceKind::Mouse,
            Some(0x06 | 0x07) => return DeviceKind::Keyboard,
            Some(0x04 | 0x05) => return DeviceKind::Gamepad,
            _ => {}
        }
    }
    if hid_usage_page == Some(0x0D) {
        return DeviceKind::Stylus;
    }

    if !lower.trim().is_empty() {
        if contains_any(
            &lower,
            &[
                "earbud", "buds", "airpod", "liberty", "hitune", "wf-", "freebuds", "soundcore",
                "open ear", "tws", "anker", "moondrop", "edifier", "galaxy buds", "pixel buds",
                "jabra",
            ],
        ) {
            return DeviceKind::Earbuds;
        }
        if contains_any(
            &lower,
            &[
                "headset", "headphone", "arctis", "cloud", "blackshark", "barracuda", "virtuoso",
                "hs80", "wh-", "qc", "momentum", "hyperx", "sennheiser", "rog delta", "rog cetra",
                "kraken",
            ],
        ) {
            return DeviceKind::Headset;
        }
        if contains_any(
            &lower,
            &[
                "mouse", "superlight", "viper", "deathadder", "basilisk", "orochi", "cobra",
                "naga", "mx master", "mx anywhere", "g305", "g502", "g703", "g903", "aerox",
                "harpoon", "katar", "lamzu", "pulsar", "aula sc", "sc650", "vgn", "vxe", "atk",
                "zaopin", "darmoshark", "attack shark", "ajazz", "gladius", "harpe", "keris",
                "rog chakram", "model o", "model d", "endgame", "ninjutso", "sora", "maya",
            ],
        ) {
            return DeviceKind::Mouse;
        }
        if contains_any(
            &lower,
            &[
                "keyboard", "keychron", "blackwidow", "huntsman", "deathstalker", "g915", "g715",
                "mx keys", "mx mechanical", "apex", "k65", "k70", "k100", "nuphy", "wooting",
                "qmk", "via", "epomaker", "monsgeek", "akko", "rainy75", "azoth", "falchion",
                "aula f", "aula s", "nova75", "rk61", "rk84", "royal kludge", "drunkdeer",
            ],
        ) {
            return DeviceKind::Keyboard;
        }
        if contains_any(&lower, &["nova"]) {
            return DeviceKind::Headset;
        }
        if contains_any(
            &lower,
            &[
                "xbox", "dualsense", "dualshock", "controller", "gamepad", "joy-con",
                "pro controller", "8bitdo", "stadia",
            ],
        ) {
            return DeviceKind::Gamepad;
        }
        if contains_any(&lower, &["pen", "stylus", "pencil", "wacom", "surface slim"]) {
            return DeviceKind::Stylus;
        }
        if contains_any(&lower, &["speaker", "soundbar", "boom", "jbl", "bose", "marshall"]) {
            return DeviceKind::Speaker;
        }
        if contains_any(
            &lower,
            &[
                "iphone", "galaxy", "pixel", "realme", "xiaomi", "redmi", "oppo", "oneplus",
                "phone", "pad pro", "ipad", "tablet",
            ],
        ) {
            return DeviceKind::Phone;
        }
    }

    match vendor_id {
        Some(VID_SONY | VID_NINTENDO) => DeviceKind::Gamepad,
        Some(VID_HYPERX) => DeviceKind::Headset,
        Some(VID_COMPX) => DeviceKind::Mouse,
        Some(VID_KEYCHRON) => DeviceKind::Keyboard,
        Some(VID_RAZER) if product_id.is_some() => DeviceKind::Mouse,
        _ => DeviceKind::Generic,
    }
}

// ============================================================================
// Name Formatter
// ============================================================================

pub fn lookup_known_usb_name(vid: u16, pid: u16) -> Option<&'static str> {
    match (vid, pid) {
        (0x046D, 0xC547) => Some("Logitech PRO X SUPERLIGHT"),
        (0x046D, 0xC54D) => Some("Logitech PRO X SUPERLIGHT 2"),
        (0x046D, 0xC53F) => Some("Logitech Lightspeed"),
        (0x046D, 0xC539) => Some("Logitech G PRO Wireless"),
        (0x046D, 0xC541) => Some("Logitech G305 Lightspeed"),
        (0x046D, 0xC545) => Some("Logitech G705 Lightspeed"),
        (0x046D, 0xC548) => Some("Logitech Bolt"),
        (0x046D, 0xC52B) => Some("Logitech Unifying"),
        (0x046D, 0x0AB5) => Some("Logitech G733 Wireless"),
        (0x046D, 0x0ABA) => Some("Logitech PRO X 2 Lightspeed"),
        (0x1532, 0x00B3) => Some("Razer HyperPolling Dongle"),
        (0x1532, 0x00A4) => Some("Razer Mouse Dock Pro"),
        (0x1532, 0x00AA) => Some("Razer Viper V2 Pro"),
        (0x1532, 0x00C0) => Some("Razer Viper V3 Pro"),
        (0x1532, 0x00B7) => Some("Razer DeathAdder V3 Pro"),
        (0x1532, 0x00AB) => Some("Razer Basilisk V3 Pro"),
        (0x1532, 0x0095) => Some("Razer Orochi V2"),
        (0x1532, 0x0528) => Some("Razer BlackShark V2 Pro"),
        (0x1038, 0x2202) => Some("SteelSeries Arctis Nova 7"),
        (0x1038, 0x220A) => Some("SteelSeries Arctis Nova 7X"),
        (0x1038, 0x12E0) => Some("SteelSeries Arctis Nova Pro"),
        (0x1038, 0x183A) => Some("SteelSeries Aerox 3 Wireless"),
        (0x1038, 0x1854) => Some("SteelSeries Aerox 5 Wireless"),
        (0x1038, 0x1858) => Some("SteelSeries Aerox 9 Wireless"),
        (0x1B1C, 0x1B66) => Some("Corsair Slipstream"),
        (0x1B1C, 0x0A42) => Some("Corsair Virtuoso Wireless"),
        (0x1B1C, 0x0A6B) => Some("Corsair HS80 Wireless"),
        (0x0951, 0x16EA) => Some("HyperX Cloud II Wireless"),
        (0x03F0, 0x098D) => Some("HyperX Cloud Alpha Wireless"),
        (0x03F0, 0x05B7) => Some("HyperX Cloud III Wireless"),
        (0x0B05, 0x1AC8) => Some("ASUS ROG Omni Receiver"),
        (0x0B05, 0x1AA6) => Some("ASUS ROG Harpe Ace"),
        (0x0B05, 0x1B26) => Some("ASUS ROG Keris II Ace"),
        (0x0B05, 0x1A85) => Some("ASUS ROG Azoth"),
        (0x3434, 0xD023) => Some("Keychron Link 2.4G"),
        (0x3434, 0xD030) => Some("Keychron Pro"),
        (0x2DC8, 0x3106) => Some("8BitDo Ultimate 2.4G"),
        (0x2DC8, 0x3109) => Some("8BitDo 2.4G Receiver"),
        (0x3554, 0xF508) => Some("VGN / VXE 2.4G Mouse"),
        (0x3554, 0xF509) => Some("ATK / VXE 4K Dongle"),
        (0x373B, 0x1001) => Some("Lamzu / Pulsar 2.4G"),
        _ => None,
    }
}

const FILLER_TOKENS: &[&str] = &[
    "2.4g", "2.4ghz", "wireless", "bluetooth", "bt", "ble", "gaming", "device", "dongle",
    "receiver", "usb", "hid", "controller", "headset", "headphones", "headphone", "earbuds",
    "earbud", "mouse", "keyboard", "input", "composite", "compliant",
];

const BRAND_PREFIXES: &[&str] = &[
    "aula", "logitech", "razer", "steelseries", "corsair", "keychron", "hyperx", "asus", "rog",
    "soundcore", "anker", "ugreen", "hitune", "sony", "apple", "edifier", "moondrop", "samsung",
    "lenovo", "realme", "xiaomi", "redmi", "vgn", "vxe", "atk", "zaopin", "darmoshark", "ajazz",
    "epomaker", "akko",
];

const GENERIC_CHIP_MFRS: &[&str] = &[
    "lxddz", "compx", "beken", "telink", "sinowealth", "mosart", "microsoft",
    "standard system devices", "standard usb host controller", "generic", "unknown",
];

fn tokenize(text: &str) -> Vec<&str> {
    text.split([' ', '-', '_', '/', '(', ')'])
        .filter(|s| !s.is_empty())
        .collect()
}

fn is_filler(tok: &str) -> bool {
    let l = tok.to_lowercase();
    FILLER_TOKENS.contains(&l.as_str())
}

fn is_brand_prefix(tok: &str) -> bool {
    let l = tok.to_lowercase();
    BRAND_PREFIXES.contains(&l.as_str())
}

pub fn is_generic_chip_manufacturer(mfr: &str) -> bool {
    let t = mfr.trim().to_lowercase();
    t.is_empty() || GENERIC_CHIP_MFRS.contains(&t.as_str())
}

pub fn is_generic_usb_name(name: &str) -> bool {
    let tokens = tokenize(name.trim());
    tokens.is_empty() || tokens.iter().all(|t| is_filler(t))
}

pub fn clean_display_name(raw: &str) -> String {
    if raw.trim().is_empty() {
        return "Peripheral".to_string();
    }
    let spaced = raw.replace(['_', '-'], " ");
    let mut kept: Vec<&str> = Vec::new();
    for part in spaced.split_whitespace() {
        let lp = part.to_lowercase();
        if (lp == "receiver" || lp == "dongle")
            && !kept.is_empty()
            && !kept.iter().all(|k| is_filler(k))
        {
            continue;
        }
        kept.push(part);
    }
    if kept.is_empty() {
        raw.trim().to_string()
    } else {
        kept.join(" ")
    }
}

pub fn format_generic_fallback(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Mouse => "2.4G Mouse",
        DeviceKind::Keyboard => "2.4G Keyboard",
        DeviceKind::Headset => "2.4G Headset",
        DeviceKind::Earbuds => "2.4G Earbuds",
        DeviceKind::Gamepad => "2.4G Gamepad",
        _ => "2.4G Device",
    }
}

pub fn compact_kind_label(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Mouse => "Mouse",
        DeviceKind::Keyboard => "KB",
        DeviceKind::Headset => "Headset",
        DeviceKind::Earbuds => "Buds",
        DeviceKind::Gamepad => "Pad",
        DeviceKind::Stylus => "Pen",
        DeviceKind::Speaker => "Speaker",
        DeviceKind::Phone => "Phone",
        DeviceKind::Generic => "Device",
    }
}

fn normalize_alnum(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_uppercase())
        .collect()
}

pub fn are_equivalent_model_names(a: &str, b: &str) -> bool {
    let na = normalize_alnum(a);
    let nb = normalize_alnum(b);
    na.len() >= 3 && na == nb
}

fn format_single_token_case(val: &str) -> String {
    if val.chars().count() >= 4
        && !val.chars().any(|c| c.is_ascii_digit())
        && val.chars().all(|c| !c.is_alphabetic() || c.is_uppercase())
    {
        let mut chars = val.chars();
        if let Some(first) = chars.next() {
            return first.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase();
        }
    }
    val.to_string()
}

pub fn format_compact_dock_name(display_name: &str, kind: DeviceKind, max_len: usize) -> String {
    if is_generic_usb_name(display_name) {
        return compact_kind_label(kind).to_string();
    }
    let cleaned = clean_display_name(display_name);
    let meaningful: Vec<&str> = tokenize(&cleaned)
        .into_iter()
        .filter(|t| !is_filler(t))
        .collect();
    if meaningful.is_empty() {
        return compact_kind_label(kind).to_string();
    }
    let mut model = meaningful;
    while model.len() > 1 && is_brand_prefix(model[0]) {
        model.remove(0);
    }
    let combined = model.join(" ");
    if combined.chars().count() <= max_len {
        return format_single_token_case(&combined);
    }
    if let Some(alnum) = model.iter().rev().find(|t| {
        let len = t.chars().count();
        len >= 3
            && len <= max_len
            && t.chars().any(|c| c.is_ascii_digit())
            && t.chars().any(|c| c.is_alphabetic())
    }) {
        return (*alnum).to_string();
    }
    if model.len() >= 2 && model[model.len() - 1].chars().count() <= 2 {
        let pair = format!("{} {}", model[model.len() - 2], model[model.len() - 1]);
        if pair.chars().count() <= max_len {
            return format_single_token_case(&pair);
        }
    }
    if let Some(best) = model
        .iter()
        .filter(|t| t.chars().count() <= max_len && !t.chars().all(|c| c.is_ascii_digit()))
        .max_by_key(|t| t.chars().count())
    {
        return format_single_token_case(best);
    }
    let fallback = format_single_token_case(model[0]);
    fallback.chars().take(max_len).collect()
}

// ============================================================================
// Dual-mode / Tri-mode Aggregator & Deduplicator
// ============================================================================

fn find_match_index(existing: &[RawPeripheralCandidate], cand: &RawPeripheralCandidate) -> Option<usize> {
    for (i, e) in existing.iter().enumerate() {
        if e.id.eq_ignore_ascii_case(&cand.id) {
            return Some(i);
        }
        if let (Some(b1), Some(b2)) = (e.bt_address, cand.bt_address) {
            if b1 != 0 && b1 == b2 {
                return Some(i);
            }
        }
        if let (Some(c1), Some(c2)) = (e.container_id.as_deref(), cand.container_id.as_deref()) {
            if !c1.is_empty() && c1.eq_ignore_ascii_case(c2) {
                return Some(i);
            }
        }
        if let (Some(v1), Some(v2), Some(p1), Some(p2), Some(s1), Some(s2)) = (
            e.vendor_id,
            cand.vendor_id,
            e.product_id,
            cand.product_id,
            e.serial.as_deref(),
            cand.serial.as_deref(),
        ) {
            if v1 == v2 && p1 == p2 && !s1.trim().is_empty() && s1.eq_ignore_ascii_case(s2) {
                return Some(i);
            }
        }
        // Collapse duplicate disconnected BLE/Classic records sharing name + transport.
        if !e.connected
            && !cand.connected
            && e.transport == cand.transport
            && !e.native_name.trim().is_empty()
            && e.native_name.trim().eq_ignore_ascii_case(cand.native_name.trim())
        {
            return Some(i);
        }
    }
    None
}

fn merge_pair(primary: RawPeripheralCandidate, secondary: RawPeripheralCandidate) -> RawPeripheralCandidate {
    let keep_primary_id = primary.id.len() <= secondary.id.len();
    let keep_primary_provider = primary.battery_pct.is_some();
    RawPeripheralCandidate {
        id: if keep_primary_id { primary.id } else { secondary.id },
        container_id: primary.container_id.or(secondary.container_id),
        bt_address: primary.bt_address.or(secondary.bt_address),
        vendor_id: primary.vendor_id.or(secondary.vendor_id),
        product_id: primary.product_id.or(secondary.product_id),
        serial: primary.serial.or(secondary.serial),
        native_name: if !primary.native_name.trim().is_empty() {
            primary.native_name
        } else {
            secondary.native_name
        },
        kind: if primary.kind != DeviceKind::Generic {
            primary.kind
        } else {
            secondary.kind
        },
        transport: if primary.transport != TransportKind::Unknown {
            primary.transport
        } else {
            secondary.transport
        },
        battery_pct: primary.battery_pct.or(secondary.battery_pct),
        charging: if primary.charging != ChargingKind::Unknown {
            primary.charging
        } else {
            secondary.charging
        },
        voltage_mv: primary.voltage_mv.or(secondary.voltage_mv),
        connected: primary.connected || secondary.connected,
        paired: primary.paired || secondary.paired,
        dual_mode: primary.dual_mode || secondary.dual_mode,
        can_toggle: primary.can_toggle || secondary.can_toggle,
        is_audio: primary.is_audio || secondary.is_audio,
        provider: if keep_primary_provider {
            primary.provider
        } else {
            secondary.provider
        },
        priority: primary.priority.max(secondary.priority),
    }
}

fn resolve_generic_dongle_names(merged: &mut [RawPeripheralCandidate]) {
    let snapshot: Vec<(TransportKind, bool, bool, DeviceKind, String)> = merged
        .iter()
        .map(|d| (d.transport, d.paired, d.connected, d.kind, d.native_name.clone()))
        .collect();

    for (i, dev) in merged.iter_mut().enumerate() {
        if dev.transport != TransportKind::Dongle24GHz || !is_generic_usb_name(&dev.native_name) {
            continue;
        }
        let mut resolved: Option<String> = None;
        if let (Some(vid), Some(pid)) = (dev.vendor_id, dev.product_id) {
            resolved = lookup_known_usb_name(vid, pid).map(|s| s.to_string());
        }
        if resolved.is_none() && dev.kind != DeviceKind::Generic {
            let mut uniq: Vec<String> = Vec::new();
            for (j, (tr, paired, conn, kind, name)) in snapshot.iter().enumerate() {
                if j == i {
                    continue;
                }
                if *paired
                    && !*conn
                    && matches!(tr, TransportKind::BluetoothLE | TransportKind::BluetoothClassic)
                    && *kind == dev.kind
                    && !is_generic_usb_name(name)
                {
                    let cleaned = clean_display_name(name);
                    if !uniq.iter().any(|u| u.eq_ignore_ascii_case(&cleaned)) {
                        uniq.push(cleaned);
                    }
                }
            }
            if uniq.len() == 1 {
                resolved = Some(uniq.remove(0));
            }
        }
        dev.native_name = resolved.unwrap_or_else(|| format_generic_fallback(dev.kind).to_string());
    }
}

fn collapse_dual_mode_siblings(merged: &mut Vec<RawPeripheralCandidate>) {
    let mut redundant: HashSet<usize> = HashSet::new();
    for i in 0..merged.len() {
        if merged[i].transport != TransportKind::Dongle24GHz || !merged[i].connected {
            continue;
        }
        let d_name = merged[i].native_name.clone();
        let d_kind = merged[i].kind;
        for j in 0..merged.len() {
            if i == j || redundant.contains(&j) {
                continue;
            }
            let bt = &merged[j];
            if bt.connected
                || !matches!(
                    bt.transport,
                    TransportKind::BluetoothLE | TransportKind::BluetoothClassic
                )
            {
                continue;
            }
            if bt.kind != d_kind
                && bt.kind != DeviceKind::Generic
                && d_kind != DeviceKind::Generic
            {
                continue;
            }
            if are_equivalent_model_names(&d_name, &bt.native_name) {
                merged[i].dual_mode = true;
                redundant.insert(j);
            }
        }
    }
    if redundant.is_empty() {
        return;
    }
    let mut idx = 0usize;
    merged.retain(|_| {
        let keep = !redundant.contains(&idx);
        idx += 1;
        keep
    });
}

pub fn aggregate_peripherals(mut candidates: Vec<RawPeripheralCandidate>) -> Vec<PeripheralDeviceInfo> {
    candidates.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then(b.battery_pct.is_some().cmp(&a.battery_pct.is_some()))
            .then(b.priority.cmp(&a.priority))
    });

    let mut merged: Vec<RawPeripheralCandidate> = Vec::new();
    for cand in candidates {
        if let Some(idx) = find_match_index(&merged, &cand) {
            let prev = merged.remove(idx);
            merged.insert(idx, merge_pair(prev, cand));
        } else {
            merged.push(cand);
        }
    }

    resolve_generic_dongle_names(&mut merged);
    collapse_dual_mode_siblings(&mut merged);

    let mut out: Vec<PeripheralDeviceInfo> = merged
        .into_iter()
        .map(|d| {
            let name = clean_display_name(&d.native_name);
            let compact_name = format_compact_dock_name(&name, d.kind, 10);
            PeripheralDeviceInfo {
                id: d.id,
                name,
                compact_name,
                kind: d.kind.as_str().to_string(),
                transport: d.transport.as_str().to_string(),
                battery_pct: d.battery_pct,
                charging_state: d.charging.as_str().to_string(),
                voltage_mv: d.voltage_mv,
                connected: d.connected,
                paired: d.paired,
                dual_mode: d.dual_mode,
                can_toggle: d.can_toggle,
                is_audio: d.is_audio,
                bt_address: d.bt_address.filter(|&a| a != 0).map(format_bt_address),
                provider: d.provider,
                vendor_id: d.vendor_id,
                product_id: d.product_id,
                serial_number: d.serial,
                container_id: d.container_id,
                estimated_remaining_secs: None,
                estimate_confidence: "none".to_string(),
                drain_rate_per_hour: None,
                recharge_insight: None,
                last_charged_utc: None,
                last_known_battery_pct: None,
                last_known_reading_utc: None,
                is_battery_cached: false,
            }
        })
        .collect();

    out.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then(a.battery_pct.unwrap_or(255).cmp(&b.battery_pct.unwrap_or(255)))
            .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    out
}

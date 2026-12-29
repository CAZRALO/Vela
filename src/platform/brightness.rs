use crate::ipc::MonitorBrightness;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use windows::core::{w, BOOL, BSTR};
use windows::Win32::Devices::Display::{
    DestroyPhysicalMonitors, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, GetVCPFeatureAndVCPFeatureReply, SetVCPFeature,
    PHYSICAL_MONITOR,
};
use windows::Win32::Foundation::{CloseHandle, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    CreateDCW, DeleteDC, EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CLSCTX_INPROC_SERVER,
    COINIT_MULTITHREADED, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

#[link(name = "gdi32")]
extern "system" {
    fn SetDeviceGammaRamp(hdc: HDC, lp_ramp: *const std::ffi::c_void) -> BOOL;
}

const RPC_C_AUTHN_WINNT: u32 = 10;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::System::Wmi::{
    IWbemLocator, IWbemServices, WbemLocator, WBEM_FLAG_FORWARD_ONLY,
    WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_INFINITE,
};

const VCP_LUMINANCE: u8 = 0x10;
const MONITORINFOF_PRIMARY: u32 = 1;
const RPC_C_AUTHZ_NONE: u32 = 0;
const IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS: u32 = 0x23_0498;
const IOCTL_VIDEO_SET_DISPLAY_BRIGHTNESS: u32 = 0x23_049C;

fn ac_plugged() -> Option<bool> {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s).ok()? };
    match s.ACLineStatus {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

/// Exact brightness policy from Smooth (`crates/platform/src/power.rs`).
pub fn panel_level_from_ioctl(b: [u8; 3], plugged: Option<bool>) -> u32 {
    let raw = match b[0] {
        1 => b[1],
        2 => b[2],
        _ => {
            if plugged == Some(false) {
                b[2]
            } else {
                b[1]
            }
        }
    };
    raw.min(100) as u32
}

/// Fast kernel IOCTL (`\\.\LCD`) for built-in laptop panels (<0.2ms vs 80-150ms for WMI).
fn lcd_panel_brightness(set: Option<u32>) -> Option<u32> {
    unsafe {
        let h = CreateFileW(
            w!(r"\\.\LCD"),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            Default::default(),
            None,
        )
        .ok()?;
        let mut n = 0u32;
        let out = if let Some(v) = set {
            let p = v.min(100) as u8;
            let buf = [3u8, p, p];
            DeviceIoControl(
                h,
                IOCTL_VIDEO_SET_DISPLAY_BRIGHTNESS,
                Some(buf.as_ptr() as _),
                3,
                None,
                0,
                Some(&mut n),
                None,
            )
            .ok()
            .map(|_| p as u32)
        } else {
            let mut buf = [0u8; 3];
            DeviceIoControl(
                h,
                IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS,
                None,
                0,
                Some(buf.as_mut_ptr() as _),
                3,
                Some(&mut n),
                None,
            )
            .ok()
            .filter(|_| n == 3)
            .map(|_| panel_level_from_ioctl(buf, ac_plugged()))
        };
        let _ = CloseHandle(h);
        out
    }
}

/// Coalescing brightness worker ported from Smooth: keeps only the latest target per monitor ID.
pub fn spawn_brightness_worker() -> std::sync::mpsc::Sender<(String, u32)> {
    let (tx, rx) = std::sync::mpsc::channel::<(String, u32)>();
    std::thread::spawn(move || {
        while let Ok(first) = rx.recv() {
            let mut pending: Vec<(String, u32)> = vec![first];
            for (id, br) in rx.try_iter() {
                if let Some(slot) = pending.iter_mut().find(|(k, _)| k == &id) {
                    slot.1 = br;
                } else {
                    pending.push((id, br));
                }
            }
            for (id, br) in pending {
                let _ = set_monitor_brightness(&id, br);
            }
        }
    });
    tx
}

fn software_brightness_cache() -> &'static Mutex<HashMap<String, u32>> {
    static CACHE: OnceLock<Mutex<HashMap<String, u32>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

unsafe fn connect_wmi_root() -> Option<IWbemServices> {
    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).ok()?;
    let ns = BSTR::from("ROOT\\WMI");
    let svc = locator
        .ConnectServer(&ns, &BSTR::new(), &BSTR::new(), &BSTR::new(), 0, &BSTR::new(), None)
        .ok()?;
    let _ = CoSetProxyBlanket(
        &svc,
        RPC_C_AUTHN_WINNT,
        RPC_C_AUTHZ_NONE,
        None,
        RPC_C_AUTHN_LEVEL_CALL,
        RPC_C_IMP_LEVEL_IMPERSONATE,
        None,
        EOAC_NONE,
    );
    Some(svc)
}

fn read_wmi_brightness() -> Vec<(String, u32)> {
    let mut results = Vec::new();
    unsafe {
        let Some(svc) = connect_wmi_root() else {
            return results;
        };
        let lang = BSTR::from("WQL");
        let query = BSTR::from("SELECT InstanceName, CurrentBrightness FROM WmiMonitorBrightness");
        let Ok(enumerator) = svc.ExecQuery(
            &lang,
            &query,
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
            None,
        ) else {
            return results;
        };

        let mut objs = [const { None }; 4];
        let mut returned = 0u32;
        if enumerator.Next(WBEM_INFINITE, &mut objs, &mut returned).is_ok() {
            for item in objs.iter().take(returned as usize) {
                if let Some(obj) = item {
                    let mut v_name = VARIANT::default();
                    let mut v_bright = VARIANT::default();
                    let name_ok = obj.Get(w!("InstanceName"), 0, &mut v_name, None, None).is_ok();
                    let br_ok = obj
                        .Get(w!("CurrentBrightness"), 0, &mut v_bright, None, None)
                        .is_ok();
                    if name_ok && br_ok {
                        let instance = v_name.to_string();
                        let val = variant_to_u32(&v_bright).unwrap_or(50).min(100);
                        results.push((instance, val));
                    }
                }
            }
        }
    }
    results
}

fn set_wmi_brightness(instance_name: &str, brightness: u32) -> bool {
    let level = brightness.min(100);
    unsafe {
        let Some(svc) = connect_wmi_root() else {
            return false;
        };
        let class_name = BSTR::from("WmiMonitorBrightnessMethods");
        let mut class_obj = None;
        if svc
            .GetObject(&class_name, Default::default(), None, Some(&mut class_obj), None)
            .is_err()
        {
            return false;
        }
        let Some(class_obj) = class_obj else {
            return false;
        };
        let mut in_params_def = None;
        if class_obj
            .GetMethod(w!("WmiSetBrightness"), 0, &mut in_params_def, std::ptr::null_mut())
            .is_err()
        {
            return false;
        }
        let Some(in_params_def) = in_params_def else {
            return false;
        };
        let Ok(in_params) = in_params_def.SpawnInstance(0) else {
            return false;
        };

        // WMI COM Put requires VT_I4 (i32) for uint32 method parameters; VT_UI4 causes WBEM_E_TYPE_MISMATCH.
        let mut v_timeout = VARIANT::from(0i32);
        if in_params.Put(w!("Timeout"), 0, &mut v_timeout, 0).is_err() {
            return false;
        }
        let mut v_level = VARIANT::from(level as u8);
        if in_params.Put(w!("Brightness"), 0, &mut v_level, 0).is_err() {
            let mut v_level_i32 = VARIANT::from(level as i32);
            if in_params
                .Put(w!("Brightness"), 0, &mut v_level_i32, 0)
                .is_err()
            {
                return false;
            }
        }

        // Resolve canonical __RELPATH from WmiMonitorBrightnessMethods for exact ExecMethod targeting.
        let mut resolved_relpath: Option<String> = None;
        let lang = BSTR::from("WQL");
        let query = BSTR::from("SELECT __RELPATH, InstanceName FROM WmiMonitorBrightnessMethods");
        if let Ok(enumerator) = svc.ExecQuery(
            &lang,
            &query,
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
            None,
        ) {
            let mut objs = [const { None }; 4];
            let mut returned = 0u32;
            if enumerator.Next(WBEM_INFINITE, &mut objs, &mut returned).is_ok() {
                let mut rows: Vec<(String, String)> = Vec::new();
                for item in objs.iter().take(returned as usize) {
                    if let Some(obj) = item {
                        let mut v_rel = VARIANT::default();
                        let mut v_inst = VARIANT::default();
                        let rel_ok = obj.Get(w!("__RELPATH"), 0, &mut v_rel, None, None).is_ok();
                        let inst_ok = obj
                            .Get(w!("InstanceName"), 0, &mut v_inst, None, None)
                            .is_ok();
                        if rel_ok && inst_ok {
                            rows.push((v_inst.to_string(), v_rel.to_string()));
                        }
                    }
                }
                if let Some((_, rel)) = rows
                    .iter()
                    .find(|(inst, _)| inst.eq_ignore_ascii_case(instance_name))
                {
                    resolved_relpath = Some(rel.clone());
                } else if rows.len() == 1 {
                    resolved_relpath = Some(rows[0].1.clone());
                }
            }
        }

        let obj_path = if let Some(rel) = resolved_relpath {
            BSTR::from(rel)
        } else {
            let escaped = instance_name.replace('\\', "\\\\");
            BSTR::from(format!(
                "WmiMonitorBrightnessMethods.InstanceName=\"{escaped}\""
            ))
        };
        let method = BSTR::from("WmiSetBrightness");
        let mut out_params = None;
        svc.ExecMethod(
            &obj_path,
            &method,
            Default::default(),
            None,
            &in_params,
            Some(&mut out_params),
            None,
        )
        .is_ok()
    }
}

fn variant_to_u32(v: &VARIANT) -> Option<u32> {
    if let Ok(x) = u32::try_from(v) {
        return Some(x);
    }
    if let Ok(x) = i32::try_from(v) {
        return Some(x.max(0) as u32);
    }
    v.to_string().trim().parse::<u32>().ok()
}

struct EnumMonitor {
    hmonitor: HMONITOR,
    device_name: String,
    is_primary: bool,
}

fn enum_monitors() -> Vec<EnumMonitor> {
    unsafe extern "system" fn cb(
        hmonitor: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        let list = &mut *(lparam.0 as *mut Vec<EnumMonitor>);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(hmonitor, &mut info.monitorInfo).as_bool() {
            let len = info
                .szDevice
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(info.szDevice.len());
            let device_name = String::from_utf16_lossy(&info.szDevice[..len]);
            let is_primary = (info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0;
            list.push(EnumMonitor {
                hmonitor,
                device_name,
                is_primary,
            });
        }
        BOOL(1)
    }
    let mut list = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(cb),
            LPARAM(&mut list as *mut Vec<EnumMonitor> as isize),
        );
    }
    list
}

fn apply_software_gamma(device_name: &str, pct: u32) -> bool {
    let clamped = pct.clamp(15, 100);
    let factor = clamped as f64 / 100.0;
    let wide: Vec<u16> = device_name
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut ramp = [0u16; 256 * 3];
    for i in 0..256 {
        let v = ((i as f64 * 256.0) * factor).round().clamp(0.0, 65535.0) as u16;
        ramp[i] = v;
        ramp[256 + i] = v;
        ramp[512 + i] = v;
    }
    unsafe {
        let hdc = CreateDCW(
            windows::core::PCWSTR::null(),
            windows::core::PCWSTR(wide.as_ptr()),
            windows::core::PCWSTR::null(),
            None,
        );
        if hdc.0.is_null() {
            return false;
        }
        let ok = SetDeviceGammaRamp(hdc, ramp.as_ptr() as *const _).as_bool();
        let _ = DeleteDC(hdc);
        ok
    }
}

pub fn list_monitors() -> Vec<MonitorBrightness> {
    let wmi_list = read_wmi_brightness();
    let monitors = enum_monitors();
    let mut out = Vec::new();
    let mut wmi_idx = 0usize;

    for (idx, m) in monitors.iter().enumerate() {
        let mut added = false;

        // Try DDC/CI physical monitor brightness for non-primary/external displays first.
        let mut count = 0u32;
        if unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(m.hmonitor, &mut count).is_ok() }
            && count > 0
        {
            let mut phys = vec![PHYSICAL_MONITOR::default(); count as usize];
            if unsafe { GetPhysicalMonitorsFromHMONITOR(m.hmonitor, &mut phys).is_ok() } {
                for (pi, pm) in phys.iter().enumerate() {
                    let mut current = 0u32;
                    let mut max_val = 100u32;
                    let ddcci_ok = unsafe {
                        GetVCPFeatureAndVCPFeatureReply(
                            pm.hPhysicalMonitor,
                            VCP_LUMINANCE,
                            None,
                            &mut current,
                            Some(&mut max_val),
                        ) != 0
                    };
                    if ddcci_ok && max_val > 0 {
                        let desc_arr = unsafe {
                            std::ptr::read_unaligned(std::ptr::addr_of!(
                                pm.szPhysicalMonitorDescription
                            ))
                        };
                        let desc_len = desc_arr
                            .iter()
                            .position(|&c| c == 0)
                            .unwrap_or(desc_arr.len());
                        let desc = String::from_utf16_lossy(&desc_arr[..desc_len])
                            .trim()
                            .to_string();
                        let label = if desc.is_empty() || desc == "Generic PnP Monitor" {
                            if m.is_primary {
                                format!("Màn hình chính ({})", idx + 1)
                            } else {
                                format!("Màn hình phụ ({})", idx + 1)
                            }
                        } else {
                            desc
                        };
                        let pct = ((current as f64 / max_val as f64) * 100.0).round() as u32;
                        out.push(MonitorBrightness {
                            id: format!("ddcci:{}:{}", m.device_name, pi),
                            name: label,
                            is_primary: m.is_primary,
                            brightness: pct.min(100),
                            method: "ddcci".to_string(),
                        });
                        added = true;
                    }
                }
                unsafe {
                    let _ = DestroyPhysicalMonitors(&phys);
                }
            }
        }

        // If WMI internal panel brightness is available, prefer fresh \\.\LCD reading for the built-in screen.
        if !added && wmi_idx < wmi_list.len() {
            let (ref inst, wmi_br) = wmi_list[wmi_idx];
            wmi_idx += 1;
            let br = lcd_panel_brightness(None).unwrap_or(wmi_br);
            out.push(MonitorBrightness {
                id: format!("wmi:{inst}"),
                name: if m.is_primary {
                    "Màn hình tích hợp (Laptop)".to_string()
                } else {
                    format!("Màn hình {}", idx + 1)
                },
                is_primary: m.is_primary,
                brightness: br,
                method: "wmi".to_string(),
            });
            added = true;
        } else if !added && m.is_primary {
            if let Some(br) = lcd_panel_brightness(None) {
                out.push(MonitorBrightness {
                    id: "wmi:lcd".to_string(),
                    name: "Màn hình tích hợp (Laptop)".to_string(),
                    is_primary: true,
                    brightness: br,
                    method: "wmi".to_string(),
                });
                added = true;
            }
        }

        if !added {
            let cached = software_brightness_cache()
                .lock()
                .ok()
                .and_then(|c| c.get(&m.device_name).copied())
                .unwrap_or(100);
            out.push(MonitorBrightness {
                id: format!("sw:{}", m.device_name),
                name: if m.is_primary {
                    "Màn hình chính".to_string()
                } else {
                    format!("Màn hình phụ {}", idx + 1)
                },
                is_primary: m.is_primary,
                brightness: cached,
                method: "software".to_string(),
            });
        }
    }

    // If WMI reported a panel that didn't map in the loop above, include it directly.
    while wmi_idx < wmi_list.len() {
        let (ref inst, br) = wmi_list[wmi_idx];
        wmi_idx += 1;
        out.push(MonitorBrightness {
            id: format!("wmi:{inst}"),
            name: "Màn hình tích hợp (Laptop)".to_string(),
            is_primary: true,
            brightness: br,
            method: "wmi".to_string(),
        });
    }

    out
}

pub fn set_monitor_brightness(id: &str, brightness: u32) -> bool {
    let pct = brightness.min(100);
    if let Some(inst) = id.strip_prefix("wmi:") {
        if lcd_panel_brightness(Some(pct)).is_some() {
            return true;
        }
        if inst == "lcd" {
            return false;
        }
        return set_wmi_brightness(inst, pct);
    }
    if let Some(rest) = id.strip_prefix("ddcci:") {
        let mut parts = rest.rsplitn(2, ':');
        let phys_idx = parts.next().and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
        let dev_name = parts.next().unwrap_or("");
        for m in enum_monitors() {
            if m.device_name == dev_name {
                let mut count = 0u32;
                if unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(m.hmonitor, &mut count).is_ok() }
                    && count > 0
                {
                    let mut phys = vec![PHYSICAL_MONITOR::default(); count as usize];
                    if unsafe { GetPhysicalMonitorsFromHMONITOR(m.hmonitor, &mut phys).is_ok() } {
                        let ok = phys
                            .get(phys_idx)
                            .map(|pm| unsafe {
                                SetVCPFeature(pm.hPhysicalMonitor, VCP_LUMINANCE, pct) != 0
                            })
                            .unwrap_or(false);
                        unsafe {
                            let _ = DestroyPhysicalMonitors(&phys);
                        }
                        if ok {
                            return true;
                        }
                    }
                }
            }
        }
        return false;
    }
    if let Some(dev_name) = id.strip_prefix("sw:") {
        let ok = apply_software_gamma(dev_name, pct);
        if ok {
            if let Ok(mut cache) = software_brightness_cache().lock() {
                cache.insert(dev_name.to_string(), pct);
            }
        }
        return ok;
    }
    false
}

pub fn set_all_brightness(brightness: u32) -> Vec<MonitorBrightness> {
    let list = list_monitors();
    for m in &list {
        let _ = set_monitor_brightness(&m.id, brightness);
    }
    list_monitors()
}

use crate::ipc::{AppAudioSession, AudioDevice, AudioSnapshot};
use crate::platform::apps::{extract_icon_data_uri, process_exe_path};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows::core::{GUID, HRESULT, Interface, PCWSTR};
use windows::Win32::Foundation::S_OK;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eCommunications, eConsole, eMultimedia, eRender, AudioSessionStateActive,
    AudioSessionStateInactive, DEVICE_STATE_ACTIVE, ERole, IAudioSessionControl2,
    IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ,
};

const CLSID_POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
const IID_IPOLICY_CONFIG: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);

#[repr(C)]
struct IPolicyConfigVtbl {
    query_interface: unsafe extern "system" fn(*mut std::ffi::c_void, *const GUID, *mut *mut std::ffi::c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32,
    release: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32,
    _get_mix_format: *const std::ffi::c_void,
    _get_device_format: *const std::ffi::c_void,
    _reset_device_format: *const std::ffi::c_void,
    _set_device_format: *const std::ffi::c_void,
    _get_processing_period: *const std::ffi::c_void,
    _set_processing_period: *const std::ffi::c_void,
    _get_share_mode: *const std::ffi::c_void,
    _set_share_mode: *const std::ffi::c_void,
    _get_property_value: *const std::ffi::c_void,
    _set_property_value: *const std::ffi::c_void,
    set_default_endpoint: unsafe extern "system" fn(*mut std::ffi::c_void, PCWSTR, ERole) -> HRESULT,
    _set_endpoint_visibility: *const std::ffi::c_void,
}

fn ensure_com() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

fn friendly_app_name(exe_path: &str) -> String {
    let stem = Path::new(exe_path)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "App".to_string());
    match stem.to_lowercase().as_str() {
        "msedge" => "Microsoft Edge".to_string(),
        "chrome" => "Google Chrome".to_string(),
        "firefox" => "Firefox".to_string(),
        "spotify" => "Spotify".to_string(),
        "discord" => "Discord".to_string(),
        "telegram" => "Telegram".to_string(),
        "zalo" => "Zalo".to_string(),
        "code" => "VS Code".to_string(),
        "vlc" => "VLC".to_string(),
        "wmplayer" => "Media Player".to_string(),
        _ => {
            let mut c = stem.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => stem,
            }
        }
    }
}

fn device_friendly_name(device: &windows::Win32::Media::Audio::IMMDevice) -> String {
    unsafe {
        if let Ok(store) = device.OpenPropertyStore(STGM_READ) {
            if let Ok(prop) = store.GetValue(&PKEY_Device_FriendlyName) {
                let s = prop.to_string();
                if !s.is_empty() {
                    return s;
                }
            }
        }
    }
    "Audio Output".to_string()
}

pub fn get_audio_snapshot() -> AudioSnapshot {
    ensure_com();
    unsafe {
        let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return AudioSnapshot {
                master_volume: 0,
                master_muted: false,
                default_device_name: "Unavailable".to_string(),
                devices: Vec::new(),
                sessions: Vec::new(),
            };
        };

        let default_device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok();
        let default_id = default_device
            .as_ref()
            .and_then(|d| d.GetId().ok())
            .map(|pw| {
                let s = pw.to_string().unwrap_or_default();
                CoTaskMemFree(Some(pw.0 as *const _));
                s
            })
            .unwrap_or_default();

        let (master_volume, master_muted, default_device_name) = if let Some(ref d) = default_device {
            let name = device_friendly_name(d);
            let vol_res: windows::core::Result<IAudioEndpointVolume> = d.Activate(CLSCTX_ALL, None);
            if let Ok(epv) = vol_res {
                let v = epv.GetMasterVolumeLevelScalar().unwrap_or(0.0);
                let m = epv.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                ((v.clamp(0.0, 1.0) * 100.0).round() as u32, m, name)
            } else {
                (0, false, name)
            }
        } else {
            (0, false, "No Output".to_string())
        };

        let mut devices = Vec::new();
        if let Ok(col) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) {
            let count = col.GetCount().unwrap_or(0);
            for i in 0..count {
                if let Ok(dev) = col.Item(i) {
                    let id = dev
                        .GetId()
                        .ok()
                        .map(|pw| {
                            let s = pw.to_string().unwrap_or_default();
                            CoTaskMemFree(Some(pw.0 as *const _));
                            s
                        })
                        .unwrap_or_default();
                    let name = device_friendly_name(&dev);
                    let is_default = !id.is_empty() && id == default_id;
                    devices.push(AudioDevice {
                        id,
                        name,
                        is_default,
                    });
                }
            }
        }

        // Per-app audio sessions grouped by PID (so browsers with multiple tabs show cleanly).
        let mut sessions_map: HashMap<u32, AppAudioSession> = HashMap::new();
        if let Some(ref d) = default_device {
            if let Ok(mgr) = d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) {
                if let Ok(enum_sess) = mgr.GetSessionEnumerator() {
                    let count = enum_sess.GetCount().unwrap_or(0);
                    for i in 0..count {
                        let Ok(ctrl) = enum_sess.GetSession(i) else {
                            continue;
                        };
                        let Ok(state) = ctrl.GetState() else {
                            continue;
                        };
                        if state != AudioSessionStateActive && state != AudioSessionStateInactive {
                            continue;
                        }
                        let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                            continue;
                        };
                        let pid = ctrl2.GetProcessId().unwrap_or(0);
                        if pid == 0 || pid == std::process::id() {
                            continue;
                        }
                        if ctrl2.IsSystemSoundsSession() == S_OK {
                            continue;
                        }
                        let Ok(simple) = ctrl.cast::<ISimpleAudioVolume>() else {
                            continue;
                        };
                        let vol = (simple.GetMasterVolume().unwrap_or(1.0).clamp(0.0, 1.0) * 100.0)
                            .round() as u32;
                        let muted = simple.GetMute().map(|b| b.as_bool()).unwrap_or(false);

                        let exe_path = process_exe_path(pid).unwrap_or_default();
                        if exe_path.is_empty() {
                            continue;
                        }
                        // Deduplicate by PID preferring active session.
                        if sessions_map.contains_key(&pid) && state != AudioSessionStateActive {
                            continue;
                        }
                        let icon_data_uri = extract_icon_data_uri(&exe_path, None);
                        sessions_map.insert(
                            pid,
                            AppAudioSession {
                                id: format!("pid:{pid}"),
                                pid,
                                name: friendly_app_name(&exe_path),
                                exe_path,
                                icon_data_uri,
                                volume: vol,
                                muted,
                            },
                        );
                    }
                }
            }
        }

        let mut sessions: Vec<AppAudioSession> = sessions_map.into_values().collect();
        sessions.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));

        AudioSnapshot {
            master_volume,
            master_muted,
            default_device_name,
            devices,
            sessions,
        }
    }
}

pub fn get_master_volume_state() -> Option<(u32, bool)> {
    ensure_com();
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let dev = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        let epv: IAudioEndpointVolume = dev.Activate(CLSCTX_ALL, None).ok()?;
        let v = epv.GetMasterVolumeLevelScalar().ok()?;
        let m = epv.GetMute().map(|b| b.as_bool()).unwrap_or(false);
        Some(((v.clamp(0.0, 1.0) * 100.0).round() as u32, m))
    }
}

pub fn adjust_volume_clamped(current: u32, delta: i32) -> u32 {
    (current as i32 + delta).clamp(0, 100) as u32
}

#[derive(Debug, Clone, Copy)]
pub enum AudioSliderCmd {
    Master(u32),
    App(u32, u32),
}

/// Persistent-handle audio slider worker ported from Smooth: caches IMMDeviceEnumerator and
/// IAudioEndpointVolume so every drag step completes in <0.05ms without COM churn.
pub fn spawn_audio_worker() -> std::sync::mpsc::Sender<AudioSliderCmd> {
    let (tx, rx) = std::sync::mpsc::channel::<AudioSliderCmd>();
    std::thread::spawn(move || unsafe {
        ensure_com();
        let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return;
        };
        let mut open: Option<(IMMDevice, IAudioEndpointVolume, String)> = None;

        while let Ok(first) = rx.recv() {
            let mut master: Option<u32> = None;
            let mut apps: HashMap<u32, u32> = HashMap::new();
            for cmd in std::iter::once(first).chain(rx.try_iter()) {
                match cmd {
                    AudioSliderCmd::Master(v) => master = Some(v.min(100)),
                    AudioSliderCmd::App(pid, v) => {
                        apps.insert(pid, v.min(100));
                    }
                }
            }

            let current = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok();
            let id = current
                .as_ref()
                .and_then(|d| d.GetId().ok())
                .map(|pw| {
                    let s = pw.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(pw.0 as *const _));
                    s
                })
                .unwrap_or_default();

            if open.as_ref().map_or("", |o| o.2.as_str()) != id {
                open = None;
                if let Some(d) = current {
                    if let Ok(epv) = d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                        open = Some((d, epv, id));
                    }
                }
            }

            if let Some((ref dev, ref epv, _)) = open {
                if let Some(v) = master {
                    let scalar = (v as f32) / 100.0;
                    let _ = epv.SetMasterVolumeLevelScalar(scalar, std::ptr::null());
                    let _ = epv.SetMute(v == 0, std::ptr::null());
                }
                if !apps.is_empty() {
                    if let Ok(mgr) = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) {
                        if let Ok(enum_sess) = mgr.GetSessionEnumerator() {
                            let count = enum_sess.GetCount().unwrap_or(0);
                            for i in 0..count {
                                if let Ok(ctrl) = enum_sess.GetSession(i) {
                                    if let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() {
                                        if let Some(&vol) = apps.get(&ctrl2.GetProcessId().unwrap_or(0)) {
                                            if let Ok(simple) = ctrl.cast::<ISimpleAudioVolume>() {
                                                let scalar = (vol as f32) / 100.0;
                                                let _ = simple.SetMasterVolume(scalar, std::ptr::null());
                                                if vol > 0 {
                                                    let _ = simple.SetMute(false, std::ptr::null());
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    });
    tx
}

pub fn set_master_volume(volume: u32) -> bool {
    ensure_com();
    let scalar = (volume.min(100) as f32) / 100.0;
    unsafe {
        let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return false;
        };
        let Ok(dev) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) else {
            return false;
        };
        let Ok(epv) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) else {
            return false;
        };
        let ok = epv.SetMasterVolumeLevelScalar(scalar, std::ptr::null()).is_ok();
        if ok && volume > 0 {
            let _ = epv.SetMute(false, std::ptr::null());
        }
        ok
    }
}

pub fn set_master_mute(muted: bool) -> bool {
    ensure_com();
    unsafe {
        let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return false;
        };
        let Ok(dev) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) else {
            return false;
        };
        let Ok(epv) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) else {
            return false;
        };
        epv.SetMute(muted, std::ptr::null()).is_ok()
    }
}

pub fn set_default_output_device(device_id: &str) -> bool {
    ensure_com();
    let wide: Vec<u16> = OsStr::new(device_id)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        // Instantiate PolicyConfigClient via IUnknown raw pointer and QI for IPolicyConfig.
        let Ok(unknown): windows::core::Result<windows::core::IUnknown> =
            CoCreateInstance(&CLSID_POLICY_CONFIG_CLIENT, None, CLSCTX_ALL)
        else {
            return false;
        };
        let mut policy_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
        let hr = unknown.query(&IID_IPOLICY_CONFIG, &mut policy_ptr);
        if hr.is_err() || policy_ptr.is_null() {
            return false;
        }
        let vtbl = *(policy_ptr as *const *const IPolicyConfigVtbl);
        let mut ok = false;
        for role in [eConsole, eMultimedia, eCommunications] {
            let res = ((*vtbl).set_default_endpoint)(policy_ptr, PCWSTR(wide.as_ptr()), role);
            if res.is_ok() {
                ok = true;
            }
        }
        ((*vtbl).release)(policy_ptr);
        ok
    }
}

pub fn set_app_mute(pid: u32, muted: bool) -> bool {
    ensure_com();
    let mut updated = false;
    unsafe {
        let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return false;
        };
        let Ok(dev) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) else {
            return false;
        };
        let Ok(mgr) = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
            return false;
        };
        let Ok(enum_sess) = mgr.GetSessionEnumerator() else {
            return false;
        };
        let count = enum_sess.GetCount().unwrap_or(0);
        for i in 0..count {
            if let Ok(ctrl) = enum_sess.GetSession(i) {
                if let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() {
                    if ctrl2.GetProcessId().unwrap_or(0) == pid {
                        if let Ok(simple) = ctrl.cast::<ISimpleAudioVolume>() {
                            if simple.SetMute(muted, std::ptr::null()).is_ok() {
                                updated = true;
                            }
                        }
                    }
                }
            }
        }
    }
    updated
}

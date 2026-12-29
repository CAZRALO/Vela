use crate::ipc::TelemetrySnapshot;
use std::collections::VecDeque;
use std::ffi::{c_char, c_int, c_uint, c_void, CStr};
use std::time::Instant;
use sysinfo::{Components, Disks, System};
use windows::core::{w, BSTR};
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CLSCTX_INPROC_SERVER,
    COINIT_MULTITHREADED, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::System::Wmi::{
    IWbemLocator, IWbemServices, WbemLocator, WBEM_FLAG_FORWARD_ONLY,
    WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_INFINITE,
};

const RPC_C_AUTHN_WINNT: u32 = 10;
const RPC_C_AUTHZ_NONE: u32 = 0;

const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;
const IF_TYPE_TUNNEL: u32 = 131;
const HISTORY_LEN: usize = 60;

#[repr(C)]
struct NvmlUtilization {
    gpu: c_uint,
    memory: c_uint,
}

#[repr(C)]
struct NvmlMemory {
    total: u64,
    free: u64,
    used: u64,
}

type FnNvmlInit = unsafe extern "C" fn() -> c_int;
type FnNvmlShutdown = unsafe extern "C" fn() -> c_int;
type FnNvmlGetHandle = unsafe extern "C" fn(c_uint, *mut *mut c_void) -> c_int;
type FnNvmlGetName = unsafe extern "C" fn(*mut c_void, *mut c_char, c_uint) -> c_int;
type FnNvmlGetUtil = unsafe extern "C" fn(*mut c_void, *mut NvmlUtilization) -> c_int;
type FnNvmlGetTemp = unsafe extern "C" fn(*mut c_void, c_int, *mut c_uint) -> c_int;
type FnNvmlGetMem = unsafe extern "C" fn(*mut c_void, *mut NvmlMemory) -> c_int;

struct NvmlReader {
    module: HMODULE,
    device: *mut c_void,
    name: String,
    fn_shutdown: Option<FnNvmlShutdown>,
    fn_util: Option<FnNvmlGetUtil>,
    fn_temp: Option<FnNvmlGetTemp>,
    fn_mem: Option<FnNvmlGetMem>,
}

unsafe impl Send for NvmlReader {}

impl NvmlReader {
    fn try_load() -> Option<Self> {
        unsafe {
            let module = LoadLibraryW(w!("nvml.dll")).ok()?;
            let init_sym = GetProcAddress(module, windows::core::s!("nvmlInit_v2"))?;
            let fn_init: FnNvmlInit = std::mem::transmute(init_sym);
            if fn_init() != 0 {
                let _ = FreeLibrary(module);
                return None;
            }
            let shutdown_sym = GetProcAddress(module, windows::core::s!("nvmlShutdown"));
            let fn_shutdown: Option<FnNvmlShutdown> =
                shutdown_sym.map(|p| std::mem::transmute(p));

            let handle_sym =
                GetProcAddress(module, windows::core::s!("nvmlDeviceGetHandleByIndex_v2"));
            let mut device: *mut c_void = std::ptr::null_mut();
            if let Some(p) = handle_sym {
                let fn_get: FnNvmlGetHandle = std::mem::transmute(p);
                if fn_get(0, &mut device) != 0 || device.is_null() {
                    if let Some(sd) = fn_shutdown {
                        sd();
                    }
                    let _ = FreeLibrary(module);
                    return None;
                }
            } else {
                if let Some(sd) = fn_shutdown {
                    sd();
                }
                let _ = FreeLibrary(module);
                return None;
            }

            let mut name = String::from("NVIDIA GPU");
            if let Some(p) = GetProcAddress(module, windows::core::s!("nvmlDeviceGetName")) {
                let fn_name: FnNvmlGetName = std::mem::transmute(p);
                let mut buf = [0i8; 128];
                if fn_name(device, buf.as_mut_ptr(), buf.len() as u32) == 0 {
                    name = CStr::from_ptr(buf.as_ptr())
                        .to_string_lossy()
                        .trim()
                        .to_string();
                }
            }

            let fn_util: Option<FnNvmlGetUtil> =
                GetProcAddress(module, windows::core::s!("nvmlDeviceGetUtilizationRates"))
                    .map(|p| std::mem::transmute(p));
            let fn_temp: Option<FnNvmlGetTemp> =
                GetProcAddress(module, windows::core::s!("nvmlDeviceGetTemperature"))
                    .map(|p| std::mem::transmute(p));
            let fn_mem: Option<FnNvmlGetMem> =
                GetProcAddress(module, windows::core::s!("nvmlDeviceGetMemoryInfo"))
                    .map(|p| std::mem::transmute(p));

            Some(Self {
                module,
                device,
                name,
                fn_shutdown,
                fn_util,
                fn_temp,
                fn_mem,
            })
        }
    }

    fn read(&self) -> (Option<f32>, Option<f32>, Option<u64>, Option<u64>) {
        unsafe {
            let gpu_pct = self.fn_util.and_then(|f| {
                let mut u = NvmlUtilization { gpu: 0, memory: 0 };
                if f(self.device, &mut u) == 0 {
                    Some(u.gpu as f32)
                } else {
                    None
                }
            });
            let temp = self.fn_temp.and_then(|f| {
                let mut t: c_uint = 0;
                // 0 == NVML_TEMPERATURE_GPU
                if f(self.device, 0, &mut t) == 0 {
                    Some(t as f32)
                } else {
                    None
                }
            });
            let (vram_used, vram_total) = self
                .fn_mem
                .and_then(|f| {
                    let mut m = NvmlMemory {
                        total: 0,
                        free: 0,
                        used: 0,
                    };
                    if f(self.device, &mut m) == 0 {
                        Some((Some(m.used / (1024 * 1024)), Some(m.total / (1024 * 1024))))
                    } else {
                        None
                    }
                })
                .unwrap_or((None, None));
            (gpu_pct, temp, vram_used, vram_total)
        }
    }
}

impl Drop for NvmlReader {
    fn drop(&mut self) {
        unsafe {
            if let Some(sd) = self.fn_shutdown {
                sd();
            }
            let _ = FreeLibrary(self.module);
        }
    }
}

fn detect_dxgi_gpu_name() -> String {
    unsafe {
        let Ok(factory): windows::core::Result<IDXGIFactory1> = CreateDXGIFactory1() else {
            return "GPU".to_string();
        };
        let mut best_name = String::from("GPU");
        let mut best_mem = 0usize;
        let mut idx = 0u32;
        while let Ok(adapter) = factory.EnumAdapters1(idx) {
            if let Ok(desc) = adapter.GetDesc1() {
                let len = desc
                    .Description
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(desc.Description.len());
                let name = String::from_utf16_lossy(&desc.Description[..len])
                    .trim()
                    .to_string();
                let lower = name.to_lowercase();
                if !lower.contains("microsoft basic")
                    && !lower.contains("virtual")
                    && desc.DedicatedVideoMemory >= best_mem
                {
                    best_mem = desc.DedicatedVideoMemory;
                    best_name = name;
                }
            }
            idx += 1;
        }
        best_name
    }
}

fn read_network_totals() -> (u64, u64, String) {
    unsafe {
        let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        let err = GetIfTable2(&mut table);
        if err.is_err() || table.is_null() {
            return (0, 0, "Network".to_string());
        }
        let count = (*table).NumEntries as usize;
        let rows: &[MIB_IF_ROW2] = std::slice::from_raw_parts((*table).Table.as_ptr(), count);

        let mut total_rx = 0u64;
        let mut total_tx = 0u64;
        let mut best_rx = 0u64;
        let mut adapter_name = String::from("Network");

        for row in rows {
            if row.OperStatus != IfOperStatusUp {
                continue;
            }
            if row.Type == IF_TYPE_SOFTWARE_LOOPBACK || row.Type == IF_TYPE_TUNNEL {
                continue;
            }
            // Skip pseudo/filter interfaces that mirror physical traffic.
            let desc_len = row
                .Description
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(row.Description.len());
            let desc = String::from_utf16_lossy(&row.Description[..desc_len]);
            let lower = desc.to_lowercase();
            if lower.contains("qos")
                || lower.contains("wfp")
                || lower.contains("filter")
                || lower.contains("npcap")
                || lower.contains("virtual")
                || lower.contains("loopback")
            {
                continue;
            }

            let rx = row.InOctets;
            let tx = row.OutOctets;
            total_rx = total_rx.saturating_add(rx);
            total_tx = total_tx.saturating_add(tx);
            if rx >= best_rx {
                best_rx = rx;
                let alias_len = row
                    .Alias
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(row.Alias.len());
                let alias = String::from_utf16_lossy(&row.Alias[..alias_len])
                    .trim()
                    .to_string();
                adapter_name = if !alias.is_empty() { alias } else { desc };
            }
        }
        FreeMibTable(table as *const c_void);
        (total_rx, total_tx, adapter_name)
    }
}

fn connect_wmi_ns(namespace: &str) -> Option<IWbemServices> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let locator: IWbemLocator =
            CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).ok()?;
        let ns = BSTR::from(namespace);
        let svc = locator
            .ConnectServer(
                &ns,
                &BSTR::new(),
                &BSTR::new(),
                &BSTR::new(),
                0,
                &BSTR::new(),
                None,
            )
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
}

fn variant_to_f32(v: &VARIANT) -> Option<f32> {
    if let Ok(x) = f64::try_from(v) {
        return Some(x as f32);
    }
    if let Ok(x) = i32::try_from(v) {
        return Some(x as f32);
    }
    if let Ok(x) = u32::try_from(v) {
        return Some(x as f32);
    }
    v.to_string().trim().parse::<f32>().ok()
}

fn read_lhm_cpu_temp(namespace: &str) -> Option<f32> {
    unsafe {
        let svc = connect_wmi_ns(namespace)?;
        let lang = BSTR::from("WQL");
        let query = BSTR::from("SELECT Name, Value FROM Sensor WHERE SensorType='Temperature'");
        let enumerator = svc
            .ExecQuery(
                &lang,
                &query,
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            )
            .ok()?;
        let mut best: Option<f32> = None;
        loop {
            let mut objs = [const { None }; 8];
            let mut returned = 0u32;
            if enumerator
                .Next(WBEM_INFINITE, &mut objs, &mut returned)
                .is_err()
                || returned == 0
            {
                break;
            }
            for item in objs.iter().take(returned as usize) {
                if let Some(obj) = item {
                    let mut v_name = VARIANT::default();
                    let mut v_val = VARIANT::default();
                    if obj.Get(w!("Name"), 0, &mut v_name, None, None).is_ok()
                        && obj.Get(w!("Value"), 0, &mut v_val, None, None).is_ok()
                    {
                        let n = v_name.to_string().to_lowercase();
                        if n.contains("cpu") || n.contains("package") || n.contains("core") || n.contains("tctl") || n.contains("tdie") {
                            if let Some(val) = variant_to_f32(&v_val) {
                                if (10.0..120.0).contains(&val) {
                                    // Prefer Package/Tctl/Tdie over individual cores.
                                    if n.contains("package") || n.contains("tctl") || n.contains("tdie") {
                                        return Some(val);
                                    }
                                    best = Some(best.map(|b| b.max(val)).unwrap_or(val));
                                }
                            }
                        }
                    }
                }
            }
        }
        best
    }
}

fn read_acpi_cpu_temp() -> Option<f32> {
    unsafe {
        let svc = connect_wmi_ns("ROOT\\WMI")?;
        let lang = BSTR::from("WQL");
        let query = BSTR::from("SELECT CurrentTemperature FROM MSAcpi_ThermalZoneTemperature");
        let enumerator = svc
            .ExecQuery(
                &lang,
                &query,
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            )
            .ok()?;
        let mut objs = [const { None }; 4];
        let mut returned = 0u32;
        if enumerator
            .Next(WBEM_INFINITE, &mut objs, &mut returned)
            .is_ok()
        {
            for item in objs.iter().take(returned as usize) {
                if let Some(obj) = item {
                    let mut v_temp = VARIANT::default();
                    if obj
                        .Get(w!("CurrentTemperature"), 0, &mut v_temp, None, None)
                        .is_ok()
                    {
                        if let Some(raw) = variant_to_f32(&v_temp) {
                            let c = (raw - 2732.0) / 10.0;
                            if (10.0..120.0).contains(&c) {
                                return Some((c * 10.0).round() / 10.0);
                            }
                        }
                    }
                }
            }
        }
        None
    }
}

fn read_lenovo_cpu_temp() -> Option<f32> {
    unsafe {
        let svc = connect_wmi_ns("ROOT\\WMI")?;
        let lang = BSTR::from("WQL");
        let query = BSTR::from("SELECT * FROM LENOVO_GAMEZONE_DATA");
        let enumerator = svc
            .ExecQuery(
                &lang,
                &query,
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            )
            .ok()?;
        let mut objs = [const { None }; 1];
        let mut returned = 0u32;
        if enumerator
            .Next(WBEM_INFINITE, &mut objs, &mut returned)
            .is_ok()
            && returned > 0
        {
            if let Some(obj) = &objs[0] {
                let mut v_path = VARIANT::default();
                if obj.Get(w!("__RELPATH"), 0, &mut v_path, None, None).is_ok() {
                    let obj_path = BSTR::from(v_path.to_string());
                    let method = BSTR::from("GetCPUTemp");
                    let mut out = None;
                    if svc
                        .ExecMethod(
                            &obj_path,
                            &method,
                            Default::default(),
                            None,
                            None,
                            Some(&mut out),
                            None,
                        )
                        .is_ok()
                    {
                        if let Some(out_obj) = out {
                            let mut v_data = VARIANT::default();
                            if out_obj.Get(w!("Data"), 0, &mut v_data, None, None).is_ok() {
                                if let Some(c) = variant_to_f32(&v_data) {
                                    if (10.0..120.0).contains(&c) {
                                        return Some(c);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        None
    }
}

fn read_wmi_cpu_temp_fallback() -> Option<f32> {
    // 1. LibreHardwareMonitor / OpenHardwareMonitor (works WITHOUT Admin when running).
    if let Some(t) = read_lhm_cpu_temp("ROOT\\LibreHardwareMonitor") {
        return Some(t);
    }
    if let Some(t) = read_lhm_cpu_temp("ROOT\\OpenHardwareMonitor") {
        return Some(t);
    }
    // 2. Lenovo Legion GameZone WMI (works when elevated).
    if let Some(t) = read_lenovo_cpu_temp() {
        return Some(t);
    }
    // 3. Standard ACPI Thermal Zone WMI (works when elevated).
    read_acpi_cpu_temp()
}

pub struct TelemetryEngine {
    sys: System,
    disks: Disks,
    components: Components,
    nvml: Option<NvmlReader>,
    fallback_gpu_name: String,
    prev_rx: u64,
    prev_tx: u64,
    start_rx: u64,
    start_tx: u64,
    prev_disk_r: u64,
    prev_disk_w: u64,
    last_time: Instant,
    last_wmi_temp_check: Instant,
    cached_wmi_cpu_temp: Option<f32>,
    net_down_hist: VecDeque<u64>,
    net_up_hist: VecDeque<u64>,
    cpu_hist: VecDeque<f32>,
    gpu_hist: VecDeque<f32>,
}

impl TelemetryEngine {
    pub fn new() -> Self {
        let mut sys = System::new().expect("sysinfo System::new");
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        let disks = Disks::new_with_refreshed_list().expect("sysinfo Disks");
        let components = Components::new_with_refreshed_list().expect("sysinfo Components");
        let nvml = NvmlReader::try_load();
        let fallback_gpu_name = if nvml.is_none() {
            detect_dxgi_gpu_name()
        } else {
            String::new()
        };
        let (rx, tx, _) = read_network_totals();
        let (dr, dw) = sum_disk_io(&disks);

        Self {
            sys,
            disks,
            components,
            nvml,
            fallback_gpu_name,
            prev_rx: rx,
            prev_tx: tx,
            start_rx: rx,
            start_tx: tx,
            prev_disk_r: dr,
            prev_disk_w: dw,
            last_time: Instant::now(),
            last_wmi_temp_check: Instant::now() - std::time::Duration::from_secs(10),
            cached_wmi_cpu_temp: None,
            net_down_hist: VecDeque::from(vec![0u64; HISTORY_LEN]),
            net_up_hist: VecDeque::from(vec![0u64; HISTORY_LEN]),
            cpu_hist: VecDeque::from(vec![0.0f32; HISTORY_LEN]),
            gpu_hist: VecDeque::from(vec![0.0f32; HISTORY_LEN]),
        }
    }

    pub fn sample(&mut self) -> TelemetrySnapshot {
        let now = Instant::now();
        let dt = now.duration_since(self.last_time).as_secs_f64().max(0.25);
        self.last_time = now;

        self.sys.refresh_cpu_usage();
        self.sys.refresh_memory();
        self.disks.refresh(false);
        self.components.refresh(false);

        let (rx, tx, adapter) = read_network_totals();
        let rx_delta = rx.saturating_sub(self.prev_rx);
        let tx_delta = tx.saturating_sub(self.prev_tx);
        self.prev_rx = rx;
        self.prev_tx = tx;
        let net_down_bps = (rx_delta as f64 / dt) as u64;
        let net_up_bps = (tx_delta as f64 / dt) as u64;

        let (dr, dw) = sum_disk_io(&self.disks);
        let disk_read_bps = (dr.saturating_sub(self.prev_disk_r) as f64 / dt) as u64;
        let disk_write_bps = (dw.saturating_sub(self.prev_disk_w) as f64 / dt) as u64;
        self.prev_disk_r = dr;
        self.prev_disk_w = dw;

        let cpu_pct = self.sys.global_cpu_usage().clamp(0.0, 100.0);
        let ram_total_gb = self.sys.total_memory() as f32 / (1024.0 * 1024.0 * 1024.0);
        let ram_used_gb = self.sys.used_memory() as f32 / (1024.0 * 1024.0 * 1024.0);
        let ram_pct = if ram_total_gb > 0.0 {
            (ram_used_gb / ram_total_gb * 100.0).clamp(0.0, 100.0)
        } else {
            0.0
        };

        let sysinfo_cpu_temp = self
            .components
            .iter()
            .filter_map(|c| {
                let label = c.label().to_lowercase();
                let t = c.temperature()?;
                if t > 5.0 && t < 120.0 && (label.contains("cpu") || label.contains("core") || label.contains("package") || label.contains("thermal")) {
                    Some(t)
                } else {
                    None
                }
            })
            .next();

        let cpu_temp_c = if sysinfo_cpu_temp.is_some() {
            sysinfo_cpu_temp
        } else {
            // Re-probe WMI thermal providers at most every 3 seconds to stay lightweight.
            if self.last_wmi_temp_check.elapsed().as_secs() >= 3 {
                self.last_wmi_temp_check = Instant::now();
                self.cached_wmi_cpu_temp = read_wmi_cpu_temp_fallback();
            }
            self.cached_wmi_cpu_temp
        };

        let (gpu_name, gpu_pct, gpu_temp_c, gpu_vram_used_mb, gpu_vram_total_mb) =
            if let Some(ref nvml) = self.nvml {
                let (p, t, u, tot) = nvml.read();
                (nvml.name.clone(), p, t, u, tot)
            } else {
                (self.fallback_gpu_name.clone(), None, None, None, None)
            };

        push_hist(&mut self.net_down_hist, net_down_bps);
        push_hist(&mut self.net_up_hist, net_up_bps);
        push_hist(&mut self.cpu_hist, cpu_pct);
        push_hist(&mut self.gpu_hist, gpu_pct.unwrap_or(0.0));

        TelemetrySnapshot {
            net_down_bps,
            net_up_bps,
            net_total_down: rx.saturating_sub(self.start_rx),
            net_total_up: tx.saturating_sub(self.start_tx),
            net_adapter: adapter,
            cpu_pct: (cpu_pct * 10.0).round() / 10.0,
            cpu_temp_c,
            ram_used_gb: (ram_used_gb * 10.0).round() / 10.0,
            ram_total_gb: (ram_total_gb * 10.0).round() / 10.0,
            ram_pct: (ram_pct * 10.0).round() / 10.0,
            gpu_name,
            gpu_pct,
            gpu_temp_c,
            gpu_vram_used_mb,
            gpu_vram_total_mb,
            disk_read_bps,
            disk_write_bps,
            net_down_hist: self.net_down_hist.iter().copied().collect(),
            net_up_hist: self.net_up_hist.iter().copied().collect(),
            cpu_hist: self.cpu_hist.iter().copied().collect(),
            gpu_hist: self.gpu_hist.iter().copied().collect(),
        }
    }
}

fn sum_disk_io(disks: &Disks) -> (u64, u64) {
    let mut r = 0u64;
    let mut w = 0u64;
    for d in disks.iter() {
        let u = d.usage();
        r = r.saturating_add(u.total_read_bytes);
        w = w.saturating_add(u.total_written_bytes);
    }
    (r, w)
}

pub fn push_hist<T>(buf: &mut VecDeque<T>, val: T) {
    if buf.len() >= HISTORY_LEN {
        buf.pop_front();
    }
    buf.push_back(val);
}

#[cfg(test)]
pub fn format_speed(bps: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bps as f64;
    if b >= GB {
        format!("{:.1} GB/s", b / GB)
    } else if b >= MB {
        format!("{:.1} MB/s", b / MB)
    } else if b >= KB {
        format!("{:.0} KB/s", b / KB)
    } else {
        format!("{} B/s", bps)
    }
}

#[cfg(test)]
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{} B", bytes)
    }
}

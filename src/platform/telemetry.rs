use crate::ipc::TelemetrySnapshot;
use std::collections::VecDeque;
use std::ffi::{c_char, c_int, c_uint, c_void, CStr};
use std::time::Instant;
use sysinfo::{Components, Disks, System};
use windows::core::{w, BSTR};
use windows::Win32::Foundation::{CloseHandle, FreeLibrary, HMODULE};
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
use windows::Win32::System::Memory::{
    MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, FILE_MAP_READ,
};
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
type FnNvmlGetClock = unsafe extern "C" fn(*mut c_void, c_int, *mut c_uint) -> c_int;
type FnNvmlGetMem = unsafe extern "C" fn(*mut c_void, *mut NvmlMemory) -> c_int;

struct NvmlReader {
    module: HMODULE,
    device: *mut c_void,
    name: String,
    fn_shutdown: Option<FnNvmlShutdown>,
    fn_util: Option<FnNvmlGetUtil>,
    fn_temp: Option<FnNvmlGetTemp>,
    fn_clock: Option<FnNvmlGetClock>,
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
            let fn_clock: Option<FnNvmlGetClock> =
                GetProcAddress(module, windows::core::s!("nvmlDeviceGetClockInfo"))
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
                fn_clock,
                fn_mem,
            })
        }
    }

    fn read(&self) -> (Option<f32>, Option<f32>, Option<u32>, Option<u64>, Option<u64>) {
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
            let clock_mhz = self.fn_clock.and_then(|f| {
                let mut mhz: c_uint = 0;
                // 0 == NVML_CLOCK_GRAPHICS
                if f(self.device, 0, &mut mhz) == 0 && (50..=5_000).contains(&mhz) {
                    Some(mhz)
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
            (gpu_pct, temp, clock_mhz, vram_used, vram_total)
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
        let mut objs = [const { None }; 8];
        let mut returned = 0u32;
        let mut best: Option<f32> = None;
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
                                let rounded = (c * 10.0).round() / 10.0;
                                best = Some(best.map(|b| b.max(rounded)).unwrap_or(rounded));
                            }
                        }
                    }
                }
            }
        }
        best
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

pub(crate) fn compute_effective_freq_mhz(
    actual_mhz: Option<u32>,
    proc_freq_mhz: Option<u32>,
    pct_perf: Option<u32>,
) -> Option<u32> {
    if let Some(a) = actual_mhz {
        if (200..=10_000).contains(&a) {
            return Some(a);
        }
    }
    let base = proc_freq_mhz.filter(|&f| (200..=10_000).contains(&f))?;
    // On older Windows builds without ActualFrequency, ProcessorFrequency is base clock;
    // scale up only during boost (>100%) to avoid double-multiplying current P-state clocks.
    if let Some(p) = pct_perf {
        if p > 100 && p <= 400 {
            let scaled = (base as u64 * p as u64 / 100) as u32;
            return Some(scaled.clamp(200, 10_000));
        }
    }
    Some(base)
}

fn read_wmi_cpu_freq_mhz() -> Option<u32> {
    unsafe {
        let svc = connect_wmi_ns("ROOT\\CIMV2")?;
        let lang = BSTR::from("WQL");
        let query = BSTR::from(
            "SELECT ActualFrequency, ProcessorFrequency, PercentProcessorPerformance FROM Win32_PerfFormattedData_Counters_ProcessorInformation WHERE Name='_Total'",
        );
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
                let mut v_actual = VARIANT::default();
                let mut v_freq = VARIANT::default();
                let mut v_perf = VARIANT::default();
                let actual = obj
                    .Get(w!("ActualFrequency"), 0, &mut v_actual, None, None)
                    .ok()
                    .and_then(|_| variant_to_f32(&v_actual))
                    .map(|x| x.round() as u32);
                let proc_freq = obj
                    .Get(w!("ProcessorFrequency"), 0, &mut v_freq, None, None)
                    .ok()
                    .and_then(|_| variant_to_f32(&v_freq))
                    .map(|x| x.round() as u32);
                let pct_perf = obj
                    .Get(w!("PercentProcessorPerformance"), 0, &mut v_perf, None, None)
                    .ok()
                    .and_then(|_| variant_to_f32(&v_perf))
                    .map(|x| x.round() as u32);
                return compute_effective_freq_mhz(actual, proc_freq, pct_perf);
            }
        }
        None
    }
}

fn read_wmi_disk_pct() -> Option<f32> {
    unsafe {
        let svc = connect_wmi_ns("ROOT\\CIMV2")?;
        let lang = BSTR::from("WQL");
        let query = BSTR::from(
            "SELECT PercentDiskTime FROM Win32_PerfFormattedData_PerfDisk_PhysicalDisk WHERE Name='_Total'",
        );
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
                let mut v = VARIANT::default();
                if obj.Get(w!("PercentDiskTime"), 0, &mut v, None, None).is_ok() {
                    if let Some(p) = variant_to_f32(&v) {
                        return Some(p.clamp(0.0, 100.0));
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

pub(crate) fn calc_disk_util_from_idle(idle_pct: f64) -> f32 {
    // TrafficMonitor DiskUsage.cpp: NVMe/RAID multi-queue disks can report % Idle Time > 100%.
    let clamped_idle = idle_pct.clamp(0.0, 100.0);
    (100.0 - clamped_idle) as f32
}

pub(crate) fn calc_cpu_freq_from_perf(pct_perf: f64, max_mhz: u32) -> Option<u32> {
    if max_mhz < 200 || pct_perf <= 0.0 || !pct_perf.is_finite() {
        return None;
    }
    let mhz = (pct_perf / 100.0 * max_mhz as f64).round() as u32;
    (200..=10_000).contains(&mhz).then_some(mhz)
}

pub(crate) fn calc_gpu_util_by_engine(samples: &[(&str, f64)]) -> Option<f32> {
    if samples.is_empty() {
        return None;
    }
    // TrafficMonitor GpuUsage.cpp (matches Windows Task Manager):
    // sum utilization per engine type (suffix after last '_') and take the max engine.
    let mut totals: std::collections::HashMap<&str, f64> = std::collections::HashMap::new();
    for &(name, val) in samples {
        if !val.is_finite() || val < 0.0 {
            continue;
        }
        let eng = name.rsplit('_').next().unwrap_or(name);
        *totals.entry(eng).or_insert(0.0) += val;
    }
    let max_val = totals.into_values().fold(0.0f64, f64::max);
    Some(max_val.clamp(0.0, 100.0) as f32)
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct HwInfoReadings {
    pub cpu_temp_c: Option<f32>,
    pub cpu_freq_mhz: Option<u32>,
    pub gpu_temp_c: Option<f32>,
    pub gpu_freq_mhz: Option<u32>,
}

fn cstr_trim(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).trim().to_string()
}

pub(crate) fn parse_hwinfo_sm2(bytes: &[u8]) -> Option<HwInfoReadings> {
    // Official HWiNFO64 Shared Memory v2 header is 44 bytes; magic is "HWiS" (0x53695748).
    if bytes.len() < 44 {
        return None;
    }
    let sig = u32::from_le_bytes(bytes[0..4].try_into().ok()?);
    if sig != 0x5369_5748 {
        return None;
    }
    let reading_off = u32::from_le_bytes(bytes[32..36].try_into().ok()?) as usize;
    let reading_sz = u32::from_le_bytes(bytes[36..40].try_into().ok()?) as usize;
    let reading_cnt = u32::from_le_bytes(bytes[40..44].try_into().ok()?) as usize;
    if reading_sz < 292 || reading_cnt == 0 {
        return None;
    }

    let mut out = HwInfoReadings::default();
    let mut cpu_temp_best: Option<(u8, f32)> = None;
    let mut cpu_freq_best: Option<(u8, u32)> = None;
    let mut gpu_temp_best: Option<(u8, f32)> = None;
    let mut gpu_freq_best: Option<(u8, u32)> = None;

    for i in 0..reading_cnt.min(4096) {
        let base = reading_off.saturating_add(i.saturating_mul(reading_sz));
        let Some(rec) = bytes.get(base..base.saturating_add(reading_sz)) else {
            break;
        };
        let rtype = u32::from_le_bytes(rec[0..4].try_into().ok()?);
        let label = cstr_trim(&rec[12..140]).to_lowercase();
        let val = f64::from_le_bytes(rec[284..292].try_into().ok()?);
        if !val.is_finite() {
            continue;
        }
        match rtype {
            // 1 == SENSOR_TYPE_TEMP
            1 if (5.0..120.0).contains(&val) => {
                let t = val as f32;
                let cpu_prio = if label.contains("tctl/tdie") || label.contains("cpu package") {
                    3
                } else if label.contains("tdie") || label.contains("tctl") || label.contains("core average") {
                    2
                } else if label.contains("cpu") && !label.contains("fan") && !label.contains("gpu") {
                    1
                } else {
                    0
                };
                if cpu_prio > 0 && cpu_temp_best.is_none_or(|(p, _)| cpu_prio > p) {
                    cpu_temp_best = Some((cpu_prio, (t * 10.0).round() / 10.0));
                }
                let gpu_prio = if label == "gpu temperature" || label.contains("gpu core") {
                    3
                } else if label.contains("gpu") && !label.contains("hot spot") && !label.contains("memory") {
                    1
                } else {
                    0
                };
                if gpu_prio > 0 && gpu_temp_best.is_none_or(|(p, _)| gpu_prio > p) {
                    gpu_temp_best = Some((gpu_prio, (t * 10.0).round() / 10.0));
                }
            }
            // 6 == SENSOR_TYPE_CLOCK (MHz)
            6 if (50.0..=10_000.0).contains(&val) => {
                let mhz = val.round() as u32;
                let cpu_prio = if label.contains("average effective clock") || label.contains("core effective") {
                    3
                } else if label.contains("core 0 clock") || label.contains("core clock") {
                    2
                } else {
                    0
                };
                if cpu_prio > 0 && mhz >= 200 && cpu_freq_best.is_none_or(|(p, _)| cpu_prio > p) {
                    cpu_freq_best = Some((cpu_prio, mhz));
                }
                let gpu_prio = if label == "gpu clock" || label.contains("gpu core clock") {
                    3
                } else if label.contains("gpu clock") && !label.contains("memory") {
                    2
                } else {
                    0
                };
                if gpu_prio > 0 && mhz <= 5_000 && gpu_freq_best.is_none_or(|(p, _)| gpu_prio > p) {
                    gpu_freq_best = Some((gpu_prio, mhz));
                }
            }
            _ => {}
        }
    }
    out.cpu_temp_c = cpu_temp_best.map(|(_, v)| v);
    out.cpu_freq_mhz = cpu_freq_best.map(|(_, v)| v);
    out.gpu_temp_c = gpu_temp_best.map(|(_, v)| v);
    out.gpu_freq_mhz = gpu_freq_best.map(|(_, v)| v);
    Some(out)
}

fn read_hwinfo_sm2() -> Option<HwInfoReadings> {
    unsafe {
        let handle = OpenFileMappingW(FILE_MAP_READ.0, false, w!("Global\\HWiNFO_SENS_SM2")).ok()?;
        if handle.is_invalid() || handle.0.is_null() {
            return None;
        }
        let view = MapViewOfFile(handle, FILE_MAP_READ, 0, 0, 0);
        if view.Value.is_null() {
            let _ = CloseHandle(handle);
            return None;
        }
        // Read header to compute exact mapping length safely.
        let hdr = std::slice::from_raw_parts(view.Value as *const u8, 44);
        let sig = u32::from_le_bytes(hdr[0..4].try_into().unwrap_or([0; 4]));
        let result = if sig == 0x5369_5748 {
            let r_off = u32::from_le_bytes(hdr[32..36].try_into().unwrap_or([0; 4])) as usize;
            let r_sz = u32::from_le_bytes(hdr[36..40].try_into().unwrap_or([0; 4])) as usize;
            let r_cnt = u32::from_le_bytes(hdr[40..44].try_into().unwrap_or([0; 4])) as usize;
            let total = r_off
                .saturating_add(r_sz.saturating_mul(r_cnt.min(4096)))
                .max(44);
            let slice = std::slice::from_raw_parts(view.Value as *const u8, total);
            parse_hwinfo_sm2(slice)
        } else {
            None
        };
        let _ = UnmapViewOfFile(view);
        let _ = CloseHandle(handle);
        result
    }
}

// --- TrafficMonitor-style PDH engine (CPU Utility %, CPU Perf %, Disk Idle %, GPU Engine %) ---
const PDH_FMT_DOUBLE: u32 = 0x0000_0200;
const PDH_MORE_DATA: u32 = 0x8000_07D2;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct PdhFmtCounterValue {
    c_status: u32,
    _pad: u32,
    double_value: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PdhFmtCounterValueItemW {
    sz_name: *const u16,
    fmt_value: PdhFmtCounterValue,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ProcessorPowerInfo {
    number: u32,
    max_mhz: u32,
    current_mhz: u32,
    mhz_limit: u32,
    max_idle_state: u32,
    current_idle_state: u32,
}

type FnPdhOpenQueryW = unsafe extern "system" fn(*const u16, usize, *mut isize) -> u32;
type FnPdhAddEnglishCounterW = unsafe extern "system" fn(isize, *const u16, usize, *mut isize) -> u32;
type FnPdhCollectQueryData = unsafe extern "system" fn(isize) -> u32;
type FnPdhGetFormattedCounterValue =
    unsafe extern "system" fn(isize, u32, *mut u32, *mut PdhFmtCounterValue) -> u32;
type FnPdhGetFormattedCounterArrayW =
    unsafe extern "system" fn(isize, u32, *mut u32, *mut u32, *mut PdhFmtCounterValueItemW) -> u32;
type FnPdhCloseQuery = unsafe extern "system" fn(isize) -> u32;
type FnCallNtPowerInfo = unsafe extern "system" fn(u32, *const c_void, u32, *mut c_void, u32) -> u32;

fn read_max_cpu_mhz(logical_cpus: usize) -> u32 {
    if logical_cpus == 0 {
        return 0;
    }
    unsafe {
        let Ok(m) = LoadLibraryW(w!("powrprof.dll")) else {
            return 0;
        };
        let mut max_mhz = 0u32;
        if let Some(sym) = GetProcAddress(m, windows::core::s!("CallNtPowerInformation")) {
            let f: FnCallNtPowerInfo = std::mem::transmute(sym);
            let mut buf = vec![ProcessorPowerInfo::default(); logical_cpus];
            let byte_len = (buf.len() * std::mem::size_of::<ProcessorPowerInfo>()) as u32;
            // 11 == ProcessorInformation
            if f(11, std::ptr::null(), 0, buf.as_mut_ptr() as *mut c_void, byte_len) == 0 {
                for p in &buf {
                    max_mhz = max_mhz.max(p.max_mhz);
                }
            }
        }
        let _ = FreeLibrary(m);
        max_mhz
    }
}

struct PdhSample {
    cpu_util: Option<f32>,
    cpu_freq_mhz: Option<u32>,
    disk_pct: Option<f32>,
    gpu_pct: Option<f32>,
}

struct PdhMonitor {
    module: HMODULE,
    query: isize,
    c_cpu_util: isize,
    c_cpu_perf: isize,
    c_disk_idle: isize,
    c_gpu_eng: isize,
    max_cpu_mhz: u32,
    fn_collect: FnPdhCollectQueryData,
    fn_get_val: FnPdhGetFormattedCounterValue,
    fn_get_arr: FnPdhGetFormattedCounterArrayW,
    fn_close: FnPdhCloseQuery,
}

unsafe impl Send for PdhMonitor {}

impl PdhMonitor {
    fn try_new(logical_cpus: usize) -> Option<Self> {
        unsafe {
            let module = LoadLibraryW(w!("pdh.dll")).ok()?;
            let fn_open: FnPdhOpenQueryW =
                std::mem::transmute(GetProcAddress(module, windows::core::s!("PdhOpenQueryW"))?);
            let fn_add: FnPdhAddEnglishCounterW = std::mem::transmute(GetProcAddress(
                module,
                windows::core::s!("PdhAddEnglishCounterW"),
            )?);
            let fn_collect: FnPdhCollectQueryData = std::mem::transmute(GetProcAddress(
                module,
                windows::core::s!("PdhCollectQueryData"),
            )?);
            let fn_get_val: FnPdhGetFormattedCounterValue = std::mem::transmute(GetProcAddress(
                module,
                windows::core::s!("PdhGetFormattedCounterValue"),
            )?);
            let fn_get_arr: FnPdhGetFormattedCounterArrayW = std::mem::transmute(GetProcAddress(
                module,
                windows::core::s!("PdhGetFormattedCounterArrayW"),
            )?);
            let fn_close: FnPdhCloseQuery =
                std::mem::transmute(GetProcAddress(module, windows::core::s!("PdhCloseQuery"))?);

            let mut query: isize = 0;
            if fn_open(std::ptr::null(), 0, &mut query) != 0 || query == 0 {
                let _ = FreeLibrary(module);
                return None;
            }
            let add_one = |path: &windows::core::PCWSTR| -> isize {
                let mut h: isize = 0;
                if fn_add(query, path.as_ptr(), 0, &mut h) == 0 { h } else { 0 }
            };
            let c_cpu_util = add_one(&w!("\\Processor Information(_Total)\\% Processor Utility"));
            let c_cpu_perf = add_one(&w!("\\Processor Information(_Total)\\% Processor Performance"));
            let c_disk_idle = add_one(&w!("\\PhysicalDisk(_Total)\\% Idle Time"));
            let c_gpu_eng = add_one(&w!("\\GPU Engine(*)\\Utilization Percentage"));
            let _ = fn_collect(query);

            Some(Self {
                module,
                query,
                c_cpu_util,
                c_cpu_perf,
                c_disk_idle,
                c_gpu_eng,
                max_cpu_mhz: read_max_cpu_mhz(logical_cpus),
                fn_collect,
                fn_get_val,
                fn_get_arr,
                fn_close,
            })
        }
    }

    fn read_scalar(&self, counter: isize) -> Option<f64> {
        if counter == 0 {
            return None;
        }
        unsafe {
            let mut val = PdhFmtCounterValue::default();
            if (self.fn_get_val)(counter, PDH_FMT_DOUBLE, std::ptr::null_mut(), &mut val) == 0
                && val.double_value.is_finite()
            {
                Some(val.double_value)
            } else {
                None
            }
        }
    }

    fn read_gpu_pct(&self) -> Option<f32> {
        if self.c_gpu_eng == 0 {
            return None;
        }
        unsafe {
            let mut buf_sz = 0u32;
            let mut cnt = 0u32;
            let st = (self.fn_get_arr)(
                self.c_gpu_eng,
                PDH_FMT_DOUBLE,
                &mut buf_sz,
                &mut cnt,
                std::ptr::null_mut(),
            );
            if st != PDH_MORE_DATA || buf_sz == 0 {
                return None;
            }
            let item_sz = std::mem::size_of::<PdhFmtCounterValueItemW>();
            let n_slots = (buf_sz as usize + item_sz - 1) / item_sz;
            let mut buf = vec![0u64; (n_slots * item_sz + 7) / 8];
            let ptr = buf.as_mut_ptr() as *mut PdhFmtCounterValueItemW;
            if (self.fn_get_arr)(self.c_gpu_eng, PDH_FMT_DOUBLE, &mut buf_sz, &mut cnt, ptr) != 0 {
                return None;
            }
            let items = std::slice::from_raw_parts(ptr, cnt as usize);
            let mut owned: Vec<(String, f64)> = Vec::with_capacity(items.len());
            for it in items {
                if it.sz_name.is_null() {
                    continue;
                }
                let mut len = 0usize;
                while *it.sz_name.add(len) != 0 && len < 256 {
                    len += 1;
                }
                let name = String::from_utf16_lossy(std::slice::from_raw_parts(it.sz_name, len));
                owned.push((name, it.fmt_value.double_value));
            }
            let refs: Vec<(&str, f64)> = owned.iter().map(|(s, v)| (s.as_str(), *v)).collect();
            calc_gpu_util_by_engine(&refs)
        }
    }

    fn collect(&self, need_gpu: bool) -> PdhSample {
        unsafe {
            if (self.fn_collect)(self.query) != 0 {
                return PdhSample {
                    cpu_util: None,
                    cpu_freq_mhz: None,
                    disk_pct: None,
                    gpu_pct: None,
                };
            }
        }
        let cpu_util = self
            .read_scalar(self.c_cpu_util)
            .map(|v| v.clamp(0.0, 100.0) as f32);
        let cpu_freq_mhz = self
            .read_scalar(self.c_cpu_perf)
            .and_then(|v| calc_cpu_freq_from_perf(v, self.max_cpu_mhz));
        let disk_pct = self
            .read_scalar(self.c_disk_idle)
            .map(calc_disk_util_from_idle);
        let gpu_pct = if need_gpu { self.read_gpu_pct() } else { None };
        PdhSample {
            cpu_util,
            cpu_freq_mhz,
            disk_pct,
            gpu_pct,
        }
    }
}

impl Drop for PdhMonitor {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.fn_close)(self.query);
            let _ = FreeLibrary(self.module);
        }
    }
}

pub struct TelemetryEngine {
    sys: System,
    disks: Disks,
    components: Components,
    nvml: Option<NvmlReader>,
    pdh: Option<PdhMonitor>,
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
    last_wmi_freq_check: Instant,
    cached_wmi_cpu_freq: Option<u32>,
    last_wmi_disk_check: Instant,
    cached_wmi_disk_pct: Option<f32>,
    net_down_hist: VecDeque<u64>,
    net_up_hist: VecDeque<u64>,
    cpu_hist: VecDeque<f32>,
    gpu_hist: VecDeque<f32>,
}

impl TelemetryEngine {
    pub fn new() -> Self {
        let mut sys = System::new().expect("sysinfo System::new");
        sys.refresh_cpu_usage();
        sys.refresh_cpu_frequency();
        sys.refresh_memory();
        let disks = Disks::new_with_refreshed_list().expect("sysinfo Disks");
        let components = Components::new_with_refreshed_list().expect("sysinfo Components");
        let nvml = NvmlReader::try_load();
        let pdh = PdhMonitor::try_new(sys.cpus().len());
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
            pdh,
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
            last_wmi_freq_check: Instant::now() - std::time::Duration::from_secs(10),
            cached_wmi_cpu_freq: None,
            last_wmi_disk_check: Instant::now() - std::time::Duration::from_secs(10),
            cached_wmi_disk_pct: None,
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
        self.sys.refresh_cpu_frequency();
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

        // Single TrafficMonitor-style PDH collect refreshes CPU utility, CPU freq, Disk idle, and GPU engines.
        let pdh_sample = self.pdh.as_ref().map(|p| p.collect(self.nvml.is_none()));
        let hwinfo = read_hwinfo_sm2();

        let cpu_pct = pdh_sample
            .as_ref()
            .and_then(|p| p.cpu_util)
            .unwrap_or_else(|| self.sys.global_cpu_usage())
            .clamp(0.0, 100.0);
        let ram_total_gb = self.sys.total_memory() as f32 / (1024.0 * 1024.0 * 1024.0);
        let ram_used_gb = self.sys.used_memory() as f32 / (1024.0 * 1024.0 * 1024.0);
        let ram_pct = if ram_total_gb > 0.0 {
            (ram_used_gb / ram_total_gb * 100.0).clamp(0.0, 100.0)
        } else {
            0.0
        };

        let sysinfo_cpu_temp = {
            let mut preferred: Option<f32> = None;
            let mut fallback: Option<f32> = None;
            for c in self.components.iter() {
                let label = c.label().to_lowercase();
                let Some(t) = c.temperature() else {
                    continue;
                };
                if !(5.0..120.0).contains(&t) {
                    continue;
                }
                if label.contains("package") || label.contains("tctl") || label.contains("tdie") {
                    preferred = Some(preferred.map(|b| b.max(t)).unwrap_or(t));
                } else if label.contains("cpu")
                    || label.contains("core")
                    || label.contains("ccd")
                    || label.contains("soc")
                    || label.contains("thermal")
                {
                    fallback = Some(fallback.map(|b| b.max(t)).unwrap_or(t));
                }
            }
            preferred.or(fallback)
        };

        let hwinfo_cpu_temp = hwinfo.and_then(|h| h.cpu_temp_c);
        let cpu_temp_c = if sysinfo_cpu_temp.is_some() {
            sysinfo_cpu_temp
        } else if hwinfo_cpu_temp.is_some() {
            hwinfo_cpu_temp
        } else {
            // Re-probe WMI thermal providers at most every 3 seconds to stay lightweight.
            if self.last_wmi_temp_check.elapsed().as_secs() >= 3 {
                self.last_wmi_temp_check = Instant::now();
                self.cached_wmi_cpu_temp = read_wmi_cpu_temp_fallback();
            }
            self.cached_wmi_cpu_temp
        };

        let pdh_freq = pdh_sample.as_ref().and_then(|p| p.cpu_freq_mhz);
        let hwinfo_freq = hwinfo.and_then(|h| h.cpu_freq_mhz);
        let cpu_freq_mhz = hwinfo_freq.or(pdh_freq).or_else(|| {
            if self.last_wmi_freq_check.elapsed().as_secs() >= 2 {
                self.last_wmi_freq_check = Instant::now();
                self.cached_wmi_cpu_freq = read_wmi_cpu_freq_mhz();
            }
            self.cached_wmi_cpu_freq.or_else(|| {
                let mut sum = 0u64;
                let mut cnt = 0u64;
                for c in self.sys.cpus() {
                    let f = c.frequency();
                    if f > 0 {
                        sum += f;
                        cnt += 1;
                    }
                }
                if cnt > 0 {
                    let avg = (sum / cnt) as u32;
                    (200..=10_000).contains(&avg).then_some(avg)
                } else {
                    None
                }
            })
        });

        let pdh_disk = pdh_sample.as_ref().and_then(|p| p.disk_pct);
        let disk_pct = pdh_disk.unwrap_or_else(|| {
            if self.last_wmi_disk_check.elapsed().as_secs() >= 2 {
                self.last_wmi_disk_check = Instant::now();
                self.cached_wmi_disk_pct = read_wmi_disk_pct();
            }
            self.cached_wmi_disk_pct.unwrap_or(0.0)
        });

        let (gpu_name, gpu_pct, gpu_temp_c, gpu_freq_mhz, gpu_vram_used_mb, gpu_vram_total_mb) =
            if let Some(ref nvml) = self.nvml {
                let (p, t, f, u, tot) = nvml.read();
                (
                    nvml.name.clone(),
                    p.or_else(|| pdh_sample.as_ref().and_then(|s| s.gpu_pct)),
                    t.or_else(|| hwinfo.and_then(|h| h.gpu_temp_c)),
                    f.or_else(|| hwinfo.and_then(|h| h.gpu_freq_mhz)),
                    u,
                    tot,
                )
            } else {
                (
                    self.fallback_gpu_name.clone(),
                    pdh_sample.as_ref().and_then(|s| s.gpu_pct),
                    hwinfo.and_then(|h| h.gpu_temp_c),
                    hwinfo.and_then(|h| h.gpu_freq_mhz),
                    None,
                    None,
                )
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
            cpu_freq_mhz,
            ram_used_gb: (ram_used_gb * 10.0).round() / 10.0,
            ram_total_gb: (ram_total_gb * 10.0).round() / 10.0,
            ram_pct: (ram_pct * 10.0).round() / 10.0,
            gpu_name,
            gpu_pct,
            gpu_temp_c,
            gpu_freq_mhz,
            gpu_vram_used_mb,
            gpu_vram_total_mb,
            disk_pct: (disk_pct * 10.0).round() / 10.0,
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

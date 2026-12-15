use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::fs;
use std::io::{Read, Write};
use std::os::windows::io::FromRawHandle;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{FILETIME, GENERIC_READ, HANDLE, HMODULE, INVALID_HANDLE_VALUE};
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    PIPE_ACCESS_OUTBOUND,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
    CoInitializeSecurity, CoSetProxyBlanket, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
    RPC_C_AUTHN_LEVEL_DEFAULT, RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE,
    PIPE_WAIT, WaitNamedPipeW,
};
use windows::Win32::System::Power::{CallNtPowerInformation, ProcessorInformation};
use windows::Win32::System::SystemInformation::{
    GetSystemInfo, GetSystemTimeAsFileTime, GlobalMemoryStatusEx, MEMORYSTATUSEX, SYSTEM_INFO,
};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::Win32::System::Variant::{
    VARIANT, VT_BSTR, VT_I2, VT_I4, VT_UI2, VT_UI4, VariantClear,
};
use windows::Win32::System::Wmi::{
    IWbemClassObject, IWbemLocator, WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY,
    WBEM_GENERIC_FLAG_TYPE, WbemLocator,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{BSTR, PCSTR, PCWSTR, w};

const DOTNET_TICKS_AT_1601: i64 = 504_911_232_000_000_000;

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct ProcessorPowerInformation {
    number: u32,
    max_mhz: u32,
    current_mhz: u32,
    mhz_limit: u32,
    max_idle_state: u32,
    current_idle_state: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct HelperData {
    #[serde(default)]
    cpu_package: f32,
    #[serde(default)]
    cpu_average: f32,
    cpu_clock_mhz: Option<f32>,
    cpu_fan_rpm: Option<i32>,
    gpu_fan_rpm: Option<i32>,
    gpu_temperature: Option<f32>,
    #[serde(default)]
    timestamp_ticks: i64,
}

#[derive(Debug, Clone, Default)]
pub struct HardwareReading {
    pub cpu_package: Option<f32>,
    pub cpu_average: Option<f32>,
    pub cpu_clock_mhz: Option<f32>,
    pub cpu_fan_rpm: Option<i32>,
    pub gpu_core: Option<f32>,
    pub gpu_clock_mhz: Option<f32>,
    pub gpu_fan_rpm: Option<i32>,
    pub vram_used_gb: Option<f32>,
    pub vram_total_gb: Option<f32>,
    pub cpu_usage: Option<f32>,
    pub gpu_usage: Option<f32>,
    pub memory_usage_percent: Option<f32>,
    pub memory_used_gb: Option<f32>,
    pub memory_total_gb: Option<f32>,
    pub net_down_bps: Option<f64>,
    pub net_up_bps: Option<f64>,
    pub net_down_max_15m_bps: Option<f64>,
    pub net_up_max_15m_bps: Option<f64>,
    pub helper_connected: bool,
}

impl HardwareReading {
    pub fn fmt_cpu_package(&self) -> String {
        self.cpu_package
            .map_or_else(|| "--".into(), |v| format!("{}°C", v.round() as i32))
    }

    pub fn fmt_cpu_avg(&self) -> String {
        self.cpu_average
            .map_or_else(|| "--".into(), |v| format!("{}°C", v.round() as i32))
    }

    pub fn fmt_gpu_core(&self) -> String {
        self.gpu_core
            .map_or_else(|| "--".into(), |v| format!("{}°C", v.round() as i32))
    }

    pub fn fmt_cpu_usage(&self) -> String {
        self.cpu_usage
            .map_or_else(|| "--".into(), |v| format!("{}%", v.round() as i32))
    }

    pub fn fmt_gpu_usage(&self) -> String {
        self.gpu_usage
            .map_or_else(|| "--".into(), |v| format!("{}%", v.round() as i32))
    }

    pub fn fmt_mem_dock(&self) -> String {
        self.memory_used_gb
            .map_or_else(|| "--".into(), |v| format!("{v:.1} GB"))
    }

    pub fn fmt_mem_pct(&self) -> String {
        self.memory_usage_percent
            .map_or_else(|| "--".into(), |v| format!("{}%", v.round() as i32))
    }

    pub fn fmt_mem_detailed(&self) -> String {
        match (self.memory_used_gb, self.memory_total_gb) {
            (Some(u), Some(t)) => format!("{} ({u:.1}/{t:.1} GB)", self.fmt_mem_pct()),
            _ => self.fmt_mem_pct(),
        }
    }

    pub fn fmt_cpu_clock(&self) -> String {
        match self.cpu_clock_mhz {
            Some(mhz) if mhz > 0.0 => format!("{:.1} GHz", mhz / 1000.0),
            _ => "--".into(),
        }
    }

    pub fn fmt_gpu_clock(&self) -> String {
        match self.gpu_clock_mhz {
            Some(mhz) if mhz > 0.0 => format!("{} MHz", mhz.round() as i32),
            _ => "--".into(),
        }
    }

    pub fn fmt_cpu_fan(&self) -> String {
        match self.cpu_fan_rpm {
            Some(rpm) if rpm >= 0 => format!("{rpm} RPM"),
            _ => "--".into(),
        }
    }

    pub fn fmt_gpu_fan(&self) -> String {
        match self.gpu_fan_rpm {
            Some(rpm) if rpm >= 0 => format!("{rpm} RPM"),
            _ => "--".into(),
        }
    }

    pub fn fmt_vram_dock(&self) -> String {
        match (self.vram_used_gb, self.vram_total_gb) {
            (Some(u), Some(t)) if t > 0.0 => format!("VRAM: {u:.1}/{t:.0} GB"),
            _ => "VRAM: --".into(),
        }
    }

    pub fn fmt_vram_detailed(&self) -> String {
        match (self.vram_used_gb, self.vram_total_gb) {
            (Some(u), Some(t)) if t > 0.0 => {
                let pct = (u / t * 100.0).round() as i32;
                format!("{pct}% ({u:.1}/{t:.1} GB)")
            }
            _ => "--".into(),
        }
    }

    pub fn fmt_cpu_core_subtitle(&self) -> String {
        match self.cpu_fan_rpm {
            Some(rpm) if rpm >= 0 => format!("{rpm} RPM"),
            _ => "Fan: --".into(),
        }
    }

    pub fn fmt_cpu_avg_subtitle(&self) -> String {
        self.fmt_cpu_core_subtitle()
    }

    pub fn fmt_gpu_core_subtitle(&self) -> String {
        match self.gpu_fan_rpm {
            Some(rpm) if rpm >= 0 => format!("{rpm} RPM"),
            _ => "Fan: --".into(),
        }
    }

    pub fn fmt_cpu_usage_subtitle(&self) -> String {
        format!("Clock {}", self.fmt_cpu_clock())
    }

    pub fn fmt_gpu_usage_subtitle(&self) -> String {
        format!("Clock {}", self.fmt_gpu_clock())
    }

    pub fn fmt_mem_subtitle(&self) -> String {
        self.fmt_vram_dock()
    }

    pub fn fmt_net_down(&self) -> String {
        self.net_down_bps
            .map_or_else(|| "--".into(), fmt_speed_bps)
    }

    pub fn fmt_net_up(&self) -> String {
        self.net_up_bps
            .map_or_else(|| "--".into(), fmt_speed_bps)
    }

    pub fn fmt_net_down_max(&self) -> String {
        self.net_down_max_15m_bps
            .map_or_else(|| "--".into(), fmt_speed_bps)
    }

    pub fn fmt_net_up_max(&self) -> String {
        self.net_up_max_15m_bps
            .map_or_else(|| "--".into(), fmt_speed_bps)
    }
}

fn fmt_speed_bps(bytes_per_sec: f64) -> String {
    let bits_per_sec = (bytes_per_sec * 8.0).max(0.0);
    let kbps = bits_per_sec / 1000.0;
    if kbps < 1000.0 {
        format!("{:.0} Kbps", kbps)
    } else {
        let mbps = kbps / 1000.0;
        if mbps < 100.0 {
            format!("{mbps:.1} Mbps")
        } else {
            format!("{mbps:.0} Mbps")
        }
    }
}

#[repr(C)]
#[derive(Default)]
struct NvmlUtilization {
    gpu: u32,
    memory: u32,
}

#[repr(C)]
#[derive(Default)]
struct NvmlMemory {
    total: u64,
    free: u64,
    used: u64,
}

type FnNvmlInit = unsafe extern "C" fn() -> i32;
type FnNvmlShutdown = unsafe extern "C" fn() -> i32;
type FnNvmlGetHandle = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
type FnNvmlGetTemp = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;
type FnNvmlGetClock = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;
type FnNvmlGetUtil = unsafe extern "C" fn(*mut c_void, *mut NvmlUtilization) -> i32;
type FnNvmlGetMemory = unsafe extern "C" fn(*mut c_void, *mut NvmlMemory) -> i32;

struct NvmlClient {
    _module: HMODULE,
    device: *mut c_void,
    shutdown: Option<FnNvmlShutdown>,
    get_temp: FnNvmlGetTemp,
    get_clock: FnNvmlGetClock,
    get_util: FnNvmlGetUtil,
    get_memory: Option<FnNvmlGetMemory>,
}

unsafe impl Send for NvmlClient {}

impl NvmlClient {
    fn try_load() -> Option<Self> {
        unsafe {
            let module = LoadLibraryW(w!("nvml.dll"))
                .or_else(|_| LoadLibraryW(w!(r"C:\Windows\System32\nvml.dll")))
                .ok()?;

            let init_addr = GetProcAddress(module, PCSTR(c"nvmlInit_v2".as_ptr().cast()))?;
            let get_handle_addr =
                GetProcAddress(module, PCSTR(c"nvmlDeviceGetHandleByIndex_v2".as_ptr().cast()))?;
            let get_temp_addr =
                GetProcAddress(module, PCSTR(c"nvmlDeviceGetTemperature".as_ptr().cast()))?;
            let get_clock_addr =
                GetProcAddress(module, PCSTR(c"nvmlDeviceGetClockInfo".as_ptr().cast()))?;
            let get_util_addr =
                GetProcAddress(module, PCSTR(c"nvmlDeviceGetUtilizationRates".as_ptr().cast()))?;
            let get_memory_addr =
                GetProcAddress(module, PCSTR(c"nvmlDeviceGetMemoryInfo".as_ptr().cast()));
            let shutdown_addr = GetProcAddress(module, PCSTR(c"nvmlShutdown".as_ptr().cast()));

            let init: FnNvmlInit = std::mem::transmute(init_addr);
            if init() != 0 {
                return None;
            }

            let get_handle: FnNvmlGetHandle = std::mem::transmute(get_handle_addr);
            let mut device = std::ptr::null_mut();
            if get_handle(0, &mut device) != 0 || device.is_null() {
                return None;
            }

            Some(Self {
                _module: module,
                device,
                shutdown: shutdown_addr.map(|p| std::mem::transmute(p)),
                get_temp: std::mem::transmute(get_temp_addr),
                get_clock: std::mem::transmute(get_clock_addr),
                get_util: std::mem::transmute(get_util_addr),
                get_memory: get_memory_addr.map(|p| std::mem::transmute(p)),
            })
        }
    }

    fn poll(&self) -> (Option<f32>, Option<f32>, Option<f32>, Option<f32>, Option<f32>) {
        unsafe {
            let mut temp = 0u32;
            let t = if (self.get_temp)(self.device, 0, &mut temp) == 0 {
                Some(temp as f32)
            } else {
                None
            };

            let mut clock = 0u32;
            let c = if (self.get_clock)(self.device, 0, &mut clock) == 0 {
                Some(clock as f32)
            } else {
                None
            };

            let mut util = NvmlUtilization::default();
            let u = if (self.get_util)(self.device, &mut util) == 0 {
                Some(util.gpu as f32)
            } else {
                None
            };

            let (vram_used, vram_total) = if let Some(get_mem) = self.get_memory {
                let mut mem = NvmlMemory::default();
                if get_mem(self.device, &mut mem) == 0 && mem.total > 0 {
                    let gib = (1024.0 * 1024.0 * 1024.0) as f32;
                    (Some(mem.used as f32 / gib), Some(mem.total as f32 / gib))
                } else {
                    (None, None)
                }
            } else {
                (None, None)
            };

            (t, c, u, vram_used, vram_total)
        }
    }
}

impl Drop for NvmlClient {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown {
            unsafe {
                let _ = shutdown();
            }
        }
    }
}

pub struct SensorPoller {
    prev_idle: u64,
    prev_kernel: u64,
    prev_user: u64,
    prev_net_by_luid: HashMap<u64, (u64, u64)>,
    prev_net_time: Option<Instant>,
    net_down_history: VecDeque<(Instant, f64)>,
    net_up_history: VecDeque<(Instant, f64)>,
    cpu_count: usize,
    nvml: Option<NvmlClient>,
    nvml_retries: u8,
}

impl SensorPoller {
    pub fn new() -> Self {
        let (idle, kernel, user) = read_system_times().unwrap_or((0, 0, 0));
        let net = read_hardware_network_octets();
        let mut sys = SYSTEM_INFO::default();
        unsafe {
            GetSystemInfo(&mut sys);
        }
        Self {
            prev_idle: idle,
            prev_kernel: kernel,
            prev_user: user,
            prev_net_by_luid: net,
            prev_net_time: Some(Instant::now()),
            net_down_history: VecDeque::new(),
            net_up_history: VecDeque::new(),
            cpu_count: (sys.dwNumberOfProcessors as usize).max(1),
            nvml: NvmlClient::try_load(),
            nvml_retries: 0,
        }
    }

    pub fn poll(&mut self) -> HardwareReading {
        let mut reading = HardwareReading::default();

        if let Some((idle, kernel, user)) = read_system_times() {
            let diff_idle = idle.saturating_sub(self.prev_idle);
            let diff_kernel = kernel.saturating_sub(self.prev_kernel);
            let diff_user = user.saturating_sub(self.prev_user);
            let total = diff_kernel.saturating_add(diff_user);
            self.prev_idle = idle;
            self.prev_kernel = kernel;
            self.prev_user = user;
            if total > 0 {
                let pct = ((total.saturating_sub(diff_idle)) as f64 / total as f64 * 100.0) as f32;
                reading.cpu_usage = Some(pct.clamp(0.0, 100.0));
            }
        }

        if let Some((pct, used_gb, total_gb)) = read_memory_status() {
            reading.memory_usage_percent = Some(pct);
            reading.memory_used_gb = Some(used_gb);
            reading.memory_total_gb = Some(total_gb);
        }

        reading.cpu_clock_mhz = read_cpu_clock_mhz(self.cpu_count);

        let curr_net = read_hardware_network_octets();
        let now = Instant::now();
        let (down_bps, up_bps) = if let Some(prev_t) = self.prev_net_time {
            let dt = now.duration_since(prev_t).as_secs_f64().max(0.1);
            let mut sum_in = 0u64;
            let mut sum_out = 0u64;
            for (&luid, &(cin, cout)) in &curr_net {
                if let Some(&(pin, pout)) = self.prev_net_by_luid.get(&luid) {
                    sum_in = sum_in.saturating_add(cin.saturating_sub(pin));
                    sum_out = sum_out.saturating_add(cout.saturating_sub(pout));
                }
            }
            (sum_in as f64 / dt, sum_out as f64 / dt)
        } else {
            (0.0, 0.0)
        };

        reading.net_down_bps = Some(down_bps);
        reading.net_up_bps = Some(up_bps);
        self.prev_net_by_luid = curr_net;
        self.prev_net_time = Some(now);

        let window = Duration::from_secs(15 * 60);
        self.net_down_history.push_back((now, down_bps));
        self.net_up_history.push_back((now, up_bps));
        while self.net_down_history.front().is_some_and(|(t, _)| now.duration_since(*t) > window) {
            self.net_down_history.pop_front();
        }
        while self.net_up_history.front().is_some_and(|(t, _)| now.duration_since(*t) > window) {
            self.net_up_history.pop_front();
        }
        reading.net_down_max_15m_bps = self.net_down_history.iter().map(|&(_, v)| v).reduce(f64::max);
        reading.net_up_max_15m_bps = self.net_up_history.iter().map(|&(_, v)| v).reduce(f64::max);

        if self.nvml.is_none() && self.nvml_retries < 5 {
            self.nvml_retries += 1;
            self.nvml = NvmlClient::try_load();
        }
        if let Some(ref nvml) = self.nvml {
            let (t, c, u, vu, vt) = nvml.poll();
            reading.gpu_core = t;
            reading.gpu_clock_mhz = c;
            reading.gpu_usage = u;
            reading.vram_used_gb = vu;
            reading.vram_total_gb = vt;
        }

        if let Some(helper) = read_helper_data() {
            reading.helper_connected = true;
            if helper.cpu_package > 0.0 {
                reading.cpu_package = Some(helper.cpu_package);
            }
            if helper.cpu_average > 0.0 {
                reading.cpu_average = Some(helper.cpu_average);
            }
            if helper.cpu_clock_mhz.is_some_and(|v| v > 100.0 && v < 12_000.0) {
                reading.cpu_clock_mhz = helper.cpu_clock_mhz;
            }
            reading.cpu_fan_rpm = helper.cpu_fan_rpm;
            if helper.gpu_fan_rpm.is_some() {
                reading.gpu_fan_rpm = helper.gpu_fan_rpm;
            }
            if reading.gpu_core.is_none() {
                reading.gpu_core = helper.gpu_temperature;
            }
        }

        reading
    }
}

fn read_cpu_clock_mhz(cpu_count: usize) -> Option<f32> {
    unsafe {
        let mut buf = vec![ProcessorPowerInformation::default(); cpu_count];
        let size = (buf.len() * std::mem::size_of::<ProcessorPowerInformation>()) as u32;
        let status = CallNtPowerInformation(
            ProcessorInformation,
            None,
            0,
            Some(buf.as_mut_ptr().cast()),
            size,
        );
        if status.is_err() {
            return None;
        }

        let mut sum = 0u64;
        let mut count = 0u64;
        for info in &buf {
            if info.current_mhz > 0 {
                sum += info.current_mhz as u64;
                count += 1;
            }
        }
        if count > 0 {
            Some((sum as f64 / count as f64) as f32)
        } else {
            None
        }
    }
}

fn ft_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

fn read_hardware_network_octets() -> HashMap<u64, (u64, u64)> {
    let mut map = HashMap::new();
    unsafe {
        let mut table_ptr: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        if GetIfTable2(&mut table_ptr).is_err() || table_ptr.is_null() {
            return map;
        }
        let num = (*table_ptr).NumEntries as usize;
        let rows = std::slice::from_raw_parts((*table_ptr).Table.as_ptr(), num);
        for row in rows {
            let flags = row.InterfaceAndOperStatusFlags._bitfield;
            let is_hardware = (flags & 0x01) != 0;
            let is_filter = (flags & 0x02) != 0;
            let connector_present = (flags & 0x04) != 0;

            if row.Type == 24
                || row.Type == 131
                || row.OperStatus != IfOperStatusUp
                || !is_hardware
                || is_filter
                || !connector_present
            {
                continue;
            }
            map.insert(row.InterfaceLuid.Value, (row.InOctets, row.OutOctets));
        }
        FreeMibTable(table_ptr.cast());
    }
    map
}

fn current_dotnet_ticks() -> i64 {
    unsafe {
        let ft = GetSystemTimeAsFileTime();
        ft_to_u64(ft) as i64 + DOTNET_TICKS_AT_1601
    }
}

fn read_system_times() -> Option<(u64, u64, u64)> {
    unsafe {
        let mut idle = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).ok()?;
        Some((ft_to_u64(idle), ft_to_u64(kernel), ft_to_u64(user)))
    }
}

fn read_memory_status() -> Option<(f32, f32, f32)> {
    unsafe {
        let mut mem = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        GlobalMemoryStatusEx(&mut mem).ok()?;
        let gib = (1024.0 * 1024.0 * 1024.0) as f32;
        let total = mem.ullTotalPhys as f32 / gib;
        let used = mem.ullTotalPhys.saturating_sub(mem.ullAvailPhys) as f32 / gib;
        Some((mem.dwMemoryLoad as f32, used, total))
    }
}

fn fallback_sensors_path() -> Option<PathBuf> {
    std::env::var_os("ProgramData").map(|b| PathBuf::from(b).join("Thermo").join("sensors.json"))
}

fn read_helper_data() -> Option<HelperData> {
    if let Some(data) = try_read_named_pipe(w!(r"\\.\pipe\ThermoCpuPipe")) {
        return Some(data);
    }
    try_read_fallback_file()
}

fn try_read_named_pipe(pipe_name: PCWSTR) -> Option<HelperData> {
    unsafe {
        let _ = WaitNamedPipeW(pipe_name, 50);
        let handle: HANDLE = CreateFileW(
            pipe_name,
            GENERIC_READ.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
        .ok()?;
        if handle == INVALID_HANDLE_VALUE {
            return None;
        }

        let mut file = fs::File::from_raw_handle(handle.0);
        let mut buf = [0u8; 1024];
        let bytes_read = file.read(&mut buf).unwrap_or(0);

        if bytes_read > 0 {
            let slice = &buf[..bytes_read];
            if let Ok(data) = serde_json::from_slice::<HelperData>(slice) {
                if data.cpu_package > 0.0 || data.cpu_fan_rpm.is_some() {
                    return Some(data);
                }
            }
        }
        None
    }
}

fn try_read_fallback_file() -> Option<HelperData> {
    let path = fallback_sensors_path()?;
    let raw = fs::read_to_string(path).ok()?;
    let data = serde_json::from_str::<HelperData>(&raw).ok()?;
    if data.cpu_package <= 0.0 && data.cpu_fan_rpm.is_none() {
        return None;
    }

    let age_100ns = current_dotnet_ticks().saturating_sub(data.timestamp_ticks);
    if age_100ns < 10 * 10_000_000 {
        Some(data)
    } else {
        None
    }
}

pub fn install_and_start_helper() {
    // Prefer full Thermo.exe --helper (LibreHardwareMonitorLib + Lenovo WMI) if installed;
    // otherwise use thermo-rust.exe --helper (Lenovo WMI + CPU clocks + NVML).
    let target_exe = find_preferred_helper_exe();
    let escaped = target_exe.display().to_string().replace('\'', "''");
    let script_path = std::env::temp_dir().join("thermo-rust-helper-setup.ps1");
    let script = format!(
        r#"Stop-ScheduledTask -TaskName 'ThermoHardwareHelper' -ErrorAction SilentlyContinue
Get-CimInstance Win32_Process -Filter "Name='thermo-rust.exe' OR Name='Thermo.exe'" -ErrorAction SilentlyContinue | Where-Object {{ $_.CommandLine -like '*--helper*' }} | ForEach-Object {{ Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }}
$action = New-ScheduledTaskAction -Execute '{escaped}' -Argument '--helper'
$trigger = New-ScheduledTaskTrigger -AtLogOn
$principal = New-ScheduledTaskPrincipal -UserId $env:USERNAME -RunLevel Highest
$settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero)
Register-ScheduledTask -TaskName 'ThermoHardwareHelper' -Action $action -Trigger $trigger -Principal $principal -Settings $settings -Force | Out-Null
Start-ScheduledTask -TaskName 'ThermoHardwareHelper' -ErrorAction SilentlyContinue
"#
    );

    if fs::write(&script_path, script).is_ok() {
        let args = format!(
            "-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File \"{}\"",
            script_path.display()
        );
        let wide_args: Vec<u16> = args.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let _ = ShellExecuteW(
                None,
                w!("runas"),
                w!("powershell.exe"),
                PCWSTR(wide_args.as_ptr()),
                None,
                SW_HIDE,
            );
        }
    }
}

fn find_preferred_helper_exe() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("thermo-rust.exe"))
}

/// Standalone elevated `--helper` service (used when Thermo.exe isn't installed).
/// Queries `root\WMI` (`LENOVO_GAMEZONE_DATA` & `MSAcpi_ThermalZoneTemperature`) and serves `\\.\pipe\ThermoCpuPipe` + `sensors.json`.
pub fn run_helper_loop() -> ! {
    let cpu_count = unsafe {
        let mut sys = SYSTEM_INFO::default();
        GetSystemInfo(&mut sys);
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _ = CoInitializeSecurity(
            Some(PSECURITY_DESCRIPTOR::default()),
            -1,
            None,
            None,
            RPC_C_AUTHN_LEVEL_DEFAULT,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
            None,
        );
        (sys.dwNumberOfProcessors as usize).max(1)
    };

    let latest_json = std::sync::Arc::new(std::sync::Mutex::new(String::from("{}")));
    let pipe_json = latest_json.clone();
    std::thread::spawn(move || serve_pipe_forever(pipe_json));

    let nvml = NvmlClient::try_load();
    loop {
        let (other_fan1, other_fan2, other_cpu_temp, other_gpu_temp) =
            query_lenovo_other_method().unwrap_or((None, None, None, None));
        let (gz_fan1, gz_fan2, gz_cpu_temp, gz_freq) = if other_fan1.is_none() && other_cpu_temp.is_none() {
            query_lenovo_wmi().unwrap_or((None, None, None, None))
        } else {
            (None, None, None, None)
        };
        let fan1 = other_fan1.or(gz_fan1);
        let fan2 = other_fan2.or(gz_fan2);
        let cpu_temp = other_cpu_temp.or(gz_cpu_temp).or_else(query_acpi_temp).unwrap_or(0.0);
        let cpu_freq = gz_freq.or_else(|| read_cpu_clock_mhz(cpu_count));
        let gpu_temp = nvml.as_ref().and_then(|n| n.poll().0).or(other_gpu_temp);

        let payload = HelperData {
            cpu_package: cpu_temp,
            cpu_average: cpu_temp,
            cpu_clock_mhz: cpu_freq,
            cpu_fan_rpm: fan1,
            gpu_fan_rpm: fan2,
            gpu_temperature: gpu_temp,
            timestamp_ticks: current_dotnet_ticks(),
        };

        if let Ok(json) = serde_json::to_string(&payload) {
            if let Ok(mut guard) = latest_json.lock() {
                *guard = json.clone();
            }
            if let Some(path) = fallback_sensors_path() {
                if let Some(parent) = path.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                let _ = fs::write(path, json);
            }
        }

        std::thread::sleep(Duration::from_millis(1200));
    }
}

fn serve_pipe_forever(latest_json: std::sync::Arc<std::sync::Mutex<String>>) -> ! {
    loop {
        unsafe {
            let pipe = CreateNamedPipeW(
                w!(r"\\.\pipe\ThermoCpuPipe"),
                PIPE_ACCESS_OUTBOUND,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                4,
                1024,
                1024,
                0,
                None::<*const SECURITY_ATTRIBUTES>,
            );
            if pipe == INVALID_HANDLE_VALUE {
                std::thread::sleep(Duration::from_millis(500));
                continue;
            }
            let connected = ConnectNamedPipe(pipe, None).is_ok()
                || windows::Win32::Foundation::GetLastError()
                    == windows::Win32::Foundation::ERROR_PIPE_CONNECTED;
            if connected {
                let data = latest_json.lock().map(|g| g.clone()).unwrap_or_default();
                let mut f = fs::File::from_raw_handle(pipe.0);
                let _ = f.write_all(data.as_bytes());
                let _ = f.flush();
                std::mem::forget(f);
                let _ = DisconnectNamedPipe(pipe);
            }
            let _ = windows::Win32::Foundation::CloseHandle(pipe);
        }
    }
}

/// Queries `root\WMI` `LENOVO_OTHER_METHOD.GetFeatureValue(IDs)` (matches `ThermoHelper/LenovoWmiSensors.cs`):
/// - `0x04030001`: CPU Fan RPM
/// - `0x04030002`: GPU Fan RPM
/// - `0x05040000`: CPU Temperature (°C)
/// - `0x05050000`: GPU Temperature (°C)
fn query_lenovo_other_method() -> Option<(Option<i32>, Option<i32>, Option<f32>, Option<f32>)> {
    const CPU_FAN_ID: i32 = 0x0403_0001;
    const GPU_FAN_ID: i32 = 0x0403_0002;
    const CPU_TEMP_ID: i32 = 0x0504_0000;
    const GPU_TEMP_ID: i32 = 0x0505_0000;

    unsafe {
        let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).ok()?;
        let services = locator
            .ConnectServer(&BSTR::from(r"root\WMI"), &BSTR::new(), &BSTR::new(), &BSTR::new(), 0, &BSTR::new(), None)
            .ok()?;

        let _ = CoSetProxyBlanket(
            &services,
            10, // RPC_C_AUTHN_WINNT
            0,  // RPC_C_AUTHZ_NONE
            None,
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        );

        let enum_objs = services
            .ExecQuery(
                &BSTR::from("WQL"),
                &BSTR::from("SELECT * FROM LENOVO_OTHER_METHOD"),
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            )
            .ok()?;

        let mut objs: [Option<IWbemClassObject>; 1] = [None];
        let mut returned = 0u32;
        if enum_objs.Next(2000, &mut objs, &mut returned).is_err() || returned == 0 {
            return None;
        }
        let obj = objs[0].as_ref()?;
        let mut path_var = VARIANT::default();
        if obj.Get(w!("__RELPATH"), 0, &mut path_var, None, None).is_err() {
            return None;
        }
        let obj_path = variant_to_bstr(&path_var);
        let _ = VariantClear(&mut path_var);
        let obj_path = obj_path?;

        let mut cls_obj: Option<IWbemClassObject> = None;
        services
            .GetObject(&BSTR::from("LENOVO_OTHER_METHOD"), WBEM_GENERIC_FLAG_TYPE(0), None, Some(&mut cls_obj), None)
            .ok()?;
        let cls_obj = cls_obj?;
        let method_bstr = BSTR::from("GetFeatureValue");
        let mut in_def: Option<IWbemClassObject> = None;
        cls_obj.GetMethod(&method_bstr, 0, &mut in_def, std::ptr::null_mut()).ok()?;
        let in_def = in_def?;

        let read_feature = |id: i32| -> Option<i32> {
            let in_inst = in_def.SpawnInstance(0).ok()?;
            let id_var = VARIANT::from(id);
            if in_inst.Put(w!("IDs"), 0, &id_var, 0).is_err() {
                return None;
            }
            let mut out_params: Option<IWbemClassObject> = None;
            if let Err(e) = services.ExecMethod(
                &obj_path,
                &method_bstr,
                WBEM_GENERIC_FLAG_TYPE(0),
                None,
                &in_inst,
                Some(&mut out_params),
                None,
            ) {
                log_helper_once(&format!("other_{id:#x}"), &format!("ExecMethod err={e:?}"));
                return None;
            }
            let out = out_params?;
            let mut val = VARIANT::default();
            if out.Get(w!("Value"), 0, &mut val, None, None).is_err() {
                return None;
            }
            let num = variant_to_i32(&val);
            log_helper_once(&format!("other_{id:#x}"), &format!("val={num:?}"));
            let _ = VariantClear(&mut val);
            num.filter(|&v| v >= 0)
        };

        let fan1 = read_feature(CPU_FAN_ID);
        let fan2 = read_feature(GPU_FAN_ID);
        let cpu_t = read_feature(CPU_TEMP_ID).filter(|&t| t > 0 && t < 130).map(|t| t as f32);
        let gpu_t = read_feature(GPU_TEMP_ID).filter(|&t| t > 0 && t < 130).map(|t| t as f32);
        Some((fan1, fan2, cpu_t, gpu_t))
    }
}

fn query_lenovo_wmi() -> Option<(Option<i32>, Option<i32>, Option<f32>, Option<f32>)> {
    unsafe {
        let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).ok()?;
        let services = locator
            .ConnectServer(&BSTR::from(r"root\WMI"), &BSTR::new(), &BSTR::new(), &BSTR::new(), 0, &BSTR::new(), None)
            .ok()?;

        let _ = CoSetProxyBlanket(
            &services,
            10, // RPC_C_AUTHN_WINNT
            0,  // RPC_C_AUTHZ_NONE
            None,
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        );

        let enum_objs = services
            .ExecQuery(
                &BSTR::from("WQL"),
                &BSTR::from("SELECT * FROM LENOVO_GAMEZONE_DATA"),
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            )
            .ok()?;

        let mut objs: [Option<IWbemClassObject>; 1] = [None];
        let mut returned = 0u32;
        if enum_objs.Next(2000, &mut objs, &mut returned).is_err() || returned == 0 {
            return None;
        }
        let obj = objs[0].as_ref()?;
        let mut path_var = VARIANT::default();
        if obj.Get(w!("__RELPATH"), 0, &mut path_var, None, None).is_err() {
            return None;
        }
        let obj_path = variant_to_bstr(&path_var);
        let _ = VariantClear(&mut path_var);
        let obj_path = obj_path?;

        let invoke_uint = |method: &str| -> Option<i32> {
            let mut out_params: Option<IWbemClassObject> = None;
            if let Err(e) = services.ExecMethod(
                &obj_path,
                &BSTR::from(method),
                WBEM_GENERIC_FLAG_TYPE(0),
                None,
                None,
                Some(&mut out_params),
                None,
            ) {
                log_helper_once(method, &format!("ExecMethod err={e:?}"));
                return None;
            }
            let Some(out) = out_params else {
                log_helper_once(method, "out_params=None");
                return None;
            };
            let mut val = VARIANT::default();
            if let Err(e) = out.Get(w!("Data"), 0, &mut val, None, None) {
                log_helper_once(method, &format!("Get(Data) err={e:?}"));
                return None;
            }
            let vt = (*val.Anonymous.Anonymous).vt.0;
            let num = variant_to_i32(&val);
            log_helper_once(method, &format!("vt={vt} num={num:?}"));
            let _ = VariantClear(&mut val);
            num.filter(|&v| v >= 0)
        };

        let fan1 = invoke_uint("GetFan1Speed");
        let fan2 = invoke_uint("GetFan2Speed");
        let temp = invoke_uint("GetCPUTemp").filter(|&t| t > 0 && t < 130).map(|t| t as f32);
        let freq = invoke_uint("GetCpuFrequency").filter(|&f| f > 100 && f < 10_000).map(|f| f as f32);
        Some((fan1, fan2, temp, freq))
    }
}

fn query_acpi_temp() -> Option<f32> {
    unsafe {
        let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).ok()?;
        let services = locator
            .ConnectServer(&BSTR::from(r"root\WMI"), &BSTR::new(), &BSTR::new(), &BSTR::new(), 0, &BSTR::new(), None)
            .ok()?;
        let enum_objs = services
            .ExecQuery(
                &BSTR::from("WQL"),
                &BSTR::from("SELECT CurrentTemperature FROM MSAcpi_ThermalZoneTemperature"),
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            )
            .ok()?;
        let mut objs: [Option<IWbemClassObject>; 1] = [None];
        let mut returned = 0u32;
        if enum_objs.Next(1500, &mut objs, &mut returned).is_ok() && returned > 0 {
            if let Some(ref obj) = objs[0] {
                let mut val = VARIANT::default();
                if obj.Get(w!("CurrentTemperature"), 0, &mut val, None, None).is_ok() {
                    let tenths_k = variant_to_i32(&val).map(|v| v as f32);
                    let _ = VariantClear(&mut val);
                    if let Some(dk) = tenths_k {
                        let c = (dk / 10.0) - 273.15;
                        if c > 0.0 && c < 130.0 {
                            return Some(c);
                        }
                    }
                }
            }
        }
        None
    }
}

fn log_helper_once(key: &str, msg: &str) {
    static LOGGED: std::sync::Mutex<Option<std::collections::HashSet<String>>> =
        std::sync::Mutex::new(None);
    if let Ok(mut guard) = LOGGED.lock() {
        let set = guard.get_or_insert_with(std::collections::HashSet::new);
        if !set.insert(key.to_string()) {
            return;
        }
    }
    if let Some(base) = std::env::var_os("ProgramData") {
        let path = PathBuf::from(base).join("Thermo").join("rust_helper.log");
        if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "[{key}] {msg}");
        }
    }
}

unsafe fn variant_to_bstr(v: &VARIANT) -> Option<BSTR> {
    unsafe {
        let inner = &*v.Anonymous.Anonymous;
        if inner.vt == VT_BSTR {
            Some((*inner.Anonymous.bstrVal).clone())
        } else {
            None
        }
    }
}

unsafe fn variant_to_i32(v: &VARIANT) -> Option<i32> {
    unsafe {
        let inner = &*v.Anonymous.Anonymous;
        match inner.vt {
            VT_I4 => Some(inner.Anonymous.lVal),
            VT_UI4 => Some(inner.Anonymous.ulVal as i32),
            VT_I2 => Some(inner.Anonymous.iVal as i32),
            VT_UI2 => Some(inner.Anonymous.uiVal as i32),
            VT_BSTR => (*inner.Anonymous.bstrVal).to_string().parse::<i32>().ok(),
            _ => None,
        }
    }
}

//! Windows 传感器采集，补齐 macOS 通过 IOKit/SMC 拿到的那批指标。
//!
//! - GPU 使用率与加速器数量：PDH 计数器 `\GPU Engine(*)\Utilization Percentage`，
//!   按 LUID 分组求和后取最繁忙的一块 GPU，和 macOS「显示最繁忙的加速器」口径一致。
//! - 电池充电功率：`CallNtPowerInformation(SystemBatteryState)` 的 Rate（毫瓦）。
//! - 温度、风扇、电池健康、循环次数、机型：只存在 WMI 里，放在后台线程每 5 分钟刷新一次，
//!   采样本身不阻塞；WMI 不给或查询失败时保持缺失，界面按「—」显示。
//!
//! 这些指标很多机器本来就不暴露（尤其温度与风扇），一律做安静回退，不向界面抛错。

use std::{
    ffi::c_void,
    sync::{atomic::AtomicBool, atomic::Ordering, Mutex, OnceLock},
    time::Duration,
};

use windows_sys::Win32::{
    Foundation::ERROR_SUCCESS,
    System::{
        Performance::{
            PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData,
            PdhGetFormattedCounterArrayW, PdhOpenQueryW, PDH_FMT_COUNTERVALUE_ITEM_W,
            PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA,
        },
        Power::{CallNtPowerInformation, SystemBatteryState, SYSTEM_BATTERY_STATE},
    },
};

/// 一次采样读到的 Windows 侧指标；缺失即 `None`。
#[derive(Clone, Default)]
pub struct Reading {
    pub gpu_usage: Option<f64>,
    pub gpu_count: Option<u32>,
    pub cpu_temperature: Option<f64>,
    pub fans: Vec<f64>,
    pub battery_health: Option<f64>,
    pub battery_cycles: Option<u32>,
    pub adapter_watts: Option<f64>,
    pub model: String,
    /// WMI 是否已经成功读过一次；没读过和「读过但没有该项」要区分开。
    pub wmi_ready: bool,
}

/// WMI 那份慢数据。查询耗时在百毫秒到数秒之间，只由后台线程刷新。
#[derive(Clone, Default)]
struct Wmi {
    loaded: bool,
    model: String,
    cpu_temperature: Option<f64>,
    fans: Vec<f64>,
    battery_health: Option<f64>,
    battery_cycles: Option<u32>,
}

struct GpuQuery {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
}

// PDH 句柄只做读写访问，不持有 Rust 内存所有权；采样由 `Mutex` 串行化。
unsafe impl Send for GpuQuery {}

static GPU: OnceLock<Mutex<Option<GpuQuery>>> = OnceLock::new();
static WMI: OnceLock<Mutex<Wmi>> = OnceLock::new();
static WMI_STARTED: AtomicBool = AtomicBool::new(false);
/// 最近一次 `read()` 的结果，供同一轮采样里的温度回退复用，避免二次采集。
static LAST: OnceLock<Mutex<Reading>> = OnceLock::new();

fn gpu_slot() -> &'static Mutex<Option<GpuQuery>> {
    GPU.get_or_init(|| Mutex::new(open_gpu_query()))
}

fn wmi_slot() -> &'static Mutex<Wmi> {
    WMI.get_or_init(|| Mutex::new(Wmi::default()))
}

fn last_slot() -> &'static Mutex<Reading> {
    LAST.get_or_init(|| Mutex::new(Reading::default()))
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn open_gpu_query() -> Option<GpuQuery> {
    let mut query: PDH_HQUERY = std::ptr::null_mut();
    if unsafe { PdhOpenQueryW(std::ptr::null(), 0, &mut query) } != ERROR_SUCCESS {
        return None;
    }
    let path = wide(r"\GPU Engine(*)\Utilization Percentage");
    let mut counter: PDH_HCOUNTER = std::ptr::null_mut();
    if unsafe { PdhAddEnglishCounterW(query, path.as_ptr(), 0, &mut counter) } != ERROR_SUCCESS {
        unsafe { PdhCloseQuery(query) };
        return None;
    }
    Some(GpuQuery { query, counter })
}

/// 引擎名形如 `pid_1234_luid_0x00000000_0x0000ABCD_phys_0_eng_0_engtype_3D`，
/// 同一块 GPU 的所有引擎共享 `luid_` 后面的两段十六进制。
fn luid_key(name: &str) -> String {
    let mut parts = name.split('_');
    while let Some(part) = parts.next() {
        if part == "luid" {
            let high = parts.next().unwrap_or_default();
            let low = parts.next().unwrap_or_default();
            return format!("{high}_{low}");
        }
    }
    name.to_owned()
}

unsafe fn wide_string(pointer: *const u16) -> String {
    if pointer.is_null() {
        return String::new();
    }
    let mut length = 0;
    while unsafe { *pointer.add(length) } != 0 && length < 512 {
        length += 1;
    }
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(pointer, length) })
}

fn gpu_sample() -> (Option<f64>, Option<u32>) {
    let Ok(slot) = gpu_slot().lock() else {
        return (None, None);
    };
    let Some(gpu) = slot.as_ref() else {
        return (None, None);
    };
    if unsafe { PdhCollectQueryData(gpu.query) } != ERROR_SUCCESS {
        return (None, None);
    }
    let mut size = 0u32;
    let mut count = 0u32;
    let mut status = unsafe {
        PdhGetFormattedCounterArrayW(
            gpu.counter,
            PDH_FMT_DOUBLE,
            &mut size,
            &mut count,
            std::ptr::null_mut(),
        )
    };
    // 第一次收集还没有样本时 PDH 只回大小或直接无效，等下一轮采样即可。
    if status != PDH_MORE_DATA || size == 0 {
        return (None, None);
    }
    let item_size = std::mem::size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
    let mut buffer = vec![0u8; size as usize + item_size];
    size = buffer.len() as u32;
    status = unsafe {
        PdhGetFormattedCounterArrayW(
            gpu.counter,
            PDH_FMT_DOUBLE,
            &mut size,
            &mut count,
            buffer.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W,
        )
    };
    if status != ERROR_SUCCESS || count == 0 {
        return (None, None);
    }
    let items = unsafe {
        std::slice::from_raw_parts(
            buffer.as_ptr() as *const PDH_FMT_COUNTERVALUE_ITEM_W,
            count as usize,
        )
    };
    let mut adapters: Vec<(String, f64)> = Vec::new();
    for item in items {
        let value = unsafe { item.FmtValue.Anonymous.doubleValue };
        if !value.is_finite() {
            continue;
        }
        let key = luid_key(&unsafe { wide_string(item.szName) });
        match adapters.iter_mut().find(|(existing, _)| *existing == key) {
            Some((_, total)) => *total += value,
            None => adapters.push((key, value)),
        }
    }
    if adapters.is_empty() {
        return (None, None);
    }
    let usage = adapters
        .iter()
        .map(|(_, total)| *total)
        .fold(0.0_f64, f64::max)
        .clamp(0.0, 100.0);
    (Some(usage), u32::try_from(adapters.len()).ok())
}

/// 电池当前功率（瓦）。`Rate` 以毫瓦计，充电时为负，这里统一取绝对值。
fn battery_watts() -> Option<f64> {
    let mut state: SYSTEM_BATTERY_STATE = unsafe { std::mem::zeroed() };
    let status = unsafe {
        CallNtPowerInformation(
            SystemBatteryState,
            std::ptr::null(),
            0,
            &mut state as *mut SYSTEM_BATTERY_STATE as *mut c_void,
            std::mem::size_of::<SYSTEM_BATTERY_STATE>() as u32,
        )
    };
    if status != 0 || !state.BatteryPresent || !state.Charging {
        return None;
    }
    let watts = (state.Rate as f64 / 1000.0).abs();
    (watts > 0.0 && watts < 400.0).then_some(watts)
}

/// 只读 WMI：机型、热区温度、风扇、电池设计容量与实际容量、循环次数。
/// 查询失败的项留空，PowerShell 不可用时整段为 `None`。
const WMI_SCRIPT: &str = r#"
$ErrorActionPreference='SilentlyContinue'
$out=[ordered]@{}
$system=Get-CimInstance -ClassName Win32_ComputerSystem
if($system){$out.model=(($system.Manufacturer+' '+$system.Model).Trim())}
$zones=Get-CimInstance -Namespace root/wmi -ClassName MSAcpi_ThermalZoneTemperature
if($zones){$out.temp=($zones|ForEach-Object{($_.CurrentTemperature/10)-273.15}|Measure-Object -Maximum).Maximum}
$fans=Get-CimInstance -ClassName Win32_Fan
if($fans){$out.fans=@($fans|ForEach-Object{[double]$_.DesiredSpeed})}
$static=Get-CimInstance -Namespace root/wmi -ClassName BatteryStaticData
if($static){$out.design=($static|Measure-Object -Property DesignedCapacity -Maximum).Maximum;$out.cycles=($static|Measure-Object -Property CycleCount -Maximum).Maximum}
$full=Get-CimInstance -Namespace root/wmi -ClassName BatteryFullChargedCapacity
if($full){$out.full=($full|Measure-Object -Property FullChargedCapacity -Maximum).Maximum}
$out|ConvertTo-Json -Compress
"#;

fn query_wmi() -> Option<Wmi> {
    let root = std::env::var_os("SystemRoot")?;
    let shell = std::path::PathBuf::from(root)
        .join("System32")
        .join("WindowsPowerShell")
        .join("v1.0")
        .join("powershell.exe");
    if !shell.is_file() {
        return None;
    }
    let output = std::process::Command::new(shell)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            WMI_SCRIPT,
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_wmi(&String::from_utf8_lossy(&output.stdout))
}

fn parse_wmi(text: &str) -> Option<Wmi> {
    let value: serde_json::Value = serde_json::from_str(text.trim()).ok()?;
    let number = |key: &str| value.get(key).and_then(serde_json::Value::as_f64);
    let design = number("design").filter(|capacity| *capacity > 100.0);
    let full = number("full").filter(|capacity| *capacity > 100.0);
    let fans = value
        .get("fans")
        .and_then(serde_json::Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(serde_json::Value::as_f64)
                .filter(|rpm| (1.0..=30_000.0).contains(rpm))
                .take(8)
                .collect()
        })
        .unwrap_or_default();
    Some(Wmi {
        loaded: true,
        model: value
            .get("model")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_owned(),
        cpu_temperature: number("temp").filter(|celsius| (0.0..130.0).contains(celsius)),
        fans,
        // 和 macOS 口径一致：健康度是 0–100 的百分比。
        battery_health: design
            .zip(full)
            .map(|(design, full)| (100.0 * full / design).min(100.0)),
        battery_cycles: number("cycles").map(|cycles| cycles as u32),
    })
}

fn refresh_wmi_forever() {
    loop {
        if let Some(reading) = query_wmi() {
            if let Ok(mut slot) = wmi_slot().lock() {
                *slot = reading;
            }
        }
        std::thread::sleep(Duration::from_secs(300));
    }
}

/// 第一次采样时拉起后台线程，之后的采样只读缓存，不阻塞界面。
fn ensure_wmi() {
    if WMI_STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("deskpulse-wmi".into())
        .spawn(refresh_wmi_forever);
    if spawned.is_err() {
        WMI_STARTED.store(false, Ordering::Relaxed);
    }
}

/// 采样一次。GPU 与电池功率实时读取，其余读 WMI 缓存。
pub fn read() -> Reading {
    ensure_wmi();
    let (gpu_usage, gpu_count) = gpu_sample();
    let wmi = wmi_slot()
        .lock()
        .map(|slot| slot.clone())
        .unwrap_or_default();
    let reading = Reading {
        gpu_usage,
        gpu_count,
        cpu_temperature: wmi.cpu_temperature,
        fans: wmi.fans,
        battery_health: wmi.battery_health,
        battery_cycles: wmi.battery_cycles,
        adapter_watts: battery_watts(),
        model: wmi.model,
        wmi_ready: wmi.loaded,
    };
    if let Ok(mut last) = last_slot().lock() {
        *last = reading.clone();
    }
    reading
}

/// 同一轮采样里已经读过的 CPU 温度，避免重复查询 WMI。
pub fn cached_cpu_temperature() -> Option<f64> {
    last_slot()
        .lock()
        .ok()
        .and_then(|slot| slot.cpu_temperature)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_without_panicking() {
        // GPU 与 WMI 在部分机器上不可用，这里只要求采样不崩溃、数值落在合理区间。
        let reading = read();
        assert!(reading
            .gpu_usage
            .is_none_or(|value| (0.0..=100.0).contains(&value)));
        assert!(reading
            .battery_health
            .is_none_or(|value| (0.0..=100.0).contains(&value)));
        assert!(reading
            .fans
            .iter()
            .all(|rpm| (1.0..=30_000.0).contains(rpm)));
        assert!(reading.adapter_watts.is_none_or(|watts| watts < 400.0));
    }

    #[test]
    fn groups_gpu_engine_names_by_luid() {
        assert_eq!(
            luid_key("pid_1234_luid_0x00000000_0x0000ABCD_phys_0_eng_1_engtype_3D"),
            "0x00000000_0x0000ABCD"
        );
        assert_eq!(
            luid_key("pid_9_luid_0x00000000_0x0000BEEF_phys_0_eng_0_engtype_Copy"),
            "0x00000000_0x0000BEEF"
        );
        assert_eq!(luid_key("unexpected"), "unexpected");
    }

    #[test]
    fn parses_wmi_payload() {
        let reading = parse_wmi(
            r#"{"model":"LENOVO 20XW","temp":61.5,"fans":[2400,0],"design":57000,"full":48450,"cycles":137}"#,
        )
        .expect("payload");
        assert_eq!(reading.model, "LENOVO 20XW");
        assert_eq!(reading.cpu_temperature, Some(61.5));
        assert_eq!(reading.fans, vec![2400.0]);
        assert_eq!(reading.battery_cycles, Some(137));
        let health = reading.battery_health.expect("health");
        assert!((health - 85.0).abs() < 0.1, "health = {health}");
        assert!(parse_wmi("not json").is_none());
    }
}

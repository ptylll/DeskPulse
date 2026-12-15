pub(crate) mod weather;
#[cfg(windows)]
mod win_sensors;

use serde::Serialize;
use std::{
    ffi::{c_char, CStr},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use sysinfo::{Components, Disks, Networks, ProcessRefreshKind, ProcessesToUpdate, System};
use tauri::{
    image::Image,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, PhysicalPosition, PhysicalSize, State, WindowEvent,
};

#[derive(Clone, Serialize)]
struct Process {
    pid: u32,
    name: String,
    memory: u64,
    cpu: f32,
}

#[derive(Clone, Serialize)]
struct Battery {
    percent: u8,
    source: &'static str,
    charging: bool,
}

#[repr(C)]
struct Sensors {
    thermal: i32,
    memory_pressure: i32,
    gpu_count: i32,
    fan_count: i32,
    battery_cycles: i32,
    gpu_usage: f64,
    gpu_temperature: f64,
    battery_health: f64,
    adapter_watts: f64,
    fans: [f64; 8],
    interface: [c_char; 32],
    model: [c_char; 64],
}

#[cfg(target_os = "macos")]
extern "C" {
    fn dl_read_sensors(output: *mut Sensors);
    fn dl_set_dock_icon(bytes: *const u8, length: usize);
}

#[cfg(target_os = "macos")]
fn sensors() -> Sensors {
    // C fills all fields and terminates the initialized string buffers.
    let mut values: Sensors = unsafe { std::mem::zeroed() };
    unsafe {
        dl_read_sensors(&mut values);
    }
    values
}

#[cfg(windows)]
fn sensors() -> Sensors {
    let reading = win_sensors::read();
    let mut fans = [-1.0; 8];
    for (index, rpm) in reading.fans.iter().take(fans.len()).enumerate() {
        fans[index] = *rpm;
    }
    // `Sensors` 是 macOS 原生层的 C 结构，机型用 UTF-8 字节写进定长缓冲，和 `hardware_string` 对应。
    let mut model = [0 as c_char; 64];
    let bytes = reading.model.as_bytes();
    let length = bytes.len().min(model.len().saturating_sub(1));
    for (slot, byte) in model.iter_mut().zip(bytes.iter().take(length)) {
        *slot = *byte as c_char;
    }
    Sensors {
        thermal: -1,
        memory_pressure: -1,
        gpu_count: reading
            .gpu_count
            .and_then(|count| i32::try_from(count).ok())
            .unwrap_or(-1),
        // WMI 还没回来时说「未知」，回来确实没有风扇才说「无风扇」。
        fan_count: if reading.wmi_ready {
            i32::try_from(reading.fans.len()).unwrap_or(-1)
        } else {
            -1
        },
        battery_cycles: reading
            .battery_cycles
            .and_then(|cycles| i32::try_from(cycles).ok())
            .unwrap_or(-1),
        gpu_usage: reading.gpu_usage.unwrap_or(-1.0),
        gpu_temperature: -1.0,
        battery_health: reading.battery_health.unwrap_or(-1.0),
        adapter_watts: reading.adapter_watts.unwrap_or(-1.0),
        fans,
        interface: [0; 32],
        model,
    }
}

fn hardware_string(buffer: &[c_char]) -> String {
    let bytes: Vec<u8> = buffer.iter().map(|byte| *byte as u8).collect();
    CStr::from_bytes_until_nul(&bytes)
        .map(|text| text.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn reading(value: f64) -> Option<f64> {
    (value.is_finite() && value >= 0.0).then_some(value)
}

fn count(value: i32) -> Option<u32> {
    value.try_into().ok()
}

/// CPU 温度的第二数据源。macOS 由 components 与原生传感器覆盖，这里只给 Windows 用 WMI 的热区读数。
#[cfg(windows)]
fn platform_cpu_temperature() -> Option<f32> {
    win_sensors::cached_cpu_temperature().map(|celsius| celsius as f32)
}

#[cfg(target_os = "macos")]
fn platform_cpu_temperature() -> Option<f32> {
    None
}

#[derive(Clone, Serialize)]
pub struct Snapshot {
    cpu: Option<f32>,
    cores: usize,
    physical_cores: Option<usize>,
    cpu_name: String,
    model: String,
    cpu_temperature: Option<f32>,
    load: [f64; 3],
    thermal: i32,
    gpu: Option<f64>,
    gpu_temperature: Option<f64>,
    gpu_count: u32,
    memory_used: u64,
    memory_total: u64,
    memory_pressure: Option<u32>,
    swap_used: u64,
    swap_total: u64,
    disk: Option<(u64, u64)>,
    disk_rates: Option<(u64, u64)>,
    network: Option<(u64, u64)>,
    network_interface: String,
    network_totals: (u64, u64),
    battery: Option<Battery>,
    battery_health: Option<f64>,
    battery_cycles: Option<u32>,
    adapter_watts: Option<f64>,
    fan_count: Option<u32>,
    fans: Vec<(usize, f64)>,
    uptime: u64,
    os: String,
    os_name: &'static str,
    processes: Vec<Process>,
}

pub struct Sampler {
    system: System,
    disks: Disks,
    networks: Networks,
    components: Components,
    sampled: Option<Instant>,
    cached: Option<Snapshot>,
    battery: Option<Battery>,
    battery_at: Option<Instant>,
}

impl Default for Sampler {
    fn default() -> Self {
        Self {
            system: System::new(),
            disks: Disks::new(),
            networks: Networks::new(),
            components: Components::new(),
            sampled: None,
            cached: None,
            battery: None,
            battery_at: None,
        }
    }
}

#[cfg(target_os = "macos")]
fn battery() -> Option<Battery> {
    let output = std::process::Command::new("/usr/bin/pmset")
        .args(["-g", "batt"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let output = String::from_utf8_lossy(&output.stdout);
    let line = output
        .lines()
        .find(|line| line.contains("InternalBattery"))?;
    let percent = line
        .split_whitespace()
        .find_map(|part| part.strip_suffix("%;")?.parse::<u8>().ok())?;
    Some(Battery {
        percent,
        source: if output.contains("AC Power") {
            "电源适配器"
        } else {
            "电池供电"
        },
        charging: line.split(';').any(|part| part.trim() == "charging"),
    })
}

#[cfg(windows)]
fn battery() -> Option<Battery> {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

    // BatteryFlag: 128 表示没有电池，255 表示未知。
    const NO_BATTERY: u8 = 128;
    let mut status: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    if unsafe { GetSystemPowerStatus(&mut status) } == 0 || status.BatteryLifePercent > 100 {
        return None;
    }
    if status.BatteryFlag == NO_BATTERY || status.BatteryFlag == 255 {
        return None;
    }
    Some(Battery {
        percent: status.BatteryLifePercent,
        source: if status.ACLineStatus == 1 {
            "电源适配器"
        } else {
            "电池供电"
        },
        charging: status.BatteryFlag & 8 != 0,
    })
}

fn per_second(counters: (u64, u64), interval: Duration) -> (u64, u64) {
    let seconds = interval.as_secs_f64();
    (
        (counters.0 as f64 / seconds) as u64,
        (counters.1 as f64 / seconds) as u64,
    )
}

impl Sampler {
    fn sample(&mut self) -> Snapshot {
        let now = Instant::now();
        if let (Some(previous), Some(cached)) = (self.sampled, &self.cached) {
            if now - previous < Duration::from_millis(750) {
                return cached.clone();
            }
        }
        let elapsed = self
            .sampled
            .replace(now)
            .map(|previous| now - previous)
            .filter(|duration| !duration.is_zero());
        self.system.refresh_cpu_usage();
        self.system.refresh_memory();
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_cpu().with_memory(),
        );
        self.disks.refresh(true);
        self.networks.refresh(true);
        self.components.refresh(true);
        if self
            .battery_at
            .is_none_or(|previous| now - previous >= Duration::from_secs(10))
        {
            self.battery_at = Some(now);
            self.battery = battery();
        }
        let extra = sensors();
        let component_temperature = |kind: &str| {
            self.components
                .iter()
                .filter(|component| component.label().to_ascii_lowercase().contains(kind))
                .filter_map(|component| {
                    component
                        .temperature()
                        .filter(|reading| (1.0..130.0).contains(reading))
                })
                .reduce(f32::max)
        };
        let cpu_temperature = component_temperature("cpu").or_else(platform_cpu_temperature);
        let gpu_temperature =
            reading(extra.gpu_temperature).or_else(|| component_temperature("gpu").map(f64::from));
        let volumes = &self.disks;
        #[cfg(target_os = "macos")]
        let disk = volumes
            .iter()
            .find(|disk| disk.mount_point() == std::path::Path::new("/System/Volumes/Data"))
            .or_else(|| {
                volumes
                    .iter()
                    .find(|disk| disk.mount_point() == std::path::Path::new("/"))
            });
        #[cfg(windows)]
        let disk = volumes
            .iter()
            .find(|disk| {
                std::env::var_os("SystemDrive").is_some_and(|drive| {
                    disk.mount_point()
                        .to_string_lossy()
                        .trim_end_matches('\\')
                        .eq_ignore_ascii_case(&drive.to_string_lossy())
                })
            })
            .or_else(|| volumes.iter().next());
        let disk_rates = disk.zip(elapsed).and_then(|(disk, interval)| {
            let usage = disk.usage();
            (usage.total_read_bytes > 0 || usage.total_written_bytes > 0)
                .then(|| per_second((usage.read_bytes, usage.written_bytes), interval))
        });
        let primary = hardware_string(&extra.interface);
        let mut counters = (0u64, 0u64);
        let mut lifetime = (0u64, 0u64);
        for (name, interface) in self.networks.iter() {
            if (!primary.is_empty() && name != &primary)
                || (primary.is_empty() && cfg!(target_os = "macos") && !name.starts_with("en"))
            {
                continue;
            }
            counters.0 = counters.0.saturating_add(interface.received());
            counters.1 = counters.1.saturating_add(interface.transmitted());
            lifetime.0 = lifetime.0.saturating_add(interface.total_received());
            lifetime.1 = lifetime.1.saturating_add(interface.total_transmitted());
        }
        let mut processes: Vec<_> = self
            .system
            .processes()
            .values()
            .filter(|process| process.memory() > 0)
            .map(|process| Process {
                pid: process.pid().as_u32(),
                name: process.name().to_string_lossy().into_owned(),
                memory: process.memory(),
                cpu: process.cpu_usage(),
            })
            .collect();
        processes.sort_unstable_by_key(|process| (std::cmp::Reverse(process.memory), process.pid));
        let load = System::load_average();
        let snapshot = Snapshot {
            cpu: elapsed.map(|_| self.system.global_cpu_usage()),
            cores: self.system.cpus().len(),
            physical_cores: self.system.physical_core_count(),
            cpu_name: self
                .system
                .cpus()
                .first()
                .map(|cpu| cpu.brand().trim().to_owned())
                .unwrap_or_default(),
            model: hardware_string(&extra.model),
            cpu_temperature,
            load: [load.one, load.five, load.fifteen],
            thermal: extra.thermal,
            gpu: reading(extra.gpu_usage),
            gpu_temperature,
            gpu_count: count(extra.gpu_count).unwrap_or_default(),
            memory_used: self.system.used_memory(),
            memory_total: self.system.total_memory(),
            memory_pressure: count(extra.memory_pressure),
            swap_used: self.system.used_swap(),
            swap_total: self.system.total_swap(),
            disk: disk.map(|disk| (disk.available_space(), disk.total_space())),
            disk_rates,
            network: elapsed.map(|interval| per_second(counters, interval)),
            network_interface: primary,
            network_totals: lifetime,
            battery: self.battery.clone(),
            battery_health: reading(extra.battery_health),
            battery_cycles: count(extra.battery_cycles),
            adapter_watts: reading(extra.adapter_watts),
            fan_count: count(extra.fan_count),
            fans: extra
                .fans
                .iter()
                .enumerate()
                .filter_map(|(index, &rpm)| reading(rpm).map(|value| (index + 1, value)))
                .collect(),
            uptime: System::uptime(),
            os: System::os_version().unwrap_or_default(),
            os_name: if cfg!(windows) { "Windows" } else { "macOS" },
            processes,
        };
        self.cached = Some(snapshot.clone());
        snapshot
    }
}

#[tauri::command]
pub async fn system_status(state: State<'_, Arc<Mutex<Sampler>>>) -> Result<Snapshot, String> {
    let sampler = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || {
        Ok(sampler.lock().map_err(|error| error.to_string())?.sample())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn open_main(app: AppHandle) -> Result<(), String> {
    if let Some(popup) = app.get_webview_window("status") {
        let _ = popup.hide();
    }
    let window = app.get_webview_window("main").ok_or("主窗口不可用")?;
    window
        .show()
        .and_then(|_| window.unminimize())
        .and_then(|_| window.set_focus())
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn open_dashboard(app: AppHandle) -> Result<(), String> {
    open_main(app.clone())?;
    let window = app.get_webview_window("main").ok_or("主窗口不可用")?;
    window
        .eval("window.dispatchEvent(new Event('disklens-open-status'))")
        .map_err(|error| error.to_string())
}

#[cfg(target_os = "macos")]
pub fn set_brand_theme(app: &AppHandle, dark: bool) -> Result<(), String> {
    let bytes: &[u8] = if dark {
        include_bytes!("../../icons/icon.png")
    } else {
        include_bytes!("../../icons/icon-mac-light.png")
    };
    app.run_on_main_thread(move || unsafe {
        dl_set_dock_icon(bytes.as_ptr(), bytes.len());
    })
    .map_err(|error| error.to_string())
}

#[cfg(windows)]
pub fn set_brand_theme(app: &AppHandle, dark: bool) -> Result<(), String> {
    let bytes: &[u8] = if dark {
        include_bytes!("../../icons/tray-windows.png")
    } else {
        include_bytes!("../../icons/icon-windows-light.png")
    };
    let icon = Image::from_bytes(bytes).map_err(|error| error.to_string())?;
    if let Some(tray) = app.tray_by_id("status") {
        tray.set_icon(Some(icon.clone()))
            .map_err(|error| error.to_string())?;
    }
    if let Some(window) = app.get_webview_window("main") {
        window.set_icon(icon).map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn capture_seconds_label(seconds: u64) -> String {
    format!("延时截图 · {seconds} 秒")
}

/// 「更新…」在检测到新版本后变成「更新 · 有新版本…」，点一下即开始安装。
fn update_label(available: bool) -> &'static str {
    if available {
        "更新 · 有新版本…"
    } else {
        "更新…"
    }
}

fn tray_tooltip(available: bool) -> &'static str {
    if available {
        "桌面脉搏 · 有新版本"
    } else {
        "桌面脉搏 状态"
    }
}

fn build_menu(
    app: &AppHandle,
    seconds: u64,
    update_available: bool,
) -> tauri::Result<Menu<tauri::Wry>> {
    let open = MenuItem::with_id(app, "open", "打开 桌面脉搏", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出 桌面脉搏", true, None::<&str>)?;
    let capture = MenuItem::with_id(app, "capture", "截图工作台", true, None::<&str>)?;
    let quick = MenuItem::with_id(app, "quick-capture", "区域截图", true, None::<&str>)?;
    let delayed = MenuItem::with_id(
        app,
        "menu-capture",
        capture_seconds_label(seconds),
        true,
        None::<&str>,
    )?;
    let update = MenuItem::with_id(
        app,
        "update",
        update_label(update_available),
        true,
        None::<&str>,
    )?;
    let trends = MenuItem::with_id(app, "trends", "应用趋势…", true, None::<&str>)?;
    let theme = MenuItem::with_id(app, "theme", "主题…", true, None::<&str>)?;
    let capture_settings =
        MenuItem::with_id(app, "capture-settings", "截图设置…", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &open,
            &update,
            &theme,
            &capture,
            &quick,
            &delayed,
            &capture_settings,
            &trends,
            &quit,
        ],
    )?;
    Ok(menu)
}

static MENU_SECONDS: AtomicU64 = AtomicU64::new(3);
static UPDATE_AVAILABLE: AtomicBool = AtomicBool::new(false);

/// 按当前延时秒数与更新状态重建托盘菜单；两端同一份结构和文案。
fn refresh_menu(app: &AppHandle) -> Result<(), String> {
    let seconds = MENU_SECONDS.load(Ordering::Relaxed);
    let available = UPDATE_AVAILABLE.load(Ordering::Relaxed);
    let menu = build_menu(app, seconds, available).map_err(|error| error.to_string())?;
    let tray = app.tray_by_id("status").ok_or("状态栏不可用")?;
    tray.set_menu(Some(menu))
        .map_err(|error| error.to_string())?;
    tray.set_tooltip(Some(tray_tooltip(available)))
        .map_err(|error| error.to_string())
}

/// 延时秒数变化后重建托盘菜单，让「延时截图 · N 秒」与实际等待时长一致。
pub fn refresh_capture_menu(app: &AppHandle, seconds: u64) -> Result<(), String> {
    MENU_SECONDS.store(seconds, Ordering::Relaxed);
    refresh_menu(app)
}

/// 前端检查到新版本后调用：改菜单文案与提示，不参与是否真的可更新的判断。
#[tauri::command]
pub fn set_update_available(app: AppHandle, available: bool) -> Result<(), String> {
    if UPDATE_AVAILABLE.swap(available, Ordering::Relaxed) == available {
        return Ok(());
    }
    refresh_menu(&app)
}

/// 托盘右键菜单是这些面板的统一入口：先拉起主窗口，再通知它打开对应对话框。
/// 打开主窗口并切到指定面板。托盘菜单与通知点击共用同一个入口。
pub fn open_main_panel(app: &AppHandle, event: &str) {
    let _ = open_main(app.clone());
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.eval(format!("window.dispatchEvent(new Event('{event}'))"));
    }
}

/// 点系统通知后回到应用趋势页：先唤起主窗口，再派发同一个事件。
pub fn open_trends(app: &AppHandle) {
    open_main_panel(app, "disklens-open-trends");
}

pub fn setup(app: &AppHandle, delay_seconds: u64) -> tauri::Result<()> {
    MENU_SECONDS.store(delay_seconds, Ordering::Relaxed);
    let menu = build_menu(app, delay_seconds, false)?;
    let tray = TrayIconBuilder::with_id("status");
    #[cfg(target_os = "macos")]
    let tray = tray.icon_templated(Image::from_bytes(include_bytes!("../../icons/tray.png"))?);
    #[cfg(windows)]
    let tray = tray.icon(Image::from_bytes(include_bytes!(
        "../../icons/tray-windows.png"
    ))?);
    tray.tooltip(tray_tooltip(false))
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => {
                let _ = open_main(app.clone());
            }
            "capture" => {
                let _ = crate::capture::open_capture(app.clone());
            }
            "quick-capture" => crate::capture::quick_capture(app.clone(), false),
            "menu-capture" => crate::capture::quick_capture(app.clone(), true),
            "update" => open_main_panel(app, "disklens-open-update"),
            "theme" => open_main_panel(app, "disklens-open-theme"),
            "capture-settings" => open_main_panel(app, "disklens-open-settings"),
            "trends" => open_main_panel(app, "disklens-open-trends"),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                position,
                ..
            } = event
            else {
                return;
            };
            let Some(window) = tray.app_handle().get_webview_window("status") else {
                return;
            };
            if window.is_visible().unwrap_or(false) {
                let _ = window.hide();
                return;
            }
            if let Ok(Some(monitor)) = window.monitor_from_point(position.x, position.y) {
                let work = monitor.work_area();
                let width = ((420.0 * monitor.scale_factor()) as u32).min(work.size.width);
                let height = ((710.0 * monitor.scale_factor()) as u32)
                    .min(work.size.height.saturating_sub(12));
                let x = (position.x as i32 - width as i32 / 2).clamp(
                    work.position.x,
                    work.position.x + (work.size.width - width) as i32,
                );
                let _ = window.set_size(PhysicalSize::new(width, height));
                #[cfg(target_os = "macos")]
                let y = work.position.y + 6;
                #[cfg(windows)]
                let y = (position.y as i32 - height as i32 - 6).clamp(
                    work.position.y,
                    work.position.y + (work.size.height - height) as i32,
                );
                let _ = window.set_position(PhysicalPosition::new(x, y));
            }
            let _ = window.show();
            let _ = window.set_focus();
        })
        .build(app)?;
    Ok(())
}

pub fn window_event(window: &tauri::Window, event: &WindowEvent) {
    if window.label() == "status" && matches!(event, WindowEvent::Focused(false)) {
        let _ = window.hide();
    }
    if let WindowEvent::CloseRequested { api, .. } = event {
        if window.label().starts_with("pin-") {
            return;
        }
        api.prevent_close();
        let _ = window.hide();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_state_drives_tray_labels() {
        assert_eq!(update_label(false), "更新…");
        assert_eq!(update_label(true), "更新 · 有新版本…");
        assert_eq!(tray_tooltip(false), "桌面脉搏 状态");
        assert_eq!(tray_tooltip(true), "桌面脉搏 · 有新版本");
        assert_eq!(capture_seconds_label(5), "延时截图 · 5 秒");
    }

    #[test]
    fn samples_host_telemetry() {
        let mut sampler = Sampler::default();
        let first = sampler.sample();
        assert!(first.cores > 0);
        assert!(first.memory_total >= first.memory_used && first.memory_total > 0);
        assert!(first.cpu.is_none());
        assert!(!first.processes.is_empty());

        std::thread::sleep(Duration::from_millis(800));
        let second = sampler.sample();
        assert!(second.cpu.is_some_and(|cpu| (0.0..=100.0).contains(&cpu)));
        assert!(second.network.is_some());
    }
}

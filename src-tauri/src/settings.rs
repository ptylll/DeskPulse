use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf, sync::Mutex};
use tauri::{AppHandle, Manager, State};

const SETTINGS_FILE: &str = "capture-settings.json";
const MIN_DELAY_SECONDS: u64 = 1;
const MAX_DELAY_SECONDS: u64 = 10;

#[derive(Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct ShortcutSetting {
    pub enabled: bool,
    /// KeyboardEvent.code 值，例如 KeyX、Digit1、F5。
    pub code: String,
    pub meta: bool,
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
}

impl Default for ShortcutSetting {
    fn default() -> Self {
        // macOS 默认 ⌘⇧X；Windows 默认 Ctrl+Shift+X。
        #[cfg(windows)]
        let (meta, ctrl) = (false, true);
        #[cfg(not(windows))]
        let (meta, ctrl) = (true, false);
        Self {
            enabled: true,
            code: "KeyX".into(),
            meta,
            shift: true,
            alt: false,
            ctrl,
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct DelaySetting {
    pub enabled: bool,
    pub seconds: u64,
}

impl Default for DelaySetting {
    fn default() -> Self {
        Self {
            enabled: false,
            seconds: 3,
        }
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct CaptureSettings {
    pub shortcut: ShortcutSetting,
    pub delay: DelaySetting,
}

impl CaptureSettings {
    fn normalized(mut self) -> Self {
        self.delay.seconds = self
            .delay
            .seconds
            .clamp(MIN_DELAY_SECONDS, MAX_DELAY_SECONDS);
        self
    }
}

pub struct SettingsState {
    settings: Mutex<CaptureSettings>,
}

impl SettingsState {
    pub fn new(settings: CaptureSettings) -> Self {
        Self {
            settings: Mutex::new(settings),
        }
    }
}

fn settings_path(app: &AppHandle) -> Result<PathBuf, String> {
    let directory = app
        .path()
        .app_config_dir()
        .map_err(|error| error.to_string())?;
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    Ok(directory.join(SETTINGS_FILE))
}

pub fn load(app: &AppHandle) -> CaptureSettings {
    settings_path(app)
        .ok()
        .and_then(|file| fs::read(file).ok())
        .and_then(|bytes| serde_json::from_slice::<CaptureSettings>(&bytes).ok())
        .map(CaptureSettings::normalized)
        .unwrap_or_default()
}

fn store(app: &AppHandle, settings: &CaptureSettings) -> Result<(), String> {
    let path = settings_path(app)?;
    let bytes = serde_json::to_vec_pretty(settings).map_err(|error| error.to_string())?;
    fs::write(path, bytes).map_err(|error| error.to_string())
}

#[tauri::command]
pub fn capture_settings(state: State<'_, SettingsState>) -> Result<CaptureSettings, String> {
    state
        .settings
        .lock()
        .map(|settings| settings.clone())
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn save_capture_shortcut(
    app: AppHandle,
    state: State<'_, SettingsState>,
    shortcut: ShortcutSetting,
) -> Result<(), String> {
    let previous = state
        .settings
        .lock()
        .map(|settings| settings.shortcut.clone())
        .map_err(|error| error.to_string())?;
    if let Err(error) = crate::capture::apply_shortcut(&shortcut) {
        // 新组合不可用时回退到上一次的可用设置。
        let _ = crate::capture::apply_shortcut(&previous);
        return Err(error);
    }
    let next = {
        let mut settings = state.settings.lock().map_err(|error| error.to_string())?;
        settings.shortcut = shortcut;
        settings.clone()
    };
    store(&app, &next)
}

#[tauri::command]
pub fn save_capture_delay(
    app: AppHandle,
    state: State<'_, SettingsState>,
    delay: DelaySetting,
) -> Result<(), String> {
    let next = {
        let mut settings = state.settings.lock().map_err(|error| error.to_string())?;
        settings.delay = DelaySetting {
            enabled: delay.enabled,
            seconds: delay.seconds.clamp(MIN_DELAY_SECONDS, MAX_DELAY_SECONDS),
        };
        settings.clone()
    };
    crate::capture::set_delay(next.delay.seconds);
    if let Err(error) = crate::status::refresh_capture_menu(&app, next.delay.seconds) {
        // 菜单刷新失败不应阻止设置生效，下次启动会重新读取。
        eprintln!("deskpulse: 刷新截图菜单失败：{error}");
    }
    store(&app, &next)
}

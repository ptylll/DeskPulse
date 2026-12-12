//! 应用生命周期相关的命令：开机自启、日志位置与诊断导出。

use std::path::{Path, PathBuf};
use std::process::Command;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_dialog::DialogExt;

use crate::settings::SettingsState;

#[tauri::command]
pub fn autostart_enabled(app: AppHandle) -> Result<bool, String> {
    app.autolaunch()
        .is_enabled()
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn set_autostart(app: AppHandle, enabled: bool) -> Result<(), String> {
    let launcher = app.autolaunch();
    let result = if enabled {
        launcher.enable()
    } else {
        launcher.disable()
    };
    result.map_err(|error| error.to_string())?;
    log::info!("开机自启已{}", if enabled { "开启" } else { "关闭" });
    Ok(())
}

fn log_directory(app: &AppHandle) -> Result<PathBuf, String> {
    app.path().app_log_dir().map_err(|error| error.to_string())
}

/// 打开日志目录；目录还不存在时先创建，避免打开失败。
#[tauri::command]
pub fn open_log_folder(app: AppHandle) -> Result<(), String> {
    let directory = log_directory(&app)?;
    std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    open_directory(&directory)
}

fn open_directory(directory: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = Command::new("/usr/bin/open");
        command.arg(directory);
        command
    };
    #[cfg(windows)]
    let mut command = {
        let root = std::env::var_os("SystemRoot").ok_or("找不到 Windows 系统目录")?;
        let mut command = Command::new(PathBuf::from(root).join("explorer.exe"));
        command.arg(directory);
        command
    };
    command
        .spawn()
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// 取日志目录里最新的日志文件末尾若干行。
fn log_tail(app: &AppHandle, lines: usize) -> String {
    let Ok(directory) = log_directory(app) else {
        return String::from("（无法定位日志目录）");
    };
    let Ok(entries) = std::fs::read_dir(&directory) else {
        return format!("（日志目录为空：{}）", directory.display());
    };
    let newest = entries
        .flatten()
        .filter(|entry| entry.path().is_file())
        .max_by_key(|entry| entry.metadata().and_then(|meta| meta.modified()).ok());
    let Some(entry) = newest else {
        return String::from("（还没有日志文件）");
    };
    match std::fs::read_to_string(entry.path()) {
        Ok(text) => {
            let tail: Vec<&str> = text.lines().rev().take(lines).collect();
            tail.into_iter().rev().collect::<Vec<_>>().join("\n")
        }
        Err(error) => format!("（读取日志失败：{error}）"),
    }
}

/// 把版本、平台、当前设置与日志尾部写成一个文本文件，由用户选择保存位置。
#[tauri::command]
pub async fn export_diagnostics(
    app: AppHandle,
    window: tauri::WebviewWindow,
    state: State<'_, SettingsState>,
) -> Result<Option<String>, String> {
    let snapshot = state.snapshot()?;
    let settings = serde_json::to_string_pretty(&snapshot).map_err(|error| error.to_string())?;
    let log_path = log_directory(&app)
        .map(|path| path.display().to_string())
        .unwrap_or_else(|error| error);
    let report = format!(
        "桌面脉搏诊断信息\n版本：{}\n平台：{} {}\n设置文件：{}\n日志目录：{}\n\n===== 当前设置 =====\n{}\n\n===== 日志（末尾 200 行） =====\n{}\n",
        app.package_info().version,
        std::env::consts::OS,
        std::env::consts::ARCH,
        app.path()
            .app_config_dir()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|error| error.to_string()),
        log_path,
        settings,
        log_tail(&app, 200),
    );

    let (send, mut receive) = tauri::async_runtime::channel(1);
    app.dialog()
        .file()
        .add_filter("文本", &["txt"])
        .set_file_name("桌面脉搏-诊断.txt")
        .set_parent(&window)
        .save_file(move |picked| {
            let _ = send.try_send(picked);
        });
    let Some(path) = receive.recv().await.flatten() else {
        return Ok(None);
    };
    let path = path.into_path().map_err(|error| error.to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        std::fs::write(&path, report).map_err(|error| error.to_string())?;
        Ok::<_, String>(path)
    })
    .await
    .map_err(|error| error.to_string())?
    .map(|path| Some(path.to_string_lossy().into_owned()))
}

//! Windows 目录身份与卷信息：清理扫描与执行前复核共用。
//!
//! 标准库只在 nightly 提供 `MetadataExt::file_index` / `volume_serial_number`，这里改用
//! `CreateFileW` + `GetFileInformationByHandle`，一次句柄调用拿到卷序列号与文件索引。

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, GetFileInformationByHandle, GetVolumeInformationW, GetVolumePathNameW,
    BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, FILE_READ_ATTRIBUTES,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};

const MAX_VOLUME_PATH: usize = 260;

fn wide(path: &Path) -> Vec<u16> {
    OsStr::new(path.as_os_str())
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// 目录身份：卷序列号 + 文件索引。删除重建的目录索引会变，执行前据此拒绝已变化的目标。
pub fn directory_identity(path: &Path) -> Option<String> {
    let name = wide(path);
    // FILE_FLAG_BACKUP_SEMANTICS 才能打开目录句柄；不写访问权限，避免只读属性挡住取样。
    let handle = unsafe {
        CreateFileW(
            name.as_ptr(),
            FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
        return None;
    }
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    let ok = unsafe { GetFileInformationByHandle(handle, &mut info) };
    unsafe { CloseHandle(handle) };
    if ok == 0 {
        return None;
    }
    Some(format!(
        "{}:{}:{}",
        info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow
    ))
}

fn volume_root(path: &Path) -> Option<PathBuf> {
    let name = wide(path);
    let mut buffer = vec![0u16; MAX_VOLUME_PATH];
    let ok = unsafe { GetVolumePathNameW(name.as_ptr(), buffer.as_mut_ptr(), buffer.len() as u32) };
    if ok == 0 {
        return None;
    }
    let len = buffer.iter().position(|unit| *unit == 0).unwrap_or(0);
    if len == 0 {
        return None;
    }
    Some(PathBuf::from(String::from_utf16_lossy(&buffer[..len])))
}

/// 卷序列号：不同卷（例如目标是指向另一块磁盘的挂载点）不参与清理。
pub fn volume_serial(path: &Path) -> Option<u32> {
    let root = volume_root(path)?;
    let name = wide(&root);
    let mut serial = 0u32;
    let ok = unsafe {
        GetVolumeInformationW(
            name.as_ptr(),
            std::ptr::null_mut(),
            0,
            &mut serial,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
        )
    };
    (ok != 0).then_some(serial)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("disklens-win-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn identity_is_stable_until_the_directory_is_replaced() {
        let dir = scratch("identity");
        let first = directory_identity(&dir).expect("取样目录身份");
        assert_eq!(Some(first.clone()), directory_identity(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        assert_ne!(
            Some(first),
            directory_identity(&dir),
            "重建后的目录不应有同样的身份"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn volume_serial_is_shared_by_paths_on_the_same_drive() {
        let dir = scratch("volume");
        let serial = volume_serial(&dir).expect("读取卷序列号");
        assert_eq!(Some(serial), volume_serial(std::env::temp_dir().as_path()));
        assert_eq!(Some(serial), volume_serial(&dir.join("missing")));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

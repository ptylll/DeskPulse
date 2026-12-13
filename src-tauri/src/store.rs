use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// 清理历史文件的结构版本。版本不识别时不覆盖原文件。
pub const HISTORY_VERSION: u32 = 1;
/// 只保留最近若干条记录，避免历史文件无限增长。
pub const HISTORY_LIMIT: usize = 50;

const HISTORY_FILE: &str = "cleanup-history.json";
const CUSTOM_FILE: &str = "custom-dirs.json";

fn default_disposition() -> String {
    "trash".into()
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct CleanupItem {
    pub path: String,
    pub size: u64,
    pub risk: String,
    #[serde(default)]
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// 处置方式：`trash` 表示移入废纸篓／回收站，可还原；`purge` 为直接删除（首版不产生）。
    #[serde(default = "default_disposition")]
    pub disposition: String,
    /// 该条目清理后如何恢复，来自计划阶段的说明。
    #[serde(default)]
    pub recovery: String,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct CleanupRecord {
    /// Unix 毫秒时间戳。
    pub finished_at: u64,
    pub items: Vec<CleanupItem>,
    pub succeeded: usize,
    pub failed: usize,
    pub skipped: usize,
    /// 成功移入废纸篓／回收站条目的逻辑大小之和，不是已经释放的磁盘空间：
    /// 文件仍在废纸篓里占空间，清空废纸篓后才真正释放。
    /// 对外仍沿用历史文件的键 `freed_bytes`，升级与回退都能读到旧值。
    #[serde(rename = "freed_bytes")]
    pub trashed_bytes: u64,
    /// 真正不再占用磁盘的字节数。首版只有移入废纸篓一种处置方式，旧记录缺省为 0。
    #[serde(default)]
    pub released_bytes: u64,
}

#[derive(Serialize, Deserialize, Default)]
struct HistoryFile {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    entries: Vec<CleanupRecord>,
}

#[derive(Serialize, Deserialize, Default)]
struct CustomFile {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    dirs: Vec<String>,
}

fn path_in(dir: &Path, name: &str) -> PathBuf {
    dir.join(name)
}

/// 写临时文件再 rename，保证读到的永远是完整 JSON。
fn write_atomic(path: &Path, body: &str) -> Result<(), String> {
    let temp = path.with_extension("tmp");
    fs::write(&temp, body).map_err(|error| error.to_string())?;
    fs::rename(&temp, path).map_err(|error| error.to_string())
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

/// 读取历史。文件缺失、解析失败或版本不识别时返回空列表。
pub fn load_history(dir: &Path) -> Vec<CleanupRecord> {
    let Some(file) = read_json::<HistoryFile>(&path_in(dir, HISTORY_FILE)) else {
        return Vec::new();
    };
    if file.version != HISTORY_VERSION {
        return Vec::new();
    }
    file.entries
}

/// 追加一条历史并裁剪到上限。已有文件版本不识别时拒绝写入，避免覆盖用户数据。
pub fn append_history(dir: &Path, record: CleanupRecord) -> Result<(), String> {
    let path = path_in(dir, HISTORY_FILE);
    if path.exists() {
        let parsed = read_json::<HistoryFile>(&path);
        match parsed {
            Some(file) if file.version != HISTORY_VERSION => {
                return Err("清理历史版本不识别，已停止写入".into())
            }
            None => return Err("清理历史文件已损坏，已停止写入".into()),
            Some(_) => {}
        }
    }
    let mut entries = load_history(dir);
    entries.push(record);
    if entries.len() > HISTORY_LIMIT {
        let drop = entries.len() - HISTORY_LIMIT;
        entries.drain(0..drop);
    }
    let file = HistoryFile {
        version: HISTORY_VERSION,
        entries,
    };
    let body = serde_json::to_string_pretty(&file).map_err(|error| error.to_string())?;
    write_atomic(&path, &body)
}

pub fn load_custom_dirs(dir: &Path) -> Vec<String> {
    let Some(file) = read_json::<CustomFile>(&path_in(dir, CUSTOM_FILE)) else {
        return Vec::new();
    };
    if file.version != HISTORY_VERSION {
        return Vec::new();
    }
    file.dirs
}

pub fn save_custom_dirs(dir: &Path, dirs: &[String]) -> Result<(), String> {
    let file = CustomFile {
        version: HISTORY_VERSION,
        dirs: dirs.to_vec(),
    };
    let body = serde_json::to_string_pretty(&file).map_err(|error| error.to_string())?;
    write_atomic(&path_in(dir, CUSTOM_FILE), &body)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(at: u64, path: &str) -> CleanupRecord {
        CleanupRecord {
            finished_at: at,
            items: vec![CleanupItem {
                path: path.to_owned(),
                size: 1024,
                risk: "safe".into(),
                ok: true,
                reason: None,
                disposition: "trash".into(),
                recovery: "缓存会在下次启动时自动重建。".into(),
            }],
            succeeded: 1,
            failed: 0,
            skipped: 0,
            trashed_bytes: 1024,
            released_bytes: 0,
        }
    }

    #[test]
    fn history_round_trips_and_keeps_the_newest_entries() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        assert!(load_history(dir).is_empty());
        for index in 0..(HISTORY_LIMIT + 3) {
            append_history(dir, record(index as u64, "/tmp/item")).unwrap();
        }
        let history = load_history(dir);
        assert_eq!(history.len(), HISTORY_LIMIT);
        assert_eq!(
            history.last().unwrap().finished_at,
            (HISTORY_LIMIT + 2) as u64
        );
        assert_eq!(history.first().unwrap().finished_at, 3);
    }

    #[test]
    fn corrupt_history_is_empty_and_never_overwritten() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let path = path_in(dir, HISTORY_FILE);
        fs::write(&path, b"not json").unwrap();
        assert!(load_history(dir).is_empty());
        assert!(append_history(dir, record(1, "/tmp/item")).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"not json");

        fs::write(&path, br#"{"version":99,"entries":[]}"#).unwrap();
        assert!(load_history(dir).is_empty());
        assert!(append_history(dir, record(2, "/tmp/item")).is_err());
    }

    #[test]
    fn legacy_history_without_new_fields_loads_as_restorable() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        // 旧版本写出的记录：只有 freed_bytes，没有处置方式、恢复说明与已释放字段。
        let body = r#"{"version":1,"entries":[{"finished_at":7,"items":[{"path":"/tmp/old","size":2048,"risk":"safe","ok":true}],"succeeded":1,"failed":0,"skipped":0,"freed_bytes":2048}]}"#;
        fs::write(path_in(dir, HISTORY_FILE), body).unwrap();
        let history = load_history(dir);
        assert_eq!(history.len(), 1);
        let legacy = &history[0];
        assert_eq!(
            legacy.trashed_bytes, 2048,
            "旧键 freed_bytes 读到可恢复大小"
        );
        assert_eq!(legacy.released_bytes, 0, "旧记录没有已释放信息");
        assert_eq!(legacy.items[0].disposition, "trash");
        assert!(legacy.items[0].recovery.is_empty());
        // 追加新记录后，旧记录连同默认值一起保留，文件仍是可读结构。
        append_history(dir, record(8, "/tmp/new")).unwrap();
        let history = load_history(dir);
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].items[0].disposition, "trash");
        assert_eq!(history[1].released_bytes, 0);
    }

    #[test]
    fn custom_dirs_persist() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        assert!(load_custom_dirs(dir).is_empty());
        save_custom_dirs(dir, &["/tmp/a".to_string()]).unwrap();
        assert_eq!(load_custom_dirs(dir), ["/tmp/a"]);
    }
}

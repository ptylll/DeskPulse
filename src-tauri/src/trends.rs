//! 应用占用趋势：按天记录主目录下各应用数据目录的占用，比较今天 / 7 天 / 30 天的增量。
//! 只读：本模块只测量、只写自己的 `app-trends.json`，不删除也不移动任何应用目录。
//!
//! 口径与界面约定见 `docs/APP-TRENDS.md`。

use crate::scan::cache_rules::Root;
use crate::scan::{is_reparse_point, Roots};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};

/// 快照文件的结构版本。版本不识别时不覆盖原文件。
pub const STORE_VERSION: u32 = 1;
/// 保留的采样天数。7/30 天口径只需要 31 天，多留一段便于以后加长区间。
pub const KEEP_DAYS: usize = 120;
/// 单日最多留痕的应用个数，按占用从大到小取。
pub const MAX_APPS: usize = 60;
/// 报告里走势序列的长度。界面图表与 `spark_dates` 都按它对齐。
pub const SPARK_DAYS: i64 = 30;
/// 单个应用目录的条目预算，防止在主目录里跑太久。
pub const ENTRY_BUDGET: u64 = 120_000;
/// 目录递归深度上限：应用目录很少超过 8 层，再深多半是缓存自建的分片目录。
pub const MAX_DEPTH: usize = 12;

const STORE_FILE: &str = "app-trends.json";
/// 不当作应用的目录：系统噪声与回收站。以 `.` 开头的目录另行跳过。
const SKIP: &[&str] = &[
    "Temp",
    "Tmp",
    "Packages",
    "CrashDumps",
    "ConnectedDevicesPlatform",
    "VirtualStore",
    "PlaceholderTileLogoFolder",
    "D3DSCache",
    "MicrosoftEdgeUpdate",
    "$RECYCLE.BIN",
    "System Volume Information",
    "CloudKit",
];

/// 常见 bundle id / 目录名到可读名的映射。只影响显示，未知名字原样展示。
const ALIASES: &[(&str, &str)] = &[
    ("com.tencent.xinWeChat", "微信"),
    ("com.tencent.xinWeChat.WeChat", "微信"),
    ("com.apple.Safari", "Safari"),
    ("com.google.Chrome", "Chrome"),
    ("com.openai.chat", "ChatGPT"),
    ("com.anthropic.claudefordesktop", "Claude"),
    ("com.tinyspeck.slackmacgap", "Slack"),
    ("com.microsoft.VSCode", "VS Code"),
    ("com.todesktop.230313mzl4w4u92", "Cursor"),
    ("com.hnc.Discord", "Discord"),
    ("com.spotify.client", "Spotify"),
    ("us.zoom.xos", "Zoom"),
    ("notion.id", "Notion"),
    ("com.figma.Desktop", "Figma"),
    ("org.mozilla.firefox", "Firefox"),
    ("ru.keepcoder.Telegram", "Telegram"),
    ("net.whatsapp.WhatsApp", "WhatsApp"),
    ("com.bytedance.feishu", "飞书"),
    ("com.bytedance.lark", "飞书"),
    ("Lark", "飞书"),
    ("Feishu", "飞书"),
    ("ToDesk", "ToDesk"),
    ("Code", "VS Code"),
    ("Cursor", "Cursor"),
    ("Slack", "Slack"),
    ("Chrome", "Chrome"),
    ("Google", "Google"),
    ("Microsoft", "Microsoft"),
    ("Docker", "Docker"),
    ("Postman", "Postman"),
    ("Figma", "Figma"),
    ("Notion", "Notion"),
    ("Spotify", "Spotify"),
    ("Discord", "Discord"),
    ("WeChat", "微信"),
    ("Wechat", "微信"),
    ("Tencent", "腾讯"),
    ("JetBrains", "JetBrains"),
    ("Adobe", "Adobe"),
    ("Zoom", "Zoom"),
];

fn alias(name: &str) -> String {
    ALIASES
        .iter()
        .find(|(raw, _)| *raw == name)
        .map(|(_, label)| (*label).to_owned())
        .unwrap_or_else(|| name.to_owned())
}

/// 某天一条快照。`day` 是儒略日序号，日期比较只做整数运算；
/// `date` 是给人看的本地日期文本。
#[derive(Clone, Serialize, Deserialize)]
pub struct Day {
    /// 儒略日序号，日期比较只做整数运算。
    pub day: i64,
    /// 采样时刻（Unix 毫秒）。旧文件缺这个字段时按 0 处理。
    #[serde(default)]
    pub at: u64,
    /// 本地日期文本，例如 2026-12-14。
    pub date: String,
    pub apps: BTreeMap<String, u64>,
}

#[derive(Serialize, Deserialize, Default)]
struct StoreFile {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    paths: BTreeMap<String, Vec<String>>,
    /// 最近一次发出异常增长通知的儒略日；同一天不再重复通知。
    #[serde(default)]
    notified_day: i64,
    #[serde(default)]
    days: Vec<Day>,
}

/// 内存中的快照集合。磁盘读写都通过 `StoreFile` 转换。
#[derive(Default)]
pub struct Store {
    paths: BTreeMap<String, Vec<String>>,
    notified_day: i64,
    days: Vec<Day>,
}

/// 一次测量得到的单个应用。
#[derive(Clone, Serialize)]
pub struct AppMeasurement {
    pub name: String,
    /// 参与测量的目录（绝对路径）。
    pub dirs: Vec<String>,
    pub bytes: u64,
    /// 读不到或按预算跳过的条目数。
    pub skipped: u64,
    /// 是否因为条目预算提前结束。
    pub truncated: bool,
}

#[derive(Default)]
pub struct Measured {
    pub apps: Vec<AppMeasurement>,
    pub skipped: u64,
    pub truncated: bool,
    pub elapsed_ms: u64,
}

/// 异常增长判定规则。窗口只支持 7 天与 30 天，与页面上的两列对应。
#[derive(Clone, Copy)]
pub struct AlertRule {
    pub enabled: bool,
    /// 窗口期增量达到该值才提醒。
    pub threshold: u64,
    pub window_days: i64,
}

impl AlertRule {
    /// 不做判定：只算数字，不标记。只给测试与「关掉标记」的默认比较用。
    #[cfg(test)]
    pub fn off() -> Self {
        Self {
            enabled: false,
            threshold: 0,
            window_days: 7,
        }
    }

    /// 该行的窗口期增量；只支持 7 与 30 天，其余按 7 天处理。
    fn growth(self, row: &TrendRow) -> Option<i64> {
        if self.window_days >= 30 {
            row.month
        } else {
            row.week
        }
    }
}

/// 一条提醒：应用名、窗口期增量与窗口天数。
#[derive(Clone, Serialize)]
pub struct Alert {
    pub name: String,
    pub growth: i64,
    pub window_days: i64,
}

/// 单行趋势。增量是与基准快照的差值，`None` 表示没有可比基准。
#[derive(Clone, Serialize)]
pub struct TrendRow {
    pub name: String,
    pub paths: Vec<String>,
    pub bytes: u64,
    pub today: Option<i64>,
    pub week: Option<i64>,
    pub month: Option<i64>,
    /// 最近 30 天的占用，缺失日为 `null`。下标与报告顶层的 `spark_dates` 对齐。
    pub spark: Vec<Option<u64>>,
    /// 窗口期增量达到阈值，页面上标出来。
    pub flagged: bool,
}

#[derive(Serialize)]
pub struct TrendReport {
    /// 本次报告对应的采样时间（Unix 毫秒）；没有任何快照时为 `None`。
    pub measured_at: Option<u64>,
    /// 已留痕的天数。
    pub days: usize,
    /// 本次是否新做了一次测量。
    pub measured_now: bool,
    /// 与每行 `spark` 下标一一对应的日期（`YYYY-MM-DD`），详情页图表当横轴用。
    pub spark_dates: Vec<String>,
    pub rows: Vec<TrendRow>,
    /// 命中阈值的应用，按增量从大到小；未开启标记时为空。
    pub alerts: Vec<Alert>,
    pub skipped: u64,
    pub truncated: bool,
    pub elapsed_ms: u64,
    /// 给界面直接显示的一句话状态。
    pub note: String,
}

fn store_path(dir: &Path) -> PathBuf {
    dir.join(STORE_FILE)
}

/// 写临时文件再 rename，保证读到的永远是完整 JSON。
fn write_atomic(path: &Path, body: &str) -> Result<(), String> {
    let temp = path.with_extension("tmp");
    fs::write(&temp, body).map_err(|error| error.to_string())?;
    fs::rename(&temp, path).map_err(|error| error.to_string())
}

/// 读取快照。文件缺失或版本不识别时当作空集合。
pub fn load(dir: &Path) -> Store {
    let Ok(bytes) = fs::read(store_path(dir)) else {
        return Store::default();
    };
    match serde_json::from_slice::<StoreFile>(&bytes) {
        Ok(file) if file.version == STORE_VERSION => Store {
            paths: file.paths,
            notified_day: file.notified_day,
            days: file.days,
        },
        _ => Store::default(),
    }
}

impl Store {
    pub fn days(&self) -> usize {
        self.days.len()
    }

    pub fn latest(&self) -> Option<&Day> {
        self.days.last()
    }

    /// 读取磁盘上的快照；已有文件损坏或版本不识别时拒绝写入，避免覆盖用户数据。
    fn guarded(dir: &Path) -> Result<Store, String> {
        let path = store_path(dir);
        if !path.exists() {
            return Ok(Store::default());
        }
        let bytes = fs::read(&path).map_err(|error| error.to_string())?;
        let file = serde_json::from_slice::<StoreFile>(&bytes)
            .map_err(|_| "应用趋势文件已损坏，已停止写入".to_string())?;
        if file.version != STORE_VERSION {
            return Err("应用趋势文件版本不识别，已停止写入".into());
        }
        Ok(Store {
            paths: file.paths,
            notified_day: file.notified_day,
            days: file.days,
        })
    }

    /// 写入某天的快照：同一天重复测量时覆盖，其余按天排序。
    pub fn record(&mut self, day: Day, measured: &Measured) {
        for app in &measured.apps {
            if !app.dirs.is_empty() {
                self.paths.insert(app.name.clone(), app.dirs.clone());
            }
        }
        match self
            .days
            .iter()
            .position(|existing| existing.day == day.day)
        {
            Some(index) => self.days[index] = day,
            None => {
                self.days.push(day);
                self.days.sort_by_key(|entry| entry.day);
            }
        }
        if self.days.len() > KEEP_DAYS {
            let drop = self.days.len() - KEEP_DAYS;
            self.days.drain(0..drop);
        }
    }

    pub fn save(&self, dir: &Path) -> Result<(), String> {
        let file = StoreFile {
            version: STORE_VERSION,
            paths: self.paths.clone(),
            notified_day: self.notified_day,
            days: self.days.clone(),
        };
        let body = serde_json::to_string_pretty(&file).map_err(|error| error.to_string())?;
        write_atomic(&store_path(dir), &body)
    }

    /// 在已有文件的基础上写入今天：文件损坏时不覆盖。
    pub fn record_and_save(dir: &Path, day: Day, measured: &Measured) -> Result<Store, String> {
        let mut store = Store::guarded(dir)?;
        store.record(day, measured);
        store.save(dir)?;
        Ok(store)
    }
}

/// 增量的显示文本，例如 `+38 GB`、`−1.2 GB`。通知与页面共用同一套写法。
pub fn growth_label(bytes: i64) -> String {
    let sign = if bytes < 0 { '−' } else { '+' };
    let mut amount = bytes.unsigned_abs() as f64;
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut unit = 0;
    while amount >= 1000.0 && unit < units.len() - 1 {
        amount /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{sign}{amount:.0} {}", units[unit])
    } else {
        format!("{sign}{amount:.1} {}", units[unit])
    }
}

/// 路径比较用的规范化：去掉尾部分隔符、Windows 上忽略大小写。
fn same_text(left: &str, right: &str) -> bool {
    let trim = |text: &str| text.trim_end_matches(['/', '\\']).to_string();
    let (left, right) = (trim(left), trim(right));
    #[cfg(windows)]
    {
        left.eq_ignore_ascii_case(&right)
    }
    #[cfg(not(windows))]
    {
        left == right
    }
}

/// 判断 `path` 是否就是某个已记录的目录，或落在它下面。
///
/// 趋势页的路径来自测量快照，不在扫描会话里，所以 `reveal` 的会话守卫用不上；
/// 这里改用存储里的目录清单当白名单，避免命令被拿来打开任意路径。
pub fn is_known_path(store: &Store, path: &str) -> bool {
    store.paths.values().flatten().any(|dir| {
        if same_text(dir, path) {
            return true;
        }
        let trimmed = dir.trim_end_matches(['/', '\\']);
        let rest = match path.get(trimmed.len()..) {
            Some(rest) => rest,
            None => return false,
        };
        let head = path.get(..trimmed.len()).unwrap_or_default();
        same_text(head, trimmed) && (rest.starts_with('/') || rest.starts_with('\\'))
    })
}

/// 儒略日换算成 `YYYY-MM-DD`。图表横轴要给缺失日也标日期，所以单独抽出来。
fn date_text(day: i64) -> String {
    let Ok(day) = i32::try_from(day) else {
        return String::new();
    };
    match time::Date::from_julian_day(day) {
        Ok(date) => format!(
            "{:04}-{:02}-{:02}",
            date.year(),
            u8::from(date.month()),
            date.day()
        ),
        Err(_) => String::new(),
    }
}

/// 本地的「今天是哪一天」。
pub fn today() -> Day {
    let now = time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
    let date = now.date();
    Day {
        day: i64::from(date.to_julian_day()),
        at: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_millis() as u64)
            .unwrap_or(0),
        date: format!(
            "{:04}-{:02}-{:02}",
            date.year(),
            u8::from(date.month()),
            date.day()
        ),
        apps: BTreeMap::new(),
    }
}

/// 目录树测量。跳过符号链接与重解析点，条目预算由调用方共享。
fn measure_dir(path: &Path, budget: &mut u64, cancelled: &AtomicBool) -> (u64, u64, bool) {
    let mut bytes = 0u64;
    let mut skipped = 0u64;
    let mut truncated = false;
    // 显式栈：(目录, 深度)。递归在深目录树上容易碰到平台栈限制。
    let mut stack = vec![(path.to_path_buf(), 0usize)];
    while let Some((current, depth)) = stack.pop() {
        if cancelled.load(Ordering::Relaxed) {
            return (bytes, skipped, true);
        }
        let entries = match fs::read_dir(&current) {
            Ok(entries) => entries,
            Err(_) => {
                skipped += 1;
                continue;
            }
        };
        for entry in entries {
            if *budget == 0 {
                truncated = true;
                break;
            }
            *budget -= 1;
            let Ok(entry) = entry else {
                skipped += 1;
                continue;
            };
            let Ok(meta) = entry.metadata() else {
                skipped += 1;
                continue;
            };
            let file_type = entry.file_type().ok();
            if is_reparse_point(&meta) || file_type.is_some_and(|kind| kind.is_symlink()) {
                // 链接不算大小：目标可能在别的卷上，算进来会让趋势失真。
                continue;
            }
            if meta.is_dir() {
                if depth + 1 > MAX_DEPTH {
                    truncated = true;
                    continue;
                }
                stack.push((entry.path(), depth + 1));
            } else {
                bytes += meta.len();
            }
        }
        if truncated {
            break;
        }
    }
    (bytes, skipped, truncated)
}

/// 某个根下一层子目录：返回 (显示名, 绝对路径)。
fn children(root: Option<&Path>) -> Vec<(String, PathBuf)> {
    let Some(root) = root else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            if name.starts_with('.') || SKIP.contains(&name.as_str()) {
                return None;
            }
            let meta = entry.metadata().ok()?;
            if !meta.is_dir() || is_reparse_point(&meta) {
                return None;
            }
            Some((alias(&name), entry.path()))
        })
        .collect()
}

/// 待测量的应用目录：同名的多个目录合并成一个应用。
pub fn candidates(roots: &Roots) -> Vec<(String, Vec<PathBuf>)> {
    let mut merged: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    // macOS 的应用数据在「应用支持」与「缓存」两个目录下；Windows 在本地与漫游应用数据下。
    #[cfg(target_os = "macos")]
    let roots_to_scan = [
        (Root::Home, "Library/Application Support"),
        (Root::Home, "Library/Caches"),
    ];
    #[cfg(windows)]
    let roots_to_scan = [(Root::LocalAppData, ""), (Root::RoamingAppData, "")];
    for (root, relative) in roots_to_scan {
        let base = roots.base_path(root).map(|base| base.join(relative));
        for (name, path) in children(base.as_deref()) {
            merged.entry(name).or_default().push(path);
        }
    }
    merged.into_iter().collect()
}

/// 测量所有候选应用。`progress` 每完成一个应用回调一次，用于界面进度。
pub fn measure(
    roots: &Roots,
    cancelled: &AtomicBool,
    progress: &mut dyn FnMut(&str, u64),
) -> Measured {
    let started = Instant::now();
    let mut measured = Measured::default();
    for (name, dirs) in candidates(roots) {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        let mut bytes = 0u64;
        let mut skipped = 0u64;
        let mut truncated = false;
        let mut budget = ENTRY_BUDGET;
        for dir in &dirs {
            let (found, lost, cut) = measure_dir(dir, &mut budget, cancelled);
            bytes += found;
            skipped += lost;
            truncated |= cut;
        }
        if bytes == 0 && skipped > 0 {
            // 一个都读不到时不记录，免得把权限问题记成「占用 0」。
            continue;
        }
        measured.skipped += skipped;
        measured.truncated |= truncated;
        progress(&name, bytes);
        measured.apps.push(AppMeasurement {
            name,
            dirs: dirs
                .iter()
                .map(|dir| dir.to_string_lossy().into_owned())
                .collect(),
            bytes,
            skipped,
            truncated,
        });
    }
    measured
        .apps
        .sort_by(|left, right| right.bytes.cmp(&left.bytes));
    measured.apps.truncate(MAX_APPS);
    measured.elapsed_ms = started.elapsed().as_millis() as u64;
    measured
}

/// 把一次测量转成当天的快照：只留占用最大的若干应用。
pub fn snapshot(day: Day, measured: &Measured) -> Day {
    // 测量结果通常已经按占用降序；这里再排一次，保证裁剪口径不依赖调用顺序。
    let mut apps: Vec<&AppMeasurement> = measured.apps.iter().collect();
    apps.sort_by(|left, right| right.bytes.cmp(&left.bytes));
    let mut kept = BTreeMap::new();
    for app in apps.into_iter().take(MAX_APPS) {
        kept.insert(app.name.clone(), app.bytes);
    }
    Day { apps: kept, ..day }
}

/// 不晚于 `target` 的最新快照。
fn baseline(days: &[Day], target: i64) -> Option<&Day> {
    days.iter()
        .filter(|day| day.day <= target)
        .max_by_key(|day| day.day)
}

/// 生成报告。`measured` 为 `None` 时只读历史，行数据取最新快照。
pub fn report(
    store: &Store,
    measured: Option<&Measured>,
    now: &Day,
    rule: AlertRule,
) -> TrendReport {
    let latest = measured
        .map(|measured| snapshot(now.clone(), measured))
        .or_else(|| store.latest().cloned());
    let Some(latest) = latest else {
        return TrendReport {
            measured_at: None,
            days: store.days.len(),
            measured_now: false,
            spark_dates: (0..SPARK_DAYS)
                .map(|offset| date_text(now.day - SPARK_DAYS + 1 + offset))
                .collect(),
            rows: Vec::new(),
            alerts: Vec::new(),
            skipped: 0,
            truncated: false,
            elapsed_ms: 0,
            note: "还没有采样记录，点「现在量一次」记下今天的占用".into(),
        };
    };

    // 既有历史里可能有同一天更早的一条；比较基准一律用「不晚于」的历史，不含本次。
    let days = &store.days;
    let mut paths: HashMap<&str, &[String]> = HashMap::new();
    for (name, dirs) in &store.paths {
        paths.insert(name.as_str(), dirs.as_slice());
    }
    if let Some(measured) = measured {
        for app in &measured.apps {
            if !app.dirs.is_empty() {
                paths.insert(app.name.as_str(), app.dirs.as_slice());
            }
        }
    }

    let delta = |name: &str, bytes: u64, offset: i64| -> Option<i64> {
        let day = baseline(days, now.day - offset)?;
        let previous = *day.apps.get(name)?;
        Some(bytes as i64 - previous as i64)
    };

    let spark_from = now.day - SPARK_DAYS + 1;
    let spark_dates = (0..SPARK_DAYS)
        .map(|offset| date_text(spark_from + offset))
        .collect::<Vec<_>>();
    let rows = latest
        .apps
        .iter()
        .map(|(name, bytes)| {
            let mut spark = Vec::with_capacity(SPARK_DAYS as usize);
            for offset in 0..SPARK_DAYS {
                let key = spark_from + offset;
                spark.push(
                    days.iter()
                        .find(|day| day.day == key)
                        .and_then(|day| day.apps.get(name).copied()),
                );
            }
            if now.day >= spark_from {
                // 今天这一格用本次的最新值，避免历史里今天还没落盘时显示为空。
                if let Some(last) = spark.last_mut() {
                    *last = Some(*bytes);
                }
            }
            TrendRow {
                name: name.clone(),
                paths: paths
                    .get(name.as_str())
                    .map(|dirs| dirs.to_vec())
                    .unwrap_or_default(),
                bytes: *bytes,
                today: delta(name, *bytes, 1),
                week: delta(name, *bytes, 7),
                month: delta(name, *bytes, 30),
                spark,
                flagged: false,
            }
        })
        .collect::<Vec<TrendRow>>();

    // 判定只看正向增长，且必须有可比基准；新应用一出现就报警只是噪音。
    let mut rows = rows;
    let mut alerts = Vec::new();
    if rule.enabled {
        for row in &mut rows {
            let Some(growth) = rule.growth(row) else {
                continue;
            };
            if growth > 0 && growth as u64 >= rule.threshold {
                row.flagged = true;
                alerts.push(Alert {
                    name: row.name.clone(),
                    growth,
                    window_days: rule.window_days,
                });
            }
        }
        alerts.sort_by(|left, right| right.growth.cmp(&left.growth));
    }

    let measured_now = measured.is_some();
    let note = if store.days.len() < 2 && !measured_now {
        "只有一次采样记录，再采几次才能算出增量".into()
    } else if store.days.len() < 2 {
        "已记录今天的占用，明天再采一次就有增量".into()
    } else {
        format!("已记录 {} 天，最近一次 {}", store.days.len(), latest.date)
    };

    TrendReport {
        measured_at: Some(now.at),
        days: store.days.len(),
        measured_now,
        spark_dates,
        rows,
        alerts,
        skipped: measured.map_or(0, |measured| measured.skipped),
        truncated: measured.is_some_and(|measured| measured.truncated),
        elapsed_ms: measured.map_or(0, |measured| measured.elapsed_ms),
        note,
    }
}

/// 今天是否已经发过异常增长通知。
pub fn notified_today(dir: &Path, day: i64) -> bool {
    load(dir).notified_day == day && day != 0
}

/// 记下今天已经提醒过，避免同一天重复弹通知。
pub fn mark_notified(dir: &Path, day: i64) -> Result<(), String> {
    let mut store = Store::guarded(dir)?;
    store.notified_day = day;
    store.save(dir)
}

/// 后台采样：今天还没有快照时才测量。失败只记日志，不影响启动。
/// 返回带告警判定的报告，由调用方决定要不要发通知。
pub fn sweep(app: &tauri::AppHandle, dir: &Path, rule: AlertRule) -> Option<TrendReport> {
    use tauri::Manager;
    let day = today();
    let store = load(dir);
    if store.days.iter().any(|entry| entry.day == day.day) {
        log::info!("应用趋势：今天已有快照，跳过后台采样");
        return None;
    }
    let Ok(home) = app.path().home_dir() else {
        return None;
    };
    let roots = Roots::resolve(&home);
    let cancelled = AtomicBool::new(false);
    let mut progress = |_: &str, _: u64| {};
    let measured = measure(&roots, &cancelled, &mut progress);
    if measured.apps.is_empty() {
        return None;
    }
    match Store::record_and_save(dir, snapshot(day, &measured), &measured) {
        Ok(store) => {
            log::info!(
                "应用趋势：后台记录了 {} 个应用，共 {} 天",
                measured.apps.len(),
                store.days()
            );
            Some(report(&store, Some(&measured), &today(), rule))
        }
        Err(error) => {
            log::warn!("应用趋势：后台采样保存失败：{error}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn day(index: i64, apps: &[(&str, u64)]) -> Day {
        Day {
            day: index,
            at: 1_700_000_000_000 + index as u64 * 86_400_000,
            date: format!("2026-12-{index:02}"),
            apps: apps
                .iter()
                .map(|(name, bytes)| ((*name).to_owned(), *bytes))
                .collect(),
        }
    }

    fn measured(apps: &[(&str, u64)]) -> Measured {
        Measured {
            apps: apps
                .iter()
                .map(|(name, bytes)| AppMeasurement {
                    name: (*name).to_owned(),
                    dirs: vec![format!("/tmp/{name}")],
                    bytes: *bytes,
                    skipped: 0,
                    truncated: false,
                })
                .collect(),
            ..Measured::default()
        }
    }

    #[test]
    fn measurement_adds_up_nested_files_and_skips_links() {
        let temp = tempfile::tempdir().unwrap();
        let app = temp.path().join("App");
        fs::create_dir_all(app.join("cache/deep")).unwrap();
        fs::write(app.join("a.bin"), vec![0u8; 100]).unwrap();
        fs::write(app.join("cache/b.bin"), vec![0u8; 50]).unwrap();
        fs::write(app.join("cache/deep/c.bin"), vec![0u8; 25]).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&app, app.join("loop")).unwrap();

        let cancelled = AtomicBool::new(false);
        let mut budget = ENTRY_BUDGET;
        let (bytes, skipped, truncated) = measure_dir(&app, &mut budget, &cancelled);
        assert_eq!(bytes, 175, "只算真实文件，符号链接不计");
        assert_eq!(skipped, 0);
        assert!(!truncated);
    }

    #[test]
    fn measurement_stops_at_the_entry_budget() {
        let temp = tempfile::tempdir().unwrap();
        for index in 0..20 {
            let mut file = fs::File::create(temp.path().join(format!("f{index}.bin"))).unwrap();
            file.write_all(&[0u8; 4]).unwrap();
        }
        let cancelled = AtomicBool::new(false);
        let mut budget = 5;
        let (bytes, _, truncated) = measure_dir(temp.path(), &mut budget, &cancelled);
        assert!(truncated);
        assert!(bytes <= 20, "预算用完就停");
    }

    #[test]
    fn deltas_use_the_newest_snapshot_not_after_the_target_day() {
        let store = Store {
            days: vec![
                day(10, &[("ToDesk", 100)]),
                day(13, &[("ToDesk", 130)]),
                day(17, &[("ToDesk", 170)]),
            ],
            ..Store::default()
        };
        let now = day(20, &[("ToDesk", 200)]);
        let fresh = measured(&[("ToDesk", 200)]);
        let report = report(&store, Some(&fresh), &now, AlertRule::off());
        let row = &report.rows[0];
        // 今天：基准是不晚于 19 的 17 号。
        assert_eq!(row.today, Some(30));
        // 7 天：基准是不晚于 13 的 13 号。
        assert_eq!(row.week, Some(70));
        // 30 天：没有任何不晚于 -10 的快照。
        assert_eq!(row.month, None);
    }

    #[test]
    fn missing_baseline_app_is_unknown_instead_of_full_size() {
        let store = Store {
            days: vec![day(10, &[("Old", 100)]), day(19, &[("Old", 100)])],
            ..Store::default()
        };
        let now = day(20, &[("Old", 100), ("New", 900)]);
        let fresh = measured(&[("Old", 100), ("New", 900)]);
        let report = report(&store, Some(&fresh), &now, AlertRule::off());
        let new = report.rows.iter().find(|row| row.name == "New").unwrap();
        assert_eq!(new.today, None, "新应用没有基准，不能拿 0 当基准");
        let old = report.rows.iter().find(|row| row.name == "Old").unwrap();
        assert_eq!(old.today, Some(0));
    }

    #[test]
    fn same_day_measurement_overwrites_and_keeps_the_store_sorted() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        Store::record_and_save(dir, day(20, &[("A", 1)]), &measured(&[("A", 1)])).unwrap();
        Store::record_and_save(dir, day(19, &[("A", 2)]), &measured(&[("A", 2)])).unwrap();
        let store =
            Store::record_and_save(dir, day(20, &[("A", 5)]), &measured(&[("A", 5)])).unwrap();
        assert_eq!(store.days(), 2);
        let saved = load(dir);
        assert_eq!(saved.days[0].day, 19);
        assert_eq!(saved.days[1].apps["A"], 5, "同一天重复采样覆盖旧值");
    }

    #[test]
    fn history_is_trimmed_to_the_keep_window() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let mut store = Store::default();
        for index in 0..(KEEP_DAYS as i64 + 5) {
            let entry = day(index, &[("A", index as u64)]);
            store.record(entry, &measured(&[("A", index as u64)]));
        }
        store.save(dir).unwrap();
        let saved = load(dir);
        assert_eq!(saved.days(), KEEP_DAYS);
        assert_eq!(saved.days.last().unwrap().day, KEEP_DAYS as i64 + 4);
    }

    #[test]
    fn corrupt_or_unknown_store_is_never_overwritten() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let path = store_path(dir);
        fs::write(&path, b"not json").unwrap();
        assert!(Store::record_and_save(dir, day(1, &[]), &measured(&[("A", 1)])).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"not json");

        fs::write(&path, br#"{"version":99,"days":[]}"#).unwrap();
        assert!(Store::record_and_save(dir, day(1, &[]), &measured(&[("A", 1)])).is_err());
        assert_eq!(load(dir).days(), 0);
    }

    #[test]
    fn snapshot_keeps_the_largest_apps_only() {
        let apps: Vec<(String, u64)> = (0..(MAX_APPS + 10))
            .map(|index| (format!("app{index:03}"), index as u64))
            .collect();
        let refs: Vec<(&str, u64)> = apps.iter().map(|(name, bytes)| (&**name, *bytes)).collect();
        let day = snapshot(day(1, &[]), &measured(&refs));
        assert_eq!(day.apps.len(), MAX_APPS);
        assert!(!day.apps.contains_key("app000"), "占用最小的被裁掉");
    }

    fn rule(threshold: u64, window_days: i64) -> AlertRule {
        AlertRule {
            enabled: true,
            threshold,
            window_days,
        }
    }

    #[test]
    fn alerts_use_the_configured_window_and_include_the_threshold() {
        let store = Store {
            days: vec![
                day(10, &[("Big", 100), ("Small", 100)]),
                day(19, &[("Big", 100), ("Small", 100)]),
            ],
            ..Store::default()
        };
        let now = day(20, &[]);
        let fresh = measured(&[("Big", 500), ("Small", 150)]);

        // 7 天基准是不晚于 13 号的 10 号：Big 涨 400，达到阈值；Small 涨 50，不到。
        let weekly = report(&store, Some(&fresh), &now, rule(400, 7));
        assert_eq!(weekly.alerts.len(), 1);
        assert_eq!(weekly.alerts[0].name, "Big");
        assert_eq!(weekly.alerts[0].growth, 400);
        assert_eq!(weekly.alerts[0].window_days, 7);
        let big = weekly.rows.iter().find(|row| row.name == "Big").unwrap();
        let small = weekly.rows.iter().find(|row| row.name == "Small").unwrap();
        assert!(big.flagged, "等于阈值也算命中");
        assert!(!small.flagged);

        // 30 天窗口没有不晚于 -10 的快照，两个都不标记。
        let monthly = report(&store, Some(&fresh), &now, rule(1, 30));
        assert!(monthly.alerts.is_empty());
    }

    #[test]
    fn alerts_skip_apps_without_a_baseline_and_shrinking_apps() {
        let store = Store {
            days: vec![day(19, &[("Old", 100)])],
            ..Store::default()
        };
        let now = day(20, &[]);
        let fresh = measured(&[("Old", 40), ("New", 9_000)]);
        let report = report(&store, Some(&fresh), &now, rule(1, 7));
        assert!(
            report.alerts.is_empty(),
            "缩小的不提醒，新应用没有基准也不提醒"
        );
    }

    #[test]
    fn disabled_rule_keeps_rows_unflagged() {
        let store = Store {
            days: vec![day(19, &[("A", 0)])],
            ..Store::default()
        };
        let now = day(20, &[]);
        let fresh = measured(&[("A", 9_000)]);
        let report = report(&store, Some(&fresh), &now, AlertRule::off());
        assert!(report.alerts.is_empty());
        assert!(report.rows.iter().all(|row| !row.flagged));
    }

    #[test]
    fn notified_day_is_remembered_and_survives_reload() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        Store::record_and_save(dir, day(20, &[("A", 1)]), &measured(&[("A", 1)])).unwrap();
        assert!(!notified_today(dir, 20));
        mark_notified(dir, 20).unwrap();
        assert!(notified_today(dir, 20));
        assert!(!notified_today(dir, 21), "换一天可以再提醒");
        assert_eq!(load(dir).days(), 1, "记录通知日期不影响快照");
    }

    #[test]
    fn known_paths_accept_the_recorded_dir_and_its_children() {
        let mut store = Store::default();
        store.paths.insert(
            "ToDesk".into(),
            vec![
                "/Users/me/Library/Application Support/ToDesk".into(),
                "/Users/me/Library/Caches/ToDesk".into(),
            ],
        );
        assert!(is_known_path(
            &store,
            "/Users/me/Library/Application Support/ToDesk"
        ));
        // 尾部分隔符不影响判定。
        assert!(is_known_path(&store, "/Users/me/Library/Caches/ToDesk/"));
        // 展开后的子目录也允许，但必须真的在目录下面。
        assert!(is_known_path(
            &store,
            "/Users/me/Library/Caches/ToDesk/WebKit"
        ));
        // 前缀相同的兄弟目录不能蒙过去。
        assert!(!is_known_path(&store, "/Users/me/Library/Caches/ToDesk2"));
        assert!(!is_known_path(&store, "/tmp/anything"));
        assert!(!is_known_path(&store, ""));
    }

    #[test]
    fn growth_label_matches_the_page_wording() {
        assert_eq!(growth_label(38_000_000_000), "+38.0 GB");
        assert_eq!(growth_label(205_000_000), "+205.0 MB");
        assert_eq!(growth_label(-1_200_000_000), "−1.2 GB");
        assert_eq!(growth_label(0), "+0 B");
    }

    #[test]
    fn spark_has_thirty_days_and_today_uses_the_fresh_value() {
        let store = Store {
            days: vec![day(18, &[("A", 10)]), day(19, &[("A", 20)])],
            ..Store::default()
        };
        let now = day(20, &[("A", 30)]);
        let fresh = measured(&[("A", 30)]);
        let report = report(&store, Some(&fresh), &now, AlertRule::off());
        let row = &report.rows[0];
        assert_eq!(row.spark.len(), 30);
        // 横轴日期与 spark 同长同序；夹具里的儒略日很小，只验可读性不验具体年份。
        assert_eq!(report.spark_dates.len(), 30);
        assert_eq!(row.spark.len(), report.spark_dates.len());
        assert!(report.spark_dates.iter().all(|date| date.len() >= 10));
        assert_eq!(row.spark[26], None, "更早的缺失日留空");
        assert_eq!(row.spark[27], Some(10));
        assert_eq!(row.spark[28], Some(20));
        assert_eq!(row.spark[29], Some(30), "今天用最新值");
    }
}

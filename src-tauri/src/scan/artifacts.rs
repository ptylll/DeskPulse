//! 开发项目的构建产物盘点。只读：识别项目根、测量产物目录大小与最后活动时间，
//! 不写文件、不产生清理计划。

use super::is_reparse_point;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// 从扫描根向下遍历的最大深度。项目通常不会更深，再深多半是源码目录。
pub const MAX_DEPTH: usize = 5;
/// 遍历与测量合计的目录预算，避免在超大主目录上跑太久。
pub const MAX_DIRS: usize = 40_000;
/// 最后活动时间落在该窗口内时提示「可能正在使用」。只是提示，不据此过滤。
pub const IN_USE_WINDOW_MS: u64 = 10 * 60 * 1000;

/// 项目标记文件与项目类型。文件名只用于判定，不读取内容。
pub const PROJECT_MARKERS: &[(&str, &str)] = &[
    ("package.json", "Node"),
    ("Cargo.toml", "Rust"),
    ("go.mod", "Go"),
    ("pyproject.toml", "Python"),
    ("pom.xml", "JVM（Maven）"),
    ("build.gradle", "JVM（Gradle）"),
    ("build.gradle.kts", "JVM（Gradle）"),
    ("Gemfile", "Ruby"),
    ("composer.json", "PHP"),
];

/// 产物目录名与展示名。只认这些名字，不猜其他路径。
pub const ARTIFACT_DIRS: &[(&str, &str)] = &[
    ("node_modules", "依赖"),
    ("target", "构建输出"),
    ("dist", "发布产物"),
    ("build", "构建输出"),
    ("out", "发布产物"),
    (".next", "框架缓存"),
    (".nuxt", "框架缓存"),
    (".svelte-kit", "框架缓存"),
    (".turbo", "任务缓存"),
    ("coverage", "测试报告"),
];

/// 遍历时不再向下走的目录：产物目录由测量负责，其余是系统与包管理缓存。
const SKIP_DIRS: &[&str] = &[
    "Library",
    "AppData",
    "venv",
    "node_modules",
    "target",
    "dist",
    "build",
    "out",
    "coverage",
    ".next",
    ".nuxt",
    ".svelte-kit",
    ".turbo",
    ".venv",
    ".cache",
    ".npm",
    ".cargo",
    ".rustup",
    ".gradle",
    ".pnpm-store",
    ".Trash",
    "$RECYCLE.BIN",
    "System Volume Information",
];

#[derive(Clone, Serialize)]
pub struct Artifact {
    /// 项目根路径。
    pub project: String,
    /// 项目目录名。
    pub name: String,
    /// 产物目录名，例如 `node_modules`。
    pub kind: String,
    pub kind_label: &'static str,
    /// 产物目录路径。
    pub path: String,
    pub size: u64,
    /// 无法读取的条目数；大于 0 时大小只能当作近似值。
    pub skipped: u64,
    /// 产物内文件与子目录的最大修改时间（Unix 毫秒）。
    pub last_active: Option<u64>,
    /// 最近 10 分钟有写入，可能正在使用。
    pub in_use: bool,
    /// 判定依据，例如 `package.json · Node`。
    pub evidence: String,
}

#[derive(Serialize)]
pub struct ArtifactReport {
    pub root: String,
    pub items: Vec<Artifact>,
    /// 所有产物大小之和。
    pub total: u64,
    /// 无法读取的条目总数。
    pub skipped: u64,
    /// 同名但无法确认归属的产物目录数。
    pub unresolved: usize,
    /// 是否达到遍历预算。
    pub truncated: bool,
    /// 是否被用户取消。
    pub cancelled: bool,
    pub elapsed_ms: u64,
}

#[derive(Clone, Default, Serialize)]
pub struct Progress {
    pub directories: u64,
    pub files: u64,
    pub current: String,
}

fn marker_kind(name: &str) -> Option<&'static str> {
    PROJECT_MARKERS
        .iter()
        .find(|(file, _)| *file == name)
        .map(|(_, kind)| *kind)
}

fn artifact_kind(name: &str) -> Option<(&'static str, &'static str)> {
    ARTIFACT_DIRS
        .iter()
        .find(|(dir, _)| *dir == name)
        .map(|(dir, label)| (*dir, *label))
}

fn should_skip(name: &str) -> bool {
    name.starts_with('.') || SKIP_DIRS.contains(&name)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

fn modified_ms(meta: &fs::Metadata) -> Option<u64> {
    meta.modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|elapsed| elapsed.as_millis() as u64)
}

/// 项目信息：根路径、目录名、标记文件对应的类型。产物在子目录里也归属最近的项目。
#[derive(Clone)]
struct Project {
    root: PathBuf,
    name: String,
    evidence: String,
}

struct Measured {
    size: u64,
    skipped: u64,
    last_active: Option<u64>,
    files: u64,
    directories: u64,
}

/// 递归测量一个产物目录：大小、跳过项、最后修改时间。不跟随符号链接与重解析点。
fn measure(
    dir: &Path,
    cancelled: &AtomicBool,
    progress: &mut dyn FnMut(Progress),
    directories: &mut usize,
    files: &mut u64,
) -> (Measured, bool) {
    let mut measured = Measured {
        size: 0,
        skipped: 0,
        last_active: None,
        files: 0,
        directories: 0,
    };
    let Ok(meta) = fs::symlink_metadata(dir) else {
        measured.skipped += 1;
        return (measured, false);
    };
    if !meta.is_dir() || is_reparse_point(&meta) {
        measured.skipped += 1;
        return (measured, false);
    }
    let mut latest_file: Option<u64> = None;
    let mut latest_dir = modified_ms(&meta);
    let mut stack = vec![dir.to_path_buf()];
    let mut cancelled_out = false;
    while let Some(current) = stack.pop() {
        if cancelled.load(Ordering::Relaxed) {
            cancelled_out = true;
            break;
        }
        if *directories >= MAX_DIRS {
            break;
        }
        *directories += 1;
        measured.directories += 1;
        let entries = match fs::read_dir(&current) {
            Ok(entries) => entries,
            Err(_) => {
                measured.skipped += 1;
                continue;
            }
        };
        for entry in entries.flatten() {
            if *directories >= MAX_DIRS {
                break;
            }
            let path = entry.path();
            let Ok(entry_meta) = fs::symlink_metadata(&path) else {
                measured.skipped += 1;
                continue;
            };
            if let Some(modified) = modified_ms(&entry_meta) {
                if entry_meta.is_file() {
                    latest_file = Some(latest_file.map_or(modified, |last| last.max(modified)));
                } else {
                    latest_dir = Some(latest_dir.map_or(modified, |last| last.max(modified)));
                }
            }
            if entry_meta.is_dir() && !is_reparse_point(&entry_meta) {
                stack.push(path);
            } else if entry_meta.is_file() && !is_reparse_point(&entry_meta) {
                measured.size += entry_meta.len();
                measured.files += 1;
                *files += 1;
                if measured.files.is_multiple_of(2000) {
                    progress(Progress {
                        directories: *directories as u64,
                        files: *files,
                        current: current.to_string_lossy().into_owned(),
                    });
                }
            } else {
                measured.skipped += 1;
            }
        }
    }
    // 目录自身的修改时间只反映条目增删；有文件时以文件写入时间为准，
    // 避免「目录刚创建、文件早已停止更新」被误报为最近活动。
    measured.last_active = latest_file.or(latest_dir);
    (measured, cancelled_out)
}

pub fn scan(
    root: &Path,
    cancelled: &AtomicBool,
    progress: &mut dyn FnMut(Progress),
) -> Result<ArtifactReport, String> {
    let started = Instant::now();
    let meta = fs::symlink_metadata(root).map_err(|error| error.to_string())?;
    if !meta.is_dir() || is_reparse_point(&meta) {
        return Err("请选择实际目录".into());
    }
    let mut items = Vec::new();
    let mut total = 0u64;
    let mut skipped = 0u64;
    let mut unresolved = 0usize;
    let mut truncated = false;
    let mut cancelled_out = false;
    let mut directories = 0usize;
    let mut files = 0u64;
    let mut stack = vec![(root.to_path_buf(), 0usize, None::<Project>)];

    while let Some((dir, depth, inherited)) = stack.pop() {
        if cancelled.load(Ordering::Relaxed) {
            cancelled_out = true;
            break;
        }
        if directories >= MAX_DIRS {
            truncated = true;
            break;
        }
        directories += 1;
        progress(Progress {
            directories: directories as u64,
            files,
            current: dir.to_string_lossy().into_owned(),
        });

        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut marker: Option<&'static str> = None;
        let mut children: Vec<PathBuf> = Vec::new();
        let mut artifacts: Vec<(PathBuf, &'static str, &'static str)> = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            let Ok(entry_meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if entry_meta.is_file() {
                if marker.is_none() {
                    marker = marker_kind(&name);
                }
                continue;
            }
            if !entry_meta.is_dir() || is_reparse_point(&entry_meta) {
                continue;
            }
            if let Some((kind, label)) = artifact_kind(&name) {
                artifacts.push((path, kind, label));
                continue;
            }
            if should_skip(&name) {
                continue;
            }
            if depth < MAX_DEPTH {
                children.push(path);
            }
        }
        // 项目根优先使用自己的标记；子目录没有标记时沿用最近的项目。
        let project = marker.map(|kind| Project {
            root: dir.clone(),
            name: dir
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| dir.to_string_lossy().into_owned()),
            evidence: format!(
                "{} · {}",
                PROJECT_MARKERS
                    .iter()
                    .find(|(_, kind_name)| *kind_name == kind)
                    .map(|(file, _)| *file)
                    .unwrap_or("项目标记"),
                kind
            ),
        });
        let current = project.clone().or(inherited);
        match (&current, artifacts.is_empty()) {
            (Some(owner), false) => {
                for (path, kind, label) in artifacts {
                    let (measured, hit_cancel) =
                        measure(&path, cancelled, progress, &mut directories, &mut files);
                    skipped += measured.skipped;
                    if hit_cancel {
                        cancelled_out = true;
                    }
                    if measured.size > 0 || measured.skipped > 0 {
                        let last_active = measured.last_active;
                        items.push(Artifact {
                            project: owner.root.to_string_lossy().into_owned(),
                            name: owner.name.clone(),
                            kind: kind.to_owned(),
                            kind_label: label,
                            path: path.to_string_lossy().into_owned(),
                            size: measured.size,
                            skipped: measured.skipped,
                            last_active,
                            in_use: last_active
                                .is_some_and(|at| now_ms().saturating_sub(at) <= IN_USE_WINDOW_MS),
                            evidence: owner.evidence.clone(),
                        });
                        total += measured.size;
                    }
                    if cancelled_out || directories >= MAX_DIRS {
                        break;
                    }
                }
            }
            (None, false) => unresolved += artifacts.len(),
            _ => {}
        }
        if cancelled_out {
            break;
        }
        if directories >= MAX_DIRS {
            truncated = true;
            break;
        }
        // 后进先出，反转一次让遍历顺序与目录名一致，便于进度阅读。
        children.sort();
        for child in children.into_iter().rev() {
            stack.push((child, depth + 1, current.clone()));
        }
    }

    items.sort_by(|left, right| {
        right
            .size
            .cmp(&left.size)
            .then_with(|| left.path.cmp(&right.path))
    });
    Ok(ArtifactReport {
        root: root.to_string_lossy().into_owned(),
        items,
        total,
        skipped,
        unresolved,
        truncated,
        cancelled: cancelled_out,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::time::{Duration, SystemTime};

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("disklens-artifacts-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("创建临时目录");
        fs::canonicalize(&dir).expect("解析临时目录")
    }

    fn touch(path: &Path, bytes: usize) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("创建父目录");
        }
        let mut file = fs::File::create(path).expect("创建文件");
        file.write_all(&vec![b'x'; bytes]).expect("写入文件");
    }

    fn set_modified(path: &Path, at: SystemTime) {
        let file = fs::OpenOptions::new()
            .write(true)
            .open(path)
            .expect("打开文件");
        file.set_modified(at).expect("设置修改时间");
    }

    fn run(root: &Path) -> ArtifactReport {
        let cancelled = AtomicBool::new(false);
        scan(root, &cancelled, &mut |_| {}).expect("盘点失败")
    }

    #[test]
    fn finds_project_artifacts_and_ignores_unmarked_directories() {
        let root = scratch("projects");
        touch(&root.join("apps/web/package.json"), 2);
        touch(&root.join("apps/web/node_modules/dep/index.js"), 10);
        touch(&root.join("tools/cli/Cargo.toml"), 2);
        touch(&root.join("tools/cli/target/debug/app"), 20);
        // 没有项目标记的 build 目录只计数，不测量。
        touch(&root.join("loose/build/out.bin"), 40);

        let report = run(&root);
        let names: Vec<&str> = report.items.iter().map(|item| item.kind.as_str()).collect();
        assert_eq!(names.len(), 2, "只列出有项目标记的产物：{names:?}");
        assert!(report.items.iter().any(|item| item.kind == "node_modules"
            && Path::new(&item.project).ends_with("apps/web")
            && item.evidence.contains("package.json")));
        assert!(report
            .items
            .iter()
            .any(|item| item.kind == "target" && Path::new(&item.project).ends_with("tools/cli")));
        assert_eq!(report.unresolved, 1, "无标记的同名目录计入未确认归属");
        assert_eq!(report.total, 30);
        assert!(!report.truncated && !report.cancelled);
    }

    #[test]
    fn monorepo_packages_are_listed_separately_without_double_counting() {
        let root = scratch("monorepo");
        touch(&root.join("package.json"), 2);
        touch(&root.join("node_modules/root/index.js"), 5);
        touch(&root.join("packages/a/package.json"), 2);
        touch(&root.join("packages/a/node_modules/a/index.js"), 7);
        touch(&root.join("packages/b/Cargo.toml"), 2);
        touch(&root.join("packages/b/target/release/b"), 11);

        let report = run(&root);
        assert_eq!(
            report.items.len(),
            3,
            "根、a、b 各一项：{:?}",
            report.items.len()
        );
        assert_eq!(report.total, 5 + 7 + 11);
        assert!(report
            .items
            .iter()
            .any(|item| Path::new(&item.project).ends_with("packages/a")));
        assert!(report
            .items
            .iter()
            .any(|item| Path::new(&item.project).ends_with("packages/b")));
    }

    #[test]
    fn reports_last_activity_and_recent_writes() {
        let root = scratch("activity");
        touch(&root.join("package.json"), 2);
        touch(&root.join("node_modules/old/index.js"), 4);
        touch(&root.join("node_modules/fresh/index.js"), 6);
        let old = SystemTime::now() - Duration::from_secs(30 * 24 * 3600);
        let old_file = root.join("node_modules/old/index.js");
        set_modified(&old_file, old);

        let report = run(&root);
        let item = &report.items[0];
        assert!(item.in_use, "刚写入的依赖应提示可能正在使用");
        assert!(item.last_active.is_some());

        // 只有旧文件时不应提示正在使用。
        let root = scratch("activity-old");
        touch(&root.join("package.json"), 2);
        touch(&root.join("node_modules/old/index.js"), 4);
        let old_file = root.join("node_modules/old/index.js");
        set_modified(&old_file, old);
        let report = run(&root);
        assert!(!report.items[0].in_use);
        let at = report.items[0].last_active.expect("应有最后活动时间");
        let age_days = (now_ms().saturating_sub(at)) / (24 * 3600 * 1000);
        assert!(
            age_days >= 29,
            "最后活动时间应接近 30 天前，实际 {age_days} 天"
        );
    }

    #[test]
    fn honors_cancellation_and_skips_reparse_points() {
        let root = scratch("cancel");
        touch(&root.join("package.json"), 2);
        touch(&root.join("node_modules/dep/index.js"), 8);
        let cancelled = AtomicBool::new(true);
        let report = scan(&root, &cancelled, &mut |_| {}).expect("盘点失败");
        assert!(report.cancelled);
        assert!(report.items.is_empty(), "取消后不再测量产物");

        // 产物目录本身是符号链接时跳过，不把链接目标算进来。
        let outside = scratch("outside");
        touch(&outside.join("huge.bin"), 1000);
        #[cfg(unix)]
        {
            // 同名目录前面已经建过，先清掉再建链接，否则 symlink 会因目标已存在而失败。
            fs::remove_dir_all(root.join("node_modules")).expect("清理旧目录");
            std::os::unix::fs::symlink(&outside, root.join("node_modules")).expect("建符号链接");
            let report = run(&root);
            assert!(report.items.is_empty(), "符号链接产物目录不统计");
        }
    }
}

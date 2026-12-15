use serde::Serialize;
use std::path::{Path, PathBuf};

/// 规则目标所在的根目录。macOS 只用主目录，Windows 另有本地/漫游应用数据与临时目录。
/// 只在 Windows 构造的变体在 macOS 上会被 dead_code 判死，这里按平台放行。
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Root {
    Home,
    LocalAppData,
    RoamingAppData,
    Temp,
}

/// 清理规则分组。只做归类，不参与默认勾选判定。
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum RuleGroup {
    SystemJunk,
    AppCache,
    BrowserCache,
    UpdateLeftover,
    DevTools,
    AiTools,
    Containers,
    NeedsReview,
    Custom,
}

impl RuleGroup {
    pub const ALL: [RuleGroup; 9] = [
        RuleGroup::SystemJunk,
        RuleGroup::AppCache,
        RuleGroup::BrowserCache,
        RuleGroup::UpdateLeftover,
        RuleGroup::DevTools,
        RuleGroup::AiTools,
        RuleGroup::Containers,
        RuleGroup::NeedsReview,
        RuleGroup::Custom,
    ];

    /// 稳定的机器可读标识，前端据此做分组键。
    pub fn key(self) -> &'static str {
        match self {
            RuleGroup::SystemJunk => "system_junk",
            RuleGroup::AppCache => "app_cache",
            RuleGroup::BrowserCache => "browser_cache",
            RuleGroup::UpdateLeftover => "update_leftover",
            RuleGroup::DevTools => "dev_tools",
            RuleGroup::AiTools => "ai_tools",
            RuleGroup::Containers => "containers",
            RuleGroup::NeedsReview => "needs_review",
            RuleGroup::Custom => "custom",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            RuleGroup::SystemJunk => "系统垃圾",
            RuleGroup::AppCache => "应用缓存",
            RuleGroup::BrowserCache => "浏览器缓存",
            RuleGroup::UpdateLeftover => "更新残留",
            RuleGroup::DevTools => "开发工具",
            RuleGroup::AiTools => "AI 工具与本地模型",
            RuleGroup::Containers => "容器与虚拟机",
            RuleGroup::NeedsReview => "需要确认",
            RuleGroup::Custom => "自定义",
        }
    }
}

/// 清理风险等级。默认勾选只由风险等级推导，不单独存字段。
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum RiskLevel {
    Safe,
    NeedsRebuild,
    MayLoseData,
}

impl RiskLevel {
    /// 稳定的机器可读标识。
    pub fn key(self) -> &'static str {
        match self {
            RiskLevel::Safe => "safe",
            RiskLevel::NeedsRebuild => "needs_rebuild",
            RiskLevel::MayLoseData => "may_lose_data",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            RiskLevel::Safe => "安全",
            RiskLevel::NeedsRebuild => "需重建",
            RiskLevel::MayLoseData => "可能丢失数据",
        }
    }

    pub fn default_checked(self) -> bool {
        matches!(self, RiskLevel::Safe)
    }
}

pub(crate) const RECOVERY_CACHE: &str = "应用会按需重建缓存，不影响登录状态与本地文件。";
pub(crate) const RECOVERY_REBUILD: &str = "需要重新生成或重新下载，删除后首次打开会变慢。";

#[derive(Clone, Copy, Debug)]
pub struct RuleMeta {
    pub id: &'static str,
    pub name: &'static str,
    pub group: RuleGroup,
    pub risk: RiskLevel,
    pub recovery: &'static str,
}

/// 目录型规则的目标展开方式。只接受具体目录，不支持通配符。
#[derive(Clone, Copy, Debug)]
pub enum Target {
    /// 单个固定目录（相对某个根）。
    Fixed(Root, &'static str),
    /// 该目录下的每个子目录各算一项。
    Children(Root, &'static str),
}

/// 目录型规则。
pub struct Rule {
    pub meta: RuleMeta,
    pub targets: &'static [Target],
    pub running: &'static [&'static str],
}

pub(crate) const fn rule(
    id: &'static str,
    name: &'static str,
    group: RuleGroup,
    risk: RiskLevel,
    recovery: &'static str,
    targets: &'static [Target],
    running: &'static [&'static str],
) -> Rule {
    Rule {
        meta: RuleMeta {
            id,
            name,
            group,
            risk,
            recovery,
        },
        targets,
        running,
    }
}

pub struct Candidate {
    pub root: Root,
    pub relative: PathBuf,
    pub kind: String,
    pub meta: RuleMeta,
    pub risk: RiskLevel,
}

pub(crate) fn candidate(
    root: Root,
    relative: PathBuf,
    kind: String,
    meta: RuleMeta,
    review_only: bool,
) -> Candidate {
    Candidate {
        root,
        relative,
        kind,
        meta,
        risk: if review_only {
            RiskLevel::NeedsRebuild
        } else {
            meta.risk
        },
    }
}

/// Chromium 系浏览器的 profile 目录名。
pub(crate) fn chromium_profile(name: &str) -> bool {
    matches!(name, "Default" | "Guest Profile" | "System Profile")
        || name
            .strip_prefix("Profile ")
            .is_some_and(|num| !num.is_empty() && num.bytes().all(|digit| digit.is_ascii_digit()))
}

/// 目录型规则的候选展开。list 返回某个根下相对目录的直接子项名称与是否为目录。
pub fn rule_candidates(
    rule: &Rule,
    list: impl Fn(Root, &Path) -> Vec<(String, bool)>,
) -> Vec<Candidate> {
    let mut out = Vec::new();
    for target in rule.targets {
        match *target {
            Target::Fixed(root, relative) => {
                out.push(candidate(
                    root,
                    PathBuf::from(relative),
                    target_kind(relative),
                    rule.meta,
                    false,
                ));
            }
            Target::Children(root, relative) => {
                for (name, is_dir) in list(root, Path::new(relative)) {
                    if !is_dir {
                        continue;
                    }
                    out.push(candidate(
                        root,
                        Path::new(relative).join(&name),
                        name,
                        rule.meta,
                        false,
                    ));
                }
            }
        }
    }
    out
}

pub(crate) fn target_kind(relative: &str) -> String {
    relative
        .rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or(relative)
        .to_owned()
}

fn matches_running(running: &str, bundle: &str) -> bool {
    let Some(prefix) = running.get(..bundle.len()) else {
        return false;
    };
    prefix.eq_ignore_ascii_case(bundle)
        && (running.len() == bundle.len() || running.as_bytes()[bundle.len()] == b'.')
}

/// 判断规则对应的应用是否正在运行。name 为规则名（与应用名一致）。
/// 输入是换行分隔的标识清单：macOS 为 bundle id，Windows 为进程名（`chrome.exe`）。
pub fn is_running(name: &str, running: &str) -> bool {
    let list: &[&'static str] = APPS
        .iter()
        .find(|app| app.meta.name == name)
        .map(|app| app.running)
        .or_else(|| {
            RULES
                .iter()
                .find(|rule| rule.meta.name == name)
                .map(|rule| rule.running)
        })
        .unwrap_or(&[]);
    running
        .lines()
        .any(|running| list.iter().any(|bundle| matches_running(running, bundle)))
        || (name == "Xcode"
            && running
                .lines()
                .any(|running| matches_running(running, "com.apple.dt.Xcode")))
}

#[cfg(target_os = "macos")]
#[path = "cache_rules/macos.rs"]
mod platform;

#[cfg(windows)]
#[path = "cache_rules/windows.rs"]
mod platform;

pub use platform::{app_candidates, APPS, RULES};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_safe_rules_are_checked_by_default() {
        assert!(RiskLevel::Safe.default_checked());
        assert!(!RiskLevel::NeedsRebuild.default_checked());
        assert!(!RiskLevel::MayLoseData.default_checked());
    }

    #[test]
    fn every_group_has_at_least_one_rule() {
        for group in RuleGroup::ALL {
            // 自定义分组只由用户添加的目录构成，没有内置规则。
            if group == RuleGroup::Custom {
                continue;
            }
            assert!(
                RULES.iter().any(|rule| rule.meta.group == group)
                    || APPS.iter().any(|app| app.meta.group == group),
                "分组 {} 没有规则",
                group.label()
            );
        }
    }

    #[test]
    fn directory_rules_expand_to_candidates_with_group_and_risk() {
        let list = |_: Root, path: &Path| -> Vec<(String, bool)> {
            if path.ends_with("Application Support") || path.as_os_str().is_empty() {
                vec![("Demo".to_string(), true), ("file.txt".to_string(), false)]
            } else {
                Vec::new()
            }
        };
        for rule in RULES {
            let found = rule_candidates(rule, list);
            if rule
                .targets
                .iter()
                .any(|target| matches!(target, Target::Fixed(_, _)))
            {
                assert!(!found.is_empty(), "{} 应有固定候选", rule.meta.id);
            }
            for candidate in found {
                assert_eq!(candidate.meta.group, rule.meta.group);
                assert_eq!(candidate.risk, rule.meta.risk);
                assert!(
                    !candidate.kind.is_empty(),
                    "{} 的候选要有名称",
                    rule.meta.id
                );
            }
        }
    }

    #[test]
    fn children_targets_expand_only_directories() {
        let expand = RULES
            .iter()
            .find(|rule| {
                rule.targets
                    .iter()
                    .any(|target| matches!(target, Target::Children(_, _)))
            })
            .expect("至少有一条目录展开规则");
        let list =
            |_: Root, _: &Path| vec![("child".to_string(), true), ("file".to_string(), false)];
        let expanded = rule_candidates(expand, list);
        assert!(!expanded.is_empty(), "{} 应展开子目录", expand.meta.id);
        assert!(expanded.iter().all(|candidate| candidate.kind == "child"));
    }

    #[test]
    fn every_app_rule_carries_its_group_and_risk_into_candidates() {
        for app in APPS {
            let found = app_candidates(app, |_, _| vec!["Default".to_string()]);
            assert!(!found.is_empty(), "{} 应有候选", app.meta.id);
            for candidate in found {
                assert_eq!(candidate.meta.group, app.meta.group, "{}", app.meta.id);
                assert_eq!(candidate.meta.name, app.meta.name, "{}", app.meta.id);
                assert!(!candidate.meta.recovery.is_empty(), "{}", app.meta.id);
            }
        }
    }

    #[test]
    fn running_apps_match_on_identifier_boundaries() {
        assert!(matches_running("chrome.exe", "chrome"));
        assert!(matches_running("COM.GOOGLE.CHROME", "com.google.chrome"));
        assert!(matches_running(
            "com.google.Chrome.helper",
            "com.google.Chrome"
        ));
        assert!(!matches_running("msedgewebview2.exe", "msedge"));
        assert!(!matches_running("code", "cursor"));
    }

    #[test]
    fn chromium_profiles_are_recognised() {
        assert!(chromium_profile("Default"));
        assert!(chromium_profile("Profile 12"));
        assert!(!chromium_profile("Profile "));
        assert!(!chromium_profile("Profile x"));
        assert!(!chromium_profile("User Data"));
    }
}

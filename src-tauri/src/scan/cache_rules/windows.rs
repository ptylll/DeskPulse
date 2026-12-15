//! Windows 的缓存规则：只收录少量删掉会重建的已知缓存，路径分散在
//! `%LOCALAPPDATA%`、`%APPDATA%`、`%TEMP%` 与主目录下。

use super::{
    candidate, chromium_profile, rule, Candidate, RiskLevel, Root, Rule, RuleGroup, RuleMeta,
    Target, RECOVERY_CACHE, RECOVERY_REBUILD,
};
use std::path::{Path, PathBuf};

const RECOVERY_MODELS: &str = "本地模型需要重新下载，体积较大，请确认网络与磁盘余量。";
const RECOVERY_USER_DATA: &str = "可能包含登录状态、设置或本地数据，删除后需要重新登录或重新配置。";
const RECOVERY_TEMP: &str = "临时文件被程序占用时会跳过；剩下的文件删除后不会影响已保存的数据。";

const CHROMIUM: &[&str] = &[
    "Cache",
    "Code Cache",
    "GPUCache",
    "DawnCache",
    "GrShaderCache",
    "ShaderCache",
    "GraphiteDawnCache",
];

pub struct AppRule {
    pub meta: RuleMeta,
    pub running: &'static [&'static str],
    targets: &'static [Target],
    profile_roots: &'static [Target],
    profile_leaves: &'static [&'static str],
    /// 只把 `Default` / `Profile N` 这类 Chromium profile 当作有效目录；Firefox 的 profile 名不是这个形状。
    chromium_profiles: bool,
}

const fn app(
    id: &'static str,
    name: &'static str,
    group: RuleGroup,
    running: &'static [&'static str],
    targets: &'static [Target],
) -> AppRule {
    AppRule {
        meta: RuleMeta {
            id,
            name,
            group,
            risk: RiskLevel::Safe,
            recovery: RECOVERY_CACHE,
        },
        running,
        targets,
        profile_roots: &[],
        profile_leaves: &[],
        chromium_profiles: false,
    }
}

/// Chromium 系浏览器：`<profile_roots>` 下的每个 profile 各取一组缓存叶子。
const fn browser(
    id: &'static str,
    name: &'static str,
    running: &'static [&'static str],
    profile_roots: &'static [Target],
    profile_leaves: &'static [&'static str],
    targets: &'static [Target],
) -> AppRule {
    AppRule {
        meta: RuleMeta {
            id,
            name,
            group: RuleGroup::BrowserCache,
            risk: RiskLevel::Safe,
            recovery: RECOVERY_CACHE,
        },
        running,
        targets,
        profile_roots,
        profile_leaves,
        chromium_profiles: true,
    }
}

/// Firefox 的 profile 目录名带随机后缀，不能按 Chromium 的规则筛选。
const fn firefox(
    id: &'static str,
    name: &'static str,
    running: &'static [&'static str],
    profile_roots: &'static [Target],
    profile_leaves: &'static [&'static str],
) -> AppRule {
    AppRule {
        meta: RuleMeta {
            id,
            name,
            group: RuleGroup::BrowserCache,
            risk: RiskLevel::Safe,
            recovery: RECOVERY_CACHE,
        },
        running,
        targets: &[],
        profile_roots,
        profile_leaves,
        chromium_profiles: false,
    }
}

pub const APPS: &[AppRule] = &[
    browser(
        "chrome",
        "Chrome",
        &["chrome"],
        &[Target::Fixed(
            Root::LocalAppData,
            "Google\\Chrome\\User Data",
        )],
        CHROMIUM,
        &[
            Target::Fixed(Root::LocalAppData, "Google\\Chrome\\User Data\\ShaderCache"),
            Target::Fixed(
                Root::LocalAppData,
                "Google\\Chrome\\User Data\\GrShaderCache",
            ),
        ],
    ),
    browser(
        "edge",
        "Microsoft Edge",
        &["msedge"],
        &[Target::Fixed(
            Root::LocalAppData,
            "Microsoft\\Edge\\User Data",
        )],
        CHROMIUM,
        &[
            Target::Fixed(
                Root::LocalAppData,
                "Microsoft\\Edge\\User Data\\ShaderCache",
            ),
            Target::Fixed(
                Root::LocalAppData,
                "Microsoft\\Edge\\User Data\\GrShaderCache",
            ),
        ],
    ),
    firefox(
        "firefox",
        "Firefox",
        &["firefox"],
        &[Target::Fixed(
            Root::LocalAppData,
            "Mozilla\\Firefox\\Profiles",
        )],
        &["cache2", "startupCache", "thumbnails"],
    ),
    app(
        "vs-code",
        "VS Code",
        RuleGroup::AppCache,
        &["code"],
        &[
            Target::Fixed(Root::RoamingAppData, "Code\\Cache"),
            Target::Fixed(Root::RoamingAppData, "Code\\Code Cache"),
            Target::Fixed(Root::RoamingAppData, "Code\\GPUCache"),
            Target::Fixed(Root::RoamingAppData, "Code\\DawnCache"),
            Target::Fixed(Root::RoamingAppData, "Code\\CachedData"),
        ],
    ),
    app(
        "cursor",
        "Cursor",
        RuleGroup::AppCache,
        &["cursor"],
        &[
            Target::Fixed(Root::RoamingAppData, "Cursor\\Cache"),
            Target::Fixed(Root::RoamingAppData, "Cursor\\Code Cache"),
            Target::Fixed(Root::RoamingAppData, "Cursor\\GPUCache"),
            Target::Fixed(Root::RoamingAppData, "Cursor\\DawnCache"),
            Target::Fixed(Root::RoamingAppData, "Cursor\\CachedData"),
        ],
    ),
    app(
        "slack",
        "Slack",
        RuleGroup::AppCache,
        &["slack"],
        &[
            Target::Fixed(Root::RoamingAppData, "Slack\\Cache"),
            Target::Fixed(Root::RoamingAppData, "Slack\\Code Cache"),
            Target::Fixed(Root::RoamingAppData, "Slack\\GPUCache"),
            Target::Fixed(Root::RoamingAppData, "Slack\\DawnCache"),
        ],
    ),
    app(
        "discord",
        "Discord",
        RuleGroup::AppCache,
        &["discord"],
        &[
            Target::Fixed(Root::RoamingAppData, "discord\\Cache"),
            Target::Fixed(Root::RoamingAppData, "discord\\Code Cache"),
            Target::Fixed(Root::RoamingAppData, "discord\\GPUCache"),
            Target::Fixed(Root::RoamingAppData, "discord\\DawnCache"),
        ],
    ),
    app(
        "teams",
        "Microsoft Teams",
        RuleGroup::AppCache,
        &["teams"],
        &[
            Target::Fixed(Root::RoamingAppData, "Microsoft\\Teams\\Cache"),
            Target::Fixed(Root::RoamingAppData, "Microsoft\\Teams\\Code Cache"),
            Target::Fixed(Root::RoamingAppData, "Microsoft\\Teams\\GPUCache"),
        ],
    ),
    app(
        "chatgpt",
        "ChatGPT",
        RuleGroup::AppCache,
        &["chatgpt"],
        &[
            Target::Fixed(Root::RoamingAppData, "ChatGPT\\Cache"),
            Target::Fixed(Root::RoamingAppData, "ChatGPT\\Code Cache"),
            Target::Fixed(Root::RoamingAppData, "ChatGPT\\GPUCache"),
            Target::Fixed(Root::RoamingAppData, "ChatGPT\\DawnCache"),
        ],
    ),
    app(
        "claude",
        "Claude",
        RuleGroup::AppCache,
        &["claude"],
        &[
            Target::Fixed(Root::RoamingAppData, "Claude\\Cache"),
            Target::Fixed(Root::RoamingAppData, "Claude\\Code Cache"),
            Target::Fixed(Root::RoamingAppData, "Claude\\GPUCache"),
            Target::Fixed(Root::RoamingAppData, "Claude\\DawnCache"),
        ],
    ),
    app(
        "notion",
        "Notion",
        RuleGroup::AppCache,
        &["notion"],
        &[
            Target::Fixed(Root::RoamingAppData, "Notion\\Cache"),
            Target::Fixed(Root::RoamingAppData, "Notion\\Code Cache"),
            Target::Fixed(Root::RoamingAppData, "Notion\\GPUCache"),
        ],
    ),
    app(
        "figma",
        "Figma",
        RuleGroup::AppCache,
        &["figma"],
        &[
            Target::Fixed(Root::RoamingAppData, "Figma\\Cache"),
            Target::Fixed(Root::RoamingAppData, "Figma\\Code Cache"),
            Target::Fixed(Root::RoamingAppData, "Figma\\GPUCache"),
        ],
    ),
    app(
        "obsidian",
        "Obsidian",
        RuleGroup::AppCache,
        &["obsidian"],
        &[
            Target::Fixed(Root::RoamingAppData, "obsidian\\Cache"),
            Target::Fixed(Root::RoamingAppData, "obsidian\\Code Cache"),
            Target::Fixed(Root::RoamingAppData, "obsidian\\GPUCache"),
        ],
    ),
];

pub const RULES: &[Rule] = &[
    rule(
        "crash-dumps",
        "崩溃转储",
        RuleGroup::SystemJunk,
        RiskLevel::Safe,
        "崩溃转储只在排查问题时有用，删除后不影响程序运行。",
        &[Target::Fixed(Root::LocalAppData, "CrashDumps")],
        &[],
    ),
    rule(
        "update-downloads",
        "应用更新下载",
        RuleGroup::UpdateLeftover,
        RiskLevel::Safe,
        RECOVERY_REBUILD,
        &[
            Target::Fixed(Root::LocalAppData, "Google\\Update\\Download"),
            Target::Fixed(Root::LocalAppData, "Microsoft\\EdgeUpdate\\Download"),
        ],
        &[],
    ),
    rule(
        "npm-cache",
        "npm 包缓存",
        RuleGroup::DevTools,
        RiskLevel::Safe,
        RECOVERY_REBUILD,
        &[Target::Fixed(Root::LocalAppData, "npm-cache\\_cacache")],
        &[],
    ),
    rule(
        "pnpm-store",
        "pnpm 包缓存",
        RuleGroup::DevTools,
        RiskLevel::Safe,
        RECOVERY_REBUILD,
        &[Target::Fixed(Root::LocalAppData, "pnpm\\store")],
        &[],
    ),
    rule(
        "yarn-cache",
        "Yarn 包缓存",
        RuleGroup::DevTools,
        RiskLevel::Safe,
        RECOVERY_REBUILD,
        &[Target::Fixed(Root::LocalAppData, "Yarn\\Cache")],
        &[],
    ),
    rule(
        "cargo-registry",
        "Cargo 依赖缓存",
        RuleGroup::DevTools,
        RiskLevel::Safe,
        RECOVERY_REBUILD,
        &[Target::Fixed(Root::Home, ".cargo\\registry")],
        &[],
    ),
    rule(
        "gradle-cache",
        "Gradle 缓存",
        RuleGroup::DevTools,
        RiskLevel::Safe,
        RECOVERY_REBUILD,
        &[Target::Fixed(Root::Home, ".gradle\\caches")],
        &[],
    ),
    rule(
        "go-build",
        "Go 构建缓存",
        RuleGroup::DevTools,
        RiskLevel::Safe,
        RECOVERY_REBUILD,
        &[Target::Fixed(Root::LocalAppData, "go-build")],
        &[],
    ),
    rule(
        "pip-cache",
        "pip 缓存",
        RuleGroup::DevTools,
        RiskLevel::Safe,
        RECOVERY_REBUILD,
        &[Target::Fixed(Root::LocalAppData, "pip\\Cache")],
        &[],
    ),
    rule(
        "huggingface",
        "HuggingFace 模型缓存",
        RuleGroup::AiTools,
        RiskLevel::NeedsRebuild,
        RECOVERY_MODELS,
        &[Target::Fixed(Root::Home, ".cache\\huggingface")],
        &[],
    ),
    rule(
        "ollama-models",
        "Ollama 本地模型",
        RuleGroup::AiTools,
        RiskLevel::MayLoseData,
        RECOVERY_MODELS,
        &[Target::Fixed(Root::Home, ".ollama\\models")],
        &["ollama", "ollama app"],
    ),
    rule(
        "lm-studio-models",
        "LM Studio 本地模型",
        RuleGroup::AiTools,
        RiskLevel::MayLoseData,
        RECOVERY_MODELS,
        &[Target::Fixed(Root::Home, ".lmstudio\\models")],
        &["lm studio"],
    ),
    rule(
        "docker-wsl",
        "Docker 虚拟机磁盘",
        RuleGroup::Containers,
        RiskLevel::MayLoseData,
        RECOVERY_USER_DATA,
        &[Target::Fixed(Root::LocalAppData, "Docker\\wsl")],
        &["docker desktop", "com.docker.backend"],
    ),
    rule(
        "user-temp",
        "用户临时目录",
        RuleGroup::NeedsReview,
        RiskLevel::NeedsRebuild,
        RECOVERY_TEMP,
        &[Target::Children(Root::Temp, "")],
        &[],
    ),
];

pub fn app_candidates(
    rule: &AppRule,
    profiles: impl Fn(Root, &Path) -> Vec<String>,
) -> Vec<Candidate> {
    let mut list = Vec::new();
    let meta = rule.meta;
    for target in rule.targets {
        let Target::Fixed(root, relative) = *target else {
            continue;
        };
        list.push(candidate(
            root,
            PathBuf::from(relative),
            super::target_kind(relative),
            meta,
            false,
        ));
    }
    for target in rule.profile_roots {
        let Target::Fixed(root, relative) = *target else {
            continue;
        };
        for profile in profiles(root, Path::new(relative))
            .into_iter()
            .filter(|name| !rule.chromium_profiles || chromium_profile(name))
        {
            for leaf in rule.profile_leaves {
                list.push(candidate(
                    root,
                    Path::new(relative).join(&profile).join(leaf),
                    (*leaf).to_owned(),
                    meta,
                    false,
                ));
            }
        }
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chromium_apps() -> impl Iterator<Item = &'static AppRule> {
        APPS.iter()
            .filter(|app| !app.profile_roots.is_empty() && app.chromium_profiles)
    }

    #[test]
    fn chromium_browsers_expand_profiles_but_keep_shader_caches() {
        for app in chromium_apps() {
            let found = app_candidates(app, |_, root| {
                if root.ends_with("User Data") {
                    vec!["Default".to_string(), "Profile 3".to_string()]
                } else {
                    Vec::new()
                }
            });
            assert!(found
                .iter()
                .any(|candidate| candidate.relative.ends_with("Profile 3\\Cache")));
            assert!(found
                .iter()
                .any(|candidate| candidate.kind == "ShaderCache"));
            assert!(found
                .iter()
                .all(|candidate| candidate.risk == RiskLevel::Safe));
        }
    }

    #[test]
    fn electron_apps_point_at_their_cache_directories() {
        let code = APPS.iter().find(|app| app.meta.id == "vs-code").unwrap();
        let found = app_candidates(code, |_, _| Vec::new());
        assert!(found
            .iter()
            .any(|candidate| candidate.relative.ends_with("Code\\Cache")));
        assert!(found
            .iter()
            .all(|candidate| candidate.root == Root::RoamingAppData));
    }

    #[test]
    fn firefox_uses_its_own_cache_leaves() {
        let firefox = APPS.iter().find(|app| app.meta.id == "firefox").unwrap();
        assert_eq!(
            firefox.profile_leaves,
            &["cache2", "startupCache", "thumbnails"]
        );
        let found = app_candidates(firefox, |_, _| vec!["abc123.default".to_string()]);
        assert!(found
            .iter()
            .any(|candidate| candidate.relative.ends_with(r"abc123.default\cache2")));
    }

    #[test]
    fn cannot_clean_whole_profile_roots() {
        for rule in RULES {
            for target in rule.targets {
                if let Target::Fixed(_, relative) = *target {
                    assert!(
                        !relative.is_empty(),
                        "{} 不能以空路径为固定目标",
                        rule.meta.id
                    );
                }
            }
        }
    }
}

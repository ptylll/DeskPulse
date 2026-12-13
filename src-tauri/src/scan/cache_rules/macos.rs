//! macOS 的缓存规则：主目录下的 `Library/Caches`、`Library/Containers` 与
//! `Library/Application Support` 布局。

use super::{
    candidate, chromium_profile, rule, Candidate, RiskLevel, Root, Rule, RuleGroup, RuleMeta,
    Target, RECOVERY_CACHE, RECOVERY_REBUILD,
};
use std::path::{Path, PathBuf};

const RECOVERY_SYSTEM: &str = "系统与日志会在需要时自动重建，不影响个人文件。";
const RECOVERY_MODELS: &str = "本地模型需要重新下载，体积较大，请确认网络与磁盘余量。";
const RECOVERY_USER_DATA: &str = "可能包含登录状态、设置或本地数据，删除后需要重新登录或重新配置。";

pub struct AppRule {
    pub meta: RuleMeta,
    pub running: &'static [&'static str],
    bundles: &'static [&'static str],
    chromium: &'static [&'static str],
    extra: &'static [&'static str],
}

const fn app(
    id: &'static str,
    name: &'static str,
    group: RuleGroup,
    bundles: &'static [&'static str],
    chromium: &'static [&'static str],
    extra: &'static [&'static str],
) -> AppRule {
    AppRule {
        meta: RuleMeta {
            id,
            name,
            group,
            risk: RiskLevel::Safe,
            recovery: RECOVERY_CACHE,
        },
        running: bundles,
        bundles,
        chromium,
        extra,
    }
}

const CHROMIUM: &[&str] = &[
    "Cache",
    "Code Cache",
    "GPUCache",
    "DawnCache",
    "DawnGraphiteCache",
    "DawnWebGPUCache",
    "ShaderCache",
    "GrShaderCache",
    "GraphiteDawnCache",
];

// Keep these as explicit disposable leaves. Electron profile roots also contain credentials and documents.
pub const APPS: &[AppRule] = &[
    app("chrome", "Chrome", RuleGroup::BrowserCache, &["com.google.Chrome"], &[], &[]),
    app("chatgpt", "ChatGPT", RuleGroup::AppCache, &["com.openai.chat", "com.openai.codex"], &["ChatGPT"], &["Library/Caches/com.openai.chat", "Library/Caches/com.openai.codex"]),
    app("wechat", "WeChat", RuleGroup::AppCache, &["com.tencent.xinWeChat"], &[], &["Library/Containers/com.tencent.xinWeChat/Data/Library/Caches/WebKit/NetworkCache"]),
    app("vs-code", "VS Code", RuleGroup::AppCache, &["com.microsoft.VSCode", "com.microsoft.VSCodeInsiders"], &["Code", "Code - Insiders"], &[]),
    app("claude", "Claude", RuleGroup::AppCache, &["com.anthropic.claudefordesktop"], &["Claude"], &[]),
    app("zoom", "Zoom", RuleGroup::AppCache, &["us.zoom.xos"], &["zoom.us"], &[]),
    app("spotify", "Spotify", RuleGroup::AppCache, &["com.spotify.client"], &["Spotify"], &[]),
    app("cursor", "Cursor", RuleGroup::AppCache, &["com.todesktop.230313mzl4w4u92"], &["Cursor"], &[]),
    app("slack", "Slack", RuleGroup::AppCache, &["com.tinyspeck.slackmacgap"], &["Slack"], &[]),
    app("notion", "Notion", RuleGroup::AppCache, &["notion.id"], &["Notion"], &[]),
    app("telegram", "Telegram", RuleGroup::AppCache, &["ru.keepcoder.Telegram", "org.telegram.desktop", "org.telegram.TelegramDesktop"], &[], &[]),
    app("whatsapp", "WhatsApp", RuleGroup::AppCache, &["net.whatsapp.WhatsApp"], &["WhatsApp"], &[]),
    app("discord", "Discord", RuleGroup::AppCache, &["com.hnc.Discord", "com.hnc.DiscordPTB", "com.hnc.DiscordCanary"], &["discord", "discordptb", "discordcanary"], &[]),
    app("firefox", "Firefox", RuleGroup::BrowserCache, &["org.mozilla.firefox"], &[], &[]),
    app("teams", "Microsoft Teams", RuleGroup::AppCache, &["com.microsoft.teams", "com.microsoft.teams2"], &["Microsoft/Teams"], &[
        "Library/Containers/com.microsoft.teams2/Data/Library/Application Support/Microsoft/MSTeams/EBWebView/Default/Cache",
        "Library/Containers/com.microsoft.teams2/Data/Library/Application Support/Microsoft/MSTeams/EBWebView/Default/Code Cache",
        "Library/Containers/com.microsoft.teams2/Data/Library/Application Support/Microsoft/MSTeams/EBWebView/Default/GPUCache",
    ]),
    app("gemini", "Gemini", RuleGroup::AppCache, &["com.google.GeminiMacOS", "com.google.gemini"], &[], &["Library/Caches/com.google.GeminiMacOS"]),
    app("grok-bot", "Grok Bot", RuleGroup::AppCache, &["com.anysphere.sand"], &["Grok Bot", "com.anysphere.sand"], &["Library/Caches/com.anysphere.sand"]),
    app("keynote", "Keynote", RuleGroup::AppCache, &["com.apple.iWork.Keynote"], &[], &["Library/Caches/com.apple.iWork.Keynote", "Library/Containers/com.apple.iWork.Keynote/Data/Library/Caches/com.apple.iWork.Keynote"]),
    app("pages", "Pages", RuleGroup::AppCache, &["com.apple.iWork.Pages"], &[], &["Library/Caches/com.apple.iWork.Pages", "Library/Containers/com.apple.iWork.Pages/Data/Library/Caches/com.apple.iWork.Pages"]),
    app("numbers", "Numbers", RuleGroup::AppCache, &["com.apple.iWork.Numbers"], &[], &["Library/Caches/com.apple.iWork.Numbers", "Library/Containers/com.apple.iWork.Numbers/Data/Library/Caches/com.apple.iWork.Numbers"]),
    app("figma", "Figma", RuleGroup::AppCache, &["com.figma.Desktop"], &["Figma"], &[]),
    app("docker-desktop", "Docker Desktop", RuleGroup::Containers, &["com.docker.docker", "com.electron.dockerdesktop"], &["Docker Desktop"], &["Library/Caches/com.docker.docker", "Library/Caches/Docker Desktop"]),
    app("qq", "QQ", RuleGroup::AppCache, &["com.tencent.qq"], &["QQ"], &[]),
    app("obsidian", "Obsidian", RuleGroup::AppCache, &["md.obsidian"], &["obsidian"], &[]),
    app("1password", "1Password", RuleGroup::AppCache, &["com.1password.1password", "com.agilebits.onepassword7"], &["1Password"], &[]),
    app("raycast", "Raycast", RuleGroup::AppCache, &["com.raycast.macos"], &[], &[]),
    app("perplexity", "Perplexity", RuleGroup::AppCache, &["ai.perplexity.macv3", "ai.perplexity.mac"], &[], &["Library/Caches/ai.perplexity.macv3"]),
    app("vlc", "VLC", RuleGroup::AppCache, &["org.videolan.vlc"], &[], &["Library/Caches/org.videolan.vlc/art"]),
    app("ollama", "Ollama", RuleGroup::AiTools, &["com.electron.ollama", "com.ollama.ollama"], &["Ollama"], &["Library/Caches/com.electron.ollama"]),
    app("lm-studio", "LM Studio", RuleGroup::AiTools, &["ai.elementlabs.lmstudio"], &["LM Studio"], &[]),
    app("sketch", "Sketch", RuleGroup::AppCache, &["com.bohemiancoding.sketch3"], &[], &["Library/Caches/com.bohemiancoding.sketch3"]),
    app("mindnode", "MindNode", RuleGroup::AppCache, &["com.ideasoncanvas.mindnode.macos", "com.ideasoncanvas.mindnode.next.macos", "com.ideasoncanvas.mindnode"], &[], &[]),
    app("xcode", "Xcode", RuleGroup::DevTools, &[], &[], &["Library/Developer/Xcode/DerivedData"]),
    app("npm", "npm", RuleGroup::DevTools, &[], &[], &[".npm/_cacache"]),
];

pub const RULES: &[Rule] = &[
    rule(
        "system-logs",
        "系统日志",
        RuleGroup::SystemJunk,
        RiskLevel::Safe,
        RECOVERY_SYSTEM,
        &[Target::Fixed(Root::Home, "Library/Logs")],
        &[],
    ),
    rule(
        "saved-state",
        "窗口恢复状态",
        RuleGroup::SystemJunk,
        RiskLevel::Safe,
        RECOVERY_SYSTEM,
        &[Target::Fixed(Root::Home, "Library/Saved Application State")],
        &[],
    ),
    rule(
        "safari-cache",
        "Safari 缓存",
        RuleGroup::BrowserCache,
        RiskLevel::Safe,
        RECOVERY_CACHE,
        &[Target::Fixed(Root::Home, "Library/Caches/com.apple.Safari")],
        &["com.apple.Safari"],
    ),
    rule(
        "software-update",
        "系统更新下载",
        RuleGroup::UpdateLeftover,
        RiskLevel::Safe,
        RECOVERY_SYSTEM,
        &[Target::Fixed(
            Root::Home,
            "Library/Caches/com.apple.SoftwareUpdate",
        )],
        &[],
    ),
    rule(
        "app-store",
        "App Store 缓存",
        RuleGroup::UpdateLeftover,
        RiskLevel::NeedsRebuild,
        RECOVERY_REBUILD,
        &[Target::Fixed(
            Root::Home,
            "Library/Caches/com.apple.appstore",
        )],
        &["com.apple.AppStore"],
    ),
    rule(
        "xcode-archives",
        "Xcode 构建归档",
        RuleGroup::DevTools,
        RiskLevel::NeedsRebuild,
        RECOVERY_REBUILD,
        &[Target::Fixed(
            Root::Home,
            "Library/Developer/Xcode/Archives",
        )],
        &["com.apple.dt.Xcode"],
    ),
    rule(
        "cargo-registry",
        "Cargo 依赖缓存",
        RuleGroup::DevTools,
        RiskLevel::Safe,
        RECOVERY_REBUILD,
        &[Target::Fixed(Root::Home, ".cargo/registry")],
        &[],
    ),
    rule(
        "pnpm-store",
        "pnpm 包缓存",
        RuleGroup::DevTools,
        RiskLevel::Safe,
        RECOVERY_REBUILD,
        &[Target::Fixed(Root::Home, "Library/pnpm/store")],
        &[],
    ),
    rule(
        "yarn-cache",
        "Yarn 包缓存",
        RuleGroup::DevTools,
        RiskLevel::Safe,
        RECOVERY_REBUILD,
        &[Target::Fixed(Root::Home, "Library/Caches/Yarn")],
        &[],
    ),
    rule(
        "gradle-cache",
        "Gradle 缓存",
        RuleGroup::DevTools,
        RiskLevel::Safe,
        RECOVERY_REBUILD,
        &[Target::Fixed(Root::Home, ".gradle/caches")],
        &[],
    ),
    rule(
        "go-build",
        "Go 构建缓存",
        RuleGroup::DevTools,
        RiskLevel::Safe,
        RECOVERY_REBUILD,
        &[Target::Fixed(Root::Home, "Library/Caches/go-build")],
        &[],
    ),
    rule(
        "huggingface",
        "HuggingFace 模型缓存",
        RuleGroup::AiTools,
        RiskLevel::NeedsRebuild,
        RECOVERY_MODELS,
        &[Target::Fixed(Root::Home, ".cache/huggingface")],
        &[],
    ),
    rule(
        "ollama-models",
        "Ollama 本地模型",
        RuleGroup::AiTools,
        RiskLevel::MayLoseData,
        RECOVERY_MODELS,
        &[Target::Fixed(Root::Home, ".ollama/models")],
        &["com.ollama.ollama", "com.electron.ollama"],
    ),
    rule(
        "lm-studio-models",
        "LM Studio 本地模型",
        RuleGroup::AiTools,
        RiskLevel::MayLoseData,
        RECOVERY_MODELS,
        &[Target::Fixed(Root::Home, ".cache/lm-studio/models")],
        &["ai.elementlabs.lmstudio"],
    ),
    rule(
        "docker-vm",
        "Docker 磁盘镜像",
        RuleGroup::Containers,
        RiskLevel::MayLoseData,
        RECOVERY_USER_DATA,
        &[Target::Fixed(
            Root::Home,
            "Library/Containers/com.docker.docker/Data/vms",
        )],
        &["com.docker.docker", "com.electron.dockerdesktop"],
    ),
    rule(
        "orbstack",
        "OrbStack 数据",
        RuleGroup::Containers,
        RiskLevel::MayLoseData,
        RECOVERY_USER_DATA,
        &[Target::Fixed(
            Root::Home,
            "Library/Group Containers/HUAQ24HBR6.dev.orbstack",
        )],
        &[],
    ),
    rule(
        "app-support",
        "应用支持目录",
        RuleGroup::NeedsReview,
        RiskLevel::MayLoseData,
        RECOVERY_USER_DATA,
        &[Target::Children(Root::Home, "Library/Application Support")],
        &[],
    ),
    rule(
        "safari-data",
        "Safari 网站数据",
        RuleGroup::NeedsReview,
        RiskLevel::MayLoseData,
        RECOVERY_USER_DATA,
        &[Target::Fixed(Root::Home, "Library/Safari")],
        &["com.apple.Safari"],
    ),
];

fn add(candidates: &mut Vec<Candidate>, root: &Path, leaves: &[&'static str], meta: RuleMeta) {
    candidates.extend(
        leaves
            .iter()
            .map(|&kind| candidate(Root::Home, root.join(kind), kind.to_owned(), meta, false)),
    );
}

pub fn app_candidates(
    rule: &AppRule,
    profiles: impl Fn(Root, &Path) -> Vec<String>,
) -> Vec<Candidate> {
    let mut list = Vec::new();
    let meta = rule.meta;
    for root in rule.chromium {
        add(
            &mut list,
            &Path::new("Library/Application Support").join(root),
            CHROMIUM,
            meta,
        );
    }
    for bundle in rule.bundles {
        let roots = [
            Path::new("Library/Caches").join(bundle),
            Path::new("Library/Containers")
                .join(bundle)
                .join("Data/Library/Caches")
                .join(bundle),
        ];
        for root in roots {
            add(
                &mut list,
                &root,
                &[
                    "WebKit/NetworkCache",
                    "WebKit/GPUCache",
                    "com.apple.WebKit.Networking",
                    "com.apple.WebKit.GPU",
                ],
                meta,
            );
            add(&mut list, &root, CHROMIUM, meta);
        }
    }
    if rule.meta.name == "Chrome" {
        for root in [
            "Library/Caches/Google/Chrome",
            "Library/Application Support/Google/Chrome",
        ] {
            let root = Path::new(root);
            add(
                &mut list,
                root,
                &["ShaderCache", "GrShaderCache", "GraphiteDawnCache"],
                meta,
            );
            for profile in profiles(Root::Home, root)
                .into_iter()
                .filter(|name| chromium_profile(name))
            {
                add(&mut list, &root.join(profile), CHROMIUM, meta);
            }
        }
    }
    if rule.meta.name == "Firefox" {
        let root = Path::new("Library/Caches/Firefox/Profiles");
        for profile in profiles(Root::Home, root) {
            add(
                &mut list,
                &root.join(profile),
                &["cache2", "startupCache", "thumbnails"],
                meta,
            );
        }
    }
    list.retain(|candidate| {
        !rule
            .extra
            .iter()
            .any(|extra| candidate.relative.starts_with(extra))
    });
    list.extend(rule.extra.iter().map(|&relative| {
        candidate(
            Root::Home,
            PathBuf::from(relative),
            super::target_kind(relative),
            meta,
            true,
        )
    }));
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_rules_keep_review_only_extras_out_of_the_safe_default() {
        let npm = APPS.iter().find(|app| app.meta.name == "npm").unwrap();
        let found = app_candidates(npm, |_, _| Vec::new());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].risk, RiskLevel::NeedsRebuild);
        assert!(!found[0].risk.default_checked());
    }

    #[test]
    fn chrome_profiles_expand_into_chromium_cache_leaves() {
        let chrome = APPS.iter().find(|app| app.meta.name == "Chrome").unwrap();
        let found = app_candidates(chrome, |_, root| {
            if root.ends_with("Google/Chrome") {
                vec![
                    "Default".to_string(),
                    "Profile 2".to_string(),
                    "Notes".to_string(),
                ]
            } else {
                Vec::new()
            }
        });
        assert!(found
            .iter()
            .any(|candidate| candidate.relative.ends_with("Profile 2/Cache")));
        assert!(!found
            .iter()
            .any(|candidate| candidate.relative.ends_with("Notes/Cache")));
    }

    #[test]
    fn every_app_rule_uses_the_home_root() {
        for app in APPS {
            for candidate in app_candidates(app, |_, _| Vec::new()) {
                assert_eq!(candidate.root, Root::Home, "{}", app.meta.id);
            }
        }
    }
}

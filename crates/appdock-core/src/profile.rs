//! 运行通道（发布版 / 开发版）与数据目录隔离。
//!
//! 发布版与开发版使用不同的应用 ID、名称和数据目录，因此可以同时运行：
//! - 发布版：`com.easygame.appdock` / `AppDock` / `%APPDATA%\AppDock`
//! - 开发版：`com.easygame.appdock.dev` / `AppDock Dev` / `%APPDATA%\AppDockDev`
//!
//! 默认 debug 构建为开发版、release 构建为发布版；可用环境变量
//! `APPDOCK_CHANNEL=stable|dev` 显式覆盖（用于本地模拟另一通道或测试）。

use std::path::{Path, PathBuf};

pub const ENV_CHANNEL: &str = "APPDOCK_CHANNEL";
pub const STABLE_APP_ID: &str = "com.easygame.appdock";
pub const DEV_APP_ID: &str = "com.easygame.appdock.dev";
pub const STABLE_APP_NAME: &str = "AppDock";
pub const DEV_APP_NAME: &str = "AppDock Dev";
pub const STABLE_DIR_NAME: &str = "AppDock";
pub const DEV_DIR_NAME: &str = "AppDockDev";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Stable,
    Dev,
}

impl Channel {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "stable" | "release" | "prod" | "production" => Some(Self::Stable),
            "dev" | "develop" | "development" | "debug" => Some(Self::Dev),
            _ => None,
        }
    }

    /// 当前进程使用的通道；显式环境变量优先，否则 debug=开发版、release=发布版。
    pub fn current() -> Self {
        if let Ok(raw) = std::env::var(ENV_CHANNEL)
            && let Some(channel) = Self::parse(&raw)
        {
            return channel;
        }
        if cfg!(debug_assertions) {
            Self::Dev
        } else {
            Self::Stable
        }
    }

    pub fn is_dev(self) -> bool {
        matches!(self, Self::Dev)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Dev => "dev",
        }
    }

    pub fn app_id(self) -> &'static str {
        match self {
            Self::Stable => STABLE_APP_ID,
            Self::Dev => DEV_APP_ID,
        }
    }

    pub fn app_name(self) -> &'static str {
        match self {
            Self::Stable => STABLE_APP_NAME,
            Self::Dev => DEV_APP_NAME,
        }
    }

    pub fn dir_name(self) -> &'static str {
        match self {
            Self::Stable => STABLE_DIR_NAME,
            Self::Dev => DEV_DIR_NAME,
        }
    }
}

pub fn channel() -> Channel {
    Channel::current()
}

pub fn is_dev() -> bool {
    channel().is_dev()
}

pub fn channel_label() -> &'static str {
    channel().label()
}

/// 单实例互斥、系统通知与托盘使用的应用 ID；发布版与开发版互相独立。
pub fn app_id() -> &'static str {
    channel().app_id()
}

/// 托盘 / 通知 / 开发版窗口标题使用的应用名称。
pub fn app_name() -> &'static str {
    channel().app_name()
}

/// `%APPDATA%`（或 `%LOCALAPPDATA%` 回退）下的数据目录；发布版与开发版分离。
pub fn roaming_data_dir() -> PathBuf {
    env_base("APPDATA", "LOCALAPPDATA").join(channel().dir_name())
}

/// `%LOCALAPPDATA%`（或 `%APPDATA%` 回退）下的本地数据目录，例如更新器状态。
pub fn local_data_dir() -> PathBuf {
    env_base("LOCALAPPDATA", "APPDATA").join(channel().dir_name())
}

/// 纯函数版本，供测试和显式通道场景使用。
pub fn data_dir_for(channel: Channel, base: &Path) -> PathBuf {
    base.join(channel.dir_name())
}

fn env_base(primary: &str, fallback: &str) -> PathBuf {
    std::env::var_os(primary)
        .or_else(|| std::env::var_os(fallback))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_and_dev_use_distinct_identity_and_directories() {
        assert_eq!(Channel::Stable.app_id(), "com.easygame.appdock");
        assert_eq!(Channel::Dev.app_id(), "com.easygame.appdock.dev");
        assert_ne!(Channel::Stable.app_id(), Channel::Dev.app_id());
        assert_eq!(Channel::Dev.app_name(), "AppDock Dev");
        assert!(Channel::Dev.is_dev());
        assert!(!Channel::Stable.is_dev());

        let base = Path::new("data");
        let stable = data_dir_for(Channel::Stable, base);
        let dev = data_dir_for(Channel::Dev, base);
        assert_eq!(stable, base.join("AppDock"));
        assert_eq!(dev, base.join("AppDockDev"));
        assert_ne!(stable, dev);
    }

    #[test]
    fn parses_explicit_channel_names() {
        assert_eq!(Channel::parse(" DEV "), Some(Channel::Dev));
        assert_eq!(Channel::parse("debug"), Some(Channel::Dev));
        assert_eq!(Channel::parse("stable"), Some(Channel::Stable));
        assert_eq!(Channel::parse("release"), Some(Channel::Stable));
        assert_eq!(Channel::parse("unknown"), None);
    }
}

// 系统通知：跨平台的通用通知服务。
//
// 各平台的通知机制差别很大，这里对外只暴露一个 `send()`：
//
// - Linux：D-Bus（org.freedesktop.Notifications），通知带「打开」按钮，点按钮的回调里打开链接。
// - Windows：WinRT toast，同样带按钮；如果系统的激活事件没回到我们进程，正文里也带链接兜底。
// - macOS：UNUserNotificationCenter 硬性要求进程带 bundle id，命令行进程根本发不出通知，
//   所以服务把通知写进队列目录，再拉起 helper .app（同一份二进制的 `notifier` 角色）显示通知、
//   处理点击；没有 helper 时退回 osascript（能送达，不能点击）。
//
// 通知的调用方可以是任意插件：它们把通知 POST 到本服务的 /api/notify，
// 或者通过 MCP 调用 notify_send 工具。
use anyhow::Result;
use serde::{Deserialize, Serialize};

/// 一条待推送的通知。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Notification {
    /// 标题（通知第一行）。
    pub title: String,
    /// 正文（通知第二行）。
    #[serde(default)]
    pub body: String,
    /// 点击通知后打开的链接。
    #[serde(default)]
    pub url: String,
    /// 谁发来的（显示在正文里，便于区分来源）。
    #[serde(default)]
    pub source: String,
    /// 等待用户操作的超时时间（秒）；0 表示用默认值。
    #[serde(default)]
    pub timeout_secs: u64,
}

impl Notification {
    /// 新的通知。
    pub fn new(title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            body: body.into(),
            url: String::new(),
            source: String::new(),
            timeout_secs: 0,
        }
    }

    /// 带链接。
    pub fn with_url(mut self, url: impl Into<String>) -> Self {
        self.url = url.into();
        self
    }

    /// 带来源。
    pub fn with_source(mut self, source: impl Into<String>) -> Self {
        self.source = source.into();
        self
    }
}

#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(target_os = "macos"))]
mod other;

#[cfg(target_os = "macos")]
pub use macos::{install_helper, notifier_main};

/// 推送通知（不阻塞）。
pub fn send(notice: &Notification) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        macos::send(notice)
    }
    #[cfg(not(target_os = "macos"))]
    {
        other::send(notice)
    }
}

/// 用系统默认程序打开一个链接。
pub fn open_url(url: &str) {
    if url.trim().is_empty() {
        return;
    }
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.arg(url);
        c
    };
    #[cfg(target_os = "linux")]
    let mut cmd = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(url);
        c
    };
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = std::process::Command::new("cmd");
        c.arg("/C").arg("start").arg("").arg(url);
        c
    };
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = url;
        return;
    }
    let _ = cmd.spawn();
}

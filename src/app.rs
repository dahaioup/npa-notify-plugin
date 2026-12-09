// 插件状态：参数 + 通知历史。
use crate::config;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::{Arc, OnceLock, RwLock};

/// 插件参数。
#[derive(Clone, Debug)]
pub struct Settings {
    /// 允许局域网访问（默认只监听回环）。
    pub allow_lan: bool,
    /// 自己的 HTTP 端口。
    pub http_port: u16,
    /// 历史里最多留多少条通知。
    pub history_size: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            allow_lan: false,
            http_port: crate::DEFAULT_HTTP_PORT,
            history_size: 100,
        }
    }
}

impl Settings {
    /// 参数值（core 的 plugin.settings.get 要的形状）。
    pub fn values(&self) -> std::collections::BTreeMap<String, String> {
        let mut map = std::collections::BTreeMap::new();
        map.insert("allow_lan".into(), self.allow_lan.to_string());
        map.insert("http_port".into(), self.http_port.to_string());
        map.insert("history_size".into(), self.history_size.to_string());
        map
    }

    /// 应用参数变更。
    pub fn apply(&mut self, values: &std::collections::BTreeMap<String, String>) {
        for (key, value) in values {
            match key.as_str() {
                "allow_lan" => {
                    if let Ok(v) = value.parse::<bool>() {
                        self.allow_lan = v;
                    }
                }
                "http_port" => {
                    if let Ok(v) = value.parse::<u16>() {
                        if v > 1024 {
                            self.http_port = v;
                        }
                    }
                }
                "history_size" => {
                    if let Ok(v) = value.parse::<usize>() {
                        self.history_size = v.clamp(10, 1000);
                    }
                }
                _ => {}
            }
        }
    }
}

/// 一条通知的记录。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NotificationRecord {
    /// 编号（从 1 开始）。
    pub id: u64,
    /// 标题。
    pub title: String,
    /// 正文。
    pub body: String,
    /// 点击后打开的链接。
    pub url: String,
    /// 谁发来的（比如「邮箱」）。
    pub source: String,
    /// 送达时间（毫秒）。
    pub at: i64,
    /// 送达结果。
    pub delivered: bool,
    /// 结果说明。
    pub detail: String,
}

/// 插件状态。
pub struct AppState {
    pub settings: RwLock<Settings>,
    pub history: RwLock<VecDeque<NotificationRecord>>,
    pub counter: std::sync::atomic::AtomicU64,
    pub started: std::time::Instant,
}

impl AppState {
    /// 加载状态。
    pub fn load() -> Result<Arc<Self>> {
        config::ensure_dir()?;
        Ok(Arc::new(Self {
            settings: RwLock::new(Settings::default()),
            history: RwLock::new(VecDeque::new()),
            counter: std::sync::atomic::AtomicU64::new(0),
            started: std::time::Instant::now(),
        }))
    }

    /// 记一条通知。
    pub fn record(&self, item: NotificationRecord) {
        let limit = self.settings.read().map(|s| s.history_size).unwrap_or(100);
        if let Ok(mut history) = self.history.write() {
            history.push_back(item.clone());
            while history.len() > limit {
                history.pop_front();
            }
        }
    }

    /// 最近的通知（新的在前）。
    pub fn recent(&self, limit: usize) -> Vec<NotificationRecord> {
        match self.history.read() {
            Ok(history) => history.iter().rev().take(limit).cloned().collect(),
            Err(_) => Vec::new(),
        }
    }
}

static STATE: OnceLock<Arc<AppState>> = OnceLock::new();

/// 设置全局状态。
pub fn set_state(state: Arc<AppState>) {
    let _ = STATE.set(state);
}

/// 取全局状态。
pub fn state() -> Result<Arc<AppState>> {
    STATE
        .get()
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("插件状态还没初始化"))
}

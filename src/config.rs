// 配置与路径。
//
// 通知服务是通用的，不属于任何一个插件，所以数据放在 `~/.npa/notify/` 下，
// 和邮箱插件的 `~/.npa/mail/` 并列。
use std::path::{Path, PathBuf};

/// 数据目录：NPA_DATA_DIR > ~/.npa
pub fn data_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("NPA_DATA_DIR") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    Path::new(&home).join(".npa")
}

/// 通知服务自己的目录：~/.npa/notify
pub fn notify_dir() -> PathBuf {
    data_dir().join("notify")
}

/// 通知队列目录（macOS helper 从这里取通知）。
pub fn queue_dir() -> PathBuf {
    notify_dir().join("queue")
}

/// helper 的 PID 文件（只有 macOS 的 helper 会用）。
#[allow(dead_code)]
pub fn helper_pid_path() -> PathBuf {
    notify_dir().join("helper.pid")
}

/// 上一次显示过的通知（只有 macOS 的 helper 会用）。
#[allow(dead_code)]
pub fn last_notice_path() -> PathBuf {
    notify_dir().join("last.json")
}

/// 通知权限状态。
pub fn status_path() -> PathBuf {
    notify_dir().join("status.json")
}

/// 确保目录存在。
pub fn ensure_dir() -> std::io::Result<PathBuf> {
    let dir = notify_dir();
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

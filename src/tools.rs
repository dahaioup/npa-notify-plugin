// MCP 工具层：别的插件通过这些工具发通知。
use crate::app::{AppState, NotificationRecord};
use crate::notify::Notification;
use anyhow::Result;
use serde_json::{json, Value};

/// 一个工具的定义。
pub struct ToolDef {
    pub name: &'static str,
    pub description: &'static str,
    pub schema: Value,
}

/// 工具清单。
pub fn tools() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "notify_send",
            description: "发一条系统通知。点击通知会打开 url 指定的页面（可选）。",
            schema: json!({
                "type": "object",
                "properties": {
                    "title": {"type": "string", "description": "标题，必填"},
                    "body": {"type": "string", "description": "正文"},
                    "url": {"type": "string", "description": "点击通知后打开的链接（可选）"},
                    "source": {"type": "string", "description": "来源标识，比如「邮箱」"},
                    "timeout_secs": {"type": "number", "description": "等用户操作的超时时间（秒）"}
                },
                "required": ["title"]
            }),
        },
        ToolDef {
            name: "notify_status",
            description: "查看通知服务状态：系统通知权限、helper 是否在跑、队列长度。",
            schema: json!({
                "type": "object",
                "properties": {}
            }),
        },
        ToolDef {
            name: "notify_list",
            description: "列出最近发过的通知（新的在前）。",
            schema: json!({
                "type": "object",
                "properties": {
                    "limit": {"type": "number", "description": "最多返回多少条，默认 20"}
                }
            }),
        },
    ]
}

/// 按名字找工具。
pub fn find(name: &str) -> Option<ToolDef> {
    tools().into_iter().find(|t| t.name == name)
}

/// 调用工具。
pub async fn call(name: &str, args: Value) -> Result<Value> {
    let state = crate::app::state()?;
    match name {
        "notify_send" => send(&state, &args),
        "notify_status" => Ok(status(&state)),
        "notify_list" => {
            let limit = args
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(20)
                .clamp(1, 200) as usize;
            Ok(json!({"notifications": state.recent(limit)}))
        }
        other => anyhow::bail!("没有这个工具: {other}"),
    }
}

/// 发通知。
fn send(state: &AppState, args: &Value) -> Result<Value> {
    let title = args
        .get("title")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow::anyhow!("缺少 title"))?;
    let body = args
        .get("body")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let url = args
        .get("url")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let source = args
        .get("source")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let timeout_secs = args
        .get("timeout_secs")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);

    let mut notice = Notification::new(title.to_string(), body);
    if !url.is_empty() {
        notice = notice.with_url(url);
    }
    if !source.is_empty() {
        notice = notice.with_source(source);
    }
    notice.timeout_secs = timeout_secs;
    let result = crate::notify::send(&notice);
    let id = state
        .counter
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        + 1;
    let record = NotificationRecord {
        id,
        title: notice.title.clone(),
        body: notice.body.clone(),
        url: notice.url.clone(),
        source: notice.source.clone(),
        at: now_millis() as i64,
        delivered: result.is_ok(),
        detail: match &result {
            Ok(()) => "已投递".to_string(),
            Err(e) => format!("{e:#}"),
        },
    };
    state.record(record.clone());
    match result {
        Ok(()) => Ok(json!({"id": record.id, "delivered": true, "detail": record.detail})),
        Err(e) => Ok(json!({"id": record.id, "delivered": false, "detail": format!("{e:#}")})),
    }
}

/// 服务状态。
fn status(state: &AppState) -> Value {
    let queue_len = std::fs::read_dir(crate::config::queue_dir())
        .map(|entries| entries.flatten().count())
        .unwrap_or(0);
    let permission = std::fs::read_to_string(crate::config::status_path())
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| value.get("authorized").and_then(|v| v.as_bool()))
        .map(|granted| if granted { "granted" } else { "denied" })
        .unwrap_or("unknown");
    json!({
        "platform": std::env::consts::OS,
        "permission": permission,
        "helper_running": helper_running(),
        "queue_len": queue_len,
        "history_count": state.history.read().map(|h| h.len()).unwrap_or(0),
        "uptime_secs": state.started.elapsed().as_secs(),
    })
}

/// helper 是否在跑（macOS 才有意义，其它平台恒为 false）。
fn helper_running() -> bool {
    #[cfg(target_os = "macos")]
    {
        let Ok(text) = std::fs::read_to_string(crate::config::helper_pid_path()) else {
            return false;
        };
        let Ok(pid) = text.trim().parse::<i32>() else {
            return false;
        };
        if pid <= 0 {
            return false;
        }
        let rc = unsafe { libc::kill(pid, 0) };
        rc == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// 当前时间戳（毫秒）。
fn now_millis() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

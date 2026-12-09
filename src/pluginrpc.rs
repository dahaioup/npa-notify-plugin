// NPA 插件模式：stdin/stdout 上的 JSON-RPC 帧。
//
// 协议对端：internal/plugin（Content-Length 帧；plugin.initialize 握手；
// plugin.settings.describe / get / apply；plugin.health / plugin.shutdown）。
//
// 同一个插件进程还会开一个本地 HTTP 服务（src/web.rs），既托管一个小页面，
// 也把工具面以 MCP 暴露给 NPA 主体代理（/plugins/notify/mcp）。
use crate::app::{AppState, Settings};
use crate::tools;
use anyhow::Result;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc::UnboundedSender;

/// 插件信息（对应 core 的 internal/plugin.Info）。
pub fn info(settings: &Settings) -> Value {
    json!({
        "id": crate::PLUGIN_ID,
        "name": crate::PLUGIN_NAME,
        "version": env!("CARGO_PKG_VERSION"),
        "protocol": "1",
        "capabilities": tools::tools().iter().map(|t| format!("notify.{}", t.name)).collect::<Vec<_>>(),
        "permission": "core.file",
        "settings": settings_spec(),
        // 槽位自注册：core 靠这段声明知道「这个插件占哪个槽位、叫什么、
        // 提供哪些能力、HTTP 在哪个端口」。core 不为每个插件硬编码槽位表。
        "slot": {
            "name": "notify",
            "title": "通知",
            "capabilities": ["notify"],
            "http_port": settings.http_port,
            "http_exposure": "auto",
            "has_mcp": true,
            "mcp_tls": false,
        },
        "mcp": {
            "endpoint": format!("http://127.0.0.1:{}/mcp", settings.http_port),
            "tls": false,
            "tools": tools::tools().iter().map(|t| t.name).collect::<Vec<_>>(),
        },
    })
}

/// 参数声明（对应 core 的 internal/plugin.SettingSpec）。
pub fn settings_spec() -> Vec<Value> {
    vec![
        json!({
            "key": "allow_lan",
            "label": "允许局域网访问",
            "type": "bool",
            "default": "false",
            "description": "开启后服务监听 0.0.0.0，同网段可直接调用；默认只监听本机回环。",
            "setting": "plugin.notify.allow_lan",
        }),
        json!({
            "key": "history_size",
            "label": "历史保留条数",
            "type": "number",
            "default": "100",
            "description": "最近发过的通知最多保留多少条（可查可回溯）。",
            "setting": "plugin.notify.history_size",
        }),
        json!({
            "key": "http_port",
            "label": "服务端口",
            "type": "number",
            "default": crate::DEFAULT_HTTP_PORT.to_string(),
            "description": "通知服务自己的端口（MCP 端点与 REST 接口）。改动需要重启插件。",
            "setting": "plugin.notify.http_port",
        }),
    ]
}

/// 插件模式主循环。
pub async fn run(
    state: std::sync::Arc<AppState>,
    settings: &mut Settings,
    tx: UnboundedSender<Settings>,
) -> Result<()> {
    let mut reader = BufReader::new(tokio::io::stdin());
    let mut out = tokio::io::stdout();
    loop {
        let frame = match read_frame(&mut reader).await {
            Some(f) => f,
            None => return Ok(()), // EOF：NPA 关了管道
        };
        let req: Value = match serde_json::from_str(&frame) {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!(error = %e, "收到无法解析的帧");
                continue;
            }
        };
        let id = req.get("id").cloned().unwrap_or(Value::Null);
        let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
        let params = req.get("params").cloned().unwrap_or(json!({}));
        let resp = match dispatch(state.clone(), method, &params, settings).await {
            Ok(v) => json!({"jsonrpc":"2.0","id":id,"result":v}),
            Err(e) => {
                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32000,"message":e.to_string()}})
            }
        };
        write_frame(&mut out, &resp).await?;
        if method == "plugin.settings.apply" {
            let _ = tx.send(settings.clone());
        }
        if method == "plugin.shutdown" {
            return Ok(());
        }
    }
}

/// 方法分发。
pub async fn dispatch(
    _state: std::sync::Arc<AppState>,
    method: &str,
    params: &Value,
    settings: &mut Settings,
) -> Result<Value> {
    match method {
        "plugin.initialize" => Ok(info(settings)),
        "plugin.health" => Ok(json!({"ok": true, "id": crate::PLUGIN_ID})),
        "plugin.shutdown" => Ok(json!({"ok": true})),
        "plugin.settings.describe" => Ok(json!({"settings": settings_spec()})),
        "plugin.settings.get" => Ok(json!({"values": settings.values()})),
        "plugin.settings.apply" => {
            let values = params.get("values").cloned().unwrap_or(json!({}));
            apply_values(settings, &values);
            Ok(json!({"ok": true, "values": settings.values()}))
        }
        other => {
            // 工具方法（notify.*）直接转给工具层。
            if let Some(tool) = other.strip_prefix("notify.") {
                if tools::find(tool).is_none() {
                    anyhow::bail!("没有这个工具: {tool}");
                }
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| params.clone());
                return tools::call(tool, args).await;
            }
            anyhow::bail!("没有这个方法: {other}")
        }
    }
}

/// 把 core 下发的参数（字符串值）应用到 settings。
fn apply_values(settings: &mut Settings, values: &Value) {
    let mut map = std::collections::BTreeMap::new();
    if let Some(obj) = values.as_object() {
        for (k, v) in obj {
            let s = match v {
                Value::String(s) => s.clone(),
                Value::Bool(b) => b.to_string(),
                Value::Number(n) => n.to_string(),
                _ => continue,
            };
            map.insert(k.clone(), s);
        }
    }
    settings.apply(&map);
}

/// 读一帧：`Content-Length: N\r\n\r\n` + JSON 正文。
async fn read_frame<R: tokio::io::AsyncBufRead + Unpin>(reader: &mut R) -> Option<String> {
    let mut length: Option<usize> = None;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).await.ok()? == 0 {
            return None;
        }
        let header = header.trim();
        if header.is_empty() {
            if let Some(n) = length {
                let mut body = vec![0u8; n];
                reader.read_exact(&mut body).await.ok()?;
                return Some(String::from_utf8_lossy(&body).into_owned());
            }
            continue;
        }
        if let Some(v) = header
            .split_once(':')
            .filter(|(k, _)| k.eq_ignore_ascii_case("content-length"))
            .and_then(|(_, v)| v.trim().parse().ok())
        {
            length = Some(v);
        }
    }
}

/// 写一帧。
async fn write_frame<W: tokio::io::AsyncWrite + Unpin>(out: &mut W, value: &Value) -> Result<()> {
    let data = serde_json::to_vec(value)?;
    out.write_all(format!("Content-Length: {}\r\n\r\n", data.len()).as_bytes())
        .await?;
    out.write_all(&data).await?;
    out.flush().await?;
    Ok(())
}

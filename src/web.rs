// 本地 HTTP：REST 接口 + MCP 端点 + 一个最小的页面。
//
// 其它插件可以直接 POST /api/notify 发通知；NPA 主体代理走 /plugins/notify/mcp。
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use std::sync::Arc;

use crate::app::AppState;

const PAGE: &str = r#"<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<title>NPA 通知服务</title>
<style>
 body{font:14px/1.6 -apple-system,"PingFang SC",sans-serif;margin:0;background:#f6f7f9;color:#1c1e21}
 header{padding:16px 24px;background:#fff;border-bottom:1px solid #e5e6eb}
 h1{font-size:17px;margin:0}
 main{max-width:900px;margin:24px auto;padding:0 24px}
 section{background:#fff;border:1px solid #e5e6eb;border-radius:10px;padding:16px 20px;margin-bottom:16px}
 h2{font-size:14px;margin:0 0 10px;color:#606a76}
 input,textarea{width:100%;box-sizing:border-box;padding:8px 10px;border:1px solid #d5d8dd;border-radius:6px;font:inherit}
 button{margin-top:10px;padding:8px 16px;border:0;border-radius:6px;background:#2f6feb;color:#fff;font:inherit;cursor:pointer}
 pre{background:#f2f3f5;padding:12px;border-radius:8px;overflow:auto;font-size:12px}
 table{width:100%;border-collapse:collapse;font-size:13px}
 td,th{border-bottom:1px solid #eceef0;padding:6px 4px;text-align:left;vertical-align:top}
</style>
</head>
<body>
<header><h1>NPA 通知服务</h1></header>
<main>
<section>
  <h2>发一条通知</h2>
  <input id="title" placeholder="标题">
  <input id="body" placeholder="正文" style="margin-top:8px">
  <input id="url" placeholder="点击后打开的链接（可选）" style="margin-top:8px">
  <input id="timeout" type="number" placeholder="保留时长（秒，0 = 默认 3600）" style="margin-top:8px">
  <button onclick="send()">发送</button>
  <pre id="out" style="margin-top:12px;display:none"></pre>
</section>
<section>
  <h2>状态</h2>
  <pre id="status">加载中…</pre>
</section>
<section>
  <h2>最近的通知</h2>
  <table id="list"><tbody></tbody></table>
</section>
</main>
<script>
async function post(path, body){
  const r = await fetch(path, {method:'POST', headers:{'Content-Type':'application/json'}, body: JSON.stringify(body||{})});
  return r.json();
}
async function send(){
  const out = document.getElementById('out');
  out.style.display='block';
  out.textContent = JSON.stringify(await post('/api/notify', {
    title: document.getElementById('title').value,
    body: document.getElementById('body').value,
    url: document.getElementById('url').value,
    timeout_secs: Number(document.getElementById('timeout').value || 0)
  }), null, 2);
  refresh();
}
async function refresh(){
  document.getElementById('status').textContent = JSON.stringify(await (await fetch('/api/status')).json(), null, 2);
  const data = await (await fetch('/api/notifications')).json();
  const tbody = document.querySelector('#list tbody');
  tbody.innerHTML = '';
  (data.notifications||[]).forEach(n=>{
    const tr = document.createElement('tr');
    tr.innerHTML = '<td>'+n.id+'</td><td>'+n.title+'</td><td>'+(n.body||'')+'</td><td>'+(n.delivered?'已投递':'失败')+'</td>';
    tbody.appendChild(tr);
  });
}
refresh();
</script>
</body>
</html>
"#;

/// 组装路由。
pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/api/notify", post(api_notify))
        .route("/api/notifications", get(api_notifications))
        .route("/api/status", get(api_status))
        .route("/health", get(api_health))
        .merge(crate::mcp::routes())
        .with_state(state)
}

/// 首页。
async fn index() -> impl IntoResponse {
    Html(PAGE)
}

/// POST /api/notify —— 别的插件调它发通知。
async fn api_notify(_state: State<Arc<AppState>>, Json(body): Json<Value>) -> Response {
    let title = body
        .get("title")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let Some(title) = title else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"ok":false,"error":"缺少 title"})),
        )
            .into_response();
    };
    let args = json!({
        "title": title,
        "body": body.get("body").and_then(|v| v.as_str()).unwrap_or_default(),
        "url": body.get("url").and_then(|v| v.as_str()).unwrap_or_default(),
        "source": body.get("source").and_then(|v| v.as_str()).unwrap_or_default(),
        "timeout_secs": body.get("timeout_secs").and_then(|v| v.as_u64()).unwrap_or_default(),
    });
    match crate::tools::call("notify_send", args).await {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"ok":false,"error": format!("{e:#}")})),
        )
            .into_response(),
    }
}

/// GET /api/notifications —— 最近发过的通知。
async fn api_notifications(State(state): State<Arc<AppState>>) -> Json<Value> {
    let limit = state.settings.read().map(|s| s.history_size).unwrap_or(100);
    Json(json!({"notifications": state.recent(limit)}))
}

/// GET /api/status —— 服务状态。
async fn api_status(_state: State<Arc<AppState>>) -> Json<Value> {
    crate::tools::call("notify_status", json!({}))
        .await
        .map(Json)
        .unwrap_or_else(|e| Json(json!({"error": format!("{e:#}")})))
}

/// GET /health —— 探活。
async fn api_health() -> Json<Value> {
    Json(json!({"ok": true, "id": crate::PLUGIN_ID}))
}

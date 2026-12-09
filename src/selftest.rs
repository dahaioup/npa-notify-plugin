// 离线自检：不依赖外部服务，检查协议、工具与 HTTP 端点是否正常。
use crate::app;
use crate::pluginrpc;
use anyhow::Result;
use serde_json::json;

/// 跑一遍自检。
pub async fn run() -> Result<()> {
    let state = app::AppState::load()?;
    app::set_state(state.clone());

    // 1) NPA 握手信息。
    let settings = state.settings.read().unwrap().clone();
    let info = pluginrpc::info(&settings);
    let slot = info.get("slot").cloned().unwrap_or(json!({}));
    println!(
        "✓ NPA 握手信息: id={} 槽位={} 端口={} 工具 {} 个",
        info.get("id").and_then(|v| v.as_str()).unwrap_or("?"),
        slot.get("name").and_then(|v| v.as_str()).unwrap_or("?"),
        slot.get("http_port").and_then(|v| v.as_u64()).unwrap_or(0),
        crate::tools::tools().len()
    );

    // 2) 工具清单与参数说明。
    let tools = crate::tools::tools();
    assert!(!tools.is_empty(), "工具清单是空的");
    for tool in &tools {
        assert!(!tool.description.is_empty(), "工具 {} 没有说明", tool.name);
    }
    println!(
        "✓ 工具清单: {}",
        tools.iter().map(|t| t.name).collect::<Vec<_>>().join(", ")
    );

    // 3) 参数应用。
    let mut local = settings.clone();
    local.apply(&std::collections::BTreeMap::from([
        ("history_size".to_string(), "42".to_string()),
        ("http_port".to_string(), "56757".to_string()),
    ]));
    assert_eq!(local.history_size, 42);
    println!(
        "✓ 参数应用: history_size={} http_port={}",
        local.history_size, local.http_port
    );

    // 4) MCP 报文：initialize / tools/list。
    let init = crate::mcp::init_response();
    assert_eq!(
        init.pointer("/result/protocolVersion")
            .and_then(|v| v.as_str()),
        Some("2025-06-18")
    );
    let list = crate::mcp::tools_list_response();
    let count = list
        .pointer("/result/tools")
        .and_then(|v| v.as_array())
        .map(|a| a.len())
        .unwrap_or(0);
    assert_eq!(count, tools.len(), "MCP 工具数对不上");
    println!("✓ MCP 端点: protocolVersion=2025-06-18，tools/list 返回 {count} 个工具");

    // 5) 状态查询。
    let status = crate::tools::call("notify_status", json!({})).await?;
    assert!(status.get("platform").is_some());
    println!(
        "✓ 服务状态: platform={} permission={}",
        status
            .get("platform")
            .and_then(|v| v.as_str())
            .unwrap_or("?"),
        status
            .get("permission")
            .and_then(|v| v.as_str())
            .unwrap_or("?")
    );

    println!("全部自检通过。");
    Ok(())
}

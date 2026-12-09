# NPA 通知插件（npa-notify）

跨平台系统通知服务。别的 NPA 插件把通知交给它，它负责弹到系统通知中心，
并且支持**点击通知直接跳转到指定页面**。

纯 Rust 实现，零外部依赖：Linux 走 D-Bus（自带 zbus，不需要装 libnotify），
Windows 走系统 toast，macOS 走 UNUserNotificationCenter。

- 槽位名：`notify`
- 默认端口：**56757**（邮箱插件占 56756）
- 许可：MIT OR Apache-2.0

## 为什么单独做成插件

通知是通用能力，不该绑在某个插件里。做成独立服务后：

- 邮箱插件发新邮件提醒 → 调通知服务，不再自己实现一套系统通知。
- 其它插件（文件变动、任务完成、节点上线……）直接复用同一套通知能力。
- 通知授权、helper 安装、点击回调这些跨平台差异只维护一份。

## 两种调用方式

### 1. REST（插件之间最简单的方式）

```bash
curl -X POST http://127.0.0.1:56757/api/notify \
  -H 'Content-Type: application/json' \
  -d '{"title":"新邮件","body":"来自同事的邮件","url":"http://127.0.0.1:56756/?uid=1","source":"邮箱"}'
```

返回：

```json
{"id": 12, "delivered": true, "detail": "已投递"}
```

### 2. MCP（给 NPA 主体/AI 用）

NPA 主体代理的地址是 `http://127.0.0.1:56700/plugins/notify/mcp`
（core 会自动加 `npa-notify.` 前缀，所以对外的工具名是 `npa-notify.notify_send`）。

| 工具 | 说明 |
| --- | --- |
| `notify_send` | 发通知。参数：`title`（必填）、`body`、`url`（点击后打开）、`source`、`timeout_secs` |
| `notify_status` | 看状态：系统通知权限、helper 是否在跑、队列长度、历史条数 |
| `notify_list` | 列出最近发过的通知 |

## HTTP 接口

| 方法 | 路径 | 说明 |
| --- | --- | --- |
| GET | `/` | 小页面：发通知、看状态、看历史 |
| POST | `/api/notify` | 发一条通知 |
| GET | `/api/notifications` | 最近发过的通知 |
| GET | `/api/status` | 服务状态 |
| GET | `/health` | 探活 |
| POST | `/mcp` | MCP（Streamable HTTP） |

## 各平台的通知机制

| 平台 | 机制 | 点击跳转 |
| --- | --- | --- |
| Linux | D-Bus `org.freedesktop.Notifications` | 通知带「打开」按钮，点按钮打开链接 |
| Windows | WinRT toast | 通知带按钮；系统激活事件若没回到本进程，正文里也带链接兜底 |
| macOS | UNUserNotificationCenter | 通知带「打开」按钮，点按钮打开链接 |

### macOS 的特殊处理

macOS 的新通知接口要求进程**必须带 bundle id**，命令行进程根本发不出通知；
而老的 NSUserNotificationCenter 接口在 macOS 26 上已经被系统拒绝
（系统日志：`Legacy client ... You can't mix modern clients with legacy clients.`）。

所以 macOS 上的做法是：

1. 服务把通知写进队列目录 `~/.npa/notify/queue/`；
2. 拉起 helper `.app`（`~/Applications/NPA Notify.app`，bundle id `com.npa.notify`）；
3. helper 是同一份二进制的 `notifier` 角色，它是个真正的 Cocoa 应用
   （`NSApplicationActivationPolicy::Accessory` + `NSApp.run()`），
   在主线程跑事件循环，才能接住系统的激活事件和通知点击回调；
4. helper 展示通知，等用户点击，点「打开」就打开链接。

第一次使用会弹出系统的通知授权框，需要点「允许」。
helper 装好后会自动常驻（空闲 300 秒退出），服务不会反复拉起它。
手动安装：

```bash
npa-notify install-notifier
```

没有 helper 时会退回 `osascript display notification`：能送达，但点不开链接。

## 安装

把 `npa-plugin-notify_<os>_<arch>.tar.gz` 解开，放到 NPA 的插件目录，
可执行文件命名为 `npa-notify-<goos>-<goarch>`（core 按这个前缀找插件进程）：

```
~/.npa/plugins/notify/npa-notify-darwin-arm64
```

Linux 包是 musl 静态链接，目标机不需要装 glibc，也不需要任何 `.so`；
Windows 包是 mingw + 静态 CRT，目标机不需要装 VC++ 运行时。

## 参数

| 参数 | 默认 | 说明 |
| --- | --- | --- |
| `http_port` | 56757 | 服务端口 |
| `allow_lan` | false | 允许局域网访问（默认只监听回环） |
| `history_size` | 100 | 历史保留条数 |

在 NPA 里改：`plugin.notify.<key>`。

## 开发

```bash
cargo build --release
cargo run --release -- selftest   # 离线自检（不连外网）
cargo run --release -- serve      # 只起本地 HTTP，浏览器打开 http://127.0.0.1:56757/
```

## 体积

单平台二进制约 1.4 MB，`tar.gz` 约 0.7 MB（CI 门禁 5 MiB，用户要求 ≤10 MB）。
实测五平台产物 tar.gz：darwin-arm64 0.70 MiB、darwin-amd64 0.74 MiB、windows-amd64 0.72 MiB、
linux-arm64 1.03 MiB、linux-amd64 1.08 MiB。

## 文档与示例的隐私红线

通知服务会经手标题、正文、跳转链接，这些内容常常来自真实业务，所以：

- **仓库里的示例一律用占位符**：账号写 `example.com`，人名写「同事」，链接写 `uid=1`；
- 不要把真实收件人、发件人、邮件标题、内网地址、节点 ID 写进 README、注释或测试数据；
- 已经提交过的隐私内容不能靠「再改一次」清掉：要么 `git filter-branch` 重写历史，
  要么删库重建（本项目踩过这个坑）。

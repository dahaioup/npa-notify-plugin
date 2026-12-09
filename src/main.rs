// NPA 通知插件入口。
//
// 子命令：
//   plugin          以 NPA 插件模式运行（stdin/stdout JSON-RPC），同时开本地 HTTP（REST + MCP）。
//   serve           只开本地 HTTP（浏览器直接用页面 / 其它插件直接调 REST）。
//   selftest        离线自检（CI 里跑这个）。
//   install-notifier 安装 macOS 通知 helper。
use anyhow::{Context, Result};
use clap::{Parser, Subcommand};

mod app;
mod config;
mod mcp;
mod notify;
mod pluginrpc;
mod selftest;
mod tools;
mod web;

/// 插件 id（core 用它登记插件）。
pub const PLUGIN_ID: &str = "npa-notify";
/// 插件显示名。
pub const PLUGIN_NAME: &str = "NPA 通知";
/// 默认端口（官方插件段 56750–56799；邮箱插件占 56756）。
pub const DEFAULT_HTTP_PORT: u16 = 56757;

#[derive(Parser)]
#[command(
    name = "npa-notify",
    version,
    about = "NPA 通知插件：跨平台系统通知服务，带 MCP 接口供其它插件调用"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// 以 NPA 插件模式运行（默认）。
    Plugin,
    /// 只启动本地 HTTP 服务。
    Serve {
        /// 监听端口。
        #[arg(long, default_value_t = DEFAULT_HTTP_PORT)]
        port: u16,
        /// 监听 0.0.0.0（允许局域网访问）。
        #[arg(long, default_value_t = false)]
        lan: bool,
    },
    /// 离线自检。
    Selftest,
    /// 安装 macOS 通知 helper（其它平台无效）。
    ///
    /// macOS 的新通知接口要求进程带 bundle id，所以需要一个 .app 包来发通知。
    /// 第一次需要发通知时也会自动装一次。
    InstallNotifier {
        /// 安装路径（默认为 ~/Applications/NPA Notify.app）。
        #[arg(long)]
        dest: Option<std::path::PathBuf>,
    },
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("NPA_NOTIFY_LOG")
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_target(false)
        .init();

    // helper .app 由 LaunchServices 拉起，argv 里可能夹带 -psn_xxx 这类参数，
    // clap 会直接报错，所以 notifier 角色不走 clap 解析。
    let argv: Vec<String> = std::env::args().collect();
    if argv.iter().any(|a| a == "notifier") || running_in_helper_app() {
        return notifier_main();
    }

    let cli = Cli::parse();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("创建 tokio 运行时失败")?;

    match cli.command.unwrap_or(Command::Plugin) {
        Command::Plugin => rt.block_on(run_plugin()),
        Command::Serve { port, lan } => rt.block_on(run_serve(port, lan)),
        Command::Selftest => rt.block_on(selftest::run()),
        Command::InstallNotifier { dest } => install_notifier(dest),
    }
}

/// 是否运行在通知 helper .app 里。
///
/// 用户点通知时，系统是直接把 helper .app 唤起的（argv 里没有 `notifier`），
/// 这时也要走通知角色，否则会当成普通命令行跑起来。
#[cfg(target_os = "macos")]
fn running_in_helper_app() -> bool {
    use objc2_foundation::NSBundle;
    NSBundle::mainBundle()
        .bundleIdentifier()
        .map(|id| id.to_string() == "com.npa.notify")
        .unwrap_or(false)
}

/// 其它平台没有 helper .app。
#[cfg(not(target_os = "macos"))]
fn running_in_helper_app() -> bool {
    false
}

/// macOS 通知 helper 的角色：轮询通知队列、显示通知、处理点击。
#[cfg(target_os = "macos")]
fn notifier_main() -> Result<()> {
    notify::notifier_main()
}

/// 非 macOS 平台没有 helper 概念。
#[cfg(not(target_os = "macos"))]
fn notifier_main() -> Result<()> {
    anyhow::bail!("notifier 角色只用于 macOS 的通知 helper")
}

/// 手动安装 macOS 通知 helper。
#[cfg(target_os = "macos")]
fn install_notifier(dest: Option<std::path::PathBuf>) -> Result<()> {
    let app = notify::install_helper(dest)?;
    println!("已安装通知 helper：{}", app.display());
    println!("系统会询问是否允许通知，请点「允许」。");
    Ok(())
}

/// 其它平台直接提示。
#[cfg(not(target_os = "macos"))]
fn install_notifier(_dest: Option<std::path::PathBuf>) -> Result<()> {
    println!("当前平台不需要通知 helper（Linux 用 D-Bus，Windows 用系统 toast）。");
    Ok(())
}

/// 插件模式：HTTP 服务 + stdio 协议。
async fn run_plugin() -> Result<()> {
    let state = app::AppState::load()?;
    app::set_state(state.clone());
    let settings = state.settings.read().unwrap().clone();

    // 参数变更通道：stdio 那边收到 plugin.settings.apply 就从这里写回状态。
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<app::Settings>();
    {
        let state = state.clone();
        tokio::spawn(async move {
            while let Some(s) = rx.recv().await {
                let mut cur = state.settings.write().unwrap();
                tracing::info!("参数已更新: {:?}", s.values());
                *cur = s;
            }
        });
    }

    // REST + MCP 服务。端口取参数里的 http_port（默认 56757）。
    let bind = bind_addr(settings.allow_lan);
    let listen_addr = format!("{bind}:{}", settings.http_port);
    match tokio::net::TcpListener::bind(&listen_addr).await {
        Ok(listener) => {
            tracing::info!(
                addr = %listener.local_addr()?,
                "通知服务已启动"
            );
            let web_state = state.clone();
            tokio::spawn(async move {
                if let Err(e) = axum::serve(listener, web::router(web_state)).await {
                    tracing::error!("HTTP 服务退出: {e}");
                }
            });
        }
        Err(e) => tracing::error!("监听 {listen_addr} 失败（服务不可用）: {e}"),
    }

    let mut local = settings;
    pluginrpc::run(state, &mut local, tx).await
}

/// 只开 HTTP 服务。
async fn run_serve(port: u16, lan: bool) -> Result<()> {
    let state = app::AppState::load()?;
    app::set_state(state.clone());
    let bind = if lan { "0.0.0.0" } else { "127.0.0.1" };
    let listener = tokio::net::TcpListener::bind((bind, port)).await?;
    println!(
        "NPA 通知服务已启动：http://{bind}:{port}/api/notify  （数据目录 {}）",
        config::notify_dir().display()
    );
    axum::serve(listener, web::router(state))
        .await
        .context("HTTP 服务退出")?;
    Ok(())
}

/// 监听地址：默认只听本机回环。
fn bind_addr(allow_lan: bool) -> &'static str {
    if allow_lan {
        "0.0.0.0"
    } else {
        "127.0.0.1"
    }
}

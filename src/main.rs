mod config;
mod event_log;
mod filter;
mod logger;

use core_foundation::base::TCFType;
use core_foundation::mach_port::CFMachPortRef;
use core_foundation::runloop::{CFRunLoop, kCFRunLoopCommonModes};
use core_graphics::event::{
    CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventType,
    CallbackResult,
};
use signal_hook::{consts::*, iterator::Signals};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use config::Config;
use filter::{FilterConfig, MouseState, should_drop};
use std::collections::HashMap;
use tracing::{error, info};

// ============================================================
// macOS 辅助功能权限检查 API（FFI 绑定）
//
// CGPreflightListenEventAccess  — 检查当前进程是否已有辅助功能权限
// CGRequestListenEventAccess    — 弹出系统授权对话框，请求辅助功能权限
//
// 这两个函数来自 CoreGraphics 框架，core-graphics crate 未直接暴露，
// 所以通过 FFI 直接链接。
// ============================================================
unsafe extern "C" {
    fn CGPreflightListenEventAccess() -> bool;
    fn CGEventTapEnable(tap: CFMachPortRef, enable: bool);
}

/// 检查辅助功能权限。
///
/// 如果未授权，打印手动添加指引并退出。
/// CGRequestListenEventAccess 对 launchd 启动的后台进程不会弹窗，
/// 所以不依赖它，直接引导用户手动操作。
fn ensure_accessibility_permission() -> anyhow::Result<()> {
    if unsafe { CGPreflightListenEventAccess() } {
        info!("accessibility permission: granted");
        return Ok(());
    }

    let exe = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| "xuxing".into());

    error!("accessibility permission: not granted");
    error!("需要辅助功能权限才能拦截键盘事件。");
    error!("");
    error!("请手动操作：");
    error!("  1. 打开 系统设置 → 隐私与安全性 → 辅助功能");
    error!("  2. 点 + 号，找到并添加: {exe}", exe = exe);
    error!("  3. 重新启动 xuxing");
    error!("");
    error!("注意：每次重新编译后需要在辅助功能中重新添加。");

    anyhow::bail!("辅助功能权限未授予，请按上述步骤手动添加后重试。");
}

/// 配置和数据目录：`~/.xuxing/`
/// 该目录下存放 config.toml（配置文件）和 xuxing.log（日志文件）。
fn config_dir() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    PathBuf::from(home).join(".xuxing")
}

fn main() -> anyhow::Result<()> {
    let dir = config_dir();
    let (log_path, _guard) = logger::init(&dir);
    // _guard 必须持有到程序结束，否则 tracing-appender 的后台写盘线程会被丢弃

    info!("xuxing starting (pid={})", std::process::id());
    info!("log file: {}", log_path.display());

    // 加载配置文件，如果不存在则自动创建默认配置
    let config_path = dir.join("config.toml");
    let config = Config::load(&config_path)?;
    info!("config loaded from {}", config_path.display());

    // FilterConfig 是只读的，初始化后不再变化，用 Arc 共享给回调。
    // FilterState 是可变状态，用 Arc<Mutex<>> 在回调中修改。
    let filter_config = Arc::new(FilterConfig::new(
        config.to_key_delays(),
        config.options.enabled,
        config.options.use_dropped_timestamp,
        config.options.skip_keyboard_types.clone(),
    ));
    let filter_state = Arc::new(Mutex::new(HashMap::new()));
    let filter_mouse_state = Arc::new(Mutex::new(MouseState::default()));

    // ============================================================
    // 信号处理线程
    //
    // macOS 上，进程可以接收 Unix 信号：
    //   SIGINT  — 用户按 Ctrl+C
    //   SIGTERM — 系统请求进程退出（kill 默认信号）
    //   SIGHUP  — 传统上表示"终端断开"，这里借用来做配置热重载
    //
    // 注意：CFRunLoop 是 macOS 的事件循环机制，类似于 Windows 的消息循环。
    // 主线程阻塞在 CFRunLoop::run_current() 上等待系统事件。
    // 要退出程序，必须调用 CFRunLoop::get_main().stop() 来终止事件循环。
    // ============================================================

    let mut signals = Signals::new([SIGINT, SIGTERM])?;
    std::thread::spawn(move || {
        let sig = signals.forever().next().expect("signal iterator is empty");
        info!("received signal {}, shutting down", sig);
        // 停止主线程的 CFRunLoop，让程序从 run_current() 返回
        CFRunLoop::get_main().stop();
    });

    // ============================================================
    // CGEventTap — macOS 事件拦截机制
    //
    // CGEventTap 是 macOS 提供的底层 API，允许程序在系统级别拦截输入事件。
    // 可以把它理解为"键盘事件的全局钩子"。
    //
    // 参数说明：
    //   Session              — 拦截当前用户会话的事件（而非系统全局）
    //   HeadInsertEventTap   — 在其他监听器之前先收到事件（我们最先处理）
    //   Default              — 默认选项（Active tap，事件会被拦截）
    //
    // 监听的事件类型：
    //   KeyDown              — 按键按下
    //   KeyUp                — 按键松开
    //   FlagsChanged         — 修饰键变化（Shift/Ctrl/Cmd/Option 按下或松开）
    //
    // 回调返回值：
    //   CallbackResult::Drop — 丢弃该事件，后续应用不会收到
    //   CallbackResult::Keep — 放行该事件，正常传递给应用
    //
    // 注意：创建 Event Tap 需要"辅助功能"权限。
    // 如果权限未授予，CGEventTap::new 会返回 Err，
    // 用户需要在 系统设置 → 隐私与安全性 → 辅助功能 中授权。
    // ============================================================

    // 检查并请求辅助功能权限（没有权限则弹出系统授权对话框）
    ensure_accessibility_permission()?;

    let cfg = filter_config.clone();
    let state = filter_state.clone();
    let mouse_state = filter_mouse_state.clone();
    let tap_port = Arc::new(AtomicUsize::new(0));
    let tap_port_callback = tap_port.clone();
    let tap = match CGEventTap::new(
        CGEventTapLocation::Session,
        CGEventTapPlacement::HeadInsertEventTap,
        CGEventTapOptions::Default,
        vec![
            CGEventType::KeyDown,
            CGEventType::KeyUp,
            CGEventType::FlagsChanged,
            CGEventType::LeftMouseDown,
            CGEventType::LeftMouseUp,
            CGEventType::RightMouseDown,
            CGEventType::RightMouseUp,
            // CGEventType::MouseMoved,
            CGEventType::ScrollWheel,
        ],
        move |_proxy, event_type, event| {
            if matches!(
                event_type,
                CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput
            ) {
                event_log::log_callback_result(event_type, event, "Keep");
                let port = tap_port_callback.load(Ordering::Relaxed);
                debug_assert_ne!(port, 0);
                unsafe { CGEventTapEnable(port as CFMachPortRef, true) }
                return CallbackResult::Keep;
            }

            let mut s = state.lock().unwrap();
            let mut ms = mouse_state.lock().unwrap();
            let dropped = should_drop(&cfg, &mut s, &mut ms, event);
            let result = if dropped { "Drop" } else { "Keep" };
            event_log::log_callback_result(event_type, event, result);
            if dropped {
                CallbackResult::Drop
            } else {
                CallbackResult::Keep
            }
        },
    ) {
        Ok(tap) => {
            tap_port.store(
                tap.mach_port().as_concrete_TypeRef() as usize,
                Ordering::Relaxed,
            );
            tap
        }
        Err(_) => {
            error!("failed to create event tap (permission issue?)");
            anyhow::bail!("failed to create event tap");
        }
    };

    // ============================================================
    // CFRunLoop — macOS 的事件循环
    //
    // CGEventTap 本身不会自动工作，它需要被"挂载"到一个 RunLoop 上。
    // RunLoop 是 macOS/iOS 的核心事件处理机制：
    //   - 每个线程可以有一个 RunLoop
    //   - RunLoop 循环等待事件（输入、定时器等），然后分发给对应的处理器
    //   - 主线程的 RunLoop 由系统自动创建
    //
    // 这里的流程：
    //   1. 从 Event Tap 获取底层的 mach_port（Mach 端口，macOS 内核通信机制）
    //   2. 用 mach_port 创建一个 RunLoop Source（事件源）
    //   3. 把 Source 添加到当前线程的 RunLoop
    //   4. 启用 Event Tap
    //   5. 调用 run_current() 进入事件循环，阻塞等待
    //
    // kCFRunLoopCommonModes 表示在"通用模式"下处理事件，
    // 这样即使有模态对话框弹出，事件拦截也不会中断。
    // ============================================================
    let loop_source = match tap.mach_port().create_runloop_source(0) {
        Ok(src) => src,
        Err(_) => {
            error!("failed to create run loop source");
            anyhow::bail!("failed to create run loop source");
        }
    };
    let rl = CFRunLoop::get_current();
    rl.add_source(&loop_source, unsafe { kCFRunLoopCommonModes });
    tap.enable();

    info!("event tap created, entering run loop");
    info!(
        "running (pid={}), log at {}",
        std::process::id(),
        log_path.display()
    );

    // 阻塞当前线程，进入事件循环。
    // 程序会一直停在这里处理键盘事件，直到收到 SIGINT/SIGTERM 信号，
    // 信号处理线程调用 CFRunLoop::get_main().stop() 后，这行才会返回。
    CFRunLoop::run_current();

    info!("event tap removed, exiting");
    Ok(())
}

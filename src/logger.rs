use std::fs;
use std::path::PathBuf;
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::fmt;
use tracing_subscriber::fmt::time::OffsetTime;
use tracing_subscriber::EnvFilter;

/// 初始化日志系统，将日志写入 `{log_dir}/xuxing.log`，按天轮转。
///
/// 使用 tracing + tracing-appender 的非阻塞 writer：
/// 日志调用只写入内存缓冲区，由独立的后台线程批量刷盘，
/// 即使在高频事件回调中打日志也不会阻塞主线程。
///
/// 日志级别默认为 INFO，可通过环境变量 `RUST_LOG` 覆盖。
///
/// 返回日志文件路径和 WorkerGuard。
/// **调用方必须持有返回的 `WorkerGuard`**，否则后台线程会被立即丢弃，
/// 缓冲区中的日志将丢失。
pub fn init(log_dir: &PathBuf) -> (PathBuf, WorkerGuard) {
    // 确保日志目录存在
    fs::create_dir_all(log_dir).ok();

    let log_path = log_dir.join("xuxing.log");

    // 按天轮转：当前日志写入 xuxing.log，每天零点自动归档为 xuxing.log.YYYY-MM-DD
    let file_appender = tracing_appender::rolling::daily(log_dir, "xuxing.log");
    let (non_blocking, guard) = tracing_appender::non_blocking(file_appender);

    // 日志格式：`2026-05-29T10:30:00.123+08:00 INFO xuxing: message`
    let timer = OffsetTime::local_rfc_3339().expect("could not get local time offset");
    fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_writer(non_blocking)
        .with_target(false)
        .with_timer(timer)
        .init();

    (log_path, guard)
}

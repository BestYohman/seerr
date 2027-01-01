//! Messages to the screen and to config/logs, as Seerr writes them.

use std::path::Path;

use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// Keep the guard: logs are written until it is dropped
pub fn init(config: &Path) -> Option<WorkerGuard> {
    let level = std::env::var("LOG_LEVEL")
        .unwrap_or_else(|_| "debug".into())
        .to_lowercase();
    let filter = EnvFilter::try_new(format!("warn,seerr={level}"))
        .unwrap_or_else(|_| EnvFilter::new("info"));
    let folder = config.join("logs");
    let _ = std::fs::create_dir_all(&folder);
    let file = tracing_appender::rolling::Builder::new()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix("seerr")
        .filename_suffix("log")
        .max_log_files(7)
        .build(&folder)
        .ok();
    let screen = tracing_subscriber::fmt::layer().with_target(false);
    match file {
        Some(file) => {
            let (writer, guard) = tracing_appender::non_blocking(file);
            let _ = tracing_subscriber::registry()
                .with(filter)
                .with(screen)
                .with(
                    tracing_subscriber::fmt::layer()
                        .with_ansi(false)
                        .with_target(false)
                        .with_writer(writer),
                )
                .try_init();
            Some(guard)
        }
        None => {
            let _ = tracing_subscriber::registry()
                .with(filter)
                .with(screen)
                .try_init();
            None
        }
    }
}

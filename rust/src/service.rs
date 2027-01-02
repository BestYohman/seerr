//! On Windows, the program runs as its own service: `seerr.exe service` is what
//! Windows starts. Elsewhere there is nothing to do here.

#[cfg(windows)]
mod windows {
    use std::ffi::OsString;
    use std::time::Duration;

    use windows_service::service::{
        ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus,
        ServiceType,
    };
    use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
    use windows_service::{define_windows_service, service_dispatcher};

    pub const NAME: &str = "Seerr";

    define_windows_service!(ffi_main, service_main);

    fn service_main(_arguments: Vec<OsString>) {
        let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();
        let stop_tx = std::sync::Mutex::new(Some(stop_tx));
        let handler = move |control| match control {
            ServiceControl::Stop | ServiceControl::Shutdown => {
                if let Some(tx) = stop_tx.lock().unwrap().take() {
                    let _ = tx.send(());
                }
                ServiceControlHandlerResult::NoError
            }
            ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
            _ => ServiceControlHandlerResult::NotImplemented,
        };
        let Ok(status) = service_control_handler::register(NAME, handler) else {
            return;
        };
        let report = |state, accept| {
            let _ = status.set_service_status(ServiceStatus {
                service_type: ServiceType::OWN_PROCESS,
                current_state: state,
                controls_accepted: accept,
                exit_code: ServiceExitCode::Win32(0),
                checkpoint: 0,
                wait_hint: Duration::from_secs(20),
                process_id: None,
            });
        };
        report(
            ServiceState::Running,
            ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
        );

        // Windows starts services in the system folder; the settings go where the
        // installer said, or next to the program
        if std::env::var_os("CONFIG_DIRECTORY").is_none() {
            if let Some(dir) = std::env::var_os("ProgramData") {
                // SAFETY: nothing else runs yet
                unsafe {
                    std::env::set_var("CONFIG_DIRECTORY", std::path::Path::new(&dir).join("Seerr"))
                };
            }
        }
        let result = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(anyhow::Error::from)
            .and_then(|rt| {
                rt.block_on(crate::serve(async {
                    let _ = stop_rx.await;
                }))
            });
        if let Err(e) = &result {
            tracing::error!(error = %e, "Seerr stopped");
        }
        let _ = status.set_service_status(ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: ServiceState::Stopped,
            controls_accepted: ServiceControlAccept::empty(),
            exit_code: ServiceExitCode::Win32(if result.is_ok() { 0 } else { 1 }),
            checkpoint: 0,
            wait_hint: Duration::default(),
            process_id: None,
        });
    }

    pub fn run() -> anyhow::Result<()> {
        service_dispatcher::start(NAME, ffi_main)?;
        Ok(())
    }
}

/// Handles `service`; true when the program should not start the server itself
pub fn handles_arguments() -> anyhow::Result<bool> {
    let first = std::env::args().nth(1);
    match first.as_deref() {
        #[cfg(windows)]
        Some("service") => {
            windows::run()?;
            Ok(true)
        }
        Some("--version") => {
            println!("{}", crate::state::version());
            Ok(true)
        }
        _ => Ok(false),
    }
}

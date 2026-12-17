//! Minimal SCM service. The MSI owns registration and removal.
use std::{ffi::OsString, sync::mpsc, time::Duration};
use windows_service::{
    define_windows_service,
    service::{
        ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus,
        ServiceType,
    },
    service_control_handler::{self, ServiceControlHandlerResult},
    service_dispatcher,
};

// Keep this identical to services[0].name in installer.json.
const NAME: &str = "RsiExampleService";
define_windows_service!(dispatch, run);

fn main() -> windows_service::Result<()> {
    service_dispatcher::start(NAME, dispatch)
}

fn run(_: Vec<OsString>) {
    let (stop, stopped) = mpsc::channel();
    let callback = move |request| match request {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            let _ = stop.send(());
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    };
    let Ok(handle) = service_control_handler::register(NAME, callback) else {
        return;
    };
    let mut status = ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: ServiceState::Running,
        controls_accepted: ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
        exit_code: ServiceExitCode::NO_ERROR,
        checkpoint: 0,
        wait_hint: Duration::ZERO,
        process_id: None,
    };
    // Block without polling. There is no background work to drain on stop.
    if handle.set_service_status(status.clone()).is_err() || stopped.recv().is_err() {
        status.exit_code = ServiceExitCode::ServiceSpecific(1);
    }
    status.controls_accepted = ServiceControlAccept::empty();
    status.current_state = ServiceState::Stopped;
    let _ = handle.set_service_status(status);
}

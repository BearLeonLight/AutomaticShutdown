use std::{
    ffi::OsString,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, RecvTimeoutError, channel},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use autoshutdown_core::{Config, Effect, Engine};
use autoshutdown_platform::{self as platform, CONFIG_FILE, Caller, SERVICE_EXE, SERVICE_NAME};
use windows_service::{
    define_windows_service,
    service::{
        Service, ServiceAccess, ServiceControl, ServiceControlAccept, ServiceErrorControl,
        ServiceExitCode, ServiceInfo, ServiceStartType, ServiceState, ServiceStatus, ServiceType,
    },
    service_control_handler::{self, ServiceControlHandlerResult},
    service_dispatcher,
    service_manager::{ServiceManager, ServiceManagerAccess},
};

const USAGE: &str =
    "usage: AutomaticShutdown service <install|uninstall|start|stop|simulate [config-dir]>";
const LOG_FILE: &str = "service.log";
const LOG_LIMIT: u64 = 1024 * 1024;

define_windows_service!(ffi_service_main, service_main);

pub fn main(args: &[String]) -> Result<()> {
    match args.first().map(String::as_str) {
        // How the service manager starts the process.
        Some("run") => Ok(service_dispatcher::start(SERVICE_NAME, ffi_service_main)?),
        Some("install") => logged(install()),
        Some("uninstall") => logged(uninstall()),
        Some("start") => logged(start()),
        Some("stop") => logged(stop()),
        Some("simulate") => {
            let dir = match args.get(1) {
                Some(dir) => PathBuf::from(dir),
                None => platform::data_dir()?,
            };
            simulate(&dir)
        }
        _ => bail!(USAGE),
    }
}

/// Records why a command failed. The app starts it without a console, so the
/// message would be lost otherwise.
fn logged(result: Result<()>) -> Result<()> {
    if let Err(e) = &result
        && let Ok(dir) = platform::program_dir()
        && fs::create_dir_all(&dir).is_ok()
    {
        append(&dir.join(LOG_FILE), &format!("{e:#}"));
    }
    result
}

fn service_main(_: Vec<OsString>) {
    if let Err(e) = run_service() {
        log(&format!("service failed: {e:#}"));
    }
}

fn run_service() -> Result<()> {
    let (stop_tx, stop_rx) = channel();
    let status_handle =
        service_control_handler::register(SERVICE_NAME, move |control| match control {
            ServiceControl::Stop | ServiceControl::Shutdown => {
                _ = stop_tx.send(());
                ServiceControlHandlerResult::NoError
            }
            ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
            _ => ServiceControlHandlerResult::NotImplemented,
        })?;
    let status = |state, accepted| ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: state,
        controls_accepted: accepted,
        exit_code: ServiceExitCode::Win32(0),
        checkpoint: 0,
        wait_hint: Duration::default(),
        process_id: None,
    };
    status_handle.set_service_status(status(
        ServiceState::Running,
        ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
    ))?;
    log("service started");
    let result = platform::data_dir().map(|dir| supervise(&dir, &stop_rx));
    status_handle
        .set_service_status(status(ServiceState::Stopped, ServiceControlAccept::empty()))?;
    result
}

fn supervise(data_dir: &Path, stop: &Receiver<()>) {
    let mut engine: Option<Engine> = None;
    let mut reported_bad_config = false;
    loop {
        // When in doubt, assume somebody is there.
        let user_present = platform::agent_running() || platform::user_logged_in().unwrap_or(true);
        if user_present {
            engine = None;
        } else if let Some(engine) = &mut engine {
            tick(engine, |action| platform::perform(action, Caller::Service));
        } else {
            match Config::load(&data_dir.join(CONFIG_FILE)) {
                Ok(config) => {
                    reported_bad_config = false;
                    log("nobody is logged in, taking over the schedule");
                    engine = Some(Engine::new(config, platform::now()));
                }
                Err(e) if !reported_bad_config => {
                    reported_bad_config = true;
                    log(&format!("{e:#}"));
                }
                Err(_) => {}
            }
        }
        match stop.recv_timeout(Duration::from_secs(1)) {
            Err(RecvTimeoutError::Timeout) => {}
            _ => return,
        }
    }
}

/// Without a user there is no input to wait for and nobody to remind.
fn tick(engine: &mut Engine, act: impl Fn(autoshutdown_core::PowerAction) -> Result<()>) {
    let dry_run = engine.config().settings.dry_run;
    for effect in engine.tick(platform::now(), Duration::MAX) {
        match effect {
            Effect::Log {
                task_name, event, ..
            } => log(&format!("[{task_name}] {event:?}")),
            Effect::Execute { action, .. } if dry_run => log(&format!("dry run: {action:?}")),
            Effect::Execute { action, .. } => {
                if let Err(e) = act(action) {
                    log(&format!("{action:?} failed: {e:#}"));
                }
            }
            Effect::ShowReminder(_) | Effect::CloseReminder(_) => {}
        }
    }
}

/// Runs the schedule in the console for two minutes and never shuts down.
fn simulate(data_dir: &Path) -> Result<()> {
    let config = Config::load(&data_dir.join(CONFIG_FILE))?;
    println!(
        "simulating {} task(s); user logged in: {}, app running: {}",
        config.tasks.len(),
        platform::user_logged_in()?,
        platform::agent_running()
    );
    let mut engine = Engine::new(config, platform::now());
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(120) {
        tick(&mut engine, |action| {
            log(&format!("would perform {action:?}"));
            Ok(())
        });
        std::thread::sleep(Duration::from_secs(1));
    }
    Ok(())
}

fn install() -> Result<()> {
    // Runs as LocalSystem, so the executable must live where only
    // administrators can replace it.
    let dir = platform::program_dir()?;
    let target = dir.join(SERVICE_EXE);
    let manager = ServiceManager::local_computer(
        None::<&str>,
        ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
    )?;
    remove_existing(&manager)?;
    fs::create_dir_all(&dir)?;
    let source = std::env::current_exe()?;
    if source != target {
        fs::copy(&source, &target).with_context(|| format!("cannot write {}", target.display()))?;
    }
    let service = manager.create_service(
        &ServiceInfo {
            name: SERVICE_NAME.into(),
            display_name: "Automatic Shutdown".into(),
            service_type: ServiceType::OWN_PROCESS,
            start_type: ServiceStartType::AutoStart,
            error_control: ServiceErrorControl::Normal,
            executable_path: target,
            launch_arguments: vec!["service".into(), "run".into()],
            dependencies: vec![],
            account_name: None,
            account_password: None,
        },
        ServiceAccess::START | ServiceAccess::CHANGE_CONFIG,
    )?;
    service.set_description("Runs scheduled shutdowns while nobody is logged in.")?;
    service.start::<&str>(&[])?;
    println!("installed");
    Ok(())
}

fn uninstall() -> Result<()> {
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?;
    remove_existing(&manager)?;
    let target = platform::program_dir()?.join(SERVICE_EXE);
    // Fails harmlessly when this very file is the one running.
    _ = fs::remove_file(target);
    println!("uninstalled");
    Ok(())
}

fn start() -> Result<()> {
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?;
    let access = ServiceAccess::QUERY_STATUS | ServiceAccess::START;
    let service = manager.open_service(SERVICE_NAME, access)?;
    let state = service.query_status()?.current_state;
    if state != ServiceState::Running && state != ServiceState::StartPending {
        service.start::<&str>(&[])?;
    }
    wait_until(
        || Ok(service.query_status()?.current_state == ServiceState::Running),
        "the service did not start in time",
    )?;
    println!("started");
    Ok(())
}

fn stop() -> Result<()> {
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?;
    let access = ServiceAccess::QUERY_STATUS | ServiceAccess::STOP;
    let service = match manager.open_service(SERVICE_NAME, access) {
        Ok(service) => service,
        Err(e) if is_missing(&e) => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    stop_service(&service)?;
    println!("stopped");
    Ok(())
}

fn stop_service(service: &Service) -> Result<()> {
    let state = service.query_status()?.current_state;
    if state == ServiceState::Stopped {
        return Ok(());
    }
    if state != ServiceState::StopPending {
        service.stop()?;
    }
    wait_until(
        || Ok(service.query_status()?.current_state == ServiceState::Stopped),
        "the service did not stop in time",
    )
}

fn remove_existing(manager: &ServiceManager) -> Result<()> {
    let access = ServiceAccess::QUERY_STATUS | ServiceAccess::STOP | ServiceAccess::DELETE;
    let service: Service = match manager.open_service(SERVICE_NAME, access) {
        Ok(service) => service,
        Err(e) if is_missing(&e) => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    stop_service(&service)?;
    service.delete()?;
    drop(service);
    wait_until(
        || {
            Ok(manager
                .open_service(SERVICE_NAME, ServiceAccess::QUERY_STATUS)
                .is_err_and(|e| is_missing(&e)))
        },
        "the service was not removed in time",
    )
}

fn is_missing(error: &windows_service::Error) -> bool {
    const ERROR_SERVICE_DOES_NOT_EXIST: i32 = 1060;
    matches!(error, windows_service::Error::Winapi(e)
        if e.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST))
}

fn wait_until(done: impl Fn() -> Result<bool>, timeout_message: &str) -> Result<()> {
    for _ in 0..50 {
        if done()? {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    bail!("{timeout_message}")
}

/// Written next to the executable. The shared data directory is writable by
/// users, and a privileged process must not write to paths they control.
fn log(message: &str) {
    println!("{message}");
    if let Ok(exe) = std::env::current_exe() {
        append(&exe.with_file_name(LOG_FILE), message);
    }
}

fn append(path: &Path, message: &str) {
    let now = platform::now().strftime("%Y-%m-%d %H:%M:%S");
    if fs::metadata(path).is_ok_and(|m| m.len() > LOG_LIMIT) {
        _ = fs::rename(path, path.with_extension("log.old"));
    }
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(path) {
        _ = writeln!(file, "{now} {message}");
    }
}

use std::{path::PathBuf, time::Duration};

use anyhow::{Context, Result, bail};
use autoshutdown_core::PowerAction;
use windows::{
    Win32::{
        Foundation::{
            CloseHandle, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, GetLastError,
            HANDLE, HWND, LUID, WAIT_OBJECT_0,
        },
        Security::{
            AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW,
            SE_PRIVILEGE_ENABLED, SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES,
            TOKEN_QUERY,
        },
        System::{
            Com::{
                COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
            },
            Console::{ATTACH_PARENT_PROCESS, AttachConsole},
            RemoteDesktop::{
                WTS_CURRENT_SERVER_HANDLE, WTS_SESSION_INFOW, WTSEnumerateSessionsW, WTSFreeMemory,
                WTSQuerySessionInformationW, WTSUserName,
            },
            Shutdown::{
                EWX_FORCE, EWX_FORCEIFHUNG, EWX_POWEROFF, EWX_REBOOT, ExitWindowsEx,
                InitiateShutdownW, SHTDN_REASON_FLAG_PLANNED, SHTDN_REASON_MAJOR_OTHER,
                SHUTDOWN_FORCE_OTHERS, SHUTDOWN_FORCE_SELF, SHUTDOWN_POWEROFF, SHUTDOWN_RESTART,
            },
            SystemInformation::GetTickCount,
            Threading::{
                CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, GetCurrentProcess,
                GetExitCodeProcess, INFINITE, OpenEventW, OpenMutexW, OpenProcessToken,
                SYNCHRONIZATION_SYNCHRONIZE, SetEvent, WaitForSingleObject,
            },
        },
        UI::{
            Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO},
            Shell::{
                FOLDERID_ProgramData, FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, SEE_MASK_NOASYNC,
                SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, SHGetKnownFolderPath, ShellExecuteExW,
            },
            WindowsAndMessaging::{IsIconic, IsWindowVisible, SW_HIDE, SW_SHOW, ShowWindowAsync},
        },
    },
    core::{GUID, HSTRING, PCWSTR, PWSTR, w},
};
use windows_service::{
    service::{ServiceAccess, ServiceState as ScmState},
    service_manager::{ServiceManager, ServiceManagerAccess},
};

use crate::{Caller, SERVICE_NAME, ServiceState};

const APP_DIR: &str = "AutomaticShutdown";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const MUTEX: PCWSTR = w!("Global\\AutomaticShutdownAgent");
const SHOW_EVENT: PCWSTR = w!("Local\\AutomaticShutdownShow");

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: the handle is owned by this value and closed only here.
        unsafe { _ = CloseHandle(self.0) };
    }
}

/// Starts the shutdown or restart and returns at once.
pub fn perform(action: PowerAction, caller: Caller) -> Result<()> {
    enable_shutdown_privilege()?;
    let reason = SHTDN_REASON_MAJOR_OTHER | SHTDN_REASON_FLAG_PLANNED;
    match caller {
        Caller::Desktop => {
            let flags = match action {
                PowerAction::Shutdown => EWX_POWEROFF | EWX_FORCEIFHUNG,
                PowerAction::ForceShutdown => EWX_POWEROFF | EWX_FORCE,
                PowerAction::Restart => EWX_REBOOT | EWX_FORCEIFHUNG,
            };
            // SAFETY: plain call without pointers.
            unsafe { ExitWindowsEx(flags, reason) }.context("ExitWindowsEx failed")
        }
        Caller::Service => {
            // The service acts only while nobody is logged in, so there is no
            // unsaved work to protect.
            let target = match action {
                PowerAction::Restart => SHUTDOWN_RESTART,
                PowerAction::Shutdown | PowerAction::ForceShutdown => SHUTDOWN_POWEROFF,
            };
            // SAFETY: null strings mean the local machine and no message.
            let code = unsafe {
                InitiateShutdownW(
                    PCWSTR::null(),
                    PCWSTR::null(),
                    0,
                    target | SHUTDOWN_FORCE_OTHERS | SHUTDOWN_FORCE_SELF,
                    reason,
                )
            };
            if code != ERROR_SUCCESS.0 {
                bail!("InitiateShutdownW failed with error {code}");
            }
            Ok(())
        }
    }
}

fn enable_shutdown_privilege() -> Result<()> {
    // SAFETY: every pointer refers to a live local, and the token handle is
    // closed by its guard.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )?;
        let token = OwnedHandle(token);
        let mut luid = LUID::default();
        LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut luid)?;
        let privileges = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: luid,
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
        };
        AdjustTokenPrivileges(token.0, false, Some(&privileges), 0, None, None)?;
        // The call also succeeds when it granted nothing.
        if GetLastError() != ERROR_SUCCESS {
            bail!("this account is not allowed to shut the computer down");
        }
    }
    Ok(())
}

/// Time since the last keyboard, mouse or touch input in this session.
pub fn idle_time() -> Result<Duration> {
    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: `info` is live and its size field is set.
    let ticks = unsafe {
        if !GetLastInputInfo(&mut info).as_bool() {
            bail!("GetLastInputInfo failed");
        }
        GetTickCount()
    };
    // Both counters wrap every 49.7 days.
    Ok(Duration::from_millis(
        ticks.wrapping_sub(info.dwTime).into(),
    ))
}

/// Whether any session, active or disconnected, belongs to a user.
pub fn user_logged_in() -> Result<bool> {
    // SAFETY: the session array and every name buffer are used before they
    // are freed, and freed exactly once.
    unsafe {
        let mut sessions: *mut WTS_SESSION_INFOW = std::ptr::null_mut();
        let mut count = 0;
        WTSEnumerateSessionsW(
            Some(WTS_CURRENT_SERVER_HANDLE),
            0,
            1,
            &mut sessions,
            &mut count,
        )?;
        let mut found = false;
        for session in std::slice::from_raw_parts(sessions, count as usize) {
            let mut name = PWSTR::null();
            let mut bytes = 0;
            if WTSQuerySessionInformationW(
                Some(WTS_CURRENT_SERVER_HANDLE),
                session.SessionId,
                WTSUserName,
                &mut name,
                &mut bytes,
            )
            .is_ok()
            {
                found |= !name.is_null() && *name.0 != 0;
                WTSFreeMemory(name.0.cast());
            }
        }
        WTSFreeMemory(sessions.cast());
        Ok(found)
    }
}

fn known_folder(id: &GUID) -> Result<PathBuf> {
    // SAFETY: the returned string is copied and then freed.
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None)?;
        let text = path.to_string();
        windows::Win32::System::Com::CoTaskMemFree(Some(path.0.cast()));
        Ok(PathBuf::from(text?))
    }
}

/// Shared by the desktop app and the service.
pub fn data_dir() -> Result<PathBuf> {
    Ok(known_folder(&FOLDERID_ProgramData)?.join(APP_DIR))
}

/// Where the service is installed. Only administrators can write there.
pub fn program_dir() -> Result<PathBuf> {
    Ok(known_folder(&FOLDERID_ProgramFiles)?.join(APP_DIR))
}

pub fn autostart_enabled() -> bool {
    windows_registry::CURRENT_USER
        .open(RUN_KEY)
        .and_then(|key| key.get_string(APP_DIR))
        .is_ok()
}

pub fn set_autostart(enabled: bool) -> Result<()> {
    let key = windows_registry::CURRENT_USER.create(RUN_KEY)?;
    if enabled {
        let exe = std::env::current_exe()?;
        key.set_string(APP_DIR, format!("\"{}\" --minimized", exe.display()))?;
    } else if autostart_enabled() {
        key.remove_value(APP_DIR)?;
    }
    Ok(())
}

pub fn service_state() -> ServiceState {
    let query = || -> windows_service::Result<ServiceState> {
        let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?;
        let service = manager.open_service(SERVICE_NAME, ServiceAccess::QUERY_STATUS)?;
        Ok(match service.query_status()?.current_state {
            ScmState::Running => ServiceState::Running,
            _ => ServiceState::Stopped,
        })
    };
    query().unwrap_or(ServiceState::NotInstalled)
}

/// Shows output in the console the program was started from, if any. A
/// windowed program is not connected to it by default.
pub fn attach_console() {
    // SAFETY: plain call without pointers; failing means there is no console.
    unsafe { _ = AttachConsole(ATTACH_PARENT_PROCESS) };
}

/// Runs a `service` command of this program with administrator rights and
/// waits for it to finish.
///
/// Must not be called on the UI thread: while the UAC prompt is open, Windows
/// dispatches window messages on the calling thread. The UI framework would
/// receive them in the middle of handling the click and abort the process.
pub fn run_service_command_elevated(command: &str) -> Result<()> {
    let exe = HSTRING::from(std::env::current_exe()?.as_path());
    let parameters = HSTRING::from(format!("service {command}"));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        // The thread may end right after the call, and the exit code is needed.
        fMask: SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: PCWSTR(parameters.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: `info` and the strings it points to outlive the calls, COM is
    // released only if it was initialised, and the process handle is closed by
    // its guard.
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let started = ShellExecuteExW(&mut info);
        if com.is_ok() {
            CoUninitialize();
        }
        started.context("could not start with administrator rights")?;
        let process = OwnedHandle(info.hProcess);
        WaitForSingleObject(process.0, INFINITE);
        let mut code = 0;
        GetExitCodeProcess(process.0, &mut code)?;
        if code != 0 {
            bail!(
                "exit code {code}, see service.log in {}",
                program_dir()?.display()
            );
        }
    }
    Ok(())
}

/// Whether the desktop app is running in any session.
pub fn agent_running() -> bool {
    // SAFETY: the handle is closed by its guard.
    unsafe {
        match OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, MUTEX) {
            Ok(handle) => {
                drop(OwnedHandle(handle));
                true
            }
            Err(e) => e.code() == ERROR_ACCESS_DENIED.to_hresult(),
        }
    }
}

/// Held for the lifetime of the desktop app. One instance runs per computer,
/// because two would act on the same schedule.
pub struct InstanceGuard {
    _mutex: OwnedHandle,
}

impl InstanceGuard {
    /// `None` means another instance runs; it has been asked to show itself.
    pub fn acquire() -> Result<Option<Self>> {
        // SAFETY: plain calls; `GetLastError` directly follows the creation.
        unsafe {
            let created = CreateMutexW(None, false, MUTEX);
            let exists = GetLastError() == ERROR_ALREADY_EXISTS;
            match created {
                Ok(handle) if !exists => Ok(Some(Self {
                    _mutex: OwnedHandle(handle),
                })),
                Ok(handle) => {
                    drop(OwnedHandle(handle));
                    request_show();
                    Ok(None)
                }
                Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => Ok(None),
                Err(e) => Err(e.into()),
            }
        }
    }

    /// Calls `callback` on a background thread whenever a second instance is
    /// launched in this session.
    pub fn on_show_request(&self, callback: impl Fn() + Send + 'static) -> Result<()> {
        // SAFETY: an auto-reset event that is owned by the thread below.
        let event = unsafe { CreateEventW(None, false, false, SHOW_EVENT) }?;
        let raw = event.0 as usize;
        std::thread::spawn(move || {
            let event = OwnedHandle(HANDLE(raw as *mut _));
            // SAFETY: the handle stays open until the thread ends.
            while unsafe { WaitForSingleObject(event.0, INFINITE) } == WAIT_OBJECT_0 {
                callback();
            }
        });
        Ok(())
    }
}

fn request_show() {
    // SAFETY: the handle is closed by its guard.
    unsafe {
        if let Ok(event) = OpenEventW(EVENT_MODIFY_STATE, false, SHOW_EVENT) {
            let event = OwnedHandle(event);
            _ = SetEvent(event.0);
        }
    }
}

pub fn hide_window(hwnd: isize) {
    let hwnd = HWND(hwnd as *mut _);
    // SAFETY: `hwnd` comes from a live window; `ShowWindowAsync` never blocks
    // or pumps messages on the calling thread.
    unsafe { _ = ShowWindowAsync(hwnd, SW_HIDE) };
}

/// Shows a hidden window. A minimized one is left to the activation that
/// follows: restoring it twice would also undo its maximized state.
pub fn show_window(hwnd: isize) {
    let hwnd = HWND(hwnd as *mut _);
    // SAFETY: `hwnd` comes from a live window; all calls are non-blocking and
    // do not pump messages on the calling thread.
    unsafe {
        if !IsIconic(hwnd).as_bool() && !IsWindowVisible(hwnd).as_bool() {
            _ = ShowWindowAsync(hwnd, SW_SHOW);
        }
    }
}

pub fn is_window_minimized_and_visible(hwnd: isize) -> bool {
    let hwnd = HWND(hwnd as *mut _);
    // SAFETY: `hwnd` comes from a live window; both calls only read style flags.
    unsafe { IsIconic(hwnd).as_bool() && IsWindowVisible(hwnd).as_bool() }
}

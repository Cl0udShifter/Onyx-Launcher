use std::path::Path;
use std::sync::{Arc, Mutex};

use onyx_core::cli::CliAction;
use sha2::{Digest, Sha256};

/// Shared pending CLI action state so cold-start or IPC actions are never missed before React mounts.
#[derive(Clone, Default)]
pub struct PendingCliAction(Arc<Mutex<Option<CliAction>>>);

impl PendingCliAction {
    pub fn new(initial: Option<CliAction>) -> Self {
        Self(Arc::new(Mutex::new(initial.filter(|a| !a.is_empty()))))
    }

    pub fn set(&self, action: CliAction) {
        if !action.is_empty()
            && let Ok(mut guard) = self.0.lock()
        {
            *guard = Some(action);
        }
    }

    pub fn take(&self) -> Option<CliAction> {
        self.0.lock().ok().and_then(|mut guard| guard.take())
    }
}

/// Computes a stable short hash from the canonicalized `dataDir` path (case-folded on Windows)
/// so separate portable installations (`--dir`) do not collide.
pub fn data_dir_instance_key(data_dir: &Path) -> String {
    let canonical = std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
    let normalized = canonical.to_string_lossy().to_ascii_lowercase();
    let digest = Sha256::digest(normalized.as_bytes());
    hex::encode(&digest[..12])
}

#[cfg(windows)]
pub struct SingleInstanceGuard {
    mutex_handle: windows_sys::Win32::Foundation::HANDLE,
    pipe_name: String,
}

#[cfg(windows)]
unsafe impl Send for SingleInstanceGuard {}
#[cfg(windows)]
unsafe impl Sync for SingleInstanceGuard {}

#[cfg(windows)]
impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.mutex_handle.is_null() {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.mutex_handle);
            }
        }
    }
}

#[cfg(not(windows))]
pub struct SingleInstanceGuard {
    pipe_name: String,
}

pub enum InstanceLockOutcome {
    /// This process is the primary owner of `dataDir`.
    Primary(SingleInstanceGuard),
    /// Another process already owns `dataDir`; the action (or focus request) was forwarded.
    ForwardedToExisting,
}

/// Attempts to acquire the per-`dataDir` single-instance lock.
/// If another Onyx process already holds it, forwards `action` via local Named Pipe IPC.
pub fn acquire_or_forward(data_dir: &Path, action: &CliAction) -> InstanceLockOutcome {
    let key = data_dir_instance_key(data_dir);
    let pipe_name = format!(r"\\.\pipe\OnyxLauncher_IPC_{key}");

    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError};
        use windows_sys::Win32::System::Threading::CreateMutexW;

        let mutex_name = format!(r"Local\OnyxLauncher_Mutex_{key}");
        let wide: Vec<u16> = OsStr::new(&mutex_name)
            .encode_wide()
            .chain(Some(0))
            .collect();
        let handle = unsafe { CreateMutexW(std::ptr::null(), 1, wide.as_ptr()) };
        if handle.is_null() {
            // If mutex creation unexpectedly fails, proceed as primary rather than crashing.
            return InstanceLockOutcome::Primary(SingleInstanceGuard {
                mutex_handle: std::ptr::null_mut(),
                pipe_name,
            });
        }
        let err = unsafe { GetLastError() };
        if err == ERROR_ALREADY_EXISTS {
            unsafe {
                CloseHandle(handle);
            }
            let _ = send_ipc_action(&pipe_name, action);
            return InstanceLockOutcome::ForwardedToExisting;
        }
        InstanceLockOutcome::Primary(SingleInstanceGuard {
            mutex_handle: handle,
            pipe_name,
        })
    }

    #[cfg(not(windows))]
    {
        let _ = action;
        InstanceLockOutcome::Primary(SingleInstanceGuard { pipe_name })
    }
}

impl SingleInstanceGuard {
    /// Spawns a background thread listening on the per-`dataDir` Named Pipe and invoking `on_action`
    /// whenever a secondary Onyx process connects.
    pub fn spawn_ipc_listener<F>(&self, on_action: F)
    where
        F: Fn(CliAction) + Send + Sync + 'static,
    {
        let pipe_name = self.pipe_name.clone();
        #[cfg(windows)]
        {
            std::thread::Builder::new()
                .name("onyx-single-instance-ipc".to_string())
                .spawn(move || {
                    run_windows_pipe_server(&pipe_name, on_action);
                })
                .ok();
        }
        #[cfg(not(windows))]
        {
            let _ = (pipe_name, on_action);
        }
    }
}

#[cfg(windows)]
fn send_ipc_action(pipe_name: &str, action: &CliAction) -> std::io::Result<()> {
    use std::io::Write;
    let payload = serde_json::to_vec(action).unwrap_or_else(|_| b"{}".to_vec());
    // Retry briefly in case the primary process is still binding the pipe during startup.
    for attempt in 0..5 {
        match std::fs::OpenOptions::new().write(true).open(pipe_name) {
            Ok(mut pipe) => {
                pipe.write_all(&payload)?;
                pipe.flush()?;
                return Ok(());
            }
            Err(_) if attempt < 4 => {
                std::thread::sleep(std::time::Duration::from_millis(120));
            }
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

#[cfg(windows)]
fn run_windows_pipe_server<F>(pipe_name: &str, on_action: F)
where
    F: Fn(CliAction) + Send + Sync + 'static,
{
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_PIPE_CONNECTED, GetLastError, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{PIPE_ACCESS_INBOUND, ReadFile};
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
        PIPE_TYPE_BYTE, PIPE_WAIT,
    };

    let wide: Vec<u16> = OsStr::new(pipe_name)
        .encode_wide()
        .chain(Some(0))
        .collect();

    loop {
        let pipe = unsafe {
            CreateNamedPipeW(
                wide.as_ptr(),
                PIPE_ACCESS_INBOUND,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                4,
                4096,
                4096,
                0,
                std::ptr::null(),
            )
        };
        if pipe == INVALID_HANDLE_VALUE {
            std::thread::sleep(std::time::Duration::from_millis(500));
            continue;
        }

        let connected = unsafe { ConnectNamedPipe(pipe, std::ptr::null_mut()) };
        if connected == 0 && unsafe { GetLastError() } != ERROR_PIPE_CONNECTED {
            unsafe {
                CloseHandle(pipe);
            }
            continue;
        }

        let mut buf = Vec::new();
        let mut chunk = [0u8; 1024];
        loop {
            let mut bytes_read: u32 = 0;
            let ok = unsafe {
                ReadFile(
                    pipe,
                    chunk.as_mut_ptr(),
                    chunk.len() as u32,
                    &mut bytes_read,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 || bytes_read == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..bytes_read as usize]);
            if buf.len() > 64 * 1024 {
                break;
            }
        }

        unsafe {
            DisconnectNamedPipe(pipe);
            CloseHandle(pipe);
        }

        let action = serde_json::from_slice::<CliAction>(&buf).unwrap_or_default();
        on_action(action);
    }
}

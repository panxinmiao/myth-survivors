//! GUI launches have no console. Preserve diagnostic pipes and log direct launches.
use std::{fs::File, os::windows::io::AsRawHandle, path::PathBuf};
use windows_sys::Win32::{
    Foundation::{HANDLE, INVALID_HANDLE_VALUE},
    System::Console::{
        AttachConsole, GetConsoleWindow, GetStdHandle, SetStdHandle, ATTACH_PARENT_PROCESS,
        STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
    },
    UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK},
};

pub(super) struct Startup {
    diagnostic: bool,
    log: Option<(File, PathBuf, HANDLE, HANDLE)>,
}

impl Startup {
    pub(super) fn prepare() -> Self {
        let diagnostic = std::env::args().any(|arg| {
            arg == "--help"
                || arg == "--capture"
                || arg == "--smoke-dir"
                || arg.starts_with("--verify-")
        });
        // Attach only to an existing parent terminal for CLI diagnostics;
        // never allocate a console for ordinary game launches.
        if diagnostic && unsafe { GetConsoleWindow() }.is_null() {
            unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
        }
        let mut startup = Self {
            diagnostic,
            log: None,
        };
        let stdout = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) };
        let stderr = unsafe { GetStdHandle(STD_ERROR_HANDLE) };
        let valid = |handle: HANDLE| !handle.is_null() && handle != INVALID_HANDLE_VALUE;
        if !diagnostic && !valid(stdout) && !valid(stderr) {
            let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../runs");
            let open = || -> std::io::Result<(File, PathBuf)> {
                std::fs::create_dir_all(&directory)?;
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos();
                let path = directory.join(format!("game-{stamp}-{}.log", std::process::id()));
                let file = File::options().create_new(true).append(true).open(&path)?;
                Ok((file, path))
            };
            if let Ok((file, path)) = open() {
                let handle = file.as_raw_handle();
                if unsafe { SetStdHandle(STD_OUTPUT_HANDLE, handle) } != 0
                    && unsafe { SetStdHandle(STD_ERROR_HANDLE, handle) } != 0
                {
                    startup.log = Some((file, path, stdout, stderr));
                } else {
                    unsafe {
                        SetStdHandle(STD_OUTPUT_HANDLE, stdout);
                        SetStdHandle(STD_ERROR_HANDLE, stderr);
                    }
                }
            }
        }
        println!(
            "windows_startup={}",
            serde_json::json!({"subsystem":"windows-gui", "console_attached":!unsafe {GetConsoleWindow()}.is_null(),
                "diagnostic":diagnostic,"log":startup.log.as_ref().map(|(_,path,_,_)|path)})
        );
        startup
    }

    pub(super) fn report_error(&self, error: &str) {
        if self.diagnostic {
            return;
        }
        let mut message = format!("{}\n\n{error}", survivors_i18n::text("startup.failed"));
        if let Some((_, path, _, _)) = &self.log {
            if let Ok(location) = survivors_i18n::format(
                "startup.log_location",
                &[("path", path.display().to_string())],
            ) {
                message.push_str(&format!("\n\n{location}"));
            }
        }
        let message: Vec<_> = message.encode_utf16().chain(Some(0)).collect();
        let title: Vec<_> = survivors_i18n::text("game.title")
            .encode_utf16()
            .chain(Some(0))
            .collect();
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                message.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONERROR,
            )
        };
    }
}

impl Drop for Startup {
    fn drop(&mut self) {
        if let Some((_, _, stdout, stderr)) = &self.log {
            unsafe {
                SetStdHandle(STD_OUTPUT_HANDLE, *stdout);
                SetStdHandle(STD_ERROR_HANDLE, *stderr);
            }
        }
    }
}

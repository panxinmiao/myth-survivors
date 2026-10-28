#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(target_os = "windows")]
mod windows_startup;

fn main() -> std::process::ExitCode {
    #[cfg(target_os = "windows")]
    let startup = windows_startup::Startup::prepare();
    match survivors_client::run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            #[cfg(target_os = "windows")]
            startup.report_error(&error.to_string());
            std::process::ExitCode::FAILURE
        }
    }
}

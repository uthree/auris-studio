use std::process::Command;

#[cfg(target_os = "android")]
use std::path::PathBuf;

#[cfg(target_os = "android")]
static PACKAGED_WORKER: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Selects the APK's installed executable for isolated instrument and plugin work.
#[cfg(target_os = "android")]
pub fn configure_probe_worker(executable: PathBuf) {
    let _ = PACKAGED_WORKER.set(executable);
}

pub(crate) fn command() -> std::io::Result<Command> {
    #[cfg(not(target_os = "android"))]
    let executable = std::env::current_exe()?;
    #[cfg(target_os = "android")]
    let executable = PACKAGED_WORKER.get().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "APK probe executable is unavailable",
        )
    })?;
    let command = Command::new(executable.as_os_str());
    #[cfg(any(target_os = "android", windows))]
    let mut command = command;
    #[cfg(target_os = "android")]
    if let Some(directory) = executable.parent() {
        command.env("LD_LIBRARY_PATH", directory);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    Ok(command)
}

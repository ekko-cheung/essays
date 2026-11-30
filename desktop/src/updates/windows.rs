use super::*;
use std::{env, fs, io, os::windows::process::CommandExt, process::Command};

pub const SUFFIX: &str = "windows-x64-setup.exe";

pub fn installation() -> Option<PathBuf> {
    let executable = env::current_exe().ok()?;
    let directory = executable.parent()?;
    let installed = executable.file_name()?.eq_ignore_ascii_case("essays.exe")
        && fs::read_dir(directory).ok()?.flatten().any(|entry| {
            let file = entry.file_name();
            let name = file.to_string_lossy();
            name.strip_prefix("unins")
                .and_then(|name| name.strip_suffix(".exe"))
                .is_some_and(|number| {
                    number.len() == 3 && number.bytes().all(|b| b.is_ascii_digit())
                })
                && entry.path().with_extension("dat").is_file()
        });
    installed.then(|| directory.to_owned())
}

pub fn prepare(
    directory: tempfile::TempDir,
    installer: PathBuf,
    installation: PathBuf,
    _: &Version,
) -> Result<PreparedUpdate, String> {
    Ok(PreparedUpdate {
        directory,
        installation,
        installer,
    })
}

pub fn launch(update: &PreparedUpdate) -> io::Result<()> {
    let system_root = env::var_os("SystemRoot").ok_or(io::ErrorKind::NotFound)?;
    let powershell =
        PathBuf::from(system_root).join("System32/WindowsPowerShell/v1.0/powershell.exe");
    Command::new(powershell)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            include_str!("install-windows.ps1"),
        ])
        .env("ESSAYS_UPDATE_PARENT", std::process::id().to_string())
        .env("ESSAYS_UPDATE_INSTALLER", &update.installer)
        .env("ESSAYS_UPDATE_INSTALLATION", &update.installation)
        .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
        .spawn()?;
    Ok(())
}

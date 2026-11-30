use super::*;
use std::{env, fs, io, process::Command};

#[cfg(target_arch = "aarch64")]
pub const SUFFIX: &str = "macos-arm64.dmg";
#[cfg(target_arch = "x86_64")]
pub const SUFFIX: &str = "macos-x64.dmg";

pub fn installation() -> Option<PathBuf> {
    let executable = env::current_exe().ok()?.canonicalize().ok()?;
    let bundle = executable.ancestors().nth(3)?;
    (bundle.extension()?.eq_ignore_ascii_case("app")
        && executable == bundle.join("Contents/MacOS/essays"))
    .then(|| bundle.to_owned())
}

pub fn prepare(
    directory: tempfile::TempDir,
    installer: PathBuf,
    installation: PathBuf,
    version: &Version,
) -> Result<PreparedUpdate, String> {
    let parent = installation.parent().ok_or("Invalid Essays bundle path.")?;
    let staging = tempfile::Builder::new()
        .prefix(".essays-update-")
        .tempdir_in(parent)
        .map_err(|error| format!("Couldn’t stage the update beside Essays. {error}"))?;
    let mount = directory.path().join("mount");
    fs::create_dir(&mount).map_err(|error| error.to_string())?;
    run(Command::new("/usr/bin/hdiutil")
        .args(["attach", "-nobrowse", "-readonly", "-mountpoint"])
        .arg(&mount)
        .arg(installer))?;
    let bundle = staging.path().join("Essays.app");
    let copy = run(Command::new("/usr/bin/ditto")
        .arg(mount.join("Essays.app"))
        .arg(&bundle));
    let detach = run(Command::new("/usr/bin/hdiutil").arg("detach").arg(&mount)).or_else(|_| {
        run(Command::new("/usr/bin/hdiutil")
            .args(["detach", "-force"])
            .arg(&mount))
    });
    if detach.is_err() {
        let _ = directory.keep();
    }
    detach?;
    copy?;

    run(Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(&bundle))?;
    let plist = bundle.join("Contents/Info.plist");
    let id = plist_value(&plist, "CFBundleIdentifier")?;
    let bundle_version = plist_value(&plist, "CFBundleShortVersionString")?;
    if id != "com.essays.app" || bundle_version != version.to_string() {
        return Err("The app bundle does not match the update.".into());
    }
    Ok(PreparedUpdate {
        directory: staging,
        installation,
        installer: bundle,
    })
}

fn run(command: &mut Command) -> Result<String, String> {
    let output = command.output().map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn plist_value(path: &Path, key: &str) -> Result<String, String> {
    run(Command::new("/usr/bin/plutil")
        .args(["-extract", key, "raw", "-o", "-"])
        .arg(path))
}

pub fn launch(update: &PreparedUpdate) -> io::Result<()> {
    Command::new("/bin/sh")
        .args(["-c", include_str!("install-macos.sh"), "essays-update"])
        .arg(std::process::id().to_string())
        .arg(&update.installation)
        .arg(&update.installer)
        .arg(update.directory.path())
        .spawn()?;
    Ok(())
}

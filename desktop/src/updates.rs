use semver::Version;
use serde::Deserialize;
use std::{
    fs::File,
    io::Write,
    path::{Path, PathBuf},
    time::Duration,
};

const RELEASES_URL: &str = "https://github.com/ekko-cheung/essays/releases";

#[derive(Clone)]
pub(crate) struct Update {
    version: Version,
    package: Option<Package>,
}

#[derive(Clone)]
struct Package {
    name: String,
    url: String,
    size: u64,
    digest: String,
    installation: PathBuf,
}

impl Package {
    fn verifies(&self, size: u64, digest: ring::digest::Digest) -> bool {
        let digest: String = digest
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        size == self.size && digest == self.digest
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
    digest: Option<String>,
}

impl Update {
    pub fn version(&self) -> &Version {
        &self.version
    }

    pub fn release_url(&self) -> String {
        format!("{RELEASES_URL}/tag/v{}", self.version)
    }

    pub fn can_install(&self) -> bool {
        self.package.is_some()
    }

    pub async fn prepare(self) -> Result<PreparedUpdate, String> {
        let package = self.package.ok_or("No compatible update installer.")?;
        let directory = tempfile::Builder::new()
            .prefix("essays-update-")
            .tempdir()
            .map_err(|error| error.to_string())?;
        let installer = directory.path().join(&package.name);
        download(&package, &installer).await?;
        tokio::task::spawn_blocking(move || {
            platform::prepare(directory, installer, package.installation, &self.version)
        })
        .await
        .map_err(|error| error.to_string())?
    }
}

pub(crate) struct PreparedUpdate {
    directory: tempfile::TempDir,
    installation: PathBuf,
    installer: PathBuf,
}

impl PreparedUpdate {
    pub fn launch(self) -> Result<(), String> {
        platform::launch(&self).map_err(|error| error.to_string())?;
        let _ = self.directory.keep();
        Ok(())
    }
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .https_only(true)
        .user_agent(concat!("Essays/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|error| error.to_string())
}

pub async fn check() -> Result<Option<Update>, String> {
    let release = client()?
        .get("https://api.github.com/repos/ekko-cheung/essays/releases/latest")
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|error| error.to_string())?
        .json::<Release>()
        .await
        .map_err(|error| error.to_string())?;
    Ok(newer_version(&release)?.map(|version| {
        let package = platform::installation()
            .and_then(|installation| find_package(&release, platform::SUFFIX, installation));
        Update { version, package }
    }))
}

fn newer_version(release: &Release) -> Result<Option<Version>, String> {
    if release.draft || release.prerelease {
        return Ok(None);
    }
    let tag = release
        .tag_name
        .strip_prefix('v')
        .ok_or("Invalid release tag.")?;
    let version = Version::parse(tag).map_err(|error| error.to_string())?;
    let installed = Version::parse(env!("CARGO_PKG_VERSION")).expect("valid Cargo version");
    Ok((version.pre.is_empty() && version.cmp_precedence(&installed).is_gt()).then_some(version))
}

fn find_package(release: &Release, suffix: &str, installation: PathBuf) -> Option<Package> {
    let version = release.tag_name.strip_prefix('v')?;
    let name = format!("Essays-{version}-{suffix}");
    let url = format!("{RELEASES_URL}/download/{}/{name}", release.tag_name);
    let asset = release
        .assets
        .iter()
        .find(|asset| asset.name == name && asset.browser_download_url == url && asset.size > 0)?;
    let digest = asset.digest.as_deref()?.strip_prefix("sha256:")?;
    if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    Some(Package {
        name,
        url,
        size: asset.size,
        digest: digest.to_ascii_lowercase(),
        installation,
    })
}

async fn download(package: &Package, path: &Path) -> Result<(), String> {
    let mut response = client()?
        .get(&package.url)
        .timeout(Duration::from_secs(600))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|error| error.to_string())?;
    let mut file = File::create(path).map_err(|error| error.to_string())?;
    let mut hash = ring::digest::Context::new(&ring::digest::SHA256);
    let mut size = 0;
    while let Some(chunk) = response.chunk().await.map_err(|error| error.to_string())? {
        size += chunk.len() as u64;
        if size > package.size {
            return Err("The installer is larger than expected.".into());
        }
        hash.update(&chunk);
        file.write_all(&chunk).map_err(|error| error.to_string())?;
    }
    if !package.verifies(size, hash.finish()) {
        return Err("The installer failed verification.".into());
    }
    file.sync_all().map_err(|error| error.to_string())
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[path = "updates/windows.rs"]
mod platform;

#[cfg(target_os = "macos")]
#[path = "updates/macos.rs"]
mod platform;

#[cfg(not(any(all(windows, target_arch = "x86_64"), target_os = "macos")))]
mod platform {
    use super::*;

    pub const SUFFIX: &str = "";

    pub fn installation() -> Option<PathBuf> {
        None
    }

    pub fn prepare(
        _: tempfile::TempDir,
        _: PathBuf,
        _: PathBuf,
        _: &Version,
    ) -> Result<PreparedUpdate, String> {
        Err("Automatic installation is unavailable on this platform.".into())
    }

    pub fn launch(update: &PreparedUpdate) -> std::io::Result<()> {
        let _ = (&update.installation, &update.installer);
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_newer_stable_releases() {
        let release = |tag: &str, draft, prerelease| {
            newer_version(&Release {
                tag_name: tag.into(),
                draft,
                prerelease,
                assets: vec![],
            })
        };
        assert!(release("v0.4.3", false, false).unwrap().is_none());
        assert!(
            release(concat!("v", env!("CARGO_PKG_VERSION")), false, false)
                .unwrap()
                .is_none()
        );
        assert!(release("v999.0.0", false, false).unwrap().is_some());
        assert!(release("v999.0.0", true, false).unwrap().is_none());
        assert!(release("v999.0.0-beta.1", false, true).unwrap().is_none());
        assert!(release("invalid", false, false).is_err());
    }

    #[test]
    fn selects_only_the_verified_package_for_the_installed_platform() {
        let release: Release = serde_json::from_value(serde_json::json!({
            "tag_name": "v999.0.0",
            "draft": false,
            "prerelease": false,
            "assets": [{
                "name": "Essays-999.0.0-windows-x64-setup.exe",
                "browser_download_url": format!("{RELEASES_URL}/download/v999.0.0/Essays-999.0.0-windows-x64-setup.exe"),
                "size": 100,
                "digest": format!("sha256:{}", "AB".repeat(32))
            }]
        })).unwrap();
        let suffix = "windows-x64-setup.exe";
        let installation = PathBuf::from("Essays");
        let package = find_package(&release, suffix, installation.clone()).unwrap();
        assert_eq!(package.digest, "ab".repeat(32));
        assert_eq!(package.installation, installation);
        assert!(find_package(&release, "macos-arm64.dmg", installation.clone()).is_none());

        let mut release = release;
        release.assets[0].browser_download_url = "https://example.com/installer.exe".into();
        assert!(find_package(&release, suffix, installation.clone()).is_none());
        release.assets[0].browser_download_url = package.url;
        release.assets[0].digest = None;
        assert!(find_package(&release, suffix, installation).is_none());
    }

    #[test]
    fn rejects_truncated_or_modified_installer_downloads() {
        let package = Package {
            name: String::new(),
            url: String::new(),
            size: 3,
            digest: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into(),
            installation: PathBuf::new(),
        };
        let digest = |bytes: &[u8]| ring::digest::digest(&ring::digest::SHA256, bytes);
        assert!(package.verifies(3, digest(b"abc")));
        assert!(!package.verifies(2, digest(b"abc")));
        assert!(!package.verifies(3, digest(b"abd")));
    }
}

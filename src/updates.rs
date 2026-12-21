//! Velopack downloads and fallback GitHub release lookup. Call on a background executor.

use std::time::Duration;

use anyhow::{Context as _, bail};
use semver::Version;
use serde::Deserialize;

#[cfg(target_os = "windows")]
mod explorer;

pub const WEBSITE: &str = "https://github.com/ambyte/flexypad";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const RELEASES_API: &str = "https://api.github.com/repos/ambyte/flexypad/releases/latest";

pub fn initialize() {
    // The SDK reads UTF-8 arguments. FlexyPad also accepts native non-UTF-8 file paths;
    // those cannot be installer hook invocations and must bypass the SDK's argument parser.
    if std::env::args_os().any(|arg| arg.to_str().is_none()) {
        return;
    }
    let app = velopack::VelopackApp::build().set_auto_apply_on_startup(false);
    #[cfg(unix)]
    let app = {
        let Some(locator) = unix_locator() else {
            return;
        };
        app.set_locator(locator)
    };
    #[cfg(target_os = "windows")]
    let app = app
        .on_after_install_fast_callback(|_| explorer::register())
        .on_after_update_fast_callback(|_| explorer::register())
        .on_before_uninstall_fast_callback(|_| explorer::unregister());
    let mut app = app;
    app.run();
}

#[derive(Debug, Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Update {
    pub version: String,
    pub url: String,
}

pub enum AvailableUpdate {
    Browser(Update),
    Ready(velopack::UpdateManager, velopack::VelopackAsset),
}

pub fn prepare() -> anyhow::Result<Option<AvailableUpdate>> {
    let source = velopack::sources::GithubSource::new(WEBSITE, None, false);
    #[cfg(unix)]
    let Some(locator) = unix_locator() else {
        return Ok(check()?.map(AvailableUpdate::Browser));
    };
    #[cfg(unix)]
    let locator = Some(locator);
    #[cfg(windows)]
    let locator = None;
    let Ok(manager) = velopack::UpdateManager::new(source, None, locator) else {
        return Ok(check()?.map(AvailableUpdate::Browser));
    };
    if let Some(asset) = manager.get_update_pending_restart()
        && supported_asset(&asset)
    {
        return Ok(Some(AvailableUpdate::Ready(manager, asset)));
    }
    if let velopack::UpdateCheck::UpdateAvailable(update) = manager.check_for_updates()? {
        if !supported_asset(&update.TargetFullRelease) {
            bail!("Unexpected Velopack update package");
        }
        manager.download_updates(&update, None)?;
        let asset = update.TargetFullRelease.clone();
        return Ok(Some(AvailableUpdate::Ready(manager, asset)));
    }
    Ok(None)
}

fn channel() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => "windows-x64",
        ("windows", "aarch64") => "windows-arm64",
        ("macos", "x86_64") => "macos-x64",
        ("macos", "aarch64") => "macos-arm64",
        ("linux", "x86_64") => "linux-x86_64",
        _ => "unsupported",
    }
}

fn supported_asset(asset: &velopack::VelopackAsset) -> bool {
    let Ok(version) = Version::parse(&asset.Version) else {
        return false;
    };
    asset.PackageId == "FlexyPad"
        && asset.Type.eq_ignore_ascii_case("Full")
        && channel() != "unsupported"
        && version.pre.is_empty()
        && version > Version::parse(CURRENT_VERSION).expect("valid package version")
        && asset.FileName == format!("FlexyPad-{version}-{}-full.nupkg", channel())
}

#[cfg(unix)]
fn unix_locator() -> Option<velopack::locator::VelopackLocatorConfig> {
    use velopack::locator::{LocationContext, VelopackLocatorConfig, auto_locate_app_manifest};

    let locator = auto_locate_app_manifest(LocationContext::FromCurrentExe).ok()?;
    // The default Linux package directory is shared under /var/tmp. Keep update
    // packages in the user's cache, separately for each architecture on macOS too.
    let packages = dirs::cache_dir()?
        .join("FlexyPad")
        .join("updates")
        .join(channel());
    #[cfg(target_os = "linux")]
    let root = locator.get_appimage_path();
    #[cfg(target_os = "macos")]
    let root = locator.get_root_dir();
    #[cfg(target_os = "linux")]
    let manifest = locator.get_current_bin_dir().join("sq.version");
    #[cfg(target_os = "macos")]
    let manifest = root.join("Contents/Resources/sq.version");
    Some(VelopackLocatorConfig {
        RootAppDir: root,
        UpdateExePath: locator.get_update_path(),
        PackagesDir: packages,
        ManifestPath: manifest,
        CurrentBinaryDir: locator.get_current_bin_dir(),
        IsPortable: true,
    })
}

pub fn check() -> anyhow::Result<Option<Update>> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .http_status_as_error(false)
        .user_agent(concat!("FlexyPad/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let mut response = agent
        .get(RELEASES_API)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .call()?;
    // A repository without published releases is not a failed update check.
    if response.status().as_u16() == 404 {
        return Ok(None);
    }
    if !response.status().is_success() {
        bail!("GitHub HTTP {}", response.status());
    }
    let body = response
        .body_mut()
        .with_config()
        .limit(1024 * 1024)
        .read_to_vec()?;
    available_update(&body, CURRENT_VERSION)
}

fn available_update(body: &[u8], current: &str) -> anyhow::Result<Option<Update>> {
    let release: Release =
        serde_json::from_slice(body).context("Invalid GitHub release response")?;
    if release.draft || release.prerelease {
        return Ok(None);
    }
    let Some(tag) = release.tag_name.strip_prefix('v') else {
        return Ok(None);
    };
    let Ok(version) = Version::parse(tag) else {
        return Ok(None);
    };
    let current = Version::parse(current)?;
    if !version.pre.is_empty() || version.cmp_precedence(&current).is_le() {
        return Ok(None);
    }
    // Construct the destination ourselves: never open an arbitrary URL from the response.
    Ok(Some(Update {
        version: version.to_string(),
        url: format!("{WEBSITE}/releases/tag/{}", release.tag_name),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_new_stable_full_packages_for_this_channel_can_be_installed() {
        let version = Version::parse(CURRENT_VERSION).unwrap();
        let newer = Version::new(version.major + 1, 0, 0).to_string();
        let mut asset: velopack::VelopackAsset = serde_json::from_value(serde_json::json!({
            "PackageId": "FlexyPad", "Version": newer,
            "Type": "Full", "FileName": format!("FlexyPad-{newer}-{}-full.nupkg", channel()),
            "SHA1": "", "SHA256": "", "Size": 1,
            "NotesMarkdown": "", "NotesHtml": ""
        }))
        .unwrap();
        assert!(supported_asset(&asset));
        let valid = asset.FileName.clone();
        asset.FileName = format!("FlexyPad-{newer}-other-architecture-full.nupkg");
        assert!(!supported_asset(&asset));
        asset.FileName = format!("../{valid}");
        assert!(!supported_asset(&asset));
        asset.Version = CURRENT_VERSION.to_string();
        asset.FileName = format!("FlexyPad-{CURRENT_VERSION}-{}-full.nupkg", channel());
        assert!(!supported_asset(&asset));
        asset.Version = format!("{newer}-beta.1");
        asset.FileName = format!("FlexyPad-{}-{}-full.nupkg", asset.Version, channel());
        assert!(!supported_asset(&asset));
    }

    fn release(tag: &str, draft: bool, prerelease: bool) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({
            "tag_name": tag, "draft": draft, "prerelease": prerelease,
            "html_url": "https://untrusted.example/"
        }))
        .unwrap()
    }

    #[test]
    fn compares_versions_numerically_and_constructs_trusted_url() {
        let update = available_update(&release("v0.10.0", false, false), "0.9.9")
            .unwrap()
            .unwrap();
        assert_eq!(update.version, "0.10.0");
        assert_eq!(
            update.url,
            "https://github.com/ambyte/flexypad/releases/tag/v0.10.0"
        );
    }

    #[test]
    fn ignores_equal_older_invalid_and_unstable_releases() {
        for tag in [
            "v0.1.0",
            "v0.0.9",
            "v0.1.0+build",
            "0.2.0",
            "vnext",
            "v0.2.0-rc.1",
        ] {
            assert_eq!(
                available_update(&release(tag, false, false), "0.1.0").unwrap(),
                None
            );
        }
        for (draft, prerelease) in [(true, false), (false, true)] {
            assert_eq!(
                available_update(&release("v1.0.0", draft, prerelease), "0.1.0").unwrap(),
                None
            );
        }
    }

    #[test]
    fn rejects_malformed_response() {
        for body in [b"not json".as_slice(), b"{}", b"[]"] {
            assert!(available_update(body, "0.1.0").is_err());
        }
    }
}

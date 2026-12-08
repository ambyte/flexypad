//! Bounded, blocking GitHub release lookup. Call only on a background executor.

use std::time::Duration;

use anyhow::{Context as _, bail};
use semver::Version;
use serde::Deserialize;

pub const WEBSITE: &str = "https://github.com/ambyte/flexypad";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const RELEASES_API: &str = "https://api.github.com/repos/ambyte/flexypad/releases/latest";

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

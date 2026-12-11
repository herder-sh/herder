//! The newest herder release, which Hub's update names: `herder update` installs the same one.
//! Asked of herder's GitHub Releases once a day; until it answers, or offline, Hub names the
//! newest herder among your machines.

use std::time::Duration;

const LATEST_URL: &str = "https://github.com/herder-sh/herder/releases/latest";

/// The newest release's version: `releases/latest` redirects to `releases/tag/v<version>`.
/// `None` when it cannot be asked.
pub fn latest() -> Option<String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .into();
    let response = agent.get(LATEST_URL).call().ok()?;
    let location = response.headers().get("location")?.to_str().ok()?;
    version_from_tag_url(location)
}

fn version_from_tag_url(url: &str) -> Option<String> {
    let (_, tag) = url.rsplit_once("/tag/")?;
    let version = tag.strip_prefix('v').unwrap_or(tag);
    let numeric = !version.is_empty() && version.chars().all(|c| c.is_ascii_digit() || c == '.');
    numeric.then(|| version.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_version_comes_from_the_tag_url() {
        assert_eq!(
            version_from_tag_url("https://github.com/herder-sh/herder/releases/tag/v0.29.1"),
            Some("0.29.1".to_owned())
        );
        // With no release published, GitHub redirects to the release list instead.
        assert_eq!(
            version_from_tag_url("https://github.com/herder-sh/herder/releases"),
            None
        );
    }
}

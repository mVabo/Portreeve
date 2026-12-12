//! Looking for a newer release of Portreeve.

use anyhow::{Context as _, Result, bail};

const LATEST: &str = "https://api.github.com/repos/mVabo/Portreeve/releases/latest";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// Without the leading `v`.
    pub version: String,
    /// The page with its notes and downloads.
    pub url: String,
}

fn numbers(version: &str) -> Vec<u64> {
    version
        .trim()
        .trim_start_matches('v')
        .split(['.', '-', '+'])
        .map_while(|part| part.parse().ok())
        .collect()
}

/// Whether `latest` is a later version than `current`.
pub fn newer(current: &str, latest: &str) -> bool {
    let (mut a, mut b) = (numbers(current), numbers(latest));
    let len = a.len().max(b.len());
    a.resize(len, 0);
    b.resize(len, 0);
    !b.is_empty() && b > a
}

fn parse(json: &str) -> Result<Release> {
    let value: serde_json::Value = serde_json::from_str(json).context("reading the answer")?;
    let field = |key: &str| value.get(key).and_then(|v| v.as_str()).map(str::to_string);
    let (Some(tag), Some(url)) = (field("tag_name"), field("html_url")) else {
        bail!("the answer names no release");
    };
    Ok(Release {
        version: tag.trim_start_matches('v').to_string(),
        url,
    })
}

/// Asks GitHub for the latest release. Nothing about this machine is sent.
/// Uses the system's `curl`, which macOS, Windows and nearly every Linux have.
pub async fn latest() -> Result<Release> {
    let mut command = tokio::process::Command::new("curl");
    command
        .args(["-fsSL", "--max-time", "15", "-A", "portreeve"])
        .args(["-H", "Accept: application/vnd.github+json", LATEST])
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    // Without this a console window flashes up on Windows.
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    let out = command.output().await.context("running curl")?;
    if !out.status.success() {
        bail!(
            "GitHub could not be reached: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    parse(&String::from_utf8_lossy(&out.stdout))
}

/// The newer release, if there is one.
pub async fn check() -> Result<Option<Release>> {
    let release = latest().await?;
    Ok(newer(CURRENT, &release.version).then_some(release))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(newer("0.2.0", "0.3.0"));
        assert!(newer("0.2.0", "v0.2.1"));
        assert!(newer("0.9.0", "0.10.0"));
        assert!(newer("0.2", "0.2.1"));
        assert!(!newer("0.3.0", "0.3.0"));
        assert!(!newer("0.3.0", "0.2.9"));
        assert!(!newer("1.0.0", "nonsense"));
    }

    #[test]
    fn reads_a_release() {
        let json = r#"{"tag_name":"v0.3.0","html_url":"https://example.test/v0.3.0","body":"…"}"#;
        assert_eq!(
            parse(json).unwrap(),
            Release {
                version: "0.3.0".into(),
                url: "https://example.test/v0.3.0".into()
            }
        );
        assert!(parse("{}").is_err());
    }
}

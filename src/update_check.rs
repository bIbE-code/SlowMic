//! On-demand (and opt-in startup) check for a newer GitHub release.
//!
//! Automatic startup checks are disabled by default; users can trigger a manual
//! check from the desktop Settings UI (or opt in via configuration). Transport,
//! DNS/TLS, and timeout errors never panic or disrupt audio streaming.
//!
//! No HTTP-client crate is pulled in: it reuses the crate's existing TLS stack
//! (`rustls` + the process-default `ring` provider + `tokio-rustls`) and the OS
//! trust store (`rustls-native-certs`) to validate GitHub's public certificate.
//! Rather than the REST API + JSON, it hits the `releases/latest` endpoint, which
//! redirects to `…/releases/tag/<tag>` (or `…/releases` when no releases exist);
//! only the `Location` header is read, so there is no response body or JSON to parse.

use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

/// GitHub `owner/repo` this build checks against. The casing must match the
/// canonical repository name exactly: GitHub 301-redirects a wrong-case path to
/// the canonical one, and `fetch_latest_tag` follows only a single redirect, so a
/// mismatch would capture the case-fix redirect instead of the release tag.
const REPO: &str = "bIbE-code/QuicMic";

/// Overall budget for the whole check, so a slow or black-holed network can never
/// keep the background task alive indefinitely.
const TIMEOUT: Duration = Duration::from_secs(5);

/// Result of a manual update check exposed to host UIs (e.g. Tauri desktop Settings).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum UpdateCheckOutcome {
    UpToDate {
        current_version: String,
        latest_version: Option<String>,
        releases_url: String,
    },
    UpdateAvailable {
        current_version: String,
        latest_version: String,
        releases_url: String,
    },
    Failed {
        current_version: String,
        releases_url: String,
        error: String,
    },
}

/// Public URL of the releases page, shown to the user (terminal + web UI + desktop UI).
pub fn releases_url() -> String {
    format!("https://github.com/{REPO}/releases")
}

/// Perform a bounded GitHub release check and classify the result for display.
pub async fn check_for_update() -> UpdateCheckOutcome {
    let current_version = env!("CARGO_PKG_VERSION").to_string();
    let url = releases_url();

    match tokio::time::timeout(TIMEOUT, fetch_latest_tag()).await {
        Ok(Ok(maybe_tag)) => classify_release_tag(&current_version, maybe_tag, url),
        Ok(Err(err)) => UpdateCheckOutcome::Failed {
            current_version,
            releases_url: url,
            error: err.to_string(),
        },
        Err(_) => UpdateCheckOutcome::Failed {
            current_version,
            releases_url: url,
            error: "request timed out".to_string(),
        },
    }
}

/// Return `Some(tag)` only if GitHub's latest release is strictly newer than the
/// running binary. `None` on equal/older, or on any error (always silent).
pub async fn latest_if_newer() -> Option<String> {
    match check_for_update().await {
        UpdateCheckOutcome::UpdateAvailable { latest_version, .. } => Some(latest_version),
        _ => None,
    }
}

/// Compare the fetched release tag (if any) against `current_version`.
fn classify_release_tag(
    current_version: &str,
    latest_tag: Option<String>,
    releases_url: String,
) -> UpdateCheckOutcome {
    let Some(tag) = latest_tag else {
        return UpdateCheckOutcome::UpToDate {
            current_version: current_version.to_string(),
            latest_version: None,
            releases_url,
        };
    };

    let Some(latest) = parse_version(&tag) else {
        return UpdateCheckOutcome::Failed {
            current_version: current_version.to_string(),
            releases_url,
            error: format!("unrecognized release tag: {tag}"),
        };
    };
    let Some(current) = parse_version(current_version) else {
        return UpdateCheckOutcome::Failed {
            current_version: current_version.to_string(),
            releases_url,
            error: format!("unrecognized current version: {current_version}"),
        };
    };

    if latest > current {
        UpdateCheckOutcome::UpdateAvailable {
            current_version: current_version.to_string(),
            latest_version: tag,
            releases_url,
        }
    } else {
        UpdateCheckOutcome::UpToDate {
            current_version: current_version.to_string(),
            latest_version: Some(tag),
            releases_url,
        }
    }
}

/// Extract a release tag from a GitHub redirect `Location` header.
///
/// Returns `Ok(None)` when GitHub redirects to `.../releases` (meaning the
/// repository exists but has no published releases yet).
fn parse_release_tag_from_location(location: &str) -> anyhow::Result<Option<String>> {
    let clean = location
        .trim()
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .trim_end_matches('/');

    if let Some((_, tag)) = clean.rsplit_once("/releases/tag/") {
        let tag = tag.trim();
        if tag.is_empty() {
            anyhow::bail!("empty tag in Location header: {location}");
        }
        return Ok(Some(tag.to_string()));
    }

    if clean.ends_with("/releases") {
        return Ok(None);
    }

    anyhow::bail!("unexpected redirect Location: {location}")
}

/// Parse `v1.2.3` / `1.2.3` (ignoring any `-pre` / `+build` suffix) into a
/// comparable tuple. Returns `None` for anything that isn't three numeric parts.
fn parse_version(s: &str) -> Option<(u64, u64, u64)> {
    let core = s.trim().trim_start_matches('v');
    let core = core.split(['-', '+']).next().unwrap_or(core);
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    Some((major, minor, patch))
}

/// Fetch the latest release tag by reading the `Location` header of the
/// `releases/latest` redirect. No response body is parsed.
async fn fetch_latest_tag() -> anyhow::Result<Option<String>> {
    // Ensure the ring crypto provider is installed even when invoked on-demand
    // while Core (and thus `tls::generate_identity`) is stopped.
    let _ = rustls::crypto::ring::default_provider().install_default();

    // Client TLS using the OS trust store — GitHub serves a publicly-trusted cert,
    // unlike our own self-signed LAN cert.
    let mut roots = rustls::RootCertStore::empty();
    for cert in rustls_native_certs::load_native_certs().certs {
        let _ = roots.add(cert);
    }
    if roots.is_empty() {
        anyhow::bail!("no OS root certificates available");
    }
    let config = rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let connector = TlsConnector::from(Arc::new(config));

    let tcp = TcpStream::connect("github.com:443").await?;
    let domain = rustls::pki_types::ServerName::try_from("github.com")?;
    let mut tls = connector.connect(domain, tcp).await?;

    let request = format!(
        "GET /{REPO}/releases/latest HTTP/1.1\r\n\
         Host: github.com\r\n\
         User-Agent: quicmic\r\n\
         Accept: */*\r\n\
         Connection: close\r\n\r\n"
    );
    tls.write_all(request.as_bytes()).await?;

    // Read only up to the end of the header block; the Location header carries the
    // resolved tag and we never need the body.
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    loop {
        let n = match tls.read(&mut chunk).await {
            Ok(0) => break,
            Ok(n) => n,
            // A peer that closes without a TLS close_notify surfaces as UnexpectedEof;
            // treat it as a clean end since we already have what we need.
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.into()),
        };
        buf.extend_from_slice(&chunk[..n]);
        if find_subslice(&buf, b"\r\n\r\n").is_some() || buf.len() > 16 * 1024 {
            break;
        }
    }

    let text = String::from_utf8_lossy(&buf);
    let location = text
        .lines()
        .take_while(|line| !line.is_empty()) // headers only — stop at the blank line
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.trim()
                .eq_ignore_ascii_case("location")
                .then(|| value.trim())
        })
        .ok_or_else(|| anyhow::anyhow!("no Location header (repo missing or unreachable)"))?;

    parse_release_tag_from_location(location)
}

/// Index of the first occurrence of `needle` within `haystack`.
fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::{
        classify_release_tag, parse_release_tag_from_location, parse_version, releases_url,
        UpdateCheckOutcome,
    };

    #[test]
    fn releases_url_points_to_fork_repository() {
        assert_eq!(
            releases_url(),
            "https://github.com/bIbE-code/QuicMic/releases"
        );
    }

    #[test]
    fn parses_and_orders_versions() {
        assert_eq!(parse_version("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_version("0.10.0"), Some((0, 10, 0)));
        // Pre-release / build metadata is ignored.
        assert_eq!(parse_version("v0.2.0-rc1"), Some((0, 2, 0)));
        // Malformed inputs never parse (so they can't trigger a false update).
        assert_eq!(parse_version("garbage"), None);
        assert_eq!(parse_version("v1.2"), None);

        // Ordering used by `latest_if_newer` and `check_for_update`.
        assert!(parse_version("v0.2.0") > parse_version("v0.1.9"));
        assert!(parse_version("v1.0.0") > parse_version("v0.9.9"));
        assert!(parse_version("v0.1.0") == parse_version("0.1.0"));
    }

    #[test]
    fn parses_release_location_header_variants() {
        assert_eq!(
            parse_release_tag_from_location(
                "https://github.com/bIbE-code/QuicMic/releases/tag/v0.3.0"
            )
            .unwrap(),
            Some("v0.3.0".to_string())
        );
        assert_eq!(
            parse_release_tag_from_location(
                "https://github.com/bIbE-code/QuicMic/releases/tag/v0.3.0/?utm=1"
            )
            .unwrap(),
            Some("v0.3.0".to_string())
        );
        // Repository exists with zero published releases yet.
        assert_eq!(
            parse_release_tag_from_location("https://github.com/bIbE-code/QuicMic/releases")
                .unwrap(),
            None
        );
        assert!(parse_release_tag_from_location("https://github.com/bIbE-code/quicmic").is_err());
        assert!(parse_release_tag_from_location(
            "https://github.com/bIbE-code/QuicMic/releases/tag/"
        )
        .is_err());
    }

    #[test]
    fn classifies_release_tag_outcomes() {
        let url = releases_url();
        assert_eq!(
            classify_release_tag("0.2.5", Some("v0.3.0".to_string()), url.clone()),
            UpdateCheckOutcome::UpdateAvailable {
                current_version: "0.2.5".to_string(),
                latest_version: "v0.3.0".to_string(),
                releases_url: url.clone(),
            }
        );
        assert_eq!(
            classify_release_tag("0.2.5", Some("v0.2.5".to_string()), url.clone()),
            UpdateCheckOutcome::UpToDate {
                current_version: "0.2.5".to_string(),
                latest_version: Some("v0.2.5".to_string()),
                releases_url: url.clone(),
            }
        );
        assert_eq!(
            classify_release_tag("0.2.5", Some("v0.2.4".to_string()), url.clone()),
            UpdateCheckOutcome::UpToDate {
                current_version: "0.2.5".to_string(),
                latest_version: Some("v0.2.4".to_string()),
                releases_url: url.clone(),
            }
        );
        assert_eq!(
            classify_release_tag("0.2.5", None, url.clone()),
            UpdateCheckOutcome::UpToDate {
                current_version: "0.2.5".to_string(),
                latest_version: None,
                releases_url: url.clone(),
            }
        );
        assert!(matches!(
            classify_release_tag("0.2.5", Some("releases".to_string()), url),
            UpdateCheckOutcome::Failed { .. }
        ));
    }
}

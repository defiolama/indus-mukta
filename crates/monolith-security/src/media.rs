//! Controlled downloads for remote media references.
//!
//! Remote `ImageUrl`/`AudioUrl` values are untrusted input.  Callers must use
//! this module instead of handing an arbitrary URL to a provider or media
//! decoder.  The downloader resolves the hostname before the request, rejects
//! local/private address space, disables redirects, enforces a byte limit and
//! requires an allowed media content type.

use reqwest::header::CONTENT_TYPE;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;
use thiserror::Error;

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Error)]
pub enum ControlledDownloadError {
    #[error("invalid media URL: {0}")]
    InvalidUrl(String),
    #[error("media URL host could not be resolved")]
    Resolve,
    #[error("media URL resolves to a private or local address")]
    PrivateAddress,
    #[error("media URL request failed: {0}")]
    Request(String),
    #[error("media URL redirects are not allowed")]
    Redirect,
    #[error("media URL returned HTTP {0}")]
    Http(u16),
    #[error("media content type is missing or not allowed: {0}")]
    UnsupportedContentType(String),
    #[error("media exceeds the {0} byte limit")]
    TooLarge(usize),
}

#[derive(Debug, Clone)]
pub struct ControlledDownloadPolicy {
    pub max_bytes: usize,
    pub allowed_mime_prefixes: Vec<String>,
    pub timeout: Duration,
}

impl ControlledDownloadPolicy {
    pub fn image() -> Self {
        Self {
            max_bytes: 25 * 1024 * 1024,
            allowed_mime_prefixes: vec!["image/".to_string()],
            timeout: DEFAULT_TIMEOUT,
        }
    }

    pub fn audio() -> Self {
        Self {
            max_bytes: 100 * 1024 * 1024,
            allowed_mime_prefixes: vec!["audio/".to_string()],
            timeout: DEFAULT_TIMEOUT,
        }
    }

    pub fn video() -> Self {
        Self {
            max_bytes: 250 * 1024 * 1024,
            allowed_mime_prefixes: vec!["video/".to_string()],
            timeout: DEFAULT_TIMEOUT,
        }
    }

    fn accepts(&self, mime: &str) -> bool {
        self.allowed_mime_prefixes
            .iter()
            .any(|prefix| mime.starts_with(&prefix.to_ascii_lowercase()))
    }
}

#[derive(Debug, Clone)]
pub struct ControlledMedia {
    pub bytes: Vec<u8>,
    pub mime_type: String,
    pub source_url: String,
}

pub async fn download_media(
    raw_url: &str,
    policy: &ControlledDownloadPolicy,
) -> Result<ControlledMedia, ControlledDownloadError> {
    let parsed = reqwest::Url::parse(raw_url)
        .map_err(|error| ControlledDownloadError::InvalidUrl(error.to_string()))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(ControlledDownloadError::InvalidUrl(
            "scheme must be http or https".to_string(),
        ));
    }
    if parsed.username() != "" || parsed.password().is_some() {
        return Err(ControlledDownloadError::InvalidUrl(
            "credentials in media URLs are not allowed".to_string(),
        ));
    }
    let host = parsed
        .host_str()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| ControlledDownloadError::InvalidUrl("host is required".to_string()))?
        .to_ascii_lowercase();
    let port = parsed
        .port_or_known_default()
        .ok_or_else(|| ControlledDownloadError::InvalidUrl("unsupported port".to_string()))?;

    let addresses: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), port))
        .await
        .map_err(|_| ControlledDownloadError::Resolve)?
        .collect();
    let public = addresses
        .iter()
        .copied()
        .find(|address| !is_forbidden_ip(address.ip()))
        .ok_or(ControlledDownloadError::PrivateAddress)?;

    // Pin the request to the address checked above.  Redirects are disabled,
    // so a successful validation cannot be bypassed by a second destination.
    let client = reqwest::Client::builder()
        .timeout(policy.timeout)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .resolve(&host, public)
        .build()
        .map_err(|error| ControlledDownloadError::Request(error.to_string()))?;
    let response = client
        .get(parsed.clone())
        .send()
        .await
        .map_err(|error| ControlledDownloadError::Request(error.to_string()))?;
    if response.status().is_redirection() {
        return Err(ControlledDownloadError::Redirect);
    }
    if !response.status().is_success() {
        return Err(ControlledDownloadError::Http(response.status().as_u16()));
    }
    if response
        .content_length()
        .is_some_and(|length| length > policy.max_bytes as u64)
    {
        return Err(ControlledDownloadError::TooLarge(policy.max_bytes));
    }
    let mime_type = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| policy.accepts(value))
        .ok_or_else(|| {
            ControlledDownloadError::UnsupportedContentType(
                response
                    .headers()
                    .get(CONTENT_TYPE)
                    .and_then(|value| value.to_str().ok())
                    .unwrap_or("missing")
                    .to_string(),
            )
        })?;

    let mut bytes = Vec::new();
    let mut response = response;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| ControlledDownloadError::Request(error.to_string()))?
    {
        if bytes.len().saturating_add(chunk.len()) > policy.max_bytes {
            return Err(ControlledDownloadError::TooLarge(policy.max_bytes));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(ControlledMedia {
        bytes,
        mime_type,
        source_url: raw_url.to_string(),
    })
}

pub fn is_forbidden_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_unspecified()
                || ip.is_broadcast()
                || ip.is_documentation()
                || ip == Ipv4Addr::new(169, 254, 169, 254)
                || (ip.octets()[0] == 100 && (64..=127).contains(&ip.octets()[1]))
        }
        IpAddr::V6(ip) => {
            ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_unique_local()
                || ip.is_unicast_link_local()
                || ip.is_multicast()
                || ip == Ipv6Addr::from(0x20010db8000000000000000000000001_u128)
                || ip
                    .to_ipv4_mapped()
                    .is_some_and(|mapped| is_forbidden_ip(IpAddr::V4(mapped)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn rejects_private_and_metadata_addresses() {
        assert!(is_forbidden_ip(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1))));
        assert!(is_forbidden_ip(IpAddr::V4(Ipv4Addr::new(
            169, 254, 169, 254
        ))));
        assert!(!is_forbidden_ip(IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8))));
    }

    #[tokio::test]
    async fn rejects_non_http_and_embedded_credentials_before_network() {
        let policy = ControlledDownloadPolicy::image();
        assert!(matches!(
            download_media("file:///tmp/a.png", &policy).await,
            Err(ControlledDownloadError::InvalidUrl(_))
        ));
        assert!(matches!(
            download_media("https://user:pass@example.com/a.png", &policy).await,
            Err(ControlledDownloadError::InvalidUrl(_))
        ));
    }
}

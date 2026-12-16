//! Lightweight HTTP client for GPUI remote image fetching (e.g. README badges).

use std::future::Future;
use std::io::Read;
use std::net::{IpAddr, ToSocketAddrs};
use std::pin::Pin;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use gpui_kit::http_client::{
    AsyncBody, HttpClient, Method, Request, Response, StatusCode, Url, http::HeaderValue,
};

const MAX_REMOTE_IMAGE_BYTES: usize = 10 * 1024 * 1024;
const MAX_CONCURRENT_FETCHES: usize = 8;
const MAX_REDIRECT_HOPS: usize = 3;

static IN_FLIGHT_FETCHES: AtomicUsize = AtomicUsize::new(0);

struct FetchPermit;

impl FetchPermit {
    fn try_acquire() -> Option<Self> {
        let mut current = IN_FLIGHT_FETCHES.load(Ordering::Acquire);
        loop {
            if current >= MAX_CONCURRENT_FETCHES {
                return None;
            }
            match IN_FLIGHT_FETCHES.compare_exchange_weak(
                current,
                current + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return Some(Self),
                Err(actual) => current = actual,
            }
        }
    }
}

impl Drop for FetchPermit {
    fn drop(&mut self) {
        IN_FLIGHT_FETCHES.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Returns `true` if `ip` is loopback, private (RFC 1918 / ULA), link-local (including cloud metadata),
/// unspecified, multicast, or broadcast.
#[must_use]
pub fn is_blocked_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || (v4.octets()[0] == 100 && (v4.octets()[1] & 0b1100_0000) == 64) // CGNAT 100.64.0.0/10
        }
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_blocked_ip(IpAddr::V4(mapped));
            }
            let seg0 = v6.segments()[0];
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (seg0 & 0xfe00) == 0xfc00 // fc00::/7 ULA
                || (seg0 & 0xffc0) == 0xfe80 // fe80::/10 link-local
        }
    }
}

/// Validates that `uri` is an `http://` or `https://` URL whose host resolves exclusively
/// to public (non-loopback, non-private, non-link-local) IP addresses.
pub fn validate_remote_http_url(uri: &str) -> anyhow::Result<()> {
    let parsed = Url::parse(uri).map_err(|err| anyhow::anyhow!("invalid URL `{uri}`: {err}"))?;
    let scheme = parsed.scheme();
    if scheme != "http" && scheme != "https" {
        anyhow::bail!("unsupported URL scheme `{scheme}`");
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        anyhow::bail!("URLs with embedded credentials are not allowed");
    }
    let host = parsed
        .host_str()
        .filter(|h| !h.is_empty())
        .ok_or_else(|| anyhow::anyhow!("missing host in URL"))?;
    let host_lower = host.to_ascii_lowercase();
    if host_lower == "localhost" || host_lower.ends_with(".localhost") {
        anyhow::bail!("blocked loopback host `{host}`");
    }

    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
        if is_blocked_ip(ip) {
            anyhow::bail!("blocked non-public IP `{ip}`");
        }
        return Ok(());
    }

    let port = parsed.port_or_known_default().unwrap_or(443);
    let addrs = (host, port)
        .to_socket_addrs()
        .map_err(|err| anyhow::anyhow!("DNS resolution failed for `{host}`: {err}"))?;
    let mut resolved_any = false;
    for addr in addrs {
        resolved_any = true;
        if is_blocked_ip(addr.ip()) {
            anyhow::bail!(
                "blocked non-public resolved IP `{}` for `{host}`",
                addr.ip()
            );
        }
    }
    if !resolved_any {
        anyhow::bail!("DNS resolution returned no addresses for `{host}`");
    }
    Ok(())
}

/// Minimal `HttpClient` backed by `curl` on a background thread.
///
/// Used by GPUI's `img(...)` element to fetch remote images/badges in
/// Markdown previews without adding extra TLS/HTTP crate dependencies.
pub struct QuarkHttpClient {
    user_agent: HeaderValue,
}

impl QuarkHttpClient {
    #[must_use]
    pub fn new() -> Self {
        Self {
            user_agent: HeaderValue::from_static("Quark-IDE"),
        }
    }
}

impl Default for QuarkHttpClient {
    fn default() -> Self {
        Self::new()
    }
}

struct ThreadFetchState {
    result: Option<anyhow::Result<Response<AsyncBody>>>,
    waker: Option<Waker>,
}

struct ThreadFetchFuture {
    state: Arc<Mutex<ThreadFetchState>>,
}

impl Future for ThreadFetchFuture {
    type Output = anyhow::Result<Response<AsyncBody>>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(res) = guard.result.take() {
            Poll::Ready(res)
        } else {
            guard.waker = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}

impl HttpClient for QuarkHttpClient {
    fn user_agent(&self) -> Option<&HeaderValue> {
        Some(&self.user_agent)
    }

    fn proxy(&self) -> Option<&Url> {
        None
    }

    fn send(
        &self,
        req: Request<AsyncBody>,
    ) -> Pin<Box<dyn Future<Output = anyhow::Result<Response<AsyncBody>>> + Send + 'static>> {
        if req.method() != Method::GET {
            let method = req.method().clone();
            return Box::pin(async move {
                anyhow::bail!("QuarkHttpClient only supports GET requests (got {method})")
            });
        }

        let uri = req.uri().to_string();
        if !uri.starts_with("http://") && !uri.starts_with("https://") {
            return Box::pin(async move {
                anyhow::bail!("QuarkHttpClient only supports http/https URIs (got {uri})")
            });
        }

        let Some(permit) = FetchPermit::try_acquire() else {
            return Box::pin(
                async move { anyhow::bail!("too many concurrent remote image fetches") },
            );
        };

        let state = Arc::new(Mutex::new(ThreadFetchState {
            result: None,
            waker: None,
        }));
        let state_bg = Arc::clone(&state);

        std::thread::spawn(move || {
            let _permit = permit;
            let res = fetch_via_curl(&uri);
            let mut guard = state_bg
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.result = Some(res);
            if let Some(waker) = guard.waker.take() {
                waker.wake();
            }
        });

        Box::pin(ThreadFetchFuture { state })
    }
}

fn fetch_via_curl(initial_uri: &str) -> anyhow::Result<Response<AsyncBody>> {
    let mut current_uri = initial_uri.to_owned();

    for hop in 0..=MAX_REDIRECT_HOPS {
        validate_remote_http_url(&current_uri)?;

        let mut child = Command::new("curl")
            .args([
                "-sS",
                "-i",
                "--proto",
                "=http,https",
                "--proto-redir",
                "=http,https",
                "--max-redirs",
                "0",
                "--globoff",
                "--max-time",
                "10",
                "--max-filesize",
                &MAX_REMOTE_IMAGE_BYTES.to_string(),
                "--user-agent",
                "Quark-IDE",
                "--",
                &current_uri,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;

        let mut raw = Vec::new();
        if let Some(stdout) = child.stdout.take() {
            stdout
                .take((MAX_REMOTE_IMAGE_BYTES + 64 * 1024 + 1) as u64)
                .read_to_end(&mut raw)?;
        }
        let mut stderr_buf = Vec::new();
        if let Some(stderr) = child.stderr.take() {
            stderr.take(64 * 1024).read_to_end(&mut stderr_buf)?;
        }

        if raw.len() > MAX_REMOTE_IMAGE_BYTES + 64 * 1024 {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!(
                "remote image exceeded {} byte limit",
                MAX_REMOTE_IMAGE_BYTES
            );
        }

        let status = child.wait()?;
        if !status.success() {
            let stderr = String::from_utf8_lossy(&stderr_buf);
            anyhow::bail!("curl failed for {current_uri}: {stderr}");
        }

        let Some((header_bytes, body_bytes)) = split_http_headers_and_body(&raw) else {
            anyhow::bail!("malformed HTTP response for {current_uri}");
        };
        if body_bytes.len() > MAX_REMOTE_IMAGE_BYTES {
            anyhow::bail!(
                "remote image exceeded {} byte limit",
                MAX_REMOTE_IMAGE_BYTES
            );
        }

        let header_text = String::from_utf8_lossy(header_bytes);
        let status_code = parse_http_status_code(&header_text).unwrap_or(0);
        if matches!(status_code, 301 | 302 | 303 | 307 | 308) {
            if hop == MAX_REDIRECT_HOPS {
                anyhow::bail!("too many redirects for {initial_uri}");
            }
            let location = parse_location_header(&header_text)
                .ok_or_else(|| anyhow::anyhow!("redirect missing Location header"))?;
            let base = Url::parse(&current_uri)?;
            let next_url = base.join(&location)?;
            current_uri = next_url.to_string();
            continue;
        }
        if !(200..300).contains(&status_code) {
            anyhow::bail!("HTTP {status_code} for {current_uri}");
        }

        let content_type = detect_content_type(body_bytes);
        let response = Response::builder()
            .status(StatusCode::OK)
            .header("content-type", content_type)
            .body(AsyncBody::from_bytes(body_bytes.to_vec().into()))?;
        return Ok(response);
    }

    anyhow::bail!("too many redirects for {initial_uri}")
}

fn split_http_headers_and_body(raw: &[u8]) -> Option<(&[u8], &[u8])> {
    if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
        return Some((&raw[..pos], &raw[pos + 4..]));
    }
    if let Some(pos) = raw.windows(2).position(|w| w == b"\n\n") {
        return Some((&raw[..pos], &raw[pos + 2..]));
    }
    None
}

fn parse_http_status_code(headers: &str) -> Option<u16> {
    let first_line = headers.lines().next()?;
    first_line.split_whitespace().nth(1)?.parse::<u16>().ok()
}

fn parse_location_header(headers: &str) -> Option<String> {
    for line in headers.lines().skip(1) {
        if let Some((name, value)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("location")
        {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}

/// Detects common image MIME types from response bytes.
#[must_use]
pub fn detect_content_type(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return "image/png";
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return "image/jpeg";
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return "image/gif";
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return "image/webp";
    }

    let prefix_len = bytes.len().min(512);
    let prefix = String::from_utf8_lossy(&bytes[..prefix_len]);
    let trimmed = prefix.trim_start();
    if trimmed.starts_with("<svg") || trimmed.starts_with("<?xml") {
        return "image/svg+xml";
    }

    "application/octet-stream"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_image_content_types() {
        assert_eq!(
            detect_content_type(b"<svg xmlns=\"...\"></svg>"),
            "image/svg+xml"
        );
        assert_eq!(
            detect_content_type(b"  <?xml version=\"1.0\"?><svg/>"),
            "image/svg+xml"
        );
        assert_eq!(detect_content_type(b"\x89PNG\r\n\x1a\nrest"), "image/png");
        assert_eq!(detect_content_type(&[0xFF, 0xD8, 0xFF, 0xE0]), "image/jpeg");
        assert_eq!(detect_content_type(b"GIF89a..."), "image/gif");
        assert_eq!(
            detect_content_type(b"RIFF\x00\x00\x00\x00WEBP"),
            "image/webp"
        );
        assert_eq!(
            detect_content_type(b"hello world"),
            "application/octet-stream"
        );
    }

    #[test]
    fn blocks_ssrf_private_loopback_metadata_and_non_http_urls() {
        assert!(validate_remote_http_url("http://127.0.0.1:8080/img.png").is_err());
        assert!(validate_remote_http_url("http://[::1]/img.png").is_err());
        assert!(validate_remote_http_url("http://localhost/img.png").is_err());
        assert!(validate_remote_http_url("http://169.254.169.254/latest/meta-data/").is_err());
        assert!(validate_remote_http_url("http://10.0.0.1/internal.png").is_err());
        assert!(validate_remote_http_url("http://192.168.1.1/router.png").is_err());
        assert!(validate_remote_http_url("file:///etc/passwd").is_err());
        assert!(validate_remote_http_url("gopher://127.0.0.1:6379/_INFO").is_err());
        assert!(validate_remote_http_url("https://user:pass@1.1.1.1/img.png").is_err());
        assert!(validate_remote_http_url("https://1.1.1.1/img.png").is_ok());
    }
}

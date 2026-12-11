//! Lightweight HTTP client for GPUI remote image fetching (e.g. README badges).

use std::future::Future;
use std::pin::Pin;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use gpui_kit::http_client::{
    AsyncBody, HttpClient, Method, Request, Response, StatusCode, Url, http::HeaderValue,
};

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

        let state = Arc::new(Mutex::new(ThreadFetchState {
            result: None,
            waker: None,
        }));
        let state_bg = Arc::clone(&state);

        std::thread::spawn(move || {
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

fn fetch_via_curl(uri: &str) -> anyhow::Result<Response<AsyncBody>> {
    let output = Command::new("curl")
        .args([
            "-sS",
            "-L",
            "--fail",
            "--max-time",
            "10",
            "--user-agent",
            "Quark-IDE",
            uri,
        ])
        .output()?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!("curl failed for {uri}: {stderr}");
    }

    let content_type = detect_content_type(&output.stdout);
    let response = Response::builder()
        .status(StatusCode::OK)
        .header("content-type", content_type)
        .body(AsyncBody::from_bytes(output.stdout.into()))?;
    Ok(response)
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
}

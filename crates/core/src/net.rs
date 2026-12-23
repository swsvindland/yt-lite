//! HTTP client.
//!
//! GPUI has its own executors and is not tokio-based. Rather than run a tokio
//! runtime on a side thread for reqwest, we use `ureq` (blocking, small, rustls)
//! and run calls on smol's blocking thread pool via `smol::unblock`, which returns
//! a plain future that GPUI tasks can `.await`. No extra runtime, and threads
//! only exist while requests are in flight.

use std::sync::{Arc, RwLock};
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use serde::de::DeserializeOwned;
use ureq::Agent;

use crate::shorts::{self, Verdict};

const USER_AGENT: &str = concat!("yt-lite/", env!("CARGO_PKG_VERSION"));
/// Browser-like UA for youtube.com pages (RSS, Shorts probe).
const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0 Safari/537.36";
/// Pre-accepts the EU consent interstitial so youtube.com doesn't redirect to
/// consent.youtube.com (same cookie yt-dlp uses).
const CONSENT_COOKIE: &str = "SOCS=CAI";
/// How long an unused connection is kept. Reusing one saves two or three round trips
/// (DNS, TCP, TLS) before a video or a search starts, which is most of the wait on a
/// phone. Apple apps say when the network changed ([`Http::network_changed`]), so there
/// a connection can wait for the next tap; elsewhere one that died silently could be
/// picked up, so it's ureq's default.
const MAX_IDLE: Duration = Duration::from_secs(if cfg!(target_vendor = "apple") {
    60
} else {
    15
});

#[derive(Clone)]
pub struct Http {
    /// Shared by every clone, replaced when the network changes.
    agent: Arc<RwLock<Agent>>,
    /// Media downloads (`get_range`): no overall deadline, since a 10 MiB
    /// range can take minutes on a slow connection.
    media: Agent,
}

impl Default for Http {
    fn default() -> Self {
        Self::new()
    }
}

impl Http {
    pub fn new() -> Self {
        let media: Agent = Agent::config_builder()
            .user_agent(USER_AGENT)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_recv_body(Some(Duration::from_secs(300)))
            .build()
            .into();
        Self {
            agent: Arc::new(RwLock::new(Self::new_agent())),
            media,
        }
    }

    fn new_agent() -> Agent {
        Agent::config_builder()
            .user_agent(USER_AGENT)
            .timeout_global(Some(Duration::from_secs(20)))
            .http_status_as_error(false)
            // A refresh runs up to 10 requests to youtube.com at once (related
            // videos, RSS, Shorts probes): keep their connections rather than
            // paying for a new TLS handshake each time (the default keeps 3).
            .max_idle_connections_per_host(10)
            .max_idle_connections(20)
            .max_idle_age(MAX_IDLE)
            .build()
            .into()
    }

    fn agent(&self) -> Agent {
        self.agent.read().unwrap().clone()
    }

    /// The device moved to another network (Wi-Fi to cellular): the kept
    /// connections went with the old one, and a request on them could hang.
    pub fn network_changed(&self) {
        *self.agent.write().unwrap() = Self::new_agent();
    }

    /// Opens a connection to `origin` ("https://host") that the next request
    /// there can use. Blocking, two seconds at most; failing is fine.
    /// (`/generate_204` is what YouTube's own pages preconnect with.)
    pub fn preconnect(&self, origin: &str) {
        let url = format!("{origin}/generate_204");
        let answer = self
            .agent()
            .get(&url)
            .config()
            .timeout_global(Some(Duration::from_secs(2)))
            .build()
            .call();
        match answer {
            // Read to the end, so the connection goes back to be reused.
            Ok(mut resp) => drop(resp.body_mut().with_config().limit(1024).read_to_vec()),
            Err(e) => log::debug!("preconnect {origin}: {e}"),
        }
    }

    /// Opens bytes `start..=end` of a media URL (googlevideo serves bounded
    /// ranges at full speed, and throttles open-ended requests). The reader
    /// may end early if the connection drops.
    pub fn get_range(
        &self,
        url: &str,
        user_agent: &str,
        start: u64,
        end: u64,
    ) -> Result<impl std::io::Read + 'static> {
        let resp = self
            .media
            .get(url)
            .header("User-Agent", user_agent)
            .header("Range", &format!("bytes={start}-{end}"))
            .call()?;
        let status = resp.status().as_u16();
        // A whole file instead of a range is only usable from the start.
        if status != 206 && !(status == 200 && start == 0) {
            return Err(HttpStatus(status).into());
        }
        Ok(resp.into_body().into_reader())
    }

    /// GET a youtube.com page/feed as text.
    pub fn get_youtube_text(&self, url: &str) -> Result<String> {
        let mut resp = self
            .agent()
            .get(url)
            .header("User-Agent", BROWSER_UA)
            .header("Cookie", CONSENT_COOKIE)
            .call()?;
        let status = resp.status().as_u16();
        if status != 200 {
            bail!("GET {url}: HTTP {status}");
        }
        Ok(resp.body_mut().read_to_string()?)
    }

    /// GET a small text answer (at most 64 KiB) that must arrive within
    /// `timeout`, connecting included: for optional extras that must never
    /// hold up what they accompany (the agent's own deadline is 20 s).
    pub fn get_text_with_timeout(&self, url: &str, timeout: Duration) -> Result<String> {
        let mut resp = self
            .agent()
            .get(url)
            .config()
            .timeout_global(Some(timeout))
            .build()
            .call()?;
        let status = resp.status().as_u16();
        if status != 200 {
            bail!("GET {url}: HTTP {status}");
        }
        Ok(resp
            .body_mut()
            .with_config()
            .limit(64 * 1024)
            .read_to_string()?)
    }

    pub fn get_bytes(&self, url: &str) -> Result<Vec<u8>> {
        let mut resp = self.agent().get(url).call()?;
        let status = resp.status().as_u16();
        if status != 200 {
            bail!("GET {url}: HTTP {status}");
        }
        Ok(resp
            .body_mut()
            .with_config()
            .limit(2 * 1024 * 1024)
            .read_to_vec()?)
    }

    /// GET a Google API endpoint with a bearer token and decode JSON.
    pub fn get_json<T: DeserializeOwned>(&self, url: &str, access_token: &str) -> Result<T> {
        let mut resp = self
            .agent()
            .get(url)
            .header("Authorization", &format!("Bearer {access_token}"))
            .call()?;
        let status = resp.status().as_u16();
        if status != 200 {
            let body = resp.body_mut().read_to_string().unwrap_or_default();
            return Err(ApiError { status, body }.into());
        }
        Ok(resp.body_mut().read_json()?)
    }

    pub fn post_form<T: DeserializeOwned>(&self, url: &str, form: &[(&str, &str)]) -> Result<T> {
        let mut resp = self.agent().post(url).send_form(form.iter().copied())?;
        let status = resp.status().as_u16();
        if status != 200 {
            let body = resp.body_mut().read_to_string().unwrap_or_default();
            return Err(ApiError { status, body }.into());
        }
        Ok(resp.body_mut().read_json()?)
    }

    /// POST a JSON body with extra headers and decode a JSON response.
    pub fn post_json<T: DeserializeOwned>(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        body: &impl serde::Serialize,
    ) -> Result<T> {
        let mut req = self.agent().post(url);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let mut resp = req.send_json(body)?;
        let status = resp.status().as_u16();
        if status != 200 {
            let body = resp.body_mut().read_to_string().unwrap_or_default();
            return Err(ApiError { status, body }.into());
        }
        Ok(resp
            .body_mut()
            .with_config()
            .limit(16 * 1024 * 1024)
            .read_json()?)
    }

    /// Requests `youtube.com/shorts/<id>` without following redirects. A Short
    /// answers 200; anything else redirects to `/watch`. `Ok(None)` means the
    /// answer was inconclusive.
    pub fn probe_short(&self, video_id: &str) -> Result<Option<Verdict>> {
        let url = format!("https://www.youtube.com/shorts/{video_id}");
        let resp = self
            .agent()
            .head(&url)
            .header("User-Agent", BROWSER_UA)
            .header("Cookie", CONSENT_COOKIE)
            .config()
            .max_redirects(0)
            .max_redirects_will_error(false)
            .build()
            .call()?;
        let status = resp.status().as_u16();
        let location = resp.headers().get("location").and_then(|v| v.to_str().ok());
        let verdict = shorts::interpret_probe(status, location);
        if verdict.is_none() {
            log::warn!(
                "shorts probe {video_id}: inconclusive (HTTP {status}, location {location:?})"
            );
        }
        Ok(verdict)
    }
}

/// A media server answered with this status instead of the content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HttpStatus(pub u16);

impl std::fmt::Display for HttpStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HTTP {}", self.0)
    }
}

impl std::error::Error for HttpStatus {}

#[derive(Debug)]
pub struct ApiError {
    pub status: u16,
    pub body: String,
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Google errors are JSON: {"error": {"message": ...}} or {"error": "...", "error_description": ...}
        let msg = serde_json::from_str::<serde_json::Value>(&self.body)
            .ok()
            .and_then(|v| {
                let e = v.get("error")?;
                e.get("message")
                    .and_then(|m| m.as_str())
                    .or_else(|| v.get("error_description").and_then(|m| m.as_str()))
                    .or_else(|| e.as_str())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| self.body.chars().take(200).collect());
        write!(f, "HTTP {}: {msg}", self.status)
    }
}

impl std::error::Error for ApiError {}

impl ApiError {
    pub fn is_unauthorized(err: &anyhow::Error) -> bool {
        err.downcast_ref::<ApiError>()
            .is_some_and(|e| e.status == 401)
    }
}

/// Runs `f` over `items` with at most `concurrency` scoped threads.
pub fn parallel_map<T: Sync, R: Send>(
    items: &[T],
    concurrency: usize,
    f: impl Fn(&T) -> R + Sync,
) -> Vec<R> {
    let concurrency = concurrency.clamp(1, 32);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let results: std::sync::Mutex<Vec<Option<R>>> =
        std::sync::Mutex::new((0..items.len()).map(|_| None).collect());
    std::thread::scope(|s| {
        for _ in 0..concurrency.min(items.len()) {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(item) = items.get(i) else { break };
                    let r = f(item);
                    results.lock().unwrap()[i] = Some(r);
                }
            });
        }
    });
    results
        .into_inner()
        .unwrap()
        .into_iter()
        .map(|r| r.ok_or_else(|| anyhow!("worker panicked")).unwrap())
        .collect()
}

/// Whether a request got no answer: no connection, or one that dropped or
/// timed out. (An error page is an answer.)
pub fn is_unreachable(e: &anyhow::Error) -> bool {
    use ureq::Error::{ConnectionFailed, HostNotFound, Io, Timeout};
    e.chain().any(|cause| {
        matches!(
            cause.downcast_ref(),
            Some(Io(_) | Timeout(_) | HostNotFound | ConnectionFailed)
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parallel_map_preserves_order() {
        let items: Vec<u32> = (0..100).collect();
        let out = parallel_map(&items, 7, |x| x * 2);
        assert_eq!(out, items.iter().map(|x| x * 2).collect::<Vec<_>>());
    }

    #[test]
    fn tells_no_connection_from_an_answer() {
        // Nothing listens on port 1.
        let refused = Http::new()
            .get_bytes("http://127.0.0.1:1/")
            .unwrap_err()
            .context("loading the feed");
        assert!(is_unreachable(&refused), "{refused:#}");
        assert!(is_unreachable(&ureq::Error::HostNotFound.into()));
        assert!(!is_unreachable(&anyhow!("GET /feed: HTTP 404")));
        // A disk's io error isn't the network's.
        let disk = std::io::Error::from(std::io::ErrorKind::StorageFull);
        assert!(!is_unreachable(&disk.into()));
    }

    #[test]
    fn api_error_message_extraction() {
        let e = ApiError {
            status: 403,
            body: r#"{"error":{"code":403,"message":"quotaExceeded"}}"#.into(),
        };
        assert_eq!(e.to_string(), "HTTP 403: quotaExceeded");
        let e = ApiError {
            status: 400,
            body: r#"{"error":"invalid_grant","error_description":"Token has been expired or revoked."}"#.into(),
        };
        assert_eq!(
            e.to_string(),
            "HTTP 400: Token has been expired or revoked."
        );
    }

    #[test]
    fn slow_dislikes_time_out() {
        // A server that accepts the connection and never answers.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let _server = std::thread::spawn(move || {
            let held: Vec<_> = listener.incoming().take(2).collect();
            std::thread::sleep(Duration::from_secs(5));
            drop(held);
        });
        let started = std::time::Instant::now();
        let res = Http::new().get_text_with_timeout(
            &format!("http://{addr}/votes?videoId=x"),
            Duration::from_millis(300),
        );
        assert!(res.is_err());
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "{:?}",
            started.elapsed()
        );
    }
}

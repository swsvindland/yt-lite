//! Google OAuth for installed apps: loopback redirect + PKCE.
//!
//! The refresh token is stored in the OS credential store (Windows Credential
//! Manager / macOS Keychain / iOS Keychain; on Android a store the app
//! registers) via `keyring`; access tokens live only in memory.
//! The consent page opens in the user's default browser; the app never embeds
//! a web view.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow, bail};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::config::GoogleConfig;
use crate::net::{ApiError, Http};

const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const SCOPE: &str = "https://www.googleapis.com/auth/youtube.readonly";
/// Credential-store service name for the normal install.
pub const DEFAULT_KEYRING_SERVICE: &str = "yt-lite";
const KEYRING_USER: &str = "google-refresh-token";

#[derive(Debug)]
pub struct NotSignedIn;

impl std::fmt::Display for NotSignedIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("not signed in")
    }
}

impl std::error::Error for NotSignedIn {}

pub struct Auth {
    google: GoogleConfig,
    /// Credential-store service; separate installs (portable / test homes)
    /// use their own so they never read each other's tokens.
    keyring_service: String,
    http: Http,
    access: Mutex<Option<(String, Instant)>>,
    /// The refresh token, read from the credential store at most once per run.
    /// (On macOS every read of a Keychain item can prompt the user.)
    refresh: Mutex<Option<Option<String>>>,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    expires_in: u64,
    refresh_token: Option<String>,
}

impl Auth {
    pub fn new(google: GoogleConfig, http: Http, keyring_service: impl Into<String>) -> Self {
        Self {
            google,
            keyring_service: keyring_service.into(),
            http,
            access: Mutex::new(None),
            refresh: Mutex::new(None),
        }
    }

    fn entry(&self) -> Result<CredentialEntry> {
        open_entry(&self.keyring_service, KEYRING_USER).context("opening credential store")
    }

    /// `None` if the credential store can save tokens, otherwise why not.
    /// Writes and deletes a probe entry, so front-ends can warn before a
    /// sign-in that couldn't be saved.
    pub fn credential_store_problem(&self) -> Option<String> {
        let probe = || -> Result<()> {
            let entry = open_entry(&self.keyring_service, "store-probe")
                .context("opening credential store")?;
            entry
                .set_password("ok")
                .context("writing to credential store")?;
            match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(e) => Err(anyhow!(e).context("deleting from credential store")),
            }
        };
        probe().err().map(|e| format!("{e:#}"))
    }

    fn refresh_token(&self) -> Result<Option<String>> {
        let mut cached = self.refresh.lock().unwrap();
        if let Some(token) = cached.as_ref() {
            return Ok(token.clone());
        }
        let token = self.read_refresh_token()?;
        *cached = Some(token.clone());
        Ok(token)
    }

    fn read_refresh_token(&self) -> Result<Option<String>> {
        let entry = match open_entry(&self.keyring_service, KEYRING_USER) {
            Ok(entry) => entry,
            // No credential store could be set up at all (on Linux: no
            // Secret Service running), so nothing was ever saved: signed out.
            // A store that's there but can't be read now (a locked iPhone)
            // stays an error, so callers keep treating you as signed in.
            Err(keyring::Error::NoDefaultStore) => {
                log::warn!(
                    "no credential store, so not signed in: {}",
                    keyring::Error::NoDefaultStore
                );
                return Ok(None);
            }
            Err(e) => return Err(anyhow!(e).context("opening credential store")),
        };
        match entry.get_password() {
            Ok(t) => Ok(Some(t)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(anyhow!(e).context("reading credential store")),
        }
    }

    pub fn is_signed_in(&self) -> bool {
        matches!(self.refresh_token(), Ok(Some(_)))
    }

    pub fn sign_out(&self) -> Result<()> {
        *self.access.lock().unwrap() = None;
        *self.refresh.lock().unwrap() = Some(None);
        let entry = match open_entry(&self.keyring_service, KEYRING_USER) {
            Ok(entry) => entry,
            // Nothing can have been saved.
            Err(keyring::Error::NoDefaultStore) => return Ok(()),
            Err(e) => return Err(anyhow!(e).context("opening credential store")),
        };
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    /// Drops the cached access token (e.g. after a 401).
    pub fn invalidate(&self) {
        *self.access.lock().unwrap() = None;
    }

    /// Returns a valid access token, refreshing it if needed. Blocking.
    pub fn access_token(&self) -> Result<String> {
        if let Some((tok, expires)) = self.access.lock().unwrap().as_ref()
            && Instant::now() + Duration::from_secs(60) < *expires
        {
            return Ok(tok.clone());
        }
        let refresh = self.refresh_token()?.ok_or(NotSignedIn)?;
        let resp: TokenResponse = self
            .http
            .post_form(
                TOKEN_URL,
                &[
                    ("client_id", &self.google.client_id),
                    ("client_secret", &self.google.client_secret),
                    ("refresh_token", &refresh),
                    ("grant_type", "refresh_token"),
                ],
            )
            .map_err(|e| {
                // Force a new sign-in.
                if token_rejected(&e) {
                    let _ = self.sign_out();
                    anyhow!(NotSignedIn).context(format!("refresh token rejected: {e}"))
                } else {
                    e.context("refreshing access token")
                }
            })?;
        self.store_access(&resp);
        Ok(resp.access_token)
    }

    fn store_access(&self, resp: &TokenResponse) {
        *self.access.lock().unwrap() = Some((
            resp.access_token.clone(),
            Instant::now() + Duration::from_secs(resp.expires_in),
        ));
    }

    /// Starts an authorization-code + PKCE flow for `redirect_uri`. The
    /// front-end opens `request.url` in a browser (desktop: system browser;
    /// iOS: ASWebAuthenticationSession) and passes the returned `code` to
    /// [`Auth::complete_sign_in`].
    pub fn begin_sign_in(&self, redirect_uri: &str) -> Result<AuthRequest> {
        if self.google.client_id.trim().is_empty() {
            bail!("google.client_id is not set in config.toml");
        }
        let verifier = random_token(32)?;
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let state = random_token(16)?;
        let mut url = url::Url::parse(AUTH_URL)?;
        url.query_pairs_mut()
            .append_pair("client_id", self.google.client_id.trim())
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("response_type", "code")
            .append_pair("scope", SCOPE)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256")
            .append_pair("access_type", "offline")
            .append_pair("prompt", "consent")
            .append_pair("state", &state);
        Ok(AuthRequest {
            url: url.into(),
            state,
            verifier,
            redirect_uri: redirect_uri.to_string(),
        })
    }

    /// Exchanges the authorization code and stores the refresh token.
    pub fn complete_sign_in(&self, request: &AuthRequest, code: &str) -> Result<()> {
        let mut form = vec![
            ("client_id", self.google.client_id.trim()),
            ("code", code),
            ("code_verifier", request.verifier.as_str()),
            ("redirect_uri", request.redirect_uri.as_str()),
            ("grant_type", "authorization_code"),
        ];
        // iOS OAuth clients have no secret.
        if !self.google.client_secret.trim().is_empty() {
            form.push(("client_secret", self.google.client_secret.trim()));
        }
        let resp: TokenResponse = self
            .http
            .post_form(TOKEN_URL, &form)
            .context("exchanging authorization code")?;
        let refresh = resp
            .refresh_token
            .as_deref()
            .ok_or_else(|| anyhow!("Google did not return a refresh token"))?;
        let entry = self.entry()?;
        // An item saved by an older version keeps its own access rules
        // ([`KEYCHAIN_ACCESS`]) unless it's saved anew.
        #[cfg(any(target_os = "ios", target_os = "visionos"))]
        let _ = entry.delete_credential();
        entry
            .set_password(refresh)
            .context("saving refresh token to credential store")?;
        *self.refresh.lock().unwrap() = Some(Some(refresh.to_string()));
        self.store_access(&resp);
        log::info!("signed in");
        Ok(())
    }

    /// Starts a loopback sign-in: listens on a random 127.0.0.1 port that
    /// Google redirects to. Show [`LoopbackSignIn::url`] in a browser, then
    /// call [`Auth::finish_loopback_sign_in`] (blocking).
    pub fn start_loopback_sign_in(&self) -> Result<LoopbackSignIn> {
        let listener =
            std::net::TcpListener::bind("127.0.0.1:0").context("binding loopback port")?;
        let redirect_uri = format!("http://127.0.0.1:{}", listener.local_addr()?.port());
        let request = self.begin_sign_in(&redirect_uri)?;
        Ok(LoopbackSignIn {
            listener,
            request,
            cancelled: std::sync::atomic::AtomicBool::new(false),
            return_to: None,
        })
    }

    /// Waits (up to 5 minutes, or until cancelled) for the redirect, then
    /// exchanges the code and stores the refresh token.
    pub fn finish_loopback_sign_in(&self, pending: &LoopbackSignIn) -> Result<()> {
        let code = loopback::wait_for_code(
            &pending.listener,
            &pending.request.state,
            &pending.cancelled,
            pending.return_to.as_deref(),
        )?;
        self.complete_sign_in(&pending.request, &code)
    }

    /// Desktop sign-in: opens the system browser and waits (blocking).
    #[cfg(feature = "loopback-auth")]
    pub fn sign_in(&self) -> Result<()> {
        let pending = self.start_loopback_sign_in()?;
        log::info!("opening browser for Google sign-in");
        open::that_detached(pending.url()).context("opening browser")?;
        self.finish_loopback_sign_in(&pending)
    }
}

/// A loopback sign-in in progress.
pub struct LoopbackSignIn {
    listener: std::net::TcpListener,
    request: AuthRequest,
    cancelled: std::sync::atomic::AtomicBool,
    return_to: Option<String>,
}

impl LoopbackSignIn {
    /// After Google redirects back, send the browser on to `url` (e.g. an
    /// app link that brings the app back over the browser tab) instead of
    /// showing a "you can close this tab" page.
    pub fn returning_to(mut self, url: Option<String>) -> Self {
        self.return_to = url;
        self
    }

    /// The Google consent page to show.
    pub fn url(&self) -> &str {
        &self.request.url
    }

    /// Makes a pending `finish_loopback_sign_in` return an error.
    pub fn cancel(&self) {
        self.cancelled
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Desktop: keyring's all-in-one API picks the platform store (macOS
/// Keychain, Windows Credential Manager, Secret Service).
#[cfg(not(any(target_os = "ios", target_os = "visionos", target_os = "android")))]
type CredentialEntry = keyring::Entry;

#[cfg(not(any(target_os = "ios", target_os = "visionos", target_os = "android")))]
fn open_entry(service: &str, user: &str) -> keyring::Result<CredentialEntry> {
    keyring::Entry::new(service, user)
}

/// Android: the app registers keyring-core's default store at startup
/// (values encrypted with an Android Keystore key; see the FFI crate's
/// `set_secret_store`).
#[cfg(target_os = "android")]
type CredentialEntry = keyring_core::Entry;

#[cfg(target_os = "android")]
fn open_entry(service: &str, user: &str) -> keyring::Result<CredentialEntry> {
    keyring_core::Entry::new(service, user)
}

/// iOS and visionOS: keyring's all-in-one API has no store for them (on
/// visionOS it would pick Linux's D-Bus Secret Service), so register the
/// data-protection keychain store with keyring-core once and use it directly.
#[cfg(any(target_os = "ios", target_os = "visionos"))]
type CredentialEntry = keyring_core::Entry;

/// The token never leaves this device (not in a backup or a move to a new
/// phone: sign in again there), and can be read while it's locked, so CarPlay
/// is signed in when it launches the app.
#[cfg(any(target_os = "ios", target_os = "visionos"))]
const KEYCHAIN_ACCESS: &str = "after-first-unlock-this-device-only";

#[cfg(any(target_os = "ios", target_os = "visionos"))]
fn open_entry(service: &str, user: &str) -> keyring::Result<CredentialEntry> {
    static INIT: std::sync::OnceLock<keyring::Result<()>> = std::sync::OnceLock::new();
    let init = INIT.get_or_init(|| {
        let store = apple_native_keyring_store::protected::Store::new()?;
        keyring_core::set_default_store(store);
        Ok(())
    });
    if let Err(e) = init {
        return Err(keyring::Error::PlatformFailure(e.to_string().into()));
    }
    let access = std::collections::HashMap::from([("access-policy", KEYCHAIN_ACCESS)]);
    keyring_core::Entry::new_with_modifiers(service, user, &access)
}

/// Whether Google's answer means the refresh token will never work again:
/// revoked, expired (after 7 days while the OAuth app is in "Testing"), or
/// issued to another OAuth client than this build's. Goes by the error code;
/// the description that comes with it (all an [`ApiError`] displays) varies.
fn token_rejected(e: &anyhow::Error) -> bool {
    #[derive(Deserialize)]
    struct Answer {
        error: String,
    }
    e.downcast_ref::<ApiError>()
        .and_then(|e| serde_json::from_str::<Answer>(&e.body).ok())
        .is_some_and(|a| matches!(a.error.as_str(), "invalid_grant" | "unauthorized_client"))
}

/// An in-progress sign-in (PKCE verifier and CSRF state).
pub struct AuthRequest {
    pub url: String,
    pub state: String,
    verifier: String,
    redirect_uri: String,
}

fn random_token(bytes: usize) -> Result<String> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).map_err(|e| anyhow!("getrandom: {e}"))?;
    Ok(URL_SAFE_NO_PAD.encode(buf))
}

mod loopback {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use anyhow::{Result, anyhow, bail};

    const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(300);
    /// Google's redirect is a few hundred bytes.
    const MAX_REQUEST_LINE: u64 = 16 * 1024;

    // Anything on this device can connect here while a sign-in is pending, and
    // browsers open spare connections they never use. Only a request with the
    // sign-in's `state` ends the wait; the rest can't fail it or hold it up.

    pub(super) fn wait_for_code(
        listener: &TcpListener,
        expected_state: &str,
        cancelled: &AtomicBool,
        return_to: Option<&str>,
    ) -> Result<String> {
        listener.set_nonblocking(true)?;
        let deadline = Instant::now() + SIGN_IN_TIMEOUT;
        let (answer, answers) = mpsc::channel();
        loop {
            if cancelled.load(Ordering::Relaxed) {
                bail!("sign-in cancelled");
            }
            if let Ok(result) = answers.try_recv() {
                return result;
            }
            if Instant::now() > deadline {
                bail!("timed out waiting for Google sign-in");
            }
            match listener.accept() {
                Ok((stream, _)) => {
                    let answer = answer.clone();
                    let state = expected_state.to_string();
                    let return_to = return_to.map(str::to_string);
                    std::thread::spawn(move || {
                        match handle_redirect(stream, &state, return_to.as_deref()) {
                            Ok(Some(result)) => drop(answer.send(result)),
                            Ok(None) => log::debug!("sign-in: ignored an unrelated request"),
                            Err(e) => log::debug!("sign-in: ignored a connection: {e:#}"),
                        }
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(e) => return Err(e.into()),
            }
        }
    }

    /// Returns `None` for unrelated requests (/favicon.ico, another `state`).
    fn handle_redirect(
        mut stream: TcpStream,
        expected_state: &str,
        return_to: Option<&str>,
    ) -> Result<Option<Result<String>>> {
        stream.set_nonblocking(false)?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut line = String::new();
        BufReader::new((&stream).take(MAX_REQUEST_LINE)).read_line(&mut line)?;
        let path = line.split_whitespace().nth(1).unwrap_or("/");
        let parsed = url::Url::parse(&format!("http://localhost{path}"))?;
        let param = |k: &str| {
            parsed
                .query_pairs()
                .find(|(key, _)| key == k)
                .map(|(_, v)| v.into_owned())
        };
        let (code, state, error) = (param("code"), param("state"), param("error"));
        let ours = state.as_deref() == Some(expected_state);
        if !ours || (code.is_none() && error.is_none()) {
            let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
            return Ok(None);
        }
        let result = match (code, error) {
            (_, Some(err)) => Err(anyhow!("Google sign-in failed: {err}")),
            (Some(code), None) => Ok(code),
            (None, None) => unreachable!(),
        };
        if let Some(url) = return_to {
            // The app shows the outcome either way.
            let _ = write!(
                stream,
                "HTTP/1.1 302 Found\r\nLocation: {url}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            return Ok(Some(result));
        }
        let body = if result.is_ok() {
            "Signed in to yt-lite. You can close this tab."
        } else {
            "yt-lite sign-in failed. Return to the app for details."
        };
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        Ok(Some(result))
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::atomic::AtomicBool;

    use super::{loopback, token_rejected};
    use crate::net::ApiError;

    #[test]
    fn a_token_google_rejects_ends_the_sign_in() {
        let answer = |status, body: &str| {
            anyhow::Error::from(ApiError {
                status,
                body: body.into(),
            })
        };
        for body in [
            r#"{"error":"invalid_grant","error_description":"Token has been expired or revoked."}"#,
            // What Google said on 2026-12-29 to a token it didn't know.
            r#"{"error":"invalid_grant","error_description":"Bad Request"}"#,
            // The app was rebuilt with another OAuth client.
            r#"{"error":"unauthorized_client","error_description":"Unauthorized"}"#,
        ] {
            assert!(token_rejected(&answer(400, body)), "{body}");
        }
        // The build's client is wrong, or Google has trouble: keep the token.
        for (status, body) in [
            (
                401,
                r#"{"error":"invalid_client","error_description":"Unauthorized"}"#,
            ),
            (503, "Service Unavailable"),
        ] {
            assert!(!token_rejected(&answer(status, body)), "{body}");
        }
        assert!(!token_rejected(&ureq::Error::HostNotFound.into()));
    }

    /// Sends Google's redirect to a loopback listener; returns the code it
    /// got and the HTTP response the browser saw.
    fn redirect(query: &str, return_to: Option<&'static str>) -> (Option<String>, String) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let waiter = std::thread::spawn(move || {
            loopback::wait_for_code(&listener, "S", &AtomicBool::new(false), return_to).ok()
        });
        let mut browser = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(browser, "GET /?{query} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
        let mut response = String::new();
        browser.read_to_string(&mut response).unwrap();
        (waiter.join().unwrap(), response)
    }

    #[test]
    fn loopback_ignores_everything_but_its_own_answer() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let started = std::time::Instant::now();
        let waiter = std::thread::spawn(move || {
            loopback::wait_for_code(&listener, "S", &AtomicBool::new(false), None).ok()
        });
        let connect = || TcpStream::connect(("127.0.0.1", port)).unwrap();
        // One that never says anything (browsers open spare connections), and
        // one that hangs up.
        let _silent = connect();
        drop(connect());
        let ask = |request: &[u8]| {
            let mut stream = connect();
            // It may stop reading an endless line and hang up partway.
            let _ = stream.write_all(request);
            let mut response = Vec::new();
            let _ = stream.read_to_end(&mut response);
            String::from_utf8_lossy(&response).into_owned()
        };
        for other in [
            "code=EVIL&state=X",
            "code=EVIL",
            "error=access_denied&state=X",
            "error=access_denied",
        ] {
            let page = ask(format!("GET /?{other} HTTP/1.1\r\n\r\n").as_bytes());
            assert!(page.starts_with("HTTP/1.1 404"), "{other}: {page}");
        }
        ask(b"\xff\xfe\r\n");
        ask(&vec![b'a'; 1 << 20]);
        let page = ask(b"GET /?code=C&state=S HTTP/1.1\r\n\r\n");
        assert!(page.starts_with("HTTP/1.1 200"), "{page}");
        assert_eq!(waiter.join().unwrap().as_deref(), Some("C"));
        assert!(started.elapsed().as_secs() < 4, "the silent one held it up");
    }

    #[test]
    fn loopback_shows_a_page_or_sends_the_browser_back_to_the_app() {
        let (code, page) = redirect("code=C&state=S", None);
        assert_eq!(code.as_deref(), Some("C"));
        assert!(page.starts_with("HTTP/1.1 200"), "{page}");
        assert!(page.contains("You can close this tab"));

        let (code, page) = redirect("code=C&state=S", Some("ytlite://signed-in"));
        assert_eq!(code.as_deref(), Some("C"));
        assert!(page.starts_with("HTTP/1.1 302"), "{page}");
        assert!(page.contains("Location: ytlite://signed-in\r\n"));

        // Failures go back to the app too, which shows the error.
        let (code, page) = redirect("error=access_denied&state=S", Some("ytlite://signed-in"));
        assert_eq!(code, None);
        assert!(page.contains("Location: ytlite://signed-in\r\n"));
    }
}

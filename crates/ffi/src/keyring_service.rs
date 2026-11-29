//! Rust-only additions for apps that link this crate directly (the
//! GTK app). Nothing here is exported to Swift or Kotlin.

use std::sync::Arc;

use yt_lite_core::auth::Auth;
use yt_lite_core::resolve::hls;

use crate::{FfiError, Result, YtLite};

impl YtLite {
    /// Like [`YtLite::new`], but keeps the refresh token under
    /// `keyring_service` in the credential store, so a portable install
    /// (`YT_LITE_HOME`) or a test home never reads or replaces the normal
    /// install's sign-in. See `Paths::keyring_service`.
    pub fn with_keyring_service(
        root_dir: String,
        client_id: String,
        client_secret: String,
        keyring_service: &str,
    ) -> Result<Arc<Self>> {
        let mut yt = Self::new(root_dir, client_id, client_secret)?;
        let services = Arc::get_mut(&mut yt)
            .and_then(|yt| Arc::get_mut(&mut yt.services))
            .ok_or_else(|| FfiError::Failed {
                reason: "the core's services were shared before the keyring could be set".into(),
            })?;
        services.auth = Auth::new(
            services.config.google.clone(),
            services.http.clone(),
            keyring_service,
        );
        Ok(yt)
    }

    /// For players that can't be given a maximum resolution (GStreamer
    /// under GTK): the HLS master playlist at `url` without its variants
    /// above `max_height`, with every URI absolute, to play from a local
    /// file. `None` if nothing is above it: play `url` itself. Blocking.
    pub fn capped_master_playlist(&self, url: &str, max_height: u32) -> Result<Option<String>> {
        let master = self.services.http.get_bytes(url)?;
        Ok(hls::cap_master(
            url,
            &String::from_utf8_lossy(&master),
            max_height,
        ))
    }
}

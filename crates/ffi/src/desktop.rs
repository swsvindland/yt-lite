//! Desktop-only exports (cargo feature `desktop`), for the Windows app.
//!
//! Sign-in itself needs nothing here: `YtLite::start_sign_in` and
//! `finish_sign_in` already run the loopback flow (Google redirects to
//! 127.0.0.1), and the app opens `SignIn::url` in the default browser so the
//! user can cancel. The feature also turns on the core's `loopback-auth`,
//! which adds the one-call `sign_in_with_browser` below. The refresh token is
//! kept by the core's keyring: Windows Credential Manager on Windows (the
//! macOS Keychain or Secret Service elsewhere), the same entry the old GPUI
//! app used, so signing in carries over.

use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use log::{Level, LevelFilter, Log, Metadata, Record};

use crate::{FfiError, Result, YtLite};

/// Logs past this size start over (the previous one is kept as `.old`).
const MAX_LOG_BYTES: u64 = 1024 * 1024;

#[uniffi::export]
impl YtLite {
    /// Desktop sign-in in one call: opens Google's consent page in the
    /// default browser and blocks until it redirects back (up to five
    /// minutes). It can't be cancelled; apps with a cancel button use
    /// `start_sign_in`, open `SignIn::url` themselves, then `finish_sign_in`.
    pub fn sign_in_with_browser(&self) -> Result<()> {
        Ok(self.services.auth.sign_in()?)
    }
}

/// The OS store that keeps the sign-in, for Settings.
#[uniffi::export]
pub fn credential_store_name() -> String {
    if cfg!(target_os = "windows") {
        "Windows Credential Manager"
    } else if cfg!(target_os = "macos") {
        "macOS Keychain"
    } else {
        "Secret Service"
    }
    .into()
}

/// Sends the core's log (feeds, the stream resolver, downloads, sign-in) to
/// `path`, appending. `verbose` includes debug lines. Other crates' messages
/// are kept to warnings. Only the first call takes effect.
#[uniffi::export]
pub fn init_logging(path: String, verbose: bool) -> Result<()> {
    static LOGGER: OnceLock<FileLogger> = OnceLock::new();
    if LOGGER.get().is_some() {
        return Ok(());
    }
    let path = Path::new(&path);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(failed)?;
    }
    if std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_LOG_BYTES) {
        let _ = std::fs::rename(path, path.with_extension("old.log"));
    }
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(failed)?;
    let own = if verbose {
        LevelFilter::Debug
    } else {
        LevelFilter::Info
    };
    let logger = LOGGER.get_or_init(|| FileLogger {
        file: Mutex::new(file),
        own,
    });
    if log::set_logger(logger).is_ok() {
        log::set_max_level(own);
    }
    log::info!("yt-lite core {} logging", env!("CARGO_PKG_VERSION"));
    Ok(())
}

fn failed(e: std::io::Error) -> FfiError {
    FfiError::Failed {
        reason: format!("log file: {e}"),
    }
}

struct FileLogger {
    file: Mutex<File>,
    /// For yt-lite's own crates; everything else logs warnings and errors.
    own: LevelFilter,
}

impl Log for FileLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        if metadata.target().starts_with("yt_lite") {
            metadata.level() <= self.own
        } else {
            metadata.level() <= Level::Warn
        }
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = format!(
            "{} {:<5} {}: {}\n",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f"),
            record.level(),
            record.target(),
            record.args()
        );
        if let Ok(mut file) = self.file.lock() {
            let _ = file.write_all(line.as_bytes());
        }
    }

    fn flush(&self) {
        if let Ok(mut file) = self.file.lock() {
            let _ = file.flush();
        }
    }
}

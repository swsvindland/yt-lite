//! What every page shares: the core, settings, thumbnails, navigation, and
//! change notifications so lists catch up when something is watched,
//! subscribed or downloaded elsewhere.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use yt_lite_ffi::{CancelToken, Channel, DownloadListener, RunOutcome, Video, YtLite};

use crate::bg;
use crate::mpris::Mpris;
use crate::prefs::Prefs;
use crate::thumbs::Thumbs;

/// Google OAuth client ("Desktop app" type), if the build bundles one.
/// Otherwise `[google]` in `config.toml` is used.
const CLIENT_ID: Option<&str> = option_env!("YT_LITE_GOOGLE_CLIENT_ID");
const CLIENT_SECRET: Option<&str> = option_env!("YT_LITE_GOOGLE_CLIENT_SECRET");

/// What changed, so pages showing it reload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Watched marks, resume points, history.
    Videos,
    Subscriptions,
    Downloads,
    /// Signed in or out.
    Account,
    /// A setting that changes what feeds show.
    Filters,
}

/// The page that is playing something (one at a time).
pub trait Playback {
    fn stop(&self);
    fn toggle_fullscreen(&self) {}
    fn command(&self, _command: crate::mpris::Command) {}
}

type Listener = Box<dyn Fn(Change) -> bool>;
type GoTo = Box<dyn Fn(crate::window::Section)>;

pub struct App {
    pub core: Arc<YtLite>,
    pub prefs: RefCell<Prefs>,
    pub thumbs: Thumbs,
    pub window: adw::ApplicationWindow,
    pub toasts: adw::ToastOverlay,
    /// The content side's pages: a section, then channels and videos.
    pub nav: adw::NavigationView,
    pub split: adw::NavigationSplitView,
    /// Normal UI, or a video filling the window.
    pub root: gtk::Stack,
    pub fullscreen_host: adw::Bin,
    pub mpris: Mpris,
    pub root_dir: PathBuf,
    listeners: RefCell<Vec<Listener>>,
    player: RefCell<Option<Weak<dyn Playback>>>,
    downloads_running: Cell<bool>,
    downloads_cancel: RefCell<Arc<CancelToken>>,
    /// Section switching, set by the window.
    pub(crate) go_to: RefCell<Option<GoTo>>,
}

pub type Ctx = Rc<App>;

impl App {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        core: Arc<YtLite>,
        root_dir: PathBuf,
        window: adw::ApplicationWindow,
        toasts: adw::ToastOverlay,
        nav: adw::NavigationView,
        split: adw::NavigationSplitView,
        root: gtk::Stack,
        fullscreen_host: adw::Bin,
    ) -> Ctx {
        let prefs = Prefs::load(&prefs_file(&root_dir));
        core.set_hide_low_effort(prefs.hide_low_effort);
        let ctx = Rc::new(Self {
            core,
            prefs: RefCell::new(prefs),
            thumbs: Thumbs::new(thumbs_dir(&root_dir)),
            window,
            toasts,
            nav,
            split,
            root,
            fullscreen_host,
            mpris: Mpris::new(),
            root_dir,
            listeners: RefCell::default(),
            player: RefCell::default(),
            downloads_running: Cell::new(false),
            downloads_cancel: RefCell::new(CancelToken::new()),
            go_to: RefCell::default(),
        });
        ctx.watch_downloads();
        ctx
    }

    pub fn toast(&self, text: &str) {
        let toast = adw::Toast::new(&glib::markup_escape_text(text));
        toast.set_timeout(4);
        self.toasts.add_toast(toast);
    }

    pub fn update_prefs(&self, f: impl FnOnce(&mut Prefs)) {
        let mut prefs = self.prefs.borrow_mut();
        f(&mut prefs);
        if let Err(e) = prefs.save(&prefs_file(&self.root_dir)) {
            log::warn!("saving settings: {e}");
        }
    }

    /// `f` hears every change until it returns false (its page is gone).
    pub fn listen(&self, f: impl Fn(Change) -> bool + 'static) {
        self.listeners.borrow_mut().push(Box::new(f));
    }

    pub fn notify(&self, change: Change) {
        // Listeners may register more listeners while this runs.
        let current = self.listeners.take();
        let kept: Vec<_> = current.into_iter().filter(|f| f(change)).collect();
        let mut listeners = self.listeners.borrow_mut();
        let added = std::mem::take(&mut *listeners);
        *listeners = kept;
        listeners.extend(added);
    }

    pub fn go_to(&self, section: crate::window::Section) {
        if let Some(f) = self.go_to.borrow().as_ref() {
            f(section);
        }
    }

    // Playback

    /// `player` is starting: whatever else was playing stops.
    pub fn set_player(&self, player: Weak<dyn Playback>) {
        let previous = self.player.replace(Some(player.clone()));
        if let Some(previous) = previous.and_then(|p| p.upgrade())
            && !Weak::ptr_eq(&Rc::downgrade(&previous), &player)
        {
            previous.stop();
        }
    }

    pub fn clear_player(&self, player: &Weak<dyn Playback>) {
        let mut current = self.player.borrow_mut();
        if current.as_ref().is_some_and(|p| Weak::ptr_eq(p, player)) {
            *current = None;
        }
    }

    pub fn stop_player(&self) {
        let player = self.player.borrow().as_ref().and_then(|p| p.upgrade());
        if let Some(player) = player {
            player.stop();
        }
    }

    /// Play/pause, seek, mute… for the playing page.
    pub fn player_command(&self, command: crate::mpris::Command) {
        let player = self.player.borrow().as_ref().and_then(|p| p.upgrade());
        if let Some(player) = player {
            player.command(command);
        }
    }

    pub fn toggle_fullscreen(&self) {
        let player = self.player.borrow().as_ref().and_then(|p| p.upgrade());
        if let Some(player) = player {
            player.toggle_fullscreen();
        }
    }

    // Navigation

    pub fn open_video(self: &Rc<Self>, video: Video, up_next: Vec<Video>) {
        let page = crate::watch::Watch::new(self, video, up_next);
        self.nav.push(&page.page);
        self.split.set_show_content(true);
    }

    pub fn open_channel(self: &Rc<Self>, id: &str, title: &str) {
        if id.is_empty() {
            self.toast("This video didn't say which channel it's from");
            return;
        }
        let page = crate::channel::ChannelPage::new(self, id, title);
        self.nav.push(&page.page);
        self.split.set_show_content(true);
    }

    pub fn copy_link(&self, video_id: &str) {
        let url = yt_lite_core::youtube::watch_url(video_id);
        self.window.clipboard().set_text(&url);
        self.toast("Link copied");
    }

    pub fn open_uri(&self, uri: &str) {
        let launcher = gtk::UriLauncher::new(uri);
        let ctx_toasts = self.toasts.clone();
        launcher.launch(Some(&self.window), gio::Cancellable::NONE, move |r| {
            if let Err(e) = r {
                ctx_toasts.add_toast(adw::Toast::new(&format!("Couldn't open the link: {e}")));
            }
        });
    }

    pub fn open_folder(&self, path: &std::path::Path) {
        if std::fs::create_dir_all(path).is_err() {
            return;
        }
        let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(path)));
        launcher.launch(Some(&self.window), gio::Cancellable::NONE, |r| {
            if let Err(e) = r {
                log::warn!("opening folder: {e}");
            }
        });
    }

    // Channels

    /// Subscribes or unsubscribes; `done(Some(subscribed))`, or
    /// `done(None)` if it failed (a toast says why).
    pub fn set_subscribed(
        self: &Rc<Self>,
        channel: Channel,
        subscribe: bool,
        done: impl FnOnce(Option<bool>) + 'static,
    ) {
        let ctx = self.clone();
        bg::spawn(async move {
            let core = ctx.core.clone();
            let title = channel.title.clone();
            let r = bg::run(move || {
                if subscribe {
                    core.subscribe(channel)
                } else {
                    core.unsubscribe(channel.id)
                }
            })
            .await;
            match r {
                Ok(()) => {
                    done(Some(subscribe));
                    ctx.notify(Change::Subscriptions);
                    if subscribe {
                        ctx.toast(&format!("Subscribed to {title}"));
                    }
                }
                Err(e) => {
                    done(None);
                    ctx.toast(&e.to_string());
                }
            }
        });
    }

    /// Marks watched or unwatched.
    pub fn set_watched(self: &Rc<Self>, id: String, watched: bool) {
        let ctx = self.clone();
        bg::spawn(async move {
            let core = ctx.core.clone();
            match bg::run(move || core.set_watched(id, watched)).await {
                Ok(()) => ctx.notify(Change::Videos),
                Err(e) => ctx.toast(&e.to_string()),
            }
        });
    }

    // Downloads

    pub fn download(self: &Rc<Self>, id: String) {
        let ctx = self.clone();
        let quality = self.prefs.borrow().download_quality;
        bg::spawn(async move {
            let core = ctx.core.clone();
            match bg::run(move || core.download(id, quality, false)).await {
                Ok(()) => {
                    ctx.notify(Change::Downloads);
                    ctx.run_downloads();
                }
                Err(e) => ctx.toast(&e.to_string()),
            }
        });
    }

    pub fn remove_download(self: &Rc<Self>, id: String) {
        let ctx = self.clone();
        bg::spawn(async move {
            let core = ctx.core.clone();
            match bg::run(move || core.remove_download(id)).await {
                Ok(()) => ctx.notify(Change::Downloads),
                Err(e) => ctx.toast(&e.to_string()),
            }
        });
    }

    /// Downloads what was asked for, in the background (one run at a time;
    /// a running one picks up new requests).
    pub fn run_downloads(self: &Rc<Self>) {
        if self.downloads_running.replace(true) {
            return;
        }
        let ctx = self.clone();
        let cancel = CancelToken::new();
        *self.downloads_cancel.borrow_mut() = cancel.clone();
        bg::spawn(async move {
            let core = ctx.core.clone();
            let r = bg::run(move || core.run_downloads(None, cancel)).await;
            ctx.downloads_running.set(false);
            match r {
                Ok(r) => {
                    if r.outcome == RunOutcome::Offline {
                        ctx.toast("Downloads paused: no connection");
                    } else if r.failed > 0 {
                        ctx.toast(&match r.error {
                            Some(e) => format!("A download failed: {e}"),
                            None => "A download failed".into(),
                        });
                    }
                }
                Err(e) => ctx.toast(&e.to_string()),
            }
            ctx.notify(Change::Downloads);
        });
    }

    pub fn cancel_downloads(&self) {
        self.downloads_cancel.borrow().cancel();
    }

    /// The core reports download progress on its threads; pages hear it here.
    fn watch_downloads(self: &Rc<Self>) {
        struct Listener(async_channel::Sender<bool>);
        impl DownloadListener for Listener {
            fn downloads_changed(&self, progress_only: bool) {
                let _ = self.0.try_send(progress_only);
            }
        }
        let (tx, rx) = async_channel::bounded(8);
        self.core.set_download_listener(Arc::new(Listener(tx)));
        let weak = Rc::downgrade(self);
        bg::spawn(async move {
            while rx.recv().await.is_ok() {
                // Coalesce a burst into one reload.
                while rx.try_recv().is_ok() {}
                let Some(ctx) = weak.upgrade() else { break };
                ctx.notify(Change::Downloads);
            }
        });
    }

    /// A placeholder with a thumbnail's shape, so cards keep their size
    /// before the image arrives.
    pub fn thumb_placeholder() -> gdk::Paintable {
        gdk::Paintable::new_empty(320, 180)
    }
}

/// Everything lives under one folder, like the phones' app containers:
/// `$XDG_DATA_HOME/yt-lite` (`config.toml`, `data/` with the database and
/// downloads, `cache/` with thumbnails). `YT_LITE_HOME` picks another
/// (portable mode, with its own sign-in).
pub fn root_dir() -> PathBuf {
    match std::env::var_os("YT_LITE_HOME") {
        Some(home) => PathBuf::from(home),
        None => glib::user_data_dir().join("yt-lite"),
    }
}

/// Credential-store service: the default, or one per portable folder (the
/// same names the core's `Paths::keyring_service` uses).
fn keyring_service() -> String {
    match std::env::var_os("YT_LITE_HOME") {
        Some(home) => format!("yt-lite ({})", PathBuf::from(home).display()),
        None => yt_lite_core::auth::DEFAULT_KEYRING_SERVICE.to_string(),
    }
}

pub fn open_core(root: &std::path::Path) -> Result<Arc<YtLite>, String> {
    std::fs::create_dir_all(root).map_err(|e| format!("creating {}: {e}", root.display()))?;
    #[cfg(target_os = "linux")]
    if std::env::var_os("YT_LITE_HOME").is_none() {
        copy_gpui_data(root, &glib::user_config_dir().join("yt-lite"));
    }
    let root_str = root.to_string_lossy().into_owned();
    let id = CLIENT_ID.unwrap_or_default().to_string();
    let secret = CLIENT_SECRET.unwrap_or_default().to_string();
    YtLite::with_keyring_service(
        root_str.clone(),
        id.clone(),
        secret.clone(),
        &keyring_service(),
    )
    .or_else(|e| {
        log::warn!("{e}; using the default credential store entry");
        YtLite::new(root_str, id, secret)
    })
    .map_err(|e| e.to_string())
}

/// The GPUI app kept its database directly in this folder and its config
/// in `$XDG_CONFIG_HOME/yt-lite`; the phones' layout (used here) has
/// `data/` and `config.toml`. On first run, copy them over so history,
/// subscriptions and the OAuth client carry across. (Copied, not moved:
/// the GPUI app keeps working.)
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn copy_gpui_data(root: &std::path::Path, gpui_config_dir: &std::path::Path) {
    let paths = yt_lite_core::config::Paths::in_dir(root.to_path_buf());
    let db = paths.db_file();
    let old_db = root.join("cache.sqlite3");
    if !db.exists() && old_db.exists() {
        let copied = std::fs::create_dir_all(&paths.data_dir).and_then(|()| {
            for suffix in ["", "-wal", "-shm"] {
                let from = PathBuf::from(format!("{}{suffix}", old_db.display()));
                if from.exists() {
                    std::fs::copy(&from, format!("{}{suffix}", db.display()))?;
                }
            }
            Ok(())
        });
        match copied {
            Ok(()) => log::info!("copied the GPUI app's database to {}", db.display()),
            Err(e) => log::warn!("copying the GPUI app's database: {e}"),
        }
    }
    let old_config = gpui_config_dir.join("config.toml");
    if !paths.config_file.exists() && old_config.exists() {
        match std::fs::copy(&old_config, &paths.config_file) {
            Ok(_) => log::info!("copied {}", old_config.display()),
            Err(e) => log::warn!("copying {}: {e}", old_config.display()),
        }
    }
}

fn prefs_file(root: &std::path::Path) -> PathBuf {
    root.join("gtk.json")
}

fn thumbs_dir(root: &std::path::Path) -> PathBuf {
    yt_lite_core::config::Paths::in_dir(root.to_path_buf()).thumbs_dir()
}

pub fn config_file(root: &std::path::Path) -> PathBuf {
    yt_lite_core::config::Paths::in_dir(root.to_path_buf()).config_file
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_the_gpui_layout_once() {
        let base = std::env::temp_dir().join(format!("yt-lite-gtk-migrate-{}", std::process::id()));
        let (root, config) = (base.join("data"), base.join("config"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(root.join("cache.sqlite3"), "db").unwrap();
        std::fs::write(root.join("cache.sqlite3-wal"), "wal").unwrap();
        std::fs::write(config.join("config.toml"), "[google]").unwrap();

        copy_gpui_data(&root, &config);
        assert_eq!(
            std::fs::read_to_string(root.join("data/cache.sqlite3")).unwrap(),
            "db"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("data/cache.sqlite3-wal")).unwrap(),
            "wal"
        );
        assert!(!root.join("data/cache.sqlite3-shm").exists());
        assert_eq!(
            std::fs::read_to_string(root.join("config.toml")).unwrap(),
            "[google]"
        );
        // The originals stay for the GPUI app.
        assert!(root.join("cache.sqlite3").exists());

        // Once there, never overwritten.
        std::fs::write(root.join("cache.sqlite3"), "newer").unwrap();
        copy_gpui_data(&root, &config);
        assert_eq!(
            std::fs::read_to_string(root.join("data/cache.sqlite3")).unwrap(),
            "db"
        );
        std::fs::remove_dir_all(&base).unwrap();
    }
}

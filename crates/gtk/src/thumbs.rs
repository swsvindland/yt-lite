//! Thumbnails and channel avatars: fetched (through the core's disk cache)
//! and decoded on worker threads, newest request first, then kept in a
//! memory-capped cache of textures.

use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex};

use gtk::prelude::*;
use gtk::{gdk, glib};
use yt_lite_core::lru::WeightedLru;
use yt_lite_core::net::Http;
use yt_lite_core::thumbcache;

const WORKERS: usize = 6;
/// Requests past this many (scrolled past) are dropped, oldest first.
const MAX_QUEUED: usize = 160;
const MEMORY_CAP: usize = 64 * 1024 * 1024;

type Callback = Box<dyn FnOnce(&gdk::Texture)>;

#[derive(Clone)]
pub struct Thumbs(Rc<Inner>);

struct Inner {
    cache: RefCell<WeightedLru<String, gdk::Texture>>,
    waiting: RefCell<HashMap<String, Vec<Callback>>>,
    queue: Arc<Queue>,
}

#[derive(Default)]
struct Queue {
    jobs: Mutex<VecDeque<Job>>,
    ready: Condvar,
}

struct Job {
    key: String,
    source: Source,
}

enum Source {
    Video(String),
    Url(String),
}

impl Thumbs {
    pub fn new(dir: PathBuf) -> Self {
        let (tx, rx) = async_channel::unbounded::<(String, Option<gdk::Texture>)>();
        let queue = Arc::new(Queue::default());
        let http = Http::new();
        for i in 0..WORKERS {
            let (queue, tx, http, dir) = (queue.clone(), tx.clone(), http.clone(), dir.clone());
            std::thread::Builder::new()
                .name(format!("thumbs-{i}"))
                .spawn(move || worker(&queue, &http, &dir, &tx))
                .expect("starting a thumbnail thread");
        }
        let inner = Rc::new(Inner {
            cache: RefCell::new(WeightedLru::new(MEMORY_CAP)),
            waiting: RefCell::default(),
            queue,
        });
        let weak = Rc::downgrade(&inner);
        glib::spawn_future_local(async move {
            while let Ok((key, texture)) = rx.recv().await {
                let Some(inner) = weak.upgrade() else { break };
                inner.deliver(key, texture);
            }
        });
        // Keep the disk cache in bounds (oldest first).
        std::thread::spawn(move || {
            if let Err(e) = thumbcache::prune_disk(&dir, 300 * 1024 * 1024) {
                log::warn!("pruning thumbnails: {e:#}");
            }
        });
        Self(inner)
    }

    /// A video's thumbnail: `f` runs now if it's cached, otherwise once it
    /// has loaded (never, if loading fails or the request was dropped).
    pub fn video(&self, id: &str, f: impl FnOnce(&gdk::Texture) + 'static) {
        self.request(id.to_string(), Source::Video(id.to_string()), Box::new(f));
    }

    /// An image by URL (channel avatars).
    pub fn url(&self, url: &str, f: impl FnOnce(&gdk::Texture) + 'static) {
        self.request(
            format!("url:{url}"),
            Source::Url(url.to_string()),
            Box::new(f),
        );
    }

    fn request(&self, key: String, source: Source, f: Callback) {
        let cached = self.0.cache.borrow_mut().get(&key).cloned();
        if let Some(texture) = cached {
            f(&texture);
            return;
        }
        let mut waiting = self.0.waiting.borrow_mut();
        let callbacks = waiting.entry(key.clone()).or_default();
        callbacks.push(f);
        if callbacks.len() > 1 {
            return; // already on its way
        }
        let mut jobs = self.0.queue.jobs.lock().unwrap();
        jobs.push_back(Job { key, source });
        while jobs.len() > MAX_QUEUED {
            if let Some(old) = jobs.pop_front() {
                waiting.remove(&old.key);
            }
        }
        self.0.queue.ready.notify_one();
    }
}

impl Inner {
    fn deliver(&self, key: String, texture: Option<gdk::Texture>) {
        let callbacks = self.waiting.borrow_mut().remove(&key).unwrap_or_default();
        let Some(texture) = texture else { return };
        let weight = (texture.width() * texture.height() * 4).max(1) as usize;
        self.cache.borrow_mut().insert(key, texture.clone(), weight);
        for f in callbacks {
            f(&texture);
        }
    }
}

fn worker(
    queue: &Queue,
    http: &Http,
    dir: &Path,
    tx: &async_channel::Sender<(String, Option<gdk::Texture>)>,
) {
    loop {
        let job = {
            let mut jobs = queue.jobs.lock().unwrap();
            loop {
                // Newest first: what was just scrolled into view.
                if let Some(job) = jobs.pop_back() {
                    break job;
                }
                jobs = queue.ready.wait(jobs).unwrap();
            }
        };
        let bytes = match &job.source {
            Source::Video(id) => thumbcache::fetch(http, dir, id),
            Source::Url(url) => fetch_url(http, dir, url),
        };
        let texture = bytes
            .map_err(|e| log::debug!("image {}: {e:#}", job.key))
            .ok()
            .and_then(|b| gdk::Texture::from_bytes(&glib::Bytes::from_owned(b)).ok());
        if tx.send_blocking((job.key, texture)).is_err() {
            return;
        }
    }
}

/// Avatars, cached on disk next to the thumbnails.
fn fetch_url(http: &Http, dir: &Path, url: &str) -> anyhow::Result<Vec<u8>> {
    let mut hasher = DefaultHasher::new();
    url.hash(&mut hasher);
    let path = dir.join(format!("url-{:016x}.img", hasher.finish()));
    if let Ok(bytes) = std::fs::read(&path) {
        return Ok(bytes);
    }
    let bytes = http.get_bytes(url)?;
    std::fs::create_dir_all(dir)?;
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, &bytes)?;
    std::fs::rename(&tmp, &path)?;
    Ok(bytes)
}

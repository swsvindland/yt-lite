//! A video's details for the apps' details views (`YtLite::video_info`),
//! kept in memory for a few minutes so reopening one costs nothing.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use yt_lite_core::lru::WeightedLru;
use yt_lite_core::youtube::details as core;

pub const CACHE_CAP: usize = 64;
pub const CACHE_TTL: Duration = Duration::from_secs(10 * 60);

/// Views, likes, estimated dislikes, the date and the description. A count
/// that's `None` is unknown (hidden, or not answered in time): leave it out.
#[derive(Debug, Clone, uniffi::Record)]
pub struct VideoInfo {
    pub views: Option<u64>,
    pub likes: Option<u64>,
    /// Return YouTube Dislike's estimate.
    pub dislikes: Option<u64>,
    /// As YouTube writes it: "Apr 23, 2005", "Premiered Apr 23, 2005".
    pub date_text: Option<String>,
    /// In order; the parts' text joined is the whole description.
    pub description: Vec<DescriptionPart>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct DescriptionPart {
    pub text: String,
    pub link: Option<DescriptionLink>,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum DescriptionLink {
    /// Open in the browser.
    Url { url: String },
    /// A timestamp in this video: seek there if it's playing, or play it
    /// from there.
    Seek { secs: u32 },
}

impl From<core::VideoInfo> for VideoInfo {
    fn from(i: core::VideoInfo) -> Self {
        Self {
            views: i.views,
            likes: i.likes,
            dislikes: i.dislikes,
            date_text: i.date_text,
            description: i
                .description
                .into_iter()
                .map(|p| DescriptionPart {
                    text: p.text,
                    link: p.link.map(|l| match l {
                        core::Link::Url(url) => DescriptionLink::Url { url },
                        core::Link::Seek(secs) => DescriptionLink::Seek { secs },
                    }),
                })
                .collect(),
        }
    }
}

/// The last `cap` videos' details, each kept `ttl`. Errors aren't kept.
pub struct Cache {
    ttl: Duration,
    entries: Mutex<WeightedLru<String, (Instant, VideoInfo)>>,
}

impl Cache {
    pub fn new(cap: usize, ttl: Duration) -> Self {
        Self {
            ttl,
            entries: Mutex::new(WeightedLru::new(cap)),
        }
    }

    pub fn get(&self, id: &str, now: Instant) -> Option<VideoInfo> {
        let mut entries = self.entries.lock().unwrap();
        match entries.get(&id.to_string()) {
            Some((at, info)) if now.duration_since(*at) < self.ttl => Some(info.clone()),
            Some(_) => {
                entries.remove(&id.to_string());
                None
            }
            None => None,
        }
    }

    pub fn put(&self, id: String, info: VideoInfo, now: Instant) {
        self.entries.lock().unwrap().insert(id, (now, info), 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(views: u64) -> VideoInfo {
        VideoInfo {
            views: Some(views),
            likes: None,
            dislikes: None,
            date_text: None,
            description: Vec::new(),
        }
    }

    const MIN: Duration = Duration::from_secs(60);

    #[test]
    fn fresh_hit() {
        let c = Cache::new(4, 10 * MIN);
        let t0 = Instant::now();
        c.put("a".into(), info(1), t0);
        assert_eq!(c.get("a", t0 + 9 * MIN).and_then(|i| i.views), Some(1));
    }

    #[test]
    fn expired_miss() {
        let c = Cache::new(4, 10 * MIN);
        let t0 = Instant::now();
        c.put("a".into(), info(1), t0);
        assert!(c.get("a", t0 + 11 * MIN).is_none());
    }

    #[test]
    fn keyed_by_id() {
        let c = Cache::new(4, 10 * MIN);
        let t0 = Instant::now();
        c.put("a".into(), info(1), t0);
        assert!(c.get("b", t0).is_none());
    }

    #[test]
    fn capped() {
        let c = Cache::new(2, 10 * MIN);
        let t0 = Instant::now();
        c.put("a".into(), info(1), t0);
        c.put("b".into(), info(2), t0);
        c.put("c".into(), info(3), t0);
        assert!(c.get("a", t0).is_none());
        assert_eq!(c.get("c", t0).and_then(|i| i.views), Some(3));
    }
}

//! Vetting the channels that feeds you didn't choose (For you, Explore,
//! Search) show, from each channel's About panel: when it joined, how many
//! subscribers and how many videos it has. Read once a month per channel.
//!
//! - **Low effort** ([`low_effort`]): a channel younger than two years that
//!   has averaged two or more uploads a week since it joined, with 40 or
//!   more already. That's what mass-produced (often AI-generated) channels
//!   look like; people rarely keep up that pace from the start. They can be
//!   hidden from those feeds (never from Subscriptions or a channel's page),
//!   and smart downloads skip them.
//! - **Trust** ([`trust`]): For you favors channels that are older and have
//!   more subscribers. It only nudges: relevance and your own history with a
//!   channel count for more, and a channel you watch a lot isn't held back
//!   for being new or small.
//!
//! The pure rules are unit tested; [`vet`] does the fetching.

use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::Result;
use chrono::Utc;

use super::Progress;
use super::pipeline::Services;
use crate::net::parallel_map;
use crate::youtube::channel;

const DAY: f64 = 86_400.0;
const YEAR: f64 = 365.0 * DAY;

/// About panels older than this are read again.
pub const STATS_MAX_AGE_DAYS: i64 = 30;
/// Bounds per refresh (a first For you can show 100+ new channels).
const MAX_PER_REFRESH: usize = 120;
const CONCURRENCY: usize = 8;

/// Younger than this…
const YOUNG_DAYS: f64 = 2.0 * 365.0;
/// …with at least this many uploads…
const MASS_MIN_VIDEOS: u64 = 40;
/// …averaging at least this many a week since it joined.
const MASS_PER_WEEK: f64 = 2.0;
/// For you's weight for those, if they're shown at all.
const LOW_EFFORT_TRUST: f64 = 0.2;

/// What a channel's About panel says, as far as vetting goes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ChannelStats {
    /// Unix seconds.
    pub joined: Option<i64>,
    /// `None`: hidden by the channel.
    pub subscribers: Option<u64>,
    /// Every upload, Shorts included.
    pub videos: Option<u64>,
}

impl From<&channel::About> for ChannelStats {
    fn from(a: &channel::About) -> Self {
        Self {
            joined: a.joined,
            subscribers: a.subscribers,
            videos: a.videos,
        }
    }
}

/// Mass-produced: young, and uploading at a pace few people keep up.
pub fn low_effort(c: &ChannelStats, now: i64) -> bool {
    let (Some(joined), Some(videos)) = (c.joined, c.videos) else {
        return false;
    };
    let age_days = (now - joined) as f64 / DAY;
    if age_days >= YOUNG_DAYS || videos < MASS_MIN_VIDEOS {
        return false;
    }
    // A brand-new channel's rate counts over four weeks at least.
    let weeks = (age_days / 7.0).max(4.0);
    videos as f64 / weeks >= MASS_PER_WEEK
}

/// For you's factor for a channel you don't subscribe to: about 0.5 (new,
/// few subscribers) to 1.1 (years old, a million or more); 1 if it hasn't
/// been vetted.
pub fn trust(c: Option<&ChannelStats>, now: i64) -> f64 {
    let Some(c) = c else { return 1.0 };
    if low_effort(c, now) {
        return LOW_EFFORT_TRUST;
    }
    let age = match c.joined.map(|j| (now - j) as f64 / YEAR) {
        None => 1.0,
        Some(y) if y < 0.5 => 0.7,
        Some(y) if y < 1.0 => 0.8,
        Some(y) if y < 2.0 => 0.9,
        Some(y) if y < 5.0 => 1.0,
        Some(_) => 1.05,
    };
    let audience = match c.subscribers {
        // Hidden: often a perfectly good channel.
        None => 0.95,
        Some(n) if n < 1_000 => 0.75,
        Some(n) if n < 10_000 => 0.85,
        Some(n) if n < 100_000 => 0.95,
        Some(n) if n < 1_000_000 => 1.0,
        Some(_) => 1.05,
    };
    age * audience
}

/// Reads the About panel of each of `channels` (id, title) that hasn't been
/// read in a month, at most [`MAX_PER_REFRESH`] in the given order, and
/// stores what it says. Returns how many were read. A channel whose page has
/// no About panel (terminated) is stored as unknown, so it isn't asked for
/// again until next month; network errors are retried next time.
pub fn vet(s: &Services, channels: &[(String, String)], progress: Progress) -> Result<usize> {
    let now = Utc::now().timestamp();
    let mut ids: Vec<&str> = Vec::new();
    for (id, _) in channels {
        if id.starts_with("UC") && !ids.contains(&id.as_str()) {
            ids.push(id);
        }
    }
    let mut stale =
        s.db.channels_needing_stats(&ids, now - STATS_MAX_AGE_DAYS * 86_400)?;
    stale.truncate(MAX_PER_REFRESH);
    if stale.is_empty() {
        return Ok(0);
    }
    let total = stale.len();
    let done = AtomicUsize::new(0);
    let results = parallel_map(&stale, CONCURRENCY, |id| {
        let n = done.fetch_add(1, Ordering::Relaxed) + 1;
        if n.is_multiple_of(10) || n == total {
            progress(format!("Checking channels {n}/{total}"));
        }
        channel::about(&s.http, id)
    });
    let mut read = 0;
    for (id, r) in stale.iter().zip(results) {
        let title = channels
            .iter()
            .find(|(c, _)| c == id)
            .map_or("", |(_, t)| t.as_str());
        match r {
            Ok(about) => {
                let flagged = about.as_ref().is_some_and(|a| low_effort(&a.into(), now));
                s.db.store_channel_stats(id, title, about.as_ref(), flagged)?;
                read += 1;
            }
            Err(e) => log::warn!("About panel of {id}: {e:#}"),
        }
    }
    let flagged =
        s.db.channel_stats(&stale.iter().map(String::as_str).collect::<Vec<_>>())?
            .values()
            .filter(|c| low_effort(c, now))
            .count();
    log::info!("vetted {read}/{total} channels, {flagged} look mass-produced");
    Ok(read)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn stats(age_days: i64, subscribers: Option<u64>, videos: u64) -> ChannelStats {
        ChannelStats {
            joined: Some(NOW - age_days * 86_400),
            subscribers,
            videos: Some(videos),
        }
    }

    #[test]
    fn young_prolific_channels_are_low_effort() {
        // Joined this year, 100 videos already.
        assert!(low_effort(&stats(300, Some(50_000), 100), NOW));
        // A month old with 40.
        assert!(low_effort(&stats(30, None, 40), NOW));
        // Brand new: the pace counts over four weeks.
        assert!(!low_effort(&stats(3, Some(10), 39), NOW));
        assert!(low_effort(&stats(3, Some(10), 56), NOW));
        // Weekly uploads for a year and a half is a person keeping at it.
        assert!(!low_effort(&stats(540, Some(2_000), 80), NOW));
        // Old channels can upload as much as they like (news, podcasts).
        assert!(!low_effort(&stats(3_000, Some(5_000_000), 9_000), NOW));
        // Nothing to go on.
        assert!(!low_effort(&ChannelStats::default(), NOW));
    }

    #[test]
    fn trust_favors_old_and_big_channels() {
        let old_big = trust(Some(&stats(4_000, Some(3_000_000), 300)), NOW);
        let mid = trust(Some(&stats(1_000, Some(200_000), 150)), NOW);
        let new_small = trust(Some(&stats(100, Some(800), 10)), NOW);
        let slop = trust(Some(&stats(200, Some(900_000), 300)), NOW);
        assert!(old_big > mid && mid > new_small && new_small > slop);
        assert!((old_big - 1.1025).abs() < 1e-9);
        assert!((mid - 1.0).abs() < 1e-9);
        assert!((new_small - 0.7 * 0.75).abs() < 1e-9);
        assert_eq!(slop, LOW_EFFORT_TRUST);
        assert_eq!(trust(None, NOW), 1.0);
    }
}

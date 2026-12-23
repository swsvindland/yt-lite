//! Keeping your devices in step: the channels you subscribe to (or left),
//! and what you played, watched and where you stopped.
//!
//! The core keeps a record per such channel and video (`sync_records`, kept
//! current by triggers whatever writes the state) and merges records from
//! other devices last-write-wins. Moving records between devices is the
//! app's part, a *transport* (iCloud on Apple platforms first): it sends
//! [`Db::sync_pending`], confirms them with [`Db::sync_mark_sent`], and hands
//! every record it receives to [`Db::sync_apply`]. Records are opaque to it:
//! an id (one per channel or video, stable, at most ~80 ASCII characters), a
//! clock and a JSON payload.
//!
//! The transport keeps one copy of each record (a server's). Whenever the
//! copy it hands over loses to what's here, the record here is marked to be
//! sent again, so the copy ends up the winner and every device converges.
//! After [`Db::sync_reset`] (first sync, or the server's copies are gone)
//! everything here is pending: a transport must fetch what the server has,
//! or notice the conflicts as it sends, before overwriting it.
//!
//! Clocks are wall-clock milliseconds, made to only go forward per record:
//! good enough for one person's devices. Equal clocks are settled by the
//! payloads' text, the same way on every device.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::Result;
use chrono::Utc;
use rusqlite::hooks::Action;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::Db;
use crate::feed::FeedKind;

/// What a record is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A channel you subscribe to, or left. Key: its channel id.
    Subscription,
    /// A video you played, watched or stopped partway. Key: its video id.
    Video,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Kind::Subscription => "sub",
            Kind::Video => "video",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s {
            "sub" => Some(Kind::Subscription),
            "video" => Some(Kind::Video),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub kind: Kind,
    pub key: String,
    /// When it last changed (ms since the epoch), here or where it came from.
    pub modified: i64,
    /// JSON: a [`Subscription`] or a [`VideoState`].
    pub payload: String,
}

impl Record {
    /// The record's stable name for a transport: `sub/<channel id>` or
    /// `video/<video id>`.
    pub fn id(&self) -> String {
        format!("{}/{}", self.kind.as_str(), self.key)
    }

    /// The kind and key back from [`Record::id`].
    pub fn parse_id(id: &str) -> Option<(Kind, String)> {
        let (kind, key) = id.split_once('/')?;
        if !is_id(key) {
            return None;
        }
        Some((Kind::parse(kind)?, key.to_string()))
    }
}

/// Looks like a YouTube video or channel id. They end up in URLs and in the
/// names of downloaded files, so nothing else gets in from another device.
fn is_id(key: &str) -> bool {
    (1..=64).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// A [`Kind::Subscription`] record's payload.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Subscription {
    pub subscribed: bool,
    /// `local` (subscribed in yt-lite) or `youtube` (imported).
    #[serde(default = "local")]
    pub origin: String,
    /// When you unsubscribed in yt-lite (unix seconds): imports from YouTube
    /// leave it unsubscribed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_at: Option<i64>,
    #[serde(default)]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
}

fn local() -> String {
    "local".into()
}

/// A [`Kind::Video`] record's payload. All `None`: taken out of History.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VideoState {
    /// Unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watched_at: Option<i64>,
    /// Unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub played_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume_secs: Option<f64>,
    /// What lists show, for devices that never listed it. Only while there
    /// is some state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video: Option<VideoMeta>,
}

impl VideoState {
    fn is_empty(&self) -> bool {
        self.watched_at.is_none() && self.played_at.is_none() && self.resume_secs.is_none()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VideoMeta {
    pub title: String,
    pub channel_id: String,
    pub channel_title: String,
    /// Unix seconds.
    pub published: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_secs: Option<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub live: bool,
}

/// What [`Db::sync_apply`] changed here, so the app knows what to reload.
/// New subscriptions also want a Subscriptions refresh.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Applied {
    pub subscriptions: u32,
    pub videos: u32,
}

type Listener = Arc<dyn Fn() + Send + Sync>;

/// Tells the app's listener when records change here, after the database
/// lock is released (it fires on the thread that made the change). It also
/// fires after applying or confirming records, when there may be nothing
/// new: never missing a change matters more.
#[derive(Clone, Default)]
pub(super) struct Notifier {
    changed: Arc<AtomicBool>,
    listener: Arc<Mutex<Option<Listener>>>,
}

impl Notifier {
    pub(super) fn watch(&self, conn: &Connection) -> rusqlite::Result<()> {
        let changed = self.changed.clone();
        conn.update_hook(Some(move |action: Action, _: &str, table: &str, _: i64| {
            if table == "sync_records" && action != Action::SQLITE_DELETE {
                changed.store(true, Ordering::Relaxed);
            }
        }))
    }

    pub(super) fn notify_if_changed(&self) {
        if self.changed.swap(false, Ordering::Relaxed) {
            let listener = self.listener.lock().unwrap().clone();
            if let Some(listener) = listener {
                listener();
            }
        }
    }
}

const UPSERT_CLOCK: &str =
    "INSERT INTO sync_records(kind, key, modified, dirty) VALUES (?1, ?2, ?3, ?4)
     ON CONFLICT(kind, key) DO UPDATE SET modified = excluded.modified, dirty = excluded.dirty";

impl Db {
    /// Called whenever there may be something new to send, on the thread
    /// that changed it (playback saves progress every few seconds): a
    /// transport should coalesce, then look at [`Db::sync_pending`].
    pub fn set_sync_listener(&self, listener: impl Fn() + Send + Sync + 'static) {
        *self.sync.listener.lock().unwrap() = Some(Arc::new(listener));
    }

    /// Records changed here and not yet confirmed sent, oldest first.
    pub fn sync_pending(&self, limit: u32) -> Result<Vec<Record>> {
        self.with(|c| {
            let keys: Vec<(String, String, i64)> = c
                .prepare_cached(
                    "SELECT kind, key, modified FROM sync_records WHERE dirty = 1
                     ORDER BY modified LIMIT ?1",
                )?
                .query_map([limit], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<rusqlite::Result<_>>()?;
            let mut out = Vec::with_capacity(keys.len());
            for (kind, key, modified) in keys {
                match Kind::parse(&kind) {
                    Some(kind) => out.extend(record(c, kind, &key, modified)?),
                    None => log::warn!("sync: unknown record kind {kind:?}"),
                }
            }
            Ok(out)
        })
    }

    /// The record as it is here now, if there is one (a transport building
    /// what it sends by id).
    pub fn sync_record(&self, kind: Kind, key: &str) -> Result<Option<Record>> {
        self.with(|c| {
            let modified: Option<i64> = c
                .prepare_cached("SELECT modified FROM sync_records WHERE kind = ?1 AND key = ?2")?
                .query_row(params![kind.as_str(), key], |r| r.get(0))
                .optional()?;
            match modified {
                Some(m) => record(c, kind, key, m),
                None => Ok(None),
            }
        })
    }

    /// These were sent. One changed again since (its clock moved on) stays
    /// pending.
    pub fn sync_mark_sent(&self, sent: &[Record]) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            {
                let mut stmt = tx.prepare_cached(
                    "UPDATE sync_records SET dirty = 0
                     WHERE kind = ?1 AND key = ?2 AND modified = ?3",
                )?;
                for r in sent {
                    stmt.execute(params![r.kind.as_str(), r.key, r.modified])?;
                }
            }
            tx.commit()
        })
    }

    /// Merges records from other devices (or the transport's copies of
    /// ours): each one newer than the record here replaces it. Where the
    /// one here wins, it is marked to be sent again.
    pub fn sync_apply(&self, records: &[Record]) -> Result<Applied> {
        let mut applied = Applied::default();
        self.with(|c| {
            let tx = c.transaction()?;
            for r in records {
                if !is_id(&r.key) {
                    log::warn!("sync: ignored a record with a bad id");
                    continue;
                }
                let local: Option<i64> = tx
                    .prepare_cached(
                        "SELECT modified FROM sync_records WHERE kind = ?1 AND key = ?2",
                    )?
                    .query_row(params![r.kind.as_str(), r.key], |row| row.get(0))
                    .optional()?;
                if let Some(mine) = local {
                    let ours_wins = if mine == r.modified {
                        match record(&tx, r.kind, &r.key, mine)? {
                            Some(ours) if ours.payload == r.payload => {
                                // The same record: nothing to send.
                                tx.prepare_cached(UPSERT_CLOCK)?.execute(params![
                                    r.kind.as_str(),
                                    r.key,
                                    mine,
                                    false
                                ])?;
                                continue;
                            }
                            Some(ours) => ours.payload > r.payload,
                            None => false,
                        }
                    } else {
                        mine > r.modified
                    };
                    if ours_wins {
                        tx.prepare_cached(
                            "UPDATE sync_records SET dirty = 1 WHERE kind = ?1 AND key = ?2",
                        )?
                        .execute(params![r.kind.as_str(), r.key])?;
                        continue;
                    }
                }
                let changed = match r.kind {
                    Kind::Subscription => match serde_json::from_str(&r.payload) {
                        Ok(s) => apply_subscription(&tx, &r.key, &s)?,
                        Err(e) => {
                            log::warn!("sync: bad payload for {}: {e}", r.id());
                            continue;
                        }
                    },
                    Kind::Video => match serde_json::from_str(&r.payload) {
                        Ok(v) => apply_video(&tx, &r.key, &v)?,
                        Err(e) => {
                            log::warn!("sync: bad payload for {}: {e}", r.id());
                            continue;
                        }
                    },
                };
                // The triggers just stamped it as a change made here: put
                // back the clock it came with.
                tx.prepare_cached(UPSERT_CLOCK)?.execute(params![
                    r.kind.as_str(),
                    r.key,
                    r.modified,
                    false
                ])?;
                if changed {
                    match r.kind {
                        Kind::Subscription => applied.subscriptions += 1,
                        Kind::Video => applied.videos += 1,
                    }
                }
            }
            tx.commit()
        })?;
        Ok(applied)
    }

    /// Everything here is to be sent again, including what was done before
    /// syncing existed (dated by when it happened, so a device with newer
    /// records wins). For a first sync, or when the transport's copies are
    /// gone (another account, a wiped server).
    ///
    /// On a first sync, reset *before* fetching: `sync_apply` takes each
    /// fetched record that matches or beats the one here off the pending
    /// list, so only what the server lacks or has older goes up. Resetting
    /// after the fetch would send everything just fetched back again.
    pub fn sync_reset(&self) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            tx.execute_batch(
                "INSERT INTO sync_records(kind, key, modified, dirty)
                    SELECT 'sub', id, max(coalesce(left_at, 0) * 1000, 1), 1 FROM channels
                    WHERE subscribed = 1 OR left_at IS NOT NULL
                    ON CONFLICT(kind, key) DO UPDATE SET dirty = 1;
                 INSERT INTO sync_records(kind, key, modified, dirty)
                    SELECT 'video', id,
                           max(max(coalesce(played_at, 0), coalesce(watched_at, 0)) * 1000, 1), 1
                    FROM videos
                    WHERE played_at IS NOT NULL OR watched_at IS NOT NULL OR resume_secs IS NOT NULL
                    ON CONFLICT(kind, key) DO UPDATE SET dirty = 1;
                 UPDATE sync_records SET dirty = 1;",
            )?;
            tx.commit()
        })
    }
}

/// The record for `key` as things are here, with clock `modified`. `None`
/// for a channel nothing is known about any more.
fn record(
    c: &Connection,
    kind: Kind,
    key: &str,
    modified: i64,
) -> rusqlite::Result<Option<Record>> {
    let payload = match kind {
        Kind::Subscription => {
            let sub = c
                .prepare_cached(
                    "SELECT subscribed, origin, left_at, title, avatar FROM channels WHERE id = ?1",
                )?
                .query_row([key], |r| {
                    Ok(Subscription {
                        subscribed: r.get(0)?,
                        origin: r.get(1)?,
                        left_at: r.get(2)?,
                        title: r.get(3)?,
                        avatar: r.get(4)?,
                    })
                })
                .optional()?;
            match sub {
                Some(s) => serde_json::to_string(&s),
                None => return Ok(None),
            }
        }
        Kind::Video => {
            let state = c
                .prepare_cached(
                    "SELECT watched_at, played_at, resume_secs, title, channel_id, channel_title,
                            published, duration_secs, live
                     FROM videos WHERE id = ?1",
                )?
                .query_row([key], |r| {
                    Ok(VideoState {
                        watched_at: r.get(0)?,
                        played_at: r.get(1)?,
                        resume_secs: r.get(2)?,
                        video: Some(VideoMeta {
                            title: r.get(3)?,
                            channel_id: r.get(4)?,
                            channel_title: r.get(5)?,
                            published: r.get(6)?,
                            duration_secs: r.get(7)?,
                            live: r.get(8)?,
                        }),
                    })
                })
                .optional()?;
            // A video pruned since it left History: still "taken out".
            let mut state = state.unwrap_or_default();
            if state.is_empty() {
                state.video = None;
            }
            serde_json::to_string(&state)
        }
    }
    .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    Ok(Some(Record {
        kind,
        key: key.to_string(),
        modified,
        payload,
    }))
}

/// Returns whether anything changed.
fn apply_subscription(c: &Connection, id: &str, s: &Subscription) -> rusqlite::Result<bool> {
    let subscriptions = FeedKind::Subscriptions.as_str();
    let origin = if s.origin.is_empty() {
        "local"
    } else {
        s.origin.as_str()
    };
    if s.subscribed {
        let changed = c
            .prepare_cached(
                "INSERT INTO channels(id, title, subscribed, origin, avatar) VALUES (?1, ?2, 1, ?3, ?4)
                 ON CONFLICT(id) DO UPDATE SET
                    title = CASE WHEN excluded.title != '' THEN excluded.title ELSE channels.title END,
                    avatar = coalesce(excluded.avatar, channels.avatar),
                    origin = excluded.origin,
                    subscribed = 1,
                    left_at = NULL
                 WHERE channels.subscribed = 0 OR channels.left_at IS NOT NULL
                    OR channels.origin != excluded.origin",
            )?
            .execute(params![id, s.title, origin, s.avatar])?
            > 0;
        c.prepare_cached(
            "INSERT OR IGNORE INTO feed_items(source, video_id)
             SELECT ?1, id FROM videos WHERE channel_id = ?2",
        )?
        .execute(params![subscriptions, id])?;
        Ok(changed)
    } else {
        let changed = if s.left_at.is_some() {
            // Left in yt-lite: remembered even for a channel unknown here, so
            // an import from YouTube doesn't bring it back.
            c.prepare_cached(
                "INSERT INTO channels(id, title, subscribed, origin, avatar, left_at)
                 VALUES (?1, ?2, 0, ?3, ?4, ?5)
                 ON CONFLICT(id) DO UPDATE SET
                    subscribed = 0, origin = excluded.origin, left_at = excluded.left_at
                 WHERE channels.subscribed = 1 OR channels.left_at IS NOT excluded.left_at",
            )?
            .execute(params![id, s.title, origin, s.avatar, s.left_at])?
        } else {
            c.prepare_cached("UPDATE channels SET subscribed = 0 WHERE id = ?1 AND subscribed = 1")?
                .execute([id])?
        } > 0;
        c.prepare_cached(
            "DELETE FROM feed_items WHERE source = ?1
               AND video_id IN (SELECT id FROM videos WHERE channel_id = ?2)",
        )?
        .execute(params![subscriptions, id])?;
        Ok(changed)
    }
}

/// Returns whether anything changed.
fn apply_video(c: &Connection, id: &str, v: &VideoState) -> rusqlite::Result<bool> {
    let known = c
        .prepare_cached("SELECT 1 FROM videos WHERE id = ?1")?
        .exists([id])?;
    if !known {
        let Some(meta) = v.video.as_ref().filter(|_| !v.is_empty()) else {
            // Nothing to show, or nothing to show it with.
            return Ok(false);
        };
        // Played or watched somewhere: not a Short (yt-lite never lists them).
        c.prepare_cached(
            "INSERT INTO videos(id, channel_id, channel_title, title, published, duration_secs,
                                live, short, first_seen)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8)",
        )?
        .execute(params![
            id,
            meta.channel_id,
            meta.channel_title,
            meta.title,
            meta.published,
            meta.duration_secs,
            meta.live,
            Utc::now().timestamp(),
        ])?;
    }
    let changed = c
        .prepare_cached(
            "UPDATE videos SET watched_at = ?2, played_at = ?3, resume_secs = ?4
             WHERE id = ?1
               AND (watched_at IS NOT ?2 OR played_at IS NOT ?3 OR resume_secs IS NOT ?4)",
        )?
        .execute(params![id, v.watched_at, v.played_at, v.resume_secs])?;
    Ok(changed > 0 || !known)
}

#[cfg(test)]
mod tests;

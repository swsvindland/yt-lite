//! SQLite cache: videos (with durations and Shorts verdicts, fetched once),
//! channels (your subscriptions, and what's known about channels feeds show),
//! per-source feed membership, local watched state and playback progress, and
//! downloads.

use std::path::Path;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};

use crate::feed::channels::ChannelStats;
use crate::feed::interest::Watched;
use crate::feed::{FeedItem, FeedKind, Retain};
use crate::progress::{Progress, WATCHED_ENOUGH};
use crate::shorts::{DurationInfo, LinkHint, Verdict};
use crate::youtube::api::{Subscription, VideoDetails};
use crate::youtube::channel::About;

/// Videos that `videos.list` never returned (deleted/private) are retried this
/// many times before the probe decides on its own.
pub const MAX_ENRICH_ATTEMPTS: i64 = 3;

pub mod sync;

#[derive(Clone)]
pub struct Db {
    conn: Arc<Mutex<Connection>>,
    sync: sync::Notifier,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VideoRow {
    pub id: String,
    pub title: String,
    pub channel_id: String,
    pub channel_title: String,
    pub published: i64,
    pub duration_secs: Option<u32>,
    pub live: bool,
    pub watched: bool,
    /// Fraction played (0–1) if it was stopped partway, for a progress bar.
    pub progress: Option<f64>,
    /// When it was last played or marked watched (unix seconds).
    pub last_played: Option<i64>,
    pub offline: Offline,
}

/// Whether a video is (being) downloaded, as lists show it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Offline {
    #[default]
    No,
    /// The user asked for it; it's waiting or downloading.
    Queued,
    /// The user asked for it, and it failed (see the download's error).
    Failed,
    /// Downloaded because the user asked: kept until they remove it.
    Saved,
    /// A smart download: kept while it's likely to be watched.
    Smart,
}

/// A download's state (`downloads.state`: 0 to 3, in this order).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadState {
    /// Waiting, or partly downloaded.
    Queued,
    Done,
    /// Gave up (see `error`); the user can retry.
    Failed,
    /// The user removed it: smart downloads leave it alone from now on.
    Removed,
}

impl DownloadState {
    fn from_db(v: i64) -> Self {
        match v {
            1 => DownloadState::Done,
            2 => DownloadState::Failed,
            3 => DownloadState::Removed,
            _ => DownloadState::Queued,
        }
    }
}

/// A row of `downloads`, with its video.
#[derive(Clone, Debug, PartialEq)]
pub struct DownloadRow {
    pub video: VideoRow,
    /// A smart download (the app picked it), not one the user asked for.
    pub smart: bool,
    pub state: DownloadState,
    pub audio_only: bool,
    pub max_height: u32,
    /// Size on disk once done.
    pub bytes: u64,
    /// File name in the downloads folder once done.
    pub file: Option<String>,
    /// What's being fetched (`itag:length` per stream), so a resumed
    /// download continues the same streams.
    pub streams: Option<String>,
    pub requested_at: i64,
    pub completed_at: Option<i64>,
    pub attempts: u32,
    pub error: Option<String>,
}

/// What [`Db::finish_download`] did.
#[derive(Clone, Debug, PartialEq)]
pub enum Finish {
    /// `replaced`: the file it replaces, to delete (an audio-only download
    /// that now has the picture too).
    Done { replaced: Option<String> },
    /// The download was removed meanwhile.
    Gone,
}

/// A video smart downloads might fetch, in priority order.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub id: String,
    pub duration_secs: u32,
}

/// How many of each kind of candidate smart downloads consider.
#[derive(Clone, Copy, Debug)]
pub struct CandidateLimits {
    pub in_progress: u32,
    /// Only ones played in the last so many days.
    pub in_progress_days: u32,
    pub subscriptions: u32,
    pub for_you: u32,
    /// Subscription uploads older than this are left out.
    pub max_age_days: u32,
}

/// A video awaiting a Shorts verdict.
#[derive(Clone, Debug)]
pub struct Unclassified {
    pub id: String,
    pub link_hint: LinkHint,
    pub duration: Option<DurationInfo>,
    pub enrich_attempts: i64,
}

#[derive(Clone, Copy, Debug)]
pub struct FeedQuery {
    pub kind: FeedKind,
    pub max_age_days: u32,
    pub limit: u32,
    pub hide_watched: bool,
    /// Leave out channels that look mass-produced ([`ChannelRow::low_effort`]),
    /// unless you subscribe to them.
    pub hide_low_effort: bool,
}

/// A channel: one you subscribe to, or one a feed showed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChannelRow {
    pub id: String,
    pub title: String,
    pub handle: Option<String>,
    pub avatar: Option<String>,
    pub subscribers: Option<u64>,
    pub video_count: Option<u64>,
    /// When the channel was created (unix seconds).
    pub joined: Option<i64>,
    pub subscribed: bool,
    /// Looks mass-produced (`feed::channels::low_effort`).
    pub low_effort: bool,
}

/// What [`Db::import_subscriptions`] changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Imported {
    pub added: usize,
    pub removed: usize,
}

/// The `VideoRow` columns of `videos v` (joined with [`DOWNLOADS_JOIN`]),
/// in [`video_row`]'s order.
const VIDEO_COLUMNS: &str = "v.id, v.title, v.channel_title, v.published, v.duration_secs, v.live,
    v.watched_at IS NOT NULL,
    CASE WHEN v.duration_secs > 0 THEN min(v.resume_secs / v.duration_secs, 1.0) END,
    nullif(max(coalesce(v.played_at, 0), coalesce(v.watched_at, 0)), 0),
    CASE WHEN d.state = 1 THEN CASE WHEN d.smart THEN 4 ELSE 3 END
         WHEN d.smart = 0 AND d.state = 0 THEN 1
         WHEN d.smart = 0 AND d.state = 2 THEN 2
         ELSE 0 END,
    v.channel_id";

/// Channels hidden by `hide_low_effort`: mass-produced ones you don't
/// subscribe to.
const LOW_EFFORT_CHANNELS: &str = "SELECT id FROM channels WHERE low_effort = 1 AND subscribed = 0";

/// Every query listing [`VIDEO_COLUMNS`] needs this after `videos v`.
const DOWNLOADS_JOIN: &str = "LEFT JOIN downloads d ON d.video_id = v.id";

/// The [`DownloadRow`] columns after [`VIDEO_COLUMNS`].
const DOWNLOAD_COLUMNS: &str = "d.smart, d.state, d.audio_only, d.max_height, d.bytes, d.file,
    d.streams, d.requested_at, d.completed_at, d.attempts, d.error";

fn video_row(r: &rusqlite::Row) -> rusqlite::Result<VideoRow> {
    Ok(VideoRow {
        id: r.get(0)?,
        title: r.get(1)?,
        channel_id: r.get(10)?,
        channel_title: r.get(2)?,
        published: r.get(3)?,
        duration_secs: r.get(4)?,
        live: r.get(5)?,
        watched: r.get(6)?,
        progress: r.get(7)?,
        last_played: r.get(8)?,
        offline: match r.get::<_, i64>(9)? {
            1 => Offline::Queued,
            2 => Offline::Failed,
            3 => Offline::Saved,
            4 => Offline::Smart,
            _ => Offline::No,
        },
    })
}

fn download_row(r: &rusqlite::Row) -> rusqlite::Result<DownloadRow> {
    Ok(DownloadRow {
        video: video_row(r)?,
        smart: r.get(11)?,
        state: DownloadState::from_db(r.get(12)?),
        audio_only: r.get(13)?,
        max_height: r.get(14)?,
        bytes: r.get::<_, i64>(15)?.max(0) as u64,
        file: r.get(16)?,
        streams: r.get(17)?,
        requested_at: r.get(18)?,
        completed_at: r.get(19)?,
        attempts: r.get(20)?,
        error: r.get(21)?,
    })
}

const CHANNEL_COLUMNS: &str =
    "id, title, handle, avatar, subscribers, video_count, joined, subscribed, low_effort";

fn channel_row(r: &rusqlite::Row) -> rusqlite::Result<ChannelRow> {
    Ok(ChannelRow {
        id: r.get(0)?,
        title: r.get(1)?,
        handle: r.get(2)?,
        avatar: r.get(3)?,
        subscribers: r.get::<_, Option<i64>>(4)?.map(|n| n.max(0) as u64),
        video_count: r.get::<_, Option<i64>>(5)?.map(|n| n.max(0) as u64),
        joined: r.get(6)?,
        subscribed: r.get(7)?,
        low_effort: r.get(8)?,
    })
}

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS videos (
    id              TEXT PRIMARY KEY,
    channel_id      TEXT NOT NULL,
    channel_title   TEXT NOT NULL,
    title           TEXT NOT NULL,
    published       INTEGER NOT NULL,
    link_hint       INTEGER NOT NULL DEFAULT 0,
    duration_secs   INTEGER,
    live            INTEGER NOT NULL DEFAULT 0,
    enrich_attempts INTEGER NOT NULL DEFAULT 0,
    short           INTEGER,
    watched_at      INTEGER,
    first_seen      INTEGER NOT NULL,
    played_at       INTEGER,
    resume_secs     REAL
);
CREATE INDEX IF NOT EXISTS videos_published ON videos(published DESC);
CREATE INDEX IF NOT EXISTS videos_unclassified ON videos(short) WHERE short IS NULL;

-- Subscriptions live here: yt-lite's list is the one that counts. Signed in,
-- each refresh imports YouTube's (origin 'youtube'); unsubscribing in yt-lite
-- sets left_at so imports don't bring the channel back. Channels feeds show
-- are kept too (subscribed 0), with what their About panel says.
CREATE TABLE IF NOT EXISTS channels (
    id          TEXT PRIMARY KEY,
    title       TEXT NOT NULL,
    subscribed  INTEGER NOT NULL DEFAULT 1,
    origin      TEXT NOT NULL DEFAULT 'youtube',
    left_at     INTEGER,
    avatar      TEXT,
    handle      TEXT,
    joined      INTEGER,
    subscribers INTEGER,
    video_count INTEGER,
    stats_at    INTEGER,
    low_effort  INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS feed_items (
    source    TEXT NOT NULL,
    video_id  TEXT NOT NULL,
    position  INTEGER,
    PRIMARY KEY (source, video_id)
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

-- Videos downloaded for offline playback (see DownloadRow), and ones the
-- user removed (state 3), which smart downloads leave alone.
CREATE TABLE IF NOT EXISTS downloads (
    video_id     TEXT PRIMARY KEY,
    smart        INTEGER NOT NULL,
    state        INTEGER NOT NULL,
    audio_only   INTEGER NOT NULL,
    max_height   INTEGER NOT NULL,
    bytes        INTEGER NOT NULL DEFAULT 0,
    file         TEXT,
    streams      TEXT,
    requested_at INTEGER NOT NULL,
    completed_at INTEGER,
    attempts     INTEGER NOT NULL DEFAULT 0,
    error        TEXT
);
"#;

/// What other devices get (see `sync`): one record per channel you
/// subscribe to or left, and per video you played, watched or stopped
/// partway. `modified`: when it last changed, in ms, here or on the device
/// it came from; `dirty`: changed here and not yet confirmed sent. A rowid
/// table, so SQLite's update hook sees it.
///
/// The triggers keep it current whatever writes the state (the app, a
/// YouTube import, History): only real changes count. Applying a record
/// from another device fires them too, and then puts back that record's
/// clock (`sync::apply`).
const SYNC_SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS sync_records (
    kind     TEXT NOT NULL,
    key      TEXT NOT NULL,
    modified INTEGER NOT NULL,
    dirty    INTEGER NOT NULL,
    UNIQUE (kind, key)
);
CREATE INDEX IF NOT EXISTS sync_dirty ON sync_records(dirty) WHERE dirty = 1;

CREATE TRIGGER IF NOT EXISTS sync_video_changed
AFTER UPDATE OF watched_at, played_at, resume_secs ON videos
WHEN old.watched_at IS NOT new.watched_at
  OR old.played_at IS NOT new.played_at
  OR old.resume_secs IS NOT new.resume_secs
BEGIN
    INSERT INTO sync_records(kind, key, modified, dirty)
    VALUES ('video', new.id, CAST((julianday('now') - 2440587.5) * 86400000.0 AS INTEGER), 1)
    ON CONFLICT(kind, key) DO UPDATE SET
        modified = max(excluded.modified, sync_records.modified + 1), dirty = 1;
END;

CREATE TRIGGER IF NOT EXISTS sync_channel_added
AFTER INSERT ON channels
WHEN new.subscribed = 1 OR new.left_at IS NOT NULL
BEGIN
    INSERT INTO sync_records(kind, key, modified, dirty)
    VALUES ('sub', new.id, CAST((julianday('now') - 2440587.5) * 86400000.0 AS INTEGER), 1)
    ON CONFLICT(kind, key) DO UPDATE SET
        modified = max(excluded.modified, sync_records.modified + 1), dirty = 1;
END;

CREATE TRIGGER IF NOT EXISTS sync_channel_changed
AFTER UPDATE OF subscribed, left_at ON channels
WHEN old.subscribed IS NOT new.subscribed OR old.left_at IS NOT new.left_at
BEGIN
    INSERT INTO sync_records(kind, key, modified, dirty)
    VALUES ('sub', new.id, CAST((julianday('now') - 2440587.5) * 86400000.0 AS INTEGER), 1)
    ON CONFLICT(kind, key) DO UPDATE SET
        modified = max(excluded.modified, sync_records.modified + 1), dirty = 1;
END;
"#;

/// Upgrades databases created by older builds.
fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    add_column(conn, "feed_items", "position", "INTEGER")?;
    if add_column(conn, "videos", "played_at", "INTEGER")? {
        // Older builds marked videos watched as soon as they started playing.
        conn.execute_batch("UPDATE videos SET played_at = watched_at")?;
    }
    add_column(conn, "videos", "resume_secs", "REAL")?;
    for (column, decl) in [
        ("origin", "TEXT NOT NULL DEFAULT 'youtube'"),
        ("left_at", "INTEGER"),
        ("avatar", "TEXT"),
        ("handle", "TEXT"),
        ("joined", "INTEGER"),
        ("subscribers", "INTEGER"),
        ("video_count", "INTEGER"),
        ("stats_at", "INTEGER"),
        ("low_effort", "INTEGER NOT NULL DEFAULT 0"),
    ] {
        add_column(conn, "channels", column, decl)?;
    }
    // History, For you's seeds and its played filter, without scanning every
    // video ever listed. Created here, not in SCHEMA: older tables only get
    // `played_at` above. The expression and condition must match the queries.
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS videos_history
            ON videos(max(coalesce(played_at, 0), coalesce(watched_at, 0)) DESC)
            WHERE played_at IS NOT NULL OR watched_at IS NOT NULL",
    )?;
    // Builds up to 9 kept a session YouTube had stopped serving, and gave up
    // on every smart download it refused: for weeks, all of them.
    let first_time = conn.execute(
        "INSERT OR IGNORE INTO meta(key, value) VALUES ('refused_downloads_retried', '1')",
        [],
    )? > 0;
    if first_time {
        conn.execute(
            "DELETE FROM downloads
             WHERE smart = 1 AND state = 2 AND error LIKE 'YouTube refused the download%'",
            [],
        )?;
    }
    Ok(())
}

/// Adds a column the table was created without. Returns whether it did.
fn add_column(conn: &Connection, table: &str, column: &str, decl: &str) -> rusqlite::Result<bool> {
    let exists = conn
        .prepare(&format!(
            "SELECT 1 FROM pragma_table_info('{table}') WHERE name = ?1"
        ))?
        .exists([column])?;
    if !exists {
        conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {decl}"))?;
    }
    Ok(!exists)
}

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        Self::init(Connection::open(path)?)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        // Keep SQLite's page cache small (~2 MB); this is a memory-budgeted app.
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA cache_size=-2000;",
        )?;
        conn.execute_batch(SCHEMA)?;
        migrate(&conn)?;
        // After `migrate`: the triggers name columns older tables gain there.
        conn.execute_batch(SYNC_SCHEMA)?;
        // The lists reload and progress is saved often: keep their statements
        // compiled (rusqlite's default of 16 is fewer than this module uses).
        conn.set_prepared_statement_cache_capacity(48);
        let sync = sync::Notifier::default();
        sync.watch(&conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            sync,
        })
    }

    fn with<R>(&self, f: impl FnOnce(&mut Connection) -> rusqlite::Result<R>) -> Result<R> {
        let result = {
            let mut conn = self.conn.lock().unwrap();
            f(&mut conn)
        };
        // Outside the lock: the listener may well call back in.
        self.sync.notify_if_changed();
        Ok(result?)
    }

    pub fn meta_get(&self, key: &str) -> Result<Option<String>> {
        self.with(|c| {
            c.query_row("SELECT value FROM meta WHERE key=?1", [key], |r| r.get(0))
                .optional()
        })
    }

    pub fn meta_set(&self, key: &str, value: &str) -> Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO meta(key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                [key, value],
            )
            .map(drop)
        })
    }

    /// Merges YouTube's subscription list into yt-lite's: channels new there
    /// are added (unless you unsubscribed from them in yt-lite), and ones
    /// imported earlier that are gone from it are dropped. Channels you
    /// subscribed to in yt-lite stay either way.
    pub fn import_subscriptions(&self, subs: &[Subscription]) -> Result<Imported> {
        let now = Utc::now().timestamp();
        self.with(|c| {
            let tx = c.transaction()?;
            let before: i64 =
                tx.query_row("SELECT count(*) FROM channels WHERE subscribed=1", [], |r| r.get(0))?;
            tx.execute("CREATE TEMP TABLE IF NOT EXISTS keep_ids(id TEXT PRIMARY KEY)", [])?;
            tx.execute("DELETE FROM keep_ids", [])?;
            {
                // SET expressions see the row as it was.
                let mut upsert = tx.prepare(
                    "INSERT INTO channels(id, title, subscribed, origin, avatar) VALUES (?1, ?2, 1, 'youtube', ?3)
                     ON CONFLICT(id) DO UPDATE SET
                        title=excluded.title,
                        avatar=coalesce(excluded.avatar, channels.avatar),
                        subscribed=CASE WHEN channels.left_at IS NULL THEN 1 ELSE channels.subscribed END,
                        origin=CASE WHEN channels.subscribed=0 AND channels.left_at IS NULL
                                    THEN 'youtube' ELSE channels.origin END",
                )?;
                let mut keep = tx.prepare("INSERT OR IGNORE INTO keep_ids(id) VALUES (?1)")?;
                for s in subs {
                    upsert.execute(params![s.channel_id, s.title, s.avatar])?;
                    keep.execute([&s.channel_id])?;
                }
            }
            let removed = tx.execute(
                "UPDATE channels SET subscribed=0
                 WHERE subscribed=1 AND origin='youtube' AND id NOT IN (SELECT id FROM keep_ids)",
                [],
            )?;
            let after: i64 =
                tx.query_row("SELECT count(*) FROM channels WHERE subscribed=1", [], |r| r.get(0))?;
            tx.execute(
                "INSERT INTO meta(key, value) VALUES ('subscriptions_imported', ?1)
                 ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                [now.to_string()],
            )?;
            tx.commit()?;
            Ok(Imported {
                added: (after + removed as i64 - before).max(0) as usize,
                removed,
            })
        })
    }

    /// Subscribes in yt-lite. Videos of the channel already known (its page
    /// was just open) show in Subscriptions right away; the next refresh
    /// fetches the rest.
    pub fn subscribe(&self, id: &str, title: &str, avatar: Option<&str>) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            tx.execute(
                "INSERT INTO channels(id, title, subscribed, origin, avatar) VALUES (?1, ?2, 1, 'local', ?3)
                 ON CONFLICT(id) DO UPDATE SET
                    title=CASE WHEN excluded.title != '' THEN excluded.title ELSE channels.title END,
                    avatar=coalesce(excluded.avatar, channels.avatar),
                    origin=CASE WHEN channels.subscribed=1 THEN channels.origin ELSE 'local' END,
                    subscribed=1,
                    left_at=NULL",
                params![id, title, avatar],
            )?;
            tx.execute(
                "INSERT OR IGNORE INTO feed_items(source, video_id)
                 SELECT ?1, id FROM videos WHERE channel_id=?2",
                params![FeedKind::Subscriptions.as_str(), id],
            )?;
            tx.commit()
        })
    }

    /// Unsubscribes in yt-lite (imports from YouTube leave it that way), and
    /// takes its videos out of Subscriptions.
    pub fn unsubscribe(&self, id: &str) -> Result<()> {
        let now = Utc::now().timestamp();
        self.with(|c| {
            let tx = c.transaction()?;
            tx.execute(
                "UPDATE channels SET subscribed=0, left_at=?2 WHERE id=?1",
                params![id, now],
            )?;
            tx.execute(
                "DELETE FROM feed_items WHERE source=?1
                   AND video_id IN (SELECT id FROM videos WHERE channel_id=?2)",
                params![FeedKind::Subscriptions.as_str(), id],
            )?;
            tx.commit()
        })
    }

    pub fn subscribed_channels(&self) -> Result<Vec<Subscription>> {
        self.with(|c| {
            let mut stmt = c.prepare(
                "SELECT id, title, avatar FROM channels WHERE subscribed=1 ORDER BY title COLLATE NOCASE",
            )?;
            stmt.query_map([], |r| {
                Ok(Subscription {
                    channel_id: r.get(0)?,
                    title: r.get(1)?,
                    avatar: r.get(2)?,
                })
            })?
            .collect()
        })
    }

    /// The channels you subscribe to, by name.
    pub fn subscription_list(&self) -> Result<Vec<ChannelRow>> {
        self.with(|c| {
            let mut stmt = c.prepare(&format!(
                "SELECT {CHANNEL_COLUMNS} FROM channels WHERE subscribed=1 ORDER BY title COLLATE NOCASE"
            ))?;
            stmt.query_map([], channel_row)?.collect()
        })
    }

    pub fn channel(&self, id: &str) -> Result<Option<ChannelRow>> {
        self.with(|c| {
            c.query_row(
                &format!("SELECT {CHANNEL_COLUMNS} FROM channels WHERE id=?1"),
                [id],
                channel_row,
            )
            .optional()
        })
    }

    /// Of `ids`, the channels whose About panel hasn't been read since
    /// `since` (unix seconds), in the same order.
    pub fn channels_needing_stats(&self, ids: &[&str], since: i64) -> Result<Vec<String>> {
        self.with(|c| {
            let mut fresh =
                c.prepare_cached("SELECT 1 FROM channels WHERE id=?1 AND stats_at >= ?2")?;
            let mut out = Vec::new();
            for id in ids {
                if !fresh.exists(params![id, since])? {
                    out.push(id.to_string());
                }
            }
            Ok(out)
        })
    }

    /// Stores what a channel's About panel says (`None`: it has none, e.g.
    /// it was terminated), and whether that looks mass-produced. `title`
    /// names a channel seen for the first time.
    pub fn store_channel_stats(
        &self,
        id: &str,
        title: &str,
        about: Option<&About>,
        low_effort: bool,
    ) -> Result<()> {
        let now = Utc::now().timestamp();
        let a = about.cloned().unwrap_or_default();
        self.with(|c| {
            c.prepare_cached(
                "INSERT INTO channels(id, title, subscribed, handle, joined, subscribers, video_count,
                                      stats_at, low_effort)
                 VALUES (?1, ?2, 0, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(id) DO UPDATE SET
                    title=CASE WHEN channels.title = '' THEN excluded.title ELSE channels.title END,
                    handle=coalesce(excluded.handle, channels.handle),
                    joined=excluded.joined,
                    subscribers=excluded.subscribers,
                    video_count=excluded.video_count,
                    stats_at=excluded.stats_at,
                    low_effort=excluded.low_effort",
            )?
            .execute(params![
                id,
                title,
                a.handle,
                a.joined,
                a.subscribers.map(|n| n as i64),
                a.videos.map(|n| n as i64),
                now,
                low_effort
            ])
            .map(drop)
        })
    }

    /// Updates a known channel's title and avatar (its page was opened).
    pub fn update_channel_header(&self, id: &str, title: &str, avatar: Option<&str>) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE channels SET
                    title=CASE WHEN ?2 != '' THEN ?2 ELSE title END,
                    avatar=coalesce(?3, avatar)
                 WHERE id=?1",
                params![id, title, avatar],
            )
            .map(drop)
        })
    }

    /// What's known about each of `ids` that has been vetted.
    pub fn channel_stats(
        &self,
        ids: &[&str],
    ) -> Result<std::collections::HashMap<String, ChannelStats>> {
        self.with(|c| {
            let mut stmt = c.prepare_cached(
                "SELECT joined, subscribers, video_count FROM channels WHERE id=?1 AND stats_at IS NOT NULL",
            )?;
            let mut out = std::collections::HashMap::new();
            for id in ids {
                let stats = stmt
                    .query_row([id], |r| {
                        Ok(ChannelStats {
                            joined: r.get(0)?,
                            subscribers: r.get::<_, Option<i64>>(1)?.map(|n| n.max(0) as u64),
                            videos: r.get::<_, Option<i64>>(2)?.map(|n| n.max(0) as u64),
                        })
                    })
                    .optional()?;
                if let Some(stats) = stats {
                    out.insert(id.to_string(), stats);
                }
            }
            Ok(out)
        })
    }

    /// Inserts new videos and refreshes titles of known ones. Durations and
    /// verdicts already cached are kept. Membership in `kind` is pruned
    /// according to `retain`.
    pub fn upsert_items(
        &self,
        kind: FeedKind,
        items: &[FeedItem],
        retain: &Retain,
    ) -> Result<usize> {
        let now = Utc::now().timestamp();
        self.with(|c| {
            let tx = c.transaction()?;
            let mut inserted = 0;
            {
                // Listings that show an exact publish date (RSS) win over
                // ones that only say "3y ago" (related videos).
                let mut ins = tx.prepare(
                    "INSERT INTO videos(id, channel_id, channel_title, title, published, link_hint,
                                        duration_secs, live, first_seen)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                     ON CONFLICT(id) DO UPDATE SET
                        title=excluded.title,
                        channel_title=excluded.channel_title,
                        channel_id=CASE WHEN excluded.channel_id != '' THEN excluded.channel_id ELSE videos.channel_id END,
                        link_hint=CASE WHEN excluded.link_hint != 0 THEN excluded.link_hint ELSE videos.link_hint END,
                        duration_secs=COALESCE(videos.duration_secs, excluded.duration_secs),
                        live=CASE WHEN videos.duration_secs IS NULL THEN excluded.live ELSE videos.live END",
                )?;
                // A /shorts/ link is definitive even if an earlier probe said otherwise.
                let mut mark_short = tx.prepare("UPDATE videos SET short=1 WHERE id=?1 AND ?2=1")?;
                let mut member = tx.prepare(
                    "INSERT INTO feed_items(source, video_id, position) VALUES (?1, ?2, ?3)
                     ON CONFLICT(source, video_id) DO UPDATE SET position=excluded.position",
                )?;
                let ordered = matches!(retain, Retain::OnlyFetched);
                for (ix, it) in items.iter().enumerate() {
                    inserted += ins.execute(params![
                        it.video_id,
                        it.channel_id,
                        it.channel_title,
                        it.title,
                        it.published.timestamp(),
                        it.link_hint.as_db(),
                        it.duration.map(|d| d.secs),
                        it.duration.is_some_and(|d| d.live_or_upcoming),
                        now
                    ])?;
                    mark_short.execute(params![it.video_id, it.link_hint.as_db()])?;
                    member.execute(params![kind.as_str(), it.video_id, ordered.then_some(ix as i64)])?;
                }
            }
            tx.execute("CREATE TEMP TABLE IF NOT EXISTS keep_ids(id TEXT PRIMARY KEY)", [])?;
            tx.execute("DELETE FROM keep_ids", [])?;
            let (keep, prune_sql): (Vec<&str>, &str) = match retain {
                Retain::Channels(chs) => (
                    chs.iter().map(String::as_str).collect(),
                    "DELETE FROM feed_items WHERE source=?1 AND video_id IN (
                        SELECT id FROM videos WHERE channel_id NOT IN (SELECT id FROM keep_ids))",
                ),
                Retain::OnlyFetched => (
                    items.iter().map(|i| i.video_id.as_str()).collect(),
                    "DELETE FROM feed_items WHERE source=?1 AND video_id NOT IN (SELECT id FROM keep_ids)",
                ),
            };
            {
                let mut k = tx.prepare("INSERT OR IGNORE INTO keep_ids(id) VALUES (?1)")?;
                for id in keep {
                    k.execute([id])?;
                }
            }
            tx.execute(prune_sql, [kind.as_str()])?;
            tx.commit()?;
            Ok(inserted)
        })
    }

    /// Ids needing `videos.list`: no duration (Shorts can do without), plus
    /// recent live/upcoming videos whose duration will change.
    pub fn ids_needing_details(&self, limit: u32) -> Result<Vec<String>> {
        let recent = Utc::now().timestamp() - 7 * 86_400;
        self.with(|c| {
            let mut stmt = c.prepare(
                "SELECT id FROM videos
                 WHERE (short IS NOT 1 AND duration_secs IS NULL AND link_hint != 1 AND enrich_attempts < ?1)
                    OR (live = 1 AND published > ?2)
                 ORDER BY published DESC LIMIT ?3",
            )?;
            stmt.query_map(params![MAX_ENRICH_ATTEMPTS, recent, limit], |r| r.get(0))?
                .collect()
        })
    }

    /// Stores durations; ids requested but not returned get an attempt counted.
    pub fn store_details(&self, requested: &[&str], details: &[VideoDetails]) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            {
                let mut miss = tx.prepare(
                    "UPDATE videos SET enrich_attempts = enrich_attempts + 1 WHERE id=?1",
                )?;
                for id in requested {
                    if !details.iter().any(|d| d.id == *id) {
                        miss.execute([id])?;
                    }
                }
                let mut set =
                    tx.prepare("UPDATE videos SET duration_secs=?2, live=?3 WHERE id=?1")?;
                for d in details {
                    set.execute(params![d.id, d.duration.secs, d.duration.live_or_upcoming])?;
                }
            }
            tx.commit()
        })
    }

    pub fn unclassified(&self, limit: u32) -> Result<Vec<Unclassified>> {
        self.with(|c| {
            let mut stmt = c.prepare(
                "SELECT id, link_hint, duration_secs, live, enrich_attempts FROM videos
                 WHERE short IS NULL ORDER BY published DESC LIMIT ?1",
            )?;
            stmt.query_map([limit], |r| {
                let secs: Option<u32> = r.get(2)?;
                let live: bool = r.get(3)?;
                Ok(Unclassified {
                    id: r.get(0)?,
                    link_hint: LinkHint::from_db(r.get(1)?),
                    duration: secs.map(|secs| DurationInfo {
                        secs,
                        live_or_upcoming: live,
                    }),
                    enrich_attempts: r.get(4)?,
                })
            })?
            .collect()
        })
    }

    pub fn set_verdicts(&self, verdicts: &[(String, Verdict)]) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            {
                let mut stmt = tx.prepare("UPDATE videos SET short=?2 WHERE id=?1")?;
                for (id, v) in verdicts {
                    stmt.execute(params![id, v.as_db()])?;
                }
            }
            tx.commit()
        })
    }

    /// The displayable feed: only videos with a cached NotShort verdict.
    /// Ordered feeds (For you) keep their fetched order and ignore
    /// `max_age_days`; others are newest first.
    pub fn feed(&self, q: FeedQuery) -> Result<Vec<VideoRow>> {
        let cutoff = Utc::now().timestamp() - i64::from(q.max_age_days) * 86_400;
        self.with(|c| {
            let mut stmt = c.prepare_cached(&format!(
                "SELECT {VIDEO_COLUMNS}
                 FROM feed_items f JOIN videos v ON v.id = f.video_id {DOWNLOADS_JOIN}
                 WHERE f.source = ?1 AND v.short = 0
                   AND (f.position IS NOT NULL OR v.published >= ?2)
                   AND (?3 = 0 OR v.watched_at IS NULL)
                   AND (?5 = 0 OR v.channel_id NOT IN ({LOW_EFFORT_CHANNELS}))
                 ORDER BY f.position ASC NULLS LAST, v.published DESC
                 LIMIT ?4"
            ))?;
            stmt.query_map(
                params![
                    q.kind.as_str(),
                    cutoff,
                    q.hide_watched,
                    q.limit,
                    q.hide_low_effort
                ],
                video_row,
            )?
            .collect()
        })
    }

    /// `ids` that are known not to be Shorts, in the same order (a channel's
    /// pages, which the app keeps).
    pub fn videos_by_ids(&self, ids: &[String]) -> Result<Vec<VideoRow>> {
        let json = serde_json::to_string(ids)?;
        let mut rows = self.with(|c| {
            let mut stmt = c.prepare_cached(&format!(
                "SELECT {VIDEO_COLUMNS} FROM videos v {DOWNLOADS_JOIN}
                 WHERE v.id IN (SELECT value FROM json_each(?1)) AND v.short = 0"
            ))?;
            stmt.query_map([json], video_row)?
                .collect::<rusqlite::Result<Vec<_>>>()
        })?;
        let order: std::collections::HashMap<&str, usize> = ids
            .iter()
            .enumerate()
            .map(|(i, id)| (id.as_str(), i))
            .collect();
        rows.sort_by_key(|r| order.get(r.id.as_str()).copied().unwrap_or(usize::MAX));
        Ok(rows)
    }

    /// Those of `ids` that [`FeedQuery::hide_low_effort`] leaves out of a feed.
    pub fn low_effort_videos(&self, ids: &[String]) -> Result<Vec<String>> {
        let json = serde_json::to_string(ids)?;
        self.with(|c| {
            let mut stmt = c.prepare_cached(&format!(
                "SELECT id FROM videos
                 WHERE id IN (SELECT value FROM json_each(?1))
                   AND channel_id IN ({LOW_EFFORT_CHANNELS})"
            ))?;
            stmt.query_map([json], |r| r.get(0))?.collect()
        })
    }

    /// Videos played or marked watched, most recent first.
    pub fn history(&self, limit: u32) -> Result<Vec<VideoRow>> {
        self.with(|c| {
            let mut stmt = c.prepare_cached(&format!(
                "SELECT {VIDEO_COLUMNS} FROM videos v {DOWNLOADS_JOIN}
                 WHERE v.played_at IS NOT NULL OR v.watched_at IS NOT NULL
                 ORDER BY max(coalesce(v.played_at, 0), coalesce(v.watched_at, 0)) DESC
                 LIMIT ?1"
            ))?;
            stmt.query_map([limit], video_row)?.collect()
        })
    }

    /// Takes a video out of History: it's no longer played or watched, and
    /// its resume point is gone.
    pub fn remove_from_history(&self, id: &str) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE videos SET played_at=NULL, watched_at=NULL, resume_secs=NULL WHERE id=?1",
                [id],
            )
            .map(drop)
        })
    }

    /// Empties History (and with it watched marks and resume points).
    pub fn clear_history(&self) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE videos SET played_at=NULL, watched_at=NULL, resume_secs=NULL
                 WHERE played_at IS NOT NULL OR watched_at IS NOT NULL OR resume_secs IS NOT NULL",
                [],
            )
            .map(drop)
        })
    }

    /// What you played or marked watched, most recent first: what For you
    /// learns your taste from.
    pub fn watch_history(&self, limit: u32) -> Result<Vec<Watched>> {
        self.with(|c| {
            let mut stmt = c.prepare_cached(
                "SELECT id, channel_id, channel_title,
                        max(coalesce(played_at, 0), coalesce(watched_at, 0)),
                        played_at IS NOT NULL, watched_at IS NOT NULL, resume_secs, duration_secs
                 FROM videos WHERE played_at IS NOT NULL OR watched_at IS NOT NULL
                 ORDER BY max(coalesce(played_at, 0), coalesce(watched_at, 0)) DESC LIMIT ?1",
            )?;
            stmt.query_map([limit], |r| {
                Ok(Watched {
                    id: r.get(0)?,
                    channel_id: r.get(1)?,
                    channel_title: r.get(2)?,
                    at: r.get(3)?,
                    played: r.get(4)?,
                    finished: r.get(5)?,
                    resume_secs: r.get(6)?,
                    duration_secs: r.get(7)?,
                })
            })?
            .collect()
        })
    }

    /// Most recently played or watched video ids.
    pub fn recently_played(&self, limit: u32) -> Result<Vec<String>> {
        self.with(|c| {
            let mut stmt = c.prepare_cached(
                "SELECT id FROM videos WHERE played_at IS NOT NULL OR watched_at IS NOT NULL
                 ORDER BY max(coalesce(played_at, 0), coalesce(watched_at, 0)) DESC LIMIT ?1",
            )?;
            stmt.query_map([limit], |r| r.get(0))?.collect()
        })
    }

    /// Newest displayable videos of a feed (fallback seeds).
    pub fn newest_in_feed(&self, kind: FeedKind, limit: u32) -> Result<Vec<String>> {
        self.with(|c| {
            let mut stmt = c.prepare_cached(
                "SELECT v.id FROM feed_items f JOIN videos v ON v.id = f.video_id
                 WHERE f.source = ?1 AND v.short = 0 ORDER BY v.published DESC LIMIT ?2",
            )?;
            stmt.query_map(params![kind.as_str(), limit], |r| r.get(0))?
                .collect()
        })
    }

    /// Videos played or marked watched (For you leaves them out).
    pub fn played_ids(&self) -> Result<std::collections::HashSet<String>> {
        self.with(|c| {
            let mut stmt = c.prepare_cached(
                "SELECT id FROM videos WHERE played_at IS NOT NULL OR watched_at IS NOT NULL",
            )?;
            stmt.query_map([], |r| r.get(0))?.collect()
        })
    }

    /// Marking watched or unwatched also forgets the resume point.
    pub fn set_watched(&self, id: &str, watched: bool) -> Result<()> {
        let ts = watched.then(|| Utc::now().timestamp());
        self.with(|c| {
            c.prepare_cached("UPDATE videos SET watched_at=?2, resume_secs=NULL WHERE id=?1")?
                .execute(params![id, ts])
                .map(drop)
        })
    }

    /// Records that playback of `id` started.
    pub fn mark_played(&self, id: &str) -> Result<()> {
        self.with(|c| {
            c.prepare_cached("UPDATE videos SET played_at=?2 WHERE id=?1")?
                .execute(params![id, Utc::now().timestamp()])
                .map(drop)
        })
    }

    /// Where to resume `id`, if it was stopped partway.
    pub fn resume_position(&self, id: &str) -> Result<Option<f64>> {
        self.with(|c| {
            c.prepare_cached("SELECT resume_secs FROM videos WHERE id=?1")?
                .query_row([id], |r| r.get(0))
                .optional()
                .map(Option::flatten)
        })
    }

    /// Records where playback of `id` got to: a resume point, or watched once
    /// it's finished (see [`Progress`]). `duration`: the player's, if known;
    /// otherwise the listing's is used. `None` for live streams and unknown
    /// videos, which have no progress.
    pub fn save_progress(
        &self,
        id: &str,
        position: f64,
        duration: Option<f64>,
    ) -> Result<Option<Progress>> {
        self.with(|c| {
            let row: Option<(Option<u32>, bool)> = c
                .prepare_cached("SELECT duration_secs, live FROM videos WHERE id=?1")?
                .query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?;
            let Some((listed, false)) = row else {
                return Ok(None);
            };
            // Signed out, RSS listings carry no duration; the player's fills
            // it in, so what you've played shows its progress.
            let duration = duration.filter(|d| d.is_finite() && *d >= 1.0);
            if listed.is_none()
                && let Some(d) = duration
            {
                c.prepare_cached(
                    "UPDATE videos SET duration_secs=?2 WHERE id=?1 AND duration_secs IS NULL",
                )?
                .execute(params![id, d.round() as u32])?;
            }
            let progress = Progress::at(position, duration.or(listed.map(f64::from)));
            match progress {
                Progress::Finished => c
                    .prepare_cached(
                        "UPDATE videos SET watched_at=?2, resume_secs=NULL WHERE id=?1",
                    )?
                    .execute(params![id, Utc::now().timestamp()]),
                Progress::Resume(at) => c
                    .prepare_cached("UPDATE videos SET resume_secs=?2 WHERE id=?1")?
                    .execute(params![id, at]),
                Progress::Start => c
                    .prepare_cached("UPDATE videos SET resume_secs=NULL WHERE id=?1")?
                    .execute([id]),
            }?;
            Ok(Some(progress))
        })
    }

    /// Deletes videos first seen more than `older_than_days` ago that no feed
    /// lists any more and that have no history or download (old Search,
    /// Explore and For you results). Without this the table only grows.
    /// Returns how many.
    pub fn prune(&self, older_than_days: u32) -> Result<usize> {
        let cutoff = Utc::now().timestamp() - i64::from(older_than_days) * 86_400;
        self.with(|c| {
            // `NOT IN` builds the set of listed ids once; a correlated
            // `NOT EXISTS` couldn't use feed_items' (source, video_id) key.
            let pruned = c.execute(
                "DELETE FROM videos
                 WHERE first_seen < ?1
                   AND played_at IS NULL AND watched_at IS NULL AND resume_secs IS NULL
                   AND id NOT IN (SELECT video_id FROM feed_items)
                   AND id NOT IN (SELECT video_id FROM downloads WHERE state != 3)",
                [cutoff],
            )?;
            // Removed downloads of videos that are gone.
            c.execute(
                "DELETE FROM downloads WHERE state = 3 AND video_id NOT IN (SELECT id FROM videos)",
                [],
            )?;
            Ok(pruned)
        })
    }

    // Downloads

    /// Asks for a download. The user's (`smart` false) are queued even if
    /// a smart download has it already (it's kept from then on, and fetched
    /// again only to add the picture to an audio-only one) or the user
    /// removed it before. Smart downloads only queue videos with no download
    /// row at all. Returns whether anything is left to download.
    pub fn request_download(
        &self,
        id: &str,
        smart: bool,
        audio_only: bool,
        max_height: u32,
    ) -> Result<bool> {
        let now = Utc::now().timestamp();
        self.with(|c| {
            let tx = c.transaction()?;
            let existing: Option<(i64, bool)> = tx
                .query_row(
                    "SELECT state, audio_only FROM downloads WHERE video_id = ?1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let queue = match existing {
                None => {
                    tx.execute(
                        "INSERT INTO downloads(video_id, smart, state, audio_only, max_height, requested_at)
                         VALUES (?1, ?2, 0, ?3, ?4, ?5)",
                        params![id, smart, audio_only, max_height, now],
                    )?;
                    true
                }
                Some(_) if smart => false,
                Some((state, had_audio_only)) => {
                    let done = DownloadState::from_db(state) == DownloadState::Done;
                    if done && (audio_only || !had_audio_only) {
                        tx.execute("UPDATE downloads SET smart = 0 WHERE video_id = ?1", [id])?;
                        false
                    } else {
                        // `bytes` and `file` keep describing what's on disk
                        // until the new download replaces it.
                        tx.execute(
                            "UPDATE downloads SET smart = 0, state = 0, audio_only = ?2,
                                max_height = ?3, requested_at = ?4, attempts = 0, error = NULL
                             WHERE video_id = ?1",
                            params![id, audio_only, max_height, now],
                        )?;
                        true
                    }
                }
            };
            tx.commit()?;
            Ok(queue)
        })
    }

    /// Downloads and removed downloads alike, with their videos.
    fn download_rows(
        &self,
        filter: &str,
        params: impl rusqlite::Params,
    ) -> Result<Vec<DownloadRow>> {
        self.with(|c| {
            let mut stmt = c.prepare_cached(&format!(
                "SELECT {VIDEO_COLUMNS}, {DOWNLOAD_COLUMNS}
                 FROM downloads d JOIN videos v ON v.id = d.video_id
                 WHERE {filter}"
            ))?;
            stmt.query_map(params, download_row)?.collect()
        })
    }

    /// Every download that isn't removed: waiting ones in the order they
    /// were asked for, then failed ones, then finished ones, newest first.
    pub fn downloads(&self) -> Result<Vec<DownloadRow>> {
        self.download_rows(
            "d.state != 3 ORDER BY CASE d.state WHEN 0 THEN 0 WHEN 2 THEN 1 ELSE 2 END,
                CASE WHEN d.state = 1 THEN -d.completed_at ELSE d.requested_at END",
            [],
        )
    }

    pub fn download(&self, id: &str) -> Result<Option<DownloadRow>> {
        Ok(self.download_rows("d.video_id = ?1", [id])?.pop())
    }

    /// The oldest waiting download the user asked for.
    pub fn next_saved_download(&self) -> Result<Option<DownloadRow>> {
        Ok(self
            .download_rows(
                "d.smart = 0 AND d.state = 0 ORDER BY d.requested_at LIMIT 1",
                [],
            )?
            .pop())
    }

    /// Downloads the user asked for that are waiting.
    pub fn saved_downloads_waiting(&self) -> Result<u32> {
        self.with(|c| {
            c.query_row(
                "SELECT count(*) FROM downloads WHERE smart = 0 AND state = 0",
                [],
                |r| r.get(0),
            )
        })
    }

    pub fn set_download_streams(&self, id: &str, streams: &str) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE downloads SET streams = ?2 WHERE video_id = ?1",
                params![id, streams],
            )
            .map(drop)
        })
    }

    /// Marks a queued download done, unless it was removed meanwhile.
    pub fn finish_download(&self, id: &str, file: &str, bytes: u64) -> Result<Finish> {
        self.with(|c| {
            let tx = c.transaction()?;
            let Some(old) = tx
                .query_row(
                    "SELECT file FROM downloads WHERE video_id = ?1 AND state = 0",
                    [id],
                    |r| r.get::<_, Option<String>>(0),
                )
                .optional()?
            else {
                return Ok(Finish::Gone);
            };
            tx.execute(
                "UPDATE downloads SET state = 1, file = ?2, bytes = ?3, completed_at = ?4,
                    streams = NULL, error = NULL
                 WHERE video_id = ?1",
                params![id, file, bytes as i64, Utc::now().timestamp()],
            )?;
            tx.commit()?;
            Ok(Finish::Done {
                replaced: old.filter(|f| f != file),
            })
        })
    }

    /// Records a failed attempt. It stays queued for another try unless
    /// `give_up`.
    pub fn fail_download(&self, id: &str, error: &str, give_up: bool) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE downloads SET attempts = attempts + 1, error = ?2,
                    state = CASE WHEN ?3 THEN 2 ELSE state END
                 WHERE video_id = ?1 AND state = 0",
                params![id, error, give_up],
            )
            .map(drop)
        })
    }

    /// Forgets smart downloads that failed and were asked for before `before`
    /// (Unix seconds), so they can be tried again.
    pub fn forget_failed_smart(&self, before: i64) -> Result<()> {
        self.with(|c| {
            c.execute(
                "DELETE FROM downloads WHERE smart = 1 AND state = 2 AND requested_at < ?1",
                [before],
            )
            .map(drop)
        })
    }

    /// The user removed it: forgets the file (returned, to delete) and keeps
    /// a note so smart downloads don't fetch it again.
    pub fn remove_download(&self, id: &str) -> Result<Option<String>> {
        self.with(|c| {
            let tx = c.transaction()?;
            let file: Option<String> = tx
                .query_row("SELECT file FROM downloads WHERE video_id = ?1", [id], |r| r.get(0))
                .optional()?
                .flatten();
            tx.execute(
                "UPDATE downloads SET state = 3, file = NULL, bytes = 0, streams = NULL, error = NULL
                 WHERE video_id = ?1",
                [id],
            )?;
            tx.commit()?;
            Ok(file)
        })
    }

    /// Drops the row entirely (an evicted smart download, which may be
    /// downloaded again later).
    pub fn forget_download(&self, id: &str) -> Result<()> {
        self.with(|c| {
            c.execute("DELETE FROM downloads WHERE video_id = ?1", [id])
                .map(drop)
        })
    }

    /// What smart downloads should hold, most wanted first: videos you
    /// barely started in the last few days, then unwatched subscription
    /// uploads (newest first) with a For you video, in its order, after every
    /// two: there are always more uploads than fit. Live streams, Shorts, videos without a
    /// duration, ones you're [`WATCHED_ENOUGH`] into, ones whose download
    /// was removed or failed, and For you's mass-produced channels are left
    /// out.
    pub fn smart_candidates(&self, limits: CandidateLimits) -> Result<Vec<Candidate>> {
        let days_ago = |days: u32| Utc::now().timestamp() - i64::from(days) * 86_400;
        let cutoff = days_ago(limits.max_age_days);
        let usable = format!(
            "v.short = 0 AND v.live = 0 AND v.duration_secs > 0
            AND v.watched_at IS NULL
            AND (v.resume_secs IS NULL OR v.resume_secs < {WATCHED_ENOUGH} * v.duration_secs)
            AND v.id NOT IN (SELECT video_id FROM downloads WHERE state IN (2, 3))"
        );
        self.with(|c| {
            let candidate = |r: &rusqlite::Row| {
                Ok(Candidate {
                    id: r.get(0)?,
                    duration_secs: r.get(1)?,
                })
            };
            let mut out: Vec<Candidate> = c
                .prepare_cached(&format!(
                    "SELECT v.id, v.duration_secs FROM videos v
                     WHERE v.resume_secs IS NOT NULL AND v.played_at >= ?2 AND {usable}
                     ORDER BY v.played_at DESC LIMIT ?1"
                ))?
                .query_map(
                    params![limits.in_progress, days_ago(limits.in_progress_days)],
                    candidate,
                )?
                .collect::<rusqlite::Result<_>>()?;
            // Played for a few seconds and left: not interested.
            let subscriptions = c
                .prepare_cached(&format!(
                    "SELECT v.id, v.duration_secs FROM feed_items f JOIN videos v ON v.id = f.video_id
                     WHERE f.source = ?1 AND v.played_at IS NULL AND v.published >= ?2 AND {usable}
                     ORDER BY v.published DESC LIMIT ?3"
                ))?
                .query_map(
                    params![FeedKind::Subscriptions.as_str(), cutoff, limits.subscriptions],
                    candidate,
                )?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let for_you = c
                .prepare_cached(&format!(
                    "SELECT v.id, v.duration_secs FROM feed_items f JOIN videos v ON v.id = f.video_id
                     WHERE f.source = ?1 AND v.played_at IS NULL AND {usable}
                       AND v.channel_id NOT IN ({LOW_EFFORT_CHANNELS})
                     ORDER BY f.position ASC NULLS LAST, v.published DESC LIMIT ?2"
                ))?
                .query_map(params![FeedKind::Home.as_str(), limits.for_you], candidate)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let (mut subscriptions, mut for_you) = (subscriptions.into_iter(), for_you.into_iter());
            let mixed = std::iter::from_fn(|| {
                let next: Vec<Candidate> =
                    subscriptions.by_ref().take(2).chain(for_you.next()).collect();
                (!next.is_empty()).then_some(next)
            });
            for c in mixed.flatten() {
                if !out.iter().any(|o| o.id == c.id) {
                    out.push(c);
                }
            }
            Ok(out)
        })
    }

    /// As if everything played had been played `secs` earlier.
    #[cfg(test)]
    pub fn age_history(&self, secs: i64) {
        self.with(|c| c.execute("UPDATE videos SET played_at = played_at - ?1", [secs]))
            .unwrap();
    }

    /// As if every download had been asked for `secs` earlier.
    #[cfg(test)]
    pub fn age_downloads(&self, secs: i64) {
        self.with(|c| {
            c.execute(
                "UPDATE downloads SET requested_at = requested_at - ?1",
                [secs],
            )
        })
        .unwrap();
    }

    /// Ids of every video known to be a Short (for diagnostics/tests).
    #[cfg(test)]
    pub fn short_ids(&self) -> Result<Vec<String>> {
        self.with(|c| {
            let mut stmt = c.prepare("SELECT id FROM videos WHERE short=1 ORDER BY id")?;
            stmt.query_map([], |r| r.get(0))?.collect()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, Utc};

    fn item(id: &str, ch: &str, hint: LinkHint, age_days: i64) -> FeedItem {
        FeedItem {
            video_id: id.into(),
            channel_id: ch.into(),
            channel_title: format!("{ch} title"),
            title: format!("{id} title"),
            published: Utc::now() - Duration::days(age_days),
            link_hint: hint,
            duration: None,
        }
    }

    fn query() -> FeedQuery {
        FeedQuery {
            kind: FeedKind::Subscriptions,
            max_age_days: 30,
            limit: 100,
            hide_watched: false,
            hide_low_effort: false,
        }
    }

    #[test]
    fn feed_only_shows_confirmed_non_shorts() {
        let db = Db::open_in_memory().unwrap();
        let chans = Retain::Channels(vec!["UC1".to_string()]);
        db.upsert_items(
            FeedKind::Subscriptions,
            &[
                item("long", "UC1", LinkHint::WatchLink, 1),
                item("short", "UC1", LinkHint::ShortsLink, 2),
                item("pending", "UC1", LinkHint::WatchLink, 3),
            ],
            &chans,
        )
        .unwrap();
        // Nothing is displayable until classified.
        assert!(db.feed(query()).unwrap().is_empty());
        assert_eq!(db.short_ids().unwrap(), vec!["short"]);

        db.set_verdicts(&[("long".into(), Verdict::NotShort)])
            .unwrap();
        let feed = db.feed(query()).unwrap();
        assert_eq!(
            feed.iter().map(|v| v.id.as_str()).collect::<Vec<_>>(),
            vec!["long"]
        );
    }

    #[test]
    fn shorts_link_overrides_previous_verdict() {
        let db = Db::open_in_memory().unwrap();
        let chans = Retain::Channels(vec!["UC1".to_string()]);
        db.upsert_items(
            FeedKind::Subscriptions,
            &[item("v", "UC1", LinkHint::None, 1)],
            &chans,
        )
        .unwrap();
        db.set_verdicts(&[("v".into(), Verdict::NotShort)]).unwrap();
        db.upsert_items(
            FeedKind::Subscriptions,
            &[item("v", "UC1", LinkHint::ShortsLink, 1)],
            &chans,
        )
        .unwrap();
        assert!(db.feed(query()).unwrap().is_empty());
    }

    #[test]
    fn details_and_enrich_attempts() {
        let db = Db::open_in_memory().unwrap();
        let chans = Retain::Channels(vec!["UC1".to_string()]);
        db.upsert_items(
            FeedKind::Subscriptions,
            &[
                item("a", "UC1", LinkHint::WatchLink, 1),
                item("gone", "UC1", LinkHint::WatchLink, 2),
                item("s", "UC1", LinkHint::ShortsLink, 3),
            ],
            &chans,
        )
        .unwrap();
        let ids = db.ids_needing_details(50).unwrap();
        assert_eq!(
            ids,
            vec!["a", "gone"],
            "shorts-linked videos need no details"
        );
        let details = vec![VideoDetails {
            id: "a".into(),
            duration: DurationInfo {
                secs: 600,
                live_or_upcoming: false,
            },
        }];
        for _ in 0..MAX_ENRICH_ATTEMPTS {
            db.store_details(&["a", "gone"], &details).unwrap();
        }
        assert!(db.ids_needing_details(50).unwrap().is_empty());
        let pending = db.unclassified(10).unwrap();
        let a = pending.iter().find(|u| u.id == "a").unwrap();
        assert_eq!(a.duration.unwrap().secs, 600);
        let gone = pending.iter().find(|u| u.id == "gone").unwrap();
        assert_eq!(gone.enrich_attempts, MAX_ENRICH_ATTEMPTS);
    }

    #[test]
    fn videos_probed_without_a_duration_still_get_one() {
        let db = Db::open_in_memory().unwrap();
        db.upsert_items(
            FeedKind::Subscriptions,
            &[
                item("long", "UC1", LinkHint::WatchLink, 1),
                item("short", "UC1", LinkHint::WatchLink, 2),
            ],
            &Retain::Channels(vec!["UC1".to_string()]),
        )
        .unwrap();
        // Signed out, the probe told them apart. Smart downloads need the
        // duration, so it's fetched once the API can be asked again.
        db.set_verdicts(&[
            ("long".into(), Verdict::NotShort),
            ("short".into(), Verdict::Short),
        ])
        .unwrap();
        assert_eq!(db.ids_needing_details(50).unwrap(), ["long"]);
    }

    #[test]
    fn upgrading_retries_smart_downloads_youtube_refused_once() {
        let dir = std::env::temp_dir().join(format!("yt-lite-refused-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let path = dir.join("cache.sqlite3");
        let fail = |db: &Db, id: &str, smart, error: &str| {
            db.request_download(id, smart, false, 720).unwrap();
            db.fail_download(id, error, true).unwrap();
        };
        let left = |db: &Db| {
            let ids = db.with(|c| {
                c.prepare("SELECT video_id FROM downloads ORDER BY video_id")?
                    .query_map([], |r| r.get(0))?
                    .collect::<rusqlite::Result<Vec<String>>>()
            });
            ids.unwrap()
        };
        let refused = "YouTube refused the download (HTTP 403)";
        {
            let db = Db::open(&path).unwrap();
            fail(&db, "mine", false, refused);
            fail(&db, "refused", true, refused);
            fail(
                &db,
                "members",
                true,
                "YouTube says UNPLAYABLE: members only",
            );
            // As an older build left it.
            db.with(|c| c.execute("DELETE FROM meta", [])).unwrap();
        }
        let db = Db::open(&path).unwrap();
        assert_eq!(left(&db), ["members", "mine"]);
        fail(&db, "refused", true, refused);
        drop(db);
        let db = Db::open(&path).unwrap();
        assert_eq!(left(&db), ["members", "mine", "refused"], "only once");
        drop(db);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn unsubscribed_channels_drop_out_and_age_and_watched_filters() {
        let db = Db::open_in_memory().unwrap();
        db.upsert_items(
            FeedKind::Subscriptions,
            &[
                item("a", "UC1", LinkHint::WatchLink, 1),
                item("b", "UC2", LinkHint::WatchLink, 1),
                item("old", "UC1", LinkHint::WatchLink, 90),
            ],
            &Retain::Channels(vec!["UC1".into(), "UC2".into()]),
        )
        .unwrap();
        db.set_verdicts(&[
            ("a".into(), Verdict::NotShort),
            ("b".into(), Verdict::NotShort),
            ("old".into(), Verdict::NotShort),
        ])
        .unwrap();
        assert_eq!(
            db.feed(query()).unwrap().len(),
            2,
            "old video is past max_age"
        );

        db.upsert_items(
            FeedKind::Subscriptions,
            &[],
            &Retain::Channels(vec!["UC1".into()]),
        )
        .unwrap();
        let ids: Vec<_> = db
            .feed(query())
            .unwrap()
            .into_iter()
            .map(|v| v.id)
            .collect();
        assert_eq!(ids, vec!["a"]);

        db.set_watched("a", true).unwrap();
        assert!(db.feed(query()).unwrap()[0].watched);
        let mut q = query();
        q.hide_watched = true;
        assert!(db.feed(q).unwrap().is_empty());
        db.set_watched("a", false).unwrap();
        assert!(!db.feed(query()).unwrap()[0].watched);
    }

    /// A displayable 10-minute video and a live stream in Subscriptions.
    fn progress_db() -> Db {
        let db = Db::open_in_memory().unwrap();
        let mut ten_min = item("a", "UC1", LinkHint::WatchLink, 1);
        ten_min.duration = Some(DurationInfo {
            secs: 600,
            live_or_upcoming: false,
        });
        let mut live = item("live", "UC1", LinkHint::WatchLink, 1);
        live.duration = Some(DurationInfo {
            secs: 0,
            live_or_upcoming: true,
        });
        db.upsert_items(
            FeedKind::Subscriptions,
            &[ten_min, live],
            &Retain::Channels(vec!["UC1".into()]),
        )
        .unwrap();
        db.set_verdicts(&[
            ("a".into(), Verdict::NotShort),
            ("live".into(), Verdict::NotShort),
        ])
        .unwrap();
        db
    }

    fn row(db: &Db, id: &str) -> VideoRow {
        db.feed(query())
            .unwrap()
            .into_iter()
            .find(|v| v.id == id)
            .unwrap()
    }

    #[test]
    fn progress_resumes_then_finishes() {
        let db = progress_db();
        assert_eq!(db.resume_position("a").unwrap(), None);
        assert_eq!(row(&db, "a").progress, None);

        // Stopped partway: a resume point, not watched. The listing's
        // duration is used when the player doesn't know it.
        assert_eq!(
            db.save_progress("a", 150.0, None).unwrap(),
            Some(Progress::Resume(150.0))
        );
        assert_eq!(db.resume_position("a").unwrap(), Some(150.0));
        let a = row(&db, "a");
        assert!(!a.watched);
        assert_eq!(a.progress, Some(0.25));

        // Barely started again: nothing to resume.
        db.save_progress("a", 3.0, Some(600.0)).unwrap();
        assert_eq!(db.resume_position("a").unwrap(), None);

        // Played to the end: watched, resume point gone.
        db.save_progress("a", 300.0, Some(600.0)).unwrap();
        assert_eq!(
            db.save_progress("a", 595.0, Some(600.0)).unwrap(),
            Some(Progress::Finished)
        );
        let a = row(&db, "a");
        assert!(a.watched);
        assert_eq!(a.progress, None);
        assert_eq!(db.resume_position("a").unwrap(), None);
    }

    #[test]
    fn the_players_duration_fills_in_a_missing_one() {
        let db = progress_db();
        // Signed out, RSS lists no duration.
        db.upsert_items(
            FeedKind::Subscriptions,
            &[item("rss", "UC1", LinkHint::WatchLink, 2)],
            &Retain::Channels(vec!["UC1".into()]),
        )
        .unwrap();
        db.set_verdicts(&[("rss".into(), Verdict::NotShort)])
            .unwrap();
        db.save_progress("rss", 150.0, None).unwrap();
        assert_eq!(row(&db, "rss").progress, None);

        db.save_progress("rss", 150.0, Some(599.6)).unwrap();
        let rss = row(&db, "rss");
        assert_eq!(rss.duration_secs, Some(600));
        assert_eq!(rss.progress, Some(0.25));

        // A listed duration stays.
        db.save_progress("a", 150.0, Some(300.0)).unwrap();
        assert_eq!(row(&db, "a").duration_secs, Some(600));
    }

    #[test]
    fn live_and_unknown_videos_have_no_progress() {
        let db = progress_db();
        assert_eq!(db.save_progress("live", 300.0, None).unwrap(), None);
        assert_eq!(db.resume_position("live").unwrap(), None);
        assert_eq!(db.save_progress("nope", 300.0, None).unwrap(), None);
        assert_eq!(db.resume_position("nope").unwrap(), None);
    }

    #[test]
    fn marking_watched_or_unwatched_forgets_the_resume_point() {
        let db = progress_db();
        db.save_progress("a", 150.0, None).unwrap();
        db.set_watched("a", true).unwrap();
        assert_eq!(db.resume_position("a").unwrap(), None);
        db.save_progress("a", 150.0, None).unwrap();
        db.set_watched("a", false).unwrap();
        assert_eq!(db.resume_position("a").unwrap(), None);
        assert!(!row(&db, "a").watched);
    }

    #[test]
    fn migration_keeps_old_watched_videos_as_played() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE videos (
                id TEXT PRIMARY KEY, channel_id TEXT NOT NULL, channel_title TEXT NOT NULL,
                title TEXT NOT NULL, published INTEGER NOT NULL,
                link_hint INTEGER NOT NULL DEFAULT 0, duration_secs INTEGER,
                live INTEGER NOT NULL DEFAULT 0, enrich_attempts INTEGER NOT NULL DEFAULT 0,
                short INTEGER, watched_at INTEGER, first_seen INTEGER NOT NULL);
             INSERT INTO videos(id, channel_id, channel_title, title, published, watched_at, first_seen)
             VALUES ('w', 'UC1', 'c', 't', 1, 1700000000, 1),
                    ('u', 'UC1', 'c', 't', 1, NULL, 1);",
        )
        .unwrap();
        let db = Db::init(conn).unwrap();
        assert_eq!(db.recently_played(5).unwrap(), vec!["w"]);
        let played_at: Option<i64> = db
            .with(|c| {
                c.query_row("SELECT played_at FROM videos WHERE id='w'", [], |r| {
                    r.get(0)
                })
            })
            .unwrap();
        assert_eq!(played_at, Some(1_700_000_000));
        assert_eq!(db.resume_position("w").unwrap(), None);
    }

    #[test]
    fn history_lists_played_and_watched_videos_newest_first() {
        let db = progress_db();
        let mut b = item("b", "UC1", LinkHint::WatchLink, 2);
        b.duration = Some(DurationInfo {
            secs: 300,
            live_or_upcoming: false,
        });
        db.upsert_items(
            FeedKind::Search,
            &[b, item("c", "UC1", LinkHint::None, 3)],
            &Retain::OnlyFetched,
        )
        .unwrap();
        assert!(db.history(10).unwrap().is_empty());

        db.mark_played("a").unwrap();
        db.save_progress("a", 150.0, None).unwrap();
        db.set_watched("b", true).unwrap();
        // "b" was marked watched an hour after "a" was played.
        db.with(|c| {
            c.execute(
                "UPDATE videos SET watched_at = (SELECT played_at FROM videos WHERE id='a') + 3600
                 WHERE id='b'",
                [],
            )
        })
        .unwrap();
        let history = db.history(10).unwrap();
        let ids: Vec<_> = history.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(ids, ["b", "a"]);
        // What For you learns from: marked watched, and played partway.
        let taste = db.watch_history(10).unwrap();
        assert_eq!(taste.len(), 2);
        assert_eq!(
            (taste[0].id.as_str(), taste[0].played, taste[0].finished),
            ("b", false, true)
        );
        assert_eq!(
            (taste[1].id.as_str(), taste[1].played, taste[1].finished),
            ("a", true, false)
        );
        assert_eq!(
            (taste[1].resume_secs, taste[1].duration_secs),
            (Some(150.0), Some(600))
        );
        assert_eq!(taste[1].channel_id, "UC1");
        assert!(history[0].watched);
        assert_eq!(history[1].progress, Some(0.25));
        assert!(history[1].last_played.is_some());
        assert!(history[0].last_played > history[1].last_played);
        // Feeds report it too.
        assert_eq!(row(&db, "a").last_played, history[1].last_played);

        db.remove_from_history("b").unwrap();
        assert_eq!(db.history(10).unwrap().len(), 1);
        assert!(!db.played_ids().unwrap().contains("b"));

        db.clear_history().unwrap();
        assert!(db.history(10).unwrap().is_empty());
        assert_eq!(db.resume_position("a").unwrap(), None);
        assert!(!row(&db, "a").watched);
    }

    /// The query plan, one step per line.
    fn plan(db: &Db, sql: &str) -> String {
        db.with(|c| {
            let mut stmt = c.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
            let steps: Vec<String> = stmt
                .query_map([], |r| r.get(3))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(steps.join("\n"))
        })
        .unwrap()
    }

    #[test]
    fn history_queries_use_the_history_index() {
        let db = progress_db();
        let history = format!(
            "SELECT {VIDEO_COLUMNS} FROM videos v {DOWNLOADS_JOIN}
             WHERE v.played_at IS NOT NULL OR v.watched_at IS NOT NULL
             ORDER BY max(coalesce(v.played_at, 0), coalesce(v.watched_at, 0)) DESC LIMIT 10"
        );
        let recent = "SELECT id FROM videos WHERE played_at IS NOT NULL OR watched_at IS NOT NULL
             ORDER BY max(coalesce(played_at, 0), coalesce(watched_at, 0)) DESC LIMIT 10";
        for sql in [history.as_str(), recent] {
            let plan = plan(&db, sql);
            assert!(plan.contains("videos_history"), "{plan}");
            assert!(
                !plan.contains("TEMP B-TREE"),
                "sorts instead of reading the index in order: {plan}"
            );
        }
    }

    #[test]
    fn prune_drops_only_old_unlisted_videos_without_history() {
        let db = progress_db();
        db.upsert_items(
            FeedKind::Search,
            &[
                item("old", "UC1", LinkHint::WatchLink, 1),
                item("played", "UC1", LinkHint::WatchLink, 1),
                item("resumed", "UC1", LinkHint::WatchLink, 1),
            ],
            &Retain::OnlyFetched,
        )
        .unwrap();
        db.mark_played("played").unwrap();
        db.with(|c| {
            c.execute(
                "UPDATE videos SET resume_secs = 60 WHERE id = 'resumed'",
                [],
            )
        })
        .unwrap();
        // A newer search replaces the old results; they were first seen long ago.
        db.upsert_items(
            FeedKind::Search,
            &[item("new", "UC1", LinkHint::WatchLink, 1)],
            &Retain::OnlyFetched,
        )
        .unwrap();
        db.with(|c| c.execute("UPDATE videos SET first_seen = first_seen - 60 * 86400", []))
            .unwrap();

        assert_eq!(db.prune(30).unwrap(), 1);
        let ids: Vec<String> = db
            .with(|c| {
                c.prepare("SELECT id FROM videos ORDER BY id")?
                    .query_map([], |r| r.get(0))?
                    .collect()
            })
            .unwrap();
        // Still listed ("a", "live" in Subscriptions, "new" in Search) or in History.
        assert_eq!(ids, ["a", "live", "new", "played", "resumed"]);
        // Nor are downloaded ones; removed downloads of pruned videos go.
        db.upsert_items(
            FeedKind::Search,
            &[
                item("kept", "UC1", LinkHint::WatchLink, 1),
                item("gone", "UC1", LinkHint::WatchLink, 1),
            ],
            &Retain::OnlyFetched,
        )
        .unwrap();
        db.request_download("kept", false, false, 720).unwrap();
        db.request_download("gone", false, false, 720).unwrap();
        db.remove_download("gone").unwrap();
        db.upsert_items(FeedKind::Search, &[], &Retain::OnlyFetched)
            .unwrap();
        db.with(|c| c.execute("UPDATE videos SET first_seen = first_seen - 60 * 86400", []))
            .unwrap();
        assert_eq!(db.prune(30).unwrap(), 2, "new and gone");
        assert!(db.download("kept").unwrap().is_some());
        let tombstones: i64 = db
            .with(|c| {
                c.query_row("SELECT count(*) FROM downloads WHERE state = 3", [], |r| {
                    r.get(0)
                })
            })
            .unwrap();
        assert_eq!(tombstones, 0);
        // Nothing is old enough at 90 days.
        db.upsert_items(FeedKind::Search, &[], &Retain::OnlyFetched)
            .unwrap();
        assert_eq!(db.prune(90).unwrap(), 0);
    }

    #[test]
    fn only_fetched_replaces_membership() {
        let db = Db::open_in_memory().unwrap();
        db.upsert_items(
            FeedKind::Home,
            &[item("a", "UC1", LinkHint::None, 1)],
            &Retain::OnlyFetched,
        )
        .unwrap();
        db.upsert_items(
            FeedKind::Home,
            &[item("b", "UC2", LinkHint::None, 1)],
            &Retain::OnlyFetched,
        )
        .unwrap();
        db.set_verdicts(&[
            ("a".into(), Verdict::NotShort),
            ("b".into(), Verdict::NotShort),
        ])
        .unwrap();
        let mut q = query();
        q.kind = FeedKind::Home;
        let ids: Vec<_> = db.feed(q).unwrap().into_iter().map(|v| v.id).collect();
        assert_eq!(ids, vec!["b"]);

        // Fetched order is kept and old videos are not age-filtered.
        db.upsert_items(
            FeedKind::Home,
            &[
                item("old", "UC1", LinkHint::None, 900),
                item("a", "UC1", LinkHint::None, 1),
            ],
            &Retain::OnlyFetched,
        )
        .unwrap();
        db.set_verdicts(&[("old".into(), Verdict::NotShort)])
            .unwrap();
        let ids: Vec<_> = db.feed(q).unwrap().into_iter().map(|v| v.id).collect();
        assert_eq!(ids, vec!["old", "a"]);
        // Other sources are unaffected.
        assert!(db.feed(query()).unwrap().is_empty());
    }

    #[test]
    fn listing_durations_are_stored_and_skip_enrichment() {
        let db = Db::open_in_memory().unwrap();
        let mut it = item("d", "UC1", LinkHint::WatchLink, 1);
        it.duration = Some(DurationInfo {
            secs: 900,
            live_or_upcoming: false,
        });
        db.upsert_items(FeedKind::Home, &[it], &Retain::OnlyFetched)
            .unwrap();
        assert!(db.ids_needing_details(10).unwrap().is_empty());
        assert_eq!(db.unclassified(10).unwrap()[0].duration.unwrap().secs, 900);
    }

    #[test]
    fn migrates_old_feed_items_table() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE feed_items (source TEXT NOT NULL, video_id TEXT NOT NULL,
             PRIMARY KEY (source, video_id)) WITHOUT ROWID;",
        )
        .unwrap();
        let db = Db::init(conn).unwrap();
        db.upsert_items(
            FeedKind::Home,
            &[item("a", "UC1", LinkHint::None, 1)],
            &Retain::OnlyFetched,
        )
        .unwrap();
    }

    #[test]
    fn seeds() {
        let db = Db::open_in_memory().unwrap();
        let chans = Retain::Channels(vec!["UC1".to_string()]);
        db.upsert_items(
            FeedKind::Subscriptions,
            &[
                item("new", "UC1", LinkHint::None, 1),
                item("older", "UC1", LinkHint::None, 5),
            ],
            &chans,
        )
        .unwrap();
        db.set_verdicts(&[
            ("new".into(), Verdict::NotShort),
            ("older".into(), Verdict::NotShort),
        ])
        .unwrap();
        assert_eq!(
            db.newest_in_feed(FeedKind::Subscriptions, 1).unwrap(),
            vec!["new"]
        );
        db.set_watched("older", true).unwrap();
        assert_eq!(db.recently_played(5).unwrap(), vec!["older"]);
        assert!(db.played_ids().unwrap().contains("older"));
        // Started but not finished still counts, most recent first.
        db.mark_played("new").unwrap();
        db.with(|c| {
            c.execute(
                "UPDATE videos SET played_at = played_at + 10 WHERE id='new'",
                [],
            )
        })
        .unwrap();
        assert_eq!(db.recently_played(5).unwrap(), vec!["new", "older"]);
        assert!(db.played_ids().unwrap().contains("new"));
    }

    fn sub(id: &str, title: &str) -> Subscription {
        Subscription {
            channel_id: id.into(),
            title: title.into(),
            avatar: None,
        }
    }

    fn subscribed_ids(db: &Db) -> Vec<String> {
        let mut ids: Vec<_> = db
            .subscribed_channels()
            .unwrap()
            .into_iter()
            .map(|s| s.channel_id)
            .collect();
        ids.sort();
        ids
    }

    #[test]
    fn subscriptions_round_trip_and_meta() {
        let db = Db::open_in_memory().unwrap();
        let first = db
            .import_subscriptions(&[sub("UC2", "B"), sub("UC1", "A")])
            .unwrap();
        assert_eq!(
            first,
            Imported {
                added: 2,
                removed: 0
            }
        );
        let again = db.import_subscriptions(&[sub("UC1", "A2")]).unwrap();
        assert_eq!(
            again,
            Imported {
                added: 0,
                removed: 1
            }
        );
        let subs = db.subscribed_channels().unwrap();
        assert_eq!(subs.len(), 1);
        assert_eq!(subs[0].title, "A2");

        assert_eq!(db.meta_get("k").unwrap(), None);
        db.meta_set("k", "1").unwrap();
        db.meta_set("k", "2").unwrap();
        assert_eq!(db.meta_get("k").unwrap().as_deref(), Some("2"));
    }

    #[test]
    fn local_subscriptions_survive_imports() {
        let db = Db::open_in_memory().unwrap();
        db.import_subscriptions(&[sub("UCa", "A"), sub("UCb", "B")])
            .unwrap();
        // Subscribed in yt-lite only: imports leave it alone.
        db.subscribe("UCl", "Local", Some("https://x/avatar.jpg"))
            .unwrap();
        // Unsubscribed in yt-lite: imports don't bring it back.
        db.unsubscribe("UCb").unwrap();
        db.import_subscriptions(&[sub("UCa", "A"), sub("UCb", "B"), sub("UCn", "New")])
            .unwrap();
        assert_eq!(subscribed_ids(&db), ["UCa", "UCl", "UCn"]);

        // Gone from YouTube's list: imported ones drop, local ones stay.
        db.import_subscriptions(&[]).unwrap();
        assert_eq!(subscribed_ids(&db), ["UCl"]);

        // Subscribing again clears the unsubscribe; an import of a channel
        // you also subscribe to here keeps it yours.
        db.subscribe("UCb", "B", None).unwrap();
        db.import_subscriptions(&[sub("UCb", "B")]).unwrap();
        db.import_subscriptions(&[]).unwrap();
        assert_eq!(subscribed_ids(&db), ["UCb", "UCl"]);

        let list = db.subscription_list().unwrap();
        let local = list.iter().find(|c| c.id == "UCl").unwrap();
        assert_eq!(local.title, "Local");
        assert_eq!(local.avatar.as_deref(), Some("https://x/avatar.jpg"));
        assert!(local.subscribed);
    }

    #[test]
    fn subscribing_shows_known_videos_and_unsubscribing_hides_them() {
        let db = Db::open_in_memory().unwrap();
        let items = vec![item("v1", "UCc", LinkHint::WatchLink, 1)];
        db.upsert_items(FeedKind::Channel, &items, &Retain::OnlyFetched)
            .unwrap();
        db.set_verdicts(&[("v1".into(), Verdict::NotShort)])
            .unwrap();
        assert!(db.feed(query()).unwrap().is_empty());

        db.subscribe("UCc", "C", None).unwrap();
        let feed = db.feed(query()).unwrap();
        assert_eq!(feed.len(), 1);
        assert_eq!(feed[0].channel_id, "UCc");

        db.unsubscribe("UCc").unwrap();
        assert!(db.feed(query()).unwrap().is_empty());
    }

    #[test]
    fn low_effort_channels_are_hidden_unless_subscribed() {
        let db = Db::open_in_memory().unwrap();
        let items = vec![
            item("ok", "UCok", LinkHint::WatchLink, 1),
            item("slop", "UCslop", LinkHint::WatchLink, 1),
        ];
        db.upsert_items(FeedKind::Search, &items, &Retain::OnlyFetched)
            .unwrap();
        db.set_verdicts(&[
            ("ok".into(), Verdict::NotShort),
            ("slop".into(), Verdict::NotShort),
        ])
        .unwrap();
        db.store_channel_stats("UCslop", "Slop", None, true)
            .unwrap();
        db.store_channel_stats("UCok", "Ok", None, false).unwrap();
        let q = |hide| FeedQuery {
            kind: FeedKind::Search,
            hide_low_effort: hide,
            ..query()
        };
        let ids = |rows: Vec<VideoRow>| rows.into_iter().map(|r| r.id).collect::<Vec<_>>();
        assert_eq!(ids(db.feed(q(false)).unwrap()), ["ok", "slop"]);
        assert_eq!(ids(db.feed(q(true)).unwrap()), ["ok"]);
        let listed = ["ok".to_string(), "slop".to_string(), "unknown".to_string()];
        assert_eq!(db.low_effort_videos(&listed).unwrap(), ["slop"]);
        db.subscribe("UCslop", "", None).unwrap();
        assert_eq!(ids(db.feed(q(true)).unwrap()), ["ok", "slop"]);
        assert!(db.low_effort_videos(&listed).unwrap().is_empty());
        // Subscribing keeps the title the vetting stored.
        assert_eq!(db.channel("UCslop").unwrap().unwrap().title, "Slop");
    }

    #[test]
    fn channel_stats_and_staleness() {
        let db = Db::open_in_memory().unwrap();
        let about = About {
            channel_id: "UCa".into(),
            handle: Some("@a".into()),
            subscribers: Some(1200),
            videos: Some(40),
            joined: Some(1_700_000_000),
            ..About::default()
        };
        assert_eq!(
            db.channels_needing_stats(&["UCa", "UCb"], 0).unwrap(),
            ["UCa", "UCb"]
        );
        db.store_channel_stats("UCa", "A", Some(&about), false)
            .unwrap();
        let now = Utc::now().timestamp();
        assert_eq!(
            db.channels_needing_stats(&["UCa", "UCb"], now - 60)
                .unwrap(),
            ["UCb"]
        );
        assert_eq!(
            db.channels_needing_stats(&["UCa"], now + 60).unwrap(),
            ["UCa"],
            "stale"
        );
        let stats = db.channel_stats(&["UCa", "UCb"]).unwrap();
        assert_eq!(stats.len(), 1);
        assert_eq!(stats["UCa"].subscribers, Some(1200));
        let row = db.channel("UCa").unwrap().unwrap();
        assert_eq!(row.handle.as_deref(), Some("@a"));
        assert_eq!(row.video_count, Some(40));
        assert!(!row.subscribed);
    }

    #[test]
    fn videos_by_ids_keeps_order_and_skips_shorts() {
        let db = Db::open_in_memory().unwrap();
        let items = vec![
            item("a", "UCc", LinkHint::WatchLink, 1),
            item("b", "UCc", LinkHint::WatchLink, 2),
            item("s", "UCc", LinkHint::ShortsLink, 3),
            item("u", "UCc", LinkHint::WatchLink, 4),
        ];
        db.upsert_items(FeedKind::Channel, &items, &Retain::OnlyFetched)
            .unwrap();
        db.set_verdicts(&[
            ("a".into(), Verdict::NotShort),
            ("b".into(), Verdict::NotShort),
        ])
        .unwrap();
        let ids: Vec<String> = ["b", "s", "u", "a"].map(String::from).into();
        let rows = db.videos_by_ids(&ids).unwrap();
        let got: Vec<_> = rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(got, ["b", "a"], "unclassified and Shorts left out");
    }
}

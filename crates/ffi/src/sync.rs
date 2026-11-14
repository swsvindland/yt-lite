//! Syncing your subscriptions, History and resume points between devices.
//! The core keeps the records and merges them (`yt_lite_core::db::sync`);
//! the app moves them (iCloud first): see `YtLite::sync_pending`.

use std::sync::Arc;

use yt_lite_core::db::sync::{Applied, Record};

use crate::{Result, YtLite};

/// One channel's subscription, or one video's History state. To a
/// transport it's opaque: store `id` as the record's name (stable, ASCII,
/// at most ~80 characters) and `modified_ms` and `payload` as its fields.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SyncRecord {
    pub id: String,
    /// When it last changed, in ms: compare nothing yourself, the core does.
    pub modified_ms: i64,
    /// JSON.
    pub payload: String,
}

/// What `sync_apply` changed: reload those lists. New subscriptions also
/// want a Subscriptions refresh.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct SyncApplied {
    pub subscriptions: u32,
    pub videos: u32,
}

/// Told when there may be records to send, on whatever thread changed
/// them (playback saves progress every few seconds): coalesce, then call
/// `sync_pending`. Don't block in it.
#[uniffi::export(with_foreign)]
pub trait SyncListener: Send + Sync {
    fn sync_changes_pending(&self);
}

#[uniffi::export]
impl YtLite {
    /// See `SyncListener`.
    pub fn set_sync_listener(&self, listener: Arc<dyn SyncListener>) {
        self.services
            .db
            .set_sync_listener(move || listener.sync_changes_pending());
    }

    /// Records changed here and not sent yet, oldest first, at most `limit`.
    /// Send them, then `sync_mark_sent` the ones that made it.
    pub fn sync_pending(&self, limit: u32) -> Result<Vec<SyncRecord>> {
        let records = self.services.db.sync_pending(limit)?;
        Ok(records.iter().map(to_ffi).collect())
    }

    /// The record `id` as it is here now (a transport building a batch of
    /// records it was told were pending). `None` if there isn't one.
    pub fn sync_record(&self, id: String) -> Result<Option<SyncRecord>> {
        let Some((kind, key)) = Record::parse_id(&id) else {
            return Ok(None);
        };
        Ok(self
            .services
            .db
            .sync_record(kind, &key)?
            .as_ref()
            .map(to_ffi))
    }

    /// These reached the server. Any changed again since stay pending.
    pub fn sync_mark_sent(&self, records: Vec<SyncRecord>) -> Result<()> {
        Ok(self.services.db.sync_mark_sent(&from_ffi(records))?)
    }

    /// Every record the transport receives, fetched or handed back in a
    /// conflict: newer ones replace what's here. Where what's here wins, it
    /// becomes pending again, so the server's copy gets fixed. Records with
    /// an unknown id are skipped.
    pub fn sync_apply(&self, records: Vec<SyncRecord>) -> Result<SyncApplied> {
        let Applied {
            subscriptions,
            videos,
        } = self.services.db.sync_apply(&from_ffi(records))?;
        Ok(SyncApplied {
            subscriptions,
            videos,
        })
    }

    /// Makes everything here pending, including what was done before sync
    /// was on (dated by when it happened). For the first sync on this device
    /// or with another account, and whenever the server's copies are gone (a
    /// deleted zone).
    ///
    /// On a first sync, call it *before* fetching what the server has: each
    /// fetched record that matches or beats the one here stops being pending,
    /// so only what the server lacks or has older goes up. (Called after the
    /// fetch, it sends everything just fetched back again.) Don't send until
    /// that fetch is done, or handle the conflicts sending reports: older
    /// records here must not overwrite newer ones there.
    pub fn sync_reset(&self) -> Result<()> {
        Ok(self.services.db.sync_reset()?)
    }
}

fn to_ffi(r: &Record) -> SyncRecord {
    SyncRecord {
        id: r.id(),
        modified_ms: r.modified,
        payload: r.payload.clone(),
    }
}

fn from_ffi(records: Vec<SyncRecord>) -> Vec<Record> {
    records
        .into_iter()
        .filter_map(|r| match Record::parse_id(&r.id) {
            Some((kind, key)) => Some(Record {
                kind,
                key,
                modified: r.modified_ms,
                payload: r.payload,
            }),
            None => {
                log::warn!("sync: skipping record with unknown id {:?}", r.id);
                None
            }
        })
        .collect()
}

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};

use chrono::{Duration, Utc};

use super::*;
use crate::feed::{FeedItem, Retain};
use crate::shorts::{DurationInfo, LinkHint, Verdict};
use crate::youtube::api::Subscription as YtSubscription;

/// A device with ten-minute videos `ids` of channel UC1 in Subscriptions.
fn device(ids: &[&str]) -> Db {
    let db = Db::open_in_memory().unwrap();
    let items: Vec<FeedItem> = ids
        .iter()
        .map(|id| FeedItem {
            video_id: id.to_string(),
            channel_id: "UC1".into(),
            channel_title: "Bench Notes".into(),
            title: format!("{id} title"),
            published: Utc::now() - Duration::days(1),
            link_hint: LinkHint::WatchLink,
            duration: Some(DurationInfo {
                secs: 600,
                live_or_upcoming: false,
            }),
        })
        .collect();
    db.upsert_items(
        FeedKind::Subscriptions,
        &items,
        &Retain::Channels(vec!["UC1".into()]),
    )
    .unwrap();
    let verdicts: Vec<_> = ids
        .iter()
        .map(|id| (id.to_string(), Verdict::NotShort))
        .collect();
    db.set_verdicts(&verdicts).unwrap();
    db
}

/// A transport that keeps one copy of each record, like a server.
#[derive(Default)]
struct Server(BTreeMap<String, Record>);

impl Server {
    /// Fetch everything, then send what's pending, until nothing is.
    fn sync(&mut self, db: &Db) {
        for _ in 0..4 {
            let copies: Vec<Record> = self.0.values().cloned().collect();
            db.sync_apply(&copies).unwrap();
            let pending = db.sync_pending(500).unwrap();
            if pending.is_empty() {
                return;
            }
            for r in &pending {
                self.0.insert(r.id(), r.clone());
            }
            db.sync_mark_sent(&pending).unwrap();
        }
        panic!("sync didn't settle");
    }
}

fn history_ids(db: &Db) -> Vec<String> {
    db.history(100).unwrap().into_iter().map(|v| v.id).collect()
}

fn subscribed(db: &Db, id: &str) -> bool {
    db.channel(id).unwrap().is_some_and(|c| c.subscribed)
}

fn video_record(key: &str, modified: i64, state: &VideoState) -> Record {
    Record {
        kind: Kind::Video,
        key: key.into(),
        modified,
        payload: serde_json::to_string(state).unwrap(),
    }
}

#[test]
fn ids_round_trip() {
    let r = video_record("abc_-123", 1, &VideoState::default());
    assert_eq!(r.id(), "video/abc_-123");
    assert_eq!(
        Record::parse_id(&r.id()),
        Some((Kind::Video, "abc_-123".into()))
    );
    assert_eq!(
        Record::parse_id("sub/UC1"),
        Some((Kind::Subscription, "UC1".into()))
    );
    assert_eq!(Record::parse_id("video/"), None);
    assert_eq!(Record::parse_id("nope/x"), None);
    assert_eq!(Record::parse_id("video"), None);
}

#[test]
fn progress_and_watched_reach_the_other_device() {
    let a = device(&["v1", "v2"]);
    let b = device(&["v1"]);
    let mut server = Server::default();

    a.mark_played("v1").unwrap();
    a.save_progress("v1", 150.0, Some(600.0)).unwrap();
    a.set_watched("v2", true).unwrap();
    server.sync(&a);
    server.sync(&b);

    assert_eq!(b.resume_position("v1").unwrap(), Some(150.0));
    // v2 was never listed on b: it arrives with what History needs.
    let v2 = b.videos_by_ids(&["v2".into()]).unwrap();
    assert_eq!(v2.len(), 1);
    assert!(v2[0].watched);
    assert_eq!(v2[0].title, "v2 title");
    assert_eq!(v2[0].duration_secs, Some(600));
    let mut h = history_ids(&b);
    h.sort();
    assert_eq!(h, ["v1", "v2"]);
}

#[test]
fn applying_is_not_echoed_back() {
    let a = device(&["v1"]);
    let b = device(&["v1"]);
    let mut server = Server::default();
    a.set_watched("v1", true).unwrap();
    server.sync(&a);
    b.sync_apply(&server.0.values().cloned().collect::<Vec<_>>())
        .unwrap();
    assert!(b.sync_pending(10).unwrap().is_empty());
}

#[test]
fn only_real_changes_are_pending() {
    let a = device(&["v1"]);
    assert!(a.sync_pending(10).unwrap().is_empty());
    a.save_progress("v1", 150.0, Some(600.0)).unwrap();
    let first = a.sync_pending(10).unwrap();
    assert_eq!(first.len(), 1);
    a.sync_mark_sent(&first).unwrap();
    // The same position again: no change.
    a.save_progress("v1", 150.0, Some(600.0)).unwrap();
    assert!(a.sync_pending(10).unwrap().is_empty());
}

#[test]
fn a_change_after_sending_stays_pending() {
    let a = device(&["v1"]);
    a.save_progress("v1", 150.0, Some(600.0)).unwrap();
    let sent = a.sync_pending(10).unwrap();
    a.save_progress("v1", 200.0, Some(600.0)).unwrap();
    a.sync_mark_sent(&sent).unwrap();
    let pending = a.sync_pending(10).unwrap();
    assert_eq!(pending.len(), 1);
    assert!(pending[0].modified > sent[0].modified);
    assert!(pending[0].payload.contains("200"));
}

#[test]
fn removing_from_history_syncs_even_once_pruned() {
    let a = device(&["v1"]);
    let b = device(&["v1"]);
    let mut server = Server::default();
    a.set_watched("v1", true).unwrap();
    server.sync(&a);
    server.sync(&b);
    assert_eq!(history_ids(&b), ["v1"]);

    a.remove_from_history("v1").unwrap();
    // Gone from a's database before it's sent.
    a.with(|c| c.execute("DELETE FROM videos WHERE id = 'v1'", []))
        .unwrap();
    server.sync(&a);
    server.sync(&b);
    assert!(history_ids(&b).is_empty());
}

#[test]
fn subscriptions_follow_you_and_leaving_sticks() {
    let a = device(&[]);
    let b = device(&[]);
    let mut server = Server::default();

    a.subscribe(
        "UC9",
        "Plain Physics",
        Some("https://example.invalid/a.jpg"),
    )
    .unwrap();
    server.sync(&a);
    server.sync(&b);
    assert!(subscribed(&b, "UC9"));
    assert_eq!(b.channel("UC9").unwrap().unwrap().title, "Plain Physics");

    b.unsubscribe("UC9").unwrap();
    server.sync(&b);
    server.sync(&a);
    assert!(!subscribed(&a, "UC9"));
    // Left in yt-lite: an import from YouTube doesn't bring it back.
    a.import_subscriptions(&[YtSubscription {
        channel_id: "UC9".into(),
        title: "Plain Physics".into(),
        avatar: None,
    }])
    .unwrap();
    assert!(!subscribed(&a, "UC9"));
}

#[test]
fn leaving_a_channel_unknown_here_is_remembered() {
    let b = device(&[]);
    let left = Subscription {
        subscribed: false,
        origin: "youtube".into(),
        left_at: Some(1_700_000_000),
        title: "Hearth and Crumb".into(),
        avatar: None,
    };
    b.sync_apply(&[Record {
        kind: Kind::Subscription,
        key: "UC7".into(),
        modified: 1_700_000_000_000,
        payload: serde_json::to_string(&left).unwrap(),
    }])
    .unwrap();
    b.import_subscriptions(&[YtSubscription {
        channel_id: "UC7".into(),
        title: "Hearth and Crumb".into(),
        avatar: None,
    }])
    .unwrap();
    assert!(!subscribed(&b, "UC7"));
}

#[test]
fn imports_from_youtube_sync_too() {
    let a = device(&[]);
    let b = device(&[]);
    let mut server = Server::default();
    a.import_subscriptions(&[YtSubscription {
        channel_id: "UC5".into(),
        title: "Long Way Rail".into(),
        avatar: None,
    }])
    .unwrap();
    server.sync(&a);
    server.sync(&b);
    assert!(subscribed(&b, "UC5"));
}

#[test]
fn newer_wins_and_older_is_sent_back() {
    let a = device(&["v1"]);
    a.save_progress("v1", 300.0, Some(600.0)).unwrap();
    let mine = a.sync_pending(10).unwrap().remove(0);
    a.sync_mark_sent(std::slice::from_ref(&mine)).unwrap();

    // A stale copy: ignored, and ours goes out again so the copy is fixed.
    let older = VideoState {
        resume_secs: Some(60.0),
        ..VideoState::default()
    };
    let applied = a
        .sync_apply(&[video_record("v1", mine.modified - 1000, &older)])
        .unwrap();
    assert_eq!(applied, Applied::default());
    assert_eq!(a.resume_position("v1").unwrap(), Some(300.0));
    assert_eq!(a.sync_pending(10).unwrap(), std::slice::from_ref(&mine));

    // A newer one replaces ours.
    let newer = VideoState {
        resume_secs: Some(420.0),
        ..VideoState::default()
    };
    let applied = a
        .sync_apply(&[video_record("v1", mine.modified + 1000, &newer)])
        .unwrap();
    assert_eq!(applied.videos, 1);
    assert_eq!(a.resume_position("v1").unwrap(), Some(420.0));
    assert!(a.sync_pending(10).unwrap().is_empty());
}

#[test]
fn equal_clocks_settle_the_same_way_everywhere() {
    let at = 1_700_000_000_000;
    let x = VideoState {
        resume_secs: Some(100.0),
        ..VideoState::default()
    };
    let y = VideoState {
        resume_secs: Some(200.0),
        ..VideoState::default()
    };
    let (rx, ry) = (video_record("v1", at, &x), video_record("v1", at, &y));
    let winner = if rx.payload > ry.payload {
        100.0
    } else {
        200.0
    };

    // One device has x, the other y, same clock; each gets the other's.
    let a = device(&["v1"]);
    a.sync_apply(std::slice::from_ref(&rx)).unwrap();
    a.sync_apply(std::slice::from_ref(&ry)).unwrap();
    let b = device(&["v1"]);
    b.sync_apply(std::slice::from_ref(&ry)).unwrap();
    b.sync_apply(std::slice::from_ref(&rx)).unwrap();
    assert_eq!(a.resume_position("v1").unwrap(), Some(winner));
    assert_eq!(b.resume_position("v1").unwrap(), Some(winner));
}

#[test]
fn concurrent_edits_converge() {
    let a = device(&["v1", "v2"]);
    let b = device(&["v1", "v2"]);
    let mut server = Server::default();
    a.save_progress("v1", 100.0, Some(600.0)).unwrap();
    a.set_watched("v2", true).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    b.save_progress("v1", 250.0, Some(600.0)).unwrap();
    // Both send before either fetches.
    server.sync(&a);
    server.sync(&b);
    server.sync(&a);
    for db in [&a, &b] {
        assert_eq!(db.resume_position("v1").unwrap(), Some(250.0));
        assert!(db.videos_by_ids(&["v2".into()]).unwrap()[0].watched);
        assert!(db.sync_pending(10).unwrap().is_empty());
    }
}

#[test]
fn reset_sends_what_came_before_syncing_dated_by_when() {
    let a = device(&["v1"]);
    a.subscribe("UC9", "Plain Physics", None).unwrap();
    a.with(|c| {
        // As left by a build before syncing existed.
        c.execute_batch(
            "UPDATE videos SET watched_at = 1700000000 WHERE id = 'v1';
             DELETE FROM sync_records;",
        )
    })
    .unwrap();
    a.sync_reset().unwrap();
    let pending = a.sync_pending(10).unwrap();
    let ids: Vec<String> = pending.iter().map(Record::id).collect();
    assert_eq!(ids.len(), 2, "{ids:?}");
    assert!(ids.contains(&"sub/UC9".to_string()));
    let v1 = pending.iter().find(|r| r.kind == Kind::Video).unwrap();
    assert_eq!(v1.modified, 1_700_000_000_000);

    // Anything newer from elsewhere beats the backfill.
    let elsewhere = VideoState::default();
    a.sync_apply(&[video_record("v1", 1_700_000_000_001, &elsewhere)])
        .unwrap();
    assert!(history_ids(&a).is_empty());
}

#[test]
fn a_first_sync_sends_up_only_what_the_server_lacks() {
    let a = device(&["v1", "v2"]);
    let mut server = Server::default();
    a.subscribe("UC9", "Plain Physics", None).unwrap();
    a.set_watched("v1", true).unwrap();
    a.save_progress("v2", 90.0, Some(600.0)).unwrap();
    server.sync(&a);

    // A second device, with History from before syncing existed.
    let b = device(&["v3"]);
    b.set_watched("v3", true).unwrap();
    b.with(|c| c.execute_batch("DELETE FROM sync_records;"))
        .unwrap();

    // Reset, then fetch: what came from the server isn't sent back.
    b.sync_reset().unwrap();
    b.sync_apply(&server.0.values().cloned().collect::<Vec<_>>())
        .unwrap();
    let pending: Vec<String> = b.sync_pending(10).unwrap().iter().map(Record::id).collect();
    assert_eq!(pending, ["video/v3"]);

    // A first sync cut short and started over from scratch: the records
    // fetched last time are rebuilt here exactly as the server has them.
    b.sync_reset().unwrap();
    b.sync_apply(&server.0.values().cloned().collect::<Vec<_>>())
        .unwrap();
    let again: Vec<String> = b.sync_pending(10).unwrap().iter().map(Record::id).collect();
    assert_eq!(again, ["video/v3"]);

    server.sync(&b);
    server.sync(&a);
    let mut h = history_ids(&a);
    h.sort();
    assert_eq!(h, ["v1", "v3"]);
    assert!(subscribed(&b, "UC9"));
    assert_eq!(b.resume_position("v2").unwrap(), Some(90.0));
}

#[test]
fn bad_payloads_are_skipped() {
    let a = device(&["v1"]);
    let applied = a
        .sync_apply(&[Record {
            kind: Kind::Video,
            key: "v1".into(),
            modified: 5,
            payload: "{not json".into(),
        }])
        .unwrap();
    assert_eq!(applied, Applied::default());
}

#[test]
fn ids_that_arent_youtubes_are_skipped() {
    let db = device(&[]);
    let state = VideoState {
        played_at: Some(1_700_000_000),
        video: Some(VideoMeta {
            title: "t".into(),
            channel_id: "UC1".into(),
            channel_title: "c".into(),
            published: 1_700_000_000,
            duration_secs: Some(600),
            live: false,
        }),
        ..VideoState::default()
    };
    // Ids become URLs and file names.
    let long = "a".repeat(65);
    for bad in [
        "",
        "../../../etc/x",
        "a/b",
        "a.b",
        "a b",
        "a&b=c",
        "é",
        &long,
    ] {
        let applied = db.sync_apply(&[video_record(bad, 5_000, &state)]).unwrap();
        assert_eq!(applied, Applied::default(), "{bad:?}");
        assert_eq!(Record::parse_id(&format!("video/{bad}")), None, "{bad:?}");
    }
    assert!(history_ids(&db).is_empty());
    let good = "dQw4w9WgX-_";
    db.sync_apply(&[video_record(good, 5_000, &state)]).unwrap();
    assert_eq!(history_ids(&db), [good]);
}

#[test]
fn listener_hears_local_changes() {
    let a = device(&["v1"]);
    let heard = std::sync::Arc::new(AtomicU32::new(0));
    let h = heard.clone();
    a.set_sync_listener(move || {
        h.fetch_add(1, Ordering::SeqCst);
    });
    a.set_watched("v1", true).unwrap();
    assert!(heard.load(Ordering::SeqCst) >= 1);
    // The listener may call back in (the lock is released first).
    let db = a.clone();
    a.set_sync_listener(move || {
        db.sync_pending(10).unwrap();
    });
    a.set_watched("v1", false).unwrap();
}

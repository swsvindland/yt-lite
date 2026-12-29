//! Refresh pipeline shared by every [`FeedSource`]:
//! fetch → cache → enrich durations (`videos.list`, 50 ids per call) →
//! classify Shorts (duration first, `/shorts/<id>` probe for borderline cases),
//! and meanwhile vet the channels of feeds YouTube picks ([`channels::vet`]).
//!
//! All of it is blocking and runs off the UI thread.

use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::Result;

use super::{FeedKind, FeedSource, Fetched, Progress, channels};
use crate::auth::{Auth, NotSignedIn};
use crate::config::Config;
use crate::db::{Db, MAX_ENRICH_ATTEMPTS};
use crate::net::{Http, is_unreachable, parallel_map};
use crate::shorts::{self, Decision, LinkHint, Verdict};
use crate::youtube::api::Api;

/// Shared handles for sources and the pipeline. Cheap to share via `Arc`.
pub struct Services {
    pub http: Http,
    pub auth: Auth,
    pub db: Db,
    pub config: Config,
}

/// Bounds per refresh so a first run with many channels can't hammer YouTube.
const MAX_DETAILS_PER_REFRESH: u32 = 5000;
const MAX_PROBES_PER_REFRESH: usize = 400;
const PROBE_CONCURRENCY: usize = 6;

#[derive(Debug, Default, Clone)]
pub struct RefreshStats {
    pub fetched: usize,
    pub new: usize,
    pub enriched: usize,
    pub shorts: usize,
    pub probed: usize,
    pub inconclusive: usize,
}

impl std::fmt::Display for RefreshStats {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} fetched, {} new, {} enriched, {} shorts hidden, {} probed",
            self.fetched, self.new, self.enriched, self.shorts, self.probed
        )?;
        if self.inconclusive > 0 {
            write!(f, ", {} pending", self.inconclusive)?;
        }
        Ok(())
    }
}

pub fn refresh(source: &dyn FeedSource, s: &Services, progress: Progress) -> Result<RefreshStats> {
    let fetched = source.fetch(s, progress)?;
    process(source.kind(), fetched, Vetting::Now, s, progress)
}

/// When a feed's channels are vetted ([`channels::vet`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vetting {
    /// Before `process` returns.
    Now,
    /// By the caller, once it has shown the videos: it's a request per new
    /// channel, and few of them are flagged.
    Later,
}

/// Everything after the fetch, for what a `kind` feed just fetched (a
/// channel's page goes through here too).
pub fn process(
    kind: FeedKind,
    fetched: Fetched,
    vetting: Vetting,
    s: &Services,
    progress: Progress,
) -> Result<RefreshStats> {
    let mut stats = RefreshStats {
        fetched: fetched.items.len(),
        ..RefreshStats::default()
    };
    let linked_shorts = fetched
        .items
        .iter()
        .filter(|i| i.link_hint == LinkHint::ShortsLink)
        .count();
    stats.new = s.db.upsert_items(kind, &fetched.items, &fetched.retain)?;
    let shown: Vec<(String, String)> = if kind.vets_channels() && vetting == Vetting::Now {
        let channel = |i: &super::FeedItem| (i.channel_id.clone(), i.channel_title.clone());
        fetched.items.iter().map(channel).collect()
    } else {
        Vec::new()
    };
    drop(fetched);

    std::thread::scope(|scope| {
        // Neither needs the other, so the refresh takes as long as the slower one.
        scope.spawn(|| {
            if let Err(e) = channels::vet(s, &shown, progress) {
                log::warn!("vetting channels: {e:#}");
            }
        });
        let durations = enrich(s, progress);
        match &durations {
            Ok(n) => stats.enriched = *n,
            Err(e) if e.downcast_ref::<NotSignedIn>().is_some() => {}
            Err(e) => log::warn!("duration enrichment failed: {e:#}"),
        }
        classify(s, wait_for_durations(&durations), &mut stats, progress)
    })?;
    // `/shorts/` links are marked at insert time; count them too.
    stats.shorts += linked_shorts;
    s.db.meta_set(
        &format!("last_refresh.{}", kind.as_str()),
        &chrono::Utc::now().timestamp().to_string(),
    )?;
    if let Err(e) = prune_daily(&s.db) {
        log::warn!("pruning the cache: {e:#}");
    }
    log::info!("refresh {}: {stats}", kind.as_str());
    Ok(stats)
}

/// Old videos no feed lists any more are kept this long (their Shorts
/// verdicts and durations save work if they turn up again soon).
const PRUNE_AFTER_DAYS: u32 = 30;

/// Prunes the cache ([`Db::prune`]) at most once a day.
fn prune_daily(db: &Db) -> Result<()> {
    let now = chrono::Utc::now().timestamp();
    let last: i64 = db
        .meta_get("last_prune")?
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    if now - last < 86_400 {
        return Ok(());
    }
    let pruned = db.prune(PRUNE_AFTER_DAYS)?;
    db.meta_set("last_prune", &now.to_string())?;
    if pruned > 0 {
        log::info!("pruned {pruned} old videos from the cache");
    }
    Ok(())
}

/// Whether videos without a duration stay hidden until the next refresh,
/// rather than being probed now. Only while the API answers, or nothing does:
/// if it's the API that fails (signed out, out of quota), it can go on for
/// days, and new uploads would be missing all that time.
fn wait_for_durations(enriched: &Result<usize>) -> bool {
    match enriched {
        Ok(_) => true,
        Err(e) => is_unreachable(e),
    }
}

fn enrich(s: &Services, progress: Progress) -> Result<usize> {
    let ids = s.db.ids_needing_details(MAX_DETAILS_PER_REFRESH)?;
    if ids.is_empty() {
        return Ok(0);
    }
    let api = Api {
        http: &s.http,
        auth: &s.auth,
    };
    let mut done = 0;
    for chunk in ids.chunks(50) {
        progress(format!("Fetching durations {done}/{}", ids.len()));
        let refs: Vec<&str> = chunk.iter().map(String::as_str).collect();
        let details = api.video_details(&refs)?;
        s.db.store_details(&refs, &details)?;
        done += chunk.len();
    }
    Ok(done)
}

fn classify(
    s: &Services,
    wait_for_durations: bool,
    stats: &mut RefreshStats,
    progress: Progress,
) -> Result<()> {
    let pending = s.db.unclassified(20_000)?;
    let mut verdicts = Vec::new();
    let mut to_probe = Vec::new();
    for v in &pending {
        match shorts::classify(v.link_hint, v.duration) {
            Decision::Final(verdict) => verdicts.push((v.id.clone(), verdict)),
            Decision::NeedsProbe => to_probe.push(v.id.clone()),
            // While the API can't be asked, or once it has given up on the id,
            // the probe is the only signal left.
            Decision::NeedsDuration
                if !wait_for_durations || v.enrich_attempts >= MAX_ENRICH_ATTEMPTS =>
            {
                to_probe.push(v.id.clone())
            }
            Decision::NeedsDuration => {}
        }
    }
    to_probe.truncate(MAX_PROBES_PER_REFRESH);

    if !to_probe.is_empty() {
        let total = to_probe.len();
        let done = AtomicUsize::new(0);
        let results = parallel_map(&to_probe, PROBE_CONCURRENCY, |id| {
            let n = done.fetch_add(1, Ordering::Relaxed) + 1;
            if n.is_multiple_of(10) || n == total {
                progress(format!("Checking for Shorts {n}/{total}"));
            }
            s.http.probe_short(id)
        });
        stats.probed = total;
        for (id, r) in to_probe.into_iter().zip(results) {
            match r {
                Ok(Some(v)) => verdicts.push((id, v)),
                Ok(None) => stats.inconclusive += 1,
                Err(e) => {
                    stats.inconclusive += 1;
                    log::warn!("shorts probe {id} failed: {e:#}");
                }
            }
        }
    }
    stats.shorts = verdicts
        .iter()
        .filter(|(_, v)| *v == Verdict::Short)
        .count();
    s.db.set_verdicts(&verdicts)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use anyhow::anyhow;

    use super::*;
    use crate::net::ApiError;

    #[test]
    fn a_failing_api_does_not_hide_new_videos() {
        assert!(wait_for_durations(&Ok(3)), "the rest come next time");
        // The API won't say, so the probe decides.
        let quota = ApiError {
            status: 403,
            body: r#"{"error":{"code":403,"message":"quotaExceeded"}}"#.into(),
        };
        for e in [
            NotSignedIn.into(),
            anyhow!(quota),
            anyhow!("reading credential store"),
        ] {
            assert!(!wait_for_durations(&Err(e)));
        }
        // No connection: a probe wouldn't get through either.
        let offline = anyhow!(ureq::Error::HostNotFound).context("refreshing access token");
        assert!(wait_for_durations(&Err(offline)));
    }
}

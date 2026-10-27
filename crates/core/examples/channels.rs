//! Vet channels the way For you, Explore and Search do, and print what their
//! About panels say: when they joined, subscribers, videos, uploads a week,
//! For you's trust factor, and whether they look mass-produced.
//!
//!     cargo run -p yt-lite-core --example channels -- <UC… id or search query>…
//!
//! A query vets the channels a channel search finds. Handy for tuning the
//! rules in `feed/channels.rs` against real channels.

use chrono::{DateTime, Utc};
use yt_lite_core::feed::channels::{ChannelStats, low_effort, trust};
use yt_lite_core::net::Http;
use yt_lite_core::youtube::channel;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    assert!(!args.is_empty(), "usage: channels <UC… id or query>…");
    let http = Http::new();
    let mut ids = Vec::new();
    for arg in &args {
        if arg.starts_with("UC") && arg.len() == 24 {
            ids.push((arg.clone(), String::new()));
        } else {
            for c in channel::search(&http, arg)? {
                ids.push((c.channel_id, c.title));
            }
        }
    }
    let now = Utc::now().timestamp();
    println!(
        "{:<24} {:<28} {:>10} {:>11} {:>7} {:>6} {:>5}  flag",
        "id", "title", "joined", "subscribers", "videos", "/week", "trust"
    );
    for (id, title) in ids {
        let Some(a) = channel::about(&http, &id)? else {
            println!("{id:<24} {title:<28} (no About panel)");
            continue;
        };
        let stats = ChannelStats::from(&a);
        let joined = a
            .joined
            .and_then(|j| DateTime::from_timestamp(j, 0))
            .map_or("?".into(), |d| d.format("%Y-%m-%d").to_string());
        let per_week = match (a.joined, a.videos) {
            (Some(j), Some(v)) => {
                format!("{:.1}", v as f64 / ((now - j) as f64 / 604_800.0).max(4.0))
            }
            _ => "?".into(),
        };
        let name: String = if title.is_empty() {
            a.handle.clone().unwrap_or_default()
        } else {
            title
        }
        .chars()
        .take(28)
        .collect();
        println!(
            "{id:<24} {name:<28} {joined:>10} {:>11} {:>7} {per_week:>6} {:>5.2}  {}",
            a.subscribers.map_or("hidden".into(), |n| n.to_string()),
            a.videos.map_or("?".into(), |n| n.to_string()),
            trust(Some(&stats), now),
            if low_effort(&stats, now) {
                "LOW EFFORT"
            } else {
                ""
            }
        );
    }
    Ok(())
}

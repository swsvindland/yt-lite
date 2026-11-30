//! Fetch a video's details the way every app's details view does: views,
//! likes, estimated dislikes (Return YouTube Dislike), the date and the
//! description with its links.
//!
//!     cargo run -p yt-lite-core --example details -- <video id>…

use std::time::Instant;

use yt_lite_core::net::Http;
use yt_lite_core::youtube::details::{self, Link};

fn main() -> anyhow::Result<()> {
    let ids: Vec<String> = std::env::args().skip(1).collect();
    assert!(!ids.is_empty(), "usage: details <video id>…");
    let http = Http::new();
    for id in &ids {
        let started = Instant::now();
        let info = details::fetch(&http, id)?;
        println!("{id} in {:.2} s", started.elapsed().as_secs_f64());
        println!("  views:    {:?}", info.views);
        println!("  likes:    {:?}", info.likes);
        println!("  dislikes: {:?} (estimated)", info.dislikes);
        println!("  date:     {:?}", info.date_text);
        let text: String = info.description.iter().map(|p| p.text.as_str()).collect();
        println!("  description: {} chars", text.chars().count());
        for p in &info.description {
            match &p.link {
                Some(Link::Url(url)) => println!("    link {:?} -> {url}", p.text),
                Some(Link::Seek(s)) => println!("    seek {:?} -> {s} s", p.text),
                None => {}
            }
        }
    }
    Ok(())
}

//! Channels, from InnerTube as the logged-out WEB client: a channel's header
//! and Videos tab (with continuations), its About panel (when it joined,
//! subscribers, videos, views), and channel search.
//!
//! The About panel is a `browse` continuation whose token youtube.com takes
//! from the header; it's built here instead, so vetting a channel takes one
//! request (verified 2026-10-27 with any UUID in it).

use anyhow::{Result, anyhow};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE};
use chrono::{NaiveDate, Utc};
use serde_json::{Value, json};

use super::listing::{self, text};
use crate::feed::FeedItem;
use crate::net::Http;

/// The Videos tab, newest first: `{2: "videos", 110: {3: {15: {}}}}`.
const VIDEOS_TAB: &str = "EgZ2aWRlb3PyBgQKAjoA";
/// Search filter: channels only (`{2: {2: 2}}`).
const CHANNELS_FILTER: &str = "EgIQAg==";

/// A channel as its page header or a search result shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChannelSummary {
    pub channel_id: String,
    pub title: String,
    /// "@3blue1brown".
    pub handle: Option<String>,
    pub avatar: Option<String>,
    /// `None` when the channel hides it.
    pub subscribers: Option<u64>,
    pub videos: Option<u64>,
    pub description: Option<String>,
}

/// A channel's About panel.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct About {
    pub channel_id: String,
    pub handle: Option<String>,
    pub subscribers: Option<u64>,
    /// Every upload, Shorts and past live streams included.
    pub videos: Option<u64>,
    pub views: Option<u64>,
    /// When the channel was created (unix seconds, midnight UTC).
    pub joined: Option<i64>,
    pub country: Option<String>,
    pub description: Option<String>,
}

/// One page of a channel's uploads.
pub struct VideosPage {
    /// On the first page only.
    pub channel: Option<ChannelSummary>,
    pub items: Vec<FeedItem>,
    /// For the next page.
    pub continuation: Option<String>,
}

/// Blocking. The About panel of `channel_id`; `None` if the channel has
/// none (terminated, or not a channel).
pub fn about(http: &Http, channel_id: &str) -> Result<Option<About>> {
    let resp = listing::web_request(
        http,
        "browse",
        json!({ "continuation": about_token(channel_id)? }),
    )?;
    Ok(parse_about(&resp))
}

/// Blocking. The first page of `channel_id`'s Videos tab (about 30), or
/// the page after `continuation`. `title` names the channel on continuation
/// pages, which have no header.
pub fn videos(
    http: &Http,
    channel_id: &str,
    title: &str,
    continuation: Option<&str>,
) -> Result<VideosPage> {
    let body = match continuation {
        Some(token) => json!({ "continuation": token }),
        None => json!({ "browseId": channel_id, "params": VIDEOS_TAB }),
    };
    let resp = listing::web_request(http, "browse", body)?;
    Ok(parse_videos(&resp, channel_id, title))
}

/// Blocking. First page of channels matching `query` (about 20).
pub fn search(http: &Http, query: &str) -> Result<Vec<ChannelSummary>> {
    let resp = listing::web_request(
        http,
        "search",
        json!({ "query": query, "params": CHANNELS_FILTER }),
    )?;
    Ok(parse_search(&resp))
}

/// `{80226972: {2: channel_id, 3: urlencode(base64({110: {3: {19: {1: uuid}}}}))}}`,
/// the token of youtube.com's "more about this channel" panel.
fn about_token(channel_id: &str) -> Result<String> {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).map_err(|e| anyhow!("getrandom: {e}"))?;
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    let uuid = format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    );
    let params = field(110, &field(3, &field(19, &field(1, uuid.as_bytes()))));
    let params = url::form_urlencoded::byte_serialize(STANDARD.encode(params).as_bytes())
        .collect::<String>();
    let mut inner = field(2, channel_id.as_bytes());
    inner.extend(field(3, params.as_bytes()));
    Ok(URL_SAFE.encode(field(80_226_972, &inner)))
}

/// A length-delimited protobuf field.
fn field(number: u64, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 6);
    varint(&mut out, number << 3 | 2);
    varint(&mut out, data.len() as u64);
    out.extend_from_slice(data);
    out
}

fn varint(out: &mut Vec<u8>, mut n: u64) {
    while n >= 0x80 {
        out.push((n as u8) | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

fn parse_about(resp: &Value) -> Option<About> {
    let a = find_key(resp, "aboutChannelViewModel")?;
    let s = |key: &str| {
        a[key]
            .as_str()
            .or_else(|| a[key]["content"].as_str())
            .map(str::to_string)
    };
    Some(About {
        channel_id: s("channelId")?,
        handle: s("canonicalChannelUrl").and_then(|u| handle_from_url(&u)),
        subscribers: s("subscriberCountText").and_then(|t| parse_count(&t)),
        videos: s("videoCountText").and_then(|t| parse_count(&t)),
        views: s("viewCountText").and_then(|t| parse_count(&t)),
        joined: s("joinedDateText").and_then(|t| parse_joined(&t)),
        country: s("country"),
        description: s("description").filter(|d| !d.is_empty()),
    })
}

fn parse_videos(resp: &Value, channel_id: &str, title: &str) -> VideosPage {
    let channel = resp.get("header").map(|_| parse_header(resp, channel_id));
    let title = channel.as_ref().map_or(title, |c| c.title.as_str());
    // Only the tab's contents and continuation actions: the header has
    // continuations of its own (the About panel).
    let mut items = Vec::new();
    let mut continuation = None;
    for part in [&resp["contents"], &resp["onResponseReceivedActions"]] {
        items.extend(listing::parse(part, Utc::now()));
        continuation = continuation.or_else(|| find_continuation(part));
    }
    for item in &mut items {
        // Collaborations name every channel; this page is this one's.
        item.channel_id = channel_id.to_string();
        item.channel_title = title.to_string();
    }
    VideosPage {
        channel,
        items,
        continuation,
    }
}

/// `pageHeaderViewModel` for the counts and handle; `channelMetadataRenderer`
/// for the title, avatar and description.
fn parse_header(resp: &Value, channel_id: &str) -> ChannelSummary {
    let md = &resp["metadata"]["channelMetadataRenderer"];
    let header = &resp["header"]["pageHeaderRenderer"];
    let mut c = ChannelSummary {
        channel_id: channel_id.to_string(),
        title: md["title"]
            .as_str()
            .or_else(|| header["pageTitle"].as_str())
            .unwrap_or_default()
            .to_string(),
        avatar: best_image(&md["avatar"]["thumbnails"]),
        description: md["description"]
            .as_str()
            .filter(|d| !d.is_empty())
            .map(str::to_string),
        ..ChannelSummary::default()
    };
    let rows = header["content"]["pageHeaderViewModel"]["metadata"]["contentMetadataViewModel"]
        ["metadataRows"]
        .as_array();
    let parts = rows
        .into_iter()
        .flatten()
        .filter_map(|r| r["metadataParts"].as_array())
        .flatten()
        .filter_map(|p| p["text"]["content"].as_str());
    for part in parts {
        read_count_text(&mut c, part);
    }
    c
}

/// Sorts out "@handle", "8.72M subscribers" and "247 videos", which search
/// results don't always put in the fields their names say.
fn read_count_text(c: &mut ChannelSummary, text: &str) {
    let lower = text.to_ascii_lowercase();
    if text.starts_with('@') {
        c.handle = Some(text.to_string());
    } else if lower.contains("subscriber") {
        c.subscribers = parse_count(text);
    } else if lower.contains("video") {
        c.videos = parse_count(text);
    }
}

fn parse_search(resp: &Value) -> Vec<ChannelSummary> {
    let mut out = Vec::new();
    collect_channels(resp, &mut out);
    out
}

fn collect_channels(v: &Value, out: &mut Vec<ChannelSummary>) {
    match v {
        Value::Object(map) => {
            if let Some(r) = map.get("channelRenderer") {
                if let Some(c) = parse_channel_renderer(r) {
                    out.push(c);
                }
                return;
            }
            for child in map.values() {
                collect_channels(child, out);
            }
        }
        Value::Array(items) => {
            for child in items {
                collect_channels(child, out);
            }
        }
        _ => {}
    }
}

fn parse_channel_renderer(r: &Value) -> Option<ChannelSummary> {
    let mut c = ChannelSummary {
        channel_id: r["channelId"].as_str()?.to_string(),
        title: text(&r["title"])?,
        avatar: best_image(&r["thumbnail"]["thumbnails"]),
        description: text(&r["descriptionSnippet"]).filter(|d| !d.is_empty()),
        ..ChannelSummary::default()
    };
    // As of 2026-10, `subscriberCountText` holds the handle and
    // `videoCountText` the subscribers.
    for key in ["subscriberCountText", "videoCountText"] {
        if let Some(t) = text(&r[key]) {
            read_count_text(&mut c, &t);
        }
    }
    Some(c)
}

/// The largest of `[{url, width, height}]`, as an https URL.
fn best_image(thumbnails: &Value) -> Option<String> {
    let url = thumbnails
        .as_array()?
        .iter()
        .max_by_key(|t| t["width"].as_u64().unwrap_or(0))?["url"]
        .as_str()?;
    Some(match url.strip_prefix("//") {
        Some(rest) => format!("https://{rest}"),
        None => url.to_string(),
    })
}

fn find_key<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    match v {
        Value::Object(map) => map
            .get(key)
            .or_else(|| map.values().find_map(|c| find_key(c, key))),
        Value::Array(items) => items.iter().find_map(|c| find_key(c, key)),
        _ => None,
    }
}

fn find_continuation(v: &Value) -> Option<String> {
    find_key(v, "continuationItemRenderer")?["continuationEndpoint"]["continuationCommand"]["token"]
        .as_str()
        .map(str::to_string)
}

/// "http://www.youtube.com/@3blue1brown" -> "@3blue1brown".
fn handle_from_url(url: &str) -> Option<String> {
    let last = url.trim_end_matches('/').rsplit('/').next()?;
    last.starts_with('@').then(|| last.to_string())
}

/// "8.72M subscribers", "1,862 videos", "789,205,977 views", "1 video".
pub fn parse_count(text: &str) -> Option<u64> {
    let first = text.split_whitespace().next()?.replace(',', "");
    let (num, mult) = match first.chars().last()? {
        'K' | 'k' => (&first[..first.len() - 1], 1e3),
        'M' => (&first[..first.len() - 1], 1e6),
        'B' => (&first[..first.len() - 1], 1e9),
        _ => (first.as_str(), 1.0),
    };
    let n: f64 = num.parse().ok()?;
    Some((n * mult).round() as u64)
}

/// "Joined Mar 3, 2015" -> unix seconds.
fn parse_joined(text: &str) -> Option<i64> {
    let date = text.trim().strip_prefix("Joined")?.trim();
    let d = NaiveDate::parse_from_str(date, "%b %d, %Y").ok()?;
    Some(d.and_hms_opt(0, 0, 0)?.and_utc().timestamp())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shorts::LinkHint;

    const VIDEOS: &str = include_str!("../../tests/fixtures/channel_videos.json");
    const MORE: &str = include_str!("../../tests/fixtures/channel_videos_more.json");
    const ABOUT: &str = include_str!("../../tests/fixtures/channel_about.json");
    const SEARCH: &str = include_str!("../../tests/fixtures/search_channels.json");

    const ID: &str = "UCYO_jab_esuFRV4b17AJtAw";

    #[test]
    fn parses_header_and_first_page() {
        let v: Value = serde_json::from_str(VIDEOS).unwrap();
        let page = parse_videos(&v, ID, "");
        let c = page.channel.unwrap();
        assert_eq!(c.title, "3Blue1Brown");
        assert_eq!(c.handle.as_deref(), Some("@3blue1brown"));
        assert_eq!(c.subscribers, Some(8_720_000));
        assert_eq!(c.videos, Some(247));
        assert!(
            c.avatar
                .unwrap()
                .starts_with("https://yt3.googleusercontent.com/")
        );
        assert!(c.description.unwrap().starts_with("My name is Grant"));

        let ids: Vec<_> = page.items.iter().map(|i| i.video_id.as_str()).collect();
        assert_eq!(
            ids,
            ["LKrwhjOI8Nc", "Nbwv5wHQoj0", "GlYgs6v2YfU", "l6DKRf-fAAM"]
        );
        // The collaboration ("3Blue1Brown and PolyaMath") is this channel's too.
        assert!(
            page.items
                .iter()
                .all(|i| i.channel_id == ID && i.channel_title == "3Blue1Brown")
        );
        let first = &page.items[0];
        assert_eq!(first.duration.unwrap().secs, 40 * 60 + 44);
        assert_eq!(first.link_hint, LinkHint::WatchLink);
        // "11 days ago", from the only metadata row.
        let age = Utc::now() - first.published;
        assert_eq!(age.num_days(), 11);
        // Not one of the header's About-panel continuations.
        let token = page.continuation.unwrap();
        assert!(token.starts_with("4qmFsgLZ"), "{token}");
    }

    #[test]
    fn parses_continuation_page() {
        let v: Value = serde_json::from_str(MORE).unwrap();
        let page = parse_videos(&v, ID, "3Blue1Brown");
        assert!(page.channel.is_none());
        let ids: Vec<_> = page.items.iter().map(|i| i.video_id.as_str()).collect();
        assert_eq!(ids, ["KTzGBJPuJwM", "6a1fLEToyvU", "aXRTczANuIs"]);
        assert!(page.items.iter().all(|i| i.channel_title == "3Blue1Brown"));
        assert!(page.items.iter().all(|i| i.duration.is_some()));
        assert!(page.continuation.is_some());
    }

    #[test]
    fn parses_about_panel() {
        let v: Value = serde_json::from_str(ABOUT).unwrap();
        let a = parse_about(&v).unwrap();
        assert_eq!(a.channel_id, "UCBJycsmduvYEL83R_U4JriQ");
        assert_eq!(a.handle.as_deref(), Some("@mkbhd"));
        assert_eq!(a.subscribers, Some(21_400_000));
        assert_eq!(a.videos, Some(1862));
        assert_eq!(a.views, Some(5_831_922_293));
        assert_eq!(
            a.joined,
            Some(
                NaiveDate::from_ymd_opt(2008, 3, 21)
                    .unwrap()
                    .and_hms_opt(0, 0, 0)
                    .unwrap()
                    .and_utc()
                    .timestamp()
            )
        );
        assert_eq!(a.country.as_deref(), Some("United States"));
    }

    #[test]
    fn parses_channel_search() {
        let v: Value = serde_json::from_str(SEARCH).unwrap();
        let channels = parse_search(&v);
        assert_eq!(channels.len(), 4);
        let c = &channels[0];
        assert_eq!(c.channel_id, ID);
        assert_eq!(c.title, "3Blue1Brown");
        assert_eq!(c.handle.as_deref(), Some("@3blue1brown"));
        assert_eq!(c.subscribers, Some(8_720_000));
        assert!(c.avatar.as_deref().unwrap().starts_with("https://"));
        assert_eq!(channels[1].subscribers, Some(284_000));
    }

    #[test]
    fn about_token_matches_youtube_layout() {
        let token = about_token(ID).unwrap();
        let raw = URL_SAFE.decode(&token).unwrap();
        // field 80226972, length-delimited
        assert_eq!(&raw[..5], &[0xe2, 0xa9, 0x85, 0xb2, 0x02]);
        let s = String::from_utf8_lossy(&raw);
        assert!(s.contains(ID));
        assert!(s.contains("8gYrGimaASYKJ"), "{s}");
    }

    #[test]
    fn counts_and_dates() {
        assert_eq!(parse_count("8.72M subscribers"), Some(8_720_000));
        assert_eq!(parse_count("284K subscribers"), Some(284_000));
        assert_eq!(parse_count("1,862 videos"), Some(1862));
        assert_eq!(parse_count("1 video"), Some(1));
        assert_eq!(parse_count("1.2B views"), Some(1_200_000_000));
        assert_eq!(parse_count("No videos"), None);
        assert_eq!(parse_count(""), None);
        assert!(parse_joined("Joined Mar 3, 2015").is_some());
        assert_eq!(parse_joined("Mar 3, 2015"), None);
        assert_eq!(
            handle_from_url("http://www.youtube.com/@mkbhd").as_deref(),
            Some("@mkbhd")
        );
        assert_eq!(handle_from_url("http://www.youtube.com/channel/UCx"), None);
    }
}

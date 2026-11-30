//! A video's details from the InnerTube `next` endpoint (the request behind
//! youtube.com's watch page): views, likes, the publish date and the
//! description with its links. Works logged out. Estimated dislikes come
//! from Return YouTube Dislike, since YouTube hid its own in 2021.

use std::time::Duration;

use anyhow::{Result, anyhow};
use serde_json::{Value, json};
use url::Url;

use super::listing;
use crate::net::Http;

pub const RYD_BASE: &str = "https://returnyoutubedislikeapi.com";
/// Counted from when both requests start; `next` usually takes 0.3–0.8 s,
/// so a slow dislike server holds the rest up by about a second at most.
pub const RYD_TIMEOUT: Duration = Duration::from_millis(1500);

/// What a details view shows. Every field is optional: YouTube's watch page
/// changes shape now and then, and a count it hides (or one this can't read)
/// is unknown, never zero.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VideoInfo {
    pub views: Option<u64>,
    /// `None` when the creator hides the count.
    pub likes: Option<u64>,
    /// Return YouTube Dislike's estimate; `None` if it didn't answer in time.
    pub dislikes: Option<u64>,
    /// As YouTube writes it: "Apr 23, 2005", "Premiered Apr 23, 2005".
    pub date_text: Option<String>,
    /// In order; the parts' text joined is the whole description.
    pub description: Vec<DescriptionPart>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DescriptionPart {
    pub text: String,
    pub link: Option<Link>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Link {
    /// Open in the browser.
    Url(String),
    /// A timestamp in this video, in seconds.
    Seek(u32),
}

/// Blocking. One `next` request, with Return YouTube Dislike alongside it.
/// A failed or slow dislike lookup leaves `dislikes` unknown and never fails
/// the call.
pub fn fetch(http: &Http, video_id: &str) -> Result<VideoInfo> {
    fetch_with(http, video_id, RYD_BASE, RYD_TIMEOUT)
}

pub(crate) fn fetch_with(
    http: &Http,
    video_id: &str,
    ryd_base: &str,
    ryd_timeout: Duration,
) -> Result<VideoInfo> {
    std::thread::scope(|scope| {
        let dislikes = scope.spawn(|| {
            let url = format!("{ryd_base}/votes?videoId={video_id}");
            let body = http.get_text_with_timeout(&url, ryd_timeout)?;
            parse_dislikes(&body).ok_or_else(|| anyhow!("no dislike count in the answer"))
        });
        let next = listing::web_request(http, "next", json!({ "videoId": video_id }));
        let dislikes = match dislikes.join() {
            Ok(Ok(n)) => Some(n),
            Ok(Err(e)) => {
                log::warn!("dislikes for {video_id}: {e:#}");
                None
            }
            Err(_) => None,
        };
        let mut info = parse(&next?, video_id);
        info.dislikes = dislikes;
        Ok(info)
    })
}

/// Reads a `next` response (WEB client, `hl=en`). Pure; tested with saved
/// responses. `dislikes` is always `None` here: see [`parse_dislikes`].
pub fn parse(next: &Value, video_id: &str) -> VideoInfo {
    let contents = &next["contents"]["twoColumnWatchNextResults"]["results"]["results"]["contents"];
    let primary = item(contents, "videoPrimaryInfoRenderer");
    let secondary = item(contents, "videoSecondaryInfoRenderer");
    let panel = description_panel(next);
    let header = panel.and_then(|p| item(&p["items"], "videoDescriptionHeaderRenderer"));

    let views = primary
        .and_then(|p| text(&p["viewCount"]["videoViewCountRenderer"]["viewCount"]))
        .and_then(|t| leading_number(&t))
        .or_else(|| {
            header
                .and_then(|h| factoid(h, "Views"))
                .and_then(|t| compact_number(&t))
        });

    let likes = primary
        .and_then(|p| {
            find_str(
                &p["videoActions"]["menuRenderer"]["topLevelButtons"][0]
                    ["segmentedLikeDislikeButtonViewModel"],
                |s| s.contains(LIKES_MARKER),
            )
        })
        .and_then(|s| leading_number(&s[s.find(LIKES_MARKER)? + LIKES_MARKER.len()..]))
        .or_else(|| header.and_then(|h| factoid(h, "Likes")).and_then(|t| compact_number(&t)));

    let date_text = primary
        .and_then(|p| text(&p["dateText"]))
        .or_else(|| header.and_then(|h| text(&h["publishDate"])));

    let body = panel
        .and_then(|p| item(&p["items"], "expandableVideoDescriptionBodyRenderer"))
        .map(|b| &b["attributedDescriptionBodyText"])
        .filter(|b| b["content"].is_string())
        .or_else(|| secondary.map(|s| &s["attributedDescription"]));

    VideoInfo {
        views,
        likes,
        dislikes: None,
        date_text,
        description: body.map(|b| description(b, video_id)).unwrap_or_default(),
    }
}

/// Return YouTube Dislike's `/votes` answer -> its dislike estimate.
pub fn parse_dislikes(body: &str) -> Option<u64> {
    serde_json::from_str::<Value>(body).ok()?["dislikes"].as_u64()
}

/// The like button's accessibility text: "like this video along with
/// 20,156,766 other people".
const LIKES_MARKER: &str = "along with ";

/// The first `{key: ...}` object in a list of renderers.
fn item<'a>(list: &'a Value, key: &str) -> Option<&'a Value> {
    list.as_array()?.iter().find_map(|i| i.get(key))
}

fn description_panel(next: &Value) -> Option<&Value> {
    next["engagementPanels"].as_array()?.iter().find_map(|p| {
        p["engagementPanelSectionListRenderer"]["content"]
            .get("structuredDescriptionContentRenderer")
    })
}

/// `simpleText`, or the joined `runs`.
fn text(v: &Value) -> Option<String> {
    if let Some(s) = v["simpleText"].as_str() {
        return Some(s.to_string());
    }
    let runs = v["runs"].as_array()?;
    Some(runs.iter().filter_map(|r| r["text"].as_str()).collect())
}

/// The description header's factoid with this label ("Views", "Likes").
fn factoid(header: &Value, label: &str) -> Option<String> {
    header["factoid"].as_array()?.iter().find_map(|f| {
        let r = f
            .get("factoidRenderer")
            .or_else(|| f["viewCountFactoidRenderer"]["factoid"].get("factoidRenderer"))?;
        (text(&r["label"])? == label).then(|| text(&r["value"]))?
    })
}

/// "449,765,213 views" -> 449765213.
fn leading_number(s: &str) -> Option<u64> {
    let digits: String = s
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == ',')
        .filter(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

/// "20M", "319K", "1.2B", "1,234" -> a count; "N/A" -> None.
fn compact_number(s: &str) -> Option<u64> {
    let s = s.trim().replace(',', "");
    let (num, scale) = match s.chars().last()? {
        'K' => (&s[..s.len() - 1], 1e3),
        'M' => (&s[..s.len() - 1], 1e6),
        'B' => (&s[..s.len() - 1], 1e9),
        _ => (s.as_str(), 1.0),
    };
    let n: f64 = num.parse().ok()?;
    (n >= 0.0).then(|| (n * scale).round() as u64)
}

/// The first string anywhere under `v` that `pred` accepts.
fn find_str(v: &Value, pred: impl Fn(&str) -> bool + Copy) -> Option<String> {
    match v {
        Value::String(s) if pred(s) => Some(s.clone()),
        Value::Object(map) => map.values().find_map(|c| find_str(c, pred)),
        Value::Array(items) => items.iter().find_map(|c| find_str(c, pred)),
        _ => None,
    }
}

/// Cuts an `attributedDescription`-style text into plain parts and links.
/// `commandRuns` offsets count UTF-16 code units (as in JavaScript), so the
/// text is cut as UTF-16; apps never see offsets.
fn description(body: &Value, video_id: &str) -> Vec<DescriptionPart> {
    let Some(content) = body["content"].as_str() else {
        return Vec::new();
    };
    let units: Vec<u16> = content.encode_utf16().collect();
    let mut runs: Vec<(usize, usize, Option<Link>)> = body["commandRuns"]
        .as_array()
        .map(|runs| {
            runs.iter()
                .filter_map(|r| {
                    let start = r["startIndex"].as_u64()? as usize;
                    let len = r["length"].as_u64()? as usize;
                    (len > 0 && start + len <= units.len())
                        .then(|| (start, len, link(&r["onTap"]["innertubeCommand"], video_id)))
                })
                .collect()
        })
        .unwrap_or_default();
    runs.sort_by_key(|r| r.0);

    let mut parts = Vec::new();
    let mut pos = 0;
    for (start, len, link) in runs {
        if start < pos {
            continue; // overlaps the previous run
        }
        push_part(&mut parts, &units[pos..start], None);
        push_part(&mut parts, &units[start..start + len], link);
        pos = start + len;
    }
    push_part(&mut parts, &units[pos..], None);
    parts
}

/// Appends a part, joining plain text onto plain text.
fn push_part(parts: &mut Vec<DescriptionPart>, units: &[u16], link: Option<Link>) {
    if units.is_empty() {
        return;
    }
    let text = String::from_utf16_lossy(units);
    match (link, parts.last_mut()) {
        (None, Some(last)) if last.link.is_none() => last.text.push_str(&text),
        (link, _) => parts.push(DescriptionPart { text, link }),
    }
}

/// Where a description link goes: a timestamp in this video, a web page
/// (YouTube's redirect unwrapped), or another youtube.com page (a video,
/// channel or hashtag).
fn link(cmd: &Value, video_id: &str) -> Option<Link> {
    let watch = &cmd["watchEndpoint"];
    if watch["videoId"].as_str() == Some(video_id) {
        let secs = watch["startTimeSeconds"].as_u64().unwrap_or(0);
        return Some(Link::Seek(u32::try_from(secs).unwrap_or(u32::MAX)));
    }
    let url = match cmd["urlEndpoint"]["url"].as_str() {
        Some(url) => unwrap_redirect(url),
        None => absolute(cmd["commandMetadata"]["webCommandMetadata"]["url"].as_str()?),
    };
    // Apps hand these to the system to open: web pages only.
    is_web(&url).then_some(Link::Url(url))
}

fn is_web(url: &str) -> bool {
    Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "http" | "https"))
}

/// `https://www.youtube.com/redirect?...&q=<url>` -> `<url>`.
fn unwrap_redirect(url: &str) -> String {
    let url = absolute(url);
    if let Ok(parsed) = Url::parse(&url)
        && parsed.host_str() == Some("www.youtube.com")
        && parsed.path() == "/redirect"
        && let Some((_, q)) = parsed.query_pairs().find(|(k, _)| k == "q")
    {
        return q.into_owned();
    }
    url
}

fn absolute(path: &str) -> String {
    if path.starts_with('/') {
        format!("https://www.youtube.com{path}")
    } else {
        path.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ZOO: &str = include_str!("../../tests/fixtures/next_details.json");
    const EMOJI: &str = include_str!("../../tests/fixtures/next_details_emoji.json");
    const HIDDEN: &str = include_str!("../../tests/fixtures/next_details_hidden_likes.json");
    const RYD: &str = include_str!("../../tests/fixtures/ryd_votes.json");

    fn json(s: &str) -> serde_json::Value {
        serde_json::from_str(s).unwrap()
    }

    #[test]
    fn counts_and_date() {
        let i = parse(&json(ZOO), "jNQXAC9IVRw");
        assert_eq!(i.views, Some(449_765_213));
        assert_eq!(i.likes, Some(20_156_766));
        assert_eq!(i.date_text.as_deref(), Some("Apr 23, 2005"));
        assert_eq!(i.dislikes, None);
    }

    #[test]
    fn description_concatenates_to_the_full_text() {
        let i = parse(&json(ZOO), "jNQXAC9IVRw");
        let text: String = i.description.iter().map(|p| p.text.as_str()).collect();
        assert!(text.starts_with("Microplastics are accumulating in human brains"));
        assert!(text.ends_with("00:17 End"));
    }

    #[test]
    fn timestamps_are_seeks_including_zero() {
        let i = parse(&json(ZOO), "jNQXAC9IVRw");
        let seeks: Vec<_> = i
            .description
            .iter()
            .filter_map(|p| match p.link {
                Some(Link::Seek(s)) => Some((p.text.as_str(), s)),
                _ => None,
            })
            .collect();
        assert_eq!(seeks, [("00:00", 0), ("00:05", 5), ("00:17", 17)]);
    }

    #[test]
    fn other_videos_are_youtube_urls() {
        let i = parse(&json(ZOO), "jNQXAC9IVRw");
        assert!(i.description.iter().any(|p| p.link
            == Some(Link::Url(
                "https://www.youtube.com/watch?v=0PT5c1z3LL8".into()
            ))));
    }

    #[test]
    fn redirects_are_unwrapped() {
        let i = parse(&json(EMOJI), "kOmt-_Gso14");
        let p = i
            .description
            .iter()
            .find(|p| p.text == "https://forkandembers.com/blogs/recip...")
            .unwrap();
        assert_eq!(
            p.link,
            Some(Link::Url(
                "https://forkandembers.com/blogs/recipes/cebu-lechon-belly-crispy-filipino-pork-belly"
                    .into()
            ))
        );
    }

    #[test]
    fn links_after_emoji_land_on_their_text() {
        let i = parse(&json(EMOJI), "kOmt-_Gso14");
        let p = i
            .description
            .iter()
            .find(|p| p.link == Some(Link::Url("https://lickd.co/".into())))
            .unwrap();
        assert_eq!(p.text, "https://lickd.co");
    }

    #[test]
    fn only_web_links_are_links() {
        let run = |url: &str| {
            serde_json::json!({
                "content": "see here",
                "commandRuns": [{
                    "startIndex": 4, "length": 4,
                    "onTap": { "innertubeCommand": { "urlEndpoint": { "url": url } } }
                }]
            })
        };
        for bad in [
            "javascript:alert(1)",
            "file:///etc/passwd",
            "https://www.youtube.com/redirect?q=javascript%3Aalert(1)",
        ] {
            let parts = description(&run(bad), "x");
            assert_eq!(parts.len(), 1, "{bad} should stay plain text");
            assert_eq!(parts[0].link, None);
        }
        let parts = description(&run("http://example.com/a"), "x");
        assert_eq!(
            parts[1].link,
            Some(Link::Url("http://example.com/a".into()))
        );
    }

    #[test]
    fn hidden_likes_are_unknown() {
        let i = parse(&json(HIDDEN), "mDYifggCD1I");
        assert_eq!(i.likes, None);
        assert_eq!(i.views, Some(1_995_133));
        assert_eq!(i.date_text.as_deref(), Some("Feb 9, 2021"));
    }

    #[test]
    fn junk_is_unknown_not_an_error() {
        assert_eq!(parse(&serde_json::json!({}), "x"), VideoInfo::default());
    }

    #[test]
    fn dislikes_from_ryd() {
        assert_eq!(parse_dislikes(RYD), Some(452_966));
        assert_eq!(parse_dislikes("not json"), None);
        assert_eq!(parse_dislikes(r#"{"likes":3}"#), None);
    }
}

//! Debug builds only: drive the app from a script and save screenshots,
//! for checking the UI without clicking (and on headless machines).
//!
//! `YT_LITE_GTK_SCRIPT="wait 5; shot subscriptions; size 390 844; ..."`
//! with `YT_LITE_GTK_SHOTS=<folder>` for the PNGs. Steps:
//! `wait SECS`, `shot NAME`, `size W H`, `section NAME`, `search QUERY`,
//! `open-first` (first Subscriptions video), `channel-first`, `play`,
//! `listen`, `back`, `watched-first`, `unwatched-first`, `watched-nth N`
//! (the Nth Subscriptions video, from 0), `download-short` (the shortest
//! Subscriptions video), `scroll [Y]` (scroll the grid on screen to Y and
//! log where it is), `log-video` (the playing video's size), `quit`.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::{glib, graphene};
use yt_lite_ffi::Feed;

use crate::app::Ctx;
use crate::window::Section;

pub fn run(ctx: &Ctx, search: impl Fn(&str) + 'static) {
    let Ok(script) = std::env::var("YT_LITE_GTK_SCRIPT") else {
        return;
    };
    let shots = std::env::var_os("YT_LITE_GTK_SHOTS")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let steps: VecDeque<String> = script
        .split(';')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    next(ctx.clone(), Rc::new(search), shots, steps);
}

fn next(ctx: Ctx, search: Rc<dyn Fn(&str)>, shots: PathBuf, mut steps: VecDeque<String>) {
    let Some(step) = steps.pop_front() else {
        return;
    };
    log::info!("script: {step}");
    let (cmd, arg) = step.split_once(' ').unwrap_or((step.as_str(), ""));
    let mut delay = Duration::from_millis(300);
    match cmd {
        "wait" => delay = Duration::from_secs_f64(arg.parse().unwrap_or(1.0)),
        "shot" => shot(&ctx, &shots.join(format!("{arg}.png"))),
        "size" => {
            let mut it = arg.split_whitespace().filter_map(|n| n.parse::<i32>().ok());
            if let (Some(w), Some(h)) = (it.next(), it.next()) {
                ctx.window.unmaximize();
                ctx.window.set_default_size(w, h);
            }
            delay = Duration::from_secs(1);
        }
        "section" => ctx.go_to(match arg {
            "for-you" => Section::ForYou,
            "explore" => Section::Explore,
            "search" => Section::Search,
            "channels" => Section::SearchChannels,
            "history" => Section::History,
            "downloads" => Section::Downloads,
            "settings" => Section::Settings,
            _ => Section::Subscriptions,
        }),
        "search" => search(arg),
        "open-first" | "channel-first" => {
            let core = ctx.core.clone();
            let c = ctx.clone();
            let channel = cmd == "channel-first";
            crate::bg::spawn(async move {
                let videos = crate::bg::run(move || core.videos(Feed::Subscriptions, false))
                    .await
                    .unwrap_or_default();
                if let Some(v) = videos.first().cloned() {
                    if channel {
                        c.open_channel(&v.channel_id, &v.channel);
                    } else {
                        // One that was stopped partway, to show resume, if any.
                        let v = videos
                            .iter()
                            .find(|v| v.progress.is_some() && !v.watched)
                            .cloned()
                            .unwrap_or(v);
                        let rest = videos
                            .iter()
                            .filter(|o| o.id != v.id)
                            .take(20)
                            .cloned()
                            .collect();
                        c.open_video(v, rest);
                    }
                }
            });
            delay = Duration::from_secs(2);
        }
        "watched-first" | "unwatched-first" | "download-short" => {
            let core = ctx.core.clone();
            let c = ctx.clone();
            let cmd = cmd.to_string();
            crate::bg::spawn(async move {
                let videos = crate::bg::run(move || core.videos(Feed::Subscriptions, false))
                    .await
                    .unwrap_or_default();
                match cmd.as_str() {
                    "download-short" => {
                        let shortest = videos
                            .iter()
                            .filter(|v| !v.live && v.duration_secs.is_some())
                            .min_by_key(|v| v.duration_secs);
                        if let Some(v) = shortest {
                            log::info!("script: downloading {} ({:?} s)", v.id, v.duration_secs);
                            c.download(v.id.clone());
                        }
                    }
                    _ => {
                        if let Some(v) = videos.first() {
                            c.set_watched(v.id.clone(), cmd == "watched-first");
                        }
                    }
                }
            });
            delay = Duration::from_secs(1);
        }
        "scroll" => match visible_grid_scroller(ctx.window.upcast_ref()) {
            Some(s) => {
                if let Ok(y) = arg.parse::<f64>() {
                    s.vadjustment().set_value(y);
                }
                log::info!(
                    "script: scrolled to {} of {}",
                    s.vadjustment().value(),
                    s.vadjustment().upper()
                );
            }
            None => log::warn!("script: no grid on screen"),
        },
        "watched-nth" => {
            let n: usize = arg.parse().unwrap_or(0);
            let core = ctx.core.clone();
            let c = ctx.clone();
            crate::bg::spawn(async move {
                let videos = crate::bg::run(move || core.videos(Feed::Subscriptions, false))
                    .await
                    .unwrap_or_default();
                if let Some(v) = videos.get(n) {
                    log::info!("script: marking {} watched", v.id);
                    c.set_watched(v.id.clone(), true);
                }
            });
            delay = Duration::from_secs(1);
        }
        "log-video" => {
            let watch = ctx
                .nav
                .visible_page()
                .and_then(|p| crate::window::find_watch(&p));
            match watch.and_then(|w| w.video_size()) {
                Some((w, h)) => log::info!("script: video is {w}x{h}"),
                None => log::warn!("script: no video size yet"),
            }
        }
        "play" | "listen" => {
            if let Some(page) = ctx.nav.visible_page() {
                let watch = crate::window::find_watch(&page);
                if let Some(w) = watch {
                    w.play(false, cmd == "listen");
                }
            }
        }
        "back" => {
            ctx.nav.pop();
        }
        "quit" => {
            ctx.window.close();
            return;
        }
        other => log::warn!("script: unknown step {other}"),
    }
    glib::timeout_add_local_once(delay, move || next(ctx, search, shots, steps));
}

/// The scroller of the video grid on screen.
fn visible_grid_scroller(widget: &gtk::Widget) -> Option<gtk::ScrolledWindow> {
    if let Some(s) = widget.downcast_ref::<gtk::ScrolledWindow>()
        && s.is_mapped()
        && s.child().is_some_and(|c| c.is::<gtk::GridView>())
    {
        return Some(s.clone());
    }
    let mut child = widget.first_child();
    while let Some(c) = child {
        if let Some(s) = visible_grid_scroller(&c) {
            return Some(s);
        }
        child = c.next_sibling();
    }
    None
}

fn shot(ctx: &Ctx, path: &std::path::Path) {
    let window = &ctx.window;
    let (w, h) = (window.width(), window.height());
    let paintable = gtk::WidgetPaintable::new(Some(window));
    let snapshot = gtk::Snapshot::new();
    paintable.snapshot(&snapshot, f64::from(w), f64::from(h));
    let Some(node) = snapshot.to_node() else {
        log::warn!("script: nothing to draw");
        return;
    };
    let Some(renderer) = window.renderer() else {
        return;
    };
    let texture = renderer.render_texture(
        &node,
        Some(&graphene::Rect::new(0.0, 0.0, w as f32, h as f32)),
    );
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    match texture.save_to_png(path) {
        Ok(()) => log::info!("script: saved {}", path.display()),
        Err(e) => log::warn!("script: {e}"),
    }
}

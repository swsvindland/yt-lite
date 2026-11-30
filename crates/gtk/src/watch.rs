//! The watch page: player, title, resume / start over, channel and
//! subscribe, actions (download, listen, watched, copy link), the stats
//! strip, and up next. Wide windows put up next beside the player.
//!
//! Playback is GTK's media stream (`gtk::MediaFile`), which GTK implements
//! with GStreamer on Linux; the core resolves the HLS stream URL (or plays
//! a download from its file).

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use adw::prelude::*;
use gtk::{gio, glib};
use yt_lite_ffi::{Channel, DescriptionLink, DescriptionPart, Offline, Playable, Video, VideoInfo};

use crate::app::{Change, Ctx, Playback};
use crate::bg;
use crate::format;
use crate::mpris::{self, Command, Status as PlayStatus, Track};
use crate::search::subscribe_button;
use crate::widgets::{self, Stats, StatsStrip, Thumb};

/// How often the resume point is saved while playing.
const SAVE_EVERY_SECS: u32 = 15;
const SEEK_STEP_US: i64 = 10_000_000;

pub struct Watch {
    ctx: Ctx,
    pub page: adw::NavigationPage,
    weak: Weak<Self>,
    video: RefCell<Video>,

    frame: gtk::Overlay,
    poster: gtk::Picture,
    center: gtk::Box,
    big_play: gtk::Button,
    spinner: gtk::Spinner,
    error: gtk::Label,
    video_widget: gtk::Video,
    audio_bar: gtk::MediaControls,
    fullscreen_button: gtk::Button,

    media: RefCell<Option<gtk::MediaFile>>,
    /// Where to start, once the stream can seek.
    pending_seek: Cell<Option<f64>>,
    /// The next `play` starts here instead of the resume point (a timestamp
    /// in the description).
    start_at: Cell<Option<f64>>,
    live: Cell<bool>,
    audio_only: Cell<bool>,
    fullscreen: Cell<bool>,
    save_timer: RefCell<Option<glib::SourceId>>,
    stream_handlers: RefCell<Vec<glib::SignalHandlerId>>,

    resume: gtk::Button,
    start_over: gtk::Button,
    meta: gtk::Label,
    download_tile: (gtk::Button, gtk::Label),
    watched_tile: (gtk::Button, gtk::Label),
    channel_slot: gtk::Box,
    /// Views, likes, estimated dislikes (`load_info`).
    pub stats: StatsStrip,
    /// YouTube's date for the video ("Apr 23, 2005", "Premiered …"), once
    /// `load_info` has it: more exact than a listing's "3 years ago".
    date_text: RefCell<Option<String>>,
    /// Loading, "Couldn't load details" + Retry, or "Details need a connection".
    info_status: gtk::Box,
    info_spinner: gtk::Spinner,
    info_message: gtk::Label,
    info_retry: gtk::Button,
    description: gtk::Label,
    description_parts: RefCell<Vec<DescriptionPart>>,
    description_expanded: Cell<bool>,
    description_more: gtk::Button,
    /// On the window (its size): disconnected when the page is popped.
    window_handlers: RefCell<Vec<glib::SignalHandlerId>>,
}

impl Watch {
    pub fn new(ctx: &Ctx, video: Video, up_next: Vec<Video>) -> Rc<Self> {
        // Player frame: the poster gives it a 16:9 size; the video covers it.
        let poster = gtk::Picture::builder()
            .content_fit(gtk::ContentFit::Cover)
            .can_shrink(true)
            .paintable(&crate::app::App::thumb_placeholder())
            .build();
        let video_widget = gtk::Video::builder().autoplay(false).visible(false).build();
        video_widget.set_graphics_offload(gtk::GraphicsOffloadEnabled::Enabled);
        let big_play = gtk::Button::builder()
            .icon_name("yt-play-symbolic")
            .tooltip_text("Play")
            .css_classes(["big-play", "circular", "osd"])
            .build();
        let spinner = gtk::Spinner::builder()
            .width_request(40)
            .height_request(40)
            .visible(false)
            .build();
        let error = gtk::Label::builder()
            .wrap(true)
            .justify(gtk::Justification::Center)
            .max_width_chars(48)
            .visible(false)
            .css_classes(["player-error"])
            .build();
        let center = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        center.append(&big_play);
        center.append(&spinner);
        center.append(&error);
        let audio_bar = gtk::MediaControls::builder()
            .valign(gtk::Align::End)
            .visible(false)
            .css_classes(["audio-controls", "osd"])
            .build();
        let fullscreen_button = gtk::Button::builder()
            .icon_name("yt-fullscreen-symbolic")
            .tooltip_text("Fullscreen (F)")
            .halign(gtk::Align::End)
            .valign(gtk::Align::Start)
            .margin_top(8)
            .margin_end(8)
            .visible(false)
            .css_classes(["osd", "circular"])
            .build();
        let frame = gtk::Overlay::builder()
            .child(&poster)
            .overflow(gtk::Overflow::Hidden)
            .css_classes(["player-frame"])
            .build();
        frame.add_overlay(&video_widget);
        frame.add_overlay(&center);
        frame.add_overlay(&audio_bar);
        frame.add_overlay(&fullscreen_button);

        // Title, meta, play buttons.
        let title = gtk::Label::builder()
            .label(&video.title)
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .selectable(true)
            .css_classes(["watch-title"])
            .accessible_role(gtk::AccessibleRole::Heading)
            .build();
        let meta = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .css_classes(["card-meta", "watch-meta"])
            .build();
        let resume = gtk::Button::builder()
            .css_classes(["pill", "suggested-action", "resume"])
            .build();
        let start_over = gtk::Button::builder()
            .label("Start over")
            .css_classes(["pill"])
            .build();
        let play_row = gtk::Box::builder().spacing(8).build();
        play_row.append(&resume);
        play_row.append(&start_over);

        let channel_slot = gtk::Box::builder().spacing(12).build();

        let tile = |icon: &str, label: &str| {
            let text = gtk::Label::builder()
                .label(label)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build();
            let content = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(6)
                .halign(gtk::Align::Center)
                .valign(gtk::Align::Center)
                .build();
            content.append(&gtk::Image::from_icon_name(icon));
            content.append(&text);
            let button = gtk::Button::builder()
                .child(&content)
                .hexpand(true)
                .css_classes(["action-tile"])
                .build();
            (button, text)
        };
        let download_tile = tile("yt-downloads-symbolic", "Download");
        let listen_tile = tile("yt-headphones-symbolic", "Listen");
        let watched_tile = tile("yt-eye-symbolic", "Mark watched");
        let link_tile = tile("yt-link-symbolic", "Copy link");
        let tiles = gtk::Box::builder().spacing(8).homogeneous(true).build();
        tiles.append(&download_tile.0);
        tiles.append(&listen_tile.0);
        tiles.append(&watched_tile.0);
        tiles.append(&link_tile.0);

        let stats = StatsStrip::new();

        let info_spinner = gtk::Spinner::new();
        let info_message = gtk::Label::builder()
            .xalign(0.0)
            .css_classes(["dim-label"])
            .build();
        let info_retry = gtk::Button::builder()
            .label("Retry")
            .css_classes(["flat"])
            .build();
        let info_status = gtk::Box::builder().spacing(10).build();
        info_status.append(&info_spinner);
        info_status.append(&info_message);
        info_status.append(&info_retry);
        let description = gtk::Label::builder()
            .use_markup(true)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .selectable(true)
            .xalign(0.0)
            .visible(false)
            .css_classes(["description"])
            .build();
        let description_more = gtk::Button::builder()
            .label("Show more")
            .halign(gtk::Align::Start)
            .css_classes(["flat"])
            .visible(false)
            .build();

        let main = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(18)
            .hexpand(true)
            .build();
        main.append(&frame);
        let details = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .build();
        details.append(&title);
        details.append(&meta);
        main.append(&details);
        main.append(&play_row);
        main.append(&channel_slot);
        main.append(&tiles);
        main.append(&stats.root);
        main.append(&info_status);
        main.append(&description);
        main.append(&description_more);

        // Up next.
        let side = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(14)
            .width_request(340)
            .hexpand(false)
            .build();
        if !up_next.is_empty() {
            let heading = gtk::Label::builder()
                .label("Up next")
                .xalign(0.0)
                .css_classes(["section-title"])
                .build();
            side.append(&heading);
            let list = gtk::ListBox::builder()
                .selection_mode(gtk::SelectionMode::None)
                .css_classes(["up-next"])
                .build();
            for v in &up_next {
                list.append(&up_next_row(ctx, v));
            }
            let (c, items) = (ctx.clone(), up_next.clone());
            list.connect_row_activated(move |_, row| {
                let i = row.index() as usize;
                if let Some(v) = items.get(i) {
                    c.open_video(v.clone(), items.iter().skip(i + 1).cloned().collect());
                }
            });
            side.append(&list);
        }

        let layout = gtk::Box::builder()
            .spacing(28)
            .margin_start(28)
            .margin_end(28)
            .margin_top(8)
            .margin_bottom(32)
            .build();
        layout.append(&main);
        layout.append(&side);
        let clamp = adw::Clamp::builder()
            .maximum_size(1400)
            .tightening_threshold(1100)
            .child(&layout)
            .build();
        let scroller = widgets::scroller(&clamp);
        let bin = adw::BreakpointBin::builder()
            .width_request(360)
            .height_request(300)
            .child(&scroller)
            .build();
        // Narrow: one column, up next below; the player edge to edge.
        let narrow = adw::Breakpoint::new(
            adw::BreakpointCondition::parse("max-width: 860sp").expect("a valid condition"),
        );
        narrow.add_setter(
            &layout,
            "orientation",
            Some(&gtk::Orientation::Vertical.to_value()),
        );
        narrow.add_setter(&layout, "margin-start", Some(&16.to_value()));
        narrow.add_setter(&layout, "margin-end", Some(&16.to_value()));
        narrow.add_setter(&side, "width-request", Some(&(-1).to_value()));
        bin.add_breakpoint(narrow);

        let header = adw::HeaderBar::builder().show_title(false).build();
        let more = gtk::MenuButton::builder()
            .icon_name("yt-more-symbolic")
            .tooltip_text("More")
            .build();
        header.pack_end(&more);
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&bin));
        let page = adw::NavigationPage::builder()
            .title(&video.title)
            .child(&toolbar)
            .build();

        let this = Rc::new_cyclic(|weak| Self {
            ctx: ctx.clone(),
            page,
            weak: weak.clone(),
            video: RefCell::new(video),
            frame,
            poster,
            center,
            big_play,
            spinner,
            error,
            video_widget,
            audio_bar,
            fullscreen_button,
            media: RefCell::default(),
            pending_seek: Cell::new(None),
            start_at: Cell::new(None),
            live: Cell::new(false),
            audio_only: Cell::new(false),
            fullscreen: Cell::new(false),
            save_timer: RefCell::default(),
            stream_handlers: RefCell::default(),
            resume,
            start_over,
            meta,
            download_tile,
            watched_tile,
            channel_slot,
            stats,
            date_text: RefCell::default(),
            info_status,
            info_spinner,
            info_message,
            info_retry,
            description,
            description_parts: RefCell::default(),
            description_expanded: Cell::new(false),
            description_more,
            window_handlers: RefCell::default(),
        });

        // Wiring.
        let w = this.weak.clone();
        let on = move |f: fn(&Rc<Watch>)| {
            let w = w.clone();
            move || {
                if let Some(this) = w.upgrade() {
                    f(&this);
                }
            }
        };
        let f = on(|t| t.play(false, t.ctx.prefs.borrow().audio_only));
        this.big_play.connect_clicked(move |_| f());
        let f = on(|t| t.play(false, t.ctx.prefs.borrow().audio_only));
        this.resume.connect_clicked(move |_| f());
        let f = on(|t| t.play(true, t.ctx.prefs.borrow().audio_only));
        this.start_over.connect_clicked(move |_| f());
        let f = on(|t| t.play(false, true));
        listen_tile.0.connect_clicked(move |_| f());
        let f = on(|t| t.toggle_fullscreen());
        this.fullscreen_button.connect_clicked(move |_| f());
        let f = on(|t| {
            let v = t.video.borrow().clone();
            t.ctx.set_watched(v.id, !v.watched);
        });
        this.watched_tile.0.connect_clicked(move |_| f());
        let f = on(|t| {
            let v = t.video.borrow().clone();
            match v.offline {
                Offline::No | Offline::Failed => t.ctx.download(v.id),
                Offline::Queued | Offline::Saved | Offline::Smart => t.ctx.remove_download(v.id),
            }
        });
        this.download_tile.0.connect_clicked(move |_| f());
        let f = on(|t| t.load_info());
        this.info_retry.connect_clicked(move |_| f());
        let f = on(|t| t.toggle_description());
        this.description_more.connect_clicked(move |_| f());
        for property in ["default-width", "maximized", "fullscreened"] {
            let w = this.weak.clone();
            let id = ctx
                .window
                .connect_notify_local(Some(property), move |_, _| {
                    if let Some(this) = w.upgrade() {
                        this.check_description_cut();
                    }
                });
            this.window_handlers.borrow_mut().push(id);
        }
        let w = this.weak.clone();
        this.description.connect_activate_link(move |_, uri| {
            match (
                w.upgrade(),
                uri.strip_prefix("seek:").and_then(|s| s.parse().ok()),
            ) {
                (Some(this), Some(secs)) => {
                    this.seek_to(secs);
                    glib::Propagation::Stop
                }
                // A web link: GTK opens it.
                _ => glib::Propagation::Proceed,
            }
        });
        let f = on(|t| t.ctx.copy_link(&t.video.borrow().id));
        link_tile.0.connect_clicked(move |_| f());

        // Double-click the video: fullscreen.
        let click = gtk::GestureClick::new();
        let f = on(|t| t.toggle_fullscreen());
        click.connect_pressed(move |_, n, _, _| {
            if n == 2 {
                f();
            }
        });
        this.video_widget.add_controller(click);

        let menu = crate::grid::video_menu(
            ctx,
            &this.video.borrow(),
            crate::grid::MenuExtras::default(),
            None,
        );
        more.set_popover(Some(&menu));

        this.add_shortcuts();
        this.update_details();
        this.load_poster();
        this.load_channel();
        this.load_info();

        let w = this.weak.clone();
        ctx.listen(move |change| {
            let Some(this) = w.upgrade() else {
                return false;
            };
            if matches!(change, Change::Videos | Change::Downloads) {
                this.reload_video();
            }
            true
        });
        // Popped or replaced (not just covered by a pushed page): stop.
        let w = this.weak.clone();
        this.page.connect_hidden(move |page| {
            if let Some(this) = w.upgrade()
                && !in_stack(&this.ctx.nav, page)
            {
                this.stop();
                for id in this.window_handlers.take() {
                    this.ctx.window.disconnect(id);
                }
            }
        });
        crate::window::retain(ctx, &this.page, this.clone());
        this
    }

    fn add_shortcuts(&self) {
        let controller = gtk::ShortcutController::new();
        let w = self.weak.clone();
        let add = |keys: &str, f: fn(&Watch)| {
            let w = w.clone();
            controller.add_shortcut(gtk::Shortcut::new(
                gtk::ShortcutTrigger::parse_string(keys),
                Some(gtk::CallbackAction::new(move |_, _| match w.upgrade() {
                    Some(this) if this.media.borrow().is_some() => {
                        f(&this);
                        glib::Propagation::Stop
                    }
                    _ => glib::Propagation::Proceed,
                })),
            ));
        };
        add("space|k", |t| t.command(Command::PlayPause));
        add("f", |t| t.toggle_fullscreen());
        add("Left|j", |t| t.command(Command::Seek(-SEEK_STEP_US)));
        add("Right|l", |t| t.command(Command::Seek(SEEK_STEP_US)));
        add("m", |t| t.command(Command::ToggleMute));
        // (While the video fills the window, the window's own shortcuts
        // send these to the player: see `window::add_fullscreen_keys`.)
        self.page.add_controller(controller);
    }

    fn update_details(&self) {
        let v = self.video.borrow();
        let mut meta = Vec::new();
        if v.live {
            meta.push("Live now".to_string());
        } else if let Some(date) = self.date_text.borrow().as_deref() {
            meta.push(published_label(date));
            if v.published > 0 {
                meta.push(format::age(v.published, format::now()));
            }
        } else if v.published > 0 {
            meta.push(format!("Published {}", format::date(v.published)));
            meta.push(format::age(v.published, format::now()));
        }
        if let Some(d) = v.duration_secs.filter(|_| !v.live) {
            meta.push(format::duration(d));
        }
        meta.push(v.channel.clone());
        self.meta.set_label(&meta.join(" · "));

        let resume_at = match (v.progress, v.duration_secs) {
            (Some(p), Some(d)) if !v.watched && !v.live => Some(p * d as f64),
            _ => None,
        };
        let resume_content = adw::ButtonContent::builder()
            .icon_name("yt-play-symbolic")
            .label(match (resume_at, v.live) {
                (_, true) => "Watch live".to_string(),
                (Some(at), _) => format!("Resume at {}", format::duration(at as u32)),
                (None, _) => "Play".to_string(),
            })
            .build();
        self.resume.set_child(Some(&resume_content));
        self.start_over.set_visible(resume_at.is_some());

        self.watched_tile
            .1
            .set_label(if v.watched { "Watched" } else { "Mark watched" });
        if v.watched {
            self.watched_tile.0.add_css_class("on");
        } else {
            self.watched_tile.0.remove_css_class("on");
        }
        self.download_tile.1.set_label(match v.offline {
            Offline::No => "Download",
            Offline::Queued => "Queued",
            Offline::Failed => "Retry download",
            Offline::Saved | Offline::Smart => "Downloaded",
        });
        if matches!(v.offline, Offline::Saved | Offline::Smart) {
            self.download_tile.0.add_css_class("on");
            self.download_tile
                .0
                .set_tooltip_text(Some("Remove the download"));
        } else {
            self.download_tile.0.remove_css_class("on");
            self.download_tile.0.set_tooltip_text(None);
        }
    }

    /// Views, likes, estimated dislikes, the date and the description, from
    /// the core (it keeps them 10 minutes). Each watch page shows one video,
    /// so a result can't land on another.
    fn load_info(self: &Rc<Self>) {
        self.set_info(None, None);
        let this = self.clone();
        let id = self.video.borrow().id.clone();
        bg::spawn(async move {
            let core = this.ctx.core.clone();
            let want = id.clone();
            let result = bg::run(move || core.video_info(want)).await;
            if this.video.borrow().id != id {
                return;
            }
            match result {
                Ok(info) => this.set_info(Some(&info), None),
                Err(e) => {
                    log::warn!("details of {id}: {e}");
                    let online = gio::NetworkMonitor::default().is_network_available();
                    this.set_info(
                        None,
                        Some(if online {
                            InfoProblem::Failed
                        } else {
                            InfoProblem::Offline
                        }),
                    );
                }
            }
        });
    }

    /// `None, None`: loading.
    fn set_info(&self, info: Option<&VideoInfo>, problem: Option<InfoProblem>) {
        self.info_status.set_visible(info.is_none());
        self.info_spinner
            .set_visible(info.is_none() && problem.is_none());
        self.info_spinner
            .set_spinning(info.is_none() && problem.is_none());
        self.info_message.set_label(match problem {
            Some(InfoProblem::Failed) => "Couldn't load details",
            Some(InfoProblem::Offline) => "Details need a connection",
            None => "",
        });
        self.info_retry
            .set_visible(matches!(problem, Some(InfoProblem::Failed)));
        self.stats.set(info.map_or_else(Stats::default, |i| Stats {
            views: i.views,
            likes: i.likes,
            dislikes_estimated: i.dislikes,
            live: self.video.borrow().live,
        }));
        self.date_text
            .replace(info.and_then(|i| i.date_text.clone()));
        self.update_details();
        let parts = info.map_or(&[][..], |i| &i.description[..]);
        let text: String = parts.iter().map(|p| p.text.as_str()).collect();
        self.description_parts.replace(parts.to_vec());
        self.description_expanded.set(false);
        self.description.set_markup(&description_markup(parts));
        self.description.set_visible(!text.trim().is_empty());
        self.description_more.set_visible(false);
        self.check_description_cut();
    }

    /// Collapsed, the description shows its first six lines (`Label::lines`
    /// limits each paragraph, not the whole text, so it's cut here), with
    /// "Show more" only if that cut anything. Measured once the label has its
    /// width (after the next layout), and again whenever the window changes
    /// size.
    fn check_description_cut(&self) {
        let w = self.weak.clone();
        glib::idle_add_local_full(glib::Priority::DEFAULT_IDLE, move || {
            if let Some(this) = w.upgrade() {
                this.cut_description();
            }
            glib::ControlFlow::Break
        });
    }

    fn cut_description(&self) {
        let parts = self.description_parts.borrow();
        let width = self.description.width();
        if self.description_expanded.get() || width <= 0 {
            return;
        }
        let text: String = parts.iter().map(|p| p.text.as_str()).collect();
        let layout = self.description.create_pango_layout(Some(&text));
        layout.set_width(width * gtk::pango::SCALE);
        layout.set_wrap(gtk::pango::WrapMode::WordChar);
        let sixth = (layout.line_count() > 6)
            .then(|| layout.line_readonly(5))
            .flatten();
        match sixth {
            Some(line) => {
                // Leave room on the sixth line for the "…".
                let end = (line.start_index() + line.length()) as usize;
                let shown = text[..end.min(text.len())].trim_end();
                let keep = shown.char_indices().rev().nth(2).map_or(0, |(i, _)| i);
                self.description
                    .set_markup(&description_markup(&truncate_parts(&parts, keep)));
                self.description_more.set_label("Show more");
                self.description_more.set_visible(true);
            }
            None => {
                self.description.set_markup(&description_markup(&parts));
                self.description_more.set_visible(false);
            }
        }
    }

    fn toggle_description(&self) {
        let expanded = !self.description_expanded.get();
        self.description_expanded.set(expanded);
        if expanded {
            self.description
                .set_markup(&description_markup(&self.description_parts.borrow()));
            self.description_more.set_label("Show less");
        } else {
            self.cut_description();
        }
    }

    /// A timestamp in the description: seeks there if this page is playing
    /// (or listening), otherwise plays the video from there.
    pub fn seek_to(self: &Rc<Self>, secs: u32) {
        if !self.live.get()
            && let Some(file) = self.media.borrow().as_ref()
            && file.is_seekable()
        {
            file.seek(i64::from(secs) * 1_000_000);
            file.play();
            return;
        }
        self.start_at.set(Some(f64::from(secs)));
        self.play(false, false);
    }

    fn load_poster(&self) {
        let id = self.video.borrow().id.clone();
        let poster = self.poster.downgrade();
        self.ctx.thumbs.video(&id, move |texture| {
            if let Some(poster) = poster.upgrade() {
                poster.set_paintable(Some(texture));
            }
        });
    }

    /// Avatar, name, and subscribe (from yt-lite's subscriptions).
    fn load_channel(self: &Rc<Self>) {
        let this = self.clone();
        bg::spawn(async move {
            let core = this.ctx.core.clone();
            let subs = bg::run(move || core.subscriptions())
                .await
                .unwrap_or_default();
            let v = this.video.borrow().clone();
            let known = subs.into_iter().find(|c| c.id == v.channel_id);
            let channel = known.unwrap_or_else(|| Channel {
                id: v.channel_id.clone(),
                title: v.channel.clone(),
                handle: None,
                avatar_url: None,
                description: None,
                subscribers: None,
                video_count: None,
                joined: None,
                subscribed: false,
                low_effort: false,
            });
            let slot = &this.channel_slot;
            while let Some(child) = slot.first_child() {
                slot.remove(&child);
            }
            let open = gtk::Button::builder()
                .css_classes(["flat", "channel-link"])
                .hexpand(true)
                .build();
            let inner = gtk::Box::builder().spacing(12).build();
            inner.append(&widgets::avatar(
                &this.ctx,
                &channel.title,
                channel.avatar_url.as_deref(),
                44,
            ));
            let names = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .valign(gtk::Align::Center)
                .build();
            names.append(
                &gtk::Label::builder()
                    .label(&channel.title)
                    .xalign(0.0)
                    .ellipsize(gtk::pango::EllipsizeMode::End)
                    .css_classes(["channel-name"])
                    .build(),
            );
            if let Some(n) = channel.subscribers {
                names.append(
                    &gtk::Label::builder()
                        .label(format!("{} subscribers", format::count(n)))
                        .xalign(0.0)
                        .css_classes(["card-meta"])
                        .build(),
                );
            }
            inner.append(&names);
            open.set_child(Some(&inner));
            let (c, id, title) = (this.ctx.clone(), channel.id.clone(), channel.title.clone());
            open.connect_clicked(move |_| c.open_channel(&id, &title));
            slot.append(&open);
            if !channel.id.is_empty() {
                let subscribe = subscribe_button(&this.ctx, channel);
                subscribe.set_valign(gtk::Align::Center);
                slot.append(&subscribe);
            }
        });
    }

    /// Watched / progress / download state changed.
    fn reload_video(self: &Rc<Self>) {
        let this = self.clone();
        let id = self.video.borrow().id.clone();
        bg::spawn(async move {
            let core = this.ctx.core.clone();
            if let Ok(mut videos) = bg::run(move || core.videos_by_id(vec![id])).await
                && let Some(v) = videos.pop()
            {
                this.video.replace(v);
                this.update_details();
            }
        });
    }

    // Playback

    pub fn play(self: &Rc<Self>, from_start: bool, audio_only: bool) {
        self.stop_stream(true);
        self.ctx.set_player(self.weak.clone() as Weak<dyn Playback>);
        self.big_play.set_visible(false);
        self.error.set_visible(false);
        self.spinner.set_visible(true);
        self.spinner.start();
        let this = self.clone();
        let id = self.video.borrow().id.clone();
        let max_height = self.ctx.prefs.borrow().max_height;
        let playlists = playlists_dir(&self.ctx.root_dir);
        bg::spawn(async move {
            let core = this.ctx.core.clone();
            let play = move || {
                let mut p = core.play(id.clone(), max_height, audio_only, from_start)?;
                if !p.offline && !p.audio_only {
                    cap_quality(&core, &mut p, &id, max_height, &playlists);
                }
                Ok::<_, yt_lite_ffi::FfiError>(p)
            };
            match bg::run(play).await {
                Ok(playable) => this.load(playable),
                Err(e) => this.show_error(&format!("Couldn't play this video: {e}")),
            }
        });
    }

    fn load(self: &Rc<Self>, p: Playable) {
        log::info!(
            "playing {} ({}{})",
            self.video.borrow().id,
            if p.offline { "downloaded" } else { "stream" },
            if p.audio_only { ", audio only" } else { "" }
        );
        let file = gtk::MediaFile::for_file(&gio::File::for_uri(&p.url));
        file.set_volume(self.ctx.prefs.borrow().volume);
        self.live.set(p.is_live);
        self.audio_only.set(p.audio_only);
        let start = self.start_at.take().unwrap_or(p.start_secs);
        self.pending_seek
            .set((start > 1.0 && !p.is_live).then_some(start));

        let mut handlers = Vec::new();
        let w = self.weak.clone();
        handlers.push(file.connect_prepared_notify(move |file| {
            let Some(this) = w.upgrade() else { return };
            if !file.is_prepared() {
                return;
            }
            this.spinner.stop();
            this.spinner.set_visible(false);
            if let Some(at) = this.pending_seek.take()
                && file.is_seekable()
            {
                file.seek((at * 1_000_000.0) as i64);
            }
            this.publish_track();
        }));
        let w = self.weak.clone();
        handlers.push(file.connect_playing_notify(move |file| {
            let Some(this) = w.upgrade() else { return };
            if !file.is_playing() {
                this.save(true);
            }
            this.publish_status();
        }));
        let w = self.weak.clone();
        handlers.push(file.connect_ended_notify(move |file| {
            if file.is_ended()
                && let Some(this) = w.upgrade()
            {
                this.save(true);
                this.publish_status();
            }
        }));
        let w = self.weak.clone();
        handlers.push(file.connect_error_notify(move |file| {
            if let (Some(this), Some(e)) = (w.upgrade(), file.error()) {
                log::warn!("playback: {e}");
                this.show_error(&playback_error(&e));
            }
        }));
        let w = self.weak.clone();
        handlers.push(file.connect_seeking_notify(move |file| {
            if !file.is_seeking()
                && let Some(this) = w.upgrade()
            {
                this.ctx.mpris.seeked(file.timestamp());
            }
        }));
        let w = self.weak.clone();
        handlers.push(file.connect_volume_notify(move |file| {
            if let Some(this) = w.upgrade() {
                let volume = file.volume();
                this.ctx.update_prefs(|p| p.volume = volume);
            }
        }));
        self.stream_handlers.replace(handlers);

        if p.audio_only {
            self.audio_bar.set_media_stream(Some(&file));
            self.audio_bar.set_visible(true);
            self.video_widget.set_visible(false);
            self.fullscreen_button.set_visible(false);
        } else {
            self.video_widget.set_media_stream(Some(&file));
            self.video_widget.set_visible(true);
            self.audio_bar.set_visible(false);
            self.fullscreen_button.set_visible(true);
        }
        self.media.replace(Some(file.clone()));
        file.play();
        if let Some(e) = file.error() {
            self.show_error(&playback_error(&e));
            return;
        }

        let w = self.weak.clone();
        let timer = glib::timeout_add_seconds_local(SAVE_EVERY_SECS, move || {
            let Some(this) = w.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if this.media.borrow().as_ref().is_some_and(|m| m.is_playing()) {
                this.save(false);
            }
            glib::ControlFlow::Continue
        });
        if let Some(old) = self.save_timer.replace(Some(timer)) {
            old.remove();
        }
        self.ctx
            .mpris
            .set_player(self.weak.clone() as Weak<dyn mpris::Player>);
        self.publish_track();
    }

    fn show_error(&self, text: &str) {
        self.spinner.stop();
        self.spinner.set_visible(false);
        self.video_widget.set_visible(false);
        self.audio_bar.set_visible(false);
        self.fullscreen_button.set_visible(false);
        self.error.set_label(text);
        self.error.set_visible(true);
        self.big_play.set_visible(true);
        if self.fullscreen.get() {
            self.toggle_fullscreen();
        }
    }

    /// Records the resume point (or watched, at the end). `notify`: tell
    /// lists, so their progress bars catch up (not on periodic saves).
    fn save(&self, notify: bool) {
        let media = self.media.borrow();
        let Some(m) = media.as_ref() else { return };
        // Before it's ready (or while the resume seek is pending) the
        // position is 0, which would erase the resume point.
        if self.live.get() || !m.is_prepared() || self.pending_seek.get().is_some() {
            return;
        }
        let duration = (m.duration() > 0).then(|| m.duration() as f64 / 1e6);
        let position = if m.is_ended() {
            duration.unwrap_or(m.timestamp() as f64 / 1e6)
        } else {
            m.timestamp() as f64 / 1e6
        };
        if position < 1.0 {
            return;
        }
        let id = self.video.borrow().id.clone();
        let ctx = self.ctx.clone();
        bg::spawn(async move {
            let core = ctx.core.clone();
            if let Err(e) = bg::run(move || core.save_progress(id, position, duration)).await {
                log::warn!("saving progress: {e}");
            } else if notify {
                ctx.notify(Change::Videos);
            }
        });
    }

    /// Saves where it got to and drops the stream (back to the poster).
    fn stop_stream(&self, save: bool) {
        if save {
            self.save(true);
        }
        if let Some(timer) = self.save_timer.take() {
            timer.remove();
        }
        if let Some(m) = self.media.take() {
            for h in self.stream_handlers.take() {
                m.disconnect(h);
            }
            m.pause();
            m.set_file(None::<&gio::File>);
        }
        if self.fullscreen.get() {
            self.toggle_fullscreen();
        }
        self.video_widget
            .set_media_stream(None::<&gtk::MediaStream>);
        self.audio_bar.set_media_stream(None::<&gtk::MediaStream>);
        self.video_widget.set_visible(false);
        self.audio_bar.set_visible(false);
        self.fullscreen_button.set_visible(false);
        self.spinner.stop();
        self.spinner.set_visible(false);
        self.big_play.set_visible(true);
        self.center.set_visible(true);
    }

    /// The playing video's size in pixels, once known (for the scripts in
    /// `devtools`).
    pub fn video_size(&self) -> Option<(i32, i32)> {
        let media = self.media.borrow();
        let m = media.as_ref()?;
        let (w, h) = (m.intrinsic_width(), m.intrinsic_height());
        (w > 0 && h > 0).then_some((w, h))
    }

    /// Saves synchronously (the app is closing; no time for a thread).
    pub fn save_now(&self) {
        let media = self.media.borrow();
        let Some(m) = media.as_ref() else { return };
        if self.live.get() || !m.is_prepared() || self.pending_seek.get().is_some() {
            return;
        }
        let duration = (m.duration() > 0).then(|| m.duration() as f64 / 1e6);
        let position = m.timestamp() as f64 / 1e6;
        if position >= 1.0 {
            let _ = self
                .ctx
                .core
                .save_progress(self.video.borrow().id.clone(), position, duration);
        }
    }

    fn command(&self, command: Command) {
        let media = self.media.borrow();
        let Some(m) = media.as_ref() else { return };
        match command {
            Command::PlayPause => {
                if m.is_playing() {
                    m.pause()
                } else {
                    m.play()
                }
            }
            Command::Play => m.play(),
            Command::Pause => m.pause(),
            Command::Stop => {
                drop(media);
                self.stop();
            }
            Command::Seek(offset) => {
                if m.is_seekable() {
                    let to = (m.timestamp() + offset).clamp(0, m.duration().max(0));
                    m.seek(to);
                }
            }
            Command::SetPosition(to) => {
                if m.is_seekable() {
                    m.seek(to.clamp(0, m.duration().max(0)));
                }
            }
            Command::SetVolume(v) => m.set_volume(v.clamp(0.0, 1.0)),
            Command::ToggleMute => m.set_muted(!m.is_muted()),
        }
    }

    fn publish_track(&self) {
        let v = self.video.borrow();
        let duration_us = self
            .media
            .borrow()
            .as_ref()
            .map(|m| m.duration())
            .filter(|d| *d > 0)
            .or(v.duration_secs.map(|d| i64::from(d) * 1_000_000));
        self.ctx.mpris.set_track(Some(Track {
            id: v.id.clone(),
            title: v.title.clone(),
            artist: v.channel.clone(),
            art_url: yt_lite_core::youtube::thumbnail_url(&v.id),
            url: yt_lite_core::youtube::watch_url(&v.id),
            length_us: duration_us,
        }));
        drop(v);
        self.publish_status();
    }

    fn publish_status(&self) {
        let status = match self.media.borrow().as_ref() {
            Some(m) if m.is_playing() => PlayStatus::Playing,
            Some(_) => PlayStatus::Paused,
            None => PlayStatus::Stopped,
        };
        self.ctx.mpris.set_status(status);
    }
}

impl Playback for Watch {
    fn command(&self, command: Command) {
        Watch::command(self, command);
    }

    fn stop(&self) {
        self.stop_stream(true);
        self.ctx
            .clear_player(&(self.weak.clone() as Weak<dyn Playback>));
        self.ctx.mpris.set_track(None);
        self.ctx.mpris.set_status(PlayStatus::Stopped);
    }

    fn toggle_fullscreen(&self) {
        let ctx = &self.ctx;
        if self.fullscreen.get() {
            self.fullscreen.set(false);
            ctx.fullscreen_host.set_child(None::<&gtk::Widget>);
            self.frame.add_overlay(&self.video_widget);
            // Back under the play button and controls.
            self.frame.remove_overlay(&self.center);
            self.frame.add_overlay(&self.center);
            self.frame.remove_overlay(&self.audio_bar);
            self.frame.add_overlay(&self.audio_bar);
            self.frame.remove_overlay(&self.fullscreen_button);
            self.frame.add_overlay(&self.fullscreen_button);
            ctx.root.set_visible_child_name("main");
            ctx.window.unfullscreen();
        } else if self.media.borrow().is_some() && !self.audio_only.get() {
            self.fullscreen.set(true);
            self.frame.remove_overlay(&self.video_widget);
            ctx.fullscreen_host.set_child(Some(&self.video_widget));
            ctx.root.set_visible_child_name("fullscreen");
            ctx.window.fullscreen();
            self.video_widget.grab_focus();
        }
    }
}

impl mpris::Player for Watch {
    fn command(&self, command: Command) {
        Watch::command(self, command);
    }

    fn position_us(&self) -> i64 {
        self.media.borrow().as_ref().map_or(0, |m| m.timestamp())
    }

    fn volume(&self) -> f64 {
        self.media.borrow().as_ref().map_or(1.0, |m| m.volume())
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        if let Some(timer) = self.save_timer.take() {
            timer.remove();
        }
    }
}

fn up_next_row(ctx: &Ctx, v: &Video) -> gtk::ListBoxRow {
    let thumb = Thumb::new();
    thumb.bind(ctx, v);
    let thumb_clamp = adw::Clamp::builder()
        .maximum_size(148)
        .tightening_threshold(148)
        .child(&thumb.root)
        .valign(gtk::Align::Start)
        .build();
    thumb_clamp.set_size_request(148, -1);
    // Short natural widths, so up next stays a narrow column.
    let title = gtk::Label::builder()
        .label(&v.title)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .lines(2)
        .max_width_chars(24)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["card-title"])
        .build();
    let channel = gtk::Label::builder()
        .label(&v.channel)
        .xalign(0.0)
        .max_width_chars(24)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["card-meta"])
        .build();
    let meta = gtk::Label::builder()
        .label(widgets::meta_line(v))
        .xalign(0.0)
        .max_width_chars(24)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["card-meta"])
        .build();
    let text = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(3)
        .hexpand(true)
        .build();
    text.append(&title);
    text.append(&channel);
    text.append(&meta);
    let row_box = gtk::Box::builder().spacing(12).build();
    row_box.append(&thumb_clamp);
    row_box.append(&text);
    let row = gtk::ListBoxRow::builder().child(&row_box).build();
    if v.watched {
        row.add_css_class("watched");
    }
    // The row owns its thumbnail's state.
    // SAFETY: never read back; it only keeps the `Rc` alive with the row.
    unsafe { row.set_data("thumb", thumb) };
    row
}

/// Where capped master playlists go (see [`cap_quality`]).
fn playlists_dir(root: &std::path::Path) -> std::path::PathBuf {
    yt_lite_core::config::Paths::in_dir(root.to_path_buf())
        .cache_dir
        .join("playlists")
}

/// GStreamer picks any variant of a master playlist and can't be given a
/// maximum resolution through GTK's media stream, so Maximum quality is
/// applied to the playlist: the variants above it are left out, and the
/// rest is played from a local file. Blocking. If that fails, `p` plays as
/// it is.
fn cap_quality(
    core: &yt_lite_ffi::YtLite,
    p: &mut Playable,
    id: &str,
    max_height: u32,
    dir: &std::path::Path,
) {
    let capped = match core.capped_master_playlist(&p.url, max_height) {
        Ok(Some(capped)) => capped,
        Ok(None) => return,
        Err(e) => {
            log::warn!("capping {id} at {max_height}p: {e}");
            return;
        }
    };
    let write = || -> std::io::Result<std::path::PathBuf> {
        std::fs::create_dir_all(dir)?;
        // Only the one playing is needed (stream URLs expire in hours).
        for old in std::fs::read_dir(dir)?.flatten() {
            let _ = std::fs::remove_file(old.path());
        }
        let path = dir.join(format!("{id}.m3u8"));
        std::fs::write(&path, capped)?;
        Ok(path)
    };
    match write().map(|path| glib::filename_to_uri(&path, None)) {
        Ok(Ok(uri)) => {
            log::info!("playing {id} at up to {max_height}p");
            p.url = uri.into();
        }
        Ok(Err(e)) => log::warn!("capped playlist for {id}: {e}"),
        Err(e) => log::warn!("writing the capped playlist for {id}: {e}"),
    }
}

pub fn in_stack(nav: &adw::NavigationView, page: &adw::NavigationPage) -> bool {
    let stack = nav.navigation_stack();
    (0..stack.n_items()).any(|i| stack.item(i).as_ref() == Some(page.upcast_ref()))
}

#[derive(Clone, Copy)]
enum InfoProblem {
    Failed,
    Offline,
}

/// "Published Apr 23, 2005"; YouTube's "Premiered …" and "Streamed live on …"
/// already say what the date is.
fn published_label(date: &str) -> String {
    if date.starts_with(|c: char| c.is_ascii_uppercase())
        && date
            .split(' ')
            .nth(1)
            .is_some_and(|d| d.starts_with(|c: char| c.is_ascii_digit()))
    {
        format!("Published {date}")
    } else {
        date.to_string()
    }
}

/// The first `len` bytes of the description's text (on a character
/// boundary), links kept, then "…". All of it if it's no longer than that.
fn truncate_parts(parts: &[DescriptionPart], len: usize) -> Vec<DescriptionPart> {
    let total: usize = parts.iter().map(|p| p.text.len()).sum();
    if total <= len {
        return parts.to_vec();
    }
    let mut out = Vec::new();
    let mut left = len;
    for part in parts {
        if left == 0 {
            break;
        }
        let mut end = left.min(part.text.len());
        while !part.text.is_char_boundary(end) {
            end -= 1;
        }
        if end > 0 {
            out.push(DescriptionPart {
                text: part.text[..end].to_string(),
                link: part.link.clone(),
            });
        }
        left -= left.min(part.text.len());
    }
    out.push(DescriptionPart {
        text: "…".into(),
        link: None,
    });
    out
}

/// The description as Pango markup: web links as they are, timestamps as
/// `seek:<secs>` (handled in `activate-link`).
fn description_markup(parts: &[DescriptionPart]) -> String {
    let mut out = String::new();
    for part in parts {
        let text = glib::markup_escape_text(&part.text);
        match &part.link {
            Some(DescriptionLink::Url { url }) => {
                out.push_str(&format!(
                    "<a href=\"{}\">{text}</a>",
                    glib::markup_escape_text(url)
                ));
            }
            Some(DescriptionLink::Seek { secs }) => {
                out.push_str(&format!("<a href=\"seek:{secs}\">{text}</a>"));
            }
            None => out.push_str(&text),
        }
    }
    out
}

/// GStreamer's errors, in terms of what to install.
fn playback_error(e: &glib::Error) -> String {
    let message = e.message();
    if message.contains("media module")
        || message.contains("compiled without")
        || message.contains("not supported")
    {
        format!(
            "This GTK has no video support ({message}). On Linux, install GTK's GStreamer media backend and the GStreamer plugins (see docs/linux.md)."
        )
    } else if message.contains("decoder")
        || message.contains("codec")
        || message.contains("missing")
    {
        format!("{message}. Install the GStreamer plugins (good, bad and libav).")
    } else {
        format!("Playback failed: {message}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use yt_lite_ffi::{DescriptionLink, DescriptionPart};

    #[test]
    fn published_label_adds_published_only_to_bare_dates() {
        assert_eq!(published_label("Apr 23, 2005"), "Published Apr 23, 2005");
        assert_eq!(
            published_label("Premiered Apr 23, 2005"),
            "Premiered Apr 23, 2005"
        );
        assert_eq!(
            published_label("Streamed live on Feb 9, 2021"),
            "Streamed live on Feb 9, 2021"
        );
    }

    #[test]
    fn truncate_parts_cuts_inside_a_link_and_adds_an_ellipsis() {
        let parts = vec![
            DescriptionPart {
                text: "ab ".into(),
                link: None,
            },
            DescriptionPart {
                text: "cdé".into(),
                link: Some(DescriptionLink::Url { url: "u".into() }),
            },
            DescriptionPart {
                text: " gh".into(),
                link: None,
            },
        ];
        // "ab cd" plus half of "é": the cut stays on a character boundary.
        assert_eq!(
            description_markup(&truncate_parts(&parts, 6)),
            r#"ab <a href="u">cd</a>…"#
        );
        assert_eq!(
            description_markup(&truncate_parts(&parts, 100)),
            description_markup(&parts)
        );
    }

    #[test]
    fn description_markup_escapes_and_links() {
        let parts = vec![
            DescriptionPart {
                text: "a < b ".into(),
                link: None,
            },
            DescriptionPart {
                text: "00:05".into(),
                link: Some(DescriptionLink::Seek { secs: 5 }),
            },
            DescriptionPart {
                text: " see ".into(),
                link: None,
            },
            DescriptionPart {
                text: "site".into(),
                link: Some(DescriptionLink::Url {
                    url: "https://x.y/?a=1&b=2".into(),
                }),
            },
        ];
        assert_eq!(
            description_markup(&parts),
            r#"a &lt; b <a href="seek:5">00:05</a> see <a href="https://x.y/?a=1&amp;b=2">site</a>"#
        );
    }
}

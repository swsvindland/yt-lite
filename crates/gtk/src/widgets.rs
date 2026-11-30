//! Small building blocks: video cards, filter chips, the stats strip,
//! avatars, and the status/loading/content stack every list uses.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use yt_lite_ffi::{Offline, Video};

use crate::app::App;
use crate::format;

/// A video's thumbnail with its duration, progress and download badges.
pub struct Thumb {
    pub root: gtk::Overlay,
    picture: gtk::Picture,
    duration: gtk::Label,
    progress: gtk::ProgressBar,
    offline: gtk::Image,
    id: RefCell<String>,
}

impl Thumb {
    pub fn new() -> Rc<Self> {
        let picture = gtk::Picture::builder()
            .content_fit(gtk::ContentFit::Cover)
            .can_shrink(true)
            .paintable(&App::thumb_placeholder())
            .build();
        let duration = gtk::Label::builder()
            .halign(gtk::Align::End)
            .valign(gtk::Align::End)
            .css_classes(["duration-badge"])
            .build();
        let progress = gtk::ProgressBar::builder()
            .valign(gtk::Align::End)
            .css_classes(["watch-progress"])
            .visible(false)
            .build();
        let offline = gtk::Image::builder()
            .icon_name("yt-downloads-symbolic")
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Start)
            .css_classes(["offline-badge"])
            .tooltip_text("Downloaded")
            .visible(false)
            .build();
        let root = gtk::Overlay::builder()
            .child(&picture)
            .overflow(gtk::Overflow::Hidden)
            .css_classes(["thumb"])
            .build();
        root.add_overlay(&duration);
        root.add_overlay(&progress);
        root.add_overlay(&offline);
        Rc::new(Self {
            root,
            picture,
            duration,
            progress,
            offline,
            id: RefCell::default(),
        })
    }

    pub fn bind(self: &Rc<Self>, ctx: &App, v: &Video) {
        if v.live {
            self.duration.set_label("LIVE");
            self.duration.add_css_class("live");
            self.duration.set_visible(true);
        } else {
            self.duration.remove_css_class("live");
            match v.duration_secs {
                Some(d) => {
                    self.duration.set_label(&format::duration(d));
                    self.duration.set_visible(true);
                }
                None => self.duration.set_visible(false),
            }
        }
        let progress = if v.watched { Some(1.0) } else { v.progress };
        self.progress.set_visible(progress.is_some());
        self.progress.set_fraction(progress.unwrap_or(0.0));
        self.offline
            .set_visible(matches!(v.offline, Offline::Saved | Offline::Smart));

        if *self.id.borrow() != v.id {
            self.id.replace(v.id.clone());
            self.picture.set_paintable(Some(&App::thumb_placeholder()));
            let weak = Rc::downgrade(self);
            let id = v.id.clone();
            ctx.thumbs.video(&v.id, move |texture| {
                if let Some(this) = weak.upgrade()
                    && *this.id.borrow() == id
                {
                    this.picture.set_paintable(Some(texture));
                }
            });
        }
    }
}

/// A grid card: thumbnail, title, channel, age.
pub struct Card {
    pub root: gtk::Box,
    thumb: Rc<Thumb>,
    title: gtk::Label,
    channel: gtk::Label,
    meta: gtk::Label,
    pub video: RefCell<Option<Video>>,
}

impl Card {
    pub fn new() -> Rc<Self> {
        let thumb = Thumb::new();
        let title = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .lines(2)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["card-title"])
            .build();
        let channel = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["card-meta"])
            .build();
        let meta = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["card-meta"])
            .build();
        let text = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(3)
            .build();
        text.append(&title);
        text.append(&channel);
        text.append(&meta);
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(10)
            .width_request(210)
            .css_classes(["video-card"])
            .build();
        root.append(&thumb.root);
        root.append(&text);
        Rc::new(Self {
            root,
            thumb,
            title,
            channel,
            meta,
            video: RefCell::default(),
        })
    }

    pub fn bind(self: &Rc<Self>, ctx: &App, v: &Video) {
        self.thumb.bind(ctx, v);
        self.title.set_label(&v.title);
        self.title.set_tooltip_text(Some(&v.title));
        self.channel.set_label(&v.channel);
        self.meta.set_label(&meta_line(v));
        if v.watched {
            self.root.add_css_class("watched");
        } else {
            self.root.remove_css_class("watched");
        }
        self.video.replace(Some(v.clone()));
    }
}

/// "3 days ago", or "Live now".
pub fn meta_line(v: &Video) -> String {
    if v.live {
        return "Live now".into();
    }
    if v.published > 0 {
        format::age(v.published, format::now())
    } else {
        String::new()
    }
}

/// A row of pill toggles where exactly one is on.
pub struct Chips {
    pub root: gtk::Box,
    buttons: Vec<gtk::ToggleButton>,
}

impl Chips {
    pub fn new(labels: &[&str], selected: usize, on_select: impl Fn(usize) + 'static) -> Self {
        let root = gtk::Box::builder()
            .spacing(8)
            .css_classes(["chips"])
            .build();
        let on_select = Rc::new(on_select);
        let mut buttons: Vec<gtk::ToggleButton> = Vec::new();
        for (i, label) in labels.iter().enumerate() {
            let b = gtk::ToggleButton::builder()
                .label(*label)
                .css_classes(["chip"])
                .active(i == selected)
                .build();
            if let Some(first) = buttons.first() {
                b.set_group(Some(first));
            }
            let on_select = on_select.clone();
            b.connect_toggled(move |b| {
                if b.is_active() {
                    on_select(i);
                }
            });
            root.append(&b);
            buttons.push(b);
        }
        Self { root, buttons }
    }

    pub fn select(&self, i: usize) {
        if let Some(b) = self.buttons.get(i) {
            b.set_active(true);
        }
    }
}

/// Views, likes and estimated dislikes, read-only, from the core's
/// `video_info`. A count that's unknown is left out; with none, the strip
/// hides.
pub struct StatsStrip {
    pub root: gtk::Box,
    stats: [gtk::Box; 3],
    views: gtk::Label,
    views_caption: gtk::Label,
    likes: gtk::Label,
    dislikes: gtk::Label,
    ratio: gtk::Box,
    like_bar: gtk::Box,
    dislike_bar: gtk::Box,
    liked: gtk::Label,
    rated: gtk::Label,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub views: Option<u64>,
    pub likes: Option<u64>,
    pub dislikes_estimated: Option<u64>,
    /// A live stream: `views` is the people watching now.
    pub live: bool,
}

/// What a video's view count is called.
pub fn views_caption(live: bool) -> &'static str {
    if live { "watching" } else { "views" }
}

impl StatsStrip {
    pub fn new() -> Self {
        let stat = |label: &str| {
            let value = gtk::Label::builder()
                .label("—")
                .xalign(0.0)
                .css_classes(["stat-value"])
                .build();
            let caption = gtk::Label::builder()
                .label(label)
                .xalign(0.0)
                .wrap(true)
                .css_classes(["stat-label"])
                .build();
            let b = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(2)
                .hexpand(true)
                .build();
            b.append(&value);
            b.append(&caption);
            (b, value, caption)
        };
        let (vb, views, views_caption) = stat("views");
        let (lb, likes, _) = stat("likes");
        let (db, dislikes, _) = stat("dislikes, estimated");
        dislikes.add_css_class("estimated");
        db.set_tooltip_text(Some("Estimated by Return YouTube Dislike"));
        let numbers = gtk::Box::builder().spacing(12).homogeneous(true).build();
        numbers.append(&vb);
        numbers.append(&lb);
        numbers.append(&db);

        let like_bar = gtk::Box::builder()
            .hexpand(true)
            .css_classes(["ratio-like"])
            .build();
        let dislike_bar = gtk::Box::builder().css_classes(["ratio-dislike"]).build();
        let bars = gtk::Box::builder().spacing(3).build();
        bars.append(&like_bar);
        bars.append(&dislike_bar);
        let liked = gtk::Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .css_classes(["stat-label"])
            .build();
        let rated = gtk::Label::builder()
            .xalign(1.0)
            .css_classes(["stat-label"])
            .build();
        let captions = gtk::Box::builder().spacing(8).build();
        captions.append(&liked);
        captions.append(&rated);
        let ratio = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(8)
            .visible(false)
            .build();
        ratio.append(&bars);
        ratio.append(&captions);

        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(14)
            .css_classes(["stats-card"])
            .build();
        root.append(&numbers);
        root.append(&ratio);
        let strip = Self {
            root,
            stats: [vb, lb, db],
            views,
            views_caption,
            likes,
            dislikes,
            ratio,
            like_bar,
            dislike_bar,
            liked,
            rated,
        };
        strip.set(Stats::default());
        strip
    }

    pub fn set(&self, s: Stats) {
        let show = |label: &gtk::Label, n: Option<u64>, prefix: &str| {
            label.set_label(&n.map_or("—".into(), |n| format!("{prefix}{}", format::count(n))));
        };
        show(&self.views, s.views, "");
        self.views_caption.set_label(views_caption(s.live));
        show(&self.likes, s.likes, "");
        show(&self.dislikes, s.dislikes_estimated, "~");
        let known = [s.views, s.likes, s.dislikes_estimated];
        for (stat, n) in self.stats.iter().zip(known) {
            stat.set_visible(n.is_some());
        }
        self.root.set_visible(known.iter().any(Option::is_some));
        match (s.likes, s.dislikes_estimated) {
            (Some(likes), Some(dislikes)) if likes + dislikes > 0 => {
                let total = (likes + dislikes) as f64;
                let share = likes as f64 / total;
                // The dislike bar keeps a visible sliver; the like bar takes the rest.
                self.dislike_bar
                    .set_width_request(((1.0 - share) * 300.0).round().max(6.0) as i32);
                self.like_bar.set_hexpand(true);
                self.liked
                    .set_label(&format!("{:.1}% liked", share * 100.0));
                self.rated.set_label(&match s.views {
                    Some(views) if views > 0 => {
                        format!("{:.1}% of viewers rated", total / views as f64 * 100.0)
                    }
                    _ => String::new(),
                });
                self.ratio.set_visible(true);
            }
            _ => self.ratio.set_visible(false),
        }
    }
}

/// A round avatar with initials, replaced by the picture once it loads.
pub fn avatar(ctx: &App, title: &str, url: Option<&str>, size: i32) -> adw::Avatar {
    let avatar = adw::Avatar::new(size, Some(title), true);
    if let Some(url) = url.filter(|u| !u.is_empty()) {
        let weak = avatar.downgrade();
        ctx.thumbs.url(url, move |texture| {
            if let Some(avatar) = weak.upgrade() {
                avatar.set_custom_image(Some(texture));
            }
        });
    }
    avatar
}

/// A big page title (Space Grotesk).
pub fn page_title(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .hexpand(true)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["display-title"])
        .accessible_role(gtk::AccessibleRole::Heading)
        .build()
}

/// Content, a loading spinner, or a status message (empty, error, signed out).
pub struct Status {
    pub stack: gtk::Stack,
    page: adw::StatusPage,
    spinner: gtk::Spinner,
    button: gtk::Button,
    button_handler: RefCell<Option<glib::SignalHandlerId>>,
}

impl Status {
    pub fn new(content: &impl IsA<gtk::Widget>) -> Rc<Self> {
        let spinner = gtk::Spinner::builder()
            .width_request(32)
            .height_request(32)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        let button = gtk::Button::builder()
            .halign(gtk::Align::Center)
            .css_classes(["pill", "suggested-action"])
            .visible(false)
            .build();
        let page = adw::StatusPage::builder()
            .child(&button)
            .vexpand(true)
            .build();
        let stack = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .vexpand(true)
            .build();
        stack.add_named(content, Some("content"));
        stack.add_named(&spinner, Some("loading"));
        stack.add_named(&page, Some("status"));
        Rc::new(Self {
            stack,
            page,
            spinner,
            button,
            button_handler: RefCell::default(),
        })
    }

    pub fn content(&self) {
        self.spinner.stop();
        self.stack.set_visible_child_name("content");
    }

    pub fn loading(&self) {
        self.spinner.start();
        self.stack.set_visible_child_name("loading");
    }

    pub fn message(&self, icon: &str, title: &str, description: &str) {
        self.message_with_action(icon, title, description, None::<(&str, fn())>);
    }

    pub fn message_with_action<F: Fn() + 'static>(
        &self,
        icon: &str,
        title: &str,
        description: &str,
        action: Option<(&str, F)>,
    ) {
        self.spinner.stop();
        self.page.set_icon_name(Some(icon));
        self.page.set_title(title);
        self.page
            .set_description(Some(&glib::markup_escape_text(description)));
        if let Some(id) = self.button_handler.take() {
            self.button.disconnect(id);
        }
        match action {
            Some((label, f)) => {
                self.button.set_label(label);
                self.button.set_visible(true);
                self.button_handler
                    .replace(Some(self.button.connect_clicked(move |_| f())));
            }
            None => self.button.set_visible(false),
        }
        self.stack.set_visible_child_name("status");
    }
}

/// A vertically scrolling container that gives its content its natural
/// height. (GTK's default gives the minimum, and a shrinkable picture's
/// minimum height is 0: thumbnails would collapse.)
pub fn scroller(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    let viewport = gtk::Viewport::builder()
        .vscroll_policy(gtk::ScrollablePolicy::Natural)
        .child(child)
        .build();
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&viewport)
        .build()
}

/// A header bar whose title is hidden: pages show a big title instead.
pub fn header_bar() -> adw::HeaderBar {
    adw::HeaderBar::builder().show_title(false).build()
}

/// An icon button for a header bar.
pub fn icon_button(icon: &str, tooltip: &str) -> gtk::Button {
    gtk::Button::builder()
        .icon_name(icon)
        .tooltip_text(tooltip)
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_live_streams_count_is_people_watching() {
        assert_eq!(views_caption(false), "views");
        assert_eq!(views_caption(true), "watching");
    }
}

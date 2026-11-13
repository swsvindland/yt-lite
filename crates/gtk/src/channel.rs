//! A channel's page (header, About, its videos, subscribe), and the list of
//! channels you subscribe to.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use yt_lite_ffi::{Channel, Video};

use crate::app::{Change, Ctx};
use crate::bg;
use crate::format;
use crate::grid::{MenuExtras, VideoGrid};
use crate::search::{channel_row, subscribe_button};
use crate::widgets::{self, Chips, Status};

pub struct ChannelPage {
    ctx: Ctx,
    pub page: adw::NavigationPage,
    id: String,
    title: RefCell<String>,
    header: gtk::Box,
    grid: Rc<VideoGrid>,
    status: Rc<Status>,
    /// Everything loaded so far, before the Unwatched filter.
    videos: RefCell<Vec<Video>>,
    unwatched_only: Cell<bool>,
    continuation: RefCell<Option<String>>,
    loading_more: Cell<bool>,
}

impl ChannelPage {
    pub fn new(ctx: &Ctx, id: &str, title: &str) -> Rc<Self> {
        let grid = VideoGrid::new(ctx);
        grid.set_extras(MenuExtras {
            no_channel: true,
            ..MenuExtras::default()
        });
        let status = Status::new(&grid.scroller);
        let header_bar = adw::HeaderBar::new();
        let browser = widgets::icon_button("yt-browser-symbolic", "Open in browser");
        header_bar.pack_end(&browser);
        let header = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(16)
            .margin_start(28)
            .margin_end(28)
            .margin_top(4)
            .margin_bottom(12)
            .build();
        let body = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        body.append(&header);
        body.append(&status.stack);
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header_bar);
        toolbar.set_content(Some(&body));
        let page = adw::NavigationPage::builder()
            .title(if title.is_empty() { "Channel" } else { title })
            .child(&toolbar)
            .build();
        let this = Rc::new(Self {
            ctx: ctx.clone(),
            page,
            id: id.to_string(),
            title: RefCell::new(title.to_string()),
            header,
            grid,
            status,
            videos: RefCell::default(),
            unwatched_only: Cell::new(false),
            continuation: RefCell::default(),
            loading_more: Cell::new(false),
        });
        let url = format!("https://www.youtube.com/channel/{id}");
        let c = ctx.clone();
        browser.connect_clicked(move |_| c.open_uri(&url));
        let weak = Rc::downgrade(&this);
        this.grid.connect_end_reached(move || {
            if let Some(this) = weak.upgrade() {
                this.load_more();
            }
        });
        let weak = Rc::downgrade(&this);
        ctx.listen(move |change| {
            let Some(this) = weak.upgrade() else {
                return false;
            };
            if matches!(change, Change::Videos | Change::Downloads) {
                this.refresh_states();
            }
            true
        });
        this.status.loading();
        this.load();
        crate::window::retain(ctx, &this.page, this.clone());
        this
    }

    fn load(self: &Rc<Self>) {
        let this = self.clone();
        bg::spawn(async move {
            let core = this.ctx.core.clone();
            let id = this.id.clone();
            match bg::run(move || core.channel(id)).await {
                Ok(page) => {
                    this.title.replace(page.channel.title.clone());
                    this.page.set_title(&page.channel.title);
                    this.build_header(page.channel);
                    this.continuation.replace(page.continuation);
                    this.videos.replace(page.videos);
                    this.show();
                }
                Err(e) => this.status.message(
                    "dialog-error-symbolic",
                    "Couldn't load this channel",
                    &e.to_string(),
                ),
            }
        });
    }

    fn build_header(self: &Rc<Self>, channel: Channel) {
        let top = gtk::Box::builder().spacing(16).build();
        top.append(&widgets::avatar(
            &self.ctx,
            &channel.title,
            channel.avatar_url.as_deref(),
            68,
        ));
        let names = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .valign(gtk::Align::Center)
            .hexpand(true)
            .build();
        let title = widgets::page_title(&channel.title);
        title.add_css_class("channel-title");
        names.append(&title);
        let mut facts = Vec::new();
        if let Some(handle) = &channel.handle {
            facts.push(handle.clone());
        }
        if let Some(n) = channel.subscribers {
            facts.push(format!("{} subscribers", format::count(n)));
        }
        if let Some(n) = channel.video_count {
            facts.push(format!("{} videos", format::count(n)));
        }
        if let Some(joined) = channel.joined {
            facts.push(format!("since {}", format::year(joined)));
        }
        let facts = gtk::Label::builder()
            .label(facts.join(" · "))
            .xalign(0.0)
            .wrap(true)
            .css_classes(["card-meta", "channel-facts"])
            .build();
        names.append(&facts);
        top.append(&names);
        let subscribe = subscribe_button(&self.ctx, channel.clone());
        subscribe.set_valign(gtk::Align::Center);
        subscribe.add_css_class("large");
        top.append(&subscribe);
        self.header.append(&top);

        if let Some(description) = channel
            .description
            .as_deref()
            .filter(|d| !d.trim().is_empty())
        {
            let label = gtk::Label::builder()
                .label(description.trim())
                .xalign(0.0)
                .wrap(true)
                .lines(3)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .selectable(false)
                .css_classes(["channel-description"])
                .build();
            label.set_tooltip_text(Some(description.trim()));
            self.header.append(&label);
        }
        if channel.low_effort {
            let banner = gtk::Label::builder()
                .label("Looks mass-produced: under two years old and two or more uploads a week. It's left out of For you, Explore and Search.")
                .xalign(0.0)
                .wrap(true)
                .css_classes(["card-meta", "warning"])
                .build();
            self.header.append(&banner);
        }
        let weak = Rc::downgrade(self);
        let chips = Chips::new(&["Latest", "Unwatched"], 0, move |i| {
            if let Some(this) = weak.upgrade() {
                this.unwatched_only.set(i == 1);
                this.show();
                this.grid.scroll_to_top();
            }
        });
        self.header.append(&chips.root);
    }

    fn show(&self) {
        let videos = self.videos.borrow();
        let shown: Vec<Video> = if self.unwatched_only.get() {
            videos.iter().filter(|v| !v.watched).cloned().collect()
        } else {
            videos.clone()
        };
        self.grid.set_videos(&shown);
        if !shown.is_empty() {
            self.status.content();
        } else if videos.is_empty() {
            self.status.message(
                "yt-subscriptions-symbolic",
                "No videos",
                "This channel hasn't posted any videos (Shorts are left out).",
            );
        } else {
            self.status.message(
                "yt-check-symbolic",
                "All caught up",
                "You've watched everything loaded from this channel.",
            );
        }
    }

    fn load_more(self: &Rc<Self>) {
        let Some(continuation) = self.continuation.borrow().clone() else {
            return;
        };
        if self.loading_more.replace(true) {
            return;
        }
        let this = self.clone();
        bg::spawn(async move {
            let core = this.ctx.core.clone();
            let (id, title) = (this.id.clone(), this.title.borrow().clone());
            let r = bg::run(move || core.channel_videos(id, title, continuation)).await;
            this.loading_more.set(false);
            match r {
                Ok(more) => {
                    this.continuation.replace(more.continuation);
                    let fresh: Vec<Video> = {
                        let have = this.videos.borrow();
                        more.videos
                            .into_iter()
                            .filter(|v| !have.iter().any(|h| h.id == v.id))
                            .collect()
                    };
                    let visible: Vec<Video> = fresh
                        .iter()
                        .filter(|v| !this.unwatched_only.get() || !v.watched)
                        .cloned()
                        .collect();
                    this.videos.borrow_mut().extend(fresh);
                    this.grid.append(&visible);
                }
                Err(e) => this.ctx.toast(&format!("Couldn't load more: {e}")),
            }
        });
    }

    fn refresh_states(self: &Rc<Self>) {
        let ids: Vec<String> = self.videos.borrow().iter().map(|v| v.id.clone()).collect();
        if ids.is_empty() {
            return;
        }
        let this = self.clone();
        bg::spawn(async move {
            let core = this.ctx.core.clone();
            if let Ok(videos) = bg::run(move || core.videos_by_id(ids)).await {
                this.videos.replace(videos);
                this.show();
            }
        });
    }
}

/// The channels you subscribe to.
pub struct ChannelsPage;

impl ChannelsPage {
    pub fn open(ctx: &Ctx) {
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .valign(gtk::Align::Start)
            .build();
        let clamp = adw::Clamp::builder()
            .maximum_size(760)
            .margin_top(12)
            .margin_bottom(24)
            .margin_start(16)
            .margin_end(16)
            .child(&list)
            .build();
        let scroller = widgets::scroller(&clamp);
        let status = Status::new(&scroller);
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&adw::HeaderBar::new());
        toolbar.set_content(Some(&status.stack));
        let page = adw::NavigationPage::builder()
            .title("Channels")
            .child(&toolbar)
            .build();
        ctx.nav.push(&page);

        let load: Rc<dyn Fn()> = {
            let (ctx, list, status) = (ctx.clone(), list.clone(), status.clone());
            Rc::new(move || {
                let (ctx, list, status) = (ctx.clone(), list.clone(), status.clone());
                bg::spawn(async move {
                    let core = ctx.core.clone();
                    match bg::run(move || core.subscriptions()).await {
                        Ok(channels) if channels.is_empty() => status.message(
                            "yt-channels-symbolic",
                            "No subscriptions",
                            "Search for channels and subscribe to see their uploads in Subscriptions.",
                        ),
                        Ok(channels) => {
                            while let Some(row) = list.first_child() {
                                list.remove(&row);
                            }
                            for channel in channels {
                                list.append(&channel_row(&ctx, channel));
                            }
                            status.content();
                        }
                        Err(e) => status.message(
                            "dialog-error-symbolic",
                            "Couldn't load your channels",
                            &e.to_string(),
                        ),
                    }
                });
            })
        };
        status.loading();
        load();
        let weak_page = page.downgrade();
        ctx.listen(move |change| {
            if weak_page.upgrade().is_none() {
                return false;
            }
            if matches!(change, Change::Subscriptions | Change::Account) {
                load();
            }
            true
        });
    }
}

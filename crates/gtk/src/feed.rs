//! Subscriptions and For you: cached at once, refreshed from YouTube in the
//! background when opened (and when stale).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use yt_lite_ffi::{Feed, FfiError, Video};

use crate::app::{Change, Ctx};
use crate::bg;
use crate::grid::VideoGrid;
use crate::widgets::{self, Chips, Status};
use crate::window::Section;

const STALE_AFTER: Duration = Duration::from_secs(15 * 60);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    Unwatched,
    InProgress,
}

pub struct FeedPage {
    ctx: Ctx,
    feed: Feed,
    pub page: adw::NavigationPage,
    grid: Rc<VideoGrid>,
    status: Rc<Status>,
    refresh_button: gtk::Button,
    spinner: gtk::Spinner,
    filter: Cell<Filter>,
    chips: Option<Chips>,
    refreshing: Cell<bool>,
    loaded: Cell<bool>,
    last_refresh: Cell<Option<Instant>>,
    /// Set when a refresh found nothing to show (signed out, nothing
    /// subscribed), so reloads keep that message up.
    problem: RefCell<Option<FfiError>>,
}

impl FeedPage {
    pub fn new(ctx: &Ctx, feed: Feed) -> Rc<Self> {
        let title = match feed {
            Feed::Subscriptions => "Subscriptions",
            Feed::ForYou => "For you",
            Feed::Explore => "Explore",
            Feed::Search => "Search",
        };
        let grid = VideoGrid::new(ctx);
        let status = Status::new(&grid.scroller);

        let refresh_button = widgets::icon_button("yt-refresh-symbolic", "Refresh (Ctrl+R)");
        let spinner = gtk::Spinner::new();
        let header = widgets::header_bar();
        header.pack_end(&refresh_button);
        header.pack_end(&spinner);

        let top = gtk::Box::builder()
            .spacing(12)
            .margin_start(28)
            .margin_end(28)
            .margin_top(8)
            .margin_bottom(4)
            .css_classes(["page-header"])
            .build();
        top.append(&widgets::page_title(title));

        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        content.append(&top);
        content.append(&status.stack);

        // Narrow: the filters go under the title.
        let bin = adw::BreakpointBin::builder()
            .width_request(360)
            .height_request(294)
            .child(&content)
            .build();
        let narrow = adw::Breakpoint::new(
            adw::BreakpointCondition::parse("max-width: 600sp").expect("a valid condition"),
        );
        narrow.add_setter(
            &top,
            "orientation",
            Some(&gtk::Orientation::Vertical.to_value()),
        );
        narrow.add_setter(&top, "margin-start", Some(&16.to_value()));
        narrow.add_setter(&top, "margin-end", Some(&16.to_value()));
        bin.add_breakpoint(narrow);
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&bin));
        let page = adw::NavigationPage::builder()
            .title(title)
            .tag(title)
            .child(&toolbar)
            .build();

        let hide_watched = ctx.prefs.borrow().hide_watched;
        let initial = if hide_watched {
            Filter::Unwatched
        } else {
            Filter::All
        };
        let this = Rc::new_cyclic(|weak: &std::rc::Weak<Self>| {
            let chips = (feed == Feed::Subscriptions).then(|| {
                let weak = weak.clone();
                Chips::new(
                    &["All", "Unwatched", "In progress"],
                    initial as usize,
                    move |i| {
                        if let Some(this) = weak.upgrade() {
                            this.filter
                                .set([Filter::All, Filter::Unwatched, Filter::InProgress][i]);
                            this.reload();
                        }
                    },
                )
            });
            if let Some(chips) = &chips {
                let controls = gtk::Box::builder().spacing(8).build();
                controls.append(&chips.root);
                let channels =
                    widgets::icon_button("yt-channels-symbolic", "Channels you subscribe to");
                channels.add_css_class("flat");
                let ctx = ctx.clone();
                channels.connect_clicked(move |_| crate::channel::ChannelsPage::open(&ctx));
                controls.append(&channels);
                top.append(&controls);
            }
            Self {
                ctx: ctx.clone(),
                feed,
                page,
                grid,
                status,
                refresh_button,
                spinner,
                filter: Cell::new(initial),
                chips,
                refreshing: Cell::new(false),
                loaded: Cell::new(false),
                last_refresh: Cell::new(None),
                problem: RefCell::default(),
            }
        });

        let weak = Rc::downgrade(&this);
        this.refresh_button.connect_clicked(move |_| {
            if let Some(this) = weak.upgrade() {
                this.refresh();
            }
        });
        let weak = Rc::downgrade(&this);
        ctx.listen(move |change| {
            let Some(this) = weak.upgrade() else {
                return false;
            };
            match change {
                Change::Videos | Change::Downloads | Change::Filters => {
                    if this.loaded.get() {
                        this.reload();
                    }
                }
                Change::Subscriptions | Change::Account => {
                    if this.feed == Feed::Subscriptions || this.feed == Feed::ForYou {
                        this.problem.take();
                        this.last_refresh.set(None);
                        if this.page.is_mapped() {
                            this.refresh();
                        } else {
                            this.reload();
                        }
                    }
                }
            }
            true
        });
        this
    }

    /// The page was opened: show what's cached, refresh if stale.
    pub fn shown(self: &Rc<Self>) {
        if !self.loaded.get() {
            self.loaded.set(true);
            self.status.loading();
            self.reload();
        }
        let stale = self
            .last_refresh
            .get()
            .is_none_or(|t| t.elapsed() > STALE_AFTER);
        if stale {
            self.refresh();
        }
    }

    /// Fetches from YouTube, then shows the new list.
    pub fn refresh(self: &Rc<Self>) {
        if self.refreshing.replace(true) {
            return;
        }
        self.spinner.start();
        self.refresh_button.set_sensitive(false);
        let this = self.clone();
        bg::spawn(async move {
            let core = this.ctx.core.clone();
            let feed = this.feed;
            let r = bg::run(move || core.refresh(feed)).await;
            this.refreshing.set(false);
            this.spinner.stop();
            this.refresh_button.set_sensitive(true);
            this.last_refresh.set(Some(Instant::now()));
            match r {
                Ok(stats) => {
                    log::info!("{:?}: {stats}", this.feed);
                    this.problem.take();
                }
                Err(e @ FfiError::NotSignedIn) => {
                    this.problem.replace(Some(e));
                }
                Err(e) => {
                    log::warn!("refreshing {:?}: {e}", this.feed);
                    this.ctx.toast(&format!("Couldn't refresh: {e}"));
                }
            }
            this.reload();
        });
    }

    /// Shows the cached list (no network).
    pub fn reload(self: &Rc<Self>) {
        let this = self.clone();
        bg::spawn(async move {
            let core = this.ctx.core.clone();
            let feed = this.feed;
            let filter = this.filter.get();
            let hide_watched = match feed {
                Feed::Subscriptions => filter == Filter::Unwatched,
                _ => this.ctx.prefs.borrow().hide_watched,
            };
            let r = bg::run(move || core.videos(feed, hide_watched)).await;
            match r {
                Ok(mut videos) => {
                    if filter == Filter::InProgress {
                        videos.retain(|v| v.progress.is_some() && !v.watched);
                    }
                    this.show(videos);
                }
                Err(e) => this.status.message(
                    "dialog-error-symbolic",
                    "Couldn't load videos",
                    &e.to_string(),
                ),
            }
        });
    }

    fn show(self: &Rc<Self>, videos: Vec<Video>) {
        let first = self.grid.is_empty();
        self.grid.set_videos(&videos);
        if first {
            self.grid.scroll_to_top();
        }
        if !videos.is_empty() {
            self.status.content();
            return;
        }
        if self.refreshing.get() {
            self.status.loading();
            return;
        }
        let ctx = self.ctx.clone();
        match (
            self.feed,
            self.problem.borrow().is_some(),
            self.filter.get(),
        ) {
            (Feed::Subscriptions, true, _) => {
                let description = if ctx.core.has_google_client() {
                    "Sign in with Google to bring in your YouTube subscriptions, or search for channels and subscribe here."
                } else {
                    "Search for channels and subscribe here. (Signing in needs a Google OAuth client; see Settings.)"
                };
                self.status.message_with_action(
                    "yt-subscriptions-symbolic",
                    "Follow some channels",
                    description,
                    Some(("Find channels", move || ctx.go_to(Section::SearchChannels))),
                );
            }
            (Feed::Subscriptions, false, Filter::Unwatched) => self.status.message(
                "yt-check-symbolic",
                "All caught up",
                "You've watched everything from your subscriptions.",
            ),
            (Feed::Subscriptions, false, Filter::InProgress) => self.status.message(
                "yt-history-symbolic",
                "Nothing in progress",
                "Videos you stop partway show up here.",
            ),
            (Feed::Subscriptions, false, Filter::All) => self.status.message(
                "yt-subscriptions-symbolic",
                "No recent uploads",
                "Your channels haven't posted anything lately.",
            ),
            _ => self.status.message(
                "yt-foryou-symbolic",
                "Nothing here yet",
                "Watch a few videos and For you fills in with related ones.",
            ),
        }
    }

    #[allow(dead_code)]
    pub fn select_filter(&self, i: usize) {
        if let Some(chips) = &self.chips {
            chips.select(i);
        }
    }
}

/// Explore: popular videos by topic.
pub struct ExplorePage {
    ctx: Ctx,
    pub page: adw::NavigationPage,
    grid: Rc<VideoGrid>,
    status: Rc<Status>,
    topic: Cell<u32>,
    loaded: Cell<bool>,
    generation: Cell<u64>,
}

impl ExplorePage {
    pub fn new(ctx: &Ctx) -> Rc<Self> {
        let grid = VideoGrid::new(ctx);
        let status = Status::new(&grid.scroller);
        let header = widgets::header_bar();
        let refresh = widgets::icon_button("yt-refresh-symbolic", "Refresh (Ctrl+R)");
        header.pack_end(&refresh);

        let topics = ctx.core.explore_topics();
        let labels: Vec<&str> = topics.iter().map(String::as_str).collect();
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        let title = gtk::Box::builder()
            .margin_start(28)
            .margin_end(28)
            .margin_top(8)
            .css_classes(["page-header"])
            .build();
        title.append(&widgets::page_title("Explore"));
        content.append(&title);

        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&content));
        let page = adw::NavigationPage::builder()
            .title("Explore")
            .tag("Explore")
            .child(&toolbar)
            .build();
        let this = Rc::new_cyclic(|weak: &std::rc::Weak<Self>| {
            let weak = weak.clone();
            let chips = Chips::new(&labels, 0, move |i| {
                if let Some(this) = weak.upgrade() {
                    this.topic.set(i as u32);
                    this.load();
                }
            });
            let scroll = gtk::ScrolledWindow::builder()
                .vscrollbar_policy(gtk::PolicyType::Never)
                .hscrollbar_policy(gtk::PolicyType::External)
                .child(&chips.root)
                .build();
            chips.root.set_margin_start(28);
            chips.root.set_margin_end(28);
            chips.root.set_margin_top(12);
            chips.root.set_margin_bottom(4);
            content.append(&scroll);
            content.append(&status.stack);
            Self {
                ctx: ctx.clone(),
                page,
                grid,
                status,
                topic: Cell::new(0),
                loaded: Cell::new(false),
                generation: Cell::new(0),
            }
        });
        let weak = Rc::downgrade(&this);
        refresh.connect_clicked(move |_| {
            if let Some(this) = weak.upgrade() {
                this.load();
            }
        });
        let weak = Rc::downgrade(&this);
        ctx.listen(move |change| {
            let Some(this) = weak.upgrade() else {
                return false;
            };
            if matches!(change, Change::Videos | Change::Downloads | Change::Filters)
                && this.loaded.get()
            {
                this.refresh_states();
            }
            true
        });
        this
    }

    pub fn shown(self: &Rc<Self>) {
        if !self.loaded.replace(true) {
            self.load();
        }
    }

    pub fn refresh(self: &Rc<Self>) {
        self.load();
    }

    fn load(self: &Rc<Self>) {
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        self.status.loading();
        let this = self.clone();
        let topic = self.topic.get();
        bg::spawn(async move {
            let core = this.ctx.core.clone();
            let r = bg::run(move || core.explore(topic)).await;
            if this.generation.get() != generation {
                return; // another topic was picked meanwhile
            }
            match r {
                Ok(videos) if videos.is_empty() => this.status.message(
                    "yt-explore-symbolic",
                    "Nothing found",
                    "YouTube returned no videos for this topic.",
                ),
                Ok(videos) => {
                    this.grid.set_videos(&videos);
                    this.grid.scroll_to_top();
                    this.status.content();
                }
                Err(e) => this.status.message(
                    "dialog-error-symbolic",
                    "Couldn't load this topic",
                    &e.to_string(),
                ),
            }
        });
    }

    /// Watched marks and downloads changed: same list, new states.
    fn refresh_states(self: &Rc<Self>) {
        refresh_states(&self.ctx, &self.grid);
    }
}

/// Re-reads the grid's videos from the database (watched, progress,
/// downloads), in the same order.
pub fn refresh_states(ctx: &Ctx, grid: &Rc<VideoGrid>) {
    let ids: Vec<String> = grid.videos().into_iter().map(|v| v.id).collect();
    if ids.is_empty() {
        return;
    }
    let core = ctx.core.clone();
    let grid = grid.clone();
    bg::spawn(async move {
        if let Ok(videos) = bg::run(move || core.videos_by_id(ids)).await {
            grid.set_videos(&videos);
        }
    });
}

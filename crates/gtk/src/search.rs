//! Search: videos or channels.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use yt_lite_ffi::Channel;

use crate::app::{Change, Ctx};
use crate::bg;
use crate::format;
use crate::grid::VideoGrid;
use crate::widgets::{self, Chips, Status};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Videos,
    Channels,
}

pub struct SearchPage {
    ctx: Ctx,
    pub page: adw::NavigationPage,
    pub entry: gtk::SearchEntry,
    grid: Rc<VideoGrid>,
    channels: gtk::ListBox,
    channels_scroller: gtk::ScrolledWindow,
    status: Rc<Status>,
    content: gtk::Stack,
    scope: Cell<Scope>,
    chips: RefCell<Option<Chips>>,
    /// What the shown results are for, per scope.
    searched: RefCell<[String; 2]>,
    generation: Cell<u64>,
}

impl SearchPage {
    pub fn new(ctx: &Ctx) -> Rc<Self> {
        let entry = gtk::SearchEntry::builder()
            .placeholder_text("Search YouTube")
            .hexpand(true)
            .build();
        let clamp = adw::Clamp::builder()
            .maximum_size(560)
            .child(&entry)
            .build();
        let header = adw::HeaderBar::builder().title_widget(&clamp).build();

        let grid = VideoGrid::new(ctx);
        let channels = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .valign(gtk::Align::Start)
            .build();
        let channels_clamp = adw::Clamp::builder()
            .maximum_size(760)
            .margin_top(12)
            .margin_bottom(24)
            .margin_start(16)
            .margin_end(16)
            .child(&channels)
            .build();
        let channels_scroller = widgets::scroller(&channels_clamp);
        let content = gtk::Stack::new();
        content.add_named(&grid.scroller, Some("videos"));
        content.add_named(&channels_scroller, Some("channels"));
        let status = Status::new(&content);

        let body = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&body));
        let page = adw::NavigationPage::builder()
            .title("Search")
            .tag("Search")
            .child(&toolbar)
            .build();

        let this = Rc::new(Self {
            ctx: ctx.clone(),
            page,
            entry,
            grid,
            channels,
            channels_scroller,
            status,
            content,
            scope: Cell::new(Scope::Videos),
            chips: RefCell::default(),
            searched: RefCell::default(),
            generation: Cell::new(0),
        });
        let weak = Rc::downgrade(&this);
        let chips = Chips::new(&["Videos", "Channels"], 0, move |i| {
            if let Some(this) = weak.upgrade() {
                this.set_scope(if i == 0 {
                    Scope::Videos
                } else {
                    Scope::Channels
                });
            }
        });
        let top = gtk::Box::builder()
            .spacing(12)
            .margin_start(28)
            .margin_end(28)
            .margin_top(8)
            .margin_bottom(4)
            .css_classes(["page-header"])
            .build();
        top.append(&widgets::page_title("Search"));
        top.append(&chips.root);
        body.append(&top);
        body.append(&this.status.stack);
        this.chips.replace(Some(chips));
        this.status.message(
            "yt-search-symbolic",
            "Search YouTube",
            "Find videos, or channels to subscribe to.",
        );

        let weak = Rc::downgrade(&this);
        this.entry.connect_activate(move |_| {
            if let Some(this) = weak.upgrade() {
                this.search();
            }
        });
        let weak = Rc::downgrade(&this);
        ctx.listen(move |change| {
            let Some(this) = weak.upgrade() else {
                return false;
            };
            match change {
                Change::Videos | Change::Downloads => {
                    crate::feed::refresh_states(&this.ctx, &this.grid)
                }
                Change::Subscriptions if this.scope.get() == Scope::Channels => {
                    // Subscribe buttons follow along; nothing to reload.
                }
                _ => {}
            }
            true
        });
        this
    }

    pub fn shown(self: &Rc<Self>) {
        self.entry.grab_focus();
    }

    pub fn set_scope(self: &Rc<Self>, scope: Scope) {
        if self.scope.replace(scope) == scope {
            return;
        }
        if let Some(chips) = self.chips.borrow().as_ref() {
            chips.select(scope as usize);
        }
        let query = self.entry.text().trim().to_string();
        let already = self.searched.borrow()[scope as usize] == query;
        if query.is_empty() {
            self.status.message(
                "yt-search-symbolic",
                "Search YouTube",
                "Find videos, or channels to subscribe to.",
            );
        } else if already {
            self.show_scope();
        } else {
            self.search();
        }
    }

    fn show_scope(&self) {
        self.content.set_visible_child_name(match self.scope.get() {
            Scope::Videos => "videos",
            Scope::Channels => "channels",
        });
        self.status.content();
    }

    pub fn search(self: &Rc<Self>) {
        let query = self.entry.text().trim().to_string();
        if query.is_empty() {
            return;
        }
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        self.status.loading();
        let scope = self.scope.get();
        let this = self.clone();
        bg::spawn(async move {
            let core = this.ctx.core.clone();
            let q = query.clone();
            match scope {
                Scope::Videos => {
                    let r = bg::run(move || core.search(q)).await;
                    if this.generation.get() != generation {
                        return;
                    }
                    match r {
                        Ok(videos) if videos.is_empty() => this.nothing_found(&query),
                        Ok(videos) => {
                            this.grid.set_videos(&videos);
                            this.grid.scroll_to_top();
                            this.searched.borrow_mut()[0] = query;
                            this.show_scope();
                        }
                        Err(e) => this.failed(&e.to_string()),
                    }
                }
                Scope::Channels => {
                    let r = bg::run(move || core.search_channels(q)).await;
                    if this.generation.get() != generation {
                        return;
                    }
                    match r {
                        Ok(found) if found.is_empty() => this.nothing_found(&query),
                        Ok(found) => {
                            this.show_channels(found);
                            this.searched.borrow_mut()[1] = query;
                            this.show_scope();
                        }
                        Err(e) => this.failed(&e.to_string()),
                    }
                }
            }
        });
    }

    fn nothing_found(&self, query: &str) {
        self.status.message(
            "yt-search-symbolic",
            "Nothing found",
            &format!("No results for “{query}”."),
        );
    }

    fn failed(&self, reason: &str) {
        self.status
            .message("dialog-error-symbolic", "Search failed", reason);
    }

    fn show_channels(&self, found: Vec<Channel>) {
        while let Some(row) = self.channels.first_child() {
            self.channels.remove(&row);
        }
        for channel in found {
            self.channels.append(&channel_row(&self.ctx, channel));
        }
        self.channels_scroller.vadjustment().set_value(0.0);
    }
}

/// A channel in a list: avatar, name, subscribers, and a subscribe toggle.
pub fn channel_row(ctx: &Ctx, channel: Channel) -> adw::ActionRow {
    let mut subtitle = Vec::new();
    if let Some(handle) = &channel.handle {
        subtitle.push(handle.clone());
    }
    if let Some(n) = channel.subscribers {
        subtitle.push(format!("{} subscribers", format::count(n)));
    }
    if channel.low_effort {
        subtitle.push("looks mass-produced".into());
    }
    let row = adw::ActionRow::builder()
        .title(gtk::glib::markup_escape_text(&channel.title))
        .subtitle(gtk::glib::markup_escape_text(&subtitle.join(" · ")))
        .activatable(true)
        .build();
    row.add_prefix(&widgets::avatar(
        ctx,
        &channel.title,
        channel.avatar_url.as_deref(),
        40,
    ));
    let button = subscribe_button(ctx, channel.clone());
    button.set_valign(gtk::Align::Center);
    row.add_suffix(&button);
    let ctx = ctx.clone();
    row.connect_activated(move |_| ctx.open_channel(&channel.id, &channel.title));
    row
}

/// "Subscribe" (red) or "Subscribed" (outlined), toggling.
pub fn subscribe_button(ctx: &Ctx, channel: Channel) -> gtk::Button {
    let button = gtk::Button::builder()
        .css_classes(["pill", "subscribe"])
        .build();
    let state = Rc::new(Cell::new(channel.subscribed));
    let show = {
        let button = button.clone();
        move |subscribed: bool| {
            if subscribed {
                let content = adw::ButtonContent::builder()
                    .icon_name("yt-check-symbolic")
                    .label("Subscribed")
                    .build();
                button.set_child(Some(&content));
                button.remove_css_class("suggested-action");
            } else {
                button.set_label("Subscribe");
                button.add_css_class("suggested-action");
            }
        }
    };
    show(channel.subscribed);
    let show = Rc::new(show);
    let ctx2 = ctx.clone();
    let s = state.clone();
    let sh = show.clone();
    button.connect_clicked(move |b| {
        b.set_sensitive(false);
        let b = b.clone();
        let s = s.clone();
        let sh = sh.clone();
        let subscribe = !s.get();
        ctx2.set_subscribed(channel.clone(), subscribe, move |result| {
            if let Some(subscribed) = result {
                s.set(subscribed);
                sh(subscribed);
            }
            b.set_sensitive(true);
        });
    });
    button
}

//! History: what you played or marked watched, newest first.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;

use crate::app::{Change, Ctx};
use crate::bg;
use crate::grid::{MenuExtras, VideoGrid};
use crate::widgets::{self, Status};

pub struct HistoryPage {
    ctx: Ctx,
    pub page: adw::NavigationPage,
    grid: Rc<VideoGrid>,
    status: Rc<Status>,
    clear: gtk::Button,
    loaded: Cell<bool>,
}

impl HistoryPage {
    pub fn new(ctx: &Ctx) -> Rc<Self> {
        let grid = VideoGrid::new(ctx);
        grid.set_extras(MenuExtras {
            remove_from_history: true,
            ..MenuExtras::default()
        });
        let status = Status::new(&grid.scroller);
        let clear = gtk::Button::builder()
            .label("Clear…")
            .tooltip_text("Clear history")
            .build();
        let header = widgets::header_bar();
        header.pack_end(&clear);
        let top = gtk::Box::builder()
            .margin_start(28)
            .margin_end(28)
            .margin_top(8)
            .margin_bottom(4)
            .css_classes(["page-header"])
            .build();
        top.append(&widgets::page_title("History"));
        let body = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        body.append(&top);
        body.append(&status.stack);
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&body));
        let page = adw::NavigationPage::builder()
            .title("History")
            .tag("History")
            .child(&toolbar)
            .build();
        let this = Rc::new(Self {
            ctx: ctx.clone(),
            page,
            grid,
            status,
            clear,
            loaded: Cell::new(false),
        });
        let weak = Rc::downgrade(&this);
        this.clear.connect_clicked(move |_| {
            if let Some(this) = weak.upgrade() {
                confirm_clear(&this.ctx);
            }
        });
        let weak = Rc::downgrade(&this);
        ctx.listen(move |change| {
            let Some(this) = weak.upgrade() else {
                return false;
            };
            if matches!(change, Change::Videos | Change::Downloads) && this.loaded.get() {
                this.reload();
            }
            true
        });
        this
    }

    pub fn shown(self: &Rc<Self>) {
        if !self.loaded.replace(true) {
            self.status.loading();
        }
        self.reload();
    }

    fn reload(self: &Rc<Self>) {
        let this = self.clone();
        bg::spawn(async move {
            let core = this.ctx.core.clone();
            match bg::run(move || core.history()).await {
                Ok(videos) => {
                    this.grid.set_videos(&videos);
                    this.clear.set_sensitive(!videos.is_empty());
                    if videos.is_empty() {
                        this.status.message(
                            "yt-history-symbolic",
                            "No history",
                            "Videos you play show up here, with where you left off.",
                        );
                    } else {
                        this.status.content();
                    }
                }
                Err(e) => this.status.message(
                    "dialog-error-symbolic",
                    "Couldn't load history",
                    &e.to_string(),
                ),
            }
        });
    }
}

pub fn confirm_clear(ctx: &Ctx) {
    let dialog = adw::AlertDialog::new(
        Some("Clear history?"),
        Some(
            "Every video leaves History, along with its resume point and watched mark. For you starts over too.",
        ),
    );
    dialog.add_responses(&[("cancel", "Cancel"), ("clear", "Clear History")]);
    dialog.set_response_appearance("clear", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    let ctx2 = ctx.clone();
    dialog.connect_response(None, move |_, response| {
        if response != "clear" {
            return;
        }
        let ctx = ctx2.clone();
        bg::spawn(async move {
            let core = ctx.core.clone();
            match bg::run(move || core.clear_history()).await {
                Ok(()) => {
                    ctx.notify(Change::Videos);
                    ctx.toast("History cleared");
                }
                Err(e) => ctx.toast(&e.to_string()),
            }
        });
    });
    dialog.present(Some(&ctx.window));
}

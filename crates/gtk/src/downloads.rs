//! Downloads: waiting, failed and done, with progress while one runs.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use yt_lite_ffi::{Download, DownloadState};

use crate::app::{Change, Ctx};
use crate::bg;
use crate::format;
use crate::widgets::{self, Status, Thumb};

pub struct DownloadsPage {
    ctx: Ctx,
    pub page: adw::NavigationPage,
    list: gtk::ListBox,
    storage: gtk::Label,
    status: Rc<Status>,
    loaded: Cell<bool>,
    loading: Cell<bool>,
    again: Cell<bool>,
}

impl DownloadsPage {
    pub fn new(ctx: &Ctx) -> Rc<Self> {
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .valign(gtk::Align::Start)
            .build();
        let storage = gtk::Label::builder()
            .xalign(0.0)
            .css_classes(["card-meta"])
            .build();
        let column = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .build();
        column.append(&storage);
        column.append(&list);
        let clamp = adw::Clamp::builder()
            .maximum_size(860)
            .margin_top(8)
            .margin_bottom(24)
            .margin_start(16)
            .margin_end(16)
            .child(&column)
            .build();
        let scroller = widgets::scroller(&clamp);
        let status = Status::new(&scroller);
        let folder = widgets::icon_button("yt-folder-symbolic", "Open the downloads folder");
        let header = widgets::header_bar();
        header.pack_end(&folder);
        let top = gtk::Box::builder()
            .margin_start(28)
            .margin_end(28)
            .margin_top(8)
            .margin_bottom(4)
            .css_classes(["page-header"])
            .build();
        top.append(&widgets::page_title("Downloads"));
        let body = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        body.append(&top);
        body.append(&status.stack);
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&body));
        let page = adw::NavigationPage::builder()
            .title("Downloads")
            .tag("Downloads")
            .child(&toolbar)
            .build();
        let c = ctx.clone();
        folder
            .connect_clicked(move |_| c.open_folder(std::path::Path::new(&c.core.downloads_dir())));
        let this = Rc::new(Self {
            ctx: ctx.clone(),
            page,
            list,
            storage,
            status,
            loaded: Cell::new(false),
            loading: Cell::new(false),
            again: Cell::new(false),
        });
        let weak = Rc::downgrade(&this);
        ctx.listen(move |change| {
            let Some(this) = weak.upgrade() else {
                return false;
            };
            if matches!(change, Change::Downloads | Change::Videos) && this.loaded.get() {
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
        // One load at a time; progress events arrive twice a second.
        if self.loading.replace(true) {
            self.again.set(true);
            return;
        }
        let this = self.clone();
        bg::spawn(async move {
            let core = this.ctx.core.clone();
            let r = bg::run(move || (core.downloads(), core.offline_storage())).await;
            this.loading.set(false);
            match r {
                (Ok(downloads), storage) => {
                    if let Ok(s) = storage {
                        let mut text = format!(
                            "Downloads use {}",
                            format::bytes(s.saved_bytes + s.smart_bytes)
                        );
                        if let Some(free) = s.free_bytes {
                            text.push_str(&format!(" · {} free", format::bytes(free)));
                        }
                        this.storage.set_label(&text);
                    }
                    this.show(downloads);
                }
                (Err(e), _) => this.status.message(
                    "dialog-error-symbolic",
                    "Couldn't load downloads",
                    &e.to_string(),
                ),
            }
            if this.again.replace(false) {
                this.reload();
            }
        });
    }

    fn show(&self, downloads: Vec<Download>) {
        if downloads.is_empty() {
            self.status.message(
                "yt-downloads-symbolic",
                "No downloads",
                "Download a video from its page (or a card's menu) to watch it without a connection.",
            );
            return;
        }
        while let Some(row) = self.list.first_child() {
            self.list.remove(&row);
        }
        for d in downloads {
            self.list.append(&row(&self.ctx, d));
        }
        self.status.content();
    }
}

fn row(ctx: &Ctx, d: Download) -> adw::ActionRow {
    let state = match d.state {
        DownloadState::Queued => "Waiting".to_string(),
        DownloadState::Downloading if d.bytes > 0 => format!(
            "Downloading {}% · {} of {}",
            d.done_bytes * 100 / d.bytes,
            format::bytes(d.done_bytes),
            format::bytes(d.bytes)
        ),
        DownloadState::Downloading => "Downloading…".to_string(),
        DownloadState::Done => {
            let mut s = format::bytes(d.bytes);
            if d.smart {
                s.push_str(" · smart download");
            }
            if d.audio_only {
                s.push_str(" · sound only");
            }
            s
        }
        DownloadState::Failed => {
            format!("Failed: {}", d.error.as_deref().unwrap_or("unknown error"))
        }
    };
    let row = adw::ActionRow::builder()
        .title(gtk::glib::markup_escape_text(&d.video.title))
        .subtitle(gtk::glib::markup_escape_text(&format!(
            "{} · {state}",
            d.video.channel
        )))
        .title_lines(2)
        .subtitle_lines(2)
        .activatable(true)
        .build();
    let thumb = Thumb::new();
    thumb.bind(ctx, &d.video);
    let clamp = adw::Clamp::builder()
        .maximum_size(112)
        .tightening_threshold(112)
        .child(&thumb.root)
        .valign(gtk::Align::Center)
        .margin_top(6)
        .margin_bottom(6)
        .build();
    clamp.set_size_request(112, -1);
    row.add_prefix(&clamp);
    // SAFETY: never read back; keeps the thumbnail's state alive with the row.
    unsafe { row.set_data("thumb", thumb) };
    if d.state == DownloadState::Downloading && d.bytes > 0 {
        let bar = gtk::ProgressBar::builder()
            .fraction(d.done_bytes as f64 / d.bytes as f64)
            .valign(gtk::Align::Center)
            .width_request(80)
            .build();
        row.add_suffix(&bar);
    }
    if d.state == DownloadState::Failed {
        let retry = widgets::icon_button("yt-refresh-symbolic", "Try again");
        retry.add_css_class("flat");
        retry.set_valign(gtk::Align::Center);
        let (c, id) = (ctx.clone(), d.video.id.clone());
        retry.connect_clicked(move |_| c.download(id.clone()));
        row.add_suffix(&retry);
    }
    let remove = widgets::icon_button(
        "yt-trash-symbolic",
        if d.state == DownloadState::Done {
            "Delete download"
        } else {
            "Cancel"
        },
    );
    remove.add_css_class("flat");
    remove.set_valign(gtk::Align::Center);
    let (c, id) = (ctx.clone(), d.video.id.clone());
    remove.connect_clicked(move |_| c.remove_download(id.clone()));
    row.add_suffix(&remove);
    let (c, v) = (ctx.clone(), d.video);
    row.connect_activated(move |_| c.open_video(v.clone(), Vec::new()));
    row
}

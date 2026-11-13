//! Settings: account, playback, feeds, downloads, storage.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;

use crate::app::{self, Change, Ctx};
use crate::bg;
use crate::format;
use crate::widgets;

const QUALITIES: [(u32, &str); 4] = [
    (720, "720p"),
    (1080, "1080p"),
    (1440, "1440p"),
    (2160, "4K"),
];
const DOWNLOAD_QUALITIES: [(u32, &str); 4] =
    [(360, "360p"), (480, "480p"), (720, "720p"), (1080, "1080p")];

pub struct SettingsPage {
    ctx: Ctx,
    pub page: adw::NavigationPage,
    account: adw::ActionRow,
    account_button: gtk::Button,
    storage: adw::ActionRow,
    signed_in: Cell<bool>,
}

impl SettingsPage {
    pub fn new(ctx: &Ctx) -> Rc<Self> {
        let prefs_page = adw::PreferencesPage::new();

        // Account
        let account_group = adw::PreferencesGroup::builder()
            .title("YouTube account")
            .description("Signing in brings in your YouTube subscriptions. yt-lite only reads: subscribing and unsubscribing here never changes your account.")
            .build();
        let account = adw::ActionRow::builder().title("Not signed in").build();
        account.add_prefix(&gtk::Image::from_icon_name("yt-account-symbolic"));
        let account_button = gtk::Button::builder()
            .valign(gtk::Align::Center)
            .css_classes(["pill"])
            .build();
        account.add_suffix(&account_button);
        account_group.add(&account);
        if !ctx.core.has_google_client() {
            let file = app::config_file(&ctx.root_dir);
            let row = adw::ActionRow::builder()
                .title("No Google OAuth client")
                .subtitle(gtk::glib::markup_escape_text(&format!(
                    "Signing in needs a client of type “Desktop app”. Put its ID and secret under [google] in {}, then restart. You can still subscribe to channels without signing in.",
                    file.display()
                )))
                .subtitle_lines(6)
                .build();
            let open = widgets::icon_button("yt-folder-symbolic", "Open the folder");
            open.add_css_class("flat");
            open.set_valign(gtk::Align::Center);
            let c = ctx.clone();
            open.connect_clicked(move |_| c.open_folder(&c.root_dir));
            row.add_suffix(&open);
            account_group.add(&row);
        }
        prefs_page.add(&account_group);

        // Playback
        let playback = adw::PreferencesGroup::builder()
            .title("Playback")
            .description("Audio only plays just the sound (good for podcasts), with much less data. A video's Listen button does it for that video.")
            .build();
        let prefs = ctx.prefs.borrow().clone();
        let quality = combo_row(
            ctx,
            "Maximum quality",
            &QUALITIES,
            prefs.max_height,
            |p, v| p.max_height = v,
        );
        playback.add(&quality);
        let audio = adw::SwitchRow::builder()
            .title("Audio only")
            .active(prefs.audio_only)
            .build();
        let c = ctx.clone();
        audio.connect_active_notify(move |r| c.update_prefs(|p| p.audio_only = r.is_active()));
        playback.add(&audio);
        prefs_page.add(&playback);

        // Feeds
        let feeds = adw::PreferencesGroup::builder()
            .title("Feeds")
            .description("For you, Explore and Search leave out channels under two years old that already average two or more uploads a week, which is what AI-generated channels tend to look like. Subscriptions always show everything.")
            .build();
        let hide_watched = adw::SwitchRow::builder()
            .title("Hide watched videos")
            .subtitle("In Subscriptions and For you")
            .active(prefs.hide_watched)
            .build();
        let c = ctx.clone();
        hide_watched.connect_active_notify(move |r| {
            c.update_prefs(|p| p.hide_watched = r.is_active());
            c.notify(Change::Filters);
        });
        feeds.add(&hide_watched);
        let low_effort = adw::SwitchRow::builder()
            .title("Hide mass-produced channels")
            .active(prefs.hide_low_effort)
            .build();
        let c = ctx.clone();
        low_effort.connect_active_notify(move |r| {
            let hide = r.is_active();
            c.update_prefs(|p| p.hide_low_effort = hide);
            c.core.set_hide_low_effort(hide);
            c.notify(Change::Filters);
        });
        feeds.add(&low_effort);
        prefs_page.add(&feeds);

        // Downloads
        let downloads = adw::PreferencesGroup::builder().title("Downloads").build();
        downloads.add(&combo_row(
            ctx,
            "Download quality",
            &DOWNLOAD_QUALITIES,
            prefs.download_quality,
            |p, v| p.download_quality = v,
        ));
        let storage = adw::ActionRow::builder().title("Storage").build();
        let open = widgets::icon_button("yt-folder-symbolic", "Open the downloads folder");
        open.add_css_class("flat");
        open.set_valign(gtk::Align::Center);
        let c = ctx.clone();
        open.connect_clicked(move |_| c.open_folder(std::path::Path::new(&c.core.downloads_dir())));
        storage.add_suffix(&open);
        downloads.add(&storage);
        prefs_page.add(&downloads);

        // Data
        let data = adw::PreferencesGroup::builder().title("Data").build();
        let folder = adw::ActionRow::builder()
            .title("Data folder")
            .subtitle(gtk::glib::markup_escape_text(
                &ctx.root_dir.display().to_string(),
            ))
            .subtitle_selectable(true)
            .build();
        let open = widgets::icon_button("yt-folder-symbolic", "Open the folder");
        open.add_css_class("flat");
        open.set_valign(gtk::Align::Center);
        let c = ctx.clone();
        open.connect_clicked(move |_| c.open_folder(&c.root_dir));
        folder.add_suffix(&open);
        data.add(&folder);
        let clear_row = adw::ActionRow::builder()
            .title("History")
            .subtitle("Every video you played, with its resume point")
            .build();
        let clear = gtk::Button::builder()
            .label("Clear…")
            .valign(gtk::Align::Center)
            .css_classes(["destructive-action"])
            .build();
        let c = ctx.clone();
        clear.connect_clicked(move |_| crate::history::confirm_clear(&c));
        clear_row.add_suffix(&clear);
        data.add(&clear_row);
        prefs_page.add(&data);

        let about = adw::PreferencesGroup::builder()
            .title("About")
            .description(format!(
                "yt-lite {} · an unofficial YouTube subscriptions client. Streams are resolved natively and played with GStreamer.",
                env!("CARGO_PKG_VERSION")
            ))
            .build();
        prefs_page.add(&about);

        let header = widgets::header_bar();
        let top = gtk::Box::builder()
            .margin_start(28)
            .margin_end(28)
            .margin_top(8)
            .css_classes(["page-header"])
            .build();
        top.append(&widgets::page_title("Settings"));
        let body = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        body.append(&top);
        prefs_page.set_vexpand(true);
        body.append(&prefs_page);
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&body));
        let page = adw::NavigationPage::builder()
            .title("Settings")
            .tag("Settings")
            .child(&toolbar)
            .build();

        let this = Rc::new(Self {
            ctx: ctx.clone(),
            page,
            account,
            account_button,
            storage,
            signed_in: Cell::new(false),
        });
        let weak = Rc::downgrade(&this);
        this.account_button.connect_clicked(move |_| {
            if let Some(this) = weak.upgrade() {
                if this.signed_in.get() {
                    crate::signin::sign_out(&this.ctx);
                } else {
                    crate::signin::sign_in(&this.ctx);
                }
            }
        });
        let weak = Rc::downgrade(&this);
        ctx.listen(move |change| {
            let Some(this) = weak.upgrade() else {
                return false;
            };
            match change {
                Change::Account => this.update_account(),
                Change::Downloads => this.update_storage(),
                _ => {}
            }
            true
        });
        this
    }

    pub fn shown(self: &Rc<Self>) {
        self.update_account();
        self.update_storage();
    }

    fn update_account(self: &Rc<Self>) {
        let this = self.clone();
        bg::spawn(async move {
            let core = this.ctx.core.clone();
            let signed_in = bg::run(move || core.is_signed_in()).await;
            let has_client = this.ctx.core.has_google_client();
            this.signed_in.set(signed_in);
            this.account.set_title(if signed_in {
                "Signed in with Google"
            } else {
                "Not signed in"
            });
            this.account_button
                .set_label(if signed_in { "Sign Out" } else { "Sign In…" });
            this.account_button.set_sensitive(signed_in || has_client);
            if signed_in {
                this.account_button.remove_css_class("suggested-action");
            } else {
                this.account_button.add_css_class("suggested-action");
            }
        });
    }

    fn update_storage(self: &Rc<Self>) {
        let this = self.clone();
        bg::spawn(async move {
            let core = this.ctx.core.clone();
            if let Ok(s) = bg::run(move || core.offline_storage()).await {
                let mut text = match (s.saved_bytes + s.smart_bytes, s.smart_bytes) {
                    (0, _) => "Nothing downloaded".to_string(),
                    (all, 0) => format!("{} downloaded", format::bytes(all)),
                    (all, smart) => format!(
                        "{} downloaded, {} of it smart downloads",
                        format::bytes(all),
                        format::bytes(smart)
                    ),
                };
                if let Some(free) = s.free_bytes {
                    text.push_str(&format!(" · {} free", format::bytes(free)));
                }
                this.storage.set_subtitle(&text);
            }
        });
    }
}

fn combo_row(
    ctx: &Ctx,
    title: &str,
    options: &'static [(u32, &'static str)],
    current: u32,
    set: fn(&mut crate::prefs::Prefs, u32),
) -> adw::ComboRow {
    let labels: Vec<&str> = options.iter().map(|(_, l)| *l).collect();
    let model = gtk::StringList::new(&labels);
    let selected = options
        .iter()
        .position(|(v, _)| *v == current)
        .unwrap_or(options.len().saturating_sub(1)) as u32;
    let row = adw::ComboRow::builder()
        .title(title)
        .model(&model)
        .selected(selected)
        .build();
    let c = ctx.clone();
    row.connect_selected_notify(move |r| {
        if let Some((value, _)) = options.get(r.selected() as usize) {
            c.update_prefs(|p| set(p, *value));
        }
    });
    row
}

//! The main window: a sidebar of sections beside a navigation stack
//! (`AdwNavigationSplitView`), collapsing to one pane on narrow windows.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::app::{self, App, Ctx};
use crate::downloads::DownloadsPage;
use crate::feed::{ExplorePage, FeedPage};
use crate::history::HistoryPage;
use crate::search::{Scope, SearchPage};
use crate::settings::SettingsPage;
use yt_lite_ffi::Feed;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    Subscriptions,
    ForYou,
    Explore,
    Search,
    /// Search, looking for channels.
    SearchChannels,
    History,
    Downloads,
    Settings,
}

const SIDEBAR: [(Section, &str, &str); 7] = [
    (
        Section::Subscriptions,
        "Subscriptions",
        "yt-subscriptions-symbolic",
    ),
    (Section::ForYou, "For you", "yt-foryou-symbolic"),
    (Section::Explore, "Explore", "yt-explore-symbolic"),
    (Section::Search, "Search", "yt-search-symbolic"),
    (Section::History, "History", "yt-history-symbolic"),
    (Section::Downloads, "Downloads", "yt-downloads-symbolic"),
    (Section::Settings, "Settings", "yt-settings-symbolic"),
];

#[derive(Clone)]
enum Page {
    Feed(Rc<FeedPage>),
    Explore(Rc<ExplorePage>),
    Search(Rc<SearchPage>),
    History(Rc<HistoryPage>),
    Downloads(Rc<DownloadsPage>),
    Settings(Rc<SettingsPage>),
}

impl Page {
    fn page(&self) -> &adw::NavigationPage {
        match self {
            Page::Feed(p) => &p.page,
            Page::Explore(p) => &p.page,
            Page::Search(p) => &p.page,
            Page::History(p) => &p.page,
            Page::Downloads(p) => &p.page,
            Page::Settings(p) => &p.page,
        }
    }

    fn shown(&self) {
        match self {
            Page::Feed(p) => p.shown(),
            Page::Explore(p) => p.shown(),
            Page::Search(p) => p.shown(),
            Page::History(p) => p.shown(),
            Page::Downloads(p) => p.shown(),
            Page::Settings(p) => p.shown(),
        }
    }

    fn refresh(&self) {
        match self {
            Page::Feed(p) => p.refresh(),
            Page::Explore(p) => p.refresh(),
            Page::Search(p) => p.search(),
            Page::History(p) => p.shown(),
            Page::Downloads(p) => p.shown(),
            Page::Settings(_) => {}
        }
    }
}

struct Window {
    ctx: Ctx,
    list: gtk::ListBox,
    content: adw::NavigationPage,
    pages: RefCell<HashMap<Section, Page>>,
    current: Cell<Section>,
    selecting: Cell<bool>,
}

/// Pages pushed on the stack (videos, channels) and the objects that run
/// them, released once the page leaves the stack.
#[derive(Default)]
pub struct Retained(RefCell<Vec<(adw::NavigationPage, Rc<dyn Any>)>>);

thread_local! {
    static RETAINED: Retained = Retained::default();
}

pub fn retain(_ctx: &Ctx, page: &adw::NavigationPage, owner: Rc<dyn Any>) {
    RETAINED.with(|r| r.0.borrow_mut().push((page.clone(), owner)));
}

/// The watch page behind `page`, if it is one.
#[cfg_attr(not(debug_assertions), allow(dead_code))]
pub fn find_watch(page: &adw::NavigationPage) -> Option<Rc<crate::watch::Watch>> {
    RETAINED.with(|r| {
        r.0.borrow()
            .iter()
            .find(|(p, _)| p == page)
            .and_then(|(_, owner)| owner.clone().downcast::<crate::watch::Watch>().ok())
    })
}

fn prune_retained(nav: &adw::NavigationView) {
    let gone: Vec<_> = RETAINED.with(|r| {
        let mut all = r.0.borrow_mut();
        let (keep, gone): (Vec<_>, Vec<_>) = all
            .drain(..)
            .partition(|(page, _)| crate::watch::in_stack(nav, page));
        *all = keep;
        gone
    });
    drop(gone); // outside the borrow: owners may run code as they go
}

pub fn activate(app: &adw::Application) {
    if let Some(window) = app.active_window() {
        window.present();
        return;
    }
    let root_dir = app::root_dir();
    let core = match app::open_core(&root_dir) {
        Ok(core) => core,
        Err(e) => {
            log::error!("{e}");
            error_window(app, &e);
            return;
        }
    };
    log::info!("data folder: {}", root_dir.display());

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("yt-lite")
        .width_request(360)
        .height_request(294)
        .build();
    let toasts = adw::ToastOverlay::new();
    let nav = adw::NavigationView::new();
    let content = adw::NavigationPage::builder()
        .title("Subscriptions")
        .tag("content")
        .child(&nav)
        .build();

    let list = gtk::ListBox::builder()
        .css_classes(["navigation-sidebar"])
        .selection_mode(gtk::SelectionMode::Single)
        .build();
    for (_, label, icon) in SIDEBAR {
        let row_box = gtk::Box::builder().spacing(12).build();
        row_box.append(&gtk::Image::from_icon_name(icon));
        row_box.append(&gtk::Label::builder().label(label).xalign(0.0).build());
        list.append(&gtk::ListBoxRow::builder().child(&row_box).build());
    }
    let sidebar_scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&list)
        .build();
    let brand = gtk::Box::builder().spacing(10).build();
    let mark = gtk::Image::builder()
        .icon_name("yt-play-symbolic")
        .pixel_size(10)
        .valign(gtk::Align::Center)
        .css_classes(["brand-mark"])
        .build();
    brand.append(&mark);
    brand.append(
        &gtk::Label::builder()
            .label("yt-lite")
            .css_classes(["brand-name"])
            .build(),
    );
    let sidebar_header = adw::HeaderBar::builder().title_widget(&brand).build();
    let menu = gio::Menu::new();
    menu.append(Some("Keyboard Shortcuts"), Some("win.shortcuts"));
    menu.append(Some("About yt-lite"), Some("win.about"));
    menu.append(Some("Quit"), Some("app.quit"));
    sidebar_header.pack_end(
        &gtk::MenuButton::builder()
            .icon_name("open-menu-symbolic")
            .menu_model(&menu)
            .tooltip_text("Main menu")
            .primary(true)
            .build(),
    );
    let sidebar_toolbar = adw::ToolbarView::new();
    sidebar_toolbar.add_top_bar(&sidebar_header);
    sidebar_toolbar.set_content(Some(&sidebar_scroller));
    let sidebar = adw::NavigationPage::builder()
        .title("yt-lite")
        .child(&sidebar_toolbar)
        .build();
    let split = adw::NavigationSplitView::builder()
        .sidebar(&sidebar)
        .content(&content)
        .min_sidebar_width(200.0)
        .max_sidebar_width(250.0)
        .sidebar_width_fraction(0.18)
        .build();

    let fullscreen_host = adw::Bin::builder().css_classes(["fullscreen-host"]).build();
    let root = gtk::Stack::new();
    root.add_named(&split, Some("main"));
    root.add_named(&fullscreen_host, Some("fullscreen"));
    toasts.set_child(Some(&root));
    window.set_content(Some(&toasts));

    let narrow = adw::Breakpoint::new(
        adw::BreakpointCondition::parse("max-width: 720sp").expect("a valid condition"),
    );
    narrow.add_setter(&split, "collapsed", Some(&true.to_value()));
    window.add_breakpoint(narrow);

    let ctx = App::new(
        core,
        root_dir,
        window.clone(),
        toasts,
        nav.clone(),
        split,
        root,
        fullscreen_host,
    );
    {
        let prefs = ctx.prefs.borrow();
        window.set_default_size(prefs.window_width, prefs.window_height);
        window.set_maximized(prefs.maximized);
    }

    let win = Rc::new(Window {
        ctx: ctx.clone(),
        list,
        content,
        pages: RefCell::default(),
        current: Cell::new(Section::Subscriptions),
        selecting: Cell::new(false),
    });
    let w = Rc::downgrade(&win);
    win.list.connect_row_activated(move |_, row| {
        if let Some(win) = w.upgrade()
            && !win.selecting.get()
            && let Some((section, _, _)) = SIDEBAR.get(row.index() as usize)
        {
            win.show(*section);
        }
    });
    let w = Rc::downgrade(&win);
    *ctx.go_to.borrow_mut() = Some(Box::new(move |section| {
        if let Some(win) = w.upgrade() {
            win.show(section);
        }
    }));
    let n = nav.clone();
    nav.connect_popped(move |_, _| {
        let n = n.clone();
        glib::idle_add_local_once(move || prune_retained(&n));
    });
    let n = nav.clone();
    nav.connect_replaced(move |_| {
        let n = n.clone();
        glib::idle_add_local_once(move || prune_retained(&n));
    });

    add_window_actions(&win);
    add_fullscreen_keys(&ctx);
    connect_close(&ctx);

    let c = ctx.clone();
    let quit_app = app.clone();
    ctx.mpris
        .start(move || c.window.present(), move || quit_app.quit());

    win.show(Section::Subscriptions);
    window.present();
    #[cfg(debug_assertions)]
    {
        let w = Rc::downgrade(&win);
        crate::devtools::run(&ctx, move |query| {
            let Some(win) = w.upgrade() else { return };
            win.show(Section::Search);
            if let Some(Page::Search(search)) = win.pages.borrow().get(&Section::Search).cloned() {
                search.entry.set_text(query);
                search.search();
            }
        });
    }

    // Finish downloads left waiting last time.
    let c = ctx.clone();
    crate::bg::spawn(async move {
        let core = c.core.clone();
        if crate::bg::run(move || core.downloads_waiting())
            .await
            .unwrap_or(0)
            > 0
        {
            c.run_downloads();
        }
    });
    // Keep `win` alive with the window.
    // SAFETY: never read back; it only ties the controller's lifetime to the window.
    unsafe { window.set_data("controller", win) };
}

impl Window {
    fn show(self: &Rc<Self>, section: Section) {
        let target = match section {
            Section::SearchChannels => Section::Search,
            s => s,
        };
        if let Some(i) = SIDEBAR.iter().position(|(s, _, _)| *s == target) {
            self.selecting.set(true);
            self.list
                .select_row(self.list.row_at_index(i as i32).as_ref());
            self.selecting.set(false);
        }
        // Leaving the video pages behind: stop playback.
        if self.ctx.nav.navigation_stack().n_items() > 1 || self.current.get() != target {
            self.ctx.stop_player();
        }
        self.current.set(target);
        let page = self.page(target);
        let page_ref = self
            .pages
            .borrow()
            .get(&target)
            .cloned()
            .expect("just created");
        self.ctx.nav.replace(std::slice::from_ref(&page));
        self.content.set_title(&page.title());
        self.ctx.split.set_show_content(true);
        page_ref.shown();
        if section == Section::SearchChannels
            && let Page::Search(search) = &page_ref
        {
            search.set_scope(Scope::Channels);
        }
    }

    fn page(&self, section: Section) -> adw::NavigationPage {
        if let Some(p) = self.pages.borrow().get(&section) {
            return p.page().clone();
        }
        let ctx = &self.ctx;
        let page = match section {
            Section::Subscriptions => Page::Feed(FeedPage::new(ctx, Feed::Subscriptions)),
            Section::ForYou => Page::Feed(FeedPage::new(ctx, Feed::ForYou)),
            Section::Explore => Page::Explore(ExplorePage::new(ctx)),
            Section::Search | Section::SearchChannels => Page::Search(SearchPage::new(ctx)),
            Section::History => Page::History(HistoryPage::new(ctx)),
            Section::Downloads => Page::Downloads(DownloadsPage::new(ctx)),
            Section::Settings => Page::Settings(SettingsPage::new(ctx)),
        };
        let nav_page = page.page().clone();
        self.pages.borrow_mut().insert(section, page);
        nav_page
    }

    fn refresh(&self) {
        if let Some(p) = self.pages.borrow().get(&self.current.get()) {
            p.refresh();
        }
    }
}

fn add_window_actions(win: &Rc<Window>) {
    let window = &win.ctx.window;
    let action = |name: &str, f: Box<dyn Fn()>| {
        let a = gio::SimpleAction::new(name, None);
        a.connect_activate(move |_, _| f());
        window.add_action(&a);
    };
    let w = Rc::downgrade(win);
    action(
        "refresh",
        Box::new(move || {
            if let Some(win) = w.upgrade() {
                win.refresh();
            }
        }),
    );
    let w = Rc::downgrade(win);
    action(
        "search",
        Box::new(move || {
            if let Some(win) = w.upgrade() {
                win.show(Section::Search);
            }
        }),
    );
    for (i, (section, _, _)) in SIDEBAR.iter().enumerate() {
        let w = Rc::downgrade(win);
        let section = *section;
        action(
            &format!("section-{}", i + 1),
            Box::new(move || {
                if let Some(win) = w.upgrade() {
                    win.show(section);
                }
            }),
        );
    }
    let c = win.ctx.clone();
    action("about", Box::new(move || about(&c)));
    let c = win.ctx.clone();
    action("shortcuts", Box::new(move || shortcuts(&c)));
    let c = win.ctx.clone();
    action("fullscreen", Box::new(move || c.toggle_fullscreen()));
}

pub fn add_app_actions(app: &adw::Application) {
    let quit = gio::SimpleAction::new("quit", None);
    let a = app.clone();
    quit.connect_activate(move |_, _| {
        for w in a.windows() {
            w.close();
        }
    });
    app.add_action(&quit);
    app.set_accels_for_action("app.quit", &["<Control>q"]);
    app.set_accels_for_action("window.close", &["<Control>w"]);
    app.set_accels_for_action("win.refresh", &["<Control>r", "F5"]);
    app.set_accels_for_action("win.search", &["<Control>f"]);
    for i in 1..=SIDEBAR.len() {
        app.set_accels_for_action(&format!("win.section-{i}"), &[&format!("<Alt>{i}")]);
    }
}

/// While a video fills the window: Escape or F leave, and the player keys
/// work (nothing else has focus). The window manager's own unfullscreen
/// leaves too.
fn add_fullscreen_keys(ctx: &Ctx) {
    use crate::mpris::Command;
    let controller = gtk::ShortcutController::new();
    controller.set_scope(gtk::ShortcutScope::Global);
    let add = |keys: &str, f: Box<dyn Fn(&App)>| {
        let c = Rc::downgrade(ctx);
        controller.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string(keys),
            Some(gtk::CallbackAction::new(move |_, _| match c.upgrade() {
                Some(ctx) if ctx.root.visible_child_name().as_deref() == Some("fullscreen") => {
                    f(&ctx);
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            })),
        ));
    };
    add("Escape|f", Box::new(|ctx| ctx.toggle_fullscreen()));
    add(
        "space|k",
        Box::new(|ctx| ctx.player_command(Command::PlayPause)),
    );
    add(
        "Left|j",
        Box::new(|ctx| ctx.player_command(Command::Seek(-10_000_000))),
    );
    add(
        "Right|l",
        Box::new(|ctx| ctx.player_command(Command::Seek(10_000_000))),
    );
    add("m", Box::new(|ctx| ctx.player_command(Command::ToggleMute)));
    ctx.fullscreen_host.add_controller(controller);
    let c = Rc::downgrade(ctx);
    ctx.window.connect_fullscreened_notify(move |w| {
        if let Some(ctx) = c.upgrade()
            && !w.is_fullscreen()
            && ctx.root.visible_child_name().as_deref() == Some("fullscreen")
        {
            ctx.toggle_fullscreen();
        }
    });
}

fn connect_close(ctx: &Ctx) {
    let c = Rc::downgrade(ctx);
    ctx.window.connect_close_request(move |window| {
        let Some(ctx) = c.upgrade() else {
            return glib::Propagation::Proceed;
        };
        // No time for worker threads now: save the resume point here.
        RETAINED.with(|r| {
            for (_, owner) in r.0.borrow().iter() {
                if let Some(watch) = owner.downcast_ref::<crate::watch::Watch>() {
                    watch.save_now();
                }
            }
        });
        ctx.cancel_downloads();
        let (width, height) = window.default_size();
        let maximized = window.is_maximized();
        ctx.update_prefs(|p| {
            if !maximized {
                p.window_width = width;
                p.window_height = height;
            }
            p.maximized = maximized;
        });
        glib::Propagation::Proceed
    });
}

fn about(ctx: &Ctx) {
    let about = adw::AboutDialog::builder()
        .application_name("yt-lite")
        .application_icon(crate::APP_ID)
        .version(env!("CARGO_PKG_VERSION"))
        .comments("An unofficial, lightweight YouTube subscriptions client.\n\nNot affiliated with or endorsed by YouTube or Google.")
        .license_type(gtk::License::MitX11)
        .build();
    about.present(Some(&ctx.window));
}

fn shortcuts(ctx: &Ctx) {
    let rows = [
        ("Ctrl+R / F5", "Refresh"),
        ("Ctrl+F", "Search"),
        ("Alt+1 … Alt+7", "Go to a section"),
        ("Space / K", "Play or pause"),
        ("← / J, → / L", "Back or forward 10 seconds"),
        ("F, double-click", "Fullscreen"),
        ("M", "Mute"),
        ("Escape / Alt+←", "Back"),
        ("Ctrl+Q", "Quit"),
    ];
    let group = adw::PreferencesGroup::new();
    for (keys, what) in rows {
        let row = adw::ActionRow::builder().title(what).build();
        row.add_suffix(
            &gtk::Label::builder()
                .label(keys)
                .css_classes(["dim-label", "monospace"])
                .build(),
        );
        group.add(&row);
    }
    let page = adw::PreferencesPage::new();
    page.add(&group);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&page));
    let dialog = adw::Dialog::builder()
        .title("Keyboard Shortcuts")
        .content_width(420)
        .content_height(560)
        .child(&toolbar)
        .build();
    dialog.present(Some(&ctx.window));
}

fn error_window(app: &adw::Application, error: &str) {
    let status = adw::StatusPage::builder()
        .icon_name("dialog-error-symbolic")
        .title("yt-lite couldn't start")
        .description(glib::markup_escape_text(error))
        .build();
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&status));
    adw::ApplicationWindow::builder()
        .application(app)
        .title("yt-lite")
        .default_width(560)
        .default_height(420)
        .content(&toolbar)
        .build()
        .present();
}

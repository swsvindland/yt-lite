//! The video grid every list uses: virtualized (only visible cards exist),
//! click to watch, right-click or long-press for more.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use yt_lite_ffi::{Offline, Video};

use crate::app::Ctx;
use crate::widgets::Card;

/// Extra entries a list adds to the card menu.
#[derive(Clone, Copy, Default)]
pub struct MenuExtras {
    pub remove_from_history: bool,
    /// Hide "Open channel" (on that channel's own page).
    pub no_channel: bool,
}

pub struct VideoGrid {
    pub scroller: gtk::ScrolledWindow,
    pub view: gtk::GridView,
    store: gio::ListStore,
    ctx: Ctx,
    extras: Cell<MenuExtras>,
    /// Called when the list is scrolled to its end (to load more).
    on_end: RefCell<Option<Box<dyn Fn()>>>,
    /// The view's list items, to redraw cards whose video changed in place.
    list_items: RefCell<Vec<glib::WeakRef<gtk::ListItem>>>,
}

impl VideoGrid {
    pub fn new(ctx: &Ctx) -> Rc<Self> {
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let factory = gtk::SignalListItemFactory::new();
        let view = gtk::GridView::builder()
            .model(&gtk::NoSelection::new(Some(store.clone())))
            .factory(&factory)
            .max_columns(8)
            .min_columns(1)
            .single_click_activate(true)
            // Rows as tall as their cards' natural height (thumbnails
            // shrink to nothing at their minimum).
            .vscroll_policy(gtk::ScrollablePolicy::Natural)
            .css_classes(["video-grid"])
            .build();
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&view)
            .build();
        let grid = Rc::new(Self {
            scroller,
            view,
            store,
            ctx: ctx.clone(),
            extras: Cell::default(),
            on_end: RefCell::default(),
            list_items: RefCell::default(),
        });

        let weak = Rc::downgrade(&grid);
        factory.connect_setup(move |_, item| {
            let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
            if let Some(grid) = weak.upgrade() {
                let mut items = grid.list_items.borrow_mut();
                items.retain(|i| i.upgrade().is_some());
                items.push(item.downgrade());
            }
            let card = Card::new();
            item.set_child(Some(&card.root));
            let w = weak.clone();
            let c = card.clone();
            let menu = move |x: f64, y: f64| {
                if let (Some(grid), Some(video)) = (w.upgrade(), c.video.borrow().clone()) {
                    grid.popup_menu(&c.root, video, x, y);
                }
            };
            let click = gtk::GestureClick::builder()
                .button(gdk::BUTTON_SECONDARY)
                .build();
            let m = menu.clone();
            click.connect_pressed(move |g, _, x, y| {
                g.set_state(gtk::EventSequenceState::Claimed);
                m(x, y);
            });
            card.root.add_controller(click);
            let press = gtk::GestureLongPress::builder().touch_only(true).build();
            press.connect_pressed(move |_, x, y| menu(x, y));
            card.root.add_controller(press);
            // SAFETY: only ever read back as `Rc<Card>` (in bind, below).
            unsafe { item.set_data("card", card) };
        });
        let ctx2 = ctx.clone();
        factory.connect_bind(move |_, item| {
            let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
            bind_item(&ctx2, item);
        });

        let weak = Rc::downgrade(&grid);
        grid.view.connect_activate(move |_, pos| {
            if let Some(grid) = weak.upgrade() {
                let videos = grid.videos();
                if let Some(video) = videos.get(pos as usize).cloned() {
                    let up_next = videos.into_iter().skip(pos as usize + 1).take(20).collect();
                    grid.ctx.open_video(video, up_next);
                }
            }
        });
        let weak = Rc::downgrade(&grid);
        grid.scroller.connect_edge_reached(move |_, pos| {
            if pos == gtk::PositionType::Bottom
                && let Some(grid) = weak.upgrade()
                && let Some(f) = grid.on_end.borrow().as_ref()
            {
                f();
            }
        });
        grid
    }

    pub fn set_extras(&self, extras: MenuExtras) {
        self.extras.set(extras);
    }

    pub fn connect_end_reached(&self, f: impl Fn() + 'static) {
        self.on_end.replace(Some(Box::new(f)));
    }

    /// Replaces the list. Videos that stay where they were (the same ones
    /// at the start and at the end) keep their items and only get their new
    /// state (watched, progress, downloads), and only the part between them
    /// is replaced. That keeps the scroll position: GtkGridView goes back to
    /// the top when the item it's anchored to is removed, as it is when
    /// everything is replaced.
    pub fn set_videos(&self, videos: &[Video]) {
        let old: Vec<glib::BoxedAnyObject> = (0..self.store.n_items())
            .filter_map(|i| self.store.item(i).and_downcast())
            .collect();
        let same = |(o, v): &(&glib::BoxedAnyObject, &Video)| o.borrow::<Video>().id == v.id;
        let prefix = old.iter().zip(videos).take_while(&same).count();
        let suffix = old[prefix..]
            .iter()
            .rev()
            .zip(videos[prefix..].iter().rev())
            .take_while(&same)
            .count();
        let kept = old.iter().zip(videos).take(prefix);
        let kept_at_end = old.iter().rev().zip(videos.iter().rev()).take(suffix);
        for (o, v) in kept.chain(kept_at_end) {
            o.replace(v.clone());
        }
        let removed = old.len() - prefix - suffix;
        let added: Vec<glib::BoxedAnyObject> = videos[prefix..videos.len() - suffix]
            .iter()
            .cloned()
            .map(glib::BoxedAnyObject::new)
            .collect();
        if removed > 0 || !added.is_empty() {
            self.store.splice(prefix as u32, removed as u32, &added);
        }
        // The cards on screen still show the old state of kept videos.
        let items: Vec<gtk::ListItem> = self
            .list_items
            .borrow()
            .iter()
            .filter_map(|i| i.upgrade())
            .collect();
        for item in &items {
            bind_item(&self.ctx, item);
        }
    }

    pub fn append(&self, videos: &[Video]) {
        let items: Vec<glib::BoxedAnyObject> = videos
            .iter()
            .cloned()
            .map(glib::BoxedAnyObject::new)
            .collect();
        self.store.extend_from_slice(&items);
    }

    pub fn videos(&self) -> Vec<Video> {
        (0..self.store.n_items())
            .filter_map(|i| self.store.item(i).and_downcast::<glib::BoxedAnyObject>())
            .map(|o| o.borrow::<Video>().clone())
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.store.n_items() == 0
    }

    pub fn scroll_to_top(&self) {
        self.scroller.vadjustment().set_value(0.0);
    }

    fn popup_menu(self: &Rc<Self>, anchor: &gtk::Box, video: Video, x: f64, y: f64) {
        let popover = video_menu(&self.ctx, &video, self.extras.get(), Some(&self.videos()));
        popover.set_parent(anchor);
        popover.set_has_arrow(false);
        popover.set_halign(gtk::Align::Start);
        popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        popover.connect_closed(|p| {
            let p = p.clone();
            glib::idle_add_local_once(move || p.unparent());
        });
        popover.popup();
    }
}

/// Shows `item`'s video on its card. Binding the same video again only
/// updates its labels and badges (the thumbnail stays).
fn bind_item(ctx: &Ctx, item: &gtk::ListItem) {
    let Some(obj) = item.item().and_downcast::<glib::BoxedAnyObject>() else {
        return;
    };
    // SAFETY: set in setup as `Rc<Card>`.
    let card = unsafe { item.data::<Rc<Card>>("card").map(|p| p.as_ref().clone()) };
    if let Some(card) = card {
        card.bind(ctx, &obj.borrow::<Video>());
    }
}

/// The per-video menu (cards, the watch page). `list`: the list it's in,
/// for "up next".
pub fn video_menu(
    ctx: &Ctx,
    video: &Video,
    extras: MenuExtras,
    list: Option<&[Video]>,
) -> gtk::PopoverMenu {
    let menu = gio::Menu::new();
    let play = gio::Menu::new();
    play.append(Some("Play"), Some("card.play"));
    play.append(Some("Listen"), Some("card.listen"));
    menu.append_section(None, &play);
    let manage = gio::Menu::new();
    manage.append(
        Some(if video.watched {
            "Mark as unwatched"
        } else {
            "Mark as watched"
        }),
        Some("card.watched"),
    );
    match video.offline {
        Offline::No | Offline::Failed => manage.append(Some("Download"), Some("card.download")),
        Offline::Queued => manage.append(Some("Cancel download"), Some("card.remove-download")),
        Offline::Saved | Offline::Smart => {
            manage.append(Some("Remove download"), Some("card.remove-download"))
        }
    }
    if extras.remove_from_history {
        manage.append(Some("Remove from history"), Some("card.remove-history"));
    }
    menu.append_section(None, &manage);
    let share = gio::Menu::new();
    if !extras.no_channel {
        share.append(Some("Open channel"), Some("card.channel"));
    }
    share.append(Some("Copy link"), Some("card.copy-link"));
    share.append(Some("Open in browser"), Some("card.browser"));
    menu.append_section(None, &share);

    let group = gio::SimpleActionGroup::new();
    let up_next: Vec<Video> = list
        .map(|l| {
            l.iter()
                .skip_while(|v| v.id != video.id)
                .skip(1)
                .take(20)
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    let add = |name: &str, f: Box<dyn Fn()>| {
        let action = gio::SimpleAction::new(name, None);
        action.connect_activate(move |_, _| f());
        group.add_action(&action);
    };
    let (c, v, n) = (ctx.clone(), video.clone(), up_next.clone());
    add("play", Box::new(move || c.open_video(v.clone(), n.clone())));
    let (c, v, n) = (ctx.clone(), video.clone(), up_next);
    add(
        "listen",
        Box::new(move || {
            let page = crate::watch::Watch::new(&c, v.clone(), n.clone());
            c.nav.push(&page.page);
            c.split.set_show_content(true);
            page.play(false, true);
        }),
    );
    let (c, v) = (ctx.clone(), video.clone());
    add(
        "watched",
        Box::new(move || c.set_watched(v.id.clone(), !v.watched)),
    );
    let (c, v) = (ctx.clone(), video.clone());
    add("download", Box::new(move || c.download(v.id.clone())));
    let (c, v) = (ctx.clone(), video.clone());
    add(
        "remove-download",
        Box::new(move || c.remove_download(v.id.clone())),
    );
    let (c, v) = (ctx.clone(), video.clone());
    add(
        "remove-history",
        Box::new(move || {
            let c2 = c.clone();
            let id = v.id.clone();
            crate::bg::spawn(async move {
                let core = c2.core.clone();
                match crate::bg::run(move || core.remove_from_history(id)).await {
                    Ok(()) => c2.notify(crate::app::Change::Videos),
                    Err(e) => c2.toast(&e.to_string()),
                }
            });
        }),
    );
    let (c, v) = (ctx.clone(), video.clone());
    add(
        "channel",
        Box::new(move || c.open_channel(&v.channel_id, &v.channel)),
    );
    let (c, v) = (ctx.clone(), video.clone());
    add("copy-link", Box::new(move || c.copy_link(&v.id)));
    let (c, v) = (ctx.clone(), video.clone());
    add(
        "browser",
        Box::new(move || c.open_uri(&yt_lite_core::youtube::watch_url(&v.id))),
    );

    let popover = gtk::PopoverMenu::from_model(Some(&menu));
    popover.insert_action_group("card", Some(&group));
    popover
}

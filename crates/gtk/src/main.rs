//! yt-lite for Linux: GTK 4 + libadwaita over the phones' core API.

mod app;
mod bg;
mod channel;
#[cfg(debug_assertions)]
mod devtools;
mod downloads;
mod feed;
mod format;
mod grid;
mod history;
mod mpris;
mod prefs;
mod search;
mod settings;
mod signin;
mod style;
mod thumbs;
mod watch;
mod widgets;
mod window;

use adw::prelude::*;
use gtk::{gio, glib};

pub const APP_ID: &str = "local.ytlite.YtLite";

fn main() -> glib::ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    gio::resources_register_include!("yt-lite-gtk.gresource").expect("bundled resources");
    glib::set_application_name("yt-lite");
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .resource_base_path("/local/ytlite/YtLite")
        .build();
    app.connect_startup(|app| {
        style::load();
        window::add_app_actions(app);
    });
    app.connect_activate(window::activate);
    app.run()
}

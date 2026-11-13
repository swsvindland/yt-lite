//! Google sign-in: the core's loopback flow. The consent page opens in the
//! default browser; the core listens on 127.0.0.1 for Google's redirect.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;

use crate::app::{Change, Ctx};
use crate::bg;

pub fn sign_in(ctx: &Ctx) {
    let ctx = ctx.clone();
    bg::spawn(async move {
        if !ctx.core.has_google_client() {
            ctx.toast("No Google OAuth client is set up (see Settings)");
            return;
        }
        let core = ctx.core.clone();
        if let Some(problem) = bg::run(move || core.credential_store_problem()).await {
            let dialog = adw::AlertDialog::new(
                Some("Can't keep you signed in"),
                Some(&format!(
                    "The system keyring couldn't save a test entry, so a sign-in would be lost. Is a Secret Service (GNOME Keyring or KWallet) running?\n\n{problem}"
                )),
            );
            dialog.add_response("ok", "OK");
            dialog.present(Some(&ctx.window));
            return;
        }
        let core = ctx.core.clone();
        let pending = match bg::run(move || core.start_sign_in(None)).await {
            Ok(p) => p,
            Err(e) => {
                ctx.toast(&format!("Couldn't start signing in: {e}"));
                return;
            }
        };
        let url = pending.url();
        ctx.open_uri(&url);

        let dialog = adw::AlertDialog::new(
            Some("Continue in your browser"),
            Some("Sign in with Google there. yt-lite continues when Google sends you back."),
        );
        let again = gtk::Button::builder()
            .label("Open the page again")
            .css_classes(["pill"])
            .halign(gtk::Align::Center)
            .build();
        let copy = gtk::Button::builder()
            .label("Copy link")
            .css_classes(["pill", "flat"])
            .halign(gtk::Align::Center)
            .build();
        let extra = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .build();
        extra.append(&gtk::Spinner::builder().spinning(true).build());
        extra.append(&again);
        extra.append(&copy);
        dialog.set_extra_child(Some(&extra));
        let (c, u) = (ctx.clone(), url.clone());
        again.connect_clicked(move |_| c.open_uri(&u));
        let (c, u) = (ctx.clone(), url);
        copy.connect_clicked(move |_| {
            c.window.clipboard().set_text(&u);
            c.toast("Link copied");
        });
        dialog.add_response("cancel", "Cancel");
        dialog.set_close_response("cancel");
        let cancelled = Rc::new(Cell::new(false));
        let (p, flag) = (pending.clone(), cancelled.clone());
        dialog.connect_response(None, move |_, _| {
            flag.set(true);
            p.cancel();
        });
        dialog.present(Some(&ctx.window));

        let core = ctx.core.clone();
        let result = bg::run(move || core.finish_sign_in(pending)).await;
        let done = cancelled.get();
        cancelled.set(true);
        dialog.force_close();
        match result {
            Ok(()) => {
                ctx.toast("Signed in");
                ctx.notify(Change::Account);
                ctx.window.present();
            }
            Err(_) if done => {}
            Err(e) => ctx.toast(&format!("Sign-in failed: {e}")),
        }
    });
}

pub fn sign_out(ctx: &Ctx) {
    let ctx = ctx.clone();
    bg::spawn(async move {
        let core = ctx.core.clone();
        match bg::run(move || core.sign_out()).await {
            Ok(()) => {
                ctx.toast("Signed out");
                ctx.notify(Change::Account);
            }
            Err(e) => ctx.toast(&e.to_string()),
        }
    });
}

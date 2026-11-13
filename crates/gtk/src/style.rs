//! The dark, red-accented look: libadwaita's palette overridden (CSS
//! variables from libadwaita 1.6, named colors before), plus
//! `data/style.css`, which libadwaita loads from the resources.

use gtk::gdk;

/// libadwaita 1.6 and newer.
const PALETTE: &str = "
:root {
  --accent-bg-color: #D9002B;
  --accent-fg-color: #FFFFFF;
  --accent-color: #FF5370;
  --window-bg-color: #0E0E10;
  --window-fg-color: #F2F2F3;
  --view-bg-color: #0E0E10;
  --view-fg-color: #F2F2F3;
  --headerbar-bg-color: #0E0E10;
  --headerbar-fg-color: #F2F2F3;
  --headerbar-backdrop-color: #0E0E10;
  --sidebar-bg-color: #131316;
  --sidebar-fg-color: #F2F2F3;
  --sidebar-backdrop-color: #131316;
  --card-bg-color: #17171A;
  --dialog-bg-color: #17171A;
  --popover-bg-color: #1A1A1E;
}
";

/// libadwaita 1.5.
const PALETTE_NAMED: &str = "
@define-color accent_bg_color #D9002B;
@define-color accent_fg_color #FFFFFF;
@define-color accent_color #FF5370;
@define-color window_bg_color #0E0E10;
@define-color window_fg_color #F2F2F3;
@define-color view_bg_color #0E0E10;
@define-color view_fg_color #F2F2F3;
@define-color headerbar_bg_color #0E0E10;
@define-color headerbar_fg_color #F2F2F3;
@define-color headerbar_backdrop_color #0E0E10;
@define-color sidebar_bg_color #131316;
@define-color sidebar_fg_color #F2F2F3;
@define-color sidebar_backdrop_color #131316;
@define-color card_bg_color #17171A;
@define-color dialog_bg_color #17171A;
@define-color popover_bg_color #1A1A1E;
";

pub fn load() {
    adw::StyleManager::default().set_color_scheme(adw::ColorScheme::ForceDark);
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let provider = gtk::CssProvider::new();
    let variables = adw::major_version() > 1 || adw::minor_version() >= 6;
    provider.load_from_string(if variables { PALETTE } else { PALETTE_NAMED });
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

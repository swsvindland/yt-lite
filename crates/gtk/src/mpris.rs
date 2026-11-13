//! MPRIS media controls: media keys, the GNOME/KDE shell's player widget,
//! `playerctl`. Exported on the session bus with GIO's D-Bus (no extra
//! dependency), on Linux only; elsewhere [`Mpris`] just keeps state.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use gtk::gio;
use gtk::glib::prelude::*;
use gtk::glib::{self, Variant};

pub const BUS_NAME: &str = "org.mpris.MediaPlayer2.yt_lite";
const PATH: &str = "/org/mpris/MediaPlayer2";
const ROOT_IFACE: &str = "org.mpris.MediaPlayer2";
const PLAYER_IFACE: &str = "org.mpris.MediaPlayer2.Player";

const XML: &str = r#"
<node>
  <interface name="org.mpris.MediaPlayer2">
    <method name="Raise"/>
    <method name="Quit"/>
    <property name="CanQuit" type="b" access="read"/>
    <property name="CanRaise" type="b" access="read"/>
    <property name="HasTrackList" type="b" access="read"/>
    <property name="Identity" type="s" access="read"/>
    <property name="DesktopEntry" type="s" access="read"/>
    <property name="SupportedUriSchemes" type="as" access="read"/>
    <property name="SupportedMimeTypes" type="as" access="read"/>
  </interface>
  <interface name="org.mpris.MediaPlayer2.Player">
    <method name="Next"/>
    <method name="Previous"/>
    <method name="Pause"/>
    <method name="PlayPause"/>
    <method name="Stop"/>
    <method name="Play"/>
    <method name="Seek"><arg name="Offset" type="x" direction="in"/></method>
    <method name="SetPosition">
      <arg name="TrackId" type="o" direction="in"/>
      <arg name="Position" type="x" direction="in"/>
    </method>
    <method name="OpenUri"><arg name="Uri" type="s" direction="in"/></method>
    <signal name="Seeked"><arg name="Position" type="x"/></signal>
    <property name="PlaybackStatus" type="s" access="read"/>
    <property name="Rate" type="d" access="readwrite"/>
    <property name="Metadata" type="a{sv}" access="read"/>
    <property name="Volume" type="d" access="readwrite"/>
    <property name="Position" type="x" access="read"/>
    <property name="MinimumRate" type="d" access="read"/>
    <property name="MaximumRate" type="d" access="read"/>
    <property name="CanGoNext" type="b" access="read"/>
    <property name="CanGoPrevious" type="b" access="read"/>
    <property name="CanPlay" type="b" access="read"/>
    <property name="CanPause" type="b" access="read"/>
    <property name="CanSeek" type="b" access="read"/>
    <property name="CanControl" type="b" access="read"/>
  </interface>
</node>
"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Playing,
    Paused,
    Stopped,
}

impl Status {
    fn as_str(self) -> &'static str {
        match self {
            Status::Playing => "Playing",
            Status::Paused => "Paused",
            Status::Stopped => "Stopped",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    PlayPause,
    Play,
    Pause,
    Stop,
    /// Relative, microseconds.
    Seek(i64),
    /// Absolute, microseconds.
    SetPosition(i64),
    SetVolume(f64),
    ToggleMute,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub art_url: String,
    pub url: String,
    pub length_us: Option<i64>,
}

/// The playing page, as MPRIS sees it.
pub trait Player {
    fn command(&self, command: Command);
    fn position_us(&self) -> i64;
    fn volume(&self) -> f64;
}

#[derive(Clone)]
pub struct Mpris(Rc<Inner>);

#[derive(Default)]
struct Inner {
    connection: RefCell<Option<gio::DBusConnection>>,
    track: RefCell<Option<Track>>,
    status: RefCell<Option<Status>>,
    player: RefCell<Option<Weak<dyn Player>>>,
    /// Raise and Quit (the window).
    on_raise: RefCell<Option<Box<dyn Fn()>>>,
    on_quit: RefCell<Option<Box<dyn Fn()>>>,
}

impl Mpris {
    pub fn new() -> Self {
        Self(Rc::default())
    }

    /// Takes the bus name and exports the player (Linux only).
    pub fn start(&self, on_raise: impl Fn() + 'static, on_quit: impl Fn() + 'static) {
        self.0.on_raise.replace(Some(Box::new(on_raise)));
        self.0.on_quit.replace(Some(Box::new(on_quit)));
        #[cfg(target_os = "linux")]
        self.export();
    }

    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    fn export(&self) {
        let weak = Rc::downgrade(&self.0);
        gio::bus_own_name(
            gio::BusType::Session,
            BUS_NAME,
            gio::BusNameOwnerFlags::NONE,
            move |connection, _| {
                let Some(inner) = weak.upgrade() else { return };
                if let Err(e) = register(&inner, &connection) {
                    log::warn!("MPRIS: {e}");
                    return;
                }
                inner.connection.replace(Some(connection));
            },
            |_, name| log::debug!("MPRIS: owns {name}"),
            |_, name| {
                log::info!("MPRIS: couldn't own {name} (another instance, or no session bus)")
            },
        );
    }

    pub fn set_player(&self, player: Weak<dyn Player>) {
        self.0.player.replace(Some(player));
    }

    pub fn set_track(&self, track: Option<Track>) {
        if *self.0.track.borrow() == track {
            return;
        }
        self.0.track.replace(track);
        self.0
            .changed(&["Metadata", "CanPlay", "CanPause", "CanSeek"]);
    }

    /// The position jumped (a seek): MPRIS clients re-read it.
    pub fn seeked(&self, position_us: i64) {
        let Some(connection) = self.0.connection.borrow().clone() else {
            return;
        };
        if let Err(e) = connection.emit_signal(
            None,
            PATH,
            PLAYER_IFACE,
            "Seeked",
            Some(&(position_us,).to_variant()),
        ) {
            log::debug!("MPRIS: {e}");
        }
    }

    pub fn set_status(&self, status: Status) {
        if *self.0.status.borrow() == Some(status) {
            return;
        }
        self.0.status.replace(Some(status));
        self.0.changed(&["PlaybackStatus"]);
    }
}

impl Inner {
    fn player(&self) -> Option<Rc<dyn Player>> {
        self.player.borrow().as_ref().and_then(Weak::upgrade)
    }

    fn command(&self, command: Command) {
        if let Some(player) = self.player() {
            player.command(command);
        }
    }

    fn root_property(&self, name: &str) -> Option<Variant> {
        Some(match name {
            "CanQuit" | "CanRaise" => true.to_variant(),
            "HasTrackList" => false.to_variant(),
            "Identity" => "yt-lite".to_variant(),
            "DesktopEntry" => crate::APP_ID.to_variant(),
            "SupportedUriSchemes" | "SupportedMimeTypes" => Vec::<String>::new().to_variant(),
            _ => return None,
        })
    }

    fn player_property(&self, name: &str) -> Option<Variant> {
        let has_track = self.track.borrow().is_some();
        Some(match name {
            "PlaybackStatus" => self
                .status
                .borrow()
                .unwrap_or(Status::Stopped)
                .as_str()
                .to_variant(),
            "Rate" | "MinimumRate" | "MaximumRate" => 1.0f64.to_variant(),
            "Metadata" => metadata(self.track.borrow().as_ref()),
            "Volume" => self.player().map_or(1.0, |p| p.volume()).to_variant(),
            "Position" => self.player().map_or(0, |p| p.position_us()).to_variant(),
            "CanGoNext" | "CanGoPrevious" => false.to_variant(),
            "CanPlay" | "CanPause" | "CanSeek" => has_track.to_variant(),
            "CanControl" => true.to_variant(),
            _ => return None,
        })
    }

    /// Emits PropertiesChanged for the player interface.
    fn changed(&self, names: &[&str]) {
        let Some(connection) = self.connection.borrow().clone() else {
            return;
        };
        let changed: HashMap<String, Variant> = names
            .iter()
            .filter_map(|n| self.player_property(n).map(|v| (n.to_string(), v)))
            .collect();
        let args = (PLAYER_IFACE, changed, Vec::<String>::new()).to_variant();
        if let Err(e) = connection.emit_signal(
            None,
            PATH,
            "org.freedesktop.DBus.Properties",
            "PropertiesChanged",
            Some(&args),
        ) {
            log::debug!("MPRIS: {e}");
        }
    }
}

fn register(inner: &Rc<Inner>, connection: &gio::DBusConnection) -> Result<(), glib::Error> {
    let node = gio::DBusNodeInfo::for_xml(XML)?;
    for iface in [ROOT_IFACE, PLAYER_IFACE] {
        let info = node.lookup_interface(iface).expect("declared above");
        let (w1, w2, w3) = (
            Rc::downgrade(inner),
            Rc::downgrade(inner),
            Rc::downgrade(inner),
        );
        connection
            .register_object(PATH, &info)
            .method_call(move |_, _, _, iface, method, params, invocation| {
                let Some(inner) = w1.upgrade() else {
                    invocation.return_value(None);
                    return;
                };
                handle_call(&inner, iface.unwrap_or_default(), method, &params);
                invocation.return_value(None);
            })
            .property(move |_, _, _, iface, name| {
                let inner = w2.upgrade();
                let value = inner.and_then(|i| match iface {
                    ROOT_IFACE => i.root_property(name),
                    _ => i.player_property(name),
                });
                // GIO needs a value of the declared type.
                value.unwrap_or_else(|| false.to_variant())
            })
            .set_property(move |_, _, _, _, name, value| {
                let Some(inner) = w3.upgrade() else {
                    return false;
                };
                match name {
                    "Volume" => {
                        if let Some(v) = value.get::<f64>() {
                            inner.command(Command::SetVolume(v));
                        }
                        true
                    }
                    // Only normal speed; accept and ignore.
                    "Rate" => true,
                    _ => false,
                }
            })
            .build()?;
    }
    Ok(())
}

fn handle_call(inner: &Inner, iface: &str, method: &str, params: &Variant) {
    match (iface, method) {
        (ROOT_IFACE, "Raise") => {
            if let Some(f) = inner.on_raise.borrow().as_ref() {
                f();
            }
        }
        (ROOT_IFACE, "Quit") => {
            if let Some(f) = inner.on_quit.borrow().as_ref() {
                f();
            }
        }
        (_, "PlayPause") => inner.command(Command::PlayPause),
        (_, "Play") => inner.command(Command::Play),
        (_, "Pause") => inner.command(Command::Pause),
        (_, "Stop") => inner.command(Command::Stop),
        (_, "Seek") => {
            if let Some((offset,)) = params.get::<(i64,)>() {
                inner.command(Command::Seek(offset));
            }
        }
        (_, "SetPosition") => {
            // (o, x): the track id is ours; only the position matters.
            if params.n_children() == 2
                && let Some(position) = params.child_value(1).get::<i64>()
            {
                inner.command(Command::SetPosition(position));
            }
        }
        _ => {}
    }
}

/// MPRIS track ids are D-Bus object paths: letters, digits and `_` only.
pub fn track_path(video_id: &str) -> String {
    let mut path = String::from("/local/ytlite/track/");
    for b in video_id.bytes() {
        if b.is_ascii_alphanumeric() {
            path.push(b as char);
        } else {
            path.push_str(&format!("_{b:02x}"));
        }
    }
    path
}

fn metadata(track: Option<&Track>) -> Variant {
    let mut map: HashMap<String, Variant> = HashMap::new();
    match track {
        Some(t) => {
            let path = glib::variant::ObjectPath::try_from(track_path(&t.id))
                .expect("track_path makes valid paths");
            map.insert("mpris:trackid".into(), path.to_variant());
            map.insert("xesam:title".into(), t.title.to_variant());
            map.insert("xesam:artist".into(), vec![t.artist.clone()].to_variant());
            map.insert("mpris:artUrl".into(), t.art_url.to_variant());
            map.insert("xesam:url".into(), t.url.to_variant());
            if let Some(us) = t.length_us {
                map.insert("mpris:length".into(), us.to_variant());
            }
        }
        None => {
            let none =
                glib::variant::ObjectPath::try_from("/org/mpris/MediaPlayer2/TrackList/NoTrack")
                    .expect("a valid path");
            map.insert("mpris:trackid".into(), none.to_variant());
        }
    }
    map.to_variant()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_ids_are_object_paths() {
        let path = track_path("a-B_9xyz012");
        assert_eq!(path, "/local/ytlite/track/a_2dB_5f9xyz012");
        assert!(glib::variant::ObjectPath::try_from(path).is_ok());
    }

    #[test]
    fn introspection_parses_and_metadata_has_the_right_types() {
        let node = gio::DBusNodeInfo::for_xml(XML).unwrap();
        assert!(node.lookup_interface(PLAYER_IFACE).is_some());
        let m = metadata(Some(&Track {
            id: "abc".into(),
            title: "T".into(),
            artist: "A".into(),
            art_url: "https://i.ytimg.com/vi/abc/mqdefault.jpg".into(),
            url: "https://www.youtube.com/watch?v=abc".into(),
            length_us: Some(5_000_000),
        }));
        assert_eq!(m.type_().as_str(), "a{sv}");
        let dict = glib::VariantDict::new(Some(&m));
        assert_eq!(
            dict.lookup_value("mpris:length", None)
                .and_then(|v| v.get::<i64>()),
            Some(5_000_000)
        );
        assert_eq!(
            dict.lookup_value("mpris:trackid", None)
                .map(|v| v.type_().as_str().to_string()),
            Some("o".to_string())
        );
        let empty = metadata(None);
        assert_eq!(empty.n_children(), 1);
    }
}

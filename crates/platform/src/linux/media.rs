//! Media playback control on Linux via MPRIS2 over D-Bus (`zbus`).
use crate::image::{self, Pixels};
use crate::Post;
use std::collections::HashMap;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use zbus::blocking::Connection;
use zbus::zvariant::{OwnedValue, Value};

#[derive(Clone, Debug)]
pub struct Track {
    pub app: String,
    pub title: String,
    pub artist: String,
    pub cover: Option<Arc<Pixels>>,
    pub playing: bool,
    pub position: f64,
    pub duration: f64,
    pub at: Instant,
    pub can_next: bool,
    pub can_prev: bool,
    pub can_seek: bool,
    pub source: Option<usize>,
    pub sources: usize,
}

impl Track {
    pub fn now(&self) -> f64 {
        if self.playing {
            (self.position + self.at.elapsed().as_secs_f64()).min(if self.duration > 0.0 { self.duration } else { f64::MAX })
        } else {
            self.position
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmd {
    Sessions,
    Changed,
    Song,
    Toggle,
    Next,
    Prev,
    Seek(f64),
    Source(usize),
    Players,
    Preview(u64, Button),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Previous,
    Play,
    Pause,
    Next,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Player {
    pub key: u64,
    pub app: String,
    pub playing: bool,
    pub can_play_pause: bool,
    pub can_prev: bool,
    pub can_next: bool,
}

fn hash_name(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

struct MprisEntry {
    bus_name: String,
    track: Track,
    player: Player,
}

fn get_prop<T: TryFrom<OwnedValue>>(conn: &Connection, bus: &str, iface: &str, prop: &str) -> Option<T> {
    let reply = conn.call_method(Some(bus), "/org/mpris/MediaPlayer2", Some("org.freedesktop.DBus.Properties"), "Get", &(iface, prop)).ok()?;
    let val: OwnedValue = reply.body().deserialize().ok()?;
    T::try_from(val).ok()
}

fn str_from_val(v: &Value<'_>) -> Option<String> {
    match v {
        Value::Str(s) => Some(s.to_string()),
        _ => None,
    }
}

fn query_mpris(conn: &Connection, bus: &str, source: Option<usize>, sources: usize, art_cache: &mut HashMap<String, Arc<Pixels>>) -> Option<MprisEntry> {
    let status: String = get_prop(conn, bus, "org.mpris.MediaPlayer2.Player", "PlaybackStatus").unwrap_or_default();
    let playing = status == "Playing";
    let meta: HashMap<String, OwnedValue> = get_prop(conn, bus, "org.mpris.MediaPlayer2.Player", "Metadata").unwrap_or_default();
    let title = meta.get("xesam:title").and_then(|v| str_from_val(v)).unwrap_or_default();
    let artist = meta
        .get("xesam:artist")
        .and_then(|v| match &**v {
            Value::Array(arr) => Some(arr.iter().filter_map(str_from_val).collect::<Vec<_>>().join(", ")),
            Value::Str(s) => Some(s.to_string()),
            _ => None,
        })
        .unwrap_or_default();
    if title.is_empty() && artist.is_empty() && !playing {
        return None;
    }
    let duration_us = meta
        .get("mpris:length")
        .and_then(|v| match &**v {
            Value::I64(n) => Some(*n as f64),
            Value::U64(n) => Some(*n as f64),
            _ => None,
        })
        .unwrap_or(0.0);
    let pos_us: i64 = get_prop(conn, bus, "org.mpris.MediaPlayer2.Player", "Position").unwrap_or(0);
    let art_url = meta.get("mpris:artUrl").and_then(|v| str_from_val(v)).unwrap_or_default();
    let cover = if let Some(path) = art_url.strip_prefix("file://") {
        if let Some(c) = art_cache.get(path) {
            Some(c.clone())
        } else if let Ok(px) = image::load(path, 256) {
            let arc = Arc::new(px);
            art_cache.insert(path.to_string(), arc.clone());
            Some(arc)
        } else {
            None
        }
    } else {
        None
    };

    let can_next: bool = get_prop(conn, bus, "org.mpris.MediaPlayer2.Player", "CanGoNext").unwrap_or(true);
    let can_prev: bool = get_prop(conn, bus, "org.mpris.MediaPlayer2.Player", "CanGoPrevious").unwrap_or(true);
    let can_seek: bool = get_prop(conn, bus, "org.mpris.MediaPlayer2.Player", "CanSeek").unwrap_or(false);
    let can_play_pause: bool = get_prop(conn, bus, "org.mpris.MediaPlayer2.Player", "CanPlay").unwrap_or(true);

    let identity: String = get_prop(conn, bus, "org.mpris.MediaPlayer2", "Identity").unwrap_or_else(|| bus.trim_start_matches("org.mpris.MediaPlayer2.").split('.').next().unwrap_or(bus).to_string());

    let key = hash_name(bus);
    let track = Track {
        app: identity.clone(),
        title,
        artist,
        cover,
        playing,
        position: (pos_us as f64 / 1_000_000.0).max(0.0),
        duration: (duration_us / 1_000_000.0).max(0.0),
        at: Instant::now(),
        can_next,
        can_prev,
        can_seek,
        source,
        sources,
    };
    let player = Player { key, app: identity, playing, can_play_pause, can_prev, can_next };
    Some(MprisEntry { bus_name: bus.to_string(), track, player })
}

pub fn quiet(_players: &[String]) {}

fn call_player(conn: &Connection, bus: &str, method: &str) {
    let _ = conn.call_method(Some(bus), "/org/mpris/MediaPlayer2", Some("org.mpris.MediaPlayer2.Player"), method, &());
}

pub fn start(post: Post<Option<Track>>, post_players: Post<Vec<Player>>) -> Sender<Cmd> {
    let (tx, rx) = channel::<Cmd>();
    crate::util::thread("media", move || {
        let Ok(conn) = Connection::session() else {
            post(None);
            post_players(Vec::new());
            return;
        };
        let mut art_cache = HashMap::new();
        let mut chosen_bus: Option<String> = None;
        let mut last_sig: Option<(String, String, bool)> = None;
        let mut last_players: Vec<Player> = Vec::new();

        loop {
            let names: Vec<String> = conn
                .call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "ListNames", &())
                .ok()
                .and_then(|r| r.body().deserialize::<Vec<String>>().ok())
                .unwrap_or_default()
                .into_iter()
                .filter(|n| n.starts_with("org.mpris.MediaPlayer2."))
                .collect();

            let count = names.len();
            let entries: Vec<MprisEntry> = names.iter().enumerate().filter_map(|(i, n)| query_mpris(&conn, n, Some(i), count, &mut art_cache)).collect();
            let players: Vec<Player> = entries.iter().map(|e| e.player.clone()).collect();
            if players != last_players {
                last_players = players.clone();
                post_players(players);
            }

            let cur_idx =
                chosen_bus.as_ref().and_then(|b| entries.iter().position(|e| &e.bus_name == b)).or_else(|| entries.iter().position(|e| e.track.playing)).or_else(|| (!entries.is_empty()).then_some(0));

            let current = cur_idx.map(|i| &entries[i]);
            if let Some(e) = current {
                chosen_bus = Some(e.bus_name.clone());
                let sig = (e.bus_name.clone(), e.track.title.clone(), e.track.playing);
                if last_sig.as_ref() != Some(&sig) {
                    last_sig = Some(sig);
                    post(Some(e.track.clone()));
                }
            } else if last_sig.take().is_some() {
                chosen_bus = None;
                post(None);
            }

            let wait = if current.is_some_and(|e| e.track.playing) { Duration::from_secs(1) } else { Duration::from_secs(2) };
            match rx.recv_timeout(wait) {
                Ok(cmd) => match cmd {
                    Cmd::Toggle => {
                        if let Some(b) = chosen_bus.as_deref() {
                            call_player(&conn, b, "PlayPause");
                            last_sig = None;
                        }
                    }
                    Cmd::Next => {
                        if let Some(b) = chosen_bus.as_deref() {
                            call_player(&conn, b, "Next");
                            last_sig = None;
                        }
                    }
                    Cmd::Prev => {
                        if let Some(b) = chosen_bus.as_deref() {
                            call_player(&conn, b, "Previous");
                            last_sig = None;
                        }
                    }
                    Cmd::Seek(secs) => {
                        if let Some(b) = chosen_bus.as_deref() {
                            if let Some(e) = entries.iter().find(|e| e.bus_name == b) {
                                let delta = ((secs - e.track.now()) * 1_000_000.0) as i64;
                                let _ = conn.call_method(Some(b), "/org/mpris/MediaPlayer2", Some("org.mpris.MediaPlayer2.Player"), "Seek", &(delta,));
                                last_sig = None;
                            }
                        }
                    }
                    Cmd::Source(idx) => {
                        if let Some(e) = entries.get(idx) {
                            chosen_bus = Some(e.bus_name.clone());
                            last_sig = None;
                        }
                    }
                    Cmd::Preview(key, btn) => {
                        if let Some(e) = entries.iter().find(|e| e.player.key == key) {
                            let m = match btn {
                                Button::Previous => "Previous",
                                Button::Play => "Play",
                                Button::Pause => "Pause",
                                Button::Next => "Next",
                            };
                            call_player(&conn, &e.bus_name, m);
                            last_sig = None;
                        }
                    }
                    Cmd::Sessions | Cmd::Changed | Cmd::Song | Cmd::Players => last_sig = None,
                },
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
    });
    tx
}

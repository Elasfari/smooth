//! Freedesktop D-Bus notifications listener (`org.freedesktop.Notifications`).
//! shortcut: yields gracefully when another notification daemon (GNOME/Dunst/SwayNC) already owns the bus name.
use crate::Post;
use smooth_core::toast::{Click, Face};
use std::collections::HashMap;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use zbus::blocking::connection::Builder;
use zbus::interface;
use zbus::zvariant::OwnedValue;

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub id: u32,
    pub app: String,
    pub aumid: String,
    pub title: String,
    pub body: String,
    pub at: i64,
    pub face: Option<Face>,
    pub click: Option<Click>,
    pub source: Option<String>,
    pub tray: Option<crate::tray::Icon>,
    pub asks: bool,
}

impl Note {
    pub fn whole_sender(&self) -> String {
        self.source.as_ref().map_or_else(|| self.app.clone(), |s| format!("{} · {s}", self.app))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Denied,
    All(Vec<Note>, Vec<u32>),
}

#[derive(Clone, Copy, Debug)]
pub enum Cmd {
    Look,
    Remove(u32),
    Clear,
    Stop,
}

pub fn clicked(_aumid: &str, _click: &Click) -> bool {
    false
}

struct Server {
    notes: Arc<Mutex<Vec<Note>>>,
    next_id: Arc<Mutex<u32>>,
    post: Post<Event>,
}

#[interface(name = "org.freedesktop.Notifications")]
impl Server {
    fn get_capabilities(&self) -> Vec<String> {
        vec!["body".into(), "persistence".into()]
    }

    #[allow(clippy::too_many_arguments)]
    fn notify(&self, app_name: String, replaces_id: u32, _app_icon: String, summary: String, body: String, _actions: Vec<String>, _hints: HashMap<String, OwnedValue>, _expire_timeout: i32) -> u32 {
        let id = if replaces_id != 0 {
            replaces_id
        } else {
            let mut n = self.next_id.lock().unwrap();
            *n = n.saturating_add(1).max(1);
            *n
        };
        let note = Note { id, app: app_name.clone(), aumid: app_name, title: summary, body, at: crate::util::now(), face: None, click: None, source: None, tray: None, asks: false };
        let snapshot = {
            let mut list = self.notes.lock().unwrap();
            list.retain(|x| x.id != id);
            list.insert(0, note);
            if list.len() > 100 {
                list.truncate(100);
            }
            list.clone()
        };
        (self.post)(Event::All(snapshot, vec![id]));
        id
    }

    fn close_notification(&self, id: u32) {
        let snapshot = {
            let mut list = self.notes.lock().unwrap();
            list.retain(|x| x.id != id);
            list.clone()
        };
        (self.post)(Event::All(snapshot, Vec::new()));
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        ("Smooth".into(), "Smooth".into(), env!("CARGO_PKG_VERSION").into(), "1.2".into())
    }
}

pub fn start(post: Post<Event>) -> Sender<Cmd> {
    let (tx, rx) = channel::<Cmd>();
    crate::util::thread("notify", move || {
        let notes = Arc::new(Mutex::new(Vec::<Note>::new()));
        let next_id = Arc::new(Mutex::new(1u32));
        let srv = Server { notes: notes.clone(), next_id, post: post.clone() };
        let conn = Builder::session().and_then(|b| b.name("org.freedesktop.Notifications")).and_then(|b| b.serve_at("/org/freedesktop/Notifications", srv)).and_then(|b| b.build());
        let Ok(_conn) = conn else {
            post(Event::All(Vec::new(), Vec::new()));
            for _ in rx {}
            return;
        };
        post(Event::All(Vec::new(), Vec::new()));
        for cmd in rx {
            let mut list = notes.lock().unwrap();
            match cmd {
                Cmd::Look => {}
                Cmd::Remove(id) => list.retain(|x| x.id != id),
                Cmd::Clear => list.clear(),
                Cmd::Stop => break,
            }
            let snap = list.clone();
            drop(list);
            post(Event::All(snap, Vec::new()));
        }
    });
    tx
}

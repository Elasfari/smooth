//! System tray support on Linux via D-Bus StatusNotifierWatcher (`org.kde.StatusNotifierWatcher`).
//! shortcut: stays idle without failing when another panel already owns StatusNotifierWatcher.
use crate::image::Pixels;
use crate::{IntRect, Post};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use zbus::blocking::connection::Builder;
use zbus::blocking::Connection;
use zbus::interface;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Icon {
    pub hwnd: isize,
    pub uid: u32,
    pub pin_key: String,
    pub tip: String,
    pub image: Option<Arc<Pixels>>,
    pub hidden: bool,
    service: String,
    object_path: String,
}

impl Icon {
    pub fn available(&self) -> bool {
        !self.hidden && !self.of_windows() && self.image.is_some()
    }
    pub fn of_windows(&self) -> bool {
        false
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Icons(Vec<Icon>),
    Badges(Badges),
    Progress(HashMap<isize, Progress>),
    Balloon { hwnd: isize, title: String, body: String, icon: Option<Icon> },
}

pub type Badges = HashMap<isize, Arc<Pixels>>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Progress {
    pub percent: u8,
    pub pace: Pace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    Going,
    Paused,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    Left,
    Double,
    Right,
    Middle,
}

pub fn return_tasks() {}
pub fn ask_again() {}
pub fn balloon_clicked(_i: &Icon) -> bool {
    false
}

#[derive(Default)]
pub struct Hover;

impl Hover {
    pub fn to(&mut self, _i: &Icon, _x: i32, _y: i32, _place: IntRect) {}
    pub fn rest(&mut self) {}
    pub fn end(&mut self) {}
}

pub fn window_pid(w: isize) -> u32 {
    crate::wins::pid(w)
}

static ITEMS: OnceLock<Mutex<Vec<Icon>>> = OnceLock::new();

struct Watcher {
    post: Post<Event>,
}

fn hash_service(s: &str) -> isize {
    s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |acc, b| (acc ^ b as u64).wrapping_mul(0x100_0000_01b3)) as isize
}

#[interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    fn register_status_notifier_item(&self, service: String) {
        let (bus, path) = if service.starts_with('/') { (String::new(), service.clone()) } else { (service.clone(), "/StatusNotifierItem".to_string()) };
        let tip = if !bus.is_empty() {
            Connection::session()
                .ok()
                .and_then(|c| c.call_method(Some(bus.as_str()), path.as_str(), Some("org.freedesktop.DBus.Properties"), "Get", &("org.kde.StatusNotifierItem", "Title")).ok())
                .and_then(|r| r.body().deserialize::<zbus::zvariant::OwnedValue>().ok())
                .and_then(|v| match &*v {
                    zbus::zvariant::Value::Str(s) => Some(s.to_string()),
                    _ => None,
                })
                .unwrap_or_else(|| bus.clone())
        } else {
            service.clone()
        };
        let icon = Icon {
            hwnd: hash_service(&service),
            uid: 1,
            pin_key: format!("sni:{service}"),
            tip: tip.clone(),
            image: crate::apps::icon(&tip, 32, false).map(Arc::new),
            hidden: false,
            service: bus,
            object_path: path,
        };
        let snap = {
            let cell = ITEMS.get_or_init(|| Mutex::new(Vec::new()));
            let mut list = cell.lock().unwrap();
            if !list.iter().any(|x| x.pin_key == icon.pin_key) {
                list.push(icon);
            }
            list.clone()
        };
        (self.post)(Event::Icons(snap));
    }

    fn register_status_notifier_host(&self, _service: String) {}

    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        ITEMS.get().and_then(|c| c.lock().ok()).map(|g| g.iter().map(|i| i.service.clone()).collect()).unwrap_or_default()
    }

    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }
}

pub fn start(post: Post<Event>) {
    crate::util::thread("tray", move || {
        let watcher = Watcher { post: post.clone() };
        let conn = Builder::session().and_then(|b| b.name("org.kde.StatusNotifierWatcher")).and_then(|b| b.serve_at("/StatusNotifierWatcher", watcher)).and_then(|b| b.build());
        if let Ok(_c) = conn {
            loop {
                std::thread::sleep(Duration::from_secs(60));
            }
        }
    });
}

pub fn stop() {}

pub fn click(i: &Icon, c: Click, x: i32, y: i32, _place: IntRect) {
    if i.service.is_empty() {
        return;
    }
    let method = match c {
        Click::Left | Click::Double => "Activate",
        Click::Right => "ContextMenu",
        Click::Middle => "SecondaryActivate",
    };
    let svc = i.service.clone();
    let path = i.object_path.clone();
    crate::util::thread("tray-click", move || {
        if let Ok(conn) = Connection::session() {
            let _ = conn.call_method(Some(svc.as_str()), path.as_str(), Some("org.kde.StatusNotifierItem"), method, &(x, y));
        }
    });
}

pub fn owner_pid(_i: &Icon) -> u32 {
    0
}

pub fn double_click_time() -> Duration {
    Duration::from_millis(400)
}

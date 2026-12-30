//! Keyboard layout reporting and switching on Linux (`setxkbmap` / `localectl`).
use crate::Post;
use smooth_core::keyboard::{label, next, Layout};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Sender};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Now {
    pub window: isize,
    pub layouts: Vec<Layout>,
    pub id: isize,
    pub sign: Option<&'static str>,
    pub refused: bool,
}

impl Now {
    pub fn layout(&self) -> Option<&Layout> {
        self.layouts.iter().find(|l| l.id == self.id)
    }
}

fn query_layouts() -> Vec<Layout> {
    let mut codes = Vec::<String>::new();
    if let Ok(out) = Command::new("setxkbmap").arg("-query").stdin(Stdio::null()).stderr(Stdio::null()).output() {
        if out.status.success() {
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                if let Some(rest) = line.strip_prefix("layout:") {
                    codes.extend(rest.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string));
                }
            }
        }
    }
    if codes.is_empty() {
        let lang = std::env::var("LANG").unwrap_or_else(|_| "en".into());
        let code = lang.split('.').next().unwrap_or("en").split('_').next().unwrap_or("en");
        codes.push(code.to_lowercase());
    }
    let mut out: Vec<Layout> = codes
        .into_iter()
        .enumerate()
        .map(|(i, code)| {
            let lang = code.split(['-', '_']).next().unwrap_or("en").to_lowercase();
            Layout { id: (i + 1) as isize, language: lang.clone(), region: code.to_uppercase(), name: code, short: lang.to_uppercase() }
        })
        .collect();
    label(&mut out);
    out
}

pub fn ids() -> Vec<isize> {
    query_layouts().into_iter().map(|l| l.id).collect()
}

pub enum Ask {
    Look(isize),
    Choose(isize, isize),
    Next(isize, i32),
}

pub fn start(post: Post<Now>) -> Sender<Ask> {
    let (tx, rx) = channel::<Ask>();
    crate::util::thread("keyboard", move || {
        let mut layouts = query_layouts();
        let mut cur_id = layouts.first().map_or(1, |l| l.id);
        for ask in rx {
            let (win, next_id) = match ask {
                Ask::Look(h) => (h, None),
                Ask::Choose(h, id) => (h, Some(id)),
                Ask::Next(h, by) => {
                    let list: Vec<isize> = layouts.iter().map(|l| l.id).collect();
                    (h, next(&list, cur_id, by))
                }
            };
            if let Some(id) = next_id {
                if let Some(target) = layouts.iter().find(|l| l.id == id) {
                    let _ = Command::new("setxkbmap").arg(&target.name).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
                    cur_id = id;
                }
            } else {
                let fresh = query_layouts();
                if !fresh.is_empty() {
                    layouts = fresh;
                }
            }
            post(Now { window: win, layouts: layouts.clone(), id: cur_id, sign: None, refused: false });
        }
    });
    tx
}

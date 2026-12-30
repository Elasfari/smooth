//! App badge numbers on Linux.
use crate::notify::Cmd;
use crate::Post;
use std::collections::HashMap;
use std::sync::mpsc::{channel, Sender};

pub type Numbers = HashMap<String, String>;

pub fn start(post: Post<Numbers>) -> Sender<Cmd> {
    let (tx, rx) = channel();
    crate::util::thread("badges", move || {
        post(Numbers::new());
        for cmd in rx {
            if matches!(cmd, Cmd::Stop) {
                break;
            }
        }
    });
    tx
}

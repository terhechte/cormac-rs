//! Typed input and output shared by the private desktop and network browser adapters.
use serde::Deserialize;

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum Action {
    Navigate {
        url: String,
    },
    Resize {
        width: u16,
        height: u16,
        #[serde(default)]
        scale: u8,
    },
    Visible {
        visible: bool,
    },
    Back,
    Forward,
    Reload,
    Pointer {
        event: Pointer,
        x: u16,
        y: u16,
        button: Button,
        buttons: u8,
        clicks: u8,
        modifiers: u8,
        dx: i16,
        dy: i16,
    },
    Key {
        down: bool,
        code: String,
        key: String,
        vk: u16,
        modifiers: u8,
        repeat: bool,
    },
    Paste {
        text: String,
    },
}
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pointer {
    Down,
    Up,
    Move,
    Wheel,
}
#[derive(Clone, Debug, Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Button {
    Left,
    Middle,
    Right,
    None,
}

pub fn valid_profile(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && name != "auto"
        && name
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'-' | b'_'))
}

#[derive(Clone, Debug)]
pub enum Output {
    Frame(Vec<u8>),
    Page {
        url: String,
        title: String,
        back: bool,
        forward: bool,
    },
    Error(String),
}

pub trait Channel: Send + Sync {
    fn send(&self, event: Action);
    fn poll(&mut self) -> Option<Output>;
}

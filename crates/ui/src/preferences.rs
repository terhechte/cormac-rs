//! Workspace preferences are host edits. Recorder state, filters and settings
//! navigation stay local to each viewer.
use super::*;
use cormac_core::{Cursor, Settings, ThemeFile};
use hyperui::terminal::CursorStyle;

pub const SECTIONS: [&str; 5] = ["General", "Appearance", "Terminal", "Shortcuts", "Agents"];
pub const PRESETS: [(&str, &str); 4] = [
    ("Cormac", include_str!("../themes/default.json")),
    ("Codex Dark", include_str!("../themes/Codex Dark.json")),
    (
        "Graphite Focus",
        include_str!("../themes/Graphite Focus.json"),
    ),
    (
        "High Contrast",
        include_str!("../themes/High Contrast.json"),
    ),
];
pub fn preset(i: usize) -> &'static ThemeFile {
    static THEMES: std::sync::LazyLock<[ThemeFile; 4]> = std::sync::LazyLock::new(|| {
        PRESETS.map(|(name, json)| {
            let mut theme: ThemeFile = serde_json::from_str(json).expect("bundled Cormac theme");
            theme.name = name.into();
            theme
        })
    });
    &THEMES[i]
}

pub const COLORS: [(&str, &str); 7] = [
    ("Accent", "color.sidebarControlActive"),
    ("Workspace", "color.appBackground"),
    ("Panel", "color.cardBackground"),
    ("Primary text", "color.fileListText"),
    ("Terminal background", "color.terminalBackground"),
    ("Terminal text", "color.terminalForeground"),
    ("Cursor", "color.terminalCursor"),
];

#[derive(Default)]
pub struct State {
    #[cfg(target_os = "macos")]
    pub present: bool,
    #[cfg(target_os = "macos")]
    pub embedded: bool,
    pub section: usize,
    pub recording: Option<&'static str>,
    pub color: Option<usize>,
    pub confirm_reset: bool,
}
#[derive(Clone, Copy, Debug)]
pub enum Control {
    Section(usize),
    Vim,
    Confirm,
    Width(i16),
    Height(i16),
    Font(i16),
    CursorShape,
    SetCursor(Cursor),
    Blink,
    Preset(usize),
    EditColor(usize),
    Record(&'static str),
    Reset(&'static str),
    ResetAll,
    #[cfg(not(target_arch = "wasm32"))]
    Import,
    #[cfg(not(target_arch = "wasm32"))]
    Export,
}
use Control::*;

pub(super) fn customizable(name: &str) -> bool {
    !matches!(
        name,
        "Quit Cormac" | "Remote Devices" | "Open Web Client" | "Copy Web Link" | "Stop Web Access"
    )
}

pub fn display(key: &str) -> String {
    if cfg!(any(windows, target_os = "linux")) {
        key.replace('⌃', "Ctrl+")
            .replace('⇧', "Shift+")
            .replace('⌥', "Alt+")
            .replace('⌘', "Super+")
    } else {
        key.to_string()
    }
}

pub fn binding<'a>(v: &'a View, name: &str, default: &'a str) -> &'a str {
    if !customizable(name) {
        return default;
    }
    v.state
        .workspace
        .settings
        .preferences
        .bindings
        .get(name)
        .map_or(default, String::as_str)
}

pub fn chord(k: KeyCode, cmd: bool, ctrl: bool, shift: bool, alt: bool) -> Option<String> {
    use KeyCode::*;
    let mut out = String::new();
    if ctrl {
        out.push('⌃')
    }
    if shift && k != Slash {
        out.push('⇧')
    }
    if alt {
        out.push('⌥')
    }
    if cmd {
        out.push('⌘')
    }
    let name = match k {
        ArrowLeft => "←",
        ArrowRight => "→",
        ArrowUp => "↑",
        ArrowDown => "↓",
        Slash if shift => "?",
        Slash => "/",
        Comma => ",",
        Period => ".",
        Semicolon => ";",
        BracketLeft => "[",
        BracketRight => "]",
        Backquote => "`",
        Minus => "-",
        Equal => "=",
        Space => "Space",
        KeyCode::Tab => "Tab",
        Enter => "Return",
        Backslash => "\\",
        Quote => "'",
        _ => {
            let name = format!("{k:?}");
            let key = name
                .strip_prefix("Key")
                .or_else(|| name.strip_prefix("Digit"))?;
            out.push_str(key);
            return Some(out);
        }
    };
    out.push_str(name);
    Some(out)
}

fn conflict(v: &View, action: &str, value: &str) -> Option<&'static str> {
    if cfg!(target_os = "macos") && matches!(value, "⌃⌘F" | "⌥⌘H") {
        return Some("a macOS window shortcut");
    }
    if matches!(
        value,
        "⌘Q" | "⌘C"
            | "⌘V"
            | "⌘X"
            | "⌘Z"
            | "⌘A"
            | "⌘L"
            | "⌘H"
            | "⌘M"
            | "⌘Tab"
            | "⌘Space"
            | "⌃;"
            | "⇧⌘L"
            | "⇧⌘F"
            | "⇧⌘="
            | "⌘/"
            | "⇧⌘R"
            | "⌘↑"
            | "⌘↓"
            | "⇧⌘V"
            | "⇧⌘Z"
            | "⌘←"
            | "⌘→"
    ) || value
        .strip_prefix('⌘')
        .is_some_and(|s| s.parse::<u8>().is_ok())
    {
        return Some("a system, editing or navigation shortcut");
    }
    menus::catalog(v)
        .into_iter()
        .find(|(name, default, _)| {
            *name != action && (binding(v, name, default) == value || *default == value)
        })
        .map(|r| r.0)
}

pub fn rows(v: &View) -> menus::Menu {
    let mut rows = Vec::new();
    let mut add = |name: &str, hint: &str, control| {
        rows.push((
            name.to_owned(),
            hint.to_owned(),
            Action::Preference(control),
        ))
    };
    let s = &v.state.workspace.settings;
    let p = &s.preferences;
    let enabled = |value| if value { "On" } else { "Off" };
    match v.preferences.section {
        0 => {
            add(
                "New terminal width",
                &format!("{} px", p.card_width),
                Width(40),
            );
            add(
                "Quick Terminal height",
                &format!("{}%", p.quick_height),
                Height(5),
            );
            add("Confirm before closing", enabled(!p.skip_confirm), Confirm);
            add("Vim keys on non-terminal cards", enabled(p.vim), Vim);
            rows.push((
                "Recent folders".into(),
                display(binding(
                    v,
                    "Open recent folder",
                    if cfg!(any(windows, target_os = "linux")) {
                        "⌃⇧R"
                    } else {
                        "⌘R"
                    },
                )),
                Action::Show(Overlay::Recent),
            ));
            #[cfg(not(target_arch = "wasm32"))]
            rows.push((
                "Remote Devices".into(),
                "iroh".into(),
                Action::Show(Overlay::RemoteDevices),
            ));
        }
        1 => {
            for (i, name) in ["Dark", "Light"]
                .into_iter()
                .chain(PRESETS.iter().map(|p| p.0))
                .enumerate()
            {
                let current = p
                    .theme
                    .as_ref()
                    .map_or(i == usize::from(s.light), |theme| theme.name == name);
                add(name, if current { "Selected" } else { "" }, Preset(i));
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                add("Import theme…", "JSON", Import);
                add("Export current theme…", "JSON", Export);
            }
            let theme = editable_theme(s);
            for (i, (label, key)) in COLORS.iter().enumerate() {
                add(
                    label,
                    theme.colors.get(*key).map_or("Inherit", String::as_str),
                    EditColor(i),
                );
            }
        }
        2 => {
            add("Font size", &format!("{} pt", s.font), Font(1));
            add("Cursor shape", &format!("{:?}", p.cursor), CursorShape);
            add("Blink cursor", enabled(p.blink), Blink);
        }
        3 => {
            add(
                if v.preferences.confirm_reset {
                    "Confirm reset of all shortcuts"
                } else {
                    "Restore default shortcuts"
                },
                &format!("{} changed", p.bindings.len()),
                ResetAll,
            );
            for (name, default, _) in menus::catalog(v) {
                if customizable(name) {
                    let hint = binding(v, name, default);
                    add(
                        name,
                        &if hint.is_empty() {
                            "Record".into()
                        } else {
                            display(hint)
                        },
                        Record(name),
                    );
                }
            }
        }
        _ => {
            if let Some(key) = s.active_profile() {
                rows.push((
                    "Active agent".into(),
                    s.profile_name(key).into(),
                    Action::Show(Overlay::Agents(agents::Screen::Active)),
                ));
            }
            rows.push((
                "Add Custom Agent…".into(),
                "".into(),
                Action::Show(Overlay::Profile),
            ));
            rows.push((
                "Add Agent from Registry…".into(),
                "Install".into(),
                Action::Manage(agents::Task::Browse),
            ));
            for cmd in &s.profiles {
                rows.push((
                    s.profile_name(cmd).into(),
                    "Configure".into(),
                    Action::Show(Overlay::Agents(agents::Screen::Profile(cmd.clone()))),
                ));
            }
        }
    }
    rows
}

fn adjust(value: u16, delta: i16, default: u16, min: u16, max: u16) -> u16 {
    if delta == 0 {
        default
    } else {
        value.saturating_add_signed(delta).clamp(min, max)
    }
}
pub fn activate(v: &mut View, port: &mut Port, control: Control) {
    v.toast.clear();
    v.dirty = true;
    let confirm = std::mem::take(&mut v.preferences.confirm_reset);
    v.preferences.recording = None;
    v.preferences.color = None;
    let mut s = v.state.workspace.settings.clone();
    let p = &mut s.preferences;
    match control {
        Section(index) => {
            v.choice = 0;
            v.skip = 0;
            v.preferences.section = index;
            return;
        }
        Width(n) => p.card_width = adjust(p.card_width, n, 640, 320, 2560),
        Height(n) => p.quick_height = adjust(p.quick_height, n, 32, 15, 70),
        Font(n) => s.font = adjust(s.font, n, 15, 10, 32),
        Vim => p.vim = !p.vim,
        Confirm => p.skip_confirm = !p.skip_confirm,
        Blink => p.blink = !p.blink,
        SetCursor(cursor) => p.cursor = cursor,
        CursorShape => {
            p.cursor = match p.cursor {
                Cursor::Block => Cursor::Bar,
                Cursor::Bar => Cursor::Underline,
                Cursor::Underline => Cursor::Block,
            }
        }
        Record(name) => {
            v.preferences.recording = Some(name);
            return;
        }
        Reset(name) => {
            p.bindings.remove(name);
        }
        ResetAll if !confirm => {
            v.preferences.confirm_reset = true;
            return;
        }
        ResetAll => p.bindings.clear(),
        Preset(i) => {
            s.light = i == 1;
            p.theme = i.checked_sub(2).map(|i| preset(i).clone());
        }
        EditColor(i) => {
            v.input = editable_theme(&s)
                .colors
                .get(COLORS[i].1)
                .cloned()
                .unwrap_or_default();
            v.preferences.color = Some(i);
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        Import => {
            let Some(path) = rfd::FileDialog::new()
                .add_filter("Cormac theme", &["json"])
                .pick_file()
            else {
                return;
            };
            let theme = path
                .metadata()
                .ok()
                .filter(|m| m.is_file() && m.len() <= 512 * 1024)
                .and_then(|_| std::fs::read(path).ok())
                .and_then(|data| serde_json::from_slice::<ThemeFile>(&data).ok())
                .filter(ThemeFile::valid);
            let Some(theme) = theme else {
                v.error("Choose a Cormac v1 theme with hex colors, up to 512 KiB.".into());
                return;
            };
            s.light = light(&theme);
            p.theme = Some(theme);
        }
        #[cfg(not(target_arch = "wasm32"))]
        Export => {
            if let Some(path) = rfd::FileDialog::new()
                .set_file_name("Cormac.json")
                .save_file()
                && let Err(e) = std::fs::write(
                    path,
                    serde_json::to_vec_pretty(&editable_theme(&s)).unwrap(),
                )
            {
                v.error(e.to_string())
            }
            return;
        }
    }
    v.edit(port, Edit::Settings(s));
}

#[allow(clippy::too_many_arguments)]
pub(super) fn record(
    v: &mut View,
    port: &mut Port,
    name: &'static str,
    k: KeyCode,
    cmd: bool,
    ctrl: bool,
    shift: bool,
    alt: bool,
) {
    use KeyCode::*;
    if matches!(k, Escape | Backspace | Delete) {
        if k != Escape {
            activate(v, port, Reset(name));
        }
        v.preferences.recording = None;
        v.toast.clear();
        v.dirty = true;
        return;
    }
    let Some(value) = chord(k, cmd, ctrl, shift, alt) else {
        return;
    };
    if !cmd && !ctrl && !alt {
        v.error("Include Command, Control or Option.".into());
        return;
    }
    if let Some(other) = conflict(v, name, &value) {
        v.error(format!("Already reserved for {other}."));
        return;
    }
    let mut s = v.state.workspace.settings.clone();
    let bindings = &mut s.preferences.bindings;
    if menus::catalog(v)
        .iter()
        .any(|(n, d, _)| *n == name && *d == value)
    {
        bindings.remove(name);
    } else {
        bindings.insert(name.into(), value);
    }
    v.preferences.recording = None;
    v.toast.clear();
    v.dirty = true;
    v.edit(port, Edit::Settings(s));
}

pub(super) fn set_color(v: &mut View, port: &mut Port, index: usize, value: &str) -> bool {
    let mut s = v.state.workspace.settings.clone();
    let mut theme = editable_theme(&s);
    let value = value.trim().trim_start_matches('#');
    let key = COLORS[index].1;
    if value.is_empty() {
        theme.colors.remove(key);
    } else {
        theme.colors.insert(key.into(), format!("#{value}"));
    }
    if !theme.valid() {
        v.error("Use a six or eight digit hex color.".into());
        return false;
    }
    theme.name = "Custom".into();
    s.light = light(&theme);
    s.preferences.theme = Some(theme);
    v.edit(port, Edit::Settings(s));
    true
}

#[allow(clippy::too_many_arguments)]
pub fn key(
    v: &mut View,
    port: &mut Port,
    e: &KeyboardInput,
    cmd: bool,
    ctrl: bool,
    shift: bool,
    alt: bool,
) -> bool {
    use KeyCode::*;
    let k = e.key_code;
    if let Some(name) = v.preferences.recording {
        record(v, port, name, k, cmd, ctrl, shift, alt);
        return true;
    }
    if let Some(index) = v.preferences.color {
        match k {
            Enter | NumpadEnter => {
                if !set_color(v, port, index, &v.input.clone()) {
                    return true;
                }
                v.preferences.color = None;
                v.input.clear();
            }
            Escape => {
                v.preferences.color = None;
                v.input.clear();
            }
            Backspace => {
                v.input.pop();
            }
            KeyA if cmd => v.input.clear(),
            KeyV if cmd => v.input = input::paste(),
            _ if !cmd && !ctrl => {
                if let Some(t) = &e.text {
                    v.input
                        .extend(t.chars().filter(|c| c.is_ascii_hexdigit() || *c == '#'));
                }
            }
            _ => {}
        }
        v.dirty = true;
        v.toast.clear();
        return true;
    }
    if matches!(k, ArrowLeft | ArrowRight | KeyCode::Tab) {
        let n = SECTIONS.len();
        let back = k == ArrowLeft || (k == KeyCode::Tab && shift);
        activate(
            v,
            port,
            Section((v.preferences.section + if back { n - 1 } else { 1 }) % n),
        );
        return true;
    }
    if matches!(k, Minus | Equal | Digit0)
        && let Some((_, _, Action::Preference(c))) = rows(v).get(v.choice)
    {
        let delta = if k == Digit0 {
            0
        } else if k == Minus {
            -1
        } else {
            1
        };
        let control = match c {
            Width(_) => Width(delta * 40),
            Height(_) => Height(delta * 5),
            Font(_) => Font(delta),
            _ => return false,
        };
        activate(v, port, control);
        return true;
    }
    false
}

fn parse(s: &str) -> Option<Color> {
    Srgba::hex(s).ok().map(Color::Srgba)
}
fn light(theme: &ThemeFile) -> bool {
    theme
        .colors
        .get("color.appBackground")
        .and_then(|s| parse(s))
        .is_some_and(|c| c.to_linear().luminance() > 0.25)
}
pub(super) fn editable_theme(s: &Settings) -> ThemeFile {
    if let Some(t) = &s.preferences.theme {
        return t.clone();
    }
    let t = Theme { dark: !s.light };
    let mut colors = std::collections::BTreeMap::new();
    let term = terminal(s);
    for (i, color) in [
        t.color(Tok::Accent),
        t.color(Tok::Canvas),
        t.color(Tok::Panel),
        t.color(Tok::Text),
        term.theme.background,
        term.theme.foreground,
        term.cursor.color,
    ]
    .into_iter()
    .enumerate()
    {
        colors.insert(COLORS[i].1.to_string(), color.to_srgba().to_hex());
    }
    ThemeFile {
        version: 1,
        name: "Custom".into(),
        colors,
        numbers: Default::default(),
    }
}

pub fn palette(s: &Settings) -> design::ThemeOverrides {
    use Tok::*;
    let mut out = design::ThemeOverrides::default();
    let Some(t) = &s.preferences.theme else {
        return out;
    };
    let mut set = |key: &str, tokens: &[Tok]| {
        if let Some(c) = t.colors.get(key).and_then(|v| parse(v)) {
            for tok in tokens {
                out.0.insert(*tok, c);
            }
        }
    };
    set("color.appBackground", &[Canvas]);
    set("color.cardBackground", &[Panel, Editor]);
    set("color.inactiveCardHeaderBackground", &[Field, TableHead]);
    set(
        "color.activeCardHeaderBackground",
        &[Raised, FieldRaised, FieldHover],
    );
    set("color.fileListText", &[Text]);
    set("color.inactiveCardHeaderText", &[Text2]);
    set("color.fileListSecondaryText", &[Text3]);
    set("color.fileListGrid", &[Border, Hairline, BorderStrong]);
    set("color.runningIndicator", &[Success]);
    set("color.vimModeAccent", &[Warning]);
    if let Some(c) = t
        .colors
        .get("color.sidebarControlActive")
        .and_then(|v| parse(v))
    {
        for tok in [Accent, AccentHover, AccentPressed, FocusRing] {
            out.0.insert(tok, c);
        }
        for tok in [AccentSoft, AccentSoftHover, Selection] {
            out.0.insert(tok, c.with_alpha(0.25));
        }
        let rgb = c.to_srgba();
        let bright = rgb.red * 0.299 + rgb.green * 0.587 + rgb.blue * 0.114 > 0.58;
        out.0
            .insert(OnAccent, if bright { Color::BLACK } else { Color::WHITE });
        out.0.insert(
            AccentFg,
            if !bright && !s.light {
                out.0.get(&Text).copied().unwrap_or(Color::WHITE)
            } else {
                c
            },
        );
    }
    out
}

pub fn terminal(s: &Settings) -> TerminalRenderConfig {
    let mut config = TerminalRenderConfig::default();
    let p = &s.preferences;
    config.cursor.style = match p.cursor {
        Cursor::Block => CursorStyle::Block,
        Cursor::Bar => CursorStyle::Bar,
        Cursor::Underline => CursorStyle::Underline,
    };
    if !p.blink {
        config.cursor.blink_hz = None;
    }
    if s.light {
        config.theme.background = Color::srgb_u8(249, 250, 252);
        config.theme.foreground = Color::srgb_u8(34, 37, 44);
        config.cursor.color = Color::srgba(0.12, 0.28, 0.7, 0.6);
        for (i, c) in config.theme.ansi.iter_mut().enumerate() {
            if i > 0 {
                *c = c.darker(0.22);
            }
        }
    }
    if let Some(t) = &p.theme {
        let resolve =
            |key: &str, fallback| t.colors.get(key).and_then(|v| parse(v)).unwrap_or(fallback);
        let fg = resolve("color.fileListText", config.theme.foreground);
        let bg = resolve("color.appBackground", config.theme.background);
        config.theme.background = resolve("color.terminalBackground", bg);
        config.theme.foreground = resolve("color.terminalForeground", fg);
        config.cursor.color = resolve("color.terminalCursor", fg).with_alpha(0.65);
        for (i, c) in config.theme.ansi.iter_mut().enumerate() {
            let name = [
                "Black", "Red", "Green", "Yellow", "Blue", "Magenta", "Cyan", "White",
            ][i % 8];
            let brightness = if i >= 8 { "Bright" } else { "" };
            *c = resolve(&format!("color.terminalAnsi{brightness}{name}"), *c);
        }
    }
    config
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn swift_themes_apply_and_round_trip() {
        for (name, json) in PRESETS {
            let theme: ThemeFile = serde_json::from_str(json).unwrap();
            assert!(theme.valid(), "{name}");
            let expected = parse(&theme.colors["color.appBackground"]).unwrap();
            assert!(
                theme
                    .colors
                    .contains_key("color.activeCardHeaderBackground")
            );
            assert!(theme.colors.contains_key("color.sidebarControlActive"));
            let mut s = Settings::default();
            s.preferences.theme = Some(theme.clone());
            s.preferences.cursor = Cursor::Bar;
            s.preferences.blink = false;
            assert_eq!(editable_theme(&s), theme);
            assert_eq!(
                palette(&s).resolve(&Theme { dark: true }, Tok::Canvas),
                expected
            );
            let config = terminal(&s);
            assert!(matches!(config.cursor.style, CursorStyle::Bar));
            assert!(config.cursor.blink_hz.is_none());
            if let Some(red) = theme.colors.get("color.terminalAnsiRed") {
                assert_eq!(config.theme.ansi[1], parse(red).unwrap());
            }
        }
    }

    #[test]
    fn invalid_color_and_host_actions_cannot_be_recorded() {
        let mut theme = editable_theme(&Settings::default());
        theme
            .colors
            .insert("color.appBackground".into(), "#xyzxyz".into());
        assert!(!theme.valid());
        let mut v = View::default();
        v.state
            .workspace
            .settings
            .preferences
            .bindings
            .insert("Copy Web Link".into(), "⌘B".into());
        assert_eq!(binding(&v, "Copy Web Link", ""), "");
    }
}

//! Route AppKit menu actions through the same command handlers as the palette.
use super::*;
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSApplication, NSEventModifierFlags as Mods, NSMenu, NSMenuItem, NSWindow};
use objc2_foundation::{MainThreadMarker, NSObject, NSString};
use std::cell::{Cell, RefCell};

mod settings;

thread_local! {
    static UPDATER: RefCell<Option<Retained<NSObject>>> = const {RefCell::new(None)};
    static QUEUE: RefCell<Vec<MenuAction>> = const {RefCell::new(Vec::new())};
    static WEB_ENABLED: Cell<bool> = const { Cell::new(false) };
    static CONTEXT: Cell<Context> = const {Cell::new(Context::Empty)};
}

// Development builds have no update framework or feed. Only load Sparkle from
// the signed application bundle, never from a profile or the working directory.
fn updates(menu: &NSMenu, marker: MainThreadMarker) {
    use objc2::rc::Allocated;
    use objc2_foundation::NSBundle;
    let app = NSBundle::mainBundle();
    if app
        .objectForInfoDictionaryKey(&NSString::from_str("SUFeedURL"))
        .is_none()
    {
        return;
    }
    let Some(path) = app.privateFrameworksPath() else {
        return;
    };
    let path = NSString::from_str(&format!("{path}/Sparkle.framework"));
    let Some(bundle) = NSBundle::bundleWithPath(&path) else {
        return;
    };
    // SAFETY: Mac release packaging verifies the pinned Sparkle 2 framework,
    // which defines this NSObject subclass and its nullable delegate parameters.
    // The main-thread token and retained target cover the lifetime of the menu.
    let controller: Retained<NSObject> = unsafe {
        if let Err(e) = bundle.loadAndReturnError() {
            eprintln!("Could not load Sparkle: {e:?}");
            return;
        }
        let Some(class) = bundle.classNamed(&NSString::from_str("SPUStandardUpdaterController"))
        else {
            return;
        };
        let alloc: Allocated<NSObject> = msg_send![class, alloc];
        let none = None::<&NSObject>;
        msg_send![alloc, initWithUpdaterDelegate: none, userDriverDelegate: none]
    };
    let entry = NSMenuItem::new(marker);
    entry.setTitle(&NSString::from_str("Check for Updates…"));
    // SAFETY: SPUStandardUpdaterController implements the checkForUpdates: action.
    unsafe {
        entry.setTarget(Some(&controller));
        entry.setAction(Some(sel!(checkForUpdates:)));
    }
    menu.insertItem_atIndex(&entry, menu.numberOfItems().min(1));
    UPDATER.with_borrow_mut(|value| *value = Some(controller));
}

pub(super) fn key_code(code: u16) -> Option<KeyCode> {
    use KeyCode::*;
    Some(match code {
        0 => KeyA,
        53 => Escape,
        51 => Backspace,
        117 => Delete,
        11 => KeyB,
        14 => KeyE,
        5 => KeyG,
        4 => KeyH,
        34 => KeyI,
        38 => KeyJ,
        37 => KeyL,
        46 => KeyM,
        35 => KeyP,
        15 => KeyR,
        1 => KeyS,
        32 => KeyU,
        9 => KeyV,
        7 => KeyX,
        16 => KeyY,
        6 => KeyZ,
        41 => Semicolon,
        24 => Equal,
        27 => Minus,
        42 => Backslash,
        39 => Quote,
        36 => Enter,
        125 => ArrowDown,
        126 => ArrowUp,
        8 => KeyC,
        13 => KeyW,
        2 => KeyD,
        3 => KeyF,
        12 => KeyQ,
        40 => KeyK,
        45 => KeyN,
        31 => KeyO,
        17 => KeyT,
        18 => Digit1,
        19 => Digit2,
        20 => Digit3,
        21 => Digit4,
        23 => Digit5,
        22 => Digit6,
        26 => Digit7,
        28 => Digit8,
        25 => Digit9,
        29 => Digit0,
        30 => BracketRight,
        33 => BracketLeft,
        43 => Comma,
        44 => Slash,
        47 => Period,
        48 => KeyCode::Tab,
        49 => Space,
        50 => Backquote,
        123 => ArrowLeft,
        124 => ArrowRight,
        _ => return None,
    })
}

// Command names are the same stable identifiers used for saved bindings.
// Resolve them at invocation so actions use the current project and pane.
const GROUPS: &[(&str, &[&str])] = &[
    (
        "File",
        &[
            "New project",
            "Open recent folder",
            "Project settings",
            "",
            "New card",
            "Append card",
            "New terminal",
            "New agent",
            "File browser",
            "Web browser",
            "Image preview",
            "Open image or PDF…",
            "",
            "Close pane",
            "Close card",
            "Close project",
        ],
    ),
    (
        "Edit",
        &[
            "Find project files",
            "Search sessions",
            "Find in terminal",
            "",
            "Copy terminal output",
        ],
    ),
    (
        "View",
        &[
            "Command palette",
            "Minimap",
            "All projects",
            "Quick Terminal",
            "",
            "Larger terminal text",
            "Smaller terminal text",
            "Reset terminal text size",
        ],
    ),
    (
        "Card",
        &[
            "Maximize card",
            "Move card left",
            "Move card right",
            "",
            "Split top / bottom",
            "Split side by side",
        ],
    ),
    (
        "Navigate",
        &[
            "Previous pane",
            "Next pane",
            "",
            "Previous card",
            "Next card",
            "",
            "Previous project",
            "Next project",
            "",
            "Scroll to top",
            "Back to live output",
            "Terminal history",
        ],
    ),
    ("Agents", &["Agent Control Center", "Browse ACP Registry"]),
    (
        "Remote",
        &[
            "Remote Devices",
            "",
            "Open Web Client",
            "Copy Web Link",
            "Stop Web Access",
        ],
    ),
    ("Window", &[]),
    ("Help", &["Shortcuts"]),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Context {
    Empty,
    Terminal,
    Files,
    Browser,
    Prompt,
    Other,
    Overlay,
    Native,
}

#[derive(Clone, Copy)]
enum MenuAction {
    Catalog(&'static str),
    Edit(KeyCode, objc2::runtime::Sel, bool),
    Project(Id),
}

define_class!(
    // SAFETY: Main-thread target. Each menu item retains its own immutable action.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = MenuAction]
    struct MenuTarget;
    impl MenuTarget {
        #[unsafe(method(validateMenuItem:))]
        fn validate(&self, _: &NSMenuItem) -> bool {
            use Context::*;
            let context = CONTEXT.get();
            match *self.ivars() {
                MenuAction::Catalog("Quit Cormac" | "Settings" | "Close card") => true,
                MenuAction::Catalog("Stop Web Access") => context != Native && WEB_ENABLED.get(),
                MenuAction::Edit(key, selector, _) => {
                    // SAFETY: Standard responder chain selectors from the Edit menu.
                    let app = NSApplication::sharedApplication(self.mtm());
                    let native = matches!(context, Native | Browser) && unsafe { app.targetForAction(selector) }.is_some();
                    native || match context {
                        Prompt => true,
                        Files => matches!(key, KeyCode::KeyC | KeyCode::KeyV | KeyCode::KeyA),
                        Terminal | Overlay => matches!(key, KeyCode::KeyC | KeyCode::KeyV),
                        Browser => key == KeyCode::KeyV,
                        _ => false,
                    }
                }
                MenuAction::Catalog("Find in terminal" | "Copy terminal output" | "Larger terminal text" |
                    "Smaller terminal text" | "Reset terminal text size" | "Scroll to top" |
                    "Back to live output" | "Terminal history") => context == Terminal,
                _ => context != Native,
            }
        }

        #[unsafe(method(cormacMenuItem:))]
        fn invoke(&self, sender: &NSMenuItem) {
            let app = NSApplication::sharedApplication(self.mtm());
            if let Some(event) = app.currentEvent()
                && event.r#type() == objc2_app_kit::NSEventType::KeyDown
                && event.isARepeat() {
                return;
            }
            if matches!(self.ivars(), MenuAction::Catalog("Close card")) && CONTEXT.get() == Context::Native {
                if let Some(window) = app.keyWindow() {
                    window.performClose(Some(sender));
                }
                return;
            }
            if let MenuAction::Edit(_, selector, _) = *self.ivars() {
                // SAFETY: Give WebKit and native text fields first refusal.
                let context = CONTEXT.get();
                if context == Context::Native {
                    unsafe { app.sendAction_to_from(selector, None, Some(sender)) };
                    return;
                }
                if context == Context::Browser
                    && unsafe { app.sendAction_to_from(selector, None, Some(sender)) } {
                    return;
                }
            }
            QUEUE.with_borrow_mut(|q| q.push(*self.ivars()));
        }
    }
);

fn equivalent(chord: &str) -> (String, Mods) {
    let mut mods = Mods::empty();
    let key = chord.trim_start_matches(|c| {
        mods |= match c {
            '⌃' => Mods::Control,
            '⇧' => Mods::Shift,
            '⌥' => Mods::Option,
            '⌘' => Mods::Command,
            _ => return false,
        };
        true
    });
    let key = match key {
        "←" => "\u{f702}",
        "→" => "\u{f703}",
        "↑" => "\u{f700}",
        "↓" => "\u{f701}",
        "Space" => " ",
        "Tab" => "\t",
        "Return" => "\r",
        key => key,
    };
    (key.to_ascii_lowercase(), mods)
}

fn bind(item: &NSMenuItem, chord: &str) {
    let (key, mods) = equivalent(chord);
    item.setKeyEquivalent(&NSString::from_str(&key));
    item.setKeyEquivalentModifierMask(mods);
}

fn connect(item: &NSMenuItem, action: MenuAction) {
    let target = MenuTarget::alloc(item.mtm()).set_ivars(action);
    // SAFETY: Standard initializer. representedObject retains the weak target,
    // which has no back-reference to the menu item.
    unsafe {
        let target: Retained<MenuTarget> = msg_send![super(target), init];
        item.setRepresentedObject(Some(&target));
        item.setTarget(Some(&target));
        item.setAction(Some(sel!(cormacMenuItem:)));
    }
}

fn submenu(bar: &NSMenu, name: &str) -> Retained<NSMenu> {
    let item = NSMenuItem::new(bar.mtm());
    let menu = NSMenu::initWithTitle(NSMenu::alloc(bar.mtm()), &NSString::from_str(name));
    item.setTitle(&NSString::from_str(name));
    item.setSubmenu(Some(&menu));
    bar.addItem(&item);
    menu
}

fn native(
    menu: &NSMenu,
    title: &str,
    action: objc2::runtime::Sel,
    chord: &str,
) -> Retained<NSMenuItem> {
    let item = NSMenuItem::new(menu.mtm());
    item.setTitle(&NSString::from_str(title));
    // SAFETY: Standard AppKit actions sent through the responder chain.
    unsafe { item.setAction(Some(action)) };
    bind(&item, chord);
    menu.addItem(&item);
    item
}

struct Bar {
    items: Vec<(&'static str, &'static str, Retained<NSMenuItem>)>,
    projects: Retained<NSMenu>,
    bindings: std::collections::BTreeMap<String, String>,
    revision: Option<u64>,
    selected: Id,
    flags: Option<(bool, bool, bool)>,
}

impl Bar {
    fn new(app: &NSApplication, v: &View) -> Option<Self> {
        let marker = app.mtm();
        let bar = app.mainMenu()?;
        let menu = bar.itemAtIndex(0)?.submenu()?;
        let catalog = menus::catalog(v);
        let mut items = vec![];
        let mut add = |name| {
            let &(_, default, _) = catalog
                .iter()
                .find(|row| row.0 == name)
                .expect("catalog command");
            let item = NSMenuItem::new(marker);
            let label = match name {
                "Settings" => "Settings…",
                "New project" => "New Project…",
                "Open recent folder" => "Open Recent Folder…",
                "Project settings" => "Project Settings…",
                "Shortcuts" => "Keyboard Shortcuts",
                "Split top / bottom" => "Split Top and Bottom",
                "Split side by side" => "Split Side by Side",
                name => name,
            };
            let title = label
                .split_whitespace()
                .map(|word| {
                    let mut chars = word.chars();
                    if matches!(word, "and" | "by" | "or" | "in" | "to") {
                        return word.to_owned();
                    }
                    format!(
                        "{}{}",
                        chars.next().unwrap().to_ascii_uppercase(),
                        chars.as_str()
                    )
                })
                .collect::<Vec<_>>()
                .join(" ");
            item.setTitle(&NSString::from_str(&title));
            connect(&item, MenuAction::Catalog(name));
            items.push((name, default, item.clone()));
            item
        };
        menu.insertItem_atIndex(&add("Settings"), 2);
        menu.insertItem_atIndex(&NSMenuItem::separatorItem(marker), 3);
        updates(&menu, marker);
        for item in menu.itemArray().iter() {
            if item.action() == Some(sel!(terminate:)) {
                connect(&item, MenuAction::Catalog("Quit Cormac"));
            }
        }
        let mut projects = None;
        for &(name, entries) in GROUPS {
            let menu = submenu(&bar, name);
            if name == "Edit" {
                use KeyCode::*;
                for (title, key, selector, chord) in [
                    ("Undo", KeyZ, sel!(undo:), "⌘Z"),
                    ("Redo", KeyZ, sel!(redo:), "⇧⌘Z"),
                    ("Cut", KeyX, sel!(cut:), "⌘X"),
                    ("Copy", KeyC, sel!(copy:), "⌘C"),
                    ("Paste", KeyV, sel!(paste:), "⌘V"),
                    ("Select All", KeyA, sel!(selectAll:), "⌘A"),
                ] {
                    let item = NSMenuItem::new(marker);
                    item.setTitle(&NSString::from_str(title));
                    bind(&item, chord);
                    connect(
                        &item,
                        MenuAction::Edit(key, selector, chord.starts_with('⇧')),
                    );
                    menu.addItem(&item);
                    if matches!(title, "Redo" | "Select All") {
                        menu.addItem(&NSMenuItem::separatorItem(marker));
                    }
                }
            }
            for &entry in entries {
                if entry.is_empty() {
                    menu.addItem(&NSMenuItem::separatorItem(marker));
                } else {
                    menu.addItem(&add(entry));
                }
            }
            match name {
                "View" => {
                    menu.addItem(&NSMenuItem::separatorItem(marker));
                    native(&menu, "Enter Full Screen", sel!(toggleFullScreen:), "⌃⌘F");
                }
                "Navigate" => {
                    menu.addItem(&NSMenuItem::separatorItem(marker));
                    projects = Some(submenu(&menu, "Switch to Project"));
                }
                "Window" => {
                    native(&menu, "Minimize", sel!(performMiniaturize:), "⌘M");
                    native(&menu, "Zoom", sel!(performZoom:), "");
                    menu.addItem(&NSMenuItem::separatorItem(marker));
                    native(&menu, "Bring All to Front", sel!(arrangeInFront:), "");
                    app.setWindowsMenu(Some(&menu));
                    // Winit created the workspace before this menu existed.
                    if let Some(window) = app.mainWindow() {
                        app.addWindowsItem_title_filename(&window, &window.title(), false);
                    }
                }
                "Help" => app.setHelpMenu(Some(&menu)),
                _ => {}
            }
        }
        Some(Self {
            items,
            projects: projects?,
            bindings: default(),
            revision: None,
            selected: 0,
            flags: None,
        })
    }

    fn sync(&mut self, v: &View, focused: bool) {
        let w = &v.state.workspace;
        let context = if !focused {
            Context::Native
        } else if v.overlay.is_some() {
            Context::Overlay
        } else if terminal::eligible(v) {
            Context::Terminal
        } else if v.state.chats.contains_key(&v.active()) {
            Context::Prompt
        } else {
            match w.pane(v.active()).and_then(|p| p.content.as_ref()) {
                Some(PaneContent::Browser(_)) => Context::Browser,
                Some(PaneContent::Files(_)) => Context::Files,
                _ => Context::Other,
            }
        };
        let previous = CONTEXT.replace(context);
        if previous != context
            || self.revision.is_none()
            || self.bindings != w.settings.preferences.bindings
        {
            self.bindings.clone_from(&w.settings.preferences.bindings);
            for (name, default, item) in &self.items {
                if *name == "Close card" {
                    item.setTitle(&NSString::from_str(if focused {
                        "Close Card"
                    } else {
                        "Close Window"
                    }));
                    if !focused {
                        bind(item, "⌘W");
                        continue;
                    }
                }
                let chord = preferences::binding(v, name, default);
                // Let the focused pane or overlay handle contextual keys itself.
                let local = (matches!(context, Context::Overlay | Context::Native)
                    && *name != "Settings")
                    || (chord == "⌘R" && matches!(context, Context::Browser | Context::Files));
                bind(item, if local { "" } else { chord });
            }
        }
        let flags = (v.max, v.quick, v.web_enabled);
        if self.flags != Some(flags) {
            self.flags = Some(flags);
            WEB_ENABLED.set(v.web_enabled);
            for (name, _, item) in &self.items {
                match *name {
                    "Quick Terminal" => item.setState(v.quick as isize),
                    "Maximize card" => item.setTitle(&NSString::from_str(if v.max {
                        "Restore Card"
                    } else {
                        "Maximize Card"
                    })),
                    _ => {}
                }
            }
        }
        if self.revision != Some(w.revision)
            || self.selected != v.project
            || (previous == Context::Overlay) != (context == Context::Overlay)
        {
            self.revision = Some(w.revision);
            self.selected = v.project;
            self.projects.removeAllItems();
            for (index, p) in w.projects.iter().enumerate() {
                let item = NSMenuItem::new(self.projects.mtm());
                item.setTitle(&NSString::from_str(&p.name));
                if index < 10 && context != Context::Overlay {
                    bind(&item, &format!("⌘{}", (index + 1) % 10));
                }
                item.setState((p.id == v.project) as isize);
                connect(&item, MenuAction::Project(p.id));
                self.projects.addItem(&item);
            }
        }
    }
}

#[derive(Default)]
struct Desktop {
    bar: Option<Bar>,
    settings: Option<settings::SettingsWindow>,
}

pub(super) fn install(app: &mut App) {
    app.init_non_send::<Desktop>()
        .add_systems(PreUpdate, dispatch.after(receive).before(input::keys))
        .add_systems(Last, sync);
}

fn sync(mut desktop: NonSendMut<Desktop>, mut v: ResMut<View>, mut window: Single<&mut Window>) {
    let Some(marker) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(marker);
    if desktop.bar.is_none() {
        desktop.bar = Bar::new(&app, &v);
    }
    if window.visible == app.isHidden() {
        window.visible = !app.isHidden();
        v.focus = true;
    }
    if std::mem::take(&mut v.preferences.present) {
        desktop
            .settings
            .get_or_insert_with(|| settings::SettingsWindow::new(marker))
            .show();
    }
    let mut focused = window.focused;
    if let Some(settings) = &mut desktop.settings {
        settings.sync(&mut v);
        focused &= !settings.is_key();
    }
    if let Some(bar) = &mut desktop.bar {
        bar.sync(&v, focused);
    }
}

fn dispatch(
    mut desktop: NonSendMut<Desktop>,
    mut v: ResMut<View>,
    mut port: ResMut<Port>,
    mut exit: MessageWriter<AppExit>,
    mut keyboard: MessageWriter<KeyboardInput>,
    held: Res<ButtonInput<KeyCode>>,
    window: Single<Entity, With<Window>>,
) {
    if let Some(settings) = &mut desktop.settings {
        settings.dispatch(&mut v, &mut port, &mut exit);
    }
    for command in QUEUE.with_borrow_mut(std::mem::take) {
        let action = match command {
            MenuAction::Catalog(name) => menus::catalog(&v)
                .into_iter()
                .find(|row| row.0 == name)
                .map(|row| row.2),
            MenuAction::Project(id) => Some(Action::Project(id)),
            MenuAction::Edit(key, _, shift) => {
                edit(&mut keyboard, &held, *window, key, shift);
                continue;
            }
        };
        if let Some(action) = action {
            v.close();
            v.act(action, &mut port, &mut exit);
            v.restore = true;
        }
    }
}

// Bevy widgets, file panes and the terminal all consume keyboard messages.
// Send balanced events so mouse-driven Edit commands take the same paths
// (including multiline paste review) without leaving a modifier held down.
fn edit(
    writer: &mut MessageWriter<KeyboardInput>,
    held: &ButtonInput<KeyCode>,
    window: Entity,
    key: KeyCode,
    shift: bool,
) {
    use KeyCode::*;
    use bevy::input::{ButtonState, keyboard::Key};
    let mut send = |key_code, logical_key, state| {
        writer.write(KeyboardInput {
            key_code,
            logical_key,
            state,
            window,
            text: None,
            repeat: false,
        });
    };
    let command = !held.any_pressed([SuperLeft, SuperRight]);
    let shift = shift && !held.any_pressed([ShiftLeft, ShiftRight]);
    if command {
        send(SuperLeft, Key::Super, ButtonState::Pressed);
    }
    if shift {
        send(ShiftLeft, Key::Shift, ButtonState::Pressed);
    }
    let letter = match key {
        KeyA => "a",
        KeyC => "c",
        KeyV => "v",
        KeyX => "x",
        KeyZ => "z",
        _ => unreachable!(),
    };
    send(key, Key::Character(letter.into()), ButtonState::Pressed);
    send(key, Key::Character(letter.into()), ButtonState::Released);
    if shift {
        send(ShiftLeft, Key::Shift, ButtonState::Released);
    }
    if command {
        send(SuperLeft, Key::Super, ButtonState::Released);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_menus_cover_the_unfiltered_catalog_once() {
        let v = View {
            input: "partial search".into(),
            ..default()
        };
        let mut catalog: Vec<_> = menus::catalog(&v).into_iter().map(|row| row.0).collect();
        let mut native = vec!["Settings", "Quit Cormac"];
        for (_, commands) in GROUPS {
            native.extend(commands.iter().copied().filter(|name| !name.is_empty()));
        }
        catalog.sort_unstable();
        native.sort_unstable();
        assert_eq!(native, catalog);
    }

    #[test]
    fn native_equivalents_match_the_recorder() {
        for (code, key, mods) in [
            (43, ",", Mods::Command),
            (48, "\t", Mods::Option | Mods::Shift),
            (123, "\u{f702}", Mods::Control | Mods::Command),
            (49, " ", Mods::Control),
            (11, "b", Mods::Shift | Mods::Command),
        ] {
            let chord = preferences::chord(
                key_code(code).unwrap(),
                mods.contains(Mods::Command),
                mods.contains(Mods::Control),
                mods.contains(Mods::Shift),
                mods.contains(Mods::Option),
            )
            .unwrap();
            assert_eq!(equivalent(&chord), (key.to_owned(), mods));
        }
    }

    #[test]
    fn settings_can_be_presented_natively_or_in_the_render_target() {
        let mut view = View::default();
        view.open(Overlay::Settings);
        assert!(view.preferences.present && view.overlay.is_none());
        let mut view = View::default();
        view.preferences.embedded = true;
        view.open(Overlay::Settings);
        assert!(!view.preferences.present && matches!(view.overlay, Some(Overlay::Settings)));
    }
}

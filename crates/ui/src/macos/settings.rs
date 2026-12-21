//! Native preferences window. AppKit callbacks only queue intent. The Bevy
//! main thread owns the workspace and commits edits through the shared client.
use super::*;
use block2::RcBlock;
use cormac_core::{Cursor, Settings};
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2_app_kit::{
    NSAccessibility, NSBackingStoreType, NSButton, NSColor, NSColorSpace, NSColorWell, NSControl,
    NSEvent, NSEventMask, NSFont, NSImage, NSPopUpButton, NSScrollView, NSStepper, NSTextField,
    NSToolbar, NSToolbarDelegate, NSToolbarDisplayMode, NSToolbarItem, NSView, NSWindowStyleMask,
    NSWindowToolbarStyle,
};
use objc2_foundation::{
    NSArray, NSNumber, NSNumberFormatter, NSObjectProtocol, NSPoint, NSRect, NSSize,
};
use preferences::Control;
use std::ptr::NonNull;

mod acp;

const TABS: [(&str, &str); 5] = [
    ("General", "gearshape"),
    ("Terminal", "terminal"),
    ("Coding Agents", "sparkles.rectangle.stack"),
    ("Shortcuts", "keyboard"),
    ("Theming", "paintpalette"),
];

fn identifiers() -> Retained<NSArray<NSString>> {
    NSArray::from_retained_slice(&TABS.map(|(title, _)| NSString::from_str(title)))
}

#[derive(Clone)]
enum Binding {
    Workspace(Action),
    Agent(acp::Control),
}
impl From<Action> for Binding {
    fn from(action: Action) -> Self {
        Self::Workspace(action)
    }
}
impl From<acp::Control> for Binding {
    fn from(control: acp::Control) -> Self {
        Self::Agent(control)
    }
}

enum Event {
    Agent(acp::Change),
    Tab(usize),
    Run(Action),
    Number(Control, i16),
    Color(usize, String),
    Key(KeyCode, Mods),
}

thread_local! {
    static EVENTS: RefCell<std::collections::VecDeque<Event>> = const { RefCell::new(std::collections::VecDeque::new()) };
}

fn enqueue(event: Event) {
    EVENTS.with_borrow_mut(|q| q.push_back(event));
}

define_class!(
    // SAFETY: Stateless NSView subclass using top-down document coordinates.
    #[unsafe(super = NSView)]
    #[thread_kind = MainThreadOnly]
    struct SettingsPage;
    impl SettingsPage {
        #[unsafe(method(isFlipped))]
        fn flipped(&self) -> bool { true }
    }
);

define_class!(
    // SAFETY: NSObject subclass retained by the window owner for the life of
    // all toolbar and form controls. The control tags index the current form.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = RefCell<Vec<Binding>>]
    struct SettingsTarget;
    unsafe impl NSObjectProtocol for SettingsTarget {}
    impl SettingsTarget {
        #[unsafe(method(cormacTab:))]
        fn tab(&self, sender: &NSToolbarItem) {
            enqueue(Event::Tab(sender.tag() as usize));
        }

        #[unsafe(method(cormacSetting:))]
        fn setting(&self, sender: &NSControl) {
            let Some(action) = self.ivars().borrow().get(sender.tag() as usize).cloned() else { return };
            let action = match action {
                Binding::Agent(control) => {
                    if let Some(change) = control.read(sender) {
                        enqueue(Event::Agent(change));
                    }
                    return;
                }
                Binding::Workspace(action) => action,
            };
            let event = match action {
                Action::Preference(c @ (Control::Width(_) | Control::Height(_) | Control::Font(_))) if sender.downcast_ref::<NSButton>().is_none() => {
                    Event::Number(c, sender.intValue().clamp(0, i16::MAX as i32) as i16)
                }
                Action::Preference(Control::EditColor(index)) => {
                    let value = if let Some(well) = sender.downcast_ref::<NSColorWell>() {
                        let Some(c) = well.color().colorUsingColorSpace(&NSColorSpace::sRGBColorSpace()) else { return };
                        Srgba::new(c.redComponent() as f32, c.greenComponent() as f32,
                            c.blueComponent() as f32, c.alphaComponent() as f32).to_hex()
                    } else {
                        sender.stringValue().to_string()
                    };
                    Event::Color(index, value)
                }
                Action::Preference(Control::Preset(_) | Control::CursorShape) => {
                    let Some(popup) = sender.downcast_ref::<NSPopUpButton>() else { return };
                    let i = popup.indexOfSelectedItem() as usize;
                    let control = if matches!(action, Action::Preference(Control::CursorShape)) {
                        let Some(&cursor) = [Cursor::Block, Cursor::Bar, Cursor::Underline].get(i) else { return };
                        Control::SetCursor(cursor)
                    } else if i < preferences::PRESETS.len() + 2 {
                        Control::Preset(i)
                    } else {
                        return;
                    };
                    Event::Run(Action::Preference(control))
                }
                _ => Event::Run(action),
            };
            enqueue(event);
        }
    }

    // SAFETY: All toolbar delegate methods are main-thread AppKit callbacks.
    unsafe impl NSToolbarDelegate for SettingsTarget {
        #[unsafe(method_id(toolbarAllowedItemIdentifiers:))]
        fn allowed(&self, _: &NSToolbar) -> Retained<NSArray<NSString>> { identifiers() }
        #[unsafe(method_id(toolbarDefaultItemIdentifiers:))]
        fn defaults(&self, _: &NSToolbar) -> Retained<NSArray<NSString>> { identifiers() }
        #[unsafe(method_id(toolbarSelectableItemIdentifiers:))]
        fn selectable(&self, _: &NSToolbar) -> Retained<NSArray<NSString>> { identifiers() }

        #[unsafe(method_id(toolbar:itemForItemIdentifier:willBeInsertedIntoToolbar:))]
        fn item(&self, _: &NSToolbar, id: &NSString, _: bool) -> Option<Retained<NSToolbarItem>> {
            let title = id.to_string();
            TABS.iter().position(|(name, _)| *name == title).map(|i| {
                let item = NSToolbarItem::initWithItemIdentifier(NSToolbarItem::alloc(self.mtm()), id);
                item.setLabel(id);
                item.setTag(i as isize);
                let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
                    &NSString::from_str(TABS[i].1), Some(id));
                item.setImage(image.as_deref());
                // SAFETY: The owner retains this delegate, which implements cormacTab:.
                unsafe {
                    item.setTarget(Some(self));
                    item.setAction(Some(sel!(cormacTab:)));
                }
                item
            })
        }
    }
);

pub(super) struct SettingsWindow {
    window: Retained<NSWindow>,
    toolbar: Retained<NSToolbar>,
    target: Retained<SettingsTarget>,
    scroll: Retained<NSScrollView>,
    monitor: Option<Retained<AnyObject>>,
    tab: usize,
    rendered: Option<Settings>,
    message: String,
    agents: acp::Page,
    agent_revision: u64,
}

impl SettingsWindow {
    pub fn new(m: MainThreadMarker) -> Self {
        let frame = rect(0., 0., 720., 560.);
        // SAFETY: Main-thread window retained by this owner even when closed.
        let (window, target) = unsafe {
            let window = NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(m),
                frame,
                NSWindowStyleMask::Titled | NSWindowStyleMask::Closable,
                NSBackingStoreType::Buffered,
                false,
            );
            window.setReleasedWhenClosed(false);
            let target = SettingsTarget::alloc(m).set_ivars(RefCell::default());
            let target: Retained<SettingsTarget> = msg_send![super(target), init];
            (window, target)
        };
        let toolbar = NSToolbar::initWithIdentifier(
            NSToolbar::alloc(m),
            &NSString::from_str("Cormac.SettingsToolbar"),
        );
        toolbar.setDisplayMode(NSToolbarDisplayMode::IconAndLabel);
        toolbar.setDelegate(Some(ProtocolObject::from_ref(&*target)));
        window.setToolbar(Some(&toolbar));
        window.setToolbarStyle(NSWindowToolbarStyle::Preference);
        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(m), frame);
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        scroll.setDrawsBackground(false);
        window.setContentView(Some(&scroll));
        window.setContentSize(frame.size);
        window.center();
        Self {
            window,
            toolbar,
            target,
            scroll,
            monitor: None,
            tab: 0,
            rendered: None,
            message: String::new(),
            agents: default(),
            agent_revision: 0,
        }
    }

    pub fn is_key(&self) -> bool {
        self.window.isKeyWindow()
    }

    pub fn show(&mut self) {
        self.rendered = None;
        self.window.makeKeyAndOrderFront(None);
    }

    fn stop_recording(&mut self) {
        if let Some(monitor) = self.monitor.take() {
            // SAFETY: This is the token of the single local monitor we own.
            unsafe { NSEvent::removeMonitor(&monitor) };
        }
    }

    pub fn sync(&mut self, v: &mut View) {
        if !self.window.isKeyWindow() && (self.monitor.is_some() || v.preferences.confirm_reset) {
            v.preferences.confirm_reset = false;
            self.stop_recording();
            v.preferences.recording = None;
            self.rendered = None;
        }
        if !self.window.isVisible() {
            return;
        }
        if v.preferences.recording.is_some() && self.tab == 3 && self.monitor.is_none() {
            let number = self.window.windowNumber();
            let block = RcBlock::new(move |ptr: NonNull<NSEvent>| {
                // SAFETY: AppKit retains the event during this callback.
                let event = unsafe { ptr.as_ref() };
                if event.windowNumber() != number {
                    return ptr.as_ptr();
                }
                if !event.isARepeat()
                    && let Some(key) = key_code(event.keyCode())
                {
                    enqueue(Event::Key(key, event.modifierFlags()));
                }
                std::ptr::null_mut()
            });
            // SAFETY: AppKit copies the block. The token is removed on cancellation or drop.
            self.monitor = unsafe {
                NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &block)
            };
        } else if v.preferences.recording.is_none() {
            self.stop_recording();
        }

        let settings = &v.state.workspace.settings;
        if self.tab == 2 && self.agent_revision != v.manager.revision {
            self.agent_revision = v.manager.revision;
            if let acp::Page::Installing(id) = &self.agents
                && !v.manager.busy()
            {
                self.agents = if v.toast.is_empty() {
                    acp::Page::Active
                } else {
                    acp::Page::Registry(Some(id.clone()))
                };
            }
            self.rendered = None;
        }
        if self.rendered.as_ref() == Some(settings) && self.message == v.toast {
            return;
        }
        self.rendered = Some(settings.clone());
        self.message.clone_from(&v.toast);
        let title = TABS[self.tab].0;
        self.toolbar
            .setSelectedItemIdentifier(Some(&NSString::from_str(title)));
        self.window
            .setTitle(&NSString::from_str(&format!("Settings — {title}")));
        let offset = self.scroll.contentView().bounds().origin;
        // Disconnect the old controls before reusing their tags.
        self.scroll.setDocumentView(None);
        let form = Form::new(&self.target);
        form.build(self.tab, v, &self.agents);
        self.scroll.setDocumentView(Some(&form.page));
        form.page.scrollPoint(offset);
    }

    pub fn dispatch(&mut self, v: &mut View, port: &mut Port, exit: &mut MessageWriter<AppExit>) {
        use Control::*;
        // Each settings edit carries the current workspace revision. Give receive()
        // a turn between edits, including a field commit followed by a button click.
        while let Some(event) = EVENTS.with_borrow_mut(|q| q.pop_front()) {
            let previous_request = v.id;
            let previous = (
                v.preferences.recording,
                v.preferences.confirm_reset,
                self.tab,
            );
            match event {
                Event::Agent(change) => {
                    self.agents.apply(change, v, port);
                    self.rendered = None;
                }
                Event::Tab(i) => {
                    self.tab = i;
                    self.scroll.contentView().scrollToPoint(NSPoint::ZERO);
                    v.preferences.recording = None;
                    v.preferences.confirm_reset = false;
                    v.toast.clear();
                }
                Event::Run(Action::Preference(c)) => preferences::activate(v, port, c),
                Event::Run(action) => {
                    self.window.close();
                    v.close();
                    v.act(action, port, exit);
                }
                Event::Number(kind, value) => {
                    let s = &v.state.workspace.settings;
                    let (current, control): (u16, fn(i16) -> Control) = match kind {
                        Width(_) => (s.preferences.card_width, Width),
                        Height(_) => (s.preferences.quick_height, Height),
                        Font(_) => (s.font, Font),
                        _ => continue,
                    };
                    let delta = value - current as i16;
                    if delta != 0 {
                        preferences::activate(v, port, control(delta));
                    }
                }
                Event::Color(i, value) => {
                    v.toast.clear();
                    let theme = preferences::editable_theme(&v.state.workspace.settings);
                    if theme
                        .colors
                        .get(preferences::COLORS[i].1)
                        .map_or("", String::as_str)
                        != value
                        && !preferences::set_color(v, port, i, &value)
                    {
                        self.rendered = None;
                    }
                }
                Event::Key(k, mods) => {
                    if let Some(name) = v.preferences.recording {
                        preferences::record(
                            v,
                            port,
                            name,
                            k,
                            mods.contains(Mods::Command),
                            mods.contains(Mods::Control),
                            mods.contains(Mods::Shift),
                            mods.contains(Mods::Option),
                        );
                    }
                }
            }
            if previous
                != (
                    v.preferences.recording,
                    v.preferences.confirm_reset,
                    self.tab,
                )
            {
                self.rendered = None;
            }
            if previous_request != v.id {
                break;
            }
        }
    }
}

impl Drop for SettingsWindow {
    fn drop(&mut self) {
        self.stop_recording();
    }
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}

struct Form<'a> {
    page: Retained<SettingsPage>,
    target: &'a SettingsTarget,
    m: MainThreadMarker,
}

impl<'a> Form<'a> {
    fn new(target: &'a SettingsTarget) -> Self {
        target.ivars().borrow_mut().clear();
        let m = target.mtm();
        // SAFETY: SettingsPage inherits NSView's designated initializer.
        let page =
            unsafe { msg_send![SettingsPage::alloc(m), initWithFrame: rect(0.,0.,700.,560.)] };
        Self { page, target, m }
    }

    fn add(&self, control: &NSControl, frame: NSRect, action: impl Into<Binding>) {
        let mut actions = self.target.ivars().borrow_mut();
        control.setTag(actions.len() as isize);
        actions.push(action.into());
        control.setFrame(frame);
        // SAFETY: All controls send the same NSControl action to the retained delegate.
        unsafe {
            control.setTarget(Some(self.target));
            control.setAction(Some(sel!(cormacSetting:)));
        }
        self.page.addSubview(control);
    }

    fn label(&self, text: &str, x: f64, y: f64, width: f64) -> Retained<NSTextField> {
        let field = NSTextField::labelWithString(&NSString::from_str(text), self.m);
        field.setFrame(rect(x, y + 5., width, 20.));
        self.page.addSubview(&field);
        field
    }

    fn note(&self, text: &str, y: f64) {
        let label = self.label(text, 32., y, 640.);
        label.setFont(Some(&NSFont::systemFontOfSize(12.)));
        label.setTextColor(Some(&NSColor::secondaryLabelColor()));
    }

    fn button(&self, title: &str, x: f64, y: f64, width: f64, action: impl Into<Binding>) {
        let action = action.into();
        // SAFETY: No target or action until add() wires this button.
        let button = unsafe {
            NSButton::buttonWithTitle_target_action(&NSString::from_str(title), None, None, self.m)
        };
        if let Binding::Workspace(Action::Preference(
            Control::Record(name) | Control::Reset(name),
        )) = &action
        {
            button.setAccessibilityLabel(Some(&NSString::from_str(&format!("{name}  {title}"))));
        }
        self.add(&button, rect(x, y, width, 28.), action);
    }

    fn check(&self, title: &str, y: f64, checked: bool, c: Control) {
        // SAFETY: No target or action until add() wires this checkbox.
        let button = unsafe {
            NSButton::checkboxWithTitle_target_action(
                &NSString::from_str(title),
                None,
                None,
                self.m,
            )
        };
        button.setState(checked as isize);
        self.add(&button, rect(232., y, 452., 26.), Action::Preference(c));
    }

    fn number(
        &self,
        title: &str,
        y: f64,
        value: u16,
        unit: &str,
        range: (u16, u16, u16),
        kind: fn(i16) -> Control,
    ) {
        self.label(title, 32., y, 195.);
        let field =
            NSTextField::textFieldWithString(&NSString::from_str(&value.to_string()), self.m);
        field.setAccessibilityLabel(Some(&NSString::from_str(title)));
        let format = NSNumberFormatter::new();
        format.setAllowsFloats(false);
        format.setMinimum(Some(&NSNumber::numberWithUnsignedShort(range.0)));
        format.setMaximum(Some(&NSNumber::numberWithUnsignedShort(range.1)));
        field.setFormatter(Some(&format));
        field.setIntValue(value.into());
        if let Some(cell) = field.cell() {
            cell.setSendsActionOnEndEditing(true);
        }
        self.add(
            &field,
            rect(232., y + 2., 64., 24.),
            Action::Preference(kind(0)),
        );
        let step = NSStepper::new(self.m);
        step.setAccessibilityLabel(Some(&NSString::from_str(title)));
        step.setMinValue(range.0.into());
        step.setMaxValue(range.1.into());
        step.setIncrement(range.2.into());
        step.setValueWraps(false);
        step.setDoubleValue(value.into());
        self.add(&step, rect(300., y, 19., 28.), Action::Preference(kind(0)));
        self.label(unit, 328., y, 36.);
        self.button("Reset", 368., y, 80., Action::Preference(kind(0)));
    }

    fn popup(&self, title: &str, y: f64, labels: &[&str], selected: usize, control: Control) {
        self.label(title, 32., y, 195.);
        let popup = NSPopUpButton::new(self.m);
        popup.setAccessibilityLabel(Some(&NSString::from_str(title)));
        popup.setAutoenablesItems(false);
        for name in labels {
            popup.addItemWithTitle(&NSString::from_str(name));
        }
        if selected == labels.len() {
            popup.addItemWithTitle(&NSString::from_str("Custom"));
            if let Some(item) = popup.lastItem() {
                item.setEnabled(false);
            }
        }
        popup.selectItemAtIndex(selected as isize);
        self.add(
            &popup,
            rect(230., y, 222., 28.),
            Action::Preference(control),
        );
    }

    fn build(&self, tab: usize, v: &View, agents: &acp::Page) {
        use Action::{Preference, Show};
        use Control::*;
        let s = &v.state.workspace.settings;
        let p = &s.preferences;
        let section = |title, y| {
            self.label(title, 32., y, 610.)
                .setFont(Some(&NSFont::boldSystemFontOfSize(14.)))
        };
        match tab {
            0 => {
                section("Workspace", 22.);
                self.number(
                    "New terminal width",
                    64.,
                    p.card_width,
                    "pt",
                    (320, 2560, 40),
                    Width,
                );
                self.number(
                    "Quick Terminal height",
                    106.,
                    p.quick_height,
                    "%",
                    (15, 70, 5),
                    Height,
                );
                self.label("Closing", 32., 154., 180.);
                self.check(
                    "Confirm before closing panes, cards and projects",
                    154.,
                    !p.skip_confirm,
                    Confirm,
                );
                self.label("Keyboard", 32., 192., 180.);
                self.check(
                    "Enable Vim bindings for non-terminal cards",
                    192.,
                    p.vim,
                    Vim,
                );
                self.note("Press ⌃; to switch between Insert and Normal mode. Terminals always use regular input.", 226.);
                section("Projects and access", 292.);
                self.button("Recent Folders…", 28., 334., 160., Show(Overlay::Recent));
                self.button(
                    "Remote Devices…",
                    196.,
                    334.,
                    170.,
                    Show(Overlay::RemoteDevices),
                );
                self.note(
                    "Cormac saves these settings for all clients connected to this host.",
                    410.,
                );
            }
            1 => {
                section("Text", 22.);
                self.number("Default font size", 64., s.font, "pt", (10, 32, 1), Font);
                self.note(
                    "Use View → Reset Terminal Text Size to follow this default in a zoomed pane.",
                    106.,
                );
                section("Cursor", 172.);
                self.popup(
                    "Shape",
                    214.,
                    &["Block", "Bar", "Underline"],
                    p.cursor as usize,
                    CursorShape,
                );
                self.check("Blink cursor", 254., p.blink, Blink);
            }
            2 => agents.draw(self, v),
            3 => {
                section("Keyboard shortcuts", 22.);
                self.note("Click a shortcut, then press a key combination. Escape cancels and Delete restores the default.", 54.);
                self.button(
                    if v.preferences.confirm_reset {
                        "Confirm Reset"
                    } else {
                        "Restore Defaults…"
                    },
                    490.,
                    22.,
                    176.,
                    Preference(ResetAll),
                );
                let mut y = 98.;
                for (name, default, _) in menus::catalog(v) {
                    if !preferences::customizable(name) {
                        continue;
                    }
                    self.label(name, 32., y, 324.);
                    let key = preferences::binding(v, name, default);
                    let recording = v.preferences.recording == Some(name);
                    let title = if recording {
                        "Press keys…"
                    } else if key.is_empty() {
                        "Record…"
                    } else {
                        key
                    };
                    self.button(title, 370., y, 162., Preference(Record(name)));
                    if p.bindings.contains_key(name) {
                        self.button("Reset", 548., y, 118., Preference(Reset(name)));
                    }
                    y += 36.;
                    if recording && !v.toast.is_empty() {
                        self.note(&v.toast, y);
                        y += 30.;
                    }
                }
                self.page.setFrameSize(NSSize::new(700., y + 22.));
            }
            _ => {
                section("Workspace theme", 22.);
                let mut names = vec!["Dark", "Light"];
                names.extend(preferences::PRESETS.map(|(name, _)| name));
                let selected = p.theme.as_ref().map_or(s.light as usize, |t| {
                    (0..preferences::PRESETS.len())
                        .find(|&i| preferences::preset(i) == t)
                        .map_or(names.len(), |i| i + 2)
                });
                self.popup("Theme", 62., &names, selected, Preset(0));
                self.button("Import…", 462., 62., 98., Preference(Import));
                self.button("Export…", 568., 62., 98., Preference(Export));
                section("Colors", 124.);
                self.note("Choose a color or enter a six- or eight-digit hex value. Clear the field to inherit the default.", 154.);
                let theme = preferences::editable_theme(s);
                for (i, (name, key)) in preferences::COLORS.iter().enumerate() {
                    let y = 200. + i as f64 * 40.;
                    self.label(name, 32., y, 195.);
                    let value = theme.colors.get(*key).map_or("", String::as_str);
                    let field =
                        NSTextField::textFieldWithString(&NSString::from_str(value), self.m);
                    if let Some(cell) = field.cell() {
                        cell.setSendsActionOnEndEditing(true);
                    }
                    field.setAccessibilityLabel(Some(&NSString::from_str(name)));
                    field.setPlaceholderString(Some(&NSString::from_str("Inherit")));
                    self.add(
                        &field,
                        rect(232., y + 2., 122., 24.),
                        Preference(EditColor(i)),
                    );
                    let well = NSColorWell::new(self.m);
                    well.setAccessibilityLabel(Some(&NSString::from_str(name)));
                    if let Ok(c) = Srgba::hex(value) {
                        well.setColor(&NSColor::colorWithSRGBRed_green_blue_alpha(
                            c.red.into(),
                            c.green.into(),
                            c.blue.into(),
                            c.alpha.into(),
                        ));
                    }
                    well.setContinuous(false);
                    self.add(&well, rect(368., y, 52., 28.), Preference(EditColor(i)));
                }
                if !v.toast.is_empty() {
                    self.label(&v.toast, 32., 500., 645.)
                        .setTextColor(Some(&NSColor::systemRedColor()));
                }
            }
        }
    }
}

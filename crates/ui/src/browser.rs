//! Native WebKit panes. AppKit owns interaction inside the clipped content
//! rectangles. Cormac owns navigation persistence, layout and global shortcuts.
use super::*;
use bevy::window::{PrimaryWindow, RawHandleWrapper};
use block2::{DynBlock, RcBlock};
use objc2::{
    DefinedClass, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, ProtocolObject},
    sel,
};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    NSApplication, NSBox, NSBoxType, NSButton, NSButtonType, NSCellImagePosition, NSColor,
    NSControl, NSEvent, NSEventMask, NSEventModifierFlags as Mods, NSEventType, NSFocusRingType,
    NSFont, NSImage, NSTextField, NSTextFieldBezelStyle, NSTitlePosition, NSView, NSWorkspace,
};
use objc2_foundation::{
    MainThreadMarker, NSError, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString,
    NSURL, NSURLRequest,
};
use objc2_web_kit::{
    WKNavigation, WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate,
    WKNavigationType, WKWebView, WKWebViewConfiguration,
};
use raw_window_handle::RawWindowHandle;
use std::{
    cell::{Cell, RefCell},
    ptr::NonNull,
};
use url::Url;

pub(super) struct BrowserPlugin;
impl Plugin for BrowserPlugin {
    fn build(&self, app: &mut App) {
        app.init_non_send::<Browsers>()
            .add_systems(PreUpdate, events.after(receive).before(input::keys))
            .add_systems(PreUpdate, layout.after(draw::layout).before(focus));
    }
}

use cormac_core::browser_address as resolve;

enum Event {
    Activate(Id),
    ToggleVim(Id),
    Button(Id, isize),
    Shortcut(KeyCode, Mods),
    Failure(Id, String),
}
thread_local! {
    static EVENTS: RefCell<Vec<Event>>=const{RefCell::new(Vec::new())};
    static ADDRESS: Cell<bool>=const{Cell::new(false)};
    static ROUTE: RefCell<Route>=RefCell::default();
}
pub(super) fn focus_address() {
    ADDRESS.set(true)
}
fn enqueue(event: Event) {
    EVENTS.with_borrow_mut(|q| q.push(event));
}

#[derive(Default)]
struct Route {
    window: isize,
    active: Option<Id>,
    editing: bool,
    vim: bool,
    shortcuts: std::rc::Rc<Vec<String>>,
    // AppKit window coordinates, measured after placing each native view.
    visible: Vec<(Id, NSRect)>,
}

struct DelegateState {
    id: Id,
    file: RefCell<Option<String>>,
}
impl DelegateState {
    fn failed(&self, error: &NSError) {
        // NSURLErrorCancelled is expected when a navigation supersedes another.
        if error.code() != -999 {
            enqueue(Event::Failure(
                self.id,
                error.localizedDescription().to_string(),
            ));
        }
    }

    fn allows(&self, url: &Url, history: bool, subframe: bool) -> bool {
        match url.scheme() {
            "https" | "http" => url.username().is_empty() && url.password().is_none(),
            "about" => matches!(url.path(), "blank" | "srcdoc"),
            // Web pages cannot choose a local path. Limit access to the user's
            // selected document and WebKit's own back-forward list.
            "file" => {
                history
                    || self
                        .file
                        .borrow()
                        .as_deref()
                        .is_some_and(|file| url.as_str().split('#').next() == Some(file))
            }
            "blob" | "data" => subframe,
            _ => false,
        }
    }
}

define_class!(
    // SAFETY: Standard NSObject subclass. AppKit invokes it on the main thread.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = DelegateState]
    struct BrowserDelegate;
    unsafe impl NSObjectProtocol for BrowserDelegate {}
    impl BrowserDelegate {
        #[unsafe(method(cormacBrowserAction:))]
        fn invoke(&self, sender: &NSControl) {
            enqueue(Event::Button(self.ivars().id, sender.tag()));
        }
    }
    // SAFETY: WebKit supplies all arguments and every policy block is called once.
    unsafe impl WKNavigationDelegate for BrowserDelegate {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide(
            &self,
            web: &WKWebView,
            action: &WKNavigationAction,
            reply: &DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            // SAFETY: WKNavigationAction is live for this callback.
            let (request, target, history) = unsafe {
                (action.request(), action.targetFrame(), action.navigationType() == WKNavigationType::BackForward)
            };
            let subframe = target.as_ref().is_some_and(|frame| unsafe { !frame.isMainFrame() });
            let allowed = request.URL()
                .and_then(|u| u.absoluteString())
                .and_then(|s| Url::parse(&s.to_string()).ok())
                .is_some_and(|url| self.ivars().allows(&url, history, subframe));
            if allowed && target.is_some() {
                reply.call((WKNavigationActionPolicy::Allow,));
            } else {
                reply.call((WKNavigationActionPolicy::Cancel,));
                if allowed {
                    // SAFETY: Load an allowed target=_blank link in this pane.
                    unsafe { web.loadRequest(&request); }
                }
            }
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn failed(&self, _web: &WKWebView, _nav: Option<&WKNavigation>, error: &NSError) {
            self.ivars().failed(error);
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn failed_after_commit(&self, _web: &WKWebView, _nav: Option<&WKNavigation>, error: &NSError) {
            self.ivars().failed(error);
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn terminated(&self, _web: &WKWebView) {
            enqueue(Event::Failure(self.ivars().id, "Web content stopped. Reload this pane to continue.".into()));
        }
    }
);

const BACK: isize = 1;
const FORWARD: isize = 2;
const RELOAD: isize = 3;
const ENTER: isize = 4;
const EXTERNAL: isize = 5;
const REVERT_ADDRESS: isize = 6;
fn wire(control: &NSControl, delegate: &BrowserDelegate, tag: isize) {
    control.setTag(tag);
    // SAFETY: The page retains its delegate for the lifetime of these controls.
    unsafe {
        control.setTarget(Some(delegate));
        control.setAction(Some(sel!(cormacBrowserAction:)));
    }
}

fn icon(button: &NSButton, name: &str, tip: &str) {
    let label = NSString::from_str(tip);
    button.setToolTip(Some(&label));
    let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(name),
        Some(&label),
    );
    button.setImage(image.as_deref());
}

fn frame(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w.max(0.), h.max(0.)))
}

struct Page {
    root: Retained<NSView>,
    web: Retained<WKWebView>,
    address: Retained<NSTextField>,
    back: Retained<NSButton>,
    forward: Retained<NSButton>,
    reload: Retained<NSButton>,
    external: Retained<NSButton>,
    progress: Retained<NSBox>,
    delegate: Retained<BrowserDelegate>,
    light: Option<bool>,
    text: Retained<NSColor>,
    danger: Retained<NSColor>,
    loading: bool,
    model: String,
    observed: String,
    sent: Vec<String>,
    last_frame: Option<NSRect>,
    failure: Option<String>,
}
impl Page {
    fn new(m: MainThreadMarker, parent: &NSView, id: Id, model: &str) -> Self {
        let this = BrowserDelegate::alloc(m).set_ivars(DelegateState {
            id,
            file: RefCell::new(None),
        });
        // SAFETY: NSObject initializer and WKWebView factory on the main thread.
        let delegate: Retained<BrowserDelegate> = unsafe { msg_send![super(this), init] };
        let root = NSView::new(m);
        root.setWantsLayer(true);
        if objc2::available!(macos = 14.0) {
            root.setClipsToBounds(true);
        }
        root.setHidden(true);
        let web = unsafe {
            let config = WKWebViewConfiguration::new(m);
            let web = WKWebView::initWithFrame_configuration(
                WKWebView::alloc(m),
                frame(0., 0., 600., 400.),
                &config,
            );
            web.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            web.setAllowsBackForwardNavigationGestures(true);
            web.setAllowsMagnification(true);
            web
        };
        root.addSubview(&web);
        let button = |tag, name, tip| {
            let b = NSButton::new(m);
            b.setButtonType(NSButtonType::MomentaryPushIn);
            b.setBordered(false);
            b.setTitle(&NSString::from_str(""));
            b.setImagePosition(NSCellImagePosition::ImageOnly);
            b.setFocusRingType(NSFocusRingType::None);
            b.setContentTintColor(Some(&NSColor::labelColor()));
            icon(&b, name, tip);
            wire(&b, &delegate, tag);
            root.addSubview(&b);
            b
        };
        let back = button(BACK, "chevron.left", "Go back  ⌘←");
        let forward = button(FORWARD, "chevron.right", "Go forward  ⌘→");
        let reload = button(RELOAD, "arrow.clockwise", "Reload  ⌘R");
        let external = button(EXTERNAL, "arrow.up.right.square", "Open in default browser");
        external.setEnabled(false);
        let address = NSTextField::new(m);
        address.setBezelStyle(NSTextFieldBezelStyle::RoundedBezel);
        address.setBezeled(true);
        address.setEditable(true);
        address.setSelectable(true);
        address.setFont(Some(&NSFont::systemFontOfSize(
            design::ty::BODY_SIZE.into(),
        )));
        address.setPlaceholderString(Some(&NSString::from_str("Search or enter an address")));
        address.setToolTip(Some(&NSString::from_str("Address and search  ⌘L")));
        wire(&address, &delegate, ENTER);
        root.addSubview(&address);
        let progress = NSBox::new(m);
        progress.setBoxType(NSBoxType::Custom);
        progress.setBorderWidth(0.);
        progress.setTitlePosition(NSTitlePosition::NoTitle);
        progress.setFillColor(&NSColor::systemBlueColor());
        progress.setHidden(true);
        root.addSubview(&progress);
        parent.addSubview(&root);
        let mut page = Self {
            root,
            web,
            address,
            back,
            forward,
            reload,
            external,
            progress,
            delegate,
            light: None,
            text: NSColor::labelColor(),
            danger: NSColor::systemRedColor(),
            loading: false,
            model: model.into(),
            observed: String::new(),
            sent: Vec::new(),
            last_frame: None,
            failure: None,
        };
        page.load(model);
        page
    }

    fn location(&self) -> Option<String> {
        // SAFETY: Owned WKWebView is queried only by main thread systems.
        unsafe { self.web.URL() }
            .and_then(|u| u.absoluteString())
            .map(|s| {
                if s.to_string() == "about:blank" {
                    String::new()
                } else {
                    s.to_string()
                }
            })
    }

    fn load(&mut self, text: &str) {
        self.failure = None;
        self.address.setTextColor(Some(&self.text));
        self.address
            .setToolTip(Some(&NSString::from_str("Address and search  ⌘L")));
        if text.is_empty() {
            self.address.setStringValue(&NSString::from_str(""));
            // SAFETY: Fixed bundled markup, without a bridge to the host.
            unsafe {
                self.web.loadHTMLString_baseURL(
                    &NSString::from_str(include_str!("browser/start.html")),
                    None,
                );
            }
            return;
        }
        match resolve(text) {
            Ok(url) => {
                let ns = NSString::from_str(url.as_str());
                let Some(target) = NSURL::URLWithString(&ns) else {
                    self.input_error("Invalid address");
                    return;
                };
                self.address.setStringValue(&ns);
                // SAFETY: Requests use validated schemes. Limit file access to exactly one regular file.
                unsafe {
                    if url.scheme() == "file" {
                        if !url.to_file_path().is_ok_and(|p| p.is_file()) {
                            self.input_error("This local file is unavailable");
                            return;
                        }
                        self.delegate
                            .ivars()
                            .file
                            .replace(Some(url.as_str().split('#').next().unwrap().into()));
                        self.web
                            .loadFileURL_allowingReadAccessToURL(&target, &target);
                    } else {
                        self.web.loadRequest(&NSURLRequest::requestWithURL(&target));
                    }
                }
            }
            Err(error) => self.input_error(error),
        }
    }

    fn input_error(&mut self, msg: &str) {
        self.error(msg);
        enqueue(Event::Failure(self.delegate.ivars().id, msg.into()));
    }

    fn error(&mut self, msg: &str) {
        self.failure = Some(self.address.stringValue().to_string());
        self.address.setTextColor(Some(&self.danger));
        self.address.setToolTip(Some(&NSString::from_str(msg)));
    }

    fn address(&self) {
        if let Some(window) = self.root.window() {
            window.makeFirstResponder(Some(&self.address));
            // SAFETY: Standard selectText: action on a visible field.
            unsafe {
                self.address.selectText(None);
            }
        }
    }

    fn action(&mut self, tag: isize) {
        // SAFETY: All controls are main-thread objects attached to this page.
        unsafe {
            match tag {
                BACK => {
                    self.web.goBack();
                }
                FORWARD => {
                    self.web.goForward();
                }
                RELOAD => {
                    if self.web.isLoading() {
                        self.web.stopLoading();
                    } else if let Some(url) = self.failure.take() {
                        self.load(&url);
                    } else {
                        self.web.reload();
                    }
                }
                ENTER => {
                    let text = self.address.stringValue().to_string();
                    if let Some(window) = self.root.window() {
                        window.makeFirstResponder(Some(&self.web));
                    }
                    self.load(text.trim());
                }
                REVERT_ADDRESS => {
                    self.failure = None;
                    self.address.setTextColor(Some(&self.text));
                    self.address
                        .setToolTip(Some(&NSString::from_str("Address and search  ⌘L")));
                    self.address
                        .setStringValue(&NSString::from_str(&self.observed));
                    if let Some(window) = self.root.window() {
                        window.makeFirstResponder(Some(&self.web));
                    }
                }
                EXTERNAL => {
                    if let Some(url) = self.web.URL()
                        && url
                            .scheme()
                            .is_some_and(|s| matches!(s.to_string().as_str(), "https" | "http"))
                    {
                        NSWorkspace::sharedWorkspace().openURL(&url);
                    }
                }
                _ => {}
            }
        }
    }

    fn apply_theme(&mut self, theme: &Theme, palette: &design::ThemeOverrides) {
        let color = |token| {
            let rgba = palette.resolve(theme, token).to_srgba();
            NSColor::colorWithSRGBRed_green_blue_alpha(
                rgba.red.into(),
                rgba.green.into(),
                rgba.blue.into(),
                rgba.alpha.into(),
            )
        };
        self.text = color(Tok::Text);
        self.danger = color(Tok::Danger);
        self.address.setTextColor(Some(if self.failure.is_some() {
            &self.danger
        } else {
            &self.text
        }));
        self.address.setBackgroundColor(Some(&color(Tok::Field)));
        self.address.setDrawsBackground(true);
        self.progress.setFillColor(&color(Tok::Accent));
        for button in [&self.back, &self.forward, &self.reload, &self.external] {
            button.setContentTintColor(Some(&color(Tok::Text2)));
        }
    }

    fn resize(&mut self, bounds: NSRect, light: bool) {
        if self.light != Some(light) {
            self.light = Some(light);
            // SAFETY: AppKit's immutable appearance constants.
            let name = unsafe {
                if light {
                    NSAppearanceNameAqua
                } else {
                    NSAppearanceNameDarkAqua
                }
            };
            self.root
                .setAppearance(NSAppearance::appearanceNamed(name).as_deref());
        }
        if self.last_frame == Some(bounds) {
            return;
        }
        self.last_frame = Some(bounds);
        self.root.setFrame(bounds);
        let width = bounds.size.width;
        let height = bounds.size.height;
        let bar_y = height - 32.;
        let show_history = width > 230.;
        let show_external = width > 325.;
        self.back.setHidden(!show_history);
        self.forward.setHidden(!show_history);
        self.external.setHidden(!show_external);
        self.back.setFrame(frame(5., bar_y, 26., 26.));
        self.forward.setFrame(frame(31., bar_y, 26., 26.));
        let x = if show_history { 57. } else { 5. };
        self.reload.setFrame(frame(x, bar_y, 26., 26.));
        self.address.setFrame(frame(
            x + 31.,
            bar_y + 1.,
            width - x - if show_external { 69. } else { 38. },
            24.,
        ));
        self.external.setFrame(frame(width - 33., bar_y, 26., 26.));
        self.web.setFrame(frame(0., 0., width, height - 38.));
    }

    fn refresh(&mut self, model: &str) -> Option<String> {
        // Do not reload or truncate WebKit history when the host acknowledges
        // a local navigation. Multiple changes can arrive in one snapshot.
        if model != self.model {
            self.model = model.into();
            if let Some(i) = self.sent.iter().position(|u| u == model) {
                self.sent.drain(..=i);
            } else {
                self.sent.clear();
                self.load(model);
            }
        }
        // SAFETY: Polling WebKit from AppKit's main thread avoids cross-thread observations.
        unsafe {
            let loading = self.web.isLoading();
            if loading != self.loading {
                self.loading = loading;
                if loading {
                    icon(&self.reload, "xmark", "Stop loading");
                    self.failure = None;
                } else {
                    icon(&self.reload, "arrow.clockwise", "Reload  ⌘R");
                }
                self.progress.setHidden(!loading);
            }
            if loading {
                let size = self.root.frame().size;
                self.progress.setFrame(frame(
                    0.,
                    size.height - 38.,
                    size.width * self.web.estimatedProgress(),
                    2.,
                ));
            }
            if self.back.isEnabled() != self.web.canGoBack() {
                self.back.setEnabled(self.web.canGoBack());
            }
            if self.forward.isEnabled() != self.web.canGoForward() {
                self.forward.setEnabled(self.web.canGoForward());
            }
        }
        // A new WKWebView has no location before the first navigation.
        let url = self.location()?;
        if self.failure.is_none() && url != self.observed {
            self.observed = url.clone();
            if self.address.currentEditor().is_none() {
                self.address.setStringValue(&NSString::from_str(&url));
            }
            self.external
                .setEnabled(url.starts_with("https://") || url.starts_with("http://"));
            self.address
                .setToolTip(Some(&NSString::from_str("Address and search  ⌘L")));
            self.address.setTextColor(Some(&self.text));
        }
        if self.loading || self.failure.is_some() {
            return None;
        }
        if self.sent.last().map(String::as_str).unwrap_or(model) == url {
            return None;
        }
        self.sent.push(url.clone());
        Some(url)
    }
}
impl Drop for Page {
    fn drop(&mut self) {
        // SAFETY: AppKit lifetime is limited to this non-send resource. Unhook
        // weak delegates before releasing the last reference to the target.
        unsafe {
            self.web.setNavigationDelegate(None);
            self.web.stopLoading();
        }
        self.root.removeFromSuperview();
    }
}

#[derive(Default)]
struct Browsers {
    bindings: std::collections::BTreeMap<String, String>,
    shortcuts: std::rc::Rc<Vec<String>>,
    pages: HashMap<Id, Page>,
    monitor: Option<Retained<AnyObject>>,
}
impl Drop for Browsers {
    fn drop(&mut self) {
        if let Some(monitor) = self.monitor.take() {
            // SAFETY: Each successful registration is removed once by its owner.
            unsafe {
                NSEvent::removeMonitor(&monitor);
            }
        }
        ROUTE.with_borrow_mut(|r| *r = Route::default());
    }
}

pub(super) fn navigate(id: Id, motion: vim::Motion, _count: usize) {
    use vim::Motion::*;
    match motion {
        Back => enqueue(Event::Button(id, BACK)),
        Forward => enqueue(Event::Button(id, FORWARD)),
        Reload => enqueue(Event::Button(id, RELOAD)),
        Open => focus_address(),
        _ => {}
    }
}
fn shortcut(code: u16) -> Option<KeyCode> {
    use KeyCode::*;
    Some(match code {
        0 => KeyA,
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

fn monitor(event: &NSEvent) -> bool {
    let Some(m) = MainThreadMarker::new() else {
        return false;
    };
    let active = ROUTE.with_borrow(|r| {
        if event.windowNumber() != r.window {
            return None;
        }
        if event.r#type() == NSEventType::LeftMouseDown {
            let at = event.locationInWindow();
            if let Some((id, _)) = r.visible.iter().find(|(_, rect)| {
                at.x >= rect.origin.x
                    && at.y >= rect.origin.y
                    && at.x < rect.origin.x + rect.size.width
                    && at.y < rect.origin.y + rect.size.height
            }) {
                enqueue(Event::Activate(*id));
            }
            return None;
        }
        r.active
    });
    let Some(id) = active else { return false };
    let mods = event.modifierFlags();
    let code = event.keyCode();
    let cmd = mods.contains(Mods::Command);
    let shift = mods.contains(Mods::Shift);
    let ctrl = mods.contains(Mods::Control);
    let alt = mods.contains(Mods::Option);
    if code == 41 && ctrl && !cmd && !alt && ROUTE.with_borrow(|r| r.vim) {
        if !event.isARepeat() {
            enqueue(Event::ToggleVim(id));
        }
        return true;
    }
    if code == 53 && !cmd && !ctrl && !alt && ROUTE.with_borrow(|r| r.editing) {
        enqueue(Event::Button(id, REVERT_ADDRESS));
        return true;
    }
    if cmd && !ctrl && !alt {
        let selector = match code {
            0 if !shift => Some(sel!(selectAll:)),
            8 if !shift => Some(sel!(copy:)),
            9 => Some(sel!(paste:)),
            7 => Some(sel!(cut:)),
            6 => Some(if shift { sel!(redo:) } else { sel!(undo:) }),
            _ => None,
        };
        if let Some(action) = selector {
            // SAFETY: Standard editing actions dispatched to the first responder.
            return unsafe {
                NSApplication::sharedApplication(m).sendAction_to_from(action, None, None)
            };
        }
        match code {
            37 => {
                focus_address();
                return true;
            }
            15 => {
                enqueue(Event::Button(id, RELOAD));
                return true;
            }
            _ => {}
        }
    }
    let Some(key) = shortcut(code) else {
        return false;
    };
    if matches!(key, KeyCode::ArrowLeft | KeyCode::ArrowRight) {
        // Preserve normal text editing with Command+Left/Right in the address field.
        if cmd && !ctrl && !shift && !alt {
            if ROUTE.with_borrow(|r| r.editing) {
                return false;
            }
            enqueue(Event::Button(id, if code == 123 { BACK } else { FORWARD }));
            return true;
        }
    }
    if !cmd && !ctrl && !alt {
        return false;
    }
    let Some(chord) = preferences::chord(key, cmd, ctrl, shift, alt) else {
        return false;
    };
    if ROUTE.with_borrow(|r| r.shortcuts.contains(&chord))
        || chord
            .strip_prefix('⌘')
            .is_some_and(|s| s.parse::<u8>().is_ok())
    {
        if !event.isARepeat() {
            enqueue(Event::Shortcut(key, mods))
        }
        return true;
    }
    false
}

fn events(
    mut pages: NonSendMut<Browsers>,
    mut v: ResMut<View>,
    mut port: ResMut<Port>,
    mut exit: MessageWriter<AppExit>,
) {
    let events = EVENTS.with_borrow_mut(std::mem::take);
    for e in events {
        match e {
            Event::ToggleVim(id) if id == v.active() && v.overlay.is_none() => vim::toggle(&mut v),
            Event::Activate(id) if v.overlay.is_none() && v.active() != id => {
                v.select(id);
                let project = v.project;
                v.request(&mut port, Command::Remember(project, id));
            }
            Event::Shortcut(key, mods) if v.overlay.is_none() => {
                if let Some(action) = input::shortcut(
                    &v,
                    key,
                    mods.contains(Mods::Command),
                    mods.contains(Mods::Control),
                    mods.contains(Mods::Shift),
                    mods.contains(Mods::Option),
                ) {
                    v.act(action, &mut port, &mut exit);
                    v.restore = true;
                }
            }
            Event::Button(id, tag) => {
                if let Some(page) = pages.pages.get_mut(&id) {
                    page.action(tag)
                }
            }
            Event::Failure(id, msg) => {
                if let Some(page) = pages.pages.get_mut(&id) {
                    page.error(&msg);
                    if v.active() == id {
                        v.error(msg)
                    }
                }
            }
            _ => {}
        }
    }
}

fn layout(
    mut browsers: NonSendMut<Browsers>,
    host_pages: Res<host_browser::Pages>,
    theme: Res<Theme>,
    palette: Res<design::ThemeOverrides>,
    mut v: ResMut<View>,
    mut port: ResMut<Port>,
    window: Single<(&Window, &RawHandleWrapper), With<PrimaryWindow>>,
) {
    let Some(marker) = MainThreadMarker::new() else {
        return;
    };
    let (w, handle) = *window;
    let RawWindowHandle::AppKit(raw) = handle.get_window_handle() else {
        return;
    };
    // SAFETY: RawHandleWrapper is read on the main thread while winit owns
    // this live window. The borrowed view never escapes the system.
    let parent = unsafe { raw.ns_view.cast::<NSView>().as_ref() };
    let Some(native) = parent.window() else {
        return;
    };
    let mut route = Route {
        window: native.windowNumber(),
        ..Default::default()
    };
    let before = ROUTE.with_borrow(|r| r.active);
    let active = v.active();
    let mut changes = vec![];
    let mut titles = HashMap::new();
    let mut page_info = HashMap::new();
    let focus_requested = ADDRESS.take();
    let ws = &v.state.workspace;
    // Let WebKit handle every key that isn't an active Cormac shortcut.
    if browsers.shortcuts.is_empty() || browsers.bindings != ws.settings.preferences.bindings {
        browsers
            .bindings
            .clone_from(&ws.settings.preferences.bindings);
        let mut keys = menus::catalog(&v)
            .into_iter()
            .filter(|(_, _, a)| !matches!(a, Action::TerminalTask(_)))
            .map(|(name, default, _)| preferences::binding(&v, name, default).to_owned())
            .collect::<Vec<_>>();
        for (primary, alias) in [("⌥⌘F", "⇧⌘F"), ("⌘?", "⌘/")] {
            if keys.iter().any(|k| k == primary) {
                keys.push(alias.into())
            }
        }
        browsers.shortcuts = std::rc::Rc::new(keys);
    }
    route.shortcuts = browsers.shortcuts.clone();
    browsers.pages.retain(|id, _| {
        matches!(
            ws.pane(*id)
                .filter(|p| !use_host_browser(p))
                .and_then(|p| p.content.as_ref()),
            Some(PaneContent::Browser(_))
        )
    });
    for p in ws.projects.iter().flat_map(|p| p.panes()) {
        if use_host_browser(p) {
            continue;
        }
        let Some(PaneContent::Browser(model)) = &p.content else {
            continue;
        };
        let shown = v
            .positions
            .get(&p.id)
            .filter(|r| w.visible && v.overlay.is_none() && r.width() > 80. && r.height() > 52.);
        if shown.is_none() && !browsers.pages.contains_key(&p.id) {
            continue;
        }
        let page = browsers
            .pages
            .entry(p.id)
            .or_insert_with(|| Page::new(marker, parent, p.id, model));
        if page.light.is_none() || theme.is_changed() || palette.is_changed() {
            page.apply_theme(&theme, &palette);
        }
        if let Some(r) = shown {
            let y = if parent.isFlipped() {
                r.min.y as f64
            } else {
                parent.bounds().size.height - r.max.y as f64
            };
            let bounds = frame(r.min.x as f64, y, r.width() as f64, r.height() as f64);
            page.resize(bounds, ws.settings.light);
            if page.root.isHidden() {
                page.root.setHidden(false);
            }
            route
                .visible
                .push((p.id, parent.convertRect_toView(bounds, None)));
            if active == p.id && !vim::active(&v) {
                route.vim = ws.settings.preferences.vim;
                route.active = Some(p.id);
                if focus_requested
                    || (before != route.active && model.is_empty() && page.observed.is_empty())
                {
                    page.address();
                } else if before != route.active && page.address.currentEditor().is_none() {
                    native.makeFirstResponder(Some(&page.web));
                }
                route.editing = page.address.currentEditor().is_some();
            }
        } else if !page.root.isHidden() {
            page.root.setHidden(true);
        }
        if let Some(url) = page.refresh(model) {
            changes.push((p.id, url));
        }
        // Keep document titles in this client. Only the URL is persisted.
        // SAFETY: As in Page::refresh, the retained page is read on the main thread.
        if !page.observed.is_empty()
            && let Some(title) = unsafe { page.web.title() }
        {
            let title = title.to_string();
            let title = title.trim();
            if !title.is_empty() {
                titles.insert(
                    p.id,
                    title
                        .chars()
                        .filter(|c| !c.is_control())
                        .take(160)
                        .collect(),
                );
            }
        }
        // SAFETY: Only read properties of the live WKWebView on the main thread.
        unsafe {
            page_info.insert(
                p.id,
                cormac_core::DesktopPage {
                    title: titles.get(&p.id).cloned().unwrap_or_default(),
                    loading: page.web.isLoading(),
                    back: page.web.canGoBack(),
                    forward: page.web.canGoForward(),
                },
            );
        }
    }
    for (id, info) in host_pages.metadata() {
        if !info.title.is_empty() {
            titles.insert(id, info.title.clone());
        }
        page_info.insert(id, info);
    }
    port.0.desktop_pages(page_info);
    if route.active.is_none() && before.is_some() {
        native.makeFirstResponder(Some(parent));
    }
    if browsers.monitor.is_none() && !browsers.pages.is_empty() {
        let block = RcBlock::new(|ptr: NonNull<NSEvent>| {
            // SAFETY: NSEvent objects remain alive throughout this synchronous handler.
            if monitor(unsafe { ptr.as_ref() }) {
                std::ptr::null_mut()
            } else {
                ptr.as_ptr()
            }
        });
        // SAFETY: AppKit copies the block, and cleanup happens on the same thread.
        browsers.monitor = unsafe {
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(
                NSEventMask::KeyDown | NSEventMask::LeftMouseDown,
                &block,
            )
        };
    }
    ROUTE.with_borrow_mut(|r| *r = route);
    if titles != v.page_titles {
        v.page_titles = titles;
        v.dirty = true;
    }
    for (id, url) in changes {
        v.request(&mut port, Command::Navigate(id, PaneContent::Browser(url)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn address_or_search() {
        assert_eq!(
            resolve(" localhost:4321/abc ").unwrap().as_str(),
            "http://localhost:4321/abc"
        );
        assert_eq!(
            resolve("127.0.0.1:8080").unwrap().as_str(),
            "http://127.0.0.1:8080/"
        );
        assert_eq!(
            resolve("example.org").unwrap().as_str(),
            "https://example.org/"
        );
        assert_eq!(
            resolve("/tmp/a b.html").unwrap().as_str(),
            "file:///tmp/a%20b.html"
        );
        assert_eq!(
            resolve("two & words").unwrap().as_str(),
            "https://duckduckgo.com/?q=two+%26+words"
        );
        assert!(resolve("javascript:alert(1)").is_err());
        assert!(resolve("https://user:pass@example.org/").is_err());
    }

    #[test]
    fn restrict_navigation_to_documents_the_user_selected() {
        let delegate = DelegateState {
            id: 1,
            file: RefCell::new(Some("file:///tmp/index.html".into())),
        };
        let allowed =
            |url, history, frame| delegate.allows(&Url::parse(url).unwrap(), history, frame);
        assert!(allowed("https://example.org", false, false));
        assert!(allowed("file:///tmp/index.html#chapter", false, false));
        assert!(!allowed("file:///tmp/other.html", false, false));
        assert!(!allowed("file:///tmp/other.html", false, true));
        assert!(allowed("file:///tmp/other.html", true, false));
        assert!(!allowed("data:text/html,test", false, false));
        assert!(!allowed("javascript:alert(1)", false, false));
        assert!(resolve("file://remote/dir").is_err());
    }
}

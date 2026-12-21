//! Route AppKit menu actions through the same command handlers as the palette.
use super::*;
use objc2::rc::Retained;
use objc2::{MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSApplication, NSMenu, NSMenuItem};
use objc2_foundation::{MainThreadMarker, NSObject, NSString};
use std::cell::RefCell;
use std::collections::VecDeque;

thread_local! {
    static UPDATER: RefCell<Option<Retained<NSObject>>> = const {RefCell::new(None)};
    static TARGET:RefCell<Option<Retained<MenuTarget>>>=const {RefCell::new(None)};
    static QUEUE:RefCell<VecDeque<isize>>=const {RefCell::new(VecDeque::new())};
}

define_class!(
    // SAFETY: NSObject subclass with no ivars or custom destruction, used only on the main thread.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    struct MenuTarget;
    impl MenuTarget{
        #[unsafe(method(cormacMenuItem:))]
        fn invoke(&self,sender:&NSMenuItem){
            QUEUE.with_borrow_mut(|q|q.push_back(sender.tag()));
        }
    }
);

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

fn install(app: &NSApplication, marker: MainThreadMarker) {
    let Some(bar) = app.mainMenu() else { return };
    // SAFETY: Standard NSObject initializer. The thread-local strong reference
    // outlives the non-owning menu item targets.
    let target: Retained<MenuTarget> = unsafe { msg_send![MenuTarget::alloc(marker), init] };
    let connect = |item: &NSMenuItem, tag: isize| {
        item.setTag(tag);
        // SAFETY: Only NSMenuItem sends this action to the main-thread target.
        unsafe {
            item.setTarget(Some(&target));
            item.setAction(Some(sel!(cormacMenuItem:)));
        }
    };
    if let Some(menu) = bar.itemAtIndex(0).and_then(|i| i.submenu()) {
        updates(&menu, marker);
        for item in menu.itemArray().iter() {
            if item.action() == Some(sel!(terminate:)) {
                connect(&item, -1);
            }
        }
    }
    let item = NSMenuItem::new(marker);
    let menu = NSMenu::initWithTitle(NSMenu::alloc(marker), &NSString::from_str("Workspace"));
    for (index, (name, _, _)) in menus::commands(&View::default()).iter().enumerate() {
        if matches!(name.as_str(), "Quit Cormac") {
            continue;
        }
        let entry = NSMenuItem::new(marker);
        entry.setTitle(&NSString::from_str(name));
        connect(&entry, index as isize);
        menu.addItem(&entry);
    }
    item.setSubmenu(Some(&menu));
    bar.addItem(&item);
    TARGET.with_borrow_mut(|value| *value = Some(target));
}
pub fn menu(
    _main: bevy::ecs::system::NonSendMarker,
    mut v: ResMut<View>,
    mut port: ResMut<Port>,
    mut exit: MessageWriter<AppExit>,
    mut window: Single<&mut Window>,
) {
    let Some(marker) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(marker);
    if TARGET.with_borrow(|value| value.is_none()) {
        install(&app, marker)
    }
    if window.visible == app.isHidden() {
        window.visible = !app.isHidden();
        v.focus = true;
    }
    while let Some(tag) = QUEUE.with_borrow_mut(|q| q.pop_front()) {
        v.close();
        if tag < 0 {
            exit.write(AppExit::Success);
        } else if let Some((_, _, a)) = menus::commands(&v).get(tag as usize) {
            v.act(a.clone(), &mut port, &mut exit)
        }
    }
}

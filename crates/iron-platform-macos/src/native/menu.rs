//! `NSMenu` of the system bar: the app's menus go in after the
//! application menu (which winit creates) and before the default Window menu.

use crate::labels::window_menu_labels_for;
use crate::menu::key_equivalent;
use crate::native::panels::preferred_language;
use iron_platform::{MenuActionFn, NativeCheck, NativeMenu, NativeMenuItem};
use objc2::rc::Retained;
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSControlStateValueOff, NSControlStateValueOn, NSEventModifierFlags, NSMenu,
    NSMenuItem,
};
use objc2_foundation::NSString;
use std::cell::RefCell;

const OFF_MAIN: &str = "the menu bar can only change on the main thread";

/// Item ids, in tag order, and the target of the activations.
struct TargetIvars {
    ids: Vec<String>,
    on_action: MenuActionFn,
}

define_class!(
    // SAFETY: NSObject has no requirements for subclasses; the ivars do not
    // hold Objective-C objects and the class does not implement Drop.
    #[unsafe(super(objc2::runtime::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "IronPlatformMenuTarget"]
    #[ivars = TargetIvars]
    struct MenuTarget;

    impl MenuTarget {
        #[unsafe(method(activate:))]
        fn activate(&self, sender: Option<&NSMenuItem>) {
            let Some(sender) = sender else { return };
            let ivars = self.ivars();
            if let Some(id) = usize::try_from(sender.tag())
                .ok()
                .and_then(|tag| ivars.ids.get(tag))
            {
                (ivars.on_action)(id);
            }
        }
    }
);

/// What is installed. Only the main thread touches this.
#[derive(Default)]
struct Installed {
    /// Top-level items with the app's menus.
    items: Vec<Retained<NSMenuItem>>,
    /// Target of the items: `NSMenuItem` does not retain the target.
    target: Option<Retained<MenuTarget>>,
    /// Window menu, created on first installation and kept afterwards.
    window: Option<Retained<NSMenuItem>>,
}

iron_thread_store::thread_store! {
    static INSTALLED: RefCell<Installed> = RefCell::default();
}

fn ns(text: &str) -> Retained<NSString> {
    NSString::from_str(text)
}

/// Ids of the action items, in the order in which [`Builder`] assigns the tags.
fn collect_ids(items: &[NativeMenuItem], ids: &mut Vec<String>) {
    for item in items {
        match item {
            NativeMenuItem::Action { id, .. } => ids.push(id.clone()),
            NativeMenuItem::Submenu { items, .. } => collect_ids(items, ids),
            NativeMenuItem::Separator => {}
        }
    }
}

struct Builder<'a> {
    mtm: MainThreadMarker,
    target: &'a MenuTarget,
    next_tag: isize,
}

impl Builder<'_> {
    fn menu(&mut self, title: &str, items: &[NativeMenuItem]) -> Retained<NSMenu> {
        let menu = NSMenu::initWithTitle(NSMenu::alloc(self.mtm), &ns(title));
        menu.setAutoenablesItems(false);
        for item in items {
            menu.addItem(&self.item(item));
        }
        menu
    }

    fn item(&mut self, item: &NativeMenuItem) -> Retained<NSMenuItem> {
        match item {
            NativeMenuItem::Action {
                label,
                shortcut,
                enabled,
                check,
                ..
            } => {
                let (key, mask) = shortcut
                    .as_ref()
                    .and_then(key_equivalent)
                    .unwrap_or_default();
                // SAFETY: `activate:` exists on the target and receives the item; the target
                // stays retained in `INSTALLED` while the item is in the menu.
                let menu_item = unsafe {
                    let menu_item = NSMenuItem::initWithTitle_action_keyEquivalent(
                        NSMenuItem::alloc(self.mtm),
                        &ns(label),
                        Some(sel!(activate:)),
                        &ns(&key),
                    );
                    menu_item.setTarget(Some(self.target));
                    menu_item
                };
                menu_item.setKeyEquivalentModifierMask(NSEventModifierFlags(mask));
                menu_item.setTag(self.next_tag);
                self.next_tag += 1;
                menu_item.setEnabled(*enabled);
                match check {
                    NativeCheck::None => {}
                    NativeCheck::Check(on) | NativeCheck::Radio(on) => {
                        let state = if *on {
                            NSControlStateValueOn
                        } else {
                            NSControlStateValueOff
                        };
                        menu_item.setState(state);
                    }
                }
                menu_item
            }
            NativeMenuItem::Submenu {
                label,
                enabled,
                items,
            } => self.top(label, *enabled, items),
            NativeMenuItem::Separator => NSMenuItem::separatorItem(self.mtm),
        }
    }

    fn top(
        &mut self,
        label: &str,
        enabled: bool,
        items: &[NativeMenuItem],
    ) -> Retained<NSMenuItem> {
        let item = NSMenuItem::new(self.mtm);
        item.setTitle(&ns(label));
        item.setSubmenu(Some(&self.menu(label, items)));
        item.setEnabled(enabled);
        item
    }
}

/// Bar menu; winit creates one at app start, otherwise it is created here.
fn main_menu(app: &NSApplication, mtm: MainThreadMarker) -> Retained<NSMenu> {
    match app.mainMenu() {
        Some(menu) => menu,
        None => {
            let menu = NSMenu::new(mtm);
            app.setMainMenu(Some(&menu));
            menu
        }
    }
}

/// Default Window menu: Minimize ⌘M, Zoom and Close ⌘W, through the
/// `NSWindow` selectors in the responder chain.
fn window_menu(app: &NSApplication, mtm: MainThreadMarker) -> Retained<NSMenuItem> {
    let labels = window_menu_labels_for(&preferred_language());
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &ns(labels.menu));
    for (title, action, key) in [
        (labels.minimize, sel!(performMiniaturize:), "m"),
        (labels.zoom, sel!(performZoom:), ""),
        (labels.close, sel!(performClose:), "w"),
    ] {
        // SAFETY: standard NSWindow selectors; with no target, the action goes to the
        // main window through the responder chain.
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &ns(title),
                Some(action),
                &ns(key),
            )
        };
        menu.addItem(&item);
    }
    let item = NSMenuItem::new(mtm);
    item.setTitle(&ns(labels.menu));
    item.setSubmenu(Some(&menu));
    app.setWindowsMenu(Some(&menu));
    item
}

fn remove_installed(main: &NSMenu, installed: &mut Installed) {
    for item in installed.items.drain(..) {
        if main.indexOfItem(&item) >= 0 {
            main.removeItem(&item);
        }
    }
    installed.target = None;
}

/// Replaces the app's menus with the given data.
pub(crate) fn install(menus: &[NativeMenu], on_action: MenuActionFn) -> Result<(), &'static str> {
    let mtm = MainThreadMarker::new().ok_or(OFF_MAIN)?;
    let app = NSApplication::sharedApplication(mtm);
    let main = main_menu(&app, mtm);
    // Without this, a disabled top-level menu becomes enabled again.
    main.setAutoenablesItems(false);
    let mut ids = Vec::new();
    for menu in menus {
        collect_ids(&menu.items, &mut ids);
    }
    let target = MenuTarget::alloc(mtm).set_ivars(TargetIvars { ids, on_action });
    // SAFETY: `init` is NSObject's designated initializer.
    let target: Retained<MenuTarget> = unsafe { msg_send![super(target), init] };
    INSTALLED.with_borrow_mut(|installed| {
        remove_installed(&main, installed);
        let mut builder = Builder {
            mtm,
            target: &target,
            next_tag: 0,
        };
        // Before the Window menu; the first time, at the end (after the
        // application menu), and the Window menu comes right after.
        let first = match &installed.window {
            Some(window) if main.indexOfItem(window) >= 0 => main.indexOfItem(window),
            _ => main.numberOfItems(),
        };
        for (at, menu) in (first..).zip(menus) {
            let item = builder.top(&menu.label, menu.enabled, &menu.items);
            main.insertItem_atIndex(&item, at);
            installed.items.push(item);
        }
        let window = installed
            .window
            .get_or_insert_with(|| window_menu(&app, mtm));
        if main.indexOfItem(window) < 0 {
            main.addItem(window);
        }
        installed.target = Some(target);
    });
    Ok(())
}

/// Removes the app's menus; the application menu and the Window menu remain.
pub(crate) fn clear() -> Result<(), &'static str> {
    let mtm = MainThreadMarker::new().ok_or(OFF_MAIN)?;
    let app = NSApplication::sharedApplication(mtm);
    let main = main_menu(&app, mtm);
    INSTALLED.with_borrow_mut(|installed| remove_installed(&main, installed));
    Ok(())
}

/// State of an item, for the live test.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ItemProbe {
    pub(crate) enabled: bool,
    pub(crate) on: bool,
}

/// Menu that contains the item at the title path, and its index.
fn locate(path: &[&str]) -> Option<(Retained<NSMenu>, isize)> {
    let mtm = MainThreadMarker::new()?;
    let mut menu = NSApplication::sharedApplication(mtm).mainMenu()?;
    let (last, parents) = path.split_last()?;
    for title in parents {
        menu = menu.itemWithTitle(&ns(title))?.submenu()?;
    }
    let index = menu.indexOfItemWithTitle(&ns(last));
    (index >= 0).then_some((menu, index))
}

/// Titles at the top of the bar.
pub(crate) fn top_titles() -> Vec<String> {
    let Some(mtm) = MainThreadMarker::new() else {
        return Vec::new();
    };
    let Some(menu) = NSApplication::sharedApplication(mtm).mainMenu() else {
        return Vec::new();
    };
    menu.itemArray()
        .iter()
        .map(|item| item.title().to_string())
        .collect()
}

/// Enabled and checked, by title path.
pub(crate) fn probe(path: &[&str]) -> Option<ItemProbe> {
    let (menu, index) = locate(path)?;
    let item = menu.itemAtIndex(index)?;
    let on = item.state() == NSControlStateValueOn;
    Some(ItemProbe {
        enabled: item.isEnabled(),
        on,
    })
}

/// Triggers the item like a menu click.
pub(crate) fn perform(path: &[&str]) -> bool {
    match locate(path) {
        Some((menu, index)) => {
            menu.performActionForItemAtIndex(index);
            true
        }
        None => false,
    }
}

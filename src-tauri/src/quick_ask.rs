//! Quick ask: a shortcut that opens a small box over any app, to message someone on the team. The box is the app's
//! own page in a second window (`?window=quick-ask`). Settings > General turns it on. Mac and Windows only: on Linux,
//! Wayland never passes the shortcut on, and X11 leaves the keyboard with the app underneath.

use crate::error::{AppError, Result};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_global_shortcut::{Error, GlobalShortcutExt, ShortcutState};

/// Not Ctrl+Shift+I on Windows: that opens the developer tools in every browser. Settings names these keys too.
const SHORTCUT: &str = if cfg!(target_os = "macos") { "Cmd+Shift+I" } else { "Alt+Shift+I" };

/// The box's window.
pub const WINDOW: &str = "quick-ask";

/// Matches the shortcut and the box to the setting, or says why it can't.
pub fn apply(app: &AppHandle, on: bool) -> Result<()> {
    if cfg!(target_os = "linux") || on == app.global_shortcut().is_registered(SHORTCUT) {
        return Ok(());
    }
    let done = if on { turn_on(app) } else { app.global_shortcut().unregister(SHORTCUT) };
    done.map_err(|e| match e {
        Error::GlobalHotkey(_) if on => AppError::conflict(format!("another app already uses {SHORTCUT}")),
        e => AppError::internal(format!("quick ask: {e}")),
    })
}

/// The box is made here, hidden, and not at the first press: on Windows, making a window inside an event handler can
/// hang the app. It then stays until the app quits: closing a window that was turned into a panel crashes a Mac app.
fn turn_on(app: &AppHandle) -> std::result::Result<(), Error> {
    if app.get_webview_window(WINDOW).is_none() {
        make_box(app)?;
    }
    app.global_shortcut().on_shortcut(SHORTCUT, |app, _, event| {
        if event.state() == ShortcutState::Pressed {
            toggle(app);
        }
    })
}

fn make_box(app: &AppHandle) -> tauri::Result<()> {
    WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::App("index.html?window=quick-ask".into()))
        .title("Quick ask")
        .inner_size(560.0, 260.0)
        .resizable(false)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible_on_all_workspaces(true)
        .visible(false)
        .build()?;
    #[cfg(target_os = "macos")]
    mac::make_panel(app)?;
    Ok(())
}

fn toggle(app: &AppHandle) {
    let Some(w) = app.get_webview_window(WINDOW) else { return };
    if w.is_visible().unwrap_or(false) {
        let _ = w.hide();
        return;
    }
    let _ = w.center();
    let _ = w.show();
    // A Mac's panel has the keyboard once it shows, and this would bring OmegaStar's other windows forward too.
    #[cfg(not(target_os = "macos"))]
    let _ = w.set_focus();
}

/// On a Mac only a panel opens over an app in full screen, and takes the keyboard while that app stays in front. Tauri
/// can't make one, so the box's window is turned into one.
#[cfg(target_os = "macos")]
mod mac {
    use objc2::runtime::AnyObject;
    use objc2::{define_class, msg_send, sel, ClassType};
    use objc2_app_kit::{NSPanel, NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask};
    use tauri::{AppHandle, Manager};

    define_class!(
        #[unsafe(super(NSPanel))]
        #[name = "OmegaStarQuickAsk"]
        struct Panel;

        impl Panel {
            /// Without a title bar, a panel takes no typing unless it says so.
            #[unsafe(method(canBecomeKeyWindow))]
            fn can_become_key(&self) -> bool {
                true
            }
        }
    );

    pub fn make_panel(app: &AppHandle) -> tauri::Result<()> {
        let Some(w) = app.get_webview_window(super::WINDOW) else { return Ok(()) };
        w.with_webview(|w| {
            // SAFETY: Tauri's live window, on the main thread, where it runs this.
            let w = unsafe { &*w.ns_window().cast::<NSWindow>() };
            // SAFETY: a panel is a window with no fields of its own, and `Panel` adds none.
            unsafe { AnyObject::set_class(w, Panel::class()) };
            w.setStyleMask(w.styleMask() | NSWindowStyleMask::NonactivatingPanel);
            w.setCollectionBehavior(w.collectionBehavior() | NSWindowCollectionBehavior::FullScreenAuxiliary);
            // The style alone still lets a click in the box bring OmegaStar forward, and no public call stops that.
            if w.class().responds_to(sel!(_setPreventsActivation:)) {
                // SAFETY: the window has the method, and it takes one BOOL.
                let () = unsafe { msg_send![w, _setPreventsActivation: true] };
            }
        })
    }
}

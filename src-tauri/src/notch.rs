//! macOS: find the camera notch and sit the island window over it.
//!
//! The window keeps its fixed size (640×800 pt) and is centred on the notch
//! with its top edge flush with the top of the built-in screen, above the
//! menu bar. The frontend draws the island so it grows out of the notch.
//!
//! No notched screen (lid closed, external monitor only) → the window hides.
//! It's re-placed straight away on wake from sleep and whenever displays
//! change (plugged in, unplugged, resolution / "More Space" scaling), with a
//! slow poll as a safety net.
//! On other platforms `notch_info` just reports "no notch".

use std::sync::{Arc, Mutex};

use serde::Serialize;

/// The notch, in points (CSS pixels). `present` is false when there is none.
#[derive(Debug, Serialize, Clone, Copy, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Notch {
    pub present: bool,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Default)]
pub struct NotchState(pub Arc<Mutex<Notch>>);

#[tauri::command]
pub fn notch_info(state: tauri::State<NotchState>) -> Notch {
    state.0.lock().map(|n| *n).unwrap_or_default()
}

#[cfg(target_os = "macos")]
pub use imp::{place, watch};

#[cfg(target_os = "macos")]
mod imp {
    use super::{Notch, NotchState};
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSScreen, NSWindow, NSWindowCollectionBehavior};
    use objc2_foundation::{NSPoint, NSRect, NSSize};
    use std::time::Duration;
    use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

    /// Above the menu bar (kCGMainMenuWindowLevel = 24) and the status bar
    /// (25), below pop-up menus (101) so menu-bar menus still open over it.
    const LEVEL: isize = 27;

    struct Found {
        notch: Notch,
        /// Window frame in Cocoa screen coordinates (bottom-left origin).
        frame: NSRect,
    }

    fn find(mtm: MainThreadMarker, win_w: f64, win_h: f64) -> Option<Found> {
        for screen in NSScreen::screens(mtm).iter() {
            let top = screen.safeAreaInsets().top;
            if top <= 0.0 {
                continue; // no notch: an external monitor, or an older Mac
            }
            let f = screen.frame();
            let left = screen.auxiliaryTopLeftArea();
            let right = screen.auxiliaryTopRightArea();
            let notch_w = f.size.width - left.size.width - right.size.width;
            if notch_w <= 0.0 || left.size.width <= 0.0 {
                continue;
            }
            let centre_x = f.origin.x + left.size.width + notch_w / 2.0;
            let frame = NSRect::new(
                NSPoint::new((centre_x - win_w / 2.0).round(), f.origin.y + f.size.height - win_h),
                NSSize::new(win_w, win_h),
            );
            return Some(Found { notch: Notch { present: true, width: notch_w, height: top }, frame });
        }
        None
    }

    fn ns_window(win: &WebviewWindow) -> Option<&NSWindow> {
        let ptr = win.ns_window().ok()?;
        // SAFETY: Tauri hands out the live NSWindow pointer for this window;
        // we only use it on the main thread while the window exists.
        Some(unsafe { &*(ptr as *const NSWindow) })
    }

    /// Positions the window over the notch (or hides it). Main thread only.
    pub fn place(app: &AppHandle, win: &WebviewWindow) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let Some(nsw) = ns_window(win) else { return };
        let size = nsw.frame().size;
        let found = find(mtm, size.width, size.height);
        let notch = found.as_ref().map(|f| f.notch).unwrap_or_default();

        nsw.setLevel(LEVEL);
        nsw.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        nsw.setHasShadow(false);

        match found {
            Some(f) => {
                let cur = nsw.frame();
                if cur.origin.x != f.frame.origin.x || cur.origin.y != f.frame.origin.y {
                    nsw.setFrame_display(f.frame, true);
                }
                // orderFrontRegardless shows it without taking focus from
                // the app you're using (Tauri's show() would make it key).
                if !nsw.isVisible() {
                    nsw.orderFrontRegardless();
                }
            }
            None => {
                if nsw.isVisible() {
                    nsw.orderOut(None);
                }
            }
        }

        let state = app.state::<NotchState>();
        let changed = {
            let mut cur = state.0.lock().unwrap();
            let changed = *cur != notch;
            *cur = notch;
            changed
        };
        if changed {
            crate::log(format!("notch: {notch:?}"));
            let _ = app.emit("notch-changed", notch);
        }
    }

    /// Re-places now and a few more times while macOS settles (right after
    /// wake or a display change, screens can briefly report odd sizes).
    fn settle(app: &AppHandle, win: &WebviewWindow) {
        let (app, win) = (app.clone(), win.clone());
        std::thread::spawn(move || {
            for ms in [0u64, 400, 1200, 3000] {
                std::thread::sleep(Duration::from_millis(ms));
                let (a, w) = (app.clone(), win.clone());
                let _ = app.run_on_main_thread(move || place(&a, &w));
            }
        });
    }

    /// Main thread: listens for wake and display changes, and polls every
    /// 5 s in case a notification is missed.
    pub fn watch(app: AppHandle, win: WebviewWindow) {
        use objc2_app_kit::{NSApplicationDidChangeScreenParametersNotification, NSWorkspace, NSWorkspaceDidWakeNotification, NSWorkspaceScreensDidWakeNotification};
        use objc2_foundation::{NSNotification, NSNotificationCenter};
        use std::ptr::NonNull;

        let observe = |center: &NSNotificationCenter, name, why: &'static str| {
            let (a, w) = (app.clone(), win.clone());
            let block = block2::RcBlock::new(move |_: NonNull<NSNotification>| {
                crate::log(format!("notch: {why}"));
                settle(&a, &w);
            });
            // The observer lives as long as the app, so its token is kept forever.
            let token = unsafe { center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &block) };
            std::mem::forget(token);
        };
        unsafe {
            let ws = NSWorkspace::sharedWorkspace().notificationCenter();
            observe(&ws, NSWorkspaceDidWakeNotification, "woke from sleep");
            observe(&ws, NSWorkspaceScreensDidWakeNotification, "screens woke");
            observe(&NSNotificationCenter::defaultCenter(), NSApplicationDidChangeScreenParametersNotification, "displays changed");
        }

        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(5));
            let (a, w) = (app.clone(), win.clone());
            let _ = app.run_on_main_thread(move || place(&a, &w));
        });
    }
}

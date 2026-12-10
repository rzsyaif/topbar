//! Is the person at the keyboard, and are they busy with something full-screen?
//! Used by the hydration / standing reminders so they don't fire into an
//! empty room or over a game or presentation.

use serde::Serialize;

#[derive(Serialize)]
pub struct Activity {
    /// Milliseconds since the last keyboard or mouse input.
    idle_ms: u64,
    /// A full-screen app or game, a presentation, or Windows' quiet hours.
    busy: bool,
}

#[tauri::command]
pub fn activity() -> Activity {
    Activity { idle_ms: imp::idle_ms(), busy: imp::busy() }
}

#[cfg(windows)]
mod imp {
    use windows::Win32::{
        System::SystemInformation::GetTickCount,
        UI::{
            Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO},
            Shell::{SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_QUIET_TIME, QUNS_RUNNING_D3D_FULL_SCREEN},
        },
    };

    pub fn idle_ms() -> u64 {
        unsafe {
            let mut info = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
            if !GetLastInputInfo(&mut info).as_bool() {
                return 0;
            }
            GetTickCount().wrapping_sub(info.dwTime) as u64
        }
    }

    pub fn busy() -> bool {
        match unsafe { SHQueryUserNotificationState() } {
            Ok(s) => s == QUNS_BUSY || s == QUNS_RUNNING_D3D_FULL_SCREEN || s == QUNS_PRESENTATION_MODE || s == QUNS_QUIET_TIME,
            Err(_) => false,
        }
    }
}

/// macOS: idle time from the HID event source; "busy" when the app in front
/// is full screen (its own Space, or a window covering a whole display, like
/// a borderless game or a slideshow). Focus modes can't be read without
/// Apple's entitlement, so they don't count.
#[cfg(target_os = "macos")]
mod imp {
    use objc2::{rc::Retained, runtime::AnyObject};
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};
    use std::ffi::c_void;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGRect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    }

    /// Any input: keyboard, mouse, trackpad.
    const ANY_INPUT_EVENT: u32 = u32::MAX;
    const COMBINED_SESSION_STATE: i32 = 0;
    const ON_SCREEN_ONLY: u32 = 1 << 0;
    const EXCLUDE_DESKTOP: u32 = 1 << 4;
    /// "type" of a full-screen Space in CGSCopyManagedDisplaySpaces.
    const FULLSCREEN_SPACE: i64 = 4;

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventSourceSecondsSinceLastEventType(state: i32, event_type: u32) -> f64;
        fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> *mut c_void;
        fn CGGetActiveDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32;
        fn CGDisplayBounds(display: u32) -> CGRect;
        // Private but long-stable (window managers rely on it).
        fn CGSMainConnectionID() -> i32;
        fn CGSCopyManagedDisplaySpaces(cid: i32) -> *mut c_void;
    }

    /// Takes ownership of a +1 CFArray (toll-free bridged to NSArray).
    unsafe fn owned_array(p: *mut c_void) -> Option<Retained<NSArray>> {
        Retained::from_raw(p as *mut NSArray)
    }

    fn get(d: &NSDictionary, key: &str) -> Option<Retained<AnyObject>> {
        let k = NSString::from_str(key);
        d.objectForKey(&k)
    }
    fn num(d: &NSDictionary, key: &str) -> Option<f64> {
        get(d, key)?.downcast_ref::<NSNumber>().map(|n| n.as_f64())
    }
    fn dict(o: &AnyObject) -> Option<&NSDictionary> {
        o.downcast_ref::<NSDictionary>()
    }

    pub fn idle_ms() -> u64 {
        let s = unsafe { CGEventSourceSecondsSinceLastEventType(COMBINED_SESSION_STATE, ANY_INPUT_EVENT) };
        if s.is_finite() && s > 0.0 {
            (s * 1000.0) as u64
        } else {
            0
        }
    }

    fn on_fullscreen_space() -> bool {
        let Some(displays) = (unsafe { owned_array(CGSCopyManagedDisplaySpaces(CGSMainConnectionID())) }) else {
            return false;
        };
        displays.iter().any(|d| {
            dict(&d)
                .and_then(|d| get(d, "Current Space"))
                .and_then(|s| dict(&s).and_then(|s| num(s, "type")))
                .map(|t| t as i64 == FULLSCREEN_SPACE)
                .unwrap_or(false)
        })
    }

    fn display_bounds() -> Vec<CGRect> {
        let mut ids = [0u32; 16];
        let mut n = 0u32;
        if unsafe { CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut n) } != 0 {
            return Vec::new();
        }
        ids[..n as usize].iter().map(|&id| unsafe { CGDisplayBounds(id) }).collect()
    }

    fn front_window_covers_display() -> bool {
        let Some(front) = NSWorkspace::sharedWorkspace().frontmostApplication() else { return false };
        let pid = front.processIdentifier() as f64;
        if pid as u32 == std::process::id() {
            return false;
        }
        let screens = display_bounds();
        let Some(windows) = (unsafe { owned_array(CGWindowListCopyWindowInfo(ON_SCREEN_ONLY | EXCLUDE_DESKTOP, 0)) }) else {
            return false;
        };
        windows.iter().any(|w| {
            let Some(w) = dict(&w) else { return false };
            if num(w, "kCGWindowOwnerPID") != Some(pid) || num(w, "kCGWindowLayer") != Some(0.0) {
                return false;
            }
            let Some(b) = get(w, "kCGWindowBounds") else { return false };
            let Some(b) = dict(&b) else { return false };
            let r = (num(b, "X"), num(b, "Y"), num(b, "Width"), num(b, "Height"));
            let (Some(x), Some(y), Some(wd), Some(ht)) = r else { return false };
            screens
                .iter()
                .any(|s| (s.x - x).abs() < 1.0 && (s.y - y).abs() < 1.0 && (s.w - wd).abs() < 1.0 && (s.h - ht).abs() < 1.0)
        })
    }

    pub fn busy() -> bool {
        on_fullscreen_space() || front_window_covers_display()
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    pub fn idle_ms() -> u64 {
        0
    }
    pub fn busy() -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    /// Runs the real OS calls: idle time is sane and "busy" doesn't panic.
    #[test]
    fn reads_activity() {
        let idle = super::imp::idle_ms();
        let busy = super::imp::busy();
        println!("idle_ms={idle} busy={busy}");
        assert!(idle < 30 * 24 * 3600 * 1000, "idle time looks wrong: {idle}");
    }
}

//! macOS side of system.rs: volume, built-in display brightness, Wi-Fi and
//! Bluetooth.
//!
//! - Volume / mute: Core Audio on the default output device.
//! - Brightness: the private DisplayServices framework (the only way to set
//!   an Apple-silicon built-in panel), loaded at runtime so a missing symbol
//!   just means "not adjustable".
//! - Wi-Fi: CoreWLAN. Since macOS 14 network names are only visible to apps
//!   with Location Services permission, so the list asks for it first.
//! - Bluetooth: IOBluetooth. Power uses the long-standing private
//!   IOBluetoothPreference* functions (what `blueutil` uses). Needs the
//!   Bluetooth permission (usage text in Info.plist).

use super::{BtDevice, Radios, Volume, WifiNetwork};
use objc2::rc::Retained;
use std::{
    cell::RefCell,
    ffi::{c_char, c_void, CString},
    sync::OnceLock,
    time::Duration,
};
use tauri::AppHandle;

static APP: OnceLock<AppHandle> = OnceLock::new();

/// Called once from setup; lets us run AppKit-bound work on the main thread.
pub fn init(app: AppHandle) {
    let _ = APP.set(app);
}

/* ------------------------------------------------------------------ audio */

#[repr(C)]
struct Addr {
    selector: u32,
    scope: u32,
    element: u32,
}

const fn cc(s: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*s)
}
const SYSTEM_OBJECT: u32 = 1;
const DEFAULT_OUTPUT: u32 = cc(b"dOut");
const SCOPE_GLOBAL: u32 = cc(b"glob");
const SCOPE_OUTPUT: u32 = cc(b"outp");
const VIRTUAL_MAIN_VOLUME: u32 = cc(b"vmvc");
const VOLUME_SCALAR: u32 = cc(b"volm");
const MUTE: u32 = cc(b"mute");

#[link(name = "CoreAudio", kind = "framework")]
extern "C" {
    fn AudioObjectGetPropertyData(id: u32, addr: *const Addr, qs: u32, qd: *const c_void, size: *mut u32, data: *mut c_void) -> i32;
    fn AudioObjectSetPropertyData(id: u32, addr: *const Addr, qs: u32, qd: *const c_void, size: u32, data: *const c_void) -> i32;
    fn AudioObjectHasProperty(id: u32, addr: *const Addr) -> u8;
}
#[link(name = "AudioToolbox", kind = "framework")]
extern "C" {
    fn AudioHardwareServiceGetPropertyData(id: u32, addr: *const Addr, qs: u32, qd: *const c_void, size: *mut u32, data: *mut c_void) -> i32;
    fn AudioHardwareServiceSetPropertyData(id: u32, addr: *const Addr, qs: u32, qd: *const c_void, size: u32, data: *const c_void) -> i32;
    fn AudioHardwareServiceHasProperty(id: u32, addr: *const Addr) -> u8;
}

fn default_output() -> Result<u32, String> {
    let addr = Addr { selector: DEFAULT_OUTPUT, scope: SCOPE_GLOBAL, element: 0 };
    let mut id = 0u32;
    let mut size = 4u32;
    let err = unsafe { AudioObjectGetPropertyData(SYSTEM_OBJECT, &addr, 0, std::ptr::null(), &mut size, &mut id as *mut u32 as *mut c_void) };
    if err != 0 || id == 0 {
        return Err("no sound output".into());
    }
    Ok(id)
}

/// The volume slider macOS itself shows ("virtual main volume"), or the
/// average of the left/right channels on devices without one.
fn read_level(dev: u32) -> Option<f32> {
    let main = Addr { selector: VIRTUAL_MAIN_VOLUME, scope: SCOPE_OUTPUT, element: 0 };
    let mut v = 0f32;
    let mut size = 4u32;
    unsafe {
        if AudioHardwareServiceHasProperty(dev, &main) != 0
            && AudioHardwareServiceGetPropertyData(dev, &main, 0, std::ptr::null(), &mut size, &mut v as *mut f32 as *mut c_void) == 0
        {
            return Some(v);
        }
    }
    let vals: Vec<f32> = [1u32, 2]
        .iter()
        .filter_map(|&ch| {
            let a = Addr { selector: VOLUME_SCALAR, scope: SCOPE_OUTPUT, element: ch };
            let mut v = 0f32;
            let mut size = 4u32;
            let ok = unsafe { AudioObjectHasProperty(dev, &a) != 0 && AudioObjectGetPropertyData(dev, &a, 0, std::ptr::null(), &mut size, &mut v as *mut f32 as *mut c_void) == 0 };
            ok.then_some(v)
        })
        .collect();
    (!vals.is_empty()).then(|| vals.iter().sum::<f32>() / vals.len() as f32)
}

fn write_level(dev: u32, level: f32) -> Result<(), String> {
    let main = Addr { selector: VIRTUAL_MAIN_VOLUME, scope: SCOPE_OUTPUT, element: 0 };
    unsafe {
        if AudioHardwareServiceHasProperty(dev, &main) != 0 {
            let err = AudioHardwareServiceSetPropertyData(dev, &main, 0, std::ptr::null(), 4, &level as *const f32 as *const c_void);
            return if err == 0 { Ok(()) } else { Err(format!("couldn't set volume ({err})")) };
        }
    }
    let mut any = false;
    for ch in [1u32, 2] {
        let a = Addr { selector: VOLUME_SCALAR, scope: SCOPE_OUTPUT, element: ch };
        unsafe {
            if AudioObjectHasProperty(dev, &a) != 0 && AudioObjectSetPropertyData(dev, &a, 0, std::ptr::null(), 4, &level as *const f32 as *const c_void) == 0 {
                any = true;
            }
        }
    }
    if any {
        Ok(())
    } else {
        Err("this output's volume can't be changed".into())
    }
}

fn read_mute(dev: u32) -> bool {
    let a = Addr { selector: MUTE, scope: SCOPE_OUTPUT, element: 0 };
    let mut m = 0u32;
    let mut size = 4u32;
    unsafe {
        AudioObjectHasProperty(dev, &a) != 0
            && AudioObjectGetPropertyData(dev, &a, 0, std::ptr::null(), &mut size, &mut m as *mut u32 as *mut c_void) == 0
            && m != 0
    }
}

fn write_mute(dev: u32, muted: bool) -> Result<(), String> {
    let a = Addr { selector: MUTE, scope: SCOPE_OUTPUT, element: 0 };
    let m: u32 = muted as u32;
    let err = unsafe {
        if AudioObjectHasProperty(dev, &a) == 0 {
            return Err("this output can't be muted".into());
        }
        AudioObjectSetPropertyData(dev, &a, 0, std::ptr::null(), 4, &m as *const u32 as *const c_void)
    };
    if err == 0 {
        Ok(())
    } else {
        Err(format!("couldn't mute ({err})"))
    }
}

pub fn volume_get() -> Result<Volume, String> {
    let dev = default_output()?;
    let level = read_level(dev).ok_or("this output has no volume")?;
    Ok(Volume { level, muted: read_mute(dev) })
}

pub fn volume_set(level: f32) -> Result<(), String> {
    let dev = default_output()?;
    write_level(dev, level.clamp(0.0, 1.0))?;
    // Like the keyboard keys: turning it up unmutes.
    if level > 0.0 && read_mute(dev) {
        let _ = write_mute(dev, false);
    }
    Ok(())
}

pub fn volume_mute(muted: bool) -> Result<(), String> {
    write_mute(default_output()?, muted)
}

/* ------------------------------------------------------------- brightness */

extern "C" {
    fn dlopen(path: *const c_char, mode: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}
#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGGetActiveDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32;
    fn CGDisplayIsBuiltin(display: u32) -> i32;
}

type GetBrightness = unsafe extern "C" fn(u32, *mut f32) -> i32;
type SetBrightness = unsafe extern "C" fn(u32, f32) -> i32;

fn display_services() -> Option<(GetBrightness, SetBrightness)> {
    static DS: OnceLock<Option<(usize, usize)>> = OnceLock::new();
    let (g, s) = (*DS.get_or_init(|| unsafe {
        let path = CString::new("/System/Library/PrivateFrameworks/DisplayServices.framework/DisplayServices").ok()?;
        let h = dlopen(path.as_ptr(), 1 /* RTLD_LAZY */);
        if h.is_null() {
            return None;
        }
        let g = dlsym(h, c"DisplayServicesGetBrightness".as_ptr());
        let s = dlsym(h, c"DisplayServicesSetBrightness".as_ptr());
        (!g.is_null() && !s.is_null()).then_some((g as usize, s as usize))
    }))?;
    // SAFETY: both symbols come from DisplayServices with these C signatures.
    Some(unsafe { (std::mem::transmute::<usize, GetBrightness>(g), std::mem::transmute::<usize, SetBrightness>(s)) })
}

fn builtin_display() -> Option<u32> {
    let mut ids = [0u32; 16];
    let mut n = 0u32;
    if unsafe { CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut n) } != 0 {
        return None;
    }
    ids[..n as usize].iter().copied().find(|&id| unsafe { CGDisplayIsBuiltin(id) } != 0)
}

pub fn brightness_get() -> Option<u32> {
    let (get, _) = display_services()?;
    let d = builtin_display()?;
    let mut b = 0f32;
    (unsafe { get(d, &mut b) } == 0).then(|| (b.clamp(0.0, 1.0) * 100.0).round() as u32)
}

pub fn brightness_set(v: u32) -> Result<(), String> {
    let (_, set) = display_services().ok_or("brightness control isn't available")?;
    let d = builtin_display().ok_or("no built-in display (lid closed?)")?;
    match unsafe { set(d, v.min(100) as f32 / 100.0) } {
        0 => Ok(()),
        e => Err(format!("couldn't set brightness ({e})")),
    }
}

/* ---------------------------------------------------------------- location */

use objc2_core_location::{CLAuthorizationStatus, CLLocationManager};

thread_local! {
    /// Lives on the main thread; must stay alive for the permission prompt.
    static LOCATION: RefCell<Option<Retained<CLLocationManager>>> = const { RefCell::new(None) };
}

// The class method is deprecated in favour of the instance one, but it's
// safe from any thread, which an instance (main-thread bound) isn't.
#[allow(deprecated)]
fn location_status() -> CLAuthorizationStatus {
    unsafe { CLLocationManager::authorizationStatus_class() }
}

/// Shows macOS's "Island would like to use your location" prompt (once).
fn request_location() {
    let Some(app) = APP.get() else { return };
    let _ = app.run_on_main_thread(|| {
        LOCATION.with(|cell| {
            let mut m = cell.borrow_mut();
            let mgr = m.get_or_insert_with(|| unsafe { CLLocationManager::new() });
            unsafe { mgr.requestWhenInUseAuthorization() };
        });
    });
}

/// Ok when network names are readable, or the reason they aren't.
fn wifi_names_allowed() -> Result<(), String> {
    let s = location_status();
    if s == CLAuthorizationStatus::AuthorizedAlways || s == CLAuthorizationStatus::AuthorizedWhenInUse {
        Ok(())
    } else if s == CLAuthorizationStatus::NotDetermined {
        request_location();
        Err("needs_location".into())
    } else {
        Err("location_denied".into())
    }
}

/* ------------------------------------------------------------------- Wi-Fi */

use objc2_core_wlan::{CWInterface, CWNetwork, CWSecurity, CWWiFiClient};
use objc2_foundation::NSString;

fn wifi() -> Option<Retained<CWInterface>> {
    unsafe { CWWiFiClient::sharedWiFiClient().interface() }
}

fn bars(rssi: isize) -> u8 {
    match rssi {
        r if r >= -55 => 4,
        r if r >= -65 => 3,
        r if r >= -75 => 2,
        r if r >= -85 => 1,
        _ => 0,
    }
}

fn networks(i: &CWInterface, scan: bool) -> Vec<Retained<CWNetwork>> {
    let set = unsafe {
        if scan {
            i.scanForNetworksWithName_error(None).ok()
        } else {
            i.cachedScanResults()
        }
    };
    set.map(|s| s.to_vec()).unwrap_or_default()
}

pub fn wifi_networks(scan: bool) -> Result<Vec<WifiNetwork>, String> {
    let i = wifi().ok_or("no Wi-Fi")?;
    wifi_names_allowed()?;
    let current = unsafe { i.ssid() }.map(|s| s.to_string());
    let mut out: Vec<WifiNetwork> = Vec::new();
    for n in networks(&i, scan) {
        let Some(ssid) = (unsafe { n.ssid() }).map(|s| s.to_string()).filter(|s| !s.is_empty()) else { continue };
        let b = bars(unsafe { n.rssiValue() });
        let secured = !unsafe { n.supportsSecurity(CWSecurity::None) };
        match out.iter_mut().find(|x| x.ssid == ssid) {
            Some(x) => x.bars = x.bars.max(b), // same network on several access points / bands
            None => out.push(WifiNetwork { connected: current.as_deref() == Some(&ssid), ssid, bars: b, secured }),
        }
    }
    if let Some(cur) = &current {
        if !out.iter().any(|n| &n.ssid == cur) {
            out.push(WifiNetwork { ssid: cur.clone(), bars: bars(unsafe { i.rssiValue() }), secured: true, connected: true });
        }
    }
    out.sort_by(|a, b| b.connected.cmp(&a.connected).then(b.bars.cmp(&a.bars)).then(a.ssid.to_lowercase().cmp(&b.ssid.to_lowercase())));
    Ok(out)
}

pub fn wifi_connect(ssid: String, password: Option<String>) -> Result<String, String> {
    let i = wifi().ok_or("no Wi-Fi")?;
    wifi_names_allowed()?;
    let find = |scan| networks(&i, scan).into_iter().find(|n| unsafe { n.ssid() }.map(|s| s.to_string()).as_deref() == Some(ssid.as_str()));
    let Some(net) = find(false).or_else(|| find(true)) else { return Ok("failed".into()) };
    let secured = !unsafe { net.supportsSecurity(CWSecurity::None) };
    let pw = password.as_deref().map(NSString::from_str);
    // A saved network connects without a password (macOS has it in the keychain).
    match unsafe { i.associateToNetwork_password_error(&net, pw.as_deref()) } {
        Ok(()) => Ok("connected".into()),
        Err(_) if secured => Ok("needs_password".into()),
        Err(_) => Ok("failed".into()),
    }
}

/* --------------------------------------------------------------- Bluetooth */

use objc2_io_bluetooth::IOBluetoothDevice;

#[link(name = "IOBluetooth", kind = "framework")]
extern "C" {
    fn IOBluetoothPreferenceGetControllerPowerState() -> i32;
    fn IOBluetoothPreferenceSetControllerPowerState(state: i32);
}

fn bt_power() -> bool {
    unsafe { IOBluetoothPreferenceGetControllerPowerState() != 0 }
}

fn paired() -> Vec<Retained<IOBluetoothDevice>> {
    let Some(list) = (unsafe { IOBluetoothDevice::pairedDevices() }) else { return Vec::new() };
    list.iter().filter_map(|o| o.downcast::<IOBluetoothDevice>().ok()).collect()
}

pub fn bt_devices() -> Result<Vec<BtDevice>, String> {
    let mut out: Vec<BtDevice> = paired()
        .iter()
        .map(|d| BtDevice {
            name: unsafe { d.nameOrAddress() }.map(|s| s.to_string()).unwrap_or_default(),
            connected: unsafe { d.isConnected() },
        })
        .filter(|d| !d.name.is_empty())
        .collect();
    out.sort_by(|a, b| b.connected.cmp(&a.connected).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(out)
}

/// Connects or disconnects a paired device by name. Returns whether it's connected.
pub fn bt_connect(name: &str, on: bool) -> Result<bool, String> {
    let dev = paired()
        .into_iter()
        .find(|d| unsafe { d.nameOrAddress() }.map(|s| s.to_string()).as_deref() == Some(name))
        .ok_or("device not found")?;
    let rc = unsafe { if on { dev.openConnection() } else { dev.closeConnection() } };
    if rc != 0 {
        return Err(format!("Bluetooth said no ({rc:#x})"));
    }
    // The link takes a moment to settle; report what really happened.
    for _ in 0..20 {
        if unsafe { dev.isConnected() } == on {
            break;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    Ok(unsafe { dev.isConnected() })
}

/* ------------------------------------------------------------------ radios */

pub fn radios_get() -> Result<Radios, String> {
    Ok(Radios { wifi: wifi().map(|i| unsafe { i.powerOn() }), bluetooth: Some(bt_power()) })
}

pub fn radio_set(kind: &str, on: bool) -> Result<bool, String> {
    match kind {
        "wifi" => {
            let i = wifi().ok_or("no Wi-Fi")?;
            unsafe { i.setPower_error(on) }.map_err(|e| e.localizedDescription().to_string())?;
            Ok(unsafe { i.powerOn() })
        }
        "bluetooth" => {
            unsafe { IOBluetoothPreferenceSetControllerPowerState(on as i32) };
            for _ in 0..20 {
                if bt_power() == on {
                    break;
                }
                std::thread::sleep(Duration::from_millis(150));
            }
            Ok(bt_power())
        }
        other => Err(format!("unknown radio: {other}")),
    }
}

/* ---------------------------------------------------------------- settings */

pub fn open_settings(page: &str) -> Result<(), String> {
    let url = match page {
        "wifi" => "x-apple.systempreferences:com.apple.wifi-settings-extension",
        "bluetooth" => "x-apple.systempreferences:com.apple.BluetoothSettings",
        "sound" => "x-apple.systempreferences:com.apple.Sound-Settings.extension",
        "display" => "x-apple.systempreferences:com.apple.Displays-Settings.extension",
        "location" => "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_LocationServices",
        other => return Err(format!("unknown settings page: {other}")),
    };
    std::process::Command::new("/usr/bin/open").arg(url).spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    /// Reads (never changes) volume, brightness and Wi-Fi power on this Mac.
    /// Bluetooth is left out: without an Info.plist macOS kills the test.
    #[test]
    fn reads_system_state() {
        let v = super::volume_get();
        let b = super::brightness_get();
        let w = super::wifi().map(|i| unsafe { i.powerOn() });
        println!("volume={v:?} brightness={b:?} wifi_on={w:?}");
        if let Ok(v) = v {
            assert!((0.0..=1.0).contains(&v.level));
        }
    }
}

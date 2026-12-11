# CLAUDE.md — Island: macOS port brief

This repo is "Island", a Dynamic Island–style app for Windows built with
Tauri v2 + React 18 + TypeScript + Vite. It currently works and ships on
Windows (installer + auto-update via .github/workflows/release.yml).

GOAL: make it also run on my MacBook Pro 14" (M1, 2021), sitting on the
camera notch. Personal use only: no App Store, no notarisation, no paid
Apple account. Windows must keep working exactly as it does now.

My macOS version: macOS Tahoe 26.6.2

## How it works today

- One transparent, always-on-top, click-through window (640×800) at the
  top centre. The frontend reports the island's rect (set_hit_rect) and
  Rust toggles set_ignore_cursor_events from a cursor-polling loop
  (hittest.rs), so clicks pass through everywhere else.
- The glass look is CSS-only (no native blur).
- Windows-specific Rust: media (SMTC), system (Wi-Fi/Bluetooth/volume/
  brightness), hud, record, picker, shelf captures watcher, activity
  (idle/fullscreen), location, glass region. Uses the `windows` crate.

## Rules

- Keep one codebase. Put Mac code behind `#[cfg(target_os = "macos")]` and
  Windows code behind `#[cfg(windows)]`; move Windows-only crates to
  `[target.'cfg(windows)'.dependencies]`. Use `tauri.macos.conf.json` for
  Mac-only config. Don't touch `release.yml` (Windows only).
- Hide features in the UI that don't exist on the current platform
  rather than leaving them broken.
- Work in phases and stop after each one so I can test. Build and run it
  yourself on this Mac where you can, and tell me exactly what to check.

## Mac design decisions

- At rest: just the plain notch. Nothing visible beyond the physical
  cutout until something happens. Then "wings" grow out either side of
  the notch (nothing is ever drawn under the camera), e.g. track change,
  prayer coming up, focus timer running or finished, water/stand
  reminder, volume/brightness change. Hovering the notch always expands
  the island downward out of it.
- Colour: solid black, so it blends seamlessly into the notch (no glass,
  no rim highlight, no 3D tilt on Mac). The top edge must sit flush with
  the screen edge and match the notch's corner shape.
- External monitor (no notch): show nothing. Only appear on the built-in
  display.

## Phases

1. Make it compile and run on macOS. Notch shell: read the notch size from
   NSScreen (safeAreaInsets / auxiliaryTopLeftArea / auxiliaryTopRightArea),
   place the window over it above the menu bar (window level above the
   main menu, all Spaces, over full-screen apps), transparent (needs
   macOSPrivateApi), no Dock icon (accessory activation policy), a
   menu-bar icon instead of the tray, hover/click-through working, and
   the rest → wings → expanded states above.
   Also a quick spike to confirm we can read/control Now Playing on Tahoe
   (Apple restricted MediaRemote since macOS 15.4; check the open-source
   mediaremote-adapter approach works on 26, with Spotify AppleScript as
   fallback).
2. Check the cross-platform features run: prayer, weather (manual city
   for now), pomodoro, to-dos, notes, tasbih, notifications, water/stand
   reminders (Mac idle time + full-screen detection).
3. Music + lyrics fully working.
4. System controls: volume, built-in display brightness, Wi-Fi, Bluetooth,
   screen record (open macOS Screenshot toolbar).
5. Shelf: screenshots folder watcher (macOS screencapture location),
   clips, clipboard, drag-out to Figma; colour picker via NSColorSampler.
6. Polish: sleep/wake, display changes, menu-bar scaling changes, external
   monitor hidden, hide-from-capture check.
7. Install: self-signed "Island Local" code-signing cert so permissions
   persist, build, move to /Applications, start at login, plus a one-line
   pull-and-rebuild update script.
8. Confirm the Windows build still compiles.

## Progress (macOS port)

- **Phase 1 done** (tested on the Mac): notch window (`src-tauri/src/notch.rs`),
  accessory app + menu-bar icon, hover via `island-hover` events from
  `hittest.rs`, rest → wings → expanded states (Mac CSS at the end of
  `src/styles.css`), feature gating in `src/lib/platform.ts` (`caps`).
- **Media done early** (tested with Spotify and YouTube Music in a browser):
  `media.rs` macOS backend runs the vendored mediaremote-adapter
  (`src-tauri/vendor/mediaremote-adapter`, built by `build.rs`) through
  `/usr/bin/perl` in `stream` mode. Phase 3 is left with lyrics polish only.
- **Phase 2 done** (tested): cross-platform features need no changes. Mac
  idle time + full-screen detection in `activity.rs` (full-screen Space via
  private `CGSCopyManagedDisplaySpaces`, or a front window covering a display;
  verified `busy=true` with Slack full screen). Focus/DND can't be read.
  Test-notification row in Settings (Mac). In `tauri dev`, notifications post
  as Terminal; the installed app posts as Island.
- **Phase 3 done** (tested with Spotify and YouTube Music in Dia): lyrics
  search prefers the LRCLIB upload within 3 s of the track length (also
  affects Windows: accuracy fix); Mac track-change wings (title / artist for
  4.5 s, then artwork | bars).
- **Phase 4 done** (tested): `src-tauri/src/system_mac.rs` (Core Audio volume,
  private DisplayServices brightness, CoreWLAN Wi-Fi, IOBluetooth incl.
  connect/disconnect via new `bt_connect`), HUD watchers on Mac, record button
  opens the Screenshot toolbar, long-press opens the screencapture folder.
  Wi-Fi names need Location (`needs_location` / `location_denied` errors shown
  in the panel). Permission texts + `LSUIElement` in `src-tauri/Info.plist`.
  Media helper runs under a shell watchdog so it dies with Island.
- **Phase 5 done** (tested): captures read from the screencapture location
  (yours is ~/Downloads, so only files named "Screenshot…"/"Screen Recording…"
  count; the folder is added to the asset-protocol scope at runtime for
  thumbnails), drag-out of clips/captures via the `drag` crate (`drag_out`;
  WebKit's own img drag is disabled), "Copy all" puts every clip on the
  clipboard as files and clears the shelf (Undo 8 s, files kept 10 min),
  colour picker uses NSColorSampler. Mac-only UI flags: `caps.dragOut`,
  `caps.copyAll`.
- **Phase 6 done** (tested): `notch.rs` re-places on NSWorkspace wake /
  screens-wake and NSApplicationDidChangeScreenParameters (then again over
  ~3 s while macOS settles; 5 s poll as backup). Hide from capture on Mac =
  `NSWindowSharingType::None` (`record.rs`), setting enabled on Mac.
- **Phase 7 done** (tested): `scripts/mac/make-cert.sh` creates the
  self-signed "Island Local" identity (left untrusted on purpose: codesign
  still signs, and the designated requirement is the cert leaf hash, so TCC
  permissions survive rebuilds). `tauri.macos.conf.json` signs with it,
  hardened runtime off (only needed for notarisation). `scripts/mac/install.sh`
  builds, replaces /Applications/Island.app and launches it;
  `scripts/mac/update.sh` = `git pull --ff-only` + install. Release builds
  register the LaunchAgent (~/Library/LaunchAgents/Island.plist) themselves.
- **Phase 8 done**: `scripts/mac/check-windows.sh` type-checks the Windows
  build from the Mac (stand-in C compiler / llvm-rc that write empty files,
  since `cargo check` never links): no errors, no warnings, debug and release.
  Windows-visible changes on this branch: lyrics duration matching, and
  `autostart_set` is a no-op in debug builds. Everything else Mac-specific is
  behind `cfg(target_os = "macos")`, `IS_MAC`/`caps`, or `.mac` CSS.
- **Extra:** 8-bit sky (plane, clouds, birds) in the notch band when expanded,
  `src/components/NotchSky.tsx`, toggle `general.notchSky`.

## Decisions worth knowing

- `macOSPrivateApi: true` and the `macos-private-api` Cargo feature live in the
  base config/Cargo.toml, not the Mac-only ones: tauri-build requires the
  feature list to match the config exactly on every platform. Both are no-ops
  on Windows.
- The adapter "framework" is a plain folder holding the dylib (no versioned
  symlinks), so it survives Tauri's resource copy. `resources/` is generated,
  gitignored and listed in `src-tauri/.taurignore` (otherwise `tauri dev`
  rebuilds in a loop).
- Dev builds never register start-at-login (would point at the debug binary).

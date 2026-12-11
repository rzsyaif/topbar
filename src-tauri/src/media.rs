//! Now-playing info and controls via Windows System Media Transport Controls
//! (SMTC). Spotify desktop, Chrome/Edge (YouTube Music, YouTube, etc.) and most
//! media apps publish to SMTC, so one integration covers all of them.

use std::sync::{Arc, Mutex};

use serde::Serialize;
use tauri::AppHandle;

#[derive(Debug, Serialize, Clone, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct MediaState {
    pub has_session: bool,
    /// e.g. "Spotify.exe", "Chrome", "MSEdge"
    pub app_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    /// Position at `updated_at_ms`. The frontend interpolates from here.
    pub position_ms: i64,
    pub duration_ms: i64,
    /// Unix ms when SMTC last updated the position.
    pub updated_at_ms: i64,
    /// data: URL of the album art, if any.
    pub artwork: Option<String>,
}

#[derive(Clone, Default)]
pub struct MediaStore(pub Arc<Mutex<MediaState>>);

#[tauri::command]
pub fn media_get(store: tauri::State<MediaStore>) -> MediaState {
    store.0.lock().map(|s| s.clone()).unwrap_or_default()
}

/// action: "toggle" | "play" | "pause" | "next" | "previous"
#[tauri::command]
pub async fn media_command(action: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || imp::command(&action))
        .await
        .map_err(|e| e.to_string())?
}

pub fn start(app: AppHandle, store: MediaStore) {
    imp::start(app, store);
}

#[cfg(windows)]
mod imp {
    use super::{MediaState, MediaStore};
    use base64::{engine::general_purpose::STANDARD, Engine};
    use std::{
        thread,
        time::{Duration, SystemTime, UNIX_EPOCH},
    };
    use tauri::{AppHandle, Emitter};
    use windows::{
        core::{Interface, Result},
        Foundation::IAsyncOperation,
        Media::Control::{
            GlobalSystemMediaTransportControlsSession as Session,
            GlobalSystemMediaTransportControlsSessionManager as Manager,
            GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
        },
        Storage::Streams::DataReader,
        Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED},
    };

    const POLL: Duration = Duration::from_millis(500);
    /// Windows FILETIME epoch (1601) to Unix epoch, in 100ns ticks.
    const EPOCH_DIFF_TICKS: i64 = 116_444_736_000_000_000;

    fn now_ms() -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    }

    fn init_thread() {
        // Safe to call more than once; ignore "already initialized".
        unsafe {
            let _ = RoInitialize(RO_INIT_MULTITHREADED);
        }
    }

    fn manager() -> Result<Manager> {
        Manager::RequestAsync()?.get()
    }

    fn read_artwork(session: &Session) -> Option<String> {
        let props = session.TryGetMediaPropertiesAsync().ok()?.get().ok()?;
        let thumb = props.Thumbnail().ok()?;
        let stream = thumb.OpenReadAsync().ok()?.get().ok()?;
        let size = stream.Size().ok()? as u32;
        if size == 0 {
            return None;
        }
        let mime = stream
            .ContentType()
            .map(|h| h.to_string())
            .ok()
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| "image/png".into());
        let reader = DataReader::CreateDataReader(&stream).ok()?;
        // DataReaderLoadOperation has no blocking get(); view it as IAsyncOperation<u32>.
        reader
            .LoadAsync(size)
            .ok()?
            .cast::<IAsyncOperation<u32>>()
            .ok()?
            .get()
            .ok()?;
        let mut buf = vec![0u8; size as usize];
        reader.ReadBytes(&mut buf).ok()?;
        Some(format!("data:{};base64,{}", mime, STANDARD.encode(buf)))
    }

    /// Reads everything except artwork (that's fetched only on track change).
    fn snapshot(session: &Session) -> Result<MediaState> {
        let props = session.TryGetMediaPropertiesAsync()?.get()?;
        let playback = session.GetPlaybackInfo()?;
        let timeline = session.GetTimelineProperties()?;

        let playing = playback.PlaybackStatus()? == Status::Playing;
        let start = timeline.StartTime()?.Duration;
        let end = timeline.EndTime()?.Duration;
        let pos = timeline.Position()?.Duration;
        let updated = timeline.LastUpdatedTime()?.UniversalTime;
        let updated_at_ms = if updated > 0 {
            (updated - EPOCH_DIFF_TICKS) / 10_000
        } else {
            now_ms()
        };

        Ok(MediaState {
            has_session: true,
            app_id: session.SourceAppUserModelId()?.to_string(),
            title: props.Title()?.to_string(),
            artist: props.Artist()?.to_string(),
            album: props.AlbumTitle()?.to_string(),
            playing,
            position_ms: (pos - start).max(0) / 10_000,
            duration_ms: (end - start).max(0) / 10_000,
            updated_at_ms,
            artwork: None,
        })
    }

    pub fn start(app: AppHandle, store: MediaStore) {
        thread::spawn(move || {
            init_thread();
            let mut mgr: Option<Manager> = None;
            let mut last = MediaState::default();
            let mut last_track_key = String::new();
            let mut artwork: Option<String> = None;

            loop {
                if mgr.is_none() {
                    mgr = manager().ok();
                }

                let mut next = mgr
                    .as_ref()
                    .and_then(|m| m.GetCurrentSession().ok())
                    .and_then(|s| {
                        let mut st = snapshot(&s).ok()?;
                        let key = format!("{}|{}|{}", st.title, st.artist, st.album);
                        if key != last_track_key {
                            last_track_key = key;
                            artwork = read_artwork(&s);
                        } else if artwork.is_none() {
                            // Browsers sometimes publish artwork a moment after the title.
                            artwork = read_artwork(&s);
                        }
                        st.artwork = artwork.clone();
                        Some(st)
                    })
                    .unwrap_or_default();

                if !next.has_session {
                    last_track_key.clear();
                    artwork = None;
                    next.updated_at_ms = 0;
                }

                if next != last {
                    if let Ok(mut s) = store.0.lock() {
                        *s = next.clone();
                    }
                    let _ = app.emit("media-update", &next);
                    last = next;
                }

                thread::sleep(POLL);
            }
        });
    }

    pub fn command(action: &str) -> std::result::Result<(), String> {
        init_thread();
        let session = manager()
            .and_then(|m| m.GetCurrentSession())
            .map_err(|e| e.message().to_string())?;
        let op = match action {
            "toggle" => session.TryTogglePlayPauseAsync(),
            "play" => session.TryPlayAsync(),
            "pause" => session.TryPauseAsync(),
            "next" => session.TrySkipNextAsync(),
            "previous" => session.TrySkipPreviousAsync(),
            other => return Err(format!("unknown media action: {other}")),
        };
        op.and_then(|o| o.get())
            .map(|_| ())
            .map_err(|e| e.message().to_string())
    }
}

/// Stops the background helper (macOS); nothing to do elsewhere.
pub fn shutdown() {
    #[cfg(target_os = "macos")]
    imp::shutdown();
}

/// macOS: Now Playing through the vendored mediaremote-adapter. Since macOS
/// 15.4 only entitled processes may use MediaRemote; Apple's /usr/bin/perl is
/// one, so it loads the adapter dylib and streams JSON lines to us. This
/// covers Spotify, Apple Music and browsers (YouTube Music in Chrome, Arc…).
#[cfg(target_os = "macos")]
mod imp {
    use super::{MediaState, MediaStore};
    use serde_json::{Map, Value};
    use std::{
        io::{BufRead, BufReader},
        path::PathBuf,
        process::{Child, Command, Stdio},
        sync::{Mutex, OnceLock},
        thread,
        time::{Duration, SystemTime, UNIX_EPOCH},
    };
    use tauri::{AppHandle, Emitter, Manager};

    const PERL: &str = "/usr/bin/perl";
    const SCRIPT: &str = "mediaremote-adapter.pl";

    struct Paths {
        script: PathBuf,
        framework: PathBuf,
    }
    static PATHS: OnceLock<Paths> = OnceLock::new();
    static CHILD: Mutex<Option<Child>> = Mutex::new(None);

    fn now_ms() -> i64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
    }

    /// The bundled copy in the .app, or the one build.rs made (tauri dev).
    fn find_paths(app: &AppHandle) -> Option<Paths> {
        let mut dirs = Vec::new();
        if let Ok(r) = app.path().resource_dir() {
            dirs.push(r.join("mediaremote"));
        }
        dirs.push(PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/resources/mediaremote")));
        dirs.into_iter()
            .map(|d| Paths { script: d.join(SCRIPT), framework: d.join("MediaRemoteAdapter.framework") })
            .find(|p| p.script.is_file() && p.framework.join("MediaRemoteAdapter").is_file())
    }

    fn adapter(p: &Paths) -> Command {
        let mut c = Command::new(PERL);
        c.arg(&p.script).arg(&p.framework);
        c
    }

    /// Runs the adapter's `stream` under a tiny shell watchdog that ends it as
    /// soon as Island is gone (quit, crash or force-quit), so it can't be left
    /// running. Tauri doesn't reliably deliver its exit event on macOS.
    const WATCHDOG: &str = r#""$@" & c=$!
trap 'kill $c 2>/dev/null' EXIT HUP INT TERM
while kill -0 "$ISLAND_PID" 2>/dev/null && kill -0 $c 2>/dev/null; do sleep 1; done"#;

    fn streamer(p: &Paths) -> Command {
        let mut c = Command::new("/bin/sh");
        c.arg("-c")
            .arg(WATCHDOG)
            .arg("island-media")
            .arg(PERL)
            .arg(&p.script)
            .arg(&p.framework)
            .args(["stream", "--micros", "--debounce=80"])
            .env("ISLAND_PID", std::process::id().to_string());
        c
    }

    extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    const SIGTERM: i32 = 15;

    fn num(m: &Map<String, Value>, k: &str) -> f64 {
        m.get(k).and_then(Value::as_f64).unwrap_or(0.0)
    }
    fn text(m: &Map<String, Value>, k: &str) -> String {
        m.get(k).and_then(Value::as_str).unwrap_or("").to_string()
    }

    fn to_state(m: &Map<String, Value>) -> MediaState {
        let title = text(m, "title");
        if title.is_empty() {
            return MediaState::default();
        }
        // Browsers play through helpers; the parent is the app you'd recognise.
        let parent = text(m, "parentApplicationBundleIdentifier");
        let app_id = if parent.is_empty() { text(m, "bundleIdentifier") } else { parent };
        let artwork = m.get("artworkData").and_then(Value::as_str).filter(|d| !d.is_empty()).map(|d| {
            let mime = m.get("artworkMimeType").and_then(Value::as_str).unwrap_or("image/jpeg");
            format!("data:{mime};base64,{d}")
        });
        let ts = num(m, "timestampEpochMicros");
        MediaState {
            has_session: true,
            app_id,
            title,
            artist: text(m, "artist"),
            album: text(m, "album"),
            playing: m.get("playing").and_then(Value::as_bool).unwrap_or(false),
            position_ms: (num(m, "elapsedTimeMicros") / 1000.0) as i64,
            duration_ms: (num(m, "durationMicros") / 1000.0) as i64,
            updated_at_ms: if ts > 0.0 { (ts / 1000.0) as i64 } else { now_ms() },
            artwork,
        }
    }

    fn publish(app: &AppHandle, store: &MediaStore, last: &mut MediaState, next: MediaState) {
        if next != *last {
            if let Ok(mut s) = store.0.lock() {
                *s = next.clone();
            }
            let _ = app.emit("media-update", &next);
            *last = next;
        }
    }

    pub fn start(app: AppHandle, store: MediaStore) {
        let Some(paths) = find_paths(&app) else {
            crate::log("media: mediaremote-adapter not found, Now Playing off");
            return;
        };
        crate::log(format!("media: adapter at {:?}", paths.script.parent()));
        let paths = PATHS.get_or_init(|| paths);

        // A helper left over from a run that was killed (e.g. tauri dev restart).
        let _ = Command::new("/usr/bin/pkill").arg("-f").arg(format!("{} .* stream", paths.script.display())).status();

        thread::spawn(move || {
            let mut last = MediaState::default();
            loop {
                let spawned = streamer(paths)
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .spawn();
                let mut child = match spawned {
                    Ok(c) => c,
                    Err(e) => {
                        crate::log(format!("media: couldn't start adapter: {e}"));
                        return;
                    }
                };
                let out = child.stdout.take();
                *CHILD.lock().unwrap() = Some(child);
                let started = std::time::Instant::now();

                let mut cur: Map<String, Value> = Map::new();
                if let Some(out) = out {
                    for line in BufReader::new(out).lines().map_while(Result::ok) {
                        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                        let Some(payload) = v.get("payload").and_then(Value::as_object) else { continue };
                        if v.get("diff").and_then(Value::as_bool).unwrap_or(false) {
                            for (k, val) in payload {
                                if val.is_null() {
                                    cur.remove(k);
                                } else {
                                    cur.insert(k.clone(), val.clone());
                                }
                            }
                        } else {
                            cur = payload.clone();
                        }
                        publish(&app, &store, &mut last, to_state(&cur));
                    }
                }

                // The helper ended: nothing is known to be playing any more.
                if let Some(mut c) = CHILD.lock().unwrap().take() {
                    let _ = c.wait();
                }
                publish(&app, &store, &mut last, MediaState::default());
                if started.elapsed() < Duration::from_secs(5) {
                    crate::log("media: adapter exited straight away; retrying in 30s");
                    thread::sleep(Duration::from_secs(30));
                } else {
                    thread::sleep(Duration::from_secs(2));
                }
            }
        });
    }

    pub fn command(action: &str) -> Result<(), String> {
        // MediaRemote command ids (see the adapter's README).
        let id = match action {
            "play" => "0",
            "pause" => "1",
            "toggle" => "2",
            "next" => "4",
            "previous" => "5",
            other => return Err(format!("unknown media action: {other}")),
        };
        let paths = PATHS.get().ok_or("Now Playing isn't available")?;
        let out = adapter(paths).args(["send", id]).output().map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    }

    pub fn shutdown() {
        // SIGTERM (not kill()'s SIGKILL) so the watchdog's trap stops perl too.
        if let Some(mut c) = CHILD.lock().unwrap().take() {
            unsafe { kill(c.id() as i32, SIGTERM) };
            let _ = c.wait();
        }
    }
}

/// Stub for other platforms so the project still compiles there.
#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    use super::MediaStore;
    use tauri::AppHandle;

    pub fn start(_app: AppHandle, _store: MediaStore) {}

    pub fn command(_action: &str) -> Result<(), String> {
        Err("media control is only available on Windows".into())
    }
}

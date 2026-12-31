//! phone-kit web host.
//!
//! Started by the phone-kit VISE plugin. Talks JSON lines: commands on stdin, messages on
//! stdout, its own log on stderr (the plugin sends that to phone_kit_host.log).
//!
//! One hidden WebView2 renders the open app at the configured handset output size (345 x 603 CSS viewport at DPR 3).
//! While an app is open the page is captured as a JPEG up to 30 times a second; a capture that
//! differs from the last one is written to `scripts/phone_kit/frames/` and announced with
//! `{"t":"frame",...}`, so a still page costs the game nothing. WebView2 itself is only created
//! when the first app opens; until then the host is a few megabytes.
//!
//! `--render <app> --frames <n>` renders an app without the game (for tests) and exits.
#![windows_subsystem = "windows"]

mod apps;
mod capture;
mod coords;
mod display;
mod input;
mod protocol;

use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::sync::{Arc, Mutex, atomic::{AtomicBool, AtomicIsize, Ordering}};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    AddScriptToExecuteOnDocumentCreatedCompletedHandler, CallDevToolsProtocolMethodCompletedHandler,
    CoTaskMemPWSTR, CoreWebView2EnvironmentOptions,
    CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
    DevToolsProtocolEventReceivedEventHandler, NavigationCompletedEventHandler,
    NavigationStartingEventHandler, NewWindowRequestedEventHandler, WebMessageReceivedEventHandler,
};
use windows::core::{w, Interface, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The phone screen's render target size (Palmshift and vise-trailer use the same).
pub const W: i32 = display::RENDER_WIDTH;
pub const H: i32 = display::RENDER_HEIGHT;
const ZOOM: f64 = 1.0;
const FRAME_SLOTS: u64 = 8;
const CAPTURE_EVERY: Duration = Duration::from_millis(display::CAPTURE_INTERVAL_MS);
const HOST_NAME: &str = "app.phone-kit";
/// Posted by the pipe thread / capture callback so the UI thread drains new input and schedules
/// the next frame immediately instead of waiting for the next WM_TIMER tick.
const WM_WAKE: u32 = 0x8000 + 1;
static WAKE_HWND: AtomicIsize = AtomicIsize::new(0);

fn wake_ui() {
    let raw = WAKE_HWND.load(Ordering::Relaxed);
    if raw == 0 { return; }
    unsafe {
        let _ = PostMessageW(Some(HWND(raw as *mut core::ffi::c_void)), WM_WAKE, WPARAM(0), LPARAM(0));
    }
}

/// Prints one message line on stdout (the plugin turns it into a Luau event).
pub fn send(v: Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{v}");
    let _ = out.flush();
}

pub fn log(m: impl AsRef<str>) {
    let mut err = std::io::stderr().lock();
    let _ = writeln!(err, "{}", m.as_ref());
    let _ = err.flush();
}

struct Args {
    vise: PathBuf,
    pid: Option<u32>,
    render: Option<String>,
    frames: u32,
    debug: bool,
    demo: bool,
    pad: Vec<String>,
}

fn args() -> Result<Args, String> {
    let mut a = Args { vise: PathBuf::new(), pid: None, render: None, frames: 1, debug: false, demo: false, pad: Vec::new() };
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        match k.as_str() {
            "--vise" => a.vise = it.next().map(PathBuf::from).ok_or("--vise needs a folder")?,
            "--pid" => a.pid = it.next().and_then(|p| p.parse().ok()),
            "--render" => a.render = it.next(),
            "--frames" => a.frames = it.next().and_then(|n| n.parse().ok()).unwrap_or(1),
            "--debug" => a.debug = true,
            "--demo" => a.demo = true,
            "--pad" => {
                a.pad = it.next().unwrap_or_default().split(',').map(|b| b.trim().to_string()).filter(|b| !b.is_empty()).collect()
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    if !a.vise.join("scripts").is_dir() {
        return Err(format!("{} has no scripts folder (--vise must be VISE's folder)", a.vise.display()));
    }
    Ok(a)
}

/// Everything the window's timer works on. Lives on the UI thread only.
struct Host {
    hwnd: HWND,
    root: PathBuf,   // scripts\phone_kit
    frames: PathBuf, // scripts\phone_kit\frames
    debug: bool,
    rx: mpsc::Receiver<String>,
    game: Option<HANDLE>,
    view: Option<View>,
    app: Option<String>,
    /// Local app page URL (https://app.phone-kit/apps/<app>/<entry>) used by R to return
    /// from an external website to RealWeb's home screen.
    home_url: Option<String>,
    files: std::collections::HashMap<String, (Vec<PathBuf>, apps::Access)>,
    seq: u64,
    last_hash: u64,
    last_capture: Instant,
    capturing: bool,
    capture_started: Option<Instant>,
    // Game-driven pacing: once the Luau runtime sends its first render tick, only
    // capture one frame per game frame request (plus coalescing) instead of free-running.
    tick_sync: bool,
    tick_pending: bool,
    // CDP Page.startScreencast capture path (normal in-game mode). Pending holds the
    // newest unacknowledged frame until the game consumes it on its next tick.
    screencast: bool,
    screencast_pending: Option<Vec<u8>>,
    // Only frames with the expected W x H dimensions count as valid for fallback/progress.
    // Invalid-dimension frames are tracked separately so a broken stream still triggers fallback.
    screencast_valid_frames: u64,
    screencast_invalid_frames: u64,
    screencast_invalid_since_valid: u64,
    screencast_started: Option<Instant>,
    screencast_last_valid: Option<Instant>,
    // Timestamp of the first invalid-sized frame after the most recent valid frame.
    // Cleared by any valid frame; fallback waits SCREENCAST_FALLBACK_AFTER from this instant.
    screencast_first_invalid_since_valid: Option<Instant>,
    pending_mobile: Option<bool>,
    mobile_mode: bool,
    /// Set by NavigationCompleted: WebView2 drops device-metrics overrides on
    /// cross-process navigation, which lets the page expand its layout viewport and
    /// makes the first frame enormously expensive. The timer re-applies the override
    /// on the next tick.
    pending_reapply_device: bool,
    native_active: bool,
    /// Collapses duplicate ordinary-mode R requests arriving from ASI, VISE and Luau.
    /// Keep this short: a long window makes two intentional quick taps feel unresponsive.
    last_app_home: Option<Instant>,
    page_w: f64,
    page_h: f64,
    mouse: input::MouseState,
    /// Latest raw pointer sample for the game-side cursor overlay. Updated before CDP dispatch.
    /// The Luau runtime consumes one coalesced snapshot per handset render tick.
    native_cursor_inside: bool,
    native_cursor_x: f64,
    native_cursor_y: f64,
    native_cursor_buttons: u32,
    native_cursor_seq: u64,
    /// Serialized CDP mouse pipeline: at most one DevTools mouse command is in flight.
    /// Pending pure-move batches are coalesced to the newest position; button/wheel edges
    /// remain ordered and are never discarded. The visible game-side cursor is a separate
    /// latest-sample snapshot and never waits for this queue.
    mouse_queue: std::collections::VecDeque<MouseBatch>,
    active_mouse_batch: Option<MouseBatch>,
    mouse_dispatching: bool,
    /// Generation of the CDP mouse command the dispatcher is waiting for. A completion
    /// from an older generation (arriving after a timeout fallback) no longer advances
    /// the queue.
    mouse_inflight: u64,
    mouse_inflight_since: Option<Instant>,
    mouse_inflight_timeouts: u32,
    render: Option<(u32, u32)>, // (frames wanted, frames written) in --render mode
    pad: std::collections::VecDeque<String>, // --pad: buttons pressed one by one in --render mode
    next_pad: Instant,
    quit: bool,
    native_armed: Arc<AtomicBool>,
}

#[derive(Clone)]
struct MouseBatch {
    actions: Vec<String>,
    page_message: Value,
    move_only: bool,
    next_action: usize,
    queued_at: Instant,
}

#[derive(Clone)]
struct View {
    controller: ICoreWebView2Controller,
    webview: ICoreWebView2,
    default_user_agent: String,
    screencast_receiver: ICoreWebView2DevToolsProtocolEventReceiver,
}

thread_local! {
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
    /// Set while WebView2 starts: its waits pump messages, and the timer must not run then.
    static STARTING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// --demo: built-in game calls get sample answers, for previews without the game.
    static DEMO: RefCell<Option<(i64, i64)>> = const { RefCell::new(None) };
}

fn with_host<R>(f: impl FnOnce(&mut Host) -> R) -> Option<R> {
    HOST.with(|h| h.borrow_mut().as_mut().map(f))
}

fn main() {
    let a = match args() {
        Ok(a) => a,
        Err(e) => {
            log(format!("phone-kit-host: {e}"));
            std::process::exit(2);
        }
    };
    if let Err(e) = run(a) {
        log(format!("phone-kit-host: {e}"));
        std::process::exit(3);
    }
}

fn run(a: Args) -> Result<(), String> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().map_err(|e| e.to_string())?;
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        timeBeginPeriod(1);
    }
    let root = a.vise.join("scripts").join("phone_kit");
    let frames = root.join("frames");
    std::fs::create_dir_all(&frames).map_err(|e| format!("cannot create {}: {e}", frames.display()))?;
    for e in std::fs::read_dir(&frames).into_iter().flatten().flatten() {
        let _ = std::fs::remove_file(e.path());
    }

    // stdin lines go to the UI thread through a channel; the timer drains it.
    let (tx, rx) = mpsc::channel::<String>();
    let native_armed = Arc::new(AtomicBool::new(false));
    if a.render.is_none() {
        let tx_native = tx.clone();
        let armed_native = native_armed.clone();
        std::thread::spawn(move || native_pipe_client(tx_native, armed_native));
    }
    if a.render.is_none() {
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
                wake_ui();
            }
            let _ = tx.send(r#"{"t":"quit"}"#.into());
        });
    }

    let game = a.pid.and_then(|pid| unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid).ok() });
    let hwnd = create_window()?;
    WAKE_HWND.store(hwnd.0 as isize, Ordering::Relaxed);
    let host = Host {
        hwnd,
        root: root.clone(),
        frames,
        debug: a.debug,
        rx,
        game,
        view: None,
        app: None,
        home_url: None,
        files: Default::default(),
        seq: 0,
        last_hash: 0,
        last_capture: Instant::now(),
        capturing: false,
        capture_started: None,
        tick_sync: false,
        tick_pending: false,
        screencast: false,
        screencast_pending: None,
        screencast_valid_frames: 0,
        screencast_invalid_frames: 0,
        screencast_invalid_since_valid: 0,
        screencast_started: None,
        screencast_last_valid: None,
        screencast_first_invalid_since_valid: None,
        pending_mobile: None,
        mobile_mode: false,
        pending_reapply_device: false,
        native_active: false,
        last_app_home: None,
        page_w: coords::DEFAULT_WIDTH,
        page_h: coords::DEFAULT_HEIGHT,
        mouse: input::MouseState::new(),
        native_cursor_inside: false,
        native_cursor_x: 0.5,
        native_cursor_y: 0.5,
        native_cursor_buttons: 0,
        native_cursor_seq: 0,
        mouse_queue: std::collections::VecDeque::new(),
        active_mouse_batch: None,
        mouse_dispatching: false,
        mouse_inflight: 0,
        mouse_inflight_since: None,
        mouse_inflight_timeouts: 0,
        render: a.render.as_ref().map(|_| (a.frames, 0)),
        pad: a.pad.into_iter().collect(),
        next_pad: Instant::now() + Duration::from_millis(1500),
        quit: false,
        native_armed,
    };
    HOST.with(|h| *h.borrow_mut() = Some(host));
    if a.demo {
        DEMO.with(|d| *d.borrow_mut() = Some((2_450, 18_320)));
    }

    send(json!({"t": "apps", "list": apps::scan(&root)}));
    if let Some(app) = a.render {
        open(&app);
    }
    log("phone-kit-host ready");

    unsafe {
        SetTimer(Some(hwnd), 1, 4, None);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            if with_host(|h| h.quit).unwrap_or(true) {
                break;
            }
        }
    }
    with_host(|h| {
        if let Some(v) = h.view.take() {
            unsafe {
                let _ = v.controller.Close();
            }
        }
    });
    unsafe { timeEndPeriod(1); }
    Ok(())
}

#[link(name = "winmm")]
extern "system" {
    fn timeBeginPeriod(uPeriod: u32) -> u32;
    fn timeEndPeriod(uPeriod: u32) -> u32;
}

fn create_window() -> Result<HWND, String> {
    unsafe {
        let instance = GetModuleHandleW(None).map_err(|e| e.to_string())?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            lpszClassName: w!("PhoneKitHost"),
            ..Default::default()
        };
        RegisterClassW(&class);
        // A real, shown window far off screen: WebView2 keeps rendering it (a hidden one is throttled).
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("PhoneKitHost"),
            w!("phone-kit"),
            WS_POPUP,
            -20000,
            -20000,
            W,
            H,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .map_err(|e| e.to_string())?;
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        Ok(hwnd)
    }
}

extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_TIMER || msg == WM_WAKE {
        tick();
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

/// Drains queued commands. Consecutive plain pointer moves are coalesced so a burst of pipe
/// events costs one CDP round-trip instead of a backlog of stale
/// positions.
fn drain_commands(lines: Vec<String>) {
    let mut pending_move: Option<Value> = None;
    let mut held_buttons = with_host(|h| h.mouse.buttons()).unwrap_or(0);
    for line in lines {
        match serde_json::from_str::<Value>(&line) {
            Ok(v) => {
                if v["t"].as_str() == Some("native_mouse")
                    && v["inside"].as_bool() != Some(false)
                    && v["wheel"].as_f64().unwrap_or(0.0) == 0.0
                {
                    let buttons = v["buttons"].as_u64().unwrap_or(0) as u32;
                    // A move-only event keeps the same held-button mask as the Host state.
                    // Press/release edges carry a different mask and must never be skipped.
                    if buttons == held_buttons {
                        pending_move = Some(v);
                        continue;
                    }
                }
                if let Some(pm) = pending_move.take() { command(&pm); }
                if v["t"].as_str() == Some("native_mouse") {
                    held_buttons = v["buttons"].as_u64().unwrap_or(0) as u32;
                }
                command(&v);
            }
            Err(e) => log(format!("bad command ({e}): {line}")),
        }
    }
    if let Some(pm) = pending_move.take() { command(&pm); }
}

const SCREENCAST_FALLBACK_AFTER: Duration = Duration::from_millis(1800);

/// Fallback is driven by valid frames and the start of the current invalid-frame streak.
/// - No valid frame since start (including a stream of wrong-sized frames) -> fall back
///   once SCREENCAST_FALLBACK_AFTER has elapsed since the screencast started.
/// - A static page with at least one valid frame and no invalid frame -> never fall back.
/// - After a valid frame, the first invalid-sized frame starts a timer; if no valid frame
///   arrives before SCREENCAST_FALLBACK_AFTER elapses from that first invalid frame, fall back.
///   A valid frame clears the timer.
fn screencast_needs_fallback(
    started_age: Duration,
    valid_frames: u64,
    first_invalid_age: Option<Duration>,
) -> bool {
    if valid_frames == 0 {
        return started_age > SCREENCAST_FALLBACK_AFTER;
    }
    first_invalid_age.is_some_and(|age| age > SCREENCAST_FALLBACK_AFTER)
}

/// Frequent tick: commands, the game's health, and a capture when one is due.
fn tick() {
    if STARTING.with(|s| s.get()) {
        return;
    }
    let lines: Vec<String> = with_host(|h| h.rx.try_iter().collect()).unwrap_or_default();
    drain_commands(lines);
    deliver_pending_screencast();
    mouse_dispatch_watchdog();
    let game_gone = with_host(|h| {
        h.game.is_some_and(|g| unsafe { WaitForSingleObject(g, 0) } == WAIT_OBJECT_0)
    })
    .unwrap_or(false);
    if game_gone {
        log("the game is gone; quitting");
        with_host(|h| h.quit = true);
        unsafe { PostQuitMessage(0) };
        return;
    }
    let press = with_host(|h| {
        if h.view.is_none() || h.pad.is_empty() || Instant::now() < h.next_pad {
            return None;
        }
        h.next_pad = Instant::now() + Duration::from_millis(400);
        h.pad.pop_front()
    })
    .flatten();
    if let Some(b) = press {
        log(format!("pad {b}"));
        post_to_page(&json!({"t": "pad", "b": b}));
    }
    let pending_mode = with_host(|h| h.pending_mobile.take()).flatten();
    if let Some(mobile) = pending_mode {
        log(format!("page asked for browser mode: mobile={mobile}"));
        if let Some(view) = with_host(|h| h.view.clone()).flatten() {
            apply_device_mode(&view, mobile);
        }
    }
    let reapply_device = with_host(|h| {
        if h.pending_reapply_device {
            h.pending_reapply_device = false;
            Some(h.mobile_mode)
        } else {
            None
        }
    })
    .flatten();
    if let Some(mobile) = reapply_device {
        if let Some(view) = with_host(|h| h.view.clone()).flatten() {
            log(format!("navigation dropped device metrics; reapplying override (mobile={mobile})"));
            apply_device_mode(&view, mobile);
        }
    }
    let screencast_active = with_host(|h| h.screencast).unwrap_or(false);
    if screencast_active {
        let fallback = with_host(|h| {
            if h.app.is_none() { return false; }
            let Some(started) = h.screencast_started else { return false; };
            screencast_needs_fallback(
                started.elapsed(),
                h.screencast_valid_frames,
                h.screencast_first_invalid_since_valid.map(|t| t.elapsed()),
            )
        })
        .unwrap_or(false);
        if fallback {
            let stats = with_host(|h| {
                (h.screencast_valid_frames, h.screencast_invalid_frames,
                 h.screencast_last_valid.map(|t| t.elapsed().as_millis()),
                 h.screencast_first_invalid_since_valid.map(|t| t.elapsed().as_millis()))
            })
            .unwrap_or((0, 0, None, None));
            log(format!(
                "screencast has no usable frames (valid={}, invalid={}, last_valid_ms={:?}, invalid_wait_ms={:?}); falling back to CapturePreview",
                stats.0, stats.1, stats.2, stats.3
            ));
            with_host(|h| {
                h.screencast = false;
                h.screencast_pending = None;
                h.screencast_started = None;
                h.screencast_last_valid = None;
                h.screencast_invalid_since_valid = 0;
                h.screencast_first_invalid_since_valid = None;
            });
            let view = with_host(|h| h.view.clone()).flatten();
            if let Some(view) = view {
                stop_screencast(&view);
            }
        }
    } else {
        let stalled = with_host(|h| {
            h.capturing && h.capture_started.is_some_and(|t| t.elapsed() > Duration::from_millis(1500))
        })
        .unwrap_or(false);
        if stalled {
            log("capture preview timed out; retrying");
            with_host(|h| {
                h.capturing = false;
                h.capture_started = None;
            });
        }
        let due = with_host(|h| {
            if h.view.is_none() || h.app.is_none() || h.capturing {
                return false;
            }
            if h.render.is_some() || !h.tick_sync {
                h.last_capture.elapsed() >= CAPTURE_EVERY
            } else {
                h.tick_pending
            }
        })
        .unwrap_or(false);
        if due {
            with_host(|h| h.tick_pending = false);
            start_capture();
        }
    }
}

#[link(name = "kernel32")]
extern "system" {
    fn PeekNamedPipe(
        hnamedpipe: *mut core::ffi::c_void,
        lpbuffer: *mut core::ffi::c_void,
        nbuffersize: u32,
        lpbytesread: *mut u32,
        lptotalbytesavail: *mut u32,
        lpbytesleftthismessage: *mut u32,
    ) -> i32;
}

/// Connects the native ViceHook ASI. The ASI owns input capture; this thread only
/// transports JSON-lines and mirrors whether a phone app is open.
///
/// One thread does both directions. The pipe handle is synchronous: a blocking read on it
/// holds the pipe object and makes every write on the same pipe wait forever, which used to
/// swallow ARM 1. So input is polled with PeekNamedPipe and only read when bytes are there.
fn native_pipe_client(tx: mpsc::Sender<String>, armed: Arc<AtomicBool>) {
    use std::fs::OpenOptions;
    use std::io::Read;
    use std::os::windows::io::AsRawHandle;
    use std::thread;
    use std::time::Duration;
    let path = r"\\.\pipe\PhoneKitNativeInput";
    let mut last_connect_log = Instant::now() - Duration::from_secs(10);
    loop {
        let file = match OpenOptions::new().read(true).write(true).open(path) {
            Ok(f) => {
                log("native input: named pipe connection opened");
                f
            },
            Err(e) => {
                if last_connect_log.elapsed() >= Duration::from_secs(5) {
                    log(format!("native input: waiting for named pipe; open failed: {e}"));
                    last_connect_log = Instant::now();
                }
                thread::sleep(Duration::from_millis(750));
                continue;
            }
        };
        let _ = tx.send(r#"{"t":"native_status","event":"pipe_connected","detail":"Host connected to PhoneKitNativeInput"}"#.to_string());
        let mut last: Option<bool> = None;
        let mut partial = String::new();
        let mut buf = [0u8; 2048];
        let mut connected = true;
        while connected {
            let now = armed.load(Ordering::Acquire);
            if last != Some(now) {
                let arm = if now { 1 } else { 0 };
                log(format!("host pipe armed={} -> ARM {arm}", now));
                let mut w = &file;
                match writeln!(w, "ARM {arm}").and_then(|_| w.flush()) {
                    Ok(()) => log(format!("native input: sent ARM {arm}")),
                    Err(e) => { log(format!("native input: failed to send ARM {arm}: {e}")); connected = false; break; }
                }
                last = Some(now);
            }
            let mut avail: u32 = 0;
            let ok = unsafe {
                PeekNamedPipe(file.as_raw_handle() as *mut core::ffi::c_void, std::ptr::null_mut(), 0, std::ptr::null_mut(), &mut avail, std::ptr::null_mut())
            };
            if ok == 0 {
                connected = false;
                break;
            }
            if avail == 0 {
                thread::sleep(Duration::from_millis(2));
                continue;
            }
            let mut r = &file;
            match r.read(&mut buf) {
                Ok(0) | Err(_) => { connected = false; }
                Ok(n) => {
                    partial.push_str(&String::from_utf8_lossy(&buf[..n]));
                    let mut got_line = false;
                    while let Some(pos) = partial.find('\n') {
                        let mut line: String = partial.drain(..=pos).collect();
                        if line.ends_with('\n') { line.pop(); }
                        if line.ends_with('\r') { line.pop(); }
                        if !line.is_empty() {
                            got_line = true;
                            if tx.send(line).is_err() { connected = false; break; }
                        }
                    }
                    if got_line { wake_ui(); }
                    if partial.len() > 65536 { partial.clear(); }
                }
            }
        }
        log("native input: named pipe disconnected");
        let _ = tx.send(r#"{"t":"native_status","event":"pipe_disconnected","detail":"Host lost PhoneKitNativeInput connection"}"#.to_string());
        thread::sleep(Duration::from_millis(300));
    }
}

fn command(v: &Value) {
    let t = v["t"].as_str().unwrap_or("");
    // Every pointer move would otherwise turn into a disk log write at input polling rate.
    if t != "native_mouse" && t != "tick" {
        log(format!("host cmd: {} {}", t, v));
    }
    match t {
        "hello" | "apps" => {
            let root = with_host(|h| h.root.clone()).unwrap();
            send(json!({"t": "apps", "list": apps::scan(&root)}));
        }
        "open" => {
            if let Some(app) = v["app"].as_str() {
                open(app);
            }
        }
        "close" => close(),
        // One message per rendered phone frame from the Luau runtime. Once seen,
        // capture is paced by these game ticks instead of free-running.
        "tick" => {
            let cursor = with_host(|h| {
                h.tick_sync = true;
                h.tick_pending = true;
                if h.native_active {
                    Some(json!({
                        "t": "native_cursor",
                        "inside": h.native_cursor_inside,
                        "x": h.native_cursor_x,
                        "y": h.native_cursor_y,
                        "buttons": h.native_cursor_buttons,
                        "seq": h.native_cursor_seq
                    }))
                } else { None }
            }).flatten();
            if let Some(cursor) = cursor { send(cursor); }
        },
        "navigate" => {
            if let Some(url) = v["url"].as_str() { navigate(url); }
        }
        // Keyboard/mouse (native input) navigation: Esc goes back in the external page's
        // history. Ordinary-mode R asks for return_app_home (RealWeb home first, then phone home).
        "browser_back" => browser_back(),
        "return_app_home" => return_app_home(),
        "quit" => {
            close();
            with_host(|h| h.quit = true);
            unsafe { PostQuitMessage(0) };
        }
        // Everything else is for the page: pad buttons, keys, pointer moves, replies to calls, events.
        "pad" | "key" | "pointer" | "click" | "scroll" | "reply" | "event" => post_to_page(v),
        "native_mouse" => {
            // Update the independent game-side cursor snapshot first, then enqueue trusted
            // CDP input for the page. Cursor rendering never waits for CDP completion.
            dispatch_native_mouse(v);
        },
        "native_key" => dispatch_native_key(v),
        "native_mode" => {
            let active = v["active"].as_bool().unwrap_or(false);
            with_host(|h| {
                h.native_active = active;
                if !active { h.native_cursor_inside = false; h.native_cursor_buttons = 0; }
            });
            if !active {
                // Ensure a lost mouse-up cannot leave Chromium holding a button.
                dispatch_native_mouse(&json!({"inside":false}));
            }
            send(json!({"t":"native_mode","active":active}));
            post_to_page(v);
        },
        "native_error" => {
            log(format!("native input error: {}", v));
            send(v.clone());
        },
        "native_status" => {
            log(format!("native input status: {}", v));
            send(v.clone());
        },
        "native_return" => {
            send(json!({"t":"native_return"}));
        },
        "return_home" => {
            send(json!({"t":"return_home"}));
        },
        "retry" => {}
        other => log(format!("unknown command {other}")),
    }
}


// Native input is dispatched through Chromium's DevTools Input domain. This avoids
// pretending that DOM-created MouseEvent/KeyboardEvent objects are trusted input.
// Coordinates come from `coords`, button state from `input`, payloads from `protocol`.

struct MousePlan {
    css_x: f64,
    css_y: f64,
    cdp_x: f64,
    cdp_y: f64,
    update: input::Update,
    moved: bool,
    wheel: f64,
    page_message: Value,
}

fn dispatch_native_mouse(v: &Value) {
    let Some(m) = protocol::NativeMouse::parse(v) else {
        log(format!("native mouse: bad message {v}"));
        return;
    };
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    // Publish the newest sample for the game-side overlay immediately. This state is
    // deliberately independent of the serialized CDP queue and its completion callback.
    with_host(|h| {
        h.native_cursor_inside = m.inside != Some(false);
        if h.native_cursor_inside {
            h.native_cursor_x = (m.x / coords::NORMALIZED_MAX).clamp(0.0, 1.0);
            h.native_cursor_y = (m.y / coords::NORMALIZED_MAX).clamp(0.0, 1.0);
            h.native_cursor_buttons = m.buttons;
        } else {
            h.native_cursor_buttons = 0;
        }
        h.native_cursor_seq = h.native_cursor_seq.wrapping_add(1);
    });
    // Do all state work inside the borrow, then release it before queuing CDP work.
    let plan = with_host(|h| {
        let vp = coords::Viewport::for_mode(h.mobile_mode, h.page_w, h.page_h);
        if m.inside == Some(false) {
            let update = h.mouse.leave();
            let (nx, ny) = h.mouse.last_position();
            let (css_x, css_y) = (nx * vp.inner_w, ny * vp.inner_h);
            let (cdp_x, cdp_y) = vp.css_to_cdp(css_x, css_y);
            return Some(MousePlan {
                css_x, css_y, cdp_x, cdp_y, update, moved: false, wheel: 0.0,
                page_message: v.clone(),
            });
        }
        let nx = (m.x / coords::NORMALIZED_MAX).clamp(0.0, 1.0);
        let ny = (m.y / coords::NORMALIZED_MAX).clamp(0.0, 1.0);
        let (css_x, css_y) = (nx * vp.inner_w, ny * vp.inner_h);
        let (cdp_x, cdp_y) = vp.css_to_cdp(css_x, css_y);
        let update = h.mouse.update(nx, ny, m.buttons, now_ms);
        Some(MousePlan {
            css_x, css_y, cdp_x, cdp_y, update, moved: true, wheel: m.wheel,
            page_message: v.clone(),
        })
    }).flatten();
    if let Some(plan) = plan {
        enqueue_mouse_plan(plan);
    }
}

fn enqueue_mouse_plan(plan: MousePlan) {
    let prior = plan.update.prior_buttons;
    let next = plan.update.effective_buttons;
    for s in &plan.update.suppressed {
        log(format!(
            "duplicate press suppressed: {} at ({:.1},{:.1}) +{}ms",
            s.button.name(), plan.css_x, plan.css_y, s.waited_ms
        ));
    }

    let mut actions = Vec::new();
    if plan.moved {
        // A move that shares a sample with a button edge must describe the state
        // BEFORE that edge. Sending `next` here marks the button as already held
        // on mouseMoved, before Chromium receives mousePressed/mouseReleased; this
        // can prevent the renderer from forming a normal click sequence.
        actions.push(protocol::cdp_mouse_moved(plan.cdp_x, plan.cdp_y, prior));
    }
    for t in &plan.update.transitions {
        let bit = t.button.bit();
        let typ = if t.down { "mousePressed" } else { "mouseReleased" };
        // CDP expects buttons to describe the state after this event.
        let held = if t.down { next } else { next & !bit };
        log(format!(
            "native mouse {typ} {} at ({:.1},{:.1}) css ({:.1},{:.1}) buttons {prior}->{next}",
            t.button.name(), plan.cdp_x, plan.cdp_y, plan.css_x, plan.css_y
        ));
        actions.push(protocol::cdp_mouse_button(
            typ, plan.cdp_x, plan.cdp_y, t.button.name(), held, 1
        ));
    }
    if plan.moved && plan.wheel != 0.0 {
        actions.push(protocol::cdp_mouse_wheel(
            plan.cdp_x, plan.cdp_y, 0.0, -plan.wheel, next
        ));
    }
    let move_only = plan.moved && plan.wheel == 0.0 && plan.update.transitions.is_empty();
    let batch = MouseBatch {
        actions,
        page_message: plan.page_message,
        move_only,
        next_action: 0,
        queued_at: Instant::now(),
    };

    let should_start = with_host(|h| {
        push_mouse_batch(&mut h.mouse_queue, batch);
        if h.mouse_dispatching {
            false
        } else {
            h.mouse_dispatching = true;
            true
        }
    }).unwrap_or(false);
    if should_start {
        advance_mouse_dispatch();
    }
}

fn push_mouse_batch(queue: &mut std::collections::VecDeque<MouseBatch>, batch: MouseBatch) {
    // Replace only the newest not-yet-dispatched move. Never coalesce across a click,
    // release, wheel event, or the currently in-flight CDP operation.
    if batch.move_only {
        if let Some(back) = queue.back_mut().filter(|b| b.move_only) {
            *back = batch;
            return;
        }
    }
    queue.push_back(batch);
}

/// Run exactly one CDP mouse command at a time. This prevents the 2 ms ASI sampler from
/// building an unbounded queue of stale `mouseMoved` commands when WebView2 is busy.
/// A run of pending move-only samples collapses to the latest position; discrete edges stay
/// FIFO. The game-side cursor overlay is updated from a separate latest-sample snapshot.
///
/// A heavily loaded page (video sites) can hold one command's completion for seconds, which
/// used to freeze clicks and button releases behind it. After MOUSE_ACK_TIMEOUT the
/// dispatcher stops waiting for that completion and moves on; the late completion belongs
/// to an older generation and is ignored.
const MOUSE_ACK_TIMEOUT: Duration = Duration::from_millis(120);
const MOUSE_ACK_MAX_TIMEOUTS: u32 = 3;

fn mouse_action_complete(gen: u64) {
    let current = with_host(|h| {
        if h.mouse_inflight == gen && h.mouse_inflight_since.is_some() {
            h.mouse_inflight_since = None;
            h.mouse_inflight_timeouts = 0;
            true
        } else {
            false
        }
    })
    .unwrap_or(false);
    if current {
        advance_mouse_dispatch();
    }
}

fn mouse_dispatch_watchdog() {
    let stalled = with_host(|h| {
        if !h.mouse_dispatching || h.mouse_inflight_timeouts >= MOUSE_ACK_MAX_TIMEOUTS {
            return false;
        }
        if !h.mouse_inflight_since.is_some_and(|t| t.elapsed() >= MOUSE_ACK_TIMEOUT) {
            return false;
        }
        h.mouse_inflight_timeouts += 1;
        h.mouse_inflight_since = None;
        h.mouse_inflight += 1; // a late completion of the old command must not advance the queue
        log(format!(
            "mouse dispatch: no CDP completion after {} ms; sending the next input",
            MOUSE_ACK_TIMEOUT.as_millis()
        ));
        true
    })
    .unwrap_or(false);
    if stalled {
        advance_mouse_dispatch();
    }
}

fn advance_mouse_dispatch() {
    enum Work {
        Action(ICoreWebView2, String, Option<u128>),
        Page(Value),
        Idle,
    }
    loop {
        let work = with_host(|h| {
            if h.active_mouse_batch.is_none() {
                h.active_mouse_batch = h.mouse_queue.pop_front();
            }
            let Some(batch) = h.active_mouse_batch.as_mut() else {
                h.mouse_dispatching = false;
                h.mouse_inflight_since = None;
                h.mouse_inflight_timeouts = 0;
                return Work::Idle;
            };
            if batch.next_action < batch.actions.len() {
                let first_action = batch.next_action == 0;
                let queued_ms = if first_action { Some(batch.queued_at.elapsed().as_millis()) } else { None };
                let params = batch.actions[batch.next_action].clone();
                batch.next_action += 1;
                if let Some(view) = h.view.as_ref() {
                    return Work::Action(view.webview.clone(), params, queued_ms);
                }
                // No WebView: discard stale input and reset the dispatcher so a later
                // browser session can accept mouse input normally.
                h.active_mouse_batch = None;
                h.mouse_queue.clear();
                h.mouse_dispatching = false;
                h.mouse_inflight_since = None;
                h.mouse_inflight_timeouts = 0;
                return Work::Idle;
            }
            let message = batch.page_message.clone();
            h.active_mouse_batch = None;
            Work::Page(message)
        });
        match work {
            Some(Work::Action(webview, params, queued_ms)) => {
                if let Some(ms) = queued_ms.filter(|ms| *ms >= 25) {
                    log(format!("mouse dispatch backlog: newest sample waited {ms} ms before CDP"));
                }
                // Every dispatched command gets a fresh generation. Its completion only
                // advances the queue while that generation is still the awaited one.
                let gen = with_host(|h| {
                    h.mouse_inflight += 1;
                    h.mouse_inflight_since = Some(Instant::now());
                    h.mouse_inflight
                })
                .unwrap_or(0);
                cdp_call_async_with_completion(
                    &webview,
                    "Input.dispatchMouseEvent",
                    &params,
                    Box::new(move || mouse_action_complete(gen)),
                );
                return;
            }
            Some(Work::Page(message)) => post_to_page(&message),
            Some(Work::Idle) | None => return,
        }
    }
}

fn dispatch_native_key(v: &Value) {
    let Some(Some(webview)) = with_host(|h| h.view.as_ref().map(|view| view.webview.clone())) else { return };
    let Some(k) = protocol::NativeKey::parse(v) else {
        log(format!("native key: bad message {v}"));
        return;
    };
    let (key, code) = native_key_names(k.vk, &k.text, k.shift);
    let typ = if k.down { "keyDown" } else { "keyUp" };
    let text = if k.down { k.text.as_str() } else { "" };
    let payload = json!({
        "type": typ, "key": key, "code": code,
        "windowsVirtualKeyCode": k.vk, "nativeVirtualKeyCode": k.vk,
        "modifiers": k.modifiers(), "text": text,
        "unmodifiedText": text, "autoRepeat": k.repeat,
        "isKeypad": false
    });
    // Fire-and-forget: a blocking wait here used to stall the host's message pump behind a
    // busy page, delaying the next typed key, click and frame delivery.
    cdp_call_async(&webview, "Input.dispatchKeyEvent", &payload.to_string());
}

fn native_key_names(vk: u32, text: &str, shift: bool) -> (String, String) {
    let special = match vk {
        8 => Some(("Backspace","Backspace")), 9 => Some(("Tab","Tab")),
        13 => Some(("Enter","Enter")), 16 => Some(("Shift","ShiftLeft")),
        17 => Some(("Control","ControlLeft")), 18 => Some(("Alt","AltLeft")),
        27 => Some(("Escape","Escape")), 32 => Some((" ","Space")),
        33 => Some(("PageUp","PageUp")), 34 => Some(("PageDown","PageDown")),
        35 => Some(("End","End")), 36 => Some(("Home","Home")),
        37 => Some(("ArrowLeft","ArrowLeft")), 38 => Some(("ArrowUp","ArrowUp")),
        39 => Some(("ArrowRight","ArrowRight")), 40 => Some(("ArrowDown","ArrowDown")),
        45 => Some(("Insert","Insert")), 46 => Some(("Delete","Delete")),
        20 => Some(("CapsLock","CapsLock")),
        112..=123 => {
            let n=vk-111;
            return (format!("F{n}"),format!("F{n}"));
        },
        _ => None
    };
    if let Some((k,c))=special { return (k.to_string(),c.to_string()); }
    if (0x41..=0x5A).contains(&vk) {
        let upper = (vk as u8) as char;
        return (if text.is_empty() { if shift {upper.to_string()} else {upper.to_ascii_lowercase().to_string()} } else {text.to_string()}, format!("Key{upper}"));
    }
    if (0x30..=0x39).contains(&vk) {
        let c=(vk as u8) as char;
        return (if text.is_empty(){c.to_string()}else{text.to_string()},format!("Digit{c}"));
    }
    if (0x60..=0x69).contains(&vk) {
        let c=(b'0'+(vk-0x60) as u8) as char;
        return (c.to_string(),format!("Numpad{c}"));
    }
    if !text.is_empty() { return (text.to_string(), String::new()); }
    ("Unidentified".to_string(), String::new())
}

fn post_to_page(v: &Value) {
    with_host(|h| {
        if let Some(view) = &h.view {
            let text = v.to_string();
            let text = CoTaskMemPWSTR::from(text.as_str());
            unsafe {
                if let Err(e) = view.webview.PostWebMessageAsJson(*text.as_ref().as_pcwstr()) {
                    log(format!("could not post to the page: {e}"));
                }
            }
        }
    });
}

fn open(app: &str) {
    log(format!("host open() begin: {app}"));
    let Some(root) = with_host(|h| h.root.clone()) else { return };
    let Some(entry) = apps::entry(&root, app) else {
        log(format!("no app {app}"));
        send(json!({"t": "exit", "app": app, "why": "missing"}));
        return;
    };
    if with_host(|h| h.view.is_none()).unwrap_or(false) {
        STARTING.with(|s| s.set(true));
        let made = create_view();
        STARTING.with(|s| s.set(false));
        match made {
            Ok(view) => {
                with_host(|h| h.view = Some(view));
            }
            Err(e) => {
                log(format!("WebView2 could not start: {e}"));
                send(json!({"t": "exit", "app": app, "why": "webview2"}));
                return;
            }
        }
    }
    let files = apps::files(&root, app);
    with_host(|h| {
        h.app = Some(app.to_string());
        h.home_url = None;
        h.last_app_home = None;
        h.native_armed.store(true, Ordering::Release);
        log("host open(): native_armed = true");
        h.files = files;
        h.last_hash = 0;
        h.capturing = false;
        h.capture_started = None;
        h.tick_pending = false;
        h.screencast = h.render.is_none();
        h.screencast_pending = None;
        h.screencast_valid_frames = 0;
        h.screencast_invalid_frames = 0;
        h.screencast_invalid_since_valid = 0;
        h.screencast_started = h.render.is_none().then(Instant::now);
        h.screencast_last_valid = None;
        h.screencast_first_invalid_since_valid = None;
        let view = h.view.as_ref().unwrap();
        let url = format!("https://{HOST_NAME}/apps/{app}/{entry}");
        h.home_url = Some(url.clone());
        let url = CoTaskMemPWSTR::from(url.as_str());
        unsafe {
            if let Ok(w8) = view.webview.cast::<ICoreWebView2_8>() {
                let _ = w8.SetIsMuted(false);
            }
            if let Err(e) = view.webview.Navigate(*url.as_ref().as_pcwstr()) {
                log(format!("navigate failed: {e}"));
            }
        }
    });
    log(format!("opened {app}"));
    if with_host(|h| h.screencast).unwrap_or(false) {
        if let Some(view) = with_host(|h| h.view.clone()).flatten() {
            start_screencast(&view);
        }
    }
}


/// Convert the current Evergreen Edge UA into an Android Chrome UA while retaining
/// the actual Chromium major/minor version supplied by the installed WebView2 runtime.
fn mobile_user_agent(desktop: &str) -> String {
    let version = desktop.split("Chrome/").nth(1)
        .and_then(|s| s.split_whitespace().next())
        .unwrap_or("120.0.0.0");
    format!("Mozilla/5.0 (Linux; Android 14; Mobile) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{version} Mobile Safari/537.36")
}

fn cdp_call(webview: &ICoreWebView2, method: &str, params: &str) {
    let webview = webview.clone();
    let method = method.to_string();
    let method_log = method.clone();
    let params = params.to_string();
    let result = CallDevToolsProtocolMethodCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| {
            let method_w = CoTaskMemPWSTR::from(method.as_str());
            let params_w = CoTaskMemPWSTR::from(params.as_str());
            unsafe {
                webview.CallDevToolsProtocolMethod(
                    *method_w.as_ref().as_pcwstr(),
                    *params_w.as_ref().as_pcwstr(),
                    &handler,
                ).map_err(webview2_com::Error::WindowsError)
            }
        }),
        Box::new(|code, _result| code),
    );
    if let Err(e) = result {
        log(format!("CDP call failed ({method_log}): {e:?}"));
    }
}

/// Apply device emulation to the WebView2 page. Output pixels and DPR come from display.toml;
/// the 345x603 CSS viewport stays fixed so responsive sites keep the same phone layout.
fn apply_device_mode(view: &View, mobile: bool) {
    with_host(|h| {
        h.mobile_mode = mobile;
    });
    let ua = if mobile {
        mobile_user_agent(&view.default_user_agent)
    } else {
        view.default_user_agent.clone()
    };
    if !ua.is_empty() {
        let ua_w = CoTaskMemPWSTR::from(ua.as_str());
        unsafe {
            if let Ok(settings) = view.webview.Settings() {
                if let Ok(settings2) = settings.cast::<ICoreWebView2Settings2>() {
                    if let Err(e) = settings2.SetUserAgent(*ua_w.as_ref().as_pcwstr()) {
                        log(format!("could not set browser User-Agent: {e}"));
                    }
                } else {
                    log("WebView2 Settings2 unavailable; User-Agent unchanged");
                }
            }
        }
    }

    if mobile {
        let metrics = json!({
            "width": display::CSS_WIDTH as u32,
            "height": display::CSS_HEIGHT as u32,
            "deviceScaleFactor": display::DEVICE_SCALE_FACTOR,
            "mobile": true,
            "screenWidth": display::CSS_WIDTH as u32,
            "screenHeight": display::CSS_HEIGHT as u32,
            "positionX": 0,
            "positionY": 0
        }).to_string();
        cdp_call(&view.webview, "Emulation.setDeviceMetricsOverride", &metrics);
        cdp_call(&view.webview, "Emulation.setTouchEmulationEnabled",
            r#"{"enabled":true,"maxTouchPoints":5}"#);
        log(format!("browser device mode: Android mobile ({}x{} CSS, DPR {}, {}x{} output, touch enabled)", display::CSS_WIDTH, display::CSS_HEIGHT, display::DEVICE_SCALE_FACTOR, W, H));
    } else {
        cdp_call(&view.webview, "Emulation.clearDeviceMetricsOverride", "{}");
        cdp_call(&view.webview, "Emulation.setTouchEmulationEnabled", r#"{"enabled":false}"#);
        log("browser device mode: desktop (native viewport, touch emulation disabled)");
    }
}

fn navigate(raw: &str) {
    let mut url = raw.trim().to_string();
    if url.is_empty() || url.len() > 4096 { return; }
    if !url.contains("://") {
        if url.contains(' ') || !url.contains('.') {
            url = format!("https://www.google.com/search?q={}", urlencoding_fallback(&url));
        } else {
            url = format!("https://{url}");
        }
    }
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) {
        log("blocked non-http(s) browser navigation");
        return;
    }
    with_host(|h| {
        if let Some(view) = &h.view {
            let wide = CoTaskMemPWSTR::from(url.as_str());
            unsafe {
                if let Err(e) = view.webview.Navigate(*wide.as_ref().as_pcwstr()) {
                    log(format!("browser navigation failed: {e}"));
                }
            }
        }
    });
}

/// Current top-level URL of the WebView. Used to tell external pages apart from the local
/// RealWeb home page so browser Back/Home shortcuts do not bounce unexpectedly.
fn current_source(webview: &ICoreWebView2) -> Option<String> {
    let mut uri = PWSTR::null();
    unsafe {
        if webview.Source(&mut uri).is_ok() {
            let s = CoTaskMemPWSTR::from(uri).to_string();
            if !s.is_empty() { return Some(s); }
        }
    }
    None
}

/// Keyboard/mouse mode Esc: go back in the external page's history. On RealWeb's own home
/// page there is nothing to go back to (history.back() would reopen the previous website),
/// so ignore it there.
fn browser_back() {
    let Some(view) = with_host(|h| h.view.clone()).flatten() else { return };
    if current_source(&view.webview).is_some_and(|u| u.starts_with(&format!("https://{HOST_NAME}/"))) {
        log("browser back ignored: already on RealWeb home");
        return;
    }
    unsafe {
        let mut can = windows::core::BOOL(0);
        match view.webview.CanGoBack(&mut can) {
            Ok(()) if can.as_bool() => match view.webview.GoBack() {
                Ok(()) => log("browser back: GoBack"),
                Err(e) => log(format!("browser back failed: {e}")),
            },
            Ok(()) => log("browser back: no previous page in history"),
            Err(e) => log(format!("browser back: CanGoBack failed: {e}")),
        }
    }
}

const APP_HOME_REQUEST_DEBOUNCE: Duration = Duration::from_millis(180);

fn is_duplicate_app_home_request(last: Option<Instant>, now: Instant) -> bool {
    last.is_some_and(|t| now.saturating_duration_since(t) < APP_HOME_REQUEST_DEBOUNCE)
}

/// Return from an external website to the app's local home page.
fn browser_home() {
    let Some((view, home)) = with_host(|h| {
        let home = h.home_url.clone()?;
        let view = h.view.clone()?;
        Some((view, home))
    }).flatten() else { return };
    if current_source(&view.webview).is_some_and(|u| u.starts_with(&format!("https://{HOST_NAME}/"))) {
        log("browser home ignored: already on RealWeb home");
        return;
    }
    log(format!("browser home: navigating to {home}"));
    navigate(&home);
}

/// Ordinary (non keyboard/mouse) mode R: on an external website, return to RealWeb's own
/// home page first; when already on the home page, tell the runtime to exit to the phone
/// home screen. The ASI, VISE key callback and Luau tick can all report the same R press,
/// so a short debounce collapses them into one action.
fn return_app_home() {
    let first = with_host(|h| {
        let now = Instant::now();
        if is_duplicate_app_home_request(h.last_app_home, now) {
            false
        } else {
            h.last_app_home = Some(now);
            true
        }
    }).unwrap_or(false);
    if !first { return; }
    let Some(view) = with_host(|h| h.view.clone()).flatten() else {
        send(json!({"t":"return_home"}));
        return;
    };
    if current_source(&view.webview).is_some_and(|u| u.starts_with(&format!("https://{HOST_NAME}/"))) {
        log("ordinary R on RealWeb home: returning to phone home");
        send(json!({"t":"return_home"}));
    } else {
        browser_home();
    }
}

fn urlencoding_fallback(input: &str) -> String {
    let mut out = String::new();
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { out.push(b as char); }
        else { out.push_str(&format!("%{b:02X}")); }
    }
    out
}

fn close() {
    let was_screencast = with_host(|h| {
        let mut was = false;
        if h.app.take().is_some() {
            h.home_url = None;
            h.last_app_home = None;
            was = h.screencast;
            h.screencast = false;
            h.screencast_pending = None;
            h.screencast_started = None;
            h.screencast_last_valid = None;
            h.screencast_invalid_since_valid = 0;
            h.screencast_first_invalid_since_valid = None;
            h.native_armed.store(false, Ordering::Release);
            h.capturing = false;
            h.capture_started = None;
            h.tick_pending = false;
            log("host close(): native_armed = false");
            if let Some(view) = &h.view {
                unsafe {
                    if let Ok(w8) = view.webview.cast::<ICoreWebView2_8>() {
                        let _ = w8.SetIsMuted(true);
                    }
                    let _ = view.webview.Navigate(w!("about:blank"));
                }
            }
            log("closed");
        }
        was
    })
    .unwrap_or(false);
    if was_screencast {
        if let Some(view) = with_host(|h| h.view.clone()).flatten() {
            stop_screencast(&view);
        }
    }
}

fn create_view() -> Result<View, String> {
    let (hwnd, root, debug, render) = with_host(|h| (h.hwnd, h.root.clone(), h.debug, h.render.is_some())).unwrap();
    // --render gets its own profile, so previews never touch the storage of the apps in the game.
    let data = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("phone-kit")
        .join(if render { "WebView2-render" } else { "WebView2" });
    let data_w = CoTaskMemPWSTR::from(data.to_string_lossy().as_ref());
    let options = CoreWebView2EnvironmentOptions::default();
    unsafe {
        options.set_additional_browser_arguments(
            "--disable-background-timer-throttling --disable-renderer-backgrounding \
             --disable-backgrounding-occluded-windows --autoplay-policy=no-user-gesture-required"
                .to_string(),
        );
    }
    let options: ICoreWebView2EnvironmentOptions = options.into();

    let (tx, rx) = mpsc::channel();
    CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| unsafe {
            CreateCoreWebView2EnvironmentWithOptions(None, *data_w.as_ref().as_pcwstr(), &options, &handler)
                .map_err(webview2_com::Error::WindowsError)
        }),
        Box::new(move |code, env| {
            code?;
            tx.send(env.ok_or_else(|| windows::core::Error::from(E_POINTER))).expect("channel");
            Ok(())
        }),
    )
    .map_err(|e| format!("{e:?}"))?;
    let env = rx.recv().map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;

    let (tx, rx) = mpsc::channel();
    CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| unsafe {
            env.CreateCoreWebView2Controller(hwnd, &handler).map_err(webview2_com::Error::WindowsError)
        }),
        Box::new(move |code, c| {
            code?;
            tx.send(c.ok_or_else(|| windows::core::Error::from(E_POINTER))).expect("channel");
            Ok(())
        }),
    )
    .map_err(|e| format!("{e:?}"))?;
    let controller = rx.recv().map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;

    unsafe {
        // Drive output density through RasterizationScale, not ZoomFactor: CapturePreview
        // captures the controller's physical pixels, while zoom would shrink the captured
        // image back to CSS size. Zoom stays 1.0 so CDP input coordinates are CSS pixels 1:1.
        // Failing to apply/verify this scale is fatal for this view: return an error so open()
        // reports "exit"/"webview2" and the runtime returns the player to the phone home screen
        // instead of showing a wrongly sized or frozen frame.
        let c3 = controller.cast::<ICoreWebView2Controller3>().map_err(|e| {
            format!("WebView2 Controller3 unavailable (RasterizationScale is required for {W}x{H}): {e}")
        })?;
        c3.SetShouldDetectMonitorScaleChanges(false)
            .map_err(|e| format!("SetShouldDetectMonitorScaleChanges(false) failed: {e}"))?;
        c3.SetRasterizationScale(display::DEVICE_SCALE_FACTOR)
            .map_err(|e| format!("SetRasterizationScale({}) failed: {e}", display::DEVICE_SCALE_FACTOR))?;
        let mut actual_scale = 0.0;
        c3.RasterizationScale(&mut actual_scale)
            .map_err(|e| format!("reading RasterizationScale failed: {e}"))?;
        log(format!(
            "WebView2 RasterizationScale requested={} actual={actual_scale:.3}",
            display::DEVICE_SCALE_FACTOR
        ));
        if (actual_scale - display::DEVICE_SCALE_FACTOR).abs() > 0.001 {
            return Err(format!(
                "RasterizationScale mismatch: requested {}, got {actual_scale:.3}",
                display::DEVICE_SCALE_FACTOR
            ));
        }
        controller.SetBounds(RECT { left: 0, top: 0, right: W, bottom: H }).map_err(|e| e.to_string())?;
        controller.SetZoomFactor(ZOOM).map_err(|e| e.to_string())?;
        controller.SetIsVisible(true).map_err(|e| e.to_string())?;
        if let Ok(c2) = controller.cast::<ICoreWebView2Controller2>() {
            let _ = c2.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { A: 255, R: 0, G: 0, B: 0 });
        }
    }
    let webview = unsafe { controller.CoreWebView2() }.map_err(|e| e.to_string())?;

    let default_user_agent;
    unsafe {
        let settings = webview.Settings().map_err(|e| e.to_string())?;
        default_user_agent = if let Ok(settings2) = settings.cast::<ICoreWebView2Settings2>() {
            let mut ua_ptr = PWSTR::null();
            if settings2.UserAgent(&mut ua_ptr).is_ok() {
                CoTaskMemPWSTR::from(ua_ptr).to_string()
            } else { String::new() }
        } else { String::new() };
        let _ = settings.SetAreDefaultContextMenusEnabled(false);
        let _ = settings.SetAreDevToolsEnabled(debug);
        let _ = settings.SetIsStatusBarEnabled(false);
        let _ = settings.SetIsZoomControlEnabled(false);
        let _ = settings.SetAreDefaultScriptDialogsEnabled(false);
        // Apps and the SDK are served from scripts\phone_kit as https://app.phone-kit/.
        let w3 = webview.cast::<ICoreWebView2_3>().map_err(|e| e.to_string())?;
        let folder = CoTaskMemPWSTR::from(root.to_string_lossy().as_ref());
        w3.SetVirtualHostNameToFolderMapping(
            w!("app.phone-kit"),
            *folder.as_ref().as_pcwstr(),
            COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_ALLOW,
        )
        .map_err(|e| e.to_string())?;
    }

    // The page SDK, put into every phone-kit page before its own scripts run.
    let sdk = std::fs::read_to_string(root.join("sdk").join("phone-kit.js"))
        .map_err(|e| format!("cannot read sdk/phone-kit.js: {e}"))?;
    let boot = format!("if (location.host === '{HOST_NAME}') {{\n{sdk}\n}}");
    let wv = webview.clone();
    AddScriptToExecuteOnDocumentCreatedCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| unsafe {
            let js = CoTaskMemPWSTR::from(boot.as_str());
            wv.AddScriptToExecuteOnDocumentCreated(*js.as_ref().as_pcwstr(), &handler)
                .map_err(webview2_com::Error::WindowsError)
        }),
        Box::new(|code, _id| code),
    )
    .map_err(|e| format!("{e:?}"))?;

    // Remote websites do not receive the privileged phone-kit bridge. They get a small
    // input adapter for CSS-coordinate click fallback and keyboard routing. The visible
    // native pointer is drawn separately by Luau on the phone render target, not in this page.
    let remote_keys = r##"if (window.chrome && window.chrome.webview) {
      (() => {
        if (window.top !== window) return;
        const W=()=>window.innerWidth||345, H=()=>window.innerHeight||603;
        let x=W()/2, y=H()/2, mode=false, buttons=0;
        let realDowns=0, claimedDowns=0, lastDownX=0, lastDownY=0, pendingClick=null;
        const downKeys=new Map();
        function dbg(s){try{window.chrome.webview.postMessage({t:'log',m:String(s)});}catch(_){}}
        // If Chromium's CDP mousedown never reaches the page for a press the Host sent, fall
        // back to a DOM click on whatever is under the in-page cursor, so buttons still work.
        function synthClick(xx,yy){
          const el=document.elementFromPoint(xx,yy);
          const d=el?((el.tagName||'?')+(el.id?'#'+el.id:'')+(el.dataset&&el.dataset.url?'['+el.dataset.url+']':'')):'null';
          dbg('fallback click @'+Math.round(xx)+','+Math.round(yy)+' -> '+d);
          if(!el)return;
          const base={bubbles:true,cancelable:true,composed:true,view:window,clientX:xx,clientY:yy,screenX:xx,screenY:yy,button:0,buttons:1,detail:1};
          try{
            el.dispatchEvent(new PointerEvent('pointerdown',Object.assign({},base,{pointerId:1,pointerType:'mouse',isPrimary:true})));
            el.dispatchEvent(new MouseEvent('mousedown',base));
            el.dispatchEvent(new PointerEvent('pointerup',Object.assign({},base,{pointerId:1,pointerType:'mouse',isPrimary:true,buttons:0})));
            el.dispatchEvent(new MouseEvent('mouseup',Object.assign({},base,{buttons:0})));
            el.dispatchEvent(new MouseEvent('click',Object.assign({},base,{buttons:0})));
            if(typeof el.focus==='function')try{el.focus();}catch(_){}
          }catch(e){dbg('fallback click error '+e);}
        }
        window.addEventListener('mousedown',e=>{
          if(e.isTrusted===false)return;
          realDowns++;lastDownX=e.clientX;lastDownY=e.clientY;
          if(mode)dbg('CDP mousedown @'+Math.round(e.clientX)+','+Math.round(e.clientY));
        },true);
        window.addEventListener('click',e=>{
          if(e.isTrusted===false)return;
          if(mode){const t=e.target||{};dbg('CDP click @'+Math.round(e.clientX)+','+Math.round(e.clientY)+' target='+(t.tagName||'?')+(t.id?'#'+t.id:'')+(t.dataset&&t.dataset.url?'['+t.dataset.url+']':''));}
        },true);
        function onPress(xx,yy){
          if(pendingClick)clearTimeout(pendingClick.timer);
          // One press must produce exactly one click (otherwise video players toggle twice:
          // play then pause). Each trusted CDP mousedown counts once towards at most one
          // press, and it does not matter whether the page hears about the press before or
          // after the CDP event arrives. 180 ms after the press: an unclaimed CDP mousedown
          // means Chromium already clicked for us; otherwise click under the cursor once.
          pendingClick={x:xx,y:yy,timer:setTimeout(()=>{
            const p=pendingClick;pendingClick=null;
            if(realDowns>claimedDowns){
              claimedDowns++;
              dbg('press '+Math.round(p.x)+','+Math.round(p.y)+' reached the page via CDP');
              const dx=Math.abs(lastDownX-p.x), dy=Math.abs(lastDownY-p.y);
              if(dx>8||dy>8)dbg('press CDP position offset: cursor '+Math.round(p.x)+','+Math.round(p.y)+' vs CDP '+Math.round(lastDownX)+','+Math.round(lastDownY));
              return;
            }
            dbg('press '+Math.round(p.x)+','+Math.round(p.y)+' no CDP mousedown -> clicking under cursor');
            synthClick(p.x,p.y);
          },180)};
        }
        const targetAt=()=>document.elementFromPoint(x,y);
        const opts=(button=0)=>({bubbles:true,cancelable:true,composed:true,view:window,clientX:x,clientY:y,screenX:x,screenY:y,button,buttons,detail:1});
        function move(px,py){
          // Position is also sent to Luau for an independent in-game overlay. This page
          // adapter only retains CSS coordinates for click fallback; it draws no cursor.
          x=Math.max(0,Math.min(W()-1,px));y=Math.max(0,Math.min(H()-1,py));
        }
        function button(button,pressed){
          const bit=button===0?1:(button===2?2:4);
          buttons=pressed?(buttons|bit):(buttons&~bit);
        }
        function key(m){ /* Native keyboard events are dispatched by WebView2 CDP in the Host. */ }
        function reportGeom(){
          try{window.chrome.webview.postMessage({t:'native_geom',w:W(),h:H(),dpr:window.devicePixelRatio||1});}catch(_){}
        }
        let geomTimer=null;
        function reportGeomSoon(){if(!mode||geomTimer)return;geomTimer=setTimeout(()=>{geomTimer=null;if(mode)reportGeom();},200);}
        window.addEventListener('resize',reportGeomSoon);
        if(window.visualViewport&&window.visualViewport.addEventListener)window.visualViewport.addEventListener('resize',reportGeomSoon);
        function setMode(active){
          const was=mode;mode=!!active;
          if(mode&&!was){dbg('adapter mode on: inner='+W()+'x'+H()+' dpr='+window.devicePixelRatio+' vv='+(window.visualViewport?Math.round(window.visualViewport.width)+'x'+Math.round(window.visualViewport.height)+'@'+Math.round(window.visualViewport.scale*100)+'%':'none')+' scroll='+Math.round(window.scrollX)+','+Math.round(window.scrollY));reportGeom();}
          if(was&&!mode){
            const t=document.activeElement||document.body;
            for(const [vk,k] of downKeys)try{t.dispatchEvent(new KeyboardEvent('keyup',{key:k,bubbles:true,cancelable:true}));}catch(_){}
            downKeys.clear();
            for(const [bit,b] of [[1,0],[2,2],[4,1]])if(buttons&bit)button(b,false);
            buttons=0;
          }
        }
        if(document.readyState==='loading')document.addEventListener('DOMContentLoaded',()=>{setMode(false);});else{setMode(false);}
        window.chrome.webview.addEventListener('message',e=>{
          const m=e.data||{};
          if(m.t==='native_mode'){setMode(m.active===true);return;}
          if(!mode)return;
          if(m.t==='native_mouse'){
            if(m.inside===false){for(const [bit,b] of [[1,0],[2,2],[4,1]])if(buttons&bit)button(b,false);buttons=0;return;}
            move((Number(m.x)||0)/65535*W(),(Number(m.y)||0)/65535*H());
            const next=Number(m.buttons)||0;
            if((next&1)&&!(buttons&1))onPress(x,y);
            for(const [bit,b] of [[1,0],[2,2],[4,1]])if(!!(buttons&bit)!==!!(next&bit))button(b,!!(next&bit));
            return;
          }
          if(m.t==='native_key')key(m);
        });
      })();
    }"##;
    let remote_keys_w = CoTaskMemPWSTR::from(remote_keys);
    let remote_webview = webview.clone();
    AddScriptToExecuteOnDocumentCreatedCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| unsafe {
            remote_webview.AddScriptToExecuteOnDocumentCreated(*remote_keys_w.as_ref().as_pcwstr(), &handler)
                .map_err(webview2_com::Error::WindowsError)
        }),
        Box::new(|code, _id| code),
    ).map_err(|e| format!("{e:?}"))?;

    // Messages from the page: calls into the game, closing the app, logs.
    unsafe {
        let mut token = 0i64;
        webview
            .add_WebMessageReceived(
                &WebMessageReceivedEventHandler::create(Box::new(|_wv, args| {
                    let Some(args) = args else { return Ok(()) };
                    // Parse first: plain "log" messages (the injected cursor adapter also runs
                    // on external pages) are accepted from any page; everything else only
                    // from the local app pages.
                    let mut msg = PWSTR::null();
                    if args.WebMessageAsJson(&mut msg).is_ok() {
                        let msg = CoTaskMemPWSTR::from(msg).to_string();
                        if let Ok(v) = serde_json::from_str::<Value>(&msg) {
                            if matches!(v["t"].as_str(), Some("log" | "native_geom")) {
                                from_page(v);
                                return Ok(());
                            }
                            let mut source = PWSTR::null();
                            if args.Source(&mut source).is_ok() {
                                let source = CoTaskMemPWSTR::from(source).to_string();
                                if !source.starts_with(&format!("https://{HOST_NAME}/")) {
                                    return Ok(());
                                }
                            }
                            from_page(v);
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )
            .map_err(|e| e.to_string())?;
        // Permit the local launcher and ordinary HTTP(S) destinations; block script/file/data schemes.
        webview
            .add_NavigationStarting(
                &NavigationStartingEventHandler::create(Box::new(|_wv, args| {
                    let Some(args) = args else { return Ok(()) };
                    let mut uri = PWSTR::null();
                    args.Uri(&mut uri)?;
                    let uri = CoTaskMemPWSTR::from(uri).to_string();
                    let lower = uri.to_ascii_lowercase();
                    if !(lower.starts_with(&format!("https://{HOST_NAME}/")) || lower.starts_with("https://") || lower.starts_with("http://") || uri == "about:blank") {
                        log(format!("refused unsafe navigation to {uri}"));
                        args.SetCancel(true)?;
                    }
                    Ok(())
                })),
                &mut token,
            )
            .map_err(|e| e.to_string())?;
        // A link that asks for a new window/tab opens in the same phone view instead.
        let nav_webview = webview.clone();
        webview
            .add_NewWindowRequested(
                &NewWindowRequestedEventHandler::create(Box::new(move |_wv, args| {
                    if let Some(args) = args {
                        args.SetHandled(true)?;
                        let mut uri = PWSTR::null();
                        if args.Uri(&mut uri).is_ok() {
                            let uri = CoTaskMemPWSTR::from(uri).to_string();
                            let lower = uri.to_ascii_lowercase();
                            if lower.starts_with("https://") || lower.starts_with("http://") {
                                let wide = CoTaskMemPWSTR::from(uri.as_str());
                                let _ = nav_webview.Navigate(*wide.as_ref().as_pcwstr());
                            } else {
                                log(format!("refused new window for {uri}"));
                            }
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )
            .map_err(|e| e.to_string())?;
        // A new document (external page, link click, reopen) starts with the page input
        // adapter switched off; re-arm it when native input is still active. The visible
        // cursor itself is rendered by Luau and does not depend on this document script.
        let done_webview = webview.clone();
        webview
            .add_NavigationCompleted(
                &NavigationCompletedEventHandler::create(Box::new(move |_wv, args| {
                    let mut ok = false;
                    if let Some(a) = args.as_ref() {
                        let mut b: i32 = 0;
                        if unsafe { a.IsSuccess((&mut b as *mut i32).cast()) }.is_ok() { ok = b != 0; }
                    }
                    log(format!("navigation completed (success={ok})"));
                    with_host(|h| h.pending_reapply_device = true);
                    if with_host(|h| h.native_active).unwrap_or(false) {
                        let msg = json!({"t":"native_mode","active":true});
                        let msg = msg.to_string();
                        let text = CoTaskMemPWSTR::from(msg.as_str());
                        unsafe { let _ = done_webview.PostWebMessageAsJson(*text.as_ref().as_pcwstr()); }
                    }
                    Ok(())
                })),
                &mut token,
            )
            .map_err(|e| e.to_string())?;
    }
    log("WebView2 started");
    let screencast_receiver = unsafe { webview.GetDevToolsProtocolEventReceiver(w!("Page.screencastFrame")) }
        .map_err(|e| format!("screencast receiver: {e}"))?;
    let mut screencast_token = 0i64;
    unsafe {
        screencast_receiver
            .add_DevToolsProtocolEventReceived(
                &DevToolsProtocolEventReceivedEventHandler::create(Box::new(|_wv, args| {
                    if let Some(args) = args.as_ref() {
                        let mut json = PWSTR::null();
                        if args.ParameterObjectAsJson(&mut json).is_ok() {
                            let text = CoTaskMemPWSTR::from(json).to_string();
                            on_screencast_event(&text);
                        }
                    }
                    Ok(())
                })),
                &mut screencast_token,
            )
            .map_err(|e| format!("add screencast event: {e}"))?;
    }
    let view = View { controller, webview, default_user_agent, screencast_receiver };
    apply_device_mode(&view, true); // Mobile mode is the default for every newly opened browser session.
    Ok(view)
}

fn from_page(v: Value) {
    let app = with_host(|h| h.app.clone()).flatten();
    match v["t"].as_str().unwrap_or("") {
        "call" if v["fn"].as_str().is_some_and(|f| f.starts_with("file.")) => post_to_page(&file_call(&v)),
        "call" if DEMO.with(|d| d.borrow().is_some()) => post_to_page(&demo_reply(&v)),
        "call" => send(json!({
            "t": "call",
            "id": v["id"],
            "app": app,
            "fn": v["fn"],
            "args": v.get("args").cloned().unwrap_or(json!([])),
        })),
        "navigate" => {
            if let Some(url) = v["url"].as_str() { navigate(url); }
        }
        "mode" => {
            let mobile = v["mobile"].as_bool().unwrap_or(true);
            // Never run cdp_call (a blocking wait) inside the WebView2 message callback:
            // it deadlocked the renderer. The timer applies it on the next tick instead.
            with_host(|h| h.pending_mobile = Some(mobile));
        }
        "native_geom" => {
            if let Some(g) = protocol::PageGeom::parse(&v) {
                with_host(|s| { s.page_w = g.w; s.page_h = g.h; });
                log(format!("page geometry: {}x{}", g.w, g.h));
            }
        }
        "exit" => send(json!({"t": "exit", "app": app})),
        "emit" => send(json!({"t": "emit", "app": app, "name": v["name"], "v": v["v"]})),
        "log" => log(format!("[{}] {}", app.unwrap_or_default(), v["m"].as_str().unwrap_or(""))),
        other => log(format!("unknown page message {other}")),
    }
}

const FILE_READ_MAX: u64 = 4 << 20;
const FILE_WRITE_MAX: usize = 64 << 10;

/// file.read(name), file.append(name, text), file.write(name, text): only the files the app's app.json
/// names, with the access it gives. Answered here; the game is not involved.
fn file_call(v: &Value) -> Value {
    let id = v["id"].clone();
    let reply = |ok: bool, val: Value| json!({"t": "reply", "id": id, "ok": ok, "v": val});
    let op = v["fn"].as_str().unwrap_or("").trim_start_matches("file.");
    let name = v["args"][0].as_str().unwrap_or("");
    let Some((paths, access)) = with_host(|h| h.files.get(name).cloned()).flatten() else {
        return reply(false, json!(format!("no file {name} in app.json")));
    };
    // The first candidate that exists, else the first whose folder exists.
    let found = paths.iter().find(|p| p.is_file()).or_else(|| paths.iter().find(|p| p.parent().is_some_and(Path::is_dir)));
    let Some(path) = found.cloned() else {
        return reply(false, json!(format!("{name}: its folder does not exist")));
    };
    match op {
        "read" => match std::fs::metadata(&path) {
            Err(_) => reply(true, Value::Null),
            Ok(m) if m.len() > FILE_READ_MAX => reply(false, json!(format!("{name} is too big"))),
            Ok(_) => match std::fs::read(&path) {
                Ok(bytes) => reply(true, json!(String::from_utf8_lossy(&bytes))),
                Err(_) => reply(true, Value::Null), // being replaced right now: like missing, ask again
            },
        },
        "append" | "write" => {
            let wanted = if op == "append" { apps::Access::Append } else { apps::Access::Write };
            if access != wanted {
                return reply(false, json!(format!("{name} is not open for {op}")));
            }
            let text = v["args"][1].as_str().unwrap_or("");
            if text.len() > FILE_WRITE_MAX {
                return reply(false, json!("too much text"));
            }
            let done = if op == "append" {
                std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&path)
                    .and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes()))
            } else {
                write_atomic(path.parent().unwrap(), &path.file_name().unwrap().to_string_lossy(), text.as_bytes())
            };
            match done {
                Ok(()) => reply(true, json!(true)),
                Err(e) => reply(false, json!(e.to_string())),
            }
        }
        _ => reply(false, json!(format!("unknown call file.{op}"))),
    }
}

/// A sample answer to a built-in game call (--demo).
fn demo_reply(v: &Value) -> Value {
    let id = v["id"].clone();
    DEMO.with(|d| {
        let mut d = d.borrow_mut();
        let (wallet, bank) = d.as_mut().expect("demo mode");
        let money = |w: i64, b: i64| json!({"wallet": w, "bank": b});
        match v["fn"].as_str().unwrap_or("") {
            "money.get" => json!({"t": "reply", "id": id, "ok": true, "v": money(*wallet, *bank)}),
            "money.move" => {
                let amount = v["args"][0].as_i64().unwrap_or(0);
                let (from, to) = if amount > 0 { (&mut *wallet, &mut *bank) } else { (&mut *bank, &mut *wallet) };
                if *from < amount.abs() {
                    json!({"t": "reply", "id": id, "ok": false, "v": "not enough money"})
                } else {
                    *from -= amount.abs();
                    *to += amount.abs();
                    json!({"t": "reply", "id": id, "ok": true, "v": money(*wallet, *bank)})
                }
            }
            "clock" => json!({"t": "reply", "id": id, "ok": true, "v": {"hour": 20, "minute": 34}}),
            "phone.version" => json!({"t": "reply", "id": id, "ok": true, "v": env!("CARGO_PKG_VERSION")}),
            _ => json!({"t": "reply", "id": id, "ok": true, "v": null}),
        }
    })
}

fn start_capture() {
    let started = with_host(|h| {
        let view = h.view.as_ref()?;
        h.capturing = true;
        h.capture_started = Some(Instant::now());
        h.last_capture = Instant::now();
        Some(view.webview.clone())
    })
    .flatten();
    if let Some(webview) = started {
        if let Err(e) = capture::jpeg(&webview, Box::new(done_capture)) {
            log(format!("capture failed: {e}"));
            with_host(|h| h.capturing = false);
        }
    }
}

fn done_capture(bytes: Option<Vec<u8>>) {
    let next = with_host(|h| {
        h.capturing = false;
        h.capture_started = None;
        let bytes = bytes?;
        h.app.as_ref()?;
        match capture::jpeg_dimensions(&bytes) {
            Some((width, height)) if width == W as u32 && height == H as u32 => {},
            Some((width, height)) => {
                log(format!("capture dimension mismatch: got {width}x{height}, expected {W}x{H}; frame discarded"));
                return None;
            }
            None => {
                log("capture returned an invalid JPEG or no dimension header; frame discarded");
                return None;
            }
        }
        // FNV-1a is much cheaper than SipHash over a full-frame JPEG on the UI thread, where
        // every millisecond delays both the next capture and queued input.
        let mut hash: u64 = 0xcbf29ce484222325;
        for &b in &bytes {
            hash ^= b as u64;
            hash = hash.wrapping_mul(0x100000001b3);
        }
        if hash == h.last_hash && h.render.is_none() {
            return None;
        }
        h.last_hash = hash;
        h.seq += 1;
        let name = format!("f{}.jpg", h.seq % FRAME_SLOTS);
        Some((h.frames.clone(), name, bytes, h.seq))
    })
    .flatten();
    wake_ui();
    let Some((dir, name, bytes, seq)) = next else { return };
    if let Err(e) = write_atomic(&dir, &name, &bytes) {
        log(format!("cannot write a frame: {e}"));
        return;
    }
    send(json!({"t": "frame", "path": format!("phone_kit/frames/{name}"), "seq": seq, "bytes": bytes.len()}));
    let finished = with_host(|h| {
        if let Some((want, got)) = &mut h.render {
            *got += 1;
            if *got >= *want {
                h.quit = true;
                return true;
            }
        }
        false
    })
    .unwrap_or(false);
    if finished {
        unsafe { PostQuitMessage(0) };
    }
}

/// Fire-and-forget CDP call: unlike cdp_call it does not pump messages waiting for the
/// result, so it is safe to call from a WebView2 event callback (where a nested wait
/// deadlocks the screencast ack).
fn cdp_call_async(webview: &ICoreWebView2, method: &str, params: &str) {
    let method_w = CoTaskMemPWSTR::from(method);
    let params_w = CoTaskMemPWSTR::from(params);
    let method_log = method.to_string();
    let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |code, _result| {
        if let Err(e) = code {
            log(format!("CDP call failed ({method_log}): {e:?}"));
        }
        Ok(())
    }));
    unsafe {
        if let Err(e) = webview.CallDevToolsProtocolMethod(
            *method_w.as_ref().as_pcwstr(),
            *params_w.as_ref().as_pcwstr(),
            &handler,
        ) {
            log(format!("CDP call failed to start ({method}): {e:?}"));
        }
    }
}

/// Async CDP call with a one-shot completion. The completion is also invoked when WebView2
/// refuses to start the command, so serialized input cannot become permanently stuck.
fn cdp_call_async_with_completion(
    webview: &ICoreWebView2,
    method: &str,
    params: &str,
    completion: Box<dyn FnOnce() + Send>,
) {
    let method_w = CoTaskMemPWSTR::from(method);
    let params_w = CoTaskMemPWSTR::from(params);
    let method_log = method.to_string();
    let completion = Arc::new(Mutex::new(Some(completion)));
    let callback_completion = completion.clone();
    let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |code, _result| {
        if let Err(e) = code {
            log(format!("CDP call failed ({method_log}): {e:?}"));
        }
        let done = callback_completion.lock().ok().and_then(|mut slot| slot.take());
        if let Some(done) = done { done(); }
        Ok(())
    }));
    let started = unsafe {
        webview.CallDevToolsProtocolMethod(
            *method_w.as_ref().as_pcwstr(),
            *params_w.as_ref().as_pcwstr(),
            &handler,
        )
    };
    if let Err(e) = started {
        log(format!("CDP call failed to start ({method}): {e:?}"));
        let done = completion.lock().ok().and_then(|mut slot| slot.take());
        if let Some(done) = done { done(); }
    }
}

fn start_screencast(view: &View) {
    let params = json!({
        "format": "jpeg",
        "quality": 80,
        "maxWidth": W,
        "maxHeight": H,
        "everyNthFrame": 1
    })
    .to_string();
    cdp_call_async(&view.webview, "Page.startScreencast", &params);
}

fn stop_screencast(view: &View) {
    cdp_call_async(&view.webview, "Page.stopScreencast", "{}");
}

fn screencast_ack(session: i64) {
    let view = with_host(|h| h.view.clone()).flatten();
    if let Some(view) = view {
        cdp_call_async(&view.webview, "Page.screencastFrameAck", &format!(r#"{{"sessionId":{session}}}"#));
    }
}

fn on_screencast_event(text: &str) {
    let Ok(v) = serde_json::from_str::<Value>(text) else {
        log("screencast: bad event JSON");
        return;
    };
    let Some(data) = v["data"].as_str() else { return };
    let session = v["sessionId"].as_i64().unwrap_or(0);
    let Some(bytes) = capture::base64_decode(data) else {
        log("screencast: bad base64 payload");
        screencast_ack(session);
        return;
    };
    let dims = capture::jpeg_dimensions(&bytes);
    let valid_dims = matches!(dims, Some((w, h)) if w == W as u32 && h == H as u32);
    let byte_len = bytes.len();
    if !valid_dims {
        let first_invalid = with_host(|h| {
            if !h.screencast || h.app.is_none() {
                return false;
            }
            let first = h.screencast_invalid_frames == 0;
            h.screencast_invalid_frames += 1;
            if h.screencast_invalid_since_valid == 0 {
                h.screencast_first_invalid_since_valid = Some(Instant::now());
            }
            h.screencast_invalid_since_valid += 1;
            first
        })
        .unwrap_or(false);
        if first_invalid {
            log(format!("screencast frame dims {dims:?}, expected {W}x{H}; discarded (invalid frames do not count as progress)"));
        }
        screencast_ack(session);
        return;
    }
    let (keep, first_valid) = with_host(|h| {
        if !h.screencast || h.app.is_none() {
            return (false, false);
        }
        // Keep only the newest frame. Ack immediately (below) so Chromium has the next
        // painted frame ready before the game's next tick instead of waiting for the
        // previous frame to be consumed; the game still receives at most one frame per tick.
        h.screencast_pending = Some(bytes);
        let first = h.screencast_valid_frames == 0;
        h.screencast_valid_frames += 1;
        h.screencast_invalid_since_valid = 0;
        h.screencast_last_valid = Some(Instant::now());
        h.screencast_first_invalid_since_valid = None;
        (true, first)
    })
    .unwrap_or((false, false));
    screencast_ack(session);
    if first_valid {
        log(format!("screencast first valid frame: {dims:?} {byte_len} bytes"));
    }
    if keep {
        deliver_pending_screencast();
    }
}

/// Hands the newest captured frame to the game as soon as it arrives, so the Luau runtime
/// decodes it on its next render tick instead of one tick later. The runtime already keeps
/// only the newest frame (one decode per tick), so a burst still costs at most one picture
/// load per game tick; ticks are not needed as a gate here.
fn deliver_pending_screencast() {
    let ready = with_host(|h| {
        if h.app.is_none() {
            return None;
        }
        h.screencast_pending.take()
    })
    .flatten();
    let Some(bytes) = ready else { return };
    process_screencast_bytes(bytes);
}

fn process_screencast_bytes(bytes: Vec<u8>) {
    let next = with_host(|h| {
        h.app.as_ref()?;
        let mut hash: u64 = 0xcbf29ce484222325;
        for &b in &bytes {
            hash ^= b as u64;
            hash = hash.wrapping_mul(0x100000001b3);
        }
        if hash == h.last_hash && h.render.is_none() {
            return None;
        }
        h.last_hash = hash;
        h.seq += 1;
        let name = format!("f{}.jpg", h.seq % FRAME_SLOTS);
        Some((h.frames.clone(), name, bytes, h.seq))
    })
    .flatten();
    let Some((dir, name, bytes, seq)) = next else { return };
    if let Err(e) = write_atomic(&dir, &name, &bytes) {
        log(format!("cannot write a frame: {e}"));
        return;
    }
    send(json!({"t": "frame", "path": format!("phone_kit/frames/{name}"), "seq": seq, "bytes": bytes.len()}));
}

fn write_atomic(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = dir.join(format!("{name}.tmp"));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, dir.join(name))
}

#[cfg(test)]
mod mouse_dispatch_queue_tests {
    use super::*;

    fn batch(id: u64, move_only: bool) -> MouseBatch {
        MouseBatch {
            actions: vec![id.to_string()],
            page_message: json!({"sample": id}),
            move_only,
            next_action: 0,
            queued_at: Instant::now(),
        }
    }

    #[test]
    fn consecutive_pending_moves_keep_only_the_newest_sample() {
        let mut q = std::collections::VecDeque::new();
        push_mouse_batch(&mut q, batch(1, true));
        push_mouse_batch(&mut q, batch(2, true));
        push_mouse_batch(&mut q, batch(3, true));
        assert_eq!(q.len(), 1);
        assert_eq!(q.front().unwrap().actions[0], "3");
    }

    #[test]
    fn button_edge_prevents_move_coalescing_across_it() {
        let mut q = std::collections::VecDeque::new();
        push_mouse_batch(&mut q, batch(1, true));
        push_mouse_batch(&mut q, batch(2, false)); // press/release/wheel batch
        push_mouse_batch(&mut q, batch(3, true));
        assert_eq!(q.len(), 3);
        assert_eq!(q[0].actions[0], "1");
        assert_eq!(q[1].actions[0], "2");
        assert_eq!(q[2].actions[0], "3");
    }

    #[test]
    fn only_the_trailing_move_is_replaced() {
        let mut q = std::collections::VecDeque::new();
        push_mouse_batch(&mut q, batch(1, true));
        push_mouse_batch(&mut q, batch(2, false));
        push_mouse_batch(&mut q, batch(3, true));
        push_mouse_batch(&mut q, batch(4, true));
        assert_eq!(q.len(), 3);
        assert_eq!(q[2].actions[0], "4");
    }
}

#[cfg(test)]
mod screencast_fallback_tests {
    use super::*;

    fn ms(n: u64) -> Duration { Duration::from_millis(n) }

    #[test]
    fn no_frames_falls_back_after_timeout() {
        assert!(!screencast_needs_fallback(ms(1799), 0, None));
        assert!(screencast_needs_fallback(ms(1801), 0, None));
    }

    #[test]
    fn only_invalid_frames_fall_back() {
        assert!(!screencast_needs_fallback(ms(1500), 0, Some(ms(1400))));
        assert!(screencast_needs_fallback(ms(1801), 0, Some(ms(1700))));
    }

    #[test]
    fn static_page_after_valid_frame_stays_on_screencast() {
        assert!(!screencast_needs_fallback(ms(5000), 1, None));
        assert!(!screencast_needs_fallback(ms(60000), 1, None));
    }

    #[test]
    fn invalid_streak_is_timed_from_first_invalid_not_last_valid() {
        // Valid frame at t=0; an invalid frame arrives at t=1700ms.
        // At t=1801ms, distance from last valid is >1800ms, but invalid wait is only 101ms.
        assert!(!screencast_needs_fallback(ms(1801), 1, Some(ms(101))));
        assert!(screencast_needs_fallback(ms(3501), 1, Some(ms(1801))));
    }

    #[test]
    fn valid_frame_resets_invalid_streak_timer() {
        // Invalid streak was active, then a valid frame cleared first_invalid_since_valid.
        assert!(!screencast_needs_fallback(ms(10000), 2, None));
        // A new invalid streak must again wait a full timeout.
        assert!(!screencast_needs_fallback(ms(12000), 2, Some(ms(500))));
        assert!(screencast_needs_fallback(ms(14000), 2, Some(ms(1801))));
    }
}


#[cfg(test)]
mod app_home_debounce_tests {
    use super::*;

    #[test]
    fn duplicate_r_sources_within_window_are_collapsed() {
        let now = Instant::now();
        assert!(is_duplicate_app_home_request(Some(now), now + Duration::from_millis(179)));
    }

    #[test]
    fn a_new_r_press_after_window_is_accepted() {
        let now = Instant::now();
        assert!(!is_duplicate_app_home_request(Some(now), now + Duration::from_millis(180)));
    }

    #[test]
    fn first_r_press_is_never_a_duplicate() {
        assert!(!is_duplicate_app_home_request(None, Instant::now()));
    }
}

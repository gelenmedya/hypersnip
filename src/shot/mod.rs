//! The snip's interface: one borderless window per monitor that shows the frozen screen dimmed, the small toolbar, and the notice that
//! follows. The Windows half is `crate::snip` (capture, geometry, the pictures' bytes, the clipboard, the file). Taken from rustyfiles'
//! built-in snip (`rf-app/src/snip/`, MIT, the same author) and adapted: its own look and settings, snapping to windows on by default,
//! Tab and F, a delay.
//!
//! HOW TO START IT
//! * the global hotkey of the settings, held by the resident process (it has no tray icon), and the delay buttons of the settings window;
//! * `hypersnip.exe --snip`: asks the resident one over the single-instance pipe (`win::single`); when none runs, a process of its own
//!   does one snip and ends when it is over ([`run_standalone`]). rustyfiles' Win+Shift+S starts it this way.
//! * a click on the Windows notification: `hypersnip.exe --open hypersnip:snip/<id>` opens that snip again ([`revisit`]), the same way.
//!
//! WHAT RUNS WHEN. Nothing exists until a snip is asked for: no thread, no hook, no window, no memory. A snip is: one thread takes the
//! picture of every monitor (`BitBlt`, tens of milliseconds) and ends; the pictures live inside the textures the overlays draw (once:
//! the cut reads the same bytes); a timer of 30 ms looks at the keys while the overlay is up; on release the windows close and a thread
//! cuts, encodes, copies and (with the setting) saves; the notice stays six seconds. Then nothing is left.
//!
//! NOTHING TAKES THE FOREGROUND. Every window here is `WS_EX_NOACTIVATE` and answers a click's activation with `MA_NOACTIVATE` itself
//! (the toolkit answers `MA_ACTIVATE`): the program the user was in keeps the keyboard, a click does not raise an overlay over its own
//! toolbar, and there is nothing to give back. So the keys are not read from a focused window. While the overlay is up a hook for
//! Escape, Tab and F (`snip::keys`) reports them AND swallows them, so the same Escape does not also cancel the dialog or leave the
//! full-screen video underneath; if the hook cannot be installed Escape's state is looked at instead (`place::escape_down`) and the key
//! does reach the other program. Every other key still goes to the program underneath.
//!
//! NOTHING STAYS UP BY ITSELF. An overlay that is up is taken away when another program comes to the front (Alt+Tab, a call, a lock
//! screen), when a monitor is plugged or unplugged, and after two minutes (`plan::SessionWatch`); a picture that has not come in ten
//! seconds is given up. Every failure before the overlay stands ends in the notice "The snip could not be taken", never in silence. A
//! second start while an overlay is up closes it and begins again.
//!
//! ANNOTATING (step 1b). A chosen region (a drag, a window, a monitor) does not end the snip any more: it stays on the screen with its
//! handles, the mode toolbar is replaced by the annotation bar beside it (`annot_bar.rs`), and the user draws on it (`annotate.rs`, the
//! model is `crate::annot`) until Copy, Save or Enter. The keys of that phase (tool letters, text, Ctrl+Z, Enter...) are read by the
//! SAME hook that already takes Escape, Tab and F, extended for it (`snip::keys`); the overlay still never takes the foreground. The
//! decision, and why the other way (activating the overlay once the user starts typing) was not taken, are in `annot/mod.rs`.
//!
//! THE FILES
//! | file | what |
//! |---|---|
//! | `plan.rs` | pure: where the toolbar and the notice go, what is dimmed, the notice's words and rules, the Escape edge |
//! | `finish.rs` | the cut, the formats, the clipboard and the file, over a clipboard trait |
//! | `overlay.rs` | the window of one monitor |
//! | `loupe.rs` | the pixels around the pointer, large, while a region is chosen |
//! | `toolbar.rs` | Region / Window / Screen and the close button |
//! | `projects.rs` | the list under the toolbar that chooses the project, whose folder saved files go to |
//! | `notice.rs` | "Copied to the clipboard" and Save |
//! | `bar.rs` | the glass and the fill the toolbar and the notice share |
//! | `annotate.rs` | the annotation session of the overlay and how its shapes, text and handles are drawn |
//! | `annot_bar.rs` | the tools, colours, sizes and actions beside the snip |
//! | `recording.rs` | the GIF switch's recording of the chosen region and its panel |

mod annot_bar;
mod annotate;
mod bar;
mod finish;
mod loupe;
mod notice;
mod ocr_view;
mod overlay;
mod pieces;
mod pin;
pub mod plan;
mod projects;
mod recording;
mod toolbar;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use gpui_kit::*;

use crate::rect::Rect;
use crate::settings::{AfterSnip, Settings};
use crate::snip::capture::Captured;
use crate::snip::geom::Monitor;
use crate::snip::keys::{Key, KeyGrab};
use crate::snip::model::{Model, Outcome};
use crate::win::monitors::MonitorInfo;
use crate::annot::input::{self, Command};
use crate::annot::model::{Color, Item, Tool};
use annot_bar::{AnnotBarView, BarAction};
pub use annotate::ShelfError;
use annotate::{Annot, Kept, Options};
use pieces::ToKeep;
use finish::{Output, Source};
use notice::NoticeView;
use ocr_view::OcrView;
use overlay::OverlayView;
use pin::PinView;
use toolbar::ToolbarView;


/// A picture is being taken (between the key and the overlay).
static CAPTURING: AtomicBool = AtomicBool::new(false);
/// Threads that are cutting and copying (between the release and the notice).
static WORKING: AtomicUsize = AtomicUsize::new(0);
/// This process is `--snip`: it ends when the snip is over.
static STANDALONE: AtomicBool = AtomicBool::new(false);
/// The process has no hotkey to hold and no window left (the settings were closed): it ends when the snip in hand is over.
static END_WHEN_IDLE: AtomicBool = AtomicBool::new(false);
/// A process that was only a snip shows the settings window itself, and ends when it is closed (`settings_here`).
static SETTINGS_HERE: AtomicBool = AtomicBool::new(false);
/// A quit waits for the snip sound to finish (`ended`): set while that wait is scheduled, so it is scheduled once.
static QUIT_AFTER_SOUND: AtomicBool = AtomicBool::new(false);
/// Snips that wait out their delay (a timer is not a window or a thread, and must not be ended under).
static DELAYED: AtomicUsize = AtomicUsize::new(0);
/// Pinned screenshot windows currently open on the desktop.
static PINNED: AtomicUsize = AtomicUsize::new(0);

/// What the overlay's windows share: the model (the mode, the drag, the highlight) and the pictures.
pub struct State {
    pub model: Model,
    /// One per monitor, in the model's order.
    pub sources: Vec<Source>,
    /// The annotation session, from the moment a region is chosen.
    pub annot: Option<Annot>,
    /// The toolbar's GIF switch: the chosen region is recorded instead of snipped (`recording.rs`). Off at every new snip.
    pub gif: bool,
    /// The monitor the toolbar is on, and the list of projects under it while it is open (`projects.rs`).
    pub toolbar_on: usize,
    pub projects: Option<projects::ProjectList>,
    /// The left button went down on the list of projects or closed it: its release is nothing to the picture.
    pub used_up: bool,
}

impl State {
    /// The colour of the captured screen at `p` (virtual-screen pixels), for the picker.
    pub fn pixel_at(&self, p: (i32, i32)) -> Option<Color> {
        let s = self.sources.iter().find(|s| s.rect.contains(p.0, p.1))?;
        let i = ((p.1 - s.rect.top) as usize * s.width as usize + (p.0 - s.rect.left) as usize) * 4;
        let b = s.image.as_bytes(0)?.get(i..i + 3)?;
        Some(Color(b[2], b[1], b[0]))
    }
}

/// The overlay that is up.
struct Session {
    state: Entity<State>,
    overlays: Vec<WindowHandle<OverlayView>>,
    toolbar: Option<WindowHandle<ToolbarView>>,
    /// The annotation bar, once a region is chosen (it replaces the toolbar).
    annot_bar: Option<WindowHandle<AnnotBarView>>,
    // (kept alive: dropping them stops them)
    _tasks: Vec<Task<()>>,
    /// The hook that takes the keys from the program underneath; it goes off with the session.
    _keys: Option<KeyGrab>,
    /// The window in front that held the pointer, a game: it lets go of it only when it is not in front, and until then no area can be
    /// picked (Discord 2026-12-28). An overlay took the front from it; it gets it back when the overlay goes.
    held_by: Option<isize>,
}

impl Global for Session {}

/// The notice that is up.
struct NoticeHost {
    handle: WindowHandle<NoticeView>,
}

impl Global for NoticeHost {}

/// The OCR preview window that is up.
struct OcrHost {
    handle: WindowHandle<OcrView>,
    view: EntityId,
}

impl Global for OcrHost {}

/// The window's own handle (0 when it has none).
pub(crate) fn hwnd_of(window: &Window) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    }
}

/// A snip is over; a `--snip` process (or one with no hotkey and no window) has nothing more to do when nothing of it is left.
fn ended(cx: &mut App) {
    if (STANDALONE.load(Ordering::Relaxed) || END_WHEN_IDLE.load(Ordering::Relaxed))
        && DELAYED.load(Ordering::Relaxed) == 0
        && PINNED.load(Ordering::Relaxed) == 0
        && !cx.has_global::<OcrHost>()
        && plan::nothing_left(CAPTURING.load(Ordering::Relaxed), WORKING.load(Ordering::Relaxed), cx.has_global::<Session>(), cx.has_global::<NoticeHost>())
    {
        // the chime plays in this process: quitting now would cut it off (it was cut every time the snip went to HyperIsland)
        let left = crate::win::sound::left();
        if !left.is_zero() {
            if !QUIT_AFTER_SOUND.swap(true, Ordering::Relaxed) {
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(left).await;
                    cx.update(|cx| {
                        QUIT_AFTER_SOUND.store(false, Ordering::Relaxed);
                        ended(cx);
                    });
                })
                .detach();
            }
            return;
        }
        cx.quit();
    }
}

pub(super) fn pin_closed(cx: &mut App) {
    PINNED.fetch_sub(1, Ordering::Relaxed);
    ended(cx);
}

/// Work that has to finish whatever becomes of the windows (a write to the disk) is counted from here...
fn work_begin() {
    WORKING.fetch_add(1, Ordering::Relaxed);
}

/// ... to here.
fn work_end(cx: &mut App) {
    WORKING.fetch_sub(1, Ordering::Relaxed);
    ended(cx);
}

/// `--open hypersnip:snip/<id>` with no resident HyperSnip (a click on an old Windows notification): the process is only the
/// snip opened again, and ends after it.
pub fn run_standalone_open(id: u64, cx: &mut App) {
    STANDALONE.store(true, Ordering::Relaxed);
    revisit(id, cx);
    ended(cx);
}

/// `--snip` with no resident HyperSnip: the process is only this. Called once the application runs.
pub fn run_standalone(delay: Duration, cx: &mut App) {
    STANDALONE.store(true, Ordering::Relaxed);
    if delay.is_zero() {
        start(cx);
    } else {
        start_after(delay, cx);
    }
    // (nothing started yet: a delay is a start that has not happened, and the process must outlive it)
    if delay.is_zero() {
        ended(cx);
    }
}

/// The settings window is gone (or the hotkey was cleared with none open): with no hotkey the process has no purpose left, so it ends
/// when what it is doing is done. `false` takes that back (a hotkey was set, or the settings were opened again).
pub fn end_when_idle(on: bool, cx: &mut App) {
    END_WHEN_IDLE.store(on, Ordering::Relaxed);
    if on {
        ended(cx);
    }
}

/// Starts a snip after `wait` (the settings window's delay buttons: the user arranges the screen first, menus and tooltips included).
pub fn start_after(wait: Duration, cx: &mut App) {
    DELAYED.fetch_add(1, Ordering::Relaxed);
    cx.spawn(async move |cx| {
        cx.background_executor().timer(wait).await;
        cx.update(|cx| {
            DELAYED.fetch_sub(1, Ordering::Relaxed);
            start(cx);
            // (a start that did not begin anything leaves nothing behind)
            ended(cx);
        });
    })
    .detach();
}

/// Starts a snip: the screen is captured on a thread, then the overlay opens. An overlay that is already up is closed and the snip
/// begins again; nothing is done while a picture is being taken or a copy is being made.
pub fn start(cx: &mut App) {
    start_with(None, cx);
}

/// A click on the Windows notification (`--open hypersnip:snip/<id>`): the kept snip `id` comes back for drawing and saving, as
/// Snipping Tool's notification opens its editor (asked for on Discord, 2026-12-20). The screen is captured as for a snip, the
/// picture is laid in the middle of the monitor under the pointer, and that rectangle is chosen with the drawing tools open (whatever
/// the setting that copies at once says). A smaller region of it can still be drawn, and Copy, Save and Enter work as after a snip.
pub fn revisit(id: u64, cx: &mut App) {
    start_with(Some(id), cx);
}

fn start_with(revisit: Option<u64>, cx: &mut App) {
    crate::settings::reload(cx);
    let had_session = close_session(cx).is_some();
    if busy_for_start(cx) {
        log::info!("snip: one is already going on");
        return;
    }
    // the last snip's notice (or overlay) is put away first; the screen needs a moment to show the desktop without it
    let settle = cx.has_global::<NoticeHost>() || had_session;
    close_notice_window(cx);
    CAPTURING.store(true, Ordering::Relaxed);
    let (tx, rx) = futures::channel::oneshot::channel();
    let spawned = std::thread::Builder::new().name("hypersnip-capture".into()).spawn(move || {
        if settle {
            std::thread::sleep(Duration::from_millis(90));
        }
        let captured = crate::snip::capture::capture_all();
        let _ = tx.send(match revisit {
            None => captured.map(|c| (c, None)).map_err(Gone::No),
            Some(id) => captured.map_err(Gone::No).and_then(|c| lay_kept(c, id)),
        });
    });
    if let Err(e) = spawned {
        CAPTURING.store(false, Ordering::Relaxed);
        return fail(&format!("the capture thread could not be started: {e}"), &[], cx);
    }
    cx.spawn(async move |cx| {
        // (a picture that never comes must not hold every later snip back: after the ceiling the wait is given up, and the thread, if
        // it ever answers, finds nobody)
        let timer = cx.background_executor().timer(Duration::from_millis(plan::CAPTURE_MAX_MS));
        let res = match futures::future::select(rx, timer).await {
            futures::future::Either::Left((r, _)) => Some(r),
            futures::future::Either::Right(_) => None,
        };
        cx.update(|cx| {
            CAPTURING.store(false, Ordering::Relaxed);
            match res {
                Some(Ok(Ok((captured, chosen)))) => begin(captured, chosen, cx),
                Some(Ok(Err(Gone::No(e)))) => fail(&format!("the screen could not be captured: {e}"), &[], cx),
                Some(Ok(Err(Gone::Kept(e)))) => tell_gone(&e, cx),
                Some(Err(_)) => fail("the capture thread ended without a picture", &[], cx),
                None => fail("the capture did not finish in time", &[], cx),
            }
        });
    })
    .detach();
}

/// Why a snip (or a kept one opened again) did not get as far as the overlay.
enum Gone {
    /// The screen could not be captured.
    No(String),
    /// The kept snip is not there any more (or could not be read).
    Kept(String),
}

/// Lays the kept snip `id` into the capture of the monitor under the pointer, in the middle (made smaller only when it is larger
/// than the monitor), and gives the rectangle it covers. The window list is dropped: the windows under the picture are not there to
/// snap to. Runs on the capture thread.
fn lay_kept(mut c: Captured, id: u64) -> Result<(Captured, Option<Rect>), Gone> {
    let path = crate::snip::kept::find(id).ok_or_else(|| Gone::Kept(format!("snip {id} is no longer kept")))?;
    let picture = image::ImageReader::open(&path)
        .and_then(|r| r.with_guessed_format())
        .map_err(|e| Gone::Kept(format!("{}: {e}", path.display())))?
        .decode()
        .map_err(|e| Gone::Kept(format!("{}: {e}", path.display())))?
        .into_rgba8();
    let on = plan::toolbar_monitor(crate::snip::place::cursor(), &c.monitors);
    let Some((rect, frame)) = c.shot.parts.get_mut(on) else { return Err(Gone::No("no monitor to show the snip on".into())) };
    // (the kept snip is laid into the picture only: the light values would bring the screen under it back)
    c.shot.lights.retain(|(r, _)| r != rect);
    let (fw, fh) = (frame.width, frame.height);
    let picture = if picture.width() > fw || picture.height() > fh {
        let k = (fw as f32 / picture.width() as f32).min(fh as f32 / picture.height() as f32);
        let (w, h) = (((picture.width() as f32 * k) as u32).max(1), ((picture.height() as f32 * k) as u32).max(1));
        image::imageops::resize(&picture, w, h, image::imageops::FilterType::Triangle)
    } else {
        picture
    };
    let (pw, ph) = picture.dimensions();
    let (ox, oy) = ((fw - pw) / 2, (fh - ph) / 2);
    for (y, row) in picture.rows().enumerate() {
        let start = ((oy as usize + y) * fw as usize + ox as usize) * 4;
        for (x, px) in row.enumerate() {
            let [r, g, b, a] = px.0;
            let d = &mut frame.bgra[start + x * 4..start + x * 4 + 4];
            // (a snip is opaque; a picture with see-through parts lies over the screen)
            let mix = |over: u8, under: u8| ((over as u32 * a as u32 + under as u32 * (255 - a as u32)) / 255) as u8;
            d.copy_from_slice(&[mix(b, d[0]), mix(g, d[1]), mix(r, d[2]), 255]);
        }
    }
    let chosen = Rect::new(rect.left + ox as i32, rect.top + oy as i32, rect.left + (ox + pw) as i32, rect.top + (oy + ph) as i32);
    c.windows.clear();
    Ok((c, Some(chosen)))
}

/// A click on a Windows notification whose snip is gone: a notification says so (the user is looking there), the notice when Windows
/// does not show it.
fn tell_gone(why: &str, cx: &mut App) {
    log::warn!("snip: {why}");
    work_begin();
    let (tx, rx) = futures::channel::oneshot::channel();
    let spawned = std::thread::Builder::new().name("hypersnip-toast".into()).spawn(move || {
        let _ = tx.send(crate::win::toast::show(crate::text::no_longer_kept(), &[], None, None));
    });
    if spawned.is_err() {
        WORKING.fetch_sub(1, Ordering::Relaxed);
        return fail("the kept snip is gone, and no thread could say so", &[], cx);
    }
    cx.spawn(async move |cx| {
        let shown = matches!(rx.await, Ok(Ok(())));
        cx.update(|cx| {
            WORKING.fetch_sub(1, Ordering::Relaxed);
            if shown { ended(cx) } else { fail("the kept snip is gone", &[], cx) }
        });
    })
    .detach();
}

/// Something went wrong before the overlay could stand. The user pressed a key (or a button) and must hear that nothing came of it:
/// the notice says so on the monitor under the pointer. `monitors` may be empty (the capture did not get far enough to know them);
/// they are read then.
fn fail(why: &str, monitors: &[Monitor], cx: &mut App) {
    log::warn!("snip: {why}");
    let owned;
    let monitors = if monitors.is_empty() {
        owned = crate::snip::capture::monitors();
        &owned[..]
    } else {
        monitors
    };
    if monitors.is_empty() {
        return ended(cx);
    }
    let on = plan::toolbar_monitor(crate::snip::place::cursor(), monitors);
    open_notice(finish::Made::failed(why), on, monitors, cx);
}

/// Whether a capture or an interactive snip overlay is currently active.
#[allow(dead_code)]
pub fn active(cx: &App) -> bool {
    CAPTURING.load(Ordering::Relaxed) || cx.has_global::<Session>()
}

/// A snip may start unless a picture is being taken, an overlay is up or a copy is being made (a notice does not hold one back).
fn busy_for_start(cx: &App) -> bool {
    CAPTURING.load(Ordering::Relaxed) || WORKING.load(Ordering::Relaxed) > 0 || cx.has_global::<Session>()
}

fn display_of(m: &Monitor, infos: &[MonitorInfo], cx: &App) -> Option<DisplayId> {
    let info = infos.iter().find(|i| i.rect == m.rect)?;
    cx.displays()
        .into_iter()
        .find(|d| {
            let b = d.bounds();
            crate::win::monitors::is_same_display((f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height)), info)
        })
        .map(|d| d.id())
}

/// A pop-up of the toolkit made hidden: it is shown by `snip::place` once it has its place, so it does not flash in the wrong one.
fn hidden_popup(x: f32, y: f32, w: f32, h: f32, display: Option<DisplayId>, background: WindowBackgroundAppearance) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(x), px(y)), size(px(w), px(h))))),
        display_id: display,
        titlebar: None,
        focus: false,
        show: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: background,
        ..Default::default()
    }
}

/// The overlay over the captured screen. `chosen`: a region chosen already (a kept snip opened again): it opens with the drawing
/// tools, and the mode toolbar is not made.
fn begin(captured: Captured, chosen: Option<Rect>, cx: &mut App) {
    let Captured { mut shot, monitors, windows, took } = captured;
    log::info!("snip: {} monitor(s) captured in {} ms, {} window(s) listed", monitors.len(), took.as_millis(), windows.len());
    let mut sources = Vec::with_capacity(shot.parts.len());
    for (rect, f) in shot.parts {
        // (the bytes move into the picture: no second copy of a screen)
        let Some(mut source) = Source::from_frame(rect, f) else {
            return fail("a captured picture is not the size it says", &monitors, cx);
        };
        source.light = shot.lights.iter().position(|(r, _)| *r == rect).map(|i| Arc::new(shot.lights.swap_remove(i).1));
        sources.push(source);
    }
    if sources.len() != monitors.len() {
        return fail(&format!("{} pictures for {} monitors", sources.len(), monitors.len()), &monitors, cx);
    }
    let infos = crate::win::monitors::list();
    // (read before our own windows are there)
    let held_by = Some(crate::snip::place::foreground()).filter(|&w| w != 0 && !crate::snip::place::is_ours(w) && crate::snip::place::pointer_is_held());
    let pointer = crate::snip::place::cursor();
    let on = plan::toolbar_monitor(pointer, &monitors);
    let mut model = Model::new(monitors.clone(), windows);
    // (the window under the pointer is outlined from the first frame, before the pointer has moved)
    if let Some(p) = pointer {
        model.pointer_moved(p);
    }
    let state = cx.new(|_| State { model, sources: sources.clone(), annot: None, gif: false, toolbar_on: on, projects: None, used_up: false });

    let mut overlays = Vec::new();
    let mut placed: Vec<(isize, Rect)> = Vec::new();
    for (i, m) in monitors.iter().enumerate() {
        let (x, y, w, h) = crate::win::monitors::logical_bounds(m.rect, m.scale);
        let opts = hidden_popup(x, y, w, h, display_of(m, &infos, cx), WindowBackgroundAppearance::Opaque);
        let (st, image) = (state.clone(), sources[i].image.clone());
        match cx.open_window_sync(opts, move |_, cx| cx.new(|cx| OverlayView::new(i, st, image, cx))) {
            Ok(h) => {
                if let Ok(hwnd) = h.update(cx, |_, window, _| hwnd_of(window)) {
                    placed.push((hwnd, m.rect));
                    overlays.push(h);
                }
            }
            Err(e) => log::warn!("snip: a window for a monitor could not be made: {e:#}"),
        }
    }
    if overlays.is_empty() {
        return fail("no overlay window could be made", &monitors, cx);
    }
    // the sources are held by the state and the views; this local copy is not needed any more
    drop(sources);

    let bar = plan::toolbar_rect(&monitors[on], plan::toolbar_width(toolbar::labels_width(cx), toolbar::has_projects(cx)));
    let (bx, by, bw, bh) = crate::win::monitors::logical_bounds(bar, monitors[on].scale);
    let toolbar_hwnd_and_handle = if chosen.is_some() {
        None
    } else {
        let opts = hidden_popup(bx, by, bw, bh, display_of(&monitors[on], &infos, cx), WindowBackgroundAppearance::Transparent);
        let st = state.clone();
        match cx.open_window_sync(opts, move |window, cx| cx.new(|cx| ToolbarView::new(st, window, cx))) {
            Ok(h) => h.update(cx, |_, window, _| hwnd_of(window)).ok().map(|hwnd| (hwnd, h)),
            Err(e) => {
                log::warn!("snip: the toolbar could not be made: {e:#}");
                None
            }
        }
    };
    let toolbar = toolbar_hwnd_and_handle.as_ref().map(|(_, h)| *h);
    let toolbar_hwnd = toolbar_hwnd_and_handle.map(|(hwnd, _)| hwnd);

    // The keys: taken away from the program underneath by a hook for those keys while the overlay is up. If the hook cannot be
    // installed Escape's state is looked at instead (and the key then also reaches the other program).
    let grab = KeyGrab::start();
    if grab.is_none() {
        log::warn!("snip: the key hook could not be installed; Escape cancels but also reaches the program underneath, and Tab and F do nothing");
    }
    let started = Instant::now();
    let fg0 = crate::snip::place::foreground();
    let fg0_ours = fg0 != 0 && crate::snip::place::is_ours(fg0);
    let mut guard = plan::SessionWatch::new_with_ours(fg0, fg0_ours, crate::snip::place::screen_signature());
    let keys = cx.spawn(async move |cx| {
        let mut watch = plan::EscWatch::default();
        loop {
            // (20 ms: the keys of a text being typed wait for this tick, and the hook's fail-open beat is given here too)
            cx.background_executor().timer(Duration::from_millis(20)).await;
            let keep_going = cx.update(|cx| {
                if !cx.has_global::<Session>() {
                    return false;
                }
                let annotating = is_annotating(cx);
                if annotating {
                    guard.annotating();
                    crate::snip::keys::beat();
                    if crate::snip::keys::active() {
                        for ev in crate::snip::keys::take_events() {
                            annot_key(ev, cx);
                            if !cx.has_global::<Session>() {
                                return false;
                            }
                        }
                    } else if watch.feed(crate::snip::place::escape_down()) {
                        // (no hook: Escape is looked at, and also reaches the program underneath)
                        annot_command(Command::Escape, cx);
                        if !cx.has_global::<Session>() {
                            return false;
                        }
                    }
                } else {
                    let pressed = if crate::snip::keys::active() {
                        crate::snip::keys::take_pressed()
                    } else if watch.feed(crate::snip::place::escape_down()) {
                        vec![Key::Escape]
                    } else {
                        Vec::new()
                    };
                    let steps = crate::snip::keys::take_steps();
                    if steps != (0, 0) {
                        step_pointer(steps, cx);
                    }
                    for key in pressed {
                        match key {
                            Key::Escape => {
                                if escape_choosing(cx) {
                                    return false;
                                }
                            }
                            Key::Tab => toggle_snap(cx),
                            // (counted as steps, below)
                            Key::Left | Key::Up | Key::Right | Key::Down => {}
                            Key::Full => {
                                if full_screen(cx) {
                                    return false;
                                }
                            }
                        }
                    }
                }
                // nothing else ends an overlay nobody is looking at
                let fg = crate::snip::place::foreground();
                let ours = fg != 0 && crate::snip::place::is_ours(fg);
                let dragging = cx.try_global::<Session>().is_some_and(|s| {
                    let st = s.state.read(cx);
                    st.model.dragging() || st.annot.as_ref().is_some_and(|a| a.gesture.active())
                });
                if let Some(why) = guard.check_drag(started.elapsed().as_millis() as u64, fg, ours, dragging, crate::snip::place::screen_signature()) {
                    log::info!("snip: ended by the watch: {why:?}");
                    cancel(cx);
                    return false;
                }
                true
            });
            if !keep_going {
                break;
            }
        }
    });
    cx.set_global(Session { state, overlays, toolbar, annot_bar: None, _tasks: vec![keys], _keys: grab, held_by });
    #[cfg(debug_assertions)]
    crate::testhook::run(cx);

    // the style, the procedure, the place and the show: from the message loop, the overlays first and the toolbar above them
    let bar_handle = toolbar;
    cx.spawn(async move |cx| {
        let mut shown = 0usize;
        let first = placed.first().map(|&(hwnd, _)| hwnd);
        for (hwnd, rect) in placed {
            if let Err(e) = crate::snip::place::prepare(hwnd) {
                log::warn!("snip: {e:#}");
                continue;
            }
            if crate::snip::place::place(hwnd, rect) {
                shown += 1;
            } else {
                log::warn!("snip: Windows refused to place an overlay");
            }
        }
        if shown == 0 {
            // nothing the user can see stands: the session is not kept (it would be invisible and hold every later snip back)
            cx.update(|cx| {
                close_session(cx);
                fail("no overlay window could be shown", &monitors, cx);
            });
            return;
        }
        // (before the toolbar, which then stands above it)
        if let (Some(_), Some(hwnd)) = (held_by, first) {
            crate::snip::place::take_front(hwnd);
        }
        if let (Some(hwnd), Some(h)) = (toolbar_hwnd, bar_handle) {
            crate::snip::place::prepare_small(hwnd);
            crate::snip::place::place_small(hwnd, bar);
            cx.update(|cx| {
                let _ = h.update(cx, |v, window, cx| {
                    v.fit(window, cx);
                    v.start_glass(cx)
                });
            });
        }
        if let Some(region) = chosen {
            cx.update(|cx| select_with(region, true, cx));
        }
    })
    .detach();
}

/// Escape while the region is being chosen: closes the list of projects, else ends the snip (true).
fn escape_choosing(cx: &mut App) -> bool {
    let state = cx.try_global::<Session>().map(|s| s.state.clone());
    let closed = state.is_some_and(|state| {
        state.update(cx, |s, cx| {
            cx.notify();
            s.close_projects()
        })
    });
    if !closed {
        cancel(cx);
    }
    !closed
}

/// Tab: snapping to windows on or off.
fn toggle_snap(cx: &mut App) {
    if let Some(state) = cx.try_global::<Session>().map(|s| s.state.clone()) {
        state.update(cx, |s, cx| {
            s.model.toggle_snap();
            cx.notify();
        });
    }
}

/// The arrows while the region is being chosen: the pointer itself goes `d` screen pixels further (within the screens), and the mouse
/// move this makes is what the model hears, as from the hand.
fn step_pointer(d: (i32, i32), cx: &mut App) {
    let Some(state) = cx.try_global::<Session>().map(|s| s.state.clone()) else { return };
    let limit = state.read(cx).model.limit();
    let Some(at) = crate::win::pointer::position() else { return };
    let to = ((at.0 + d.0).clamp(limit.left, limit.right - 1), (at.1 + d.1).clamp(limit.top, limit.bottom - 1));
    cx.defer(move |_| crate::win::pointer::move_to(to));
}

/// A click sent into the overlay window that holds the screen point, as the system would: what is drawn over the picture gets
/// it first.
#[cfg(debug_assertions)]
fn test_press(button: MouseButton, at: (i32, i32), cx: &mut App) {
    let Some(session) = cx.try_global::<Session>() else { return };
    let monitors = session.state.read(cx).model.monitors().to_vec();
    let Some((ix, m)) = monitors.iter().enumerate().find(|(_, m)| m.rect.contains(at.0, at.1)) else { return };
    let Some(window) = session.overlays.get(ix).copied() else { return };
    let position = point(px((at.0 - m.rect.left) as f32 / m.scale), px((at.1 - m.rect.top) as f32 / m.scale));
    // (after this update: the overlay's view must not be borrowed while its window handles the events)
    let _ = AnyWindowHandle::from(window).update(cx, |_, window, cx| {
        let down = MouseDownEvent { button, position, click_count: 1, ..Default::default() };
        window.dispatch_event(PlatformInput::MouseDown(down), cx);
        let up = MouseUpEvent { button, position, click_count: 1, ..Default::default() };
        window.dispatch_event(PlatformInput::MouseUp(up), cx);
    });
}

/// One step of the debug build's test script (`testhook`), through the functions a key or a click calls.
#[cfg(debug_assertions)]
pub(crate) fn test_step(step: crate::testhook::Step, cx: &mut App) {
    use crate::annot::boxed::BoxChoice;
    use crate::annot::line::LabelChoice;
    use crate::testhook::Step;
    let Some(state) = cx.try_global::<Session>().map(|s| s.state.clone()) else { return };
    match step {
        Step::Point(x, y) => state.update(cx, |s, cx| {
            s.model.pointer_moved((x, y));
            cx.notify();
        }),
        Step::Tab => toggle_snap(cx),
        Step::Arrows(dx, dy) => crate::snip::keys::add_steps((dx, dy)),
        Step::Full => {
            full_screen(cx);
        }
        Step::Take(region) => take(region, cx),
        Step::Zoom(at, n) => annot_zoom(f32::from(n), Some((at.0 as f32, at.1 as f32)), cx),
        Step::Select(region) => select(region, cx),
        Step::Cancel => cancel(cx),
        Step::Wait => {}
        Step::Gif => state.update(cx, |s, cx| {
            s.gif = !s.gif;
            cx.notify();
        }),
        Step::Tool(t) => annot_command(Command::Tool(t), cx),
        Step::Drag { from, to, shift } => {
            // (the same three calls the overlay makes, with a point in the middle: a drag is a press, moves and a release)
            let f = |p: (i32, i32)| (p.0 as f32, p.1 as f32);
            annot_pointer(Ptr::Down, f(from), shift, 1, cx);
            annot_pointer(Ptr::Move, ((from.0 + to.0) as f32 / 2.0, (from.1 + to.1) as f32 / 2.0), shift, 1, cx);
            annot_pointer(Ptr::Move, f(to), shift, 1, cx);
            annot_pointer(Ptr::Up, f(to), shift, 1, cx);
        }
        Step::Click(at) => {
            annot_pointer(Ptr::Down, (at.0 as f32, at.1 as f32), false, 1, cx);
            annot_pointer(Ptr::Up, (at.0 as f32, at.1 as f32), false, 1, cx);
        }
        Step::Type(text) => annot_command(Command::Type(text), cx),
        Step::Command(Command::Escape) if !is_annotating(cx) => {
            escape_choosing(cx);
        }
        Step::Command(c) => annot_command(c, cx),
        Step::Projects => projects::toggle(&state, cx),
        Step::Project(name) => projects::choose(&state, name, cx),
        Step::Mode(mode) => state.update(cx, |s, cx| {
            s.model.set_mode(mode);
            s.close_projects();
            cx.notify();
        }),
        Step::Colour(c) => annot_do(BarAction::Colour(c), cx),
        Step::Size(ix) => annot_do(BarAction::Size(ix), cx),
        Step::Censor(m) => annot_do(BarAction::Censor(m), cx),
        Step::ConnectSteps(on) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.set_connect_steps(on);
                }
                cx.notify();
            });
        }
        Step::Pin => annot_do(BarAction::Pin, cx),
        Step::Style(button) => annot_do(BarAction::Style(button), cx),
        Step::Background => annot_do(BarAction::ToggleBackground, cx),
        Step::Press(at) => test_press(MouseButton::Left, at, cx),
        Step::RightPress(at) => test_press(MouseButton::Right, at, cx),
        Step::LineOptions => annot_do(BarAction::LineOptions, cx),
        Step::Line(choice) => annot_do(BarAction::Line(choice), cx),
        Step::BoxOptions => annot_do(BarAction::BoxOptions, cx),
        Step::Picker => annot_do(BarAction::Picker, cx),
        Step::Shape(entry) => annot_do(BarAction::Shape(entry), cx),
        Step::Tip(at) => {
            let grip = state.read(cx).annot.as_ref().and_then(|a| {
                let it = a.doc.item(a.doc.selected?)?;
                a.doc.grips_of(it).into_iter().find(|(g, _)| *g == crate::annot::model::Grip::Tip).map(|(_, p)| a.to_screen(p))
            });
            if let Some(from) = grip {
                let to = (at.0 as f32, at.1 as f32);
                annot_pointer(Ptr::Down, from, false, 1, cx);
                annot_pointer(Ptr::Move, to, false, 1, cx);
                annot_pointer(Ptr::Up, to, false, 1, cx);
            }
        }
        Step::Piece(choice) => annot_do(BarAction::Piece(choice), cx),
        Step::CropPiece => annot_do(BarAction::CropPiece, cx),
        Step::Corner(which, at) => {
            let grip = state.read(cx).annot.as_ref().and_then(|a| {
                let it = a.doc.item(a.doc.selected?)?;
                a.doc.grips_of(it).into_iter().find(|(g, _)| *g == crate::annot::model::Grip::Edge(which)).map(|(_, p)| a.to_screen(p))
            });
            if let Some(from) = grip {
                let to = (at.0 as f32, at.1 as f32);
                annot_pointer(Ptr::Down, from, false, 1, cx);
                annot_pointer(Ptr::Move, to, false, 1, cx);
                annot_pointer(Ptr::Up, to, false, 1, cx);
            }
        }
        Step::Insert(n) | Step::Unkeep(n) => {
            let id = state.read(cx).annot.as_ref().and_then(|a| a.shelf.entries.get(n.checked_sub(1)?).map(|k| k.id));
            if let Some(id) = id {
                annot_do(if matches!(step, Step::Insert(_)) { BarAction::BufferInsert(id) } else { BarAction::BufferRemove(id) }, cx);
            }
        }
        // (with a piece selected, `border=` and `opacity=` are its; with a line's text, `font=` and `text_size=` are that text's)
        Step::Box(choice) => {
            let piece = state.read(cx).annot.as_ref().is_some_and(|a| a.doc.piece_shown().is_some());
            match choice {
                BoxChoice::Dash(d) if piece => return annot_do(BarAction::Piece(crate::annot::model::PieceChoice::Border(Some(d))), cx),
                BoxChoice::Opacity(o) if piece => return annot_do(BarAction::Piece(crate::annot::model::PieceChoice::Opacity(o)), cx),
                _ => {}
            }
            let named = state.read(cx).annot.as_ref().is_some_and(|a| a.doc.label_shown().is_some());
            match choice {
                BoxChoice::Font(f) if named => annot_do(BarAction::Label(LabelChoice::Font(f)), cx),
                BoxChoice::Size(s) if named => annot_do(BarAction::Label(LabelChoice::Size(s)), cx),
                _ => annot_do(BarAction::Box(choice), cx),
            }
        }
        Step::Label(choice) => annot_do(BarAction::Label(choice), cx),
        Step::TextCard => annot_do(BarAction::LabelCard, cx),
        Step::Layer(to) => annot_do(BarAction::Layer(to), cx),
        Step::Double(at) => {
            for clicks in [1, 2] {
                annot_pointer(Ptr::Down, (at.0 as f32, at.1 as f32), false, clicks, cx);
                annot_pointer(Ptr::Up, (at.0 as f32, at.1 as f32), false, clicks, cx);
            }
        }
        Step::Angle(degrees) => {
            // (the rotation handle is dragged round the middle by what is missing)
            let grip = state.read(cx).annot.as_ref().and_then(|a| {
                let it = a.doc.item(a.doc.selected?)?;
                let crate::annot::model::Kind::Boxed(b) = &it.kind else { return None };
                let from = a.doc.grips_of(it).into_iter().find(|(g, _)| *g == crate::annot::model::Grip::Rotate)?.1;
                let to = crate::annot::boxed::turn(from, b.middle(), (degrees as f32).to_radians() - b.angle);
                Some((a.to_screen(from), a.to_screen(to)))
            });
            if let Some((from, to)) = grip {
                annot_pointer(Ptr::Down, from, false, 1, cx);
                annot_pointer(Ptr::Move, to, false, 1, cx);
                annot_pointer(Ptr::Up, to, false, 1, cx);
            }
        }
        Step::Width(x) => {
            let grip = state.read(cx).annot.as_ref().and_then(|a| {
                let it = a.doc.item(a.doc.selected?)?;
                it.grips(a.doc.reach_unit()).into_iter().find(|(g, _)| *g == crate::annot::model::Grip::Width).map(|(_, p)| a.to_screen(p))
            });
            if let Some(g) = grip {
                let to = (x as f32, g.1);
                annot_pointer(Ptr::Down, g, false, 1, cx);
                annot_pointer(Ptr::Move, to, false, 1, cx);
                annot_pointer(Ptr::Up, to, false, 1, cx);
            }
        }
        Step::State => {
            let line = state.read(cx).annot.as_ref().map(|a| {
                let d = &a.doc;
                let lit: Vec<_> = crate::annot::markup::Button::ALL.into_iter().filter(|b| d.style_lit(*b)).collect();
                match d.editor() {
                    Some(e) => format!("typing text={:?} selected={:?} caret={} lit={lit:?} box={:?}", e.text(), e.selected(), e.caret(), d.editing().and_then(|id| d.item(id)).map(|i| i.bounds())),
                    None => format!("not typing, {} items, selected={:?}, options open={:?} {:?}", d.items.len(), d.selected.and_then(|id| d.item(id)).map(|i| &i.kind), a.panel, d.line_look()),
                }
            });
            log::warn!("test state: {}", line.unwrap_or_default());
        }
        Step::Ocr => annot_do(BarAction::Ocr, cx),
    }
}

/// F: the screen under the pointer is chosen. Always false now: the session goes on (annotating) instead of ending.
fn full_screen(cx: &mut App) -> bool {
    let Some(state) = cx.try_global::<Session>().map(|s| s.state.clone()) else { return false };
    if state.read(cx).annot.is_some() {
        return false;
    }
    match state.update(cx, |s, _| s.model.full_screen()) {
        Outcome::Take(region) => {
            // (the snip goes on as an annotation session: the overlay stays)
            select(region, cx);
            false
        }
        _ => false,
    }
}

/// A region was chosen (a drag, a window, a monitor): the snip goes on as an annotation session. The mode toolbar is replaced by the
/// annotation bar, the keys begin to be taken (see `annot/mod.rs`), and the overlay keeps the region with its handles.
pub(crate) fn select(region: Rect, cx: &mut App) {
    select_with(region, false, cx);
}

/// `tools`: the drawing tools open whatever the setting says (a kept snip opened again is opened to be drawn on).
fn select_with(region: Rect, tools: bool, cx: &mut App) {
    let Some(state) = cx.try_global::<Session>().map(|s| s.state.clone()) else { return };
    if state.read(cx).annot.is_some() {
        return;
    }
    // (F takes the screen with the list still open)
    state.update(cx, |s, _| s.close_projects());
    // (the toolbar's GIF switch: the region is recorded; a recording that is on already keeps the region a snip)
    if !tools && state.read(cx).gif && !recording::active(cx) {
        recording::start(region, cx);
        return;
    }
    // (the setting that copies at once, as Snipping Tool does: asked for on Discord, 2026-12-19)
    if !tools && cx.try_global::<crate::settings::Settings>().is_some_and(|s| s.instant) {
        take(region, cx);
        return;
    }
    let (monitors, limit) = {
        let st = state.read(cx);
        (st.model.monitors().to_vec(), st.model.limit())
    };
    let on = plan::notice_monitor(&region, &monitors);
    let Some(m) = monitors.get(on).copied() else { return };
    let markdown = cx.try_global::<crate::settings::Settings>().is_some_and(|s| s.markdown);
    state.update(cx, |s, cx| {
        let mut annot = Annot::new(region, limit, m.scale);
        annot.bar = plan::annot_bar_rect(&region, &m);
        annot.doc.markdown = markdown;
        s.annot = Some(annot);
        cx.notify();
    });
    // the mode toolbar goes (its modes were for choosing)
    let old = cx.update_global::<Session, _>(|s, _| s.toolbar.take());
    if let Some(h) = old {
        let _ = h.update(cx, |v, window, _| {
            v.release_glass();
            window.remove_window();
        });
    }
    let bar_rect = plan::annot_bar_rect(&region, &m);
    let infos = crate::win::monitors::list();
    let (x, y, w, h) = crate::win::monitors::logical_bounds(bar_rect, m.scale);
    let opts = hidden_popup(x, y, w, h, display_of(&m, &infos, cx), WindowBackgroundAppearance::Transparent);
    let st = state.clone();
    match cx.open_window_sync(opts, move |window, cx| cx.new(|cx| AnnotBarView::new(st, window, cx))) {
        Ok(handle) => {
            let hwnd = handle.update(cx, |_, window, _| hwnd_of(window)).unwrap_or(0);
            cx.update_global::<Session, _>(|s, _| s.annot_bar = Some(handle));
            cx.spawn(async move |cx| {
                crate::snip::place::prepare_small(hwnd);
                crate::snip::place::place_small(hwnd, bar_rect);
                cx.update(|cx| {
                    let _ = handle.update(cx, |v, _, cx| v.start_glass(cx));
                });
            })
            .detach();
        }
        Err(e) => log::warn!("snip: the annotation bar could not be made: {e:#}"),
    }
    // the keys: from here the hook takes the annotation keys (it fails open if this thread stops beating). A scripted test run
    // (debug builds, `HYPERSNIP_TEST`) drives the session itself and must not take the keys of whoever is at the keyboard meanwhile.
    #[cfg(debug_assertions)]
    let take_keys = std::env::var_os("HYPERSNIP_TEST").is_none();
    #[cfg(not(debug_assertions))]
    let take_keys = true;
    if take_keys && let Some(k) = cx.try_global::<Session>().and_then(|s| s._keys.as_ref()) {
        k.begin_annotate();
    }
}

fn is_annotating(cx: &App) -> bool {
    cx.try_global::<Session>().is_some_and(|s| s.state.read(cx).annot.is_some())
}

/// The pointer events of the annotation phase, from the overlay (`p` in device pixels of the virtual screen).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ptr {
    Down,
    Move,
    Up,
}

pub(crate) fn annot_pointer(kind: Ptr, p: (f32, f32), shift: bool, clicks: usize, cx: &mut App) {
    use crate::annot::gesture::Done;
    let Some(state) = cx.try_global::<Session>().map(|s| s.state.clone()) else { return };
    let mut view_only = false;
    let done = state.update(cx, |s, cx| {
        let a = s.annot.as_mut()?;
        // (a press on the picture closes the options, and does what it does without them)
        if kind == Ptr::Down {
            a.panel = None;
        }
        let shift = shift && a.stepped != Some((p.0.round() as i32, p.1.round() as i32));
        // Zoomed in, the pointer is a screen point and everything below works in picture points. A press outside the snip is
        // nothing; a drag stops at its edge.
        let mut p = p;
        a.doc.zoom = a.zoom();
        if a.zoom() > 1.0 {
            let sel = a.doc.sel_f();
            if kind == Ptr::Down && !sel.contains(p) && a.doc.width_grip_at(a.to_doc(p)).is_none() {
                // (a press ends the typing wherever it is)
                a.doc.finish_edit();
                view_only = true;
                cx.notify();
                return None;
            }
            if a.doc.width_grip_at(a.to_doc(p)).is_none() {
                p = (p.0.clamp(sel.l, sel.r), p.1.clamp(sel.t, sel.b));
            }
            match kind {
                // (with the select tool, a drag over nothing moves the view)
                Ptr::Down if a.doc.tool == Tool::Select && a.doc.top_hit(a.to_doc(p)).is_none() && !a.doc.grip_at(a.to_doc(p)) && !a.doc.in_open_text(a.to_doc(p)) => {
                    a.doc.finish_edit();
                    view_only = true;
                    a.doc.selected = None;
                    a.pan_begin(p);
                    cx.notify();
                    return None;
                }
                Ptr::Move if a.pan_to(p) => {
                    cx.notify();
                    return None;
                }
                Ptr::Up if a.pan_end() => return None,
                _ => {}
            }
            p = a.to_doc(p);
        }
        let r = match kind {
            Ptr::Down => {
                if a.doc.tool == Tool::Eraser {
                    a.pick_erase_color(&s.sources, p);
                }
                a.gesture.press_counted(&mut a.doc, p, shift, clicks);
                Done::Nothing
            }
            Ptr::Move => {
                if !a.gesture.active() {
                    return None;
                }
                a.lift(&s.sources, p);
                a.gesture.moved(&mut a.doc, p, shift);
                // (a magnifying glass shows what is under it while it is dragged)
                let glass = |i: &Item| matches!(i.kind, crate::annot::model::Kind::Lens { .. });
                if a.doc.draft.as_ref().is_some_and(glass) || a.doc.selected.and_then(|id| a.doc.item(id)).is_some_and(glass) {
                    a.refresh_patches(&s.sources);
                }
                Done::Nothing
            }
            Ptr::Up => {
                a.lift(&s.sources, p);
                match a.gesture.released(&mut a.doc, p, shift) {
                    Done::Fill { from, within } if a.fill(&s.sources, from, within) => Done::Changed,
                    Done::Fill { .. } => Done::Nothing,
                    done => done,
                }
            }
        };
        cx.notify();
        Some(r)
    });
    drop_retired(&state, cx);
    // (nothing was drawn, but the keys must hear that the typing ended)
    if view_only {
        return annot_after(cx);
    }
    let Some(done) = done else { return };
    if let Done::Pick(at) = done {
        let picked = state.read(cx).pixel_at((at.0.round() as i32, at.1.round() as i32));
        if let Some(c) = picked {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.custom = Some(c);
                    a.doc.set_color(c);
                }
                cx.notify();
            });
        }
    }
    if kind != Ptr::Move {
        annot_after(cx);
    }
}

/// Lets go of the preview pictures that were replaced (their textures would stay until the overlay goes).
fn drop_retired(state: &Entity<State>, cx: &mut App) {
    let retired = state.update(cx, |s, _| s.annot.as_mut().map(Annot::take_retired).unwrap_or_default());
    for image in retired {
        cx.drop_image(image, None);
    }
}

/// The wheel over the snip, or Ctrl+Plus / Minus / 0 (`steps`: notches, maybe a fraction of one; 0 is back to normal). `at`: the
/// screen point that stays put.
pub(crate) fn annot_zoom(steps: f32, at: Option<(f32, f32)>, cx: &mut App) {
    let Some(state) = cx.try_global::<Session>().map(|s| s.state.clone()) else { return };
    state.update(cx, |s, cx| {
        let Some(a) = s.annot.as_mut() else { return };
        // (not in the middle of a drag: the points of it are already in the picture)
        if a.gesture.active() || at.is_some_and(|p| !a.doc.sel_f().contains(p)) {
            return;
        }
        if steps == 0.0 {
            a.zoom_reset();
        } else {
            a.zoom_by(1.25f32.powf(steps), at);
        }
        a.doc.zoom = a.zoom();
        cx.notify();
    });
}

/// The middle button drags the zoomed view.
pub(crate) fn annot_pan(kind: Ptr, p: (f32, f32), cx: &mut App) {
    let Some(state) = cx.try_global::<Session>().map(|s| s.state.clone()) else { return };
    state.update(cx, |s, cx| {
        let Some(a) = s.annot.as_mut() else { return };
        match kind {
            Ptr::Down if !a.gesture.active() => a.pan_begin(p),
            Ptr::Down => {}
            Ptr::Move => {
                a.pan_to(p);
            }
            Ptr::Up => {
                a.pan_end();
            }
        }
        cx.notify();
    });
}

/// After a change that is over: the typing mode of the key hook follows the text being typed, and the censors' previews are made.
fn annot_after(cx: &mut App) {
    let Some(state) = cx.try_global::<Session>().map(|s| s.state.clone()) else { return };
    let typing = state.update(cx, |s, cx| {
        let sources = s.sources.clone();
        let a = s.annot.as_mut()?;
        if !a.gesture.active() {
            a.refresh_patches(&sources);
        }
        // (what they were open for is gone: one panel never turns into the other)
        let picking = a.panel == Some(Options::Shapes) && a.doc.tool == Tool::Shape && a.doc.selected.is_none();
        let labelled = a.panel == Some(Options::Text) && a.doc.label_shown().is_some() && a.doc.editing().is_none();
        if a.panel != a.options_offered() && !picking && !labelled && a.panel != Some(Options::Buffer) {
            a.panel = None;
        }
        cx.notify();
        Some(a.doc.editing().is_some())
    });
    if let (Some(typing), Some(k)) = (typing, cx.try_global::<Session>().and_then(|s| s._keys.as_ref())) {
        k.set_typing(typing);
    }
    drop_retired(&state, cx);
}

/// One key of the session, from the hook.
fn annot_key(ev: input::KeyInput, cx: &mut App) {
    let typing = cx.try_global::<Session>().is_some_and(|s| s.state.read(cx).annot.as_ref().is_some_and(|a| a.doc.editing().is_some()));
    if let Some(mut cmd) = input::command(&ev, typing) {
        // Ctrl+C means the chosen area or piece when there is one. The Copy button and Enter stay the whole snip.
        let piece = cx.try_global::<Session>().is_some_and(|s| s.state.read(cx).annot.as_ref().is_some_and(|a| a.doc.area.is_some() || a.doc.selected_piece().is_some()));
        if cmd == Command::Copy && !typing && piece {
            cmd = Command::CopyPiece;
        }
        annot_command(cmd, cx);
    }
}

/// How the session ends in a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Finish {
    /// Enter: copy, and save too when the setting says so.
    Default,
    /// Ctrl+C.
    CopyOnly,
    /// Ctrl+S and the Save button: copy and save.
    Save,
    /// The Save As button: copy and ask for a folder/file path on the fly.
    SaveAs,
}

/// A command of the session, from a key, a button or the test script.
pub(crate) fn annot_command(cmd: Command, cx: &mut App) {
    let Some(state) = cx.try_global::<Session>().map(|s| s.state.clone()) else { return };
    match cmd {
        Command::Copy => return finish_annot(Finish::CopyOnly, cx),
        Command::Save => return finish_annot(Finish::Save, cx),
        // (Enter leaves crop mode first)
        Command::Default if state.update(cx, |s, cx| {
            cx.notify();
            s.annot.as_mut().is_some_and(Annot::leave_crop)
        }) => return annot_after(cx),
        Command::Default => return finish_annot(Finish::Default, cx),
        Command::Zoom(steps) => return annot_zoom(f32::from(steps), None, cx),
        Command::Buffer => return annot_do(BarAction::Buffer, cx),
        Command::SaveToBuffer => return annot_do(BarAction::SaveToBuffer, cx),
        _ => {}
    }
    let mut cancel_it = false;
    // (the clipboard is asked after the state is let go of, and answers later)
    let mut copy = None;
    let mut paste = None;
    state.update(cx, |s, cx| {
        let Some(a) = s.annot.as_mut() else { return };
        if matches!(cmd, Command::CopyPiece | Command::Cut | Command::Paste | Command::Delete) {
            a.gesture.abort(&mut a.doc);
        }
        match cmd {
            Command::Tool(t) => {
                a.pick_tool(t);
            }
            Command::Undo => {
                a.gesture.abort(&mut a.doc);
                a.doc.undo();
            }
            Command::Redo => {
                a.gesture.abort(&mut a.doc);
                a.doc.redo();
            }
            Command::Delete => a.delete(&s.sources),
            Command::CopyPiece => a.copy_piece(&s.sources),
            Command::Cut => a.cut(&s.sources),
            Command::Paste => {
                a.doc.paste();
            }
            Command::Escape => {
                cancel_it = !a.escape();
            }
            Command::Type(t) => {
                a.doc.type_text(&t);
            }
            Command::Backspace => {
                a.doc.backspace();
            }
            Command::Newline => {
                a.doc.type_text("\n");
            }
            Command::FinishText => a.doc.finish_edit(),
            Command::Caret(to, extend) => {
                a.doc.caret_to(to, extend);
            }
            Command::SelectAll => {
                a.doc.move_caret(|e| e.select_all());
            }
            Command::BackspaceWord => {
                a.doc.edit(|e| e.delete_back(true));
            }
            Command::DeleteForward(word) => {
                a.doc.edit(|e| e.delete_forward(word));
            }
            Command::TextCopy | Command::TextCut => {
                copy = a.doc.editor().map(|e| e.selected().to_string()).filter(|t| !t.is_empty());
                if cmd == Command::TextCut && copy.is_some() {
                    a.doc.edit(|e| e.delete_back(false));
                }
            }
            Command::TextPaste => paste = a.doc.typing_session(),
            Command::Style(mark) => {
                a.doc.style(crate::annot::markup::Button::Mark(mark));
            }
            // (the loupe first; else the item, but not during a drag: the pointer has it)
            Command::Nudge(dx, dy) => {
                if let Some(to) = crate::win::pointer::position().and_then(|at| a.aim(at, (dx, dy))) {
                    // (after this update: moving the pointer sends the overlay a mouse move at once)
                    cx.defer(move |_| crate::win::pointer::move_to(to));
                } else if !a.gesture.active() {
                    a.nudge(&s.sources, (dx as f32, dy as f32));
                }
            }
            Command::Copy | Command::Save | Command::Default | Command::Zoom(_) | Command::Buffer | Command::SaveToBuffer => {}
        }
        cx.notify();
    });
    if cancel_it {
        return cancel(cx);
    }
    if let Some(text) = copy {
        crate::snip::clip::copy_text(text);
    }
    if let Some((session, single_line)) = paste {
        let read = crate::snip::clip::paste_text(single_line);
        cx.spawn(async move |cx| {
            let Some(text) = read.await else { return };
            cx.update(|cx| {
                let Some(state) = cx.try_global::<Session>().map(|s| s.state.clone()) else { return };
                state.update(cx, |s, cx| {
                    if s.annot.as_mut().is_some_and(|a| a.doc.paste_into(session, &text)) {
                        cx.notify();
                    }
                });
                annot_after(cx);
            });
        })
        .detach();
    }
    annot_after(cx);
}

fn toggle_buffer(state: &Entity<State>, cx: &mut App) {
    let opened = state.update(cx, |s, cx| {
        let a = s.annot.as_mut()?;
        let open = a.panel != Some(Options::Buffer);
        a.panel = open.then_some(Options::Buffer);
        a.shelf.error = None;
        cx.notify();
        Some(open)
    });
    if opened == Some(true) {
        buffer_work(state, |_| Ok(None), cx);
    }
    annot_after(cx);
}

fn save_to_buffer(state: &Entity<State>, cx: &mut App) {
    let taken = state.update(cx, |s, cx| {
        let sources = s.sources.clone();
        let a = s.annot.as_mut()?;
        a.gesture.abort(&mut a.doc);
        let pick = a.for_buffer(&sources);
        a.panel = Some(Options::Buffer);
        a.shelf.error = pick.is_none().then_some(ShelfError::Save);
        cx.notify();
        Some((pick?, sources))
    });
    annot_after(cx);
    let Some((pick, sources)) = taken else { return };
    let work = move |dir: &std::path::Path| {
        let failed = |why: String| (ShelfError::Save, why);
        let frame = match pick {
            ToKeep::Cut(f) => f,
            ToKeep::Whole { region, items, connect_steps } => finish::crop_annotated(&sources, region, &items, connect_steps).ok_or_else(|| failed("the snip could not be cut".into()))?,
        };
        crate::snip::buffer::save(dir, &frame).map(Some).map_err(|e| failed(e.to_string()))
    };
    buffer_work(state, work, cx);
}

/// One thing done to the buffer's folder at a time.
static BUFFER: std::sync::Mutex<u64> = std::sync::Mutex::new(0);

/// `work` on the buffer's folder, then the folder listed again for the panel, all on a thread of their own. `work` returns the id of
/// a picture it saved. What comes back for a snip that has ended is dropped; the write itself is still waited for.
fn buffer_work(state: &Entity<State>, work: impl FnOnce(&std::path::Path) -> Result<Option<u64>, (ShelfError, String)> + Send + 'static, cx: &mut App) {
    work_begin();
    let scale = state.read(cx).model.monitors().iter().fold(1.0f32, |s, m| s.max(m.scale));
    let fit = ((plan::THUMB_W * scale).round() as u32, (plan::THUMB_H * scale).round() as u32);
    let done = crate::blocking::run("hypersnip-buffer", move || {
        let mut seq = BUFFER.lock().unwrap_or_else(|p| p.into_inner());
        let dir = crate::snip::buffer::dir();
        let worked = match &dir {
            Some(dir) => work(dir),
            None => Err((ShelfError::Save, "there is no folder for it".into())),
        };
        let listed = dir.map(|dir| crate::snip::buffer::list(&dir, fit));
        *seq += 1;
        (*seq, worked, listed)
    });
    let state = state.downgrade();
    cx.spawn(async move |cx| {
        let done = done.await;
        cx.update(|cx| {
            let current = state.upgrade().filter(|state| cx.try_global::<Session>().is_some_and(|s| s.state == *state));
            if let (Some((seq, worked, listed)), Some(state)) = (done, current) {
                let (newest, mut error) = match worked {
                    Ok(id) => (id, None),
                    Err((kind, why)) => {
                        log::warn!("snip: the buffer: {why}");
                        (None, Some(kind))
                    }
                };
                let entries = match listed {
                    Some(Ok(v)) => Some(v.into_iter().filter_map(kept_of).collect()),
                    Some(Err(e)) => {
                        log::warn!("snip: the buffer could not be listed: {e}");
                        error = error.or(Some(ShelfError::Read));
                        None
                    }
                    None => None,
                };
                state.update(cx, |s, cx| {
                    if let Some(a) = s.annot.as_mut() {
                        if let Some(entries) = entries {
                            a.restock(seq, entries);
                        }
                        a.shelf.newest = newest.or(a.shelf.newest);
                        a.shelf.error = error.or(a.shelf.error);
                    }
                    cx.notify();
                });
                drop_retired(&state, cx);
            }
            work_end(cx);
        });
    })
    .detach();
}

/// A listed picture with its thumbnail as the toolkit draws it.
fn kept_of(e: crate::snip::buffer::Entry) -> Option<Kept> {
    let size = (e.thumb.width, e.thumb.height);
    let thumb = image::RgbaImage::from_raw(size.0, size.1, e.thumb.bgra)?;
    Some(Kept { id: e.id, size: e.size, thumb: Arc::new(RenderImage::new(vec![image::Frame::new(thumb)])), thumb_size: size })
}

fn insert_from_buffer(state: &Entity<State>, id: u64, cx: &mut App) {
    let read = crate::blocking::run("hypersnip-buffer-read", move || {
        let dir = crate::snip::buffer::dir().ok_or_else(|| "there is no folder for it".to_string())?;
        crate::snip::buffer::read(&dir, id).map_err(|e| e.to_string())
    });
    let state = state.downgrade();
    cx.spawn(async move |cx| {
        let read = read.await;
        cx.update(|cx| {
            let Some(state) = state.upgrade().filter(|state| cx.try_global::<Session>().is_some_and(|s| s.state == *state)) else { return };
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    match read {
                        Some(Ok(frame)) => a.insert(frame),
                        other => {
                            log::warn!("snip: a picture of the buffer could not be read: {:?}", other.map(|r| r.map(|_| ())));
                            a.panel = Some(Options::Buffer);
                            a.shelf.error = Some(ShelfError::Read);
                        }
                    }
                }
                cx.notify();
            });
            annot_after(cx);
        });
    })
    .detach();
}

/// A button of the annotation bar.
pub(crate) fn annot_do(action: BarAction, cx: &mut App) {
    let Some(state) = cx.try_global::<Session>().map(|s| s.state.clone()) else { return };
    match action {
        BarAction::Tool(t) => annot_command(Command::Tool(t), cx),
        BarAction::Undo => annot_command(Command::Undo, cx),
        BarAction::Redo => annot_command(Command::Redo, cx),
        BarAction::Copy => annot_command(Command::Copy, cx),
        BarAction::Save => annot_command(Command::Save, cx),
        BarAction::SaveAs => finish_annot(Finish::SaveAs, cx),
        BarAction::Cut => annot_command(Command::Cut, cx),
        BarAction::CopyPiece => annot_command(Command::CopyPiece, cx),
        BarAction::Paste => annot_command(Command::Paste, cx),
        BarAction::Close => cancel(cx),
        BarAction::Pin => pin_annot(cx),
        BarAction::Ocr => run_ocr_annot(cx),
        BarAction::Colour(c) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.set_color(c);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::Size(ix) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.set_size(ix);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::Censor(m) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.finish_edit();
                    a.doc.tool = Tool::Censor;
                    a.doc.set_censor_mode(m);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::Style(button) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.style(button);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::Picker => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.picker_button();
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::Shape(entry) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.choose_shape(entry);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::LineOptions | BarAction::BoxOptions => {
            let options = if action == BarAction::LineOptions { Options::Line } else { Options::Box };
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.panel = (a.panel != Some(options)).then_some(options);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::Line(choice) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.choose_line(choice);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::Label(choice) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.choose_label(choice);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::LabelCard => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.panel = (a.panel != Some(Options::Text)).then_some(Options::Text);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::Box(choice) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.choose_box(choice);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::Piece(choice) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.choose_piece(choice);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::CropPiece => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.gesture.abort(&mut a.doc);
                    a.doc.toggle_crop();
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::Buffer => toggle_buffer(&state, cx),
        BarAction::SaveToBuffer => save_to_buffer(&state, cx),
        BarAction::BufferInsert(id) => insert_from_buffer(&state, id, cx),
        BarAction::BufferRemove(id) => {
            buffer_work(&state, move |dir| crate::snip::buffer::remove(dir, id).map_err(|e| (ShelfError::Remove, e.to_string())).map(|()| None), cx);
        }
        BarAction::Layer(to) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.reorder(to);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::ToggleBackground => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.toggle_background();
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::ToggleConnectSteps => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.toggle_connect_steps();
                }
                cx.notify();
            });
            annot_after(cx);
        }
    }
}

/// The session ends in a picture: what is being typed is finished, and the snip goes the way of any other, with the annotations.
fn finish_annot(how: Finish, cx: &mut App) {
    let Some(state) = cx.try_global::<Session>().map(|s| s.state.clone()) else { return };
    let taken = state.update(cx, |s, _| {
        let a = s.annot.as_mut()?;
        a.doc.finish_edit();
        a.gesture.abort(&mut a.doc);
        Some((a.doc.sel, a.doc.items.clone(), a.doc.connect_steps))
    });
    let Some((region, items, connect_steps)) = taken else { return };
    let (autosave, save_as) = match how {
        Finish::Default => (None, false),
        Finish::CopyOnly => (Some(false), false),
        Finish::Save => (Some(true), false),
        Finish::SaveAs => (Some(false), true),
    };
    take_items(region, items, connect_steps, autosave, save_as, cx);
}

/// Pins the annotated region as a borderless always-on-top window on the desktop.
fn pin_annot(cx: &mut App) {
    let Some(state) = cx.try_global::<Session>().map(|s| s.state.clone()) else { return };
    let taken = state.update(cx, |s, _| {
        let a = s.annot.as_mut()?;
        a.doc.finish_edit();
        a.gesture.abort(&mut a.doc);
        Some((a.doc.sel, a.doc.items.clone(), a.doc.connect_steps))
    });
    let Some((region, items, connect_steps)) = taken else { return };
    let Some(session) = close_session(cx) else { return };
    let (sources, monitors) = {
        let st = session.state.read(cx);
        (st.sources.clone(), st.model.monitors().to_vec())
    };
    drop(session);
    let on = plan::notice_monitor(&region, &monitors);
    work_begin();
    let (tx, rx) = futures::channel::oneshot::channel();
    let spawned = std::thread::Builder::new().name("hypersnip-pin".into()).spawn(move || {
        let frame = finish::crop_annotated(&sources, region, &items, connect_steps);
        drop(sources);
        let _ = tx.send(frame);
    });
    if let Err(e) = spawned {
        log::warn!("snip: the pin thread could not be started: {e}");
        return work_end(cx);
    }
    cx.spawn(async move |cx| {
        let frame = rx.await;
        cx.update(|cx| {
            WORKING.fetch_sub(1, Ordering::Relaxed);
            match frame {
                Ok(Some(f)) => open_pin(f, region, on, &monitors, cx),
                _ => ended(cx),
            }
        });
    })
    .detach();
}

fn open_pin(frame: crate::snip::frame::Frame, region: Rect, on: usize, monitors: &[Monitor], cx: &mut App) {
    let Some(m) = monitors.get(on) else { return ended(cx) };
    let (width, height) = (frame.width, frame.height);
    let Some(src) = Source::from_frame(region, frame) else { return ended(cx) };
    let image = src.image;
    let infos = crate::win::monitors::list();
    let (x, y, w, h) = crate::win::monitors::logical_bounds(region, m.scale);
    let opts = hidden_popup(x, y, w, h, display_of(m, &infos, cx), WindowBackgroundAppearance::Opaque);
    PINNED.fetch_add(1, Ordering::Relaxed);
    let handle = match cx.open_window_sync(opts, move |_window, cx| cx.new(|cx| PinView::new(image, width, height, cx))) {
        Ok(h) => h,
        Err(e) => {
            PINNED.fetch_sub(1, Ordering::Relaxed);
            log::warn!("snip: the pinned window could not be made: {e:#}");
            return ended(cx);
        }
    };
    let Ok(hwnd) = handle.update(cx, |_, window, _| hwnd_of(window)) else { return };
    pin::place_pinned(hwnd, region);
}

/// The overlay's windows close and the session ends. Returns what it held, so that the caller can still use its state.
fn close_session(cx: &mut App) -> Option<Session> {
    if !cx.has_global::<Session>() {
        return None;
    }
    let s = cx.remove_global::<Session>();
    // (only while the front is still ours: a program that came up meanwhile keeps it)
    if let Some(game) = s.held_by.filter(|_| crate::snip::place::is_ours(crate::snip::place::foreground())) {
        crate::snip::place::take_front(game);
    }
    for h in &s.overlays {
        let _ = h.update(cx, |v, window, _| {
            v.release_picture(window);
            window.remove_window();
        });
    }
    if let Some(h) = &s.toolbar {
        let _ = h.update(cx, |v, window, _| {
            v.release_glass();
            window.remove_window();
        });
    }
    if let Some(h) = &s.annot_bar {
        let _ = h.update(cx, |v, window, _| {
            v.release_glass();
            window.remove_window();
        });
    }
    Some(s)
}

/// Escape, a right click or the close button.
pub fn cancel(cx: &mut App) {
    if close_session(cx).is_some() {
        log::info!("snip: cancelled");
        ended(cx);
    }
}

/// The toolbar's settings button: the snip goes and hypersnip's settings window comes, in this process.
///
/// It used to start the program again for them, but a `--snip` process (rustyfiles' Win+Shift+S when hypersnip has no hotkey of its
/// own) holds the single-instance pipe: the new start handed its "show the settings" to it and ended, and this process, not resident,
/// ignored it and ended with the snip. The button did nothing (Discord, 2026-12-24; the owner, 2026-12-25).
pub(crate) fn open_settings(cx: &mut App) {
    if STANDALONE.load(Ordering::Relaxed) {
        settings_here(cx);
    } else {
        cancel(cx);
        crate::settings_view::open(cx);
    }
}

/// A process that is only a snip (or a snip opened again) shows the settings window instead of ending: it ends when the window is
/// closed (`settings_closed`). A hotkey set there is held by the next resident start (sign-in, or hypersnip started from Start).
pub(crate) fn settings_here(cx: &mut App) {
    STANDALONE.store(false, Ordering::Relaxed);
    SETTINGS_HERE.store(true, Ordering::Relaxed);
    cancel(cx);
    crate::settings_view::open(cx);
}

/// Whether this process only shows the settings window for a snip (see [`settings_here`]).
pub(crate) fn only_settings() -> bool {
    SETTINGS_HERE.load(Ordering::Relaxed)
}

/// The typeface the snip's windows write in: the one rustyfiles' look chose (applied to the component theme).
pub(crate) fn ui_font(cx: &App) -> gpui::SharedString {
    gpui_kit::component::theme::Theme::global(cx).font_family.clone()
}

/// The user took `region` (device px of the virtual screen) as it is: the overlay goes away at once and the rest happens on a thread.
fn take(region: Rect, cx: &mut App) {
    take_items(region, Vec::new(), false, None, false, cx);
}

/// The snip is finished: `region` with `items` drawn on it. `autosave`: `Some` overrides the setting that saves every snip (Ctrl+C
/// copies only, Ctrl+S saves too; Enter leaves it to the setting). When `save_as` is true, opens the native Save As dialog so the user
/// can pick any folder on the fly without changing the default save directory.
fn take_items(region: Rect, items: Vec<Item>, connect_steps: bool, autosave: Option<bool>, save_as: bool, cx: &mut App) {
    let Some(session) = close_session(cx) else { return };
    let (sources, monitors) = {
        let st = session.state.read(cx);
        (st.sources.clone(), st.model.monitors().to_vec())
    };
    drop(session);
    let on = plan::notice_monitor(&region, &monitors);
    let mut settings = cx.try_global::<Settings>().cloned().unwrap_or_default();
    if let Some(save) = autosave {
        settings.autosave = save;
    }
    let out = Output::of(&settings);
    let auto_ocr = settings.auto_ocr;
    work_begin();
    let (tx, rx) = futures::channel::oneshot::channel();
    let spawned = std::thread::Builder::new().name("hypersnip-copy".into()).spawn(move || {
        let ocr_frame = if auto_ocr {
            let parts: Vec<crate::snip::frame::Part<'_>> = sources.iter().map(Source::part).collect();
            crate::snip::frame::crop_parts(&parts, region).map(|mut frame| {
                let _ = crate::annot::raster::render(&mut frame, (region.left, region.top), &items, connect_steps);
                std::sync::Arc::new(frame)
            })
        } else {
            None
        };
        let mut made = finish::run(&sources, region, &items, connect_steps, &settings, &out);
        // (the pictures go with this thread: the memory is back before the notice has been read)
        drop(sources);
        let mut picked_dir = None;
        if save_as && let Some(f) = &made.file {
            let default_name = crate::snip::save::file_name(&out.stem, f.ext, &crate::snip::save::local_time());
            if let Some(path) = crate::win::dialog::save_as(settings.save_as_initial_dir().as_deref(), &default_name, f.ext) {
                let res = crate::snip::save::write_to_path(&path, &f.bytes).map_err(crate::snip::save::SaveError::from);
                if let Ok(ref saved_path) = res
                    && let Some(parent) = saved_path.parent().filter(|p| !p.as_os_str().is_empty())
                {
                    picked_dir = Some(parent.to_string_lossy().into_owned());
                }
                made.outcome.saved = Some(res);
            }
        }
        crate::snip::save::open_saved(&settings, made.outcome.saved.as_ref());
        let _ = tx.send((made, picked_dir, ocr_frame));
    });
    if let Err(e) = spawned {
        // (the failure notice first: a `--snip` process ends when nothing is left, and the notice is what is left)
        fail(&format!("the copy thread could not be started: {e}"), &monitors, cx);
        return work_end(cx);
    }
    cx.spawn(async move |cx| {
        let made = rx.await;
        cx.update(|cx| match made {
            Ok((m, picked_dir, ocr_frame)) => {
                if let Some(frame) = ocr_frame {
                    open_ocr(frame, cx);
                }
                if let Some(dir) = picked_dir
                    && let Some(updated) = cx.try_global::<Settings>().map(|s| {
                        let mut next = s.clone();
                        next.last_save_as_dir = dir;
                        next
                    })
                {
                    cx.set_global(updated.clone());
                    cx.background_executor()
                        .spawn(async move {
                            if let Err(e) = crate::settings::save(&updated) {
                                log::warn!("the settings could not be written: {e}");
                            }
                        })
                        .detach();
                }
                after_snip(m, on, monitors, cx);
            }
            Err(_) => {
                WORKING.fetch_sub(1, Ordering::Relaxed);
                ended(cx);
            }
        });
    })
    .detach();
}

/// What follows a finished snip, as Settings › After a snip says: the notice, a Windows notification (the notice when Windows does
/// not show it), or nothing. A snip that went wrong always gets the notice or the notification. Ends the work `take_items` began.
fn after_snip(made: finish::Made, on: usize, monitors: Vec<Monitor>, cx: &mut App) {
    let after = cx.try_global::<Settings>().map(|s| s.after_snip).unwrap_or_default();
    // the chime, once the snip is copied (Settings › Play a sound when a snip is done)
    if plan::went_well(&made.outcome) && cx.try_global::<Settings>().is_some_and(|s| s.sound) {
        crate::win::sound::done();
    }
    match after {
        // (a snip that went well is offered to rustyfiles' HyperIsland first; the island not there or not taking it, the notice)
        AfterSnip::Notice if plan::went_well(&made.outcome) => {
            let (tx, rx) = futures::channel::oneshot::channel();
            let spawned = std::thread::Builder::new().name("hypersnip-island-offer".into()).spawn(move || {
                let shown = crate::win::island::offer(&island_notice(&made));
                let _ = tx.send((shown, made));
            });
            if let Err(e) = spawned {
                log::warn!("snip: the island thread could not be started: {e}");
                WORKING.fetch_sub(1, Ordering::Relaxed);
                return ended(cx);
            }
            cx.spawn(async move |cx| {
                let res = rx.await;
                cx.update(|cx| {
                    WORKING.fetch_sub(1, Ordering::Relaxed);
                    match res {
                        Ok((true, _)) => {
                            log::info!("snip: told by HyperIsland");
                            ended(cx)
                        }
                        Ok((false, made)) => open_notice(made, on, &monitors, cx),
                        Err(_) => ended(cx),
                    }
                });
            })
            .detach();
        }
        AfterSnip::Notice => {
            WORKING.fetch_sub(1, Ordering::Relaxed);
            open_notice(made, on, &monitors, cx)
        }
        AfterSnip::Nothing if plan::went_well(&made.outcome) => {
            log::info!("snip: copied, saved {}; no notice (the setting)", matches!(made.outcome.saved, Some(Ok(_))));
            WORKING.fetch_sub(1, Ordering::Relaxed);
            ended(cx)
        }
        AfterSnip::Nothing => {
            WORKING.fetch_sub(1, Ordering::Relaxed);
            open_notice(made, on, &monitors, cx)
        }
        AfterSnip::Windows => {
            // (the work count is held until Windows has the notification: a `--snip` process must not end before)
            let (tx, rx) = futures::channel::oneshot::channel();
            let spawned = std::thread::Builder::new().name("hypersnip-toast".into()).spawn(move || {
                let r = toast_for(&made);
                let _ = tx.send((r, made));
            });
            if let Err(e) = spawned {
                log::warn!("snip: the notification thread could not be started: {e}");
                WORKING.fetch_sub(1, Ordering::Relaxed);
                return ended(cx);
            }
            cx.spawn(async move |cx| {
                let res = rx.await;
                cx.update(|cx| {
                    WORKING.fetch_sub(1, Ordering::Relaxed);
                    match res {
                        Ok((Ok(()), _)) => {
                            log::info!("snip: told by a Windows notification");
                            ended(cx)
                        }
                        Ok((Err(e), made)) => {
                            log::warn!("snip: no Windows notification ({e}); the notice instead");
                            open_notice(made, on, &monitors, cx)
                        }
                        Err(_) => ended(cx),
                    }
                });
            })
            .detach();
        }
    }
}

/// The island's notice for a snip that went well: the notice's two lines, and a click that opens the snip again (a copy kept for it,
/// as the Windows notification's). Blocking (the copy is written).
fn island_notice(made: &finish::Made) -> crate::win::island::Notice {
    let o = &made.outcome;
    let kept = made.keep();
    use crate::win::island::Action;
    let mut actions = Vec::new();
    // the buttons: Copy again (the kept copy), and Show in folder when the snip was saved
    if let Some((id, _)) = &kept {
        actions.push(Action::Run { label: crate::text::island_copy().to_string(), verb: "copy", address: crate::snip::kept::uri(*id) });
    }
    if let Some(Ok(path)) = &o.saved {
        actions.push(Action::Show { label: crate::text::island_show().to_string(), path: path.display().to_string() });
    }
    crate::win::island::Notice {
        title: notice::headline_text(plan::headline(o)).to_string(),
        subtitle: notice::subtitle(o, false),
        icon: if o.copied.is_ok() { "copy" } else { "check" },
        open: kept.map(|(id, _)| crate::snip::kept::uri(id)),
        ms: 4000,
        actions,
    }
}

/// The Windows notification for `made`: the notice's two lines, the picture when there is a PNG or JPEG of it, and a click that
/// opens the snip again (a copy kept for it, `snip::kept`). Blocking.
fn toast_for(made: &finish::Made) -> Result<(), String> {
    let o = &made.outcome;
    let title = notice::headline_text(plan::headline(o));
    let line = notice::subtitle(o, false);
    let kept = made.keep();
    let pictured = |p: &std::path::Path| p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("png") || e.eq_ignore_ascii_case("jpg"));
    let image = match (&o.saved, &kept) {
        (Some(Ok(path)), _) if pictured(path) => Some(path.clone()),
        (_, Some((_, path))) if pictured(path) => Some(path.clone()),
        _ => None,
    };
    let launch = kept.as_ref().map(|(id, _)| crate::snip::kept::uri(*id));
    let hint = if launch.is_some() { crate::text::click_to_edit() } else { "" };
    crate::win::toast::show(title, &[&line, hint], image.as_deref(), launch.as_deref())
}

fn open_notice(made: finish::Made, on: usize, monitors: &[Monitor], cx: &mut App) {
    let Some(m) = monitors.get(on) else { return ended(cx) };
    let o: &plan::Outcome = &made.outcome;
    log::info!("snip: copied {}, saved {}", o.copied.is_ok(), matches!(o.saved, Some(Ok(_))));
    let infos = crate::win::monitors::list();
    let work = infos.iter().find(|i| i.rect == m.rect).map_or(m.rect, |i| i.work);
    let rect = plan::notice_rect(m, &work);
    let (x, y, w, h) = crate::win::monitors::logical_bounds(rect, m.scale);
    let opts = hidden_popup(x, y, w, h, display_of(m, &infos, cx), WindowBackgroundAppearance::Transparent);
    let handle = match cx.open_window_sync(opts, move |window, cx| cx.new(|cx| NoticeView::new(made, window, cx))) {
        Ok(h) => h,
        Err(e) => {
            log::warn!("snip: the notice could not be made: {e:#}");
            return ended(cx);
        }
    };
    let Ok(hwnd) = handle.update(cx, |_, window, _| hwnd_of(window)) else { return ended(cx) };
    cx.set_global(NoticeHost { handle });
    cx.spawn(async move |cx| {
        crate::snip::place::prepare_small(hwnd);
        crate::snip::place::place_small(hwnd, rect);
        cx.update(|cx| {
            if let Some(h) = cx.try_global::<NoticeHost>().map(|n| n.handle) {
                let _ = h.update(cx, |v, _, cx| v.begin(cx));
            }
        });
    })
    .detach();
}

/// Puts the notice's window away (if there is one) without looking at what ends.
fn close_notice_window(cx: &mut App) {
    if !cx.has_global::<NoticeHost>() {
        return;
    }
    let host = cx.remove_global::<NoticeHost>();
    let _ = host.handle.update(cx, |v, window, _| {
        v.release_glass();
        window.remove_window();
    });
}

/// The notice goes (its time is over, or its close button).
fn close_notice(cx: &mut App) {
    close_notice_window(cx);
    ended(cx);
}

/// Crops the annotated region on a worker thread and opens the OCR preview window with the recognized text.
fn run_ocr_annot(cx: &mut App) {
    let Some(state) = cx.try_global::<Session>().map(|s| s.state.clone()) else { return };
    let taken = state.update(cx, |s, _| {
        let a = s.annot.as_mut()?;
        a.doc.finish_edit();
        a.gesture.abort(&mut a.doc);
        Some((a.doc.sel, a.doc.items.clone(), a.doc.connect_steps))
    });
    let Some((region, items, connect_steps)) = taken else { return };
    let Some(session) = close_session(cx) else { return };
    let sources = session.state.read(cx).sources.clone();
    drop(session);

    work_begin();
    let (tx, rx) = futures::channel::oneshot::channel();
    let spawned = std::thread::Builder::new().name("hypersnip-ocr-crop".into()).spawn(move || {
        let parts: Vec<crate::snip::frame::Part<'_>> = sources.iter().map(Source::part).collect();
        let cropped = crate::snip::frame::crop_parts(&parts, region).map(|mut frame| {
            if !crate::annot::raster::render(&mut frame, (region.left, region.top), &items, connect_steps) {
                log::warn!("snip: annotations could not be drawn before OCR");
            }
            std::sync::Arc::new(frame)
        });
        drop(sources);
        let _ = tx.send(cropped);
    });
    if let Err(e) = spawned {
        log::warn!("snip: the OCR crop thread could not be started: {e}");
        return work_end(cx);
    }
    cx.spawn(async move |cx| {
        let res = rx.await;
        cx.update(|cx| {
            if let Ok(Some(frame)) = res {
                open_ocr(frame, cx);
            }
            work_end(cx);
        });
    })
    .detach();
}

fn open_ocr(frame: std::sync::Arc<crate::snip::frame::Frame>, cx: &mut App) {
    use gpui_kit::component::TitleBar;
    if let Some(old) = cx.try_global::<OcrHost>().map(|h| h.handle) {
        let _ = old.update(cx, |_, window, _| window.remove_window());
        cx.remove_global::<OcrHost>();
    }
    let base = TitleBar::window_options();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(ocr_view::WIDTH), px(ocr_view::HEIGHT)), cx))),
        window_min_size: Some(size(px(360.0), px(260.0))),
        titlebar: base.titlebar.map(|t| TitlebarOptions { title: Some(crate::text::ocr_title().into()), ..t }),
        ..base
    };
    match cx.open_window_sync(options, move |window, cx| cx.new(|cx| OcrView::new(frame, window, cx))) {
        Ok(handle) => {
            if let Ok(view) = handle.entity(cx) {
                cx.set_global(OcrHost { handle, view: view.entity_id() });
            }
            cx.activate(true);
        }
        Err(e) => log::warn!("snip: the OCR window could not be made: {e:#}"),
    }
}

/// The preview `view` is gone. A window that another snip's preview replaced must not take that newer one's entry with it.
pub(crate) fn ocr_closed(view: EntityId, cx: &mut App) {
    if cx.try_global::<OcrHost>().is_some_and(|h| h.view == view) {
        cx.remove_global::<OcrHost>();
    }
    ended(cx);
}

#[cfg(test)]
mod tests {
    // (explicit names: a glob would bring in the toolkit's `test` attribute)
    use super::{WindowBackgroundAppearance, hidden_popup};

    #[test]
    fn the_overlay_windows_are_made_hidden_and_never_take_the_focus() {
        let o = hidden_popup(1.0, 2.0, 300.0, 200.0, None, WindowBackgroundAppearance::Opaque);
        assert!(!o.show && !o.focus, "shown by `place` once placed, never focused");
        assert!(o.titlebar.is_none() && !o.is_movable && !o.is_resizable && !o.is_minimizable);
    }
}

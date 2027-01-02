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
//! | `toolbar.rs` | Region / Window / Screen and the close button |
//! | `notice.rs` | "Copied to the clipboard" and Save |
//! | `bar.rs` | the glass and the fill the toolbar and the notice share |
//! | `annotate.rs` | the annotation session of the overlay and how its shapes, text and handles are drawn |
//! | `annot_bar.rs` | the tools, colours, sizes and actions beside the snip |
//! | `recording.rs` | the GIF switch's recording of the chosen region and its panel |

mod annot_bar;
mod annotate;
mod bar;
mod finish;
mod notice;
mod ocr_view;
mod overlay;
mod pin;
pub mod plan;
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
use annotate::Annot;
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
    /// Tracks last single-tap shortcut key (`Space`, `A`, `E`) for double-tap upgrades (`Crop`, `Arrow`, `FormatPainter`).
    last_tool_key: Option<(u32, Instant)>,
    /// Cursor position recorded right when the screenshot began (auto-placed when selecting `Tool::Cursor`).
    captured_cursor: Option<(i32, i32)>,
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
    // Nested capture: when taking a fresh snip while an annotation session is already open,
    // keep the current overlay, annotations, and toolbar visible while capturing so the user can snip inside a snip.
    let nested = revisit.is_none() && cx.has_global::<Session>();
    let had_session = if nested { false } else { close_session(cx).is_some() };
    if CAPTURING.load(Ordering::Relaxed) || WORKING.load(Ordering::Relaxed) > 0 || (!nested && cx.has_global::<Session>()) {
        log::info!("snip: one is already going on");
        return;
    }
    // the last snip's notice (or overlay) is put away first; the screen needs a moment to show the desktop without it
    let settle = !nested && (cx.has_global::<NoticeHost>() || had_session);
    close_notice_window(cx);
    CAPTURING.store(true, Ordering::Relaxed);
    let capture_cursor = cx.try_global::<Settings>().is_some_and(|s| s.capture_cursor);
    let (tx, rx) = futures::channel::oneshot::channel();
    let spawned = std::thread::Builder::new().name("hypersnip-capture".into()).spawn(move || {
        if settle {
            std::thread::sleep(Duration::from_millis(90));
        }
        let captured = crate::snip::capture::capture_all(capture_cursor);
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
                Some(Ok(Ok((captured, chosen)))) => {
                    if nested {
                        let _ = close_session(cx);
                    }
                    begin(captured, chosen, cx);
                }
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
#[allow(dead_code)]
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
    let sub_wins: Vec<_> = windows.iter().take(6).copied().collect();
    let sub_limit = crate::snip::geom::virtual_screen(&monitors);
    let mut model = Model::new(monitors.clone(), windows);
    // (the window under the pointer is outlined from the first frame, before the pointer has moved)
    if let Some(p) = pointer {
        model.pointer_moved(p);
    }
    let state = cx.new(|_| State { model, sources: sources.clone(), annot: None, gif: false });
    if chosen.is_none() && !sub_wins.is_empty() {
        let st_sub = state.downgrade();
        cx.spawn(async move |cx| {
            let rects = cx.background_executor().spawn(async move { crate::snip::capture::list_sub_regions(&sub_wins, sub_limit) }).await;
            let _ = cx.update(|cx| {
                let Some(st) = st_sub.upgrade() else { return };
                st.update(cx, |s, cx| {
                    if s.annot.is_none() {
                        s.model.set_sub_regions(rects);
                        cx.notify();
                    }
                });
            });
        })
        .detach();
    }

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

    let bar = plan::toolbar_rect(&monitors[on], plan::toolbar_width(toolbar::labels_width(cx)));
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
                    for key in pressed {
                        match key {
                            Key::Escape => {
                                cancel(cx);
                                return false;
                            }
                            Key::Tab => toggle_snap(cx),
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
    cx.set_global(Session { state, overlays, toolbar, annot_bar: None, _tasks: vec![keys], _keys: grab, held_by, last_tool_key: None, captured_cursor: pointer });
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

/// Tab: snapping to windows on or off.
fn toggle_snap(cx: &mut App) {
    if let Some(state) = cx.try_global::<Session>().map(|s| s.state.clone()) {
        state.update(cx, |s, cx| {
            s.model.toggle_snap();
            cx.notify();
        });
    }
}

/// One step of the debug build's test script (`testhook`), through the functions a key or a click calls.
#[cfg(debug_assertions)]
pub(crate) fn test_step(step: crate::testhook::Step, cx: &mut App) {
    use crate::testhook::Step;
    let Some(state) = cx.try_global::<Session>().map(|s| s.state.clone()) else { return };
    match step {
        Step::Point(x, y) => state.update(cx, |s, cx| {
            s.model.pointer_moved((x, y));
            cx.notify();
        }),
        Step::Tab => toggle_snap(cx),
        Step::Full => {
            full_screen(cx);
        }
        Step::Take(region) => take(region, cx),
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
            annot_pointer(Ptr::Down, f(from), shift, cx);
            annot_pointer(Ptr::Move, ((from.0 + to.0) as f32 / 2.0, (from.1 + to.1) as f32 / 2.0), shift, cx);
            annot_pointer(Ptr::Move, f(to), shift, cx);
            annot_pointer(Ptr::Up, f(to), shift, cx);
        }
        Step::Click(at) => {
            annot_pointer(Ptr::Down, (at.0 as f32, at.1 as f32), false, cx);
            annot_pointer(Ptr::Up, (at.0 as f32, at.1 as f32), false, cx);
        }
        Step::Type(text) => annot_command(Command::Type(text), cx),
        Step::Command(c) => annot_command(c, cx),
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
    let captured_cursor = cx.try_global::<Session>().and_then(|s| s.captured_cursor);
    state.update(cx, |s, cx| {
        let mut ann = Annot::new(region, limit, m.scale);
        ann.doc.captured_cursor = captured_cursor.map(|(px, py)| (px as f32, py as f32));
        s.annot = Some(ann);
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
                // Re-assert topmost after overlay glass finishes initializing (only if bar is still alive).
                cx.background_executor().timer(Duration::from_millis(60)).await;
                let _ = cx.update(|cx| {
                    if handle.update(cx, |_, _, _| ()).is_ok() {
                        crate::snip::place::place_small(hwnd, bar_rect);
                    }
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

/// Dynamically resizes and recenters the annotation bar window to hug the active tool's options.
pub(crate) fn resize_annot_bar(bar_w: f32, cx: &mut App) {
    let Some((state, handle)) = cx.try_global::<Session>().and_then(|s| s.annot_bar.map(|h| (s.state.clone(), h))) else { return };
    let rect_opt = {
        let st = state.read(cx);
        st.annot.as_ref().and_then(|a| {
            let mons = st.model.monitors();
            let ix = plan::notice_monitor(&a.doc.sel, mons);
            let m = mons.get(ix).or_else(|| mons.first()).copied()?;
            Some(plan::annot_bar_rect_sized(&a.doc.sel, &m, bar_w))
        })
    };
    if let Some(bar_rect) = rect_opt
        && let Ok(hwnd) = handle.update(cx, |_, window, _| hwnd_of(window))
    {
        crate::snip::place::place_small(hwnd, bar_rect);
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

pub(crate) fn annot_hover(pos: Option<(f32, f32)>, cx: &mut App) {
    let Some(state) = cx.try_global::<Session>().map(|s| s.state.clone()) else { return };
    state.update(cx, |s, cx| {
        if let Some(a) = s.annot.as_mut() {
            let mut changed = false;
            if a.hover_pos != pos {
                a.hover_pos = pos;
                changed = true;
            }
            if a.handles_hidden
                && let Some(p) = pos
                && a.wheel_hide_pos.is_none_or(|wp| ((p.0 - wp.0).powi(2) + (p.1 - wp.1).powi(2)).sqrt() > 24.0 * a.doc.unit)
            {
                a.handles_hidden = false;
                a.wheel_hide_pos = None;
                changed = true;
            }
            if changed {
                cx.notify();
            }
        }
    });
}

/// Right-press on an existing object selects it and begins dragging immediately (returns `true` if handled).
pub(crate) fn annot_right_down(p: (f32, f32), cx: &mut App) -> bool {
    let Some(state) = cx.try_global::<Session>().map(|s| s.state.clone()) else { return false };
    let hit = state.update(cx, |s, cx| {
        let Some(a) = s.annot.as_mut() else { return false };
        a.handles_hidden = false;
        a.wheel_hide_pos = None;
        if !a.doc.sel_f().contains(p) {
            return false;
        }
        if a.gesture.right_press(&mut a.doc, p) {
            cx.notify();
            return true;
        }
        false
    });
    if hit {
        annot_after(cx);
    }
    hit
}

pub(crate) fn annot_right_click(p: (f32, f32), double: bool, cx: &mut App) {
    let Some(state) = cx.try_global::<Session>().map(|s| s.state.clone()) else { return };
    let action = state.update(cx, |s, cx| {
        let Some(a) = s.annot.as_mut() else { return 0u8 };
        let inside = a.doc.sel_f().contains(p);
        // Right-clicking on empty canvas or outside the capture frame deselects / exits tool / cancels.
        if inside && a.doc.top_hit(p).is_some() {
            return 0;
        }
        if double {
            a.doc.finish_edit();
            a.gesture.abort(&mut a.doc);
            if a.doc.tool != Tool::Select {
                a.doc.selected = None;
                a.doc.set_tool(Tool::Select);
                cx.notify();
                return 2;
            }
            if a.doc.selected.take().is_some() {
                cx.notify();
                return 2;
            }
            cx.notify();
            return 3;
        }
        if a.doc.selected.is_some() {
            a.doc.finish_edit();
            a.doc.selected = None;
            cx.notify();
            return 2;
        }
        if a.gesture.active() {
            a.gesture.abort(&mut a.doc);
            cx.notify();
            return 2;
        }
        if a.doc.escape() {
            cx.notify();
            return 2;
        }
        if a.doc.tool != Tool::Select {
            a.doc.set_tool(Tool::Select);
            cx.notify();
            return 2;
        }
        3
    });
    match action {
        1 | 2 => annot_after(cx),
        3 => cancel(cx),
        _ => {}
    }
}

pub(crate) fn annot_pointer(kind: Ptr, p: (f32, f32), shift: bool, cx: &mut App) {
    annot_pointer_opts(kind, p, shift, false, 1, cx);
}

pub(crate) fn annot_pointer_opts(kind: Ptr, p: (f32, f32), shift: bool, alt: bool, click_count: usize, cx: &mut App) {
    use crate::annot::gesture::Done;
    let Some(state) = cx.try_global::<Session>().map(|s| s.state.clone()) else { return };
    let done = state.update(cx, |s, cx| {
        let a = s.annot.as_mut()?;
        let r = match kind {
            Ptr::Down => {
                a.handles_hidden = false;
                a.wheel_hide_pos = None;
                a.gesture.press_with_opts(&mut a.doc, p, shift, alt, click_count);
                Done::Nothing
            }
            Ptr::Move => {
                if !a.gesture.active() {
                    return None;
                }
                a.gesture.moved(&mut a.doc, p, shift);
                Done::Nothing
            }
            Ptr::Up => a.gesture.released(&mut a.doc, p, shift),
        };
        cx.notify();
        Some(r)
    });
    let Some(done) = done else { return };
    if done == Done::Commit {
        // defer so overlay windows are never closed from inside their own mouse-up handler
        cx.defer(|cx| finish_annot(Finish::Save, cx));
        return;
    }
    if let Done::Pick(at) = done {
        let picked = state.read(cx).pixel_at((at.0.round() as i32, at.1.round() as i32));
        if let Some(c) = picked {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.record_picked_color(c);
                    a.doc.set_color(c);
                }
                cx.notify();
            });
            #[cfg(debug_assertions)]
            let skip_clip = crate::testhook::no_clipboard();
            #[cfg(not(debug_assertions))]
            let skip_clip = false;
            if !skip_clip {
                let hex = color_hex(c);
                cx.background_executor()
                    .spawn(async move {
                        if let Err(e) = crate::snip::clip::write_text(&hex) {
                            log::warn!("picker clipboard copy failed: {e}");
                        }
                    })
                    .detach();
            }
        }
    }
    if kind != Ptr::Move {
        annot_after(cx);
    }
}

/// Mouse wheel while annotating: hover-aware discrete/smooth adjustments with modifier options.
/// Hides all selection & center Move handles during any scroll (plain, Shift, Ctrl, Ctrl+Shift).
pub(crate) fn annot_wheel(steps: f32, mods: crate::annot::model::WheelMods, at: Option<(f32, f32)>, cx: &mut App) {
    let Some(state) = cx.try_global::<Session>().map(|s| s.state.clone()) else { return };
    let changed = state.update(cx, |s, cx| {
        let Some(a) = s.annot.as_mut() else { return false };
        let was_hidden = a.handles_hidden;
        a.handles_hidden = true;
        a.wheel_hide_pos = at;
        let did = a.doc.adjust_wheel(steps, mods, at);
        if did || !was_hidden {
            cx.notify();
        }
        did
    });
    if changed {
        annot_after(cx);
    }
}

/// After a change that is over: the typing mode of the key hook follows the text being typed (showing the floating Win32 `EDIT`
/// near the item for Vietnamese IME suggestions), and the censors'/blur patches are made.
fn annot_after(cx: &mut App) {
    let Some(state) = cx.try_global::<Session>().map(|s| s.state.clone()) else { return };
    let typing_info = state.update(cx, |s, cx| {
        let sources = s.sources.clone();
        let a = s.annot.as_mut()?;
        if !a.gesture.active() {
            a.refresh_patches(&sources);
        }
        cx.notify();
        Some(a.doc.editing.and_then(|id| {
            a.doc.editing_box_info().map(|(txt, r)| (id, txt, (r.l.round() as i32, r.t.round() as i32, r.width().round() as i32, r.height().round() as i32)))
        }))
    });
    if let (Some(info), Some(k)) = (typing_info, cx.try_global::<Session>().and_then(|s| s._keys.as_ref())) {
        match info {
            Some((id, txt, rect)) => k.set_typing_box(true, Some(id), &txt, Some(rect)),
            None => k.set_typing_box(false, None, "", None),
        }
    }
}

/// One key of the session, from the hook.
fn annot_key(ev: input::KeyInput, cx: &mut App) {
    let typing = cx.try_global::<Session>().is_some_and(|s| s.state.read(cx).annot.as_ref().is_some_and(|a| a.doc.editing.is_some()));
    if !typing && !ev.ctrl && ev.vk == 0x52 {
        // Pressing R while already on Shape/Rect cycles Rect -> Ellipse -> Polygon -> Star.
        let on_rect = cx.try_global::<Session>().is_some_and(|s| s.state.read(cx).annot.as_ref().is_some_and(|a| a.doc.tool == Tool::Rect));
        if on_rect {
            return annot_do(BarAction::CycleShapeKind(1), cx);
        }
    }
    if !typing && !ev.ctrl && matches!(ev.vk, input::VK_SPACE | 0x41 | 0x45) {
        let now = Instant::now();
        let is_double = cx.try_global::<Session>().is_some_and(|s| {
            s.last_tool_key.is_some_and(|(vk, t)| vk == ev.vk && now.duration_since(t) <= Duration::from_millis(400))
        });
        cx.update_global::<Session, _>(|s, _| {
            s.last_tool_key = if is_double { None } else { Some((ev.vk, now)) };
        });
        let tool = match (ev.vk, is_double) {
            (input::VK_SPACE, false) => Tool::Select,
            (input::VK_SPACE, true) => Tool::Crop,
            (0x41, false) => Tool::Line,
            (0x41, true) => Tool::Arrow,
            (0x45, false) => Tool::Picker,
            (0x45, true) => {
                if let Some(state) = cx.try_global::<Session>().map(|s| s.state.clone()) {
                    state.update(cx, |s, _| {
                        if let Some(a) = s.annot.as_mut() {
                            a.doc.copied_format = None;
                        }
                    });
                }
                Tool::FormatPainter
            }
            _ => unreachable!(),
        };
        return annot_command(Command::Tool(tool), cx);
    }
    if let Some(cmd) = input::command(&ev, typing) {
        if matches!(cmd, Command::ToggleBold | Command::ToggleItalic | Command::ToggleUnderline | Command::ToggleStrike) {
            if let Some(state) = cx.try_global::<Session>().map(|s| s.state.clone()) {
                let sel_range = ev.sel_range;
                state.update(cx, |s, cx| {
                    if let Some(a) = s.annot.as_mut() {
                        match cmd {
                            Command::ToggleBold => a.doc.toggle_text_style_range(sel_range, |st| st.bold = !st.bold),
                            Command::ToggleItalic => a.doc.toggle_text_style_range(sel_range, |st| st.italic = !st.italic),
                            Command::ToggleUnderline => a.doc.toggle_text_style_range(sel_range, |st| st.underline = !st.underline),
                            Command::ToggleStrike => a.doc.toggle_text_style_range(sel_range, |st| st.strike = !st.strike),
                            _ => {}
                        }
                    }
                    cx.notify();
                });
                annot_after(cx);
            }
            return;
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
        Command::Default => return finish_annot(Finish::Default, cx),
        _ => {}
    }
    let mut cancel_it = false;
    state.update(cx, |s, cx| {
        let Some(a) = s.annot.as_mut() else { return };
        match cmd {
            Command::Tool(t) => {
                a.doc.finish_edit();
                a.gesture.abort(&mut a.doc);
                a.doc.set_tool(t);
                // (a drawing tool starts afresh: the colour and size it is given must not recolour the item last drawn)
                if t != Tool::Select {
                    a.doc.selected = None;
                }
                if t == Tool::Cursor {
                    a.doc.auto_place_captured_cursor();
                }
            }
            Command::Undo => {
                a.gesture.abort(&mut a.doc);
                a.doc.undo();
            }
            Command::Redo => {
                a.gesture.abort(&mut a.doc);
                a.doc.redo();
            }
            Command::Delete => {
                a.doc.delete_selected();
            }
            Command::Duplicate => {
                a.doc.duplicate_selected();
            }
            Command::Nudge(dx, dy) => {
                a.doc.nudge_selected(dx, dy);
            }
            Command::ToggleBold => a.doc.toggle_text_style(|s| s.bold = !s.bold),
            Command::ToggleItalic => a.doc.toggle_text_style(|s| s.italic = !s.italic),
            Command::ToggleUnderline => a.doc.toggle_text_style(|s| s.underline = !s.underline),
            Command::ToggleStrike => a.doc.toggle_text_style(|s| s.strike = !s.strike),
            Command::AlignLeft => a.doc.set_text_align(crate::annot::model::TextAlign::Left),
            Command::AlignCenter => a.doc.set_text_align(crate::annot::model::TextAlign::Center),
            Command::AlignRight => a.doc.set_text_align(crate::annot::model::TextAlign::Right),
            Command::SetFont(idx) => a.doc.set_font_index(idx),
            Command::Escape => {
                // a drag in the air is dropped first, then the typing ends, then the selection goes, and only then the snip is cancelled
                if a.gesture.active() {
                    a.gesture.abort(&mut a.doc);
                } else if !a.doc.escape() {
                    cancel_it = true;
                }
            }
            Command::Type(t) => {
                a.doc.type_text(&t);
            }
            Command::SetText(t) => {
                a.doc.set_editing_text(&t);
            }
            Command::Backspace => {
                a.doc.backspace();
            }
            Command::Newline => {
                a.doc.type_text("\n");
            }
            Command::FinishText => a.doc.finish_edit(),
            Command::Copy | Command::Save | Command::Default => {}
        }
        cx.notify();
    });
    if cancel_it {
        return cancel(cx);
    }
    annot_after(cx);
}

/// A toolbar option pill was scrolled: hide selection handles while adjusting, then apply `action`.
pub(crate) fn annot_do_wheel(action: BarAction, cx: &mut App) {
    if let Some(state) = cx.try_global::<Session>().map(|s| s.state.clone()) {
        state.update(cx, |s, cx| {
            if let Some(a) = s.annot.as_mut() {
                a.handles_hidden = true;
                a.wheel_hide_pos = None;
                cx.notify();
            }
        });
    }
    annot_do(action, cx);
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
        BarAction::ToggleConnectSteps => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.toggle_connect_steps();
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::CycleStrokeStyle(dir) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    let next = if dir >= 0 { a.doc.stroke_style.next() } else { a.doc.stroke_style.prev() };
                    a.doc.set_stroke_style(next);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::CycleArrowHead(dir) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    let sel_kind = a.doc.selected.and_then(|id| a.doc.item(id)).map(|i| &i.kind);
                    let cur = match sel_kind {
                        Some(crate::annot::model::Kind::Line { .. }) => a.doc.line_head,
                        Some(crate::annot::model::Kind::Pencil { .. }) => a.doc.pen_head,
                        Some(_) => a.doc.arrow_head,
                        None => match a.doc.tool {
                            Tool::Line => a.doc.line_head,
                            Tool::Pencil => a.doc.pen_head,
                            _ => a.doc.arrow_head,
                        },
                    };
                    let next = if dir >= 0 { cur.next() } else { cur.prev() };
                    a.doc.set_arrow_head(next);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::ToggleArrowTextAlign => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.toggle_arrow_text_align();
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::CycleFont(dir) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    let next = if dir >= 0 { a.doc.font.next() } else { a.doc.font.prev() };
                    a.doc.set_font(next);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::CycleRectRadius => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.cycle_rect_radius();
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::CycleShapeKind(dir) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    let next = if dir >= 0 { a.doc.shape_kind.next() } else { a.doc.shape_kind.prev() };
                    a.doc.set_shape_kind(next);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::StepShapeSides(delta) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.step_shape_sides(delta);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::CycleRectFill(dir) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.cycle_rect_fill(dir);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::CycleTextFrame(dir) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    let next = if dir >= 0 { a.doc.text_frame.next() } else { a.doc.text_frame.prev() };
                    a.doc.set_text_frame(next);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::StepDashScale(dir) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.step_dash_scale(dir);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::StepArrowScale(dir) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.step_arrow_scale(dir);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::StepRectRadius(step) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.step_corner_radius(step);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::CycleStepShape(dir) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    let next = if dir >= 0 { a.doc.step_shape.next() } else { a.doc.step_shape.prev() };
                    a.doc.set_step_shape(next);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::ToggleStepSeq => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.set_step_seq(a.doc.step_seq.toggle());
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::CycleFillStyle(dir) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    let next = if dir >= 0 { a.doc.fill_style.next() } else { a.doc.fill_style.prev() };
                    a.doc.set_fill_style(next);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::CycleColorTarget => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.cycle_color_target();
                }
                cx.notify();
            });
        }
        BarAction::ToggleBox => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.toggle_selected_text_box();
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::ToggleTail => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.toggle_selected_tail();
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::CycleBorderWidth => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.cycle_border_width();
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::StepBorderWidth(delta) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.step_border_width(delta);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::StepPenSmooth(delta) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.step_pen_smooth(delta);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::CycleBorderStyle(dir) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    let next = if dir >= 0 { a.doc.border_style.next() } else { a.doc.border_style.prev() };
                    a.doc.set_border_style(next);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::CycleArrowShape(dir) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    let sel_kind = a.doc.selected.and_then(|id| a.doc.item(id)).map(|i| &i.kind);
                    let cur = match sel_kind {
                        Some(crate::annot::model::Kind::Line { .. }) => a.doc.line_shape,
                        Some(crate::annot::model::Kind::Pencil { .. }) => a.doc.pen_shape,
                        Some(_) => a.doc.arrow_shape,
                        None => match a.doc.tool {
                            Tool::Line => a.doc.line_shape,
                            Tool::Pencil => a.doc.pen_shape,
                            _ => a.doc.arrow_shape,
                        },
                    };
                    let next = if dir >= 0 { cur.next() } else { cur.prev() };
                    a.doc.set_arrow_shape(next);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::CycleCurveMode(dir) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    let next = if dir >= 0 { a.doc.curve_mode.next() } else { a.doc.curve_mode.prev() };
                    a.doc.set_curve_mode(next);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::CycleConnectHead(dir) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    let next = if dir >= 0 { a.doc.connect_head.next() } else { a.doc.connect_head.prev() };
                    a.doc.set_connect_head(next);
                }
                cx.notify();
            });
        }
        BarAction::CycleConnectShape(dir) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    let next = if dir >= 0 { a.doc.connect_shape.next() } else { a.doc.connect_shape.prev() };
                    a.doc.set_connect_shape(next);
                }
                cx.notify();
            });
        }
        BarAction::StepConnectWidth(dir) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    let step = if dir >= 0.0 { 1.0 } else { -1.0 } * a.doc.unit;
                    a.doc.set_connect_width(a.doc.connect_width + step);
                }
                cx.notify();
            });
        }
        BarAction::StepConnectArrowScale(dir) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    let step = if dir >= 0.0 { 0.25 } else { -0.25 };
                    a.doc.set_connect_arrow_scale(a.doc.connect_arrow_scale + step);
                }
                cx.notify();
            });
        }
        BarAction::StepConnectDashScale(dir) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    let step = if dir >= 0.0 { 0.25 } else { -0.25 };
                    a.doc.set_connect_dash_scale(a.doc.connect_dash_scale + step);
                }
                cx.notify();
            });
        }
        BarAction::CycleConnectStyle(dir) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    let next = if dir >= 0 { a.doc.connect_style.next() } else { a.doc.connect_style.prev() };
                    a.doc.set_connect_style(next);
                }
                cx.notify();
            });
        }
        BarAction::StepShadowBlur(delta) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.step_shadow_blur(delta);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::StepShadowOpacity(delta) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.step_shadow_opacity(delta);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::StepCensorStrength(dir) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.step_censor_strength(dir);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::AdjustOpacity(delta) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.adjust_opacity(delta);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::CycleCursorStyle(dir) => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    let next = if dir >= 0 { a.doc.cursor_style.next() } else { a.doc.cursor_style.prev() };
                    a.doc.set_cursor_style(next);
                }
                cx.notify();
            });
            annot_after(cx);
        }
        BarAction::ToggleShadow => {
            state.update(cx, |s, cx| {
                if let Some(a) = s.annot.as_mut() {
                    a.doc.toggle_shadow();
                }
                cx.notify();
            });
            annot_after(cx);
        }
    }
}

fn doc_connect_cfg(a: &Annot) -> crate::annot::raster::ConnectConfig {
    crate::annot::raster::ConnectConfig {
        width: a.doc.connect_width,
        ends: a.doc.connect_head,
        shape: a.doc.connect_shape,
        arrow_scale: a.doc.connect_arrow_scale,
        style: a.doc.connect_style,
        dash_scale: a.doc.connect_dash_scale,
    }
}

/// The session ends in a picture: what is being typed is finished, and the snip goes the way of any other, with the annotations.
fn finish_annot(how: Finish, cx: &mut App) {
    let Some(state) = cx.try_global::<Session>().map(|s| s.state.clone()) else { return };
    let taken = state.update(cx, |s, _| {
        let a = s.annot.as_mut()?;
        a.doc.finish_edit();
        a.gesture.abort(&mut a.doc);
        Some((a.doc.sel, a.doc.items.clone(), a.doc.connect_steps, doc_connect_cfg(a)))
    });
    let Some((region, items, connect_steps, cfg)) = taken else { return };
    let (autosave, save_as) = match how {
        Finish::Default => (None, false),
        Finish::CopyOnly => (Some(false), false),
        Finish::Save => (Some(true), false),
        Finish::SaveAs => (Some(false), true),
    };
    take_items_connect(region, items, connect_steps, cfg, autosave, save_as, cx);
}

/// Pins the annotated region as a borderless always-on-top window on the desktop.
fn pin_annot(cx: &mut App) {
    let Some(state) = cx.try_global::<Session>().map(|s| s.state.clone()) else { return };
    let taken = state.update(cx, |s, _| {
        let a = s.annot.as_mut()?;
        a.doc.finish_edit();
        a.gesture.abort(&mut a.doc);
        Some((a.doc.sel, a.doc.items.clone(), a.doc.connect_steps, doc_connect_cfg(a)))
    });
    let Some((region, items, connect_steps, cfg)) = taken else { return };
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
        let frame = finish::crop_annotated_connect(&sources, region, &items, connect_steps, cfg);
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
    take_items_connect(region, items, connect_steps, crate::annot::raster::ConnectConfig::default(), autosave, save_as, cx);
}

#[allow(clippy::too_many_arguments)]
fn take_items_connect(
    region: Rect,
    items: Vec<Item>,
    connect_steps: bool,
    cfg: crate::annot::raster::ConnectConfig,
    autosave: Option<bool>,
    save_as: bool,
    cx: &mut App,
) {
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
                let _ = crate::annot::raster::render_with_connect(&mut frame, (region.left, region.top), &items, connect_steps, cfg);
                std::sync::Arc::new(frame)
            })
        } else {
            None
        };
        let mut made = finish::run_connect(&sources, region, &items, connect_steps, cfg, &settings, &out);
        // (the pictures go with this thread: the memory is back before the notice has been read)
        drop(sources);
        let mut picked_dir = None;
        if save_as && let Some(f) = &made.file {
            let default_name = crate::snip::save::file_name(&out.stem, f.ext, &crate::snip::save::local_time());
            if let Some(path) = crate::win::dialog::save_as(settings.save_as_initial_dir().as_deref(), &default_name, f.ext) {
                let res = crate::snip::save::write_to_path(&path, &f.bytes).map_err(|e| e.to_string());
                if let Ok(ref saved_path) = res
                    && let Some(parent) = saved_path.parent().filter(|p| !p.as_os_str().is_empty())
                {
                    picked_dir = Some(parent.to_string_lossy().into_owned());
                }
                made.outcome.saved = Some(res);
            }
        }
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
        Some((a.doc.sel, a.doc.items.clone(), a.doc.connect_steps, doc_connect_cfg(a)))
    });
    let Some((region, items, connect_steps, cfg)) = taken else { return };
    let Some(session) = close_session(cx) else { return };
    let sources = session.state.read(cx).sources.clone();
    drop(session);

    work_begin();
    let (tx, rx) = futures::channel::oneshot::channel();
    let spawned = std::thread::Builder::new().name("hypersnip-ocr-crop".into()).spawn(move || {
        let parts: Vec<crate::snip::frame::Part<'_>> = sources.iter().map(Source::part).collect();
        let cropped = crate::snip::frame::crop_parts(&parts, region).map(|mut frame| {
            if !crate::annot::raster::render_with_connect(&mut frame, (region.left, region.top), &items, connect_steps, cfg) {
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

/// Formats a picked RGB colour as uppercase `#RRGGBB` for clipboard copy.
fn color_hex(c: crate::annot::model::Color) -> String {
    format!("#{:02X}{:02X}{:02X}", c.0, c.1, c.2)
}

#[cfg(test)]
mod tests {
    // (explicit names: a glob would bring in the toolkit's `test` attribute)
    use super::{WindowBackgroundAppearance, color_hex, hidden_popup};

    #[test]
    fn the_overlay_windows_are_made_hidden_and_never_take_the_focus() {
        let o = hidden_popup(1.0, 2.0, 300.0, 200.0, None, WindowBackgroundAppearance::Opaque);
        assert!(!o.show && !o.focus, "shown by `place` once placed, never focused");
        assert!(o.titlebar.is_none() && !o.is_movable && !o.is_resizable && !o.is_minimizable);
    }

    #[test]
    fn color_hex_formats_uppercase_rrggbb() {
        assert_eq!(color_hex(crate::annot::model::Color(0x0A, 0xFF, 0x3C)), "#0AFF3C");
        assert_eq!(color_hex(crate::annot::model::Color(0, 0, 0)), "#000000");
    }
}

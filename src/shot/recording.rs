//! The GIF recording of a chosen region (the toolbar's GIF switch): the overlay goes, a small panel beside the region counts the
//! seconds and offers Stop, the region is recorded for the length of the setting (`snip::gif` does the frames and the file), and the
//! panel then says where the GIF went. The GIF is always saved (an animation is a file; on the clipboard it is that file, as Explorer
//! copies one, so Discord, a chat or a folder takes it whole).
//!
//! The panel is kept out of screen capture, so it is never in the clip even when it stands inside the region (a region that fills the
//! monitor). Like the other small windows it never takes the foreground.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::bar::{self, Colors, PopupGlass};
use super::plan;
use crate::rect::Rect;
use crate::settings::{AfterSnip, Settings};
use crate::snip::gif::{self, Progress};
use crate::text;

/// The panel of the recording that is on.
pub(super) struct RecorderHost {
    handle: WindowHandle<RecorderView>,
}

impl Global for RecorderHost {}

/// A recording is on (its panel is up): a second GIF waits for it.
pub(super) fn active(cx: &App) -> bool {
    cx.has_global::<RecorderHost>()
}

/// How the recording ended.
#[derive(Clone, Debug)]
enum Phase {
    Recording,
    Writing,
    Done { path: PathBuf, copied: bool },
    Failed,
}

pub struct RecorderView {
    progress: Arc<Progress>,
    total_ms: u32,
    phase: Phase,
    /// When the end was shown: the panel goes six seconds later unless the pointer is on it.
    ended_at: Option<Instant>,
    hovered: bool,
    hwnd: isize,
    popup: PopupGlass,
    _watch: Option<Task<()>>,
    _tick: Option<Task<()>>,
}

impl RecorderView {
    fn new(progress: Arc<Progress>, seconds: u8, window: &mut Window) -> Self {
        RecorderView {
            progress,
            total_ms: u32::from(seconds) * 1000,
            phase: Phase::Recording,
            ended_at: None,
            hovered: false,
            hwnd: super::hwnd_of(window),
            popup: PopupGlass::none(),
            _watch: None,
            _tick: None,
        }
    }

    /// Shown in its place: a redraw ten times a second while the seconds run (and to close it once the end has been read).
    ///
    /// NO GLASS on this panel while it records: where HyperGlass works through a Windows.Graphics.Capture session, the engine makes
    /// its windows visible to screen capture again (so rustyfiles' own windows show in screenshots), which would put the panel into the
    /// clip it records (seen on 2026-12-23). The panel keeps the plain card fill and stays out of capture until the recording is over;
    /// `finish` gives it the glass then, as the snip's notice has it.
    fn begin(&mut self, cx: &mut Context<Self>) {
        self._tick = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(100)).await;
                let Ok(go_on) = this.update(cx, |v, cx| {
                    if matches!(v.phase, Phase::Recording) && v.progress.writing.load(Ordering::Relaxed) {
                        v.phase = Phase::Writing;
                    }
                    cx.notify();
                    match v.ended_at {
                        Some(t) if !v.hovered && t.elapsed() >= Duration::from_secs(6) => {
                            cx.defer(close);
                            false
                        }
                        _ => true,
                    }
                }) else {
                    break;
                };
                if !go_on {
                    break;
                }
            }
        }));
    }

    fn finish(&mut self, result: Result<Kept, String>, cx: &mut Context<Self>) {
        self.phase = match result {
            Ok(Kept { saved: path, copied, .. }) => Phase::Done { path, copied },
            Err(e) => {
                log::warn!("gif: {e}");
                Phase::Failed
            }
        };
        self.ended_at = Some(Instant::now());
        // The frames are all taken now, so the glass can no longer get into the clip: the panel that says where the GIF went is drawn
        // like the snip's notice, with HyperGlass when rustyfiles is on it (without it, GIF notices were the plain card while snip
        // notices had the glass).
        if self._watch.is_none() {
            self.popup = PopupGlass::start(self.hwnd, &crate::look::current(cx));
            self._watch = Some(bar::watch(cx, |v: &mut RecorderView| &mut v.popup));
        }
        cx.notify();
    }

    fn stop(&mut self) {
        self.progress.stop.store(true, Ordering::Relaxed);
    }

    fn release_glass(&mut self) {
        self._watch = None;
        self._tick = None;
        self.popup.release();
    }
}

/// "0:03 / 0:05"
pub fn clock(ms: u32, total_ms: u32) -> String {
    let s = |ms: u32| {
        let t = ms / 1000;
        format!("{}:{:02}", t / 60, t % 60)
    };
    format!("{} / {}", s(ms.min(total_ms)), s(total_ms))
}

impl Render for RecorderView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (look, surface) = bar::look_of(cx);
        let c = Colors::of(&look);
        let fill = self.popup.fill(&look, surface);
        let (hover, pressed) = (c.hover, c.pressed);
        let red = hsla(0.0, 0.78, 0.55, 1.0);
        let elapsed = self.progress.elapsed_ms.load(Ordering::Relaxed);
        let (title, sub): (SharedString, SharedString) = match &self.phase {
            Phase::Recording => (text::gif_recording().into(), clock(elapsed, self.total_ms).into()),
            Phase::Writing => (text::gif_writing().into(), clock(elapsed, self.total_ms).into()),
            Phase::Done { path, copied } => (
                if *copied { text::gif_copied_and_saved() } else { text::gif_saved() }.into(),
                path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default().into(),
            ),
            Phase::Failed => (text::gif_failed().into(), SharedString::default()),
        };
        // the mark: a red dot that breathes while recording, a check or a cross at the end
        let pulse = 0.55 + 0.45 * ((elapsed as f32 / 1000.0) * std::f32::consts::PI).cos().abs();
        let mark = match &self.phase {
            Phase::Recording => div().size(px(12.)).rounded_full().bg(Hsla { a: pulse, ..red }).into_any_element(),
            Phase::Writing => Icon::new(IconName::Loader).size(px(16.)).text_color(c.secondary).into_any_element(),
            Phase::Done { .. } => Icon::new(IconName::Check).size(px(16.)).text_color(c.on_accent).into_any_element(),
            Phase::Failed => Icon::new(IconName::X).size(px(16.)).text_color(c.text).into_any_element(),
        };
        let mark_bg = match &self.phase {
            Phase::Done { .. } => c.accent,
            Phase::Recording => Hsla { a: 0.16, ..red },
            _ => c.field,
        };
        let button = |id: &'static str| {
            div().id(id).h(px(30.)).px(px(12.)).flex().flex_shrink_0().items_center().gap(px(6.)).rounded(px(7.)).bg(c.field).cursor_pointer().hover(move |s| s.bg(hover)).active(move |s| s.bg(pressed)).text_size(px(13.))
        };
        let done_path = match &self.phase {
            Phase::Done { path, .. } => Some(path.clone()),
            _ => None,
        };
        h_flex()
            .id("gif-panel")
            .font_family(super::ui_font(cx))
            .size_full()
            .bg(fill)
            .px(px(12.))
            .gap(px(10.))
            .items_center()
            .text_color(c.text)
            .on_hover(cx.listener(|this, on: &bool, _, _| this.hovered = *on))
            .child(div().size(px(30.)).flex_shrink_0().flex().items_center().justify_center().rounded_full().bg(mark_bg).child(mark))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().text_size(px(13.5)).font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(div().truncate().text_size(px(12.)).text_color(c.secondary).child(sub)),
            )
            .when(matches!(self.phase, Phase::Recording), |d| {
                d.child(
                    button("gif-stop")
                        .child(Icon::new(IconName::CircleStop).size(px(15.)).text_color(red))
                        .child(text::gif_stop())
                        .on_click(cx.listener(|this, _, _, _| this.stop())),
                )
            })
            .when_some(done_path, |d, path| {
                d.child(
                    button("gif-show")
                        .child(Icon::new(IconName::FolderOpen).size(px(15.)))
                        .child(text::gif_show())
                        .on_click(move |_, _, _| show_in_folder(&path)),
                )
            })
            .when(matches!(self.phase, Phase::Done { .. } | Phase::Failed), |d| {
                d.child(
                    div()
                        .id("gif-close")
                        .size(px(28.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(7.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .active(move |s| s.bg(pressed))
                        .child(Icon::new(IconName::X).size(px(14.)))
                        .on_click(cx.listener(|_, _, _, cx| cx.defer(close))),
                )
            })
    }
}

/// Explorer opens the folder with the file selected.
fn show_in_folder(path: &std::path::Path) {
    use std::os::windows::process::CommandExt;
    // (the quotes go around the path alone: `arg` puts them around the whole "/select,..." when the name has a space, which every
    // recording's has, and Explorer then opens Documents; issue 26)
    let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", path.display())).spawn();
}

/// The region was chosen with the GIF switch on: the overlay goes and the recording begins.
pub(super) fn start(region: Rect, cx: &mut App) {
    // (the work is counted before the session goes, or a `--snip` process would end in between)
    super::work_begin();
    let Some(session) = super::close_session(cx) else { return super::work_end(cx) };
    let monitors = session.state.read(cx).model.monitors().to_vec();
    drop(session);
    let settings = cx.try_global::<Settings>().cloned().unwrap_or_default();
    let seconds = settings.gif_seconds.clamp(gif::MIN_SECONDS, gif::MAX_SECONDS);
    let on = plan::notice_monitor(&region, &monitors);
    let Some(m) = monitors.get(on).copied() else { return super::work_end(cx) };
    let rect = plan::recorder_rect(&region, &m);
    let infos = crate::win::monitors::list();
    let (x, y, w, h) = crate::win::monitors::logical_bounds(rect, m.scale);
    let opts = super::hidden_popup(x, y, w, h, super::display_of(&m, &infos, cx), WindowBackgroundAppearance::Transparent);
    let progress = Arc::new(Progress::default());
    let p = progress.clone();
    let handle = match cx.open_window_sync(opts, move |window, cx| cx.new(|_| RecorderView::new(p, seconds, window))) {
        Ok(h) => h,
        Err(e) => {
            log::warn!("gif: the panel could not be made: {e:#}");
            return super::work_end(cx);
        }
    };
    let hwnd = handle.update(cx, |v, _, _| v.hwnd).unwrap_or(0);
    cx.set_global(RecorderHost { handle });
    log::info!("gif: recording {}x{} for {seconds} s", region.width(), region.height());
    cx.spawn(async move |cx| {
        crate::snip::place::prepare_small(hwnd);
        // (out of the clip before it is shown: it may stand inside the region)
        if !bar::keep_out_of_capture(hwnd) {
            log::warn!("gif: the panel may show in the clip");
        }
        crate::snip::place::place_small(hwnd, rect);
        cx.update(|cx| {
            let _ = handle.update(cx, |v, _, cx| v.begin(cx));
        });
        // the overlay's windows need a moment to be gone from the screen the recording copies
        cx.background_executor().timer(Duration::from_millis(250)).await;
        let (tx, rx) = futures::channel::oneshot::channel();
        let spawned = std::thread::Builder::new().name("hypersnip-gif".into()).spawn(move || {
            let _ = tx.send(record_and_keep(region, seconds, progress, &settings));
        });
        let result = match spawned {
            Ok(_) => rx.await.unwrap_or_else(|_| Err("the recording thread ended".to_string())),
            Err(e) => Err(format!("the recording thread could not be started: {e}")),
        };
        cx.update(|cx| after(result, handle, cx));
    })
    .detach();
}

/// Where a recording ended up.
struct Kept {
    saved: PathBuf,
    /// The clipboard's own file. It holds only a path, and the saved file may be moved before it is pasted.
    own: PathBuf,
    copied: bool,
}

/// How many recordings stay for the clipboard and its history.
const KEEP: usize = 5;

/// Gives the recording `tmp` the name of the saved file, beside it, and removes the oldest ones there.
fn keep_for_clipboard(tmp: &std::path::Path, saved: &std::path::Path) -> std::io::Result<PathBuf> {
    let (Some(dir), Some(name)) = (tmp.parent(), saved.file_name()) else { return Err(std::io::ErrorKind::InvalidInput.into()) };
    let own = dir.join(name);
    std::fs::rename(tmp, &own)?;
    let mut others: Vec<_> = std::fs::read_dir(dir)?.flatten().filter(|e| e.path() != own).filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
    others.sort_by_key(|o| std::cmp::Reverse(o.0));
    for (_, old) in others.into_iter().skip(KEEP - 1) {
        let _ = std::fs::remove_file(old);
    }
    Ok(own)
}

/// Records into a temporary file, then saves it to the save folder under the snip's name scheme and puts the temporary one on the
/// clipboard.
fn record_and_keep(region: Rect, seconds: u8, progress: Arc<Progress>, settings: &Settings) -> Result<Kept, String> {
    let dir = std::env::temp_dir().join("HyperSnip").join("gif");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let tmp = dir.join(format!("rec-{}-{stamp}.gif", std::process::id()));
    let result = (|| {
        let file = std::fs::File::create(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
        let rec = gif::record(region, u32::from(seconds), progress, file)?;
        log::info!("gif: {} frames in {:.1} s ({} skipped)", rec.frames, rec.seconds, rec.skipped);
        let bytes = std::fs::read(&tmp).map_err(|e| e.to_string())?;
        let now = crate::snip::save::local_time();
        let folder = settings.target_folder(&now).ok_or("no folder to save the GIF in")?;
        let path = crate::snip::save::save_file(&folder, &bytes, text::recording_name(), "gif", &now).map_err(|e| format!("{}: {e}", folder.display()))?;
        let own = keep_for_clipboard(&tmp, &path).unwrap_or_else(|e| {
            log::warn!("gif: the clipboard gets the saved file: {e}");
            path.clone()
        });
        // (a scripted test run must not touch the user's own clipboard)
        #[cfg(debug_assertions)]
        if crate::testhook::no_clipboard() {
            return Ok(Kept { saved: path, own, copied: true });
        }
        let copied = match crate::snip::clip::SystemClipboard::new().and_then(|mut c| crate::snip::clip::copy_file(&mut c, &own)) {
            Ok(()) => true,
            Err(e) => {
                log::warn!("gif: not copied: {e}");
                false
            }
        };
        Ok(Kept { saved: path, own, copied })
    })();
    let _ = std::fs::remove_file(&tmp);
    result
}

/// The recording is over: the panel says so (Settings › After a snip: the panel, a Windows notification, or nothing).
fn after(result: Result<Kept, String>, handle: WindowHandle<RecorderView>, cx: &mut App) {
    let after = cx.try_global::<Settings>().map(|s| s.after_snip).unwrap_or_default();
    let ok = result.is_ok();
    // the chime, once the GIF is saved (the same switch as a snip's)
    if ok && cx.try_global::<Settings>().is_some_and(|s| s.sound) {
        crate::win::sound::done();
    }
    // (with the panel as the setting, a GIF that went well is offered to rustyfiles' HyperIsland first: a click there shows the file)
    if after == AfterSnip::Notice
        && let Ok(Kept { saved: path, own, copied }) = &result
    {
        let n = crate::win::island::Notice {
            title: if *copied { text::gif_copied_and_saved() } else { text::gif_saved() }.to_string(),
            subtitle: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            icon: "video",
            open: Some(path.display().to_string()),
            ms: 4000,
            actions: vec![
                crate::win::island::Action::Run { label: text::island_copy().to_string(), verb: "copy", address: crate::snip::copy::file_uri(own) },
                crate::win::island::Action::Show { label: text::island_show().to_string(), path: path.display().to_string() },
            ],
        };
        let (tx, rx) = futures::channel::oneshot::channel();
        std::thread::spawn(move || {
            let _ = tx.send(crate::win::island::offer(&n));
        });
        cx.spawn(async move |cx| {
            let shown = rx.await.unwrap_or(false);
            cx.update(|cx| {
                if shown {
                    close(cx)
                } else {
                    let _ = handle.update(cx, |v, _, cx| v.finish(result, cx));
                }
            });
        })
        .detach();
        return;
    }
    if ok && after != AfterSnip::Notice {
        if after == AfterSnip::Windows
            && let Ok(Kept { saved: path, copied, .. }) = &result
        {
            let title = if *copied { text::gif_copied_and_saved() } else { text::gif_saved() }.to_string();
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            std::thread::spawn(move || {
                if let Err(e) = crate::win::toast::show(&title, &[&name], None, None) {
                    log::warn!("gif: no notification: {e}");
                }
            });
        }
        return close(cx);
    }
    let _ = handle.update(cx, |v, _, cx| v.finish(result, cx));
}

/// The panel goes, and with it the recording's work.
fn close(cx: &mut App) {
    if !cx.has_global::<RecorderHost>() {
        return;
    }
    let host = cx.remove_global::<RecorderHost>();
    let _ = host.handle.update(cx, |v, window, _| {
        v.stop();
        v.release_glass();
        window.remove_window();
    });
    super::work_end(cx);
}

#[cfg(test)]
mod tests {
    use super::{KEEP, clock, keep_for_clipboard};

    #[test]
    fn the_clipboards_recording_outlives_the_saved_one_and_only_the_newest_stay() {
        let dir = std::env::temp_dir().join(format!("hypersnip-gif-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut last = dir.clone();
        for i in 0..KEEP + 2 {
            let tmp = dir.join("rec.gif");
            std::fs::write(&tmp, b"GIF89a").unwrap();
            // (a saved file that is gone already)
            last = keep_for_clipboard(&tmp, &std::path::Path::new(r"C:\saves").join(format!("Screen recording {i}.gif"))).unwrap();
            assert!(last.is_file() && !tmp.exists());
        }
        assert_eq!(last, dir.join(format!("Screen recording {}.gif", KEEP + 1)));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), KEEP);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_clock_counts_up_to_the_length() {
        assert_eq!(clock(0, 5000), "0:00 / 0:05");
        assert_eq!(clock(3400, 5000), "0:03 / 0:05");
        assert_eq!(clock(9000, 5000), "0:05 / 0:05", "never past the length");
        assert_eq!(clock(0, 30000), "0:00 / 0:30");
    }
}

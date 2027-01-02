//! The GIF recording of a chosen region (the toolbar's GIF switch): the overlay goes, a small panel beside the region counts the
//! seconds and offers Stop, the region is recorded for the length of the setting (`snip::gif` does the frames and the file), and the
//! panel then says where the GIF went. The GIF is always saved (an animation is a file; on the clipboard it is that file, as Explorer
//! copies one, so Discord, a chat or a folder takes it whole).
//!
//! The panel is kept out of screen capture, so it is never in the clip even when it stands inside the region (a region that fills the
//! monitor). Like the other small windows it never takes the foreground.

use std::path::{Path, PathBuf};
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
use crate::snip::save::{LocalTime, SaveError, open_saved, show_in_folder};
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
    Done(Kept),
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
            Ok(kept) => Phase::Done(kept),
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
            Phase::Done(kept) => (kept.title().into(), kept.line().into()),
            Phase::Failed => (text::gif_failed().into(), SharedString::default()),
        };
        let unsaved = matches!(&self.phase, Phase::Done(kept) if kept.saved.is_err());
        let whole = sub.clone();
        // the mark: a red dot that breathes while recording, a check or a cross at the end
        let pulse = 0.55 + 0.45 * ((elapsed as f32 / 1000.0) * std::f32::consts::PI).cos().abs();
        let mark = match &self.phase {
            Phase::Recording => div().size(px(12.)).rounded_full().bg(Hsla { a: pulse, ..red }).into_any_element(),
            Phase::Writing => Icon::new(IconName::Loader).size(px(16.)).text_color(c.secondary).into_any_element(),
            Phase::Done(_) if !unsaved => Icon::new(IconName::Check).size(px(16.)).text_color(c.on_accent).into_any_element(),
            Phase::Done(_) | Phase::Failed => Icon::new(IconName::X).size(px(16.)).text_color(c.text).into_any_element(),
        };
        let mark_bg = match &self.phase {
            Phase::Done(_) if !unsaved => c.accent,
            Phase::Recording => Hsla { a: 0.16, ..red },
            _ => c.field,
        };
        let button = |id: &'static str| {
            div().id(id).h(px(30.)).px(px(12.)).flex().flex_shrink_0().items_center().gap(px(6.)).rounded(px(7.)).bg(c.field).cursor_pointer().hover(move |s| s.bg(hover)).active(move |s| s.bg(pressed)).text_size(px(13.))
        };
        let done_path = match &self.phase {
            Phase::Done(kept) => Some(kept.shown().to_path_buf()),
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
                    .child(
                        div()
                            .id("gif-line")
                            .truncate()
                            .text_size(px(12.))
                            .text_color(if unsaved { look.palette.danger } else { c.secondary })
                            .child(sub)
                            .when(unsaved, |d| d.tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(whole.clone()).build(w, cx))),
                    ),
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
            .when(matches!(self.phase, Phase::Done(_) | Phase::Failed), |d| {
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
#[derive(Clone, Debug)]
struct Kept {
    saved: Result<PathBuf, SaveError>,
    /// The clipboard's own file. It holds only a path, and the saved file may be moved before it is pasted.
    own: PathBuf,
    copied: bool,
}

impl Kept {
    fn title(&self) -> &'static str {
        match (self.saved.is_ok(), self.copied) {
            (true, true) => text::gif_copied_and_saved(),
            (true, false) => text::gif_saved(),
            (false, true) => text::gif_only_copied(),
            (false, false) => text::gif_only_kept(),
        }
    }

    /// The file's name, or why there is none.
    fn line(&self) -> String {
        match &self.saved {
            Ok(path) => path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            Err(SaveError::ProjectMissing(project)) => text::folder_missing(project),
            Err(SaveError::Failed(_)) => text::save_failed().to_string(),
        }
    }

    /// The file "Show" shows: the saved one, else the temporary copy.
    fn shown(&self) -> &Path {
        self.saved.as_deref().unwrap_or(&self.own)
    }
}

/// How many recordings stay for the clipboard and its history.
const KEEP: usize = 5;

/// Gives the recording `tmp` the name of the saved file, beside it, and removes the oldest ones there.
fn keep_for_clipboard(tmp: &Path, saved: &Path) -> std::io::Result<PathBuf> {
    let (Some(dir), Some(name)) = (tmp.parent(), saved.file_name()) else { return Err(std::io::ErrorKind::InvalidInput.into()) };
    let own = dir.join(name);
    std::fs::rename(tmp, &own)?;
    // (from here on `tmp` is gone: old ones that cannot be listed are no reason to report a failure)
    let mut others: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.path() != own).filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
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
    let recorded = std::fs::File::create(&tmp).map_err(|e| format!("{}: {e}", tmp.display())).and_then(|file| gif::record(region, u32::from(seconds), progress, file));
    match recorded {
        Ok(rec) => log::info!("gif: {} frames in {:.1} s ({} skipped)", rec.frames, rec.seconds, rec.skipped),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
    }
    let now = crate::snip::save::local_time();
    let kept = keep_recording(&tmp, settings.target_folder(&now), &now, |own| {
        // (a scripted test run must not touch the user's own clipboard)
        #[cfg(debug_assertions)]
        if crate::testhook::no_clipboard() {
            return Ok(());
        }
        crate::snip::clip::SystemClipboard::new().and_then(|mut c| crate::snip::clip::copy_file(&mut c, own))
    });
    open_saved(settings, Some(&kept.saved));
    Ok(kept)
}

/// Saves the finished recording `tmp` into `folder` and gives the clipboard (`copy`) a file of its own. Whatever fails, the recording
/// stays somewhere: it cannot be made again.
fn keep_recording(tmp: &Path, folder: Result<PathBuf, SaveError>, now: &LocalTime, copy: impl FnOnce(&Path) -> Result<(), String>) -> Kept {
    let stem = text::recording_name();
    let saved = folder.and_then(|folder| {
        let written = std::fs::read(tmp).and_then(|bytes| crate::snip::save::save_file(&folder, &bytes, stem, "gif", now));
        written.map_err(|e| SaveError::Failed(format!("{}: {e}", folder.display())))
    });
    let name = saved.clone().unwrap_or_else(|_| crate::snip::save::file_name(stem, "gif", now).into());
    let own = keep_for_clipboard(tmp, &name).unwrap_or_else(|e| match &saved {
        Ok(path) => {
            log::warn!("gif: the clipboard gets the saved file: {e}");
            let _ = std::fs::remove_file(tmp);
            path.clone()
        }
        Err(_) => {
            log::warn!("gif: the recording keeps its temporary name: {e}");
            tmp.to_path_buf()
        }
    });
    if let Err(e) = &saved {
        log::warn!("gif: not saved, kept as {}: {e}", own.display());
    }
    let copied = copy(&own).inspect_err(|e| log::warn!("gif: not copied: {e}")).is_ok();
    Kept { saved, own, copied }
}

/// The recording is over: the panel says so (Settings › After a snip: the panel, a Windows notification, or nothing).
fn after(result: Result<Kept, String>, handle: WindowHandle<RecorderView>, cx: &mut App) {
    let after = cx.try_global::<Settings>().map(|s| s.after_snip).unwrap_or_default();
    let ok = result.as_ref().is_ok_and(|kept| kept.saved.is_ok());
    // the chime, once the GIF is saved (the same switch as a snip's)
    if ok && cx.try_global::<Settings>().is_some_and(|s| s.sound) {
        crate::win::sound::done();
    }
    // (with the panel as the setting, a GIF that went well is offered to rustyfiles' HyperIsland first: a click there shows the file)
    if after == AfterSnip::Notice
        && let Ok(kept @ Kept { saved: Ok(path), own, .. }) = &result
    {
        let n = crate::win::island::Notice {
            title: kept.title().to_string(),
            subtitle: kept.line(),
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
            && let Ok(kept) = &result
        {
            let (title, name) = (kept.title(), kept.line());
            std::thread::spawn(move || {
                if let Err(e) = crate::win::toast::show(title, &[&name], None, None) {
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
    use std::path::{Path, PathBuf};

    use super::{KEEP, Kept, clock, keep_for_clipboard, keep_recording};
    use crate::settings::Project;
    use crate::snip::save::{LocalTime, SaveError};

    const NOW: LocalTime = LocalTime { year: 2027, month: 1, day: 2, hour: 3, minute: 4, second: 5 };

    /// A recording in a folder of the test's own.
    fn recording(tag: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("hypersnip-rescue-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let tmp = dir.join("rec-1.gif");
        std::fs::write(&tmp, b"GIF89a").unwrap();
        (dir, tmp)
    }

    fn missing() -> SaveError {
        SaveError::ProjectMissing(Project { name: "Kiosk".into(), folder: r"E:\kiosk".into() })
    }

    #[test]
    fn a_recording_that_cannot_be_saved_is_kept_and_copied() {
        let (dir, tmp) = recording("save");
        let mut copied = None;
        let kept = keep_recording(&tmp, Err(missing()), &NOW, |p| {
            copied = Some(p.to_path_buf());
            Ok(())
        });
        assert_eq!(kept.own, dir.join("Screen recording 2027-01-02 030405.gif"));
        assert_eq!(std::fs::read(&kept.own).unwrap(), b"GIF89a");
        assert_eq!((copied.as_ref(), kept.shown()), (Some(&kept.own), kept.own.as_path()));
        assert_eq!((kept.title(), kept.line().as_str()), ("GIF copied, but not saved", r"Folder missing: Kiosk (E:\kiosk)"));
        // the same for a folder that cannot be written to (a file is in its place)
        let (dir2, tmp) = recording("write");
        std::fs::write(dir2.join("blocked"), b"x").unwrap();
        let kept = keep_recording(&tmp, Ok(dir2.join("blocked")), &NOW, |_| Ok(()));
        assert!(matches!(kept.saved, Err(SaveError::Failed(_))) && kept.own.is_file());
        assert_eq!(kept.line(), "Could not save the file");
        for d in [dir, dir2] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn a_recording_survives_a_clipboard_that_fails_too() {
        let (dir, tmp) = recording("clip");
        let kept = keep_recording(&tmp, Err(missing()), &NOW, |_| Err("busy".into()));
        assert!(!kept.copied && kept.shown().is_file());
        assert_eq!(kept.title(), "GIF not saved or copied");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_recording_that_cannot_get_its_name_stays_under_the_temporary_one() {
        let (dir, tmp) = recording("rename");
        // (a folder has the name)
        std::fs::create_dir(dir.join("Screen recording 2027-01-02 030405.gif")).unwrap();
        let kept = keep_recording(&tmp, Err(missing()), &NOW, |_| Ok(()));
        assert!(kept.own == tmp && tmp.is_file());
        // once it is saved the temporary one is not needed
        let kept = keep_recording(&tmp, Ok(dir.join("saves")), &NOW, |_| Ok(()));
        assert!(kept.saved.as_ref().is_ok_and(|p| *p == kept.own && p.is_file()) && !tmp.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_saved_recording_says_its_name() {
        let kept = |copied| Kept { saved: Ok(r"D:\web\a.gif".into()), own: "b.gif".into(), copied };
        assert_eq!((kept(true).title(), kept(false).title()), ("GIF copied and saved", "GIF saved"));
        assert_eq!((kept(true).line().as_str(), kept(true).shown()), ("a.gif", Path::new(r"D:\web\a.gif")));
    }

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

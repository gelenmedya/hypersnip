//! The quiet notice after a snip: a small panel above the bottom of the work area that says "Copied to the clipboard" (or what else
//! became of it) and offers "Save", which writes the file to the save folder. It goes after six seconds unless the pointer is on it or a
//! save is going on. It never takes the foreground, so the program the user was in keeps the keyboard.

use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::bar::{self, Colors, PopupGlass};
use super::finish::{self, FileBytes, Made};
use super::plan::{self, Headline, Outcome};
use crate::settings::Settings;
use crate::snip::save::SaveError;
use crate::text;

pub struct NoticeView {
    outcome: Outcome,
    /// The file `Save` writes (the bytes the setting's format made).
    file: Option<FileBytes>,
    hwnd: isize,
    popup: PopupGlass,
    _watch: Option<Task<()>>,
    /// When the notice was shown, or when its last save ended: the six seconds count from here.
    started: Instant,
    hovered: bool,
    saving: bool,
    _tasks: Vec<Task<()>>,
}

/// The first line.
pub(super) fn headline_text(h: Headline) -> &'static str {
    match h {
        Headline::Copied => text::copied(),
        Headline::CopiedAndSaved => text::copied_and_saved(),
        Headline::SavedOnly => text::saved(),
        Headline::NotCopied => text::not_copied(),
        Headline::Failed => text::not_taken(),
    }
}

/// The second line: what a save is doing, else the file's name once it is saved, a failed save, or else the size of the picture.
pub(super) fn subtitle(o: &Outcome, saving: bool) -> String {
    if saving {
        return text::saving().to_string();
    }
    match (&o.saved, o.size) {
        (Some(Ok(path)), _) => path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        (Some(Err(SaveError::ProjectMissing(project))), _) => text::not_saved_missing(project),
        (Some(Err(SaveError::Failed(_))), _) => text::save_failed().to_string(),
        (None, Some((w, h))) => plan::size_text(w as i32, h as i32),
        (None, None) => String::new(),
    }
}

impl NoticeView {
    pub fn new(made: Made, window: &mut Window, _cx: &mut Context<Self>) -> Self {
        let hwnd = super::hwnd_of(window);
        NoticeView {
            outcome: made.outcome,
            file: made.file,
            hwnd,
            popup: PopupGlass::none(),
            _watch: None,
            started: Instant::now(),
            hovered: false,
            saving: false,
            _tasks: Vec::new(),
        }
    }

    /// The window is placed and shown: the glass goes behind it and the clock starts.
    pub fn begin(&mut self, cx: &mut Context<Self>) {
        self.started = Instant::now();
        if self._watch.is_none() {
            self.popup = PopupGlass::start(self.hwnd, &crate::look::current(cx));
            self._watch = Some(bar::watch(cx, |t: &mut NoticeView| &mut t.popup));
        }
        let timer = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(200)).await;
                // (the toolkit's hover can stay on when the notice comes up under a pointer that then leaves without a move over it, and
                // the notice then stayed for good: a user on Discord, 2026-12-19; so the pointer's place is asked as well)
                let Ok(over) = this.update(cx, |t, _| {
                    let hovered = t.hovered && crate::snip::place::cursor_over(t.hwnd);
                    plan::notice_expired(t.started.elapsed().as_millis() as u64, hovered, t.saving)
                }) else {
                    break;
                };
                if over {
                    cx.update(super::close_notice);
                    break;
                }
            }
        });
        self._tasks.push(timer);
        cx.notify();
    }

    pub fn release_glass(&mut self) {
        self._watch = None;
        self.popup.release();
    }

    /// `Save`: the file is written on a thread of its own.
    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(file) = self.file.clone() else { return };
        if self.saving {
            return;
        }
        self.saving = true;
        cx.notify();
        let settings = cx.global::<Settings>().clone();
        let stem = text::snip_name().to_string();
        // The write counts as work of the process from here to its end, whatever becomes of this window: a `--snip` process whose notice
        // is closed during the write must not end under it and leave half a file.
        super::work_begin();
        let (tx, rx) = futures::channel::oneshot::channel();
        let spawned = std::thread::Builder::new().name("hypersnip-save".into()).spawn(move || {
            let saved = finish::save_now(&file, &settings, &stem);
            crate::snip::save::open_saved(&settings, Some(&saved));
            let _ = tx.send(saved);
        });
        if spawned.is_err() {
            self.saving = false;
            self.outcome.saved = Some(Err(SaveError::Failed("the save thread could not be started".into())));
            cx.defer(super::work_end);
            return;
        }
        // (detached, not kept in `_tasks`: it must run to its end after the window has gone, to give the work back)
        cx.spawn(async move |this, cx| {
            let result = rx.await.unwrap_or_else(|_| Err(SaveError::Failed("the save thread ended".into())));
            if let Err(e) = &result {
                log::warn!("the file could not be saved: {e}");
            }
            let _ = this.update(cx, |t, cx| {
                t.saving = false;
                t.started = Instant::now();
                t.outcome.saved = Some(result);
                cx.notify();
            });
            cx.update(super::work_end);
        })
        .detach();
    }
}

impl Render for NoticeView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (look, surface) = bar::look_of(cx);
        let c = Colors::of(&look);
        let fill = self.popup.fill(&look, surface);
        let (hover, pressed) = (c.hover, c.pressed);
        let headline = plan::headline(&self.outcome);
        let good = !matches!(headline, Headline::NotCopied | Headline::Failed);
        let offer = plan::offers_save(&self.outcome) && !self.saving;
        let mark = if good { IconName::Check } else { IconName::X };
        let failed = !self.saving && matches!(self.outcome.saved, Some(Err(_)));
        let line: SharedString = subtitle(&self.outcome, self.saving).into();
        let whole = line.clone();
        h_flex()
            .id("snip-notice")
            .font_family(super::ui_font(cx))
            .size_full()
            .bg(fill)
            .px(px(12.))
            .gap(px(10.))
            .items_center()
            .text_color(c.text)
            .on_hover(cx.listener(|this, on: &bool, _, _| this.hovered = *on))
            .child(
                div()
                    .size(px(30.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(if good { c.accent } else { c.field })
                    .child(Icon::new(mark).size(px(16.)).text_color(if good { c.on_accent } else { c.text })),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().text_size(px(13.5)).font_weight(FontWeight::SEMIBOLD).child(headline_text(headline)))
                    .child(
                        div()
                            .id("snip-notice-line")
                            .truncate()
                            .text_size(px(12.))
                            .text_color(if failed { look.palette.danger } else { c.secondary })
                            .child(line)
                            // (a project's name and its folder are longer than the line)
                            .when(failed, |d| d.tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(whole.clone()).build(w, cx))),
                    ),
            )
            .when(offer, |d| {
                d.child(
                    div()
                        .id("snip-save")
                        .h(px(30.))
                        .px(px(12.))
                        .flex()
                        .items_center()
                        .rounded(px(7.))
                        .bg(c.field)
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .active(move |s| s.bg(pressed))
                        .text_size(px(13.))
                        .child(text::save())
                        .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                )
            })
            .child(
                div()
                    .id("snip-notice-close")
                    .size(px(28.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .active(move |s| s.bg(pressed))
                    .child(Icon::new(IconName::X).size(px(14.)).text_color(c.secondary))
                    .on_click(cx.listener(|_, _, _, cx| cx.defer(super::close_notice))),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use crate::snip::clip::Written;

    // (explicit names: `use super::*` would bring in the toolkit's own `test` attribute through its glob and break `#[test]`)
    use super::{Headline, Outcome, SaveError, headline_text, subtitle};

    fn outcome(saved: Option<Result<PathBuf, SaveError>>) -> Outcome {
        Outcome { size: Some((1280, 720)), copied: Ok(Written::All), saved, has_png: true }
    }

    #[test]
    fn the_second_line_is_the_size_then_the_file_name_and_says_when_a_save_failed_or_is_going_on() {
        assert_eq!(subtitle(&outcome(None), false), "1280 \u{d7} 720");
        let saved = outcome(Some(Ok(PathBuf::from("C:\\x\\Screen snip 2026-11-13 030405.png"))));
        assert_eq!(subtitle(&saved, false), "Screen snip 2026-11-13 030405.png");
        assert_eq!(subtitle(&outcome(Some(Err(SaveError::Failed("disk".into())))), false), "Could not save the file");
        let kiosk = crate::settings::Project { name: "Kiosk".into(), folder: r"E:\kiosk\shots".into() };
        assert_eq!(subtitle(&outcome(Some(Err(SaveError::ProjectMissing(kiosk)))), false), r"Not saved, folder missing: Kiosk (E:\kiosk\shots)");
        assert_eq!(subtitle(&outcome(None), true), "Saving…");
        let none = Outcome { size: None, copied: Err("x".into()), saved: None, has_png: false };
        assert_eq!(subtitle(&none, false), "");
    }

    #[test]
    fn every_headline_has_its_words() {
        assert_eq!(headline_text(Headline::Copied), "Copied to the clipboard");
        assert_eq!(headline_text(Headline::CopiedAndSaved), "Copied to the clipboard and saved");
        assert_eq!(headline_text(Headline::SavedOnly), "Saved");
        assert_eq!(headline_text(Headline::NotCopied), "Not copied to the clipboard");
        assert_eq!(headline_text(Headline::Failed), "The snip could not be taken");
    }
}

//! The snip's toolbar: a small bar at the top centre of the monitor the pointer was on, with the three modes (Region, Window, Screen)
//! and a close button. It is its own window, above the overlays, on HyperGlass when rustyfiles is; until the glass runs (or when it
//! cannot) it paints a plain panel in the palette's card colour, so it is never see-through with nothing behind it.
//!
//! It never takes the foreground (see `mod.rs`): a click on a button is a click, and nothing changes hands.
//!
//! The look follows inalterm's controls: the logo, then the modes as one segmented track whose chosen part is outlined and written in
//! the accent (a tint, not a block of colour), the project button when there are projects, then the drawing-tools switch, the settings button and the close button. The window is
//! as wide as these (`plan::toolbar_width`, from the labels measured in its font), so nothing is left over. Hover and press tint every part, so a press always shows.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use super::State;
use super::bar::{self, Colors, PopupGlass};
use crate::snip::model::Mode;
use crate::text;

/// The buttons, in order: the mode, its icon, its name, what it does.
fn modes() -> [(Mode, IconName, &'static str, &'static str); 3] {
    [
        (Mode::Region, IconName::Crop, text::mode_region(), text::mode_region_tip()),
        (Mode::Window, IconName::AppWindow, text::mode_window(), text::mode_window_tip()),
        (Mode::Screen, IconName::Monitor, text::mode_screen(), text::mode_screen_tip()),
    ]
}

/// The logo's mark the bar starts with (scissors in four screen corners, without its tile: it reads on the glass).
const LOGO: &[u8] = include_bytes!("../../assets/hypersnip-mark.png");

pub struct ToolbarView {
    state: Entity<State>,
    logo: Arc<Image>,
    /// How wide the bar's parts came out in the last frame, logical px (0 before the first one).
    content: Rc<Cell<f32>>,
    /// The window has its place: from then on it is kept as wide as its parts.
    placed: bool,
    /// How many times it was made wider or narrower: a few at most, so a width that cannot be had does not loop.
    refits: u8,
    hwnd: isize,
    popup: PopupGlass,
    _watch: Option<Task<()>>,
    _sub: Subscription,
}

/// The labels' width together, logical px, in the font and weight the bar writes them in.
pub fn labels_width(cx: &App) -> f32 {
    let ts = cx.text_system();
    let id = ts.resolve_font(&Font { weight: FontWeight::MEDIUM, ..font(super::ui_font(cx)) });
    modes().iter().flat_map(|(.., label, _)| label.chars()).map(|ch| ts.advance(id, px(13.), ch).map(|a| f32::from(a.width)).unwrap_or(7.5)).sum()
}

/// Whether the bar has the project button: only when there are projects.
pub fn has_projects(cx: &App) -> bool {
    cx.try_global::<crate::settings::Settings>().is_some_and(|s| !s.projects.is_empty())
}

impl ToolbarView {
    pub fn new(state: Entity<State>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let sub = cx.observe(&state, |_, _, cx| cx.notify());
        let hwnd = super::hwnd_of(window);
        ToolbarView { state, logo: Arc::new(Image::from_bytes(ImageFormat::PNG, LOGO.to_vec())), content: Rc::new(Cell::new(0.0)), placed: false, refits: 0, hwnd, popup: PopupGlass::none(), _watch: None, _sub: sub }
    }

    /// The window has its place and is shown: the glass goes behind it. A window that cannot get glass keeps the plain fill.
    pub fn start_glass(&mut self, cx: &mut Context<Self>) {
        if self.popup.shown() || self._watch.is_some() {
            return;
        }
        self.popup = PopupGlass::start(self.hwnd, &crate::look::current(cx));
        self._watch = Some(bar::watch(cx, |t: &mut ToolbarView| &mut t.popup));
    }

    /// The window has its place: it is made exactly as wide as the parts drawn in it (the width it was opened with is worked out from
    /// the labels before anything is drawn, and the font can differ from that by a few pixels).
    pub fn fit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.placed = true;
        self.refit(window, cx);
    }

    /// Makes the window as wide as its parts when a frame measured them otherwise; until a frame has measured them, the next frame
    /// tries again. It ran once before: whatever that first look found stayed, and the close button stood cut at the edge. Now every
    /// frame that finds the parts wider or narrower than the window puts it right.
    fn refit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.placed || self.refits >= 6 {
            return;
        }
        let w = self.content.get();
        if w <= 0.0 {
            cx.on_next_frame(window, |this, window, cx| this.refit(window, cx));
            return;
        }
        if needs_refit(w, f32::from(window.viewport_size().width)) && crate::snip::place::refit_width(self.hwnd, (w * window.scale_factor()).ceil() as i32) {
            self.refits += 1;
        }
    }

    /// The window is going.
    pub fn release_glass(&mut self) {
        self._watch = None;
        self.popup.release();
    }

    fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| {
            s.model.set_mode(mode);
            s.close_projects();
            cx.notify();
        });
    }
}

/// Whether the window has to be refitted: its parts and its inside differ by a pixel or more. Pure.
fn needs_refit(parts: f32, inside: f32) -> bool {
    parts > 0.0 && (parts - inside).abs() >= 1.0
}

impl Render for ToolbarView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // (after the frame, never inside it: a resize from within a paint would come back into this window)
        if self.placed && needs_refit(self.content.get(), f32::from(window.viewport_size().width)) {
            cx.on_next_frame(window, |this, window, cx| this.refit(window, cx));
        }
        let content = self.content.clone();
        let (look, surface) = bar::look_of(cx);
        let c = Colors::of(&look);
        let fill = self.popup.fill(&look, surface);
        let current = self.state.read(cx).model.mode();
        let (hover, pressed, accent) = (c.hover, c.pressed, c.accent);
        let tint = |a: f32| Hsla { a, ..accent };
        let mut track = h_flex()
            .h(px(38.))
            .p(px(3.))
            .gap(px(2.))
            .items_center()
            .rounded(px(10.))
            .bg(Hsla { a: c.field.a * 0.7, ..c.field })
            .border_1()
            .border_color(c.separator);
        for (i, (mode, icon, label, tip)) in modes().into_iter().enumerate() {
            let on = mode == current;
            track = track.child(
                h_flex()
                    .id(("snip-mode", i))
                    .h_full()
                    .px(px(12.))
                    .gap(px(7.))
                    .items_center()
                    .rounded(px(7.))
                    .border_1()
                    .cursor_pointer()
                    .font_weight(FontWeight::MEDIUM)
                    .when(on, move |d| d.bg(tint(0.16)).border_color(tint(0.85)).text_color(accent).hover(move |s| s.bg(tint(0.22))).active(move |s| s.bg(tint(0.30))))
                    .when(!on, move |d| d.border_color(transparent_black()).text_color(c.secondary).hover(move |s| s.bg(hover).text_color(c.text)).active(move |s| s.bg(pressed)))
                    .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip).build(w, cx))
                    .child(Icon::new(icon).size(px(16.)))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_mode(mode, cx))),
            );
        }
        let tools = !cx.try_global::<crate::settings::Settings>().is_some_and(|s| s.instant);
        let gif = self.state.read(cx).gif;
        let seconds = cx.try_global::<crate::settings::Settings>().map_or(5, |s| s.gif_seconds);
        let button = |id: &'static str| {
            h_flex()
                .id(id)
                .size(px(36.))
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .border_1()
                .cursor_pointer()
        };
        // the project whose folder saved files go to: a click opens the list under the bar
        let project = has_projects(cx).then(|| {
            let active = cx.try_global::<crate::settings::Settings>().and_then(|s| s.project());
            let open = self.state.read(cx).projects.is_some();
            let tip: SharedString = text::project_tip(active).into();
            let name: SharedString = active.map_or_else(|| text::no_project().into(), |p| p.name.clone().into());
            h_flex()
                .id("snip-project")
                .w(px(super::plan::PROJECT_BUTTON_W))
                .h(px(36.))
                .flex_shrink_0()
                .items_center()
                .gap(px(7.))
                .px(px(9.))
                .rounded(px(8.))
                .border_1()
                .cursor_pointer()
                .font_weight(FontWeight::MEDIUM)
                .when(open, move |d| d.bg(tint(0.16)).border_color(tint(0.85)).text_color(accent).hover(move |s| s.bg(tint(0.22))).active(move |s| s.bg(tint(0.30))))
                .when(!open, |d| d.border_color(c.separator).text_color(if active.is_some() { c.text } else { c.secondary }).hover(move |s| s.bg(hover).text_color(c.text)).active(move |s| s.bg(pressed)))
                .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx))
                .child(Icon::new(IconName::Folder).size(px(16.)).flex_shrink_0())
                .child(div().flex_1().min_w_0().truncate().child(name))
                .child(Icon::new(IconName::ChevronDown).size(px(12.)).flex_shrink_0())
                .on_click(cx.listener(|this, _, _, cx| super::projects::toggle(&this.state, cx)))
        });
        let parts = h_flex()
            .relative()
            .h_full()
            .flex_shrink_0()
            .pl(px(10.))
            .pr(px(7.))
            .gap(px(6.))
            .items_center()
            .text_color(c.text)
            .text_size(px(13.))
            .child(img(self.logo.clone()).size(px(24.)).flex_shrink_0())
            .child(track)
            .child(div().w(px(1.)).h(px(22.)).mx(px(4.)).flex_shrink_0().bg(c.separator))
            .when_some(project, |d, project| d.child(project).child(div().w(px(1.)).h(px(22.)).mx(px(4.)).flex_shrink_0().bg(c.separator)))
            .child(
                // the GIF switch: the region chosen next is recorded for the length beside it
                button("snip-gif")
                    .when(gif, move |d| d.bg(tint(0.16)).border_color(tint(0.85)).text_color(accent).hover(move |s| s.bg(tint(0.22))).active(move |s| s.bg(tint(0.30))))
                    .when(!gif, move |d| d.border_color(transparent_black()).text_color(c.secondary).hover(move |s| s.bg(hover).text_color(c.text)).active(move |s| s.bg(pressed)))
                    .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(if gif { text::gif_on() } else { text::gif_off() }).build(w, cx))
                    .child(Icon::new(IconName::ImagePlay).size(px(16.)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.state.update(cx, |s, cx| {
                            s.gif = !s.gif;
                            s.close_projects();
                            cx.notify();
                        });
                    })),
            )
            .child(
                // the recording's length: a click goes to the next one (and turns the switch on: a length is chosen to record)
                h_flex()
                    .id("snip-gif-length")
                    .w(px(52.))
                    .h(px(36.))
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.))
                    .border_1()
                    .cursor_pointer()
                    .font_weight(FontWeight::MEDIUM)
                    .border_color(if gif { tint(0.5) } else { c.separator })
                    .text_color(if gif { c.text } else { c.secondary })
                    .hover(move |s| s.bg(hover).text_color(c.text))
                    .active(move |s| s.bg(pressed))
                    .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(text::gif_length_tip()).build(w, cx))
                    .child(text::seconds_short(seconds))
                    .on_click(cx.listener(|this, _, _, cx| {
                        crate::settings::update(cx, |s| s.gif_seconds = crate::snip::gif::next_length(s.gif_seconds));
                        this.state.update(cx, |s, cx| {
                            s.gif = true;
                            s.close_projects();
                            cx.notify();
                        });
                    })),
            )
            .child(
                // the drawing tools after a region, on or off (the setting "Copy as soon as a region is drawn", turned around)
                button("snip-tools")
                    .when(tools, move |d| d.bg(tint(0.16)).border_color(tint(0.85)).text_color(accent).hover(move |s| s.bg(tint(0.22))).active(move |s| s.bg(tint(0.30))))
                    .when(!tools, move |d| d.border_color(transparent_black()).text_color(c.secondary).hover(move |s| s.bg(hover).text_color(c.text)).active(move |s| s.bg(pressed)))
                    .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(if tools { text::tools_on() } else { text::tools_off() }).build(w, cx))
                    .child(Icon::new(if tools { IconName::PenTool } else { IconName::PenOff }).size(px(16.)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        crate::settings::update(cx, |s| s.instant = !s.instant);
                        this.state.update(cx, |s, cx| {
                            s.close_projects();
                            cx.notify();
                        });
                    })),
            )
            .child(
                button("snip-settings")
                    .border_color(transparent_black())
                    .text_color(c.secondary)
                    .hover(move |s| s.bg(hover).text_color(c.text))
                    .active(move |s| s.bg(pressed))
                    .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(text::open_settings()).build(w, cx))
                    .child(Icon::new(IconName::Settings).size(px(16.)))
                    .on_click(cx.listener(|_, _, _, cx| cx.defer(super::open_settings))),
            )
            .child(
                button("snip-close")
                    .border_color(transparent_black())
                    .text_color(c.secondary)
                    .hover(move |s| s.bg(hover).text_color(c.text))
                    .active(move |s| s.bg(pressed))
                    .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(text::close()).build(w, cx))
                    .child(Icon::new(IconName::X).size(px(16.)))
                    .on_click(cx.listener(|_, _, _, cx| cx.defer(super::cancel))),
            )
            // (the parts' own width, for `fit`)
            .child(canvas(move |b, _, _| content.set(f32::from(b.size.width)), |_, _, _, _| {}).absolute().size_full());
        h_flex().id("snip-toolbar").size_full().font_family(super::ui_font(cx)).bg(fill).text_color(c.text).text_size(px(13.)).child(parts)
    }
}

#[cfg(test)]
mod tests {
    // (explicit names: a glob would bring in the toolkit's `test` attribute)
    use super::{Mode, modes, needs_refit};

    #[test]
    fn the_bar_is_refitted_only_when_its_parts_and_its_inside_differ_by_a_pixel() {
        assert!(needs_refit(596.0, 590.0), "the close button was cut by 6 px");
        assert!(needs_refit(580.0, 590.0));
        assert!(!needs_refit(590.4, 590.0), "rounding is no reason");
        assert!(!needs_refit(0.0, 590.0), "nothing measured yet");
    }

    #[test]
    fn the_buttons_are_the_three_modes_and_the_region_one_is_the_default() {
        let m = modes();
        assert_eq!(m.map(|(mode, ..)| mode), [Mode::Region, Mode::Window, Mode::Screen]);
        assert_eq!(Mode::default(), Mode::Region);
        assert_eq!(m.map(|(.., label, _)| label), ["Region", "Window", "Screen"]);
    }
}

//! The annotation bar: the window that stands beside the snip once a region is chosen. Two rows: the tools (and, with the censor, its
//! three kinds), then the colours, the three sizes, undo and redo, and the actions (Copy, Save, Pin, Close). Like the other small
//! windows it is on HyperGlass when rustyfiles is, a plain card until then, and it never takes the foreground (see `mod.rs`): a click on
//! a button is a click and nothing changes hands, and the keys are read by the keyboard hook (see `annot/mod.rs`).

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::State;
use super::annotate::hsla_of;
use super::bar::{self, Colors, PopupGlass};
use crate::annot::model::{CensorMode, Color, NumberStyle, STANDARD, Tool, format_step};
use crate::text;

/// What a button of the bar does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BarAction {
    Tool(Tool),
    Colour(Color),
    Size(usize),
    Censor(CensorMode),
    NumberStep(i32),
    NumberReset,
    NumberStyle(NumberStyle),
    ToggleConnectSteps,
    Undo,
    Redo,
    Copy,
    Save,
    SaveAs,
    Pin,
    Ocr,
    Close,
}

fn tool_icon(t: Tool) -> IconName {
    match t {
        Tool::Select => IconName::MousePointer2,
        Tool::Arrow => IconName::ArrowUpRight,
        Tool::Line => IconName::Minus,
        Tool::Rect => IconName::Square,
        Tool::Ellipse => IconName::Circle,
        Tool::Text => IconName::Type,
        Tool::Pencil => IconName::Pencil,
        Tool::Marker => IconName::Highlighter,
        Tool::Number => IconName::Hash,
        Tool::Censor => IconName::EyeOff,
        Tool::Spotlight => IconName::Lightbulb,
        Tool::Crop => IconName::Crop,
        Tool::Picker => IconName::Pipette,
    }
}

fn censor_icon(m: CensorMode) -> IconName {
    match m {
        CensorMode::Pixelate => IconName::Grid3x3,
        CensorMode::Blur => IconName::Droplet,
        CensorMode::Solid => IconName::PaintBucket,
    }
}

pub struct AnnotBarView {
    state: Entity<State>,
    hwnd: isize,
    popup: PopupGlass,
    _watch: Option<Task<()>>,
    _sub: Subscription,
}

impl AnnotBarView {
    pub fn new(state: Entity<State>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let sub = cx.observe(&state, |_, _, cx| cx.notify());
        let hwnd = super::hwnd_of(window);
        AnnotBarView { state, hwnd, popup: PopupGlass::none(), _watch: None, _sub: sub }
    }

    /// The window has its place and is shown: the glass goes behind it.
    pub fn start_glass(&mut self, cx: &mut Context<Self>) {
        if self.popup.shown() || self._watch.is_some() {
            return;
        }
        self.popup = PopupGlass::start(self.hwnd, &crate::look::current(cx));
        self._watch = Some(bar::watch(cx, |t: &mut AnnotBarView| &mut t.popup));
    }

    /// The window is going.
    pub fn release_glass(&mut self) {
        self._watch = None;
        self.popup.release();
    }
}

/// A button of 32 x 32 with an icon.
#[allow(clippy::too_many_arguments)]
fn icon_button(id: impl Into<ElementId>, icon: IconName, tip: SharedString, on: bool, enabled: bool, c: &Colors, action: BarAction, cx: &mut Context<AnnotBarView>) -> impl IntoElement {
    let (accent, on_accent, hover, pressed) = (c.accent, c.on_accent, c.hover, c.pressed);
    h_flex()
        .id(id)
        .size(px(32.))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(px(7.))
        .when(enabled, |d| d.cursor_pointer())
        .when(!enabled, |d| d.opacity(0.35))
        .when(on, move |d| d.bg(accent).text_color(on_accent))
        .when(!on && enabled, move |d| d.hover(move |s| s.bg(hover)).active(move |s| s.bg(pressed)))
        .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx))
        .child(Icon::new(icon).size(px(16.)))
        .when(enabled, |d| d.on_click(cx.listener(move |_, _, _, cx| cx.defer(move |cx| super::annot_do(action, cx)))))
}

/// A round colour swatch.
fn swatch(id: impl Into<ElementId>, color: Hsla, rgb: Color, active: bool, tip: SharedString, c: &Colors, cx: &mut Context<AnnotBarView>) -> impl IntoElement {
    let (accent, line) = (c.accent, c.separator);
    div()
        .id(id)
        .size(px(24.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .cursor_pointer()
        .border_2()
        .border_color(if active { accent } else { hsla(0., 0., 0., 0.) })
        .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx))
        .child(div().size(px(16.)).rounded_full().bg(color).border_1().border_color(line))
        .on_click(cx.listener(move |_, _, _, cx| cx.defer(move |cx| super::annot_do(BarAction::Colour(rgb), cx))))
}

fn sep(c: &Colors) -> impl IntoElement {
    div().w(px(1.)).h(px(22.)).mx(px(4.)).flex_shrink_0().bg(c.separator)
}

impl Render for AnnotBarView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (look, surface) = bar::look_of(cx);
        let c = Colors::of(&look);
        let fill = self.popup.fill(&look, surface);
        let (tool, color, custom, size, censor_mode, number_next, number_style, connect_steps, can_undo, can_redo) = {
            let st = self.state.read(cx);
            match st.annot.as_ref() {
                Some(a) => (
                    a.doc.tool,
                    a.doc.color,
                    a.doc.custom,
                    a.doc.size,
                    a.doc.censor,
                    a.doc.next_number(),
                    a.doc.number_style,
                    a.doc.connect_steps,
                    a.doc.can_undo(),
                    a.doc.can_redo(),
                ),
                None => (Tool::Select, STANDARD[0], None, 1, CensorMode::Pixelate, 1, NumberStyle::Digits, false, false, false),
            }
        };
        let accent_rgb = {
            let r: Rgba = c.accent.into();
            Color((r.r * 255.0).round() as u8, (r.g * 255.0).round() as u8, (r.b * 255.0).round() as u8)
        };

        let mut tools = h_flex().gap(px(2.)).items_center();
        for (i, t) in Tool::ALL.into_iter().enumerate() {
            tools = tools.child(icon_button(("annot-tool", i), tool_icon(t), text::tool_tip(t).into(), t == tool, true, &c, BarAction::Tool(t), cx));
        }
        if tool == Tool::Censor {
            tools = tools.child(sep(&c));
            for (i, m) in [CensorMode::Pixelate, CensorMode::Blur, CensorMode::Solid].into_iter().enumerate() {
                tools = tools.child(icon_button(("annot-censor", i), censor_icon(m), text::censor_name(m).into(), m == censor_mode, true, &c, BarAction::Censor(m), cx));
            }
        }
        if tool == Tool::Number {
            let can_dec = number_next > 1;
            let (hover, pressed) = (c.hover, c.pressed);
            let next_style = match number_style {
                NumberStyle::Digits => NumberStyle::Letters,
                NumberStyle::Letters => NumberStyle::Digits,
            };
            let style_label = match number_style {
                NumberStyle::Digits => "123",
                NumberStyle::Letters => "ABC",
            };
            let step_label = format_step(number_next, number_style);
            tools = tools
                .child(sep(&c))
                .child(icon_button("annot-num-prev", IconName::Minus, text::number_prev().into(), false, can_dec, &c, BarAction::NumberStep(-1), cx))
                .child(
                    h_flex()
                        .id("annot-num-reset")
                        .min_w(px(28.))
                        .h(px(32.))
                        .px(px(6.))
                        .flex_shrink_0()
                        .items_center()
                        .justify_center()
                        .rounded(px(7.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .when(can_dec, |d| d.cursor_pointer().hover(move |s| s.bg(hover)).active(move |s| s.bg(pressed)))
                        .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(text::number_reset()).build(w, cx))
                        .child(step_label)
                        .when(can_dec, |d| d.on_click(cx.listener(|_, _, _, cx| cx.defer(|cx| super::annot_do(BarAction::NumberReset, cx))))),
                )
                .child(icon_button("annot-num-next", IconName::Plus, text::number_next().into(), false, true, &c, BarAction::NumberStep(1), cx))
                .child(
                    h_flex()
                        .id("annot-num-style")
                        .h(px(32.))
                        .px(px(8.))
                        .flex_shrink_0()
                        .items_center()
                        .justify_center()
                        .rounded(px(7.))
                        .cursor_pointer()
                        .font_weight(FontWeight::SEMIBOLD)
                        .hover(move |s| s.bg(hover))
                        .active(move |s| s.bg(pressed))
                        .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(text::number_style()).build(w, cx))
                        .child(style_label)
                        .on_click(cx.listener(move |_, _, _, cx| cx.defer(move |cx| super::annot_do(BarAction::NumberStyle(next_style), cx)))),
                )
                .child(icon_button("annot-connect-steps", IconName::ArrowUpRight, text::number_connect_tip().into(), connect_steps, true, &c, BarAction::ToggleConnectSteps, cx));
        }

        let mut colours = h_flex().gap(px(1.)).items_center();
        colours = colours.child(swatch("annot-accent", c.accent, accent_rgb, color == accent_rgb, text::accent_colour().into(), &c, cx));
        for (i, s) in STANDARD.into_iter().enumerate() {
            colours = colours.child(swatch(("annot-colour", i), hsla_of(s, 1.0), s, color == s, "".into(), &c, cx));
        }
        if let Some(cu) = custom {
            colours = colours.child(swatch("annot-custom", hsla_of(cu, 1.0), cu, color == cu, text::picked_colour().into(), &c, cx));
        }

        let mut sizes = h_flex().gap(px(2.)).items_center();
        for ix in 0..3usize {
            let on = ix == size;
            let (accent, on_accent, hover) = (c.accent, c.on_accent, c.hover);
            let dot = 4.0 + 3.0 * ix as f32;
            sizes = sizes.child(
                h_flex()
                    .id(("annot-size", ix))
                    .size(px(32.))
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .rounded(px(7.))
                    .cursor_pointer()
                    .when(on, move |d| d.bg(accent))
                    .when(!on, move |d| d.hover(move |s| s.bg(hover)))
                    .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(text::size_name(ix)).build(w, cx))
                    .child(div().size(px(dot)).rounded_full().bg(if on { on_accent } else { c.text }))
                    .on_click(cx.listener(move |_, _, _, cx| cx.defer(move |cx| super::annot_do(BarAction::Size(ix), cx)))),
            );
        }

        let actions = h_flex()
            .gap(px(2.))
            .items_center()
            .child(icon_button("annot-undo", IconName::Undo2, text::undo().into(), false, can_undo, &c, BarAction::Undo, cx))
            .child(icon_button("annot-redo", IconName::Redo2, text::redo().into(), false, can_redo, &c, BarAction::Redo, cx))
            .child(sep(&c))
            .child(icon_button("annot-copy", IconName::Copy, text::copy().into(), false, true, &c, BarAction::Copy, cx))
            .child(icon_button("annot-save", IconName::Save, text::save_tip().into(), false, true, &c, BarAction::Save, cx))
            .child(icon_button("annot-save-as", IconName::FolderOpen, text::save_as_tip().into(), false, true, &c, BarAction::SaveAs, cx))
            .child(icon_button("annot-pin", IconName::Pin, text::pin().into(), false, true, &c, BarAction::Pin, cx))
            .child(icon_button("annot-ocr", IconName::FileText, text::ocr_tip().into(), false, true, &c, BarAction::Ocr, cx))
            .child(icon_button("annot-close", IconName::X, text::close_tip().into(), false, true, &c, BarAction::Close, cx));

        div()
            .id("annot-bar")
            .size_full()
            .flex()
            .flex_col()
            .justify_center()
            .gap(px(4.))
            .px(px(8.))
            .font_family(super::ui_font(cx))
            .bg(fill)
            .text_color(c.text)
            .text_size(px(13.))
            .child(tools)
            .child(h_flex().gap(px(6.)).items_center().child(colours).child(sep(&c)).child(sizes).child(sep(&c)).child(actions))
    }
}

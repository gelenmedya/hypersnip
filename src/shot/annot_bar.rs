//! The annotation bar: the window that stands beside the snip once a region is chosen. Two rows: the tools (and, with the censor, its
//! three kinds), then the colours, the three sizes, undo and redo, and the actions (Copy, Save, Pin, Close). Like the other small
//! windows it is on HyperGlass when rustyfiles is, a plain card until then, and it never takes the foreground (see `mod.rs`): a click on
//! a button is a click and nothing changes hands, and the keys are read by the keyboard hook (see `annot/mod.rs`).

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::State;
use super::annotate::{Options, box_choice_picture, hsla_of, look_picture, shape_icon};
use super::bar::{self, Colors, PopupGlass};
use crate::annot::boxed::{BoxChoice, BoxLook};
use crate::annot::line::{Choice, Look, LabelChoice};
use crate::annot::model::{CensorMode, Color, Layer, PieceChoice, STANDARD, Tool};
use crate::annot::shapes::Entry;
use crate::settings::Settings;
use crate::text;

/// What a button of the bar does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BarAction {
    Tool(Tool),
    Colour(Color),
    Size(usize),
    Censor(CensorMode),
    ToggleConnectSteps,
    ToggleBackground,
    /// A button of the style strip (drawn by the overlay, beside the text).
    Style(crate::annot::markup::Button),
    /// Opens or closes the line options (drawn by the overlay, beside the bar).
    LineOptions,
    Line(Choice),
    /// A choice of the strip at a line's text (drawn by the overlay).
    Label(LabelChoice),
    /// Opens or closes the strip's card of font and size.
    LabelCard,
    /// The Shapes tool's button: picks the tool, and opens or closes the picker.
    Picker,
    /// A shape was chosen in the picker.
    Shape(&'static Entry),
    /// The same for the rectangle options.
    BoxOptions,
    Box(BoxChoice),
    Layer(Layer),
    Cut,
    CopyPiece,
    Paste,
    /// A button of the strip at a piece (drawn by the overlay).
    Piece(PieceChoice),
    /// Crop mode for the selected piece, on or off (a button of the same strip).
    CropPiece,
    /// Opens or closes the buffer's panel (drawn by the overlay, beside the bar), and what is done in it.
    Buffer,
    SaveToBuffer,
    BufferInsert(u64),
    BufferRemove(u64),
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
        Tool::Area => IconName::SquareDashed,
        Tool::Arrow => IconName::ArrowUpRight,
        Tool::Line => IconName::Minus,
        Tool::Rect => IconName::Square,
        Tool::Ellipse => IconName::Circle,
        // (not used: its button shows the armed shape instead)
        Tool::Shape => IconName::Triangle,
        Tool::Text => IconName::Type,
        Tool::Pencil => IconName::Pencil,
        Tool::Marker => IconName::Highlighter,
        Tool::Number => IconName::Hash,
        Tool::Censor => IconName::EyeOff,
        Tool::Eraser => IconName::Eraser,
        Tool::Fill => IconName::PaintRoller,
        Tool::Lens => IconName::ZoomIn,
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

/// The Shapes tool's button: the shape the next drag will draw.
fn shape_tool_button(entry: &'static Entry, on: bool, c: &Colors, cx: &mut Context<AnnotBarView>) -> impl IntoElement {
    let (accent, on_accent, hover, pressed) = (c.accent, c.on_accent, c.hover, c.pressed);
    let tip: SharedString = format!("{}: {} ({})", text::tool_name(Tool::Shape), text::shape_name(entry.id), Tool::Shape.letter()).into();
    h_flex()
        .id("annot-shape-tool")
        .size(px(32.))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(px(7.))
        .cursor_pointer()
        .when(on, move |d| d.bg(accent))
        .when(!on, move |d| d.hover(move |s| s.bg(hover)).active(move |s| s.bg(pressed)))
        .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx))
        .child(shape_icon(entry, 22, if on { on_accent } else { c.text }))
        .on_click(cx.listener(|_, _, _, cx| cx.defer(|cx| super::annot_do(BarAction::Picker, cx))))
}

/// The button of the line options: the line as it is chosen now.
fn line_button(look: Look, open: bool, c: &Colors, cx: &mut Context<AnnotBarView>) -> impl IntoElement {
    let (accent, hover, pressed) = (c.accent, c.hover, c.pressed);
    h_flex()
        .id("annot-line-options")
        .w(px(58.))
        .h(px(32.))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .gap(px(2.))
        .rounded(px(7.))
        .border_1()
        .border_color(if open { accent } else { hsla(0., 0., 0., 0.) })
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .active(move |s| s.bg(pressed))
        .tooltip(|w, cx| gpui_kit::component::tooltip::Tooltip::new(text::line_options()).build(w, cx))
        .child(look_picture(look, c.text))
        .child(Icon::new(IconName::ChevronDown).size(px(12.)))
        .on_click(cx.listener(|_, _, _, cx| cx.defer(|cx| super::annot_do(BarAction::LineOptions, cx))))
}

/// The button of the rectangle options: a rectangle as it is chosen now.
fn box_button(look: BoxLook, color: Color, open: bool, tip: &'static str, c: &Colors, cx: &mut Context<AnnotBarView>) -> impl IntoElement {
    let (accent, hover, pressed) = (c.accent, c.hover, c.pressed);
    h_flex()
        .id("annot-box-options")
        .w(px(58.))
        .h(px(32.))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .gap(px(2.))
        .rounded(px(7.))
        .border_1()
        .border_color(if open { accent } else { hsla(0., 0., 0., 0.) })
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .active(move |s| s.bg(pressed))
        .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip).build(w, cx))
        .child(box_choice_picture(BoxLook { opacity: 100, ..look }, color))
        .child(Icon::new(IconName::ChevronDown).size(px(12.)))
        .on_click(cx.listener(|_, _, _, cx| cx.defer(|cx| super::annot_do(BarAction::BoxOptions, cx))))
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
        let background = self.state.read(cx).annot.as_ref().and_then(|a| a.doc.background_shown());
        let line = self.state.read(cx).annot.as_ref().and_then(|a| Some((a.doc.line_look()?, a.panel == Some(Options::Line))));
        let boxes = self.state.read(cx).annot.as_ref().and_then(|a| {
            let color = a.doc.selected.and_then(|id| a.doc.item(id)).map_or(a.doc.color, |i| i.color);
            Some((a.doc.box_look()?, color, a.panel == Some(Options::Box), a.doc.corners_offered()))
        });
        let buffering = self.state.read(cx).annot.as_ref().is_some_and(|a| a.panel == Some(Options::Buffer));
        let (tool, color, custom, size, censor_mode, connect_steps, can_undo, can_redo, can_take, can_paste) = {
            let st = self.state.read(cx);
            match st.annot.as_ref() {
                Some(a) => {
                    let d = &a.doc;
                    (d.tool, d.color, d.custom, d.size, d.censor, d.connect_steps, d.can_undo(), d.can_redo(), d.area.is_some() || d.selected_piece().is_some(), d.clip.is_some())
                }
                None => (Tool::Select, STANDARD[0], None, 1, CensorMode::Pixelate, false, false, false, false, false),
            }
        };
        let accent_rgb = {
            let r: Rgba = c.accent.into();
            Color((r.r * 255.0).round() as u8, (r.g * 255.0).round() as u8, (r.b * 255.0).round() as u8)
        };

        let mut tools = h_flex().gap(px(2.)).items_center();
        let shape = self.state.read(cx).annot.as_ref().map_or_else(crate::annot::shapes::first_entry, |a| a.doc.shape);
        for (i, t) in Tool::ALL.into_iter().enumerate() {
            tools = if t == Tool::Shape {
                tools.child(shape_tool_button(shape, t == tool, &c, cx))
            } else {
                tools.child(icon_button(("annot-tool", i), tool_icon(t), text::tool_tip(t).into(), t == tool, true, &c, BarAction::Tool(t), cx))
            };
        }
        if tool == Tool::Censor {
            tools = tools.child(sep(&c));
            for (i, m) in [CensorMode::Pixelate, CensorMode::Blur, CensorMode::Solid].into_iter().enumerate() {
                tools = tools.child(icon_button(("annot-censor", i), censor_icon(m), text::censor_name(m).into(), m == censor_mode, true, &c, BarAction::Censor(m), cx));
            }
        }
        if tool == Tool::Number {
            tools = tools.child(sep(&c)).child(icon_button("annot-connect-steps", IconName::ArrowUpRight, text::number_connect_tip().into(), connect_steps, true, &c, BarAction::ToggleConnectSteps, cx));
        }

        if let Some((look, open)) = line {
            tools = tools.child(sep(&c)).child(line_button(look, open, &c, cx));
        }

        if let Some((look, color, open, rectangle)) = boxes {
            let tip = if rectangle { text::box_options() } else { text::shape_options() };
            tools = tools.child(sep(&c)).child(box_button(look, color, open, tip, &c, cx));
        }

        if let Some(on) = background {
            tools = tools.child(sep(&c)).child(icon_button("annot-background", IconName::RectangleHorizontal, text::background_tip().into(), on, true, &c, BarAction::ToggleBackground, cx));
        }

        if tool == Tool::Area {
            tools = tools
                .child(sep(&c))
                .child(icon_button("annot-cut", IconName::Scissors, text::cut_tip().into(), false, can_take, &c, BarAction::Cut, cx))
                .child(icon_button("annot-copy-piece", IconName::ClipboardCopy, text::copy_piece_tip().into(), false, can_take, &c, BarAction::CopyPiece, cx))
                .child(icon_button("annot-paste", IconName::ClipboardPaste, text::paste_tip().into(), false, can_paste, &c, BarAction::Paste, cx));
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

        let save_tip = text::save_tip(cx.try_global::<Settings>().and_then(|s| s.project()));
        let actions = h_flex()
            .gap(px(2.))
            .items_center()
            .child(icon_button("annot-undo", IconName::Undo2, text::undo().into(), false, can_undo, &c, BarAction::Undo, cx))
            .child(icon_button("annot-redo", IconName::Redo2, text::redo().into(), false, can_redo, &c, BarAction::Redo, cx))
            .child(sep(&c))
            .child(icon_button("annot-keep", IconName::ImageDown, text::save_to_buffer_tip().into(), false, true, &c, BarAction::SaveToBuffer, cx))
            .child(icon_button("annot-buffer", IconName::Images, text::buffer_tip().into(), buffering, true, &c, BarAction::Buffer, cx))
            .child(sep(&c))
            .child(icon_button("annot-copy", IconName::Copy, text::copy().into(), false, true, &c, BarAction::Copy, cx))
            .child(icon_button("annot-save", IconName::Save, save_tip.into(), false, true, &c, BarAction::Save, cx))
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

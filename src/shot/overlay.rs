//! The overlay window of one monitor: the frozen picture of that monitor, dimmed, with the clear rectangle of the drag (or of the
//! window or the monitor under the pointer) cut out of the dim, an outline in the system accent and its size in pixels beside it.
//!
//! The view only feeds events into the shared model and draws what the model says; every decision is `crate::snip::model`'s. The
//! picture is drawn once, full size, and the dim is laid over it as strips around the clear rectangle (`plan::dim_strips`), so nothing
//! is drawn twice and nothing is clipped with tricks.

use std::sync::Arc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::annotate::{Annot, Options};
use super::finish::Source;
use crate::annot::boxed::{BoxChoice, BoxLook, CORNERS, OPACITY_MIN, OPACITY_STEP, Pattern, TextSize};
use crate::annot::line::Dash;
use crate::annot::text_layout::{Align, TextFont};
use crate::annot::model::{Color, Kind, Layer, STANDARD, Tool, step_label_pill};
use crate::annot::shapes::{ENTRIES, Entry, Heading};
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use crate::snip::geom::Monitor;
use crate::rect::Rect;
use crate::snip::geom::{self, Pt};
use crate::snip::model::{self, Outcome};

use super::annot_bar::BarAction;
use super::{Ptr, State, annotate, loupe, plan, projects};

/// How dark the dim is: black at this opacity over the frozen picture.
const DIM: f32 = 0.5;

pub struct OverlayView {
    ix: usize,
    state: Entity<State>,
    image: Arc<RenderImage>,
    /// The last pointer position handed to the model (device px): a move of less than a pixel is not news.
    last: Option<Pt>,
    /// Where the pointer is over this overlay (window px), for the drawn cross; `None` while it is over another monitor.
    pointer: Option<Point<Pixels>>,
    /// Where the options of the annotation bar or the list of projects are on this overlay (window px), while they are open here.
    panel: Option<Bounds<Pixels>>,
    _sub: Subscription,
}

impl OverlayView {
    pub fn new(ix: usize, state: Entity<State>, image: Arc<RenderImage>, cx: &mut Context<Self>) -> Self {
        // every overlay redraws when the model changes (a drag that began on another monitor shows here too)
        let sub = cx.observe(&state, |_, _, cx| cx.notify());
        OverlayView { ix, state, image, last: None, pointer: None, panel: None, _sub: sub }
    }

    /// The window is going: its picture leaves the toolkit's atlas now (a screen is tens of megabytes).
    pub fn release_picture(&mut self, window: &mut Window) {
        let _ = window.drop_image(self.image.clone());
    }

    fn to_screen(&self, pos: Point<Pixels>, cx: &App) -> Pt {
        let m = self.state.read(cx).model.monitors()[self.ix];
        geom::to_screen(&m, (f32::from(pos.x), f32::from(pos.y)))
    }

    /// Whether a region is chosen and the snip is being annotated: the pointer then goes to the annotation session.
    fn annotating(&self, cx: &App) -> bool {
        self.state.read(cx).annot.is_some()
    }

    /// A pointer position of this window as a point of the virtual screen, keeping the fraction (a stroke is not snapped to pixels).
    fn to_screen_f(&self, pos: Point<Pixels>, cx: &App) -> (f32, f32) {
        let m = self.state.read(cx).model.monitors()[self.ix];
        let s = if m.scale.is_finite() && m.scale > 0.0 { m.scale } else { 1.0 };
        (m.rect.left as f32 + f32::from(pos.x) * s, m.rect.top as f32 + f32::from(pos.y) * s)
    }

    fn moved(&mut self, pos: Point<Pixels>, held: bool, shift: bool, cx: &mut Context<Self>) {
        // Over the line options Windows shows its own pointer, and a move is nothing to the picture: a repaint of the whole screen for
        // each one made the buttons answer late. (A drag that began on the picture goes on over them.)
        if !held && self.panel.is_some_and(|place| place.contains(&pos)) {
            if self.pointer.take().is_some() {
                cx.notify();
            }
            return;
        }
        if self.pointer != Some(pos) {
            self.pointer = Some(pos);
            cx.notify();
        }
        if self.annotating(cx) {
            let p = self.to_screen_f(pos, cx);
            super::annot_pointer(Ptr::Move, p, shift, 1, cx);
            return;
        }
        let p = self.to_screen(pos, cx);
        if self.last == Some(p) {
            return;
        }
        self.last = Some(p);
        self.state.update(cx, |s, cx| {
            s.model.pointer_moved(p);
            cx.notify();
        });
    }

    /// The wheel zooms the snip, around the pointer (with Ctrl or without: nothing else here uses the wheel).
    fn wheel(&mut self, ev: &ScrollEvent, cx: &mut Context<Self>) {
        // One notch comes as many small events (the toolkit's smooth scrolling), so the distance counts, not the events: the lines
        // Windows scrolls a notch, at 20 px each.
        let y = f32::from(ev.delta.pixel_delta(px(20.0)).y);
        if y != 0.0 && self.annotating(cx) {
            let at = self.to_screen_f(ev.position, cx);
            super::annot_zoom((y / (wheel_lines() * 20.0)).clamp(-2.0, 2.0), Some(at), cx);
        }
    }

    fn pan(&mut self, kind: Ptr, pos: Point<Pixels>, cx: &mut Context<Self>) {
        if self.annotating(cx) {
            let at = self.to_screen_f(pos, cx);
            super::annot_pan(kind, at, cx);
        }
    }

    fn pressed(&mut self, pos: Point<Pixels>, shift: bool, clicks: usize, cx: &mut Context<Self>) {
        let closed = self.state.update(cx, |s, cx| {
            cx.notify();
            s.press_beside_projects()
        });
        if closed {
            return;
        }
        if self.annotating(cx) {
            let p = self.to_screen_f(pos, cx);
            super::annot_pointer(Ptr::Down, p, shift, clicks, cx);
            return;
        }
        let p = self.to_screen(pos, cx);
        self.last = Some(p);
        self.state.update(cx, |s, cx| {
            s.model.press(p);
            cx.notify();
        });
    }

    fn released(&mut self, pos: Point<Pixels>, shift: bool, cx: &mut Context<Self>) {
        if self.state.update(cx, |s, _| std::mem::take(&mut s.used_up)) {
            return;
        }
        if self.annotating(cx) {
            let p = self.to_screen_f(pos, cx);
            super::annot_pointer(Ptr::Up, p, shift, 1, cx);
            return;
        }
        let p = self.to_screen(pos, cx);
        self.last = Some(p);
        let outcome = self.state.update(cx, |s, cx| {
            let o = s.model.release(p);
            cx.notify();
            o
        });
        // (windows are closed from outside the handler of one of their own events)
        match outcome {
            Outcome::Take(region) => cx.defer(move |cx| super::select(region, cx)),
            Outcome::Cancel => cx.defer(super::cancel),
            Outcome::Pending => {}
        }
    }

    fn cancelled(&mut self, cx: &mut Context<Self>) {
        if self.annotating(cx) {
            // (a right click is Escape: it ends the typing, then the selection, and only then the snip)
            cx.defer(|cx| super::annot_command(crate::annot::input::Command::Escape, cx));
            return;
        }
        let closed = self.state.update(cx, |s, cx| {
            cx.notify();
            s.close_projects()
        });
        if closed {
            return;
        }
        self.state.update(cx, |s, _| {
            s.model.cancel();
        });
        cx.defer(super::cancel);
    }
}

/// The accent as a toolkit colour: rustyfiles' own, or Windows'.
fn accent(cx: &App) -> Hsla {
    crate::look::current(cx).palette.accent
}

impl Render for OverlayView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = window.viewport_size();
        let zoom = self.state.read(cx).annot.as_ref().map_or(1.0, |a| a.zoom());
        let (w, h) = (f32::from(size.width), f32::from(size.height));
        let accent_colour = accent(cx);
        let mut strip = None;
        let mut label_strip_shown = None;
        let mut piece_strip_shown = None;
        let mut panel = None;
        let (m, target, limit, mode, dragging, annotating, layer, handles) = {
            let st = self.state.read(cx);
            let m = st.model.monitors()[self.ix];
            match st.annot.as_ref() {
                // (annotating: the snip's rectangle is the clear one, with its handles, and the annotations over it)
                Some(a) => {
                    let base = annotate::View::of(&m);
                    let sel = a.doc.sel_f();
                    let (x, y) = base.back((0.0, 0.0));
                    let at = |p: (f32, f32)| point(px((p.0 - x) / base.scale), px((p.1 - y) / base.scale));
                    let (from, to) = (at((sel.l, sel.t)), at((sel.r, sel.b)));
                    let clip = Bounds::new(from, gpui_kit::size(to.x - from.x, to.y - from.y));
                    let zoomed = a.zoom() > 1.0;
                    let mut layers = vec![annotate::layer(a, a.view(&m), clip, w, h, accent_colour, zoomed.then_some(st.sources.as_slice()))];
                    layers.extend(self.pointer.and_then(|p| cut_out_loupe(a, &m, p, (w, h), &st.sources, accent_colour)));
                    let handles = if zoomed { Vec::new() } else { annotate::sel_handles(&a.doc, m, accent_colour) };
                    strip = style_strip(a, &m, st.model.monitors(), accent_colour, cx);
                    let monitors = st.model.monitors();
                    label_strip_shown = label_strip(a, &m, monitors, cx);
                    piece_strip_shown = piece_strip(a, &m, monitors, cx);
                    panel = line_panel(a, &m, monitors, cx).or_else(|| box_panel(a, &m, monitors, cx)).or_else(|| shape_picker(a, &m, monitors, cx)).or_else(|| label_card(a, &m, monitors, cx)).or_else(|| buffer_panel(a, &m, monitors, cx));
                    (m, Some(a.doc.sel), st.model.limit(), st.model.mode(), false, true, Some(layers), handles)
                }
                None => (m, st.model.highlight(), st.model.limit(), st.model.mode(), st.model.dragging(), false, None, Vec::new()),
            }
        };
        let hole = target.map(|r| geom::to_local(&m, r));
        let dim: Hsla = hsla(0.0, 0.0, 0.0, DIM);

        let mut root = div()
            .id(("snip-overlay", self.ix))
            .font_family(super::ui_font(cx))
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(black())
            .cursor_crosshair()
            .child(img(self.image.clone()).absolute().top_0().left_0().size_full().object_fit(ObjectFit::Fill));
        for (x, y, sw, sh) in plan::dim_strips(w, h, hole) {
            root = root.child(div().absolute().left(px(x)).top(px(y)).w(px(sw)).h(px(sh)).bg(dim));
        }
        // (annotating: the outline is painted by the annotation layer, whole and clipped by the window, so that the edge where a
        // snip crosses from one monitor to the next is not drawn as if it were the snip's own)
        if let Some((x, y, hw, hh)) = hole.and_then(|r| plan::clip_to(r, w, h)).filter(|_| !annotating) {
            // the outline: thicker around a window (it points at a thing) than around a region that is being dragged
            let outline = div().absolute().left(px(x)).top(px(y)).w(px(hw)).h(px(hh)).border_color(accent(cx));
            let thing = !annotating && (mode == model::Mode::Window || (mode == model::Mode::Region && !dragging));
            root = root.child(if thing { outline.border_4() } else { outline.border_1() });
        }
        // Choosing a region: the pixels around the pointer, on whichever monitor it is (during a drag the events stay with the window it
        // began in). (Before the size label, which stays readable over it.)
        let wanted = cx.try_global::<crate::settings::Settings>().is_some_and(|s| s.snip_loupe);
        if wanted && !annotating && mode == model::Mode::Region && (dragging || self.pointer.is_some()) {
            let st = self.state.read(cx);
            if let Some(p) = st.model.pointer().filter(|p| m.rect.contains(p.0, p.1)) {
                let bar = plan::toolbar_rect(&m, plan::toolbar_width(super::toolbar::labels_width(cx), super::toolbar::has_projects(cx)));
                root = root.children(loupe::element(&m, p, &st.sources, target.filter(|_| dragging), (w, h), bar, accent_colour));
            }
        }
        if let Some(r) = target {
            // the label goes to the overlay that holds its corner
            let mut text = plan::size_text(r.width(), r.height());
            if zoom > 1.0 {
                // (first: the tool bar may lie over the label's end)
                text = format!("{:.0} % · {text}", zoom * 100.0);
            }
            let lw = (plan::label_width(text.chars().count()) * m.scale).round() as i32;
            let lh = (plan::LABEL_H * m.scale).round() as i32;
            let at = model::label_place(r, (lw, lh), &limit);
            if self.state.read(cx).model.monitors().get(self.ix).is_some_and(|mm| mm.rect.contains(at.0, at.1)) {
                let (lx, ly, ..) = geom::to_local(&m, Rect::new(at.0, at.1, at.0 + 1, at.1 + 1));
                root = root.child(
                    div()
                        .absolute()
                        .left(px(lx))
                        .top(px(ly))
                        .h(px(plan::LABEL_H))
                        .w(px(plan::label_width(text.chars().count())))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .bg(hsla(0.0, 0.0, 0.0, 0.78))
                        .text_color(hsla(0.0, 0.0, 1.0, 0.95))
                        .text_size(px(12.5))
                        .child(text),
                );
            }
        }
        if let Some(mut layers) = layer {
            // (the loupe goes over the handles)
            let snip = layers.remove(0);
            root = root.child(snip).children(handles).children(layers);
        }
        root = root.children(strip);
        root = root.children(label_strip_shown);
        root = root.children(piece_strip_shown);
        let (panel, place) = panel.or_else(|| projects::element(&self.state, self.ix, cx)).unzip();
        if self.panel != place {
            self.panel = place;
            let st = self.state.read(cx);
            let list = cx.try_global::<crate::settings::Settings>().filter(|_| place.is_some() && st.projects.is_some()).map(|s| projects::place(st, s, cx));
            let on_screen = st.annot.as_ref().filter(|_| place.is_some()).and_then(|a| match a.panel? {
                Options::Shapes => Some(plan::picker_rect(&a.bar, &m).0),
                Options::Text => a.label_strip(self.state.read(cx).model.monitors()).map(|s| s.card),
                options => Some(plan::panel_rect(&a.bar, &m, options.size())),
            }).or(list);
            crate::snip::place::keep_pointer_over(super::hwnd_of(window), on_screen);
        }
        root = root.children(panel);
        // (the drawn cross is for the picture, not for the buttons of the panel)
        if let Some(at) = self.pointer.filter(|at| !place.is_some_and(|place| place.contains(at))) {
            root = root.children(cross_at(at));
        }
        root.on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| this.moved(ev.position, ev.pressed_button.is_some(), ev.modifiers.shift, cx)))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !*hovered && this.pointer.take().is_some() {
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                    this.pressed(ev.position, ev.modifiers.shift, ev.click_count, cx);
                }),
            )
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, _, cx| this.wheel(ev, cx)))
            .on_mouse_down(MouseButton::Middle, cx.listener(|this, ev: &MouseDownEvent, _, cx| this.pan(Ptr::Down, ev.position, cx)))
            .on_mouse_up(MouseButton::Middle, cx.listener(|this, ev: &MouseUpEvent, _, cx| this.pan(Ptr::Up, ev.position, cx)))
            .on_mouse_up_out(MouseButton::Middle, cx.listener(|this, ev: &MouseUpEvent, _, cx| this.pan(Ptr::Up, ev.position, cx)))
            .on_mouse_down(MouseButton::Right, cx.listener(|this, _: &MouseDownEvent, _, cx| this.cancelled(cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, ev: &MouseUpEvent, _, cx| this.released(ev.position, ev.modifiers.shift, cx)))
            // (a drag is delivered to the window it began in, also when the button comes up beyond its edge)
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, ev: &MouseUpEvent, _, cx| this.released(ev.position, ev.modifiers.shift, cx)))
    }
}

/// The style buttons beside the markdown text being typed, in the overlay of the monitor it begins on. A press on the strip stops
/// here, so that it neither ends the typing nor moves the caret.
fn style_strip(a: &Annot, m: &Monitor, monitors: &[Monitor], accent: Hsla, cx: &App) -> Option<Stateful<Div>> {
    use crate::annot::markup::{Button, LineKind, Mark};
    let blocks = a.doc.styles_offered()?;
    let it = a.doc.item(a.doc.editing()?)?;
    // (a marker's strip stands by its label)
    let b = match &it.kind {
        Kind::Number { at, label, layout, .. } => step_label_pill(*at, it.width, label, layout.width, true)?,
        Kind::Boxed(b) => b.extent(it.width),
        _ => it.bounds(),
    };
    let (l, t) = a.to_screen((b.l, b.t));
    let (r, btm) = a.to_screen((b.r, b.b));
    let text = Rect::new(l.round() as i32, t.round() as i32, r.round() as i32, btm.round() as i32);
    let on = monitors.iter().find(|mm| mm.rect.contains(text.left, text.top)).or_else(|| monitors.get(plan::notice_monitor(&a.doc.sel, monitors)))?;
    if on.rect != m.rect {
        return None;
    }
    let bar_on = monitors.get(plan::notice_monitor(&a.doc.sel, monitors))?;
    let buttons = &Button::ALL[..if blocks { Button::ALL.len() } else { 4 }];
    let width = if blocks { 266.0 } else { 124.0 };
    let at = plan::strip_rect(&text, m, &plan::annot_bar_rect(&a.doc.sel, bar_on), width);
    let (x, y, ..) = geom::to_local(m, at);
    let (look, _) = super::bar::look_of(cx);
    let c = super::bar::Colors::of(&look);
    let mut strip = div()
        .id("style-strip")
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(width))
        .h(px(plan::STRIP_H))
        .flex()
        .items_center()
        .gap(px(2.))
        .px(px(3.))
        .rounded(px(9.))
        .bg(Hsla { a: 1.0, ..look.palette.card_bg })
        .text_color(c.text)
        .text_size(px(13.))
        .shadow_md()
        .cursor_default()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    for (i, &button) in buttons.iter().enumerate() {
        // (inline styles, headers, bullet)
        if i == 4 || i == 7 {
            strip = strip.child(div().w(px(1.)).h(px(18.)).mx(px(4.)).flex_shrink_0().bg(c.separator));
        }
        let lit = a.doc.style_lit(button);
        let label = match button {
            Button::Mark(Mark::Bold) => "B",
            Button::Mark(Mark::Italic) => "I",
            Button::Mark(Mark::Strike) => "S",
            Button::Mark(Mark::Code) => "<>",
            Button::Block(LineKind::Header(1)) => "H1",
            Button::Block(LineKind::Header(2)) => "H2",
            Button::Block(LineKind::Header(_)) => "H3",
            Button::Block(_) => "\u{2022}",
        };
        let (on_accent, hover) = (c.on_accent, c.hover);
        strip = strip.child(
            div()
                .id(("style", i))
                .w(px(28.))
                .h(px(26.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .cursor_pointer()
                .map(|d| match button {
                    Button::Mark(Mark::Bold) => d.font_weight(FontWeight::BOLD),
                    Button::Mark(Mark::Italic) => d.italic().font_family("Georgia").text_size(px(15.)),
                    Button::Mark(Mark::Strike) => d.line_through(),
                    _ => d,
                })
                .map(|d| if lit { d.bg(accent).text_color(on_accent) } else { d.hover(move |s| s.bg(hover)) })
                .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(crate::text::style_tip(button)).build(w, cx))
                .child(label)
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    cx.stop_propagation();
                    cx.defer(move |cx| super::annot_do(BarAction::Style(button), cx));
                }),
        );
    }
    Some(strip)
}

/// A button of the strip at a line's text or of its card.
fn label_button(id: (&'static str, usize), lit: bool, w: f32, h: f32, tip: &'static str, action: BarAction, c: &super::bar::Colors) -> Stateful<Div> {
    let hover = c.hover;
    let (accent, on_accent) = (c.accent, c.on_accent);
    div()
        .id(id)
        .w(px(w))
        .h(px(h))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .cursor_pointer()
        .map(|d| if lit { d.bg(accent).text_color(on_accent) } else { d.hover(move |s| s.bg(hover)) })
        .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip).build(w, cx))
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            cx.stop_propagation();
            cx.defer(move |cx| super::annot_do(action, cx));
        })
}

/// The strip at the selected line's text: side, place, turning, and the button of font and size. A press on it stops here, so that
/// it does not draw.
fn label_strip(a: &Annot, m: &Monitor, monitors: &[Monitor], cx: &App) -> Option<Stateful<Div>> {
    use crate::annot::line::{LabelChoice, Place, Side};
    let shown = a.label_strip(monitors)?;
    if shown.monitor != m.rect {
        return None;
    }
    let (x, y, ..) = geom::to_local(m, shown.strip);
    let (look, _) = super::bar::look_of(cx);
    let c = super::bar::Colors::of(&look);
    let (chosen, steep) = (shown.look, shown.placed.steep);
    let rule = || div().w(px(1.)).h(px(18.)).mx(px(4.)).flex_shrink_0().bg(c.separator);
    let button = |i: usize, choice: LabelChoice, lit: bool| {
        let col = if lit { c.on_accent } else { c.text };
        label_button(("label", i), lit, 30.0, 26.0, crate::text::label_choice(choice, steep), BarAction::Label(choice), &c).child(annotate::label_choice_picture(choice, steep, col))
    };
    let sides = [Side::Above, Side::On, Side::Below].into_iter().enumerate().map(|(i, s)| button(i, LabelChoice::Side(s), chosen.side == s));
    let places = [Place::Left, Place::Centre, Place::Right].into_iter().enumerate().map(|(i, p)| button(3 + i, LabelChoice::Place(p), chosen.place == p));
    let open = a.panel == Some(Options::Text);
    let more = label_button(("label", 7), open, 52.0, 26.0, crate::text::font_and_size(), BarAction::LabelCard, &c)
        .gap(px(3.))
        .child(div().font_family(chosen.font.family()).child("Aa"))
        .child(div().text_size(px(10.)).child(["S", "M", "L", "XL"][chosen.size as usize]))
        .child(Icon::new(IconName::ChevronDown).size(px(10.)));
    let strip = div()
        .id("label-strip")
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(plan::TEXT_STRIP_W))
        .h(px(plan::STRIP_H))
        .flex()
        .items_center()
        .gap(px(2.))
        .px(px(3.))
        .rounded(px(9.))
        .bg(Hsla { a: 1.0, ..look.palette.card_bg })
        .text_color(c.text)
        .text_size(px(13.))
        .shadow_md()
        .cursor_default()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .children(sides)
        .child(rule())
        .children(places)
        .child(rule())
        .child(button(6, LabelChoice::Turn(!chosen.turn), chosen.turn))
        .child(rule())
        .child(more);
    Some(strip)
}

/// The strip at the selected piece: border, drop shadow, opacity, "Crop" and "Keep in buffer". A press on it stops here.
fn piece_strip(a: &Annot, m: &Monitor, monitors: &[Monitor], cx: &App) -> Option<Stateful<Div>> {
    use crate::annot::boxed::{OPACITY_MIN, OPACITY_STEP};
    use crate::annot::line::Dash;
    use crate::annot::model::{Color, PieceChoice};
    let shown = a.piece_strip(monitors)?;
    if shown.monitor != m.rect {
        return None;
    }
    let (x, y, ..) = geom::to_local(m, shown.strip);
    let (theme, _) = super::bar::look_of(cx);
    let c = super::bar::Colors::of(&theme);
    let chosen = shown.look;
    let rule = || div().w(px(1.)).h(px(18.)).mx(px(4.)).flex_shrink_0().bg(c.separator);
    let button = |i: usize, lit: bool, tip: &'static str, action: BarAction| label_button(("piece", i), lit, 28.0, 26.0, tip, action, &c);
    let icon = |name: IconName| Icon::new(name).size(px(15.));
    let borders = [None, Some(Dash::Solid), Some(Dash::Dashed), Some(Dash::Dotted)].into_iter().enumerate().map(|(i, dash)| {
        let choice = PieceChoice::Border(dash);
        let lit = chosen.has(choice);
        let b = button(i, lit, crate::text::piece_choice(choice), BarAction::Piece(choice));
        match dash {
            // (a small framed box in the style, as the rectangle's button in the bar shows its border)
            Some(d) => {
                let rgb: Rgba = if lit { c.on_accent } else { c.text }.into();
                let ink = Color((rgb.r * 255.0).round() as u8, (rgb.g * 255.0).round() as u8, (rgb.b * 255.0).round() as u8);
                b.child(annotate::border_picture(d, ink))
            }
            None => b.child(icon(IconName::Ban)),
        }
    });
    let shadow = PieceChoice::Shadow(chosen.shadow.is_none());
    let step = |i: usize, by: i16, name: IconName, tip: &'static str| {
        let to = (i16::from(chosen.opacity) + by).clamp(i16::from(OPACITY_MIN), 100) as u8;
        button(i, false, tip, BarAction::Piece(PieceChoice::Opacity(to))).child(icon(name))
    };
    let by = i16::from(OPACITY_STEP);
    let strip = div()
        .id("piece-strip")
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(plan::PIECE_STRIP_W))
        .h(px(plan::STRIP_H))
        .flex()
        .items_center()
        .gap(px(2.))
        .px(px(3.))
        .rounded(px(9.))
        .bg(Hsla { a: 1.0, ..theme.palette.card_bg })
        .text_color(c.text)
        .text_size(px(12.))
        .shadow_md()
        .cursor_default()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .children(borders)
        .child(rule())
        .child(button(4, chosen.shadow.is_some(), crate::text::piece_choice(shadow), BarAction::Piece(shadow)).child(icon(IconName::Layers2)))
        .child(rule())
        .child(step(5, -by, IconName::Minus, crate::text::less_opaque()))
        .child(div().w(px(46.)).flex_shrink_0().flex().justify_center().child(format!("{} %", chosen.opacity)))
        .child(step(6, by, IconName::Plus, crate::text::more_opaque()))
        .child(rule())
        .child(button(7, shown.cropping, crate::text::crop_piece(), BarAction::CropPiece).child(icon(IconName::Crop)))
        .child(button(8, false, crate::text::keep_in_buffer(), BarAction::SaveToBuffer).child(icon(IconName::ImageDown)));
    Some(strip)
}

/// The buffer's panel beside the annotation bar: its pictures, newest first, each to be inserted by a click or removed.
fn buffer_panel(a: &Annot, m: &Monitor, monitors: &[Monitor], cx: &App) -> Option<(Stateful<Div>, Bounds<Pixels>)> {
    a.panel.filter(|p| *p == Options::Buffer)?;
    if monitors.get(plan::notice_monitor(&a.bar, monitors))?.rect != m.rect {
        return None;
    }
    let (x, y, ..) = geom::to_local(m, plan::panel_rect(&a.bar, m, Options::Buffer.size()));
    let place = Bounds::new(point(px(x), px(y)), gpui_kit::size(px(plan::BUFFER_PANEL_W), px(plan::BUFFER_PANEL_H)));
    let (theme, _) = super::bar::look_of(cx);
    let c = super::bar::Colors::of(&theme);
    let shelf = &a.shelf;
    let head = match shelf.error {
        Some(e) => div().text_color(theme.palette.danger).font_weight(FontWeight::SEMIBOLD).child(crate::text::buffer_error(e)),
        None => div().text_color(c.secondary).child(crate::text::buffer_title()),
    };
    let thumbs = shelf.entries.iter().enumerate().map(|(i, kept)| {
        let (id, accent, hover) = (kept.id, c.accent, c.hover);
        // (never larger than the picture itself)
        let fit = (plan::THUMB_W / kept.thumb_size.0 as f32).min(plan::THUMB_H / kept.thumb_size.1 as f32).min(1.0 / plan::scale_of(m));
        let tip = format!("{} × {}", kept.size.0, kept.size.1);
        let remove = div()
            .id(("buffer-remove", i))
            .absolute()
            .top(px(2.))
            .right(px(2.))
            .size(px(18.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(Hsla { a: 1.0, ..theme.palette.card_bg })
            .border_1()
            .border_color(c.separator)
            .cursor_pointer()
            .invisible()
            .group_hover(SharedString::from(format!("buffer-{i}")), |s| s.visible())
            .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(crate::text::remove_from_buffer()).build(w, cx))
            .child(Icon::new(IconName::X).size(px(11.)))
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                cx.stop_propagation();
                cx.defer(move |cx| super::annot_do(BarAction::BufferRemove(id), cx));
            });
        div()
            .id(("buffer", i))
            .group(SharedString::from(format!("buffer-{i}")))
            .relative()
            .w(px(104.))
            .h(px(74.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(7.))
            .bg(hover)
            .border_2()
            .border_color(if shelf.newest == Some(id) { accent } else { hsla(0., 0., 0., 0.) })
            .cursor_pointer()
            .hover(move |s| s.border_color(accent))
            .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx))
            .child(img(kept.thumb.clone()).w(px(kept.thumb_size.0 as f32 * fit)).h(px(kept.thumb_size.1 as f32 * fit)))
            .child(remove)
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                cx.stop_propagation();
                cx.defer(move |cx| super::annot_do(BarAction::BufferInsert(id), cx));
            })
    });
    let body = if shelf.entries.is_empty() {
        // (nothing is said before the folder has been read)
        div().flex_1().flex().items_center().justify_center().text_color(c.secondary).when(shelf.seq > 0, |d| d.child(crate::text::buffer_empty()))
    } else {
        div().flex().flex_wrap().gap(px(8.)).children(thumbs)
    };
    let panel = div()
        .id("buffer-panel")
        .absolute()
        .left(place.origin.x)
        .top(place.origin.y)
        .w(place.size.width)
        .h(place.size.height)
        .flex()
        .flex_col()
        .gap(px(8.))
        .p(px(10.))
        .rounded(px(10.))
        .bg(Hsla { a: 1.0, ..theme.palette.card_bg })
        .text_color(c.text)
        .text_size(px(12.))
        .shadow_md()
        .cursor_default()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(head.h(px(20.)).flex_shrink_0())
        .child(body);
    Some((panel, place))
}

/// The card of font and size beside that strip.
fn label_card(a: &Annot, m: &Monitor, monitors: &[Monitor], cx: &App) -> Option<(Stateful<Div>, Bounds<Pixels>)> {
    use crate::annot::boxed::{BoxChoice, TextSize};
    use crate::annot::line::LabelChoice;
    use crate::annot::text_layout::TextFont;
    a.panel.filter(|p| *p == Options::Text)?;
    let shown = a.label_strip(monitors)?;
    if shown.monitor != m.rect {
        return None;
    }
    let (x, y, ..) = geom::to_local(m, shown.card);
    let place = Bounds::new(point(px(x), px(y)), gpui_kit::size(px(plan::TEXT_CARD_W), px(plan::TEXT_CARD_H)));
    let (theme, _) = super::bar::look_of(cx);
    let c = super::bar::Colors::of(&theme);
    let row = |word: &'static str| div().flex().items_center().h(px(34.)).gap(px(2.)).child(div().w(px(62.)).flex_shrink_0().truncate().text_color(c.secondary).child(word));
    let fonts = TextFont::ALL.into_iter().enumerate().map(|(i, f)| {
        let choice = LabelChoice::Font(f);
        label_button(("label-font", i), shown.look.has(choice), 44.0, 34.0, crate::text::box_choice(BoxChoice::Font(f)), BarAction::Label(choice), &c).font_family(f.family()).text_size(px(15.)).child("Aa")
    });
    let sizes = TextSize::ALL.into_iter().enumerate().map(|(i, s)| {
        let choice = LabelChoice::Size(s);
        label_button(("label-size", i), shown.look.has(choice), 44.0, 34.0, crate::text::box_text_size(), BarAction::Label(choice), &c).child(["S", "M", "L", "XL"][i])
    });
    let card = div()
        .id("label-card")
        .absolute()
        .left(place.origin.x)
        .top(place.origin.y)
        .w(place.size.width)
        .h(place.size.height)
        .flex()
        .flex_col()
        .gap(px(6.))
        .p(px(10.))
        .rounded(px(10.))
        .bg(Hsla { a: 1.0, ..theme.palette.card_bg })
        .text_color(c.text)
        .text_size(px(12.))
        .shadow_md()
        .cursor_default()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(row(crate::text::box_font()).children(fonts))
        .child(row(crate::text::box_text_size()).children(sizes));
    Some((card, place))
}

/// The line options beside the annotation bar, in the overlay of the monitor the bar is on, and their place in it. A press on them
/// stops here, so that it does not draw.
fn line_panel(a: &Annot, m: &Monitor, monitors: &[Monitor], cx: &App) -> Option<(Stateful<Div>, Bounds<Pixels>)> {
    use crate::annot::line::{Choice, Dash, End, Route};
    let look = a.doc.line_look().filter(|_| a.panel == Some(Options::Line))?;
    if monitors.get(plan::notice_monitor(&a.bar, monitors))?.rect != m.rect {
        return None;
    }
    let (x, y, ..) = geom::to_local(m, plan::panel_rect(&a.bar, m, Options::Line.size()));
    let place = Bounds::new(point(px(x), px(y)), gpui_kit::size(px(plan::LINE_PANEL_W), px(plan::LINE_PANEL_H)));
    let (theme, _) = super::bar::look_of(cx);
    let c = super::bar::Colors::of(&theme);
    let row = || div().flex().items_center().h(px(34.));
    let word = |text: &'static str, w: f32| div().w(px(w)).flex_shrink_0().truncate().text_color(c.secondary).child(text);
    let group = |name: &'static str, choices: Vec<Choice>| {
        let buttons = choices.into_iter().enumerate().map(|(i, choice)| {
            let (lit, hover) = (look.has(choice), c.hover);
            div()
                .id((name, i))
                .w(px(44.))
                .h(px(34.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(7.))
                .cursor_pointer()
                .map(|d| if lit { d.bg(c.accent) } else { d.hover(move |s| s.bg(hover)) })
                .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(crate::text::line_choice(choice)).build(w, cx))
                .child(annotate::choice_picture(choice, if lit { c.on_accent } else { c.text }))
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    cx.stop_propagation();
                    cx.defer(move |cx| super::annot_do(BarAction::Line(choice), cx));
                })
        });
        div().flex().gap(px(2.)).children(buttons)
    };
    let panel = div()
        .id("line-options")
        .absolute()
        .left(place.origin.x)
        .top(place.origin.y)
        .w(place.size.width)
        .h(place.size.height)
        .flex()
        .flex_col()
        .gap(px(6.))
        .p(px(10.))
        .rounded(px(10.))
        .bg(Hsla { a: 1.0, ..theme.palette.card_bg })
        .text_size(px(12.))
        .shadow_md()
        .cursor_default()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            row()
                .child(word(crate::text::line_route(), 64.))
                .child(group("line-route", Route::ALL.map(Choice::Route).to_vec()))
                .child(word(crate::text::line_style(), 94.).pl(px(20.)).pr(px(8.)))
                .child(group("line-style", Dash::ALL.map(Choice::Dash).to_vec())),
        )
        .child(row().child(word(crate::text::line_start(), 64.)).child(group("line-start", End::ALL.map(Choice::Start).to_vec())))
        .child(row().child(word(crate::text::line_end(), 64.)).child(group("line-end", End::ALL.map(Choice::End).to_vec())));
    Some((panel, place))
}

/// The panel of the rectangle options, made as the line options' is.
fn box_panel(a: &Annot, m: &Monitor, monitors: &[Monitor], cx: &App) -> Option<(Stateful<Div>, Bounds<Pixels>)> {
    let look = a.doc.box_look().filter(|_| a.panel == Some(Options::Box))?;
    if monitors.get(plan::notice_monitor(&a.bar, monitors))?.rect != m.rect {
        return None;
    }
    let (x, y, ..) = geom::to_local(m, plan::panel_rect(&a.bar, m, Options::Box.size()));
    let place = Bounds::new(point(px(x), px(y)), gpui_kit::size(px(plan::BOX_PANEL_W), px(plan::BOX_PANEL_H)));
    let (theme, _) = super::bar::look_of(cx);
    let c = super::bar::Colors::of(&theme);
    let selected = a.doc.selected.and_then(|id| a.doc.item(id));
    let color = selected.map_or(a.doc.color, |i| i.color);
    let rectangle = selected.is_some();
    let unit = a.doc.unit;
    let row = || div().flex().items_center().h(px(34.));
    let word = |text: &'static str, w: f32| div().w(px(w)).flex_shrink_0().truncate().text_color(c.secondary).child(text);
    let button = |id: (&'static str, usize), lit: bool, enabled: bool, tip: &'static str, action: BarAction| {
        let (hover, accent, on_accent) = (c.hover, c.accent, c.on_accent);
        div()
            .id(id)
            .w(px(44.))
            .h(px(34.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(7.))
            .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip).build(w, cx))
            .map(|d| match (lit, enabled) {
                (true, _) => d.bg(accent).text_color(on_accent).cursor_pointer(),
                (false, true) => d.cursor_pointer().hover(move |s| s.bg(hover)),
                (false, false) => d.opacity(0.35),
            })
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                cx.stop_propagation();
                if enabled {
                    cx.defer(move |cx| super::annot_do(action, cx));
                }
            })
    };
    // a choice shown as a small rectangle that has it (and nothing else of what is chosen)
    let choice = |name: &'static str, i: usize, what: BoxChoice| {
        let lit = look.has(what, unit);
        let mut shown = BoxLook::default().with(what, 1.0);
        // (the corner sizes are small in a small picture)
        shown.radius *= 0.3;
        button((name, i), lit, true, crate::text::box_choice(what), BarAction::Box(what)).child(annotate::box_choice_picture(shown, if lit { theme_ink(c.on_accent) } else { theme_ink(c.text) }))
    };
    let group = || div().flex().gap(px(2.));
    let plain = |name: &'static str, i: usize, what: BoxChoice| button((name, i), look.has(what, unit), true, crate::text::box_choice(what), BarAction::Box(what));
    let fonts = TextFont::ALL.into_iter().enumerate().map(|(i, f)| plain("box-font", i, BoxChoice::Font(f)).font_family(f.family()).text_size(px(14.)).child("Aa"));
    let sizes = TextSize::ALL.into_iter().zip(["S", "M", "L", "XL"]).enumerate().map(|(i, (size, name))| plain("box-size", i, BoxChoice::Size(size)).child(name));
    let across = Align::ALL.into_iter().zip([IconName::TextAlignStart, IconName::TextAlignCenter, IconName::TextAlignEnd]).enumerate();
    let across = across.map(|(i, (to, icon))| plain("box-across", i, BoxChoice::Across(to)).child(Icon::new(icon).size(px(16.))));
    let down = Align::ALL.into_iter().zip([IconName::AlignVerticalJustifyStart, IconName::AlignVerticalJustifyCenter, IconName::AlignVerticalJustifyEnd]).enumerate();
    let down = down.map(|(i, (to, icon))| plain("box-down", i, BoxChoice::Down(to)).child(Icon::new(icon).size(px(16.))));
    let fills = std::iter::once(None).chain(Pattern::ALL.map(Some)).enumerate();
    let paints = std::iter::once(None).chain(STANDARD.map(Some)).enumerate().map(|(i, paint)| {
        let what = BoxChoice::Paint(paint);
        let lit = look.pattern.is_some() && look.has(what, unit);
        let dot = div().size(px(18.)).border_1().border_color(c.separator);
        // ("as the border" is a square in the border's colour, the others are round)
        let dot = match paint {
            Some(p) => dot.rounded_full().bg(annotate::hsla_of(p, 1.0)),
            None => dot.rounded(px(4.)).bg(annotate::hsla_of(color, 1.0)),
        };
        button(("box-paint", i), lit, true, crate::text::box_choice(what), BarAction::Box(what)).child(dot)
    });
    let grounds = std::iter::once(None).chain(STANDARD.map(Some)).enumerate().map(|(i, ground)| {
        let what = BoxChoice::Ground(ground);
        let dot = div().size(px(18.)).rounded_full().border_1().border_color(c.separator);
        let b = button(("box-ground", i), look.ground == ground, true, crate::text::box_choice(what), BarAction::Box(what));
        match ground {
            Some(g) => b.child(dot.bg(annotate::hsla_of(g, 1.0))),
            None => b.child(Icon::new(IconName::X).size(px(14.))),
        }
    });
    let opacity = |i: usize, icon: IconName, to: u8, enabled: bool| button(("box-opacity", i), false, enabled, crate::text::opacity(), BarAction::Box(BoxChoice::Opacity(to))).child(Icon::new(icon).size(px(14.)));
    let layers = Layer::ALL.into_iter().enumerate().map(|(i, to)| {
        let icon = match to {
            Layer::Back => IconName::ChevronsDown,
            Layer::Backward => IconName::ChevronDown,
            Layer::Forward => IconName::ChevronUp,
            Layer::Front => IconName::ChevronsUp,
        };
        button(("box-layer", i), false, rectangle, crate::text::layer(to), BarAction::Layer(to)).child(Icon::new(icon).size(px(16.)))
    });
    let panel = div()
        .id("box-options")
        .absolute()
        .left(place.origin.x)
        .top(place.origin.y)
        .w(place.size.width)
        .h(place.size.height)
        .flex()
        .flex_col()
        .gap(px(6.))
        .p(px(10.))
        .rounded(px(10.))
        .bg(Hsla { a: 1.0, ..theme.palette.card_bg })
        .text_color(c.text)
        .text_size(px(12.))
        .shadow_md()
        .cursor_default()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            row()
                .child(word(crate::text::box_border(), 64.))
                .child(group().children(Dash::ALL.into_iter().enumerate().map(|(i, d)| choice("box-border", i, BoxChoice::Dash(d)))))
                // (only a rectangle's outline has corners to round)
                .when(a.doc.corners_offered(), |d| {
                    d.child(word(crate::text::box_corners(), 94.).pl(px(20.)).pr(px(8.)))
                        .child(group().children((0..CORNERS.len()).map(|i| choice("box-corners", i, BoxChoice::Corners(i)))))
                }),
        )
        .child(row().child(word(crate::text::box_fill(), 64.)).child(group().children(fills.map(|(i, p)| choice("box-fill", i, BoxChoice::Pattern(p))))))
        .child(row().child(word(crate::text::box_fill_colour(), 64.)).child(group().children(paints)))
        .child(row().child(word(crate::text::box_ground_short(), 64.)).child(group().children(grounds)))
        .child(row().child(word(crate::text::box_font(), 64.)).child(group().children(fonts)).child(word(crate::text::box_text_size(), 94.).pl(px(20.)).pr(px(8.))).child(group().children(sizes)))
        .child(row().child(word(crate::text::box_align(), 64.)).child(group().children(across)).child(div().w(px(20.))).child(group().children(down)))
        .child(
            row()
                .child(word(crate::text::opacity(), 64.))
                .child(
                    group()
                        .child(opacity(0, IconName::Minus, look.opacity.saturating_sub(OPACITY_STEP), look.opacity > OPACITY_MIN))
                        .child(div().w(px(44.)).flex().justify_center().items_center().child(format!("{} %", look.opacity)))
                        .child(opacity(1, IconName::Plus, look.opacity + OPACITY_STEP, look.opacity < 100)),
                )
                .child(word(crate::text::box_layer(), 94.).pl(px(20.)).pr(px(8.)))
                .child(group().children(layers)),
        );
    Some((panel, place))
}

/// The picker of shapes, placed as the options are: every entry as a small drawing under its heading, the one chosen last marked.
fn shape_picker(a: &Annot, m: &Monitor, monitors: &[Monitor], cx: &App) -> Option<(Stateful<Div>, Bounds<Pixels>)> {
    a.panel.filter(|p| *p == Options::Shapes)?;
    if monitors.get(plan::notice_monitor(&a.bar, monitors))?.rect != m.rect {
        return None;
    }
    let (rect, b) = plan::picker_rect(&a.bar, m);
    let (x, y, ..) = geom::to_local(m, rect);
    let (w, h) = plan::picker_size(b);
    let place = Bounds::new(point(px(x), px(y)), gpui_kit::size(px(w), px(h)));
    let (theme, _) = super::bar::look_of(cx);
    let c = super::bar::Colors::of(&theme);
    let armed = a.doc.shape;
    let button = |ix: usize, entry: &'static Entry| {
        let (hover, accent, on_accent) = (c.hover, c.accent, c.on_accent);
        let lit = std::ptr::eq(entry, armed);
        let tip = crate::text::shape_name(entry.id);
        div()
            .id(("shape", ix))
            .size(px(b))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.))
            .cursor_pointer()
            .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip).build(w, cx))
            .map(|d| if lit { d.bg(accent) } else { d.hover(move |s| s.bg(hover)) })
            .child(annotate::shape_icon(entry, (b - 8.0) as u32, if lit { on_accent } else { c.text }))
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                cx.stop_propagation();
                cx.defer(move |cx| super::annot_do(BarAction::Shape(entry), cx));
            })
    };
    let groups = Heading::ALL.map(|heading| {
        let entries: Vec<(usize, &'static Entry)> = ENTRIES.iter().enumerate().filter(|(_, e)| e.heading == heading).collect();
        let rows = entries.chunks(plan::PICKER_ACROSS).map(|row| div().flex().children(row.iter().map(|&(ix, e)| button(ix, e))));
        div()
            .flex()
            .child(div().w(px(plan::PICKER_HEADING)).h(px(b)).flex_shrink_0().flex().items_center().truncate().text_color(c.secondary).child(crate::text::heading(heading)))
            .child(div().flex().flex_col().children(rows))
    });
    let card = div()
        .id("shape-picker")
        .absolute()
        .left(place.origin.x)
        .top(place.origin.y)
        .w(place.size.width)
        .h(place.size.height)
        .flex()
        .flex_col()
        .gap(px(plan::PICKER_GROUP_GAP))
        .p(px(plan::PICKER_PAD))
        .rounded(px(10.))
        .bg(Hsla { a: 1.0, ..theme.palette.card_bg })
        .text_color(c.text)
        .text_size(px(12.))
        .shadow_md()
        .cursor_default()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .children(groups);
    Some((card, place))
}

/// A colour of the look as the model's, for a picture painted as a drawing is.
fn theme_ink(c: Hsla) -> Color {
    let r: Rgba = c.into();
    Color((r.r * 255.0).round() as u8, (r.g * 255.0).round() as u8, (r.b * 255.0).round() as u8)
}

/// The lines one notch of the wheel scrolls (Settings › Mouse); 3, Windows' own default, when it cannot be said or is "a page".
fn wheel_lines() -> f32 {
    use windows::Win32::UI::WindowsAndMessaging::{SPI_GETWHEELSCROLLLINES, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW};
    let mut lines = 3u32;
    let read = unsafe { SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, 0, Some((&raw mut lines).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    if read.is_ok() && (1..=100).contains(&lines) { lines as f32 } else { 3.0 }
}

/// The loupe of the cut-out tool: the picture around the pointer, much closer, in a box beside it. It helps to put the area's edges on
/// the right pixels; it is never in the file. Its side follows the three sizes.
fn cut_out_loupe(a: &Annot, m: &Monitor, at: Point<Pixels>, window: (f32, f32), sources: &[Source], accent: Hsla) -> Option<Div> {
    const SIDES: [f32; 3] = [140.0, 200.0, 280.0];
    const CLOSER: f32 = 4.0;
    const AWAY: f32 = 28.0;
    if a.doc.tool != Tool::Area || a.gesture.moving_piece(&a.doc) {
        return None;
    }
    let (x, y) = (f32::from(at.x), f32::from(at.y));
    let screen = annotate::View::of(m).back((x, y));
    if !a.doc.sel_f().contains(screen) {
        return None;
    }
    let side = SIDES[a.doc.size.min(2)];
    // (the bar is a window of its own and lies over this one)
    let base = annotate::View::of(m);
    let bar = plan::annot_bar_rect(&a.doc.sel, m);
    let (bl, bt) = ((bar.left as f32 - base.left) / base.scale, (bar.top as f32 - base.top) / base.scale);
    let (br, bb) = ((bar.right as f32 - base.left) / base.scale, (bar.bottom as f32 - base.top) / base.scale);
    let (l, t) = plan::beside((x, y), side, AWAY, window, (bl, bt, br, bb));
    let clip = Bounds::new(point(px(l), px(t)), gpui_kit::size(px(side), px(side)));
    let view = a.view(m).closer(CLOSER, a.to_doc(screen), (l + side / 2.0, t + side / 2.0));
    let line = |left: f32, top: f32, w: f32, h: f32| div().absolute().left(px(left)).top(px(top)).w(px(w)).h(px(h)).bg(accent);
    Some(
        div()
            .absolute()
            .top_0()
            .left_0()
            .child(div().absolute().left(px(l)).top(px(t)).w(px(side)).h(px(side)).bg(black()))
            .child(annotate::layer(a, view, clip, window.0, window.1, accent, Some(sources)))
            .child(line(l, t + side / 2.0, side, 1.0))
            .child(line(l + side / 2.0, t, 1.0, side))
            .child(div().absolute().left(px(l)).top(px(t)).w(px(side)).h(px(side)).border_2().border_color(accent)),
    )
}

/// Half the length of the drawn cross's arms, window px.
const CROSS_ARM: f32 = 11.0;

/// A cross drawn at the pointer: a white line with a dark edge on both sides. Windows' own cross cursor inverts what is under it, and
/// over the frozen picture of the screen it did not show on white (a user, 2026-12-14: "on white parts of the background the cross is
/// not visible"); this one shows on any colour, and lies over the system's cross where that one does show.
fn cross_at(at: Point<Pixels>) -> Vec<Div> {
    let (x, y) = (f32::from(at.x).round(), f32::from(at.y).round());
    let edge = hsla(0.0, 0.0, 0.0, 0.65);
    let line = hsla(0.0, 0.0, 1.0, 0.95);
    let bar = |left: f32, top: f32, w: f32, h: f32, c: Hsla| div().absolute().left(px(left)).top(px(top)).w(px(w)).h(px(h)).bg(c);
    let a = CROSS_ARM;
    vec![
        bar(x - a - 1.0, y - 1.0, 2.0 * a + 3.0, 3.0, edge),
        bar(x - 1.0, y - a - 1.0, 3.0, 2.0 * a + 3.0, edge),
        bar(x - a, y, 2.0 * a + 1.0, 1.0, line),
        bar(x, y - a, 1.0, 2.0 * a + 1.0, line),
    ]
}

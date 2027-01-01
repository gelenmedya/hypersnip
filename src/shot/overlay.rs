//! The overlay window of one monitor: the frozen picture of that monitor, dimmed, with the clear rectangle of the drag (or of the
//! window or the monitor under the pointer) cut out of the dim, an outline in the system accent and its size in pixels beside it.
//!
//! The view only feeds events into the shared model and draws what the model says; every decision is `crate::snip::model`'s. The
//! picture is drawn once, full size, and the dim is laid over it as strips around the clear rectangle (`plan::dim_strips`), so nothing
//! is drawn twice and nothing is clipped with tricks.

use std::sync::Arc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::annotate::Annot;
use super::finish::Source;
use crate::annot::model::{Kind, Tool, step_label_pill};
use crate::snip::geom::Monitor;
use crate::rect::Rect;
use crate::snip::geom::{self, Pt};
use crate::snip::model::{self, Outcome};

use super::annot_bar::BarAction;
use super::{Ptr, State, annotate, loupe, plan};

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
    _sub: Subscription,
}

impl OverlayView {
    pub fn new(ix: usize, state: Entity<State>, image: Arc<RenderImage>, cx: &mut Context<Self>) -> Self {
        // every overlay redraws when the model changes (a drag that began on another monitor shows here too)
        let sub = cx.observe(&state, |_, _, cx| cx.notify());
        OverlayView { ix, state, image, last: None, pointer: None, _sub: sub }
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

    fn moved(&mut self, pos: Point<Pixels>, shift: bool, cx: &mut Context<Self>) {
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
                let bar = plan::toolbar_rect(&m, plan::toolbar_width(super::toolbar::labels_width(cx)));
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
        if let Some(at) = self.pointer {
            root = root.children(cross_at(at));
        }
        root.on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| this.moved(ev.position, ev.modifiers.shift, cx)))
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

//! The overlay window of one monitor: the frozen picture of that monitor, dimmed, with the clear rectangle of the drag (or of the
//! window or the monitor under the pointer) cut out of the dim, an outline in the system accent and its size in pixels beside it.
//!
//! The view only feeds events into the shared model and draws what the model says; every decision is `crate::snip::model`'s. The
//! picture is drawn once, full size, and the dim is laid over it as strips around the clear rectangle (`plan::dim_strips`), so nothing
//! is drawn twice and nothing is clipped with tricks.

use std::sync::Arc;

use gpui_kit::*;
use crate::rect::Rect;
use crate::snip::geom::{self, Pt};
use crate::snip::model::{self, Outcome};

use super::{Ptr, State, annotate, plan};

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
    scroll_accum: f32,
    scroll_streak: u8,
    last_scroll: Option<std::time::Instant>,
    last_rclick: Option<(std::time::Instant, (f32, f32))>,
    rdrag_active: bool,
    pen_hold_gen: u64,
    pen_hold_at: Option<(f32, f32)>,
    _sub: Subscription,
}

impl OverlayView {
    pub fn new(ix: usize, state: Entity<State>, image: Arc<RenderImage>, cx: &mut Context<Self>) -> Self {
        // every overlay redraws when the model changes (a drag that began on another monitor shows here too)
        let sub = cx.observe(&state, |_, _, cx| cx.notify());
        OverlayView { ix, state, image, last: None, pointer: None, scroll_accum: 0.0, scroll_streak: 0, last_scroll: None, last_rclick: None, rdrag_active: false, pen_hold_gen: 0, pen_hold_at: None, _sub: sub }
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
            super::annot_hover(Some(p), cx);
            super::annot_pointer(Ptr::Move, p, shift, cx);
            // Hold-to-Smooth: holding still at the end of a Pencil stroke for >= 380ms upgrades its draft to smooth level 5.
            let is_pen_draft = self.state.read(cx).annot.as_ref().is_some_and(|a| {
                matches!(&a.doc.draft, Some(it) if matches!(&it.kind, crate::annot::model::Kind::Pencil { pts, smooth, .. } if pts.len() >= 4 && *smooth < 5))
            });
            if is_pen_draft {
                let moved = self.pen_hold_at.is_none_or(|q| (p.0 - q.0).powi(2) + (p.1 - q.1).powi(2) >= 16.0);
                if moved {
                    self.pen_hold_at = Some(p);
                    self.pen_hold_gen = self.pen_hold_gen.wrapping_add(1);
                    let hold_gen = self.pen_hold_gen;
                    let view = cx.entity().downgrade();
                    cx.spawn(async move |_, cx| {
                        cx.background_executor().timer(std::time::Duration::from_millis(380)).await;
                        let _ = cx.update(|cx| {
                            let Some(v) = view.upgrade() else { return };
                            if v.read(cx).pen_hold_gen != hold_gen {
                                return;
                            }
                            v.update(cx, |this, cx| {
                                this.state.update(cx, |s, cx| {
                                    if let Some(a) = s.annot.as_mut()
                                        && let Some(draft) = a.doc.draft.as_mut()
                                        && let crate::annot::model::Kind::Pencil { pts, smooth, .. } = &mut draft.kind
                                        && pts.len() >= 4
                                        && *smooth < 5
                                    {
                                        *smooth = 5;
                                        cx.notify();
                                    }
                                });
                            });
                        });
                    })
                    .detach();
                }
            } else {
                self.pen_hold_at = None;
                self.pen_hold_gen = self.pen_hold_gen.wrapping_add(1);
            }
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

    fn pressed(&mut self, pos: Point<Pixels>, shift: bool, alt: bool, click_count: usize, cx: &mut Context<Self>) {
        if self.annotating(cx) {
            let p = self.to_screen_f(pos, cx);
            super::annot_pointer_opts(Ptr::Down, p, shift, alt, click_count, cx);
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
        self.pen_hold_at = None;
        self.pen_hold_gen = self.pen_hold_gen.wrapping_add(1);
        if self.annotating(cx) {
            let p = self.to_screen_f(pos, cx);
            super::annot_pointer(Ptr::Up, p, shift, cx);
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

    fn cancelled(&mut self, pos: Point<Pixels>, click_count: usize, cx: &mut Context<Self>) {
        if self.annotating(cx) {
            let p = self.to_screen_f(pos, cx);
            // Right-press ON an object selects and starts dragging it immediately (no color cycle).
            if super::annot_right_down(p, cx) {
                self.rdrag_active = true;
                self.last_rclick = None;
                return;
            }
            let now = std::time::Instant::now();
            let double = click_count >= 2
                || self.last_rclick.is_some_and(|(t, q)| {
                    now.duration_since(t).as_millis() < 360 && ((p.0 - q.0).powi(2) + (p.1 - q.1).powi(2)) <= 64.0
                });
            self.last_rclick = if double { None } else { Some((now, p)) };
            cx.defer(move |cx| super::annot_right_click(p, double, cx));
            return;
        }
        self.state.update(cx, |s, _| {
            s.model.cancel();
        });
        cx.defer(super::cancel);
    }

    fn right_released(&mut self, pos: Point<Pixels>, shift: bool, cx: &mut Context<Self>) {
        if !self.rdrag_active {
            return;
        }
        self.rdrag_active = false;
        let p = self.to_screen_f(pos, cx);
        super::annot_pointer(Ptr::Up, p, shift, cx);
    }
}

/// The accent as a toolkit colour: rustyfiles' own, or Windows'.
fn accent(cx: &App) -> Hsla {
    crate::look::current(cx).palette.accent
}

impl Render for OverlayView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = window.viewport_size();
        let (w, h) = (f32::from(size.width), f32::from(size.height));
        let accent_colour = accent(cx);
        let (m, target, limit, mode, dragging, annotating, layer, handles) = {
            let st = self.state.read(cx);
            let m = st.model.monitors()[self.ix];
            match st.annot.as_ref() {
                // (annotating: the snip's rectangle is the clear one, with its handles, and the annotations over it)
                Some(a) => (m, Some(a.doc.sel), st.model.limit(), st.model.mode(), false, true, Some(annotate::layer(a, &st.sources, m, w, h, accent_colour)), annotate::sel_handles(&a.doc, m, accent_colour)),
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
        if plan::should_dim(mode, dragging, annotating) {
            for (x, y, sw, sh) in plan::dim_strips(w, h, hole) {
                root = root.child(div().absolute().left(px(x)).top(px(y)).w(px(sw)).h(px(sh)).bg(dim));
            }
        }
        // (annotating: the outline is painted by the annotation layer, whole and clipped by the window, so that the edge where a
        // snip crosses from one monitor to the next is not drawn as if it were the snip's own)
        if let Some((x, y, hw, hh)) = hole.and_then(|r| plan::clip_to(r, w, h)).filter(|_| !annotating) {
            // Clean solid border when hovering a window/sub-region or dragging a region (no thick dashed pre-capture outline).
            let outline = div().absolute().left(px(x)).top(px(y)).w(px(hw)).h(px(hh)).border_color(accent(cx)).border_2();
            root = root.child(outline);
        }
        if let Some(r) = target {
            // the label goes to the overlay that holds its corner
            let text = plan::size_text(r.width(), r.height());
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
        if let Some(layer) = layer {
            root = root.child(layer).children(handles);
        }
        if let Some(at) = self.pointer {
            root = root.children(cross_at(at));
        }
        root.on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| this.moved(ev.position, ev.modifiers.shift, cx)))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !*hovered && this.pointer.take().is_some() {
                    if this.annotating(cx) {
                        super::annot_hover(None, cx);
                    }
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                    this.pressed(ev.position, ev.modifiers.shift, ev.modifiers.alt, ev.click_count, cx);
                }),
            )
            .on_mouse_down(MouseButton::Right, cx.listener(|this, ev: &MouseDownEvent, _, cx| this.cancelled(ev.position, ev.click_count, cx)))
            .on_mouse_up(MouseButton::Right, cx.listener(|this, ev: &MouseUpEvent, _, cx| this.right_released(ev.position, ev.modifiers.shift, cx)))
            .on_mouse_up_out(MouseButton::Right, cx.listener(|this, ev: &MouseUpEvent, _, cx| this.right_released(ev.position, ev.modifiers.shift, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, ev: &MouseUpEvent, _, cx| this.released(ev.position, ev.modifiers.shift, cx)))
            // (a drag is delivered to the window it began in, also when the button comes up beyond its edge)
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, ev: &MouseUpEvent, _, cx| this.released(ev.position, ev.modifiers.shift, cx)))
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, _, cx| {
                if !this.annotating(cx) {
                    return;
                }
                let (is_lines, dx, dy) = match ev.delta {
                    ScrollDelta::Lines(p) => (true, p.x, p.y),
                    ScrollDelta::Pixels(p) => (false, f32::from(p.x), f32::from(p.y)),
                };
                // On Windows Shift+Wheel (and Ctrl+Shift+Wheel) often arrives on the horizontal axis `dx`.
                let raw = if dy.is_finite() && dy != 0.0 {
                    dy
                } else if dx.is_finite() && dx != 0.0 {
                    dx
                } else {
                    0.0
                };
                if raw == 0.0 {
                    return;
                }
                let now = std::time::Instant::now();
                let dt_ms = this.last_scroll.map_or(500, |t| now.duration_since(t).as_millis() as u64);
                let sign = if is_lines && raw.abs() >= 1.0 {
                    // Discrete hardware mouse notch: strictly 1 detent per event, no residual carry-over.
                    this.scroll_accum = 0.0;
                    if dt_ms > 220 {
                        this.scroll_streak = 0;
                    }
                    raw.signum()
                } else {
                    // Precision touchpad or fractional pixel delta: accumulate until 0.85 detent.
                    let unit_delta = if is_lines { raw } else { raw / 120.0 };
                    if dt_ms > 220 || (this.scroll_accum != 0.0 && this.scroll_accum.signum() != unit_delta.signum()) {
                        this.scroll_accum = 0.0;
                        this.scroll_streak = 0;
                    }
                    this.scroll_accum += unit_delta;
                    if this.scroll_accum.abs() < 0.85 {
                        return;
                    }
                    let s = this.scroll_accum.signum();
                    this.scroll_accum = 0.0;
                    s
                };
                this.scroll_streak = if dt_ms < 70 { this.scroll_streak.saturating_add(1) } else { 1 };
                this.last_scroll = Some(now);
                let ctrl = ev.modifiers.control;
                let shift = ev.modifiers.shift;
                // Discrete/modifier cycles always advance strictly 1 step per notch; plain sizes ramp 1..=5 on rapid clicks.
                let step = if shift || ctrl {
                    sign
                } else {
                    let mult = match this.scroll_streak {
                        0 | 1 => 1.0,
                        2 => 2.0,
                        3 => 3.0,
                        4 => 4.0,
                        _ => 5.0,
                    };
                    sign * mult
                };
                let p = this.to_screen_f(ev.position, cx);
                let mods = crate::annot::model::WheelMods { ctrl, shift };
                super::annot_wheel(step, mods, Some(p), cx);
            }))
    }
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

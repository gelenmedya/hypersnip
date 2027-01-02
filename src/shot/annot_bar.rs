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
use crate::annot::model::{
    ArrowEnds, ArrowShape, CensorMode, Color, ColorTarget, CurveMode, CursorStyle, FillStyle, FontFamily, STANDARD, ShapeKind, StepSeq, StepShape, StrokeStyle, Tool,
};
use crate::text;

const COL1_W: f32 = 328.0;

/// What a button of the bar does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BarAction {
    Tool(Tool),
    Colour(Color),
    Size(usize),
    Censor(CensorMode),
    CycleStrokeStyle(i8),
    CycleArrowHead(i8),
    CycleArrowShape(i8),
    CycleCurveMode(i8),
    ToggleArrowTextAlign,
    CycleFont(i8),
    CycleRectRadius,
    CycleShapeKind(i8),
    StepShapeSides(i8),
    CycleRectFill(i8),
    CycleTextFrame(i8),
    StepDashScale(f32),
    StepArrowScale(f32),
    StepRectRadius(f32),
    StepPenSmooth(i8),
    StepBorderWidth(i8),
    CycleStepShape(i8),
    ToggleStepSeq,
    CycleFillStyle(i8),
    CycleColorTarget,
    ToggleBox,
    ToggleTail,
    CycleBorderWidth,
    CycleBorderStyle(i8),
    CycleConnectHead(i8),
    CycleConnectShape(i8),
    StepConnectWidth(f32),
    StepConnectArrowScale(f32),
    CycleConnectStyle(i8),
    StepConnectDashScale(f32),
    CycleCursorStyle(i8),
    ToggleShadow,
    StepShadowBlur(f32),
    StepShadowOpacity(f32),
    StepCensorStrength(f32),
    AdjustOpacity(f32),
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
        Tool::Cursor => IconName::Pointer,
        Tool::Crop => IconName::Crop,
        Tool::Picker => IconName::Pipette,
        Tool::FormatPainter => IconName::PaintBucket,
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
    show_advanced: bool,
    line_menu_open: bool,
    line_press_gen: u64,
    last_w: f32,
    scroll_accum: f32,
    last_scroll: Option<std::time::Instant>,
    _watch: Option<Task<()>>,
    _sub: Subscription,
}

impl AnnotBarView {
    pub fn new(state: Entity<State>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let sub = cx.observe(&state, |_, _, cx| cx.notify());
        let hwnd = super::hwnd_of(window);
        AnnotBarView {
            state,
            hwnd,
            popup: PopupGlass::none(),
            show_advanced: false,
            line_menu_open: false,
            line_press_gen: 0,
            last_w: super::plan::ANNOT_BAR_W,
            scroll_accum: 0.0,
            last_scroll: None,
            _watch: None,
            _sub: sub,
        }
    }

    /// Consumes a scroll wheel event on a toolbar pill, emitting strictly `±1.0` per detent.
    fn consume_pill_wheel(&mut self, ev: &ScrollEvent) -> Option<f32> {
        let (is_lines, dx, dy) = match ev.delta {
            ScrollDelta::Lines(p) => (true, p.x, p.y),
            ScrollDelta::Pixels(p) => (false, f32::from(p.x), f32::from(p.y)),
        };
        let raw = if dy.is_finite() && dy != 0.0 {
            dy
        } else if dx.is_finite() && dx != 0.0 {
            dx
        } else {
            return None;
        };
        let now = std::time::Instant::now();
        let dt_ms = self.last_scroll.map_or(500, |t| now.duration_since(t).as_millis() as u64);
        if is_lines && raw.abs() >= 1.0 {
            // Discrete hardware notch: tiny bounce guard, strictly 1 step per event.
            if dt_ms < 25 {
                return None;
            }
            self.scroll_accum = 0.0;
            self.last_scroll = Some(now);
            return Some(raw.signum());
        }
        let unit = if is_lines { raw } else { raw / 120.0 };
        if dt_ms > 220 || (self.scroll_accum != 0.0 && self.scroll_accum.signum() != unit.signum()) {
            self.scroll_accum = 0.0;
        }
        self.scroll_accum += unit;
        if self.scroll_accum.abs() < 0.85 || dt_ms < 60 {
            return None;
        }
        let sign = self.scroll_accum.signum();
        self.scroll_accum = 0.0;
        self.last_scroll = Some(now);
        Some(sign)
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

/// Crisp geometric glyph for stroke style (`Solid`, `Dash`, `Dot`, `DashDot`).
fn stroke_glyph(style: StrokeStyle, col: Hsla) -> AnyElement {
    match style {
        StrokeStyle::Solid => div().w(px(16.)).h(px(2.)).rounded_full().bg(col).into_any_element(),
        StrokeStyle::Dash => h_flex().gap(px(2.)).child(div().w(px(6.)).h(px(2.)).bg(col)).child(div().w(px(6.)).h(px(2.)).bg(col)).into_any_element(),
        StrokeStyle::Dot => h_flex().gap(px(2.5)).child(div().size(px(3.)).rounded_full().bg(col)).child(div().size(px(3.)).rounded_full().bg(col)).child(div().size(px(3.)).rounded_full().bg(col)).into_any_element(),
        StrokeStyle::DashDot => h_flex().gap(px(2.)).items_center().child(div().w(px(7.)).h(px(2.)).bg(col)).child(div().size(px(3.)).rounded_full().bg(col)).into_any_element(),
    }
}

fn head_glyph(head: ArrowEnds, col: Hsla) -> AnyElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let (cx, cy) = (f32::from(b.origin.x + b.size.width * 0.5), f32::from(b.origin.y + b.size.height * 0.5));
            let x0 = if head.has_start() { cx - 3.0 } else { cx - 6.0 };
            let x1 = if head.has_end() { cx + 3.0 } else { cx + 6.0 };
            window.paint_quad(quad(Bounds::new(point(px(x0), px(cy - 0.8)), size(px(x1 - x0), px(1.6))), px(0.5), col, px(0.), col, BorderStyle::Solid));
            if head.has_end() {
                let mut pb = PathBuilder::fill();
                pb.add_polygon(&[point(px(cx + 6.5), px(cy)), point(px(cx + 1.8), px(cy - 3.2)), point(px(cx + 1.8), px(cy + 3.2))], true);
                if let Ok(p) = pb.build() {
                    window.paint_path(p, col);
                }
            }
            if head.has_start() {
                let mut pb = PathBuilder::fill();
                pb.add_polygon(&[point(px(cx - 6.5), px(cy)), point(px(cx - 1.8), px(cy - 3.2)), point(px(cx - 1.8), px(cy + 3.2))], true);
                if let Ok(p) = pb.build() {
                    window.paint_path(p, col);
                }
            }
        },
    )
    .size(px(16.))
    .into_any_element()
}

fn head_shape_glyph(shape: ArrowShape, col: Hsla) -> AnyElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let (cx, cy) = (f32::from(b.origin.x + b.size.width * 0.5), f32::from(b.origin.y + b.size.height * 0.5));
            match shape {
                ArrowShape::Filled => {
                    let mut pb = PathBuilder::fill();
                    pb.add_polygon(&[point(px(cx + 5.5), px(cy)), point(px(cx - 3.5), px(cy - 4.2)), point(px(cx - 3.5), px(cy + 4.2))], true);
                    if let Ok(p) = pb.build() { window.paint_path(p, col); }
                }
                ArrowShape::Open => {
                    let mut pb = PathBuilder::stroke(px(1.6));
                    pb.add_polygon(&[point(px(cx - 3.5), px(cy - 4.0)), point(px(cx + 4.8), px(cy)), point(px(cx - 3.5), px(cy + 4.0))], false);
                    if let Ok(p) = pb.build() { window.paint_path(p, col); }
                }
                ArrowShape::Dot => {
                    let r = 4.2;
                    window.paint_quad(quad(Bounds::new(point(px(cx - r), px(cy - r)), size(px(r * 2.0), px(r * 2.0))), px(r), col, px(0.), col, BorderStyle::Solid));
                }
                ArrowShape::Diamond => {
                    let mut pb = PathBuilder::fill();
                    pb.add_polygon(&[point(px(cx + 5.2), px(cy)), point(px(cx), px(cy - 4.4)), point(px(cx - 5.2), px(cy)), point(px(cx), px(cy + 4.4))], true);
                    if let Ok(p) = pb.build() { window.paint_path(p, col); }
                }
            }
        },
    )
    .size(px(16.))
    .into_any_element()
}

/// 5 progressively larger dots representing arrowhead scale (no numeric text).
fn dots_scale_glyph(col: Hsla) -> AnyElement {
    h_flex()
        .gap(px(1.6))
        .items_center()
        .child(div().size(px(2.0)).rounded_full().bg(col))
        .child(div().size(px(3.0)).rounded_full().bg(col))
        .child(div().size(px(4.2)).rounded_full().bg(col))
        .child(div().size(px(5.4)).rounded_full().bg(col))
        .child(div().size(px(6.6)).rounded_full().bg(col))
        .into_any_element()
}

/// Scale bars icon representing dash/dot spacing scale (no numeric text).
fn dash_scale_glyph(col: Hsla) -> AnyElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let (cx, cy) = (f32::from(b.origin.x + b.size.width * 0.5), f32::from(b.origin.y + b.size.height * 0.5));
            window.paint_quad(quad(Bounds::new(point(px(cx - 6.0), px(cy - 1.2)), size(px(3.0), px(2.4))), px(0.5), col, px(0.), col, BorderStyle::Solid));
            window.paint_quad(quad(Bounds::new(point(px(cx - 1.0), px(cy - 1.2)), size(px(7.0), px(2.4))), px(0.5), col, px(0.), col, BorderStyle::Solid));
            window.paint_quad(quad(Bounds::new(point(px(cx - 6.0), px(cy + 3.0)), size(px(12.0), px(1.2))), px(0.5), col, px(0.), col, BorderStyle::Solid));
            window.paint_quad(quad(Bounds::new(point(px(cx - 6.0), px(cy - 4.2)), size(px(1.2), px(2.2))), px(0.5), col, px(0.), col, BorderStyle::Solid));
            window.paint_quad(quad(Bounds::new(point(px(cx + 4.8), px(cy - 4.2)), size(px(1.2), px(2.2))), px(0.5), col, px(0.), col, BorderStyle::Solid));
        },
    )
    .size(px(16.))
    .into_any_element()
}

fn curve_mode_glyph(mode: CurveMode, col: Hsla) -> AnyElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let (cx, cy) = (f32::from(b.origin.x + b.size.width * 0.5), f32::from(b.origin.y + b.size.height * 0.5));
            let pts: Vec<Point<Pixels>> = match mode {
                CurveMode::CatmullRom => vec![point(px(cx - 6.), px(cy + 3.)), point(px(cx - 2.), px(cy - 3.)), point(px(cx + 2.), px(cy + 3.)), point(px(cx + 6.), px(cy - 3.))],
                CurveMode::Bezier => vec![point(px(cx - 6.), px(cy + 4.)), point(px(cx - 2.), px(cy - 4.)), point(px(cx + 2.), px(cy - 4.)), point(px(cx + 6.), px(cy + 4.))],
                CurveMode::BSpline => vec![point(px(cx - 6.), px(cy + 2.)), point(px(cx - 2.), px(cy - 2.5)), point(px(cx + 2.), px(cy - 2.5)), point(px(cx + 6.), px(cy + 2.))],
            };
            let mut pb = PathBuilder::stroke(px(1.5));
            pb.add_polygon(&pts, false);
            if let Ok(p) = pb.build() { window.paint_path(p, col); }
            for p in [pts[0], pts[3]] {
                window.paint_quad(quad(Bounds::new(point(p.x - px(1.5), p.y - px(1.5)), size(px(3.), px(3.))), px(1.5), col, px(0.), col, BorderStyle::Solid));
            }
        },
    )
    .size(px(16.))
    .into_any_element()
}

fn tail_glyph(col: Hsla) -> AnyElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let (cx, cy) = (f32::from(b.origin.x + b.size.width * 0.5), f32::from(b.origin.y + b.size.height * 0.5));
            let mut pb = PathBuilder::fill();
            pb.add_polygon(&[point(px(cx - 5.0), px(cy + 4.5)), point(px(cx + 5.0), px(cy + 4.5)), point(px(cx + 5.0), px(cy - 4.5))], true);
            if let Ok(p) = pb.build() {
                window.paint_path(p, col);
            }
        },
    )
    .size(px(16.))
    .into_any_element()
}

fn arrow_align_glyph(along: bool, col: Hsla) -> AnyElement {
    if along {
        Icon::new(IconName::ArrowUpRight).size(px(16.)).text_color(col).into_any_element()
    } else {
        Icon::new(IconName::Minus).size(px(16.)).text_color(col).into_any_element()
    }
}

fn dots_glyph(col: Hsla) -> AnyElement {
    h_flex()
        .gap(px(2.5))
        .items_center()
        .child(div().size(px(3.)).rounded_full().bg(col))
        .child(div().size(px(3.)).rounded_full().bg(col))
        .child(div().size(px(3.)).rounded_full().bg(col))
        .into_any_element()
}

fn resize_arrow_glyph(dir: u8, col: Hsla) -> AnyElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let (cx, cy) = (f32::from(b.origin.x + b.size.width * 0.5), f32::from(b.origin.y + b.size.height * 0.5));
            let (dx, dy) = match dir {
                0 => (0.0f32, 5.8f32),
                1 => (5.8f32, 0.0f32),
                _ => (4.6f32, 4.6f32),
            };
            let len = (dx * dx + dy * dy).sqrt();
            let (ux, uy) = (dx / len, dy / len);
            let (px_, py_) = (-uy * 2.5, ux * 2.5);
            let mut pb = PathBuilder::stroke(px(1.5));
            pb.add_polygon(&[point(px(cx - dx * 0.65), px(cy - dy * 0.65)), point(px(cx + dx * 0.65), px(cy + dy * 0.65))], false);
            if let Ok(p) = pb.build() {
                window.paint_path(p, col);
            }
            let mut heads = PathBuilder::fill();
            heads.add_polygon(
                &[
                    point(px(cx + dx), px(cy + dy)),
                    point(px(cx + dx - ux * 3.0 + px_), px(cy + dy - uy * 3.0 + py_)),
                    point(px(cx + dx - ux * 3.0 - px_), px(cy + dy - uy * 3.0 - py_)),
                ],
                true,
            );
            heads.add_polygon(
                &[
                    point(px(cx - dx), px(cy - dy)),
                    point(px(cx - dx + ux * 3.0 + px_), px(cy - dy + uy * 3.0 + py_)),
                    point(px(cx - dx + ux * 3.0 - px_), px(cy - dy + uy * 3.0 - py_)),
                ],
                true,
            );
            if let Ok(p) = heads.build() {
                window.paint_path(p, col);
            }
        },
    )
    .size(px(16.))
    .into_any_element()
}

fn shape_glyph(shape: ShapeKind, col: Hsla) -> AnyElement {
    match shape {
        ShapeKind::Rect => Icon::new(IconName::Square).size(px(16.)).text_color(col).into_any_element(),
        ShapeKind::Ellipse => Icon::new(IconName::Circle).size(px(16.)).text_color(col).into_any_element(),
        ShapeKind::Polygon => canvas(
            |_, _, _| (),
            move |b, _, window, _| {
                let (cx, cy) = (f32::from(b.origin.x + b.size.width * 0.5), f32::from(b.origin.y + b.size.height * 0.5));
                let r = 6.5;
                let pts: Vec<Point<Pixels>> = (0..6)
                    .map(|i| {
                        let a = (i as f32 / 6.0) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                        point(px(cx + r * a.cos()), px(cy + r * a.sin()))
                    })
                    .collect();
                let mut pb = PathBuilder::stroke(px(1.5));
                pb.add_polygon(&pts, true);
                if let Ok(p) = pb.build() {
                    window.paint_path(p, col);
                }
            },
        )
        .size(px(16.))
        .into_any_element(),
        ShapeKind::Star => canvas(
            |_, _, _| (),
            move |b, _, window, _| {
                let (cx, cy) = (f32::from(b.origin.x + b.size.width * 0.5), f32::from(b.origin.y + b.size.height * 0.5));
                let pts: Vec<Point<Pixels>> = (0..10)
                    .map(|i| {
                        let r = if i % 2 == 0 { 7.0 } else { 3.1 };
                        let a = (i as f32 / 10.0) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                        point(px(cx + r * a.cos()), px(cy + r * a.sin()))
                    })
                    .collect();
                let mut pb = PathBuilder::stroke(px(1.4));
                pb.add_polygon(&pts, true);
                if let Ok(p) = pb.build() {
                    window.paint_path(p, col);
                }
            },
        )
        .size(px(16.))
        .into_any_element(),
    }
}

fn rect_fill_glyph(fill: Option<FillStyle>, col: Hsla) -> AnyElement {
    match fill {
        None => div().size(px(13.)).rounded(px(2.5)).border_2().border_color(col).into_any_element(),
        Some(FillStyle::Solid) => div().size(px(13.)).rounded(px(2.5)).bg(col).into_any_element(),
        Some(FillStyle::Dim) => div().size(px(13.)).rounded(px(2.5)).bg(hsla(0., 0., 0., 0.55)).border_2().border_color(col).into_any_element(),
        Some(FillStyle::Blur) => Icon::new(IconName::Droplet).size(px(16.)).text_color(col).into_any_element(),
    }
}

fn rect_fill_name(fill: Option<FillStyle>) -> &'static str {
    match fill {
        None => "Line",
        Some(FillStyle::Solid) => "Solid",
        Some(FillStyle::Dim) => "Dim",
        Some(FillStyle::Blur) => "Blur",
    }
}

fn text_frame_glyph(frame: crate::annot::model::TextFrame, col: Hsla) -> AnyElement {
    use crate::annot::model::TextFrame;
    match frame {
        TextFrame::Plain => Icon::new(IconName::Type).size(px(16.)).text_color(col).into_any_element(),
        TextFrame::Box => div().w(px(14.)).h(px(11.)).rounded(px(2.)).border_2().border_color(col).into_any_element(),
        TextFrame::BubbleRound => canvas(
            |_, _, _| (),
            move |b, _, window, _| {
                let (cx, cy) = (f32::from(b.origin.x + b.size.width * 0.5), f32::from(b.origin.y + b.size.height * 0.44));
                let pts: Vec<Point<Pixels>> = (0..18)
                    .map(|i| {
                        let a = (i as f32 / 18.0) * std::f32::consts::TAU;
                        point(px(cx + 6.4 * a.cos()), px(cy + 4.8 * a.sin()))
                    })
                    .collect();
                let mut pb = PathBuilder::stroke(px(1.5));
                pb.add_polygon(&pts, true);
                if let Ok(p) = pb.build() {
                    window.paint_path(p, col);
                }
                let mut tail = PathBuilder::stroke(px(1.5));
                tail.add_polygon(&[point(px(cx - 2.5), px(cy + 4.2)), point(px(cx - 5.2), px(cy + 7.2)), point(px(cx + 1.2), px(cy + 4.6))], false);
                if let Ok(p) = tail.build() {
                    window.paint_path(p, col);
                }
            },
        )
        .size(px(16.))
        .into_any_element(),
        TextFrame::BubbleCloud => canvas(
            |_, _, _| (),
            move |b, _, window, _| {
                let (cx, cy) = (f32::from(b.origin.x + b.size.width * 0.5), f32::from(b.origin.y + b.size.height * 0.46));
                let pts: Vec<Point<Pixels>> = (0..24)
                    .map(|i| {
                        let a = (i as f32 / 24.0) * std::f32::consts::TAU;
                        let wave = 1.0 + 0.16 * (a * 6.0).sin().abs();
                        point(px(cx + 6.2 * wave * a.cos()), px(cy + 4.5 * wave * a.sin()))
                    })
                    .collect();
                let mut pb = PathBuilder::stroke(px(1.4));
                pb.add_polygon(&pts, true);
                if let Ok(p) = pb.build() {
                    window.paint_path(p, col);
                }
            },
        )
        .size(px(16.))
        .into_any_element(),
        TextFrame::BubbleSoft => div().w(px(15.)).h(px(11.)).rounded(px(5.)).border_2().border_color(col).into_any_element(),
    }
}

fn step_seq_glyph(seq: StepSeq, col: Hsla) -> AnyElement {
    let label = match seq {
        StepSeq::Digits => "1",
        StepSeq::Letters => "A",
        StepSeq::AlphaLower => "a",
    };
    div()
        .size(px(16.))
        .rounded_full()
        .border_1()
        .border_color(col)
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(10.))
        .font_weight(FontWeight::BOLD)
        .text_color(col)
        .child(label)
        .into_any_element()
}

fn arrow_text_glyph(col: Hsla) -> AnyElement {
    h_flex()
        .items_center()
        .gap(px(0.5))
        .child(Icon::new(IconName::ArrowUpRight).size(px(16.)).text_color(col))
        .child(div().text_size(px(9.)).font_weight(FontWeight::BOLD).text_color(col).child("T"))
        .into_any_element()
}

fn pen_smooth_glyph(level: u8, col: Hsla) -> AnyElement {
    let lv = level.min(5);
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let (ox, oy) = (f32::from(b.origin.x), f32::from(b.origin.y));
            let pts: Vec<Point<Pixels>> = (0..=12)
                .map(|i| {
                    let t = i as f32 / 12.0;
                    let amp = 4.6 - (lv as f32 * 0.65);
                    let freq = if lv == 0 { 3.5 } else { 1.0 + (5 - lv) as f32 * 0.2 };
                    point(px(ox + 2.0 + t * 12.0), px(oy + 8.0 - (t * std::f32::consts::TAU * freq).sin() * amp))
                })
                .collect();
            let mut pb = PathBuilder::stroke(px(1.6));
            pb.add_polygon(&pts, false);
            if let Ok(p) = pb.build() {
                window.paint_path(p, col);
            }
        },
    )
    .size(px(16.))
    .into_any_element()
}

fn cursor_style_glyph(style: CursorStyle, col: Hsla) -> AnyElement {
    match style {
        CursorStyle::Arrow => Icon::new(IconName::MousePointer2).size(px(16.)).text_color(col).into_any_element(),
        CursorStyle::Hand => Icon::new(IconName::Pointer).size(px(16.)).text_color(col).into_any_element(),
        CursorStyle::Crosshair => canvas(
            |_, _, _| (),
            move |b, _, window, _| {
                let (cx, cy) = (f32::from(b.origin.x + b.size.width * 0.5), f32::from(b.origin.y + b.size.height * 0.5));
                window.paint_quad(quad(Bounds::new(point(px(cx - 5.5), px(cy - 0.75)), size(px(11.), px(1.5))), px(0.5), col, px(0.), col, BorderStyle::Solid));
                window.paint_quad(quad(Bounds::new(point(px(cx - 0.75), px(cy - 5.5)), size(px(1.5), px(11.))), px(0.5), col, px(0.), col, BorderStyle::Solid));
            },
        )
        .size(px(16.))
        .into_any_element(),
        CursorStyle::IBeam => canvas(
            |_, _, _| (),
            move |b, _, window, _| {
                let (cx, cy) = (f32::from(b.origin.x + b.size.width * 0.5), f32::from(b.origin.y + b.size.height * 0.5));
                window.paint_quad(quad(Bounds::new(point(px(cx - 0.8), px(cy - 5.5)), size(px(1.6), px(11.))), px(0.5), col, px(0.), col, BorderStyle::Solid));
                window.paint_quad(quad(Bounds::new(point(px(cx - 3.5), px(cy - 6.0)), size(px(7.), px(1.4))), px(0.5), col, px(0.), col, BorderStyle::Solid));
                window.paint_quad(quad(Bounds::new(point(px(cx - 3.5), px(cy + 4.6)), size(px(7.), px(1.4))), px(0.5), col, px(0.), col, BorderStyle::Solid));
            },
        )
        .size(px(16.))
        .into_any_element(),
        CursorStyle::Move => canvas(
            |_, _, _| (),
            move |b, _, window, _| {
                let (cx, cy) = (f32::from(b.origin.x + b.size.width * 0.5), f32::from(b.origin.y + b.size.height * 0.5));
                window.paint_quad(quad(Bounds::new(point(px(cx - 5.5), px(cy - 0.7)), size(px(11.), px(1.4))), px(0.5), col, px(0.), col, BorderStyle::Solid));
                window.paint_quad(quad(Bounds::new(point(px(cx - 0.7), px(cy - 5.5)), size(px(1.4), px(11.))), px(0.5), col, px(0.), col, BorderStyle::Solid));
                let mut pb = PathBuilder::fill();
                pb.add_polygon(&[point(px(cx), px(cy - 6.8)), point(px(cx - 2.3), px(cy - 4.0)), point(px(cx + 2.3), px(cy - 4.0))], true);
                pb.add_polygon(&[point(px(cx), px(cy + 6.8)), point(px(cx - 2.3), px(cy + 4.0)), point(px(cx + 2.3), px(cy + 4.0))], true);
                pb.add_polygon(&[point(px(cx - 6.8), px(cy)), point(px(cx - 4.0), px(cy - 2.3)), point(px(cx - 4.0), px(cy + 2.3))], true);
                pb.add_polygon(&[point(px(cx + 6.8), px(cy)), point(px(cx + 4.0), px(cy - 2.3)), point(px(cx + 4.0), px(cy + 2.3))], true);
                if let Ok(p) = pb.build() {
                    window.paint_path(p, col);
                }
            },
        )
        .size(px(16.))
        .into_any_element(),
        CursorStyle::Wait => canvas(
            |_, _, _| (),
            move |b, _, window, _| {
                let (cx, cy) = (f32::from(b.origin.x + b.size.width * 0.5), f32::from(b.origin.y + b.size.height * 0.5));
                let mut pb = PathBuilder::stroke(px(1.5));
                pb.add_polygon(&[point(px(cx - 4.0), px(cy - 5.5)), point(px(cx + 4.0), px(cy - 5.5)), point(px(cx - 4.0), px(cy + 5.5)), point(px(cx + 4.0), px(cy + 5.5))], true);
                if let Ok(p) = pb.build() {
                    window.paint_path(p, col);
                }
            },
        )
        .size(px(16.))
        .into_any_element(),
        CursorStyle::Help => canvas(
            |_, _, _| (),
            move |b, _, window, _| {
                let (cx, cy) = (f32::from(b.origin.x + b.size.width * 0.5), f32::from(b.origin.y + b.size.height * 0.5));
                let r = 6.0;
                let pts: Vec<Point<Pixels>> = (0..20)
                    .map(|i| {
                        let a = (i as f32 / 20.0) * std::f32::consts::TAU;
                        point(px(cx + r * a.cos()), px(cy + r * a.sin()))
                    })
                    .collect();
                let mut ring = PathBuilder::stroke(px(1.3));
                ring.add_polygon(&pts, true);
                if let Ok(p) = ring.build() {
                    window.paint_path(p, col);
                }
                let mut q = PathBuilder::stroke(px(1.4));
                q.add_polygon(&[point(px(cx - 2.0), px(cy - 2.2)), point(px(cx), px(cy - 3.4)), point(px(cx + 2.0), px(cy - 2.0)), point(px(cx), px(cy + 0.2)), point(px(cx), px(cy + 1.4))], false);
                if let Ok(p) = q.build() {
                    window.paint_path(p, col);
                }
                window.paint_quad(quad(Bounds::new(point(px(cx - 0.9), px(cy + 2.8)), size(px(1.8), px(1.8))), px(0.9), col, px(0.), col, BorderStyle::Solid));
            },
        )
        .size(px(16.))
        .into_any_element(),
        CursorStyle::No => canvas(
            |_, _, _| (),
            move |b, _, window, _| {
                let (cx, cy) = (f32::from(b.origin.x + b.size.width * 0.5), f32::from(b.origin.y + b.size.height * 0.5));
                let r = 5.5;
                let pts: Vec<Point<Pixels>> = (0..20)
                    .map(|i| {
                        let a = (i as f32 / 20.0) * std::f32::consts::TAU;
                        point(px(cx + r * a.cos()), px(cy + r * a.sin()))
                    })
                    .collect();
                let mut pb = PathBuilder::stroke(px(1.5));
                pb.add_polygon(&pts, true);
                pb.add_polygon(&[point(px(cx - 3.8), px(cy - 3.8)), point(px(cx + 3.8), px(cy + 3.8))], false);
                if let Ok(p) = pb.build() {
                    window.paint_path(p, col);
                }
            },
        )
        .size(px(16.))
        .into_any_element(),
        CursorStyle::ResizeNS => resize_arrow_glyph(0, col),
        CursorStyle::ResizeEW => resize_arrow_glyph(1, col),
        CursorStyle::ResizeNWSE => resize_arrow_glyph(2, col),
    }
}

fn color_target_glyph(target: ColorTarget, is_arrow: bool, col: Hsla) -> AnyElement {
    match target {
        ColorTarget::Primary if is_arrow => Icon::new(IconName::ArrowUpRight).size(px(16.)).text_color(col).into_any_element(),
        ColorTarget::Primary => div().size(px(12.)).rounded(px(2.5)).bg(col).into_any_element(),
        ColorTarget::Text => Icon::new(IconName::Type).size(px(16.)).text_color(col).into_any_element(),
        ColorTarget::Border => div().size(px(12.)).rounded(px(2.5)).border_2().border_color(col).into_any_element(),
    }
}

fn radius_glyph(col: Hsla) -> AnyElement {
    div().size(px(12.)).rounded_tl(px(6.)).border_t_2().border_l_2().border_color(col).into_any_element()
}

fn font_glyph(col: Hsla) -> AnyElement {
    Icon::new(IconName::Type).size(px(16.)).text_color(col).into_any_element()
}

fn step_shape_glyph(shape: StepShape, col: Hsla) -> AnyElement {
    match shape {
        StepShape::Circle => div().size(px(14.)).rounded_full().border_2().border_color(col).into_any_element(),
        StepShape::Square => div().size(px(13.)).rounded(px(2.)).border_2().border_color(col).into_any_element(),
        StepShape::Diamond => canvas(
            |_, _, _| (),
            move |b, _, window, _| {
                let (cx, cy) = (f32::from(b.origin.x + b.size.width * 0.5), f32::from(b.origin.y + b.size.height * 0.5));
                let mut pb = PathBuilder::stroke(px(1.5));
                pb.add_polygon(&[point(px(cx), px(cy - 6.0)), point(px(cx + 6.0), px(cy)), point(px(cx), px(cy + 6.0)), point(px(cx - 6.0), px(cy))], true);
                if let Ok(p) = pb.build() {
                    window.paint_path(p, col);
                }
            },
        )
        .size(px(16.))
        .into_any_element(),
        StepShape::Triangle => canvas(
            |_, _, _| (),
            move |b, _, window, _| {
                let (cx, cy) = (f32::from(b.origin.x + b.size.width * 0.5), f32::from(b.origin.y + b.size.height * 0.5));
                let mut pb = PathBuilder::stroke(px(1.5));
                pb.add_polygon(&[point(px(cx), px(cy - 5.5)), point(px(cx + 6.2), px(cy + 5.0)), point(px(cx - 6.2), px(cy + 5.0))], true);
                if let Ok(p) = pb.build() {
                    window.paint_path(p, col);
                }
            },
        )
        .size(px(16.))
        .into_any_element(),
    }
}

fn fill_glyph(style: FillStyle, col: Hsla) -> AnyElement {
    match style {
        FillStyle::Solid => div().size(px(14.)).rounded(px(3.)).bg(col).into_any_element(),
        FillStyle::Blur => Icon::new(IconName::Droplet).size(px(16.)).text_color(col).into_any_element(),
        FillStyle::Dim => div().size(px(14.)).rounded(px(3.)).bg(hsla(0., 0., 0., 0.55)).border_2().border_color(col).into_any_element(),
    }
}

#[allow(clippy::too_many_arguments)]
fn icon_btn_sz(id: impl Into<ElementId>, icon: IconName, tip: SharedString, on: bool, enabled: bool, sz: f32, c: &Colors, action: BarAction, cx: &mut Context<AnnotBarView>) -> impl IntoElement {
    let (accent, on_accent, hover, pressed) = (c.accent, c.on_accent, c.hover, c.pressed);
    h_flex()
        .id(id)
        .size(px(sz))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .when(enabled, |d| d.cursor_pointer())
        .when(!enabled, |d| d.opacity(0.35))
        .when(on, move |d| d.bg(accent).text_color(on_accent))
        .when(!on && enabled, move |d| d.hover(move |s| s.bg(hover)).active(move |s| s.bg(pressed)))
        .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx))
        .child(Icon::new(icon).size(px(16.)))
        .when(enabled, |d| d.on_click(cx.listener(move |_, _, _, cx| cx.defer(move |cx| super::annot_do(action, cx)))))
}

#[allow(clippy::too_many_arguments)]
fn wheel_icon_btn(
    id: impl Into<ElementId>,
    glyph: AnyElement,
    tip: SharedString,
    on: bool,
    c: &Colors,
    on_click_action: BarAction,
    on_wheel_fn: impl Fn(f32) -> BarAction + 'static,
    cx: &mut Context<AnnotBarView>,
) -> impl IntoElement {
    let (accent, on_accent, hover, pressed) = (c.accent, c.on_accent, c.hover, c.pressed);
    h_flex()
        .id(id)
        .size(px(28.))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .cursor_pointer()
        .when(on, move |d| d.bg(accent).text_color(on_accent))
        .when(!on, move |d| d.hover(move |s| s.bg(hover)))
        .active(move |s| s.bg(pressed))
        .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx))
        .child(glyph)
        .on_click(cx.listener(move |_, _, _, cx| cx.defer(move |cx| super::annot_do(on_click_action, cx))))
        .on_scroll(cx.listener(move |this, ev: &ScrollEvent, _, cx| {
            if let Some(dir) = this.consume_pill_wheel(ev) {
                let act = if ev.modifiers.control {
                    BarAction::AdjustOpacity(if dir > 0.0 { 0.05 } else { -0.05 })
                } else {
                    on_wheel_fn(dir)
                };
                cx.defer(move |cx| super::annot_do_wheel(act, cx));
            }
        }))
}

/// A button of 32 x 32 with an icon.
#[allow(dead_code, clippy::too_many_arguments)]
fn icon_button(id: impl Into<ElementId>, icon: IconName, tip: SharedString, on: bool, enabled: bool, c: &Colors, action: BarAction, cx: &mut Context<AnnotBarView>) -> impl IntoElement {
    icon_btn_sz(id, icon, tip, on, enabled, 28., c, action, cx)
}

/// A round colour swatch.
fn swatch(id: impl Into<ElementId>, color: Hsla, rgb: Color, active: bool, tip: SharedString, c: &Colors, cx: &mut Context<AnnotBarView>) -> impl IntoElement {
    let (accent, line) = (c.accent, c.separator);
    let show_tip = !tip.is_empty();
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
        .when(show_tip, move |d| d.tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx)))
        .child(div().size(px(16.)).rounded_full().bg(color).border_1().border_color(line))
        .on_click(cx.listener(move |_, _, _, cx| cx.defer(move |cx| super::annot_do(BarAction::Colour(rgb), cx))))
}

fn sep(c: &Colors) -> impl IntoElement {
    div().w(px(1.)).h(px(22.)).mx(px(4.)).flex_shrink_0().bg(c.separator)
}

fn style_pill(
    id: impl Into<ElementId>,
    label: SharedString,
    tip: SharedString,
    c: &Colors,
    on_click_action: BarAction,
    on_wheel_fn: impl Fn(f32) -> BarAction + 'static,
    cx: &mut Context<AnnotBarView>,
) -> impl IntoElement {
    let (hover, pressed, line, bg) = (c.hover, c.pressed, c.separator, c.hover);
    h_flex()
        .id(id)
        .h(px(28.))
        .px(px(8.))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .bg(bg)
        .border_1()
        .border_color(line)
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .active(move |s| s.bg(pressed))
        .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx))
        .child(label)
        .on_click(cx.listener(move |_, _, _, cx| cx.defer(move |cx| super::annot_do(on_click_action, cx))))
        .on_scroll(cx.listener(move |this, ev: &ScrollEvent, _, cx| {
            if let Some(dir) = this.consume_pill_wheel(ev) {
                let act = if ev.modifiers.control {
                    BarAction::AdjustOpacity(if dir > 0.0 { 0.05 } else { -0.05 })
                } else {
                    on_wheel_fn(dir)
                };
                cx.defer(move |cx| super::annot_do_wheel(act, cx));
            }
        }))
}

fn style_pill_active(
    id: impl Into<ElementId>,
    label: SharedString,
    tip: SharedString,
    active: bool,
    c: &Colors,
    on_click_action: BarAction,
    on_wheel_fn: impl Fn(f32) -> BarAction + 'static,
    cx: &mut Context<AnnotBarView>,
) -> impl IntoElement {
    let (hover, pressed, line, accent, on_accent) = (c.hover, c.pressed, c.separator, c.accent, c.on_accent);
    h_flex()
        .id(id)
        .h(px(28.))
        .px(px(7.))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .border_1()
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .cursor_pointer()
        .when(active, move |d| d.bg(accent).border_color(accent).text_color(on_accent))
        .when(!active, move |d| d.bg(hover).border_color(line).hover(move |s| s.bg(pressed)))
        .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx))
        .child(label)
        .on_click(cx.listener(move |_, _, _, cx| cx.defer(move |cx| super::annot_do(on_click_action, cx))))
        .on_scroll(cx.listener(move |this, ev: &ScrollEvent, _, cx| {
            if let Some(dir) = this.consume_pill_wheel(ev) {
                let act = if ev.modifiers.control {
                    BarAction::AdjustOpacity(if dir > 0.0 { 0.05 } else { -0.05 })
                } else {
                    on_wheel_fn(dir)
                };
                cx.defer(move |cx| super::annot_do_wheel(act, cx));
            }
        }))
}

impl Render for AnnotBarView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (look, surface) = bar::look_of(cx);
        let c = Colors::of(&look);
        let fill = self.popup.fill(&look, surface);
        let (
            tool,
            color,
            picked_colors,
            size,
            censor_mode,
            stroke_style,
            shape_kind,
            dash_scale,
            has_copied_format,
            arrow_head,
            line_head,
            arrow_text_align,
            font,
            rect_radius_px,
            text_radius_px,
            step_radius_px,
            text_boxed,
            fill_style,
            color_target,
            step_shape,
            step_seq,
            connect_steps,
            connect_head,
            connect_style,
            border_width_px,
            border_style,
            cursor_style,
            shadow,
            has_tail,
            can_undo,
            can_redo,
        ) = {
            let st = self.state.read(cx);
            match st.annot.as_ref() {
                Some(a) => {
                    let u = if a.doc.unit.is_finite() && a.doc.unit > 0.0 { a.doc.unit } else { 1.0 };
                    let tail_on = a.doc.selected.and_then(|id| a.doc.item(id)).is_some_and(|i| {
                        matches!(
                            i.kind,
                            crate::annot::model::Kind::Number { arrow: Some(_), .. } | crate::annot::model::Kind::Text { tail: Some(_), .. }
                        )
                    });
                    (
                        a.doc.tool,
                        a.doc.color,
                        a.doc.picked_colors.clone(),
                        a.doc.size,
                        a.doc.censor,
                        a.doc.stroke_style,
                        a.doc.shape_kind,
                        a.doc.dash_scale,
                        a.doc.copied_format.is_some(),
                        a.doc.arrow_head,
                        a.doc.line_head,
                        a.doc.arrow_text_align,
                        a.doc.font,
                        (a.doc.rect_radius / u).round() as i32,
                        (a.doc.text_radius / u).round() as i32,
                        (a.doc.step_radius / u).round() as i32,
                        a.doc.text_boxed,
                        a.doc.fill_style,
                        a.doc.color_target,
                        a.doc.step_shape,
                        a.doc.step_seq,
                        a.doc.connect_steps,
                        a.doc.connect_head,
                        a.doc.connect_style,
                        (a.doc.border_width / u).round() as i32,
                        a.doc.border_style,
                        a.doc.cursor_style,
                        a.doc.shadow,
                        tail_on,
                        a.doc.can_undo(),
                        a.doc.can_redo(),
                    )
                }
                None => (
                    Tool::Select,
                    STANDARD[0],
                    Vec::new(),
                    1,
                    CensorMode::Pixelate,
                    StrokeStyle::Solid,
                    ShapeKind::Rect,
                    1.0,
                    false,
                    ArrowEnds::Both,
                    ArrowEnds::None,
                    crate::annot::model::ArrowTextAlign::Horizontal,
                    FontFamily::Sans,
                    0,
                    8,
                    6,
                    false,
                    FillStyle::Solid,
                    ColorTarget::Primary,
                    StepShape::Circle,
                    StepSeq::Digits,
                    false,
                    ArrowEnds::End,
                    StrokeStyle::Dash,
                    0,
                    StrokeStyle::Solid,
                    CursorStyle::Arrow,
                    false,
                    false,
                    false,
                    false,
                ),
            }
        };
        let accent_rgb = {
            let r: Rgba = c.accent.into();
            Color((r.r * 255.0).round() as u8, (r.g * 255.0).round() as u8, (r.b * 255.0).round() as u8)
        };

        let mut tools = h_flex().w(px(COL1_W)).flex_shrink_0().gap(px(2.)).items_center();
        for (i, t) in Tool::TOOLBAR.into_iter().enumerate() {
            let active = if t == Tool::Line { tool == Tool::Line || tool == Tool::Arrow } else { t == tool };
            let glyph_col = if active { c.on_accent } else { c.text };
            if t == Tool::Line {
                let (hover, pressed, accent, on_accent) = (c.hover, c.pressed, c.accent, c.on_accent);
                let icon_el = if tool == Tool::Arrow {
                    arrow_text_glyph(glyph_col)
                } else {
                    Icon::new(IconName::Minus).size(px(16.)).text_color(glyph_col).into_any_element()
                };
                let tip = if tool == Tool::Arrow { "Arrow with text (AA, hold to switch)" } else { "Line (A, AA for arrow with text, hold for options)" };
                let btn = h_flex()
                    .id("annot-tool-line")
                    .size(px(28.))
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .when(active, move |d| d.bg(accent).text_color(on_accent))
                    .when(!active, move |d| d.hover(move |s| s.bg(hover)))
                    .active(move |s| s.bg(pressed))
                    .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip).build(w, cx))
                    .child(icon_el)
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                        this.line_press_gen = this.line_press_gen.wrapping_add(1);
                        let press_gen = this.line_press_gen;
                        cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(std::time::Duration::from_millis(280)).await;
                            let _ = this.update(cx, |this, cx| {
                                if this.line_press_gen == press_gen {
                                    this.line_menu_open = true;
                                    cx.notify();
                                }
                            });
                        })
                        .detach();
                    }))
                    .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| {
                        this.line_press_gen = this.line_press_gen.wrapping_add(1);
                        if !this.line_menu_open {
                            cx.defer(|cx| super::annot_do(BarAction::Tool(Tool::Line), cx));
                        }
                    }));
                tools = tools.child(btn);
            } else if t == Tool::Rect {
                let (hover, pressed, accent, on_accent) = (c.hover, c.pressed, c.accent, c.on_accent);
                let tip = format!("Shape: {} (R cycles shape)", shape_kind.label());
                tools = tools.child(
                    h_flex()
                        .id(("annot-tool", i))
                        .size(px(28.))
                        .flex_shrink_0()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .cursor_pointer()
                        .when(active, move |d| d.bg(accent).text_color(on_accent))
                        .when(!active, move |d| d.hover(move |s| s.bg(hover)))
                        .active(move |s| s.bg(pressed))
                        .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx))
                        .child(shape_glyph(shape_kind, glyph_col))
                        .on_click(cx.listener(|_, _, _, cx| cx.defer(|cx| super::annot_do(BarAction::Tool(Tool::Rect), cx)))),
                );
            } else if t == Tool::Number {
                let (hover, pressed, accent, on_accent) = (c.hover, c.pressed, c.accent, c.on_accent);
                let tip = format!("Step badge: {} (S, double-click badge to edit)", step_seq.label());
                tools = tools.child(
                    h_flex()
                        .id(("annot-tool", i))
                        .size(px(28.))
                        .flex_shrink_0()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .cursor_pointer()
                        .when(active, move |d| d.bg(accent).text_color(on_accent))
                        .when(!active, move |d| d.hover(move |s| s.bg(hover)))
                        .active(move |s| s.bg(pressed))
                        .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx))
                        .child(step_seq_glyph(step_seq, glyph_col))
                        .on_click(cx.listener(|_, _, _, cx| cx.defer(|cx| super::annot_do(BarAction::Tool(Tool::Number), cx)))),
                );
            } else {
                tools = tools.child(icon_btn_sz(("annot-tool", i), tool_icon(t), text::tool_tip(t).into(), active, true, 28., &c, BarAction::Tool(t), cx));
            }
        }

        let (censor_radius_px, pen_head, pen_smooth, rect_sides, rect_fill, text_frame, arrow_scale, arrow_shape, line_shape, pen_shape, curve_mode, line_has_nodes, connect_shape, connect_width_px, connect_arrow_scale, connect_dash_scale, shadow_blur_px, shadow_opacity_pct) = {
            let st = self.state.read(cx);
            st.annot
                .as_ref()
                .map(|a| {
                    let u = if a.doc.unit.is_finite() && a.doc.unit > 0.0 { a.doc.unit } else { 1.0 };
                    let has_nodes = a.doc.selected.and_then(|id| a.doc.item(id)).is_some_and(|i| matches!(&i.kind, crate::annot::model::Kind::Line { nodes, .. } if !nodes.is_empty()));
                    (
                        (a.doc.censor_radius / u).round() as i32,
                        a.doc.pen_head,
                        a.doc.pen_smooth,
                        a.doc.active_rect_sides(),
                        a.doc.rect_fill,
                        a.doc.text_frame,
                        a.doc.arrow_scale,
                        a.doc.arrow_shape,
                        a.doc.line_shape,
                        a.doc.pen_shape,
                        a.doc.curve_mode,
                        has_nodes,
                        a.doc.connect_shape,
                        (a.doc.connect_width / u).round() as i32,
                        a.doc.connect_arrow_scale,
                        a.doc.connect_dash_scale,
                        (a.doc.shadow_blur / u).round() as i32,
                        (a.doc.shadow_opacity * 100.0).round() as i32,
                    )
                })
                .unwrap_or((0, ArrowEnds::None, 2, 6, None, crate::annot::model::TextFrame::Plain, 1.0, ArrowShape::Filled, ArrowShape::Filled, ArrowShape::Filled, CurveMode::CatmullRom, false, ArrowShape::Filled, 2, 1.0, 1.0, 8, 38))
        };
        let text_has_box = text_frame.is_boxed() || text_boxed || has_tail;
        let has_box_opts = tool == Tool::Number || (tool == Tool::Text && text_has_box);
        let active_stroke = if has_box_opts { border_style } else { stroke_style };
        let has_dash_adv = matches!(tool, Tool::Line | Tool::Arrow | Tool::Rect | Tool::Ellipse | Tool::Pencil | Tool::Text | Tool::Number)
            && active_stroke != StrokeStyle::Solid;
        let has_arrow_head = match tool {
            Tool::Line => line_head != ArrowEnds::None,
            Tool::Arrow => arrow_head != ArrowEnds::None,
            Tool::Pencil => pen_head != ArrowEnds::None,
            _ => false,
        };
        let has_border_adv = has_box_opts;
        let has_adv = has_dash_adv || has_border_adv || has_arrow_head;
        // Auto-open advanced controls immediately when switching to non-solid strokes or arrow heads.
        let adv_on = has_dash_adv || has_arrow_head || (self.show_advanced && has_adv);

        let mut spec = h_flex().flex_shrink_0().gap(px(2.)).items_center();
        if self.line_menu_open {
            let (hover, pressed, line, accent, on_accent) = (c.hover, c.pressed, c.separator, c.accent, c.on_accent);
            let pill = |id: &'static str, lbl: &'static str, tip: &'static str, act: Tool, is_on: bool, cx: &mut Context<AnnotBarView>| {
                h_flex()
                    .id(id)
                    .h(px(26.))
                    .px(px(7.))
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .border_1()
                    .text_size(px(11.))
                    .font_weight(FontWeight::MEDIUM)
                    .cursor_pointer()
                    .when(is_on, move |d| d.bg(accent).border_color(accent).text_color(on_accent))
                    .when(!is_on, move |d| d.bg(hover).border_color(line).hover(move |s| s.bg(pressed)))
                    .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip).build(w, cx))
                    .child(lbl)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.line_menu_open = false;
                        cx.defer(move |cx| super::annot_do(BarAction::Tool(act), cx));
                        cx.notify();
                    }))
            };
            spec = spec
                .child(pill("annot-pick-line", "Line", "Switch to plain line (A)", Tool::Line, tool == Tool::Line, cx))
                .child(pill("annot-pick-arrow", "Arrow+T", "Switch to arrow with text (AA)", Tool::Arrow, tool == Tool::Arrow, cx))
                .child(
                    h_flex()
                        .id("annot-line-menu-close")
                        .size(px(28.))
                        .flex_shrink_0()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .child(Icon::new(IconName::X).size(px(16.)).text_color(c.text))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.line_menu_open = false;
                            cx.notify();
                        })),
                );
        }
        match tool {
            Tool::FormatPainter => {
                let (icon, tip) = if has_copied_format { (IconName::PaintBucket, "Apply copied style to object") } else { (IconName::Pipette, "Copy style from object") };
                spec = spec.child(icon_btn_sz("annot-painter-state", icon, tip.into(), has_copied_format, true, 28., &c, BarAction::Tool(Tool::FormatPainter), cx));
            }
            Tool::Censor => {
                for (i, m) in [CensorMode::Pixelate, CensorMode::Blur, CensorMode::Solid].into_iter().enumerate() {
                    let icon_col = if m == censor_mode { c.on_accent } else { c.text };
                    let tip = format!("{} (scroll: strength, Ctrl+scroll: opacity)", text::censor_name(m));
                    spec = spec.child(wheel_icon_btn(("annot-censor", i), Icon::new(censor_icon(m)).size(px(16.)).text_color(icon_col).into_any_element(), tip.into(), m == censor_mode, &c, BarAction::Censor(m), BarAction::StepCensorStrength, cx));
                }
            }
            Tool::Rect => {
                spec = spec
                    .when(shape_kind.has_sides(), |d| {
                        d.child(style_pill_active("annot-shape-sides", format!("{rect_sides}").into(), "Sides or star points (3-10, click or scroll)".into(), true, &c, BarAction::StepShapeSides(1), |dir| BarAction::StepShapeSides(if dir > 0.0 { 1 } else { -1 }), cx))
                    })
                    .child(wheel_icon_btn("annot-rect-fill", rect_fill_glyph(rect_fill, if rect_fill.is_some() { c.on_accent } else { c.text }), format!("Inside fill: {} (click or scroll)", rect_fill_name(rect_fill)).into(), rect_fill.is_some(), &c, BarAction::CycleRectFill(1), |dir| BarAction::CycleRectFill(if dir > 0.0 { 1 } else { -1 }), cx))
                    .child(wheel_icon_btn("annot-stroke-style", stroke_glyph(stroke_style, c.text), format!("Line style: {} (click or scroll)", stroke_style.label()).into(), false, &c, BarAction::CycleStrokeStyle(1), |d| BarAction::CycleStrokeStyle(if d > 0.0 { 1 } else { -1 }), cx));
            }
            Tool::Ellipse => {
                spec = spec.child(wheel_icon_btn("annot-stroke-style", stroke_glyph(stroke_style, c.text), format!("Line style: {} (click or scroll)", stroke_style.label()).into(), false, &c, BarAction::CycleStrokeStyle(1), |d| BarAction::CycleStrokeStyle(if d > 0.0 { 1 } else { -1 }), cx));
            }
            Tool::Line => {
                spec = spec
                    .child(wheel_icon_btn("annot-line-head", head_glyph(line_head, c.text), format!("Arrow ends: {} (click or Ctrl+wheel)", line_head.label()).into(), line_head != ArrowEnds::None, &c, BarAction::CycleArrowHead(1), |d| BarAction::CycleArrowHead(if d > 0.0 { 1 } else { -1 }), cx))
                    .when(line_head != ArrowEnds::None, |d| {
                        d.child(wheel_icon_btn("annot-line-shape", head_shape_glyph(line_shape, c.text), format!("Arrow shape: {} (click or Shift+wheel)", line_shape.label()).into(), false, &c, BarAction::CycleArrowShape(1), |dir| BarAction::CycleArrowShape(if dir > 0.0 { 1 } else { -1 }), cx))
                    })
                    .when(line_has_nodes, |d| {
                        d.child(wheel_icon_btn("annot-curve-mode", curve_mode_glyph(curve_mode, c.text), format!("Curve mode: {} (click or Ctrl+wheel on node)", curve_mode.label()).into(), false, &c, BarAction::CycleCurveMode(1), |dir| BarAction::CycleCurveMode(if dir > 0.0 { 1 } else { -1 }), cx))
                    })
                    .child(wheel_icon_btn("annot-stroke-style", stroke_glyph(stroke_style, c.text), format!("Line style: {} (click or scroll)", stroke_style.label()).into(), false, &c, BarAction::CycleStrokeStyle(1), |d| BarAction::CycleStrokeStyle(if d > 0.0 { 1 } else { -1 }), cx));
            }
            Tool::Arrow => {
                let along = arrow_text_align == crate::annot::model::ArrowTextAlign::AlongArrow;
                spec = spec
                    .child(wheel_icon_btn("annot-arrow-head", head_glyph(arrow_head, c.text), format!("Arrow ends: {} (click or scroll)", arrow_head.label()).into(), arrow_head != ArrowEnds::None, &c, BarAction::CycleArrowHead(1), |d| BarAction::CycleArrowHead(if d > 0.0 { 1 } else { -1 }), cx))
                    .when(arrow_head != ArrowEnds::None, |d| {
                        d.child(wheel_icon_btn("annot-arrow-shape", head_shape_glyph(arrow_shape, c.text), format!("Arrow shape: {} (click or Shift+wheel)", arrow_shape.label()).into(), false, &c, BarAction::CycleArrowShape(1), |dir| BarAction::CycleArrowShape(if dir > 0.0 { 1 } else { -1 }), cx))
                    })
                    .child(wheel_icon_btn("annot-stroke-style", stroke_glyph(stroke_style, c.text), format!("Line style: {} (click or scroll)", stroke_style.label()).into(), false, &c, BarAction::CycleStrokeStyle(1), |d| BarAction::CycleStrokeStyle(if d > 0.0 { 1 } else { -1 }), cx))
                    .child(wheel_icon_btn("annot-arrow-align", arrow_align_glyph(along, if along { c.on_accent } else { c.text }), "Toggle label alignment: horizontal or along arrow".into(), along, &c, BarAction::ToggleArrowTextAlign, |_| BarAction::ToggleArrowTextAlign, cx));
            }
            Tool::Pencil => {
                spec = spec
                    .child(wheel_icon_btn("annot-pen-head", head_glyph(pen_head, c.text), format!("Pencil arrow ends: {} (click or scroll)", pen_head.label()).into(), pen_head != ArrowEnds::None, &c, BarAction::CycleArrowHead(1), |d| BarAction::CycleArrowHead(if d > 0.0 { 1 } else { -1 }), cx))
                    .when(pen_head != ArrowEnds::None, |d| {
                        d.child(wheel_icon_btn("annot-pen-shape", head_shape_glyph(pen_shape, c.text), format!("Pencil arrow shape: {} (click or scroll)", pen_shape.label()).into(), false, &c, BarAction::CycleArrowShape(1), |dir| BarAction::CycleArrowShape(if dir > 0.0 { 1 } else { -1 }), cx))
                    })
                    .child(wheel_icon_btn("annot-stroke-style", stroke_glyph(stroke_style, c.text), format!("Pencil line style: {} (click or scroll)", stroke_style.label()).into(), false, &c, BarAction::CycleStrokeStyle(1), |d| BarAction::CycleStrokeStyle(if d > 0.0 { 1 } else { -1 }), cx))
                    .child(wheel_icon_btn("annot-pen-smooth", pen_smooth_glyph(pen_smooth, if pen_smooth > 0 { c.on_accent } else { c.text }), format!("Smoothness: {pen_smooth}/5 (Ctrl+wheel or hold end of stroke)").into(), pen_smooth > 0, &c, BarAction::StepPenSmooth(1), |d| BarAction::StepPenSmooth(if d > 0.0 { 1 } else { -1 }), cx));
            }
            Tool::Number => {
                spec = spec
                    .child(wheel_icon_btn("annot-step-seq", step_seq_glyph(step_seq, if step_seq != StepSeq::Digits { c.on_accent } else { c.text }), format!("Sequence: {} (click to cycle 123/ABC/abc)", step_seq.label()).into(), step_seq != StepSeq::Digits, &c, BarAction::ToggleStepSeq, |_| BarAction::ToggleStepSeq, cx))
                    .child(wheel_icon_btn("annot-step-shape", step_shape_glyph(step_shape, c.text), format!("Badge shape: {} (Ctrl+wheel)", step_shape.label()).into(), false, &c, BarAction::CycleStepShape(1), |d| BarAction::CycleStepShape(if d > 0.0 { 1 } else { -1 }), cx))
                    .child(wheel_icon_btn("annot-connect-steps", Icon::new(IconName::ArrowUpRight).size(px(16.)).text_color(if connect_steps { c.on_accent } else { c.text }).into_any_element(), text::number_connect_tip().into(), connect_steps, &c, BarAction::ToggleConnectSteps, |_| BarAction::ToggleConnectSteps, cx))
                    .when(connect_steps, |d| {
                        d.child(wheel_icon_btn("annot-connect-width", div().w(px(12.)).h(px((connect_width_px as f32).clamp(1.5, 6.0))).rounded_full().bg(c.text).into_any_element(), format!("Connector width: {connect_width_px}px (scroll or click)").into(), false, &c, BarAction::StepConnectWidth(1.0), BarAction::StepConnectWidth, cx))
                            .child(wheel_icon_btn("annot-connect-head", head_glyph(connect_head, c.text), format!("Connector ends: {} (click or scroll)", connect_head.label()).into(), connect_head != ArrowEnds::None, &c, BarAction::CycleConnectHead(1), |dir| BarAction::CycleConnectHead(if dir > 0.0 { 1 } else { -1 }), cx))
                            .when(connect_head != ArrowEnds::None, |d| {
                                d.child(wheel_icon_btn("annot-connect-shape", head_shape_glyph(connect_shape, c.text), format!("Connector shape: {} (click or scroll)", connect_shape.label()).into(), false, &c, BarAction::CycleConnectShape(1), |dir| BarAction::CycleConnectShape(if dir > 0.0 { 1 } else { -1 }), cx))
                                    .child(wheel_icon_btn("annot-connect-arrow-scale", dots_scale_glyph(c.text), format!("Connector head scale: {:.1}× (scroll)", connect_arrow_scale).into(), false, &c, BarAction::StepConnectArrowScale(0.25), BarAction::StepConnectArrowScale, cx))
                            })
                            .child(wheel_icon_btn("annot-connect-style", stroke_glyph(connect_style, c.text), format!("Connector line style: {} (click or scroll)", connect_style.label()).into(), false, &c, BarAction::CycleConnectStyle(1), |dir| BarAction::CycleConnectStyle(if dir > 0.0 { 1 } else { -1 }), cx))
                            .when(connect_style != StrokeStyle::Solid, |d| {
                                d.child(wheel_icon_btn("annot-connect-dash-scale", dash_scale_glyph(c.text), format!("Connector dash scale: {:.1}× (scroll)", connect_dash_scale).into(), false, &c, BarAction::StepConnectDashScale(0.25), BarAction::StepConnectDashScale, cx))
                            })
                    });
            }
            Tool::Text => {
                spec = spec
                    .child(wheel_icon_btn("annot-text-frame", text_frame_glyph(text_frame, if text_has_box { c.on_accent } else { c.text }), format!("Text frame: {} (click or scroll)", text_frame.label()).into(), text_has_box, &c, BarAction::CycleTextFrame(1), |d| BarAction::CycleTextFrame(if d > 0.0 { 1 } else { -1 }), cx))
                    .when(text_has_box, |d| {
                        d.child(wheel_icon_btn("annot-text-tail", tail_glyph(if has_tail { c.on_accent } else { c.text }), "Toggle draggable callout tail".into(), has_tail, &c, BarAction::ToggleTail, |_| BarAction::ToggleTail, cx))
                    });
            }
            Tool::Cursor => {
                spec = spec.child(wheel_icon_btn("annot-cursor-style", cursor_style_glyph(cursor_style, c.text), format!("Cursor: {} (click or Shift+wheel)", cursor_style.label()).into(), false, &c, BarAction::CycleCursorStyle(1), |d| BarAction::CycleCursorStyle(if d > 0.0 { 1 } else { -1 }), cx));
            }
            _ => {}
        }
        if adv_on {
            if has_border_adv && self.show_advanced {
                spec = spec
                    .child(style_pill_active("annot-border-w", format!("B{border_width_px}").into(), "Border thickness in pixels (click or scroll)".into(), border_width_px > 0, &c, BarAction::StepBorderWidth(1), |d| BarAction::StepBorderWidth(if d > 0.0 { 1 } else { -1 }), cx))
                    .child(wheel_icon_btn("annot-border-style", stroke_glyph(border_style, c.text), format!("Border line style: {} (click or scroll)", border_style.label()).into(), false, &c, BarAction::CycleBorderStyle(1), |d| BarAction::CycleBorderStyle(if d > 0.0 { 1 } else { -1 }), cx));
            }
            if has_arrow_head {
                let as_tip = format!("Arrow head scale: {:.1}× (scroll or click)", if arrow_scale.is_finite() { arrow_scale } else { 1.0 });
                spec = spec.child(wheel_icon_btn("annot-arrow-scale", dots_scale_glyph(c.text), as_tip.into(), false, &c, BarAction::StepArrowScale(1.0), BarAction::StepArrowScale, cx));
            }
            if has_dash_adv {
                let ds_tip = format!("Dash/dot spacing scale: {:.1}× (scroll or click)", if dash_scale.is_finite() { dash_scale } else { 1.0 });
                spec = spec.child(wheel_icon_btn("annot-dash-scale", dash_scale_glyph(c.text), ds_tip.into(), false, &c, BarAction::StepDashScale(1.0), BarAction::StepDashScale, cx));
            }
        }

        // 11 default swatches (1 Accent + 10 Standard) aligned pixel-for-pixel under the 11 tool icons (28px slot + 2px gap = 328px).
        let mut colours = h_flex().w(px(COL1_W)).flex_shrink_0().gap(px(2.)).items_center();
        colours = colours.child(h_flex().w(px(28.)).flex_shrink_0().justify_center().child(swatch("annot-accent", c.accent, accent_rgb, color == accent_rgb, text::accent_colour().into(), &c, cx)));
        for (i, s) in STANDARD.into_iter().enumerate() {
            colours = colours.child(h_flex().w(px(28.)).flex_shrink_0().justify_center().child(swatch(("annot-colour", i), hsla_of(s, 1.0), s, color == s, "".into(), &c, cx)));
        }

        let mut shared = h_flex().flex_shrink_0().gap(px(2.)).items_center();
        if tool == Tool::Arrow || has_box_opts {
            let tgt_tip = format!("Color target: {} (click to cycle)", color_target.label(tool == Tool::Arrow));
            let tgt_col = if color_target != ColorTarget::Primary { c.on_accent } else { c.text };
            shared = shared.child(wheel_icon_btn("annot-color-target", color_target_glyph(color_target, tool == Tool::Arrow, tgt_col), tgt_tip.into(), color_target != ColorTarget::Primary, &c, BarAction::CycleColorTarget, |_| BarAction::CycleColorTarget, cx));
        }
        let sh_col = if shadow { c.on_accent } else { c.text };
        let sh_tip = format!("Drop shadow (blur {shadow_blur_px}px, {shadow_opacity_pct}% — scroll: blur, Ctrl+scroll: opacity)");
        let (accent, on_accent, hover, pressed) = (c.accent, c.on_accent, c.hover, c.pressed);
        shared = shared.child(
            h_flex()
                .id("annot-shadow")
                .size(px(28.))
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .cursor_pointer()
                .when(shadow, move |d| d.bg(accent).text_color(on_accent))
                .when(!shadow, move |d| d.hover(move |s| s.bg(hover)))
                .active(move |s| s.bg(pressed))
                .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(sh_tip.clone()).build(w, cx))
                .child(Icon::new(IconName::Layers2).size(px(16.)).text_color(sh_col))
                .on_click(cx.listener(|_, _, _, cx| cx.defer(|cx| super::annot_do(BarAction::ToggleShadow, cx))))
                .on_scroll(cx.listener(|this, ev: &ScrollEvent, _, cx| {
                    if let Some(dir) = this.consume_pill_wheel(ev) {
                        let act = if ev.modifiers.control {
                            BarAction::StepShadowOpacity(if dir > 0.0 { 0.05 } else { -0.05 })
                        } else {
                            BarAction::StepShadowBlur(if dir > 0.0 { 2.0 } else { -2.0 })
                        };
                        cx.defer(move |cx| super::annot_do_wheel(act, cx));
                    }
                })),
        );
        if has_box_opts {
            shared = shared.child(wheel_icon_btn("annot-fill-style", fill_glyph(fill_style, c.text), format!("Background fill: {} (click or scroll)", fill_style.label()).into(), fill_style != FillStyle::Solid, &c, BarAction::CycleFillStyle(1), |d| BarAction::CycleFillStyle(if d > 0.0 { 1 } else { -1 }), cx));
        }
        if (tool == Tool::Rect && shape_kind.has_corners()) || tool == Tool::Censor || (tool == Tool::Text && text_frame == crate::annot::model::TextFrame::Box) || (tool == Tool::Number && step_shape == StepShape::Square) {
            let r_px = match tool {
                Tool::Rect => rect_radius_px,
                Tool::Censor => censor_radius_px,
                Tool::Text => text_radius_px,
                _ => step_radius_px,
            };
            let rc = if r_px > 0 { c.on_accent } else { c.text };
            shared = shared.child(wheel_icon_btn("annot-rect-radius", radius_glyph(rc), format!("Corner radius: {r_px}px (click or scroll)").into(), r_px > 0, &c, BarAction::CycleRectRadius, BarAction::StepRectRadius, cx));
        }
        if matches!(tool, Tool::Text | Tool::Arrow) {
            shared = shared.child(wheel_icon_btn("annot-font-family", font_glyph(c.text), format!("Font: {} (click or Shift+wheel)", font.label()).into(), false, &c, BarAction::CycleFont(1), |d| BarAction::CycleFont(if d > 0.0 { 1 } else { -1 }), cx));
        }
        if has_border_adv {
            let (hover, pressed, accent, on_accent) = (c.hover, c.pressed, c.accent, c.on_accent);
            shared = shared.child(
                h_flex()
                    .id("annot-adv-toggle")
                    .size(px(28.))
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .text_size(px(13.))
                    .font_weight(FontWeight::BOLD)
                    .cursor_pointer()
                    .when(self.show_advanced, move |d| d.bg(accent).text_color(on_accent))
                    .when(!self.show_advanced, move |d| d.hover(move |s| s.bg(hover)))
                    .active(move |s| s.bg(pressed))
                    .tooltip(|w, cx| gpui_kit::component::tooltip::Tooltip::new("Toggle border options").build(w, cx))
                    .child(dots_glyph(if self.show_advanced { c.on_accent } else { c.text }))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_advanced = !this.show_advanced;
                        cx.notify();
                    })),
            );
        }
        let picked_n = picked_colors.len().min(4);
        if !picked_colors.is_empty() {
            let mut extra = h_flex().flex_shrink_0().gap(px(2.)).items_center().pl(px(4.));
            for (i, pc) in picked_colors.into_iter().take(4).enumerate() {
                extra = extra.child(swatch(("annot-picked", i), hsla_of(pc, 1.0), pc, color == pc, text::picked_colour().into(), &c, cx));
            }
            shared = shared.child(extra);
        }

        // Compute tight logical bar width so both rows fit with zero clipping and minimal empty void.
        let mut shared_count = 1usize; // shadow
        if tool == Tool::Arrow || has_box_opts {
            shared_count += 1;
        }
        if has_box_opts {
            shared_count += 1;
        }
        if (tool == Tool::Rect && shape_kind.has_corners()) || tool == Tool::Censor || (tool == Tool::Text && text_frame == crate::annot::model::TextFrame::Box) || (tool == Tool::Number && step_shape == StepShape::Square) {
            shared_count += 1;
        }
        if matches!(tool, Tool::Text | Tool::Arrow) {
            shared_count += 1;
        }
        if has_border_adv {
            shared_count += 1;
        }
        let row2_extra = (shared_count as f32 * 30.0) - 42.0; // relative to base 590.0
        let mut row1_extra = if self.line_menu_open { 120.0 } else { 0.0 };
        if tool == Tool::Number && connect_steps {
            let mut n_btns = 3.0; // seq, shape, connect toggle
            n_btns += 3.0; // width, head, style
            if connect_head != ArrowEnds::None {
                n_btns += 2.0; // head shape, arrow scale
            }
            if connect_style != StrokeStyle::Solid {
                n_btns += 1.0; // dash scale
            }
            row1_extra += (n_btns - 3.0) * 30.0;
        }
        if has_arrow_head {
            row1_extra += 60.0;
        }
        if has_dash_adv {
            row1_extra += 60.0;
        }
        if has_border_adv && self.show_advanced {
            row1_extra += 76.0;
        }
        let wanted_w = super::plan::annot_bar_width(row2_extra.max(row1_extra), picked_n);
        if (wanted_w - self.last_w).abs() > 2.0 {
            self.last_w = wanted_w;
            cx.defer(move |cx| super::resize_annot_bar(wanted_w, cx));
        }

        let actions = h_flex()
            .flex_shrink_0()
            .gap(px(1.))
            .items_center()
            .child(icon_btn_sz("annot-undo", IconName::Undo2, text::undo().into(), false, can_undo, 28., &c, BarAction::Undo, cx))
            .child(icon_btn_sz("annot-redo", IconName::Redo2, text::redo().into(), false, can_redo, 28., &c, BarAction::Redo, cx))
            .child(icon_btn_sz("annot-save-as", IconName::FolderOpen, text::save_as_tip().into(), false, true, 28., &c, BarAction::SaveAs, cx))
            .child(icon_btn_sz("annot-pin", IconName::Pin, text::pin().into(), false, true, 28., &c, BarAction::Pin, cx))
            .child(icon_btn_sz("annot-ocr", IconName::FileText, text::ocr_tip().into(), false, true, 28., &c, BarAction::Ocr, cx))
            .child(icon_btn_sz("annot-close", IconName::X, text::close_tip().into(), false, true, 28., &c, BarAction::Close, cx));

        let _ = size;
        div()
            .id("annot-bar")
            .size_full()
            .flex()
            .flex_col()
            .justify_center()
            .gap(px(3.))
            .px(px(6.))
            .font_family(super::ui_font(cx))
            .bg(fill)
            .text_color(c.text)
            .text_size(px(12.))
            .child(h_flex().items_center().child(tools).child(sep(&c)).child(spec))
            .child(h_flex().items_center().child(colours).child(sep(&c)).child(shared).child(sep(&c)).child(actions))
    }
}

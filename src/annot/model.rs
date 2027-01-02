//! The annotations of a snip as a model, pure: the vector items with their ids and z-order, the selection of the snip itself, the
//! current tool and style, hit-testing, the handles and the undo history. Nothing here knows about windows, GPUI or pixels of a
//! picture: the overlay draws what this says, and `raster.rs` draws the same items onto the captured pixels for the file.
//!
//! COORDINATES. Everything is in device pixels of the VIRTUAL SCREEN, as `f32` (the rectangle of the snip is whole pixels, the items
//! may sit between them). So an item that was drawn over a 150 % monitor and one over a 100 % monitor are in the same space, and the
//! export is a plain subtraction of the snip's origin. Widths are device pixels too, fixed when the item is made: [`Doc::unit`] is the
//! scale of the monitor the snip began on, and the three sizes of the tool bar are multiples of it, so a stroke looks the same size on
//! the screen it was drawn on and is exactly that many pixels in the file.

use crate::rect::Rect;

pub type PtF = (f32, f32);

/// A rectangle in `f32`, normalised (`l <= r`, `t <= b`) by [`FRect::from_pts`].
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct FRect {
    pub l: f32,
    pub t: f32,
    pub r: f32,
    pub b: f32,
}

impl FRect {
    pub fn from_pts(a: PtF, b: PtF) -> FRect {
        FRect { l: a.0.min(b.0), t: a.1.min(b.1), r: a.0.max(b.0), b: a.1.max(b.1) }
    }
    pub fn of(r: Rect) -> FRect {
        FRect { l: r.left as f32, t: r.top as f32, r: r.right as f32, b: r.bottom as f32 }
    }
    pub fn width(&self) -> f32 {
        self.r - self.l
    }
    pub fn height(&self) -> f32 {
        self.b - self.t
    }
    pub fn contains(&self, p: PtF) -> bool {
        p.0 >= self.l && p.0 <= self.r && p.1 >= self.t && p.1 <= self.b
    }
    pub fn inflate(&self, d: f32) -> FRect {
        FRect { l: self.l - d, t: self.t - d, r: self.r + d, b: self.b + d }
    }
    pub fn translate(&self, d: PtF) -> FRect {
        FRect { l: self.l + d.0, t: self.t + d.1, r: self.r + d.0, b: self.b + d.1 }
    }
    pub fn intersect(&self, o: &FRect) -> Option<FRect> {
        let r = FRect { l: self.l.max(o.l), t: self.t.max(o.t), r: self.r.min(o.r), b: self.b.min(o.b) };
        (r.r > r.l && r.b > r.t).then_some(r)
    }
    pub fn union(&self, o: &FRect) -> FRect {
        FRect { l: self.l.min(o.l), t: self.t.min(o.t), r: self.r.max(o.r), b: self.b.max(o.b) }
    }
    /// The whole pixels that hold it, cut to `limit`.
    pub fn to_rect(self, limit: &Rect) -> Rect {
        Rect::new(self.l.floor() as i32, self.t.floor() as i32, self.r.ceil() as i32, self.b.ceil() as i32).intersect(limit)
    }
}

/// An opaque colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color(pub u8, pub u8, pub u8);

impl Color {
    /// Black or white, whichever reads on this colour (the digit of a numbered marker).
    pub fn contrast(&self) -> Color {
        let lum = 0.299 * f32::from(self.0) + 0.587 * f32::from(self.1) + 0.114 * f32::from(self.2);
        if lum > 150.0 { Color(0, 0, 0) } else { Color(255, 255, 255) }
    }
}

/// The ten standard swatches (the accent comes before them, so 11 default swatches align with the 11 tool icons above; picked colors appear at the right).
pub const STANDARD: [Color; 10] = [
    Color(0xE5, 0x48, 0x4D), // red
    Color(0xF7, 0x6B, 0x15), // orange
    Color(0xFF, 0xC5, 0x3D), // yellow
    Color(0x30, 0xA4, 0x6C), // green
    Color(0x06, 0xB6, 0xD4), // cyan
    Color(0x00, 0x90, 0xFF), // blue
    Color(0x8E, 0x4E, 0xC6), // purple
    Color(0xEC, 0x48, 0x99), // pink
    Color(0x00, 0x00, 0x00), // black
    Color(0xFF, 0xFF, 0xFF), // white
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tool {
    #[default]
    Select,
    Arrow,
    Line,
    Rect,
    Ellipse,
    Text,
    Pencil,
    Marker,
    Number,
    Censor,
    Spotlight,
    Cursor,
    Crop,
    Picker,
    FormatPainter,
}

impl Tool {
    /// All tool variants.
    pub const ALL: [Tool; 15] = [
        Tool::Select,
        Tool::Arrow,
        Tool::Line,
        Tool::Rect,
        Tool::Ellipse,
        Tool::Text,
        Tool::Pencil,
        Tool::Marker,
        Tool::Number,
        Tool::Censor,
        Tool::Spotlight,
        Tool::Cursor,
        Tool::Crop,
        Tool::Picker,
        Tool::FormatPainter,
    ];

    /// Primary toolbar buttons (Arrow = AA, Crop = Space×2, Ellipse merged into Rect, FormatPainter = EE).
    pub const TOOLBAR: [Tool; 11] = [
        Tool::Select,
        Tool::Line,
        Tool::Rect,
        Tool::Text,
        Tool::Pencil,
        Tool::Marker,
        Tool::Number,
        Tool::Censor,
        Tool::Spotlight,
        Tool::Cursor,
        Tool::Picker,
    ];

    /// The single key character that picks it (for compat).
    pub fn letter(self) -> char {
        match self {
            Tool::Select => ' ',
            Tool::Arrow => 'A',
            Tool::Line => 'A',
            Tool::Rect => 'R',
            Tool::Ellipse => 'O',
            Tool::Text => 'T',
            Tool::Pencil => 'P',
            Tool::Marker => 'M',
            Tool::Number => 'S',
            Tool::Censor => 'B',
            Tool::Spotlight => 'H',
            Tool::Cursor => 'K',
            Tool::Crop => 'C',
            Tool::Picker => 'E',
            Tool::FormatPainter => 'E',
        }
    }

    /// Human-readable shortcut hint for tooltips.
    pub fn key_label(self) -> &'static str {
        match self {
            Tool::Select => "Space",
            Tool::Arrow => "AA",
            Tool::Line => "A",
            Tool::Rect => "R",
            Tool::Ellipse => "R",
            Tool::Text => "T",
            Tool::Pencil => "P",
            Tool::Marker => "M",
            Tool::Number => "S",
            Tool::Censor => "B",
            Tool::Spotlight => "H",
            Tool::Cursor => "K",
            Tool::Crop => "Space×2",
            Tool::Picker => "E",
            Tool::FormatPainter => "EE",
        }
    }

    pub fn of_letter(c: char) -> Option<Tool> {
        match c.to_ascii_uppercase() {
            ' ' => Some(Tool::Select),
            'A' => Some(Tool::Line),
            'R' => Some(Tool::Rect),
            'T' => Some(Tool::Text),
            'P' => Some(Tool::Pencil),
            'M' => Some(Tool::Marker),
            'S' => Some(Tool::Number),
            'B' => Some(Tool::Censor),
            'H' => Some(Tool::Spotlight),
            'K' => Some(Tool::Cursor),
            'E' => Some(Tool::Picker),
            _ => None,
        }
    }
}

/// Merged geometric shapes for `Tool::Rect` (`Kind::Rect`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ShapeKind {
    #[default]
    Rect,
    Ellipse,
    Polygon,
    Star,
}

impl ShapeKind {
    pub const ALL: [ShapeKind; 4] = [ShapeKind::Rect, ShapeKind::Ellipse, ShapeKind::Polygon, ShapeKind::Star];
    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|&x| x == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
    pub fn prev(self) -> Self {
        let i = Self::ALL.iter().position(|&x| x == self).unwrap_or(0);
        Self::ALL[(i + Self::ALL.len() - 1) % Self::ALL.len()]
    }
    pub fn label(self) -> &'static str {
        match self {
            ShapeKind::Rect => "Rect",
            ShapeKind::Ellipse => "Circle",
            ShapeKind::Polygon => "Polygon",
            ShapeKind::Star => "Star",
        }
    }
    pub fn has_corners(self) -> bool {
        matches!(self, ShapeKind::Rect | ShapeKind::Polygon | ShapeKind::Star)
    }
    pub fn has_sides(self) -> bool {
        matches!(self, ShapeKind::Polygon | ShapeKind::Star)
    }
}

/// Frame silhouette for `Kind::Text`, including 3 Snapseed-inspired organic speech bubbles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TextFrame {
    #[default]
    Plain,
    Box,
    BubbleRound,
    BubbleCloud,
    BubbleSoft,
}

impl TextFrame {
    pub const ALL: [TextFrame; 5] = [TextFrame::Plain, TextFrame::Box, TextFrame::BubbleRound, TextFrame::BubbleCloud, TextFrame::BubbleSoft];
    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|&x| x == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
    pub fn prev(self) -> Self {
        let i = Self::ALL.iter().position(|&x| x == self).unwrap_or(0);
        Self::ALL[(i + Self::ALL.len() - 1) % Self::ALL.len()]
    }
    pub fn label(self) -> &'static str {
        match self {
            TextFrame::Plain => "Plain",
            TextFrame::Box => "Box",
            TextFrame::BubbleRound => "Round",
            TextFrame::BubbleCloud => "Cloud",
            TextFrame::BubbleSoft => "Soft",
        }
    }
    pub fn is_boxed(self) -> bool {
        self != TextFrame::Plain
    }
    pub fn is_bubble(self) -> bool {
        matches!(self, TextFrame::BubbleRound | TextFrame::BubbleCloud | TextFrame::BubbleSoft)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CensorMode {
    Pixelate,
    #[default]
    Blur,
    Solid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum StrokeStyle {
    #[default]
    Solid,
    Dash,
    Dot,
    DashDot,
}

impl StrokeStyle {
    pub const ALL: [StrokeStyle; 4] = [StrokeStyle::Solid, StrokeStyle::Dash, StrokeStyle::Dot, StrokeStyle::DashDot];
    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|&x| x == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
    pub fn prev(self) -> Self {
        let i = Self::ALL.iter().position(|&x| x == self).unwrap_or(0);
        Self::ALL[(i + Self::ALL.len() - 1) % Self::ALL.len()]
    }
    pub fn label(self) -> &'static str {
        match self {
            StrokeStyle::Solid => "Solid",
            StrokeStyle::Dash => "Dash",
            StrokeStyle::Dot => "Dot",
            StrokeStyle::DashDot => "Dash·Dot",
        }
    }
}

/// Which ends of a Line/Arrow/Pencil/Connector carry arrowheads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ArrowEnds {
    None,
    #[default]
    End,
    Start,
    Both,
}

impl ArrowEnds {
    pub const ALL: [ArrowEnds; 4] = [ArrowEnds::None, ArrowEnds::End, ArrowEnds::Start, ArrowEnds::Both];
    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|&x| x == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
    pub fn prev(self) -> Self {
        let i = Self::ALL.iter().position(|&x| x == self).unwrap_or(0);
        Self::ALL[(i + Self::ALL.len() - 1) % Self::ALL.len()]
    }
    pub fn has_start(self) -> bool {
        matches!(self, ArrowEnds::Start | ArrowEnds::Both)
    }
    pub fn has_end(self) -> bool {
        matches!(self, ArrowEnds::End | ArrowEnds::Both)
    }
    pub fn label(self) -> &'static str {
        match self {
            ArrowEnds::None => "None",
            ArrowEnds::End => "End",
            ArrowEnds::Start => "Start",
            ArrowEnds::Both => "Both",
        }
    }
}

/// Visual shape of an arrowhead (independent from which ends carry one).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ArrowShape {
    #[default]
    Filled,
    Open,
    Dot,
    Diamond,
}

impl ArrowShape {
    pub const ALL: [ArrowShape; 4] = [ArrowShape::Filled, ArrowShape::Open, ArrowShape::Dot, ArrowShape::Diamond];
    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|&x| x == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
    pub fn prev(self) -> Self {
        let i = Self::ALL.iter().position(|&x| x == self).unwrap_or(0);
        Self::ALL[(i + Self::ALL.len() - 1) % Self::ALL.len()]
    }
    pub fn label(self) -> &'static str {
        match self {
            ArrowShape::Filled => "Filled",
            ArrowShape::Open => "Open",
            ArrowShape::Dot => "Dot",
            ArrowShape::Diamond => "Diamond",
        }
    }
}

/// Interpolation mode for curved `Kind::Line` items with intermediate nodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CurveMode {
    #[default]
    CatmullRom,
    Bezier,
    BSpline,
}

impl CurveMode {
    pub const ALL: [CurveMode; 3] = [CurveMode::CatmullRom, CurveMode::Bezier, CurveMode::BSpline];
    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|&x| x == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
    pub fn prev(self) -> Self {
        let i = Self::ALL.iter().position(|&x| x == self).unwrap_or(0);
        Self::ALL[(i + Self::ALL.len() - 1) % Self::ALL.len()]
    }
    pub fn label(self) -> &'static str {
        match self {
            CurveMode::CatmullRom => "Catmull",
            CurveMode::Bezier => "Bezier",
            CurveMode::BSpline => "BSpline",
        }
    }
}

/// Alignment of text attached to an `Arrow`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ArrowTextAlign {
    #[default]
    Horizontal,
    AlongArrow,
}

impl ArrowTextAlign {
    pub fn toggle(self) -> Self {
        match self {
            ArrowTextAlign::Horizontal => ArrowTextAlign::AlongArrow,
            ArrowTextAlign::AlongArrow => ArrowTextAlign::Horizontal,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            ArrowTextAlign::Horizontal => "Horiz",
            ArrowTextAlign::AlongArrow => "Along",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FontFamily {
    #[default]
    Sans,
    Montserrat,
    Dosis,
    Amatic,
    Serif,
    Mono,
}

impl FontFamily {
    pub const ALL: [FontFamily; 6] = [FontFamily::Sans, FontFamily::Montserrat, FontFamily::Dosis, FontFamily::Amatic, FontFamily::Serif, FontFamily::Mono];
    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|&x| x == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
    pub fn prev(self) -> Self {
        let i = Self::ALL.iter().position(|&x| x == self).unwrap_or(0);
        Self::ALL[(i + Self::ALL.len() - 1) % Self::ALL.len()]
    }
    pub fn face(self) -> &'static str {
        match self {
            FontFamily::Sans => "Segoe UI",
            FontFamily::Montserrat => "Montserrat",
            FontFamily::Dosis => "Dosis",
            FontFamily::Amatic => "Amatic SC",
            FontFamily::Serif => "Georgia",
            FontFamily::Mono => "Cascadia Mono",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            FontFamily::Sans => "Sans",
            FontFamily::Montserrat => "Mont",
            FontFamily::Dosis => "Dosis",
            FontFamily::Amatic => "Amatic",
            FontFamily::Serif => "Serif",
            FontFamily::Mono => "Mono",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum StepShape {
    #[default]
    Circle,
    Square,
    Diamond,
    Triangle,
}

impl StepShape {
    pub const ALL: [StepShape; 4] = [StepShape::Circle, StepShape::Square, StepShape::Diamond, StepShape::Triangle];
    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|&x| x == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
    pub fn prev(self) -> Self {
        let i = Self::ALL.iter().position(|&x| x == self).unwrap_or(0);
        Self::ALL[(i + Self::ALL.len() - 1) % Self::ALL.len()]
    }
    pub fn label(self) -> &'static str {
        match self {
            StepShape::Circle => "Circle",
            StepShape::Square => "Square",
            StepShape::Diamond => "Diamond",
            StepShape::Triangle => "Triangle",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum StepSeq {
    #[default]
    Digits,
    Letters,
    AlphaLower,
}

impl StepSeq {
    pub fn toggle(self) -> Self {
        match self {
            StepSeq::Digits => StepSeq::Letters,
            StepSeq::Letters => StepSeq::AlphaLower,
            StepSeq::AlphaLower => StepSeq::Digits,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            StepSeq::Digits => "123",
            StepSeq::Letters => "ABC",
            StepSeq::AlphaLower => "abc",
        }
    }
}

/// Inline text formatting flags for `Kind::Text` (`Ctrl+B/I/U`, `Ctrl+Shift+U`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct TextStyleFlags {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
}

/// Rich text style override over Unicode character range `[start, end)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextSpan {
    pub start: usize,
    pub end: usize,
    pub style: TextStyleFlags,
}

/// Computes normalized effective style runs over `text` (Unicode char indices `[start, end)`),
/// merging adjacent identical runs and dropping empty/out-of-bounds spans.
pub fn effective_text_spans(text: &str, base: TextStyleFlags, spans: &[TextSpan]) -> Vec<TextSpan> {
    let n = text.chars().count();
    if n == 0 {
        return Vec::new();
    }
    let mut styles = vec![base; n];
    for sp in spans {
        let s = sp.start.min(n);
        let e = sp.end.min(n);
        for slot in styles.iter_mut().take(e).skip(s) {
            *slot = sp.style;
        }
    }
    let mut out: Vec<TextSpan> = Vec::new();
    let mut cur_s = 0usize;
    let mut cur_st = styles[0];
    for (i, &st) in styles.iter().enumerate().skip(1) {
        if st != cur_st {
            out.push(TextSpan { start: cur_s, end: i, style: cur_st });
            cur_s = i;
            cur_st = st;
        }
    }
    out.push(TextSpan { start: cur_s, end: n, style: cur_st });
    out
}

/// Converts a char-index range `[start, end)` into UTF-8 byte offsets inside `text`.
pub fn char_range_to_bytes(text: &str, start: usize, end: usize) -> (usize, usize) {
    let mut b_start = text.len();
    let mut b_end = text.len();
    let mut got_s = false;
    for (ci, (bi, _)) in text.char_indices().enumerate() {
        if !got_s && ci >= start {
            b_start = bi;
            got_s = true;
        }
        if ci >= end {
            b_end = bi;
            break;
        }
    }
    if !got_s {
        b_start = text.len();
    }
    (b_start, b_end.max(b_start))
}

/// Format Painter batch-apply group key (`Shift+Click` updates all items sharing the exact shape/kind group).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormatGroupKey {
    Arrow,
    Line,
    Rect(ShapeKind),
    Ellipse,
    Text(bool, TextFrame),
    Pencil,
    Marker,
    Number(StepShape),
    Censor(CensorMode),
    Spotlight,
    Cursor,
}

/// Horizontal text alignment inside `Kind::Text` (`Ctrl+[`, `Ctrl+\`, `Ctrl+]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// Sub-element hovered inside an annotation for Zone-Aware Hover Wheel styling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoverZone {
    ArrowHead,
    Shaft,
    Node,
    TextBody,
    FrameBorder,
    FrameFill,
    Badge,
    Tail,
    Body,
}

/// Background fill style for step badges and boxed text annotations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FillStyle {
    #[default]
    Solid,
    Blur,
    Dim,
}

impl FillStyle {
    pub const ALL: [FillStyle; 3] = [FillStyle::Solid, FillStyle::Blur, FillStyle::Dim];
    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|&x| x == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
    pub fn prev(self) -> Self {
        let i = Self::ALL.iter().position(|&x| x == self).unwrap_or(0);
        Self::ALL[(i + Self::ALL.len() - 1) % Self::ALL.len()]
    }
    pub fn label(self) -> &'static str {
        match self {
            FillStyle::Solid => "Solid",
            FillStyle::Blur => "Blur",
            FillStyle::Dim => "Dim",
        }
    }
}

/// Which color channel a palette swatch click edits for multi-part items.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ColorTarget {
    #[default]
    Primary,
    Text,
    Border,
}

impl ColorTarget {
    pub fn next_for_arrow(self) -> Self {
        match self {
            ColorTarget::Primary => ColorTarget::Text,
            _ => ColorTarget::Primary,
        }
    }
    pub fn next_for_boxed(self) -> Self {
        match self {
            ColorTarget::Primary => ColorTarget::Text,
            ColorTarget::Text => ColorTarget::Border,
            ColorTarget::Border => ColorTarget::Primary,
        }
    }
    pub fn label(self, is_arrow: bool) -> &'static str {
        match self {
            ColorTarget::Primary => if is_arrow { "Line" } else { "Fill" },
            ColorTarget::Text => "Text",
            ColorTarget::Border => "Border",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CursorStyle {
    #[default]
    Arrow,
    Hand,
    Crosshair,
    IBeam,
    Move,
    Wait,
    Help,
    No,
    ResizeNS,
    ResizeEW,
    ResizeNWSE,
}

impl CursorStyle {
    pub const ALL: [CursorStyle; 11] = [
        CursorStyle::Arrow,
        CursorStyle::Hand,
        CursorStyle::Crosshair,
        CursorStyle::IBeam,
        CursorStyle::Move,
        CursorStyle::Wait,
        CursorStyle::Help,
        CursorStyle::No,
        CursorStyle::ResizeNS,
        CursorStyle::ResizeEW,
        CursorStyle::ResizeNWSE,
    ];
    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|&x| x == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
    pub fn prev(self) -> Self {
        let i = Self::ALL.iter().position(|&x| x == self).unwrap_or(0);
        Self::ALL[(i + Self::ALL.len() - 1) % Self::ALL.len()]
    }
    pub fn label(self) -> &'static str {
        match self {
            CursorStyle::Arrow => "Arrow",
            CursorStyle::Hand => "Hand",
            CursorStyle::Crosshair => "Cross",
            CursorStyle::IBeam => "I-Beam",
            CursorStyle::Move => "Move",
            CursorStyle::Wait => "Wait",
            CursorStyle::Help => "Help",
            CursorStyle::No => "No",
            CursorStyle::ResizeNS => "Resize V",
            CursorStyle::ResizeEW => "Resize H",
            CursorStyle::ResizeNWSE => "Resize D",
        }
    }
}

/// Default cursor stamp size matching Windows' actual system cursor size (`SM_CXCURSOR`).
pub fn default_cursor_size(unit: f32) -> f32 {
    let u = if unit.is_finite() && unit > 0.0 { unit } else { 1.0 };
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXCURSOR};
        let px = unsafe { GetSystemMetrics(SM_CXCURSOR) };
        if px > 0 {
            return (px as f32).clamp(16.0, 128.0);
        }
    }
    32.0 * u
}

/// Modifier flags held while scrolling the mouse wheel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WheelMods {
    pub ctrl: bool,
    pub shift: bool,
}

/// Formats a step number as digits (`1, 2, 3...`), uppercase letters (`A, B, ..., Z, AA...`), or lowercase letters (`a, b, ..., z, aa...`).
pub fn format_step(n: u32, seq: StepSeq) -> String {
    match seq {
        StepSeq::Digits => n.to_string(),
        StepSeq::Letters | StepSeq::AlphaLower => {
            if n == 0 {
                return if seq == StepSeq::AlphaLower { "a".to_string() } else { "A".to_string() };
            }
            let base = if seq == StepSeq::AlphaLower { b'a' } else { b'A' };
            let mut v = n;
            let mut chars = Vec::new();
            while v > 0 {
                let rem = (v - 1) % 26;
                chars.push((base + rem as u8) as char);
                v = (v - 1) / 26;
            }
            chars.into_iter().rev().collect()
        }
    }
}

/// Returns the displayed label inside a `Kind::Number` badge (`custom_text` overrides sequence numbering independently).
pub fn step_display_text(n: u32, seq: StepSeq, custom_text: &Option<String>) -> String {
    match custom_text {
        Some(s) if !s.trim().is_empty() => s.clone(),
        _ => format_step(n, seq),
    }
}

/// Measures text extent taking optional `box_width` wrapping and bold/italic flags into account.
pub fn text_extent_styled(text: &str, em: f32, font: FontFamily, style: TextStyleFlags, box_width: Option<f32>) -> (f32, f32) {
    let wrapped = match box_width.filter(|w| w.is_finite() && *w > 0.0) {
        Some(bw) => wrap_text_to_width(text, bw, em, font).join("\n"),
        None => text.to_string(),
    };
    let lines = wrapped.split('\n').count().max(1) as f32;
    let h = lines * em * LINE_HEIGHT;
    let measured = crate::annot::gdi_text::measure_font_styled(&wrapped, em, font.face(), style.bold, style.italic)
        .unwrap_or_else(|| wrapped.split('\n').map(|l| l.chars().count()).max().unwrap_or(0) as f32 * em * 0.55);
    let w = match box_width.filter(|bw| bw.is_finite() && *bw > 0.0) {
        Some(bw) => bw.max(em * 0.5),
        None => measured.max(em * 0.5),
    };
    (w, h)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Arrow {
        a: PtF,
        b: PtF,
        head: ArrowEnds,
        head_shape: ArrowShape,
        arrow_scale: f32,
        style: StrokeStyle,
        dash_scale: f32,
        text: String,
        text_size: f32,
        text_color: Option<Color>,
        font: FontFamily,
        align: ArrowTextAlign,
    },
    Line { a: PtF, b: PtF, nodes: Vec<PtF>, curve: CurveMode, head: ArrowEnds, head_shape: ArrowShape, arrow_scale: f32, style: StrokeStyle, dash_scale: f32 },
    Rect { r: FRect, shape: ShapeKind, sides: u8, radius: f32, style: StrokeStyle, dash_scale: f32, fill: Option<FillStyle> },
    Ellipse { r: FRect, style: StrokeStyle },
    /// `at` is the top-left of the text's box; `ext` its measured size; `tail` is the optional callout tail tip (ShareX/Snapseed-style drag).
    Text {
        at: PtF,
        text: String,
        ext: (f32, f32),
        box_width: Option<f32>,
        box_height: Option<f32>,
        style: TextStyleFlags,
        spans: Vec<TextSpan>,
        align: TextAlign,
        tail: Option<PtF>,
        font: FontFamily,
        boxed: bool,
        frame: TextFrame,
        radius: f32,
        fill: FillStyle,
        text_color: Option<Color>,
        border_color: Option<Color>,
        border_width: f32,
        border_style: StrokeStyle,
        dash_scale: f32,
    },
    Pencil { pts: Vec<PtF>, smooth: u8, style: StrokeStyle, head: ArrowEnds, head_shape: ArrowShape, arrow_scale: f32, dash_scale: f32 },
    Marker(Vec<PtF>),
    Number {
        at: PtF,
        n: u32,
        seq: StepSeq,
        custom_text: Option<String>,
        shape: StepShape,
        radius: f32,
        fill: FillStyle,
        text_color: Option<Color>,
        border_color: Option<Color>,
        border_width: f32,
        border_style: StrokeStyle,
        dash_scale: f32,
        arrow: Option<PtF>,
        label: String,
        label_ext: (f32, f32),
    },
    Censor { r: FRect, mode: CensorMode, radius: f32 },
    Spotlight(FRect),
    Cursor { at: PtF, style: CursorStyle },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: u32,
    pub kind: Kind,
    pub color: Color,
    /// The stroke's width; the text's size (its em in pixels); the numbered marker's radius; the censor's strength unit; the cursor stamp's height. Device px.
    pub width: f32,
    /// Item opacity in `0.10..=1.0`.
    pub opacity: f32,
    /// Whether a soft drop shadow is drawn behind the item.
    pub shadow: bool,
    /// Soft drop shadow opacity in `0.10..=0.85` (default `0.38`).
    pub shadow_opacity: f32,
    /// Soft drop shadow softness/blur spread in px (`0.0..=20.0`, default `8.0`).
    pub shadow_blur: f32,
}

pub const SHADOW_OPACITY_DEFAULT: f32 = 0.38;
pub const SHADOW_BLUR_DEFAULT: f32 = 8.0;

/// Discrete step tables for crisp wheel adjustments (in logical px, scaled by `unit`).
pub const STROKE_STEPS: [f32; 7] = [1.5, 3.0, 5.0, 8.0, 12.0, 18.0, 26.0];
pub const TEXT_STEPS: [f32; 9] = [12.0, 16.0, 20.0, 26.0, 34.0, 44.0, 56.0, 72.0, 92.0];
pub const NUMBER_STEPS: [f32; 6] = [10.0, 14.0, 19.0, 25.0, 33.0, 44.0];
pub const CURSOR_STEPS: [f32; 6] = [20.0, 28.0, 36.0, 48.0, 64.0, 84.0];
pub const BORDER_STEPS: [f32; 5] = [0.0, 1.5, 3.0, 5.0, 8.0];
pub const DIM_ALPHA: f32 = 0.48;
pub const SHADOW_ALPHA: f32 = 0.42;

/// Steps `cur` to the next/previous discrete value in `steps` (scaled by `unit`).
pub fn step_discrete(cur: f32, steps: &[f32], unit: f32, dir: f32) -> f32 {
    if steps.is_empty() || !cur.is_finite() || !unit.is_finite() || unit <= 0.0 || !dir.is_finite() || dir == 0.0 {
        return cur;
    }
    let val = cur / unit;
    let eps = 0.05;
    if dir > 0.0 {
        steps.iter().copied().find(|&s| s > val + eps).unwrap_or(*steps.last().unwrap_or(&val)) * unit
    } else {
        steps.iter().rev().copied().find(|&s| s < val - eps).unwrap_or(steps[0]) * unit
    }
}

/// Stroke widths of the three sizes, in units of [`Doc::unit`] (device px at 100 %).
pub const STROKES: [f32; 3] = [2.5, 4.0, 7.0];
/// The text's em in the three sizes.
pub const TEXT_PX: [f32; 3] = [16.0, 22.0, 32.0];
/// The numbered marker's radius.
pub const NUMBER_R: [f32; 3] = [11.0, 15.0, 21.0];
/// The stroke width of the arrow dragged out of a numbered marker, proportional to its radius.
pub fn number_arrow_width(radius: f32) -> f32 {
    (radius * 0.27).max(2.0)
}
/// The marker (highlighter) is this many times wider than the stroke of the same size, and translucent.
pub const MARKER_FACTOR: f32 = 4.0;
pub const MARKER_ALPHA: f32 = 0.38;
/// How dark a spotlight dims what is outside it.
pub const SPOTLIGHT_DIM: f32 = 0.6;
/// The line height of text, in em.
pub const LINE_HEIGHT: f32 = 1.25;

/// The text's box using a specific font family.
pub fn text_extent_font(text: &str, em: f32, font: FontFamily) -> (f32, f32) {
    let lines = text.split('\n').count().max(1) as f32;
    let h = lines * em * LINE_HEIGHT;
    let w = crate::annot::gdi_text::measure_font(text, em, font.face()).unwrap_or_else(|| text.split('\n').map(|l| l.chars().count()).max().unwrap_or(0) as f32 * em * 0.55);
    (w.max(em * 0.5), h)
}

/// The text's box: the widest line and the lines' height, from the em. The overlay and the export both place text by its top-left, so
/// this only has to be right for the hit-test and the selection box; it is the system font's measure when that is available.
pub fn text_extent(text: &str, em: f32) -> (f32, f32) {
    text_extent_font(text, em, FontFamily::Sans)
}

/// The font size of a numbered marker's optional label, in device px.
pub fn step_label_font(radius: f32) -> f32 {
    (radius * 0.95).max(11.0)
}

/// The unified rounded capsule rect for a numbered marker with a label (or while editing its label).
/// Returns `None` when the marker has no label and is not being edited.
pub fn step_label_pill(at: PtF, radius: f32, label: &str, label_ext: (f32, f32), editing: bool) -> Option<FRect> {
    if label.is_empty() && !editing {
        return None;
    }
    let pad_left = radius * 0.35;
    let pad_right = radius * 0.65;
    let text_w = if label.is_empty() { step_label_font(radius) * 0.6 } else { label_ext.0 };
    Some(FRect {
        l: at.0 - radius,
        t: at.1 - radius,
        r: at.0 + radius + pad_left + text_w + pad_right,
        b: at.1 + radius,
    })
}

/// Solid triangle tail connecting `origin` (disc or callout box center) to `tip` (ShareX-style).
/// Returns `[tip, left_base, right_base]`, or `None` if `origin` and `tip` coincide or are non-finite.
pub fn tail_triangle(origin: PtF, tip: PtF, base_half_width: f32) -> Option<[PtF; 3]> {
    let (dx, dy) = (tip.0 - origin.0, tip.1 - origin.1);
    let len = (dx * dx + dy * dy).sqrt();
    if !len.is_finite() || len <= f32::EPSILON || !base_half_width.is_finite() || base_half_width <= 0.0 {
        return None;
    }
    let (nx, ny) = (-dy / len, dx / len);
    let left = (origin.0 + nx * base_half_width, origin.1 + ny * base_half_width);
    let right = (origin.0 - nx * base_half_width, origin.1 - ny * base_half_width);
    Some([tip, left, right])
}

/// Padded rounded box around a text callout (used when `Kind::Text` has `tail: Some(_)` or `boxed`).
pub fn text_callout_box(at: PtF, ext: (f32, f32), em: f32) -> FRect {
    let pad_x = (em * 0.45).max(8.0);
    let pad_y = (em * 0.30).max(5.0);
    let w = ext.0.max(em * 1.4);
    let h = ext.1.max(em * LINE_HEIGHT);
    FRect { l: at.0 - pad_x, t: at.1 - pad_y, r: at.0 + w + pad_x, b: at.1 + h + pad_y }
}

/// Padded callout box respecting explicit user-resized `box_width` and `box_height`.
pub fn text_callout_box_sized(at: PtF, ext: (f32, f32), box_width: Option<f32>, box_height: Option<f32>, em: f32) -> FRect {
    let pad_x = (em * 0.45).max(8.0);
    let pad_y = (em * 0.30).max(5.0);
    let w = box_width.filter(|v| v.is_finite() && *v > 0.0).map_or(ext.0.max(em * 1.4), |bw| bw.max(24.0));
    let min_h = ext.1.max(em * LINE_HEIGHT);
    let h = box_height.filter(|v| v.is_finite() && *v > 0.0).map_or(min_h, |bh| bh.max(min_h).max(24.0));
    FRect { l: at.0 - pad_x, t: at.1 - pad_y, r: at.0 + w + pad_x, b: at.1 + h + pad_y }
}

/// The rounded rectangle corner radius for a text callout box.
pub fn text_callout_radius(em: f32) -> f32 {
    if !em.is_finite() {
        return 6.0;
    }
    (em * 0.32).clamp(4.0, 12.0)
}

/// Returns the polygon vertices of a `Diamond` or `Triangle` step marker centered at `at`.
pub fn step_shape_points(at: PtF, radius: f32, shape: StepShape) -> Vec<PtF> {
    let r = if radius.is_finite() { radius.max(1.0) } else { 10.0 };
    match shape {
        StepShape::Diamond => vec![(at.0, at.1 - r * 1.18), (at.0 + r * 1.18, at.1), (at.0, at.1 + r * 1.18), (at.0 - r * 1.18, at.1)],
        StepShape::Triangle => vec![(at.0, at.1 - r * 1.2), (at.0 + r * 1.22, at.1 + r * 0.92), (at.0 - r * 1.22, at.1 + r * 0.92)],
        StepShape::Circle | StepShape::Square => vec![],
    }
}

/// Vector polygon(s) and stroke segments for ShareX-style cursor stamps anchored at `at` (hotspot).
pub fn cursor_polygons(at: PtF, size: f32, style: CursorStyle) -> (Vec<Vec<PtF>>, Vec<(PtF, PtF)>) {
    let s = if size.is_finite() { size.clamp(12.0, 128.0) } else { 36.0 };
    let p = |x: f32, y: f32| (at.0 + x * s, at.1 + y * s);
    match style {
        CursorStyle::Arrow => {
            let poly = vec![p(0.0, 0.0), p(0.0, 0.92), p(0.24, 0.68), p(0.42, 1.02), p(0.56, 0.95), p(0.39, 0.61), p(0.70, 0.61)];
            (vec![poly], vec![])
        }
        CursorStyle::Hand => {
            // Simplified crisp pointer hand with raised index finger
            let poly = vec![
                p(0.0, 0.0),
                p(0.11, 0.0),
                p(0.11, 0.42),
                p(0.26, 0.34),
                p(0.38, 0.38),
                p(0.48, 0.42),
                p(0.52, 0.62),
                p(0.44, 0.90),
                p(0.08, 0.90),
                p(-0.14, 0.64),
                p(-0.16, 0.48),
                p(-0.02, 0.52),
                p(-0.02, 0.08),
            ];
            (vec![poly], vec![])
        }
        CursorStyle::Crosshair => (
            vec![],
            vec![(p(-0.45, 0.0), p(-0.12, 0.0)), (p(0.12, 0.0), p(0.45, 0.0)), (p(0.0, -0.45), p(0.0, -0.12)), (p(0.0, 0.12), p(0.0, 0.45))],
        ),
        CursorStyle::IBeam => (
            vec![],
            vec![
                (p(0.0, -0.42), p(0.0, 0.42)),
                (p(-0.20, -0.42), p(0.20, -0.42)),
                (p(-0.20, 0.42), p(0.20, 0.42)),
            ],
        ),
        CursorStyle::Move => {
            let a = 0.14;
            let e = 0.48;
            let polys = vec![
                vec![p(0.0, -e), p(-a, -e + a), p(a, -e + a)],
                vec![p(0.0, e), p(-a, e - a), p(a, e - a)],
                vec![p(-e, 0.0), p(-e + a, -a), p(-e + a, a)],
                vec![p(e, 0.0), p(e - a, -a), p(e - a, a)],
            ];
            (polys, vec![(p(-e + a, 0.0), p(e - a, 0.0)), (p(0.0, -e + a), p(0.0, e - a))])
        }
        CursorStyle::Wait => {
            // Hourglass silhouette
            let polys = vec![
                vec![p(-0.28, -0.44), p(0.28, -0.44), p(0.05, -0.02), p(0.28, 0.44), p(-0.28, 0.44), p(-0.05, -0.02)],
            ];
            (polys, vec![(p(-0.34, -0.44), p(0.34, -0.44)), (p(-0.34, 0.44), p(0.34, 0.44))])
        }
        CursorStyle::Help => {
            let arrow = vec![p(0.0, 0.0), p(0.0, 0.72), p(0.18, 0.54), p(0.32, 0.80), p(0.43, 0.74), p(0.30, 0.48), p(0.54, 0.48)];
            // Small question mark arc next to arrow
            let segs = vec![
                (p(0.56, 0.02), p(0.68, -0.06)),
                (p(0.68, -0.06), p(0.80, 0.02)),
                (p(0.80, 0.02), p(0.70, 0.18)),
                (p(0.70, 0.18), p(0.70, 0.28)),
                (p(0.70, 0.36), p(0.70, 0.39)),
            ];
            (vec![arrow], segs)
        }
        CursorStyle::No => {
            let n = 20usize;
            let r = 0.42f32;
            let mut segs = Vec::with_capacity(n + 1);
            for i in 0..n {
                let a0 = i as f32 / n as f32 * std::f32::consts::TAU;
                let a1 = (i + 1) as f32 / n as f32 * std::f32::consts::TAU;
                segs.push((p(r * a0.cos(), r * a0.sin()), p(r * a1.cos(), r * a1.sin())));
            }
            let d = r * 0.707;
            segs.push((p(-d, -d), p(d, d)));
            (vec![], segs)
        }
        CursorStyle::ResizeNS => {
            let a = 0.16;
            let e = 0.48;
            (vec![vec![p(0.0, -e), p(-a, -e + a), p(a, -e + a)], vec![p(0.0, e), p(-a, e - a), p(a, e - a)]], vec![(p(0.0, -e + a), p(0.0, e - a))])
        }
        CursorStyle::ResizeEW => {
            let a = 0.16;
            let e = 0.48;
            (vec![vec![p(-e, 0.0), p(-e + a, -a), p(-e + a, a)], vec![p(e, 0.0), p(e - a, -a), p(e - a, a)]], vec![(p(-e + a, 0.0), p(e - a, 0.0))])
        }
        CursorStyle::ResizeNWSE => {
            let e = 0.36;
            let a = 0.16;
            (
                vec![vec![p(-e, -e), p(-e + a * 1.4, -e), p(-e, -e + a * 1.4)], vec![p(e, e), p(e - a * 1.4, e), p(e, e - a * 1.4)]],
                vec![(p(-e + 0.08, -e + 0.08), p(e - 0.08, e - 0.08))],
            )
        }
    }
}

/// Curved Snapseed-style speech bubble tail polygon from `origin` to `tip`, draggable freely in 360°.
pub fn curved_tail_points(origin: PtF, tip: PtF, base_half_width: f32) -> Vec<PtF> {
    let (dx, dy) = (tip.0 - origin.0, tip.1 - origin.1);
    let len = (dx * dx + dy * dy).sqrt();
    if !len.is_finite() || len <= f32::EPSILON || !base_half_width.is_finite() || base_half_width <= 0.0 {
        return Vec::new();
    }
    let (nx, ny) = (-dy / len, dx / len);
    let left_base = (origin.0 + nx * base_half_width, origin.1 + ny * base_half_width);
    let right_base = (origin.0 - nx * base_half_width, origin.1 - ny * base_half_width);
    // Gentle organic hook bending toward one perpendicular side.
    let bend = (len * 0.22).min(base_half_width * 1.4);
    let ctrl_l = (
        (left_base.0 + tip.0) * 0.5 + nx * (bend * 0.9),
        (left_base.1 + tip.1) * 0.5 + ny * (bend * 0.9),
    );
    let ctrl_r = (
        (right_base.0 + tip.0) * 0.5 + nx * (bend * 0.35),
        (right_base.1 + tip.1) * 0.5 + ny * (bend * 0.35),
    );
    const SEG: usize = 10;
    let quad_pt = |p0: PtF, c: PtF, p1: PtF, t: f32| -> PtF {
        let u = 1.0 - t;
        (u * u * p0.0 + 2.0 * u * t * c.0 + t * t * p1.0, u * u * p0.1 + 2.0 * u * t * c.1 + t * t * p1.1)
    };
    let mut pts = Vec::with_capacity(SEG * 2 + 1);
    for i in 0..=SEG {
        pts.push(quad_pt(left_base, ctrl_l, tip, i as f32 / SEG as f32));
    }
    for i in 1..=SEG {
        pts.push(quad_pt(tip, ctrl_r, right_base, i as f32 / SEG as f32));
    }
    pts
}

/// Returns the outer arc of `curved_tail_points` outside `mask` so bubble `Dim`/`Blur` borders
/// follow the curved tail silhouette cleanly without drawing a chord inside the bubble.
pub fn curved_tail_outer_arc(mask: &MaskShape, origin: PtF, tip: PtF, base_half_width: f32) -> Vec<PtF> {
    if point_in_mask(tip, mask) {
        return Vec::new();
    }
    curved_tail_points(origin, tip, base_half_width)
        .into_iter()
        .filter(|&pt| !point_in_mask(pt, mask))
        .collect()
}

fn closed_signed_area(pts: &[PtF]) -> f32 {
    let n = pts.len();
    if n < 3 {
        return 0.0;
    }
    let mut area = 0.0f32;
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        area += a.0 * b.1 - b.0 * a.1;
    }
    area * 0.5
}

fn polyline_cum_len(pts: &[PtF]) -> (Vec<f32>, f32) {
    let n = pts.len();
    let mut cum = Vec::with_capacity(n + 1);
    cum.push(0.0);
    let mut total = 0.0f32;
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        let seg = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
        total += if seg.is_finite() { seg } else { 0.0 };
        cum.push(total);
    }
    (cum, total)
}

fn point_on_closed(pts: &[PtF], cum: &[f32], s: f32) -> PtF {
    let n = pts.len();
    let total = cum.get(n).copied().unwrap_or(0.0);
    if n == 0 || !total.is_finite() || total <= f32::EPSILON {
        return pts.first().copied().unwrap_or((0.0, 0.0));
    }
    let s = s.rem_euclid(total);
    let mut idx = cum.partition_point(|&v| v <= s).saturating_sub(1).min(n - 1);
    while idx + 1 < n && (cum[idx + 1] - cum[idx]) <= f32::EPSILON {
        idx += 1;
    }
    let seg = (cum[idx + 1] - cum[idx]).max(f32::EPSILON);
    let t = ((s - cum[idx]) / seg).clamp(0.0, 1.0);
    let a = pts[idx];
    let b = pts[(idx + 1) % n];
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

fn outward_normal_on_closed(pts: &[PtF], cum: &[f32], s: f32, eps: f32, cw: bool) -> PtF {
    let p0 = point_on_closed(pts, cum, s - eps);
    let p1 = point_on_closed(pts, cum, s + eps);
    let (tx, ty) = (p1.0 - p0.0, p1.1 - p0.1);
    let len = (tx * tx + ty * ty).sqrt();
    if !len.is_finite() || len <= f32::EPSILON {
        return (0.0, -1.0);
    }
    if cw { (ty / len, -tx / len) } else { (-ty / len, tx / len) }
}

/// Generates isotropic Snapseed-style speech bubble contour fitted around `box_r`.
/// Uses arc-length sampling + pixel-space padding/lobes so dragging wide or tall preserves shape.
pub fn text_bubble_points(box_r: FRect, frame: TextFrame, radius: f32) -> Vec<PtF> {
    let w = box_r.width().max(1.0);
    let h = box_r.height().max(1.0);
    let min_dim = w.min(h);
    match frame {
        TextFrame::BubbleRound => {
            let pad = (min_dim * 0.16).clamp(10.0, 24.0);
            let r_base = box_r.inflate(pad);
            let cr = (r_base.width().min(r_base.height()) * 0.48).max(8.0);
            let base = rounded_rect_points(r_base, cr);
            if base.len() < 3 {
                return base;
            }
            let (cum, total_p) = polyline_cum_len(&base);
            if !total_p.is_finite() || total_p <= 1.0 {
                return base;
            }
            let cw = closed_signed_area(&base) >= 0.0;
            let amp = (min_dim * 0.025).clamp(1.2, 3.5);
            let eps = (total_p / 160.0).clamp(2.0, 8.0);
            let n = 72usize;
            (0..n)
                .map(|i| {
                    let frac = i as f32 / n as f32;
                    let s = frac * total_p;
                    let a = frac * std::f32::consts::TAU;
                    let p = point_on_closed(&base, &cum, s);
                    let nm = outward_normal_on_closed(&base, &cum, s, eps, cw);
                    let wobble = amp * (0.6 * (2.0 * a + 0.4).sin() + 0.4 * (3.0 * a - 0.6).cos());
                    (p.0 + nm.0 * wobble, p.1 + nm.1 * wobble)
                })
                .collect()
        }
        TextFrame::BubbleCloud => {
            let pad = (min_dim * 0.14).clamp(10.0, 22.0);
            let base_r = box_r.inflate(pad * 0.5);
            let cr = (base_r.width().min(base_r.height()) * 0.35).clamp(10.0, 36.0);
            let base = rounded_rect_points(base_r, cr);
            if base.len() < 3 {
                return base;
            }
            let (cum, total_p) = polyline_cum_len(&base);
            if !total_p.is_finite() || total_p <= 1.0 {
                return base;
            }
            let cw = closed_signed_area(&base) >= 0.0;
            let lobe_arc = (min_dim * 0.36).clamp(24.0, 48.0);
            let lobes = (total_p / lobe_arc).round().clamp(8.0, 32.0) as usize;
            let per = 8usize;
            let bump = (lobe_arc * 0.28).clamp(7.0, 14.0);
            let eps = (total_p / 160.0).clamp(2.0, 8.0);
            let total_pts = lobes * per;
            let mut pts = Vec::with_capacity(total_pts);
            for i in 0..total_pts {
                let s = (i as f32 / total_pts as f32) * total_p;
                let phase = (i % per) as f32 / per as f32;
                let lobe = (phase * std::f32::consts::PI).sin().max(0.0).powf(0.8);
                let p = point_on_closed(&base, &cum, s);
                let nm = outward_normal_on_closed(&base, &cum, s, eps, cw);
                pts.push((p.0 + nm.0 * (bump * lobe), p.1 + nm.1 * (bump * lobe)));
            }
            pts
        }
        TextFrame::BubbleSoft => {
            let pad = (min_dim * 0.12).clamp(8.0, 18.0);
            let r_base = box_r.inflate(pad);
            let cr = (r_base.width().min(r_base.height()) * 0.30).clamp(10.0, 32.0);
            let base = rounded_rect_points(r_base, cr);
            if base.len() < 3 {
                return base;
            }
            let (cum, total_p) = polyline_cum_len(&base);
            if !total_p.is_finite() || total_p <= 1.0 {
                return base;
            }
            let cw = closed_signed_area(&base) >= 0.0;
            let amp = (min_dim * 0.018).clamp(0.8, 2.5);
            let eps = (total_p / 160.0).clamp(2.0, 8.0);
            let n = 64usize;
            (0..n)
                .map(|i| {
                    let frac = i as f32 / n as f32;
                    let s = frac * total_p;
                    let a = frac * std::f32::consts::TAU;
                    let p = point_on_closed(&base, &cum, s);
                    let nm = outward_normal_on_closed(&base, &cum, s, eps, cw);
                    let wobble = amp * (3.0 * a + 0.5).sin();
                    (p.0 + nm.0 * wobble, p.1 + nm.1 * wobble)
                })
                .collect()
        }
        _ => rounded_rect_points(box_r, radius),
    }
}

/// Builds a single closed polygon fusing a text box/bubble silhouette with its optional callout tail.
/// Eliminates interior neck chords, detached tails, and double-composited Dim/Blur overlap.
pub fn text_callout_unified_contour(box_r: FRect, frame: TextFrame, radius: f32, tail: Option<PtF>) -> Vec<PtF> {
    let body = if frame.is_bubble() {
        text_bubble_points(box_r, frame, radius)
    } else {
        rounded_rect_points(box_r, radius)
    };
    let Some(tip) = tail else { return body };
    if body.len() < 3 || !tip.0.is_finite() || !tip.1.is_finite() || point_in_poly(tip, &body) {
        return body;
    }
    let (cum, total_p) = polyline_cum_len(&body);
    if !total_p.is_finite() || total_p <= 1.0 {
        return body;
    }
    let center = ((box_r.l + box_r.r) * 0.5, (box_r.t + box_r.b) * 0.5);
    let (rdx, rdy) = (tip.0 - center.0, tip.1 - center.1);
    let rlen = (rdx * rdx + rdy * rdy).sqrt();
    if !rlen.is_finite() || rlen <= f32::EPSILON {
        return body;
    }
    // Find farthest ray-segment intersection of `center -> tip` with `body` to anchor the tail neck.
    let mut best_t = -1.0f32;
    let mut s_exit = 0.0f32;
    let n = body.len();
    for i in 0..n {
        let a = body[i];
        let b = body[(i + 1) % n];
        let (sx, sy) = (b.0 - a.0, b.1 - a.1);
        let denom = rdx * sy - rdy * sx;
        if denom.abs() <= 1e-6 {
            continue;
        }
        let (qpx, qpy) = (a.0 - center.0, a.1 - center.1);
        let t = (qpx * sy - qpy * sx) / denom;
        let u = (qpx * rdy - qpy * rdx) / denom;
        if t.is_finite() && u.is_finite() && t > 0.0 && (-1e-4..=1.0001).contains(&u) && t > best_t {
            best_t = t;
            let seg = cum[i + 1] - cum[i];
            s_exit = cum[i] + u.clamp(0.0, 1.0) * seg;
        }
    }
    if best_t < 0.0 {
        // Fallback: closest vertex on `body` to `tip`.
        let mut best_d2 = f32::INFINITY;
        for (i, &p) in body.iter().enumerate() {
            let d2 = (p.0 - tip.0).powi(2) + (p.1 - tip.1).powi(2);
            if d2 < best_d2 {
                best_d2 = d2;
                s_exit = cum[i];
            }
        }
    }
    let half_w = (box_r.height().min(box_r.width()) * 0.24).clamp(7.0, 16.0).min(total_p * 0.12);
    let s_a = (s_exit - half_w).rem_euclid(total_p);
    let s_b = (s_exit + half_w).rem_euclid(total_p);
    let p_a = point_on_closed(&body, &cum, s_a);
    let p_b = point_on_closed(&body, &cum, s_b);
    let long_span = (s_a - s_b).rem_euclid(total_p);

    let mut out = Vec::with_capacity(n + 24);
    out.push(p_b);
    let mut arc_pts: Vec<(f32, PtF)> = body
        .iter()
        .enumerate()
        .filter_map(|(i, &p)| {
            let da = (cum[i] - s_b).rem_euclid(total_p);
            (da > 0.5 && da < long_span - 0.5).then_some((da, p))
        })
        .collect();
    arc_pts.sort_by(|x, y| x.0.total_cmp(&y.0));
    out.extend(arc_pts.into_iter().map(|(_, p)| p));
    out.push(p_a);

    if !frame.is_bubble() {
        out.push(tip);
        return out;
    }

    // Curved organic tail flowing seamlessly from the perimeter normal toward `tip`.
    let p_exit = point_on_closed(&body, &cum, s_exit);
    let (tx, ty) = (p_b.0 - p_a.0, p_b.1 - p_a.1);
    let t_norm = (tx * tx + ty * ty).sqrt();
    if !t_norm.is_finite() || t_norm <= f32::EPSILON {
        out.push(tip);
        return out;
    }
    let mut out_n = (ty / t_norm, -tx / t_norm);
    if out_n.0 * rdx + out_n.1 * rdy < 0.0 {
        out_n = (-out_n.0, -out_n.1);
    }
    let side_n = (-out_n.1, out_n.0);
    let (tvx, tvy) = (tip.0 - p_exit.0, tip.1 - p_exit.1);
    let tail_len = (tvx * tvx + tvy * tvy).sqrt();
    if !tail_len.is_finite() || tail_len <= 1.0 {
        out.push(tip);
        return out;
    }
    let d_out = (tvx * out_n.0 + tvy * out_n.1).max(tail_len * 0.25);
    let d_side = tvx * side_n.0 + tvy * side_n.1;
    let bend_side = if d_side.abs() >= half_w * 0.4 {
        d_side * 0.22
    } else {
        (tail_len * 0.16).min(half_w * 1.1) * if tvx >= 0.0 { 1.0 } else { -1.0 }
    };
    let shift = (out_n.0 * (d_out * 0.55) + side_n.0 * bend_side, out_n.1 * (d_out * 0.55) + side_n.1 * bend_side);
    let ctrl_a = (p_a.0 + shift.0, p_a.1 + shift.1);
    let ctrl_b = (p_b.0 + shift.0, p_b.1 + shift.1);
    const SEG: usize = 10;
    let quad_pt = |p0: PtF, c: PtF, p1: PtF, t: f32| -> PtF {
        let u = 1.0 - t;
        (u * u * p0.0 + 2.0 * u * t * c.0 + t * t * p1.0, u * u * p0.1 + 2.0 * u * t * c.1 + t * t * p1.1)
    };
    for i in 1..=SEG {
        out.push(quad_pt(p_a, ctrl_a, tip, i as f32 / SEG as f32));
    }
    for i in 1..SEG {
        out.push(quad_pt(tip, ctrl_b, p_b, i as f32 / SEG as f32));
    }
    out
}

/// Exact geometric shape mask shared by live GPU blur patches and CPU export (`raster.rs`).
#[derive(Clone, Debug)]
pub enum MaskShape {
    RoundedRect { r: FRect, radius: f32, tail: Option<[PtF; 3]> },
    Ellipse { r: FRect },
    Circle { center: PtF, radius: f32, tail: Option<[PtF; 3]> },
    Polygon { poly: Vec<PtF>, tail: Option<[PtF; 3]> },
}

pub fn point_in_poly(p: PtF, poly: &[PtF]) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[j];
        let denom = yj - yi;
        let intersects = ((yi > p.1) != (yj > p.1)) && denom.abs() > 1e-12 && (p.0 < (xj - xi) * (p.1 - yi) / denom + xi);
        if intersects {
            inside = !inside;
        }
        j = i;
    }
    inside
}

pub fn point_in_rounded_rect(p: PtF, r: FRect, radius: f32) -> bool {
    if !r.contains(p) {
        return false;
    }
    let w = r.width();
    let h = r.height();
    let rad = if radius.is_finite() { radius.clamp(0.0, w.min(h) / 2.0) } else { 0.0 };
    if rad <= 0.5 {
        return true;
    }
    let cx = if p.0 < r.l + rad {
        r.l + rad
    } else if p.0 > r.r - rad {
        r.r - rad
    } else {
        return true;
    };
    let cy = if p.1 < r.t + rad {
        r.t + rad
    } else if p.1 > r.b - rad {
        r.b - rad
    } else {
        return true;
    };
    (p.0 - cx).powi(2) + (p.1 - cy).powi(2) <= rad * rad
}

pub fn point_in_circle(p: PtF, center: PtF, radius: f32) -> bool {
    let rad = if radius.is_finite() { radius.max(0.0) } else { 0.0 };
    (p.0 - center.0).powi(2) + (p.1 - center.1).powi(2) <= rad * rad
}

pub fn point_in_mask(p: PtF, mask: &MaskShape) -> bool {
    match mask {
        MaskShape::RoundedRect { r, radius, tail } => point_in_rounded_rect(p, *r, *radius) || tail.is_some_and(|t| point_in_poly(p, &t)),
        MaskShape::Ellipse { r } => {
            let (rx, ry) = (r.width() * 0.5, r.height() * 0.5);
            if rx <= 0.0 || ry <= 0.0 {
                return false;
            }
            let (cx, cy) = ((r.l + r.r) * 0.5, (r.t + r.b) * 0.5);
            ((p.0 - cx) / rx).powi(2) + ((p.1 - cy) / ry).powi(2) <= 1.0
        }
        MaskShape::Circle { center, radius, tail } => point_in_circle(p, *center, *radius) || tail.is_some_and(|t| point_in_poly(p, &t)),
        MaskShape::Polygon { poly, tail } => point_in_poly(p, poly) || tail.is_some_and(|t| point_in_poly(p, &t)),
    }
}

/// Finds where the two outer edges of a callout tail triangle (`tip -> base_l`, `tip -> base_r`)
/// enter `mask`, so `Dim`/`Blur` borders can be drawn behind the body border with no interior chord.
pub fn tail_outer_edges(mask: &MaskShape, base_l: PtF, base_r: PtF, tip: PtF) -> Option<(PtF, PtF)> {
    if point_in_mask(tip, mask) {
        return None;
    }
    let exit_pt = |inside_pt: PtF| -> PtF {
        let mut lo = 0.0f32;
        let mut hi = 1.0f32;
        for _ in 0..12 {
            let mid = (lo + hi) * 0.5;
            let p = (tip.0 + (inside_pt.0 - tip.0) * mid, tip.1 + (inside_pt.1 - tip.1) * mid);
            if point_in_mask(p, mask) {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        (tip.0 + (inside_pt.0 - tip.0) * hi, tip.1 + (inside_pt.1 - tip.1) * hi)
    };
    Some((exit_pt(base_l), exit_pt(base_r)))
}

/// Ramer-Douglas-Peucker simplification so freehand strokes shed jitter before spline fitting.
pub fn rdp_simplify(pts: &[PtF], eps: f32) -> Vec<PtF> {
    if pts.len() < 3 || !eps.is_finite() || eps <= 0.0 {
        return pts.to_vec();
    }
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0usize, pts.len() - 1)];
    while let Some((lo, hi)) = stack.pop() {
        if hi <= lo + 1 {
            continue;
        }
        let (a, b) = (pts[lo], pts[hi]);
        let mut best_i = lo;
        let mut best_d = 0.0f32;
        for (i, &p) in pts.iter().enumerate().take(hi).skip(lo + 1) {
            let d = dist_to_segment(p, a, b);
            if d > best_d {
                best_d = d;
                best_i = i;
            }
        }
        if best_d > eps {
            keep[best_i] = true;
            stack.push((lo, best_i));
            stack.push((best_i, hi));
        }
    }
    pts.iter().enumerate().filter_map(|(i, &p)| keep[i].then_some(p)).collect()
}

/// Convex-hull-preserving freehand polyline smoother (`level` in `0..=5`):
/// light Laplacian denoise + light RDP simplification + Chaikin corner-cutting.
/// Never overshoots or loops backward at sharp turns and always preserves exact endpoints.
pub fn smooth_polyline(pts: &[PtF], level: u8) -> Vec<PtF> {
    let lvl = level.min(5);
    if lvl == 0 || pts.len() < 3 {
        return pts.to_vec();
    }
    let mut cur: Vec<PtF> = pts.to_vec();
    let lap_passes = if lvl >= 3 { 2 } else { 1 };
    let lap_w = 0.25 + (lvl as f32) * 0.05;
    for _ in 0..lap_passes {
        let mut next = Vec::with_capacity(cur.len());
        next.push(cur[0]);
        for i in 1..cur.len() - 1 {
            let (p0, p1, p2) = (cur[i - 1], cur[i], cur[i + 1]);
            let avg = ((p0.0 + p2.0) * 0.5, (p0.1 + p2.1) * 0.5);
            next.push((p1.0 + (avg.0 - p1.0) * lap_w, p1.1 + (avg.1 - p1.1) * lap_w));
        }
        next.push(cur[cur.len() - 1]);
        cur = next;
    }
    let eps = match lvl {
        1 => 1.2,
        2 => 2.2,
        3 => 3.5,
        4 => 5.0,
        _ => 7.0,
    };
    cur = rdp_simplify(&cur, eps);
    if cur.len() <= 2 {
        return cur;
    }
    let chaikin_passes = match lvl {
        1 => 1,
        2 => 2,
        3 => 3,
        4 => 3,
        _ => 4,
    };
    for _ in 0..chaikin_passes {
        if cur.len() > 240 {
            break;
        }
        let mut next = Vec::with_capacity(cur.len() * 2);
        next.push(cur[0]);
        for w in cur.windows(2) {
            let (a, b) = (w[0], w[1]);
            next.push((0.75 * a.0 + 0.25 * b.0, 0.75 * a.1 + 0.25 * b.1));
            next.push((0.25 * a.0 + 0.75 * b.0, 0.25 * a.1 + 0.75 * b.1));
        }
        next.push(cur[cur.len() - 1]);
        cur = next;
    }
    cur
}

/// Computes the `MaskShape` for a boxed `Text`, `Number`, or filled `Rect` item regardless of fill style.
pub fn body_mask_for_item(it: &Item, editing: bool) -> Option<(MaskShape, FRect)> {
    match &it.kind {
        Kind::Text { at, ext, box_width, box_height, tail, boxed, frame, radius, .. } if *boxed || frame.is_boxed() || tail.is_some() => {
            let box_r = text_callout_box_sized(*at, *ext, *box_width, *box_height, it.width);
            if frame.is_bubble() {
                let poly = text_bubble_points(box_r, *frame, *radius);
                let mut b = box_r;
                for &pt in &poly {
                    b = b.union(&FRect::from_pts(pt, pt));
                }
                Some((MaskShape::Polygon { poly, tail: None }, b))
            } else {
                Some((MaskShape::RoundedRect { r: box_r, radius: *radius, tail: None }, box_r))
            }
        }
        Kind::Rect { r, shape, sides, radius, .. } => match shape {
            ShapeKind::Rect => Some((MaskShape::RoundedRect { r: *r, radius: *radius, tail: None }, *r)),
            ShapeKind::Ellipse => Some((MaskShape::Ellipse { r: *r }, *r)),
            ShapeKind::Polygon | ShapeKind::Star => {
                let poly = shape_points_with_sides(*r, *shape, *sides, *radius);
                Some((MaskShape::Polygon { poly, tail: None }, *r))
            }
        },
        Kind::Number { at, shape, radius, label, label_ext, .. } => {
            if let Some(pill) = step_label_pill(*at, it.width, label, *label_ext, editing) {
                Some((MaskShape::RoundedRect { r: pill, radius: it.width, tail: None }, pill))
            } else {
                match shape {
                    StepShape::Circle => {
                        let b = FRect { l: at.0 - it.width, t: at.1 - it.width, r: at.0 + it.width, b: at.1 + it.width };
                        Some((MaskShape::Circle { center: *at, radius: it.width, tail: None }, b))
                    }
                    StepShape::Square => {
                        let b = FRect { l: at.0 - it.width, t: at.1 - it.width, r: at.0 + it.width, b: at.1 + it.width };
                        Some((MaskShape::RoundedRect { r: b, radius: *radius, tail: None }, b))
                    }
                    StepShape::Diamond | StepShape::Triangle => {
                        let poly = step_shape_points(*at, it.width, *shape);
                        let b = FRect { l: at.0 - it.width * 1.24, t: at.1 - it.width * 1.24, r: at.0 + it.width * 1.24, b: at.1 + it.width * 1.24 };
                        Some((MaskShape::Polygon { poly, tail: None }, b))
                    }
                }
            }
        }
        _ => None,
    }
}

/// Computes the exact `MaskShape` and virtual-screen bounding box (including callout `tail`) for a `FillStyle::Blur` item.
pub fn mask_for_item(it: &Item, editing: bool) -> Option<(MaskShape, FRect)> {
    match &it.kind {
        Kind::Text { at, ext, box_width, box_height, tail, boxed, frame, radius, fill: FillStyle::Blur, .. } if *boxed || frame.is_boxed() || tail.is_some() => {
            let box_r = text_callout_box_sized(*at, *ext, *box_width, *box_height, it.width);
            let poly = text_callout_unified_contour(box_r, *frame, *radius, *tail);
            let mut bounds = box_r;
            for &pt in &poly {
                bounds = bounds.union(&FRect::from_pts(pt, pt));
            }
            Some((MaskShape::Polygon { poly, tail: None }, bounds.inflate(2.0)))
        }
        Kind::Rect { r, shape, sides, radius, fill: Some(FillStyle::Blur), .. } => {
            let mask = match shape {
                ShapeKind::Rect => MaskShape::RoundedRect { r: *r, radius: *radius, tail: None },
                ShapeKind::Ellipse => MaskShape::Ellipse { r: *r },
                ShapeKind::Polygon | ShapeKind::Star => MaskShape::Polygon { poly: shape_points_with_sides(*r, *shape, *sides, *radius), tail: None },
            };
            Some((mask, r.inflate(2.0)))
        }
        Kind::Number { at, shape, radius, fill: FillStyle::Blur, arrow, label, label_ext, .. } => {
            let tri = arrow
                .filter(|tip| ((tip.0 - at.0).powi(2) + (tip.1 - at.1).powi(2)).sqrt() > it.width)
                .and_then(|tip| tail_triangle(*at, tip, it.width * 0.58));
            let (mask, mut bounds) = if let Some(pill) = step_label_pill(*at, it.width, label, *label_ext, editing) {
                (MaskShape::RoundedRect { r: pill, radius: it.width, tail: tri }, pill)
            } else {
                match shape {
                    StepShape::Circle => {
                        let b = FRect { l: at.0 - it.width, t: at.1 - it.width, r: at.0 + it.width, b: at.1 + it.width };
                        (MaskShape::Circle { center: *at, radius: it.width, tail: tri }, b)
                    }
                    StepShape::Square => {
                        let b = FRect { l: at.0 - it.width, t: at.1 - it.width, r: at.0 + it.width, b: at.1 + it.width };
                        (MaskShape::RoundedRect { r: b, radius: *radius, tail: tri }, b)
                    }
                    StepShape::Diamond | StepShape::Triangle => {
                        let poly = step_shape_points(*at, it.width, *shape);
                        let b = FRect { l: at.0 - it.width * 1.24, t: at.1 - it.width * 1.24, r: at.0 + it.width * 1.24, b: at.1 + it.width * 1.24 };
                        (MaskShape::Polygon { poly, tail: tri }, b)
                    }
                }
            };
            if let Some(t) = tri {
                for pt in t {
                    bounds = bounds.union(&FRect::from_pts(pt, pt));
                }
            }
            Some((mask, bounds.inflate(2.0)))
        }
        _ => None,
    }
}

/// Bounds of a cursor stamp around its hotspot `at`.
pub fn cursor_bounds(at: PtF, size: f32, style: CursorStyle) -> FRect {
    let (polys, segs) = cursor_polygons(at, size, style);
    let mut r = FRect::from_pts(at, at);
    for poly in polys {
        for q in poly {
            r = r.union(&FRect::from_pts(q, q));
        }
    }
    for (a, b) in segs {
        r = r.union(&FRect::from_pts(a, b));
    }
    r.inflate(4.0)
}

/// Wraps `text` into lines whose measured width stays within `max_w` (always preserving explicit `\n`).
pub fn wrap_text_to_width(text: &str, max_w: f32, em: f32, font: FontFamily) -> Vec<String> {
    let limit = if max_w.is_finite() { max_w.max(em * 1.5) } else { 400.0 };
    let mut lines = Vec::new();
    for para in text.split('\n') {
        if para.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut cur = String::new();
        for word in para.split_whitespace() {
            let candidate = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
            let (w, _) = text_extent_font(&candidate, em, font);
            if w <= limit || cur.is_empty() {
                if w > limit && cur.is_empty() {
                    // Single word longer than limit: break by character
                    for ch in word.chars() {
                        let mut next = cur.clone();
                        next.push(ch);
                        let (cw, _) = text_extent_font(&next, em, font);
                        if cw > limit && !cur.is_empty() {
                            lines.push(std::mem::take(&mut cur));
                        }
                        cur.push(ch);
                    }
                } else {
                    cur = candidate;
                }
            } else {
                lines.push(std::mem::take(&mut cur));
                cur.push_str(word);
            }
        }
        lines.push(cur);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

/// Builds a single closed polygon tracing the unified outer perimeter of a `Number` badge + callout tail
/// with no interior border chord cutting across the tail neck.
pub fn number_unified_contour(at: PtF, r: f32, shape: StepShape, radius: f32, pill: Option<FRect>, tip: PtF) -> Option<Vec<PtF>> {
    let r = if r.is_finite() { r.max(4.0) } else { 14.0 };
    let dist = ((tip.0 - at.0).powi(2) + (tip.1 - at.1).powi(2)).sqrt();
    if !dist.is_finite() || dist <= r {
        return None;
    }
    let body: Vec<PtF> = if let Some(p) = pill {
        rounded_rect_points(p, r)
    } else {
        match shape {
            StepShape::Circle => (0..48)
                .map(|i| {
                    let a = i as f32 / 48.0 * std::f32::consts::TAU;
                    (at.0 + r * a.cos(), at.1 + r * a.sin())
                })
                .collect(),
            StepShape::Square => rounded_rect_points(FRect { l: at.0 - r, t: at.1 - r, r: at.0 + r, b: at.1 + r }, radius),
            StepShape::Diamond | StepShape::Triangle => step_shape_points(at, r, shape),
        }
    };
    if body.len() < 3 {
        return None;
    }
    let mask = if let Some(p) = pill {
        MaskShape::RoundedRect { r: p, radius: r, tail: None }
    } else {
        match shape {
            StepShape::Circle => MaskShape::Circle { center: at, radius: r, tail: None },
            StepShape::Square => MaskShape::RoundedRect { r: FRect { l: at.0 - r, t: at.1 - r, r: at.0 + r, b: at.1 + r }, radius, tail: None },
            StepShape::Diamond | StepShape::Triangle => MaskShape::Polygon { poly: body.clone(), tail: None },
        }
    };
    let tri = tail_triangle(at, tip, r * 0.58)?;
    let (el, er) = tail_outer_edges(&mask, tri[1], tri[2], tip)?;
    let center = pill.map(|p| ((p.l + p.r) * 0.5, (p.t + p.b) * 0.5)).unwrap_or(at);
    let ang = |p: PtF| (p.1 - center.1).atan2(p.0 - center.0);
    let a_l = ang(el);
    let a_r = ang(er);
    let norm = |d: f32| {
        let mut v = d;
        while v < 0.0 { v += std::f32::consts::TAU; }
        while v >= std::f32::consts::TAU { v -= std::f32::consts::TAU; }
        v
    };
    let d_lr = norm(a_r - a_l);
    // Walk the LONG way around the badge (excluding the short arc spanned by the tail base).
    let (start_p, start_a, end_p, span) = if d_lr <= std::f32::consts::PI {
        (er, a_r, el, norm(a_l - a_r))
    } else {
        (el, a_l, er, d_lr)
    };
    let mut arc_pts: Vec<(f32, PtF)> = body
        .into_iter()
        .filter_map(|p| {
            let da = norm(ang(p) - start_a);
            (da > 0.01 && da < span - 0.01).then_some((da, p))
        })
        .collect();
    arc_pts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = Vec::with_capacity(arc_pts.len() + 3);
    out.push(tip);
    out.push(start_p);
    out.extend(arc_pts.into_iter().map(|(_, p)| p));
    out.push(end_p);
    Some(out)
}

/// Samples a straight line or smooth Centripetal Catmull-Rom spline (`alpha = 0.5`) through `a`, optional `nodes`, and `b`.
pub fn sample_curve(a: PtF, nodes: &[PtF], b: PtF) -> Vec<PtF> {
    sample_curve_mode(a, nodes, b, CurveMode::CatmullRom)
}

/// Samples a line/curve using `CatmullRom`, `Bezier` (De Casteljau), or clamped uniform cubic `BSpline`.
pub fn sample_curve_mode(a: PtF, nodes: &[PtF], b: PtF, mode: CurveMode) -> Vec<PtF> {
    if nodes.is_empty() {
        return vec![a, b];
    }
    let mut ctrl = Vec::with_capacity(nodes.len() + 2);
    ctrl.push(a);
    ctrl.extend_from_slice(nodes);
    ctrl.push(b);
    let n = ctrl.len();
    if mode == CurveMode::Bezier {
        let segs = (n * 16).clamp(24, 96);
        let mut out = Vec::with_capacity(segs + 1);
        let mut work = Vec::with_capacity(n);
        for s in 0..=segs {
            let t = s as f32 / segs as f32;
            work.clear();
            work.extend_from_slice(&ctrl);
            for level in 1..n {
                for i in 0..n - level {
                    work[i] = (work[i].0 + (work[i + 1].0 - work[i].0) * t, work[i].1 + (work[i + 1].1 - work[i].1) * t);
                }
            }
            if work[0].0.is_finite() && work[0].1.is_finite() {
                out.push(work[0]);
            }
        }
        if out.len() >= 2 {
            out[0] = a;
            let last = out.len() - 1;
            out[last] = b;
            return out;
        }
        return ctrl;
    }
    if mode == CurveMode::BSpline {
        // Clamped uniform cubic B-spline (endpoints triplicated so curve starts at `a` and ends at `b`).
        let mut p = Vec::with_capacity(n + 4);
        p.push(a);
        p.push(a);
        p.extend_from_slice(&ctrl);
        p.push(b);
        p.push(b);
        let segs = 14usize;
        let spans = p.len().saturating_sub(3);
        let mut out = Vec::with_capacity(spans * segs + 1);
        out.push(a);
        for i in 0..spans {
            for s in 1..=segs {
                let u = s as f32 / segs as f32;
                let u2 = u * u;
                let u3 = u2 * u;
                let b0 = ((1.0 - u).powi(3)) / 6.0;
                let b1 = (3.0 * u3 - 6.0 * u2 + 4.0) / 6.0;
                let b2 = (-3.0 * u3 + 3.0 * u2 + 3.0 * u + 1.0) / 6.0;
                let b3 = u3 / 6.0;
                let x = b0 * p[i].0 + b1 * p[i + 1].0 + b2 * p[i + 2].0 + b3 * p[i + 3].0;
                let y = b0 * p[i].1 + b1 * p[i + 1].1 + b2 * p[i + 2].1 + b3 * p[i + 3].1;
                if x.is_finite() && y.is_finite() {
                    out.push((x, y));
                }
            }
        }
        if let Some(last) = out.last_mut() {
            *last = b;
        }
        return out;
    }
    let p_start = (2.0 * ctrl[0].0 - ctrl[1].0, 2.0 * ctrl[0].1 - ctrl[1].1);
    let p_end = (2.0 * ctrl[n - 1].0 - ctrl[n - 2].0, 2.0 * ctrl[n - 1].1 - ctrl[n - 2].1);
    let get = |idx: isize| -> PtF {
        if idx < 0 {
            p_start
        } else if idx as usize >= n {
            p_end
        } else {
            ctrl[idx as usize]
        }
    };
    let knot = |t: f32, pa: PtF, pb: PtF| -> f32 {
        let d = ((pb.0 - pa.0).powi(2) + (pb.1 - pa.1).powi(2)).sqrt();
        let step = if d.is_finite() { d.sqrt().max(0.05) } else { 0.05 };
        t + step
    };
    let lerp_pt = |pa: PtF, pb: PtF, ta: f32, tb: f32, t: f32| -> PtF {
        let denom = tb - ta;
        if !denom.is_finite() || denom.abs() <= 1e-6 {
            return pa;
        }
        let u = (t - ta) / denom;
        (pa.0 + (pb.0 - pa.0) * u, pa.1 + (pb.1 - pa.1) * u)
    };
    let segs = 16usize;
    let mut out = Vec::with_capacity((n - 1) * segs + 1);
    out.push(ctrl[0]);
    for i in 0..n - 1 {
        let p0 = get(i as isize - 1);
        let p1 = get(i as isize);
        let p2 = get(i as isize + 1);
        let p3 = get(i as isize + 2);
        let t0 = 0.0f32;
        let t1 = knot(t0, p0, p1);
        let t2 = knot(t1, p1, p2);
        let t3 = knot(t2, p2, p3);
        for s in 1..=segs {
            let t = t1 + (t2 - t1) * (s as f32 / segs as f32);
            let a1 = lerp_pt(p0, p1, t0, t1, t);
            let a2 = lerp_pt(p1, p2, t1, t2, t);
            let a3 = lerp_pt(p2, p3, t2, t3, t);
            let b1 = lerp_pt(a1, a2, t0, t2, t);
            let b2 = lerp_pt(a2, a3, t1, t3, t);
            let c = lerp_pt(b1, b2, t1, t2, t);
            if c.0.is_finite() && c.1.is_finite() {
                out.push(c);
            }
        }
    }
    out
}

/// Normalizes an arrow angle to `(-PI/2, PI/2]` so rotated text is never upside down.
pub fn readable_angle(a: PtF, b: PtF) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    if !dx.is_finite() || !dy.is_finite() || (dx.abs() <= f32::EPSILON && dy.abs() <= f32::EPSILON) {
        return 0.0;
    }
    let mut ang = dy.atan2(dx);
    if ang > std::f32::consts::FRAC_PI_2 {
        ang -= std::f32::consts::PI;
    } else if ang <= -std::f32::consts::FRAC_PI_2 {
        ang += std::f32::consts::PI;
    }
    ang
}

/// Center position for the non-exported `"Text"` placeholder hint on an empty selected/hovered arrow.
pub fn arrow_placeholder_pos(a: PtF, b: PtF, head: ArrowEnds, stroke_w: f32, text_size: f32) -> Option<PtF> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = (dx * dx + dy * dy).sqrt();
    if !len.is_finite() || len < 24.0 {
        return None;
    }
    let (ux, uy) = (dx / len, dy / len);
    if head == ArrowEnds::Both || head == ArrowEnds::None {
        Some(((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5))
    } else {
        let anchor = if head == ArrowEnds::Start { b } else { a };
        let dir_x = if head == ArrowEnds::Start { -ux } else { ux };
        let dir_y = if head == ArrowEnds::Start { -uy } else { uy };
        let (mut nx, mut ny) = (-dir_y, dir_x);
        if ny > 0.0 {
            nx = -nx;
            ny = -ny;
        }
        let along = (text_size * 1.4).min(len * 0.35);
        let perp = stroke_w * 0.5 + text_size * 0.75 + 6.0;
        Some((anchor.0 + dir_x * along + nx * perp, anchor.1 + dir_y * along + ny * perp))
    }
}

/// Computed layout for text attached to an arrow (centered split shaft for `Both`, tail-anchored 2/3-wrapped for single head).
#[derive(Clone, Debug, PartialEq)]
pub struct ArrowTextLayout {
    pub lines: Vec<String>,
    pub text: String,
    pub ext: (f32, f32),
    pub box_origin: PtF,
    pub box_center: PtF,
    pub angle_rad: f32,
    pub shaft_segments: Vec<(PtF, PtF)>,
}

/// Wraps `text` to `max_w` while remapping rich `TextSpan` char indices onto the wrapped string.
pub fn wrap_text_preserving_spans(text: &str, spans: &[TextSpan], max_w: f32, em: f32, font: FontFamily) -> (String, Vec<TextSpan>) {
    if spans.is_empty() {
        return (wrap_text_to_width(text, max_w, em, font).join("\n"), Vec::new());
    }
    let limit = if max_w.is_finite() { max_w.max(em * 1.5) } else { 400.0 };
    let mut out = String::new();
    let mut out_len = 0usize;
    let mut map: Vec<(usize, usize, usize)> = Vec::new(); // (orig_start, orig_end, out_start)
    let mut orig_cursor = 0usize;
    let paras: Vec<&str> = text.split('\n').collect();
    for (pi, para) in paras.iter().enumerate() {
        if pi > 0 {
            out.push('\n');
            map.push((orig_cursor, orig_cursor + 1, out_len));
            out_len += 1;
            orig_cursor += 1;
        }
        if para.is_empty() {
            continue;
        }
        // Extract words with exact original char offsets, skipping leading whitespace while keeping exact indices.
        let mut words: Vec<(&str, usize, usize)> = Vec::new();
        let mut ci = 0usize;
        let mut in_word: Option<(usize, usize)> = None; // (byte_start, char_start)
        for (bi, ch) in para.char_indices() {
            if ch.is_whitespace() {
                if let Some((bs, cs)) = in_word.take() {
                    words.push((&para[bs..bi], orig_cursor + cs, orig_cursor + ci));
                }
            } else if in_word.is_none() {
                in_word = Some((bi, ci));
            }
            ci += 1;
        }
        if let Some((bs, cs)) = in_word {
            words.push((&para[bs..], orig_cursor + cs, orig_cursor + ci));
        }
        let mut cur_line = String::new();
        for (word, w_orig_s, w_orig_e) in words {
            let candidate = if cur_line.is_empty() { word.to_string() } else { format!("{cur_line} {word}") };
            let (cw_all, _) = text_extent_font(&candidate, em, font);
            if cw_all <= limit || cur_line.is_empty() {
                if cw_all > limit && cur_line.is_empty() {
                    let mut seg_s = w_orig_s;
                    let mut piece_len = 0usize;
                    let mut piece_out_s = out_len;
                    for (k, ch) in word.chars().enumerate() {
                        let mut next = cur_line.clone();
                        next.push(ch);
                        let (cw, _) = text_extent_font(&next, em, font);
                        if cw > limit && !cur_line.is_empty() {
                            map.push((seg_s, w_orig_s + k, piece_out_s));
                            out.push('\n');
                            out_len += 1;
                            cur_line.clear();
                            seg_s = w_orig_s + k;
                            piece_len = 0;
                            piece_out_s = out_len;
                        }
                        cur_line.push(ch);
                        out.push(ch);
                        out_len += 1;
                        piece_len += 1;
                    }
                    if piece_len > 0 {
                        map.push((seg_s, w_orig_e, piece_out_s));
                    }
                } else {
                    if !cur_line.is_empty() {
                        out.push(' ');
                        out_len += 1;
                        cur_line.push(' ');
                    }
                    map.push((w_orig_s, w_orig_e, out_len));
                    out.push_str(word);
                    out_len += word.chars().count();
                    cur_line.push_str(word);
                }
            } else {
                out.push('\n');
                out_len += 1;
                cur_line.clear();
                let mut seg_s = w_orig_s;
                let mut piece_len = 0usize;
                let mut piece_out_s = out_len;
                for (k, ch) in word.chars().enumerate() {
                    let mut next = cur_line.clone();
                    next.push(ch);
                    let (cw, _) = text_extent_font(&next, em, font);
                    if cw > limit && !cur_line.is_empty() {
                        map.push((seg_s, w_orig_s + k, piece_out_s));
                        out.push('\n');
                        out_len += 1;
                        cur_line.clear();
                        seg_s = w_orig_s + k;
                        piece_len = 0;
                        piece_out_s = out_len;
                    }
                    cur_line.push(ch);
                    out.push(ch);
                    out_len += 1;
                    piece_len += 1;
                }
                if piece_len > 0 {
                    map.push((seg_s, w_orig_e, piece_out_s));
                }
            }
        }
        orig_cursor += ci;
    }
    let mut remapped = Vec::new();
    for sp in spans {
        let mut s_opt: Option<usize> = None;
        let mut e_opt: Option<usize> = None;
        for &(os, oe, out_s) in &map {
            let is = sp.start.max(os);
            let ie = sp.end.min(oe);
            if is < ie {
                let ns = out_s + (is - os);
                let ne = out_s + (ie - os);
                s_opt = Some(s_opt.map_or(ns, |cur| cur.min(ns)));
                e_opt = Some(e_opt.map_or(ne, |cur| cur.max(ne)));
            }
        }
        if let (Some(start), Some(end)) = (s_opt, e_opt)
            && start < end
        {
            remapped.push(TextSpan { start, end, style: sp.style });
        }
    }
    (out, remapped)
}

/// Computes shaft trim endpoint for `head_shape` and `arrow_scale` so shafts never protrude past or gap short of heads.
pub fn arrow_shaft_inset(from: PtF, to: PtF, stroke_w: f32, arrow_scale: f32, head_shape: ArrowShape) -> PtF {
    let sc = if arrow_scale.is_finite() { arrow_scale.clamp(0.5, 2.5) } else { 1.0 };
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let len = (dx * dx + dy * dy).sqrt();
    if !len.is_finite() || len <= 1e-3 {
        return to;
    }
    let (ux, uy) = (dx / len, dy / len);
    match head_shape {
        ArrowShape::Filled => arrow_shape_scaled(from, to, stroke_w, sc).shaft_end,
        ArrowShape::Open => to,
        ArrowShape::Dot => {
            let r = (stroke_w.max(2.0) * 1.45 * sc).max(3.5);
            (to.0 - ux * r.min(len), to.1 - uy * r.min(len))
        }
        ArrowShape::Diamond => {
            let half = (stroke_w.max(2.0) * 1.55 * sc).max(4.5);
            (to.0 - ux * (half * 2.0).min(len), to.1 - uy * (half * 2.0).min(len))
        }
    }
}

/// Lays out optional text on an arrow. Returns `None` when `text` is empty or the arrow is degenerate.
pub fn arrow_text_layout(a: PtF, b: PtF, head: ArrowEnds, stroke_w: f32, text: &str, text_size: f32, font: FontFamily, align: ArrowTextAlign) -> Option<ArrowTextLayout> {
    arrow_text_layout_ex(a, b, head, ArrowShape::Filled, 1.0, stroke_w, text, text_size, font, align)
}

/// Lays out optional text on an arrow using exact arrowhead shape and scale for shaft trimming.
#[allow(clippy::too_many_arguments)]
pub fn arrow_text_layout_ex(a: PtF, b: PtF, head: ArrowEnds, head_shape: ArrowShape, arrow_scale: f32, stroke_w: f32, text: &str, text_size: f32, font: FontFamily, align: ArrowTextAlign) -> Option<ArrowTextLayout> {
    if text.is_empty() {
        return None;
    }
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = (dx * dx + dy * dy).sqrt();
    if !len.is_finite() || len <= f32::EPSILON {
        return None;
    }
    let (ux, uy) = (dx / len, dy / len);
    let shaft_a = if head.has_start() { arrow_shaft_inset(b, a, stroke_w, arrow_scale, head_shape) } else { a };
    let shaft_b = if head.has_end() { arrow_shaft_inset(a, b, stroke_w, arrow_scale, head_shape) } else { b };
    let em = if text_size.is_finite() { text_size.clamp(10.0, 96.0) } else { 18.0 };
    let angle_rad = if align == ArrowTextAlign::AlongArrow { readable_angle(a, b) } else { 0.0 };

    if head == ArrowEnds::Both || head == ArrowEnds::None {
        let lines: Vec<String> = text.split('\n').map(|s| s.to_string()).collect();
        let joined = lines.join("\n");
        let ext = text_extent_font(&joined, em, font);
        let mid = ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5);
        let box_origin = (mid.0 - ext.0 * 0.5, mid.1 - ext.1 * 0.5);
        // Split the shaft around the projected half-extent of the text box + 8px padding
        let half_proj = if align == ArrowTextAlign::AlongArrow {
            ext.0 * 0.5 + 8.0
        } else {
            ((ext.0 * 0.5) * ux.abs() + (ext.1 * 0.5) * uy.abs()) + 8.0
        };
        let half_len = len * 0.5;
        let shaft_len_to_a = ((mid.0 - shaft_a.0) * ux + (mid.1 - shaft_a.1) * uy).max(0.0);
        let shaft_len_to_b = ((shaft_b.0 - mid.0) * ux + (shaft_b.1 - mid.1) * uy).max(0.0);
        let mut segs = Vec::new();
        if half_proj < shaft_len_to_a && half_proj < half_len {
            segs.push((shaft_a, (mid.0 - ux * half_proj, mid.1 - uy * half_proj)));
        }
        if half_proj < shaft_len_to_b && half_proj < half_len {
            segs.push(((mid.0 + ux * half_proj, mid.1 + uy * half_proj), shaft_b));
        }
        return Some(ArrowTextLayout { lines, text: joined, ext, box_origin, box_center: mid, angle_rad, shaft_segments: segs });
    }

    // Single-headed arrow: anchor text at the non-arrow end, wrap to 2/3 of line length.
    let max_w = (len * (2.0 / 3.0)).max(em * 2.5);
    let lines = wrap_text_to_width(text, max_w, em, font);
    let joined = lines.join("\n");
    let ext = text_extent_font(&joined, em, font);
    let anchor = if head == ArrowEnds::Start { b } else { a };
    let dir_x = if head == ArrowEnds::Start { -ux } else { ux };
    let dir_y = if head == ArrowEnds::Start { -uy } else { uy };
    // Normal pointing gently above the shaft
    let (mut nx, mut ny) = (-dir_y, dir_x);
    if ny > 0.0 {
        nx = -nx;
        ny = -ny;
    }
    let along = 6.0;
    let perp = stroke_w * 0.5 + 8.0;
    let box_center = if align == ArrowTextAlign::AlongArrow {
        (anchor.0 + dir_x * (along + ext.0 * 0.5) + nx * (perp + ext.1 * 0.5), anchor.1 + dir_y * (along + ext.0 * 0.5) + ny * (perp + ext.1 * 0.5))
    } else {
        (anchor.0 + dir_x * (along + ext.0 * 0.35) + nx * (perp + ext.1 * 0.5), anchor.1 + dir_y * (along + ext.0 * 0.15) + ny * (perp + ext.1 * 0.5))
    };
    let box_origin = (box_center.0 - ext.0 * 0.5, box_center.1 - ext.1 * 0.5);
    Some(ArrowTextLayout { lines, text: joined, ext, box_origin, box_center, angle_rad, shaft_segments: vec![(shaft_a, shaft_b)] })
}

impl Item {
    /// The area the item covers, with its stroke (for the handles' box, hit-testing and the selection frame).
    /// Returns true for background annotation layers (`Censor`, `Marker`, `Spotlight`) that stay below foreground items.
    pub fn is_background(&self) -> bool {
        matches!(self.kind, Kind::Censor { .. } | Kind::Marker(_) | Kind::Spotlight(_))
    }

    /// Format Painter (`EE`) batch-apply group key matching exact kind and shape/frame subtype.
    pub fn format_group_key(&self) -> FormatGroupKey {
        match &self.kind {
            Kind::Arrow { .. } => FormatGroupKey::Arrow,
            Kind::Line { .. } => FormatGroupKey::Line,
            Kind::Rect { shape, .. } => FormatGroupKey::Rect(*shape),
            Kind::Ellipse { .. } => FormatGroupKey::Ellipse,
            Kind::Text { boxed, frame, .. } => FormatGroupKey::Text(*boxed || frame.is_boxed(), *frame),
            Kind::Pencil { .. } => FormatGroupKey::Pencil,
            Kind::Marker(_) => FormatGroupKey::Marker,
            Kind::Number { shape, .. } => FormatGroupKey::Number(*shape),
            Kind::Censor { mode, .. } => FormatGroupKey::Censor(*mode),
            Kind::Spotlight(_) => FormatGroupKey::Spotlight,
            Kind::Cursor { .. } => FormatGroupKey::Cursor,
        }
    }

    pub fn bounds(&self) -> FRect {
        let pad = match &self.kind {
            Kind::Marker(_) => self.width * MARKER_FACTOR / 2.0,
            Kind::Text { .. } | Kind::Number { .. } | Kind::Censor { .. } | Kind::Spotlight(_) | Kind::Cursor { .. } => 0.0,
            _ => self.width / 2.0,
        };
        let pts = |v: &[PtF]| {
            let mut it = v.iter();
            let f = it.next().copied().unwrap_or((0.0, 0.0));
            it.fold(FRect::from_pts(f, f), |acc, p| acc.union(&FRect::from_pts(*p, *p)))
        };
        let r = match &self.kind {
            Kind::Arrow { a, b, head, text, text_size, font, align, .. } => {
                let mut base = FRect::from_pts(*a, *b);
                if let Some(lay) = arrow_text_layout(*a, *b, *head, self.width, text, *text_size, *font, *align) {
                    base = base.union(&FRect { l: lay.box_origin.0, t: lay.box_origin.1, r: lay.box_origin.0 + lay.ext.0, b: lay.box_origin.1 + lay.ext.1 });
                }
                base
            }
            Kind::Line { a, b, nodes, .. } => {
                let mut base = FRect::from_pts(*a, *b);
                for n in nodes {
                    base = base.union(&FRect::from_pts(*n, *n));
                }
                base
            }
            Kind::Rect { r, .. } | Kind::Ellipse { r, .. } | Kind::Spotlight(r) => *r,
            Kind::Censor { r, .. } => *r,
            Kind::Text { at, ext, box_width, box_height, tail, boxed, frame, .. } => {
                if *boxed || frame.is_boxed() || tail.is_some() {
                    let b = text_callout_box_sized(*at, *ext, *box_width, *box_height, self.width);
                    if let Some(tip) = tail { b.union(&FRect::from_pts(*tip, *tip)) } else { b }
                } else {
                    let w = box_width.filter(|v| v.is_finite() && *v > 0.0).unwrap_or(ext.0).max(ext.0);
                    let h = box_height.filter(|v| v.is_finite() && *v > 0.0).unwrap_or(ext.1).max(ext.1);
                    FRect { l: at.0, t: at.1, r: at.0 + w, b: at.1 + h }
                }
            }
            Kind::Pencil { pts: v, .. } | Kind::Marker(v) => pts(v),
            Kind::Number { at, arrow, label, label_ext, .. } => {
                let disc = step_label_pill(*at, self.width, label, *label_ext, false)
                    .unwrap_or(FRect { l: at.0 - self.width, t: at.1 - self.width, r: at.0 + self.width, b: at.1 + self.width });
                if let Some(tip) = arrow {
                    disc.union(&FRect::from_pts(*at, *tip).inflate(number_arrow_width(self.width) / 2.0))
                } else {
                    disc
                }
            }
            Kind::Cursor { at, style } => cursor_bounds(*at, self.width, *style),
        };
        r.inflate(pad)
    }

    /// Whether `p` is on the item, within `tol` px.
    pub fn hit(&self, p: PtF, tol: f32) -> bool {
        let half = self.width / 2.0;
        match &self.kind {
            Kind::Arrow { a, b, head, text, text_size, font, align, .. } => {
                let reach = (half + tol).max(9.0);
                if dist_to_segment(p, *a, *b) <= reach {
                    return true;
                }
                arrow_text_layout(*a, *b, *head, self.width, text, *text_size, *font, *align).is_some_and(|lay| {
                    FRect { l: lay.box_origin.0, t: lay.box_origin.1, r: lay.box_origin.0 + lay.ext.0, b: lay.box_origin.1 + lay.ext.1 }.inflate(tol + 4.0).contains(p)
                })
            }
            Kind::Line { a, b, nodes, curve, .. } => {
                let reach = (half + tol).max(9.0);
                let c = sample_curve_mode(*a, nodes, *b, *curve);
                polyline_hit(&c, p, reach)
            }
            // (an outline is picked on its border, so that an item inside a big shape can still be picked)
            Kind::Rect { r, shape, sides, radius, fill, .. } => {
                if fill.is_some() {
                    return r.inflate(half + tol).contains(p) && point_in_mask(p, &match shape {
                        ShapeKind::Rect => MaskShape::RoundedRect { r: *r, radius: *radius, tail: None },
                        ShapeKind::Ellipse => MaskShape::Ellipse { r: *r },
                        ShapeKind::Polygon | ShapeKind::Star => MaskShape::Polygon { poly: shape_points_with_sides(*r, *shape, *sides, *radius), tail: None },
                    });
                }
                if *shape == ShapeKind::Rect && *radius <= 0.5 {
                    let outer = r.inflate(half + tol);
                    let inner = r.inflate(-(half + tol));
                    outer.contains(p) && !(inner.width() > 0.0 && inner.height() > 0.0 && inner.contains(p))
                } else {
                    let mut pts = shape_points_with_sides(*r, *shape, *sides, *radius);
                    if let Some(&f) = pts.first() {
                        pts.push(f);
                    }
                    polyline_hit(&pts, p, (half + tol).max(6.0))
                }
            }
            Kind::Ellipse { r, .. } => {
                let (cx, cy) = ((r.l + r.r) / 2.0, (r.t + r.b) / 2.0);
                let (rx, ry) = (r.width() / 2.0, r.height() / 2.0);
                if rx <= 0.0 || ry <= 0.0 {
                    return false;
                }
                let k = (((p.0 - cx) / rx).powi(2) + ((p.1 - cy) / ry).powi(2)).sqrt();
                let r_px = rx.min(ry);
                (k - 1.0).abs() * r_px <= half + tol
            }
            Kind::Text { at, ext, box_width, box_height, tail, boxed, frame, .. } => {
                if *boxed || frame.is_boxed() || tail.is_some() {
                    let b = text_callout_box_sized(*at, *ext, *box_width, *box_height, self.width);
                    let center = ((b.l + b.r) / 2.0, (b.t + b.b) / 2.0);
                    b.inflate(tol).contains(p) || tail.is_some_and(|tip| dist_to_segment(p, center, tip) <= 8.0 + tol)
                } else {
                    self.bounds().inflate(tol).contains(p)
                }
            }
            Kind::Censor { .. } | Kind::Spotlight(_) => self.bounds().inflate(tol).contains(p),
            Kind::Cursor { at, style } => cursor_bounds(*at, self.width, *style).inflate(tol).contains(p),
            Kind::Pencil { pts: v, smooth, .. } => {
                let sp = smooth_polyline(v, *smooth);
                polyline_hit(&sp, p, half + tol)
            }
            Kind::Marker(v) => polyline_hit(v, p, half * MARKER_FACTOR + tol),
            Kind::Number { at, arrow, label, label_ext, .. } => {
                ((p.0 - at.0).powi(2) + (p.1 - at.1).powi(2)).sqrt() <= self.width * 1.15 + tol
                    || arrow.is_some_and(|tip| dist_to_segment(p, *at, tip) <= self.width * 0.58 + tol)
                    || step_label_pill(*at, self.width, label, *label_ext, false).is_some_and(|pill| pill.inflate(tol).contains(p))
            }
        }
    }

    /// The same item moved by `d`.
    pub fn moved(&self, d: PtF) -> Item {
        let mv = |p: PtF| (p.0 + d.0, p.1 + d.1);
        let kind = match &self.kind {
            Kind::Arrow { a, b, head, head_shape, arrow_scale, style, dash_scale, text, text_size, text_color, font, align } => {
                Kind::Arrow { a: mv(*a), b: mv(*b), head: *head, head_shape: *head_shape, arrow_scale: *arrow_scale, style: *style, dash_scale: *dash_scale, text: text.clone(), text_size: *text_size, text_color: *text_color, font: *font, align: *align }
            }
            Kind::Line { a, b, nodes, curve, head, head_shape, arrow_scale, style, dash_scale } => Kind::Line { a: mv(*a), b: mv(*b), nodes: nodes.iter().map(|n| mv(*n)).collect(), curve: *curve, head: *head, head_shape: *head_shape, arrow_scale: *arrow_scale, style: *style, dash_scale: *dash_scale },
            Kind::Rect { r, shape, sides, radius, style, dash_scale, fill } => Kind::Rect { r: r.translate(d), shape: *shape, sides: *sides, radius: *radius, style: *style, dash_scale: *dash_scale, fill: *fill },
            Kind::Ellipse { r, style } => Kind::Ellipse { r: r.translate(d), style: *style },
            Kind::Text { at, text, ext, box_width, box_height, style, spans, align, tail, font, boxed, frame, radius, fill, text_color, border_color, border_width, border_style, dash_scale } => Kind::Text {
                at: mv(*at),
                text: text.clone(),
                ext: *ext,
                box_width: *box_width,
                box_height: *box_height,
                style: *style,
                spans: spans.clone(),
                align: *align,
                tail: tail.map(mv),
                font: *font,
                boxed: *boxed,
                frame: *frame,
                radius: *radius,
                fill: *fill,
                text_color: *text_color,
                border_color: *border_color,
                border_width: *border_width,
                border_style: *border_style,
                dash_scale: *dash_scale,
            },
            Kind::Pencil { pts: v, smooth, style, head, head_shape, arrow_scale, dash_scale } => Kind::Pencil {
                pts: v.iter().map(|p| mv(*p)).collect(),
                smooth: *smooth,
                style: *style,
                head: *head,
                head_shape: *head_shape,
                arrow_scale: *arrow_scale,
                dash_scale: *dash_scale,
            },
            Kind::Marker(v) => Kind::Marker(v.iter().map(|p| mv(*p)).collect()),
            Kind::Number { at, n, seq, custom_text, shape, radius, fill, text_color, border_color, border_width, border_style, dash_scale, arrow, label, label_ext } => Kind::Number {
                at: mv(*at),
                n: *n,
                seq: *seq,
                custom_text: custom_text.clone(),
                shape: *shape,
                radius: *radius,
                fill: *fill,
                text_color: *text_color,
                border_color: *border_color,
                border_width: *border_width,
                border_style: *border_style,
                dash_scale: *dash_scale,
                arrow: arrow.map(mv),
                label: label.clone(),
                label_ext: *label_ext,
            },
            Kind::Censor { r, mode, radius } => Kind::Censor { r: r.translate(d), mode: *mode, radius: *radius },
            Kind::Spotlight(r) => Kind::Spotlight(r.translate(d)),
            Kind::Cursor { at, style } => Kind::Cursor { at: mv(*at), style: *style },
        };
        Item { kind, ..self.clone() }
    }

    /// What the item can be dragged by besides its body: the two ends of a line or an arrow, the eight outer handles of a shape
    /// (aligned with `bounds()` so they track stroke width live), plus a `Grip::Move` handle for dragging from any tool.
    /// For `Kind::Number`, `Grip::Move` sits at the top-left outside corner and `Grip::End` at the bottom-right corner so the badge
    /// text is never obscured and the triangular tail can always be dragged out.
    pub fn grips(&self) -> Vec<(Grip, PtF)> {
        let b = self.bounds();
        let center = ((b.l + b.r) * 0.5, (b.t + b.b) * 0.5);
        match &self.kind {
            Kind::Number { at, arrow, .. } => {
                let r = self.width;
                let tail_handle = arrow.unwrap_or((at.0 + r * 0.85, at.1 + r * 0.85));
                vec![(Grip::Move, (at.0 - r - 6.0, at.1 - r - 6.0)), (Grip::End, tail_handle)]
            }
            Kind::Arrow { a, b, .. } => vec![(Grip::Start, *a), (Grip::End, *b), (Grip::Move, center)],
            Kind::Line { a, b, nodes, .. } => {
                let mut v = vec![(Grip::Start, *a)];
                for (i, n) in nodes.iter().enumerate() {
                    v.push((Grip::Node(i), *n));
                }
                v.push((Grip::End, *b));
                v.push((Grip::Move, center));
                v
            }
            Kind::Text { at, ext, box_width, box_height, tail, boxed, frame, .. } => {
                let mut g = Vec::new();
                if *boxed || frame.is_boxed() || tail.is_some() || box_width.is_some() || box_height.is_some() {
                    let tb = text_callout_box_sized(*at, *ext, *box_width, *box_height, self.width);
                    for (h, p) in handle_points(tb) {
                        g.push((Grip::Edge(h), p));
                    }
                }
                if let Some(tip) = tail {
                    g.push((Grip::End, *tip));
                }
                g.push((Grip::Move, center));
                g
            }
            Kind::Rect { .. } | Kind::Ellipse { .. } | Kind::Spotlight(_) | Kind::Censor { .. } => {
                let mut g: Vec<(Grip, PtF)> = handle_points(b).into_iter().map(|(h, p)| (Grip::Edge(h), p)).collect();
                g.push((Grip::Move, center));
                g
            }
            _ => vec![(Grip::Move, center)],
        }
    }

    /// The item with one grip dragged to `p` (`square`: Shift, keeps a rectangle square and a line on a 45 degree step).
    pub fn with_grip(&self, grip: Grip, p: PtF, square: bool) -> Item {
        let kind = match (&self.kind, grip) {
            (Kind::Arrow { b, head, head_shape, arrow_scale, style, dash_scale, text, text_size, text_color, font, align, .. }, Grip::Start) => Kind::Arrow {
                a: if square { constrain_line(*b, p) } else { p },
                b: *b,
                head: *head,
                head_shape: *head_shape,
                arrow_scale: *arrow_scale,
                style: *style,
                dash_scale: *dash_scale,
                text: text.clone(),
                text_size: *text_size,
                text_color: *text_color,
                font: *font,
                align: *align,
            },
            (Kind::Arrow { a, head, head_shape, arrow_scale, style, dash_scale, text, text_size, text_color, font, align, .. }, Grip::End) => Kind::Arrow {
                a: *a,
                b: if square { constrain_line(*a, p) } else { p },
                head: *head,
                head_shape: *head_shape,
                arrow_scale: *arrow_scale,
                style: *style,
                dash_scale: *dash_scale,
                text: text.clone(),
                text_size: *text_size,
                text_color: *text_color,
                font: *font,
                align: *align,
            },
            (Kind::Line { b, nodes, curve, head, head_shape, arrow_scale, style, dash_scale, .. }, Grip::Start) => {
                Kind::Line { a: if square { constrain_line(*b, p) } else { p }, b: *b, nodes: nodes.clone(), curve: *curve, head: *head, head_shape: *head_shape, arrow_scale: *arrow_scale, style: *style, dash_scale: *dash_scale }
            }
            (Kind::Line { a, nodes, curve, head, head_shape, arrow_scale, style, dash_scale, .. }, Grip::End) => {
                Kind::Line { a: *a, b: if square { constrain_line(*a, p) } else { p }, nodes: nodes.clone(), curve: *curve, head: *head, head_shape: *head_shape, arrow_scale: *arrow_scale, style: *style, dash_scale: *dash_scale }
            }
            (Kind::Line { a, b, nodes, curve, head, head_shape, arrow_scale, style, dash_scale }, Grip::Node(ix)) => {
                let mut ns = nodes.clone();
                if let Some(slot) = ns.get_mut(ix) {
                    *slot = p;
                }
                Kind::Line { a: *a, b: *b, nodes: ns, curve: *curve, head: *head, head_shape: *head_shape, arrow_scale: *arrow_scale, style: *style, dash_scale: *dash_scale }
            }
            (Kind::Number { n, seq, custom_text, shape, radius, fill, text_color, border_color, border_width, border_style, dash_scale, arrow: Some(tip), label, label_ext, .. }, Grip::Start) => Kind::Number {
                at: if square { constrain_line(*tip, p) } else { p },
                n: *n,
                seq: *seq,
                custom_text: custom_text.clone(),
                shape: *shape,
                radius: *radius,
                fill: *fill,
                text_color: *text_color,
                border_color: *border_color,
                border_width: *border_width,
                border_style: *border_style,
                dash_scale: *dash_scale,
                arrow: Some(*tip),
                label: label.clone(),
                label_ext: *label_ext,
            },
            (Kind::Number { at, n, seq, custom_text, shape, radius, fill, text_color, border_color, border_width, border_style, dash_scale, arrow: _, label, label_ext }, Grip::End) => {
                let target = if square { constrain_line(*at, p) } else { p };
                let dist = ((target.0 - at.0).powi(2) + (target.1 - at.1).powi(2)).sqrt();
                Kind::Number {
                    at: *at,
                    n: *n,
                    seq: *seq,
                    custom_text: custom_text.clone(),
                    shape: *shape,
                    radius: *radius,
                    fill: *fill,
                    text_color: *text_color,
                    border_color: *border_color,
                    border_width: *border_width,
                    border_style: *border_style,
                    dash_scale: *dash_scale,
                    arrow: if dist > self.width * 1.15 { Some(target) } else { None },
                    label: label.clone(),
                    label_ext: *label_ext,
                }
            }
            (Kind::Text { at, text, ext, box_width, box_height, style, spans, align, tail: Some(_), font, boxed, frame, radius, fill, text_color, border_color, border_width, border_style, dash_scale }, Grip::End) => {
                let b = text_callout_box_sized(*at, *ext, *box_width, *box_height, self.width);
                let center = ((b.l + b.r) / 2.0, (b.t + b.b) / 2.0);
                Kind::Text {
                    at: *at,
                    text: text.clone(),
                    ext: *ext,
                    box_width: *box_width,
                    box_height: *box_height,
                    style: *style,
                    spans: spans.clone(),
                    align: *align,
                    tail: Some(if square { constrain_line(center, p) } else { p }),
                    font: *font,
                    boxed: *boxed,
                    frame: *frame,
                    radius: *radius,
                    fill: *fill,
                    text_color: *text_color,
                    border_color: *border_color,
                    border_width: *border_width,
                    border_style: *border_style,
                    dash_scale: *dash_scale,
                }
            }
            (Kind::Text { at, text, ext, box_width, box_height, style, spans, align, tail, font, boxed, frame, radius, fill, text_color, border_color, border_width, border_style, dash_scale }, Grip::Edge(h)) => {
                let cur_box = text_callout_box_sized(*at, *ext, *box_width, *box_height, self.width);
                let pad_x = (self.width * 0.45).max(8.0);
                let pad_y = (self.width * 0.30).max(5.0);
                let next_box = resize_rect(cur_box, h, p, false);
                let bw = (next_box.width() - pad_x * 2.0).max(24.0);
                let next_ext = text_extent_styled(text, self.width, *font, *style, Some(bw));
                let bh = (next_box.height() - pad_y * 2.0).max(24.0);
                let final_h = bh.max(next_ext.1);
                let next_at = match h {
                    Handle::W | Handle::NW | Handle::SW => (
                        next_box.r - pad_x - bw,
                        if matches!(h, Handle::NW) { next_box.b - pad_y - final_h } else { at.1 },
                    ),
                    Handle::N | Handle::NE => (at.0, next_box.b - pad_y - final_h),
                    _ => *at,
                };
                Kind::Text {
                    at: next_at,
                    text: text.clone(),
                    ext: next_ext,
                    box_width: Some(bw),
                    box_height: Some(bh),
                    style: *style,
                    spans: spans.clone(),
                    align: *align,
                    tail: *tail,
                    font: *font,
                    boxed: *boxed,
                    frame: *frame,
                    radius: *radius,
                    fill: *fill,
                    text_color: *text_color,
                    border_color: *border_color,
                    border_width: *border_width,
                    border_style: *border_style,
                    dash_scale: *dash_scale,
                }
            }
            (Kind::Rect { r, shape, sides, radius, style, dash_scale, fill }, Grip::Edge(h)) => {
                let half = self.width * 0.5;
                let outer = resize_rect(r.inflate(half), h, p, square);
                let mx = (outer.l + outer.r) * 0.5;
                let my = (outer.t + outer.b) * 0.5;
                let nr = FRect {
                    l: (outer.l + half).min(mx),
                    t: (outer.t + half).min(my),
                    r: (outer.r - half).max(mx),
                    b: (outer.b - half).max(my),
                };
                Kind::Rect { r: nr, shape: *shape, sides: *sides, radius: *radius, style: *style, dash_scale: *dash_scale, fill: *fill }
            }
            (Kind::Ellipse { r, style }, Grip::Edge(h)) => {
                let half = self.width * 0.5;
                let outer = resize_rect(r.inflate(half), h, p, square);
                let mx = (outer.l + outer.r) * 0.5;
                let my = (outer.t + outer.b) * 0.5;
                let nr = FRect {
                    l: (outer.l + half).min(mx),
                    t: (outer.t + half).min(my),
                    r: (outer.r - half).max(mx),
                    b: (outer.b - half).max(my),
                };
                Kind::Ellipse { r: nr, style: *style }
            }
            (Kind::Spotlight(r), Grip::Edge(h)) => Kind::Spotlight(resize_rect(*r, h, p, square)),
            (Kind::Censor { r, mode, radius }, Grip::Edge(h)) => Kind::Censor { r: resize_rect(*r, h, p, square), mode: *mode, radius: *radius },
            (k, _) => k.clone(),
        };
        Item { kind, ..self.clone() }
    }
}

/// Which part of an item or of the snip's rectangle is being dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    Start,
    End,
    Node(usize),
    Edge(Handle),
    Move,
}

/// The eight handles of a rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    N,
    S,
    E,
    W,
    NE,
    NW,
    SE,
    SW,
}

pub fn handle_points(r: FRect) -> [(Handle, PtF); 8] {
    let (mx, my) = ((r.l + r.r) / 2.0, (r.t + r.b) / 2.0);
    [(Handle::NW, (r.l, r.t)), (Handle::N, (mx, r.t)), (Handle::NE, (r.r, r.t)), (Handle::E, (r.r, my)), (Handle::SE, (r.r, r.b)), (Handle::S, (mx, r.b)), (Handle::SW, (r.l, r.b)), (Handle::W, (r.l, my))]
}

/// `r` with the handle `h` dragged to `p`. Dragging past the opposite side flips the rectangle (it is normalised). `square` keeps the
/// sides equal for a corner handle.
pub fn resize_rect(r: FRect, h: Handle, p: PtF, square: bool) -> FRect {
    let (mut l, mut t, mut rr, mut b) = (r.l, r.t, r.r, r.b);
    match h {
        Handle::N => t = p.1,
        Handle::S => b = p.1,
        Handle::E => rr = p.0,
        Handle::W => l = p.0,
        Handle::NE => {
            rr = p.0;
            t = p.1;
        }
        Handle::NW => {
            l = p.0;
            t = p.1;
        }
        Handle::SE => {
            rr = p.0;
            b = p.1;
        }
        Handle::SW => {
            l = p.0;
            b = p.1;
        }
    }
    if square && matches!(h, Handle::NE | Handle::NW | Handle::SE | Handle::SW) {
        // the corner opposite the handle stays; the dragged corner goes to the square of the longer side
        let (ax, ay) = match h {
            Handle::NE => (r.l, r.b),
            Handle::NW => (r.r, r.b),
            Handle::SE => (r.l, r.t),
            _ => (r.r, r.t),
        };
        let q = constrain_square((ax, ay), p);
        return FRect::from_pts((ax, ay), q);
    }
    FRect { l: l.min(rr), t: t.min(b), r: l.max(rr), b: t.max(b) }
}

/// How an arrow is drawn: the shaft ends where the head begins, and the head is the filled triangle `tip`, `left`, `right`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArrowGeom {
    pub shaft_end: PtF,
    pub tip: PtF,
    pub left: PtF,
    pub right: PtF,
}

/// The arrow from `a` to `b` with stroke `width` and independent head scale `arrow_scale` (`0.5..=2.5`).
pub fn arrow_shape_scaled(a: PtF, b: PtF, width: f32, arrow_scale: f32) -> ArrowGeom {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = (dx * dx + dy * dy).sqrt();
    if len <= f32::EPSILON {
        return ArrowGeom { shaft_end: b, tip: b, left: b, right: b };
    }
    let (ux, uy) = (dx / len, dy / len);
    let w = if width.is_finite() { width.max(1.0) } else { 4.0 };
    let sc = if arrow_scale.is_finite() { arrow_scale.clamp(0.5, 2.5) } else { 1.0 };
    let head = ((w * 3.8).max(8.0) * sc).min(len * 0.75);
    let half = ((w * 1.9).max(4.5) * sc).min(head * 0.52);
    let base = (b.0 - ux * head, b.1 - uy * head);
    ArrowGeom { shaft_end: (b.0 - ux * head * 0.8, b.1 - uy * head * 0.8), tip: b, left: (base.0 - uy * half, base.1 + ux * half), right: (base.0 + uy * half, base.1 - ux * half) }
}

/// The arrow from `a` to `b` with a stroke of `width` (default scale 1.0).
/// The overlay and the file both use this, so the two heads are the same.
pub fn arrow_shape(a: PtF, b: PtF, width: f32) -> ArrowGeom {
    arrow_shape_scaled(a, b, width, 1.0)
}

/// Connector arrows between consecutive numbered markers (`1 -> 2 -> 3`), trimmed to their circle edges.
/// Overlapping or nearly-touching circles are skipped.
pub fn step_connectors(items: &[Item]) -> Vec<(PtF, PtF, Color, f32)> {
    let mut steps: Vec<(u32, PtF, f32, Color, Option<FRect>)> = items
        .iter()
        .filter_map(|it| match &it.kind {
            Kind::Number { at, n, label, label_ext, .. } => Some((*n, *at, it.width, it.color, step_label_pill(*at, it.width, label, *label_ext, false))),
            _ => None,
        })
        .collect();
    steps.sort_by_key(|s| s.0);
    let mut out = Vec::new();
    for pair in steps.windows(2) {
        let (_, a_at, a_w, a_col, a_pill) = pair[0];
        let (_, b_at, b_w, _, b_pill) = pair[1];
        let (dx, dy) = (b_at.0 - a_at.0, b_at.1 - a_at.1);
        let dist = (dx * dx + dy * dy).sqrt();
        if dist > f32::EPSILON {
            let (ux, uy) = (dx / dist, dy / dist);
            // a labeled marker reaches further to its right than its circle: the arrow stops at the pill, not hidden under it
            let a_out = step_exit(a_at, a_w, a_pill, (ux, uy));
            let b_out = step_exit(b_at, b_w, b_pill, (-ux, -uy));
            if dist <= a_out + b_out + 6.0 {
                continue;
            }
            let start = (a_at.0 + ux * (a_out + 2.0), a_at.1 + uy * (a_out + 2.0));
            let end = (b_at.0 - ux * (b_out + 2.0), b_at.1 - uy * (b_out + 2.0));
            let stroke_w = (a_w * 0.18).max(2.0);
            out.push((start, end, a_col, stroke_w));
        }
    }
    out
}

/// How far the ray from a marker's centre along the unit vector `dir` stays inside the marker (its circle, or its label pill).
fn step_exit(at: PtF, radius: f32, pill: Option<FRect>, dir: PtF) -> f32 {
    match pill {
        Some(p) if dir.0 > 0.0 => {
            let side = (p.r - at.0) / dir.0;
            let cap = if dir.1 == 0.0 { f32::INFINITY } else { radius / dir.1.abs() };
            side.min(cap).max(radius)
        }
        _ => radius,
    }
}

/// Dash/dot/dash-dot intervals in device px scaled by `scale` (`0.5..=3.0`).
pub fn dash_pattern_scaled(style: StrokeStyle, width: f32, scale: f32) -> Option<Vec<f32>> {
    let w = if width.is_finite() { width.max(1.0) } else { 2.0 };
    let sc = if scale.is_finite() { scale.clamp(0.5, 3.0) } else { 1.0 };
    let dot = w.max(1.5);
    match style {
        StrokeStyle::Solid => None,
        StrokeStyle::Dash => Some(vec![w * 3.2 * sc, w * 2.0 * sc]),
        StrokeStyle::Dot => Some(vec![0.05, (w * 2.2 * sc).max(w + 2.0)]),
        StrokeStyle::DashDot => Some(vec![w * 3.4 * sc, w * 1.6 * sc, dot, (w * 1.6 * sc).max(1.5)]),
    }
}

/// Dash/dot/dash-dot intervals in device px for a given `StrokeStyle` and stroke `width` (scale 1.0).
#[allow(dead_code)]
pub fn dash_pattern(style: StrokeStyle, width: f32) -> Option<Vec<f32>> {
    dash_pattern_scaled(style, width, 1.0)
}

/// Rounds every corner of a closed polygon with circular-arc fillets of radius `radius`.
pub fn round_polygon(verts: &[PtF], radius: f32) -> Vec<PtF> {
    let n = verts.len();
    if n < 3 || !radius.is_finite() || radius <= 0.5 {
        return verts.to_vec();
    }
    const SEG: usize = 5;
    let mut out = Vec::with_capacity(n * (SEG + 1));
    for i in 0..n {
        let prev = verts[(i + n - 1) % n];
        let curr = verts[i];
        let next = verts[(i + 1) % n];
        let (v1x, v1y) = (prev.0 - curr.0, prev.1 - curr.1);
        let (v2x, v2y) = (next.0 - curr.0, next.1 - curr.1);
        let l1 = (v1x * v1x + v1y * v1y).sqrt();
        let l2 = (v2x * v2x + v2y * v2y).sqrt();
        if !l1.is_finite() || !l2.is_finite() || l1 <= f32::EPSILON || l2 <= f32::EPSILON {
            out.push(curr);
            continue;
        }
        let (u1x, u1y) = (v1x / l1, v1y / l1);
        let (u2x, u2y) = (v2x / l2, v2y / l2);
        let dot = (u1x * u2x + u1y * u2y).clamp(-1.0, 1.0);
        let half_ang = (dot.acos()) * 0.5;
        let tan_half = half_ang.tan();
        if !tan_half.is_finite() || tan_half.abs() < 1e-3 {
            out.push(curr);
            continue;
        }
        let max_trim = (l1.min(l2) * 0.45).max(0.0);
        let trim = (radius / tan_half.abs()).min(max_trim);
        if trim <= 0.25 {
            out.push(curr);
            continue;
        }
        let p_start = (curr.0 + u1x * trim, curr.1 + u1y * trim);
        let p_end = (curr.0 + u2x * trim, curr.1 + u2y * trim);
        // Quadratic Bezier fillet from p_start -> curr -> p_end is smooth, fast, and never flips orientation.
        for s in 0..=SEG {
            let t = s as f32 / SEG as f32;
            let mt = 1.0 - t;
            out.push((mt * mt * p_start.0 + 2.0 * mt * t * curr.0 + t * t * p_end.0, mt * mt * p_start.1 + 2.0 * mt * t * curr.1 + t * t * p_end.1));
        }
    }
    out
}

/// Generates regular polygon vertices (`3..=10` sides) inscribed in `r`.
pub fn polygon_points(r: FRect, sides: u8, radius: f32) -> Vec<PtF> {
    let w = r.width();
    let h = r.height();
    if w <= 0.0 || h <= 0.0 {
        return Vec::new();
    }
    let n = sides.clamp(3, 10) as usize;
    let (cx, cy) = ((r.l + r.r) * 0.5, (r.t + r.b) * 0.5);
    let (rx, ry) = (w * 0.5, h * 0.5);
    let verts: Vec<PtF> = (0..n)
        .map(|i| {
            let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::TAU / n as f32;
            (cx + rx * a.cos(), cy + ry * a.sin())
        })
        .collect();
    round_polygon(&verts, radius)
}

/// Generates star vertices (`3..=10` outer points) inscribed in `r`.
pub fn star_points(r: FRect, points: u8, radius: f32) -> Vec<PtF> {
    let w = r.width();
    let h = r.height();
    if w <= 0.0 || h <= 0.0 {
        return Vec::new();
    }
    let n = points.clamp(3, 10) as usize;
    let (cx, cy) = ((r.l + r.r) * 0.5, (r.t + r.b) * 0.5);
    let (rx, ry) = (w * 0.5, h * 0.5);
    let mut verts = Vec::with_capacity(n * 2);
    for i in 0..(n * 2) {
        let ang = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / n as f32;
        let k = if i % 2 == 0 { 1.0 } else { 0.42 };
        verts.push((cx + rx * k * ang.cos(), cy + ry * k * ang.sin()));
    }
    round_polygon(&verts, radius)
}

/// Generates closed polygon vertices for any `ShapeKind` with explicit `sides` (`3..=10`).
pub fn shape_points_with_sides(r: FRect, shape: ShapeKind, sides: u8, radius: f32) -> Vec<PtF> {
    let w = r.width();
    let h = r.height();
    if w <= 0.0 || h <= 0.0 {
        return Vec::new();
    }
    let (cx, cy) = ((r.l + r.r) * 0.5, (r.t + r.b) * 0.5);
    match shape {
        ShapeKind::Rect => rounded_rect_points(r, radius),
        ShapeKind::Ellipse => {
            let (rx, ry) = (w * 0.5, h * 0.5);
            let n = 96usize;
            (0..n).map(|i| { let a = i as f32 / n as f32 * std::f32::consts::TAU; (cx + rx * a.cos(), cy + ry * a.sin()) }).collect()
        }
        ShapeKind::Polygon => polygon_points(r, sides, radius),
        ShapeKind::Star => star_points(r, sides, radius),
    }
}

/// Generates closed polygon vertices for any `ShapeKind` using default side count (`6` polygon / `5` star).
pub fn shape_points(r: FRect, shape: ShapeKind, radius: f32) -> Vec<PtF> {
    let def_sides = match shape {
        ShapeKind::Polygon => 6,
        ShapeKind::Star => 5,
        _ => 4,
    };
    shape_points_with_sides(r, shape, def_sides, radius)
}

/// Generates polyline vertices around a rectangle (with high-resolution smooth rounded corners).
pub fn rounded_rect_points(r: FRect, radius: f32) -> Vec<PtF> {
    let w = r.width();
    let h = r.height();
    if w <= 0.0 || h <= 0.0 {
        return Vec::new();
    }
    let rad = if radius.is_finite() { radius.clamp(0.0, w.min(h) / 2.0) } else { 0.0 };
    if rad <= 0.5 {
        return vec![(r.l, r.t), (r.r, r.t), (r.r, r.b), (r.l, r.b)];
    }
    const SEG: usize = 14;
    let mut pts = Vec::with_capacity(4 * (SEG + 1));
    let corners = [
        (r.r - rad, r.t + rad, -std::f32::consts::FRAC_PI_2, 0.0),
        (r.r - rad, r.b - rad, 0.0, std::f32::consts::FRAC_PI_2),
        (r.l + rad, r.b - rad, std::f32::consts::FRAC_PI_2, std::f32::consts::PI),
        (r.l + rad, r.t + rad, std::f32::consts::PI, std::f32::consts::PI + std::f32::consts::FRAC_PI_2),
    ];
    for (cx, cy, a0, a1) in corners {
        for i in 0..=SEG {
            let t = i as f32 / SEG as f32;
            let a = a0 + (a1 - a0) * t;
            pts.push((cx + rad * a.cos(), cy + rad * a.sin()));
        }
    }
    pts
}

/// Splits a polyline into drawn dash sub-polylines matching `dash_pattern_scaled(style, width, scale)`.
pub fn patterned_polyline_scaled(pts: &[PtF], closed: bool, style: StrokeStyle, width: f32, scale: f32) -> Vec<Vec<PtF>> {
    if pts.len() < 2 {
        return Vec::new();
    }
    let Some(pat) = dash_pattern_scaled(style, width, scale) else {
        let mut all = pts.to_vec();
        if closed && let Some(&f) = pts.first() {
            all.push(f);
        }
        return vec![all];
    };
    let mut out: Vec<Vec<PtF>> = Vec::new();
    let mut cur: Vec<PtF> = Vec::new();
    let mut pat_ix = 0usize;
    let mut draw = true;
    let mut rem = pat[0];
    let seg_count = if closed { pts.len() } else { pts.len() - 1 };

    for i in 0..seg_count {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let seg_len = (dx * dx + dy * dy).sqrt();
        if !seg_len.is_finite() || seg_len <= f32::EPSILON {
            continue;
        }
        let mut walked = 0.0f32;
        while walked < seg_len - f32::EPSILON {
            let step = rem.min(seg_len - walked);
            let t0 = walked / seg_len;
            let t1 = (walked + step) / seg_len;
            let p0 = (a.0 + dx * t0, a.1 + dy * t0);
            let p1 = (a.0 + dx * t1, a.1 + dy * t1);
            if draw {
                if cur.is_empty() {
                    cur.push(p0);
                }
                cur.push(p1);
            }
            walked += step;
            rem -= step;
            if rem <= f32::EPSILON {
                if draw && cur.len() >= 2 {
                    out.push(std::mem::take(&mut cur));
                }
                pat_ix = (pat_ix + 1) % pat.len();
                draw = pat_ix % 2 == 0;
                rem = pat[pat_ix];
            }
        }
    }
    if draw && cur.len() >= 2 {
        out.push(cur);
    }
    out
}

/// Convenience wrapper with default `dash_scale = 1.0`.
#[allow(dead_code)]
pub fn patterned_polyline(pts: &[PtF], closed: bool, style: StrokeStyle, width: f32) -> Vec<Vec<PtF>> {
    patterned_polyline_scaled(pts, closed, style, width, 1.0)
}

/// Splits segment `a -> b` into dash segments of length `dash` separated by `gap`.
pub fn dashed_segments(a: PtF, b: PtF, dash: f32, gap: f32) -> Vec<(PtF, PtF)> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = (dx * dx + dy * dy).sqrt();
    if len <= f32::EPSILON || dash <= 0.0 {
        return Vec::new();
    }
    let (ux, uy) = (dx / len, dy / len);
    let step = dash + gap.max(0.0);
    let mut out = Vec::new();
    let mut pos = 0.0;
    while pos < len {
        let end = (pos + dash).min(len);
        out.push(((a.0 + ux * pos, a.1 + uy * pos), (a.0 + ux * end, a.1 + uy * end)));
        pos += step;
    }
    out
}

/// The distance from `p` to the segment `a`-`b`.
pub fn dist_to_segment(p: PtF, a: PtF, b: PtF) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    if len2 <= f32::EPSILON {
        return ((p.0 - a.0).powi(2) + (p.1 - a.1).powi(2)).sqrt();
    }
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0);
    let (qx, qy) = (a.0 + t * dx, a.1 + t * dy);
    ((p.0 - qx).powi(2) + (p.1 - qy).powi(2)).sqrt()
}

fn polyline_hit(v: &[PtF], p: PtF, reach: f32) -> bool {
    match v {
        [] => false,
        [only] => ((p.0 - only.0).powi(2) + (p.1 - only.1).powi(2)).sqrt() <= reach,
        _ => v.windows(2).any(|w| dist_to_segment(p, w[0], w[1]) <= reach),
    }
}

/// Shift on a line: the end goes to the nearest of the eight directions at 45 degree steps, the length kept.
pub fn constrain_line(from: PtF, to: PtF) -> PtF {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let len = (dx * dx + dy * dy).sqrt();
    if len == 0.0 {
        return to;
    }
    let step = std::f32::consts::FRAC_PI_4;
    let ang = (dy.atan2(dx) / step).round() * step;
    (from.0 + len * ang.cos(), from.1 + len * ang.sin())
}

/// Shift on a highlighter marker: snaps strictly horizontal or vertical along the dominant axis.
pub fn constrain_hv(from: PtF, to: PtF) -> PtF {
    if (to.0 - from.0).abs() >= (to.1 - from.1).abs() {
        (to.0, from.1)
    } else {
        (from.0, to.1)
    }
}

/// Shift on a rectangle or an ellipse: the far corner goes to where the sides are equal (the longer one wins).
pub fn constrain_square(from: PtF, to: PtF) -> PtF {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let side = dx.abs().max(dy.abs());
    (from.0 + side * dx.signum_or(1.0), from.1 + side * dy.signum_or(1.0))
}

trait SignumOr {
    fn signum_or(self, zero: f32) -> f32;
}
impl SignumOr for f32 {
    fn signum_or(self, zero: f32) -> f32 {
        if self == 0.0 { zero } else { self.signum() }
    }
}

/// What `outer` leaves when the `holes` are taken out of it, as rectangles (the dim of the spotlights: the same for the picture and for
/// the screen, and no fill rule to get wrong when two holes overlap).
pub fn subtract_rects(outer: FRect, holes: &[FRect]) -> Vec<FRect> {
    let mut pieces = vec![outer];
    for h in holes {
        let mut next = Vec::new();
        for p in pieces {
            let Some(i) = p.intersect(h) else {
                next.push(p);
                continue;
            };
            // the four bands around the intersection
            for q in [FRect { l: p.l, t: p.t, r: p.r, b: i.t }, FRect { l: p.l, t: i.b, r: p.r, b: p.b }, FRect { l: p.l, t: i.t, r: i.l, b: i.b }, FRect { l: i.r, t: i.t, r: p.r, b: i.b }] {
                if q.width() > 0.0 && q.height() > 0.0 {
                    next.push(q);
                }
            }
        }
        pieces = next;
    }
    pieces
}

// ------------------------------------------------------------------------------------------------------------------ the document

/// One state of the history: what an undo brings back.
#[derive(Clone, Debug)]
struct Snap {
    sel: Rect,
    items: Vec<Item>,
    next_id: u32,
}

const HISTORY: usize = 100;

#[derive(Clone, Debug)]
pub struct Doc {
    /// The snip's rectangle in the virtual screen.
    pub sel: Rect,
    /// The virtual screen: the rectangle may not leave it.
    pub limit: Rect,
    /// Device pixels per logical pixel where the snip began.
    pub unit: f32,
    pub items: Vec<Item>,
    next_id: u32,
    pub selected: Option<u32>,
    pub tool: Tool,
    pub color: Color,
    /// The colour the picker took last (the "custom" swatch).
    pub custom: Option<Color>,
    /// Up to 4 recently picked colors rendered in the open right side of the bar (never shifting the 11 default swatches).
    pub picked_colors: Vec<Color>,
    /// 0, 1 or 2: the three sizes.
    pub size: usize,
    /// Corner radius for new `Kind::Rect` items (device px, adjusted with Ctrl+scroll wheel).
    pub rect_radius: f32,
    /// Corner radius for new `Kind::Censor` items (device px, adjusted with Ctrl+scroll wheel).
    pub censor_radius: f32,
    pub shape_kind: ShapeKind,
    pub poly_sides: u8,
    pub star_points: u8,
    pub rect_fill: Option<FillStyle>,
    pub dash_scale: f32,
    pub copied_format: Option<ItemFormat>,
    pub stroke_style: StrokeStyle,
    pub arrow_head: ArrowEnds,
    pub line_head: ArrowEnds,
    pub pen_head: ArrowEnds,
    pub arrow_shape: ArrowShape,
    pub line_shape: ArrowShape,
    pub pen_shape: ArrowShape,
    pub curve_mode: CurveMode,
    pub arrow_scale: f32,
    pub pen_smooth: u8,
    pub arrow_text_size: f32,
    pub arrow_text_align: ArrowTextAlign,
    pub font: FontFamily,
    pub opacity: f32,
    pub shadow: bool,
    pub shadow_opacity: f32,
    pub shadow_blur: f32,
    pub text_boxed: bool,
    pub text_frame: TextFrame,
    pub text_radius: f32,
    pub text_style: TextStyleFlags,
    pub text_align: TextAlign,
    pub fill_style: FillStyle,
    pub text_color: Option<Color>,
    pub border_color: Option<Color>,
    pub border_width: f32,
    pub border_style: StrokeStyle,
    pub color_target: ColorTarget,
    pub step_shape: StepShape,
    pub step_seq: StepSeq,
    pub step_radius: f32,
    pub connect_head: ArrowEnds,
    pub connect_shape: ArrowShape,
    pub connect_width: f32,
    pub connect_arrow_scale: f32,
    pub connect_style: StrokeStyle,
    pub connect_dash_scale: f32,
    pub cursor_style: CursorStyle,
    /// Cursor position captured at screenshot start so first switch to `Tool::Cursor` auto-stamps it.
    pub captured_cursor: Option<PtF>,
    pub captured_cursor_placed: bool,
    /// Brief 0.9s Micro-HUD feedback shown near pointer after wheel adjustment.
    pub wheel_hud: Option<(String, std::time::Instant)>,
    stroke_w: f32,
    text_w: f32,
    number_w: f32,
    censor_w: f32,
    cursor_w: f32,
    pub censor: CensorMode,
    /// Per-tool saved style presets so changing one tool's options never bleeds into another.
    presets: Vec<(Tool, ToolPreset)>,
    /// Whether consecutive numbered markers (`1 -> 2 -> 3`) are linked with connector arrows.
    pub connect_steps: bool,
    /// The item being drawn now (not in `items` until the button comes up).
    pub draft: Option<Item>,
    /// The rectangle the crop tool is dragging (the snip's rectangle becomes it when the button comes up).
    pub crop_draft: Option<FRect>,
    /// The text item being typed into.
    pub editing: Option<u32>,
    /// The text item being edited was made by this edit (an empty one is dropped, and the history entry of its making with it).
    edit_fresh: bool,
    undo: Vec<Snap>,
    redo: Vec<Snap>,
}

/// Per-tool remembered options so adjusting one tool never alters another tool's state.
#[derive(Clone, Debug)]
struct ToolPreset {
    color: Color,
    stroke_w: f32,
    text_w: f32,
    number_w: f32,
    censor_w: f32,
    censor_radius: f32,
    cursor_w: f32,
    opacity: f32,
    shadow: bool,
    stroke_style: StrokeStyle,
    dash_scale: f32,
    arrow_scale: f32,
    fill_style: FillStyle,
    rect_fill: Option<FillStyle>,
    text_color: Option<Color>,
    border_color: Option<Color>,
    border_width: f32,
    border_style: StrokeStyle,
    font: FontFamily,
    text_style: TextStyleFlags,
    text_align: TextAlign,
}

/// Snapshot of visual style copied by Format Painter (`EE`).
#[derive(Clone, Debug, PartialEq)]
pub struct ItemFormat {
    pub color: Color,
    pub width: f32,
    pub opacity: f32,
    pub shadow: bool,
    pub shadow_opacity: f32,
    pub shadow_blur: f32,
    pub stroke_style: StrokeStyle,
    pub dash_scale: f32,
    pub arrow_head: ArrowEnds,
    pub arrow_shape: ArrowShape,
    pub arrow_scale: f32,
    pub curve_mode: CurveMode,
    pub font: FontFamily,
    pub text_style: TextStyleFlags,
    pub text_align: TextAlign,
    pub fill_style: FillStyle,
    pub text_color: Option<Color>,
    pub border_color: Option<Color>,
    pub border_width: f32,
    pub border_style: StrokeStyle,
    pub radius: f32,
    pub shape: ShapeKind,
    pub step_shape: StepShape,
    pub step_seq: StepSeq,
    pub cursor_style: CursorStyle,
}

impl Doc {
    pub fn new(sel: Rect, limit: Rect, unit: f32, color: Color) -> Doc {
        let unit = if unit.is_finite() && unit > 0.0 { unit } else { 1.0 };
        Doc {
            sel,
            limit,
            unit,
            items: Vec::new(),
            next_id: 1,
            selected: None,
            tool: Tool::Select,
            color,
            custom: None,
            picked_colors: Vec::new(),
            size: 1,
            rect_radius: 0.0,
            censor_radius: 0.0,
            shape_kind: ShapeKind::Rect,
            poly_sides: 6,
            star_points: 5,
            rect_fill: None,
            dash_scale: 1.0,
            copied_format: None,
            stroke_style: StrokeStyle::Solid,
            arrow_head: ArrowEnds::Both,
            line_head: ArrowEnds::None,
            pen_head: ArrowEnds::None,
            arrow_shape: ArrowShape::Filled,
            line_shape: ArrowShape::Filled,
            pen_shape: ArrowShape::Filled,
            curve_mode: CurveMode::CatmullRom,
            arrow_scale: 1.0,
            pen_smooth: 2,
            arrow_text_size: 16.0 * unit,
            arrow_text_align: ArrowTextAlign::Horizontal,
            font: FontFamily::Sans,
            opacity: 1.0,
            shadow: false,
            shadow_opacity: SHADOW_OPACITY_DEFAULT,
            shadow_blur: SHADOW_BLUR_DEFAULT * unit,
            text_boxed: false,
            text_frame: TextFrame::Plain,
            text_radius: 8.0 * unit,
            text_style: TextStyleFlags::default(),
            text_align: TextAlign::Left,
            fill_style: FillStyle::Solid,
            text_color: None,
            border_color: None,
            border_width: 0.0,
            border_style: StrokeStyle::Solid,
            color_target: ColorTarget::Primary,
            step_shape: StepShape::Circle,
            step_seq: StepSeq::Digits,
            step_radius: 6.0 * unit,
            connect_head: ArrowEnds::End,
            connect_shape: ArrowShape::Filled,
            connect_width: 2.0 * unit,
            connect_arrow_scale: 1.0,
            connect_style: StrokeStyle::Dash,
            connect_dash_scale: 1.0,
            cursor_style: CursorStyle::Arrow,
            captured_cursor: None,
            captured_cursor_placed: false,
            wheel_hud: None,
            stroke_w: STROKES[1] * unit,
            text_w: TEXT_PX[1] * unit,
            number_w: NUMBER_R[1] * unit,
            censor_w: 14.0 * unit,
            cursor_w: default_cursor_size(unit),
            censor: CensorMode::Blur,
            presets: Vec::new(),
            connect_steps: false,
            draft: None,
            crop_draft: None,
            editing: None,
            edit_fresh: false,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    /// The reach of a click on a thin thing, device px.
    pub fn tolerance(&self) -> f32 {
        6.0 * self.unit
    }

    pub fn sel_f(&self) -> FRect {
        FRect::of(self.sel)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    /// How many steps an undo can go back.
    #[cfg(test)]
    pub fn undo_depth(&self) -> usize {
        self.undo.len()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    fn snap(&self) -> Snap {
        Snap { sel: self.sel, items: self.items.clone(), next_id: self.next_id }
    }

    /// Call BEFORE a change: what is now becomes the state an undo returns to, and what was undone can no longer be redone.
    pub fn push_undo(&mut self) {
        let s = self.snap();
        self.undo.push(s);
        if self.undo.len() > HISTORY {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    fn restore(&mut self, s: Snap) {
        self.sel = s.sel;
        self.items = s.items;
        self.next_id = s.next_id;
        self.draft = None;
        self.crop_draft = None;
        self.editing = None;
        self.edit_fresh = false;
        if self.selected.is_some_and(|id| !self.items.iter().any(|i| i.id == id)) {
            self.selected = None;
        }
    }

    pub fn undo(&mut self) -> bool {
        self.finish_edit();
        let Some(prev) = self.undo.pop() else { return false };
        let now = self.snap();
        self.redo.push(now);
        self.restore(prev);
        true
    }

    pub fn redo(&mut self) -> bool {
        self.finish_edit();
        let Some(next) = self.redo.pop() else { return false };
        let now = self.snap();
        self.undo.push(now);
        self.restore(next);
        true
    }

    pub fn item(&self, id: u32) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    /// The item `id` is now `item` (a drag of it; the history step is the caller's).
    pub fn replace_item(&mut self, id: u32, item: Item) {
        if let Some(i) = self.item_mut(id) {
            *i = item;
        }
    }

    /// The handle of the snip's own rectangle near `p`, if any (the nearest of the eight, within reach).
    pub fn sel_handle_at(&self, p: PtF) -> Option<Handle> {
        let reach = 7.0 * self.unit;
        handle_points(self.sel_f())
            .into_iter()
            .map(|(h, q)| (h, (p.0 - q.0).powi(2) + (p.1 - q.1).powi(2)))
            .filter(|(_, d2)| *d2 <= reach * reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(h, _)| h)
    }

    /// The snip's rectangle becomes `r`, kept inside the virtual screen and at least a few pixels each way. A step of the history is the
    /// caller's.
    pub fn set_sel(&mut self, r: FRect) {
        const MIN: i32 = 8;
        let mut q = Rect::new(r.l.round() as i32, r.t.round() as i32, r.r.round() as i32, r.b.round() as i32).intersect(&self.limit);
        if q.is_empty() {
            return;
        }
        if q.width() < MIN {
            q.right = (q.left + MIN).min(self.limit.right);
            q.left = q.right - MIN;
        }
        if q.height() < MIN {
            q.bottom = (q.top + MIN).min(self.limit.bottom);
            q.top = q.bottom - MIN;
        }
        self.sel = q;
    }

    fn item_mut(&mut self, id: u32) -> Option<&mut Item> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    /// The item under `p`, prioritizing foreground items over background layers (`Censor`/`Marker`/`Spotlight`).
    pub fn top_hit(&self, p: PtF) -> Option<u32> {
        let tol = self.tolerance();
        self.items
            .iter()
            .rev()
            .find(|i| !i.is_background() && i.hit(p, tol))
            .or_else(|| self.items.iter().rev().find(|i| i.is_background() && i.hit(p, tol)))
            .map(|i| i.id)
    }

    /// The topmost item under `p` eligible to be picked while `tool` is active.
    /// Always checks foreground items first so items stacked on Blur/Marker/Spotlight stay easy to select.
    pub fn top_hit_for_tool(&self, p: PtF, tool: Tool) -> Option<u32> {
        let tol = self.tolerance();
        let ignore_bg = !matches!(tool, Tool::Select | Tool::Censor | Tool::Marker | Tool::Spotlight);
        if let Some(it) = self.items.iter().rev().find(|i| !i.is_background() && i.hit(p, tol)) {
            return Some(it.id);
        }
        if ignore_bg {
            return None;
        }
        self.items.iter().rev().find(|i| i.is_background() && i.hit(p, tol)).map(|i| i.id)
    }

    /// Snaps `p` to the nearest endpoint (`a` or `b`) of another `Line` or `Arrow` within `10.0 * unit` px.
    pub fn snap_line_endpoint(&self, p: PtF, exclude_id: Option<u32>) -> Option<PtF> {
        let u = if self.unit.is_finite() && self.unit > 0.0 { self.unit } else { 1.0 };
        let radius = 10.0 * u;
        let mut best: Option<(f32, PtF)> = None;
        for it in &self.items {
            if exclude_id == Some(it.id) {
                continue;
            }
            let (a, b) = match &it.kind {
                Kind::Line { a, b, .. } | Kind::Arrow { a, b, .. } => (*a, *b),
                _ => continue,
            };
            for cand in [a, b] {
                let d = ((cand.0 - p.0).powi(2) + (cand.1 - p.1).powi(2)).sqrt();
                if d.is_finite() && d <= radius && best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, cand));
                }
            }
        }
        best.map(|(_, pt)| pt)
    }

    /// The width a new item of the current tool gets.
    pub fn new_width(&self) -> f32 {
        match self.tool {
            Tool::Text => self.text_w,
            Tool::Number => self.number_w,
            Tool::Censor => self.censor_w,
            Tool::Cursor => self.cursor_w,
            _ => self.stroke_w,
        }
    }

    fn make_item(&mut self, kind: Kind) -> Item {
        let id = self.next_id;
        self.next_id += 1;
        Item {
            id,
            kind,
            color: self.color,
            width: self.new_width(),
            opacity: self.opacity,
            shadow: self.shadow,
            shadow_opacity: self.shadow_opacity,
            shadow_blur: self.shadow_blur,
        }
    }

    /// A new item with the current style, not yet in the list (for a draft). Ids come from the document so they stay unique.
    pub fn new_item(&mut self, kind: Kind) -> Item {
        self.make_item(kind)
    }

    /// Puts a finished item on top, as one history step. Returns its id.
    pub fn add(&mut self, item: Item) -> u32 {
        self.push_undo();
        let id = item.id;
        self.items.push(item);
        id
    }

    /// The next number of a numbered marker: one more than the highest auto-numbered marker (`custom_text.is_none()`).
    pub fn next_number(&self) -> u32 {
        self.items
            .iter()
            .filter_map(|i| if let Kind::Number { n, custom_text: None, .. } = &i.kind { Some(*n) } else { None })
            .max()
            .unwrap_or(0)
            + 1
    }

    /// Deletes item `id`. Removing an auto-numbered marker shifts subsequent auto-numbered markers down by 1 in the same undo step.
    /// Markers with `custom_text` are fully independent and never affect or shift the sequence.
    pub fn delete_item(&mut self, id: u32) -> bool {
        let Some(removed_num) = self.item(id).map(|i| {
            if let Kind::Number { n, custom_text: None, .. } = &i.kind { Some(*n) } else { None }
        }) else {
            return false;
        };
        self.finish_edit();
        self.push_undo();
        self.items.retain(|i| i.id != id);
        if let Some(rm_n) = removed_num {
            for it in &mut self.items {
                if let Kind::Number { n, custom_text: None, .. } = &mut it.kind
                    && *n > rm_n
                {
                    *n -= 1;
                }
            }
        }
        if self.selected == Some(id) {
            self.selected = None;
        }
        true
    }

    pub fn delete_selected(&mut self) -> bool {
        let Some(id) = self.selected else { return false };
        self.delete_item(id)
    }

    /// Escape: finishes typing, else deselects. True when it did something (false: the snip itself is cancelled).
    pub fn escape(&mut self) -> bool {
        if self.editing.is_some() {
            self.finish_edit();
            return true;
        }
        if self.draft.take().is_some() {
            return true;
        }
        self.selected.take().is_some()
    }

    /// Records a color picked with the eyedropper (up to 4 unique recent colors, excluding defaults).
    pub fn record_picked_color(&mut self, c: Color) {
        self.custom = Some(c);
        if STANDARD.contains(&c) {
            return;
        }
        self.picked_colors.retain(|&x| x != c);
        self.picked_colors.insert(0, c);
        self.picked_colors.truncate(4);
    }

    /// A colour was chosen: applies according to `color_target` for multi-part items (Arrow, boxed Text, Number).
    pub fn set_color(&mut self, c: Color) {
        let target = self.color_target;
        match self.selected.and_then(|id| self.item(id).map(|i| (id, tool_of(&i.kind)))) {
            Some((id, Tool::Arrow)) => {
                match target {
                    ColorTarget::Text => {
                        self.text_color = Some(c);
                        self.push_undo();
                        if let Some(Item { kind: Kind::Arrow { text_color, .. }, .. }) = self.item_mut(id) {
                            *text_color = Some(c);
                        }
                    }
                    _ => {
                        self.color = c;
                        self.push_undo();
                        if let Some(i) = self.item_mut(id) {
                            i.color = c;
                        }
                    }
                }
            }
            Some((id, Tool::Text)) | Some((id, Tool::Number)) => {
                match target {
                    ColorTarget::Text => {
                        self.text_color = Some(c);
                        self.push_undo();
                        if let Some(i) = self.item_mut(id) {
                            match &mut i.kind {
                                Kind::Text { text_color, .. } | Kind::Number { text_color, .. } => *text_color = Some(c),
                                _ => {}
                            }
                        }
                    }
                    ColorTarget::Border => {
                        self.border_color = Some(c);
                        self.push_undo();
                        if let Some(i) = self.item_mut(id) {
                            match &mut i.kind {
                                Kind::Text { border_color, .. } | Kind::Number { border_color, .. } => *border_color = Some(c),
                                _ => {}
                            }
                        }
                    }
                    _ => {
                        self.color = c;
                        self.push_undo();
                        if let Some(i) = self.item_mut(id) {
                            i.color = c;
                        }
                    }
                }
            }
            Some((id, _)) => {
                self.color = c;
                if self.item(id).is_some_and(|i| i.color != c) {
                    self.push_undo();
                    if let Some(i) = self.item_mut(id) {
                        i.color = c;
                    }
                }
            }
            None => match (self.tool, target) {
                (Tool::Arrow | Tool::Text | Tool::Number, ColorTarget::Text) => {
                    self.text_color = Some(c);
                }
                (Tool::Text | Tool::Number, ColorTarget::Border) => {
                    self.border_color = Some(c);
                }
                _ => {
                    self.color = c;
                }
            },
        }
    }

    /// Cycles which color channel swatch clicks edit (`Link`/`Line`/`Text` for Arrow, `Fill`/`Text`/`Border` for Text/Number).
    pub fn cycle_color_target(&mut self) {
        let is_arrow = self.selected.and_then(|id| self.item(id)).map(|i| matches!(i.kind, Kind::Arrow { .. })).unwrap_or(self.tool == Tool::Arrow);
        self.color_target = if is_arrow { self.color_target.next_for_arrow() } else { self.color_target.next_for_boxed() };
    }

    /// A size was chosen: for new items and the selected one.
    pub fn set_size(&mut self, ix: usize) {
        let ix = ix.min(2);
        self.size = ix;
        self.stroke_w = STROKES[ix] * self.unit;
        self.text_w = TEXT_PX[ix] * self.unit;
        self.number_w = NUMBER_R[ix] * self.unit;
        self.censor_w = [8.0, 14.0, 24.0][ix] * self.unit;
        let Some(id) = self.selected else { return };
        let Some(tool) = self.item(id).map(|i| tool_of(&i.kind)) else { return };
        let saved = self.tool;
        self.tool = tool;
        let w = self.new_width();
        self.tool = saved;
        if self.item(id).is_some_and(|i| (i.width - w).abs() > f32::EPSILON) {
            self.push_undo();
            if let Some(i) = self.item_mut(id) {
                i.width = w;
                match &mut i.kind {
                    Kind::Text { text, ext, font, style, box_width, .. } => {
                        *ext = text_extent_styled(text, w, *font, *style, *box_width);
                    }
                    Kind::Number { label, label_ext, .. } => {
                        *label_ext = if label.is_empty() { (0.0, 0.0) } else { text_extent(label, step_label_font(w)) };
                    }
                    _ => {}
                }
            }
        }
    }

    /// Inserts a curve control node on `Kind::Line` at the segment closest to `p` (1 undo step).
    pub fn insert_line_node(&mut self, id: u32, p: PtF) -> bool {
        let Some(insert_ix) = self.item(id).and_then(|it| match &it.kind {
            Kind::Line { a, b, nodes, .. } => {
                let mut pts = Vec::with_capacity(nodes.len() + 2);
                pts.push(*a);
                pts.extend_from_slice(nodes);
                pts.push(*b);
                pts.windows(2)
                    .enumerate()
                    .min_by(|(_, w1), (_, w2)| dist_to_segment(p, w1[0], w1[1]).total_cmp(&dist_to_segment(p, w2[0], w2[1])))
                    .map(|(i, _)| i)
            }
            _ => None,
        }) else {
            return false;
        };
        self.push_undo();
        if let Some(Item { kind: Kind::Line { nodes, .. }, .. }) = self.item_mut(id) {
            nodes.insert(insert_ix.min(nodes.len()), p);
        }
        self.selected = Some(id);
        true
    }

    /// Cycles item `id`'s primary color through `STANDARD` (used by single right-click on an object).
    pub fn cycle_item_color(&mut self, id: u32) -> bool {
        let Some(cur) = self.item(id).map(|i| i.color) else { return false };
        let idx = STANDARD.iter().position(|&c| c == cur).unwrap_or(0);
        let next = STANDARD[(idx + 1) % STANDARD.len()];
        self.push_undo();
        self.color = next;
        if let Some(it) = self.item_mut(id) {
            it.color = next;
        }
        self.selected = Some(id);
        true
    }

    /// Toggles arrow text alignment between `Horizontal` and `AlongArrow`.
    pub fn toggle_arrow_text_align(&mut self) {
        self.arrow_text_align = self.arrow_text_align.toggle();
        let next = self.arrow_text_align;
        let Some(id) = self.selected else { return };
        if self.item(id).is_some_and(|i| matches!(i.kind, Kind::Arrow { align, .. } if align != next)) {
            self.push_undo();
            if let Some(Item { kind: Kind::Arrow { align, .. }, .. }) = self.item_mut(id) {
                *align = next;
            }
        }
    }

    /// Switches active tool while persisting and restoring each tool's independent preset.
    pub fn set_tool(&mut self, next: Tool) {
        if self.tool == next {
            return;
        }
        let prev = self.tool;
        let saved = ToolPreset {
            color: self.color,
            stroke_w: self.stroke_w,
            text_w: self.text_w,
            number_w: self.number_w,
            censor_w: self.censor_w,
            censor_radius: self.censor_radius,
            cursor_w: self.cursor_w,
            opacity: self.opacity,
            shadow: self.shadow,
            stroke_style: self.stroke_style,
            dash_scale: self.dash_scale,
            arrow_scale: self.arrow_scale,
            fill_style: self.fill_style,
            rect_fill: self.rect_fill,
            text_color: self.text_color,
            border_color: self.border_color,
            border_width: self.border_width,
            border_style: self.border_style,
            font: self.font,
            text_style: self.text_style,
            text_align: self.text_align,
        };
        if let Some((_, slot)) = self.presets.iter_mut().find(|(t, _)| *t == prev) {
            *slot = saved;
        } else {
            self.presets.push((prev, saved));
        }
        self.tool = next;
        if let Some((_, p)) = self.presets.iter().find(|(t, _)| *t == next).cloned() {
            self.color = p.color;
            self.stroke_w = p.stroke_w;
            self.text_w = p.text_w;
            self.number_w = p.number_w;
            self.censor_w = p.censor_w;
            self.censor_radius = p.censor_radius;
            self.cursor_w = p.cursor_w;
            self.opacity = p.opacity;
            self.shadow = p.shadow;
            self.stroke_style = p.stroke_style;
            self.dash_scale = p.dash_scale;
            self.arrow_scale = p.arrow_scale;
            self.fill_style = p.fill_style;
            self.rect_fill = p.rect_fill;
            self.text_color = p.text_color;
            self.border_color = p.border_color;
            self.border_width = p.border_width;
            self.border_style = p.border_style;
            self.font = p.font;
            self.text_style = p.text_style;
            self.text_align = p.text_align;
        }
        if next == Tool::Arrow && self.color_target == ColorTarget::Primary {
            // Arrow defaults to line color (Text color stays independent).
        }
        self.color_target = ColorTarget::Primary;
    }

    /// Auto-stamps a cursor at the capture-time cursor position on the first switch to `Tool::Cursor`.
    pub fn auto_place_captured_cursor(&mut self) -> bool {
        if self.captured_cursor_placed {
            return false;
        }
        let Some(pos) = self.captured_cursor else {
            return false;
        };
        if !pos.0.is_finite() || !pos.1.is_finite() || !self.sel_f().contains(pos) {
            return false;
        }
        self.captured_cursor_placed = true;
        let item = self.make_item(Kind::Cursor { at: pos, style: self.cursor_style });
        self.add(item);
        true
    }

    /// Switches the active tool and contextual toolbar style to match `item` when picked.
    pub fn select_item_tool(&mut self, item: &Item) {
        self.tool = tool_of(&item.kind);
        self.opacity = item.opacity;
        self.shadow = item.shadow;
        self.shadow_opacity = item.shadow_opacity;
        self.shadow_blur = item.shadow_blur;
        match &item.kind {
            Kind::Arrow { head, head_shape, arrow_scale, style, dash_scale, text_size, text_color, font, align, .. } => {
                self.arrow_head = *head;
                self.arrow_shape = *head_shape;
                self.arrow_scale = *arrow_scale;
                self.stroke_style = *style;
                self.dash_scale = *dash_scale;
                self.arrow_text_size = *text_size;
                self.text_color = *text_color;
                self.font = *font;
                self.arrow_text_align = *align;
                self.color_target = ColorTarget::Primary;
            }
            Kind::Line { curve, head, head_shape, arrow_scale, style, dash_scale, .. } => {
                self.curve_mode = *curve;
                self.line_head = *head;
                self.line_shape = *head_shape;
                self.arrow_scale = *arrow_scale;
                self.stroke_style = *style;
                self.dash_scale = *dash_scale;
            }
            Kind::Pencil { smooth, style, head, head_shape, arrow_scale, dash_scale, .. } => {
                self.pen_smooth = *smooth;
                self.stroke_style = *style;
                self.pen_head = *head;
                self.pen_shape = *head_shape;
                self.arrow_scale = *arrow_scale;
                self.dash_scale = *dash_scale;
            }
            Kind::Rect { shape, sides, radius, style, dash_scale, fill, .. } => {
                self.shape_kind = *shape;
                match shape {
                    ShapeKind::Polygon => self.poly_sides = (*sides).clamp(3, 10),
                    ShapeKind::Star => self.star_points = (*sides).clamp(3, 10),
                    _ => {}
                }
                self.rect_radius = *radius;
                self.stroke_style = *style;
                self.dash_scale = *dash_scale;
                self.rect_fill = *fill;
            }
            Kind::Ellipse { style, .. } => {
                self.shape_kind = ShapeKind::Ellipse;
                self.stroke_style = *style;
            }
            Kind::Text { font, style, align, boxed, frame, radius, fill, text_color, border_color, border_width, border_style, dash_scale, .. } => {
                self.font = *font;
                self.text_style = *style;
                self.text_align = *align;
                self.text_boxed = *boxed || frame.is_boxed();
                self.text_frame = *frame;
                self.text_radius = *radius;
                self.fill_style = *fill;
                self.text_color = *text_color;
                self.border_color = *border_color;
                self.border_width = *border_width;
                self.border_style = *border_style;
                self.dash_scale = *dash_scale;
            }
            Kind::Number { seq, shape, radius, fill, text_color, border_color, border_width, border_style, dash_scale, .. } => {
                self.step_seq = *seq;
                self.step_shape = *shape;
                self.step_radius = *radius;
                self.fill_style = *fill;
                self.text_color = *text_color;
                self.border_color = *border_color;
                self.border_width = *border_width;
                self.border_style = *border_style;
                self.dash_scale = *dash_scale;
            }
            Kind::Censor { mode, radius, .. } => {
                self.censor = *mode;
                self.censor_radius = *radius;
            }
            Kind::Cursor { style, .. } => self.cursor_style = *style,
            _ => {}
        }
    }

    pub fn active_rect_sides(&self) -> u8 {
        match self.shape_kind {
            ShapeKind::Polygon => self.poly_sides.clamp(3, 10),
            ShapeKind::Star => self.star_points.clamp(3, 10),
            _ => 4,
        }
    }

    pub fn step_shape_sides(&mut self, delta: i8) -> bool {
        let cur = self.active_rect_sides();
        let next = (cur as i8).saturating_add(delta).clamp(3, 10) as u8;
        let mut changed = next != cur;
        match self.shape_kind {
            ShapeKind::Polygon => self.poly_sides = next,
            ShapeKind::Star => self.star_points = next,
            _ => return false,
        }
        if let Some(id) = self.selected
            && self.item(id).is_some_and(|i| matches!(i.kind, Kind::Rect { shape, sides, .. } if shape.has_sides() && sides != next))
        {
            self.push_undo();
            if let Some(Item { kind: Kind::Rect { sides, .. }, .. }) = self.item_mut(id) {
                *sides = next;
                changed = true;
            }
        }
        changed
    }

    pub fn cycle_rect_fill(&mut self, dir: i8) -> bool {
        const ORDER: [Option<FillStyle>; 4] = [None, Some(FillStyle::Solid), Some(FillStyle::Dim), Some(FillStyle::Blur)];
        let i = ORDER.iter().position(|&x| x == self.rect_fill).unwrap_or(0) as i32;
        let next = ORDER[((i + if dir >= 0 { 1 } else { -1 }).rem_euclid(ORDER.len() as i32)) as usize];
        self.rect_fill = next;
        if let Some(id) = self.selected
            && self.item(id).is_some_and(|it| matches!(it.kind, Kind::Rect { fill, .. } if fill != next))
        {
            self.push_undo();
            if let Some(Item { kind: Kind::Rect { fill, .. }, .. }) = self.item_mut(id) {
                *fill = next;
            }
        }
        true
    }

    pub fn set_shape_kind(&mut self, shape: ShapeKind) {
        self.shape_kind = shape;
        let sides_val = self.active_rect_sides();
        let Some(id) = self.selected else { return };
        if self.item(id).is_some_and(|i| matches!(i.kind, Kind::Rect { shape: s, .. } if s != shape)) {
            self.push_undo();
            if let Some(Item { kind: Kind::Rect { shape: s, sides, .. }, .. }) = self.item_mut(id) {
                *s = shape;
                *sides = sides_val;
            }
        }
    }

    pub fn set_dash_scale(&mut self, scale: f32) -> bool {
        if !scale.is_finite() {
            return false;
        }
        let next = scale.clamp(0.5, 3.0);
        let mut changed = (next - self.dash_scale).abs() > f32::EPSILON;
        self.dash_scale = next;
        let Some(id) = self.selected else { return changed };
        let differs = self.item(id).is_some_and(|i| match &i.kind {
            Kind::Arrow { dash_scale: s, .. } | Kind::Line { dash_scale: s, .. } | Kind::Rect { dash_scale: s, .. } | Kind::Pencil { dash_scale: s, .. } | Kind::Text { dash_scale: s, .. } | Kind::Number { dash_scale: s, .. } => (*s - next).abs() > f32::EPSILON,
            _ => false,
        });
        if differs {
            self.push_undo();
            if let Some(i) = self.item_mut(id) {
                match &mut i.kind {
                    Kind::Arrow { dash_scale: s, .. } | Kind::Line { dash_scale: s, .. } | Kind::Rect { dash_scale: s, .. } | Kind::Pencil { dash_scale: s, .. } | Kind::Text { dash_scale: s, .. } | Kind::Number { dash_scale: s, .. } => {
                        *s = next;
                        changed = true;
                    }
                    _ => {}
                }
            }
        }
        changed
    }

    pub fn step_dash_scale(&mut self, dir: f32) -> bool {
        if !dir.is_finite() || dir == 0.0 {
            return false;
        }
        let delta = if dir > 0.0 { 0.25 } else { -0.25 };
        let cur = if self.dash_scale.is_finite() { self.dash_scale } else { 1.0 };
        self.set_dash_scale(((cur + delta) * 4.0).round() / 4.0)
    }

    /// Copies visual format (color, width, style, font, fill, border, dash scale, shape) from `id`.
    pub fn copy_format_from(&mut self, id: u32) -> bool {
        let Some(it) = self.item(id).cloned() else { return false };
        let mut fmt = ItemFormat {
            color: it.color,
            width: it.width,
            opacity: it.opacity,
            shadow: it.shadow,
            shadow_opacity: it.shadow_opacity,
            shadow_blur: it.shadow_blur,
            stroke_style: self.stroke_style,
            dash_scale: self.dash_scale,
            arrow_head: self.arrow_head,
            arrow_shape: self.arrow_shape,
            arrow_scale: self.arrow_scale,
            curve_mode: self.curve_mode,
            font: self.font,
            text_style: self.text_style,
            text_align: self.text_align,
            fill_style: self.fill_style,
            text_color: self.text_color,
            border_color: self.border_color,
            border_width: self.border_width,
            border_style: self.border_style,
            radius: self.rect_radius,
            shape: self.shape_kind,
            step_shape: self.step_shape,
            step_seq: self.step_seq,
            cursor_style: self.cursor_style,
        };
        match &it.kind {
            Kind::Arrow { head, head_shape, arrow_scale, style, dash_scale, text_color, font, .. } => {
                fmt.arrow_head = *head;
                fmt.arrow_shape = *head_shape;
                fmt.arrow_scale = *arrow_scale;
                fmt.stroke_style = *style;
                fmt.dash_scale = *dash_scale;
                fmt.text_color = *text_color;
                fmt.font = *font;
            }
            Kind::Line { curve, head, head_shape, arrow_scale, style, dash_scale, .. } => {
                fmt.curve_mode = *curve;
                fmt.arrow_head = *head;
                fmt.arrow_shape = *head_shape;
                fmt.arrow_scale = *arrow_scale;
                fmt.stroke_style = *style;
                fmt.dash_scale = *dash_scale;
            }
            Kind::Pencil { head, head_shape, arrow_scale, style, dash_scale, .. } => {
                fmt.arrow_head = *head;
                fmt.arrow_shape = *head_shape;
                fmt.arrow_scale = *arrow_scale;
                fmt.stroke_style = *style;
                fmt.dash_scale = *dash_scale;
            }
            Kind::Rect { shape, radius, style, dash_scale, .. } => {
                fmt.shape = *shape;
                fmt.radius = *radius;
                fmt.stroke_style = *style;
                fmt.dash_scale = *dash_scale;
            }
            Kind::Censor { radius, .. } => {
                fmt.radius = *radius;
            }
            Kind::Text { font, style, align, radius, fill, text_color, border_color, border_width, border_style, dash_scale, .. } => {
                fmt.font = *font;
                fmt.text_style = *style;
                fmt.text_align = *align;
                fmt.radius = *radius;
                fmt.fill_style = *fill;
                fmt.text_color = *text_color;
                fmt.border_color = *border_color;
                fmt.border_width = *border_width;
                fmt.border_style = *border_style;
                fmt.dash_scale = *dash_scale;
            }
            Kind::Number { shape, seq, radius, fill, text_color, border_color, border_width, border_style, dash_scale, .. } => {
                fmt.step_shape = *shape;
                fmt.step_seq = *seq;
                fmt.radius = *radius;
                fmt.fill_style = *fill;
                fmt.text_color = *text_color;
                fmt.border_color = *border_color;
                fmt.border_width = *border_width;
                fmt.border_style = *border_style;
                fmt.dash_scale = *dash_scale;
            }
            Kind::Cursor { style, .. } => fmt.cursor_style = *style,
            _ => {}
        }
        self.copied_format = Some(fmt);
        self.selected = Some(id);
        true
    }

    fn apply_format_inner(it: &mut Item, fmt: &ItemFormat) {
        it.color = fmt.color;
        it.width = fmt.width;
        it.opacity = fmt.opacity;
        it.shadow = fmt.shadow;
        it.shadow_opacity = fmt.shadow_opacity;
        it.shadow_blur = fmt.shadow_blur;
        match &mut it.kind {
            Kind::Arrow { head, head_shape, arrow_scale, style, dash_scale, text_color, font, .. } => {
                *head = fmt.arrow_head;
                *head_shape = fmt.arrow_shape;
                *arrow_scale = fmt.arrow_scale;
                *style = fmt.stroke_style;
                *dash_scale = fmt.dash_scale;
                *text_color = fmt.text_color;
                *font = fmt.font;
            }
            Kind::Line { curve, head, head_shape, arrow_scale, style, dash_scale, .. } => {
                *curve = fmt.curve_mode;
                *head = fmt.arrow_head;
                *head_shape = fmt.arrow_shape;
                *arrow_scale = fmt.arrow_scale;
                *style = fmt.stroke_style;
                *dash_scale = fmt.dash_scale;
            }
            Kind::Pencil { head, head_shape, arrow_scale, style, dash_scale, .. } => {
                *head = fmt.arrow_head;
                *head_shape = fmt.arrow_shape;
                *arrow_scale = fmt.arrow_scale;
                *style = fmt.stroke_style;
                *dash_scale = fmt.dash_scale;
            }
            Kind::Rect { shape, radius, style, dash_scale, .. } => {
                *shape = fmt.shape;
                *radius = fmt.radius;
                *style = fmt.stroke_style;
                *dash_scale = fmt.dash_scale;
            }
            Kind::Censor { radius, .. } => {
                *radius = fmt.radius;
            }
            Kind::Text { text, ext, box_width, font, style, align, radius, fill, text_color, border_color, border_width, border_style, dash_scale, .. } => {
                *font = fmt.font;
                *style = fmt.text_style;
                *align = fmt.text_align;
                *radius = fmt.radius;
                *fill = fmt.fill_style;
                *text_color = fmt.text_color;
                *border_color = fmt.border_color;
                *border_width = fmt.border_width;
                *border_style = fmt.border_style;
                *dash_scale = fmt.dash_scale;
                *ext = text_extent_styled(text, it.width, *font, *style, *box_width);
            }
            Kind::Number { shape, seq, radius, fill, text_color, border_color, border_width, border_style, dash_scale, label, label_ext, .. } => {
                *shape = fmt.step_shape;
                *seq = fmt.step_seq;
                *radius = fmt.radius;
                *fill = fmt.fill_style;
                *text_color = fmt.text_color;
                *border_color = fmt.border_color;
                *border_width = fmt.border_width;
                *border_style = fmt.border_style;
                *dash_scale = fmt.dash_scale;
                *label_ext = if label.is_empty() { (0.0, 0.0) } else { text_extent(label, step_label_font(it.width)) };
            }
            Kind::Cursor { style, .. } => *style = fmt.cursor_style,
            _ => {}
        }
    }

    /// Applies the previously copied `ItemFormat` onto item `id` in one undo step (absolute source `width`).
    pub fn apply_format_to(&mut self, id: u32) -> bool {
        let Some(fmt) = self.copied_format.clone() else { return false };
        let Some(mut it) = self.item(id).cloned() else { return false };
        self.push_undo();
        Self::apply_format_inner(&mut it, &fmt);
        self.replace_item(id, it);
        self.selected = Some(id);
        true
    }

    /// Batch-applies `copied_format` onto every item sharing `target_id`'s `FormatGroupKey` in one undo step (`Shift+Click` in `EE`).
    pub fn apply_format_to_group(&mut self, target_id: u32) -> bool {
        let Some(fmt) = self.copied_format.clone() else { return false };
        let Some(group) = self.item(target_id).map(|i| i.format_group_key()) else { return false };
        let ids: Vec<u32> = self.items.iter().filter(|i| i.format_group_key() == group).map(|i| i.id).collect();
        if ids.is_empty() {
            return false;
        }
        self.push_undo();
        for id in ids {
            if let Some(it) = self.item_mut(id) {
                Self::apply_format_inner(it, &fmt);
            }
        }
        self.selected = Some(target_id);
        self.set_wheel_hud("Format applied to group".into());
        true
    }

    pub fn set_stroke_style(&mut self, style: StrokeStyle) {
        self.stroke_style = style;
        let Some(id) = self.selected else { return };
        let differs = self.item(id).is_some_and(|i| match &i.kind {
            Kind::Arrow { style: s, .. } | Kind::Line { style: s, .. } | Kind::Rect { style: s, .. } | Kind::Ellipse { style: s, .. } | Kind::Pencil { style: s, .. } => *s != style,
            _ => false,
        });
        if differs {
            self.push_undo();
            if let Some(i) = self.item_mut(id) {
                match &mut i.kind {
                    Kind::Arrow { style: s, .. } | Kind::Line { style: s, .. } | Kind::Rect { style: s, .. } | Kind::Ellipse { style: s, .. } | Kind::Pencil { style: s, .. } => *s = style,
                    _ => {}
                }
            }
        }
    }

    pub fn step_pen_smooth(&mut self, delta: i8) -> bool {
        let next = (self.pen_smooth as i8).saturating_add(delta).clamp(0, 5) as u8;
        let mut changed = next != self.pen_smooth;
        self.pen_smooth = next;
        let Some(id) = self.selected else { return changed };
        if self.item(id).is_some_and(|i| matches!(i.kind, Kind::Pencil { smooth: s, .. } if s != next)) {
            self.push_undo();
            if let Some(Item { kind: Kind::Pencil { smooth: s, .. }, .. }) = self.item_mut(id) {
                *s = next;
                changed = true;
            }
        }
        changed
    }

    pub fn step_border_width(&mut self, delta: i8) -> bool {
        let u = if self.unit.is_finite() && self.unit > 0.0 { self.unit } else { 1.0 };
        let cur_px = if self.border_width.is_finite() { (self.border_width / u).round() as i32 } else { 0 };
        let next_px = cur_px.saturating_add(delta as i32).clamp(0, 12);
        let next = next_px as f32 * u;
        let mut changed = (next - self.border_width).abs() > f32::EPSILON;
        self.border_width = next;
        let Some(id) = self.selected else { return changed };
        let differs = self.item(id).is_some_and(|i| match &i.kind {
            Kind::Text { border_width: bw, .. } | Kind::Number { border_width: bw, .. } => (*bw - next).abs() > f32::EPSILON,
            _ => false,
        });
        if differs {
            self.push_undo();
            if let Some(i) = self.item_mut(id) {
                match &mut i.kind {
                    Kind::Text { border_width: bw, .. } | Kind::Number { border_width: bw, .. } => {
                        *bw = next;
                        changed = true;
                    }
                    _ => {}
                }
            }
        }
        changed
    }

    pub fn set_arrow_head(&mut self, head: ArrowEnds) {
        let on_line = self.selected.and_then(|id| self.item(id)).map(|i| matches!(i.kind, Kind::Line { .. })).unwrap_or(self.tool == Tool::Line);
        if on_line {
            self.line_head = head;
            let Some(id) = self.selected else { return };
            if self.item(id).is_some_and(|i| matches!(i.kind, Kind::Line { head: h, .. } if h != head)) {
                self.push_undo();
                if let Some(Item { kind: Kind::Line { head: h, .. }, .. }) = self.item_mut(id) {
                    *h = head;
                }
            }
            return;
        }
        let on_pen = self.selected.and_then(|id| self.item(id)).map(|i| matches!(i.kind, Kind::Pencil { .. })).unwrap_or(self.tool == Tool::Pencil);
        if on_pen {
            self.pen_head = head;
            let Some(id) = self.selected else { return };
            if self.item(id).is_some_and(|i| matches!(i.kind, Kind::Pencil { head: h, .. } if h != head)) {
                self.push_undo();
                if let Some(Item { kind: Kind::Pencil { head: h, .. }, .. }) = self.item_mut(id) {
                    *h = head;
                }
            }
            return;
        }
        self.arrow_head = head;
        let Some(id) = self.selected else { return };
        if self.item(id).is_some_and(|i| matches!(i.kind, Kind::Arrow { head: h, .. } if h != head)) {
            self.push_undo();
            if let Some(Item { kind: Kind::Arrow { head: h, .. }, .. }) = self.item_mut(id) {
                *h = head;
            }
        }
    }

    pub fn set_arrow_shape(&mut self, shape: ArrowShape) {
        let on_line = self.selected.and_then(|id| self.item(id)).map(|i| matches!(i.kind, Kind::Line { .. })).unwrap_or(self.tool == Tool::Line);
        if on_line {
            self.line_shape = shape;
            let Some(id) = self.selected else { return };
            if self.item(id).is_some_and(|i| matches!(i.kind, Kind::Line { head_shape: s, .. } if s != shape)) {
                self.push_undo();
                if let Some(Item { kind: Kind::Line { head_shape: s, .. }, .. }) = self.item_mut(id) {
                    *s = shape;
                }
            }
            return;
        }
        let on_pen = self.selected.and_then(|id| self.item(id)).map(|i| matches!(i.kind, Kind::Pencil { .. })).unwrap_or(self.tool == Tool::Pencil);
        if on_pen {
            self.pen_shape = shape;
            let Some(id) = self.selected else { return };
            if self.item(id).is_some_and(|i| matches!(i.kind, Kind::Pencil { head_shape: s, .. } if s != shape)) {
                self.push_undo();
                if let Some(Item { kind: Kind::Pencil { head_shape: s, .. }, .. }) = self.item_mut(id) {
                    *s = shape;
                }
            }
            return;
        }
        self.arrow_shape = shape;
        let Some(id) = self.selected else { return };
        if self.item(id).is_some_and(|i| matches!(i.kind, Kind::Arrow { head_shape: s, .. } if s != shape)) {
            self.push_undo();
            if let Some(Item { kind: Kind::Arrow { head_shape: s, .. }, .. }) = self.item_mut(id) {
                *s = shape;
            }
        }
    }

    pub fn set_curve_mode(&mut self, mode: CurveMode) {
        self.curve_mode = mode;
        self.set_wheel_hud(format!("Curve {}", mode.label()));
        let Some(id) = self.selected else { return };
        if self.item(id).is_some_and(|i| matches!(i.kind, Kind::Line { curve, .. } if curve != mode)) {
            self.push_undo();
            if let Some(Item { kind: Kind::Line { curve, .. }, .. }) = self.item_mut(id) {
                *curve = mode;
            }
        }
    }

    pub fn set_font(&mut self, font: FontFamily) {
        self.font = font;
        let Some(id) = self.selected else { return };
        let differs = self.item(id).is_some_and(|i| match &i.kind {
            Kind::Text { font: f, .. } | Kind::Arrow { font: f, .. } => *f != font,
            _ => false,
        });
        if differs {
            self.push_undo();
            if let Some(i) = self.item_mut(id) {
                let em = i.width;
                match &mut i.kind {
                    Kind::Text { text, ext, font: f, style, box_width, .. } => {
                        *f = font;
                        *ext = text_extent_styled(text, em, font, *style, *box_width);
                    }
                    Kind::Arrow { font: f, .. } => *f = font,
                    _ => {}
                }
            }
        }
    }

    pub fn set_fill_style(&mut self, fill: FillStyle) {
        self.fill_style = fill;
        let Some(id) = self.selected else { return };
        let differs = self.item(id).is_some_and(|i| match &i.kind {
            Kind::Text { fill: f, .. } | Kind::Number { fill: f, .. } => *f != fill,
            _ => false,
        });
        if differs {
            self.push_undo();
            if let Some(i) = self.item_mut(id) {
                match &mut i.kind {
                    Kind::Text { fill: f, boxed, frame, .. } => {
                        *f = fill;
                        if fill != FillStyle::Solid {
                            *boxed = true;
                            if *frame == TextFrame::Plain {
                                *frame = TextFrame::Box;
                            }
                        }
                    }
                    Kind::Number { fill: f, .. } => *f = fill,
                    _ => {}
                }
            }
        }
    }

    pub fn set_step_shape(&mut self, shape: StepShape) {
        self.step_shape = shape;
        let Some(id) = self.selected else { return };
        if self.item(id).is_some_and(|i| matches!(i.kind, Kind::Number { shape: s, .. } if s != shape)) {
            self.push_undo();
            if let Some(Item { kind: Kind::Number { shape: s, .. }, .. }) = self.item_mut(id) {
                *s = shape;
            }
        }
    }

    pub fn set_step_seq(&mut self, seq: StepSeq) {
        self.step_seq = seq;
        let Some(id) = self.selected else { return };
        if self.item(id).is_some_and(|i| matches!(i.kind, Kind::Number { seq: s, .. } if s != seq)) {
            self.push_undo();
            if let Some(Item { kind: Kind::Number { seq: s, .. }, .. }) = self.item_mut(id) {
                *s = seq;
            }
        }
    }

    pub fn set_cursor_style(&mut self, style: CursorStyle) {
        self.cursor_style = style;
        let Some(id) = self.selected else { return };
        if self.item(id).is_some_and(|i| matches!(i.kind, Kind::Cursor { style: s, .. } if s != style)) {
            self.push_undo();
            if let Some(Item { kind: Kind::Cursor { style: s, .. }, .. }) = self.item_mut(id) {
                *s = style;
            }
        }
    }

    pub fn toggle_shadow(&mut self) {
        self.shadow = !self.shadow;
        let on = self.shadow;
        let Some(id) = self.selected else { return };
        if self.item(id).is_some_and(|i| i.shadow != on) {
            self.push_undo();
            if let Some(i) = self.item_mut(id) {
                i.shadow = on;
            }
        }
    }

    pub fn set_text_frame(&mut self, frame: TextFrame) {
        self.text_frame = frame;
        self.text_boxed = frame.is_boxed();
        let Some(id) = self.selected else { return };
        if self.item(id).is_some_and(|i| matches!(i.kind, Kind::Text { frame: f, .. } if f != frame)) {
            self.push_undo();
            if let Some(Item { kind: Kind::Text { frame: f, boxed, tail, .. }, .. }) = self.item_mut(id) {
                *f = frame;
                *boxed = frame.is_boxed();
                if !frame.is_boxed() {
                    *tail = None;
                }
            }
        }
    }

    pub fn toggle_selected_text_box(&mut self) {
        let next = if self.text_frame.is_boxed() { TextFrame::Plain } else { TextFrame::Box };
        self.set_text_frame(next);
    }

    /// Toggles a pointer tail on the selected `Number` marker or `Text` callout (turning plain text into a boxed callout).
    pub fn toggle_selected_tail(&mut self) -> bool {
        let Some(id) = self.selected else { return false };
        let u = self.unit;
        let is_eligible = self.item(id).is_some_and(|i| matches!(i.kind, Kind::Number { .. } | Kind::Text { .. }));
        if !is_eligible {
            return false;
        }
        self.push_undo();
        let mut set_boxed = false;
        let updated = if let Some(it) = self.item_mut(id) {
            let w = it.width;
            match &mut it.kind {
                Kind::Number { at, arrow, .. } => {
                    *arrow = if arrow.is_some() { None } else { Some((at.0 + w * 2.8, at.1 + w * 1.8)) };
                }
                Kind::Text { at, ext, tail, boxed, frame, .. } => {
                    if tail.is_some() {
                        *tail = None;
                    } else {
                        *boxed = true;
                        if *frame == TextFrame::Plain {
                            *frame = TextFrame::Box;
                        }
                        set_boxed = true;
                        let b = text_callout_box(*at, *ext, w);
                        *tail = Some((b.r + 28.0 * u, b.b + 20.0 * u));
                    }
                }
                _ => {}
            }
            true
        } else {
            false
        };
        if set_boxed {
            self.text_boxed = true;
        }
        updated
    }

    pub fn cycle_border_width(&mut self) {
        let next = step_discrete(self.border_width, &BORDER_STEPS, self.unit, 1.0);
        let next = if (next - self.border_width).abs() <= f32::EPSILON { 0.0 } else { next };
        self.border_width = next;
        let Some(id) = self.selected else { return };
        let has_box = self.item(id).is_some_and(|i| matches!(i.kind, Kind::Text { .. } | Kind::Number { .. }));
        if has_box {
            self.push_undo();
            if let Some(i) = self.item_mut(id) {
                match &mut i.kind {
                    Kind::Text { border_width, .. } | Kind::Number { border_width, .. } => *border_width = next,
                    _ => {}
                }
            }
        }
    }

    pub fn set_border_style(&mut self, style: StrokeStyle) {
        self.border_style = style;
        let Some(id) = self.selected else { return };
        let differs = self.item(id).is_some_and(|i| match &i.kind {
            Kind::Text { border_style: s, .. } | Kind::Number { border_style: s, .. } => *s != style,
            _ => false,
        });
        if differs {
            self.push_undo();
            if let Some(i) = self.item_mut(id) {
                match &mut i.kind {
                    Kind::Text { border_style: s, .. } | Kind::Number { border_style: s, .. } => *s = style,
                    _ => {}
                }
            }
        }
    }

    pub fn set_connect_head(&mut self, head: ArrowEnds) {
        self.connect_head = head;
    }

    pub fn set_connect_shape(&mut self, shape: ArrowShape) {
        self.connect_shape = shape;
    }

    pub fn set_connect_width(&mut self, w: f32) {
        let u = if self.unit.is_finite() && self.unit > 0.0 { self.unit } else { 1.0 };
        if w.is_finite() {
            self.connect_width = w.clamp(u, 16.0 * u);
            self.set_wheel_hud(format!("Link {}px", (self.connect_width / u).round() as i32));
        }
    }

    pub fn set_connect_arrow_scale(&mut self, sc: f32) {
        if sc.is_finite() {
            self.connect_arrow_scale = sc.clamp(0.5, 2.5);
            self.set_wheel_hud(format!("Link head ×{:.2}", self.connect_arrow_scale));
        }
    }

    pub fn set_connect_style(&mut self, style: StrokeStyle) {
        self.connect_style = style;
    }

    pub fn set_connect_dash_scale(&mut self, sc: f32) {
        if sc.is_finite() {
            self.connect_dash_scale = sc.clamp(0.5, 3.0);
            self.set_wheel_hud(format!("Link dash ×{:.2}", self.connect_dash_scale));
        }
    }

    pub fn step_censor_strength(&mut self, dir: f32) {
        if !dir.is_finite() || dir == 0.0 {
            return;
        }
        let u = if self.unit.is_finite() && self.unit > 0.0 { self.unit } else { 1.0 };
        let step = if dir > 0.0 { 2.0 * u } else { -2.0 * u };
        let cur = if let Some(id) = self.selected
            && let Some(it) = self.item(id)
            && matches!(it.kind, Kind::Censor { .. })
        {
            if it.width.is_finite() { it.width } else { 14.0 * u }
        } else if self.censor_w.is_finite() {
            self.censor_w
        } else {
            14.0 * u
        };
        let next = (cur + step).clamp(4.0 * u, 48.0 * u);
        self.censor_w = next;
        if let Some(id) = self.selected
            && self.item(id).is_some_and(|i| matches!(i.kind, Kind::Censor { .. }) && (i.width - next).abs() > f32::EPSILON)
        {
            self.push_undo();
            if let Some(it) = self.item_mut(id) {
                it.width = next;
            }
        }
        self.set_wheel_hud(format!("Strength {}", (next / u).round() as i32));
    }

    pub fn step_shadow_blur(&mut self, delta: f32) {
        if !delta.is_finite() {
            return;
        }
        let u = if self.unit.is_finite() && self.unit > 0.0 { self.unit } else { 1.0 };
        let cur = if self.shadow_blur.is_finite() { self.shadow_blur } else { SHADOW_BLUR_DEFAULT * u };
        let next = (cur + delta * u).clamp(0.0, 20.0 * u);
        self.shadow_blur = next;
        if let Some(id) = self.selected
            && self.item(id).is_some_and(|it| (it.shadow_blur - next).abs() > f32::EPSILON)
        {
            self.push_undo();
            if let Some(it) = self.item_mut(id) {
                it.shadow_blur = next;
            }
        }
        self.set_wheel_hud(format!("Shadow blur {}px", (next / u).round() as i32));
    }

    pub fn step_shadow_opacity(&mut self, delta: f32) {
        if !delta.is_finite() {
            return;
        }
        let cur = if self.shadow_opacity.is_finite() { self.shadow_opacity } else { SHADOW_OPACITY_DEFAULT };
        let next = (cur + delta).clamp(0.10, 0.85);
        self.shadow_opacity = next;
        if let Some(id) = self.selected
            && self.item(id).is_some_and(|it| (it.shadow_opacity - next).abs() > f32::EPSILON)
        {
            self.push_undo();
            if let Some(it) = self.item_mut(id) {
                it.shadow_opacity = next;
            }
        }
        self.set_wheel_hud(format!("Shadow {}%", (next * 100.0).round() as i32));
    }

    pub fn adjust_opacity(&mut self, delta: f32) {
        if !delta.is_finite() {
            return;
        }
        let cur = if let Some(id) = self.selected
            && let Some(it) = self.item(id)
        {
            if it.opacity.is_finite() { it.opacity } else { 1.0 }
        } else if self.opacity.is_finite() {
            self.opacity
        } else {
            1.0
        };
        let next = (cur + delta).clamp(0.10, 1.0);
        self.opacity = next;
        if let Some(id) = self.selected
            && self.item(id).is_some_and(|it| (it.opacity - next).abs() > f32::EPSILON)
        {
            self.push_undo();
            if let Some(it) = self.item_mut(id) {
                it.opacity = next;
            }
        }
        self.set_wheel_hud(format!("Opacity {}%", (next * 100.0).round() as i32));
    }

    /// Smoothly adjusts corner radius for `Rect`, boxed `Text`, or `Square` `Number` markers.
    pub fn step_corner_radius(&mut self, steps: f32) -> bool {
        if !steps.is_finite() || steps == 0.0 || !self.unit.is_finite() || self.unit <= 0.0 {
            return false;
        }
        let u = self.unit;
        if let Some(id) = self.selected
            && let Some(kind) = self.item(id).map(|i| &i.kind)
        {
            match kind {
                Kind::Rect { radius, .. } => {
                    let cur = if radius.is_finite() { *radius } else { 0.0 };
                    let next = (cur + steps * 2.0 * u).clamp(0.0, 48.0 * u);
                    if (next - cur).abs() <= f32::EPSILON {
                        return false;
                    }
                    self.rect_radius = next;
                    self.push_undo();
                    if let Some(Item { kind: Kind::Rect { radius, .. }, .. }) = self.item_mut(id) {
                        *radius = next;
                    }
                    return true;
                }
                Kind::Text { boxed: true, radius, .. } => {
                    let cur = if radius.is_finite() { *radius } else { 0.0 };
                    let next = (cur + steps * 2.0 * u).clamp(0.0, 32.0 * u);
                    if (next - cur).abs() <= f32::EPSILON {
                        return false;
                    }
                    self.text_radius = next;
                    self.push_undo();
                    if let Some(Item { kind: Kind::Text { radius, .. }, .. }) = self.item_mut(id) {
                        *radius = next;
                    }
                    return true;
                }
                Kind::Number { shape: StepShape::Square, radius, .. } => {
                    let cur = if radius.is_finite() { *radius } else { 0.0 };
                    let next = (cur + steps * 2.0 * u).clamp(0.0, 24.0 * u);
                    if (next - cur).abs() <= f32::EPSILON {
                        return false;
                    }
                    self.step_radius = next;
                    self.push_undo();
                    if let Some(Item { kind: Kind::Number { radius, .. }, .. }) = self.item_mut(id) {
                        *radius = next;
                    }
                    return true;
                }
                Kind::Censor { radius, .. } => {
                    let cur = if radius.is_finite() { *radius } else { 0.0 };
                    let next = (cur + steps * 2.0 * u).clamp(0.0, 48.0 * u);
                    if (next - cur).abs() <= f32::EPSILON {
                        return false;
                    }
                    self.censor_radius = next;
                    self.push_undo();
                    if let Some(Item { kind: Kind::Censor { radius, .. }, .. }) = self.item_mut(id) {
                        *radius = next;
                    }
                    return true;
                }
                _ => return false,
            }
        }
        match self.tool {
            Tool::Rect => {
                let cur = if self.rect_radius.is_finite() { self.rect_radius } else { 0.0 };
                let next = (cur + steps * 2.0 * u).clamp(0.0, 48.0 * u);
                if (next - cur).abs() <= f32::EPSILON {
                    return false;
                }
                self.rect_radius = next;
                true
            }
            Tool::Censor => {
                let cur = if self.censor_radius.is_finite() { self.censor_radius } else { 0.0 };
                let next = (cur + steps * 2.0 * u).clamp(0.0, 48.0 * u);
                if (next - cur).abs() <= f32::EPSILON {
                    return false;
                }
                self.censor_radius = next;
                true
            }
            Tool::Text => {
                let cur = if self.text_radius.is_finite() { self.text_radius } else { 0.0 };
                let next = (cur + steps * 2.0 * u).clamp(0.0, 32.0 * u);
                if (next - cur).abs() <= f32::EPSILON {
                    return false;
                }
                self.text_radius = next;
                true
            }
            Tool::Number => {
                let cur = if self.step_radius.is_finite() { self.step_radius } else { 0.0 };
                let next = (cur + steps * 2.0 * u).clamp(0.0, 24.0 * u);
                if (next - cur).abs() <= f32::EPSILON {
                    return false;
                }
                self.step_radius = next;
                true
            }
            _ => false,
        }
    }

    pub fn cycle_rect_radius(&mut self) {
        let u = self.unit;
        if self.tool == Tool::Censor || self.selected.and_then(|id| self.item(id)).is_some_and(|i| matches!(i.kind, Kind::Censor { .. })) {
            let cur_px = (self.censor_radius / u).round();
            let next_px = match cur_px as i32 {
                0..=2 => 6.0,
                3..=8 => 12.0,
                9..=15 => 20.0,
                16..=26 => 32.0,
                _ => 0.0,
            };
            let next = next_px * u;
            self.censor_radius = next;
            if let Some(id) = self.selected
                && self.item(id).is_some_and(|i| matches!(i.kind, Kind::Censor { radius, .. } if (radius - next).abs() > f32::EPSILON))
            {
                self.push_undo();
                if let Some(Item { kind: Kind::Censor { radius, .. }, .. }) = self.item_mut(id) {
                    *radius = next;
                }
            }
            return;
        }
        let cur_px = (self.rect_radius / u).round();
        let next_px = match cur_px as i32 {
            0..=2 => 6.0,
            3..=8 => 12.0,
            9..=15 => 20.0,
            16..=26 => 32.0,
            _ => 0.0,
        };
        let next = next_px * u;
        self.rect_radius = next;
        let Some(id) = self.selected else { return };
        if self.item(id).is_some_and(|i| matches!(i.kind, Kind::Rect { radius, .. } if (radius - next).abs() > f32::EPSILON)) {
            self.push_undo();
            if let Some(Item { kind: Kind::Rect { radius, .. }, .. }) = self.item_mut(id) {
                *radius = next;
            }
        }
    }

    /// Adjusts item/tool properties via mouse wheel with discrete size steps and smooth radius/blur/opacity steps.
    /// Target priority: active `draft` -> `selected` -> item hovered at `at` -> active `tool` defaults.
    pub fn adjust_wheel(&mut self, steps: f32, mods: WheelMods, at: Option<PtF>) -> bool {
        if !steps.is_finite() || steps == 0.0 {
            return false;
        }
        let dir = if steps > 0.0 { 1.0 } else { -1.0 };
        let u = self.unit;

        // Helper for Ctrl+Shift+Wheel: cycle palette color (Arrow linked updates both line and text).
        let cycle_color = |cur: Color, d: f32| -> Color {
            let idx = STANDARD.iter().position(|&c| c == cur).unwrap_or(0) as i32;
            let n = STANDARD.len() as i32;
            let next = ((idx + if d > 0.0 { 1 } else { -1 }).rem_euclid(n)) as usize;
            STANDARD[next]
        };

        // Determine target item (SELECTION-LOCKED!): 1) draft, 2) selected (locked until deselected), 3) hovered under pointer, 4) active tool default
        let mut is_draft = false;
        let hovered_id = if self.selected.is_none() { at.and_then(|p| self.top_hit(p)) } else { None };
        let target_id = if self.draft.is_some() {
            is_draft = true;
            None
        } else if self.selected.is_some() {
            self.selected
        } else {
            hovered_id
        };

        if is_draft {
            let Some(mut item) = self.draft.take() else { return false };
            let changed = self.apply_wheel_to_item(&mut item, steps, dir, mods, HoverZone::Body, cycle_color);
            self.draft = Some(item);
            return changed;
        }

        if let Some(id) = target_id
            && let Some(mut item) = self.item(id).cloned()
        {
            let zone = at.map(|p| self.hover_zone(id, p)).unwrap_or(HoverZone::Body);
            let changed = self.apply_wheel_to_item(&mut item, steps, dir, mods, zone, cycle_color);
            if changed {
                self.push_undo();
                self.replace_item(id, item.clone());
                if hovered_id.is_some() {
                    self.selected = Some(id);
                    self.select_item_tool(&item);
                }
            }
            return changed;
        }

        // Fallback: adjust current tool defaults (live ghost preview reflects changes immediately)
        if mods.ctrl && mods.shift {
            let cur = if self.opacity.is_finite() { self.opacity } else { 1.0 };
            let delta = (steps * 0.05).clamp(-0.10, 0.10);
            let next = (cur + delta).clamp(0.10, 1.0);
            let changed = (next - cur).abs() > f32::EPSILON;
            self.opacity = next;
            return changed;
        }
        if mods.shift {
            if self.editing.is_some() && matches!(self.tool, Tool::Text | Tool::Arrow) {
                let next = cycle_color(self.text_color.unwrap_or(self.color), dir);
                self.text_color = Some(next);
                return true;
            }
            match self.tool {
                Tool::Text | Tool::Number | Tool::Rect | Tool::Ellipse | Tool::Line | Tool::Arrow | Tool::Pencil | Tool::Marker => {
                    self.color = cycle_color(self.color, dir);
                    return true;
                }
                Tool::Censor => {
                    self.censor = match (self.censor, dir > 0.0) {
                        (CensorMode::Pixelate, true) | (CensorMode::Solid, false) => CensorMode::Blur,
                        (CensorMode::Blur, true) | (CensorMode::Pixelate, false) => CensorMode::Solid,
                        _ => CensorMode::Pixelate,
                    };
                    return true;
                }
                Tool::Cursor => {
                    self.cursor_style = if dir > 0.0 { self.cursor_style.next() } else { self.cursor_style.prev() };
                    return true;
                }
                _ => return false,
            }
        }
        if mods.ctrl {
            if self.editing.is_some() && matches!(self.tool, Tool::Text | Tool::Arrow) {
                self.font = if dir > 0.0 { self.font.next() } else { self.font.prev() };
                return true;
            }
            return match self.tool {
                Tool::Number => {
                    self.step_shape = if dir > 0.0 { self.step_shape.next() } else { self.step_shape.prev() };
                    true
                }
                Tool::Line => {
                    self.line_head = if dir > 0.0 { self.line_head.next() } else { self.line_head.prev() };
                    true
                }
                Tool::Pencil => {
                    let next = (self.pen_smooth as i8 + if dir > 0.0 { 1 } else { -1 }).clamp(0, 5) as u8;
                    let changed = next != self.pen_smooth;
                    self.pen_smooth = next;
                    changed
                }
                Tool::Arrow => {
                    let next = step_discrete(self.arrow_text_size, &TEXT_STEPS, u, dir);
                    let changed = (next - self.arrow_text_size).abs() > f32::EPSILON;
                    self.arrow_text_size = next;
                    changed
                }
                Tool::Rect => {
                    let cur = if self.rect_radius.is_finite() { self.rect_radius } else { 0.0 };
                    let next = (cur + steps * 2.0 * u).clamp(0.0, 48.0 * u);
                    let changed = (next - cur).abs() > f32::EPSILON;
                    self.rect_radius = next;
                    changed
                }
                Tool::Censor => {
                    let cur = if self.censor_radius.is_finite() { self.censor_radius } else { 0.0 };
                    let next = (cur + steps * 2.0 * u).clamp(0.0, 48.0 * u);
                    let changed = (next - cur).abs() > f32::EPSILON;
                    self.censor_radius = next;
                    changed
                }
                Tool::Text if self.text_boxed => {
                    let cur = if self.text_radius.is_finite() { self.text_radius } else { 0.0 };
                    let next = (cur + steps * 2.0 * u).clamp(0.0, 32.0 * u);
                    let changed = (next - cur).abs() > f32::EPSILON;
                    self.text_radius = next;
                    changed
                }
                Tool::Text => {
                    self.font = if dir > 0.0 { self.font.next() } else { self.font.prev() };
                    true
                }
                _ => false,
            };
        }

        // Plain wheel: fine velocity-scaled steps (1..5 notches per scroll flick).
        let mag = steps.abs().clamp(1.0, 5.0);
        match self.tool {
            Tool::Text => {
                let cur = if self.text_w.is_finite() { self.text_w } else { 22.0 * u };
                let next = (cur + dir * mag * 2.0 * u).clamp(10.0 * u, 96.0 * u);
                let changed = (next - cur).abs() > f32::EPSILON;
                self.text_w = next;
                changed
            }
            Tool::Number => {
                let cur = if self.number_w.is_finite() { self.number_w } else { 15.0 * u };
                let next = (cur + dir * mag * 1.5 * u).clamp(8.0 * u, 48.0 * u);
                let changed = (next - cur).abs() > f32::EPSILON;
                self.number_w = next;
                changed
            }
            Tool::Censor => {
                let cur = if self.censor_w.is_finite() { self.censor_w } else { 14.0 * u };
                let next = (cur + dir * mag * 2.0 * u).clamp(4.0 * u, 48.0 * u);
                let changed = (next - cur).abs() > f32::EPSILON;
                self.censor_w = next;
                changed
            }
            Tool::Cursor => {
                let def = default_cursor_size(u);
                let cur = if self.cursor_w.is_finite() { self.cursor_w } else { def };
                let next = (cur + dir * mag * 3.0 * u).clamp(16.0 * u, 96.0 * u);
                let changed = (next - cur).abs() > f32::EPSILON;
                self.cursor_w = next;
                changed
            }
            Tool::Arrow => {
                let cw = if self.stroke_w.is_finite() { self.stroke_w } else { 4.0 * u };
                let ct = if self.arrow_text_size.is_finite() { self.arrow_text_size } else { 16.0 * u };
                let nw = (cw + dir * mag * u).clamp(u, 32.0 * u);
                let nt = (ct + dir * mag * 2.0 * u).clamp(10.0 * u, 96.0 * u);
                let changed = (nw - cw).abs() > f32::EPSILON || (nt - ct).abs() > f32::EPSILON;
                self.stroke_w = nw;
                self.arrow_text_size = nt;
                changed
            }
            _ => {
                let cur = if self.stroke_w.is_finite() { self.stroke_w } else { 4.0 * u };
                let next = (cur + dir * mag * u).clamp(u, 32.0 * u);
                let changed = (next - cur).abs() > f32::EPSILON;
                self.stroke_w = next;
                changed
            }
        }
    }

    fn apply_wheel_to_item(&mut self, item: &mut Item, steps: f32, dir: f32, mods: WheelMods, zone: HoverZone, cycle_color: impl Fn(Color, f32) -> Color) -> bool {
        let u = self.unit;
        let is_editing = self.editing == Some(item.id);
        let mag = steps.abs().clamp(1.0, 5.0);
        // Ctrl+Shift+Wheel always adjusts opacity / blur-dim strength across all tools.
        if mods.ctrl && mods.shift {
            let cur = if item.opacity.is_finite() { item.opacity } else { 1.0 };
            let delta = (steps * 0.05).clamp(-0.10, 0.10);
            let next = (cur + delta).clamp(0.10, 1.0);
            if (next - cur).abs() <= f32::EPSILON {
                return false;
            }
            item.opacity = next;
            self.opacity = next;
            self.set_wheel_hud(format!("Opacity {}%", (next * 100.0).round() as i32));
            return true;
        }
        // Zone-Aware Hover Wheel: directly adjust the hovered sub-element without changing unrelated attributes.
        if !mods.ctrl && !mods.shift && !is_editing {
            match (&mut item.kind, zone) {
                (Kind::Line { arrow_scale, .. } | Kind::Arrow { arrow_scale, .. }, HoverZone::ArrowHead) => {
                    let cur = if arrow_scale.is_finite() { *arrow_scale } else { 1.0 };
                    let next = (cur + dir * mag * 0.15).clamp(0.5, 2.5);
                    if (next - cur).abs() <= f32::EPSILON {
                        return false;
                    }
                    *arrow_scale = next;
                    self.arrow_scale = next;
                    self.set_wheel_hud(format!("Arrow ×{next:.2}"));
                    return true;
                }
                (Kind::Arrow { .. } | Kind::Line { .. }, HoverZone::Shaft) => {
                    let cur = if item.width.is_finite() { item.width } else { 4.0 * u };
                    let next = (cur + dir * mag * u).clamp(u, 32.0 * u);
                    if (next - cur).abs() <= f32::EPSILON {
                        return false;
                    }
                    item.width = next;
                    self.stroke_w = next;
                    self.set_wheel_hud(format!("Stroke {}px", (next / u).round() as i32));
                    return true;
                }
                (Kind::Arrow { text_size, .. }, HoverZone::TextBody) => {
                    let ct = if text_size.is_finite() { *text_size } else { 16.0 * u };
                    let nt = (ct + dir * mag * 2.0 * u).clamp(10.0 * u, 96.0 * u);
                    if (nt - ct).abs() <= f32::EPSILON {
                        return false;
                    }
                    *text_size = nt;
                    self.arrow_text_size = nt;
                    self.set_wheel_hud(format!("Text {}pt", (nt / u).round() as i32));
                    return true;
                }
                (Kind::Text { border_width, boxed, frame, tail, fill, .. }, HoverZone::FrameBorder)
                    if (*boxed || frame.is_boxed() || tail.is_some())
                        && (*fill != FillStyle::Solid || (border_width.is_finite() && *border_width > 0.1)) =>
                {
                    let cur = if border_width.is_finite() { *border_width } else { 0.0 };
                    let next = (cur + dir * mag * u).clamp(0.0, 12.0 * u);
                    if (next - cur).abs() <= f32::EPSILON {
                        return false;
                    }
                    *border_width = next;
                    self.border_width = next;
                    self.set_wheel_hud(format!("Border {}px", (next / u).round() as i32));
                    return true;
                }
                (Kind::Number { border_width, fill, .. }, HoverZone::FrameBorder)
                    if *fill != FillStyle::Solid || (border_width.is_finite() && *border_width > 0.1) =>
                {
                    let cur = if border_width.is_finite() { *border_width } else { 0.0 };
                    let next = (cur + dir * mag * u).clamp(0.0, 12.0 * u);
                    if (next - cur).abs() <= f32::EPSILON {
                        return false;
                    }
                    *border_width = next;
                    self.border_width = next;
                    self.set_wheel_hud(format!("Border {}px", (next / u).round() as i32));
                    return true;
                }
                _ => {}
            }
        }
        if mods.shift && !is_editing {
            match (&mut item.kind, zone) {
                (Kind::Text { border_color, .. } | Kind::Number { border_color, .. }, HoverZone::FrameBorder) => {
                    let next = cycle_color(border_color.unwrap_or(item.color), dir);
                    *border_color = Some(next);
                    self.border_color = Some(next);
                    self.set_wheel_hud("Border color".into());
                    return true;
                }
                (Kind::Text { text_color, .. }, HoverZone::TextBody) => {
                    let next = cycle_color(text_color.unwrap_or(item.color), dir);
                    *text_color = Some(next);
                    self.text_color = Some(next);
                    self.set_wheel_hud("Text color".into());
                    return true;
                }
                (Kind::Arrow { text_color, .. }, HoverZone::TextBody) => {
                    let next = cycle_color(text_color.unwrap_or(Color(255, 255, 255)), dir);
                    *text_color = Some(next);
                    self.text_color = Some(next);
                    self.set_wheel_hud("Text color".into());
                    return true;
                }
                (Kind::Line { head_shape, .. }, HoverZone::ArrowHead) => {
                    *head_shape = if dir > 0.0 { head_shape.next() } else { head_shape.prev() };
                    self.line_shape = *head_shape;
                    self.set_wheel_hud(format!("Shape {}", head_shape.label()));
                    return true;
                }
                (Kind::Arrow { head_shape, .. }, HoverZone::ArrowHead) => {
                    *head_shape = if dir > 0.0 { head_shape.next() } else { head_shape.prev() };
                    self.arrow_shape = *head_shape;
                    self.set_wheel_hud(format!("Shape {}", head_shape.label()));
                    return true;
                }
                _ => {}
            }
        }
        if mods.ctrl && !is_editing {
            match (&mut item.kind, zone) {
                (Kind::Line { head, .. }, HoverZone::ArrowHead) => {
                    *head = if dir > 0.0 { head.next() } else { head.prev() };
                    self.line_head = *head;
                    self.set_wheel_hud(format!("Ends {}", head.label()));
                    return true;
                }
                (Kind::Arrow { head, .. }, HoverZone::ArrowHead) => {
                    *head = if dir > 0.0 { head.next() } else { head.prev() };
                    self.arrow_head = *head;
                    self.set_wheel_hud(format!("Ends {}", head.label()));
                    return true;
                }
                (Kind::Line { curve, .. }, HoverZone::Node) => {
                    *curve = if dir > 0.0 { curve.next() } else { curve.prev() };
                    self.curve_mode = *curve;
                    self.set_wheel_hud(format!("Curve {}", curve.label()));
                    return true;
                }
                (Kind::Line { style, .. } | Kind::Arrow { style, .. }, HoverZone::Shaft) => {
                    *style = if dir > 0.0 { style.next() } else { style.prev() };
                    self.stroke_style = *style;
                    self.set_wheel_hud(format!("Style {}", style.label()));
                    return true;
                }
                (Kind::Text { font, text, ext, box_width, style, .. }, HoverZone::TextBody) => {
                    *font = if dir > 0.0 { font.next() } else { font.prev() };
                    self.font = *font;
                    *ext = text_extent_styled(text, item.width, *font, *style, *box_width);
                    self.set_wheel_hud(format!("Font {}", font.label()));
                    return true;
                }
                (Kind::Arrow { font, .. }, HoverZone::TextBody) => {
                    *font = if dir > 0.0 { font.next() } else { font.prev() };
                    self.font = *font;
                    self.set_wheel_hud(format!("Font {}", font.label()));
                    return true;
                }
                (Kind::Text { radius, boxed, frame, tail, .. }, HoverZone::FrameBorder) if *boxed || frame.is_boxed() || tail.is_some() => {
                    let cur = if radius.is_finite() { *radius } else { 0.0 };
                    let next = (cur + steps * 2.0 * u).clamp(0.0, 32.0 * u);
                    if (next - cur).abs() <= f32::EPSILON {
                        return false;
                    }
                    *radius = next;
                    self.text_radius = next;
                    self.set_wheel_hud(format!("Radius {}px", (next / u).round() as i32));
                    return true;
                }
                (Kind::Number { radius, .. }, HoverZone::FrameBorder) => {
                    let cur = if radius.is_finite() { *radius } else { 0.0 };
                    let next = (cur + steps * 2.0 * u).clamp(0.0, 24.0 * u);
                    if (next - cur).abs() <= f32::EPSILON {
                        return false;
                    }
                    *radius = next;
                    self.step_radius = next;
                    self.set_wheel_hud(format!("Radius {}px", (next / u).round() as i32));
                    return true;
                }
                (Kind::Text { fill, .. }, HoverZone::FrameFill) => {
                    *fill = if dir > 0.0 { fill.next() } else { fill.prev() };
                    self.fill_style = *fill;
                    self.set_wheel_hud(format!("Fill {}", fill.label()));
                    return true;
                }
                (Kind::Rect { fill, .. }, HoverZone::FrameFill) => {
                    *fill = match (*fill, dir > 0.0) {
                        (None, true) => Some(FillStyle::Solid),
                        (Some(FillStyle::Solid), true) => Some(FillStyle::Dim),
                        (Some(FillStyle::Dim), true) => Some(FillStyle::Blur),
                        (Some(FillStyle::Blur), true) => None,
                        (None, false) => Some(FillStyle::Blur),
                        (Some(FillStyle::Blur), false) => Some(FillStyle::Dim),
                        (Some(FillStyle::Dim), false) => Some(FillStyle::Solid),
                        (Some(FillStyle::Solid), false) => None,
                    };
                    self.rect_fill = *fill;
                    let lbl = fill.map_or("Line", |f| f.label());
                    self.set_wheel_hud(format!("Fill {lbl}"));
                    return true;
                }
                (Kind::Number { shape, .. }, HoverZone::Badge) => {
                    *shape = if dir > 0.0 { shape.next() } else { shape.prev() };
                    self.step_shape = *shape;
                    self.set_wheel_hud(format!("Shape {}", shape.label()));
                    return true;
                }
                (Kind::Number { seq, .. }, HoverZone::Tail) => {
                    *seq = seq.toggle();
                    self.step_seq = *seq;
                    self.set_wheel_hud(format!("Step {}", seq.label()));
                    return true;
                }
                (Kind::Text { frame, boxed, .. }, HoverZone::Tail) => {
                    *frame = if dir > 0.0 { frame.next() } else { frame.prev() };
                    *boxed = frame.is_boxed();
                    self.text_frame = *frame;
                    self.text_boxed = *boxed;
                    self.set_wheel_hud(format!("Frame {}", frame.label()));
                    return true;
                }
                (Kind::Censor { radius, .. }, _) => {
                    let cur = if radius.is_finite() { *radius } else { 0.0 };
                    let next = (cur + steps * 2.0 * u).clamp(0.0, 48.0 * u);
                    if (next - cur).abs() <= f32::EPSILON {
                        return false;
                    }
                    *radius = next;
                    self.censor_radius = next;
                    self.set_wheel_hud(format!("Radius {}px", (next / u).round() as i32));
                    return true;
                }
                _ => {}
            }
        }
        // Two-tier contextual wheel: while editing text inside a framed Text/Arrow, Shift+Wheel edits text color & Ctrl+Wheel edits font.
        if is_editing && matches!(item.kind, Kind::Text { .. } | Kind::Arrow { .. }) {
            if mods.shift {
                let next = match &mut item.kind {
                    Kind::Text { text_color, .. } | Kind::Arrow { text_color, .. } => {
                        let base = text_color.unwrap_or(item.color);
                        let c = cycle_color(base, dir);
                        *text_color = Some(c);
                        c
                    }
                    _ => unreachable!(),
                };
                self.text_color = Some(next);
                return true;
            }
            if mods.ctrl {
                match &mut item.kind {
                    Kind::Text { font, text, ext, .. } => {
                        *font = if dir > 0.0 { font.next() } else { font.prev() };
                        self.font = *font;
                        *ext = text_extent_font(text, item.width, *font);
                        return true;
                    }
                    Kind::Arrow { font, .. } => {
                        *font = if dir > 0.0 { font.next() } else { font.prev() };
                        self.font = *font;
                        return true;
                    }
                    _ => {}
                }
            }
        }
        if mods.shift {
            match &mut item.kind {
                Kind::Censor { mode, .. } => {
                    *mode = match (*mode, dir > 0.0) {
                        (CensorMode::Pixelate, true) | (CensorMode::Solid, false) => CensorMode::Blur,
                        (CensorMode::Blur, true) | (CensorMode::Pixelate, false) => CensorMode::Solid,
                        _ => CensorMode::Pixelate,
                    };
                    self.censor = *mode;
                    return true;
                }
                Kind::Cursor { style, .. } => {
                    *style = if dir > 0.0 { style.next() } else { style.prev() };
                    self.cursor_style = *style;
                    return true;
                }
                _ => {
                    let next = cycle_color(item.color, dir);
                    item.color = next;
                    self.color = next;
                    return true;
                }
            }
        }
        if mods.ctrl {
            return match &mut item.kind {
                Kind::Number { shape, .. } => {
                    *shape = if dir > 0.0 { shape.next() } else { shape.prev() };
                    self.step_shape = *shape;
                    true
                }
                Kind::Arrow { text_size, .. } => {
                    let next = step_discrete(*text_size, &TEXT_STEPS, u, dir);
                    if (next - *text_size).abs() <= f32::EPSILON {
                        return false;
                    }
                    *text_size = next;
                    self.arrow_text_size = next;
                    true
                }
                Kind::Line { head, .. } => {
                    *head = if dir > 0.0 { head.next() } else { head.prev() };
                    self.line_head = *head;
                    true
                }
                Kind::Pencil { smooth, .. } => {
                    let next = (*smooth as i8 + if dir > 0.0 { 1 } else { -1 }).clamp(0, 5) as u8;
                    if next == *smooth {
                        return false;
                    }
                    *smooth = next;
                    self.pen_smooth = next;
                    true
                }
                Kind::Rect { radius, .. } => {
                    let cur = if radius.is_finite() { *radius } else { 0.0 };
                    let next = (cur + steps * 2.0 * u).clamp(0.0, 48.0 * u);
                    if (next - cur).abs() <= f32::EPSILON {
                        return false;
                    }
                    *radius = next;
                    self.rect_radius = next;
                    true
                }
                Kind::Text { boxed: true, radius, .. } => {
                    let cur = if radius.is_finite() { *radius } else { 0.0 };
                    let next = (cur + steps * 2.0 * u).clamp(0.0, 32.0 * u);
                    if (next - cur).abs() <= f32::EPSILON {
                        return false;
                    }
                    *radius = next;
                    self.text_radius = next;
                    true
                }
                Kind::Text { font, text, ext, style, box_width, .. } => {
                    *font = if dir > 0.0 { font.next() } else { font.prev() };
                    self.font = *font;
                    *ext = text_extent_styled(text, item.width, *font, *style, *box_width);
                    true
                }
                _ => false,
            };
        }

        // Plain wheel: fine velocity-scaled steps (1..5 notches per scroll flick).
        let mag = steps.abs().clamp(1.0, 5.0);
        match &mut item.kind {
            Kind::Text { text, ext, font, style, box_width, .. } => {
                let cur = if item.width.is_finite() { item.width } else { 22.0 * u };
                let next = (cur + dir * mag * 2.0 * u).clamp(10.0 * u, 96.0 * u);
                if (next - cur).abs() <= f32::EPSILON {
                    return false;
                }
                item.width = next;
                self.text_w = next;
                *ext = text_extent_styled(text, next, *font, *style, *box_width);
                true
            }
            Kind::Number { label, label_ext, .. } => {
                let cur = if item.width.is_finite() { item.width } else { 15.0 * u };
                let next = (cur + dir * mag * 1.5 * u).clamp(8.0 * u, 48.0 * u);
                if (next - cur).abs() <= f32::EPSILON {
                    return false;
                }
                item.width = next;
                self.number_w = next;
                *label_ext = if label.is_empty() { (0.0, 0.0) } else { text_extent(label, step_label_font(next)) };
                true
            }
            Kind::Arrow { text_size, .. } => {
                let cw = if item.width.is_finite() { item.width } else { 4.0 * u };
                let ct = if text_size.is_finite() { *text_size } else { 16.0 * u };
                let nw = (cw + dir * mag * u).clamp(u, 32.0 * u);
                let nt = (ct + dir * mag * 2.0 * u).clamp(10.0 * u, 96.0 * u);
                if (nw - cw).abs() <= f32::EPSILON && (nt - ct).abs() <= f32::EPSILON {
                    return false;
                }
                item.width = nw;
                self.stroke_w = nw;
                *text_size = nt;
                self.arrow_text_size = nt;
                true
            }
            Kind::Censor { .. } => {
                let cur = if item.width.is_finite() { item.width } else { 14.0 * u };
                let next = (cur + dir * mag * 2.0 * u).clamp(4.0 * u, 48.0 * u);
                if (next - cur).abs() <= f32::EPSILON {
                    return false;
                }
                item.width = next;
                self.censor_w = next;
                true
            }
            Kind::Cursor { .. } => {
                let def = default_cursor_size(u);
                let cur = if item.width.is_finite() { item.width } else { def };
                let next = (cur + dir * mag * 3.0 * u).clamp(16.0 * u, 96.0 * u);
                if (next - cur).abs() <= f32::EPSILON {
                    return false;
                }
                item.width = next;
                self.cursor_w = next;
                true
            }
            _ => {
                let cur = if item.width.is_finite() { item.width } else { 4.0 * u };
                let next = (cur + dir * mag * u).clamp(u, 32.0 * u);
                if (next - cur).abs() <= f32::EPSILON {
                    return false;
                }
                item.width = next;
                self.stroke_w = next;
                true
            }
        }
    }

    /// Duplicates the currently selected item offset diagonally (ShareX `Ctrl+D`).
    pub fn duplicate_selected(&mut self) -> bool {
        self.finish_edit();
        let Some(id) = self.selected else { return false };
        let Some(orig) = self.item(id).cloned() else { return false };
        self.push_undo();
        let offset = 12.0 * self.unit;
        let mut copy = orig.moved((offset, offset));
        copy.id = self.next_id;
        self.next_id += 1;
        if let Kind::Number { n, .. } = &mut copy.kind {
            *n = self.next_number();
        }
        let new_id = copy.id;
        self.items.push(copy);
        self.selected = Some(new_id);
        true
    }

    /// Moves the currently selected item by `(dx, dy)` logical pixels (ShareX arrow keys nudge).
    pub fn nudge_selected(&mut self, dx: i32, dy: i32) -> bool {
        if dx == 0 && dy == 0 {
            return false;
        }
        let Some(id) = self.selected else { return false };
        let Some(orig) = self.item(id).cloned() else { return false };
        self.push_undo();
        let moved = orig.moved((dx as f32 * self.unit, dy as f32 * self.unit));
        self.replace_item(id, moved);
        true
    }

    pub fn set_censor_mode(&mut self, m: CensorMode) {
        self.censor = m;
        if let Some(id) = self.selected
            && self.item(id).is_some_and(|i| matches!(i.kind, Kind::Censor { mode, .. } if mode != m))
        {
            self.push_undo();
            if let Some(Item { kind: Kind::Censor { mode, .. }, .. }) = self.item_mut(id) {
                *mode = m;
            }
        }
    }

    pub fn set_connect_steps(&mut self, on: bool) {
        self.connect_steps = on;
    }

    pub fn toggle_connect_steps(&mut self) {
        self.connect_steps = !self.connect_steps;
    }

    // ---- the text being typed

    /// Sets the independent arrowhead scale (`0.5..=2.5`) on defaults and selected Line/Arrow/Pencil.
    pub fn step_arrow_scale(&mut self, delta: f32) {
        if !delta.is_finite() {
            return;
        }
        let cur = if self.arrow_scale.is_finite() { self.arrow_scale } else { 1.0 };
        let next = (cur + delta * 0.15).clamp(0.5, 2.5);
        self.arrow_scale = next;
        self.set_wheel_hud(format!("Arrow ×{next:.2}"));
        let Some(id) = self.selected else { return };
        if self.item(id).is_some_and(|i| match &i.kind {
            Kind::Line { arrow_scale, .. } | Kind::Arrow { arrow_scale, .. } | Kind::Pencil { arrow_scale, .. } => (*arrow_scale - next).abs() > f32::EPSILON,
            _ => false,
        }) {
            self.push_undo();
            if let Some(it) = self.item_mut(id) {
                match &mut it.kind {
                    Kind::Line { arrow_scale, .. } | Kind::Arrow { arrow_scale, .. } | Kind::Pencil { arrow_scale, .. } => *arrow_scale = next,
                    _ => {}
                }
            }
        }
    }

    /// Sets concise Micro-HUD feedback text shown briefly near the cursor.
    pub fn set_wheel_hud(&mut self, text: String) {
        self.wheel_hud = Some((text, std::time::Instant::now()));
    }

    /// Toggles bold/italic/underline/strikethrough on `Kind::Text` (whole item when `sel` is `None`, or only the selected char range).
    pub fn toggle_text_style_range(&mut self, sel: Option<(usize, usize)>, mut f: impl FnMut(&mut TextStyleFlags)) {
        if let Some(id) = self.selected
            && self.item(id).is_some_and(|i| matches!(i.kind, Kind::Text { .. }))
        {
            self.push_undo();
            if let Some(Item { kind: Kind::Text { style, spans, text, ext, box_width, font, .. }, width, .. }) = self.item_mut(id) {
                if let Some((s, e)) = sel.filter(|(a, b)| a < b) {
                    let len = text.chars().count();
                    let s = s.min(len);
                    let e = e.min(len);
                    if s < e {
                        let mut per_char = vec![*style; len];
                        for sp in spans.iter() {
                            for slot in per_char.iter_mut().take(sp.end.min(len)).skip(sp.start.min(len)) {
                                *slot = sp.style;
                            }
                        }
                        for slot in per_char.iter_mut().take(e).skip(s) {
                            f(slot);
                        }
                        let mut next_spans = Vec::new();
                        let mut cur_s = 0usize;
                        let mut cur_st = per_char[0];
                        for (i, &st) in per_char.iter().enumerate().skip(1) {
                            if st != cur_st {
                                next_spans.push(TextSpan { start: cur_s, end: i, style: cur_st });
                                cur_s = i;
                                cur_st = st;
                            }
                        }
                        next_spans.push(TextSpan { start: cur_s, end: len, style: cur_st });
                        *spans = next_spans;
                        *ext = text_extent_styled(text, *width, *font, *style, *box_width);
                        return;
                    }
                }
                f(style);
                let next_st = *style;
                spans.clear();
                *ext = text_extent_styled(text, *width, *font, next_st, *box_width);
                self.text_style = next_st;
            }
            return;
        }
        f(&mut self.text_style);
    }

    /// Toggles bold/italic/underline/strikethrough on `Kind::Text` defaults and selected text.
    pub fn toggle_text_style(&mut self, f: impl FnMut(&mut TextStyleFlags)) {
        self.toggle_text_style_range(None, f);
    }

    /// Sets horizontal alignment (`Left`/`Center`/`Right`) on `Kind::Text` defaults and selected text.
    pub fn set_text_align(&mut self, align: TextAlign) {
        self.text_align = align;
        let Some(id) = self.selected else { return };
        if self.item(id).is_some_and(|i| matches!(i.kind, Kind::Text { .. })) {
            self.push_undo();
            if let Some(Item { kind: Kind::Text { align: a, .. }, .. }) = self.item_mut(id) {
                *a = align;
            }
        }
    }

    /// Selects font by index (`0..=4`) for `Ctrl+1..5` shortcuts.
    pub fn set_font_index(&mut self, idx: usize) {
        let fonts = [FontFamily::Sans, FontFamily::Montserrat, FontFamily::Dosis, FontFamily::Amatic, FontFamily::Serif];
        let Some(&font) = fonts.get(idx) else { return };
        self.font = font;
        self.set_wheel_hud(format!("Font {}", font.label()));
        let Some(id) = self.selected else { return };
        if self.item(id).is_some_and(|i| matches!(i.kind, Kind::Text { .. } | Kind::Arrow { .. })) {
            self.push_undo();
            if let Some(it) = self.item_mut(id) {
                let w = it.width;
                match &mut it.kind {
                    Kind::Text { font: f, text, ext, style, box_width, .. } => {
                        *f = font;
                        *ext = text_extent_styled(text, w, font, *style, *box_width);
                    }
                    Kind::Arrow { font: f, .. } => *f = font,
                    _ => {}
                }
            }
        }
    }

    /// Identifies the specific sub-element of item `id` under pointer `p` for Zone-Aware Hover Wheel styling.
    pub fn hover_zone(&self, id: u32, p: PtF) -> HoverZone {
        let Some(it) = self.item(id) else { return HoverZone::Body };
        let dist_pt = |a: PtF, b: PtF| ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt();
        match &it.kind {
            Kind::Line { a, b, nodes, head, arrow_scale, .. } => {
                if nodes.iter().any(|n| dist_pt(p, *n) <= 10.0) {
                    return HoverZone::Node;
                }
                let reach = ((it.width * 3.8).max(10.0) * arrow_scale.clamp(0.5, 2.5)) + 10.0;
                if head.has_end() && dist_pt(p, *b) <= reach {
                    HoverZone::ArrowHead
                } else if head.has_start() && dist_pt(p, *a) <= reach {
                    HoverZone::ArrowHead
                } else {
                    HoverZone::Shaft
                }
            }
            Kind::Arrow { a, b, head, arrow_scale, text, text_size, font, align, .. } => {
                if let Some(lay) = arrow_text_layout(*a, *b, *head, it.width, text, *text_size, *font, *align) {
                    let tr = FRect { l: lay.box_origin.0, t: lay.box_origin.1, r: lay.box_origin.0 + lay.ext.0, b: lay.box_origin.1 + lay.ext.1 };
                    if tr.inflate(6.0).contains(p) {
                        return HoverZone::TextBody;
                    }
                }
                let reach = ((it.width * 3.8).max(10.0) * arrow_scale.clamp(0.5, 2.5)) + 10.0;
                if head.has_end() && dist_pt(p, *b) <= reach {
                    HoverZone::ArrowHead
                } else if head.has_start() && dist_pt(p, *a) <= reach {
                    HoverZone::ArrowHead
                } else {
                    HoverZone::Shaft
                }
            }
            Kind::Text { at, ext, box_width, box_height, tail, boxed, frame, border_width, .. } => {
                if *boxed || frame.is_boxed() || tail.is_some() {
                    if let Some(tip) = tail
                        && dist_pt(p, *tip) <= 14.0
                    {
                        return HoverZone::Tail;
                    }
                    let b = text_callout_box_sized(*at, *ext, *box_width, *box_height, it.width);
                    let edge_tol = border_width.max(2.0) + 8.0;
                    let inner = b.inflate(-edge_tol);
                    if b.inflate(6.0).contains(p) && !(inner.width() > 0.0 && inner.height() > 0.0 && inner.contains(p)) {
                        return HoverZone::FrameBorder;
                    }
                    let txt_r = FRect { l: at.0, t: at.1, r: at.0 + ext.0, b: at.1 + ext.1 };
                    if txt_r.inflate(4.0).contains(p) {
                        return HoverZone::TextBody;
                    }
                    HoverZone::FrameFill
                } else {
                    HoverZone::TextBody
                }
            }
            Kind::Number { at, arrow, border_width, .. } => {
                if let Some(tip) = arrow
                    && dist_pt(p, *tip) <= (it.width * 0.6).max(10.0)
                {
                    return HoverZone::Tail;
                }
                let d = dist_pt(p, *at);
                let edge_tol = border_width.max(2.0) + 5.0;
                if (d - it.width).abs() <= edge_tol && d >= it.width * 0.65 {
                    HoverZone::FrameBorder
                } else {
                    HoverZone::Badge
                }
            }
            Kind::Rect { r, fill, .. } if fill.is_some() => {
                let inner = r.inflate(-(it.width * 0.5 + 8.0));
                if inner.width() > 0.0 && inner.height() > 0.0 && inner.contains(p) {
                    HoverZone::FrameFill
                } else {
                    HoverZone::FrameBorder
                }
            }
            _ => HoverZone::Body,
        }
    }

    /// A text item is made at `at` with optional explicit box size and callout tail, and typed into.
    pub fn begin_text_with_box(&mut self, at: PtF, box_width: Option<f32>, box_height: Option<f32>, tail: Option<PtF>) -> u32 {
        self.finish_edit();
        self.push_undo();
        let font = self.font;
        let frame = if self.text_frame.is_boxed() {
            self.text_frame
        } else if self.text_boxed || tail.is_some() || box_width.is_some() || box_height.is_some() {
            TextFrame::Box
        } else {
            TextFrame::Plain
        };
        let boxed = frame.is_boxed();
        let style = self.text_style;
        let align = self.text_align;
        let item = self.make_item(Kind::Text {
            at,
            text: String::new(),
            ext: (0.0, 0.0),
            box_width,
            box_height,
            style,
            spans: Vec::new(),
            align,
            tail,
            font,
            boxed,
            frame,
            radius: self.text_radius,
            fill: self.fill_style,
            text_color: self.text_color,
            border_color: self.border_color,
            border_width: self.border_width,
            border_style: self.border_style,
            dash_scale: self.dash_scale,
        });
        let id = item.id;
        let em = item.width;
        let mut item = item;
        if let Kind::Text { ext, .. } = &mut item.kind {
            *ext = text_extent_styled("", em, font, style, box_width);
        }
        self.items.push(item);
        self.editing = Some(id);
        self.edit_fresh = true;
        self.selected = Some(id);
        id
    }

    /// A text item is made at `at` (optionally with a callout triangle `tail`) and typed into.
    pub fn begin_text_with_tail(&mut self, at: PtF, tail: Option<PtF>) -> u32 {
        self.begin_text_with_box(at, None, None, tail)
    }

    /// A text item is made at `at` and typed into.
    pub fn begin_text(&mut self, at: PtF) -> u32 {
        self.begin_text_with_tail(at, None)
    }

    /// An existing text, numbered marker label, or arrow label is typed into again.
    pub fn edit_text(&mut self, id: u32) {
        if self.editing == Some(id) {
            return;
        }
        self.finish_edit();
        if matches!(self.item(id).map(|i| &i.kind), Some(Kind::Text { .. } | Kind::Number { .. } | Kind::Arrow { .. })) {
            self.push_undo();
            self.editing = Some(id);
            self.edit_fresh = false;
            self.selected = Some(id);
        }
    }

    fn with_text(&mut self, f: impl FnOnce(&mut String)) -> bool {
        let Some(id) = self.editing else { return false };
        let Some(i) = self.item_mut(id) else { return false };
        let w = i.width;
        match &mut i.kind {
            Kind::Text { text, ext, font, style, spans, box_width, .. } => {
                f(text);
                let len = text.chars().count();
                spans.retain_mut(|sp| {
                    sp.start = sp.start.min(len);
                    sp.end = sp.end.min(len);
                    sp.start < sp.end
                });
                *ext = text_extent_styled(text, w, *font, *style, *box_width);
                true
            }
            Kind::Number { custom_text, n, seq, .. } => {
                let mut buf = custom_text.clone().unwrap_or_else(|| format_step(*n, *seq));
                f(&mut buf);
                *custom_text = if buf.is_empty() { None } else { Some(buf) };
                true
            }
            Kind::Arrow { text, .. } => {
                f(text);
                true
            }
            _ => false,
        }
    }

    pub fn type_text(&mut self, s: &str) -> bool {
        let single_line = self.editing.and_then(|id| self.item(id)).is_some_and(|i| matches!(i.kind, Kind::Number { .. }));
        let clean: String = s.chars().filter(|c| !c.is_control() || (!single_line && *c == '\n')).collect();
        if clean.is_empty() {
            return false;
        }
        self.with_text(|t| t.push_str(&clean))
    }

    pub fn backspace(&mut self) -> bool {
        self.with_text(|t| {
            t.pop();
        })
    }

    /// Replaces the currently edited text verbatim (synced from the floating Win32 `EDIT` control).
    pub fn set_editing_text(&mut self, new_text: &str) -> bool {
        let single_line = self.editing.and_then(|id| self.item(id)).is_some_and(|i| matches!(i.kind, Kind::Number { .. }));
        let clean: String = new_text.chars().filter(|c| !c.is_control() || (!single_line && *c == '\n')).collect();
        self.with_text(|t| *t = clean)
    }

    /// Returns `(current_text, bounds)` for the item currently being typed into (for positioning the floating Win32 `EDIT`).
    pub fn editing_box_info(&self) -> Option<(String, FRect)> {
        let id = self.editing?;
        let it = self.item(id)?;
        let txt = match &it.kind {
            Kind::Text { text, .. } | Kind::Arrow { text, .. } => text.clone(),
            Kind::Number { n, seq, custom_text, .. } => step_display_text(*n, *seq, custom_text),
            _ => return None,
        };
        Some((txt, it.bounds()))
    }

    /// Ends the typing. A text with nothing in it is dropped (with the history step of its making, when it was made by this edit).
    /// Numbered markers and arrows are never dropped when their label is cleared.
    pub fn finish_edit(&mut self) {
        let Some(id) = self.editing.take() else { return };
        if matches!(self.item(id).map(|i| &i.kind), Some(Kind::Number { .. } | Kind::Arrow { .. })) {
            if let Some(Item { kind: Kind::Number { custom_text, label, label_ext, .. }, .. }) = self.item_mut(id) {
                if label.trim().is_empty() {
                    label.clear();
                    *label_ext = (0.0, 0.0);
                }
                if custom_text.as_ref().is_some_and(|s| s.trim().is_empty()) {
                    *custom_text = None;
                }
            }
            if let Some(Item { kind: Kind::Arrow { text, .. }, .. }) = self.item_mut(id)
                && text.trim().is_empty()
            {
                text.clear();
            }
            if let (Some(snap), Some(now)) = (self.undo.last(), self.item(id))
                && snap.items.iter().find(|i| i.id == id) == Some(now)
            {
                self.undo.pop();
            }
            self.edit_fresh = false;
            return;
        }
        let empty_drop = matches!(
            self.item(id).map(|i| &i.kind),
            Some(Kind::Text { text, boxed, frame, box_width, box_height, .. })
                if text.trim().is_empty() && !(*boxed || frame.is_boxed() || box_width.is_some() || box_height.is_some())
        );
        if empty_drop {
            self.items.retain(|i| i.id != id);
            if self.selected == Some(id) {
                self.selected = None;
            }
            // (nothing came of the edit: no step to undo)
            self.undo.pop();
        } else if !self.edit_fresh {
            // an edit that changed nothing is not a step either
            if let (Some(snap), Some(now)) = (self.undo.last(), self.item(id))
                && snap.items.iter().find(|i| i.id == id) == Some(now)
            {
                self.undo.pop();
            }
        }
        self.edit_fresh = false;
    }
}

/// The tool whose items are of this kind (a size change picks the width by it).
pub fn tool_of(k: &Kind) -> Tool {
    match k {
        Kind::Arrow { .. } => Tool::Arrow,
        Kind::Line { .. } => Tool::Line,
        Kind::Rect { .. } => Tool::Rect,
        Kind::Ellipse { .. } => Tool::Ellipse,
        Kind::Text { .. } => Tool::Text,
        Kind::Pencil { .. } => Tool::Pencil,
        Kind::Marker(_) => Tool::Marker,
        Kind::Number { .. } => Tool::Number,
        Kind::Censor { .. } => Tool::Censor,
        Kind::Spotlight(_) => Tool::Spotlight,
        Kind::Cursor { .. } => Tool::Cursor,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> Doc {
        Doc::new(Rect::new(100, 100, 500, 400), Rect::new(0, 0, 1920, 1080), 1.0, Color(255, 0, 0))
    }

    fn rect_item(d: &mut Doc, r: FRect) -> u32 {
        d.tool = Tool::Rect;
        let it = d.new_item(Kind::Rect { r, shape: d.shape_kind, sides: d.active_rect_sides(), radius: d.rect_radius, style: d.stroke_style, dash_scale: d.dash_scale, fill: d.rect_fill });
        d.add(it)
    }

    #[test]
    fn the_tool_letters_are_the_ones_of_the_brief_and_unique() {
        assert_eq!(Tool::TOOLBAR.len(), 11);
        assert!(!Tool::TOOLBAR.contains(&Tool::Arrow));
        assert!(!Tool::TOOLBAR.contains(&Tool::Ellipse));
        assert!(!Tool::TOOLBAR.contains(&Tool::Crop));
        assert_eq!(Tool::of_letter(' '), Some(Tool::Select));
        assert_eq!(Tool::of_letter('a'), Some(Tool::Line));
        assert_eq!(Tool::of_letter('s'), Some(Tool::Number));
        assert_eq!(Tool::of_letter('e'), Some(Tool::Picker));
        assert_eq!(Tool::of_letter('r'), Some(Tool::Rect));
        assert_eq!(Tool::of_letter('t'), Some(Tool::Text));
        assert_eq!(Tool::of_letter('p'), Some(Tool::Pencil));
        assert_eq!(Tool::of_letter('m'), Some(Tool::Marker));
        assert_eq!(Tool::of_letter('b'), Some(Tool::Censor));
        assert_eq!(Tool::of_letter('h'), Some(Tool::Spotlight));
        assert_eq!(Tool::of_letter('k'), Some(Tool::Cursor));
        assert_eq!(Tool::of_letter('q'), None);
        assert_eq!(Tool::of_letter('o'), None);
        assert_eq!(Tool::of_letter('c'), None);
    }

    #[test]
    fn undo_and_redo_walk_the_history_and_a_new_change_ends_the_redo() {
        let mut d = doc();
        let a = rect_item(&mut d, FRect { l: 110., t: 110., r: 200., b: 200. });
        let b = rect_item(&mut d, FRect { l: 210., t: 110., r: 300., b: 200. });
        assert_eq!(d.items.len(), 2);
        assert!(d.undo());
        assert_eq!(d.items.iter().map(|i| i.id).collect::<Vec<_>>(), vec![a]);
        assert!(d.can_redo());
        assert!(d.redo());
        assert_eq!(d.items.last().map(|i| i.id), Some(b));
        d.undo();
        let c = rect_item(&mut d, FRect { l: 120., t: 300., r: 160., b: 340. });
        assert!(!d.can_redo(), "a new change ends the redo");
        assert_eq!(d.items.iter().map(|i| i.id).collect::<Vec<_>>(), vec![a, c]);
        let mut empty = doc();
        assert!(!empty.undo() && !empty.redo());
    }

    #[test]
    fn the_history_is_bounded() {
        let mut d = doc();
        for i in 0..(HISTORY + 20) {
            rect_item(&mut d, FRect { l: 110. + i as f32, t: 110., r: 200., b: 200. });
        }
        let mut steps = 0;
        while d.undo() {
            steps += 1;
        }
        assert_eq!(steps, HISTORY);
    }

    #[test]
    fn the_topmost_item_is_the_one_hit_and_a_rectangle_is_picked_by_its_border() {
        let mut d = doc();
        let big = rect_item(&mut d, FRect { l: 110., t: 110., r: 400., b: 390. });
        let small = rect_item(&mut d, FRect { l: 200., t: 200., r: 300., b: 300. });
        assert_eq!(d.top_hit((200., 250.)), Some(small), "on the small one's border");
        assert_eq!(d.top_hit((110., 250.)), Some(big), "on the big one's border");
        assert_eq!(d.top_hit((250., 250.)), None, "the inside of an outline is not the item");
        assert_eq!(d.top_hit((450., 250.)), None);
    }

    #[test]
    fn a_line_is_hit_near_it_and_not_beyond_its_ends() {
        let mut d = doc();
        d.tool = Tool::Line;
        let it = d.new_item(Kind::Line { a: (150., 150.), b: (350., 150.), nodes: Vec::new(), curve: CurveMode::CatmullRom, head: ArrowEnds::None, head_shape: ArrowShape::Filled, arrow_scale: 1.0, style: StrokeStyle::Solid, dash_scale: 1.0 });
        let id = d.add(it);
        assert_eq!(d.top_hit((250., 153.)), Some(id));
        assert_eq!(d.top_hit((250., 180.)), None);
        assert_eq!(d.top_hit((380., 150.)), None);
    }

    #[test]
    fn a_numbered_marker_renumbers_after_a_delete_and_restores_on_undo() {
        let mut d = doc();
        d.tool = Tool::Number;
        for k in 1..=3 {
            assert_eq!(d.next_number(), k);
            let it = d.new_item(Kind::Number {
                at: (150. + 40. * k as f32, 150.),
                n: k,
                seq: StepSeq::Digits,
                custom_text: None,
                shape: StepShape::Circle,
                radius: 6.0,
                fill: FillStyle::Solid,
                text_color: None,
                border_color: None,
                border_width: 0.0,
                border_style: StrokeStyle::Solid,
                dash_scale: 1.0,
                arrow: None,
                label: String::new(),
                label_ext: (0.0, 0.0),
            });
            d.add(it);
        }
        d.selected = Some(d.items[1].id);
        assert!(d.delete_selected());
        assert_eq!(d.next_number(), 3, "deleting #2 shifts #3 down to #2");
        d.undo();
        assert_eq!(d.items.len(), 3);
        assert_eq!(d.next_number(), 4);
    }

    #[test]
    fn shift_keeps_a_line_on_a_45_degree_step_and_a_box_square() {
        let p = constrain_line((0., 0.), (100., 12.));
        assert!(p.1.abs() < 1e-3, "exactly horizontal: {p:?}");
        let q = constrain_line((10., 10.), (60., 70.));
        assert!(((q.0 - 10.) - (q.1 - 10.)).abs() < 1e-3, "{q:?}: on the diagonal");
        let len = ((60f32 - 10.).powi(2) + (70f32 - 10.).powi(2)).sqrt();
        let got = ((q.0 - 10.).powi(2) + (q.1 - 10.).powi(2)).sqrt();
        assert!((len - got).abs() < 0.01, "the length is kept");
        assert_eq!(constrain_square((10., 10.), (50., 25.)), (50., 50.));
        assert_eq!(constrain_square((10., 10.), (-20., 25.)), (-20., 40.), "the direction of each side is kept");
    }

    #[test]
    fn a_handle_drags_its_side_or_corner_and_flips_when_it_crosses() {
        let r = FRect { l: 100., t: 100., r: 200., b: 200. };
        assert_eq!(resize_rect(r, Handle::E, (260., 50.), false), FRect { l: 100., t: 100., r: 260., b: 200. });
        assert_eq!(resize_rect(r, Handle::NW, (120., 130.), false), FRect { l: 120., t: 130., r: 200., b: 200. });
        let flipped = resize_rect(r, Handle::W, (260., 0.), false);
        assert_eq!((flipped.l, flipped.r), (200., 260.));
        let sq = resize_rect(r, Handle::SE, (300., 250.), true);
        assert_eq!((sq.width(), sq.height()), (200., 200.), "square: the longer side wins");
        assert_eq!((sq.l, sq.t), (100., 100.), "and the opposite corner stays");
    }

    #[test]
    fn spotlight_holes_leave_pieces_that_cover_exactly_the_rest() {
        let outer = FRect { l: 0., t: 0., r: 100., b: 100. };
        let holes = [FRect { l: 10., t: 10., r: 40., b: 40. }, FRect { l: 30., t: 30., r: 60., b: 60. }];
        let pieces = subtract_rects(outer, &holes);
        let area: f32 = pieces.iter().map(|p| p.width() * p.height()).sum();
        // the union of the holes is 900 + 900 - 100 = 1700
        assert!((area - (10000. - 1700.)).abs() < 0.01, "area {area}");
        for p in &pieces {
            for h in &holes {
                assert!(p.intersect(h).is_none(), "{p:?} must not overlap {h:?}");
            }
        }
        assert_eq!(subtract_rects(outer, &[]), vec![outer]);
    }

    #[test]
    fn text_is_typed_dropped_when_empty_and_edited_again_as_one_step() {
        let mut d = doc();
        d.tool = Tool::Text;
        let id = d.begin_text((150., 150.));
        assert!(d.type_text("hi"));
        d.type_text("\u{1}x\n");
        d.type_text("yo");
        assert!(d.backspace());
        d.finish_edit();
        let Kind::Text { text, ext, .. } = &d.item(id).unwrap().kind else { panic!() };
        assert_eq!(text, "hix\ny");
        assert!(ext.1 > 2.0 * d.item(id).unwrap().width, "two lines tall");
        // one step to undo for the whole typing
        assert!(d.undo());
        assert!(d.item(id).is_none());
        d.redo();
        // an empty text leaves nothing, and no step
        let before = d.can_undo();
        let id2 = d.begin_text((200., 200.));
        d.finish_edit();
        assert!(d.item(id2).is_none());
        assert_eq!(d.can_undo(), before);
        // editing again is one more step, and an edit that changes nothing is none
        d.edit_text(id);
        d.type_text("!");
        d.finish_edit();
        assert!(d.undo());
        let Kind::Text { text, .. } = &d.item(id).unwrap().kind else { panic!() };
        assert_eq!(text, "hix\ny");
        d.redo();
        d.edit_text(id);
        let steps = d.undo.len();
        d.finish_edit();
        assert_eq!(d.undo.len(), steps - 1, "no change, no step");
    }

    #[test]
    fn colour_and_size_apply_to_the_selected_item_as_one_step_each() {
        let mut d = doc();
        let id = rect_item(&mut d, FRect { l: 110., t: 110., r: 200., b: 200. });
        d.selected = Some(id);
        d.set_color(Color(0, 0, 255));
        assert_eq!(d.item(id).unwrap().color, Color(0, 0, 255));
        d.set_size(2);
        assert_eq!(d.item(id).unwrap().width, STROKES[2]);
        d.undo();
        assert_eq!(d.item(id).unwrap().width, STROKES[1]);
        d.undo();
        assert_eq!(d.item(id).unwrap().color, Color(255, 0, 0));
        // the same colour again is no step
        let steps = d.undo.len();
        d.set_color(Color(255, 0, 0));
        assert_eq!(d.undo.len(), steps);
    }

    #[test]
    fn escape_ends_typing_then_the_draft_then_the_selection_and_only_then_is_the_snips() {
        let mut d = doc();
        let id = rect_item(&mut d, FRect { l: 110., t: 110., r: 200., b: 200. });
        d.selected = Some(id);
        assert!(d.escape(), "deselects");
        assert!(!d.escape(), "nothing left: the snip is cancelled");
        d.begin_text((150., 150.));
        d.type_text("a");
        assert!(d.escape(), "finishes the typing");
        assert!(d.editing.is_none());
    }

    #[test]
    fn moving_an_item_moves_every_point_of_it() {
        let it = Item { id: 1, kind: Kind::Pencil { pts: vec![(1., 1.), (5., 7.)], smooth: 0, style: StrokeStyle::Solid, head: ArrowEnds::None, head_shape: ArrowShape::Filled, arrow_scale: 1.0, dash_scale: 1.0 }, color: Color(0, 0, 0), width: 3., opacity: 1.0, shadow: false, shadow_opacity: SHADOW_OPACITY_DEFAULT, shadow_blur: SHADOW_BLUR_DEFAULT };
        let m = it.moved((10., -1.));
        assert_eq!(m.kind, Kind::Pencil { pts: vec![(11., 0.), (15., 6.)], smooth: 0, style: StrokeStyle::Solid, head: ArrowEnds::None, head_shape: ArrowShape::Filled, arrow_scale: 1.0, dash_scale: 1.0 });
        assert_eq!(it.bounds(), FRect { l: -0.5, t: -0.5, r: 6.5, b: 8.5 });
    }

    #[test]
    fn centripetal_curve_and_smooth_polyline_preserve_endpoints() {
        let curve = sample_curve((0., 0.), &[(50., 60.), (120., 10.)], (200., 80.));
        assert_eq!(curve.first().copied(), Some((0., 0.)));
        assert_eq!(curve.last().copied(), Some((200., 80.)));
        assert!(curve.iter().all(|p| p.0.is_finite() && p.1.is_finite()));
        assert!(curve.iter().any(|p| (p.0 - 50.).abs() < 2.0 && (p.1 - 60.).abs() < 2.0), "spline passes through control node");

        let raw = vec![(0., 0.), (50., 0.), (50., 50.), (100., 50.)];
        let sm = smooth_polyline(&raw, 2);
        assert_eq!(sm.first().copied(), Some((0., 0.)));
        assert_eq!(sm.last().copied(), Some((100., 50.)));
        assert!(sm.len() > raw.len());
    }

    #[test]
    fn tail_outer_edges_clip_at_mask_boundary() {
        let mask = MaskShape::RoundedRect { r: FRect { l: 0., t: 0., r: 100., b: 50. }, radius: 10., tail: None };
        let (el, er) = tail_outer_edges(&mask, (30., 25.), (70., 25.), (50., 110.)).expect("outside tip");
        assert!(el.1 > 45.0 && el.1 < 55.0, "left exit near bottom border: {el:?}");
        assert!(er.1 > 45.0 && er.1 < 55.0, "right exit near bottom border: {er:?}");
        assert!(tail_outer_edges(&mask, (30., 25.), (70., 25.), (50., 25.)).is_none());
    }

    #[test]
    fn ends_of_an_arrow_and_edges_of_a_box_are_grips() {
        let a = Item {
            id: 1,
            kind: Kind::Arrow { a: (0., 0.), b: (10., 0.), head: ArrowEnds::End, head_shape: ArrowShape::Filled, arrow_scale: 1.0, style: StrokeStyle::Solid, dash_scale: 1.0, text: String::new(), text_size: 16.0, text_color: None, font: FontFamily::Sans, align: ArrowTextAlign::Horizontal },
            color: Color(0, 0, 0),
            width: 3.,
            opacity: 1.0,
            shadow: false,
            shadow_opacity: SHADOW_OPACITY_DEFAULT,
            shadow_blur: SHADOW_BLUR_DEFAULT,
        };
        assert_eq!(a.grips().len(), 3, "Start + End + center Move");
        let moved = a.with_grip(Grip::End, (10., 4.), true);
        let Kind::Arrow { b, .. } = moved.kind else { panic!() };
        assert!((b.1).abs() < 1e-3, "Shift: a step of 45 degrees, here the horizontal");
        let r = Item { id: 2, kind: Kind::Rect { r: FRect { l: 0., t: 0., r: 10., b: 10. }, shape: ShapeKind::Rect, sides: 4, radius: 0.0, style: StrokeStyle::Solid, dash_scale: 1.0, fill: None }, color: Color(0, 0, 0), width: 3., opacity: 1.0, shadow: false, shadow_opacity: SHADOW_OPACITY_DEFAULT, shadow_blur: SHADOW_BLUR_DEFAULT };
        assert_eq!(r.grips().len(), 9, "8 outer edge handles + center Move");
        let t = Item {
            id: 3,
            kind: Kind::Number {
                at: (0., 0.),
                n: 1,
                seq: StepSeq::Digits,
                custom_text: None,
                shape: StepShape::Circle,
                radius: 6.0,
                fill: FillStyle::Solid,
                text_color: None,
                border_color: None,
                border_width: 0.0,
                border_style: StrokeStyle::Solid,
                dash_scale: 1.0,
                arrow: None,
                label: String::new(),
                label_ext: (0.0, 0.0),
            },
            color: Color(0, 0, 0),
            width: 3.,
            opacity: 1.0,
            shadow: false,
            shadow_opacity: SHADOW_OPACITY_DEFAULT,
            shadow_blur: SHADOW_BLUR_DEFAULT,
        };
        assert_eq!(t.grips().len(), 2, "top-left Move + bottom-right tail handle");
        assert!(matches!(t.grips()[0], (Grip::Move, _)));
        assert!(matches!(t.grips()[1], (Grip::End, _)));
    }

    #[test]
    fn a_numbered_marker_with_arrow_hits_moves_and_drags_its_grips() {
        let it = Item {
            id: 1,
            kind: Kind::Number {
                at: (100., 100.),
                n: 1,
                seq: StepSeq::Digits,
                custom_text: None,
                shape: StepShape::Circle,
                radius: 6.0,
                fill: FillStyle::Solid,
                text_color: None,
                border_color: None,
                border_width: 0.0,
                border_style: StrokeStyle::Solid,
                dash_scale: 1.0,
                arrow: Some((200., 100.)),
                label: String::new(),
                label_ext: (0.0, 0.0),
            },
            color: Color(255, 0, 0),
            width: 15.,
            opacity: 1.0,
            shadow: false,
            shadow_opacity: SHADOW_OPACITY_DEFAULT,
            shadow_blur: SHADOW_BLUR_DEFAULT,
        };
        // hit on disc and on shaft, miss far away
        assert!(it.hit((100., 100.), 4.0));
        assert!(it.hit((160., 101.), 4.0), "hit on arrow shaft");
        assert!(!it.hit((160., 130.), 4.0), "miss off shaft");
        // bounds include both disc and arrow tip
        let b = it.bounds();
        assert!(b.l <= 85.0 && b.r >= 200.0);
        // move translates both disc and tip
        let m = it.moved((10., -20.));
        assert!(matches!(m.kind, Kind::Number { at: (110., 80.), n: 1, arrow: Some((210., 80.)), .. }));
        // grips: Move outside top-left of badge, End at tip
        let g = it.grips();
        assert_eq!(g[0].0, Grip::Move);
        assert_eq!(g[1], (Grip::End, (200., 100.)));
        // dragging Start moves `at`, dragging End moves `tip` (with Shift constraining to 45 deg)
        let s = it.with_grip(Grip::Start, (100., 150.), false);
        assert!(matches!(s.kind, Kind::Number { at: (100., 150.), n: 1, arrow: Some((200., 100.)), .. }));
        let e = it.with_grip(Grip::End, (200., 108.), true);
        let Kind::Number { at, arrow: Some(tip), .. } = e.kind else { panic!() };
        assert_eq!(at, (100., 100.));
        assert!((tip.1 - 100.).abs() < 1e-3, "Shift snaps to horizontal: {tip:?}");
    }

    #[test]
    fn tail_triangle_computes_perpendicular_base_and_guards_zero_length() {
        assert!(tail_triangle((10., 10.), (10., 10.), 8.0).is_none());
        let tri = tail_triangle((0., 0.), (100., 0.), 10.0).unwrap();
        assert_eq!(tri[0], (100., 0.));
        assert!((tri[1].0).abs() < 1e-3 && (tri[1].1 - 10.0).abs() < 1e-3);
        assert!((tri[2].0).abs() < 1e-3 && (tri[2].1 + 10.0).abs() < 1e-3);
    }

    #[test]
    fn text_callout_supports_hit_move_and_tail_grip() {
        let mut d = doc();
        let id = d.begin_text_with_tail((100., 100.), Some((220., 160.)));
        d.type_text("Note");
        d.finish_edit();
        let it = d.item(id).unwrap().clone();
        assert!(it.hit((110., 108.), 2.0));
        assert!(it.hit((200., 150.), 2.0));
        let g = it.grips();
        assert_eq!(g.len(), 10, "8 resize handles + tail End + center Move");
        assert!(g.iter().any(|gp| *gp == (Grip::End, (220., 160.))));
        assert!(matches!(g.last(), Some((Grip::Move, _))));
        let moved = it.moved((10., -5.));
        let Kind::Text { at, tail: Some(tip), .. } = moved.kind else { panic!() };
        assert_eq!((at, tip), ((110., 95.), (230., 155.)));
        let dragged = it.with_grip(Grip::End, (250., 180.), false);
        let Kind::Text { tail: Some(tip2), .. } = dragged.kind else { panic!() };
        assert_eq!(tip2, (250., 180.));
    }

    #[test]
    fn adjust_wheel_discrete_sizes_smooth_radius_and_modifier_combos() {
        let mut d = doc();
        let plain = WheelMods { ctrl: false, shift: false };
        let ctrl = WheelMods { ctrl: true, shift: false };
        let shift = WheelMods { ctrl: false, shift: true };
        let cs = WheelMods { ctrl: true, shift: true };

        d.tool = Tool::Rect;
        let id = rect_item(&mut d, FRect { l: 120., t: 120., r: 220., b: 200. });
        d.selected = Some(id);
        // Plain wheel steps stroke by 1px per step (4.0 -> 5.0 -> 6.0)
        assert!(d.adjust_wheel(1.0, plain, None));
        assert_eq!(d.item(id).unwrap().width, 5.0);
        assert!(d.adjust_wheel(1.0, plain, None));
        assert_eq!(d.item(id).unwrap().width, 6.0);
        // Ctrl wheel adjusts Rect corner radius smoothly (±2px per step)
        assert!(d.adjust_wheel(3.0, ctrl, None));
        assert!(matches!(d.item(id).unwrap().kind, Kind::Rect { radius, .. } if (radius - 6.0).abs() < 1e-3));
        assert!(d.adjust_wheel(50.0, ctrl, None));
        assert!(matches!(d.item(id).unwrap().kind, Kind::Rect { radius, .. } if (radius - 48.0).abs() < 1e-3));
        // Shift wheel cycles primary color
        let old_col = d.item(id).unwrap().color;
        assert!(d.adjust_wheel(1.0, shift, None));
        assert_ne!(d.item(id).unwrap().color, old_col);
        // Ctrl+Shift wheel adjusts opacity
        let old_op = d.item(id).unwrap().opacity;
        assert!(d.adjust_wheel(-1.0, cs, None));
        assert!(d.item(id).unwrap().opacity < old_op);
        assert!(!d.adjust_wheel(f32::NAN, ctrl, None));

        // Selection-locked wheel modifies selected item even when hovering over another item.
        d.selected = None;
        assert!(d.adjust_wheel(-1.0, plain, Some((150., 120.))));
        assert_eq!(d.item(id).unwrap().width, 5.0);
        let l_it = d.new_item(Kind::Line { a: (150., 280.), b: (300., 280.), nodes: Vec::new(), curve: CurveMode::CatmullRom, head: ArrowEnds::None, head_shape: ArrowShape::Filled, arrow_scale: 1.0, style: StrokeStyle::Solid, dash_scale: 1.0 });
        let lid_w = l_it.width;
        let lid = d.add(l_it);
        d.selected = Some(id);
        assert!(d.adjust_wheel(2.0, plain, Some((220., 280.))));
        assert_eq!(d.selected, Some(id), "selection-locked wheel keeps editing selected item");
        assert_eq!(d.item(id).unwrap().width, 7.0);
        assert_eq!(d.item(lid).unwrap().width, lid_w, "hovered line stays untouched while another item is selected");
    }

    #[test]
    fn duplicate_and_nudge_selected_work_and_undo_cleanly() {
        let mut d = doc();
        let id = rect_item(&mut d, FRect { l: 120., t: 120., r: 220., b: 200. });
        d.selected = Some(id);
        assert!(d.duplicate_selected());
        assert_eq!(d.items.len(), 2);
        let dup_id = d.selected.unwrap();
        assert_ne!(dup_id, id);
        assert!(matches!(d.item(dup_id).unwrap().kind, Kind::Rect { r, .. } if r == FRect { l: 132., t: 132., r: 232., b: 212. }));
        assert!(d.nudge_selected(10, -5));
        assert!(matches!(d.item(dup_id).unwrap().kind, Kind::Rect { r, .. } if r == FRect { l: 142., t: 127., r: 242., b: 207. }));
        assert!(d.undo());
        assert!(matches!(d.item(dup_id).unwrap().kind, Kind::Rect { r, .. } if r == FRect { l: 132., t: 132., r: 232., b: 212. }));
        assert!(d.undo());
        assert_eq!(d.items.len(), 1);
    }

    #[test]
    fn contrast_picks_the_readable_digit_colour() {
        assert_eq!(Color(255, 255, 255).contrast(), Color(0, 0, 0));
        assert_eq!(Color(0, 0, 0).contrast(), Color(255, 255, 255));
        assert_eq!(Color(0xE5, 0x48, 0x4D).contrast(), Color(255, 255, 255));
        assert_eq!(Color(0xFF, 0xC5, 0x3D).contrast(), Color(0, 0, 0));
    }

    #[test]
    fn step_number_label_editing_keeps_marker_on_clear_ignores_newlines_and_undoes() {
        let mut d = doc();
        d.tool = Tool::Number;
        let it = d.new_item(Kind::Number {
            at: (200., 200.),
            n: 1,
            seq: StepSeq::Digits,
            custom_text: None,
            shape: StepShape::Circle,
            radius: 6.0,
            fill: FillStyle::Solid,
            text_color: None,
            border_color: None,
            border_width: 0.0,
            border_style: StrokeStyle::Solid,
            dash_scale: 1.0,
            arrow: None,
            label: String::new(),
            label_ext: (0.0, 0.0),
        });
        let id = d.add(it);
        assert!(step_label_pill((200., 200.), 15.0, "", (0.0, 0.0), false).is_none());
        assert!(step_label_pill((200., 200.), 15.0, "", (0.0, 0.0), true).is_some());

        // edit custom badge text: single-line, backspace works, one undo step, independent from auto-numbering
        d.edit_text(id);
        assert_eq!(d.editing, Some(id));
        assert!(d.set_editing_text("Click\nHere!"));
        assert!(d.backspace());
        d.finish_edit();
        assert!(d.editing.is_none());
        let Kind::Number { custom_text, .. } = &d.item(id).unwrap().kind else { panic!() };
        assert_eq!(custom_text.as_deref(), Some("ClickHere"));
        assert_eq!(d.next_number(), 1, "customized badge does not consume auto-numbering sequence");

        // moved preserves custom_text
        let it = d.item(id).unwrap();
        let moved = it.moved((10.0, -5.0));
        let Kind::Number { at, custom_text: mc, .. } = &moved.kind else { panic!() };
        assert_eq!(*at, (210., 195.));
        assert_eq!(mc.as_deref(), Some("ClickHere"));

        // undo/redo restores previous custom_text
        assert!(d.undo());
        let Kind::Number { custom_text, .. } = &d.item(id).unwrap().kind else { panic!() };
        assert!(custom_text.is_none());
        assert!(d.redo());
        let Kind::Number { custom_text, .. } = &d.item(id).unwrap().kind else { panic!() };
        assert_eq!(custom_text.as_deref(), Some("ClickHere"));

        // no-op edit pops its undo snapshot
        let depth = d.undo.len();
        d.edit_text(id);
        d.finish_edit();
        assert_eq!(d.undo.len(), depth);

        // clearing custom_text never deletes the numbered marker
        d.edit_text(id);
        d.set_editing_text("");
        d.finish_edit();
        let Kind::Number { custom_text, .. } = &d.item(id).expect("marker kept").kind else { panic!() };
        assert!(custom_text.is_none());
    }

    #[test]
    fn step_connectors_sort_by_number_trim_to_edges_and_skip_overlapping() {
        let mk = |id, at, n, width, color| Item {
            id,
            kind: Kind::Number {
                at,
                n,
                seq: StepSeq::Digits,
                custom_text: None,
                shape: StepShape::Circle,
                radius: 6.0,
                fill: FillStyle::Solid,
                text_color: None,
                border_color: None,
                border_width: 0.0,
                border_style: StrokeStyle::Solid,
                dash_scale: 1.0,
                arrow: None,
                label: String::new(),
                label_ext: (0.0, 0.0),
            },
            color,
            width,
            opacity: 1.0,
            shadow: false,
            shadow_opacity: SHADOW_OPACITY_DEFAULT,
            shadow_blur: SHADOW_BLUR_DEFAULT,
        };
        // fewer than 2 steps -> empty
        assert!(step_connectors(&[]).is_empty());
        assert!(step_connectors(&[mk(1, (10.0, 10.0), 1, 15.0, Color(255, 0, 0))]).is_empty());

        // out-of-order steps 3, 1, 2 -> sorted 1 -> 2 -> 3
        let items = vec![
            mk(1, (300.0, 100.0), 3, 15.0, Color(0, 0, 255)),
            mk(2, (100.0, 100.0), 1, 15.0, Color(255, 0, 0)),
            mk(3, (200.0, 100.0), 2, 15.0, Color(0, 255, 0)),
        ];
        let conns = step_connectors(&items);
        assert_eq!(conns.len(), 2);
        // 1 -> 2: trimmed by radius + 2 = 17 on each side
        assert!((conns[0].0.0 - 117.0).abs() < 1e-3 && (conns[0].0.1 - 100.0).abs() < 1e-3);
        assert!((conns[0].1.0 - 183.0).abs() < 1e-3 && (conns[0].1.1 - 100.0).abs() < 1e-3);
        assert_eq!(conns[0].2, Color(255, 0, 0));
        assert!((conns[0].3 - (15.0 * 0.18)).abs() < 1e-3);
        // 2 -> 3
        assert!((conns[1].0.0 - 217.0).abs() < 1e-3);
        assert!((conns[1].1.0 - 283.0).abs() < 1e-3);
        assert_eq!(conns[1].2, Color(0, 255, 0));

        // overlapping / too close circles (dist = 30 <= 15 + 15 + 6 = 36) -> skipped
        let close = vec![
            mk(1, (100.0, 100.0), 1, 15.0, Color(255, 0, 0)),
            mk(2, (130.0, 100.0), 2, 15.0, Color(255, 0, 0)),
        ];
        assert!(step_connectors(&close).is_empty());
    }

    #[test]
    fn a_step_connector_stops_at_a_labeled_markers_pill() {
        let labeled = Kind::Number {
            at: (100.0, 100.0),
            n: 1,
            seq: StepSeq::Digits,
            custom_text: None,
            shape: StepShape::Circle,
            radius: 6.0,
            fill: FillStyle::Solid,
            text_color: None,
            border_color: None,
            border_width: 0.0,
            border_style: StrokeStyle::Solid,
            dash_scale: 1.0,
            arrow: None,
            label: "Open".into(),
            label_ext: (40.0, 16.0),
        };
        let plain = Kind::Number {
            at: (300.0, 100.0),
            n: 2,
            seq: StepSeq::Digits,
            custom_text: None,
            shape: StepShape::Circle,
            radius: 6.0,
            fill: FillStyle::Solid,
            text_color: None,
            border_color: None,
            border_width: 0.0,
            border_style: StrokeStyle::Solid,
            dash_scale: 1.0,
            arrow: None,
            label: String::new(),
            label_ext: (0.0, 0.0),
        };
        let mk = |id, kind| Item { id, kind, color: Color(255, 0, 0), width: 15.0, opacity: 1.0, shadow: false, shadow_opacity: SHADOW_OPACITY_DEFAULT, shadow_blur: SHADOW_BLUR_DEFAULT };
        let pill = step_label_pill((100.0, 100.0), 15.0, "Open", (40.0, 16.0), false).unwrap();
        let conns = step_connectors(&[mk(1, labeled), mk(2, plain)]);
        assert_eq!(conns.len(), 1);
        assert!((conns[0].0.0 - (pill.r + 2.0)).abs() < 1e-3, "starts past the pill: {:?}", conns[0].0);
        assert!((conns[0].1.0 - 283.0).abs() < 1e-3);
    }

    #[test]
    fn dashed_segments_splits_segment_into_dashes() {
        assert!(dashed_segments((0.0, 0.0), (0.0, 0.0), 6.0, 4.0).is_empty());
        let segs = dashed_segments((0.0, 10.0), (25.0, 10.0), 6.0, 4.0);
        // [0..6], [10..16], [20..25]
        assert_eq!(segs.len(), 3);
        assert!((segs[0].0.0 - 0.0).abs() < 1e-3 && (segs[0].1.0 - 6.0).abs() < 1e-3);
        assert!((segs[1].0.0 - 10.0).abs() < 1e-3 && (segs[1].1.0 - 16.0).abs() < 1e-3);
        assert!((segs[2].0.0 - 20.0).abs() < 1e-3 && (segs[2].1.0 - 25.0).abs() < 1e-3);
    }

    #[test]
    fn stroke_styles_arrow_heads_and_fonts_update_selected_items_and_polylines() {
        let mut d = doc();
        let a_it = d.new_item(Kind::Arrow {
            a: (150., 150.),
            b: (300., 150.),
            head: ArrowEnds::End,
            head_shape: ArrowShape::Filled,
            arrow_scale: 1.0,
            style: StrokeStyle::Solid,
            dash_scale: 1.0,
            text: String::new(),
            text_size: 16.0,
            text_color: None,
            font: FontFamily::Sans,
            align: ArrowTextAlign::Horizontal,
        });
        let aid = d.add(a_it);
        d.selected = Some(aid);
        d.set_arrow_head(ArrowEnds::Both);
        d.set_stroke_style(StrokeStyle::DashDot);
        assert!(matches!(d.item(aid).unwrap().kind, Kind::Arrow { head: ArrowEnds::Both, style: StrokeStyle::DashDot, .. }));

        let tid = d.begin_text_with_tail((180., 180.), None);
        d.type_text("Font");
        d.finish_edit();
        d.set_font(FontFamily::Mono);
        assert!(matches!(d.item(tid).unwrap().kind, Kind::Text { font: FontFamily::Mono, .. }));

        let segs = patterned_polyline(&[(0.0, 0.0), (100.0, 0.0)], false, StrokeStyle::Dash, 4.0);
        assert!(segs.len() >= 3, "expected multiple dashed segments, got {}", segs.len());
        let rpts = rounded_rect_points(FRect { l: 0., t: 0., r: 100., b: 60. }, 12.0);
        assert!(rpts.len() >= 16);
    }

    #[test]
    fn format_step_and_delete_item_renumbers_cleanly_with_single_undo() {
        assert_eq!(format_step(1, StepSeq::Digits), "1");
        assert_eq!(format_step(1, StepSeq::Letters), "A");
        assert_eq!(format_step(26, StepSeq::Letters), "Z");
        assert_eq!(format_step(27, StepSeq::Letters), "AA");

        let mut d = doc();
        d.tool = Tool::Number;
        let mut ids = Vec::new();
        for i in 1..=5u32 {
            let it = d.new_item(Kind::Number {
                at: (120. + i as f32 * 40., 200.),
                n: i,
                seq: StepSeq::Digits,
                custom_text: None,
                shape: StepShape::Circle,
                radius: 6.0,
                fill: FillStyle::Solid,
                text_color: None,
                border_color: None,
                border_width: 0.0,
                border_style: StrokeStyle::Solid,
                dash_scale: 1.0,
                arrow: None,
                label: String::new(),
                label_ext: (0.0, 0.0),
            });
            ids.push(d.add(it));
        }
        assert!(d.delete_item(ids[2])); // delete #3
        let ns: Vec<u32> = d.items.iter().filter_map(|i| if let Kind::Number { n, .. } = i.kind { Some(n) } else { None }).collect();
        assert_eq!(ns, vec![1, 2, 3, 4]);
        assert!(d.undo());
        let ns_restored: Vec<u32> = d.items.iter().filter_map(|i| if let Kind::Number { n, .. } = i.kind { Some(n) } else { None }).collect();
        assert_eq!(ns_restored, vec![1, 2, 3, 4, 5]);
    }

    #[test]
    fn arrow_text_layout_splits_both_headed_and_wraps_single_headed_to_two_thirds() {
        let lay_both = arrow_text_layout((0.0, 100.0), (300.0, 100.0), ArrowEnds::Both, 4.0, "120 mm", 16.0, FontFamily::Sans, ArrowTextAlign::Horizontal).unwrap();
        assert_eq!(lay_both.shaft_segments.len(), 2, "double arrow splits shaft around midpoint text");
        assert!(lay_both.shaft_segments[0].1.0 < 150.0 && lay_both.shaft_segments[1].0.0 > 150.0);

        let lay_one = arrow_text_layout((0.0, 100.0), (180.0, 100.0), ArrowEnds::End, 4.0, "this is a long label that wraps neatly", 16.0, FontFamily::Sans, ArrowTextAlign::Horizontal).unwrap();
        assert_eq!(lay_one.shaft_segments.len(), 1);
        assert!(lay_one.lines.len() >= 2, "expected wrapping to <= 2/3 length: {:?}", lay_one.lines);

        // AlongArrow normalizes upside-down angles into (-PI/2, PI/2]
        let lay_rev = arrow_text_layout((200.0, 100.0), (0.0, 200.0), ArrowEnds::Both, 4.0, "Diag", 16.0, FontFamily::Sans, ArrowTextAlign::AlongArrow).unwrap();
        assert!(lay_rev.angle_rad > -std::f32::consts::FRAC_PI_2 && lay_rev.angle_rad <= std::f32::consts::FRAC_PI_2);
    }

    #[test]
    fn curved_line_nodes_and_right_click_color_cycle_work_cleanly() {
        assert_eq!(sample_curve((0., 0.), &[], (100., 0.)).len(), 2);
        assert_eq!(sample_curve((0., 0.), &[(50., 40.)], (100., 0.)).len(), 33);
        assert!(sample_curve((0., 0.), &[(30., 40.), (70., -40.)], (100., 0.)).len() >= 33);

        let mut d = doc();
        let l_it = d.new_item(Kind::Line { a: (120., 200.), b: (320., 200.), nodes: Vec::new(), curve: CurveMode::CatmullRom, head: ArrowEnds::None, head_shape: ArrowShape::Filled, arrow_scale: 1.0, style: StrokeStyle::Solid, dash_scale: 1.0 });
        let lid = d.add(l_it);
        assert!(d.insert_line_node(lid, (220., 160.)));
        assert_eq!(d.item(lid).unwrap().grips().len(), 4, "Start + Node + End + center Move");
        let orig_col = d.item(lid).unwrap().color;
        assert!(d.cycle_item_color(lid));
        assert_ne!(d.item(lid).unwrap().color, orig_col);
        assert!(d.undo());
        assert_eq!(d.item(lid).unwrap().color, orig_col);
        assert!(d.undo());
        assert_eq!(d.item(lid).unwrap().grips().len(), 3, "Start + End + center Move");
    }

    #[test]
    fn post_creation_tail_toggle_and_stacking_hit_filter_work() {
        let mut d = doc();
        d.tool = Tool::Censor;
        let c_it = d.new_item(Kind::Censor { r: FRect { l: 150., t: 150., r: 300., b: 300. }, mode: CensorMode::Blur, radius: 0.0 });
        let cid = d.add(c_it);
        assert_eq!(d.top_hit_for_tool((200., 200.), Tool::Number), None, "drawing Number over Blur stacks");
        assert_eq!(d.top_hit_for_tool((200., 200.), Tool::Select), Some(cid), "Select still picks Blur");
        assert_eq!(d.top_hit_for_tool((200., 200.), Tool::Censor), Some(cid), "Censor still picks Blur");

        let tid = d.begin_text((200., 200.));
        d.type_text("Note");
        d.finish_edit();
        assert!(d.toggle_selected_tail());
        assert!(matches!(d.item(tid).unwrap().kind, Kind::Text { boxed: true, tail: Some(_), .. }));
        assert!(d.toggle_selected_tail());
        assert!(matches!(d.item(tid).unwrap().kind, Kind::Text { tail: None, .. }));
    }

    #[test]
    fn merged_shapes_round_polygon_dash_scale_mask_and_format_painter_work() {
        // ShapeKind geometry (Rect, Ellipse, Polygon 3..=10, Star 3..=10)
        for sk in ShapeKind::ALL {
            let pts = shape_points(FRect { l: 100., t: 100., r: 220., b: 180. }, sk, 10.0);
            assert!(pts.len() >= 3, "shape {sk:?} should generate vertices");
        }
        assert_eq!(polygon_points(FRect { l: 0., t: 0., r: 100., b: 100. }, 6, 0.0).len(), 6);
        assert_eq!(polygon_points(FRect { l: 0., t: 0., r: 100., b: 100. }, 12, 0.0).len(), 10);
        assert_eq!(polygon_points(FRect { l: 0., t: 0., r: 100., b: 100. }, 1, 0.0).len(), 3);
        assert_eq!(star_points(FRect { l: 0., t: 0., r: 100., b: 100. }, 5, 0.0).len(), 10);
        assert_eq!(star_points(FRect { l: 0., t: 0., r: 100., b: 100. }, 10, 0.0).len(), 20);
        assert!(ShapeKind::Polygon.has_corners() && ShapeKind::Star.has_corners() && !ShapeKind::Ellipse.has_corners());
        assert!(ShapeKind::Polygon.has_sides() && ShapeKind::Star.has_sides() && !ShapeKind::Rect.has_sides());
        // Snapseed organic bubble contours & curved tail
        for f in [TextFrame::BubbleRound, TextFrame::BubbleCloud, TextFrame::BubbleSoft] {
            assert!(text_bubble_points(FRect { l: 0., t: 0., r: 120., b: 60. }, f, 8.0).len() >= 40);
        }
        assert!(curved_tail_points((50., 50.), (120., 110.), 10.0).len() >= 15);
        // RDP + Catmull-Rom smoothing shrinks jagged stroke jitter cleanly
        let jagged: Vec<PtF> = (0..20).map(|i| (i as f32 * 5.0, if i % 2 == 0 { 0.0 } else { 2.0 })).collect();
        let smoothed = smooth_polyline(&jagged, 3);
        assert!(smoothed.len() >= 2 && smoothed[0] == jagged[0] && smoothed.last() == jagged.last());
        let tri_sharp = round_polygon(&[(0., 0.), (100., 0.), (50., 80.)], 0.0);
        let tri_round = round_polygon(&[(0., 0.), (100., 0.), (50., 80.)], 12.0);
        assert_eq!(tri_sharp.len(), 3);
        assert!(tri_round.len() > 10);

        // Dash scale
        let p1 = dash_pattern_scaled(StrokeStyle::Dash, 4.0, 1.0).unwrap();
        let p2 = dash_pattern_scaled(StrokeStyle::Dash, 4.0, 2.0).unwrap();
        assert!((p2[0] - p1[0] * 2.0).abs() < 1e-3);
        assert_eq!(dash_pattern_scaled(StrokeStyle::Dash, 4.0, f32::NAN).unwrap(), p1);

        // Crisp 1:1 round dot length
        let pd = dash_pattern_scaled(StrokeStyle::Dot, 6.0, 1.0).unwrap();
        assert!(pd[0] <= 0.1, "Dot on-length should be near-zero for 1:1 round caps, got {}", pd[0]);

        // Rich TextSpan offset preservation across wrapping & multiple spaces
        let raw = "hello   world  rust";
        let sp = vec![TextSpan { start: 15, end: 19, style: TextStyleFlags { bold: true, ..Default::default() } }];
        let (wrapped, remapped) = wrap_text_preserving_spans(raw, &sp, 500.0, 16.0, FontFamily::Sans);
        let (bs, be) = char_range_to_bytes(&wrapped, remapped[0].start, remapped[0].end);
        assert_eq!(&wrapped[bs..be], "rust");

        // Shadow & opacity adjustments push undo steps
        let bounds = Rect::new(0, 0, 400, 400);
        let mut udoc = Doc::new(bounds, bounds, 1.0, Color(255, 0, 0));
        udoc.tool = Tool::Rect;
        let id = 1;
        udoc.items.push(Item {
            id,
            color: Color(255, 0, 0),
            width: 4.0,
            opacity: 1.0,
            shadow: true,
            shadow_blur: 8.0,
            shadow_opacity: 0.4,
            kind: Kind::Rect { r: FRect { l: 10., t: 10., r: 90., b: 60. }, shape: ShapeKind::Rect, sides: 6, style: StrokeStyle::Solid, dash_scale: 1.0, radius: 0.0, fill: None },
        });
        udoc.selected = Some(id);
        let base_blur = udoc.item(id).unwrap().shadow_blur;
        let base_op = udoc.item(id).unwrap().opacity;
        udoc.step_shadow_blur(2.0);
        assert!(udoc.undo());
        assert!((udoc.item(id).unwrap().shadow_blur - base_blur).abs() < 1e-3);
        udoc.adjust_opacity(-0.2);
        assert!(udoc.undo());
        assert!((udoc.item(id).unwrap().opacity - base_op).abs() < 1e-3);

        // mask_for_item honors box_width/box_height for Blur Text callouts
        let t_item = Item {
            id: 99,
            color: Color(255, 0, 0),
            width: 16.0,
            opacity: 1.0,
            shadow: false,
            shadow_blur: 0.0,
            shadow_opacity: 0.0,
            kind: Kind::Text {
                at: (50.0, 50.0),
                text: "hi".into(),
                ext: (20.0, 20.0),
                box_width: Some(180.0),
                box_height: Some(90.0),
                style: TextStyleFlags::default(),
                spans: vec![],
                align: TextAlign::Left,
                tail: None,
                boxed: true,
                frame: TextFrame::Box,
                radius: 4.0,
                fill: FillStyle::Blur,
                text_color: None,
                border_color: None,
                border_width: 2.0,
                border_style: StrokeStyle::Solid,
                dash_scale: 1.0,
                font: FontFamily::Sans,
            },
        };
        let (_, mb) = mask_for_item(&t_item, false).unwrap();
        assert!(mb.width() >= 180.0 && mb.height() >= 90.0, "mask_for_item must honor box_width/box_height, got {}x{}", mb.width(), mb.height());

        // Exact MaskShape honors rounded corners and callout tails
        let rr = FRect { l: 100., t: 100., r: 200., b: 160. };
        let tri = tail_triangle((150., 130.), (230., 190.), 10.0);
        let m = MaskShape::RoundedRect { r: rr, radius: 20.0, tail: tri };
        assert!(point_in_mask((150., 130.), &m), "center inside");
        assert!(!point_in_mask((101., 101.), &m), "rounded corner clipped out");
        assert!(point_in_mask((205., 171.), &m), "tail interior included");

        // CursorStyle expanded with ShareX cursors
        assert!(CursorStyle::ALL.len() >= 11);
        for cs in CursorStyle::ALL {
            let (polys, segs) = cursor_polygons((100., 100.), default_cursor_size(1.0), cs);
            assert!(!polys.is_empty() || !segs.is_empty(), "cursor {cs:?} has geometry");
        }

        // SetText updates active edit cleanly
        let mut d = doc();
        let tid = d.begin_text((150., 150.));
        assert!(d.set_editing_text("Xin chào Việt Nam"));
        d.finish_edit();
        assert!(matches!(&d.item(tid).unwrap().kind, Kind::Text { text, .. } if text == "Xin chào Việt Nam"));

        // FormatPainter copies & applies style in 1 undo step
        d.tool = Tool::Rect;
        let r1 = rect_item(&mut d, FRect { l: 120., t: 120., r: 220., b: 180. });
        let r2 = rect_item(&mut d, FRect { l: 250., t: 120., r: 350., b: 180. });
        d.selected = Some(r1);
        d.set_color(Color(0, 200, 100));
        d.set_shape_kind(ShapeKind::Star);
        d.set_dash_scale(2.0);
        d.set_stroke_style(StrokeStyle::Dash);
        assert!(d.copy_format_from(r1));
        assert!(d.apply_format_to(r2));
        let it2 = d.item(r2).unwrap();
        assert_eq!(it2.color, Color(0, 200, 100));
        assert!(matches!(it2.kind, Kind::Rect { shape: ShapeKind::Star, style: StrokeStyle::Dash, dash_scale, .. } if (dash_scale - 2.0).abs() < 1e-3));
        assert!(d.undo());
        assert_eq!(d.item(r2).unwrap().color, Color(255, 0, 0));
    }

    #[test]
    fn rect_grips_track_outer_stroke_bounds_and_include_center_move() {
        let mut d = doc();
        d.tool = Tool::Rect;
        let id = rect_item(&mut d, FRect { l: 150., t: 150., r: 250., b: 230. });
        let it = d.item(id).unwrap().clone();
        let b = it.bounds();
        let g = it.grips();
        assert_eq!(g.len(), 9, "8 outer edge handles + 1 center Move handle");
        assert_eq!(g[0], (Grip::Edge(Handle::NW), (b.l, b.t)));
        assert_eq!(g[4], (Grip::Edge(Handle::SE), (b.r, b.b)));
        assert_eq!(g[8], (Grip::Move, ((b.l + b.r) * 0.5, (b.t + b.b) * 0.5)));

        // Dragging SE grip keeps outer stroke corner at target point.
        let resized = it.with_grip(Grip::Edge(Handle::SE), (300., 280.), false);
        let rb = resized.bounds();
        assert!((rb.r - 300.).abs() < 1e-3 && (rb.b - 280.).abs() < 1e-3);

        // Increasing stroke width via wheel keeps grips aligned to new outer bounds.
        d.selected = Some(id);
        assert!(d.adjust_wheel(4.0, WheelMods { ctrl: false, shift: false }, None));
        let grown = d.item(id).unwrap();
        let gb = grown.bounds();
        assert_eq!(grown.grips()[0], (Grip::Edge(Handle::NW), (gb.l, gb.t)));
        assert_eq!(grown.grips()[4], (Grip::Edge(Handle::SE), (gb.r, gb.b)));
    }

    #[test]
    fn batch10_number_alpha_lower_custom_text_and_handles() {
        assert_eq!(format_step(1, StepSeq::AlphaLower), "a");
        assert_eq!(format_step(26, StepSeq::AlphaLower), "z");
        assert_eq!(format_step(27, StepSeq::AlphaLower), "aa");
        assert_eq!(StepSeq::Digits.toggle(), StepSeq::Letters);
        assert_eq!(StepSeq::Letters.toggle(), StepSeq::AlphaLower);
        assert_eq!(StepSeq::AlphaLower.toggle(), StepSeq::Digits);

        assert_eq!(step_display_text(3, StepSeq::Digits, &None), "3");
        assert_eq!(step_display_text(3, StepSeq::Digits, &Some("OK".into())), "OK");

        let mut d = doc();
        d.tool = Tool::Number;
        let b1 = d.new_item(Kind::Number {
            at: (200., 200.),
            n: 1,
            seq: StepSeq::Digits,
            custom_text: None,
            shape: StepShape::Circle,
            radius: 6.0,
            fill: FillStyle::Solid,
            text_color: None,
            border_color: None,
            border_width: 0.0,
            border_style: StrokeStyle::Solid,
            dash_scale: 1.0,
            arrow: None,
            label: String::new(),
            label_ext: (0.0, 0.0),
        });
        let id = d.add(b1);
        let it = d.item(id).unwrap().clone();
        let g = it.grips();
        assert_eq!(g.len(), 2, "top-left Move and bottom-right tail handle only");
        assert_eq!(g[0].0, Grip::Move);
        assert!(g[0].1.0 < 200. && g[0].1.1 < 200., "Move sits outside top-left of badge");
        assert_eq!(g[1].0, Grip::End);
        assert!(g[1].1.0 > 200. && g[1].1.1 > 200., "End sits at bottom-right of badge");

        // Dragging Grip::End on a tailless Number badge pulls out its triangular tail.
        let tailed = it.with_grip(Grip::End, (280., 280.), false);
        assert!(matches!(tailed.kind, Kind::Number { arrow: Some((280., 280.)), .. }));
    }

    #[test]
    fn batch10_arrow_scale_hover_zone_text_wrap_and_captured_cursor() {
        let s1 = arrow_shape_scaled((0., 0.), (200., 0.), 4.0, 1.0);
        let s2 = arrow_shape_scaled((0., 0.), (200., 0.), 4.0, 2.0);
        assert!((s2.tip.0 - s2.left.0) > (s1.tip.0 - s1.left.0) * 1.8, "arrow_scale grows head independently");

        let mut d = doc();
        d.tool = Tool::Line;
        d.line_head = ArrowEnds::End;
        let ln = d.new_item(Kind::Line { a: (150., 150.), b: (350., 150.), nodes: Vec::new(), curve: CurveMode::CatmullRom, head: ArrowEnds::End, head_shape: ArrowShape::Filled, arrow_scale: 1.0, style: StrokeStyle::Solid, dash_scale: 1.0 });
        let lid = d.add(ln);
        assert_eq!(d.hover_zone(lid, (348., 150.)), HoverZone::ArrowHead);
        assert_eq!(d.hover_zone(lid, (220., 150.)), HoverZone::Shaft);

        // Plain wheel over ArrowHead scales head without altering stroke width.
        let orig_w = d.item(lid).unwrap().width;
        d.selected = Some(lid);
        assert!(d.adjust_wheel(2.0, WheelMods { ctrl: false, shift: false }, Some((348., 150.))));
        let after = d.item(lid).unwrap();
        assert_eq!(after.width, orig_w, "stroke width unchanged when scrolling ArrowHead");
        assert!(matches!(after.kind, Kind::Line { arrow_scale, .. } if arrow_scale > 1.1));

        // Text box resize wraps lines and updates box_width.
        d.tool = Tool::Text;
        d.text_frame = TextFrame::Box;
        let tid = d.begin_text((120., 120.));
        d.set_editing_text("One two three four five six seven eight");
        d.finish_edit();
        let t_it = d.item(tid).unwrap().clone();
        let resized = t_it.with_grip(Grip::Edge(Handle::E), (240., 130.), false);
        let Kind::Text { box_width: Some(bw), ext, .. } = resized.kind else { panic!("expected wrapped box_width") };
        assert!(bw >= 48.0 && ext.1 > 30.0, "wrapped text grows vertically: bw={bw} h={}", ext.1);

        // Captured cursor auto-places once inside selection.
        d.captured_cursor = Some((250., 250.));
        assert!(d.auto_place_captured_cursor());
        assert!(!d.auto_place_captured_cursor(), "second call is a no-op");
        assert!(d.items.iter().any(|i| matches!(i.kind, Kind::Cursor { at: (250., 250.), .. })));
    }

    #[test]
    fn batch11_smooth_polyline_no_overshoot_censor_blur_and_hover_zone_ctrl_wheel() {
        // Chaikin smoothing preserves endpoints and stays strictly inside input bounding box (zero Catmull-Rom overshoot).
        let sharp = vec![(0., 0.), (40., 0.), (40., 80.), (120., 80.), (120., 10.)];
        let sm = smooth_polyline(&sharp, 4);
        assert_eq!(sm.first().copied(), Some((0., 0.)));
        assert_eq!(sm.last().copied(), Some((120., 10.)));
        assert!(sm.iter().all(|p| p.0 >= -0.01 && p.0 <= 120.01 && p.1 >= -0.01 && p.1 <= 80.01), "no overshoot: {sm:?}");

        // Censor defaults to Blur with 0 radius; Ctrl+Wheel adjusts radius.
        let mut d = doc();
        assert_eq!(d.censor, CensorMode::Blur);
        d.tool = Tool::Censor;
        let c_it = d.new_item(Kind::Censor { r: FRect { l: 150., t: 150., r: 250., b: 250. }, mode: d.censor, radius: d.censor_radius });
        let cid = d.add(c_it);
        d.selected = Some(cid);
        assert!(d.adjust_wheel(3.0, WheelMods { ctrl: true, shift: false }, Some((200., 200.))));
        assert!(matches!(d.item(cid).unwrap().kind, Kind::Censor { radius, .. } if radius > 4.0));

        // Arrow defaults to ColorTarget::Primary so line & text colors remain independent.
        d.set_tool(Tool::Arrow);
        assert_eq!(d.color_target, ColorTarget::Primary);
        let a_it = d.new_item(Kind::Arrow {
            a: (150., 200.),
            b: (350., 200.),
            head: ArrowEnds::End,
            head_shape: ArrowShape::Filled,
            arrow_scale: 1.0,
            style: StrokeStyle::Solid,
            dash_scale: 1.0,
            text: "Note".into(),
            text_size: 16.0,
            text_color: None,
            font: FontFamily::Sans,
            align: ArrowTextAlign::Horizontal,
        });
        let aid = d.add(a_it);
        d.selected = Some(aid);
        assert!(d.adjust_wheel(1.0, WheelMods { ctrl: true, shift: false }, Some((348., 200.))));
        assert!(matches!(d.item(aid).unwrap().kind, Kind::Arrow { head: ArrowEnds::Start, .. }));
        assert!(d.adjust_wheel(1.0, WheelMods { ctrl: true, shift: false }, Some((250., 200.))));
        assert!(matches!(d.item(aid).unwrap().kind, Kind::Arrow { text_color: None, .. }));
    }

    #[test]
    fn batch12_curves_spans_zorder_snap_format_group_contour_and_empty_text_box() {
        // 1. CurveMode sampling keeps exact endpoints and finite coords.
        for mode in CurveMode::ALL {
            let pts = sample_curve_mode((0., 0.), &[(40., 80.), (120., -20.)], (200., 50.), mode);
            assert!(pts.len() >= 10 && pts.iter().all(|p| p.0.is_finite() && p.1.is_finite()));
            assert_eq!(pts.first().copied(), Some((0., 0.)));
            assert_eq!(pts.last().copied(), Some((200., 50.)));
        }

        // 2. Partial TextSpan formatting toggles only selected range.
        let mut d = doc();
        d.tool = Tool::Text;
        d.text_frame = TextFrame::Box;
        let tid = d.begin_text((140., 140.));
        d.set_editing_text("Hello World");
        d.toggle_text_style_range(Some((6, 11)), |s| s.italic = !s.italic);
        let Kind::Text { spans, style, .. } = &d.item(tid).unwrap().kind else { panic!() };
        assert!(!style.italic);
        let eff = effective_text_spans("Hello World", *style, spans);
        assert!(eff.iter().any(|sp| sp.start == 6 && sp.end == 11 && sp.style.italic));

        // 3. Keeping empty boxed Text while dropping empty unboxed Text.
        let empty_box = d.begin_text_with_box((200., 200.), Some(120.0), Some(60.0), None);
        d.finish_edit();
        assert!(d.item(empty_box).is_some(), "empty boxed Text must remain on canvas");
        d.text_frame = TextFrame::Plain;
        d.text_boxed = false;
        let empty_plain = d.begin_text((260., 260.));
        d.finish_edit();
        assert!(d.item(empty_plain).is_none(), "empty plain Text is dropped");

        // 4. Foreground-first Z-order: Number under later Censor is still picked first.
        d.tool = Tool::Number;
        let num_it = d.new_item(Kind::Number {
            at: (180., 180.),
            n: 1,
            seq: StepSeq::Digits,
            custom_text: None,
            shape: StepShape::Circle,
            radius: 6.0,
            fill: FillStyle::Solid,
            text_color: None,
            border_color: None,
            border_width: 0.0,
            border_style: StrokeStyle::Solid,
            dash_scale: 1.0,
            arrow: None,
            label: String::new(),
            label_ext: (0.0, 0.0),
        });
        let nid = d.add(num_it);
        d.tool = Tool::Censor;
        let cen_it = d.new_item(Kind::Censor { r: FRect { l: 100., t: 100., r: 300., b: 300. }, mode: CensorMode::Blur, radius: 0.0 });
        let _cid = d.add(cen_it);
        assert_eq!(d.top_hit((180., 180.)), Some(nid), "foreground Number wins over Censor");

        // 5. Endpoint snapping within 10 * unit px (ignores self).
        d.tool = Tool::Line;
        let ln_it = d.new_item(Kind::Line { a: (100., 100.), b: (250., 100.), nodes: Vec::new(), curve: CurveMode::CatmullRom, head: ArrowEnds::None, head_shape: ArrowShape::Filled, arrow_scale: 1.0, style: StrokeStyle::Solid, dash_scale: 1.0 });
        let lid = d.add(ln_it);
        assert_eq!(d.snap_line_endpoint((256., 104.), None), Some((250., 100.)));
        assert_eq!(d.snap_line_endpoint((256., 104.), Some(lid)), None);
        assert_eq!(d.snap_line_endpoint((280., 100.), None), None);

        // 6. Format Painter group apply updates matching StepShape only, preserves other shape & uses absolute width.
        d.tool = Tool::Number;
        let mk_num = |d: &mut Doc, at: PtF, shape: StepShape, col: Color, w: f32| {
            let mut it = d.new_item(Kind::Number {
                at, n: 2, seq: StepSeq::Digits, custom_text: None, shape, radius: 6.0, fill: FillStyle::Solid,
                text_color: None, border_color: None, border_width: 0.0, border_style: StrokeStyle::Solid, dash_scale: 1.0, arrow: None, label: String::new(), label_ext: (0.0, 0.0),
            });
            it.color = col;
            it.width = w;
            d.add(it)
        };
        let src = mk_num(&mut d, (120., 300.), StepShape::Circle, Color(255, 128, 0), 22.0);
        let c2 = mk_num(&mut d, (180., 300.), StepShape::Circle, Color(0, 0, 255), 14.0);
        let sq = mk_num(&mut d, (240., 300.), StepShape::Square, Color(0, 0, 255), 14.0);
        assert!(d.copy_format_from(src));
        assert!(d.apply_format_to_group(c2));
        assert_eq!(d.item(c2).unwrap().color, Color(255, 128, 0));
        assert_eq!(d.item(c2).unwrap().width, 22.0, "absolute source width applied");
        assert_eq!(d.item(sq).unwrap().color, Color(0, 0, 255), "other shape group untouched");
        assert!(d.undo());
        assert_eq!(d.item(c2).unwrap().color, Color(0, 0, 255), "single undo reverts group");

        // 7. Unified contour for Number badge + callout tail.
        let contour = number_unified_contour((200., 200.), 18.0, StepShape::Circle, 6.0, None, (260., 240.)).expect("contour");
        assert!(contour.len() > 20 && contour[0] == (260., 240.));

        // 8. Isotropic BubbleCloud preserves lobe proportions on 4:1 aspect ratio + unified callout contour.
        let wide_r = FRect { l: 100., t: 100., r: 500., b: 200. };
        let cloud_pts = text_bubble_points(wide_r, TextFrame::BubbleCloud, 8.0);
        assert!(cloud_pts.len() >= 100, "wide cloud adapts lobe count to perimeter");
        let tip = (340., 260.);
        let u_cloud = text_callout_unified_contour(wide_r, TextFrame::BubbleCloud, 8.0, Some(tip));
        assert!(u_cloud.iter().any(|p| ((p.0 - tip.0).powi(2) + (p.1 - tip.1).powi(2)).sqrt() < 0.1), "tail tip fused into loop");
        let u_box = text_callout_unified_contour(FRect { l: 50., t: 50., r: 170., b: 100. }, TextFrame::Box, 8.0, Some((110., 160.)));
        assert!(u_box.contains(&(110., 160.)));

        // 9. Plain wheel on FrameBorder still resizes Text/Number when no visible border (Solid + 0px).
        let mut tw = Doc::new(Rect::new(0, 0, 800, 600), Rect::new(0, 0, 800, 600), 1.0, Color(255, 0, 0));
        tw.tool = Tool::Text;
        let tid = tw.add(Item {
            id: 1,
            color: Color(255, 0, 0),
            width: 20.0,
            opacity: 1.0,
            shadow: false,
            shadow_opacity: 0.38,
            shadow_blur: 8.0,
            kind: Kind::Text {
                at: (100., 100.), text: "hi".into(), ext: (60., 28.), box_width: Some(60.), box_height: Some(28.),
                style: TextStyleFlags::default(), spans: Vec::new(), align: TextAlign::Left, tail: None, font: FontFamily::Sans,
                boxed: true, frame: TextFrame::Box, radius: 8.0, fill: FillStyle::Solid, text_color: None,
                border_color: None, border_width: 0.0, border_style: StrokeStyle::Solid, dash_scale: 1.0,
            },
        });
        tw.selected = Some(tid);
        let box_r = text_callout_box_sized((100., 100.), (60., 28.), Some(60.), Some(28.), 20.0);
        let border_pt = (box_r.l + 1.0, (box_r.t + box_r.b) * 0.5);
        assert_eq!(tw.hover_zone(tid, border_pt), HoverZone::FrameBorder);
        assert!(tw.adjust_wheel(1.0, WheelMods::default(), Some(border_pt)));
        assert!(tw.item(tid).unwrap().width > 20.0, "solid borderless Text resizes instead of editing border");

        let nid = tw.add(Item {
            id: 2,
            color: Color(255, 0, 0),
            width: 16.0,
            opacity: 1.0,
            shadow: false,
            shadow_opacity: 0.38,
            shadow_blur: 8.0,
            kind: Kind::Number {
                at: (300., 300.), n: 1, seq: StepSeq::Digits, custom_text: None, shape: StepShape::Circle,
                radius: 6.0, fill: FillStyle::Solid, text_color: None, border_color: None, border_width: 0.0,
                border_style: StrokeStyle::Solid, dash_scale: 1.0, arrow: None, label: String::new(), label_ext: (0.0, 0.0),
            },
        });
        tw.selected = Some(nid);
        let n_border = (316., 300.);
        assert_eq!(tw.hover_zone(nid, n_border), HoverZone::FrameBorder);
        assert!(tw.adjust_wheel(1.0, WheelMods::default(), Some(n_border)));
        assert!(tw.item(nid).unwrap().width > 16.0, "solid borderless Number resizes instead of editing border");

        // 10. Marker horizontal/vertical Shift constraint.
        assert_eq!(constrain_hv((10., 10.), (100., 25.)), (100., 10.));
        assert_eq!(constrain_hv((10., 10.), (20., 95.)), (10., 95.));
    }
}

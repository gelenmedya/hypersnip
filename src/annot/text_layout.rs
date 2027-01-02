//! Where a text's letters stand, pure: styled lines and a width become rows of runs. The screen, the file, the caret, the mouse and
//! the hit test all read this one layout, so they cannot disagree. It knows nothing of GPUI or of the document; widths come from a
//! [`Measure`] (GDI in the program, fixed widths in the tests).
//!
//! All numbers are device pixels of the picture, from the box's top-left. A run is a word or the spaces between two words, cut where
//! the style changes: each has its own place, so what the screen's and the file's text engines make differently cannot add up along a
//! line.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use super::markup::{LineKind, SourceLine, Style};
use super::model::LINE_HEIGHT;

/// The sizes of the three header levels, in em.
const HEADERS: [f32; 3] = [1.6, 1.3, 1.15];
/// Code is set a little smaller, its letters being wider.
const CODE_SIZE: f32 = 0.92;
/// Where a bullet line's words begin, in em.
const BULLET_INDENT: f32 = 1.1;

/// The four fonts of a rectangle's text, all part of Windows. Everything else is written in the first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum TextFont {
    #[default]
    Normal,
    Hand,
    Code,
    Serif,
}

impl TextFont {
    pub const ALL: [TextFont; 4] = [TextFont::Normal, TextFont::Hand, TextFont::Code, TextFont::Serif];

    /// The family's name, for the screen and for the file.
    pub fn family(self) -> &'static str {
        match self {
            TextFont::Normal => "Segoe UI",
            TextFont::Hand => "Segoe Print",
            TextFont::Code => "Consolas",
            TextFont::Serif => "Georgia",
        }
    }
}

/// Where a rectangle's text stands across it, and down it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Align {
    Start,
    #[default]
    Middle,
    End,
}

impl Align {
    pub const ALL: [Align; 3] = [Align::Start, Align::Middle, Align::End];

    /// The share of the free room that comes before the text.
    pub fn share(self) -> f32 {
        match self {
            Align::Start => 0.0,
            Align::Middle => 0.5,
            Align::End => 1.0,
        }
    }
}

/// The font a run is set in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Face {
    /// 400, 600 or 700.
    pub weight: u16,
    pub italic: bool,
    /// Markdown code: in the code font, whatever `font` is.
    pub mono: bool,
    pub font: TextFont,
}

impl Face {
    pub fn family(self) -> &'static str {
        if self.mono { TextFont::Code.family() } else { self.font.family() }
    }
}

pub trait Measure {
    /// For every `char` of `text`, the x of its right edge from the text's start.
    fn ends(&mut self, text: &str, face: Face, px: f32) -> Vec<f32>;
    /// The font's height above and below the baseline.
    fn ascent_descent(&mut self, face: Face, px: f32) -> (f32, f32);
}

#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub x: f32,
    pub text: String,
    /// The source bytes shown; empty for the bullet sign, which stands for none.
    pub src: Range<usize>,
    pub style: Style,
    pub face: Face,
    /// The em, whole device pixels.
    pub size: f32,
    /// For every `char`, the x of its right edge from `x`.
    pub ends: Vec<f32>,
}

impl Run {
    pub fn width(&self) -> f32 {
        self.ends.last().copied().unwrap_or(0.0)
    }

    /// A stretch of the run: its bytes and chars, and the width before it.
    fn part(&self, bytes: Range<usize>, chars: Range<usize>, before: f32) -> Run {
        let ends = self.ends[chars].iter().map(|e| e - before).collect();
        let src = self.src.start + bytes.start..self.src.start + bytes.end;
        Run { x: 0.0, text: self.text[bytes].to_string(), src, style: self.style, face: self.face, size: self.size, ends }
    }

    /// The source positions inside this run with the x each stands at.
    fn stops(&self) -> impl Iterator<Item = (usize, f32)> + '_ {
        let start = std::iter::once((self.src.start, self.x));
        let rest = self.text.char_indices().zip(&self.ends).map(|((i, c), &e)| (self.src.start + i + c.len_utf8(), self.x + e));
        start.chain(rest).filter(|_| !self.src.is_empty())
    }
}

/// One line as it is shown.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub top: f32,
    pub height: f32,
    pub baseline: f32,
    /// The first source position on this row.
    pub start: usize,
    /// Where the next row, or the line break, begins.
    pub end: usize,
    /// Broken by the width, not by a line break.
    pub soft: bool,
    /// Where the caret stands on a row with nothing on it.
    pub indent: f32,
    pub runs: Vec<Run>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub rows: Vec<Row>,
    pub width: f32,
    pub height: f32,
}

/// What the layout is made from, apart from the lines.
#[derive(Clone, Copy, Debug)]
pub struct Setting {
    /// The text's size, device px.
    pub em: f32,
    /// Lines wrap here; `None`: never (a marker's label).
    pub width: Option<f32>,
    /// A markdown text is set in the regular weight, so that bold shows.
    pub markdown: bool,
    pub font: TextFont,
}

/// A part of a word, or of the spaces between words, in one style.
struct Piece {
    src: Range<usize>,
    style: Style,
    blank: bool,
}

fn pieces(source: &str, line: &SourceLine) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    for span in &line.spans {
        for (i, c) in source[span.range.clone()].char_indices() {
            let at = span.range.start + i;
            let blank = c.is_whitespace();
            match out.last_mut() {
                Some(p) if p.blank == blank && p.style == span.style && p.src.end == at => p.src.end = at + c.len_utf8(),
                _ => out.push(Piece { src: at..at + c.len_utf8(), style: span.style, blank }),
            }
        }
    }
    out
}

struct Builder<'a, M: Measure> {
    source: &'a str,
    set: Setting,
    m: &'a mut M,
    rows: Vec<Row>,
    runs: Vec<Run>,
    /// Where the next run of the open row goes.
    x: f32,
    indent: f32,
    start: usize,
    /// The open row holds a word.
    words: bool,
    line_size: f32,
    line_face: Face,
    top: f32,
    width: f32,
}

impl<M: Measure> Builder<'_, M> {
    fn face_size(&self, style: Style, kind: LineKind) -> (Face, f32) {
        let header = match kind {
            LineKind::Header(n) => Some(HEADERS[usize::from(n.clamp(1, 3)) - 1]),
            _ => None,
        };
        let size = (self.set.em * header.unwrap_or(1.0)).round().max(1.0);
        // (only the screen's own font has a semi-bold that both sides draw alike)
        let weight = if header.is_some() || style.bold { 700 } else if self.set.markdown || self.set.font != TextFont::Normal { 400 } else { 600 };
        let font = self.set.font;
        if style.code {
            (Face { weight: if style.bold { 700 } else { 400 }, italic: style.italic, mono: true, font }, (size * CODE_SIZE).round().max(1.0))
        } else {
            (Face { weight, italic: style.italic, mono: false, font }, size)
        }
    }

    fn run(&mut self, src: Range<usize>, style: Style, kind: LineKind) -> Run {
        let (face, size) = self.face_size(style, kind);
        let text = self.source[src.clone()].to_string();
        let ends = self.m.ends(&text, face, size);
        Run { x: 0.0, text, src, style, face, size, ends }
    }

    fn put(&mut self, mut run: Run) {
        run.x = self.x;
        self.x += run.width();
        self.runs.push(run);
    }

    /// Closes the open row; the next one begins at `next`.
    fn break_row(&mut self, next: usize, soft: bool) {
        let size = self.runs.iter().map(|r| r.size).fold(0.0, f32::max);
        let size = if size > 0.0 { size.max(self.line_size) } else { self.line_size };
        let height = size * LINE_HEIGHT;
        let (a, d) = self.m.ascent_descent(self.line_face, size);
        let baseline = (self.top + (height - (a + d)) / 2.0 + a).round();
        // (spaces at a wrapped end hang outside the box; typed ones on the last row are inside it, where the caret is)
        let right = self.runs.iter().filter(|r| !soft || !r.text.trim().is_empty()).map(|r| r.x + r.width()).fold(0.0, f32::max);
        let right = self.set.width.map_or(right, |w| right.min(w.max(self.indent)));
        self.width = self.width.max(right);
        self.rows.push(Row { top: self.top, height, baseline, start: self.start, end: next, soft, indent: self.indent, runs: std::mem::take(&mut self.runs) });
        self.top += height;
        self.start = next;
        self.x = self.indent;
        self.words = false;
    }

    fn fits(&self, w: f32) -> bool {
        self.set.width.is_none_or(|limit| self.x + w <= limit + 0.01)
    }

    /// A word: the pieces without a space between them, which may differ in style.
    fn word(&mut self, word: &[Piece], kind: LineKind) {
        let runs: Vec<Run> = word.iter().map(|p| self.run(p.src.clone(), p.style, kind)).collect();
        let w: f32 = runs.iter().map(Run::width).sum();
        if !self.fits(w) && self.words {
            self.break_row(word[0].src.start, true);
        }
        if self.fits(w) {
            for r in runs {
                self.put(r);
            }
            self.words = true;
            return;
        }
        // wider than the box by itself: broken between its visible characters. The letters' places are taken from the whole piece
        // (nothing is kerned, so a part of it is as wide as its letters in it)
        for (p, whole) in word.iter().zip(runs) {
            let text = &self.source[p.src.clone()];
            // (bytes and chars of the piece before `from`, and the width they take)
            let (mut from, mut from_chars, mut from_x) = (0, 0, 0.0);
            let mut chars = 0;
            for (i, g) in text.grapheme_indices(true) {
                let before = chars;
                chars += g.chars().count();
                let end_x = whole.ends[chars - 1];
                if !self.fits(end_x - from_x) && (i > from || self.words) {
                    if i > from {
                        let part = whole.part(from..i, from_chars..before, from_x);
                        self.put(part);
                    }
                    self.break_row(p.src.start + i, true);
                    (from, from_chars, from_x) = (i, before, if before == 0 { 0.0 } else { whole.ends[before - 1] });
                }
            }
            let rest = whole.part(from..text.len(), from_chars..chars, from_x);
            self.put(rest);
            self.words = true;
        }
    }

    fn line(&mut self, line: &SourceLine) {
        let kind = line.kind;
        let (face, size) = self.face_size(Style::default(), kind);
        (self.line_face, self.line_size) = (face, size);
        self.start = line.range.start;
        self.x = 0.0;
        self.indent = 0.0;
        self.words = false;
        let mut pieces = pieces(self.source, line);
        if kind == LineKind::Bullet {
            self.indent = (BULLET_INDENT * size).round();
            // (while typing the "- " itself is shown; finished, a bullet sign stands in its place)
            let sign = |p: &Piece| p.style.marker && p.src.end <= line.range.start + 2;
            if pieces.first().is_some_and(sign) {
                let mut taken = 0;
                while pieces.get(taken).is_some_and(sign) {
                    let p = &pieces[taken];
                    let run = self.run(p.src.clone(), p.style, kind);
                    self.put(run);
                    taken += 1;
                }
                pieces.drain(..taken);
                self.indent = self.indent.max(self.x);
            } else {
                let sign = "\u{2022}".to_string();
                let ends = self.m.ends(&sign, face, size);
                let from = line.range.start;
                self.put(Run { x: 0.0, text: sign, src: from..from, style: Style::default(), face, size, ends });
            }
            self.x = self.indent;
        }
        let mut i = 0;
        while i < pieces.len() {
            if pieces[i].blank {
                let run = self.run(pieces[i].src.clone(), pieces[i].style, kind);
                self.put(run);
                i += 1;
            } else {
                let n = pieces[i..].iter().take_while(|p| !p.blank).count();
                self.word(&pieces[i..i + n], kind);
                i += n;
            }
        }
        self.break_row(line.range.end, false);
    }
}

pub fn layout(source: &str, lines: &[SourceLine], set: Setting, m: &mut impl Measure) -> Layout {
    let face = Face { weight: 400, italic: false, mono: false, font: set.font };
    let mut b = Builder { source, set, m, rows: Vec::new(), runs: Vec::new(), x: 0.0, indent: 0.0, start: 0, words: false, line_size: set.em, line_face: face, top: 0.0, width: 0.0 };
    for line in lines {
        b.line(line);
    }
    Layout { width: b.width, height: b.top, rows: b.rows }
}

impl Layout {
    /// Stands every row in a box `width` wide: the caret, the selection and clicks follow, as they read the rows. The block as a
    /// whole is moved down the box by whoever draws it.
    pub fn align(&mut self, to: Align, width: f32) {
        for row in &mut self.rows {
            // (spaces at a wrapped end hang outside, as in the width)
            let right = row.runs.iter().filter(|r| !row.soft || !r.text.trim().is_empty()).map(|r| r.x + r.width()).fold(row.indent, f32::max);
            let by = ((width - right) * to.share()).max(0.0).floor();
            row.indent += by;
            row.runs.iter_mut().for_each(|r| r.x += by);
        }
        self.width = width;
    }

    /// The row a source position is shown on: the last that begins at or before it.
    pub fn row_of(&self, pos: usize) -> usize {
        self.rows.iter().rposition(|r| r.start <= pos).unwrap_or(0)
    }

    fn x_in(row: &Row, pos: usize) -> f32 {
        let mut before = None;
        for run in row.runs.iter().filter(|r| !r.src.is_empty()) {
            if pos >= run.src.start && pos <= run.src.end {
                return run.stops().take_while(|(p, _)| *p <= pos).last().map_or(run.x, |s| s.1);
            }
            if run.src.end < pos {
                before = Some(run.x + run.width());
            } else if before.is_none() {
                return run.x;
            }
        }
        before.unwrap_or(row.indent)
    }

    /// Where the caret stands for `pos`: its x and the row.
    pub fn caret(&self, pos: usize) -> (f32, usize) {
        let row = self.row_of(pos);
        (self.rows.get(row).map_or(0.0, |r| Self::x_in(r, pos)), row)
    }

    /// The source positions a caret can take on a row, with their x. The end of a wrapped row belongs to the next one.
    fn stops(row: &Row) -> impl Iterator<Item = (usize, f32)> + '_ {
        row.runs.iter().flat_map(Run::stops).filter(move |(p, _)| !row.soft || *p < row.end)
    }

    fn nearest_on(row: &Row, x: f32) -> usize {
        Self::stops(row).min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs())).map_or(row.start, |s| s.0)
    }

    /// The source position nearest to a point of the box.
    pub fn position_at(&self, x: f32, y: f32) -> usize {
        let Some(row) = self.rows.iter().find(|r| y < r.top + r.height).or(self.rows.last()) else { return 0 };
        Self::nearest_on(row, x)
    }

    /// One row up or down, keeping to `goal_x` (the caret's own x when there is none yet). On the first or last row the position
    /// stays. Returns the position and the x kept.
    pub fn vertical(&self, pos: usize, down: bool, goal_x: Option<f32>) -> (usize, f32) {
        let (x, row) = self.caret(pos);
        let x = goal_x.unwrap_or(x);
        let to = if down { Some(row + 1) } else { row.checked_sub(1) };
        (to.and_then(|r| self.rows.get(r)).map_or(pos, |r| Self::nearest_on(r, x)), x)
    }

    pub fn row_start(&self, pos: usize) -> usize {
        self.rows.get(self.row_of(pos)).map_or(0, |r| r.start)
    }

    /// The end of the shown line `pos` is on (for a wrapped row, the last position that is still on it).
    pub fn row_end(&self, pos: usize) -> usize {
        let Some(row) = self.rows.get(self.row_of(pos)) else { return 0 };
        if row.soft { Self::stops(row).map(|s| s.0).max().unwrap_or(row.start) } else { row.end }
    }

    /// The rectangles (left, top, right, bottom) that cover the source bytes `sel`.
    pub fn selection_boxes(&self, sel: Range<usize>) -> Vec<(f32, f32, f32, f32)> {
        let mut out = Vec::new();
        for row in &self.rows {
            let (lo, hi) = (sel.start.max(row.start), sel.end.min(row.end));
            // (a selected line break shows as a little of the line past its text)
            let newline = !row.soft && sel.start <= row.end && sel.end > row.end;
            if lo < hi || newline {
                let (a, b) = (Self::x_in(row, lo.min(row.end)), Self::x_in(row, hi.max(lo).min(row.end)));
                let b = if newline { b + row.height * 0.2 } else { b };
                out.push((a, row.top, b, row.top + row.height));
            }
        }
        out
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::markup::{self, Span};
    use super::*;

    /// Every character ten pixels wide at size 20, and in proportion at others.
    pub(crate) struct Fixed;

    impl Measure for Fixed {
        fn ends(&mut self, text: &str, _: Face, px: f32) -> Vec<f32> {
            text.chars().enumerate().map(|(i, _)| (i + 1) as f32 * px / 2.0).collect()
        }

        fn ascent_descent(&mut self, _: Face, px: f32) -> (f32, f32) {
            (px * 0.8, px * 0.2)
        }
    }

    fn lay(s: &str, width: Option<f32>) -> Layout {
        layout(s, &markup::plain(s), Setting { em: 20.0, width, markdown: false, font: TextFont::Normal }, &mut Fixed)
    }

    fn shown(l: &Layout) -> Vec<String> {
        l.rows.iter().map(|r| r.runs.iter().map(|r| r.text.as_str()).collect()).collect()
    }

    #[test]
    fn it_wraps_between_words_and_keeps_the_source_positions() {
        let l = lay("one two three", Some(80.0));
        assert_eq!(shown(&l), ["one two ", "three"]);
        assert_eq!((l.rows[0].start, l.rows[0].end, l.rows[0].soft), (0, 8, true));
        assert_eq!((l.rows[1].start, l.rows[1].end, l.rows[1].soft), (8, 13, false));
        assert_eq!(l.width, 70.0, "the hanging space is not part of the box");
        assert_eq!(l.height, 50.0);
        assert!(l.rows[0].baseline < l.rows[1].baseline);
    }

    #[test]
    fn a_word_wider_than_the_box_is_broken_and_nothing_is_lost() {
        let l = lay("ab abcdefghij", Some(40.0));
        assert_eq!(shown(&l), ["ab ", "abcd", "efgh", "ij"]);
        assert!(l.width <= 40.0);
        // a box narrower than one character still shows every one
        assert_eq!(shown(&lay("abc", Some(1.0))), ["a", "b", "c"]);
    }

    #[test]
    fn without_a_width_nothing_wraps_and_line_breaks_make_rows() {
        let l = lay("a bb\n\nccc", None);
        assert_eq!(shown(&l), ["a bb", "", "ccc"]);
        assert_eq!(l.rows.iter().map(|r| r.start).collect::<Vec<_>>(), [0, 5, 6]);
        assert_eq!((l.width, l.height), (40.0, 75.0));
        assert_eq!(lay("", None).rows.len(), 1, "an empty text has a line for the caret");
        assert_eq!(lay("ab  ", None).width, 40.0, "typed spaces are inside the box");
    }

    #[test]
    fn the_caret_stands_at_its_position_on_wrapped_and_empty_lines() {
        let l = lay("one two three", Some(80.0));
        assert_eq!(l.caret(0), (0.0, 0));
        assert_eq!(l.caret(5), (50.0, 0));
        assert_eq!(l.caret(8), (0.0, 1), "the position after the break is the next row's");
        assert_eq!(l.caret(13), (50.0, 1));
        let l = lay("a\n\nb", None);
        assert_eq!(l.caret(2), (0.0, 1));
        assert_eq!(l.caret(3), (0.0, 2));
    }

    #[test]
    fn a_point_finds_the_nearest_position() {
        let l = lay("one two three", Some(80.0));
        assert_eq!(l.position_at(0.0, 0.0), 0);
        assert_eq!(l.position_at(33.0, 10.0), 3);
        assert_eq!(l.position_at(500.0, 10.0), 7, "not past the break");
        assert_eq!(l.position_at(-5.0, 30.0), 8);
        assert_eq!(l.position_at(500.0, 500.0), 13);
    }

    #[test]
    fn up_and_down_keep_the_place_they_started_from_over_a_short_line() {
        let l = lay("abcdefgh\nab\nabcdefgh", None);
        let (down, x) = l.vertical(6, true, None);
        assert_eq!(down, 11, "the end of the short line");
        let (down, _) = l.vertical(down, true, Some(x));
        assert_eq!(down, 12 + 6);
        assert_eq!(l.vertical(3, false, None).0, 3, "nothing above the first line");
    }

    #[test]
    fn home_and_end_go_to_the_ends_of_the_shown_line() {
        let l = lay("one two three", Some(80.0));
        assert_eq!((l.row_start(5), l.row_end(5)), (0, 7));
        assert_eq!((l.row_start(10), l.row_end(10)), (8, 13));
    }

    #[test]
    fn a_selection_is_covered_row_by_row() {
        let l = lay("one two three", Some(80.0));
        assert_eq!(l.selection_boxes(4..11), vec![(40.0, 0.0, 80.0, 25.0), (0.0, 25.0, 30.0, 50.0)]);
        assert!(l.selection_boxes(3..3).is_empty());
        let l = lay("a\nb", None);
        assert_eq!(l.selection_boxes(0..3).len(), 2);
        assert!(l.selection_boxes(0..3)[0].2 > 10.0, "the line break shows");
    }

    fn styled(s: &str, parts: &[(Range<usize>, Style)], kind: LineKind) -> Vec<SourceLine> {
        vec![SourceLine { range: 0..s.len(), kind, spans: parts.iter().map(|(r, st)| Span { range: r.clone(), style: *st }).collect() }]
    }

    #[test]
    fn styles_headers_and_code_get_their_face_and_whole_pixel_size() {
        let set = Setting { em: 22.0, width: None, markdown: true, font: TextFont::Normal };
        let bold = Style { bold: true, ..Style::default() };
        let code = Style { code: true, ..Style::default() };
        let lines = styled("ab cd", &[(0..2, bold), (2..3, Style::default()), (3..5, code)], LineKind::Plain);
        let l = layout("ab cd", &lines, set, &mut Fixed);
        let got: Vec<_> = l.rows[0].runs.iter().map(|r| (r.face.weight, r.face.mono, r.size)).collect();
        assert_eq!(got, [(700, false, 22.0), (400, false, 22.0), (400, true, 20.0)]);
        let lines = styled("T", &[(0..1, Style::default())], LineKind::Header(1));
        let l = layout("T", &lines, set, &mut Fixed);
        assert_eq!((l.rows[0].runs[0].face.weight, l.rows[0].runs[0].size), (700, 35.0));
        assert_eq!(l.height, 35.0 * LINE_HEIGHT);
    }

    #[test]
    fn a_wrapped_bullet_line_goes_on_under_its_first_word() {
        let set = Setting { em: 20.0, width: Some(90.0), markdown: true, font: TextFont::Normal };
        let lines = styled("- one two three", &[(2..15, Style::default())], LineKind::Bullet);
        let l = layout("- one two three", &lines, set, &mut Fixed);
        assert_eq!(shown(&l), ["\u{2022}one ", "two ", "three"]);
        assert_eq!(l.rows[0].runs[1].x, 22.0);
        assert!(l.rows[1..].iter().all(|r| r.runs[0].x == 22.0));
        assert_eq!(l.caret(2), (22.0, 0));
        // while typing the "- " stands where the sign stood
        let mk = Style { marker: true, ..Style::default() };
        let lines = styled("- one", &[(0..2, mk), (2..5, Style::default())], LineKind::Bullet);
        let l = layout("- one", &lines, set, &mut Fixed);
        assert_eq!(l.rows[0].runs.iter().map(|r| (r.text.as_str(), r.x)).collect::<Vec<_>>(), [("-", 0.0), (" ", 10.0), ("one", 22.0)]);
        assert_eq!(l.caret(0), (0.0, 0));
    }
    #[test]
    fn markdown_bullets_hang_and_signs_show_only_while_typing() {
        let shown = |typing: bool| {
            let src = "- **aaaa** bbbb cccc dddd";
            layout(src, &crate::annot::markup::parse(src, typing, true), Setting { em: 20.0, width: Some(120.0), markdown: true, font: TextFont::Normal }, &mut Fixed)
        };
        let done = shown(false);
        assert_eq!(done.rows[0].runs[0].text, "\u{2022}");
        assert!(done.rows.len() > 1);
        let word = done.rows[0].runs[1].x;
        assert!(done.rows[1..].iter().all(|r| r.runs[0].x == word), "under the first word: {done:?}");
        assert!(done.rows.iter().flat_map(|r| &r.runs).all(|r| !r.text.contains('*')));
        let typing = shown(true);
        assert!(typing.rows[0].runs[0].style.marker && typing.rows[0].runs[0].text == "-");
        let after_sign = typing.rows[0].runs.iter().find(|r| r.text.starts_with('*')).unwrap().x;
        assert!(typing.rows[1..].iter().all(|r| r.runs[0].x == after_sign), "{typing:?}");
    }


    #[test]
    fn aligned_rows_take_the_caret_and_the_clicks_with_them() {
        // (letters of the fixed measure are half the em: "ab" is 20 wide)
        for (to, x) in [(Align::Start, 0.0), (Align::Middle, 40.0), (Align::End, 80.0)] {
            let mut l = lay("ab\n\nabcd", Some(100.0));
            l.align(to, 100.0);
            assert_eq!((l.caret(0), l.width), ((x, 0), 100.0), "{to:?}");
            assert_eq!(l.position_at(x + 11.0, 1.0), 1, "{to:?}: a click follows");
            // an empty row keeps a place for the caret, where its first letter will stand
            assert_eq!(l.caret(3), (100.0 * to.share(), 1), "{to:?}");
            assert_eq!(l.caret(8).0, 100.0 * to.share() + 40.0 * (1.0 - to.share()));
        }
    }
}

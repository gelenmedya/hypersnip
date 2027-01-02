//! The decisions of the snip's interface that need no window, pure and tested: where the toolbar and the notice go, what is dimmed and
//! what is left clear, what the size label says, what the notice says and offers, how long it stays, and the edge of the Escape key.
//!
//! Lengths with `_px` or in a `Rect` are DEVICE pixels of the virtual screen; the ones named `logical` are the toolkit's.

use std::path::PathBuf;

use crate::rect::Rect;
use crate::snip::clip::Written;
use crate::snip::geom::Monitor;
use crate::snip::save::SaveError;

/// The toolbar's height, logical px. Its width is [`toolbar_width`]: what its parts take, with no room left over.
pub const TOOLBAR_H: f32 = 52.0;
/// The toolbar without its three labels, logical px, as `toolbar.rs` lays it out: 10 in front, the logo 24, then eight gaps of 6 between
/// the logo, the track, the line, the GIF switch, its length (52), the tools button, the settings button and the close button (36 each),
/// the line 1 with 4 on each side,
/// 7 at the end; the track 1 + 3 inside its border on each side, 2 between the modes, and each mode 12 + 16 (icon) + 7 + 12 around its
/// label and its own border of 1 on each side (left out, the bar came out 6 px narrow and the close button was cut at the edge).
pub const TOOLBAR_FIXED: f32 = 10.0 + 24.0 + 6.0 * 7.0 + 9.0 + 4.0 * 36.0 + 52.0 + 7.0 + (2.0 * 4.0 + 2.0 * 2.0) + 3.0 * (12.0 + 16.0 + 7.0 + 12.0 + 2.0);

/// The project button, logical px: one width whatever the name, so that the toolbar keeps its size when the project changes.
pub const PROJECT_BUTTON_W: f32 = 164.0;
/// What the toolbar has to the right of the project button: 7 at the end, the close, settings, tools and GIF buttons, the length, the
/// line, and a gap before each of them.
const AFTER_PROJECT_BUTTON: f32 = 7.0 + 4.0 * 36.0 + 52.0 + 9.0 + 6.0 * 6.0;

/// The toolbar's width for labels that are `labels` logical px wide together (measured in the toolbar's font). `projects`: with the
/// project button and the line after it.
pub fn toolbar_width(labels: f32, projects: bool) -> f32 {
    TOOLBAR_FIXED + labels.max(0.0).ceil() + 2.0 + if projects { PROJECT_BUTTON_W + 9.0 + 2.0 * 6.0 } else { 0.0 }
}
/// The gap between the top of the monitor and the toolbar, logical px.
pub const TOOLBAR_TOP: f32 = 20.0;

/// The annotation bar's size, logical px (two rows), and its gap to the snip. Its width is set by its widest row, the first with the
/// censor's choices or the area's buttons: 8 on each side; 18 tools of 32 with 2 between (610); a line of 9 and three buttons of 32
/// with 2 before each (113; the button of the line options takes less, 69). 739 in all, 758 leaves 19 to spare. (The second row is narrower, 688 with a picked colour: ten swatches of
/// 24 with 1 between them (249); three sizes of 32 with 2 between (100); undo, redo, copy, save, save as, pin, OCR and close (8 of 32,
/// 8 gaps of 2 and a line of 9: 281); two lines of 9; four gaps of 6 between the groups.)
/// It was 740, and 60 to 80 px stood empty at the right of both rows.
pub const ANNOT_BAR_W: f32 = 770.0;
pub const ANNOT_BAR_H: f32 = 88.0;
pub const ANNOT_BAR_GAP: f32 = 12.0;

/// The notice's size, logical px (wide enough for Metni kopyala and Save beside the words).
pub const NOTICE_W: f32 = 440.0;
pub const NOTICE_H: f32 = 60.0;
/// The gap between the bottom of the work area and the notice, logical px (clear of the dock's islands, which sit at the bottom).
pub const NOTICE_BOTTOM: f32 = 96.0;
/// How long the notice stays when nobody points at it.
pub const NOTICE_MS: u64 = 6_000;

pub fn scale_of(m: &Monitor) -> f32 {
    if m.scale.is_finite() && m.scale > 0.0 { m.scale } else { 1.0 }
}

/// A rectangle of `logical` size centred on `across` (left to right) and `top` device px from `y`.
fn centred(across: &Rect, y: i32, w: f32, h: f32, scale: f32) -> Rect {
    let (dw, dh) = ((w * scale).round() as i32, (h * scale).round() as i32);
    let left = across.left + (across.width() - dw) / 2;
    Rect::new(left, y, left + dw, y + dh)
}

/// Where a loupe of `side` goes in a window of `window` size: `away` below and right of the pointer `at`, else the next corner that
/// has room and does not meet `avoid` (left, top, right, bottom). All in the window's logical px.
pub fn beside(at: (f32, f32), side: f32, away: f32, window: (f32, f32), avoid: (f32, f32, f32, f32)) -> (f32, f32) {
    let (right, left, below, above) = (at.0 + away, at.0 - away - side, at.1 + away, at.1 - away - side);
    let free = |&(l, t): &(f32, f32)| {
        let clear = l + side <= avoid.0 || l >= avoid.2 || t + side <= avoid.1 || t >= avoid.3;
        l >= 0.0 && t >= 0.0 && l + side <= window.0 && t + side <= window.1 && clear
    };
    [(right, below), (right, above), (left, below), (left, above)].into_iter().find(free).unwrap_or_else(|| {
        // no corner (the pointer is above a bar at the top of the window): past the bar, and never out of the window
        let l = if right + side <= window.0 { right } else { left };
        let t = if avoid.3 + away + side <= window.1 { avoid.3 + away } else { avoid.1 - away - side };
        (l.clamp(0.0, (window.0 - side).max(0.0)), t.clamp(0.0, (window.1 - side).max(0.0)))
    })
}

/// The toolbar, `width` logical px wide: centred at the top of the monitor.
pub fn toolbar_rect(m: &Monitor, width: f32) -> Rect {
    let s = scale_of(m);
    centred(&m.rect, m.rect.top + (TOOLBAR_TOP * s).round() as i32, width, TOOLBAR_H, s)
}

/// The list of projects, logical px: two lines for each, and "No project" with a rule under it in front. Beyond the greatest height it
/// scrolls.
pub const PROJECTS_W: f32 = 440.0;
pub const PROJECT_ROW_H: f32 = 50.0;
pub const PROJECTS_PAD: f32 = 5.0;
pub const PROJECTS_RULE_H: f32 = 9.0;
const PROJECTS_MAX_H: f32 = 424.0;
const PROJECTS_GAP: f32 = 8.0;

/// The list of `count` projects: under the toolbar `bar`, its left edge at the project button's. Always whole on the monitor.
pub fn projects_rect(bar: &Rect, m: &Monitor, count: usize) -> Rect {
    let s = scale_of(m);
    let dev = |logical: f32| (logical * s).round() as i32;
    let gap = dev(PROJECTS_GAP);
    let top = bar.bottom + gap;
    let all = 2.0 * PROJECTS_PAD + PROJECTS_RULE_H + PROJECT_ROW_H * (count as f32 + 1.0);
    let h = dev(all.min(PROJECTS_MAX_H)).min(m.rect.bottom - gap - top).max(0);
    let w = dev(PROJECTS_W).min(m.rect.width() - 2 * gap).max(0);
    let button = bar.right - dev(AFTER_PROJECT_BUTTON + PROJECT_BUTTON_W);
    let left = button.min(m.rect.right - gap - w).max(m.rect.left + gap);
    Rect::new(left, top, left + w, top + h)
}

/// The notice: centred above the bottom of the monitor's work area. A work area that is missing or empty falls back to the monitor.
pub fn notice_rect(m: &Monitor, work: &Rect) -> Rect {
    let s = scale_of(m);
    let area = if work.is_empty() { m.rect } else { work.intersect(&m.rect) };
    let area = if area.is_empty() { m.rect } else { area };
    let h = (NOTICE_H * s).round() as i32;
    let y = (area.bottom - (NOTICE_BOTTOM * s).round() as i32 - h).max(area.top);
    centred(&area, y, NOTICE_W, NOTICE_H, s)
}

/// The annotation bar: centred under the snip's rectangle, above it when there is no room below, inside its bottom when there is none
/// above either (a snip of the whole screen). Always on the monitor `m` (the one under the middle of the snip).
pub fn annot_bar_rect(sel: &Rect, m: &Monitor) -> Rect {
    let s = scale_of(m);
    let (w, h, gap) = ((ANNOT_BAR_W * s).round() as i32, (ANNOT_BAR_H * s).round() as i32, (ANNOT_BAR_GAP * s).round() as i32);
    let w = w.min(m.rect.width());
    let mid = (sel.left + sel.right) / 2;
    let left = (mid - w / 2).clamp(m.rect.left, (m.rect.right - w).max(m.rect.left));
    let below = sel.bottom + gap;
    let above = sel.top - gap - h;
    let top = if below + h <= m.rect.bottom {
        below
    } else if above >= m.rect.top {
        above
    } else {
        (sel.bottom - gap - h).clamp(m.rect.top, (m.rect.bottom - h).max(m.rect.top))
    };
    Rect::new(left, top, left + w, top + h)
}

/// The style strip's height and its gap to the text, logical px.
pub const STRIP_H: f32 = 32.0;
const STRIP_GAP: f32 = 6.0;

/// The style strip (`width` logical px) beside the text at `text`: above it; below when there is no room above (the monitor's edge or
/// the annotation bar `bar`); over it when there is room on neither side. Always whole on the monitor and never under the bar.
pub fn strip_rect(text: &Rect, m: &Monitor, bar: &Rect, width: f32) -> Rect {
    let s = scale_of(m);
    let (w, h, gap) = ((width * s).round() as i32, (STRIP_H * s).round() as i32, (STRIP_GAP * s).round() as i32);
    let left = text.left.min(m.rect.right - w).max(m.rect.left);
    let at = |top: i32| Rect::new(left, top, left + w, top + h);
    let under_bar = |r: &Rect| r.left < bar.right && bar.left < r.right && r.top < bar.bottom && bar.top < r.bottom;
    let free = |r: &Rect| r.top >= m.rect.top && r.bottom <= m.rect.bottom && !under_bar(r);
    if let Some(r) = [at(text.top - gap - h), at(text.bottom + gap)].into_iter().find(free) {
        return r;
    }
    let over = at(text.top.min(m.rect.bottom - h).max(m.rect.top));
    if !under_bar(&over) {
        return over;
    }
    if bar.top - h >= m.rect.top { at(bar.top - h) } else { at(bar.bottom) }
}

/// The strip at a line's text, logical px: seven buttons with pictures of 30, the font button of 52, three rules of 9, 2 between
/// them and 3 around.
pub const TEXT_STRIP_W: f32 = 7.0 * 30.0 + 52.0 + 3.0 * 9.0 + 10.0 * 2.0 + 6.0;
/// The strip at a piece: four borders, the shadow, two steps of the opacity around its number of 46, "Crop" and "Keep in buffer",
/// buttons of 28, three rules of 9, 2 between them and 3 around.
pub const PIECE_STRIP_W: f32 = 9.0 * 28.0 + 46.0 + 3.0 * 9.0 + 12.0 * 2.0 + 6.0;
/// The buffer's panel: the line of words, then two rows of five thumbnails of 104 x 74 with 8 between them and 10 around.
pub const BUFFER_PANEL_W: f32 = 10.0 + 5.0 * 104.0 + 4.0 * 8.0 + 10.0;
pub const BUFFER_PANEL_H: f32 = 10.0 + 20.0 + 8.0 + 2.0 * 74.0 + 8.0 + 10.0;
/// A thumbnail's box within its button.
pub const THUMB_W: f32 = 94.0;
pub const THUMB_H: f32 = 64.0;
/// Its card of font and size: the word of 64, four buttons of 44 with 2 between them; two rows as the options' are.
pub const TEXT_CARD_W: f32 = 10.0 + 64.0 + 182.0 + 10.0;
pub const TEXT_CARD_H: f32 = 10.0 + 2.0 * 34.0 + 6.0 + 10.0;

/// The card of `size` (logical px) that belongs to the strip at `strip`, its right edge at the strip's: below it, else above it.
/// Whole on the monitor, and not under the annotation bar `bar` where there is a way.
pub fn card_rect(strip: &Rect, m: &Monitor, bar: &Rect, size: (f32, f32)) -> Rect {
    let s = scale_of(m);
    let (w, h, gap) = ((size.0 * s).round() as i32, (size.1 * s).round() as i32, (STRIP_GAP * s).round() as i32);
    let at = |left: i32, top: i32| {
        let left = left.min(m.rect.right - w).max(m.rect.left);
        let top = top.min(m.rect.bottom - h).max(m.rect.top);
        Rect::new(left, top, left + w, top + h)
    };
    let left = strip.right - w;
    let places = [at(left, strip.bottom + gap), at(left, strip.top - gap - h), at(left, bar.top - gap - h), at(left, bar.bottom + gap), at(strip.left - gap - w, strip.top), at(strip.right + gap, strip.top)];
    places.into_iter().find(|r| r.intersect(bar).is_empty() && r.intersect(strip).is_empty()).unwrap_or(places[0])
}

/// The panel of the line options, logical px: three rows of buttons of 44 x 34 with 6 between the rows and 10 around them; 64 for the
/// words in front, then eight ends with 2 between them (366), or the first row's two groups of three buttons (136 each) with 94 for
/// the word between them.
pub const LINE_PANEL_W: f32 = 10.0 + 64.0 + 136.0 + 94.0 + 136.0 + 10.0;
pub const LINE_PANEL_H: f32 = 10.0 + 3.0 * 34.0 + 2.0 * 6.0 + 10.0;
const LINE_PANEL_GAP: f32 = 8.0;

/// The panel of the rectangle options, made as the line options' is: the widest row has two groups of four buttons of 44 with 2
/// between them (182 each), 64 for the word in front and 94 for the one between; seven rows.
pub const BOX_PANEL_W: f32 = 10.0 + 64.0 + 182.0 + 94.0 + 182.0 + 10.0;
pub const BOX_PANEL_H: f32 = 10.0 + 7.0 * 34.0 + 6.0 * 6.0 + 10.0;

/// A panel of options of `size` (logical px) beside the annotation bar `bar`, its right edge at the bar's: below it, above it, else
/// left or right of it. Always whole on the monitor.
pub fn panel_rect(bar: &Rect, m: &Monitor, size: (f32, f32)) -> Rect {
    let s = scale_of(m);
    let (w, h, gap) = ((size.0 * s).round() as i32, (size.1 * s).round() as i32, (LINE_PANEL_GAP * s).round() as i32);
    let at = |left: i32, top: i32| {
        let left = left.min(m.rect.right - w).max(m.rect.left);
        let top = top.min(m.rect.bottom - h).max(m.rect.top);
        Rect::new(left, top, left + w, top + h)
    };
    let places = [at(bar.right - w, bar.bottom + gap), at(bar.right - w, bar.top - gap - h), at(bar.left - gap - w, bar.top), at(bar.right + gap, bar.top)];
    places.into_iter().find(|r| r.intersect(bar).is_empty()).unwrap_or(places[0])
}

/// The picker of shapes, logical px: the headings at the left, then rows of [`PICKER_ACROSS`] buttons; two rows under each of the
/// first three headings and one under the last, with a gap between the headings.
pub const PICKER_ACROSS: usize = 17;
pub const PICKER_PAD: f32 = 8.0;
pub const PICKER_HEADING: f32 = 76.0;
pub const PICKER_GROUP_GAP: f32 = 8.0;
const PICKER_ROWS: f32 = 7.0;
/// Its buttons, and how small they become on a small monitor.
pub const PICKER_BUTTON: u32 = 32;
const PICKER_BUTTON_LEAST: u32 = 24;

/// The picker's size with buttons of `b`.
pub fn picker_size(b: f32) -> (f32, f32) {
    (2.0 * PICKER_PAD + PICKER_HEADING + PICKER_ACROSS as f32 * b, 2.0 * PICKER_PAD + PICKER_ROWS * b + 3.0 * PICKER_GROUP_GAP)
}

/// The picker beside the bar, and how large its buttons are: as large as keeps it whole on the monitor and clear of the bar; where
/// none does, as large as still fits the monitor.
pub fn picker_rect(bar: &Rect, m: &Monitor) -> (Rect, f32) {
    let s = scale_of(m);
    let at = |b: u32| (panel_rect(bar, m, picker_size(b as f32)), b as f32);
    let fits = |b: u32| {
        let (w, h) = picker_size(b as f32);
        (w * s).round() as i32 <= m.rect.width() && (h * s).round() as i32 <= m.rect.height()
    };
    let sizes = || (PICKER_BUTTON_LEAST..=PICKER_BUTTON).rev();
    sizes()
        .filter(|&b| fits(b))
        .map(at)
        .find(|(r, _)| r.intersect(bar).is_empty())
        .or_else(|| sizes().find(|&b| fits(b)).map(at))
        .unwrap_or_else(|| at(PICKER_BUTTON_LEAST))
}

/// The GIF recording's panel (logical px) and its place: beside the region like the annotation bar (below it, above it, else inside its
/// bottom); it is kept out of the recording, so standing inside the region does no harm.
pub const RECORDER_W: f32 = 380.0;
pub const RECORDER_H: f32 = 56.0;

pub fn recorder_rect(sel: &Rect, m: &Monitor) -> Rect {
    let s = scale_of(m);
    let (w, h, gap) = ((RECORDER_W * s).round() as i32, (RECORDER_H * s).round() as i32, (ANNOT_BAR_GAP * s).round() as i32);
    let w = w.min(m.rect.width());
    let mid = (sel.left + sel.right) / 2;
    let left = (mid - w / 2).clamp(m.rect.left, (m.rect.right - w).max(m.rect.left));
    let below = sel.bottom + gap;
    let above = sel.top - gap - h;
    let top = if below + h <= m.rect.bottom {
        below
    } else if above >= m.rect.top {
        above
    } else {
        (sel.bottom - gap - h).clamp(m.rect.top, (m.rect.bottom - h).max(m.rect.top))
    };
    Rect::new(left, top, left + w, top + h)
}

/// The monitor the toolbar goes to: the one under the pointer when the snip began, else the first (the primary).
pub fn toolbar_monitor(pointer: Option<(i32, i32)>, monitors: &[Monitor]) -> usize {
    pointer.and_then(|p| crate::snip::geom::nearest_monitor(p, monitors)).unwrap_or(0)
}

/// The monitor a finished snip's notice goes to: the one under the middle of the region.
pub fn notice_monitor(region: &Rect, monitors: &[Monitor]) -> usize {
    let mid = ((region.left + region.right) / 2, (region.top + region.bottom) / 2);
    crate::snip::geom::nearest_monitor(mid, monitors).unwrap_or(0)
}

/// A rectangle in a window's logical px: (x, y, width, height).
pub type LRect = (f32, f32, f32, f32);

/// The hole (clear part) cut to the window `(0, 0, w, h)`, or `None` when none of it is inside.
pub fn clip_to(hole: LRect, w: f32, h: f32) -> Option<LRect> {
    let (l, t) = (hole.0.max(0.0), hole.1.max(0.0));
    let (r, b) = ((hole.0 + hole.2).min(w), (hole.1 + hole.3).min(h));
    (r > l && b > t).then_some((l, t, r - l, b - t))
}

/// The dimmed parts of a window of `w` by `h` logical px with the clear `hole` in it: the whole window when there is no hole (or it is
/// outside), else the four strips around it (above, below, left and right of it), none of them empty. They never overlap, so the dim is
/// even and no pixel is darkened twice.
pub fn dim_strips(w: f32, h: f32, hole: Option<LRect>) -> Vec<LRect> {
    let Some((hx, hy, hw, hh)) = hole.and_then(|r| clip_to(r, w, h)) else {
        return vec![(0.0, 0.0, w, h)];
    };
    let mut v = Vec::with_capacity(4);
    if hy > 0.0 {
        v.push((0.0, 0.0, w, hy));
    }
    if hy + hh < h {
        v.push((0.0, hy + hh, w, h - (hy + hh)));
    }
    if hx > 0.0 {
        v.push((0.0, hy, hx, hh));
    }
    if hx + hw < w {
        v.push((hx + hw, hy, w - (hx + hw), hh));
    }
    v
}

/// What the size label says: "1280 × 720".
pub fn size_text(w: i32, h: i32) -> String {
    format!("{w} \u{d7} {h}")
}

/// The width of a label of `chars` characters, logical px (the label is sized from this: text is not measured before it is drawn).
pub fn label_width(chars: usize) -> f32 {
    chars as f32 * 7.6 + 22.0
}

/// The label's height, logical px.
pub const LABEL_H: f32 = 26.0;

// ---------------------------------------------------------------- the notice

/// What became of one snip.
#[derive(Clone, Debug)]
pub struct Outcome {
    /// The picture's size in pixels; `None` when no picture could be made.
    pub size: Option<(u32, u32)>,
    pub copied: Result<Written, String>,
    /// The file the snip was saved to without asking (the setting), or why it was not.
    pub saved: Option<Result<PathBuf, SaveError>>,
    /// The PNG is kept so that `Save` writes the same bytes without making them again.
    pub has_png: bool,
}

/// The first line of the notice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Headline {
    /// "Copied to the clipboard"
    Copied,
    /// "Copied to the clipboard and saved"
    CopiedAndSaved,
    /// "Saved" (the clipboard failed, the file did not)
    SavedOnly,
    /// "Not copied to the clipboard"
    NotCopied,
    /// "The snip could not be taken"
    Failed,
}

pub fn headline(o: &Outcome) -> Headline {
    let copied = o.copied.is_ok();
    let saved = matches!(o.saved, Some(Ok(_)));
    match (o.size.is_some(), copied, saved) {
        (false, ..) => Headline::Failed,
        (true, true, true) => Headline::CopiedAndSaved,
        (true, true, false) => Headline::Copied,
        (true, false, true) => Headline::SavedOnly,
        (true, false, false) => Headline::NotCopied,
    }
}

/// Whether the snip went as asked: copied, and saved if it was to be saved. Only such a snip may end without the notice.
pub fn went_well(o: &Outcome) -> bool {
    o.size.is_some() && o.copied.is_ok() && !matches!(o.saved, Some(Err(_)))
}

/// Whether the notice offers `Save`: there is a picture to write and it has not been written (a snip saved without asking is not
/// offered again).
pub fn offers_save(o: &Outcome) -> bool {
    o.has_png && !matches!(o.saved, Some(Ok(_)))
}


/// Whether the notice goes away now. It stays while the pointer is on it and while a save is going on.
pub fn notice_expired(elapsed_ms: u64, hovered: bool, saving: bool) -> bool {
    !hovered && !saving && elapsed_ms >= NOTICE_MS
}

// ---------------------------------------------------------------- how long an overlay may stand, and when it must go

/// An overlay that is still up after this long is taken away: nothing else ends one that nobody is looking at (the user walked off,
/// the screen was locked behind it).
pub const SESSION_MAX_MS: u64 = 120_000;
/// The same while a snip is being annotated: a text takes minutes to write. (Another program coming to the front still ends it.)
pub const ANNOT_SESSION_MAX_MS: u64 = 600_000;
/// How long the picture may take. The copy of a screen is tens of milliseconds; a call that has not returned after this is stuck.
pub const CAPTURE_MAX_MS: u64 = 10_000;
/// For this long after the overlay appears the foreground window is not yet judged: it is still settling (a key's release, a panel
/// that closes) and what it is at the end of it is the program the user is in.
pub const FOREGROUND_GRACE_MS: u64 = 400;

/// Why an overlay that nobody closed is closed anyway.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndReason {
    /// Another program came to the front (Alt+Tab, a call, a lock screen, a pop-up): the frozen picture would be stale and in the way.
    ForegroundChanged,
    /// A monitor was plugged, unplugged or moved: the pictures no longer fit the screen.
    DisplaysChanged,
    /// [`SESSION_MAX_MS`].
    TimedOut,
}

/// What the running overlay is watched against. Pure: the caller reads the system and feeds the values in.
#[derive(Clone, Copy, Debug)]
pub struct SessionWatch {
    /// The window that was in front when the overlay appeared.
    foreground: isize,
    /// How long the overlay may stand: [`SESSION_MAX_MS`], or [`ANNOT_SESSION_MAX_MS`] once the user is annotating.
    max_ms: u64,
    /// True while the tracked foreground window belongs to rustyfiles itself (e.g. a closing panel or menu).
    baseline_ours: bool,
    /// The screen's shape then (`crate::snip::place::screen_signature`).
    screen: [i32; 5],
}

impl SessionWatch {
    #[cfg(test)]
    pub fn new(foreground: isize, screen: [i32; 5]) -> SessionWatch {
        Self::new_with_ours(foreground, false, screen)
    }

    pub fn new_with_ours(foreground: isize, ours: bool, screen: [i32; 5]) -> SessionWatch {
        SessionWatch { foreground, max_ms: SESSION_MAX_MS, baseline_ours: ours, screen }
    }

    /// The user is annotating (drawing, typing): the overlay may stand longer.
    pub fn annotating(&mut self) {
        self.max_ms = ANNOT_SESSION_MAX_MS;
    }

    /// `foreground_now`: 0 when there is none at this moment (it happens while the foreground changes hands, and is not a change);
    /// `ours`: that window belongs to this process (the overlay's own windows never take the foreground, but if the toolkit gives one
    /// to one of them it is not another program coming in front).
    #[cfg(test)]
    pub fn check(&mut self, elapsed_ms: u64, foreground_now: isize, ours: bool, screen_now: [i32; 5]) -> Option<EndReason> {
        self.check_drag(elapsed_ms, foreground_now, ours, false, screen_now)
    }

    pub fn check_drag(&mut self, elapsed_ms: u64, foreground_now: isize, ours: bool, dragging: bool, screen_now: [i32; 5]) -> Option<EndReason> {
        if screen_now != self.screen {
            return Some(EndReason::DisplaysChanged);
        }
        if elapsed_ms >= self.max_ms {
            return Some(EndReason::TimedOut);
        }
        if foreground_now == 0 || ours {
            return None;
        }
        if elapsed_ms < FOREGROUND_GRACE_MS || self.baseline_ours || dragging {
            self.foreground = foreground_now;
            self.baseline_ours = false;
            return None;
        }
        (foreground_now != self.foreground).then_some(EndReason::ForegroundChanged)
    }
}

/// Whether a `--snip` process has nothing left to do and ends: nothing is being captured, nothing is being copied or saved, no overlay is
/// up and no notice is showing. (A save the user started with `Save` counts as working: closing the notice does not end the process
/// under the write.)
pub fn nothing_left(capturing: bool, working: usize, session: bool, notice: bool) -> bool {
    !capturing && working == 0 && !session && !notice
}

// ---------------------------------------------------------------- Escape

/// Reads Escape's state at a steady rate and reports each PRESS once. An Escape that is already down when the overlay appears (the key
/// that was used to cancel the last one, still held) does not count: it has to be seen up first.
#[derive(Clone, Copy, Debug, Default)]
pub struct EscWatch {
    seen_up: bool,
    was_down: bool,
}

impl EscWatch {
    pub fn feed(&mut self, down: bool) -> bool {
        let pressed = down && self.seen_up && !self.was_down;
        if !down {
            self.seen_up = true;
        }
        self.was_down = down;
        pressed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mon(l: i32, t: i32, r: i32, b: i32, scale: f32) -> Monitor {
        Monitor { rect: Rect::new(l, t, r, b), scale }
    }

    #[test]
    fn the_toolbar_is_centred_at_the_top_in_device_pixels() {
        let r = toolbar_rect(&mon(0, 0, 1920, 1080, 1.0), 420.0);
        assert_eq!((r.width(), r.height()), (420, 52));
        assert_eq!(r.left, (1920 - 420) / 2);
        assert_eq!(r.top, 20);
        // 150 %: everything is 1.5 times larger in device pixels, and the gap too
        let r = toolbar_rect(&mon(-2560, -400, 0, 1040, 1.5), 420.0);
        assert_eq!((r.width(), r.height()), (630, 78));
        assert_eq!(r.top, -400 + 30);
        assert_eq!(r.left, -2560 + (2560 - 630) / 2);
        assert!(r.right <= 0 && r.left >= -2560, "inside its own monitor, which has a negative origin");
    }

    #[test]
    fn the_notice_sits_above_the_bottom_of_the_work_area_and_inside_the_monitor() {
        let m = mon(0, 0, 1920, 1080, 1.0);
        let work = Rect::new(0, 0, 1920, 1040);
        let r = notice_rect(&m, &work);
        assert_eq!((r.width(), r.height()), (440, 60));
        assert_eq!(r.bottom, 1040 - 96);
        assert_eq!(r.left, (1920 - 440) / 2);
        // no work area known: the monitor stands in for it
        assert_eq!(notice_rect(&m, &Rect::default()).bottom, 1080 - 96);
        // a work area that is not on this monitor at all is not believed
        assert_eq!(notice_rect(&m, &Rect::new(5000, 0, 6000, 500)).bottom, 1080 - 96);
        // a very short monitor keeps the notice on it
        let tiny = mon(0, 0, 800, 120, 1.0);
        assert!(notice_rect(&tiny, &tiny.rect).top >= 0);
    }

    #[test]
    fn a_nonsense_scale_is_one() {
        let r = toolbar_rect(&mon(0, 0, 1000, 500, 0.0), 420.0);
        assert_eq!(r.width(), 420);
    }

    #[test]
    fn the_project_button_adds_its_own_width_and_nothing_else() {
        assert_eq!(toolbar_width(130.0, true) - toolbar_width(130.0, false), 185.0);
    }

    #[test]
    fn the_list_of_projects_stands_under_the_toolbar_whole_on_the_monitor() {
        let list = |m: &Monitor, n: usize| {
            let bar = toolbar_rect(m, toolbar_width(130.0, true));
            let r = projects_rect(&bar, m, n);
            assert!(r.top > bar.bottom && r.left >= m.rect.left && r.right <= m.rect.right && r.bottom <= m.rect.bottom, "{r:?} on {m:?}");
            r
        };
        let m = mon(0, 0, 1920, 1080, 1.0);
        let r = list(&m, 2);
        assert_eq!((r.width(), r.height(), r.top), (440, 169, 80));
        let bar = toolbar_rect(&m, toolbar_width(130.0, true));
        assert_eq!(bar.right - r.left, 248 + 164, "at the button's left edge");
        assert_eq!(list(&m, 40).height(), 424, "the rest is scrolled to");
        // left of and above the primary monitor, at 150 %
        let r = list(&mon(-2560, -1440, 0, 0, 1.5), 40);
        assert_eq!((r.width(), r.height(), r.top), (660, 636, -1440 + 120));
        // small: lower, then narrower, than it wants to be
        assert_eq!(list(&mon(0, 0, 1024, 400, 1.0), 40).height(), 400 - 8 - 80);
        assert_eq!(list(&mon(0, 0, 400, 600, 1.0), 3).width(), 384);
    }

    #[test]
    fn the_toolbar_is_as_wide_as_its_parts() {
        assert_eq!(toolbar_width(0.0, false), TOOLBAR_FIXED + 2.0);
        assert_eq!(toolbar_width(130.2, false), TOOLBAR_FIXED + 131.0 + 2.0, "a part pixel is a whole one");
        // longer labels (another language) widen it by just as much
        assert_eq!(toolbar_width(200.0, false) - toolbar_width(130.0, false), 70.0);
    }

    #[test]
    fn the_toolbar_goes_to_the_monitor_under_the_pointer_and_the_notice_to_the_one_with_the_region() {
        let ms = [mon(0, 0, 1920, 1080, 1.0), mon(-1440, -560, 0, 2000, 1.5)];
        assert_eq!(toolbar_monitor(Some((100, 100)), &ms), 0);
        assert_eq!(toolbar_monitor(Some((-100, 100)), &ms), 1);
        assert_eq!(toolbar_monitor(None, &ms), 0);
        assert_eq!(toolbar_monitor(Some((500, 1500)), &ms), 0, "a gap between monitors is the nearest one's");
        assert_eq!(notice_monitor(&Rect::new(-1000, 0, -800, 100), &ms), 1);
        assert_eq!(notice_monitor(&Rect::new(10, 10, 110, 60), &ms), 0);
        // a region across both: the middle decides
        assert_eq!(notice_monitor(&Rect::new(-90, -110, 400, 200), &ms), 0);
    }

    #[test]
    fn with_no_hole_everything_is_dimmed() {
        assert_eq!(dim_strips(100.0, 50.0, None), vec![(0.0, 0.0, 100.0, 50.0)]);
        // a hole wholly outside the window (it is on another monitor) is no hole here
        assert_eq!(dim_strips(100.0, 50.0, Some((200.0, 10.0, 30.0, 30.0))), vec![(0.0, 0.0, 100.0, 50.0)]);
    }

    /// The area covered by the strips plus the hole equals the window, and no two strips overlap.
    fn assert_partition(w: f32, h: f32, hole: LRect) {
        let strips = dim_strips(w, h, Some(hole));
        let clipped = clip_to(hole, w, h);
        let area = |r: &LRect| r.2 * r.3;
        let total: f32 = strips.iter().map(area).sum::<f32>() + clipped.map_or(0.0, |c| area(&c));
        assert!((total - w * h).abs() < 0.01, "{strips:?} + {clipped:?} do not make {w}x{h}");
        for (i, a) in strips.iter().enumerate() {
            assert!(a.2 > 0.0 && a.3 > 0.0, "empty strip {a:?}");
            for b in &strips[i + 1..] {
                let (ox, oy) = ((a.0 + a.2).min(b.0 + b.2) - a.0.max(b.0), (a.1 + a.3).min(b.1 + b.3) - a.1.max(b.1));
                assert!(ox <= 0.0 || oy <= 0.0, "{a:?} overlaps {b:?}");
            }
        }
    }

    #[test]
    fn the_four_strips_and_the_hole_make_the_window_exactly() {
        assert_partition(200.0, 100.0, (50.0, 20.0, 80.0, 40.0));
        // touching an edge or two
        assert_partition(200.0, 100.0, (0.0, 0.0, 80.0, 40.0));
        assert_partition(200.0, 100.0, (120.0, 60.0, 80.0, 40.0));
        // the whole window
        assert_partition(200.0, 100.0, (0.0, 0.0, 200.0, 100.0));
        assert!(dim_strips(200.0, 100.0, Some((0.0, 0.0, 200.0, 100.0))).is_empty(), "a clear window needs no dim");
        // a hole that runs off the window on the left and the top (the drag came from another monitor)
        assert_partition(200.0, 100.0, (-40.0, -10.0, 100.0, 50.0));
        assert_eq!(clip_to((-40.0, -10.0, 100.0, 50.0), 200.0, 100.0), Some((0.0, 0.0, 60.0, 40.0)));
        // and beyond the right and bottom
        assert_partition(200.0, 100.0, (150.0, 80.0, 500.0, 500.0));
    }

    #[test]
    fn the_size_label_reads_width_times_height() {
        assert_eq!(size_text(1280, 720), "1280 \u{d7} 720");
        assert!(label_width(size_text(1280, 720).chars().count()) > label_width(size_text(9, 9).chars().count()));
    }

    fn outcome(size: bool, copied: bool, saved: Option<bool>, png: bool) -> Outcome {
        Outcome {
            size: size.then_some((10, 10)),
            copied: if copied { Ok(Written::All) } else { Err("busy".into()) },
            saved: saved.map(|ok| if ok { Ok(PathBuf::from("x.png")) } else { Err(SaveError::Failed("disk full".into())) }),
            has_png: png,
        }
    }

    #[test]
    fn the_notice_says_what_became_of_the_snip() {
        assert_eq!(headline(&outcome(true, true, None, true)), Headline::Copied);
        assert_eq!(headline(&outcome(true, true, Some(true), true)), Headline::CopiedAndSaved);
        assert_eq!(headline(&outcome(true, true, Some(false), true)), Headline::Copied, "a file that failed to write does not make the copy worse");
        assert_eq!(headline(&outcome(true, false, Some(true), true)), Headline::SavedOnly);
        assert_eq!(headline(&outcome(true, false, None, true)), Headline::NotCopied);
        assert_eq!(headline(&outcome(false, false, None, false)), Headline::Failed);
    }

    #[test]
    fn only_a_snip_that_went_as_asked_may_end_without_the_notice() {
        assert!(went_well(&outcome(true, true, None, true)));
        assert!(went_well(&outcome(true, true, Some(true), true)));
        assert!(!went_well(&outcome(true, true, Some(false), true)), "the save failed");
        assert!(!went_well(&outcome(true, false, Some(true), true)), "the clipboard failed");
        assert!(!went_well(&outcome(false, false, None, false)), "no picture");
    }

    #[test]
    fn save_is_offered_only_while_there_is_a_picture_not_yet_written() {
        assert!(offers_save(&outcome(true, true, None, true)));
        assert!(offers_save(&outcome(true, false, None, true)), "the clipboard failed: the file is still a way to keep it");
        assert!(offers_save(&outcome(true, true, Some(false), true)), "an automatic save that failed can be tried by hand");
        assert!(!offers_save(&outcome(true, true, Some(true), true)), "already saved");
        assert!(!offers_save(&outcome(false, false, None, false)), "no picture");
    }

    #[test]
    fn the_notice_stays_while_pointed_at_or_saving_and_goes_after_its_time() {
        assert!(!notice_expired(NOTICE_MS - 1, false, false));
        assert!(notice_expired(NOTICE_MS, false, false));
        assert!(!notice_expired(NOTICE_MS * 10, true, false));
        assert!(!notice_expired(NOTICE_MS * 10, false, true));
    }

    #[test]
    fn an_overlay_nobody_closed_goes_when_another_program_comes_to_the_front_or_the_screen_changes_or_it_is_too_old() {
        let screen = [0, 0, 2560, 1440, 1];
        let mut w = SessionWatch::new(0x1000, screen);
        // the same program in front, the same screen, a minute in: left alone
        assert_eq!(w.check(60_000, 0x1000, false, screen), None);
        // another program in front (Alt+Tab, a pop-up, a lock screen)
        assert_eq!(w.check(60_000, 0x2000, false, screen), Some(EndReason::ForegroundChanged));
        // no foreground window for a moment while it changes hands is not a change
        assert_eq!(w.check(60_000, 0, false, screen), None);
        // a window of our own in front is not another program
        assert_eq!(w.check(60_000, 0x3000, true, screen), None);
        // a monitor plugged or unplugged
        assert_eq!(w.check(1_000, 0x1000, false, [0, 0, 4480, 1440, 2]), Some(EndReason::DisplaysChanged));
        // too old
        assert_eq!(w.check(SESSION_MAX_MS - 1, 0x1000, false, screen), None);
        assert_eq!(w.check(SESSION_MAX_MS, 0x1000, false, screen), Some(EndReason::TimedOut));
    }

    #[test]
    fn the_foreground_is_not_judged_while_it_is_still_settling() {
        let screen = [0, 0, 1920, 1080, 1];
        // the program in front when the overlay appeared was not yet the one the user is in (a panel was closing)
        let mut w = SessionWatch::new(0x10, screen);
        assert_eq!(w.check(50, 0x20, false, screen), None, "inside the grace time the newer window is taken as the baseline");
        assert_eq!(w.check(FOREGROUND_GRACE_MS - 1, 0x20, false, screen), None);
        assert_eq!(w.check(FOREGROUND_GRACE_MS, 0x20, false, screen), None, "and it is the one to stay with");
        assert_eq!(w.check(FOREGROUND_GRACE_MS + 10, 0x10, false, screen), Some(EndReason::ForegroundChanged));
        // a screen change counts even inside the grace time
        let mut w = SessionWatch::new(0x10, screen);
        assert_eq!(w.check(10, 0x10, false, [0, 0, 1280, 720, 1]), Some(EndReason::DisplaysChanged));
    }

    #[test]
    fn closing_our_panel_or_dragging_does_not_cancel_on_foreground_handoff() {
        let screen = [0, 0, 1920, 1080, 1];
        // started with one of rustyfiles' own panels in front: the first external window after grace becomes the baseline
        let mut w = SessionWatch::new_with_ours(0x10, true, screen);
        assert_eq!(w.check_drag(FOREGROUND_GRACE_MS + 100, 0x20, false, false, screen), None);
        assert_eq!(w.check_drag(FOREGROUND_GRACE_MS + 200, 0x20, false, false, screen), None);
        // a different external window later still cancels when not dragging
        assert_eq!(w.check_drag(FOREGROUND_GRACE_MS + 300, 0x30, false, false, screen), Some(EndReason::ForegroundChanged));
        // an active drag adopts foreground handoffs instead of tearing down the selection
        let mut d = SessionWatch::new(0x10, screen);
        assert_eq!(d.check_drag(FOREGROUND_GRACE_MS + 50, 0x20, false, true, screen), None);
        assert_eq!(d.check_drag(FOREGROUND_GRACE_MS + 100, 0x20, false, false, screen), None);
    }

    #[test]
    fn a_snip_process_does_not_end_under_work_that_is_still_going() {
        assert!(nothing_left(false, 0, false, false));
        assert!(!nothing_left(true, 0, false, false), "the picture is being taken");
        assert!(!nothing_left(false, 1, false, false), "a copy or a Save is writing: closing the notice must not end the process under it");
        assert!(!nothing_left(false, 0, true, false), "the overlay is up");
        assert!(!nothing_left(false, 0, false, true), "the notice is up");
    }

    #[test]
    fn escape_counts_once_per_press_and_never_for_a_key_already_down() {
        let mut e = EscWatch::default();
        // held from before the overlay appeared
        assert!(!e.feed(true));
        assert!(!e.feed(true));
        assert!(!e.feed(false));
        assert!(e.feed(true), "a fresh press");
        assert!(!e.feed(true), "still down: not another press");
        assert!(!e.feed(false));
        assert!(e.feed(true));
        // never down: never reported
        let mut idle = EscWatch::default();
        assert!(!idle.feed(false) && !idle.feed(false));
    }

    #[test]
    fn the_annotation_bar_goes_under_the_snip_then_above_then_inside() {
        let m = Monitor { rect: Rect::new(0, 0, 1920, 1080), scale: 1.0 };
        let w = ANNOT_BAR_W as i32;
        let h = ANNOT_BAR_H as i32;
        // room below: under it, centred on it
        let r = annot_bar_rect(&Rect::new(800, 200, 1000, 400), &m);
        assert_eq!((r.left, r.top), (900 - w / 2, 412));
        assert_eq!((r.width(), r.height()), (w, h));
        // a snip at the left edge: the bar is kept on the monitor
        assert_eq!(annot_bar_rect(&Rect::new(0, 200, 100, 300), &m).left, 0);
        assert_eq!(annot_bar_rect(&Rect::new(1820, 200, 1920, 300), &m).right, 1920);
        // no room below: above
        let r = annot_bar_rect(&Rect::new(800, 600, 1000, 1070), &m);
        assert_eq!(r.top, 600 - 12 - h);
        // the whole screen: inside, at the bottom
        let r = annot_bar_rect(&Rect::new(0, 0, 1920, 1080), &m);
        assert_eq!(r.bottom, 1080 - 12);
        // on a 150 % monitor with a negative origin the sizes are device pixels
        let m2 = Monitor { rect: Rect::new(-2880, 0, 0, 1620), scale: 1.5 };
        let r = annot_bar_rect(&Rect::new(-2000, 100, -1800, 300), &m2);
        assert_eq!(r.width(), (ANNOT_BAR_W * 1.5) as i32);
        assert_eq!(r.top, 300 + 18);
        assert!(r.left >= -2880 && r.right <= 0);
    }

    #[test]
    fn the_line_options_stand_whole_beside_the_bar_wherever_it_is() {
        let m = Monitor { rect: Rect::new(0, 0, 1920, 1080), scale: 1.0 };
        let (w, h) = (LINE_PANEL_W as i32, LINE_PANEL_H as i32);
        let place = |sel: Rect, m: &Monitor| {
            let bar = annot_bar_rect(&sel, m);
            let r = panel_rect(&bar, m, (LINE_PANEL_W, LINE_PANEL_H));
            assert!(r.intersect(&bar).is_empty() && r.intersect(&m.rect) == r, "{r:?} beside {bar:?}");
            (bar, r)
        };
        let (bar, r) = place(Rect::new(800, 200, 1000, 400), &m);
        assert_eq!((r.right, r.top, r.width(), r.height()), (bar.right, bar.bottom + 8, w, h), "the bar is below the snip");
        let (bar, r) = place(Rect::new(800, 600, 1000, 1070), &m);
        assert_eq!(r.top, bar.bottom + 8, "the bar is above the snip");
        let (bar, r) = place(Rect::new(0, 0, 1920, 1080), &m);
        assert_eq!(r.bottom, bar.top - 8, "the bar is inside the snip");
        place(Rect::new(0, 900, 60, 940), &m);
        place(Rect::new(1860, 20, 1920, 60), &m);
        let m2 = Monitor { rect: Rect::new(-2880, 0, 0, 1620), scale: 1.5 };
        let (_, r) = place(Rect::new(-2000, 100, -1800, 300), &m2);
        assert_eq!(r.width(), (LINE_PANEL_W * 1.5) as i32);
        place(Rect::new(-2880, 0, 0, 1620), &m2);
        // a monitor with no room above or below: beside it
        place(Rect::new(0, 0, 1920, 200), &Monitor { rect: Rect::new(0, 0, 1920, 200), scale: 1.0 });
    }

    #[test]
    fn the_rectangle_options_stand_whole_beside_the_bar_too() {
        for m in [Monitor { rect: Rect::new(0, 0, 1920, 1080), scale: 1.0 }, Monitor { rect: Rect::new(-2880, 0, 0, 1620), scale: 1.5 }] {
            let r = m.rect;
            for sel in [Rect::new(r.left + 800, 200, r.left + 1000, 400), Rect::new(r.left + 800, 600, r.left + 1000, r.bottom - 10), r, Rect::new(r.left, r.bottom - 80, r.left + 60, r.bottom - 40)] {
                let bar = annot_bar_rect(&sel, &m);
                let panel = panel_rect(&bar, &m, (BOX_PANEL_W, BOX_PANEL_H));
                assert!(panel.intersect(&bar).is_empty() && panel.intersect(&m.rect) == panel, "{panel:?} beside {bar:?}");
                assert_eq!((panel.width(), panel.height()), ((BOX_PANEL_W * m.scale).round() as i32, (BOX_PANEL_H * m.scale).round() as i32));
            }
        }
    }

    #[test]
    fn the_picker_stands_whole_and_clear_of_the_bar() {
        // 1280 x 720, 1920 x 1080 at 200 % (960 x 540 logical) and 4K at 150 %
        for (w, h, scale) in [(1280, 720, 1.0), (1920, 1080, 2.0), (3840, 2160, 1.5)] {
            let m = Monitor { rect: Rect::new(0, 0, w, h), scale };
            let bar_h = (ANNOT_BAR_H * scale).round() as i32;
            // a bar at the top, in the middle and at the bottom of the monitor
            for top in [0, (h - bar_h) / 2, h - bar_h] {
                let width = ((ANNOT_BAR_W * scale).round() as i32).min(w);
                let bar = Rect::new((w - width) / 2, top, (w + width) / 2, top + bar_h);
                let (r, b) = picker_rect(&bar, &m);
                assert_eq!(r.intersect(&m.rect), r, "{w}x{h} at {scale}, bar at {top}: whole");
                assert!((24.0..=32.0).contains(&b));
                assert!(r.intersect(&bar).is_empty(), "{w}x{h} at {scale}, bar at {top}: {r:?} over {bar:?}");
                // (on the small screen with the bar in the middle, only smaller buttons fit beside it)
                let shrinks = scale == 2.0 && top == (h - bar_h) / 2;
                assert_eq!(b < 32.0, shrinks, "{w}x{h} at {scale}, bar at {top}: {b}");
            }
        }
    }

    #[test]
    fn a_loupe_takes_the_first_corner_with_room_that_the_bar_does_not_cover() {
        let window = (1000.0, 800.0);
        let none = (0.0, 0.0, 0.0, 0.0);
        assert_eq!(beside((100.0, 100.0), 200.0, 20.0, window, none), (120.0, 120.0));
        assert_eq!(beside((100.0, 700.0), 200.0, 20.0, window, none), (120.0, 480.0), "no room below");
        assert_eq!(beside((900.0, 100.0), 200.0, 20.0, window, none), (680.0, 120.0), "no room to the right");
        // above a bar at the top, where no corner is free: under the bar, on the screen
        let bar = (300.0, 20.0, 700.0, 70.0);
        assert_eq!(beside((400.0, 5.0), 200.0, 20.0, window, bar), (420.0, 90.0));
        assert_eq!(beside((995.0, 5.0), 200.0, 20.0, window, bar), (775.0, 25.0), "right of the bar: left of the pointer");
        assert_eq!(beside((310.0, 300.0), 200.0, 20.0, window, (300.0, 320.0, 700.0, 370.0)), (330.0, 80.0), "the bar is below: above it");
    }
    #[test]
    fn the_text_strip_and_its_card_are_whole_on_the_monitor_and_clear_of_the_bar_and_each_other() {
        // 100 % and 1920 x 1080 at 200 %
        for m in [mon(0, 0, 1920, 1080, 1.0), mon(0, 0, 1920, 1080, 2.0), mon(-1920, 0, 0, 1080, 1.0)] {
            let s = m.scale;
            let r = m.rect;
            let bar = annot_bar_rect(&Rect::new(r.left + 100, 100, r.right - 100, 700), &m);
            let half = (TEXT_STRIP_W * s / 2.0) as i32;
            let spots = [(r.left, 0), (r.right - 1, 0), (r.left, 1079), (r.right - 1, 1079), (r.left + 960, 0), (r.left + 960, 1079), (r.left + 960, 500), ((bar.left + bar.right) / 2, bar.top - 40), ((bar.left + bar.right) / 2, bar.bottom + 4)];
            for (x, y) in spots {
                let text = Rect::new(x - half, y - 20, x + half, y + 20);
                let strip = strip_rect(&text, &m, &bar, TEXT_STRIP_W);
                let card = card_rect(&strip, &m, &bar, (TEXT_CARD_W, TEXT_CARD_H));
                for (what, p) in [("strip", strip), ("card", card)] {
                    assert!(p.left >= r.left && p.right <= r.right && p.top >= r.top && p.bottom <= r.bottom, "{what} at {x},{y} scale {s}: {p:?}");
                    assert!(p.intersect(&bar).is_empty(), "{what} under the bar at {x},{y} scale {s}: {p:?}");
                }
                assert!(strip.intersect(&card).is_empty(), "at {x},{y} scale {s}: {strip:?} {card:?}");
                // (there is room above or below a line this low, so the strip does not cover it)
                assert!(strip.intersect(&text).is_empty() || !bar.intersect(&text).is_empty(), "at {x},{y} scale {s}: {strip:?}");
            }
        }
        // at the top edge the strip stands below
        let m = mon(0, 0, 1920, 1080, 1.0);
        assert!(strip_rect(&Rect::new(500, 5, 800, 40), &m, &Rect::new(0, 900, 10, 910), TEXT_STRIP_W).top >= 40);
    }

    #[test]
    fn the_style_strip_goes_above_below_or_over_the_text_and_stays_on_the_monitor() {
        let m = Monitor { rect: Rect::new(0, 0, 1920, 1080), scale: 1.0 };
        let away = Rect::new(0, 900, 10, 910);
        let strip = |text: Rect, bar: Rect| strip_rect(&text, &m, &bar, 266.0);
        assert_eq!(strip(Rect::new(500, 300, 700, 330), away), Rect::new(500, 262, 766, 294), "above");
        assert_eq!(strip(Rect::new(500, 10, 700, 40), away).top, 46, "below at the top edge");
        assert_eq!(strip(Rect::new(1900, 300, 1915, 330), away).right, 1920);
        assert_eq!(strip(Rect::new(-40, 300, 60, 330), away).left, 0);
        assert_eq!(strip(Rect::new(500, 300, 700, 330), Rect::new(400, 200, 1100, 290)).top, 336, "the bar is above");
        let full = Rect::new(500, 5, 700, 1075);
        assert_eq!(strip(full, away).top, 5, "no room on either side");
        let r = strip(full, Rect::new(400, 0, 1100, 88));
        assert!(r.top >= 88 && r.bottom <= 1080, "{r:?}");
    }

}

//! A way to drive the overlay without a keyboard or a mouse, for the tests of a DEBUG build only (nothing of this exists in a release
//! build). The overlay never takes the foreground, so no key or click may be sent to it from outside: instead `HYPERSNIP_TEST` lists
//! steps the overlay carries out itself, one every 1.2 seconds after a first pause, through the same functions a key or a click calls:
//!
//! `point=X,Y` (the pointer moves there, virtual-screen pixels), `tab`, `full`, `take=L,T,R,B` (the region is taken as it is: no
//! annotating), `select=L,T,R,B` (the region is chosen and the annotation phase begins, as a drag does), `cancel`, `wait` (nothing), `gif` (the GIF switch: a `select` then records),
//! `mode=region|window|screen` (the toolbar's mode buttons), `projects` (its project button: opens the list, or closes it),
//! `project=NAME` (chosen in the list; without a name "No project").
//! Once annotating: `tool=arrow|line|rect|ellipse|text|pencil|marker|number|censor|lens|eraser|spotlight|crop|picker|select|area|fill`, `drag=X1,Y1,X2,Y2`
//! (a press, a move and a release; a fifth number 1 holds Shift), `click=X,Y`, `type=TEXT` (typed into the text being edited),
//! `colour=R,G,B`, `size=0|1|2`, `censor=pixelate|blur|solid`, and the keys by name: `undo`, `redo`, `delete`, `esc`, `enter`
//! (the default action), `finish` (ends the typing), `backspace`, `newline`, `copy`, `save`, `copy_piece`, `cut`, `paste`, `text_copy`, `text_cut`, `text_paste`, `select_all`, `nudge=DX,DY`, `zoom=X,Y,N` (the wheel),
//! `caret=left|right|wordleft|wordright|up|down|home|end|start|finish` (with `,shift` to select), `style=bold|italic|strike|code|h1|h2|h3|bullet`,
//! `background` (the bar's switch), `press=X,Y` (a left click sent through the overlay window itself, so that what lies over the
//! picture, the style strip, gets it), `right=X,Y` (the same with the right button), `state` (writes the typed text, the selection, the box and the lit buttons to the log),
//! `line_options` (the bar's button), `route=straight|elbow|curved`, `dash=solid|dashed|dotted`,
//! `start=` and `end=none|arrow|open|triangle|diamond|hollow_diamond|circle|bar` (the line options),
//! `box_options` (the bar's button of the rectangle options), `border=solid|dashed|dotted`, `corners=none|small|large`,
//! `pattern=none|hachure|solid|zigzag|cross|dots|sunburst|dashed|zigzag_line` (the fill), `paint=same|R,G,B` (the fill colour),
//! `opacity=N`, `ground=none|R,G,B` (the background colour), `layer=back|backward|forward|front`,
//! `picker` (the Shapes tool's button), `shape=ID` (a shape chosen in the picker, by its id in `shapes.rs`), `tip=X,Y` (drags the
//! selected call-out's tip there), `angle=DEGREES` (drags the selected rectangle's rotation handle there),
//! `keep` (Shift+K), `buffer` (K), `insert=N` and `unkeep=N` (the Nth picture of the buffer's panel, from 1, is inserted or removed);
//! with a piece selected `border=none|solid|dashed|dotted` and `opacity=N` are its, `shadow=on|off` too, and
//! `corner=nw|ne|se|sw,X,Y` drags one of its corners there and `edge=n|e|s|w,X,Y` one of its sides; `cropmode` is the strip's "Crop" button, in which both crop and `drag=` slides,
//! `side=above|on|below`, `place=left|centre|right`, `turn=on|off` (the strip at the selected line's text, whose `font=` and
//! `text_size=` are the ones below), `text_card` (its button of font and size),
//! `halign=left|centre|right`, `valign=top|middle|bottom`, `text_size=s|m|l|xl`, `font=normal|hand|code|serif` (the rectangle's
//! text), `double=X,Y` (a double click), `width=X` (drags the selected text's width grip to X). Pixel coordinates are the virtual screen's.
//! Steps are separated by `;`; one runs every 1.2 seconds (`HYPERSNIP_TEST_STEP_MS` changes it).
//! A scripted run does not take the annotation keys from the keyboard (it is driven by its steps, and the person at the keyboard
//! keeps typing); the key hook's own decisions are tested as pure code. `HYPERSNIP_TEST_OUT=<file>` makes the finished picture be written to that file, so a run can be checked pixel by pixel. `HYPERSNIP_TEST_NOCLIP=1` swaps the clipboard for one that takes everything and keeps nothing, so a test
//! run does not touch the user's own clipboard.

use std::time::Duration;

use crate::annot::boxed::{BoxChoice, Pattern, TextSize};
use crate::annot::text_layout::{Align, TextFont};
use crate::annot::input::{Command, Move};
use crate::annot::line::{Choice, Dash, End, LabelChoice, Place, Route, Side};
use crate::annot::markup::{Button, LineKind, Mark};
use crate::annot::model::{CensorMode, Color, Handle, Layer, PieceChoice, Tool};
use crate::annot::shapes::{Entry, entry_named};
use crate::rect::Rect;
use crate::snip::model::Mode;

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Point(i32, i32),
    Tab,
    /// The arrow keys while the region is being chosen, as one sum of steps.
    Arrows(i32, i32),
    Full,
    /// The wheel at a screen point, this many notches (0: not zoomed).
    Zoom((i32, i32), i8),
    Take(Rect),
    Select(Rect),
    Cancel,
    Wait,
    Tool(Tool),
    Drag { from: (i32, i32), to: (i32, i32), shift: bool },
    Click((i32, i32)),
    Type(String),
    Command(Command),
    Colour(Color),
    Size(usize),
    Censor(CensorMode),
    /// The toolbar's GIF switch.
    Gif,
    ConnectSteps(bool),
    Pin,
    Ocr,
    Style(Button),
    Background,
    Press((i32, i32)),
    RightPress((i32, i32)),
    /// The bar's button of the line options.
    LineOptions,
    Line(Choice),
    /// The bar's button of the rectangle options.
    BoxOptions,
    /// The Shapes tool's button.
    Picker,
    /// A shape of the picker.
    Shape(&'static Entry),
    /// The selected call-out's tip is dragged here.
    Tip((i32, i32)),
    Box(BoxChoice),
    /// A choice of the strip at a line's text.
    Label(LabelChoice),
    /// The strip's button of font and size.
    TextCard,
    Layer(Layer),
    /// The selected rectangle is turned to this many degrees.
    Angle(i32),
    /// A double click.
    Double((i32, i32)),
    State,
    /// The selected text's width grip is dragged to this screen x.
    Width(i32),
    Piece(PieceChoice),
    /// The strip's "Crop" button.
    CropPiece,
    /// A corner of the selected piece is dragged here.
    Corner(Handle, (i32, i32)),
    /// The Nth picture of the buffer, from 1.
    Insert(usize),
    Unkeep(usize),
    Mode(Mode),
    /// The toolbar's project button.
    Projects,
    /// A project of the list, by its name; empty is "No project".
    Project(String),
}

fn move_named(n: &str) -> Option<Move> {
    Some(match n {
        "left" => Move::Left,
        "right" => Move::Right,
        "wordleft" => Move::WordLeft,
        "wordright" => Move::WordRight,
        "up" => Move::Up,
        "down" => Move::Down,
        "home" => Move::LineStart,
        "end" => Move::LineEnd,
        "start" => Move::TextStart,
        "finish" => Move::TextEnd,
        _ => return None,
    })
}

fn button_named(n: &str) -> Option<Button> {
    Some(match n {
        "bold" => Button::Mark(Mark::Bold),
        "italic" => Button::Mark(Mark::Italic),
        "strike" => Button::Mark(Mark::Strike),
        "code" => Button::Mark(Mark::Code),
        "h1" => Button::Block(LineKind::Header(1)),
        "h2" => Button::Block(LineKind::Header(2)),
        "h3" => Button::Block(LineKind::Header(3)),
        "bullet" => Button::Block(LineKind::Bullet),
        _ => return None,
    })
}

fn end_named(n: &str) -> Option<End> {
    Some(match n {
        "none" => End::None,
        "arrow" => End::Arrow,
        "open" => End::OpenArrow,
        "triangle" => End::Triangle,
        "diamond" => End::Diamond,
        "hollow_diamond" => End::HollowDiamond,
        "circle" => End::Circle,
        "bar" => End::Bar,
        _ => return None,
    })
}

fn line_choice_named(what: &str, n: &str) -> Option<Choice> {
    Some(match (what, n) {
        ("route", "straight") => Choice::Route(Route::Straight),
        ("route", "elbow") => Choice::Route(Route::Elbow),
        ("route", "curved") => Choice::Route(Route::Curved),
        ("dash", "solid") => Choice::Dash(Dash::Solid),
        ("dash", "dashed") => Choice::Dash(Dash::Dashed),
        ("dash", "dotted") => Choice::Dash(Dash::Dotted),
        ("start", n) => Choice::Start(end_named(n)?),
        ("end", n) => Choice::End(end_named(n)?),
        _ => return None,
    })
}

fn box_choice_named(what: &str, n: &str) -> Option<BoxChoice> {
    let pattern = |p| Some(BoxChoice::Pattern(p));
    match (what, n) {
        ("border", "solid") => Some(BoxChoice::Dash(Dash::Solid)),
        ("border", "dashed") => Some(BoxChoice::Dash(Dash::Dashed)),
        ("border", "dotted") => Some(BoxChoice::Dash(Dash::Dotted)),
        ("corners", "none") => Some(BoxChoice::Corners(0)),
        ("corners", "small") => Some(BoxChoice::Corners(1)),
        ("corners", "large") => Some(BoxChoice::Corners(2)),
        ("pattern", "none") => pattern(None),
        ("pattern", "hachure") => pattern(Some(Pattern::Hachure)),
        ("pattern", "solid") => pattern(Some(Pattern::Solid)),
        ("pattern", "zigzag") => pattern(Some(Pattern::Zigzag)),
        ("pattern", "cross") => pattern(Some(Pattern::CrossHatch)),
        ("pattern", "dots") => pattern(Some(Pattern::Dots)),
        ("pattern", "sunburst") => pattern(Some(Pattern::Sunburst)),
        ("pattern", "dashed") => pattern(Some(Pattern::Dashed)),
        ("pattern", "zigzag_line") => pattern(Some(Pattern::ZigzagLine)),
        ("paint", "same") => Some(BoxChoice::Paint(None)),
        ("paint", n) => {
            let v: Vec<u8> = n.split(',').filter_map(|n| n.trim().parse().ok()).collect();
            if let [r, g, b] = v[..] { Some(BoxChoice::Paint(Some(Color(r, g, b)))) } else { None }
        }
        ("opacity", n) => n.parse().ok().map(BoxChoice::Opacity),
        ("ground", "none") => Some(BoxChoice::Ground(None)),
        ("ground", n) => {
            let v: Vec<u8> = n.split(',').filter_map(|n| n.trim().parse().ok()).collect();
            if let [r, g, b] = v[..] { Some(BoxChoice::Ground(Some(Color(r, g, b)))) } else { None }
        }
        ("halign", "left") => Some(BoxChoice::Across(Align::Start)),
        ("halign", "centre") => Some(BoxChoice::Across(Align::Middle)),
        ("halign", "right") => Some(BoxChoice::Across(Align::End)),
        ("valign", "top") => Some(BoxChoice::Down(Align::Start)),
        ("valign", "middle") => Some(BoxChoice::Down(Align::Middle)),
        ("valign", "bottom") => Some(BoxChoice::Down(Align::End)),
        ("text_size", "s") => Some(BoxChoice::Size(TextSize::S)),
        ("text_size", "m") => Some(BoxChoice::Size(TextSize::M)),
        ("text_size", "l") => Some(BoxChoice::Size(TextSize::L)),
        ("text_size", "xl") => Some(BoxChoice::Size(TextSize::XL)),
        ("font", "normal") => Some(BoxChoice::Font(TextFont::Normal)),
        ("font", "hand") => Some(BoxChoice::Font(TextFont::Hand)),
        ("font", "code") => Some(BoxChoice::Font(TextFont::Code)),
        ("font", "serif") => Some(BoxChoice::Font(TextFont::Serif)),
        _ => None,
    }
}

fn label_choice_named(what: &str, n: &str) -> Option<LabelChoice> {
    Some(match (what, n) {
        ("side", "above") => LabelChoice::Side(Side::Above),
        ("side", "on") => LabelChoice::Side(Side::On),
        ("side", "below") => LabelChoice::Side(Side::Below),
        ("place", "left") => LabelChoice::Place(Place::Left),
        ("place", "centre") => LabelChoice::Place(Place::Centre),
        ("place", "right") => LabelChoice::Place(Place::Right),
        ("turn", "on") => LabelChoice::Turn(true),
        ("turn", "off") => LabelChoice::Turn(false),
        _ => return None,
    })
}

fn layer_named(n: &str) -> Option<Layer> {
    Some(match n {
        "back" => Layer::Back,
        "backward" => Layer::Backward,
        "forward" => Layer::Forward,
        "front" => Layer::Front,
        _ => return None,
    })
}

fn tool_named(n: &str) -> Option<Tool> {
    Some(match n {
        "select" => Tool::Select,
        "area" => Tool::Area,
        "eraser" => Tool::Eraser,
        "lens" => Tool::Lens,
        "arrow" => Tool::Arrow,
        "line" => Tool::Line,
        "rect" => Tool::Rect,
        "ellipse" => Tool::Ellipse,
        "shape" => Tool::Shape,
        "text" => Tool::Text,
        "pencil" => Tool::Pencil,
        "marker" => Tool::Marker,
        "number" => Tool::Number,
        "censor" => Tool::Censor,
        "spotlight" => Tool::Spotlight,
        "crop" => Tool::Crop,
        "picker" => Tool::Picker,
        "fill" => Tool::Fill,
        _ => return None,
    })
}

pub fn parse(text: &str) -> Vec<Step> {
    let nums = |s: &str| -> Vec<i32> { s.split(',').filter_map(|n| n.trim().parse().ok()).collect() };
    text.split(';')
        .filter_map(|raw| {
            let raw = raw.trim();
            let (name, arg) = raw.split_once('=').unwrap_or((raw, ""));
            match (name, nums(arg).as_slice()) {
                ("zoom", [x, y, n]) => Some(Step::Zoom((*x, *y), (*n).clamp(-12, 12) as i8)),
                ("point", [x, y]) => Some(Step::Point(*x, *y)),
                ("take", [l, t, r, b]) => Some(Step::Take(Rect::new(*l, *t, *r, *b))),
                ("select", [l, t, r, b]) => Some(Step::Select(Rect::new(*l, *t, *r, *b))),
                ("tab", _) => Some(Step::Tab),
                ("full", _) => Some(Step::Full),
                ("cancel", _) => Some(Step::Cancel),
                ("wait", _) => Some(Step::Wait),
                ("gif", _) => Some(Step::Gif),
                ("mode", _) => match arg.trim() {
                    "region" => Some(Step::Mode(Mode::Region)),
                    "window" => Some(Step::Mode(Mode::Window)),
                    "screen" => Some(Step::Mode(Mode::Screen)),
                    _ => None,
                },
                ("projects", _) => Some(Step::Projects),
                ("project", _) => Some(Step::Project(arg.trim().to_string())),
                ("tool", _) => tool_named(arg.trim()).map(Step::Tool),
                ("drag", [a, b, c, d]) => Some(Step::Drag { from: (*a, *b), to: (*c, *d), shift: false }),
                ("drag", [a, b, c, d, e]) => Some(Step::Drag { from: (*a, *b), to: (*c, *d), shift: *e != 0 }),
                ("click", [x, y]) => Some(Step::Click((*x, *y))),
                // (the text is the raw argument: it may hold commas and spaces)
                ("type", _) => Some(Step::Type(arg.to_string())),
                ("colour" | "color", [r, g, b]) => Some(Step::Colour(Color(*r as u8, *g as u8, *b as u8))),
                ("size", [n]) => Some(Step::Size((*n).clamp(0, 2) as usize)),
                ("censor", _) => match arg.trim() {
                    "pixelate" => Some(Step::Censor(CensorMode::Pixelate)),
                    "blur" => Some(Step::Censor(CensorMode::Blur)),
                    "solid" => Some(Step::Censor(CensorMode::Solid)),
                    _ => None,
                },
                ("connect_steps", [n]) => Some(Step::ConnectSteps(*n != 0)),
                ("undo", _) => Some(Step::Command(Command::Undo)),
                ("redo", _) => Some(Step::Command(Command::Redo)),
                ("delete", _) => Some(Step::Command(Command::Delete)),
                ("esc", _) => Some(Step::Command(Command::Escape)),
                ("enter", _) => Some(Step::Command(Command::Default)),
                ("finish", _) => Some(Step::Command(Command::FinishText)),
                ("backspace", _) => Some(Step::Command(Command::Backspace)),
                ("newline", _) => Some(Step::Command(Command::Newline)),
                ("copy", _) => Some(Step::Command(Command::Copy)),
                ("copy_piece", _) => Some(Step::Command(Command::CopyPiece)),
                ("cut", _) => Some(Step::Command(Command::Cut)),
                ("paste", _) => Some(Step::Command(Command::Paste)),
                ("text_copy", _) => Some(Step::Command(Command::TextCopy)),
                ("text_cut", _) => Some(Step::Command(Command::TextCut)),
                ("text_paste", _) => Some(Step::Command(Command::TextPaste)),
                ("select_all", _) => Some(Step::Command(Command::SelectAll)),
                ("nudge", _) => match nums(arg).as_slice() {
                    [x, y] => Some(Step::Command(Command::Nudge(*x, *y))),
                    _ => None,
                },
                ("arrows", _) => match nums(arg).as_slice() {
                    [x, y] => Some(Step::Arrows(*x, *y)),
                    _ => None,
                },
                ("save", _) => Some(Step::Command(Command::Save)),
                ("pin", _) => Some(Step::Pin),
                ("ocr", _) => Some(Step::Ocr),
                ("caret", _) => {
                    let (to, shift) = arg.split_once(',').map_or((arg, false), |(to, s)| (to, s.trim() == "shift"));
                    move_named(to.trim()).map(|m| Step::Command(Command::Caret(m, shift)))
                }
                ("style", _) => button_named(arg.trim()).map(Step::Style),
                ("background", _) => Some(Step::Background),
                ("press", [x, y]) => Some(Step::Press((*x, *y))),
                ("right", [x, y]) => Some(Step::RightPress((*x, *y))),
                ("line_options", _) => Some(Step::LineOptions),
                ("side" | "place" | "turn", _) => label_choice_named(name, arg.trim()).map(Step::Label),
                ("text_card", _) => Some(Step::TextCard),
                ("route" | "dash" | "start" | "end", _) => line_choice_named(name, arg.trim()).map(Step::Line),
                ("state", _) => Some(Step::State),
                ("box_options", _) => Some(Step::BoxOptions),
                ("picker", _) => Some(Step::Picker),
                ("shape", _) => entry_named(arg.trim()).map(Step::Shape),
                ("tip", [x, y]) => Some(Step::Tip((*x, *y))),
                ("double", [x, y]) => Some(Step::Double((*x, *y))),
                ("border", _) if arg.trim() == "none" => Some(Step::Piece(PieceChoice::Border(None))),
                ("border" | "corners" | "pattern" | "paint" | "ground" | "opacity" | "halign" | "valign" | "text_size" | "font", _) => box_choice_named(name, arg.trim()).map(Step::Box),
                ("layer", _) => layer_named(arg.trim()).map(Step::Layer),
                ("angle", [d]) => Some(Step::Angle(*d)),
                ("cropmode", _) => Some(Step::CropPiece),
                ("keep", _) => Some(Step::Command(Command::SaveToBuffer)),
                ("buffer", _) => Some(Step::Command(Command::Buffer)),
                ("insert", [n]) => usize::try_from(*n).ok().map(Step::Insert),
                ("unkeep", [n]) => usize::try_from(*n).ok().map(Step::Unkeep),
                ("shadow", _) => match arg.trim() {
                    "on" => Some(Step::Piece(PieceChoice::Shadow(true))),
                    "off" => Some(Step::Piece(PieceChoice::Shadow(false))),
                    _ => None,
                },
                ("corner" | "edge", _) => {
                    let (which, at) = arg.split_once(',')?;
                    let h = match which.trim() {
                        "nw" => Handle::NW,
                        "ne" => Handle::NE,
                        "se" => Handle::SE,
                        "sw" => Handle::SW,
                        "n" => Handle::N,
                        "e" => Handle::E,
                        "s" => Handle::S,
                        "w" => Handle::W,
                        _ => return None,
                    };
                    match nums(at).as_slice() {
                        [x, y] => Some(Step::Corner(h, (*x, *y))),
                        _ => None,
                    }
                }
                ("width", [x]) => Some(Step::Width(*x)),
                _ => None,
            }
        })
        .collect()
}

/// Whether the clipboard is to be left alone.
pub fn no_clipboard() -> bool {
    std::env::var_os("HYPERSNIP_TEST_NOCLIP").is_some_and(|v| v == "1")
}

/// Starts the steps of `HYPERSNIP_TEST` for the overlay that has just come up (nothing without the variable).
pub fn run(cx: &mut gpui_kit::App) {
    let steps = std::env::var("HYPERSNIP_TEST").map(|t| parse(&t)).unwrap_or_default();
    if steps.is_empty() {
        return;
    }
    cx.spawn(async move |cx| {
        let every = std::env::var("HYPERSNIP_TEST_STEP_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(1200u64);
        cx.background_executor().timer(Duration::from_millis(1500)).await;
        for step in steps {
            cx.update(|cx| crate::shot::test_step(step, cx));
            cx.background_executor().timer(Duration::from_millis(every)).await;
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_project_steps_are_read() {
        assert_eq!(parse("mode=window;mode=nope;right=1,2;projects;project=Web shop, 2;project="), vec![Step::Mode(Mode::Window), Step::RightPress((1, 2)), Step::Projects, Step::Project("Web shop, 2".into()), Step::Project(String::new())]);
    }

    #[test]
    fn the_piece_and_buffer_steps_are_read() {
        assert_eq!(
            parse("keep;cropmode;buffer;insert=2;unkeep=1;shadow=on;border=none;corner=se,4,5;corner=up,1,2;edge=w,6,7"),
            vec![
                Step::Command(Command::SaveToBuffer),
                Step::CropPiece,
                Step::Command(Command::Buffer),
                Step::Insert(2),
                Step::Unkeep(1),
                Step::Piece(PieceChoice::Shadow(true)),
                Step::Piece(PieceChoice::Border(None)),
                Step::Corner(Handle::SE, (4, 5)),
                Step::Corner(Handle::W, (6, 7)),
            ]
        );
    }

    #[test]
    fn the_shape_steps_are_read() {
        assert_eq!(
            parse("tool=shape;picker;shape=hexagon;shape=nothing;ground=1,2,3;ground=none;tip=4,5"),
            vec![
                Step::Tool(Tool::Shape),
                Step::Picker,
                Step::Shape(entry_named("hexagon").unwrap()),
                Step::Box(BoxChoice::Ground(Some(Color(1, 2, 3)))),
                Step::Box(BoxChoice::Ground(None)),
                Step::Tip((4, 5)),
            ]
        );
    }

    #[test]
    fn the_steps_of_a_lines_text_are_read() {
        assert_eq!(
            parse("side=on;place=right;turn=on;text_card;side=nope"),
            vec![Step::Label(LabelChoice::Side(Side::On)), Step::Label(LabelChoice::Place(Place::Right)), Step::Label(LabelChoice::Turn(true)), Step::TextCard]
        );
    }

    #[test]
    fn the_rectangle_steps_are_read() {
        assert_eq!(
            parse("double=5,6;font=serif;text_size=xl;halign=right;valign=top;box_options;border=dashed;corners=large;pattern=zigzag_line;paint=1,2,3;paint=same;opacity=50;layer=back;angle=30;pattern=nope"),
            vec![
                Step::Double((5, 6)),
                Step::Box(BoxChoice::Font(TextFont::Serif)),
                Step::Box(BoxChoice::Size(TextSize::XL)),
                Step::Box(BoxChoice::Across(Align::End)),
                Step::Box(BoxChoice::Down(Align::Start)),
                Step::BoxOptions,
                Step::Box(BoxChoice::Dash(Dash::Dashed)),
                Step::Box(BoxChoice::Corners(2)),
                Step::Box(BoxChoice::Pattern(Some(Pattern::ZigzagLine))),
                Step::Box(BoxChoice::Paint(Some(Color(1, 2, 3)))),
                Step::Box(BoxChoice::Paint(None)),
                Step::Box(BoxChoice::Opacity(50)),
                Step::Layer(Layer::Back),
                Step::Angle(30),
            ]
        );
    }

    #[test]
    fn steps_are_read_and_nonsense_is_skipped() {
        assert_eq!(
            parse("point=10,20; tab;full;take=1,2,30,40;cancel;wait;nope;point=1;take=1,2"),
            vec![Step::Point(10, 20), Step::Tab, Step::Full, Step::Take(Rect::new(1, 2, 30, 40)), Step::Cancel, Step::Wait]
        );
        assert!(parse("").is_empty());
        assert_eq!(
            parse("line_options;route=curved;dash=dotted;start=hollow_diamond;end=open;end=nope;route=arrow"),
            vec![
                Step::LineOptions,
                Step::Line(Choice::Route(Route::Curved)),
                Step::Line(Choice::Dash(Dash::Dotted)),
                Step::Line(Choice::Start(End::HollowDiamond)),
                Step::Line(Choice::End(End::OpenArrow)),
            ]
        );
        assert_eq!(
            parse("caret=wordleft,shift;style=h2;background;press=3,4;state;caret=nowhere"),
            vec![Step::Command(Command::Caret(Move::WordLeft, true)), Step::Style(Button::Block(LineKind::Header(2))), Step::Background, Step::Press((3, 4)), Step::State]
        );
        assert_eq!(
            parse("select=0,0,9,9;tool=rect;drag=1,2,3,4;drag=1,2,3,4,1;click=5,6;type=hi, there;colour=1,2,3;size=7;censor=blur;connect_steps=1;connect_steps=0;undo;enter;tool=nope"),
            vec![
                Step::Select(Rect::new(0, 0, 9, 9)),
                Step::Tool(Tool::Rect),
                Step::Drag { from: (1, 2), to: (3, 4), shift: false },
                Step::Drag { from: (1, 2), to: (3, 4), shift: true },
                Step::Click((5, 6)),
                Step::Type("hi, there".into()),
                Step::Colour(Color(1, 2, 3)),
                Step::Size(2),
                Step::Censor(CensorMode::Blur),
                Step::ConnectSteps(true),
                Step::ConnectSteps(false),
                Step::Command(Command::Undo),
                Step::Command(Command::Default),
            ]
        );
    }
}

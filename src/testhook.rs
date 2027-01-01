//! A way to drive the overlay without a keyboard or a mouse, for the tests of a DEBUG build only (nothing of this exists in a release
//! build). The overlay never takes the foreground, so no key or click may be sent to it from outside: instead `HYPERSNIP_TEST` lists
//! steps the overlay carries out itself, one every 1.2 seconds after a first pause, through the same functions a key or a click calls:
//!
//! `point=X,Y` (the pointer moves there, virtual-screen pixels), `tab`, `full`, `take=L,T,R,B` (the region is taken as it is: no
//! annotating), `select=L,T,R,B` (the region is chosen and the annotation phase begins, as a drag does), `cancel`, `wait` (nothing), `gif` (the GIF switch: a `select` then records).
//! Once annotating: `tool=arrow|line|rect|ellipse|text|pencil|marker|number|censor|lens|eraser|spotlight|crop|picker|select|area|fill`, `drag=X1,Y1,X2,Y2`
//! (a press, a move and a release; a fifth number 1 holds Shift), `click=X,Y`, `type=TEXT` (typed into the text being edited),
//! `colour=R,G,B`, `size=0|1|2`, `censor=pixelate|blur|solid`, and the keys by name: `undo`, `redo`, `delete`, `esc`, `enter`
//! (the default action), `finish` (ends the typing), `backspace`, `newline`, `copy`, `save`, `copy_piece`, `cut`, `paste`, `text_copy`, `text_cut`, `text_paste`, `select_all`, `nudge=DX,DY`, `zoom=X,Y,N` (the wheel),
//! `caret=left|right|wordleft|wordright|up|down|home|end|start|finish` (with `,shift` to select), `style=bold|italic|strike|code|h1|h2|h3|bullet`,
//! `background` (the bar's switch), `press=X,Y` (a left click sent through the overlay window itself, so that what lies over the
//! picture, the style strip, gets it), `state` (writes the typed text, the selection, the box and the lit buttons to the log),
//! `width=X` (drags the selected text's width grip to X). Pixel coordinates are the virtual screen's.
//! Steps are separated by `;`; one runs every 1.2 seconds (`HYPERSNIP_TEST_STEP_MS` changes it).
//! A scripted run does not take the annotation keys from the keyboard (it is driven by its steps, and the person at the keyboard
//! keeps typing); the key hook's own decisions are tested as pure code. `HYPERSNIP_TEST_OUT=<file>` makes the finished picture be written to that file, so a run can be checked pixel by pixel. `HYPERSNIP_TEST_NOCLIP=1` swaps the clipboard for one that takes everything and keeps nothing, so a test
//! run does not touch the user's own clipboard.

use std::time::Duration;

use crate::annot::input::{Command, Move};
use crate::annot::markup::{Button, LineKind, Mark};
use crate::annot::model::{CensorMode, Color, Tool};
use crate::rect::Rect;

#[derive(Clone, Debug, PartialEq, Eq)]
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
    State,
    /// The selected text's width grip is dragged to this screen x.
    Width(i32),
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
                ("state", _) => Some(Step::State),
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
    fn steps_are_read_and_nonsense_is_skipped() {
        assert_eq!(
            parse("point=10,20; tab;full;take=1,2,30,40;cancel;wait;nope;point=1;take=1,2"),
            vec![Step::Point(10, 20), Step::Tab, Step::Full, Step::Take(Rect::new(1, 2, 30, 40)), Step::Cancel, Step::Wait]
        );
        assert!(parse("").is_empty());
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

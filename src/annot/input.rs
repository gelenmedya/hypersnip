//! What a key means while a snip is being annotated, pure. The keys come from the keyboard hook (`snip::keys`), not from a focused
//! window (the overlay never takes the foreground), as a virtual-key code, the modifiers and, while text is being typed, the characters
//! the key makes in the layout of the program the user was in.

use super::markup::Mark;
use super::model::Tool;

/// One key press, as the hook reports it.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct KeyInput {
    pub vk: u32,
    pub ctrl: bool,
    pub shift: bool,
    /// The characters it types (set only while text is being typed).
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Tool(Tool),
    Undo,
    Redo,
    Copy,
    /// Ctrl+C while an area or a piece is chosen: that piece only.
    CopyPiece,
    /// Ctrl+X: the chosen area or piece.
    Cut,
    /// Ctrl+V: the piece last copied or cut.
    Paste,
    /// K: the buffer's panel, open or closed. Shift+K: a picture goes into the buffer.
    Buffer,
    SaveToBuffer,
    /// The arrow keys: move the chosen area or item by this many pixels.
    Nudge(i32, i32),
    /// Ctrl+Plus / Ctrl+Minus: a step closer (1) or further (-1); Ctrl+0 (0): not zoomed.
    Zoom(i8),
    Save,
    /// Enter: the snip's default action.
    Default,
    Delete,
    /// Escape: finishes typing, else deselects, else cancels.
    Escape,
    Type(String),
    Backspace,
    Newline,
    /// Enter while typing: the text is done.
    FinishText,
    // ---- only while typing
    /// The caret moves; with `true` (Shift) the selection goes with it.
    Caret(Move, bool),
    SelectAll,
    BackspaceWord,
    /// Delete: forward, a character or (`true`) a word.
    DeleteForward(bool),
    /// Ctrl+C, X, V (and Ctrl+Insert, Shift+Insert) in a text: its own clipboard commands, so that the Copy button's `Copy` still
    /// copies the snip.
    TextCopy,
    TextCut,
    TextPaste,
    /// Ctrl+B, Ctrl+I, Ctrl+Shift+X, Ctrl+E.
    Style(Mark),
}

/// Where the caret goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Left,
    Right,
    WordLeft,
    WordRight,
    Up,
    Down,
    LineStart,
    LineEnd,
    TextStart,
    TextEnd,
}

pub const VK_BACK: u32 = 0x08;
pub const VK_RETURN: u32 = 0x0D;
pub const VK_ESCAPE: u32 = 0x1B;
pub const VK_DELETE: u32 = 0x2E;
pub const VK_INSERT: u32 = 0x2D;
pub const VK_END: u32 = 0x23;
pub const VK_HOME: u32 = 0x24;
pub const VK_LEFT: u32 = 0x25;
pub const VK_UP: u32 = 0x26;
pub const VK_RIGHT: u32 = 0x27;
pub const VK_DOWN: u32 = 0x28;

/// The keys that mean something else in a text than outside it; `None`: as everywhere.
fn text_key(k: &KeyInput) -> Option<Command> {
    use Command::Caret;
    let moved = |m| Some(Caret(m, k.shift));
    match (k.vk, k.ctrl) {
        (VK_LEFT, false) => moved(Move::Left),
        (VK_LEFT, true) => moved(Move::WordLeft),
        (VK_RIGHT, false) => moved(Move::Right),
        (VK_RIGHT, true) => moved(Move::WordRight),
        (VK_UP, _) => moved(Move::Up),
        (VK_DOWN, _) => moved(Move::Down),
        (VK_HOME, false) => moved(Move::LineStart),
        (VK_HOME, true) => moved(Move::TextStart),
        (VK_END, false) => moved(Move::LineEnd),
        (VK_END, true) => moved(Move::TextEnd),
        (VK_DELETE, word) => Some(Command::DeleteForward(word)),
        (VK_BACK, true) => Some(Command::BackspaceWord),
        (VK_RETURN, true) => Some(Command::FinishText),
        (VK_INSERT, true) => Some(Command::TextCopy),
        (VK_INSERT, false) => k.shift.then_some(Command::TextPaste),
        (0x41, true) => Some(Command::SelectAll),
        (0x42, true) => Some(Command::Style(Mark::Bold)),
        (0x49, true) => Some(Command::Style(Mark::Italic)),
        (0x45, true) => Some(Command::Style(Mark::Code)),
        (0x58, true) => Some(if k.shift { Command::Style(Mark::Strike) } else { Command::TextCut }),
        (0x43, true) => Some(Command::TextCopy),
        (0x56, true) => Some(Command::TextPaste),
        _ => None,
    }
}

/// What `k` means. `typing`: a text is being typed (then letters are text, not tools).
pub fn command(k: &KeyInput, typing: bool) -> Option<Command> {
    let letter = if (0x41..=0x5A).contains(&k.vk) { char::from_u32(k.vk) } else { None };
    if typing && let Some(c) = text_key(k) {
        return Some(c);
    }
    if k.ctrl {
        match k.vk {
            0xBB | 0x6B => return Some(Command::Zoom(1)),
            0xBD | 0x6D => return Some(Command::Zoom(-1)),
            0x30 | 0x60 => return Some(Command::Zoom(0)),
            _ => {}
        }
        return match letter {
            Some('Z') if k.shift => Some(Command::Redo),
            Some('Z') => Some(Command::Undo),
            Some('Y') => Some(Command::Redo),
            Some('C') => Some(Command::Copy),
            Some('X') if !typing => Some(Command::Cut),
            Some('V') if !typing => Some(Command::Paste),
            Some('S') => Some(Command::Save),
            _ => None,
        };
    }
    match k.vk {
        VK_ESCAPE => return Some(Command::Escape),
        VK_RETURN if typing => return Some(if k.shift { Command::Newline } else { Command::FinishText }),
        VK_RETURN => return Some(Command::Default),
        _ => {}
    }
    if typing {
        return match k.vk {
            VK_BACK => Some(Command::Backspace),
            _ if !k.text.is_empty() => Some(Command::Type(k.text.clone())),
            _ => None,
        };
    }
    let step = if k.shift { 10 } else { 1 };
    match k.vk {
        0x25 => Some(Command::Nudge(-step, 0)),
        0x26 => Some(Command::Nudge(0, -step)),
        0x27 => Some(Command::Nudge(step, 0)),
        0x28 => Some(Command::Nudge(0, step)),
        VK_DELETE | VK_BACK => Some(Command::Delete),
        0x4B if k.shift => Some(Command::SaveToBuffer),
        0x4B => Some(Command::Buffer),
        _ => letter.and_then(Tool::of_letter).map(Command::Tool),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(vk: u32) -> KeyInput {
        KeyInput { vk, ..Default::default() }
    }
    fn ctrl(vk: u32, shift: bool) -> KeyInput {
        KeyInput { vk, ctrl: true, shift, ..Default::default() }
    }

    #[test]
    fn letters_pick_tools_when_nothing_is_being_typed() {
        for (vk, tool) in [(0x41, Tool::Arrow), (0x4C, Tool::Line), (0x52, Tool::Rect), (0x4F, Tool::Ellipse), (0x54, Tool::Text), (0x50, Tool::Pencil), (0x4D, Tool::Marker)] {
            assert_eq!(command(&key(vk), false), Some(Command::Tool(tool)));
        }
        for (vk, tool) in [(0x4E, Tool::Number), (0x42, Tool::Censor), (0x48, Tool::Spotlight), (0x43, Tool::Crop), (0x49, Tool::Picker), (0x53, Tool::Select), (0x58, Tool::Area), (0x45, Tool::Eraser), (0x47, Tool::Lens), (0x46, Tool::Fill)] {
            assert_eq!(command(&key(vk), false), Some(Command::Tool(tool)));
        }
        assert_eq!(command(&key(0x51), false), None, "Q is nothing");
        assert_eq!(command(&key(0x31), false), None);
    }

    #[test]
    fn k_is_the_buffers_and_a_letter_in_a_text() {
        assert_eq!(command(&key(0x4B), false), Some(Command::Buffer));
        assert_eq!(command(&KeyInput { vk: 0x4B, shift: true, ..Default::default() }, false), Some(Command::SaveToBuffer));
        let typed = KeyInput { vk: 0x4B, shift: true, text: "K".into(), ..Default::default() };
        assert_eq!(command(&typed, true), Some(Command::Type("K".into())));
    }

    #[test]
    fn while_typing_letters_are_text_and_the_editing_keys_work() {
        let a = KeyInput { vk: 0x41, text: "a".into(), ..Default::default() };
        assert_eq!(command(&a, true), Some(Command::Type("a".into())));
        assert_eq!(command(&key(VK_BACK), true), Some(Command::Backspace));
        assert_eq!(command(&key(VK_RETURN), true), Some(Command::FinishText));
        assert_eq!(command(&KeyInput { vk: VK_RETURN, shift: true, ..Default::default() }, true), Some(Command::Newline));
        assert_eq!(command(&key(VK_ESCAPE), true), Some(Command::Escape));
        assert_eq!(command(&key(VK_DELETE), true), Some(Command::DeleteForward(false)), "Delete does not remove the item being typed into");
        assert_eq!(command(&key(0x70), true), None, "a key that types nothing");
    }

    #[test]
    fn control_keys_work_while_typing_too() {
        assert_eq!(command(&ctrl(0x5A, false), true), Some(Command::Undo));
        assert_eq!(command(&ctrl(0x5A, true), false), Some(Command::Redo));
        assert_eq!(command(&ctrl(0x59, false), false), Some(Command::Redo));
        assert_eq!(command(&ctrl(0x43, false), false), Some(Command::Copy));
        assert_eq!(command(&ctrl(0x53, false), false), Some(Command::Save));
        assert_eq!(command(&ctrl(0x58, false), false), Some(Command::Cut));
        assert_eq!(command(&ctrl(0x56, false), false), Some(Command::Paste));
        assert_eq!(command(&ctrl(0x56, false), true), Some(Command::TextPaste), "into the text, not a new item");
        assert_eq!(command(&ctrl(0x57, false), false), None, "Ctrl+W is not ours");
    }

    #[test]
    fn arrows_nudge_and_control_plus_minus_zoom() {
        assert_eq!(command(&key(0x25), false), Some(Command::Nudge(-1, 0)));
        assert_eq!(command(&KeyInput { vk: 0x28, shift: true, ..Default::default() }, false), Some(Command::Nudge(0, 10)));
        assert_eq!(command(&key(0x25), true), Some(Command::Caret(Move::Left, false)), "while typing it is the caret's");
        assert_eq!(command(&ctrl(0xBB, false), false), Some(Command::Zoom(1)));
        assert_eq!(command(&ctrl(0x6D, false), false), Some(Command::Zoom(-1)));
        assert_eq!(command(&ctrl(0x30, false), false), Some(Command::Zoom(0)));
    }

    #[test]
    fn enter_is_the_default_action_and_delete_removes() {
        assert_eq!(command(&key(VK_RETURN), false), Some(Command::Default));
        assert_eq!(command(&key(VK_DELETE), false), Some(Command::Delete));
        assert_eq!(command(&key(VK_BACK), false), Some(Command::Delete));
        assert_eq!(command(&key(VK_ESCAPE), false), Some(Command::Escape));
    }

    #[test]
    fn every_editing_key_of_a_text_has_its_command() {
        let k = |vk, ctrl, shift| command(&KeyInput { vk, ctrl, shift, text: String::new() }, true);
        use Command::{Caret, Style};
        for (vk, plain, with_ctrl) in [(VK_LEFT, Move::Left, Move::WordLeft), (VK_RIGHT, Move::Right, Move::WordRight), (VK_UP, Move::Up, Move::Up), (VK_DOWN, Move::Down, Move::Down), (VK_HOME, Move::LineStart, Move::TextStart), (VK_END, Move::LineEnd, Move::TextEnd)] {
            assert_eq!(k(vk, false, false), Some(Caret(plain, false)));
            assert_eq!(k(vk, false, true), Some(Caret(plain, true)));
            assert_eq!(k(vk, true, true), Some(Caret(with_ctrl, true)));
        }
        assert_eq!(k(0x41, true, false), Some(Command::SelectAll));
        assert_eq!(k(VK_BACK, false, false), Some(Command::Backspace));
        assert_eq!(k(VK_BACK, true, false), Some(Command::BackspaceWord));
        assert_eq!(k(VK_DELETE, false, false), Some(Command::DeleteForward(false)));
        assert_eq!(k(VK_DELETE, true, false), Some(Command::DeleteForward(true)));
        assert_eq!(k(0x43, true, false), Some(Command::TextCopy));
        assert_eq!(k(VK_INSERT, true, false), Some(Command::TextCopy));
        assert_eq!(k(0x58, true, false), Some(Command::TextCut));
        assert_eq!(k(0x56, true, false), Some(Command::TextPaste));
        assert_eq!(k(VK_INSERT, false, true), Some(Command::TextPaste));
        assert_eq!(k(VK_INSERT, false, false), None);
        assert_eq!(k(0x5A, true, false), Some(Command::Undo));
        assert_eq!(k(0x5A, true, true), Some(Command::Redo));
        assert_eq!(k(0x59, true, false), Some(Command::Redo));
        assert_eq!(k(0x42, true, false), Some(Style(Mark::Bold)));
        assert_eq!(k(0x49, true, false), Some(Style(Mark::Italic)));
        assert_eq!(k(0x58, true, true), Some(Style(Mark::Strike)));
        assert_eq!(k(0x45, true, false), Some(Style(Mark::Code)));
        assert_eq!(k(0x53, true, false), Some(Command::Save));
        assert_eq!(k(VK_RETURN, false, false), Some(Command::FinishText));
        assert_eq!(k(VK_RETURN, true, false), Some(Command::FinishText));
        assert_eq!(k(VK_RETURN, false, true), Some(Command::Newline));
        assert_eq!(k(VK_ESCAPE, false, false), Some(Command::Escape));
        // outside a text they are what they were
        let out = |vk, ctrl| command(&KeyInput { vk, ctrl, shift: false, text: String::new() }, false);
        assert_eq!(out(0x43, true), Some(Command::Copy));
        assert_eq!(out(0x56, true), Some(Command::Paste));
        assert_eq!(out(VK_LEFT, false), Some(Command::Nudge(-1, 0)));
        assert_eq!(out(VK_DELETE, false), Some(Command::Delete));
    }

}

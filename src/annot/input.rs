//! What a key means while a snip is being annotated, pure. The keys come from the keyboard hook (`snip::keys`), not from a focused
//! window (the overlay never takes the foreground), as a virtual-key code, the modifiers and, while text is being typed, the characters
//! the key makes in the layout of the program the user was in.

use super::model::Tool;

/// One key press, as the hook reports it.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct KeyInput {
    pub vk: u32,
    pub ctrl: bool,
    pub shift: bool,
    /// The characters it types (set only while text is being typed).
    pub text: String,
    /// Optional char-index selection range `(start, end)` from the floating EDIT control when formatting shortcuts fire.
    pub sel_range: Option<(usize, usize)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Tool(Tool),
    Undo,
    Redo,
    Copy,
    Save,
    Duplicate,
    Nudge(i32, i32),
    ToggleBold,
    ToggleItalic,
    ToggleUnderline,
    ToggleStrike,
    AlignLeft,
    AlignCenter,
    AlignRight,
    SetFont(usize),
    /// Enter: the snip's default action.
    Default,
    Delete,
    /// Escape: finishes typing, else deselects, else cancels.
    Escape,
    Type(String),
    SetText(String),
    Backspace,
    Newline,
    /// Enter while typing: the text is done.
    FinishText,
}

pub const VK_BACK: u32 = 0x08;
pub const VK_RETURN: u32 = 0x0D;
pub const VK_ESCAPE: u32 = 0x1B;
pub const VK_SPACE: u32 = 0x20;
pub const VK_LEFT: u32 = 0x25;
pub const VK_UP: u32 = 0x26;
pub const VK_RIGHT: u32 = 0x27;
pub const VK_DOWN: u32 = 0x28;
pub const VK_DELETE: u32 = 0x2E;
pub const VK_X: u32 = 0x58;
pub const VK_OEM_4: u32 = 0xDB; // [
pub const VK_OEM_5: u32 = 0xDC; // \
pub const VK_OEM_6: u32 = 0xDD; // ]
pub const VK_SET_TEXT: u32 = 0xE8;

/// What `k` means. `typing`: a text is being typed (then letters are text, not tools).
pub fn command(k: &KeyInput, typing: bool) -> Option<Command> {
    let letter = if (0x41..=0x5A).contains(&k.vk) { char::from_u32(k.vk) } else { None };
    if k.ctrl {
        if (0x31..=0x35).contains(&k.vk) {
            return Some(Command::SetFont((k.vk - 0x31) as usize));
        }
        return match (k.vk, letter) {
            (VK_OEM_4, _) => Some(Command::AlignLeft),
            (VK_OEM_5, _) => Some(Command::AlignCenter),
            (VK_OEM_6, _) => Some(Command::AlignRight),
            (_, Some('Z')) if k.shift => Some(Command::Redo),
            (_, Some('Z')) => Some(Command::Undo),
            (_, Some('Y')) => Some(Command::Redo),
            (_, Some('C')) => Some(Command::Copy),
            (_, Some('S')) => Some(Command::Save),
            (_, Some('D')) if !typing => Some(Command::Duplicate),
            (_, Some('B')) => Some(Command::ToggleBold),
            (_, Some('I')) => Some(Command::ToggleItalic),
            (_, Some('U')) if k.shift => Some(Command::ToggleStrike),
            (_, Some('U')) => Some(Command::ToggleUnderline),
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
            VK_SET_TEXT => Some(Command::SetText(k.text.clone())),
            _ if !k.text.is_empty() => Some(Command::Type(k.text.clone())),
            _ => None,
        };
    }
    let step = if k.shift { 10 } else { 1 };
    match k.vk {
        VK_SPACE => Some(Command::Tool(Tool::Select)),
        VK_DELETE | VK_BACK | VK_X => Some(Command::Delete),
        VK_LEFT => Some(Command::Nudge(-step, 0)),
        VK_RIGHT => Some(Command::Nudge(step, 0)),
        VK_UP => Some(Command::Nudge(0, -step)),
        VK_DOWN => Some(Command::Nudge(0, step)),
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
        assert_eq!(command(&key(VK_SPACE), false), Some(Command::Tool(Tool::Select)));
        for (vk, tool) in [(0x41, Tool::Line), (0x52, Tool::Rect), (0x54, Tool::Text), (0x50, Tool::Pencil), (0x4D, Tool::Marker)] {
            assert_eq!(command(&key(vk), false), Some(Command::Tool(tool)));
        }
        for (vk, tool) in [(0x53, Tool::Number), (0x42, Tool::Censor), (0x48, Tool::Spotlight), (0x4B, Tool::Cursor), (0x45, Tool::Picker)] {
            assert_eq!(command(&key(vk), false), Some(Command::Tool(tool)));
        }
        assert_eq!(command(&key(0x51), false), None, "Q is nothing");
        assert_eq!(command(&key(0x31), false), None);
    }

    #[test]
    fn set_text_replaces_text_while_typing() {
        let ev = KeyInput { vk: VK_SET_TEXT, text: "Xin chào".into(), ..Default::default() };
        assert_eq!(command(&ev, true), Some(Command::SetText("Xin chào".into())));
    }

    #[test]
    fn while_typing_letters_are_text_and_the_editing_keys_work() {
        let a = KeyInput { vk: 0x41, text: "a".into(), ..Default::default() };
        assert_eq!(command(&a, true), Some(Command::Type("a".into())));
        assert_eq!(command(&key(VK_BACK), true), Some(Command::Backspace));
        assert_eq!(command(&key(VK_RETURN), true), Some(Command::FinishText));
        assert_eq!(command(&KeyInput { vk: VK_RETURN, shift: true, ..Default::default() }, true), Some(Command::Newline));
        assert_eq!(command(&key(VK_ESCAPE), true), Some(Command::Escape));
        assert_eq!(command(&key(VK_DELETE), true), None, "Delete does not remove the item being typed into");
        assert_eq!(command(&key(0x70), true), None, "a key that types nothing");
    }

    #[test]
    fn control_keys_work_while_typing_too() {
        assert_eq!(command(&ctrl(0x5A, false), true), Some(Command::Undo));
        assert_eq!(command(&ctrl(0x5A, true), false), Some(Command::Redo));
        assert_eq!(command(&ctrl(0x59, false), false), Some(Command::Redo));
        assert_eq!(command(&ctrl(0x43, false), false), Some(Command::Copy));
        assert_eq!(command(&ctrl(0x53, false), false), Some(Command::Save));
        assert_eq!(command(&ctrl(0x44, false), false), Some(Command::Duplicate));
        assert_eq!(command(&ctrl(0x44, false), true), None, "Ctrl+D does not duplicate while typing");
        assert_eq!(command(&ctrl(0x56, false), false), None, "Ctrl+V is not ours");
        assert_eq!(command(&ctrl(0x42, false), true), Some(Command::ToggleBold));
        assert_eq!(command(&ctrl(0x49, false), true), Some(Command::ToggleItalic));
        assert_eq!(command(&ctrl(0x55, false), true), Some(Command::ToggleUnderline));
        assert_eq!(command(&ctrl(0x55, true), true), Some(Command::ToggleStrike));
        assert_eq!(command(&ctrl(VK_OEM_4, false), true), Some(Command::AlignLeft));
        assert_eq!(command(&ctrl(VK_OEM_5, false), true), Some(Command::AlignCenter));
        assert_eq!(command(&ctrl(VK_OEM_6, false), true), Some(Command::AlignRight));
        assert_eq!(command(&ctrl(0x31, false), true), Some(Command::SetFont(0)));
        assert_eq!(command(&ctrl(0x35, false), true), Some(Command::SetFont(4)));
    }

    #[test]
    fn arrows_nudge_one_or_ten_pixels_when_not_typing() {
        assert_eq!(command(&key(VK_LEFT), false), Some(Command::Nudge(-1, 0)));
        assert_eq!(command(&KeyInput { vk: VK_DOWN, shift: true, ..Default::default() }, false), Some(Command::Nudge(0, 10)));
        assert_eq!(command(&key(VK_UP), true), None);
    }

    #[test]
    fn enter_is_the_default_action_and_delete_removes() {
        assert_eq!(command(&key(VK_RETURN), false), Some(Command::Default));
        assert_eq!(command(&key(VK_DELETE), false), Some(Command::Delete));
        assert_eq!(command(&key(VK_BACK), false), Some(Command::Delete));
        assert_eq!(command(&key(VK_ESCAPE), false), Some(Command::Escape));
    }
}

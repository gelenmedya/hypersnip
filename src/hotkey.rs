//! The global hotkey as the setting writes it ("Ctrl+Alt+S"), pure: parse, write, and what Windows' `RegisterHotKey` wants. There is
//! none by default: rustyfiles owns Win+Shift+S and starts a snip with `hypersnip.exe --snip`.

/// Modifier bits as `RegisterHotKey` has them.
pub const ALT: u32 = 0x1;
pub const CTRL: u32 = 0x2;
pub const SHIFT: u32 = 0x4;
pub const WIN: u32 = 0x8;

/// The virtual-key code of Print Screen, which Windows does not hand a focused window as
/// a key-down message (it comes as key-up, and the GPUI backend drops the key too), so the
/// settings capture polls it directly while the hotkey field is waiting instead.
pub const PRINT_SCREEN_VK: u32 = 0x2C;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hotkey {
    pub mods: u32,
    /// A virtual-key code.
    pub vk: u32,
}

/// The names of the keys that are not a letter or a digit: (name, virtual-key code).
const NAMED: &[(&str, u32)] = &[
    ("PrintScreen", PRINT_SCREEN_VK),
    ("Insert", 0x2D),
    ("Delete", 0x2E),
    ("Home", 0x24),
    ("End", 0x23),
    ("PageUp", 0x21),
    ("PageDown", 0x22),
    ("Space", 0x20),
    ("Tab", 0x09),
    ("Enter", 0x0D),
    ("Up", 0x26),
    ("Down", 0x28),
    ("Left", 0x25),
    ("Right", 0x27),
];

impl Hotkey {
    /// `None` for the empty text (no hotkey) and for anything that is not a modifier list and one key: a hotkey with no modifier is
    /// refused too, except a function key (which a global hotkey of a letter would take away from typing).
    pub fn parse(text: &str) -> Option<Hotkey> {
        let mut mods = 0;
        let mut key = None;
        for part in text.split('+').map(str::trim).filter(|p| !p.is_empty()) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => mods |= CTRL,
                "alt" => mods |= ALT,
                "shift" => mods |= SHIFT,
                "win" | "windows" | "super" => mods |= WIN,
                _ => {
                    if key.replace(vk_of(part)?).is_some() {
                        return None;
                    }
                }
            }
        }
        let vk = key?;
        let function_key = (0x70..=0x87).contains(&vk) || vk == 0x2C;
        // (Shift alone is not enough: Shift+S would take a capital letter away from typing)
        let strong = mods & (CTRL | ALT | WIN) != 0;
        (strong || function_key).then_some(Hotkey { mods, vk })
    }

    /// A key the capture field took, with the modifiers held with it: `None` when it is no
    /// hotkey (a letter alone would take that letter away from typing, and the field keeps waiting).
    pub fn captured(mods: u32, vk: u32) -> Option<Hotkey> {
        let hotkey = Hotkey { mods, vk };
        Hotkey::parse(&hotkey.text()).is_some().then_some(hotkey)
    }

    /// The text the setting stores and the settings window shows.
    pub fn text(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        for (bit, name) in [(WIN, "Win"), (CTRL, "Ctrl"), (ALT, "Alt"), (SHIFT, "Shift")] {
            if self.mods & bit != 0 {
                parts.push(name.into());
            }
        }
        parts.push(name_of(self.vk));
        parts.join("+")
    }
}

fn vk_of(name: &str) -> Option<u32> {
    let up = name.to_ascii_uppercase();
    let b = up.as_bytes();
    if b.len() == 1 && (b[0].is_ascii_uppercase() || b[0].is_ascii_digit()) {
        return Some(u32::from(b[0]));
    }
    if let Some(n) = up.strip_prefix('F').and_then(|n| n.parse::<u32>().ok())
        && (1..=24).contains(&n)
    {
        return Some(0x6F + n);
    }
    NAMED.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, vk)| *vk)
}

fn name_of(vk: u32) -> String {
    if (0x41..=0x5A).contains(&vk) || (0x30..=0x39).contains(&vk) {
        return char::from(vk as u8).to_string();
    }
    if (0x70..=0x87).contains(&vk) {
        return format!("F{}", vk - 0x6F);
    }
    NAMED.iter().find(|(_, v)| *v == vk).map_or_else(|| format!("0x{vk:02X}"), |(n, _)| (*n).to_string())
}

/// The key a toolkit keystroke names ("s", "f9", "printscreen", "space") as a virtual-key code.
pub fn vk_from_key_name(key: &str) -> Option<u32> {
    // (the toolkit writes "pageup", "printscreen" and the like in one lower-case word)
    vk_of(key.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hotkey_round_trips() {
        for text in ["Ctrl+Alt+S", "Win+Shift+S", "Ctrl+Shift+F9", "Alt+PrintScreen", "PrintScreen", "F12", "Ctrl+Space"] {
            let h = Hotkey::parse(text).unwrap_or_else(|| panic!("{text}"));
            assert_eq!(h.text(), {
                // (written in the fixed order Win, Ctrl, Alt, Shift)
                let mut mods: Vec<&str> = text.split('+').collect();
                let key = mods.pop().unwrap();
                let mut ordered: Vec<&str> = ["Win", "Ctrl", "Alt", "Shift"].into_iter().filter(|m| mods.contains(m)).collect();
                ordered.push(key);
                ordered.join("+")
            });
        }
    }

    #[test]
    fn the_empty_text_and_nonsense_are_no_hotkey() {
        for text in ["", "  ", "Ctrl+", "Ctrl+Alt", "Ctrl+S+D", "Ctrl+Nope", "S", "Shift+S", "F25"] {
            assert_eq!(Hotkey::parse(text), None, "{text:?}");
        }
    }

    #[test]
    fn modifiers_and_keys_are_the_registerhotkey_values() {
        assert_eq!(Hotkey::parse("ctrl+alt+s"), Some(Hotkey { mods: CTRL | ALT, vk: 0x53 }));
        assert_eq!(Hotkey::parse("Win+Shift+S"), Some(Hotkey { mods: WIN | SHIFT, vk: 0x53 }));
        assert_eq!(Hotkey::parse("F1"), Some(Hotkey { mods: 0, vk: 0x70 }));
        assert_eq!(Hotkey::parse("Ctrl+F24"), Some(Hotkey { mods: CTRL, vk: 0x87 }));
        assert_eq!(Hotkey::parse("Ctrl+7"), Some(Hotkey { mods: CTRL, vk: 0x37 }));
    }

    #[test]
    fn a_captured_print_screen_is_a_hotkey_with_the_modifiers_held() {
        assert_eq!(Hotkey::captured(0, PRINT_SCREEN_VK), Some(Hotkey { mods: 0, vk: PRINT_SCREEN_VK }));
        assert_eq!(Hotkey::captured(CTRL | ALT, PRINT_SCREEN_VK).map(|h| h.text()), Some("Ctrl+Alt+PrintScreen".to_string()));
    }

    #[test]
    fn a_captured_letter_alone_is_no_hotkey() {
        assert_eq!(Hotkey::captured(0, 0x53), None);
        assert_eq!(Hotkey::captured(SHIFT, 0x53), None);
    }

    #[test]
    fn toolkit_key_names_map_to_virtual_keys() {
        assert_eq!(vk_from_key_name("s"), Some(0x53));
        assert_eq!(vk_from_key_name("f9"), Some(0x78));
        assert_eq!(vk_from_key_name("printscreen"), Some(0x2C));
        assert_eq!(vk_from_key_name("space"), Some(0x20));
        assert_eq!(vk_from_key_name("ö"), None);
    }
}

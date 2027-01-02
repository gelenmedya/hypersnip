//! The mouse pointer, for the arrow keys that aim the loupe. Screen pixels of the virtual screen.

use windows::Win32::Foundation::POINT;
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, SetCursorPos};

pub fn position() -> Option<(i32, i32)> {
    let mut p = POINT::default();
    unsafe { GetCursorPos(&mut p) }.ok().map(|()| (p.x, p.y))
}

pub fn move_to((x, y): (i32, i32)) {
    if let Err(e) = unsafe { SetCursorPos(x, y) } {
        log::warn!("snip: the pointer could not be moved: {e}");
    }
}

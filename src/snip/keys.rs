//! The keys of the snip overlay (Escape, Tab, F, the arrows), taken away from the program under it.
//!
//! The overlay's windows never take the keyboard (see `place.rs`), so the program the user was in still has it. Reading a key from the
//! keyboard's state only OBSERVES it: the same Escape would also cancel the dialog, abandon the rename or leave the full-screen video
//! underneath, and a Tab would move that program's focus. So while an overlay is up this holds a low-level keyboard hook for SEVEN
//! keys. It reports a fresh press of a plain Escape (cancel), Tab (snap to windows on or off) or F (the whole screen) to the snip, it
//! counts the four arrows (with or without Shift) as steps of the pointer, repeats included, and it swallows each press (and its
//! repeats and its release) so that nobody else sees it. Every other key, and these keys with Ctrl, Alt or a Windows key down (Alt+Tab
//! is the system's), pass untouched; nothing is recorded.
//!
//! The hook has a thread of its own (a hook is called on the thread that installed it, and a busy interface thread would hold up the
//! keyboard of the whole system), exists only while a [`KeyGrab`] is alive, and goes with it. A key that is already down when the
//! overlay appears (the key that started something else, still held) is not the snip's: it passes, with its repeats, until it has been
//! seen up once.
//!
//! ANNOTATING (step 1b). Once a region is chosen the user draws on it and types text, and the overlay still has no keyboard: so the same
//! hook takes more while an annotation session is on ([`KeyGrab::begin_annotate`]): the keys that mean something there (letters, digits,
//! punctuation, Enter, Backspace, Delete, Tab, the arrows, Escape, and Ctrl+Z / Y / C / S / X / V / 0 / Plus / Minus) are swallowed and queued as events
//! ([`take_events`]); while a text is being typed ([`KeyGrab::set_typing`]) each also carries the characters it makes in the layout of
//! the program that has the foreground (`ToUnicodeEx` with the flag that leaves the layout's dead-key state alone). The rules that keep
//! it safe:
//! * Off unless a session asked for it, and gone with the [`KeyGrab`]: a key is never swallowed after the session ends.
//! * Fail-open: the hook swallows only while the interface thread keeps beating ([`beat`]); a thread that hangs for two seconds leaves
//!   the keyboard to the system again at once, without anyone doing anything. A background fill may take longer than that on a big
//!   picture: it always ends, so a helper thread beats while it runs ([`beat_during`]), and only then.
//! * Modifier keys, Alt and Windows-key chords (Alt+Tab, Win+D), Ctrl chords other than those, function keys and media keys always
//!   pass. AltGr counts as typing (it makes `@` and `\` on many layouts), not as Ctrl.
//! * While a text is typed more is taken: Ctrl with A, B, E, I, the arrows, Home, End, Backspace, Delete, Enter and Insert, and
//!   Insert itself, so that editing the text never edits the program underneath. Not typing, these pass as before.
//! * A dead key gives its sign, not yet its letter: the sign waits here and is put together with the next character (the layout's
//!   own dead-key state is not touched, so the program underneath is not affected). Input methods are not supported.
//! * A key that was already down when the session began is not ours (it passes, with its repeats) until seen up once, the same rule as
//!   the three keys above; and only a key whose press was taken has its release taken. A key the choosing grab still holds (F,
//!   which also chose the whole screen) is down although the system does not say so: its repeats and release stay taken and do
//!   nothing, as the program underneath never saw the press.
//! * The characters are made on the hook's own thread, from the keys' state at that moment, and nothing is recorded: the queue holds
//!   the keys of the session (at most 128 unread) and is emptied by the session's own timer.
//!
//! The decision is a small pure state machine ([`KeyState`]), tested here; the hook only feeds it. Taken from rustyfiles' built-in
//! snip (`rf-win/src/snip/escape.rs`, which grabbed Escape alone), the same code made to carry three keys.

use std::collections::VecDeque;
use std::sync::{Mutex, mpsc};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::Globalization::{NormalizationC, NormalizeString};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::{GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetKeyState, GetKeyboardLayout, ToUnicodeEx, VK_CAPITAL, VK_CONTROL, VK_ESCAPE, VK_LCONTROL, VK_LWIN, VK_MENU, VK_RMENU, VK_RWIN, VK_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, KBDLLHOOKSTRUCT, LLKHF_ALTDOWN, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW,
    SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_QUIT, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use crate::annot::input::KeyInput;

/// The keys the overlay takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// Cancel.
    Escape,
    /// Snap to windows on or off.
    Tab,
    /// The whole screen (F).
    Full,
    /// The arrows move the pointer while a region is chosen. Unlike the three above they repeat, and are counted by [`take_steps`].
    Left,
    Up,
    Right,
    Down,
}

impl Key {
    pub const ALL: [Key; 7] = [Key::Escape, Key::Tab, Key::Full, Key::Left, Key::Up, Key::Right, Key::Down];

    fn vk(self) -> u32 {
        match self {
            Key::Escape => u32::from(VK_ESCAPE.0),
            Key::Tab => 0x09,
            Key::Full => 0x46,
            Key::Left => 0x25,
            Key::Up => 0x26,
            Key::Right => 0x27,
            Key::Down => 0x28,
        }
    }

    fn of_vk(vk: u32) -> Option<Key> {
        Key::ALL.into_iter().find(|k| k.vk() == vk)
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// What the hook does with one key event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Verdict {
    /// The event is taken: no other program sees it.
    pub swallow: bool,
    /// A fresh press the snip should act on (reported once per press, not for repeats).
    pub press: bool,
}

const PASS: Verdict = Verdict { swallow: false, press: false };

/// One key as the hook sees it, pure.
#[derive(Clone, Copy, Debug)]
pub struct KeyState {
    /// The key has been seen up since the grab began (or was up when it began).
    seen_up: bool,
    /// The press now down was taken by us, so its release is ours too.
    down_taken: bool,
}

impl KeyState {
    /// `down_now`: whether the key is down at the moment the grab begins.
    pub fn new(down_now: bool) -> KeyState {
        KeyState { seen_up: !down_now, down_taken: false }
    }

    /// Whether a press is down that was taken here: the system then does not report the key as down.
    pub fn held_by_grab(&self) -> bool {
        self.down_taken
    }

    /// One event. `plain`: no Ctrl, Alt or Windows key is down (the key with one of them is the system's: Ctrl+Esc, Alt+Tab).
    pub fn on_key(&mut self, down: bool, plain: bool) -> Verdict {
        if !plain {
            return PASS;
        }
        if down {
            if !self.seen_up {
                // the continuation of a press that began before the overlay: not ours
                return PASS;
            }
            let first = !self.down_taken;
            self.down_taken = true;
            Verdict { swallow: true, press: first }
        } else {
            self.seen_up = true;
            // (a release whose press we did not take goes through, or the program that has the key down would never see it up)
            let ours = std::mem::take(&mut self.down_taken);
            Verdict { swallow: ours, press: false }
        }
    }
}

type States = [KeyState; 7];

static STATE: Mutex<Option<States>> = Mutex::new(None);
/// One bit per key (by [`Key::index`]) pressed since the last [`take_pressed`].
static PRESSED: AtomicU32 = AtomicU32::new(0);
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Whether the hook is installed and running (when it is not, the snip falls back to looking at the keyboard's state for Escape).
pub fn active() -> bool {
    ACTIVE.load(Ordering::Acquire)
}

/// The keys pressed afresh since the last call, in the order of [`Key::ALL`] (and forgets them).
pub fn take_pressed() -> Vec<Key> {
    let bits = PRESSED.swap(0, Ordering::AcqRel);
    Key::ALL.into_iter().filter(|k| bits & (1 << k.index()) != 0).collect()
}

/// How far the arrows have asked the pointer to go since the last [`take_steps`], screen pixels.
static STEP_X: AtomicI32 = AtomicI32::new(0);
static STEP_Y: AtomicI32 = AtomicI32::new(0);

/// The arrows' steps since the last call (and forgets them).
pub fn take_steps() -> (i32, i32) {
    (STEP_X.swap(0, Ordering::AcqRel), STEP_Y.swap(0, Ordering::AcqRel))
}

/// For the debug build's test script: as if the arrows had asked for this.
pub fn add_steps(d: (i32, i32)) {
    STEP_X.fetch_add(d.0, Ordering::AcqRel);
    STEP_Y.fetch_add(d.1, Ordering::AcqRel);
}

/// A key message the hook has taken: a press of an arrow, and every repeat of it, is a step of one pixel, with Shift ten.
fn note_arrow(msg: u32, vk: u32, shift: bool) {
    if !matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN) {
        return;
    }
    let n = if shift { 10 } else { 1 };
    match Key::of_vk(vk) {
        Some(Key::Left) => add_steps((-n, 0)),
        Some(Key::Up) => add_steps((0, -n)),
        Some(Key::Right) => add_steps((n, 0)),
        Some(Key::Down) => add_steps((0, n)),
        _ => {}
    }
}

/// What a hook call does, from the message and the key's data, over `states`. Split from the system call so that a test can feed it.
fn handle(states: &mut States, msg: u32, vk: u32, flags: u32, plain_mods: bool) -> (Option<Key>, Verdict) {
    let Some(key) = Key::of_vk(vk) else { return (None, PASS) };
    let down = match msg {
        WM_KEYDOWN | WM_SYSKEYDOWN => true,
        WM_KEYUP | WM_SYSKEYUP => false,
        _ => return (None, PASS),
    };
    let plain = plain_mods && flags & LLKHF_ALTDOWN.0 == 0;
    (Some(key), states[key.index()].on_key(down, plain))
}

fn mod_down(vk: u16) -> bool {
    let state = unsafe { GetAsyncKeyState(i32::from(vk)) };
    state < 0
}

/// What the hook procedure decides for one call, from the system's arguments: `true` when the event is taken. Split from the call out
/// to the next hook so that a test can drive it without a hook, a key or a call into the system's chain.
///
/// # Safety
/// `lp` is zero or points at a `KBDLLHOOKSTRUCT` (what a low-level keyboard hook is given).
unsafe fn taken(code: i32, wp: WPARAM, lp: LPARAM, plain_mods: impl FnOnce() -> bool) -> bool {
    if code < 0 || lp.0 == 0 {
        return false;
    }
    // SAFETY: by the contract above
    let kb = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
    if Key::of_vk(kb.vkCode).is_none() {
        return false;
    }
    let plain_mods = plain_mods();
    // (the lock is held for the decision only; a poisoned lock is used as it is, so that a panic elsewhere cannot stop the keyboard)
    let verdict = {
        let mut g = STATE.lock().unwrap_or_else(|p| p.into_inner());
        g.as_mut().map(|s| handle(s, wp.0 as u32, kb.vkCode, kb.flags.0, plain_mods))
    };
    match verdict {
        Some((key, v)) => {
            if let (Some(key), true) = (key, v.press) {
                PRESSED.fetch_or(1 << key.index(), Ordering::AcqRel);
            }
            v.swallow
        }
        None => false,
    }
}


// ---------------------------------------------------------------------------------------------------- annotating

/// 0: not annotating; 1: annotating (keys are taken); 2: a text is being typed (and their characters are made).
static MODE: AtomicU8 = AtomicU8::new(0);
/// When the interface thread last said it is alive (`GetTickCount64`, ms).
static BEAT: AtomicU64 = AtomicU64::new(0);
/// How long the interface thread may be silent before the hook lets every key through again.
const BEAT_MAX_MS: u64 = 2_000;
const EVENTS_MAX: usize = 128;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    /// Alt without AltGr.
    pub alt: bool,
    pub win: bool,
    /// AltGr: Right Alt with the Left Ctrl Windows adds to it. It types; it is not a Ctrl chord.
    pub altgr: bool,
}

/// The session's keys, as the hook sees them.
#[derive(Debug, Default)]
pub struct AnnotKeys {
    /// Keys whose press was taken (one bit per virtual-key code): their release is taken too.
    taken: [u64; 4],
    /// Keys that were down when the session began: not ours until seen up.
    pre: [u64; 4],
    events: VecDeque<KeyInput>,
    /// The sign of a dead key typed last, waiting for its letter.
    dead: Option<char>,
}

/// What a press types in the program's layout.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Typed {
    pub text: String,
    /// `text` is the sign of a dead key: it goes with the next character.
    pub dead: bool,
}

/// The combining mark of a dead key's sign (the layout gives the spacing sign, which normalisation does not combine).
fn combining(sign: char) -> Option<char> {
    Some(match sign {
        '\u{b4}' | '\'' => '\u{301}',
        '`' => '\u{300}',
        '^' => '\u{302}',
        '~' => '\u{303}',
        '\u{a8}' | '"' => '\u{308}',
        '\u{b0}' => '\u{30a}',
        '\u{b8}' => '\u{327}',
        '\u{2db}' => '\u{328}',
        '\u{2c7}' => '\u{30c}',
        '\u{2d8}' => '\u{306}',
        '\u{2d9}' => '\u{307}',
        '\u{2dd}' => '\u{30b}',
        '\u{af}' => '\u{304}',
        _ => return None,
    })
}

/// What a dead key's `sign` and the character typed after it make: one character where there is one, the sign itself for a space,
/// else both.
fn compose(sign: char, next: &str) -> String {
    if next == " " {
        return sign.to_string();
    }
    let mut chars = next.chars();
    if let (Some(letter), None, Some(mark)) = (chars.next(), chars.next(), combining(sign)) {
        let mut pair = [0u16; 4];
        let mut n = letter.encode_utf16(&mut pair).len();
        n += mark.encode_utf16(&mut pair[n..]).len();
        let mut out = [0u16; 8];
        // SAFETY: both buffers are slices with their lengths
        let len = unsafe { NormalizeString(NormalizationC, &pair[..n], Some(&mut out)) };
        if len > 0 {
            let made = String::from_utf16_lossy(&out[..len as usize]);
            if made.chars().count() == 1 {
                return made;
            }
        }
    }
    format!("{sign}{next}")
}

fn bit(set: &[u64; 4], vk: u32) -> bool {
    set[(vk as usize >> 6) & 3] & (1 << (vk & 63)) != 0
}
fn set_bit(set: &mut [u64; 4], vk: u32, on: bool) {
    let w = &mut set[(vk as usize >> 6) & 3];
    if on {
        *w |= 1 << (vk & 63);
    } else {
        *w &= !(1 << (vk & 63));
    }
}

/// Whether the key is one a session takes at all (before the modifiers are looked at).
fn annot_candidate(vk: u32) -> bool {
    // (Insert, 0x2D, is taken only while typing; it is listed here so that its release is followed whenever it was taken)
    matches!(vk, 0x08 | 0x09 | 0x0D | 0x1B | 0x20..=0x28 | 0x2D | 0x2E | 0x30..=0x39 | 0x41..=0x5A | 0x60..=0x6F | 0xBA..=0xC0 | 0xDB..=0xDF | 0xE2)
}

/// Whether the key, with these modifiers, is taken.
fn annot_wants(vk: u32, m: Mods, typing: bool) -> bool {
    if !annot_candidate(vk) || m.win || m.alt {
        return false;
    }
    // while a text is typed: its editing chords too (select all, the styles, the caret by word and to the ends, deleting a word,
    // Enter) and Insert (Ctrl+Insert copies, Shift+Insert pastes). They are kept from the program underneath also when they do nothing
    if typing && (vk == 0x2D || (m.ctrl && matches!(vk, 0x41 | 0x42 | 0x45 | 0x49 | 0x23..=0x28 | 0x08 | 0x2E | 0x0D))) {
        return true;
    }
    if vk == 0x2D {
        return false;
    }
    if m.ctrl {
        // Ctrl+Z, Y, C, S, X, V: undo, redo, copy, save, cut, paste; Ctrl+0, Plus, Minus: the zoom. Every other chord (Ctrl+W, Ctrl+Tab...) is the program underneath's
        return matches!(vk, 0x5A | 0x59 | 0x43 | 0x53 | 0x58 | 0x56 | 0x30 | 0x60 | 0x6B | 0x6D | 0xBB | 0xBD);
    }
    true
}

impl AnnotKeys {
    /// `down_now`: whether a key is down at this moment.
    pub fn new(down_now: impl Fn(u32) -> bool) -> AnnotKeys {
        let mut k = AnnotKeys::default();
        for vk in 0..256u32 {
            if annot_candidate(vk) && down_now(vk) {
                set_bit(&mut k.pre, vk, true);
            }
        }
        k
    }

    /// A key that is still down with its press taken before the session began: its repeats and release are taken and make no event.
    pub fn hold(&mut self, vk: u32) {
        set_bit(&mut self.pre, vk, true);
        set_bit(&mut self.taken, vk, true);
    }

    /// A dead key's sign that is still waiting is forgotten (the typing it was made in is over).
    pub fn drop_dead(&mut self) {
        self.dead = None;
    }

    /// One key event. Returns whether it is taken. `text` makes the characters of a press and is asked only while typing.
    pub fn on_key(&mut self, typing: bool, vk: u32, down: bool, m: Mods, text: impl FnOnce() -> Typed) -> bool {
        if !annot_candidate(vk) {
            return false;
        }
        if !down {
            set_bit(&mut self.pre, vk, false);
            // (only a key whose press was taken has its release taken: the program that has the key down must see it up)
            let ours = bit(&self.taken, vk);
            set_bit(&mut self.taken, vk, false);
            return ours;
        }
        if bit(&self.pre, vk) {
            // (taken only when we took its press, see `hold`)
            return bit(&self.taken, vk);
        }
        if !annot_wants(vk, m, typing) {
            return false;
        }
        // (K acts once for a press: repeated, a held Shift+K would push every kept picture out of the buffer, and K would flicker
        // its panel)
        if !typing && vk == 0x4B && bit(&self.taken, vk) {
            return true;
        }
        set_bit(&mut self.taken, vk, true);
        let typed = if typing && !m.ctrl { text() } else { Typed::default() };
        let pending = self.dead.take();
        let text = match (pending, typed.text.chars().next()) {
            (None, Some(sign)) if typed.dead => {
                self.dead = Some(sign);
                String::new()
            }
            // (two dead keys in a row give both signs, as in Windows)
            (Some(first), _) if typed.dead => format!("{first}{}", typed.text),
            (Some(sign), Some(_)) => compose(sign, &typed.text),
            // (a key that types nothing, Backspace and Escape among them, drops the sign)
            _ => typed.text,
        };
        if self.events.len() >= EVENTS_MAX {
            self.events.pop_front();
        }
        self.events.push_back(KeyInput { vk, ctrl: m.ctrl, shift: m.shift, text });
        true
    }
}

static ANNOT: Mutex<Option<AnnotKeys>> = Mutex::new(None);

/// The mode now, 0 when the interface thread has stopped beating (the hook then takes nothing).
fn live_mode() -> u8 {
    let mode = MODE.load(Ordering::Acquire);
    if mode == 0 {
        return 0;
    }
    let age = unsafe { GetTickCount64() }.saturating_sub(BEAT.load(Ordering::Acquire));
    if age > BEAT_MAX_MS { 0 } else { mode }
}

/// The interface thread says it is alive. The session's timer calls this every few milliseconds.
pub fn beat() {
    BEAT.store(unsafe { GetTickCount64() }, Ordering::Release);
}

/// Runs `work` on this thread and beats for it meanwhile. Only for work of the interface thread that is known to end (a background
/// fill of a big, dense picture takes longer than [`BEAT_MAX_MS`]): work that could hang must leave the keyboard to the system.
pub fn beat_during<T>(work: impl FnOnce() -> T) -> T {
    beating(Duration::from_millis(300), &beat, work)
}

fn beating<T>(every: Duration, beat: &(impl Fn() + Sync), work: impl FnOnce() -> T) -> T {
    std::thread::scope(|s| {
        // (dropped when the work is over, also by a panic: that ends the helper at once)
        let (_done, over) = mpsc::channel::<()>();
        // (without a helper the work is done all the same)
        let _ = std::thread::Builder::new().name("snip-beat".into()).spawn_scoped(s, move || {
            while over.recv_timeout(every) == Err(mpsc::RecvTimeoutError::Timeout) {
                beat();
            }
        });
        work()
    })
}

/// The keys the session took since the last call, oldest first.
pub fn take_events() -> Vec<KeyInput> {
    ANNOT.lock().unwrap_or_else(|p| p.into_inner()).as_mut().map(|k| k.events.drain(..).collect()).unwrap_or_default()
}

fn key_down_now(vk: u32) -> bool {
    mod_down(vk as u16)
}

fn mods_now(flags: u32) -> Mods {
    let (rmenu, lctrl) = (mod_down(VK_RMENU.0), mod_down(VK_LCONTROL.0));
    let altgr = rmenu && lctrl;
    Mods {
        ctrl: mod_down(VK_CONTROL.0) && !altgr,
        shift: mod_down(VK_SHIFT.0),
        alt: flags & LLKHF_ALTDOWN.0 != 0 && !altgr,
        win: mod_down(VK_LWIN.0) || mod_down(VK_RWIN.0),
        altgr,
    }
}

/// The characters a key press makes in the layout of the program in front, without disturbing the layout's dead-key state.
fn typed_text(vk: u32, scan: u32, m: Mods) -> Typed {
    let mut state = [0u8; 256];
    if m.shift {
        state[usize::from(VK_SHIFT.0)] = 0x80;
    }
    if m.altgr {
        state[usize::from(VK_CONTROL.0)] = 0x80;
        state[usize::from(VK_MENU.0)] = 0x80;
    }
    if unsafe { GetKeyState(i32::from(VK_CAPITAL.0)) } & 1 != 0 {
        state[usize::from(VK_CAPITAL.0)] = 1;
    }
    let layout = unsafe {
        let fg = GetForegroundWindow();
        let thread = if fg.0.is_null() { 0 } else { GetWindowThreadProcessId(fg, None) };
        GetKeyboardLayout(thread)
    };
    let mut buf = [0u16; 8];
    // flag 0x4: do not change the keyboard state (a dead key typed here must not turn into an accent in the program underneath)
    let n = unsafe { ToUnicodeEx(vk, scan, &state, &mut buf, 0x4, Some(layout)) };
    // (a negative count: a dead key, with its sign in the buffer)
    let (n, dead) = if n < 0 { (1, true) } else { (n, false) };
    let text = String::from_utf16_lossy(&buf[..n as usize]).chars().filter(|c| !c.is_control()).collect();
    Typed { text, dead }
}

/// The hook's decision while a session annotates. `true`: the event is taken.
///
/// # Safety
/// `lp` points at a `KBDLLHOOKSTRUCT`.
unsafe fn annot_taken(mode: u8, wp: WPARAM, lp: LPARAM) -> bool {
    // SAFETY: by the contract above
    let kb = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
    if !annot_candidate(kb.vkCode) {
        return false;
    }
    let down = match wp.0 as u32 {
        WM_KEYDOWN | WM_SYSKEYDOWN => true,
        WM_KEYUP | WM_SYSKEYUP => false,
        _ => return false,
    };
    let m = mods_now(kb.flags.0);
    let mut g = ANNOT.lock().unwrap_or_else(|p| p.into_inner());
    match g.as_mut() {
        Some(k) => k.on_key(mode == 2, kb.vkCode, down, m, || typed_text(kb.vkCode, kb.scanCode, m)),
        None => false,
    }
}

unsafe extern "system" fn hook_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 && lp.0 != 0 {
        let mode = live_mode();
        if mode != 0 {
            // SAFETY: `lp` is what the system gave a low-level keyboard hook
            if unsafe { annot_taken(mode, wp, lp) } {
                return LRESULT(1);
            }
            return unsafe { CallNextHookEx(None, code, wp, lp) };
        }
    }
    // SAFETY: `lp` is what the system gave a low-level keyboard hook
    if unsafe { taken(code, wp, lp, || !(mod_down(VK_CONTROL.0) || mod_down(VK_LWIN.0) || mod_down(VK_RWIN.0))) } {
        // SAFETY: a key that was taken had its data
        let vk = unsafe { (*(lp.0 as *const KBDLLHOOKSTRUCT)).vkCode };
        note_arrow(wp.0 as u32, vk, mod_down(VK_SHIFT.0));
        return LRESULT(1);
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

/// The hook's thread. Dropping it takes the hook off.
pub struct KeyGrab {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl KeyGrab {
    /// INSTALLS A SYSTEM-WIDE KEYBOARD HOOK for the keys of [`Key`]. `None` when it could not be installed (the snip then looks at the
    /// keyboard's state for Escape, which also reaches the program underneath, and has no Tab or F) or when one is already running.
    pub fn start() -> Option<KeyGrab> {
        if ACTIVE.swap(true, Ordering::AcqRel) {
            return None;
        }
        *STATE.lock().unwrap_or_else(|p| p.into_inner()) = Some(Key::ALL.map(|k| KeyState::new(mod_down(k.vk() as u16))));
        PRESSED.store(0, Ordering::Release);
        take_steps();
        let (tx, rx) = std::sync::mpsc::channel::<Option<u32>>();
        let spawned = std::thread::Builder::new().name("hypersnip-keys".into()).spawn(move || {
            // (a hook that answers late holds up the keys of every hook after it in the chain)
            unsafe {
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
            }
            let hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), None, 0) };
            let Ok(hook) = hook else {
                let _ = tx.send(None);
                return;
            };
            // the thread's queue exists before its id is handed out: a WM_QUIT posted at once is not lost
            let mut probe = MSG::default();
            unsafe {
                let _ = PeekMessageW(&mut probe, None, 0, 0, PM_NOREMOVE);
            }
            let _ = tx.send(Some(unsafe { GetCurrentThreadId() }));
            let mut msg = MSG::default();
            while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
                unsafe {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            unsafe {
                let _ = UnhookWindowsHookEx(hook);
            }
        });
        let reset = || {
            *STATE.lock().unwrap_or_else(|p| p.into_inner()) = None;
            ACTIVE.store(false, Ordering::Release);
        };
        let Ok(thread) = spawned else {
            reset();
            return None;
        };
        match rx.recv_timeout(std::time::Duration::from_secs(2)) {
            Ok(Some(thread_id)) => Some(KeyGrab { thread_id, thread: Some(thread) }),
            _ => {
                // (a thread that comes up late finds nobody to talk to and ends with its hook when the queue is told to quit)
                reset();
                None
            }
        }
    }
}

impl KeyGrab {
    /// The session begins to annotate: the keys listed at the top of this file are taken from now on, until [`end_annotate`] or the
    /// grab's end.
    pub fn begin_annotate(&self) {
        let mut keys = AnnotKeys::new(key_down_now);
        let states = *STATE.lock().unwrap_or_else(|p| p.into_inner());
        for (key, state) in Key::ALL.into_iter().zip(states.iter().flatten()) {
            if state.held_by_grab() {
                keys.hold(key.vk());
            }
        }
        *ANNOT.lock().unwrap_or_else(|p| p.into_inner()) = Some(keys);
        PRESSED.store(0, Ordering::Release);
        take_steps();
        beat();
        MODE.store(1, Ordering::Release);
    }

    /// A text starts or stops being typed (then each key also carries its characters).
    pub fn set_typing(&self, typing: bool) {
        let _ = MODE.compare_exchange(if typing { 1 } else { 2 }, if typing { 2 } else { 1 }, Ordering::AcqRel, Ordering::Acquire);
        if !typing && let Some(k) = ANNOT.lock().unwrap_or_else(|p| p.into_inner()).as_mut() {
            k.drop_dead();
        }
    }
}

/// Every key goes through to the system again (Drop does it too).
fn end_annotate() {
    MODE.store(0, Ordering::Release);
    *ANNOT.lock().unwrap_or_else(|p| p.into_inner()) = None;
}

impl Drop for KeyGrab {
    fn drop(&mut self) {
        // the keys stop being taken first, then the thread ends
        end_annotate();
        *STATE.lock().unwrap_or_else(|p| p.into_inner()) = None;
        unsafe {
            let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        PRESSED.store(0, Ordering::Release);
        ACTIVE.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_key_is_reported_once_and_taken_with_its_repeats_and_its_release() {
        let mut s = KeyState::new(false);
        assert_eq!(s.on_key(true, true), Verdict { swallow: true, press: true }, "taken: the program underneath must not see it");
        assert_eq!(s.on_key(true, true), Verdict { swallow: true, press: false }, "a repeat is taken and is not another press");
        assert_eq!(s.on_key(false, true), Verdict { swallow: true, press: false }, "its release is taken too, or the program sees a key up with no down");
        assert_eq!(s.on_key(true, true), Verdict { swallow: true, press: true }, "and the next press counts again");
    }

    #[test]
    fn a_key_already_down_when_the_grab_begins_is_not_the_snips_and_goes_through() {
        let mut s = KeyState::new(true);
        assert_eq!(s.on_key(true, true), PASS, "the repeats of the older press go to the program that has it down");
        assert_eq!(s.on_key(false, true), PASS, "its release goes through, or that program would never see it up");
        assert_eq!(s.on_key(true, true), Verdict { swallow: true, press: true }, "a press after that is ours");
    }

    #[test]
    fn a_key_with_ctrl_alt_or_a_windows_key_is_the_systems() {
        let mut s = KeyState::new(false);
        assert_eq!(s.on_key(true, false), PASS);
        assert_eq!(s.on_key(false, false), PASS);
        // and it leaves the state alone: the next plain press is still fresh
        assert_eq!(s.on_key(true, true), Verdict { swallow: true, press: true });
    }

    #[test]
    fn a_release_whose_press_was_not_taken_is_not_taken() {
        let mut s = KeyState::new(false);
        // Ctrl+Esc went down (passed), Ctrl was let go, then Escape came up plain
        assert_eq!(s.on_key(true, false), PASS);
        assert_eq!(s.on_key(false, true), PASS);
    }

    fn fresh() -> States {
        [KeyState::new(false); 7]
    }

    #[test]
    fn the_hook_decides_only_for_its_own_keys_and_only_for_key_messages() {
        let mut s = fresh();
        // other keys, in every message: untouched
        for vk in [0x41u32, 0x0D, 0x2E, 0x1B + 1, 0x45, 0x47] {
            assert_eq!(handle(&mut s, WM_KEYDOWN, vk, 0, true), (None, PASS), "vk {vk:#x}");
            assert_eq!(handle(&mut s, WM_KEYUP, vk, 0, true), (None, PASS));
        }
        for key in Key::ALL {
            // a message that is not a key message
            assert_eq!(handle(&mut s, 0x0200, key.vk(), 0, true), (None, PASS));
            // the key: taken, and named
            assert_eq!(handle(&mut s, WM_KEYDOWN, key.vk(), 0, true), (Some(key), Verdict { swallow: true, press: true }));
            assert!(handle(&mut s, WM_KEYUP, key.vk(), 0, true).1.swallow);
            // Alt+key arrives as a system key with the Alt flag: the system's (Alt+Tab, Alt+Esc)
            assert_eq!(handle(&mut s, WM_SYSKEYDOWN, key.vk(), LLKHF_ALTDOWN.0, true).1, PASS);
            // a Ctrl or Windows key down
            assert_eq!(handle(&mut s, WM_KEYDOWN, key.vk(), 0, false).1, PASS);
        }
    }

    #[test]
    fn a_held_arrow_steps_with_every_repeat_and_shift_makes_it_ten() {
        // (the counters are shared: no other test presses arrows)
        take_steps();
        let mut s = fresh();
        for shift in [false, false, true] {
            assert!(handle(&mut s, WM_KEYDOWN, Key::Right.vk(), 0, true).1.swallow);
            note_arrow(WM_KEYDOWN, Key::Right.vk(), shift);
        }
        note_arrow(WM_KEYDOWN, Key::Up.vk(), false);
        note_arrow(WM_KEYUP, Key::Right.vk(), false);
        note_arrow(WM_KEYDOWN, Key::Tab.vk(), false);
        assert_eq!(take_steps(), (12, -1));
        assert_eq!(take_steps(), (0, 0));
        assert_eq!(handle(&mut s, WM_KEYDOWN, Key::Left.vk(), 0, false).1, PASS, "Ctrl or Windows with an arrow is the system's");
    }

    #[test]
    fn each_key_has_a_state_of_its_own() {
        let mut s = fresh();
        assert!(handle(&mut s, WM_KEYDOWN, Key::Tab.vk(), 0, true).1.press);
        // Tab is held down: F is still a fresh press, and Tab's repeat is not another
        assert!(handle(&mut s, WM_KEYDOWN, Key::Full.vk(), 0, true).1.press);
        assert!(!handle(&mut s, WM_KEYDOWN, Key::Tab.vk(), 0, true).1.press);
    }

    #[test]
    fn the_hook_decision_takes_through_the_shared_state_and_lets_everything_pass_without_a_grab() {
        // Drives the decision with a KBDLLHOOKSTRUCT of our own. No hook is installed, no key is sent and nothing is passed on to the
        // system's chain. (The shared state is global, so tests that touch it run one at a time.)
        static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
        let _g = ONE_AT_A_TIME.lock().unwrap_or_else(|p| p.into_inner());
        let kb = |vk: u32| KBDLLHOOKSTRUCT { vkCode: vk, ..Default::default() };
        let esc = kb(Key::Escape.vk());
        let lp = |k: &KBDLLHOOKSTRUCT| LPARAM(k as *const KBDLLHOOKSTRUCT as isize);
        let down = WPARAM(WM_KEYDOWN as usize);
        let up = WPARAM(WM_KEYUP as usize);
        // no grab: nothing is taken
        *STATE.lock().unwrap() = None;
        assert!(!unsafe { taken(0, down, lp(&esc), || true) });
        // a grab that began with the keys up: the press is taken and reported once, and so is its release
        *STATE.lock().unwrap() = Some(fresh());
        PRESSED.store(0, Ordering::SeqCst);
        assert!(unsafe { taken(0, down, lp(&esc), || true) }, "swallowed");
        assert_eq!(take_pressed(), vec![Key::Escape]);
        assert!(take_pressed().is_empty(), "reported once");
        assert!(unsafe { taken(0, up, lp(&esc), || true) });
        // two keys before the snip looks: both are reported, in order
        let (tab, f) = (kb(Key::Tab.vk()), kb(Key::Full.vk()));
        assert!(unsafe { taken(0, down, lp(&f), || true) });
        assert!(unsafe { taken(0, down, lp(&tab), || true) });
        assert_eq!(take_pressed(), vec![Key::Tab, Key::Full]);
        // a code below zero is the system saying "do not process"; a null pointer is nothing
        assert!(!unsafe { taken(-1, down, lp(&esc), || true) });
        assert!(!unsafe { taken(0, down, LPARAM(0), || true) });
        // another key is never taken, grab or no grab
        assert!(!unsafe { taken(0, down, lp(&kb(0x41)), || true) });
        // a Ctrl or Windows key down: the system's key
        assert!(!unsafe { taken(0, down, lp(&esc), || false) });
        *STATE.lock().unwrap() = None;
    }

    fn plain() -> Mods {
        Mods::default()
    }
    fn ctrl() -> Mods {
        Mods { ctrl: true, ..Default::default() }
    }

    #[test]
    fn a_session_takes_letters_digits_and_the_editing_keys_and_queues_them() {
        let mut k = AnnotKeys::new(|_| false);
        // 'R' (a tool), '7', Enter, Backspace, Escape, Delete, an arrow, a space
        for vk in [0x52, 0x37, 0x0D, 0x08, 0x1B, 0x2E, 0x25, 0x20] {
            assert!(k.on_key(false, vk, true, plain(), Typed::default), "{vk:#x}");
        }
        assert_eq!(k.events.len(), 8);
        assert_eq!(k.events[0], KeyInput { vk: 0x52, ctrl: false, shift: false, text: String::new() });
        // their releases are taken too
        assert!(k.on_key(false, 0x52, false, plain(), Typed::default));
        assert!(!k.on_key(false, 0x52, false, plain(), Typed::default), "a second release is nobody's");
    }

    #[test]
    fn what_a_session_does_not_take_passes() {
        let mut k = AnnotKeys::new(|_| false);
        // modifiers, function keys, media keys, the Windows key
        for vk in [0x10, 0x11, 0x12, 0x70, 0x7B, 0xAF, 0x5B] {
            assert!(!k.on_key(false, vk, true, plain(), Typed::default), "{vk:#x}");
        }
        // Alt chords (Alt+Tab, Alt+F4) and Windows chords (Win+D)
        assert!(!k.on_key(false, 0x09, true, Mods { alt: true, ..Default::default() }, Typed::default));
        assert!(!k.on_key(false, 0x44, true, Mods { win: true, ..Default::default() }, Typed::default));
        // Ctrl chords other than Z, Y, C, S, X, V
        for vk in [0x42, 0x57, 0x41, 0x4E, 0x09] {
            assert!(!k.on_key(false, vk, true, ctrl(), Typed::default), "Ctrl+{vk:#x}");
        }
        for vk in [0x5A, 0x59, 0x43, 0x53, 0x58, 0x56] {
            assert!(k.on_key(false, vk, true, ctrl(), Typed::default), "Ctrl+{vk:#x}");
        }
        assert!(k.events.len() == 6 && k.events.iter().all(|e| e.ctrl));
        // and an unseen release of a passed key passes
        assert!(!k.on_key(false, 0x57, false, plain(), Typed::default));
    }

    #[test]
    fn a_key_held_down_when_the_session_began_is_not_ours_until_seen_up() {
        let mut k = AnnotKeys::new(|vk| vk == 0x53);
        assert!(!k.on_key(false, 0x53, true, plain(), Typed::default), "the repeat of the older press goes through");
        assert!(!k.on_key(false, 0x53, false, plain(), Typed::default), "and so does its release");
        assert!(k.on_key(false, 0x53, true, plain(), Typed::default), "the next press is ours");
        assert_eq!(k.events.len(), 1);
    }

    #[test]
    fn a_key_the_choosing_grab_still_holds_when_the_session_begins_is_taken_but_does_nothing() {
        let mut s = KeyState::new(false);
        assert!(!s.held_by_grab());
        s.on_key(true, true);
        assert!(s.held_by_grab(), "F went down while choosing: the system does not report it down");
        s.on_key(false, true);
        assert!(!s.held_by_grab());

        let mut k = AnnotKeys::new(|_| false);
        k.hold(0x46);
        assert!(k.on_key(false, 0x46, true, plain(), Typed::default), "its repeat must not reach the program underneath");
        assert!(k.on_key(false, 0x46, false, plain(), Typed::default), "nor its release, whose press that program never saw");
        assert!(k.events.is_empty(), "and it picks no tool");
        assert!(k.on_key(false, 0x46, true, plain(), Typed::default));
        assert_eq!(k.events.len(), 1, "the next press is a key like any other");
    }

    #[test]
    fn a_held_k_acts_once_and_a_held_letter_of_a_text_repeats() {
        let mut k = AnnotKeys::new(|_| false);
        for _ in 0..3 {
            assert!(k.on_key(false, 0x4B, true, plain(), Typed::default), "every repeat is still ours");
        }
        assert_eq!(k.events.len(), 1);
        assert!(k.on_key(false, 0x4B, false, plain(), Typed::default));
        assert!(k.on_key(false, 0x4B, true, plain(), Typed::default));
        assert_eq!(k.events.len(), 2, "the next press acts again");
        for _ in 0..3 {
            k.on_key(true, 0x4B, true, plain(), || typed("k"));
        }
        assert_eq!(k.events.len(), 5);
    }

    #[test]
    fn text_is_made_only_while_typing_and_never_for_a_ctrl_chord() {
        let mut k = AnnotKeys::new(|_| false);
        assert!(k.on_key(false, 0x41, true, plain(), || panic!("not typing: no characters are made")));
        assert!(k.on_key(true, 0x41, true, plain(), || typed("a")));
        assert!(k.on_key(true, 0x5A, true, ctrl(), || panic!("a chord types nothing")));
        let texts: Vec<_> = k.events.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(texts, vec!["", "a", ""]);
        // AltGr is typing, not a chord
        assert!(k.on_key(true, 0x51, true, Mods { altgr: true, ..Default::default() }, || typed("@")));
        assert_eq!(k.events.back().unwrap().text, "@");
    }

    #[test]
    fn the_queue_is_bounded() {
        let mut k = AnnotKeys::new(|_| false);
        for _ in 0..EVENTS_MAX + 40 {
            k.on_key(false, 0x41, true, plain(), Typed::default);
        }
        assert_eq!(k.events.len(), EVENTS_MAX);
    }

    #[test]
    fn long_work_keeps_beating_and_stops_when_it_is_done() {
        let beats = AtomicU32::new(0);
        let count = || {
            beats.fetch_add(1, Ordering::SeqCst);
        };
        let quick = std::time::Instant::now();
        assert_eq!(beating(Duration::from_secs(30), &count, || 7), 7);
        assert!(quick.elapsed() < Duration::from_secs(10), "short work is not held up");
        assert_eq!(beats.load(Ordering::SeqCst), 0);
        beating(Duration::from_millis(5), &count, || {
            let begun = std::time::Instant::now();
            while beats.load(Ordering::SeqCst) < 3 && begun.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        let n = beats.load(Ordering::SeqCst);
        assert!(n >= 3, "{n}");
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(beats.load(Ordering::SeqCst), n, "nobody beats for a thread that may hang later");
        // work that panics takes its helper with it
        assert!(std::panic::catch_unwind(|| beating(Duration::from_secs(30), &|| {}, || panic!("on purpose"))).is_err());
    }

    #[test]
    fn a_session_that_is_not_beating_takes_nothing_and_one_that_ended_takes_nothing() {
        // (the hook's shared state is global: one test at a time)
        static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
        let _g = ONE_AT_A_TIME.lock().unwrap_or_else(|p| p.into_inner());
        MODE.store(1, Ordering::SeqCst);
        BEAT.store(unsafe { GetTickCount64() }, Ordering::SeqCst);
        assert_eq!(live_mode(), 1);
        BEAT.store(unsafe { GetTickCount64() }.saturating_sub(BEAT_MAX_MS + 500), Ordering::SeqCst);
        assert_eq!(live_mode(), 0, "a silent interface thread: every key goes through again");
        beat();
        assert_eq!(live_mode(), 1);
        end_annotate();
        assert_eq!(live_mode(), 0);
        assert!(take_events().is_empty());
    }

    fn typed(s: &str) -> Typed {
        Typed { text: s.into(), dead: false }
    }

    fn dead(sign: &str) -> Typed {
        Typed { text: sign.into(), dead: true }
    }

    #[test]
    fn editing_chords_are_taken_only_while_typing_and_alt_and_windows_chords_never() {
        let chords = [0x41, 0x42, 0x45, 0x49, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x08, 0x2E, 0x0D, 0x2D];
        for vk in chords {
            assert!(annot_wants(vk, ctrl(), true), "Ctrl+{vk:#x} while typing");
            assert!(!annot_wants(vk, ctrl(), false), "Ctrl+{vk:#x} not typing");
            assert!(!annot_wants(vk, Mods { alt: true, ..ctrl() }, true));
            assert!(!annot_wants(vk, Mods { win: true, ..ctrl() }, true));
        }
        assert!(annot_wants(0x2D, plain(), true), "Insert, and Shift+Insert");
        assert!(!annot_wants(0x2D, plain(), false));
        // Ctrl+W stays the program's also while typing
        assert!(!annot_wants(0x57, ctrl(), true));
        // an Insert taken while typing has its release taken even when the typing is over by then
        let mut k = AnnotKeys::new(|_| false);
        assert!(k.on_key(true, 0x2D, true, ctrl(), Typed::default));
        assert!(k.on_key(false, 0x2D, false, plain(), Typed::default));
    }

    fn texts(k: &AnnotKeys) -> String {
        k.events.iter().map(|e| e.text.as_str()).collect()
    }

    fn press(k: &mut AnnotKeys, vk: u32, what: Typed) {
        assert!(k.on_key(true, vk, true, plain(), move || what));
        k.on_key(true, vk, false, plain(), Typed::default);
    }

    #[test]
    fn a_dead_key_goes_with_the_next_character() {
        let mut k = AnnotKeys::new(|_| false);
        press(&mut k, 0xDD, dead("\u{b4}"));
        press(&mut k, 0x45, typed("e"));
        assert_eq!(texts(&k), "é");
        let mut k = AnnotKeys::new(|_| false);
        press(&mut k, 0xDD, dead("`"));
        press(&mut k, 0x20, typed(" "));
        assert_eq!(texts(&k), "`");
        let mut k = AnnotKeys::new(|_| false);
        press(&mut k, 0xDD, dead("\u{b4}"));
        press(&mut k, 0x58, typed("5"));
        assert_eq!(texts(&k), "\u{b4}5", "no such letter: both");
        let mut k = AnnotKeys::new(|_| false);
        press(&mut k, 0xDD, dead("^"));
        press(&mut k, 0xDD, dead("^"));
        assert_eq!(texts(&k), "^^");
    }

    #[test]
    fn escape_backspace_and_the_end_of_typing_drop_a_waiting_sign() {
        for vk in [0x1B, 0x08, 0x25] {
            let mut k = AnnotKeys::new(|_| false);
            press(&mut k, 0xDD, dead("\u{b4}"));
            press(&mut k, vk, Typed::default());
            press(&mut k, 0x45, typed("e"));
            assert_eq!(texts(&k), "e", "after {vk:#x}");
        }
        let mut k = AnnotKeys::new(|_| false);
        press(&mut k, 0xDD, dead("\u{b4}"));
        k.drop_dead();
        press(&mut k, 0x45, typed("e"));
        assert_eq!(texts(&k), "e");
    }

}

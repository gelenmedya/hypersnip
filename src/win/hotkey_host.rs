//! The global hotkey, on ONE thread of its own with a hidden window (`RegisterHotKey` posts to a window's queue). There is no tray
//! icon and no menu: HyperSnip has none, so a resident process is only this thread and whatever windows are open. A hotkey press goes
//! to the application as a `()` over a channel.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread::JoinHandle;

use futures::channel::mpsc::UnboundedSender;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, HOT_KEY_MODIFIERS, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, MSG, PostMessageW, PostQuitMessage, RegisterClassW, TranslateMessage, WM_APP,
    WM_CLOSE, WM_DESTROY, WM_HOTKEY, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR};

use crate::hotkey::{self, Hotkey};

const WM_APPLY_HOTKEY: u32 = WM_APP + 2;
const HOTKEY_ID: i32 = 1;

static SENDER: OnceLock<UnboundedSender<()>> = OnceLock::new();
static HWND_OF: AtomicIsize = AtomicIsize::new(0);
static WANTED: Mutex<Option<Hotkey>> = Mutex::new(None);
static REGISTERED: AtomicBool = AtomicBool::new(false);

/// Clears a press of Print Screen left latched from before: the capture field polls the key
/// itself, and a press made before it started waiting must not be taken as the shortcut.
pub fn clear_print_screen() {
    // SAFETY: GetAsyncKeyState takes any virtual-key code and only reads the key state
    unsafe {
        let _ = GetAsyncKeyState(hotkey::PRINT_SCREEN_VK as i32);
    }
}

/// Whether Print Screen was pressed since the last look: Windows hands a window only a
/// key-up for it (and the GPUI backend drops the key), so there is no key-down to listen for.
pub fn print_screen_pressed() -> bool {
    // SAFETY: as above
    unsafe { (GetAsyncKeyState(hotkey::PRINT_SCREEN_VK as i32) as u16 & 0x8001) != 0 }
}

/// The modifier bits held now, as `RegisterHotKey` has them.
pub fn polled_mods() -> u32 {
    // SAFETY: as above
    unsafe {
        let mut mods = 0;
        if GetAsyncKeyState(i32::from(VK_CONTROL.0)) < 0 {
            mods |= hotkey::CTRL;
        }
        if GetAsyncKeyState(i32::from(VK_MENU.0)) < 0 {
            mods |= hotkey::ALT;
        }
        if GetAsyncKeyState(i32::from(VK_SHIFT.0)) < 0 {
            mods |= hotkey::SHIFT;
        }
        if GetAsyncKeyState(i32::from(VK_LWIN.0)) < 0 || GetAsyncKeyState(i32::from(VK_RWIN.0)) < 0 {
            mods |= hotkey::WIN;
        }
        mods
    }
}

/// The thread. Dropping it takes the hotkey away.
pub struct HotkeyHost {
    thread: Option<JoinHandle<()>>,
}

impl HotkeyHost {
    /// Starts the thread. `None` when it could not be started (HyperSnip then has no hotkey, and says so in the log).
    pub fn start(tx: UnboundedSender<()>, hotkey: Option<Hotkey>) -> Option<HotkeyHost> {
        let _ = SENDER.set(tx);
        *WANTED.lock().unwrap_or_else(|p| p.into_inner()) = hotkey;
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<bool>();
        let thread = std::thread::Builder::new()
            .name("hypersnip-hotkey".into())
            .spawn(move || run(ready_tx))
            .map_err(|e| log::warn!("the hotkey thread could not be started: {e}"))
            .ok()?;
        match ready_rx.recv_timeout(std::time::Duration::from_secs(3)) {
            Ok(true) => Some(HotkeyHost { thread: Some(thread) }),
            _ => {
                log::warn!("the hotkey window could not be made");
                None
            }
        }
    }

    /// The hotkey changed in the settings: registered again (or taken off for `None`).
    pub fn set_hotkey(&self, hotkey: Option<Hotkey>) {
        *WANTED.lock().unwrap_or_else(|p| p.into_inner()) = hotkey;
        let hwnd = HWND_OF.load(Ordering::Acquire);
        if hwnd != 0 {
            // SAFETY: a message to our own window
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd as *mut _)), WM_APPLY_HOTKEY, WPARAM(0), LPARAM(0));
            }
        }
    }

    /// Whether the wanted hotkey is registered now (false when none is wanted, and when another program has it).
    pub fn hotkey_registered(&self) -> bool {
        REGISTERED.load(Ordering::Acquire)
    }
}

impl Drop for HotkeyHost {
    fn drop(&mut self) {
        let hwnd = HWND_OF.swap(0, Ordering::AcqRel);
        if hwnd != 0 {
            // SAFETY: a message to our own window; the thread takes the hotkey away and ends
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn module() -> windows::Win32::Foundation::HINSTANCE {
    // SAFETY: the module of this process
    let m = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
    windows::Win32::Foundation::HINSTANCE(m.0)
}

fn apply_hotkey(hwnd: HWND) {
    // SAFETY: our own window and our own id
    unsafe {
        let _ = UnregisterHotKey(Some(hwnd), HOTKEY_ID);
    }
    REGISTERED.store(false, Ordering::Release);
    let want = *WANTED.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(h) = want {
        // (no auto-repeat: a held key is one snip, not a stream of them)
        let ok = unsafe { RegisterHotKey(Some(hwnd), HOTKEY_ID, HOT_KEY_MODIFIERS(h.mods) | MOD_NOREPEAT, h.vk) }.is_ok();
        if !ok {
            log::warn!("the hotkey {} is taken by another program", h.text());
        }
        REGISTERED.store(ok, Ordering::Release);
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_HOTKEY => {
            if let Some(tx) = SENDER.get() {
                let _ = tx.unbounded_send(());
            }
            LRESULT(0)
        }
        WM_APPLY_HOTKEY => {
            apply_hotkey(hwnd);
            LRESULT(0)
        }
        WM_CLOSE => {
            // SAFETY: our own window
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            // SAFETY: taking our own hotkey away
            unsafe {
                let _ = UnregisterHotKey(Some(hwnd), HOTKEY_ID);
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        // SAFETY: the default procedure for what is not ours
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

fn run(ready: std::sync::mpsc::Sender<bool>) {
    let class = HSTRING::from("HyperSnipHotkey");
    // SAFETY: a window class and a hidden window of this thread, a message loop that ends at WM_QUIT
    unsafe {
        let hinst = module();
        let wc = WNDCLASSW { lpfnWndProc: Some(window_proc), hInstance: hinst, lpszClassName: PCWSTR(class.as_ptr()), ..Default::default() };
        if RegisterClassW(&wc) == 0 {
            let _ = ready.send(false);
            return;
        }
        let hwnd = match CreateWindowExW(WS_EX_TOOLWINDOW, PCWSTR(class.as_ptr()), PCWSTR(class.as_ptr()), WS_POPUP, 0, 0, 0, 0, None, None, Some(hinst), None) {
            Ok(h) => h,
            Err(_) => {
                let _ = ready.send(false);
                return;
            }
        };
        HWND_OF.store(hwnd.0 as isize, Ordering::Release);
        apply_hotkey(hwnd);
        let _ = ready.send(true);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(windows))]
compile_error!("HyperSnip is a Windows screen snip tool");

mod annot;
mod args;
mod blocking;
mod glass;
mod hotkey;
mod i18n;
mod i18n_en;
mod look;
mod rect;
mod settings;
mod settings_view;
mod shot;
mod snip;
#[cfg(debug_assertions)]
mod testhook;
mod text;
mod win;

use std::time::Duration;

use futures::StreamExt as _;
use gpui_kit::*;

use win::hotkey_host::HotkeyHost;
use win::single::{Claim, Signal};

/// The hotkey's thread, held so that the hotkey is taken away when the program ends.
struct HotkeyHostGlobal(HotkeyHost);

impl Global for HotkeyHostGlobal {}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    // Disable rf-gpui's multi-frame smooth-scroll splitter so 1 physical wheel notch = 1 exact ScrollEvent.
    gpui_platform_windows::SMOOTH_SCROLL.store(false, std::sync::atomic::Ordering::Relaxed);
    let mut args = args::parse(std::env::args().skip(1));
    // (HyperIsland's Copy button: the clipboard is written and the process ends, nothing else starts)
    if let Some(address) = args.copy.as_deref() {
        if let Err(e) = snip::copy::run(address) {
            log::warn!("copy: {e}");
        }
        return;
    }
    // (a click on a notification: Windows hands over the notification's address first, then it goes the way of `--open`)
    if args.toast_activated {
        let launch = win::activator::receive(Duration::from_secs(10));
        args.open = launch.as_deref().and_then(snip::kept::parse_uri);
        if args.open.is_none() {
            log::warn!("notification click: no snip address came ({launch:?})");
            return;
        }
    }
    i18n::init(args.lang.as_deref());
    let theme = args.theme.as_deref().map(look::rf_settings::ThemePref::from_setting);
    // `--snip` asks the resident HyperSnip to take a snip; a plain start (or `--settings`) asks it to show its settings; `--resident`
    // (the sign-in start) asks it for nothing. With none resident, a snip is taken by this process alone, which ends after it.
    let signal = if let Some(id) = args.open {
        Signal::Open(id)
    } else if args.snip {
        Signal::Snip
    } else if args.resident {
        Signal::Nothing
    } else {
        Signal::Show
    };
    let (signals, replaced) = match win::single::claim(signal) {
        Claim::Shown => return,
        Claim::First(rx) => (Some(rx), false),
        Claim::Replaced(rx) => (Some(rx), true),
        Claim::Alone => (None, false),
    };
    // (an older version left running after an update was ended for this start: with a hotkey set this one stays in its place to
    // hold it, whatever it was started for)
    let asked = args.snip || args.open.is_some();
    let resident = !asked || (replaced && !settings::load().hotkey.is_empty());
    let delay = Duration::from_secs(u64::from(args.delay));

    // No window is the normal state of this program (the resident one has none; a snip's overlay closes before its notice opens): on
    // Windows GPUI would end the program with the last window, so it is only ended on purpose (`shot::ended`, `settings_closed`).
    gpui_kit::application().with_assets(gpui_kit::assets::AllAssets).with_quit_mode(QuitMode::Explicit).run(move |cx| {
        crate::annot::gdi_text::register_gdi_fonts();
        if let Err(e) = cx.text_system().add_fonts(crate::annot::gdi_text::gpui_font_bytes()) {
            log::warn!("bundled fonts could not be added to GPUI: {e:#}");
        }
        gpui_kit::init(cx);
        cx.set_global(settings::load());
        look::install(cx, theme, resident);
        if let Some(mut signals) = signals {
            cx.spawn(async move |cx| {
                while let Some(signal) = signals.next().await {
                    cx.update(|cx| match signal {
                        Signal::Snip => shot::start(cx),
                        Signal::Open(id) => shot::revisit(id, cx),
                        Signal::Show if resident => settings_view::open(cx),
                        // (hypersnip started from Start while a snip of rustyfiles' Win+Shift+S holds the pipe: this one shows them)
                        Signal::Show => shot::settings_here(cx),
                        Signal::Nothing => {}
                    });
                }
            })
            .detach();
        }
        if !resident {
            match args.open {
                Some(id) => shot::run_standalone_open(id, cx),
                None => shot::run_standalone(delay, cx),
            }
            return;
        }
        // (a plain start shows the settings; the sign-in start shows nothing; a start that took an old version's place does what it
        // was started for)
        run_resident(!args.resident && !asked, args.companion, cx);
        if let Some(id) = args.open {
            shot::revisit(id, cx);
        } else if args.snip && delay.is_zero() {
            shot::start(cx);
        } else if args.snip {
            shot::start_after(delay, cx);
        }
    });
}

/// A plain start, the sign-in start, or RustyFiles' companion start: holds the hotkey (if any) and opens settings on a plain start.
/// In companion mode (`--companion`), HyperSnip stays resident even without its own hotkey and does not touch the Run Registry entry.
fn run_resident(open_settings: bool, companion: bool, cx: &mut App) {
    let (tx, mut rx) = futures::channel::mpsc::unbounded::<()>();
    let hotkey = hotkey::Hotkey::parse(&cx.global::<settings::Settings>().hotkey);
    match HotkeyHost::start(tx, hotkey) {
        Some(host) => cx.set_global(HotkeyHostGlobal(host)),
        None => log::warn!("running without a hotkey"),
    }
    cx.spawn(async move |cx| {
        while rx.next().await.is_some() {
            cx.update(shot::start);
        }
    })
    .detach();
    if companion {
        if open_settings {
            settings_view::open(cx);
        }
        return;
    }
    // (started by Windows with nothing to hold: a stale entry, or a hotkey cleared by hand in the file: it ends once its entry is gone)
    let end_after = !open_settings && hotkey.is_none();
    sync_autostart(hotkey.is_some(), end_after, cx);
    if open_settings {
        settings_view::open(cx);
    }
}

/// "Start with Windows" has no purpose without a hotkey, and an entry from before `--resident` would pop the settings window up at
/// every sign-in: the entry is brought in line with the settings (written again with `--resident`, or taken away). A test copy leaves
/// the user's real entry alone: it would point it at itself.
fn sync_autostart(has_hotkey: bool, then_quit: bool, cx: &mut App) {
    let test_copy = std::env::var_os("HYPERSNIP_CONFIG_DIR").is_some();
    let exe = std::env::current_exe().unwrap_or_default();
    cx.spawn(async move |cx| {
        if !test_copy {
            blocking::run("hypersnip-autostart-sync", move || {
                if win::autostart::is_on() {
                    let _ = win::autostart::set(has_hotkey, &exe);
                }
            })
            .await;
        }
        if then_quit {
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}

/// The settings window changed the hotkey (or cleared it).
pub fn hotkey_changed(cx: &mut App) {
    let hk = hotkey::Hotkey::parse(&cx.global::<settings::Settings>().hotkey);
    if let Some(host) = cx.try_global::<HotkeyHostGlobal>() {
        host.0.set_hotkey(hk);
    }
    // (a cleared hotkey with no window open leaves nothing to keep the process for)
    shot::end_when_idle(hk.is_none() && !settings_view::is_open(cx), cx);
}

/// The settings window was closed: with a hotkey the process stays to hold it, without one it ends.
pub fn settings_closed(cx: &mut App) {
    if shot::only_settings() {
        cx.quit();
        return;
    }
    let none = cx.global::<settings::Settings>().hotkey.is_empty();
    shot::end_when_idle(none, cx);
}

/// Whether the hotkey's thread holds the wanted hotkey now (false when none is wanted).
pub fn hotkey_registered(cx: &App) -> bool {
    cx.try_global::<HotkeyHostGlobal>().is_some_and(|h| h.0.hotkey_registered())
}

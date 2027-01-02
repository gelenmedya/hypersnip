//! Command line. rustyfiles starts the add-on with `--lang <code>` and `--theme <system|light|dark|black>`, and a snip with `--snip`
//! (its Win+Shift+S, its control centre's button); both `--lang ru-RU` and `--lang=ru-RU` are read. Anything else is ignored, so a
//! newer rustyfiles that passes more does not stop an older add-on from starting.

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Args {
    pub lang: Option<String>,
    /// rustyfiles' `theme` setting; used while its settings.toml can't be found (see `look::watch`).
    pub theme: Option<String>,
    /// `--snip`: take a snip (in the resident HyperSnip when there is one, else in a process of its own that ends after it).
    pub snip: bool,
    /// `--delay <seconds>`: wait this long before the snip (0 to 60).
    pub delay: u32,
    /// `--settings`: open the settings window (what a plain start does too; kept so older callers still work).
    pub settings: bool,
    /// `--resident`: what "Start with Windows" runs. No window opens; the process stays only to hold the hotkey, and ends at once when
    /// there is none.
    pub resident: bool,
    /// `--companion`: started by rustyfiles to stay resident in the background waiting for `--snip` pipe signals even without its own hotkey.
    pub companion: bool,
    /// `--open hypersnip:snip/<id>`: what a click on the Windows notification starts. Opens that kept snip again for drawing and
    /// saving (in the resident HyperSnip when there is one). Only the number is taken from the address.
    pub open: Option<u64>,
    /// `--toast-activated`: started by Windows for a click on a notification (`win::activator`); the snip to open comes from it.
    pub toast_activated: bool,
    /// `--copy <address>`: puts that snip or GIF on the clipboard again and ends, no window (`snip::copy`; HyperIsland's Copy button).
    pub copy: Option<String>,
}

/// The longest delay a command line may ask for.
pub const MAX_DELAY: u32 = 60;

pub fn parse(args: impl IntoIterator<Item = String>) -> Args {
    let mut out = Args::default();
    let mut it = args.into_iter().peekable();
    while let Some(a) = it.next() {
        let (name, inline) = match a.split_once('=') {
            Some((n, v)) => (n.to_string(), Some(v.to_string())),
            None => (a, None),
        };
        match name.as_str() {
            "--snip" => out.snip = true,
            "--settings" => out.settings = true,
            "--resident" => out.resident = true,
            "--companion" => out.companion = true,
            "--toast-activated" => out.toast_activated = true,
            "--copy" => out.copy = inline.or_else(|| it.next_if(|v| !v.starts_with("--"))).filter(|v| !v.is_empty()),
            "--open" => {
                out.open = inline.or_else(|| it.next_if(|v| !v.starts_with("--"))).and_then(|v| crate::snip::kept::parse_uri(&v));
            }
            "--delay" => {
                let value = inline.or_else(|| it.next_if(|v| !v.starts_with("--")));
                out.delay = value.and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(0).min(MAX_DELAY);
            }
            "--lang" | "--theme" => {
                let slot = if name == "--lang" { &mut out.lang } else { &mut out.theme };
                // a missing value leaves the next option where it is
                *slot = inline.or_else(|| it.next_if(|v| !v.starts_with("--"))).filter(|v| !v.is_empty());
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(a: &[&str]) -> Args {
        parse(a.iter().map(|s| s.to_string()))
    }

    #[test]
    fn a_plain_start_asks_for_nothing() {
        assert_eq!(p(&[]), Args::default());
    }

    #[test]
    fn snip_and_its_options_are_read() {
        let a = p(&["--snip", "--lang", "ru-RU", "--theme=black"]);
        assert!(a.snip);
        assert_eq!((a.lang.as_deref(), a.theme.as_deref()), (Some("ru-RU"), Some("black")));
        assert_eq!(a.delay, 0);
    }

    #[test]
    fn the_delay_takes_a_number_both_ways_and_is_held_to_a_minute() {
        assert_eq!(p(&["--snip", "--delay", "5"]).delay, 5);
        assert_eq!(p(&["--snip", "--delay=10"]).delay, 10);
        assert_eq!(p(&["--delay", "9999"]).delay, MAX_DELAY);
        assert_eq!(p(&["--delay", "soon"]).delay, 0);
        assert_eq!(p(&["--delay", "--snip"]), Args { snip: true, ..Args::default() }, "a missing value leaves the next option where it is");
    }

    #[test]
    fn unknown_and_missing_values_are_ignored() {
        assert_eq!(p(&["--future", "x", "--lang"]), Args::default());
        assert_eq!(p(&["--lang", "--theme", "dark"]).lang, None);
        assert_eq!(p(&["--lang", "--theme", "dark"]).theme.as_deref(), Some("dark"));
        assert!(p(&["--settings"]).settings);
        assert!(p(&["--resident", "--theme", "dark"]).resident);
    }

    #[test]
    fn companion_flag_pairs_with_resident() {
        let a = p(&["--resident", "--companion"]);
        assert!(a.resident);
        assert!(a.companion);
    }

    #[test]
    fn open_takes_a_snip_address_and_nothing_else() {
        assert_eq!(p(&["--open", "hypersnip:snip/42"]).open, Some(42));
        assert_eq!(p(&["--open=hypersnip:snip/42/"]).open, Some(42));
        assert_eq!(p(&["--open", r"C:\x.png"]).open, None);
        assert_eq!(p(&["--open", "--snip"]), Args { snip: true, ..Args::default() });
    }
}

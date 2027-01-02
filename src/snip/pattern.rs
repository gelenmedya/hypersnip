//! The sub folder pattern of the save folder (`%y-%mo`, ShareX's names for the parts): what it expands to, pure, and the two things it
//! asks Windows and the disk for (the month's and the day's name, the running number).
//!
//! What comes out is always a path INSIDE the save folder: each part between `\` or `/` is made a legal folder name, and `.`, `..` and
//! empty parts are dropped. An unknown `%word` stays as it is.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher as _, Hasher as _};
use std::path::PathBuf;
use std::sync::Mutex;

use super::save::LocalTime;

/// What the pattern needs besides the time.
#[derive(Clone, Debug, Default)]
pub struct Vars {
    /// The month's and the weekday's name in the user's Windows language.
    pub month: String,
    pub weekday: String,
    pub computer: String,
    pub user: String,
    /// The running number this expansion gets.
    pub number: u32,
}

/// The parts, by the group of the insert menu. `{n}` after a running number pads it, after a random part repeats it.
pub const DATE: [&str; 13] = ["%y", "%yy", "%mo", "%mon", "%mon2", "%w", "%w2", "%wy", "%d", "%h", "%mi", "%s", "%pm"];
pub const NUMBERS: [&str; 3] = ["%i", "%ia", "%ix"];
pub const RANDOM: [&str; 4] = ["%rn", "%ra", "%rx", "%guid"];
pub const COMPUTER: [&str; 2] = ["%cn", "%un"];

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const WEEKDAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
/// The most a `{n}` can ask for.
const MOST: usize = 32;

pub fn uses_number(pattern: &str) -> bool {
    let mut rest = pattern;
    while let Some(at) = rest.find('%') {
        rest = &rest[at..];
        match token_at(rest) {
            Some(t) if NUMBERS.contains(&t) => return true,
            Some(t) => rest = &rest[t.len()..],
            None => rest = &rest[1..],
        }
    }
    false
}

/// The longest token `s` begins with (`%mon2` before `%mon` before `%mo`).
fn token_at(s: &str) -> Option<&'static str> {
    DATE.iter().chain(&NUMBERS).chain(&RANDOM).chain(&COMPUTER).copied().filter(|t| s.starts_with(t)).max_by_key(|t| t.len())
}

/// Monday is 0.
fn weekday(t: &LocalTime) -> u32 {
    const SHIFT: [u32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let month = usize::from(t.month.clamp(1, 12)) - 1;
    let y = u32::from(t.year) - u32::from(month < 2);
    (y + y / 4 - y / 100 + y / 400 + SHIFT[month] + u32::from(t.day) + 6) % 7
}

/// The ISO 8601 week: weeks begin on Monday and belong to the year their Thursday is in.
fn week(t: &LocalTime) -> u32 {
    const BEFORE: [u32; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    let leap = |y: u32| (y.is_multiple_of(4) && !y.is_multiple_of(100)) || y.is_multiple_of(400);
    let year = u32::from(t.year);
    let month = usize::from(t.month.clamp(1, 12)) - 1;
    let ordinal = BEFORE[month] + u32::from(t.day) + u32::from(month > 1 && leap(year));
    // the Thursday of this week, as a day of `year`
    let thursday = ordinal as i32 + 3 - weekday(t) as i32;
    let days = |y: u32| if leap(y) { 366 } else { 365 };
    let thursday = if thursday < 1 {
        thursday + days(year - 1)
    } else if thursday > days(year) {
        thursday - days(year)
    } else {
        thursday
    };
    (thursday as u32 - 1) / 7 + 1
}

fn base36(mut n: u32) -> String {
    let mut out = Vec::new();
    loop {
        out.push(char::from_digit(n % 36, 36).unwrap_or('0'));
        n /= 36;
        if n == 0 {
            break out.iter().rev().collect();
        }
    }
}

fn random() -> u64 {
    // (every `RandomState` is keyed differently: good enough for a folder name, and no crate for it)
    RandomState::new().build_hasher().finish()
}

fn random_chars(n: usize, alphabet: &[u8]) -> String {
    (0..n).map(|_| char::from(alphabet[(random() % alphabet.len() as u64) as usize])).collect()
}

/// `{n}` at the start of `s`: the number and how many bytes it took.
fn count(s: &str) -> Option<(usize, usize)> {
    let inner = s.strip_prefix('{')?;
    let end = inner.find('}')?;
    Some((inner[..end].parse::<usize>().ok()?.min(MOST), end + 2))
}

fn value(token: &str, n: Option<usize>, t: &LocalTime, v: &Vars) -> String {
    let month = usize::from(t.month.clamp(1, 12)) - 1;
    let day = weekday(t) as usize;
    let or = |name: &str, english: &str| if name.is_empty() { english.to_string() } else { name.to_string() };
    let padded = |s: String| format!("{s:0>width$}", width = n.unwrap_or(0));
    match token {
        "%y" => format!("{:04}", t.year),
        "%yy" => format!("{:02}", t.year % 100),
        "%mo" => format!("{:02}", t.month),
        "%mon" => or(&v.month, MONTHS[month]),
        "%mon2" => MONTHS[month].to_string(),
        "%w" => or(&v.weekday, WEEKDAYS[day]),
        "%w2" => WEEKDAYS[day].to_string(),
        "%wy" => format!("{:02}", week(t)),
        "%d" => format!("{:02}", t.day),
        "%h" => format!("{:02}", t.hour),
        "%mi" => format!("{:02}", t.minute),
        "%s" => format!("{:02}", t.second),
        "%pm" => if t.hour < 12 { "AM" } else { "PM" }.to_string(),
        "%i" => padded(v.number.to_string()),
        "%ia" => padded(base36(v.number)),
        "%ix" => padded(format!("{:x}", v.number)),
        "%rn" => random_chars(n.unwrap_or(1), b"0123456789"),
        "%ra" => random_chars(n.unwrap_or(1), b"0123456789abcdefghijklmnopqrstuvwxyz"),
        "%rx" => random_chars(n.unwrap_or(1), b"0123456789abcdef"),
        "%guid" => [8, 4, 4, 4, 12].map(|n| random_chars(n, b"0123456789abcdef")).join("-"),
        "%cn" => v.computer.clone(),
        "%un" => v.user.clone(),
        _ => token.to_string(),
    }
}

/// One part of the path as a folder name Windows takes; `None` for nothing, `.` and `..`.
fn folder_name(part: &str) -> Option<String> {
    let clean: String = part.chars().map(|c| if c.is_control() || "<>:\"|?*".contains(c) { '_' } else { c }).collect();
    // (Windows drops dots and spaces at the end of a name)
    let clean = clean.trim().trim_end_matches(['.', ' ']);
    if clean.is_empty() {
        return None;
    }
    let base = clean.split('.').next().unwrap_or("").to_ascii_uppercase();
    let numbered = base.len() == 4 && (base.starts_with("COM") || base.starts_with("LPT")) && base.ends_with(|c: char| c.is_ascii_digit());
    let reserved = numbered || matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL");
    Some(if reserved { format!("_{clean}") } else { clean.to_string() })
}

/// The relative folder `pattern` names at `t`; empty when it names none.
pub fn expand(pattern: &str, t: &LocalTime, v: &Vars) -> PathBuf {
    let mut out = String::new();
    let mut rest = pattern;
    while let Some(at) = rest.find('%') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(token) = token_at(rest) else {
            out.push('%');
            rest = &rest[1..];
            continue;
        };
        rest = &rest[token.len()..];
        let takes_count = NUMBERS.contains(&token) || (token != "%guid" && RANDOM.contains(&token));
        let n = takes_count.then(|| count(rest)).flatten();
        if let Some((_, used)) = n {
            rest = &rest[used..];
        }
        // (a name from the computer is one part: a separator in it makes no folder)
        out.push_str(&value(token, n.map(|(n, _)| n), t, v).replace(['\\', '/'], "_"));
    }
    out.push_str(rest);
    out.split(['\\', '/']).filter_map(folder_name).collect()
}

/// The month's or the weekday's name in the user's Windows language (`format`: `MMMM` or `dddd`); empty when Windows gives none.
fn local_name(t: &LocalTime, format: windows::core::PCWSTR) -> String {
    use windows::Win32::Foundation::SYSTEMTIME;
    use windows::Win32::Globalization::{ENUM_DATE_FORMATS_FLAGS, GetDateFormatEx};
    let time = SYSTEMTIME { wYear: t.year, wMonth: t.month, wDay: t.day, ..Default::default() };
    let mut buf = [0u16; 80];
    // (a null locale name is the user's own)
    let n = unsafe { GetDateFormatEx(windows::core::PCWSTR::null(), ENUM_DATE_FORMATS_FLAGS(0), Some(&time), format, Some(&mut buf), windows::core::PCWSTR::null()) };
    String::from_utf16_lossy(&buf[..usize::try_from(n - 1).unwrap_or(0)])
}

/// The values for `t`, with `number` as the running number.
pub fn vars(t: &LocalTime, number: u32) -> Vars {
    let env = |name: &str| std::env::var(name).unwrap_or_default();
    Vars { month: local_name(t, windows::core::w!("MMMM")), weekday: local_name(t, windows::core::w!("dddd")), computer: env("COMPUTERNAME"), user: env("USERNAME"), number }
}

/// The file that holds the last running number given out.
fn counter_file() -> Option<PathBuf> {
    crate::settings::config_dir().map(|d| d.join("counter.txt"))
}

/// The number the next snip will get. Reads the disk: not on the interface thread.
pub fn peek_number() -> u32 {
    counter_file().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|s| s.trim().parse::<u32>().ok()).unwrap_or(0).saturating_add(1)
}

/// Gives out the next number. Writes the disk: not on the interface thread.
pub fn take_number() -> u32 {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|p| p.into_inner());
    let n = peek_number();
    if let Some(f) = counter_file() {
        let written = f.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&f, n.to_string()));
        if let Err(e) = written {
            log::warn!("snip: the running number could not be kept: {e}");
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: LocalTime = LocalTime { year: 2026, month: 12, day: 31, hour: 15, minute: 7, second: 9 };

    fn vars() -> Vars {
        Vars { month: "Dezember".into(), weekday: "Donnerstag".into(), computer: "BOX".into(), user: "ann".into(), number: 42 }
    }

    fn text(pattern: &str) -> String {
        expand(pattern, &T, &vars()).to_string_lossy().replace('\\', "/")
    }

    #[test]
    fn the_date_and_time_parts() {
        assert_eq!(text("%y-%mo"), "2026-12");
        assert_eq!(text("%yy.%mo.%d %h-%mi-%s %pm"), "26.12.31 15-07-09 PM");
        assert_eq!(text(r"%mon\%mon2/%w %w2"), "Dezember/December/Donnerstag Thursday");
        assert_eq!(text("KW%wy"), "KW53");
    }

    #[test]
    fn the_week_is_the_iso_week_at_the_turn_of_the_year() {
        let at = |year, month, day| week(&LocalTime { year, month, day, ..T });
        assert_eq!(at(2027, 1, 1), 53);
        assert_eq!(at(2027, 1, 4), 1);
        assert_eq!(at(2024, 12, 30), 1);
        assert_eq!(at(2028, 3, 1), 9);
    }

    #[test]
    fn numbers_random_and_computer_parts() {
        assert_eq!(text("%i_%i{4}_%ix_%ia"), "42_0042_2a_16");
        assert_eq!(text("%cn-%un"), "BOX-ann");
        assert_eq!(text("%rn{6}").len(), 6);
        assert_eq!(text("%guid").len(), 36);
        assert!(uses_number("a%ix") && !uses_number("%y %rn 50% i"));
    }

    #[test]
    fn the_folder_stays_inside_the_save_folder_and_is_a_legal_name() {
        assert_eq!(text(r"..\..\%y"), "2026");
        assert_eq!(text(r"C:\x"), "C_/x");
        assert_eq!(text(r"\\a//b\. \c. "), "a/b/c");
        assert_eq!(text("a<b>|c?"), "a_b__c_");
        assert_eq!(text("CON/com1"), "_CON/_com1");
        assert_eq!(text("100% %zz"), "100% %zz");
        assert_eq!(text(""), "");
    }
}

//! HyperSnip's own settings, `settings.toml` in its config folder (`HYPERSNIP_CONFIG_DIR` for test copies, else `%APPDATA%\hypersnip`).
//! Read key by key, so a value a newer version wrote (or a typo) falls back to its default and never throws the rest away. Everything
//! here is off or empty by default: a fresh install copies to the clipboard and does nothing else.

use std::path::{Path, PathBuf};

use gpui_kit::Global;

use crate::snip::pattern;
use crate::snip::save::LocalTime;

/// The picture format of a saved snip. The clipboard gets a PNG and the old bitmap formats whatever this says, unless
/// [`Settings::copy_file`] is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Format {
    #[default]
    Png,
    Jpeg,
    /// Written lossless: the image crate has no lossy WebP encoder, so the quality setting does not apply to it.
    Webp,
}

impl Format {
    pub const ALL: [Format; 3] = [Format::Png, Format::Jpeg, Format::Webp];

    pub fn code(self) -> &'static str {
        match self {
            Format::Png => "png",
            Format::Jpeg => "jpeg",
            Format::Webp => "webp",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Format::Jpeg => "jpg",
            other => other.code(),
        }
    }

    pub fn from_code(code: &str) -> Option<Format> {
        match code.trim().to_ascii_lowercase().as_str() {
            "png" => Some(Format::Png),
            "jpeg" | "jpg" => Some(Format::Jpeg),
            "webp" => Some(Format::Webp),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Format::Png => "PNG",
            Format::Jpeg => "JPEG",
            Format::Webp => "WebP",
        }
    }
}

/// What follows a finished snip. A snip that went wrong always says so, in the notice (or the Windows notification), whatever
/// this is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AfterSnip {
    /// HyperSnip's own notice, with Save (the way it always was).
    #[default]
    Notice,
    /// A Windows notification; the notice when Windows does not show it.
    Windows,
    /// Nothing.
    Nothing,
}

impl AfterSnip {
    pub const ALL: [AfterSnip; 3] = [AfterSnip::Notice, AfterSnip::Windows, AfterSnip::Nothing];

    pub fn code(self) -> &'static str {
        match self {
            AfterSnip::Notice => "notice",
            AfterSnip::Windows => "windows",
            AfterSnip::Nothing => "nothing",
        }
    }

    pub fn from_code(code: &str) -> Option<AfterSnip> {
        AfterSnip::ALL.into_iter().find(|a| a.code() == code.trim().to_ascii_lowercase())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Where snips are saved; empty is `Pictures\Screenshots`.
    pub save_dir: String,
    /// Snips are sorted into sub folders of the save folder, named by `sub_folder` (off by default).
    pub sub_folder_on: bool,
    /// The sub folder pattern (`snip::pattern`).
    pub sub_folder: String,
    /// Last folder picked in the "Save As" dialog; empty falls back to `save_folder()`.
    pub last_save_as_dir: String,
    /// Save every snip without asking (the notice's Save button is then not offered).
    pub autosave: bool,
    /// A region is copied as soon as it is drawn, with no annotation step (the way Snipping Tool's Win+Shift+S works). Off: the
    /// annotation bar comes up and Enter or Ctrl+C finishes the snip.
    pub instant: bool,
    /// While a region is chosen, a loupe beside the pointer shows the pixels around it (`shot/loupe.rs`). Off by default; the arrow
    /// keys move the pointer with or without it.
    pub snip_loupe: bool,
    pub format: Format,
    /// JPEG quality, 1 to 100.
    pub quality: u8,
    /// The clipboard gets the snip as a file in `format`, not as a picture: a picture is pasted as a PNG of the full size, which can
    /// be many times the JPEG. Off by default, as programs that only take pictures (Paint) can't paste a file.
    pub copy_file: bool,
    /// The global hotkey as `hotkey::Hotkey::text` writes it; empty is none.
    pub hotkey: String,
    /// Remembered for the settings window; the registry's `Run` value is what really starts it (`win::autostart`).
    pub start_with_windows: bool,
    pub after_snip: AfterSnip,
    /// The short sound when a snip is taken: rustyfiles' built-in snip played it (on by default), and after rustyfiles hands its
    /// Win+Shift+S to hypersnip the snip should sound the same (2026-12-20: "the screenshot sound is gone").
    pub sound: bool,
    /// How long the toolbar's GIF recording runs, seconds (`snip::gif::MIN_SECONDS` to `MAX_SECONDS`); its Stop button ends it
    /// sooner.
    pub gif_seconds: u8,
    /// BCP-47 tag for Windows OCR (`en-US`, `ru`, ...); empty uses the user's Windows profile languages.
    pub ocr_language: String,
    /// Open the OCR preview automatically after each snip (off by default).
    pub auto_ocr: bool,
    /// A pinned picture has no line around it (issue 21).
    pub pin_borderless: bool,
    /// Texts and marker labels read a small markdown set (`annot/markup.rs`). Off by default: every sign is shown as typed.
    pub markdown: bool,
}

pub const DEFAULT_QUALITY: u8 = 90;
pub const DEFAULT_SUB_FOLDER: &str = "%y-%mo";

impl Default for Settings {
    fn default() -> Self {
        Settings {
            save_dir: String::new(),
            sub_folder_on: false,
            sub_folder: DEFAULT_SUB_FOLDER.into(),
            last_save_as_dir: String::new(),
            autosave: false,
            instant: false,
            snip_loupe: false,
            format: Format::Png,
            quality: DEFAULT_QUALITY,
            copy_file: false,
            hotkey: String::new(),
            start_with_windows: false,
            after_snip: AfterSnip::Notice,
            sound: true,
            gif_seconds: 5,
            ocr_language: String::new(),
            auto_ocr: false,
            pin_borderless: false,
            markdown: false,
        }
    }
}

impl Global for Settings {}

impl Settings {
    pub fn parse(text: &str) -> Result<Settings, String> {
        let table: toml::Table = text.parse().map_err(|e: toml::de::Error| e.to_string())?;
        let mut s = Settings::default();
        if let Some(v) = table.get("save_dir").and_then(|v| v.as_str()) {
            s.save_dir = v.trim().to_string();
        }
        if let Some(v) = table.get("sub_folder_on").and_then(|v| v.as_bool()) {
            s.sub_folder_on = v;
        }
        if let Some(v) = table.get("sub_folder").and_then(|v| v.as_str()) {
            s.sub_folder = v.trim().to_string();
        }
        if let Some(v) = table.get("last_save_as_dir").and_then(|v| v.as_str()) {
            s.last_save_as_dir = v.trim().to_string();
        }
        if let Some(v) = table.get("autosave").and_then(|v| v.as_bool()) {
            s.autosave = v;
        }
        if let Some(v) = table.get("instant").and_then(|v| v.as_bool()) {
            s.instant = v;
        }
        if let Some(v) = table.get("snip_loupe").and_then(|v| v.as_bool()) {
            s.snip_loupe = v;
        }
        if let Some(f) = table.get("format").and_then(|v| v.as_str()).and_then(Format::from_code) {
            s.format = f;
        }
        if let Some(q) = table.get("quality").and_then(|v| v.as_integer()) {
            s.quality = q.clamp(1, 100) as u8;
        }
        if let Some(v) = table.get("copy_file").and_then(|v| v.as_bool()) {
            s.copy_file = v;
        }
        if let Some(v) = table.get("hotkey").and_then(|v| v.as_str()) {
            // (only a hotkey that parses is kept: the file is read by a process that registers it)
            if crate::hotkey::Hotkey::parse(v).is_some() {
                s.hotkey = v.trim().to_string();
            }
        }
        if let Some(v) = table.get("start_with_windows").and_then(|v| v.as_bool()) {
            s.start_with_windows = v;
        }
        if let Some(a) = table.get("after_snip").and_then(|v| v.as_str()).and_then(AfterSnip::from_code) {
            s.after_snip = a;
        }
        if let Some(v) = table.get("sound").and_then(|v| v.as_bool()) {
            s.sound = v;
        }
        if let Some(v) = table.get("gif_seconds").and_then(|v| v.as_integer()) {
            s.gif_seconds = v.clamp(i64::from(crate::snip::gif::MIN_SECONDS), i64::from(crate::snip::gif::MAX_SECONDS)) as u8;
        }
        if let Some(v) = table.get("ocr_language").and_then(|v| v.as_str()) {
            s.ocr_language = v.trim().to_string();
        }
        if let Some(v) = table.get("auto_ocr").and_then(|v| v.as_bool()) {
            s.auto_ocr = v;
        }
        if let Some(v) = table.get("pin_borderless").and_then(|v| v.as_bool()) {
            s.pin_borderless = v;
        }
        if let Some(v) = table.get("markdown").and_then(|v| v.as_bool()) {
            s.markdown = v;
        }
        Ok(s)
    }

    pub fn to_toml(&self) -> String {
        let mut t = toml::Table::new();
        t.insert("save_dir".into(), self.save_dir.clone().into());
        t.insert("sub_folder_on".into(), self.sub_folder_on.into());
        t.insert("sub_folder".into(), self.sub_folder.clone().into());
        if !self.last_save_as_dir.is_empty() {
            t.insert("last_save_as_dir".into(), self.last_save_as_dir.clone().into());
        }
        t.insert("autosave".into(), self.autosave.into());
        t.insert("instant".into(), self.instant.into());
        t.insert("snip_loupe".into(), self.snip_loupe.into());
        t.insert("format".into(), self.format.code().into());
        t.insert("quality".into(), i64::from(self.quality).into());
        t.insert("copy_file".into(), self.copy_file.into());
        t.insert("hotkey".into(), self.hotkey.clone().into());
        t.insert("start_with_windows".into(), self.start_with_windows.into());
        t.insert("after_snip".into(), self.after_snip.code().into());
        t.insert("sound".into(), self.sound.into());
        t.insert("gif_seconds".into(), i64::from(self.gif_seconds).into());
        t.insert("ocr_language".into(), self.ocr_language.clone().into());
        t.insert("auto_ocr".into(), self.auto_ocr.into());
        t.insert("pin_borderless".into(), self.pin_borderless.into());
        t.insert("markdown".into(), self.markdown.into());
        t.to_string()
    }

    /// The folder snips go to: the chosen one, else `Pictures\Screenshots`. The shell is asked, so call it from a worker thread.
    pub fn save_folder(&self) -> Option<PathBuf> {
        if !self.save_dir.is_empty() {
            return Some(PathBuf::from(&self.save_dir));
        }
        crate::snip::save::screenshots_dir()
    }

    /// The pattern in use: an emptied field means the default one.
    pub fn sub_pattern(&self) -> &str {
        if self.sub_folder.is_empty() { DEFAULT_SUB_FOLDER } else { &self.sub_folder }
    }

    /// The folder a file saved at `now` goes to: the save folder, or its sub folder by the pattern. A pattern with a running number
    /// uses one up, so ask once per file, from a worker thread.
    pub fn target_folder(&self, now: &LocalTime) -> Option<PathBuf> {
        let base = self.save_folder()?;
        if !self.sub_folder_on {
            return Some(base);
        }
        let number = if pattern::uses_number(self.sub_pattern()) { pattern::take_number() } else { 0 };
        Some(base.join(pattern::expand(self.sub_pattern(), now, &pattern::vars(now, number))))
    }

    /// Initial folder for the "Save As" dialog. With sub folders on, the one the pattern names now (the save folder while it is not
    /// there yet); else the last picked folder if it still exists, else [`Self::save_folder`].
    pub fn save_as_initial_dir(&self) -> Option<PathBuf> {
        if self.sub_folder_on {
            let base = self.save_folder()?;
            let now = crate::snip::save::local_time();
            let number = if pattern::uses_number(self.sub_pattern()) { pattern::peek_number() } else { 0 };
            let sub = base.join(pattern::expand(self.sub_pattern(), &now, &pattern::vars(&now, number)));
            return Some(if sub.is_dir() { sub } else { base });
        }
        if !self.last_save_as_dir.is_empty() {
            let p = PathBuf::from(&self.last_save_as_dir);
            if p.is_dir() {
                return Some(p);
            }
        }
        self.save_folder()
    }
}

/// HyperSnip's settings folder.
pub fn config_dir() -> Option<PathBuf> {
    config_dir_from(std::env::var_os("HYPERSNIP_CONFIG_DIR"), std::env::var_os("APPDATA"))
}

fn config_dir_from(override_dir: Option<std::ffi::OsString>, appdata: Option<std::ffi::OsString>) -> Option<PathBuf> {
    match override_dir.filter(|d| !d.is_empty()) {
        Some(d) => Some(PathBuf::from(d)),
        None => appdata.filter(|d| !d.is_empty()).map(|d| PathBuf::from(d).join("hypersnip")),
    }
}

fn file() -> Option<PathBuf> {
    config_dir().map(|d| d.join("settings.toml"))
}

/// Reads the file; a missing or broken one is the defaults (a broken one is logged).
pub fn load() -> Settings {
    let Some(path) = file() else { return Settings::default() };
    match std::fs::read_to_string(&path) {
        Ok(text) => Settings::parse(&text).unwrap_or_else(|e| {
            log::warn!("{}: {e}", path.display());
            Settings::default()
        }),
        Err(_) => Settings::default(),
    }
}

/// Changes the settings in memory and writes them on a worker thread (the snip's toolbar does; the settings window waits a moment
/// first, for typing).
pub fn update(cx: &mut gpui_kit::App, f: impl FnOnce(&mut Settings)) {
    gpui_kit::BorrowAppContext::update_global::<Settings, _>(cx, |s, _| f(s));
    let s = cx.global::<Settings>().clone();
    cx.background_executor()
        .spawn(async move {
            if let Err(e) = save(&s) {
                log::warn!("the settings could not be written: {e}");
            }
        })
        .detach();
}

/// Reads the file again on a worker thread and takes what it says, when it differs: another program may have written it (rustyfiles'
/// add-on page has a switch for `instant`).
pub fn reload(cx: &mut gpui_kit::App) {
    cx.spawn(async move |cx| {
        let read = cx.background_executor().spawn(async { load() }).await;
        cx.update(|cx| {
            if cx.try_global::<Settings>() != Some(&read) {
                cx.set_global(read);
                cx.refresh_windows();
            }
        });
    })
    .detach();
}

/// Writes the file through a temporary one, so a crash in the middle leaves the old settings.
pub fn save(s: &Settings) -> std::io::Result<()> {
    let Some(path) = file() else { return Err(std::io::Error::other("no settings folder")) };
    write_atomic(&path, &s.to_toml())
}

fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_do_nothing_beyond_the_clipboard() {
        let s = Settings::default();
        assert!(!s.autosave && !s.instant && !s.snip_loupe && !s.copy_file && !s.start_with_windows && !s.pin_borderless);
        assert!(s.sound, "the snip sound is on until turned off, as in rustyfiles' built-in snip");
        assert!(s.hotkey.is_empty() && s.save_dir.is_empty());
        assert_eq!((s.format, s.quality), (Format::Png, 90));
        assert_eq!(Settings::parse("").unwrap(), s);
    }

    #[test]
    fn it_round_trips() {
        let s = Settings { save_dir: r"D:\shots".into(), sub_folder_on: true, sub_folder: r"%y\%mo".into(), last_save_as_dir: r"E:\other".into(), autosave: true, instant: true, snip_loupe: true, format: Format::Jpeg, quality: 72, copy_file: true, hotkey: "Ctrl+Alt+S".into(), start_with_windows: true, after_snip: AfterSnip::Windows, sound: false, gif_seconds: 15, ocr_language: "en-US".into(), auto_ocr: true, pin_borderless: true, markdown: true };
        assert_eq!(Settings::parse(&s.to_toml()).unwrap(), s);
    }

    #[test]
    fn a_bad_value_falls_back_for_that_key_only() {
        let s = Settings::parse("format = \"bmp\"\nquality = 500\nhotkey = \"Ctrl+\"\nautosave = \"yes\"\nsave_dir = \"E:\\\\x\"").unwrap();
        assert_eq!(s.format, Format::Png);
        assert_eq!(s.quality, 100, "out of range is held to the range");
        assert!(s.hotkey.is_empty(), "a hotkey that does not parse is not kept");
        assert!(!s.autosave);
        assert_eq!(s.save_dir, r"E:\x");
        assert_eq!(Settings::parse("quality = 0").unwrap().quality, 1);
        assert_eq!(Settings::parse("after_snip = \"toast\"").unwrap().after_snip, AfterSnip::Notice, "an unknown choice is the notice");
        assert_eq!(Settings::parse("after_snip = \"Nothing\"").unwrap().after_snip, AfterSnip::Nothing);
        assert_eq!(Settings::parse("gif_seconds = 99").unwrap().gif_seconds, 30, "a GIF is held to half a minute");
        assert_eq!(Settings::parse("gif_seconds = 0").unwrap().gif_seconds, 1);
    }

    #[test]
    fn broken_toml_is_an_error() {
        assert!(Settings::parse("format = \"png").is_err());
    }

    #[test]
    fn formats_have_codes_and_extensions() {
        for f in Format::ALL {
            assert_eq!(Format::from_code(f.code()), Some(f));
        }
        assert_eq!(Format::from_code("JPG"), Some(Format::Jpeg));
        assert_eq!(Format::Jpeg.extension(), "jpg");
        assert_eq!(Format::Webp.extension(), "webp");
    }

    #[test]
    fn the_test_folder_wins_over_appdata() {
        assert_eq!(config_dir_from(Some(r"D:\cfg".into()), Some(r"C:\Roaming".into())), Some(PathBuf::from(r"D:\cfg")));
        assert_eq!(config_dir_from(Some("".into()), Some(r"C:\Roaming".into())), Some(PathBuf::from(r"C:\Roaming\hypersnip")));
        assert_eq!(config_dir_from(None, None), None);
    }

    #[test]
    fn a_chosen_folder_is_used_as_it_is() {
        let s = Settings { save_dir: r"D:\shots".into(), ..Settings::default() };
        assert_eq!(s.save_folder(), Some(PathBuf::from(r"D:\shots")));
    }

    #[test]
    fn writing_replaces_the_file_whole() {
        let dir = std::env::temp_dir().join(format!("hypersnip-settings-{}", std::process::id()));
        let path = dir.join("settings.toml");
        write_atomic(&path, "a = 1").unwrap();
        write_atomic(&path, "a = 2").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "a = 2");
        assert!(!dir.join("settings.toml.tmp").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sub_folders_are_off_until_switched_on() {
        let now = LocalTime { year: 2026, month: 12, day: 31, hour: 1, minute: 2, second: 3 };
        let mut s = Settings { save_dir: r"D:\shots".into(), ..Settings::default() };
        assert_eq!(s.target_folder(&now), Some(PathBuf::from(r"D:\shots")));
        s.sub_folder_on = true;
        assert_eq!(s.target_folder(&now), Some(PathBuf::from(r"D:\shots\2026-12")));
        s.sub_folder.clear();
        assert_eq!(s.target_folder(&now), Some(PathBuf::from(r"D:\shots\2026-12")), "an emptied field is the default pattern");
    }

    #[test]
    fn last_save_as_dir_round_trips_and_prefers_existing_folder() {
        let dir = std::env::temp_dir();
        let s = Settings { last_save_as_dir: dir.to_string_lossy().into_owned(), ..Settings::default() };
        let parsed = Settings::parse(&s.to_toml()).unwrap();
        assert_eq!(parsed.last_save_as_dir, s.last_save_as_dir);
        assert_eq!(parsed.save_as_initial_dir(), Some(dir));

        let missing = Settings { last_save_as_dir: r"Z:\definitely-does-not-exist-hypersnip".into(), save_dir: r"C:\Fallback".into(), ..Settings::default() };
        assert_eq!(missing.save_as_initial_dir(), Some(PathBuf::from(r"C:\Fallback")));
    }
    #[test]
    fn markdown_is_off_until_switched_on() {
        assert!(!Settings::default().markdown);
        let on = Settings { markdown: true, ..Settings::default() };
        assert!(Settings::parse(&on.to_toml()).unwrap().markdown);
        assert!(!Settings::parse("markdown = \"yes\"").unwrap().markdown, "a wrong value is the default");
    }

}
